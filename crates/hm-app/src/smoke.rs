//! `--smoke` 冒烟模式（`archive/electron-ts:src/main/smokeArgs.ts` + `main.ts` 的 smoke 段）。
//!
//! 打包件的自检：起主窗与悬浮层、等两者的渲染层都发出 `renderer-ready`（上限
//! [`SMOKE_RENDERER_TIMEOUT_MS`]），写一行结果文件、退出。
//! 可选 `--smoke-hold-ms=<0..300000>` 在两窗就绪后保留原生诊断时间，结束时重新检查当前页面就绪状态。
//! 停留期间每秒向 stdout 写 `SMOKE_STATE_STREAM <JSON>`，只含订阅、在途和遗留计数，便于核对真实流量边界。
//! 不进常驻服务（托盘 / 热键 / 剪贴板 / 更新检查一律不起，也不碰用户的 `log.config`）。
//!
//! # 判定（EN-06）
//!
//! 通过 = [`SMOKE_REQUIRED_WINDOWS`] 里的每个窗口**对象仍在**且其页面**调过 `renderer-ready`**
//! （[`smoke_verdict`]）。`renderer-ready` 是入口脚本初始化跑完才发的（`app.ts` / `overlay.ts`
//! 的末尾），所以白屏 / 入口脚本抛异常 / 资源没打进包都会超时失败，不再只看窗口对象。
//! 就绪信号由 `lib.rs` 包在 IPC 分发外面的一层记进 [`SmokeProbe`]（不改 `ipc/core.rs`）。
//!
//! 结果文件：`SMOKE_OK`，或 `SMOKE_FAIL <原因>`，原因形如
//! `timeout-15000ms renderer-not-ready=overlay` / `no-window=main`（[`smoke_verdict`]）。
//!
//! CI（`rust.yml` 的 `package` 作业「tauri build + installer smoke (windows)」，r15 从 windows 测试作业拆出）在
//! `tauri build` 之后静默装 NSIS 包、跑 `hearthmate.exe --smoke --smoke-result=<file>`、再带 `--replay`
//! 跑一份金标断言 `REPLAY_STATE`、最后静默卸载并检查安装目录删净。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `parseSmokeResultFile` | [`parse_smoke_result_file`] |
//! | `smokeUserDataParent` | [`smoke_user_data_parent`] |
//! | `mkdtempSync(parent/hearthmate-smoke-)` + `app.setPath('userData')` | [`create_smoke_user_data_dir`] + [`crate::paths::set_user_data_override`]（CR-55） |
//! | `smokeResultFileBody` / `smokeExitLogLine` | [`smoke_result_body`] / [`smoke_exit_log_line`] |
//! | `smokeCoverageLine` | [`smoke_coverage_line`] |
//! | `SMOKE_RENDERER_TIMEOUT_MS` | [`SMOKE_RENDERER_TIMEOUT_MS`] |
//! | `smokeProcessExitCode` | [`process_exit_code`]（第二实例由 `tauri-plugin-single-instance` 转交后退出） |
//! | `smokeCleanupScript`（独立 node 子进程删临时目录） | [`remove_smoke_user_data_dir`]：Rust 版在 `RunEvent::Exit` 收尾后直接删，没有「父进程还活着」的竞争 |

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// 结果文件参数前缀。
const PREFIX: &str = "--smoke-result=";
const MAX_ARG: usize = 2048;

/// 渲染层就绪的等待上限（EN-06：到齐即判，不再固定睡满）。
///
/// CI 的 windows-latest 首次起 WebView2 要冷启动运行时，悬浮层又排在事件循环 Ready 之后建，
/// 留足 30 s；真机通常 1–3 s 内到齐。
pub const SMOKE_RENDERER_TIMEOUT_MS: u64 = 30_000;

/// 到齐判定的轮询间隔。
pub const SMOKE_POLL_INTERVAL_MS: u64 = 100;

/// 冒烟必须到齐的窗口（label）：主窗 + 悬浮层。
pub const SMOKE_REQUIRED_WINDOWS: [&str; 2] = [
    hm_domain::labels::MAIN_LABEL,
    hm_domain::labels::OVERLAY_LABEL,
];

