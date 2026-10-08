//! 测试专用（r13-xtask ③）：从 `scripts/*.mjs` 源码里读顶层常量，供各任务的单测与 Rust 一侧的同名
//! 常量对拍——上限 / 允许清单 / 阈值两边各有一份，一边改了另一边没改即红。
//!
//! 为什么放在 xtask 这一侧（Rust 用例读 JS 源码），而不是让 `src/test/*.test.ts` 读 Rust 源码：
//! - 迁移期 CI 实际跑的仍是 JS 版，xtask 是跟随方；同步用例跟着跟随方走，改了 JS 忘了改 xtask，
//!   红的是 `cargo test`（工作区成员，门禁的 cargo test 含 xtask）；
//! - Rust 一侧拿到的是**编译后的真值**（`40 * 1024 * 1024`、`..fam(…)` 结构更新、`matches!` 都不用
//!   解析），只需解析 JS 一侧；JS 常量多半是模块私有、不导出（`GOLDEN_ROOT`、`KINDS`、`DEF_CRATES`……），
//!   反过来让 JS 用例 import 就得为测试放宽导出，还得在 TS 里解析 Rust 语法；
//! - JS 常量写法规整（prettier 统一单引号、顶层 `const NAME = …;`），文本解析足够稳。解析不到一律
//!   panic：常量改名 / 挪走同样要红，不会静默跳过。
//!
//! 只认本仓库脚本里实际出现的写法：字符串 / 模板字面量（`${IDENT}` 代入同文件的字符串常量）、
//! 整数乘式、小数、字符串数组（含 `new Set([…])`）、对象数组。

use regex::Regex;

/// `scripts/<name>` 的源码（仓库根按运行期定位，见 [`crate::util::repo_root`]）。
pub(crate) fn script(name: &str) -> String {
    let path = crate::util::repo_root().unwrap().join("scripts").join(name);
    crate::util::read_text(&path).unwrap()
}

/// 跳过从 `i`（引号处）开始的字符串 / 模板字面量，返回收尾引号之后的下标（未闭合返回长度）。
fn skip_quoted(bytes: &[u8], i: usize) -> usize {
    let quote = bytes[i];
    let mut j = i + 1;
    while j < bytes.len() && bytes[j] != quote {
        j += if bytes[j] == b'\\' { 2 } else { 1 };
    }
    (j + 1).min(bytes.len())
}

/// 从 `from` 起找 `pat`，返回其后一位（找不到返回长度）。
fn skip_past(bytes: &[u8], from: usize, pat: &[u8]) -> usize {
    (from..bytes.len())
        .find(|&k| bytes[k..].starts_with(pat))
        .map_or(bytes.len(), |k| k + pat.len())
}

/// `i` 处若是注释（`//…` 到行尾、`/*…*/`），返回注释之后的下标。
fn comment_end(bytes: &[u8], i: usize) -> Option<usize> {
    match (bytes.get(i), bytes.get(i + 1)) {
        (Some(b'/'), Some(b'/')) => Some(skip_past(bytes, i, b"\n")),
        (Some(b'/'), Some(b'*')) => Some(skip_past(bytes, i + 2, b"*/")),
        _ => None,
    }
}

fn is_quote(b: u8) -> bool {
    matches!(b, b'\'' | b'"' | b'`')
}

/// 顶层 `[export] const NAME = <右侧>;` 的右侧文本（按括号深度找顶层 `;`，跳过字符串与注释）。
/// 只认行首的 `const`（函数体里缩进的同名局部常量不算）。
pub(crate) fn rhs<'a>(src: &'a str, name: &str) -> &'a str {
    let head = Regex::new(&format!(
        r"(?m)^(?:export\s+)?const\s+{}\s*=\s*",
        regex::escape(name)
    ))
    .unwrap();
    let start = head
        .find(src)
        .unwrap_or_else(|| panic!("JS 源码里找不到顶层常量 {name}"))
        .end();
    let rest = &src[start..];
    let bytes = rest.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        if let Some(end) = comment_end(bytes, i) {
            i = end;
            continue;
        }
        match bytes[i] {
            b if is_quote(b) => {
                i = skip_quoted(bytes, i);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b';' if depth == 0 => return rest[..i].trim(),
            _ => {}
        }
        i += 1;
    }
    panic!("常量 {name} 的右侧没有以 ; 结束")
}

