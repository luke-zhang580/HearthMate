//! `scripts/check-ui-size.mjs` 的移植（r13-size-ratchet，R12-X1 / r11 NEW-02）：hm-ui 两个 wasm 包的体积门禁。
//!
//! 读同一份预算 `crates/hm-ui/size-budget.json` 与产物目录 `crates/hm-ui/dist`，规则、输出文本与退出码照抄 JS 版
//! （规则全文见 JS 版头注释）：产物断言（各包 wasm 与伴随文件恰好一个）、量法 GNU `gzip -9 -n -c` 的输出字节数、
//! wasm 里残留构建机绝对路径即不作数、超上限红 / ≥ warnRatio 预警 / 较 last 涨超步长预警、低于上限超过步长时
//! 提示下调（`--update` 自动下调并改写 last）、max 只能经 history 追加条目改动（上调须 reason + approvedBy）、
//! `--base <提交>` 核 history 只许追加；跟主窗开关走（R13-X1）：主窗是 TS（回退）时校验完预算即跳过、退出 0，`--force`
//! 照量（开关判定见 [`crate::main_window`]）。
//!
//! 为什么不让 xtask 直接调 JS 版：xtask 是脚本迁到 Rust 的去处（批 0 ④，迁完删 node 依赖），判定逻辑必须在 Rust
//! 里有一份；两份的一致性由三处保证——
//!   1. 常量与 JS 源码对拍（`js_consts`，同 r13-xtask ③）；
//!   2. 判定 / 文案走跨语言向量 `src/test/fixtures/ui-size-vectors.json`（`src/test/uiSizeBudget.test.ts` 读同一份）；
//!   3. `scripts/xtask-parity.sh` 的 ui-size 用例两版对跑、逐字节比输出与 `--update` 写回的文件。
//!
//! 与 JS 版的差别只在环境异常时的报错文字（gzip 中途失败：JS 是未捕获异常的栈，这里是 `[xtask ui-size] …`）。
//! 写回用 `serde_json::to_string_pretty`（工作区开了 `preserve_order`，键序保持），与 `JSON.stringify(…, null, 2)`
//! 对这份文件（对象 / 对象数组 / 整数 / 小数 / 字符串 / null）逐字节相同。

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf, MAIN_SEPARATOR_STR};
use std::process::{Command, ExitCode, Stdio};

use regex::Regex;
use serde_json::{Map, Value};

use crate::util;

/// 预算文件与产物目录（相对仓库根）。
const BUDGET_FILE: &str = "crates/hm-ui/size-budget.json";
const DIST_DIR: &str = "crates/hm-ui/dist";
/// 唯一支持的量法（预算文件 `method.id`）。
const METHOD_ID: &str = "gnu-gzip-9n";
/// 量法的 gzip 参数（其后接文件路径，读标准输出的字节数）。
const GZIP_ARGS: [&str; 3] = ["-9", "-n", "-c"];
/// 上调 / 初设条目的 `reason` 最少字数（码点数，去掉首尾空白）。
const MIN_REASON_CHARS: usize = 8;
/// 路径前缀映射的目标（`scripts/build-ui.mjs` 的同名常量）。
const REMAP_REPO: &str = "/hm";
const REMAP_CARGO_HOME: &str = "/cargo";
const REMAP_RUSTUP_HOME: &str = "/rustup";

const TAG: &str = "[ui-size]";

// ── JS 语义小件 ──────────────────────────────────────────────────────────────────

/// `Number.isSafeInteger(v) && v > 0`。
fn pos_int(v: Option<&Value>) -> Option<u64> {
    let x = v?.as_f64()?;
    let ok = x.is_finite() && x.fract() == 0.0 && x > 0.0 && x <= 9_007_199_254_740_991.0;
    // 上面已限定为不超过 2^53 − 1 的正整数，转换无损
    ok.then_some(x as u64)
}

/// `typeof v === 'string' && v.trim() !== ''`。
fn is_text(v: Option<&Value>) -> bool {
    matches!(v, Some(Value::String(s)) if !util::js_trim(s).is_empty())
}

fn iso_date_re() -> Regex {
    util::js_re(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}$")
}

fn is_iso_date(v: Option<&Value>) -> bool {
    matches!(v, Some(Value::String(s)) if iso_date_re().is_match(s))
}

/// 以 `^` 开头、`$` 结尾且能编译的正则源码 → Regex；否则 None。
fn anchored_regex(v: Option<&Value>) -> Option<Regex> {
    let Some(Value::String(src)) = v else {
        return None;
    };
    if !src.starts_with('^') || !src.ends_with('$') {
        return None;
    }
    Regex::new(src).ok()
}

/// JSON 数值与整数相等（JS `===`：`1` 与 `1.0` 相等，字符串 / 布尔不等）。
fn num_eq(v: Option<&Value>, n: u64) -> bool {
    v.and_then(Value::as_f64).is_some_and(|x| x == n as f64)
}

fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

// ── 预算文件校验 ─────────────────────────────────────────────────────────────────

fn package_problems(name: &str, pkg: &Value, round_to: Option<u64>) -> Vec<String> {
    let at = format!("packages.{name}");
    let Value::Object(pkg) = pkg else {
        return vec![format!("{at} 应是对象")];
    };
    let mut out = Vec::new();
    if !is_text(pkg.get("label")) {
        out.push(format!("{at}.label 应是非空字符串"));
    }
    if anchored_regex(pkg.get("wasm")).is_none() {
        out.push(format!("{at}.wasm 应是以 ^ 开头、以 $ 结尾的合法正则"));
    }
    match pkg.get("companions") {
        Some(Value::Array(items)) => {
            for (i, c) in items.iter().enumerate() {
                let obj = c.as_object();
                if obj.is_none() || anchored_regex(c.get("file")).is_none() {
                    out.push(format!(
                        "{at}.companions[{i}].file 应是以 ^ 开头、以 $ 结尾的合法正则"
                    ));
                }
                if obj.is_none() || !is_text(c.get("why")) {
                    out.push(format!("{at}.companions[{i}].why 应是非空字符串"));
                }
            }
        }
        _ => out.push(format!("{at}.companions 应是数组")),
    }
    for key in ["max", "step", "margin"] {
        if pos_int(pkg.get(key)).is_none() {
            out.push(format!("{at}.{key} 应是正整数"));
        }
    }
    if let (Some(step), Some(margin), Some(round_to)) = (
        pos_int(pkg.get("step")),
        pos_int(pkg.get("margin")),
        round_to,
    ) {
        if !(round_to..=step).contains(&margin) {
            out.push(format!(
                "{at}.margin 应满足 roundTo ≤ margin ≤ step（下调后的上限不低于实测，也不会立刻再触发下调）"
            ));
        }
    }
    if let Some(last) = pkg.get("last") {
        if last.is_object() {
            for key in ["gz", "raw"] {
                if pos_int(last.get(key)).is_none() {
                    out.push(format!("{at}.last.{key} 应是正整数"));
                }
            }
            if !is_iso_date(last.get("date")) {
                out.push(format!("{at}.last.date 应是 YYYY-MM-DD"));
            }
            if !is_text(last.get("commit")) {
                out.push(format!("{at}.last.commit 应是非空字符串"));
            }
        } else {
            out.push(format!("{at}.last 应是对象"));
        }
    }
    out
}

