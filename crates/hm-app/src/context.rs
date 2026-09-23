//! 主进程运行时状态（`archive/electron-ts:src/main/mainContext.ts` 的 `AppContext`）。
//!
//! TS 版把 40+ 个模块级 `let` 收进一个对象并按「谁拥有写权」分组；这里沿用同一分组，
//! 但把它放进 `tauri::State<AppContext>`，内部用一把 [`Mutex`] 保护。
//!
//! # 锁约定（必须遵守，否则会死锁）
//!
//! **持锁期间不得 `emit` / `set_bounds` / 任何会回调进 Tauri 的操作。**
//! 所有命令都走 [`AppContext::with`]：在闭包里算出「要做什么」，出闭包后再做。
//! 广播同理：[`crate::state::Broadcaster::flush`] 在锁内算出 `Vec<Emit>`，锁外发。
//!
//! # `TrackerLike`：引擎的借出接缝
//!
//! 生产装配的是 [`crate::engine::Engine`]；[`TrackerLike`] 只剩「借出引擎」一个用途（`--replay`
//! 重放在锁外跑时临时换进 [`StubTracker`]），以及引擎装配前的启动窗口。
//!
//! 数据层：卡库 / 战绩 / 竞技场 / 卡组库 / 品质 / meta / 云统计一律住在
//! [`crate::stores::Stores`] 里，挂在 [`AppContext`] 的**锁外**（`Ctx` 锁内不得做 IO）。
//! 原先的 `DeckLibLike` / `MatchStoreLike` 两个占位 trait 已随之删除，
//! 命令体改成先 [`AppContext::stores`] 再调用存储。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Mutex, MutexGuard};

use hm_core::types::AppState;
use serde_json::{Map, Value};

use crate::logging::LogHandle;
use crate::policy::InteractiveRect;
use crate::settings::SettingsStore;
use crate::state::Broadcaster;

/* ─────────────────────────── TrackerLike ─────────────────────────── */

/// 对局追踪器（真实现是 [`crate::engine::Engine`]）。
///
/// # 为什么还留着这个 trait
///
/// 命令层（`ipc::*`）只需要这十来个动作；测试里用 [`StubTracker`] 就能把 ACL / 校验 /
/// 返回形状全部跑通，不必装一整套解析器与卡库。真实现另外通过
/// [`TrackerLike::as_engine`] / [`TrackerLike::as_engine_mut`] 把 [`crate::engine::Engine`]
/// 的全部接口借出去给 `watcher` / `memory` / `app` 用——把那几十个方法全抬进 trait
/// 只会让占位实现跟着膨胀。
pub trait TrackerLike: std::fmt::Debug + Send {
    /// 当前 VM 快照，直接进 `AppState` 的对局态部分。
    ///
    /// `&mut`：战棋 VM 的组装带缓存（`BgOps` 按随从池 `Arc` 身份判命中）。
    fn state_snapshot(&mut self) -> AppState;
    /// 真实引擎（占位实现恒 `None`）。
    fn as_engine(&self) -> Option<&crate::engine::Engine> {
        None
    }
    /// 同上，可写。
    fn as_engine_mut(&mut self) -> Option<&mut crate::engine::Engine> {
        None
    }
    /// 当前场景（`LoadingScreen` 的 `scene`）。
    fn scene(&self) -> Option<String>;
    /// 是否在对局中。
    fn in_game(&self) -> bool;
    /// 当前卡组码（热键「下一套」要用）。
    fn deck_code(&self) -> Option<String>;
    /// 本地玩家 BattleTag（主播模式脱敏时要保住「我」自己那一格）。
    fn local_player_name(&self) -> Option<String> {
        None
    }
    /// 手动导入卡组；返回错误串（`None` = 成功），与 TS `importDeck` 同形。
    fn import_deck(&mut self, text: &str) -> Option<String>;
    /// 手动导入对手卡组。
    fn import_opponent_deck(&mut self, text: &str) -> Option<String>;
    fn clear_manual_deck(&mut self);
    fn clear_opponent_deck(&mut self);
    /// 悬浮层点掉 / 点亮一条奥秘。
    fn toggle_secret(&mut self, card_id: &str);
}

/// 空实现：命令链路可跑通，业务结果为空（引擎装配前 / 被 `--replay` 借出时的占位）。
#[derive(Debug, Default)]
pub struct StubTracker;

