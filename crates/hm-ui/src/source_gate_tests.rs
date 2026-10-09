//! hm-ui 源码门禁（原生单测，随 hm-ui 门禁的 `cargo test` 跑；只读本 crate 的 `src/` 与仓库 `locales/`，不编 wasm、
//! 不开浏览器）。r14-p3-misc 补的两条：
//!
//! 1. **i18n 键存在性**（LOG-r12 §6.2「hm-ui i18n 键存在性无门禁」）：生产代码里以字面量引用的文案键，必须在
//!    `locales/zh-CN.json` 与 `locales/en-US.json` 里都有。识别的写法：
//!    - 取词方法 `.t("…")` / `.get("…")` / `.fmt("…", …)` / `.fmt_plural("…", …)`（[`crate::i18n::Tr`]）与
//!      `.text` / `.text_or` / `.format` / `.format_or` / `.format_plural`（[`crate::i18n::I18n`]），字面量须是
//!      「段.段」形状（与 `scripts/i18n-audit.mjs` 对 `.text("…")` 的口径相同；`.get("lang")` 这类不带点的是 JSON 取键）；
//!    - 首参是取词句柄的辅助函数 `t_or(tr, "…", …)` / `fmt_plural_num(tr, "…", …)`，以及 `UiText::key("…")` /
//!      `UiText::with_vars("…", …)`；
//!    - `view!` 里的 `data-i18n="…"` / `data-i18n-placeholder` / `data-i18n-aria` / `data-i18n-tip`（值任意形状）。
//!
//!    不算的：注释、`#[cfg(test)]` 条目、`*_tests.rs` 整个文件；拼出来的动态键（`format!("class.{x}")`、`t_enum` 前缀）
//!    由 `scripts/i18n-audit.mjs` 的动态键族登记管。`scripts/i18n-audit.mjs --check` 只认 `.t("…")` / `.text("…")`
//!    两种写法，这里补齐 hm-ui 其余的取词入口。
//! 2. **`view!` 属性值里的裸 `>`**（NEW-r11-hmui-05；94da61de 的回放「下一步」按钮 `disabled=move || cur() >= …`
//!    就是这样坏的）：rstml 把开标签里第一个不在 `{}` / `()` / `[]` 里的 `>` 当成标签结束
//!    （`rstml-0.12.1/src/node/parse.rs:144-148` `parse_tokens_with_conflicted_ending` + `OpenTagEnd`），属性值里的
//!    比较 / `->` / `=>` 不加花括号时其后的属性被吞成文本，编得过、行为错，原生单测与 clippy 都抓不到。这里在每个
//!    开标签里找那个 `>`，按三条判它是不是运算符：前一字符是 `-` / `=`（`->` / `=>`）；后一字符是 `=` / `>`
//!    （`>=` / `>>`）；所在属性值是不带花括号 / 引号的表达式，`>` 前是空白、同一行后面还接着表达式（`a > b`）。
//!    规则沿用 r11 验收方的扫描器（`ir2/accept-r11/r11-hmui.md` §1 写法审计行），先用自测片段锁住命中与不误报。

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Map, Value};

const ZH: &str = include_str!("../../../locales/zh-CN.json");
const EN: &str = include_str!("../../../locales/en-US.json");

/* ───────────────────────── 源码遮罩 ───────────────────────── */

