//! i18n 使用审计：
//!   - 对拍 locales/zh-CN.json 与 en-US.json（键集与 `{占位符}` 集合）；
//!   - 扫描 crates/（.rs，含 hm-ui）中的静态引用与复数调用；
//!   - 用显式登记表覆盖 Rust `format!` / 按值域选键产生的动态键族（可登记值域）；
//!   - 区分生产引用、仅测试引用与真正未引用，不自动删除任何键（未引用键是门禁问题，见 `gate_problems`）。
//!
//! 用法：`cargo xtask i18n-audit [--json] [--check]`；`--check` 有门禁问题时退出码 1。
//!
//! 动态键族的证据只认 hm-ui / 宿主 Rust 源码，值域只读 hm-contract 的 serde 枚举。

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::LazyLock;

use flate2::read::GzDecoder;
use regex::Regex;
use serde_json::{json, Map, Value};

use crate::util;

/// Intl.PluralRules 的非 other 类别：复数调用（`fmt_plural` 等）会按类别查 `<key>.<类别>`。
const PLURAL_CATEGORIES: [&str; 5] = ["zero", "one", "two", "few", "many"];

/// 整份文件都是测试代码、但靠 lib.rs 上的 `#[cfg(any(test, feature = "test-support"))]` 挡住生产
/// 构建的模块，只能显式登记。
const TEST_SUPPORT_GATED_FILES: [&str; 1] = ["crates/hm-core/src/test_support.rs"];

type DomainFn = fn(&Path) -> crate::Result<Vec<String>>;

/// 动态键族登记。
///
/// `sources` 是生产代码证据（hm-ui 为主，键在宿主 / 契约里拼的指到那里），任一存在即可；只认 Rust 源码
/// （`.rs`）。`domain` 是 Rust 真源的值域读法（hm-contract 的 serde 枚举或随包卡库 / 战棋白名单）。
struct Family {
    prefix: &'static str,
    sources: &'static [&'static str],
    keys: Option<&'static [&'static str]>,
    domain: Option<DomainFn>,
}

const fn fam(prefix: &'static str, sources: &'static [&'static str]) -> Family {
    Family {
        prefix,
        sources,
        keys: None,
        domain: None,
    }
}

const FAMILIES: &[Family] = &[
    fam(
        "arena.heroTip.",
        &["crates/hm-data/src/arena/draft_view.rs"],
    ),
    fam("arena.synergy.", &["crates/hm-ui/src/pages/arena.rs"]),
    fam("class.", &["crates/hm-ui/src/pages/builder.rs"]),
    fam(
        "counter.",
        &[
            "crates/hm-ui/src/overlay/badges.rs",
            "crates/hm-contract/src/counters_ui.rs",
        ],
    ),
    fam("counterTip.", &["crates/hm-core/src/counters/badges.rs"]),
    fam("ft.", &["crates/hm-ui/src/pages/deck.rs"]),
    fam("grave.pool.", &["crates/hm-ui/src/overlay/hud/grave.rs"]),
    fam("gt.", &["crates/hm-ui/src/pages/matches/table.rs"]),
    Family {
        domain: Some(marker_domain),
        ..fam("marker.", &["crates/hm-ui/src/overlay/opp/hand.rs"])
    },
    fam("modal.", &["crates/hm-ui/src/pages/settings/actions.rs"]),
    fam("onboard.uiMode.", &["crates/hm-ui/src/pages/onboarding.rs"]),
    fam(
        "overlay.darkGift.",
        &["crates/hm-ui/src/overlay/opp/hand.rs"],
    ),
    fam(
        "overlay.unsupported.",
        &["crates/hm-core/src/deck_panel.rs"],
    ),
    fam("pool.", &["crates/hm-ui/src/overlay/opp/hand.rs"]),
    fam(
        "pop.pool_",
        &["crates/hm-ui/src/overlay/synergy/pool_tooltip/groups.rs"],
    ),
    fam("quality.", &["crates/hm-ui/src/components/card_row.rs"]),
    Family {
        domain: Some(race_domain),
        ..fam("race.", &["crates/hm-ui/src/pages/arena.rs"])
    },
    fam("result.", &["crates/hm-ui/src/pages/matches/table.rs"]),
    fam("scene.", &["crates/hm-ui/src/overlay/deck/waiting.rs"]),
    fam("school.", &["crates/hm-core/src/counters/badges.rs"]),
    fam("secretTrig.", &["crates/hm-ui/src/overlay/hud/secrets.rs"]),
    fam(
        "settings.counter.",
        &[
            "crates/hm-ui/src/pages/settings/counters.rs",
            "crates/hm-contract/src/counters_ui.rs",
        ],
    ),
    // 「正在生效的专家设置」说明按条数取复数，键经设置界面契约的 summaryKey 传到 hm-ui（rows.rs 的
    // `tr.fmt_plural(key, …)`），Rust 侧没有字面键的复数调用点，变体键登记成族
    fam(
        "settings.expertActive.hint.",
        &[
            "crates/hm-ui/src/pages/settings/rows.rs",
            "crates/hm-domain/src/settings_ui_schema.rs",
        ],
    ),
    fam(
        "settings.hsPath.reject.",
        &["crates/hm-ui/src/pages/settings/actions.rs"],
    ),
    Family {
        domain: Some(rank_tier_domain),
        ..fam("rank.", &["crates/hm-ui/src/pages/matches/trend.rs"])
    },
    Family {
        keys: Some(&["skin.badExt", "skin.empty", "skin.tooBig"]),
        ..fam("skin.", &["crates/hm-ui/src/pages/settings/actions.rs"])
    },
    Family {
        domain: Some(skin_issue_domain),
        ..fam("skin.issue.", &["crates/hm-ui/src/pages/settings/skin.rs"])
    },
    fam(
        "skin.preset.",
        &["crates/hm-ui/src/pages/settings/skin/gallery.rs"],
    ),
    // hm-ui 卡组库按 `format!("slice.{value}")` 拼
    fam("slice.", &["crates/hm-ui/src/pages/decklib/model.rs"]),
    fam("status.catchup.", &["crates/hm-domain/src/status_page.rs"]),
    fam("status.store.", &["crates/hm-domain/src/status_page.rs"]),
    fam("tools.", &["crates/hm-ui/src/overlay/tools.rs"]),
];

static RENAME_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r#"rename<ws>*=<ws>*"([^"]+)""#));
static CFG_TEST_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"#\[cfg\(test\)\]"));
static PLACEHOLDER_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"\{([A-Za-z0-9_]+)\}"));
static RUST_KEY_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#""([a-zA-Z][a-zA-Z0-9_.-]*\.[a-zA-Z0-9_.-]+)""#));
static RUST_T_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#"\.t\(<ws>*"([a-zA-Z][a-zA-Z0-9_.-]*)""#));
static RUST_TEXT_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#"\.text\(<ws>*"([a-zA-Z][a-zA-Z0-9_-]*\.[a-zA-Z0-9_.-]+)""#));
/// 契约 `UiText::key("<key>")` / `UiText::with_vars("<key>", …)`：宿主拼好键、hm-ui 渲染时取词。
static UI_TEXT_KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
    util::js_re(
        r#"(?-u:\b)UiText::(?:key|with_vars)\(<ws>*"([a-zA-Z][a-zA-Z0-9_-]*\.[a-zA-Z0-9_.-]+)""#,
    )
});
/// hm-ui 的其余取词入口：`Tr` / `I18n` 的 `.get` / `.get_or` / `.fmt` / `.text_or` / `.format` / `.format_or`，
/// 与首参是取词句柄的 `t_or(<句柄>, "<key>", …)`。
static UI_DICT_CALL_RE: LazyLock<Regex> = LazyLock::new(|| {
    util::js_re(
        r#"(?:\.(?:get|get_or|fmt|text_or|format|format_or)\(|(?-u:\b)t_or\(<ws>*[A-Za-z_][A-Za-z0-9_.]*<ws>*,)<ws>*"([a-zA-Z][a-zA-Z0-9_-]*\.[a-zA-Z0-9_.-]+)""#,
    )
});
/// hm-ui `view!` 里的 `data-i18n="…"` / `data-i18n-tip` / `data-i18n-aria` / `data-i18n-placeholder`：标出节点文案的键。
static UI_DATA_I18N_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#"data-i18n(?:-[a-z]+)*\s*=\s*"([^"\r\n]+)""#));
static RUST_FORMAT_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#"format!\(<ws>*"([a-zA-Z][a-zA-Z0-9_.-]*\.)\{"#));
/// `tr.fmt_plural("<key>", …)` / `i18n.format_plural("<key>", …)` / `fmt_plural_num(tr, "<key>", …)` /
/// `UiText::plural("<key>", …)`（`\b` 取 ASCII 口径）。
static RUST_PLURAL_CALL_RE: LazyLock<Regex> = LazyLock::new(|| {
    util::js_re(
        r#"(?-u:\b)(?:(?:fmt_plural|format_plural|UiText::plural)\(|fmt_plural_num\(<ws>*[A-Za-z_][A-Za-z0-9_.]*<ws>*,)<ws>*"([a-zA-Z][a-zA-Z0-9_.-]*)""#,
    )
});

