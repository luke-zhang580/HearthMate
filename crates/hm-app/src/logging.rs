//! 滚动文件日志与脱敏（`archive/electron-ts:src/main/logFile.ts` 的 Rust 对位）。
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
//! `appendFileSync`；Rust 这里每条直接写进**常驻的追加句柄**（无用户态缓冲，一条一次
//! write(2)），省掉批量队列也就没有「在途缓冲」可丢。句柄只在首次写、轮转之后、写失败之后
//! 重开（IR2-H-15：旧实现每条 `create_dir_all` + open + write + close，注释却写「一次 write(2)」；
//! Windows 上杀软对每次 open / close 都要扫一遍）。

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
/// 同消息折叠窗口（EN-15）：窗口内同一条（去掉时间戳后逐字相同）只落首条，
/// 窗口过后（或被挤出、或关闭时）补一行「重复 N 次」。
pub const LOG_DEDUP_WINDOW_MS: i64 = 30_000;
/// 同时跟踪的不同消息数；满了先结算最老的一条。
pub const LOG_DEDUP_SLOTS: usize = 16;
/// 「重复 N 次」一行里带出的原文预览长度（字符）。
const LOG_DEDUP_PREVIEW_CHARS: usize = 160;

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

/// 落盘前脱敏（TS `redactLogText`）：http-overlay token、safeStorage 密文、Twitch OAuth、
/// URL 里的账号密码（E1-09），以及用户主目录前缀（EN-12，见 [`redact_home_paths`]；TS 版没有这一步）。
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
        // E1-09：`scheme://user:pass@host` → `scheme://***@host`（代理 / OBS 地址里的账号密码）；
        // 密码里含 `/`、`?`、`#`、`@` 时 userinfo 的边界按 `url_userinfo_at` 的三级判据定（IR-D-18 / -r1）
        if bytes[i] == b':' && text[i..].starts_with("://") {
            let auth = i + 3;
            let limit = auth + span(bytes, auth, is_url_token_byte);
            if let Some(at) = url_userinfo_at(text, auth, limit) {
                out.push_str("://***@");
                i = at + 1;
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
    // EN-12：最后把主目录前缀换成占位符（userData / hsPath / logsDir 等启动日志都经过这里）
    redact_home_paths(&out, process_homes())
}

/// 日志里一个 URL 记号可能包含的字节：遇到空白、控制字符、引号、尖括号、反斜杠就截止。
///
/// 不在 `/`、`?`、`#` 处截止（IR-D-18）：密码里可以有这三个字符，authority 的边界由
/// [`url_userinfo_at`] 在记号内部判断。
fn is_url_token_byte(b: u8) -> bool {
    !(b.is_ascii_whitespace()
        || b.is_ascii_control()
        || matches!(b, b'"' | b'\'' | b'<' | b'>' | b'\\' | b'`'))
}

/// URL 里 userinfo 结尾那个 `@` 的字节下标（E1-09 / IR-D-18）；没有 userinfo 返回 `None`。
///
/// `auth` 是 `://` 之后（或无 scheme 时整串开头）的下标，`limit` 是这个 URL 记号的边界
/// （设置值取第一个空白，日志取 [`is_url_token_byte`] 的截止处）。下面的 authority 指记号里
/// 第一个 `/`、`?`、`#` 之前的部分，「锚点」指记号内最后一个其后紧跟带显式端口的 `host:port`
/// 的 `@`（`…@h:1`、`…@[::1]:4455/…`）。三级判据（写入剥离、诊断包打码、日志脱敏三道共用）：
///
/// 1. authority 里有 `@` → 取其中最后一个（E1-09 原口径）。例外（IR-D-18-r1）：authority 里
///    `@` 之后不是 `host:port`、而锚点在 authority 之后——密码里的 `@` 出现在 `/?#` 之前
///    （`bob:p@ss#x@h:1`），延伸到锚点。authority 里已是完整的 `host:port` 时不延伸
///    （`u:pw@host:8080/a@b:1` 的路径里的 `@` 不是 userinfo）。
/// 2. authority 里没有 `@`、但它不可能是主机：用户名为空（`:p#ss@h:1`），或冒号后不是纯数字
///    端口（`bob:p#ss@h:1`）——密码里含 `/?#`（IR-D-18）。取锚点；没有锚点取记号内最后一个 `@`。
/// 3. authority 形如 `host:port` 或 `host` → 与 `host:8080/path?a=b@c`、`https://host/p@th` 同形，
///    只有存在锚点才算 userinfo（纯数字密码 `bob:1234/x@h:1`、只有用户名的 `tok#en@h:1`，
///    IR-D-18-r1）。`[` 开头的 IPv6 字面量主机不延伸（`[::1]:4455/x@y`）。
///
/// 取锚点而不是「最后一个 `@`」：userinfo 之后的路径 / 查询里还有 `@` 时（`bob:p/ss@h:1/p?q=a@b`），
/// 旧口径把查询里的 `a` 也算进密码、写入剥离把代理主机改成 `b`。
///
/// 有意放过的残留：第 3 级里没有锚点的形态，如 `http://bob:1234/x@h`（纯数字密码）、
/// `http://tok/en@h`（只有用户名）。它们与 E1-09 的保留用例 `http://proxy.lan:8080/path?a=b@c`、
/// `https://host/p@th` 逐字节同形（`名字:数字/…@名字`、`名字/…@名字`），只看记号本身的判据分不开；
/// 代理 / OBS 地址几乎都带端口，判据以「`@` 之后有没有显式端口」为界。
#[must_use]
pub fn url_userinfo_at(text: &str, auth: usize, limit: usize) -> Option<usize> {
    let token = text.get(auth..limit)?;
    let last_at = token.rfind('@')?;
    let authority_end = token.find(['/', '?', '#']).unwrap_or(token.len());
    let authority = &token[..authority_end];
    let anchor = token
        .rmatch_indices('@')
        .map(|(i, _)| i)
        .find(|&i| starts_with_host_port(&token[i + 1..]));
    if let Some(at) = authority.rfind('@') {
        let end = match anchor {
            Some(a) if a > at && !starts_with_host_port(&authority[at + 1..]) => a,
            _ => at,
        };
        return Some(auth + end);
    }
    if authority.starts_with('[') {
        return None; // IPv6 字面量主机：`@` 在路径 / 查询里
    }
    match authority.split_once(':') {
        Some((user, port))
            if user.is_empty() || port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) =>
        {
            Some(auth + anchor.unwrap_or(last_at))
        }
        _ => anchor.map(|a| auth + a),
    }
}

