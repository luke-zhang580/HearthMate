//! `cargo xtask min-tests`（别名 `test-floor`）：cargo 测试的用例数下限守卫，接替原 JS 测试
//! 脚本（已随 de-npm 删除）的 `MIN_TESTS` / `MIN_TEST_FILES`（E-13 / IR2-B-11，r15-xtask-finish）。
//!
//! 为什么要它：`cargo test` 过滤串打错、集成测试文件改名后没编进来、`#[cfg]` 把整个模块关掉——这些都会让
//! 跑到的用例静默变少而退出码照样是 0；整条门禁链（CI、pre-push）只看退出码，回归保护就悄悄归零了
//! （记忆：「npm test 门禁零匹配会静默全绿」）。本任务数 libtest 打的 `test result:` 行，按套对照
//! `xtask/min-tests.json` 的下限判：
//!
//! - 一行 `test result:` 都解析不到 → 红（零匹配，或输出格式变了；解析不到不能当放行）；
//! - 有失败 / 有被过滤掉的用例 → 红（下限只对全量跑有意义）；
//! - 测试二进制数 < `minBinaries`、通过的用例数 < `minTests` → 红；
//! - 下限落后实测 10% 以上（比下限多 1 个以内不算，照顾只有两三个二进制的小套）**只预警、不判红**：打印该回写的
//!   `measured` 与下限（CI 上另发 `::warning::`），由编排者按门禁实测回写。外审 R4（10-10）：原来判红，新增测试
//!   就会把 CI 变红、每次都得手工回写，与「守住下限」的本意相反。
//! - 兜底：下限落后实测 **25% 以上即红**（work-fe r15b1 建议）——预警可以一直不理，但不能落后到删掉大批用例也不报。
//!
//! json 自身的口径（`--check`，以及每次判之前先查）：`floor(measured × 0.95) ≤ 下限 ≤ measured`。调低
//! 必须是一次有意的、写进提交信息的决定。数字由编排者按门禁实测回写（实现包不改）。
//!
//! 用法：
//!   cargo xtask min-tests --check                       # 只校验 xtask/min-tests.json
//!   cargo xtask min-tests --run [--suite <名>]…         # 按 json 登记的命令逐套跑 cargo test，再判
//!   cargo xtask min-tests --suite <名> --log <文件>     # 判一份已有的 cargo test 输出（stdout）
//!
//! `--run` 会编译并跑整套测试，属重型任务：共享开发机上先 `export HM_HEAVY=<全机锁脚本>`，每套 cargo test
//! 各自经它排一次锁；或整条命令经它跑。Windows 上 `--run` 先把正在运行的 `<target>/<profile>/xtask.exe`
//! 改名挪开（见 [`move_exe_aside`]），否则 workspace 套重新链接 xtask 时覆盖不了它。
//!
//! 退出码：0 = 达标；1 = 有问题（逐条打印）；2 = 参数错。

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::pre_push::{cargo_program, heavy_command};
use crate::util;

/// 下限 = 实测 × 0.95（向下取整）：比实测少 5% 以上即红（沿用已删 JS 版 run-tests.mjs 的 `FLOOR_RATIO`；外审 R4 订正旧注释「删 10%」）。
const FLOOR_RATIO: f64 = 0.95;
/// 实测超过「下限 ÷ 0.9」即算下限过时，只预警（沿用已删 JS 版的 `STALE_RATIO`）。
const STALE_RATIO: f64 = 0.9;
/// 兜底红线：实测超过「下限 ÷ 0.8」（下限落后实测 25% 以上）即红。R4 把「过时」改成预警后，下限可以一直不回写，
/// 删用例只要还在旧下限之上就不报——work-fe r15b1 验收建议加这道线，保证下限不会落后到形同虚设。
const LAG_RED_RATIO: f64 = 0.8;
/// 下限文件（相对仓库根）。
pub(crate) const FLOOR_FILE: &str = "xtask/min-tests.json";

static ANSI_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x1b\[[0-9;]*[A-Za-z]").expect("ANSI 转义的正则"));
static RESULT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; (?:\d+ measured; )?(\d+) filtered out",
    )
    .expect("libtest 汇总行的正则")
});

