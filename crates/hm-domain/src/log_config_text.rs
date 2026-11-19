//! 炉石配置文件的纯逻辑（不读写文件）：`log.config` 与安装目录 `client.config` 的最小行内修正、编码识别与
//! 按原编码回写的字节、「需要重启炉石」与「炉石在跑却不出对局日志」的客观判定。
//!
//! 从 hm-app `src/log_config.rs` 搬来；读盘 / 原子写（`ensure_log_config`）、
//! `%LOCALAPPDATA%` 与会话日志目录的探测、落进 `Ctx` 的那一半留在 hm-app，调用方直接从本模块引纯逻辑。

use hm_contract::jsfmt::{js_trim, js_trim_start};

/// 炉石日志大小上限所在的节与键：游戏只从安装目录的 `client.config` 读它（游戏里的键名是
/// `Log.FileSizeLimit.Int`），值以 KB 计、`-1` 为不限，不设时约 10 MB。`log.config` 里的 `[Log]` 节不起作用。
const SIZE_LIMIT_SECTION: &str = "Log";
const SIZE_LIMIT_KEY: &str = "FileSizeLimit.Int";

/// 写进 `client.config` 的上限：不限。
const SIZE_LIMIT_UNLIMITED: &str = "-1";

/// 认定 `log.config` 里的 `[Log]` 节出自本程序的那个值（1048576 KB）：整节只有这一行才删，见
/// [`remove_legacy_log_section`]。
const LEGACY_SIZE_LIMIT_KB: &str = "1048576";

/// 必须打开的日志节与键值（顺序即写入顺序）。
const REQUIRED: &[(&str, &[(&str, &str)])] = &[
    (
        "Power",
        &[
            ("LogLevel", "1"),
            ("FilePrinting", "true"),
            ("ConsolePrinting", "false"),
            ("ScreenPrinting", "false"),
            ("Verbose", "true"),
        ],
    ),
    (
        "Decks",
        &[
            ("LogLevel", "1"),
            ("FilePrinting", "true"),
            ("ConsolePrinting", "false"),
            ("ScreenPrinting", "false"),
            ("Verbose", "false"),
        ],
    ),
    (
        "LoadingScreen",
        &[
            ("LogLevel", "1"),
            ("FilePrinting", "true"),
            ("ConsolePrinting", "false"),
            ("ScreenPrinting", "false"),
            ("Verbose", "true"),
        ],
    ),
    (
        "Arena",
        &[
            ("LogLevel", "1"),
            ("FilePrinting", "true"),
            ("ConsolePrinting", "false"),
            ("ScreenPrinting", "false"),
            ("Verbose", "true"),
        ],
    ),
    (
        "Net",
        &[
            ("LogLevel", "1"),
            ("FilePrinting", "true"),
            ("ConsolePrinting", "false"),
            ("ScreenPrinting", "false"),
            ("Verbose", "false"),
        ],
    ),
];

/// `%LOCALAPPDATA%\Blizzard\Hearthstone\log.config`。
#[must_use]
pub fn log_config_path(local_app_data: &str) -> String {
    format!(
        "{}\\Blizzard\\Hearthstone\\log.config",
        local_app_data.trim_end_matches('\\')
    )
}

/// `LOCALAPPDATA` 读不到时的错误标识。
pub const LOG_CONFIG_NO_LOCALAPPDATA: &str = "LOCALAPPDATA unavailable";

/// 日志配置失败文案截断后下发，避免超长异常塞进 `AppState`。
#[must_use]
pub fn clip_log_config_error(message: &str, max: usize) -> String {
    message.chars().take(max).collect()
}

/// 炉石配置文件（`log.config` / `client.config`）读进来时的编码：写回保持原样，改动只落在我们补的
/// ASCII 行上。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigEncoding {
    /// UTF-8（`bom` = 文件头带 `EF BB BF`）。
    Utf8 {
        bom: bool,
    },
    /// UTF-16（带 BOM；记事本「Unicode」另存为）。
    Utf16Le,
    Utf16Be,
    /// 不是合法 UTF-8（记事本 ANSI / GBK 写的中文注释）：逐字节当 latin1 读、原样写回，
    /// 用户的注释一个字节都不动（有损解码后写回会把注释变成替换字符）。
    Bytes,
}

/// 字节 → 文本 + 编码。旧实现 `read_to_string`：非 UTF-8 直接报错、四段永远不补。
#[must_use]
pub fn decode_log_config(bytes: &[u8]) -> (String, ConfigEncoding) {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return (
            utf16_lossy(rest, u16::from_le_bytes),
            ConfigEncoding::Utf16Le,
        );
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return (
            utf16_lossy(rest, u16::from_be_bytes),
            ConfigEncoding::Utf16Be,
        );
    }
    let (body, bom) = match bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        Some(rest) => (rest, true),
        None => (bytes, false),
    };
    match std::str::from_utf8(body) {
        Ok(text) => (text.to_owned(), ConfigEncoding::Utf8 { bom }),
        Err(_) => (
            bytes.iter().map(|b| char::from(*b)).collect(),
            ConfigEncoding::Bytes,
        ),
    }
}