/// 渲染层就绪那条 IPC 的**命令名**（`generate_handler!` 里的函数名，通道名是 `renderer-ready`）。
pub const RENDERER_READY_COMMAND: &str = "renderer_ready";

/// 冒烟期间记下「哪些窗口的页面发过 `renderer-ready`」。克隆共享同一份。
#[derive(Debug, Clone, Default)]
pub struct SmokeProbe {
    ready: Arc<Mutex<BTreeSet<String>>>,
}

impl SmokeProbe {
    /// IPC 分发前调用：只认 [`RENDERER_READY_COMMAND`]，其余命令忽略。
    pub fn note_invoke(&self, command: &str, label: &str) {
        if command != RENDERER_READY_COMMAND {
            return;
        }
        if let Ok(mut set) = self.ready.lock() {
            set.insert(label.to_string());
        }
    }

    /// 到目前为止发过就绪的窗口。
    #[must_use]
    pub fn ready_labels(&self) -> BTreeSet<String> {
        self.ready.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// 页面开始重新加载后，旧页面的 ready 不能代替新页面的就绪信号。
    pub(crate) fn note_navigation_start(&self, label: &str) {
        if let Ok(mut ready) = self.ready.lock() {
            ready.remove(label);
        }
    }
}

/// 冒烟判定（纯函数）：`window_exists(label)` 查窗口对象，`ready` 是发过就绪的 label。
///
/// # Errors
///
/// 未到齐时给出原因：先报缺窗口（`no-window=a,b`），再报未就绪（`renderer-not-ready=a,b`），
/// 两者可同时出现（空格分隔）。
pub fn smoke_verdict(
    window_exists: impl Fn(&str) -> bool,
    ready: &BTreeSet<String>,
) -> Result<(), String> {
    let missing: Vec<&str> = SMOKE_REQUIRED_WINDOWS
        .iter()
        .copied()
        .filter(|l| !window_exists(l))
        .collect();
    let not_ready: Vec<&str> = SMOKE_REQUIRED_WINDOWS
        .iter()
        .copied()
        .filter(|l| !ready.contains(*l))
        .collect();
    let mut parts = Vec::new();
    if !missing.is_empty() {
        parts.push(format!("no-window={}", missing.join(",")));
    }
    if !not_ready.is_empty() {
        parts.push(format!("renderer-not-ready={}", not_ready.join(",")));
    }
    if parts.is_empty() {
        Ok(())
    } else {
        Err(parts.join(" "))
    }
}

/// 超时后的失败原因：`timeout-<ms>ms <smoke_verdict 的原因>`。
#[must_use]
pub fn smoke_timeout_detail(timeout_ms: u64, reason: &str) -> String {
    format!("timeout-{timeout_ms}ms {reason}")
}

/// argv 里有没有 `--smoke`。
#[must_use]
pub fn is_smoke(argv: &[String]) -> bool {
    argv.iter().any(|a| a == "--smoke")
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SmokeHoldError {
    #[error("--smoke-hold-ms requires --smoke")]
    RequiresSmoke,
    #[error("--smoke-hold-ms must be specified once")]
    Duplicate,
    #[error("--smoke-hold-ms must be an integer from 0 to 300000")]
    InvalidValue,
}

/// 有上限的原生诊断停留时间。默认不延时；无效参数在用户数据、日志与窗口初始化之前拒绝。
pub(crate) fn parse_smoke_hold(argv: &[String]) -> Result<std::time::Duration, SmokeHoldError> {
    let mut values = argv.iter().filter_map(|arg| {
        if arg == "--smoke-hold-ms" {
            Some("")
        } else {
            arg.strip_prefix("--smoke-hold-ms=")
        }
    });
    let Some(raw) = values.next() else {
        return Ok(std::time::Duration::ZERO);
    };
    if !is_smoke(argv) {
        return Err(SmokeHoldError::RequiresSmoke);
    }
    if values.next().is_some() {
        return Err(SmokeHoldError::Duplicate);
    }
    let millis = raw
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| raw.parse::<u64>().ok())
        .flatten()
        .filter(|ms| *ms <= 300_000)
        .ok_or(SmokeHoldError::InvalidValue)?;
    Ok(std::time::Duration::from_millis(millis))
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

/// 冒烟临时 userData 目录名前缀（TS `mkdtempSync(path.join(parent, 'hearthmate-smoke-'))`）。
pub const SMOKE_USER_DATA_PREFIX: &str = "hearthmate-smoke-";

/// 在 `parent` 下新建一个本次冒烟独占的 userData 目录（TS `mkdtempSync`，CR-55）。
///
/// 目录名 `hearthmate-smoke-<pid>-<序号><纳秒>`，用 `create_dir`（不是 `create_dir_all`）独占创建：
/// 撞名就换一个，绝不复用已存在的目录。
///
/// # Errors
/// 建父目录失败，或连试 64 次都撞名 / 失败。
pub fn create_smoke_user_data_dir(parent: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(parent)?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let mut last_err = None;
    for attempt in 0..64u32 {
        let dir = parent.join(format!(
            "{SMOKE_USER_DATA_PREFIX}{}-{attempt:02x}{nanos:08x}",
            std::process::id()
        ));
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("smoke userData")))
}

/// 冒烟结束删临时 userData：只删 [`create_smoke_user_data_dir`] 建的那种目录
/// （名字带前缀、且不是调用方给的父目录本身）——环境变量指定的路径永不递归删除。
/// 返回是否真的删掉了。失败不覆盖冒烟结果。
pub fn remove_smoke_user_data_dir(dir: &Path, parent: &Path) -> bool {
    let owned = dir.parent() == Some(parent)
        && dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(SMOKE_USER_DATA_PREFIX));
    owned && std::fs::remove_dir_all(dir).is_ok()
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
        create_smoke_user_data_dir, finish, is_smoke, parse_smoke_result_file, process_exit_code,
        remove_smoke_user_data_dir, runtime_should_start, smoke_coverage_line, smoke_exit_log_line,
        smoke_result_body, smoke_user_data_parent, SMOKE_USER_DATA_PREFIX,
    };
    use std::path::Path;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn native_hold_requires_smoke_and_a_single_bounded_integer() {
        use super::{parse_smoke_hold, SmokeHoldError as E};
        use std::time::Duration;

        assert_eq!(parse_smoke_hold(&argv(&[])), Ok(Duration::ZERO));
        assert_eq!(parse_smoke_hold(&argv(&["--smoke"])), Ok(Duration::ZERO));
        for millis in [0, 1, 120_000, 300_000] {
            assert_eq!(
                parse_smoke_hold(&argv(&["--smoke", &format!("--smoke-hold-ms={millis}")])),
                Ok(Duration::from_millis(millis))
            );
        }
        assert_eq!(
            parse_smoke_hold(&argv(&["--smoke-hold-ms=0"])),
            Err(E::RequiresSmoke)
        );
        assert_eq!(
            parse_smoke_hold(&argv(&[
                "--smoke",
                "--smoke-hold-ms=1",
                "--smoke-hold-ms=2"
            ])),
            Err(E::Duplicate)
        );
        for value in [
            "",
            "-1",
            "+1",
            "1.5",
            " 1",
            "300001",
            "18446744073709551616",
        ] {
            assert_eq!(
                parse_smoke_hold(&argv(&["--smoke", &format!("--smoke-hold-ms={value}")])),
                Err(E::InvalidValue),
                "{value}"
            );
        }
        assert_eq!(
            parse_smoke_hold(&argv(&["--smoke", "--smoke-hold-ms"])),
            Err(E::InvalidValue)
        );
    }

    #[test]
    fn reloading_one_page_requires_its_new_ready_signal() {
        use super::{smoke_verdict, SmokeProbe};
        let probe = SmokeProbe::default();
        let callback = probe.clone();
        probe.note_invoke("renderer_ready", "main");
        probe.note_invoke("renderer_ready", "overlay");
        assert_eq!(smoke_verdict(|_| true, &probe.ready_labels()), Ok(()));

        callback.note_navigation_start("overlay");
        assert_eq!(
            smoke_verdict(|_| true, &probe.ready_labels()),
            Err("renderer-not-ready=overlay".to_string())
        );
        callback.note_navigation_start("overlay");
        callback.note_navigation_start("unknown-window");
        callback.note_invoke("get_state", "overlay");
        assert!(smoke_verdict(|_| true, &probe.ready_labels()).is_err());
        callback.note_invoke("renderer_ready", "overlay");
        assert_eq!(smoke_verdict(|_| true, &probe.ready_labels()), Ok(()));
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

    /// CR-55：`HEARTHMATE_SMOKE_USER_DATA` 只作父目录，冒烟在其下独占新建一个临时 userData，
    /// 收尾只删自己建的那个（父目录与别的目录一概不碰）。
    #[test]
    fn smoke_user_data_dir_is_fresh_and_cleanup_only_touches_own_dir() {
        let root = tempfile::tempdir().expect("临时目录");
        let parent = smoke_user_data_parent(
            Some(root.path().join("ci").to_str().expect("utf8")),
            Path::new("/unused"),
        );
        let a = create_smoke_user_data_dir(&parent).expect("建目录");
        let b = create_smoke_user_data_dir(&parent).expect("再建");
        assert_ne!(a, b, "每次都是新目录");
        assert_eq!(a.parent(), Some(parent.as_path()));
        assert!(a
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(SMOKE_USER_DATA_PREFIX)));
        std::fs::write(a.join("settings.json"), "{}").expect("写");
        // 父目录本身、不带前缀的兄弟目录都不删
        assert!(!remove_smoke_user_data_dir(&parent, root.path()));
        let other = parent.join("keep-me");
        std::fs::create_dir(&other).expect("兄弟目录");
        assert!(!remove_smoke_user_data_dir(&other, &parent));
        assert!(remove_smoke_user_data_dir(&a, &parent));
        assert!(!a.exists() && other.exists() && b.exists());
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
        assert!(!runtime_should_start(true));
        assert!(runtime_should_start(false));
    }

    #[test]
    fn verdict_needs_both_windows_present_and_ready() {
        use super::{smoke_timeout_detail, smoke_verdict, SmokeProbe};
        let probe = SmokeProbe::default();
        let all = |_: &str| true;
        assert_eq!(
            smoke_verdict(all, &probe.ready_labels()),
            Err("renderer-not-ready=main,overlay".to_string())
        );
        // 别的命令不算就绪
        probe.note_invoke("get_state", "main");
        probe.note_invoke("renderer_ready", "main");
        assert_eq!(
            smoke_verdict(all, &probe.ready_labels()),
            Err("renderer-not-ready=overlay".to_string())
        );
        // 独立面板发就绪不顶替悬浮层
        probe.note_invoke("renderer_ready", "panel-deck");
        assert!(smoke_verdict(all, &probe.ready_labels()).is_err());
        probe.note_invoke("renderer_ready", "overlay");
        assert_eq!(smoke_verdict(all, &probe.ready_labels()), Ok(()));
        // 就绪过、但窗口后来没了（页面把进程带崩 / 被关）同样失败
        assert_eq!(
            smoke_verdict(|l| l != "overlay", &probe.ready_labels()),
            Err("no-window=overlay".to_string())
        );
        assert_eq!(
            smoke_verdict(|_| false, &SmokeProbe::default().ready_labels()),
            Err("no-window=main,overlay renderer-not-ready=main,overlay".to_string())
        );
        assert_eq!(
            smoke_timeout_detail(30_000, "renderer-not-ready=overlay"),
            "timeout-30000ms renderer-not-ready=overlay"
        );
        // 克隆共享同一份记录（lib.rs 的 IPC 包装与等待任务各持一份）
        let clone = probe.clone();
        assert_eq!(clone.ready_labels().len(), 3);
        // 命令名必须真是 generate_handler! 里那一条（改名时这里先红，而不是 smoke 永远超时）
        assert!(crate::ipc::IPC_COMMANDS.contains(&super::RENDERER_READY_COMMAND));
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
        // 写不进去（父路径是普通文件，目录建不出来）一律算失败。不用 `/proc/nope/x`：Windows 上它落到
        // 当前盘根 `D:\proc\nope\x`，建得出来、写得进去，用例在 Windows 上恒红还往盘根留垃圾
        assert_eq!(finish(Some(&file.join("x")), true, None), 1);
    }
}
