//! 悬浮层 / 剪贴板 / 窗口恢复的**纯策略**（`archive/electron-ts:src/main/overlayPolicy.ts` 的 Rust 对位）。
//!
//! 这里不碰 Tauri、不碰文件系统：与 TS 侧一样，所有判定都是可直接单测的纯函数，
//! `overlay.rs` / `windows.rs` / `clipboard.rs` 只负责把事实喂进来、把结论作用到窗口上。
//! 用例与 `archive/electron-ts:src/main/test/overlayPolicy.test.ts` 逐条对照。
//!
//! # TS → Rust 对应
//!
//! | TS (`overlayPolicy.ts`) | Rust |
//! | --- | --- |
//! | `overlayShouldShow` | [`overlay_should_show`] |
//! | `overlaySceneFlags` | [`overlay_scene_flags`] |
//! | `hideOverlayWhenHsExited` | [`hide_overlay_when_hs_exited`] |
//! | `hsWindowFingerprint` | [`hs_window_fingerprint`] |
//! | `hsWindowToVM` | [`hs_window_to_vm`] |
//! | `hsWindowFresh` / `HS_WINDOW_STALE_MS` | [`hs_window_fresh`] / [`HS_WINDOW_STALE_MS`] |
//! | `overlayTargetBounds` | [`overlay_target_bounds`] |
//! | `overlayClickThroughIgnore` | [`overlay_click_through_ignore`] |
//! | `overlayIgnoringForceRefreshSeed` | [`overlay_ignoring_force_refresh_seed`] |
//! | `windowVisibilityAction` | [`WindowVisibilityAction`] / [`window_visibility_action`] |
//! | `mainWindowCloseShouldHide` | [`main_window_close_should_hide`] |
//! | `shouldFlashTurn` | [`should_flash_turn`] |
//! | `clipboardPollIntervalMs` / `clipboardHiddenToTray` | [`clipboard_poll_interval_ms`] / [`clipboard_hidden_to_tray`] |
//! | `trayDisabledShouldRevealMain` | [`tray_disabled_should_reveal_main`] |
//! | `shouldStayAliveForTray` | [`should_stay_alive_for_tray`]（经 [`exit_request_plan`] 接到 `ExitRequested`） |
//! | `nextDeckCode` | [`next_deck_code`] |
//! | `EXTRA_PANELS` / `extraPanel*` | [`ExtraPanel`] 及其方法 |
//! | `OVERLAY_HOTKEY_BINDINGS` | [`OVERLAY_HOTKEY_BINDINGS`]（`parseOverlayHotkeyPayload` 是接收端校验，归渲染层） |
//! | `LostWindowRebuildGate` | [`LostWindowRebuildGate`] |
//! | `updateCheckShouldSchedule` | [`update_check_should_schedule`] |
//! | `stateContentKey` | [`crate::state::StateFrame::hot_key`] |
//! | `rendererWebPreferences` | **不移植**：Tauri 的 webview 没有 preload / sandbox 那套开关 |
//! | `fullscreenOverlayShouldShow` | [`fullscreen_overlay_should_show`]（TS 已退化为恒等，保留以锁语义） |

use hm_core::types::{DipRect, HsWindowMode, HsWindowVM};
use hm_memory::protocol::{HsWindow, WindowMode};
use serde::{Deserialize, Serialize};

/// 多窗口 `state` 推送合并窗口（TS `BROADCAST_DEBOUNCE_MS`）。
pub const BROADCAST_DEBOUNCE_MS: u64 = 80;

/// 跟窗采样节拍：进程内 [`hm_memory::window::WindowTracker`] 每 150 ms 采一次（规格 §2.4）。
pub const HS_WINDOW_POLL_MS: u64 = 150;

/// 穿透命中测试节拍：60 fps。
pub const CLICK_THROUGH_POLL_MS: u64 = 16;

/// 悬浮层跟窗的最小客户区（DIP）：比这更小多半是登录 / 加载期的过渡窗口，宁可回落按显示器。
pub const HS_WINDOW_MIN_FOLLOW_SIDE: f64 = 200.0;

/// 跟窗快照的新鲜度（ms）。超期即当作「读不到窗口」回落按显示器，而不是一直贴在一个
/// 早就不存在的矩形上。
pub const HS_WINDOW_STALE_MS: i64 = 15_000;

/// 悬浮层置顶层级（TS `OVERLAY_ALWAYS_ON_TOP_LEVEL = 'screen-saver'`）。
///
/// Tauri v2 没有分级置顶 API，只有 `set_always_on_top(bool)`；Windows 上它走
/// `SetWindowPos(HWND_TOPMOST)`，与 Electron 的 `screen-saver` 档同一层。
/// 留常量在这里是为了让「层级是刻意选的」这件事不丢。
pub const OVERLAY_ALWAYS_ON_TOP: bool = true;

/* ───────────────────────────── 显隐 ───────────────────────────── */

/// [`overlay_should_show`] 的入参（TS 同名函数的对象参数）。
#[derive(Debug, Clone, Copy, Default)]
pub struct OverlayShowInput {
    pub overlay_enabled: bool,
    pub overlay_preview: bool,
    pub hide_when_hs_exited: bool,
    pub in_game: bool,
    pub scene_gameplay: bool,
    /// LoadingScreen DRAFT 或内存读到三张候选
    pub arena_drafting: bool,
    /// 炉石是否在前台。**`None` = 未知**（跟窗关闭 / 窗口没找到），
    /// 未知时一律不因失焦隐藏——宁可多显示也不要因为读不到状态把悬浮层整层吞掉（O1 fail-open）。
    pub hs_foreground: Option<bool>,
    /// 炉石是否最小化；未知同上
    pub hs_minimized: Option<bool>,
    /// 设置项 `overlayHideWhenUnfocused`
    pub hide_when_unfocused: bool,
    /// 前台窗口是**本进程的悬浮层 / 独立面板窗**（UI-01）。
    ///
    /// 独立面板窗可聚焦（搜索框要收键盘），用户点它时前台就变成 HearthMate：
    /// 若仍按「炉石不在前台」处理，150 ms 后失焦隐藏，面板闪没。这种情况下用户仍在「玩炉石」，
    /// 按炉石在前台算。全屏悬浮层自 IR2-J-02 起 `focusable(false)`，点它不再激活；
    /// 仍留在名单里兜底。主窗不在此列（切到主窗就是离开了游戏）。
    pub own_overlay_foreground: bool,
    /// 主播模式：遮罩必须常驻，不随失焦消失
    pub streamer_mode: bool,
}

/// 全屏悬浮层是否该显示（TS `overlayShouldShow`，判定顺序逐条一致）。
#[must_use]
pub fn overlay_should_show(o: &OverlayShowInput) -> bool {
    if !o.overlay_enabled {
        return false;
    }
    if o.overlay_preview {
        return true;
    }
    if o.hide_when_hs_exited {
        return false;
    }
    if !(o.in_game || o.scene_gameplay || o.arena_drafting) {
        return false;
    }
    // 最小化：游戏画面根本不在屏幕上，盖着的只会是别的窗口，与设置项无关
    if o.hs_minimized == Some(true) {
        return false;
    }
    if o.streamer_mode {
        return true;
    }
    // 前台是自家悬浮层 / 面板时按「炉石在前台」算（UI-01）
    if o.hide_when_unfocused && o.hs_foreground == Some(false) && !o.own_overlay_foreground {
        return false;
    }
    true
}

/// 前台窗口句柄是不是本进程的悬浮层 / 独立面板之一（UI-01）。
///
/// 句柄按 `isize` 比（Win32 `HWND` 的整数值）；`0` / 缺省 = 没有前台窗口，不算。
/// 主窗**不**在 `own` 里：切到主窗就是离开了游戏，照常失焦隐藏。
#[must_use]
pub fn foreground_is_own_overlay(foreground: Option<isize>, own: &[isize]) -> bool {
    foreground.is_some_and(|h| h != 0 && own.contains(&h))
}

/// 场景标志（TS `overlaySceneFlags`）。
///
/// Arena.log 已离开选秀态（做好准备等）时，勿因内存里残留的三选一或 DRAFT 场景吊着悬浮层；
/// 地下竞技场输后重抽（REDRAFTING）仍是选秀态（B3-12，谓词见 `arena_offer_ui_drafting`）。
#[must_use]
pub fn overlay_scene_flags(
    scene: Option<&str>,
    has_arena_choices: bool,
    draft_mode: Option<&str>,
) -> (bool, bool) {
    let gameplay = scene == Some("GAMEPLAY");
    if !hm_core::log::arena::arena_offer_ui_drafting(draft_mode) {
        return (gameplay, false);
    }
    (gameplay, scene == Some("DRAFT") || has_arena_choices)
}

/// 运行平台（AR-07）。
///
/// 取代与 `std::env::consts::OS` 的字符串比较：那张表是 Node 的 `process.platform`
/// 口径（`"win32"`），Rust 的是 `"windows"`——照抄过来的 `== "win32"` 在 Windows 上恒假，
/// `hideWhenHsExited` 因此是死代码。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Other,
}

impl Platform {
    /// 编译目标平台。
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Other
        }
    }

    /// 由 `std::env::consts::OS` 的取值得出（只认 Rust 的 `"windows"`）。
    #[must_use]
    pub fn from_os(os: &str) -> Self {
        if os == "windows" {
            Platform::Windows
        } else {
            Platform::Other
        }
    }

    #[must_use]
    pub const fn is_windows(self) -> bool {
        matches!(self, Platform::Windows)
    }
}

/// Windows 上炉石已退出则隐藏 overlay；其它平台不跟进程走（TS `hideOverlayWhenHsExited`）。
#[must_use]
pub fn hide_overlay_when_hs_exited(platform: Platform, hs_process_running: bool) -> bool {
    platform.is_windows() && !hs_process_running
}

/// TS `fullscreenOverlayShouldShow`：独立面板与全屏层**可并存**，全屏层只按 `overlayShouldShow` 走。
#[must_use]
pub fn fullscreen_overlay_should_show(
    _extra_windows: bool,
    _streamer_mode: bool,
    overlay_should_show: bool,
) -> bool {
    overlay_should_show
}

/// 窗口显隐动作（TS `windowVisibilityAction`）：避免无变化时反复调用 show/hide。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowVisibilityAction {
    Show,
    Hide,
    None,
}

#[must_use]
pub fn window_visibility_action(should_show: bool, is_visible: bool) -> WindowVisibilityAction {
    match (should_show, is_visible) {
        (true, false) => WindowVisibilityAction::Show,
        (false, true) => WindowVisibilityAction::Hide,
        _ => WindowVisibilityAction::None,
    }
}

/* ───────────────────────────── 跟窗 ───────────────────────────── */

/// 内容指纹（TS `hsWindowFingerprint`）。
///
/// 跟窗帧带自增 `ts`，直接比对对象会让 `updatedAt` 每帧变化 → `state` 指纹每帧变 → 广播风暴。
/// 只把真正影响显隐与几何的字段入纹。
#[must_use]
pub fn hs_window_fingerprint(raw: Option<&HsWindow>) -> String {
    let Some(raw) = raw else { return String::new() };
    if !raw.present {
        return "absent".to_string();
    }
    let client = raw
        .client
        .map_or_else(String::new, |c| format!("{},{},{},{}", c.x, c.y, c.w, c.h));
    let monitor = raw.monitor.map_or_else(String::new, |m| {
        format!("{},{},{},{}", m.work_x, m.work_y, m.work_w, m.work_h)
    });
    let fg = match raw.foreground {
        None => "?",
        Some(true) => "fg",
        Some(false) => "bg",
    };
    let min = match raw.minimized {
        None => "?",
        Some(true) => "min",
        Some(false) => "norm",
    };
    let mode = raw.mode.map_or("?", window_mode_str);
    let dpi = raw.dpi.map_or_else(|| "?".to_string(), |d| d.to_string());
    format!("{client}|{monitor}|{fg}|{min}|{mode}|{dpi}")
}

fn window_mode_str(m: WindowMode) -> &'static str {
    match m {
        WindowMode::Windowed => "windowed",
        WindowMode::Borderless => "borderless",
        WindowMode::Fullscreen => "fullscreen",
        WindowMode::Unknown => "unknown",
    }
}

fn window_mode_vm(m: WindowMode) -> HsWindowMode {
    match m {
        WindowMode::Windowed => HsWindowMode::Windowed,
        WindowMode::Borderless => HsWindowMode::Borderless,
        WindowMode::Fullscreen => HsWindowMode::Fullscreen,
        WindowMode::Unknown => HsWindowMode::Unknown,
    }
}

