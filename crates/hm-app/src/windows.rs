//! 主窗 / 全屏悬浮层 / 独立面板的创建与几何（`mainWindows.ts` + `windowBounds.ts`）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `mainWindows.createMainWindow` | 主窗由 `tauri.conf.json` 的 `app.windows[0]` 声明，本模块只接线（[`attach_main_window`]） |
//! | `mainWindows.createOverlayWindow` | [`create_overlay_window`] |
//! | `mainWindows.createExtraPanelWindow` | [`create_extra_panel_window`] |
//! | `mainWindows.syncExtraWindows` / `destroyExtraWindows` | [`sync_extra_windows`] / [`destroy_extra_windows`] |
//! | `mainWindows.refitExtraWindowsToDisplays` | [`refit_extra_windows_to_displays`] |
//! | `mainShell.showMainWindow` | [`show_main_window`] |
//! | `windowBounds.fitBoundsToWorkArea` / `resolveExtraPanelBounds` / … | 本模块同名 snake_case 纯函数 |
//! | `hardenWindow`（拒新窗 / 拒导航 / 拒 webview） | **不需要**：Tauri 的 webview 没有 `window.open` 到新 `BrowserWindow` 的路径，导航由 CSP + `app.security` 管 |
//!
//! # 与 Electron 的两处差异（待真机复验）
//!
//! 1. **工作区**：Electron 的 `screen.getPrimaryDisplay().workArea` 会扣掉任务栏；
//!    Tauri 的 [`tauri::window::Monitor::work_area`] 同样给工作区，但在 Linux/X11 上
//!    某些 WM 会返回整屏。悬浮层跟窗成功时用的是炉石客户区，回落路径才吃这个值。
//! 2. **置顶层级**：Electron 有 `screen-saver` 档，Tauri 只有布尔量（见
//!    [`hm_domain::policy::OVERLAY_ALWAYS_ON_TOP`]）。独占全屏下两者都画不上去（O4）。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use hm_core::types::DipRect;
use hm_domain::labels::{MAIN_LABEL, OVERLAY_LABEL};
use serde_json::{json, Value};
use tauri::{AppHandle, LogicalSize, Manager as _, PhysicalPosition, WebviewUrl, WebviewWindow};

use crate::context::AppContext;
use crate::logging::ResultExt as _;
use hm_domain::policy::{DisplaySig, ExtraPanel, MonitorArea, EXTRA_PANELS};

#[cfg(any(windows, test))]
mod unresponsive;

#[cfg(windows)]
mod main_rebuild;

/// 建窗 / 任务栏闪烁的失败原因（TD-12）。`Display` 只进日志（与改造前的错误串同文），
/// 设置副作用在 `ipc::core` 里只记步骤名进 `applyErrors`。
#[derive(Debug, thiserror::Error)]
pub enum WindowError {
    #[error("主窗不存在")]
    MainMissing,
    #[error("主窗配置不存在")]
    MainConfigMissing,
    #[error("上下文未装配")]
    NoContext,
    #[error("{0}")]
    Tauri(#[from] tauri::Error),
}

/// 取窗口句柄的小函数已搬到 [`crate::window_handles`]（WP-2C W3 / P3-2a，切法 B2），调用方已直引（W3 收尾）；
/// 这里只是本模块自用的 `use`。
use crate::window_handles::{main_window, overlay_window, raise_main_window};

/// 悬浮层 / 独立面板加载的页面，**相对 `build.frontendDist`**。
///
/// 前端产物布局（`scripts/stage-tauri-frontend.mjs` / `xtask stage-tauri`）：hm-ui（WASM）的主窗页 `index.html` 与
/// 悬浮层页 `overlay.html` 都装配在 `dist/tauri` 根（悬浮层包 `hm-ui-overlay.js` / `_bg.wasm` 同在根下，悬浮层页过
/// `stageHtml` / `stage_html`、CSP 与 `tauri.conf.json` 逐字相同）。主窗页由 `tauri.conf.json` 的 `app.windows[0].url`
/// 决定（只能是 `index.html`；r15 删掉 TS 主窗，回退需 revert 删除提交，见 `docs/rust/02-装配现状与出包.md` §7.3），本模块
/// 不写主窗 URL——托盘 / 单实例 / 深链 / 渲染进程崩溃后的 `reload()` 都按 label [`MAIN_LABEL`] 找窗、不导航。
/// 悬浮层与独立面板是运行期建的窗口，路径只能写在这里（建窗 URL 由私有函数 `overlay_window_path` 拼）——改前端布局要跟着改这一行。
///
/// r15（U1 一步到位）：悬浮层与 4 扇独立面板恒载 hm-ui 悬浮层页。r14 的悬浮层引擎试用开关（隐藏设置键、
/// 选页函数与资源表探测）连同 TS 悬浮层 `renderer/overlay.html` 一并删除，运行期没有回退——回退 = 装回删除前的
/// 安装包，或逆序 revert 删除提交（`docs/rust/02-装配现状与出包.md` §7.3）。
pub const OVERLAY_PAGE: &str = "overlay.html";

/// 悬浮层 / 面板窗的建窗 URL（相对 frontendDist）：全屏悬浮层（`panel = None`）载 [`OVERLAY_PAGE`]，面板再拼
/// `?panel=…`（[`ExtraPanel::search`]）。建窗时不读设置、不探资源表——两个建窗函数只经它取 URL。
fn overlay_window_path(panel: Option<ExtraPanel>) -> String {
    match panel {
        None => OVERLAY_PAGE.to_owned(),
        Some(panel) => format!("{OVERLAY_PAGE}?{}", panel.search()),
    }
}

/// 独立面板最小尺寸（TS `EXTRA_WIN_MIN_*`）。
pub const EXTRA_WIN_MIN_WIDTH: f64 = 240.0;
pub const EXTRA_WIN_MIN_HEIGHT: f64 = 300.0;
/// 设置里未存宽高时的缺省尺寸。
const EXTRA_PANEL_DEFAULT_WIDTH: f64 = 300.0;
const EXTRA_PANEL_DEFAULT_HEIGHT: f64 = 600.0;
/// 面板 move / resize 后的落盘防抖（TS `EXTRA_PANEL_BOUNDS_SAVE_MS`）。
pub const EXTRA_PANEL_BOUNDS_SAVE_MS: u64 = 500;

/// `FlashWindowEx` 的入参规划结果。
///
/// 唯一的生产调用点在下面 `set_main_taskbar_flashing` 的 `#[cfg(windows)]` 实现里，
/// 非 Windows 目标只有 `#[cfg(test)]` 的断言用它：按 `cfg(any(windows, test))` 只在这两处编译，
/// 不靠 `#[allow(dead_code)]` 压告警（IR-G2-04-r1：工作区已开 `clippy::allow_attributes`）。
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TaskbarFlashSpec {
    flags: u32,
    count: u32,
}

/// `FlashWindowEx` 参数规划：开始时闪标题栏与任务栏，直到窗口回到前台；停止时复原。
///
/// 同上：非 Windows 目标的 lib 里没有调用点，只在 Windows 与测试构建里编译。
#[cfg(any(windows, test))]
fn taskbar_flash_spec(flashing: bool) -> TaskbarFlashSpec {
    if flashing {
        TaskbarFlashSpec {
            // FLASHW_ALL | FLASHW_TIMERNOFG
            flags: 0x0000_0003 | 0x0000_000C,
            count: u32::MAX,
        }
    } else {
        TaskbarFlashSpec { flags: 0, count: 0 }
    }
}

/* ─────────────────────────── 几何纯函数 ─────────────────────────── */

/// 把请求宽高夹进工作区，并保证窗口左上角仍落在工作区内（TS `fitBoundsToWorkArea`）。
#[must_use]
pub fn fit_bounds_to_work_area(
    x: f64,
    y: f64,
    requested_width: f64,
    requested_height: f64,
    wa: &DipRect,
    min_width: f64,
    min_height: f64,
) -> DipRect {
    let width = requested_width.max(min_width).min(wa.width.max(0.0));
    let height = requested_height.max(min_height).min(wa.height.max(0.0));
    DipRect {
        x: x.min(wa.x + wa.width - width).max(wa.x),
        y: y.min(wa.y + wa.height - height).max(wa.y),
        width,
        height,
    }
}

/// 设置里存的面板 bounds（`{x,y,w,h}`）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SavedBounds {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl SavedBounds {
    /// 从设置值读；缺字段按哨兵 `-1` 处理。
    #[must_use]
    pub fn from_value(v: Option<&Value>) -> Self {
        let n = |k: &str, d: f64| {
            v.and_then(|o| o.get(k))
                .and_then(Value::as_f64)
                .unwrap_or(d)
        };
        SavedBounds {
            x: n("x", -1.0),
            y: n("y", -1.0),
            w: n("w", -1.0),
            h: n("h", -1.0),
        }
    }

    /// 写回设置的形状（TS `extraPanelBoundsPatch`）。
    #[must_use]
    pub fn to_value(self) -> Value {
        json!({ "x": self.x, "y": self.y, "w": self.w, "h": self.h })
    }

    /// `x=y=-1` 的「还没摆过」哨兵（TS `extraPanelSavedIsSentinel`）。
    #[must_use]
    pub fn is_sentinel(self) -> bool {
        self.x == -1.0 && self.y == -1.0
    }
}

/// TS `extraPanelRequestedSize`。
#[must_use]
pub fn extra_panel_requested_size(saved: SavedBounds) -> (f64, f64) {
    (
        if saved.w > 0.0 {
            saved.w
        } else {
            EXTRA_PANEL_DEFAULT_WIDTH
        }
        .max(EXTRA_WIN_MIN_WIDTH),
        if saved.h > 0.0 {
            saved.h
        } else {
            EXTRA_PANEL_DEFAULT_HEIGHT
        }
        .max(EXTRA_WIN_MIN_HEIGHT),
    )
}

/// 独立面板 bounds（TS `resolveExtraPanelBounds`）：
/// 哨兵时在给定工作区居中并加横向偏移；否则夹进该工作区。
#[must_use]
pub fn resolve_extra_panel_bounds(
    saved: SavedBounds,
    offset_x: f64,
    work_area: &DipRect,
) -> DipRect {
    let (rw, rh) = extra_panel_requested_size(saved);
    if !saved.is_sentinel() {
        return fit_bounds_to_work_area(
            saved.x,
            saved.y,
            rw,
            rh,
            work_area,
            EXTRA_WIN_MIN_WIDTH,
            EXTRA_WIN_MIN_HEIGHT,
        );
    }
    let fitted = fit_bounds_to_work_area(
        work_area.x,
        work_area.y,
        rw,
        rh,
        work_area,
        EXTRA_WIN_MIN_WIDTH,
        EXTRA_WIN_MIN_HEIGHT,
    );
    let x = work_area.x + ((work_area.width - fitted.width) / 2.0).floor() + offset_x;
    let y = work_area.y + ((work_area.height - fitted.height) / 2.0).floor();
    fit_bounds_to_work_area(
        x,
        y,
        fitted.width,
        fitted.height,
        work_area,
        EXTRA_WIN_MIN_WIDTH,
        EXTRA_WIN_MIN_HEIGHT,
    )
}

/// 面板该按哪块工作区夹（A2-03，TS `resolveExtraBounds`）：哨兵（还没摆过）按主屏居中；
/// 否则按存下的矩形找它所在的显示器（[`hm_domain::policy::display_matching`]），读不到显示器才回落主屏。
///
/// 旧实现一律按主屏夹：副屏上的面板每次启动 / 每次显示器变化（CR-54）都被拽回主屏右缘。
#[must_use]
pub fn resolve_extra_panel_bounds_on_displays(
    saved: SavedBounds,
    offset_x: f64,
    monitors: &[MonitorArea],
    primary: &DipRect,
) -> DipRect {
    let work = if saved.is_sentinel() {
        primary
    } else {
        let (w, h) = extra_panel_requested_size(saved);
        let rect = DipRect {
            x: saved.x,
            y: saved.y,
            width: w,
            height: h,
        };
        hm_domain::policy::display_matching(&rect, monitors).map_or(primary, |i| &monitors[i].work)
    };
    resolve_extra_panel_bounds(saved, offset_x, work)
}

/// 面板左上角的**物理**像素（IR2-J-05），与逻辑 `x / y / w / h` 一起落在 `extraWin*Bounds` 里
/// （`px` / `py`；TS 版不认识这两项，照旧只读逻辑四项）。
///
/// 为什么要存：逻辑坐标 = 物理 / **面板所在屏**的缩放，混合 DPI（低 DPI 主屏 + 高 DPI 副屏）下
/// 副屏左段的逻辑坐标同时落在主屏的逻辑矩形里，重启时选屏（`display_matching` 与 tao 建窗）都取
/// 枚举靠前的主屏，面板被搬到主屏、正压在炉石上。物理像素没有这种歧义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysAnchor {
    pub x: i32,
    pub y: i32,
}

impl PhysAnchor {
    /// 从设置值读：`px` / `py` 都在且是有限数才算；缺任一项 = 旧形状（按逻辑坐标走旧路径）。
    #[must_use]
    pub fn from_value(v: Option<&Value>) -> Option<Self> {
        let n = |k: &str| -> Option<f64> { v?.get(k)?.as_f64().filter(|n| n.is_finite()) };
        Some(PhysAnchor {
            x: px_of(n("px")?),
            y: px_of(n("py")?),
        })
    }
}

/// 物理像素取整（设置里的值已由净化层限在 ±1e9 内；`as` 在越界时饱和，不会回绕）。
fn px_of(v: f64) -> i32 {
    v.round() as i32
}

/// 面板几何的落盘形状：逻辑四项（TS `extraPanelBoundsPatch` 同形）+ 物理左上角（IR2-J-05）。
#[must_use]
pub fn panel_bounds_value(b: SavedBounds, anchor: Option<PhysAnchor>) -> Value {
    let mut v = b.to_value();
    if let Some(a) = anchor {
        v["px"] = json!(a.x);
        v["py"] = json!(a.y);
    }
    v
}

/// 面板按物理像素该落在哪（IR2-J-05）。
#[derive(Debug, Clone, PartialEq)]
pub struct PanelTarget {
    /// 夹进所在屏工作区之后的物理左上角
    pub anchor: PhysAnchor,
    /// 同一位置按所在屏缩放换成的逻辑矩形（建窗器与 `set_size` 用）
    pub logical: DipRect,
    /// 所在屏在显示器列表里的下标
    pub display: usize,
}