/// 源码的两份等长字符副本：`code` 只把注释换成空格（字符串原样，取字面量用）；`bare` 再把字符串 / 字符字面量的
/// 内容也换成空格（引号保留，配括号、找 `view!` 与标签边界用）。换行一律保留，行号按原文算。
struct Masked {
    code: Vec<char>,
    bare: Vec<char>,
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn blank(v: &mut [char], from: usize, to: usize) {
    let to = to.min(v.len());
    if from >= to {
        return;
    }
    for c in &mut v[from..to] {
        if *c != '\n' {
            *c = ' ';
        }
    }
}

/// 块注释（可嵌套）结束后的下标。
fn block_comment_end(s: &[char], start: usize) -> usize {
    let mut depth = 0usize;
    let mut i = start;
    while i + 1 < s.len() {
        if s[i] == '/' && s[i + 1] == '*' {
            depth += 1;
            i += 2;
        } else if s[i] == '*' && s[i + 1] == '/' {
            depth = depth.saturating_sub(1);
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    s.len()
}

/// 普通字符串（`start` 是开引号）收引号之后的下标。
fn string_end(s: &[char], start: usize) -> usize {
    let mut i = start + 1;
    while i < s.len() {
        match s[i] {
            '\\' => i += 2,
            '"' => return i + 1,
            _ => i += 1,
        }
    }
    s.len()
}

/// `r"…"` / `r#"…"#` / `br"…"`（`start` 指向 `r`）：返回（内容起止, 结束后的下标）。
fn raw_string(s: &[char], start: usize) -> Option<((usize, usize), usize)> {
    if s[start] != 'r' {
        return None;
    }
    let lead_ok = match start {
        0 => true,
        1 => !is_ident(s[0]) || s[0] == 'b',
        _ => !is_ident(s[start - 1]) || (s[start - 1] == 'b' && !is_ident(s[start - 2])),
    };
    if !lead_ok {
        return None;
    }
    let mut j = start + 1;
    while s.get(j) == Some(&'#') {
        j += 1;
    }
    if s.get(j) != Some(&'"') {
        return None;
    }
    let hashes = j - start - 1;
    let body = j + 1;
    let mut k = body;
    while k < s.len() {
        if s[k] == '"' && (1..=hashes).all(|h| s.get(k + h) == Some(&'#')) {
            return Some(((body, k), k + 1 + hashes));
        }
        k += 1;
    }
    Some(((body, s.len()), s.len()))
}

/// 字符字面量（`start` 是单引号）结束后的下标；是生命周期 / 标签（`'a`、`'static`）时 `None`。
fn char_literal_end(s: &[char], start: usize) -> Option<usize> {
    if *s.get(start + 1)? == '\\' {
        // `'\n'` / `'\''` / `'\\'` / `'\u{…}'`：转义后的第一个单引号收尾
        let from = start + 3;
        let at = s.get(from..)?.iter().take(12).position(|&c| c == '\'')?;
        return Some(from + at + 1);
    }
    (s.get(start + 2) == Some(&'\'')).then_some(start + 3)
}

fn mask(src: &str) -> Masked {
    let s: Vec<char> = src.chars().collect();
    let mut code = s.clone();
    let mut bare = s.clone();
    let mut i = 0;
    while i < s.len() {
        let next = s.get(i + 1).copied();
        if s[i] == '/' && next == Some('/') {
            let end = s[i..]
                .iter()
                .position(|&c| c == '\n')
                .map_or(s.len(), |p| i + p);
            blank(&mut code, i, end);
            blank(&mut bare, i, end);
            i = end;
        } else if s[i] == '/' && next == Some('*') {
            let end = block_comment_end(&s, i);
            blank(&mut code, i, end);
            blank(&mut bare, i, end);
            i = end;
        } else if let Some(((from, to), end)) = raw_string(&s, i) {
            blank(&mut bare, from, to);
            i = end;
        } else if s[i] == '"' {
            let end = string_end(&s, i);
            blank(&mut bare, i + 1, end - 1);
            i = end;
        } else if s[i] == '\'' {
            match char_literal_end(&s, i) {
                Some(end) => {
                    blank(&mut bare, i + 1, end - 1);
                    i = end;
                }
                None => i += 1,
            }
        } else {
            i += 1;
        }
    }
    Masked { code, bare }
}

/// `s[from..]` 里 `needle` 第一次出现的下标。
fn find(s: &[char], from: usize, needle: &[char]) -> Option<usize> {
    if needle.is_empty() || from >= s.len() {
        return None;
    }
    s[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| from + p)
}

/// `open` 处的 `{` / `(` / `[` 配对的闭括号下标（在 `bare` 上配，字符串里的括号已遮掉）；配不上时取末尾。
fn group_end(s: &[char], open: usize) -> usize {
    let mut depth = 0usize;
    for (k, &c) in s.iter().enumerate().skip(open) {
        match c {
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return k;
                }
            }
            _ => {}
        }
    }
    s.len().saturating_sub(1)
}

fn line_of(s: &[char], at: usize) -> usize {
    s[..at.min(s.len())].iter().filter(|&&c| c == '\n').count() + 1
}

/// 从 `from` 起一个条目的结束下标：深度 0 的 `;` 之后，或第一个深度 0 的 `{` 的配对 `}` 之后（`[…]` / `(…)` 里的
/// `;` 不算，如 `const X: [&str; 2]`、紧跟的 `#[path = "…"]`）。
fn item_end(s: &[char], from: usize) -> usize {
    let mut k = from;
    while k < s.len() {
        match s[k] {
            ';' => return k + 1,
            '{' => return group_end(s, k) + 1,
            '(' | '[' => k = group_end(s, k) + 1,
            _ => k += 1,
        }
    }
    s.len()
}

/// `#[cfg(test)]` 标注的条目所占的下标区间。
fn test_items(bare: &[char]) -> Vec<(usize, usize)> {
    let marker: Vec<char> = "#[cfg(test)]".chars().collect();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = find(bare, from, &marker) {
        let end = item_end(bare, at + marker.len());
        out.push((at, end));
        from = end;
    }
    out
}

/* ───────────────────────── ① i18n 键 ───────────────────────── */

/// 取词方法（`.` 开头，后接字面量首参）：字面量须是「段.段」形状。
const METHOD_NEEDLES: [&str; 11] = [
    ".t(",
    ".get(",
    ".fmt(",
    ".fmt_plural(",
    ".text(",
    ".text_or(",
    ".format(",
    ".format_or(",
    ".format_plural(",
    "UiText::key(",
    "UiText::with_vars(",
];

/// 首参是取词句柄、第二参是键的辅助函数。
const HELPER_NEEDLES: [&str; 2] = ["t_or(", "fmt_plural_num("];

/// 「段.段」形状的文案键（`a.b`、`matches.filter.coin`）。
fn key_shaped(s: &str) -> bool {
    let seg = |p: &str| {
        !p.is_empty()
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    let mut parts = s.split('.');
    let first_ok = parts
        .next()
        .is_some_and(|p| seg(p) && p.starts_with(|c: char| c.is_ascii_alphabetic()));
    first_ok && s.contains('.') && parts.all(seg)
}

/// `at` 起（跳过空白）的字符串字面量内容与开引号下标；不是字面量时 `None`。
fn literal_at(code: &[char], at: usize) -> Option<(String, usize)> {
    let open = (at..code.len()).find(|&k| !code[k].is_whitespace())?;
    if code[open] != '"' {
        return None;
    }
    let close = string_end(code, open);
    let text: String = code
        .get(open + 1..close.saturating_sub(1))?
        .iter()
        .collect();
    (!text.contains('\\')).then_some((text, open))
}

/// 一个文件里生产代码引用的文案键：（行号, 键）。
fn referenced_keys(src: &str) -> Vec<(usize, String)> {
    let m = mask(src);
    let tests = test_items(&m.bare);
    let in_test = |at: usize| tests.iter().any(|&(a, b)| (a..b).contains(&at));
    let mut out = Vec::new();
    let mut push = |at: usize, key: String| {
        if !in_test(at) {
            out.push((line_of(&m.code, at), key));
        }
    };
    for needle in METHOD_NEEDLES {
        let n: Vec<char> = needle.chars().collect();
        let mut from = 0;
        while let Some(at) = find(&m.code, from, &n) {
            from = at + n.len();
            if let Some((key, _)) = literal_at(&m.code, from).filter(|(k, _)| key_shaped(k)) {
                push(at, key);
            }
        }
    }
    for needle in HELPER_NEEDLES {
        let n: Vec<char> = needle.chars().collect();
        let mut from = 0;
        while let Some(at) = find(&m.code, from, &n) {
            from = at + n.len();
            if at > 0 && is_ident(m.code[at - 1]) {
                continue;
            }
            // 首参是一个简单表达式（`tr` / `env.tr`，可以折行）：到它后面的第一个逗号
            let comma = m.code[from..]
                .iter()
                .take(60)
                .position(|&c| matches!(c, ',' | ')' | ';' | '{'))
                .map(|p| from + p)
                .filter(|&k| m.code[k] == ',');
            if let Some((key, _)) = comma.and_then(|k| literal_at(&m.code, k + 1)) {
                push(at, key);
            }
        }
    }
    let attr: Vec<char> = "data-i18n".chars().collect();
    let mut from = 0;
    while let Some(at) = find(&m.code, from, &attr) {
        from = at + attr.len();
        let mut k = from;
        while k < m.code.len() && (m.code[k].is_ascii_lowercase() || m.code[k] == '-') {
            k += 1;
        }
        if m.code.get(k) == Some(&'=') && m.code.get(k + 1) == Some(&'"') {
            if let Some((key, _)) = literal_at(&m.code, k + 1).filter(|(v, _)| !v.is_empty()) {
                push(at, key);
            }
        }
    }
    out
}

fn locale_keys(text: &str) -> BTreeSet<String> {
    let map: Map<String, Value> = serde_json::from_str(text).expect("locale 是 JSON 对象");
    map.into_iter().map(|(k, _)| k).collect()
}

/// 本 crate `src/` 下全部 `.rs`：（相对 `src/` 的路径, 内容），按路径排序。
fn sources() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("读 src 目录") {
            let path = entry.expect("目录项").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let rel = path
                    .strip_prefix(&root)
                    .expect("在 src 下")
                    .to_string_lossy()
                    .replace('\\', "/");
                let text = std::fs::read_to_string(&path).expect("读源码");
                out.push((rel, text));
            }
        }
    }
    out.sort();
    assert!(
        out.len() > 50,
        "扫到的源码文件太少（{}），目录口径变了？",
        out.len()
    );
    out
}

