//! 主窗壳状态页的健康汇总入口（`AppState.status`）。
//!
//! 将从 hm-app `src/status.rs` 的汇总部分搬来（W3 / P3-1）；输入结构与判定小函数拆到 [`crate::status_input`]，
//! 断开 status ↔ status_page ↔ onboarding 的环。hm-app 原文件留垫片 `pub use`。
