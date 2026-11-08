//! 悬浮层 / 剪贴板 / 窗口恢复的**纯策略**。
//!
//! 这里不碰 Tauri、不碰文件系统：所有判定都是可直接单测的纯函数，
//! hm-app 的 `overlay.rs` / `windows.rs` / `clipboard.rs` 只负责把事实喂进来、把结论作用到窗口上。
//!
//! 从 hm-app `src/policy.rs` 整文件下沉到本 crate，调用方直接从本模块引。吃 `hm_memory::protocol::HsWindow`
//! 原始快照的几个函数（`hs_window_fingerprint`、`hs_window_to_vm`、`overlay_placement` 的入参转换）
//! 与对拍 `ipc::validate` 的契约用例留在 hm-app 的 `policy.rs`——本 crate 不依赖 hm-memory。

use hm_contract::overlay::{OverlayHotkeyAction, OverlayHotkeyPayload, OverlayRectVM};
use hm_contract::types::{DipRect, HsWindowVM};

mod overlay;
pub use overlay::{
    alt_peek_active, click_through_decision, click_through_should_ignore,
    foreground_is_own_overlay, hide_overlay_when_hs_exited, hs_window_fresh,
    overlay_ignore_from_request, overlay_placement_for_client, overlay_placement_matches,
    overlay_scene_flags, overlay_should_show, overlay_target_bounds, window_visibility_action,
    OverlayGeom, OverlayPlacement, OverlayShowInput, PhysicalClient, Platform,
    WindowVisibilityAction, OVERLAY_PEEK_CHANNEL,
};

mod display;
pub use display::{display_matching, gap_distance_sq, overlap_area, DisplaySig, MonitorArea};

mod panels;
pub use panels::{
    extra_panel_should_show, normalize_hotkey_accel, ExtraPanel, ExtraPanelShowInput,
    OverlayHotkey, EXTRA_PANELS, OVERLAY_HOTKEY_BINDINGS, OVERLAY_HOTKEY_CHANNEL,
};

mod recovery;
pub use recovery::{
    lost_window_rebuild_allowed, lost_window_rebuild_budget_ok, process_failed_kind,
    render_failure_plan, LostWindow, RebuildDecision, RecoveryPlan, RenderFailurePlan,
    RenderProcessFailure, BROWSER_RESTART_COOLDOWN_MS, LOST_WINDOW_REBUILD_DEBOUNCE_MS,
    LOST_WINDOW_REBUILD_MAX, LOST_WINDOW_REBUILD_WINDOW_MS, SKIP_NOT_WANTED, SKIP_OWNED,
    SKIP_QUITTING, SKIP_SELF_HEALING, SKIP_STORM, SKIP_UNKNOWN_WINDOW, SKIP_USER,
};

/// 多窗口 `state` 推送合并窗口。
pub const BROADCAST_DEBOUNCE_MS: u64 = 80;

/// 跟窗采样节拍：进程内 `hm_memory::window::WindowTracker` 每 150 ms 采一次。
pub const HS_WINDOW_POLL_MS: u64 = 150;

/// 穿透命中测试节拍：60 fps。
pub const CLICK_THROUGH_POLL_MS: u64 = 16;

/// 悬浮层跟窗的最小客户区（DIP）：比这更小多半是登录 / 加载期的过渡窗口，宁可回落按显示器。
pub const HS_WINDOW_MIN_FOLLOW_SIDE: f64 = 200.0;

/// 跟窗快照的新鲜度（ms）。超期即当作「读不到窗口」回落按显示器，而不是一直贴在一个
/// 早就不存在的矩形上。
pub const HS_WINDOW_STALE_MS: i64 = 15_000;

/// 悬浮层置顶层级。
///
/// Tauri v2 没有分级置顶 API，只有 `set_always_on_top(bool)`；Windows 上它走
/// `SetWindowPos(HWND_TOPMOST)`。
/// 留常量在这里是为了让「层级是刻意选的」这件事不丢。
pub const OVERLAY_ALWAYS_ON_TOP: bool = true;

/* ───────────────────────── 主窗 / 托盘 / 剪贴板 ───────────────────────── */

/// 托盘模式：非退出关闭改隐藏。
///
/// `tray_present` 是硬前提——托盘建不出来时仍去隐藏，会得到一个「窗口没了、托盘也没有」的僵尸进程。
#[must_use]
pub fn main_window_close_should_hide(
    is_quitting: bool,
    minimize_to_tray: bool,
    tray_present: bool,
) -> bool {
    !is_quitting && minimize_to_tray && tray_present
}

/// 托盘驻留：有托盘且非退出时，窗口全关也不退出。
#[must_use]
pub fn should_stay_alive_for_tray(has_tray: bool, is_quitting: bool) -> bool {
    has_tray && !is_quitting
}

/// 显示器布局变化探测（Tauri 没有显示器增删 / 参数变化的事件，由进程探测那一拍轮询）。
#[derive(Debug, Default)]
pub struct DisplayWatch {
    last: Option<Vec<DisplaySig>>,
}

