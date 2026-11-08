//! 炉石安装目录探测与进程存活判定（`archive/electron-ts:src/main/hsPath.ts` 的 Rust 对位）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `HS_INSTALL_CANDIDATES` | [`hs_install_candidates_static`] |
//! | `hsInstallDirsFromProductDb` | [`hs_install_dirs_from_product_db`] |
//! | `productDbPath` | [`product_db_path`] |
//! | `isHsInstallDir` | [`is_hs_install_dir`] |
//! | `hsInstallCandidates` | [`hs_install_candidates`] |
//! | `detectHsInstallDirs(Async)` | [`detect_hs_install_dirs`] |
//! | `hsDirCacheTtlMs` / `hsDirCacheFresh` / `HsDirCacheEntry` | [`hs_dir_cache_ttl_ms`] / [`HsDirCache`] |
//! | `pickHsInstallDir` | [`pick_hs_install_dir`] |
//! | `resolveHsLogsDir` | [`resolve_hs_logs_dir`] |
//! | `hsProcessListedInTasklist` / `tasklistExePath` | 不移植：进程探测走 `memory::hearthstone_pid`（Toolhelp 快照），不再 fork `tasklist` |
//!
//! 本模块拼的全是 Windows 盘符 / System32 路径，固定用 `\` 语义，
//! 避免在非 Windows 机器上（离线回放、跑测试）产出混合分隔符。

/// 默认安装目录候选：先是最常见的 5 个，再按盘符 C–Z 枚举常见布局。
///
/// 自定义路径与 `product.db` 探测结果都排在前面（见 [`pick_hs_install_dir`]）。
#[must_use]
pub fn hs_install_candidates_static() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let push =
        |dir: String, out: &mut Vec<String>, seen: &mut std::collections::HashSet<String>| {
            if seen.insert(dir.to_ascii_lowercase()) {
                out.push(dir);
            }
        };
    for primary in [
        r"C:\Program Files (x86)\Hearthstone",
        r"C:\Program Files\Hearthstone",
        r"D:\Program Files (x86)\Hearthstone",
        r"D:\Hearthstone",
        r"E:\Hearthstone",
    ] {
        push(primary.to_string(), &mut out, &mut seen);
    }
    for drive in b'C'..=b'Z' {
        for sub in [
            r"Program Files (x86)\Hearthstone",
            r"Program Files\Hearthstone",
            "Hearthstone",
            r"Games\Hearthstone",
            r"Battle.net\Hearthstone",
        ] {
            push(format!("{}:\\{sub}", drive as char), &mut out, &mut seen);
        }
    }
    out
}

/// `product.db` 的默认位置（`%ProgramData%\Battle.net\Agent\product.db`）。
#[must_use]
pub fn product_db_path(program_data: Option<&str>) -> String {
    let base = program_data
        .filter(|s| !s.is_empty())
        .unwrap_or(r"C:\ProgramData");
    format!(
        "{}\\Battle.net\\Agent\\product.db",
        base.trim_end_matches('\\')
    )
}

/// 从 Battle.net Agent 的 `product.db`（protobuf 二进制）里扫出炉石安装路径。
///
/// 不解 protobuf，只匹配形如 `X:\...\Hearthstone` / `X:/.../Hearthstone` 的路径字符串
/// （Agent 写入时用正斜杠）。结尾不能再接字母 / 下划线 / 点：排除 `Hearthstone.exe`、
/// `Hearthstone_Data`、`HearthstoneXxx`。返回去重后的 Windows 路径。
///
/// 扫描按**字节**进行（任意二进制字节都不会让整段读不出来），切出的路径段再按 UTF-8 解码
/// （B1-04：protobuf 字符串是 UTF-8；TS 的 `db.toString('latin1')` 把 `D:\游戏\Hearthstone`
/// 还原成 `D:\æ¸¸æ…`，`exists` 必然失败）。不是合法 UTF-8 时才回落 latin1（旧口径）。
#[must_use]
pub fn hs_install_dirs_from_product_db(db: &[u8]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let n = db.len();
    let mut i = 0usize;
    while i + 2 < n {
        // 盘符起点：`X:` 后面跟 `\` 或 `/`
        if !(db[i].is_ascii_alphabetic() && db[i + 1] == b':' && matches!(db[i + 2], b'\\' | b'/'))
        {
            i += 1;
            continue;
        }
        let start = i;
        let mut j = i + 2;
        // 逐段扫到不能再扫为止，记下最后一次以 Hearthstone 结尾的位置
        let mut best: Option<usize> = None;
        while j < n {
            let c = db[j];
            if matches!(c, b'\\' | b'/') {
                // 段分隔符：看看刚结束的这一段是不是 Hearthstone
                if ends_with_hearthstone(db, start, j) {
                    best = Some(j);
                }
                j += 1;
                continue;
            }
            if c < 0x20 || matches!(c, b'"' | b'<' | b'>' | b'|' | b'*' | b'?') {
                break;
            }
            j += 1;
        }
        if ends_with_hearthstone(db, start, j) {
            best = Some(j);
        }
        if let Some(end) = best {
            let path = decode_db_path(&db[start..end]);
            if seen.insert(path.clone()) {
                out.push(path);
            }
        }
        i = j.max(start + 1);
    }
    out
}

/// product.db 里切出的路径段 → Windows 路径：UTF-8 优先，失败回落 latin1；`/` 换成 `\`。
fn decode_db_path(bytes: &[u8]) -> String {
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
    };
    text.replace('/', "\\")
}

/// 运行中的炉石进程映像路径 → 安装目录（B1-04 / F2-04 的第三来源）。
///
/// 静态候选与 product.db 都落空、而进程探测已拿到 pid 时，`Hearthstone.exe` 的父目录就是
/// 安装目录（中文路径、非常规盘符都能覆盖）。映像名不是 `Hearthstone.exe` 时不认。
#[must_use]
pub fn hs_install_dir_from_exe_path(exe: &str) -> Option<String> {
    let trimmed = exe.trim();
    let (dir, file) = trimmed.rsplit_once(['\\', '/'])?;
    if !file.eq_ignore_ascii_case("Hearthstone.exe") || dir.is_empty() {
        return None;
    }
    Some(dir.replace('/', "\\"))
}

