//! 窗口恢复：丢窗后再建的节流与预算、恢复计划，以及 WebView2 渲染进程失败的处置。

use super::*;

/* ─────────────────────── 窗口丢失后的再建闸门 ─────────────────────── */

/// 异常丢失后防抖再建，避免崩溃风暴连打窗口创建。
pub const LOST_WINDOW_REBUILD_DEBOUNCE_MS: u64 = 400;
/// 同一时间窗内最多再建次数。
pub const LOST_WINDOW_REBUILD_MAX: u32 = 5;
/// 再建次数统计窗口。
pub const LOST_WINDOW_REBUILD_WINDOW_MS: i64 = 60_000;

/// 窗口丢失后是否允许再建。
///
/// 应用退出 / 我方主动 destroy / 用户点关闭 → 绝不再建（避免退出死循环）。
#[must_use]
pub fn lost_window_rebuild_allowed(
    is_quitting: bool,
    owned_close: bool,
    user_closed: bool,
    should_be_visible: bool,
) -> bool {
    if is_quitting || owned_close || user_closed {
        return false;
    }
    should_be_visible
}

/// 时间窗耗尽则重置计数；窗内超过上限则拒绝。
#[must_use]
pub fn lost_window_rebuild_budget_ok(
    attempts: u32,
    window_start_ms: i64,
    now_ms: i64,
    max_attempts: u32,
    window_ms: i64,
) -> (bool, bool) {
    if window_start_ms <= 0 || now_ms - window_start_ms >= window_ms {
        return (true, true);
    }
    (attempts < max_attempts, false)
}

/// [`LostWindowRebuildGate::request`] 的结论。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RebuildDecision {
    /// 排一次防抖重建（调用方起定时器）
    Schedule(u64),
    /// 已经排过了，什么都不用做
    AlreadyPending,
    /// 预算用尽，拒绝（崩溃风暴）
    Suppressed,
}

impl Default for LostWindowRebuildGate {
    fn default() -> Self {
        Self::new(LOST_WINDOW_REBUILD_DEBOUNCE_MS)
    }
}

impl LostWindowRebuildGate {
    #[must_use]
    pub fn new(debounce_ms: u64) -> Self {
        LostWindowRebuildGate {
            attempts: 0,
            window_start: 0,
            pending: false,
            debounce_ms,
        }
    }

    #[must_use]
    pub fn pending(&self) -> bool {
        self.pending
    }

    /// 申请一次重建。
    pub fn request(&mut self, now_ms: i64) -> RebuildDecision {
        let (ok, reset) = lost_window_rebuild_budget_ok(
            self.attempts,
            self.window_start,
            now_ms,
            LOST_WINDOW_REBUILD_MAX,
            LOST_WINDOW_REBUILD_WINDOW_MS,
        );
        if reset {
            self.attempts = 0;
            self.window_start = now_ms;
        }
        if !ok {
            return RebuildDecision::Suppressed;
        }
        if self.pending {
            return RebuildDecision::AlreadyPending;
        }
        self.pending = true;
        RebuildDecision::Schedule(self.debounce_ms)
    }

    /// 防抖定时器到点：清 pending 并记一次尝试。
    pub fn fire(&mut self) {
        self.pending = false;
        self.attempts += 1;
    }

    /// 取消待处理的重建（主窗关闭 / 退出）。
    pub fn cancel_pending(&mut self) {
        self.pending = false;
    }
}

/// 丢了哪一扇窗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LostWindow {
    Overlay,
    Panel(ExtraPanel),
}

impl LostWindow {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            LostWindow::Overlay => "overlay",
            LostWindow::Panel(p) => p.label(),
        }
    }
}

/// [`WindowRecovery`] 的结论。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryPlan {
    /// 从没建过：立即建（冷启动的第一扇悬浮层不是「丢失」，不吃防抖）
    CreateNow,
    /// 起一个 `ms` 后的定时器，到点调 [`WindowRecovery::fire_overlay`] / [`WindowRecovery::fire_panels`]
    Schedule(u64),
    /// 已经排过一次，什么都不用做
    AlreadyPending,
    /// 不补建，附理由（写进日志）
    Skip(&'static str),
}

/// 补建闸门拒绝时的理由（日志用）。
pub const SKIP_QUITTING: &str = "应用正在退出";
pub const SKIP_OWNED: &str = "我方主动销毁（设置关掉独立面板 / 退出清理）";
pub const SKIP_USER: &str = "用户关闭了这扇窗";
pub const SKIP_NOT_WANTED: &str = "此刻本就不该显示";
pub const SKIP_STORM: &str = "60 s 内已补建 5 次（崩溃风暴），不再补建";

