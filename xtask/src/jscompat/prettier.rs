//! prettier 3.9.6（本机 `node_modules/prettier`）对 `.json` 文件的排版，只覆盖 JSON.stringify 产物会
//! 走到的分支。
//!
//! 依据（estree 打印器 + doc 打印器源码）：json 解析器强制 `trailingComma: "none"`；对象是
//! `group(["{", indent([line, 属性…]), line, "}"])`，`objectWrap: "preserve"` 下原文 `{` 与首个键之间有
//! 换行就强制展开（所以 `JSON.stringify(x, null, 2)` 输入的对象全部展开、紧凑输入的对象能放下就一行）；
//! 属性在 JsonRoot 下恒为 never-break-after-operator 布局 `group([group(键), ":", " ", 值])`；数组是
//! `group(["[", indent([softline, 元素…]), softline, "]"])`，全是数字时用 fill，元素多于 1 个且全是
//! 「多于 1 项的对象」（或全是多于 1 项的数组）时强制展开；字符串、键照抄原文；数字只把指数的 `+`
//! 去掉。`package.json` / `package-lock.json` / `composer.json` 走 json-stringify 解析器（全部展开）。

use std::path::Path;

use super::json::{number_to_string, quote, stringify, JsObject, JsValue};

const JSON_STRINGIFY_FILES: [&str; 3] = ["package.json", "package-lock.json", "composer.json"];

pub(crate) struct Options {
    pub(crate) print_width: usize,
    pub(crate) tab_width: usize,
    pub(crate) use_tabs: bool,
    pub(crate) eol: &'static str,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            print_width: 80,
            tab_width: 2,
            use_tabs: false,
            eol: "\n",
        }
    }
}

/// 生成物排版用的 prettier 选项：原仓库根 `.prettierrc`（`printWidth: 100`、`endOfLine: "auto"`，
/// `singleQuote` 对 JSON 不起作用，其余缺省）的内联值（r15-xtask-finish，规约风险 6）。去 npm 删掉
/// `.prettierrc` 之后（r15-denpm-1）不再查找任何 prettier 配置文件，genpool / rule-fixture 生成物恒照
/// 这份排版，金标不出 diff；单测直接锁这几个值。
pub(crate) const REPO_OPTIONS: Options = Options {
    print_width: 100,
    tab_width: 2,
    use_tabs: false,
    eol: "\n",
};

/// `prettier.format(JSON.stringify(value[, null, 2]), { ...REPO_OPTIONS, filepath: file })`。
/// `expanded` 为 true 表示输入是带缩进的 JSON.stringify（对象全部按原文保持展开）。
pub(crate) fn format_json(value: &JsValue, expanded: bool, file: &Path) -> crate::Result<String> {
    let opts = &REPO_OPTIONS;
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if JSON_STRINGIFY_FILES.contains(&name.as_str()) {
        let unit = if opts.use_tabs {
            "\t".to_string()
        } else {
            " ".repeat(opts.tab_width)
        };
        let text = format!("{}\n", stringify(value, &unit));
        return Ok(text.replace('\n', opts.eol));
    }
    if !name.ends_with(".json") {
        return Err(format!("Rust 版 prettier 排版只支持 .json 文件：{}", file.display()).into());
    }
    Ok(render(value, expanded, opts))
}

