//! 原子写（TS：`archive/electron-ts:src/main/fsSafe.ts` 的 `writeFileAtomic` / `writeFileAtomicAsync` /
//! `writeJsonAtomic` / `writeJsonAtomicAsync` / `cleanupStaleTempFiles`）。
//!
//! # 磁盘上发生了什么
//!
//! ```text
//! 目标   <dir>/matches.json
//! 临时   <dir>/.matches.json.<pid>.<8 位小写十六进制>.tmp
//! ```
//!
//! 1. `mkdir -p <dir>`；
//! 2. 全量写入临时文件；
//! 3. 用写临时文件的同一个句柄刷盘（仅 `fsync` 档，见 [`AtomicWriteOptions`]）；
//! 4. `rename(tmp, 目标)`——同一文件系统上是原子操作，进程在任何一点崩溃，
//!    目标要么是旧的完整内容，要么是新的完整内容，**绝不会是半截 JSON**；
//! 5. 让这次改名落盘（仅 `fsync` 档，按平台见下）。
//!
//! # 耐久性（`fsync` 档，按平台）
//!
//! - 两个平台：第 3 步失败即整次写入失败、保留旧目标——只有「这个文件不支持刷盘」（[`fsync_unsupported`]，
//!   按平台各一份错误码）当作成功，真正的 IO 错误（Unix 的 EIO / ENOSPC 等）照常上报。
//! - Unix：文件内容在改名前已刷到同一个 inode，第 5 步刷父目录，让新的目录项落盘。
//! - Windows：目录打不开、刷不了；第 5 步以**写**权限重开目标再 `FlushFileBuffers`（只读句柄必然失败，
//!   `ERROR_ACCESS_DENIED`），把改名后的文件元数据刷下去。没刷成时 NTFS 日志仍保证崩溃后是旧或新的完整内容，
//!   只是这次改名可能回退。
//! - 第 5 步在 rename 之后：rename 已经是提交点，这一步失败只记日志，不得把「已提交」误报成失败
//!   （调用方会据此把内存回滚到旧值）。
//!
//! Windows 边缘：目标被杀毒 / 句柄短暂占用时 rename 会抛
//! `ERROR_ACCESS_DENIED / ERROR_SHARING_VIOLATION / ERROR_LOCK_VIOLATION / ERROR_ALREADY_EXISTS`，
//! 最多试 4 次，两次之间退避 10 / 40 / 160 ms（B4-12：TS 同步版「不能阻塞主线程」所以不 sleep，
//! 而 Rust 侧写盘全在后台线程、启动读在 boot 里，几十毫秒可接受；杀软占用 10–100 ms
//! 就足以让不退避的 4 连试全部落空）。读同理：3 次、退避 10 / 40 ms。
//!
//! # TS → Rust 对应表
//!
//! | TS | Rust |
//! | --- | --- |
//! | `writeFileAtomic(file, data, {fsync})` | [`write_file_atomic`] |
//! | `writeJsonAtomic(file, value, indent, opts)` | [`write_json_atomic`] |
//! | `writeFileAtomicAsync` / `writeJsonAtomicAsync` | 不移植（TD-04：Rust 侧无调用方；需要时在 `spawn_blocking` 里调同步版） |
//! | `cleanupStaleTempFiles(dir, {baseName, nowMs, pid})` | [`cleanup_stale_temp_files`] |
//! | `STALE_TEMP_MAX_AGE_MS` | [`STALE_TEMP_MAX_AGE_MS`] |

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use super::FsError;

/// rename 最多尝试次数（TS `RENAME_MAX_ATTEMPTS`）。
const RENAME_MAX_ATTEMPTS: u32 = 4;
/// 读重试次数（TS `READ_MAX_ATTEMPTS`）。
const READ_MAX_ATTEMPTS: u32 = 3;
/// 第 n 次失败之后、第 n+1 次尝试之前的退避（B4-12）。
const RETRY_BACKOFF_MS: [u64; 3] = [10, 40, 160];

