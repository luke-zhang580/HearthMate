//! `cargo xtask golden-diff`：金标 bless 之后的逐路径 diff 核对
//! 与逐提交审计。
//!
//! 每份变动文件的「之前」与「之后」都解析成 JSON 逐路径求差，再拿允许清单卡一遍。规则写成
//! `[kinds:][=]path`：`kinds` 是 `added` / `removed` / `changed` / `reordered` 的 `+` 分隔子集（缺省
//! `added`），`path` 里 `[*]` 匹配任意数组下标，默认命中该路径本身及其整棵子树；在 `path` 前加 `=`
//! （如 `changed:=deck`）表示**精确节点匹配**，只命中路径本身、不放行其任何子键或下标子树；`reordered`
//! 只放行「`path` 精确指向的数组只换了顺序、元素多重集合不变」（见 [`reordered_paths`]）。审计模式下每个改了
//! `fixtures/golden/**` 的提交用**该提交自己的** `BLESS.allow` 核对**该提交自己的**改动。
//!
//! 用法：
//! ```text
//!   cargo xtask golden-diff                          # 不带路径：任何变动都不放行
//!   cargo xtask golden-diff opp.hand deck.cards      # 自定义允许路径（可多个）
//!   cargo xtask golden-diff 'changed:=deck'          # 只放行 deck 自身，不放行 deck.* 子树
//!   cargo xtask golden-diff --base <ref>             # 与别的基线比（默认 HEAD）
//!   cargo xtask golden-diff 'reordered:secrets.candidates'   # 奥秘候选只换序（元素集合不变）
//!   cargo xtask golden-diff --dir fixtures/golden/deckstring 'changed:vectors[*].reencoded'
//!   cargo xtask golden-diff --audit --base <ref>     # <ref>..HEAD 逐提交审计 + 工作区
//!   cargo xtask golden-diff --audit --pr-base <sha> --push-before <sha> --branch <name>   # CI
//!   cargo xtask golden-diff --audit --full           # 全部历史
//! ```
//!
//! 退出码：0 = 全部变动都在允许范围内（审计模式下「无变动」也是 0）；1 = 有越界变动（逐条打印路径）。
//!
//! 「新口径分界」取 `scripts/golden-diff-check.mjs` 源码里最早引入标记串的
//! 提交（`git log -S`）：分界是历史事实，与执行审计的是哪一版实现无关；该脚本已删除，按 git 历史照查
//! （见 `MARKER_SCRIPT`）。

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::Path;
use std::process::ExitCode;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use crate::util::{self, CmdError};

const TAG: &str = "[golden-diff-check]";
const GOLDEN_ROOT: &str = "fixtures/golden";
const POWER_DIR: &str = "fixtures/golden/power";
/// 审计模式读的允许清单（相对仓库根）。
const BLESS_ALLOW_FILE: &str = "fixtures/golden/BLESS.allow";
/// 越界提交的豁免清单：一行 `<完整提交号> <理由>`，读被审 head 那一侧的版本。
const AUDIT_WAIVE_FILE: &str = "fixtures/golden/AUDIT.waive";
const README_FILE: &str = "fixtures/golden/README.md";
/// 新口径分界标记所在的源码（`git log -S <标记> -- <它>`）。该脚本已删除，按历史照查：删除提交也会命中
/// `-S`，但取的是最早一条（引入标记的提交），不受影响。
const MARKER_SCRIPT: &str = "scripts/golden-diff-check.mjs";
/// raw 不再放行「修改」过的可比对 JSON，只对引入它之后的提交生效。
const RAW_STRICT_MARKER: &str = "IR-G-01:raw-strict-since";
/// 数组长度变化逐下标求差 + 空路径规则判语法错误，只对引入它之后的提交生效。
const DIFF_STRICT_MARKER: &str = "IR2-B-08:diff-strict-since";

/// git 调钩子时导出的仓库位置变量：带着它们跑 git，cwd 就不起作用了，一律去掉。
pub(crate) const GIT_LOCATION_ENV: [&str; 8] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
];

static INDEX_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"\[[0-9]+\]"));
static WAIVE_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r"^([0-9a-f]{40}|[0-9a-f]{64})<ws>+(<nws><dot>*)$"));

/// 不算「金标变动」的文件：允许清单、豁免清单本身与说明文档。
fn is_exempt(path: &str) -> bool {
    path == BLESS_ALLOW_FILE || path == AUDIT_WAIVE_FILE || path == README_FILE
}

// ── git ─────────────────────────────────────────────────────────────────────────

fn git(cwd: &Path, args: &[&str]) -> Result<String, CmdError> {
    util::run_capture("git", args, cwd, None, &GIT_LOCATION_ENV)
}

fn try_git(cwd: &Path, args: &[&str]) -> Option<String> {
    git(cwd, args).ok()
}

/// `<rev>:<rel>` 的内容；rev 为 None 表示工作区。不存在返回 None。
fn read_at(cwd: &Path, rev: Option<&str>, rel: &str) -> crate::Result<Option<String>> {
    match rev {
        None => {
            let full = cwd.join(rel);
            if full.exists() {
                Ok(Some(util::read_text(&full)?))
            } else {
                Ok(None)
            }
        }
        Some(rev) => {
            let spec = format!("{rev}:{rel}");
            Ok(try_git(cwd, &["show", spec.as_str()]))
        }
    }
}

// ── 逐路径求差与规则 ──────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    kind: &'static str,
    path: String,
    detail: Option<String>,
}

impl Entry {
    fn new(kind: &'static str, path: String) -> Self {
        Entry {
            kind,
            path,
            detail: None,
        }
    }
}

/// 两个非容器值（或容器与非容器）按 `JSON.stringify` 是否相同：数字按 f64 比（`0` 与 `-0` 相同）。
fn primitive_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => x.partial_cmp(&y) == Some(Ordering::Equal),
            _ => false,
        },
        (Value::String(x), Value::String(y)) => x == y,
        _ => false,
    }
}

/// 逐路径求差，kind ∈ added / removed / changed。
///
/// 数组长度变了（`elementwise`）：公共前缀逐下标照常比，多出来的下标记 added、少掉的记
/// removed。`elementwise: false` 是旧口径（只给该口径生效之前的历史提交用）：长度一变就在数组自身
/// 路径上记一条 changed、长度写进 detail。对象键序同 `Object.keys`（数组下标形式的键在前）。
fn diff_paths(a: &Value, b: &Value, prefix: &str, out: &mut Vec<Entry>, elementwise: bool) {
    match (a, b) {
        (Value::Object(ma), Value::Object(mb)) => diff_objects(ma, mb, prefix, out, elementwise),
        (Value::Array(xa), Value::Array(xb)) => diff_arrays(xa, xb, prefix, out, elementwise),
        _ => {
            if !primitive_eq(a, b) {
                out.push(Entry::new("changed", prefix.to_string()));
            }
        }
    }
}

fn diff_arrays(xa: &[Value], xb: &[Value], prefix: &str, out: &mut Vec<Entry>, elementwise: bool) {
    if xa.len() != xb.len() && !elementwise {
        out.push(Entry {
            kind: "changed",
            path: prefix.to_string(),
            detail: Some(format!("长度 {}→{}", xa.len(), xb.len())),
        });
        return;
    }
    for (i, (x, y)) in xa.iter().zip(xb).enumerate() {
        diff_paths(x, y, &format!("{prefix}[{i}]"), out, elementwise);
    }
    let common = xa.len().min(xb.len());
    for i in common..xb.len() {
        out.push(Entry::new("added", format!("{prefix}[{i}]")));
    }
    for i in common..xa.len() {
        out.push(Entry::new("removed", format!("{prefix}[{i}]")));
    }
}

fn diff_objects(
    ma: &Map<String, Value>,
    mb: &Map<String, Value>,
    prefix: &str,
    out: &mut Vec<Entry>,
    elementwise: bool,
) {
    let mut keys = util::js_object_keys(ma);
    keys.extend(
        util::js_object_keys(mb)
            .into_iter()
            .filter(|k| !ma.contains_key(*k)),
    );
    for k in keys {
        let p = if prefix.is_empty() {
            k.to_string()
        } else {
            format!("{prefix}.{k}")
        };
        match (ma.get(k), mb.get(k)) {
            (None, _) => out.push(Entry::new("added", p)),
            (Some(_), None) => out.push(Entry::new("removed", p)),
            (Some(x), Some(y)) => diff_paths(x, y, &p, out, elementwise),
        }
    }
}

/// 规则里认的变动种类。`reordered` 不是 diff 产出的 kind，
/// 而是「整个数组只换了顺序」的放行开关，见 [`reordered_paths`]。
const KINDS: [&str; 4] = ["added", "removed", "changed", "reordered"];

fn is_kind(k: &str) -> bool {
    KINDS.contains(&k)
}