/// 去掉 `\` 转义（只认本仓库脚本里会出现的 `\n` / `\t` 与「反斜杠 + 字符 = 该字符」）。
fn unescape(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// 一个字面量的值：普通字符串去转义；模板里的 `${IDENT}` 代入 `src` 里同名的字符串常量。
fn literal_value(src: &str, quote: u8, body: &str) -> String {
    if quote != b'`' {
        return unescape(body);
    }
    let subst = Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)\}").unwrap();
    let mut out = String::new();
    let mut last = 0;
    for caps in subst.captures_iter(body) {
        let whole = caps.get(0).unwrap();
        out.push_str(&unescape(&body[last..whole.start()]));
        out.push_str(&string(src, &caps[1]));
        last = whole.end();
    }
    out.push_str(&unescape(&body[last..]));
    out
}

/// 解析 `text` 里从 `i`（引号处）开始的一个字面量，返回（值, 收尾引号之后的下标）。
fn literal_at(src: &str, text: &str, i: usize) -> (String, usize) {
    let bytes = text.as_bytes();
    let quote = bytes[i];
    let end = skip_quoted(bytes, i);
    assert!(
        end > i + 1 && bytes[end - 1] == quote,
        "字面量没有闭合：{}",
        &text[i..]
    );
    (literal_value(src, quote, &text[i + 1..end - 1]), end)
}

/// `text` 里的全部字符串 / 模板字面量，按出现顺序（注释里的不算）。
fn literals_in(src: &str, text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if let Some(end) = comment_end(bytes, i) {
            i = end;
        } else if is_quote(bytes[i]) {
            let (value, end) = literal_at(src, text, i);
            out.push(value);
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

/// 字符串常量：`'…'` / `"…"` / 反引号模板（`${IDENT}` 代入同一源码里的字符串常量）。
pub(crate) fn string(src: &str, name: &str) -> String {
    let text = rhs(src, name);
    assert!(
        text.bytes().next().is_some_and(is_quote),
        "常量 {name} 不是字符串字面量：{text}"
    );
    let (value, end) = literal_at(src, text, 0);
    assert_eq!(end, text.len(), "常量 {name} 不止一个字面量：{text}");
    value
}

/// 字符串数组常量（`[ 'a', "b", … ]`、`new Set([ … ])` 都行）：右侧里的全部字符串字面量，按出现顺序。
pub(crate) fn string_list(src: &str, name: &str) -> Vec<String> {
    literals_in(src, rhs(src, name))
}

/// 整数常量：十进制整数，或若干整数相乘（`40 * 1024 * 1024`）；JS 的数字分隔符 `_` 忽略。
pub(crate) fn integer(src: &str, name: &str) -> u64 {
    rhs(src, name)
        .split('*')
        .map(|factor| {
            let digits = factor.trim().replace('_', "");
            digits
                .parse::<u64>()
                .unwrap_or_else(|e| panic!("常量 {name} 不是整数乘式：{factor}（{e}）"))
        })
        .product()
}

/// 小数常量（`0.2`）。
pub(crate) fn float(src: &str, name: &str) -> f64 {
    let text = rhs(src, name);
    text.parse::<f64>()
        .unwrap_or_else(|e| panic!("常量 {name} 不是数字：{text}（{e}）"))
}

/// 去掉注释（字符串里的 `//` 不算注释），注释的位置换成一个换行。
fn strip_comments(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut seg = 0;
    let mut i = 0;
    while i < bytes.len() {
        if let Some(end) = comment_end(bytes, i) {
            out.push_str(&text[seg..i]);
            out.push('\n');
            i = end;
            seg = end;
        } else if is_quote(bytes[i]) {
            i = skip_quoted(bytes, i);
        } else {
            i += 1;
        }
    }
    out.push_str(&text[seg..]);
    out
}

/// 对象数组常量（`[ { … }, { … } ]`）：逐个顶层对象的文本（`{` 到配对的 `}`，已去掉注释），按出现顺序。
pub(crate) fn object_list(src: &str, name: &str) -> Vec<String> {
    let text = strip_comments(rhs(src, name));
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b if is_quote(b) => {
                i = skip_quoted(bytes, i);
                continue;
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                if depth == 2 && bytes[i] == b'{' {
                    start = i;
                }
            }
            b')' | b']' | b'}' => {
                if depth == 2 && bytes[i] == b'}' {
                    out.push(text[start..=i].to_string());
                }
                depth -= 1;
            }
            _ => {}
        }
        i += 1;
    }
    assert!(!out.is_empty(), "常量 {name} 不是对象数组：{text}");
    out
}

