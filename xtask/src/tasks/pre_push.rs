//! `cargo xtask pre-push`：本地推送前的 Rust 门禁组合。
//!
//! 只编排命令、不自带判定，按顺序跑，遇到第一个失败即停（同 `set -e`），退出码 1：
//!
//! | 步骤 | 命令 | 对应的 CI |
//! | --- | --- | --- |
//! | fmt | `cargo fmt --all -- --check` | rust.yml linux |
//! | fmt-hm-ui | `cargo fmt --manifest-path crates/hm-ui/Cargo.toml --all -- --check` | rust.yml linux（hm-ui 是独立工作区，根 fmt 不覆盖） |
//! | fmt-hm-browser | `cargo fmt --manifest-path crates/hm-browser/Cargo.toml --all -- --check` | cascade-smoke-rs.yml hm-browser（同为独立工作区） |
//! | clippy | `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`（含 xtask） | rust.yml linux |
//! | clippy-hm-ui | hm-ui 按 `wasm32-unknown-unknown` 的 clippy `-D warnings` | rust.yml linux |
//! | clippy-hm-browser | `cargo clippy --locked --manifest-path crates/hm-browser/Cargo.toml --all-targets -- -D warnings` | cascade-smoke-rs.yml hm-browser |
//! | lint-attrs | `cargo xtask lint-attrs` | rust.yml linux |
//! | de-npm-check | `cargo xtask de-npm-check`（去 npm 判据：仓库里不许再有 JS 工具链的入口） | rust.yml linux |
//! | mod-cycles | `cargo xtask mod-cycles --check`（模块环棘轮，`xtask/mod-cycles.json`） | rust.yml linux |
//! | dead-pub-fns | `cargo xtask dead-pub-fns`（生产不可达 pub fn / `Result<_, String>` 棘轮） | rust.yml linux |
//! | i18n-audit | `cargo xtask i18n-audit --check` | rust.yml golden-audit |
//! | golden-diff | `cargo xtask golden-diff --audit --full`（push 审全部历史，同 CI push 口径） | rust.yml golden-audit |
//! | d63-fixture | `cargo xtask d63-fixture selftest`（校验 D63 夹具输入与比对器正反控制） | cascade-smoke-rs.yml cascade-smoke-rs |
//! | notices | `cargo xtask notices --check`（cargo metadata，不编译） | rust.yml linux |
//! | tests | `cargo xtask min-tests --run`（根工作区 + hm-ui 原生的 cargo test，再判用例数下限） | rust.yml linux（test） |
//! | test-hm-browser | `cargo test --locked --manifest-path crates/hm-browser/Cargo.toml`（纯函数与本地回环，不起浏览器；不进用例数下限） | cascade-smoke-rs.yml hm-browser |
//!
//! CI 专属、本地不跑的：windows-gnu 交叉 clippy（要 mingw-w64）、覆盖率、出包与体积（要 release 产物）、真 Chrome 层叠冒烟
//! （要钉版 Chrome for Testing 与 release 档前端，见 cascade-smoke-rs.yml；hm-browser 自己的 fmt / clippy / test 本地照跑）。
//! 「CI 有的门禁本地也要有」由本文件的 `ci_gates_are_covered` 用例锁住（Q1）。
//!
//! **重型任务**：clippy 与 cargo test 要编译整个工作区。共享开发机上先 `export HM_HEAVY=<全机锁脚本的路径>`：设了它，每个重型步骤（clippy、cargo test 的每一套，含 hm-browser 的两步）各自经它
//! 排一次全机锁，不把多步捆成一次长持锁；没设就直接跑。xtask 本身的首次编译也算编译，git 钩子入口
//! `scripts/pre-push.sh` 会先经 `$HM_HEAVY` 编好 xtask 再调本任务。
//!
//! 前置：根工作区的 clippy / test 要编 hm-app，`tauri::generate_context!` 在编译期要 `dist/tauri` 已装配
//! （`cargo xtask build-ui --dev` 加前端构建与 `cargo xtask stage-tauri`）；hm-ui 的 clippy 要装 wasm32 目标。
//!
//! 用法：`cargo xtask pre-push [--list] [--skip <步骤>]…`；`--list` 只列步骤与命令。

use std::ffi::{OsStr, OsString};
use std::process::{Command, ExitCode, Stdio};

use crate::util;

/// 一步的执行方式。
#[derive(Clone, Copy)]
pub(crate) enum Action {
    /// `cargo <参数…>`；`heavy` 为真时设了 `HM_HEAVY` 就经它跑。
    Cargo {
        args: &'static [&'static str],
        heavy: bool,
    },
    /// `cargo xtask <任务> <参数…>`（重跑本二进制，任务自己决定要不要经 `HM_HEAVY`）。
    Xtask(&'static [&'static str]),
}

