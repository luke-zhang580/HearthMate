//! `scripts/i18n-audit.mjs` 的移植：i18n 使用审计。
//!   - 对拍 locales/zh-CN.json 与 en-US.json（键集与 `{占位符}` 集合）；
//!   - 扫描 src/（.ts / .html）与 crates/（.rs，含 hm-ui）中的静态引用；
//!   - 用显式登记表覆盖模板串 / enum helper / Rust `format!` 产生的动态键族（可登记值域）；
//!   - 区分生产引用、仅测试引用与真正未引用，不自动删除任何键。
//!
//! 用法：`cargo xtask i18n-audit [--json] [--check]`；`--check` 有门禁问题时退出码 1。
//!
//! JS 版用 TypeScript 编译器 API 解析 .ts；这里用 `ts_scan` 的词法扫描取同样的字面量与调用
//! （见该模块头注释）。`DYNAMIC_I18N_FAMILIES` 与 JS 版逐条相同，两边一起改。

mod ts_scan;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::util;
use ts_scan::{Callee, FirstArg, Kind};

/// Intl.PluralRules 的非 other 类别：fmtPlural(key, n) 会按类别查 `<key>.<类别>`。
const PLURAL_CATEGORIES: [&str; 5] = ["zero", "one", "two", "few", "many"];

/// TS 侧要识别的调用名（静态键 / 复数 / 动态前缀三类的并集）。
const CALL_NAMES: [&str; 8] = [
    "t",
    "fmt",
    "tOr",
    "fmtOr",
    "fmtPlural",
    "plural",
    "tEnum",
    "tEnumOr",
];

/// 整份文件都是测试代码、但靠 lib.rs 上的 `#[cfg(any(test, feature = "test-support"))]` 挡住生产
/// 构建的模块（IR-G1c-12②），只能显式登记。
const TEST_SUPPORT_GATED_FILES: [&str; 1] = ["crates/hm-core/src/test_support.rs"];

type DomainFn = fn(&Path) -> crate::Result<Vec<String>>;

/// 动态键族登记（与 JS 版 `DYNAMIC_I18N_FAMILIES` 逐条相同）。`sources` 任一存在即可；
/// `source_is_list` 只影响 `--json` 里 `source` 写成字符串还是数组。
struct Family {
    prefix: &'static str,
    sources: &'static [&'static str],
    source_is_list: bool,
    keys: Option<&'static [&'static str]>,
    domain: Option<DomainFn>,
}