/// 一条 history 的改动方向与理由检查（JS 版 `historyProblems` 循环体的后半段）。
fn entry_kind_problems(at: &str, h: &Map<String, Value>, to: Option<u64>) -> Vec<String> {
    let mut out = Vec::new();
    let from_v = h.get("from");
    let from = pos_int(from_v);
    let raise =
        matches!(from_v, Some(Value::Null)) || matches!((from, to), (Some(f), Some(t)) if t > f);
    if raise {
        let reason_ok = matches!(h.get("reason"), Some(Value::String(s))
            if util::js_trim(s).chars().count() >= MIN_REASON_CHARS);
        if !reason_ok {
            out.push(format!(
                "{at} 是上调 / 初设：reason 至少 {MIN_REASON_CHARS} 个字（写清为什么必须放宽）"
            ));
        }
        if !is_text(h.get("approvedBy")) {
            out.push(format!(
                "{at} 是上调 / 初设：approvedBy 不能为空（写谁批准的）"
            ));
        }
    } else if let (Some(f), Some(t)) = (from, to) {
        if t == f {
            out.push(format!("{at} 的 from 与 to 相同（不是改动）"));
        } else if !is_text(h.get("reason")) {
            out.push(format!("{at}.reason 不能为空"));
        }
    }
    out
}

fn history_problems(history: Option<&Value>, packages: &Map<String, Value>) -> Vec<String> {
    let Some(Value::Array(items)) = history else {
        return vec!["history 应是数组".to_string()];
    };
    let mut out = Vec::new();
    // 包名 → 该包最近一条的 `to`（那条的 `to` 不合法时为 None）
    let mut last_to: HashMap<String, Option<u64>> = HashMap::new();
    let mut prev_date = String::new();
    for (i, h) in items.iter().enumerate() {
        let at = format!("history[{i}]");
        let Value::Object(h) = h else {
            out.push(format!("{at} 应是对象"));
            continue;
        };
        match h.get("date") {
            Some(Value::String(d)) if iso_date_re().is_match(d) => {
                if d.as_str() < prev_date.as_str() {
                    out.push(format!(
                        "{at}.date 早于上一条（history 只许按时间顺序追加）"
                    ));
                }
                prev_date.clone_from(d);
            }
            _ => out.push(format!("{at}.date 应是 YYYY-MM-DD")),
        }
        let name = match h.get("package") {
            Some(Value::String(n)) if packages.contains_key(n) => n.clone(),
            _ => {
                out.push(format!("{at}.package 不是 packages 里的包"));
                continue;
            }
        };
        let to = pos_int(h.get("to"));
        if to.is_none() {
            out.push(format!("{at}.to 应是正整数"));
        }
        match last_to.get(&name) {
            None => {
                if !matches!(h.get("from"), Some(Value::Null)) {
                    out.push(format!("{at}.from 应为 null（{name} 的第一条是初设）"));
                }
            }
            Some(Some(prev)) => {
                if !num_eq(h.get("from"), *prev) {
                    out.push(format!("{at}.from 应等于 {name} 上一条的 to（{prev}）"));
                }
            }
            Some(None) => {}
        }
        out.extend(entry_kind_problems(&at, h, to));
        last_to.insert(name, to);
    }
    for name in util::js_object_keys(packages) {
        let Some(max) = pos_int(packages[name].get("max")) else {
            continue;
        };
        match last_to.get(name) {
            None => out.push(format!(
                "packages.{name}.max 没有来历：history 里没有 {name} 的条目"
            )),
            Some(Some(to)) if *to != max => out.push(format!(
                "packages.{name}.max（{max}）与 history 里 {name} 最后一条的 to（{to}）不一致：\
                 改上限只能追加 history 条目，上调写 reason + approvedBy"
            )),
            Some(_) => {}
        }
    }
    out
}

/// 预算文件（已解析）的问题清单，空 = 合法。
fn validate_budget(raw: &Value) -> Vec<String> {
    let Value::Object(raw) = raw else {
        return vec!["预算文件顶层不是对象".to_string()];
    };
    let mut out = Vec::new();
    let method_ok = matches!(raw.get("method"), Some(Value::Object(m))
        if m.get("id").and_then(Value::as_str) == Some(METHOD_ID));
    if !method_ok {
        out.push(format!(
            "method.id 不是 \"{METHOD_ID}\"（只支持这一种量法：GNU gzip -9 -n 的输出字节数）"
        ));
    }
    let ratio_ok = matches!(raw.get("warnRatio"), Some(Value::Number(n))
        if n.as_f64().is_some_and(|r| r > 0.0 && r <= 1.0));
    if !ratio_ok {
        out.push("warnRatio 应是 (0, 1] 之间的数".to_string());
    }
    let round_to = pos_int(raw.get("roundTo"));
    if round_to.is_none() {
        out.push("roundTo 应是正整数".to_string());
    }
    let packages = match raw.get("packages") {
        Some(Value::Object(p)) if !p.is_empty() => p,
        _ => {
            out.push("packages 应是非空对象".to_string());
            return out;
        }
    };
    for name in util::js_object_keys(packages) {
        out.extend(package_problems(name, &packages[name], round_to));
    }
    out.extend(history_problems(raw.get("history"), packages));
    out
}

// ── 产物断言 / 路径残留 ──────────────────────────────────────────────────────────

struct Artifacts {
    /// 按预算里包的顺序：（包名, 恰好一个匹配时的 wasm 文件名）。
    files: Vec<(String, Option<String>)>,
    problems: Vec<String>,
}

