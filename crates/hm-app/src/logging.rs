//! 滚动文件日志与脱敏（`src/main/logFile.ts` 的 Rust 对位）。
//!
//! # TS → Rust 对应
//!
//! | TS (`logFile.ts`) | Rust |
//! | --- | --- |
//! | `rotatedLogName` | [`rotated_log_name`] |
//! | `rotationPlan` | [`rotation_plan`] |
//! | `redactLogText` | [`redact_log_text`] |
//! | `formatLogLine` | [`format_log_line`] |
//! | `formatLogArgs` | [`format_log_body`]（Rust 侧没有可变参数，入口是已格式化的一行） |
//! | `RollingFileLogger` | [`RollingFileLogger`] |
//! | `installConsoleFileLogger` | [`init_tracing`]（`tracing` 的 `MakeWriter` 而非劫持 console） |
//! | `LOG_MAX_WRITE_ERRORS` | [`LOG_MAX_WRITE_ERRORS`] |
//!
//! 口径与 TS 完全一致：单文件 2 MB × 5 份、写失败连续 5 次即停写、落盘前脱敏。
//! 与 TS 的差别只有一处并且是刻意的：TS 为了「崩溃时不丢最后几行」做了 300 ms 批量 +
//! `appendFileSync`；Rust 这里每条直接 append（`std::fs::OpenOptions::append`
//! 本来就是一次 write(2)，没有 Node 那层 JS↔C++ 往返），省掉批量队列也就没有
//! 「在途缓冲」可丢。

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// userData 下的日志子目录（TS `LOG_DIR_NAME`）。
pub const LOG_DIR_NAME: &str = "logs";
/// 日志文件名（TS `LOG_FILE_NAME`）。
pub const LOG_FILE_NAME: &str = "hearthmate.log";
/// 单文件上限：2 MB × 5 份 = 10 MB 封顶。
pub const LOG_MAX_BYTES: u64 = 2 * 1024 * 1024;
/// 保留份数。
pub const LOG_KEEP_FILES: usize = 5;
/// 单条日志上限，超长截断（TS `LOG_MAX_ENTRY`）。
pub const LOG_MAX_ENTRY: usize = 8192;
/// 连续写失败达到此数即停写（磁盘满 / 无权限）。
pub const LOG_MAX_WRITE_ERRORS: u32 = 5;

/// 日志级别，与 TS `LogLevel` 同集合。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Log,
    Info,
    Warn,
    Error,
    Debug,
}

impl LogLevel {
    #[must_use]
    pub fn as_upper(self) -> &'static str {
        match self {
            LogLevel::Log => "LOG",
            LogLevel::Info => "INFO",
            LogLevel::Warn => "WARN",
            LogLevel::Error => "ERROR",
            LogLevel::Debug => "DEBUG",
        }
    }
}

/// 轮转后的文件名：`hearthmate.log` → `hearthmate.1.log`（TS `rotatedLogName`）。
#[must_use]
pub fn rotated_log_name(file_name: &str, index: usize) -> String {
    match file_name.rfind('.') {
        // 与 node `path.extname` 同口径：前导点的隐藏文件没有扩展名
        Some(dot) if dot > 0 => format!("{}.{index}{}", &file_name[..dot], &file_name[dot..]),
        _ => format!("{file_name}.{index}"),
    }
}

/// 轮转计划（TS `rotationPlan`）：先丢最老的一份，再把 n → n+1 逐个后移，当前文件变 `.1`。
#[must_use]
pub fn rotation_plan(file_name: &str, keep: usize) -> RotationPlan {
    let k = keep.max(1);
    let mut renames = Vec::with_capacity(k);
    for i in (1..k).rev() {
        renames.push((
            rotated_log_name(file_name, i),
            rotated_log_name(file_name, i + 1),
        ));
    }
    renames.push((file_name.to_string(), rotated_log_name(file_name, 1)));
    RotationPlan {
        drop: rotated_log_name(file_name, k),
        renames,
    }
}

/// [`rotation_plan`] 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RotationPlan {
    /// 要删掉的最老一份
    pub drop: String,
    /// 从旧到新的重命名序列
    pub renames: Vec<(String, String)>,
}

