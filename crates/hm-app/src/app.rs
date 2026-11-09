//! 启动顺序、状态装配、广播与退出清理。
//!
//! # 启动顺序（与 TS 逐步对应，顺序不能乱）
//!
//! 第一阶段（[`boot`]，在 `setup()` 里）：
//!
//! 1. 日志（最先，后面每一步的失败都要能落盘）
//! 2. 设置（`SettingsStore::load`，坏档备份 / 迁移 / 密钥）
//! 3. i18n（按 `settings.lang` 读字典）
//! 4. 上下文装配（`AppContext` 进 `manage`）
//! 5. 主窗接线 → 托盘 → 热键 → 自启 → 按 `startMinimized` 决定显不显示
//!
//! 第二阶段（[`boot_runtime`]，在 `RunEvent::Ready` 上，事件循环已经在跑）：
//!
//! 6. 悬浮层（按 `overlayShouldShow` 建）与独立面板
//! 7. 常驻服务：跟窗采样 / 穿透轮询 / 剪贴板 / 进程探测 / 更新检查
//!
//! 为什么要分两段见 [`boot_runtime`] 的文档。`--smoke` 时第二阶段整段不跑。

use serde_json::{Map, Value};
use tauri::{AppHandle, Manager as _};

use crate::context::{AppContext, AppPaths, I18n, ShellState};
use crate::settings::SettingsStore;
use hm_data::state_view::{attach_store_lookups, StoreLookups};

/// 安装版插件与便携版注册表共用同一个登录项名，切换分发形态不会留下两项。
pub const AUTOSTART_ENTRY_NAME: &str = "HearthMate";

/* ─────────────────────────────── 装配 ─────────────────────────────── */

/// 解析路径。`locales` 优先取 Tauri 的 resource 目录，开发时回落仓库根。
fn resolve_paths(app: &AppHandle) -> AppPaths {
    let user_data = crate::paths::user_data_dir().unwrap_or_else(|| {
        // 取不到平台基目录：退到临时目录，至少让应用起得来（状态页会显示存档问题）
        tracing::error!("[boot] 取不到用户数据目录，本次会话用临时目录");
        std::env::temp_dir().join(crate::paths::PRODUCT_NAME)
    });
    let locales = app
        .path()
        .resolve("locales", tauri::path::BaseDirectory::Resource)
        .ok()
        .filter(|p| p.is_dir())
        .or_else(|| dev_repo_dir("locales"))
        .unwrap_or_else(|| user_data.join("locales"));
    AppPaths::from_user_data(user_data, locales)
}

/// 把 `<userData>/skins` 放进 asset 协议 scope。先建目录，让 canonicalize 后的形态也能放行。
fn allow_skin_asset_scope(app: &AppHandle, user_data: &std::path::Path) {
    if let Err(e) = std::fs::create_dir_all(crate::paths::skins_dir(user_data)) {
        tracing::warn!("[boot] 建皮肤目录失败：{e}");
    }
    let scope = app.asset_protocol_scope();
    for dir in crate::paths::asset_scope_dirs(user_data) {
        if let Err(e) = scope.allow_directory(&dir, true) {
            tracing::warn!("[boot] asset 协议放行 {} 失败：{e}", dir.display());
        }
    }
}

/// 开发档回落：仓库根下的 `rel` 目录（`cargo run` / `cargo test` 没有打包后的 resource 目录）。
///
/// **只在 debug 构建生效**：`CARGO_MANIFEST_DIR` 是编译机的绝对路径，release 里回落
/// 过去在用户机器上本来就不存在，而在出包机器上又恰好存在——曾经就是这样掩盖了「内置卡库快照
/// 没打进安装包」。release 取不到 resource 目录就如实降级，由调用方报出来。
fn dev_repo_dir(rel: &str) -> Option<std::path::PathBuf> {
    #[cfg(debug_assertions)]
    {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel)
            .canonicalize()
            .ok()
            .filter(|p| p.is_dir())
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = rel;
        None
    }
}

/// 随包数据目录（`<appPath>/data`：卡库快照 / 衍生关系 / Firestone 包 / meta / 原型 / 规则表）。
///
/// 与 [`resolve_paths`] 里的 `locales` 同口径：先 Tauri resource 目录，debug 构建回落仓库根。
/// 需要哪些文件由 `tauri.conf.json` 的 `bundle.resources` 保证，`scripts/verify-production-build.mjs`
/// 逐项断言覆盖。
fn bundled_data_dir(app: &AppHandle) -> std::path::PathBuf {
    app.path()
        .resolve("data", tauri::path::BaseDirectory::Resource)
        .ok()
        .filter(|p| p.is_dir())
        .or_else(|| dev_repo_dir("data"))
        .unwrap_or_else(|| {
            tracing::error!("[boot] 找不到随包数据目录（resource/data），卡库只能靠在线下载");
            std::path::PathBuf::from("data")
        })
}

/// 系统 locale。
///
/// Windows 上 `LC_ALL` / `LANG` 通常根本不存在，只读环境变量会让中文系统首启落成英文；
/// 先取系统 API（`GetUserDefaultLocaleName`），拿不到再读环境变量，最后按 `en-US`。
/// Linux / macOS 没有平台分支，行为与以前一致。
fn os_locale() -> String {
    pick_os_locale(platform_locale(), |k| std::env::var(k).ok())
}

/// Windows：当前用户的 locale 名（如 `zh-CN`）；失败返回 `None`。
#[cfg(windows)]
fn platform_locale() -> Option<String> {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    /// `LOCALE_NAME_MAX_LENGTH`（winnls.h，含结尾 NUL）。
    const LOCALE_NAME_MAX_LENGTH: usize = 85;
    let mut buf = [0u16; LOCALE_NAME_MAX_LENGTH];
    // SAFETY: 前置条件——
    // - `buf` 是本函数栈上的可写 u16 数组，长度如实传入（85 远小于 i32::MAX）；
    // - 该 API 只在返回前写入不超过 `cchlocalename` 个 WCHAR（含结尾 NUL），不保存指针；
    // - 返回值是写入的字符数（含 NUL），0 = 失败，此时不读 `buf`。
    let written =
        unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), LOCALE_NAME_MAX_LENGTH as i32) };
    let len = usize::try_from(written).ok()?.checked_sub(1)?;
    let name = String::from_utf16(buf.get(..len)?).ok()?;
    (!name.is_empty()).then_some(name)
}

/// 非 Windows 没有平台 locale API，交给环境变量。
#[cfg(not(windows))]
fn platform_locale() -> Option<String> {
    None
}

/// 纯函数部分：平台 locale（非空）优先，其次 `LC_ALL` > `LC_MESSAGES` > `LANG`，最后 `en-US`。
fn pick_os_locale(platform: Option<String>, env: impl Fn(&str) -> Option<String>) -> String {
    if let Some(name) = platform.filter(|n| !n.is_empty()) {
        return name;
    }
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Some(v) = env(key) {
            if !v.is_empty() {
                return v;
            }
        }
    }
    "en-US".to_string()
}

/// 全新安装时按系统 locale 落一次界面语言（TS `defaultSettings(osLocale)`）；已有设置文件
/// 时什么都不做。
///
/// 此前用 `settings.text("lang").is_empty()` 判断「是不是全新安装」，但
/// `SettingsStore::load` 已经先用 `default_settings_map()`（`lang` 落 `zh-CN`，非空）铺底，
/// 这个条件恒为假，分支从未执行过——不管系统 locale 是什么，界面永远是中文。改用
/// `SettingsStore::fresh()`（在 `load()` 构造时就按「文件是否存在」定死，不受默认值铺底
/// 影响）。抽成独立函数是为了能在不起完整 `boot()` 的情况下单测这条判断本身。
fn apply_fresh_install_lang(settings: &mut SettingsStore, os_locale: &str) {
    if !settings.fresh() {
        return;
    }
    let mut patch = Map::new();
    patch.insert(
        "lang".to_string(),
        Value::from(hm_domain::settings_rules::default_lang_for_locale(
            os_locale,
        )),
    );
    // 写不进去照样按内存里的语言跑，但要留痕
    if let Err(e) = settings.set(&patch) {
        tracing::warn!("[boot] 首装语言写入设置失败：{e}");
    }
}

/// 启动主链路。任何一步失败都降级，不 panic。
pub fn boot(app: &AppHandle, smoke: bool) {
    // 分段耗时进 `[boot]` 日志（setup 在事件循环之前同步跑，WebView2 要等它返回才开始导航）
    let started = std::time::Instant::now();
    let paths = resolve_paths(app);
    // 1. 日志（`run()` 已在建 Builder 之前装好，这里拿回同一个句柄）
    let logger = crate::logging::init_logging_once(Some(paths.logs.clone()));
    tracing::info!(
        "[boot] HearthMate {} 启动（userData={}）",
        env!("CARGO_PKG_VERSION"),
        paths.user_data.display()
    );

    // 1.2 asset 协议只放行 `<userData>/skins`（静态 `$APPDATA` scope 落在 identifier 目录）
    allow_skin_asset_scope(app, &paths.user_data);

    // 1.5 上次「从备份恢复」暂存的文件：必须在任何 store（含设置）打开之前换入；
    //     结果随首帧上屏（以前只写日志，失败时用户以为已恢复）
    let restore_notice = apply_pending_restore(&paths.user_data);

    // 2. 设置
    let secrets = crate::secrets::open_default(&paths.user_data);
    let mut settings = SettingsStore::load(
        paths.settings_file.clone(),
        secrets,
        crate::logging::now_ms(),
    );
    // 全新安装时 lang 按系统 locale 落一次（见 apply_fresh_install_lang 的说明）
    apply_fresh_install_lang(&mut settings, &os_locale());
    let lang = settings.text("lang").to_string();

    // 3. i18n
    let mut i18n = I18n::default();
    i18n.load(&paths.locales, &lang);

    // 4. 数据层存储（bootStores 顺序；坏档走 .corrupt-* 并记进 hs.storeIssues）
    let user_data_for_integrations = paths.user_data.clone();
    let snapshot = crate::stores::SettingsSnapshot::of(&settings);
    let stores_started = std::time::Instant::now();
    let stores = crate::stores::Stores::open(
        crate::stores::StorePaths::new(&paths.user_data, &bundled_data_dir(app)),
        &snapshot,
    );
    let stores_ms = stores_started.elapsed().as_millis();
    if let Some(notice) = restore_notice {
        // 用户 2026-10-11 裁定（备份占用上限）：换入恢复时恢复前包刚生成，按恢复后的设置清理较旧的自动备份；
        // 只记日志、不阻塞启动（另起线程）
        if matches!(notice.kind, crate::stores::RestoreNoticeKind::Applied) {
            let cap = crate::stores::backup_quota::backup_quota_cap_bytes(
                settings.typed().backup_quota_gb,
            );
            let user_data = paths.user_data.clone();
            let spawned = std::thread::Builder::new()
                .name("backup-quota".into())
                .spawn(move || {
                    crate::stores::backup_quota::enforce_backup_quota_logged(
                        &user_data, cap, "restore",
                    );
                });
            if let Err(e) = spawned {
                tracing::warn!("[backup-quota] 启动清理线程失败：{e}");
            }
        }
        stores.set_restore_notice(notice);
    }

    // 5. 上下文
    // D3：运行期环境变量 > 编译期内嵌的更新源（hm-app Cargo 元数据）> 空
    let update_repo = crate::update::resolve_update_repo(
        |k| std::env::var(k).ok(),
        crate::update::BUNDLED_UPDATE_REPO,
    );
    // 5.0 总线钩子（B1）：托管上下文之前挂上，此后任何广播都落得到 app 的建帧与 flush 后续
    install_bus_hooks(app);
    app.manage(AppContext::new(
        paths,
        settings,
        i18n,
        smoke,
        logger,
        update_repo,
        stores,
    ));
    app.manage(crate::integrations::host::IntegrationsState::new(
        app,
        &user_data_for_integrations,
    ));

    // 5.5 卡库与对局引擎（卡库本体在 `Stores`，这里只取一份快照）
    tracing::debug!("[boot] 对局引擎");
    let engine_started = std::time::Instant::now();
    install_engine(app);
    let engine_ms = engine_started.elapsed().as_millis();
    // 落库链的单一持久化线程：`--replay` 也要走它，故在重放之前起
    spawn_drain_persister(app);
    maybe_replay(app);

    // 6. 窗口 / 托盘 / 热键 / 自启
    tracing::debug!("[boot] 主窗接线");
    crate::windows::attach_main_window(app);
    tracing::debug!("[boot] 托盘");
    if let Err(e) = crate::tray::sync_tray(app) {
        // 没有状态栏宿主：降级为「没有托盘」，关窗照常退出
        tracing::warn!("[boot] 托盘不可用：{e}");
    }
    tracing::debug!("[boot] 热键");
    if let Err(e) = crate::hotkeys::register_overlay_hotkeys(app) {
        tracing::warn!("[boot] 热键注册：{e}");
    }
    tracing::debug!("[boot] 自启");
    // 启动期只修 Run 值，不改任务管理器里的「已禁用」
    if let Err(e) = apply_auto_launch_on_boot(app) {
        tracing::warn!("[boot] 自启：{e}");
    }
    apply_start_visibility(app);
    tracing::info!(
        "[boot] 第一阶段就绪（窗口 / 托盘 / 热键 / 自启），用时 {} ms（存储 {stores_ms} ms、卡库与引擎 {engine_ms} ms）",
        started.elapsed().as_millis()
    );
}

/// 第二阶段（`RunEvent::Ready`，即事件循环已经跑起来之后）：悬浮层、独立面板、常驻服务。
///
/// **为什么不放在 `setup()` 里**（两条，都吃过亏）：
///
/// 1. `setup()` 在事件循环启动**之前**跑。此时建窗只是把请求排进队列，而队列里的
///    窗口操作（`set_ignore_cursor_events` 之类）会在循环启动的第一刻被处理——那时
///    窗口还没 realize，Linux/GTK 上直接 abort（见 [`crate::overlay::apply_overlay_ignore`]）。
/// 2. 建一个 webview 在无显卡的 Linux 宿主上要几秒；五个窗口串在 `setup()` 里，
///    主窗要等二十多秒才出现。挪到 Ready 之后，主窗先亮，悬浮层随后补上。
///
/// `--smoke` 时整个第二阶段都不跑（[`crate::smoke::runtime_should_start`]）。
pub fn boot_runtime(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        tracing::error!("[boot] 上下文未装配，第二阶段跳过");
        return;
    };
    let smoke = ctx.smoke();
    if !crate::smoke::runtime_should_start(smoke) {
        tracing::info!("[boot] --smoke：不起常驻服务");
        return;
    }

    let started = std::time::Instant::now();
    ready_steps(&ctx, &TauriReady { app, smoke });
    tracing::info!(
        "[boot] 就绪（Ready 回调用时 {} ms）",
        started.elapsed().as_millis()
    );
}

/// `RunEvent::Ready` 回调在事件循环主线程上做的事。生产接 [`TauriReady`]，
/// 测试接记录型替身（A10：替掉钉 `boot_runtime` 函数体的源码锁）：回调里只有这几步，文件 IO、
/// 独立面板建窗、集成同步都在 `spawn_background` 交出去的阻塞池里。
pub(crate) trait ReadyEffects {
    /// 悬浮层显隐 + 起常驻服务（只起线程 / 排任务，都是非阻塞的 spawn）。
    fn start_services(&self);
    /// 上次 spill 的战绩重投交持久化线程（[`schedule_pending_replay`]）。
    fn schedule_pending_replay(&self);
    /// 存储的后台任务（[`crate::store_tasks::spawn_store_tasks`]）。
    fn start_store_tasks(&self);
    /// 面板建窗 / `log.config` 自检 / 集成同步交阻塞池（[`boot_runtime_background`]）。
    fn spawn_background(&self);
    /// 广播一帧。
    fn broadcast(&self);
    /// 按工作区夹取 / 复位主窗几何（外审 UI2，[`crate::windows::place_main_window`]）。
    fn place_main_window(&self);
    /// 显示主窗。
    fn show_main_window(&self);
}

/// Ready 回调的可测主体：按序走 [`ReadyEffects`]；「启动时最小化到托盘」时不显示主窗。
pub(crate) fn ready_steps(ctx: &AppContext, fx: &impl ReadyEffects) {
    fx.start_services();
    fx.schedule_pending_replay();
    fx.start_store_tasks();
    fx.spawn_background();
    fx.broadcast();
    // 外审 UI2：显示之前先摆好主窗（启动隐藏时也摆：之后从托盘拉出来就在对的位置）
    fx.place_main_window();
    // 主窗在 tauri.conf 里 visible=false，等事件循环 Ready 后再 show：
    // 建窗阶段就 visible 会在 WebView 导航完成前闪一帧空白。
    // 「启动时最小化到托盘」时不显示（TS `if (!smoke && !startHidden()) show()`）：
    // 第一阶段已按同一判定 hide，这里再 show 会让每次登录都弹出主窗并抢焦点。
    if !start_hidden_now(ctx) {
        fx.show_main_window();
    }
}

/// 生产的 [`ReadyEffects`]。
struct TauriReady<'a> {
    app: &'a AppHandle,
    smoke: bool,
}

