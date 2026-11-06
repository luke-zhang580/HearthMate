//! `ui-size`（r13-size-ratchet，R12-X1 / r11 NEW-02）：hm-ui 两个 wasm 包的体积门禁。JS 版已随 de-npm 删除。
//!
//! 读同一份预算 `crates/hm-ui/size-budget.json` 与产物目录 `crates/hm-ui/dist`，规则、输出文本与退出码照抄 JS 版
//! （规则全文见 JS 版头注释）：产物断言（各包 wasm 与伴随文件恰好一个）、量法 GNU `gzip -9 -n -c` 的输出字节数、
//! wasm 里残留构建机绝对路径即不作数（本机三前缀，外加通用特征 `/home/` `/Users/` `/data/` `/root/` `/tmp/` 与盘符
//! `X:\` / `X:/`，只认「路径起点」、特征后至少一段目录名再接分隔符，见 [`generic_leaks`]；R13-X7 余项）、
//! 超上限红 / 余量 < warnRatio × margin 预警 / 较 last 涨超步长预警、低于上限超过步长时
//! 提示下调（`--update` 自动下调并改写 last）、max 只能经 history 追加条目改动（上调须 reason + approvedBy）、
//! `--base <提交>` 核 history 只许追加。R13-X1 的「主窗是 TS（回退）时跳过、`--force` 照量」随 r15 删 TS 主窗去掉：
//! 主窗只能是 WASM，恒量；`--force` 照收、不再有作用。
//!
//! R13-X7（`--base` 守卫补全，同 JS 版头注释）：`--base` 比较时除各包 `last`、`history` / `ruleChanges` 追加与随 history
//! 改动的 `max` 外一字不许改（改动逐处报路径，确需改规则须在 `ruleChanges` 追加登记），上限变了的包必须有追加的
//! history 条目；基线无预算文件时明说跳过并记一条预警；静态校验 `max − last.gz > step` 记预警「应 --update 下调」。
//! 同源映射构建的主窗包 gz 仍有约 ±0.7 KB 噪声（r13 验收三份构建 1 114 846 / 1 115 444 / 1 114 771 B），远小于
//! margin / step，判据不会被它来回翻。
//!
//! W-7（r15 w7-guard，ovl-float 报告 §6；JS 版没有这条）：两个包（[`FLOAT_FREE_PACKAGES`]）都不许链入 Rust 浮点格式化
//! （core flt2dec）与浮点解析（core dec2flt），按字节认两张常量表（grisu `CACHED_POW10` 前两项尾数相隔 16 B、dec2flt
//! `POWER_OF_FIVE_128[0].hi`，见 [`float_code_problems`]），命中即判红。正对照是 xtask 自己的可执行文件：与 hm-ui 同一份
//! `rust-toolchain.toml` 钉的工具链、同一份 core 表，两种特征都必须命中，0 命中即判红「特征字节失效」
//! （[`exe_float_control_problems`]，NEW-r15c-b2hb-01；原先由主窗包作正对照，TD-E-55a 起主窗设置页的浮点改走 JS，
//! 主窗包也归入不得命中）。不认符号名：wasm-bindgen 处理后没有 name 段，`strings | grep grisu` 必然 0 命中。与路径残留
//! 同处检查、同样计入不通过项；测量包（`build-ui --measure`，体积本就不作数）不另开口径。
//!
//! JS 版删除后判定逻辑只剩这一份，原先保证两版一致的常量对拍与两版对跑随之删除。判定 / 文案仍走向量
//! `xtask/fixtures/ui-size-vectors.json`（r15-xtask-finish 从 `src/test/fixtures/` 搬来，由本文件的单测读）。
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

use super::build_ui::local_prefixes;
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

