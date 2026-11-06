//! `cargo xtask mod-cycles`：crate 内模块依赖环的棘轮（WP-2C P0-1；外审 A1 / A2 的防回退，方案
//! `impl/r15/WP-2C-PLAN.md` §4）。没有 JS 版，不进 `scripts/xtask-parity.sh` 对拍。
//!
//! 为什么要它：hm-app 的生产模块绕成一个 28 模块的强连通分量（外审 A1），WP-2C 分波下沉、成组切边把它拆开。
//! 编译器与 clippy 都不管模块环，拆到一半有人顺手加回一条 `crate::` 边，环就悄悄长回去。本任务把每个 crate
//! 的环量登记在 `xtask/mod-cycles.json`：只降不升，降了也当场回写，让基线始终等于实测。
//!
//! 口径（同方案 §0，词法级、只会少报）：
//!   - 扫 [`SCAN_CRATES`] 各自的 `src/`；没有 `src/lib.rs` 的 crate 跳过（hm-domain 由 P0-2 新建）；
//!   - 节点 = `lib.rs` 在顶层（花括号深度 0、不在 `#[cfg(test)]` 条目里）声明的 `mod`，含 `#[cfg(windows)]`
//!     一类平台模块；`lib.rs` 里的内联模块（`pub mod types { … }`）按花括号范围归属；
//!   - 文件归属按 `src/` 下第一级：`src/x.rs` 与 `src/x/**` 都算模块 `x`；`main.rs`、`src/bin/**` 是另一个
//!     crate 的根，不扫；`lib.rs` 自身的顶层代码（根）只有出边、成不了环，不计；
//!   - 生产代码 = `mask_rust_source` 掩掉注释与字符串、`cfg_test_line_mask` 去掉测试 cfg 条目所在行（`#[cfg(test)]`
//!     与只由 `test-support` 特性门控的条目，同 dead-pub-fns；该特性只在 dev-dependencies 里打开，由
//!     `repo_locks::test_support_feature_stays_in_dev_dependencies` 守住）；
//!     `dead_pub_fns::is_test_file` 认定的整份测试文件（`*_tests.rs`、`test_support.rs`、`tests/` …）跳过；
//!   - 边 = `crate::x…` 与 `use crate::{a, b::…}` 的顶层名（只认节点里有的名字、去掉自环）；`pub(in crate::x)`
//!     是可见性不是依赖，不算。`super::` 相对路径、经 `lib.rs` 的 `pub use` 转出的名字不解析（只会少报）；
//!   - Tarjan 求强连通分量，两个及以上模块的分量算环。
//!
//! 基线（json 的 `crates.<名>`）：`cyclicModules` 成环模块总数、`largestScc` 最大分量的模块数、`members` 各
//! 分量的模块；`allow` 白名单环——与某个分量**恰好相同**才豁免（不计入上面三项、不判红），仍在大分量里时
//! 不起作用（方案终态只留 hm-app 的 windows ↔ overlay）；`measured.at` 实测出处。
//!
//! 判红（`--check`，缺省即此）：
//!   ① 实测成环模块数或最大分量 > 基线（只降不升）；
//!   ② 出现基线 `members` 里没有的成环模块（总数不变也红，防以环换环）；
//!   ③ 实测 < 基线、或分量划分变了：同样红，打印要回写的数（基线只单向下降、始终等于实测，同 min-tests）；
//!   以及 json 自身的口径：登记的 crate 覆盖 [`SCAN_CRATES`]、`members` 与两个数自洽、白名单环至少两个模块。
//!
//! **`measured.at == "pending"`**：该 crate 的基线还没实测过（数字只是方案推演值、`members` 为空）。此时只
//! 打印实测值、不判红，`--check` 同样退出 0；由编排者跑一次 `--write` 回写真值。新 crate 先登记成 pending。
//!
//! 用法：
//!   cargo xtask mod-cycles [--check]              # 只校验（CI lint 作业与 pre-push）
//!   cargo xtask mod-cycles --write [--at <出处>]  # 按实测回写基线，只给编排者用（--at 缺省记 HEAD 短 SHA）
//!
//! 退出码：0 = 与基线一致（或 pending）；1 = 判红（逐条打印）；2 = 参数错。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::dead_pub_fns::{cfg_test_line_mask, is_test_file};
use super::lint_attrs::{list_rust_files, mask_rust_source, match_close, split_top_level};
use crate::util;

/// 基线文件（相对仓库根）。
pub(crate) const BASELINE_FILE: &str = "xtask/mod-cycles.json";

/// 扫的 crate（方案 §4；顺序即输出与回写 json 的顺序）。hm-domain 由 P0-2 新建，目录不在时跳过。
const SCAN_CRATES: [&str; 6] = [
    "hm-app",
    "hm-domain",
    "hm-core",
    "hm-data",
    "hm-contract",
    "hm-memory",
];

/// `measured.at` 取这个值表示基线还没实测（只打印、不判红，见模块头）。
const PENDING: &str = "pending";

/// json 没写 `$comment` 时回写用的说明（有就沿用原文）。
const DEFAULT_COMMENT: &str =
    "cargo xtask mod-cycles 的模块环基线；口径与判红规则见 xtask/src/tasks/mod_cycles.rs 模块头。";

const USAGE: &str = "用法：cargo xtask mod-cycles [--check] | --write [--at <出处>]";

static MOD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?-u:\b)mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*([;{])").expect("mod 声明的正则")
});
static CRATE_REF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?-u:\b)crate\s*::\s*(?:(\{)|([A-Za-z_][A-Za-z0-9_]*))")
        .expect("crate:: 引用的正则")
});
static HEAD_IDENT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*").expect("路径首段的正则"));

// ── 词法：掩码、cfg(test) 行、mod 声明与 crate:: 引用 ─────────────────────────────

/// 各行起点的字节下标（按 `\n` 切，与 `cfg_test_line_mask` 同口径）。
fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect()
}

