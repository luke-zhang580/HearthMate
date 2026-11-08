//! 主进程运行时状态（`archive/electron-ts:src/main/mainContext.ts` 的 `AppContext`）。
//!
//! [`AppContext`] 组合引擎、设置、数据服务与窗口壳层，各自拥有状态与写入边界。
//!
//! # 锁约定（必须遵守，否则会死锁）
//!
//! **持锁期间不得 `emit` / `set_bounds` / 任何会回调进 Tauri 的操作。**
//! [`AppContext::with`] 只访问 [`ShellState`]：在闭包里算出「要做什么」，出闭包后再做。
//! 广播同理：[`crate::state::Broadcaster::flush`] 在锁内算出 `Vec<Emit>`，锁外发。
//!
//! # 独立的状态所有者
//!
//! 引擎住在 [`crate::engine_host::EngineHost`]（[`AppContext::engine`]）：专用线程持有 Engine，
//! 具体命令有界排队，每次写完发布事实、按节拍发布完整快照。设置与字典由
//! [`crate::settings_state::SettingsState`] 独立拥有，持久化作业在设置锁外执行。
//! [`ShellState`] 只保留进程、窗口、托盘、穿透与首启诊断；窗口状态忙碌不会挡住喂行或设置读写。
//!
//! 数据层：卡库 / 战绩 / 竞技场 / 卡组库 / 品质 / meta / 云统计一律住在
//! [`crate::stores::Stores`] 里，挂在 [`AppContext`] 的**锁外**（`Ctx` 锁内不得做 IO）。
//! 原先的 `DeckLibLike` / `MatchStoreLike` 两个占位 trait 已随之删除，
//! 命令体改成先 [`AppContext::stores`] 再调用存储。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{Map, Value};

use crate::logging::LogHandle;
use crate::settings::SettingsStore;
use crate::state::Broadcaster;
use crate::supervise::lock_recover;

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

pub use crate::settings_state::{I18n, SettingsSequencer};

/* ───────────────────────────── ShellState ───────────────────────────── */

/// 窗口与进程壳层状态。设置、引擎和存储均由独立所有者管理。
#[derive(Debug)]
pub struct ShellState {
    // --- 炉石进程 / 日志（写：watcher.rs / hs_path.rs / log_config.rs） ---
    pub hs_process_running: bool,
    pub hs_process_detection_error: bool,
    /// 最近一次进程探测得到的炉石 pid（写：`app::spawn_hs_process_check`；读：跟窗采样）
    pub hs_pid: Option<u32>,
    /// `log.config` 被我们改过（需要重启炉石）
    pub log_config_changed: bool,
    /// `log.config` 写不进去的类别与原文
    pub log_config_error: Option<hm_core::types::HostErrorVM>,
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
    pub update_check_error: Option<hm_core::types::HostErrorVM>,
    pub update_check_scheduled: bool,
    /// 注册失败的全部热键（设置键 + 加速键，IR-E-08）：设置页把错误挂到各自那一行
    pub hotkey_register_failures: Vec<hm_core::types::HotkeyRegisterFailure>,
    pub auto_launch_error: Option<hm_core::types::HostErrorVM>,
    pub last_clipboard_text: String,
    /// 最近一次宣告过（推横幅 / 判过要不要发通知）的剪贴板卡组码（r15 R14 / NEW-tray-01）。主窗就绪补扫只清
    /// `last_clipboard_text`、不清这个：补扫重推横幅，但同一卡组码不再发系统通知。
    pub last_announced_deck: String,
    /// 剪贴板轮询的节拍与循环代际（写：`clipboard::sync_clipboard_watch`）
    pub clipboard_watch: ClipboardWatch,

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
    pub overlay_rects: Vec<hm_core::overlay_vm::OverlayRectVM>,
    /// 前台窗口是本进程的悬浮层 / 独立面板（UI-01；写：跟窗采样，Windows 上每拍比对前台句柄）
    pub own_overlay_foreground: bool,

    // --- 首启诊断（写：log_config.rs / app::hs_process_check_tick / hs_path） ---
    pub onboard: OnboardDiag,
}

/// 首启诊断状态（F2-01 / F2-05）。收成一个带 `Default` 的子结构：各处 `Ctx` 字面量只多一行。
#[derive(Debug, Clone, Default)]
pub struct OnboardDiag {
    /// 本会话最近一次**真正改写** `log.config` 的记录；「需要重启」据它与进程创建时间判定
    pub log_config_write: Option<hm_domain::log_config_text::LogConfigWrite>,
    /// 最近一拍进程探测的炉石快照（pid + 创建时间）
    pub hs_launch: hm_domain::log_config_text::HsLaunch,
    /// 炉石在跑过了宽限期、最新会话目录里却没有 Power.log / LoadingScreen.log
    pub hs_logs_silent: bool,
    /// 设置里的自定义安装目录为什么没被采用（F2-05）；未设置或合格时为 `None`
    pub hs_path_reject: Option<crate::hs_path::HsPathReject>,
    /// 安装目录 `client.config` 最近一次是对哪个安装目录读改写的（空 = 还没做过，或当时不知道安装目录）：
    /// 进程探测一拍发现安装目录与它不同就再做一遍
    pub client_config_dir: String,
    /// 那一次读改写的失败（类别 + 带动作与路径的原文）；成功或没做过为 `None`。状态页据此露出「日志大小上限」一行
    pub client_config_error: Option<hm_core::types::HostErrorVM>,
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
    /// 退出清理走到哪一步（[`crate::shutdown_stage::ShutdownStage`] 的原始值；重启看门狗读，wp18 S-1）
    shutdown_stage: AtomicU8,
    /// 退出时已拦过一次、在等 OBS 收尾（TS `ctx.obsQuitSettled`，CR-52）
    obs_quit_settled: AtomicBool,
    /// 显示器布局基线（CR-54：变了就重贴悬浮层、重排独立面板）
    pub display_watch: Mutex<hm_domain::policy::DisplayWatch>,
    /// 退出途中又被双击启动（IR2-J-13）：第二实例已把参数转交给本进程并退出，本进程收尾完要重启一次
    restart_after_exit: AtomicBool,
    /// 主窗恢复：0 空闲，1 等待恢复，2 我方正在销毁 / 补建；只有 2 可拦窗口全关退出。
    main_rebuild: AtomicU8,
    /// 四个独立面板窗的可见性记账（IR2-H-12；0 未知 / 1 隐藏 / 2 显示）：广播后的显隐刷新先读它，
    /// 缺失才问窗口（`is_visible` 是跨线程往返主线程的 getter）。全屏悬浮层的在几何缓存里
    panel_visible: [AtomicU8; 4],
}

impl Default for RuntimeFlags {
    fn default() -> Self {
        RuntimeFlags {
            broadcast_pending: AtomicBool::new(false),
            settings_flush_pending: AtomicBool::new(false),
            session_rows_revision: AtomicI64::new(-1),
            hs_dir_cache: Mutex::new(crate::hs_path::HsDirCache::default()),
            shutdown_done: AtomicBool::new(false),
            shutdown_stage: AtomicU8::new(0),
            obs_quit_settled: AtomicBool::new(false),
            display_watch: Mutex::new(hm_domain::policy::DisplayWatch::default()),
            restart_after_exit: AtomicBool::new(false),
            main_rebuild: AtomicU8::new(0),
            panel_visible: std::array::from_fn(|_| AtomicU8::new(0)),
        }
    }
}