/// 跟窗快照（物理像素）→ `AppState.hs.hsWindow`（DIP）（TS `hsWindowToVM`）。
///
/// `to_dip` 由调用方注入（Windows 上是 `scale_factor` 换算，非 Windows 与测试用恒等），
/// 本函数因此不依赖窗口系统，可直接单测。
#[must_use]
pub fn hs_window_to_vm(
    raw: Option<&HsWindow>,
    to_dip: impl Fn(DipRect) -> DipRect,
    now: i64,
) -> Option<HsWindowVM> {
    let raw = raw?;
    if !raw.present {
        return None;
    }
    let c = raw.client?;
    if c.w <= 0 || c.h <= 0 {
        return None;
    }
    let mut vm = HsWindowVM {
        client: to_dip(DipRect {
            x: f64::from(c.x),
            y: f64::from(c.y),
            width: f64::from(c.w),
            height: f64::from(c.h),
        }),
        updated_at: now,
        ..HsWindowVM::default()
    };
    if let Some(m) = raw.monitor {
        vm.monitor_work = Some(to_dip(DipRect {
            x: f64::from(m.work_x),
            y: f64::from(m.work_y),
            width: f64::from(m.work_w),
            height: f64::from(m.work_h),
        }));
    }
    vm.foreground = raw.foreground;
    vm.minimized = raw.minimized;
    vm.mode = raw.mode.map(window_mode_vm);
    vm.dpi = raw.dpi.map(i64::from);
    Some(vm)
}

/// 跟窗快照是否还新鲜（TS `hsWindowFresh`）。
#[must_use]
pub fn hs_window_fresh(vm: Option<&HsWindowVM>, now: i64, ttl_ms: i64) -> bool {
    vm.is_some_and(|v| now - v.updated_at < ttl_ms)
}

/// 全屏透明窗的目标矩形（TS `overlayTargetBounds`）。
///
/// 能跟窗就贴炉石**客户区**（O2/O3——舞台按客户区算，任务栏不再啃掉 40px），
/// 否则回落到显示器工作区（跟窗关闭 / `present=false` / 快照过期 / 客户区过小）。
#[must_use]
pub fn overlay_target_bounds(
    hs_window: Option<&HsWindowVM>,
    fallback_work_area: &DipRect,
    now: i64,
) -> DipRect {
    followable_hs_window(hs_window, now)
        .map_or_else(|| fallback_work_area.clone(), |vm| vm.client.clone())
}

/// 能跟的炉石窗口快照：新鲜（[`HS_WINDOW_STALE_MS`]）且客户区两边都不小于
/// [`HS_WINDOW_MIN_FOLLOW_SIDE`]；否则 `None`（回落工作区）。
fn followable_hs_window(hs_window: Option<&HsWindowVM>, now: i64) -> Option<&HsWindowVM> {
    hs_window.filter(|vm| {
        hs_window_fresh(Some(*vm), now, HS_WINDOW_STALE_MS)
            && vm.client.width >= HS_WINDOW_MIN_FOLLOW_SIDE
            && vm.client.height >= HS_WINDOW_MIN_FOLLOW_SIDE
    })
}

/// 跟窗目标怎么下发给悬浮层（IR-D-23）。
#[derive(Debug, Clone, PartialEq)]
pub enum OverlayPlacement {
    /// 贴炉石客户区：直接下发**物理**像素（炉石的客户区本来就是物理像素，不绕逻辑坐标）。
    /// `scale` 是炉石窗口所在屏的缩放（客户区物理宽 / DIP 宽），几何缓存还没有更准的值时用它。
    Physical {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        scale: f64,
    },
    /// 回落主显示器工作区：逻辑像素（按悬浮层当前所在屏换算，与改造前相同）。
    Logical(DipRect),
}

impl OverlayPlacement {
    /// 下发之后窗口的物理外框 `(x, y, w, h)`。物理目标原样；逻辑目标按 `overlay_scale`
    /// （悬浮层**当前所在屏**的缩放）换算——tao 的 `set_position(LogicalPosition)` 正是这么换回物理的，
    /// 与炉石窗口在哪块屏无关。
    #[must_use]
    pub fn physical_bounds(&self, overlay_scale: f64) -> (i32, i32, u32, u32) {
        match self {
            OverlayPlacement::Physical {
                x,
                y,
                width,
                height,
                ..
            } => (*x, *y, *width, *height),
            OverlayPlacement::Logical(r) => {
                let g = OverlayGeom::from_logical(r, overlay_scale, false);
                (g.x, g.y, g.width, g.height)
            }
        }
    }
}

/// 跟窗目标（IR-D-23）：能跟窗（同 [`overlay_target_bounds`] 的新鲜度与尺寸门槛）时直接给炉石
/// 客户区的**物理**像素（`hs_raw` 是同一帧的原始快照），否则回落工作区（逻辑像素）。
///
/// 旧口径把炉石 DPI 换算出的 DIP 交给 tao 的 `set_position(LogicalPosition)`，tao 再按悬浮层
/// **当前所在屏**的缩放换回物理：两块屏缩放不同时首次贴窗落错位置与尺寸，且几何缓存按同一换算判
/// 「已相等」，要等 ScaleFactorChanged 之类的事件才纠正。
#[must_use]
pub fn overlay_placement(
    hs_window: Option<&HsWindowVM>,
    hs_raw: Option<&HsWindow>,
    fallback_work_area: &DipRect,
    now: i64,
) -> OverlayPlacement {
    let client = hs_raw.filter(|r| r.present).and_then(|r| r.client);
    let physical = followable_hs_window(hs_window, now)
        .zip(client)
        .and_then(|(vm, c)| {
            let width = u32::try_from(c.w).ok().filter(|w| *w > 0)?;
            let height = u32::try_from(c.h).ok().filter(|h| *h > 0)?;
            let scale = if vm.client.width > 0.0 {
                f64::from(c.w) / vm.client.width
            } else {
                1.0
            };
            Some(OverlayPlacement::Physical {
                x: c.x,
                y: c.y,
                width,
                height,
                scale,
            })
        });
    physical.unwrap_or_else(|| {
        OverlayPlacement::Logical(overlay_target_bounds(hs_window, fallback_work_area, now))
    })
}

/// 几何缓存是否已与跟窗目标一致（一致就别再下发）。
///
/// 按**物理**外框比（IR-D-23）：缓存的几何来自窗口事件（物理像素）与设几何后的回写；逻辑比对在
/// 混合 DPI 下会把「落在错误位置」判成「已相等」。逻辑目标按缓存里的缩放换算（同 tao）。
#[must_use]
pub fn overlay_placement_matches(geom: &OverlayGeom, placement: &OverlayPlacement) -> bool {
    (geom.x, geom.y, geom.width, geom.height) == placement.physical_bounds(geom.scale)
}

/// 两个矩形是否已经相等（TS `overlayBoundsMatchWorkArea`）：相等就别再 `set_bounds`。
#[must_use]
pub fn overlay_bounds_match(current: &DipRect, target: &DipRect) -> bool {
    // 几何量是 f64，但两边都来自同一次整数换算，位相等即可
    current.x == target.x
        && current.y == target.y
        && current.width == target.width
        && current.height == target.height
}

/* ───────────────────────────── 穿透 ───────────────────────────── */

/// 锁定穿透时永远忽略鼠标；否则跟 hover 请求走（TS `overlayClickThroughIgnore`）。
#[must_use]
pub fn overlay_click_through_ignore(locked: bool, ignore: bool) -> bool {
    locked || ignore
}

/// 强制刷新穿透：先写成与锁定态相反，后续 `apply` 才会真正下发（TS `overlayIgnoringForceRefreshSeed`）。
#[must_use]
pub fn overlay_ignoring_force_refresh_seed(locked: bool) -> bool {
    !locked
}

/// 前端上报的可交互矩形（`overlay-set-ignore` 的新入参，见 [`crate::ipc`] 头注释）。
///
/// 逻辑像素、相对悬浮层左上角。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InteractiveRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl InteractiveRect {
    /// 点是否落在矩形内（左闭右开，与 CSS 命中一致）。
    #[must_use]
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// 60 fps 命中测试的结论：光标落在任一可交互矩形里就**不**忽略鼠标。
///
/// `rects` 为空（前端还没上报 / 面板全收起）时一律忽略——这正是「透明层不该吃掉点击」的缺省。
///
/// 锁定态（D-12，WP-3A）：平时恒穿透、连命中测试都不做；**按住 Alt** 时照未锁定一样按矩形
/// 命中测试——光标压在面板上即临时取消穿透（看说明 / 滚动奥秘候选 / 悬停调度评分块），
/// 松开 Alt 的下一拍恢复。Tauri 的 `set_ignore_cursor_events(true)` 没有 Electron
/// `forward:true` 那样的鼠标转发，webview 在穿透态收不到任何事件，所以 Alt 只能由 Rust 侧读
/// （[`crate::overlay::alt_key_down`]）。
#[must_use]
pub fn click_through_should_ignore(
    locked: bool,
    alt_down: bool,
    rects: &[InteractiveRect],
    cursor: Option<(f64, f64)>,
) -> bool {
    if locked && !alt_down {
        return true;
    }
    let Some((x, y)) = cursor else {
        // 读不到光标：按「没盖住任何面板」处理，保持穿透（fail-open 到游戏可操作）
        return true;
    };
    !rects.iter().any(|r| r.contains(x, y))
}

/// 悬浮层窗口几何的缓存（AR-09）：**物理像素**的外框左上角 + 内容区尺寸、缩放、可见性。
///
/// 穿透轮询 60 fps，旧实现每拍 4 次跨线程往返主线程（`is_visible` / `scale_factor` /
/// `outer_position` / `inner_size`），主线程一卡穿透就跟着停。现在只在建窗 / 设几何 /
/// 显隐时，以及窗口事件（Moved / Resized / ScaleFactorChanged）里写缓存，轮询只读缓存。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct OverlayGeom {
    pub visible: bool,
    pub scale: f64,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl OverlayGeom {
    /// 由逻辑像素矩形 + 缩放得出（建窗 / 设几何之后立即写缓存用）。
    #[must_use]
    pub fn from_logical(rect: &DipRect, scale: f64, visible: bool) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let px = |v: f64| (v * scale).round();
        OverlayGeom {
            visible,
            scale,
            x: px(rect.x) as i32,
            y: px(rect.y) as i32,
            width: px(rect.width).max(0.0) as u32,
            height: px(rect.height).max(0.0) as u32,
        }
    }

    /// 逻辑像素外框（跟窗比对用）。缩放非法时 `None`。
    #[must_use]
    pub fn logical_bounds(&self) -> Option<DipRect> {
        (self.scale.is_finite() && self.scale > 0.0).then(|| DipRect {
            x: f64::from(self.x) / self.scale,
            y: f64::from(self.y) / self.scale,
            width: f64::from(self.width) / self.scale,
            height: f64::from(self.height) / self.scale,
        })
    }
}

/// 穿透轮询一拍的结论（AR-09：只吃缓存的几何）。
///
/// `None` = 这一拍什么都不做（没有悬浮层 / 未显示 / 缩放非法）；否则 `Some(ignore)`。
/// 光标是屏幕物理像素，矩形是相对窗口左上角的逻辑像素。`alt_down` 只在锁定态有意义（D-12）。
#[must_use]
pub fn click_through_decision(
    geom: Option<&OverlayGeom>,
    locked: bool,
    alt_down: bool,
    rects: &[InteractiveRect],
    cursor_physical: Option<(f64, f64)>,
) -> Option<bool> {
    let geom = geom.filter(|g| g.visible)?;
    let origin = geom.logical_bounds()?;
    let cursor =
        cursor_physical.map(|(px, py)| (px / geom.scale - origin.x, py / geom.scale - origin.y));
    Some(click_through_should_ignore(locked, alt_down, rects, cursor))
}

/// 主进程 → 悬浮层的「Alt 临时交互」通道（D-12）：载荷是 `bool`（进入 / 退出）。
///
/// 退出时 webview 已经又被设成穿透、收不到任何鼠标事件——Alt 唤出的说明 / 卡牌大图没有
/// `mouseout` 可以收起，只能由宿主推一条事件告诉它。
pub const OVERLAY_PEEK_CHANNEL: &str = "overlay-peek";

