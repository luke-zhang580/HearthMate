//! 主窗壳的宿主 VM（`AppState.status`）：本体已下沉到 [`hm_domain::status`]（健康汇总入口）与
//! [`hm_domain::status_input`]（`StatusInput` / `StatusFlags` / `SettingsView` 与判定小函数）（WP-2C W3 / P3-1，
//! 外审 A1 / A2），这里是垫片——`crate::status::…` 调用路径不变。`SettingsView` 由 [`crate::settings`] 为
//! `SettingsStore` 实现。

pub use hm_domain::status::*;
pub use hm_domain::status_input::*;
