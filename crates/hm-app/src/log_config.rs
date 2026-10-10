//! `log.config` 自检与最小行内修正（`archive/electron-ts:src/main/hs/logConfig.ts` 的 Rust 对位）。
//!
//! 确保 `%LOCALAPPDATA%\Blizzard\Hearthstone\log.config` 打开了我们需要的四个日志开关。
//! 该文件被修改后需要**重启炉石客户端**才会生效；炉石退出时又会重写它，
//! 所以「改过 → 提示重启」的结论要能重算（通道 `recheck-log-config`）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `logConfigPath` | [`log_config_path`] |
//! | `editLogConfigText` | [`edit_log_config_text`] |
//! | `ensureLogConfig` | [`ensure_log_config`] |
//! | `clipLogConfigError` | [`clip_log_config_error`] |
//! | `LOG_CONFIG_NO_LOCALAPPDATA` | [`LOG_CONFIG_NO_LOCALAPPDATA`] |

use crate::context::Ctx;

/// 炉石日志大小上限键（`[Log]` 节）。用户裁定上限 1 G；单位按 KB 写，1 G = 1048576。
///
/// 注意：键名 `FileSizeLimit.Int` 与单位（KB）来自社区通行写法，仓库内无确证（全仓此前无此键），
/// **需真机核实**（见 `docs/Windows真机验收计划-2026-09-22.md` §4）。
const SIZE_LIMIT_KEY: &str = "FileSizeLimit.Int";

/// 1 G，单位 KB。
const SIZE_LIMIT_KB: &str = "1048576";

/// 必须打开的四个 section 与键值，外加 `[Log]` 的大小上限（顺序即写入顺序）。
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
    ("Log", &[(SIZE_LIMIT_KEY, SIZE_LIMIT_KB)]),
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

/// JS `String.prototype.trim`：比 Rust `str::trim` 多剥 U+FEFF（B1-12）。
///
/// 带 BOM 的文件首行是 `\u{feff}[Power]`：Rust 的 `trim` 不剥 BOM，section 头认不出，
/// 文件尾就会再追加一份同名 section（TS 那边 `trim()` 剥掉了，不会重复）。
fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

fn js_trim_start(s: &str) -> &str {
    s.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

/// `log.config` 读进来时的编码（B1-12）：写回保持原样，改动只落在我们补的 ASCII 行上。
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
    /// 用户的注释一个字节都不动（TS 是有损解码后写回，注释会变成替换字符）。
    Bytes,
}

/// 字节 → 文本 + 编码（B1-12）。旧实现 `read_to_string`：非 UTF-8 直接报错、四段永远不补。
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