/// dist 顶层文件名（已排序）→ 各包 wasm 与产物断言问题；只对合法预算调用。
fn find_artifacts(names: &[String], budget: &Value) -> Artifacts {
    let mut files = Vec::new();
    let mut problems = Vec::new();
    let Some(packages) = budget.get("packages").and_then(Value::as_object) else {
        return Artifacts { files, problems };
    };
    for name in util::js_object_keys(packages) {
        let pkg = &packages[name];
        let label = str_of(pkg, "label");
        let mut pick = |pattern: &str, what: &str| -> Option<String> {
            let re = Regex::new(pattern).ok()?;
            let hits: Vec<&String> = names.iter().filter(|n| re.is_match(n)).collect();
            if hits.len() == 1 {
                return Some(hits[0].clone());
            }
            let list = if hits.is_empty() {
                String::new()
            } else {
                let joined: Vec<&str> = hits.iter().map(|s| s.as_str()).collect();
                format!("：{}", joined.join("、"))
            };
            problems.push(format!(
                "{label}：匹配 {pattern} 的文件应恰好 1 个（{what}），实得 {} 个{list}",
                hits.len()
            ));
            None
        };
        let wasm = pick(str_of(pkg, "wasm"), "wasm");
        if let Some(Value::Array(companions)) = pkg.get("companions") {
            for c in companions {
                pick(str_of(c, "file"), str_of(c, "why"));
            }
        }
        files.push((name.to_string(), wasm));
    }
    Artifacts { files, problems }
}

/// `needle` 在 `hay` 里不重叠出现的次数。
fn count_occurrences(hay: &[u8], needle: &[u8]) -> usize {
    let Some(&first) = needle.first() else {
        return 0;
    };
    let mut n = 0;
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        if hay[i] == first && hay[i..].starts_with(needle) {
            n += 1;
            i += needle.len();
        } else {
            i += 1;
        }
    }
    n
}

