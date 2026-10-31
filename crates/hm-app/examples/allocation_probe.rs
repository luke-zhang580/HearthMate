//! 仅供本地内存归因的原生宿主：同一 hm_app::run + System，额外记录 Rust 分配计数。
//!
//! 构建：`cargo build --locked -p hm-app --example allocation_probe --release --features tauri/custom-protocol`
//! 运行前把正式 runtime resources 放在 EXE 旁，使用独立 APPDATA / LOCALAPPDATA，设置
//! `HEARTHMATE_ALLOCATION_LOG` 指向尚不存在的 JSONL 文件；未指定日志就拒绝启动应用。
//! 计数器引入每次分配的原子操作和一个采样线程，不用于出货延迟 / CPU / RSS 预算验收。
//! 全局计数包含采样线程和 Rust 依赖；不含绕过 GlobalAlloc 的原生分配或分配器空闲空间。

#[path = "support/allocation_counts.rs"]
mod allocation_counts;
#[path = "support/process_heap.rs"]
mod process_heap;

use std::fs::OpenOptions;
use std::io::{self, BufWriter, Write};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[global_allocator]
static ALLOCATOR: allocation_counts::CountingSystem = allocation_counts::CountingSystem::new();
static STOP: AtomicBool = AtomicBool::new(false);

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Sample {
    elapsed_ms: u128,
    unix_ms: u128,
    allocations: allocation_counts::Snapshot,
    process_heap: Option<process_heap::HeapSample>,
    process_heap_error: Option<String>,
    capture_micros: u128,
}

fn main() -> io::Result<()> {
    let path = std::env::var_os("HEARTHMATE_ALLOCATION_LOG").ok_or_else(|| {
        io::Error::other("设置 HEARTHMATE_ALLOCATION_LOG 与隔离数据目录后再运行诊断示例")
    })?;
    let file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let started = Instant::now();
    let sampler = std::thread::Builder::new()
        .name("allocation-probe".into())
        .spawn(move || -> io::Result<()> {
            let mut output = BufWriter::new(file);
            loop {
                // 先取计数，再序列化；缓冲在本线程启动时只分配一次。
                let capture = Instant::now();
                let allocations = ALLOCATOR.snapshot();
                let (process_heap, process_heap_error) = match process_heap::read() {
                    Ok(heap) => (Some(heap), None),
                    Err(error) => (None, Some(error.to_string())),
                };
                let sample = Sample {
                    elapsed_ms: started.elapsed().as_millis(),
                    unix_ms: SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_err(io::Error::other)?
                        .as_millis(),
                    allocations,
                    process_heap,
                    process_heap_error,
                    capture_micros: capture.elapsed().as_micros(),
                };
                serde_json::to_writer(&mut output, &sample)?;
                output.write_all(b"\n")?;
                output.flush()?;
                if STOP.load(Relaxed) {
                    return Ok(());
                }
                std::thread::park_timeout(Duration::from_secs(1));
            }
        })?;
    hm_app::run();
    STOP.store(true, Relaxed);
    sampler.thread().unpark();
    sampler
        .join()
        .map_err(|_| io::Error::other("分配采样线程异常退出"))?
}