/// `RunEvent::ExitRequested` 怎么处理（主动退出与最后一扇窗关了都走这里）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitRequestPlan {
    /// 我方正在重建主窗，暂时没有窗口：仅拦下隐式窗口全关退出。
    StayAliveForWindowRecovery,
    /// 窗口全关但托盘还在：拦下退出，进程驻留托盘。
    StayAliveForTray,
    /// 拦下退出，先等 OBS 停掉本端开的录像（≤ `OBS_SETTLE_QUIT_MS`），再清理并退出。
    SettleObsThenExit,
    /// 直接清理退出。
    Shutdown,
}

/// 退出请求的输入。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// 六个互相独立的是非量，不拆枚举
pub struct ExitRequestInput {
    /// 这次请求是「最后一扇窗关了」触发的（Tauri `ExitRequested { code: None }`），
    /// 而不是显式 `app.exit(code)`（托盘「退出」/ 冒烟 / 恢复备份）。
    pub all_windows_closed: bool,
    /// 托盘实例真的在（[`main_window_close_should_hide`] 的同一前提）。
    pub has_tray: bool,
    pub is_quitting: bool,
    /// OBS 集成在跑。
    pub obs_running: bool,
    /// 已经为 OBS 拦过一次。
    pub obs_settled: bool,
    /// 这次退出拦得住（Tauri 的 `restart()` 拦不住）。
    pub can_prevent: bool,
}

/// 退出时先等 OBS 停录；已 settle 过就不再拦。
///
/// 从 hm-app `integrations/obs.rs` 搬来。
#[must_use]
pub fn obs_should_hold_quit(already_settled: bool, has_client: bool) -> bool {
    !already_settled && has_client
}

/// 退出请求的决策（纯函数）。
#[must_use]
pub fn exit_request_plan(input: ExitRequestInput) -> ExitRequestPlan {
    if !input.can_prevent {
        return ExitRequestPlan::Shutdown;
    }
    if input.all_windows_closed && should_stay_alive_for_tray(input.has_tray, input.is_quitting) {
        return ExitRequestPlan::StayAliveForTray;
    }
    if obs_should_hold_quit(input.obs_settled, input.obs_running) {
        return ExitRequestPlan::SettleObsThenExit;
    }
    ExitRequestPlan::Shutdown
}

/// 第二个实例启动时本进程怎么办（单实例插件的回调）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecondInstancePlan {
    /// 常态：把主窗拉到前台
    ShowMain,
    /// 本进程正在退出（托盘「退出」后等 OBS 收尾 / 同步清理中）：第二实例已把参数转交过来并自行退出，
    /// 本进程收尾完就没有任何实例在跑了——记下来，`RunEvent::Exit` 收尾末尾重启一次
    RestartAfterExit,
}

/// [`SecondInstancePlan`] 的判定（纯函数）。冒烟模式从不重启。
#[must_use]
pub fn second_instance_plan(is_quitting: bool, smoke: bool) -> SecondInstancePlan {
    if is_quitting && !smoke {
        SecondInstancePlan::RestartAfterExit
    } else {
        SecondInstancePlan::ShowMain
    }
}

/// 关掉「常驻托盘图标」（托盘被拆）时要不要把主窗拉回来：主窗藏着且不是冒烟。
#[must_use]
pub fn tray_disabled_should_reveal_main(visible: bool, smoke: bool) -> bool {
    !visible && !smoke
}

/// 「我方回合」提醒闪哪扇窗的任务栏按钮。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnFlashTarget {
    /// 主窗在任务栏上（可见，含最小化）：闪主窗
    Main,
    /// 主窗收在托盘里（出厂「关窗 = 收进托盘」，没有任务栏按钮，闪了也看不见）：改闪炉石窗口的
    /// 任务栏按钮，玩家切回炉石即停（`FLASHW_TIMERNOFG`）
    Hearthstone(isize),
    /// 两者都不行（主窗不在任务栏、读不到炉石窗口）：不闪
    Nothing,
}

/// [`TurnFlashTarget`] 的判定（纯函数）。
#[must_use]
pub fn turn_flash_target(main_on_taskbar: bool, hs_hwnd: Option<isize>) -> TurnFlashTarget {
    match (main_on_taskbar, hs_hwnd) {
        (true, _) => TurnFlashTarget::Main,
        (false, Some(h)) => TurnFlashTarget::Hearthstone(h),
        (false, None) => TurnFlashTarget::Nothing,
    }
}

/// `inGame` 且 `myTurn` 从 false→true 时任务栏闪烁。
#[must_use]
pub fn should_flash_turn(notify_enabled: bool, my_turn: bool, last_my_turn: bool) -> bool {
    notify_enabled && my_turn && !last_my_turn
}

/// 剪贴板轮询节拍：托盘隐藏且炉石未运行时降频。
#[must_use]
pub fn clipboard_poll_interval_ms(hidden_to_tray: bool, hs_running: bool) -> u64 {
    if hidden_to_tray && !hs_running {
        8000
    } else {
        2000
    }
}

/// 托盘此刻在、主窗藏着才算藏进托盘。
#[must_use]
pub fn clipboard_hidden_to_tray(tray_present: bool, visible: bool) -> bool {
    tray_present && !visible
}

