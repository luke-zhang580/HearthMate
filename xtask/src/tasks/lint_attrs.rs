//! `scripts/rust-lint-attrs.mjs` 的移植：扫 `crates/**/*.rs` 与 `xtask/**/*.rs`（r13-xtask ②），找出
//!   - `allow(…)`：外层 `#[allow]`、内层 `#![allow]`、`#[cfg_attr(…, allow(…))]` 一律不许；
//!   - 缺 `reason = "…"` 的 `expect(…)`；
//!
//! 并数 `clippy::cognitive_complexity` 的 `#[expect]` 豁免站点（复杂度门禁基线，只降不升）。
//! 为什么 clippy 之外还要这一道，见 JS 版头注释（其它平台 cfg 分支、内层 `#![allow]`、lint 被删）。
//!
//! 用法：`cargo xtask lint-attrs`，有违例 → 逐条打印并退出码 1。参数一律忽略（同 JS 版）。
//!
//! 与 JS 版的口径对齐：掩码按字符走（JS 按 UTF-16 码元），被抹掉的增补平面字符写两个空格，
//! 掩码后的文本与 JS 逐字相同；下标只用于算行号，不对外输出。

use std::path::Path;
use std::process::ExitCode;
use std::sync::LazyLock;

use regex::Regex;

use crate::util;

/// 全工作区 `clippy::cognitive_complexity` 豁免站点的上限（与 JS 版 `COGNITIVE_COMPLEXITY_SITE_CAP`、
/// Cargo.toml 注释、`hm-core::log::power::tests::cognitive_complexity_expect_sites_do_not_grow_silently`
/// 的上限一起改）。
const COGNITIVE_COMPLEXITY_SITE_CAP: usize = 2;

/// lint 属性守卫扫的目录（相对仓库根，与 JS 版 `LINT_SCAN_DIRS` 同值）：r13-xtask ② 把工作区成员
/// `xtask/` 纳入。[`list_rust_files`]（dead-pub-fns 也用）仍只扫 `crates/`。
const LINT_SCAN_DIRS: [&str; 2] = ["crates", "xtask"];

static ATTR_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"#(!?)<ws>*\["));
static LEVEL_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r"(^|[^\p{L}\p{N}_:.])(allow|expect)<ws>*\("));
static IDENT_CHAR_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"^[\p{L}\p{N}_]$"));

/// JS 版 `isIdentChar`：单个 UTF-16 码元是否是字母 / 数字 / 下划线（增补平面字符在 JS 里是代理项，
/// 不算标识符字符）。
fn is_ident_char(c: Option<char>) -> bool {
    match c {
        Some(c) if u32::from(c) <= 0xFFFF => {
            let mut buf = [0u8; 4];
            IDENT_CHAR_RE.is_match(c.encode_utf8(&mut buf))
        }
        _ => false,
    }
}

fn at(s: &[char], i: usize) -> Option<char> {
    s.get(i).copied()
}

fn before(s: &[char], i: usize) -> Option<char> {
    i.checked_sub(1).and_then(|k| at(s, k))
}

fn find_char_from(s: &[char], target: char, from: usize) -> Option<usize> {
    s.get(from..)?
        .iter()
        .position(|&c| c == target)
        .map(|k| k + from)
}

fn find_seq_from(s: &[char], seq: &[char], from: usize) -> Option<usize> {
    if seq.is_empty() || from > s.len() {
        return None;
    }
    (from..=s.len().saturating_sub(seq.len())).find(|&k| s[k..].starts_with(seq))
}

/// `i` 处是否是原始串（`r"…"`、`r#"…"#`、`br#"…"#`、`cr"…"`）的 `r`；是则返回起点、开引号下标与 `#` 数。
fn raw_string_at(s: &[char], i: usize) -> Option<(usize, usize, usize)> {
    if at(s, i) != Some('r') {
        return None;
    }
    let mut j = i + 1;
    while at(s, j) == Some('#') {
        j += 1;
    }
    if at(s, j) != Some('"') {
        return None;
    }
    // 纯函数，判定顺序与 JS 版不同不影响结果：先看引号（绝大多数 `r` 到这里就返回），再看前缀
    let start = match before(s, i) {
        Some('b' | 'c') => i - 1,
        _ => i,
    };
    if is_ident_char(before(s, start)) {
        return None;
    }
    Some((start, j, j - i - 1))
}