/// 物理左上角落在哪块屏：按「假设就在这块屏上」的物理外框（逻辑尺寸 × 该屏缩放）与该屏重叠面积
/// 取大者；都不重叠（屏被拔掉 / 坐标漂出去）取空隙最近的；同分取枚举靠前的。
fn physical_display_matching(
    anchor: PhysAnchor,
    w: f64,
    h: f64,
    displays: &[DisplaySig],
) -> Option<usize> {
    let rect_on = |d: &DisplaySig| DipRect {
        x: f64::from(anchor.x),
        y: f64::from(anchor.y),
        width: w * d.scale(),
        height: h * d.scale(),
    };
    let mut best: Option<(usize, f64)> = None;
    for (i, d) in displays.iter().enumerate() {
        let area = hm_domain::policy::overlap_area(&rect_on(d), &d.physical_bounds());
        if area > 0.0 && best.is_none_or(|(_, a)| area > a) {
            best = Some((i, area));
        }
    }
    if let Some((i, _)) = best {
        return Some(i);
    }
    displays
        .iter()
        .enumerate()
        .map(|(i, d)| {
            (
                i,
                hm_domain::policy::gap_distance_sq(&rect_on(d), &d.physical_bounds()),
            )
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// 面板按物理左上角复位（IR2-J-05）：找所在屏 → 按该屏缩放换成逻辑坐标、夹进该屏工作区 →
/// 换回物理。没有显示器时 `None`（调用方走旧路径）。
#[must_use]
pub fn physical_panel_target(
    saved: SavedBounds,
    anchor: PhysAnchor,
    displays: &[DisplaySig],
) -> Option<PanelTarget> {
    let (rw, rh) = extra_panel_requested_size(saved);
    let display = physical_display_matching(anchor, rw, rh, displays)?;
    let d = &displays[display];
    let scale = d.scale();
    let logical = fit_bounds_to_work_area(
        f64::from(anchor.x) / scale,
        f64::from(anchor.y) / scale,
        rw,
        rh,
        &d.monitor_area().work,
        EXTRA_WIN_MIN_WIDTH,
        EXTRA_WIN_MIN_HEIGHT,
    );
    Some(PanelTarget {
        anchor: PhysAnchor {
            x: px_of(logical.x * scale),
            y: px_of(logical.y * scale),
        },
        logical,
        display,
    })
}

/// tao 建窗时会把逻辑位置放到哪块屏（`tao 0.35.3` `platform_impl/windows/window.rs` 的
/// `create_window`）：按枚举顺序找第一块「逻辑坐标 × 该屏缩放（取整）落在该屏物理外框内（含边）」
/// 的屏；都不满足时 tao 用主屏 + 系统默认位置（`None`）。忽略 tao 对带阴影窗口左缘的边框补偿。
#[must_use]
pub fn tao_creation_display(x: f64, y: f64, displays: &[DisplaySig]) -> Option<usize> {
    displays.iter().position(|d| {
        let s = d.scale();
        let (px, py) = ((x * s).round(), (y * s).round());
        let b = d.physical_bounds();
        b.x <= px && px <= b.x + b.width && b.y <= py && py <= b.y + b.height
    })
}

/// 独立面板的建窗位置（IR2-J-05）。
#[derive(Debug, Clone, PartialEq)]
pub struct PanelPlacement {
    /// 交给建窗器的逻辑矩形
    pub logical: DipRect,
    /// 建窗后还要按物理像素摆一次的左上角：tao 按逻辑坐标挑中的屏不是面板保存时那块屏
    /// （混合 DPI 下逻辑坐标同时落在两块屏里）时才有
    pub physical_fix: Option<PhysAnchor>,
}

/// 面板建窗位置（IR2-J-05 + A2-03）：有物理左上角就按物理像素复位到保存时那块屏
/// （[`physical_panel_target`]），并预判 tao 会不会挑错屏（[`tao_creation_display`]）；
/// 哨兵走 [`resolve_extra_panel_bounds_on_displays`]。
///
/// 写几何时恒带物理左上角；只有逻辑四项的是旧版本写的，混合 DPI 下分不清落在哪块屏，按哨兵默认落位
/// （尺寸照留）。读不到显示器时本来就没有物理路径，仍按逻辑坐标夹进主屏。
#[must_use]
pub fn resolve_extra_panel_placement(
    saved: SavedBounds,
    anchor: Option<PhysAnchor>,
    offset_x: f64,
    displays: &[DisplaySig],
    primary: &DipRect,
) -> PanelPlacement {
    let saved = if anchor.is_none() && !displays.is_empty() {
        SavedBounds {
            x: -1.0,
            y: -1.0,
            ..saved
        }
    } else {
        saved
    };
    if !saved.is_sentinel() {
        if let Some(t) = anchor.and_then(|a| physical_panel_target(saved, a, displays)) {
            let tao_pick = tao_creation_display(t.logical.x, t.logical.y, displays);
            return PanelPlacement {
                logical: t.logical,
                physical_fix: (tao_pick != Some(t.display)).then_some(t.anchor),
            };
        }
    }
    let areas: Vec<MonitorArea> = displays.iter().map(DisplaySig::monitor_area).collect();
    PanelPlacement {
        logical: resolve_extra_panel_bounds_on_displays(saved, offset_x, &areas, primary),
        physical_fix: None,
    }
}

/* ─────────────────────────── 主窗几何（外审 UI2） ─────────────────────────── */

/// 主窗几何的设置键（隐藏键）：逻辑 `x / y / w / h`（`w / h` 是内尺寸）+ 外框左上角物理像素 `px / py`
/// + 记下时的显示器布局指纹 `sig`（[`display_fingerprint`]）。
pub const MAIN_BOUNDS_KEY: &str = "mainWinBounds";
/// 主窗出厂内尺寸（与 `tauri.conf.json` 的 `width / height` 一致）。
pub const MAIN_WIN_DEFAULT_WIDTH: f64 = 1000.0;
pub const MAIN_WIN_DEFAULT_HEIGHT: f64 = 700.0;
/// 主窗最小内尺寸（与 `tauri.conf.json` 的 `minWidth / minHeight` 一致）。minHeight 600 → 520（外审 UI2）：
/// 1366×768@125% 的工作区约 574 逻辑像素高，扣掉标题栏后内高只剩约 535，600 的下限让窗口怎么夹都伸出工作区。
/// 这是放得下时的值；更小的屏（1366×768@150% / 竖屏副屏等）上运行期按所在屏工作区下调（审阅 A09，
/// [`main_effective_min_inner`]）。
pub const MAIN_WIN_MIN_WIDTH: f64 = 820.0;
pub const MAIN_WIN_MIN_HEIGHT: f64 = 520.0;
/// 读不到窗口外框时估的非客户区（逻辑像素：左右边框合计、标题栏 + 上下边框合计）。
pub const MAIN_WIN_FRAME_FALLBACK: (f64, f64) = (16.0, 39.0);
/// 主窗最小内尺寸的设计下限（审阅 A09）：小屏高 DPI / 竖屏副屏上 820×520 加外框放不进工作区时，最小尺寸按
/// [`main_effective_min_inner`] 往下让，设计上让到 480×280 为止（窄窗布局的目标尺寸）；工作区连这都放不下时
/// 以实际可用客户区为准——外框永不越出工作区，宁可布局挤，也不让系统把窗顶出屏幕。
pub const MAIN_WIN_MIN_FLOOR_WIDTH: f64 = 480.0;
pub const MAIN_WIN_MIN_FLOOR_HEIGHT: f64 = 280.0;
/// 工作区扣掉外框后不足 1 逻辑像素（读数坏了 / WM 报 0）时给系统的最小内尺寸：小正值，等于不设下限。
pub const MAIN_WIN_MIN_DEGENERATE: f64 = 1.0;
/// 主窗 Moved / Resized / ScaleFactorChanged 之后静止满这么久才按所在屏重算最小尺寸（审阅 A09；拖窗时
/// Moved 连发，与面板几何落盘同一个节拍 [`EXTRA_PANEL_BOUNDS_SAVE_MS`]）。
pub const MAIN_MIN_SIZE_REFIT_MS: u64 = EXTRA_PANEL_BOUNDS_SAVE_MS;

/// 主窗在某块屏上的有效最小内尺寸（审阅 A09，纯函数）：`work` 是该屏工作区（逻辑），`frame` 是非客户区
/// （逻辑，主窗外框减内尺寸量出的，量不到用 [`MAIN_WIN_FRAME_FALLBACK`]）。
///
/// 可用客户区 `avail = work − frame`（逐轴向下取整）；最小尺寸取 `clamp(avail, 480×280, 820×520)` 再以 `avail`
/// 封顶。大屏上就是 [`MAIN_WIN_MIN_WIDTH`] × [`MAIN_WIN_MIN_HEIGHT`]；工作区放不下 820×520 时以 `avail` 为准，
/// 「最小内尺寸 + 外框」恒不超过工作区，系统不会再按 minSize 把窗顶出去。某轴 `avail` 不足 1（退化读数）时
/// 该轴给 [`MAIN_WIN_MIN_DEGENERATE`] 并记 warn。
#[must_use]
pub fn main_effective_min_inner(work: &DipRect, frame: (f64, f64)) -> (f64, f64) {
    let axis = |what: &str, extent: f64, frame: f64, floor: f64, design: f64| {
        let avail = (extent - frame).floor();
        if avail.is_nan() || avail < 1.0 {
            tracing::warn!(
                "[windows] 主窗最小{what}：工作区 {extent} 扣掉外框 {frame} 后没有可用客户区，按 {MAIN_WIN_MIN_DEGENERATE} 处理"
            );
            return MAIN_WIN_MIN_DEGENERATE;
        }
        avail.clamp(floor, design).min(avail)
    };
    (
        axis(
            "宽",
            work.width,
            frame.0,
            MAIN_WIN_MIN_FLOOR_WIDTH,
            MAIN_WIN_MIN_WIDTH,
        ),
        axis(
            "高",
            work.height,
            frame.1,
            MAIN_WIN_MIN_FLOOR_HEIGHT,
            MAIN_WIN_MIN_HEIGHT,
        ),
    )
}

/// 显示器布局指纹（外审 UI2）：各屏物理位置 / 尺寸 / 缩放按枚举顺序做 FNV-1a 64，16 位十六进制。
/// 不含工作区：任务栏挪动 / 自动隐藏只影响夹取，不该让主窗回到居中。没有显示器给空串（永不匹配）。
#[must_use]
pub fn display_fingerprint(displays: &[DisplaySig]) -> String {
    if displays.is_empty() {
        return String::new();
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for d in displays {
        feed(&d.x.to_le_bytes());
        feed(&d.y.to_le_bytes());
        feed(&d.width.to_le_bytes());
        feed(&d.height.to_le_bytes());
        feed(&d.scale_bits.to_le_bytes());
    }
    format!("{h:016x}")
}

/// 主窗几何的落盘形状：面板同形（逻辑四项 + 物理左上角，[`panel_bounds_value`]）再加布局指纹 `sig`。
#[must_use]
pub fn main_bounds_value(b: SavedBounds, anchor: PhysAnchor, sig: &str) -> Value {
    let mut v = panel_bounds_value(b, Some(anchor));
    if !sig.is_empty() {
        v["sig"] = json!(sig);
    }
    v
}

/// 主窗启动时摆在哪（外审 UI2）。`min` 是目标屏上的有效最小内尺寸（逻辑，[`main_effective_min_inner`]，
/// 审阅 A09），调用方先 `set_min_size(min)` 再设尺寸 / 位置。
#[derive(Debug, Clone, PartialEq)]
pub enum MainPlacement {
    /// 在主屏工作区居中；内尺寸已按主屏工作区夹过
    Center {
        width: f64,
        height: f64,
        min: (f64, f64),
    },
    /// 复位到上次的位置：夹进所在屏工作区后的外框左上角（物理像素）+ 内尺寸（逻辑）
    At {
        anchor: PhysAnchor,
        width: f64,
        height: f64,
        min: (f64, f64),
    },
}

impl MainPlacement {
    /// 目标屏上的有效最小内尺寸（逻辑）。
    #[must_use]
    pub fn min(&self) -> (f64, f64) {
        match *self {
            MainPlacement::Center { min, .. } | MainPlacement::At { min, .. } => min,
        }
    }
}

/// 主窗该摆在哪（外审 UI2，纯函数）。上次记过、指纹与当前显示器布局一致时：按外框左上角的物理像素找回所在屏
/// （混合 DPI 下不按逻辑坐标猜，同面板 IR2-J-05），把「内尺寸 + 非客户区 `frame`」的外框夹进该屏工作区。
/// 没记过（哨兵）/ 布局变了 / 读不到显示器：按主屏工作区夹取尺寸后居中。尺寸下限是目标屏上的
/// [`main_effective_min_inner`]（审阅 A09：大屏 820×520，放不下时按工作区往下让），所以「内尺寸 + 外框」恒在
/// 工作区内、内尺寸不低于带出的 `min`；调用方把同一个 `min` 设给系统，系统不会再把窗顶回 820×520 伸出工作区。
#[must_use]
pub fn resolve_main_window_placement(
    saved: SavedBounds,
    anchor: Option<PhysAnchor>,
    saved_sig: Option<&str>,
    displays: &[DisplaySig],
    primary: &DipRect,
    frame: (f64, f64),
) -> MainPlacement {
    let (fw, fh) = frame;
    let rw = if saved.w > 0.0 {
        saved.w
    } else {
        MAIN_WIN_DEFAULT_WIDTH
    };
    let rh = if saved.h > 0.0 {
        saved.h
    } else {
        MAIN_WIN_DEFAULT_HEIGHT
    };
    let (ow, oh) = (rw + fw, rh + fh);
    // 审阅 A09：外框下限 = 目标屏上的有效最小内尺寸 + 外框，恒不超过该屏工作区
    let outer_min = |min: (f64, f64)| (min.0 + fw, min.1 + fh);
    let same_layout = saved_sig.is_some_and(|s| s == display_fingerprint(displays));
    if let (false, true, Some(a)) = (saved.is_sentinel(), same_layout, anchor) {
        if let Some(i) = physical_display_matching(a, ow, oh, displays) {
            let d = &displays[i];
            let scale = d.scale();
            let work = d.monitor_area().work;
            let min = main_effective_min_inner(&work, frame);
            let (min_w, min_h) = outer_min(min);
            let fit = fit_bounds_to_work_area(
                f64::from(a.x) / scale,
                f64::from(a.y) / scale,
                ow,
                oh,
                &work,
                min_w,
                min_h,
            );
            return MainPlacement::At {
                anchor: PhysAnchor {
                    x: px_of(fit.x * scale),
                    y: px_of(fit.y * scale),
                },
                width: (fit.width - fw).max(0.0),
                height: (fit.height - fh).max(0.0),
                min,
            };
        }
    }
    let min = main_effective_min_inner(primary, frame);
    let (min_w, min_h) = outer_min(min);
    let fit = fit_bounds_to_work_area(primary.x, primary.y, ow, oh, primary, min_w, min_h);
    MainPlacement::Center {
        width: (fit.width - fw).max(0.0),
        height: (fit.height - fh).max(0.0),
        min,
    }
}

/* ─────────────────────────── 窗口操作 ─────────────────────────── */

/// 一台显示器的物理几何 → 逻辑（按该屏自己的缩放，见 [`MonitorArea`]）。
fn monitor_area(m: &tauri::window::Monitor) -> MonitorArea {
    let scale = m.scale_factor();
    let dip = |x: i32, y: i32, w: u32, h: u32| DipRect {
        x: f64::from(x) / scale,
        y: f64::from(y) / scale,
        width: f64::from(w) / scale,
        height: f64::from(h) / scale,
    };
    let wa = m.work_area();
    MonitorArea {
        bounds: dip(
            m.position().x,
            m.position().y,
            m.size().width,
            m.size().height,
        ),
        work: dip(wa.position.x, wa.position.y, wa.size.width, wa.size.height),
    }
}

/// 主显示器工作区（DIP）。取不到时给一个保守的 1280×720 —— 宁可窗口小一点，
/// 也不要因为读不到显示器信息把悬浮层建成 0×0。
#[must_use]
pub fn primary_work_area(app: &AppHandle) -> DipRect {
    let fallback = DipRect {
        x: 0.0,
        y: 0.0,
        width: 1280.0,
        height: 720.0,
    };
    let Some(win) = app.get_webview_window(MAIN_LABEL) else {
        return fallback;
    };
    match win.primary_monitor() {
        Ok(Some(m)) => monitor_area(&m).work,
        _ => fallback,
    }
}

/// 开始或停止主窗任务栏闪烁。非 Windows 是安全 no-op，不因占位实现 panic。
#[cfg(windows)]
pub fn set_main_taskbar_flashing(app: &AppHandle, flashing: bool) -> Result<(), WindowError> {
    let window = main_window(app).ok_or(WindowError::MainMissing)?;
    let hwnd = window.hwnd()?;
    flash_hwnd(hwnd.0 as windows_sys::Win32::Foundation::HWND, flashing);
    Ok(())
}

#[cfg(not(windows))]
pub fn set_main_taskbar_flashing(app: &AppHandle, flashing: bool) -> Result<(), WindowError> {
    let _ = (app, flashing);
    Ok(())
}

/// 让任意顶层窗口（按句柄）的任务栏按钮闪烁（IR2-D-03：主窗收进托盘时改闪炉石窗口）。
/// 句柄可能已失效（炉石刚退出）：`FlashWindowEx` 对无效句柄只是失败，不影响本进程。
#[cfg(windows)]
pub fn flash_window_handle(hwnd: isize, flashing: bool) {
    flash_hwnd(hwnd as windows_sys::Win32::Foundation::HWND, flashing);
}

#[cfg(not(windows))]
pub fn flash_window_handle(hwnd: isize, flashing: bool) {
    let _ = (hwnd, flashing);
}

/// `FlashWindowEx` 本体：开始时闪标题栏与任务栏直到窗口回到前台，停止时复原（[`taskbar_flash_spec`]）。
#[cfg(windows)]
fn flash_hwnd(hwnd: windows_sys::Win32::Foundation::HWND, flashing: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FlashWindowEx, FLASHWINFO};

    let spec = taskbar_flash_spec(flashing);
    let info = FLASHWINFO {
        cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
        hwnd,
        dwFlags: spec.flags,
        uCount: spec.count,
        dwTimeout: 0,
    };
    // SAFETY:
    // - hwnd 是按值传入的窗口句柄（本进程主窗，或跟窗线程记下的炉石窗口）；句柄失效时
    //   FlashWindowEx 只返回失败，不解引用调用方内存；
    // - info 在调用期间有效，cbSize 是当前结构大小；
    // - FlashWindowEx 不持有传入指针。其 BOOL 返回值表示调用前窗口是否活跃，不是错误码。
    unsafe {
        let _ = FlashWindowEx(&info);
    }
}

/// 主窗原生标题栏「上一次设了什么」（UI5）：按设置修订号认新旧——两条推帧路径（去抖广播 / 主播模式立即推）
/// 并发时，读到旧设置的那一路后到也不覆盖新的；明暗没变不碰窗口。
#[derive(Debug, Default)]
pub(crate) struct TitleThemeGate {
    /// （设置修订号，设下去的明暗）；`None` = 还没设过
    applied: Option<(u64, Option<tauri::Theme>)>,
}

impl TitleThemeGate {
    /// 设置修订号 `rev` 那一帧想要 `wanted`：要不要真去设。比上次设的还旧 → 不设；与上次相同 → 只记修订号。
    pub(crate) fn admit(&mut self, rev: u64, wanted: Option<tauri::Theme>) -> bool {
        match self.applied {
            Some((last_rev, _)) if rev < last_rev => false,
            Some((_, last)) if last == wanted => {
                self.applied = Some((rev, wanted));
                false
            }
            _ => true,
        }
    }

    /// 设成功了才记（失败下一帧重试）。
    pub(crate) fn note_applied(&mut self, rev: u64, wanted: Option<tauri::Theme>) {
        self.applied = Some((rev, wanted));
    }
}

/// 主窗只有一扇（`tauri.conf.json` 声明、不重建），记账跟着进程走。叶子锁：持锁期间只调 `set_theme`（跨线程是投递）。
static MAIN_TITLE_THEME: Mutex<TitleThemeGate> = Mutex::new(TitleThemeGate { applied: None });

/// 主窗原生标题栏跟皮肤的有效基底走（UI5）：深 / 浅钉死，跟随系统传 `None`（判定见
/// [`crate::skin_vm::title_bar_theme`]）。每次推帧之后调（[`crate::bus::flush_now`]）：设置分片与皮肤分片都按
/// 修订号记忆化，这里只是查两个字段，明暗没变不碰窗口——换皮肤 / 选预设 / 导入哪条路改的皮肤都会走到。
/// 独立面板与悬浮层是无边框窗，不设。
///
/// 要取 `Ctx` 锁：**不得在 [`AppContext::with`] 闭包里调**。
pub fn sync_main_title_theme(app: &AppHandle, ctx: &AppContext) {
    let Some(win) = main_window(app) else {
        return;
    };
    let (rev, settings) = ctx.settings_shard();
    let wanted = crate::skin_vm::title_bar_theme(&ctx.skin_shards().shard(rev, &settings).value);
    let mut gate = crate::supervise::lock_recover(&MAIN_TITLE_THEME).0;
    if !gate.admit(rev, wanted) {
        return;
    }
    match win.set_theme(wanted) {
        Ok(()) => {
            gate.note_applied(rev, wanted);
            tracing::info!("[windows] 主窗标题栏明暗：{wanted:?}（None = 跟随系统）");
        }
        Err(e) => tracing::warn!("[windows] 主窗标题栏明暗设置失败：{e}"),
    }
}

/// 把主窗拉到前台（TS `showMainWindow`）。
///
/// 显示之后补 TS `mainWin.on('show')` 的那两步（A2-12）：开着剪贴板监听就立即扫一次，
/// 并按新的可见性重算轮询节拍。放进阻塞池——本函数多在主线程上被调（托盘 / 单实例 / 启动），
/// 读剪贴板可能要等别的进程放手，而 [`crate::clipboard::sync_clipboard_watch`] 问可见性时
/// 要主线程回包。
pub fn show_main_window(app: &AppHandle) {
    show_main_window_steps(&TauriMainWindowShow { app });
}

/// [`show_main_window`] 的执行面（A10：替掉钉函数体的源码锁）。生产接 [`TauriMainWindowShow`]，
/// 测试接记录型替身。
pub(crate) trait MainWindowShowEffects {
    /// 取消最小化、显示、聚焦；主窗不存在返回 `false`。
    fn raise(&self) -> bool;
    /// 显示之后补扫剪贴板、重算轮询节拍（交阻塞池，A2-12）。
    fn after_shown(&self);
}

/// [`show_main_window`] 的可测主体：主窗确实显示了才补 `mainWin.on('show')` 那两步。
pub(crate) fn show_main_window_steps(fx: &impl MainWindowShowEffects) {
    if fx.raise() {
        fx.after_shown();
    }
}

/// 生产的 [`MainWindowShowEffects`]。
struct TauriMainWindowShow<'a> {
    app: &'a AppHandle,
}

impl MainWindowShowEffects for TauriMainWindowShow<'_> {
    fn raise(&self) -> bool {
        raise_main_window(self.app)
    }

    fn after_shown(&self) {
        let handle = self.app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            crate::clipboard::on_main_window_shown(&handle);
        });
    }
}

/// 关窗被拦成「藏进托盘」时推给主窗的事件（IR2-G-13）。无载荷；是否提示、只提示一次由渲染层决定
/// （主窗下次露面时 toast「HearthMate 仍在托盘运行…」）。此前第一次关窗与之后每次一样静默隐藏，
/// 托盘图标在 Windows 默认收进溢出区，新用户以为已经退出，悬浮层与内存读取却仍在运行。
pub const MAIN_HIDDEN_TO_TRAY_EVENT: &str = hm_contract::ipc::events::MAIN_HIDDEN_TO_TRAY;

/// 主窗接线（TS `createMainWindow` 里挂的那些事件）。
///
/// 窗口本体由 `tauri.conf.json` 声明（`app.windows[]` 由前端布局决定，`url` 不动），
/// 这里只补：关窗改隐藏、显隐时同步剪贴板轮询、聚焦时停闪、挪屏 / 改缩放后重算最小尺寸（审阅 A09）。
pub fn attach_main_window(app: &AppHandle) {
    let Some(win) = main_window(app) else {
        tracing::error!("[windows] 主窗不存在，tauri.conf.json 的 app.windows 被改坏了？");
        return;
    };
    // WebView2 渲染进程挂了之后的恢复（IR2-D-01）：主窗 reload
    attach_process_failed_watch(&win);
    let handle = app.clone();
    // 窗口事件在事件循环主线程上派发：经 guard_main 兜住 panic（IR2-J-10）
    win.on_window_event(move |event| {
        crate::supervise::guard_main("主窗窗口事件", || {
            match main_window_event_plan(event) {
                MainWindowEventPlan::CloseRequested(api) => {
                    // 外审 UI2：关窗（藏进托盘或真关）前记下主窗几何；真关时随退出清理落盘
                    if record_main_bounds(&handle) {
                        crate::bus::schedule_settings_flush(&handle);
                    }
                    let Some(ctx) = handle.try_state::<AppContext>() else {
                        return;
                    };
                    let minimize = ctx.read_settings(|c| c.settings.flag("minimizeToTray"));
                    let hide = ctx.with(|c| {
                        hm_domain::policy::main_window_close_should_hide(
                            c.is_quitting,
                            minimize,
                            c.tray_present,
                        )
                    });
                    if hide {
                        api.prevent_close();
                        if let Some(w) = main_window(&handle) {
                            w.hide().warn_err("[windows] 关窗时把主窗藏进托盘");
                            // IR2-G-13 真机未见提示：推送成败都落日志（WM_CLOSE 与点 × 同走这里），
                            // 是否弹、只弹一次由渲染层按 localStorage `hm.trayHintShown` 决定
                            match crate::bus::emit_to_window(
                                &handle,
                                w.label(),
                                MAIN_HIDDEN_TO_TRAY_EVENT,
                                (),
                            ) {
                                Ok(()) => tracing::info!(
                                    "[windows] 主窗关窗改为藏进托盘，已推送托盘驻留提示事件"
                                ),
                                Err(e) => tracing::warn!("[windows] 托盘驻留提示推送失败：{e}"),
                            }
                        }
                        crate::clipboard::sync_clipboard_watch(&handle);
                    }
                }
                MainWindowEventPlan::TearDown => on_main_window_closed(&handle),
                MainWindowEventPlan::StopFlash => {
                    if let Err(e) = set_main_taskbar_flashing(&handle, false) {
                        tracing::warn!("[windows] 停止任务栏闪烁失败：{e}");
                    }
                }
                MainWindowEventPlan::RefitMinSize => schedule_main_min_size_refit(&handle),
                MainWindowEventPlan::Ignore => {}
            }
        });
    });
}

/// 主窗窗口事件的分流（A2-17；A10：替掉钉回调体的源码锁）。回调对它做穷尽 match，判定本身直接测。
#[derive(Debug)]
enum MainWindowEventPlan<'a> {
    /// 关窗请求：按「最小化到托盘」拦成隐藏，或放行。
    CloseRequested(&'a tauri::CloseRequestApi),
    /// 主窗真的关了（没拦成隐藏）：悬浮层与独立面板一并销毁（TS `mainWin.on('closed')`），
    /// 窗口全关后由 `ExitRequested` 决定退出还是托盘驻留（CR-53，[`on_main_window_closed`]）。
    TearDown,
    /// 主窗得到焦点：停止任务栏闪烁。
    StopFlash,
    /// 主窗挪动 / 改尺寸 / 换缩放（拖到另一块屏、竖屏副屏、改 DPI）：防抖后按所在屏工作区重算最小尺寸
    /// （审阅 A09，[`schedule_main_min_size_refit`]）。`Resized` 也算：最大化时不重算（会把窗还原），还原那一下
    /// 不一定带 `Moved`。
    RefitMinSize,
    /// 其余事件不管。
    Ignore,
}

/// [`MainWindowEventPlan`] 的判定。
fn main_window_event_plan(event: &tauri::WindowEvent) -> MainWindowEventPlan<'_> {
    match event {
        tauri::WindowEvent::CloseRequested { api, .. } => MainWindowEventPlan::CloseRequested(api),
        tauri::WindowEvent::Destroyed => MainWindowEventPlan::TearDown,
        tauri::WindowEvent::Focused(true) => MainWindowEventPlan::StopFlash,
        tauri::WindowEvent::Moved(_)
        | tauri::WindowEvent::Resized(_)
        | tauri::WindowEvent::ScaleFactorChanged { .. } => MainWindowEventPlan::RefitMinSize,
        _ => MainWindowEventPlan::Ignore,
    }
}

/// 主窗销毁后的收尾（TS `mainWin.on('closed')`）：取消待补建、悬浮层记为我方销毁后销毁、
/// 独立面板收齐几何后销毁。否则隐藏的悬浮层让 Tauri 永远等不到「最后一扇窗关了」，
/// 关掉主窗后进程无窗无托盘地活着（CR-53）。
///
/// C1-09 / A2-17：对 `R: Runtime` 泛型，MockRuntime 下有接线测试（`wiring_tests`）；
/// 「`Destroyed` 事件 → 本函数」那一跳经 [`main_window_event_plan`] 分流，判定由
/// `windows::tests::main_window_destroyed_event_routes_to_teardown` 断言（MockRuntime 不派发窗口事件）。
pub(crate) fn on_main_window_closed<R: tauri::Runtime>(app: &AppHandle<R>) {
    // 主窗的状态流 Channel 随窗口作废（w0-channel）；悬浮层 / 面板的各在自己的 Destroyed 里摘
    crate::bus::forget_window_frame_channel(app, MAIN_LABEL);
    if let Some(ctx) = app.try_state::<AppContext>() {
        if ctx.runtime().main_rebuilding() && !ctx.with(|c| c.is_quitting) {
            tracing::info!("[windows] 主窗为恢复而销毁，保留悬浮层、面板与常驻服务");
            return;
        }
        // r15 U3：主窗真的销毁（关窗没拦成隐藏）就是要退出——主窗建不回来。托盘常驻但关窗不最小化
        // 时托盘还在，不置这一位 `exit_request_plan` 会走 StayAliveForTray，留下只剩托盘的僵尸进程
        ctx.with(|c| c.is_quitting = true);
        // 守卫在销毁之前放掉：destroy 随后派发的 Destroyed 也要拿这把锁
        let mut recovery = ctx.recovery();
        recovery.cancel_all();
        if overlay_window(app).is_some() {
            recovery.note_owned_close(hm_domain::policy::LostWindow::Overlay);
        }
    }
    if let Some(w) = overlay_window(app) {
        destroy_window(&w);
    }
    destroy_extra_windows(app);
}