const fn fam(prefix: &'static str, source: &'static [&'static str]) -> Family {
    Family {
        prefix,
        sources: source,
        source_is_list: false,
        keys: None,
        domain: None,
    }
}

const fn fam_any(prefix: &'static str, sources: &'static [&'static str]) -> Family {
    Family {
        prefix,
        sources,
        source_is_list: true,
        keys: None,
        domain: None,
    }
}

const COUNTER_SOURCES: &[&str] = &[
    "src/renderer/src/app.ts",
    "src/renderer/src/settingsCounters.ts",
];

const FAMILIES: &[Family] = &[
    fam("arena.synergy.", &["src/shared/overlay/panel.ts"]),
    Family {
        domain: Some(bg_pool_remaining_doubt_domain),
        ..fam(
            "bg.poolRemainingDoubt.",
            &["src/renderer/src/overlayBg/pool.ts"],
        )
    },
    fam("class.", &["src/renderer/src/appBuilder.ts"]),
    fam_any("counter.", COUNTER_SOURCES),
    fam("counterTip.", &["src/renderer/src/overlayHud.ts"]),
    fam("ft.", &["src/renderer/src/appDeck.ts"]),
    fam("grave.pool.", &["src/renderer/src/overlayHud.ts"]),
    fam("gt.", &["src/renderer/src/appMatches.ts"]),
    Family {
        domain: Some(marker_domain),
        ..fam("marker.", &["src/shared/cardMarkers.ts"])
    },
    fam("modal.", &["src/renderer/src/ui/modal.ts"]),
    fam("onboard.uiMode.", &["src/renderer/src/app.ts"]),
    fam(
        "overlay.unsupported.",
        &["src/renderer/src/overlayConstructed/deck.ts"],
    ),
    fam("pool.", &["src/renderer/src/overlayConstructed/opp.ts"]),
    fam("pop.pool_", &["src/renderer/src/shared/cardPop.ts"]),
    fam("quality.", &["src/renderer/src/shared/cardRow.ts"]),
    fam("race.", &["src/renderer/src/overlayBg/pool.ts"]),
    fam("result.", &["src/renderer/src/appMatches.ts"]),
    fam("scene.", &["src/shared/overlay/panel.ts"]),
    fam("school.", &["src/renderer/src/overlayHud.ts"]),
    fam("secretTrig.", &["src/renderer/src/overlayHud.ts"]),
    fam_any("settings.counter.", COUNTER_SOURCES),
    fam(
        "settings.hsPath.reject.",
        &["src/renderer/src/appSettings.ts"],
    ),
    Family {
        domain: Some(rank_tier_domain),
        ..fam("rank.", &["src/renderer/src/ui/rankText.ts"])
    },
    Family {
        keys: Some(&["skin.badExt", "skin.empty", "skin.tooBig"]),
        ..fam("skin.", &["src/renderer/src/appSettings.ts"])
    },
    Family {
        domain: Some(skin_issue_domain),
        ..fam("skin.issue.", &["src/renderer/src/appSettings.ts"])
    },
    fam("skin.preset.", &["src/renderer/src/appSettings.ts"]),
    // TS 卡组库按字面量引用；hm-ui 卡组库按 `format!("slice.{value}")` 拼（r13 起 hm-ui 计入引用来源）
    fam("slice.", &["crates/hm-ui/src/pages/decklib/model.rs"]),
    fam("status.catchup.", &["src/renderer/src/app.ts"]),
    fam("status.store.", &["src/renderer/src/app.ts"]),
    fam("tools.", &["src/renderer/src/overlay.ts"]),
];

static QUOTED_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"'([^']+)'"));
static BG_DOUBT_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r"enum BgPoolRemainingDoubt \{([\s\S]*?)\n\}"));
static RENAME_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r#"rename<ws>*=<ws>*"([^"]+)""#));
static TS_TEST_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"\.test\.[cm]?[jt]s$"));
static BLOCK_COMMENT_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"(?s)/\*.*?\*/"));
static LINE_COMMENT_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r#"(^|[^:"'\\])//[^\n]*"#));
static CFG_TEST_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"#\[cfg\(test\)\]"));
static PLACEHOLDER_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"\{([A-Za-z0-9_]+)\}"));
static HTML_KEY_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#"(?-u:\b)data-i18n(?:-placeholder|-aria|-tip)?="([^"]+)""#));
static RUST_KEY_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#""([a-zA-Z][a-zA-Z0-9_.-]*\.[a-zA-Z0-9_.-]+)""#));
static RUST_T_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#"\.t\(<ws>*"([a-zA-Z][a-zA-Z0-9_.-]*)""#));
static RUST_TEXT_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#"\.text\(<ws>*"([a-zA-Z][a-zA-Z0-9_-]*\.[a-zA-Z0-9_.-]+)""#));
static RUST_FORMAT_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r#"format!\(<ws>*"([a-zA-Z][a-zA-Z0-9_.-]*\.)\{"#));

fn group1<'h>(re: &Regex, text: &'h str) -> Vec<&'h str> {
    re.captures_iter(text)
        .filter_map(|c| c.get(1))
        .map(|m| m.as_str())
        .collect()
}

/// 从一段源码里取 `NAME = [ 'a', 'b' ] as const` 的字符串字面量（值域读法的公共部分）。
fn const_string_array(root: &Path, file: &str, name: &str) -> crate::Result<Vec<String>> {
    let text = util::read_text(&root.join(file))?;
    let re = util::js_re(&format!(r"{name}<ws>*=<ws>*\[([\s\S]*?)\]"));
    let Some(body) = re.captures(&text).and_then(|c| c.get(1)) else {
        return Ok(Vec::new());
    };
    Ok(group1(&QUOTED_RE, body.as_str())
        .into_iter()
        .map(String::from)
        .collect())
}