fn group1<'h>(re: &Regex, text: &'h str) -> Vec<&'h str> {
    re.captures_iter(text)
        .filter_map(|c| c.get(1))
        .map(|m| m.as_str())
        .collect()
}

/// Rust 真源的值域：`enum NAME { … }`（到行首 `}`）里各变体的 serde `rename` 值，按声明序。
fn serde_enum_renames(root: &Path, file: &str, name: &str) -> crate::Result<Vec<String>> {
    let text = util::read_text(&root.join(file))?;
    let re = util::js_re(&format!(r"enum {name} \{{([\s\S]*?)\n\}}"));
    let body = re
        .captures(&text)
        .and_then(|c| c.get(1))
        .map_or("", |m| m.as_str());
    Ok(group1(&RENAME_RE, body)
        .into_iter()
        .map(String::from)
        .collect())
}

/// `rank.<tier>`：hm-contract `RankTier`（线上字面量与 locales 的 `rank.<tier>` 同名）
fn rank_tier_domain(root: &Path) -> crate::Result<Vec<String>> {
    serde_enum_renames(root, "crates/hm-contract/src/types/host.rs", "RankTier")
}

/// `skin.issue.<code>`：hm-contract `SkinIssueCode`（`SKIN_ISSUE_CODES` 是全集）
fn skin_issue_domain(root: &Path) -> crate::Result<Vec<String>> {
    serde_enum_renames(root, "crates/hm-contract/src/skin.rs", "SkinIssueCode")
}

/// `marker.<mechanic>`：hm-contract `TrackedMechanic`（变体、`TRACKED_MECHANICS` 与 `as_str` 出自
/// `tracked_mechanics!` 调用处同一张表，这里读那张表的 rename 值）
fn marker_domain(root: &Path) -> crate::Result<Vec<String>> {
    serde_enum_renames(
        root,
        "crates/hm-contract/src/types/mechanics.rs",
        "TrackedMechanic",
    )
}

/// `race.<slug>`（IR-G1c-05）：两份随包卡库快照（enUS / zhCN）中可收集卡的全部种族，
/// 并上战棋部落白名单 `BG_TRIBE_RACES`（含 `ABERRATION` 与 `MECH`）。新扩展新增可收集种族或战棋部落时，
/// `i18n-audit --check` 自动核对两份字典是否补齐 `race.*`。
fn race_domain(root: &Path) -> crate::Result<Vec<String>> {
    let mut races = BTreeSet::new();
    for snap in [
        "data/cards-snapshot-enUS.json.gz",
        "data/cards-snapshot-zhCN.json.gz",
    ] {
        let file = File::open(root.join(snap)).map_err(|e| format!("打开 {snap} 失败：{e}"))?;
        let val: Value = serde_json::from_reader(GzDecoder::new(file))
            .map_err(|e| format!("解析 {snap} 失败：{e}"))?;
        let cards = val
            .get("cards")
            .and_then(Value::as_array)
            .or_else(|| val.as_array())
            .ok_or_else(|| format!("{snap} 缺少 cards 数组"))?;
        for card in cards {
            if card.get("collectible").and_then(Value::as_bool) != Some(true) {
                continue;
            }
            if let Some(race) = card
                .get("race")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                races.insert(race.to_string());
            }
            if let Some(list) = card.get("races").and_then(Value::as_array) {
                for r in list
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    races.insert(r.to_string());
                }
            }
        }
    }
    let tribes_src = util::read_text(&root.join("crates/hm-core/src/bg/tribes.rs"))?;
    let bg_re = util::js_re(r"pub const BG_TRIBE_RACES:[^=]*=\s*\[([\s\S]*?)\];");
    let lit_re = util::js_re(r#""([A-Z0-9_]+)""#);
    if let Some(body) = bg_re
        .captures(&tribes_src)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
    {
        for race in group1(&lit_re, body) {
            races.insert(race.to_string());
        }
    }
    Ok(races.into_iter().collect())
}

/// 整份文件都算测试代码的路径（相对仓库根，`/` 分隔）。
fn is_test_file(rel: &str) -> bool {
    rel.starts_with("test/")
        || rel.starts_with("tests/")
        || rel.contains("/test/")
        || rel.contains("/tests/")
        || rel.starts_with("crates/hm-golden/")
        || TEST_SUPPORT_GATED_FILES.contains(&rel)
        || rel.ends_with("_tests.rs")
}

/// 扫描从 `i` 开始的 Rust 字符串或 raw 字符串字面量，返回 `(内容切片, 结束字节下标)`。
fn scan_rust_string_at(text: &str, i: usize) -> Option<(&str, usize)> {
    let b = text.as_bytes();
    let n = b.len();
    let ident = |k: Option<usize>| {
        k.and_then(|k| b.get(k))
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
    };
    if b[i] == b'"' {
        let mut j = i + 1;
        while j < n && b[j] != b'"' {
            j += if b[j] == b'\\' { 2 } else { 1 };
        }
        let end = (j + 1).min(n);
        let inner = text.get(i + 1..j.min(n)).unwrap_or("");
        return Some((inner, end));
    }
    if b[i] == b'r'
        && (!ident(i.checked_sub(1)) || (i >= 1 && b[i - 1] == b'b' && !ident(i.checked_sub(2))))
    {
        let mut j = i + 1;
        while b.get(j) == Some(&b'#') {
            j += 1;
        }
        if b.get(j) == Some(&b'"') {
            let hashes = j - i - 1;
            let close = format!("\"{}", "#".repeat(hashes));
            let inner_start = j + 1;
            let (inner_end, end) = match text[inner_start..].find(&close) {
                Some(k) => (inner_start + k, inner_start + k + close.len()),
                None => (n, n),
            };
            let inner = text.get(inner_start..inner_end).unwrap_or("");
            return Some((inner, end));
        }
    }
    None
}

/// 扫描从 `i` 开始的 Rust 字符字面量（如 `'a'` / `'{'` / `'\''`），命中时返回结束下标。
fn scan_rust_char_at(text: &str, i: usize) -> Option<usize> {
    let b = text.as_bytes();
    if b.get(i) != Some(&b'\'') {
        return None;
    }
    match b.get(i + 1) {
        Some(b'\\') => b
            .get(i + 3..)
            .and_then(|rest| rest.iter().position(|&c| c == b'\''))
            .map(|k| i + 3 + k + 1),
        Some(b'\'') | None => None,
        Some(_) => {
            let width = text[i + 1..].chars().next().map_or(1, char::len_utf8);
            (b.get(i + 1 + width) == Some(&b'\'')).then_some(i + 2 + width)
        }
    }
}