impl TrackerLike for StubTracker {
    fn state_snapshot(&mut self) -> AppState {
        AppState::default()
    }
    fn scene(&self) -> Option<String> {
        None
    }
    fn in_game(&self) -> bool {
        false
    }
    fn deck_code(&self) -> Option<String> {
        None
    }
    fn import_deck(&mut self, _text: &str) -> Option<String> {
        Some("unavailable".to_string())
    }
    fn import_opponent_deck(&mut self, _text: &str) -> Option<String> {
        Some("unavailable".to_string())
    }
    fn clear_manual_deck(&mut self) {}
    fn clear_opponent_deck(&mut self) {}
    fn toggle_secret(&mut self, _card_id: &str) {}
}

/* ─────────────────────────────── 路径 ─────────────────────────────── */

/// 启动期解析一次的路径（TS 里散在 `main.ts` / `bootStores.ts`）。
#[derive(Debug, Clone)]
pub struct AppPaths {
    /// `%APPDATA%\HearthMate`（Windows）/ `$XDG_CONFIG_HOME/HearthMate`（Linux）
    pub user_data: PathBuf,
    /// `<userData>/logs`
    pub logs: PathBuf,
    /// `<userData>/settings.json`
    pub settings_file: PathBuf,
    /// `locales/` 目录（打包后是 resource 目录下的同名子目录）
    pub locales: PathBuf,
}

impl AppPaths {
    /// 从 userData 根推出其余路径。
    #[must_use]
    pub fn from_user_data(user_data: PathBuf, locales: PathBuf) -> Self {
        AppPaths {
            logs: user_data.join(crate::logging::LOG_DIR_NAME),
            settings_file: user_data.join("settings.json"),
            user_data,
            locales,
        }
    }
}

/* ─────────────────────────────── i18n ─────────────────────────────── */

/// 字符串资源（TS `i18n.I18n`）：读 `locales/<lang>.json`，随 `i18n` 事件下发。
#[derive(Debug, Default)]
pub struct I18n {
    lang: String,
    dict: Map<String, Value>,
    /// 字典的 JSON（载入时序列化一次，`i18n` 事件直接用，AR-06）
    json: Option<std::sync::Arc<str>>,
}

impl I18n {
    /// 载入某语言的字典。`lang` 必须已过 [`crate::settings::normalize_lang`]
    /// （它参与文件名拼接，白名单是防路径穿越的唯一屏障）。
    pub fn load(&mut self, dir: &std::path::Path, lang: &str) {
        let lang = crate::settings::normalize_lang(Some(&Value::from(lang)));
        self.lang = lang.to_string();
        self.dict = std::fs::read_to_string(dir.join(format!("{lang}.json")))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_else(|| {
                tracing::warn!("[i18n] 读不到 {lang}.json，按空字典运行");
                Map::new()
            });
        self.json = serde_json::to_string(&self.dict)
            .ok()
            .map(std::sync::Arc::from);
    }

    /// 取一条文案；缺失时回落到 `fallback`（TS `t(key, fallback)`）。
    #[must_use]
    pub fn t<'a>(&'a self, key: &str, fallback: &'a str) -> &'a str {
        self.dict
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or(fallback)
    }

    /// 整本字典（`get-state` 的完整快照里带这一份）。
    #[must_use]
    pub fn all(&self) -> Value {
        Value::Object(self.dict.clone())
    }

    /// 整本字典的 JSON（随 `i18n` 事件下发；载入时已序列化好，每帧不再克隆 + 序列化）。
    #[must_use]
    pub fn json(&self) -> std::sync::Arc<str> {
        self.json
            .clone()
            .unwrap_or_else(|| std::sync::Arc::from("{}"))
    }

    #[must_use]
    pub fn lang(&self) -> &str {
        &self.lang
    }
}

/* ─────────────────────────────── Ctx ─────────────────────────────── */

/// 锁内状态。字段分组与 TS `AppContext` 一致，注释标出写入方。
#[derive(Debug)]
pub struct Ctx {
    // --- 核心 store（写：app::boot） ---
    pub settings: SettingsStore,
    pub i18n: I18n,
    pub tracker: Box<dyn TrackerLike>,

    // --- 炉石进程 / 日志（写：watcher.rs / hs_path.rs / log_config.rs） ---
    pub hs_process_running: bool,
    pub hs_process_detection_error: bool,
    /// 最近一次进程探测得到的炉石 pid（写：`app::spawn_hs_process_check`；读：跟窗采样）
    pub hs_pid: Option<u32>,
    /// `log.config` 被我们改过（需要重启炉石）
    pub log_config_changed: bool,
    pub log_config_error: Option<String>,
    /// 日志摄入故障（TS `hs.logIngestError`）
    pub log_ingest_error: Option<String>,
    /// OBS：炉石刚退出后等一帧全新的对局状态，避免残留状态误开录（TS `obsAwaitingFreshGameState`）
    pub obs_awaiting_fresh_game_state: bool,
    /// watcher 已定位的日志目录
    pub watcher_logs_dir: Option<String>,
    /// 解析出的炉石安装目录（`hs_path::HsDirCache` 的最近结果）
    pub hs_install_dir: String,