/// 我方主动销毁一扇窗。测试构建里另记一笔 label（MockRuntime 的 `destroy` 在应用没跑起来时
/// 只动运行时自己的表，`get_webview_window` 看不出来）。
fn destroy_window<R: tauri::Runtime>(win: &WebviewWindow<R>) {
    #[cfg(test)]
    destroy_probe::note(win.label());
    win.destroy().warn_err("[windows] 销毁窗口");
}

/// 测试探针（A2-17）：本线程上 [`destroy_window`] 销毁过哪些窗。
#[cfg(test)]
pub(crate) mod destroy_probe {
    use std::cell::RefCell;

    thread_local! {
        static DESTROYED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn note(label: &str) {
        DESTROYED.with(|d| d.borrow_mut().push(label.to_string()));
    }

    /// 取走并清空本线程的记录。
    pub(crate) fn take() -> Vec<String> {
        DESTROYED.with(|d| std::mem::take(&mut *d.borrow_mut()))
    }
}

/// 建窗的两个焦点参数（IR2-J-02 / IR2-J-03；A10：替掉钉两个建窗函数 builder 链的源码锁）。
/// 两个建窗函数只经 [`FocusSpec::apply`] 设焦点：常量的取值由单测断言；谁绕过它在 builder 上直接写，
/// 常量就成了死代码，`-D warnings` 下的 clippy 拦住。MockRuntime 的 builder 丢掉这两个参数，测不到窗口本身。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FocusSpec {
    /// `false` = 点它也不激活（Windows 上 `WS_EX_NOACTIVATE`）。
    focusable: bool,
    /// `false` = 建窗与之后每次 `show()` 都不抢焦点（`SW_SHOWNOACTIVATE`）。
    focused: bool,
}

impl FocusSpec {
    fn apply<'a, R: tauri::Runtime, M: tauri::Manager<R>>(
        self,
        builder: tauri::WebviewWindowBuilder<'a, R, M>,
    ) -> tauri::WebviewWindowBuilder<'a, R, M> {
        builder.focusable(self.focusable).focused(self.focused)
    }
}

/// 全屏悬浮层：点击不激活、显示不激活（IR2-J-02，见 [`create_overlay_window`]）。
const OVERLAY_FOCUS: FocusSpec = FocusSpec {
    focusable: false,
    focused: false,
};

/// 独立面板：显示不激活，但仍可聚焦——搜索框、键盘导航要收键盘（IR2-J-03，见
/// [`create_extra_panel_window`]）。`focusable: true` 即 tao 的缺省值。
const PANEL_FOCUS: FocusSpec = FocusSpec {
    focusable: true,
    focused: false,
};

/// 建全屏透明置顶不可聚焦窗（TS `createOverlayWindow`）。
///
/// `transparent + decorations(false) + always_on_top + skip_taskbar + focusable(false) + focused(false)`
/// （规格 §2.4，与 Electron 的 `focusable: false` 同口径）。两个焦点参数各管一件事：
///
/// - `focusable(false)`：Windows 上 tao 给窗口加 `WS_EX_NOACTIVATE`，**点它也不激活**——
///   未锁定时点面板，前台与键盘焦点仍留在炉石（IR2-J-02；此前只有 `focused(false)`，
///   一点面板前台就换成悬浮层，炉石丢键盘，此时按 Alt+F4 关掉的是悬浮层）。
///   tao 每次按自己的标志位重建扩展样式（穿透开关 `set_ignore_cursor_events` 每拍都可能触发）
///   都会重新加上它，不会被穿透切换冲掉；鼠标消息照常送达 WebView（悬停 / 点击 / 指针捕获拖拽），
///   D-12 的 Alt 读的是全局键态（`GetAsyncKeyState`），与焦点无关。
///   代价：全屏层永远收不到键盘，输入框 / 需要键盘的交互只放独立面板窗（`pop.ts` 的
///   `genPoolSearchEnabled` 等前端设计本就按此约束）。
/// - `focused(false)`：建窗与之后每次 `show()` 都走 `SW_SHOWNOACTIVATE`（显示不抢焦点）。
///
/// 悬浮层不是用户能关的窗：`CloseRequested` 一律拦下（见 `close_request_plan`）。
/// 建窗即贴炉石客户区（跟窗已就绪时），读不到窗口才回落主显示器工作区。
///
/// # Errors
///
/// 窗口创建失败（WebView2 缺失 / 显示器刚被拔掉）时返回错误串，调用方降级不 panic。
pub fn create_overlay_window(app: &AppHandle) -> Result<(), WindowError> {
    if overlay_window(app).is_some() {
        return Ok(());
    }
    let target = crate::overlay::overlay_bounds_target(app);
    let builder = tauri::WebviewWindowBuilder::new(
        app,
        OVERLAY_LABEL,
        WebviewUrl::App(overlay_window_path(None).into()),
    )
    .title("HearthMate Overlay")
    .transparent(true)
    .decorations(false)
    .resizable(false)
    .skip_taskbar(true);
    // 点击不激活（WS_EX_NOACTIVATE）+ 显示不激活，理由见函数文档（IR2-J-02）
    let win = OVERLAY_FOCUS
        .apply(builder)
        .shadow(false)
        .visible(false)
        .inner_size(target.width, target.height)
        .position(target.x, target.y)
        .build()?;
    win.set_always_on_top(hm_domain::policy::OVERLAY_ALWAYS_ON_TOP)
        .warn_err("[windows] 悬浮层置顶");
    // 建窗即「期望忽略鼠标」，但**不在这里下发**：窗口还没 show 过，GTK 上还没 realize，
    // 此时调 set_ignore_cursor_events 会让 tao 在 extern "C" 回调里 panic 并 abort
    // （见 overlay::apply_overlay_ignore 的注释）。真正的下发在 show 之后。
    if let Some(ctx) = app.try_state::<AppContext>() {
        ctx.with(|c| {
            c.overlay_ignoring = true;
            c.overlay_ignoring_applied = None;
        });
        // 几何缓存（AR-09）：建窗时问一次窗口的真实物理几何，之后全靠事件与设几何时写入。
        // 取真实值而不是按建窗时的逻辑目标反推（IR-D-23）：建窗落在哪块屏、按哪块屏的缩放换算
        // 由 tao 决定，反推值在混合 DPI 下可能恰好「等于」跟窗目标而让首次贴窗被跳过
        let geom = crate::overlay::current_physical_geom(&win).unwrap_or_else(|| {
            hm_domain::policy::OverlayGeom::from_logical(
                &target,
                win.scale_factor().unwrap_or(1.0),
                false,
            )
        });
        ctx.update_overlay_geom(|g| {
            *g = Some(geom);
        });
        ctx.recovery()
            .note_created(hm_domain::policy::LostWindow::Overlay);
        ctx.set_own_overlay_hwnd(OVERLAY_LABEL, native_handle(&win));
    }
    attach_lost_window_watcher(app, &win, None);
    // 渲染进程挂了之后销毁重建（IR2-D-01）
    attach_process_failed_watch(&win);
    Ok(())
}

/// 建一个独立面板窗（TS `createExtraPanelWindow`）。
///
/// `focused(false)`（IR2-J-03）：tao 据此记下「不聚焦」标记，建窗与之后**每次** `show()` 都走
/// `SW_SHOWNOACTIVATE`，等同 Electron 的 `showInactive()`。否则 Alt-Tab 回炉石、切换对局模式时
/// 面板每次重新显示都走 `SW_SHOW`：要么抢走炉石前台，要么任务栏按钮闪个不停。
/// 面板**不**设 `focusable(false)`：用户主动点它（搜索框、Tab 键导航）时照常激活、照常收键盘。
///
/// # Errors
///
/// 同 [`create_overlay_window`]。
pub fn create_extra_panel_window(app: &AppHandle, panel: ExtraPanel) -> Result<(), WindowError> {
    if app.get_webview_window(panel.label()).is_some() {
        return Ok(());
    }
    let Some(ctx) = app.try_state::<AppContext>() else {
        return Err(WindowError::NoContext);
    };
    let (saved, anchor, title) = ctx.read_settings(|c| {
        let v = c.settings.get(panel.bounds_setting_key());
        (
            SavedBounds::from_value(v),
            PhysAnchor::from_value(v),
            c.i18n
                .t(panel.title_key(), panel.title_fallback())
                .to_string(),
        )
    });
    // A2-03 / IR2-J-05：按面板保存时所在的显示器复位（显示器几何在锁外取：问的是主线程）
    let placement = resolve_extra_panel_placement(
        saved,
        anchor,
        panel.offset_x(),
        &display_signature(app),
        &primary_work_area(app),
    );
    let b = placement.logical;
    let builder = tauri::WebviewWindowBuilder::new(
        app,
        panel.label(),
        WebviewUrl::App(overlay_window_path(Some(panel)).into()),
    )
    .title(title)
    .decorations(false)
    .resizable(true)
    // ext UI3 / UI4：无框面板双击拖动区 / 拖到屏幕顶边不该最大化；Windows 上无框窗默认的阴影会画出 1 px 白边
    .maximizable(false)
    .shadow(false)
    .skip_taskbar(false);
    // 显示不激活（IR2-J-03）；仍可聚焦，理由见函数文档
    let win = PANEL_FOCUS
        .apply(builder)
        .visible(false)
        .inner_size(b.width, b.height)
        .position(b.x, b.y)
        .min_inner_size(EXTRA_WIN_MIN_WIDTH, EXTRA_WIN_MIN_HEIGHT)
        .build()?;
    if let Some(fix) = placement.physical_fix {
        // tao 按逻辑坐标挑的不是保存时那块屏（IR2-J-05）：按物理像素摆回去，再按逻辑尺寸设一次
        // （换屏后按新屏缩放）。窗口此刻还没显示，用户看不到这一跳
        win.set_position(PhysicalPosition::new(fix.x, fix.y))
            .warn_err("[windows] 独立面板按物理像素摆回原屏");
        win.set_size(LogicalSize::new(b.width, b.height))
            .warn_err("[windows] 独立面板按逻辑尺寸重设");
    }
    win.set_always_on_top(hm_domain::policy::OVERLAY_ALWAYS_ON_TOP)
        .warn_err("[windows] 独立面板置顶");
    // 建窗时 visible(false)：显隐刷新从记账起步，不必再问窗口（IR2-H-12）
    ctx.runtime().note_panel_visibility(panel, Some(false));
    ctx.recovery()
        .note_created(hm_domain::policy::LostWindow::Panel(panel));
    ctx.set_own_overlay_hwnd(panel.label(), native_handle(&win));
    attach_lost_window_watcher(app, &win, Some(panel));
    // 渲染进程挂了之后销毁重建（IR2-D-01）
    attach_process_failed_watch(&win);
    Ok(())
}

/// 独立卡组面板的存活（C2-02，TS `extraDeckWindowReady()`）：`panel-deck` 的渲染层
/// `renderer-ready` 置真、窗口 `Destroyed` 置假；别的窗口不动。返回是否真的变了
/// （变了要 `broadcast()`：全屏悬浮层据此让出回合提示音，否则每回合响两次）。
///
/// 只改 [`AppContext`] 的壳层状态（WP-2C W4 / P4-3：自 app.rs 搬来，`Destroyed` 回调不再向上引用 app）。
pub(crate) fn note_extra_deck_window(ctx: &AppContext, label: &str, ready: bool) -> bool {
    if label != ExtraPanel::Deck.label() {
        return false;
    }
    ctx.update_shell_plane(|p| p.extra_deck_window_ready = ready)
}

/// 四个独立面板窗当前语言的标题（设置键 → 字典，缺失回落内置中文）。
pub(crate) fn extra_panel_titles(ctx: &AppContext) -> Vec<(ExtraPanel, String)> {
    ctx.read_settings(|c| {
        EXTRA_PANELS
            .iter()
            .map(|p| (*p, c.i18n.t(p.title_key(), p.title_fallback()).to_string()))
            .collect()
    })
}

/// 切换界面语言后，把存活的独立面板窗标题换成新语言（IR2-J-15）：标题只在建窗时取一次，
/// 面板 `skip_taskbar(false)`，任务栏与 Alt+Tab 里一直是旧语言，直到关掉重开或重启。
/// 返回改了几扇（设标题失败的只记日志）。
pub fn retitle_extra_panels<R: tauri::Runtime>(app: &AppHandle<R>) -> usize {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return 0;
    };
    let mut done = 0;
    for (panel, title) in extra_panel_titles(&ctx) {
        let Some(win) = app.get_webview_window(panel.label()) else {
            continue;
        };
        match win.set_title(&title) {
            Ok(()) => done += 1,
            Err(e) => tracing::warn!("[windows] 面板 {} 换标题失败：{e}", panel.label()),
        }
    }
    done
}

/// 悬浮层 / 独立面板收到关闭请求（`CloseRequested`：Alt+F4、任务栏「关闭窗口」、外部 `WM_CLOSE`）
/// 时怎么办（IR2-J-02）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseRequestPlan {
    /// 全屏悬浮层：`prevent_close`。它不是用户能关的窗（Electron 版 `focusable: false` 本就轮不到
    /// 它收 Alt+F4），显隐走托盘 / 热键 / 设置；这里是 `focusable(false)` 之外的第二道闸。
    /// 我方收尾（主窗关闭 / 退出）一律 `destroy()`，不经 `CloseRequested`，不受影响。
    Prevent,
    /// 独立面板：放行（TS 同）。记「用户关闭」让随后的 `Destroyed` 不补建，并同步落一次几何。
    UserClose(ExtraPanel),
}

/// [`CloseRequestPlan`] 的判定：`panel = None` 即全屏悬浮层。
const fn close_request_plan(panel: Option<ExtraPanel>) -> CloseRequestPlan {
    match panel {
        None => CloseRequestPlan::Prevent,
        Some(p) => CloseRequestPlan::UserClose(p),
    }
}

/// 面板 move / resize 的落盘、悬浮层几何缓存、窗口丢失后的补建
/// （TS `attachLostWindowWatchers` + `scheduleSaveBounds`）。
fn attach_lost_window_watcher(app: &AppHandle, win: &WebviewWindow, panel: Option<ExtraPanel>) {
    let handle = app.clone();
    let label = win.label().to_string();
    // 窗口事件在事件循环主线程上派发：经 guard_main 兜住 panic（IR2-J-10）
    win.on_window_event(move |event| {
        crate::supervise::guard_main("悬浮层 / 面板窗口事件", || match event {
            tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                if let Some(p) = panel {
                    schedule_save_bounds(&handle, p);
                } else {
                    note_overlay_geometry_event(&handle, event);
                }
            }
            tauri::WindowEvent::ScaleFactorChanged { .. } if panel.is_none() => {
                note_overlay_geometry_event(&handle, event);
            }
            tauri::WindowEvent::CloseRequested { api, .. } => match close_request_plan(panel) {
                // 全屏悬浮层拦下（IR2-J-02）：它的开关是托盘 / 热键 / 设置，放行只会销毁后 400 ms 补建，
                // WebView 重载、钉住的大图与展开的弹层全丢，还白占补建预算
                CloseRequestPlan::Prevent => api.prevent_close(),
                // 用户关的面板（Alt+F4 / 任务栏「关闭窗口」）：记下来、同步落一次几何
                CloseRequestPlan::UserClose(p) => {
                    on_panel_user_close(&BOUNDS_SAVE, p, &TauriBoundsSave { app: &handle });
                }
            },
            tauri::WindowEvent::Destroyed => {
                // 状态流 Channel 随窗口作废（w0-channel）：宿主不再往已死的 Channel 写
                crate::bus::forget_window_frame_channel(&handle, &label);
                if let Some(ctx) = handle.try_state::<AppContext>() {
                    // 广播不再按窗口记账（D-4）：窗口销毁不必清账，主线程也不再碰广播锁
                    ctx.set_own_overlay_hwnd(&label, None);
                    match panel {
                        None => ctx.update_overlay_geom(|g| *g = None),
                        // 可见性记账随窗口作废（IR2-H-12）：补建出来的新窗从「隐藏」重新起步
                        Some(p) => ctx.runtime().note_panel_visibility(p, None),
                    }
                    // 独立卡组面板没了：全屏悬浮层收回回合提示音（C2-02）
                    if note_extra_deck_window(&ctx, &label, false) {
                        crate::bus::broadcast(&handle);
                    }
                }
                // 补建经 policy::WindowRecovery（AR-10）：400 ms 防抖、60 s 内至多 5 次；
                // 我方主动销毁 / 用户关闭 / 退出中 / 此刻不该显示时不补建并写明理由。
                // 悬浮层另有 overlay::update_overlay_visibility 的「该显示却没有窗口」兜底，
                // 走的是同一道闸门。
                match panel {
                    None => {
                        let show = crate::overlay::overlay_should_show(&handle);
                        crate::overlay::request_overlay_rebuild(&handle, show);
                    }
                    Some(p) => request_panel_rebuild(&handle, p),
                }
            }
            _ => {}
        });
    });
}

/// 给一扇 webview 挂 WebView2 的 `ProcessFailed`（IR2-D-01）。
///
/// 渲染进程崩溃 / 被杀 / OOM、或整个 WebView2 浏览器进程退出时，Tauri 窗口本身**不销毁**——
/// 不会有 `Destroyed`，AR-10 的补建闸门永远不触发，窗口白屏或冻结在最后一帧直到重启，日志里也
/// 没有记录。这里接住事件，交给 [`on_render_process_failed`]。`with_webview` 的闭包在主线程上跑
/// （COM 调用都要在 UI 线程）；挂不上只记日志（老 WebView2 运行时 / 窗口正在销毁）。
#[cfg(windows)]
fn attach_process_failed_watch(win: &WebviewWindow) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2ProcessFailedEventArgs,
    };
    use webview2_com::ProcessFailedEventHandler;

    let handle = win.app_handle().clone();
    let label = win.label().to_string();
    let unresponsive = unresponsive::attach(win);
    let attached = win.with_webview(move |webview| {
        // SAFETY: controller 来自 Tauri 在主线程上交给本闭包的存活 webview；CoreWebView2 只取回
        // 一个带引用计数的接口指针，失败时返回 Err（不解引用空指针）。
        let core = match unsafe { webview.controller().CoreWebView2() } {
            Ok(core) => core,
            Err(e) => {
                tracing::warn!(
                    "[process] {label} 取不到 CoreWebView2，渲染进程失败将无法恢复：{e}"
                );
                return;
            }
        };
        if label == MAIN_LABEL {
            use webview2_com::Microsoft::Web::WebView2::Win32::{
                ICoreWebView2NavigationCompletedEventArgs, COREWEBVIEW2_WEB_ERROR_STATUS,
                COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED,
            };
            let navigation_handle = handle.clone();
            let navigation = webview2_com::NavigationCompletedEventHandler::create(Box::new(
                move |_sender: Option<ICoreWebView2>,
                      args: Option<ICoreWebView2NavigationCompletedEventArgs>|
                      -> windows_core::Result<()> {
                    let Some(args) = args else { return Ok(()) };
                    let mut succeeded = windows_core::BOOL::default();
                    let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                    // SAFETY: args 在 WebView2 回调期间存活，两个出参都在本栈帧。
                    unsafe {
                        args.IsSuccess(&mut succeeded)?;
                        args.WebErrorStatus(&mut status)?;
                    }
                    let cancelled = status == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED;
                    if !succeeded.as_bool() && !cancelled {
                        tracing::error!("[windows] 主窗页面载入失败：WebErrorStatus={}", status.0);
                    }
                    crate::supervise::guard_main("主窗页面载入", || {
                        on_main_navigation_completed(
                            &navigation_handle,
                            succeeded.as_bool(),
                            cancelled,
                        );
                    });
                    Ok(())
                },
            ));
            let mut navigation_token = 0_i64;
            if let Err(e) =
                // SAFETY: core 存活；WebView2 持有 handler，随窗口释放。
                unsafe { core.add_NavigationCompleted(&navigation, &mut navigation_token) }
            {
                tracing::warn!("[windows] 挂主窗 NavigationCompleted 失败：{e}");
            }
        }
        let who = label.clone();
        let handler = ProcessFailedEventHandler::create(Box::new(
            move |_sender: Option<ICoreWebView2>,
                  args: Option<ICoreWebView2ProcessFailedEventArgs>|
                  -> windows_core::Result<()> {
                let failure = args.as_ref().map(read_process_failure).unwrap_or_default();
                crate::supervise::guard_main("WebView2 ProcessFailed", || {
                    if on_render_process_failed(&handle, &who, failure)
                        == hm_domain::policy::RenderFailurePlan::StallStream
                    {
                        unresponsive::reported(&handle, &who, &unresponsive);
                    }
                });
                Ok(())
            },
        ));
        let mut token = 0_i64;
        // SAFETY: core 是上面取到的存活接口；handler 是刚建好的 COM 事件处理器（add_ProcessFailed
        // 自己 AddRef 一份，事件随 webview 一起释放）；token 是本栈帧上的出参。
        if let Err(e) = unsafe { core.add_ProcessFailed(&handler, &mut token) } {
            tracing::warn!("[process] {label} 挂 ProcessFailed 失败：{e}");
        }
    });
    if let Err(e) = attached {
        tracing::warn!("[process] 挂 ProcessFailed 失败：{e}");
    }
}

/// 非 Windows（WebKitGTK）没有 WebView2 的 `ProcessFailed`：不挂。
#[cfg(not(windows))]
fn attach_process_failed_watch(win: &WebviewWindow) {
    let _ = win;
}

