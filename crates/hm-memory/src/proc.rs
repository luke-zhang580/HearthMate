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
    /// 进程在，但每个候选都读不了：`OpenProcess` 被拒（ERROR_ACCESS_DENIED，炉石 / 战网以管理员运行、
    /// 或安全软件拦了 `PROCESS_VM_READ`），或打开成功却被剥掉了 `VM_READ`、模块枚举被拒（IR-D-27）
    /// （F2-10：此前与「未加载 mono」混成一种）
    Denied(u32),
    NotRunning,
}

/// 单个候选进程的附着探测结论（跨平台纯数据，便于在非 Windows 上测）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateProbe {
    /// `OpenProcess` 被拒（ERROR_ACCESS_DENIED）：炉石 / 战网以管理员运行，或安全软件拦了打开
    OpenDenied,
    /// 打开成功，但模块枚举被拒：句柄被安全软件（ObRegisterCallbacks 一类）剥掉了 `VM_READ`（IR-D-27）
    RightsStripped,
    /// 打开了但还没就绪（闪屏期 / 没有主窗口 / mono 还没加载 / 其它枚举失败）
    NotReady,
    /// 打开失败但不是被拒（进程刚退出等）
    Gone,
}

/// 候选进程都没附着上时该报哪一种（跨平台纯函数，便于在非 Windows 上测）：
/// 没有一个「打开了、只是还没就绪」、且至少一个被拒 → [`FindOutcome::Denied`]；否则仍是「进程在、未就绪」。
///
/// 句柄被剥权（[`CandidateProbe::RightsStripped`]）与 `OpenProcess` 被拒同样算「被拒」（IR-D-27）：
/// 打开是成功了，可拿到的句柄读不了内存，对用户来说是同一件事、同一句提示。
#[must_use]
pub fn unattached_outcome(first_pid: u32, probes: &[(u32, CandidateProbe)]) -> FindOutcome {
    let opened_any = probes.iter().any(|(_, p)| *p == CandidateProbe::NotReady);
    let denied_pid = probes
        .iter()
        .find(|(_, p)| {
            matches!(
                p,
                CandidateProbe::OpenDenied | CandidateProbe::RightsStripped
            )
        })
        .map(|(pid, _)| *pid);
    match denied_pid {
        Some(pid) if !opened_any => FindOutcome::Denied(pid),
        _ => FindOutcome::ProcessOnly(first_pid),
    }
}

/// 模块枚举（`EnumProcessModulesEx`）失败的分类（IR-D-27）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleEnumError {
    /// ERROR_ACCESS_DENIED：句柄没有 `VM_READ`（安全软件剥权）
    AccessDenied,
    /// 其它失败（进程刚起、模块表还没建好时的 ERROR_PARTIAL_COPY 等）：按「还没就绪」处理
    Failed,
}

/// Win32 `ERROR_ACCESS_DENIED`（winerror.h）；放在平台无关层，分类函数在 host 上也能测。
const WIN32_ERROR_ACCESS_DENIED: u32 = 5;

/// `EnumProcessModulesEx` 失败后 `GetLastError()` → 分类。
#[must_use]
pub fn classify_module_enum_error(last_error: u32) -> ModuleEnumError {
    if last_error == WIN32_ERROR_ACCESS_DENIED {
        ModuleEnumError::AccessDenied
    } else {
        ModuleEnumError::Failed
    }
}

