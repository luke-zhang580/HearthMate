//! `dead-pub-fns`（JS 版已随 de-npm 删除）：生产不可达的 `pub fn` 棘轮（IR2-B-09）与 `Result<_, String>`
//! 棘轮（IR2-B-04）。
//!
//! 扫 `hm-core` / `hm-data` / `hm-memory` / `hm-domain` 生产代码里定义的 `pub fn` / `pub(crate) fn`，统计名字在
//! **全工作区生产代码**里另有几处出现；0 处即「生产不可达」，再按测试代码里有没有出现分成
//! 「仅测试引用」与「零引用」。口径（词法级、只会少报）见 JS 版头注释，这里逐项照抄：
//!   - 生产代码 = 去掉注释 / 字符串、测试 cfg 条目后的源码；包括只由 test 或约定的
//!     `test-support` feature 启用的条目，其他 feature / 生产分支不排除（`test-support` 只在 dev-dependencies
//!     里打开、不进 default，由 `repo_locks::test_support_feature_stays_in_dev_dependencies` 守住）；
//!     `tests/`、`benches/`、`*_tests.rs`、`test_support.rs`、`hm-golden` 整个 crate 算测试；
//!   - 引用 = 名字作为小写标识符出现（一行记一次；定义那一行扣掉）；`new` / `default` / `fmt` / `from` 跳过；
//!   - serde 属性里按字符串写的函数路径（`serialize_with = "…"` 等）算生产引用。
//!
//! 另有两道自检（r15d d-npm 从 JS 版用例 `src/test/deadPubFns.test.ts` 移植）：扫到的定义数不超过 [`MIN_DEFS`]
//! 说明扫描坏了（棘轮会空转变绿），以及 IR2-B-09 清掉的 11 个名字（[`GONE_PUB_FNS`]）不许重新落进生产不可达。
//! 「serde 字符串引用确实被认作生产引用」的实仓断言在单测里（`real_repo_scan_is_sane`）。
//!
//! 用法：`cargo xtask dead-pub-fns`，逐条打印；任一棘轮超上限、自检不过或有回流，退出码 1。参数一律忽略（同 JS 版）。
//! 两个上限常量与 JS 版同值、同时回写（编排者合并后统一改）。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::ExitCode;
use std::sync::LazyLock;

use regex::Regex;

use super::lint_attrs::{list_rust_files, mask_cfg_test_source, mask_rust_source};
use crate::util;

/// 生产不可达的 `pub fn` 上限（零引用 + 仅测试引用；r8：47；r10：45）。只许下调。JS 版已随 de-npm 删除，
/// 只剩这一处。
const DEAD_PUB_FN_MAX: usize = 45;

/// `Result<_, String>` 的棘轮上限（2026-10-18 卡库与战绩持久化保留 FsError 后实测 49）。只许减少。
const STRING_ERROR_RESULT_MAX: usize = 49;

/// 扫描自检：定义方 crate 里扫到的 `pub fn` 不超过这个数就说明扫描坏了（路径 / 正则失灵时棘轮会空转变绿）。
/// 同 JS 版用例的 `defs > 500`；r15d 时实仓约 1700。
const MIN_DEFS: usize = 500;

/// IR2-B-09（审阅在 4fe3aac 数出 58 个生产不可达）那一轮删掉或改接生产入口的 11 个 `pub fn`：再落进
/// 「零引用 / 仅测试引用」就是回流。其中几个今天仍在、由生产入口调用，所以判的是「重新成为生产不可达」，
/// 不是「名字再出现」（同 JS 版 `deadPubFns.test.ts`）。
const GONE_PUB_FNS: [&str; 11] = [
    "replay_with_report",
    "fetch_card_art_upstream",
    "list_corrupt_backups",
    "meta_stats_or_null",
    "demo_mode_enabled",
    "to_vm_map",
    "restore_user_data_files",
    "allows_host",
    "apply_bacon_subset_tag",
    "fetch_bg_leaderboard_region",
    "match_streak_from",
];