/// A10 白名单：K2 crate 级 lint：扫整个 hm-ui `src/`，字面量 i18n 键在两份 locale 里都有（LOG-r12 §6.2）。
///
/// 门禁：hm-ui 生产代码里的字面量文案键在两份 locale 里都有。
#[test]
fn every_literal_i18n_key_exists_in_both_locales() {
    let zh = locale_keys(ZH);
    let en = locale_keys(EN);
    let mut seen = BTreeSet::new();
    let mut missing = Vec::new();
    for (rel, text) in sources() {
        if rel.ends_with("_tests.rs") {
            continue;
        }
        for (line, key) in referenced_keys(&text) {
            for (lang, keys) in [("zh-CN", &zh), ("en-US", &en)] {
                if !keys.contains(&key) {
                    missing.push(format!("src/{rel}:{line} 引用了 {lang} 缺失的键 {key}"));
                }
            }
            seen.insert(key);
        }
    }
    assert!(
        missing.is_empty(),
        "文案键缺失（补进 locales/*.json，或改用已有键）：\n{}",
        missing.join("\n")
    );
    // 扫描器自己坏掉（遮罩把代码全抹了、写法识别全落空）时这里先红，不让上面空转成绿
    assert!(
        seen.len() > 300,
        "只识别到 {} 个不同的文案键，扫描口径失效？",
        seen.len()
    );
}