/// 掩码后的一份源码，带行起点与 `#[cfg(test)]` 行标记。
struct Masked {
    text: String,
    starts: Vec<usize>,
    test_lines: Vec<bool>,
}

impl Masked {
    fn new(src: &str) -> Self {
        let text = mask_rust_source(src);
        let starts = line_starts(&text);
        let test_lines = cfg_test_line_mask(src);
        Masked {
            text,
            starts,
            test_lines,
        }
    }

    /// 字节下标 `at` 落在 `#[cfg(test)]` 条目所在的行里。
    fn is_test_at(&self, at: usize) -> bool {
        let line = self.starts.partition_point(|&s| s <= at).saturating_sub(1);
        self.test_lines.get(line).copied().unwrap_or(false)
    }
}

/// `lib.rs` 顶层声明的一个模块；内联模块（`mod x { … }`）带花括号范围（掩码文本里 `{` 与 `}` 的字节下标）。
#[derive(Debug, Clone, PartialEq)]
struct ModDecl {
    name: String,
    inline: Option<(usize, usize)>,
}

/// `lib.rs`（已掩码）在花括号深度 0、不在 `#[cfg(test)]` 条目里声明的 `mod`，按出现顺序。
fn top_level_mods(lib: &Masked) -> Vec<ModDecl> {
    let bytes = lib.text.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0i64;
    let mut scanned = 0;
    for caps in MOD_RE.captures_iter(&lib.text) {
        let (Some(whole), Some(name), Some(term)) = (caps.get(0), caps.get(1), caps.get(2)) else {
            continue;
        };
        // 掩码后没有字符串与注释，花括号计数可靠；内联模块体里的嵌套 mod 落在深度 1 以下
        for &b in &bytes[scanned..whole.start()] {
            match b {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
        }
        scanned = whole.start();
        if depth != 0 || lib.is_test_at(whole.start()) {
            continue;
        }
        let inline = if term.as_str() == "{" {
            match_close(&lib.text, term.start(), b'{', b'}').map(|close| (term.start(), close))
        } else {
            None
        };
        out.push(ModDecl {
            name: name.as_str().to_string(),
            inline,
        });
    }
    out
}

/// `pub(in crate::x)`：`crate::` 前面紧挨着 `(in`，是可见性限定，不是依赖。
fn is_visibility_path(text: &str, at: usize) -> bool {
    text[..at]
        .trim_end()
        .strip_suffix("in")
        .is_some_and(|rest| rest.trim_end().ends_with('('))
}

/// `use crate::{…}` 花括号里每一项的首段（`a`、`b::{c, d}`、`e as f` → `a`、`b`、`e`）；`self` 与 `*` 跳过。
fn group_heads(body: &str) -> Vec<String> {
    split_top_level(body)
        .iter()
        .filter_map(|item| HEAD_IDENT_RE.find(item).map(|m| m.as_str().to_string()))
        .filter(|head| head.as_str() != "self")
        .collect()
}

/// 生产代码里 `crate::` 引用的顶层名，带引用处的字节下标；分组 use 展开成组内每一项的首段。
fn crate_refs(src: &Masked) -> Vec<(usize, String)> {
    let text = &src.text;
    let mut out = Vec::new();
    for caps in CRATE_REF_RE.captures_iter(text) {
        let Some(whole) = caps.get(0) else {
            continue;
        };
        let at = whole.start();
        if src.is_test_at(at) || is_visibility_path(text, at) {
            continue;
        }
        if let Some(name) = caps.get(2) {
            out.push((at, name.as_str().to_string()));
        } else if let Some(open) = caps.get(1) {
            let Some(close) = match_close(text, open.start(), b'{', b'}') else {
                continue;
            };
            for head in group_heads(&text[open.end()..close]) {
                out.push((at, head));
            }
        }
    }
    out
}

// ── 建图 ─────────────────────────────────────────────────────────────────────────

/// `src/` 下一份文件归谁（参数相对 `src/`、`/` 分隔）。
#[derive(Debug, PartialEq)]
enum FileRole {
    /// `lib.rs`：根（顶层代码不计）与其中的内联模块。
    Root,
    /// 顶层模块 `x`：`x.rs` 或 `x/**`。
    Module(String),
    /// `main.rs`、`bin/**`：另一个 crate 的根，`crate::` 不指本库。
    OtherCrate,
}

fn file_role(rel_in_src: &str) -> FileRole {
    match rel_in_src.split_once('/') {
        Some(("bin", _)) => FileRole::OtherCrate,
        Some((dir, _)) => FileRole::Module(dir.to_string()),
        None if rel_in_src == "lib.rs" => FileRole::Root,
        None if rel_in_src == "main.rs" => FileRole::OtherCrate,
        None => FileRole::Module(
            rel_in_src
                .strip_suffix(".rs")
                .unwrap_or(rel_in_src)
                .to_string(),
        ),
    }
}

/// 一个 crate 的模块图：键 = `lib.rs` 声明的顶层模块，值 = 它在生产代码里引用到的其它顶层模块。
#[derive(Debug, Default, PartialEq)]
struct ModGraph {
    adj: BTreeMap<String, BTreeSet<String>>,
}

impl ModGraph {
    fn edge_count(&self) -> usize {
        self.adj.values().map(BTreeSet::len).sum()
    }

    /// 加一条 `from → to`：自环与指向非模块名（函数、类型、`lib.rs` 里的项）的引用不算。
    fn add_edge(&mut self, from: &str, to: &str) {
        if from == to || !self.adj.contains_key(to) {
            return;
        }
        if let Some(set) = self.adj.get_mut(from) {
            set.insert(to.to_string());
        }
    }
}

/// 由 crate 的源码建模块图。`files` 是 `crates/<krate>/src/` 下的 `(相对仓库根的路径, 源码)`；
/// 没有 `src/lib.rs`（不是库 crate，或目录还没建）返回 None。
fn build_graph(krate: &str, files: &[(String, String)]) -> Option<ModGraph> {
    let prefix = format!("crates/{krate}/src/");
    let lib_rel = format!("{prefix}lib.rs");
    let lib = Masked::new(&files.iter().find(|(rel, _)| *rel == lib_rel)?.1);
    let decls = top_level_mods(&lib);
    let mut graph = ModGraph::default();
    for d in &decls {
        graph.adj.entry(d.name.clone()).or_default();
    }
    for (rel, src) in files {
        let Some(rel_in_src) = rel.strip_prefix(&prefix) else {
            continue;
        };
        if is_test_file(rel) {
            continue;
        }
        match file_role(rel_in_src) {
            FileRole::OtherCrate => {}
            FileRole::Root => {
                for (at, to) in crate_refs(&lib) {
                    let owner = decls.iter().find(|d| {
                        d.inline
                            .is_some_and(|(open, close)| open < at && at < close)
                    });
                    if let Some(owner) = owner {
                        graph.add_edge(&owner.name, &to);
                    }
                }
            }
            FileRole::Module(name) => {
                // 只在测试里声明（`#[cfg(test)] mod x;`）或根本没声明的文件不是生产模块
                if !graph.adj.contains_key(&name) {
                    continue;
                }
                for (_, to) in crate_refs(&Masked::new(src)) {
                    graph.add_edge(&name, &to);
                }
            }
        }
    }
    Some(graph)
}

// ── Tarjan 强连通分量 ─────────────────────────────────────────────────────────────

/// Tarjan 的遍历状态（邻接表另传，免得遍历它时与 `&mut self` 冲突）。图只有几十个节点，递归深度无虞。
struct Tarjan {
    index: Vec<Option<usize>>,
    low: Vec<usize>,
    on_stack: Vec<bool>,
    stack: Vec<usize>,
    next: usize,
    found: Vec<Vec<usize>>,
}

impl Tarjan {
    fn visit(&mut self, succ: &[Vec<usize>], v: usize) {
        self.index[v] = Some(self.next);
        self.low[v] = self.next;
        self.next += 1;
        self.stack.push(v);
        self.on_stack[v] = true;
        for &w in &succ[v] {
            match self.index[w] {
                None => {
                    self.visit(succ, w);
                    self.low[v] = self.low[v].min(self.low[w]);
                }
                Some(iw) if self.on_stack[w] => self.low[v] = self.low[v].min(iw),
                Some(_) => {}
            }
        }
        if self.index[v] == Some(self.low[v]) {
            let mut comp = Vec::new();
            while let Some(w) = self.stack.pop() {
                self.on_stack[w] = false;
                comp.push(w);
                if w == v {
                    break;
                }
            }
            self.found.push(comp);
        }
    }
}

/// 每个分量内按模块名排序，分量之间按模块数从多到少、再按成员排序（基线与实测同一口径，才能直接比）。
fn normalize(mut sccs: Vec<Vec<String>>) -> Vec<Vec<String>> {
    for scc in &mut sccs {
        scc.sort();
    }
    sccs.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    sccs
}

/// 模块图里两个及以上模块的强连通分量（即环），按 [`normalize`] 排好。
fn cycles(adj: &BTreeMap<String, BTreeSet<String>>) -> Vec<Vec<String>> {
    let names: Vec<&String> = adj.keys().collect();
    let pos: BTreeMap<&str, usize> = names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();
    let succ: Vec<Vec<usize>> = adj
        .values()
        .map(|set| {
            set.iter()
                .filter_map(|to| pos.get(to.as_str()).copied())
                .collect()
        })
        .collect();
    let n = names.len();
    let mut t = Tarjan {
        index: vec![None; n],
        low: vec![0; n],
        on_stack: vec![false; n],
        stack: Vec::new(),
        next: 0,
        found: Vec::new(),
    };
    for v in 0..n {
        if t.index[v].is_none() {
            t.visit(&succ, v);
        }
    }
    normalize(
        t.found
            .into_iter()
            .filter(|comp| comp.len() > 1)
            .map(|comp| {
                comp.into_iter()
                    .map(|i| names[i].clone())
                    .collect::<Vec<String>>()
            })
            .collect(),
    )
}

// ── 实测与基线 ───────────────────────────────────────────────────────────────────

/// 一个 crate 的实测：环按白名单分成计数的（`sccs`）与豁免的（`allowed`）两组。
#[derive(Debug, PartialEq)]
struct Measured {
    modules: usize,
    edges: usize,
    sccs: Vec<Vec<String>>,
    allowed: Vec<Vec<String>>,
}

impl Measured {
    fn cyclic(&self) -> usize {
        self.sccs.iter().map(Vec::len).sum()
    }

    fn largest(&self) -> usize {
        self.sccs.iter().map(Vec::len).max().unwrap_or(0)
    }
}

/// 求环并按白名单分组（`allow` 已按 [`normalize`] 排好；与某个分量恰好相同才豁免）。
fn measure(graph: &ModGraph, allow: &[Vec<String>]) -> Measured {
    let (allowed, sccs): (Vec<Vec<String>>, Vec<Vec<String>>) = cycles(&graph.adj)
        .into_iter()
        .partition(|scc| allow.contains(scc));
    Measured {
        modules: graph.adj.len(),
        edges: graph.edge_count(),
        sccs,
        allowed,
    }
}

/// 基线里一个 crate 的登记项（`members` / `allow` 读入时已按 [`normalize`] 排好）。
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    cyclic_modules: usize,
    largest_scc: usize,
    members: Vec<Vec<String>>,
    allow: Vec<Vec<String>>,
    measured_at: String,
}