/// wasm 里残留的构建机绝对路径（搜「源路径 + 分隔符」）。
fn leak_problems(
    label: &str,
    file: &str,
    bytes: &[u8],
    prefixes: &[(String, &'static str)],
    sep: &str,
) -> Vec<String> {
    let mut out = Vec::new();
    for (from, _) in prefixes {
        let needle = format!("{from}{sep}");
        let n = count_occurrences(bytes, needle.as_bytes());
        if n > 0 {
            out.push(format!(
                "{label} {file} 内嵌了构建机绝对路径「{needle}」{n} 处：不是经 scripts/build-ui.mjs\
                 （release 档 --remap-path-prefix）构建的产物，体积含路径噪声，不作数"
            ));
        }
    }
    out
}

/// 构建机绝对路径 → 固定前缀（`scripts/build-ui.mjs` 的 `remapPrefixes`）：同一目录只留第一条，按 `from` 的
/// 长度（UTF-16 码元数，与 JS `.length` 同口径）升序稳定排序。入参是已解析好的目录（None = 取不到）。
fn remap_prefixes(
    root: String,
    cargo_home: Option<String>,
    rustup_home: Option<String>,
) -> Vec<(String, &'static str)> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (from, to) in [
        (Some(root), REMAP_REPO),
        (cargo_home, REMAP_CARGO_HOME),
        (rustup_home, REMAP_RUSTUP_HOME),
    ] {
        let Some(from) = from.filter(|f| !f.is_empty()) else {
            continue;
        };
        if seen.insert(from.clone()) {
            out.push((from, to));
        }
    }
    out.sort_by_key(|(from, _)| from.encode_utf16().count());
    out
}

/// 本机的映射表：仓库根、`$CARGO_HOME`（缺省 `<家目录>/.cargo`）、`$RUSTUP_HOME`（缺省 `<家目录>/.rustup`）；
/// 家目录 Windows 取 `USERPROFILE`、其余取 `HOME`（cargo / rustup 同口径）。
fn local_prefixes(root: &Path) -> crate::Result<Vec<(String, &'static str)>> {
    let env = |key: &str| std::env::var_os(key).filter(|v| !v.is_empty());
    let home = env(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    let dir_of = |key: &str, fallback: &str| -> crate::Result<Option<String>> {
        if let Some(explicit) = env(key) {
            let resolved = util::resolve_path(&explicit.to_string_lossy())?;
            return Ok(Some(resolved.to_string_lossy().into_owned()));
        }
        Ok(home.as_ref().map(|h| {
            let joined: PathBuf = Path::new(h).join(fallback).components().collect();
            joined.to_string_lossy().into_owned()
        }))
    };
    Ok(remap_prefixes(
        root.to_string_lossy().into_owned(),
        dir_of("CARGO_HOME", ".cargo")?,
        dir_of("RUSTUP_HOME", ".rustup")?,
    ))
}

// ── 判定 / 下调 / 写回 ───────────────────────────────────────────────────────────

/// 一个包的实测。
struct Measure {
    file: String,
    gz: u64,
    raw: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    Info,
    Warn,
    Error,
}

/// 下调提案（max − gz > step 的包）。
#[derive(Debug, PartialEq, Eq)]
struct Proposal {
    name: String,
    from: u64,
    to: u64,
}

/// 下调后的上限：实测 + 余量，按 roundTo 向下取整。
fn lower_target(gz: u64, margin: u64, round_to: u64) -> u64 {
    (gz + margin) / round_to * round_to
}

/// 合法预算里一个包的数值字段（校验过，取不到按 0）。
fn num(v: &Value, key: &str) -> u64 {
    pos_int(v.get(key)).unwrap_or(0)
}

fn pct(part: u64, whole: u64) -> String {
    util::js_to_fixed((part as f64 / whole as f64) * 100.0, 1)
}

/// 各包的下调提案（按预算里包的顺序）。
fn propose(budget: &Value, measured: &HashMap<String, Measure>) -> Vec<Proposal> {
    let round_to = num(budget, "roundTo");
    let mut out = Vec::new();
    let Some(packages) = budget.get("packages").and_then(Value::as_object) else {
        return out;
    };
    for name in util::js_object_keys(packages) {
        let pkg = &packages[name];
        let Some(m) = measured.get(name) else {
            continue;
        };
        let (max, step) = (num(pkg, "max"), num(pkg, "step"));
        if max > m.gz && max - m.gz > step {
            out.push(Proposal {
                name: name.to_string(),
                from: max,
                to: lower_target(m.gz, num(pkg, "margin"), round_to),
            });
        }
    }
    out
}

/// 判定 → 按包顺序的输出行（不带 `[ui-size]` 前缀）。没有实测的包跳过。
fn evaluate(budget: &Value, measured: &HashMap<String, Measure>) -> Vec<(Level, String)> {
    let mut lines = Vec::new();
    let warn_ratio = budget
        .get("warnRatio")
        .and_then(Value::as_f64)
        .unwrap_or(1.0);
    let ratio_pct = util::js_number_string((warn_ratio * 1000.0).round() / 10.0);
    let round_to = num(budget, "roundTo");
    let Some(packages) = budget.get("packages").and_then(Value::as_object) else {
        return lines;
    };
    for name in util::js_object_keys(packages) {
        let pkg = &packages[name];
        let Some(Measure { file, gz, raw }) = measured.get(name) else {
            continue;
        };
        let (gz, raw) = (*gz, *raw);
        let label = str_of(pkg, "label");
        let (max, step, margin) = (num(pkg, "max"), num(pkg, "step"), num(pkg, "margin"));
        let share = pct(gz, max);
        lines.push((
            Level::Info,
            format!("{label} {file}：gz {gz} B / 上限 {max} B（{share}%；raw {raw} B）"),
        ));
        if gz > max {
            lines.push((
                Level::Error,
                format!(
                    "超上限：{label} gz {gz} B > 上限 {max} B（超出 {} B）。上限只降不升：先削减；\
                     确需放宽，在 {BUDGET_FILE} 的 history 追加一条上调（reason + approvedBy）并改 max",
                    gz - max
                ),
            ));
        } else if gz as f64 >= warn_ratio * max as f64 {
            lines.push((
                Level::Warn,
                format!(
                    "预警：{label} 已到上限的 {share}%（≥ {ratio_pct}%），余量 {} B",
                    max - gz
                ),
            ));
        }
        if let Some(last) = pkg.get("last").filter(|l| l.is_object()) {
            let last_gz = num(last, "gz");
            if gz > last_gz && gz - last_gz > step {
                lines.push((
                    Level::Warn,
                    format!(
                        "预警：{label} 比登记的上次实测（{}，{}，gz {last_gz} B）增长 {} B，超过步长 {step} B",
                        str_of(last, "commit"),
                        str_of(last, "date"),
                        gz - last_gz
                    ),
                ));
            }
        }
        if max > gz && max - gz > step {
            let to = lower_target(gz, margin, round_to);
            lines.push((
                Level::Info,
                format!(
                    "可下调：{label} 比上限低 {} B（> 步长 {step} B）；--update 把上限下调到 {to} B\
                     （实测 + 余量 {margin} B，按 {round_to} B 向下取整）",
                    max - gz
                ),
            ));
        }
    }
    lines
}

/// `--update`：按棘轮下调、追加 history、改写 `last`；返回新预算（不改入参）与改动说明。
fn apply_update(
    budget: &Value,
    measured: &HashMap<String, Measure>,
    date: &str,
    commit: &str,
) -> (Value, Vec<String>) {
    let mut next = budget.clone();
    let mut changes = Vec::new();
    let round_to = num(budget, "roundTo");
    let lowered: HashMap<String, Proposal> = propose(budget, measured)
        .into_iter()
        .map(|p| (p.name.clone(), p))
        .collect();
    let names: Vec<String> = budget
        .get("packages")
        .and_then(Value::as_object)
        .map(|p| {
            util::js_object_keys(p)
                .into_iter()
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut new_entries = Vec::new();
    if let Some(packages) = next.get_mut("packages").and_then(Value::as_object_mut) {
        for name in &names {
            let (Some(m), Some(Value::Object(pkg))) = (measured.get(name), packages.get_mut(name))
            else {
                continue;
            };
            if let Some(p) = lowered.get(name) {
                let margin = pos_int(pkg.get("margin")).unwrap_or(0);
                let mut entry = Map::new();
                entry.insert("date".into(), Value::from(date));
                entry.insert("package".into(), Value::from(name.as_str()));
                entry.insert("from".into(), Value::from(p.from));
                entry.insert("to".into(), Value::from(p.to));
                entry.insert(
                    "reason".into(),
                    Value::from(format!(
                        "棘轮下调：实测 {} B + 余量 {margin} B，按 {round_to} B 向下取整",
                        m.gz
                    )),
                );
                entry.insert("commit".into(), Value::from(commit));
                new_entries.push(Value::Object(entry));
                let label = pkg.get("label").and_then(Value::as_str).unwrap_or("");
                changes.push(format!("已下调：{label} 上限 {} → {} B", p.from, p.to));
                pkg.insert("max".into(), Value::from(p.to));
            }
            let mut last = Map::new();
            last.insert("gz".into(), Value::from(m.gz));
            last.insert("raw".into(), Value::from(m.raw));
            last.insert("date".into(), Value::from(date));
            last.insert("commit".into(), Value::from(commit));
            pkg.insert("last".into(), Value::Object(last));
        }
    }
    if let Some(history) = next.get_mut("history").and_then(Value::as_array_mut) {
        history.extend(new_entries);
    }
    (next, changes)
}

/// 写回格式（= `JSON.stringify(…, null, 2)` + 换行）。
fn serialize_budget(budget: &Value) -> crate::Result<String> {
    Ok(format!("{}\n", serde_json::to_string_pretty(budget)?))
}

/// JSON 值相等（对象不看键序；数值按 JS `===` 比）。
fn json_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| json_equal(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| json_equal(v, w)))
        }
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

/// 新旧比较：`base` 是 `--base` 提交里的预算（可能形状不对），`cur` 是已校验的当前预算 → （errors, infos）。
fn compare_with_base(base: &Value, cur: &Value, rev: &str) -> (Vec<String>, Vec<String>) {
    let mut errors = Vec::new();
    let mut infos = Vec::new();
    let (Some(Value::Object(bp)), Some(Value::Array(bh))) =
        (base.get("packages"), base.get("history"))
    else {
        infos.push(format!("基线 {rev} 的预算文件形状不对，跳过新旧比较"));
        return (errors, infos);
    };
    let empty_map = Map::new();
    let cp = cur
        .get("packages")
        .and_then(Value::as_object)
        .unwrap_or(&empty_map);
    let empty_list = Vec::new();
    let ch = cur
        .get("history")
        .and_then(Value::as_array)
        .unwrap_or(&empty_list);
    for name in util::js_object_keys(bp) {
        if !cp.contains_key(name) {
            errors.push(format!("相对 {rev}：删掉了包 {name}"));
        }
    }
    if ch.len() < bh.len() {
        errors.push(format!(
            "相对 {rev}：history 少了 {} 条（只许追加）",
            bh.len() - ch.len()
        ));
    } else {
        for (i, (b, c)) in bh.iter().zip(ch).enumerate() {
            if !json_equal(b, c) {
                errors.push(format!("相对 {rev}：history[{i}] 被改动（只许追加）"));
            }
        }
    }
    for name in util::js_object_keys(bp) {
        let b = &bp[name];
        let (Some(bmax), Some(c)) = (
            pos_int(b.get("max")).filter(|_| b.is_object()),
            cp.get(name),
        ) else {
            continue;
        };
        let cmax = num(c, "max");
        let label = str_of(c, "label");
        match cmax.cmp(&bmax) {
            Ordering::Greater => infos.push(format!(
                "相对 {rev}：{label} 上限 {bmax} → {cmax} B（上调）"
            )),
            Ordering::Less => infos.push(format!(
                "相对 {rev}：{label} 上限 {bmax} → {cmax} B（下调）"
            )),
            Ordering::Equal => {}
        }
    }
    if ch.len() > bh.len() {
        infos.push(format!(
            "相对 {rev}：history 追加 {} 条",
            ch.len() - bh.len()
        ));
    }
    (errors, infos)
}

// ── 命令行与主流程 ───────────────────────────────────────────────────────────────

#[derive(Debug, Default, PartialEq, Eq)]
struct Opts {
    dist: Option<String>,
    budget: Option<String>,
    base: Option<String>,
    update: bool,
    date: Option<String>,
    commit: Option<String>,
    force: bool,
}

fn parse_cli(args: &[String]) -> Result<Opts, String> {
    let mut opts = Opts::default();
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        if flag == "--update" {
            opts.update = true;
            i += 1;
            continue;
        }
        if flag == "--force" {
            opts.force = true;
            i += 1;
            continue;
        }
        let slot = match flag {
            "--dist" => &mut opts.dist,
            "--budget" => &mut opts.budget,
            "--base" => &mut opts.base,
            "--date" => &mut opts.date,
            "--commit" => &mut opts.commit,
            _ => return Err(format!("未知参数 {flag}")),
        };
        let Some(value) = args.get(i + 1) else {
            return Err(format!("{flag} 缺值"));
        };
        *slot = Some(value.clone());
        i += 2;
    }
    if let Some(date) = &opts.date {
        if !iso_date_re().is_match(date) {
            return Err("--date 应是 YYYY-MM-DD".to_string());
        }
    }
    Ok(opts)
}

/// R13-X1：主窗开关 → 要不要量（JS 版 `mainWindowSkip`）。主窗是 TS（回退）且没带 `--force` 时返回跳过说明（一行，
/// 不带 `[ui-size]` 前缀）；否则 None（照常量）。跨语言向量 `ui-size-vectors.json` 的 `mainWindow` 组锁文案与判定。
fn main_window_skip(build: crate::main_window::MainBuild, force: bool) -> Option<String> {
    use crate::main_window::{MainBuild, MAIN_PAGE_TS, TAURI_CONF};
    if build == MainBuild::Wasm || force {
        return None;
    }
    Some(format!(
        "主窗是 TS（{TAURI_CONF} 主窗 url = {MAIN_PAGE_TS}）：hm-ui 不出货、build:ui 也跳过，\
         体积门禁跳过（预算文件已校验；--base / --update 不生效，--force 照量）"
    ))
}

/// `gzip --version` 首行（GNU gzip 才有 `gzip <版本>`）；不是 GNU gzip / 起不来返回 None。
fn gnu_gzip_version() -> Option<String> {
    let out = Command::new("gzip")
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let first = util::js_trim(text.split('\n').next().unwrap_or("")).to_string();
    util::js_re(r"^gzip [0-9]")
        .is_match(&first)
        .then_some(first)
}

/// 量法：`gzip -9 -n -c <文件>` 的输出字节数。
fn gzip_bytes(file: &Path) -> crate::Result<u64> {
    let out = Command::new("gzip")
        .args(GZIP_ARGS)
        .arg(file)
        .stdin(Stdio::null())
        .output()?;
    if !out.status.success() {
        return Err(format!("gzip -9 -n -c {} 失败", file.display()).into());
    }
    Ok(out.stdout.len() as u64)
}

/// `--base` 提交里的预算。
enum BaseRead {
    NotCommit,
    Missing,
    Found(Value),
}

fn read_base_budget(root: &Path, rev: &str) -> BaseRead {
    let spec = format!("{rev}^{{commit}}");
    if util::run_capture(
        "git",
        &["rev-parse", "--verify", "--quiet", spec.as_str()],
        root,
        None,
        &[],
    )
    .is_err()
    {
        return BaseRead::NotCommit;
    }
    let show = format!("{rev}:{BUDGET_FILE}");
    match util::run_capture("git", &["show", show.as_str()], root, None, &[]) {
        Err(_) => BaseRead::Missing,
        Ok(text) => BaseRead::Found(serde_json::from_str(&text).unwrap_or(Value::Null)),
    }
}

fn head_commit(root: &Path) -> String {
    match util::run_capture("git", &["rev-parse", "--short", "HEAD"], root, None, &[]) {
        Ok(text) if !util::js_trim(&text).is_empty() => util::js_trim(&text).to_string(),
        _ => "unknown".to_string(),
    }
}

/// 读入并校验预算；不能继续时返回退出码。
fn load_budget(path: &Path, shown: &str) -> Result<Value, ExitCode> {
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("{TAG} 读不到预算文件 {shown}");
        return Err(ExitCode::from(1));
    };
    let Ok(budget) = serde_json::from_str::<Value>(&String::from_utf8_lossy(&bytes)) else {
        eprintln!("{TAG} 预算文件不是合法 JSON：{shown}");
        return Err(ExitCode::from(1));
    };
    let invalid = validate_budget(&budget);
    if !invalid.is_empty() {
        for p in &invalid {
            eprintln!("{TAG} 预算文件 {shown}：{p}");
        }
        eprintln!("{TAG} 不通过：预算文件有 {} 处问题", invalid.len());
        return Err(ExitCode::from(1));
    }
    Ok(budget)
}