/// 一套测试的登记项。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Suite {
    pub(crate) name: String,
    /// `cargo` 之后的参数（第一个必须是 `test`）。
    pub(crate) cargo: Vec<String>,
    pub(crate) measured_tests: u64,
    pub(crate) measured_binaries: u64,
    pub(crate) measured_at: String,
    pub(crate) min_tests: u64,
    pub(crate) min_binaries: u64,
}

/// 一次 cargo test 输出的汇总。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tally {
    /// `test result:` 行数 = 跑到的测试二进制数（含 doc-tests）
    pub(crate) binaries: u64,
    pub(crate) passed: u64,
    pub(crate) failed: u64,
    pub(crate) ignored: u64,
    pub(crate) filtered: u64,
}

/// 数 libtest 的汇总行。只认行首（不缩进）的 `test result:`；先去掉 ANSI 颜色。
pub(crate) fn tally(output: &str) -> Tally {
    let mut t = Tally::default();
    for raw in output.lines() {
        let line = ANSI_RE.replace_all(raw, "");
        let Some(c) = RESULT_RE.captures(line.trim_end_matches('\r')) else {
            continue;
        };
        let n = |i: usize| c[i].parse::<u64>().unwrap_or(0);
        t.binaries += 1;
        t.passed += n(1);
        t.failed += n(2);
        t.ignored += n(3);
        t.filtered += n(4);
    }
    t
}

/// `floor(x × 0.95)`
fn floor_of(x: u64) -> u64 {
    // 用例数远小于 2^52，f64 精确
    (x as f64 * FLOOR_RATIO).floor() as u64
}

/// 实测比下限多出 10% 以上（且多出不止 1 个）。
fn is_stale(actual: u64, min: u64) -> bool {
    actual as f64 * STALE_RATIO > min as f64 && actual > min + 1
}

/// 实测比下限多出 25% 以上（且多出 3 个以上——两三个二进制的小套多两个就过 25%，不算）：下限落后到兜底红线。
fn lags_too_far(actual: u64, min: u64) -> bool {
    actual as f64 * LAG_RED_RATIO > min as f64 && actual > min + 2
}

/// 判一套的汇总，返回问题清单（空 = 达标）。
pub(crate) fn violations(suite: &Suite, t: &Tally) -> Vec<String> {
    let name = &suite.name;
    if t.binaries == 0 {
        return vec![format!(
            "{name}：一行 `test result:` 都没解析到——零匹配，或输出格式变了（解析不到不能当放行）"
        )];
    }
    let mut out = Vec::new();
    if t.failed > 0 {
        out.push(format!("{name}：{} 个用例失败", t.failed));
    }
    if t.filtered > 0 {
        out.push(format!(
            "{name}：{} 个用例被过滤掉（下限只对全量跑有意义，不要带过滤参数）",
            t.filtered
        ));
    }
    if t.binaries < suite.min_binaries {
        out.push(format!(
            "{name}：测试二进制 {} 个，少于下限 {}（集成测试文件被删 / 没编进来？）",
            t.binaries, suite.min_binaries
        ));
    }
    if t.passed < suite.min_tests {
        out.push(format!(
            "{name}：通过的用例 {} 个，少于下限 {}（真删了用例就在 {FLOOR_FILE} 调低并在提交信息里写明）",
            t.passed, suite.min_tests
        ));
    }
    if lags_too_far(t.passed, suite.min_tests) {
        out.push(format!(
            "{name}：用例数下限落后实测 25% 以上（兜底红线）——实测 {}、下限 {}；{FLOOR_FILE} 里 measured.tests 回写 {}，minTests 调到 {}",
            t.passed,
            suite.min_tests,
            t.passed,
            floor_of(t.passed)
        ));
    }
    if lags_too_far(t.binaries, suite.min_binaries) {
        out.push(format!(
            "{name}：测试二进制数下限落后实测 25% 以上（兜底红线）——实测 {}、下限 {}；{FLOOR_FILE} 里 measured.binaries 回写 {}，minBinaries 调到 {}",
            t.binaries,
            suite.min_binaries,
            t.binaries,
            floor_of(t.binaries)
        ));
    }
    out
}

