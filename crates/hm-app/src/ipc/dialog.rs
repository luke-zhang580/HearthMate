//! 原生文件对话框与消息框的唯一构造入口（主窗可见时挂为父窗，UI6）。
//!
//! 选文件 / 选目录 / 存文件一律走异步回调 + oneshot 而不是 `blocking_*`：`blocking_save_file` 等在主线程上调用
//! 会死锁，而 Tauri 命令跑在哪个线程不由我们决定。`pick_*` 取消时一律回 `None`。

use std::path::{Path, PathBuf};

use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt as _, FilePath};

/// 原生对话框的父窗（UI6）：主窗在、可见且没最小化时返回主窗。
///
/// 挂了父窗，对话框才会压在主窗之上、模态挡住主窗，不会掉到主窗背后让人以为程序卡住。
/// 主窗藏在托盘或最小化时不挂：挂到看不见的窗口上，对话框可能跟着看不见。
/// 取窗与两个取值都不碰 `Ctx` 锁，调用方也都不在锁内。
fn dialog_parent(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    crate::window_handles::main_window(app)
        .filter(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
}

/// 文件对话框：主窗可见时设为父窗。
fn file_dialog(app: &AppHandle) -> tauri_plugin_dialog::FileDialogBuilder<tauri::Wry> {
    let dialog = app.dialog().file();
    match dialog_parent(app) {
        Some(main) => dialog.set_parent(&main),
        None => dialog,
    }
}

/// 消息框：主窗可见时设为父窗。
pub(crate) fn message_dialog(
    app: &AppHandle,
    message: impl Into<String>,
) -> tauri_plugin_dialog::MessageDialogBuilder<tauri::Wry> {
    let dialog = app.dialog().message(message);
    match dialog_parent(app) {
        Some(main) => dialog.parent(&main),
        None => dialog,
    }
}

/// 等对话框回调交回的路径；对话框被关掉（回调没来）与取消同样回 `None`。
async fn picked(rx: tokio::sync::oneshot::Receiver<Option<FilePath>>) -> Option<PathBuf> {
    rx.await.ok().flatten().and_then(|p| p.into_path().ok())
}

/// 存文件。
pub(crate) async fn pick_save_file(
    app: &AppHandle,
    default_name: &str,
    filter_name: &str,
    extensions: &[&str],
) -> Option<PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    file_dialog(app)
        .set_file_name(default_name)
        .add_filter(filter_name, extensions)
        .save_file(move |p| {
            let _ = tx.send(p);
        });
    picked(rx).await
}

/// 选一个文件打开。筛选项只是对话框的默认项，用户照样能手打别的文件名，扩展名由调用方再查。
pub(crate) async fn pick_open_file(
    app: &AppHandle,
    filter_name: impl Into<String>,
    extensions: &[&str],
) -> Option<PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    file_dialog(app)
        .add_filter(filter_name, extensions)
        .pick_file(move |p| {
            let _ = tx.send(p);
        });
    picked(rx).await
}

/// 选目录。
pub(crate) async fn pick_folder(app: &AppHandle) -> Option<PathBuf> {
    pick_folder_from(app, None).await
}

/// 选目录，可指定起始位置。
pub(crate) async fn pick_folder_from(app: &AppHandle, start: Option<&Path>) -> Option<PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = file_dialog(app);
    if let Some(dir) = start {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_folder(move |p| {
        let _ = tx.send(p);
    });
    picked(rx).await
}
