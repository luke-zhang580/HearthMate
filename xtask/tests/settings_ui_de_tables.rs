//! 仓库级 lint（A10 自 `crates/hm-contract/tests/` 挪来）：手写反序列化表 ↔ serde 属性的文本对照（含变异自测）。
//! 行为侧由 hm-contract `settings_ui.rs` 的 `structs_deserialize_like_the_derived_versions` 等覆盖，但那边的 `derived`
//! 镜像同样是手抄的，所以这份对照仍要留着，只是归到 xtask（源码文本检查的归处）。
//! 设置页 schema 的**手写反序列化表**与类型声明上的 serde 属性一致（LOG-r12 NEW-r12-mainstate-02）。
//!
//! `src/settings_ui.rs` 的结构体与两个内部打标枚举不 derive `Deserialize`（体积规约 W-9 / W-12），反序列化按字段手写：
//! 结构体一张 `from_object!` 表（`字段: req | dflt("线上键")`），`SettingControl` / `SettingAside` 各一个按 `kind` 分派的
//! 函数。此前它与字段的 serde 属性之间没有自动约束——以后给字段加 / 去 `#[serde(default)]`、改 `rename`、加字段，模块内
//! 等价单测的 `derived` 镜像同样是手抄的，照样绿。本用例直接读源码，逐条对照：
//!
//! - 每个 `settings_ui_contract!` 结构体恰好一张表，表里的字段集合 = 声明的字段集合；
//! - 线上键 = `rename` 给的名字，否则按 `rename_all = "camelCase"` 由字段名推出；
//! - 缺省口径：字段带 `#[serde(default)]` 或类型是 `Option<…>`（derive 版缺键即 `None`）→ `dflt`，其余 → `req`；
//! - 枚举：`#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]` 原样在；每个变体按
//!   camelCase 名有一条分派分支（单元变体对单元分支），分支里的字段同上；`CONTROL_KINDS` / `ASIDE_KINDS` 与变体同序；
//! - 手写版不支持的属性（`flatten` / `alias` / `skip` / `skip_deserializing` / `default = "函数"` / `deserialize_with` /
//!   `with` / 结构体级 serde 属性）一出现就红，逼着同步改手写表。
//!
//! 纯文本对照（不编译、不反序列化），口径与模块头「手写反序列化」一节的说明一致；末尾的变异自测证明它真能抓到漂移。

const SRC: &str = include_str!("../../crates/hm-contract/src/settings_ui.rs");

/* ───────────────────────── 文本工具 ───────────────────────── */

/// 去掉 `#[cfg(test)]` 起的测试段与每行的 `//` 注释（字符串里的不算）。
fn production(src: &str) -> String {
    let head = src.split("\n#[cfg(test)]").next().unwrap_or(src);
    head.lines()
        .map(strip_line_comment)
        .collect::<Vec<_>>()
        .join("\n")
}

fn strip_line_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut prev = '\0';
    for (i, c) in line.char_indices() {
        if c == '"' && prev != '\\' {
            in_str = !in_str;
        } else if c == '/' && prev == '/' && !in_str {
            return &line[..i - 1];
        }
        prev = c;
    }
    line
}

/// `open` 处开括号（`(` / `[` / `{`）配对的闭括号下标；字符串里的括号不算。尖括号不配（函数体里有 `=>` / `->`）。
fn close_of(s: &str, open: usize) -> usize {
    let mut depth = 0usize;
    let mut in_str = false;
    let mut prev = '\0';
    for (i, c) in s[open..].char_indices() {
        if in_str {
            if c == '"' && prev != '\\' {
                in_str = false;
            }
        } else {
            match c {
                '"' => in_str = true,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return open + i;
                    }
                }
                _ => {}
            }
        }
        prev = c;
    }
    panic!(
        "括号配不上：{}",
        s[open..].chars().take(60).collect::<String>()
    );
}