/// 下限过时的预警（不判红，见模块头）：实测比下限多出 10% 以上时给出该回写的数。
pub(crate) fn stale_notes(suite: &Suite, t: &Tally) -> Vec<String> {
    let name = &suite.name;
    let mut out = Vec::new();
    if is_stale(t.passed, suite.min_tests) {
        out.push(format!(
            "{name}：用例数下限过时——实测 {} 比下限 {} 多出 10% 以上；{FLOOR_FILE} 里 measured.tests 回写 {}，minTests 调到 {}",
            t.passed,
            suite.min_tests,
            t.passed,
            floor_of(t.passed)
        ));
    }
    if is_stale(t.binaries, suite.min_binaries) {
        out.push(format!(
            "{name}：测试二进制数下限过时——实测 {} 比下限 {} 多出 10% 以上；{FLOOR_FILE} 里 measured.binaries 回写 {}，minBinaries 调到 {}",
            t.binaries,
            suite.min_binaries,
            t.binaries,
            floor_of(t.binaries)
        ));
    }
    out
}

// ── 下限文件 ──────────────────────────────────────────────────────────────────────

fn field_u64(obj: &Value, key: &str, ctx: &str) -> crate::Result<u64> {
    obj.get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("{FLOOR_FILE}：{ctx} 缺非负整数字段 {key}").into())
}

fn field_str<'a>(obj: &'a Value, key: &str, ctx: &str) -> crate::Result<&'a str> {
    obj.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{FLOOR_FILE}：{ctx} 缺字符串字段 {key}").into())
}

/// 解析下限文件（形状不对直接报错；口径问题由 [`config_problems`] 列出）。
pub(crate) fn parse_config(text: &str) -> crate::Result<Vec<Suite>> {
    let doc: Value = serde_json::from_str(text).map_err(|e| format!("{FLOOR_FILE}：{e}"))?;
    let Some(list) = doc.get("suites").and_then(Value::as_array) else {
        return Err(format!("{FLOOR_FILE}：缺 suites 数组").into());
    };
    let mut suites = Vec::new();
    for (i, item) in list.iter().enumerate() {
        let ctx = format!("suites[{i}]");
        let name = field_str(item, "name", &ctx)?.to_string();
        let ctx = format!("{ctx}（{name}）");
        let cargo = item
            .get("cargo")
            .and_then(Value::as_array)
            .and_then(|a| {
                a.iter()
                    .map(|v| v.as_str().map(String::from))
                    .collect::<Option<Vec<String>>>()
            })
            .ok_or_else(|| format!("{FLOOR_FILE}：{ctx} 的 cargo 不是字符串数组"))?;
        let measured = item
            .get("measured")
            .ok_or_else(|| format!("{FLOOR_FILE}：{ctx} 缺 measured"))?;
        suites.push(Suite {
            name,
            cargo,
            measured_tests: field_u64(measured, "tests", &ctx)?,
            measured_binaries: field_u64(measured, "binaries", &ctx)?,
            measured_at: field_str(measured, "at", &ctx)?.to_string(),
            min_tests: field_u64(item, "minTests", &ctx)?,
            min_binaries: field_u64(item, "minBinaries", &ctx)?,
        });
    }
    Ok(suites)
}

/// 下限文件的口径：`floor(measured × 0.95) ≤ 下限 ≤ measured`，名字唯一，命令是 `cargo test …`。
pub(crate) fn config_problems(suites: &[Suite]) -> Vec<String> {
    let mut out = Vec::new();
    if suites.is_empty() {
        out.push(format!("{FLOOR_FILE}：一套都没登记"));
    }
    for (i, s) in suites.iter().enumerate() {
        let name = &s.name;
        if name.is_empty() || suites[..i].iter().any(|o| o.name == *name) {
            out.push(format!("{FLOOR_FILE}：套名「{name}」为空或重复"));
        }
        if s.cargo.first().map(String::as_str) != Some("test") {
            out.push(format!("{name}：cargo 参数要以 test 开头（{:?}）", s.cargo));
        }
        if s.measured_at.trim().is_empty() {
            out.push(format!(
                "{name}：measured.at 要写明实测出处（提交 / 门禁日志）"
            ));
        }
        for (what, measured, min) in [
            ("minTests", s.measured_tests, s.min_tests),
            ("minBinaries", s.measured_binaries, s.min_binaries),
        ] {
            if measured == 0 || min == 0 {
                out.push(format!(
                    "{name}：{what} 与对应实测都必须大于 0（下限 0 就是零匹配放行）"
                ));
            } else if min > measured {
                out.push(format!("{name}：{what} {min} 高于实测 {measured}"));
            } else if min < floor_of(measured) {
                out.push(format!(
                    "{name}：{what} {min} 低于实测 {measured} × 0.95 = {}（下限跟着实测走，IR2-B-11）",
                    floor_of(measured)
                ));
            }
        }
    }
    out
}