impl WindowRecovery {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 记一次「窗口建出来了」：清掉该窗的主动 / 用户关闭标记。
    pub fn note_created(&mut self, which: LostWindow) {
        let label = which.label();
        self.owned_closing.retain(|l| *l != label);
        self.user_closed.retain(|l| *l != label);
        if which == LostWindow::Overlay {
            self.overlay_created = true;
        }
    }

    /// 我方要 `destroy()` 这扇窗了（在调 destroy 之前记）。
    pub fn note_owned_close(&mut self, which: LostWindow) {
        let label = which.label();
        if !self.owned_closing.contains(&label) {
            self.owned_closing.push(label);
        }
        if let LostWindow::Panel(p) = which {
            self.panels_pending.retain(|q| *q != p);
        }
    }

    /// 用户关了这扇窗（`CloseRequested`）。
    pub fn note_user_close(&mut self, which: LostWindow) {
        let label = which.label();
        if !self.user_closed.contains(&label) {
            self.user_closed.push(label);
        }
    }

    /// 窗口没了（`Destroyed`）或「该显示却没有窗口」：要不要补建、怎么补。
    pub fn on_lost(
        &mut self,
        which: LostWindow,
        is_quitting: bool,
        should_be_visible: bool,
        now_ms: i64,
    ) -> RecoveryPlan {
        let label = which.label();
        let owned = self.owned_closing.contains(&label);
        let user = self.user_closed.contains(&label);
        if !lost_window_rebuild_allowed(is_quitting, owned, user, should_be_visible) {
            return RecoveryPlan::Skip(if is_quitting {
                SKIP_QUITTING
            } else if owned {
                SKIP_OWNED
            } else if user {
                SKIP_USER
            } else {
                SKIP_NOT_WANTED
            });
        }
        if which == LostWindow::Overlay && !self.overlay_created {
            return RecoveryPlan::CreateNow;
        }
        let gate = match which {
            LostWindow::Overlay => &mut self.overlay_gate,
            LostWindow::Panel(_) => &mut self.panel_gate,
        };
        let plan = match gate.request(now_ms) {
            RebuildDecision::Schedule(ms) => {
                self.storm_logged = false;
                RecoveryPlan::Schedule(ms)
            }
            RebuildDecision::AlreadyPending => RecoveryPlan::AlreadyPending,
            RebuildDecision::Suppressed => return RecoveryPlan::Skip(SKIP_STORM),
        };
        if let LostWindow::Panel(p) = which {
            if !self.panels_pending.contains(&p) {
                self.panels_pending.push(p);
            }
        }
        plan
    }

    /// 崩溃风暴的日志该不该打（每轮风暴只打一次）。
    pub fn should_log_storm(&mut self) -> bool {
        !std::mem::replace(&mut self.storm_logged, true)
    }

    /// 悬浮层的防抖定时器到点：记一次尝试。
    pub fn fire_overlay(&mut self) {
        self.overlay_gate.fire();
    }

    /// 面板的防抖定时器到点：记一次尝试，交出这一阵里丢掉的全部面板。
    pub fn fire_panels(&mut self) -> Vec<ExtraPanel> {
        self.panel_gate.fire();
        std::mem::take(&mut self.panels_pending)
    }

    /// 退出：取消一切待建。
    pub fn cancel_all(&mut self) {
        self.overlay_gate.cancel_pending();
        self.panel_gate.cancel_pending();
        self.main_reload_gate.cancel_pending();
        self.panels_pending.clear();
    }

    /// 主窗渲染进程失败：要不要 reload、多久之后。风暴（60 s 内已 reload 5 次）时停手，
    /// 并且只在这一轮风暴的第一次要求告警。
    pub fn on_main_render_failed(&mut self, is_quitting: bool, now_ms: i64) -> RenderFailurePlan {
        if is_quitting {
            return RenderFailurePlan::Skip(SKIP_QUITTING);
        }
        match self.main_reload_gate.request(now_ms) {
            RebuildDecision::Schedule(ms) => {
                self.main_storm_announced = false;
                RenderFailurePlan::ReloadMain(ms)
            }
            RebuildDecision::AlreadyPending => RenderFailurePlan::AlreadyPending,
            RebuildDecision::Suppressed => RenderFailurePlan::Storm {
                announce: !std::mem::replace(&mut self.main_storm_announced, true),
            },
        }
    }

    /// 主窗 reload 的防抖定时器到点：记一次尝试。
    pub fn fire_main_reload(&mut self) {
        self.main_reload_gate.fire();
    }