static CFG_TEST_RE: LazyLock<Regex> = LazyLock::new(|| {
    util::js_re(concat!(
        r#"#\[<ws>*cfg<ws>*\(<ws>*(?:test|all<ws>*\(<ws>*test<ws>*(?:,[^\]]*)?\)|"#,
        r#"feature<ws>*=<ws>*"test-support"|any<ws>*\(<ws>*(?:"#,
        r#"test<ws>*,<ws>*feature<ws>*=<ws>*"test-support"|"#,
        r#"feature<ws>*=<ws>*"test-support"<ws>*,<ws>*test"#,
        r#")<ws>*,?<ws>*\))<ws>*\)<ws>*\]"#,
    ))
});
static WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| util::js_re(r"(?-u:\b)[a-z_][a-z_0-9]*(?-u:\b)"));
static SERDE_REF_RE: LazyLock<Regex> = LazyLock::new(|| {
    util::js_re(
        r#"(?-u:\b)(?:serialize_with|deserialize_with|with|default|skip_serializing_if)<ws>*=<ws>*"([A-Za-z_][A-Za-z0-9_:]*)""#,
    )
});
static DEF_RE: LazyLock<Regex> = LazyLock::new(|| {
    util::js_re(r"^<ws>*pub(?:\(crate\))?<ws>+(?:const<ws>+)?fn<ws>+([a-z_0-9]+)")
});
static RESULT_RE: LazyLock<Regex> = LazyLock::new(|| util::js_re(r"(?-u:\b)Result<"));

/// 定义方：这四个 crate 的生产 `pub fn`（hm-app 是二进制装配层，另有 rustc 的死代码告警兜着）。
/// hm-domain（WP-2C P0-2）：从 hm-app 下沉的 `pub fn` 一出 hm-app 就没有 rustc 死代码告警兜着，不登记就静默漏数。
const DEF_CRATES: [&str; 4] = ["hm-core", "hm-data", "hm-memory", "hm-domain"];
/// 不计引用的通用方法名。
const SKIP_NAMES: [&str; 4] = ["new", "default", "fmt", "from"];
/// 字符串错误棘轮统计的 crate。hm-domain（WP-2C P0-2）：hm-app 的
/// `Result<_, String>` 随模块下沉搬过去时仍计数，不会从棘轮里静默消失；新 crate 起步计 0，上限不变。
const STRING_ERROR_CRATES: [&str; 4] = ["hm-core", "hm-data", "hm-app", "hm-domain"];

fn is_def_crate(name: &str) -> bool {
    DEF_CRATES.contains(&name)
}

fn is_skip_name(name: &str) -> bool {
    SKIP_NAMES.contains(&name)
}

fn is_string_error_crate(name: &str) -> bool {
    STRING_ERROR_CRATES.contains(&name)
}

/// 不在根工作区里的 crate（根 Cargo.toml `exclude`）：既不定义也不引用生产 `pub fn`。
fn is_outside_workspace(rel: &str) -> bool {
    rel.starts_with("crates/hm-ui/")
}

/// 整份文件都算测试的路径（相对仓库根，`/` 分隔）。
pub(crate) fn is_test_file(rel: &str) -> bool {
    rel.contains("/tests/")
        || rel.ends_with("_tests.rs")
        || rel.contains("/benches/")
        || rel.ends_with("test_support.rs")
        || rel.starts_with("crates/hm-golden/")
}

