//! 进程定位、模块枚举与 ReadProcessMemory 封装。
//!
//! 访问掩码与 v1 完全一致，佐证 README「不注入、不写内存」：
//! `PROCESS_VM_READ`(0x0010) + `PROCESS_QUERY_INFORMATION`(0x0400)，
//! 不含 VM_OPERATION / VM_WRITE / CREATE_THREAD / SUSPEND_RESUME。

use crate::mem::Mem;

/// 炉石进程名（v1 用 Process.GetProcessesByName("Hearthstone")）。
#[cfg_attr(not(windows), allow(dead_code))]
pub const PROC_NAME: &str = "Hearthstone.exe";
/// Mono 运行时模块名，同时是帧里 `module` 字段的取值。
#[cfg_attr(not(windows), allow(dead_code))]
pub const MONO_DLL: &str = "mono-2.0-bdwgc.dll";
/// Unity 版本探测用模块（D8 的偏移表选表依据）。
#[cfg_attr(not(windows), allow(dead_code))]
pub const UNITY_DLL: &str = "UnityPlayer.dll";
/// 启动期不要碰进程：战网「正在运行炉石传说」时 Unity 仍在加载，闪屏也已经有主窗口。
#[cfg_attr(not(windows), allow(dead_code))]
pub const MIN_PROCESS_AGE_SEC: u64 = 8;

// 非 Windows 只保留形状（占位实现永不构造），字段未读属正常
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Default)]
pub struct ModuleInfo {
    pub base: u64,
    pub size: i64,
    pub path: String,
}

/// 附着结果：拿到进程句柄 + mono 模块 + （尽力得到的）Unity 版本。
pub struct Attached {
    pub pid: u32,
    pub mem: ProcMem,
    pub mono: ModuleInfo,
    pub unity_version: Option<String>,
}

#[cfg_attr(not(windows), allow(dead_code))]
pub enum FindOutcome {
    /// 已附着
    Attached(Box<Attached>),
    /// 进程在但 mono 尚未加载（v1：pid 有值、attached=false）
    ProcessOnly(u32),
    /// 进程在，但每个候选都 `OpenProcess` 被拒（ERROR_ACCESS_DENIED）：炉石 / 战网以管理员运行、
    /// 或安全软件拦了 `PROCESS_VM_READ`（F2-10：此前与「未加载 mono」混成一种）
    Denied(u32),
    NotRunning,
}