/// `i` 处的 `'` 若开始一个字符字面量（`'x'`、`'\n'`、`'\''`、`'\u{…}'`），返回其后一位；生命周期 / 标签返回 None。
fn char_literal_end(s: &[char], i: usize) -> Option<usize> {
    if at(s, i + 1) == Some('\\') {
        // 转义：跳过反斜杠与紧跟的一个字符，再找收尾的 `'`
        return find_char_from(s, '\'', i + 3).map(|j| j + 1);
    }
    // JS 版先判「下一位不存在」：那时 `i + 2` 也不存在，下式同样给 None
    (at(s, i + 2) == Some('\'')).then_some(i + 3)
}

fn block_comment_end(s: &[char], i: usize) -> usize {
    let mut depth = 1;
    let mut j = i + 2;
    while j < s.len() && depth > 0 {
        if s[j] == '/' && at(s, j + 1) == Some('*') {
            depth += 1;
            j += 2;
        } else if s[j] == '*' && at(s, j + 1) == Some('/') {
            depth -= 1;
            j += 2;
        } else {
            j += 1;
        }
    }
    j
}

fn string_end(s: &[char], i: usize) -> usize {
    let mut j = i + 1;
    while j < s.len() && s[j] != '"' {
        j += if s[j] == '\\' { 2 } else { 1 };
    }
    (j + 1).min(s.len())
}

/// 从 `i` 开始的一段要抹掉的区间 `[from, to)`（注释 / 字符串 / 原始串 / 字符字面量）；不是则 None。
fn masked_span_at(s: &[char], i: usize) -> Option<(usize, usize)> {
    let ch = s[i];
    let next = at(s, i + 1);
    if ch == '/' && next == Some('/') {
        return Some((i, find_char_from(s, '\n', i).unwrap_or(s.len())));
    }
    if ch == '/' && next == Some('*') {
        return Some((i, block_comment_end(s, i)));
    }
    if let Some((start, quote, hashes)) = raw_string_at(s, i) {
        let mut close = vec!['"'];
        close.extend(std::iter::repeat_n('#', hashes));
        let end = find_seq_from(s, &close, quote + 1).map_or(s.len(), |k| k + close.len());
        return Some((start, end));
    }
    if ch == '"' {
        return Some((i, string_end(s, i)));
    }
    if ch == '\'' {
        return char_literal_end(s, i).map(|end| (i, end));
    }
    None
}

/// 把注释、字符串与字符字面量换成空格（换行保留），行号不变。
/// 覆盖 `//…`（含 `///`、`//!`）、可嵌套的块注释、`"…"` / `b"…"` / `c"…"`（含转义）、
/// `r#"…"#` 一类原始串、字符字面量；生命周期与标签（`'a`）原样保留。
pub(crate) fn mask_rust_source(src: &str) -> String {
    let s: Vec<char> = src.chars().collect();
    let mut blanked = vec![false; s.len()];
    let mut i = 0;
    while i < s.len() {
        match masked_span_at(&s, i) {
            Some((from, to)) => {
                for (gone, c) in blanked[from..to].iter_mut().zip(&s[from..to]) {
                    if *c != '\n' {
                        *gone = true;
                    }
                }
                i = to.max(i + 1);
            }
            None => i += 1,
        }
    }
    let mut out = String::with_capacity(src.len());
    for (c, gone) in s.iter().zip(&blanked) {
        if *gone {
            // JS 按 UTF-16 码元抹：增补平面字符占两个码元，写两个空格
            out.push_str(if u32::from(*c) > 0xFFFF { "  " } else { " " });
        } else {
            out.push(*c);
        }
    }
    out
}

