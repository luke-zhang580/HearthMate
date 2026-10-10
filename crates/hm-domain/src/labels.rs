//! 窗口标签常量（主窗 / 叠加层的 Tauri label）。
//!
//! 从 hm-app `src/windows.rs` 搬来（W1 / P1-1）；`windows.rs` 原位置改为 `pub use`，
//! `crate::windows::MAIN_LABEL` 等调用路径不变。独立面板的 label 由 [`crate::policy::ExtraPanel::label`] 给出。

/// 主窗 label（与 `tauri.conf.json` 一致）。
pub const MAIN_LABEL: &str = "main";
/// 全屏悬浮层 label（与 `capabilities/overlay.json` 一致）。
pub const OVERLAY_LABEL: &str = "overlay";
