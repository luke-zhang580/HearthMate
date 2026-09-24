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
//! | `mainWindows.liveAppWindows` | [`live_labels`] |
//! | `windowBounds.fitBoundsToWorkArea` / `resolveExtraPanelBounds` / … | 本模块同名 snake_case 纯函数 |
//! | `hardenWindow`（拒新窗 / 拒导航 / 拒 webview） | **不需要**：Tauri 的 webview 没有 `window.open` 到新 `BrowserWindow` 的路径，导航由 CSP + `app.security` 管 |
//!
//! # 与 Electron 的两处差异（待真机复验）
//!
//! 1. **工作区**：Electron 的 `screen.getPrimaryDisplay().workArea` 会扣掉任务栏；
//!    Tauri 的 [`tauri::window::Monitor::work_area`] 同样给工作区，但在 Linux/X11 上
//!    某些 WM 会返回整屏。悬浮层跟窗成功时用的是炉石客户区，回落路径才吃这个值。
//! 2. **置顶层级**：Electron 有 `screen-saver` 档，Tauri 只有布尔量（见
//!    [`crate::policy::OVERLAY_ALWAYS_ON_TOP`]）。独占全屏下两者都画不上去（O4）。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use hm_core::types::DipRect;
use serde_json::{json, Value};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager as _, WebviewUrl, WebviewWindow};

use crate::context::AppContext;
use crate::policy::{ExtraPanel, MonitorArea, EXTRA_PANELS};

/// 建窗 / 任务栏闪烁的失败原因（TD-12）。`Display` 只进日志（与改造前的错误串同文），
/// 设置副作用在 `ipc::core` 里只记步骤名进 `applyErrors`。
#[derive(Debug, thiserror::Error)]
pub enum WindowError {
    #[error("主窗不存在")]
    MainMissing,
    #[error("上下文未装配")]
    NoContext,
    #[error("{0}")]
    Tauri(#[from] tauri::Error),
}

/// 主窗 label（与 `tauri.conf.json` 一致）。
pub const MAIN_LABEL: &str = "main";
/// 全屏悬浮层 label（与 `capabilities/overlay.json` 一致）。
pub const OVERLAY_LABEL: &str = "overlay";

/// 悬浮层 / 独立面板加载的页面，**相对 `build.frontendDist`**。
///
/// 前端产物布局是 `dist/tauri/renderer/{index,overlay}.html`
/// （主窗的 `app.windows[0].url` 同样是 `renderer/index.html`）。
/// 这两个窗口是运行期建的，路径只能写在这里——改前端布局要跟着改这一行。
pub const OVERLAY_PAGE: &str = "renderer/overlay.html";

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
/// 否则按存下的矩形找它所在的显示器（[`crate::policy::display_matching`]），读不到显示器才回落主屏。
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
        crate::policy::display_matching(&rect, monitors).map_or(primary, |i| &monitors[i].work)
    };
    resolve_extra_panel_bounds(saved, offset_x, work)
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

