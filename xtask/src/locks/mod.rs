//! 测试专用（r15-css-locks；用户 2026-10-08 拍板 U4 = A）：CSS / 文案源码锁从 TS（vitest / node:test 读
//! CSS、HTML、locales 文本断言）迁成 `cargo test -p xtask` 原生用例。去 npm 之后这一族用例没有别的落点。
//!
//! - 只用 xtask 已有的 regex / serde_json，不加依赖；正则一律经 [`crate::util::js_re`] 编译（写错时 panic 带模式原文）。
//!   JS 的先行 / 后行断言（`(?![\w-])`、`(?<!-)`）regex crate 不支持，改写成消耗一个字符的等价式，逐处注明。
//! - 文件按运行期仓库根（[`crate::util::repo_root`]，r13-xtask ①）定位，不写死路径。
//! - 断言与 TS 原用例逐条等价：同样的文件、同样的选择器 / 文案键、同样的判据，零匹配守卫照搬（扫描面先断言非空）。
//!   TS 用例读的 TS 渲染层源码（`src/renderer/src/**`、`src/shared/**`）与 TS 宿主页（`src/renderer/overlay.html`）
//!   随批 5 删除（r15-del-ovl-ts），这几处「产出点 / 宿主结构」前提改锚 hm-ui 的对应源码（DOM / 类名与 TS 1:1），
//!   逐处在用例里写明；CSS（`src/renderer/styles/*.css`）、`locales/*.json`、`icons.svg` 在批 5 之后原样保留。
//! - 要用皮肤令牌派生（`hm_contract::skin`）算对比度的几条不在这里：它们在 `crates/hm-contract/tests/css_locks.rs`
//!   （xtask 不为它们新增依赖）。依赖浏览器 / happy-dom 层叠求值的用例不迁，由 D2 承接。
//! - TS 用例名 → 本模块用例名的对照表：`docs/archive/rust-ts-test-ledger.md`「CSS / 文案锁（r15-css-locks）」。

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::util::{js_re, read_text, repo_root};

mod copy;
mod dom_i18n;
mod layout_locks;
mod overlay_ui;
mod overlay_units;
mod shell_fixes;
mod tokens;
mod ts_port_ci;
mod ts_port_wf;

/// 两窗共用的令牌 + 卡牌行基组。
const TOKENS: &str = "src/renderer/styles/tokens.css";
/// 悬浮层组件层（原 tokens.css G 段）。
const COMP_OVERLAY: &str = "src/renderer/styles/components-overlay.css";
/// 悬浮层自有样式。
const OVERLAY: &str = "src/renderer/styles/overlay.css";
/// 主窗组件层（原 tokens.css F 段）。
const COMP_MAIN: &str = "src/renderer/styles/components-main.css";
/// 主窗自有样式。
const MAIN: &str = "src/renderer/styles/main.css";

/// 仓库根（运行期定位）。
fn root() -> PathBuf {
    repo_root().expect("定位仓库根")
}

/// 读仓库文件（相对仓库根），`\r\n` 归一成 `\n`（TS `readFileSync(…).replace(/\r\n/g, '\n')`）。
fn read_raw(rel: &str) -> String {
    read_text(&root().join(rel))
        .unwrap_or_else(|err| panic!("读不到 {rel}：{err}"))
        .replace("\r\n", "\n")
}

/// [`read_raw`] 加零匹配守卫的第一层：文件本身必须读到了像样的内容（UTF-16 长度 > `min`，同 TS `text.length`）。
fn read_min(rel: &str, min: usize) -> String {
    let text = read_raw(rel);
    let len = text.encode_utf16().count();
    assert!(len > min, "{rel} 内容异常（{len} 字节），扫描不作数");
    text
}

/// 大多数 TS 用例的 `read`：长度下限 1000。
fn read(rel: &str) -> String {
    read_min(rel, 1000)
}

/// `assert.match(hay, /pat/, msg)`。
fn must(hay: &str, pat: &str, msg: &str) {
    assert!(js_re(pat).is_match(hay), "{msg}（/{pat}/ 未命中）");
}

/// `assert.doesNotMatch(hay, /pat/, msg)`。
fn must_not(hay: &str, pat: &str, msg: &str) {
    if let Some(m) = js_re(pat).find(hay) {
        panic!("{msg}（/{pat}/ 命中「{}」）", m.as_str());
    }
}

/// `s.indexOf(pat, from)`（字节下标；找不到为 None）。
fn index_of(s: &str, pat: &str, from: usize) -> Option<usize> {
    s.get(from..)?.find(pat).map(|i| from + i)
}

/// `s.slice(at, s.indexOf(end, from))`：`end` 找不到时取到末尾。
fn slice_to<'a>(s: &'a str, at: usize, end: &str, from: usize) -> &'a str {
    let stop = index_of(s, end, from).unwrap_or(s.len());
    &s[at..stop.max(at)]
}