impl RuntimeFlags {
    #[cfg(any(windows, test))]
    pub(crate) fn claim_main_rebuild(&self) -> bool {
        self.main_rebuild
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    #[cfg(any(windows, test))]
    pub(crate) fn begin_main_rebuild(&self) {
        self.main_rebuild.store(2, Ordering::Release);
    }

    pub(crate) fn main_rebuilding(&self) -> bool {
        self.main_rebuild.load(Ordering::Acquire) == 2
    }

    #[cfg(any(windows, test))]
    pub(crate) fn finish_main_rebuild(&self) {
        self.main_rebuild.store(0, Ordering::Release);
    }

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

    /// 记下退出清理走到的步骤（wp18 S-1）。
    pub fn note_shutdown_stage(&self, stage: crate::shutdown_stage::ShutdownStage) {
        self.shutdown_stage.store(stage as u8, Ordering::Release);
    }

    /// 退出清理此刻走到的步骤（没开始为 `NotStarted`）。
    #[must_use]
    pub fn shutdown_stage(&self) -> crate::shutdown_stage::ShutdownStage {
        crate::shutdown_stage::ShutdownStage::from_u8(self.shutdown_stage.load(Ordering::Acquire))
    }

    /// 记下「收尾完重启一次」（IR2-J-13）。
    pub fn note_restart_after_exit(&self) {
        self.restart_after_exit.store(true, Ordering::Release);
    }

    /// 收尾完是否要重启（IR2-J-13）。
    #[must_use]
    pub fn restart_after_exit(&self) -> bool {
        self.restart_after_exit.load(Ordering::Acquire)
    }

    /// 独立面板窗的可见性记账（IR2-H-12）；`None` = 不知道（还没建 / 已销毁）。
    #[must_use]
    pub fn panel_visibility(&self, panel: hm_domain::policy::ExtraPanel) -> Option<bool> {
        match self.panel_visible[panel_slot(panel)].load(Ordering::Acquire) {
            1 => Some(false),
            2 => Some(true),
            _ => None,
        }
    }

    /// 记一扇独立面板窗的可见性（建窗 = 隐藏、show / hide 成功、销毁 = 不知道）。
    pub fn note_panel_visibility(
        &self,
        panel: hm_domain::policy::ExtraPanel,
        visible: Option<bool>,
    ) {
        let v = match visible {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        };
        self.panel_visible[panel_slot(panel)].store(v, Ordering::Release);
    }
}

/// 面板 → 记账槽位。
fn panel_slot(panel: hm_domain::policy::ExtraPanel) -> usize {
    use hm_domain::policy::ExtraPanel;
    match panel {
        ExtraPanel::Deck => 0,
        ExtraPanel::Opp => 1,
        ExtraPanel::Bg => 2,
        ExtraPanel::Arena => 3,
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
    pub integrations: IntegrationsFrame,
    /// `panel-deck` 窗口存在且渲染层已 `renderer-ready`（TS `extraDeckWindowReady()`）
    pub extra_deck_window_ready: bool,
}

/* ─────────── 住在上下文里的纯数据状态（从 integrations / clipboard 搬来，WP-2C B4：context 不向上引用它们） ─────────── */

/// 三个集成进帧的状态快照（`AppState.hs` 的 8 个字段的原料，C1-01）。
///
/// 发布在 [`AppContext::shell_plane`] 上，帧装配在 `Ctx` 锁外取；
/// 「开关没开就不下发」的 `whenEnabled` 口径在 [`IntegrationsFrame::hs_fields`] 里套。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IntegrationsFrame {
    pub obs_connected: bool,
    pub obs_foreign_recording: bool,
    /// OBS 认证熔断（缺密码 / 错密码）
    pub obs_auth_failed: bool,
    pub obs_remote_blocked: bool,
    pub twitch_connected: bool,
    /// Twitch 登录失败原文（截断 200 字符）
    pub twitch_auth_error: Option<String>,
    pub http_overlay_ready: bool,
    /// 覆盖页启动失败的原因；`None` 且未就绪 = 启动中
    pub http_overlay_error: Option<hm_core::types::HttpOverlayErrorVM>,
    pub http_overlay_token_reset: bool,
}

/// 剪贴板轮询循环的调度状态（住在 `Ctx` 里）。
///
/// 代际是**单调递增的计数**，不是节拍值（A2-12）：旧实现拿节拍当代际，节拍 A → B → A
/// 在旧循环的一个周期内翻转（隐藏到托盘 ↔ 炉石起停）时，旧 A 循环醒来看到节拍又等于 A
/// 便接着跑，与新起的 A 循环并存，重复轮询逐次累积。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClipboardWatch {
    /// 当前节拍（ms）；0 = 停
    pub interval: u64,
    /// 最新那条循环的代际；每起一条新循环 +1
    pub generation: u64,
}

impl ClipboardWatch {
    /// 按期望节拍重排：没变 → `None`；变了 → 该起一条新循环，返回它的代际。
    pub fn retune(&mut self, want: u64) -> Option<u64> {
        if self.interval == want {
            return None;
        }
        self.interval = want;
        self.generation += 1;
        Some(self.generation)
    }

    /// 关掉监听：在跑的循环全部退场。
    pub fn stop(&mut self) {
        self.interval = 0;
    }

    /// `generation` 这条循环还该不该跑。
    #[must_use]
    pub fn is_current(&self, generation: u64) -> bool {
        self.interval != 0 && self.generation == generation
    }
}

/* ───────────────────────────── 设置到达序 ───────────────────────────── */

/// 测试钉住的墙钟（C1-09）：`AppContext::set_clock` 写入，[`AppContext::now_ms`] 钉住时读它。
///
/// 全原子、锁外：编排层每拍都要问一次「现在」，不值得为它加锁。
#[cfg(test)]
#[derive(Debug, Default)]
struct ClockCell {
    pinned: AtomicBool,
    fixed_ms: AtomicI64,
}

#[cfg(test)]
impl ClockCell {
    fn pinned_ms(&self) -> Option<i64> {
        self.pinned
            .load(Ordering::Acquire)
            .then(|| self.fixed_ms.load(Ordering::Acquire))
    }

    fn set(&self, clock: hm_data::clock::Clock) {
        match clock {
            hm_data::clock::Clock::System => self.pinned.store(false, Ordering::Release),
            hm_data::clock::Clock::Fixed(ms) => {
                self.fixed_ms.store(ms, Ordering::Release);
                self.pinned.store(true, Ordering::Release);
            }
        }
    }
}

/// 进程内共享上下文。
/// 恢复仅保留一个未确认副本；锁内只换状态，选择器、复制、清理与排期全部在锁外。
#[derive(Debug, Default)]
pub(crate) enum RestoreState {
    #[default]
    Idle,
    Preparing,
    Ready(Box<hm_data::fs::restore::PreparedRestore>),
    Committing,
}