/// 对 `log.config` 文本做**最小行内修正**（TS `editLogConfigText`）。
///
/// 行内编辑而非整档重生成（L-04）：注释、空行、未知 section / 键、文件前段的孤儿键
/// 原样保留，只改动需要修正的 `key=value` 行；缺失的键插到该 section 最后一个键行之后，
/// 缺失的 section 追加到文件尾。
///
/// 行尾风格跟随原文（首个换行是 CRLF 则全用 CRLF，否则 LF；空文件用 CRLF），
/// 末尾换行的有无也保持原样。
#[must_use]
pub fn edit_log_config_text(text: &str) -> (String, bool) {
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
        let s = js_trim(raw);
        if let Some(name) = s.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            if !name.is_empty() {
                section = Some(name.to_string());
                lines.push(ConfigLine {
                    text: raw.to_string(),
                    section: section.clone(),
                    key: None,
                });
                continue;
            }
        }
        let key = section.as_ref().and_then(|_| parse_key(s));
        lines.push(ConfigLine {
            text: raw.to_string(),
            section: section.clone(),
            key,
        });
    }

    let mut changed = false;
    for (name, keys) in REQUIRED {
        let header_idx = lines.iter().position(|l| {
            l.key.is_none()
                && l.section.as_deref() == Some(*name)
                && js_trim_start(&l.text).starts_with('[')
        });
        let Some(header_idx) = header_idx else {
            // 缺整个 section：追加到文件尾（前面留一个空行分隔）
            if lines.last().is_some_and(|l| !js_trim(&l.text).is_empty()) {
                lines.push(ConfigLine {
                    text: String::new(),
                    section: None,
                    key: None,
                });
            }
            lines.push(ConfigLine {
                text: format!("[{name}]"),
                section: Some((*name).to_string()),
                key: None,
            });
            for (k, v) in *keys {
                lines.push(ConfigLine {
                    text: format!("{k}={v}"),
                    section: Some((*name).to_string()),
                    key: Some((*k).to_string()),
                });
            }
            changed = true;
            continue;
        };
        for (k, v) in *keys {
            let idx = lines
                .iter()
                .position(|l| l.section.as_deref() == Some(*name) && l.key.as_deref() == Some(*k));
            if let Some(idx) = idx {
                let existing = parse_value(js_trim(&lines[idx].text)).unwrap_or_default();
                // 大小写不敏感比较（true/True 均可）
                if existing.eq_ignore_ascii_case(v) {
                    continue;
                }
                if *k == SIZE_LIMIT_KEY && size_limit_is_wide_enough(&existing, v) {
                    // 已是 -1（不限）或不小于我们要的值：只放宽不收紧，不往小改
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
                lines[idx] = ConfigLine {
                    text: format!("{k}={v}"),
                    section: Some((*name).to_string()),
                    key: Some((*k).to_string()),
                };
                changed = true;
                continue;
            }
            // 缺键：插到该 section（最后一次出现）最后一个键行之后；无键行则紧跟 section 头
            let mut insert_at = None;
            for i in (0..lines.len()).rev() {
                let l = &lines[i];
                if l.section.as_deref() != Some(*name) {
                    continue;
                }
                if l.key.is_some() || js_trim_start(&l.text).starts_with('[') {
                    insert_at = Some(i + 1);
                    break;
                }
            }
            let at = insert_at.unwrap_or(header_idx + 1);
            lines.insert(
                at,
                ConfigLine {
                    text: format!("{k}={v}"),
                    section: Some((*name).to_string()),
                    key: Some((*k).to_string()),
                },
            );
            changed = true;
        }
    }

    if !changed {
        return (text.to_string(), false);
    }
    let mut out = lines
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join(eol);
    if had_trailing_newline || text.is_empty() {
        out.push_str(eol);
    }
    (out, true)
}

/// 用户已有的大小上限是否不比 `want`（KB）更严：`-1`（不限）或数值 >= want 即视为足够宽松；
/// 非数字、0 或其它负数按「太严 / 无效」处理，会被改成 `want`。
fn size_limit_is_wide_enough(existing: &str, want: &str) -> bool {
    let (Ok(have), Ok(want)) = (existing.trim().parse::<i64>(), want.parse::<i64>()) else {
        return false;
    };
    have == -1 || have >= want
}

/// `^([\w.]+)\s*=\s*(.+)$` 的键部分。
fn parse_key(s: &str) -> Option<String> {
    let eq = s.find('=')?;
    let key = s[..eq].trim_end();
    if key.is_empty()
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
    {
        return None;
    }
    if s[eq + 1..].trim().is_empty() {
        return None;
    }
    Some(key.to_string())
}

/// 同上的值部分。
fn parse_value(s: &str) -> Option<String> {
    let eq = s.find('=')?;
    let v = s[eq + 1..].trim();
    (!v.is_empty()).then(|| v.to_string())
}

/// 读改写一遍（TS `ensureLogConfig`）。
///
/// 读字节（EIO / EACCES / EBUSY 等有限重试，TS `readTextFileWithRetry`）→ 按编码解码
/// （[`decode_log_config`]）→ 行内修正 → 按原编码写回（B1-12）。
///
/// # Errors
///
/// 读取失败（非「文件不存在」）直接返回 `Err`（L-05）：绝不能把读不到当空文件，
/// 否则用户原有的 `[Zone]` `[FullScreenFX]` 等 section 会被「补齐」成只剩我们要的四个。
pub fn ensure_log_config(local_app_data: &str) -> std::io::Result<(String, bool)> {
    let file = log_config_path(local_app_data);
    let (text, encoding) = match hm_data::fs::read_bytes_with_retry(std::path::Path::new(&file)) {
        Ok(bytes) => decode_log_config(&bytes),
        // ENOENT = 首次生成；其它错误（EACCES / EIO / EISDIR）必须中止
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            (String::new(), ConfigEncoding::Utf8 { bom: false })
        }
        Err(e) => return Err(e),
    };
    let (edited, changed) = edit_log_config_text(&text);
    if changed {
        hm_data::fs::write_file_atomic(
            std::path::Path::new(&file),
            &encode_log_config(&edited, encoding),
            hm_data::fs::AtomicWriteOptions::fast(),
        )
        .map_err(hm_data::fs::FsError::into_io)?;
    }
    Ok((file, changed))
}