/// 有限次重试 + 退避（B4-12）：`retryable` 判定值得再试的错误，两次之间按
/// [`RETRY_BACKOFF_MS`] 调 `sleep`（测试注入记录器，生产是 `thread::sleep`）。
pub(crate) fn retry_with_backoff<T>(
    max_attempts: u32,
    retryable: impl Fn(&io::Error) -> bool,
    mut sleep: impl FnMut(std::time::Duration),
    mut op: impl FnMut() -> Result<T, io::Error>,
) -> Result<T, io::Error> {
    let mut attempt = 1u32;
    loop {
        match op() {
            Ok(v) => return Ok(v),
            Err(e) => {
                if attempt >= max_attempts || !retryable(&e) {
                    return Err(e);
                }
                let idx = (attempt as usize - 1).min(RETRY_BACKOFF_MS.len() - 1);
                sleep(std::time::Duration::from_millis(RETRY_BACKOFF_MS[idx]));
                attempt += 1;
            }
        }
    }
}

/// 带退避重试的 `rename`（原子写与「从备份恢复」的换入共用，B4-08 / B4-12）。
///
/// # Errors
/// 重试耗尽或遇到不值得重试的错误。
pub fn rename_with_retry(from: &Path, to: &Path) -> Result<(), io::Error> {
    retry_with_backoff(
        RENAME_MAX_ATTEMPTS,
        retryable_rename_error,
        std::thread::sleep,
        || fs::rename(from, to),
    )
}

/// 带退避重试的删除（IR-G-03）：刚写完的文件常被杀软 / 索引器短暂占住（与 rename 同一类错误码）。
///
/// 文件不存在原样返回 `NotFound`（调用方多半当成功）。
///
/// # Errors
/// 重试耗尽或遇到不值得重试的错误。
pub fn remove_file_with_retry(path: &Path) -> Result<(), io::Error> {
    retry_with_backoff(
        RENAME_MAX_ATTEMPTS,
        retryable_rename_error,
        std::thread::sleep,
        || fs::remove_file(path),
    )
}

/// 「有就删」的删除结果记日志后丢弃：删掉返回 `true`；不存在算无事可做，返回 `false`、不记；
/// 其余失败记一条 warn（`{what}失败（文件名）：错误`）后返回 `false`。
/// `what` 带模块前缀与动作，如 `"[cards] 删除坏缓存"`。
///
/// 删法由调用方定（带重试、删目录、只删空目录），结果交给这里；只删一个文件、不重试的用
/// [`remove_file_logged`]。
pub fn removal_logged(path: &Path, what: &str, result: Result<(), io::Error>) -> bool {
    match result {
        Ok(()) => true,
        Err(error) if is_not_found_error(&error) => false,
        Err(error) => {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
            tracing::warn!("{what}失败（{name}）：{error}");
            false
        }
    }
}

/// 删一个文件（不重试），删不掉只记日志：临时文件、坏缓存、过期留底这类失败了也没有别的路
/// 可走的清理。返回口径同 [`removal_logged`]。
pub fn remove_file_logged(path: &Path, what: &str) -> bool {
    removal_logged(path, what, fs::remove_file(path))
}

/// 启动期清理：不属于本进程、且超过此年龄的 `.tmp` 残留才删
/// （避免误删并行进程正在写的文件）。TS `STALE_TEMP_MAX_AGE_MS`。
pub const STALE_TEMP_MAX_AGE_MS: i64 = 60 * 60 * 1000;

/// 原子写的耐久性档位（TS `AtomicWriteOptions`，规格 M6）。
///
/// `fsync: false` 只省掉改名前后的刷盘（见模块头「耐久性」），**rename 仍然是原子的**——
/// 崩溃时最坏是回到上一份完整内容。设置这类「丢最后一次改动无所谓、但每次拖动面板
/// 都要写一遍」的存储用它；战绩 / 竞技场这类不可再生的记录保持默认 fsync。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtomicWriteOptions {
    /// 是否 fsync（缺省 true）。
    pub fsync: bool,
}

impl Default for AtomicWriteOptions {
    fn default() -> Self {
        Self { fsync: true }
    }
}

impl AtomicWriteOptions {
    /// 默认档：改名前刷临时文件，改名后让改名落盘（见模块头「耐久性」）。
    #[must_use]
    pub const fn durable() -> Self {
        Self { fsync: true }
    }