#[derive(Debug)]
pub struct AppContext {
    /// 壳层状态锁（带秩的叶子，[`crate::lock_order::LockRank::Ctx`]）。
    inner: crate::lock_order::OrderedMutex<ShellState>,
    /// 对局引擎的有界命令入口与发布快照。生产调用不借出引擎，不等待窗口或设置锁。
    engine: Arc<crate::engine_host::EngineHost>,
    /// 测试钉住的墙钟（C1-09）。
    #[cfg(test)]
    clock: ClockCell,
    /// 广播水位 + **串行化锁**（AR-14）。
    ///
    /// 凡是要取 `seq` 的路径（广播 / `get-state` / `renderer-ready` / `--replay`）都排在这把锁上：
    /// 持锁 → 采数据面、引擎发布快照、设置与壳层 → 生成 `seq` → 序列化 → 投递 → 放锁。
    /// 于是「seq 顺序 = 构建顺序 = 投递顺序」，不会再出现
    /// 「新 seq 带旧对局态 / 旧数据面」（C1-13：数据面原先在取本锁之前采）或旧帧的分片晚于新帧到达。
    /// 锁序：本锁 → `Ctx` / `Stores` 各锁；**`Ctx` 锁内、任何存储锁内都不得取本锁**
    /// （IR2-A-08 入秩：[`crate::lock_order::LockRank::Broadcaster`]，debug 构建断言）。
    /// 主线程不取本锁（窗口销毁时的按窗口清账已随 D-4 删除）。
    broadcast: crate::lock_order::OrderedMutex<Broadcaster>,
    /// 状态流的每窗 Channel 订阅表（WASM 批 0 ②，w0-channel），见 [`crate::state::FrameChannels`]。
    /// 带秩（[`crate::lock_order::LockRank::FrameChannels`]：存储锁之后、`Ctx` 之前）：投递时持着广播锁取，
    /// 订阅命令 / 关窗 / 页面重载摘除时不持任何锁；**`Ctx` 锁内不得取本锁**。持着它只做 Channel 投递。
    frame_channels: crate::lock_order::OrderedMutex<crate::state::FrameChannels>,
    /// 原进程级 static（AR-15）
    runtime: RuntimeFlags,
    /// 常驻循环的健康记账（AR-05，全原子、锁外）
    supervisor: crate::supervise::Supervisor,
    /// 悬浮层几何缓存（AR-09）。独立的小锁：60 fps 的穿透轮询只读它，不碰窗口 API。
    overlay_geom: Mutex<Option<hm_domain::policy::OverlayGeom>>,
    /// 窗口丢失后的补建闸门（AR-10）。纯状态机；**持锁期间不得调窗口 API**。
    recovery: Mutex<hm_domain::policy::WindowRecovery>,
    /// 本进程悬浮层 / 独立面板的原生窗口句柄（UI-01：label → HWND 整数值；只有 Windows 会登记）
    own_overlay_hwnds: Mutex<Vec<(String, isize)>>,
    paths: AppPaths,
    /// `--smoke`：只验证能起起来，不进常驻服务
    smoke: bool,
    /// 滚动日志句柄（诊断包 / 状态页要用）
    logger: Option<LogHandle>,
    /// 更新检查源（内嵌的 `update::BUNDLED_UPDATE_REPO` 或环境变量）；空 = 未配置 → 禁用更新检查
    update_repo: String,
    /// 应用版本（`CARGO_PKG_VERSION`）
    app_version: String,
    /// 数据层存储（**锁外**：每个存储调用都可能读写磁盘，见 [`crate::stores`] 的锁模型）
    stores: std::sync::Arc<crate::stores::Stores>,
    settings: crate::settings_state::SettingsState,
    /// 悬浮层穿透上报的命令级互斥（AR-01）：见 [`AppContext::overlay_serial`]。
    overlay_serial: Mutex<()>,
    /// 壳层状态（C1-01）。**叶子锁**：只做读 / 换，持锁期间不取任何别的锁、不做 IO。
    shell: Mutex<ShellPlane>,
    /// 穿透「比对 → 下发 → 记账」的小锁（A2-11），见 [`AppContext::apply_overlay_ignore_with`]。
    /// 锁序：本锁 → `Ctx`；**`Ctx` 锁内不得取本锁**。
    overlay_ignore_apply: Mutex<()>,
    /// 渲染层日志限流闸（C1-10，原 `ipc::renderer_log` 的进程级 `static GATE`）。**叶子锁**。
    renderer_log_gate: Mutex<crate::renderer_log_gate::RendererLogGate>,
    /// 皮肤分片的记忆化（原 `skin_vm` 的进程级 static）：帧装配经 [`crate::app::DataPlane`] 带同一份进
    /// [`crate::app::compose_frame`]，主窗标题栏（[`crate::windows::sync_main_title_theme`]）直接取。
    skin: Arc<crate::skin_vm::SkinShardCache>,
    /// WP-3A（D-12）：锁定态「按住 Alt 临时交互」是否生效中。原子量、锁外：
    /// 60 fps 穿透轮询写，`overlay-set-ignore` 命令线程读（见 [`AppContext::overlay_peek`]）。
    overlay_peek: AtomicBool,
    /// `get-match-replay` 的请求闸（审阅 A07）：同键合并、全局限并发、无人等待不开工，见
    /// [`crate::replay_gate::ReplayGate`]。闸内自带叶子锁，与别的锁无嵌套。
    replay_gate: crate::replay_gate::MatchReplayGate,
    restore: Mutex<RestoreState>,
    /// 无持久化线程时，串行化「actor 取走 → 同步投递 / 清除 / 退出」。
    /// actor 与持久化线程都不取此锁；生产者等待队列空位时也会持有。
    /// 退出检查点在独立线程等待它，整体由退出预算约束。
    persist_fallback: Mutex<()>,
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
        stores.set_replay_capture_enabled(settings.typed().save_replay_snippets);
        // 引擎由 `app::install_engine` 随后装上（装配前宿主是空的，读者看到「未装配」）
        let engine = crate::engine_host::EngineHost::shared();
        AppContext {
            inner: crate::lock_order::OrderedMutex::new(
                crate::lock_order::LockRank::Ctx,
                ShellState {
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
                    hotkey_register_failures: Vec::new(),
                    auto_launch_error: None,
                    last_clipboard_text: String::new(),
                    last_announced_deck: String::new(),
                    clipboard_watch: ClipboardWatch::default(),
                    // 建窗时就是忽略鼠标的（createOverlayWindow 里 setIgnoreMouseEvents(true)）
                    overlay_ignoring: true,
                    overlay_ignoring_applied: None,
                    overlay_rects: Vec::new(),
                    own_overlay_foreground: false,
                    onboard: OnboardDiag::default(),
                },
            ),
            engine,
            #[cfg(test)]
            clock: ClockCell::default(),
            broadcast: crate::lock_order::OrderedMutex::new(
                crate::lock_order::LockRank::Broadcaster,
                Broadcaster::new(),
            ),
            frame_channels: crate::lock_order::OrderedMutex::new(
                crate::lock_order::LockRank::FrameChannels,
                crate::state::FrameChannels::default(),
            ),
            runtime: RuntimeFlags::default(),
            supervisor: crate::supervise::Supervisor::new(),
            overlay_geom: Mutex::new(None),
            recovery: Mutex::new(hm_domain::policy::WindowRecovery::new()),
            own_overlay_hwnds: Mutex::new(Vec::new()),
            paths,
            smoke,
            logger,
            update_repo,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            stores,
            settings: crate::settings_state::SettingsState::new(settings, i18n),
            overlay_serial: Mutex::new(()),
            shell: Mutex::new(ShellPlane::default()),
            overlay_ignore_apply: Mutex::new(()),
            renderer_log_gate: Mutex::new(crate::renderer_log_gate::RendererLogGate::default()),
            skin: Arc::default(),
            overlay_peek: AtomicBool::new(false),
            replay_gate: crate::replay_gate::MatchReplayGate::new(
                crate::replay_gate::REPLAY_MAX_CONCURRENT,
            ),
            restore: Mutex::new(RestoreState::Idle),
            persist_fallback: Mutex::new(()),
        }
    }

    pub(crate) fn with_restore<R>(&self, f: impl FnOnce(&mut RestoreState) -> R) -> R {
        f(&mut lock_recover(&self.restore).0)
    }
    pub(crate) fn persist_fallback(&self) -> std::sync::MutexGuard<'_, ()> {
        lock_recover(&self.persist_fallback).0
    }

    /// 锁定态 Alt 临时交互是否生效中（D-12，WP-3A）。
    #[must_use]
    pub fn overlay_peek(&self) -> bool {
        self.overlay_peek.load(Ordering::Relaxed)
    }

    /// 写入 Alt 临时交互态；返回是否真的变了（变了由调用方推 `overlay-peek` 事件）。
    pub fn set_overlay_peek(&self, on: bool) -> bool {
        self.overlay_peek.swap(on, Ordering::Relaxed) != on
    }

    /// 借出锁内状态。**闭包里不要 emit / 动窗口**（见模块头的锁约定）。
    ///
    /// 锁被毒化（某条命令 panic 过）时仍返回内部数据：设置与追踪状态在 panic 之后仍是
    /// 一致的（每条命令都是「算完再写」），丢掉整个上下文反而更糟。
    pub fn with<R>(&self, f: impl FnOnce(&mut ShellState) -> R) -> R {
        let mut guard = self.lock();
        f(&mut guard)
    }

    /// 带秩取锁（IR2-A-08）；毒化时继续用既有状态（[`crate::lock_order::OrderedMutex::lock`] 记一条 error）。
    fn lock(&self) -> crate::lock_order::Ranked<MutexGuard<'_, ShellState>> {
        self.inner.lock()
    }

    /// 对局引擎的宿主（S5）。**在 [`AppContext::with`] 的闭包之外**用：写入走
    /// 具体的有界消息入口，读者走发布快照
    /// （[`crate::engine_host::EngineHost::facts`] / [`crate::engine_host::EngineHost::snapshot`]，不取锁）。
    #[must_use]
    pub fn engine(&self) -> &crate::engine_host::EngineHost {
        &self.engine
    }

    /// 编排层的「现在」（epoch ms，C1-09：系统时钟；测试可经 `AppContext::set_clock` 钉住）。
    #[must_use]
    pub fn now_ms(&self) -> i64 {
        #[cfg(test)]
        if let Some(ms) = self.clock.pinned_ms() {
            return ms;
        }
        hm_data::clock::system_now_ms()
    }

    /// 换时钟源（测试钉固定时刻；`Clock::System` 复原）。
    #[cfg(test)]
    pub fn set_clock(&self, clock: hm_data::clock::Clock) {
        self.clock.set(clock);
    }

    /// 取下一个状态序号（`AppState.seq`，从 1 开始单调递增）。
    #[cfg(test)]
    pub fn next_seq(&self) -> i64 {
        self.broadcaster().next_seq()
    }

    /// 广播水位 + 串行化锁（见字段文档）。**不要在 [`AppContext::with`] 的闭包里调。**
    /// IR2-A-08：带秩——持着任何存储锁 / 引擎 / `Ctx` 时取它，debug 构建当场 panic。
    pub fn broadcaster(&self) -> crate::lock_order::Ranked<MutexGuard<'_, Broadcaster>> {
        self.broadcast.lock()
    }

    /// 状态流的每窗 Channel 订阅表（w0-channel，见字段文档）。**不要在 [`AppContext::with`] 的闭包里调**
    /// （debug 构建报反序）；从表里换下 / 摘掉的 Channel 在守卫放掉之后再丢弃。
    pub fn frame_channels(
        &self,
    ) -> crate::lock_order::Ranked<MutexGuard<'_, crate::state::FrameChannels>> {
        self.frame_channels.lock()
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
    pub fn overlay_geom(&self) -> Option<hm_domain::policy::OverlayGeom> {
        *lock_recover(&self.overlay_geom).0
    }

    /// 补建闸门（AR-10）。只在算结论时短暂持锁，建窗在锁外。
    pub fn recovery(&self) -> MutexGuard<'_, hm_domain::policy::WindowRecovery> {
        lock_recover(&self.recovery).0
    }

    /// 登记 / 注销一扇悬浮层或面板的原生句柄（UI-01）。`hwnd = None` 即注销。
    pub fn set_own_overlay_hwnd(&self, label: &str, hwnd: Option<isize>) {
        let mut v = lock_recover(&self.own_overlay_hwnds).0;
        v.retain(|(l, _)| l != label);
        if let Some(h) = hwnd {
            v.push((label.to_string(), h));
        }
    }

    /// 已登记的悬浮层 / 面板句柄。
    #[must_use]
    pub fn own_overlay_hwnds(&self) -> Vec<isize> {
        lock_recover(&self.own_overlay_hwnds)
            .0
            .iter()
            .map(|(_, h)| *h)
            .collect()
    }

    /// 改写几何缓存（建窗 / 设几何 / 显隐 / 窗口事件）。
    pub fn update_overlay_geom(&self, f: impl FnOnce(&mut Option<hm_domain::policy::OverlayGeom>)) {
        f(&mut lock_recover(&self.overlay_geom).0);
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
    ///   补丁里的值，两次交错会让字典与设置不一致；云统计 / 托盘 / 热键同理按先后生效）。
    ///   纯几何补丁（面板拖动）不取这把锁（A2-09）；同键写入的先后由 [`SettingsSequencer`]
    ///   按 invoke 到达序裁决，不依赖这把锁的放行顺序（std Mutex 不保证 FIFO）；
    /// - `overlay-hint-shown`：计数读-改-写；
    /// - `skin-*`（选图 / 移除 / 预设存取选删）：设置与 `userData/skins` 文件的组合读-改-写；
    /// - `rotate-http-overlay-token`：换 token 与重启覆盖页服务。
    ///
    /// 锁序：**先**取它、再进 `Ctx`；持有期间可以进出 `Ctx` 与各存储，但不得等 UI 主线程以外的
    /// 另一条命令（没有这种路径）。**只在命令线程上取**——托盘 / 窗口事件跑在主线程上，
    /// 而设置副作用会同步等主线程（建窗 / 托盘菜单 / 热键），主线程等这把锁会死锁。
    pub fn settings_serial(&self) -> crate::lock_order::Ranked<MutexGuard<'_, ()>> {
        self.settings.serial()
    }

    /// 悬浮层穿透上报（`overlay-set-ignore`）的串行闸（AR-01）：矩形与穿透请求要按上报顺序生效，
    /// 不能与设置命令共用一把（后者可能跑几秒的副作用，悬浮层 hover 不该排在它后面）。
    pub fn overlay_serial(&self) -> MutexGuard<'_, ()> {
        lock_recover(&self.overlay_serial).0
    }

    /// 壳层状态的当前快照（C1-01；帧装配在 `Ctx` 锁外取）。
    #[must_use]
    pub fn shell_plane(&self) -> ShellPlane {
        lock_recover(&self.shell).0.clone()
    }

    /// 改写壳层状态；返回值是否真的变了（变了由调用方 `broadcast()`）。
    pub fn update_shell_plane(&self, f: impl FnOnce(&mut ShellPlane)) -> bool {
        let mut guard = lock_recover(&self.shell).0;
        let before = guard.clone();
        f(&mut guard);
        *guard != before
    }

    /// 设置写入的到达序（A2-09）。
    #[must_use]
    pub fn settings_order(&self) -> &SettingsSequencer {
        self.settings.order()
    }

    /// 测试用落盘闸；生产写入统一由 SettingsState 准备、提交及记账。
    #[cfg(test)]
    fn settings_io(&self) -> crate::lock_order::Ranked<MutexGuard<'_, ()>> {
        self.settings.io()
    }

    pub fn read_settings<R>(
        &self,
        f: impl FnOnce(&crate::settings_state::SettingsContent) -> R,
    ) -> R {
        self.settings.read(f)
    }
    pub fn frame_settings(&self, want_dict: bool) -> crate::settings_state::FrameSettings {
        self.settings.frame(want_dict)
    }
    pub fn settings_shard(&self) -> (u64, Arc<Value>) {
        self.settings.redacted_shard()
    }
    pub fn replace_i18n(&self, i18n: I18n) {
        self.settings.replace_i18n(i18n);
    }
    pub fn note_real_game(&self, in_game: bool) -> bool {
        self.settings.note_real_game(in_game)
    }
    #[cfg(test)]
    pub(crate) fn with_settings_mut<R>(
        &self,
        f: impl FnOnce(&mut crate::settings_state::SettingsContent) -> R,
    ) -> R {
        self.settings.with_mut(f)
    }
    pub fn write_settings(
        &self,
        patch: &Map<String, Value>,
    ) -> Result<(), crate::settings::SettingsError> {
        self.settings.write_settings(patch)
    }

    /// 宿主自发的设置写段（U6，[`write_host_settings`]；WP-2C W4 / P4-3 自 `ipc::core` 搬来）：取
    /// [`Self::settings_serial`] → 读旧热键 → 按「此刻到达」领号写（[`Self::write_settings`]）→ 以旧热键调
    /// `effects` 跑副作用，串行闸**持到副作用跑完**。与 `set-setting` 同一把闸、同一顺序（AR-01）。
    ///
    /// # Errors
    ///
    /// 设置落盘失败（此时不跑副作用）。
    pub fn write_host_settings_gated(
        &self,
        patch: &Map<String, Value>,
        effects: impl FnOnce(&str) -> Vec<String>,
    ) -> Result<Vec<String>, crate::settings::SettingsError> {
        let _serial = self.settings_serial();
        let prev_hotkey =
            self.read_settings(|c| c.settings.text("hotkeyToggleOverlay").to_string());
        self.write_settings(patch)?;
        Ok(effects(&prev_hotkey))
    }

    pub fn flush_settings(&self) -> Result<(), crate::settings::SettingsError> {
        self.settings.flush_settings()
    }
    pub fn write_settings_ordered(
        &self,
        patch: &mut Map<String, Value>,
        seq: u64,
        deferred: bool,
    ) -> Result<bool, crate::settings::SettingsError> {
        self.settings.write_settings_ordered(patch, seq, deferred)
    }
    pub fn toggle_setting_flag(
        &self,
        key: &str,
    ) -> Result<Option<bool>, crate::settings::SettingsError> {
        self.settings.toggle_setting_flag(key)
    }

    /// 穿透下发（A2-11）：「比对期望值与已生效值 → 下发 → 记账」整段持一把小锁。
    ///
    /// 旧实现三段各自持锁：命令线程（`overlay-set-ignore`）与 60 fps 轮询同时下发不同值时，
    /// 两次 setter 以一种顺序到达主线程、记账以另一种顺序写回，已生效值与窗口实际状态不一致，
    /// 而记账又等于期望值 → 不再重发（悬浮层短时点不动或挡鼠标）。`send` 是窗口 setter
    /// （非阻塞投递到事件循环，锁内调用安全），投递顺序因此等于记账顺序。
    ///
    /// 返回 `None` = 期望值已生效，没下发；`Some(Ok(v))` = 下发并记账；`Some(Err)` = 下发失败（不记账）。
    /// **不要在 [`AppContext::with`] 的闭包里调**（锁序：本锁 → `Ctx`）。
    pub fn apply_overlay_ignore_with<E>(
        &self,
        send: impl FnOnce(bool) -> Result<(), E>,
    ) -> Option<Result<bool, E>> {
        let _apply = lock_recover(&self.overlay_ignore_apply).0;
        let next = self.with(|c| {
            (c.overlay_ignoring_applied != Some(c.overlay_ignoring)).then_some(c.overlay_ignoring)
        })?;
        Some(send(next).map(|()| {
            self.with(|c| c.overlay_ignoring_applied = Some(next));
            next
        }))
    }

    /// `get-match-replay` 的请求闸（审阅 A07）。闸本身是 `Arc` 句柄，跨 `await` 持有时克隆一份。
    #[must_use]
    pub(crate) fn replay_gate(&self) -> &crate::replay_gate::MatchReplayGate {
        &self.replay_gate
    }

    /// 数据层存储。**在 [`AppContext::with`] 的闭包之外**调用：存储操作会读写磁盘，
    /// 而 `Ctx` 锁内禁止 IO。
    #[must_use]
    pub fn stores(&self) -> std::sync::Arc<crate::stores::Stores> {
        std::sync::Arc::clone(&self.stores)
    }

    /// 借出渲染层日志限流闸（C1-10）。叶子锁：闭包里只做计数，不取别的锁。
    pub fn renderer_log_gate<T>(
        &self,
        f: impl FnOnce(&mut crate::renderer_log_gate::RendererLogGate) -> T,
    ) -> T {
        f(&mut lock_recover(&self.renderer_log_gate).0)
    }

    /// 皮肤分片的记忆化（见字段文档）。
    #[must_use]
    pub fn skin_shards(&self) -> &Arc<crate::skin_vm::SkinShardCache> {
        &self.skin
    }
}