/// 读 `ProcessFailed` 的取证信息：种类（基础接口），原因与退出码（`Args2`，老运行时没有就缺省）。
#[cfg(windows)]
fn read_process_failure(
    args: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2ProcessFailedEventArgs,
) -> hm_domain::policy::RenderProcessFailure {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2ProcessFailedEventArgs2, COREWEBVIEW2_PROCESS_FAILED_KIND,
        COREWEBVIEW2_PROCESS_FAILED_REASON,
    };
    use windows_core::Interface as _;

    let mut raw_kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
    // SAFETY: args 是 WebView2 交给回调、回调期间存活的接口；raw_kind 是本栈帧上的出参。
    let kind = match unsafe { args.ProcessFailedKind(&mut raw_kind) } {
        Ok(()) => raw_kind.0,
        Err(_) => -1,
    };
    let (reason, exit_code) = match args.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
        Ok(args2) => {
            let mut raw_reason = COREWEBVIEW2_PROCESS_FAILED_REASON::default();
            let mut raw_code = 0_i32;
            // SAFETY: args2 由 QueryInterface 成功得到、回调期间存活；出参在本栈帧上。
            let reason = unsafe { args2.Reason(&mut raw_reason) }
                .ok()
                .map(|()| raw_reason.0);
            // SAFETY: 同上。
            let exit_code = unsafe { args2.ExitCode(&mut raw_code) }
                .ok()
                .map(|()| raw_code);
            (reason, exit_code)
        }
        Err(_) => (None, None),
    };
    hm_domain::policy::RenderProcessFailure {
        kind,
        reason,
        exit_code,
    }
}

/// WebView2 渲染进程失败一次（IR2-D-01）：先落取证日志，再按窗口类别恢复
/// （[`hm_domain::policy::render_failure_plan`]）——主窗防抖后 reload，悬浮层 / 面板销毁后经 AR-10
/// 补建闸门重建，崩溃风暴时停手并告警一次；未响应先停写，原生窗口 Watch 给 30 s 恢复期。
///
/// 在 WebView2 的回调里（主线程）被调：这里只记账、排任务，reload / 销毁都挪到回调之外做。
pub fn on_render_process_failed<R: tauri::Runtime>(
    app: &AppHandle<R>,
    label: &str,
    failure: hm_domain::policy::RenderProcessFailure,
) -> hm_domain::policy::RenderFailurePlan {
    tracing::error!(
        "[process] render-process-gone window={label} kind={} reason={} exit={}",
        failure.kind_name(),
        failure.reason_name(),
        failure
            .exit_code
            .map_or_else(|| "n/a".to_string(), |c| c.to_string()),
    );
    apply_render_failure(app, label, failure)
}

fn apply_render_failure<R: tauri::Runtime>(
    app: &AppHandle<R>,
    label: &str,
    failure: hm_domain::policy::RenderProcessFailure,
) -> hm_domain::policy::RenderFailurePlan {
    use hm_domain::policy::RenderFailurePlan as P;
    let Some(ctx) = app.try_state::<AppContext>() else {
        return P::Skip(hm_domain::policy::SKIP_UNKNOWN_WINDOW);
    };
    let quitting = ctx.with(|c| c.is_quitting);
    let now = crate::logging::now_ms();
    let plan = {
        let mut recovery = ctx.recovery();
        if failure.kind == hm_domain::policy::process_failed_kind::BROWSER_PROCESS_EXITED {
            recovery.set_prior_browser_restart(prior_browser_restart_ms());
        }
        hm_domain::policy::render_failure_plan(label, &failure, quitting, &mut recovery, now)
    };
    match plan {
        P::ReloadMain(ms) => schedule_main_reload(app, ms),
        P::RestartApp => {
            tracing::error!(
                "[process] WebView2 浏览器进程已退出：主窗、悬浮层与面板共用的 WebView2 环境失效，重新载入无效，重启 HearthMate"
            );
            restart_after_browser_exit(app, now);
        }
        P::Rebuild(which) => {
            tracing::warn!("[process] {} 渲染进程失败：销毁后补建", which.label());
            let window = app.get_webview_window(which.label());
            // 不在 WebView2 的回调里销毁它自己：挪到下一拍。不记「我方销毁」，随后的 Destroyed
            // 走 AR-10 补建闸门（400 ms 防抖、60 s 内至多 5 次）
            tauri::async_runtime::spawn(async move {
                if let Some(w) = window {
                    w.destroy().warn_err("[process] 销毁渲染进程失败的窗口");
                }
            });
        }
        P::Storm { announce } => {
            if announce {
                if failure.kind == hm_domain::policy::process_failed_kind::BROWSER_PROCESS_EXITED {
                    tracing::error!(
                        "[process] WebView2 浏览器进程在自动重启后 60 s 内再次退出，不再自动重启"
                    );
                } else {
                    tracing::error!("[process] 主窗渲染进程 60 s 内反复失败，不再重新载入");
                }
                announce_main_render_failure(app);
            }
        }
        P::StallStream => {
            // 先给页面恢复时间；停写免得 Channel 越积越多，心跳确认触发整份重发。
            // 原生回调同时启动一次未响应恢复期。帧表锁不与 Ctx / recovery 嵌套。
            if ctx.frame_channels().stall(label, "渲染进程未响应") {
                tracing::warn!(
                    "[process] {label} 渲染进程未响应：状态流停写，等渲染层心跳确认后整份重发"
                );
            } else {
                tracing::info!("[process] {label} 渲染进程未响应：没有状态流订阅，等待恢复期");
            }
        }
        P::AlreadyPending => {}
        P::Skip(reason) => tracing::info!("[process] {label} 不处理：{reason}"),
    }
    plan
}

/// 顶层导航失败与渲染崩溃共用恢复额度；用户取消 / 新导航取代旧导航不触发 reload。
#[cfg(any(windows, test))]
fn on_main_navigation_completed<R: tauri::Runtime>(
    app: &AppHandle<R>,
    succeeded: bool,
    cancelled: bool,
) -> Option<hm_domain::policy::RenderFailurePlan> {
    use hm_domain::policy::RenderFailurePlan as P;
    if succeeded || cancelled {
        return None;
    }
    let ctx = app.try_state::<AppContext>()?;
    let quitting = ctx.with(|c| c.is_quitting);
    let plan = ctx
        .recovery()
        .on_main_render_failed(quitting, crate::logging::now_ms());
    match plan {
        P::ReloadMain(ms) => schedule_main_reload(app, ms),
        P::Storm { announce: true } => {
            tracing::error!("[windows] 主窗页面反复载入失败，已停止自动恢复");
            announce_main_render_failure(app);
        }
        _ => {}
    }
    Some(plan)
}

fn schedule_main_reload<R: tauri::Runtime>(app: &AppHandle<R>, ms: u64) {
    tracing::warn!("[windows] 主窗将在 {ms} ms 后重新载入");
    let handle = app.clone();
    let window = main_window(app);
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        let Some(ctx) = handle.try_state::<AppContext>() else {
            return;
        };
        ctx.recovery().fire_main_reload();
        if ctx.with(|c| c.is_quitting) {
            return;
        }
        if let Some(w) = window.filter(|w| w.is_visible().is_ok()) {
            // reload 只负责投递；浏览器进程退出后的整个环境失效仍走整应用重启。
            if let Err(e) = w.reload() {
                tracing::error!("[windows] 主窗重新载入失败：{e}");
                announce_main_render_failure(&handle);
            }
        }
    });
}

/// 浏览器进程退出后自动重启的跨进程标记（IR2-D-01 ②）：值是那次重启的墙钟毫秒。重启出来的进程经环境继承读到它，
/// 冷却期内浏览器进程又退出就停手告警（[`hm_domain::policy::WindowRecovery::on_browser_process_exited`]）。
pub const BROWSER_RESTART_ENV: &str = "HEARTHMATE_WEBVIEW_RESTART_AT";

/// 上一个进程因浏览器进程退出而自动重启的时刻（没有 / 读不懂为 `None`）。
fn prior_browser_restart_ms() -> Option<i64> {
    parse_browser_restart_marker(std::env::var(BROWSER_RESTART_ENV).ok().as_deref())
}

/// [`BROWSER_RESTART_ENV`] 的值 → 毫秒（纯函数，便于测试）。
fn parse_browser_restart_marker(raw: Option<&str>) -> Option<i64> {
    raw?.trim().parse().ok()
}

/// WebView2 浏览器进程退出后整应用重启一次（真机缺陷 #1）：同一个环境下的主窗、悬浮层、面板都已失效，
/// 新进程里一并重建。走与「恢复备份后重启」同一条 `request_restart`（`ExitRequested` 拦不住 → 退出清理照常
/// flush → `RunEvent::Exit` 之后由 Tauri 拉起新进程，单实例互斥量此前已释放）；这条链停住时由重启看门狗兜底
/// （[`crate::restart_guard::request_restart`]，wp18 S-1）。
///
/// 只在 Windows 非单测构建上真的重启：MockRuntime 的 `request_exit` 未实现，测试也不得写进程级重启标记。
#[cfg(all(windows, not(test)))]
fn restart_after_browser_exit<R: tauri::Runtime>(app: &AppHandle<R>, now_ms: i64) {
    // Windows 上 SetEnvironmentVariableW 本身线程安全；重启出来的子进程继承这个值
    std::env::set_var(BROWSER_RESTART_ENV, now_ms.to_string());
    let handle = app.clone();
    // 不在 WebView2 的回调里发起退出：挪到下一拍
    tauri::async_runtime::spawn(async move {
        crate::restart_guard::request_restart(&handle, "WebView2 浏览器进程退出");
    });
}

#[cfg(any(not(windows), test))]
fn restart_after_browser_exit<R: tauri::Runtime>(_app: &AppHandle<R>, _now_ms: i64) {}

/// 主窗救不回来时的原生对话框正文（固定双语：此刻页面可能已死，不走渲染层 i18n；按钮「是 / 否」由系统按
/// 系统语言显示）。给出路：「是」立即重启，「否」保持运行（悬浮层可能仍正常），稍后从托盘退出。
pub(crate) fn render_failure_dialog_text(logs_dir: &std::path::Path) -> String {
    format!(
        "HearthMate 的界面进程反复崩溃，已停止自动恢复。\n\
         是否立即重启 HearthMate？选择「否」则保持运行，可稍后从托盘菜单退出。\n\n\
         HearthMate's UI process keeps crashing; automatic recovery has stopped.\n\
         Restart HearthMate now? Choose \"No\" to keep it running; you can quit later from the tray menu.\n\n\
         日志 / Logs: {}",
        logs_dir.display()
    )
}

/// 主窗救不回来时告诉用户（Electron 版 `announceMainLoadFailure` 的对位）：Windows 上另起线程弹
/// 原生「是 / 否」框（不占主线程），选「是」立即重启（S-5：此前只有「确定」，没有出路）。
fn announce_main_render_failure<R: tauri::Runtime>(app: &AppHandle<R>) {
    let text = render_failure_dialog_text(&crate::paths::early_logs_dir());
    #[cfg(windows)]
    {
        let handle = app.clone();
        let spawned = std::thread::Builder::new()
            .name("render-failure-dialog".to_string())
            .spawn(move || {
                if crate::ask_native_yes_no(crate::STARTUP_FAILURE_TITLE, &text) {
                    tracing::warn!("[process] 用户在崩溃对话框里选择立即重启");
                    // 用户主动重启：新进程重新计浏览器进程的自动重启冷却
                    std::env::remove_var(BROWSER_RESTART_ENV);
                    // wp18 S-1：真机上这里发起后 5 s 不见新进程——经看门狗兜底，限时内必出新进程
                    crate::restart_guard::request_restart(&handle, "崩溃对话框选择立即重启");
                } else {
                    tracing::info!("[process] 用户在崩溃对话框里选择保持运行");
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("[process] 弹错误框失败：{e}");
        }
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        tracing::error!("{text}");
    }
}

/// 窗口的原生句柄（UI-01 前台比对用）：Windows 上是 `HWND` 的整数值，其它平台 `None`。
///
/// 只在建窗时取一次（`hwnd()` 要跨线程问主线程），之后前台比对只读登记表。
#[cfg(windows)]
fn native_handle(win: &WebviewWindow) -> Option<isize> {
    win.hwnd().ok().map(|h| h.0 as isize)
}

#[cfg(not(windows))]
fn native_handle(_win: &WebviewWindow) -> Option<isize> {
    None
}

/// 独立面板丢失后的补建（AR-10）：四个面板共用一道闸门，同一阵里丢的几扇合成一次补建。
fn request_panel_rebuild(app: &AppHandle, panel: ExtraPanel) {
    use hm_domain::policy::{LostWindow, RecoveryPlan};
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let quitting = ctx.with(|c| c.is_quitting);
    let wanted = ctx.read_settings(|c| c.settings.flag("extraWindows"));
    let now = crate::logging::now_ms();
    let plan = ctx
        .recovery()
        .on_lost(LostWindow::Panel(panel), quitting, wanted, now);
    match plan {
        RecoveryPlan::Schedule(ms) => {
            tracing::warn!("[windows] 面板 {} 丢失，{ms} ms 后补建", panel.label());
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                let Some(ctx) = handle.try_state::<AppContext>() else {
                    return;
                };
                let panels = ctx.recovery().fire_panels();
                let quitting = ctx.with(|c| c.is_quitting);
                let wanted = ctx.read_settings(|c| c.settings.flag("extraWindows"));
                if quitting || !wanted {
                    return;
                }
                for p in panels {
                    if handle.get_webview_window(p.label()).is_some() {
                        continue;
                    }
                    if let Err(e) = create_extra_panel_window(&handle, p) {
                        tracing::warn!("[windows] 面板 {} 补建失败：{e}", p.label());
                    }
                }
                crate::overlay::update_overlay_visibility(&handle);
            });
        }
        // 面板没有「首建」语义（首建走 sync_extra_windows），这一支只为穷尽匹配
        RecoveryPlan::CreateNow => {
            if let Err(e) = create_extra_panel_window(app, panel) {
                tracing::warn!("[windows] 面板 {} 补建失败：{e}", panel.label());
            }
        }
        RecoveryPlan::AlreadyPending => {}
        RecoveryPlan::Skip(reason) => {
            if reason != hm_domain::policy::SKIP_STORM || ctx.recovery().should_log_storm() {
                tracing::info!("[windows] 面板 {} 丢失，不补建：{reason}", panel.label());
            }
        }
    }
}

/// 悬浮层的窗口事件 → 几何缓存（AR-09）。事件里带的都是物理像素。
fn note_overlay_geometry_event(app: &AppHandle, event: &tauri::WindowEvent) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    ctx.update_overlay_geom(|g| {
        let Some(geom) = g.as_mut() else { return };
        match event {
            tauri::WindowEvent::Moved(p) => {
                geom.x = p.x;
                geom.y = p.y;
            }
            tauri::WindowEvent::Resized(s) => {
                geom.width = s.width;
                geom.height = s.height;
            }
            tauri::WindowEvent::ScaleFactorChanged {
                scale_factor,
                new_inner_size,
                ..
            } => {
                geom.scale = *scale_factor;
                geom.width = new_inner_size.width;
                geom.height = new_inner_size.height;
            }
            _ => {}
        }
    });
}

/// 防抖定时器睡醒后的结论（[`BoundsSaveDebouncer::settle`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BoundsSettle {
    /// 睡着期间没有新事件：落盘，定时器退场
    Save,
    /// 睡着期间又动过：再睡一轮
    Wait,
}

/// 一个防抖槽：事件代际 + 「有没有在途定时器」（每个面板一个，主窗最小尺寸重算一个）。
#[derive(Debug)]
struct DebounceSlot {
    generation: AtomicU64,
    pending: AtomicBool,
}

impl DebounceSlot {
    const fn new() -> Self {
        DebounceSlot {
            generation: AtomicU64::new(0),
            pending: AtomicBool::new(false),
        }
    }

    /// 一个事件：代际 +1。返回 `true` = 当前没有在途定时器，调用方起一个。
    fn note_event(&self) -> bool {
        self.generation.fetch_add(1, Ordering::SeqCst);
        !self.pending.swap(true, Ordering::SeqCst)
    }

    /// 当前代际（定时器每轮起睡前记下）。
    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// 定时器睡醒：`seen` 之后没有新事件 → 放掉在途标记、返回 [`BoundsSettle::Save`]；
    /// 有新事件 → [`BoundsSettle::Wait`]（同一个定时器再睡一轮）。
    ///
    /// 放掉标记与新事件之间有一个窗口：放掉之后到来的事件若看到标记已空，会自己起定时器；
    /// 若没起（它先看到了旧标记），这里重新认领、再睡一轮——最后一次事件总有定时器兜住。
    fn settle(&self, seen: u64) -> BoundsSettle {
        if self.generation.load(Ordering::SeqCst) != seen {
            return BoundsSettle::Wait;
        }
        self.pending.store(false, Ordering::SeqCst);
        if self.generation.load(Ordering::SeqCst) != seen
            && !self.pending.swap(true, Ordering::SeqCst)
        {
            return BoundsSettle::Wait;
        }
        BoundsSettle::Save
    }

    /// 让在途定时器的这一轮作废（它醒来看到代际变了会再睡一轮）。
    fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }
}

/// 面板几何落盘的防抖器（IR-D-22，TS `scheduleSaveBounds` 的 `clearTimeout`）：每个面板只留
/// **一个**待落盘定时器。
///
/// 拖动 / 缩放期间每个 Moved / Resized 事件只做两次原子操作（代际 +1、看有没有在途定时器）；
/// 跨线程窗口 getter（`scale_factor` / `outer_position` / `inner_size`）与合并写只在静止满
/// [`EXTRA_PANEL_BOUNDS_SAVE_MS`] 之后做一次。旧实现每个事件各起一个任务、各自睡 500 ms 后各做
/// 三次 getter 加一次写：拖 3 s（约 60 Hz）排出约 180 个任务，每个都让 tokio worker 同步等主线程
/// 回包，而主线程此时正处在拖动的模态循环里。不是锁（只有原子量），不进锁序表。
#[derive(Debug)]
pub(crate) struct BoundsSaveDebouncer {
    slots: [DebounceSlot; 4],
}

impl Default for BoundsSaveDebouncer {
    fn default() -> Self {
        Self::new()
    }
}

impl BoundsSaveDebouncer {
    pub(crate) const fn new() -> Self {
        BoundsSaveDebouncer {
            slots: [
                DebounceSlot::new(),
                DebounceSlot::new(),
                DebounceSlot::new(),
                DebounceSlot::new(),
            ],
        }
    }

    fn slot(&self, panel: ExtraPanel) -> &DebounceSlot {
        let idx = match panel {
            ExtraPanel::Deck => 0,
            ExtraPanel::Opp => 1,
            ExtraPanel::Bg => 2,
            ExtraPanel::Arena => 3,
        };
        &self.slots[idx]
    }

    /// 一个 Moved / Resized 事件：代际 +1。返回 `true` = 当前没有在途定时器，调用方起一个。
    pub(crate) fn note_event(&self, panel: ExtraPanel) -> bool {
        self.slot(panel).note_event()
    }

    /// 当前代际（定时器每轮起睡前记下）。生产路径的定时器直接用 [`DebounceSlot`]（`settle_slot_timer`），
    /// 这两个按面板的委托只给用例用。
    #[cfg(test)]
    pub(crate) fn generation(&self, panel: ExtraPanel) -> u64 {
        self.slot(panel).generation()
    }

    /// 定时器睡醒的结论（[`DebounceSlot::settle`]）：`seen` 之后没有新事件 → [`BoundsSettle::Save`]；
    /// 有新事件 → [`BoundsSettle::Wait`]（同一个定时器再睡一轮）。
    #[cfg(test)]
    pub(crate) fn settle(&self, panel: ExtraPanel, seen: u64) -> BoundsSettle {
        self.slot(panel).settle(seen)
    }

    /// 同步落过一次之后（关面板）：让在途定时器的这一轮作废（它醒来看到代际变了会再睡一轮，
    /// 窗口已不在就直接退场）。
    pub(crate) fn cancel(&self, panel: ExtraPanel) {
        self.slot(panel).cancel();
    }
}

/// 四个面板共用的落盘防抖器。
static BOUNDS_SAVE: BoundsSaveDebouncer = BoundsSaveDebouncer::new();

/// 面板几何落盘：静止满 500 ms 后写设置（走合并写，不在拖动路径上同步写盘）。
///
/// 真防抖（IR-D-22）：每个面板只有一个在途定时器，见 [`BoundsSaveDebouncer`]。
fn schedule_save_bounds(app: &AppHandle, panel: ExtraPanel) {
    on_panel_geometry_event(&BOUNDS_SAVE, panel, &TauriBoundsSave { app });
}

/// 面板几何落盘的执行面（IR-D-22；A10：替掉钉 `schedule_save_bounds` 与面板 `CloseRequested`
/// 分支的源码锁）。生产接 [`TauriBoundsSave`]，测试接记录型替身。
trait BoundsSaveEffects {
    /// 起该面板的落盘定时器：[`settle_bounds_timer`] 等到静止，随后 `save_now`。
    fn start_timer(&self, panel: ExtraPanel);
    /// 立即读当前几何写设置（[`save_panel_bounds_now`]）。
    fn save_now(&self, panel: ExtraPanel);
    /// 记「用户关闭」：随后的 `Destroyed` 不补建。
    fn note_user_close(&self, panel: ExtraPanel);
}

/// 一个 Moved / Resized 事件：只有当前没有在途定时器才起一个（真防抖）；已有在途的，
/// 它醒来看到代际变了会再睡一轮。
fn on_panel_geometry_event(
    debouncer: &BoundsSaveDebouncer,
    panel: ExtraPanel,
    fx: &impl BoundsSaveEffects,
) {
    if debouncer.note_event(panel) {
        fx.start_timer(panel);
    }
}

/// 落盘定时器的循环体：每轮记下代际、睡一觉，期间来过新事件就再睡一轮；静止了才返回。
async fn settle_bounds_timer<F>(
    debouncer: &BoundsSaveDebouncer,
    panel: ExtraPanel,
    sleep: impl FnMut() -> F,
) where
    F: std::future::Future<Output = ()>,
{
    settle_slot_timer(debouncer.slot(panel), sleep).await;
}