/// 从 `open_idx` 处的开括号找配对的闭括号下标（字节下标；括号都是 ASCII）；找不到返回 None。
pub(crate) fn match_close(text: &str, open_idx: usize, open: u8, close: u8) -> Option<usize> {
    let mut depth = 0i64;
    for (k, &b) in text.as_bytes().iter().enumerate().skip(open_idx) {
        if b == open {
            depth += 1;
        } else if b == close {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// 按顶层逗号切分（括号内的逗号不切），去掉首尾空白与空段。
pub(crate) fn split_top_level(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i64;
    let mut from = 0;
    for (k, &b) in text.as_bytes().iter().enumerate() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                parts.push(&text[from..k]);
                from = k + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[from..]);
    parts
        .into_iter()
        .map(util::js_trim)
        .filter(|p| !p.is_empty())
        .map(String::from)
        .collect()
}

/// `/^reason\s*=/`
fn is_reason(arg: &str) -> bool {
    arg.strip_prefix("reason")
        .is_some_and(|rest| rest.trim_start_matches(util::is_js_space).starts_with('='))
}

/// 一个 lint 级别属性：`#[allow(…)]`、`#![expect(…)]`，或嵌在 `#[cfg_attr(…)]` 里的同名项。
#[derive(Debug, Clone)]
struct LintAttr {
    file: String,
    line: usize,
    /// 掩码文本里的字节下标（只用来算行号）。
    index: usize,
    kind: String,
    inner: bool,
    lints: Vec<String>,
    has_reason: bool,
}

/// 在已脱去注释 / 字符串的源码里找全部 lint 级别属性（`file` / `line` 由调用方填）。
fn find_lint_attrs(masked: &str) -> Vec<LintAttr> {
    let mut found = Vec::new();
    let mut pos = 0;
    while let Some(m) = ATTR_RE.captures_at(masked, pos) {
        let (Some(whole), Some(bang)) = (m.get(0), m.get(1)) else {
            break;
        };
        let open = whole.end() - 1;
        let Some(close) = match_close(masked, open, b'[', b']') else {
            pos = whole.end();
            continue;
        };
        let body = &masked[open + 1..close];
        find_levels_in(body, open + 1, !bang.as_str().is_empty(), &mut found);
        pos = close + 1;
    }
    found
}

fn find_levels_in(body: &str, body_at: usize, inner: bool, found: &mut Vec<LintAttr>) {
    let mut pos = 0;
    while let Some(lm) = LEVEL_RE.captures_at(body, pos) {
        let (Some(whole), Some(lead), Some(kind)) = (lm.get(0), lm.get(1), lm.get(2)) else {
            break;
        };
        let p_open = whole.end() - 1;
        let Some(p_close) = match_close(body, p_open, b'(', b')') else {
            break;
        };
        let args = split_top_level(&body[p_open + 1..p_close]);
        found.push(LintAttr {
            file: String::new(),
            line: 0,
            index: body_at + whole.start() + lead.as_str().len(),
            kind: kind.as_str().to_string(),
            inner,
            has_reason: args.iter().any(|a| is_reason(a)),
            lints: args.into_iter().filter(|a| !is_reason(a)).collect(),
        });
        pos = p_close + 1;
    }
}

fn line_of(text: &str, index: usize) -> usize {
    text.as_bytes()[..index.min(text.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

fn walk_rs(root: &Path, dir: &Path, out: &mut Vec<String>) -> crate::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let file_type = entry.file_type()?;
        let abs = entry.path();
        if file_type.is_dir() {
            if name == "target" || name == "node_modules" || name.starts_with('.') {
                continue;
            }
            walk_rs(root, &abs, out)?;
        } else if file_type.is_file() && name.ends_with(".rs") {
            out.push(util::rel_slash(root, &abs));
        }
    }
    Ok(())
}

/// `dirs` 下全部 `.rs`（跳过 `target`、`node_modules` 与点目录、不跟随符号链接），
/// 相对仓库根、`/` 分隔、按 JS 默认排序（UTF-16 序；多个目录合起来排）。
fn list_rust_files_in(root: &Path, dirs: &[&str]) -> crate::Result<Vec<String>> {
    let mut out = Vec::new();
    for dir in dirs {
        walk_rs(root, &root.join(dir), &mut out)?;
    }
    out.sort_by(|a, b| util::cmp_utf16(a, b));
    Ok(out)
}

/// `crates/` 下全部 `.rs`（JS 版 `listRustFiles` 的缺省口径；dead-pub-fns 用）。
pub(crate) fn list_rust_files(root: &Path) -> crate::Result<Vec<String>> {
    list_rust_files_in(root, &["crates"])
}

/// 扫全部 Rust 源码（[`LINT_SCAN_DIRS`]）的 lint 级别属性：返回 `(文件清单, 属性)`。
fn scan_rust_lint_attrs(root: &Path) -> crate::Result<(Vec<String>, Vec<LintAttr>)> {
    let files = list_rust_files_in(root, &LINT_SCAN_DIRS)?;
    let mut attrs = Vec::new();
    for file in &files {
        let masked = mask_rust_source(&util::read_text(&root.join(file))?);
        for mut attr in find_lint_attrs(&masked) {
            attr.file.clone_from(file);
            attr.line = line_of(&masked, attr.index);
            attrs.push(attr);
        }
    }
    Ok((files, attrs))
}

/// 违例清单：任何 `allow`；缺 `reason` 的 `expect`。
fn lint_attr_violations(attrs: &[LintAttr]) -> Vec<String> {
    let mut out = Vec::new();
    for a in attrs {
        let place = format!("{}:{}", a.file, a.line);
        let spell = format!(
            "{}{}({})]",
            if a.inner { "#![" } else { "#[" },
            a.kind,
            a.lints.join(", ")
        );
        if a.kind == "allow" {
            out.push(format!(
                "{place} {spell}：改 #[expect(…, reason = \"…\")]；平台占位的写法见 Cargo.toml [workspace.lints.clippy] 的注释"
            ));
        } else if !a.has_reason {
            out.push(format!("{place} {spell}：缺 reason = \"…\""));
        }
    }
    out
}

/// `clippy::cognitive_complexity` 的 `expect` 豁免站点。
fn cognitive_complexity_sites(attrs: &[LintAttr]) -> Vec<&LintAttr> {
    attrs
        .iter()
        .filter(|a| {
            a.kind == "expect" && a.lints.iter().any(|l| l == "clippy::cognitive_complexity")
        })
        .collect()
}

pub fn run(_args: &[String]) -> crate::Result<ExitCode> {
    let (files, attrs) = scan_rust_lint_attrs(&util::repo_root()?)?;
    let violations = lint_attr_violations(&attrs);
    let cc = cognitive_complexity_sites(&attrs);
    println!(
        "rust-lint-attrs: {} 个 .rs，{} 个 lint 级别属性，cognitive_complexity 豁免 {} 处（上限 {COGNITIVE_COMPLEXITY_SITE_CAP}）",
        files.len(),
        attrs.len(),
        cc.len()
    );
    for v in &violations {
        eprintln!("FAIL: {v}");
    }
    if cc.len() > COGNITIVE_COMPLEXITY_SITE_CAP {
        let sites: Vec<String> = cc
            .iter()
            .map(|a| format!("{}:{}", a.file, a.line))
            .collect();
        eprintln!(
            "FAIL: cognitive_complexity 豁免站点 {} > {COGNITIVE_COMPLEXITY_SITE_CAP}：{}",
            cc.len(),
            sites.join("、")
        );
    }
    if !violations.is_empty() || cc.len() > COGNITIVE_COMPLEXITY_SITE_CAP {
        return Ok(ExitCode::FAILURE);
    }
    println!("rust lint attrs ok");
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(src: &str) -> Vec<LintAttr> {
        find_lint_attrs(&mask_rust_source(src))
    }

    /// 平移 `src/test/rustLintAttrs.test.ts`「扫描器自检」。
    #[test]
    fn scanner_self_check() {
        let bad = [
            "#[allow(dead_code)]\nfn a() {}",
            "#![allow(clippy::too_many_lines)]",
            "#[cfg_attr(not(windows), allow(dead_code))]\nconst X: u8 = 1;",
            "#[ allow ( unused ) ]\nfn a() {}",
            "#[expect(dead_code)]\nfn b() {}",
            "fn f<'a>(s: &'a str) -> char { let _ = s; '\"' }\n#[allow(unused)]\nfn g() {}",
            "const C: char = '\\'';\n#[allow(unused)]\nfn h() {}",
        ];
        for src in bad {
            assert_eq!(lint_attr_violations(&scan(src)).len(), 1, "{src}");
        }
        let good = [
            "#[expect(dead_code, reason = \"占位\")]\nfn a() {}",
            "#![expect(\n    clippy::result_unit_err,\n    reason = \"IPC 约定\"\n)]",
            "#[cfg_attr(test, expect(clippy::unwrap_used, reason = \"测试\"))]\nfn a() {}",
            "// #[allow(dead_code)]\n/// 例：`#[allow(x)]`\nfn a() {}",
            "/* 外层 /* 嵌套 #[allow(x)] */ 仍在注释里 */\nfn a() {}",
            "const S: &str = \"#[allow(dead_code)] \\\" 转义引号\";",
            "const R: &str = r#\"#[allow(dead_code)] \"quoted\" \"#;",
            "fn a() { limiter.allow(now); rl.allow(0); }",
            "#[serde(rename = \"allow\")]\nstruct S;",
        ];
        for src in good {
            assert!(lint_attr_violations(&scan(src)).is_empty(), "{src}");
        }
        let attrs = scan(
            "/// 例：#[expect(clippy::cognitive_complexity)]\n#[expect(\n    clippy::cognitive_complexity,\n    reason = \"基线\"\n)]\nfn f() {}",
        );
        assert_eq!(attrs.len(), 1);
        assert_eq!(attrs[0].lints, ["clippy::cognitive_complexity"]);
        assert!(attrs[0].has_reason);
        assert_eq!(cognitive_complexity_sites(&attrs).len(), 1);
    }

    /// r13-xtask ③：复杂度豁免上限与扫描目录与 JS 版同值（一边改了另一边没改即红）。
    #[test]
    fn constants_match_js() {
        use crate::js_consts;
        let js = js_consts::script("rust-lint-attrs.mjs");
        assert_eq!(
            js_consts::integer(&js, "COGNITIVE_COMPLEXITY_SITE_CAP"),
            u64::try_from(COGNITIVE_COMPLEXITY_SITE_CAP).unwrap()
        );
        assert_eq!(
            js_consts::string_list(&js, "LINT_SCAN_DIRS"),
            LINT_SCAN_DIRS
        );
    }

    #[test]
    fn mask_keeps_newlines_and_utf16_width() {
        // `// 注释😀` 五个基本平面字符 + 一个增补平面字符 → 7 个空格；`"x😀"` → 5 个；`'c'` → 3 个
        let masked = mask_rust_source("a // 注释😀\nb \"x😀\" 'c'");
        assert_eq!(masked, format!("a{}\nb{}", " ".repeat(8), " ".repeat(10)));
    }

    /// r13-xtask ②：守卫扫 crates/ 与 xtask/；dead-pub-fns 用的 list_rust_files 仍只看 crates/。
    #[test]
    fn scan_covers_xtask_but_dead_pub_fn_listing_does_not() {
        let root = util::repo_root().unwrap();
        let (files, attrs) = scan_rust_lint_attrs(&root).unwrap();
        assert!(
            files.iter().any(|f| f == "xtask/src/main.rs"),
            "没扫到 xtask"
        );
        assert!(files.iter().any(|f| f == "xtask/src/tasks/lint_attrs.rs"));
        assert!(files.iter().any(|f| f.starts_with("crates/hm-core/")));
        assert!(
            files
                .iter()
                .all(|f| f.starts_with("crates/") || f.starts_with("xtask/")),
            "只扫 LINT_SCAN_DIRS"
        );
        assert!(
            files
                .windows(2)
                .all(|w| util::cmp_utf16(&w[0], &w[1]).is_lt()),
            "两个目录合起来按 UTF-16 序排、无重复"
        );
        assert_eq!(lint_attr_violations(&attrs), Vec::<String>::new());
        let crates_only = list_rust_files(&root).unwrap();
        assert!(!crates_only.is_empty());
        assert!(crates_only.iter().all(|f| f.starts_with("crates/")));
        assert_eq!(
            crates_only.len() + files.iter().filter(|f| f.starts_with("xtask/")).count(),
            files.len()
        );
    }

    #[test]
    fn line_numbers_follow_masked_text() {
        let src = "fn a() {}\n/* 多行\n注释 */\n#[allow(x)]\nfn b() {}";
        let masked = mask_rust_source(src);
        let attrs = find_lint_attrs(&masked);
        assert_eq!(attrs.len(), 1);
        assert_eq!(line_of(&masked, attrs[0].index), 4);
    }
}