/// `pid` 的映像完整路径（`QueryFullProcessImageNameW`）。非 Windows 恒 `None`。
#[cfg(windows)]
#[must_use]
pub fn process_image_path(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: OpenProcess 只接收按值传入的访问掩码 / 继承标志 / pid，不涉及调用方内存；
    // `PROCESS_QUERY_LIMITED_INFORMATION` 只读查询。失败返回空句柄，下面判空。
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 1024];
    let mut len = u32::try_from(buf.len()).unwrap_or(0);
    // SAFETY: `handle` 是上面判过非空的进程句柄（带 QUERY_LIMITED 权限，关闭前一直有效）；
    // `buf` 可写、长度（码元数）经 `len` 如实传入，API 最多写这么多并按码元数回写实际长度
    // （不含结尾 NUL）；`len` 是本栈帧上的 u32。
    let ok = unsafe {
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len)
    };
    // SAFETY: `handle` 由本函数的 OpenProcess 取得、只关闭这一次，关闭后不再使用。
    unsafe { CloseHandle(handle) };
    if ok == 0 {
        return None;
    }
    buf.truncate(usize::try_from(len).unwrap_or(0));
    Some(String::from_utf16_lossy(&buf))
}

/// `pid` 的映像完整路径。非 Windows 占位：没有炉石进程可查。
#[cfg(not(windows))]
#[must_use]
pub fn process_image_path(_pid: u32) -> Option<String> {
    None
}

/// `db[start..end]` 是否以 `Hearthstone` 结尾且后面不再跟字母 / `_` / `.`。
fn ends_with_hearthstone(db: &[u8], start: usize, end: usize) -> bool {
    const NEEDLE: &[u8] = b"Hearthstone";
    if end < start + NEEDLE.len() + 3 {
        // 至少要有 `X:\` + Hearthstone
        return false;
    }
    if &db[end - NEEDLE.len()..end] != NEEDLE {
        return false;
    }
    // 前一个字符必须是分隔符（否则是 XxxHearthstone）
    if !matches!(db[end - NEEDLE.len() - 1], b'\\' | b'/') {
        return false;
    }
    !db.get(end)
        .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_' || *c == b'.')
}

/// 安装目录判定（TS `isHsInstallDir`）。
///
/// `Hearthstone.exe` 或 Unity 数据目录 `Hearthstone_Data` 任一存在即可；
/// 只有 `Logs` 时还要伴随 `Data` 目录——孤立的 `Logs` 子目录不足以证明是炉石（L-15）。
pub fn is_hs_install_dir(dir: &str, exists: &impl Fn(&str) -> bool) -> bool {
    let join = |name: &str| format!("{}\\{name}", dir.trim_end_matches('\\'));
    if exists(&join("Hearthstone.exe")) || exists(&join("Hearthstone_Data")) {
        return true;
    }
    exists(&join("Logs")) && exists(&join("Data"))
}

/// 用户指定的安装目录为什么不被接受（F2-05：此前自定义路径不合格时静默跳过，状态只说「未找到」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HsPathReject {
    /// 不是本地盘符绝对路径（UNC、相对路径、含 NUL…）
    Shape,
    /// 目录不存在
    Missing,
    /// 目录在，但既不是炉石安装目录、下面也没有 `Hearthstone` 子目录
    NotHearthstone,
}

impl HsPathReject {
    /// 下发给渲染层的原因码（i18n: `settings.hsPath.reject.<code>`）。
    #[must_use]
    pub fn code(self) -> hm_contract::ipc::IpcErrorCode {
        use hm_contract::ipc::IpcErrorCode;
        match self {
            HsPathReject::Shape => IpcErrorCode::Shape,
            HsPathReject::Missing => IpcErrorCode::Missing,
            HsPathReject::NotHearthstone => IpcErrorCode::NotHs,
        }
    }
}

/// 解析用户指定的安装目录（F2-05）：设置页文本框与「浏览…」目录选择共用。
///
/// - 空串 → `Ok(None)`（自动探测）；
/// - 形状与设置页 `hsPathShapeValid` 同口径：只收本地盘符绝对路径；
/// - 选中了 `Hearthstone.exe` 本身 → 取父目录；
/// - 选成了上一级（下面有 `Hearthstone\Hearthstone.exe`）→ 自动落到那个子目录；
/// - 其余按 [`is_hs_install_dir`] 判定，不合格给出原因。
///
/// # Errors
///
/// 不合格时返回原因 [`HsPathReject`]。
pub fn resolve_custom_hs_path(
    raw: &str,
    exists: &impl Fn(&str) -> bool,
) -> Result<Option<String>, HsPathReject> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let bytes = trimmed.as_bytes();
    let drive_abs = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    if trimmed.contains('\0') || !drive_abs {
        return Err(HsPathReject::Shape);
    }
    let mut dir = trimmed.replace('/', "\\");
    while dir.len() > 3 && dir.ends_with('\\') {
        dir.pop();
    }
    if dir.to_ascii_lowercase().ends_with("\\hearthstone.exe") {
        dir.truncate(dir.len() - "\\hearthstone.exe".len());
        if dir.len() == 2 {
            dir.push('\\');
        }
    }
    if !exists(&dir) {
        return Err(HsPathReject::Missing);
    }
    if is_hs_install_dir(&dir, exists) {
        return Ok(Some(dir));
    }
    let child = format!("{}\\Hearthstone", dir.trim_end_matches('\\'));
    if is_hs_install_dir(&child, exists) {
        return Ok(Some(child));
    }
    Err(HsPathReject::NotHearthstone)
}

/// 自定义路径优先，再跟默认盘符候选（TS `hsInstallCandidates`）。
#[must_use]
pub fn hs_install_candidates(custom: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let custom = custom.map(str::trim).filter(|s| !s.is_empty());
    for dir in custom
        .into_iter()
        .map(str::to_string)
        .chain(hs_install_candidates_static())
    {
        if dir.is_empty() {
            continue;
        }
        if seen.insert(dir.to_ascii_lowercase()) {
            out.push(dir);
        }
    }
    out
}