/// `[kinds:][=]path` → `(kinds, exact_only, pattern)`
///（kinds 缺省 `added`；冒号前不全是合法 kind 时整串当路径；`=` 前缀表示仅匹配节点自身、不放行子树）。
fn split_rule(text: &str) -> (Vec<String>, bool, &str) {
    let (kinds, raw) = if let Some(colon) = text.find(':').filter(|&c| c > 0) {
        let parts: Vec<&str> = text[..colon].split('+').collect();
        if parts.iter().all(|k| is_kind(k)) {
            (
                parts.into_iter().map(String::from).collect(),
                &text[colon + 1..],
            )
        } else {
            (vec!["added".to_string()], text)
        }
    } else {
        (vec!["added".to_string()], text)
    };
    match raw.strip_prefix('=') {
        Some(rest) => (kinds, true, rest),
        None => (kinds, false, raw),
    }
}

struct Rule {
    kinds: Vec<String>,
    text: String,
    /// 命中路径本身（带 `=` 前缀时）或路径本身及其整棵子树（默认）。
    re: Regex,
    /// 只命中路径本身（`reordered` 与 `=` 规则共用）。
    exact: Regex,
}

/// 把一条 `[kinds:][=]path` 规则编译成正则：`[*]` → `\[\d+\]`，其余字符全部转义；默认 `re` 的尾部允许
/// `.子键` 或 `[下标]…`，即命中整棵子树；带 `=` 前缀时 `re` 退化为只匹配路径本身的精确正则。
fn compile_rule(text: &str) -> crate::Result<Rule> {
    let (kinds, exact_only, pattern) = split_rule(text);
    let body = pattern
        .split("[*]")
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join(r"\[[0-9]+\]");
    let exact = Regex::new(&format!("^{body}$"))?;
    let re = if exact_only {
        exact.clone()
    } else {
        Regex::new(&format!(
            r"^{body}(?:\.{dot}+|\[[0-9]+\]{dot}*)?$",
            dot = util::JS_DOT
        ))?
    };
    Ok(Rule {
        kinds,
        text: text.to_string(),
        re,
        exact,
    })
}

/// 允许：某条规则同时命中这次变动的 kind 与路径。
fn is_allowed(rules: &[Rule], entry: &Entry) -> bool {
    rules
        .iter()
        .any(|r| r.kinds.iter().any(|k| k.as_str() == entry.kind) && r.re.is_match(&entry.path))
}

/// 变动落在 [`reordered_paths`] 认定只换了序的某个数组的下标子树里。
fn in_reordered(reordered: &[String], path: &str) -> bool {
    reordered.iter().any(|p| {
        path.strip_prefix(p.as_str())
            .is_some_and(|rest| rest.starts_with('['))
    })
}

/// 两个 JSON 值相同：与 [`diff_paths`] 同口径（对象键序无关、`0` 与 `-0` 相同）。
fn same_json(a: &Value, b: &Value) -> bool {
    let mut out = Vec::new();
    diff_paths(a, b, "", &mut out, true);
    out.is_empty()
}

/// `b` 是 `a` 的一个**非恒等**重排：长度相同、元素的多重集合相同（逐元素按 [`same_json`] 判等，
/// 贪心配对——判等是等价关系，贪心即正确），且至少一个下标上的元素不同。
fn is_reordering(a: &[Value], b: &[Value]) -> bool {
    if a.len() != b.len() || a.iter().zip(b).all(|(x, y)| same_json(x, y)) {
        return false;
    }
    let mut used = vec![false; b.len()];
    for x in a {
        let Some(j) = (0..b.len()).find(|&k| !used[k] && same_json(x, &b[k])) else {
            return false;
        };
        used[j] = true;
    }
    true
}

/// `reordered:` 规则命中的数组路径：同时遍历改前 /
/// 改后（对象只走两边都有的键、按改前一侧的 `Object.keys` 序；数组只走公共下标），两边都是数组、
/// 路径精确命中某条 `reordered` 规则且 [`is_reordering`] 成立的记下、不再往下走。元素内容有任何变化
/// 都不算重排，那些变动照常交给别的规则判。
fn reordered_paths(before: &Value, after: &Value, rules: &[Rule]) -> Vec<String> {
    let exact: Vec<&Regex> = rules
        .iter()
        .filter(|r| r.kinds.iter().any(|k| k == "reordered"))
        .map(|r| &r.exact)
        .collect();
    let mut out = Vec::new();
    if !exact.is_empty() {
        walk_reordered(before, after, "", &exact, &mut out);
    }
    out
}

fn walk_reordered(a: &Value, b: &Value, prefix: &str, exact: &[&Regex], out: &mut Vec<String>) {
    match (a, b) {
        (Value::Array(xa), Value::Array(xb)) => {
            if exact.iter().any(|re| re.is_match(prefix)) && is_reordering(xa, xb) {
                out.push(prefix.to_string());
                return;
            }
            for (i, (x, y)) in xa.iter().zip(xb).enumerate() {
                walk_reordered(x, y, &format!("{prefix}[{i}]"), exact, out);
            }
        }
        (Value::Object(ma), Value::Object(mb)) => {
            for k in util::js_object_keys(ma) {
                if let (Some(x), Some(y)) = (ma.get(k), mb.get(k)) {
                    let p = if prefix.is_empty() {
                        k.to_string()
                    } else {
                        format!("{prefix}.{k}")
                    };
                    walk_reordered(x, y, &p, exact, out);
                }
            }
        }
        _ => {}
    }
}

/// 打印用：`changed counters.myTribes（长度 1→0）`；根路径写作 `<根>`。
fn format_entry(e: &Entry) -> String {
    let path = if e.path.is_empty() {
        "<根>"
    } else {
        e.path.as_str()
    };
    match &e.detail {
        Some(d) => format!("{} {path}（{d}）", e.kind),
        None => format!("{} {path}", e.kind),
    }
}

/// `raw` 行的 glob（只认 `*`，不跨 `/`；`**` 跨目录）→ 正则。
fn compile_glob(glob: &str) -> crate::Result<Regex> {
    let any = format!("{}*", util::JS_DOT);
    let body = glob
        .split("**")
        .map(|part| {
            part.split('*')
                .map(regex::escape)
                .collect::<Vec<_>>()
                .join("[^/]*")
        })
        .collect::<Vec<_>>()
        .join(any.as_str());
    Ok(Regex::new(&format!("^{body}$"))?)
}

struct RawRule {
    text: String,
    re: Regex,
}

/// `BLESS.allow` 解析结果：`rules` 按子目录（出现顺序）、`raw` glob、语法错误。
#[derive(Default)]
struct Allow {
    rules: Vec<(String, Vec<String>)>,
    raw: Vec<RawRule>,
    errors: Vec<String>,
}

impl Allow {
    fn rules_for(&self, dir: &str) -> Option<&[String]> {
        self.rules
            .iter()
            .find(|(d, _)| d == dir)
            .map(|(_, r)| r.as_slice())
    }

    fn push_rule(&mut self, dir: &str, rule: &str) {
        match self.rules.iter_mut().find(|(d, _)| d == dir) {
            Some((_, list)) => list.push(rule.to_string()),
            None => self.rules.push((dir.to_string(), vec![rule.to_string()])),
        }
    }
}