/// dist 顶层的普通文件名（跟随符号链接，按 JS 默认 sort 的 UTF-16 序）。
fn dist_names(dist: &Path) -> crate::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dist)? {
        let entry = entry?;
        if std::fs::metadata(entry.path())?.is_file() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort_by(|a, b| util::cmp_utf16(a, b));
    Ok(names)
}

/// 产物断言 + 路径残留 + 量体积；返回（实测, 不通过项数）。
fn measure_dist(
    root: &Path,
    dist: &Path,
    budget: &Value,
) -> crate::Result<(HashMap<String, Measure>, usize)> {
    let found = find_artifacts(&dist_names(dist)?, budget);
    for p in &found.problems {
        eprintln!("{TAG} {p}");
    }
    let mut errors = found.problems.len();
    let prefixes = local_prefixes(root)?;
    let mut measured = HashMap::new();
    for (name, file) in found.files {
        let Some(file) = file else {
            continue;
        };
        let pkg = budget.get("packages").and_then(|p| p.get(&name));
        let label = pkg.map_or("", |p| str_of(p, "label"));
        let full = dist.join(&file);
        let bytes = std::fs::read(&full)?;
        let leaks = leak_problems(label, &file, &bytes, &prefixes, MAIN_SEPARATOR_STR);
        for p in &leaks {
            eprintln!("{TAG} {p}");
        }
        errors += leaks.len();
        let gz = gzip_bytes(&full)?;
        measured.insert(
            name,
            Measure {
                file,
                gz,
                raw: bytes.len() as u64,
            },
        );
    }
    Ok((measured, errors))
}

