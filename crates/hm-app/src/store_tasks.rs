//! 存储层的 `AppHandle` 编排段（WP-2C 预声明的空模块，L3 服务）：落库链、刷盘循环等跨 watcher / engine / context 的任务。
//!
//! 将从 `src/stores.rs` 5367–6212 行搬来（W2 / P2-4，切法 B5）；`build_http_client` 不搬。stores.rs 暂留 `pub use`。
//! 搬迁不改锁、本模块不持新锁（方案 §5「锁序」）。