impl Entry {
    fn pending() -> Self {
        Entry {
            cyclic_modules: 0,
            largest_scc: 0,
            members: Vec::new(),
            allow: Vec::new(),
            measured_at: PENDING.to_string(),
        }
    }

    fn is_pending(&self) -> bool {
        self.measured_at == PENDING
    }
}

/// 基线文件：`$comment` 与按 crate 的登记项（保持文件里的顺序）。
#[derive(Debug, Clone, PartialEq)]
struct Baseline {
    comment: String,
    crates: Vec<(String, Entry)>,
}

impl Baseline {
    fn entry(&self, krate: &str) -> Option<&Entry> {
        self.crates
            .iter()
            .find(|(name, _)| name.as_str() == krate)
            .map(|(_, e)| e)
    }
}

fn field_usize(obj: &Value, key: &str, ctx: &str) -> crate::Result<usize> {
    obj.get(key)
        .and_then(Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| format!("{BASELINE_FILE}：{ctx} 缺非负整数字段 {key}").into())
}

/// `[[…], …]`：字符串数组的数组，读入后按 [`normalize`] 排好。
fn field_groups(obj: &Value, key: &str, ctx: &str) -> crate::Result<Vec<Vec<String>>> {
    let groups = obj
        .get(key)
        .and_then(Value::as_array)
        .and_then(|list| {
            list.iter()
                .map(|group| {
                    group.as_array().and_then(|names| {
                        names
                            .iter()
                            .map(|n| n.as_str().map(String::from))
                            .collect::<Option<Vec<String>>>()
                    })
                })
                .collect::<Option<Vec<Vec<String>>>>()
        })
        .ok_or_else(|| format!("{BASELINE_FILE}：{ctx} 的 {key} 不是字符串数组的数组"))?;
    Ok(normalize(groups))
}