/// `--update` 的写回；返回新增的不通过项数。
fn write_update(
    opts: &Opts,
    root: &Path,
    path: &Path,
    shown: &str,
    budget: &Value,
    measured: &HashMap<String, Measure>,
) -> crate::Result<usize> {
    let date = opts
        .date
        .clone()
        .unwrap_or_else(super::build_genpool::node::today_iso);
    let commit = opts.commit.clone().unwrap_or_else(|| head_commit(root));
    let (next, changes) = apply_update(budget, measured, &date, &commit);
    let bad = validate_budget(&next);
    if !bad.is_empty() {
        for p in &bad {
            eprintln!("{TAG} 写回后的预算文件：{p}");
        }
        return Ok(bad.len());
    }
    std::fs::write(path, serialize_budget(&next)?)?;
    for c in &changes {
        println!("{TAG} {c}");
    }
    println!("{TAG} 已写回 {shown}（last 记为 {commit} @ {date}）");
    Ok(0)
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let opts = match parse_cli(args) {
        Ok(opts) => opts,
        Err(message) => {
            eprintln!("{TAG} {message}");
            return Ok(ExitCode::from(2));
        }
    };
    check(&util::repo_root()?, &opts)
}

/// [`run`] 解析完命令行之后的主体；仓库根由调用方给（单测在临时树里跑）。
fn check(root: &Path, opts: &Opts) -> crate::Result<ExitCode> {
    let resolve = |given: Option<&str>, default: &str| -> crate::Result<PathBuf> {
        match given {
            Some(p) if !p.is_empty() => util::resolve_path(p),
            _ => Ok(root.join(default)),
        }
    };
    let budget_shown = opts.budget.as_deref().unwrap_or(BUDGET_FILE).to_string();
    let budget_path = resolve(opts.budget.as_deref(), BUDGET_FILE)?;
    let dist_shown = opts.dist.as_deref().unwrap_or(DIST_DIR).to_string();
    let dist_path = resolve(opts.dist.as_deref(), DIST_DIR)?;

    let budget = match load_budget(&budget_path, &budget_shown) {
        Ok(budget) => budget,
        Err(code) => return Ok(code),
    };
    // R13-X1：跟主窗开关走（同 build-ui）——回退到 TS 主窗时 build:ui 跳过、没有产物，这里也跳过且不红
    if let Some(skip) = main_window_skip(crate::main_window::main_build(root)?, opts.force) {
        println!("{TAG} {skip}");
        return Ok(ExitCode::SUCCESS);
    }
    let Some(gzip_version) = gnu_gzip_version() else {
        eprintln!(
            "{TAG} 找不到 GNU gzip（量法是 gzip -9 -n 的输出字节数；Windows 上在 Git Bash 里跑）"
        );
        return Ok(ExitCode::from(2));
    };
    println!(
        "{TAG} 量法 {gzip_version}：gzip -9 -n 的输出字节数；预算 {budget_shown}；产物 {dist_shown}"
    );

    let mut errors = 0;
    let mut warnings = 0;
    if let Some(rev) = &opts.base {
        match read_base_budget(root, rev) {
            BaseRead::NotCommit => {
                eprintln!("{TAG} --base {rev} 不是可用的提交");
                return Ok(ExitCode::from(2));
            }
            BaseRead::Missing => println!("{TAG} 基线 {rev} 里没有 {BUDGET_FILE}，跳过新旧比较"),
            BaseRead::Found(base) => {
                let (errs, infos) = compare_with_base(&base, &budget, rev);
                for line in &infos {
                    println!("{TAG} {line}");
                }
                for line in &errs {
                    eprintln!("{TAG} {line}");
                }
                errors += errs.len();
            }
        }
    }

    if !dist_path.is_dir() {
        eprintln!("{TAG} 产物目录不存在：{dist_shown}（先 npm run build:ui）");
        eprintln!("{TAG} 不通过：{} 项", errors + 1);
        return Ok(ExitCode::from(1));
    }
    let (measured, dist_errors) = measure_dist(root, &dist_path, &budget)?;
    errors += dist_errors;
    for (level, text) in evaluate(&budget, &measured) {
        if level == Level::Error {
            eprintln!("{TAG} {text}");
            errors += 1;
        } else {
            println!("{TAG} {text}");
            if level == Level::Warn {
                warnings += 1;
            }
        }
    }

    if opts.update {
        if errors > 0 {
            eprintln!("{TAG} 有不通过项，不写回 {budget_shown}");
        } else {
            errors += write_update(opts, root, &budget_path, &budget_shown, &budget, &measured)?;
        }
    }

    if errors > 0 {
        eprintln!("{TAG} 不通过：{errors} 项");
        return Ok(ExitCode::FAILURE);
    }
    let note = if warnings > 0 {
        format!("（{warnings} 条预警）")
    } else {
        String::new()
    };
    println!("{TAG} 通过{note}");
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js_consts;

    /// 常量与 JS 版同值（一边改了另一边没改即红）。
    #[test]
    fn constants_match_js() {
        let js = js_consts::script("check-ui-size.mjs");
        assert_eq!(js_consts::string(&js, "BUDGET_FILE"), BUDGET_FILE);
        assert_eq!(js_consts::string(&js, "DIST_DIR"), DIST_DIR);
        assert_eq!(js_consts::string(&js, "METHOD_ID"), METHOD_ID);
        assert_eq!(js_consts::string(&js, "TAG"), TAG);
        assert_eq!(js_consts::string_list(&js, "GZIP_ARGS"), GZIP_ARGS);
        assert_eq!(
            js_consts::integer(&js, "MIN_REASON_CHARS"),
            MIN_REASON_CHARS as u64
        );
        let build_ui = js_consts::script("build-ui.mjs");
        assert_eq!(js_consts::string(&build_ui, "REMAP_REPO"), REMAP_REPO);
        assert_eq!(
            js_consts::string(&build_ui, "REMAP_CARGO_HOME"),
            REMAP_CARGO_HOME
        );
        assert_eq!(
            js_consts::string(&build_ui, "REMAP_RUSTUP_HOME"),
            REMAP_RUSTUP_HOME
        );
    }

    /// JSON Merge Patch（RFC 7386）：对象逐键合并、null 删键（其余键序不变）、其余整体替换。
    fn merge_patch(target: &Value, patch: &Value) -> Value {
        let Value::Object(p) = patch else {
            return patch.clone();
        };
        let mut out = match target {
            Value::Object(t) => t.clone(),
            _ => Map::new(),
        };
        for (k, v) in p {
            if v.is_null() {
                out = out.into_iter().filter(|(key, _)| key != k).collect();
            } else {
                let merged = merge_patch(out.get(k).unwrap_or(&Value::Null), v);
                out.insert(k.clone(), merged);
            }
        }
        Value::Object(out)
    }

    fn vectors() -> Value {
        let path = util::repo_root()
            .unwrap()
            .join("src/test/fixtures/ui-size-vectors.json");
        serde_json::from_str(&util::read_text(&path).unwrap()).unwrap()
    }

    fn cases<'a>(v: &'a Value, group: &str) -> &'a Vec<Value> {
        v[group].as_array().unwrap()
    }

    fn budget_of(v: &Value, patch: &Value) -> Value {
        merge_patch(&v["budget"], patch)
    }

    fn strings(v: &Value) -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap().to_string())
            .collect()
    }

    fn measured_of(v: &Value) -> HashMap<String, Measure> {
        v.as_object()
            .unwrap()
            .iter()
            .map(|(name, m)| {
                (
                    name.clone(),
                    Measure {
                        file: m["file"].as_str().unwrap().to_string(),
                        gz: m["gz"].as_u64().unwrap(),
                        raw: m["raw"].as_u64().unwrap(),
                    },
                )
            })
            .collect()
    }

    #[test]
    fn vectors_validate() {
        let v = vectors();
        for case in cases(&v, "validate") {
            let raw = match case.get("raw") {
                Some(raw) => raw.clone(),
                None => budget_of(&v, &case["budget"]),
            };
            assert_eq!(
                validate_budget(&raw),
                strings(&case["problems"]),
                "{}",
                case["name"]
            );
        }
    }

    #[test]
    fn vectors_artifacts() {
        let v = vectors();
        let budget = budget_of(&v, &Value::Object(Map::new()));
        for case in cases(&v, "artifacts") {
            let found = find_artifacts(&strings(&case["names"]), &budget);
            assert_eq!(
                found.problems,
                strings(&case["problems"]),
                "{}",
                case["name"]
            );
            let expected = case["files"].as_object().unwrap();
            assert_eq!(found.files.len(), expected.len(), "{}", case["name"]);
            for (name, file) in &found.files {
                assert_eq!(
                    file.as_deref(),
                    expected[name].as_str(),
                    "{} {name}",
                    case["name"]
                );
            }
        }
    }

    #[test]
    fn vectors_leak() {
        let v = vectors();
        for case in cases(&v, "leak") {
            let prefixes: Vec<(String, &'static str)> = case["prefixes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| (p["from"].as_str().unwrap().to_string(), ""))
                .collect();
            assert_eq!(
                leak_problems(
                    case["label"].as_str().unwrap(),
                    case["file"].as_str().unwrap(),
                    case["bytes"].as_str().unwrap().as_bytes(),
                    &prefixes,
                    case["sep"].as_str().unwrap(),
                ),
                strings(&case["problems"]),
                "{}",
                case["name"]
            );
        }
        assert_eq!(count_occurrences(b"aaaa", b"aa"), 2, "不重叠计数");
        assert_eq!(count_occurrences(b"abc", b""), 0);
    }

    #[test]
    fn vectors_evaluate_and_lower() {
        let v = vectors();
        for case in cases(&v, "evaluate") {
            let budget = budget_of(&v, &case["budget"]);
            let measured = measured_of(&case["measured"]);
            let lines: Vec<(String, String)> = evaluate(&budget, &measured)
                .into_iter()
                .map(|(level, text)| {
                    let level = match level {
                        Level::Info => "info",
                        Level::Warn => "warn",
                        Level::Error => "error",
                    };
                    (level.to_string(), text)
                })
                .collect();
            let expected: Vec<(String, String)> = case["lines"]
                .as_array()
                .unwrap()
                .iter()
                .map(|l| {
                    (
                        l["level"].as_str().unwrap().to_string(),
                        l["text"].as_str().unwrap().to_string(),
                    )
                })
                .collect();
            assert_eq!(lines, expected, "{}", case["name"]);
            let proposals: Vec<Proposal> = case["proposals"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| Proposal {
                    name: p["name"].as_str().unwrap().to_string(),
                    from: p["from"].as_u64().unwrap(),
                    to: p["to"].as_u64().unwrap(),
                })
                .collect();
            assert_eq!(propose(&budget, &measured), proposals, "{}", case["name"]);
        }
        for case in cases(&v, "lower") {
            assert_eq!(
                lower_target(
                    case["gz"].as_u64().unwrap(),
                    case["margin"].as_u64().unwrap(),
                    case["roundTo"].as_u64().unwrap()
                ),
                case["to"].as_u64().unwrap(),
                "{case}"
            );
        }
    }

    #[test]
    fn vectors_update() {
        let v = vectors();
        for case in cases(&v, "update") {
            let before = budget_of(&v, &case["budget"]);
            let snapshot = before.clone();
            let measured = measured_of(&case["measured"]);
            let (next, changes) = apply_update(
                &before,
                &measured,
                case["date"].as_str().unwrap(),
                case["commit"].as_str().unwrap(),
            );
            assert_eq!(before, snapshot, "入参被改了");
            assert!(
                json_equal(&next, &budget_of(&v, &case["expect"])),
                "{}\n{next}",
                case["name"]
            );
            assert_eq!(changes, strings(&case["changes"]), "{}", case["name"]);
            assert!(validate_budget(&next).is_empty(), "{}", case["name"]);
            assert!(
                propose(&next, &measured).is_empty(),
                "下调后不会立刻再提示下调"
            );
        }
    }

    #[test]
    fn vectors_base() {
        let v = vectors();
        for case in cases(&v, "base") {
            let base = match case.get("baseRaw") {
                Some(raw) => raw.clone(),
                None => budget_of(&v, &case["baseBudget"]),
            };
            let cur = budget_of(&v, &case["budget"]);
            let (errors, infos) = compare_with_base(&base, &cur, case["rev"].as_str().unwrap());
            assert_eq!(errors, strings(&case["errors"]), "{}", case["name"]);
            assert_eq!(infos, strings(&case["infos"]), "{}", case["name"]);
        }
        let a: Value = serde_json::from_str(r#"{"a":1,"b":[1,{"c":null}]}"#).unwrap();
        let b: Value = serde_json::from_str(r#"{"b":[1,{"c":null}],"a":1.0}"#).unwrap();
        assert!(json_equal(&a, &b), "键序与 1 / 1.0 不算不同");
        let c: Value = serde_json::from_str(r#"{"a":[]}"#).unwrap();
        let d: Value = serde_json::from_str(r#"{"a":{}}"#).unwrap();
        assert!(!json_equal(&c, &d));
    }

    #[test]
    fn vectors_cli() {
        let v = vectors();
        for case in cases(&v, "cli") {
            let argv = strings(&case["argv"]);
            let got = parse_cli(&argv);
            if let Some(error) = case.get("error") {
                assert_eq!(got, Err(error.as_str().unwrap().to_string()), "{argv:?}");
                continue;
            }
            let o = &case["opts"];
            let field = |key: &str| o[key].as_str().map(str::to_string);
            let expected = Opts {
                dist: field("dist"),
                budget: field("budget"),
                base: field("base"),
                update: o["update"].as_bool().unwrap(),
                date: field("date"),
                commit: field("commit"),
                force: o["force"].as_bool().unwrap(),
            };
            assert_eq!(got, Ok(expected), "{argv:?}");
        }
    }

    /// R13-X1：主窗为 TS 时跳过（文案与 JS 版同一份向量），WASM 或 `--force` 照量。
    #[test]
    fn vectors_main_window() {
        use crate::main_window::MainBuild;
        let v = vectors();
        let all = cases(&v, "mainWindow");
        assert!(all.iter().any(|c| !c["skip"].is_null()));
        for case in all {
            let build = match case["build"].as_str().unwrap() {
                "wasm" => MainBuild::Wasm,
                "ts" => MainBuild::Ts,
                other => panic!("未知 build {other}"),
            };
            let force = case["force"].as_bool().unwrap();
            assert_eq!(
                main_window_skip(build, force),
                case["skip"].as_str().map(str::to_string),
                "{case}"
            );
        }
    }

    /// R13-X1：主窗为 TS（回退）时体积门禁跳过且退出 0——临时树里只有 TS 主窗的 tauri.conf.json 与仓库里的预算文件、
    /// 没有 hm-ui 产物（同 CI 新检出、build:ui 已跳过）；对照：主窗为 WASM 或带 `--force` 时照常量，缺产物即不通过。
    /// 跳过发生在找 gzip 之前，不依赖本机有没有 GNU gzip（有时缺产物退出 1，没有时退出 2，都不是 0）。
    #[test]
    fn ts_main_window_skips_and_exits_zero() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let tmp = std::env::temp_dir().join(format!(
            "hm-ui-size-switch-{}-{nanos:x}",
            std::process::id()
        ));
        let repo = util::repo_root().unwrap();
        std::fs::create_dir_all(tmp.join("crates/hm-ui")).unwrap();
        std::fs::create_dir_all(tmp.join("crates/hm-app")).unwrap();
        std::fs::copy(repo.join(BUDGET_FILE), tmp.join(BUDGET_FILE)).unwrap();
        let mut conf: Value = serde_json::from_str(
            &util::read_text(&repo.join(crate::main_window::TAURI_CONF)).unwrap(),
        )
        .unwrap();
        let mut write_conf = |url: &str| {
            for w in conf["app"]["windows"].as_array_mut().unwrap() {
                if w["label"] == "main" {
                    w["url"] = Value::String(url.to_string());
                }
            }
            std::fs::write(tmp.join(crate::main_window::TAURI_CONF), conf.to_string()).unwrap();
        };
        let success = format!("{:?}", ExitCode::SUCCESS);
        let code = |opts: &Opts| format!("{:?}", check(&tmp, opts).unwrap());

        write_conf("renderer/index.html");
        assert_eq!(code(&Opts::default()), success);
        let forced = Opts {
            force: true,
            ..Opts::default()
        };
        assert_ne!(code(&forced), success, "--force 照量：没有产物应不通过");
        write_conf("index.html");
        assert_ne!(
            code(&Opts::default()),
            success,
            "主窗为 WASM 时缺产物应不通过"
        );
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    /// 仓库里的预算文件合法，且 Rust 写回与提交的字节一致（与 JS `JSON.stringify(…, null, 2)` 同格式）。
    #[test]
    fn repo_budget_is_valid_and_round_trips() {
        let path = util::repo_root().unwrap().join(BUDGET_FILE);
        let text = util::read_text(&path).unwrap();
        let budget: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(validate_budget(&budget), Vec::<String>::new());
        assert_eq!(serialize_budget(&budget).unwrap(), text);
    }

    #[test]
    fn remap_prefixes_dedupe_and_sort() {
        assert_eq!(
            remap_prefixes(
                "/w/repo".into(),
                Some("/home/u/.cargo".into()),
                Some("/home/u/.rustup".into())
            ),
            vec![
                ("/w/repo".to_string(), REMAP_REPO),
                ("/home/u/.cargo".to_string(), REMAP_CARGO_HOME),
                ("/home/u/.rustup".to_string(), REMAP_RUSTUP_HOME),
            ]
        );
        assert_eq!(
            remap_prefixes(
                "/w/repo".into(),
                Some("/w/repo/.cargo-home".into()),
                Some("/w/repo".into())
            ),
            vec![
                ("/w/repo".to_string(), REMAP_REPO),
                ("/w/repo/.cargo-home".to_string(), REMAP_CARGO_HOME),
            ]
        );
        assert_eq!(
            remap_prefixes("/w/repo".into(), None, Some(String::new())),
            vec![("/w/repo".to_string(), REMAP_REPO)]
        );
    }
}
