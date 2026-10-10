//! 取窗口句柄的小函数（WP-2C 预声明的空模块，L0 基础设施）：`main_window()`、`overlay_window()` 等。
//!
//! 将从 `src/windows.rs` 搬来（W3 / P3-2，切法 B2）：policy / state / smoke / hotkeys / clipboard 只用到标签与这两个
//! 取窗口函数，标签进 `hm_domain::labels`、取窗口函数进本模块，它们就不必再依赖 windows。
