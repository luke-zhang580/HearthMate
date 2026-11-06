//! JS 正则（非 Unicode 模式）到 `regex` crate 语法的翻译。
//!
//! 差异点逐一抹平：`\b` / `\w` / `\d` 在 JS 里只认 ASCII，`\s` 是 JS 的空白集合（含 U+FEFF、不含
//! U+0085），`.` 不匹配四种行终止符；`i` 标志不交给 Rust 的 Unicode 大小写折叠（它会让 `k` 匹配
//! 开尔文符号 U+212A、`s` 匹配 U+017F），而是把 ASCII 字母展开成 `[aA]`——与 JS 非 Unicode 模式的
//! Canonicalize 逐字一致。断言分组（lookaround）与反向引用 Rust 不支持，翻译时报错。

use regex::Regex;

pub(crate) use crate::util::{is_js_space, js_trim};
use crate::util::{JS_DOT, JS_WS_CLASS};

/// `String.prototype.trimEnd`
pub(crate) fn js_trim_end(s: &str) -> &str {
    s.trim_end_matches(is_js_space)
}

/// `.replace(/\s+/g, ' ')`
pub(crate) fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_ws = false;
    for c in s.chars() {
        if is_js_space(c) {
            if !in_ws {
                out.push(' ');
                in_ws = true;
            }
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

/// `text.split(/\r?\n/)`
pub(crate) fn split_crlf(s: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = s.split('\n').collect();
    let last = parts.len().saturating_sub(1);
    for part in parts.iter_mut().take(last) {
        if let Some(stripped) = part.strip_suffix('\r') {
            *part = stripped;
        }
    }
    parts
}

/// 编译一条按 JS 写法给出的正则（`src` 即 JS 的 `re.source`，`flags` 认 g / i / m / s）。
pub(crate) fn js_regex(src: &str, flags: &str) -> crate::Result<Regex> {
    let pattern = translate(src, flags)?;
    Ok(Regex::new(&pattern)?)
}

fn translate(src: &str, flags: &str) -> crate::Result<String> {
    if flags.contains(['u', 'v', 'y']) {
        return Err(format!("不支持的正则标志：{flags}").into());
    }
    let ci = flags.contains('i');
    let dot_all = flags.contains('s');
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len() * 2);
    if flags.contains('m') {
        out.push_str("(?m)");
    }
    let mut i = 0;
    let mut in_class = false;
    while i < chars.len() {
        if in_class {
            i = class_char(&chars, i, ci, &mut out, &mut in_class)?;
            continue;
        }
        let c = chars[i];
        match c {
            '\\' => {
                i = escape(&chars, i, &mut out)?;
                continue;
            }
            '[' => {
                let head: String = chars[i..].iter().take(6).collect();
                if head == r"[\s\S]" || head == r"[\S\s]" {
                    out.push_str("(?s:.)");
                    i += 6;
                    continue;
                }
                out.push('[');
                i += 1;
                if chars.get(i) == Some(&'^') {
                    out.push('^');
                    i += 1;
                }
                if chars.get(i) == Some(&']') {
                    return Err(format!("不支持 JS 的空字符类：{src}").into());
                }
                in_class = true;
                continue;
            }
            '(' if chars.get(i + 1) == Some(&'?') => {
                i = group_prefix(&chars, i, &mut out)?;
                continue;
            }
            '.' => out.push_str(if dot_all { "(?s:.)" } else { JS_DOT }),
            ']' => out.push_str(r"\]"),
            c if ci && c.is_ascii_alphabetic() => {
                out.push('[');
                out.push(c.to_ascii_lowercase());
                out.push(c.to_ascii_uppercase());
                out.push(']');
            }
            c => out.push(c),
        }
        i += 1;
    }
    if in_class {
        return Err(format!("字符类没有收尾：{src}").into());
    }
    Ok(out)
}

fn group_prefix(chars: &[char], i: usize, out: &mut String) -> crate::Result<usize> {
    match chars.get(i + 2) {
        Some(':') => {
            out.push_str("(?:");
            Ok(i + 3)
        }
        Some('<')
            if chars
                .get(i + 3)
                .is_some_and(|c| c.is_ascii_alphabetic() || *c == '_') =>
        {
            let close = chars[i..]
                .iter()
                .position(|c| *c == '>')
                .ok_or("命名分组缺 >")?;
            out.extend(&chars[i..=i + close]);
            Ok(i + close + 1)
        }
        _ => Err("Rust regex 不支持断言分组（lookaround）".into()),
    }
}

fn hex_escape(chars: &[char], i: usize, kind: char, out: &mut String) -> crate::Result<usize> {
    let len = if kind == 'u' { 4 } else { 2 };
    let digits: String = chars.iter().skip(i + 2).take(len).collect();
    if digits.chars().count() != len || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("不支持的正则转义 \\{kind}{digits}").into());
    }
    out.push_str(r"\x{");
    out.push_str(&digits);
    out.push('}');
    Ok(i + 2 + len)
}