/* ─────────── log.config 自检的锁内落账（从 log_config.rs 搬来，WP-2C B7：log_config 不再向上引用 context） ─────────── */

/// 锁内那一半：把 [`run_hs_log_config`](crate::log_config::run_hs_log_config) 的结论写进 [`ShellState`]（纯内存，随 `state` 下发）。
pub fn apply_hs_log_config(
    ctx: &mut ShellState,
    run: crate::log_config::HsLogConfigRun,
    now_ms: i64,
) {
    use crate::log_config::HsLogConfigRun;
    use hm_domain::log_config_text::LOG_CONFIG_NO_LOCALAPPDATA;
    match run {
        HsLogConfigRun::Skipped => {}
        HsLogConfigRun::NoLocalAppData => {
            // 状态页显示「日志配置不可用」而不是假装成功
            ctx.log_config_error = Some(hm_core::types::HostErrorVM {
                kind: hm_core::err_kind::ErrKind::Other,
                detail: LOG_CONFIG_NO_LOCALAPPDATA.to_string(),
            });
            ctx.log_config_changed = false;
        }
        HsLogConfigRun::Done(result) => apply_log_config_result(ctx, result, now_ms),
    }
}

/// 把一次 [`ensure_log_config`](crate::log_config::ensure_log_config) 的结果落进 [`ShellState`]（F2-01）。
///
/// 四个日志开关真有改动才记一笔 [`LogConfigWrite`](hm_domain::log_config_text::LogConfigWrite)；文件本来就合规（含「我已重启」重跑时发现已合规）
/// **不清**那一笔——此前 `changed=false` 直接把「需要重启」清掉，玩家没重启、点一下就绿，
/// 第一局静默不记录。「需要重启」只由
/// [`log_config_restart_pending`](hm_domain::log_config_text::log_config_restart_pending) 按进程创建时间判定。
pub fn apply_log_config_result(
    ctx: &mut ShellState,
    result: std::io::Result<(String, bool)>,
    now_ms: i64,
) {
    use hm_domain::log_config_text::{
        clip_log_config_error, log_config_restart_pending, LogConfigWrite,
    };
    match result {
        Ok((_, changed)) => {
            if changed {
                let hs = ctx.onboard.hs_launch;
                ctx.onboard.log_config_write = Some(LogConfigWrite {
                    at_ms: now_ms,
                    probe: hs.probed.then_some(hs.pid),
                });
            }
            ctx.log_config_error = None;
            ctx.log_config_changed = log_config_restart_pending(
                ctx.onboard.log_config_write.as_ref(),
                &ctx.onboard.hs_launch,
            );
        }
        Err(e) => {
            ctx.log_config_error = Some(hm_core::types::HostErrorVM {
                kind: hm_core::err_kind::of_io(&e),
                detail: clip_log_config_error(&e.to_string(), 300),
            });
            ctx.log_config_changed = false;
        }
    }
}