fn load(root: &Path) -> crate::Result<Vec<Suite>> {
    parse_config(&util::read_text(&root.join(FLOOR_FILE))?)
}

// ── 运行 ──────────────────────────────────────────────────────────────────────────

/// 跑一套：stdout 逐行转打到终端并收下来（libtest 的汇总行在 stdout），stderr 直通。
/// 设了 `HM_HEAVY`（共享开发机的全机锁脚本）时每套各自经它排一次锁（见 pre_push 模块头）。
fn run_suite(root: &Path, suite: &Suite) -> crate::Result<(String, Option<i32>)> {
    println!(
        "[min-tests] {}：cargo {}",
        suite.name,
        suite.cargo.join(" ")
    );
    let mut child = heavy_command(cargo_program(), &suite.cargo)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|err| util::spawn_message("cargo", &err))?;
    let mut captured = String::new();
    if let Some(out) = child.stdout.take() {
        let mut stdout = std::io::stdout();
        for line in BufReader::new(out).lines() {
            let line = line?;
            writeln!(stdout, "{line}")?;
            captured.push_str(&line);
            captured.push('\n');
        }
    }
    let status = child.wait()?;
    Ok((captured, status.code()))
}

/// 挪到旁边的那份运行中的 xtask：`exe` 是原位置，`aside` 是挪去的位置。
struct MovedAside {
    exe: PathBuf,
    aside: PathBuf,
}

