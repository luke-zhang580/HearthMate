//! 主播模式脱敏：已整文件下沉到 [`hm_domain::streamer`]（WP-2C W1 / P1-3）。
//!
//! 本文件只是垫片（方案 §2.4），`crate::integrations::streamer::…` 的调用方不改。

pub use hm_domain::streamer::*;