/// 这一拍是否处于「锁定 + 按住 Alt + 光标压在面板上」的临时交互态（D-12）。
///
/// `ignore` 是同一拍 [`click_through_decision`] 的结论：只有锁定态下被 Alt 解除的那一种才算。
#[must_use]
pub fn alt_peek_active(locked: bool, alt_down: bool, ignore: bool) -> bool {
    locked && alt_down && !ignore
}

/// 前端上报（`overlay-set-ignore`）的穿透请求落到期望值上（D-12）。
///
/// - 未锁定：照前端请求（与 TS `overlayClickThroughIgnore(false, x)` 同）；
/// - 锁定且不在 Alt 临时交互态：恒穿透（同 TS）；
/// - 锁定且正处于 Alt 临时交互态：**不理会**前端请求、保持当前值——锁定时前端按旧语义永远报
///   `ignore = true`（`nextIgnoreSend`），照单全收会在轮询解除穿透后的下一条上报里又把它盖回去，
///   面板在 Alt 期间一闪一闪。临时交互态由 60 fps 轮询独占。
#[must_use]
pub fn overlay_ignore_from_request(locked: bool, peek: bool, request: bool, current: bool) -> bool {
    match (locked, peek) {
        (false, _) => request,
        (true, false) => true,
        (true, true) => current,
    }
}

/* ───────────────────────── 主窗 / 托盘 / 剪贴板 ───────────────────────── */

/// 托盘模式：非退出关闭改隐藏（TS `mainWindowCloseShouldHide`）。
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

/// 托盘驻留：有托盘且非退出时，窗口全关也不退出（TS `shouldStayAliveForTray`）。
#[must_use]
pub fn should_stay_alive_for_tray(has_tray: bool, is_quitting: bool) -> bool {
    has_tray && !is_quitting
}

/* ───────────────────────── 显示器增删 / 缩放（CR-54） ───────────────────────── */

/// 一台显示器的几何指纹：物理位置 / 尺寸、工作区、缩放（缩放按位存，便于 `Eq`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DisplaySig {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub work_x: i32,
    pub work_y: i32,
    pub work_width: u32,
    pub work_height: u32,
    pub scale_bits: u64,
}

impl DisplaySig {
    /// 这块屏的缩放（读不懂 / 非正数按 1.0）。
    #[must_use]
    pub fn scale(&self) -> f64 {
        let s = f64::from_bits(self.scale_bits);
        if s.is_finite() && s > 0.0 {
            s
        } else {
            1.0
        }
    }

    /// 物理外框（`DipRect` 只当 f64 矩形用，单位是物理像素）。
    #[must_use]
    pub fn physical_bounds(&self) -> DipRect {
        DipRect {
            x: f64::from(self.x),
            y: f64::from(self.y),
            width: f64::from(self.width),
            height: f64::from(self.height),
        }
    }

    /// 按这块屏自己的缩放换成逻辑几何（与 [`MonitorArea`] 同口径：物理 / scale）。
    #[must_use]
    pub fn monitor_area(&self) -> MonitorArea {
        let s = self.scale();
        let dip = |x: i32, y: i32, w: u32, h: u32| DipRect {
            x: f64::from(x) / s,
            y: f64::from(y) / s,
            width: f64::from(w) / s,
            height: f64::from(h) / s,
        };
        MonitorArea {
            bounds: dip(self.x, self.y, self.width, self.height),
            work: dip(self.work_x, self.work_y, self.work_width, self.work_height),
        }
    }
}

/// 显示器布局变化探测（Electron `screen` 的 `display-added` / `display-removed` /
/// `display-metrics-changed` 三个事件；Tauri 没有对应事件，由进程探测那一拍轮询）。
#[derive(Debug, Default)]
pub struct DisplayWatch {
    last: Option<Vec<DisplaySig>>,
}

impl DisplayWatch {
    /// 记一次采样；与上一次不同（且不是第一次）返回 `true` = 该重排窗口。
    /// 顺序无关（枚举顺序可能随驱动变）；空采样（读不到显示器）不算变化、也不覆盖上一次。
    pub fn observe(&mut self, mut next: Vec<DisplaySig>) -> bool {
        if next.is_empty() {
            return false;
        }
        next.sort_unstable();
        match self.last.replace(next) {
            Some(prev) => self.last.as_ref() != Some(&prev),
            None => false,
        }
    }
}

/// 一台显示器的逻辑几何（A2-03）：整屏与工作区，都按**该屏自己的**缩放换算（物理 / scale）。
///
/// 与面板几何的换算口径一致：[`crate::windows`] 存面板位置时用的是窗口所在屏的缩放，
/// tao 建窗时也按「逻辑坐标 × 某屏缩放落在该屏内」挑**枚举顺序第一块**屏。混合 DPI 下不同屏的
/// 逻辑矩形会互相重叠（低 DPI 主屏 + 高 DPI 副屏时，副屏左段的逻辑坐标同时落在主屏里），光凭逻辑
/// 坐标分不清是哪块屏、重叠相等时两边都取靠前的主屏（IR2-J-05）。所以面板另存物理左上角并按物理
/// 像素复位（`windows::resolve_extra_panel_placement`），按逻辑矩形匹配只是没有物理坐标的旧数据的回落。
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorArea {
    pub bounds: DipRect,
    pub work: DipRect,
}

/// 两个矩形的重叠面积（不重叠为 0）。
pub(crate) fn overlap_area(a: &DipRect, b: &DipRect) -> f64 {
    let w = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let h = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    if w > 0.0 && h > 0.0 {
        w * h
    } else {
        0.0
    }
}

/// 两个矩形之间空隙的平方距离（相交 / 相接为 0）。
pub(crate) fn gap_distance_sq(a: &DipRect, b: &DipRect) -> f64 {
    let dx = (b.x - (a.x + a.width)).max(a.x - (b.x + b.width)).max(0.0);
    let dy = (b.y - (a.y + a.height))
        .max(a.y - (b.y + b.height))
        .max(0.0);
    dx * dx + dy * dy
}

/// 矩形落在哪块显示器上（A2-03，Electron `screen.getDisplayMatching` 的对位；Windows 上
/// Chromium 走 `MonitorFromRect(MONITOR_DEFAULTTONEAREST)`）：
/// 重叠面积最大者；与任何屏都不重叠（副屏拔掉、坐标漂出去）取空隙最近者；
/// 同分取枚举顺序靠前的。没有显示器返回 `None`（调用方回落主屏）。
#[must_use]
pub fn display_matching(rect: &DipRect, monitors: &[MonitorArea]) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (i, m) in monitors.iter().enumerate() {
        let area = overlap_area(rect, &m.bounds);
        if area > 0.0 && best.is_none_or(|(_, a)| area > a) {
            best = Some((i, area));
        }
    }
    if let Some((i, _)) = best {
        return Some(i);
    }
    let mut nearest: Option<(usize, f64)> = None;
    for (i, m) in monitors.iter().enumerate() {
        let d = gap_distance_sq(rect, &m.bounds);
        if nearest.is_none_or(|(_, n)| d < n) {
            nearest = Some((i, d));
        }
    }
    nearest.map(|(i, _)| i)
}

/// `RunEvent::ExitRequested` 怎么处理（TS `before-quit` + `window-all-closed` 两段合一，CR-52 / CR-53）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitRequestPlan {
    /// 窗口全关但托盘还在：拦下退出，进程驻留托盘（TS `window-all-closed` 里 `return`）。
    StayAliveForTray,
    /// 拦下退出，先等 OBS 停掉本端开的录像（≤ `OBS_SETTLE_QUIT_MS`），再清理并退出。
    SettleObsThenExit,
    /// 直接清理退出。
    Shutdown,
}

/// 退出请求的输入。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// 六个独立的是非量，拆枚举反而难对照 TS
pub struct ExitRequestInput {
    /// 这次请求是「最后一扇窗关了」触发的（Tauri `ExitRequested { code: None }`），
    /// 而不是显式 `app.exit(code)`（托盘「退出」/ 冒烟 / 恢复备份）。
    pub all_windows_closed: bool,
    /// 托盘实例真的在（[`main_window_close_should_hide`] 的同一前提）。
    pub has_tray: bool,
    pub is_quitting: bool,
    /// OBS 集成在跑（TS `ctx.obsClient` 非空）。
    pub obs_running: bool,
    /// 已经为 OBS 拦过一次（TS `obsQuitSettled`）。
    pub obs_settled: bool,
    /// 这次退出拦得住（Tauri 的 `restart()` 拦不住）。
    pub can_prevent: bool,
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
    if crate::integrations::obs::obs_should_hold_quit(input.obs_settled, input.obs_running) {
        return ExitRequestPlan::SettleObsThenExit;
    }
    ExitRequestPlan::Shutdown
}

/// 第二个实例启动时本进程怎么办（单实例插件的回调，IR2-J-13）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecondInstancePlan {
    /// 常态：把主窗拉到前台（Electron 版 `second-instance` 同语义）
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

/// 关掉「常驻托盘图标」（托盘被拆）时要不要把主窗拉回来（TS `trayDisabledShouldRevealMain`；r15 U3 前挂在「最小化到托盘」上）。
#[must_use]
pub fn tray_disabled_should_reveal_main(window_open: bool, visible: bool, smoke: bool) -> bool {
    window_open && !visible && !smoke
}

/// 「我方回合」提醒闪哪扇窗的任务栏按钮（IR2-D-03）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnFlashTarget {
    /// 主窗在任务栏上（可见，含最小化）：闪主窗（TS `mainWin.flashFrame(true)` 同口径）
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

/// 跟窗帧里的窗口句柄串（`hm_memory` 写成 `0x000A0B2C`）→ 整数值；空句柄 / 读不懂返回 `None`。
#[must_use]
pub fn parse_hwnd(raw: &str) -> Option<isize> {
    let raw = raw.trim();
    let hex = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X"))?;
    match u64::from_str_radix(hex, 16) {
        Ok(0) | Err(_) => None,
        Ok(v) => isize::try_from(v).ok(),
    }
}

/// `inGame` 且 `myTurn` 从 false→true 时任务栏闪烁（TS `shouldFlashTurn`）。
#[must_use]
pub fn should_flash_turn(notify_enabled: bool, my_turn: bool, last_my_turn: bool) -> bool {
    notify_enabled && my_turn && !last_my_turn
}

/// 剪贴板轮询节拍（TS `clipboardPollIntervalMs`）：托盘隐藏且炉石未运行时降频。
#[must_use]
pub fn clipboard_poll_interval_ms(hidden_to_tray: bool, hs_running: bool) -> u64 {
    if hidden_to_tray && !hs_running {
        8000
    } else {
        2000
    }
}

/// TS `clipboardHiddenToTray`。首参是「托盘此刻在」（r15 U3：托盘建拆改看 `trayResident`，
/// 主窗藏着且托盘在才算藏进托盘）。
#[must_use]
pub fn clipboard_hidden_to_tray(tray_present: bool, window_open: bool, visible: bool) -> bool {
    tray_present && window_open && !visible
}

/// C8：「刚才那局战绩没能保存」系统通知的节流窗：同一次运行里 10 分钟最多一条。
pub const LOST_MATCH_NOTICE_THROTTLE_MS: i64 = 10 * 60 * 1000;

/// C8：本次运行又有对局没存上之后，该不该发系统通知。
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

/// TS `updateCheckShouldSchedule`。
#[must_use]
pub fn update_check_should_schedule(check_updates: bool, already_scheduled: bool) -> bool {
    check_updates && !already_scheduled
}

/// 卡组库里的下一套（「下一套卡组」的**唯一**实现：热键与悬浮层工具条都经宿主走到这里，IR2-C-06）。
///
/// - 库为空 → `None`；当前卡组不在库里（手动粘贴的临时牌表、竞技场套牌）→ 库里第一套。
/// - 当前卡组先按码文本、认不出再按**牌表指纹**在库里定位（IR-G-04：同一副牌的另一种写法——游戏收藏
///   复制的官方码、旧码缺尾 0x00、多 owner 备牌排序——文本不同，按文本比较会认不出、回到第一套）。
/// - 从当前位置往后（到底回绕）找第一套**牌表与当前不同**的：库里同一牌表存了多份（连点两次「保存
///   当前卡组」即得同码两份；游戏码与组卡器码各存一份即同牌表两份）时，旧实现「下一套」恰好是另一份
///   同牌表、导入后什么都没变，原地打转、永远到不了真正的下一套（IR2-C-06）。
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

/* ───────────────────────────── 独立面板 ───────────────────────────── */