/// 进程已经活了多少秒：`created_ms` / `now_ms` 都是 epoch 毫秒；时钟倒拨时按 0。
///
/// 附着前的「活满 8 s」判定在带 `QUERY_INFORMATION` 的句柄上读不到进程时间时（剥权），
/// 退回用只要 `QUERY_LIMITED_INFORMATION` 的 [`process_created_ms`] 算（IR-D-27）。
#[must_use]
pub fn age_sec_since(created_ms: i64, now_ms: i64) -> u64 {
    u64::try_from(now_ms.saturating_sub(created_ms)).unwrap_or(0) / 1000
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ACCESS_DENIED, FILETIME, HANDLE, INVALID_HANDLE_VALUE,
        MAX_PATH,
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
            // SAFETY: OpenProcess 只读三个按值传入的参数，不涉及调用方内存；
            // 失败返回空句柄，下面据此返回 None，不会把无效句柄存进 ProcMem。
            let handle =
                unsafe { OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_INFORMATION, 0, pid) };
            if handle.is_null() {
                return None;
            }
            Some(ProcMem { handle })
        }

        pub fn alive(&self) -> bool {
            let mut code: u32 = 0;
            // SAFETY: self.handle 是 open() 拿到的有效进程句柄（Drop 之前不会关闭），带
            // QUERY_INFORMATION 权限；`code` 是栈上的 u32，调用期间有效，函数只写这 4 字节。
            unsafe { GetExitCodeProcess(self.handle, &mut code) != 0 && code == STILL_ACTIVE }
        }

        /// 枚举模块，找指定名字的那个（枚举失败与没找到都是 `None`）。
        pub fn find_module(&self, want: &str) -> Option<ModuleInfo> {
            self.find_module_checked(want).ok().flatten()
        }

        /// 同 [`ProcMem::find_module`]，但把枚举失败按原因分开（IR-D-27）：剥权类安全软件让
        /// `OpenProcess` 成功、句柄却没有 `VM_READ`，`EnumProcessModulesEx` 以 ERROR_ACCESS_DENIED 失败。
        pub fn find_module_checked(
            &self,
            want: &str,
        ) -> Result<Option<ModuleInfo>, ModuleEnumError> {
            let mut mods: Vec<HANDLE> = vec![std::ptr::null_mut(); 1024];
            let mut needed: u32 = 0;
            let cb = (mods.len() * std::mem::size_of::<HANDLE>()) as u32;
            // SAFETY: 句柄有效且带 QUERY_INFORMATION | VM_READ；`mods` 的缓冲长度正是 `cb` 字节，
            // 函数最多写 cb 字节；`needed` 是栈上 u32。模块数超出缓冲时 needed 更大，下面按
            // min(mods.len()) 截断，不越界读。
            let listed = unsafe {
                EnumProcessModulesEx(
                    self.handle,
                    mods.as_mut_ptr() as *mut _,
                    cb,
                    &mut needed,
                    LIST_MODULES_ALL,
                )
            };
            if listed == 0 {
                // SAFETY: GetLastError 无参数、只读本线程的错误码；紧跟在失败的 EnumProcessModulesEx 之后调用。
                let code = unsafe { GetLastError() };
                return Err(classify_module_enum_error(code));
            }
            let count = (needed as usize / std::mem::size_of::<HANDLE>()).min(mods.len());
            for &m in mods.iter().take(count) {
                let mut buf = [0u16; MAX_PATH as usize * 2];
                // SAFETY: `buf` 是栈上数组，按 u16 个数传入长度，函数最多写这么多（含 NUL）；
                // `m` 来自上面的模块枚举，只作为不透明句柄传回同一进程的查询。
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
                let path = std::ffi::OsString::from_wide(&buf[..(n as usize).min(buf.len())])
                    .to_string_lossy()
                    .to_string();
                let name = path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string();
                if !name.eq_ignore_ascii_case(want) {
                    continue;
                }
                // SAFETY: MODULEINFO 是纯 POD（两个指针值 + 一个 u32），全零是合法值。
                let mut mi: MODULEINFO = unsafe { std::mem::zeroed() };
                // SAFETY: `mi` 是栈上结构体，传入的大小正是 size_of::<MODULEINFO>()，
                // 函数只写这块内存；lpBaseOfDll 只当整数地址用，不在本进程解引用。
                let got = unsafe {
                    GetModuleInformation(
                        self.handle,
                        m as *mut _,
                        &mut mi,
                        std::mem::size_of::<MODULEINFO>() as u32,
                    )
                };
                if got == 0 {
                    continue;
                }
                return Ok(Some(ModuleInfo {
                    base: mi.lpBaseOfDll as u64,
                    size: mi.SizeOfImage as i64,
                    path,
                }));
            }
            Ok(None)
        }
    }

    impl Drop for ProcMem {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                // SAFETY: 句柄由 open() 获得、只在这里关闭一次（随即置空），之后不再使用。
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
            // SAFETY: 句柄有效且带 VM_READ；`addr` 是**目标进程**里的地址，只由内核解释，
            // 本进程不解引用；目的缓冲是 `buf` 的整段（长度 buf.len()），函数最多写这么多，
            // 实际字节数经 `read` 返回，短读按失败处理。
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
        // SAFETY: 句柄有效且带 QUERY_INFORMATION；四个 FILETIME 都是栈上已初始化的结构体，
        // 调用期间有效，函数只写它们。
        let ok = unsafe {
            GetProcessTimes(mem.handle, &mut creation, &mut exit, &mut kernel, &mut user)
        };
        if ok == 0 {
            return None;
        }
        let created = filetime_to_u64(creation);
        let now = now_filetime();
        Some(now.saturating_sub(created) / 10_000_000)
    }

    /// 快照句柄的失败判定（C3-11）：`CreateToolhelp32Snapshot` 失败返回
    /// `INVALID_HANDLE_VALUE`（-1），不是空指针；旧实现用 `is_null()` 判，失败时会对伪句柄 -1
    /// 调 `CloseHandle` 并继续枚举。空句柄也一并当失败。
    pub(super) fn snapshot_failed(snap: HANDLE) -> bool {
        snap == INVALID_HANDLE_VALUE || snap.is_null()
    }

    /// 枚举同名进程 pid（快照式，避免 .NET Process 类的开销）。**不打开进程。**
    fn hearthstone_pids() -> Vec<u32> {
        let mut out = Vec::new();
        // SAFETY: 参数按值传入；返回值在下一行按 INVALID_HANDLE_VALUE 判失败。
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot_failed(snap) {
            return out;
        }
        // SAFETY: PROCESSENTRY32W 是纯 POD（整数与 u16 数组），全零合法；dwSize 随即按文档填好。
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        // SAFETY: `snap` 是有效快照句柄；`entry` 是栈上结构体且 dwSize 已正确设置，函数只写它。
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
            // SAFETY: 同 Process32FirstW。
            ok = unsafe { Process32NextW(snap, &mut entry) };
        }
        // SAFETY: `snap` 是上面拿到的有效快照句柄，只关闭这一次。
        unsafe { CloseHandle(snap) };
        out
    }

    /// `UnityPlayer.dll` 的文件版本 → "2022.3.20"，供偏移表选表（D8）。
    fn unity_version(path: &str) -> Option<String> {
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut handle: u32 = 0;
        // SAFETY: `wide` 以 NUL 结尾、调用期间存活；`handle` 是栈上 u32（函数只把它置 0）。
        let size = unsafe { GetFileVersionInfoSizeW(wide.as_ptr(), &mut handle) };
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        // SAFETY: `buf` 长度正是上一步返回的 size 字节，函数最多写这么多；路径同上。
        if unsafe { GetFileVersionInfoW(wide.as_ptr(), 0, size, buf.as_mut_ptr() as *mut _) } == 0 {
            return None;
        }
        let root: Vec<u16> = "\\".encode_utf16().chain(std::iter::once(0)).collect();
        let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let mut len: u32 = 0;
        // SAFETY: `buf` 是 GetFileVersionInfoW 填好的版本资源块、在读取结束前一直存活；
        // `root` 以 NUL 结尾；`ptr` / `len` 是栈上变量。返回的 ptr 指向 `buf` 内部。
        let found =
            unsafe { VerQueryValueW(buf.as_ptr() as *const _, root.as_ptr(), &mut ptr, &mut len) };
        if found == 0 || ptr.is_null() || (len as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>() {
            return None;
        }
        // SAFETY: ptr 非空、指向 `buf` 内部至少 size_of::<VS_FIXEDFILEINFO>() 字节（上面已核）；
        // `buf` 仍存活。`Vec<u8>` 不保证 VS_FIXEDFILEINFO 的 4 字节对齐，所以按 read_unaligned
        // 整体拷出，而不是对它取引用（C3-11）。VS_FIXEDFILEINFO 全是 u32，任意位型都合法。
        let info = unsafe { std::ptr::read_unaligned(ptr as *const VS_FIXEDFILEINFO) };
        let major = info.dwFileVersionMS >> 16;
        let minor = info.dwFileVersionMS & 0xffff;
        let build = info.dwFileVersionLS >> 16;
        Some(format!("{major}.{minor}.{build}"))
    }

    /// 炉石 pid（D-19：跟窗 / 进程探测用）：只走进程快照（进程名）与顶层窗口枚举
    /// （`EnumWindows` + `GetWindowThreadProcessId`），**不打开进程、不读内存**。
    ///
    /// 多个同名进程时优先有主窗口的那个（与 [`find_hearthstone`] 的附着条件同向），否则取第一个。
    pub fn find_hearthstone_pid() -> Option<u32> {
        let pids = hearthstone_pids();
        pids.iter()
            .copied()
            .find(|&pid| crate::window::find_main_window(pid).is_some())
            .or_else(|| pids.first().copied())
    }

    pub fn find_hearthstone() -> FindOutcome {
        let pids = hearthstone_pids();
        let Some(&first) = pids.first() else {
            return FindOutcome::NotRunning;
        };
        let mut probes: Vec<(u32, CandidateProbe)> = Vec::with_capacity(pids.len());
        for pid in pids {
            let Some(mem) = ProcMem::open(pid) else {
                // 区分「权限被拒」与别的失败（进程刚退出等）：前者要给用户一句能照做的话（F2-10）
                // SAFETY: GetLastError 无参数、只读本线程的错误码；紧跟在失败的 OpenProcess 之后调用。
                let denied = unsafe { GetLastError() } == ERROR_ACCESS_DENIED;
                probes.push((
                    pid,
                    if denied {
                        CandidateProbe::OpenDenied
                    } else {
                        CandidateProbe::Gone
                    },
                ));
                continue;
            };
            // 进程活满 8s 且有顶层窗口再附着（闪屏期 Unity 还没加载 mono）。
            // 剥权句柄读不到进程时间时退回只要 QUERY_LIMITED 的创建时间（IR-D-27），
            // 否则永远卡在「还年轻」、走不到下面的模块枚举，也就判不出被剥权
            let age = process_age_sec(&mem).or_else(|| {
                let created = process_created_ms(pid)?;
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()?;
                Some(super::age_sec_since(
                    created,
                    i64::try_from(now.as_millis()).unwrap_or(i64::MAX),
                ))
            });
            if age.unwrap_or(0) < MIN_PROCESS_AGE_SEC {
                probes.push((pid, CandidateProbe::NotReady));
                continue;
            }
            if crate::window::find_main_window(pid).is_none() {
                probes.push((pid, CandidateProbe::NotReady));
                continue;
            }
            let mono = match mem.find_module_checked(MONO_DLL) {
                Ok(Some(m)) => m,
                // 句柄被剥掉 VM_READ：与 OpenProcess 被拒同一句提示（IR-D-27）
                Err(ModuleEnumError::AccessDenied) => {
                    probes.push((pid, CandidateProbe::RightsStripped));
                    continue;
                }
                Ok(None) | Err(ModuleEnumError::Failed) => {
                    probes.push((pid, CandidateProbe::NotReady));
                    continue;
                }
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
        super::unattached_outcome(first, &probes)
    }

    pub fn process_alive(mem: &ProcMem) -> bool {
        mem.alive()
    }

    /// 进程创建时刻（epoch ms）。只要 `PROCESS_QUERY_LIMITED_INFORMATION`：炉石 / 战网以管理员
    /// 运行时 VM_READ 会被拒，这一档普通权限仍打得开（F2-01 判「需要重启炉石」用）。
    pub fn process_created_ms(pid: u32) -> Option<i64> {
        // SAFETY: OpenProcess 只接收按值传入的访问掩码 / 继承标志 / pid，不涉及调用方内存；失败返回空句柄，下面判空。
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
        // SAFETY: handle 是上面判过非空的有效进程句柄；四个出参都是本栈帧上已初始化的 FILETIME，
        // 在调用期间独占可写。
        let ok =
            unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) };
        // SAFETY: handle 由本函数的 OpenProcess 取得、只关闭这一次，关闭后不再使用。
        unsafe { CloseHandle(handle) };
        if ok == 0 {
            return None;
        }
        super::filetime_to_epoch_ms(filetime_to_u64(creation))
    }

    #[cfg(test)]
    mod tests {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;

        /// C3-11：快照失败返回的是 INVALID_HANDLE_VALUE（-1），不是空指针。
        #[test]
        fn snapshot_failure_is_invalid_handle_value() {
            assert!(super::snapshot_failed(INVALID_HANDLE_VALUE));
            assert!(super::snapshot_failed(std::ptr::null_mut()));
            assert!(!super::snapshot_failed(0x1234 as _));
        }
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
    pub struct ProcMem;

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

    pub fn find_hearthstone_pid() -> Option<u32> {
        None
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

pub use imp::{find_hearthstone, find_hearthstone_pid, process_alive, process_created_ms, ProcMem};

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn non_windows_host_reports_not_running() {
        // host 上的占位实现：既不会误报附着，也不会 panic
        assert!(matches!(find_hearthstone(), FindOutcome::NotRunning));
        assert!(find_hearthstone_pid().is_none());
        assert!(ProcMem::open(1).is_none());
    }

    /// D-19 源码守卫：跟窗 / 进程探测用的 pid 查找只走进程快照与窗口枚举，
    /// **不打开进程、不枚举模块、不读内存**（关掉内存读取时跟窗仍在，且不触碰游戏进程）。
    #[test]
    fn pid_lookup_never_opens_the_process() {
        let src = include_str!("proc.rs");
        let body = src
            .split("pub fn find_hearthstone_pid() -> Option<u32> {")
            .nth(1)
            .and_then(|s| s.split("\n    }\n").next())
            .expect("Windows 版 find_hearthstone_pid 的函数体");
        for banned in ["ProcMem::open", "OpenProcess", "find_module", "read_into"] {
            assert!(!body.contains(banned), "pid 查找不得调用 {banned}");
        }
        assert!(body.contains("hearthstone_pids()"));
        assert!(body.contains("find_main_window("));
    }

    /// F2-10：全部被拒才报 Denied；打开过任何一个（只是还没加载 mono）仍是 ProcessOnly。
    #[test]
    fn unattached_outcome_separates_access_denied() {
        use super::CandidateProbe::{Gone, NotReady, OpenDenied};
        assert!(matches!(
            unattached_outcome(7, &[(7, OpenDenied)]),
            FindOutcome::Denied(7)
        ));
        assert!(matches!(
            unattached_outcome(7, &[(7, NotReady), (9, OpenDenied)]),
            FindOutcome::ProcessOnly(7)
        ));
        assert!(matches!(
            unattached_outcome(7, &[(7, Gone)]),
            FindOutcome::ProcessOnly(7)
        ));
        assert!(matches!(
            unattached_outcome(7, &[(7, Gone), (9, OpenDenied)]),
            FindOutcome::Denied(9)
        ));
    }

    /// IR-D-27：剥权类安全软件让 `OpenProcess` 成功、句柄却没有 `VM_READ`，模块枚举因
    /// ERROR_ACCESS_DENIED 失败。旧实现把它算作「打开过」，落到 ProcessOnly：状态页永久「未附着」，
    /// 不给「权限被拒」的可操作提示。修后与 `OpenProcess` 被拒同样报 Denied。
    #[test]
    fn stripped_handle_rights_count_as_access_denied() {
        use super::CandidateProbe::{NotReady, OpenDenied, RightsStripped};
        assert!(matches!(
            unattached_outcome(7, &[(7, RightsStripped)]),
            FindOutcome::Denied(7)
        ));
        assert!(matches!(
            unattached_outcome(7, &[(7, OpenDenied), (9, RightsStripped)]),
            FindOutcome::Denied(7)
        ));
        // 另有一个打开了、只是还没加载 mono 的候选：仍按「进程在、未就绪」
        assert!(matches!(
            unattached_outcome(7, &[(7, NotReady), (9, RightsStripped)]),
            FindOutcome::ProcessOnly(7)
        ));
    }

    /// IR-D-27：模块枚举失败按 `GetLastError()` 分类——只有 ERROR_ACCESS_DENIED 算剥权；
    /// 进程刚起时的 ERROR_PARTIAL_COPY（299）等仍按「还没就绪」。
    #[test]
    fn module_enum_errors_are_classified_by_last_error() {
        assert_eq!(classify_module_enum_error(5), ModuleEnumError::AccessDenied);
        assert_eq!(classify_module_enum_error(299), ModuleEnumError::Failed);
        assert_eq!(classify_module_enum_error(0), ModuleEnumError::Failed);
        // 进程时间读不到时退回创建时间算年龄；时钟倒拨按 0
        assert_eq!(age_sec_since(1_000, 10_999), 9);
        assert_eq!(age_sec_since(10_000, 1_000), 0);
        assert!(age_sec_since(0, 8_000) >= MIN_PROCESS_AGE_SEC);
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