impl ReadyEffects for TauriReady<'_> {
    fn start_services(&self) {
        let app = self.app;
        // 6. 悬浮层（主线程上建，建完即可下发穿透态）
        tracing::debug!("[boot] 悬浮层");
        crate::overlay::update_overlay_visibility(app);
        // 7. 常驻服务：这里只起线程 / 排任务（都是非阻塞的 spawn）
        tracing::debug!("[boot] 常驻服务");
        // 日志轮询 / 内存读取 / 引擎定时器
        crate::engine_timers::spawn_engine_timers(app);
        crate::watcher::spawn_log_watcher(app);
        crate::memory::spawn_memory_reader(app);
        crate::memory::spawn_window_tracker(app);
        crate::overlay::spawn_click_through_loop(app);
        crate::clipboard::sync_clipboard_watch(app);
        spawn_hs_process_check(app);
        crate::update::schedule_update_check(app);
    }

    fn schedule_pending_replay(&self) {
        // 上次退出时 spill 的战绩重投（`Stores::on_match` 的接线此刻已完成）：交持久化线程，与落库链
        // 同一条 FIFO，投完由它广播（旧实现在这个回调里逐条 WAL fsync，主窗 / 托盘跟着卡住）
        schedule_pending_replay(self.app);
    }

    fn start_store_tasks(&self) {
        crate::store_tasks::spawn_store_tasks(self.app);
    }

    fn spawn_background(&self) {
        // 文件 IO 与建窗挪出 Ready 回调：log.config 读改写、独立面板建窗（每扇一个 webview）、
        // 集成同步（读凭据管理器）都在阻塞池里做，事件循环先把主窗与悬浮层亮出来
        let background = self.app.clone();
        let smoke = self.smoke;
        tauri::async_runtime::spawn_blocking(move || boot_runtime_background(&background, smoke));
    }

    fn broadcast(&self) {
        broadcast(self.app);
    }

    fn place_main_window(&self) {
        crate::windows::place_main_window(self.app);
    }

    fn show_main_window(&self) {
        crate::windows::show_main_window(self.app);
    }
}

/// 第二阶段里挪出事件循环主线程的那一半：独立面板建窗（从阻塞线程建窗由 Tauri 转交
/// 主线程，主线程此刻空着）、`log.config` 自检（读改写炉石配置）、三个集成的同步、起 Twitch 令牌续期线程（U6）。做完广播一次。
fn boot_runtime_background(app: &AppHandle, smoke: bool) {
    let started = std::time::Instant::now();
    tracing::debug!("[boot] 独立面板");
    if let Err(e) = crate::windows::sync_extra_windows(app) {
        tracing::warn!("[boot] 独立面板：{e}");
    }
    // log.config 读改写在 `Ctx` 锁外，结论回锁落账
    let log_config = crate::log_config::run_hs_log_config(smoke);
    let now = crate::logging::now_ms();
    if let Some(ctx) = app.try_state::<AppContext>() {
        ctx.with(|c| crate::context::apply_hs_log_config(c, log_config, now));
        // 删预设时没删掉的 `.delete-*` 目录：持设置串行闸，与 skin-preset-delete 互斥
        let _serial = ctx.settings_serial();
        let swept = crate::skin_presets::sweep_deleted(&ctx.paths().user_data);
        if swept > 0 {
            tracing::info!("[skin] 清掉删预设残留目录 {swept} 个");
        }
    }
    if let Err(e) = crate::integrations::host::sync(app) {
        tracing::warn!("[boot] 集成同步：{e}");
    }
    // U6：Twitch 令牌续期线程（没配应用 ID 的构建不起；首查在 30 s 后，不拖启动）
    if !smoke {
        crate::integrations::twitch_auth::spawn_refresher(app);
    }
    tracing::info!(
        "[boot] 后台启动项完成，用时 {} ms",
        started.elapsed().as_millis()
    );
    broadcast(app);
}

/// 上次退出时 spill 的战绩重投：排进持久化线程（与落库链同一条 FIFO，投完由它广播）；
/// 线程不在时退到阻塞池。重投本身逐条 `append_unique` → WAL `sync_all`，不能在事件循环主线程上做。
fn schedule_pending_replay(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let stores = ctx.stores();
    let job: crate::drain::PersistJob = Box::new(move || {
        let replayed = stores.replay_pending_matches();
        if replayed > 0 {
            tracing::info!("[boot] 重投上次未落库的战绩 {replayed} 条");
        }
        replayed > 0
    });
    let target = app
        .try_state::<crate::drain::DrainPersister>()
        .map(|p| p.inner().clone());
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let Some(ctx) = handle.try_state::<AppContext>() else {
            return;
        };
        let replayed = crate::drain::persist_after_drain(&ctx, target, job);
        // 启动重判若撞上待重投队列未空而没记完成，重投投完后这里补一次；已记完成时立刻返回。重判要整库扫描并先写
        // 备份包，放在阻塞池这一侧，不占持久化线程
        let rejudged = ctx
            .stores()
            .rejudge_opp_archetypes_once()
            .is_some_and(|c| c.changed > 0);
        if replayed {
            crate::drain::sync_session_rows(&ctx, &ctx.stores());
        }
        if replayed || rejudged {
            broadcast(&handle);
        }
    });
}

/// 冷启动装卡库并把 [`crate::engine::Engine`] 换进上下文。
///
/// 卡库口径与 hm-data 一致：**本地缓存 → 随包快照 → 后台下载**。这里只走前两步
/// （同步、绝不出网，见 [`crate::stores::Stores::load_cards_offline`]）；后台下载在
/// [`crate::store_tasks::load_cards_on_ready`] 里，拉完后经
/// [`crate::store_tasks::push_cards_snapshot`] 把新快照推给引擎。
///
/// 引擎吃的是 `Stores` 的**不可变快照**（`Arc<CardsDb>`），不是那把 `RwLock`：
/// `hm_core::CardsDb::get` 返回 `&CardData`，借用活不过读守卫。
///
/// 全程在锁外做文件 IO，只有最后装进引擎宿主那一下取引擎锁（S5：不进 `Ctx`）。
fn install_engine(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let lang = ctx.read_settings(|c| c.settings.text("lang").to_string());
    let locale = hm_data::cards::CardsDb::locale_of(&lang);
    let cards = ctx.stores().load_cards_offline(locale);
    let count = cards.count();
    let engine = build_engine(&ctx, cards, locale);
    ctx.engine().install(engine);
    tracing::info!("[boot] 卡库就绪：locale={locale} 张数={count}");
}

fn build_engine(
    ctx: &AppContext,
    cards: std::sync::Arc<hm_data::cards::CardsDb>,
    locale: &str,
) -> crate::engine::Engine {
    // 规则表与卡库同源：随包 `data/` 下的 `rules/`（打包后走资源目录，开发档回落仓库根）
    let rules_dir = ctx.stores().paths().bundled_data.join("rules");
    let mut engine = crate::engine::Engine::new(cards, locale, &rules_dir);
    engine.apply_settings(ctx.read_settings(|c| c.settings.typed()));
    // 品质档案换成落盘的那份（hm-core 的默认实现只在进程内）
    engine.set_quality(Box::new(crate::stores::QualityBridge::new(&ctx.stores())));
    // 本地原型库（`opp.archetype` / 对手可能还有的核心卡）
    engine.set_archetypes(Box::new(crate::stores::ArchetypeBridge::new(&ctx.stores())));
    // 云刷新可能先于引擎装配完成：已拿到的竞技场发现池补挂上
    crate::store_tasks::sync_engine_arena_discover(&ctx.stores(), &mut engine);
    engine
}

/// `--replay <Power.log>`：整份重放一次并把 `AppState` dump 到 stdout。
///
/// 开发 / CI 自检用（`tests/replay_e2e.rs` 跑的是同一条 `watcher::replay_log_file` 路径，
/// 只是不起窗）。真机上配合 `--replay` 起壳，主窗状态页 / 卡组页应显示这一局。
fn maybe_replay(app: &AppHandle) {
    let argv: Vec<String> = std::env::args().collect();
    let Some(path) = crate::smoke::parse_replay_log(&argv) else {
        return;
    };
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    // 离线回放独立持有引擎，完成后一次安装；不借出运行线程中的状态。
    let lang = ctx.read_settings(|c| c.settings.text("lang").to_string());
    let locale = hm_data::cards::CardsDb::locale_of(&lang);
    let mut engine = build_engine(&ctx, ctx.stores().cards_snapshot(), locale);
    let ok = match crate::watcher::replay_log_file(&mut engine, &path) {
        Ok(()) => true,
        Err(error) => {
            tracing::error!("[replay] {error}");
            false
        }
    };
    ctx.engine().install(engine);
    // 重放出的战绩 / 竞技场事件照常走落库链（`--replay` 要能在 matches.json 里留下痕迹）；
    // 投递在持久化线程里，dump 之前等它排空
    drain_engine(app);
    flush_drains(app, std::time::Duration::from_secs(30));
    ctx.engine().publish_pending();
    let state = serial_frame(&ctx, false).frame.to_state_map();
    if ok {
        println!(
            "{}{}",
            crate::smoke::REPLAY_STATE_PREFIX,
            serde_json::to_string(&state).expect("AppState 是契约结构体，与状态帧同一份序列化")
        );
    }
}

/* ─────────────────── 引擎 → 存储的落库链 ─────────────────── */

// 落库编排（drain_engine / deliver_drain / flush_drains / 今日战绩回喂）在 `crate::drain`（WP-2C 切法 B1），
// 与持久化线程同住（W3 收尾：调用方已直引 `crate::drain`，这里只是本模块自用的 `use`）。持久化线程的装配与 C8 通知要碰窗口 / 系统通知
// （L3 服务），属启动装配，留在本模块。
use crate::drain::sync_session_rows;
use crate::drain::{deliver_drain, drain_engine, flush_drains};

/// 起落库链的单一持久化线程并挂进 `app.manage`。
fn spawn_drain_persister(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let stores = ctx.stores();
    let handle = app.clone();
    let health_handle = app.clone();
    let after_stores = std::sync::Arc::clone(&stores);
    let mut lost_notice = LostMatchNotice::default();
    let persister = crate::drain::DrainPersister::spawn(
        move |d| deliver_drain(&stores, d),
        move |changed| {
            let Some(ctx) = handle.try_state::<AppContext>() else {
                return;
            };
            // 5. 今日战绩切片 → session VM（只在这条线程上做，版本号判重不会乱序）
            let rows = sync_session_rows(&ctx, &after_stores);
            if changed || rows {
                // 版本号刚跳：在持久化线程上、广播锁外把竞技场轮次视图与查表面建好，
                // 80 ms 之后的那一帧只取现成的 `Arc`
                prewarm_frame_memos(&ctx);
                broadcast(&handle);
            }
            // C8：这批里又有对局没存上（投递 panic / 重试队列放弃）：主窗看不见时发系统通知
            notify_lost_matches(&handle, &after_stores, &mut lost_notice);
        },
        // 投递 panic 只丢那一份、线程继续；计数与心跳进 `hs.loopHealth`。
        // 只记账、不广播（本回调不在 catch_unwind 里，保持最小）：投递 panic 的那批按「有变化」
        // 走 `after` 照常广播，计数随那一帧出去
        move |event| {
            let Some(ctx) = health_handle.try_state::<AppContext>() else {
                return;
            };
            let id = crate::supervise::LoopId::DrainPersister;
            match event {
                crate::drain::PersistEvent::BatchDone => {
                    ctx.supervisor().note_ok(id, crate::logging::now_ms());
                }
                crate::drain::PersistEvent::Panicked {
                    what,
                    payload,
                    matches,
                } => {
                    ctx.supervisor().note_skipped(id, what, payload);
                    // C8：丢掉的那份里带已完成对局：记进 `hs.lostMatches`，主窗据此提示「没能保存」
                    if matches > 0 {
                        tracing::error!(
                            "[drain] 投递 panic，丢弃的这份里有 {matches} 局战绩没能保存"
                        );
                        ctx.stores()
                            .note_lost_matches(matches, crate::logging::now_ms());
                    }
                }
            }
        },
    );
    if let Some(p) = persister {
        app.manage(p);
    }
}

/// C8：「对局没存上」系统通知的本次运行状态。`seen` 归持久化线程的 `after` 回调独占；`last_sent` 与发通知的
/// 阻塞任务共享（上一条真正发出的时刻，epoch ms；0 = 本次运行还没发过）。
#[derive(Debug, Default)]
struct LostMatchNotice {
    seen: i64,
    last_sent: std::sync::Arc<std::sync::atomic::AtomicI64>,
}

/// C8：每批之后看一眼 `hs.lostMatches`：累计数涨了、主窗看不见（藏在托盘 / 最小化，游戏中常见）就发一条系统
/// 通知，同一次运行 10 分钟节流（[`hm_domain::policy::lost_match_notice_due`]）；主窗看得见时由主窗 toast 提示。
///
/// 窗口可见性与发通知放进阻塞池：本回调跑在持久化线程上，退出时主线程正等它排空（[`flush_drains`]），
/// 在这里调窗口 API 会与主线程互等到超时。窗口 API 在 `Ctx` 锁外调。非 Windows 不发（通知插件
/// 只在 Windows 注册，[`crate::clipboard::show_notice`] 在别处是空实现）。
fn notify_lost_matches(
    app: &AppHandle,
    stores: &crate::stores::Stores,
    notice: &mut LostMatchNotice,
) {
    let Some(count) = stores.lost_matches_vm().map(|l| l.count) else {
        return;
    };
    if count <= notice.seen {
        return;
    }
    notice.seen = count;
    if cfg!(not(windows)) {
        return;
    }
    let app = app.clone();
    let last_sent = std::sync::Arc::clone(&notice.last_sent);
    tauri::async_runtime::spawn_blocking(move || {
        use std::sync::atomic::Ordering::Relaxed;
        let visible = crate::window_handles::main_window(&app)
            .is_some_and(|w| w.is_visible().unwrap_or(true) && !w.is_minimized().unwrap_or(false));
        let now = crate::logging::now_ms();
        let prev = last_sent.load(Relaxed);
        if !hm_domain::policy::lost_match_notice_due(visible, (prev != 0).then_some(prev), now) {
            return;
        }
        // 两批挨得很近时两个任务可能同时判「该发」：只让抢到时刻的那一个发
        if last_sent
            .compare_exchange(prev, now, Relaxed, Relaxed)
            .is_err()
        {
            return;
        }
        let Some(ctx) = app.try_state::<AppContext>() else {
            return;
        };
        let (title, body) = ctx.read_settings(|c| {
            (
                c.i18n
                    .t("lostMatch.notifyTitle", "战绩没能保存")
                    .to_string(),
                c.i18n
                    .t("lostMatch.toast", "刚才那局战绩没能保存，详情已记入日志。")
                    .to_string(),
            )
        });
        crate::clipboard::show_notice(&app, &title, &body);
    });
}

/// 换入上次暂存的备份（[`hm_data::fs::restore::apply_pending_restore`]）；不阻塞启动。
///
/// 失败时 hm-data 已撤销到恢复前（暂存保留、下次启动再试，到上限才丢弃）——照旧数据启动。
/// 结论交给界面：成功 / 延期 / 失败都在首帧 toast 一次，未成功的另挂一条存档问题。
fn apply_pending_restore(user_data: &std::path::Path) -> Option<crate::stores::RestoreNotice> {
    use crate::stores::{RestoreNotice, RestoreNoticeKind};
    use hm_data::fs::restore::{apply_pending_restore, RestoreOutcome};
    let now = crate::logging::now_ms();
    match apply_pending_restore(user_data) {
        Ok(RestoreOutcome::Nothing) => None,
        Ok(RestoreOutcome::Applied {
            files,
            displaced,
            previous_dir,
        }) => {
            tracing::warn!(
                "[restore] 已从备份换入 {} 个文件（{}）；挪走旧文件 {:?}；换入前的原文件在 {}",
                files.len(),
                files.join(", "),
                displaced,
                previous_dir.display()
            );
            Some(RestoreNotice::new(
                RestoreNoticeKind::Applied,
                files.len(),
                0,
                None,
                now,
            ))
        }
        Ok(RestoreOutcome::Discarded(why)) => {
            tracing::error!("[restore] 待换入的备份标记无效，已丢弃（数据未动）：{why}");
            Some(RestoreNotice::new(
                RestoreNoticeKind::Discarded,
                0,
                0,
                Some(hm_core::err_kind::other(why)),
                now,
            ))
        }
        Ok(RestoreOutcome::Deferred { attempts, error }) => {
            tracing::error!(
                "[restore] 换入备份失败（第 {attempts} 次），已回退到恢复前的数据，下次启动再试：{}",
                error.detail
            );
            Some(RestoreNotice::new(
                RestoreNoticeKind::Deferred,
                0,
                attempts,
                Some(error),
                now,
            ))
        }
        Ok(RestoreOutcome::GaveUp { error }) => {
            tracing::error!(
                "[restore] 换入备份连续失败，已放弃并回退到恢复前的数据：{}",
                error.detail
            );
            Some(RestoreNotice::new(
                RestoreNoticeKind::Failed,
                0,
                hm_data::fs::restore::RESTORE_MAX_ATTEMPTS,
                Some(error),
                now,
            ))
        }
        Err(e) => {
            tracing::error!("[restore] 换入备份失败，撤销未完成（下次启动继续）：{e}");
            Some(RestoreNotice::new(
                RestoreNoticeKind::Failed,
                0,
                0,
                Some(e.host_error()),
                now,
            ))
        }
    }
}