/// `#[cfg(test)]` 之后的条目终点：第一个 `{` 的配对 `}`，或深度 0 的 `;`（跳过字符串与字符字面量里的花括号）。
fn skip_cfg_item(text: &str, from: usize) -> usize {
    let b = text.as_bytes();
    let mut depth = 0i64;
    let mut j = from;
    while j < b.len() {
        if let Some((_, end)) = scan_rust_string_at(text, j) {
            j = end;
            continue;
        }
        if let Some(end) = scan_rust_char_at(text, j) {
            j = end;
            continue;
        }
        match b[j] {
            b';' if depth == 0 => break,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    j
}

/// D1-10：英文界面不应出现渲染层源码里写死的全角标点。
const FULLWIDTH_PUNCT: &[char] = &[
    '、', '。', '，', '《', '》', '【', '】', '「', '」', '『', '』', '（', '）', '！', '：', '；',
    '？', '～', '“', '”', '‘', '’',
];

/// `fatal.rs` 在字典尚未载入或解析失败时使用的内置双语回退键（英文在前、中文在后，显式留白）。
const FATAL_BILINGUAL_FALLBACK_KEYS: [&str; 5] = [
    "fatal.stalled",
    "overlay.fatalReloading",
    "overlay.fatalStopped",
    "fatal.autoReloadEditing",
    "fatal.autoReload",
];

fn has_fullwidth_punct(s: &str) -> bool {
    s.chars().any(|c| FULLWIDTH_PUNCT.contains(&c))
}

/// 判断带全角标点的字符串字面量是否属于非界面展示的开发日志、编译器属性或 `fatal.rs` 内置双语回退。
fn is_exempt_fullwidth_literal(rel: &str, before: &str, inner: &str) -> bool {
    if inner.starts_with("[hm-ui]") {
        return true;
    }
    let trimmed = before.trim_end();
    if [
        "reason =",
        "reason=",
        "note =",
        "note=",
        ".expect(",
        "panic!(",
        "unreachable!(",
        "debug_assert!(",
        "debug_assert_eq!(",
    ]
    .iter()
    .any(|suffix| trimmed.ends_with(suffix))
    {
        return true;
    }
    if rel == "crates/hm-ui/src/fatal.rs"
        && FATAL_BILINGUAL_FALLBACK_KEYS
            .iter()
            .any(|k| trimmed.ends_with(&format!("\"{k}\",")))
    {
        return true;
    }
    false
}

/// D1-10：扫描 `crates/hm-ui/src/` 生产字符串字面量中的硬编码全角标点（注释、`#[cfg(test)]` 与字符字面量已剥离）。
fn scan_hm_ui_fullwidth_punct(rel: &str, prod: &str) -> Vec<(String, String)> {
    if !rel.starts_with("crates/hm-ui/src/") {
        return Vec::new();
    }
    let mut out = Vec::new();
    let bytes = prod.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if let Some((inner, end)) = scan_rust_string_at(prod, i) {
            if has_fullwidth_punct(inner) && !is_exempt_fullwidth_literal(rel, &prod[..i], inner) {
                let sample: String = inner.chars().take(48).collect();
                out.push((rel.to_string(), format!("\"{sample}\"")));
            }
            i = end;
            continue;
        }
        if let Some(end) = scan_rust_char_at(prod, i) {
            i = end;
            continue;
        }
        i += 1;
    }
    out
}

/// Rust 源码去注释：最小词法，按「代码 / 行注释 / 块注释 / 字符串」走一遍；此前的两条
/// 正则会把 `///` 文档注释里的 `/*`（如 hm-domain onboarding.rs 的「cloud/*」）当成块注释开头，一直吞到
/// 后面的 `*/`。规则：
/// - 代码里的 `//`（含 `///`、`//!`）起行注释，删到行尾、换行保留；行注释里的 `/*` 不起块注释；
/// - 代码里的 `/*` 起块注释，按 Rust 语义可嵌套，整段换成一个空格；
/// - `"…"`（含 `b"…"`）按 `\` 转义走到配对引号；raw 串 `r"…"` / `r#"…"#` / `br#"…"#`（`r` 前不是标识符
///   字符，或是独立的 `b`）走到同样个数的 `#`；串里的 `//`、`/*` 原样保留；
/// - `'"'`、`'\''` 这类字符字面量原样保留，不开字符串；其余 `'`（生命周期 `'a`、标签）只当普通字符。
///
/// 分隔符都是 ASCII，按字节判断不会切到多字节字符中间；只有注释会打断原样拷贝的片段。
fn strip_rust_comments(text: &str) -> String {
    let b = text.as_bytes();
    let n = b.len();
    let at = |k: usize| b.get(k).copied();
    let ident = |k: Option<usize>| {
        k.and_then(|k| b.get(k))
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
    };
    let mut out = String::with_capacity(n);
    let mut kept = 0;
    let mut i = 0;
    while i < n {
        match (b[i], at(i + 1)) {
            (b'/', Some(b'/')) => {
                out.push_str(&text[kept..i]);
                i = text[i..].find('\n').map_or(n, |k| i + k);
                kept = i;
            }
            (b'/', Some(b'*')) => {
                out.push_str(&text[kept..i]);
                let mut depth = 1u32;
                i += 2;
                while i < n && depth > 0 {
                    match (b[i], at(i + 1)) {
                        (b'/', Some(b'*')) => {
                            depth += 1;
                            i += 2;
                        }
                        (b'*', Some(b'/')) => {
                            depth -= 1;
                            i += 2;
                        }
                        _ => i += 1,
                    }
                }
                out.push(' ');
                kept = i;
            }
            (b'"', _) => {
                let mut j = i + 1;
                while j < n && b[j] != b'"' {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                i = (j + 1).min(n);
            }
            (b'r', _)
                if !ident(i.checked_sub(1))
                    || (i >= 1 && b[i - 1] == b'b' && !ident(i.checked_sub(2))) =>
            {
                let mut j = i + 1;
                while at(j) == Some(b'#') {
                    j += 1;
                }
                if at(j) == Some(b'"') {
                    let close = format!("\"{}", "#".repeat(j - i - 1));
                    i = text[j + 1..]
                        .find(&close)
                        .map_or(n, |k| j + 1 + k + close.len());
                } else {
                    i += 1;
                }
            }
            (b'\'', next) => {
                let stop = match next {
                    Some(b'\\') => b
                        .get(i + 3..)
                        .and_then(|rest| rest.iter().position(|&c| c == b'\''))
                        .map(|k| i + 3 + k + 1),
                    Some(b'\'') | None => None,
                    Some(_) => {
                        let width = text[i + 1..].chars().next().map_or(1, char::len_utf8);
                        (at(i + 1 + width) == Some(b'\'')).then_some(i + 2 + width)
                    }
                };
                i = stop.unwrap_or(i + 1);
            }
            _ => i += 1,
        }
    }
    out.push_str(&text[kept.min(n)..]);
    out
}

/// Rust 源码里只保留生产部分：去掉注释（`strip_rust_comments`），去掉 `#[cfg(test)]` 标注的条目。
fn rust_production_text(text: &str) -> String {
    let no_comments = strip_rust_comments(text);
    let src: &str = &no_comments;
    let mut out = String::new();
    let mut i = 0;
    while i < src.len() {
        let Some(m) = CFG_TEST_RE.find_at(src, i) else {
            break;
        };
        out.push_str(&src[i..m.start()]);
        i = skip_cfg_item(src, m.end()) + 1;
    }
    if i < src.len() {
        out.push_str(&src[i..]);
    }
    out
}

/// Rust 的复数调用（hm-ui 的 `tr.fmt_plural`、`I18n` 字典的 `.format_plural`、辅助函数
/// `fmt_plural_num(tr, "<key>", …)` 与 hm-app / hm-core / hm-contract 的 `UiText::plural`）键是字面量时的键；
/// 键是变量的不算——调用点改成每个分支各写字面键，经契约数据传键的登记进 FAMILIES。调用点按 `<key>.<类别>`
/// 隐式引用复数变体键；生产代码里的这些键也核对缺键。
fn rust_plural_call_keys(text: &str) -> Vec<&str> {
    group1(&RUST_PLURAL_CALL_RE, text)
}

/// 取词入口里的字面键（核对缺键用；复数调用另见 [`rust_plural_call_keys`]）：
/// - 各 crate：`.t("…")`（hm-ui `Tr` 与宿主 `I18n` 同名）；`.text("…")`（integrations 的 `host.text` 也取文案，设置取值
///   的同名方法键不带点，只认带点的）；契约 `UiText::key` / `UiText::with_vars`；
/// - 只在 hm-ui：[`UI_DICT_CALL_RE`] 的带点键，以及 `data-i18n*` 属性的任意非空字面键。这几个方法名在宿主 crate 里另有 JSON / 设置 / 内存
///   读取的同名方法（hm-memory 的 `.get("Blizzard.T5.Services.ServiceManager")`），那里不算取词。
fn literal_dict_keys<'h>(rel: &str, prod: &'h str) -> Vec<&'h str> {
    let mut forms: Vec<&Regex> = vec![&*RUST_T_RE, &*RUST_TEXT_RE, &*UI_TEXT_KEY_RE];
    if rel.starts_with("crates/hm-ui/") {
        forms.extend([&*UI_DICT_CALL_RE, &*UI_DATA_I18N_RE]);
    }
    forms.into_iter().flat_map(|re| group1(re, prod)).collect()
}