/// 一次 `log.config` 自检的 IO 结论（C1-06）：[`run_hs_log_config`] 在 `Ctx` 锁**外**跑出，
/// 再由 [`apply_hs_log_config`] 落进 [`Ctx`]（纯内存）。旧入口在 `Ctx` 锁内读改写炉石的配置文件。
#[derive(Debug)]
pub enum HsLogConfigRun {
    /// `--smoke`：冒烟不该改用户的炉石配置
    Skipped,
    /// 读不到 `%LOCALAPPDATA%`（非 Windows 开发宿主必然走这条）
    NoLocalAppData,
    /// 读改写的结论（`(路径, 是否真的改写了)`）
    Done(std::io::Result<(String, bool)>),
}

/// 启动期、`recheck-log-config` 与「炉石刚退出」共用的那条路径的 IO 一半
/// （TS `bootEnv.ensureHsLogConfig`）。**做文件 IO：在 `Ctx` 锁外调**（C1-06）。
#[must_use]
pub fn run_hs_log_config(smoke: bool) -> HsLogConfigRun {
    if smoke {
        return HsLogConfigRun::Skipped;
    }
    let Some(local) = local_app_data() else {
        return HsLogConfigRun::NoLocalAppData;
    };
    HsLogConfigRun::Done(ensure_log_config(&local))
}

/// 锁内那一半：把 [`run_hs_log_config`] 的结论写进 [`Ctx`]（纯内存，随 `state` 下发）。
pub fn apply_hs_log_config(ctx: &mut Ctx, run: HsLogConfigRun, now_ms: i64) {
    match run {
        HsLogConfigRun::Skipped => {}
        HsLogConfigRun::NoLocalAppData => {
            // 状态页显示「日志配置不可用」而不是假装成功
            ctx.log_config_error = Some(LOG_CONFIG_NO_LOCALAPPDATA.to_string());
            ctx.log_config_changed = false;
        }
        HsLogConfigRun::Done(result) => apply_log_config_result(ctx, result, now_ms),
    }
}

/// `%LOCALAPPDATA%`；读不到（非 Windows 开发宿主）为 `None`。
#[must_use]
pub fn local_app_data() -> Option<String> {
    std::env::var("LOCALAPPDATA").ok().filter(|s| !s.is_empty())
}

/// 把一次 [`ensure_log_config`] 的结果落进 [`Ctx`]（F2-01）。
///
/// 「真的改写了」才记一笔 [`LogConfigWrite`]；文件本来就合规（含「我已重启」重跑时发现已合规）
/// **不清**那一笔——此前 `changed=false` 直接把「需要重启」清掉，玩家没重启、点一下就绿，
/// 第一局静默不记录。「需要重启」只由 [`log_config_restart_pending`] 按进程创建时间判定。
pub fn apply_log_config_result(
    ctx: &mut Ctx,
    result: std::io::Result<(String, bool)>,
    now_ms: i64,
) {
    match result {
        Ok((_, changed)) => {
            if changed {
                let hs = ctx.onboard.hs_launch;
                ctx.onboard.log_config_write = Some(LogConfigWrite {
                    at_ms: now_ms,
                    probe: hs.probed.then_some(hs.pid),
                });
            }
            ctx.log_config_error = None;
            ctx.log_config_changed = log_config_restart_pending(
                ctx.onboard.log_config_write.as_ref(),
                &ctx.onboard.hs_launch,
            );
        }
        Err(e) => {
            ctx.log_config_error = Some(clip_log_config_error(&e.to_string(), 300));
            ctx.log_config_changed = false;
        }
    }
}

/* ─────────────── 「需要重启炉石」的客观判定（F2-01） ─────────────── */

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