pub(crate) struct Step {
    pub(crate) name: &'static str,
    pub(crate) action: Action,
}

const fn cargo(name: &'static str, args: &'static [&'static str], heavy: bool) -> Step {
    Step {
        name,
        action: Action::Cargo { args, heavy },
    }
}

const fn xtask(name: &'static str, args: &'static [&'static str]) -> Step {
    Step {
        name,
        action: Action::Xtask(args),
    }
}

pub(crate) const STEPS: &[Step] = &[
    cargo("fmt", &["fmt", "--all", "--", "--check"], false),
    cargo(
        "fmt-hm-ui",
        &[
            "fmt",
            "--manifest-path",
            "crates/hm-ui/Cargo.toml",
            "--all",
            "--",
            "--check",
        ],
        false,
    ),
    cargo(
        "fmt-hm-browser",
        &[
            "fmt",
            "--manifest-path",
            "crates/hm-browser/Cargo.toml",
            "--all",
            "--",
            "--check",
        ],
        false,
    ),
    cargo(
        "clippy",
        &[
            "clippy",
            "--locked",
            "--workspace",
            "--all-targets",
            "--all-features",
            "--",
            "-D",
            "warnings",
        ],
        true,
    ),
    cargo(
        "clippy-hm-ui",
        &[
            "clippy",
            "--locked",
            "--manifest-path",
            "crates/hm-ui/Cargo.toml",
            "--target",
            "wasm32-unknown-unknown",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
        true,
    ),
    cargo(
        "clippy-hm-browser",
        &[
            "clippy",
            "--locked",
            "--manifest-path",
            "crates/hm-browser/Cargo.toml",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
        true,
    ),
    xtask("lint-attrs", &["lint-attrs"]),
    xtask("de-npm-check", &["de-npm-check"]),
    xtask("mod-cycles", &["mod-cycles", "--check"]),
    xtask("dead-pub-fns", &["dead-pub-fns"]),
    xtask("i18n-audit", &["i18n-audit", "--check"]),
    xtask("golden-diff", &["golden-diff", "--audit", "--full"]),
    xtask("d63-fixture", &["d63-fixture", "selftest"]),
    xtask("notices", &["notices", "--check"]),
    xtask("tests", &["min-tests", "--run"]),
    // hm-browser 是独立工作区，不在 min-tests 的两套里（用例数下限只管根工作区与 hm-ui）；排在最后，同 CI 作业的末步
    cargo(
        "test-hm-browser",
        &[
            "test",
            "--locked",
            "--manifest-path",
            "crates/hm-browser/Cargo.toml",
        ],
        true,
    ),
];

/// 设了 `HM_HEAVY`（共享开发机的全机锁脚本）就经它跑重型命令，没设就直接跑。min-tests 的 `--run` 也用它。
pub(crate) fn heavy_command<S: AsRef<OsStr>>(program: OsString, args: &[S]) -> Command {
    match std::env::var_os("HM_HEAVY").filter(|v| !v.is_empty()) {
        Some(wrapper) => {
            let mut cmd = Command::new(wrapper);
            cmd.arg(program).args(args);
            cmd
        }
        None => {
            let mut cmd = Command::new(program);
            cmd.args(args);
            cmd
        }
    }
}

/// cargo 本体：`cargo xtask` 下 cargo 会把自己的路径放进 `CARGO`。
pub(crate) fn cargo_program() -> OsString {
    std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

fn describe(step: &Step) -> String {
    match step.action {
        Action::Cargo { args, heavy } => {
            let lock = if heavy {
                "（重型，经 $HM_HEAVY）"
            } else {
                ""
            };
            format!("cargo {}{lock}", args.join(" "))
        }
        Action::Xtask(args) => format!("cargo xtask {}", args.join(" ")),
    }
}

fn run_step(step: &Step) -> crate::Result<bool> {
    let root = util::repo_root()?;
    let mut cmd = match step.action {
        Action::Cargo { args, heavy } => {
            if heavy {
                heavy_command(cargo_program(), args)
            } else {
                let mut cmd = Command::new(cargo_program());
                cmd.args(args);
                cmd
            }
        }
        Action::Xtask(args) => {
            let mut cmd = Command::new(std::env::current_exe()?);
            cmd.args(args);
            cmd
        }
    };
    let status = cmd
        .current_dir(&root)
        .stdin(Stdio::null())
        .status()
        .map_err(|err| util::spawn_message(step.name, &err))?;
    Ok(status.success())
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let mut list = false;
    let mut skip: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--list" => list = true,
            "--skip" => {
                i += 1;
                match args.get(i) {
                    Some(name) if STEPS.iter().any(|s| s.name == name) => skip.push(name.clone()),
                    other => {
                        let names: Vec<&str> = STEPS.iter().map(|s| s.name).collect();
                        eprintln!(
                            "[pre-push] --skip 要跟一个步骤名（{}），收到 {}",
                            names.join(" / "),
                            other.map_or("（缺）", String::as_str)
                        );
                        return Ok(ExitCode::from(2));
                    }
                }
            }
            other => {
                eprintln!("[pre-push] 未知参数 {other}（用法：cargo xtask pre-push [--list] [--skip <步骤>]…）");
                return Ok(ExitCode::from(2));
            }
        }
        i += 1;
    }
    let total = STEPS.len();
    for (n, step) in STEPS.iter().enumerate() {
        let head = format!(
            "[pre-push] {}/{total} {}：{}",
            n + 1,
            step.name,
            describe(step)
        );
        if list {
            println!("{head}");
            continue;
        }
        if skip.iter().any(|s| s == step.name) {
            println!("{head}（--skip，跳过）");
            continue;
        }
        println!("{head}");
        if !run_step(step)? {
            eprintln!(
                "[pre-push] ✖ {} 没过；修好再推（跳过一次：git push --no-verify）",
                step.name
            );
            return Ok(ExitCode::FAILURE);
        }
    }
    if !list {
        println!("[pre-push] ok");
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use regex::Regex;

    fn cargo_line(step: &str) -> String {
        let s = STEPS.iter().find(|s| s.name == step).unwrap();
        match s.action {
            Action::Cargo { args, .. } => format!("cargo {}", args.join(" ")),
            Action::Xtask(_) => panic!("{step} 不是 cargo 步骤"),
        }
    }

    /// pre-push 与 CI 的门禁口径逐条一致（Q1）：rust.yml / cascade-smoke-rs.yml（push / PR 门禁）里每一条单行
    /// `run: cargo fmt|clippy|test` 都要么与本地某一步逐字相同，要么登记成 CI 专属并写明原因；
    /// CI 里的 i18n 审计、金标审计、第三方声明核对、lint 属性守卫、模块环棘轮（只认 xtask 写法）本地都有对应步骤；
    /// 去 npm 判据 de-npm-check、dead-pub-fns 棘轮与 i18n 审计本地也跑，且 rust.yml 必须在跑它们（不许从 CI 里悄悄消失）。
    #[test]
    fn ci_gates_are_covered() {
        let root = util::repo_root().unwrap();
        let ci: String = [
            ".github/workflows/rust.yml",
            ".github/workflows/cascade-smoke-rs.yml",
        ]
        .iter()
        .map(|f| util::read_text(&root.join(f)).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
        // CI 专属（本地不跑）的 cargo 门禁与原因
        let ci_only = [(
            "cargo clippy --locked --target x86_64-pc-windows-gnu --workspace --all-targets --all-features -- -D warnings",
            "交叉 clippy 要 mingw-w64，本地多半没装",
        )];
        let tests_suite = super::super::min_tests::parse_config(
            &util::read_text(&root.join(super::super::min_tests::FLOOR_FILE)).unwrap(),
        )
        .unwrap();
        let local: Vec<String> = STEPS
            .iter()
            .filter_map(|s| match s.action {
                Action::Cargo { args, .. } => Some(format!("cargo {}", args.join(" "))),
                Action::Xtask(_) => None,
            })
            .chain(
                tests_suite
                    .iter()
                    .map(|s| format!("cargo {}", s.cargo.join(" "))),
            )
            .collect();
        let gate = Regex::new(r"(?m)^\s*(?:-\s+)?run:\s*(cargo (?:fmt|clippy|test)\b[^\n]*?)\s*$")
            .unwrap();
        let mut seen = 0;
        for c in gate.captures_iter(&ci) {
            // --no-fail-fast 只改「红了之后接着跑」的运行方式，不是另一道门禁（windows 作业用它一次列全失败）
            let line = c[1].replace(" --no-fail-fast", "");
            seen += 1;
            assert!(
                local.contains(&line) || ci_only.iter().any(|(l, _)| *l == line),
                "CI 门禁「{line}」本地 pre-push 没有对应步骤，也没登记成 CI 专属"
            );
        }
        assert!(
            seen >= 4,
            "只在 CI 里找到 {seen} 条 cargo 门禁，解析口径可能坏了"
        );
        // 只认 xtask 写法
        for (ci_pattern, step) in [
            (r"xtask i18n-audit", "i18n-audit"),
            (r"xtask golden-diff --audit", "golden-diff"),
            (r"xtask d63-fixture", "d63-fixture"),
            (r"xtask notices --check", "notices"),
            (r"xtask lint-attrs", "lint-attrs"),
            (r"xtask mod-cycles", "mod-cycles"),
            (r"xtask de-npm-check", "de-npm-check"),
            (r"xtask dead-pub-fns", "dead-pub-fns"),
        ] {
            if Regex::new(ci_pattern).unwrap().is_match(&ci) {
                assert!(
                    STEPS.iter().any(|s| s.name == step),
                    "CI 跑 {ci_pattern}，本地缺 {step}"
                );
            }
        }
        assert!(
            ci.contains("cargo xtask d63-fixture selftest\n"),
            "cascade-smoke-rs.yml 要跑 `cargo xtask d63-fixture selftest`（D63 夹具与比对器自检）"
        );
        // 去 npm 判据（rust.yml linux 作业）：本地有对应步骤，CI 里也不许悄悄消失
        assert!(
            ci.contains("run: cargo xtask de-npm-check\n"),
            "rust.yml 要跑 `cargo xtask de-npm-check`（去 npm 判据）"
        );
        // dead-pub-fns 棘轮只在 rust.yml 这一处跑，同样不许悄悄消失
        assert!(
            ci.contains("run: cargo xtask dead-pub-fns\n"),
            "rust.yml 要跑 `cargo xtask dead-pub-fns`（pub fn / String 错误棘轮）"
        );
        assert!(
            ci.contains("run: cargo xtask i18n-audit --check\n"),
            "rust.yml 要跑 `cargo xtask i18n-audit --check`（文案键审计）"
        );
        // fmt / clippy / test 三条 CI 主门禁必须逐字对上（不靠 CI 专属清单放过）；hm-browser 的三条同样（cascade-smoke-rs.yml
        // hm-browser 作业，不许从 CI 里悄悄消失）
        for step in [
            "fmt",
            "clippy",
            "fmt-hm-browser",
            "clippy-hm-browser",
            "test-hm-browser",
        ] {
            assert!(ci.contains(&format!("run: {}", cargo_line(step))), "{step}");
        }
        assert!(ci.contains(&format!("run: cargo {}", tests_suite[0].cargo.join(" "))));
    }

    #[test]
    fn steps_follow_the_brief_order() {
        let names: Vec<&str> = STEPS.iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            [
                "fmt",
                "fmt-hm-ui",
                "fmt-hm-browser",
                "clippy",
                "clippy-hm-ui",
                "clippy-hm-browser",
                "lint-attrs",
                "de-npm-check",
                "mod-cycles",
                "dead-pub-fns",
                "i18n-audit",
                "golden-diff",
                "d63-fixture",
                "notices",
                "tests",
                "test-hm-browser"
            ]
        );
        // 只有编译类步骤（clippy / cargo test）经全机锁，fmt 不经
        for s in STEPS {
            if let Action::Cargo { args, heavy } = s.action {
                assert_eq!(heavy, matches!(args[0], "clippy" | "test"), "{}", s.name);
            }
        }
        assert_eq!(
            describe(&STEPS[2]),
            "cargo fmt --manifest-path crates/hm-browser/Cargo.toml --all -- --check"
        );
        assert_eq!(
            describe(&STEPS[3]),
            "cargo clippy --locked --workspace --all-targets --all-features -- -D warnings（重型，经 $HM_HEAVY）"
        );
        assert_eq!(
            describe(&STEPS[5]),
            "cargo clippy --locked --manifest-path crates/hm-browser/Cargo.toml --all-targets -- -D warnings（重型，经 $HM_HEAVY）"
        );
        assert_eq!(describe(&STEPS[8]), "cargo xtask mod-cycles --check");
        assert_eq!(describe(&STEPS[9]), "cargo xtask dead-pub-fns");
        assert_eq!(describe(&STEPS[12]), "cargo xtask d63-fixture selftest");
        assert_eq!(describe(&STEPS[14]), "cargo xtask min-tests --run");
        assert_eq!(
            describe(&STEPS[15]),
            "cargo test --locked --manifest-path crates/hm-browser/Cargo.toml（重型，经 $HM_HEAVY）"
        );
    }

    #[test]
    fn heavy_wrapper_only_when_set() {
        // 不改进程环境（并行用例互相干扰），只验没设时的形状
        if std::env::var_os("HM_HEAVY").is_none() {
            let cmd = heavy_command("cargo".into(), &["test"]);
            assert_eq!(cmd.get_program(), "cargo");
            assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["test"]);
        }
    }
}