/// 把一次 [`run_client_config`](crate::log_config::run_client_config) 的结论写进 [`ShellState`]（纯内存，随帧进状态页）；
/// 返回状态页「日志大小上限」那一行是否变了。
///
/// 不碰「需要重启」：四个日志开关不受它影响，炉石照常记录对局。
pub fn apply_client_config(ctx: &mut ShellState, run: crate::log_config::ClientConfigRun) -> bool {
    use crate::log_config::ClientConfigRun;
    use hm_domain::log_config_text::clip_log_config_error;
    let (dir, error) = match run {
        ClientConfigRun::Skipped => return false,
        ClientConfigRun::NoInstallDir => (String::new(), None),
        ClientConfigRun::Done {
            install_dir,
            result,
        } => (
            install_dir,
            result.err().map(|e| hm_core::types::HostErrorVM {
                kind: hm_core::err_kind::of_io(&e),
                detail: clip_log_config_error(&e.to_string(), 300),
            }),
        ),
    };
    let changed = ctx.onboard.client_config_error != error;
    ctx.onboard.client_config_dir = dir;
    ctx.onboard.client_config_error = error;
    changed
}

/* ─────────── 宿主自发的设置写（从 ipc/core.rs 搬来，WP-2C W4 / P4-3：Twitch 授权落令牌不再向上引用命令面） ─────────── */

/// 设置副作用执行器：入参是**已落盘**的补丁与写前的 `hotkeyToggleOverlay`，返回失败的步骤名。
///
/// 副作用清单与执行器在命令面（`ipc::core`：语言 / 托盘 / 热键 / 窗口 / 集成同步……都在上层），由 `lib::run`
/// 启动时经 [`register_host_settings_effects`] 挂进来；本模块对它们没有静态依赖（同 `bus` 的建帧钩子）。
pub type HostSettingsEffectsFn =
    fn(&tauri::AppHandle, &AppContext, &Map<String, Value>, &str) -> Vec<String>;

static HOST_SETTINGS_EFFECTS: std::sync::OnceLock<HostSettingsEffectsFn> =
    std::sync::OnceLock::new();

/// 没注册执行器时报的失败步骤名（设置已落盘、副作用全部跳过）。
pub const HOST_SETTINGS_EFFECTS_UNREGISTERED: &str = "hostSettingsEffects";