/// 对象文本里 `key: '…'` 的值（没有返回 None）。
pub(crate) fn field_string(object: &str, key: &str) -> Option<String> {
    let re = Regex::new(&format!(
        r"(?:^|[{{,\s]){}\s*:\s*'([^']*)'",
        regex::escape(key)
    ))
    .unwrap();
    re.captures(object).map(|c| c[1].to_string())
}

/// 对象文本里 `key: [ '…', … ]` 的字符串元素（没有这个键、或值不是数组返回 None）。
pub(crate) fn field_list(object: &str, key: &str) -> Option<Vec<String>> {
    let re = Regex::new(&format!(
        r"(?:^|[{{,\s]){}\s*:\s*\[([^\]]*)\]",
        regex::escape(key)
    ))
    .unwrap();
    re.captures(object).map(|c| literals_in("", &c[1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "/** 头注释 const FAKE = 1; */\n\
        const ROOT = 'fixtures/golden';\n\
        export const FILE = `${ROOT}/BLESS.allow`;\n\
        const LIST = [\n  'a', // 注释里的 'x' 不算\n  \"b;c\",\n];\n\
        const SET = new Set(['p', 'q']);\n\
        export const BYTES = 40 * 1024 * 1024;\n\
        const RATIO = 0.2;\n\
        function f() {\n  const ROOT = 'local';\n}\n\
        const OBJS = [\n  { name: 'n1', kind: 'k-1', required: false },\n  // { name: 'gone' }\n  {\n    prefix: 'p.',\n    source: ['s1', 's2'],\n    domain: someFn,\n  },\n];\n";

    #[test]
    fn reads_the_shapes_used_by_scripts() {
        assert_eq!(string(SRC, "ROOT"), "fixtures/golden", "只认行首 const");
        assert_eq!(string(SRC, "FILE"), "fixtures/golden/BLESS.allow");
        assert_eq!(string_list(SRC, "LIST"), ["a", "b;c"]);
        assert_eq!(string_list(SRC, "SET"), ["p", "q"]);
        assert_eq!(integer(SRC, "BYTES"), 40 * 1024 * 1024);
        assert!((float(SRC, "RATIO") - 0.2).abs() < f64::EPSILON);
        let objs = object_list(SRC, "OBJS");
        assert_eq!(objs.len(), 2, "{objs:?}");
        assert_eq!(field_string(&objs[0], "kind").as_deref(), Some("k-1"));
        assert_eq!(field_string(&objs[1], "prefix").as_deref(), Some("p."));
        assert_eq!(field_string(&objs[1], "source"), None);
        assert_eq!(
            field_list(&objs[1], "source"),
            Some(vec!["s1".to_string(), "s2".to_string()])
        );
        assert!(objs[1].contains("domain:"));
    }

    #[test]
    #[should_panic(expected = "找不到顶层常量 FAKE")]
    fn constants_in_comments_do_not_count() {
        rhs(SRC, "FAKE");
    }
}