/// rank.<tier>：shared/matches.RANK_TIERS
fn rank_tier_domain(root: &Path) -> crate::Result<Vec<String>> {
    const_string_array(root, "src/shared/matches.ts", "RANK_TIERS")
}

/// skin.issue.<code>：shared/skin.SKIN_ISSUE_CODES
fn skin_issue_domain(root: &Path) -> crate::Result<Vec<String>> {
    const_string_array(root, "src/shared/skin.ts", "SKIN_ISSUE_CODES")
}

/// marker.<mechanic>：shared/cardMarkers.TRACKED_MECHANICS（IR-G1c-12）
fn marker_domain(root: &Path) -> crate::Result<Vec<String>> {
    const_string_array(root, "src/shared/cardMarkers.ts", "TRACKED_MECHANICS")
}

/// bg.poolRemainingDoubt.<v>：hm-contract 里 `enum BgPoolRemainingDoubt` 的 serde rename 值域。
fn bg_pool_remaining_doubt_domain(root: &Path) -> crate::Result<Vec<String>> {
    let text = util::read_text(&root.join("crates/hm-contract/src/types.rs"))?;
    let body = BG_DOUBT_RE
        .captures(&text)
        .and_then(|c| c.get(1))
        .map_or("", |m| m.as_str());
    Ok(group1(&RENAME_RE, body)
        .into_iter()
        .map(String::from)
        .collect())
}

/// 整份文件都算测试代码的路径（相对仓库根，`/` 分隔）。
fn is_test_file(rel: &str) -> bool {
    rel.starts_with("test/")
        || rel.starts_with("tests/")
        || rel.contains("/test/")
        || rel.contains("/tests/")
        || TS_TEST_RE.is_match(rel)
        || rel.starts_with("crates/hm-golden/")
        || TEST_SUPPORT_GATED_FILES.contains(&rel)
        || rel.ends_with("_tests.rs")
}