fn line_at(text: &str, idx: usize) -> usize {
    text.as_bytes()[..idx.min(text.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
}

/// `#[cfg(test)]` 条目的终点（字节下标）：带花括号的到配对的 `}`；不带的到圆括号外的第一个
/// `;` 或 `,`；结构体最后一项没有逗号时到所在块的 `}`（不含）。
fn cfg_item_end(b: &[u8], from: usize) -> usize {
    let mut j = from;
    let mut depth = 0i64;
    let mut parens = 0i64;
    let mut started = false;
    while j < b.len() {
        match b[j] {
            b'{' => {
                depth += 1;
                started = true;
            }
            b'}' => {
                if !started {
                    break;
                }
                depth -= 1;
                if depth == 0 {
                    j += 1;
                    break;
                }
            }
            b'(' | b'[' if !started => parens += 1,
            b')' | b']' if !started => parens -= 1,
            b';' | b',' if !started && parens == 0 => {
                j += 1;
                break;
            }
            _ => {}
        }
        j += 1;
    }
    j
}

/// 逐行标出测试 cfg 条目。接收原源码，以免普通掩码丢失 feature 名后误判生产 feature。
pub(crate) fn cfg_test_line_mask(src: &str) -> Vec<bool> {
    let masked = mask_cfg_test_source(src);
    let mut mask = vec![false; masked.split('\n').count()];
    for m in CFG_TEST_RE.find_iter(&masked) {
        let end = cfg_item_end(masked.as_bytes(), m.end());
        let first = line_at(&masked, m.start());
        let last = line_at(&masked, end);
        for slot in mask.iter_mut().take(last + 1).skip(first) {
            *slot = true;
        }
    }
    mask
}

/// serde 属性里按字符串写的函数路径 → 末段函数名（`serialize_with = "crate::cards::f"` → `f`）。
fn serde_string_refs(line: &str) -> Vec<&str> {
    SERDE_REF_RE
        .captures_iter(line)
        .filter_map(|c| c.get(1))
        .filter_map(|m| m.as_str().split("::").last())
        .collect()
}

struct Def {
    name: String,
    file: String,
    line: usize,
}

#[derive(Default)]
struct Counts {
    prod: HashMap<String, usize>,
    test: HashMap<String, usize>,
    /// `prod` 里有几行只靠 serde 字符串引用才计上（同一行另有同名标识符的不算）。
    serde: HashMap<String, usize>,
}

fn scan_file(rel: &str, src: &str, counts: &mut Counts, defs: &mut Vec<Def>) {
    let masked = mask_rust_source(src);
    let mask = cfg_test_line_mask(src);
    let test_file = is_test_file(rel);
    let raw_lines: Vec<&str> = src.split('\n').collect();
    let crate_name = rel.split('/').nth(1).unwrap_or("");
    for (i, line) in masked.split('\n').enumerate() {
        let is_test = test_file || mask.get(i).copied().unwrap_or(false);
        let mut words: HashSet<&str> = WORD_RE.find_iter(line).map(|m| m.as_str()).collect();
        if !is_test {
            for r in serde_string_refs(raw_lines.get(i).copied().unwrap_or("")) {
                if words.insert(r) {
                    *counts.serde.entry(r.to_string()).or_default() += 1;
                }
            }
        }
        let map = if is_test {
            &mut counts.test
        } else {
            &mut counts.prod
        };
        for w in words {
            *map.entry(w.to_string()).or_default() += 1;
        }
        if is_test || !is_def_crate(crate_name) {
            continue;
        }
        if let Some(name) = DEF_RE.captures(line).and_then(|c| c.get(1)) {
            defs.push(Def {
                name: name.as_str().to_string(),
                file: rel.to_string(),
                line: i + 1,
            });
        }
    }
}

struct DeadScan {
    dead: Vec<Def>,
    test_only: Vec<Def>,
    defs: usize,
    /// 只靠 serde 字符串引用（`serialize_with = "…"` 等）才可达的定义：去掉这类引用它们就会落进生产不可达。
    serde_only: Vec<Def>,
}

fn scan_dead_pub_fns(root: &Path) -> crate::Result<DeadScan> {
    let mut counts = Counts::default();
    let mut defs = Vec::new();
    for rel in list_rust_files(root)? {
        // hm-ui（WASM，根工作区 exclude）里的同名标识符不算本工作区的生产引用（R7-X3）
        if is_outside_workspace(&rel) {
            continue;
        }
        let src = util::read_text(&root.join(&rel))?;
        scan_file(&rel, &src, &mut counts, &mut defs);
    }
    Ok(tally(&counts, defs))
}

/// 按引用计数把定义分成零引用 / 仅测试引用（另记只靠 serde 字符串引用才可达的）。
fn tally(counts: &Counts, defs: Vec<Def>) -> DeadScan {
    let total = defs.len();
    let mut dead = Vec::new();
    let mut test_only = Vec::new();
    let mut serde_only = Vec::new();
    for d in defs {
        if is_skip_name(&d.name) {
            continue;
        }
        // 定义那一行自己算一次：生产里另有出现（≥ 2）即可达
        let prod = counts.prod.get(&d.name).copied().unwrap_or(0);
        if prod > 1 {
            let serde = counts.serde.get(&d.name).copied().unwrap_or(0);
            if prod.saturating_sub(serde) <= 1 {
                serde_only.push(d);
            }
            continue;
        }
        if counts.test.get(&d.name).copied().unwrap_or(0) > 0 {
            test_only.push(d);
        } else {
            dead.push(d);
        }
    }
    DeadScan {
        dead,
        test_only,
        defs: total,
        serde_only,
    }
}

/// 回流：[`GONE_PUB_FNS`] 里的名字又出现在零引用 / 仅测试引用里。
fn reflowed(scan: &DeadScan) -> Vec<&Def> {
    scan.dead
        .iter()
        .chain(&scan.test_only)
        .filter(|d| GONE_PUB_FNS.contains(&d.name.as_str()))
        .collect()
}

/// 从 `start`（`Result<` 之后）起，泛型参数在本行闭合且最后一个顶层参数恰为 `String`。
fn last_param_is_string(line: &str, start: usize) -> bool {
    let b = line.as_bytes();
    let mut depth = 0i64;
    let mut from = start;
    let mut params: Vec<&str> = Vec::new();
    let mut k = start;
    while k < b.len() {
        let ch = b[k];
        if ch == b'-' && b.get(k + 1) == Some(&b'>') {
            k += 2;
            continue;
        }
        match ch {
            b'<' | b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'>' => {
                if depth == 0 {
                    params.push(&line[from..k]);
                    return params.len() >= 2
                        && params.last().is_some_and(|p| util::js_trim(p) == "String");
                }
                depth -= 1;
            }
            b',' if depth == 0 => {
                params.push(&line[from..k]);
                from = k + 1;
            }
            _ => {}
        }
        k += 1;
    }
    false
}

/// 一行（已掩码）里 `Result<…>` 的最后一个顶层泛型参数恰为 `String` 的次数；`<` 没在本行闭合的不算。
fn string_error_results_in(line: &str) -> usize {
    RESULT_RE
        .find_iter(line)
        .filter(|m| last_param_is_string(line, m.end()))
        .count()
}

/// 扫 `hm-core` / `hm-data` / `hm-app` / `hm-domain` 生产代码里的 `Result<_, String>`：`(文件, 行号)`，同一行两处记两条。
fn scan_string_error_results(root: &Path) -> crate::Result<Vec<(String, usize)>> {
    let mut out = Vec::new();
    for rel in list_rust_files(root)? {
        let crate_name = rel.split('/').nth(1).unwrap_or("");
        if !is_string_error_crate(crate_name) || is_test_file(&rel) {
            continue;
        }
        let src = util::read_text(&root.join(&rel))?;
        let masked = mask_rust_source(&src);
        let mask = cfg_test_line_mask(&src);
        for (i, line) in masked.split('\n').enumerate() {
            if mask.get(i).copied().unwrap_or(false) {
                continue;
            }
            let n = string_error_results_in(line);
            out.extend(std::iter::repeat_n((rel.clone(), i + 1), n));
        }
    }
    Ok(out)
}

pub fn run(_args: &[String]) -> crate::Result<ExitCode> {
    let root = util::repo_root()?;
    let scan = scan_dead_pub_fns(&root)?;
    let mut failed = false;
    for d in &scan.dead {
        println!("零引用     {}:{} {}", d.file, d.line, d.name);
    }
    for d in &scan.test_only {
        println!("仅测试引用 {}:{} {}", d.file, d.line, d.name);
    }
    let total = scan.dead.len() + scan.test_only.len();
    println!(
        "dead-pub-fns：{} 个 pub fn，生产不可达 {total}（零引用 {}、仅测试 {}），上限 {DEAD_PUB_FN_MAX}",
        scan.defs,
        scan.dead.len(),
        scan.test_only.len()
    );
    println!(
        "dead-pub-fns：serde 字符串引用（serialize_with = \"…\" 等）救回 {} 个",
        scan.serde_only.len()
    );
    if total > DEAD_PUB_FN_MAX {
        eprintln!("dead-pub-fns：超过上限——删掉或接上新增的生产不可达 pub fn");
        failed = true;
    }
    if scan.defs <= MIN_DEFS {
        eprintln!(
            "dead-pub-fns：只扫到 {} 个 pub fn（自检下限 {MIN_DEFS}），扫描不作数——查 list_rust_files / DEF_RE",
            scan.defs
        );
        failed = true;
    }
    for d in reflowed(&scan) {
        eprintln!(
            "dead-pub-fns：回流 {}:{} {}——IR2-B-09 删掉 / 改接生产入口的 pub fn 又成了生产不可达",
            d.file, d.line, d.name
        );
        failed = true;
    }
    let string_errors = scan_string_error_results(&root)?;
    for (file, line) in &string_errors {
        println!("Result<_, String> {file}:{line}");
    }
    println!(
        "string-error-results：{} 处，上限 {STRING_ERROR_RESULT_MAX}（IR2-B-04）",
        string_errors.len()
    );
    if string_errors.len() > STRING_ERROR_RESULT_MAX {
        eprintln!("string-error-results：超过上限——新代码请用错误枚举");
        failed = true;
    }
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 不在根工作区里的 crate（hm-ui）按前缀排除，工作区内的 crate 照常扫描。
    #[test]
    fn hm_ui_is_outside_workspace() {
        assert!(is_outside_workspace("crates/hm-ui/src/main.rs"));
        assert!(!is_outside_workspace("crates/hm-core/src/lib.rs"));
    }

    /// 平移 `src/test/deadPubFns.test.ts`「#[cfg(test)] 条目逐行标成测试代码」。
    #[test]
    fn cfg_test_items_are_masked_line_by_line() {
        let src = [
            "pub fn live() {}",
            "#[cfg(test)]",
            "use super::x;",
            "fn after_use() {}",
            "#[cfg(all(test, windows))]",
            "mod tests {",
            "    fn t() { if x { y(); } }",
            "}",
            "fn tail() {}",
        ]
        .join("\n");
        assert_eq!(
            cfg_test_line_mask(&src),
            [false, true, true, false, true, true, true, true, false]
        );
        let fields = [
            "struct S {",
            "    a: u8,",
            "    #[cfg(test)]",
            "    flag: bool,",
            "    b: u8,",
            "    #[cfg(test)]",
            "    last: [u8; 2]",
            "}",
            "pub fn live2(x: S) -> S { S { a: 1, #[cfg(test)] flag: false, b: f(1, 2) } }",
            "#[cfg(test)]",
            "const T: [u8; 2] = [1, 2];",
            "fn tail2() {}",
        ]
        .join("\n");
        assert_eq!(
            cfg_test_line_mask(&fields),
            [false, false, true, true, false, true, true, true, true, true, true, false]
        );
        for (attr, test_only) in [
            (r#"#[cfg(any(test, feature = "test-support"))]"#, true),
            ("#[cfg(any(\nfeature = \"test-support\", test,\n))]", true),
            (r#"#[cfg(feature = "test-support")]"#, true),
            ("#[cfg(all(test, windows))]", true),
            (r#"#[cfg(any(test, feature = "production"))]"#, false),
            (
                r#"#[cfg(any(test, feature = "test-support", windows))]"#,
                false,
            ),
            ("#[cfg(any(test, windows))]", false),
            ("#[cfg(not(test))]", false),
            ("#[cfg(all(testing, windows))]", false),
            (r#"// #[cfg(any(test, feature = "test-support"))]"#, false),
            (
                r##"const S: &str = r#"#[cfg(any(test, feature = "test-support"))]"#;"##,
                false,
            ),
        ] {
            let src = format!("// 中文 😀\n{attr}\npub fn fixture() {{}}\npub fn live() {{}}");
            let mask = cfg_test_line_mask(&src);
            assert!(!mask[0] && !mask[mask.len() - 1], "{attr}");
            assert_eq!(mask[mask.len() - 2], test_only, "{attr}");
            let mut defs = Vec::new();
            scan_file(
                "crates/hm-memory/src/fixture.rs",
                &src,
                &mut Counts::default(),
                &mut defs,
            );
            assert_eq!(
                defs.iter().any(|d| d.name == "fixture"),
                !test_only,
                "{attr}"
            );
            assert!(defs.iter().any(|d| d.name == "live"), "{attr}");
        }
        assert!(is_test_file("crates/hm-app/tests/ts_contract.rs"));
        assert!(is_test_file("crates/hm-app/src/app_drain_tests.rs"));
        assert!(is_test_file("crates/hm-core/src/test_support.rs"));
        assert!(is_test_file("crates/hm-golden/src/lib.rs"));
        assert!(!is_test_file("crates/hm-core/src/replay.rs"));
    }

    /// 平移 `deadPubFns.test.ts`「Result<_, String> 按行计」的纯函数断言。
    #[test]
    fn string_error_results_per_line() {
        assert_eq!(
            string_error_results_in("pub fn f() -> Result<(), String> {"),
            1
        );
        assert_eq!(
            string_error_results_in("fn g(r: Result<(Vec<u8>, Option<i64>), String>) {}"),
            1
        );
        assert_eq!(
            string_error_results_in("let x: Option<Result<a::B, String>> = None;"),
            1
        );
        assert_eq!(
            string_error_results_in("fn h() -> Result<BTreeMap<String, String>, Error> {"),
            0
        );
        assert_eq!(
            string_error_results_in("type F = fn(&Path) -> Result<(), String>;"),
            1
        );
        assert_eq!(
            string_error_results_in("fn k() -> Result<String, MyError> {"),
            0
        );
        assert_eq!(string_error_results_in("type R = io::Result<String>;"), 0);
    }

    #[test]
    fn serde_refs_take_last_path_segment() {
        assert_eq!(
            serde_string_refs(r#"#[serde(serialize_with = "crate::cards::f", default = "g")]"#),
            ["f", "g"]
        );
        assert!(serde_string_refs(r#"#[serde(xwith = "f")]"#).is_empty());
    }

    fn scan_sources(files: &[(&str, &str)]) -> DeadScan {
        let mut counts = Counts::default();
        let mut defs = Vec::new();
        for (rel, src) in files {
            scan_file(rel, src, &mut counts, &mut defs);
        }
        tally(&counts, defs)
    }

    fn names(defs: &[Def]) -> Vec<&str> {
        defs.iter().map(|d| d.name.as_str()).collect()
    }

    /// 平移 `deadPubFns.test.ts`「本轮删掉的不许回来」：名单里的名字重新成为生产不可达（仅测试 / 零引用）即回流；
    /// 有生产调用的同名函数照常放行，不在名单里的生产不可达只进棘轮计数、不算回流。
    #[test]
    fn gone_pub_fns_must_not_become_unreachable_again() {
        let distinct: HashSet<&str> = GONE_PUB_FNS.into_iter().collect();
        assert_eq!(distinct.len(), 11);
        let scan = scan_sources(&[
            (
                "crates/hm-data/src/net/http_client.rs",
                "pub fn allows_host(h: &str) -> bool { true }\n\
                 pub(crate) fn fresh_helper() {}\n\
                 pub fn to_vm_map() {}\n",
            ),
            (
                "crates/hm-app/src/stores.rs",
                "fn wire() { hm_data::to_vm_map(); }\n",
            ),
            (
                "crates/hm-data/tests/net.rs",
                "fn t() { allows_host(\"x\"); }\n",
            ),
        ]);
        assert_eq!(names(&scan.test_only), ["allows_host"]);
        assert_eq!(names(&scan.dead), ["fresh_helper"]);
        let back: Vec<&str> = reflowed(&scan).iter().map(|d| d.name.as_str()).collect();
        assert_eq!(back, ["allows_host"]);

        // 零引用的也算回流
        let scan = scan_sources(&[(
            "crates/hm-core/src/bg/tribes.rs",
            "pub fn apply_bacon_subset_tag() {}\n",
        )]);
        assert_eq!(reflowed(&scan).len(), 1);
        // 定义方之外（hm-app）的同名定义不进清单，自然也不回流
        let scan = scan_sources(&[(
            "crates/hm-app/src/ipc/data.rs",
            "pub fn restore_user_data_files() {}\n",
        )]);
        assert!(reflowed(&scan).is_empty());
    }

    /// serde 属性里按字符串写的路径算生产引用并单独记账；`#[cfg(test)]` 里的不算。
    #[test]
    fn serde_string_refs_keep_defs_reachable() {
        let src = [
            "struct C {",
            "    #[serde(",
            "        skip_serializing_if = \"Option::is_none\",",
            "        serialize_with = \"serialize_opt_f64_compact\"",
            "    )]",
            "    a: Option<f64>,",
            "    #[serde(default = \"crate::cards::dflt\")] b: u8, c: dflt_marker,",
            "}",
            "pub(crate) fn serialize_opt_f64_compact() {}",
            "pub(crate) fn dflt() -> u8 { 0 }",
            "pub(crate) fn dflt_marker() {}",
            "pub(crate) fn plain_dead() {}",
            "#[cfg(test)]",
            "mod tests {",
            "    #[derive(Serialize)]",
            "    struct T(#[serde(serialize_with = \"test_only_ser\")] u8);",
            "}",
            "pub(crate) fn test_only_ser() {}",
        ]
        .join("\n");
        let scan = scan_sources(&[("crates/hm-data/src/cards/mod.rs", &src)]);
        assert_eq!(
            names(&scan.serde_only),
            ["serialize_opt_f64_compact", "dflt"]
        );
        // dflt_marker 同一行另有标识符引用：可达但不靠 serde；测试模块里的 serde 引用不救 test_only_ser
        assert_eq!(names(&scan.dead), ["plain_dead", "test_only_ser"]);
        assert!(scan.test_only.is_empty());
    }

    /// 平移 `deadPubFns.test.ts` 的两条实仓断言：扫描自检（`defs > 500`）与 serde 字符串引用被认作生产引用；
    /// 顺带锁住实仓没有回流（run 里同样会红）。
    #[test]
    fn real_repo_scan_is_sane() {
        let root = util::repo_root().unwrap();
        let scan = scan_dead_pub_fns(&root).unwrap();
        assert!(
            scan.defs > MIN_DEFS,
            "只扫到 {} 个 pub fn，扫描不作数",
            scan.defs
        );
        let serde = names(&scan.serde_only);
        assert!(
            serde.contains(&"serialize_opt_f64_compact"),
            "crates/hm-data/src/cards/mod.rs 的 serialize_with = \"serialize_opt_f64_compact\" 应把它算作生产引用，\
             实得只靠 serde 引用可达的：{serde:?}"
        );
        let unreachable: Vec<&str> = names(&scan.dead)
            .into_iter()
            .chain(names(&scan.test_only))
            .collect();
        assert!(!unreachable.contains(&"serialize_opt_f64_compact"));
        let back: Vec<String> = reflowed(&scan)
            .iter()
            .map(|d| format!("{}:{} {}", d.file, d.line, d.name))
            .collect();
        assert!(back.is_empty(), "回流：{back:?}");
    }
}