/// `s` 是否以带显式端口的 `host:port` 开头（IR-D-18-r1）：主机名（或 `[IPv6]`）、冒号、1–5 位
/// 数字，其后是结尾、非主机名字节（`/`、`?`、`#`、`,`、`)` 等），或句末的一个 `.`。
fn starts_with_host_port(s: &str) -> bool {
    let b = s.as_bytes();
    let host_len = if b.first() == Some(&b'[') {
        match b.iter().position(|&c| c == b']') {
            Some(i) => i + 1,
            None => return false,
        }
    } else {
        b.iter().take_while(|&&c| is_host_byte(c)).count()
    };
    if host_len == 0 || b.get(host_len) != Some(&b':') {
        return false;
    }
    let port = &b[host_len + 1..];
    let digits = port.iter().take_while(|c| c.is_ascii_digit()).count();
    if !(1..=5).contains(&digits) {
        return false;
    }
    match &port[digits..] {
        [] => true,
        [b'.', rest @ ..] => rest.first().is_none_or(|&c| !is_host_byte(c)),
        [c, ..] => !is_host_byte(*c),
    }
}

/// 主机名里可能出现的字节：字母数字、`-._~`、百分号编码，以及国际化域名的非 ASCII 字节。
fn is_host_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'%') || b >= 0x80
}

/// 用户主目录的占位符（EN-12）：诊断包与日志里不留 Windows 用户名 / Linux 登录名。
pub const HOME_PLACEHOLDER: &str = "<HOME>";

/// 一个主目录的几种书写形态：原样、`\`→`/`（file URL / 正斜杠 API）、`\`→`\\`
/// （`{:?}` 与 JSON 转义）。去掉尾随分隔符；根目录与盘符根（`/`、`C:\`）返回空——
/// 拿它当前缀会把整段日志里所有路径换掉。
#[must_use]
pub fn home_variants(home: &str) -> Vec<String> {
    let trimmed = home.trim().trim_end_matches(['\\', '/']);
    let rest = trimmed.trim_start_matches(['\\', '/']);
    let rest = match rest.as_bytes() {
        [d, b':', ..] if d.is_ascii_alphabetic() => &rest[2..],
        _ => rest,
    };
    if rest.trim_matches(['\\', '/']).is_empty() {
        return Vec::new();
    }
    let mut out = vec![trimmed.to_string()];
    if trimmed.contains('\\') {
        for v in [trimmed.replace('\\', "/"), trimmed.replace('\\', "\\\\")] {
            if !out.contains(&v) {
                out.push(v);
            }
        }
    }
    // 长的先试：`\\` 形态比单反斜杠形态长，先匹配才不会只吃掉半截
    out.sort_by_key(|v| std::cmp::Reverse(v.len()));
    out
}

/// 本进程的主目录前缀（`%USERPROFILE%`、`$HOME`），首次用到时读一次环境变量。
fn process_homes() -> &'static [String] {
    static HOMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    HOMES.get_or_init(|| {
        let mut out: Vec<String> = Vec::new();
        for key in ["USERPROFILE", "HOME"] {
            let Ok(v) = std::env::var(key) else { continue };
            for h in home_variants(&v) {
                if !out.contains(&h) {
                    out.push(h);
                }
            }
        }
        out.sort_by_key(|v| std::cmp::Reverse(v.len()));
        out
    })
}

/// 路径开头允许出现的前一个字节：行首、空白、引号、赋值 / 括号 / 分隔标点，以及 `/`
/// （`file:///C:/Users/…`）。前一个是字母数字时不算路径开头——`https://x.com/home/page`
/// 里的 `/home/` 是 URL 路径段，不是主目录。
///
/// 前一个字节 ≥ 0x80（非 ASCII 字符的尾字节）也算（IR-D-19）：本仓日志大量用全角 `：`、`（`
/// 紧贴路径（`切换会话目录：C:\Users\张三\…`），旧口径下这些路径的用户名原样带出。
fn path_start_ok(bytes: &[u8], at: usize) -> bool {
    at == 0
        || bytes[at - 1] >= 0x80
        || matches!(
            bytes[at - 1],
            b' ' | b'\t'
                | b'\n'
                | b'\r'
                | b'"'
                | b'\''
                | b'`'
                | b'='
                | b'('
                | b'['
                | b'{'
                | b'<'
                | b','
                | b';'
                | b':'
                | b'/'
        )
}