/// 识别口径的自测：各写法都认，注释 / 字符串里 / `#[cfg(test)]` 里的不认，不带点的 JSON 取键不认。
#[test]
fn key_scanner_recognises_each_form_and_skips_tests_and_comments() {
    let src = r##"
fn f(tr: Tr, d: &I18n) {
    let _ = tr.t("a.one");
    let _ = tr.get(
        "a.two",
    );
    let _ = t_or(
        tr,
        "a.three",
        String::new(),
    );
    let _ = d.format_plural("a.four", 2, &[]);
    let _ = UiText::key("a.five");
    let _ = map.get("lang");
    let _ = "tr.t(\"s.inString\")";
    // tr.t("c.comment")
    /* tr.get("c.block") */
    view! { <span data-i18n="a.six" data-i18n-tip="a.seven"></span> }
}
#[cfg(test)]
mod tests {
    fn g(tr: Tr) {
        let _ = tr.t("t.inTest");
    }
}
"##;
    let keys: Vec<String> = referenced_keys(src).into_iter().map(|(_, k)| k).collect();
    assert_eq!(
        keys,
        ["a.one", "a.two", "a.four", "a.five", "a.three", "a.six", "a.seven"],
        "按写法分组的识别顺序"
    );
    assert_eq!(referenced_keys(src)[1].0, 4, "行号按原文算");
    assert!(key_shaped("matches.filter.coin") && !key_shaped("lang") && !key_shaped(".a"));
    assert!(!key_shaped("a.") && !key_shaped("1a.b") && !key_shaped("a b.c"));
}