/// 去掉 CSS 块注释（`/\/\*[\s\S]*?\*\//g` 换成 `with`）。
fn strip_block_comments(s: &str, with: &str) -> String {
    js_re(r"/\*[\s\S]*?\*/").replace_all(s, with).into_owned()
}

/// 取一条规则的声明体：选择器首次出现处之后的第一个 `{` 到其后第一个 `}`（不含括号）；找不到直接失败
/// （overlayUiLocks / tokens / overlayPanelToneSkin 的 `ruleBody`）。
fn rule_body<'a>(css: &'a str, selector: &str) -> &'a str {
    let start = css
        .find(selector)
        .unwrap_or_else(|| panic!("找不到规则 {selector}"));
    let open = index_of(css, "{", start);
    let close = open.and_then(|o| index_of(css, "}", o));
    match (open, close) {
        (Some(o), Some(c)) if o > 0 && c > o => &css[o + 1..c],
        _ => panic!("{selector} 规则体不完整"),
    }
}

/// 按花括号配对取出 `@media (forced-colors: active) { … }` 段的正文；找不到直接失败。
fn forced_colors_block<'a>(css: &'a str, rel: &str) -> &'a str {
    let head = "@media (forced-colors: active) {";
    let start = css
        .find(head)
        .unwrap_or_else(|| panic!("{rel} 没有 forced-colors 段"));
    let mut depth = 0i32;
    for (i, b) in css.bytes().enumerate().skip(start + head.len() - 1) {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return &css[start + head.len()..i];
                }
            }
            _ => {}
        }
    }
    panic!("{rel} 的 forced-colors 段花括号不配对")
}

/// 剔除 `@media` / `@supports` 整块（按花括号配对；条件样式不参与常规层的扫描）。
fn without_at_blocks(css: &str) -> String {
    let at_rule = js_re(r"@(?:media|supports)[^{]*\{");
    let mut src = css.to_string();
    while let Some(m) = at_rule.find(&src) {
        let at = m.start();
        let bytes = src.as_bytes();
        let mut i = m.end() - 1;
        let mut depth = 0i32;
        while i < bytes.len() {
            match bytes[i] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let end = (i + 1).min(src.len());
        src = format!("{}{}", &src[..at], &src[end..]);
    }
    src
}

/// `css.matchAll(/([^{}]+)\{([^{}]*)\}/g)` 的（选择器列表原文, 规则体）。
fn flat_rules(css: &str) -> Vec<(String, String)> {
    js_re(r"([^{}]+)\{([^{}]*)\}")
        .captures_iter(css)
        .map(|c| (c[1].to_string(), c[2].to_string()))
        .collect()
}

/// `locales/<lang>.json`。
fn locale(lang: &str) -> Map<String, Value> {
    let text = read_raw(&format!("locales/{lang}.json"));
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => map,
        other => panic!("locales/{lang}.json 不是对象：{other:?}"),
    }
}

/// `dict[key] ?? ''`（非字符串按空串）。
fn text<'a>(dict: &'a Map<String, Value>, key: &str) -> &'a str {
    dict.get(key).and_then(Value::as_str).unwrap_or("")
}