    // --- 跟窗（写：memory.rs 的采样线程） ---
    /// 最近一帧炉石窗口快照（物理像素）
    pub hs_window: Option<hm_memory::protocol::HsWindow>,
    /// 上面那帧换算成 DIP 的缓存；`key` 是内容指纹。几何内容只在 key 变化时重算，
    /// `updatedAt` 则在每次成功采样时刷新，避免稳定窗口被误判为陈旧。
    pub hs_window_vm: Option<hm_core::types::HsWindowVM>,
    pub hs_window_key: String,

    // --- 窗口 / 托盘 / 剪贴板 / 更新（写：windows.rs / tray.rs / clipboard.rs / update.rs） ---
    pub is_quitting: bool,
    /// 托盘实例是否真的建起来了：关窗改隐藏的硬前提
    pub tray_present: bool,
    pub last_my_turn: bool,
    pub update_available: Option<String>,
    pub update_check_error: Option<String>,
    pub update_check_scheduled: bool,
    /// 全局热键注册失败时记录加速键串
    pub hotkey_register_error: Option<String>,
    pub auto_launch_error: Option<String>,
    pub last_clipboard_text: String,
    /// 剪贴板轮询的节拍与循环代际（写：`clipboard::sync_clipboard_watch`）
    pub clipboard_watch: crate::clipboard::ClipboardWatch,

    // --- 悬浮层（写：overlay.rs / ipc::shell） ---
    /// **期望的**「忽略鼠标」状态（前端请求 + 锁定态算出来的那个）
    pub overlay_ignoring: bool,
    /// **窗口上已经生效的**那个；`None` = 还没下发过。
    ///
    /// 两者必须分开：Linux/GTK 上对一个尚未 realize（没 show 过）的窗口调
    /// `set_ignore_cursor_events` 会在 tao 的 GTK 回调里 `unwrap()` 一个 `None`
    /// （`tao/platform_impl/linux/event_loop.rs` 的 `CursorIgnoreEvents` 分支），
    /// 而那是 `extern "C"` 回调——panic 不能跨越它，进程直接 abort。
    /// 所以未显示时只更新期望值，show 之后再补一次真正的下发。
    pub overlay_ignoring_applied: Option<bool>,
    /// 前端上报的可交互矩形（`overlay-set-ignore`）
    pub overlay_rects: Vec<InteractiveRect>,
    /// 前台窗口是本进程的悬浮层 / 独立面板（UI-01；写：跟窗采样，Windows 上每拍比对前台句柄）
    pub own_overlay_foreground: bool,
}

/// 原先散在各模块里的进程级 `static`（AR-15）：收进上下文后每个 [`AppContext`] 各有一份，
/// 测试之间不再串味，也能直接单测。
#[derive(Debug)]
pub struct RuntimeFlags {
    /// 80 ms 去抖：有一拍在排队时后续 `broadcast()` 直接返回（原 `app::BROADCAST_PENDING`）
    broadcast_pending: AtomicBool,
    /// 400 ms 几何合并写（原 `app::SETTINGS_FLUSH_PENDING`）
    settings_flush_pending: AtomicBool,
    /// 上一次喂给 `Engine::set_session_rows` 的战绩版本号；初值 -1 = 启动后第一拍必喂
    /// （原 `app::SESSION_ROWS_REVISION`，语义不变）
    pub session_rows_revision: AtomicI64,
    /// 安装目录解析缓存（原 `app::refresh_hs_install_dir` 里的 `static CACHE`）
    pub hs_dir_cache: Mutex<crate::hs_path::HsDirCache>,
    /// 退出清理只跑一次（原 `app::shutdown` 里的 `static DONE`）
    shutdown_done: AtomicBool,
    /// 退出时已拦过一次、在等 OBS 收尾（TS `ctx.obsQuitSettled`，CR-52）
    obs_quit_settled: AtomicBool,
    /// 显示器布局基线（CR-54：变了就重贴悬浮层、重排独立面板）
    pub display_watch: Mutex<crate::policy::DisplayWatch>,
}

