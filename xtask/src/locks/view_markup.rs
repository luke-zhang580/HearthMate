//! hm-ui `view!` 写法门禁：开标签属性值里被当成标签结束的裸 `>`。
//!
//! rstml 把开标签里第一个不在 `{}` / `()` / `[]` 里的 `>` 当成标签结束（`rstml-0.12.1/src/node/parse.rs`
//! `parse_tokens_with_conflicted_ending` + `OpenTagEnd`），属性值里的比较 / `->` / `=>` 不加花括号时其后的属性被吞成
//! 文本，编得过、行为错，原生单测与 clippy 都抓不到。这里在每个开标签里找那个 `>`，按三条判它是不是运算符：前一字符
//! 是 `-` / `=`（`->` / `=>`）；后一字符是 `=` / `>`（`>=` / `>>`）；所在属性值是不带花括号 / 引号的表达式，`>` 前是
//! 空白、同一行后面还接着表达式（`a > b`）。先用自测片段锁住命中与不误报。

use super::{files_with_ext, root};
use crate::tasks::lint_attrs::masked_span_at;
use crate::util::read_text;

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// 源码的等长字符副本：注释整段换成空格，字符串 / 字符字面量只把内容换成空格、两端定界符留着（找 `view!` 与标签
/// 边界、判属性值是不是字面量用）。换行一律保留，行号按原文算。
fn bare_view(src: &str) -> Vec<char> {
    let s: Vec<char> = src.chars().collect();
    let mut out = s.clone();
    let mut i = 0;
    while i < s.len() {
        let Some((from, to)) = masked_span_at(&s, i) else {
            i += 1;
            continue;
        };
        let (lo, hi) = if s[from] == '/' {
            (from, to)
        } else {
            let open = (from..to)
                .find(|&k| matches!(s[k], '"' | '\''))
                .unwrap_or(from);
            let close = (open + 1..to)
                .rev()
                .find(|&k| s[k] == s[open])
                .unwrap_or(to);
            (open + 1, close)
        };
        for c in &mut out[lo..hi] {
            if *c != '\n' {
                *c = ' ';
            }
        }
        i = to.max(i + 1);
    }
    out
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

/// `open` 处的 `{` / `(` / `[` 配对的闭括号下标（字符串里的括号已遮掉）；配不上时取末尾。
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
    let s = &bare_view(src);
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

/// hm-ui `src/` 下全部 `.rs`：（相对 `crates/hm-ui/src/` 的路径, 内容），按路径排序。
fn hm_ui_sources() -> Vec<(String, String)> {
    let src = root().join("crates/hm-ui/src");
    let out: Vec<(String, String)> = files_with_ext("crates/hm-ui/src", "rs")
        .iter()
        .map(|p| {
            let rel = p
                .strip_prefix(&src)
                .expect("在 hm-ui src 下")
                .to_string_lossy()
                .replace('\\', "/");
            let text = read_text(p).unwrap_or_else(|err| panic!("{}：{err}", p.display()));
            (rel, text)
        })
        .collect();
    assert!(
        out.len() > 50,
        "扫到的源码文件太少（{}），目录口径变了？",
        out.len()
    );
    out
}

/// A10 白名单：K2 crate 级 lint：扫整个 hm-ui `src/`，`view!` 开标签属性里没有被当成标签结束的裸 `>`。
///
/// 门禁：hm-ui 全部源码（含测试代码）的 `view!` 开标签里没有被当成标签结束的运算符 `>`。
#[test]
fn view_attributes_have_no_bare_gt() {
    let mut bodies = 0;
    let mut found = Vec::new();
    for (rel, text) in hm_ui_sources() {
        let (n, lines) = bare_gt_lines(&text);
        bodies += n;
        found.extend(
            lines
                .into_iter()
                .map(|l| format!("crates/hm-ui/src/{rel}:{l}")),
        );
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

/// 扫描规则的自测：多行开标签里的 `>=`、单行比较、`->`、嵌套 `view!` 都命中；花括号包住的表达式、自闭合、字符串 /
/// 注释里的 `>`、子节点块里的比较都不误报。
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
        "回放「下一步」按钮的原缺陷写法"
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