/// 把侧车牌集帧计数的低频快照挂到 `hs.memReader` 上：
/// 没有计数时原样返回（不挂空字段）。
fn with_arena_deck_frame_stats(
    vm: &hm_contract::types::MemReaderVM,
    stats: Option<crate::arena_mem_deck::ArenaDeckFrameStats>,
) -> hm_contract::types::MemReaderVM {
    let mut out = vm.clone();
    if let Some(stats) = stats.filter(|s| !s.is_empty()) {
        out.arena_deck_frame_stats = Some(stats);
    }
    out
}

/// 启动时是否隐藏主窗：勾了「启动时最小化」与「最小化到托盘」，且托盘真的建起来了。
///
/// 没有托盘就必须照常显示，否则应用等于没启动。第一阶段（[`apply_start_visibility`]）与
/// 第二阶段（[`boot_runtime`] 末尾）共用这一个判定。
#[must_use]
pub fn start_hidden(start_minimized: bool, minimize_to_tray: bool, tray_present: bool) -> bool {
    start_minimized && minimize_to_tray && tray_present
}

/// 按当前设置与托盘状态求 [`start_hidden`]（只读 `Ctx`，不碰窗口）。
fn start_hidden_now(ctx: &AppContext) -> bool {
    let (minimized, to_tray) = ctx.read_settings(|c| {
        (
            c.settings.flag("startMinimized"),
            c.settings.flag("minimizeToTray"),
        )
    });
    start_hidden(minimized, to_tray, ctx.with(|c| c.tray_present))
}

/// 启动可见性：`startMinimized` 且有托盘时不显示主窗。
fn apply_start_visibility(app: &AppHandle) {
    use crate::logging::ResultExt as _;
    let Some(win) = crate::window_handles::main_window(app) else {
        return;
    };
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let hide = start_hidden_now(&ctx);
    if hide || ctx.smoke() {
        win.hide().warn_err("[boot] 启动时隐藏主窗");
    } else {
        win.show().warn_err("[boot] 启动时显示主窗");
    }
}

/// 这次自启对账从哪来。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoLaunchSource {
    /// 每次启动的例行对账：只修 Run 值（缺失 / 不带引号 / 路径过期），**不动**用户在任务管理器
    /// 「启动应用」里设的「已禁用」（Electron 版的 `autoLaunchNeedsWrite` 同样不看 StartupApproved）
    Boot,
    /// 用户在设置页主动改了「开机自启」：打开时连同 StartupApproved 一起置回启用
    UserToggle,
}

/// 两个自启入口的失败（平台不支持 / 写失败；同一份已写进 `autoLaunchError` 供状态页提示）。`Display` 是原文。
#[derive(Debug, thiserror::Error)]
#[error("{}", .0.detail)]
pub struct AutoLaunchError(hm_contract::types::HostErrorVM);

/// 启动期的自启例行对账（[`AutoLaunchSource::Boot`]）：只修 Run 值，不改任务管理器里的「已禁用」。
///
/// # Errors
///
/// 平台不支持 / 写失败时返回 [`AutoLaunchError`]。
pub fn apply_auto_launch_on_boot(app: &AppHandle) -> Result<(), AutoLaunchError> {
    auto_launch_on_boot(|source| apply_auto_launch(app, source)).map_err(AutoLaunchError)
}

/// 设置页主动改了「开机自启」（[`AutoLaunchSource::UserToggle`]）：打开时连同任务管理器的
/// 「已禁用」一起置回启用。
///
/// # Errors
///
/// 平台不支持 / 写失败时返回 [`AutoLaunchError`]。
pub fn apply_auto_launch_user_toggle(app: &AppHandle) -> Result<(), AutoLaunchError> {
    auto_launch_user_toggle(|source| apply_auto_launch(app, source)).map_err(AutoLaunchError)
}

/// 两个入口各自定死来源（A10：替掉钉 `boot` 与 `ipc::core` 实参的源码锁）：调用方不再传
/// [`AutoLaunchSource`]，入口与来源的对应（接上真判定）由单测按行为断言。
fn auto_launch_on_boot<T>(apply: impl FnOnce(AutoLaunchSource) -> T) -> T {
    apply(AutoLaunchSource::Boot)
}

/// 见 [`auto_launch_on_boot`]。
fn auto_launch_user_toggle<T>(apply: impl FnOnce(AutoLaunchSource) -> T) -> T {
    apply(AutoLaunchSource::UserToggle)
}

/// 开机自启（M8）：只在值真的变化时写登录项。入口见 [`apply_auto_launch_on_boot`] /
/// [`apply_auto_launch_user_toggle`]。
///
/// # Errors
///
/// 平台不支持 / 写失败时返回失败（类别 + 原文），同时写进 `autoLaunchError` 供状态页提示。
fn apply_auto_launch(
    app: &AppHandle,
    source: AutoLaunchSource,
) -> Result<(), hm_contract::types::HostErrorVM> {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return Err(hm_core::err_kind::other("上下文未装配"));
    };
    let want = ctx.read_settings(|c| c.settings.flag("autoLaunch"));
    let portable = std::env::var("PORTABLE_EXECUTABLE_FILE").ok();
    // Windows 上安装版与便携版都走 winreg，写带引号的 Run 值（插件的 enable() 写
    // `format!("{} {}", path, args)`：不带引号、末尾多一个空格，CWE-428；也不核对路径）。
    // 便携版登记 PORTABLE_EXECUTABLE_FILE（不指向临时解压目录），安装版登记当前 exe
    #[cfg(windows)]
    let result = {
        let exe = portable.filter(|p| !p.trim().is_empty()).or_else(|| {
            std::env::current_exe()
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
        });
        let desired = hm_domain::settings_rules::auto_launch_login_settings(want, exe.as_deref());
        apply_windows_auto_launch(&desired, source)
    };
    #[cfg(not(windows))]
    let result = {
        // 插件口径没有 StartupApproved：两种来源一样处理
        let _ = (portable, source);
        apply_plugin_auto_launch(app, want).map_err(hm_core::err_kind::other)
    };
    let message = result.as_ref().err().cloned();
    let changed = ctx.with(|c| {
        if c.auto_launch_error == message {
            return false;
        }
        c.auto_launch_error.clone_from(&message);
        true
    });
    if changed {
        broadcast(app);
    }
    result
}

/// 只在非 Windows 目标上编（A10 类型约束，替掉 `windows_autostart_never_goes_through_the_plugin`
/// 源码锁）：Windows 分支调它编不过，只能走 [`apply_windows_auto_launch`]。
#[cfg(not(windows))]
fn apply_plugin_auto_launch(app: &AppHandle, want: bool) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt as _;
    let manager = app.autolaunch();
    // 读不到就当需要写（Linux 上可能不可用）
    let current = manager.is_enabled().ok();
    if current == Some(want) {
        Ok(())
    } else if want {
        manager.enable().map_err(|e| e.to_string())
    } else {
        manager.disable().map_err(|e| e.to_string())
    }
}

/// 把 exe 路径变成注册表 Run 项的单一命令（便携版与安装版共用）。
///
/// 只接受绝对 Windows 路径，拒绝引号与控制字符，避免环境变量被拼成额外参数；
/// 结果一律带引号（路径含空格时不加引号，登录时 Windows 会先试 `C:\Program.exe`）。
pub fn portable_autostart_command(path: &str) -> Result<String, String> {
    let trimmed = path.trim();
    let candidate = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed);
    if candidate.is_empty()
        || candidate.contains('"')
        || candidate.chars().any(char::is_control)
        || !windows_path_is_absolute(candidate)
    {
        return Err("自启路径不是安全的绝对 Windows 路径".to_string());
    }
    Ok(format!("\"{candidate}\""))
}

fn windows_path_is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    let unc = path.starts_with(r"\\")
        && path[2..]
            .split(['\\', '/'])
            .filter(|part| !part.is_empty())
            .count()
            >= 2;
    drive || unc
}

/// Windows 自启要做什么（纯函数）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsAutostartPlan {
    /// 注册表已是期望状态
    Keep,
    /// 写（或改写）Run 值，并把任务管理器的 StartupApproved 置为启用（只在用户主动打开自启时）
    Write,
    /// 只写（或改写）Run 值，StartupApproved 原样保留（启动期对账）
    RepairRun,
    /// 删 Run 值（连同 StartupApproved 残留）
    Delete,
}

/// Windows 自启计划：Run 值必须**逐字**等于带引号的命令
/// （[`portable_autostart_command`]）才算已登记——插件写过的不带引号旧值、换了安装目录后的
/// 旧路径都会被改写。要开却没有可用命令（exe 路径不合规）时不写半截值。
///
/// 任务管理器里的「已禁用」：启动期对账（[`AutoLaunchSource::Boot`]）只修 Run 值、
/// 不碰 StartupApproved——用户在任务管理器里禁用之后，下一次手动打开应用不会把它静默改回「已启用」
/// （旧实现按插件 `is_enabled()` 口径视为未启用、每次启动都重新启用，相对 Electron 版回归）；
/// 只有用户在设置页主动打开自启（[`AutoLaunchSource::UserToggle`]）才一并置回启用。
#[must_use]
pub fn windows_autostart_plan(
    current_value: Option<&str>,
    task_manager_disabled: bool,
    want: bool,
    command: Option<&str>,
    source: AutoLaunchSource,
) -> WindowsAutostartPlan {
    match (want, command) {
        (true, Some(cmd)) => {
            let run_ok = current_value == Some(cmd);
            match source {
                AutoLaunchSource::Boot if run_ok => WindowsAutostartPlan::Keep,
                AutoLaunchSource::Boot => WindowsAutostartPlan::RepairRun,
                AutoLaunchSource::UserToggle if run_ok && !task_manager_disabled => {
                    WindowsAutostartPlan::Keep
                }
                AutoLaunchSource::UserToggle => WindowsAutostartPlan::Write,
            }
        }
        (true, None) => WindowsAutostartPlan::Keep,
        (false, _) if current_value.is_some() => WindowsAutostartPlan::Delete,
        (false, _) => WindowsAutostartPlan::Keep,
    }
}

/// 任务管理器「启动应用」的 StartupApproved 值是否表示禁用（与 auto-launch 0.5 同口径：
/// 末 8 字节全零 = 启用；读不懂（长度不足）按启用，不因为格式意外就去改用户的选择）。
#[must_use]
pub fn startup_approved_disabled(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && !bytes.iter().rev().take(8).all(|b| *b == 0)
}