impl Default for RuntimeFlags {
    fn default() -> Self {
        RuntimeFlags {
            broadcast_pending: AtomicBool::new(false),
            settings_flush_pending: AtomicBool::new(false),
            session_rows_revision: AtomicI64::new(-1),
            hs_dir_cache: Mutex::new(crate::hs_path::HsDirCache::default()),
            shutdown_done: AtomicBool::new(false),
            obs_quit_settled: AtomicBool::new(false),
            display_watch: Mutex::new(crate::policy::DisplayWatch::default()),
        }
    }
}

impl RuntimeFlags {
    /// 占一个广播去抖槽；已有一拍在排队返回 `false`。
    pub fn claim_broadcast(&self) -> bool {
        !self.broadcast_pending.swap(true, Ordering::AcqRel)
    }

    /// 去抖到点：放开槽位（随后那一拍的 flush 会看到此刻之前的全部变化）。
    pub fn release_broadcast(&self) {
        self.broadcast_pending.store(false, Ordering::Release);
    }

    /// 占一个几何合并写槽；已排过返回 `false`。
    pub fn claim_settings_flush(&self) -> bool {
        !self.settings_flush_pending.swap(true, Ordering::AcqRel)
    }

    pub fn release_settings_flush(&self) {
        self.settings_flush_pending.store(false, Ordering::Release);
    }

    /// 退出时的 OBS 收尾只拦一次（TS `obsQuitSettled`）：第一次调用返回 `true`。
    pub fn claim_obs_quit_settle(&self) -> bool {
        !self.obs_quit_settled.swap(true, Ordering::AcqRel)
    }

    /// OBS 收尾是否已经拦过一次退出。
    #[must_use]
    pub fn obs_quit_settled(&self) -> bool {
        self.obs_quit_settled.load(Ordering::Acquire)
    }

    /// 退出清理的「只跑一次」：第一次调用返回 `true`。
    pub fn claim_shutdown(&self) -> bool {
        !self.shutdown_done.swap(true, Ordering::AcqRel)
    }
}

/// 壳层状态（C1-01 / C2-02）：三个集成的状态与独立卡组面板是否已就绪。
///
/// **不在 `Ctx` 里**：写入方（集成的状态转发任务、窗口事件、`renderer-ready`）各自发布到
/// [`AppContext::update_shell_plane`]，帧装配经 [`crate::app::DataPlane::collect`] 在 `Ctx` 锁外取。
/// 发布方在值真的变了时 `broadcast()`——集成连上 / 断开、面板开 / 关不再等下一次无关广播。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShellPlane {
    /// OBS / Twitch / HTTP 覆盖页的进帧状态（不含带 token 的地址）
    pub integrations: crate::integrations::IntegrationsFrame,
    /// `panel-deck` 窗口存在且渲染层已 `renderer-ready`（TS `extraDeckWindowReady()`）
    pub extra_deck_window_ready: bool,
}

/// 进程内共享上下文。
#[derive(Debug)]
pub struct AppContext {
    inner: Mutex<Ctx>,
    seq: AtomicI64,
    /// 广播记账 + **串行化锁**（AR-14）。
    ///
    /// 凡是要取 `seq` 的路径（广播 / `get-state` / `renderer-ready` / `--replay`）都排在这把锁上：
    /// 持锁 → 进 `Ctx` 锁构建并**在那一刻**取 `seq` → 出 `Ctx` 锁序列化 → 投递 → 放锁。
    /// 于是「seq 顺序 = 构建顺序 = 投递顺序」，不会再出现「新 seq 带旧对局态」或旧帧的分片
    /// 晚于新帧到达。锁序：本锁 → `Ctx`；**`Ctx` 锁内不得取本锁**。
    /// 数据面（[`crate::app::DataPlane`]，会碰磁盘）在取本锁**之前**采，主线程上的
    /// `get-state` 不会因为别的广播在等 IO 而跟着卡住。
    broadcast: Mutex<Broadcaster>,
    /// 原进程级 static（AR-15）
    runtime: RuntimeFlags,
    /// 常驻循环的健康记账（AR-05，全原子、锁外）
    supervisor: crate::supervise::Supervisor,
    /// 悬浮层几何缓存（AR-09）。独立的小锁：60 fps 的穿透轮询只读它，不碰窗口 API。
    overlay_geom: Mutex<Option<crate::policy::OverlayGeom>>,
    /// 窗口丢失后的补建闸门（AR-10）。纯状态机；**持锁期间不得调窗口 API**。
    recovery: Mutex<crate::policy::WindowRecovery>,
    /// 本进程悬浮层 / 独立面板的原生窗口句柄（UI-01：label → HWND 整数值；只有 Windows 会登记）
    own_overlay_hwnds: Mutex<Vec<(String, isize)>>,
    paths: AppPaths,
    /// `--smoke`：只验证能起起来，不进常驻服务
    smoke: bool,
    /// 滚动日志句柄（诊断包 / 状态页要用）
    logger: Option<LogHandle>,
    /// 更新检查源（`hearthmate.updateRepo` 或环境变量）；空 = 未配置 → 禁用更新检查
    update_repo: String,
    /// 应用版本（`CARGO_PKG_VERSION`）
    app_version: String,
    /// 数据层存储（**锁外**：每个存储调用都可能读写磁盘，见 [`crate::stores`] 的锁模型）
    stores: std::sync::Arc<crate::stores::Stores>,
    /// 设置类命令的命令级互斥（AR-01）：见 [`AppContext::settings_serial`]。
    settings_serial: Mutex<()>,
    /// 悬浮层穿透上报的命令级互斥（AR-01）：见 [`AppContext::overlay_serial`]。
    overlay_serial: Mutex<()>,
    /// 壳层状态（C1-01）。**叶子锁**：只做读 / 换，持锁期间不取任何别的锁、不做 IO。
    shell: Mutex<ShellPlane>,
}

