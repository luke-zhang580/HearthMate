//! 主进程运行时状态（`src/main/mainContext.ts` 的 `AppContext`）。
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
//! # W2 占位
//!
//! hm-core 的对局追踪器在本波次（W2-engine）并行开发，这里仍用 [`TrackerLike`] 占位。
//!
//! 数据层已在 W2-data 落地：卡库 / 战绩 / 竞技场 / 卡组库 / 品质 / meta / 云统计一律住在
//! [`crate::stores::Stores`] 里，挂在 [`AppContext`] 的**锁外**（`Ctx` 锁内不得做 IO）。
//! 原先的 `DeckLibLike` / `MatchStoreLike` 两个占位 trait 已随之删除，
//! 命令体改成先 [`AppContext::stores`] 再调用存储。

use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, MutexGuard};

use hm_core::types::AppState;
use serde_json::{Map, Value};

use crate::logging::LogHandle;
use crate::policy::InteractiveRect;
use crate::settings::SettingsStore;
use crate::state::Broadcaster;

/* ─────────────────────────── W2 trait 占位 ─────────────────────────── */

/// 对局追踪器（W2-engine 的真实现是 [`crate::engine::Engine`]）。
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

/// 空实现：命令链路可跑通，业务结果为空（W2-engine 换 `hm_core::tracker::Tracker`）。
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
    }

    /// 取一条文案；缺失时回落到 `fallback`（TS `t(key, fallback)`）。
    #[must_use]
    pub fn t<'a>(&'a self, key: &str, fallback: &'a str) -> &'a str {
        self.dict
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or(fallback)
    }

    /// 整本字典（随 `i18n` 事件下发）。
    #[must_use]
    pub fn all(&self) -> Value {
        Value::Object(self.dict.clone())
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
    pub clipboard_poll_interval: u64,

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

    // --- 状态广播（写：state.rs） ---
    pub broadcaster: Broadcaster,
}

/// 进程内共享上下文。
#[derive(Debug)]
pub struct AppContext {
    inner: Mutex<Ctx>,
    seq: AtomicI64,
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
                clipboard_poll_interval: 0,
                // 建窗时就是忽略鼠标的（createOverlayWindow 里 setIgnoreMouseEvents(true)）
                overlay_ignoring: true,
                overlay_ignoring_applied: None,
                overlay_rects: Vec::new(),
                broadcaster: Broadcaster::new(),
            }),
            seq: AtomicI64::new(0),
            paths,
            smoke,
            logger,
            update_repo,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            stores,
            settings_serial: Mutex::new(()),
            overlay_serial: Mutex::new(()),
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

    /// 数据层存储。**在 [`AppContext::with`] 的闭包之外**调用：存储操作会读写磁盘，
    /// 而 `Ctx` 锁内禁止 IO。
    #[must_use]
    pub fn stores(&self) -> std::sync::Arc<crate::stores::Stores> {
        std::sync::Arc::clone(&self.stores)
    }
}

#[cfg(test)]
mod tests {
    use super::{AppContext, AppPaths, I18n, StubTracker, TrackerLike};
    use crate::settings::{FileSecretStore, SettingsStore};

    fn ctx(dir: &std::path::Path) -> AppContext {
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