/// 解析基线文件（形状不对直接报错；口径问题由 [`baseline_problems`] 列出）。
fn parse_baseline(text: &str) -> crate::Result<Baseline> {
    let doc: Value = serde_json::from_str(text).map_err(|e| format!("{BASELINE_FILE}：{e}"))?;
    let comment = doc
        .get("$comment")
        .and_then(Value::as_str)
        .unwrap_or(DEFAULT_COMMENT)
        .to_string();
    let Some(map) = doc.get("crates").and_then(Value::as_object) else {
        return Err(format!("{BASELINE_FILE}：缺 crates 对象").into());
    };
    let mut crates = Vec::new();
    for (name, item) in map {
        let ctx = format!("crates.{name}");
        let at = item
            .get("measured")
            .and_then(|m| m.get("at"))
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{BASELINE_FILE}：{ctx} 缺字符串字段 measured.at"))?;
        crates.push((
            name.clone(),
            Entry {
                cyclic_modules: field_usize(item, "cyclicModules", &ctx)?,
                largest_scc: field_usize(item, "largestScc", &ctx)?,
                members: field_groups(item, "members", &ctx)?,
                allow: field_groups(item, "allow", &ctx)?,
                measured_at: at.to_string(),
            },
        ));
    }
    Ok(Baseline { comment, crates })
}

/// 基线文件自身的口径（`--check` 时判红；`--write` 按实测整份重写，不看这些）。pending 的条目只查白名单与出处。
fn baseline_problems(b: &Baseline) -> Vec<String> {
    let mut out = Vec::new();
    for krate in SCAN_CRATES {
        if b.entry(krate).is_none() {
            out.push(format!(
                "{BASELINE_FILE}：缺 crates.{krate}（新 crate 先登记 measured.at = \"pending\"）"
            ));
        }
    }
    for (name, e) in &b.crates {
        if !SCAN_CRATES.contains(&name.as_str()) {
            out.push(format!(
                "{BASELINE_FILE}：crates.{name} 不在扫描清单里（{}）",
                SCAN_CRATES.join("、")
            ));
        }
        if e.measured_at.trim().is_empty() {
            out.push(format!(
                "{name}：measured.at 要写明实测出处（提交 / 日期），未实测写 \"pending\""
            ));
        }
        if e.allow.iter().any(|g| g.len() < 2) {
            out.push(format!("{name}：allow 的每个白名单环至少两个模块"));
        }
        if e.is_pending() {
            continue;
        }
        let flat: Vec<&String> = e.members.iter().flatten().collect();
        let unique: BTreeSet<&String> = flat.iter().copied().collect();
        let largest = e.members.iter().map(Vec::len).max().unwrap_or(0);
        if e.members.iter().any(|g| g.len() < 2) {
            out.push(format!("{name}：members 的每个分量至少两个模块"));
        }
        if unique.len() != flat.len() {
            out.push(format!(
                "{name}：members 里有模块重复出现（一个模块只属于一个分量）"
            ));
        }
        if flat.len() != e.cyclic_modules || largest != e.largest_scc {
            out.push(format!(
                "{name}：cyclicModules {} / largestScc {} 与 members（{} / {largest}）不符",
                e.cyclic_modules,
                e.largest_scc,
                flat.len()
            ));
        }
        if e.members.iter().any(|g| e.allow.contains(g)) {
            out.push(format!(
                "{name}：members 里出现了白名单环（白名单环不计入 members）"
            ));
        }
    }
    out
}

/// 已实测的 crate：实测与基线逐项比（判红规则 ①②③，见模块头）。pending 的不判。
fn crate_problems(krate: &str, e: &Entry, m: &Measured) -> Vec<String> {
    if e.is_pending() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let (cyclic, largest) = (m.cyclic(), m.largest());
    if cyclic > e.cyclic_modules {
        out.push(format!(
            "{krate}：成环模块 {cyclic} 个，基线 {}（只降不升）",
            e.cyclic_modules
        ));
    }
    if largest > e.largest_scc {
        out.push(format!(
            "{krate}：最大 SCC {largest} 个模块，基线 {}（只降不升）",
            e.largest_scc
        ));
    }
    let known: BTreeSet<&String> = e.members.iter().flatten().collect();
    let fresh: Vec<&str> = m
        .sccs
        .iter()
        .flatten()
        .filter(|name| !known.contains(name))
        .map(String::as_str)
        .collect();
    if !fresh.is_empty() {
        out.push(format!(
            "{krate}：新成环模块 {}（基线 members 里没有；总数不变也红，防以环换环）",
            fresh.join("、")
        ));
    }
    // 没有回退、只是降了（或分量划分变了）：同样红，基线要回写成实测
    if out.is_empty() && m.sccs != e.members {
        out.push(format!(
            "{krate}：实测成环 {cyclic} / 最大 SCC {largest}，基线 {} / {}，分量与基线不符：基线只单向下降、始终等于实测，请按上面列出的分量回写（编排者跑 cargo xtask mod-cycles --write）",
            e.cyclic_modules, e.largest_scc
        ));
    }
    out
}