impl AppContext {
    /// 装配（`app::boot` 调用；失败路径都已降级，不返回 `Result`）。
    #[must_use]
    pub fn new(
        paths: AppPaths,
        settings: SettingsStore,
        i18n: I18n,
        smoke: bool,
        logger: Option<LogHandle>,
        update_repo: String,
        stores: std::sync::Arc<crate::stores::Stores>,
    ) -> Self {
        AppContext {
            inner: Mutex::new(Ctx {
                settings,
                i18n,
                // `app::install_engine` 随即换成 `engine::Engine`（这里只是装配前的占位）
                tracker: Box::new(StubTracker),
                hs_process_running: false,
                hs_process_detection_error: false,
                hs_pid: None,
                log_config_changed: false,
                log_config_error: None,
                log_ingest_error: None,
                obs_awaiting_fresh_game_state: false,
                watcher_logs_dir: None,
                hs_install_dir: String::new(),
                hs_window: None,
                hs_window_vm: None,
                hs_window_key: "\u{0}".to_string(),
                is_quitting: false,
                tray_present: false,
                last_my_turn: false,
                update_available: None,
                update_check_error: None,
                update_check_scheduled: false,
                hotkey_register_error: None,
                auto_launch_error: None,
                last_clipboard_text: String::new(),
                clipboard_watch: crate::clipboard::ClipboardWatch::default(),
                // 建窗时就是忽略鼠标的（createOverlayWindow 里 setIgnoreMouseEvents(true)）
                overlay_ignoring: true,
                overlay_ignoring_applied: None,
                overlay_rects: Vec::new(),
                own_overlay_foreground: false,
            }),
            seq: AtomicI64::new(0),
            broadcast: Mutex::new(Broadcaster::new()),
            runtime: RuntimeFlags::default(),
            supervisor: crate::supervise::Supervisor::new(),
            overlay_geom: Mutex::new(None),
            recovery: Mutex::new(crate::policy::WindowRecovery::new()),
            own_overlay_hwnds: Mutex::new(Vec::new()),
            paths,
            smoke,
            logger,
            update_repo,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            stores,
            settings_serial: Mutex::new(()),
            overlay_serial: Mutex::new(()),
            shell: Mutex::new(ShellPlane::default()),
        }
    }

    /// 借出锁内状态。**闭包里不要 emit / 动窗口**（见模块头的锁约定）。
    ///
    /// 锁被毒化（某条命令 panic 过）时仍返回内部数据：设置与追踪状态在 panic 之后仍是
    /// 一致的（每条命令都是「算完再写」），丢掉整个上下文反而更糟。
    pub fn with<R>(&self, f: impl FnOnce(&mut Ctx) -> R) -> R {
        let mut guard = self.lock();
        f(&mut guard)
    }

