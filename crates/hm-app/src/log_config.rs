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
        let s = raw.trim();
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
                && l.text.trim_start().starts_with('[')
        });
        let Some(header_idx) = header_idx else {
            // 缺整个 section：追加到文件尾（前面留一个空行分隔）
            if lines.last().is_some_and(|l| !l.text.trim().is_empty()) {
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
                let existing = parse_value(lines[idx].text.trim()).unwrap_or_default();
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
                if l.key.is_some() || l.text.trim_start().starts_with('[') {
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
/// # Errors
///
/// 读取失败（非「文件不存在」）直接返回 `Err`（L-05）：绝不能把读不到当空文件，
/// 否则用户原有的 `[Zone]` `[FullScreenFX]` 等 section 会被「补齐」成只剩我们要的四个。
pub fn ensure_log_config(local_app_data: &str) -> std::io::Result<(String, bool)> {
    let file = log_config_path(local_app_data);
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        // ENOENT = 首次生成；其它错误（EACCES / EIO / EISDIR）必须中止
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let (edited, changed) = edit_log_config_text(&text);
    if changed {
        hm_data::fs::write_file_atomic(
            std::path::Path::new(&file),
            edited.as_bytes(),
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
    use super::{clip_log_config_error, edit_log_config_text, log_config_path};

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
