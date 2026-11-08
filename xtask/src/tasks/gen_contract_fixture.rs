//! `gen-contract-fixture`：重写 hm-core 契约往返夹具 `crates/hm-core/tests/fixtures/appstate.sample.json`。
//!
//! 样本是 hm-core 测试里用契约类型逐字段写出的类型化构造（`crates/hm-core/tests/contract_sample/`），夹具逐字节等于它的
//! 输出，由 `contract_roundtrip` 的 [`TEST`] 在平常的 `cargo test` 里核对。本任务只转调这条测试：无参数时带
//! `HM_CONTRACT_FIXTURE_BLESS=1` 让它重写夹具；`--check` 不带，只比对。样本不在这里构造：xtask 缺省不依赖 hm-contract。

use std::process::{ExitCode, Stdio};

use super::pre_push::{cargo_program, heavy_command};
use crate::util;

/// 转调的用例（`crates/hm-core/tests/contract_roundtrip.rs`）。
const TEST: &str = "appstate_sample_is_the_typed_sample";

/// 让那条用例重写夹具的环境变量。
const BLESS_ENV: &str = "HM_CONTRACT_FIXTURE_BLESS";

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let Some(check) = parse_args(args) else {
        eprintln!("用法：cargo xtask gen-contract-fixture [--check]");
        return Ok(ExitCode::from(2));
    };
    let cargo_args = [
        "test",
        "-p",
        "hm-core",
        "--test",
        "contract_roundtrip",
        TEST,
        "--",
        "--exact",
    ];
    let mut cmd = heavy_command(cargo_program(), &cargo_args);
    cmd.current_dir(util::repo_root()?)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    if check {
        cmd.env_remove(BLESS_ENV);
    } else {
        cmd.env(BLESS_ENV, "1");
    }
    let out = cmd.output()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    print!("{stdout}");
    let line = format!("cargo {}", cargo_args.join(" "));
    if !out.status.success() {
        eprintln!("[gen-fixture] {line} 失败");
        return Ok(ExitCode::from(1));
    }
    if !ran_one_test(&stdout) {
        eprintln!("[gen-fixture] {line} 没有跑到 {TEST}（用例改名了？）");
        return Ok(ExitCode::from(1));
    }
    if check {
        println!("[gen-fixture] 夹具与类型化样本逐字节一致");
    } else {
        println!(
            "[gen-fixture] 已按类型化样本重写 crates/hm-core/tests/fixtures/appstate.sample.json"
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// 无参数 = 重写（`Some(false)`），`--check` = 只比对（`Some(true)`），其余不认。
fn parse_args(args: &[String]) -> Option<bool> {
    match args {
        [] => Some(false),
        [flag] if flag == "--check" => Some(true),
        _ => None,
    }
}

/// libtest 的输出里恰好跑了一条用例：过滤名对不上任何用例时 cargo 照样以 0 退出，不能当成重写过。
fn ran_one_test(stdout: &str) -> bool {
    stdout.lines().any(|l| l == "running 1 test")
}

#[cfg(test)]
mod tests {
    use super::{parse_args, ran_one_test};

    #[test]
    fn args_are_nothing_or_check() {
        assert_eq!(parse_args(&[]), Some(false));
        assert_eq!(parse_args(&["--check".to_string()]), Some(true));
        assert_eq!(parse_args(&["--bless".to_string()]), None);
        assert_eq!(
            parse_args(&["--check".to_string(), "--check".to_string()]),
            None
        );
    }

    #[test]
    fn a_filter_that_matches_nothing_does_not_count_as_a_run() {
        let ran = "\nrunning 1 test\ntest appstate_sample_is_the_typed_sample ... ok\n\n\
                   test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 16 filtered out\n";
        assert!(ran_one_test(ran));
        let none =
            "\nrunning 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; \
                    17 filtered out\n";
        assert!(!ran_one_test(none));
    }
}