fn placeholder_names(v: &Value) -> String {
    let text = util::js_value_string(v);
    let mut names: Vec<&str> = group1(&PLACEHOLDER_RE, &text);
    names.sort_by(|a, b| util::cmp_utf16(a, b));
    names.join(",")
}

/// 占位符对拍：同一键两种语言的 `{name}` 集合必须一致。
fn placeholder_mismatches(zh: &Map<String, Value>, en: &Map<String, Value>) -> Vec<String> {
    let mut out = Vec::new();
    for key in util::js_object_keys(zh) {
        let (Some(z), Some(e)) = (zh.get(key), en.get(key)) else {
            continue;
        };
        let (a, b) = (placeholder_names(z), placeholder_names(e));
        if a != b {
            out.push(format!("{key}：zh {{{a}}} ≠ en {{{b}}}"));
        }
    }
    out
}

fn strip_plural(s: &str) -> &str {
    for cat in PLURAL_CATEGORIES {
        if let Some(base) = s.strip_suffix(cat).and_then(|r| r.strip_suffix('.')) {
            return base;
        }
    }
    s
}

/// 值域对拍：domain 里的值都要有键；族里的键（去掉复数后缀）都要在 domain 里。
fn family_domain_problems(prefix: &str, domain: &[String], keys: &[String]) -> Vec<String> {
    if domain.is_empty() {
        return vec![format!("{prefix}: 值域读不出来（登记的 domain 读法失效）")];
    }
    let mut problems = Vec::new();
    let key_set: HashSet<&str> = keys.iter().map(String::as_str).collect();
    for value in domain {
        if !key_set.contains(format!("{prefix}{value}").as_str()) {
            problems.push(format!("{prefix}: 值域里的 {value} 没有文案键"));
        }
    }
    let allowed: HashSet<&str> = domain.iter().map(String::as_str).collect();
    for key in keys {
        let base = strip_plural(key.get(prefix.len()..).unwrap_or(""));
        if !allowed.contains(base) {
            problems.push(format!("{prefix}: {key} 不在值域里（孤儿）"));
        }
    }
    problems
}

/// 递归列文件（跳过 node_modules / generated 目录，跟随符号链接；目录项按字节序）。
fn walk(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) -> crate::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for name in util::sorted_dir_names(dir)? {
        let full = dir.join(&name);
        if std::fs::metadata(&full)?.is_dir() {
            if name != "node_modules" && name != "generated" {
                walk(&full, exts, out)?;
            }
        } else if exts.iter().any(|ext| name.ends_with(*ext)) {
            out.push(full);
        }
    }
    Ok(())
}

/// 扫描过程中累积的引用。
struct Scan<'a> {
    locale_keys: &'a HashSet<String>,
    zh_keys: &'a [String],
    uses: HashMap<String, HashSet<String>>,
    missing_static: Vec<(String, String)>,
    dynamic: Vec<(String, String)>,
    fullwidth_punct: Vec<(String, String)>,
}

impl Scan<'_> {
    fn add_use(&mut self, key: &str, file: &str) {
        self.uses
            .entry(key.to_string())
            .or_default()
            .insert(file.to_string());
    }

    fn has_zh_prefix(&self, prefix: &str) -> bool {
        self.zh_keys.iter().any(|k| k.starts_with(prefix))
    }

    fn scan_rust(&mut self, rel: &str, text: &str) {
        let prod = rust_production_text(text);
        let test = is_test_file(rel);
        for key in group1(&RUST_KEY_RE, text) {
            if !self.locale_keys.contains(key) {
                continue;
            }
            // 生产引用只数去掉注释与 #[cfg(test)] 之后还在的；其余记作测试引用
            let in_prod = !test && prod.contains(&format!("\"{key}\""));
            let file = if in_prod {
                rel.to_string()
            } else {
                format!("crates/test/{rel}")
            };
            self.add_use(key, &file);
        }
        // fmt_plural / UiText::plural 的复数变体键（`<key>.one` 等）由调用点隐式引用；调用在去掉注释与
        // #[cfg(test)] 之后还在的算生产引用，其余记作测试引用
        let prod_plural_keys = rust_plural_call_keys(&prod);
        let prod_plural: HashSet<&str> = prod_plural_keys.iter().copied().collect();
        for key in rust_plural_call_keys(text) {
            let in_prod = !test && prod_plural.contains(key);
            for cat in PLURAL_CATEGORIES {
                let variant = format!("{key}.{cat}");
                if self.locale_keys.contains(&variant) {
                    let file = if in_prod {
                        rel.to_string()
                    } else {
                        format!("crates/test/{rel}")
                    };
                    self.add_use(&variant, &file);
                }
            }
        }
        // 复数调用的字面键也核对缺键，只核对带点的。按出现顺序走，
        // 重复项由 dedup_pairs 去掉（保留首次出现的顺序）
        if !test {
            for key in prod_plural_keys {
                if key.contains('.') && !self.locale_keys.contains(key) {
                    self.missing_static.push((rel.to_string(), key.to_string()));
                }
            }
        }
        if !test {
            for key in literal_dict_keys(rel, &prod) {
                if !self.locale_keys.contains(key) {
                    self.missing_static.push((rel.to_string(), key.to_string()));
                }
            }
            self.fullwidth_punct
                .extend(scan_hm_ui_fullwidth_punct(rel, &prod));
        }
        for prefix in group1(&RUST_FORMAT_RE, text) {
            if self.has_zh_prefix(prefix) {
                self.dynamic.push((rel.to_string(), prefix.to_string()));
            }
        }
    }
}

struct FamilyReport {
    prefix: &'static str,
    source: Value,
    keys: Vec<String>,
}

struct Report {
    total_keys: usize,
    placeholder_mismatch: Vec<String>,
    only_zh: Vec<String>,
    only_en: Vec<String>,
    missing_static: Vec<(String, String)>,
    unregistered_dynamic: Vec<(String, String)>,
    invalid_families: Vec<String>,
    fullwidth_punct: Vec<(String, String)>,
    families: Vec<FamilyReport>,
    used_production: Vec<(String, Vec<String>)>,
    test_only: Vec<(String, Vec<String>)>,
    unused: Vec<String>,
}

fn read_locale(root: &Path, rel: &str) -> crate::Result<Map<String, Value>> {
    let text = util::read_text(&root.join(rel))?;
    match serde_json::from_str::<Value>(&text).map_err(|e| format!("{rel}：{e}"))? {
        Value::Object(map) => Ok(map),
        _ => Err(format!("{rel} 不是 JSON 对象").into()),
    }
}

fn sorted_keys(map: &Map<String, Value>) -> Vec<String> {
    let mut keys: Vec<String> = map.keys().cloned().collect();
    keys.sort_by(|a, b| util::cmp_utf16(a, b));
    keys
}

/// 同一 `(文件, 值)` 只留第一次出现。
fn dedup_pairs(items: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    items
        .into_iter()
        .filter(|item| seen.insert(item.clone()))
        .collect()
}

/// 引用来源：`crates/` 下全部 `.rs`（含出货的 hm-ui）。
fn source_files(root: &Path) -> crate::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    walk(&root.join("crates"), &[".rs"], &mut files)?;
    Ok(files)
}

/// 族证据里的 Rust 文件（证据只认 `.rs`；非 Rust 的证据由 `every_family_has_rust_evidence_on_disk` 拦）。
fn rust_sources(family: &Family) -> impl Iterator<Item = &'static str> {
    family
        .sources
        .iter()
        .copied()
        .filter(|s| s.ends_with(".rs"))
}