/// 四个独立面板（TS `EXTRA_PANELS`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExtraPanel {
    Deck,
    Opp,
    Bg,
    Arena,
}

/// 顺序即 TS `EXTRA_PANELS` 的顺序（destroyExtraWindows 的落盘顺序依赖它）。
pub const EXTRA_PANELS: [ExtraPanel; 4] = [
    ExtraPanel::Deck,
    ExtraPanel::Opp,
    ExtraPanel::Bg,
    ExtraPanel::Arena,
];

impl ExtraPanel {
    /// 窗口 label：`panel-<name>`（capabilities 的 `panel-*` 与 `ipc::role_of` 都按它走）。
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "panel-deck",
            ExtraPanel::Opp => "panel-opp",
            ExtraPanel::Bg => "panel-bg",
            ExtraPanel::Arena => "panel-arena",
        }
    }

    /// TS `extraPanelSearch`：URL query，只放行登记过的面板名。
    #[must_use]
    pub fn search(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "panel=deck",
            ExtraPanel::Opp => "panel=opp",
            ExtraPanel::Bg => "panel=bg",
            ExtraPanel::Arena => "panel=arena",
        }
    }

    /// TS `extraPanelTitleKey`。
    #[must_use]
    pub fn title_key(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "win.extraDeckTitle",
            ExtraPanel::Opp => "win.extraOppTitle",
            ExtraPanel::Bg => "win.extraBgTitle",
            ExtraPanel::Arena => "win.extraArenaTitle",
        }
    }

    /// TS `extraPanelTitleFallback`。
    #[must_use]
    pub fn title_fallback(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "HearthMate — Deck",
            ExtraPanel::Opp => "HearthMate — Opponent",
            ExtraPanel::Bg => "HearthMate — Battlegrounds",
            ExtraPanel::Arena => "HearthMate — Arena",
        }
    }

    /// TS `extraPanelBoundsSettingKey`（settings.json 里的键名，camelCase）。
    #[must_use]
    pub fn bounds_setting_key(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "extraWinDeckBounds",
            ExtraPanel::Opp => "extraWinOppBounds",
            ExtraPanel::Bg => "extraWinBgBounds",
            ExtraPanel::Arena => "extraWinArenaBounds",
        }
    }

    /// TS `extraPanelOffsetX`：双屏独立面板相对主屏中心的横向偏移。
    #[must_use]
    pub fn offset_x(self) -> f64 {
        match self {
            ExtraPanel::Deck => -170.0,
            ExtraPanel::Opp => 170.0,
            ExtraPanel::Bg => -340.0,
            ExtraPanel::Arena => 340.0,
        }
    }
}

/// 独立面板窗显隐的输入（IR-F-02）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExtraPanelShowInput {
    /// 全屏层该不该显示（[`overlay_should_show`] 的结论）
    pub overlay_show: bool,
    /// 本局（或刚结束的那局）是战棋
    pub battlegrounds: bool,
    /// 竞技场选秀进行中（[`overlay_scene_flags`] 的第二项）
    pub arena_drafting: bool,
}

/// 某一扇独立面板窗该不该显示（IR-F-02）。
///
/// 全屏层该显示是前提；再按面板所属模式分：选秀期只出竞技场窗，战棋局只出战棋窗，其余
/// （构筑 / 竞技场对局、预览）只出卡组与对手两扇。旧口径四扇窗同一个结论：构筑局里战棋 /
/// 竞技场两扇只剩实心底色、无边框无拖动区，叠在主屏中央拖不走也关不掉（关掉走丢窗补建）。
#[must_use]
pub fn extra_panel_should_show(panel: ExtraPanel, i: &ExtraPanelShowInput) -> bool {
    if !i.overlay_show {
        return false;
    }
    match panel {
        ExtraPanel::Arena => i.arena_drafting,
        _ if i.arena_drafting => false,
        ExtraPanel::Bg => i.battlegrounds,
        ExtraPanel::Deck | ExtraPanel::Opp => !i.battlegrounds,
    }
}

/* ───────────────────────────── 热键组（O5） ───────────────────────────── */

/// 主进程 → 悬浮层的热键事件通道。
pub const OVERLAY_HOTKEY_CHANNEL: &str = "overlay-hotkey";

/// TS `OverlayHotkeyAction`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OverlayHotkeyAction {
    ToggleLock,
    TogglePanel,
    NextDeck,
}

/// TS `OverlayHotkeyPayload`。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OverlayHotkeyPayload {
    pub action: OverlayHotkeyAction,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel: Option<ExtraPanel>,
}

/// 热键设置键 → 动作（TS `OVERLAY_HOTKEY_BINDINGS`）。
///
/// `toggle-lock` 与 `next-deck` 的**权威动作在主进程**（改设置 / 换卡组），
/// 推送只是让悬浮层能就地给一句反馈；`toggle-panel` 纯粹是渲染层的显隐，主进程只转发。
pub const OVERLAY_HOTKEY_BINDINGS: [(&str, OverlayHotkeyPayload); 6] = [
    (
        "hotkeyToggleLock",
        OverlayHotkeyPayload {
            action: OverlayHotkeyAction::ToggleLock,
            panel: None,
        },
    ),
    (
        "hotkeyPanelDeck",
        OverlayHotkeyPayload {
            action: OverlayHotkeyAction::TogglePanel,
            panel: Some(ExtraPanel::Deck),
        },
    ),
    (
        "hotkeyPanelOpp",
        OverlayHotkeyPayload {
            action: OverlayHotkeyAction::TogglePanel,
            panel: Some(ExtraPanel::Opp),
        },
    ),
    (
        "hotkeyPanelBg",
        OverlayHotkeyPayload {
            action: OverlayHotkeyAction::TogglePanel,
            panel: Some(ExtraPanel::Bg),
        },
    ),
    (
        "hotkeyPanelArena",
        OverlayHotkeyPayload {
            action: OverlayHotkeyAction::TogglePanel,
            panel: Some(ExtraPanel::Arena),
        },
    ),
    (
        "hotkeyNextDeck",
        OverlayHotkeyPayload {
            action: OverlayHotkeyAction::NextDeck,
            panel: None,
        },
    ),
];

/// 热键加速键：空白视为未配置（TS `overlayHotkeyAccel`）。
#[must_use]
pub fn overlay_hotkey_accel(raw: Option<&str>) -> &str {
    raw.unwrap_or("").trim()
}

/// 加速键归一（IR2-C-02：Electron 的 `Return` → `global-hotkey 0.8` 认的 `Enter`；去首尾空白，空白串 = 未配置）。
///
/// 口径单源在 [`hm_core::hotkey::normalize_accel`]（M-08 ②，WASM 批 3 下沉到 `hm-contract`）：设置页捕获器
/// （`hm-ui`）、设置净化（落盘值迁移）与注册前（`hotkeys::parse_accelerator`）共用这一份。
#[must_use]
pub fn normalize_hotkey_accel(raw: &str) -> String {
    hm_core::hotkey::normalize_accel(raw)
}

/* ─────────────────────── 窗口丢失后的再建闸门 ─────────────────────── */

/// 异常丢失后防抖再建，避免崩溃风暴连打窗口创建。
pub const LOST_WINDOW_REBUILD_DEBOUNCE_MS: u64 = 400;
/// 同一时间窗内最多再建次数。
pub const LOST_WINDOW_REBUILD_MAX: u32 = 5;
/// 再建次数统计窗口。
pub const LOST_WINDOW_REBUILD_WINDOW_MS: i64 = 60_000;

/// 窗口丢失后是否允许再建（TS `lostWindowRebuildAllowed`）。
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

/// 时间窗耗尽则重置计数；窗内超过上限则拒绝（TS `lostWindowRebuildBudgetOk`）。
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

/// 防抖 + 次数上限的再建闸门（TS `LostWindowRebuildGate`）。
///
/// Rust 侧把「调度」交还给调用方：`request` 只回答「现在准不准再建、要不要等防抖」，
/// 真正的定时器在 [`crate::windows`] 里用 `tauri::async_runtime` 起——
/// 这样闸门本身仍是可单测的纯状态机。
#[derive(Debug)]
pub struct LostWindowRebuildGate {
    attempts: u32,
    window_start: i64,
    pending: bool,
    debounce_ms: u64,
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

/// 窗口丢失后的补建编排（AR-10）：[`LostWindowRebuildGate`] 真正接进来的那一层。
///
/// 口径与 TS `mainWindows.ts` 一致：悬浮层一道闸门，四个独立面板**共用**一道闸门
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
    /// 主窗渲染进程失败后的 reload 闸门（IR2-D-01：与补建同一套防抖 / 60 s 至多 5 次）
    main_reload_gate: LostWindowRebuildGate,
    /// 主窗崩溃风暴只告警一次（弹框 + error 日志）
    main_storm_announced: bool,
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

    /// 主窗渲染进程失败（IR2-D-01）：要不要 reload、多久之后。风暴（60 s 内已 reload 5 次）时停手，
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
}

/* ─────────────────────── WebView2 渲染进程失败（IR2-D-01） ─────────────────────── */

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
    /// 日志里的种类名（与 Electron `render-process-gone` / `child-process-gone` 的取证口径对齐）。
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

/// 渲染进程失败之后怎么办（IR2-D-01）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderFailurePlan {
    /// 主窗：`ms` 后 reload（防抖 + 60 s 内至多 5 次）
    ReloadMain(u64),
    /// 悬浮层 / 独立面板：销毁这扇窗（不记「我方销毁」），随后的 `Destroyed` 走 AR-10 补建闸门，
    /// 同样防抖、限流
    Rebuild(LostWindow),
    /// 主窗 reload 已经排上了
    AlreadyPending,
    /// 主窗崩溃风暴：不再 reload；`announce` 为真时告警一次（error 日志 + 原生错误框）
    Storm { announce: bool },
    /// 不处理（附理由，进日志）
    Skip(&'static str),
}

/// WebView2 会自己重启的子进程（GPU / 工具 / 沙箱辅助 / 插件）：页面不受影响，只记日志。
pub const SKIP_SELF_HEALING: &str = "WebView2 会自行重启这个子进程，页面不受影响";
/// 渲染进程「未响应」：可能只是一时繁忙，先观望（Electron 版的 `render-process-gone` 同样不含未响应）。
pub const SKIP_UNRESPONSIVE: &str = "渲染进程未响应，先观望（真正退出时另有事件）";
/// 不是本应用登记的窗口。
pub const SKIP_UNKNOWN_WINDOW: &str = "不是本应用登记的窗口";

/// [`RenderFailurePlan`] 的判定（纯状态机，IR2-D-01）。
///
/// 只有「浏览器进程退出」（整个 WebView2 环境没了，每扇 webview 各报一次）与「渲染进程退出」
/// （崩溃 / 被杀 / OOM）需要恢复：主窗 reload，悬浮层 / 面板销毁后补建。退出中一律不动。
pub fn render_failure_plan(
    label: &str,
    failure: &RenderProcessFailure,
    is_quitting: bool,
    recovery: &mut WindowRecovery,
    now_ms: i64,
) -> RenderFailurePlan {
    use process_failed_kind as k;
    match failure.kind {
        k::BROWSER_PROCESS_EXITED | k::RENDER_PROCESS_EXITED => {}
        k::RENDER_PROCESS_UNRESPONSIVE => return RenderFailurePlan::Skip(SKIP_UNRESPONSIVE),
        _ => return RenderFailurePlan::Skip(SKIP_SELF_HEALING),
    }
    if is_quitting {
        return RenderFailurePlan::Skip(SKIP_QUITTING);
    }
    if label == crate::windows::MAIN_LABEL {
        return recovery.on_main_render_failed(false, now_ms);
    }
    if label == crate::windows::OVERLAY_LABEL {
        return RenderFailurePlan::Rebuild(LostWindow::Overlay);
    }
    EXTRA_PANELS
        .into_iter()
        .find(|p| p.label() == label)
        .map_or(RenderFailurePlan::Skip(SKIP_UNKNOWN_WINDOW), |p| {
            RenderFailurePlan::Rebuild(LostWindow::Panel(p))
        })
}