/// `--write`：已扫到的 crate 按实测改写（白名单沿用），没扫到的（目录不在）原样保留，没登记的补成 pending。
fn rewritten(b: &Baseline, measured: &[(&str, Measured)], at: &str) -> Baseline {
    let crates = SCAN_CRATES
        .iter()
        .map(|&krate| {
            let old = b.entry(krate);
            let entry = match measured.iter().find(|(name, _)| *name == krate) {
                Some((_, m)) => Entry {
                    cyclic_modules: m.cyclic(),
                    largest_scc: m.largest(),
                    members: m.sccs.clone(),
                    allow: old.map(|e| e.allow.clone()).unwrap_or_default(),
                    measured_at: at.to_string(),
                },
                None => old.cloned().unwrap_or_else(Entry::pending),
            };
            (krate.to_string(), entry)
        })
        .collect();
    Baseline {
        comment: b.comment.clone(),
        crates,
    }
}

fn json_str(s: &str) -> String {
    Value::String(s.to_string()).to_string()
}

/// prettier 的行宽（`.prettierrc` 的 `printWidth`）。
const PRINT_WIDTH: usize = 100;

/// 一个分量写成单行 json 数组：`["a", "b"]`。
fn flat_group(group: &[String]) -> String {
    let names: Vec<String> = group.iter().map(|n| json_str(n.as_str())).collect();
    format!("[{}]", names.join(", "))
}

/// 字符串数组的数组属性（`members` / `allow`）一整段，含行首缩进与末尾逗号（`comma` 为 `","` 或 `""`）。
///
/// `xtask/` 在 prettier `format:check` 的范围里，`--write` 写出的排版必须与 prettier（JSON、printWidth 100）
/// 的输出逐字一致，所以照它的规则排：
///   - 外层多于一项、且每一项都是至少两个元素的数组时一律展开（prettier 对「数组的数组」的强制换行）；
///   - 否则整段（连同末尾逗号）放得进一行就写一行，放不下就展开成每项一行；
///   - 展开后每个分量各自再判一次：放得下写一行，放不下每个模块名一行。
///
/// 模块名与键都是 ASCII 标识符，按字节数算列宽。
fn render_groups_prop(key: &str, groups: &[Vec<String>], indent: usize, comma: &str) -> String {
    let pad = " ".repeat(indent);
    let head = format!("{pad}{}: ", json_str(key));
    let flats: Vec<String> = groups.iter().map(|g| flat_group(g.as_slice())).collect();
    let one_line = format!("[{}]", flats.join(", "));
    let force_break = groups.len() > 1 && groups.iter().all(|g| g.len() > 1);
    if !force_break && head.len() + one_line.len() + comma.len() <= PRINT_WIDTH {
        return format!("{head}{one_line}{comma}");
    }
    let item_pad = " ".repeat(indent + 2);
    let name_pad = " ".repeat(indent + 4);
    let lines: Vec<String> = groups
        .iter()
        .zip(&flats)
        .enumerate()
        .map(|(i, (group, flat))| {
            let sep = if i + 1 < groups.len() { "," } else { "" };
            if item_pad.len() + flat.len() + sep.len() <= PRINT_WIDTH {
                format!("{item_pad}{flat}{sep}")
            } else {
                let names: Vec<String> = group
                    .iter()
                    .map(|n| format!("{name_pad}{}", json_str(n)))
                    .collect();
                format!("{item_pad}[\n{}\n{item_pad}]{sep}", names.join(",\n"))
            }
        })
        .collect();
    // 每项自带逗号（`sep`），这里只换行；旧写法 `join(",\n")` 会写出 `,,`，--write 写出的基线读不回
    format!("{head}[\n{}\n{pad}]{comma}", lines.join("\n"))
}

/// 写出整份基线（两格缩进，排版同 prettier，见 [`render_groups_prop`]；对象一律展开，prettier 保留展开；
/// `crates` 按 `b.crates` 的顺序）。
fn render_baseline(b: &Baseline) -> String {
    let entries: Vec<String> = b
        .crates
        .iter()
        .map(|(name, e)| {
            format!(
                "    {}: {{\n      \"cyclicModules\": {},\n      \"largestScc\": {},\n{}\n{}\n      \"measured\": {{\n        \"at\": {}\n      }}\n    }}",
                json_str(name),
                e.cyclic_modules,
                e.largest_scc,
                render_groups_prop("members", &e.members, 6, ","),
                render_groups_prop("allow", &e.allow, 6, ","),
                json_str(&e.measured_at)
            )
        })
        .collect();
    format!(
        "{{\n  \"$comment\": {},\n  \"crates\": {{\n{}\n  }}\n}}\n",
        json_str(&b.comment),
        entries.join(",\n")
    )
}

/// `--write` 缺省的 `measured.at`：HEAD 的短 SHA（xtask 不引时间库，日期由编排者需要时经 `--at` 写）。
fn default_at(root: &Path) -> String {
    match util::run_capture("git", &["rev-parse", "--short=8", "HEAD"], root, None, &[]) {
        Ok(out) => format!("{} 实测（cargo xtask mod-cycles --write）", out.trim()),
        Err(_) => "提交未知（git rev-parse 失败；cargo xtask mod-cycles --write）".to_string(),
    }
}

