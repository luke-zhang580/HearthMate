//! 设置页宿主元数据：本体与表驱动测试已下沉到 [`hm_domain::settings_ui_schema`]（WP-2C W4 / P4-1）。
//! 这里是垫片——`crate::settings::ui_schema::…`、`ipc/settings_ui.rs`、`windows.rs` 与
//! `ts_contract.rs` / `port_settings_schema.rs` / `settings_copy_locks.rs` 的 `hm_app::settings::ui_schema` 路径不变。

pub use hm_domain::settings_ui_schema::*;