/// 按深度 0 的逗号切开（括号 / 尖括号 / 字符串里的逗号不算；只用在字段表、属性、字面量列表上，那里没有 `=>`）；去掉空段。
fn split_top(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut prev = '\0';
    let mut start = 0;
    for (i, c) in s.char_indices() {
        if in_str {
            if c == '"' && prev != '\\' {
                in_str = false;
            }
        } else {
            match c {
                '"' => in_str = true,
                '(' | '[' | '{' | '<' => depth += 1,
                ')' | ']' | '}' | '>' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    out.push(&s[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        prev = c;
    }
    out.push(&s[start..]);
    out.into_iter()
        .filter(|seg| !seg.trim().is_empty())
        .collect()
}

/// 一段里开头的 `#[…]` 属性（去掉空白）与其后的正文。
fn take_attrs(seg: &str) -> (Vec<String>, &str) {
    let mut attrs = Vec::new();
    let mut rest = seg.trim_start();
    while rest.starts_with("#[") {
        let close = close_of(rest, 1);
        attrs.push(rest[..=close].split_whitespace().collect::<String>());
        rest = rest[close + 1..].trim_start();
    }
    (attrs, rest.trim())
}

/// 第一个双引号字符串的内容。
fn quoted(s: &str) -> Option<&str> {
    let open = s.find('"')?;
    let len = s[open + 1..].find('"')?;
    Some(&s[open + 1..open + 1 + len])
}

/// 前缀标识符。
fn ident(s: &str) -> &str {
    let end = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(s.len());
    &s[..end]
}

/// serde 的 `rename_all = "camelCase"` 作用于字段名（snake_case → camelCase）。
fn camel_field(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in name.chars() {
        if c == '_' {
            upper = true;
        } else if upper {
            out.push(c.to_ascii_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// serde 的 `rename_all = "camelCase"` 作用于变体名（PascalCase → camelCase）。
fn camel_variant(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_ascii_lowercase().to_string() + chars.as_str()
    })
}

/* ───────────────────────── 声明一侧 ───────────────────────── */

/// 一个字段在声明处的 serde 口径。
#[derive(Debug)]
struct Declared {
    name: String,
    /// 线上键（`rename` 或 camelCase）
    key: String,
    /// 缺键取缺省（`#[serde(default)]` 或 `Option<…>`）
    optional: bool,
}

/// 字段级 serde 属性：（有没有 `default`, `rename`, 手写表不支持的项）。
fn serde_items(attrs: &[String]) -> (bool, Option<String>, Vec<String>) {
    let mut default = false;
    let mut rename = None;
    let mut unsupported = Vec::new();
    for attr in attrs {
        let Some(inner) = attr
            .strip_prefix("#[serde(")
            .and_then(|r| r.strip_suffix(")]"))
        else {
            continue;
        };
        for item in split_top(inner) {
            let name = ident(item);
            match name {
                "default" if item == "default" => default = true,
                "skip_serializing_if" | "skip_serializing" => {}
                "rename" if item.starts_with("rename=\"") => {
                    rename = quoted(item).map(str::to_owned)
                }
                _ => unsupported.push(item.to_owned()),
            }
        }
    }
    (default, rename, unsupported)
}

/// 花括号里的字段表（结构体体 / 变体体）。
fn declared_fields(body: &str, owner: &str, problems: &mut Vec<String>) -> Vec<Declared> {
    let mut out = Vec::new();
    for seg in split_top(body) {
        let (attrs, rest) = take_attrs(seg);
        let rest = rest.strip_prefix("pub ").unwrap_or(rest);
        let Some((name, ty)) = rest.split_once(':') else {
            problems.push(format!("{owner}：读不懂的字段声明「{rest}」"));
            continue;
        };
        let name = name.trim().to_owned();
        let (default, rename, unsupported) = serde_items(&attrs);
        if !unsupported.is_empty() {
            problems.push(format!(
                "{owner}.{name}：手写反序列化不支持 serde 属性 {unsupported:?}，同步改手写表"
            ));
        }
        out.push(Declared {
            key: rename.unwrap_or_else(|| camel_field(&name)),
            optional: default || ty.trim().starts_with("Option<"),
            name,
        });
    }
    out
}

/// `settings_ui_contract! { … pub struct 名 { … } }` 的（名, 字段）。
fn contract_structs(src: &str, problems: &mut Vec<String>) -> Vec<(String, Vec<Declared>)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = src[from..].find("settings_ui_contract! {") {
        let open = from + at + "settings_ui_contract! ".len();
        let close = close_of(src, open);
        let block = &src[open + 1..close];
        let Some(decl) = block.find("pub struct ") else {
            problems.push("settings_ui_contract! 块里没有 pub struct".to_owned());
            from = close;
            continue;
        };
        if block[..decl].contains("#[serde(") {
            problems.push(format!(
                "结构体级 serde 属性手写表不支持：{}",
                block[..decl].trim()
            ));
        }
        let head = &block[decl + "pub struct ".len()..];
        let name = ident(head).to_owned();
        let body_open = head.find('{').expect("结构体体");
        let body = &head[body_open + 1..close_of(head, body_open)];
        let fields = declared_fields(body, &name, problems);
        out.push((name, fields));
        from = close;
    }
    out
}

/// 一个变体：（名, `None` = 单元变体 / `Some(字段)`）。
type Variant = (String, Option<Vec<Declared>>);

/// `pub enum 名 { … }` 的变体，并核枚举级 serde 属性。
fn tagged_enum(src: &str, name: &str, problems: &mut Vec<String>) -> Vec<Variant> {
    let decl = src
        .find(&format!("pub enum {name} {{"))
        .unwrap_or_else(|| panic!("找不到 pub enum {name}"));
    let attr_at = src[..decl].rfind("#[serde(").expect("枚举级 serde 属性");
    let attr = &src[attr_at..decl];
    let compact: String = attr[..=close_of(attr, 1)].split_whitespace().collect();
    let expected =
        "#[serde(tag=\"kind\",rename_all=\"camelCase\",rename_all_fields=\"camelCase\")]";
    if compact != expected {
        problems.push(format!(
            "{name}：枚举级 serde 属性变了（手写分派按 {expected}）：{compact}"
        ));
    }
    let open = decl + src[decl..].find('{').expect("枚举体");
    let body = &src[open + 1..close_of(src, open)];
    let mut out = Vec::new();
    for seg in split_top(body) {
        let (attrs, rest) = take_attrs(seg);
        let (_, rename, unsupported) = serde_items(&attrs);
        let variant = ident(rest).to_owned();
        if rename.is_some() || !unsupported.is_empty() {
            problems.push(format!(
                "{name}::{variant}：变体级 serde 属性手写分派不支持"
            ));
        }
        let fields = rest.find('{').map(|o| {
            let inner = &rest[o + 1..close_of(rest, o)];
            declared_fields(inner, &format!("{name}::{variant}"), problems)
        });
        out.push((variant, fields));
    }
    out
}

/* ───────────────────────── 手写表一侧 ───────────────────────── */

/// 手写表的一项：（字段, `req` / `dflt`, 线上键）。
type Entry = (String, String, String);

fn entries(body: &str, owner: &str, problems: &mut Vec<String>) -> Vec<Entry> {
    let mut out = Vec::new();
    for seg in split_top(body) {
        let seg = seg.trim();
        let parsed = seg.split_once(':').and_then(|(field, call)| {
            let call = call.trim();
            Some((
                field.trim().to_owned(),
                ident(call).to_owned(),
                quoted(call)?.to_owned(),
            ))
        });
        match parsed {
            Some(entry) => out.push(entry),
            None => problems.push(format!("{owner}：读不懂的手写表项「{seg}」")),
        }
    }
    out
}

/// `from_object!(名, "…" { 字段: how("键"), … });` 的（名, 表）。
fn object_tables(src: &str, problems: &mut Vec<String>) -> Vec<(String, Vec<Entry>)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = src[from..].find("from_object!(") {
        let start = from + at + "from_object!(".len();
        let name = ident(&src[start..]).to_owned();
        let open = start + src[start..].find('{').expect("表体");
        let close = close_of(src, open);
        let table = entries(&src[open + 1..close], &name, problems);
        out.push((name, table));
        from = close;
    }
    out
}

/// `fn 函数名(…) { … }` 的函数体。
fn fn_body<'a>(src: &'a str, func: &str) -> &'a str {
    let at = src
        .find(&format!("fn {func}("))
        .unwrap_or_else(|| panic!("找不到 fn {func}"));
    let open = at + src[at..].find('{').expect("函数体");
    &src[open + 1..close_of(src, open)]
}

/// 分派函数里的分支：（`kind` 字面量, 变体, `None` = 单元分支 / `Some(表)`）。
fn dispatch_arms(
    body: &str,
    name: &str,
    problems: &mut Vec<String>,
) -> Vec<(String, String, Option<Vec<Entry>>)> {
    let needle = format!("=> {name}::");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = body[from..].find(&needle) {
        let at = from + at;
        let before = body[..at].trim_end();
        let kind = before
            .strip_suffix('"')
            .and_then(|b| b.rfind('"').map(|q| b[q + 1..].to_owned()))
            .unwrap_or_default();
        let after = &body[at + needle.len()..];
        let variant = ident(after).to_owned();
        let rest = after[variant.len()..].trim_start();
        let table = rest.starts_with('{').then(|| {
            let inner = &rest[1..close_of(rest, 0)];
            entries(inner, &format!("{name}::{variant}"), problems)
        });
        out.push((kind, variant, table));
        from = at + needle.len();
    }
    out
}

/// `const 名: &[&str] = &[…];` 的字面量列表。
fn str_list(src: &str, name: &str) -> Vec<String> {
    let at = src
        .find(&format!("const {name}:"))
        .unwrap_or_else(|| panic!("找不到 const {name}"));
    let open = at + src[at..].find("= &[").expect("列表") + "= &".len();
    split_top(&src[open + 1..close_of(src, open)])
        .into_iter()
        .filter_map(quoted)
        .map(str::to_owned)
        .collect()
}

/* ───────────────────────── 对照 ───────────────────────── */

/// 一张手写表与声明逐字段对照。
fn compare(owner: &str, declared: &[Declared], table: &[Entry], problems: &mut Vec<String>) {
    for d in declared {
        let hits: Vec<&Entry> = table.iter().filter(|(f, _, _)| *f == d.name).collect();
        let [(_, how, key)] = hits.as_slice() else {
            problems.push(format!(
                "{owner}.{}：手写表里有 {} 项（应恰好 1 项）",
                d.name,
                hits.len()
            ));
            continue;
        };
        if *key != d.key {
            problems.push(format!(
                "{owner}.{}：手写表的线上键 \"{key}\" ≠ serde 口径 \"{}\"",
                d.name, d.key
            ));
        }
        let want = if d.optional { "dflt" } else { "req" };
        if how != want {
            problems.push(format!(
                "{owner}.{}：手写表写 {how}，按 serde 属性应为 {want}（{}）",
                d.name,
                if d.optional {
                    "default 或 Option，缺键取缺省"
                } else {
                    "必填"
                }
            ));
        }
    }
    for (field, _, _) in table {
        if !declared.iter().any(|d| d.name == *field) {
            problems.push(format!("{owner}：手写表多出字段 {field}"));
        }
    }
}

/// 对照规模：（结构体数, 结构体字段数, 变体数, 变体字段数）。
type Stats = (usize, usize, usize, usize);

fn enum_problems(
    src: &str,
    name: &str,
    func: &str,
    kinds: &str,
    problems: &mut Vec<String>,
) -> (usize, usize) {
    let variants = tagged_enum(src, name, problems);
    let arms = dispatch_arms(fn_body(src, func), name, problems);
    let names: Vec<String> = variants.iter().map(|(v, _)| camel_variant(v)).collect();
    let listed = str_list(src, kinds);
    if names != listed {
        problems.push(format!(
            "{kinds} {listed:?} 与 {name} 的变体（camelCase，声明序）{names:?} 不一致"
        ));
    }
    let mut fields = 0;
    for (variant, declared) in &variants {
        let kind = camel_variant(variant);
        let hits: Vec<_> = arms.iter().filter(|(k, _, _)| *k == kind).collect();
        let [(_, arm_variant, table)] = hits.as_slice() else {
            problems.push(format!(
                "{name}::{variant}：分派分支 \"{kind}\" 有 {} 条（应恰好 1 条）",
                hits.len()
            ));
            continue;
        };
        if arm_variant != variant {
            problems.push(format!(
                "{name}：分支 \"{kind}\" 构造的是 {arm_variant}，应为 {variant}"
            ));
        }
        match (declared, table) {
            (None, None) => {}
            (Some(declared), Some(table)) => {
                fields += declared.len();
                compare(&format!("{name}::{variant}"), declared, table, problems);
            }
            _ => problems.push(format!("{name}::{variant}：单元 / 带字段与分派分支对不上")),
        }
    }
    if arms.len() != variants.len() {
        problems.push(format!(
            "{name}：分派分支 {} 条，变体 {} 个",
            arms.len(),
            variants.len()
        ));
    }
    (variants.len(), fields)
}

fn problems_of(src: &str) -> (Stats, Vec<String>) {
    let src = production(src);
    let mut problems = Vec::new();
    let structs = contract_structs(&src, &mut problems);
    let tables = object_tables(&src, &mut problems);
    let mut struct_fields = 0;
    for (name, declared) in &structs {
        let hits: Vec<_> = tables.iter().filter(|(t, _)| t == name).collect();
        let [(_, table)] = hits.as_slice() else {
            problems.push(format!(
                "{name}：from_object! 表有 {} 张（应恰好 1 张）",
                hits.len()
            ));
            continue;
        };
        struct_fields += declared.len();
        compare(name, declared, table, &mut problems);
    }
    for (name, _) in &tables {
        if !structs.iter().any(|(s, _)| s == name) {
            problems.push(format!(
                "from_object!({name}) 不是 settings_ui_contract! 结构体"
            ));
        }
    }
    let (cv, cf) = enum_problems(
        &src,
        "SettingControl",
        "control_from_value",
        "CONTROL_KINDS",
        &mut problems,
    );
    let (av, af) = enum_problems(
        &src,
        "SettingAside",
        "aside_from_value",
        "ASIDE_KINDS",
        &mut problems,
    );
    ((structs.len(), struct_fields, cv + av, cf + af), problems)
}

/* ───────────────────────── 用例 ───────────────────────── */

#[test]
fn handwritten_tables_follow_the_serde_attributes() {
    let ((structs, struct_fields, variants, variant_fields), problems) = problems_of(SRC);
    assert!(
        problems.is_empty(),
        "settings_ui.rs 的手写反序列化与 serde 属性对不上：\n{}",
        problems.join("\n")
    );
    // 解析器自己读漏（宏写法变了）时先红，不让上面空转成绿
    assert!(structs >= 10, "只读到 {structs} 个结构体");
    assert!(struct_fields >= 40, "只读到 {struct_fields} 个结构体字段");
    assert!(variants >= 18, "只读到 {variants} 个变体");
    assert!(variant_fields >= 25, "只读到 {variant_fields} 个变体字段");
}

/// 变异自测：每种漂移各造一处，对照都要报出来。
#[test]
fn checker_reports_each_kind_of_drift() {
    let mutations = [
        (
            "    icon: dflt(\"icon\"),",
            "    icon: req(\"icon\"),",
            "Option 字段写成 req",
        ),
        (
            "    hint_id: dflt(\"hintId\"),",
            "    hint_id: dflt(\"hint_id\"),",
            "线上键拼错",
        ),
        (
            "        pub icon: String,\n",
            "        #[serde(default)]\n        pub icon: String,\n",
            "声明加了 default、表没跟",
        ),
        (
            "        pub equals: Option<String>,\n",
            "        pub equals: Option<String>,\n        pub extra: bool,\n",
            "声明加了字段、表没跟",
        ),
        (
            "            default_value: req(m, \"defaultValue\")?,\n",
            "",
            "变体分支漏字段",
        ),
        (
            "    \"switch\",\n    \"range\",\n",
            "    \"range\",\n    \"switch\",\n",
            "kind 列表换序",
        ),
        (
            "        #[serde(default)]\n        pub col: bool,",
            "        #[serde(default, alias = \"column\")]\n        pub col: bool,",
            "不支持的属性",
        ),
    ];
    for (from, to, what) in mutations {
        assert!(SRC.contains(from), "变异锚点不在源码里（{what}）：{from:?}");
        let mutated = SRC.replacen(from, to, 1);
        let (_, problems) = problems_of(&mutated);
        assert!(!problems.is_empty(), "没报出：{what}");
    }
}

#[test]
fn camel_case_follows_serde() {
    assert_eq!(camel_field("default_value"), "defaultValue");
    assert_eq!(camel_field("hint_tip_key"), "hintTipKey");
    assert_eq!(camel_field("id"), "id");
    assert_eq!(camel_variant("UiMode"), "uiMode");
    assert_eq!(camel_variant("SectionTitle"), "sectionTitle");
}
