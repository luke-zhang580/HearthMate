//! 启动：路径与随包数据目录、首启语言、boot / boot_runtime、就绪副作用、引擎装配、追赶重放、战绩落库线程、换入恢复、隐藏启动。

use super::*;

/// 解析路径。`locales` 优先取 Tauri 的 resource 目录，开发时回落仓库根。
pub(super) fn resolve_paths(app: &AppHandle) -> AppPaths {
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
pub(super) fn allow_skin_asset_scope(app: &AppHandle, user_data: &std::path::Path) {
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
pub(super) fn dev_repo_dir(rel: &str) -> Option<std::path::PathBuf> {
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
pub(super) fn bundled_data_dir(app: &AppHandle) -> std::path::PathBuf {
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
pub(super) fn os_locale() -> String {
    pick_os_locale(platform_locale(), |k| std::env::var(k).ok())
}

/// Windows：当前用户的 locale 名（如 `zh-CN`）；失败返回 `None`。
#[cfg(windows)]
pub(super) fn platform_locale() -> Option<String> {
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
pub(super) fn platform_locale() -> Option<String> {
    None
}

/// 纯函数部分：平台 locale（非空）优先，其次 `LC_ALL` > `LC_MESSAGES` > `LANG`，最后 `en-US`。
pub(super) fn pick_os_locale(
    platform: Option<String>,
    env: impl Fn(&str) -> Option<String>,
) -> String {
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

/// 全新安装时按系统 locale 落一次界面语言；已有设置文件
/// 时什么都不做。
///
/// 此前用 `settings.text("lang").is_empty()` 判断「是不是全新安装」，但
/// `SettingsStore::load` 已经先用 `default_settings_map()`（`lang` 落 `zh-CN`，非空）铺底，
/// 这个条件恒为假，分支从未执行过——不管系统 locale 是什么，界面永远是中文。改用
/// `SettingsStore::fresh()`（在 `load()` 构造时就按「文件是否存在」定死，不受默认值铺底
/// 影响）。抽成独立函数是为了能在不起完整 `boot()` 的情况下单测这条判断本身。
pub(super) fn apply_fresh_install_lang(settings: &mut SettingsStore, os_locale: &str) {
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
        hm_data::clock::system_now_ms(),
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
    if let Some((mut notice, pending_replaced)) = restore_notice {
        if pending_replaced {
            notice.finish_pending_restore(stores.pending_startup_result());
        }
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
    // 更新源优先级：运行期环境变量 > 编译期内嵌的更新源（hm-app Cargo 元数据）> 空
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
/// 测试接记录型替身；回调里只有这几步，文件 IO、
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
    /// 按工作区夹取 / 复位主窗几何（见 [`crate::windows::place_main_window`]）。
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
    // 显示之前先摆好主窗（启动隐藏时也摆：之后从托盘拉出来就在对的位置）
    fx.place_main_window();
    // 主窗在 tauri.conf 里 visible=false，等事件循环 Ready 后再 show：
    // 建窗阶段就 visible 会在 WebView 导航完成前闪一帧空白。
    // 「启动时最小化到托盘」时不显示：
    // 第一阶段已按同一判定 hide，这里再 show 会让每次登录都弹出主窗并抢焦点。
    if !start_hidden_now(ctx) {
        fx.show_main_window();
    }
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
pub(super) fn boot_runtime_background(app: &AppHandle, smoke: bool) {
    let started = std::time::Instant::now();
    tracing::debug!("[boot] 独立面板");
    if let Err(e) = crate::windows::sync_extra_windows(app) {
        tracing::warn!("[boot] 独立面板：{e}");
    }
    // log.config 读改写在 `Ctx` 锁外，结论回锁落账
    let log_config = crate::log_config::run_hs_log_config(smoke);
    let now = hm_data::clock::system_now_ms();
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
pub(super) fn schedule_pending_replay(app: &AppHandle) {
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
/// 文件 IO 不放进 `Ctx` 闭包；装配完成后经 EngineHost::install 将引擎交给 actor 线程。
pub(super) fn install_engine(app: &AppHandle) {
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

pub(super) fn build_engine(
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
pub(super) fn maybe_replay(app: &AppHandle) {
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

/// 起落库链的单一持久化线程并挂进 `app.manage`。
pub(super) fn spawn_drain_persister(app: &AppHandle) {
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
            // 这批里又有对局没存上（投递 panic / 重试队列放弃）：主窗看不见时发系统通知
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
                    ctx.supervisor()
                        .note_ok(id, hm_data::clock::system_now_ms());
                }
                crate::drain::PersistEvent::Panicked {
                    what,
                    payload,
                    matches,
                } => {
                    ctx.supervisor().note_skipped(id, what, payload);
                    // 丢掉的那份里带已完成对局：记进 `hs.lostMatches`，主窗据此提示「没能保存」
                    if matches > 0 {
                        tracing::error!(
                            "[drain] 投递 panic，丢弃的这份里有 {matches} 局战绩没能保存"
                        );
                        ctx.stores()
                            .note_lost_matches(matches, hm_data::clock::system_now_ms());
                    }
                }
            }
        },
    );
    if let Some(p) = persister {
        app.manage(p);
    }
}

/// 每批之后检查 `hs.lostMatches`：累计数涨了、主窗看不见（藏在托盘 / 最小化，游戏中常见）就发一条系统
/// 通知，同一次运行 10 分钟节流（[`hm_domain::policy::lost_match_notice_due`]）；主窗看得见时由主窗 toast 提示。
///
/// 窗口可见性与发通知放进阻塞池：本回调跑在持久化线程上，退出时主线程正等它排空（[`flush_drains`]），
/// 在这里调窗口 API 会与主线程互等到超时。窗口 API 在 `Ctx` 锁外调。非 Windows 不发（通知插件
/// 只在 Windows 注册，[`crate::clipboard::show_notice`] 在别处是空实现）。
pub(super) fn notify_lost_matches(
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
        let now = hm_data::clock::system_now_ms();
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
pub(super) fn apply_pending_restore(
    user_data: &std::path::Path,
) -> Option<(crate::stores::RestoreNotice, bool)> {
    use crate::stores::{RestoreNotice, RestoreNoticeKind};
    use hm_data::fs::restore::{apply_pending_restore, RestoreOutcome};
    let now = hm_data::clock::system_now_ms();
    let mut pending_replaced = false;
    let notice = match apply_pending_restore(user_data) {
        Ok(RestoreOutcome::Nothing) => None,
        Ok(RestoreOutcome::Applied {
            files,
            displaced,
            previous_dir,
        }) => {
            pending_replaced = files
                .iter()
                .any(|file| file == hm_data::matches::pending::PENDING_MATCHES_FILE);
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
    };
    notice.map(|notice| (notice, pending_replaced))
}

#[cfg(test)]
#[test]
fn restore_startup_reports_legacy_queue_set_aside_or_preservation_failure() {
    use hm_data::clock::Clock;
    use hm_data::fs::restore::{RESTORE_MARKER_FILE, RESTORE_MARKER_VERSION, RESTORE_STAGING_DIR};
    use hm_data::matches::pending::PENDING_MATCHES_FILE;
    use hm_data::matches::service::MatchService;
    use hm_data::matches::store::MatchStoreOptions;
    use serde_json::json;

    let original = json!({"v": 1, "pending": [], "failed": [], "catchupClearedThrough": 100});
    for (with_settings, block_copy) in [(false, false), (true, false), (true, true)] {
        let root = tempfile::tempdir().expect("临时目录");
        let staging = root.path().join(RESTORE_STAGING_DIR);
        std::fs::create_dir(&staging).expect("暂存");
        std::fs::write(staging.join(PENDING_MATCHES_FILE), original.to_string()).expect("旧队列");
        let mut files = vec![PENDING_MATCHES_FILE];
        if with_settings {
            files.push("settings.json");
            std::fs::write(staging.join("settings.json"), "{}").expect("设置");
        }
        // 老版本标记没有队列分类。
        let marker =
            json!({"v":RESTORE_MARKER_VERSION, "phase":"staged", "files": files, "displaced":[]});
        std::fs::write(root.path().join(RESTORE_MARKER_FILE), marker.to_string()).expect("标记");
        let (mut notice, pending_replaced) = apply_pending_restore(root.path()).expect("换入");
        assert!(pending_replaced);
        let pending = root.path().join(PENDING_MATCHES_FILE);
        let archive = root
            .path()
            .join(format!("{PENDING_MATCHES_FILE}.corrupt-42"));
        if block_copy {
            std::fs::create_dir(&archive).expect("阻断留底");
        }
        let service = MatchService::open(
            &root.path().join("matches.json"),
            &pending,
            MatchStoreOptions {
                clock: Clock::Fixed(42),
                ..MatchStoreOptions::default()
            },
        );
        notice.finish_pending_restore(service.pending_startup_result());
        assert_eq!(notice.files, usize::from(with_settings));
        assert_eq!(notice.pending_set_aside, !block_copy);
        assert_eq!(notice.error.is_some(), block_copy);
        let preserved = if block_copy { pending } else { archive };
        assert_eq!(
            std::fs::read_to_string(preserved).expect("保留原字节"),
            original.to_string()
        );
    }
}

/// 把侧车牌集帧计数的低频快照挂到 `hs.memReader` 上：
/// 没有计数时原样返回（不挂空字段）。
pub(super) fn with_arena_deck_frame_stats(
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
/// 没有托盘就必须照常显示，否则应用等于没启动。第一阶段（`apply_start_visibility`）与
/// 第二阶段（[`boot_runtime`] 末尾）共用这一个判定。
#[must_use]
pub fn start_hidden(start_minimized: bool, minimize_to_tray: bool, tray_present: bool) -> bool {
    start_minimized && minimize_to_tray && tray_present
}

/// 按当前设置与托盘状态求 [`start_hidden`]（只读 `Ctx`，不碰窗口）。
pub(super) fn start_hidden_now(ctx: &AppContext) -> bool {
    let (minimized, to_tray) = ctx.read_settings(|c| {
        (
            c.settings.flag("startMinimized"),
            c.settings.flag("minimizeToTray"),
        )
    });
    start_hidden(minimized, to_tray, ctx.with(|c| c.tray_present))
}

/// 启动可见性：`startMinimized` 且有托盘时不显示主窗。
pub(super) fn apply_start_visibility(app: &AppHandle) {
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