/// 当前全部显示器的逻辑几何（读不到给空表，调用方回落主屏）。
///
/// 问的是主线程（`available_monitors` 是跨线程 getter）：**不得在 [`AppContext::with`] 闭包里调**。
fn display_areas(app: &AppHandle) -> Vec<MonitorArea> {
    let Some(win) = main_window(app).or_else(|| overlay_window(app)) else {
        return Vec::new();
    };
    win.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(monitor_area)
        .collect()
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

/// 当前存活的窗口 label（广播收件人）。
#[must_use]
pub fn live_labels(app: &AppHandle) -> Vec<String> {
    app.webview_windows().keys().cloned().collect()
}

/// 主窗（TS `mainWin`）。
#[must_use]
pub fn main_window<R: tauri::Runtime>(app: &AppHandle<R>) -> Option<WebviewWindow<R>> {
    app.get_webview_window(MAIN_LABEL)
}

/// 全屏悬浮层。
#[must_use]
pub fn overlay_window<R: tauri::Runtime>(app: &AppHandle<R>) -> Option<WebviewWindow<R>> {
    app.get_webview_window(OVERLAY_LABEL)
}

/// 开始或停止主窗任务栏闪烁。非 Windows 是安全 no-op，不因占位实现 panic。
#[cfg(windows)]
pub fn set_main_taskbar_flashing(app: &AppHandle, flashing: bool) -> Result<(), WindowError> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FlashWindowEx, FLASHWINFO};

    let window = main_window(app).ok_or(WindowError::MainMissing)?;
    let hwnd = window.hwnd()?;
    let spec = taskbar_flash_spec(flashing);
    let info = FLASHWINFO {
        cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
        hwnd: hwnd.0 as windows_sys::Win32::Foundation::HWND,
        dwFlags: spec.flags,
        uCount: spec.count,
        dwTimeout: 0,
    };
    // SAFETY:
    // - hwnd 来自仍存活的 Tauri 主窗；
    // - info 在调用期间有效，cbSize 是当前结构大小；
    // - FlashWindowEx 不持有传入指针。其 BOOL 返回值表示调用前窗口是否活跃，不是错误码。
    unsafe {
        let _ = FlashWindowEx(&info);
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set_main_taskbar_flashing(app: &AppHandle, flashing: bool) -> Result<(), WindowError> {
    let _ = (app, flashing);
    Ok(())
}

/// 把主窗拉到前台（TS `showMainWindow`）。
///
/// 显示之后补 TS `mainWin.on('show')` 的那两步（A2-12）：开着剪贴板监听就立即扫一次，
/// 并按新的可见性重算轮询节拍。放进阻塞池——本函数多在主线程上被调（托盘 / 单实例 / 启动），
/// 读剪贴板可能要等别的进程放手，而 [`crate::clipboard::sync_clipboard_watch`] 问可见性时
/// 要主线程回包。
pub fn show_main_window(app: &AppHandle) {
    let Some(w) = main_window(app) else { return };
    let _ = w.unminimize();
    let _ = w.show();
    let _ = w.set_focus();
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::clipboard::on_main_window_shown(&handle);
    });
}

/// 主窗接线（TS `createMainWindow` 里挂的那些事件）。
///
/// 窗口本体由 `tauri.conf.json` 声明（`app.windows[]` 由前端布局决定，`url` 不动），
/// 这里只补：关窗改隐藏、显隐时同步剪贴板轮询、聚焦时停闪。
pub fn attach_main_window(app: &AppHandle) {
    let Some(win) = main_window(app) else {
        tracing::error!("[windows] 主窗不存在，tauri.conf.json 的 app.windows 被改坏了？");
        return;
    };
    let handle = app.clone();
    // 窗口事件在事件循环主线程上派发：经 guard_main 兜住 panic（IR2-J-10）
    win.on_window_event(move |event| {
        crate::supervise::guard_main("主窗窗口事件", || match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                let Some(ctx) = handle.try_state::<AppContext>() else {
                    return;
                };
                let hide = ctx.with(|c| {
                    crate::policy::main_window_close_should_hide(
                        c.is_quitting,
                        c.settings.flag("minimizeToTray"),
                        c.tray_present,
                    )
                });
                if hide {
                    api.prevent_close();
                    if let Some(w) = main_window(&handle) {
                        let _ = w.hide();
                    }
                    crate::clipboard::sync_clipboard_watch(&handle);
                }
            }
            // 主窗真的关了（没拦成隐藏）：悬浮层与独立面板一并销毁（TS `mainWin.on('closed')`），
            // 窗口全关后由 `ExitRequested` 决定退出还是托盘驻留（CR-53）
            tauri::WindowEvent::Destroyed => on_main_window_closed(&handle),
            tauri::WindowEvent::Focused(true) => {
                if let Err(e) = set_main_taskbar_flashing(&handle, false) {
                    tracing::warn!("[windows] 停止任务栏闪烁失败：{e}");
                }
            }
            _ => {}
        });
    });
}