/// 前缀后面必须是路径边界：结尾、分隔符或非名字字符（`/home/me` 不能吃掉 `/home/meg`）。
fn path_boundary(bytes: &[u8], at: usize) -> bool {
    bytes.get(at).is_none_or(|b| {
        !(b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.') || *b >= 0x80)
    })
}

/// 分隔符：`/`、`\` 或转义后的 `\\`。
fn sep_len(bytes: &[u8], at: usize) -> Option<usize> {
    match bytes.get(at) {
        Some(b'/') => Some(1),
        Some(b'\\') => Some(if bytes.get(at + 1) == Some(&b'\\') {
            2
        } else {
            1
        }),
        _ => None,
    }
}

/// 用户名那一段：到下一个分隔符 / 引号 / 空白 / 闭括号为止（非 ASCII 用户名整段吃掉）。
fn user_segment_len(bytes: &[u8], from: usize) -> usize {
    let mut n = 0usize;
    while let Some(&b) = bytes.get(from + n) {
        if matches!(
            b,
            b'\\' | b'/' | b'"' | b'\'' | b'`' | b',' | b';' | b')' | b']' | b'}' | b'<' | b'>'
        ) || b.is_ascii_whitespace()
            || b.is_ascii_control()
        {
            break;
        }
        n += 1;
    }
    n
}

/// 不依赖环境变量的通用形态：`X:\Users\<名>`、`/home/<名>`、`/Users/<名>`。
/// 返回整段（含用户名、不含其后的分隔符）的字节数。
fn generic_user_dir_len(text: &str, at: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut j = at;
    if bytes.get(j).is_some_and(u8::is_ascii_alphabetic) && bytes.get(j + 1) == Some(&b':') {
        j += 2;
        j += sep_len(bytes, j)?;
        j += match_prefix_ci(text, j, "users")?;
    } else {
        if bytes.get(j) != Some(&b'/') {
            return None;
        }
        j += 1;
        j += match_prefix_ci(text, j, "home").or_else(|| match_prefix_ci(text, j, "users"))?;
    }
    j += sep_len(bytes, j)?;
    let seg = user_segment_len(bytes, j);
    (seg > 0).then_some(j + seg - at)
}

/// Windows 扩展长度路径前缀（IR-D-19）：`\\?\`、`\\?\UNC\` 及其 `{:?}` / JSON 转义形态
/// （`paths.rs` 的 canonicalize 产出的就是 `\\?\C:\Users\…`）。返回 `(前缀字节数, 是否 UNC)`；
/// 不是前缀返回 `(0, false)`。
fn device_prefix_len(text: &str, at: usize) -> (usize, bool) {
    for (prefix, unc) in [
        (r"\\\\?\\UNC\\", true),
        (r"\\?\UNC\", true),
        (r"\\\\?\\", false),
        (r"\\?\", false),
    ] {
        if match_prefix_ci(text, at, prefix).is_some() {
            return (prefix.len(), unc);
        }
    }
    (0, false)
}

/// 把主目录前缀换成 [`HOME_PLACEHOLDER`]（EN-12）。
///
/// 两种来源：`homes`（本进程的 `%USERPROFILE%` / `$HOME` 及其变体，覆盖改过位置的主目录）
/// 与通用的 `X:\Users\<名>` / `/home/<名>` / `/Users/<名>`（覆盖别的账户、别的机器的路径）。
/// 不在主目录下的绝对路径（如 `D:\Games\Hearthstone`）保留——安装目录是排查要看的。
///
/// IR-D-19：全角标点 / 汉字紧贴的路径（[`path_start_ok`]）与 `\\?\`、`\\?\UNC\` 前缀
/// （[`device_prefix_len`]，前缀原样保留）同样替换。
#[must_use]
pub fn redact_home_paths(text: &str, homes: &[String]) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if text.is_char_boundary(i) && path_start_ok(bytes, i) {
            let (lead, unc) = device_prefix_len(text, i);
            let at = i + lead;
            let env_hit = homes.iter().find_map(|h| {
                // `\\?\UNC\server\share\…` 对应的主目录写作 `\\server\share\…`：去掉开头的分隔符再比
                let h = if unc {
                    h.trim_start_matches(['\\', '/'])
                } else {
                    h.as_str()
                };
                if h.is_empty() {
                    return None;
                }
                match_prefix_ci(text, at, h).filter(|n| path_boundary(bytes, at + n))
            });
            let generic = || {
                if unc {
                    None
                } else {
                    generic_user_dir_len(text, at)
                }
            };
            if let Some(len) = env_hit.or_else(generic) {
                out.push_str(&text[i..at]);
                out.push_str(HOME_PLACEHOLDER);
                i = at + len;
                continue;
            }
        }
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
    let (y, m, d) = hm_core::util::civil_from_days(days);
    let ms = rem % 1000;
    let secs = rem / 1000;
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        secs / 3600,
        (secs / 60) % 60,
        secs % 60
    )
}

/// 当前 epoch 毫秒。系统时钟早于 1970 时返回 0（不 panic）。
#[must_use]
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// 折叠中的一条消息。
#[derive(Debug)]
struct RepeatSlot {
    /// 去掉时间戳后的整行（级别 + 正文）
    key: String,
    /// 首条落盘的时刻
    since_ms: i64,
    /// 窗口内被吞掉的次数
    suppressed: u64,
}

/// 折叠键：去掉行首时间戳（`tracing` fmt 层每行都不同），其余逐字比较。
fn dedup_key(line: &str) -> &str {
    if line.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        if let Some((_, rest)) = line.split_once(char::is_whitespace) {
            return rest.trim_start();
        }
    }
    line
}