fn utf16_lossy(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| unit(*c)).collect();
    String::from_utf16_lossy(&units)
}

/// 文本 → 字节，按读入时的编码写回。
#[must_use]
pub fn encode_log_config(text: &str, encoding: ConfigEncoding) -> Vec<u8> {
    match encoding {
        ConfigEncoding::Utf8 { bom } => {
            let mut out = Vec::with_capacity(text.len() + 3);
            if bom {
                out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            }
            out.extend_from_slice(text.as_bytes());
            out
        }
        ConfigEncoding::Utf16Le => std::iter::once([0xFF, 0xFE])
            .chain(text.encode_utf16().map(u16::to_le_bytes))
            .flatten()
            .collect(),
        ConfigEncoding::Utf16Be => std::iter::once([0xFE, 0xFF])
            .chain(text.encode_utf16().map(u16::to_be_bytes))
            .flatten()
            .collect(),
        // 读入时每个字节就是一个 U+0000..=U+00FF 的字符；补的行全是 ASCII
        ConfigEncoding::Bytes => text
            .chars()
            .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?'))
            .collect(),
    }
}

#[derive(Debug, Clone)]
struct ConfigLine {
    text: String,
    section: Option<String>,
    key: Option<String>,
}

impl ConfigLine {
    /// 我们写的一行 `key=value`。
    fn entry(section: &str, key: &str, value: &str) -> Self {
        ConfigLine {
            text: format!("{key}={value}"),
            section: Some(section.to_string()),
            key: Some(key.to_string()),
        }
    }
}

/// 按行拆开的配置文本（`log.config` 与 `client.config` 是同一种 INI 写法）。
struct ConfigDoc {
    lines: Vec<ConfigLine>,
    /// 写回用的行尾：原文有 CRLF（或整份没有换行）用 CRLF，否则 LF
    eol: &'static str,
    /// 写回时末尾补换行：原文以换行结尾，或原文为空
    trailing_newline: bool,
}

impl ConfigDoc {
    fn parse(text: &str) -> Self {
        let eol = if text.contains("\r\n") || !text.contains('\n') {
            "\r\n"
        } else {
            "\n"
        };
        let had_trailing_newline = text.ends_with('\n');
        let mut raw_lines: Vec<&str> = if text.is_empty() {
            Vec::new()
        } else {
            text.split('\n').map(|l| l.trim_end_matches('\r')).collect()
        };
        if had_trailing_newline {
            raw_lines.pop();
        }
        let mut lines: Vec<ConfigLine> = Vec::with_capacity(raw_lines.len());
        let mut section: Option<String> = None;
        for raw in raw_lines {
            if let Some(name) = section_header(raw) {
                section = Some(name.to_string());
                lines.push(ConfigLine {
                    text: raw.to_string(),
                    section: section.clone(),
                    key: None,
                });
                continue;
            }
            let key = section.as_ref().and_then(|_| parse_key(js_trim(raw)));
            lines.push(ConfigLine {
                text: raw.to_string(),
                section: section.clone(),
                key,
            });
        }
        ConfigDoc {
            lines,
            eol,
            trailing_newline: had_trailing_newline || text.is_empty(),
        }
    }

    fn render(&self) -> String {
        let mut out = self
            .lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join(self.eol);
        if self.trailing_newline {
            out.push_str(self.eol);
        }
        out
    }

    /// 该 section（第一次出现）的节头行。
    fn header_index(&self, name: &str) -> Option<usize> {
        self.lines.iter().position(|l| {
            l.key.is_none()
                && l.section.as_deref() == Some(name)
                && js_trim_start(&l.text).starts_with('[')
        })
    }

    /// 缺整个 section：追加到文件尾（前面留一个空行分隔）。
    fn append_section(&mut self, name: &str, keys: &[(&str, &str)]) {
        if self
            .lines
            .last()
            .is_some_and(|l| !js_trim(&l.text).is_empty())
        {
            self.lines.push(ConfigLine {
                text: String::new(),
                section: None,
                key: None,
            });
        }
        self.lines.push(ConfigLine {
            text: format!("[{name}]"),
            section: Some(name.to_string()),
            key: None,
        });
        for (k, v) in keys {
            self.lines.push(ConfigLine::entry(name, k, v));
        }
    }