/// 主窗销毁后的收尾（TS `mainWin.on('closed')`）：取消待补建、悬浮层记为我方销毁后销毁、
/// 独立面板收齐几何后销毁。否则隐藏的悬浮层让 Tauri 永远等不到「最后一扇窗关了」，
/// 关掉主窗后进程无窗无托盘地活着（CR-53）。
///
/// C1-09 / A2-17：对 `R: Runtime` 泛型，MockRuntime 下有接线测试（`wiring_tests`）；
/// 「`Destroyed` 事件 → 本函数」那一跳由 `windows::tests` 的源码守卫钉住
/// （MockRuntime 不派发窗口事件）。
pub(crate) fn on_main_window_closed<R: tauri::Runtime>(app: &AppHandle<R>) {
    if let Some(ctx) = app.try_state::<AppContext>() {
        // 守卫在销毁之前放掉：destroy 随后派发的 Destroyed 也要拿这把锁
        let mut recovery = ctx.recovery();
        recovery.cancel_all();
        if overlay_window(app).is_some() {
            recovery.note_owned_close(crate::policy::LostWindow::Overlay);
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
    let _ = win.destroy();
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
    let win =
        tauri::WebviewWindowBuilder::new(app, OVERLAY_LABEL, WebviewUrl::App(OVERLAY_PAGE.into()))
            .title("HearthMate Overlay")
            .transparent(true)
            .decorations(false)
            .resizable(false)
            .skip_taskbar(true)
            // 点击不激活（WS_EX_NOACTIVATE）+ 显示不激活，理由见函数文档（IR2-J-02）
            .focusable(false)
            .focused(false)
            .shadow(false)
            .visible(false)
            .inner_size(target.width, target.height)
            .position(target.x, target.y)
            .build()?;
    let _ = win.set_always_on_top(crate::policy::OVERLAY_ALWAYS_ON_TOP);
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
            crate::policy::OverlayGeom::from_logical(
                &target,
                win.scale_factor().unwrap_or(1.0),
                false,
            )
        });
        ctx.update_overlay_geom(|g| {
            *g = Some(geom);
        });
        ctx.recovery()
            .note_created(crate::policy::LostWindow::Overlay);
        ctx.set_own_overlay_hwnd(OVERLAY_LABEL, native_handle(&win));
    }
    attach_lost_window_watcher(app, &win, None);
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
    let (saved, title) = ctx.with(|c| {
        (
            SavedBounds::from_value(c.settings.get(panel.bounds_setting_key())),
            c.i18n
                .t(panel.title_key(), panel.title_fallback())
                .to_string(),
        )
    });
    // A2-03：按面板所在的显示器夹（显示器几何在锁外取：问的是主线程）
    let b = resolve_extra_panel_bounds_on_displays(
        saved,
        panel.offset_x(),
        &display_areas(app),
        &primary_work_area(app),
    );
    let win = tauri::WebviewWindowBuilder::new(
        app,
        panel.label(),
        WebviewUrl::App(format!("{OVERLAY_PAGE}?{}", panel.search()).into()),
    )
    .title(title)
    .decorations(false)
    .resizable(true)
    .skip_taskbar(false)
    // 显示不激活（IR2-J-03）；仍可聚焦，理由见函数文档
    .focused(false)
    .visible(false)
    .inner_size(b.width, b.height)
    .position(b.x, b.y)
    .min_inner_size(EXTRA_WIN_MIN_WIDTH, EXTRA_WIN_MIN_HEIGHT)
    .build()?;
    let _ = win.set_always_on_top(crate::policy::OVERLAY_ALWAYS_ON_TOP);
    ctx.recovery()
        .note_created(crate::policy::LostWindow::Panel(panel));
    ctx.set_own_overlay_hwnd(panel.label(), native_handle(&win));
    attach_lost_window_watcher(app, &win, Some(panel));
    Ok(())
}