/// 目录下（相对仓库根，递归）扩展名为 `ext` 的文件，按路径排序。
fn files_with_ext(dir: &str, ext: &str) -> Vec<PathBuf> {
    fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
        let entries =
            std::fs::read_dir(dir).unwrap_or_else(|err| panic!("{}：{err}", dir.display()));
        for entry in entries {
            let path = entry.expect("目录项").path();
            if path.is_dir() {
                walk(&path, ext, out);
            } else if path.extension().is_some_and(|e| e == ext) {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(&root().join(dir), ext, &mut out);
    out.sort();
    out
}

/// 目录下（递归）全部 `.rs` 源码拼成一份（hm-ui 的某个子系统整体当一份「渲染层源码」看）。
fn rust_sources(dir: &str) -> String {
    let files = files_with_ext(dir, "rs");
    assert!(!files.is_empty(), "{dir} 下没有 .rs，扫描不作数");
    files
        .iter()
        .map(|p| read_text(p).unwrap_or_else(|err| panic!("{}：{err}", p.display())))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Rust 源码里常量表 / 样式表数组的字符串字面量，按出现顺序；取不到直接失败。`head` 以 `[` 收尾时就从这个 `[`
/// 起读（`Self::Overlay => [`），否则读 `head` 之后 `=` 右侧的第一个方括号（`NAME: &[&str] = &[…]`）。
fn rust_str_list(src: &str, head: &str, what: &str) -> Vec<String> {
    let at = src
        .find(head)
        .unwrap_or_else(|| panic!("{what}：源码里找不到 {head}"));
    let open = if head.ends_with('[') {
        at + head.len() - 1
    } else {
        let eq = index_of(src, "=", at + head.len())
            .unwrap_or_else(|| panic!("{what}：{head} 后没有 ="));
        index_of(src, "[", eq).unwrap_or_else(|| panic!("{what}：{head} 后没有 ["))
    };
    let close = index_of(src, "]", open).unwrap_or_else(|| panic!("{what}：{head} 的 [ 没有闭合"));
    let items: Vec<String> = js_re(r#""([^"]*)""#)
        .captures_iter(&src[open..close])
        .map(|c| c[1].to_string())
        .collect();
    assert!(
        !items.is_empty(),
        "{what}：{head} 里一项都没读到，扫描不作数"
    );
    items
}

/// hm-ui 悬浮层页按序挂的三张样式表（契约常量 `hm_contract::overlay::OVERLAY_STYLESHEETS`，`crates/hm-ui/src/boot.rs`
/// 的 `Page::stylesheets` 直接用它；hm-ui 的 `overlay.html` 不挂静态样式表，由 `prepare_document` 按页插入）。TS 宿主页
/// `src/renderer/overlay.html` 的 `<link>` 顺序随批 5 删除，加载顺序的前提改锚这里。
fn overlay_sheet_names() -> Vec<String> {
    let names = rust_str_list(
        &read("crates/hm-contract/src/overlay.rs"),
        "pub const OVERLAY_STYLESHEETS",
        "悬浮层样式表",
    );
    assert!(
        names.len() >= 3,
        "悬浮层只挂了 {} 张样式表，扫描不作数",
        names.len()
    );
    names
}

/// Rust 源码的轻量词法：去掉注释（换成等长空白，保留换行）后的文本，以及全部字符串字面量的内容（普通 / 原始
/// `r#"…"#` / 字节串；转义序列换成一个空格，`"a\nb"` 不拼成 `anb`）。跳过字符字面量（`'"'`、`'\''`、`'\u{2022}'`）
/// 与生命周期（`'a`）。同 prep `tokens.test.ts` 的 `rustStrings` 口径（逐字符走），不是完整的词法分析。
struct RustLex {
    code: String,
    strings: Vec<String>,
}

fn rust_lex(src: &str) -> RustLex {
    let chars: Vec<char> = src.chars().collect();
    let char_lit = js_re(r"^'(?:\\(?:u\{[0-9a-fA-F]+\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'");
    let raw_head = js_re(r#"^r(#*)""#);
    let mut code: Vec<char> = chars.clone();
    let mut strings: Vec<String> = Vec::new();
    let blank = |code: &mut [char], from: usize, to: usize| {
        for c in code.iter_mut().take(to).skip(from) {
            if *c != '\n' {
                *c = ' ';
            }
        }
    };
    let window = |i: usize| chars[i..chars.len().min(i + 12)].iter().collect::<String>();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            let end = (i..chars.len())
                .find(|&k| chars[k] == '\n')
                .unwrap_or(chars.len());
            blank(&mut code, i, end);
            i = end;
            continue;
        }
        if c == '/' && next == Some('*') {
            let end = (i + 2..chars.len().saturating_sub(1))
                .find(|&k| chars[k] == '*' && chars[k + 1] == '/')
                .map_or(chars.len(), |k| k + 2);
            blank(&mut code, i, end);
            i = end;
            continue;
        }
        if c == '\'' {
            i += char_lit
                .find(&window(i))
                .map_or(1, |m| m.as_str().chars().count());
            continue;
        }
        let prev_is_word = i > 0 && (chars[i - 1].is_ascii_alphanumeric() || chars[i - 1] == '_');
        if c == 'r' && matches!(next, Some('"' | '#')) && !prev_is_word {
            if let Some(m) = raw_head.captures(&window(i)) {
                let close: Vec<char> = std::iter::once('"').chain(m[1].chars()).collect();
                let start = i + m[0].chars().count();
                let end = (start..=chars.len().saturating_sub(close.len()))
                    .find(|&k| chars[k..k + close.len()] == close[..]);
                strings.push(chars[start..end.unwrap_or(chars.len())].iter().collect());
                i = end.map_or(chars.len(), |k| k + close.len());
                continue;
            }
        }
        if c == '"' {
            let mut j = i + 1;
            let mut s = String::new();
            while j < chars.len() && chars[j] != '"' {
                if chars[j] == '\\' {
                    s.push(' ');
                    j += 2;
                } else {
                    s.push(chars[j]);
                    j += 1;
                }
            }
            strings.push(s);
            i = j + 1;
            continue;
        }
        i += 1;
    }
    RustLex {
        code: code.into_iter().collect(),
        strings,
    }
}

#[test]
fn rust_lex_skips_comments_chars_and_reads_raw_strings() {
    let lex = rust_lex(
        "let a = '\"'; // \"注释里\"\nlet b = r#\"x \"y\"#; /* \"块\" */ let c = \"p\\nq\"; fn f<'a>() {}",
    );
    assert_eq!(lex.strings, ["x \"y", "p q"]);
    assert!(!lex.code.contains("注释里") && !lex.code.contains('块'));
    assert_eq!(lex.code.lines().count(), 2, "注释换成空白，换行保留");
}