/// Windows 自启：安装版与便携版同一条 winreg 路径，写带引号的当前 exe。
#[cfg(windows)]
fn apply_windows_auto_launch(
    desired: &hm_domain::settings_rules::LoginItemSettings,
    source: AutoLaunchSource,
) -> Result<(), hm_contract::types::HostErrorVM> {
    use hm_core::err_kind::{io_error, other};
    use winreg::enums::{RegType::REG_BINARY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
    use winreg::{RegKey, RegValue};

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED_KEY: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const APPROVED_ENABLED: [u8; 12] = [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let value_name = AUTOSTART_ENTRY_NAME;
    let not_found = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let current_value = hkcu
        .open_subkey_with_flags(RUN_KEY, KEY_READ)
        .ok()
        .and_then(|key| key.get_value::<String, _>(value_name).ok());
    let task_manager_disabled = hkcu
        .open_subkey_with_flags(APPROVED_KEY, KEY_READ)
        .ok()
        .and_then(|key| key.get_raw_value(value_name).ok())
        .is_some_and(|v| startup_approved_disabled(&v.bytes));
    let command = match desired.path.as_deref() {
        Some(path) if desired.open_at_login => {
            Some(portable_autostart_command(path).map_err(other)?)
        }
        Some(_) => None,
        None if desired.open_at_login => return Err(other("自启路径缺失")),
        None => None,
    };
    let plan = windows_autostart_plan(
        current_value.as_deref(),
        task_manager_disabled,
        desired.open_at_login,
        command.as_deref(),
        source,
    );
    match plan {
        WindowsAutostartPlan::Keep => Ok(()),
        WindowsAutostartPlan::Write | WindowsAutostartPlan::RepairRun => {
            let command = command.ok_or_else(|| other("自启命令缺失"))?;
            let (key, _) = hkcu.create_subkey(RUN_KEY).map_err(|e| io_error(&e))?;
            key.set_value(value_name, &command)
                .map_err(|e| io_error(&e))?;
            if plan == WindowsAutostartPlan::RepairRun {
                // 启动期对账：任务管理器里的「已禁用」是用户的选择，不改
                return Ok(());
            }
            // 用户主动打开：任务管理器里禁用过就置回启用（键可能不存在，不存在就不建）。原本禁用着却
            // 写不进去时 Run 值虽在、登录时也不会启动，按失败报出（进 autoLaunchError）
            let reenabled = hkcu
                .open_subkey_with_flags(APPROVED_KEY, KEY_SET_VALUE)
                .and_then(|approved| {
                    approved.set_raw_value(
                        value_name,
                        &RegValue {
                            vtype: REG_BINARY,
                            bytes: APPROVED_ENABLED.to_vec(),
                        },
                    )
                });
            match reenabled {
                Ok(()) => {}
                Err(e) if not_found(&e) => {}
                Err(e) if task_manager_disabled => {
                    return Err(hm_contract::types::HostErrorVM {
                        kind: hm_core::err_kind::of_io(&e),
                        detail: format!("任务管理器的启用标记写入失败：{e}"),
                    });
                }
                Err(e) => {
                    tracing::warn!("[autostart] 任务管理器的启用标记写入失败（原本未禁用）：{e}")
                }
            }
            Ok(())
        }
        WindowsAutostartPlan::Delete => {
            match hkcu.open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE) {
                Ok(key) => match key.delete_value(value_name) {
                    Ok(()) => {}
                    Err(e) if not_found(&e) => {}
                    Err(e) => return Err(io_error(&e)),
                },
                Err(e) if not_found(&e) => {}
                Err(e) => return Err(io_error(&e)),
            }
            // StartupApproved 残留删不掉不影响关闭自启（Run 值已删），记 warn
            match hkcu
                .open_subkey_with_flags(APPROVED_KEY, KEY_SET_VALUE)
                .and_then(|approved| approved.delete_value(value_name))
            {
                Ok(()) => {}
                Err(e) if not_found(&e) => {}
                Err(e) => tracing::warn!("[autostart] 任务管理器的启用标记清理失败：{e}"),
            }
            Ok(())
        }
    }
}

/* ─────────────────────────────── 状态 ─────────────────────────────── */

// 生产帧只由 serial_frame 装配：采数据面、引擎发布快照、设置快照，再短取壳层；
// compose_frame 在各内容锁外合成、脱敏与序列化。Broadcaster 在输入采齐后生成全局 seq。

/// 用给定的引擎侧输入装一帧（`Ctx` 锁内调；引擎侧须在锁外先取好，见 [`EngineFrameInput::collect`]）。
/// 测试直接构造任意对局快照喂进来，不必再写假的 `TrackerLike`。
#[cfg(test)]
#[must_use]
pub fn build_frame_with(
    c: &ShellState,
    settings: crate::settings_state::FrameSettings,
    engine: EngineFrameInput,
    seq: i64,
    data: &DataPlane,
) -> crate::state::StateFrame {
    let shell = ShellFrameInput::collect(c, settings, &engine.hs, data);
    compose_frame(engine, shell, seq, data)
}

pub use crate::engine_host::{EngineFrameInput, EngineHsInput};

/// 帧的壳层侧输入（S5：`Ctx` 锁内只抄这些，对局快照与序列化都在锁外）。
#[derive(Debug)]
pub struct ShellFrameInput {
    /// 主播模式的脱敏文案（对手 / 对手 {n}）；`None` = 不脱敏
    mask: Option<(String, String)>,
    hs: hm_contract::types::HsVM,
    lang: String,
    /// 脱敏后的设置分片（按修订号记忆化：命中时只克隆 `Arc`）
    settings: (u64, std::sync::Arc<Value>),
    /// 状态页健康汇总要读的设置开关（`AppState.status`）
    status_flags: hm_domain::status_input::StatusFlags,
    /// 状态页整页 / 首启引导要读的其余设置（`StatusVM.page` / `.onboarding`）
    page_settings: hm_domain::status_page::StatusPageSettings,
    /// 安装目录 `client.config` 读改写失败的原文（状态页「日志大小上限」一行，不进 `hs`）
    client_config_error: Option<hm_contract::types::HostErrorVM>,
    /// 悬浮层阶段机要读的设置开关（`AppState.overlay`）
    overlay_flags: hm_core::overlay_vm::OverlayFlags,
}

impl ShellFrameInput {
    /// 在壳层锁内调：只抄壳层字段；设置与引擎快照由调用方预先采齐。
    #[must_use]
    pub fn collect(
        c: &ShellState,
        settings: crate::settings_state::FrameSettings,
        engine: &EngineHsInput,
        data: &DataPlane,
    ) -> Self {
        ShellFrameInput {
            hs: build_hs_vm_with(c, &settings.hs, engine, data),
            mask: settings.mask,
            lang: settings.lang,
            settings: settings.shard,
            status_flags: settings.status_flags,
            page_settings: settings.page_settings,
            client_config_error: c.onboard.client_config_error.clone(),
            overlay_flags: settings.overlay_flags,
        }
    }
}

/// 悬浮层阶段机读的设置开关（`Ctx` 锁内抄，微秒级）。键名与 TS 渲染层读的 `state.settings.*` 一致；
/// `showBgPanel` 照 TS `bgPanelShouldShow` 的 `!== false`（缺省按开）。
#[cfg(test)]
pub(crate) use crate::settings_state::overlay_flags_of;

/// 两侧输入 + 数据面 → 一帧（两把锁外做：叠查表、主播脱敏、热帧序列化）。
///
/// 对局态来自 [`crate::engine::Engine::state_snapshot`]（`hm_core::tracker`）；
/// 数据面（`cardsDb` / `cloud` / `metaStats` 三片 / 两个 revision / `hs` 里的竞技场与
/// 落库队列字段）由 [`crate::stores::Stores`] 提供，全部**按版本号记忆化**。
///
/// 分片直接带 revision 出来：`metaStats` / `metaStatsSources` / `cloud` 用存储层
/// 记忆化的版本号（键没变 → 同一个 `Arc<Value>`），`settings` 用 `SettingsStore` 的修订号
/// （脱敏副本按修订号记忆化）、`bgPool` 用引擎的池身份、`metaStatsSample` 用布尔值本身——
/// 都不再每帧克隆 + 序列化取指纹。热帧里不再夹着分片，广播时不必再拆一次。
///
/// 热帧**只序列化一次**：数据面按字段叠进同一份类型化 `AppState`，
/// 由 [`crate::state::hot_frame_body`] 直接写成 JSON。S5 起这一步连 `Ctx` 锁都不持。
/// 只给部分窗口的字段（`scoped_fields`）单独序列化后按受众拼回（r10-gaps-b 按窗口裁剪）：
/// `hot_json` 是全量，`views` 是各受众收的裁剪版（悬浮层 / 面板、没声明受众的主窗，以及声明了主窗投影的 hm-ui 主窗——
/// 后者只收 `hm_contract::ipc::MAIN_PROJECTION_KEYS`，分片同样只收表里的，见 [`crate::state`] 模块头「订阅时声明受众」）。
#[must_use]
pub fn compose_frame(
    engine: EngineFrameInput,
    shell: ShellFrameInput,
    seq: i64,
    data: &DataPlane,
) -> crate::state::StateFrame {
    use crate::state::ShardValue;
    let EngineFrameInput {
        mut snapshot,
        local_player_name,
        bg_pool_shard,
        bg_pool: pool_vm,
        bg_session_pins,
        cards,
        spell_results_lost,
        history_gap,
        unknown_counters,
        unreachable_counters,
        client_table,
        ..
    } = engine;
    // 构筑云统计的入参就取这一份快照（叠查表 / 脱敏之前取，与引擎口径逐字段相同）
    // 存储与云端只能在锁外读，于是锁外整片取好、这里按键叠（TS 在 `buildState` 里就地读 store）
    attach_store_lookups(&mut snapshot, &data.lookups);
    // 对手传说组提示：本机表锁外取好，卡名取引擎手上的不可变卡库快照
    // （WP-2B 适配：compose_frame 在锁外、拿不到 Ctx，卡库随 EngineFrameInput 在引擎锁内采集）
    attach_arena_package_hints(&mut snapshot, &data.arena_packages, cards.as_deref());
    // 出口脱敏必须是这一层的最后一步：oppMmr / playerName 刚在上一行叠上去（TS main.ts 同序）
    if let Some((opponent, opponent_n)) = shell.mask {
        let labels = hm_domain::streamer::MaskLabels {
            opponent,
            opponent_n: Some(opponent_n),
            my_name: local_player_name,
        };
        hm_domain::streamer::mask_opponent_names(&mut snapshot, &labels);
    }
    // 引擎侧已按池身份给出分片；直接构造的输入（测试）按内容取指纹
    let bg_pool = snapshot.bg_pool.take();
    let bg_pool_shard = bg_pool_shard.unwrap_or_else(|| {
        ShardValue::by_content(serde_json::to_value(&bg_pool).expect("BgPoolVM 是契约结构体"))
    });
    // `hs` / `cardsDb` 由契约类型序列化：字段集就是 `HsVM` / `CardsDbVM` 的字段集
    snapshot.hs = shell.hs;
    // 数据面
    snapshot.cards_db = data.cards_db.clone();
    snapshot.matches_revision = data.matches_revision;
    snapshot.arena_revision = data.arena_revision;
    snapshot.lang = shell.lang;
    // 主窗壳的宿主 VM（健康汇总 / 竞技场上下文）与 `game.isArena`，读的都是本帧已叠好的字段
    attach_shell_vm(
        &mut snapshot,
        shell.status_flags,
        &shell.page_settings,
        shell.client_config_error.as_ref(),
        data,
    );
    // 悬浮层阶段机（场景 / 阶段标记 / 面板显隐 / 自动展开），读本帧已叠好的 `hs` / 对局态
    attach_overlay_vm(&mut snapshot, shell.overlay_flags, client_table);
    // 留牌贴牌舞台的逐格评分（门在上一步的 `overlay.panels.mulliganStage`），读 metaStats 分片
    attach_mulligan_stage(&mut snapshot, data);
    // 悬浮层计数徽章，读本帧 `counters` / `game` / `opp` / `deck` 与下发的那份设置分片
    attach_counter_badges(
        &mut snapshot,
        &shell.settings.1,
        spell_results_lost,
        history_gap,
        &unknown_counters,
        &unreachable_counters,
    );
    // 竞技场选秀悬浮层的展示投影，读本帧 `hs` 的三选一 / 重抽 / 侧车与设置分片里的两个开关
    attach_arena_draft(&mut snapshot, &shell.settings.1);
    // 原型云端胜率（`opp.archetype.cloudWr`）与对手面板 VM——读脱敏之后的对手名、本帧
    // `opp` / `secrets` / `game`、云统计分片与下发的那份设置分片
    attach_opp_panel(&mut snapshot, &shell.settings.1, &data.cloud.value);
    // 构筑·卡组面板的逐行口径与面板级 VM，读本帧 `deck` / `opp` / `game` / `hs` / `session`、
    // 下发的设置分片与 meta / 云统计分片原值
    attach_deck_panel(&mut snapshot, &shell.settings.1, data);
    // 战棋面板，读本帧已叠好云端 / 榜单并已脱敏的 `bg`、引擎带出的随从池（直接构造的输入退回
    // `snapshot.bg_pool`）与本局置顶、下发的那份设置分片
    attach_bg_panel(
        &mut snapshot,
        pool_vm.as_deref().or(bg_pool.as_ref()),
        &bg_session_pins,
        &shell.settings.1,
    );
    // 只给部分窗口的字段先摘下：其余字段照旧只序列化一次，再按受众拼回
    let scoped = scoped_fields(&mut snapshot);
    // seq 不进热帧（去重指纹要剥掉它），i18n 字典另走 `i18n` 事件：`hot_frame_body` 跳过。顺手记下各顶层字段的
    // 区间：只收部分顶层键的受众（声明了主窗投影的 hm-ui 主窗）按区间挑字段，不再序列化一遍
    let body = crate::state::hot_frame_body(&snapshot).unwrap_or_else(|e| {
        tracing::warn!("[broadcast] 热帧序列化失败：{e}");
        crate::state::HotBody::empty()
    });
    let hot = crate::state::assemble_scoped(&body, &scoped);
    let (settings_rev, settings) = shell.settings;
    // 皮肤 VM 随设置一起是低频分片，按皮肤输入指纹记忆化（皮肤键没变不重算、不重发）；
    // P3-4：设置分片没换（同修订号、同一个 Arc）时连指纹都不算
    let skin_shard = data.skin.shard(settings_rev, &settings);
    crate::state::StateFrame::new(
        seq,
        hot,
        snapshot.lang,
        vec![
            ("settings", ShardValue::versioned(settings_rev, settings)),
            ("metaStats", data.meta.clone()),
            ("metaStatsSources", data.meta_sources.clone()),
            (
                "metaStatsSample",
                ShardValue::versioned(
                    u64::from(data.meta_sample),
                    std::sync::Arc::new(Value::from(data.meta_sample)),
                ),
            ),
            ("cloud", data.cloud.clone()),
            ("bgPool", bg_pool_shard),
            ("skin", skin_shard),
        ],
    )
}

/// 一个受众字段的值 JSON（序列化失败按 `null` 下发并告警，同热帧的兜底口径）。
fn scoped_json<T: serde::Serialize>(key: &str, value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|e| {
        tracing::warn!("[broadcast] 热帧字段 {key} 序列化失败：{e}");
        "null".to_string()
    })
}

/// 悬浮层 / 独立面板收的 `status`：整页与首启引导是主窗专属，只留这两项（字段序同 `StatusVM`）。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct OverlayStatus<'a> {
    health: &'a hm_contract::types::StatusHealthVM,
    arena_context: bool,
}

/// 只发给部分窗口的顶层字段（按窗口裁剪；见 [`crate::state`] 模块头「按窗口裁剪」）：从快照上摘下、
/// 单独序列化，由 [`crate::state::assemble_scoped`] 按受众拼回热帧（按这里的顺序追加在末尾——与 `AppState` 末尾的
/// 字段序一致）。全量热帧（`get-state` / 事件回落 / 去重指纹）是各受众字段的并集；经每窗 Channel 收流的窗口只收
/// 自己那份。两类对称：
///
/// - 主窗专属：`status.page` / `status.onboarding`（状态页整页 + 首启引导，每帧 3–6 KB）——
///   悬浮层 / 独立面板的 `status` 只留 `health` / `arenaContext`；
/// - 悬浮层类专属（[`crate::state::ScopedField::overlay_only`]，主窗整键不带）：`overlay`（w4-host-overlay 的
///   `OverlayVM`）、`arenaDraft`（w5-host-arena 的 `ArenaDraftVM`，只在选秀界面帧里有值）。批 4 的 `counterBadges`（挂 `AppState` 末尾）合并时照 `overlay` 加一行：
///   `ScopedField::overlay_only("counterBadges", snapshot.counter_badges.take().map(|v| scoped_json("counterBadges", &v)))`。
///   批 4 O-02 的 `oppPanel`（对手面板）同此——主窗不画对手面板；`opp.archetype.cloudWr` 在 `opp`
///   里，各窗口都收。
///   批 4 O-01 的 `deckPanel`（w4-host-deckpanel：卡组面板告警行 / 底栏胶囊）同此。逐行口径挂在 `deck` / `opp` 里，
///   不裁剪（主窗卡组页也读 `deck`）。
///   批 5 的 `bgPanel`（O-05 战棋面板）同样一行；它只在有战棋 VM 的帧里有。
///
/// 声明了主窗投影的订阅（[`crate::state::FrameAudience::MainProjection`]，hm-ui 主窗包）不靠这里逐键登记：
/// 它只收 `hm_contract::ipc::MAIN_PROJECTION_KEYS` 里的顶层键，这里的悬浮层类字段与热帧主体里的对局态 7 键（`secrets` /
/// `grave` / `board` / `counters` / `effects` / `discover` / `bg`）一并不收，`status` 收整份（同主窗）。主窗订阅没声明受众时
/// 收 [`crate::state::FrameAudience::Main`] 这一份。
///
/// 键名写线上名（camelCase），与契约的 serde 名一致（`frame_scoped_fields_*` 用例对拍）。
fn scoped_fields(snapshot: &mut hm_contract::types::AppState) -> Vec<crate::state::ScopedField> {
    use crate::state::{FrameAudience, ScopedField};
    let mut out = Vec::new();
    if let Some(counters) = snapshot.counters.take() {
        // 徽章已经是宿主投影；悬浮层只额外读取血量胶囊的法力上限。
        let mana = serde_json::json!({
            "myMaxResources": counters.my_max_resources,
            "oppMaxResources": counters.opp_max_resources,
        });
        out.push(ScopedField {
            key: "counters",
            full: Some(scoped_json("counters", &counters)),
            views: vec![(FrameAudience::Overlay, Some(scoped_json("counters", &mana)))],
        });
    }
    if let Some(status) = snapshot.status.take() {
        let lite = scoped_json(
            "status",
            &OverlayStatus {
                health: &status.health,
                arena_context: status.arena_context,
            },
        );
        out.push(ScopedField {
            key: "status",
            full: Some(scoped_json("status", &status)),
            views: vec![(FrameAudience::Overlay, Some(lite))],
        });
    }
    out.push(ScopedField::overlay_only(
        "overlay",
        snapshot
            .overlay
            .take()
            .map(|vm| scoped_json("overlay", &vm)),
    ));
    // 悬浮层计数徽章同属悬浮层类：主窗帧不带
    out.push(ScopedField::overlay_only(
        "counterBadges",
        snapshot
            .counter_badges
            .take()
            .map(|badges| scoped_json("counterBadges", &badges)),
    ));
    // 竞技场选秀悬浮层同属悬浮层类：舞台与独立竞技场窗读，主窗帧不带
    out.push(ScopedField::overlay_only(
        "arenaDraft",
        snapshot
            .arena_draft
            .take()
            .map(|vm| scoped_json("arenaDraft", &vm)),
    ));
    // 对手面板同属悬浮层类：主窗不画对手面板
    out.push(ScopedField::overlay_only(
        "oppPanel",
        snapshot
            .opp_panel
            .take()
            .map(|panel| scoped_json("oppPanel", &panel)),
    ));
    // 构筑·卡组面板的面板级 VM（告警行 / 底栏胶囊）同属悬浮层类：主窗帧不带
    out.push(ScopedField::overlay_only(
        "deckPanel",
        snapshot
            .deck_panel
            .take()
            .map(|vm| scoped_json("deckPanel", &vm)),
    ));
    // 战棋面板同属悬浮层类：主窗帧不带；非战棋局本帧没有这个键
    out.push(ScopedField::overlay_only(
        "bgPanel",
        snapshot
            .bg_panel
            .take()
            .map(|panel| scoped_json("bgPanel", &panel)),
    ));
    out
}

/// 主窗壳的宿主 VM：`status`（状态页健康汇总 + 竞技场上下文，[`hm_domain::status`]）与
/// `game.isArena`。纯计算：`hs` / `cardsDb` / `game` 取本帧快照，`cloud` 两项读云统计分片原值
/// （TS 读 `state.cloud?.degraded` / `archetypesStale`，关着时分片是 `null`），「活动集里有竞技场局」
/// 读锁外查表面的战绩投影。
///
/// 同一次还给出状态页整页（`status.page`）与首启引导（`status.onboarding`）——额外读设置里那几项
/// （`page_settings`，壳层段在 `Ctx` 锁内抄好）、本帧的 `session` 与云统计分片的 `archetypesPatch`。全部是本帧
/// 已有字段的纯函数（不读时钟），内容不变时热帧去重照常生效。`client.config` 的失败原文同样由壳层段抄好，只进
/// 状态页那一行。
fn attach_shell_vm(
    snapshot: &mut hm_contract::types::AppState,
    flags: hm_domain::status_input::StatusFlags,
    page_settings: &hm_domain::status_page::StatusPageSettings,
    client_config_error: Option<&hm_contract::types::HostErrorVM>,
    data: &DataPlane,
) {
    let cloud: &Value = &data.cloud.value;
    let cloud_flag = |key: &str| cloud.get(key).and_then(Value::as_bool).unwrap_or(false);
    let is_arena = hm_contract::game_type::is_arena_type(snapshot.game.game_type.as_deref());
    snapshot.game.is_arena = is_arena.then_some(true);
    let status = hm_domain::status::status_vm(
        &hm_domain::status_input::StatusInput {
            hs: &snapshot.hs,
            cards_db: &snapshot.cards_db,
            game: &snapshot.game,
            flags,
            cloud_degraded: cloud_flag("degraded"),
            archetypes_stale: cloud_flag("archetypesStale"),
            archetypes_patch: cloud.get("archetypesPatch").and_then(Value::as_str),
            has_arena_match: data
                .lookups
                .matches
                .iter()
                .any(|m| hm_contract::game_type::is_arena_type(m.game_type.as_deref())),
            client_config_error,
        },
        &hm_domain::status_page::StatusPageExtras {
            settings: page_settings,
            session: snapshot.session.as_ref(),
        },
    );
    snapshot.status = Some(status);
}