/// 一个包的字段自检（JS 版 `packageProblems`）。`warn_ratio` 只在顶层合法（(0, 1] 之间的数）时为 `Some`，
/// 否则跳过与它相关的判定。
fn package_problems(
    name: &str,
    pkg: &Value,
    round_to: Option<u64>,
    warn_ratio: Option<f64>,
) -> Vec<String> {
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
    // NEW-c13ci-03：下调后余量最少 margin − roundTo + 1；预警线 warnRatio × margin 高过 margin − roundTo 就天生预警。
    // 按乘积比（与 evaluate 的预警判据同一个表达式 warnRatio × margin），不算 1 − roundTo / margin 的小数。
    if let (Some(ratio), Some(margin), Some(round_to)) =
        (warn_ratio, pos_int(pkg.get("margin")), round_to)
    {
        if margin >= round_to && ratio * margin as f64 > (margin - round_to) as f64 {
            out.push(format!(
                "{at}.margin 与 warnRatio、roundTo 不相容：应满足 warnRatio ≤ 1 − roundTo / margin\
                 （现为 {} > 1 − {round_to} / {margin}）——--update 下调后余量可低到 margin − roundTo，\
                 落进预警区（余量 < warnRatio × margin），每次下调完都会预警（配置错误）",
                util::js_number_string(ratio)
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
    let warn_ratio = match raw.get("warnRatio") {
        Some(Value::Number(n)) => n.as_f64().filter(|r| *r > 0.0 && *r <= 1.0),
        _ => None,
    };
    if warn_ratio.is_none() {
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
        out.extend(package_problems(
            name,
            &packages[name],
            round_to,
            warn_ratio,
        ));
    }
    out.extend(history_problems(raw.get("history"), packages));
    out.extend(rule_changes_problems(raw.get("ruleChanges")));
    out
}

/// R13-X7：`ruleChanges`（可选）的自检（JS 版 `ruleChangesProblems`）——除 `last` / `max` / `history` 外的字段改动的
/// 登记簿，每条 `{ date, path, reason, approvedBy }`（`path` 是字符串：写回格式与 prettier 一致，见 JS 版头注释），
/// `--base` 比较时只认相对基线追加的条目。
fn rule_changes_problems(list: Option<&Value>) -> Vec<String> {
    let items = match list {
        None => return Vec::new(),
        Some(Value::Array(items)) => items,
        Some(_) => return vec!["ruleChanges 应是数组".to_string()],
    };
    let mut out = Vec::new();
    let mut prev_date = String::new();
    for (i, r) in items.iter().enumerate() {
        let at = format!("ruleChanges[{i}]");
        let Value::Object(r) = r else {
            out.push(format!("{at} 应是对象"));
            continue;
        };
        match r.get("date") {
            Some(Value::String(d)) if iso_date_re().is_match(d) => {
                if d.as_str() < prev_date.as_str() {
                    out.push(format!(
                        "{at}.date 早于上一条（ruleChanges 只许按时间顺序追加）"
                    ));
                }
                prev_date.clone_from(d);
            }
            _ => out.push(format!("{at}.date 应是 YYYY-MM-DD")),
        }
        if !is_text(r.get("path")) {
            out.push(format!(
                "{at}.path 应是非空字符串（改动处的路径，如 packages.main.step）"
            ));
        }
        let reason_ok = matches!(r.get("reason"), Some(Value::String(s))
            if util::js_trim(s).chars().count() >= MIN_REASON_CHARS);
        if !reason_ok {
            out.push(format!(
                "{at}：reason 至少 {MIN_REASON_CHARS} 个字（写清为什么改规则）"
            ));
        }
        if !is_text(r.get("approvedBy")) {
            out.push(format!("{at}：approvedBy 不能为空（写谁批准的）"));
        }
    }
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

/// 通用构建机绝对路径特征的 POSIX 部分（[`generic_leaks`]；JS 版同名常量对拍）。
const POSIX_BUILD_ROOTS: [&str; 5] = ["/home/", "/Users/", "/data/", "/root/", "/tmp/"];
/// 路径 / URL 字符（「路径起点」判定）：ASCII 字母数字，加上这些（JS 版同名常量对拍）。
const PATH_PUNCT_CHARS: &str = "-._~%+@$:/\\";
/// 目录名字符：ASCII 字母数字，加上这些（JS 版同名常量对拍）。
const SEGMENT_PUNCT_CHARS: &str = "._~$+@-";

fn is_path_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || PATH_PUNCT_CHARS.as_bytes().contains(&b)
}

fn is_segment_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || SEGMENT_PUNCT_CHARS.as_bytes().contains(&b)
}

/// `at` 处的通用特征（不判起点）：命中返回聚合键（特征 + 第一段目录名 + 分隔符）的结束位置。
fn generic_root_end(bytes: &[u8], at: usize) -> Option<usize> {
    let rest = &bytes[at..];
    let (mut i, seps): (usize, &[u8]) = if let Some(root) = POSIX_BUILD_ROOTS
        .iter()
        .find(|r| rest.starts_with(r.as_bytes()))
    {
        (at + root.len(), b"/".as_slice())
    } else if rest.len() >= 3
        && rest[0].is_ascii_alphabetic()
        && rest[1] == b':'
        && matches!(rest[2], b'\\' | b'/')
    {
        (at + 3, b"\\/".as_slice())
    } else {
        return None;
    };
    let start = i;
    while i < bytes.len() && is_segment_char(bytes[i]) {
        i += 1;
    }
    (i > start && i < bytes.len() && seps.contains(&bytes[i])).then_some(i + 1)
}

/// wasm 里**通用的**构建机绝对路径特征（R13-X7 余项；规则全文同 JS 版 `genericLeaks` 的注释）：本机映射表只认本机
/// 三个前缀，别的机器的家目录、没映射的 CARGO_TARGET_DIR / OUT_DIR 之类会漏过去。返回（聚合键, 次数），按首次出现排列。
///
/// - 特征：[`POSIX_BUILD_ROOTS`]，或盘符 `X:\` / `X:/`（X 为 ASCII 字母）；
/// - 只认「路径起点」：在缓冲区开头，或前一个字节不是路径 / URL 字符（ASCII 字母数字与 [`PATH_PUNCT_CHARS`]）——rustc 把
///   panic 位置的文件名以 NUL 结尾逐个排进数据段，真泄漏的路径前一个字节是 NUL；URL 里的路径段、URL 协议、`file:///C:/`、
///   crate 源码树里恰好叫 data / tmp 的子目录前一个字节都是路径字符，不算；
/// - 特征之后至少一段目录名（ASCII 字母数字与 [`SEGMENT_PUNCT_CHARS`]）再接分隔符（POSIX 只认 `/`，盘符认 `\` 或 `/`），
///   如 `/data/work/`、`C:\Users\`；单独一个 `/tmp/`、`https://` 的 `s:/`（之后还是 `/`）不算，MIME 与 `data:` URI 不含这些段；
/// - 起点处正好是本机映射表的前缀（`from + sep`）的跳过（本机那条已报过）；命中后从聚合键末尾接着扫（不重叠）。
fn generic_leaks(
    bytes: &[u8],
    prefixes: &[(String, &'static str)],
    sep: &str,
) -> Vec<(String, usize)> {
    let local: Vec<String> = prefixes
        .iter()
        .map(|(from, _)| format!("{from}{sep}"))
        .collect();
    let mut found: Vec<(String, usize)> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let end = if at == 0 || !is_path_char(bytes[at - 1]) {
            generic_root_end(bytes, at)
        } else {
            None
        };
        let Some(end) = end else {
            at += 1;
            continue;
        };
        if !local
            .iter()
            .any(|needle| bytes[at..].starts_with(needle.as_bytes()))
        {
            let key = String::from_utf8_lossy(&bytes[at..end]).into_owned();
            match found.iter_mut().find(|(k, _)| *k == key) {
                Some((_, n)) => *n += 1,
                None => found.push((key, 1)),
            }
        }
        at = end;
    }
    found
}

/// wasm 里残留的构建机绝对路径：先按本机映射表（搜「源路径 + 分隔符」），再按通用特征（[`generic_leaks`]）。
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
                "{label} {file} 内嵌了构建机绝对路径「{needle}」{n} 处：不是经 cargo xtask build-ui\
                 （release 档 --remap-path-prefix）构建的产物，体积含路径噪声，不作数"
            ));
        }
    }
    for (root, n) in generic_leaks(bytes, prefixes, sep) {
        out.push(format!(
            "{label} {file} 内嵌了构建机绝对路径「{root}」{n} 处（通用特征，不在本机映射表里）：不是经 cargo xtask build-ui\
             （release 档 --remap-path-prefix）构建的产物，或有没映射的构建目录，体积含路径噪声，不作数"
        ));
    }
    out
}