    /// 缺键：插到该 section（最后一次出现）最后一个键行之后；无键行则紧跟 section 头。
    fn insert_key(&mut self, name: &str, header_idx: usize, key: &str, value: &str) {
        let mut insert_at = None;
        for i in (0..self.lines.len()).rev() {
            let l = &self.lines[i];
            if l.section.as_deref() != Some(name) {
                continue;
            }
            if l.key.is_some() || js_trim_start(&l.text).starts_with('[') {
                insert_at = Some(i + 1);
                break;
            }
        }
        let at = insert_at.unwrap_or(header_idx + 1);
        self.lines.insert(at, ConfigLine::entry(name, key, value));
    }
}

/// 对 `log.config` 文本做**最小行内修正**。
///
/// 行内编辑而非整档重生成：注释、空行、未知 section / 键、文件前段的孤儿键
/// 原样保留，只改动需要修正的 `key=value` 行；缺失的键插到该 section 最后一个键行之后，
/// 缺失的 section 追加到文件尾。
///
/// 行尾风格跟随原文（首个换行是 CRLF 则全用 CRLF，否则 LF；空文件用 CRLF），
/// 末尾换行的有无也保持原样。
#[must_use]
pub fn edit_log_config_text(text: &str) -> (String, bool) {
    let mut doc = ConfigDoc::parse(text);
    let mut changed = false;
    for (name, keys) in REQUIRED {
        let Some(header_idx) = doc.header_index(name) else {
            doc.append_section(name, keys);
            changed = true;
            continue;
        };
        for (k, v) in *keys {
            let idx = doc
                .lines
                .iter()
                .position(|l| l.section.as_deref() == Some(*name) && l.key.as_deref() == Some(*k));
            let Some(idx) = idx else {
                doc.insert_key(name, header_idx, k, v);
                changed = true;
                continue;
            };
            let existing = parse_value(js_trim(&doc.lines[idx].text)).unwrap_or_default();
            // 大小写不敏感比较（true/True 均可）
            if existing.eq_ignore_ascii_case(v) {
                continue;
            }
            if *k == "LogLevel" {
                // 保留用户配置的更高 LogLevel；低于所需最小值（如 0=静默）或非数字时强制提升
                if let (Ok(level), Ok(want)) = (existing.parse::<f64>(), v.parse::<f64>()) {
                    if level.is_finite() && level >= want {
                        continue;
                    }
                }
            }
            doc.lines[idx] = ConfigLine::entry(name, k, v);
            changed = true;
        }
    }
    if !changed {
        return (text.to_string(), false);
    }
    (doc.render(), true)
}

/// 删掉 `log.config` 里出自本程序的 `[Log]` 节：大小上限只认安装目录的 `client.config`（见
/// [`edit_client_config_text`]），这一节放在 `log.config` 里不起作用。
///
/// 只删整节恰好是我们写的那一行的：节头之下除空行外只有 `FileSizeLimit.Int=1048576`。改过值、加过别的键或注释的
/// 整节原样保留。节在文件尾时连同它前面那个分隔空行（追加 section 时留的）一起删。
#[must_use]
pub fn remove_legacy_log_section(text: &str) -> (String, bool) {
    let mut doc = ConfigDoc::parse(text);
    let mut removed = false;
    let mut i = 0;
    while i < doc.lines.len() {
        if section_header(&doc.lines[i].text) != Some(SIZE_LIMIT_SECTION) {
            i += 1;
            continue;
        }
        let end = doc.lines[i + 1..]
            .iter()
            .position(|l| section_header(&l.text).is_some())
            .map_or(doc.lines.len(), |n| i + 1 + n);
        let ours = {
            let mut body = doc.lines[i + 1..end]
                .iter()
                .filter(|l| !js_trim(&l.text).is_empty());
            match (body.next(), body.next()) {
                (Some(only), None) => {
                    only.key.as_deref() == Some(SIZE_LIMIT_KEY)
                        && parse_value(js_trim(&only.text)).as_deref() == Some(LEGACY_SIZE_LIMIT_KB)
                }
                _ => false,
            }
        };
        if !ours {
            i = end;
            continue;
        }
        let at_end = end == doc.lines.len();
        doc.lines.drain(i..end);
        if at_end && i > 0 && js_trim(&doc.lines[i - 1].text).is_empty() {
            doc.lines.remove(i - 1);
        }
        removed = true;
    }
    if !removed {
        return (text.to_string(), false);
    }
    if doc.lines.is_empty() {
        return (String::new(), true);
    }
    (doc.render(), true)
}