    /// 省 fsync 档：rename 仍原子。
    #[must_use]
    pub const fn fast() -> Self {
        Self { fsync: false }
    }
}

/// 临时文件名里的 8 位十六进制后缀。
///
/// TS 用 `randomBytes(4)`；这里用「进程内单调计数 + 纳秒时钟」混合，
/// 同进程同毫秒并发写同一文件不会互相覆盖（这正是 TS 注释里那条不变量），
/// 不为此引入 rand 依赖。
fn temp_suffix() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() as u64);
    // 拆成两半各 4 位十六进制：低位来自计数（同毫秒必不同），高位来自纳秒。
    format!("{:04x}{:04x}", nanos & 0xffff, seq & 0xffff)
}

fn temp_path(file: &Path) -> Result<PathBuf, FsError> {
    let dir = parent_dir(file);
    let base = file
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| FsError::InvalidPath {
            path: file.to_path_buf(),
        })?;
    Ok(dir.join(format!(
        ".{base}.{}.{}.tmp",
        std::process::id(),
        temp_suffix()
    )))
}

/// `path` 的父目录；没有父目录（纯文件名）时用 `.`，与 Node `path.dirname` 一致。
pub(crate) fn parent_dir(path: &Path) -> PathBuf {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// rename 是否值得重试（TS `RETRYABLE_RENAME_CODES` = EPERM / EACCES / EEXIST / EBUSY）。
fn retryable_rename_error(error: &io::Error) -> bool {
    #[cfg(unix)]
    const CODES: &[i32] = &[
        1,  /* EPERM */
        13, /* EACCES */
        16, /* EBUSY */
        17, /* EEXIST */
    ];
    #[cfg(windows)]
    const CODES: &[i32] = &[
        5,   // ERROR_ACCESS_DENIED
        32,  // ERROR_SHARING_VIOLATION
        33,  // ERROR_LOCK_VIOLATION
        80,  // ERROR_FILE_EXISTS
        183, // ERROR_ALREADY_EXISTS
    ];
    #[cfg(not(any(unix, windows)))]
    const CODES: &[i32] = &[];
    error
        .raw_os_error()
        .is_some_and(|code| CODES.contains(&code))
        || error.kind() == io::ErrorKind::PermissionDenied
}

/// 读是否值得重试（TS `RETRYABLE_READ_CODES` = EIO / EPERM / EACCES / EBUSY）。
fn retryable_read_error(error: &io::Error) -> bool {
    #[cfg(unix)]
    const CODES: &[i32] = &[
        1,  /* EPERM */
        5,  /* EIO */
        13, /* EACCES */
        16, /* EBUSY */
    ];
    #[cfg(windows)]
    const CODES: &[i32] = &[
        5,  /* ACCESS_DENIED */
        32, /* SHARING_VIOLATION */
        33,
    ];
    #[cfg(not(any(unix, windows)))]
    const CODES: &[i32] = &[];
    error
        .raw_os_error()
        .is_some_and(|code| CODES.contains(&code))
        || error.kind() == io::ErrorKind::PermissionDenied
}

/// 刷盘失败里「这个文件 / 目录不支持刷盘」的那几种：内容照常写下，只是做不到刷盘，不算写失败。
/// 其余错误是真正的 IO 错误。
fn fsync_unsupported(error: &io::Error) -> bool {
    #[cfg(windows)]
    {
        // ERROR_INVALID_FUNCTION / ERROR_NOT_SUPPORTED：设备或网络重定向器不实现 FlushFileBuffers
        matches!(error.raw_os_error(), Some(1 | 50))
    }
    #[cfg(not(windows))]
    {
        // EINVAL / EROFS：句柄指向不支持同步的特殊文件；ENOSYS
        matches!(
            error.kind(),
            io::ErrorKind::InvalidInput
                | io::ErrorKind::ReadOnlyFilesystem
                | io::ErrorKind::Unsupported
        )
    }
}

/// 刷盘；「不支持刷盘」当成功（见 [`fsync_unsupported`]），其余错误原样返回。
fn sync(handle: &fs::File) -> io::Result<()> {
    match handle.sync_all() {
        Err(e) if fsync_unsupported(&e) => Ok(()),
        other => other,
    }
}

/// 第 5 步：让改名落盘（见模块头「耐久性」）。
#[cfg(windows)]
fn sync_rename(file: &Path) -> io::Result<()> {
    sync(&fs::OpenOptions::new().write(true).open(file)?)
}

/// 第 5 步：让改名落盘（见模块头「耐久性」）。
#[cfg(not(windows))]
fn sync_rename(file: &Path) -> io::Result<()> {
    sync(&fs::File::open(parent_dir(file))?)
}

/// 原子写文件（TS `writeFileAtomic`）。失败时保留旧目标，绝不 copy 覆盖出半文件。
///
/// # Errors
/// 建目录 / 写临时文件 / fsync(tmp) / rename 任一失败；临时文件会被尽力清掉。
pub fn write_file_atomic(
    file: &Path,
    data: &[u8],
    opts: AtomicWriteOptions,
) -> Result<(), FsError> {
    let dir = parent_dir(file);
    fs::create_dir_all(&dir).map_err(|source| FsError::io("mkdir", &dir, source))?;
    let tmp = temp_path(file)?;
    let result = write_file_atomic_inner(file, &tmp, data, opts);
    if result.is_err() {
        remove_file_logged(&tmp, "[atomic] 删除写失败留下的临时文件");
    }
    result
}

fn write_file_atomic_inner(
    file: &Path,
    tmp: &Path,
    data: &[u8],
    opts: AtomicWriteOptions,
) -> Result<(), FsError> {
    {
        let mut handle = fs::File::create(tmp).map_err(|e| FsError::io("create", tmp, e))?;
        handle
            .write_all(data)
            .map_err(|e| FsError::io("write", tmp, e))?;
        if opts.fsync {
            sync(&handle).map_err(|e| FsError::io("fsync", tmp, e))?;
        }
    }
    rename_with_retry(tmp, file).map_err(|e| FsError::io("rename", file, e))?;
    if opts.fsync {
        if let Err(e) = sync_rename(file) {
            tracing::warn!("[atomic] 改名后刷盘失败（{}）：{e}", file.display());
        }
    }
    Ok(())
}

/// JSON.stringify 的 `indent` 第三参（TS `writeJsonAtomic(file, value, indent)`）。
///
/// `None` = 紧凑；`Some(n)` = n 个空格缩进，与 `JSON.stringify(v, null, n)` 逐字节一致
/// （键后 `": "`、元素间 `,\n`、空数组 `[]`、空对象 `{}`）。
///
/// # Errors
/// 序列化失败。
pub fn to_json_bytes<T: Serialize>(value: &T, indent: Option<usize>) -> Result<Vec<u8>, FsError> {
    match indent {
        None => serde_json::to_vec(value).map_err(FsError::json),
        Some(n) => {
            let pad = " ".repeat(n);
            let mut out = Vec::new();
            let formatter = serde_json::ser::PrettyFormatter::with_indent(pad.as_bytes());
            let mut ser = serde_json::Serializer::with_formatter(&mut out, formatter);
            value.serialize(&mut ser).map_err(FsError::json)?;
            Ok(out)
        }
    }
}

/// 原子写 JSON（TS `writeJsonAtomic`）。
///
/// # Errors
/// 序列化失败或底层原子写失败。
pub fn write_json_atomic<T: Serialize>(
    file: &Path,
    value: &T,
    indent: Option<usize>,
    opts: AtomicWriteOptions,
) -> Result<(), FsError> {
    let bytes = to_json_bytes(value, indent)?;
    write_file_atomic(file, &bytes, opts)
}

/// 有损解码后的整文件文本（CR-31）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LossyText {
    /// 文本；非法 UTF-8 字节已换成 U+FFFD（TS `readFileSync(file, 'utf8')` 同口径）。
    pub text: String,
    /// 原文件含非法 UTF-8（GBK 记事本保存 / 半截写入）。调用方须**留底**原始字节并记 issue，
    /// 否则下一次落盘就会把替换字符写回去、原始字节再也找不回来。
    pub lossy: bool,
}