// ── W-7：两个包都不许链入 Rust 浮点格式化 / 解析 ─────────────────────────────────

/// 受 W-7 约束的包（预算 `packages` 的键）：主窗包与悬浮层包都不得命中（主窗设置页的浮点格式化 / 解析走 JS，TD-E-55a）。
const FLOAT_FREE_PACKAGES: [&str; 2] = ["main", "overlay"];
/// core `flt2dec::strategy::grisu::CACHED_POW10[0]` 的尾数 `0xe61acf033d1a45df`（小端 `df 45 1a 3d 03 cf 1a e6`），
/// 按位取反存放（[`signature`]）。
const GRISU_POW10_0: u64 = !0xe61a_cf03_3d1a_45df;
/// `CACHED_POW10[1]` 的尾数 `0xab70fe17c79ac6ca`（小端 `ca c6 9a c7 17 fe 70 ab`），按位取反存放：表项是 `(u64, i16, i16)`，
/// 占 [`GRISU_POW10_STRIDE`] 字节，第二段须正好在第一段起点后这么远，两段都对上才算命中（防误报：主窗包、xtask 可执行文件
/// 里都有别的表单独含第一段）。
const GRISU_POW10_1: u64 = !0xab70_fe17_c79a_c6ca;
const GRISU_POW10_STRIDE: usize = 16;
/// core `dec2flt` 的 `POWER_OF_FIVE_128[0].hi` `0xeef453d6923bd65a`（小端 `5a d6 3b 92 d6 53 f4 ee`），按位取反存放。
const DEC2FLT_POW5_0: u64 = !0xeef4_53d6_923b_d65a;

/// 还原一段特征（上面三个常量）的小端字节。xtask 可执行文件本身是正对照（[`exe_float_control_problems`]），特征原样存放
/// 的话它会命中自己的常量而不是 core 的表；`black_box` 挡住常量折叠，原样字节不进可执行文件。
fn signature(inverted: u64) -> [u8; 8] {
    (!std::hint::black_box(inverted)).to_le_bytes()
}

/// W-7 的特征计数：（grisu `CACHED_POW10` 表头两项成对命中数, dec2flt `POWER_OF_FIVE_128[0].hi` 命中数）。
fn float_signature_counts(bytes: &[u8]) -> (usize, usize) {
    let (first, second) = (signature(GRISU_POW10_0), signature(GRISU_POW10_1));
    let grisu = bytes
        .windows(first.len())
        .enumerate()
        .filter(|&(i, w)| {
            let at = i + GRISU_POW10_STRIDE;
            w == first.as_slice() && bytes.get(at..at + second.len()) == Some(second.as_slice())
        })
        .count();
    (grisu, count_occurrences(bytes, &signature(DEC2FLT_POW5_0)))
}

/// W-7（ovl-float 报告 §6）：wasm 里 Rust 浮点格式化（core flt2dec，认 grisu 的 `CACHED_POW10` 表）与浮点解析（core
/// dec2flt，认 `POWER_OF_FIVE_128` 表）的按字节特征，命中即报。只认常量表的字节、不认符号名：wasm-bindgen 处理后没有
/// name 段，`strings | grep grisu` 必然 0 命中。只对 [`FLOAT_FREE_PACKAGES`] 调用。
fn float_code_problems(label: &str, file: &str, bytes: &[u8]) -> Vec<String> {
    let (grisu, dec2flt) = float_signature_counts(bytes);
    let mut out = Vec::new();
    if grisu > 0 {
        out.push(format!(
            "{label} {file} 含 core flt2dec 的 grisu CACHED_POW10 表 {grisu} 处：W-7：链入了 Rust 浮点格式化\
             （f32 / f64 的 Display / Debug / format!，下界不是常量的 f64::clamp 的断言也算），改走 JS 的数字格式化，\
             见 ovl-float 报告"
        ));
    }
    if dec2flt > 0 {
        out.push(format!(
            "{label} {file} 含 core dec2flt 的 POWER_OF_FIVE_128 表 {dec2flt} 处：W-7：链入了 Rust 浮点解析\
             （str::parse::<f32 / f64> 等），改走 JS 的数字解析，见 ovl-float 报告"
        ));
    }
    out
}