/// `#[cfg(test)]` 之后的条目终点：第一个 `{` 的配对 `}`，或深度 0 的 `;`。
fn skip_cfg_item(b: &[u8], from: usize) -> usize {
    let mut depth = 0i64;
    let mut j = from;
    while j < b.len() {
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

/// Rust 源码里只保留生产部分（C2-18）：去掉注释，去掉 `#[cfg(test)]` 标注的条目。
fn rust_production_text(text: &str) -> String {
    let no_block = BLOCK_COMMENT_RE.replace_all(text, " ");
    let no_comments = LINE_COMMENT_RE.replace_all(&no_block, "${1}");
    let src: &str = &no_comments;
    let mut out = String::new();
    let mut i = 0;
    while i < src.len() {
        let Some(m) = CFG_TEST_RE.find_at(src, i) else {
            break;
        };
        out.push_str(&src[i..m.start()]);
        i = skip_cfg_item(src.as_bytes(), m.end()) + 1;
    }
    if i < src.len() {
        out.push_str(&src[i..]);
    }
    out
}

fn placeholder_names(v: &Value) -> String {
    let text = util::js_value_string(v);
    let mut names: Vec<&str> = group1(&PLACEHOLDER_RE, &text);
    names.sort_by(|a, b| util::cmp_utf16(a, b));
    names.join(",")
}

/// 占位符对拍（C2-18）：同一键两种语言的 `{name}` 集合必须一致。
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

/// 值域对拍（C2-18）：domain 里的值都要有键；族里的键（去掉复数后缀）都要在 domain 里。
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

    fn scan_ts(&mut self, rel: &str, text: &str) {
        let toks = ts_scan::tokenize(text);
        for t in &toks {
            if matches!(t.kind, Kind::Str | Kind::Template) && self.locale_keys.contains(&t.text) {
                self.add_use(&t.text, rel);
            }
        }
        for call in ts_scan::find_calls(&toks, &CALL_NAMES) {
            if let FirstArg::Literal(key) = &call.first {
                self.ts_literal_call(rel, &call.name, call.callee, key);
            }
            // 空前缀（`t(`${x}`)`）在 JS 里是假值，不算候选
            let prefix = dynamic_prefix(&call.name, &call.first)
                .filter(|p| !p.is_empty() && self.has_zh_prefix(p));
            if let Some(prefix) = prefix {
                self.dynamic.push((rel.to_string(), prefix));
            }
        }
    }

    /// 第一个实参是字面量的调用：复数变体键的隐式引用（fmtPlural / plural）与缺键核对（静态调用）。
    fn ts_literal_call(&mut self, rel: &str, name: &str, callee: Callee, key: &str) {
        if matches!(name, "fmtPlural" | "plural") {
            for cat in PLURAL_CATEGORIES {
                let variant = format!("{key}.{cat}");
                if self.locale_keys.contains(&variant) {
                    self.add_use(&variant, rel);
                }
            }
        }
        let static_name = matches!(name, "t" | "fmt" | "tOr" | "fmtOr" | "fmtPlural" | "plural");
        if static_name
            && callee != Callee::Member
            && key.contains('.')
            && !is_test_file(rel)
            && !self.locale_keys.contains(key)
        {
            self.missing_static.push((rel.to_string(), key.to_string()));
        }
    }

    fn scan_html(&mut self, rel: &str, text: &str) {
        for key in group1(&HTML_KEY_RE, text) {
            if self.locale_keys.contains(key) {
                self.add_use(key, rel);
            } else {
                self.missing_static.push((rel.to_string(), key.to_string()));
            }
        }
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
        // integrations 的 host.text("…") 也取文案；设置取值同名方法的键不带点，只核对带点的
        for re in [&*RUST_T_RE, &*RUST_TEXT_RE] {
            for key in group1(re, &prod) {
                if !test && !self.locale_keys.contains(key) {
                    self.missing_static.push((rel.to_string(), key.to_string()));
                }
            }
        }
        for prefix in group1(&RUST_FORMAT_RE, text) {
            if self.has_zh_prefix(prefix) {
                self.dynamic.push((rel.to_string(), prefix.to_string()));
            }
        }
    }
}

/// `t` / `fmt` / `tOr` / `fmtOr` 的模板头，或 `tEnum` / `tEnumOr` 的字面量 + `.`。
fn dynamic_prefix(name: &str, first: &FirstArg) -> Option<String> {
    match (name, first) {
        ("t" | "fmt" | "tOr" | "fmtOr", FirstArg::Template(head)) => Some(head.clone()),
        ("tEnum" | "tEnumOr", FirstArg::Literal(text)) => Some(format!("{text}.")),
        _ => None,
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

fn source_files(root: &Path) -> crate::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    walk(&root.join("src"), &[".ts", ".html"], &mut files)?;
    let mut rust = Vec::new();
    walk(&root.join("crates"), &[".rs"], &mut rust)?;
    // hm-ui 自 r13 主窗切到 WASM 起是出货代码，算引用来源（R7-X3 时它还是不进构建的 PoC，曾整目录排除）
    files.extend(rust);
    Ok(files)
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
            // 子族（skin.issue. 挂在 skin. 之下）的键不算父族的
            invalid.extend(family_domain_problems(family.prefix, &domain(root)?, &keys));
        }
        let source = if family.source_is_list {
            json!(family.sources)
        } else {
            json!(family.sources.first().copied().unwrap_or(""))
        };
        reports.push(FamilyReport {
            prefix: family.prefix,
            source,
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
    };
    for file in source_files(root)? {
        let rel = util::rel_slash(root, &file);
        let text = util::read_text(&file)?;
        if rel.ends_with(".ts") {
            scan.scan_ts(&rel, &text);
        } else if rel.ends_with(".html") {
            scan.scan_html(&rel, &text);
        } else {
            scan.scan_rust(&rel, &text);
        }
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
        families,
        used_production,
        test_only,
        unused,
    })
}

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
        r.placeholder_mismatch
            .iter()
            .map(|item| format!("占位符不一致 {item}")),
    );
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