/// 本机可以放心探测的盘符（位 `i` = 盘符 `'A' + i`，IR2-J-08）。
///
/// 安装目录候选要对 C–Z 每个盘各试 5 个布局：空读卡器 / 无盘光驱上 `exists` 可能弹系统模态框
/// 「驱动器中没有磁盘」（进程另设了 `SEM_FAILCRITICALERRORS`，见 `lib.rs`），断开的映射网络盘上
/// 可同步阻塞数十秒。所以静态候选只探本地固定盘（与 RAM 盘）；装在可移动盘 / 网络盘上的炉石仍由
/// 自定义路径、`product.db` 与运行中进程的映像路径三条来源找到。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DriveMask(u32);

impl DriveMask {
    /// 全部盘符都可探测（非 Windows 宿主：候选本来就不存在，探了也无害）。
    #[must_use]
    pub const fn all() -> Self {
        DriveMask((1 << 26) - 1)
    }

    /// 只放行给定盘符（单测用；大小写不敏感，非字母忽略）。
    #[cfg(test)]
    #[must_use]
    pub fn from_letters(letters: &[char]) -> Self {
        DriveMask(
            letters
                .iter()
                .filter_map(|c| drive_bit(*c))
                .fold(0, |m, bit| m | bit),
        )
    }

    /// 这个盘符能不能探。
    #[must_use]
    pub fn allows(self, letter: char) -> bool {
        drive_bit(letter).is_some_and(|bit| self.0 & bit != 0)
    }
}

/// 盘符对应的位；不是 ASCII 字母返回 `None`。
fn drive_bit(letter: char) -> Option<u32> {
    let up = letter.to_ascii_uppercase();
    if up.is_ascii_uppercase() {
        Some(1u32 << (u32::from(up) - u32::from('A')))
    } else {
        None
    }
}

/// 候选目录的盘符（`X:\…` / `X:/…` 形态），不是这种形态返回 `None`。
fn candidate_drive(dir: &str) -> Option<char> {
    match dir.as_bytes() {
        [d, b':', b'\\' | b'/', ..] if d.is_ascii_alphabetic() => {
            Some(char::from(*d).to_ascii_uppercase())
        }
        _ => None,
    }
}

/// 可以放心探测的盘符（IR2-J-08）：`GetLogicalDrives` 里存在、且 `GetDriveTypeW` 为本地固定盘
/// 或 RAM 盘的；可移动（读卡器 / U 盘）、光驱、网络盘、未知类型一律不探。
#[cfg(windows)]
#[must_use]
pub fn probe_safe_drives() -> DriveMask {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_RAMDISK};
    // SAFETY: GetLogicalDrives 无参数、无前置条件，只返回一个位掩码（0 = 失败，此时一个盘都不探）。
    let present = unsafe { GetLogicalDrives() };
    let mut mask = 0u32;
    for letter in b'C'..=b'Z' {
        let bit = 1u32 << (letter - b'A');
        if present & bit == 0 {
            continue;
        }
        let root: Vec<u16> = format!("{}:\\", char::from(letter))
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: root 是以 NUL 结尾的 UTF-16 串，调用期间存活；GetDriveTypeW 只读它、不持有指针。
        // 它只查卷的类型，不访问介质（不会因空读卡器阻塞或弹框）。
        let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
        if kind == DRIVE_FIXED || kind == DRIVE_RAMDISK {
            mask |= bit;
        }
    }
    DriveMask(mask)
}

/// 非 Windows：全部放行（候选都是 Windows 盘符路径，本来就不存在）。
#[cfg(not(windows))]
#[must_use]
pub fn probe_safe_drives() -> DriveMask {
    DriveMask::all()
}

/// [`hs_install_candidates`] 按盘符过滤（IR2-J-08）：静态候选只留 `drives` 放行的盘；用户手填的
/// 自定义路径（排第一）原样保留——那是用户明确指定的位置，哪怕在可移动盘上。
#[must_use]
pub fn hs_install_candidates_on_drives(custom: Option<&str>, drives: DriveMask) -> Vec<String> {
    let has_custom = custom.map(str::trim).is_some_and(|s| !s.is_empty());
    hs_install_candidates(custom)
        .into_iter()
        .enumerate()
        .filter(|(i, dir)| {
            (*i == 0 && has_custom) || candidate_drive(dir).is_none_or(|d| drives.allows(d))
        })
        .map(|(_, dir)| dir)
        .collect()
}

/// 读 `product.db` 兜底探测（L-15）。
///
/// 只在静态候选全落空时调用：Agent 数据库可达数 MB，不能每次解析安装目录都整读。
/// 任何 I/O / 解析失败都退化成「探测不到」，不得抛到调用方。
#[must_use]
pub fn detect_hs_install_dirs(program_data: Option<&str>) -> Vec<String> {
    let path = product_db_path(program_data);
    match std::fs::read(&path) {
        Ok(bytes) => hs_install_dirs_from_product_db(&bytes),
        Err(_) => Vec::new(),
    }
}

/* ---- 安装目录解析的缓存节奏（M5） ---- */

/// 命中后的缓存时长：安装目录一旦找到就几乎不会变。
pub const HS_DIR_HIT_TTL_MS: i64 = 10 * 60_000;
/// 未命中的首次重试间隔。
pub const HS_DIR_MISS_BASE_TTL_MS: i64 = 5_000;
/// 未命中的退避上限：没装炉石的机器不该被每 5 s 扫一次盘。
pub const HS_DIR_MISS_MAX_TTL_MS: i64 = 300_000;

/// 下次允许重新解析安装目录的间隔（TS `hsDirCacheTtlMs`）：
/// 命中给长缓存，未命中按 2 的幂退避并封顶。
#[must_use]
pub fn hs_dir_cache_ttl_ms(hit: bool, miss_streak: u32) -> i64 {
    if hit {
        return HS_DIR_HIT_TTL_MS;
    }
    let ttl = hm_data::backoff::doubling_ms(
        HS_DIR_MISS_BASE_TTL_MS.unsigned_abs(),
        miss_streak,
        HS_DIR_MISS_MAX_TTL_MS.unsigned_abs(),
    );
    i64::try_from(ttl).unwrap_or(HS_DIR_MISS_MAX_TTL_MS)
}

