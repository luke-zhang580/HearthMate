//! HearthMate 只读内存侧车可执行文件（协议 v2）。
//!
//! 主循环在 `hm_memory::runner::sidecar`、状态机在 `hm_memory::runner`，本文件只是入口。外部工具
//! 以独立进程拉起它；hm-app 不起这个进程，在进程内直接复用同一套状态机。

fn main() {
    std::process::exit(hm_memory::runner::sidecar::main());
}