/// 写入 `log.config` 之后，炉石是否**仍需重启**才能开始输出对局日志（F2-01）。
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

/// 炉石启动后多久还没有任何对局日志才告警（F2-01）：登录 / 进主界面通常 20–40 s。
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

/// 「炉石在跑、却没有输出对局日志」（F2-01）：配置写了但没生效（被还原 / 被别的工具改回 /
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

/// 按日志根目录探测最新会话目录里的两份日志（进程探测那一拍调，锁外做）。
#[must_use]
pub fn probe_session_logs(logs_dir: &str) -> SessionLogs {
    let root = std::path::Path::new(logs_dir);
    if logs_dir.trim().is_empty() || !root.is_dir() {
        return SessionLogs::NoLogsDir;
    }
    match crate::watcher::find_newest_session_dir(root) {
        None => SessionLogs::NoSession,
        Some(dir) => SessionLogs::Session {
            power: dir.join("Power.log").is_file(),
            loading: dir.join("LoadingScreen.log").is_file(),
        },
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
        clip_log_config_error, decode_log_config, edit_log_config_text, encode_log_config,
        ensure_log_config, hs_logs_silent, log_config_path, log_config_restart_pending,
        required_log_config_text, ConfigEncoding, HsLaunch, LogConfigWrite, SessionLogs,
        HS_LOGS_SILENT_GRACE_MS,
    };

    /// 在临时目录里摆一份 `log.config`（路径拼法同生产：`<LOCALAPPDATA>\Blizzard\Hearthstone\log.config`）。
    fn staged(bytes: &[u8]) -> (tempfile::TempDir, String, std::path::PathBuf) {
        let dir = tempfile::tempdir().expect("临时目录");
        let local = dir.path().join("local").to_string_lossy().into_owned();
        let file = std::path::PathBuf::from(log_config_path(&local));
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).expect("建目录");
        }
        std::fs::write(&file, bytes).expect("写 log.config");
        (dir, local, file)
    }

    /// B1-12 ②：带 BOM 的文件首个 section 头也要认出来（JS `trim()` 剥 U+FEFF），
    /// 不得在文件尾再追加一份 `[Power]`。
    #[test]
    fn bom_prefixed_section_header_is_recognised() {
        let src = "\u{feff}[Power]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n";
        let (out, _) = edit_log_config_text(src);
        assert_eq!(out.matches("[Power]").count(), 1, "{out}");
        // 读写一圈：BOM 原样保留、仍只有一份
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(src.trim_start_matches('\u{feff}').as_bytes());
        let (_tmp, local, file) = staged(&bytes);
        let (_, changed) = ensure_log_config(&local).expect("修正");
        assert!(changed, "缺另外三段");
        let written = std::fs::read(&file).expect("读回");
        assert!(written.starts_with(&[0xEF, 0xBB, 0xBF]), "BOM 保留");
        let text = String::from_utf8(written[3..].to_vec()).expect("UTF-8");
        assert_eq!(text.matches("[Power]").count(), 1);
        assert!(text.contains("[Arena]"));
    }

    /// B1-12 ①：记事本 ANSI（GBK）写的中文注释——旧实现 `read_to_string` 直接报错、
    /// 永远「日志配置失败」。现在照补四段，注释字节一个不动。
    #[test]
    fn ansi_file_with_gbk_comment_is_fixed_and_preserved() {
        // 「# 炉石日志」的 GBK 编码
        let comment: &[u8] = &[b'#', b' ', 0xC2, 0xAF, 0xCA, 0xAF, 0xC8, 0xD5, 0xD6, 0xBE];
        let mut bytes = comment.to_vec();
        bytes.extend_from_slice(b"\r\n[Power]\r\nLogLevel=0\r\n");
        let (_tmp, local, file) = staged(&bytes);
        let (_, changed) = ensure_log_config(&local).expect("非 UTF-8 也要能修");
        assert!(changed);
        let written = std::fs::read(&file).expect("读回");
        assert!(written.starts_with(comment), "GBK 注释原样保留");
        let (text, enc) = decode_log_config(&written);
        assert_eq!(enc, ConfigEncoding::Bytes);
        assert!(text.contains("\r\nLogLevel=1\r\n"), "{text:?}");
        for s in ["[Power]", "[Decks]", "[LoadingScreen]", "[Arena]"] {
            assert_eq!(text.matches(s).count(), 1, "{s}");
        }
    }

    /// B1-12：记事本「Unicode」（UTF-16LE + BOM）读得懂，并按原编码写回。
    #[test]
    fn utf16_file_round_trips_in_its_own_encoding() {
        let src = "[Power]\r\nLogLevel=1\r\n";
        let bytes = encode_log_config(src, ConfigEncoding::Utf16Le);
        assert_eq!(&bytes[..2], &[0xFF, 0xFE]);
        assert_eq!(
            decode_log_config(&bytes),
            (src.to_string(), ConfigEncoding::Utf16Le)
        );
        let be = encode_log_config(src, ConfigEncoding::Utf16Be);
        assert_eq!(decode_log_config(&be).0, src);
        let (_tmp, local, file) = staged(&bytes);
        let (_, changed) = ensure_log_config(&local).expect("修正");
        assert!(changed);
        let (text, enc) = decode_log_config(&std::fs::read(&file).expect("读回"));
        assert_eq!(enc, ConfigEncoding::Utf16Le);
        assert!(text.contains("[LoadingScreen]"));
    }

    const T: i64 = 1_758_600_000_000;

    fn running(pid: u32, created_ms: Option<i64>) -> HsLaunch {
        HsLaunch {
            probed: true,
            pid: Some(pid),
            created_ms,
        }
    }

    /// F2-01：炉石创建于写入之前 → 需要重启；创建于写入之后（真重启过）→ 不需要。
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

    /// F2-01 反向误报：写入时 / 之后炉石没在跑 → 下次启动自然生效，不挂 warn。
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

    /// F2-01：炉石在跑过宽限期、会话目录里两份日志都没有 → 沉默；有任一份或未过宽限期 → 不报。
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
        for s in ["[Power]", "[Decks]", "[LoadingScreen]", "[Arena]", "[Log]"] {
            assert!(text.contains(s), "缺 {s}");
        }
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
        for s in ["[Power]", "[Decks]", "[LoadingScreen]", "[Arena]"] {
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

    /// 并入自已删除的 `hm_core::log::config` 副本（TD-01）：全部达标（含大写 `True`、
    /// 更高的 `LogLevel`、比要求更宽的 `[Log]` 大小上限）时一字不改。
    #[test]
    fn fully_compliant_file_is_untouched() {
        let src = "[Power]\nLogLevel=2\nFilePrinting=True\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n[Decks]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=false\n[LoadingScreen]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n[Arena]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n[Log]\nFileSizeLimit.Int=2097152\n";
        let (out, changed) = edit_log_config_text(src);
        assert!(!changed, "全部达标时不得改写：\n{out}");
        assert_eq!(out, src);
    }

    #[test]
    fn size_limit_is_added_and_never_narrowed() {
        let (out, changed) = edit_log_config_text("");
        assert!(changed);
        assert!(out.contains("[Log]\r\nFileSizeLimit.Int=1048576"), "{out}");
        // 缺键：[Log] 已存在时补进去
        let (out, _) = edit_log_config_text("[Log]\nFoo=1\n");
        assert!(out.contains("FileSizeLimit.Int=1048576"));
        // 已是不限 / 更大：原样保留
        for keep in ["-1", "2097152", "1048576"] {
            let src = format!("[Log]\nFileSizeLimit.Int={keep}\n");
            let (out, _) = edit_log_config_text(&src);
            assert!(
                out.contains(&format!("FileSizeLimit.Int={keep}\n")),
                "{keep}: {out}"
            );
            assert_eq!(out.matches("FileSizeLimit.Int").count(), 1);
        }
        // 更小 / 无效：提到 1 G
        for low in ["10240", "0", "-5", "big"] {
            let src = format!("[Log]\nFileSizeLimit.Int={low}\n");
            let (out, changed) = edit_log_config_text(&src);
            assert!(changed, "{low}");
            assert!(out.contains("FileSizeLimit.Int=1048576"), "{low}: {out}");
            assert_eq!(out.matches("FileSizeLimit.Int").count(), 1);
        }
    }
}
