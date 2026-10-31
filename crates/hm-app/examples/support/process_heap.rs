//! 默认进程堆的已分配 / 已提交空间，不能代表进程内所有原生堆。
//! HeapSummary 在较旧 Windows 不存在，因此运行时查导出；没有接口或调用失败都不伪造零。
//! https://learn.microsoft.com/en-us/windows/win32/api/heapapi/nf-heapapi-heapsummary
//! https://learn.microsoft.com/en-us/windows/win32/api/heapapi/ns-heapapi-heap_summary

use std::io;

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct HeapSample {
    pub allocated_bytes: usize,
    pub committed_bytes: usize,
    pub reserved_bytes: usize,
    pub max_reserve_bytes: usize,
}

#[cfg(windows)]
pub(super) fn read() -> io::Result<HeapSample> {
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows_sys::Win32::System::Memory::{GetProcessHeap, HEAP_SUMMARY};
    type Summarize =
        unsafe extern "system" fn(HANDLE, u32, *mut HEAP_SUMMARY) -> windows_sys::core::BOOL;
    static SUMMARY: OnceLock<Option<Summarize>> = OnceLock::new();
    let summarize = SUMMARY
        .get_or_init(|| {
            // SAFETY: 两个名称静态 NUL 结尾；kernel32 在进程存活期间一直加载，不释放模块句柄。
            let address = unsafe {
                let module = GetModuleHandleA(c"kernel32.dll".as_ptr().cast());
                if module.is_null() {
                    return None;
                }
                GetProcAddress(module, c"HeapSummary".as_ptr().cast())
            }?;
            // SAFETY: 此导出的 WINAPI 签名与 heapapi.h / windows-sys 的 HeapSummary 完全一致。
            Some(unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Summarize>(address)
            })
        })
        .ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "HeapSummary 不可用"))?;
    let mut summary = HEAP_SUMMARY {
        cb: std::mem::size_of::<HEAP_SUMMARY>() as u32,
        ..Default::default()
    };
    // SAFETY: GetProcessHeap 不接收入参；只读取当前进程的默认堆句柄。
    let heap = unsafe { GetProcessHeap() };
    if heap.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: 已检查成功取得的默认进程堆在进程存活期间有效，不枚举可能被其它线程销毁的私有堆。
    // 输出结构完整可写、cb 已初始化、flags 为文档规定的 0；不释放或更改堆。
    if unsafe { summarize(heap, 0, &mut summary) } == 0 {
        return Err(io::Error::other(format!(
            "HeapSummary 返回 FALSE：{}",
            io::Error::last_os_error()
        )));
    }
    Ok(HeapSample {
        allocated_bytes: summary.cbAllocated,
        committed_bytes: summary.cbCommitted,
        reserved_bytes: summary.cbReserved,
        max_reserve_bytes: summary.cbMaxReserve,
    })
}

#[cfg(not(windows))]
pub(super) fn read() -> io::Result<HeapSample> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "默认进程堆摘要仅接入 Windows",
    ))
}