/// 注册设置副作用执行器（`lib::run` 启动时调；进程里只有一份实现，重复注册是空操作）。
pub fn register_host_settings_effects(run: HostSettingsEffectsFn) {
    let _ = HOST_SETTINGS_EFFECTS.set(run);
}

/// 宿主自己发起的设置写（U6：Twitch 授权落令牌 / 断开清令牌，[`crate::integrations::twitch_auth`]）。
///
/// 写段见 [`AppContext::write_host_settings_gated`]（与 `set-setting` 同一把串行闸）；副作用走注册进来的
/// [`HostSettingsEffectsFn`]。补丁由宿主拼好，不经渲染层的净化 / 角色裁剪。返回失败的副作用步骤名
/// （设置已落盘，副作用失败不等于保存失败）。
///
/// **只在非主线程调**：副作用里有要同步等主线程的步骤。
///
/// # Errors
///
/// 宿主上下文未装配，或设置落盘失败。
pub(crate) fn write_host_settings(
    app: &tauri::AppHandle,
    patch: &Map<String, Value>,
) -> Result<Vec<String>, crate::settings::SettingsError> {
    use tauri::Manager as _;
    let Some(state) = app.try_state::<AppContext>() else {
        return Err(crate::settings::SettingsError::other("宿主上下文未装配"));
    };
    let ctx: &AppContext = &state;
    ctx.write_host_settings_gated(patch, |prev_hotkey| {
        if let Some(run) = HOST_SETTINGS_EFFECTS.get().copied() {
            run(app, ctx, patch, prev_hotkey)
        } else {
            tracing::error!("[settings] 宿主写设置：副作用执行器未注册，设置已落盘、副作用跳过");
            vec![HOST_SETTINGS_EFFECTS_UNREGISTERED.to_string()]
        }
    })
}