/// 排版主体：值 → doc → 文本（末尾带换行）。
pub(crate) fn render(value: &JsValue, expanded: bool, opts: &Options) -> String {
    let doc = Doc::Concat(vec![value_doc(value, expanded), Doc::Line(LineKind::Hard)]);
    print_doc(&doc, opts)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LineKind {
    Soft,
    Normal,
    Hard,
}

enum Doc {
    Text(String),
    Concat(Vec<Doc>),
    /// 内容与是否已断开（shouldBreak，或 propagateBreaks 从子组 / 硬换行传上来的）
    Group(Box<Doc>, bool),
    Indent(Box<Doc>),
    Line(LineKind),
    Fill(Vec<Doc>),
}

fn text(s: &str) -> Doc {
    Doc::Text(s.to_string())
}

/// propagateBreaks：子组断开或含硬换行，父组也断开
fn breaks(doc: &Doc) -> bool {
    match doc {
        Doc::Text(_) => false,
        Doc::Group(_, brk) => *brk,
        Doc::Concat(parts) | Doc::Fill(parts) => parts.iter().any(breaks),
        Doc::Indent(inner) => breaks(inner),
        Doc::Line(kind) => *kind == LineKind::Hard,
    }
}

fn group(parts: Vec<Doc>, should_break: bool) -> Doc {
    let contents = Doc::Concat(parts);
    let brk = should_break || breaks(&contents);
    Doc::Group(Box::new(contents), brk)
}

fn value_doc(value: &JsValue, expanded: bool) -> Doc {
    match value {
        JsValue::Null => text("null"),
        JsValue::Bool(b) => text(if *b { "true" } else { "false" }),
        JsValue::Number(n) => number_doc(*n),
        JsValue::String(s) => Doc::Text(quote(s)),
        JsValue::Array(items) => array_doc(items, expanded),
        JsValue::Object(o) => object_doc(o, expanded),
    }
}

/// JSON.stringify 写出的数字；负数在 babel 里是一元负号 + 数字字面量
fn number_doc(n: f64) -> Doc {
    if !n.is_finite() {
        return text("null");
    }
    let raw = number_to_string(n);
    match raw.strip_prefix('-') {
        Some(abs) => Doc::Concat(vec![text("-"), Doc::Text(print_number(abs))]),
        None => Doc::Text(print_number(&raw)),
    }
}

/// prettier 的 printNumber 作用在 JS 数字串上只剩一处差别：指数的 `+` 去掉（1e+21 → 1e21）
fn print_number(raw: &str) -> String {
    raw.replacen("e+", "e", 1)
}

fn object_doc(o: &JsObject, expanded: bool) -> Doc {
    if o.is_empty() {
        return text("{}");
    }
    let mut inner = vec![Doc::Line(LineKind::Normal)];
    for (i, (key, value)) in o.iter().enumerate() {
        if i > 0 {
            inner.push(text(","));
            inner.push(Doc::Line(LineKind::Normal));
        }
        inner.push(group(
            vec![
                group(vec![Doc::Text(quote(key))], false),
                text(":"),
                text(" "),
                value_doc(value, expanded),
            ],
            false,
        ));
    }
    group(
        vec![
            text("{"),
            Doc::Indent(Box::new(Doc::Concat(inner))),
            Doc::Line(LineKind::Normal),
            text("}"),
        ],
        expanded,
    )
}

fn array_doc(items: &[JsValue], expanded: bool) -> Doc {
    if items.is_empty() {
        return text("[]");
    }
    let all_objects = items
        .iter()
        .all(|v| matches!(v, JsValue::Object(o) if o.len() > 1));
    let all_arrays = items
        .iter()
        .all(|v| matches!(v, JsValue::Array(a) if a.len() > 1));
    let should_break = items.len() > 1 && (all_objects || all_arrays);
    let numbers = items
        .iter()
        .all(|v| matches!(v, JsValue::Number(n) if n.is_finite()));
    let mut parts = Vec::with_capacity(items.len() * 2);
    for (i, item) in items.iter().enumerate() {
        let last = i + 1 == items.len();
        if numbers {
            let mut cell = vec![value_doc(item, expanded)];
            if !last {
                cell.push(text(","));
            }
            parts.push(Doc::Concat(cell));
            if !last {
                parts.push(Doc::Line(LineKind::Normal));
            }
        } else {
            if i > 0 {
                parts.push(Doc::Concat(vec![text(","), Doc::Line(LineKind::Normal)]));
            }
            parts.push(group(vec![value_doc(item, expanded)], false));
        }
    }
    let body = if numbers {
        Doc::Fill(parts)
    } else {
        Doc::Concat(parts)
    };
    group(
        vec![
            text("["),
            Doc::Indent(Box::new(Doc::Concat(vec![Doc::Line(LineKind::Soft), body]))),
            Doc::Line(LineKind::Soft),
            text("]"),
        ],
        should_break,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Break,
    Flat,
}

#[derive(Clone, Copy)]
enum Item<'a> {
    Doc(&'a Doc),
    /// fill 从第 n 段起的剩余部分（DOC_FILL_PRINTED_LENGTH）
    Fill(&'a [Doc], usize),
}

#[derive(Clone, Copy)]
struct Cmd<'a> {
    indent: usize,
    mode: Mode,
    item: Item<'a>,
}

fn cmd_at(parts: &[Doc], idx: usize, indent: usize, mode: Mode) -> Cmd<'_> {
    Cmd {
        indent,
        mode,
        item: Item::Doc(&parts[idx]),
    }
}

/// getStringWidth：ASCII 走长度；其余按 East Asian Wide / Fullwidth 记 2，控制字符、组合附加符、
/// 变体选择符记 0（emoji 序列按码点逐个计，prettier 先整体按 emoji 正则记 2——JSON 生成物里不会有）。
fn str_width(s: &str) -> usize {
    if s.bytes().all(|b| (0x20..=0x7f).contains(&b)) {
        return s.len();
    }
    s.chars().map(char_width).sum()
}

fn char_width(c: char) -> usize {
    let cp = u32::from(c);
    if cp <= 31
        || (127..=159).contains(&cp)
        || (768..=879).contains(&cp)
        || (65024..=65039).contains(&cp)
    {
        return 0;
    }
    let fullwidth = cp == 12288 || (65281..=65376).contains(&cp) || (65504..=65510).contains(&cp);
    if fullwidth
        || WIDE
            .as_chunks::<2>()
            .0
            .iter()
            .any(|r| (r[0]..=r[1]).contains(&cp))
    {
        2
    } else {
        1
    }
}

fn indent_text(levels: usize, opts: &Options) -> String {
    if opts.use_tabs {
        "\t".repeat(levels)
    } else {
        " ".repeat(levels * opts.tab_width)
    }
}

fn print_doc(root: &Doc, opts: &Options) -> String {
    let width = opts.print_width as isize;
    let mut out = String::new();
    let mut pos: isize = 0;
    let mut remeasure = false;
    let mut cmds = vec![Cmd {
        indent: 0,
        mode: Mode::Break,
        item: Item::Doc(root),
    }];
    while let Some(cmd) = cmds.pop() {
        let doc = match cmd.item {
            Item::Fill(parts, offset) => {
                push_fill(parts, offset, cmd, &mut cmds, width - pos);
                continue;
            }
            Item::Doc(doc) => doc,
        };
        match doc {
            Doc::Text(s) => {
                out.push_str(s);
                pos += str_width(s) as isize;
            }
            Doc::Concat(parts) => {
                for part in parts.iter().rev() {
                    cmds.push(Cmd {
                        item: Item::Doc(part),
                        ..cmd
                    });
                }
            }
            Doc::Indent(inner) => cmds.push(Cmd {
                indent: cmd.indent + 1,
                mode: cmd.mode,
                item: Item::Doc(inner),
            }),
            Doc::Group(contents, brk) => {
                let next = if cmd.mode == Mode::Flat && !remeasure {
                    Cmd {
                        indent: cmd.indent,
                        mode: if *brk { Mode::Break } else { Mode::Flat },
                        item: Item::Doc(contents),
                    }
                } else {
                    remeasure = false;
                    let flat = Cmd {
                        indent: cmd.indent,
                        mode: Mode::Flat,
                        item: Item::Doc(contents),
                    };
                    if !*brk && fits(&[flat], &cmds, width - pos, false) {
                        flat
                    } else {
                        Cmd {
                            mode: Mode::Break,
                            ..flat
                        }
                    }
                };
                cmds.push(next);
            }
            Doc::Fill(parts) => push_fill(parts, 0, cmd, &mut cmds, width - pos),
            Doc::Line(kind) => {
                if cmd.mode == Mode::Flat && *kind != LineKind::Hard {
                    if *kind == LineKind::Normal {
                        out.push(' ');
                        pos += 1;
                    }
                } else {
                    if cmd.mode == Mode::Flat {
                        remeasure = true;
                    }
                    let kept = out.trim_end_matches([' ', '\t']).len();
                    out.truncate(kept);
                    out.push_str(opts.eol);
                    out.push_str(&indent_text(cmd.indent, opts));
                    pos = (cmd.indent * opts.tab_width) as isize;
                }
            }
        }
    }
    out
}

/// printDocToString 的 fill 分支：前两段放得下就平铺，只有第一段放得下就在其后换行。
fn push_fill<'a>(
    parts: &'a [Doc],
    offset: usize,
    cmd: Cmd<'a>,
    cmds: &mut Vec<Cmd<'a>>,
    rem: isize,
) {
    let len = parts.len().saturating_sub(offset);
    if len == 0 {
        return;
    }
    let content_flat = cmd_at(parts, offset, cmd.indent, Mode::Flat);
    let content_break = cmd_at(parts, offset, cmd.indent, Mode::Break);
    let content_fits = fits(&[content_flat], &[], rem, true);
    if len == 1 {
        cmds.push(if content_fits {
            content_flat
        } else {
            content_break
        });
        return;
    }
    let ws_flat = cmd_at(parts, offset + 1, cmd.indent, Mode::Flat);
    let ws_break = cmd_at(parts, offset + 1, cmd.indent, Mode::Break);
    if len == 2 {
        if content_fits {
            cmds.push(ws_flat);
            cmds.push(content_flat);
        } else {
            cmds.push(ws_break);
            cmds.push(content_break);
        }
        return;
    }
    let second_flat = cmd_at(parts, offset + 2, cmd.indent, Mode::Flat);
    let both_fit = fits(&[content_flat, ws_flat, second_flat], &[], rem, true);
    cmds.push(Cmd {
        indent: cmd.indent,
        mode: cmd.mode,
        item: Item::Fill(parts, offset + 2),
    });
    if both_fit {
        cmds.push(ws_flat);
        cmds.push(content_flat);
    } else if content_fits {
        cmds.push(ws_break);
        cmds.push(content_flat);
    } else {
        cmds.push(ws_break);
        cmds.push(content_break);
    }
}