/// 安装目录解析缓存（TS `HsDirCacheEntry` + `hsDirCacheFresh`）。
#[derive(Debug, Clone, Default)]
pub struct HsDirCache {
    /// 解析时所用的设置值（`settings.hsPath`）；它一变缓存立即作废
    pub settings_path: String,
    pub dir: String,
    pub at: i64,
    pub miss_streak: u32,
    /// 上次解析时的炉石 pid（B1-04）：未命中缓存期间炉石启动了，就不必等退避到期。
    pub probed_pid: Option<u32>,
}

impl HsDirCache {
    /// 缓存还新鲜吗。
    #[must_use]
    pub fn fresh(&self, settings_path: &str, now: i64) -> bool {
        if self.at == 0 || self.settings_path != settings_path {
            return false;
        }
        now - self.at < hs_dir_cache_ttl_ms(!self.dir.is_empty(), self.miss_streak)
    }

    /// 同 [`HsDirCache::fresh`]，另外：未命中期间出现了新的炉石进程（`pid` 与上次解析时不同）
    /// 视为过期——进程映像路径是新的一条来源（B1-04），不必等最长 5 分钟的退避。
    #[must_use]
    pub fn fresh_for_pid(&self, settings_path: &str, now: i64, pid: Option<u32>) -> bool {
        if self.dir.is_empty() && pid.is_some() && pid != self.probed_pid {
            return false;
        }
        self.fresh(settings_path, now)
    }

    /// 记一次解析结果。
    pub fn record(&mut self, settings_path: &str, dir: String, now: i64) {
        self.miss_streak = if dir.is_empty() {
            self.miss_streak.saturating_add(1)
        } else {
            0
        };
        self.settings_path = settings_path.to_string();
        self.dir = dir;
        self.at = now;
    }
}

/// 自定义路径优先；都不中则读 `product.db` 兜底（TS `pickHsInstallDir`），再不中用运行中
/// 炉石进程的映像路径（B1-04；`running_exe` 只在前两者都落空时才调）。
pub fn pick_hs_install_dir(
    candidates: &[String],
    exists: &impl Fn(&str) -> bool,
    detect: &impl Fn() -> Vec<String>,
    running_exe: &impl Fn() -> Option<String>,
) -> String {
    for dir in candidates {
        let trimmed = dir.trim();
        if !trimmed.is_empty() && is_hs_install_dir(trimmed, exists) {
            return trimmed.to_string();
        }
    }
    for dir in detect() {
        let trimmed = dir.trim();
        if !trimmed.is_empty() && is_hs_install_dir(trimmed, exists) {
            return trimmed.to_string();
        }
    }
    if let Some(dir) = running_exe()
        .as_deref()
        .and_then(hs_install_dir_from_exe_path)
    {
        if is_hs_install_dir(&dir, exists) {
            return dir;
        }
    }
    String::new()
}

/// watcher 已定位优先；否则安装目录下必须存在的 `Logs`（TS `resolveHsLogsDir`）。
pub fn resolve_hs_logs_dir(
    watcher_logs_dir: Option<&str>,
    hs_install_dir: &str,
    exists: impl Fn(&str) -> bool,
) -> String {
    if let Some(w) = watcher_logs_dir.map(str::trim).filter(|s| !s.is_empty()) {
        return w.to_string();
    }
    let hs = hs_install_dir.trim();
    if hs.is_empty() {
        return String::new();
    }
    // 日志线程要真的去列这个目录：按本机路径拼，不用本模块其余部分的 `\` 语义
    let candidate = std::path::Path::new(hs)
        .join("Logs")
        .to_string_lossy()
        .into_owned();
    if exists(&candidate) {
        candidate
    } else {
        String::new()
    }
}

/* ---- 进程探测 ---- */

/// 进程探测节拍（AR-07：独立循环，不受 `memoryReaderEnabled` 门控；旧值 8 s 且依赖跟窗）。
pub const HS_PROCESS_CHECK_MS: u64 = 2000;
/// Windows 上炉石必须在跑才跟进程走；其它平台不拦（日志 / OBS / overlay 共用）。
#[must_use]
pub fn hs_process_allows_action(
    platform: hm_domain::policy::Platform,
    hs_process_running: bool,
) -> bool {
    !platform.is_windows() || hs_process_running
}

/// 进程探测一拍的结论（AR-07）：Windows 上看 pid 找没找到；其它平台不跟进程走，恒「在跑」
/// （免得 Linux 开发宿主上悬浮层被 `hideWhenHsExited` 吞掉）。
///
/// 与跟窗 / `memoryReaderEnabled` 无关——旧实现取 `hs_window.present`，关掉内存读取后
/// 跟窗不再采样，`processRunning` 恒假：OBS 永不开录、状态页显示炉石未运行。
#[must_use]
pub fn hs_process_running_from_probe(
    platform: hm_domain::policy::Platform,
    pid: Option<u32>,
) -> bool {
    !platform.is_windows() || pid.is_some()
}

/// 进程状态变化或曾探测失败时才广播（TS `hsProcessStateShouldBroadcast`）。
#[must_use]
pub fn hs_process_state_should_broadcast(
    running: bool,
    last_running: bool,
    had_detection_error: bool,
) -> bool {
    running != last_running || had_detection_error
}

/* ─────────── 会话目录（从 watcher.rs 搬来，WP-2C B7：log_config 探测会话日志不再经 watcher） ─────────── */

/// 会话目录名的前缀（`Logs/Hearthstone_2026_09_19_10_11_12`）。
const SESSION_PREFIX: &str = "Hearthstone_";

/// `Logs` 下的一个候选目录：名字 + 目录创建时间（epoch ms；平台 / 文件系统给不出时 `None`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionDirEntry {
    pub name: String,
    pub created_ms: Option<i64>,
}