/// 安装目录 `client.config` 的最小行内修正：`[Log]` 节的 `FileSizeLimit.Int` 设成 `-1`（不限）。
///
/// 已是 `-1`（空白不计）原样返回、不必写盘；是别的值（含空值）改成 `-1`；没有这个键就插到 `[Log]` 节最后一个键行
/// 之后，没有这一节就追加到文件尾；空文本（文件不存在）得到只有这一节的新文件。其余行一字不动，行尾风格与末尾
/// 换行同 [`edit_log_config_text`]。
#[must_use]
pub fn edit_client_config_text(text: &str) -> (String, bool) {
    let mut doc = ConfigDoc::parse(text);
    let mut found = false;
    let mut changed = false;
    for line in &mut doc.lines {
        let trimmed = js_trim(&line.text);
        if line.section.as_deref() != Some(SIZE_LIMIT_SECTION)
            || key_name(trimmed) != Some(SIZE_LIMIT_KEY)
        {
            continue;
        }
        found = true;
        if parse_value(trimmed).as_deref() != Some(SIZE_LIMIT_UNLIMITED) {
            *line = ConfigLine::entry(SIZE_LIMIT_SECTION, SIZE_LIMIT_KEY, SIZE_LIMIT_UNLIMITED);
            changed = true;
        }
    }
    if !found {
        match doc.header_index(SIZE_LIMIT_SECTION) {
            Some(header_idx) => doc.insert_key(
                SIZE_LIMIT_SECTION,
                header_idx,
                SIZE_LIMIT_KEY,
                SIZE_LIMIT_UNLIMITED,
            ),
            None => doc.append_section(
                SIZE_LIMIT_SECTION,
                &[(SIZE_LIMIT_KEY, SIZE_LIMIT_UNLIMITED)],
            ),
        }
        changed = true;
    }
    if !changed {
        return (text.to_string(), false);
    }
    (doc.render(), true)
}

/// 节头 `[name]` 的名字（name 非空）。
///
/// 不能用 `str::trim`：它不剥 U+FEFF，带 BOM 的首行 `\u{feff}[Power]` 认不出 section 头，
/// 文件尾会再补一份同名 section。
fn section_header(raw: &str) -> Option<&str> {
    js_trim(raw)
        .strip_prefix('[')
        .and_then(|r| r.strip_suffix(']'))
        .filter(|name| !name.is_empty())
}

/// `key=value` 行的键（只许字母数字、`_`、`.`），值可以为空。
fn key_name(s: &str) -> Option<&str> {
    let eq = s.find('=')?;
    let key = s[..eq].trim_end();
    (!key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.'))
    .then_some(key)
}

/// `^([\w.]+)\s*=\s*(.+)$` 的键部分。
fn parse_key(s: &str) -> Option<String> {
    let key = key_name(s)?;
    let eq = s.find('=')?;
    (!s[eq + 1..].trim().is_empty()).then(|| key.to_string())
}

/// 同上的值部分。
fn parse_value(s: &str) -> Option<String> {
    let eq = s.find('=')?;
    let v = s[eq + 1..].trim();
    (!v.is_empty()).then(|| v.to_string())
}

/* ─────────────── 「需要重启炉石」的客观判定 ─────────────── */

/// 一次**真正改写了** `log.config` 的记录。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogConfigWrite {
    /// 写入时刻（epoch ms）
    pub at_ms: i64,
    /// 写入那一刻最近一次进程探测：`None` = 启动期写入早于第一拍探测（不知道炉石在不在跑）；
    /// `Some(None)` = 炉石没在跑；`Some(Some(pid))` = 在跑的那个 pid。
    /// 只在拿不到进程创建时间时兜底用（按 pid 是否换过判断）。
    pub probe: Option<Option<u32>>,
}

/// 进程探测给出的炉石现状（判定的另一半）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HsLaunch {
    /// 本会话是否已经探测过至少一次（启动期 log.config 写在第一拍探测之前）
    pub probed: bool,
    pub pid: Option<u32>,
    /// 该进程的创建时刻（epoch ms，`GetProcessTimes`）；拿不到（权限 / 非 Windows）为 `None`
    pub created_ms: Option<i64>,
}

/// 写入 `log.config` 之后，炉石是否**仍需重启**才能开始输出对局日志。
///
/// 判据：炉石只在启动时读一次 `log.config`，所以「当前在跑的那个炉石进程创建于写入之前」
/// 才需要重启。
/// - 没写过 → 不需要；
/// - 还没探测过进程（启动期）→ 暂按需要（宁可多挂一拍 warn，也不让就绪旅程误判全绿后折叠）；
/// - 炉石不在跑 → 不需要（下次启动自然读到新配置——这正是「首启时炉石没开」那一类用户，
///   此前 warn 会挂满整个会话）；
/// - 拿得到创建时间 → 创建早于写入才需要；
/// - 拿不到 → 退回按 pid：写入时就是这个 pid 才需要，写入时没在跑则不需要，写入时状态未知则需要。
#[must_use]
pub fn log_config_restart_pending(write: Option<&LogConfigWrite>, hs: &HsLaunch) -> bool {
    let Some(write) = write else {
        return false;
    };
    if !hs.probed {
        return true;
    }
    let Some(pid) = hs.pid else {
        return false;
    };
    if let Some(created) = hs.created_ms {
        return created < write.at_ms;
    }
    match write.probe {
        Some(Some(at_write)) => at_write == pid,
        Some(None) => false,
        None => true,
    }
}