    /// 记下上一个进程因浏览器进程退出而自动重启的时刻（宿主从继承的环境变量读出，没有为 `None`）。
    pub fn set_prior_browser_restart(&mut self, at_ms: Option<i64>) {
        self.prior_browser_restart_ms = at_ms;
    }

    /// WebView2 浏览器进程退出：主窗、悬浮层、各面板共用的 WebView2 环境已失效，reload 必然失败
    /// （真机 `0x8007139F`），只能整应用重启一次。每扇 webview 各报一次，只有第一次要求重启；上一个进程因同一原因
    /// 重启后不到 [`BROWSER_RESTART_COOLDOWN_MS`] 又退出 → 不再重启（免得无限重启），告警一次。
    pub fn on_browser_process_exited(&mut self, now_ms: i64) -> RenderFailurePlan {
        if self.browser_restart_requested {
            return RenderFailurePlan::AlreadyPending;
        }
        let recent = self.prior_browser_restart_ms.is_some_and(|at| {
            let since = now_ms.saturating_sub(at);
            (0..BROWSER_RESTART_COOLDOWN_MS).contains(&since)
        });
        if recent {
            return RenderFailurePlan::Storm {
                announce: !std::mem::replace(&mut self.main_storm_announced, true),
            };
        }
        self.browser_restart_requested = true;
        RenderFailurePlan::RestartApp
    }
}

/// 浏览器进程退出后自动重启的冷却：上一个进程因此重启后这么久之内又退出，就不再自动重启。
pub const BROWSER_RESTART_COOLDOWN_MS: i64 = 60_000;

/* ─────────────────────── WebView2 渲染进程失败 ─────────────────────── */

/// `COREWEBVIEW2_PROCESS_FAILED_KIND` 的取值（WebView2 SDK；与 `webview2-com-sys` 同值）。
pub mod process_failed_kind {
    pub const BROWSER_PROCESS_EXITED: i32 = 0;
    pub const RENDER_PROCESS_EXITED: i32 = 1;
    pub const RENDER_PROCESS_UNRESPONSIVE: i32 = 2;
    pub const FRAME_RENDER_PROCESS_EXITED: i32 = 3;
    pub const UTILITY_PROCESS_EXITED: i32 = 4;
    pub const SANDBOX_HELPER_PROCESS_EXITED: i32 = 5;
    pub const GPU_PROCESS_EXITED: i32 = 6;
    pub const PPAPI_PLUGIN_PROCESS_EXITED: i32 = 7;
    pub const PPAPI_BROKER_PROCESS_EXITED: i32 = 8;
    pub const UNKNOWN_PROCESS_EXITED: i32 = 9;
}

/// 一次 `ProcessFailed` 事件带来的取证信息（`ICoreWebView2ProcessFailedEventArgs(2)`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderProcessFailure {
    /// [`process_failed_kind`]；读不到为 -1
    pub kind: i32,
    /// `COREWEBVIEW2_PROCESS_FAILED_REASON`（老运行时没有 Args2 时缺省）
    pub reason: Option<i32>,
    /// 子进程退出码（同上）
    pub exit_code: Option<i32>,
}

impl Default for RenderProcessFailure {
    fn default() -> Self {
        RenderProcessFailure {
            kind: -1,
            reason: None,
            exit_code: None,
        }
    }
}

impl RenderProcessFailure {
    /// 日志里的种类名（`COREWEBVIEW2_PROCESS_FAILED_KIND`）。
    #[must_use]
    pub fn kind_name(&self) -> &'static str {
        use process_failed_kind as k;
        match self.kind {
            k::BROWSER_PROCESS_EXITED => "browser-process-exited",
            k::RENDER_PROCESS_EXITED => "render-process-exited",
            k::RENDER_PROCESS_UNRESPONSIVE => "render-process-unresponsive",
            k::FRAME_RENDER_PROCESS_EXITED => "frame-render-process-exited",
            k::UTILITY_PROCESS_EXITED => "utility-process-exited",
            k::SANDBOX_HELPER_PROCESS_EXITED => "sandbox-helper-process-exited",
            k::GPU_PROCESS_EXITED => "gpu-process-exited",
            k::PPAPI_PLUGIN_PROCESS_EXITED => "ppapi-plugin-process-exited",
            k::PPAPI_BROKER_PROCESS_EXITED => "ppapi-broker-process-exited",
            k::UNKNOWN_PROCESS_EXITED => "unknown-process-exited",
            _ => "unreadable",
        }
    }

    /// 日志里的原因名（`COREWEBVIEW2_PROCESS_FAILED_REASON`）。
    #[must_use]
    pub fn reason_name(&self) -> &'static str {
        match self.reason {
            None => "n/a",
            Some(0) => "unexpected",
            Some(1) => "unresponsive",
            Some(2) => "terminated",
            Some(3) => "crashed",
            Some(4) => "launch-failed",
            Some(5) => "out-of-memory",
            Some(6) => "profile-deleted",
            Some(_) => "other",
        }
    }
}