/// JS `line.replace(/#.*$/, '')`：`.` 不跨行终止符、`$` 只认串尾，故去掉的是「最后一个行终止符
/// 之后的第一个 `#`」到行尾。
fn strip_comment(line: &str) -> &str {
    let tail_start = line
        .char_indices()
        .rfind(|&(_, c)| util::is_js_line_terminator(c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    match line[tail_start..].find('#') {
        Some(k) => &line[..tail_start + k],
        None => line,
    }
}

fn is_valid_dir(dir: &str) -> bool {
    !dir.is_empty()
        && dir
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// 解析 `BLESS.allow`：空行与 `#` 注释忽略；`<规则>` 作用于 `power/<case>/vm.json`；
/// `<子目录> <规则>` 作用于 `fixtures/golden/<子目录>/**` 下的 `.json`；`raw <glob>` 放行 JSON 比对
/// 管不到的文件。`strict`：路径为空的规则判语法错误。
fn parse_bless_allow(text: &str, strict: bool) -> crate::Result<Allow> {
    let mut allow = Allow::default();
    for (i, line) in util::split_crlf_lines(text).into_iter().enumerate() {
        let n = i + 1;
        let body = util::js_trim(strip_comment(line));
        if body.is_empty() {
            continue;
        }
        let parts: Vec<&str> = body
            .split(util::is_js_space)
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() > 2 {
            allow.errors.push(format!(
                "第 {n} 行：最多两段（[子目录] 规则），实际 {} 段",
                parts.len()
            ));
            continue;
        }
        if parts.len() == 2 && parts[0] == "raw" {
            allow.raw.push(RawRule {
                text: parts[1].to_string(),
                re: compile_glob(parts[1])?,
            });
            continue;
        }
        let (dir, rule) = if parts.len() == 2 {
            (parts[0], parts[1])
        } else {
            ("power", parts[0])
        };
        if !is_valid_dir(dir) {
            allow.errors.push(format!("第 {n} 行：子目录 {dir} 不合法"));
            continue;
        }
        if strict && split_rule(rule).2.is_empty() {
            allow.errors.push(format!(
                "第 {n} 行：规则 {rule} 的路径为空（会放行整份文件）；写到具体路径——数组长度变化现在逐下标记 added / removed"
            ));
            continue;
        }
        allow.push_rule(dir, rule);
    }
    Ok(allow)
}

/// 解析 `AUDIT.waive`：每行 `<完整提交号> <理由>`（40 / 64 位小写十六进制，理由非空）。
fn parse_audit_waive(text: &str) -> (HashMap<String, String>, Vec<String>) {
    let mut waived = HashMap::new();
    let mut errors = Vec::new();
    for (i, line) in util::split_crlf_lines(text).into_iter().enumerate() {
        let body = util::js_trim(line);
        if body.is_empty() || body.starts_with('#') {
            continue;
        }
        match WAIVE_RE.captures(body) {
            Some(c) => {
                let sha = c.get(1).map_or("", |m| m.as_str());
                let reason = c.get(2).map_or("", |m| m.as_str());
                waived.insert(sha.to_string(), util::js_trim(reason).to_string());
            }
            None => errors.push(format!(
                "第 {} 行：应为「<完整提交号> <理由>」，实际「{body}」",
                i + 1
            )),
        }
    }
    (waived, errors)
}

#[derive(Clone, Debug)]
struct Change {
    status: String,
    path: String,
}

#[derive(Clone, Debug)]
struct RawHit {
    status: String,
    path: String,
    glob: String,
}

/// 审计计划：一份改动按允许清单分成「逐路径比对」「raw 放行」「越界」三类。
struct Plan {
    skip: bool,
    compare: Vec<(String, Vec<String>)>,
    raw: Vec<RawHit>,
    offenders: Vec<String>,
}

fn classify_change(c: &Change, allow: &Allow, strict: bool, plan: &mut Plan) {
    let inner = c.path.get(GOLDEN_ROOT.len() + 1..).unwrap_or("");
    let dir = inner.split('/').next().unwrap_or("");
    let suffix_ok = if dir == "power" {
        inner.ends_with("/vm.json") || (strict && inner.ends_with("/records.json"))
    } else {
        inner.ends_with(".json")
    };
    let comparable = c.status != "D" && inner.contains('/') && suffix_ok;
    // strict 下，raw 不能放行「修改」过的可比对 JSON——只能放行比对管不到的文件，或新增 / 删除整份 case
    let raw_eligible = !strict || !comparable || c.status != "M";
    let hit = if raw_eligible {
        allow.raw.iter().find(|r| r.re.is_match(inner))
    } else {
        None
    };
    if let Some(hit) = hit {
        plan.raw.push(RawHit {
            status: c.status.clone(),
            path: c.path.clone(),
            glob: hit.text.clone(),
        });
        return;
    }
    if !comparable {
        plan.offenders.push(format!(
            "{}（{}）：JSON 比对管不到，需在 BLESS.allow 写 raw 行",
            c.path, c.status
        ));
        return;
    }
    if allow.rules_for(dir).is_none() {
        plan.offenders
            .push(format!("{}：BLESS.allow 没有 {dir} 的规则", c.path));
        return;
    }
    match plan.compare.iter_mut().find(|(d, _)| d == dir) {
        Some((_, files)) => files.push(c.path.clone()),
        None => plan.compare.push((dir.to_string(), vec![c.path.clone()])),
    }
}

/// 无金标变动 → skip；清单没随本次提交 → 越界；可比对文件所在子目录没有规则 → 越界。
/// `strict`：raw 不放行状态为 `M` 的可比对 JSON，`records.json` 也算可比对。
fn plan_audit(changes: &[Change], allow: &Allow, strict: bool) -> Plan {
    let golden: Vec<&Change> = changes.iter().filter(|c| !is_exempt(&c.path)).collect();
    let mut plan = Plan {
        skip: golden.is_empty(),
        compare: Vec::new(),
        raw: Vec::new(),
        offenders: Vec::new(),
    };
    if plan.skip {
        return plan;
    }
    if !changes.iter().any(|c| c.path == BLESS_ALLOW_FILE) {
        plan.offenders
            .push(format!("{BLESS_ALLOW_FILE} 未随本次金标变动一起提交"));
    }
    for e in &allow.errors {
        plan.offenders.push(format!("{BLESS_ALLOW_FILE} {e}"));
    }
    for c in golden {
        classify_change(c, allow, strict, &mut plan);
    }
    plan
}

/// 提交号的简写（打印用）：40–64 位小写十六进制取前 7 位，其余原样。
fn short(rev: &str) -> String {
    let full_sha = (40..=64).contains(&rev.len())
        && rev
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if full_sha {
        rev[..7].to_string()
    } else {
        rev.to_string()
    }
}

/// 「kind + 归一路径」的出现次数，按首次出现的顺序记（汇总按次数降序、同数保持该顺序）。
#[derive(Default)]
struct PerPath {
    order: Vec<String>,
    counts: HashMap<String, usize>,
}

impl PerPath {
    fn bump(&mut self, key: String) {
        match self.counts.get_mut(&key) {
            Some(n) => *n += 1,
            None => {
                self.counts.insert(key.clone(), 1);
                self.order.push(key);
            }
        }
    }

    fn sorted(&self) -> Vec<(&str, usize)> {
        let mut v: Vec<(&str, usize)> = self
            .order
            .iter()
            .map(|k| (k.as_str(), self.counts.get(k).copied().unwrap_or(0)))
            .collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        v
    }
}

fn per_path_key(e: &Entry) -> String {
    let normalized: String = INDEX_RE.replace_all(&e.path, "[*]").into_owned();
    let path = if normalized.is_empty() {
        "<根>"
    } else {
        normalized.as_str()
    };
    let suffix = if e.detail.is_some() {
        "（长度变化）"
    } else {
        ""
    };
    format!("{} {path}{suffix}", e.kind)
}

fn bad_report(rel: &str, bad: &[&Entry]) -> String {
    let mut lines = vec![format!("{rel}：{} 处越界变动", bad.len())];
    for e in bad.iter().take(10) {
        lines.push(format!("    {}", format_entry(e)));
    }
    if bad.len() > 10 {
        lines.push(format!("    …另有 {} 处", bad.len() - 10));
    }
    lines.join("\n")
}

/// 「之前」已读出的文本 + 读「之后」并解析成一对 JSON；任一步失败返回原因（进越界说明）。
fn parse_pair(
    cwd: &Path,
    before_text: &str,
    to: Option<&str>,
    rel: &str,
) -> Result<(Value, Value), String> {
    let before: Value = serde_json::from_str(before_text).map_err(|e| e.to_string())?;
    let after_text = read_at(cwd, to, rel).map_err(|e| e.to_string())?;
    let after: Value =
        serde_json::from_str(after_text.as_deref().unwrap_or("null")).map_err(|e| e.to_string())?;
    Ok((before, after))
}

/// 逐文件比对：from 版本 vs to 版本（to 为 None = 工作区），返回越界说明（空 = 全部放行）。
fn check_files(
    cwd: &Path,
    from: &str,
    to: Option<&str>,
    files: &[String],
    rules: &[Rule],
    per_path: &mut PerPath,
    elementwise: bool,
) -> crate::Result<Vec<String>> {
    let mut offenders = Vec::new();
    for rel in files {
        let Some(before_text) = read_at(cwd, Some(from), rel)? else {
            offenders.push(format!(
                "{rel}：{} 里没有这个文件（金标不该新增 case；确要新增在清单写 raw 行）",
                short(from)
            ));
            continue;
        };
        let (before, after) = match parse_pair(cwd, &before_text, to, rel) {
            Ok(pair) => pair,
            Err(msg) => {
                offenders.push(format!("{rel}：不是合法 JSON（{msg}）"));
                continue;
            }
        };
        let mut entries = Vec::new();
        diff_paths(&before, &after, "", &mut entries, elementwise);
        let reordered = reordered_paths(&before, &after, rules);
        let bad: Vec<&Entry> = entries
            .iter()
            .filter(|e| !is_allowed(rules, e) && !in_reordered(&reordered, &e.path))
            .collect();
        for e in &entries {
            per_path.bump(per_path_key(e));
        }
        // `reordered` 规则命中的数组另记一条，排在本文件逐路径变动之后
        for p in &reordered {
            per_path.bump(per_path_key(&Entry::new("reordered", p.clone())));
        }
        if !bad.is_empty() {
            offenders.push(bad_report(rel, &bad));
        }
    }
    Ok(offenders)
}

fn summary_lines(label: &str, rules: &[Rule], per_path: &PerPath) -> Vec<String> {
    let rule_text = rules
        .iter()
        .map(|r| {
            let path = r
                .text
                .find(':')
                .map_or(r.text.as_str(), |i| &r.text[i + 1..]);
            format!("{} @ {path}", r.kinds.join("+"))
        })
        .collect::<Vec<_>>()
        .join(" / ");
    let mut lines = vec![format!("{label} 允许规则：{rule_text}")];
    let summary = per_path.sorted();
    for (key, n) in summary.iter().take(20) {
        lines.push(format!("    {n:>4} × {key}"));
    }
    if summary.len() > 20 {
        lines.push(format!("    …另有 {} 类路径", summary.len() - 20));
    }
    lines
}

/// 手工模式（bless 之后本地核对）：只看一个目录、规则来自命令行；不给规则时任何变动都算越界。
fn run_manual(base: &str, golden_dir: &str, allowed: Vec<String>) -> crate::Result<ExitCode> {
    let root = util::repo_root()?;
    // power 目录只比 vm.json（events / meta 不是 bless 产物）；其它目录比全部 .json
    let suffix = if golden_dir == POWER_DIR {
        "/vm.json"
    } else {
        ".json"
    };
    let rules = allowed
        .iter()
        .map(String::as_str)
        .map(compile_rule)
        .collect::<crate::Result<Vec<_>>>()?;
    // 工作区里相对 base 有改动的金标文件（未跟踪的新文件不在此列——金标不新增 case）
    let files: Vec<String> = git(&root, &["diff", "--name-only", base, "--", golden_dir])?
        .split('\n')
        .map(util::js_trim)
        .filter(|l| l.ends_with(suffix))
        .map(String::from)
        .collect();
    if files.is_empty() {
        println!("{TAG} {golden_dir} 相对 {base} 无变动");
        return Ok(ExitCode::SUCCESS);
    }
    let mut per_path = PerPath::default();
    let offenders = check_files(&root, base, None, &files, &rules, &mut per_path, true)?;
    for o in &offenders {
        eprintln!("{TAG} {o}");
    }
    println!("{TAG} 基线 {base}，变动文件 {} 份", files.len());
    for line in summary_lines(&format!("{TAG} {golden_dir}"), &rules, &per_path) {
        println!("{line}");
    }
    if !offenders.is_empty() {
        eprintln!("{TAG} 失败：{} 份文件有允许范围外的变动", offenders.len());
        return Ok(ExitCode::FAILURE);
    }
    println!("{TAG} 通过：全部变动都落在允许规则内");
    Ok(ExitCode::SUCCESS)
}

// ── 审计模式（逐提交） ──────────────────────────────────────────

/// `git diff --name-status --no-renames -z`（路径原样不转义）；to 为 None 时比工作区。
fn name_status(cwd: &Path, from: &str, to: Option<&str>) -> crate::Result<Vec<Change>> {
    let mut args = vec!["diff", "--name-status", "--no-renames", "-z", from];
    args.extend(to);
    args.extend(["--", GOLDEN_ROOT]);
    let text = git(cwd, &args)?;
    let parts: Vec<&str> = text.split('\0').collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < parts.len() {
        out.push(Change {
            status: parts[i]
                .chars()
                .next()
                .map(String::from)
                .unwrap_or_default(),
            path: parts[i + 1].to_string(),
        });
        i += 2;
    }
    Ok(out)
}

/// 工作区里未跟踪的金标文件（本地跑时新 case 也要被看见；CI 的检出里没有）。
fn untracked_golden(cwd: &Path) -> crate::Result<Vec<Change>> {
    let text = git(
        cwd,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            GOLDEN_ROOT,
        ],
    )?;
    Ok(text
        .split('\0')
        .filter(|f| !f.is_empty())
        .map(|f| Change {
            status: "A".to_string(),
            path: f.to_string(),
        })
        .collect())
}

/// 最早引入 BLESS.allow 的提交（head 的历史里）；从未引入返回 None。
fn manifest_intro_commit(cwd: &Path, head: &str) -> crate::Result<Option<String>> {
    let out = git(
        cwd,
        &[
            "log",
            "--format=%H",
            "--diff-filter=A",
            "--topo-order",
            head,
            "--",
            BLESS_ALLOW_FILE,
        ],
    )?;
    Ok(out.split('\n').rfind(|l| !l.is_empty()).map(String::from))
}

/// 脚本自己源码里最早引入 `marker` 的提交（`-S` pickaxe）；没有返回 None（调用方按旧口径判）。
/// 必须遍历完整历史：脚本删除后再合并时，两侧都没有该路径，默认历史简化可能跳过引入标记的分支。
fn marker_since_commit(cwd: &Path, head: &str, marker: &str) -> crate::Result<Option<String>> {
    let out = git(
        cwd,
        &[
            "log",
            "--format=%H",
            "--full-history",
            "-S",
            marker,
            "--topo-order",
            head,
            "--",
            MARKER_SCRIPT,
        ],
    )?;
    Ok(out.split('\n').rfind(|l| !l.is_empty()).map(String::from))
}

fn is_ancestor(cwd: &Path, a: &str, b: &str) -> bool {
    try_git(cwd, &["merge-base", "--is-ancestor", a, b]).is_some()
}

/// 提交时间（committer time，Unix 秒）；JS `Number(…)` 口径：空串 0、读不出 NaN。
fn commit_time(cwd: &Path, rev: &str) -> crate::Result<f64> {
    let out = git(cwd, &["show", "-s", "--format=%ct", rev])?;
    let t = util::js_trim(&out);
    Ok(if t.is_empty() {
        0.0
    } else {
        t.parse::<f64>().unwrap_or(f64::NAN)
    })
}

/// 分界提交及其提交时间。
fn since_with_time(cwd: &Path, head: &str, marker: &str) -> crate::Result<Option<(String, f64)>> {
    match marker_since_commit(cwd, head, marker)? {
        Some(sha) => {
            let time = commit_time(cwd, &sha)?;
            Ok(Some((sha, time)))
        }
        None => Ok(None),
    }
}

/// 已提交的 sha 是否按分界提交之后的新口径判：分界提交的后代，或提交时间晚于它。
fn is_strict_commit(cwd: &Path, since: Option<&(String, f64)>, sha: &str) -> crate::Result<bool> {
    let Some((since, since_time)) = since else {
        return Ok(false);
    };
    if is_ancestor(cwd, since, sha) {
        return Ok(true);
    }
    Ok(commit_time(cwd, sha)? > *since_time)
}

/// 空树：根提交没有父提交时拿它当「之前」。
fn empty_tree(cwd: &Path) -> crate::Result<String> {
    let out = util::run_capture(
        "git",
        &["hash-object", "-t", "tree", "--stdin"],
        cwd,
        Some(""),
        &GIT_LOCATION_ENV,
    )?;
    Ok(util::js_trim(&out).to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    NoGolden,
    Historical,
    Pass,
    Fail,
    MergeInherited,
    MergePass,
    MergeFail,
    Waived,
}

impl Verdict {
    fn text(self) -> &'static str {
        match self {
            Verdict::NoGolden => "无金标变动（只动了清单 / README）",
            Verdict::Historical => "清单引入之前的历史 bless，跳过",
            Verdict::Pass => "通过",
            Verdict::Fail => "越界",
            Verdict::MergeInherited => "合并：金标改动都来自父提交，由原提交审计",
            Verdict::MergePass => "合并：解决冲突产生的改动被本提交清单放行",
            Verdict::MergeFail => "合并：解决冲突产生的改动越界",
            Verdict::Waived => "越界，但已在 AUDIT.waive 登记豁免",
        }
    }
}

struct Judged {
    verdict: Verdict,
    offenders: Vec<String>,
    raw: Vec<RawHit>,
    summaries: Vec<String>,
    via: Option<String>,
}

impl Judged {
    fn bare(verdict: Verdict, offenders: Vec<String>) -> Self {
        Judged {
            verdict,
            offenders,
            raw: Vec::new(),
            summaries: Vec::new(),
            via: None,
        }
    }
}

struct Ctx {
    intro: Option<String>,
    strict_since: Option<(String, f64)>,
    diff_since: Option<(String, f64)>,
}

/// 一份改动 from → to（to 为 None = 工作区）要比对的范围。
struct Span<'a> {
    sha: Option<&'a str>,
    from: &'a str,
    to: Option<&'a str>,
}

/// 核对一份改动，清单取 to 那一侧的 BLESS.allow。verdict 取 no-golden / historical / pass / fail。
fn judge(cwd: &Path, ctx: &Ctx, span: &Span<'_>, changes: &[Change]) -> crate::Result<Judged> {
    let allow_text = read_at(cwd, span.to, BLESS_ALLOW_FILE)?;
    if allow_text.is_none() && read_at(cwd, Some(span.from), BLESS_ALLOW_FILE)?.is_some() {
        return Ok(Judged::bare(
            Verdict::Fail,
            vec![format!(
                "删除了 {BLESS_ALLOW_FILE}（清单只能覆盖重写，不能删）"
            )],
        ));
    }
    if !changes.iter().any(|c| !is_exempt(&c.path)) {
        return Ok(Judged::bare(Verdict::NoGolden, Vec::new()));
    }
    let Some(allow_text) = allow_text else {
        let historical = span.sha.is_some_and(|s| {
            ctx.intro
                .as_deref()
                .is_none_or(|intro| is_ancestor(cwd, s, intro))
        });
        if historical {
            return Ok(Judged::bare(Verdict::Historical, Vec::new()));
        }
        let intro = ctx.intro.as_deref().map_or_else(|| "?".to_string(), short);
        return Ok(Judged::bare(
            Verdict::Fail,
            vec![format!(
                "树里没有 {BLESS_ALLOW_FILE}：清单自 {intro} 引入，此后的金标改动必须同提交写清单"
            )],
        ));
    };
    // 工作区永远走严格口径；已提交的历史按是否在分界提交之后判断
    let (strict, diff_strict) = match span.sha {
        None => (true, true),
        Some(s) => (
            is_strict_commit(cwd, ctx.strict_since.as_ref(), s)?,
            is_strict_commit(cwd, ctx.diff_since.as_ref(), s)?,
        ),
    };
    let allow = parse_bless_allow(&allow_text, diff_strict)?;
    let plan = plan_audit(changes, &allow, strict);
    let mut offenders = plan.offenders;
    let mut summaries = Vec::new();
    for (dir, files) in &plan.compare {
        let rules = allow
            .rules_for(dir)
            .unwrap_or_default()
            .iter()
            .map(String::as_str)
            .map(compile_rule)
            .collect::<crate::Result<Vec<_>>>()?;
        let mut per_path = PerPath::default();
        offenders.extend(check_files(
            cwd,
            span.from,
            span.to,
            files,
            &rules,
            &mut per_path,
            diff_strict,
        )?);
        let label = format!("{GOLDEN_ROOT}/{dir}（{} 份）", files.len());
        summaries.extend(summary_lines(&label, &rules, &per_path));
    }
    Ok(Judged {
        verdict: if offenders.is_empty() {
            Verdict::Pass
        } else {
            Verdict::Fail
        },
        offenders,
        raw: plan.raw,
        summaries,
        via: None,
    })
}

/// 合并自己产生的金标改动（与每个父提交都不同的文件，按第一个父提交的顺序）。
fn merge_own_paths(per_parent: &[Vec<Change>]) -> Vec<String> {
    let mut own: Option<Vec<String>> = None;
    for list in per_parent {
        let mut paths: Vec<String> = Vec::new();
        for c in list.iter().filter(|c| !is_exempt(&c.path)) {
            if !paths.contains(&c.path) {
                paths.push(c.path.clone());
            }
        }
        own = Some(match own {
            None => paths,
            Some(prev) => prev.into_iter().filter(|p| paths.contains(p)).collect(),
        });
    }
    own.unwrap_or_default()
}

/// 合并提交：只看合并自己产生的改动；要求合并提交里的清单能放行「相对某一个父提交」的这些改动。
fn judge_merge(cwd: &Path, ctx: &Ctx, sha: &str, parents: &[String]) -> crate::Result<Judged> {
    let per_parent = parents
        .iter()
        .map(|p| name_status(cwd, p, Some(sha)))
        .collect::<crate::Result<Vec<_>>>()?;
    let own = merge_own_paths(&per_parent);
    if own.is_empty() {
        return Ok(Judged::bare(Verdict::MergeInherited, Vec::new()));
    }
    let mut attempts: Vec<(String, Judged)> = Vec::new();
    for (parent, list) in parents.iter().zip(&per_parent) {
        let changes: Vec<Change> = list
            .iter()
            .filter(|c| own.contains(&c.path) || c.path == BLESS_ALLOW_FILE)
            .cloned()
            .collect();
        let span = Span {
            sha: Some(sha),
            from: parent,
            to: Some(sha),
        };
        attempts.push((parent.clone(), judge(cwd, ctx, &span, &changes)?));
    }
    let ok = attempts
        .iter()
        .position(|(_, j)| matches!(j.verdict, Verdict::Pass | Verdict::Historical));
    if let Some(idx) = ok {
        let (parent, mut judged) = attempts.swap_remove(idx);
        if judged.verdict == Verdict::Pass {
            judged.verdict = Verdict::MergePass;
        }
        judged.via = Some(parent);
        return Ok(judged);
    }
    let mut offenders = vec![format!(
        "合并自己产生的金标改动（与每个父提交都不同）：{}",
        own.join("、")
    )];
    for (parent, judged) in &attempts {
        offenders.push(format!("相对父提交 {} 放行不了：", short(parent)));
        for o in &judged.offenders {
            offenders.push(format!("  {}", o.replace('\n', "\n  ")));
        }
    }
    Ok(Judged::bare(Verdict::MergeFail, offenders))
}

fn report(sha: Option<&str>, subject: &str, entry: &Judged) {
    let tag = match sha {
        None => "工作区（未提交）".to_string(),
        Some(s) => format!("{} {subject}", short(s)),
    };
    let via = entry
        .via
        .as_deref()
        .map(|v| format!("（相对父提交 {}）", short(v)))
        .unwrap_or_default();
    println!("  [{}{via}] {tag}", entry.verdict.text());
    for r in &entry.raw {
        println!("      raw 放行 {} {}（{}）", r.status, r.path, r.glob);
    }
    for line in &entry.summaries {
        println!("      {line}");
    }
    for o in &entry.offenders {
        println!("      越界：{}", o.replace('\n', "\n      "));
    }
}

/// 审一个提交并打印结论；返回它是否计入越界数（登记了豁免的越界不计）。
fn audit_commit(
    cwd: &Path,
    ctx: &Ctx,
    sha: &str,
    waived: &HashMap<String, String>,
) -> crate::Result<bool> {
    let parents_line = git(cwd, &["rev-list", "--parents", "-n", "1", sha])?;
    let parents: Vec<String> = util::js_trim(&parents_line)
        .split_whitespace()
        .skip(1)
        .map(String::from)
        .collect();
    let subject_line = git(cwd, &["show", "-s", "--format=%s", sha])?;
    let subject = util::js_trim(&subject_line);
    let mut judged = if parents.len() > 1 {
        judge_merge(cwd, ctx, sha, &parents)?
    } else {
        let from = match parents.first() {
            Some(p) => p.clone(),
            None => empty_tree(cwd)?,
        };
        let changes = name_status(cwd, &from, Some(sha))?;
        let span = Span {
            sha: Some(sha),
            from: &from,
            to: Some(sha),
        };
        judge(cwd, ctx, &span, &changes)?
    };
    let failed = matches!(judged.verdict, Verdict::Fail | Verdict::MergeFail);
    let waiver = if failed { waived.get(sha) } else { None };
    if waiver.is_some() {
        judged.verdict = Verdict::Waived;
    }
    report(Some(sha), subject, &judged);
    match waiver {
        Some(reason) => {
            println!("      豁免理由：{reason}");
            Ok(false)
        }
        None => Ok(failed),
    }
}

/// 工作区里未提交的金标改动按「下一个提交」核对；没有改动返回 None，否则返回是否越界。
fn audit_worktree(cwd: &Path, ctx: &Ctx) -> crate::Result<Option<bool>> {
    let mut changes = name_status(cwd, "HEAD", None)?;
    changes.extend(untracked_golden(cwd)?);
    if changes.is_empty() {
        return Ok(None);
    }
    let span = Span {
        sha: None,
        from: "HEAD",
        to: None,
    };
    let judged = judge(cwd, ctx, &span, &changes)?;
    if judged.verdict != Verdict::NoGolden {
        report(None, "工作区（未提交）", &judged);
    }
    Ok(Some(judged.verdict == Verdict::Fail))
}

struct AuditResult {
    bad: usize,
    commits: usize,
    worktree: bool,
    intro: Option<String>,
}

/// 当前仓库是否为浅克隆（`git rev-parse --is-shallow-repository`）。
fn is_shallow_repository(cwd: &Path) -> bool {
    try_git(cwd, &["rev-parse", "--is-shallow-repository"])
        .is_some_and(|out| util::js_trim(&out) == "true")
}

/// 逐提交审计：`HEAD --not <excludes…>` 里改了 fixtures/golden 的提交（旧 → 新、不做历史简化），
/// 再加工作区。越界提交若在工作区 `AUDIT.waive` 里登记了完整提交号与理由，判豁免、不计入越界数；
/// 豁免清单写错本身计一次越界。
fn audit_history(cwd: &Path, excludes: &[String]) -> crate::Result<AuditResult> {
    let head = "HEAD";
    let intro = manifest_intro_commit(cwd, head)?;
    let strict_since = since_with_time(cwd, head, RAW_STRICT_MARKER)?;
    let diff_since = since_with_time(cwd, head, DIFF_STRICT_MARKER)?;
    if (strict_since.is_none() || diff_since.is_none()) && is_shallow_repository(cwd) {
        return Err(
            "浅克隆仓库缺少严格审计分界提交（RAW_STRICT_MARKER / DIFF_STRICT_MARKER），无法安全执行金标审计；请使用完整历史（fetch-depth: 0）或执行 git fetch --unshallow"
                .into(),
        );
    }
    let ctx = Ctx {
        intro,
        strict_since,
        diff_since,
    };
    let waive_text = read_at(cwd, None, AUDIT_WAIVE_FILE)?.unwrap_or_default();
    let (waived, waive_errors) = parse_audit_waive(&waive_text);
    let mut args = vec![
        "rev-list",
        "--reverse",
        "--topo-order",
        "--full-history",
        head,
    ];
    if !excludes.is_empty() {
        args.push("--not");
        args.extend(excludes.iter().map(String::as_str));
    }
    args.extend(["--", GOLDEN_ROOT]);
    let shas: Vec<String> = git(cwd, &args)?
        .split('\n')
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect();
    let mut bad = 0;
    for e in &waive_errors {
        println!("  [豁免清单有误] {AUDIT_WAIVE_FILE} {e}");
    }
    if !waive_errors.is_empty() {
        bad += 1;
    }
    for sha in &shas {
        if audit_commit(cwd, &ctx, sha, &waived)? {
            bad += 1;
        }
    }
    let worktree = audit_worktree(cwd, &ctx)?;
    if worktree == Some(true) {
        bad += 1;
    }
    Ok(AuditResult {
        bad,
        commits: shas.len(),
        worktree: worktree.is_some(),
        intro: ctx.intro,
    })
}

/// CI 的审计范围：PR 排除 base 分支的提交；push（含首推）审全部历史，
/// `push_before` / `branch` 只进日志文本。
fn resolve_audit_excludes(pr_base: &str, push_before: &str, branch: &str) -> (Vec<String>, String) {
    if !pr_base.is_empty() {
        return (
            vec![pr_base.to_string()],
            format!("PR base {}", short(pr_base)),
        );
    }
    let mut notes = Vec::new();
    if !branch.is_empty() {
        notes.push(format!("分支 {branch}"));
    }
    if !push_before.is_empty() && !push_before.bytes().all(|b| b == b'0') {
        notes.push(format!("before {}", short(push_before)));
    }
    let tail = if notes.is_empty() {
        String::new()
    } else {
        format!("（{} 仅供参考）", notes.join("，"))
    };
    (
        Vec::new(),
        format!("push：审全部历史（不按 before、不排除其它分支，IR2-B-01）{tail}"),
    )
}

/// 审计报错文本：命令失败取它的 stderr（没有就取消息），其余错误取消息；两者都去首尾空白（JS 空白集合）。
fn audit_error_text(err: &(dyn std::error::Error + 'static)) -> String {
    match err.downcast_ref::<CmdError>() {
        Some(cmd) => cmd.stderr_or_message().to_string(),
        None => util::js_trim(&err.to_string()).to_string(),
    }
}

/// CLI 审计入口：打印逐提交结论，返回退出码。
fn run_audit(excludes: &[String], reason: &str) -> ExitCode {
    println!("{TAG} 审计范围：{reason}");
    let result = match util::repo_root().and_then(|root| audit_history(&root, excludes)) {
        Ok(r) => r,
        Err(err) => {
            eprintln!("{TAG} 审计出错：{}", audit_error_text(&*err));
            return ExitCode::FAILURE;
        }
    };
    let intro = match &result.intro {
        Some(i) => format!("；清单引入于 {}", short(i)),
        None => "；历史里还没有清单".to_string(),
    };
    if result.commits == 0 && !result.worktree {
        println!("{TAG} 范围内没有改动 {GOLDEN_ROOT} 的提交，跳过{intro}");
        return ExitCode::SUCCESS;
    }
    if result.bad > 0 {
        eprintln!(
            "{TAG} 审计失败：{} 个提交有越界改动{intro}（流程见 {GOLDEN_ROOT}/README.md）",
            result.bad
        );
        return ExitCode::FAILURE;
    }
    println!("{TAG} 审计通过：核对 {} 个提交{intro}", result.commits);
    ExitCode::SUCCESS
}

fn required_value(args: &[String], i: usize, flag: &str) -> crate::Result<String> {
    args.get(i)
        .cloned()
        .ok_or_else(|| format!("{flag} 缺参数").into())
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let mut base = "HEAD".to_string();
    let mut golden_dir = POWER_DIR.to_string();
    let (mut audit, mut full, mut ci_mode) = (false, false, false);
    let (mut pr_base, mut push_before, mut branch) = (String::new(), String::new(), String::new());
    let mut allowed = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--base" => {
                i += 1;
                base = required_value(args, i, "--base")?;
            }
            "--dir" => {
                i += 1;
                golden_dir = required_value(args, i, "--dir")?
                    .trim_end_matches('/')
                    .to_string();
            }
            "--audit" => audit = true,
            "--full" => full = true,
            "--pr-base" | "--push-before" | "--branch" => {
                i += 1;
                let value = args.get(i).cloned().unwrap_or_default();
                match arg {
                    "--pr-base" => pr_base = value,
                    "--push-before" => push_before = value,
                    _ => branch = value,
                }
                ci_mode = true;
            }
            _ => allowed.push(arg.to_string()),
        }
        i += 1;
    }
    if !audit {
        return run_manual(&base, &golden_dir, allowed);
    }
    let (excludes, reason) = if full {
        (
            Vec::new(),
            "全部历史 + 工作区（--full，IR2-B-01）".to_string(),
        )
    } else if ci_mode {
        resolve_audit_excludes(&pr_base, &push_before, &branch)
    } else {
        (vec![base.clone()], format!("{base}..HEAD 的提交 + 工作区"))
    };
    Ok(run_audit(&excludes, &reason))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ALLOW: &str = "fixtures/golden/BLESS.allow";
    const VM: &str = "fixtures/golden/power/case-a/vm.json";

    fn ch(status: &str, path: &str) -> Change {
        Change {
            status: status.to_string(),
            path: path.to_string(),
        }
    }

    fn diff(a: &Value, b: &Value, elementwise: bool) -> Vec<String> {
        let mut out = Vec::new();
        diff_paths(a, b, "", &mut out, elementwise);
        out.iter()
            .map(|e| match &e.detail {
                Some(d) => format!("{} {} {d}", e.kind, e.path),
                None => format!("{} {}", e.kind, e.path),
            })
            .collect()
    }

    #[test]
    fn audit_preserves_rule_markers_when_deleted_script_is_merged() -> crate::Result<()> {
        let scratch_root = std::env::temp_dir().canonicalize()?;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let repo = scratch_root.join(format!(
            "hm-golden-history-{}-{nonce:x}",
            std::process::id()
        ));
        std::fs::create_dir(&repo)?;
        let repo = repo.canonicalize()?;
        git(&repo, &["init", "--initial-branch=master"])?;
        git(&repo, &["config", "user.name", "Golden audit test"])?;
        git(
            &repo,
            &["config", "user.email", "golden-audit@example.invalid"],
        )?;
        git(&repo, &["config", "commit.gpgsign", "false"])?;
        git(&repo, &["commit", "--allow-empty", "-m", "Initial master"])?;
        git(&repo, &["switch", "-c", "rewrite"])?;

        std::fs::create_dir_all(repo.join("scripts"))?;
        std::fs::create_dir_all(repo.join("fixtures/golden/power/case-a"))?;
        std::fs::write(
            repo.join(MARKER_SCRIPT),
            format!("// {RAW_STRICT_MARKER}\n// {DIFF_STRICT_MARKER}\n"),
        )?;
        std::fs::write(repo.join(ALLOW), "raw power/case-a/**\n")?;
        std::fs::write(repo.join(VM), r#"{"items":[]}"#)?;
        git(&repo, &["add", "--", MARKER_SCRIPT, ALLOW, VM])?;
        git(&repo, &["commit", "-m", "Introduce strict audit rules"])?;
        let intro = git(&repo, &["rev-parse", "HEAD"])?;
        let intro = util::js_trim(&intro).to_string();

        std::fs::write(repo.join(ALLOW), "added:items[*]\n")?;
        std::fs::write(repo.join(VM), r#"{"items":[1]}"#)?;
        git(&repo, &["add", "--", ALLOW, VM])?;
        git(&repo, &["commit", "-m", "Allow one array element"])?;
        std::fs::remove_file(repo.join(MARKER_SCRIPT))?;
        git(&repo, &["add", "--", MARKER_SCRIPT])?;
        git(&repo, &["commit", "-m", "Remove obsolete audit script"])?;

        git(&repo, &["switch", "master"])?;
        git(&repo, &["commit", "--allow-empty", "-m", "Master work"])?;
        git(&repo, &["merge", "--no-ff", "--no-edit", "rewrite"])?;
        assert!(!repo.join(MARKER_SCRIPT).exists());
        assert_eq!(manifest_intro_commit(&repo, "HEAD")?, Some(intro.clone()));
        for marker in [RAW_STRICT_MARKER, DIFF_STRICT_MARKER] {
            assert_eq!(
                marker_since_commit(&repo, "HEAD", marker)?,
                Some(intro.clone()),
                "Merging a branch that deleted the script must retain its rule history"
            );
        }
        let accepted = audit_history(&repo, &[])?;
        assert!(accepted.commits >= 2);
        assert_eq!(accepted.bad, 0, "The permitted array addition must pass");

        // A raw glob must still reject modifications to comparable JSON.
        std::fs::write(repo.join(ALLOW), "raw power/case-a/**\n")?;
        std::fs::write(repo.join(VM), r#"{"items":[2]}"#)?;
        git(&repo, &["add", "--", ALLOW, VM])?;
        git(&repo, &["commit", "-m", "Unauthorized JSON modification"])?;
        assert_eq!(audit_history(&repo, &[])?.bad, 1);
        assert!(!repo.join(AUDIT_WAIVE_FILE).exists());

        assert!(repo.starts_with(&scratch_root));
        std::fs::remove_dir_all(&repo)?;
        Ok(())
    }

    /// BLESS.allow 语法。
    #[test]
    fn bless_allow_syntax() {
        let allow = parse_bless_allow(
            "# 本轮：CR-99\nadded:deck.hand   # 行尾注释\ndeckstring changed:vectors[*].reencoded\nraw power/*/events.jsonl\nraw arena/**\n\na b c\nbad/dir changed:x",
            true,
        )
        .unwrap();
        assert_eq!(allow.rules_for("power").unwrap(), ["added:deck.hand"]);
        assert_eq!(
            allow.rules_for("deckstring").unwrap(),
            ["changed:vectors[*].reencoded"]
        );
        assert_eq!(allow.raw.len(), 2);
        assert!(allow.raw[0].re.is_match("power/x/events.jsonl"));
        assert!(
            !allow.raw[0].re.is_match("power/x/y/events.jsonl"),
            "* 不跨目录"
        );
        assert!(
            allow.raw[1].re.is_match("arena/draft-basic/Arena.log"),
            "** 跨目录"
        );
        assert_eq!(allow.errors.len(), 2, "{:?}", allow.errors);
    }

    #[test]
    fn plan_skips_docs_and_flags_offenders() {
        let empty = parse_bless_allow("", true).unwrap();
        assert!(plan_audit(&[], &empty, true).skip);
        let only_docs = [ch("M", ALLOW), ch("M", "fixtures/golden/README.md")];
        assert!(plan_audit(&only_docs, &empty, true).skip);

        let allow = parse_bless_allow("added:deck.hand\n", true).unwrap();
        let stale = plan_audit(&[ch("M", VM)], &allow, true);
        assert!(!stale.skip);
        assert!(stale.offenders.iter().any(|o| o.contains("未随本次")));
        let plan = plan_audit(
            &[
                ch("M", ALLOW),
                ch("M", VM),
                ch("M", "fixtures/golden/power/case-a/events.jsonl"),
                ch("M", "fixtures/golden/deckstring/vectors.json"),
                ch("D", "fixtures/golden/power/case-b/vm.json"),
            ],
            &allow,
            true,
        );
        assert_eq!(plan.compare, [("power".to_string(), vec![VM.to_string()])]);
        assert_eq!(plan.offenders.len(), 3, "{:?}", plan.offenders);
        assert!(plan.offenders.iter().any(|o| o.contains("events.jsonl")));
        assert!(plan
            .offenders
            .iter()
            .any(|o| o.contains("没有 deckstring 的规则")));
        assert!(plan.offenders.iter().any(|o| o.contains("case-b")));
    }

    /// raw 不放行「修改」过的 vm.json / records.json；strict:false 复原旧口径。
    #[test]
    fn raw_does_not_cover_modified_comparable_json() {
        let vm1 = "fixtures/golden/power/real-bg-1/vm.json";
        let records = "fixtures/golden/power/real-bg-1/records.json";
        let changes = [ch("M", ALLOW), ch("M", vm1), ch("M", records)];
        let allow =
            parse_bless_allow("raw power/real-bg-1/**\nchanged:game.result\n", true).unwrap();
        let plan = plan_audit(&changes, &allow, true);
        assert!(plan.raw.is_empty());
        assert_eq!(
            plan.compare,
            [(
                "power".to_string(),
                vec![vm1.to_string(), records.to_string()]
            )]
        );
        let raw_only = parse_bless_allow("raw power/real-bg-1/**\n", true).unwrap();
        let legacy = plan_audit(&changes, &raw_only, false);
        assert!(legacy.offenders.is_empty());
        assert_eq!(legacy.raw.len(), 2);
        assert!(legacy.compare.is_empty());
    }

    #[test]
    fn rule_compile_matches_subtrees() {
        let r = compile_rule("changed+removed:opp.hand[*].turnsInHand").unwrap();
        assert_eq!(r.kinds, ["changed", "removed"]);
        assert!(r.re.is_match("opp.hand[3].turnsInHand"));
        assert!(r.re.is_match("opp.hand[3].turnsInHand.x"));
        assert!(!r.re.is_match("opp.handX3.turnsInHand"));
        assert_eq!(compile_rule("deck.hand").unwrap().kinds, ["added"]);
    }

    #[test]
    fn diff_paths_legacy_and_elementwise() {
        let before = json!({ "counters": { "myTribes": ["MECH"], "mySpellSchools": ["FIRE"], "ceaseless": 2 } });
        let after = json!({ "counters": { "myTribes": [], "mySpellSchools": ["FIRE", "FROST"], "ceaseless": 1 } });
        assert_eq!(
            diff(&before, &after, false),
            [
                "changed counters.myTribes 长度 1→0",
                "changed counters.mySpellSchools 长度 1→2",
                "changed counters.ceaseless",
            ]
        );
        assert_eq!(
            diff(&json!([1]), &json!([1, 2]), false),
            ["changed  长度 1→2"]
        );
        assert_eq!(
            diff(&json!([1, 2, 3]), &json!([9, 2, 3, 4]), true),
            ["changed [0]", "added [3]"]
        );
        assert_eq!(
            diff(&json!({ "x": ["a", "b"] }), &json!({ "x": ["a"] }), true),
            ["removed x[1]"]
        );
        assert!(diff(&json!({ "n": 1 }), &json!({ "n": 1.0 }), true).is_empty());
        let rules = [compile_rule("added:[*]").unwrap()];
        let four = json!([{ "id": 1 }, { "id": 2 }, { "id": 3 }, { "id": 4 }]);
        let tampered = json!([{ "id": 1 }, { "id": 99 }, { "id": 3 }, { "id": 4 }, { "id": 5 }]);
        let mut out = Vec::new();
        diff_paths(&four, &tampered, "", &mut out, true);
        let bad: Vec<&Entry> = out.iter().filter(|e| !is_allowed(&rules, e)).collect();
        assert_eq!(bad.len(), 1);
        assert_eq!(format_entry(bad[0]), "changed [1].id");
    }

    /// `reordered:` 只放行精确路径上数组的纯重排（元素多重集合不变）。
    #[test]
    fn reordered_rule_allows_pure_permutation_only() {
        let rules = [compile_rule("reordered:secrets.candidates").unwrap()];
        assert_eq!(rules[0].kinds, ["reordered"]);
        let a_el = json!({ "cardId": "A", "possible": false, "triggers": ["X"] });
        let b_el = json!({ "cardId": "B", "possible": true });
        // 键序不同不算内容变化（canonical JSON 本就排序，这里锁判等口径）
        let b_el_keys = json!({ "possible": true, "cardId": "B" });
        let doc = |items: Vec<Value>| json!({ "secrets": { "candidates": items, "count": 1 } });
        let before = doc(vec![a_el.clone(), b_el.clone(), a_el.clone()]);
        // 稳定划分：仍可能的在前
        let after = doc(vec![b_el_keys, a_el.clone(), a_el.clone()]);
        let reordered = reordered_paths(&before, &after, &rules);
        assert_eq!(reordered, ["secrets.candidates"]);
        let mut entries = Vec::new();
        diff_paths(&before, &after, "", &mut entries, true);
        assert_eq!(entries.len(), 6, "{entries:?}");
        for e in &entries {
            assert!(
                !is_allowed(&rules, e),
                "reordered 不直接命中任何 diff 条目：{e:?}"
            );
            assert!(in_reordered(&reordered, &e.path), "{e:?}");
        }
        assert!(!in_reordered(&reordered, "secrets.candidatesX[0]"));
        assert!(!in_reordered(&reordered, "secrets.count"));

        // 多重集合不同（A 两个 → 一个）、换序同时改了元素内容、长度变化、原样未动：都不算重排
        let mut tweaked = b_el.clone();
        tweaked["possible"] = json!(false);
        for other in [
            doc(vec![b_el.clone(), a_el.clone(), b_el.clone()]),
            doc(vec![tweaked, a_el.clone(), a_el.clone()]),
            doc(vec![b_el.clone(), a_el.clone()]),
            before.clone(),
        ] {
            assert!(
                reordered_paths(&before, &other, &rules).is_empty(),
                "{other}"
            );
        }
        // 路径精确：写在父对象上不放行其下数组的重排；数字按值判等（2.0 与 2 相同）
        let parent = [compile_rule("reordered:secrets").unwrap()];
        assert!(reordered_paths(&before, &after, &parent).is_empty());
        let nums = [compile_rule("reordered:n").unwrap()];
        assert_eq!(
            reordered_paths(&json!({ "n": [1, 2.0] }), &json!({ "n": [2, 1] }), &nums),
            ["n"]
        );
        // [*] 嵌套：各行的数组各自判
        let nested = [compile_rule("reordered:rows[*].cards").unwrap()];
        let rows_a =
            json!({ "rows": [{ "cards": [1, 2] }, { "cards": [3, 4] }, { "cards": [5, 6] }] });
        let rows_b =
            json!({ "rows": [{ "cards": [2, 1] }, { "cards": [3, 4] }, { "cards": [6, 7] }] });
        assert_eq!(
            reordered_paths(&rows_a, &rows_b, &nested),
            ["rows[0].cards"]
        );
        // 与别的种类合写：added 照常按子树放行
        let mixed = compile_rule("added+reordered:x").unwrap();
        assert_eq!(mixed.kinds, ["added", "reordered"]);
        assert!(is_allowed(&[mixed], &Entry::new("added", "x[0].y".into())));
        // 空路径的 reordered 同样判语法错误；汇总键与其它种类同写法
        assert_eq!(
            parse_bless_allow("reordered:\n", true)
                .unwrap()
                .errors
                .len(),
            1
        );
        assert_eq!(
            per_path_key(&Entry::new("reordered", "rows[3].cards".into())),
            "reordered rows[*].cards"
        );
    }

    #[test]
    fn empty_path_rule_is_a_syntax_error_when_strict() {
        let strict = parse_bless_allow(
            "cloud changed:\nchanged:\nmatches changed:summary.l\n",
            true,
        )
        .unwrap();
        assert_eq!(strict.errors.len(), 2, "{:?}", strict.errors);
        assert!(strict.errors[0].starts_with("第 1 行") && strict.errors[0].contains("路径为空"));
        assert_eq!(strict.rules_for("matches").unwrap(), ["changed:summary.l"]);
        assert!(strict.rules_for("cloud").is_none());
        let legacy = parse_bless_allow("cloud changed:\n", false).unwrap();
        assert!(legacy.errors.is_empty());
        assert_eq!(legacy.rules_for("cloud").unwrap(), ["changed:"]);
    }

    #[test]
    fn waive_and_excludes() {
        let sha = "0123456789abcdef0123456789abcdef01234567";
        let (waived, errors) = parse_audit_waive(&format!("# 头\n{sha}  理由 A \nabc 太短\n"));
        assert_eq!(waived.get(sha).map(String::as_str), Some("理由 A"));
        assert_eq!(
            errors,
            ["第 3 行：应为「<完整提交号> <理由>」，实际「abc 太短」"]
        );
        let (ex, reason) = resolve_audit_excludes(sha, "", "");
        assert_eq!(ex, [sha]);
        assert_eq!(reason, "PR base 0123456");
        let (ex, reason) =
            resolve_audit_excludes("", "0000000000000000000000000000000000000000", "main");
        assert!(ex.is_empty());
        assert_eq!(
            reason,
            "push：审全部历史（不按 before、不排除其它分支，IR2-B-01）（分支 main 仅供参考）"
        );
        assert_eq!(strip_comment("a # b # c"), "a ");
        assert_eq!(
            per_path_key(&Entry::new("added", "a[3].b[12]".into())),
            "added a[*].b[*]"
        );
    }

    /// `--base` / `--dir` 缺值时在解析阶段就报「缺参数」（main 打成
    /// `[xtask golden-diff] --base 缺参数`、退出码 1），不碰 git、不读金标目录。
    #[test]
    fn missing_flag_values_fail_at_parse_time() {
        let args = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        for (argv, want) in [
            (&["--base"][..], "--base 缺参数"),
            (&["--dir"][..], "--dir 缺参数"),
            (&["--audit", "--base"][..], "--base 缺参数"),
            (&["--audit", "--full", "--dir"][..], "--dir 缺参数"),
        ] {
            let Err(err) = run(&args(argv)) else {
                panic!("{argv:?} 应在解析阶段报错");
            };
            assert_eq!(err.to_string(), want, "{argv:?}");
        }
    }

    /// `=path` 精确节点规则：只匹配该节点自身，不放行其任何子键或下标子树；
    /// 严格模式下 `changed:=` / `=` 视为空路径语法错误。
    #[test]
    fn exact_path_rule_matches_node_only_and_rejects_empty_exact() {
        let exact = compile_rule("changed:=deck").expect("编译精确规则");
        assert_eq!(exact.kinds, ["changed"]);
        assert!(is_allowed(&[exact], &Entry::new("changed", "deck".into())));

        let rules = [
            compile_rule("changed:=deck").expect("精确规则"),
            compile_rule("=meta.version").expect("缺省 added 精确规则"),
        ];
        assert!(is_allowed(&rules, &Entry::new("changed", "deck".into())));
        assert!(!is_allowed(
            &rules,
            &Entry::new("changed", "deck.cards[0]".into())
        ));
        assert!(!is_allowed(
            &rules,
            &Entry::new("changed", "deck.name".into())
        ));
        assert!(is_allowed(
            &rules,
            &Entry::new("added", "meta.version".into())
        ));
        assert!(!is_allowed(
            &rules,
            &Entry::new("added", "meta.version.minor".into())
        ));

        let strict = parse_bless_allow("changed:=\n=\nchanged:=deck\n", true).expect("解析清单");
        assert_eq!(strict.errors.len(), 2, "{:?}", strict.errors);
        assert_eq!(
            strict.rules_for("power"),
            Some(&["changed:=deck".to_string()][..])
        );
    }

    /// 浅克隆缺少分界提交时必须直接报错，不得静默降级为旧口径审计。
    #[test]
    fn shallow_clone_missing_markers_errors_instead_of_downgrading() -> crate::Result<()> {
        let scratch_root = std::env::temp_dir().canonicalize()?;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let base = scratch_root.join(format!(
            "hm-golden-shallow-{}-{nonce:x}",
            std::process::id()
        ));
        let origin = base.join("origin");
        let shallow = base.join("shallow");
        std::fs::create_dir_all(&origin)?;
        git(&origin, &["init", "--initial-branch=master"])?;
        git(&origin, &["config", "user.name", "Golden audit test"])?;
        git(
            &origin,
            &["config", "user.email", "golden-audit@example.invalid"],
        )?;
        git(&origin, &["config", "commit.gpgsign", "false"])?;

        std::fs::create_dir_all(origin.join("scripts"))?;
        std::fs::create_dir_all(origin.join("fixtures/golden/power/case-a"))?;
        std::fs::write(
            origin.join(MARKER_SCRIPT),
            format!("// {RAW_STRICT_MARKER}\n// {DIFF_STRICT_MARKER}\n"),
        )?;
        std::fs::write(origin.join(ALLOW), "raw power/case-a/**\n")?;
        std::fs::write(origin.join(VM), r#"{"items":[]}"#)?;
        git(&origin, &["add", "--", MARKER_SCRIPT, ALLOW, VM])?;
        git(&origin, &["commit", "-m", "Introduce strict markers"])?;

        // 删除脚本并新增一个后续提交，使 depth=1 浅克隆不再包含分界提交。
        std::fs::remove_file(origin.join(MARKER_SCRIPT))?;
        std::fs::write(origin.join(ALLOW), "added:items[*]\n")?;
        std::fs::write(origin.join(VM), r#"{"items":[1]}"#)?;
        git(&origin, &["add", "--", MARKER_SCRIPT, ALLOW, VM])?;
        git(&origin, &["commit", "-m", "Follow-up after marker removal"])?;

        // Windows 上 canonicalize() 返回 `\\?\C:\...` 逐字前缀，Git for Windows 在 file:// URL
        // 和目标工作树路径参数里均拒绝该前缀：转成标准 file:///C:/... 并在 `&base` 下用相对名克隆。
        let origin_raw = origin.to_str().expect("UTF-8 路径");
        let origin_url = if let Some(stripped) = origin_raw.strip_prefix(r"\\?\") {
            format!("file:///{}", stripped.replace('\\', "/"))
        } else if cfg!(windows) {
            format!("file:///{}", origin_raw.replace('\\', "/"))
        } else {
            format!("file://{origin_raw}")
        };
        git(
            &base,
            &["clone", "--depth", "1", origin_url.as_str(), "shallow"],
        )?;
        assert!(is_shallow_repository(&shallow));

        let err = audit_history(&shallow, &[])
            .err()
            .expect("浅克隆缺少分界提交时必须报错")
            .to_string();
        assert!(err.contains("浅克隆"), "实际错误：{err}");

        assert!(base.starts_with(&scratch_root));
        std::fs::remove_dir_all(&base)?;
        Ok(())
    }

    /// 分界标记字面量与真实仓库历史中的引入提交逐字对齐，且仓库当前 `BLESS.allow` 在严格模式下无语法错误（EN-13c）。
    #[test]
    fn strict_markers_and_repo_bless_allow_are_locked() -> crate::Result<()> {
        assert_eq!(RAW_STRICT_MARKER, "IR-G-01:raw-strict-since");
        assert_eq!(DIFF_STRICT_MARKER, "IR2-B-08:diff-strict-since");

        let root = util::repo_root()?;
        let allow_text = util::read_text(&root.join(BLESS_ALLOW_FILE))?;
        let allow = parse_bless_allow(&allow_text, true)?;
        assert!(
            allow.errors.is_empty(),
            "{BLESS_ALLOW_FILE} 存在语法错误：{:?}",
            allow.errors
        );

        if !is_shallow_repository(&root) {
            assert_eq!(
                marker_since_commit(&root, "HEAD", RAW_STRICT_MARKER)?.as_deref(),
                Some("8bf211fb114f102735b011c3106b0895705cc05c"),
                "RAW_STRICT_MARKER 必须命中历史上首次引入它的真实提交"
            );
            assert_eq!(
                marker_since_commit(&root, "HEAD", DIFF_STRICT_MARKER)?.as_deref(),
                Some("6132cd6c67fcbdd61b353a5c33837a402951528a"),
                "DIFF_STRICT_MARKER 必须命中历史上首次引入它的真实提交"
            );
        }
        Ok(())
    }
}