fn family_reports(
    root: &Path,
    zh_keys: &[String],
    locale_keys: &HashSet<String>,
    invalid: &mut Vec<String>,
) -> crate::Result<Vec<FamilyReport>> {
    let mut reports = Vec::new();
    for family in FAMILIES {
        let keys: Vec<String> = zh_keys
            .iter()
            .filter(|k| k.starts_with(family.prefix))
            .filter(|k| family.keys.is_none_or(|allow| allow.contains(&k.as_str())))
            .cloned()
            .collect();
        if !family.sources.iter().any(|s| root.join(s).exists()) {
            invalid.push(format!(
                "{}: source 都不存在 {}",
                family.prefix,
                family.sources.join(" / ")
            ));
        } else if !rust_sources(family).any(|s| root.join(s).exists()) {
            invalid.push(format!(
                "{}: Rust 证据都不存在 {}",
                family.prefix,
                rust_sources(family).collect::<Vec<_>>().join(" / ")
            ));
        }
        if keys.is_empty() {
            invalid.push(format!("{}: locales 中没有匹配键", family.prefix));
        }
        let missing: Vec<&str> = family
            .keys
            .unwrap_or_default()
            .iter()
            .copied()
            .filter(|k| !locale_keys.contains(*k))
            .collect();
        if !missing.is_empty() {
            invalid.push(format!(
                "{}: 登记键不存在 {}",
                family.prefix,
                missing.join(", ")
            ));
        }
        if let Some(domain) = family.domain {
            let values = domain(root)?;
            // 子族（skin.issue. 挂在 skin. 之下）的键不算父族的
            invalid.extend(family_domain_problems(family.prefix, &values, &keys));
        }
        reports.push(FamilyReport {
            prefix: family.prefix,
            source: json!(family.sources),
            keys,
        });
    }
    Ok(reports)
}

/// 生产静态 / 仅测试 / 未引用三分（动态族里的键不参与）。
type UseSplit = (
    Vec<(String, Vec<String>)>,
    Vec<(String, Vec<String>)>,
    Vec<String>,
);

fn split_uses(
    zh_keys: &[String],
    dynamic_keys: &HashSet<&str>,
    uses: &HashMap<String, HashSet<String>>,
) -> UseSplit {
    let (mut used, mut test_only, mut unused) = (Vec::new(), Vec::new(), Vec::new());
    for key in zh_keys {
        if dynamic_keys.contains(key.as_str()) {
            continue;
        }
        let mut files: Vec<String> = uses
            .get(key)
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default();
        files.sort_by(|a, b| util::cmp_utf16(a, b));
        let production: Vec<String> = files.iter().filter(|f| !is_test_file(f)).cloned().collect();
        if !production.is_empty() {
            used.push((key.clone(), production));
        } else if !files.is_empty() {
            test_only.push((key.clone(), files));
        } else {
            unused.push(key.clone());
        }
    }
    (used, test_only, unused)
}

fn analyze(root: &Path) -> crate::Result<Report> {
    let zh = read_locale(root, "locales/zh-CN.json")?;
    let en = read_locale(root, "locales/en-US.json")?;
    let zh_keys = sorted_keys(&zh);
    let en_keys = sorted_keys(&en);
    let locale_keys: HashSet<String> = zh_keys.iter().chain(&en_keys).cloned().collect();
    let mut scan = Scan {
        locale_keys: &locale_keys,
        zh_keys: &zh_keys,
        uses: HashMap::new(),
        missing_static: Vec::new(),
        dynamic: Vec::new(),
        fullwidth_punct: Vec::new(),
    };
    for file in source_files(root)? {
        let rel = util::rel_slash(root, &file);
        let text = util::read_text(&file)?;
        scan.scan_rust(&rel, &text);
    }
    let mut invalid_families = Vec::new();
    let families = family_reports(root, &zh_keys, &locale_keys, &mut invalid_families)?;
    let dynamic_keys: HashSet<&str> = families
        .iter()
        .flat_map(|f| f.keys.iter().map(String::as_str))
        .collect();
    let unregistered: Vec<(String, String)> = scan
        .dynamic
        .into_iter()
        .filter(|(_, prefix)| !FAMILIES.iter().any(|f| prefix.starts_with(f.prefix)))
        .collect();
    let (used_production, test_only, unused) = split_uses(&zh_keys, &dynamic_keys, &scan.uses);
    Ok(Report {
        total_keys: zh_keys.len(),
        placeholder_mismatch: placeholder_mismatches(&zh, &en),
        only_zh: zh_keys
            .iter()
            .filter(|k| !en.contains_key(k.as_str()))
            .cloned()
            .collect(),
        only_en: en_keys
            .iter()
            .filter(|k| !zh.contains_key(k.as_str()))
            .cloned()
            .collect(),
        missing_static: dedup_pairs(scan.missing_static),
        unregistered_dynamic: dedup_pairs(unregistered),
        invalid_families,
        fullwidth_punct: dedup_pairs(scan.fullwidth_punct),
        families,
        used_production,
        test_only,
        unused,
    })
}

/// 门禁问题（`--check` 有任一条即退出码 1）。「生产与测试都不引用的键」也算（pre-push 与 CI 都跑
/// `i18n-audit --check`）。
fn gate_problems(r: &Report) -> Vec<String> {
    let mut out = Vec::new();
    out.extend(r.only_zh.iter().map(|k| format!("en-US 缺键 {k}")));
    out.extend(r.only_en.iter().map(|k| format!("zh-CN 缺键 {k}")));
    out.extend(
        r.missing_static
            .iter()
            .map(|(file, key)| format!("{file} 引用了缺失键 {key}")),
    );
    out.extend(r.unregistered_dynamic.iter().map(|(file, prefix)| {
        format!("{file} 的动态前缀 {prefix} 未在 DYNAMIC_I18N_FAMILIES 登记")
    }));
    out.extend(r.invalid_families.iter().cloned());
    out.extend(
        r.fullwidth_punct
            .iter()
            .map(|(file, sample)| format!("{file} 生产字符串含硬编码全角标点（D1-10）：{sample}")),
    );
    out.extend(
        r.placeholder_mismatch
            .iter()
            .map(|item| format!("占位符不一致 {item}")),
    );
    out.extend(r.unused.iter().map(|k| format!("未引用键 {k}")));
    out
}

fn render_report(r: &Report) -> String {
    let dynamic_count = r
        .families
        .iter()
        .flat_map(|f| f.keys.iter())
        .collect::<HashSet<_>>()
        .len();
    let problems = gate_problems(r);
    let family_list = r
        .families
        .iter()
        .map(|f| format!("{}({})", f.prefix, f.keys.len()))
        .collect::<Vec<_>>()
        .join(", ");
    let mut lines = vec![
        format!(
            "i18n 键 {}：生产静态 {} / 动态族 {dynamic_count} / 仅测试 {} / 未引用 {}",
            r.total_keys,
            r.used_production.len(),
            r.test_only.len(),
            r.unused.len()
        ),
        format!("动态键族 {}：{family_list}", r.families.len()),
        format!("门禁问题 {}", problems.len()),
    ];
    lines.extend(problems.iter().map(|p| format!("  ✖ {p}")));
    if !r.test_only.is_empty() {
        let items: Vec<String> = r.test_only.iter().map(|(k, _)| format!("  {k}")).collect();
        lines.push(format!("\n仅测试引用：\n{}", items.join("\n")));
    }
    if !r.unused.is_empty() {
        let items: Vec<String> = r.unused.iter().map(|k| format!("  {k}")).collect();
        lines.push(format!("\n真正未引用：\n{}", items.join("\n")));
    }
    lines.join("\n")
}