fn escape(chars: &[char], i: usize, out: &mut String) -> crate::Result<usize> {
    let Some(&e) = chars.get(i + 1) else {
        return Err("正则以反斜杠结尾".into());
    };
    match e {
        'b' => out.push_str(r"(?-u:\b)"),
        'B' => out.push_str(r"(?-u:\B)"),
        'd' => out.push_str("[0-9]"),
        'D' => out.push_str("[^0-9]"),
        'w' => out.push_str("[0-9A-Za-z_]"),
        'W' => out.push_str("[^0-9A-Za-z_]"),
        's' => {
            out.push('[');
            out.push_str(JS_WS_CLASS);
            out.push(']');
        }
        'S' => {
            out.push_str("[^");
            out.push_str(JS_WS_CLASS);
            out.push(']');
        }
        'n' | 'r' | 't' | 'f' | 'v' => {
            out.push('\\');
            out.push(e);
        }
        'u' | 'x' => return hex_escape(chars, i, e, out),
        '<' | '>' => out.push(e),
        c if c.is_ascii_punctuation() => {
            out.push('\\');
            out.push(c);
        }
        _ => return Err(format!("不支持的正则转义 \\{e}").into()),
    }
    Ok(i + 2)
}

fn class_char(
    chars: &[char],
    i: usize,
    ci: bool,
    out: &mut String,
    in_class: &mut bool,
) -> crate::Result<usize> {
    let c = chars[i];
    match c {
        ']' => {
            out.push(']');
            *in_class = false;
            Ok(i + 1)
        }
        '\\' => {
            let Some(&e) = chars.get(i + 1) else {
                return Err("正则以反斜杠结尾".into());
            };
            match e {
                'd' => out.push_str("0-9"),
                'w' => out.push_str("0-9A-Za-z_"),
                's' => out.push_str(JS_WS_CLASS),
                'b' => out.push_str(r"\x08"),
                'n' | 'r' | 't' | 'f' | 'v' => {
                    out.push('\\');
                    out.push(e);
                }
                'u' | 'x' => return hex_escape(chars, i, e, out),
                p if p.is_ascii_punctuation() => {
                    out.push('\\');
                    out.push(p);
                }
                _ => return Err(format!("字符类里不支持 \\{e}").into()),
            }
            Ok(i + 2)
        }
        '[' | '&' | '~' => {
            out.push('\\');
            out.push(c);
            Ok(i + 1)
        }
        c if ci && c.is_ascii_alphabetic() => {
            let range_end = chars
                .get(i + 2)
                .filter(|d| chars.get(i + 1) == Some(&'-') && d.is_ascii_alphabetic());
            if let Some(&d) = range_end {
                for (lo, hi) in [
                    (c.to_ascii_lowercase(), d.to_ascii_lowercase()),
                    (c.to_ascii_uppercase(), d.to_ascii_uppercase()),
                ] {
                    out.push(lo);
                    out.push('-');
                    out.push(hi);
                }
                Ok(i + 3)
            } else {
                out.push(c.to_ascii_lowercase());
                out.push(c.to_ascii_uppercase());
                Ok(i + 1)
            }
        }
        c => {
            out.push(c);
            Ok(i + 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{js_regex, split_crlf};

    #[test]
    fn js_regex_uses_ascii_semantics() {
        let re = js_regex(r"\bfrom the ka[- ]?c'?s travel agency\b", "i").unwrap();
        assert!(re.is_match("Discover a card From The Ka-C's Travel Agency."));
        let kelvin = js_regex("k", "i").unwrap();
        assert!(kelvin.is_match("K"));
        assert!(!kelvin.is_match("\u{212A}"));
        // JS 的 \b 只认 ASCII 单词字符：a 与 é 之间算边界（Unicode \b 不算）
        let word = js_regex(r"a\b", "").unwrap();
        assert!(word.is_match("aé"));
        let ws = js_regex(r"^\s+$", "").unwrap();
        assert!(ws.is_match("\u{feff}\u{a0}"));
        assert!(!ws.is_match("\u{85}"));
        assert!(js_regex(r"(?=x)", "").is_err());
        assert_eq!(split_crlf("a\r\nb\nc\r"), ["a", "b", "c\r"]);
    }
}