/// 炉石启动后多久还没有任何对局日志才告警：登录 / 进主界面通常 20–40 s。
pub const HS_LOGS_SILENT_GRACE_MS: i64 = 60_000;

/// 最新一次炉石会话日志目录的探测结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionLogs {
    /// 日志根目录都定位不到（安装目录未知）：交给安装目录那一行，这里不判
    NoLogsDir,
    /// 根目录在，但一个 `Hearthstone_*` 会话目录都没有
    NoSession,
    /// 最新会话目录里 `Power.log` / `LoadingScreen.log` 各在不在
    Session { power: bool, loading: bool },
}

/// 「炉石在跑、却没有输出对局日志」：配置写了但没生效（被还原 / 被别的工具改回 /
/// 炉石以别的用户身份运行读的是另一份 log.config）时，状态页必须说出来，而不是全绿。
///
/// 只在拿得到进程创建时间、且已过宽限期时判定；两份日志都不在（或连会话目录都没有）才算。
/// 旧会话目录里的日志会让它保守地判「不沉默」——宁可漏报，不误报。
#[must_use]
pub fn hs_logs_silent(hs: &HsLaunch, now_ms: i64, logs: SessionLogs) -> bool {
    let Some(created) = hs.created_ms.filter(|_| hs.pid.is_some()) else {
        return false;
    };
    if now_ms.saturating_sub(created) < HS_LOGS_SILENT_GRACE_MS {
        return false;
    }
    match logs {
        SessionLogs::NoLogsDir => false,
        SessionLogs::NoSession => true,
        SessionLogs::Session { power, loading } => !power && !loading,
    }
}

/// 所需的最小配置全文（写入失败时「复制配置」给玩家手动粘贴用）：对空文件做一遍补齐即得。
#[must_use]
pub fn required_log_config_text() -> String {
    edit_log_config_text("").0
}

#[cfg(test)]
mod tests {
    use super::{
        clip_log_config_error, decode_log_config, edit_client_config_text, edit_log_config_text,
        encode_log_config, hs_logs_silent, log_config_path, log_config_restart_pending,
        remove_legacy_log_section, required_log_config_text, ConfigEncoding, HsLaunch,
        LogConfigWrite, SessionLogs, HS_LOGS_SILENT_GRACE_MS,
    };

    const T: i64 = 1_758_600_000_000;

    fn running(pid: u32, created_ms: Option<i64>) -> HsLaunch {
        HsLaunch {
            probed: true,
            pid: Some(pid),
            created_ms,
        }
    }

    /// 炉石创建于写入之前 → 需要重启；创建于写入之后（真重启过）→ 不需要。
    #[test]
    fn restart_pending_follows_process_creation_time() {
        let w = LogConfigWrite {
            at_ms: T,
            probe: Some(Some(7)),
        };
        assert!(log_config_restart_pending(
            Some(&w),
            &running(7, Some(T - 60_000))
        ));
        assert!(!log_config_restart_pending(
            Some(&w),
            &running(9, Some(T + 5_000))
        ));
        // 没写过：永不需要
        assert!(!log_config_restart_pending(
            None,
            &running(7, Some(T - 60_000))
        ));
    }

    /// 写入时 / 之后炉石没在跑 → 下次启动自然生效，不挂 warn（不误报待重启）。
    #[test]
    fn restart_not_pending_when_hearthstone_is_not_running() {
        let w = LogConfigWrite {
            at_ms: T,
            probe: Some(None),
        };
        let idle = HsLaunch {
            probed: true,
            pid: None,
            created_ms: None,
        };
        assert!(!log_config_restart_pending(Some(&w), &idle));
        // 启动期写入早于第一拍探测：未知时暂按需要，免得就绪旅程误判全绿后折叠
        assert!(log_config_restart_pending(Some(&w), &HsLaunch::default()));
    }

    /// 拿不到创建时间（权限）时退回按 pid 判断。
    #[test]
    fn restart_pending_falls_back_to_pid_without_creation_time() {
        let same = LogConfigWrite {
            at_ms: T,
            probe: Some(Some(7)),
        };
        assert!(log_config_restart_pending(Some(&same), &running(7, None)));
        assert!(!log_config_restart_pending(Some(&same), &running(8, None)));
        let was_idle = LogConfigWrite {
            at_ms: T,
            probe: Some(None),
        };
        assert!(!log_config_restart_pending(
            Some(&was_idle),
            &running(8, None)
        ));
        let unknown = LogConfigWrite {
            at_ms: T,
            probe: None,
        };
        assert!(log_config_restart_pending(
            Some(&unknown),
            &running(8, None)
        ));
    }