/// 渲染进程失败之后怎么办。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderFailurePlan {
    /// 主窗：`ms` 后 reload（防抖 + 60 s 内至多 5 次）
    ReloadMain(u64),
    /// 悬浮层 / 独立面板：销毁这扇窗（不记「我方销毁」），随后的 `Destroyed` 走补建闸门，
    /// 同样防抖、限流
    Rebuild(LostWindow),
    /// 主窗 reload 已经排上了
    AlreadyPending,
    /// 主窗崩溃风暴：不再 reload；`announce` 为真时告警一次（error 日志 + 原生错误框）。
    /// 浏览器进程在自动重启后的冷却期内又退出，同样落到这里（不再重启）
    Storm { announce: bool },
    /// WebView2 浏览器进程退出：环境已失效，reload / 原地补建都救不回来——整应用重启一次
    /// （主窗、悬浮层、面板一并重建）。同一进程里只给一次，其余 webview 的同一事件得 [`Self::AlreadyPending`]
    RestartApp,
    /// 渲染进程初次未响应：先停写状态流、待整份重发；宿主另在恢复期内观察有效心跳，持续无响应才恢复窗口。
    /// （页面一时繁忙时继续往 Channel 里灌只会越积越多）；恢复靠渲染层的心跳确认，真正退出时另有事件
    StallStream,
    /// 不处理（附理由，进日志）
    Skip(&'static str),
}

/// WebView2 会自己重启的子进程（GPU / 工具 / 沙箱辅助 / 插件）：页面不受影响，只记日志。
pub const SKIP_SELF_HEALING: &str = "WebView2 会自行重启这个子进程，页面不受影响";
/// 不是本应用登记的窗口。
pub const SKIP_UNKNOWN_WINDOW: &str = "不是本应用登记的窗口";

/// [`RenderFailurePlan`] 的判定（纯状态机）。
///
/// 只有「浏览器进程退出」（整个 WebView2 环境没了，每扇 webview 各报一次）与「渲染进程退出」
/// （崩溃 / 被杀 / OOM）需要恢复：渲染进程退出时主窗 reload，悬浮层 / 面板销毁后补建；浏览器进程退出时
/// 环境已失效，整应用重启一次（[`WindowRecovery::on_browser_process_exited`]，真机缺陷 #1）。「渲染进程未响应」可能只是
/// 一时繁忙：先停写状态流（[`RenderFailurePlan::StallStream`]）；宿主恢复期结束仍无有效心跳时，再按渲染失败恢复。
/// 退出中一律不动。
pub fn render_failure_plan(
    label: &str,
    failure: &RenderProcessFailure,
    is_quitting: bool,
    recovery: &mut WindowRecovery,
    now_ms: i64,
) -> RenderFailurePlan {
    use process_failed_kind as k;
    match failure.kind {
        k::BROWSER_PROCESS_EXITED | k::RENDER_PROCESS_EXITED | k::RENDER_PROCESS_UNRESPONSIVE => {}
        _ => return RenderFailurePlan::Skip(SKIP_SELF_HEALING),
    }
    if is_quitting {
        return RenderFailurePlan::Skip(SKIP_QUITTING);
    }
    let ours = label == crate::labels::MAIN_LABEL
        || label == crate::labels::OVERLAY_LABEL
        || EXTRA_PANELS.into_iter().any(|p| p.label() == label);
    if !ours {
        return RenderFailurePlan::Skip(SKIP_UNKNOWN_WINDOW);
    }
    if failure.kind == k::RENDER_PROCESS_UNRESPONSIVE {
        return RenderFailurePlan::StallStream;
    }
    if failure.kind == k::BROWSER_PROCESS_EXITED {
        return recovery.on_browser_process_exited(now_ms);
    }
    if label == crate::labels::MAIN_LABEL {
        return recovery.on_main_render_failed(false, now_ms);
    }
    if label == crate::labels::OVERLAY_LABEL {
        return RenderFailurePlan::Rebuild(LostWindow::Overlay);
    }
    EXTRA_PANELS
        .into_iter()
        .find(|p| p.label() == label)
        .map_or(RenderFailurePlan::Skip(SKIP_UNKNOWN_WINDOW), |p| {
            RenderFailurePlan::Rebuild(LostWindow::Panel(p))
        })
}
