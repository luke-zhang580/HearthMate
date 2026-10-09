//! 叠加层 / 主窗的显隐与交互策略（纯判定）。
//!
//! 将从 hm-app `src/policy.rs` 整文件 `git mv` 过来（W1 / P1-1）：`hm_memory::protocol` 的 3 个函数
//! （`hs_window_fingerprint`、`window_mode_str`、`window_mode_vm`）留在 hm-app；窗口标签改取 [`crate::labels`]；
//! 同时从 hm-app `src/integrations/obs.rs` 搬入 `obs_should_hold_quit`。hm-app 原文件留垫片 `pub use`。