    /// 炉石在跑过宽限期、会话目录里两份日志都没有 → 沉默；有任一份或未过宽限期 → 不报。
    #[test]
    fn hearthstone_silent_needs_grace_and_missing_logs() {
        let old = running(7, Some(T - HS_LOGS_SILENT_GRACE_MS - 1));
        let none = SessionLogs::Session {
            power: false,
            loading: false,
        };
        assert!(hs_logs_silent(&old, T, none));
        assert!(hs_logs_silent(&old, T, SessionLogs::NoSession));
        assert!(!hs_logs_silent(
            &old,
            T,
            SessionLogs::Session {
                power: false,
                loading: true
            }
        ));
        assert!(!hs_logs_silent(&old, T, SessionLogs::NoLogsDir));
        let fresh = running(7, Some(T - 1_000));
        assert!(!hs_logs_silent(&fresh, T, none), "宽限期内不报");
        assert!(
            !hs_logs_silent(&running(7, None), T, none),
            "没有创建时间不报"
        );
    }

    #[test]
    fn required_text_has_the_four_sections_and_is_already_compliant() {
        let text = required_log_config_text();
        for s in ["[Power]", "[Decks]", "[LoadingScreen]", "[Arena]", "[Net]"] {
            assert!(text.contains(s), "缺 {s}");
        }
        assert!(
            !text.contains("[Log]"),
            "大小上限不在 log.config 里：{text}"
        );
        assert!(!edit_log_config_text(&text).1, "复制出去的配置本身要合规");
    }

