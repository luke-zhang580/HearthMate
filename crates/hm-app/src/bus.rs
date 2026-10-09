//! 广播总线（WP-2C 预声明的空模块，L2.5）：`broadcast`、`emit_to_window`、`dispatch`、`forget_frame_channel`、`deliver_frame`。
//!
//! 将从 `src/app.rs` 2284–2600 行搬来（W2 / P2-2，切法 B1）：`flush_now` 的显隐刷新 / 闪烁 / 云刷新改成 app 启动时
//! 注册的钩子（`OnceLock<fn(&AppHandle)>`），本模块不再反向依赖 app；app.rs 暂留 `pub use`，调用点在 W3 / P3-2 改。
