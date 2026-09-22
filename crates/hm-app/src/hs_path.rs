//! 炉石安装目录探测与进程存活判定（`src/main/hsPath.ts` 的 Rust 对位）。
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
//! | `hsProcessListedInTasklist` / `tasklistExePath` / … | [`hs_process_listed_in_tasklist`] / [`tasklist_exe_path`] / … |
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
/// 输入按 latin1 解读（与 TS 的 `db.toString('latin1')` 同口径）：这样每个字节就是一个
/// 字符，不会因为任意二进制字节不是合法 UTF-8 而整段读不出来。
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
            let path: String = db[start..end]
                .iter()
                .map(|b| if *b == b'/' { '\\' } else { *b as char })
                .collect();
            if seen.insert(path.clone()) {
                out.push(path);
            }
        }
        i = j.max(start + 1);
    }
    out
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
    let n = miss_streak.saturating_sub(1).min(20);
    // 先夹幂次再乘，避免溢出
    HS_DIR_MISS_BASE_TTL_MS
        .saturating_mul(1_i64 << n)
        .min(HS_DIR_MISS_MAX_TTL_MS)
}

/// 安装目录解析缓存（TS `HsDirCacheEntry` + `hsDirCacheFresh`）。
#[derive(Debug, Clone, Default)]
pub struct HsDirCache {
    /// 解析时所用的设置值（`settings.hsPath`）；它一变缓存立即作废
    pub settings_path: String,
    pub dir: String,
    pub at: i64,
    pub miss_streak: u32,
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

/// 自定义路径优先；都不中则读 `product.db` 兜底（TS `pickHsInstallDir`）。
pub fn pick_hs_install_dir(
    candidates: &[String],
    exists: &impl Fn(&str) -> bool,
    detect: &impl Fn() -> Vec<String>,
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
    let candidate = format!("{}\\Logs", hs.trim_end_matches('\\'));
    if exists(&candidate) {
        candidate
    } else {
        String::new()
    }
}

/* ---- 进程探测 ---- */

/// 进程探测节拍（AR-07：独立循环，不受 `memoryReaderEnabled` 门控；旧值 8 s 且依赖跟窗）。
pub const HS_PROCESS_CHECK_MS: u64 = 2000;
pub const HS_TASKLIST_TIMEOUT_MS: u64 = 5000;

/// `tasklist /NH` 输出是否含炉石进程（大小写不敏感）。
#[must_use]
pub fn hs_process_listed_in_tasklist(stdout: &str) -> bool {
    stdout.to_ascii_lowercase().contains("hearthstone.exe")
}

#[must_use]
pub fn windows_system32_path(system_root: Option<&str>, parts: &[&str]) -> String {
    let base = system_root
        .filter(|s| !s.is_empty())
        .unwrap_or(r"C:\Windows");
    let mut out = format!("{}\\System32", base.trim_end_matches('\\'));
    for p in parts {
        out.push('\\');
        out.push_str(p);
    }
    out
}

#[must_use]
pub fn tasklist_exe_path(system_root: Option<&str>) -> String {
    windows_system32_path(system_root, &["tasklist.exe"])
}

#[must_use]
pub fn powershell_exe_path(system_root: Option<&str>) -> String {
    windows_system32_path(
        system_root,
        &["WindowsPowerShell", "v1.0", "powershell.exe"],
    )
}

/// Windows 上炉石必须在跑才跟进程走；其它平台不拦（日志 / OBS / overlay 共用）。
#[must_use]
pub fn hs_process_allows_action(
    platform: crate::policy::Platform,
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
pub fn hs_process_running_from_probe(platform: crate::policy::Platform, pid: Option<u32>) -> bool {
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

/// 炉石刚刚退出（用于关悬浮层 / 停 OBS）。
#[must_use]
pub fn hs_process_just_exited(was_running: bool, running: bool) -> bool {
    was_running && !running
}

#[cfg(test)]
mod tests {
    use super::{
        detect_hs_install_dirs, hs_dir_cache_ttl_ms, hs_install_candidates,
        hs_install_candidates_static, hs_install_dirs_from_product_db, hs_process_allows_action,
        hs_process_just_exited, hs_process_listed_in_tasklist, hs_process_state_should_broadcast,
        is_hs_install_dir, pick_hs_install_dir, powershell_exe_path, product_db_path,
        resolve_hs_logs_dir, tasklist_exe_path, HsDirCache, HS_DIR_HIT_TTL_MS,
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
            pick_hs_install_dir(&hs_install_candidates_static(), &exists, &detect),
            r"E:\Custom"
        );
        // 候选里就有 → 不必兜底
        let exists2 = |p: &str| p.starts_with(r"D:\Hearthstone") && p.ends_with("Hearthstone.exe");
        let never = || panic!("不该走到 product.db");
        assert_eq!(
            pick_hs_install_dir(&hs_install_candidates_static(), &exists2, &never),
            r"D:\Hearthstone"
        );
        // 全落空
        assert_eq!(pick_hs_install_dir(&[], &|_: &str| false, &Vec::new), "");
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
            r"C:\HS\Logs"
        );
        assert_eq!(resolve_hs_logs_dir(None, r"C:\HS", |_| false), "");
        assert_eq!(resolve_hs_logs_dir(None, "  ", |_| true), "");
        assert_eq!(resolve_hs_logs_dir(Some("  "), "", |_| true), "");
    }

    #[test]
    fn process_helpers() {
        assert!(hs_process_listed_in_tasklist(
            "HEARTHSTONE.EXE  1234 Console"
        ));
        assert!(!hs_process_listed_in_tasklist("explorer.exe"));
        assert_eq!(tasklist_exe_path(None), r"C:\Windows\System32\tasklist.exe");
        assert_eq!(
            powershell_exe_path(Some(r"D:\Win")),
            r"D:\Win\System32\WindowsPowerShell\v1.0\powershell.exe"
        );
        use crate::policy::Platform;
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
        assert!(hs_process_just_exited(true, false));
        assert!(!hs_process_just_exited(false, false));
    }
}
