//! 诊断示例的 System 包装器：只用原子数记账，分配回调内不锁、不格式化、不分配。
//! 计数只描述实际经过此 GlobalAlloc 的请求；优化器省去的分配、堆开销和原生库分配均不在内。
//! https://doc.rust-lang.org/std/alloc/trait.GlobalAlloc.html

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[derive(Debug, Default)]
pub(super) struct CountingSystem {
    live_bytes: AtomicU64,
    live_blocks: AtomicU64,
    peak_bytes: AtomicU64,
    alloc_calls: AtomicU64,
    realloc_calls: AtomicU64,
    dealloc_calls: AtomicU64,
    failed_calls: AtomicU64,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Snapshot {
    pub live_requested_bytes: u64,
    pub live_blocks: u64,
    pub peak_requested_bytes: u64,
    pub alloc_calls: u64,
    pub realloc_calls: u64,
    pub dealloc_calls: u64,
    pub failed_calls: u64,
}

impl CountingSystem {
    pub const fn new() -> Self {
        Self {
            live_bytes: AtomicU64::new(0),
            live_blocks: AtomicU64::new(0),
            peak_bytes: AtomicU64::new(0),
            alloc_calls: AtomicU64::new(0),
            realloc_calls: AtomicU64::new(0),
            dealloc_calls: AtomicU64::new(0),
            failed_calls: AtomicU64::new(0),
        }
    }

    fn grow(&self, bytes: usize) {
        // GlobalAlloc 不得 unwind；累计计数即使溢出也不在分配回调里 panic。
        let live = self
            .live_bytes
            .fetch_add(bytes as u64, Relaxed)
            .wrapping_add(bytes as u64);
        self.peak_bytes.fetch_max(live, Relaxed);
    }

    fn allocated(&self, ptr: *mut u8, size: usize) {
        self.alloc_calls.fetch_add(1, Relaxed);
        if ptr.is_null() {
            self.failed_calls.fetch_add(1, Relaxed);
        } else {
            self.grow(size);
            self.live_blocks.fetch_add(1, Relaxed);
        }
    }

    /// 各字段分别采样；并发分配时不是事务快照，峰值也不是系统内存硬上限。
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            live_requested_bytes: self.live_bytes.load(Relaxed),
            live_blocks: self.live_blocks.load(Relaxed),
            peak_requested_bytes: self.peak_bytes.load(Relaxed),
            alloc_calls: self.alloc_calls.load(Relaxed),
            realloc_calls: self.realloc_calls.load(Relaxed),
            dealloc_calls: self.dealloc_calls.load(Relaxed),
            failed_calls: self.failed_calls.load(Relaxed),
        }
    }
}

// SAFETY: 分配、对齐、清零与重分配全部原样委托给 System；只在成功后调整请求字节记账。
// 回调只访问原子整数，不分配、不触碰用户载荷、不可能经格式化或锁重入本分配器。
unsafe impl GlobalAlloc for CountingSystem {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: 调用方保证非零且有效的 Layout，原样交给同一底层分配器。
        let ptr = unsafe { System.alloc(layout) };
        self.allocated(ptr, layout.size());
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: 同 alloc 的前置条件；System 同时履行清零约定。
        let ptr = unsafe { System.alloc_zeroed(layout) };
        self.allocated(ptr, layout.size());
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: 调用方交回本分配器仍拥有的块及其原 Layout，仅由 System 释放一次。
        unsafe { System.dealloc(ptr, layout) };
        self.live_bytes.fetch_sub(layout.size() as u64, Relaxed);
        self.live_blocks.fetch_sub(1, Relaxed);
        self.dealloc_calls.fetch_add(1, Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: 调用方保证当前块 / Layout 匹配、new_size 非零且对齐后不溢出 isize。
        // System 成功才转移旧块所有权；失败时旧块仍属于调用方，记账也保持原值。
        let next = unsafe { System.realloc(ptr, layout, new_size) };
        self.realloc_calls.fetch_add(1, Relaxed);
        if next.is_null() {
            self.failed_calls.fetch_add(1, Relaxed);
        } else if new_size >= layout.size() {
            self.grow(new_size - layout.size());
        } else {
            self.live_bytes
                .fetch_sub((layout.size() - new_size) as u64, Relaxed);
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_round_trip_preserves_alignment_zeroing_and_reallocated_contents() {
        let allocator = CountingSystem::new();
        let small = Layout::from_size_align(17, 64).expect("布局");
        let zeroed = Layout::from_size_align(64, 16).expect("布局");
        // SAFETY: 所有布局非零；每次成功重分配后只使用新指针与新大小，最终各释放一次。
        unsafe {
            let first = allocator.alloc(small);
            assert!(!first.is_null());
            assert_eq!(first as usize % 64, 0);
            first.write_bytes(0x5a, small.size());
            let zeros = allocator.alloc_zeroed(zeroed);
            assert!(!zeros.is_null());
            assert!(std::slice::from_raw_parts(zeros, 64)
                .iter()
                .all(|b| *b == 0));
            assert_eq!(allocator.snapshot().live_requested_bytes, 81);
            assert_eq!(allocator.snapshot().live_blocks, 2);

            let large = allocator.realloc(first, small, 512);
            assert!(!large.is_null());
            assert_eq!(large as usize % 64, 0);
            assert!(std::slice::from_raw_parts(large, 17)
                .iter()
                .all(|b| *b == 0x5a));
            assert_eq!(allocator.snapshot().live_requested_bytes, 576);
            let shrunk =
                allocator.realloc(large, Layout::from_size_align(512, 64).expect("布局"), 8);
            assert!(!shrunk.is_null());
            assert!(std::slice::from_raw_parts(shrunk, 8)
                .iter()
                .all(|b| *b == 0x5a));
            allocator.dealloc(shrunk, Layout::from_size_align(8, 64).expect("布局"));
            allocator.dealloc(zeros, zeroed);
        }
        let stats = allocator.snapshot();
        assert_eq!((stats.live_requested_bytes, stats.live_blocks), (0, 0));
        assert_eq!(
            (stats.alloc_calls, stats.realloc_calls, stats.dealloc_calls),
            (2, 2, 2)
        );
        assert_eq!((stats.peak_requested_bytes, stats.failed_calls), (576, 0));
    }

    #[test]
    fn concurrent_allocations_balance_after_the_workers_join() {
        let allocator = std::sync::Arc::new(CountingSystem::new());
        let workers: Vec<_> = (0..8)
            .map(|worker| {
                let allocator = allocator.clone();
                std::thread::spawn(move || {
                    for i in 0..64 {
                        let layout = Layout::from_size_align(32 + i + worker, 16).expect("布局");
                        // SAFETY: 有效的非零布局，块仅在本线程内使用并由同一分配器释放一次。
                        unsafe {
                            let ptr = allocator.alloc(layout);
                            assert!(!ptr.is_null());
                            ptr.write_bytes(0x33, layout.size());
                            std::hint::black_box(std::slice::from_raw_parts(ptr, layout.size()));
                            allocator.dealloc(ptr, layout);
                        }
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().expect("分配线程");
        }
        let stats = allocator.snapshot();
        assert_eq!((stats.live_requested_bytes, stats.live_blocks), (0, 0));
        assert_eq!(
            (stats.alloc_calls, stats.dealloc_calls, stats.failed_calls),
            (512, 512, 0)
        );
    }
}