/// 按大小轮转的文件 appender（TS `RollingFileLogger`）。
///
/// 任何 I/O 失败只计数，绝不抛回调用方——日志落盘不能反过来打断业务。
/// 同一条消息在 [`LOG_DEDUP_WINDOW_MS`] 内重复只落首条（EN-15，TS 版没有这一步）。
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
    /// 时钟（测试注入；生产是 [`now_ms`]）
    clock: fn() -> i64,
    /// 折叠中的消息（按首条时刻从旧到新）
    repeats: Vec<RepeatSlot>,
    /// 常驻的追加句柄（IR2-H-15）：首次写时打开；轮转 / 关闭 / 写失败时放掉，下次写再开。
    /// 不套 `BufWriter`：每条仍是一次落到内核的 write，崩溃不丢已写的行。
    out: Option<fs::File>,
    /// 打开日志文件的次数（IR2-H-15 回归：连续写不应反复打开）
    opens: u64,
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
            clock: now_ms,
            repeats: Vec::new(),
            out: None,
            opens: 0,
        }
    }

    /// 换时钟（测试用：驱动折叠窗口而不真等 30 秒）。
    #[must_use]
    pub fn with_clock(mut self, clock: fn() -> i64) -> Self {
        self.clock = clock;
        self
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

    /// 写一条（自带时间戳、级别、脱敏与截断；窗口内重复的折叠掉）。
    pub fn write(&mut self, level: LogLevel, body: &str) {
        self.write_capped(level, body, self.max_entry);
    }

    /// 同 [`Self::write`]，但单条上限由调用方给（panic 那一条带堆栈，见 [`PANIC_LOG_MAX_ENTRY`]）。
    pub fn write_capped(&mut self, level: LogLevel, body: &str, max_entry: usize) {
        let now = (self.clock)();
        let body = format_log_body(body, max_entry);
        let key = format!("[{}] {body}", level.as_upper());
        if !self.admit(&key, now) {
            return;
        }
        let line = format_log_line(level, &iso_ms(now), &body);
        self.append(line.as_bytes());
    }

    /// 写已经成行的原始字节（`tracing` 的 fmt 层走这条）。仍然过脱敏、截断与折叠。
    pub fn append_formatted(&mut self, raw: &[u8]) {
        let text = String::from_utf8_lossy(raw);
        let trimmed = text.trim_end_matches(['\n', '\r']);
        if trimmed.is_empty() {
            return;
        }
        let now = (self.clock)();
        let mut line = format_log_body(trimmed, self.max_entry);
        let key = dedup_key(&line).to_string();
        if !self.admit(&key, now) {
            return;
        }
        line.push('\n');
        self.append(line.as_bytes());
    }

    /// 折叠闸：先结算过期的槽位；同键在窗口内 → 计数并吞掉；否则占一个新槽位放行。
    fn admit(&mut self, key: &str, now: i64) -> bool {
        if self.closed || self.stopped() {
            return false;
        }
        self.settle_repeats(now, false);
        if let Some(slot) = self.repeats.iter_mut().find(|s| s.key == key) {
            slot.suppressed += 1;
            return false;
        }
        if self.repeats.len() >= LOG_DEDUP_SLOTS {
            let oldest = self.repeats.remove(0);
            self.write_repeat_summary(&oldest, now);
        }
        self.repeats.push(RepeatSlot {
            key: key.to_string(),
            since_ms: now,
            suppressed: 0,
        });
        true
    }

    /// 结算槽位：`all` 为真时全部结算（关闭时），否则只结算窗口已过的。
    fn settle_repeats(&mut self, now: i64, all: bool) {
        if self.repeats.is_empty() {
            return;
        }
        let (done, keep): (Vec<RepeatSlot>, Vec<RepeatSlot>) = std::mem::take(&mut self.repeats)
            .into_iter()
            .partition(|s| all || now - s.since_ms >= LOG_DEDUP_WINDOW_MS);
        self.repeats = keep;
        for slot in &done {
            self.write_repeat_summary(slot, now);
        }
    }

    /// 「重复 N 次」一行（有被吞掉的才写）。直接 append，不再过折叠闸。
    fn write_repeat_summary(&mut self, slot: &RepeatSlot, now: i64) {
        if slot.suppressed == 0 {
            return;
        }
        let preview: String = slot.key.chars().take(LOG_DEDUP_PREVIEW_CHARS).collect();
        let secs = (now - slot.since_ms).max(0) / 1000;
        let body = format!(
            "[log] 上一条重复 {} 次（{secs} 秒内已折叠）：{preview}",
            slot.suppressed
        );
        let line = format_log_line(LogLevel::Info, &iso_ms(now), &body);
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

    /// 写进常驻句柄；没有句柄（首次 / 轮转后 / 上次失败后）才建目录并打开（IR2-H-15）。
    /// 写失败时放掉句柄：文件被外部删掉 / 换盘之后下一条重新打开，而不是一直写进旧句柄。
    fn try_append(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if self.out.is_none() {
            fs::create_dir_all(&self.dir)?;
            let f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.file())?;
            self.opens += 1;
            self.out = Some(f);
        }
        let result = match self.out.as_mut() {
            Some(f) => f.write_all(bytes),
            None => Ok(()),
        };
        if result.is_err() {
            self.out = None;
        }
        result
    }

    /// 打开过几次日志文件（IR2-H-15：常驻句柄只在首次 / 轮转后 / 写失败后重开）。
    #[must_use]
    pub fn opens(&self) -> u64 {
        self.opens
    }

    fn rotate(&mut self) {
        // 先放句柄：Windows 上开着的文件改不了名
        self.out = None;
        let plan = rotation_plan(&self.file_name, self.keep);
        // 删不掉就让它被后续 rename 覆盖
        let _ = fs::remove_file(self.dir.join(&plan.drop));
        for (from, to) in &plan.renames {
            // 缺文件是正常的（还没轮转够份数）
            let _ = fs::rename(self.dir.join(from), self.dir.join(to));
        }
        self.size = 0;
    }

    /// 关闭（此后 [`Self::write`] 静默丢弃）。折叠中的计数先结算落盘。
    pub fn close(&mut self) {
        if !self.closed {
            let now = (self.clock)();
            self.settle_repeats(now, true);
        }
        self.closed = true;
        self.out = None;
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
        // 毒化的锁不该让一条日志把进程带走，也不该让此后每一行都丢掉（IR2-J-09：旧实现拿不到锁就
        // 放弃这一行，logger 锁一旦毒化，之后的 tracing 日志全部静默丢弃）：恢复并清掉毒化标记。
        // 与 `supervise::lock_recover` 同语义，就地内联：logging 是 L0 基础设施，不向上引用 supervise（WP-2C B10）
        let mut guard = self.handle.lock().unwrap_or_else(|poisoned| {
            self.handle.clear_poison();
            poisoned.into_inner()
        });
        guard.append_formatted(&self.buf);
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

/// 进程级一次性初始化：`tracing` + panic hook（EN-07）。
///
/// [`crate::run`] 在建 `tauri::Builder` 之前就调它（不依赖 `AppHandle`），于是插件初始化
/// panic、`Builder::build` 失败都能落盘；[`crate::app::boot`] 再调一次时直接拿回同一个
/// 句柄——`init_tracing` 本身不可重入（全局 subscriber 只能设一次，第二次返回 `None`）。
pub fn init_logging_once(dir: Option<PathBuf>) -> Option<LogHandle> {
    static GLOBAL: std::sync::OnceLock<Option<LogHandle>> = std::sync::OnceLock::new();
    GLOBAL
        .get_or_init(|| {
            let handle = init_tracing(dir);
            install_panic_hook(handle.clone());
            handle
        })
        .clone()
}

/// 崩溃兜底（TS `main.ts` 的 `uncaughtException` / `unhandledRejection` 续命分支）：
/// panic 落盘后**不**中止进程——Electron 版是抓住异常继续跑的，而 `panic = "unwind"`
/// 下单条 Tauri 命令 panic 只该废掉那条命令。
///
/// hook 本身只负责落盘；「不中止」靠各入口自己接住：命令线程（`ipc::blocking`）与常驻循环
/// （[`crate::supervise`]）本来隔离，事件循环主线程上的回调经 [`crate::supervise::guard_main`]
/// （IR2-J-10：此前主线程回调的 panic 会被 tao 攒到事件循环退出时 `resume_unwind`，进程退出）。
pub fn install_panic_hook(handle: Option<LogHandle>) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map_or_else(|| "<unknown>".to_string(), std::string::ToString::to_string);
        let payload = panic_payload_text(info.payload());
        if let Some(h) = handle.as_ref() {
            // C13：带上堆栈。只在有文件日志时才抓（stderr 那份由上一个 hook 按 RUST_BACKTRACE 决定）；
            // `force_capture` 不看环境变量，`{}` 是短格式、已跳过抓取本身那几帧。
            let backtrace = std::backtrace::Backtrace::force_capture().to_string();
            let body = panic_log_body(&location, &payload, &backtrace);
            let _ = log_panic_line(h, &body);
        }
        previous(info);
    }));
}