/// prettier 的 fits：先量 `next`，量完再接着量主栈里接下来要打的命令，遇到断开模式的换行即放得下。
fn fits<'a>(next: &[Cmd<'a>], rest: &[Cmd<'a>], mut width: isize, must_be_flat: bool) -> bool {
    let mut rest_idx = rest.len();
    let mut pending_space = false;
    let mut stack: Vec<(Mode, Item<'a>)> = next.iter().rev().map(|c| (c.mode, c.item)).collect();
    while width >= 0 {
        let Some((mode, item)) = stack.pop() else {
            if rest_idx == 0 {
                return true;
            }
            rest_idx -= 1;
            stack.push((rest[rest_idx].mode, rest[rest_idx].item));
            continue;
        };
        let doc = match item {
            Item::Fill(parts, offset) => {
                for part in parts[offset..].iter().rev() {
                    stack.push((mode, Item::Doc(part)));
                }
                continue;
            }
            Item::Doc(doc) => doc,
        };
        match doc {
            Doc::Text(s) => {
                if !s.is_empty() {
                    if pending_space {
                        width -= 1;
                        pending_space = false;
                    }
                    width -= str_width(s) as isize;
                }
            }
            Doc::Concat(parts) | Doc::Fill(parts) => {
                for part in parts.iter().rev() {
                    stack.push((mode, Item::Doc(part)));
                }
            }
            Doc::Indent(inner) => stack.push((mode, Item::Doc(inner))),
            Doc::Group(contents, brk) => {
                if must_be_flat && *brk {
                    return false;
                }
                let group_mode = if *brk { Mode::Break } else { mode };
                stack.push((group_mode, Item::Doc(contents)));
            }
            Doc::Line(kind) => {
                if mode == Mode::Break || *kind == LineKind::Hard {
                    return true;
                }
                if *kind == LineKind::Normal {
                    pending_space = true;
                }
            }
        }
    }
    false
}

/// prettier 内置的 East Asian Wide 区间表（get-east-asian-width；两两一组为闭区间，Fullwidth 另判）
const WIDE: [u32; 244] = [
    0x1100, 0x115F, 0x231A, 0x231B, 0x2329, 0x232A, 0x23E9, 0x23EC, 0x23F0, 0x23F0, 0x23F3, 0x23F3,
    0x25FD, 0x25FE, 0x2614, 0x2615, 0x2630, 0x2637, 0x2648, 0x2653, 0x267F, 0x267F, 0x268A, 0x268F,
    0x2693, 0x2693, 0x26A1, 0x26A1, 0x26AA, 0x26AB, 0x26BD, 0x26BE, 0x26C4, 0x26C5, 0x26CE, 0x26CE,
    0x26D4, 0x26D4, 0x26EA, 0x26EA, 0x26F2, 0x26F3, 0x26F5, 0x26F5, 0x26FA, 0x26FA, 0x26FD, 0x26FD,
    0x2705, 0x2705, 0x270A, 0x270B, 0x2728, 0x2728, 0x274C, 0x274C, 0x274E, 0x274E, 0x2753, 0x2755,
    0x2757, 0x2757, 0x2795, 0x2797, 0x27B0, 0x27B0, 0x27BF, 0x27BF, 0x2B1B, 0x2B1C, 0x2B50, 0x2B50,
    0x2B55, 0x2B55, 0x2E80, 0x2E99, 0x2E9B, 0x2EF3, 0x2F00, 0x2FD5, 0x2FF0, 0x2FFF, 0x3001, 0x303E,
    0x3041, 0x3096, 0x3099, 0x30FF, 0x3105, 0x312F, 0x3131, 0x318E, 0x3190, 0x31E5, 0x31EF, 0x321E,
    0x3220, 0x3247, 0x3250, 0xA48C, 0xA490, 0xA4C6, 0xA960, 0xA97C, 0xAC00, 0xD7A3, 0xF900, 0xFAFF,
    0xFE10, 0xFE19, 0xFE30, 0xFE52, 0xFE54, 0xFE66, 0xFE68, 0xFE6B, 0x16FE0, 0x16FE4, 0x16FF0,
    0x16FF6, 0x17000, 0x18CD5, 0x18CFF, 0x18D1E, 0x18D80, 0x18DF2, 0x1AFF0, 0x1AFF3, 0x1AFF5,
    0x1AFFB, 0x1AFFD, 0x1AFFE, 0x1B000, 0x1B122, 0x1B132, 0x1B132, 0x1B150, 0x1B152, 0x1B155,
    0x1B155, 0x1B164, 0x1B167, 0x1B170, 0x1B2FB, 0x1D300, 0x1D356, 0x1D360, 0x1D376, 0x1F004,
    0x1F004, 0x1F0CF, 0x1F0CF, 0x1F18E, 0x1F18E, 0x1F191, 0x1F19A, 0x1F200, 0x1F202, 0x1F210,
    0x1F23B, 0x1F240, 0x1F248, 0x1F250, 0x1F251, 0x1F260, 0x1F265, 0x1F300, 0x1F320, 0x1F32D,
    0x1F335, 0x1F337, 0x1F37C, 0x1F37E, 0x1F393, 0x1F3A0, 0x1F3CA, 0x1F3CF, 0x1F3D3, 0x1F3E0,
    0x1F3F0, 0x1F3F4, 0x1F3F4, 0x1F3F8, 0x1F43E, 0x1F440, 0x1F440, 0x1F442, 0x1F4FC, 0x1F4FF,
    0x1F53D, 0x1F54B, 0x1F54E, 0x1F550, 0x1F567, 0x1F57A, 0x1F57A, 0x1F595, 0x1F596, 0x1F5A4,
    0x1F5A4, 0x1F5FB, 0x1F64F, 0x1F680, 0x1F6C5, 0x1F6CC, 0x1F6CC, 0x1F6D0, 0x1F6D2, 0x1F6D5,
    0x1F6D8, 0x1F6DC, 0x1F6DF, 0x1F6EB, 0x1F6EC, 0x1F6F4, 0x1F6FC, 0x1F7E0, 0x1F7EB, 0x1F7F0,
    0x1F7F0, 0x1F90C, 0x1F93A, 0x1F93C, 0x1F945, 0x1F947, 0x1F9FF, 0x1FA70, 0x1FA7C, 0x1FA80,
    0x1FA8A, 0x1FA8E, 0x1FAC6, 0x1FAC8, 0x1FAC8, 0x1FACD, 0x1FADC, 0x1FADF, 0x1FAEA, 0x1FAEF,
    0x1FAF8, 0x20000, 0x2FFFD, 0x30000, 0x3FFFD,
];

#[cfg(test)]
mod tests {
    use super::{render, Options, REPO_OPTIONS};
    use crate::jscompat::json;

    fn opts(width: usize) -> Options {
        Options {
            print_width: width,
            ..Options::default()
        }
    }

    /// r15-denpm-1：仓库 `.prettierrc` 已随 npm 删除，生成物恒照内联值排版；直接锁内联值（= 原
    /// `.prettierrc` 的 `printWidth: 100`、`endOfLine: "auto"`，其余为 prettier 缺省）。
    #[test]
    fn repo_prettier_options_are_inlined() {
        assert_eq!(
            (
                REPO_OPTIONS.print_width,
                REPO_OPTIONS.tab_width,
                REPO_OPTIONS.use_tabs,
                REPO_OPTIONS.eol,
            ),
            (100, 2, false, "\n")
        );
    }

    #[test]
    fn prettier_collapses_compact_input_when_it_fits() {
        let v = json::parse(r#"{"a":1,"b":[1,2,3],"c":{"d":"x"},"e":[]}"#).unwrap();
        assert_eq!(
            render(&v, false, &opts(100)),
            "{ \"a\": 1, \"b\": [1, 2, 3], \"c\": { \"d\": \"x\" }, \"e\": [] }\n"
        );
    }

    #[test]
    fn prettier_breaks_arrays_of_multi_key_objects() {
        let v = json::parse(r#"[{"a":1,"b":2},{"a":3,"b":4}]"#).unwrap();
        assert_eq!(
            render(&v, false, &opts(100)),
            "[\n  { \"a\": 1, \"b\": 2 },\n  { \"a\": 3, \"b\": 4 }\n]\n"
        );
        let single = json::parse(r#"[{"a":1},{"a":3}]"#).unwrap();
        assert_eq!(
            render(&single, false, &opts(100)),
            "[{ \"a\": 1 }, { \"a\": 3 }]\n"
        );
    }

    #[test]
    fn prettier_keeps_objects_expanded_for_indented_input() {
        let v = json::parse(r#"{"a":["X","Y"],"b":{}}"#).unwrap();
        assert_eq!(
            render(&v, true, &opts(100)),
            "{\n  \"a\": [\"X\", \"Y\"],\n  \"b\": {}\n}\n"
        );
    }

    #[test]
    fn prettier_breaks_long_groups_outside_in() {
        let v = json::parse(r#"{"key":["aaaaaaaa","bbbbbbbb","cccccccc"]}"#).unwrap();
        assert_eq!(
            render(&v, false, &opts(30)),
            "{\n  \"key\": [\n    \"aaaaaaaa\",\n    \"bbbbbbbb\",\n    \"cccccccc\"\n  ]\n}\n"
        );
        let nums = json::parse("[1000,2000,3000,4000,5000]").unwrap();
        assert_eq!(
            render(&nums, false, &opts(14)),
            "[\n  1000, 2000,\n  3000, 4000,\n  5000\n]\n"
        );
    }
}