/// 悬浮层阶段机（[`hm_core::overlay_vm`]）：`AppState.overlay`。纯计算，读本帧已叠好的
/// `hs`（场景 / 三选一 / SetDraftMode）、`game` / `deck` / `opp` / `bg`、引擎带出的客户端牌桌状态与壳层段抄好的
/// 设置开关；不读时钟，内容不变时热帧去重照常生效。
///
/// 选秀界面判定用竞技场域那一份（`hm_data::arena_pick_score::arena_draft_active` 与 `policy::overlay_scene_flags`
/// 第二项同义，输入换成本帧 `hs.arenaOffer`——与 TS `renderArenaDraftPanel` 读的同一片），再按
/// `arena_draft_panel_visible` 扣掉对局中。窗口整扇显隐仍归 `policy` / `overlay.rs`，本 VM 只管窗口里的面板。
///
/// 帧按窗口裁剪（主窗不需要这一片）由帧组装 / 广播段决定，这里只负责叠上。
fn attach_overlay_vm(
    snapshot: &mut hm_contract::types::AppState,
    flags: hm_core::overlay_vm::OverlayFlags,
    client_table: hm_core::overlay_vm::ClientTable,
) {
    use hm_data::arena_pick_score::{arena_draft_active, arena_draft_panel_visible};
    let hs = &snapshot.hs;
    let drafting = arena_draft_active(
        hs.scene.as_deref(),
        hs.arena_offer.as_ref().map_or(0, |o| o.cards.len()),
        hs.arena_draft_mode.as_deref(),
    );
    let vm = hm_core::overlay_vm::overlay_vm(&hm_core::overlay_vm::OverlayInput {
        game: &snapshot.game,
        hs,
        deck: snapshot.deck.as_ref(),
        opp: &snapshot.opp,
        has_bg: snapshot.bg.is_some(),
        arena_draft_ui: arena_draft_panel_visible(drafting, snapshot.game.in_game),
        client_table,
        flags,
    });
    snapshot.overlay = Some(vm);
}

/// 留牌舞台整排无留牌率诊断（真机缺陷 #9）上次记过的候选（同一组只记一次）。
static LAST_MULLIGAN_MISS: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// 留牌贴牌舞台的逐格评分（[`hm_core::overlay_stage::mulligan_stage_vm`]）：`AppState.overlay.mulligan`。
///
/// 只在 `overlay.panels.mulliganStage` 为真时给（门由 [`attach_overlay_vm`] 判好，这里不重判）。评分读的是下发给渲染层的
/// 同一组分片——`metaStats` / `metaStatsSources` / `metaStatsSample` 与云统计分片的 `constructed`（`aggregate` 定可信，
/// 整段给「留牌一句」的来源句，TS `mulliganAdvice` 读的就是这几项）——所以要在数据面到手之后叠，不能放进对局态
/// VM。纯计算、不读时钟。
fn attach_mulligan_stage(snapshot: &mut hm_contract::types::AppState, data: &DataPlane) {
    let Some(overlay) = snapshot.overlay.as_mut() else {
        return;
    };
    if !overlay.panels.mulligan_stage {
        return;
    }
    let hand = snapshot
        .deck
        .as_ref()
        .and_then(|d| d.mulligan_hand.as_deref())
        .unwrap_or_default();
    // 第十四轮 D26：战绩页留牌统计卡（`hm_data::matches::insights::mulligan_summary`）在出厂视图（不筛选、活动集）里
    // 有没有这套卡组——同一个卡组认法（牌表指纹，`MatchLite::shares_deck_list`）、同一个计入门槛
    // （`MatchLite::mulligan_stats`）。查表面在帧外按修订算好，这里只剩字符串比较
    let has_local = snapshot
        .deck
        .as_ref()
        .and_then(|d| d.code.as_deref())
        .filter(|c| !c.is_empty())
        .is_some_and(|code| {
            let fingerprint = hm_core::deckstring::deck_list_fingerprint(Some(code));
            data.lookups
                .matches
                .iter()
                .any(|m| m.mulligan_stats && m.shares_deck_list(code, fingerprint.as_deref()))
        });
    overlay.mulligan =
        hm_core::overlay_stage::mulligan_stage_vm(&hm_core::overlay_stage::MulliganStageInput {
            hand,
            meta: &data.meta.value,
            sources: &data.meta_sources.value,
            sample: data.meta_sample,
            // r14「留牌一句」的云统计来源句（TS `metaSampleSuffix` 读 `state.cloud.constructed`）
            cloud: Some(&*data.cloud.value),
            has_local,
        });
    // 真机缺陷 #9 诊断：整排无留牌率时记一次原因与云端构筑摘要（同一组候选只记一次，热帧不重复）
    let Some(miss) = overlay.mulligan.as_ref().and_then(|m| m.miss.as_ref()) else {
        return;
    };
    let ids: Vec<&str> = hand.iter().map(|c| c.card_id.as_str()).collect();
    let key = ids.join(",");
    let mut last = LAST_MULLIGAN_MISS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if *last == key {
        return;
    }
    let constructed = data.cloud.value.get("constructed");
    let field = |k: &str| {
        constructed
            .and_then(|c| c.get(k))
            .map_or_else(|| "无".to_owned(), Value::to_string)
    };
    tracing::info!(
        "[overlay] 留牌舞台整排无留牌率（{miss:?}）：构筑摘要 环境 {} 聚合 {} 原型 {}，metaStats {} 条，候选 {key}",
        field("format"),
        field("aggregate"),
        field("archetypeId"),
        data.meta.value.as_object().map_or(0, serde_json::Map::len)
    );
    *last = key;
}

/// 悬浮层计数徽章（[`hm_core::counters::badges`]）：`AppState.counterBadges`，宿主每帧恒给
/// （计数器模块关着 / 本帧没有 `counters` 时为空表）。纯计算，读本帧已叠好的 `counters` / `game` / `opp` / `deck`
/// 与下发给渲染层的那份脱敏设置分片（`showCounters` / `counterModes` / `clickThroughLocked` 都不是密钥），
/// 以及引擎锁内带出的两侧「施放结果丢失」、本局历史缺口与「不知道」的计数（快照里都没有）；
/// 另有自动档按本局模式的可用卡池收起的计数（`Tracker::unreachable_counters`，快照里同样没有）；
/// 不读时钟，内容不变时热帧去重照常生效。渲染层的「+N」展开态是窗口里的会话记忆，不进宿主。
fn attach_counter_badges(
    snapshot: &mut hm_contract::types::AppState,
    settings: &Value,
    (mine_lost, opp_lost): (bool, bool),
    history_gap: Option<hm_core::counters::badges::HistoryGap>,
    unknown: &[hm_core::counters::badges::UnknownCounter],
    unreachable: &[hm_core::counters::badges::UnreachableCounter],
) {
    use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings};
    let settings = BadgeSettings::from_settings_json(settings);
    let badges = counter_badges(
        &BadgeInput::from_state(snapshot, &settings)
            .with_spell_results_lost(mine_lost, opp_lost)
            .with_history_gap(history_gap)
            .with_unknown(unknown)
            .with_unreachable(unreachable),
    );
    snapshot.counter_badges = Some(badges);
}

/// 竞技场选秀悬浮层（[`hm_data::arena::draft_view`]）：`AppState.arenaDraft`。只在选秀界面进行中且
/// 不在对局时给（与 [`attach_overlay_vm`] 的 `arena_draft_ui` 同一判定，即 `overlay.panels.arenaStage` / `solo.arena`
/// 为真的那些帧），其余帧缺省。纯计算：读本帧 `hs.arenaOffer` / `hs.arenaRedraft` / `hs.memReader` 与下发给渲染层的
/// 那份设置分片（`memoryReaderEnabled` 按真值判、`cloudStatsEnabled` 只认显式 `false`，同 TS `arena.ts`）；不读时钟，
/// 内容不变时热帧去重照常生效。舞台几何与格内字号归 `hm-ui`，不在这里。
fn attach_arena_draft(snapshot: &mut hm_contract::types::AppState, settings: &Value) {
    use hm_data::arena::draft_view::{arena_draft_vm, ArenaDraftInput};
    use hm_data::arena_pick_score::{arena_draft_active, arena_draft_panel_visible};
    let hs = &snapshot.hs;
    let drafting = arena_draft_active(
        hs.scene.as_deref(),
        hs.arena_offer.as_ref().map_or(0, |o| o.cards.len()),
        hs.arena_draft_mode.as_deref(),
    );
    if !arena_draft_panel_visible(drafting, snapshot.game.in_game) {
        snapshot.arena_draft = None;
        return;
    }
    let flag = |key: &str| settings.get(key).and_then(Value::as_bool);
    let vm = arena_draft_vm(&ArenaDraftInput {
        offer: hs.arena_offer.as_ref(),
        redraft: hs.arena_redraft.as_ref(),
        mem_reader: hs.mem_reader.as_ref(),
        memory_reader_enabled: flag("memoryReaderEnabled") == Some(true),
        cloud_stats_enabled: flag("cloudStatsEnabled") != Some(false),
    });
    snapshot.arena_draft = Some(vm);
}

/// 构筑对手面板（[`hm_core::opp_panel`]）：先给对手原型叠云端环境胜率（`opp.archetype.cloudWr`，
/// 进热帧、各窗口都收），再算 `AppState.oppPanel`（宿主每帧恒给，只发悬浮层类窗口，见 [`scoped_fields`]）。
///
/// 纯计算，读本帧已叠好的 `opp`（历史交手已叠、对手名已按主播模式脱敏——所以必须在 `mask_opponent_names` 之后）、
/// `secrets` / `game`，云统计分片原值（TS 读 `state.cloud?.archetypes` / `.constructed`，关着时分片是 `null`）与下发给
/// 渲染层的那份脱敏设置分片（`uiMode` / `show*` / `overlayPreview` 都不是密钥）；不读时钟，内容不变时热帧去重照常生效。
fn attach_opp_panel(snapshot: &mut hm_contract::types::AppState, settings: &Value, cloud: &Value) {
    use hm_core::deck_panel::IngestAlertFlags;
    use hm_core::opp_panel::{cloud_wr_of, opp_panel_vm, CloudSlice, OppPanelFlags, OppPanelInput};
    if let Some(archetype) = snapshot.opp.archetype.as_mut() {
        archetype.cloud_wr = cloud_wr_of(archetype, cloud);
    }
    let panel = opp_panel_vm(&OppPanelInput {
        opp: &snapshot.opp,
        secrets: snapshot.secrets.as_ref(),
        game: &snapshot.game,
        slice: CloudSlice::from_cloud_json(cloud),
        flags: OppPanelFlags::from_settings_json(settings),
        // r14 `oppPanel.ingestAlerts`：读叠好的 `game` / `hs`（`attach_shell_vm` 之后才有 `hs.logIngestError`）
        ingest: IngestAlertFlags::of(&snapshot.game, &snapshot.hs),
    });
    snapshot.opp_panel = Some(panel);
}

/// 悬浮层构筑·卡组面板（[`hm_core::deck_panel`]）：`deck` / `opp` 的逐行口径（抽牌概率、meta 胜率、
/// 联动、显示已抽过滤与灰显、牌库已知牌与手牌标签）与 `AppState.deckPanel`（告警行、底栏胶囊；宿主每帧恒给）。
///
/// 纯计算、锁外：设置读下发给渲染层的那份脱敏分片（四项开关都不是密钥）；meta 胜率按卡 id 在 `metaStats` /
/// `metaStatsSources` 分片原值里多键回查（只查本帧卡组行，不反序列化整张表），云统计来源句读 `cloud` 分片的
/// `constructed`。不读时钟，内容不变时热帧去重照常生效。必须在 `attach_shell_vm` 之后（读叠好的 `hs`）。
fn attach_deck_panel(
    snapshot: &mut hm_contract::types::AppState,
    settings: &Value,
    data: &DataPlane,
) {
    use hm_core::deck_panel::{DeckPanelSettings, MetaTables};
    let meta = MetaTables {
        stats: Some(&*data.meta.value),
        sources: Some(&*data.meta_sources.value),
        sample: data.meta_sample,
        cloud: Some(&*data.cloud.value),
    };
    hm_core::deck_panel::attach_deck_panel(
        snapshot,
        DeckPanelSettings::from_settings_json(settings),
        &meta,
    );
}

/// 战棋面板（[`hm_core::bg::panel`]）：`AppState.bgPanel`，本帧有战棋 VM 时给（只发悬浮层类窗口）。
/// 读本帧已叠好云端场均 / 英雄候选 / 对手 MMR 并已脱敏的 `bg`、随从池、`session` / `game`、宿主内存里的本局置顶，以及
/// 下发给渲染层的那份脱敏设置分片（置顶三键 / 云统计开关 / 切片 / 今日会话开关都不是密钥）。纯计算、不读时钟，内容不变时
/// 热帧去重照常生效；渲染层的折叠 / 展开 / 种族筛选是窗口里的视图状态，不进宿主。
fn attach_bg_panel(
    snapshot: &mut hm_contract::types::AppState,
    pool: Option<&hm_contract::bg::BgPoolVM>,
    session_pins: &hm_core::bg::panel::BgPins,
    settings: &Value,
) {
    use hm_core::bg::panel::{bg_panel_vm, BgPanelInput, BgPanelSettings};
    use hm_core::deck_panel::IngestAlertFlags;
    let settings = BgPanelSettings::from_settings_json(settings);
    let panel = snapshot.bg.as_ref().map(|bg| {
        bg_panel_vm(&BgPanelInput {
            bg,
            pool,
            session: snapshot.session.as_ref(),
            turn: snapshot.game.turn,
            game_type: snapshot.game.game_type.as_deref(),
            session_pins,
            settings: &settings,
            // 告警行读叠好的 `game` / `hs`（`attach_shell_vm` 之后才有 `hs.logIngestError`）
            ingest: IngestAlertFlags::of(&snapshot.game, &snapshot.hs),
        })
    });
    snapshot.bg_panel = panel;
}

/// 对手传说组提示：竞技场对局里按本机「传说 → 组卡」表叠 `opp.arenaPackageHints`。
///
/// 判定是 hm-data 的纯函数 [`hm_data::arena::packages::arena_package_hints`]；这里只取对手打出过的牌、
/// 查卡面。非竞技场对局 / 表为空 / 没有命中时不填（缺省）。
fn attach_arena_package_hints(
    snapshot: &mut hm_contract::types::AppState,
    index: &hm_data::arena::packages::ArenaPackageIndex,
    cards: Option<&hm_data::cards::CardsDb>,
) {
    snapshot.opp.arena_package_hints = None;
    if index.is_empty()
        || !hm_contract::game_type::is_arena_type(snapshot.game.game_type.as_deref())
        || snapshot.opp.played.is_empty()
    {
        return;
    }
    let played: Vec<&str> = snapshot
        .opp
        .played
        .iter()
        .map(|c| c.card_id.as_str())
        .collect();
    let lookup = |id: &str| {
        let card = cards?.get(id)?;
        Some(hm_contract::types::CardLiteVM {
            card_id: id.to_string(),
            name: card.name.clone(),
            cost: card.cost,
            rarity: card.rarity.clone(),
            ..hm_contract::types::CardLiteVM::default()
        })
    };
    let hints = hm_data::arena::packages::arena_package_hints(index, &played, &lookup);
    if !hints.is_empty() {
        snapshot.opp.arena_package_hints = Some(hints);
    }
}

/// 一帧里的数据面快照（在 `Ctx` 锁**之外**算好再传进 [`ShellFrameInput::collect`] / [`compose_frame`]）。
///
/// 进 `hs` / `cardsDb` 的字段一律是契约类型：[`build_hs_vm_with`] 按结构体字面量逐字段
/// 填 `HsVM`，漏一个字段编译不过；手拼 `Map` 时代那种「数据面没带、帧里静默缺键」不再可能。
#[derive(Debug, Clone, Default)]
pub struct DataPlane {
    /// `AppState.cardsDb`（含 source / build / status / 下载进度）
    pub cards_db: hm_contract::types::CardsDbVM,
    /// `AppState.cloud`（`buildCloudState` 的记忆化口径，带 revision）
    pub cloud: crate::state::ShardValue,
    /// `AppState.metaStats`（带 revision）
    pub meta: crate::state::ShardValue,
    /// `AppState.metaStatsSources`（带 revision）
    pub meta_sources: crate::state::ShardValue,
    /// `AppState.metaStatsSample`
    pub meta_sample: bool,
    pub matches_revision: i64,
    pub arena_revision: i64,
    /// `hs.arenaSeason`
    pub arena_season: hm_contract::types::ArenaSeasonVM,
    /// `hs.arenaRunsTotal`（全量轮次数，不限赛季窗口）
    pub arena_runs_total: i64,
    /// `hs.pendingMatchWrites`
    pub pending_match_writes: Option<hm_contract::types::PendingMatchWritesVM>,
    /// `hs.lostMatches`（C8）
    pub lost_matches: Option<hm_contract::types::LostMatchesVM>,
    /// `hs.arenaDraftMode`
    pub arena_draft_mode: Option<String>,
    /// `hs.arenaOffer`（内存三选一候选 + `arena_pick_score` 评分）
    pub arena_offer: Option<hm_contract::types::ArenaOfferVM>,
    /// `hs.cloudStatsUpdatedAt` / `FetchedAt` / `StaleAt`
    pub cloud_stats_updated_at: Option<i64>,
    pub cloud_stats_fetched_at: Option<i64>,
    pub cloud_stats_stale_at: Option<i64>,
    /// `hs.cardSetsDegraded`
    pub card_sets_degraded: bool,
    /// `hs.updateSourceConfigured`（内嵌更新源 `update::BUNDLED_UPDATE_REPO` / 环境变量解析得出）。
    ///
    /// **不在 `Ctx` 里**：`update_repo` 挂在 `AppContext` 上，而 [`build_hs_vm_with`] 只拿得到
    /// 锁内状态——早先的缺口（状态页恒显示「更新源未配置」），已随数据面补上。
    pub update_source_configured: bool,
    /// 四个存储的存档问题（设置那一份由 [`build_hs_vm_with`] 自己加）
    pub store_issues: Vec<hm_contract::types::StoreIssue>,
    /// `hs.loopHealth`（住在 `AppContext` 上而不在 `Ctx` 里，所以随数据面带进锁内）
    pub loop_health: hm_contract::types::LoopHealthVM,
    /// 壳层状态：三个集成的状态 + 独立卡组面板存活
    pub shell: crate::context::ShellPlane,
    /// `hs.restoreNotice`：本次启动「从备份恢复」的换入结论（首帧 toast）
    pub restore_notice: Option<hm_contract::types::RestoreNoticeVM>,
    /// 锁外取好的查表面（卡组战绩 / 重逢战绩 / 发现胜率 / 战棋云端英雄 / 官方榜）
    pub lookups: std::sync::Arc<StoreLookups>,
    /// 侧车牌集帧计数的已发布快照（`hs.memReader.arenaDeckFrameStats`）。
    ///
    /// 原先 `build_hs_vm` 在 `Ctx` 锁内去取进程级 static 的锁；现在住在
    /// [`crate::stores::Stores`] 里、随数据面在锁外取。
    pub arena_deck_frame_stats: Option<crate::arena_mem_deck::ArenaDeckFrameStats>,
    /// `hs.arenaRedraft`：地下竞技场输后重抽的整副排序
    pub arena_redraft: Option<hm_contract::types::ArenaRedraftVM>,
    /// 本机「传说 → 组卡」表的查表索引（`opp.arenaPackageHints` 的数据源）
    pub arena_packages: std::sync::Arc<hm_data::arena::packages::ArenaPackageIndex>,
    /// `hs.netHealth`（离线快照模式 / 国服官网卡库兜底不可用）
    pub net_health: Option<hm_contract::types::NetHealthVM>,
    /// 皮肤分片的记忆化（[`AppContext::skin_shards`]）：[`compose_frame`] 按本帧的设置分片取 `skin` 分片
    pub skin: std::sync::Arc<crate::skin_vm::SkinShardCache>,
}