/* ───────────────────────── ② view! 里的裸 `>` ───────────────────────── */

/// 开标签（`lt` 指向 `<`）：扫到标签结束的 `>`，判它是不是被当成标签结束的运算符；返回扫完后的下标。
fn scan_open_tag(s: &[char], lt: usize, to: usize, out: &mut Vec<usize>) -> usize {
    let mut j = lt + 1;
    while j < to && (is_ident(s[j]) || s[j] == '-' || s[j] == ':') {
        j += 1;
    }
    // 当前属性值是不带花括号 / 引号的表达式（`attr=move || …`）
    let mut unbraced = false;
    while j < to {
        match s[j] {
            '{' | '(' | '[' => j = group_end(s, j) + 1,
            '"' => j = (j + 1..to).find(|&k| s[k] == '"').map_or(to, |k| k + 1),
            '=' => {
                let prev = s[j - 1];
                let next = s.get(j + 1).copied();
                if !matches!(next, Some('=' | '>')) && !matches!(prev, '=' | '<' | '>' | '!') {
                    unbraced = (j + 1..to)
                        .find(|&k| !s[k].is_whitespace())
                        .is_some_and(|k| !matches!(s[k], '{' | '"'));
                }
                j += 1;
            }
            '>' => {
                let prev = s[j - 1];
                if prev == '/' {
                    return j + 1;
                }
                let next = s.get(j + 1).copied();
                let operator = matches!(prev, '-' | '=')
                    || matches!(next, Some('=' | '>'))
                    || (unbraced && prev.is_whitespace() && expr_follows(s, j + 1, to));
                if operator {
                    out.push(line_of(s, j));
                }
                return j + 1;
            }
            _ => j += 1,
        }
    }
    to
}

/// `from` 起同一行里下一个非空白字符像表达式的接续（标识符 / 数字 / 括号 / 一元运算符）。
fn expr_follows(s: &[char], from: usize, to: usize) -> bool {
    s[from..to]
        .iter()
        .take_while(|&&c| c != '\n')
        .find(|c| !c.is_whitespace())
        .is_some_and(|&c| {
            c.is_ascii_alphanumeric() || matches!(c, '_' | '(' | '!' | '&' | '*' | '-')
        })
}

/// 一个宏体（`from..to`，不含外层括号）里的节点：开标签逐个查；`{…}` 块跳过（里面的 `view!` 另行扫描）。
fn scan_nodes(s: &[char], from: usize, to: usize, out: &mut Vec<usize>) {
    let mut j = from;
    while j < to {
        match s[j] {
            '{' | '(' | '[' => j = group_end(s, j) + 1,
            '<' if s.get(j + 1) == Some(&'/') => {
                j = (j..to).find(|&k| s[k] == '>').map_or(to, |k| k + 1);
            }
            '<' if s.get(j + 1).is_some_and(|&c| c.is_alphabetic() || c == '_') => {
                j = scan_open_tag(s, j, to, out);
            }
            _ => j += 1,
        }
    }
}

