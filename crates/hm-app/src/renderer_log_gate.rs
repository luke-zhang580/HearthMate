//! 渲染层日志闸（WP-2C 预声明的空模块，L0 基础设施）：`RendererLogGate`。
//!
//! 将从 `src/ipc/renderer_log.rs` 搬来（W1 / P1-2，切法 B4），旧位置留 `pub use`；要连同 diagnostics → renderer_log_gate
//! 一起改才能消掉 ipc ↔ diagnostics 的环。