#[cfg(test)]
mod tests {
    use super::{
        click_through_should_ignore, clipboard_poll_interval_ms, display_matching,
        exit_request_plan, hs_window_fingerprint, hs_window_to_vm, lost_window_rebuild_allowed,
        main_window_close_should_hide, next_deck_code, overlay_click_through_ignore,
        overlay_scene_flags, overlay_should_show, overlay_target_bounds, window_visibility_action,
        DisplaySig, DisplayWatch, ExitRequestInput, ExitRequestPlan, ExtraPanel, InteractiveRect,
        LostWindowRebuildGate, OverlayHotkeyAction, OverlayHotkeyPayload, OverlayShowInput,
        RebuildDecision, WindowVisibilityAction, EXTRA_PANELS, OVERLAY_HOTKEY_BINDINGS,
    };
    use hm_core::types::{DipRect, HsWindowVM};
    use hm_memory::protocol::{HsWindow, MonitorRect, Rect, WindowMode};

    fn rect(x: f64, y: f64, width: f64, height: f64) -> DipRect {
        DipRect {
            x,
            y,
            width,
            height,
        }
    }

    fn mon(x: f64, y: f64, width: f64, height: f64) -> super::MonitorArea {
        super::MonitorArea {
            bounds: rect(x, y, width, height),
            work: rect(x, y, width, height - 40.0),
        }
    }

    /// A2-03：Electron `screen.getDisplayMatching`（Windows 上是 `MonitorFromRect(…NEAREST)`）
    /// 的对位——重叠面积最大者；都不重叠取最近；没有显示器为 `None`。
    #[test]
    fn display_matching_prefers_largest_overlap_then_nearest() {
        let ms = [
            mon(0.0, 0.0, 1920.0, 1080.0),
            mon(1920.0, 0.0, 2560.0, 1440.0),
        ];
        assert_eq!(
            display_matching(&rect(100.0, 100.0, 300.0, 600.0), &ms),
            Some(0)
        );
        assert_eq!(
            display_matching(&rect(2600.0, 100.0, 300.0, 600.0), &ms),
            Some(1)
        );
        // 跨屏：主屏 20 px、副屏 280 px → 副屏
        assert_eq!(
            display_matching(&rect(1900.0, 100.0, 300.0, 600.0), &ms),
            Some(1)
        );
        // 完全在外（副屏右侧更远处）→ 最近的是副屏
        assert_eq!(
            display_matching(&rect(9000.0, 100.0, 300.0, 600.0), &ms),
            Some(1)
        );
        // 在主屏左侧外 → 主屏
        assert_eq!(
            display_matching(&rect(-900.0, 100.0, 300.0, 600.0), &ms),
            Some(0)
        );
        // 副屏拔掉：原副屏坐标只剩主屏可选
        assert_eq!(
            display_matching(&rect(2600.0, 100.0, 300.0, 600.0), &ms[..1]),
            Some(0)
        );
        assert_eq!(display_matching(&rect(0.0, 0.0, 10.0, 10.0), &[]), None);
        // 零尺寸矩形（面板宽高缺失）按点处理：落在哪块屏里就是哪块
        assert_eq!(
            display_matching(&rect(2000.0, 10.0, 0.0, 0.0), &ms),
            Some(1)
        );
    }

    fn base() -> OverlayShowInput {
        OverlayShowInput {
            overlay_enabled: true,
            in_game: true,
            ..OverlayShowInput::default()
        }
    }

    /// AR-07 回归：Rust 的 `std::env::consts::OS` 在 Windows 上是 `"windows"` 不是 `"win32"`，
    /// 旧实现按 `"win32"` 比较 → `hideWhenHsExited` 在 Windows 上是死代码。
    #[test]
    fn hs_exited_hides_overlay_on_the_real_windows_platform() {
        use super::{hide_overlay_when_hs_exited, Platform};
        let windows_os = "windows";
        assert!(
            hide_overlay_when_hs_exited(Platform::from_os(windows_os), false),
            "Windows 上炉石退出必须隐藏悬浮层"
        );
        assert!(!hide_overlay_when_hs_exited(Platform::Windows, true));
        assert!(
            !hide_overlay_when_hs_exited(Platform::Other, false),
            "其它平台不跟进程走"
        );
        assert_eq!(Platform::from_os("linux"), Platform::Other);
        assert_eq!(
            Platform::current(),
            Platform::from_os(std::env::consts::OS),
            "cfg!(windows) 与 consts::OS 必须同口径"
        );
    }

    /// AR-09：穿透轮询只吃缓存的几何——窗口未显示 / 缓存缺失时不动作，
    /// 混合 DPI（1.5）与非零原点下命中换算正确。
    #[test]
    fn click_through_decision_uses_cached_geometry_only() {
        use super::{click_through_decision, OverlayGeom};
        let rects = [InteractiveRect {
            x: 100.0,
            y: 50.0,
            w: 200.0,
            h: 100.0,
        }];
        let geom = OverlayGeom::from_logical(
            &DipRect {
                x: 1_000.0,
                y: 200.0,
                width: 1_280.0,
                height: 720.0,
            },
            1.5,
            true,
        );
        assert_eq!(
            (geom.x, geom.y, geom.width, geom.height),
            (1_500, 300, 1_920, 1_080)
        );
        // 光标（物理）落在矩形里：逻辑 (1000+150, 200+80) → 窗内 (150, 80)
        let inside = Some((1_150.0 * 1.5, 280.0 * 1.5));
        assert_eq!(
            click_through_decision(Some(&geom), false, false, &rects, inside),
            Some(false)
        );
        let outside = Some((1_000.0 * 1.5, 200.0 * 1.5));
        assert_eq!(
            click_through_decision(Some(&geom), false, false, &rects, outside),
            Some(true)
        );
        // 锁定：不做命中测试，恒穿透
        assert_eq!(
            click_through_decision(Some(&geom), true, false, &rects, inside),
            Some(true)
        );
        // 锁定 + 按住 Alt（D-12）：照常命中测试，压在面板上即临时取消穿透
        assert_eq!(
            click_through_decision(Some(&geom), true, true, &rects, inside),
            Some(false)
        );
        assert_eq!(
            click_through_decision(Some(&geom), true, true, &rects, outside),
            Some(true)
        );
        // 未显示 / 没有缓存：这一拍什么都不做（不去问主线程）
        let hidden = OverlayGeom {
            visible: false,
            ..geom
        };
        assert_eq!(
            click_through_decision(Some(&hidden), false, false, &rects, inside),
            None
        );
        assert_eq!(
            click_through_decision(None, false, false, &rects, inside),
            None
        );
        // 逻辑外框可以从缓存还原（跟窗比对用）
        let back = geom.logical_bounds().expect("缩放合法");
        assert!((back.x - 1_000.0).abs() < 1e-9 && (back.height - 720.0).abs() < 1e-9);
    }

    /// UI-01：点了一下悬浮层 / 独立面板（前台变成本进程的这扇窗）不算失焦，不隐藏。
    #[test]
    fn clicking_our_own_overlay_does_not_count_as_unfocused() {
        let o = OverlayShowInput {
            hide_when_unfocused: true,
            hs_foreground: Some(false),
            own_overlay_foreground: true,
            ..base()
        };
        assert!(overlay_should_show(&o), "前台是自家悬浮层时按炉石在前台算");
        // 前台真是别的程序：照常失焦隐藏
        let away = OverlayShowInput {
            own_overlay_foreground: false,
            ..o
        };
        assert!(!overlay_should_show(&away));
        // 最小化与设置开关的语义不变
        let minimized = OverlayShowInput {
            hs_minimized: Some(true),
            ..o
        };
        assert!(!overlay_should_show(&minimized));

        // 前台句柄比对：只认登记过的悬浮层 / 面板句柄
        use super::foreground_is_own_overlay;
        assert!(foreground_is_own_overlay(Some(0x1234), &[0x1234, 0x5678]));
        assert!(
            !foreground_is_own_overlay(Some(0x9999), &[0x1234]),
            "主窗 / 别的程序"
        );
        assert!(
            !foreground_is_own_overlay(Some(0), &[0]),
            "0 = 没有前台窗口"
        );
        assert!(!foreground_is_own_overlay(None, &[0x1234]));
    }

    /// 与 `overlayPolicy.test.ts` 的 overlayShouldShow 用例逐条对照。
    #[test]
    fn overlay_visibility_matches_ts_cases() {
        assert!(overlay_should_show(&base()));
        // 总开关关掉：预览也救不回来
        assert!(!overlay_should_show(&OverlayShowInput {
            overlay_enabled: false,
            overlay_preview: true,
            ..base()
        }));
        // 预览压过一切（含炉石已退出）
        assert!(overlay_should_show(&OverlayShowInput {
            overlay_preview: true,
            hide_when_hs_exited: true,
            in_game: false,
            ..base()
        }));
        // 炉石退出
        assert!(!overlay_should_show(&OverlayShowInput {
            hide_when_hs_exited: true,
            ..base()
        }));
        // 既不在对局也不在 GAMEPLAY / DRAFT
        assert!(!overlay_should_show(&OverlayShowInput {
            in_game: false,
            ..base()
        }));
        assert!(overlay_should_show(&OverlayShowInput {
            in_game: false,
            scene_gameplay: true,
            ..base()
        }));
        assert!(overlay_should_show(&OverlayShowInput {
            in_game: false,
            arena_drafting: true,
            ..base()
        }));
        // 最小化一律隐藏，与 hideWhenUnfocused 无关
        assert!(!overlay_should_show(&OverlayShowInput {
            hs_minimized: Some(true),
            hide_when_unfocused: false,
            ..base()
        }));
        // 主播模式压过失焦
        assert!(overlay_should_show(&OverlayShowInput {
            streamer_mode: true,
            hide_when_unfocused: true,
            hs_foreground: Some(false),
            ..base()
        }));
        // 失焦隐藏
        assert!(!overlay_should_show(&OverlayShowInput {
            hide_when_unfocused: true,
            hs_foreground: Some(false),
            ..base()
        }));
        // O1 fail-open：前台状态未知时不隐藏
        assert!(overlay_should_show(&OverlayShowInput {
            hide_when_unfocused: true,
            hs_foreground: None,
            ..base()
        }));
    }

    #[test]
    fn scene_flags_respect_draft_mode() {
        assert_eq!(
            overlay_scene_flags(Some("GAMEPLAY"), false, None),
            (true, false)
        );
        assert_eq!(
            overlay_scene_flags(Some("DRAFT"), false, None),
            (false, true)
        );
        assert_eq!(overlay_scene_flags(Some("HUB"), true, None), (false, true));
        // Arena.log 已离开 DRAFTING：内存残留的三选一不再吊着悬浮层
        assert_eq!(
            overlay_scene_flags(Some("DRAFT"), true, Some("ACTIVE_DRAFT_DECK")),
            (false, false)
        );
        // 空串按「未读到」处理
        assert_eq!(
            overlay_scene_flags(Some("DRAFT"), false, Some("")),
            (false, true)
        );
        assert_eq!(
            overlay_scene_flags(Some("GAMEPLAY"), true, Some("DRAFTING")),
            (true, true)
        );
        // B3-12：地下竞技场输后重抽（REDRAFTING）也是选秀态，悬浮层照常进竞技场态
        assert_eq!(
            overlay_scene_flags(Some("DRAFT"), true, Some("REDRAFTING")),
            (false, true)
        );
    }