/// 候选进程都没附着上时该报哪一种（跨平台纯函数，便于在非 Windows 上测）：
/// 一个都没打开、且至少一个是被拒 → [`FindOutcome::Denied`]；否则仍是「进程在、未就绪」。
#[must_use]
pub fn unattached_outcome(
    first_pid: u32,
    opened_any: bool,
    denied_pid: Option<u32>,
) -> FindOutcome {
    match denied_pid {
        Some(pid) if !opened_any => FindOutcome::Denied(pid),
        _ => FindOutcome::ProcessOnly(first_pid),
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ACCESS_DENIED, FILETIME, HANDLE, MAX_PATH,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO,
    };
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        EnumProcessModulesEx, GetModuleFileNameExW, GetModuleInformation, LIST_MODULES_ALL,
        MODULEINFO,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
    };

    const STILL_ACTIVE: u32 = 259;

    pub struct ProcMem {
        handle: HANDLE,
    }

    impl ProcMem {
        pub fn open(pid: u32) -> Option<Self> {
            // 仅 VM_READ | QUERY_INFORMATION，无法 WriteProcessMemory / 远程线程注入
            let handle =
                unsafe { OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_INFORMATION, 0, pid) };
            if handle.is_null() {
                return None;
            }
            Some(ProcMem { handle })
        }

        pub fn alive(&self) -> bool {
            let mut code: u32 = 0;
            unsafe { GetExitCodeProcess(self.handle, &mut code) != 0 && code == STILL_ACTIVE }
        }

        /// 枚举模块，找指定名字的那个。
        pub fn find_module(&self, want: &str) -> Option<ModuleInfo> {
            let mut mods: Vec<HANDLE> = vec![std::ptr::null_mut(); 1024];
            let mut needed: u32 = 0;
            let cb = (mods.len() * std::mem::size_of::<HANDLE>()) as u32;
            if unsafe {
                EnumProcessModulesEx(
                    self.handle,
                    mods.as_mut_ptr() as *mut _,
                    cb,
                    &mut needed,
                    LIST_MODULES_ALL,
                )
            } == 0
            {
                return None;
            }
            let count = (needed as usize / std::mem::size_of::<HANDLE>()).min(mods.len());
            for &m in mods.iter().take(count) {
                let mut buf = [0u16; MAX_PATH as usize * 2];
                let n = unsafe {
                    GetModuleFileNameExW(
                        self.handle,
                        m as *mut _,
                        buf.as_mut_ptr(),
                        buf.len() as u32,
                    )
                };
                if n == 0 {
                    continue;
                }
                let path = std::ffi::OsString::from_wide(&buf[..n as usize])
                    .to_string_lossy()
                    .to_string();
                let name = path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string();
                if !name.eq_ignore_ascii_case(want) {
                    continue;
                }
                let mut mi: MODULEINFO = unsafe { std::mem::zeroed() };
                if unsafe {
                    GetModuleInformation(
                        self.handle,
                        m as *mut _,
                        &mut mi,
                        std::mem::size_of::<MODULEINFO>() as u32,
                    )
                } == 0
                {
                    continue;
                }
                return Some(ModuleInfo {
                    base: mi.lpBaseOfDll as u64,
                    size: mi.SizeOfImage as i64,
                    path,
                });
            }
            None
        }
    }

    impl Drop for ProcMem {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe { CloseHandle(self.handle) };
                self.handle = std::ptr::null_mut();
            }
        }
    }

    impl Mem for ProcMem {
        fn read_into(&self, addr: u64, buf: &mut [u8]) -> bool {
            if addr == 0 || buf.is_empty() {
                return false;
            }
            let mut read: usize = 0;
            let ok = unsafe {
                ReadProcessMemory(
                    self.handle,
                    addr as *const std::ffi::c_void,
                    buf.as_mut_ptr() as *mut std::ffi::c_void,
                    buf.len(),
                    &mut read,
                )
            };
            ok != 0 && read == buf.len()
        }
    }

    fn filetime_to_u64(ft: FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64
    }

    fn now_filetime() -> u64 {
        // GetSystemTimes 的 idle/kernel/user 不是墙钟；用 GetSystemTimeAsFileTime 的等价物：
        // 这里直接取 UNIX 纪元换算，避免再引一个 API。
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        // FILETIME 纪元 1601-01-01，与 UNIX 纪元相差 11644473600 秒
        (now.as_secs() + 11_644_473_600) * 10_000_000 + now.subsec_nanos() as u64 / 100
    }

    fn process_age_sec(mem: &ProcMem) -> Option<u64> {
        let mut creation = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut exit = creation;
        let mut kernel = creation;
        let mut user = creation;
        if unsafe { GetProcessTimes(mem.handle, &mut creation, &mut exit, &mut kernel, &mut user) }
            == 0
        {
            return None;
        }
        let created = filetime_to_u64(creation);
        let now = now_filetime();
        Some(now.saturating_sub(created) / 10_000_000)
    }

    /// 枚举同名进程 pid（快照式，避免 .NET Process 类的开销）。
    fn hearthstone_pids() -> Vec<u32> {
        let mut out = Vec::new();
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap.is_null() {
            return out;
        }
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = unsafe { Process32FirstW(snap, &mut entry) };
        while ok != 0 {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = std::ffi::OsString::from_wide(&entry.szExeFile[..len])
                .to_string_lossy()
                .to_string();
            if name.eq_ignore_ascii_case(PROC_NAME) {
                out.push(entry.th32ProcessID);
            }
            ok = unsafe { Process32NextW(snap, &mut entry) };
        }
        unsafe { CloseHandle(snap) };
        out
    }

    /// `UnityPlayer.dll` 的文件版本 → "2022.3.20"，供偏移表选表（D8）。
    fn unity_version(path: &str) -> Option<String> {
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut handle: u32 = 0;
        let size = unsafe { GetFileVersionInfoSizeW(wide.as_ptr(), &mut handle) };
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if unsafe { GetFileVersionInfoW(wide.as_ptr(), 0, size, buf.as_mut_ptr() as *mut _) } == 0 {
            return None;
        }
        let root: Vec<u16> = "\\".encode_utf16().chain(std::iter::once(0)).collect();
        let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let mut len: u32 = 0;
        if unsafe { VerQueryValueW(buf.as_ptr() as *const _, root.as_ptr(), &mut ptr, &mut len) }
            == 0
            || ptr.is_null()
            || (len as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        let info = unsafe { &*(ptr as *const VS_FIXEDFILEINFO) };
        let major = info.dwFileVersionMS >> 16;
        let minor = info.dwFileVersionMS & 0xffff;
        let build = info.dwFileVersionLS >> 16;
        Some(format!("{major}.{minor}.{build}"))
    }

    pub fn find_hearthstone() -> FindOutcome {
        let pids = hearthstone_pids();
        let Some(&first) = pids.first() else {
            return FindOutcome::NotRunning;
        };
        let mut opened_any = false;
        let mut denied: Option<u32> = None;
        for pid in pids {
            let Some(mem) = ProcMem::open(pid) else {
                // 区分「权限被拒」与别的失败（进程刚退出等）：前者要给用户一句能照做的话（F2-10）
                if unsafe { GetLastError() } == ERROR_ACCESS_DENIED {
                    denied.get_or_insert(pid);
                }
                continue;
            };
            opened_any = true;
            // 进程活满 8s 且有顶层窗口再附着（闪屏期 Unity 还没加载 mono）
            if process_age_sec(&mem).unwrap_or(0) < MIN_PROCESS_AGE_SEC {
                continue;
            }
            if crate::window::find_main_window(pid).is_none() {
                continue;
            }
            let Some(mono) = mem.find_module(MONO_DLL) else {
                continue;
            };
            let unity_version = mem
                .find_module(UNITY_DLL)
                .and_then(|m| unity_version(&m.path));
            return FindOutcome::Attached(Box::new(Attached {
                pid,
                mem,
                mono,
                unity_version,
            }));
        }
        // 进程在但尚未加载 mono；或者全部被拒
        super::unattached_outcome(first, opened_any, denied)
    }

    pub fn process_alive(mem: &ProcMem) -> bool {
        mem.alive()
    }

    /// 进程创建时刻（epoch ms）。只要 `PROCESS_QUERY_LIMITED_INFORMATION`：炉石 / 战网以管理员
    /// 运行时 VM_READ 会被拒，这一档普通权限仍打得开（F2-01 判「需要重启炉石」用）。
    pub fn process_created_ms(pid: u32) -> Option<i64> {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return None;
        }
        let mut creation = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut exit = creation;
        let mut kernel = creation;
        let mut user = creation;
        let ok =
            unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) };
        unsafe { CloseHandle(handle) };
        if ok == 0 {
            return None;
        }
        super::filetime_to_epoch_ms(filetime_to_u64(creation))
    }
}