    fn lock(&self) -> MutexGuard<'_, Ctx> {
        self.inner.lock().unwrap_or_else(|poisoned| {
            tracing::error!("[ctx] 上下文锁曾被 panic 毒化，继续使用既有状态");
            poisoned.into_inner()
        })
    }

    /// 取下一个状态序号（`AppState.seq`，从 1 开始单调递增）。
    pub fn next_seq(&self) -> i64 {
        self.seq.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// 当前序号（不自增）。
    #[must_use]
    pub fn seq(&self) -> i64 {
        self.seq.load(Ordering::Relaxed)
    }

    /// 广播记账 + 串行化锁（见字段文档）。**不要在 [`AppContext::with`] 的闭包里调。**
    pub fn broadcaster(&self) -> MutexGuard<'_, Broadcaster> {
        self.broadcast.lock().unwrap_or_else(|poisoned| {
            tracing::error!("[ctx] 广播锁曾被 panic 毒化，继续使用既有记账");
            poisoned.into_inner()
        })
    }

    /// 原进程级 static 的去处（AR-15）。
    #[must_use]
    pub fn runtime(&self) -> &RuntimeFlags {
        &self.runtime
    }

    /// 常驻循环的 panic 隔离与健康记账（AR-05）。
    #[must_use]
    pub fn supervisor(&self) -> &crate::supervise::Supervisor {
        &self.supervisor
    }

    /// 悬浮层几何缓存（AR-09）；没有悬浮层时 `None`。
    #[must_use]
    pub fn overlay_geom(&self) -> Option<crate::policy::OverlayGeom> {
        *self
            .overlay_geom
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// 补建闸门（AR-10）。只在算结论时短暂持锁，建窗在锁外。
    pub fn recovery(&self) -> MutexGuard<'_, crate::policy::WindowRecovery> {
        self.recovery
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// 登记 / 注销一扇悬浮层或面板的原生句柄（UI-01）。`hwnd = None` 即注销。
    pub fn set_own_overlay_hwnd(&self, label: &str, hwnd: Option<isize>) {
        let mut v = self
            .own_overlay_hwnds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        v.retain(|(l, _)| l != label);
        if let Some(h) = hwnd {
            v.push((label.to_string(), h));
        }
    }

    /// 已登记的悬浮层 / 面板句柄。
    #[must_use]
    pub fn own_overlay_hwnds(&self) -> Vec<isize> {
        self.own_overlay_hwnds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .map(|(_, h)| *h)
            .collect()
    }

    /// 改写几何缓存（建窗 / 设几何 / 显隐 / 窗口事件）。
    pub fn update_overlay_geom(&self, f: impl FnOnce(&mut Option<crate::policy::OverlayGeom>)) {
        let mut g = self
            .overlay_geom
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&mut g);
    }

    #[must_use]
    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    #[must_use]
    pub fn smoke(&self) -> bool {
        self.smoke
    }

    #[must_use]
    pub fn logger(&self) -> Option<&LogHandle> {
        self.logger.as_ref()
    }

    #[must_use]
    pub fn update_repo(&self) -> &str {
        &self.update_repo
    }

    #[must_use]
    pub fn app_version(&self) -> &str {
        &self.app_version
    }

    /// 设置类命令的串行闸（AR-01）。
    ///
    /// 命令异步化之前，所有同步命令在 UI 主线程上隐式串行；现在它们跑在阻塞线程池里、可以并行。
    /// 下面这些命令的正确性依赖串行，命令体开头取这把锁、**持到副作用跑完**：
    ///
    /// - `set-setting` / `set-lang`：`prev_hotkey` 读 → 写盘 → 副作用（`ApplyLanguage(lang)` 用的是
    ///   补丁里的值，两次交错会让字典与设置不一致；云统计 / 托盘 / 热键同理按先后生效）；
    /// - `overlay-hint-shown`：计数读-改-写；
    /// - `skin-*`（选图 / 移除 / 预设存取选删）：设置与 `userData/skins` 文件的组合读-改-写；
    /// - `rotate-http-overlay-token`：换 token 与重启覆盖页服务。
    ///
    /// 锁序：**先**取它、再进 `Ctx`；持有期间可以进出 `Ctx` 与各存储，但不得等 UI 主线程以外的
    /// 另一条命令（没有这种路径）。**只在命令线程上取**——托盘 / 窗口事件跑在主线程上，
    /// 而设置副作用会同步等主线程（建窗 / 托盘菜单 / 热键），主线程等这把锁会死锁。
    pub fn settings_serial(&self) -> MutexGuard<'_, ()> {
        self.settings_serial
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// 悬浮层穿透上报（`overlay-set-ignore`）的串行闸（AR-01）：矩形与穿透请求要按上报顺序生效，
    /// 不能与设置命令共用一把（后者可能跑几秒的副作用，悬浮层 hover 不该排在它后面）。
    pub fn overlay_serial(&self) -> MutexGuard<'_, ()> {
        self.overlay_serial
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// 壳层状态的当前快照（C1-01；帧装配在 `Ctx` 锁外取）。
    #[must_use]
    pub fn shell_plane(&self) -> ShellPlane {
        self.shell
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// 改写壳层状态；返回值是否真的变了（变了由调用方 `broadcast()`）。
    pub fn update_shell_plane(&self, f: impl FnOnce(&mut ShellPlane)) -> bool {
        let mut guard = self
            .shell
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = guard.clone();
        f(&mut guard);
        *guard != before
    }

    /// 数据层存储。**在 [`AppContext::with`] 的闭包之外**调用：存储操作会读写磁盘，
    /// 而 `Ctx` 锁内禁止 IO。
    #[must_use]
    pub fn stores(&self) -> std::sync::Arc<crate::stores::Stores> {
        std::sync::Arc::clone(&self.stores)
    }
}