/// 一个防抖槽的定时器循环体（面板落盘与主窗最小尺寸重算共用）：每轮记下代际、睡一觉，期间来过新事件就
/// 再睡一轮；静止了才返回。
async fn settle_slot_timer<F>(slot: &DebounceSlot, mut sleep: impl FnMut() -> F)
where
    F: std::future::Future<Output = ()>,
{
    loop {
        let seen = slot.generation();
        sleep().await;
        if slot.settle(seen) == BoundsSettle::Save {
            return;
        }
    }
}

/// 用户关面板（[`CloseRequestPlan::UserClose`]）：记下用户关闭（随后的 `Destroyed` 不补建），
/// 同步落一次几何（IR-D-22，TS 同：拖完 500 ms 内就关，最后的位置也不丢），在途的防抖定时器随之
/// 作废这一轮。
fn on_panel_user_close(
    debouncer: &BoundsSaveDebouncer,
    panel: ExtraPanel,
    fx: &impl BoundsSaveEffects,
) {
    fx.note_user_close(panel);
    debouncer.cancel(panel);
    fx.save_now(panel);
}

/// 生产的 [`BoundsSaveEffects`]。
struct TauriBoundsSave<'a> {
    app: &'a AppHandle,
}

impl BoundsSaveEffects for TauriBoundsSave<'_> {
    fn start_timer(&self, panel: ExtraPanel) {
        let handle = self.app.clone();
        tauri::async_runtime::spawn(async move {
            settle_bounds_timer(&BOUNDS_SAVE, panel, || {
                tokio::time::sleep(std::time::Duration::from_millis(EXTRA_PANEL_BOUNDS_SAVE_MS))
            })
            .await;
            save_panel_bounds_now(&handle, panel);
        });
    }

    fn save_now(&self, panel: ExtraPanel) {
        save_panel_bounds_now(self.app, panel);
    }

    fn note_user_close(&self, panel: ExtraPanel) {
        if let Some(ctx) = self.app.try_state::<AppContext>() {
            ctx.recovery()
                .note_user_close(hm_domain::policy::LostWindow::Panel(panel));
        }
    }
}

/// 立即把面板当前几何写进设置（合并写 + 排一次落盘）。窗口已不在就什么也不做。
///
/// 也在面板的 `CloseRequested` 里（主线程）同步调一次：窗口 getter 在主线程上直接执行、
/// 不经事件循环往返；写盘本身仍由 [`crate::bus::schedule_settings_flush`] 在锁外排队。
fn save_panel_bounds_now(app: &AppHandle, panel: ExtraPanel) {
    let Some(win) = app.get_webview_window(panel.label()) else {
        return;
    };
    let Some((b, anchor)) = current_bounds(&win) else {
        return;
    };
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    if record_panel_bounds(&ctx, panel, b, Some(anchor)) {
        crate::bus::schedule_settings_flush(app);
    }
}

/// 把面板几何合并写进设置（只改内存，落盘由调用方排队）。返回是否写了。
///
/// 按「此刻到达」领号、经 [`AppContext::write_settings_ordered`] 的合并写（IR-D-17-r1）：剔除与记账
/// 在同一次持锁内完成。以前直接 `set_deferred`、不领号不记账——更早到达、命令体却排在后面的同键
/// 写不会被剔除，会把刚关掉的面板的几何盖回去。
fn record_panel_bounds(
    ctx: &AppContext,
    panel: ExtraPanel,
    b: SavedBounds,
    anchor: Option<PhysAnchor>,
) -> bool {
    record_geometry(
        ctx,
        panel.bounds_setting_key(),
        panel_bounds_value(b, anchor),
    )
}

/// 一个几何键的合并写（面板 / 主窗共用，见 [`record_panel_bounds`]）。返回是否写了。
fn record_geometry(ctx: &AppContext, key: &str, value: Value) -> bool {
    let mut patch = serde_json::Map::new();
    patch.insert(key.to_string(), value);
    let seq = ctx.settings_order().fresh();
    // 合并写只改内存、不写盘，不会失败
    ctx.write_settings_ordered(&mut patch, seq, true)
        .unwrap_or(false)
}

/// 把主窗当前几何合并写进设置（外审 UI2；只改内存，落盘由调用方排队 / 退出清理时一并写）。返回是否写了。
///
/// 最小化 / 最大化 / 全屏时不记：最小化在 Windows 上报 -32000 的位置；最大化记下的是整块工作区，下次启动会恢复成
/// 一扇铺满却不是最大化的窗。问的是主线程（窗口 getter 与显示器列表）：**不得在 [`AppContext::with`] 闭包里调**。
pub fn record_main_bounds(app: &AppHandle) -> bool {
    let Some(win) = main_window(app) else {
        return false;
    };
    if win.is_minimized().unwrap_or(true)
        || win.is_maximized().unwrap_or(true)
        || win.is_fullscreen().unwrap_or(false)
    {
        return false;
    }
    let Some((b, anchor)) = current_bounds(&win) else {
        return false;
    };
    let sig = display_fingerprint(&display_signature(app));
    let Some(ctx) = app.try_state::<AppContext>() else {
        return false;
    };
    record_geometry(&ctx, MAIN_BOUNDS_KEY, main_bounds_value(b, anchor, &sig))
}

/// 启动时摆主窗（外审 UI2）：主窗由 `tauri.conf.json` 建成 1000×700 居中、尚未显示；这里按上次记下的几何复位，
/// 或按主屏工作区夹取尺寸后居中——1080p@150%、1366×768@125% 这类工作区比出厂尺寸还小的屏上不再伸出屏幕。
/// Ready 回调（主线程）里、显示之前调；读不到显示器时不动（保持 tauri.conf 的居中）。
pub fn place_main_window(app: &AppHandle) {
    let Some(win) = main_window(app) else {
        return;
    };
    let displays = display_signature(app);
    if displays.is_empty() {
        return;
    }
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let (saved, anchor, sig) = ctx.read_settings(|c| {
        let v = c.settings.get(MAIN_BOUNDS_KEY);
        (
            SavedBounds::from_value(v),
            PhysAnchor::from_value(v),
            v.and_then(|v| v.get("sig"))
                .and_then(Value::as_str)
                .map(str::to_owned),
        )
    });
    let frame = window_frame(&win).unwrap_or(MAIN_WIN_FRAME_FALLBACK);
    let placement = resolve_main_window_placement(
        saved,
        anchor,
        sig.as_deref(),
        &displays,
        &primary_work_area(app),
        frame,
    );
    // 审阅 A09：先按目标屏放下最小尺寸，再设尺寸 / 位置——顺序反了，系统按 tauri.conf 的 820×520 把窗顶回去、
    // 伸出小屏高 DPI / 竖屏的工作区
    apply_main_min_size(&win, placement.min());
    match placement {
        MainPlacement::Center { width, height, .. } => {
            if let Err(e) = win.set_size(LogicalSize::new(width, height)) {
                tracing::warn!("[windows] 主窗按工作区设尺寸失败：{e}");
            }
            if let Err(e) = win.center() {
                tracing::warn!("[windows] 主窗居中失败：{e}");
            }
        }
        MainPlacement::At {
            anchor,
            width,
            height,
            ..
        } => {
            // 先按物理像素摆到原屏，再按逻辑尺寸设（换屏后按新屏缩放，同面板 IR2-J-05）
            if let Err(e) = win.set_position(PhysicalPosition::new(anchor.x, anchor.y)) {
                tracing::warn!("[windows] 主窗复位到上次位置失败：{e}");
            }
            if let Err(e) = win.set_size(LogicalSize::new(width, height)) {
                tracing::warn!("[windows] 主窗复位到上次尺寸失败：{e}");
            }
        }
    }
}

/// 上次设给主窗的最小内尺寸（逻辑）；`None` = 还没设过（`tauri.conf.json` 的 820×520）。叶子锁：持锁只读写这一格，
/// 不碰窗口、不取别的锁。
static MAIN_MIN_APPLIED: Mutex<Option<(f64, f64)>> = Mutex::new(None);

/// 主窗最小尺寸重算的防抖槽（审阅 A09）：拖窗时 Moved 连发只起一个定时器（同面板落盘的 [`DebounceSlot`]）。
static MAIN_MIN_REFIT: DebounceSlot = DebounceSlot::new();

/// 把主窗最小内尺寸设成 `min`（逻辑，审阅 A09）。与上次设的相同就不碰窗口：tao 设最小尺寸会顺手按当前尺寸
/// `set_inner_size` 一次（还会清掉最大化标记），挪窗途中不该反复折腾。设失败不记账，下一拍重试。
fn apply_main_min_size<R: tauri::Runtime>(win: &WebviewWindow<R>, min: (f64, f64)) {
    {
        let mut last = crate::supervise::lock_recover(&MAIN_MIN_APPLIED).0;
        if *last == Some(min) {
            return;
        }
        *last = Some(min);
    }
    match win.set_min_size(Some(LogicalSize::new(min.0, min.1))) {
        Ok(()) => tracing::info!("[windows] 主窗最小内尺寸 {}×{}（逻辑）", min.0, min.1),
        Err(e) => {
            *crate::supervise::lock_recover(&MAIN_MIN_APPLIED).0 = None;
            tracing::warn!("[windows] 主窗最小尺寸设置失败：{e}");
        }
    }
}

/// 主窗最小内尺寸跟着所在屏走（审阅 A09）：按 `current_monitor`（与窗口相交最多的屏）的工作区重算
/// [`main_effective_min_inner`]，变了才 `set_min_size`——拖到竖屏副屏 / 小屏高 DPI 屏时往下让，回到大屏恢复
/// 820×520。窗口大于目标屏工作区时一并缩入可用范围；能放下的窗口允许正常拖动、跨屏摆放。
/// 最小化（Windows 报 -32000 的位置）/ 最大化 / 全屏时不动：tao 设最小尺寸会清掉最大化标记、把窗
/// 还原；还原那一下的 Resized / Moved 会再来一拍。读不到显示器不动。
///
/// 问的是主线程（窗口 getter）：**不得在 [`AppContext::with`] 闭包里调**。
pub fn sync_main_min_size(app: &AppHandle) {
    let Some(win) = main_window(app) else {
        return;
    };
    if win.is_minimized().unwrap_or(true)
        || win.is_maximized().unwrap_or(true)
        || win.is_fullscreen().unwrap_or(true)
    {
        return;
    }
    let Ok(Some(monitor)) = win.current_monitor() else {
        return;
    };
    let frame = window_frame(&win).unwrap_or(MAIN_WIN_FRAME_FALLBACK);
    let area = monitor_area(&monitor);
    let scale = monitor.scale_factor();
    let min = main_effective_min_inner(&area.work, frame);
    apply_main_min_size(&win, min);
    let Some((bounds, anchor)) = current_bounds(&win) else {
        return;
    };
    let outer = (bounds.w + frame.0, bounds.h + frame.1);
    if outer.0 <= area.work.width && outer.1 <= area.work.height {
        return;
    }
    let fit = fit_bounds_to_work_area(
        f64::from(anchor.x) / scale,
        f64::from(anchor.y) / scale,
        outer.0,
        outer.1,
        &area.work,
        min.0 + frame.0,
        min.1 + frame.1,
    );
    if let Err(e) = win.set_size(LogicalSize::new(fit.width - frame.0, fit.height - frame.1)) {
        tracing::warn!("[windows] 主窗缩入目标屏失败：{e}");
        return;
    }
    if let Err(e) = win.set_position(PhysicalPosition::new(
        px_of(fit.x * scale),
        px_of(fit.y * scale),
    )) {
        tracing::warn!("[windows] 主窗移入目标屏失败：{e}");
    }
}

/// 主窗 Moved / Resized / ScaleFactorChanged（审阅 A09，[`MainWindowEventPlan::RefitMinSize`]）：真防抖（同面板
/// 落盘 IR-D-22）——一阵事件只起一个定时器，静止满 [`MAIN_MIN_SIZE_REFIT_MS`] 后排回主线程做
/// [`sync_main_min_size`]。不在事件回调里直接设：`ScaleFactorChanged` 在 `WM_DPICHANGED` 处理途中同步派发，
/// 这时 `set_min_size`（内含 `SetWindowPos`）会重入；拖动的模态循环里也不该每个 Moved 都碰窗口。
fn schedule_main_min_size_refit(app: &AppHandle) {
    if !MAIN_MIN_REFIT.note_event() {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        settle_slot_timer(&MAIN_MIN_REFIT, || {
            tokio::time::sleep(std::time::Duration::from_millis(MAIN_MIN_SIZE_REFIT_MS))
        })
        .await;
        let app = handle.clone();
        if let Err(e) = handle.run_on_main_thread(move || {
            crate::supervise::guard_main("主窗最小尺寸重算", || sync_main_min_size(&app));
        }) {
            tracing::warn!("[windows] 主窗最小尺寸重算排不进主线程：{e}");
        }
    });
}

/// 窗口非客户区（外框 − 内尺寸，按窗口所在屏的缩放换成逻辑像素）；读不到或量出 0 高（无边框 / WM 不报）时 `None`。
fn window_frame<R: tauri::Runtime>(win: &WebviewWindow<R>) -> Option<(f64, f64)> {
    let scale = win.scale_factor().ok()?;
    let outer = win.outer_size().ok()?;
    let inner = win.inner_size().ok()?;
    let fw = f64::from(outer.width.saturating_sub(inner.width)) / scale;
    let fh = f64::from(outer.height.saturating_sub(inner.height)) / scale;
    (fh > 0.0).then_some((fw, fh))
}

/// 窗口当前几何：逻辑四项（按窗口自己所在屏的缩放）+ 物理左上角（IR2-J-05）。
fn current_bounds<R: tauri::Runtime>(win: &WebviewWindow<R>) -> Option<(SavedBounds, PhysAnchor)> {
    let scale = win.scale_factor().ok()?;
    let pos = win.outer_position().ok()?;
    let size = win.inner_size().ok()?;
    Some((
        SavedBounds {
            x: f64::from(pos.x) / scale,
            y: f64::from(pos.y) / scale,
            w: f64::from(size.width) / scale,
            h: f64::from(size.height) / scale,
        },
        PhysAnchor { x: pos.x, y: pos.y },
    ))
}

/// 按 `extraWindows` 开关建 / 拆四个面板（TS `syncExtraWindows`）。
///
/// # Errors
///
/// 任一面板建不出来时返回第一个错误；其余面板照常处理（一个失败不该整组瘫痪）。
pub fn sync_extra_windows(app: &AppHandle) -> Result<(), WindowError> {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return Err(WindowError::NoContext);
    };
    if !ctx.read_settings(|c| c.settings.flag("extraWindows")) {
        destroy_extra_windows(app);
        crate::overlay::update_overlay_visibility(app);
        return Ok(());
    }
    let mut first_err = None;
    for panel in EXTRA_PANELS {
        if let Err(e) = create_extra_panel_window(app, panel) {
            tracing::warn!("[windows] 面板 {} 创建失败：{e}", panel.label());
            first_err.get_or_insert(e);
        }
    }
    crate::overlay::update_overlay_visibility(app);
    match first_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// 四个面板的边界**先收齐再一次原子写**（M-16），随后逐个销毁（TS `destroyExtraWindows`）。
pub fn destroy_extra_windows<R: tauri::Runtime>(app: &AppHandle<R>) {
    let mut patch = serde_json::Map::new();
    let mut open = Vec::new();
    for panel in EXTRA_PANELS {
        let Some(win) = app.get_webview_window(panel.label()) else {
            continue;
        };
        if let Some((b, anchor)) = current_bounds(&win) {
            patch.insert(
                panel.bounds_setting_key().to_string(),
                panel_bounds_value(b, Some(anchor)),
            );
        }
        open.push(win);
    }
    if let Some(ctx) = app.try_state::<AppContext>() {
        if !patch.is_empty() {
            if let Err(e) = ctx.write_settings(&patch) {
                tracing::warn!("[windows] 面板几何落盘失败：{e}");
            }
        }
        // 我方主动销毁：随后的 Destroyed 不补建（AR-10）
        let mut recovery = ctx.recovery();
        for panel in EXTRA_PANELS {
            if app.get_webview_window(panel.label()).is_some() {
                recovery.note_owned_close(hm_domain::policy::LostWindow::Panel(panel));
            }
        }
    }
    for win in open {
        destroy_window(&win);
    }
}

/// Windows 最终退出回调中的 WebView 收尾，必须在主线程、所有业务清理之后调用。
/// `Window::destroy` 只排队，此时事件循环已停止，不能靠它释放剩余 WebView2 控制器。
/// `Webview::close` 在主线程直接执行；逐窗隔离异常，不让一扇窗阻断其它窗的释放。
#[cfg(windows)]
pub(crate) fn close_webviews_on_exit<R: tauri::Runtime>(app: &AppHandle<R>) {
    for (label, window) in app.webview_windows() {
        crate::supervise::guard_main("退出时关闭 WebView", || {
            let webview: &tauri::Webview<R> = window.as_ref();
            if let Err(error) = webview.close() {
                // 业务日志已经关闭；仍保留进程 stderr 中的退出诊断。
                eprintln!("[shutdown] WebView {label} 关闭失败：{error}");
            }
        });
    }
}

/// 当前显示器布局（物理几何 + 缩放，枚举顺序 = tao 建窗时挑屏的顺序；读不到给空表）。
///
/// 问的是主线程（`available_monitors` 是跨线程 getter）：**不得在 [`AppContext::with`] 闭包里调**。
fn display_signature(app: &AppHandle) -> Vec<DisplaySig> {
    let Some(win) = main_window(app).or_else(|| overlay_window(app)) else {
        return Vec::new();
    };
    win.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let wa = m.work_area();
            DisplaySig {
                x: m.position().x,
                y: m.position().y,
                width: m.size().width,
                height: m.size().height,
                work_x: wa.position.x,
                work_y: wa.position.y,
                work_width: wa.size.width,
                work_height: wa.size.height,
                scale_bits: m.scale_factor().to_bits(),
            }
        })
        .collect()
}

/// 显示器增删 / 分辨率 / 缩放变了：悬浮层重贴跟窗目标、独立面板重新夹进工作区、主窗最小尺寸重算（审阅 A09）
/// （TS `main.ts:1046 refitOverlayDisplay`，挂在 `screen` 的三个事件上；这里由进程探测那一拍轮询，CR-54）。
pub fn refit_on_display_change(app: &AppHandle) -> bool {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return false;
    };
    if ctx.with(|c| c.is_quitting) {
        return false;
    }
    let sig = display_signature(app);
    // 毒化照用（IR2-J-09）：基线只是上一次的显示器指纹，旧实现毒化后恒判「没变」、整会话不再重排
    let changed = crate::supervise::lock_recover(&ctx.runtime().display_watch)
        .0
        .observe(sig);
    if changed {
        tracing::info!("[windows] 显示器布局变化，重贴悬浮层、重排独立面板并重算主窗最小尺寸");
        crate::overlay::apply_overlay_geometry(app);
        refit_extra_windows_to_displays(app);
        // 审阅 A09：分辨率 / 缩放 / 任务栏变了，主窗最小尺寸按所在屏新工作区重算（窗口没挪也要算）
        sync_main_min_size(app);
    }
    changed
}

/// 显示器增删 / 分辨率变化后：把每个面板按当前坐标重新夹进工作区（M-05）。
///
/// A2-03 / IR2-J-05：每个面板按它**当前所在**的显示器夹（物理左上角定屏，不按逻辑矩形猜），
/// 副屏上的不再被拽回主屏。读不到显示器时不动（旧实现按 1280×720 的兜底主屏夹，会把面板乱挪）。
pub fn refit_extra_windows_to_displays(app: &AppHandle) {
    let displays = display_signature(app);
    if displays.is_empty() {
        return;
    }
    for panel in EXTRA_PANELS {
        let Some(win) = app.get_webview_window(panel.label()) else {
            continue;
        };
        let Some((b, anchor)) = current_bounds(&win) else {
            continue;
        };
        let Some(t) = physical_panel_target(b, anchor, &displays) else {
            continue;
        };
        if t.anchor == anchor
            && (t.logical.width - b.w).abs() < f64::EPSILON
            && (t.logical.height - b.h).abs() < f64::EPSILON
        {
            continue;
        }
        win.set_position(PhysicalPosition::new(t.anchor.x, t.anchor.y))
            .warn_err("[windows] 显示器变化后挪回独立面板");
        win.set_size(LogicalSize::new(t.logical.width, t.logical.height))
            .warn_err("[windows] 显示器变化后重设独立面板尺寸");
    }
}

/// 显隐刷新用到的窗口操作（IR2-H-12：生产是 `WebviewWindow`，单测用计数替身）。
pub(crate) trait VisibilityTarget {
    fn label(&self) -> &str;
    /// 问窗口此刻是否可见（跨线程往返主线程的 getter）。
    fn query_visible(&self) -> bool;
    /// 显示；返回是否成功。
    fn show_window(&self) -> bool;
    /// 隐藏；返回是否成功。
    fn hide_window(&self) -> bool;
}

impl<R: tauri::Runtime> VisibilityTarget for WebviewWindow<R> {
    fn label(&self) -> &str {
        WebviewWindow::label(self)
    }

    fn query_visible(&self) -> bool {
        self.is_visible().unwrap_or(false)
    }

    fn show_window(&self) -> bool {
        self.show().is_ok()
    }

    fn hide_window(&self) -> bool {
        self.hide().is_ok()
    }
}

/// 按策略显隐一个窗口（避免无变化时反复调用）。
///
/// 可见性先读记账（全屏悬浮层在几何缓存里，独立面板在 `RuntimeFlags`），缺失才问窗口（IR2-H-12：
/// 旧实现每次都 `is_visible()`，每次广播对悬浮层 + 每扇面板各一次跨线程往返；AR-09 只把穿透轮询
/// 改成了读缓存）。
pub fn apply_window_visibility(win: &WebviewWindow, should_show: bool) {
    let ctx = win.try_state::<AppContext>();
    apply_visibility_with(win, ctx.as_deref(), should_show);
}