/// FILETIME（1601-01-01 起的 100 ns 计数）→ UNIX epoch 毫秒；早于 1970 视为无效。
#[cfg_attr(not(windows), allow(dead_code))]
fn filetime_to_epoch_ms(ft: u64) -> Option<i64> {
    const EPOCH_DIFF_100NS: u64 = 11_644_473_600 * 10_000_000;
    let since_unix = ft.checked_sub(EPOCH_DIFF_100NS)?;
    i64::try_from(since_unix / 10_000).ok()
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    /// 非 Windows 占位：永远「没找到炉石」，侧车照常输出 detached 帧。
    #[allow(dead_code)]
    pub struct ProcMem;

    #[allow(dead_code)]
    impl ProcMem {
        pub fn open(pid: u32) -> Option<Self> {
            let _ = pid;
            None
        }

        pub fn alive(&self) -> bool {
            false
        }

        pub fn find_module(&self, want: &str) -> Option<ModuleInfo> {
            let _ = want;
            None
        }
    }

    impl Mem for ProcMem {
        fn read_into(&self, _addr: u64, _buf: &mut [u8]) -> bool {
            false
        }
    }

    pub fn find_hearthstone() -> FindOutcome {
        FindOutcome::NotRunning
    }

    pub fn process_alive(mem: &ProcMem) -> bool {
        mem.alive()
    }

    /// 非 Windows 占位：拿不到进程创建时间。
    pub fn process_created_ms(pid: u32) -> Option<i64> {
        let _ = pid;
        None
    }
}

pub use imp::{find_hearthstone, process_alive, process_created_ms, ProcMem};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_windows_host_reports_not_running() {
        // host 上的占位实现：既不会误报附着，也不会 panic
        assert!(matches!(find_hearthstone(), FindOutcome::NotRunning));
        assert!(ProcMem::open(1).is_none());
    }

    /// F2-10：全部被拒才报 Denied；打开过任何一个（只是还没加载 mono）仍是 ProcessOnly。
    #[test]
    fn unattached_outcome_separates_access_denied() {
        assert!(matches!(
            unattached_outcome(7, false, Some(7)),
            FindOutcome::Denied(7)
        ));
        assert!(matches!(
            unattached_outcome(7, true, Some(9)),
            FindOutcome::ProcessOnly(7)
        ));
        assert!(matches!(
            unattached_outcome(7, false, None),
            FindOutcome::ProcessOnly(7)
        ));
    }

    #[test]
    fn filetime_converts_to_epoch_ms() {
        // 1970-01-01T00:00:00Z
        assert_eq!(filetime_to_epoch_ms(116_444_736_000_000_000), Some(0));
        // 2026-09-23T00:00:00Z = 1_790_121_600_000 ms
        let ft = 116_444_736_000_000_000 + 1_790_121_600_000 * 10_000;
        assert_eq!(filetime_to_epoch_ms(ft), Some(1_790_121_600_000));
        assert_eq!(filetime_to_epoch_ms(0), None, "早于 1970 视为无效");
        // 非 Windows 占位
        #[cfg(not(windows))]
        assert_eq!(process_created_ms(1), None);
    }

    #[test]
    fn module_names_match_v1() {
        assert_eq!(MONO_DLL, "mono-2.0-bdwgc.dll");
        assert_eq!(crate::protocol::MONO_DLL, MONO_DLL);
        assert_eq!(PROC_NAME, "Hearthstone.exe");
    }
}