/// Windows 不许删除正在运行的 exe，但允许改名。workspace 套的 `--all-features` 让 hm-data 按
/// `test-support` / `reqwest-client` 编译，xtask 跟着重新链接，cargo 要覆盖 `<target>/<profile>/xtask.exe`——
/// 经 `cargo xtask` 跑时那正是本进程（与调起它的 pre-push）的映像，覆盖不了就 os error 5、整套零匹配。
/// 所以跑之前先把它改名挪开。只挪 cargo 产出目录（旁边有 `.fingerprint/`）里的那份；拷到别处跑的
/// runner 不会被 cargo 覆盖，不动。上一轮挪开、已无进程占用的旧份顺手删掉。
fn move_exe_aside(exe: &Path, pid: u32) -> crate::Result<Option<MovedAside>> {
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name().and_then(|n| n.to_str())) else {
        return Ok(None);
    };
    if !dir.join(".fingerprint").is_dir() {
        return Ok(None);
    }
    let prefix = format!("{name}.");
    for entry in std::fs::read_dir(dir)?.flatten() {
        let file = entry.file_name();
        let file = file.to_string_lossy();
        if file.starts_with(&prefix) && file.ends_with(".old") {
            // 还有进程在跑的旧份删不掉，留给下一轮
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let aside = dir.join(format!("{name}.{pid}.old"));
    std::fs::rename(exe, &aside).map_err(|err| {
        format!(
            "把运行中的 {} 改名为 {} 失败：{err}",
            exe.display(),
            aside.display()
        )
    })?;
    Ok(Some(MovedAside {
        exe: exe.to_path_buf(),
        aside,
    }))
}

/// cargo 没在原位置重新产出（编译失败等）就挪回去，免得下一次 `cargo xtask` 找不到。
fn restore_if_missing(moved: &MovedAside) -> crate::Result<()> {
    if !moved.exe.exists() {
        std::fs::rename(&moved.aside, &moved.exe)?;
    }
    Ok(())
}

fn summary_line(suite: &Suite, t: &Tally) -> String {
    format!(
        "[min-tests] {}：测试二进制 {} / 下限 {}，通过 {} / 下限 {}（另 {} 个 ignored；实测基准 {}）",
        suite.name,
        t.binaries,
        suite.min_binaries,
        t.passed,
        suite.min_tests,
        t.ignored,
        suite.measured_at
    )
}

/// 逐套跑（或读 `log`）并判，问题追加进 `problems`。
fn judge_suites(
    root: &Path,
    picked: &[&Suite],
    log: Option<&str>,
    problems: &mut Vec<String>,
) -> crate::Result<()> {
    for suite in picked {
        let (output, code) = match log {
            Some(file) => (util::read_text(&util::resolve_path(file)?)?, Some(0)),
            None => run_suite(root, suite)?,
        };
        let t = tally(&output);
        println!("{}", summary_line(suite, &t));
        if code != Some(0) {
            problems.push(format!(
                "{}：cargo {} 退出码 {}",
                suite.name,
                suite.cargo.join(" "),
                code.map_or_else(|| "（被信号终止）".to_string(), |c| c.to_string())
            ));
        }
        problems.extend(violations(suite, &t));
        for note in stale_notes(suite, &t) {
            println!("[min-tests] 预警：{note}");
            if std::env::var_os("GITHUB_ACTIONS").is_some() {
                println!("::warning::min-tests {note}");
            }
        }
    }
    Ok(())
}

struct Args {
    check_only: bool,
    run: bool,
    log: Option<String>,
    suites: Vec<String>,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut out = Args {
        check_only: false,
        run: false,
        log: None,
        suites: Vec::new(),
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--check" => out.check_only = true,
            "--run" => out.run = true,
            "--log" | "--suite" => {
                let flag = args[i].clone();
                i += 1;
                let value = args
                    .get(i)
                    .filter(|v| !v.is_empty())
                    .cloned()
                    .ok_or_else(|| format!("{flag} 缺参数"))?;
                if flag == "--log" {
                    out.log = Some(value);
                } else {
                    out.suites.push(value);
                }
            }
            other => return Err(format!("未知参数 {other}")),
        }
        i += 1;
    }
    if out.run && out.log.is_some() {
        return Err("--run 与 --log 只能二选一".into());
    }
    if out.log.is_some() && out.suites.len() != 1 {
        return Err("--log 要配恰好一个 --suite".into());
    }
    if !out.run && out.log.is_none() {
        out.check_only = true;
    }
    Ok(out)
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let args = match parse_args(args) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("[min-tests] {msg}");
            eprintln!("用法：cargo xtask min-tests [--check] | --run [--suite <名>]… | --suite <名> --log <文件>");
            return Ok(ExitCode::from(2));
        }
    };
    let root = util::repo_root()?;
    let all = load(&root)?;
    let mut problems = config_problems(&all);
    let unknown: Vec<&String> = args
        .suites
        .iter()
        .filter(|n| !all.iter().any(|s| &s.name == *n))
        .collect();
    if !unknown.is_empty() {
        eprintln!(
            "[min-tests] 没有登记的套：{}（{FLOOR_FILE} 里有 {}）",
            unknown
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join("、"),
            all.iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join("、")
        );
        return Ok(ExitCode::from(2));
    }
    let picked: Vec<&Suite> = all
        .iter()
        .filter(|s| args.suites.is_empty() || args.suites.contains(&s.name))
        .collect();
    if args.check_only || !problems.is_empty() {
        for p in &problems {
            eprintln!("[min-tests] ✖ {p}");
        }
        if problems.is_empty() {
            println!("[min-tests] {FLOOR_FILE} 口径 ok（{} 套）", all.len());
            return Ok(ExitCode::SUCCESS);
        }
        return Ok(ExitCode::FAILURE);
    }
    let moved = if args.log.is_none() && cfg!(windows) {
        move_exe_aside(&std::env::current_exe()?, std::process::id())?
    } else {
        None
    };
    let judged = judge_suites(&root, &picked, args.log.as_deref(), &mut problems);
    if let Some(moved) = &moved {
        restore_if_missing(moved)?;
    }
    judged?;
    if problems.is_empty() {
        println!("[min-tests] ok");
        return Ok(ExitCode::SUCCESS);
    }
    for p in &problems {
        eprintln!("[min-tests] ✖ {p}");
    }
    Ok(ExitCode::FAILURE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suite(min_tests: u64, min_binaries: u64) -> Suite {
        Suite {
            name: "ws".into(),
            cargo: vec!["test".into(), "--workspace".into()],
            measured_tests: min_tests,
            measured_binaries: min_binaries,
            measured_at: "测试".into(),
            min_tests,
            min_binaries,
        }
    }

    fn t(binaries: u64, passed: u64) -> Tally {
        Tally {
            binaries,
            passed,
            ..Tally::default()
        }
    }

    /// 平移 buildManifest「E-13」的汇总解析：只认行首的汇总行，缩进的同名行不算；颜色转义去掉。
    #[test]
    fn tally_reads_top_level_libtest_summaries() {
        let out = "\
running 3 tests
test a ... ok
    test result: ok. 99 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 963 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 27.71s
\x1b[0m\x1b[1m\x1b[32m   Doc-tests\x1b[0m hm_core
test result: \x1b[32mok\x1b[0m. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\r
test result: FAILED. 10 passed; 2 failed; 0 ignored; 0 measured; 5 filtered out; finished in 0.10s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
";
        assert_eq!(
            tally(out),
            Tally {
                binaries: 4,
                passed: 974,
                failed: 2,
                ignored: 2,
                filtered: 5,
            }
        );
        assert_eq!(tally("running 0 tests\n"), Tally::default());
    }

    /// 平移 buildManifest「E-13」：零匹配、零用例、失败、过滤都红，达标放行。
    #[test]
    fn zero_match_and_shortfalls_fail() {
        let s = suite(1000, 50);
        assert_eq!(violations(&s, &t(50, 1000)), Vec::<String>::new());
        let zero = violations(&s, &Tally::default());
        assert_eq!(zero.len(), 1);
        assert!(zero[0].contains("一行 `test result:` 都没解析到"));
        assert!(violations(&s, &t(50, 0))
            .iter()
            .any(|p| p.contains("少于下限 1000")));
        assert!(violations(&s, &t(49, 1000))
            .iter()
            .any(|p| p.contains("测试二进制 49 个，少于下限 50")));
        let failed = Tally {
            failed: 1,
            ..t(50, 1000)
        };
        assert!(violations(&s, &failed)[0].contains("1 个用例失败"));
        let filtered = Tally {
            filtered: 7,
            ..t(50, 1000)
        };
        assert!(violations(&s, &filtered)[0].contains("7 个用例被过滤掉"));
    }

    /// 平移 buildManifest「IR2-B-11」：少于实测 × 0.95 即红；涨过 1/0.9 倍而下限没跟，只预警（外审 R4）并报出该调到多少；
    /// 小套（两三个二进制）多 1 个不算过时。
    #[test]
    fn floors_follow_measurements() {
        let measured = 2686;
        let s = Suite {
            min_tests: floor_of(measured),
            measured_tests: measured,
            ..suite(0, 56)
        };
        assert_eq!(s.min_tests, 2551);
        assert!(violations(&s, &t(56, measured)).is_empty());
        assert!(
            !violations(&s, &t(56, measured * 9 / 10)).is_empty(),
            "删 10% 即红"
        );
        let grown = (s.min_tests as f64 / STALE_RATIO).ceil() as u64 + 1;
        assert!(
            violations(&s, &t(56, grown)).is_empty(),
            "过时只预警、不判红"
        );
        // 兜底：落后 25% 以上即红
        let far = (s.min_tests as f64 / LAG_RED_RATIO).ceil() as u64 + 1;
        let red = violations(&s, &t(56, far));
        assert_eq!(red.len(), 1, "{red:?}");
        assert!(red[0].contains("兜底红线"), "{red:?}");
        let stale = stale_notes(&s, &t(56, grown));
        assert_eq!(stale.len(), 1, "{stale:?}");
        assert!(stale[0].contains(&format!("minTests 调到 {}", floor_of(grown))));
        // 小套：下限 2、实测 3 不算过时；实测 4 才算
        let small = suite(400, 2);
        assert!(stale_notes(&small, &t(3, 400)).is_empty());
        assert!(violations(&small, &t(4, 400)).is_empty());
        assert!(stale_notes(&small, &t(4, 400))[0].contains("测试二进制数下限过时"));
    }

    #[test]
    fn config_rules() {
        let ok = Suite {
            measured_tests: 2686,
            min_tests: 2551,
            measured_binaries: 56,
            min_binaries: 53,
            ..suite(0, 0)
        };
        assert!(config_problems(std::slice::from_ref(&ok)).is_empty());
        let too_low = Suite {
            min_tests: 2550,
            ..ok.clone()
        };
        assert!(config_problems(&[too_low])[0].contains("低于实测 2686 × 0.95 = 2551"));
        let too_high = Suite {
            min_binaries: 57,
            ..ok.clone()
        };
        assert!(config_problems(&[too_high])[0].contains("高于实测"));
        let zero = Suite {
            measured_tests: 0,
            min_tests: 0,
            ..ok.clone()
        };
        assert!(config_problems(&[zero])[0].contains("必须大于 0"));
        let not_test = Suite {
            cargo: vec!["build".into()],
            ..ok.clone()
        };
        assert!(config_problems(&[not_test])[0].contains("以 test 开头"));
        assert!(config_problems(&[ok.clone(), ok])
            .iter()
            .any(|p| p.contains("为空或重复")));
        assert!(!config_problems(&[]).is_empty());
    }

    #[test]
    fn args_rules() {
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        assert!(parse_args(&[]).unwrap().check_only);
        assert!(parse_args(&s(&["--run"])).unwrap().run);
        assert!(
            parse_args(&s(&["--log", "x.log"])).is_err(),
            "--log 要配一个 --suite"
        );
        assert!(parse_args(&s(&["--run", "--suite", "a", "--log", "x"])).is_err());
        let log = parse_args(&s(&["--suite", "hm-ui", "--log", "x.log"])).unwrap();
        assert_eq!(
            (log.log.as_deref(), log.suites, log.check_only),
            (Some("x.log"), vec!["hm-ui".to_string()], false)
        );
        assert!(parse_args(&s(&["--bogus"])).is_err());
        assert!(parse_args(&s(&["--suite"])).is_err());
    }

    /// 只挪 cargo 产出目录里的那份：改名到 `<名>.<pid>.old`、删掉上一轮留下的旧份、别的文件不动；
    /// cargo 没重新产出时挪回；拷到产出目录之外的 runner 不动。
    #[test]
    fn running_exe_is_moved_aside_only_in_cargo_output_dirs() {
        let base = std::env::temp_dir().join(format!("hm-min-tests-aside-{}", std::process::id()));
        let profile = base.join("debug");
        std::fs::create_dir_all(profile.join(".fingerprint")).unwrap();
        let exe = profile.join("xtask.exe");
        for f in [
            "xtask.exe",
            "xtask.exe.1.old",
            "xtask.pdb",
            "other.exe.1.old",
        ] {
            std::fs::write(profile.join(f), f).unwrap();
        }
        let moved = move_exe_aside(&exe, 42).unwrap().unwrap();
        assert_eq!(moved.aside, profile.join("xtask.exe.42.old"));
        assert!(!exe.exists() && moved.aside.exists());
        assert!(
            !profile.join("xtask.exe.1.old").exists(),
            "上一轮的旧份删掉"
        );
        assert!(profile.join("xtask.pdb").exists() && profile.join("other.exe.1.old").exists());
        restore_if_missing(&moved).unwrap();
        assert_eq!(
            std::fs::read_to_string(&exe).unwrap(),
            "xtask.exe",
            "没重新产出就挪回"
        );

        let moved = move_exe_aside(&exe, 43).unwrap().unwrap();
        std::fs::write(&exe, "relinked").unwrap();
        restore_if_missing(&moved).unwrap();
        assert_eq!(
            std::fs::read_to_string(&exe).unwrap(),
            "relinked",
            "重新产出的不覆盖"
        );

        let runner = base.join("xtask-5cd97574.exe");
        std::fs::write(&runner, "runner").unwrap();
        assert!(move_exe_aside(&runner, 44).unwrap().is_none());
        assert!(runner.exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// 仓库里的下限文件合法：两套（根工作区 / hm-ui 原生）都登记了，口径自洽。
    #[test]
    fn repo_floor_file_is_valid() {
        let root = util::repo_root().unwrap();
        let suites = load(&root).unwrap();
        assert_eq!(config_problems(&suites), Vec::<String>::new());
        let names: Vec<&str> = suites.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["workspace", "hm-ui"]);
        let ws = &suites[0];
        assert!(ws.cargo.iter().any(|a| a == "--workspace"));
        assert!(ws.cargo.iter().any(|a| a == "--all-features"));
        let ui = &suites[1];
        assert!(ui
            .cargo
            .windows(2)
            .any(|w| w == ["--manifest-path", "crates/hm-ui/Cargo.toml"]));
    }
}