/// 是不是炉石的会话目录：完整时间戳 `Hearthstone_YYYY_MM_DD_HH_MM_SS`（B1-10）。
///
/// 只看前缀时，残留的 `Hearthstone_backup` 之类按字典序恒胜，实时追踪整场失效。
#[must_use]
pub fn is_session_dir_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(SESSION_PREFIX) else {
        return false;
    };
    let b = rest.as_bytes();
    // YYYY_MM_DD_HH_MM_SS = 4 + 5×3 = 19 字节
    b.len() == 19
        && b.iter().enumerate().all(|(i, c)| {
            if i >= 4 && (i - 4) % 3 == 0 {
                *c == b'_'
            } else {
                c.is_ascii_digit()
            }
        })
}

/// 从 `Logs` 目录里挑最新的会话目录（纯函数，便于单测）。
///
/// 只收完整时间戳命名的目录（B1-10）；候选都有创建时间时按**创建时间**取最新、名字只作平局
/// 裁决（HDT 用 CreationTime）：目录名是本地墙钟，秋季夏令时回拨 / 向西改时区后新会话的名字
/// 反而更小，按字典序会整场盯着旧目录。拿不到创建时间时退回字典序。不看 mtime：
/// 杀毒 / 备份软件会改它。
#[must_use]
pub fn newest_session_dir(entries: &[SessionDirEntry]) -> Option<String> {
    let sessions: Vec<&SessionDirEntry> = entries
        .iter()
        .filter(|e| is_session_dir_name(&e.name))
        .collect();
    let by_created = sessions.iter().all(|e| e.created_ms.is_some());
    sessions
        .into_iter()
        .max_by(|a, b| {
            let key = |e: &SessionDirEntry| {
                if by_created {
                    e.created_ms.unwrap_or(i64::MIN)
                } else {
                    0
                }
            };
            key(a).cmp(&key(b)).then_with(|| a.name.cmp(&b.name))
        })
        .map(|e| e.name.clone())
}

/// 读目录并挑最新会话目录。读不到返回 `None`（不 panic）。
#[must_use]
pub fn find_newest_session_dir(logs_dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let entries: Vec<SessionDirEntry> = std::fs::read_dir(logs_dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| SessionDirEntry {
            name: e.file_name().to_string_lossy().into_owned(),
            created_ms: e
                .metadata()
                .ok()
                .and_then(|m| m.created().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|d| i64::try_from(d.as_millis()).ok()),
        })
        .collect();
    newest_session_dir(&entries).map(|n| logs_dir.join(n))
}

/* ─────────── 会话锚（从 watcher.rs 搬来，WP-2C W4 / P4-3：store_tasks 回填竞技场不再经 watcher） ─────────── */

/// 文件 mtime（epoch 毫秒）；取不到按 0（= TS 里 stat 失败的分支）。
#[must_use]
pub fn mtime_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// 同目录的伴随日志：先按炉石的文件名找，找不到再按**金标夹具**的小写名找。
///
/// `fixtures/golden/power/<case>/` 里是 `input.log` / `decks.log` / `arena.log`
/// （dump 工具起的名），Linux 文件名区分大小写，不兜一下 `--replay <夹具>/input.log`
/// 就绑不上卡组。
pub(crate) fn sibling_log(
    dir: &std::path::Path,
    canonical: &str,
    fixture: &str,
) -> std::path::PathBuf {
    let p = dir.join(canonical);
    if p.is_file() {
        return p;
    }
    let alt = dir.join(fixture);
    if alt.is_file() {
        return alt;
    }
    p
}

/// `Arena.log` 的会话锚（TS `arenaParser.reset(sessionDir)` 里建立的那一束）。
///
/// 实时 catchup（`watcher`）与离线回填（`store_tasks`）共用这一份，两边锚点逐字相同。
#[must_use]
pub fn arena_session_anchor(session_dir: &std::path::Path) -> hm_core::log::arena::SessionAnchor {
    let name = session_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let session_start_ms = hm_core::log::arena::parse_hearthstone_session_dir_start_ms(&name);
    let arena = sibling_log(session_dir, "Arena.log", "arena.log");
    let session_anchor_ms = std::fs::metadata(&arena).map(|m| mtime_ms(&m)).unwrap_or(0);
    let scan = read_arena_catchup_window(&arena).and_then(|text| {
        let tod = session_start_ms.rem_euclid(24 * 60 * 60 * 1000);
        hm_core::log::arena::scan_catchup_day_rollbacks(&text, tod)
    });
    hm_core::log::arena::SessionAnchor {
        session_start_ms,
        session_anchor_ms,
        scan,
    }
}

