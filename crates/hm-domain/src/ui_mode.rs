//! 普通 / 专家模式的显示补丁（`ui_mode_show_patch`、`UI_MODE_SHOW_KEYS`、`NORMAL_MODULE_OFF`）。
//!
//! 将从 hm-app `src/onboarding.rs` 拆出（W3 / P3-1），断开 ui_schema → onboarding → status_page → ui_schema 的域内环。
