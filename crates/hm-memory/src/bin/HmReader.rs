//! HearthMate 只读内存侧车可执行文件（协议 v2）。
//!
//! 主循环在 `hm_memory::runner::sidecar`、状态机在 `hm_memory::runner`，本文件只是入口——这样
//! 同一套逻辑既能作为独立进程跑（Node / Tauri 主进程拉起），也能被 hm-app 以 lib 方式在进程内复用。

fn main() {
    std::process::exit(hm_memory::runner::sidecar::main());
}