/// 落盘前脱敏（TS `redactLogText`）：http-overlay token、safeStorage 密文、Twitch OAuth。
///
/// 诊断包是要发给别人的，这三类必须在写盘那一刻就抹掉。用手写扫描而不是 `regex`：
/// 这个函数在每一条日志上跑，不该为三条固定模式去过一遍正则引擎。
#[must_use]
pub fn redact_log_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if let Some(len) = match_prefix_ci(text, i, "safeStorage:v1:") {
            out.push_str("safeStorage:v1:***");
            i += len + span(bytes, i + len, is_b64_byte);
            continue;
        }
        if let Some(len) = match_prefix_ci(text, i, "oauth:") {
            let n = span(bytes, i + len, |b| b.is_ascii_alphanumeric());
            if n > 0 {
                out.push_str("oauth:***");
                i += len + n;
                continue;
            }
        }
        // `[?&]token=` → 值整段换成 ***
        if (bytes[i] == b'?' || bytes[i] == b'&')
            && match_prefix_ci(text, i + 1, "token=").is_some()
        {
            out.push(bytes[i] as char);
            out.push_str("token=***");
            i += 1 + "token=".len() + span(bytes, i + 1 + "token=".len(), is_token_value_byte);
            continue;
        }
        // 非 ASCII 起始字节：整个 UTF-8 序列一起搬，别把字符切碎
        let step = utf8_len(bytes[i]);
        out.push_str(&text[i..(i + step).min(text.len())]);
        i += step;
    }
    out
}

fn utf8_len(b: u8) -> usize {
    match b {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        _ => 4,
    }
}

fn match_prefix_ci(text: &str, at: usize, needle: &str) -> Option<usize> {
    let end = at + needle.len();
    if end > text.len() || !text.is_char_boundary(at) || !text.is_char_boundary(end) {
        return None;
    }
    text[at..end]
        .eq_ignore_ascii_case(needle)
        .then_some(needle.len())
}

fn span(bytes: &[u8], from: usize, pred: fn(u8) -> bool) -> usize {
    let mut n = 0usize;
    while from + n < bytes.len() && pred(bytes[from + n]) {
        n += 1;
    }
    n
}

fn is_b64_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'='
}

/// `[?&]token=` 的值：到下一个 `&`、`#`、空白或引号为止（与 TS 的 `[^&\s"']+` 同集合）。
fn is_token_value_byte(b: u8) -> bool {
    !matches!(b, b'&' | b'#' | b'"' | b'\'') && !b.is_ascii_whitespace()
}

/// 单条正文：截断 + 脱敏（TS `formatLogArgs` 的后半段）。
#[must_use]
pub fn format_log_body(raw: &str, max_entry: usize) -> String {
    let redacted = redact_log_text(raw);
    if redacted.chars().count() <= max_entry {
        return redacted;
    }
    let cut: String = redacted.chars().take(max_entry).collect();
    format!("{cut}…[truncated]")
}

/// 一行日志（TS `formatLogLine`）。
#[must_use]
pub fn format_log_line(level: LogLevel, ts_iso: &str, body: &str) -> String {
    format!("{ts_iso} [{}] {body}\n", level.as_upper())
}

/// epoch 毫秒 → `2026-09-19T08:07:06.005Z`（与 TS `new Date(ms).toISOString()` 逐字符一致）。
///
/// 自己算而不是引第三方时间库：日志时间戳只要 UTC 这一种格式，
/// Howard Hinnant 的 `civil_from_days` 就够，还能直接单测。
#[must_use]
pub fn iso_ms(epoch_ms: i64) -> String {
    let days = epoch_ms.div_euclid(86_400_000);
    let rem = epoch_ms.rem_euclid(86_400_000);
    let (y, m, d) = civil_from_days(days);
    let ms = rem % 1000;
    let secs = rem / 1000;
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        secs / 3600,
        (secs / 60) % 60,
        secs % 60
    )
}