/// 字节读 + 有限同步重试（杀毒扫描 / 网络盘瞬时占用）。
///
/// # Errors
/// 重试耗尽后返回最后一次 I/O 错误。
pub fn read_bytes_with_retry(file: &Path) -> Result<Vec<u8>, io::Error> {
    retry_with_backoff(
        READ_MAX_ATTEMPTS,
        retryable_read_error,
        std::thread::sleep,
        || fs::read(file),
    )
}

/// 有界读取可再生文件，保留瞬时占用重试。最多读 `max + 1` 字节，调用方据此判超限。
pub fn read_bytes_limited_with_retry(file: &Path, max: u64) -> Result<Vec<u8>, io::Error> {
    use std::io::Read as _;
    retry_with_backoff(
        READ_MAX_ATTEMPTS,
        retryable_read_error,
        std::thread::sleep,
        || {
            let mut bytes = Vec::new();
            fs::File::open(file)?
                .take(max.saturating_add(1))
                .read_to_end(&mut bytes)?;
            Ok(bytes)
        },
    )
}

/// 对杀毒扫描 / 网络盘瞬时占用做有限同步重试（TS `readTextFileWithRetry`）。
///
/// 持续失败由调用方决定降级，**绝不判成 JSON 损坏**。
///
/// CR-31：按字节读、**有损解码**。以前用 `read_to_string`，文件里只要有一个非法 UTF-8
/// 字节就报 `InvalidData`，被调用方当成读失败 → 该存储整个会话拒写（TS 是有损解码，
/// 属移植回归）。现在非法字节换成 U+FFFD 并置 [`LossyText::lossy`]。
///
/// # Errors
/// 重试耗尽后返回最后一次 I/O 错误。
pub fn read_text_file_with_retry(file: &Path) -> Result<LossyText, io::Error> {
    let bytes = read_bytes_with_retry(file)?;
    Ok(match String::from_utf8(bytes) {
        Ok(text) => LossyText { text, lossy: false },
        Err(e) => LossyText {
            text: String::from_utf8_lossy(e.as_bytes()).into_owned(),
            lossy: true,
        },
    })
}

