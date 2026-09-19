//! `src/main/hs/logConfig.ts` 的**纯函数**部分：`log.config` 的最小行内编辑。
//!
//! 读写盘（`readTextFileWithRetry` / `writeFileAtomic`）留给 `hm-data::fs` / `hm-app`；
//! 这里只做文本 → 文本的变换，便于逐字节对拍。
//!
//! 确保 `%LOCALAPPDATA%\Blizzard\Hearthstone\log.config` 打开了我们需要的日志开关。
//! 该文件被修改后需要重启炉石客户端才会生效。

use std::sync::LazyLock;

use regex::Regex;

/// 需要保证的 section → 键值（顺序即写入顺序，与 TS 的 `Object.entries` 一致）。
pub const REQUIRED: [(&str, [(&str, &str); 5]); 4] = [
    (
        "Power",
        [
            ("LogLevel", "1"),
            ("FilePrinting", "true"),
            ("ConsolePrinting", "false"),
            ("ScreenPrinting", "false"),
            ("Verbose", "true"),
        ],
    ),
    (
        "Decks",
        [
            ("LogLevel", "1"),
            ("FilePrinting", "true"),
            ("ConsolePrinting", "false"),
            ("ScreenPrinting", "false"),
            ("Verbose", "false"),
        ],
    ),
    (
        "LoadingScreen",
        [
            ("LogLevel", "1"),
            ("FilePrinting", "true"),
            ("ConsolePrinting", "false"),
            ("ScreenPrinting", "false"),
            ("Verbose", "true"),
        ],
    ),
    (
        "Arena",
        [
            ("LogLevel", "1"),
            ("FilePrinting", "true"),
            ("ConsolePrinting", "false"),
            ("ScreenPrinting", "false"),
            ("Verbose", "true"),
        ],
    ),
];

pub const LOG_CONFIG_NO_LOCALAPPDATA: &str = "LOCALAPPDATA unavailable";

/// `%LOCALAPPDATA%\Blizzard\Hearthstone\log.config`（Windows 分隔符，纯字符串拼接）。
#[must_use]
pub fn log_config_path(local_app_data: &str) -> String {
    let base = local_app_data.trim_end_matches(['/', '\\']);
    format!("{base}\\Blizzard\\Hearthstone\\log.config")
}

#[must_use]
pub fn log_config_has_local_app_data(local_app_data: Option<&str>) -> bool {
    local_app_data.is_some_and(|s| !s.is_empty())
}

#[must_use]
pub fn log_config_should_ensure(smoke: bool) -> bool {
    !smoke
}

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