/// 1970-01-01 起的天数 → (年, 月, 日)（Hinnant `civil_from_days`）。
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 当前 epoch 毫秒。系统时钟早于 1970 时返回 0（不 panic）。
#[must_use]
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// 按大小轮转的文件 appender（TS `RollingFileLogger`）。
///
/// 任何 I/O 失败只计数，绝不抛回调用方——日志落盘不能反过来打断业务。
#[derive(Debug)]
pub struct RollingFileLogger {
    dir: PathBuf,
    file_name: String,
    max_bytes: u64,
    keep: usize,
    max_entry: usize,
    size: u64,
    write_errors: u32,
    closed: bool,
    last_error: Option<String>,
}

impl RollingFileLogger {
    /// 打开（或准备）目录下的滚动日志。目录建不出来时 `size` 保持 0，首次写再试。
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self::with_options(dir, LOG_FILE_NAME, LOG_MAX_BYTES, LOG_KEEP_FILES)
    }

    /// 参数化版本，供测试用小阈值驱动轮转。
    #[must_use]
    pub fn with_options(
        dir: impl Into<PathBuf>,
        file_name: &str,
        max_bytes: u64,
        keep: usize,
    ) -> Self {
        let dir = dir.into();
        let _ = fs::create_dir_all(&dir);
        let size = fs::metadata(dir.join(file_name)).map_or(0, |m| m.len());
        RollingFileLogger {
            dir,
            file_name: file_name.to_string(),
            max_bytes: max_bytes.max(1024),
            keep: keep.max(1),
            max_entry: LOG_MAX_ENTRY,
            size,
            write_errors: 0,
            closed: false,
            last_error: None,
        }
    }

    /// 当前日志文件的绝对路径。
    #[must_use]
    pub fn file(&self) -> PathBuf {
        self.dir.join(&self.file_name)
    }

    /// 日志目录。
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// 最近一次写盘失败原因；正常时 `None`（状态页可据此提示日志不可用）。
    #[must_use]
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// 连续失败已达上限，appender 已停写。
    #[must_use]
    pub fn stopped(&self) -> bool {
        self.write_errors >= LOG_MAX_WRITE_ERRORS
    }

    /// 写一条（自带时间戳、级别、脱敏与截断）。
    pub fn write(&mut self, level: LogLevel, body: &str) {
        let line = format_log_line(
            level,
            &iso_ms(now_ms()),
            &format_log_body(body, self.max_entry),
        );
        self.append(line.as_bytes());
    }

    /// 写已经成行的原始字节（`tracing` 的 fmt 层走这条）。仍然过脱敏与截断。
    pub fn append_formatted(&mut self, raw: &[u8]) {
        let text = String::from_utf8_lossy(raw);
        let trimmed = text.trim_end_matches(['\n', '\r']);
        if trimmed.is_empty() {
            return;
        }
        let mut line = format_log_body(trimmed, self.max_entry);
        line.push('\n');
        self.append(line.as_bytes());
    }

    fn append(&mut self, bytes: &[u8]) {
        if self.closed || self.stopped() {
            return;
        }
        if self.size > 0 && self.size + bytes.len() as u64 > self.max_bytes {
            self.rotate();
        }
        match self.try_append(bytes) {
            Ok(()) => {
                self.size += bytes.len() as u64;
                self.write_errors = 0;
                self.last_error = None;
            }
            Err(e) => {
                self.write_errors += 1;
                self.last_error = Some(e.to_string());
            }
        }
    }

    fn try_append(&self, bytes: &[u8]) -> std::io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.file())?;
        f.write_all(bytes)
    }

    fn rotate(&mut self) {
        let plan = rotation_plan(&self.file_name, self.keep);
        // 删不掉就让它被后续 rename 覆盖
        let _ = fs::remove_file(self.dir.join(&plan.drop));
        for (from, to) in &plan.renames {
            // 缺文件是正常的（还没轮转够份数）
            let _ = fs::rename(self.dir.join(from), self.dir.join(to));
        }
        self.size = 0;
    }

    /// 关闭（此后 [`Self::write`] 静默丢弃）。
    pub fn close(&mut self) {
        self.closed = true;
    }

    /// 当前目录里属于本 appender 的文件（新→旧），诊断包据此收集（TS `files()`）。
    #[must_use]
    pub fn files(&self) -> Vec<String> {
        let mut names = vec![self.file_name.clone()];
        for i in 1..=self.keep {
            names.push(rotated_log_name(&self.file_name, i));
        }
        names
            .into_iter()
            .filter(|n| self.dir.join(n).is_file())
            .collect()
    }
}