/// `--json`：与 JS 版 `JSON.stringify(report, null, 2)` 同字段、同顺序。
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

    /// r13-xtask ③：复数类别、显式登记的测试文件、动态键族登记表与 JS 版逐条相同（前缀、证据文件、
    /// 证据是否写成候选列表、收窄的键、是否有值域读法；值域读法本身各有用例）。
    #[test]
    fn constants_match_js() {
        use crate::js_consts;
        let js = js_consts::script("i18n-audit.mjs");
        assert_eq!(
            js_consts::string_list(&js, "PLURAL_CATEGORIES"),
            PLURAL_CATEGORIES
        );
        assert_eq!(
            js_consts::string_list(&js, "TEST_SUPPORT_GATED_FILES"),
            TEST_SUPPORT_GATED_FILES
        );
        let objects = js_consts::object_list(&js, "DYNAMIC_I18N_FAMILIES");
        assert_eq!(objects.len(), FAMILIES.len(), "族的条数");
        for (object, fam) in objects.iter().zip(FAMILIES) {
            let prefix = js_consts::field_string(object, "prefix");
            assert_eq!(prefix.as_deref(), Some(fam.prefix), "{object}");
            let (sources, is_list) = match js_consts::field_list(object, "source") {
                Some(list) => (list, true),
                None => (
                    js_consts::field_string(object, "source")
                        .into_iter()
                        .collect(),
                    false,
                ),
            };
            assert_eq!(sources, fam.sources, "{} 的 source", fam.prefix);
            assert_eq!(is_list, fam.source_is_list, "{} 的 source 形状", fam.prefix);
            assert_eq!(
                js_consts::field_list(object, "keys"),
                fam.keys
                    .map(|keys| keys.iter().map(|k| (*k).to_string()).collect::<Vec<_>>()),
                "{} 的 keys",
                fam.prefix
            );
            assert_eq!(
                object.contains("domain:"),
                fam.domain.is_some(),
                "{} 的 domain",
                fam.prefix
            );
        }
    }

    /// 平移 `src/test/i18nAudit.test.ts` ①：Rust 的注释与 #[cfg(test)] 条目从生产文本里剥掉。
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

    /// ⑥：两种语言同键的占位符集合对拍。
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

    /// ④：值域对拍——漏译与孤儿都报，复数变体按基键算。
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

    /// IR-G1c-12：`_tests.rs` 与登记的 test-support 文件算测试文件，生产文件不误伤。
    #[test]
    fn test_file_rules() {
        for f in [
            "crates/hm-app/src/stores_lock_tests.rs",
            "crates/hm-app/src/wiring_tests.rs",
            "crates/hm-data/src/matches/store_archetype_tests.rs",
            "crates/hm-core/src/test_support.rs",
            "src/test/i18nAudit.test.ts",
            "crates/test/crates/hm-app/src/x.rs",
        ] {
            assert!(is_test_file(f), "{f}");
        }
        assert!(!is_test_file("crates/hm-app/src/stores.rs"));
        assert!(!is_test_file("crates/hm-core/src/markers.rs"));
    }

    #[test]
    fn dynamic_prefixes() {
        assert_eq!(
            dynamic_prefix("t", &FirstArg::Template("gt.".into())).as_deref(),
            Some("gt.")
        );
        assert_eq!(
            dynamic_prefix("tEnum", &FirstArg::Literal("class".into())).as_deref(),
            Some("class.")
        );
        assert_eq!(
            dynamic_prefix("plural", &FirstArg::Template("x.".into())),
            None
        );
        assert_eq!(strip_plural("a.b.one"), "a.b");
        assert_eq!(strip_plural("a.bone"), "a.bone");
    }
}
