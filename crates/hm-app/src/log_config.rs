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

/// 必须打开的四个 section 与键值（顺序即写入顺序）。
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
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| unit([c[0], c[1]])).collect();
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

/// `^(\w+)\s*=\s*(.+)$` 的键部分。
fn parse_key(s: &str) -> Option<String> {
    let eq = s.find('=')?;
    let key = s[..eq].trim_end();
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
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

/// 启动期与 `recheck-log-config` 共用的那条路径（TS `bootEnv.ensureHsLogConfig`）。
///
/// `smoke` 为真时跳过（冒烟不该改用户的炉石配置）。结果写进 [`Ctx`]，随 `state` 下发。
pub fn ensure_hs_log_config(ctx: &mut Ctx, smoke: bool) {
    if smoke {
        return;
    }
    let Some(local) = std::env::var("LOCALAPPDATA").ok().filter(|s| !s.is_empty()) else {
        // 非 Windows 开发宿主必然走这条；状态页显示「日志配置不可用」而不是假装成功
        ctx.log_config_error = Some(LOG_CONFIG_NO_LOCALAPPDATA.to_string());
        ctx.log_config_changed = false;
        return;
    };
    match ensure_log_config(&local) {
        Ok((_, changed)) => {
            ctx.log_config_changed = changed;
            ctx.log_config_error = None;
        }
        Err(e) => {
            ctx.log_config_error = Some(clip_log_config_error(&e.to_string(), 300));
            ctx.log_config_changed = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        clip_log_config_error, decode_log_config, edit_log_config_text, encode_log_config,
        ensure_log_config, log_config_path, ConfigEncoding,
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
    /// 更高的 `LogLevel`）时一字不改。
    #[test]
    fn fully_compliant_file_is_untouched() {
        let src = "[Power]\nLogLevel=2\nFilePrinting=True\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n[Decks]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=false\n[LoadingScreen]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n[Arena]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n";
        let (out, changed) = edit_log_config_text(src);
        assert!(!changed, "全部达标时不得改写：\n{out}");
        assert_eq!(out, src);
    }
}