static RE_SECTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[(.+)\]$").expect("section"));
static RE_KV: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([0-9A-Za-z_]+)\s*=\s*(.+)$").expect("kv"));
static RE_EXISTING_VALUE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*[0-9A-Za-z_]+\s*=\s*(.+)$").expect("existing"));
static RE_HEADER_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\[").expect("header"));

/// 对 `log.config` 文本做最小行内修正，返回新文本与是否有改动。
///
/// 行内编辑而非整档重生成（L-04）：注释、空行、未知 section / 键、文件前段的孤儿键原样保留，
/// 只改动需要修正的 `key=value` 行；缺失的键插到该 section 最后一个键行之后，
/// 缺失的 section 追加到文件尾。行尾风格跟随原文（首个换行是 CRLF 则全用 CRLF，
/// 否则 LF；空文件用 CRLF），末尾换行的有无也保持原样。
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
        // JS `text.split(/\r?\n/)`
        text.split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .collect()
    };
    if had_trailing_newline {
        raw_lines.pop();
    }

    let mut lines: Vec<ConfigLine> = Vec::with_capacity(raw_lines.len());
    let mut section: Option<String> = None;
    for raw in raw_lines {
        let s = raw.trim();
        if let Some(sm) = RE_SECTION.captures(s) {
            section = Some(sm[1].to_owned());
            lines.push(ConfigLine {
                text: raw.to_owned(),
                section: section.clone(),
                key: None,
            });
            continue;
        }
        let key = RE_KV
            .captures(s)
            .filter(|_| section.is_some())
            .map(|kv| kv[1].to_owned());
        lines.push(ConfigLine {
            text: raw.to_owned(),
            section: section.clone(),
            key,
        });
    }

    let mut changed = false;
    for (name, keys) in REQUIRED {
        let header_idx = lines.iter().position(|l| {
            l.key.is_none()
                && l.section.as_deref() == Some(name)
                && RE_HEADER_LINE.is_match(&l.text)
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
                section: Some(name.to_owned()),
                key: None,
            });
            for (k, v) in keys {
                lines.push(ConfigLine {
                    text: format!("{k}={v}"),
                    section: Some(name.to_owned()),
                    key: Some(k.to_owned()),
                });
            }
            changed = true;
            continue;
        };
        for (k, v) in keys {
            let idx = lines
                .iter()
                .position(|l| l.section.as_deref() == Some(name) && l.key.as_deref() == Some(k));
            if let Some(idx) = idx {
                let existing = RE_EXISTING_VALUE
                    .captures(lines[idx].text.trim())
                    .map(|c| c[1].to_owned())
                    .unwrap_or_default();
                // 大小写不敏感比较（true/True 均可）
                if existing.eq_ignore_ascii_case(v) {
                    continue;
                }
                if k == "LogLevel" {
                    // 保留用户配置的更高 LogLevel；低于所需最小值（如 0=静默无日志）或非数字时强制提升
                    if let Ok(level) = existing.trim().parse::<f64>() {
                        if level.is_finite() && level >= v.parse::<f64>().unwrap_or(0.0) {
                            continue;
                        }
                    }
                }
                lines[idx] = ConfigLine {
                    text: format!("{k}={v}"),
                    section: Some(name.to_owned()),
                    key: Some(k.to_owned()),
                };
                changed = true;
                continue;
            }
            // 缺键：插到该 section（最后一次出现）最后一个键行之后；无键行则紧跟 section 头
            let mut insert_at: Option<usize> = None;
            for i in (0..lines.len()).rev() {
                let l = &lines[i];
                if l.section.as_deref() != Some(name) {
                    continue;
                }
                if l.key.is_some() || RE_HEADER_LINE.is_match(&l.text) {
                    insert_at = Some(i + 1);
                    break;
                }
            }
            let at = insert_at.unwrap_or(header_idx + 1);
            lines.insert(
                at,
                ConfigLine {
                    text: format!("{k}={v}"),
                    section: Some(name.to_owned()),
                    key: Some(k.to_owned()),
                },
            );
            changed = true;
        }
    }

    if !changed {
        return (text.to_owned(), false);
    }
    let body: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    let mut out = body.join(eol);
    if had_trailing_newline || text.is_empty() {
        out.push_str(eol);
    }
    (out, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_gets_all_sections() {
        let (out, changed) = edit_log_config_text("");
        assert!(changed);
        for (name, _) in REQUIRED {
            assert!(out.contains(&format!("[{name}]")), "缺 section {name}");
        }
        assert!(out.ends_with("\r\n"));
    }

    #[test]
    fn unknown_sections_and_comments_survive() {
        let src = "# 我的注释\r\n[Zone]\r\nLogLevel=1\r\n";
        let (out, changed) = edit_log_config_text(src);
        assert!(changed);
        assert!(out.contains("# 我的注释"));
        assert!(out.contains("[Zone]"));
        assert!(out.contains("[Power]"));
    }

    #[test]
    fn higher_log_level_is_kept() {
        let src = "[Power]\nLogLevel=2\nFilePrinting=True\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n[Decks]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=false\n[LoadingScreen]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n[Arena]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n";
        let (out, changed) = edit_log_config_text(src);
        assert!(!changed, "全部达标时不得改写：\n{out}");
        assert!(out.contains("LogLevel=2"));
    }

    #[test]
    fn missing_key_is_inserted_after_last_key() {
        let src = "[Power]\r\nLogLevel=1\r\nFilePrinting=true\r\nConsolePrinting=false\r\nScreenPrinting=false\r\n";
        let (out, changed) = edit_log_config_text(src);
        assert!(changed);
        let power_block = out.split("[Decks]").next().unwrap_or("");
        assert!(power_block.contains("Verbose=true"));
    }

    #[test]
    fn path_and_clip_helpers() {
        assert_eq!(
            log_config_path(r"C:\Users\me\AppData\Local"),
            r"C:\Users\me\AppData\Local\Blizzard\Hearthstone\log.config"
        );
        assert!(log_config_has_local_app_data(Some("x")));
        assert!(!log_config_has_local_app_data(None));
        assert!(log_config_should_ensure(false));
        assert_eq!(clip_log_config_error("中文错误信息", 2), "中文");
    }
}
