//! `--smoke` 冒烟模式（`src/main/smokeArgs.ts` + `main.ts` 的 smoke 段）。
//!
//! 打包件的自检：起主窗、等 [`SMOKE_RENDERER_TIMEOUT_MS`] 后判「主窗对象仍在」、写一行结果文件、退出。
//! 不进常驻服务（托盘 / 热键 / 剪贴板 / 更新检查一律不起，也不碰用户的 `log.config`）。
//!
//! **现状局限**（改进计划 EN-06，批 4）：只判主窗对象存在，不等 `renderer-ready`、不查悬浮层，
//! 白屏也会通过；CI 目前既不装包也不跑 smoke，本模块只供手动 / 真机验收用。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `parseSmokeResultFile` | [`parse_smoke_result_file`] |
//! | `smokeUserDataParent` | [`smoke_user_data_parent`] |
//! | `smokeResultFileBody` / `smokeExitLogLine` | [`smoke_result_body`] / [`smoke_exit_log_line`] |
//! | `smokeCoverageLine` | [`smoke_coverage_line`] |
//! | `SMOKE_RENDERER_TIMEOUT_MS` | [`SMOKE_RENDERER_TIMEOUT_MS`] |
//! | `smokeSingleInstanceExitCode` / `smokeProcessExitCode` | [`single_instance_exit_code`] / [`process_exit_code`] |
//! | `smokeCleanupScript`（独立 node 子进程删临时目录） | **不移植**：Rust 版直接在退出前删，没有「父进程还活着」的竞争 |

use std::path::{Path, PathBuf};

/// 结果文件参数前缀。
const PREFIX: &str = "--smoke-result=";
const MAX_ARG: usize = 2048;

/// 渲染层就绪的等待上限。
pub const SMOKE_RENDERER_TIMEOUT_MS: u64 = 15_000;

/// argv 里有没有 `--smoke`。
#[must_use]
pub fn is_smoke(argv: &[String]) -> bool {
    argv.iter().any(|a| a == "--smoke")
}

/// 仅 `--smoke` 且**绝对路径**才接受结果文件；相对路径一律拒绝（TS `parseSmokeResultFile`）。
#[must_use]
pub fn parse_smoke_result_file(argv: &[String]) -> Option<PathBuf> {
    if !is_smoke(argv) {
        return None;
    }
    let arg = argv.iter().find(|a| a.starts_with(PREFIX))?;
    if arg.len() > MAX_ARG {
        return None;
    }
    let raw = &arg[PREFIX.len()..];
    if raw.is_empty() {
        return None;
    }
    let p = Path::new(raw);
    // Windows 上 `\foo` 在 Rust 里算 absolute，但它是 drive-relative；显式要求盘符
    if !p.is_absolute() || (cfg!(windows) && !raw.as_bytes().get(1).is_some_and(|b| *b == b':')) {
        return None;
    }
    Some(p.to_path_buf())
}

/// `--replay <Power.log>` 开发参数的前缀形式与分离形式都接受。
///
/// 只作开发 / 自检用：启动后把这份日志整份重放进引擎，dump 一次 `AppState` 到 stdout
/// （`REPLAY_STATE <json>` 一行），主窗随后显示这一局。与 `--smoke` 不同，
/// 它**不**退出进程，也不禁用常驻服务。
#[must_use]
pub fn parse_replay_log(argv: &[String]) -> Option<PathBuf> {
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        let raw = if let Some(v) = a.strip_prefix(REPLAY_PREFIX) {
            v
        } else if a == "--replay" {
            it.next()?.as_str()
        } else {
            continue;
        };
        if raw.is_empty() || raw.len() > MAX_ARG {
            return None;
        }
        return Some(PathBuf::from(raw));
    }
    None
}

const REPLAY_PREFIX: &str = "--replay=";

/// 重放后 dump 到 stdout 的那一行前缀（`tests/replay_e2e.rs` 与人工核对都认它）。
pub const REPLAY_STATE_PREFIX: &str = "REPLAY_STATE ";

/// `HEARTHMATE_SMOKE_USER_DATA` 只允许作为父目录；空则用系统临时目录。
#[must_use]
pub fn smoke_user_data_parent(env_dir: Option<&str>, tmpdir: &Path) -> PathBuf {
    match env_dir.map(str::trim).filter(|s| !s.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => tmpdir.to_path_buf(),
    }
}

/// 结果文件正文（TS `smokeResultFileBody`）。
#[must_use]
pub fn smoke_result_body(ok: bool, detail: Option<&str>) -> String {
    if ok {
        "SMOKE_OK".to_string()
    } else {
        format!("SMOKE_FAIL {}", detail.unwrap_or("unknown"))
    }
}

/// 退出时打的那一行（TS `smokeExitLogLine`）。
#[must_use]
pub fn smoke_exit_log_line(final_ok: bool, ok: bool, detail: Option<&str>) -> String {
    if final_ok {
        smoke_result_body(ok, detail)
    } else {
        format!("SMOKE_FAIL {}", detail.unwrap_or("result-file"))
    }
}

/// 覆盖面一行（M-13）：`SMOKE_COVERAGE watcher=ok tray=ok …`，键按插入序。
#[must_use]
pub fn smoke_coverage_line(coverage: &[(&str, &str)]) -> String {
    let parts: Vec<String> = coverage.iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("SMOKE_COVERAGE {}", parts.join(" "))
}

/// 第二个实例：冒烟时算失败（1），常规运行算成功（0）。
#[must_use]
pub fn single_instance_exit_code(smoke: bool) -> i32 {
    i32::from(smoke)
}

#[must_use]
pub fn process_exit_code(ok: bool) -> i32 {
    i32::from(!ok)
}