/// [`apply_window_visibility`] 的主体（可注入窗口与上下文）。
pub(crate) fn apply_visibility_with(
    win: &impl VisibilityTarget,
    ctx: Option<&AppContext>,
    should_show: bool,
) {
    use hm_domain::policy::WindowVisibilityAction as A;
    let label = win.label().to_string();
    let visible = ctx
        .and_then(|c| cached_visibility(c, &label))
        .unwrap_or_else(|| win.query_visible());
    match hm_domain::policy::window_visibility_action(should_show, visible) {
        // 显示不抢焦点：悬浮层与独立面板建窗时都设了 focused(false)（面板见 IR2-J-03），
        // tao 的「不聚焦」标记常驻，之后每次 show() 都走 SW_SHOWNOACTIVATE（= Electron showInactive）
        A::Show => {
            if win.show_window() {
                note_visibility(ctx, &label, true);
            }
        }
        A::Hide => {
            if win.hide_window() {
                note_visibility(ctx, &label, false);
            }
        }
        A::None => note_visibility(ctx, &label, visible),
    }
}

/// 记账里的可见性：全屏悬浮层读几何缓存（AR-09），独立面板读 `RuntimeFlags`；别的窗口 / 没记过 `None`。
fn cached_visibility(ctx: &AppContext, label: &str) -> Option<bool> {
    if label == OVERLAY_LABEL {
        return ctx.overlay_geom().map(|g| g.visible);
    }
    let panel = EXTRA_PANELS.into_iter().find(|p| p.label() == label)?;
    ctx.runtime().panel_visibility(panel)
}

/// 显隐之后记账（悬浮层 → 几何缓存，面板 → `RuntimeFlags`；别的窗口不记）。
fn note_visibility(ctx: Option<&AppContext>, label: &str, visible: bool) {
    let Some(ctx) = ctx else {
        return;
    };
    if label == OVERLAY_LABEL {
        ctx.update_overlay_geom(|g| {
            if let Some(geom) = g.as_mut() {
                geom.visible = visible;
            }
        });
    } else if let Some(panel) = EXTRA_PANELS.into_iter().find(|p| p.label() == label) {
        ctx.runtime().note_panel_visibility(panel, Some(visible));
    }
}

#[cfg(test)]
mod tests {
    use super::{
        extra_panel_requested_size, fit_bounds_to_work_area, resolve_extra_panel_bounds,
        resolve_extra_panel_bounds_on_displays, taskbar_flash_spec, SavedBounds, TitleThemeGate,
        EXTRA_WIN_MIN_HEIGHT, EXTRA_WIN_MIN_WIDTH,
    };
    use tauri::Theme;

    /// UI5：标题栏明暗只在变了时设；设失败不记账（下一帧重试）；读到旧设置的那一路后到不覆盖新的。
    #[test]
    fn title_theme_gate_sets_only_on_change_and_never_goes_back() {
        let mut gate = TitleThemeGate::default();
        // 第一次总要设（哪怕是「跟随系统」）
        assert!(gate.admit(1, None));
        gate.note_applied(1, None);
        // 明暗没变：不设，只记修订号
        assert!(!gate.admit(2, None));
        // 换成深色：设
        assert!(gate.admit(3, Some(Theme::Dark)));
        // 设失败（没 note）：下一帧同样的愿望照样放行
        assert!(gate.admit(4, Some(Theme::Dark)));
        gate.note_applied(4, Some(Theme::Dark));
        assert!(!gate.admit(5, Some(Theme::Dark)));
        // 并发的另一路读到的是更旧的设置（修订号 3 < 5）：不回退
        assert!(!gate.admit(3, Some(Theme::Light)));
        assert!(!gate.admit(3, None));
        // 同修订号、不同愿望（同一份设置不会出现，按「不比上次旧」放行）
        assert!(gate.admit(5, Some(Theme::Light)));
        gate.note_applied(5, Some(Theme::Light));
        // 回到跟随系统
        assert!(gate.admit(6, None));
    }
    use hm_core::types::DipRect;
    use hm_domain::policy::{ExtraPanel, MonitorArea};
    use serde_json::json;