/// 「刚才那局战绩没能保存」系统通知的节流窗：同一次运行里 10 分钟最多一条。
pub const LOST_MATCH_NOTICE_THROTTLE_MS: i64 = 10 * 60 * 1000;

/// 本次运行又有对局没存上之后，该不该发系统通知。
///
/// 主窗看得见时不发（主窗自己弹 toast）；看不见（藏在托盘 / 最小化，游戏中常见）才发，且距上一条已发出的
/// 通知不足 [`LOST_MATCH_NOTICE_THROTTLE_MS`] 不发。`last_sent` 是本次运行上一条发出的时刻，没发过为 `None`。
#[must_use]
pub fn lost_match_notice_due(main_visible: bool, last_sent: Option<i64>, now: i64) -> bool {
    if main_visible {
        return false;
    }
    match last_sent {
        Some(at) => now.saturating_sub(at) >= LOST_MATCH_NOTICE_THROTTLE_MS,
        None => true,
    }
}

/// 要不要排一次更新检查：设置开着检查更新、且还没排过。
#[must_use]
pub fn update_check_should_schedule(check_updates: bool, already_scheduled: bool) -> bool {
    check_updates && !already_scheduled
}

/// 卡组库里的下一套（「下一套卡组」的**唯一**实现：热键与悬浮层工具条都经宿主走到这里）。
///
/// - 库为空 → `None`；当前卡组不在库里（手动粘贴的临时牌表、竞技场套牌）→ 库里第一套。
/// - 当前卡组先按码文本、认不出再按**牌表指纹**在库里定位（同一副牌的另一种写法——游戏收藏
///   复制的官方码、旧码缺尾 0x00、多 owner 备牌排序——文本不同，按文本比较会认不出、回到第一套）。
/// - 从当前位置往后（到底回绕）找第一套**牌表与当前不同**的：库里同一牌表存了多份（连点两次「保存
///   当前卡组」即得同码两份；游戏码与组卡器码各存一份即同牌表两份）时，旧实现「下一套」恰好是另一份
///   同牌表、导入后什么都没变，原地打转、永远到不了真正的下一套。
/// - 库里每一套都与当前同牌表（只存了这一套，或存了它的几份）→ `None`：没有可换的。
#[must_use]
pub fn next_deck_code(decks: &[String], current_code: Option<&str>) -> Option<String> {
    let first = decks.first()?;
    let Some(current) = current_code.filter(|c| !c.is_empty()) else {
        return Some(first.clone());
    };
    let same_list =
        |d: &String| hm_core::deckstring::matches_share_deck_list(Some(d.as_str()), Some(current));
    let Some(at) = decks
        .iter()
        .position(|d| d == current)
        .or_else(|| decks.iter().position(same_list))
    else {
        return Some(first.clone());
    };
    (1..decks.len())
        .map(|step| &decks[(at + step) % decks.len()])
        .find(|d| !same_list(d))
        .cloned()
}

/// 防抖 + 次数上限的再建闸门。
///
/// Rust 侧把「调度」交还给调用方：`request` 只回答「现在准不准再建、要不要等防抖」，
/// 真正的定时器在 hm-app `windows` 里用 `tauri::async_runtime` 起——
/// 这样闸门本身仍是可单测的纯状态机。
#[derive(Debug)]
pub struct LostWindowRebuildGate {
    attempts: u32,
    window_start: i64,
    pending: bool,
    debounce_ms: u64,
}

/// 窗口丢失后的补建编排：[`LostWindowRebuildGate`] 真正接进来的那一层。
///
/// 悬浮层一道闸门，四个独立面板**共用**一道闸门
/// （400 ms 防抖把同一阵崩溃里丢的几扇合成一次补建，60 s 内至多 5 次）。
/// 我方主动销毁（设置关掉独立面板 / 退出清理）与用户关窗不补建；退出中不补建；
/// 此刻本就不该显示的不补建。
#[derive(Debug, Default)]
pub struct WindowRecovery {
    overlay_gate: LostWindowRebuildGate,
    panel_gate: LostWindowRebuildGate,
    panels_pending: Vec<ExtraPanel>,
    owned_closing: Vec<&'static str>,
    user_closed: Vec<&'static str>,
    overlay_created: bool,
    /// 崩溃风暴的日志只打一次，别每 150 ms 刷屏
    storm_logged: bool,
    /// 主窗渲染进程失败后的 reload 闸门（与补建同一套防抖 / 60 s 至多 5 次）
    main_reload_gate: LostWindowRebuildGate,
    /// 主窗崩溃风暴只告警一次（弹框 + error 日志）；浏览器进程反复退出（不再自动重启）共用这一位
    main_storm_announced: bool,
    /// 本进程已因 WebView2 浏览器进程退出要求过整应用重启：其余 webview 随后各报一次，只算同一次
    browser_restart_requested: bool,
    /// 上一个进程因浏览器进程退出而自动重启的时刻（墙钟毫秒，宿主经环境变量交下来）
    prior_browser_restart_ms: Option<i64>,
}

#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