/// 冒烟模式下**不**起常驻服务（TS `appRuntimeShouldStart`）。
#[must_use]
pub fn runtime_should_start(smoke: bool) -> bool {
    !smoke
}

/// 写结果文件并给出退出码。写不进去也算失败（CI 靠这个文件判定）。
#[must_use]
pub fn finish(result_file: Option<&Path>, ok: bool, detail: Option<&str>) -> i32 {
    let body = smoke_result_body(ok, detail);
    let Some(file) = result_file else {
        tracing::info!("{}", smoke_exit_log_line(true, ok, detail));
        return process_exit_code(ok);
    };
    match hm_data::fs::write_file_atomic(
        file,
        body.as_bytes(),
        hm_data::fs::AtomicWriteOptions::fast(),
    ) {
        Ok(()) => {
            tracing::info!("{}", smoke_exit_log_line(true, ok, detail));
            process_exit_code(ok)
        }
        Err(e) => {
            tracing::error!("{}", smoke_exit_log_line(false, ok, Some(&e.to_string())));
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_replay_log;

    #[test]
    fn replay_arg_accepts_both_forms() {
        let argv = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        assert_eq!(
            parse_replay_log(&argv(&["hearthmate", "--replay=/tmp/Power.log"])),
            Some(std::path::PathBuf::from("/tmp/Power.log"))
        );
        assert_eq!(
            parse_replay_log(&argv(&["hearthmate", "--replay", "/tmp/Power.log"])),
            Some(std::path::PathBuf::from("/tmp/Power.log"))
        );
        assert!(parse_replay_log(&argv(&["hearthmate"])).is_none());
        assert!(parse_replay_log(&argv(&["hearthmate", "--replay="])).is_none());
        assert!(parse_replay_log(&argv(&["hearthmate", "--replay"])).is_none());
    }

    use super::{
        finish, is_smoke, parse_smoke_result_file, process_exit_code, runtime_should_start,
        single_instance_exit_code, smoke_coverage_line, smoke_exit_log_line, smoke_result_body,
        smoke_user_data_parent,
    };
    use std::path::Path;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn result_file_needs_smoke_flag_and_absolute_path() {
        assert!(parse_smoke_result_file(&argv(&["--smoke-result=/tmp/a"])).is_none());
        assert!(parse_smoke_result_file(&argv(&["--smoke", "--smoke-result=rel/a"])).is_none());
        assert!(parse_smoke_result_file(&argv(&["--smoke", "--smoke-result="])).is_none());
        assert!(parse_smoke_result_file(&argv(&["--smoke"])).is_none());
        let long = format!("--smoke-result=/{}", "a".repeat(3000));
        assert!(parse_smoke_result_file(&argv(&["--smoke", &long])).is_none());
        assert!(is_smoke(&argv(&["--smoke"])));
        assert!(!is_smoke(&argv(&["smoke"])));
    }

    #[cfg(not(windows))]
    #[test]
    fn absolute_posix_path_is_accepted() {
        assert_eq!(
            parse_smoke_result_file(&argv(&["--smoke", "--smoke-result=/tmp/out.txt"]))
                .expect("合法")
                .to_string_lossy(),
            "/tmp/out.txt"
        );
    }

    #[test]
    fn user_data_parent_falls_back_to_tmp() {
        assert_eq!(
            smoke_user_data_parent(None, Path::new("/tmp")),
            Path::new("/tmp")
        );
        assert_eq!(
            smoke_user_data_parent(Some("  "), Path::new("/tmp")),
            Path::new("/tmp")
        );
        assert_eq!(
            smoke_user_data_parent(Some("/data/smoke"), Path::new("/tmp")),
            Path::new("/data/smoke")
        );
    }

    #[test]
    fn result_body_and_exit_lines() {
        assert_eq!(smoke_result_body(true, None), "SMOKE_OK");
        assert_eq!(smoke_result_body(false, None), "SMOKE_FAIL unknown");
        assert_eq!(
            smoke_result_body(false, Some("timeout")),
            "SMOKE_FAIL timeout"
        );
        assert_eq!(smoke_exit_log_line(true, true, None), "SMOKE_OK");
        assert_eq!(
            smoke_exit_log_line(false, true, None),
            "SMOKE_FAIL result-file"
        );
        assert_eq!(process_exit_code(true), 0);
        assert_eq!(process_exit_code(false), 1);
        assert_eq!(single_instance_exit_code(true), 1);
        assert_eq!(single_instance_exit_code(false), 0);
        assert!(!runtime_should_start(true));
        assert!(runtime_should_start(false));
    }

    #[test]
    fn coverage_line_keeps_insertion_order() {
        assert_eq!(
            smoke_coverage_line(&[("watcher", "ok"), ("tray", "skip"), ("hotkey", "ok")]),
            "SMOKE_COVERAGE watcher=ok tray=skip hotkey=ok"
        );
        assert_eq!(smoke_coverage_line(&[]), "SMOKE_COVERAGE ");
    }

    #[test]
    fn finish_writes_the_file() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("smoke.txt");
        assert_eq!(finish(Some(&file), true, None), 0);
        assert_eq!(std::fs::read_to_string(&file).expect("读"), "SMOKE_OK");
        assert_eq!(finish(Some(&file), false, Some("renderer")), 1);
        assert_eq!(
            std::fs::read_to_string(&file).expect("读"),
            "SMOKE_FAIL renderer"
        );
        // 没有结果文件时只看退出码
        assert_eq!(finish(None, true, None), 0);
        // 写不进去（目录不存在且建不出来）一律算失败
        assert_eq!(finish(Some(Path::new("/proc/nope/x")), true, None), 1);
    }
}
