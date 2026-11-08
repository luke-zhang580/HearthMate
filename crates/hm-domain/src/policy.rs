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

/* ───────────────────────────── 显隐 ───────────────────────────── */

/// [`overlay_should_show`] 的入参。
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
    /// 未知时一律不因失焦隐藏——宁可多显示也不要因为读不到状态把悬浮层整层吞掉（fail-open）。
    pub hs_foreground: Option<bool>,
    /// 炉石是否最小化；未知同上
    pub hs_minimized: Option<bool>,
    /// 设置项 `overlayHideWhenUnfocused`
    pub hide_when_unfocused: bool,
    /// 前台窗口是**本进程的悬浮层 / 独立面板窗**。
    ///
    /// 独立面板窗可聚焦（搜索框要收键盘），用户点它时前台就变成 HearthMate：
    /// 若仍按「炉石不在前台」处理，150 ms 后失焦隐藏，面板闪没。这种情况下用户仍在「玩炉石」，
    /// 按炉石在前台算。全屏悬浮层是 `focusable(false)`，点它不会激活；
    /// 仍留在名单里兜底。主窗不在此列（切到主窗就是离开了游戏）。
    pub own_overlay_foreground: bool,
    /// 主播模式：遮罩必须常驻，不随失焦消失
    pub streamer_mode: bool,
}

/// 全屏悬浮层是否该显示。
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
    // 前台是自家悬浮层 / 面板时按「炉石在前台」算
    if o.hide_when_unfocused && o.hs_foreground == Some(false) && !o.own_overlay_foreground {
        return false;
    }
    true
}

/// 前台窗口句柄是不是本进程的悬浮层 / 独立面板之一。
///
/// 句柄按 `isize` 比（Win32 `HWND` 的整数值）；`0` / 缺省 = 没有前台窗口，不算。
/// 主窗**不**在 `own` 里：切到主窗就是离开了游戏，照常失焦隐藏。
#[must_use]
pub fn foreground_is_own_overlay(foreground: Option<isize>, own: &[isize]) -> bool {
    foreground.is_some_and(|h| h != 0 && own.contains(&h))
}

/// 场景标志。
///
/// Arena.log 已离开选秀态（做好准备等）时，勿因内存里残留的三选一或 DRAFT 场景吊着悬浮层；
/// 地下竞技场输后重抽（REDRAFTING）仍是选秀态（谓词见 `arena_offer_ui_drafting`）。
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

/// 运行平台。
///
/// 取代与 `std::env::consts::OS` 的字符串比较：Rust 在 Windows 上给的是 `"windows"`，
/// 不是 `"win32"`；写成 `== "win32"` 在 Windows 上恒假，`hideWhenHsExited` 就成了死代码。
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

    #[must_use]
    pub const fn is_windows(self) -> bool {
        matches!(self, Platform::Windows)
    }
}

/// Windows 上炉石已退出则隐藏 overlay；其它平台不跟进程走。
#[must_use]
pub fn hide_overlay_when_hs_exited(platform: Platform, hs_process_running: bool) -> bool {
    platform.is_windows() && !hs_process_running
}

/// 窗口显隐动作：避免无变化时反复调用 show/hide。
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

// `hs_window_fingerprint` / `hs_window_to_vm`（吃 `hm_memory::protocol::HsWindow`）留在 hm-app `policy.rs`。

/// 跟窗快照是否还新鲜。
#[must_use]
pub fn hs_window_fresh(vm: Option<&HsWindowVM>, now: i64, ttl_ms: i64) -> bool {
    vm.is_some_and(|v| now - v.updated_at < ttl_ms)
}

/// 全屏透明窗的目标矩形。
///
/// 能跟窗就贴炉石**客户区**（舞台按客户区算，任务栏不再啃掉 40px），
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

/// 跟窗目标怎么下发给悬浮层。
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