    fn sample_window() -> HsWindow {
        HsWindow {
            present: true,
            client: Some(Rect {
                x: 10,
                y: 20,
                w: 1600,
                h: 900,
            }),
            monitor: Some(MonitorRect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080,
                work_x: 0,
                work_y: 0,
                work_w: 1920,
                work_h: 1040,
            }),
            foreground: Some(true),
            minimized: Some(false),
            mode: Some(WindowMode::Borderless),
            dpi: Some(96),
            ts: 1,
            ..HsWindow::default()
        }
    }

    #[test]
    fn fingerprint_ignores_ts_but_tracks_geometry() {
        let mut a = sample_window();
        let fp = hs_window_fingerprint(Some(&a));
        a.ts = 999;
        assert_eq!(hs_window_fingerprint(Some(&a)), fp, "ts 不入纹");
        a.client = Some(Rect {
            x: 11,
            y: 20,
            w: 1600,
            h: 900,
        });
        assert_ne!(hs_window_fingerprint(Some(&a)), fp, "客户区入纹");
        assert_eq!(hs_window_fingerprint(None), "");
        assert_eq!(hs_window_fingerprint(Some(&HsWindow::absent(3))), "absent");
        // 未知字段是 `?`，不是 false
        let unknown = HsWindow {
            present: true,
            client: Some(Rect {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            }),
            ts: 1,
            ..HsWindow::default()
        };
        assert!(hs_window_fingerprint(Some(&unknown)).contains("|?|?|?|?"));
    }

    #[test]
    fn to_vm_converts_and_drops_invalid() {
        let vm = hs_window_to_vm(Some(&sample_window()), |r| r, 7).expect("有快照");
        assert_eq!(vm.client.width, 1600.0);
        assert_eq!(vm.monitor_work.expect("工作区").height, 1040.0);
        assert_eq!(vm.updated_at, 7);
        assert_eq!(vm.dpi, Some(96));
        // present=false / 客户区为零都拿不到 VM
        assert!(hs_window_to_vm(Some(&HsWindow::absent(1)), |r| r, 7).is_none());
        let zero = HsWindow {
            present: true,
            client: Some(Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            }),
            ts: 1,
            ..HsWindow::default()
        };
        assert!(hs_window_to_vm(Some(&zero), |r| r, 7).is_none());
        assert!(hs_window_to_vm(None, |r| r, 7).is_none());
        // to_dip 注入：按 scale 2 缩一半
        let scaled = hs_window_to_vm(
            Some(&sample_window()),
            |r| DipRect {
                x: r.x / 2.0,
                y: r.y / 2.0,
                width: r.width / 2.0,
                height: r.height / 2.0,
            },
            7,
        )
        .expect("有快照");
        assert_eq!(scaled.client.width, 800.0);
    }

    #[test]
    fn target_bounds_falls_back_when_stale_or_tiny() {
        let fallback = DipRect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1040.0,
        };
        let fresh = HsWindowVM {
            client: DipRect {
                x: 10.0,
                y: 20.0,
                width: 1600.0,
                height: 900.0,
            },
            updated_at: 1000,
            ..HsWindowVM::default()
        };
        assert_eq!(
            overlay_target_bounds(Some(&fresh), &fallback, 1100).width,
            1600.0
        );
        // 过期
        assert_eq!(
            overlay_target_bounds(Some(&fresh), &fallback, 1000 + 15_000).width,
            1920.0
        );
        // 太小
        let tiny = HsWindowVM {
            client: DipRect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
            updated_at: 1000,
            ..HsWindowVM::default()
        };
        assert_eq!(
            overlay_target_bounds(Some(&tiny), &fallback, 1001).width,
            1920.0
        );
        assert_eq!(overlay_target_bounds(None, &fallback, 1).height, 1040.0);
    }

    /// IR-D-23：跟窗目标按炉石窗口的 DPI 从物理换成逻辑，tao 却按悬浮层**当前所在屏**的缩放换回
    /// 物理。笔记本 150% 屏 + 外接 100% 屏、炉石开在外接屏（客户区物理 (2880,0,1920,1080)、DPI 96）、
    /// 悬浮层此刻还在 150% 屏上：旧口径首次贴窗落到 (4320,0,2880,1620)，之后几何缓存按同一换算判
    /// 「已相等」不再下发。修后直接下发炉石客户区的物理像素，与悬浮层在哪块屏无关。
    #[test]
    fn overlay_follows_the_hs_client_in_physical_pixels_across_dpi() {
        use super::{overlay_placement, OverlayPlacement};
        let raw = HsWindow {
            present: true,
            client: Some(Rect {
                x: 2880,
                y: 0,
                w: 1920,
                h: 1080,
            }),
            dpi: Some(96),
            ts: 1,
            ..HsWindow::default()
        };
        // 跟窗线程按炉石 DPI（96 → 1.0）换成 DIP
        let vm = hs_window_to_vm(Some(&raw), |r| r, 1_000).expect("VM");
        let fallback = rect(0.0, 0.0, 1280.0, 680.0);
        let placement = overlay_placement(Some(&vm), Some(&raw), &fallback, 1_100);
        let overlay_scale = 1.5; // 悬浮层此刻所在的笔记本屏
        assert_eq!(
            placement.physical_bounds(overlay_scale),
            (2880, 0, 1920, 1080),
            "悬浮层要落在炉石客户区上，不随自己所在屏的缩放偏移"
        );
        assert!(matches!(placement, OverlayPlacement::Physical { .. }));
        // 150% 的炉石屏（DPI 144）：DIP 是物理 / 1.5，下发的仍是原始物理像素
        let hidpi = HsWindow {
            dpi: Some(144),
            ..raw.clone()
        };
        let vm = hs_window_to_vm(
            Some(&hidpi),
            |r| rect(r.x / 1.5, r.y / 1.5, r.width / 1.5, r.height / 1.5),
            1_000,
        )
        .expect("VM");
        let placement = overlay_placement(Some(&vm), Some(&hidpi), &fallback, 1_100);
        assert_eq!(placement.physical_bounds(1.0), (2880, 0, 1920, 1080));
        match placement {
            OverlayPlacement::Physical { scale, .. } => assert!((scale - 1.5).abs() < 1e-9),
            OverlayPlacement::Logical(_) => panic!("跟窗时应下发物理像素"),
        }
        // 跟不上（快照过期）：回落工作区，仍按逻辑坐标（悬浮层所在屏换算）
        let stale = overlay_placement(Some(&vm), Some(&hidpi), &fallback, 1_000 + 15_000);
        assert_eq!(stale, OverlayPlacement::Logical(fallback.clone()));
        assert_eq!(stale.physical_bounds(1.5), (0, 0, 1920, 1020));
        assert_eq!(
            overlay_placement(None, None, &fallback, 1),
            OverlayPlacement::Logical(fallback)
        );
    }

    /// IR-D-23：几何缓存按物理外框与跟窗目标比对。旧口径落错的位置（按悬浮层 150% 换算出的
    /// (4320,0,2880,1620)）不得被判成「已相等」；设完物理几何后的缓存与目标相等，不再重复下发。
    #[test]
    fn overlay_geometry_cache_compares_physical_bounds() {
        use super::{overlay_placement_matches, OverlayGeom, OverlayPlacement};
        let target = OverlayPlacement::Physical {
            x: 2880,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 1.0,
        };
        let misplaced = OverlayGeom::from_logical(&rect(2880.0, 0.0, 1920.0, 1080.0), 1.5, true);
        assert!(!overlay_placement_matches(&misplaced, &target));
        let placed = OverlayGeom {
            visible: true,
            scale: 1.5,
            x: 2880,
            y: 0,
            width: 1920,
            height: 1080,
        };
        assert!(overlay_placement_matches(&placed, &target));
        // 回落工作区（逻辑）：按缓存里的缩放换算后比
        let fallback = OverlayPlacement::Logical(rect(0.0, 0.0, 1280.0, 680.0));
        let at_150 = OverlayGeom::from_logical(&rect(0.0, 0.0, 1280.0, 680.0), 1.5, true);
        assert!(overlay_placement_matches(&at_150, &fallback));
        assert!(!overlay_placement_matches(&placed, &fallback));
    }

    #[test]
    fn click_through_hit_test() {
        let rects = [
            InteractiveRect {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 50.0,
            },
            InteractiveRect {
                x: 200.0,
                y: 200.0,
                w: 10.0,
                h: 10.0,
            },
        ];
        assert!(!click_through_should_ignore(
            false,
            false,
            &rects,
            Some((5.0, 5.0))
        ));
        assert!(!click_through_should_ignore(
            false,
            false,
            &rects,
            Some((205.0, 205.0))
        ));
        assert!(click_through_should_ignore(
            false,
            false,
            &rects,
            Some((150.0, 5.0))
        ));
        // 右/下边界是开区间
        assert!(click_through_should_ignore(
            false,
            false,
            &rects,
            Some((100.0, 5.0))
        ));
        // 锁定态：命中也忽略
        assert!(click_through_should_ignore(
            true,
            false,
            &rects,
            Some((5.0, 5.0))
        ));
        // 没有矩形 / 读不到光标：保持穿透
        assert!(click_through_should_ignore(
            false,
            false,
            &[],
            Some((5.0, 5.0))
        ));
        assert!(click_through_should_ignore(false, false, &rects, None));
        // 未锁定时 Alt 不改变任何结论（只在锁定态有意义）
        assert!(!click_through_should_ignore(
            false,
            true,
            &rects,
            Some((5.0, 5.0))
        ));
        assert!(click_through_should_ignore(
            false,
            true,
            &rects,
            Some((150.0, 5.0))
        ));
        // 与 TS 的 overlayClickThroughIgnore 同语义
        assert!(overlay_click_through_ignore(true, false));
        assert!(!overlay_click_through_ignore(false, false));
    }

    /// IR-G-04（A3-07 的兄弟路径）：「下一套卡组」热键按**牌表指纹**认当前卡组，不按码文本。
    ///
    /// 同一副牌的两种写法（组卡器编码 vs 游戏收藏复制的官方码、多 owner 备牌排序、旧码缺尾 0x00）
    /// 文本不同：按文本比较认不出当前是库里第几套，回到第 1 套；渲染层早已按指纹认（panel.ts）。
    #[test]
    fn next_deck_code_matches_by_deck_list_not_text() {
        use base64::Engine as _;
        let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        // 同英雄、同三张单卡，只是卡牌的写入顺序不同
        let repo = b64(&[0, 1, 1, 1, 7, 3, 9, 10, 11, 0, 0, 0]);
        let official = b64(&[0, 1, 1, 1, 7, 3, 11, 10, 9, 0, 0, 0]);
        let other = b64(&[0, 1, 1, 1, 7, 3, 9, 10, 12, 0, 0, 0]);
        assert_ne!(repo, official, "夹具：同牌表、不同写法");
        let decks = vec![repo.clone(), other.clone()];
        assert_eq!(
            next_deck_code(&decks, Some(official.as_str())),
            Some(other.clone()),
            "当前是库里第 1 套的另一种写法：下一套应是第 2 套，而不是回到第 1 套"
        );
        assert_eq!(
            next_deck_code(&decks, Some(repo.as_str())),
            Some(other.clone())
        );
        assert_eq!(
            next_deck_code(&decks, Some(other.as_str())),
            Some(repo.clone())
        );
        assert_eq!(next_deck_code(&decks, Some("not a deck")), Some(repo));
        assert_eq!(next_deck_code(&[], Some(other.as_str())), None);
    }

    /// IR-F-02（P1）：独立面板窗按对局模式分窗显隐——构筑局只出卡组 / 对手两扇，战棋局只出战棋那扇，
    /// 选秀期只出竞技场那扇；全屏层不该显示时一扇都不出。
    ///
    /// 旧口径四扇窗与全屏层同一个 `show`：构筑局里战棋 / 竞技场两扇只剩实心底色，无边框、无拖动区，
    /// 默认叠在主屏中央压着游戏画面、拖不走也关不掉；战棋局里卡组窗提示「粘贴卡组码」。
    #[test]
    fn extra_panels_follow_the_game_mode() {
        use super::{extra_panel_should_show, ExtraPanelShowInput};
        let input = |battlegrounds: bool, arena_drafting: bool| ExtraPanelShowInput {
            overlay_show: true,
            battlegrounds,
            arena_drafting,
        };
        let visible = |i: ExtraPanelShowInput| -> Vec<&'static str> {
            EXTRA_PANELS
                .iter()
                .filter(|p| extra_panel_should_show(**p, &i))
                .map(|p| p.label())
                .collect()
        };
        assert_eq!(
            visible(input(false, false)),
            vec!["panel-deck", "panel-opp"],
            "构筑局只出卡组 / 对手两扇"
        );
        assert_eq!(
            visible(input(true, false)),
            vec!["panel-bg"],
            "战棋局只出战棋那扇"
        );
        assert_eq!(
            visible(input(false, true)),
            vec!["panel-arena"],
            "选秀期只出竞技场那扇"
        );
        assert_eq!(
            visible(input(true, true)),
            vec!["panel-arena"],
            "选秀优先：上一局是战棋也不出战棋窗"
        );
        assert!(
            visible(ExtraPanelShowInput {
                overlay_show: false,
                ..input(false, false)
            })
            .is_empty(),
            "全屏层不该显示时一扇都不出"
        );
    }

    /// D-12（WP-3A）：锁定态按住 Alt 的临时交互状态机。
    ///
    /// 一段完整的按键序列（锁定 → 指针在面板上 → 按下 Alt → 前端又报一次 ignore=true →
    /// 松开 Alt），逐拍核对期望值与「临时交互态」的进出，外加两条旁路：未锁定时 Alt 无意义、
    /// Alt 按住但指针不在面板上不算进入。
    #[test]
    fn locked_alt_peek_state_machine() {
        use super::{alt_peek_active, overlay_ignore_from_request};
        let rects = [InteractiveRect {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
        }];
        let on_panel = Some((10.0, 10.0));
        let off_panel = Some((500.0, 10.0));

        // 一拍 = (锁定, Alt, 光标) → (期望 ignore, 是否临时交互态)
        let tick = |locked: bool, alt: bool, cursor: Option<(f64, f64)>| {
            let ignore = click_through_should_ignore(locked, alt, &rects, cursor);
            (ignore, alt_peek_active(locked, alt, ignore))
        };
        // 锁定、没按 Alt：恒穿透，不在临时态
        assert_eq!(tick(true, false, on_panel), (true, false));
        // 按下 Alt、指针压在面板上：临时取消穿透，进入临时态
        assert_eq!(tick(true, true, on_panel), (false, true));
        // 临时态期间前端按旧语义又报 ignore=true：不理会，保持当前值（不闪）
        assert!(!overlay_ignore_from_request(true, true, true, false));
        // Alt 仍按着、指针移出面板：恢复穿透，退出临时态
        assert_eq!(tick(true, true, off_panel), (true, false));
        // 松开 Alt：恢复穿透，退出临时态
        assert_eq!(tick(true, false, on_panel), (true, false));
        // 读不到光标（fail-open）：即使按着 Alt 也保持穿透
        assert_eq!(tick(true, true, None), (true, false));
        // 未锁定：Alt 不产生临时态，命中测试照常
        assert_eq!(tick(false, true, on_panel), (false, false));
        assert_eq!(tick(false, false, off_panel), (true, false));

        // 前端请求的三种落法
        assert!(
            !overlay_ignore_from_request(false, false, false, true),
            "未锁定照请求"
        );
        assert!(overlay_ignore_from_request(false, false, true, false));
        assert!(
            overlay_ignore_from_request(true, false, false, false),
            "锁定且不在临时态：恒穿透"
        );
        assert!(
            overlay_ignore_from_request(true, true, true, true),
            "临时态：保持当前值"
        );
    }

    #[test]
    fn visibility_action_only_on_change() {
        assert_eq!(
            window_visibility_action(true, false),
            WindowVisibilityAction::Show
        );
        assert_eq!(
            window_visibility_action(false, true),
            WindowVisibilityAction::Hide
        );
        assert_eq!(
            window_visibility_action(true, true),
            WindowVisibilityAction::None
        );
        assert_eq!(
            window_visibility_action(false, false),
            WindowVisibilityAction::None
        );
    }

    /// CR-54：显示器布局变化探测（TS `screen` 三事件 → 这里轮询比对）。
    #[test]
    fn display_watch_detects_add_remove_and_scale() {
        let sig = |x: i32, scale: f64| DisplaySig {
            x,
            y: 0,
            width: 1920,
            height: 1080,
            work_x: x,
            work_y: 0,
            work_width: 1920,
            work_height: 1040,
            scale_bits: scale.to_bits(),
        };
        let mut watch = DisplayWatch::default();
        assert!(!watch.observe(vec![sig(0, 1.0)]), "第一次只记基线");
        assert!(!watch.observe(vec![sig(0, 1.0)]));
        assert!(watch.observe(vec![sig(0, 1.0), sig(1920, 1.0)]), "插上副屏");
        assert!(
            !watch.observe(vec![sig(1920, 1.0), sig(0, 1.0)]),
            "顺序无关"
        );
        assert!(!watch.observe(Vec::new()), "读不到不算变化");
        assert!(
            watch.observe(vec![sig(0, 1.0)]),
            "拔掉副屏（空采样没覆盖基线）"
        );
        assert!(watch.observe(vec![sig(0, 1.5)]), "缩放变化");
    }

    /// CR-52 / CR-53：`ExitRequested` 的三种去向。
    #[test]
    fn exit_request_plan_covers_tray_obs_and_restart() {
        let base = ExitRequestInput {
            all_windows_closed: true,
            has_tray: true,
            is_quitting: false,
            obs_running: false,
            obs_settled: false,
            can_prevent: true,
        };
        assert_eq!(exit_request_plan(base), ExitRequestPlan::StayAliveForTray);
        assert_eq!(
            exit_request_plan(ExitRequestInput {
                is_quitting: true,
                ..base
            }),
            ExitRequestPlan::Shutdown,
            "退出中不驻留"
        );
        assert_eq!(
            exit_request_plan(ExitRequestInput {
                has_tray: false,
                ..base
            }),
            ExitRequestPlan::Shutdown,
            "没有托盘：窗口全关就退出"
        );
        assert_eq!(
            exit_request_plan(ExitRequestInput {
                all_windows_closed: false,
                ..base
            }),
            ExitRequestPlan::Shutdown,
            "显式 exit（托盘「退出」）不因托盘驻留"
        );
        let obs = ExitRequestInput {
            all_windows_closed: false,
            obs_running: true,
            ..base
        };
        assert_eq!(exit_request_plan(obs), ExitRequestPlan::SettleObsThenExit);
        assert_eq!(
            exit_request_plan(ExitRequestInput {
                obs_settled: true,
                ..obs
            }),
            ExitRequestPlan::Shutdown,
            "收尾完第二次退出请求直接放行"
        );
        assert_eq!(
            exit_request_plan(ExitRequestInput {
                can_prevent: false,
                ..obs
            }),
            ExitRequestPlan::Shutdown,
            "restart 拦不住"
        );
    }

    #[test]
    fn close_to_tray_requires_tray() {
        assert!(main_window_close_should_hide(false, true, true));
        assert!(
            !main_window_close_should_hide(false, true, false),
            "托盘缺失必须真关"
        );
        assert!(!main_window_close_should_hide(true, true, true));
    }

    #[test]
    fn clipboard_interval_drops_when_hidden_and_hs_gone() {
        assert_eq!(clipboard_poll_interval_ms(true, false), 8000);
        assert_eq!(clipboard_poll_interval_ms(true, true), 2000);
        assert_eq!(clipboard_poll_interval_ms(false, false), 2000);
    }

    #[test]
    fn next_deck_wraps_and_handles_unknown_current() {
        let decks = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        assert_eq!(next_deck_code(&decks, Some("a")).as_deref(), Some("b"));
        assert_eq!(next_deck_code(&decks, Some("c")).as_deref(), Some("a"));
        assert_eq!(next_deck_code(&decks, Some("zz")).as_deref(), Some("a"));
        assert_eq!(next_deck_code(&decks, None).as_deref(), Some("a"));
        assert_eq!(next_deck_code(&decks, Some("")).as_deref(), Some("a"));
        assert_eq!(next_deck_code(&[], Some("a")), None);
    }

    /// IR2-C-06：卡组库里同一牌表存了多份时，「下一套」前进到真正的下一套，不在两份之间原地打转。
    ///
    /// 审阅复现的两组输入：`[a, b, c]` 里 a、b 同牌表不同写法（游戏收藏码 vs 组卡器码），当前 = b——
    /// 旧实现单遍按「文本或指纹相同」取首个，在 a 处命中 → 下一套 = b → 导入 b 无变化，永远到不了 c；
    /// `[x, x, c]` 两份文本完全相同（连点两次「保存当前卡组」），当前 = x——旧实现在第一份命中 → 下一套 =
    /// 第二份 → 同码导入无变化。两组都应得 c。热键（`hotkeys::switch_to_next_deck`）与工具条
    ///（`deck-lib-next`）都走这一个函数，渲染层不再有自己的一份。
    #[test]
    fn next_deck_code_skips_copies_of_the_current_deck_list() {
        use base64::Engine as _;
        let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        // a / b：同英雄、同三张单卡，卡牌写入顺序不同（同牌表、不同文本）；c / d：各差一张
        let a = b64(&[0, 1, 1, 1, 7, 3, 9, 10, 11, 0, 0, 0]);
        let b = b64(&[0, 1, 1, 1, 7, 3, 11, 10, 9, 0, 0, 0]);
        let c = b64(&[0, 1, 1, 1, 7, 3, 9, 10, 12, 0, 0, 0]);
        let d = b64(&[0, 1, 1, 1, 7, 3, 9, 10, 13, 0, 0, 0]);
        assert_ne!(a, b, "夹具：同牌表、不同写法");
        assert!(hm_core::deckstring::matches_share_deck_list(
            Some(a.as_str()),
            Some(b.as_str())
        ));
        assert!(!hm_core::deckstring::matches_share_deck_list(
            Some(a.as_str()),
            Some(c.as_str())
        ));

        // ① 同牌表不同写法：当前 = b（库里第 2 份）→ c
        let lib = vec![a.clone(), b.clone(), c.clone()];
        assert_eq!(next_deck_code(&lib, Some(b.as_str())), Some(c.clone()));
        // 当前 = a（第 1 份）同样跳过 b → c；从 c 回绕到 a（同牌表的两份只算一套）
        assert_eq!(next_deck_code(&lib, Some(a.as_str())), Some(c.clone()));
        assert_eq!(next_deck_code(&lib, Some(c.as_str())), Some(a.clone()));

        // ② 同码两份：当前 = x → c
        let x = a.clone();
        let lib = vec![x.clone(), x.clone(), c.clone()];
        assert_eq!(next_deck_code(&lib, Some(x.as_str())), Some(c.clone()));
        // 两份在尾部时回绕跳过：[c, x, x]，当前 = x → c
        let lib = vec![c.clone(), x.clone(), x.clone()];
        assert_eq!(next_deck_code(&lib, Some(x.as_str())), Some(c.clone()));

        // 多套里夹着副本：[a, c, b, d]，当前 = b（a 的另一种写法）→ 下一套 d；当前 = d → 回绕到 a
        let lib = vec![a.clone(), c.clone(), b.clone(), d.clone()];
        assert_eq!(next_deck_code(&lib, Some(b.as_str())), Some(d.clone()));
        assert_eq!(next_deck_code(&lib, Some(d.as_str())), Some(a.clone()));
        assert_eq!(next_deck_code(&lib, Some(c.as_str())), Some(b.clone()));

        // 库里只有当前这一套（或它的几份）：没有可换的，不假装换成功
        assert_eq!(
            next_deck_code(std::slice::from_ref(&a), Some(a.as_str())),
            None
        );
        assert_eq!(
            next_deck_code(&[a.clone(), b.clone()], Some(b.as_str())),
            None
        );
        // 当前不在库里：库里第一套（哪怕库里全是同一牌表的副本）
        assert_eq!(
            next_deck_code(&[a.clone(), b.clone()], Some(c.as_str())),
            Some(a.clone())
        );
    }

    #[test]
    fn panel_metadata_is_stable() {
        assert_eq!(EXTRA_PANELS.len(), 4);
        assert_eq!(ExtraPanel::Bg.label(), "panel-bg");
        assert_eq!(ExtraPanel::Bg.search(), "panel=bg");
        assert_eq!(ExtraPanel::Bg.bounds_setting_key(), "extraWinBgBounds");
        assert_eq!(ExtraPanel::Arena.offset_x(), 340.0);
    }

    #[test]
    fn hotkey_bindings_cover_six_settings() {
        assert_eq!(OVERLAY_HOTKEY_BINDINGS.len(), 6);
        let lock = OverlayHotkeyPayload {
            action: OverlayHotkeyAction::ToggleLock,
            panel: None,
        };
        // 序列化形状与 TS 一致（kebab-case + 省略 panel）
        assert_eq!(
            serde_json::to_string(&lock).expect("序列化"),
            r#"{"action":"toggle-lock"}"#
        );
    }

    #[test]
    fn rebuild_gate_debounces_then_suppresses() {
        let mut gate = LostWindowRebuildGate::new(400);
        assert_eq!(gate.request(1_000), RebuildDecision::Schedule(400));
        assert_eq!(gate.request(1_010), RebuildDecision::AlreadyPending);
        gate.fire();
        for i in 1..5 {
            assert_eq!(gate.request(1_100 + i), RebuildDecision::Schedule(400));
            gate.fire();
        }
        // 第 6 次在同一时间窗内：拒绝
        assert_eq!(gate.request(1_200), RebuildDecision::Suppressed);
        // 跨过统计窗口后预算重置
        assert_eq!(gate.request(1_000 + 60_001), RebuildDecision::Schedule(400));
        gate.cancel_pending();
        assert!(!gate.pending());
    }

    /// AR-10：闸门真正接进补建路径——首建不吃防抖；丢失后 400 ms 防抖、60 s 内至多 5 次；
    /// 同一阵里丢的几个面板合成一次补建；主动销毁 / 用户关闭 / 退出 / 不该显示时写明理由不补建。
    #[test]
    fn window_recovery_debounces_budgets_and_explains_skips() {
        use super::{
            LostWindow, RecoveryPlan, WindowRecovery, SKIP_NOT_WANTED, SKIP_OWNED, SKIP_QUITTING,
            SKIP_STORM, SKIP_USER,
        };
        let mut r = WindowRecovery::new();
        // 冷启动第一扇悬浮层：立即建
        assert_eq!(
            r.on_lost(LostWindow::Overlay, false, true, 1_000),
            RecoveryPlan::CreateNow
        );
        r.note_created(LostWindow::Overlay);
        // 之后丢了：防抖补建，150 ms 一拍的「该显示却没有窗口」不会每拍建一次
        assert_eq!(
            r.on_lost(LostWindow::Overlay, false, true, 2_000),
            RecoveryPlan::Schedule(400)
        );
        assert_eq!(
            r.on_lost(LostWindow::Overlay, false, true, 2_150),
            RecoveryPlan::AlreadyPending
        );
        r.fire_overlay();
        for i in 1..5 {
            assert_eq!(
                r.on_lost(LostWindow::Overlay, false, true, 2_000 + i * 1_000),
                RecoveryPlan::Schedule(400)
            );
            r.fire_overlay();
        }
        // WebView2 反复崩溃：60 s 内第 6 次拒绝，日志只打一次
        assert_eq!(
            r.on_lost(LostWindow::Overlay, false, true, 9_000),
            RecoveryPlan::Skip(SKIP_STORM)
        );
        assert!(r.should_log_storm());
        assert!(!r.should_log_storm());
        // 跨过统计窗口后预算恢复
        assert_eq!(
            r.on_lost(LostWindow::Overlay, false, true, 2_000 + 60_001),
            RecoveryPlan::Schedule(400)
        );

        // 面板：同一阵里丢的两扇合成一次补建
        let deck = LostWindow::Panel(ExtraPanel::Deck);
        let opp = LostWindow::Panel(ExtraPanel::Opp);
        assert_eq!(
            r.on_lost(deck, false, true, 5_000),
            RecoveryPlan::Schedule(400)
        );
        assert_eq!(
            r.on_lost(opp, false, true, 5_010),
            RecoveryPlan::AlreadyPending
        );
        assert_eq!(r.fire_panels(), vec![ExtraPanel::Deck, ExtraPanel::Opp]);
        assert!(r.fire_panels().is_empty(), "交出去就清空");

        // 不补建的四种理由
        assert_eq!(
            r.on_lost(deck, true, true, 6_000),
            RecoveryPlan::Skip(SKIP_QUITTING)
        );
        assert_eq!(
            r.on_lost(deck, false, false, 6_000),
            RecoveryPlan::Skip(SKIP_NOT_WANTED)
        );
        r.note_owned_close(deck);
        assert_eq!(
            r.on_lost(deck, false, true, 6_000),
            RecoveryPlan::Skip(SKIP_OWNED)
        );
        r.note_created(deck);
        r.note_user_close(opp);
        assert_eq!(
            r.on_lost(opp, false, true, 6_000),
            RecoveryPlan::Skip(SKIP_USER)
        );
        // 重新建出来之后标记清掉，再丢照常补建
        r.note_created(opp);
        assert!(matches!(
            r.on_lost(opp, false, true, 70_000),
            RecoveryPlan::Schedule(_)
        ));
    }

    #[test]
    fn rebuild_is_refused_for_intentional_closes() {
        assert!(lost_window_rebuild_allowed(false, false, false, true));
        assert!(!lost_window_rebuild_allowed(true, false, false, true));
        assert!(!lost_window_rebuild_allowed(false, true, false, true));
        assert!(!lost_window_rebuild_allowed(false, false, true, true));
        assert!(!lost_window_rebuild_allowed(false, false, false, false));
    }

    /// IR2-D-01：伪造 `ProcessFailed` 事件——主窗走 reload（防抖、60 s 内至多 5 次，超限停手且只告警
    /// 一次，过了时间窗再恢复），悬浮层 / 面板走销毁重建，退出中与自愈子进程不动。
    #[test]
    fn render_process_failures_reload_main_rebuild_overlays_and_stop_on_storm() {
        use super::{
            process_failed_kind as k, render_failure_plan, LostWindow, RenderFailurePlan as P,
            RenderProcessFailure, WindowRecovery, SKIP_QUITTING, SKIP_SELF_HEALING,
            SKIP_UNKNOWN_WINDOW, SKIP_UNRESPONSIVE,
        };
        let crash = RenderProcessFailure {
            kind: k::RENDER_PROCESS_EXITED,
            reason: Some(3),
            exit_code: Some(-1_073_741_819),
        };
        let mut rec = WindowRecovery::new();
        let plan = |label: &str,
                    f: &RenderProcessFailure,
                    quitting: bool,
                    now: i64,
                    rec: &mut WindowRecovery| {
            render_failure_plan(label, f, quitting, rec, now)
        };
        assert_eq!(
            plan("overlay", &crash, false, 1_000, &mut rec),
            P::Rebuild(LostWindow::Overlay)
        );
        assert_eq!(
            plan("panel-deck", &crash, false, 1_000, &mut rec),
            P::Rebuild(LostWindow::Panel(ExtraPanel::Deck))
        );
        assert_eq!(
            plan("devtools", &crash, false, 1_000, &mut rec),
            P::Skip(SKIP_UNKNOWN_WINDOW)
        );
        // 主窗：第一次排 reload，未到点前再报只算同一次
        assert_eq!(
            plan("main", &crash, false, 1_000, &mut rec),
            P::ReloadMain(400)
        );
        assert_eq!(
            plan("main", &crash, false, 1_100, &mut rec),
            P::AlreadyPending
        );
        rec.fire_main_reload();
        // 60 s 内共 5 次 reload
        for i in 0..4 {
            assert_eq!(
                plan("main", &crash, false, 2_000 + i, &mut rec),
                P::ReloadMain(400),
                "第 {} 次",
                i + 2
            );
            rec.fire_main_reload();
        }
        // 第 6 次：风暴，停手并告警一次
        assert_eq!(
            plan("main", &crash, false, 3_000, &mut rec),
            P::Storm { announce: true }
        );
        assert_eq!(
            plan("main", &crash, false, 3_500, &mut rec),
            P::Storm { announce: false },
            "同一轮风暴只告警一次"
        );
        // 时间窗过去：恢复 reload
        assert_eq!(
            plan("main", &crash, false, 70_000, &mut rec),
            P::ReloadMain(400)
        );
        // 浏览器进程退出（整个环境没了）同样恢复
        let browser = RenderProcessFailure {
            kind: k::BROWSER_PROCESS_EXITED,
            ..crash
        };
        assert_eq!(
            plan("panel-bg", &browser, false, 70_000, &mut rec),
            P::Rebuild(LostWindow::Panel(ExtraPanel::Bg))
        );
        // 不恢复的几种
        for (kind, why) in [
            (k::GPU_PROCESS_EXITED, SKIP_SELF_HEALING),
            (k::UTILITY_PROCESS_EXITED, SKIP_SELF_HEALING),
            (k::FRAME_RENDER_PROCESS_EXITED, SKIP_SELF_HEALING),
            (k::RENDER_PROCESS_UNRESPONSIVE, SKIP_UNRESPONSIVE),
            (-1, SKIP_SELF_HEALING),
        ] {
            let f = RenderProcessFailure { kind, ..crash };
            assert_eq!(
                plan("overlay", &f, false, 80_000, &mut rec),
                P::Skip(why),
                "kind={kind}"
            );
        }
        assert_eq!(
            plan("overlay", &crash, true, 80_000, &mut rec),
            P::Skip(SKIP_QUITTING),
            "退出中不补建"
        );
        assert_eq!(crash.kind_name(), "render-process-exited");
        assert_eq!(crash.reason_name(), "crashed");
        assert_eq!(RenderProcessFailure::default().kind_name(), "unreadable");
    }

    /// w4-shell（r14）：`hm_contract::overlay` 给 WASM 悬浮层的同形类型（`OverlayHotkeyPayload` / `OverlayRectVM` /
    /// `OverlayIgnoreRequest`）与本模块 / `ipc::validate` 的口径逐字节相同：两份类型对同一组值序列化相等，契约那份序列化出的
    /// `overlay-set-ignore` 入参经宿主校验器解回同一组矩形。
    #[test]
    fn contract_overlay_payloads_match_policy_types() {
        use hm_core::overlay_vm as contract;

        let actions = [
            (
                OverlayHotkeyAction::ToggleLock,
                contract::OverlayHotkeyAction::ToggleLock,
            ),
            (
                OverlayHotkeyAction::TogglePanel,
                contract::OverlayHotkeyAction::TogglePanel,
            ),
            (
                OverlayHotkeyAction::NextDeck,
                contract::OverlayHotkeyAction::NextDeck,
            ),
        ];
        for (ours, theirs) in actions {
            assert_eq!(
                serde_json::to_string(&ours).expect("序列化"),
                serde_json::to_string(&theirs).expect("序列化")
            );
        }
        for (key, payload) in OVERLAY_HOTKEY_BINDINGS {
            let wire = serde_json::to_string(&payload).expect("序列化");
            let theirs: contract::OverlayHotkeyPayload =
                serde_json::from_str(&wire).expect("契约类型解得出宿主载荷");
            assert_eq!(
                serde_json::to_string(&theirs).expect("序列化"),
                wire,
                "{key}"
            );
            let back: OverlayHotkeyPayload = serde_json::from_str(&wire).expect("往返");
            assert_eq!(back, payload, "{key}");
        }
        for panel in EXTRA_PANELS {
            let ours = OverlayHotkeyPayload {
                action: OverlayHotkeyAction::TogglePanel,
                panel: Some(panel),
            };
            let name = serde_json::to_value(panel).expect("序列化");
            let theirs = contract::OverlayHotkeyPayload {
                action: contract::OverlayHotkeyAction::TogglePanel,
                panel: name.as_str().map(str::to_owned),
            };
            assert_eq!(
                serde_json::to_string(&ours).expect("序列化"),
                serde_json::to_string(&theirs).expect("序列化")
            );
        }

        let rects = [
            (
                InteractiveRect {
                    x: 12.0,
                    y: 40.0,
                    w: 280.0,
                    h: 512.0,
                },
                contract::OverlayRectVM {
                    x: 12.0,
                    y: 40.0,
                    w: 280.0,
                    h: 512.0,
                },
            ),
            (
                InteractiveRect {
                    x: -3.5,
                    y: 0.25,
                    w: 1.0,
                    h: 2.0,
                },
                contract::OverlayRectVM {
                    x: -3.5,
                    y: 0.25,
                    w: 1.0,
                    h: 2.0,
                },
            ),
        ];
        for (ours, theirs) in rects {
            assert_eq!(
                serde_json::to_string(&ours).expect("序列化"),
                serde_json::to_string(&theirs).expect("序列化")
            );
        }
        let req = contract::OverlayIgnoreRequest {
            ignore: true,
            rects: rects.iter().map(|(_, c)| *c).collect(),
        };
        let wire = serde_json::to_value(&req).expect("序列化");
        assert!(crate::ipc::validate::parse_overlay_ignore(
            wire.get("ignore")
        ));
        assert_eq!(
            crate::ipc::validate::parse_overlay_rects(wire.get("rects")),
            rects.iter().map(|(r, _)| *r).collect::<Vec<_>>()
        );
    }

    /// C8：战绩没存上的系统通知——主窗看得见不发；看不见时首条照发，之后 10 分钟内不再发，满 10 分钟再发。
    #[test]
    fn lost_match_notice_is_hidden_only_and_throttled() {
        use super::{lost_match_notice_due, LOST_MATCH_NOTICE_THROTTLE_MS};
        let t0 = 1_700_000_000_000;
        assert!(
            !lost_match_notice_due(true, None, t0),
            "主窗看得见：toast 已提示"
        );
        assert!(lost_match_notice_due(false, None, t0), "本次运行第一条");
        assert!(!lost_match_notice_due(false, Some(t0), t0 + 60_000));
        assert!(!lost_match_notice_due(
            false,
            Some(t0),
            t0 + LOST_MATCH_NOTICE_THROTTLE_MS - 1
        ));
        assert!(lost_match_notice_due(
            false,
            Some(t0),
            t0 + LOST_MATCH_NOTICE_THROTTLE_MS
        ));
        assert!(!lost_match_notice_due(
            true,
            Some(t0),
            t0 + LOST_MATCH_NOTICE_THROTTLE_MS
        ));
    }
}
