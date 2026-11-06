//! # hm-memory
//!
//! HearthMate 只读内存侧车（Rust；2026-09-19 由仓库根的 `sidecar-rs/` 迁入本工作区）。
//!
//! 不注入、不调用远程函数；只有 `OpenProcess(VM_READ | QUERY_INFORMATION)` +
//! `ReadProcessMemory`。算法参考 <https://github.com/hackf5/unityspy>（MIT）的
//! AssemblyImageFactory / MonoLibraryOffsets。
//!
//! 本 crate 同时是：
//!
//! - **lib**：给 hm-app 的进程内读取线程用。对外主要是 [`Reader`]（炉石语义层）、
//!   [`WindowTracker`]（协议 §3 的窗口跟踪 + 变化检测）与 [`protocol`] 里的协议结构；
//! - **bin `HmReader`**：独立进程侧车，stdout 逐行 JSON，协议对 v1 完全向后兼容。
//!   入口在 `src/bin/HmReader.rs`，主循环在 [`runner::sidecar`]。
//!
//! Win32 调用只存在于 `proc` 与 `window` 的 `#[cfg(windows)]` 分支；非 Windows 有占位
//! 实现，`cargo test` / `cargo build` 在开发机上可跑，侧车会稳定输出未附着帧。
//!
//! 协议规格见 `docs/侧车协议v2.md`，构建与真机复验清单见本目录 `README.md`。
//!
//! 每个 `unsafe` 块都要紧挨着一条 `// SAFETY:` 写明前置条件（C3-11）；Win32 分支只在
//! Windows 目标上参与编译，本机用 `cargo clippy --target x86_64-pc-windows-gnu` 交叉检查
//! （CI 的 windows-clippy 作业同口径）。

#![warn(clippy::undocumented_unsafe_blocks)]

pub mod hs;
pub mod mem;
pub mod mono;
pub mod offsets;
pub mod pe;
pub mod proc;
pub mod protocol;
pub mod runner;
pub mod sched;
pub mod window;

pub use hs::Reader;
pub use mem::Mem;
pub use offsets::{MonoOffsets, OffsetsTable};
pub use protocol::{Frame, HsWindow, MonitorRect, Rect, WindowMode, SIDECAR_VERSION};
pub use window::WindowTracker;