/// panic 日志里堆栈文本的上限（C13）。发布版保留 PDB（10-10 用户裁定）后每帧带函数名与
/// `at 文件:行`，一帧约 150–250 字节；28 KiB 约够 120 帧，panic 罕见，脱敏扫描多扫几十 KiB 无碍。
pub const PANIC_BACKTRACE_MAX_BYTES: usize = 28 * 1024;

/// panic 那一条的单条上限（普通条目是 [`LOG_MAX_ENTRY`]）：首行 + 堆栈（[`PANIC_BACKTRACE_MAX_BYTES`]）
/// + 截断标记都装得下。
pub const PANIC_LOG_MAX_ENTRY: usize = 32 * 1024;

/// panic 那一条的正文：首行 `[panic] 位置: 载荷`（`early_logging` 等处按它找），其后接堆栈。
/// 堆栈截到前 [`PANIC_BACKTRACE_MAX_BYTES`] 字节（落在字符边界上），截过的末尾标出来。
pub(crate) fn panic_log_body(location: &str, payload: &str, backtrace: &str) -> String {
    let head = format!("[panic] {location}: {payload}");
    let bt = backtrace.trim_end();
    if bt.is_empty() {
        return head;
    }
    if bt.len() <= PANIC_BACKTRACE_MAX_BYTES {
        return format!("{head}\nbacktrace:\n{bt}");
    }
    let mut end = PANIC_BACKTRACE_MAX_BYTES;
    while !bt.is_char_boundary(end) {
        end -= 1;
    }
    format!("{head}\nbacktrace:\n{}\n…[backtrace truncated]", &bt[..end])
}

/// panic 时取 logger 的重试次数与间隔：别的线程正在写一行时稍等，同线程持锁（panic 发生在
/// 写日志途中）时放弃——`lock()` 在那种情况下会自锁，整个进程卡死在 panic hook 里（EN-15）。
const PANIC_LOCK_ATTEMPTS: u32 = 20;
const PANIC_LOCK_BACKOFF: std::time::Duration = std::time::Duration::from_millis(2);

/// 把 panic 那一行写进日志；拿不到锁返回 `false`（stderr 那一份仍由上一个 hook 打出）。
pub fn log_panic_line(handle: &LogHandle, body: &str) -> bool {
    for attempt in 0..PANIC_LOCK_ATTEMPTS {
        match handle.try_lock() {
            Ok(mut lg) => {
                lg.write_capped(LogLevel::Error, body, PANIC_LOG_MAX_ENTRY);
                return true;
            }
            // 毒化：上一个持锁者已经 panic 退出，数据仍可用
            Err(std::sync::TryLockError::Poisoned(p)) => {
                p.into_inner()
                    .write_capped(LogLevel::Error, body, PANIC_LOG_MAX_ENTRY);
                return true;
            }
            Err(std::sync::TryLockError::WouldBlock) => {
                if attempt + 1 < PANIC_LOCK_ATTEMPTS {
                    std::thread::sleep(PANIC_LOCK_BACKOFF);
                }
            }
        }
    }
    false
}