/// 四个独立面板窗当前语言的标题（设置键 → 字典，缺失回落内置中文）。
pub(crate) fn extra_panel_titles(ctx: &AppContext) -> Vec<(ExtraPanel, String)> {
    ctx.with(|c| {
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
                CloseRequestPlan::UserClose(p) => {
                    // 用户关的面板（Alt+F4 / 任务栏「关闭窗口」）：记下来，随后的 Destroyed 不补建
                    if let Some(ctx) = handle.try_state::<AppContext>() {
                        ctx.recovery()
                            .note_user_close(crate::policy::LostWindow::Panel(p));
                    }
                    // 关面板时同步落一次几何（IR-D-22，TS 同）：拖完 500 ms 内就关，最后的位置也不丢；
                    // 在途的防抖定时器随之作废这一轮
                    BOUNDS_SAVE.cancel(p);
                    save_panel_bounds_now(&handle, p);
                }
            },
            tauri::WindowEvent::Destroyed => {
                if let Some(ctx) = handle.try_state::<AppContext>() {
                    // 广播不再按窗口记账（D-4）：窗口销毁不必清账，主线程也不再碰广播锁
                    ctx.set_own_overlay_hwnd(&label, None);
                    if panel.is_none() {
                        ctx.update_overlay_geom(|g| *g = None);
                    }
                    // 独立卡组面板没了：全屏悬浮层收回回合提示音（C2-02）
                    if crate::app::note_extra_deck_window(&ctx, &label, false) {
                        crate::app::broadcast(&handle);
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

/// 当前前台窗口的原生句柄（`GetForegroundWindow`）；没有 / 非 Windows 为 `None`。
#[cfg(windows)]
#[must_use]
pub fn foreground_window_handle() -> Option<isize> {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    // SAFETY: GetForegroundWindow 无参数、无前置条件，只返回一个句柄值（可能为空），
    // 这里只把它当整数比较，不解引用。
    let h = unsafe { GetForegroundWindow() };
    (!h.is_null()).then_some(h as isize)
}

#[cfg(not(windows))]
#[must_use]
pub fn foreground_window_handle() -> Option<isize> {
    None
}

/// 独立面板丢失后的补建（AR-10）：四个面板共用一道闸门，同一阵里丢的几扇合成一次补建。
fn request_panel_rebuild(app: &AppHandle, panel: ExtraPanel) {
    use crate::policy::{LostWindow, RecoveryPlan};
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let (quitting, wanted) = ctx.with(|c| (c.is_quitting, c.settings.flag("extraWindows")));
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
                let (quitting, wanted) =
                    ctx.with(|c| (c.is_quitting, c.settings.flag("extraWindows")));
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
            if reason != crate::policy::SKIP_STORM || ctx.recovery().should_log_storm() {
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

/// 一个面板的防抖槽：事件代际 + 「有没有在途定时器」。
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
        let s = self.slot(panel);
        s.generation.fetch_add(1, Ordering::SeqCst);
        !s.pending.swap(true, Ordering::SeqCst)
    }

    /// 当前代际（定时器每轮起睡前记下）。
    pub(crate) fn generation(&self, panel: ExtraPanel) -> u64 {
        self.slot(panel).generation.load(Ordering::SeqCst)
    }

    /// 定时器睡醒：`seen` 之后没有新事件 → 放掉在途标记、返回 [`BoundsSettle::Save`]；
    /// 有新事件 → [`BoundsSettle::Wait`]（同一个定时器再睡一轮）。
    ///
    /// 放掉标记与新事件之间有一个窗口：放掉之后到来的事件若看到标记已空，会自己起定时器；
    /// 若没起（它先看到了旧标记），这里重新认领、再睡一轮——最后一次移动总有定时器兜住。
    pub(crate) fn settle(&self, panel: ExtraPanel, seen: u64) -> BoundsSettle {
        let s = self.slot(panel);
        if s.generation.load(Ordering::SeqCst) != seen {
            return BoundsSettle::Wait;
        }
        s.pending.store(false, Ordering::SeqCst);
        if s.generation.load(Ordering::SeqCst) != seen && !s.pending.swap(true, Ordering::SeqCst) {
            return BoundsSettle::Wait;
        }
        BoundsSettle::Save
    }

    /// 同步落过一次之后（关面板）：让在途定时器的这一轮作废（它醒来看到代际变了会再睡一轮，
    /// 窗口已不在就直接退场）。
    pub(crate) fn cancel(&self, panel: ExtraPanel) {
        self.slot(panel).generation.fetch_add(1, Ordering::SeqCst);
    }
}

/// 四个面板共用的落盘防抖器。
static BOUNDS_SAVE: BoundsSaveDebouncer = BoundsSaveDebouncer::new();

/// 面板几何落盘：静止满 500 ms 后写设置（走合并写，不在拖动路径上同步写盘）。
///
/// 真防抖（IR-D-22）：每个面板只有一个在途定时器，见 [`BoundsSaveDebouncer`]。
fn schedule_save_bounds(app: &AppHandle, panel: ExtraPanel) {
    if !BOUNDS_SAVE.note_event(panel) {
        // 已有在途定时器：它醒来看到代际变了会再睡一轮
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let seen = BOUNDS_SAVE.generation(panel);
            tokio::time::sleep(std::time::Duration::from_millis(EXTRA_PANEL_BOUNDS_SAVE_MS)).await;
            if BOUNDS_SAVE.settle(panel, seen) == BoundsSettle::Save {
                break;
            }
        }
        save_panel_bounds_now(&handle, panel);
    });
}

/// 立即把面板当前几何写进设置（合并写 + 排一次落盘）。窗口已不在就什么也不做。
///
/// 也在面板的 `CloseRequested` 里（主线程）同步调一次：窗口 getter 在主线程上直接执行、
/// 不经事件循环往返；写盘本身仍由 [`crate::app::schedule_settings_flush`] 在锁外排队。
fn save_panel_bounds_now(app: &AppHandle, panel: ExtraPanel) {
    let Some(win) = app.get_webview_window(panel.label()) else {
        return;
    };
    let Some(b) = current_bounds(&win) else {
        return;
    };
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    if record_panel_bounds(&ctx, panel, b) {
        crate::app::schedule_settings_flush(app);
    }
}

/// 把面板几何合并写进设置（只改内存，落盘由调用方排队）。返回是否写了。
///
/// 按「此刻到达」领号、经 [`AppContext::write_settings_ordered`] 的合并写（IR-D-17-r1）：剔除与记账
/// 在同一次持锁内完成。以前直接 `set_deferred`、不领号不记账——更早到达、命令体却排在后面的同键
/// 写不会被剔除，会把刚关掉的面板的几何盖回去。
fn record_panel_bounds(ctx: &AppContext, panel: ExtraPanel, b: SavedBounds) -> bool {
    let mut patch = serde_json::Map::new();
    patch.insert(panel.bounds_setting_key().to_string(), b.to_value());
    let seq = ctx.settings_order().fresh();
    // 合并写只改内存、不写盘，不会失败
    ctx.write_settings_ordered(&mut patch, seq, true)
        .unwrap_or(false)
}

/// 窗口当前几何（逻辑像素）。
fn current_bounds<R: tauri::Runtime>(win: &WebviewWindow<R>) -> Option<SavedBounds> {
    let scale = win.scale_factor().ok()?;
    let pos = win.outer_position().ok()?;
    let size = win.inner_size().ok()?;
    Some(SavedBounds {
        x: f64::from(pos.x) / scale,
        y: f64::from(pos.y) / scale,
        w: f64::from(size.width) / scale,
        h: f64::from(size.height) / scale,
    })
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
    if !ctx.with(|c| c.settings.flag("extraWindows")) {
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
        if let Some(b) = current_bounds(&win) {
            patch.insert(panel.bounds_setting_key().to_string(), b.to_value());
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
                recovery.note_owned_close(crate::policy::LostWindow::Panel(panel));
            }
        }
    }
    for win in open {
        destroy_window(&win);
    }
}

/// 当前显示器布局的指纹（读不到给空表）。
fn display_signature(app: &AppHandle) -> Vec<crate::policy::DisplaySig> {
    let Some(win) = main_window(app).or_else(|| overlay_window(app)) else {
        return Vec::new();
    };
    win.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let wa = m.work_area();
            crate::policy::DisplaySig {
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

/// 显示器增删 / 分辨率 / 缩放变了：悬浮层重贴跟窗目标、独立面板重新夹进工作区
/// （TS `main.ts:1046 refitOverlayDisplay`，挂在 `screen` 的三个事件上；这里由进程探测那一拍轮询，CR-54）。
pub fn refit_on_display_change(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    if ctx.with(|c| c.is_quitting) {
        return;
    }
    let sig = display_signature(app);
    // 毒化照用（IR2-J-09）：基线只是上一次的显示器指纹，旧实现毒化后恒判「没变」、整会话不再重排
    let changed = crate::supervise::lock_recover(&ctx.runtime().display_watch)
        .0
        .observe(sig);
    if changed {
        tracing::info!("[windows] 显示器布局变化，重贴悬浮层并重排独立面板");
        crate::overlay::apply_overlay_geometry(app);
        refit_extra_windows_to_displays(app);
    }
}

/// 显示器增删 / 分辨率变化后：把每个面板按当前坐标重新夹进工作区（M-05）。
pub fn refit_extra_windows_to_displays(app: &AppHandle) {
    // A2-03：每个面板按它**当前所在**的显示器夹，副屏上的不再被拽回主屏
    let monitors = display_areas(app);
    let primary = primary_work_area(app);
    for panel in EXTRA_PANELS {
        let Some(win) = app.get_webview_window(panel.label()) else {
            continue;
        };
        let Some(b) = current_bounds(&win) else {
            continue;
        };
        let next = resolve_extra_panel_bounds_on_displays(
            SavedBounds {
                x: b.x,
                y: b.y,
                w: b.w,
                h: b.h,
            },
            panel.offset_x(),
            &monitors,
            &primary,
        );
        if (next.x - b.x).abs() < f64::EPSILON
            && (next.y - b.y).abs() < f64::EPSILON
            && (next.width - b.w).abs() < f64::EPSILON
            && (next.height - b.h).abs() < f64::EPSILON
        {
            continue;
        }
        let _ = win.set_position(LogicalPosition::new(next.x, next.y));
        let _ = win.set_size(LogicalSize::new(next.width, next.height));
    }
}

/// 按策略显隐一个窗口（避免无变化时反复调用）。
pub fn apply_window_visibility(win: &WebviewWindow, should_show: bool) {
    use crate::policy::WindowVisibilityAction as A;
    let visible = win.is_visible().unwrap_or(false);
    match crate::policy::window_visibility_action(should_show, visible) {
        // 显示不抢焦点：悬浮层与独立面板建窗时都设了 focused(false)（面板见 IR2-J-03），
        // tao 的「不聚焦」标记常驻，之后每次 show() 都走 SW_SHOWNOACTIVATE（= Electron showInactive）
        A::Show => {
            if win.show().is_ok() {
                note_overlay_visible(win, true);
            }
        }
        A::Hide => {
            if win.hide().is_ok() {
                note_overlay_visible(win, false);
            }
        }
        A::None => note_overlay_visible(win, visible),
    }
}

/// 悬浮层显隐 → 几何缓存（AR-09）。别的窗口不记。
fn note_overlay_visible(win: &WebviewWindow, visible: bool) {
    if win.label() != OVERLAY_LABEL {
        return;
    }
    if let Some(ctx) = win.try_state::<AppContext>() {
        ctx.update_overlay_geom(|g| {
            if let Some(geom) = g.as_mut() {
                geom.visible = visible;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{
        extra_panel_requested_size, fit_bounds_to_work_area, resolve_extra_panel_bounds,
        resolve_extra_panel_bounds_on_displays, taskbar_flash_spec, SavedBounds,
        EXTRA_WIN_MIN_HEIGHT, EXTRA_WIN_MIN_WIDTH,
    };
    use crate::policy::{ExtraPanel, MonitorArea};
    use hm_core::types::DipRect;
    use serde_json::json;

    /// A2-12 接线守卫：主窗显示之后要补扫剪贴板、重算轮询节拍（TS `mainWin.on('show')`）。
    /// `show_main_window` 绑死 `AppHandle<Wry>` 起不了单测，只能在源码上钉住这一步。
    #[test]
    fn show_main_window_resyncs_the_clipboard_watch() {
        let src = include_str!("windows.rs");
        let body = src
            .split("pub fn show_main_window(")
            .nth(1)
            .and_then(|s| s.split("\npub fn ").next())
            .expect("show_main_window 的函数体");
        assert!(
            body.contains("crate::clipboard::on_main_window_shown("),
            "显示主窗后没有补扫剪贴板 / 重算节拍"
        );
    }

    /// A2-17（CR-53 接线）：主窗 `Destroyed` 必须走 `on_main_window_closed`（悬浮层与独立面板一并
    /// 销毁）。MockRuntime 不派发窗口事件，这一跳只能在源码上钉住；收尾本身的行为由
    /// `wiring_tests::main_window_destroyed_tears_down_overlay_and_panels` 在 MockRuntime 下断言。
    #[test]
    fn main_window_destroyed_event_routes_to_teardown() {
        let src = include_str!("windows.rs");
        let body = src
            .split("pub fn attach_main_window(")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("attach_main_window 的函数体");
        assert!(
            body.contains("tauri::WindowEvent::Destroyed => on_main_window_closed(&handle)"),
            "主窗销毁后悬浮层 / 面板没有一并销毁（CR-53）"
        );
    }

    /// IR-D-22 接线守卫：面板几何「500 ms 防抖」必须是真防抖——每个面板只留一个待落盘定时器
    /// （旧实现每个 Moved / Resized 事件各起一个任务、各自做三次跨线程 getter 加一次合并写，
    /// 拖 3 s ≈ 180 个任务）；关面板（`CloseRequested`）时同步落一次几何（拖完 500 ms 内就关，
    /// 最后的位置不再丢）。事件回调绑死 `AppHandle<Wry>`，只能在源码上钉住；防抖器本身的行为见
    /// `bounds_save_debouncer_lands_once_per_burst`。
    #[test]
    fn panel_bounds_save_is_debounced_and_flushed_on_close() {
        let src = include_str!("windows.rs");
        let schedule = src
            .split("fn schedule_save_bounds(")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("schedule_save_bounds 的函数体");
        assert!(
            schedule.contains("BOUNDS_SAVE.note_event(panel)"),
            "每个事件都起任务：不是防抖"
        );
        assert!(schedule.contains("BOUNDS_SAVE.settle(panel, seen)"));
        let watcher = src
            .split("fn attach_lost_window_watcher(")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("attach_lost_window_watcher 的函数体");
        let close = watcher
            .split("tauri::WindowEvent::CloseRequested")
            .nth(1)
            .and_then(|s| s.split("tauri::WindowEvent::Destroyed").next())
            .expect("CloseRequested 分支");
        assert!(
            close.contains("save_panel_bounds_now(&handle, p)"),
            "关面板时没有同步落几何"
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
        assert!(super::record_panel_bounds(&ctx, ExtraPanel::Deck, now));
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
        ctx.with(|c| assert_eq!(c.settings.get(key), Some(&now.to_value())));
    }

    /// 源码里 `head` 起、到下一个顶格 `}` 为止的函数体（接线守卫用）。
    fn fn_body<'a>(src: &'a str, head: &str) -> &'a str {
        src.split(head)
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .unwrap_or_else(|| panic!("找不到 {head} 的函数体"))
    }

    /// IR2-J-02 / IR2-J-03 接线守卫：全屏悬浮层**点击不激活**（`focusable(false)`，Windows 上即
    /// `WS_EX_NOACTIVATE`）且**显示不激活**（`focused(false)`）；独立面板显示不激活，但**仍可聚焦**
    /// （搜索框、键盘导航要收键盘）。两个建窗函数绑死 `AppHandle<Wry>`，MockRuntime 的 builder
    /// 又把这两个参数直接丢掉，只能在源码上钉住。
    #[test]
    fn overlay_and_panel_windows_do_not_steal_focus() {
        let src = include_str!("windows.rs");
        let overlay = fn_body(src, "pub fn create_overlay_window(");
        assert!(
            overlay.contains(".focusable(false)"),
            "悬浮层可被点击激活：未锁定时点面板会抢走炉石前台，Alt+F4 关掉的是悬浮层（IR2-J-02）"
        );
        assert!(overlay.contains(".focused(false)"), "悬浮层显示时会抢焦点");
        let panel = fn_body(src, "pub fn create_extra_panel_window(");
        assert!(
            panel.contains(".focused(false)"),
            "面板每次重新显示都走 SW_SHOW：抢炉石前台或让任务栏按钮闪烁（IR2-J-03）"
        );
        assert!(
            !panel.contains(".focusable("),
            "独立面板必须保持可聚焦（搜索框、键盘导航只放在面板窗）"
        );
    }

    /// IR2-J-02：全屏悬浮层的关闭请求一律拦下（放行 = 销毁后 400 ms 补建，钉住的大图 / 展开的弹层
    /// 全丢）；独立面板照常放行并记为用户关闭（TS 同，随后的 `Destroyed` 不补建）。
    /// 事件回调绑死 `AppHandle<Wry>`、MockRuntime 也不派发窗口事件，接线那一跳在源码上钉住。
    #[test]
    fn overlay_close_request_is_prevented_panels_close_as_user() {
        use super::{close_request_plan, CloseRequestPlan};
        assert_eq!(close_request_plan(None), CloseRequestPlan::Prevent);
        for p in crate::policy::EXTRA_PANELS {
            assert_eq!(close_request_plan(Some(p)), CloseRequestPlan::UserClose(p));
        }
        let src = include_str!("windows.rs");
        let watcher = fn_body(src, "fn attach_lost_window_watcher(");
        let close = watcher
            .split("tauri::WindowEvent::CloseRequested")
            .nth(1)
            .and_then(|s| s.split("tauri::WindowEvent::Destroyed").next())
            .expect("CloseRequested 分支");
        assert!(
            close.contains("close_request_plan(panel)"),
            "CloseRequested 没有按 close_request_plan 分流"
        );
        assert!(
            close.contains("CloseRequestPlan::Prevent => api.prevent_close()"),
            "悬浮层的关闭请求没有拦下：Alt+F4 会销毁悬浮层（IR2-J-02）"
        );
    }

    /// IR2-J-15：切换界面语言后，存活的独立面板窗逐个换成新语言的标题；没开的面板不动。
    /// MockRuntime 的 `set_title` / `title` 是空实现，标题内容在 `extra_panel_titles` 上断言，
    /// 「对每扇存活面板都设了」由返回的扇数断言；`ApplyLanguage` 的接线在源码上钉住。
    #[test]
    fn language_switch_retitles_live_panel_windows() {
        use tauri::Manager as _;
        let (app, dir) =
            crate::test_support::mock_app_with_ctx(&["main", "panel-deck", "panel-bg"]);
        let locales = dir.path().join("locales-j15");
        std::fs::create_dir_all(&locales).expect("建字典目录");
        std::fs::write(
            locales.join("en-US.json"),
            r#"{"win.extraDeckTitle":"HearthMate — Deck","win.extraBgTitle":"HearthMate — Battlegrounds"}"#,
        )
        .expect("写字典");
        let ctx = app.state::<crate::context::AppContext>();
        let before = super::extra_panel_titles(&ctx);
        ctx.with(|c| c.i18n = crate::context::I18n::read(&locales, "en-US"));
        let after = super::extra_panel_titles(&ctx);
        let title = |v: &[(ExtraPanel, String)], p: ExtraPanel| {
            v.iter()
                .find(|(q, _)| *q == p)
                .map(|(_, t)| t.clone())
                .expect("四个面板都有标题")
        };
        assert_ne!(title(&before, ExtraPanel::Deck), "HearthMate — Deck");
        assert_eq!(title(&after, ExtraPanel::Deck), "HearthMate — Deck");
        assert_eq!(title(&after, ExtraPanel::Bg), "HearthMate — Battlegrounds");
        assert_eq!(
            super::retitle_extra_panels(app.handle()),
            2,
            "两扇存活的面板都换标题，没开的不算"
        );
        let core = include_str!("ipc/core.rs");
        let apply = core
            .split("SideEffect::ApplyLanguage(lang) => {")
            .nth(1)
            .and_then(|s| s.split("SideEffect::ClickThroughLocked").next())
            .expect("ApplyLanguage 分支");
        let swap = apply.find("c.i18n = loaded").expect("换字典");
        let retitle = apply
            .find("crate::windows::retitle_extra_panels(app)")
            .expect("切语言没有给独立面板换标题（IR2-J-15）");
        assert!(swap < retitle, "先换字典再换标题");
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

    /// A2-03 接线守卫：建窗与 refit 都走显示器匹配，不再直接按主屏工作区夹。
    /// 两个函数绑死 `AppHandle<Wry>` 起不了单测，只能在源码上钉住。
    #[test]
    fn panel_creation_and_refit_use_display_matching() {
        let src = include_str!("windows.rs");
        for head in [
            "pub fn create_extra_panel_window(",
            "pub fn refit_extra_windows_to_displays(",
        ] {
            let body = src
                .split(head)
                .nth(1)
                .and_then(|s| s.split("\n}\n").next())
                .expect("函数体");
            assert!(
                body.contains("resolve_extra_panel_bounds_on_displays(")
                    && body.contains("display_areas(app)"),
                "{head} 没有按面板所在显示器夹取"
            );
            assert!(
                !body.contains("resolve_extra_panel_bounds("),
                "{head} 仍直接按单一（主屏）工作区夹取"
            );
        }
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
}