/// 测试用的完整上下文（空引擎宿主、临时目录里的设置与存储）。
#[cfg(test)]
pub(crate) fn test_context(dir: &std::path::Path) -> AppContext {
    let paths = AppPaths::from_user_data(dir.to_path_buf(), dir.join("locales"));
    let settings = SettingsStore::load(
        paths.settings_file.clone(),
        Box::new(crate::secrets::FileStore::in_dir(dir)),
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
    use super::{test_context as ctx, I18n};

    fn patch(value: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        value.as_object().expect("设置补丁对象").clone()
    }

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

    /// C1-10：渲染层日志限流闸每个上下文各一份（原进程级 `static GATE`：一条测试把闸打满，
    /// 同进程别的上下文也跟着被限流、计数也串在一起）。
    #[test]
    fn renderer_log_gate_is_per_context() {
        use crate::renderer_log_gate::RENDERER_LOG_MAX_PER_WINDOW;
        let stats = |c: &super::AppContext| c.renderer_log_gate(|g| g.stats());
        let d1 = tempfile::tempdir().expect("临时目录");
        let d2 = tempfile::tempdir().expect("临时目录");
        let (a, b) = (ctx(d1.path()), ctx(d2.path()));
        for _ in 0..RENDERER_LOG_MAX_PER_WINDOW {
            assert_eq!(a.renderer_log_gate(|g| g.admit(1_000)), Some(0));
        }
        assert_eq!(a.renderer_log_gate(|g| g.admit(1_000)), None, "a 已打满");
        assert_eq!(
            b.renderer_log_gate(|g| g.admit(1_000)),
            Some(0),
            "b 不受 a 影响"
        );
        assert_eq!(stats(&a)["dropped"], 1);
        assert_eq!(stats(&b)["dropped"], 0);
        assert_eq!(stats(&b)["accepted"], 1);
    }

    #[test]
    fn seq_is_monotonic_and_starts_at_one() {
        let dir = tempfile::tempdir().expect("临时目录");
        let c = ctx(dir.path());
        assert_eq!(c.next_seq(), 1);
        assert_eq!(c.next_seq(), 2);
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

    /// 装配前（引擎宿主是空的）命令链路照常可跑：导入一律 `unavailable`、读者看到「未装配」。
    #[test]
    fn empty_engine_host_answers_without_panicking() {
        let dir = tempfile::tempdir().expect("临时目录");
        let c = ctx(dir.path());
        assert_eq!(
            tauri::async_runtime::block_on(c.engine().import_deck_async("AAEC".into(), false)),
            Some(hm_contract::ipc::IpcErrorCode::Unavailable),
            "装配前一律 unavailable"
        );
        assert!(!c.engine().facts().in_game);
        tauri::async_runtime::block_on(c.engine().clear_deck_async(false));
        tauri::async_runtime::block_on(c.engine().toggle_secret_async("EX1_001".into()));
    }

    /// 壳层被长时间占着时，引擎喂行与设置读写仍能完成，发布事实也照样读得到。
    #[test]
    fn engine_is_reachable_while_ctx_is_held() {
        use std::sync::{mpsc, Arc};
        use std::time::Duration;
        let dir = tempfile::tempdir().expect("临时目录");
        let app = Arc::new(ctx(dir.path()));
        app.engine().install(crate::test_support::test_engine());
        let (entered, wait_entered) = mpsc::channel();
        let (release, wait_release) = mpsc::channel::<()>();
        let holder = {
            let app = Arc::clone(&app);
            std::thread::spawn(move || {
                app.with(|_| {
                    entered.send(()).expect("通知");
                    let _ = wait_release.recv_timeout(Duration::from_secs(5));
                });
            })
        };
        wait_entered.recv().expect("Ctx 已被占住");
        let writer = {
            let app = Arc::clone(&app);
            crate::test_support::within(Duration::from_secs(2), move || {
                let lines = crate::test_support::real_arena_log_head(400);
                app.engine().with(|e| e.feed_power(&lines, false));
                app.write_settings(&patch(serde_json::json!({"notifyTurnFlash": true})))
                    .expect("设置写入不等待壳层");
                assert!(app.read_settings(|c| c.settings.flag("notifyTurnFlash")));
                app.engine().facts().in_game
            })
        };
        release.send(()).expect("放行");
        holder.join().expect("持锁线程");
        let (in_game, _) = writer.expect("喂行被 Ctx 锁挡住了（S5：引擎不在 Ctx 里）");
        assert!(in_game);
    }

    /// C1-09：编排层的「现在」可以钉住（定时器 / 退避 / 新鲜度判定据此可测），复原后回到系统时钟。
    #[test]
    fn clock_can_be_pinned_and_restored() {
        let dir = tempfile::tempdir().expect("临时目录");
        let c = ctx(dir.path());
        c.set_clock(hm_data::clock::Clock::Fixed(42));
        assert_eq!(c.now_ms(), 42);
        c.set_clock(hm_data::clock::Clock::System);
        assert!(c.now_ms() > 1_700_000_000_000);
    }

    /// A10 白名单：K2 crate 级 lint：扫整个 hm-app `src/`，持锁闭包里不许调窗口 getter（持锁等主线程回包即死锁，A2-02）。
    ///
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

    #[test]
    fn settings_order_claims_identical_payloads_in_arrival_order() {
        let dir = tempfile::tempdir().expect("临时目录");
        let c = ctx(dir.path());
        let order = c.settings_order();
        let a = order.issue("set_setting|main|{\"k\":1}".to_string());
        let b = order.issue("set_setting|main|{\"k\":2}".to_string());
        let a2 = order.issue("set_setting|main|{\"k\":1}".to_string());
        assert!(a < b && b < a2);
        assert_eq!(order.claim("set_setting|main|{\"k\":2}"), b);
        assert_eq!(order.claim("set_setting|main|{\"k\":1}"), a);
        assert_eq!(order.claim("set_setting|main|{\"k\":1}"), a2);
        let fresh = order.claim("set_setting|main|{\"k\":1}");
        assert!(fresh > a2, "没领过号：按此刻到达");
    }

    /// A2-09：命令体的执行顺序 ≠ invoke 到达顺序时，同一个键上先到的旧值不得后落盘。
    /// 旧实现按命令体抢到 `settings_serial` 的顺序写，第二次写（后到的 v2）可能被先到的 v1 覆盖。
    #[test]
    fn stale_setting_write_is_dropped_when_bodies_run_out_of_order() {
        let dir = tempfile::tempdir().expect("临时目录");
        let c = ctx(dir.path());
        let fp1 = "set_setting|main|v1".to_string();
        let fp2 = "set_setting|main|v2".to_string();
        c.settings_order().issue(fp1.clone());
        c.settings_order().issue(fp2.clone());
        // 后到的 v2 先跑完
        let s2 = c.settings_order().claim(&fp2);
        let mut p2 = patch(serde_json::json!({"overlayOpacity": 0.5}));
        assert!(c.write_settings_ordered(&mut p2, s2, false).expect("写入"));
        // 先到的 v1 后跑：overlayOpacity 已被更晚到达的写覆盖 → 丢弃；同补丁里别的键照写
        let s1 = c.settings_order().claim(&fp1);
        let mut p1 = patch(serde_json::json!({"overlayOpacity": 0.9, "showGrave": false}));
        assert!(c.write_settings_ordered(&mut p1, s1, false).expect("写入"));
        assert!(
            !p1.contains_key("overlayOpacity"),
            "过期的键要从补丁里剔除（副作用也不跑）"
        );
        c.read_settings(|x| {
            assert_eq!(
                x.settings.get("overlayOpacity"),
                Some(&serde_json::json!(0.5))
            );
            assert_eq!(x.settings.get("showGrave"), Some(&serde_json::json!(false)));
        });
        // 整个补丁都过期：什么也不写，返回 false（调用方回 ok、不跑副作用）
        let mut p0 = patch(serde_json::json!({"overlayOpacity": 0.1}));
        assert!(!c.write_settings_ordered(&mut p0, s1, false).expect("写入"));
        c.read_settings(|x| {
            assert_eq!(
                x.settings.get("overlayOpacity"),
                Some(&serde_json::json!(0.5))
            )
        });
    }

    /// A2-10：托盘 / 热键的开关切换是一次读改写；它也是一次「此刻到达」的写，
    /// 之前到达、命令体还没跑的同键 set-setting 不能再把它覆盖回去。
    #[test]
    fn toggle_setting_flag_flips_once_and_outranks_earlier_arrivals() {
        let dir = tempfile::tempdir().expect("临时目录");
        let c = ctx(dir.path());
        let before = c.read_settings(|x| x.settings.flag("overlayEnabled"));
        let fp = "set_setting|main|early".to_string();
        c.settings_order().issue(fp.clone());
        assert_eq!(
            c.toggle_setting_flag("overlayEnabled").expect("切换"),
            Some(!before)
        );
        let early = c.settings_order().claim(&fp);
        let mut p = patch(serde_json::json!({"overlayEnabled": before}));
        assert!(!c
            .write_settings_ordered(&mut p, early, false)
            .expect("写入"));
        c.read_settings(|x| assert_eq!(x.settings.flag("overlayEnabled"), !before));
        assert_eq!(
            c.toggle_setting_flag("overlayEnabled").expect("切换"),
            Some(before)
        );
    }

    /// IR-D-17：不在 invoke 包装层领号的设置写入（skin-* 的对话框命令、提示计数、面板几何……
    /// 都走 `write_settings`）也要按「此刻到达」记账。复现：先到达的 `set-setting`（号 1）命令体
    /// 排在后面，期间这类写先改了同一个键——旧实现不记账，`set-setting` 照写不误，最终留下的
    /// 是更早那次点击的值。
    #[test]
    fn unsequenced_writes_are_recorded_so_earlier_arrivals_cannot_override_them() {
        let dir = tempfile::tempdir().expect("临时目录");
        let c = ctx(dir.path());
        let fp = "set_setting|main|builtin".to_string();
        c.settings_order().issue(fp.clone());
        // 用户随后点的自定义预设先写完
        c.write_settings(&patch(serde_json::json!({"skinPreset": "custom:x"})))
            .expect("写入");
        // 先到达的内置配色命令体这才跑到：skinPreset 已被更晚的写覆盖 → 剔除，整个补丁作废
        let seq = c.settings_order().claim(&fp);
        let mut builtin = patch(serde_json::json!({"skinPreset": "slate"}));
        assert!(
            !c.write_settings_ordered(&mut builtin, seq, false)
                .expect("写入"),
            "更早到达的同键写不得盖回去"
        );
        c.read_settings(|x| assert_eq!(x.settings.text("skinPreset"), "custom:x"));
        // 写盘失败时记账撤销：失败的那次写不挡之后才跑的更早到达的写
        let fp2 = "set_setting|main|later".to_string();
        c.settings_order().issue(fp2.clone());
        let file = c.paths().settings_file.clone();
        let _ = std::fs::remove_file(&file);
        std::fs::create_dir(&file).expect("占位目录");
        assert!(c
            .write_settings(&patch(serde_json::json!({"overlayOpacity": 0.3})))
            .is_err());
        std::fs::remove_dir(&file).expect("移除占位");
        let seq2 = c.settings_order().claim(&fp2);
        let mut p = patch(serde_json::json!({"overlayOpacity": 0.7}));
        assert!(c.write_settings_ordered(&mut p, seq2, false).expect("写入"));
        c.read_settings(|x| {
            assert_eq!(
                x.settings.get("overlayOpacity"),
                Some(&serde_json::json!(0.7))
            );
        });
    }

    /// C1-06：设置写盘（凭据管理器 + 原子写）不持壳层或设置内容锁。
    /// 四条写盘路径（普通补丁 / 按到达序 / 托盘切换 / 几何合并写冲刷）走同一条三段式。
    #[test]
    fn settings_io_runs_outside_the_ctx_lock() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        let dir = tempfile::tempdir().expect("临时目录");
        let app = Arc::new(ctx(dir.path()));
        let hits = Arc::new(AtomicUsize::new(0));
        let held = Arc::new(AtomicUsize::new(0));
        {
            let (app, hits, held) = (Arc::clone(&app), Arc::clone(&hits), Arc::clone(&held));
            crate::settings::io_probe::set(Some(Box::new(move || {
                hits.fetch_add(1, Ordering::SeqCst);
                if app.inner.is_held() || app.settings.content_held() {
                    held.fetch_add(1, Ordering::SeqCst);
                }
            })));
        }
        let flash = patch(serde_json::json!({"notifyTurnFlash": true}));
        app.write_settings(&flash).expect("写盘");
        let mut ordered = patch(serde_json::json!({"overlayEnabled": false}));
        let seq = app.settings_order().fresh();
        assert!(app
            .write_settings_ordered(&mut ordered, seq, false)
            .expect("写盘"));
        assert_eq!(
            app.toggle_setting_flag("overlayEnabled").expect("写盘"),
            Some(true)
        );
        let geom = patch(serde_json::json!({"overlayOpacity": 0.4}));
        app.with_settings_mut(|c| c.settings.set_deferred(&geom));
        app.flush_settings().expect("冲刷设置");
        crate::settings::io_probe::set(None);
        assert_eq!(hits.load(Ordering::SeqCst), 4, "四次写盘都走了落盘作业");
        assert_eq!(
            held.load(Ordering::SeqCst),
            0,
            "写盘时不得持壳层或设置内容锁"
        );
        assert!(app.read_settings(|c| c.settings.flag("notifyTurnFlash")));
        assert!(app.read_settings(|c| !c.settings.deferred_pending()));
    }

    /// C1-06：写盘挪到锁外之后，失败仍是「内存逐键回滚 + 撤销到达序记账」：之后才跑的、
    /// 序号更早的同键写不会被这次失败的写挡掉。
    #[test]
    fn failed_out_of_lock_write_rolls_back_memory_and_arrival_order() {
        let dir = tempfile::tempdir().expect("临时目录");
        let c = ctx(dir.path());
        let before = c.read_settings(|x| x.settings.get("overlayOpacity").cloned());
        let fp_early = "set_setting|main|early".to_string();
        c.settings_order().issue(fp_early.clone());
        // settings.json 被同名目录占住：原子写的 rename 必失败
        let file = c.paths().settings_file.clone();
        let _ = std::fs::remove_file(&file);
        std::fs::create_dir(&file).expect("占位目录");
        let late = c.settings_order().fresh();
        let mut p = patch(serde_json::json!({"overlayOpacity": 0.3}));
        assert!(c.write_settings_ordered(&mut p, late, false).is_err());
        c.read_settings(|x| assert_eq!(x.settings.get("overlayOpacity").cloned(), before));
        std::fs::remove_dir(&file).expect("移除占位");
        // 失败的那次写没有留下记账：先到达（序号更小）的同键写照样生效
        let early = c.settings_order().claim(&fp_early);
        let mut p = patch(serde_json::json!({"overlayOpacity": 0.7}));
        assert!(c
            .write_settings_ordered(&mut p, early, false)
            .expect("写入"));
        c.read_settings(|x| {
            assert_eq!(
                x.settings.get("overlayOpacity"),
                Some(&serde_json::json!(0.7))
            );
        });
    }

    #[test]
    fn deferred_geometry_survives_a_failed_newer_write() {
        use std::sync::Arc;
        // 拖动提交写的形状：像素 + 锚点
        let pos = |x: i64, y: i64| {
            let anchor = serde_json::json!({"h": "left", "x": 0.25, "y": 0.5});
            serde_json::json!({"x": x, "y": y, "anchor": anchor})
        };
        for (fail, arrives_later) in [(false, false), (true, false), (false, true), (true, true)] {
            let dir = tempfile::tempdir().expect("临时目录");
            let c = Arc::new(ctx(dir.path()));
            let early = c.settings_order().fresh();
            let late = c.settings_order().fresh();
            let geometry_seq = if arrives_later {
                c.settings_order().fresh()
            } else {
                early
            };
            if fail {
                let file = &c.paths().settings_file;
                let _ = std::fs::remove_file(file);
                std::fs::create_dir(file).expect("占位目录");
            }
            let during_io = Arc::clone(&c);
            crate::settings::io_probe::set(Some(Box::new(move || {
                let value = if arrives_later {
                    serde_json::json!({"overlayPosDeck": pos(10, 20)})
                } else {
                    serde_json::json!({"overlayPosDeck": pos(70, 80)})
                };
                let mut geometry = patch(value);
                assert!(during_io
                    .write_settings_ordered(&mut geometry, geometry_seq, true)
                    .expect("几何合并写"));
            })));
            let mut newer = patch(serde_json::json!({"overlayPosDeck": pos(10, 20)}));
            let result = c.write_settings_ordered(&mut newer, late, false);
            crate::settings::io_probe::set(None);
            assert_eq!(result.is_err(), fail);
            c.read_settings(|state| {
                let expected = if fail && !arrives_later {
                    pos(70, 80)
                } else {
                    pos(10, 20)
                };
                assert_eq!(state.settings.get("overlayPosDeck"), Some(&expected));
                assert_eq!(state.settings.deferred_pending(), fail || arrives_later);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "settings_io")]
    fn settings_io_cannot_be_taken_inside_ctx() {
        let dir = tempfile::tempdir().expect("临时目录");
        let c = ctx(dir.path());
        c.with(|_| drop(c.settings_io()));
    }

    /// A2-11：「比对 → 下发 → 记账」在同一把小锁里：两条线程并发下发不同值时，不会有两次下发
    /// 同时在途（下发顺序 = 记账顺序），结束时已生效值恒等于最后一次真正下发的值。
    #[test]
    fn overlay_ignore_compare_send_record_is_atomic() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};
        let dir = tempfile::tempdir().expect("临时目录");
        let c = Arc::new(ctx(dir.path()));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let sent = Arc::new(Mutex::new(Vec::<bool>::new()));
        let workers: Vec<_> = (0..4)
            .map(|t| {
                let (c, in_flight, max_in_flight, sent) = (
                    Arc::clone(&c),
                    Arc::clone(&in_flight),
                    Arc::clone(&max_in_flight),
                    Arc::clone(&sent),
                );
                std::thread::spawn(move || {
                    for i in 0..200 {
                        let want = (i + t) % 2 == 0;
                        c.with(|x| x.overlay_ignoring = want);
                        let _ = c.apply_overlay_ignore_with(|v| {
                            let now = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                            max_in_flight.fetch_max(now, Ordering::SeqCst);
                            std::thread::yield_now();
                            sent.lock().expect("log").push(v);
                            in_flight.fetch_sub(1, Ordering::SeqCst);
                            Ok::<(), String>(())
                        });
                    }
                })
            })
            .collect();
        for w in workers {
            w.join().expect("线程");
        }
        assert_eq!(max_in_flight.load(Ordering::SeqCst), 1, "下发不得并发在途");
        let last = *sent.lock().expect("log").last().expect("至少下发过一次");
        assert_eq!(c.with(|x| x.overlay_ignoring_applied), Some(last));
        // 期望值与已生效值一致时不重发
        c.with(|x| x.overlay_ignoring = last);
        assert!(c
            .apply_overlay_ignore_with(|_| Ok::<(), String>(()))
            .is_none());
    }

    /// WP-2C W4 / P4-3（审阅 W4 的 P3 建议）：宿主自发写设置的副作用在串行闸**内**跑——副作用执行时
    /// `settings_serial` 仍被这次写持着（与 `set-setting` 同一把闸、同一顺序，AR-01），副作用恰跑一次、拿到写前的
    /// 旧热键、此刻补丁已落进内存；副作用跑完闸就放。落盘失败时不跑副作用，闸照样放。
    ///
    /// 生产里副作用是 `lib::run` 经 [`super::register_host_settings_effects`] 挂进来的进程级钩子，由
    /// [`super::write_host_settings`] 包进这里的 `effects` 闭包调用；钩子签名带 `tauri::AppHandle`（Wry 运行时），
    /// MockRuntime 驱动不了那一层，也没有测试注册入口，所以这里以测试闭包当钩子，直接驱动写段
    /// [`super::AppContext::write_host_settings_gated`]。
    #[test]
    fn host_settings_effects_run_inside_the_serial_gate() {
        let dir = tempfile::tempdir().expect("临时目录");
        let c = ctx(dir.path());
        let before = c.read_settings(|x| x.settings.text("hotkeyToggleOverlay").to_string());
        assert_ne!(before, "Alt+J", "夹具出厂热键不能与补丁同值");
        assert!(!c.settings.serial_held(), "写之前闸是空的");
        let mut calls = 0;
        let failed = c
            .write_host_settings_gated(
                &patch(serde_json::json!({"hotkeyToggleOverlay": "Alt+J"})),
                |prev_hotkey| {
                    calls += 1;
                    assert!(
                        c.settings.serial_held(),
                        "副作用跑的时候串行闸还被这次写持着"
                    );
                    assert_eq!(prev_hotkey, before, "副作用拿到写前的旧热键");
                    c.read_settings(|x| {
                        assert_eq!(
                            x.settings.text("hotkeyToggleOverlay"),
                            "Alt+J",
                            "跑副作用之前补丁已落盘"
                        );
                    });
                    vec!["probe".to_string()]
                },
            )
            .expect("写盘");
        assert_eq!(calls, 1, "副作用恰跑一次");
        assert_eq!(failed, ["probe"], "副作用的失败步骤原样返回");
        assert!(!c.settings.serial_held(), "副作用跑完闸就放");

        // 落盘失败（settings.json 被同名目录占住，原子写的 rename 必失败）：不跑副作用，闸照样放
        let file = c.paths().settings_file.clone();
        let _ = std::fs::remove_file(&file);
        std::fs::create_dir(&file).expect("占位目录");
        let mut skipped = 0;
        let res =
            c.write_host_settings_gated(&patch(serde_json::json!({"overlayOpacity": 0.3})), |_| {
                skipped += 1;
                Vec::new()
            });
        std::fs::remove_dir(&file).expect("移除占位");
        assert!(res.is_err(), "落盘失败要报错");
        assert_eq!(skipped, 0, "落盘失败不跑副作用");
        assert!(!c.settings.serial_held(), "失败路径也放闸");
    }

    #[test]
    fn stores_are_reachable_outside_the_lock() {
        let dir = tempfile::tempdir().expect("临时目录");
        let c = ctx(dir.path());
        let stores = c.stores();
        assert_eq!(stores.matches_revision(), 0);
        assert!(stores.store_issues().is_empty());
    }
}