impl DataPlane {
    /// 在 `Ctx` 锁外采一帧（TS `buildState` 里对 store 的那一批读）。
    ///
    /// 竞技场键与三选一候选来自本帧已经捕获的引擎输入，不另读其它修订的事实。
    #[must_use]
    pub fn collect(ctx: &AppContext, engine: &EngineFrameInput) -> Self {
        let cloud_input = ctx.read_settings(|c| crate::stores::CloudShardInput::of(&c.settings));
        let cloud_enabled = cloud_input.enabled;
        // 竞技场对局：metaStats 叠当前模式 + 职业的竞技场胜率
        let arena_meta = hm_data::arena::runs::arena_mode_from_game_type(
            engine.snapshot.game.game_type.as_deref(),
        )
        .map(|mode| crate::stores::ArenaMetaInput {
            mode,
            hero_class: engine.snapshot.game.my_class.clone(),
            cloud_enabled,
        });
        let stores = ctx.stores();
        let cloud = stores.cloud_snapshot();
        let matches = stores.match_snapshot();
        let (cards_db, cards) = stores.cards_frame_view();
        let cards_revision = cards_db.revision;
        let arena_view =
            stores.arena_runs_view_at(&cloud, &matches, cards_revision, &cards, cloud_enabled);
        let updated_at = cloud.state.stats_updated_at.map(|v| v as i64);
        let fetched_at = cloud.state.stats_fetched_at.map(|v| v as i64);
        let stale_at = cloud.state.stats_stale_at.map(|v| v as i64);
        Self {
            cards_db,
            cloud: stores.cloud_shard_at(&cloud, &cloud_input),
            meta: stores.meta_shard_at(&cloud, arena_meta.as_ref()),
            meta_sources: stores.meta_sources_shard_at(&cloud, arena_meta.as_ref()),
            meta_sample: hm_data::meta::meta_stats_sample_flag(
                cloud.meta.is_empty(),
                cloud.meta.is_sample(),
            ),
            matches_revision: matches.revision as i64,
            arena_revision: stores.arena_revision(),
            arena_season: arena_view.season_vm.clone(),
            arena_runs_total: arena_view.rows.len() as i64,
            pending_match_writes: stores.pending_match_writes_vm(),
            lost_matches: stores.lost_matches_vm(),
            arena_draft_mode: stores.arena().draft_mode(),
            arena_offer: stores.build_arena_offer_at(
                &cloud,
                cards_revision,
                &cards,
                &arena_offer_input(&engine.hs),
                cloud_enabled,
            ),
            cloud_stats_updated_at: updated_at,
            cloud_stats_fetched_at: fetched_at,
            cloud_stats_stale_at: stale_at,
            card_sets_degraded: cards.arena_sets_status().degraded,
            update_source_configured: crate::update::update_source_configured(ctx.update_repo()),
            store_issues: stores.store_issues(),
            loop_health: ctx.supervisor().vm(),
            shell: ctx.shell_plane(),
            restore_notice: stores.restore_notice_vm(),
            lookups: stores.state_lookups_at(&cloud, &matches),
            arena_deck_frame_stats: stores.arena_deck_frame_stats(),
            arena_redraft: stores
                .arena()
                .is_redrafting()
                .then(|| arena_view.redraft.clone())
                .flatten(),
            arena_packages: stores.arena_package_index(),
            net_health: stores.net_health_vm(),
            skin: std::sync::Arc::clone(ctx.skin_shards()),
        }
    }
}

// 独立卡组面板的存活记账已搬到 `crate::windows::note_extra_deck_window`（WP-2C W4 / P4-3：
// windows 的 `Destroyed` 回调不再向上引用 app）。

/// `AppState.hs`（状态页的数据源，类型化 `HsVM`）：`Ctx` 的壳层字段、引擎那四项（锁外先取好）
/// 与数据面合成。
///
/// 在 `Ctx` 锁内调，引擎那四项由调用方在引擎锁内先取好（[`EngineHsInput::collect`]，不得在 `Ctx` 锁内取）：
/// 生产两个调用点 [`ShellFrameInput::collect`]（帧）与诊断快照都是这个顺序。原先经 `c.tracker` 现取引擎的
/// 迁移期适配 `build_hs_vm` 已删。
///
/// **结构体字面量逐字段写全、不用 `..Default::default()`**：`HsVM` 新增字段时这里编译不过，
/// 逼着装配方想清楚它从哪来——TD-01 那次 9 个字段就是在手拼 `Map` 上静默丢掉的。
#[must_use]
pub fn build_hs_vm_with(
    c: &ShellState,
    settings: &crate::settings_state::HsSettings,
    engine: &EngineHsInput,
    data: &DataPlane,
) -> hm_contract::types::HsVM {
    // 存档问题：四个存储 + settings（TS `storeIssuesOf` 同序）
    let mut issues = data.store_issues.clone();
    issues.extend(settings.issues.clone());
    let integrations =
        data.shell
            .integrations
            .hs_fields(crate::integrations::IntegrationsEnabled {
                obs: settings.obs_enabled,
                twitch: settings.twitch_enabled,
                http_overlay: settings.http_overlay_enabled,
            });
    let obs_secret_issue = settings.obs_secret_issue;
    let twitch_secret_issue = settings.twitch_secret_issue;
    // ── 引擎侧的四项（`engine`，引擎锁内先取好）──
    // （`arenaDraftMode` 不在这里：TS `buildState` 取的是 `arenaStore.draftMode()`，
    //   即数据面那一份——引擎解析出的 `SetDraftMode` 经 `Stores::on_arena_event` 进的
    //   正是它，两者同源而后者带历史。）
    hm_contract::types::HsVM {
        app_version: Some(env!("CARGO_PKG_VERSION").to_string()),
        hs_path: Some(c.hs_install_dir.clone()).filter(|s| !s.is_empty()),
        logs_dir: c.watcher_logs_dir.clone(),
        scene: engine.scene.clone(),
        process_running: c.hs_process_running,
        process_detection_error: c.hs_process_detection_error.then_some(true),
        log_config_changed: c.log_config_changed.then_some(true),
        log_config_error: c.log_config_error.clone(),
        // `hm_core::log::tail::log_ingest_error_text(watcher 降级, 本局解析异常)`；
        // 引擎未装配时退回 `Ctx` 上那份（占位写入点）
        log_ingest_error: engine
            .log_ingest_error
            .clone()
            .or_else(|| c.log_ingest_error.clone()),
        // 常驻循环健康度：状态页据 restarts 露出「追踪线程已重启 N 次」
        loop_health: Some(data.loop_health.clone()),
        update_available: c.update_available.clone(),
        update_check_error: c.update_check_error.clone(),
        update_source_configured: data.update_source_configured,
        auto_launch_error: c.auto_launch_error.clone(),
        pending_match_writes: data.pending_match_writes.clone(),
        lost_matches: data.lost_matches.clone(),
        store_issues: (!issues.is_empty()).then_some(issues),
        obs_connected: integrations.obs_connected,
        obs_foreign_recording: integrations.obs_foreign_recording,
        obs_auth_error: integrations.obs_auth_error,
        obs_secret_issue,
        // TS `extraDeckWindowReady()` 不套 whenEnabled：没开面板就是 false
        extra_deck_window_ready: Some(data.shell.extra_deck_window_ready),
        twitch_connected: integrations.twitch_connected,
        twitch_auth_error: integrations.twitch_auth_error,
        twitch_secret_issue,
        obs_remote_blocked: integrations.obs_remote_blocked,
        http_overlay_ready: integrations.http_overlay_ready,
        http_overlay_error: integrations.http_overlay_error,
        http_overlay_token_reset: integrations.http_overlay_token_reset,
        cloud_stats_updated_at: data.cloud_stats_updated_at,
        cloud_stats_fetched_at: data.cloud_stats_fetched_at,
        cloud_stats_stale_at: data.cloud_stats_stale_at,
        mem_reader: engine
            .mem_reader
            .as_ref()
            .map(|m| with_arena_deck_frame_stats(m, data.arena_deck_frame_stats.clone())),
        hs_window: c.hs_window_vm.clone(),
        arena_runs_total: (data.arena_runs_total > 0).then_some(data.arena_runs_total),
        arena_season: Some(data.arena_season.clone()),
        arena_offer: data.arena_offer.clone(),
        arena_draft_mode: data.arena_draft_mode.clone(),
        card_sets_degraded: data.card_sets_degraded.then_some(true),
        catchup: engine.catchup.clone(),
        // 炉石在跑却没有输出对局日志
        logs_silent: c.onboard.hs_logs_silent.then_some(true),
        // 设置里的自定义安装目录没被采用的原因码
        hs_path_rejected: c.onboard.hs_path_reject.map(|r| r.code().into()),
        // 本次启动「从备份恢复」的换入结论（渲染层首帧 toast 一次）
        restore_notice: data.restore_notice.clone(),
        // 地下竞技场输后重抽的整副排序
        arena_redraft: data.arena_redraft.clone(),
        // 离线快照模式 / 国服官网卡库兜底不可用（状态页「网络」行）
        net_health: data.net_health.clone(),
        // 日志摄入故障的结构化形态（渲染层按 i18n 拼句，诊断串只进悬停）
        log_ingest_issues: (!engine.log_ingest_issues.is_empty())
            .then(|| engine.log_ingest_issues.clone()),
        // 注册失败的全部热键（设置页挂到各自那一行）
        hotkey_register_failures: (!c.hotkey_register_failures.is_empty())
            .then(|| c.hotkey_register_failures.clone()),
    }
}

/* ─────────────────────────────── 广播 ─────────────────────────────── */

// 投递 / 分发 / 去抖广播 / 设置合并写在 `crate::bus`（WP-2C 切法 B1，W3 收尾：调用方已直引，
// 这里只是本模块自用的 `use`）。建帧（`serial_frame`）与 flush 之后的上层副作用仍在本模块，经 [`install_bus_hooks`] 挂到总线上。
use crate::bus::{broadcast, dispatch_via, SerialFrame};

/// 把本模块的实现挂到总线上（B1：bus 不反向依赖 app）：建帧用 [`serial_frame`]；[`crate::bus::flush_now`] 投完一帧后跑
/// `after_flush_now`；[`broadcast`] 去抖到点后刷新悬浮层显隐。
///
/// [`boot`] 在托管 `AppContext` 之前调，此后任何广播都落得到；重复调是空操作。
pub fn install_bus_hooks(app: &AppHandle) {
    crate::bus::register_serial_frame(serial_frame);
    crate::bus::register_flush_hooks(
        app,
        crate::bus::FlushHooks::<tauri::Wry> {
            after_flush: after_flush_now,
            after_broadcast: crate::overlay::update_overlay_visibility,
        },
    );
}

/// [`crate::bus::flush_now`] 投完一帧之后的上层副作用（总线的 `after_flush` 钩子；顺序与搬迁前相同）。
fn after_flush_now(app: &AppHandle, ctx: &AppContext) {
    // 真局开局收回首启预览的临时解锁；托盘属于壳层编排，避免悬浮层反向依赖托盘。
    let in_game = ctx.engine().facts().in_game;
    if ctx.note_real_game(in_game) {
        crate::tray::sync_tray_menu(app);
        broadcast(app);
    }
    // 主窗原生标题栏跟皮肤的有效基底（UI5；明暗没变是空操作）
    crate::windows::sync_main_title_theme(app, ctx);
    // 网络任务仍在投递后启动；构筑上下文已在组帧前同步，首帧不会借用上一局的留牌率。
    crate::store_tasks::ensure_arena_class_stats(app);
    crate::store_tasks::ensure_cards_current(app);
    maybe_flash_turn(app);
}

/// 串行构建一帧（AR-14 / C1-13 / S5）。
///
/// 0. 取锁**之前**先把按版本号记忆化的两份重视图（竞技场轮次视图、查表面）建好
///    （[`crate::stores::Stores::prewarm_frame_memos`]）：版本号刚跳时的 O(轮次) /
///    O(活动集) 重建不再占着广播锁——早先 `get-state`、`renderer-ready` 补发与其它广播全排在它后面；
/// 1. 取广播锁——所有取 `seq` 的路径都在这把锁上排队；
/// 2. 克隆 actor 发布的完整对局快照（[`EngineFrameInput::collect`]），不等待引擎计算；
/// 3. 以同一引擎输入在锁内采数据面（`Ctx` 锁之外；第 0 步之后只剩记忆化命中。极少数「预热之后、取锁之前版本号又跳了」
///    的帧在锁内补建一次，换来的是 C1-13 的「新 seq 不带旧数据面」）；
/// 4. 依次采设置与壳层字段（[`ShellFrameInput::collect`]），采齐后由广播器生成全局 `seq`；
/// 5. 两把锁外叠查表、脱敏、序列化（[`compose_frame`]）。
///
/// S5 之前第 3～5 步整段在 `Ctx` 锁内（p95 约 4 ms），16 ms 的穿透轮询与跟窗都排在它后面。
/// 引擎发布槽与 `Ctx` 是依次取的、不嵌套；两步都在广播锁内，所以 seq 的先后 = 采快照的先后 =
/// 投递的先后：seq 更大的帧，引擎修订号不会更小（`wiring_tests` 并发压测断言）。
///
/// 数据面必须在广播锁**之内**采：早先放在取锁之前，两次并发构建时先采数据的
/// 那一次可能后拿到锁、拿到更大的 seq——「新 seq 带旧数据面」（更旧的 `matchesRevision` /
/// `arenaRevision` / `hs.pendingMatchWrites`），渲染层按 revision 变化触发的重拉多跑一轮。
///
/// 返回时广播锁仍持着：调用方在锁内 `flush` / 投递，投递顺序因此也与 seq 同序。
pub fn serial_frame(ctx: &AppContext, want_dict: bool) -> SerialFrame<'_> {
    prewarm_frame_memos(ctx);
    let mut broadcaster = ctx.broadcaster();
    let engine = EngineFrameInput::collect(ctx.engine());
    if ctx.read_settings(|c| c.settings.flag("cloudStatsEnabled")) {
        let input = constructed_cloud_input(
            crate::state::ConstructedCloudKeys::from_snapshot(&engine.snapshot),
            engine.cards.as_deref(),
        );
        // 仅更新请求与内存投影，不执行 HTTP/磁盘；与本帧同序，不能延到投递后。
        ctx.stores()
            .schedule_constructed_refresh(input, crate::logging::now_ms());
    }
    let data = DataPlane::collect(ctx, &engine);
    let mut settings = ctx.frame_settings(want_dict);
    let i18n = std::sync::Arc::clone(&settings.i18n);
    let dict = settings.dict.take();
    let shell = ctx.with(|c| ShellFrameInput::collect(c, settings, &engine.hs, &data));
    let seq = broadcaster.next_seq();
    #[cfg(test)]
    let engine_revision = engine.revision;
    let frame = compose_frame(engine, shell, seq, &data);
    SerialFrame {
        broadcaster,
        frame,
        i18n,
        dict,
        #[cfg(test)]
        engine_revision,
    }
}