/// W-7 正对照的判定（NEW-r15c-b2hb-01）：确实链着 core 浮点格式化与解析的字节必须两种特征都命中；0 命中说明工具链换了
/// 常量表，特征字节已对不上——此时两个包「不命中」也可能是漏检，W-7 不可信，判红。字节取自
/// [`exe_float_control_problems`]。
fn float_control_problems(label: &str, file: &str, bytes: &[u8]) -> Vec<String> {
    let (grisu, dec2flt) = float_signature_counts(bytes);
    let mut out = Vec::new();
    for (hits, what) in [
        (grisu, "core flt2dec 的 grisu CACHED_POW10 表（浮点格式化）"),
        (dec2flt, "core dec2flt 的 POWER_OF_FIVE_128 表（浮点解析）"),
    ] {
        if hits == 0 {
            out.push(format!(
                "{label} {file} 未命中 {what}：W-7 正对照失败——它与 hm-ui 同一工具链编译、确实链着 core 的浮点格式化与解析，\
                 却 0 命中，特征字节失效，W-7 检查不可信，请重新取特征（ovl-float 报告 §6 的取法）"
            ));
        }
    }
    out
}

/// W-7 正对照：xtask 自己的可执行文件（`std::env::current_exe()`）。它与 hm-ui 用同一份 `rust-toolchain.toml` 钉的工具链
/// 编译，core 的两张表与 wasm 里的同源同布局；工具链换表时这里判红，两个包的「不命中」不会悄悄变成漏检。开头自带一次浮点
/// 格式化与解析（`black_box` 防折叠），可执行文件里一定链着这两段 core 代码，不靠 xtask 别处碰巧用到。与
/// [`float_code_problems`] 同在 [`measure_dist`] 里调用、同计不通过项。
fn exe_float_control_problems() -> Vec<String> {
    const LABEL: &str = "xtask 可执行文件";
    let probe = format!("{}", std::hint::black_box(0.1_f64));
    if std::hint::black_box(probe.as_str()).parse::<f64>() != Ok(0.1) {
        return vec![format!(
            "{LABEL}：浮点格式化 / 解析往返不一致（0.1 → {probe}），W-7 正对照无从核对"
        )];
    }
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(err) => return vec![format!("{LABEL}：取不到路径（{err}），W-7 正对照无从核对")],
    };
    let name = exe.file_name().map_or_else(
        || exe.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    match std::fs::read(&exe) {
        Ok(bytes) => float_control_problems(LABEL, &name, &bytes),
        Err(err) => vec![format!(
            "{LABEL} {}：读不到（{err}），W-7 正对照无从核对",
            exe.display()
        )],
    }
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

/// R13-X7 静态校验（只看预算文件，JS 版 `staleMaxWarnings`）：`max − last.gz > step` 的包——上限比登记的上次实测高出
/// 一个步长以上（上调后还没实测，或实测后忘了 `--update`）。返回预警行（不带 `[ui-size]` 前缀），不判红。
fn stale_max_warnings(budget: &Value) -> Vec<String> {
    let round_to = num(budget, "roundTo");
    let mut out = Vec::new();
    let Some(packages) = budget.get("packages").and_then(Value::as_object) else {
        return out;
    };
    for name in util::js_object_keys(packages) {
        let pkg = &packages[name];
        let Some(last) = pkg.get("last").filter(|l| l.is_object()) else {
            continue;
        };
        let (max, step, gz) = (num(pkg, "max"), num(pkg, "step"), num(last, "gz"));
        if max <= gz || max - gz <= step {
            continue;
        }
        let to = lower_target(gz, num(pkg, "margin"), round_to);
        out.push(format!(
            "预警：{} 上限 {max} B 比登记的上次实测（{}，{}，gz {gz} B）高 {} B，超过步长 {step} B：\
             应 --update 下调（按上次实测算是 {to} B）",
            str_of(pkg, "label"),
            str_of(last, "commit"),
            str_of(last, "date"),
            max - gz
        ));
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
        } else if ((max - gz) as f64) < warn_ratio * margin as f64 {
            lines.push((
                Level::Warn,
                format!(
                    "预警：{label} 余量 {} B，已不足余量基准 {margin} B 的 {ratio_pct}%（已到上限的 {share}%）",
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

/// `--base` 比较的字段差异（R13-X7，JS 版 `changedPaths`）：`a` 是基线、`b` 是当前，跳过 `skip` 里的路径；对象按 `a` 的
/// 键序逐键比、再补 `b` 新增的键，数组等长时逐项比、不等长整体算一处。每处记（路径, 说明后缀）：新增 / 删除，两边都是
/// 数时写出新旧值。
fn changed_paths(
    a: &Value,
    b: &Value,
    at: &str,
    skip: &HashSet<String>,
    out: &mut Vec<(String, String)>,
) {
    let child = |k: &str| {
        if at.is_empty() {
            k.to_string()
        } else {
            format!("{at}.{k}")
        }
    };
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in util::js_object_keys(x) {
                let p = child(k);
                if skip.contains(&p) {
                    continue;
                }
                match y.get(k) {
                    None => out.push((p, "（删除）".to_string())),
                    Some(w) => changed_paths(&x[k], w, &p, skip, out),
                }
            }
            for k in util::js_object_keys(y) {
                let p = child(k);
                if !x.contains_key(k) && !skip.contains(&p) {
                    out.push((p, "（新增）".to_string()));
                }
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                changed_paths(p, q, &format!("{at}[{i}]"), skip, out);
            }
        }
        _ if !json_equal(a, b) => {
            let note = if a.is_number() && b.is_number() {
                format!(
                    "（{} → {}）",
                    util::js_value_string(a),
                    util::js_value_string(b)
                )
            } else {
                String::new()
            };
            out.push((at.to_string(), note));
        }
        _ => {}
    }
}

/// `ruleChanges` 里的路径 `p` 是否覆盖改动处 `path`（路径本身或其下）。
fn covers(p: &str, path: &str) -> bool {
    path.strip_prefix(p)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.') || rest.starts_with('['))
}

/// 只许追加的列表（`history` / `ruleChanges`）：基线的条目须原样排在前面。违规写进 `errors`；返回当前多出来的条目，
/// 前缀不完整时返回 None。
fn appended_entries<'a>(
    base: &[Value],
    cur: &'a [Value],
    key: &str,
    rev: &str,
    errors: &mut Vec<String>,
) -> Option<&'a [Value]> {
    if cur.len() < base.len() {
        errors.push(format!(
            "相对 {rev}：{key} 少了 {} 条（只许追加）",
            base.len() - cur.len()
        ));
        return None;
    }
    let mut intact = true;
    for (i, (b, c)) in base.iter().zip(cur).enumerate() {
        if !json_equal(b, c) {
            errors.push(format!("相对 {rev}：{key}[{i}] 被改动（只许追加）"));
            intact = false;
        }
    }
    if intact {
        Some(&cur[base.len()..])
    } else {
        None
    }
}

/// 新旧比较：`base` 是 `--base` 提交里的预算（可能形状不对），`cur` 是已校验的当前预算 → （errors, infos）。
/// R13-X7：除各包 `last`、`history` / `ruleChanges` 追加与随 history 改动的 `max` 外一字不许改；其余改动须由相对基线
/// 追加的 `ruleChanges` 条目覆盖（覆盖的列为信息行）。
fn compare_with_base(base: &Value, cur: &Value, rev: &str) -> (Vec<String>, Vec<String>) {
    let mut errors = Vec::new();
    let mut infos = Vec::new();
    let empty_list = Vec::new();
    let base_rules = match base.get("ruleChanges") {
        None => Some(&empty_list),
        Some(Value::Array(rules)) => Some(rules),
        Some(_) => None,
    };
    let (Some(Value::Object(bp)), Some(Value::Array(bh)), Some(base_rules)) =
        (base.get("packages"), base.get("history"), base_rules)
    else {
        errors.push(format!(
            "基线 {rev} 的预算文件形状不对，没法做新旧比较（放行头上的预算文件应当合法）"
        ));
        return (errors, infos);
    };
    let empty_map = Map::new();
    let cp = cur
        .get("packages")
        .and_then(Value::as_object)
        .unwrap_or(&empty_map);
    let ch = cur
        .get("history")
        .and_then(Value::as_array)
        .unwrap_or(&empty_list);
    let cur_rules = cur
        .get("ruleChanges")
        .and_then(Value::as_array)
        .unwrap_or(&empty_list);
    let removed: Vec<&str> = util::js_object_keys(bp)
        .into_iter()
        .filter(|name| !cp.contains_key(*name))
        .collect();
    for name in &removed {
        errors.push(format!("相对 {rev}：删掉了包 {name}"));
    }
    let new_history = appended_entries(bh, ch, "history", rev, &mut errors);
    let new_rules =
        appended_entries(base_rules, cur_rules, "ruleChanges", rev, &mut errors).unwrap_or(&[]);
    for name in util::js_object_keys(bp) {
        let b = &bp[name];
        let (Some(bmax), Some(c)) = (
            pos_int(b.get("max")).filter(|_| b.is_object()),
            cp.get(name),
        ) else {
            continue;
        };
        let cmax = num(c, "max");
        if cmax == bmax {
            continue;
        }
        let label = str_of(c, "label");
        let way = match cmax.cmp(&bmax) {
            Ordering::Greater => "上调",
            _ => "下调",
        };
        infos.push(format!(
            "相对 {rev}：{label} 上限 {bmax} → {cmax} B（{way}）"
        ));
        let unrecorded = new_history.is_some_and(|added| {
            !added
                .iter()
                .any(|h| h.get("package").and_then(Value::as_str) == Some(name))
        });
        if unrecorded {
            errors.push(format!(
                "相对 {rev}：{label} 上限变了，但 history 没有追加 {name} 的条目\
                 （上限只能经 history 追加条目改动，上调须 reason + approvedBy）"
            ));
        }
    }
    let mut skip: HashSet<String> = ["history", "ruleChanges"]
        .into_iter()
        .map(String::from)
        .collect();
    for name in util::js_object_keys(bp)
        .into_iter()
        .chain(util::js_object_keys(cp))
    {
        skip.insert(format!("packages.{name}.last"));
        skip.insert(format!("packages.{name}.max"));
    }
    for name in &removed {
        skip.insert(format!("packages.{name}"));
    }
    let mut changes = Vec::new();
    changed_paths(base, cur, "", &skip, &mut changes);
    for (path, note) in changes {
        let hit = new_rules.iter().position(|r| {
            r.get("path")
                .and_then(Value::as_str)
                .is_some_and(|p| covers(p, &path))
        });
        match hit {
            Some(i) => infos.push(format!(
                "相对 {rev}：{path} 被改动{note}，已登记于 ruleChanges[{}]（批准人：{}）",
                base_rules.len() + i,
                str_of(&new_rules[i], "approvedBy")
            )),
            None => errors.push(format!(
                "相对 {rev}：{path} 被改动{note}——预算文件除 last、history 追加与随 history 改动的 max 外\
                 一字不许改；确需改规则，在 ruleChanges 追加一条（path 写改动处或其上级，带 reason + approvedBy）"
            )),
        }
    }
    if ch.len() > bh.len() {
        infos.push(format!(
            "相对 {rev}：history 追加 {} 条",
            ch.len() - bh.len()
        ));
    }
    if cur_rules.len() > base_rules.len() {
        infos.push(format!(
            "相对 {rev}：ruleChanges 追加 {} 条",
            cur_rules.len() - base_rules.len()
        ));
    }
    (errors, infos)
}

/// `--base` 指向的提交里还没有预算文件（r13 之前，JS 版 `baseMissingLines`）：明确说跳过，并记一条预警。
fn base_missing_lines(rev: &str) -> Vec<(Level, String)> {
    vec![
        (
            Level::Info,
            format!("基线 {rev} 无预算文件（{BUDGET_FILE}），跳过 --base 比较"),
        ),
        (
            Level::Warn,
            format!(
                "预警：--base {rev} 没有生效——本次没核「除 last、history 追加外一字不许改」；\
                 --base 应指向已带预算文件的放行头"
            ),
        ),
    ]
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
        // r15 删 TS 主窗后「主窗是 TS 时 --force 照量」已无意义；旧调用里带着它照收、不报错
        if flag == "--force" {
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

/// 产物断言 + 路径残留 + W-7 浮点代码（两个包都不得命中，xtask 可执行文件必须命中作正对照）+ 量体积；返回（实测, 不通过项数）。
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
    let control = exe_float_control_problems();
    for p in &control {
        eprintln!("{TAG} {p}");
    }
    errors += control.len();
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
        let mut leaks = leak_problems(label, &file, &bytes, &prefixes, MAIN_SEPARATOR_STR);
        if FLOAT_FREE_PACKAGES.contains(&name.as_str()) {
            leaks.extend(float_code_problems(label, &file, &bytes));
        }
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
            BaseRead::Missing => {
                // R13-X7：不再静默跳过——明说跳过并记一条预警（退出码不受影响）
                for (level, text) in base_missing_lines(rev) {
                    println!("{TAG} {text}");
                    if level == Level::Warn {
                        warnings += 1;
                    }
                }
            }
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
    // R13-X7 静态校验：上限比登记的上次实测高出一个步长以上 → 预警「应 --update 下调」（不判红）
    for text in stale_max_warnings(&budget) {
        println!("{TAG} {text}");
        warnings += 1;
    }

    if !dist_path.is_dir() {
        eprintln!("{TAG} 产物目录不存在：{dist_shown}（先 cargo xtask build-ui）");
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
            .join("xtask/fixtures/ui-size-vectors.json");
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

    /// W-7 的字节特征与 ovl-float 报告 §6 给的十六进制逐字节一致。按十六进制文本比：测试可执行文件里也不放特征的原样字节，
    /// [`w7_float_control_reads_the_running_executable`] 才只会命中 core 的表。
    #[test]
    fn w7_float_signatures_match_report() {
        let hex = |inverted: u64| {
            signature(inverted)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(hex(GRISU_POW10_0), "df 45 1a 3d 03 cf 1a e6");
        assert_eq!(hex(GRISU_POW10_1), "ca c6 9a c7 17 fe 70 ab");
        assert_eq!(hex(DEC2FLT_POW5_0), "5a d6 3b 92 d6 53 f4 ee");
    }

    /// W-7：内存里拼的字节驱动——grisu 两段都对上才命中、dec2flt 一段即命中、干净无问题。
    #[test]
    fn w7_float_code_problems() {
        let check = |bytes: &[u8]| float_code_problems("悬浮层包", "hm-ui-overlay_bg.wasm", bytes);
        let (first, second, pow5) = (
            signature(GRISU_POW10_0),
            signature(GRISU_POW10_1),
            signature(DEC2FLT_POW5_0),
        );
        // grisu 表头两项：(尾数 u64, e = -1087 i16, k = -308 i16, 4 B 填充)，第二项尾数换成 `next`
        let grisu_table = |next: &[u8]| -> Vec<u8> {
            let mut b = vec![0x11; 5];
            b.extend_from_slice(&first);
            b.extend_from_slice(&[0xc1, 0xfb, 0xcc, 0xfe, 0, 0, 0, 0]);
            b.extend_from_slice(next);
            b.extend_from_slice(&[0x22; 3]);
            b
        };
        let none: Vec<String> = Vec::new();

        assert_eq!(check(b""), none, "空");
        assert_eq!(check(b"\0asm\x01\0\0\0 clean 1.5 2.25\0"), none, "干净");

        assert_eq!(
            check(&grisu_table(&[0u8; 8])),
            none,
            "只有前一段 grisu 特征、后一段不对：不命中"
        );
        assert_eq!(
            check(&[first, second].concat()),
            none,
            "两段紧挨（相隔 8 B 而非 16 B）：不命中"
        );
        let mut truncated = vec![0x11; 3];
        truncated.extend_from_slice(&first);
        truncated.extend_from_slice(&[0; 4]);
        assert_eq!(
            check(&truncated),
            none,
            "前一段后不足 16 + 8 B：不命中、不越界"
        );

        let grisu = check(&grisu_table(&second));
        assert_eq!(grisu.len(), 1, "{grisu:?}");
        assert!(
            grisu[0].starts_with("悬浮层包 hm-ui-overlay_bg.wasm 含 core flt2dec"),
            "{grisu:?}"
        );
        assert!(
            grisu[0].contains(" 1 处：W-7：链入了 Rust 浮点格式化"),
            "{grisu:?}"
        );
        assert!(grisu[0].ends_with("见 ovl-float 报告"), "{grisu:?}");

        let dec2flt = check(&[b"\0\0".as_slice(), &pow5, b"\x3f\x3b"].concat());
        assert_eq!(dec2flt.len(), 1, "{dec2flt:?}");
        assert!(dec2flt[0].contains("core dec2flt"), "{dec2flt:?}");
        assert!(
            dec2flt[0].contains(" 1 处：W-7：链入了 Rust 浮点解析"),
            "{dec2flt:?}"
        );

        // 主窗包同一口径（TD-E-55a 起也受 W-7 约束）
        let both = float_code_problems(
            "主窗包",
            "hm-ui-0123456789abcdef_bg.wasm",
            &[grisu_table(&second), pow5.to_vec(), vec![0], pow5.to_vec()].concat(),
        );
        assert_eq!(both.len(), 2, "{both:?}");
        assert!(both[0].contains("浮点格式化"), "先报格式化：{both:?}");
        assert!(
            both[1].starts_with("主窗包 hm-ui-0123456789abcdef_bg.wasm 含 core dec2flt"),
            "{both:?}"
        );
        assert!(
            both[1].contains(" 2 处：W-7：链入了 Rust 浮点解析"),
            "{both:?}"
        );
    }

    /// W-7 正对照（NEW-r15c-b2hb-01）：合成字节驱动——两种特征都在则无问题；缺任一种（模拟工具链换表）即逐条报红，
    /// 文案点明「特征字节失效、W-7 不可信」。
    #[test]
    fn w7_float_control_problems() {
        let check = |bytes: &[u8]| float_control_problems("xtask 可执行文件", "xtask.exe", bytes);
        let (first, second, pow5) = (
            signature(GRISU_POW10_0),
            signature(GRISU_POW10_1),
            signature(DEC2FLT_POW5_0),
        );
        // 与 core 的表同形：grisu 表头两项相隔 16 B + 别处一段 dec2flt
        let grisu_pair = [
            first.as_slice(),
            &[0xc1, 0xfb, 0xcc, 0xfe, 0, 0, 0, 0],
            &second,
        ]
        .concat();
        let both = [
            b"MZ\x90\0".as_slice(),
            &grisu_pair,
            &[0x33; 7],
            &pow5,
            b"\0",
        ]
        .concat();
        assert_eq!(
            check(&both),
            Vec::<String>::new(),
            "两种特征都命中：正对照通过"
        );

        let none = check(b"MZ\x90\0 clean 1.5 2.25\0");
        assert_eq!(none.len(), 2, "两种都缺报两条：{none:?}");
        assert!(
            none[0].contains("grisu CACHED_POW10"),
            "先报格式化：{none:?}"
        );
        assert!(none[1].contains("POWER_OF_FIVE_128"), "{none:?}");
        for line in &none {
            assert!(
                line.starts_with("xtask 可执行文件 xtask.exe 未命中 "),
                "{line}"
            );
            assert!(line.contains("W-7 正对照失败"), "{line}");
            assert!(
                line.contains("特征字节失效，W-7 检查不可信，请重新取特征"),
                "{line}"
            );
        }

        let no_dec2flt = check(&grisu_pair);
        assert_eq!(no_dec2flt.len(), 1, "{no_dec2flt:?}");
        assert!(
            no_dec2flt[0].contains("POWER_OF_FIVE_128"),
            "{no_dec2flt:?}"
        );

        // grisu 只剩前一段（模拟表被改 / 拆开）：成对特征不成立，照样报红
        let split = [first.as_slice(), &[0u8; 24], &pow5].concat();
        let no_grisu = check(&split);
        assert_eq!(no_grisu.len(), 1, "{no_grisu:?}");
        assert!(no_grisu[0].contains("grisu CACHED_POW10"), "{no_grisu:?}");

        // 同一份字节：包的口径（不得命中）与正对照口径（必须命中）恰好互补
        assert_eq!(
            float_code_problems("悬浮层包", "x.wasm", &both).len(),
            2,
            "同一份字节在包的口径下两条都红"
        );
    }

    /// W-7 正对照取运行中的可执行文件：本测试程序与 xtask 同一工具链编译、同样自带那次浮点格式化与解析，两种特征都命中。
    #[test]
    fn w7_float_control_reads_the_running_executable() {
        assert_eq!(exe_float_control_problems(), Vec::<String>::new());
    }

    /// W-7 查的包名与仓库预算的包一一对应：改了包名而这里没跟，检查会静默失效；新增的包也默认不许链入 Rust 浮点。
    #[test]
    fn w7_float_free_packages_match_repo_budget() {
        let path = util::repo_root().unwrap().join(BUDGET_FILE);
        let budget: Value = serde_json::from_str(&util::read_text(&path).unwrap()).unwrap();
        let mut names: Vec<&str> = budget["packages"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        names.sort_unstable();
        assert_eq!(
            names, FLOAT_FREE_PACKAGES,
            "预算里的包都受 W-7 约束（主窗包设置页的浮点走 JS 后不再例外）"
        );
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

    /// NEW-c13ci-03：`warnRatio ≤ 1 − roundTo / margin` 自检（与 JS 版同名用例同口径）——满足时最差的下调也不预警，
    /// 不满足判配置错误（照它下调完即预警）；仓库预算两包满足。
    #[test]
    fn warn_ratio_must_leave_room_after_ratchet() {
        let v = vectors();
        // 最差实测：gz + margin 比 roundTo 的整数倍少 1 B → 下调后余量只剩 margin − roundTo + 1 = 4001 B（悬浮层 5000 / 1000）
        let worst = measured_of(&serde_json::json!({
            "overlay": { "file": "hm-ui-overlay_bg.wasm", "gz": 135_999, "raw": 300_000 }
        }));
        let warns_after_update = |budget: &Value| -> Vec<String> {
            let (next, changes) = apply_update(budget, &worst, "2026-10-10", "cccc3333");
            assert_eq!(
                changes,
                ["已下调：悬浮层包 上限 150000 → 140000 B"],
                "夹具：悬浮层按棘轮下调"
            );
            evaluate(&next, &worst)
                .into_iter()
                .filter(|(level, _)| *level == Level::Warn)
                .map(|(_, text)| text)
                .collect()
        };
        // 满足：向量夹具 warnRatio 0.8，悬浮层恰在边界（0.8 = 1 − 1000 / 5000）——校验通过，4001 B ≥ 4000 B 不预警
        let ok = budget_of(&v, &serde_json::json!({}));
        assert_eq!(validate_budget(&ok), Vec::<String>::new());
        assert_eq!(warns_after_update(&ok), Vec::<String>::new());
        // 不满足：0.9 > 1 − 1000 / 5000——校验报配置错误并说明原因；照这份配置下调，4001 B < 4500 B 立刻预警
        let bad = budget_of(&v, &serde_json::json!({ "warnRatio": 0.9 }));
        let problems = validate_budget(&bad);
        assert_eq!(problems.len(), 1, "{problems:?}");
        let p = &problems[0];
        assert!(
            p.starts_with("packages.overlay.margin 与 warnRatio、roundTo 不相容"),
            "{p}"
        );
        assert!(p.contains("warnRatio ≤ 1 − roundTo / margin"), "{p}");
        assert!(p.contains("（现为 0.9 > 1 − 1000 / 5000）"), "{p}");
        assert!(p.contains("每次下调完都会预警（配置错误）"), "{p}");
        assert_eq!(
            warns_after_update(&bad),
            ["预警：悬浮层包 余量 4001 B，已不足余量基准 5000 B 的 90%（已到上限的 97.1%）"]
        );
        // 仓库预算：warnRatio 0.5，主窗 0.5 ≤ 1 − 1000 / 10000 = 0.9，悬浮层 0.5 ≤ 1 − 1000 / 5000 = 0.8
        let path = util::repo_root().unwrap().join(BUDGET_FILE);
        let repo: Value = serde_json::from_str(&util::read_text(&path).unwrap()).unwrap();
        let ratio = repo["warnRatio"].as_f64().unwrap();
        let round_to = repo["roundTo"].as_u64().unwrap();
        for (name, pkg) in repo["packages"].as_object().unwrap() {
            let margin = pkg["margin"].as_u64().unwrap();
            assert!(
                ratio * margin as f64 <= margin as f64 - round_to as f64,
                "{name}：warnRatio {ratio} > 1 − {round_to} / {margin}"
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

    /// R13-X7：静态校验 `max − last.gz > step` 记预警；基线无预算文件时明说跳过并记一条预警；`ruleChanges` 路径覆盖口径
    /// （与 JS 版同一份向量）。
    #[test]
    fn vectors_stale_and_base_missing() {
        let v = vectors();
        for case in cases(&v, "stale") {
            let budget = budget_of(&v, &case["budget"]);
            assert_eq!(
                stale_max_warnings(&budget),
                strings(&case["warnings"]),
                "{}",
                case["name"]
            );
        }
        for case in cases(&v, "baseMissing") {
            let lines: Vec<(String, String)> = base_missing_lines(case["rev"].as_str().unwrap())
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
            assert_eq!(lines, expected, "{}", case["rev"]);
            assert!(
                lines.iter().any(|(level, _)| level == "warn"),
                "须记一条预警"
            );
        }
        let repo: Value = serde_json::from_str(
            &util::read_text(&util::repo_root().unwrap().join(BUDGET_FILE)).unwrap(),
        )
        .unwrap();
        assert_eq!(
            compare_with_base(&repo, &repo, "HEAD"),
            (Vec::new(), Vec::new()),
            "仓库预算对自身不该有改动"
        );
        for case in cases(&v, "covers") {
            assert_eq!(
                covers(
                    case["rule"].as_str().unwrap(),
                    case["path"].as_str().unwrap()
                ),
                case["covered"].as_bool().unwrap(),
                "{case}"
            );
        }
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
            };
            assert_eq!(got, Ok(expected), "{argv:?}");
        }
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

    /// NEW-r15c-b2hb-02：预算文件的说明文字不再引用已随 de-npm 删除的 `scripts/check-ui-size.mjs` 与 `npm run build:ui`。
    #[test]
    fn repo_budget_about_names_xtask() {
        let path = util::repo_root().unwrap().join(BUDGET_FILE);
        let budget: Value = serde_json::from_str(&util::read_text(&path).unwrap()).unwrap();
        let about = budget["about"].as_str().unwrap();
        assert!(!about.contains("check-ui-size.mjs"), "{about}");
        assert!(about.contains("cargo xtask ui-size"), "{about}");
        let method = budget["method"]["description"].as_str().unwrap();
        assert!(!method.contains("npm run"), "{method}");
    }
}