/// 炉石客户区的物理像素矩形：跟窗原始快照 `hm_memory::protocol::HsWindow` 的 `client` 同形
/// （本 crate 不依赖 hm-memory，由 hm-app 的 `policy::overlay_placement` 从原始快照转进来）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalClient {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// 跟窗目标：能跟窗（同 [`overlay_target_bounds`] 的新鲜度与尺寸门槛）时直接给炉石
/// 客户区的**物理**像素（`client` 取自同一帧的原始快照，`present=false` 或无客户区为 `None`），
/// 否则回落工作区（逻辑像素）。hm-app 的 `policy::overlay_placement` 吃原始快照、转好后调这里。
///
/// 旧口径把炉石 DPI 换算出的 DIP 交给 tao 的 `set_position(LogicalPosition)`，tao 再按悬浮层
/// **当前所在屏**的缩放换回物理：两块屏缩放不同时首次贴窗落错位置与尺寸，且几何缓存按同一换算判
/// 「已相等」，要等 ScaleFactorChanged 之类的事件才纠正。
#[must_use]
pub fn overlay_placement_for_client(
    hs_window: Option<&HsWindowVM>,
    client: Option<PhysicalClient>,
    fallback_work_area: &DipRect,
    now: i64,
) -> OverlayPlacement {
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
/// 按**物理**外框比：缓存的几何来自窗口事件（物理像素）与设几何后的回写；逻辑比对在
/// 混合 DPI 下会把「落在错误位置」判成「已相等」。逻辑目标按缓存里的缩放换算（同 tao）。
#[must_use]
pub fn overlay_placement_matches(geom: &OverlayGeom, placement: &OverlayPlacement) -> bool {
    (geom.x, geom.y, geom.width, geom.height) == placement.physical_bounds(geom.scale)
}

/* ───────────────────────────── 穿透 ───────────────────────────── */

/// 60 fps 命中测试的结论：光标落在任一可交互矩形里就**不**忽略鼠标。
///
/// `rects` 为空（前端还没上报 / 面板全收起）时一律忽略——这正是「透明层不该吃掉点击」的缺省。
///
/// 锁定态：平时恒穿透、连命中测试都不做；**按住 Alt** 时照未锁定一样按矩形
/// 命中测试——光标压在面板上即临时取消穿透（看说明 / 滚动奥秘候选 / 悬停调度评分块），
/// 松开 Alt 的下一拍恢复。Tauri 的 `set_ignore_cursor_events(true)` 不转发鼠标事件，
/// webview 在穿透态收不到任何事件，所以 Alt 只能由 Rust 侧读（hm-app `overlay::alt_key_down`）。
#[must_use]
pub fn click_through_should_ignore(
    locked: bool,
    alt_down: bool,
    rects: &[OverlayRectVM],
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

/// 悬浮层窗口几何的缓存：**物理像素**的外框左上角 + 内容区尺寸、缩放、可见性。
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

/// 穿透轮询一拍的结论（只吃缓存的几何）。
///
/// `None` = 这一拍什么都不做（没有悬浮层 / 未显示 / 缩放非法）；否则 `Some(ignore)`。
/// 光标是屏幕物理像素，矩形是相对窗口左上角的逻辑像素。`alt_down` 只在锁定态有意义。
#[must_use]
pub fn click_through_decision(
    geom: Option<&OverlayGeom>,
    locked: bool,
    alt_down: bool,
    rects: &[OverlayRectVM],
    cursor_physical: Option<(f64, f64)>,
) -> Option<bool> {
    let geom = geom.filter(|g| g.visible)?;
    let origin = geom.logical_bounds()?;
    let cursor =
        cursor_physical.map(|(px, py)| (px / geom.scale - origin.x, py / geom.scale - origin.y));
    Some(click_through_should_ignore(locked, alt_down, rects, cursor))
}

/// 宿主 → 悬浮层的「Alt 临时交互」通道：载荷是 `bool`（进入 / 退出）。
///
/// 退出时 webview 已经又被设成穿透、收不到任何鼠标事件——Alt 唤出的说明 / 卡牌大图没有
/// `mouseout` 可以收起，只能由宿主推一条事件告诉它。
pub const OVERLAY_PEEK_CHANNEL: &str = hm_contract::ipc::events::OVERLAY_PEEK;

/// 这一拍是否处于「锁定 + 按住 Alt + 光标压在面板上」的临时交互态。
///
/// `ignore` 是同一拍 [`click_through_decision`] 的结论：只有锁定态下被 Alt 解除的那一种才算。
#[must_use]
pub fn alt_peek_active(locked: bool, alt_down: bool, ignore: bool) -> bool {
    locked && alt_down && !ignore
}

/// 前端上报（`overlay-set-ignore`）的穿透请求落到期望值上。
///
/// - 未锁定：照前端请求；
/// - 锁定且不在 Alt 临时交互态：恒穿透；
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

/* ───────────────────────── 显示器增删 / 缩放 ───────────────────────── */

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

/// 显示器布局变化探测（Tauri 没有显示器增删 / 参数变化的事件，由进程探测那一拍轮询）。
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

/// 一台显示器的逻辑几何：整屏与工作区，都按**该屏自己的**缩放换算（物理 / scale）。
///
/// 与面板几何的换算口径一致：hm-app `windows` 存面板位置时用的是窗口所在屏的缩放，
/// tao 建窗时也按「逻辑坐标 × 某屏缩放落在该屏内」挑**枚举顺序第一块**屏。混合 DPI 下不同屏的
/// 逻辑矩形会互相重叠（低 DPI 主屏 + 高 DPI 副屏时，副屏左段的逻辑坐标同时落在主屏里），光凭逻辑
/// 坐标分不清是哪块屏、重叠相等时两边都取靠前的主屏。所以面板另存物理左上角并按物理
/// 像素复位（`windows::resolve_extra_panel_placement`），按逻辑矩形匹配只是没有物理坐标的旧数据的回落。
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorArea {
    pub bounds: DipRect,
    pub work: DipRect,
}

/// 两个矩形的重叠面积（不重叠为 0）。
pub fn overlap_area(a: &DipRect, b: &DipRect) -> f64 {
    let w = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let h = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    if w > 0.0 && h > 0.0 {
        w * h
    } else {
        0.0
    }
}

/// 两个矩形之间空隙的平方距离（相交 / 相接为 0）。
pub fn gap_distance_sq(a: &DipRect, b: &DipRect) -> f64 {
    let dx = (b.x - (a.x + a.width)).max(a.x - (b.x + b.width)).max(0.0);
    let dy = (b.y - (a.y + a.height))
        .max(a.y - (b.y + b.height))
        .max(0.0);
    dx * dx + dy * dy
}

/// 矩形落在哪块显示器上（判据同 Windows 的 `MonitorFromRect(MONITOR_DEFAULTTONEAREST)`）：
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

/* ───────────────────────────── 独立面板 ───────────────────────────── */

/// 四个独立面板。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExtraPanel {
    Deck,
    Opp,
    Bg,
    Arena,
}

/// 四个独立面板的固定顺序（hm-app `windows::destroy_extra_windows` 的落盘顺序依赖它）。
pub const EXTRA_PANELS: [ExtraPanel; 4] = [
    ExtraPanel::Deck,
    ExtraPanel::Opp,
    ExtraPanel::Bg,
    ExtraPanel::Arena,
];

impl ExtraPanel {
    /// 面板名：`overlay-hotkey` 载荷里的 `panel`。
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "deck",
            ExtraPanel::Opp => "opp",
            ExtraPanel::Bg => "bg",
            ExtraPanel::Arena => "arena",
        }
    }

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

    /// URL query，只放行登记过的面板名。
    #[must_use]
    pub fn search(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "panel=deck",
            ExtraPanel::Opp => "panel=opp",
            ExtraPanel::Bg => "panel=bg",
            ExtraPanel::Arena => "panel=arena",
        }
    }

    /// 独立面板窗标题的文案键。
    #[must_use]
    pub fn title_key(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "win.extraDeckTitle",
            ExtraPanel::Opp => "win.extraOppTitle",
            ExtraPanel::Bg => "win.extraBgTitle",
            ExtraPanel::Arena => "win.extraArenaTitle",
        }
    }

    /// 字典缺 [`Self::title_key`] 时的窗口标题。
    #[must_use]
    pub fn title_fallback(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "HearthMate — Deck",
            ExtraPanel::Opp => "HearthMate — Opponent",
            ExtraPanel::Bg => "HearthMate — Battlegrounds",
            ExtraPanel::Arena => "HearthMate — Arena",
        }
    }

    /// 面板窗位置 / 尺寸在 settings.json 里的键名（camelCase）。
    #[must_use]
    pub fn bounds_setting_key(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "extraWinDeckBounds",
            ExtraPanel::Opp => "extraWinOppBounds",
            ExtraPanel::Bg => "extraWinBgBounds",
            ExtraPanel::Arena => "extraWinArenaBounds",
        }
    }

    /// 双屏独立面板相对主屏中心的横向偏移。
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