/// 一个文件里的 `view!` 宏体数与可疑 `>` 的行号。
fn bare_gt_lines(src: &str) -> (usize, Vec<usize>) {
    let m = mask(src);
    let s = &m.bare;
    let needle: Vec<char> = "view!".chars().collect();
    let mut bodies = 0;
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = find(s, from, &needle) {
        from = at + needle.len();
        if at > 0 && is_ident(s[at - 1]) {
            continue;
        }
        let Some(open) = (from..s.len()).find(|&k| !s[k].is_whitespace()) else {
            break;
        };
        if !matches!(s[open], '{' | '(' | '[') {
            continue;
        }
        bodies += 1;
        scan_nodes(s, open + 1, group_end(s, open), &mut out);
    }
    (bodies, out)
}

/// A10 白名单：K2 crate 级 lint：扫整个 hm-ui `src/`，`view!` 开标签属性里没有被当成标签结束的裸 `>`。
///
/// 门禁：hm-ui 全部源码（含测试代码）的 `view!` 开标签里没有被当成标签结束的运算符 `>`。
#[test]
fn view_attributes_have_no_bare_gt() {
    let mut bodies = 0;
    let mut found = Vec::new();
    for (rel, text) in sources() {
        let (n, lines) = bare_gt_lines(&text);
        bodies += n;
        found.extend(lines.into_iter().map(|l| format!("src/{rel}:{l}")));
    }
    assert!(
        found.is_empty(),
        "view! 属性值里含 `>` / `>=` / `->` 的表达式要加花括号（`attr=move || {{ a >= b }}`）：\n{}",
        found.join("\n")
    );
    assert!(
        bodies > 100,
        "只扫到 {bodies} 个 view! 宏体，扫描口径失效？"
    );
}

/// 扫描规则的自测：94da61de 的原缺陷（多行开标签里的 `>=`）、单行比较、`->`、嵌套 `view!` 都命中；花括号包住的表达式、
/// 自闭合、字符串 / 注释里的 `>`、子节点块里的比较都不误报。
#[test]
fn bare_gt_scanner_flags_operators_and_spares_real_tag_ends() {
    let regression = r##"
fn f() -> impl IntoView {
    view! {
        <button
            type="button"
            disabled=move || cur() >= len as i64 - 1
            on:click=move |_| next()
        >
            {icon("i-chevron-right", "ic")}
        </button>
    }
}
"##;
    assert_eq!(
        bare_gt_lines(regression),
        (1, vec![6]),
        "94da61de^ replay.rs 的写法"
    );
    let cases = [
        r#"view! { <span class:hidden=move || n > 0>"x"</span> }"#,
        r#"view! { <i data-x=move || a >> 1></i> }"#,
        r#"view! { <div on:click=move |_| -> () {}></div> }"#,
        r#"view! { <div>{move || view! { <b class:on=move || a >= b></b> }}</div> }"#,
    ];
    for case in cases {
        assert_eq!(bare_gt_lines(case).1, vec![1], "应命中：{case}");
    }
    let fine = r##"
fn g() -> impl IntoView {
    // view! { <a x=1 > 2> } 注释里的不算
    let _ = "view! { <a x=b >= c> }";
    view! {
        <button
            disabled=move || { cur() >= len as i64 - 1 }
            class:hidden=move || collapsed.get()
            title="a > b"
        >
            {move || (a > b).then(|| "x")}
            <span class="a">{x}</span>
            <input type="checkbox" checked=move || on.get() />
            <p class:hidden=move || collapsed.get()>{text}</p>
            <td class=cls >{x}</td>
        </button>
        <>{"frag"}</>
    }
}
"##;
    assert_eq!(bare_gt_lines(fine), (1, vec![]), "不误报");
}