/// JSONL（WAL）按**字节**切行（CR-31）：`\n` 分隔、去行尾 `\r`、跳过空白行。
///
/// 每行单独 `from_utf8`：失败的行给 `None`（调用方按坏行处理），不影响其它行。
/// 进程在 append 中途被杀时 WAL 可能截在多字节字符中间，整文件 `read_to_string`
/// 会因此报错、把整个存储打成「读失败」。
#[must_use]
pub fn split_jsonl_lines(bytes: &[u8]) -> Vec<Option<&str>> {
    bytes
        .split(|b| *b == b'\n')
        .map(|raw| raw.strip_suffix(b"\r").unwrap_or(raw))
        .filter(|raw| !raw.iter().all(u8::is_ascii_whitespace))
        .map(|raw| std::str::from_utf8(raw).ok())
        .collect()
}

/// 文件不存在（首次使用）；其它 I/O（EACCES / EIO / EISDIR）必须当读失败，
/// 不能当成空库（TS `isNotFoundError`）。
#[must_use]
pub fn is_not_found_error(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
}

/// 临时文件名解析：`.<baseName>.<pid>.<8 位十六进制>.tmp`（TS `TEMP_FILE_RE`）。
fn parse_temp_name(name: &str) -> Option<(&str, u32)> {
    let rest = name.strip_prefix('.')?;
    let rest = rest.strip_suffix(".tmp")?;
    // 从右往左切两段：hex、pid，剩下的是 baseName（baseName 本身可以含点）。
    let (rest, hex) = rest.rsplit_once('.')?;
    if hex.len() != 8
        || !hex
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return None;
    }
    let (base, pid) = rest.rsplit_once('.')?;
    if base.is_empty() || pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((base, pid.parse().ok()?))
}

/// [`cleanup_stale_temp_files`] 的筛选口径（TS 的同名 opts）。
#[derive(Debug, Clone, Default)]
pub struct StaleTempOptions<'a> {
    /// 只清同名目标的残留（各存储各扫自己的文件）；`None` = 该目录下全部。
    pub base_name: Option<&'a str>,
    /// 当前时刻（epoch ms）；`None` = 系统时钟。
    pub now_ms: Option<i64>,
    /// 本进程 pid；`None` = 真实 pid。本进程写的临时文件永不删。
    pub pid: Option<u32>,
}