/// 独立面板窗显隐的输入。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExtraPanelShowInput {
    /// 全屏层该不该显示（[`overlay_should_show`] 的结论）
    pub overlay_show: bool,
    /// 本局（或刚结束的那局）是战棋
    pub battlegrounds: bool,
    /// 竞技场选秀进行中（[`overlay_scene_flags`] 的第二项）
    pub arena_drafting: bool,
}

/// 某一扇独立面板窗该不该显示。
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

/* ───────────────────────────── 热键组 ───────────────────────────── */

/// 宿主 → 悬浮层的热键事件通道。
pub const OVERLAY_HOTKEY_CHANNEL: &str = hm_contract::ipc::events::OVERLAY_HOTKEY;

/// 一个悬浮层热键（宿主侧，推送时经 [`OverlayHotkey::payload`] 转成契约载荷）：
/// `panel` 只在 `toggle-panel` 时给。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayHotkey {
    pub action: OverlayHotkeyAction,
    pub panel: Option<ExtraPanel>,
}

impl OverlayHotkey {
    /// `overlay-hotkey` 事件载荷：面板转成 [`ExtraPanel::name`]。
    #[must_use]
    pub fn payload(self) -> OverlayHotkeyPayload {
        OverlayHotkeyPayload {
            action: self.action,
            panel: self.panel.map(|p| p.name().to_owned()),
        }
    }
}

