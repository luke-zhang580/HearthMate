//! 窗口标签常量（主窗 / 叠加层的 Tauri label）。
//!
//! 从 hm-app `src/windows.rs` 搬来，调用方直接从本模块引。独立面板的 label 由
//! [`crate::policy::ExtraPanel::label`] 给出。

/// 主窗 label（与 `tauri.conf.json` 一致）。
pub const MAIN_LABEL: &str = "main";
/// 全屏悬浮层 label（与 `capabilities/overlay.json` 一致）。
pub const OVERLAY_LABEL: &str = "overlay";
