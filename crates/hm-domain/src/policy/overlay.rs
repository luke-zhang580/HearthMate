//! 悬浮层：显隐判定与场景标志、跟随炉石窗口的放置、点击穿透与按住 Alt 的临时交互。

use super::*;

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
pub(super) fn followable_hs_window(
    hs_window: Option<&HsWindowVM>,
    now: i64,
) -> Option<&HsWindowVM> {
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