/// 热键设置键 → 动作。
///
/// `toggle-lock` 与 `next-deck` 的**权威动作在宿主**（改设置 / 换卡组），
/// 推送只是让悬浮层能就地给一句反馈；`toggle-panel` 纯粹是渲染层的显隐，宿主只转发。
pub const OVERLAY_HOTKEY_BINDINGS: [(&str, OverlayHotkey); 6] = [
    (
        "hotkeyToggleLock",
        OverlayHotkey {
            action: OverlayHotkeyAction::ToggleLock,
            panel: None,
        },
    ),
    (
        "hotkeyPanelDeck",
        OverlayHotkey {
            action: OverlayHotkeyAction::TogglePanel,
            panel: Some(ExtraPanel::Deck),
        },
    ),
    (
        "hotkeyPanelOpp",
        OverlayHotkey {
            action: OverlayHotkeyAction::TogglePanel,
            panel: Some(ExtraPanel::Opp),
        },
    ),
    (
        "hotkeyPanelBg",
        OverlayHotkey {
            action: OverlayHotkeyAction::TogglePanel,
            panel: Some(ExtraPanel::Bg),
        },
    ),
    (
        "hotkeyPanelArena",
        OverlayHotkey {
            action: OverlayHotkeyAction::TogglePanel,
            panel: Some(ExtraPanel::Arena),
        },
    ),
    (
        "hotkeyNextDeck",
        OverlayHotkey {
            action: OverlayHotkeyAction::NextDeck,
            panel: None,
        },
    ),
];

/// 加速键归一：去首尾空白，空白串 = 未配置。
///
/// 口径单源在 [`hm_contract::hotkey::normalize_accel`]：设置页捕获器
/// （`hm-ui`）、设置净化与注册前（`hotkeys::parse_accelerator`）共用这一份。
#[must_use]
pub fn normalize_hotkey_accel(raw: &str) -> String {
    hm_contract::hotkey::normalize_accel(raw)
}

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

#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
