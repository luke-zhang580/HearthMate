//! 取窗口句柄的小函数（WP-2C W0 预声明的模块，L0 基础设施）：`main_window()`、`overlay_window()`、
//! `foreground_window_handle()`。
//!
//! 从 `src/windows.rs` 搬来（W3 / P3-2，切法 B2）：policy / state / smoke / hotkeys / clipboard 只用到标签与这几个
//! 取窗口函数，标签进 `hm_domain::labels`、取窗口函数进本模块，它们就不必再依赖 windows。`windows.rs` 原位置
//! 留 `pub use`，`crate::windows::main_window` 等调用路径不变。

use hm_domain::labels::{MAIN_LABEL, OVERLAY_LABEL};
use tauri::{AppHandle, Manager as _, WebviewWindow};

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