/// 进程内共享的 appender 句柄。
pub type LogHandle = Arc<Mutex<RollingFileLogger>>;

/// `tracing` 的 `MakeWriter`：每条事件建一个 [`LineWriter`]，Drop 时整行进 appender。
#[derive(Debug, Clone)]
pub struct FileMakeWriter(LogHandle);

/// 单条事件的缓冲。`fmt` 层会对同一条事件调用多次 `write`，Drop 时才成行。
#[derive(Debug)]
pub struct LineWriter {
    handle: LogHandle,
    buf: Vec<u8>,
}

impl std::io::Write for LineWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for LineWriter {
    fn drop(&mut self) {
        if self.buf.is_empty() {
            return;
        }
        // 毒化的锁不该让一条日志把进程带走：拿不到锁就放弃这一行。
        if let Ok(mut lg) = self.handle.lock() {
            lg.append_formatted(&self.buf);
        }
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for FileMakeWriter {
    type Writer = LineWriter;

    fn make_writer(&'a self) -> Self::Writer {
        LineWriter {
            handle: Arc::clone(&self.0),
            buf: Vec::new(),
        }
    }
}

/// 装好 `tracing`：stderr（开发档可见）+ 滚动文件。
///
/// `dir` 为 `None`（取不到 userData）时只有 stderr，不失败、不 panic——
/// 日志目录建不出来不该让应用起不来。返回文件 appender 句柄供诊断包与状态页使用。
///
/// 重复调用是空操作（全局 subscriber 只能设一次），返回 `None`。
pub fn init_tracing(dir: Option<PathBuf>) -> Option<LogHandle> {
    use tracing_subscriber::layer::SubscriberExt as _;
    use tracing_subscriber::util::SubscriberInitExt as _;
    use tracing_subscriber::EnvFilter;

    let filter =
        EnvFilter::try_from_env("HEARTHMATE_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let stderr = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(std::io::stderr);

    let Some(dir) = dir else {
        let _ = tracing_subscriber::registry()
            .with(filter)
            .with(stderr)
            .try_init();
        return None;
    };
    let handle: LogHandle = Arc::new(Mutex::new(RollingFileLogger::new(dir)));
    let file = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(FileMakeWriter(Arc::clone(&handle)));
    if tracing_subscriber::registry()
        .with(filter)
        .with(stderr)
        .with(file)
        .try_init()
        .is_err()
    {
        return None;
    }
    Some(handle)
}

/// 崩溃兜底（TS `main.ts` 的 `uncaughtException` / `unhandledRejection` 续命分支）：
/// panic 落盘后**不**中止进程——Electron 版是抓住异常继续跑的，而 `panic = "unwind"`
/// 下单条 Tauri 命令 panic 只该废掉那条命令。
pub fn install_panic_hook(handle: Option<LogHandle>) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map_or_else(|| "<unknown>".to_string(), std::string::ToString::to_string);
        let payload = panic_payload_text(info.payload());
        let body = format!("[panic] {location}: {payload}");
        if let Some(h) = handle.as_ref() {
            if let Ok(mut lg) = h.lock() {
                lg.write(LogLevel::Error, &body);
            }
        }
        previous(info);
    }));
}