/// 在广播锁外预热按版本号记忆化的重视图；命中时只是比一次键。
///
/// **不得在广播锁 / 存储锁 / `Ctx` 锁内调**（里头要进 `Ctx` 读开关、再取存储锁构建）。
pub fn prewarm_frame_memos(ctx: &AppContext) {
    let cloud_enabled = ctx.read_settings(|c| c.settings.flag("cloudStatsEnabled"));
    ctx.stores().prewarm_frame_memos(cloud_enabled);
}

/// `get-state` 的完整快照（含 i18n 字典），经同一条串行路径。
///
/// 不再按窗口记账：字典随快照给出，之后的换语言由全局 `i18n` 事件补上。
///
/// 全量：同 [`state_snapshot_for`] 的 [`crate::state::FrameAudience::Main`]，即没声明受众的 `get-state`。
#[must_use]
pub fn state_snapshot(ctx: &AppContext) -> Value {
    state_snapshot_for(ctx, crate::state::FrameAudience::Main)
}

/// 按受众出的 `get-state` 快照：热帧与分片按
/// [`crate::state::StateFrame::to_state_map_for`] 合回；字典不按受众裁，同状态流。
///
/// 只有主窗投影只带 `MAIN_PROJECTION_KEYS`。其余受众与 [`state_snapshot`] 同字节，`seq` 除外，因为每次取都会前进。
#[must_use]
pub fn state_snapshot_for(ctx: &AppContext, audience: crate::state::FrameAudience) -> Value {
    let mut sf = serial_frame(ctx, true);
    let mut state = sf.frame.to_state_map_for(audience);
    state.insert(
        "i18n".to_string(),
        sf.dict.take().unwrap_or_else(|| Value::Object(Map::new())),
    );
    Value::Object(state)
}

/// `renderer-ready`：给这一扇窗定向补发完整快照，经同一条串行路径。
///
/// 这扇窗订阅了状态流 Channel 就写进它的 Channel，否则走定向事件（[`dispatch_via`]）。
pub fn push_renderer_ready(app: &AppHandle, ctx: &AppContext, label: &str) {
    let mut sf = serial_frame(ctx, false);
    let emits = sf.broadcaster.on_renderer_ready(label, &sf.frame, &sf.i18n);
    dispatch_via(app, Some(ctx), &emits);
}

/// 从已经捕获的引擎输入派生三选一候选与场景，和帧中的 memReader 保持同一修订。
#[must_use]
pub fn arena_offer_input(engine: &EngineHsInput) -> crate::stores::ArenaOfferInput {
    let mem = engine.mem_reader.as_ref();
    crate::stores::ArenaOfferInput {
        choices: mem.and_then(|m| m.arena_choices.clone()),
        packages: mem.and_then(|m| m.arena_packages.clone()),
        package_popup: mem.and_then(|m| m.arena_package_popup.clone()),
        scene: engine.scene.clone(),
    }
}

/// 构筑云统计的四项入参。
///
/// 前三项全在对局引擎里（`keys` 取自本帧快照）；`heroClass` 在对局外要回落到当前卡组的
/// 英雄 dbfId；查表也使用同一引擎发布的卡库快照。
fn constructed_cloud_input(
    keys: crate::state::ConstructedCloudKeys,
    cards: Option<&hm_data::cards::CardsDb>,
) -> crate::stores::ConstructedInput {
    use hm_data::cloud::parse as cloud_parse;
    let hero_class = keys
        .my_class
        .clone()
        .filter(|k| !k.is_empty())
        .or_else(|| {
            keys.deck_hero_dbf
                .and_then(|dbf| cards?.get_by_dbf(dbf).and_then(|c| c.card_class.clone()))
        })
        .unwrap_or_default();
    crate::stores::ConstructedInput {
        preferred_card_ids: cloud_parse::constructed_deck_card_ids(&keys.deck_cards),
        mulligan: cloud_parse::constructed_mulligan_slice_from(
            keys.coin_play,
            keys.opp_class.as_deref(),
        ),
        format: cloud_parse::constructed_cloud_format(
            keys.in_game,
            keys.game_type.as_deref(),
            keys.format_type.as_deref(),
        ),
        hero_class,
    }
}

/// `inGame` 且 `myTurn` 从 false→true 时提醒。
///
/// 闪哪扇窗（[`hm_domain::policy::turn_flash_target`]）：主窗在任务栏上就闪主窗；出厂
/// 「关窗 = 收进托盘」时主窗没有任务栏按钮、闪了也看不见，改闪炉石窗口（玩家切回炉石即停）。
pub fn maybe_flash_turn(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    // 引擎发布的事实（S5：不在 `Ctx` 锁内去等引擎）
    let my_turn = ctx.engine().facts().my_turn;
    let notify = ctx.read_settings(|c| c.settings.flag("notifyTurnFlash"));
    let (should, hs_hwnd) = ctx.with(|c| {
        let should = hm_domain::policy::should_flash_turn(notify, my_turn, c.last_my_turn);
        c.last_my_turn = my_turn;
        (should, hs_window_handle(c))
    });
    if !should {
        return;
    }
    // 窗口 getter 在 `Ctx` 锁外问（要往返主线程）；最小化的主窗仍算「在任务栏上」
    let main_on_taskbar = crate::window_handles::main_window(app)
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    match hm_domain::policy::turn_flash_target(main_on_taskbar, hs_hwnd) {
        hm_domain::policy::TurnFlashTarget::Main => {
            if let Err(e) = crate::windows::set_main_taskbar_flashing(app, true) {
                tracing::warn!("[windows] 启动任务栏闪烁失败：{e}");
            }
        }
        hm_domain::policy::TurnFlashTarget::Hearthstone(hwnd) => {
            crate::windows::flash_window_handle(hwnd, true);
        }
        hm_domain::policy::TurnFlashTarget::Nothing => {
            tracing::debug!("[windows] 我方回合：主窗在托盘里且读不到炉石窗口，不闪");
        }
    }
}

/// 跟窗线程记下的炉石窗口句柄（炉石在跑、窗口在时才给，免得闪到一个已被系统回收的句柄）。
fn hs_window_handle(c: &ShellState) -> Option<isize> {
    if !c.hs_process_running {
        return None;
    }
    c.hs_window
        .as_ref()
        .filter(|w| w.present)
        .and_then(|w| w.hwnd)
        .and_then(|h| isize::try_from(h).ok())
}

/// 炉石进程探测循环。
///
/// **独立循环，2 s 一拍，不受 `memoryReaderEnabled` 门控**。旧实现 8 s 一拍且取
/// 跟窗帧的 `present`，而跟窗被内存读取开关门控 → 关掉内存读取后 `processRunning` 恒假：
/// OBS 永不开录、状态页显示炉石未运行。现在自己探 pid（阻塞调用进 `spawn_blocking`），
/// 结果同时写进 `Ctx::hs_pid` 给跟窗采样复用。跟窗同样不受门控，探 pid 只用进程快照与
/// 窗口枚举、不打开游戏进程（[`crate::memory::hearthstone_pid`]）。
///
/// 其它平台不跟进程走（[`crate::hs_path::hs_process_running_from_probe`]），
/// 循环仍在但恒判「在跑」，免得 Linux 开发宿主上悬浮层被 `hideWhenHsExited` 吞掉。
pub fn spawn_hs_process_check(app: &AppHandle) {
    use crate::supervise::{LoopId, Tick};
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_millis(
            crate::hs_path::HS_PROCESS_CHECK_MS,
        ));
        // 休眠唤醒 / 退避后不补拍（C6）：连探一串进程快照只会得到同一个结论
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let Some(ctx) = handle.try_state::<AppContext>() else {
                continue;
            };
            if ctx.with(|c| c.is_quitting) {
                return;
            }
            // 每拍隔离 panic
            let tick = ctx
                .supervisor()
                .tick_async(
                    LoopId::ProcessCheck,
                    crate::logging::now_ms,
                    hs_process_check_tick(&handle),
                )
                .await;
            if let Tick::Panicked { backoff_ms } = tick {
                broadcast(&handle);
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
            }
        }
    });
}

/// 进程探测的一拍。
async fn hs_process_check_tick(handle: &AppHandle) {
    let Some(ctx) = handle.try_state::<AppContext>() else {
        return;
    };
    // 同一个 pid 的创建时间不会变：命中上一拍的就不再开进程句柄
    let known = ctx.with(|c| c.onboard.hs_launch);
    let probe = tauri::async_runtime::spawn_blocking(move || probe_hs_launch(known)).await;
    let detection_error = probe.is_err();
    let (pid, created_ms) = probe.ok().unwrap_or((None, None));
    let running =
        crate::hs_path::hs_process_running_from_probe(hm_domain::policy::Platform::current(), pid);
    let smoke = ctx.smoke();
    let (mut should_broadcast, exited) = ctx.with(|c| {
        let exited = c.onboard.hs_launch.pid.is_some() && pid.is_none();
        let mut changed = note_hs_process_probe(c, pid, running, detection_error);
        changed |= note_hs_launch(c, pid, created_ms);
        (changed, exited)
    });
    // 文件 IO（log.config 读改写、Logs 目录探测、安装目录候选与 product.db）与跨线程窗口 getter
    // 整体进阻塞池：断开的映射网络盘上 `exists` 可同步阻塞数十秒，不能占住与穿透轮询 /
    // 集成共用的 tokio 工作线程。阻塞池里的 panic 原样续抛，交给外层 `tick_async` 记账重启。
    // `hs_process_io_tick` 要阻塞池凭证作入参：在这个 async 拍体里直接调编译不过
    let io_handle = handle.clone();
    match crate::blocking::spawn(move |pool| hs_process_io_tick(&io_handle, exited, smoke, pool))
        .await
    {
        Ok(changed) => should_broadcast |= changed,
        Err(tauri::Error::JoinError(e)) if e.is_panic() => {
            std::panic::resume_unwind(e.into_panic())
        }
        Err(e) => tracing::warn!("[hs-process] 探测 IO 未完成：{e}"),
    }
    if should_broadcast {
        crate::clipboard::sync_clipboard_watch(handle);
        broadcast(handle);
    }
}

/// 进程探测一拍里的文件 IO 与显示器轮询（阻塞池里）；返回是否该广播。
fn hs_process_io_tick(
    handle: &AppHandle,
    exited: bool,
    smoke: bool,
    pool: crate::blocking::OnBlockingPool,
) -> bool {
    let Some(ctx) = handle.try_state::<AppContext>() else {
        return false;
    };
    process_io_steps(
        exited,
        &TauriProcessIo {
            handle,
            ctx: &ctx,
            smoke,
            _pool: pool,
        },
    )
}

/// 进程探测一拍里阻塞池那一半的五步（A10：生产接 [`TauriProcessIo`]，接线测试接记录型替身）。
pub(crate) trait ProcessIoEffects {
    /// 炉石刚退出：重跑 `log.config` 自检并落账，返回结论是否变了。
    fn rerun_log_config(&self) -> bool;
    /// 静默重探 Logs 目录，返回是否变了。
    fn refresh_logs(&self) -> bool;
    /// 重算安装目录，返回目录或 F2-05 拒绝原因是否变了。
    fn refresh_install_dir(&self) -> bool;
    /// 安装目录 `client.config` 的日志大小上限（[`refresh_client_config`]），返回状态页那一行是否变了。
    fn sync_client_config(&self, force: bool) -> bool;
    /// 显示器增删 / 缩放变化时重新贴合窗口。
    fn refit_on_display_change(&self);
}

/// [`hs_process_io_tick`] 的可测主体；返回是否该广播。
pub(crate) fn process_io_steps(exited: bool, fx: &impl ProcessIoEffects) -> bool {
    let mut should_broadcast = false;
    // 炉石退出时会重写 log.config：刚退出就重跑一遍自检，下次启动前把配置补回来
    if exited {
        should_broadcast |= fx.rerun_log_config();
    }
    should_broadcast |= fx.refresh_logs();
    // 安装目录：命中给长缓存，未命中按 2 的幂退避（M5）；目录或 F2-05 拒绝原因变了要推帧
    // （炉石没开时跟窗 / 内存读取 / watcher 都不广播，不在这里推就到不了设置页）
    should_broadcast |= fx.refresh_install_dir();
    // client.config 跟着刚算出的安装目录走：目录第一次知道或换了就写；炉石刚退出时与 log.config 自检一起重做
    should_broadcast |= fx.sync_client_config(exited);
    // 显示器增删 / 缩放变化：Tauri 没有 screen 事件，随这一拍轮询
    fx.refit_on_display_change();
    should_broadcast
}

/// 生产的 [`ProcessIoEffects`]（阻塞池线程上：没有 [`crate::blocking::OnBlockingPool`] 造不出来）。
struct TauriProcessIo<'a> {
    handle: &'a AppHandle,
    ctx: &'a AppContext,
    smoke: bool,
    _pool: crate::blocking::OnBlockingPool,
}

impl ProcessIoEffects for TauriProcessIo<'_> {
    fn rerun_log_config(&self) -> bool {
        // 读改写在 `Ctx` 锁外，结论回锁落账
        let log_config = crate::log_config::run_hs_log_config(self.smoke);
        let now = crate::logging::now_ms();
        self.ctx.with(|c| {
            let before = (c.log_config_changed, c.log_config_error.clone());
            crate::context::apply_hs_log_config(c, log_config, now);
            before != (c.log_config_changed, c.log_config_error.clone())
        })
    }

    fn refresh_logs(&self) -> bool {
        refresh_hs_logs_silent(self.ctx)
    }

    fn refresh_install_dir(&self) -> bool {
        refresh_hs_install_dir(self.handle)
    }

    fn sync_client_config(&self, force: bool) -> bool {
        refresh_client_config(self.ctx, self.smoke, force)
    }

    fn refit_on_display_change(&self) {
        if crate::windows::refit_on_display_change(self.handle) {
            crate::tray::sync_tray_icon_scale(self.handle);
        }
    }
}

/// 进程探测一拍的结果写进 `Ctx`，返回是否该广播（TS `checkHsProcess` 的回调体）。
pub(crate) fn note_hs_process_probe(
    c: &mut ShellState,
    pid: Option<u32>,
    running: bool,
    detection_error: bool,
) -> bool {
    let changed = crate::hs_path::hs_process_state_should_broadcast(
        running,
        c.hs_process_running,
        c.hs_process_detection_error,
    ) || detection_error != c.hs_process_detection_error;
    // 炉石刚退出：置 OBS「等新对局」闩；解闩在 OBS 那一拍
    c.obs_awaiting_fresh_game_state = crate::integrations::obs::obs_awaiting_fresh_after_probe(
        c.obs_awaiting_fresh_game_state,
        c.hs_process_running,
        running,
    );
    c.hs_pid = pid;
    c.hs_process_running = running;
    c.hs_process_detection_error = detection_error;
    changed
}

/// 探一次炉石 pid 与进程创建时间；pid 与上一拍相同且已知创建时间时直接复用（阻塞调用）。
pub(crate) fn probe_hs_launch(
    known: hm_domain::log_config_text::HsLaunch,
) -> (Option<u32>, Option<i64>) {
    let pid = crate::memory::hearthstone_pid();
    let created = match pid {
        Some(p) if known.pid == Some(p) && known.created_ms.is_some() => known.created_ms,
        Some(p) => hm_memory::proc::process_created_ms(p),
        None => None,
    };
    (pid, created)
}

/// 进程探测一拍对首启诊断的影响：刷新炉石快照、重算「需要重启」，返回它是否翻转。
pub(crate) fn note_hs_launch(
    c: &mut ShellState,
    pid: Option<u32>,
    created_ms: Option<i64>,
) -> bool {
    c.onboard.hs_launch = hm_domain::log_config_text::HsLaunch {
        probed: true,
        pid,
        created_ms: pid.and(created_ms),
    };
    if c.log_config_error.is_some() {
        return false;
    }
    let pending = hm_domain::log_config_text::log_config_restart_pending(
        c.onboard.log_config_write.as_ref(),
        &c.onboard.hs_launch,
    );
    let flipped = pending != c.log_config_changed;
    c.log_config_changed = pending;
    flipped
}

/// 「炉石在跑却没有对局日志」一拍：文件探测在锁外做，返回结论是否翻转。
fn refresh_hs_logs_silent(ctx: &AppContext) -> bool {
    let (hs, blocked, logs_dir) = ctx.with(|c| {
        let logs_dir = crate::hs_path::resolve_hs_logs_dir(
            c.watcher_logs_dir.as_deref(),
            &c.hs_install_dir,
            |p| std::path::Path::new(p).is_dir(),
        );
        (
            c.onboard.hs_launch,
            c.log_config_changed || c.log_config_error.is_some(),
            logs_dir,
        )
    });
    let now = crate::logging::now_ms();
    // 「需要重启」已经在说同一件事；配置写失败另有一行：这两种情况不再叠一条
    let silent = !blocked
        && hs.created_ms.is_some_and(|c| {
            now.saturating_sub(c) >= hm_domain::log_config_text::HS_LOGS_SILENT_GRACE_MS
        })
        && hm_domain::log_config_text::hs_logs_silent(
            &hs,
            now,
            crate::log_config::probe_session_logs(&logs_dir),
        );
    ctx.with(|c| {
        let flipped = c.onboard.hs_logs_silent != silent;
        c.onboard.hs_logs_silent = silent;
        flipped
    })
}