/// 测试用的完整上下文（`StubTracker`、临时目录里的设置与存储）。
#[cfg(test)]
pub(crate) fn test_context(dir: &std::path::Path) -> AppContext {
    use crate::settings::FileSecretStore;
    let paths = AppPaths::from_user_data(dir.to_path_buf(), dir.join("locales"));
    let settings = SettingsStore::load(
        paths.settings_file.clone(),
        Box::new(FileSecretStore::new(dir)),
        0,
    );
    AppContext::new(
        paths,
        settings,
        I18n::default(),
        false,
        None,
        String::new(),
        crate::stores::test_stores(dir),
    )
}

#[cfg(test)]
mod tests {
    use super::{test_context as ctx, I18n, StubTracker, TrackerLike};

    /// AR-15：去抖槽 / 合并写槽 / 退出闸门都是**每个上下文各一份**（原先是进程级 static，
    /// 一条测试占了槽另一条就永远排不上）。
    #[test]
    fn runtime_flags_are_per_context() {
        let d1 = tempfile::tempdir().expect("临时目录");
        let d2 = tempfile::tempdir().expect("临时目录");
        let (a, b) = (ctx(d1.path()), ctx(d2.path()));
        assert!(a.runtime().claim_broadcast());
        assert!(!a.runtime().claim_broadcast(), "排队中再申请要被合并");
        assert!(b.runtime().claim_broadcast(), "别的上下文不受影响");
        a.runtime().release_broadcast();
        assert!(a.runtime().claim_broadcast());

        assert!(a.runtime().claim_settings_flush());
        assert!(!a.runtime().claim_settings_flush());
        assert!(b.runtime().claim_settings_flush());

        assert!(a.runtime().claim_shutdown());
        assert!(!a.runtime().claim_shutdown());
        assert!(b.runtime().claim_shutdown());

        assert_eq!(
            a.runtime()
                .session_rows_revision
                .load(std::sync::atomic::Ordering::Relaxed),
            -1,
            "初值 -1：启动后第一拍必喂今日战绩"
        );
    }

    #[test]
    fn seq_is_monotonic_and_starts_at_one() {
        let dir = tempfile::tempdir().expect("临时目录");
        let c = ctx(dir.path());
        assert_eq!(c.seq(), 0);
        assert_eq!(c.next_seq(), 1);
        assert_eq!(c.next_seq(), 2);
        assert_eq!(c.seq(), 2);
    }

    #[test]
    fn paths_derive_from_user_data() {
        let dir = tempfile::tempdir().expect("临时目录");
        let c = ctx(dir.path());
        assert_eq!(c.paths().logs, dir.path().join("logs"));
        assert_eq!(c.paths().settings_file, dir.path().join("settings.json"));
    }