/// 冷启动追赶会喂给 Arena 解析器的那段文本：限内整份；超过整读上限只取尾部窗口，
/// 从窗口起点所在行的行首读到打开时的文件末尾。读不到、不是合法 UTF-8 时为 `None`。
fn read_arena_catchup_window(path: &std::path::Path) -> Option<String> {
    use std::io::{Read as _, Seek as _};
    let mut file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let start = hm_core::log::tail::whole_catchup_line_start(&mut file, size).ok()?;
    file.seek(std::io::SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    file.take(size - start).read_to_end(&mut buf).ok()?;
    String::from_utf8(buf).ok()
}

#[cfg(test)]
mod tests {
    use super::{
        detect_hs_install_dirs, hs_dir_cache_ttl_ms, hs_install_candidates,
        hs_install_candidates_static, hs_install_dirs_from_product_db, hs_process_allows_action,
        hs_process_state_should_broadcast, is_hs_install_dir, pick_hs_install_dir, product_db_path,
        resolve_hs_logs_dir, HsDirCache, HS_DIR_HIT_TTL_MS, HS_DIR_MISS_BASE_TTL_MS,
        HS_DIR_MISS_MAX_TTL_MS,
    };

    #[test]
    fn static_candidates_are_deduped_and_windows_shaped() {
        let c = hs_install_candidates_static();
        assert_eq!(c[0], r"C:\Program Files (x86)\Hearthstone");
        assert!(c.iter().all(|d| d.contains(":\\")));
        let unique: std::collections::HashSet<_> =
            c.iter().map(|d| d.to_ascii_lowercase()).collect();
        assert_eq!(unique.len(), c.len(), "候选里有重复");
        // C–Z 各 5 条，减去与 primary 重复的部分
        assert!(c.len() > 100 && c.len() < 130, "实得 {}", c.len());
    }

    #[test]
    fn custom_path_comes_first_and_dedupes() {
        let c = hs_install_candidates(Some(r"  D:\HS  "));
        assert_eq!(c[0], r"D:\HS");
        let again = hs_install_candidates(Some(r"c:\program files\hearthstone"));
        assert_eq!(again[0], r"c:\program files\hearthstone");
        assert!(
            !again[1..]
                .iter()
                .any(|d| d.eq_ignore_ascii_case(r"C:\Program Files\Hearthstone")),
            "自定义路径与候选撞车时只留一条"
        );
        assert_eq!(
            hs_install_candidates(Some("   ")).len(),
            hs_install_candidates_static().len()
        );
    }

    /// IR2-J-08：静态候选只探放行的盘（本地固定盘），自定义路径哪怕在可移动盘上也保留在第一位。
    #[test]
    fn candidates_skip_unsafe_drives_but_keep_the_custom_path() {
        use super::{hs_install_candidates_on_drives, DriveMask};
        let only_c = DriveMask::from_letters(&['c']);
        assert!(only_c.allows('C') && only_c.allows('c'));
        assert!(!only_c.allows('D') && !only_c.allows('Z') && !only_c.allows('1'));
        let c = hs_install_candidates_on_drives(Some(r"F:\Games\Hearthstone"), only_c);
        assert_eq!(c[0], r"F:\Games\Hearthstone", "自定义路径保留且排第一");
        assert!(
            c[1..].iter().all(|d| d.starts_with("C:")),
            "静态候选只剩 C 盘：{c:?}"
        );
        // C 盘五种布局（与常见五条里的两条 C 盘项去重）
        assert_eq!(c.len(), 1 + 5, "{c:?}");
        // 旧行为（不过滤）是 C–Z 全枚举：一百多条
        assert!(hs_install_candidates(None).len() > 100);
        assert_eq!(
            hs_install_candidates_on_drives(None, DriveMask::all()),
            hs_install_candidates(None),
            "全放行时与不过滤一致"
        );
        assert!(
            hs_install_candidates_on_drives(None, DriveMask::from_letters(&[])).is_empty(),
            "一个盘都不放行（GetLogicalDrives 失败）时一条都不探"
        );
    }

    #[test]
    fn product_db_scan_finds_paths_and_rejects_lookalikes() {
        let db = b"\x08\x01C:/Program Files (x86)/Hearthstone\x12\x03junk\
D:\\Games\\Hearthstone\x00E:/Hearthstone.exe\x00F:/Hearthstone_Data\x00\
G:/HearthstoneBeta\x00" as &[u8];
        let dirs = hs_install_dirs_from_product_db(db);
        assert!(dirs.contains(&r"C:\Program Files (x86)\Hearthstone".to_string()));
        assert!(dirs.contains(&r"D:\Games\Hearthstone".to_string()));
        // .exe / _Data / Beta 后缀都不算目录
        assert!(!dirs.iter().any(|d| d.ends_with("Hearthstone.exe")));
        assert!(!dirs.iter().any(|d| d.contains("Hearthstone_Data")));
        assert!(!dirs.iter().any(|d| d.contains("HearthstoneBeta")));
        // 去重
        let twice = hs_install_dirs_from_product_db(b"D:/Hearthstone\x00D:/Hearthstone\x00");
        assert_eq!(twice.len(), 1);
        assert!(hs_install_dirs_from_product_db(b"no paths here").is_empty());
        // 裸 `Hearthstone`（没有盘符前缀）不算
        assert!(hs_install_dirs_from_product_db(b"Hearthstone").is_empty());
    }

    /// B1-04：protobuf 字符串是 UTF-8。中文父目录按 latin1 逐字节转会变成 `D:\æ¸¸æ…`。
    #[test]
    fn product_db_scan_decodes_utf8_paths() {
        let mut db = b"\x0a\x20".to_vec();
        db.extend_from_slice("D:/游戏/Hearthstone".as_bytes());
        db.push(0);
        db.extend_from_slice("E:/Games/炉石传说/Hearthstone".as_bytes());
        db.extend_from_slice(b"\x12\x03");
        let dirs = hs_install_dirs_from_product_db(&db);
        assert_eq!(
            dirs,
            vec![
                "D:\\游戏\\Hearthstone".to_string(),
                "E:\\Games\\炉石传说\\Hearthstone".to_string()
            ]
        );
        // 不是合法 UTF-8：回落 latin1（旧口径，至少不丢这条候选）
        let latin = hs_install_dirs_from_product_db(b"F:/Sp\xe9l/Hearthstone\x00");
        assert_eq!(latin, vec!["F:\\Sp\u{e9}l\\Hearthstone".to_string()]);
    }

    /// B1-04：候选与 product.db 都落空时，用运行中炉石进程的映像路径反查安装目录。
    #[test]
    fn running_process_path_is_the_last_resort() {
        assert_eq!(
            super::hs_install_dir_from_exe_path(r"D:\游戏\Hearthstone\Hearthstone.exe").as_deref(),
            Some(r"D:\游戏\Hearthstone")
        );
        assert_eq!(
            super::hs_install_dir_from_exe_path("D:/HS/hearthstone.EXE").as_deref(),
            Some(r"D:\HS")
        );
        assert!(super::hs_install_dir_from_exe_path(r"C:\Battle.net\Battle.net.exe").is_none());
        assert!(super::hs_install_dir_from_exe_path("Hearthstone.exe").is_none());
        let exists = |p: &str| p == r"D:\游戏\Hearthstone\Hearthstone.exe";
        let exe = || Some(r"D:\游戏\Hearthstone\Hearthstone.exe".to_string());
        assert_eq!(
            pick_hs_install_dir(&hs_install_candidates_static(), &exists, &Vec::new, &exe),
            r"D:\游戏\Hearthstone"
        );
        // 前两者命中时不查进程
        let hit = |p: &str| p == r"D:\Hearthstone\Hearthstone.exe";
        let never = || -> Option<String> { panic!("不该查进程") };
        assert_eq!(
            pick_hs_install_dir(&hs_install_candidates_static(), &hit, &Vec::new, &never),
            r"D:\Hearthstone"
        );
        #[cfg(not(windows))]
        assert!(super::process_image_path(1).is_none(), "非 Windows 占位");
    }

    #[test]
    fn product_db_path_defaults_to_c_programdata() {
        assert_eq!(
            product_db_path(None),
            r"C:\ProgramData\Battle.net\Agent\product.db"
        );
        assert_eq!(
            product_db_path(Some(r"D:\PD\")),
            r"D:\PD\Battle.net\Agent\product.db"
        );
        // 读不到文件时退化成空（不 panic）
        assert!(detect_hs_install_dirs(Some(r"Z:\definitely\missing")).is_empty());
    }

    /// F2-05：填错的三种典型（上一级目录、选中 exe、根本不存在）给出原因或自动纠正。
    #[test]
    fn custom_path_is_resolved_or_rejected_with_a_reason() {
        use super::{resolve_custom_hs_path, HsPathReject};
        let fs = |p: &str| {
            matches!(
                p,
                r"D:\Games" | r"D:\Games\Hearthstone" | r"D:\Games\Hearthstone\Hearthstone.exe"
            )
        };
        assert_eq!(resolve_custom_hs_path("  ", &fs), Ok(None));
        assert_eq!(
            resolve_custom_hs_path(r"D:\Games\Hearthstone", &fs),
            Ok(Some(r"D:\Games\Hearthstone".to_string()))
        );
        // 选成了上一级：自动落到 Hearthstone 子目录
        assert_eq!(
            resolve_custom_hs_path(r"D:\Games\", &fs),
            Ok(Some(r"D:\Games\Hearthstone".to_string()))
        );
        // 选中了 exe：取父目录；正斜杠也认
        assert_eq!(
            resolve_custom_hs_path("D:/Games/Hearthstone/Hearthstone.exe", &fs),
            Ok(Some(r"D:\Games\Hearthstone".to_string()))
        );
        assert_eq!(
            resolve_custom_hs_path(r"E:\Nope", &fs),
            Err(HsPathReject::Missing)
        );
        let other = |p: &str| p == r"C:\Windows";
        assert_eq!(
            resolve_custom_hs_path(r"C:\Windows", &other),
            Err(HsPathReject::NotHearthstone)
        );
        for bad in [r"\\server\share\HS", "relative\\HS", "C:foo"] {
            assert_eq!(
                resolve_custom_hs_path(bad, &fs),
                Err(HsPathReject::Shape),
                "{bad}"
            );
        }
        assert_eq!(HsPathReject::NotHearthstone.code().as_str(), "notHs");
    }

    #[test]
    fn install_dir_detection_needs_real_evidence() {
        let exe = |p: &str| p.ends_with("Hearthstone.exe");
        assert!(is_hs_install_dir(r"C:\HS", &exe));
        let unity = |p: &str| p.ends_with("Hearthstone_Data");
        assert!(is_hs_install_dir(r"C:\HS", &unity));
        // 只有 Logs 不算（L-15）
        let only_logs = |p: &str| p.ends_with("Logs");
        assert!(!is_hs_install_dir(r"C:\HS", &only_logs));
        let logs_and_data = |p: &str| p.ends_with("Logs") || p.ends_with("Data");
        assert!(is_hs_install_dir(r"C:\HS", &logs_and_data));
        assert!(!is_hs_install_dir(r"C:\HS", &|_: &str| false));
    }

    #[test]
    fn pick_prefers_candidates_then_product_db() {
        let exists = |p: &str| p.starts_with(r"E:\Custom") && p.ends_with("Hearthstone.exe");
        let detect = || vec![r"E:\Custom".to_string()];
        // 静态候选全落空 → 走 product.db
        assert_eq!(
            pick_hs_install_dir(&hs_install_candidates_static(), &exists, &detect, &|| None),
            r"E:\Custom"
        );
        // 候选里就有 → 不必兜底
        let exists2 = |p: &str| p.starts_with(r"D:\Hearthstone") && p.ends_with("Hearthstone.exe");
        let never = || panic!("不该走到 product.db");
        assert_eq!(
            pick_hs_install_dir(&hs_install_candidates_static(), &exists2, &never, &|| None),
            r"D:\Hearthstone"
        );
        // 全落空
        assert_eq!(
            pick_hs_install_dir(&[], &|_: &str| false, &Vec::new, &|| None),
            ""
        );
    }

    #[test]
    fn cache_ttl_backs_off_and_caps() {
        assert_eq!(hs_dir_cache_ttl_ms(true, 9), HS_DIR_HIT_TTL_MS);
        assert_eq!(hs_dir_cache_ttl_ms(false, 1), 5_000);
        assert_eq!(hs_dir_cache_ttl_ms(false, 2), 10_000);
        assert_eq!(hs_dir_cache_ttl_ms(false, 3), 20_000);
        assert_eq!(hs_dir_cache_ttl_ms(false, 99), HS_DIR_MISS_MAX_TTL_MS);
        assert_eq!(hs_dir_cache_ttl_ms(false, 0), 5_000);
    }

    /// 收拢到 `hm_data::backoff` 之前的公式（照原样抄在这里），未命中次数逐个对拍。
    #[test]
    fn cache_ttl_agrees_with_the_former_formula() {
        let former = |miss_streak: u32| {
            let n = miss_streak.saturating_sub(1).min(20);
            HS_DIR_MISS_BASE_TTL_MS
                .saturating_mul(1_i64 << n)
                .min(HS_DIR_MISS_MAX_TTL_MS)
        };
        for miss_streak in (0..=70).chain([u32::MAX]) {
            assert_eq!(
                hs_dir_cache_ttl_ms(false, miss_streak),
                former(miss_streak),
                "miss_streak={miss_streak}"
            );
        }
    }

    #[test]
    fn cache_invalidates_on_settings_change() {
        let mut cache = HsDirCache::default();
        assert!(!cache.fresh("", 1000), "没记过就不新鲜");
        cache.record("", r"C:\HS".to_string(), 1000);
        assert!(cache.fresh("", 1000 + HS_DIR_HIT_TTL_MS - 1));
        assert!(!cache.fresh("", 1000 + HS_DIR_HIT_TTL_MS));
        assert!(
            !cache.fresh(r"D:\Other", 1001),
            "设置里的 hsPath 变了立即作废"
        );
        // 未命中缓存期间炉石启动：新 pid 让缓存立即过期（B1-04），同一个 pid 不反复重扫
        let mut probe = HsDirCache::default();
        probe.record("", String::new(), 1000);
        assert!(probe.fresh_for_pid("", 1001, None));
        assert!(!probe.fresh_for_pid("", 1001, Some(42)), "新 pid → 重解析");
        probe.probed_pid = Some(42);
        probe.record("", String::new(), 1002);
        assert!(probe.fresh_for_pid("", 1003, Some(42)));
        // 连续未命中累加退避
        let mut miss = HsDirCache::default();
        miss.record("", String::new(), 0);
        assert_eq!(miss.miss_streak, 1);
        miss.record("", String::new(), 1);
        assert_eq!(miss.miss_streak, 2);
        miss.record("", r"C:\HS".to_string(), 2);
        assert_eq!(miss.miss_streak, 0, "命中后清零");
    }

    #[test]
    fn logs_dir_prefers_watcher_then_install_subdir() {
        assert_eq!(
            resolve_hs_logs_dir(Some(r"  C:\W\Logs  "), r"C:\HS", |_| true),
            r"C:\W\Logs"
        );
        assert_eq!(
            resolve_hs_logs_dir(None, r"C:\HS", |p| p.ends_with("Logs")),
            std::path::Path::new(r"C:\HS")
                .join("Logs")
                .to_string_lossy()
        );
        #[cfg(windows)]
        assert_eq!(
            resolve_hs_logs_dir(None, r" C:\HS\ ", |p| p.ends_with("Logs")),
            r"C:\HS\Logs"
        );
        assert_eq!(resolve_hs_logs_dir(None, r"C:\HS", |_| false), "");
        assert_eq!(resolve_hs_logs_dir(None, "  ", |_| true), "");
        assert_eq!(resolve_hs_logs_dir(Some("  "), "", |_| true), "");
    }

    #[test]
    fn process_helpers() {
        use hm_domain::policy::Platform;
        assert!(hs_process_allows_action(Platform::Other, false));
        assert!(!hs_process_allows_action(Platform::Windows, false));
        assert!(hs_process_allows_action(Platform::Windows, true));
        assert!(super::hs_process_running_from_probe(
            Platform::Windows,
            Some(42)
        ));
        assert!(!super::hs_process_running_from_probe(
            Platform::Windows,
            None
        ));
        assert!(super::hs_process_running_from_probe(Platform::Other, None));
        assert!(hs_process_state_should_broadcast(true, false, false));
        assert!(!hs_process_state_should_broadcast(true, true, false));
        assert!(
            hs_process_state_should_broadcast(true, true, true),
            "曾探测失败也要补一帧"
        );
    }

    const HOUR_MS: i64 = 3600 * 1000;

    fn arena_session(text: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let root = tempfile::tempdir().expect("临时目录");
        let session = root.path().join("Hearthstone_2026_09_10_22_00_00");
        std::fs::create_dir_all(&session).expect("会话目录");
        std::fs::write(session.join("Arena.log"), text).expect("写 Arena.log");
        (root, session)
    }

    /// 限内的 Arena.log 照旧整份预扫：首行时刻与跨日次数都从第一行算起。
    #[test]
    fn arena_anchor_scans_a_small_log_whole() {
        let text = "\u{feff}D 23:00:00.0000000 DraftManager.OnBegin()\n\
                    D 01:00:00.0000000 Client chooses: 火球术 (CS2_029)\n";
        let (_root, session) = arena_session(text);
        let anchor = super::arena_session_anchor(&session);
        assert_eq!(anchor.session_start_ms % (24 * HOUR_MS), 22 * HOUR_MS);
        assert_eq!(
            anchor.scan,
            Some(hm_core::log::arena::CatchupScan {
                first_tod_ms: 23 * HOUR_MS,
                rollbacks: 1,
            })
        );
    }

    /// 超过追赶整读上限的 Arena.log 不整读：预扫与追赶取同一段尾部窗口（从窗口起点所在行的
    /// 行首起），首行时刻与跨日次数都按窗口算；窗口之外的开头部分不计。
    #[test]
    fn arena_anchor_scans_only_the_catchup_window_of_an_oversized_log() {
        let limit = usize::try_from(hm_core::log::tail::MAX_WHOLE_CATCHUP_BYTES).expect("上限");
        let line = |time: &str| format!("D {time} {}\n", "x".repeat(80));
        let (early, late, recent) = (
            line("09:00:00.0000000"),
            line("23:00:00.0000000"),
            line("10:00:00.0000000"),
        );
        let mut text = early.repeat(1024 * 1024 / early.len());
        let late_from = text.len();
        text.push_str(&late.repeat(1000));
        let recent_from = text.len();
        text.push_str(&recent.repeat(limit / recent.len()));
        let window_start = text.len() - limit;
        assert!(
            late_from < window_start && window_start < recent_from,
            "夹具：窗口起点落在 23:00 那段里"
        );
        let (_root, session) = arena_session(&text);
        let anchor = super::arena_session_anchor(&session);
        assert_eq!(
            anchor.scan,
            Some(hm_core::log::arena::CatchupScan {
                first_tod_ms: 23 * HOUR_MS,
                rollbacks: 1,
            }),
            "整读会得到首行 09:00、跨日 2 次"
        );
    }
}