    /// r13 w3-switch 切到 WASM 主窗，r15 删掉 TS 主窗（`scripts/lib/mainWindow.mjs`，回退见
    /// `docs/rust/02-装配现状与出包.md` §7.3）。配置里只有主窗一扇窗、label 仍是 [`hm_domain::labels::MAIN_LABEL`]（帧裁剪 / 托盘 /
    /// 单实例 / 深链 / reload 都按 label，不看 URL），url 只能是 WASM 主窗 `index.html`——与 `build.rs` 的
    /// `MAIN_ENTRY` 同一页；悬浮层 / 面板窗运行期建、恒载 hm-ui 悬浮层页（见下面的接线守卫）。
    /// 宿主 CSP 只在 script-src 多 `'wasm-unsafe-eval'`，任何指令都不放行 `'unsafe-eval'` / `'unsafe-inline'`。
    #[test]
    fn tauri_conf_main_window_is_the_wasm_page() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        let windows = conf["app"]["windows"].as_array().expect("app.windows");
        assert_eq!(windows.len(), 1, "tauri.conf.json 只该声明主窗一扇窗");
        assert_eq!(windows[0]["label"], hm_domain::labels::MAIN_LABEL);
        let url = windows[0]["url"].as_str().expect("主窗 url");
        assert_eq!(
            url, "index.html",
            "主窗 url 只能是 WASM 主窗（TS 主窗 renderer/index.html 已在 r15 删除）"
        );
        assert_eq!(super::OVERLAY_PAGE, "overlay.html");
        let csp = conf["app"]["security"]["csp"]
            .as_str()
            .expect("app.security.csp");
        for directive in csp.split(';') {
            let mut parts = directive.split_whitespace();
            let name = parts.next().unwrap_or_default();
            let tokens: Vec<&str> = parts.collect();
            assert!(
                !tokens.contains(&"'unsafe-eval'") && !tokens.contains(&"'unsafe-inline'"),
                "{name} 放行了 unsafe-eval / unsafe-inline"
            );
            assert_eq!(
                tokens.contains(&"'wasm-unsafe-eval'"),
                name == "script-src",
                "'wasm-unsafe-eval' 只许（且必须）出现在 script-src：{name}"
            );
        }
    }

    /// 记录型效果替身共用的步骤表。
    #[derive(Default)]
    struct Steps(std::cell::RefCell<Vec<String>>);

    impl Steps {
        fn push(&self, step: String) {
            self.0.borrow_mut().push(step);
        }

        fn take(&self) -> Vec<String> {
            self.0.take()
        }
    }

    /// 记录型 [`super::MainWindowShowEffects`]：`present` = 主窗在不在。
    struct ShowRecorder {
        present: bool,
        steps: Steps,
    }

    impl super::MainWindowShowEffects for ShowRecorder {
        fn raise(&self) -> bool {
            self.steps.push("raise".to_string());
            self.present
        }

        fn after_shown(&self) {
            self.steps.push("clipboard".to_string());
        }
    }

    /// A2-12：主窗显示之后要补扫剪贴板、重算轮询节拍（TS `mainWin.on('show')`）；主窗不在就不补。
    /// A10：经效果替身断言调用序列，替掉钉 `show_main_window` 函数体的源码锁。
    #[test]
    fn show_main_window_resyncs_the_clipboard_watch() {
        for (present, want) in [(true, &["raise", "clipboard"][..]), (false, &["raise"][..])] {
            let fx = ShowRecorder {
                present,
                steps: Steps::default(),
            };
            super::show_main_window_steps(&fx);
            assert_eq!(fx.steps.take(), want, "主窗在不在：{present}");
        }
    }

    /// A2-17（CR-53 接线）：主窗 `Destroyed` 必须走 `on_main_window_closed`（悬浮层与独立面板一并
    /// 销毁），得到焦点停闪，其余事件不管。A10：分流抽成 `main_window_event_plan`，回调对它穷尽
    /// match；收尾本身的行为由 `wiring_tests::main_window_destroyed_tears_down_overlay_and_panels`
    /// 在 MockRuntime 下断言。
    #[test]
    fn main_window_destroyed_event_routes_to_teardown() {
        use super::{main_window_event_plan as plan, MainWindowEventPlan as P};
        use tauri::WindowEvent as E;
        assert!(
            matches!(plan(&E::Destroyed), P::TearDown),
            "主窗销毁没有收尾（CR-53）"
        );
        assert!(matches!(plan(&E::Focused(true)), P::StopFlash));
        assert!(matches!(plan(&E::Focused(false)), P::Ignore));
        assert!(matches!(plan(&E::ThemeChanged(Theme::Dark)), P::Ignore));
    }

    /// 审阅 A09：主窗挪动 / 改尺寸 / 换缩放都走「防抖后重算最小尺寸」。`ScaleFactorChanged` 是
    /// `#[non_exhaustive]`，tauri 之外造不出来；它与 `Moved` / `Resized` 在 `main_window_event_plan` 的同一个
    /// 或模式分支里，这里断言的两个事件覆盖该分支。
    #[test]
    fn main_window_geometry_events_route_to_min_size_refit() {
        use super::{main_window_event_plan as plan, MainWindowEventPlan as P};
        use tauri::WindowEvent as E;
        assert!(
            matches!(
                plan(&E::Moved(tauri::PhysicalPosition::new(10, 20))),
                P::RefitMinSize
            ),
            "拖到另一块屏后最小尺寸没有按新屏重算（A09）"
        );
        assert!(
            matches!(
                plan(&E::Resized(tauri::PhysicalSize::new(800, 500))),
                P::RefitMinSize
            ),
            "最大化还原后最小尺寸没有补算（A09）"
        );
    }

    /// 审阅 A09：主窗最小尺寸重算与面板落盘共用 `DebounceSlot`——一阵 Moved 只起一个定时器，
    /// 睡着期间又动过就再睡一轮，静止了才重算；重算完再动又能起新的。
    #[test]
    fn main_min_size_refit_is_debounced_per_burst() {
        use super::{BoundsSettle, DebounceSlot};
        let slot = DebounceSlot::new();
        let spawned = (0..100).filter(|_| slot.note_event()).count();
        assert_eq!(spawned, 1, "一阵拖窗只留一个重算定时器");
        let seen = slot.generation();
        assert!(!slot.note_event(), "在途定时器还在，不再起新的");
        assert_eq!(slot.settle(seen), BoundsSettle::Wait);
        let seen = slot.generation();
        assert_eq!(slot.settle(seen), BoundsSettle::Save);
        assert!(slot.note_event(), "上一轮已退场，下一次挪窗要起新的定时器");
    }

    /// 记录型 [`super::BoundsSaveEffects`]。
    #[derive(Default)]
    struct BoundsRecorder(Steps);

    impl super::BoundsSaveEffects for BoundsRecorder {
        fn start_timer(&self, panel: ExtraPanel) {
            self.0.push(format!("timer {}", panel.label()));
        }

        fn save_now(&self, panel: ExtraPanel) {
            self.0.push(format!("save {}", panel.label()));
        }

        fn note_user_close(&self, panel: ExtraPanel) {
            self.0.push(format!("user-close {}", panel.label()));
        }
    }

    /// IR-D-22：面板几何「500 ms 防抖」是真防抖——一阵 Moved / Resized 只起一个定时器（旧实现每个事件
    /// 各起一个任务，拖 3 s ≈ 180 个），定时器睡着期间来过事件就再睡一轮、静止了才返回落盘；关面板
    /// （`CloseRequested` 放行）时记用户关闭、同步落一次几何，在途定时器这一轮作废。A10：经效果替身与
    /// 注入的睡眠驱动，替掉钉 `schedule_save_bounds` / `CloseRequested` 分支的源码锁；防抖器本身见
    /// `bounds_save_debouncer_lands_once_per_burst`。
    #[tokio::test]
    async fn panel_bounds_save_is_debounced_and_flushed_on_close() {
        use super::{
            on_panel_geometry_event, on_panel_user_close, settle_bounds_timer, BoundsSaveDebouncer,
            BoundsSettle,
        };
        let d = BoundsSaveDebouncer::new();
        let p = ExtraPanel::Deck;
        let fx = BoundsRecorder::default();
        for _ in 0..100 {
            on_panel_geometry_event(&d, p, &fx);
        }
        let timer = format!("timer {}", p.label());
        assert_eq!(
            fx.0.take(),
            std::slice::from_ref(&timer),
            "一阵拖动只起一个定时器"
        );
        // 定时器：第一觉期间又来了事件 → 再睡一轮；第二觉静止 → 返回（随后落盘）
        let mut naps = 0;
        settle_bounds_timer(&d, p, || {
            naps += 1;
            if naps == 1 {
                on_panel_geometry_event(&d, p, &fx);
            }
            std::future::ready(())
        })
        .await;
        assert_eq!(naps, 2, "睡着期间来过事件要再睡一轮");
        assert!(
            fx.0.take().is_empty(),
            "定时器在途，睡着期间的事件不另起定时器"
        );
        // 定时器退场后再动：起新的
        on_panel_geometry_event(&d, p, &fx);
        assert_eq!(fx.0.take(), [timer]);
        // 关面板：记用户关闭、同步落一次，在途定时器这一轮作废
        let seen = d.generation(p);
        on_panel_user_close(&d, p, &fx);
        assert_eq!(
            fx.0.take(),
            [
                format!("user-close {}", p.label()),
                format!("save {}", p.label())
            ]
        );
        assert_eq!(
            d.settle(p, seen),
            BoundsSettle::Wait,
            "关面板后在途定时器不再落旧几何"
        );
    }

    /// IR-D-17-r1：面板几何的即时写（拖动防抖到点 / 关面板时的 `save_panel_bounds_now`）也要按
    /// 「此刻到达」领号记账。复现：更早到达的同键写（号先领）命令体排在后面，期间关面板先把当前几何
    /// 写了进去——旧实现直接 `set_deferred`、不领号不记账，那次更早的写照写不误，最后留下的是旧几何。
    #[test]
    fn panel_bounds_writes_are_sequenced_by_arrival() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ctx = crate::context::test_context(dir.path());
        let key = ExtraPanel::Deck.bounds_setting_key();
        let fp = "set_setting|main|early-bounds".to_string();
        ctx.settings_order().issue(fp.clone());
        let now = SavedBounds {
            x: 10.0,
            y: 20.0,
            w: 300.0,
            h: 400.0,
        };
        assert!(super::record_panel_bounds(
            &ctx,
            ExtraPanel::Deck,
            now,
            None
        ));
        // 更早到达的那次写这才跑到：同键已被更晚的写覆盖 → 剔除，整个补丁作废
        let seq = ctx.settings_order().claim(&fp);
        let mut stale = serde_json::Map::new();
        stale.insert(
            key.to_string(),
            json!({"x": 1.0, "y": 2.0, "w": 3.0, "h": 4.0}),
        );
        assert!(
            !ctx.write_settings_ordered(&mut stale, seq, true)
                .expect("合并写"),
            "更早到达的同键写不得盖回去"
        );
        ctx.read_settings(|c| assert_eq!(c.settings.get(key), Some(&now.to_value())));
    }

    /// IR2-J-02 / IR2-J-03：全屏悬浮层**点击不激活**（`focusable(false)`，Windows 上即
    /// `WS_EX_NOACTIVATE`：未锁定时点面板会抢走炉石前台，Alt+F4 关掉的是悬浮层）且**显示不激活**
    /// （`focused(false)`）；独立面板显示不激活（否则每次重新显示都走 `SW_SHOW`：抢炉石前台或让任务栏
    /// 按钮闪烁），但**仍可聚焦**（搜索框、键盘导航只放在面板窗）。A10：两个建窗函数只经
    /// `FocusSpec::apply` 设焦点（T），这里断言取值，替掉钉 builder 链的源码锁。
    #[test]
    fn overlay_and_panel_windows_do_not_steal_focus() {
        use super::{FocusSpec, OVERLAY_FOCUS, PANEL_FOCUS};
        assert_eq!(
            OVERLAY_FOCUS,
            FocusSpec {
                focusable: false,
                focused: false
            }
        );
        assert_eq!(
            PANEL_FOCUS,
            FocusSpec {
                focusable: true,
                focused: false
            }
        );
    }

    /// IR2-J-02：全屏悬浮层的关闭请求一律拦下（放行 = 销毁后 400 ms 补建，钉住的大图 / 展开的弹层
    /// 全丢）；独立面板照常放行并记为用户关闭（TS 同，随后的 `Destroyed` 不补建）。
    /// 事件回调绑死 `AppHandle<Wry>`、MockRuntime 也不派发窗口事件：这里断言分流决策本身。
    #[test]
    fn overlay_close_request_is_prevented_panels_close_as_user() {
        use super::{close_request_plan, CloseRequestPlan};
        assert_eq!(close_request_plan(None), CloseRequestPlan::Prevent);
        for p in hm_domain::policy::EXTRA_PANELS {
            assert_eq!(close_request_plan(Some(p)), CloseRequestPlan::UserClose(p));
        }
        // 分流结论即上表；`CloseRequested` 回调按它 `match`（Prevent → prevent_close、UserClose → 记用户关闭），
        // 回调那一跳 MockRuntime 不派发窗口事件，归 Windows 真机清单（A10：源码锁已删）
    }

    /// IR2-D-01：`ProcessFailed` 的路由——Windows 回调（建窗 / 接线时挂上，COM 回调归真机清单）交给
    /// `on_render_process_failed`；后者按窗口类别给出 reload / 重建 / 停写 / 不处理（伪造事件驱动，
    /// MockRuntime 下 reload / destroy 是空实现）。状态机本身见 `policy::tests`。
    #[test]
    fn render_process_failure_is_wired_and_routed_by_window() {
        use hm_domain::policy::{process_failed_kind as k, LostWindow, RenderFailurePlan as P};
        let (app, _dir) = crate::test_support::mock_app_with_ctx(&["main", "overlay", "panel-opp"]);
        let crash = hm_domain::policy::RenderProcessFailure {
            kind: k::RENDER_PROCESS_EXITED,
            reason: Some(3),
            exit_code: Some(1),
        };
        assert_eq!(
            super::on_main_navigation_completed(app.handle(), true, false),
            None
        );
        assert_eq!(
            super::on_main_navigation_completed(app.handle(), false, true),
            None
        );
        assert_eq!(
            super::on_render_process_failed(app.handle(), "overlay", crash),
            P::Rebuild(LostWindow::Overlay)
        );
        assert_eq!(
            super::on_render_process_failed(app.handle(), "panel-opp", crash),
            P::Rebuild(LostWindow::Panel(ExtraPanel::Opp))
        );
        assert!(matches!(
            super::on_render_process_failed(app.handle(), "main", crash),
            P::ReloadMain(_)
        ));
        assert_eq!(
            super::on_render_process_failed(app.handle(), "main", crash),
            P::AlreadyPending
        );
        assert_eq!(
            super::on_main_navigation_completed(app.handle(), false, false),
            Some(P::AlreadyPending),
            "载入失败与崩溃共用恢复闸门"
        );
        use tauri::Manager as _;
        // 未响应先停写，保留 30 s 恢复期；有效心跳 / 新订阅可取消到期恢复。
        let hung = hm_domain::policy::RenderProcessFailure {
            kind: k::RENDER_PROCESS_UNRESPONSIVE,
            reason: Some(1),
            exit_code: None,
        };
        let (overlay_channel, _got) = crate::test_support::capture_channel();
        {
            let ctx = app.state::<crate::context::AppContext>();
            assert!(ctx
                .frame_channels()
                .subscribe("overlay", overlay_channel)
                .is_none());
        }
        assert_eq!(
            super::on_render_process_failed(app.handle(), "overlay", hung),
            P::StallStream
        );
        assert_eq!(
            super::on_render_process_failed(app.handle(), "panel-opp", hung),
            P::StallStream,
            "没有订阅：同样的计划，停写落空"
        );
        let snap = app
            .state::<crate::context::AppContext>()
            .frame_channels()
            .diagnostics();
        assert_eq!(snap["windows"]["overlay"]["stalled"], true);
        assert_eq!(snap["windows"]["overlay"]["needResync"], true);
        assert_eq!(snap["windows"]["overlay"]["stalls"], 1);
        assert!(snap["windows"].get("panel-opp").is_none());
        use super::unresponsive::{Wake, Watch};
        use std::time::{Duration, Instant};
        let started = Instant::now();
        let later = |secs| started + Duration::from_secs(secs);
        let ctx = app.state::<crate::context::AppContext>();
        let mut watch = Watch::default();
        let progress = ctx.frame_channels().renderer_progress("overlay");
        assert!(watch.begin(progress, started));
        assert!(
            !watch.begin(progress, later(20)),
            "同次未响应不另起任务或延长期限"
        );
        assert_eq!(
            watch.wake(progress, later(29)),
            Wake::Wait(Duration::from_secs(1))
        );
        assert_eq!(watch.wake(progress, later(30)), Wake::Recover);

        assert!(watch.begin(progress, later(31)));
        let sub = ctx.frame_channels().sub_of("overlay").unwrap();
        assert!(matches!(
            ctx.frame_channels().ack("overlay", sub, 0),
            crate::state::StreamAck::Accepted { .. }
        ));
        let heartbeat = ctx.frame_channels().renderer_progress("overlay");
        assert_eq!(
            watch.wake(heartbeat, later(61)),
            Wake::Stop,
            "有效的零条数心跳也能取消恢复"
        );
        assert!(watch.begin(heartbeat, later(62)));
        ctx.frame_channels().ack("overlay", sub, 0);
        let next = ctx.frame_channels().renderer_progress("overlay");
        assert!(
            !watch.begin(next, later(70)),
            "恢复后再挂起换 episode，复用已有等待任务"
        );
        assert_eq!(
            watch.wake(next, later(92)),
            Wake::Wait(Duration::from_secs(8))
        );
        let (channel, _) = crate::test_support::capture_channel();
        let old = ctx.frame_channels().subscribe("overlay", channel);
        drop(old);
        let reloaded = ctx.frame_channels().renderer_progress("overlay");
        assert_eq!(
            watch.wake(reloaded, later(100)),
            Wake::Stop,
            "新订阅取消旧 episode"
        );
        assert!(watch.begin(reloaded, later(101)));
        watch.destroy();
        assert_eq!(
            watch.wake(reloaded, later(131)),
            Wake::Stop,
            "旧窗口计时器不触碰同名新窗"
        );
        assert!(!watch.begin(reloaded, later(132)));
        let mut fresh = Watch::default();
        assert!(fresh.begin(None, started));
        assert_eq!(
            fresh.wake(None, later(30)),
            Wake::Recover,
            "首帧前永久挂起也能恢复"
        );
        // 真机缺陷 #1：浏览器进程退出 → 整应用重启一次（不 reload、不原地补建），其余 webview 的同一事件不重复
        // （真的重启只在 Windows 上做，MockRuntime 下只验计划）
        let browser = hm_domain::policy::RenderProcessFailure {
            kind: k::BROWSER_PROCESS_EXITED,
            reason: Some(0),
            exit_code: Some(-1),
        };
        assert_eq!(
            super::on_render_process_failed(app.handle(), "panel-opp", browser),
            P::RestartApp
        );
        assert_eq!(
            super::on_render_process_failed(app.handle(), "main", browser),
            P::AlreadyPending
        );
        app.state::<crate::context::AppContext>()
            .with(|c| c.is_quitting = true);
        assert_eq!(
            super::on_render_process_failed(app.handle(), "overlay", crash),
            P::Skip(hm_domain::policy::SKIP_QUITTING)
        );
    }

    /// 最终退出时直接移除 WebView，而不依赖已经停止的窗口事件循环处理 destroy 消息。
    /// MockRuntime 验证 Tauri 管理表与重复调用；真实控制器释放由 Windows 原生 smoke 验证。
    #[cfg(windows)]
    #[test]
    fn final_exit_closes_every_webview_and_can_be_repeated() {
        use tauri::Manager;

        let (app, _dir) = crate::test_support::mock_app_with_ctx(&[
            "main",
            "overlay",
            "panel-opp",
            "independent-exit-probe",
        ]);
        assert_eq!(app.webview_windows().len(), 4);

        // 已关闭的 WebView 不阻断其它窗口；覆盖窗口名不在固定面板清单里的情况。
        let window = app.get_webview_window("panel-opp").unwrap();
        let view: &tauri::Webview<_> = window.as_ref();
        view.close().unwrap();
        assert_eq!(app.webview_windows().len(), 3);

        super::close_webviews_on_exit(app.handle());
        assert!(app.webview_windows().is_empty());
        super::close_webviews_on_exit(app.handle());
        assert!(app.webview_windows().is_empty());
    }

    /// IR2-D-01 ②：自动重启标记只认整数毫秒（前后空白容忍），坏值当没有。
    #[test]
    fn browser_restart_marker_parses_only_integer_millis() {
        assert_eq!(
            super::parse_browser_restart_marker(Some("1700000000000")),
            Some(1_700_000_000_000)
        );
        assert_eq!(
            super::parse_browser_restart_marker(Some(" 42 \n")),
            Some(42)
        );
        assert_eq!(super::parse_browser_restart_marker(Some("")), None);
        assert_eq!(super::parse_browser_restart_marker(Some("soon")), None);
        assert_eq!(super::parse_browser_restart_marker(None), None);
    }

    /// S-5：崩溃对话框给出路（是 = 立即重启、否 = 保持运行并指路托盘退出），双语、带日志目录。
    #[test]
    fn render_failure_dialog_offers_restart_and_names_logs() {
        let text = super::render_failure_dialog_text(std::path::Path::new("C:\\hm\\logs"));
        assert!(text.contains("是否立即重启 HearthMate"));
        assert!(text.contains("托盘菜单退出"));
        assert!(text.contains("Restart HearthMate now?"));
        assert!(text.contains("C:\\hm\\logs"));
    }

    /// IR2-J-15：切换界面语言后，存活的独立面板窗逐个换成新语言的标题；没开的面板不动。
    /// MockRuntime 的 `set_title` / `title` 是空实现，标题内容在 `extra_panel_titles` 上断言，
    /// 「对每扇存活面板都设了」由返回的扇数断言（`ipc::core` 的 `ApplyLanguage` 接线归 ipc 包）。
    #[test]
    fn language_switch_retitles_live_panel_windows() {
        use tauri::Manager as _;
        let (app, dir) =
            crate::test_support::mock_app_with_ctx(&["main", "panel-deck", "panel-bg"]);
        let locales = dir.path().join("locales-j15");
        std::fs::create_dir_all(&locales).expect("建字典目录");
        // 根因（测试夹具，非实现回归）：`ExtraPanel::{Deck,Bg}::title_fallback()` 分别恰好就是
        // "HearthMate — Deck" / "HearthMate — Battlegrounds"（policy.rs）。`test_context` 的默认
        // `I18n` 是空字典，`extra_panel_titles` 缺键时回落到这两个常量——本用例原先把「切换后」的
        // 字典值也写成同样的字符串，导致「切换前」（走 fallback）与「切换后」（走字典）逐字节相同，
        // `assert_ne!` 恒假，与 `retitle_extra_panels` / `extra_panel_titles` 的实现无关。改成与
        // fallback 不同的文案，真正验证「换了字典就换了标题」。
        std::fs::write(
            locales.join("en-US.json"),
            r#"{"win.extraDeckTitle":"HearthMate — Deck (EN)","win.extraBgTitle":"HearthMate — Battlegrounds (EN)"}"#,
        )
        .expect("写字典");
        let ctx = app.state::<crate::context::AppContext>();
        let before = super::extra_panel_titles(&ctx);
        ctx.replace_i18n(crate::context::I18n::read(&locales, "en-US"));
        let after = super::extra_panel_titles(&ctx);
        let title = |v: &[(ExtraPanel, String)], p: ExtraPanel| {
            v.iter()
                .find(|(q, _)| *q == p)
                .map(|(_, t)| t.clone())
                .expect("四个面板都有标题")
        };
        assert_ne!(title(&before, ExtraPanel::Deck), "HearthMate — Deck (EN)");
        assert_eq!(title(&after, ExtraPanel::Deck), "HearthMate — Deck (EN)");
        assert_ne!(
            title(&before, ExtraPanel::Bg),
            "HearthMate — Battlegrounds (EN)"
        );
        assert_eq!(
            title(&after, ExtraPanel::Bg),
            "HearthMate — Battlegrounds (EN)"
        );
        assert_eq!(
            super::retitle_extra_panels(app.handle()),
            2,
            "两扇存活的面板都换标题，没开的不算"
        );
    }

    /// 显隐刷新的计数替身：记下跨线程 getter（`is_visible`）与 show / hide 的次数。
    struct CountingWindow {
        label: &'static str,
        visible: std::cell::Cell<bool>,
        getter_calls: std::cell::Cell<usize>,
        shows: std::cell::Cell<usize>,
        hides: std::cell::Cell<usize>,
    }

    impl CountingWindow {
        fn new(label: &'static str, visible: bool) -> Self {
            CountingWindow {
                label,
                visible: std::cell::Cell::new(visible),
                getter_calls: std::cell::Cell::new(0),
                shows: std::cell::Cell::new(0),
                hides: std::cell::Cell::new(0),
            }
        }
    }

    impl super::VisibilityTarget for CountingWindow {
        fn label(&self) -> &str {
            self.label
        }

        fn query_visible(&self) -> bool {
            self.getter_calls.set(self.getter_calls.get() + 1);
            self.visible.get()
        }

        fn show_window(&self) -> bool {
            self.shows.set(self.shows.get() + 1);
            self.visible.set(true);
            true
        }

        fn hide_window(&self) -> bool {
            self.hides.set(self.hides.get() + 1);
            self.visible.set(false);
            true
        }
    }

    /// IR2-H-12：广播之后的显隐刷新（悬浮层 + 四扇独立面板）在可见性记账命中时一次 `is_visible`
    /// 都不问（旧实现每扇窗每次广播一次跨线程往返 = 5 次）；显 / 隐照常下发、记账随之更新。
    #[test]
    fn visibility_refresh_reads_the_cache_instead_of_asking_windows() {
        use super::apply_visibility_with;
        let dir = tempfile::tempdir().expect("临时目录");
        let ctx = crate::context::test_context(dir.path());
        // 建窗时的记账：悬浮层几何缓存（visible = false）、面板「隐藏」
        ctx.update_overlay_geom(|g| {
            *g = Some(hm_domain::policy::OverlayGeom::from_logical(
                &wa(),
                1.0,
                false,
            ));
        });
        for p in hm_domain::policy::EXTRA_PANELS {
            ctx.runtime().note_panel_visibility(p, Some(false));
        }
        let windows: Vec<CountingWindow> = std::iter::once("overlay")
            .chain(hm_domain::policy::EXTRA_PANELS.iter().map(|p| p.label()))
            .map(|l| CountingWindow::new(l, false))
            .collect();
        for round in [true, true, false, false, true] {
            for w in &windows {
                apply_visibility_with(w, Some(&ctx), round);
            }
        }
        for w in &windows {
            assert_eq!(w.getter_calls.get(), 0, "{} 问了窗口可见性", w.label);
            assert_eq!(w.shows.get(), 2, "{}：两次由隐到显", w.label);
            assert_eq!(w.hides.get(), 1, "{}：一次由显到隐", w.label);
        }
        assert_eq!(ctx.overlay_geom().map(|g| g.visible), Some(true));
        assert_eq!(ctx.runtime().panel_visibility(ExtraPanel::Deck), Some(true));
    }

    /// IR2-H-12：记账缺失（窗口刚销毁重建、未知窗口）时才问窗口，问过就记下，下一次不再问。
    #[test]
    fn visibility_refresh_asks_the_window_only_when_the_cache_is_missing() {
        use super::apply_visibility_with;
        let dir = tempfile::tempdir().expect("临时目录");
        let ctx = crate::context::test_context(dir.path());
        let w = CountingWindow::new("panel-opp", true);
        assert_eq!(ctx.runtime().panel_visibility(ExtraPanel::Opp), None);
        apply_visibility_with(&w, Some(&ctx), true);
        assert_eq!(w.getter_calls.get(), 1, "记账缺失：问一次");
        assert_eq!(w.shows.get(), 0, "本来就可见：不重复 show");
        assert_eq!(ctx.runtime().panel_visibility(ExtraPanel::Opp), Some(true));
        apply_visibility_with(&w, Some(&ctx), true);
        assert_eq!(w.getter_calls.get(), 1, "记下之后不再问");
        // 销毁即作废（Destroyed 分支）→ 重新问
        ctx.runtime().note_panel_visibility(ExtraPanel::Opp, None);
        apply_visibility_with(&w, Some(&ctx), false);
        assert_eq!(w.getter_calls.get(), 2);
        assert_eq!(w.hides.get(), 1);
        // 没有上下文（启动极早期）：照旧问窗口
        let lone = CountingWindow::new("overlay", false);
        apply_visibility_with(&lone, None, true);
        assert_eq!((lone.getter_calls.get(), lone.shows.get()), (1, 1));
    }

    /// IR-D-22：连发 100 个 Moved / Resized 事件只起一个定时器、只落盘一次；落完之后再动又能起新的；
    /// 四个面板互不干扰；关面板（`cancel`）作废在途定时器这一轮。
    #[test]
    fn bounds_save_debouncer_lands_once_per_burst() {
        use super::{BoundsSaveDebouncer, BoundsSettle};
        let d = BoundsSaveDebouncer::new();
        let p = ExtraPanel::Deck;
        // 一阵拖动：只有第一个事件起定时器
        let spawned = (0..100).filter(|_| d.note_event(p)).count();
        assert_eq!(spawned, 1, "每个面板只留一个待落盘定时器");
        // 定时器睡前记下代际；睡着期间又来了 50 个事件 → 再睡一轮，不落盘
        let seen = d.generation(p);
        let more = (0..50).filter(|_| d.note_event(p)).count();
        assert_eq!(more, 0, "在途定时器还在，不再起新的");
        assert_eq!(d.settle(p, seen), BoundsSettle::Wait);
        // 静止满一轮：落盘一次，定时器退场
        let seen = d.generation(p);
        assert_eq!(d.settle(p, seen), BoundsSettle::Save);
        // 落完之后再动：起新的定时器
        assert!(d.note_event(p), "上一轮已退场，新一阵拖动要起新的定时器");
        // 其它面板互不干扰
        assert!(d.note_event(ExtraPanel::Opp));
        assert!(!d.note_event(ExtraPanel::Opp));
        // 关面板：同步落过一次，在途定时器的这一轮作废
        let seen = d.generation(p);
        d.cancel(p);
        assert_eq!(d.settle(p, seen), BoundsSettle::Wait);
        let seen = d.generation(p);
        assert_eq!(d.settle(p, seen), BoundsSettle::Save);
    }

    fn wa() -> DipRect {
        DipRect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1040.0,
        }
    }

    #[test]
    fn taskbar_flash_plan_starts_until_foreground_and_stops_cleanly() {
        let start = taskbar_flash_spec(true);
        assert_eq!(start.flags, 0x0f);
        assert_eq!(start.count, u32::MAX);
        assert_eq!(
            taskbar_flash_spec(false),
            super::TaskbarFlashSpec { flags: 0, count: 0 }
        );
    }

    #[cfg(windows)]
    #[test]
    fn taskbar_flash_plan_matches_win32_constants() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            FLASHW_ALL, FLASHW_STOP, FLASHW_TIMERNOFG,
        };
        let start = taskbar_flash_spec(true);
        assert_eq!(start.flags, FLASHW_ALL | FLASHW_TIMERNOFG);
        assert_eq!(taskbar_flash_spec(false).flags, FLASHW_STOP);
    }

    #[test]
    fn fit_clamps_size_then_origin() {
        let b = fit_bounds_to_work_area(
            -500.0,
            -500.0,
            300.0,
            600.0,
            &wa(),
            EXTRA_WIN_MIN_WIDTH,
            EXTRA_WIN_MIN_HEIGHT,
        );
        assert_eq!((b.x, b.y), (0.0, 0.0));
        assert_eq!((b.width, b.height), (300.0, 600.0));
        // 超出右下：左上角回退到刚好放得下
        let b2 = fit_bounds_to_work_area(
            5000.0,
            5000.0,
            300.0,
            600.0,
            &wa(),
            EXTRA_WIN_MIN_WIDTH,
            EXTRA_WIN_MIN_HEIGHT,
        );
        assert_eq!((b2.x, b2.y), (1620.0, 440.0));
        // 比工作区还大：夹到工作区尺寸
        let b3 = fit_bounds_to_work_area(
            0.0,
            0.0,
            9999.0,
            9999.0,
            &wa(),
            EXTRA_WIN_MIN_WIDTH,
            EXTRA_WIN_MIN_HEIGHT,
        );
        assert_eq!((b3.width, b3.height), (1920.0, 1040.0));
        // 小于最小尺寸：抬到最小
        let b4 = fit_bounds_to_work_area(
            0.0,
            0.0,
            10.0,
            10.0,
            &wa(),
            EXTRA_WIN_MIN_WIDTH,
            EXTRA_WIN_MIN_HEIGHT,
        );
        assert_eq!((b4.width, b4.height), (240.0, 300.0));
    }

    #[test]
    fn saved_bounds_round_trip() {
        let v = json!({"x": 1, "y": 2, "w": 3, "h": 4});
        let b = SavedBounds::from_value(Some(&v));
        assert_eq!((b.x, b.y, b.w, b.h), (1.0, 2.0, 3.0, 4.0));
        assert_eq!(
            b.to_value(),
            json!({"x": 1.0, "y": 2.0, "w": 3.0, "h": 4.0})
        );
        // 缺字段按哨兵
        assert!(SavedBounds::from_value(None).is_sentinel());
        assert!(SavedBounds::from_value(Some(&json!({}))).is_sentinel());
        assert!(!SavedBounds::from_value(Some(&json!({"x": 0, "y": 0}))).is_sentinel());
    }

    #[test]
    fn requested_size_falls_back_to_defaults() {
        assert_eq!(
            extra_panel_requested_size(SavedBounds {
                x: -1.0,
                y: -1.0,
                w: -1.0,
                h: -1.0
            }),
            (300.0, 600.0)
        );
        assert_eq!(
            extra_panel_requested_size(SavedBounds {
                x: 0.0,
                y: 0.0,
                w: 10.0,
                h: 10.0
            }),
            (240.0, 300.0),
            "存过的尺寸也要抬到最小值"
        );
    }

    #[test]
    fn sentinel_centers_with_panel_offset() {
        let deck = resolve_extra_panel_bounds(
            SavedBounds {
                x: -1.0,
                y: -1.0,
                w: 300.0,
                h: 600.0,
            },
            ExtraPanel::Deck.offset_x(),
            &wa(),
        );
        // (1920-300)/2 = 810，再 -170
        assert_eq!(deck.x, 640.0);
        assert_eq!(deck.y, 220.0);
        let arena = resolve_extra_panel_bounds(
            SavedBounds {
                x: -1.0,
                y: -1.0,
                w: 300.0,
                h: 600.0,
            },
            ExtraPanel::Arena.offset_x(),
            &wa(),
        );
        assert_eq!(arena.x, 1150.0);
        // 四个面板不会重叠在同一处
        assert_ne!(deck.x, arena.x);
    }

    /// A2-03：双屏布局——主屏 1920×1040（工作区），右侧副屏 2560×1400（工作区）。
    fn two_monitors() -> Vec<MonitorArea> {
        vec![
            MonitorArea {
                bounds: DipRect {
                    x: 0.0,
                    y: 0.0,
                    width: 1920.0,
                    height: 1080.0,
                },
                work: wa(),
            },
            MonitorArea {
                bounds: DipRect {
                    x: 1920.0,
                    y: 0.0,
                    width: 2560.0,
                    height: 1440.0,
                },
                work: DipRect {
                    x: 1920.0,
                    y: 0.0,
                    width: 2560.0,
                    height: 1400.0,
                },
            },
        ]
    }

    /// A2-03：副屏上的面板重启 / 显示器变化后保持原位（旧实现一律按主屏夹，落到主屏右缘 1620）。
    #[test]
    fn panel_on_secondary_display_keeps_its_position() {
        let saved = SavedBounds {
            x: 2600.0,
            y: 300.0,
            w: 300.0,
            h: 600.0,
        };
        let b = resolve_extra_panel_bounds_on_displays(
            saved,
            ExtraPanel::Deck.offset_x(),
            &two_monitors(),
            &wa(),
        );
        assert_eq!((b.x, b.y, b.width, b.height), (2600.0, 300.0, 300.0, 600.0));
        // 跨在两屏交界：按重叠更大的那块屏的工作区夹（这里主要在副屏上 → 不被拉回主屏）
        let straddle = resolve_extra_panel_bounds_on_displays(
            SavedBounds {
                x: 1800.0,
                y: 100.0,
                w: 300.0,
                h: 600.0,
            },
            ExtraPanel::Deck.offset_x(),
            &two_monitors(),
            &wa(),
        );
        assert_eq!(
            straddle.x, 1920.0,
            "重叠 180 vs 120：归副屏，左缘夹到副屏工作区"
        );
    }

    /// A2-03：副屏被拔掉后，存下的位置与任何显示器都不重叠 → 取最近的显示器（主屏）夹回来。
    #[test]
    fn panel_returns_to_primary_when_secondary_is_unplugged() {
        let primary_only = vec![two_monitors()[0].clone()];
        let b = resolve_extra_panel_bounds_on_displays(
            SavedBounds {
                x: 2600.0,
                y: 300.0,
                w: 300.0,
                h: 600.0,
            },
            ExtraPanel::Deck.offset_x(),
            &primary_only,
            &wa(),
        );
        assert_eq!((b.x, b.y), (1620.0, 300.0));
        // 读不到任何显示器：回落主屏工作区（与旧行为一致）
        let none = resolve_extra_panel_bounds_on_displays(
            SavedBounds {
                x: 2600.0,
                y: 300.0,
                w: 300.0,
                h: 600.0,
            },
            ExtraPanel::Deck.offset_x(),
            &[],
            &wa(),
        );
        assert_eq!((none.x, none.y), (1620.0, 300.0));
    }

    /// A2-03：哨兵（还没摆过）才用主屏居中，哪怕副屏更大。
    #[test]
    fn sentinel_panel_centers_on_primary_even_with_a_secondary_display() {
        let b = resolve_extra_panel_bounds_on_displays(
            SavedBounds {
                x: -1.0,
                y: -1.0,
                w: 300.0,
                h: 600.0,
            },
            ExtraPanel::Deck.offset_x(),
            &two_monitors(),
            &wa(),
        );
        assert_eq!((b.x, b.y), (640.0, 220.0));
    }

    /// IR2-J-05 的显示器布局：低 DPI 主屏 1920×1080@100%（物理 0–1920），右侧高 DPI 副屏
    /// 3840×2160@150%（物理 1920–5760，逻辑矩形 1280–3840 与主屏逻辑矩形重叠）。
    fn mixed_dpi() -> Vec<hm_domain::policy::DisplaySig> {
        let sig = |x: i32, w: u32, h: u32, work_h: u32, scale: f64| hm_domain::policy::DisplaySig {
            x,
            y: 0,
            width: w,
            height: h,
            work_x: x,
            work_y: 0,
            work_width: w,
            work_height: work_h,
            scale_bits: scale.to_bits(),
        };
        vec![
            sig(0, 1920, 1080, 1040, 1.0),
            sig(1920, 3840, 2160, 2100, 1.5),
        ]
    }

    /// 按生产的两步（建窗器按逻辑坐标 + tao 挑屏，必要时再按物理像素修正）算出面板最终的物理左上角。
    fn effective_physical(
        placement: &super::PanelPlacement,
        displays: &[hm_domain::policy::DisplaySig],
    ) -> (i32, i32) {
        if let Some(fix) = placement.physical_fix {
            return (fix.x, fix.y);
        }
        let pick = super::tao_creation_display(placement.logical.x, placement.logical.y, displays)
            .expect("夹具：落在某块屏里");
        let s = displays[pick].scale();
        (
            (placement.logical.x * s).round() as i32,
            (placement.logical.y * s).round() as i32,
        )
    }

    /// IR2-J-05：混合 DPI 下副屏左段的面板，保存 → 重启复位后物理坐标不变（旧实现只存逻辑坐标：
    /// 1333 同时落在主屏逻辑矩形里，选屏与 tao 建窗都取主屏，面板跳到主屏物理 (1333, 66)）。
    #[test]
    fn mixed_dpi_panel_restores_to_its_saved_physical_position() {
        use super::{panel_bounds_value, resolve_extra_panel_placement, PhysAnchor};
        let displays = mixed_dpi();
        // 面板在副屏物理 (2000, 99)、逻辑尺寸 300×600：落盘（逻辑 = 物理 / 1.5）
        let saved = SavedBounds {
            x: 2000.0 / 1.5,
            y: 99.0 / 1.5,
            w: 300.0,
            h: 600.0,
        };
        let anchor = PhysAnchor { x: 2000, y: 99 };
        let value = panel_bounds_value(saved, Some(anchor));
        // 设置净化层保留物理坐标（与生产同一条路径）
        let stored =
            crate::settings::sanitize_settings_patch(&json!({ "extraWinDeckBounds": value }));
        let stored = stored.get("extraWinDeckBounds");
        let (saved2, anchor2) = (
            SavedBounds::from_value(stored),
            PhysAnchor::from_value(stored),
        );
        assert_eq!(anchor2, Some(anchor), "物理左上角随设置落盘");
        let primary = displays[0].monitor_area().work;
        let placement = resolve_extra_panel_placement(
            saved2,
            anchor2,
            ExtraPanel::Deck.offset_x(),
            &displays,
            &primary,
        );
        assert_eq!(
            effective_physical(&placement, &displays),
            (2000, 99),
            "重启后应回到副屏物理 (2000, 99)"
        );
        assert!(
            placement.physical_fix.is_some(),
            "tao 会把逻辑 (1333, 66) 挑到主屏：必须按物理像素修正"
        );
        // 只有逻辑四项（旧版本写的）：按哨兵默认落位，尺寸照留
        let legacy = resolve_extra_panel_placement(
            saved2,
            None,
            ExtraPanel::Deck.offset_x(),
            &displays,
            &primary,
        );
        let unplaced = SavedBounds {
            x: -1.0,
            y: -1.0,
            ..saved2
        };
        assert_eq!(
            legacy,
            resolve_extra_panel_placement(
                unplaced,
                None,
                ExtraPanel::Deck.offset_x(),
                &displays,
                &primary
            )
        );
        assert_eq!(legacy.physical_fix, None);
        assert_ne!(effective_physical(&legacy, &displays), (1333, 66));
        // 读不到显示器：没有物理路径，仍按逻辑坐标夹进主屏
        let blind =
            resolve_extra_panel_placement(saved2, None, ExtraPanel::Deck.offset_x(), &[], &primary);
        assert_eq!(
            blind.logical,
            super::resolve_extra_panel_bounds_on_displays(
                saved2,
                ExtraPanel::Deck.offset_x(),
                &[],
                &primary
            )
        );
    }

    /// IR2-J-05：副屏右段（逻辑坐标只落在副屏里）不需要修正；反向布局（高 DPI 主屏）同样不需要。
    #[test]
    fn panel_outside_the_ambiguous_band_needs_no_physical_fix() {
        use super::{resolve_extra_panel_placement, PhysAnchor};
        let displays = mixed_dpi();
        let primary = displays[0].monitor_area().work;
        let saved = SavedBounds {
            x: 4000.0 / 1.5,
            y: 300.0 / 1.5,
            w: 300.0,
            h: 600.0,
        };
        let p = resolve_extra_panel_placement(
            saved,
            Some(PhysAnchor { x: 4000, y: 300 }),
            ExtraPanel::Deck.offset_x(),
            &displays,
            &primary,
        );
        assert_eq!(p.physical_fix, None);
        assert_eq!(effective_physical(&p, &displays), (4000, 300));
    }

    /// IR2-J-05：保存时那块屏被拔掉 → 按物理坐标取最近的屏并夹进它的工作区。
    #[test]
    fn panel_on_an_unplugged_display_is_clamped_into_the_nearest_one() {
        use super::{physical_panel_target, PhysAnchor};
        let primary_only = vec![mixed_dpi()[0]];
        let t = physical_panel_target(
            SavedBounds {
                x: 2000.0 / 1.5,
                y: 66.0,
                w: 300.0,
                h: 600.0,
            },
            PhysAnchor { x: 2000, y: 99 },
            &primary_only,
        )
        .expect("有显示器");
        assert_eq!(t.display, 0);
        assert_eq!(t.anchor, PhysAnchor { x: 1620, y: 99 }, "夹回主屏右缘");
        assert_eq!((t.logical.width, t.logical.height), (300.0, 600.0));
    }

    #[test]
    fn saved_position_is_clamped_into_work_area() {
        let b = resolve_extra_panel_bounds(
            SavedBounds {
                x: -3000.0,
                y: 500.0,
                w: 300.0,
                h: 600.0,
            },
            ExtraPanel::Opp.offset_x(),
            &wa(),
        );
        assert_eq!(b.x, 0.0, "拔掉副屏后面板要回到主屏");
        assert_eq!(b.y, 440.0, "500+600 超出 1040，回退到刚好放得下");
    }

    /// r15（U1 一步到位）接线守卫：全屏悬浮层与 4 扇面板恒载 hm-ui 悬浮层页 [`super::OVERLAY_PAGE`]（frontendDist
    /// 根的 `overlay.html`，面板再拼 `?panel=`）。两个建窗函数只经 [`super::overlay_window_path`] 取 URL，它不读设置、
    /// 不探资源表——r14 试用开关的选页路径整段删除，不留半截；建窗函数绑死 `AppHandle<Wry>`，接线那一跳归 Windows 真机
    /// 清单（A10：不加源码锁）。
    #[test]
    fn overlay_and_panel_windows_always_load_the_hm_ui_overlay_page() {
        use super::{overlay_window_path, OVERLAY_PAGE};
        use hm_domain::policy::EXTRA_PANELS;

        // 与 xtask / scripts 的 mainWindow 口径同值：hm-ui 悬浮层页装在 frontendDist 根，不在 renderer/ 下
        assert_eq!(OVERLAY_PAGE, "overlay.html");
        assert_eq!(overlay_window_path(None), "overlay.html");
        let urls: Vec<String> = EXTRA_PANELS
            .iter()
            .map(|p| overlay_window_path(Some(*p)))
            .collect();
        assert_eq!(
            urls,
            [
                "overlay.html?panel=deck",
                "overlay.html?panel=opp",
                "overlay.html?panel=bg",
                "overlay.html?panel=arena",
            ]
        );
    }
}