/// 按缓存节奏重解析安装目录。
///
/// 返回安装目录或 F2-05 拒绝原因是否变了：变了调用方要广播。
pub(crate) fn refresh_hs_install_dir(app: &AppHandle) -> bool {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return false;
    };
    refresh_hs_install_dir_in(&ctx)
}

/// [`refresh_hs_install_dir`] 的本体：只要上下文（单测直接驱动）。
pub(crate) fn refresh_hs_install_dir_in(ctx: &AppContext) -> bool {
    // 进程探测 2 s 一拍已拿到的 pid：候选与 product.db 都落空时反查映像路径
    let custom = ctx.read_settings(|c| c.settings.text("hsPath").to_string());
    let pid = ctx.with(|c| c.hs_pid);
    let now = crate::logging::now_ms();
    // 缓存住在上下文里（原函数内 static）。上一拍在持锁探测时 panic 过（监督器已重启循环）：
    // 恢复并整份重置缓存再算（旧实现 `lock() else return false`，此后整会话不再重算）
    let (mut cache, poisoned) = crate::supervise::lock_recover(&ctx.runtime().hs_dir_cache);
    if poisoned {
        tracing::warn!("[hs-path] 安装目录缓存锁曾被 panic 毒化：已恢复并重置缓存");
        *cache = crate::hs_path::HsDirCache::default();
    }
    if cache.fresh_for_pid(&custom, now, pid) {
        return false;
    }
    cache.probed_pid = pid;
    let exists = |p: &str| std::path::Path::new(p).exists();
    // 自定义路径先过一遍解析：上一级 / 选中 exe 自动纠正，不合格记下原因给设置页，
    // 不再静默跳过、只剩一句「未找到」
    let (custom_dir, reject) = match crate::hs_path::resolve_custom_hs_path(&custom, &exists) {
        Ok(dir) => (dir, None),
        Err(r) => (None, Some(r)),
    };
    // 静态候选只探本地固定盘（空读卡器 / 断开的网络盘上 `exists` 会弹框或阻塞数十秒）
    let candidates = crate::hs_path::hs_install_candidates_on_drives(
        custom_dir.as_deref(),
        crate::hs_path::probe_safe_drives(),
    );
    let dir = crate::hs_path::pick_hs_install_dir(
        &candidates,
        &exists,
        &|| crate::hs_path::detect_hs_install_dirs(std::env::var("PROGRAMDATA").ok().as_deref()),
        &|| pid.and_then(crate::hs_path::process_image_path),
    );
    cache.record(&custom, dir.clone(), now);
    ctx.with(|c| {
        let changed = c.hs_install_dir != dir || c.onboard.hs_path_reject != reject;
        c.hs_install_dir = dir;
        c.onboard.hs_path_reject = reject;
        changed
    })
}

/// 安装目录 `client.config` 的日志大小上限：读改写在 `Ctx` 锁外，结论回锁落账；返回状态页那一行是否变了。
///
/// 不强制时只在安装目录与上次做过的不同（第一次知道、换了目录、又不知道了）时做，失败不会每拍重试；
/// `force`（炉石刚退出、`recheck-log-config`）照做一遍，与 `log.config` 自检的重试时机一致。
pub(crate) fn refresh_client_config(ctx: &AppContext, smoke: bool, force: bool) -> bool {
    let (dir, done) = ctx.with(|c| {
        (
            c.hs_install_dir.clone(),
            c.onboard.client_config_dir.clone(),
        )
    });
    if !force && dir == done {
        return false;
    }
    let run = crate::log_config::run_client_config(smoke, &dir);
    ctx.with(|c| crate::context::apply_client_config(c, run))
}

/* ─────────────────────────────── 退出 ─────────────────────────────── */

/// `RunEvent::ExitRequested`。
///
/// - 窗口全关（`code == None`）且托盘在、非退出中：拦下，驻留托盘；
/// - OBS 在跑且还没拦过：拦下、置退出中，锁外等 OBS 收尾（≤ 5.5 s）后清理并以原退出码重发退出；
/// - 其余直接清理（随后 Tauri 真正退出）。
///
/// 判定与三种去向的接线在 [`handle_exit_request`]（可测）；这里只把 Tauri 的 `ExitRequestApi`
/// 与真的清理 / OBS 收尾装成 [`ExitEffects`]。
pub fn on_exit_requested(app: &AppHandle, code: Option<i32>, api: &tauri::ExitRequestApi) {
    // 重启链逐段留痕（发起重启 → 事件循环收到退出请求 → 清理各步 → 清理完成）
    tracing::info!(
        "[shutdown] 事件循环收到退出请求（{}）",
        match code {
            Some(tauri::RESTART_EXIT_CODE) => "重启".to_string(),
            Some(c) => format!("退出码 {c}"),
            None => "窗口全关".to_string(),
        }
    );
    let Some(ctx) = app.try_state::<AppContext>() else {
        shutdown(app);
        return;
    };
    let obs_running = crate::integrations::host::obs_running(app);
    handle_exit_request(&ctx, code, obs_running, &TauriExit { app, api });
}

/// `ExitRequested` 三种去向的执行面。
///
/// 生产接 `ExitRequestApi` 与真的清理（`TauriExit`），接线测试接记录型替身——
/// 此前这段绑死 `AppHandle<Wry>` 与不可构造的 `ExitRequestApi`，三种去向回退了也没有测试会红。
pub trait ExitEffects {
    /// 拦下这次退出（`ExitRequestApi::prevent_exit`）。
    fn prevent_exit(&self);
    /// 直接清理（[`shutdown`]；随后 Tauri 真正退出）。
    fn shutdown(&self);
    /// 锁外等 OBS 收尾（≤ `OBS_SETTLE_QUIT_MS`）后清理，并以原退出码重发退出。
    fn settle_obs_then_exit(&self, code: Option<i32>);
}

/// 退出请求的判定 + 接线（[`on_exit_requested`] 的可测主体）；返回走了哪条路。
pub fn handle_exit_request(
    ctx: &AppContext,
    code: Option<i32>,
    obs_running: bool,
    fx: &impl ExitEffects,
) -> hm_domain::policy::ExitRequestPlan {
    use hm_domain::policy::ExitRequestPlan;
    let (has_tray, is_quitting) = ctx.with(|c| (c.tray_present, c.is_quitting));
    let plan = if code.is_none() && !is_quitting && ctx.runtime().main_rebuilding() {
        ExitRequestPlan::StayAliveForWindowRecovery
    } else {
        hm_domain::policy::exit_request_plan(hm_domain::policy::ExitRequestInput {
            all_windows_closed: code.is_none(),
            has_tray,
            is_quitting,
            obs_running,
            obs_settled: ctx.runtime().obs_quit_settled(),
            can_prevent: code != Some(tauri::RESTART_EXIT_CODE),
        })
    };
    match plan {
        ExitRequestPlan::StayAliveForWindowRecovery => {
            tracing::info!("[shutdown] 主窗恢复中，等待补建后继续运行");
            fx.prevent_exit();
        }
        ExitRequestPlan::StayAliveForTray => {
            tracing::info!("[shutdown] 窗口已全关，托盘驻留");
            fx.prevent_exit();
        }
        ExitRequestPlan::SettleObsThenExit => {
            if !ctx.runtime().claim_obs_quit_settle() {
                fx.shutdown();
                return plan;
            }
            fx.prevent_exit();
            ctx.with(|c| c.is_quitting = true);
            tracing::info!("[shutdown] 等 OBS 收尾后退出");
            fx.settle_obs_then_exit(code);
        }
        ExitRequestPlan::Shutdown => fx.shutdown(),
    }
    plan
}

/// 单实例插件的回调（第二个实例把参数转交过来并已自行退出）。
///
/// 常态把主窗拉到前台；本进程正在退出时（托盘「退出」后等 OBS 收尾 / 同步清理中）拉主窗没有意义——
/// 收尾完就没有任何实例在跑了，所以改为记下「收尾完重启一次」（`lib.rs` 的 `RunEvent::Exit` 分支
/// 在清理之后执行）。单实例互斥量在 `RunEvent::Exit` 里先由插件释放，重启出来的进程能拿到它。
pub fn on_second_instance(app: &AppHandle) {
    let plan = match app.try_state::<AppContext>() {
        Some(ctx) => note_second_instance(&ctx),
        None => hm_domain::policy::SecondInstancePlan::ShowMain,
    };
    if plan == hm_domain::policy::SecondInstancePlan::ShowMain {
        crate::windows::show_main_window(app);
    }
}

/// [`on_second_instance`] 的可测主体：按「是否正在退出」定去向；退出中记下「收尾完重启」。
pub(crate) fn note_second_instance(ctx: &AppContext) -> hm_domain::policy::SecondInstancePlan {
    let quitting = ctx.with(|c| c.is_quitting);
    let plan = hm_domain::policy::second_instance_plan(quitting, ctx.smoke());
    if plan == hm_domain::policy::SecondInstancePlan::RestartAfterExit {
        ctx.runtime().note_restart_after_exit();
        tracing::info!("[shutdown] 退出途中又被启动：收尾完重启一次");
    }
    plan
}

/// `RunEvent::Exit` 清理之后要不要重启一次（见 [`on_second_instance`]）。
#[must_use]
pub fn restart_after_exit_requested<R: tauri::Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<AppContext>()
        .is_some_and(|ctx| ctx.runtime().restart_after_exit())
}

/// 生产的 [`ExitEffects`]：Tauri 的退出 API + 真的清理 / OBS 收尾。
struct TauriExit<'a> {
    app: &'a AppHandle,
    api: &'a tauri::ExitRequestApi,
}

impl ExitEffects for TauriExit<'_> {
    fn prevent_exit(&self) {
        self.api.prevent_exit();
    }

    fn shutdown(&self) {
        crate::app::shutdown(self.app);
    }

    fn settle_obs_then_exit(&self, code: Option<i32>) {
        let handle = self.app.clone();
        tauri::async_runtime::spawn(async move {
            settle_then_exit(
                code,
                crate::integrations::host::settle_obs(
                    &handle,
                    std::time::Duration::from_millis(crate::integrations::obs::OBS_SETTLE_QUIT_MS),
                ),
                || crate::app::shutdown(&handle),
                |code| handle.exit(code),
            )
            .await;
        });
    }
}

/// 等集成收尾后依次执行应用清理与退出请求，保留原退出码。
async fn settle_then_exit(
    code: Option<i32>,
    settle: impl std::future::Future<Output = ()> + Send,
    cleanup: impl FnOnce(),
    exit: impl FnOnce(i32),
) {
    if let Err(payload) = crate::supervise::CatchUnwind::new(settle).await {
        note_shutdown_panic("OBS 异步收尾", payload.as_ref());
    }
    // 这条链运行在异步任务里，没有 RunEvent 的外层 guard；即使清理入口意外失败，
    // 也必须补发此前被 prevent_exit 拦住的退出请求。
    guard_shutdown_step("退出清理入口", cleanup);
    exit(code.unwrap_or(0));
}

/// 退出清理。只跑一次；每一步都兜底，不让一个失败挡住后面的。
pub fn shutdown(app: &AppHandle) {
    shutdown_steps(&TauriShutdown { app });
}

/// 退出清理的各步（A2-13 / A10：生产接 [`TauriShutdown`]，测试接记录型替身断言顺序）。
pub(crate) trait ShutdownEffects {
    /// 抢「只跑一次」的闸门；`false` = 已有人清理过。
    fn claim_shutdown(&self) -> bool;
    /// 置退出中、几何补丁落盘、取消补建、排空落库链、存储检查点。
    fn checkpoint_state(&self);
    /// 集成停机（OBS 的「我们开的才停」收尾在这一步里）。
    fn stop_integrations(&self);
    /// 面板几何先收齐再一次原子写并销毁独立面板。
    fn destroy_extra_windows(&self);
    /// 热键注销（投到主线程）。
    fn unregister_hotkeys(&self);
    /// 销毁托盘。
    fn destroy_tray(&self);
    /// 关滚动日志文件（[`crate::restart_guard::close_logger`]）。
    fn close_logger(&self);
    /// 记下清理走到的步骤（重启看门狗读）；替身缺省不记。
    fn note_stage(&self, _stage: crate::shutdown_stage::ShutdownStage) {}
}

/// [`shutdown`] 的可测主体。各阶段独立兜底，日志最后关，失败步骤与耗时先写入文件。
pub(crate) fn shutdown_steps(fx: &impl ShutdownEffects) {
    if !fx.claim_shutdown() {
        return;
    }
    use crate::shutdown_stage::ShutdownStage as S;
    let started = std::time::Instant::now();
    tracing::info!("[shutdown] 开始清理");
    // 每步开始前记步骤（看门狗据此判断卡在哪），结束记用时；某步卡住时日志停在上一步的用时行
    // 数组逐项求值，不用会短路的 && / all：前项失败仍须尝试所有后项。
    let steps = [
        shutdown_step(fx, S::Checkpoint, || fx.checkpoint_state()),
        shutdown_step(fx, S::Integrations, || fx.stop_integrations()),
        shutdown_step(fx, S::Panels, || fx.destroy_extra_windows()),
        shutdown_step(fx, S::Hotkeys, || fx.unregister_hotkeys()),
        shutdown_step(fx, S::Tray, || fx.destroy_tray()),
    ];
    let panic_steps = steps.into_iter().filter(|ok| !ok).count();
    if panic_steps == 0 {
        tracing::info!(
            elapsed_ms = started.elapsed().as_millis(),
            "[shutdown] 清理阶段调用已返回，准备关闭日志"
        );
    } else {
        tracing::warn!(
            panic_steps,
            elapsed_ms = started.elapsed().as_millis(),
            "[shutdown] 清理阶段仍有异常，已尝试后续步骤，准备关闭日志"
        );
    }
    fx.note_stage(S::CloseLogger);
    guard_shutdown_step(S::CloseLogger.name(), || fx.close_logger());
    fx.note_stage(S::Done);
}

/// 退出清理的一步：先记步骤，独立接住 panic，跑完记用时与调用是否正常返回。
fn shutdown_step(
    fx: &impl ShutdownEffects,
    stage: crate::shutdown_stage::ShutdownStage,
    step: impl FnOnce(),
) -> bool {
    fx.note_stage(stage);
    let started = std::time::Instant::now();
    let returned = guard_shutdown_step(stage.name(), step);
    tracing::info!(
        returned,
        "[shutdown] {} 用时 {} ms",
        stage.name(),
        started.elapsed().as_millis()
    );
    returned
}

fn guard_shutdown_step(what: &str, step: impl FnOnce()) -> bool {
    // 与主线程回调守卫相同：跨阶段资源的锁由各所有者按毒化恢复；失败阶段的局部状态
    // 随展开丢弃。这里只尝试剩余独立收尾，不重试可能已经执行了部分副作用的阶段。
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(step)) {
        Ok(()) => true,
        Err(payload) => {
            note_shutdown_panic(what, payload.as_ref());
            false
        }
    }
}

fn note_shutdown_panic(what: &str, payload: &(dyn std::any::Any + Send)) {
    tracing::error!(
        "[shutdown] {what} panic：{}；此步骤未完成，继续其余退出流程",
        crate::logging::panic_payload_text(payload),
    );
}

/// 生产的 [`ShutdownEffects`]。
struct TauriShutdown<'a> {
    app: &'a AppHandle,
}

impl ShutdownEffects for TauriShutdown<'_> {
    fn claim_shutdown(&self) -> bool {
        // 闸门在上下文里；上下文都没装配上时没有可重复的清理，照跑一遍无害
        match self.app.try_state::<AppContext>() {
            Some(ctx) => ctx.runtime().claim_shutdown(),
            None => true,
        }
    }

    fn checkpoint_state(&self) {
        if let Some(ctx) = self.app.try_state::<AppContext>() {
            ctx.with(|c| c.is_quitting = true);
            // 外审 UI2：托盘「退出」等不经关窗的退出也记下主窗几何（主窗已销毁时什么也不做），随下面一并落盘
            crate::windows::record_main_bounds(self.app);
        }
        crate::restart_guard::checkpoint_data(self.app, std::time::Duration::from_secs(3));
    }

    fn stop_integrations(&self) {
        crate::integrations::host::stop_all(self.app);
    }

    fn destroy_extra_windows(&self) {
        crate::windows::destroy_extra_windows(self.app);
    }

    fn unregister_hotkeys(&self) {
        // `SettleObsThenExit` 在 tokio 线程上走到这里，旧实现在此持插件锁等主线程，期间按一下热键
        // 进程就挂在退出途中
        let app = self.app;
        crate::hotkeys::unregister_overlay_hotkeys(app);
    }

    fn destroy_tray(&self) {
        crate::tray::destroy_tray(self.app);
    }

    fn close_logger(&self) {
        crate::restart_guard::close_logger(self.app);
    }

    fn note_stage(&self, stage: crate::shutdown_stage::ShutdownStage) {
        if let Some(ctx) = self.app.try_state::<AppContext>() {
            ctx.runtime().note_shutdown_stage(stage);
        }
    }
}

/// 落库链（[`deliver_drain`]）的接线测试：好友局开关、段位 / 战棋分补录、礼包面卡、侧车牌集。
#[cfg(test)]
#[path = "app_drain_tests.rs"]
mod drain_tests;

#[cfg(test)]
#[path = "app_shutdown_tests.rs"]
mod shutdown_tests;

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