/// `--json`：按 `JSON.stringify(report, null, 2)` 的形态输出，字段与顺序固定。
fn report_json(r: &Report) -> Value {
    let key_files = |items: &[(String, Vec<String>)]| -> Vec<Value> {
        items
            .iter()
            .map(|(key, files)| json!({ "key": key, "files": files }))
            .collect()
    };
    json!({
        "totalKeys": r.total_keys,
        "placeholderMismatch": r.placeholder_mismatch,
        "localeMismatch": { "onlyZh": r.only_zh, "onlyEn": r.only_en },
        "missingStatic": r.missing_static.iter().map(|(file, key)| json!({ "file": file, "key": key })).collect::<Vec<_>>(),
        "unregisteredDynamic": r.unregistered_dynamic.iter().map(|(file, prefix)| json!({ "file": file, "prefix": prefix })).collect::<Vec<_>>(),
        "invalidFamilies": r.invalid_families,
        "fullwidthPunct": r.fullwidth_punct.iter().map(|(file, sample)| json!({ "file": file, "sample": sample })).collect::<Vec<_>>(),
        "families": r.families.iter().map(|f| json!({ "prefix": f.prefix, "source": f.source, "keys": f.keys })).collect::<Vec<_>>(),
        "usedProduction": key_files(&r.used_production),
        "testOnly": key_files(&r.test_only),
        "unused": r.unused,
    })
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let json_mode = args.iter().any(|a| a == "--json");
    let check = args.iter().any(|a| a == "--check");
    let report = analyze(&util::repo_root()?)?;
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&report_json(&report))?);
    } else {
        println!("{}", render_report(&report));
    }
    if check && !gate_problems(&report).is_empty() {
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rust 的注释与 #[cfg(test)] 条目从生产文本里剥掉。
    #[test]
    fn rust_production_text_strips_comments_and_cfg_test() {
        let src = [
            "fn live() { host.t(\"status.live\"); } // 注释里的 \"status.comment\"",
            "/* 块注释 \"status.block\" */",
            "#[cfg(test)]",
            "mod tests {",
            "    fn t() { assert_eq!(x.t(\"status.testonly\"), 1); { nested(); } }",
            "}",
            "fn after() { host.t(\"status.after\"); let url = \"http://x\"; }",
        ]
        .join("\n");
        let prod = rust_production_text(&src);
        assert!(prod.contains("\"status.live\""));
        assert!(prod.contains("\"status.after\""));
        assert!(prod.contains("\"http://x\""), "字符串里的 // 不是注释");
        for gone in ["status.comment", "status.block", "status.testonly"] {
            assert!(!prod.contains(gone), "{gone} 不该留在生产文本里");
        }
    }

    /// 行注释 / 字符串 / 字符字面量里的 `/*` 不开块注释，块注释可嵌套，raw 串原样保留，生命周期不开字符字面量。
    #[test]
    fn rust_comment_lexer_ignores_block_openers_in_line_comments_and_strings() {
        let src = [
            "/// 同步到 cloud/* 的数据（文档注释里的 /*）",
            "fn toggles() { host.t(\"onboard.privacy.cloud\"); }",
            "//! 模块注释 /* 也不算",
            "fn glob() { let g = \"**/*.rs\"; host.t(\"status.glob\"); }",
            "fn quote() { let q = '\"'; let e = '\\''; host.t(\"status.quote\"); }",
            "fn raw() { let r = r#\"say \"/*\" here\"#; host.t(\"status.raw\"); }",
            "fn life<'a>(x: &'a str) -> &'a str { host.t(\"status.life\"); x }",
            "/* 外层 /* 内层 \"status.inner\" */ 仍在注释 \"status.outer\" */",
            "fn tail() { host.t(\"status.tail\"); } // 行尾 */",
            "*/ fn after() { host.t(\"status.end\"); }",
        ]
        .join("\n");
        let prod = rust_production_text(&src);
        for kept in [
            "onboard.privacy.cloud",
            "status.glob",
            "status.quote",
            "status.raw",
            "status.life",
            "status.tail",
            "status.end",
        ] {
            assert!(
                prod.contains(&format!("\"{kept}\"")),
                "{kept} 应留在生产文本里"
            );
        }
        assert!(prod.contains("\"**/*.rs\""), "字符串里的 /* 原样保留");
        assert!(prod.contains("r#\"say \"/*\" here\"#"), "raw 串原样保留");
        for gone in [
            "cloud/*",
            "模块注释",
            "status.inner",
            "status.outer",
            "行尾",
        ] {
            assert!(!prod.contains(gone), "{gone} 不该留在生产文本里");
        }
        // 多字节字符紧挨着分隔符也不会切坏 UTF-8；字符字面量里的非 BMP 字符按一个字符算
        assert_eq!(strip_rust_comments("“x”/*注*/'😀'é//尾"), "“x” '😀'é");
    }

    /// Rust 的 `tr.fmt_plural("…")` / `UiText::plural("…")` / `.format_plural("…")` 取第一个实参的字面键（实参换行
    /// 也算），`fmt_plural_num(<句柄>, "…")` 取第二个；键是变量、名字只是后缀相同（`my_fmt_plural`）、
    /// 局部 `plural(…)`、`fmt_plural_num` 的定义都不算。
    #[test]
    fn rust_plural_calls_pick_literal_first_arg() {
        let src = [
            "let a = tr.fmt_plural(\"deck.cards\", n, &[]);",
            "let b = tr.fmt_plural(",
            "    \"settings.streamer.twitchConnectWaiting\",",
            "    minutes_left(d, now_ms),",
            "    &vars,",
            ");",
            "let c = hm_contract::UiText::plural(\"status.loopRestarts\", r, no_vars());",
            "let d = tr.fmt_plural(key, n, &[]);",
            "let e = fmt_plural_num(tr, \"x.num\", 1.0, &[]);",
            "let f = plural(\"x.local\", 1);",
            "let g = my_fmt_plural(\"x.prefixed\", 1);",
            "let h = dict.format_plural(\"x.dict\", n, &[]);",
            "let i = fmt_plural_num(env.app.tr, \"x.path\", 2.5, &[]);",
            "fn fmt_plural_num(tr: Tr, key: &str, n: f64) {}",
            "let j = my_format_plural(\"x.mine\", 1);",
        ]
        .join("\n");
        assert_eq!(
            rust_plural_call_keys(&src),
            [
                "deck.cards",
                "settings.streamer.twitchConnectWaiting",
                "status.loopRestarts",
                "x.num",
                "x.dict",
                "x.path",
            ]
        );
    }

    /// Rust 复数调用隐式引用 `<key>.<类别>`；`#[cfg(test)]` 里的调用只算测试引用。
    #[test]
    fn rust_plural_calls_reference_variant_keys() {
        let zh_keys: Vec<String> = ["a.n", "a.n.one", "b.n", "b.n.one", "c.n", "c.n.few"]
            .iter()
            .map(|k| (*k).to_string())
            .collect();
        let locale_keys: HashSet<String> = zh_keys.iter().cloned().collect();
        let mut scan = Scan {
            locale_keys: &locale_keys,
            zh_keys: &zh_keys,
            uses: HashMap::new(),
            missing_static: Vec::new(),
            dynamic: Vec::new(),
            fullwidth_punct: Vec::new(),
        };
        let src = [
            "fn live() { tr.fmt_plural(\"a.n\", 1, &[]); UiText::plural(\"c.n\", 2, v); }",
            "#[cfg(test)]",
            "mod tests {",
            "    fn t() { tr.fmt_plural(\"b.n\", 1, &[]); }",
            "}",
        ]
        .join("\n");
        scan.scan_rust("crates/hm-ui/src/x.rs", &src);
        let files = |key: &str| -> Vec<String> {
            let mut v: Vec<String> = scan
                .uses
                .get(key)
                .map(|s| s.iter().cloned().collect())
                .unwrap_or_default();
            v.sort();
            v
        };
        assert_eq!(files("a.n.one"), ["crates/hm-ui/src/x.rs"]);
        assert_eq!(files("c.n.few"), ["crates/hm-ui/src/x.rs"]);
        assert_eq!(files("b.n.one"), ["crates/test/crates/hm-ui/src/x.rs"]);
    }

    /// 生产代码里复数调用的字面键不在 locales 里要报缺键（此前打错键门禁仍是绿的）；
    /// `#[cfg(test)]` 条目、`*_tests.rs` 与不带点的键不报，同键只报一次。
    #[test]
    fn rust_plural_call_keys_are_checked_for_missing() {
        let zh_keys: Vec<String> = ["a.n", "a.n.one"]
            .iter()
            .map(|k| (*k).to_string())
            .collect();
        let locale_keys: HashSet<String> = zh_keys.iter().cloned().collect();
        let mut scan = Scan {
            locale_keys: &locale_keys,
            zh_keys: &zh_keys,
            uses: HashMap::new(),
            missing_static: Vec::new(),
            dynamic: Vec::new(),
            fullwidth_punct: Vec::new(),
        };
        let src = [
            "fn live() { tr.fmt_plural(\"a.n\", 1, &[]); d.format_plural(\"a.typo\", 2, &[]); }",
            "fn more() { UiText::plural(\"b.gone\", 1, v); tr.fmt_plural(\"nodot\", 1, &[]); }",
            "fn again() { UiText::plural(\"b.gone\", 2, v); }",
            "#[cfg(test)]",
            "mod tests {",
            "    fn t() { tr.fmt_plural(\"c.testonly\", 1, &[]); }",
            "}",
        ]
        .join("\n");
        scan.scan_rust("crates/hm-ui/src/x.rs", &src);
        scan.scan_rust("crates/hm-ui/src/x_tests.rs", &src);
        let file = "crates/hm-ui/src/x.rs".to_string();
        assert_eq!(
            dedup_pairs(scan.missing_static),
            [
                (file.clone(), "a.typo".to_string()),
                (file, "b.gone".to_string())
            ]
        );
    }

    fn scan_for<'a>(locale_keys: &'a HashSet<String>, zh_keys: &'a [String]) -> Scan<'a> {
        Scan {
            locale_keys,
            zh_keys,
            uses: HashMap::new(),
            missing_static: Vec::new(),
            dynamic: Vec::new(),
            fullwidth_punct: Vec::new(),
        }
    }

    /// 只用 `tr.get("…")` 取词的 hm-ui 源码，键不在 locales 里也进门禁。
    #[test]
    fn ui_tr_get_with_missing_key_is_a_gate_problem() {
        let zh_keys = vec!["a.b".to_string()];
        let locale_keys: HashSet<String> = zh_keys.iter().cloned().collect();
        let mut scan = scan_for(&locale_keys, &zh_keys);
        scan.scan_rust(
            "crates/hm-ui/src/x.rs",
            "fn label(tr: Tr) -> String { tr.get(\"missing.key\") }",
        );
        let missing = dedup_pairs(scan.missing_static);
        assert_eq!(
            missing,
            [(
                "crates/hm-ui/src/x.rs".to_string(),
                "missing.key".to_string()
            )]
        );
        let report = Report {
            total_keys: 1,
            placeholder_mismatch: Vec::new(),
            only_zh: Vec::new(),
            only_en: Vec::new(),
            missing_static: missing,
            unregistered_dynamic: Vec::new(),
            invalid_families: Vec::new(),
            fullwidth_punct: Vec::new(),
            families: Vec::new(),
            used_production: Vec::new(),
            test_only: Vec::new(),
            unused: Vec::new(),
        };
        assert_eq!(
            gate_problems(&report),
            ["crates/hm-ui/src/x.rs 引用了缺失键 missing.key"]
        );
    }

    /// hm-ui 的取词入口都核对缺键：`Tr` / `I18n` 的取词方法、`t_or`（参数折行）、`data-i18n*` 属性与契约 `UiText`；
    /// locales 里有的键、不带点的 JSON 取键、注释与 `#[cfg(test)]` 里的不报。宿主 crate 里只认 `.t` / `.text` /
    /// `UiText`，同名的 `.get("…")` 不算取词。
    #[test]
    fn dictionary_entry_points_are_checked_for_missing() {
        let zh_keys = vec!["ok.key".to_string()];
        let locale_keys: HashSet<String> = zh_keys.iter().cloned().collect();
        let mut scan = scan_for(&locale_keys, &zh_keys);
        let ui = [
            "fn v(tr: Tr, d: &I18n) {",
            "    tr.get(\"ok.key\"); tr.get(\"m.get\"); tr.get_or(\"m.getOr\", s); tr.fmt(\"m.fmt\", &[]);",
            "    d.text_or(\"m.textOr\", \"F\"); d.format(\"m.format\", &[]); d.format_or(\"m.formatOr\", \"F\", &[]);",
            "    crate::pages::t_or(",
            "        tr,",
            "        \"m.tOr\",",
            "        String::new(),",
            "    );",
            "    view! { <span data-i18n=\"m.attr\" data-i18n-tip=\"m.tip\"></span> }",
            "    UiText::key(\"m.uiKey\"); UiText::with_vars(\"m.uiVars\", []);",
            "    json.get(\"lang\"); // tr.get(\"m.comment\")",
            "}",
            "#[cfg(test)]",
            "mod tests { fn t(tr: Tr) { tr.get(\"m.test\"); } }",
        ]
        .join("\n");
        scan.scan_rust("crates/hm-ui/src/x.rs", &ui);
        scan.scan_rust(
            "crates/hm-memory/src/runner.rs",
            "fn f(p: &P, host: &H) { p.get(\"Blizzard.T5.Services\"); host.text(\"m.host\", \"F\"); \
             UiText::key(\"m.core\"); }",
        );
        let missing: Vec<(&str, &str)> = scan
            .missing_static
            .iter()
            .map(|(file, key)| (file.as_str(), key.as_str()))
            .collect();
        let ui = "crates/hm-ui/src/x.rs";
        let host = "crates/hm-memory/src/runner.rs";
        assert_eq!(
            missing,
            [
                (ui, "m.uiKey"),
                (ui, "m.uiVars"),
                (ui, "m.get"),
                (ui, "m.getOr"),
                (ui, "m.fmt"),
                (ui, "m.textOr"),
                (ui, "m.format"),
                (ui, "m.formatOr"),
                (ui, "m.tOr"),
                (ui, "m.attr"),
                (ui, "m.tip"),
                (host, "m.host"),
                (host, "m.core"),
            ]
        );
    }

    /// data-i18n 专属属性不限制带点形状；普通无点字符串、注释及测试块仍不纳入生产缺词。
    #[test]
    fn data_i18n_attributes_keep_nonempty_literal_keys_without_dots() {
        let zh_keys = vec!["known".to_owned()];
        let locale_keys = zh_keys.iter().cloned().collect();
        let mut scan = scan_for(&locale_keys, &zh_keys);
        scan.scan_rust("crates/hm-ui/src/x.rs", r#"
            fn render() {
                let ordinary = "ordinarystring";
                json.get("ordinarykey");
                view! { <span data-i18n="missingkey" data-i18n-tip="missing.tip"
                    data-i18n-aria = "missingaria" data-i18n-placeholder="known" data-i18n-empty=""></span> }
                // <span data-i18n="commentkey"></span>
            }
            #[cfg(test)] mod tests { fn f() { view! { <span data-i18n="testkey"></span> } } }
        "#);
        let keys: Vec<&str> = scan
            .missing_static
            .iter()
            .map(|(_, k)| k.as_str())
            .collect();
        assert_eq!(keys, ["missingkey", "missing.tip", "missingaria"]);
    }

    /// 生产与测试都不引用的键进门禁，排在其余问题之后。
    #[test]
    fn unused_keys_are_gate_problems() {
        let report = Report {
            total_keys: 3,
            placeholder_mismatch: Vec::new(),
            only_zh: vec!["a.zhOnly".to_string()],
            only_en: Vec::new(),
            missing_static: Vec::new(),
            unregistered_dynamic: Vec::new(),
            invalid_families: Vec::new(),
            fullwidth_punct: Vec::new(),
            families: Vec::new(),
            used_production: vec![("a.used".to_string(), vec!["crates/x.rs".to_string()])],
            test_only: Vec::new(),
            unused: vec!["a.orphan".to_string()],
        };
        assert_eq!(
            gate_problems(&report),
            ["en-US 缺键 a.zhOnly", "未引用键 a.orphan"]
        );
        let text = render_report(&report);
        assert!(text.contains("门禁问题 2"), "{text}");
        assert!(text.contains("  ✖ 未引用键 a.orphan"), "{text}");
    }

    /// 两种语言同键的占位符集合对拍。
    #[test]
    fn placeholder_sets_are_compared() {
        let zh: Value = serde_json::from_str(r#"{"a":"{n} 张","b":"{w}-{l}","c":"无"}"#).unwrap();
        let en: Value =
            serde_json::from_str(r#"{"a":"{n} cards","b":"{w} wins","c":"none"}"#).unwrap();
        assert_eq!(
            placeholder_mismatches(zh.as_object().unwrap(), en.as_object().unwrap()),
            ["b：zh {l,w} ≠ en {w}"]
        );
    }

    /// 值域对拍——漏译与孤儿都报，复数变体按基键算。
    #[test]
    fn family_domain_checks() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            family_domain_problems(
                "skin.issue.",
                &s(&["a", "b"]),
                &s(&["skin.issue.a", "skin.issue.a.one", "skin.issue.z"])
            ),
            [
                "skin.issue.: 值域里的 b 没有文案键",
                "skin.issue.: skin.issue.z 不在值域里（孤儿）"
            ]
        );
        assert_eq!(
            family_domain_problems("rank.", &[], &[]),
            ["rank.: 值域读不出来（登记的 domain 读法失效）"]
        );
    }

    /// `_tests.rs`、`tests/` 目录与登记的 test-support 文件算测试文件，生产文件不误伤（只扫 `.rs`）。
    #[test]
    fn test_file_rules() {
        for f in [
            "crates/hm-app/src/stores_lock_tests.rs",
            "crates/hm-app/src/wiring_tests.rs",
            "crates/hm-data/src/matches/store_archetype_tests.rs",
            "crates/hm-core/src/test_support.rs",
            "crates/hm-app/tests/wiring.rs",
            "crates/test/crates/hm-app/src/x.rs",
        ] {
            assert!(is_test_file(f), "{f}");
        }
        assert!(!is_test_file("crates/hm-app/src/stores.rs"));
        assert!(!is_test_file("crates/hm-core/src/markers.rs"));
    }

    /// 每族都有 Rust 证据（hm-ui 为主）且在盘上；证据只认 Rust 源码（`.rs`）。
    #[test]
    fn every_family_has_rust_evidence_on_disk() {
        let root = util::repo_root().unwrap();
        for family in FAMILIES {
            let rust: Vec<&str> = rust_sources(family).collect();
            assert!(!rust.is_empty(), "{} 没有 Rust 证据", family.prefix);
            assert!(
                rust.iter().any(|s| root.join(s).is_file()),
                "{} 的 Rust 证据都不在：{}",
                family.prefix,
                rust.join(" / ")
            );
            assert!(
                family.sources.iter().all(|s| s.ends_with(".rs")),
                "{} 的证据里还有非 Rust 文件：{}",
                family.prefix,
                family.sources.join(" / ")
            );
        }
    }

    /// 值域读 hm-contract 的 serde 枚举。
    #[test]
    fn domains_read_rust_enums() {
        let root = util::repo_root().unwrap();
        assert_eq!(
            rank_tier_domain(&root).unwrap(),
            ["bronze", "silver", "gold", "platinum", "diamond"]
        );
        assert_eq!(skin_issue_domain(&root).unwrap().len(), 19);
        let markers = marker_domain(&root).unwrap();
        assert_eq!(markers.len(), 69);
        assert_eq!(markers.first().map(String::as_str), Some("TAUNT"));
    }

    /// 复数变体按基键算（值域对拍里用）。
    #[test]
    fn strip_plural_keeps_the_base_key() {
        assert_eq!(strip_plural("a.b.one"), "a.b");
        assert_eq!(strip_plural("a.bone"), "a.bone");
    }

    /// IR-G1c-05：`race.*` 值域覆盖两份随包快照里的全部可收集种族并上 `BG_TRIBE_RACES`，且两份字典无缺漏无孤儿。
    #[test]
    fn race_domain_covers_collectible_snapshot_races_and_bg_tribes() {
        let root = util::repo_root().expect("定位仓库根目录");
        let races = race_domain(&root).expect("读取快照与 BG_TRIBE_RACES 种族值域");
        assert_eq!(
            races,
            [
                "ABERRATION",
                "ALL",
                "BEAST",
                "DEMON",
                "DRAENEI",
                "DRAGON",
                "ELEMENTAL",
                "MECH",
                "MECHANICAL",
                "MURLOC",
                "NAGA",
                "PIRATE",
                "QUILBOAR",
                "TOTEM",
                "UNDEAD",
            ]
        );
        for rel in ["locales/zh-CN.json", "locales/en-US.json"] {
            let map = read_locale(&root, rel).expect("读取语言包");
            let keys: Vec<String> = sorted_keys(&map)
                .into_iter()
                .filter(|k| k.starts_with("race."))
                .collect();
            assert_eq!(
                family_domain_problems("race.", &races, &keys),
                Vec::<String>::new(),
                "{rel} 的 race.* 键应与快照可收集种族 ∪ BG_TRIBE_RACES 完全一致"
            );
        }
    }

    /// D1-10：`crates/hm-ui/src/` 生产字符串里的硬编码全角标点进门禁；注释、`#[cfg(test)]`（含串内花括号）、
    /// 测试文件、非 hm-ui crate、字符字面量、`[hm-ui]` 调试日志、`.expect`/属性原因及 `fatal.rs` 内置双语回退不误报。
    #[test]
    fn d1_10_fullwidth_punct_flags_ui_strings_and_ignores_exempt_contexts() {
        let zh_keys = vec!["fatal.stalled".to_string()];
        let locale_keys: HashSet<String> = zh_keys.iter().cloned().collect();
        let mut scan = scan_for(&locale_keys, &zh_keys);
        let ui_src = [
            "// 行注释里的全角标点：不应报警",
            "/* 块注释里的全角标点，不应报警 */",
            "#[expect(clippy::too_many_lines, reason = \"属性说明：结构要求\")]",
            "fn view_demo(x: Option<i32>) -> (&'static str, char) {",
            "    let _ = x.expect(\"内部不变式：不应为空\");",
            "    log(\"[hm-ui] 调试日志：不面向用户\");",
            "    let sep = '，';",
            "    let a = \"状态：就绪\";",
            "    let b = r#\"提示「卡池」\"#;",
            "    let _ = (a, b);",
            "    (\"ASCII, only: ok\", sep)",
            "}",
            "#[cfg(test)]",
            "mod tests {",
            "    fn t() {",
            "        let _brace_in_str = \"测试串里的 } 与全角：不该提前结束 cfg(test)\";",
            "        let _more = \"测试全角，不应报警\";",
            "    }",
            "}",
            "fn after_tests() -> &'static str { \"测试块之后，仍要扫描\" }",
        ]
        .join("\n");
        scan.scan_rust("crates/hm-ui/src/pages/demo.rs", &ui_src);
        scan.scan_rust("crates/hm-ui/src/pages/demo_tests.rs", &ui_src);
        scan.scan_rust(
            "crates/hm-core/src/demo.rs",
            "fn msg() -> &'static str { \"核心层：不受 hm-ui 门禁限制\" }",
        );
        scan.scan_rust(
            "crates/hm-ui/src/fatal.rs",
            r#"
            fn f(dict: &I18n) -> (String, &'static str) {
                let a = dict.text_or(
                    "fatal.stalled",
                    "The interface has stopped responding. 界面已停止响应，请重新载入。",
                );
                let bad = "未登记的硬编码：仍应报警";
                (a, bad)
            }
            "#,
        );
        let found = dedup_pairs(scan.fullwidth_punct);
        assert_eq!(
            found,
            [
                (
                    "crates/hm-ui/src/pages/demo.rs".to_string(),
                    "\"状态：就绪\"".to_string(),
                ),
                (
                    "crates/hm-ui/src/pages/demo.rs".to_string(),
                    "\"提示「卡池」\"".to_string(),
                ),
                (
                    "crates/hm-ui/src/pages/demo.rs".to_string(),
                    "\"测试块之后，仍要扫描\"".to_string(),
                ),
                (
                    "crates/hm-ui/src/fatal.rs".to_string(),
                    "\"未登记的硬编码：仍应报警\"".to_string(),
                ),
            ]
        );
        let report = Report {
            total_keys: 1,
            placeholder_mismatch: Vec::new(),
            only_zh: Vec::new(),
            only_en: Vec::new(),
            missing_static: Vec::new(),
            unregistered_dynamic: Vec::new(),
            invalid_families: Vec::new(),
            fullwidth_punct: found,
            families: Vec::new(),
            used_production: Vec::new(),
            test_only: Vec::new(),
            unused: Vec::new(),
        };
        let problems = gate_problems(&report);
        assert_eq!(problems.len(), 4);
        assert!(
            problems[0]
                .contains("crates/hm-ui/src/pages/demo.rs 生产字符串含硬编码全角标点（D1-10）"),
            "{problems:?}"
        );
        let json = report_json(&report);
        assert_eq!(
            json["fullwidthPunct"]
                .as_array()
                .expect("fullwidthPunct 数组")
                .len(),
            4
        );
    }
}