    #[test]
    fn path_is_windows_shaped() {
        assert_eq!(
            log_config_path(r"C:\Users\me\AppData\Local"),
            r"C:\Users\me\AppData\Local\Blizzard\Hearthstone\log.config"
        );
        assert_eq!(
            log_config_path(r"C:\L\"),
            r"C:\L\Blizzard\Hearthstone\log.config"
        );
    }

    #[test]
    fn empty_file_gets_all_four_sections_crlf() {
        let (out, changed) = edit_log_config_text("");
        assert!(changed);
        for s in ["[Power]", "[Decks]", "[LoadingScreen]", "[Arena]", "[Net]"] {
            assert!(out.contains(s), "缺 {s}");
        }
        assert!(out.contains("\r\n"), "空文件用 CRLF");
        assert!(out.ends_with("\r\n"));
        // 幂等：再跑一遍不该再改
        let (again, changed2) = edit_log_config_text(&out);
        assert!(!changed2, "第二遍不该有改动");
        assert_eq!(again, out);
    }

    #[test]
    fn unknown_sections_comments_and_blank_lines_survive() {
        let src = "# my comment\r\n[Zone]\r\nLogLevel=1\r\nFilePrinting=true\r\n\r\n";
        let (out, changed) = edit_log_config_text(src);
        assert!(changed);
        assert!(out.starts_with("# my comment\r\n[Zone]\r\nLogLevel=1\r\nFilePrinting=true\r\n"));
        assert!(out.contains("[Power]"));
        // 原有的 Zone 键一个不少
        assert_eq!(out.matches("[Zone]").count(), 1);
    }

    #[test]
    fn higher_user_log_level_is_preserved() {
        let src = "[Power]\nLogLevel=3\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n";
        let (out, _) = edit_log_config_text(src);
        assert!(out.contains("LogLevel=3"), "更高的 LogLevel 要保留");
        // LogLevel=0（静默）必须提升
        let silent = src.replace("LogLevel=3", "LogLevel=0");
        let (out2, changed) = edit_log_config_text(&silent);
        assert!(changed);
        assert!(out2.contains("LogLevel=1"));
        // 非数字同样强制提升
        let bogus = src.replace("LogLevel=3", "LogLevel=high");
        let (out3, _) = edit_log_config_text(&bogus);
        assert!(out3.contains("LogLevel=1"));
    }

    #[test]
    fn case_insensitive_values_are_left_alone() {
        let src = "[Power]\nLogLevel=1\nFilePrinting=True\nConsolePrinting=FALSE\nScreenPrinting=false\nVerbose=TRUE\n";
        let (_, changed) = edit_log_config_text(src);
        // Power 那一段全对，只会补另外三个 section
        let (out, _) = edit_log_config_text(src);
        assert!(changed, "缺 Decks / LoadingScreen / Arena");
        assert!(
            out.contains("FilePrinting=True"),
            "大小写不同但语义相同的值不动"
        );
    }

    #[test]
    fn missing_key_is_inserted_after_last_key_of_section() {
        let src = "[Power]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\n[Decks]\nLogLevel=1\n";
        let (out, changed) = edit_log_config_text(src);
        assert!(changed);
        let power_start = out.find("[Power]").expect("有 Power");
        let decks_start = out.find("[Decks]").expect("有 Decks");
        let verbose = out.find("Verbose=true").expect("补了 Verbose");
        assert!(
            verbose > power_start && verbose < decks_start,
            "Verbose 必须插在 Power 段内"
        );
    }

    /// 行首尾空白按 JS `trim`：U+FEFF 照剥，BOM 打头的 `[Power]` 仍是 section 头；U+0085 不是 JS
    /// 空白，`\u{85}[Power]` 不算 section 头，于是在文件尾另补一段 `[Power]`。
    #[test]
    fn section_headers_trim_like_js() {
        let power = "LogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n";
        let (out, _) = edit_log_config_text(&format!("\u{feff}[Power]\n{power}"));
        assert_eq!(out.matches("[Power]").count(), 1, "{out}");
        let (out, _) = edit_log_config_text(&format!("\u{85}[Power]\n{power}"));
        assert_eq!(out.matches("[Power]").count(), 2, "{out}");
    }

    #[test]
    fn eol_style_and_trailing_newline_follow_the_original() {
        let (lf, _) = edit_log_config_text("[Power]\nLogLevel=1");
        assert!(!lf.contains('\r'), "原文是 LF 就全用 LF");
        assert!(!lf.ends_with('\n'), "原文没有末尾换行就不加");
        let (crlf, _) = edit_log_config_text("[Power]\r\nLogLevel=1\r\n");
        assert!(crlf.contains("\r\n"));
        assert!(crlf.ends_with("\r\n"));
    }

    #[test]
    fn error_text_is_clipped() {
        assert_eq!(
            clip_log_config_error(&"x".repeat(500), 300).chars().count(),
            300
        );
        assert_eq!(clip_log_config_error("短", 300), "短");
    }

    /// 并入自已删除的 `hm_core::log::config` 副本：全部达标（含大写 `True`、
    /// 更高的 `LogLevel`、用户自己的 `[Log]` 节）时一字不改。
    #[test]
    fn fully_compliant_file_is_untouched() {
        let src = "[Power]\nLogLevel=2\nFilePrinting=True\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n[Decks]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=false\n[LoadingScreen]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n[Arena]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n[Net]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=false\n[Log]\nFileSizeLimit.Int=2097152\n";
        let (out, changed) = edit_log_config_text(src);
        assert!(!changed, "全部达标时不得改写：\n{out}");
        assert_eq!(out, src);
    }

    /// 大小上限只认安装目录的 `client.config`：`log.config` 不补 `[Log]` 节；用户自己的 `[Log]` 节原样留着、不补键。
    #[test]
    fn log_config_gets_no_size_limit() {
        let (out, changed) = edit_log_config_text("");
        assert!(changed);
        assert!(
            !out.contains("[Log]") && !out.contains("FileSizeLimit"),
            "{out}"
        );
        let src = "[Log]\nFoo=1\n";
        let (out, _) = edit_log_config_text(src);
        assert!(out.starts_with(src), "{out}");
        assert!(!out.contains("FileSizeLimit"), "{out}");
    }

    /// `log.config` 里整节只有 `FileSizeLimit.Int=1048576` 的 `[Log]` 是我们写的：删掉。在文件尾时连同前面的
    /// 分隔空行一起删，删完与现在新生成的配置一字不差；在中间时整节（含节内空行）删掉，下一节前的分隔空行保留。
    #[test]
    fn legacy_log_section_written_by_us_is_removed() {
        let fresh = required_log_config_text();
        let legacy = format!("{fresh}\r\n[Log]\r\nFileSizeLimit.Int=1048576\r\n");
        assert_eq!(remove_legacy_log_section(&legacy), (fresh.clone(), true));
        let middle =
            "[Power]\nLogLevel=1\n\n[Log]\nFileSizeLimit.Int = 1048576\n\n[Decks]\nLogLevel=1\n";
        assert_eq!(
            remove_legacy_log_section(middle),
            (
                "[Power]\nLogLevel=1\n\n[Decks]\nLogLevel=1\n".to_string(),
                true
            )
        );
        assert_eq!(remove_legacy_log_section(&fresh), (fresh.clone(), false));
        assert_eq!(
            remove_legacy_log_section("[Log]\r\nFileSizeLimit.Int=1048576\r\n"),
            (String::new(), true),
            "整份只有这一节：删空，交给补齐重新生成"
        );
    }

    /// 用户动过的 `[Log]` 节（改了值、加了别的键或注释，或是我们补进用户原有节里的那一行）整节保留。
    #[test]
    fn user_edited_log_sections_are_kept() {
        for src in [
            "[Power]\nLogLevel=1\n[Log]\nFileSizeLimit.Int=-1\n",
            "[Power]\nLogLevel=1\n[Log]\nFileSizeLimit.Int=2097152\n",
            "[Power]\nLogLevel=1\n[Log]\nFoo=1\nFileSizeLimit.Int=1048576\n",
            "[Power]\nLogLevel=1\n[Log]\n; mine\nFileSizeLimit.Int=1048576\n",
            "[Power]\nLogLevel=1\n[log]\nFileSizeLimit.Int=1048576\n",
        ] {
            assert_eq!(
                remove_legacy_log_section(src),
                (src.to_string(), false),
                "{src}"
            );
        }
    }

    /// `client.config` 不存在（空文本）：新文件只有 `[Log]` 一节，CRLF；再跑一遍不改。
    #[test]
    fn client_config_is_created_with_an_unlimited_size() {
        let (out, changed) = edit_client_config_text("");
        assert!(changed);
        assert_eq!(out, "[Log]\r\nFileSizeLimit.Int=-1\r\n");
        assert_eq!(edit_client_config_text(&out), (out.clone(), false));
    }

    /// 没有 `[Log]` 节：追加到文件尾，原有内容一字不动。
    #[test]
    fn client_config_without_a_log_section_gets_one_appended() {
        let src = "[Aurora]\r\nEnv.Override=1\r\nEnv=eu.actual.battle.net\r\n";
        let (out, changed) = edit_client_config_text(src);
        assert!(changed);
        assert_eq!(out, format!("{src}\r\n[Log]\r\nFileSizeLimit.Int=-1\r\n"));
    }

    /// `[Log]` 里只有别的键：补在该节最后一个键行之后，别的键与后面的节不动。
    #[test]
    fn client_config_log_section_with_other_keys_gets_the_key() {
        let (out, changed) = edit_client_config_text("[Log]\nFoo.Int=3\n\n[Aurora]\nEnv=eu\n");
        assert!(changed);
        assert_eq!(
            out,
            "[Log]\nFoo.Int=3\nFileSizeLimit.Int=-1\n\n[Aurora]\nEnv=eu\n"
        );
    }

    /// 已是 `-1`（空白不计）：一字不改，返回不必写盘。
    #[test]
    fn client_config_already_unlimited_is_untouched() {
        for src in [
            "[Log]\r\nFileSizeLimit.Int=-1\r\n",
            "[Aurora]\nEnv=eu\n[Log]\nFoo=1\nFileSizeLimit.Int = -1",
        ] {
            assert_eq!(
                edit_client_config_text(src),
                (src.to_string(), false),
                "{src:?}"
            );
        }
    }

    /// 是别的值（默认的 10 MB、更大的值、无效值、空值）：改成 `-1`，同节别的行不动。
    #[test]
    fn client_config_other_values_become_unlimited() {
        for v in ["10240", "2097152", "0", "big", ""] {
            let src = format!("[Log]\nFoo=1\nFileSizeLimit.Int={v}\n");
            assert_eq!(
                edit_client_config_text(&src),
                ("[Log]\nFoo=1\nFileSizeLimit.Int=-1\n".to_string(), true),
                "{v:?}"
            );
        }
    }

    /// CRLF 与 LF 各自保持，末尾换行的有无也照原文。
    #[test]
    fn client_config_keeps_line_endings() {
        assert_eq!(
            edit_client_config_text("[Aurora]\r\nEnv=eu").0,
            "[Aurora]\r\nEnv=eu\r\n\r\n[Log]\r\nFileSizeLimit.Int=-1"
        );
        assert_eq!(
            edit_client_config_text("[Aurora]\nEnv=eu\n").0,
            "[Aurora]\nEnv=eu\n\n[Log]\nFileSizeLimit.Int=-1\n"
        );
    }

    /// 非 UTF-8（记事本 ANSI 存的 GBK 注释）与 UTF-16：按原编码回写，补改的行之外一个字节不动。
    #[test]
    fn client_config_round_trips_its_encoding() {
        // 「# 炉石日志」的 GBK 编码（不是合法 UTF-8）
        let comment: &[u8] = &[b'#', b' ', 0xC2, 0xAF, 0xCA, 0xAF, 0xC8, 0xD5, 0xD6, 0xBE];
        let mut gbk = comment.to_vec();
        gbk.extend_from_slice(b"\r\n[Log]\r\nFileSizeLimit.Int=10240\r\n");
        let (text, enc) = decode_log_config(&gbk);
        assert_eq!(enc, ConfigEncoding::Bytes);
        let (out, changed) = edit_client_config_text(&text);
        assert!(changed);
        let mut want = comment.to_vec();
        want.extend_from_slice(b"\r\n[Log]\r\nFileSizeLimit.Int=-1\r\n");
        assert_eq!(encode_log_config(&out, enc), want);
        let utf16 = encode_log_config("[Aurora]\r\nEnv=eu\r\n", ConfigEncoding::Utf16Le);
        let (text, enc) = decode_log_config(&utf16);
        let written = encode_log_config(&edit_client_config_text(&text).0, enc);
        assert_eq!(
            decode_log_config(&written),
            (
                "[Aurora]\r\nEnv=eu\r\n\r\n[Log]\r\nFileSizeLimit.Int=-1\r\n".to_string(),
                ConfigEncoding::Utf16Le
            )
        );
    }
}