    #[test]
    fn i18n_falls_back_to_provided_default() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::create_dir_all(dir.path().join("locales")).expect("建目录");
        std::fs::write(
            dir.path().join("locales/zh-CN.json"),
            r#"{"tray.show":"显示主窗口"}"#,
        )
        .expect("写字典");
        let mut i18n = I18n::default();
        i18n.load(&dir.path().join("locales"), "zh-CN");
        assert_eq!(i18n.t("tray.show", "Show"), "显示主窗口");
        assert_eq!(i18n.t("tray.quit", "Quit"), "Quit");
        assert_eq!(i18n.lang(), "zh-CN");
        // 路径穿越串被 normalize_lang 挡下，退回默认语言（字典读不到 → 空）
        i18n.load(&dir.path().join("locales"), "../../etc/passwd");
        assert_eq!(i18n.lang(), "zh-CN");
    }

    #[test]
    fn tracker_stub_answers_without_panicking() {
        let mut t = StubTracker;
        assert!(t.import_deck("AAEC").is_some(), "占位期一律 unavailable");
        assert!(!t.in_game());
        t.clear_manual_deck();
        t.toggle_secret("EX1_001");
    }

    /// A2-02 源码守卫：持锁闭包（`ctx.with(|c| ..)`、`IntegrationsState::with`、`Stores::with_*`、
    /// `update_overlay_geom`）里不许调窗口 getter。
    ///
    /// 非主线程上的 getter（tauri-runtime-wry 的 `getter!`）要把消息投到事件循环、阻塞等回包；
    /// 主线程上的托盘 / 热键 / 关窗 / 窗口销毁 / 退出又都会取 `Ctx`——持着锁问主线程即互等死锁。
    /// 窗口状态一律在进锁之前取好（见 `clipboard::sync_clipboard_watch`）。
    ///
    /// 只看闭包字面量里的直接调用；闭包里再调的辅助函数照不到，写的时候自己守住。
    #[test]
    fn locked_closures_never_call_window_getters() {
        /// `tauri-runtime-wry` 里走 `window_getter!` / `event_loop_window_getter!` 的那些（带点号，
        /// 不会误中 `overlay_scale_factor(` 这类自家函数名）。
        const GETTERS: &[&str] = &[
            ".is_visible(",
            ".is_minimized(",
            ".is_maximized(",
            ".is_focused(",
            ".is_fullscreen(",
            ".is_decorated(",
            ".is_always_on_top(",
            ".scale_factor(",
            ".inner_position(",
            ".outer_position(",
            ".inner_size(",
            ".outer_size(",
            ".current_monitor(",
            ".primary_monitor(",
            ".available_monitors(",
            ".monitor_from_point(",
            ".cursor_position(",
            ".hwnd(",
            ".gtk_window(",
        ];
        /// 持锁执行闭包的方法（`.<名字>(` 之后紧跟闭包）。
        fn is_locking_call(name: &str) -> bool {
            name == "with" || name.starts_with("with_") || name == "update_overlay_geom"
        }
        /// 从 `open`（指向 `(`）开始找配对的 `)`，跳过字符串、字符字面量与注释。
        fn call_args(text: &str, open: usize) -> &str {
            let b = text.as_bytes();
            let (mut i, mut depth) = (open, 0_i32);
            while i < b.len() {
                match b[i] {
                    b'"' => {
                        i += 1;
                        while i < b.len() && b[i] != b'"' {
                            i += if b[i] == b'\\' { 2 } else { 1 };
                        }
                    }
                    b'\'' if i + 2 < b.len() && b[i + 2] == b'\'' => i += 2,
                    b'\'' if i + 1 < b.len() && b[i + 1] == b'\\' => {
                        i += 2;
                        while i < b.len() && b[i] != b'\'' {
                            i += 1;
                        }
                    }
                    b'/' if b.get(i + 1) == Some(&b'/') => {
                        while i < b.len() && b[i] != b'\n' {
                            i += 1;
                        }
                    }
                    b'/' if b.get(i + 1) == Some(&b'*') => {
                        while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                            i += 1;
                        }
                    }
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            return &text[open..=i];
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            &text[open..]
        }
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("读源码目录").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        walk(&root, &mut files);
        let mut closures = 0_usize;
        let mut offenders = Vec::new();
        for file in files {
            let rel = file
                .strip_prefix(&root)
                .expect("相对路径")
                .to_string_lossy()
                .replace('\\', "/");
            if rel == "context.rs" {
                continue; // 本守卫自己的字面量
            }
            let text = std::fs::read_to_string(&file).expect("读源码");
            for (dot, _) in text.match_indices('.') {
                let rest = &text[dot + 1..];
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if !is_locking_call(&name) {
                    continue;
                }
                let open = dot + 1 + name.len();
                if text.as_bytes().get(open) != Some(&b'(') {
                    continue;
                }
                let args = call_args(&text, open);
                let inner = args[1..].trim_start();
                if !(inner.starts_with('|') || inner.starts_with("move |")) {
                    continue; // 传的是函数名而不是闭包
                }
                closures += 1;
                for getter in GETTERS {
                    if args.contains(getter) {
                        let line = text[..dot].matches('\n').count() + 1;
                        offenders.push(format!("{rel}:{line} .{name}(..) 里调了 {getter}"));
                    }
                }
            }
        }
        assert!(closures > 100, "扫描器失灵：只认出 {closures} 个持锁闭包");
        assert!(
            offenders.is_empty(),
            "持锁闭包里调窗口 getter（要等主线程回包，主线程又要取同一把锁 → 死锁，A2-02）：{offenders:#?}"
        );
    }

    /// 存储挂在锁外：命令拿得到、且与 `Ctx` 锁无关。
    #[test]
    fn stores_are_reachable_outside_the_lock() {
        let dir = tempfile::tempdir().expect("临时目录");
        let c = ctx(dir.path());
        let stores = c.stores();
        assert_eq!(stores.matches_revision(), 0);
        assert!(stores.store_issues().is_empty());
    }
}