/// 启动期清理原子写残留的 `.<name>.<pid>.<hex>.tmp`（TS `cleanupStaleTempFiles`）。
///
/// 只删「不是本进程写的、且年龄超过 [`STALE_TEMP_MAX_AGE_MS`]」的文件。返回删除的文件名。
#[must_use]
pub fn cleanup_stale_temp_files(dir: &Path, opts: &StaleTempOptions<'_>) -> Vec<String> {
    let mut removed = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return removed;
    };
    let now = opts.now_ms.unwrap_or_else(crate::clock::system_now_ms);
    let self_pid = opts.pid.unwrap_or_else(std::process::id);
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some((base, pid)) = parse_temp_name(name) else {
            continue;
        };
        if opts.base_name.is_some_and(|want| want != base) {
            continue;
        }
        if pid == self_pid {
            continue;
        }
        let full = dir.join(name);
        let Ok(meta) = fs::metadata(&full) else {
            continue;
        };
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis() as i64);
        if now - mtime_ms < STALE_TEMP_MAX_AGE_MS {
            continue;
        }
        if remove_file_logged(&full, "[atomic] 清理过期临时文件") {
            removed.push(name.to_string());
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn indent_one_matches_json_stringify() {
        // JSON.stringify([{a:1}], null, 1) === "[\n {\n  \"a\": 1\n }\n]"
        let bytes = to_json_bytes(&json!([{ "a": 1 }]), Some(1)).expect("序列化");
        assert_eq!(String::from_utf8_lossy(&bytes), "[\n {\n  \"a\": 1\n }\n]");
        // 空数组与空对象不换行，同 JSON.stringify
        let bytes = to_json_bytes(&json!({ "a": [], "b": {} }), Some(1)).expect("序列化");
        assert_eq!(
            String::from_utf8_lossy(&bytes),
            "{\n \"a\": [],\n \"b\": {}\n}"
        );
    }

    /// 只有真删掉才返回 `true`：不存在算无事可做；删不掉（这里拿目录当文件删）只记日志、不算删掉。
    #[test]
    fn remove_file_logged_counts_only_real_removals() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("x.tmp");
        fs::write(&file, b"x").expect("写");
        assert!(remove_file_logged(&file, "[test] 删除临时文件"));
        assert!(!file.exists());
        assert!(!remove_file_logged(&file, "[test] 删除临时文件"));
        assert!(!remove_file_logged(dir.path(), "[test] 删除目录"));
        assert!(dir.path().is_dir());
    }

    /// B4-12：重试之间按 10 / 40 / 160 ms 退避（旧实现连续重试不 sleep，杀软占用 10–100 ms
    /// 就足以让 4 连试全部落空）；不值得重试的错误立即返回。
    #[test]
    fn retry_backs_off_between_attempts() {
        let mut slept = Vec::new();
        let mut calls = 0;
        let out = retry_with_backoff(
            4,
            |e| e.kind() == io::ErrorKind::PermissionDenied,
            |d| slept.push(d.as_millis()),
            || {
                calls += 1;
                if calls < 4 {
                    Err(io::Error::from(io::ErrorKind::PermissionDenied))
                } else {
                    Ok(calls)
                }
            },
        );
        assert_eq!(out.expect("第 4 次成功"), 4);
        assert_eq!(slept, vec![10, 40, 160]);
        let mut slept = Vec::new();
        let out: Result<(), _> = retry_with_backoff(
            4,
            |e| e.kind() == io::ErrorKind::PermissionDenied,
            |d| slept.push(d.as_millis()),
            || Err(io::Error::from(io::ErrorKind::NotFound)),
        );
        assert!(out.is_err());
        assert!(slept.is_empty(), "不值得重试的错误不退避");
    }

    #[test]
    fn temp_name_round_trip() {
        let path = temp_path(Path::new("/tmp/x/matches.json")).expect("临时名");
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .expect("临时文件名");
        let (base, pid) = parse_temp_name(name).expect("可解析");
        assert_eq!(base, "matches.json");
        assert_eq!(pid, std::process::id());
    }

    #[test]
    fn temp_name_rejects_foreign_files() {
        assert!(parse_temp_name("matches.json").is_none());
        assert!(parse_temp_name(".matches.json.123.XYZ.tmp").is_none());
        assert!(parse_temp_name(".matches.json.abc.0011aabb.tmp").is_none());
    }

    #[test]
    fn atomic_write_replaces_target() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("a.json");
        write_file_atomic(&file, b"old", AtomicWriteOptions::durable()).expect("首写");
        write_file_atomic(&file, b"new", AtomicWriteOptions::fast()).expect("覆盖");
        assert_eq!(std::fs::read_to_string(&file).expect("读回"), "new");
        // 不留临时文件
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .expect("列目录")
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "残留临时文件：{leftovers:?}");
    }

    /// TD-E-130：「不支持刷盘」的错误码按平台各一份；真正的 IO 错误（含拒绝访问）不当成功。
    #[test]
    fn only_unsupported_fsync_errors_are_tolerated() {
        let code = io::Error::from_raw_os_error;
        #[cfg(windows)]
        {
            assert!(fsync_unsupported(&code(1)), "ERROR_INVALID_FUNCTION");
            assert!(fsync_unsupported(&code(50)), "ERROR_NOT_SUPPORTED");
            assert!(!fsync_unsupported(&code(5)), "ERROR_ACCESS_DENIED");
            assert!(!fsync_unsupported(&code(112)), "ERROR_DISK_FULL");
        }
        #[cfg(unix)]
        {
            assert!(fsync_unsupported(&code(22)), "EINVAL");
            assert!(!fsync_unsupported(&code(5)), "EIO");
            assert!(!fsync_unsupported(&code(13)), "EACCES");
            assert!(!fsync_unsupported(&code(28)), "ENOSPC");
        }
    }

    /// TD-E-130：FlushFileBuffers 要写权限——只读句柄必然失败（`ERROR_ACCESS_DENIED`，以前被当成功吞掉，
    /// 改名后的刷盘从没生效）；改名后的刷盘用写句柄，确实成功。
    #[cfg(windows)]
    #[test]
    fn rename_sync_needs_a_write_handle_on_windows() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("a.json");
        write_file_atomic(&file, b"x", AtomicWriteOptions::durable()).expect("写");
        let denied = fs::File::open(&file)
            .expect("只读打开")
            .sync_all()
            .expect_err("只读句柄刷不了");
        assert_eq!(denied.raw_os_error(), Some(5));
        assert!(!fsync_unsupported(&denied));
        sync_rename(&file).expect("写句柄刷得了");
    }

    /// TD-E-130：Unix 上改名后刷父目录。
    #[cfg(unix)]
    #[test]
    fn rename_sync_flushes_the_parent_dir_on_unix() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("a.json");
        write_file_atomic(&file, b"x", AtomicWriteOptions::durable()).expect("写");
        sync_rename(&file).expect("目录可刷");
    }

    #[test]
    fn cleanup_skips_own_pid_and_fresh_files() {
        let dir = tempfile::tempdir().expect("临时目录");
        let own = dir
            .path()
            .join(format!(".a.json.{}.00112233.tmp", std::process::id()));
        let other = dir.path().join(".a.json.999999.00112233.tmp");
        std::fs::write(&own, b"x").expect("写");
        std::fs::write(&other, b"x").expect("写");
        // 现在时刻 = 文件 mtime：两者都不够旧
        let fresh = cleanup_stale_temp_files(
            dir.path(),
            &StaleTempOptions {
                base_name: Some("a.json"),
                now_ms: Some(0),
                pid: None,
            },
        );
        assert!(fresh.is_empty());
        // 把「现在」推到很久以后：只有别的进程那份该删
        let stale = cleanup_stale_temp_files(
            dir.path(),
            &StaleTempOptions {
                base_name: Some("a.json"),
                now_ms: Some(crate::clock::system_now_ms() + STALE_TEMP_MAX_AGE_MS * 10),
                pid: None,
            },
        );
        assert_eq!(stale.len(), 1);
        assert!(own.exists());
        assert!(!other.exists());
    }
}