fn print_measured(krate: &str, m: &Measured) {
    let allowed = if m.allowed.is_empty() {
        String::new()
    } else {
        format!("；白名单环 {} 个（不计）", m.allowed.len())
    };
    println!(
        "[mod-cycles] {krate}：{} 个模块、{} 条边；成环 {} 个、最大 SCC {}{allowed}",
        m.modules,
        m.edges,
        m.cyclic(),
        m.largest()
    );
    for scc in &m.sccs {
        println!("  SCC({})：{}", scc.len(), scc.join(" "));
    }
    for scc in &m.allowed {
        println!("  白名单：{}", scc.join(" ↔ "));
    }
}

// ── 入口 ─────────────────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq)]
enum Mode {
    Check,
    Write { at: Option<String> },
}

fn parse_args(args: &[String]) -> Result<Mode, String> {
    let (mut check, mut write, mut at) = (false, false, None);
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--check" => check = true,
            "--write" => write = true,
            "--at" => {
                i += 1;
                let value = args
                    .get(i)
                    .filter(|v| !v.trim().is_empty())
                    .cloned()
                    .ok_or("--at 缺参数")?;
                at = Some(value);
            }
            other => return Err(format!("未知参数 {other}")),
        }
        i += 1;
    }
    if check && write {
        return Err("--check 与 --write 只能二选一".into());
    }
    if at.is_some() && !write {
        return Err("--at 只配 --write 用".into());
    }
    Ok(if write {
        Mode::Write { at }
    } else {
        Mode::Check
    })
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let mode = match parse_args(args) {
        Ok(m) => m,
        Err(msg) => {
            eprintln!("[mod-cycles] {msg}");
            eprintln!("{USAGE}");
            return Ok(ExitCode::from(2));
        }
    };
    let root = util::repo_root()?;
    let baseline = parse_baseline(&util::read_text(&root.join(BASELINE_FILE))?)?;
    let files = list_rust_files(&root)?;
    let mut problems = if mode == Mode::Check {
        baseline_problems(&baseline)
    } else {
        Vec::new()
    };
    let mut measured = Vec::new();
    for krate in SCAN_CRATES {
        let prefix = format!("crates/{krate}/src/");
        let mut sources = Vec::new();
        for rel in files.iter().filter(|rel| rel.starts_with(&prefix)) {
            sources.push((rel.clone(), util::read_text(&root.join(rel))?));
        }
        let Some(graph) = build_graph(krate, &sources) else {
            println!("[mod-cycles] {krate}：没有 {prefix}lib.rs，跳过");
            continue;
        };
        let entry = baseline.entry(krate);
        let allow: &[Vec<String>] = entry.map(|e| e.allow.as_slice()).unwrap_or(&[]);
        let m = measure(&graph, allow);
        print_measured(krate, &m);
        match entry {
            Some(e) if e.is_pending() => println!(
                "[mod-cycles] {krate}：基线 measured.at = \"pending\"（未实测），只报实测、不判红；编排者跑 cargo xtask mod-cycles --write 回写 cyclicModules {} / largestScc {}",
                m.cyclic(),
                m.largest()
            ),
            Some(e) => {
                let diffs = crate_problems(krate, e, &m);
                if mode == Mode::Check {
                    problems.extend(diffs);
                } else {
                    // 回写照写，但把与旧基线的差异打出来（调高必须是一次有意的、写进提交信息的决定）
                    for d in diffs {
                        println!("[mod-cycles] 回写前：{d}");
                    }
                }
            }
            // 没登记：--check 时 baseline_problems 已报
            None => {}
        }
        measured.push((krate, m));
    }
    if let Mode::Write { at } = &mode {
        let at = at.clone().unwrap_or_else(|| default_at(&root));
        let next = rewritten(&baseline, &measured, &at);
        std::fs::write(root.join(BASELINE_FILE), render_baseline(&next))?;
        println!("[mod-cycles] 已按实测回写 {BASELINE_FILE}（measured.at = {at}）");
        return Ok(ExitCode::SUCCESS);
    }
    if problems.is_empty() {
        println!("[mod-cycles] ok（与 {BASELINE_FILE} 一致）");
        return Ok(ExitCode::SUCCESS);
    }
    for p in &problems {
        eprintln!("[mod-cycles] ✖ {p}");
    }
    Ok(ExitCode::FAILURE)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `"a b c"` → `["a", "b", "c"]`。
    fn g(names: &str) -> Vec<String> {
        names.split_whitespace().map(String::from).collect()
    }

    /// `"a>b b>c x"`：有向边 a → b、b → c 与孤立节点 x。
    fn adj(spec: &str) -> BTreeMap<String, BTreeSet<String>> {
        let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for token in spec.split_whitespace() {
            match token.split_once('>') {
                Some((from, to)) => {
                    out.entry(to.to_string()).or_default();
                    out.entry(from.to_string())
                        .or_default()
                        .insert(to.to_string());
                }
                None => {
                    out.entry(token.to_string()).or_default();
                }
            }
        }
        out
    }

    fn refs(src: &str) -> Vec<String> {
        crate_refs(&Masked::new(src))
            .into_iter()
            .map(|(_, name)| name)
            .collect()
    }

    /// 由 `(src 下的相对路径, 源码)` 拼一个名为 hm-x 的 crate 并建图。
    fn graph_of(files: &[(&str, &str)]) -> ModGraph {
        let files: Vec<(String, String)> = files
            .iter()
            .map(|(path, src)| (format!("crates/hm-x/src/{path}"), src.to_string()))
            .collect();
        build_graph("hm-x", &files).unwrap()
    }

    fn entry(cyclic: usize, largest: usize, members: Vec<Vec<String>>, at: &str) -> Entry {
        Entry {
            cyclic_modules: cyclic,
            largest_scc: largest,
            members: normalize(members),
            allow: Vec::new(),
            measured_at: at.to_string(),
        }
    }

    fn measured(sccs: Vec<Vec<String>>) -> Measured {
        Measured {
            modules: 10,
            edges: 20,
            sccs: normalize(sccs),
            allowed: Vec::new(),
        }
    }

    fn args(v: &[&str]) -> Result<Mode, String> {
        parse_args(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    /// 注释、文档注释、嵌套块注释、字符串、原始串、字符字面量里的 `crate::` 都不算边。
    #[test]
    fn crate_paths_in_strings_and_comments_are_not_edges() {
        let src = r##"
// crate::a::f();
/// 例：`crate::b::g()`
/* crate::c /* 嵌套 crate::d */ crate::e */
const S: &str = "crate::f::h";
const R: &str = r#"use crate::g;"#;
const C: char = '{';
fn live() { crate::real::go(); }
"##;
        assert_eq!(refs(src), ["real"]);
    }

    /// `"\n}\n"` 与跨行字符串、字符字面量里的 `}` 不能提前结束 `#[cfg(test)]` 条目：测试模块里的
    /// `use crate::only_in_tests` 不算，模块之后的生产代码照算。
    #[test]
    fn braces_in_strings_do_not_shift_cfg_test_ranges() {
        let src = r#"
use crate::before;
#[cfg(test)]
mod tests {
    const ESCAPED: &str = "\n}\n";
    const REAL: &str = "
}
";
    const CH: char = '}';
    use crate::only_in_tests;
}
fn after() { crate::after::run(); }
"#;
        assert_eq!(refs(src), ["before", "after"]);
    }

    /// 分组 use 取组内每一项的首段（跨行、嵌套组、`as`、`self`、`*`）；`pub(crate)` 与 `pub(in crate::x)` 不算。
    #[test]
    fn grouped_use_takes_each_top_level_head() {
        let src = "use crate::{a, b::{c, d}, e::f as g, self};\n\
                   use crate::{\n    h,\n    i::*,\n    j::{self, k},\n};\n\
                   use crate::l::{m, n};\n\
                   pub(crate) fn p() {}\n\
                   pub(in crate::q) fn r() {}\n";
        assert_eq!(refs(src), ["a", "b", "e", "h", "i", "j", "l"]);
    }

    /// 节点以 lib.rs 顶层的生产 `mod` 为准：`#[cfg(test)]` 的、内联模块里嵌套的、注释 / 字符串里的不算，
    /// 平台 cfg 的照算；内联模块带花括号范围。
    #[test]
    fn lib_modules_skip_cfg_test_and_nested_declarations() {
        let lib = Masked::new(
            "pub mod a;\nmod b;\n#[cfg(windows)]\nmod win;\n\
             #[cfg(test)]\nmod test_support;\n#[cfg(test)]\nmod tests {\n    mod inner;\n}\n\
             pub mod types {\n    pub use x::*;\n    pub mod nested {}\n}\n\
             // mod commented;\nconst S: &str = \"mod quoted;\";\n",
        );
        let decls = top_level_mods(&lib);
        let names: Vec<&str> = decls.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["a", "b", "win", "types"]);
        assert!(decls[..3].iter().all(|d| d.inline.is_none()));
        assert!(decls[3].inline.is_some());
    }

    #[test]
    fn file_roles_follow_the_first_path_segment() {
        assert_eq!(file_role("lib.rs"), FileRole::Root);
        assert_eq!(file_role("main.rs"), FileRole::OtherCrate);
        assert_eq!(file_role("bin/reader.rs"), FileRole::OtherCrate);
        assert_eq!(file_role("app.rs"), FileRole::Module("app".into()));
        assert_eq!(
            file_role("ipc/shell/mod.rs"),
            FileRole::Module("ipc".into())
        );
    }

    /// 整个 crate 建图：子目录文件归顶层模块、内联模块按范围归属、测试文件与 cfg(test) 行跳过、
    /// 自环与非模块名不算。
    #[test]
    fn crate_graph_follows_lib_modules_and_file_roles() {
        let graph = graph_of(&[
            (
                "lib.rs",
                "pub mod a;\npub mod b;\npub mod c;\npub mod shim {\n    pub use crate::a::X;\n}\n\
                 #[cfg(test)]\nmod test_support;\npub fn root() { crate::c::go(); }\n",
            ),
            (
                "a.rs",
                "use crate::b::Y;\nuse crate::a::itself;\nuse crate::nope::Z;\n\
                 #[cfg(test)]\nuse crate::c::only_tests;\n#[cfg(test)]\nmod a_tests;\n",
            ),
            ("a/a_tests.rs", "use crate::c::go;\n"),
            ("b/mod.rs", "pub mod deep;\n"),
            (
                "b/deep.rs",
                "fn f() { crate::a::X::new(); let _ = crate::shim::X; }\n",
            ),
            ("c.rs", "pub fn go() {}\n"),
            ("test_support.rs", "use crate::a::X;\n"),
        ]);
        assert_eq!(graph.adj, adj("a>b b>a b>shim shim>a c"));
        assert_eq!(graph.edge_count(), 4);
        assert_eq!(cycles(&graph.adj), vec![g("a b shim")]);
    }

    /// Tarjan：每个环恰好报一次；单节点（含自环）不算环；回边把两个环并成一个。
    #[test]
    fn tarjan_finds_each_cycle_once() {
        let two = adj("a>b b>c c>a c>d d>e e>d e>f f>f x");
        assert_eq!(cycles(&two), vec![g("a b c"), g("d e")]);
        assert!(cycles(&adj("x>y y>z")).is_empty());
        let joined = adj("a>b b>a c>d d>c b>c d>a");
        assert_eq!(cycles(&joined), vec![g("a b c d")]);
    }

    /// 白名单只豁免与之恰好相同的分量；还在大分量里时不起作用。
    #[test]
    fn allow_only_exempts_an_exactly_matching_cycle() {
        let allow = vec![g("overlay windows")];
        let big = measure(
            &ModGraph {
                adj: adj("app>windows windows>overlay overlay>app"),
            },
            &allow,
        );
        assert_eq!(big.sccs, vec![g("app overlay windows")]);
        assert!(big.allowed.is_empty());
        let left = measure(
            &ModGraph {
                adj: adj("app>windows windows>overlay overlay>windows"),
            },
            &allow,
        );
        assert!(left.sccs.is_empty());
        assert_eq!(left.allowed, vec![g("overlay windows")]);
        assert_eq!((left.cyclic(), left.largest()), (0, 0));
    }

    /// 判红：相同不红；① 升红；② 以环换环（总数不变）红；③ 降了 / 划分变了也红并给出回写的数；pending 不判。
    #[test]
    fn ratchet_reds_on_rise_swap_and_drop() {
        let base = entry(5, 3, vec![g("a b c"), g("d e")], "abc12345");
        assert!(crate_problems("hm-x", &base, &measured(vec![g("e d"), g("c b a")])).is_empty());

        let up = crate_problems("hm-x", &base, &measured(vec![g("a b c d e")]));
        assert_eq!(up.len(), 1, "{up:?}");
        assert!(up[0].contains("最大 SCC 5 个模块，基线 3"), "{up:?}");

        let swap = crate_problems("hm-x", &base, &measured(vec![g("a b c"), g("d f")]));
        assert_eq!(swap.len(), 1, "{swap:?}");
        assert!(swap[0].contains("新成环模块 f"), "{swap:?}");

        let down = crate_problems("hm-x", &base, &measured(vec![g("a b c")]));
        assert_eq!(down.len(), 1, "{down:?}");
        assert!(
            down[0].contains("实测成环 3 / 最大 SCC 3，基线 5 / 3") && down[0].contains("--write"),
            "{down:?}"
        );

        let split = crate_problems("hm-x", &base, &measured(vec![g("a b"), g("c d e")]));
        assert_eq!(split.len(), 1, "{split:?}");
        assert!(split[0].contains("分量与基线不符"), "{split:?}");

        let pending = entry(30, 28, Vec::new(), PENDING);
        assert!(crate_problems("hm-x", &pending, &measured(vec![g("a b c d e f")])).is_empty());
    }

    /// 写出的基线能原样读回；自洽的不报，两个数与 members 不符、白名单环写进 members、漏登记 crate 都报。
    #[test]
    fn baseline_round_trips_and_self_checks() {
        let mut b = Baseline {
            comment: "说明 \"引号\"".to_string(),
            crates: SCAN_CRATES
                .iter()
                .map(|k| (k.to_string(), Entry::pending()))
                .collect(),
        };
        b.crates[0].1 = Entry {
            cyclic_modules: 5,
            largest_scc: 3,
            members: vec![g("a b c"), g("d e")],
            allow: vec![g("overlay windows")],
            measured_at: "abc12345".to_string(),
        };
        assert_eq!(parse_baseline(&render_baseline(&b)).unwrap(), b);
        assert_eq!(baseline_problems(&b), Vec::<String>::new());

        let mut bad = b.clone();
        bad.crates[0].1.cyclic_modules = 4;
        bad.crates[0].1.members.push(g("overlay windows"));
        bad.crates.pop();
        let problems = baseline_problems(&bad);
        assert!(problems.iter().any(|p| p.contains("不符")), "{problems:?}");
        assert!(
            problems.iter().any(|p| p.contains("出现了白名单环")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.contains("缺 crates.hm-memory")),
            "{problems:?}"
        );
    }

    /// `--write`：扫到的按实测改写、白名单沿用；没扫到的保留原条目。
    #[test]
    fn write_takes_measurements_and_keeps_the_rest() {
        let mut b = Baseline {
            comment: "c".to_string(),
            crates: SCAN_CRATES
                .iter()
                .map(|k| (k.to_string(), Entry::pending()))
                .collect(),
        };
        b.crates[0].1.allow = vec![g("overlay windows")];
        let m = measured(vec![g("a b c")]);
        let next = rewritten(&b, &[("hm-app", m)], "abc12345 实测");
        let app = next.entry("hm-app").unwrap();
        assert_eq!(
            (
                app.cyclic_modules,
                app.largest_scc,
                app.measured_at.as_str()
            ),
            (3, 3, "abc12345 实测")
        );
        assert_eq!(app.members, vec![g("a b c")]);
        assert_eq!(app.allow, vec![g("overlay windows")]);
        assert_eq!(next.entry("hm-domain"), Some(&Entry::pending()));
        assert_eq!(baseline_problems(&next), Vec::<String>::new());
    }

    #[test]
    fn args_rules() {
        assert_eq!(args(&[]), Ok(Mode::Check));
        assert_eq!(args(&["--check"]), Ok(Mode::Check));
        assert_eq!(args(&["--write"]), Ok(Mode::Write { at: None }));
        assert_eq!(
            args(&["--write", "--at", "abc 实测"]),
            Ok(Mode::Write {
                at: Some("abc 实测".to_string())
            })
        );
        assert!(args(&["--check", "--write"]).is_err());
        assert!(args(&["--at", "x"]).is_err());
        assert!(args(&["--write", "--at"]).is_err());
        assert!(args(&["--bogus"]).is_err());
    }

    /// 仓库里的基线文件能解析、口径自洽，登记的 crate 恰为扫描清单（数字由编排者 `--write` 实测回写，
    /// 这里不当黄金值）。
    #[test]
    fn repo_baseline_file_is_valid() {
        let root = util::repo_root().unwrap();
        let b = parse_baseline(&util::read_text(&root.join(BASELINE_FILE)).unwrap()).unwrap();
        assert_eq!(baseline_problems(&b), Vec::<String>::new());
        let names: Vec<&str> = b.crates.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, SCAN_CRATES);
    }
}