/// 外审 UI2：主窗按工作区夹取 / 复位的纯函数。
#[cfg(test)]
mod main_geometry_tests {
    use super::{
        display_fingerprint, main_bounds_value, main_effective_min_inner,
        resolve_main_window_placement, MainPlacement, PhysAnchor, SavedBounds, MAIN_BOUNDS_KEY,
        MAIN_WIN_DEFAULT_HEIGHT, MAIN_WIN_DEFAULT_WIDTH, MAIN_WIN_MIN_DEGENERATE,
        MAIN_WIN_MIN_FLOOR_HEIGHT, MAIN_WIN_MIN_HEIGHT, MAIN_WIN_MIN_WIDTH,
    };
    use hm_core::types::DipRect;
    use hm_domain::policy::DisplaySig;
    use serde_json::{json, Value};

    const FRAME: (f64, f64) = (16.0, 39.0);
    const SENTINEL: SavedBounds = SavedBounds {
        x: -1.0,
        y: -1.0,
        w: MAIN_WIN_DEFAULT_WIDTH,
        h: MAIN_WIN_DEFAULT_HEIGHT,
    };

    /// 单屏：物理 `w×h`、底部任务栏 `bar` 物理像素、缩放 `scale`。
    fn screen(x: i32, w: u32, h: u32, bar: u32, scale: f64) -> DisplaySig {
        DisplaySig {
            x,
            y: 0,
            width: w,
            height: h,
            work_x: x,
            work_y: 0,
            work_width: w,
            work_height: h - bar,
            scale_bits: scale.to_bits(),
        }
    }

    fn inner(p: &MainPlacement) -> (f64, f64) {
        match *p {
            MainPlacement::Center { width, height, .. }
            | MainPlacement::At { width, height, .. } => (width, height),
        }
    }

    /// 大屏上的有效最小内尺寸：仍是 820×520。
    const DESIGN_MIN: (f64, f64) = (MAIN_WIN_MIN_WIDTH, MAIN_WIN_MIN_HEIGHT);

    /// 外审 UI2 的两块屏：1080p@150%（工作区 1280×688 逻辑）与 1366×768@125%（工作区约 1093×574 逻辑）。
    /// 出厂 1000×700 加标题栏都伸出工作区；夹取后外框（内尺寸 + 非客户区）落在工作区内、居中。
    /// 1366×768@125% 夹出的内高约 535：旧 minHeight 600 必然伸出屏幕，新下限 520 不挡夹取。
    #[test]
    fn first_run_is_clamped_into_the_primary_work_area() {
        for d in [
            screen(0, 1920, 1080, 48, 1.5),
            screen(0, 1366, 768, 50, 1.25),
        ] {
            let displays = [d];
            let work = d.monitor_area().work;
            let p = resolve_main_window_placement(SENTINEL, None, None, &displays, &work, FRAME);
            assert!(matches!(p, MainPlacement::Center { .. }), "{p:?}");
            let (w, h) = inner(&p);
            assert!(
                h + FRAME.1 <= work.height + 1e-9,
                "外框高 {} 超出工作区 {}",
                h + FRAME.1,
                work.height
            );
            assert!(w + FRAME.0 <= work.width + 1e-9);
            assert!(h >= MAIN_WIN_MIN_HEIGHT, "内高 {h} 低于下限：下限该再降");
            assert!(w >= MAIN_WIN_MIN_WIDTH);
            assert_eq!(p.min(), DESIGN_MIN, "这两块屏放得下 820×520，下限不让");
        }
        // 大屏不放大：仍是出厂尺寸
        let big = [screen(0, 2560, 1440, 48, 1.0)];
        let p = resolve_main_window_placement(
            SENTINEL,
            None,
            None,
            &big,
            &big[0].monitor_area().work,
            FRAME,
        );
        assert_eq!(inner(&p), (MAIN_WIN_DEFAULT_WIDTH, MAIN_WIN_DEFAULT_HEIGHT));
    }

    /// 同一显示器布局：按上次的物理左上角复位（副屏也回副屏），伸出工作区的部分夹回来。
    #[test]
    fn same_layout_restores_and_clamps_saved_geometry() {
        let displays = [
            screen(0, 1920, 1080, 40, 1.0),
            screen(1920, 3840, 2160, 80, 1.5),
        ];
        let sig = display_fingerprint(&displays);
        let primary = displays[0].monitor_area().work;
        // 副屏上一扇 900×600 的窗：物理 (2400, 300)
        let saved = SavedBounds {
            x: 1600.0,
            y: 200.0,
            w: 900.0,
            h: 600.0,
        };
        let anchor = PhysAnchor { x: 2400, y: 300 };
        let p = resolve_main_window_placement(
            saved,
            Some(anchor),
            Some(&sig),
            &displays,
            &primary,
            FRAME,
        );
        assert_eq!(
            p,
            MainPlacement::At {
                anchor,
                width: 900.0,
                height: 600.0,
                min: DESIGN_MIN,
            },
            "原样复位到副屏"
        );
        // 主屏底边伸出去的窗：夹回主屏工作区
        let off = SavedBounds {
            x: 200.0,
            y: 900.0,
            w: 1000.0,
            h: 700.0,
        };
        let p = resolve_main_window_placement(
            off,
            Some(PhysAnchor { x: 200, y: 900 }),
            Some(&sig),
            &displays,
            &primary,
            FRAME,
        );
        let MainPlacement::At {
            anchor,
            width,
            height,
            ..
        } = p
        else {
            panic!("同布局应复位：{p:?}");
        };
        assert_eq!((width, height), (1000.0, 700.0));
        assert_eq!(
            anchor,
            PhysAnchor {
                x: 200,
                y: 1040 - 739
            },
            "外框底边贴住工作区"
        );
    }

    /// 显示器布局变了（拔屏 / 换分辨率 / 改缩放）或读不到显示器：不复位，夹取后居中。
    #[test]
    fn layout_change_falls_back_to_center() {
        let before = [
            screen(0, 1920, 1080, 40, 1.0),
            screen(1920, 1920, 1080, 40, 1.0),
        ];
        let sig = display_fingerprint(&before);
        let after = [screen(0, 1920, 1080, 40, 1.0)];
        let saved = SavedBounds {
            x: 2000.0,
            y: 100.0,
            w: 900.0,
            h: 600.0,
        };
        let anchor = Some(PhysAnchor { x: 2000, y: 100 });
        let primary = after[0].monitor_area().work;
        let p = resolve_main_window_placement(saved, anchor, Some(&sig), &after, &primary, FRAME);
        assert_eq!(
            p,
            MainPlacement::Center {
                width: 900.0,
                height: 600.0,
                min: DESIGN_MIN,
            }
        );
        let p = resolve_main_window_placement(saved, anchor, Some(&sig), &[], &primary, FRAME);
        assert!(matches!(p, MainPlacement::Center { .. }), "读不到显示器");
        let p = resolve_main_window_placement(saved, anchor, None, &before, &primary, FRAME);
        assert!(
            matches!(p, MainPlacement::Center { .. }),
            "没有指纹（旧形状）"
        );
    }

    /// 指纹：同布局稳定；缩放 / 分辨率变了就变；只挪任务栏（工作区）不变。
    #[test]
    fn fingerprint_tracks_monitors_not_work_area() {
        let a = [screen(0, 1920, 1080, 40, 1.0)];
        assert_eq!(display_fingerprint(&a), display_fingerprint(&a));
        assert_eq!(display_fingerprint(&a).len(), 16);
        assert_eq!(
            display_fingerprint(&a),
            display_fingerprint(&[screen(0, 1920, 1080, 0, 1.0)]),
            "任务栏不进指纹"
        );
        assert_ne!(
            display_fingerprint(&a),
            display_fingerprint(&[screen(0, 1920, 1080, 40, 1.25)])
        );
        assert_ne!(
            display_fingerprint(&a),
            display_fingerprint(&[screen(0, 2560, 1440, 40, 1.0)])
        );
        assert_eq!(display_fingerprint(&[]), "");
    }

    /// 落盘形状过设置净化层（与生产同一条路径）：物理左上角与指纹都留下，坏指纹被丢掉。
    #[test]
    fn main_bounds_survive_settings_sanitizer() {
        let b = SavedBounds {
            x: 10.0,
            y: 20.0,
            w: 900.0,
            h: 600.0,
        };
        let anchor = PhysAnchor { x: 15, y: 30 };
        let value = main_bounds_value(b, anchor, "00ff00ff00ff00ff");
        let stored = crate::settings::sanitize_settings_patch(&json!({ MAIN_BOUNDS_KEY: value }));
        let stored = stored.get(MAIN_BOUNDS_KEY);
        assert_eq!(SavedBounds::from_value(stored), b);
        assert_eq!(PhysAnchor::from_value(stored), Some(anchor));
        assert_eq!(
            stored.and_then(|v| v.get("sig")).and_then(Value::as_str),
            Some("00ff00ff00ff00ff")
        );
        let bad = crate::settings::sanitize_settings_patch(
            &json!({ MAIN_BOUNDS_KEY: { "x": 1, "y": 2, "w": 3, "h": 4, "sig": "<script>" } }),
        );
        assert!(bad[MAIN_BOUNDS_KEY].get("sig").is_none(), "{bad:?}");
    }

    /// 外框（内尺寸 + 非客户区）的宽高不超过工作区，内尺寸不低于有效下限 `min`。
    fn assert_fits(p: &MainPlacement, work: &DipRect, min: (f64, f64)) {
        let (w, h) = inner(p);
        assert!(
            w + FRAME.0 <= work.width + 1e-9,
            "外框宽 {} 超出工作区 {}：{p:?}",
            w + FRAME.0,
            work.width
        );
        assert!(
            h + FRAME.1 <= work.height + 1e-9,
            "外框高 {} 超出工作区 {}：{p:?}",
            h + FRAME.1,
            work.height
        );
        assert!(
            w >= min.0 && h >= min.1,
            "内尺寸 {w}×{h} 低于有效下限 {min:?}"
        );
    }

    /// 审阅 A09：小屏高 DPI / 竖屏副屏上 820×520 加外框放不进工作区——有效最小内尺寸按工作区往下让，
    /// 「最小内尺寸 + 外框」与夹取后的外框都在工作区内、内尺寸不低于带出的 `min`；放得下的屏上 `min` 仍是
    /// 820×520。任务栏按 48 逻辑像素（物理 48 × 缩放）。
    #[test]
    fn effective_min_follows_the_work_area() {
        let cases = [
            // 1366×768@150%：工作区约 910.7×464
            (screen(0, 1366, 768, 72, 1.5), (820.0, 425.0)),
            // 1366×768@200%：工作区 683×336
            (screen(0, 1366, 768, 96, 2.0), (667.0, 297.0)),
            // 竖屏 1080×1920@150%：工作区 720×1232
            (screen(0, 1080, 1920, 72, 1.5), (704.0, MAIN_WIN_MIN_HEIGHT)),
            // 1280×800@100%：工作区 1280×752，放得下
            (screen(0, 1280, 800, 48, 1.0), DESIGN_MIN),
            // 1920×1080@200%：工作区 960×492
            (screen(0, 1920, 1080, 96, 2.0), (MAIN_WIN_MIN_WIDTH, 453.0)),
            // 大屏
            (screen(0, 2560, 1440, 48, 1.0), DESIGN_MIN),
        ];
        for (d, want) in cases {
            let work = d.monitor_area().work;
            let min = main_effective_min_inner(&work, FRAME);
            assert_eq!(min, want, "{d:?}");
            assert!(
                min.0 + FRAME.0 <= work.width && min.1 + FRAME.1 <= work.height,
                "最小外框伸出工作区（系统会把窗顶出去）：{d:?}"
            );
            assert!(min.0 <= MAIN_WIN_MIN_WIDTH && min.1 <= MAIN_WIN_MIN_HEIGHT);
            for saved in [
                SENTINEL,
                SavedBounds {
                    x: 0.0,
                    y: 0.0,
                    w: 400.0,
                    h: 200.0,
                },
            ] {
                let p = resolve_main_window_placement(saved, None, None, &[d], &work, FRAME);
                assert_eq!(p.min(), min, "带出的下限就是该屏的有效下限：{d:?}");
                assert_fits(&p, &work, min);
            }
        }
    }

    /// 审阅 A09：复位到竖屏副屏时按**副屏**的工作区算下限（不按主屏），外框夹进副屏工作区。
    #[test]
    fn restore_onto_a_portrait_secondary_uses_that_screens_min() {
        let displays = [
            screen(0, 2560, 1440, 48, 1.0),
            screen(2560, 1080, 1920, 72, 1.5),
        ];
        let sig = display_fingerprint(&displays);
        let primary = displays[0].monitor_area().work;
        let saved = SavedBounds {
            x: 1733.0,
            y: 66.0,
            w: MAIN_WIN_DEFAULT_WIDTH,
            h: MAIN_WIN_DEFAULT_HEIGHT,
        };
        let p = resolve_main_window_placement(
            saved,
            Some(PhysAnchor { x: 2600, y: 100 }),
            Some(&sig),
            &displays,
            &primary,
            FRAME,
        );
        let MainPlacement::At { anchor, .. } = p else {
            panic!("同布局应复位到竖屏副屏：{p:?}");
        };
        let work = displays[1].monitor_area().work;
        assert_eq!(p.min(), (704.0, MAIN_WIN_MIN_HEIGHT), "按竖屏副屏的工作区");
        assert_fits(&p, &work, p.min());
        let (w, h) = inner(&p);
        let (x, y) = (f64::from(anchor.x) / 1.5, f64::from(anchor.y) / 1.5);
        assert!(x >= work.x - 1e-6 && x + w + FRAME.0 <= work.x + work.width + 1e-6);
        assert!(y >= work.y - 1e-6 && y + h + FRAME.1 <= work.y + work.height + 1e-6);
    }

    /// 审阅 A09：工作区连设计下限 480×280 都放不下时以实际可用客户区为准（外框永不越出工作区）；
    /// 小数工作区向下取整；扣掉外框后不足 1 的退化读数给安全的小正值。
    #[test]
    fn tiny_work_area_caps_min_at_the_available_client_area() {
        let work = DipRect {
            x: 0.0,
            y: 0.0,
            width: 600.0,
            height: 300.0,
        };
        let min = main_effective_min_inner(&work, FRAME);
        assert_eq!(min, (584.0, 261.0));
        assert!(
            min.1 < MAIN_WIN_MIN_FLOOR_HEIGHT,
            "设计下限 280 让位给可用客户区"
        );
        let p = resolve_main_window_placement(SENTINEL, None, None, &[], &work, FRAME);
        assert_eq!(p.min(), min);
        assert_fits(&p, &work, min);

        let odd = DipRect {
            width: 700.7,
            height: 400.4,
            ..work
        };
        assert_eq!(main_effective_min_inner(&odd, FRAME), (684.0, 361.0));

        let tiny = DipRect {
            width: 10.0,
            height: 20.0,
            ..work
        };
        assert_eq!(
            main_effective_min_inner(&tiny, FRAME),
            (MAIN_WIN_MIN_DEGENERATE, MAIN_WIN_MIN_DEGENERATE)
        );
        let nan = DipRect {
            width: f64::NAN,
            ..work
        };
        assert_eq!(
            main_effective_min_inner(&nan, FRAME),
            (MAIN_WIN_MIN_DEGENERATE, 261.0)
        );
    }

    /// 常量与 `tauri.conf.json` 的主窗声明一致（出厂尺寸与下限只在两处写）。
    #[test]
    fn main_window_constants_match_tauri_conf() {
        let conf: Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        let w = &conf["app"]["windows"][0];
        assert_eq!(w["label"], "main");
        assert_eq!(w["width"].as_f64(), Some(MAIN_WIN_DEFAULT_WIDTH));
        assert_eq!(w["height"].as_f64(), Some(MAIN_WIN_DEFAULT_HEIGHT));
        assert_eq!(w["minWidth"].as_f64(), Some(MAIN_WIN_MIN_WIDTH));
        assert_eq!(w["minHeight"].as_f64(), Some(MAIN_WIN_MIN_HEIGHT));
    }
}