fn panic_payload_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&'static str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "<non-string panic payload>".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        civil_from_days, format_log_body, format_log_line, iso_ms, redact_log_text,
        rotated_log_name, rotation_plan, LogLevel, RollingFileLogger,
    };

    #[test]
    fn rotated_names_match_ts() {
        assert_eq!(rotated_log_name("hearthmate.log", 1), "hearthmate.1.log");
        assert_eq!(rotated_log_name("hearthmate.log", 5), "hearthmate.5.log");
        // 无扩展名 / 前导点：node path.extname 都返回空串
        assert_eq!(rotated_log_name("hearthmate", 2), "hearthmate.2");
        assert_eq!(rotated_log_name(".hidden", 1), ".hidden.1");
    }

    #[test]
    fn rotation_plan_drops_oldest_then_shifts() {
        let plan = rotation_plan("a.log", 3);
        assert_eq!(plan.drop, "a.3.log");
        assert_eq!(
            plan.renames,
            vec![
                ("a.2.log".to_string(), "a.3.log".to_string()),
                ("a.1.log".to_string(), "a.2.log".to_string()),
                ("a.log".to_string(), "a.1.log".to_string()),
            ]
        );
        // keep=1：只把当前文件挪成 .1，同时它也是要丢的那一份
        let one = rotation_plan("a.log", 1);
        assert_eq!(one.drop, "a.1.log");
        assert_eq!(one.renames.len(), 1);
    }

    #[test]
    fn redaction_covers_three_shapes() {
        assert_eq!(
            redact_log_text("cfg safeStorage:v1:AAbb+/== rest"),
            "cfg safeStorage:v1:*** rest"
        );
        assert_eq!(redact_log_text("oauth:abc123XYZ end"), "oauth:*** end");
        assert_eq!(
            redact_log_text("http://127.0.0.1:9666/?token=deadbeef&x=1"),
            "http://127.0.0.1:9666/?token=***&x=1"
        );
        assert_eq!(
            redact_log_text("a&token=zz\"q"),
            "a&token=***\"q",
            "token 值到引号为止"
        );
        // 不匹配的文本原样通过，多字节字符不被切碎
        assert_eq!(redact_log_text("没有密钥的中文行"), "没有密钥的中文行");
        // `oauth:` 后面没有值时不动（TS 的 `[A-Za-z0-9]+` 要求至少一个字符）
        assert_eq!(redact_log_text("oauth: "), "oauth: ");
    }

    #[test]
    fn body_is_truncated_after_redaction() {
        let long = "x".repeat(20);
        assert_eq!(format_log_body(&long, 8), "xxxxxxxx…[truncated]");
        assert_eq!(format_log_body("short", 8), "short");
    }

    #[test]
    fn line_format_matches_ts() {
        assert_eq!(
            format_log_line(LogLevel::Warn, "2026-09-19T00:00:00.000Z", "hi"),
            "2026-09-19T00:00:00.000Z [WARN] hi\n"
        );
    }

    #[test]
    fn iso_matches_js_to_iso_string() {
        assert_eq!(iso_ms(0), "1970-01-01T00:00:00.000Z");
        // new Date(1758240000000).toISOString() === '2025-09-19T00:00:00.000Z'
        assert_eq!(iso_ms(1_758_240_000_000), "2025-09-19T00:00:00.000Z");
        assert_eq!(iso_ms(1_758_240_000_005), "2025-09-19T00:00:00.005Z");
        // 闰年 2 月末
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
    }

    #[test]
    fn rotation_keeps_five_files_and_caps_size() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut lg = RollingFileLogger::with_options(dir.path(), "t.log", 1024, 3);
        for i in 0..200 {
            lg.write(LogLevel::Info, &format!("line {i} {}", "y".repeat(40)));
        }
        let files = lg.files();
        assert!(files.contains(&"t.log".to_string()));
        assert!(files.len() <= 4, "当前文件 + keep 份，实得 {files:?}");
        for name in &files {
            let size = std::fs::metadata(dir.path().join(name))
                .expect("stat")
                .len();
            // 轮转按「写这条之前就会超」判定，所以最多超出最后一条的长度
            assert!(size <= 1024 + 256, "{name} 超出上限：{size}");
        }
        assert!(lg.last_error().is_none());
        assert!(!lg.stopped());
    }

    #[test]
    fn write_after_close_is_noop() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut lg = RollingFileLogger::with_options(dir.path(), "t.log", 4096, 2);
        lg.write(LogLevel::Info, "before");
        lg.close();
        lg.write(LogLevel::Info, "after");
        let text = std::fs::read_to_string(lg.file()).expect("读日志");
        assert!(text.contains("before"));
        assert!(!text.contains("after"));
    }
}