pub(crate) fn panic_payload_text(payload: &(dyn std::any::Any + Send)) -> String {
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
        dedup_key, format_log_body, format_log_line, home_variants, iso_ms, log_panic_line,
        panic_log_body, redact_home_paths, redact_log_text, rotated_log_name, rotation_plan,
        LogLevel, RollingFileLogger, LOG_DEDUP_SLOTS, LOG_DEDUP_WINDOW_MS, LOG_MAX_ENTRY,
        PANIC_BACKTRACE_MAX_BYTES, PANIC_LOG_MAX_ENTRY,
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

    /// E1-09：URL 里的账号密码（`scheme://user:pass@host`）落盘前换成 `scheme://***@`；
    /// 不带 userinfo 的 URL、`file:///` 与邮箱样式的文本原样保留。
    #[test]
    fn redaction_masks_url_userinfo() {
        assert_eq!(
            redact_log_text("[net] proxy=http://alice:s3cr%40t@proxy.lan:8080/ ok"),
            "[net] proxy=http://***@proxy.lan:8080/ ok"
        );
        assert_eq!(
            redact_log_text(r#"{"obsUrl":"ws://bob:pw@127.0.0.1:4455"}"#),
            r#"{"obsUrl":"ws://***@127.0.0.1:4455"}"#
        );
        assert_eq!(
            redact_log_text("socks5://user@10.0.0.1:1080"),
            "socks5://***@10.0.0.1:1080"
        );
        for keep in [
            "http://proxy.lan:8080/path?a=b@c",
            "file:///C:/x/y.png",
            "mail me at a@b.com",
            "https://host/p@th",
        ] {
            assert_eq!(redact_log_text(keep), keep);
        }
    }

    /// IR-D-18：密码里含 `#`、`?`、`/` 时 userinfo 同样打码。旧实现按第一个 `/?#` 截 authority，
    /// 找不到 `@`，密码原样落进日志与诊断包。
    #[test]
    fn redaction_masks_userinfo_with_delimiters_in_password() {
        for (input, want) in [
            ("http://bob:p#ss@h:1", "http://***@h:1"),
            ("http://bob:p?ss@h:1", "http://***@h:1"),
            ("http://bob:pa/ss@h:1", "http://***@h:1"),
            (
                r#"{"proxyUrl":"http://bob:p#ss@proxy:8080"} next"#,
                r#"{"proxyUrl":"http://***@proxy:8080"} next"#,
            ),
        ] {
            assert_eq!(redact_log_text(input), want, "{input}");
        }
        // 端口后面的路径 / 查询里的 `@` 不是 userinfo：原样保留（与 E1-09 的保留用例同口径）
        for keep in [
            "http://proxy.lan:8080/path?a=b@c",
            "https://host/p@th",
            "ws://[::1]:4455/x@y",
        ] {
            assert_eq!(redact_log_text(keep), keep);
        }
    }

    /// IR-D-18-r1：r5 的两级判据还漏三种形态——纯数字密码后接 `/?#`、密码里的 `@` 在 `/?#`
    /// 之前、只有用户名（或用户名为空）。旧判据下第一、三种原样落盘，第二种只打掉一半
    /// （`http://***@ss#x@h:1`，密码尾段 `ss#x` 带出）。
    #[test]
    fn redaction_masks_userinfo_forms_missed_by_the_two_level_rule() {
        for (input, want) in [
            // 纯数字密码：最后一个 `@` 之后是带端口的 host:port
            ("http://bob:1234/x@h:1", "http://***@h:1"),
            // 密码里的 `@` 在 `/?#` 之前
            ("http://bob:p@ss#x@h:1", "http://***@h:1"),
            (
                r#"{"obsUrl":"ws://bob:p@ss#x@127.0.0.1:4455"}"#,
                r#"{"obsUrl":"ws://***@127.0.0.1:4455"}"#,
            ),
            // 只有用户名（令牌型代理）/ 用户名为空
            ("http://tok#en@h:1", "http://***@h:1"),
            (
                "proxy=http://tok/en@[::1]:8080, next",
                "proxy=http://***@[::1]:8080, next",
            ),
            ("http://:p#ss@h:1", "http://***@h:1"),
            // 句末标点不妨碍端口判定
            ("url http://bob:1234/x@h:1. end", "url http://***@h:1. end"),
            // userinfo 之后的路径 / 查询里还有 `@`：止于 `@host:port`，不吞到查询里的 `@`
            ("http://bob:p/ss@h:1/p?q=a@b", "http://***@h:1/p?q=a@b"),
            ("http://bob:1234/x@h:1/p?q=a@b", "http://***@h:1/p?q=a@b"),
            ("http://bob:p@ss#x@h:1/p?q=a@b", "http://***@h:1/p?q=a@b"),
        ] {
            assert_eq!(redact_log_text(input), want, "{input}");
        }
        // authority 里 `@` 之后已是完整的 host:port：路径里再出现 `@host:port` 也不延伸
        assert_eq!(
            redact_log_text("http://u:pw@host:8080/a@b:1"),
            "http://***@host:8080/a@b:1"
        );
        // E1-09 / IR-D-18 的保留用例不变。最后一个 `@` 之后不带端口时不延伸：`bob:1234/x@h`
        // 与 `proxy.lan:8080/path?a=b@c` 逐字节同形，判不出（见 `url_userinfo_at` 的注释）
        for keep in [
            "http://proxy.lan:8080/path?a=b@c",
            "https://host/p@th",
            "ws://[::1]:4455/x@y",
            "https://cdn.example/npm/@scope/pkg@1.0/x.js",
            "http://bob:1234/x@h",
        ] {
            assert_eq!(redact_log_text(keep), keep);
        }
    }

    /// IR-D-19：全角标点 / 汉字紧贴的路径与 `\\?\`、`\\?\UNC\` 前缀同样替换主目录。旧口径要求
    /// 路径前一个字节是 ASCII 空白 / 引号 / 少数标点，这几种形态下 Windows 用户名原样带出。
    #[test]
    fn home_redaction_covers_fullwidth_prefix_and_device_paths() {
        assert_eq!(
            redact_home_paths("（C:\\Users\\张三\\x）", &[]),
            "（<HOME>\\x）"
        );
        assert_eq!(redact_home_paths("：C:\\Users\\张三", &[]), "：<HOME>");
        assert_eq!(
            redact_home_paths("[watcher] 切换会话目录：C:\\Users\\张三\\Logs", &[]),
            "[watcher] 切换会话目录：<HOME>\\Logs"
        );
        assert_eq!(
            redact_home_paths("\\\\?\\C:\\Users\\张三\\x", &[]),
            "\\\\?\\<HOME>\\x"
        );
        // `{:?}` / JSON 转义形态
        assert_eq!(
            redact_home_paths(r#"path="\\\\?\\C:\\Users\\dave\\x""#, &[]),
            r#"path="\\\\?\\<HOME>\\x""#
        );
        // `\\?\UNC\server\share\…` 形态的漫游主目录
        let homes = home_variants(r"\\fileserver\profiles\eve");
        assert_eq!(
            redact_home_paths(r"a \\?\UNC\fileserver\profiles\eve\AppData b", &homes),
            r"a \\?\UNC\<HOME>\AppData b"
        );
        // 仍不误伤：URL 路径段与不在主目录下的安装目录
        assert_eq!(
            redact_home_paths("见 https://example.com/home/page", &[]),
            "见 https://example.com/home/page"
        );
        assert_eq!(
            redact_home_paths(r"安装目录：D:\Games\Hearthstone", &[]),
            r"安装目录：D:\Games\Hearthstone"
        );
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

    /// EN-12：用户主目录前缀换成 `<HOME>`，诊断包与日志里不留 Windows 用户名。
    #[test]
    fn redaction_replaces_user_home_with_placeholder() {
        // 通用形态：不依赖本机环境变量
        assert_eq!(
            redact_log_text(r"userData=C:\Users\alice\AppData\Roaming\HearthMate"),
            r"userData=<HOME>\AppData\Roaming\HearthMate"
        );
        assert_eq!(
            redact_log_text("logs /home/bob/.config/HearthMate/logs"),
            "logs <HOME>/.config/HearthMate/logs"
        );
        assert_eq!(
            redact_log_text("mac /Users/carol/Library"),
            "mac <HOME>/Library"
        );
        // Debug 格式（`{:?}`）里的双反斜杠同样认
        assert_eq!(
            redact_log_text(r#"path="C:\\Users\\dave\\x""#),
            r#"path="<HOME>\\x""#
        );
        // 不是路径开头的 `/home/` 不动（URL 路径段）
        assert_eq!(
            redact_log_text("https://example.com/home/page"),
            "https://example.com/home/page"
        );
        // 安装目录不在主目录下：保留（用户要给我们看的）
        assert_eq!(
            redact_log_text(r"hsPath D:\Games\Hearthstone"),
            r"hsPath D:\Games\Hearthstone"
        );
    }

    /// 环境变量给出的主目录（改过名的 `%USERPROFILE%` 等）按前缀整段替换，大小写不敏感、要求边界。
    #[test]
    fn redaction_replaces_env_home_prefix() {
        let homes = home_variants(r"E:\Profiles\eve");
        assert_eq!(
            redact_home_paths(r"a E:\profiles\EVE\AppData b", &homes),
            r"a <HOME>\AppData b"
        );
        assert_eq!(
            redact_home_paths("a E:/Profiles/eve/x", &homes),
            "a <HOME>/x"
        );
        // 前缀相同但不是同一个目录：不替换
        assert_eq!(
            redact_home_paths(r"E:\Profiles\evelyn\x", &homes),
            r"E:\Profiles\evelyn\x"
        );
        // 过短 / 根目录不作为主目录，免得整段日志被替换
        assert!(home_variants("/").is_empty());
        assert!(home_variants("").is_empty());
        assert!(home_variants(r"C:\").is_empty());
    }

    /// 启动日志那一行（`app::boot` 的 `[boot] … 启动（userData=…）`）落盘时已是占位符；
    /// 非 ASCII 用户名整段吃掉。
    #[test]
    fn boot_line_is_written_with_home_placeholder() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut lg = RollingFileLogger::with_options(dir.path(), "t.log", 4096, 2);
        let line = format!(
            "2026-09-22T00:00:00.000000Z  INFO hm_app::app: [boot] HearthMate {} 启动（userData={}）\n",
            "0.9.0", r"C:\Users\张三\AppData\Roaming\HearthMate"
        );
        lg.append_formatted(line.as_bytes());
        let text = std::fs::read_to_string(lg.file()).expect("读日志");
        assert!(!text.contains("张三"), "{text}");
        assert!(
            text.contains(r"userData=<HOME>\AppData\Roaming\HearthMate）"),
            "{text}"
        );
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
        assert_eq!(hm_core::util::civil_from_days(19_782), (2024, 2, 29));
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

    /// EN-15：同一条日志在折叠窗口内重复只落首条（穿透失败每 16 ms 一条 warn 曾在半小时内刷满 10 MB）。
    #[test]
    fn repeated_line_is_written_once_within_window() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut lg = RollingFileLogger::with_options(dir.path(), "t.log", 1024 * 1024, 2);
        for _ in 0..50 {
            lg.write(LogLevel::Warn, "[overlay] 穿透设置失败：x");
        }
        // tracing 的 fmt 层每行时间戳不同，去掉时间戳后同文即同一条
        for i in 0..50 {
            lg.append_formatted(
                format!(
                    "2026-09-22T00:00:{:02}.000000Z  WARN hm_app::overlay: same\n",
                    i % 60
                )
                .as_bytes(),
            );
        }
        let text = std::fs::read_to_string(lg.file()).expect("读日志");
        assert_eq!(text.matches("穿透设置失败").count(), 1, "{text}");
        assert_eq!(text.matches("hm_app::overlay: same").count(), 1, "{text}");
    }

    thread_local! {
        static FAKE_NOW: std::cell::Cell<i64> = const { std::cell::Cell::new(1_000_000) };
    }
    fn fake_now() -> i64 {
        FAKE_NOW.with(std::cell::Cell::get)
    }
    fn set_now(ms: i64) {
        FAKE_NOW.with(|c| c.set(ms));
    }

    /// 窗口过后补一行「重复 N 次」，同一条再来时重新落首条；关闭时结算未到期的计数。
    #[test]
    fn repeat_summary_is_written_after_window_and_on_close() {
        let dir = tempfile::tempdir().expect("临时目录");
        set_now(1_000_000);
        let mut lg = RollingFileLogger::with_options(dir.path(), "t.log", 1024 * 1024, 2)
            .with_clock(fake_now);
        for i in 0..100 {
            set_now(1_000_000 + i * 16);
            lg.write(LogLevel::Warn, "spam");
        }
        lg.write(LogLevel::Info, "other");
        let text = std::fs::read_to_string(lg.file()).expect("读日志");
        assert_eq!(text.matches("[WARN] spam").count(), 1);
        assert!(!text.contains("重复"), "窗口没过不结算：{text}");

        // 窗口过后：先结算上一段（99 次），再把这条当新的首条落盘
        set_now(1_000_000 + LOG_DEDUP_WINDOW_MS + 1);
        lg.write(LogLevel::Warn, "spam");
        let text = std::fs::read_to_string(lg.file()).expect("读日志");
        assert!(
            text.contains("[log] 上一条重复 99 次（30 秒内已折叠）：[WARN] spam"),
            "{text}"
        );
        assert_eq!(text.matches(" [WARN] spam\n").count(), 2, "{text}");
        let summary_at = text.find("上一条重复 99 次").expect("有结算行");
        let second_at = text.rfind(" [WARN] spam\n").expect("有第二条");
        assert!(summary_at < second_at, "结算行必须在新首条之前");

        // 关闭时未到期的计数也要落盘
        lg.write(LogLevel::Warn, "spam");
        lg.write(LogLevel::Warn, "spam");
        lg.close();
        let text = std::fs::read_to_string(lg.file()).expect("读日志");
        assert!(text.contains("上一条重复 2 次"), "{text}");
    }

    /// 不同消息各占一个槽位；槽位满了挤出最老的并结算它。
    #[test]
    fn dedup_slots_are_bounded_and_evicted_oldest_first() {
        let dir = tempfile::tempdir().expect("临时目录");
        set_now(5_000_000);
        let mut lg = RollingFileLogger::with_options(dir.path(), "t.log", 1024 * 1024, 2)
            .with_clock(fake_now);
        lg.write(LogLevel::Warn, "first");
        lg.write(LogLevel::Warn, "first");
        for i in 0..LOG_DEDUP_SLOTS {
            lg.write(LogLevel::Info, &format!("distinct {i}"));
        }
        let text = std::fs::read_to_string(lg.file()).expect("读日志");
        assert!(
            text.contains("上一条重复 1 次（0 秒内已折叠）：[WARN] first"),
            "{text}"
        );
        // 被挤出后同一条再来，按新消息落盘
        lg.write(LogLevel::Warn, "first");
        let text = std::fs::read_to_string(lg.file()).expect("读日志");
        assert_eq!(text.matches(" [WARN] first\n").count(), 2, "{text}");
    }

    #[test]
    fn dedup_key_strips_leading_timestamp_only() {
        assert_eq!(
            dedup_key("2026-09-22T00:00:01.000000Z  WARN a: b"),
            "WARN a: b"
        );
        assert_eq!(dedup_key("WARN a: b"), "WARN a: b");
    }

    /// EN-15：panic hook 用 try_lock——同线程已持锁（panic 发生在写日志途中）时放弃而不是自锁；
    /// 锁空出来后照常落盘。
    #[test]
    fn panic_line_does_not_deadlock_when_lock_is_held() {
        let dir = tempfile::tempdir().expect("临时目录");
        let handle: super::LogHandle = std::sync::Arc::new(std::sync::Mutex::new(
            RollingFileLogger::with_options(dir.path(), "t.log", 4096, 2),
        ));
        let guard = handle.lock().expect("持锁");
        let started = std::time::Instant::now();
        assert!(!log_panic_line(&handle, "[panic] held"));
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        drop(guard);
        assert!(log_panic_line(&handle, "[panic] free"));
        let file = handle.lock().expect("持锁").file();
        let text = std::fs::read_to_string(file).expect("读日志");
        assert!(text.contains("[ERROR] [panic] free"));
        assert!(!text.contains("held"));
    }

    /// C13：panic 正文首行不变，其后接堆栈；堆栈超上限按字节截在字符边界上并标出。
    #[test]
    fn panic_body_appends_backtrace_capped() {
        assert_eq!(
            panic_log_body("a.rs:1:2", "boom", ""),
            "[panic] a.rs:1:2: boom"
        );
        assert_eq!(
            panic_log_body("a.rs:1:2", "boom", "   0: f\n   1: g\n"),
            "[panic] a.rs:1:2: boom\nbacktrace:\n   0: f\n   1: g"
        );
        // 3 字节的汉字铺满，上限不是 3 的倍数 → 必须往回退到字符边界，不能 panic
        let long = "栈".repeat(PANIC_BACKTRACE_MAX_BYTES);
        let body = panic_log_body("a.rs:1:2", "boom", &long);
        let (head, rest) = body.split_once('\n').expect("多行");
        assert_eq!(head, "[panic] a.rs:1:2: boom");
        let bt = rest
            .strip_prefix("backtrace:\n")
            .and_then(|r| r.strip_suffix("\n…[backtrace truncated]"))
            .expect("截断标记");
        assert!(bt.len() <= PANIC_BACKTRACE_MAX_BYTES);
        assert!(bt.len() > PANIC_BACKTRACE_MAX_BYTES - 3);
        assert!(bt.chars().all(|c| c == '栈'));
    }

    /// 毒化的锁照样能写（上一个持锁线程 panic 退出）。
    #[test]
    fn panic_line_writes_through_poisoned_lock() {
        let dir = tempfile::tempdir().expect("临时目录");
        let handle: super::LogHandle = std::sync::Arc::new(std::sync::Mutex::new(
            RollingFileLogger::with_options(dir.path(), "t.log", 4096, 2),
        ));
        let h2 = std::sync::Arc::clone(&handle);
        let _ = std::thread::spawn(move || {
            let _g = h2.lock().expect("持锁");
            panic!("poison");
        })
        .join();
        assert!(handle.is_poisoned());
        assert!(log_panic_line(&handle, "[panic] after poison"));
    }

    /// C13：panic 那一条按 [`PANIC_LOG_MAX_ENTRY`] 截，不受普通条目 [`LOG_MAX_ENTRY`] 的限制
    /// （发布版保留 PDB 后，带函数名与行号的堆栈常超过 8 KiB）。
    #[test]
    fn panic_line_is_not_cut_at_the_regular_entry_cap() {
        let dir = tempfile::tempdir().expect("临时目录");
        let handle: super::LogHandle = std::sync::Arc::new(std::sync::Mutex::new(
            RollingFileLogger::with_options(dir.path(), "t.log", 1 << 20, 2),
        ));
        let bt = "   0: hm_app::f\n             at crates/hm-app/src/f.rs:1:1\n"
            .repeat(LOG_MAX_ENTRY / 32);
        let body = panic_log_body("a.rs:1:2", "boom", &bt);
        assert!(body.chars().count() > LOG_MAX_ENTRY);
        assert!(body.chars().count() <= PANIC_LOG_MAX_ENTRY);
        assert!(log_panic_line(&handle, &body));
        let file = handle.lock().expect("持锁").file();
        let text = std::fs::read_to_string(file).expect("读日志");
        assert!(text.contains(bt.trim_end()), "堆栈被截断");
        assert!(!text.contains("…[truncated]"));
    }

    /// IR2-J-09：logger 锁毒化之后，`tracing` 的每一行（经 `LineWriter`）照样落盘，毒化标记随之清掉。
    /// 旧实现 `if let Ok(..) = handle.lock()`：锁一毒化，此后除 panic 那一行外的日志全部静默丢弃。
    #[test]
    fn line_writer_keeps_writing_through_a_poisoned_lock() {
        use std::io::Write as _;
        let dir = tempfile::tempdir().expect("临时目录");
        let handle: super::LogHandle = std::sync::Arc::new(std::sync::Mutex::new(
            RollingFileLogger::with_options(dir.path(), "t.log", 4096, 2),
        ));
        let h2 = std::sync::Arc::clone(&handle);
        let _ = std::thread::spawn(move || {
            let _g = h2.lock().expect("持锁");
            panic!("poison");
        })
        .join();
        assert!(handle.is_poisoned(), "夹具：锁已毒化");
        {
            let mut w = super::LineWriter {
                handle: std::sync::Arc::clone(&handle),
                buf: Vec::new(),
            };
            w.write_all(b"2026-09-24T00:00:00.000000Z  WARN hm: line after poison\n")
                .expect("写缓冲");
        }
        assert!(!handle.is_poisoned(), "毒化标记已清");
        let file = handle.lock().expect("持锁").file();
        let text = std::fs::read_to_string(file).expect("读日志");
        assert!(
            text.contains("line after poison"),
            "毒化后的日志行丢了：{text}"
        );
    }

    /// IR2-H-15：连续写 1000 条只打开一次文件（旧实现每条 `create_dir_all` + open + close）；
    /// 轮转之后重开一次，写进去的内容照常可读（无用户态缓冲）。
    #[test]
    fn consecutive_writes_reuse_one_file_handle() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut lg = RollingFileLogger::with_options(dir.path(), "t.log", 1024 * 1024, 2);
        assert_eq!(lg.opens(), 0, "构造时不打开");
        for i in 0..1000 {
            lg.write(LogLevel::Info, &format!("distinct line {i}"));
        }
        assert_eq!(lg.opens(), 1, "1000 条只开一次");
        let text = std::fs::read_to_string(lg.file()).expect("读日志");
        assert!(text.contains("distinct line 0") && text.contains("distinct line 999"));
        // 轮转放掉句柄、下一条重开
        let mut small = RollingFileLogger::with_options(dir.path(), "r.log", 1024, 2);
        for i in 0..40 {
            small.write(LogLevel::Info, &format!("rotate {i} {}", "z".repeat(40)));
        }
        let rotated = std::fs::read_dir(dir.path())
            .expect("读目录")
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().starts_with("r."))
            .count();
        assert!(rotated >= 2, "应已轮转出旧份");
        // 40 条约 3.3 KB、每份 ≤ 1 KB：约 3 次轮转 → 4 次打开（旧实现 40 次）
        assert!(small.opens() <= 6, "只在轮转后重开：{}", small.opens());
        // 关闭后放掉句柄：目录可删
        small.close();
        lg.close();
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
