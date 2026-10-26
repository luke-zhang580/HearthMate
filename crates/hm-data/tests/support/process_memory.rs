//! 基准进程自身的系统计数，不包含子进程；读取失败显式输出，不伪造零值。
//! Windows 工作集与私有提交量分列，峰值是整个进程生命周期的峰值（含造夹具）。

use std::io;

#[derive(Clone, Copy, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MemorySample {
    pub resident_bytes: u64,
    pub peak_resident_bytes: u64,
    pub private_commit_bytes: Option<u64>,
    pub resident_metric: &'static str,
}

#[cfg(windows)]
pub(super) fn read() -> io::Result<MemorySample> {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: size,
        ..Default::default()
    };
    // SAFETY: 当前进程伪句柄始终有效且无需关闭；counters 是可写的 EX 结构，前缀布局与 API
    // 接收的基本结构一致，按官方接口要求传完整 EX 大小，调用期间缓冲保持存活。
    // https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-getprocessmemoryinfo
    let ok =
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut counters).cast(), size) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(MemorySample {
        resident_bytes: counters.WorkingSetSize as u64,
        peak_resident_bytes: counters.PeakWorkingSetSize as u64,
        private_commit_bytes: Some(counters.PrivateUsage as u64),
        resident_metric: "Windows WorkingSetSize",
    })
}

#[cfg(target_os = "linux")]
pub(super) fn read() -> io::Result<MemorySample> {
    parse_proc_status(&std::fs::read_to_string("/proc/self/status")?)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(super) fn read() -> io::Result<MemorySample> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "本平台尚未接入驻留内存计数",
    ))
}

#[cfg(any(target_os = "linux", test))]
fn parse_proc_status(text: &str) -> io::Result<MemorySample> {
    let bytes = |key| {
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, format!("缺少或无效的 {key}"));
        let value = text
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find_map(|(name, value)| (name == key).then_some(value))
            .ok_or_else(invalid)?;
        let mut fields = value.split_whitespace();
        let kb = fields
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .ok_or_else(invalid)?;
        if fields.next() != Some("kB") || fields.next().is_some() {
            return Err(invalid());
        }
        kb.checked_mul(1024).ok_or_else(invalid)
    };
    Ok(MemorySample {
        resident_bytes: bytes("VmRSS")?,
        peak_resident_bytes: bytes("VmHWM")?,
        private_commit_bytes: None,
        resident_metric: "Linux /proc/self/status VmRSS",
    })
}

/// 系统采样在业务计时结束后进行；JSON 与原有耗时行并存，便于跨进程重复实测汇总。
pub(super) fn report(label: &str, elapsed_ms: Option<f64>) -> Option<MemorySample> {
    let (memory, error) = match read() {
        Ok(sample) => (Some(sample), None),
        Err(error) => (None, Some(error.to_string())),
    };
    eprintln!(
        "BENCH_SAMPLE {}",
        serde_json::json!({
            "label": label, "elapsedMs": elapsed_ms,
            "memory": memory, "memoryError": error,
        })
    );
    memory
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_status_keeps_resident_and_peak_distinct_in_bytes() {
        let s = parse_proc_status("Name:\tbench\nVmHWM:\t12345 kB\nVmRSS:\t10001 kB\n")
            .expect("系统状态");
        assert_eq!(s.resident_bytes, 10_241_024);
        assert_eq!(s.peak_resident_bytes, 12_641_280);
        assert_eq!(s.private_commit_bytes, None);
    }

    #[test]
    fn missing_invalid_or_overflowing_proc_counters_are_not_zero() {
        for text in [
            "Name:\tbench\n",
            "VmRSS: 10 kB\n",
            "VmRSS: 10 MB\nVmHWM: 20 kB\n",
            "VmRSS: bad kB\nVmHWM: 20 kB\n",
            "VmRSS: 18446744073709551615 kB\nVmHWM: 20 kB\n",
        ] {
            assert_eq!(
                parse_proc_status(text).unwrap_err().kind(),
                io::ErrorKind::InvalidData,
                "{text}"
            );
        }
    }
}
