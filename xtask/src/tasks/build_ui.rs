//! `scripts/build-ui.mjs` 的移植（r14-xtask-port）：hm-ui 主窗包构建——在 `crates/hm-ui` 里跑
//! `trunk build [--release] [--locked]`，产物落 `crates/hm-ui/dist`，随后由 `stage-tauri` 装配进 `dist/tauri` 根。
//!
//! 规则照抄 JS 版（全文见其头注释）：
//! - **跟开关走**：tauri.conf.json 的主窗 url 是 TS 主窗（回退）时直接跳过（`--force` 照跑）；
//! - **档位**：缺省 `--release`；`--dev` 走 trunk 的 debug 档；
//! - **测量包**（W10）：`--measure` 给 trunk 加 `--features replay`（回放驱动 / 状态页 PoC / `#hm-perf` 打点进悬浮层包，
//!   给 `measure.mjs` / `hm-browser measure` 用；产物同落 `crates/hm-ui/dist`，体积不作数）；
//! - **锁文件**：`--locked`，或环境变量 `CI` 为真（未设、空串、`0`、`false` 为假）时自动加；
//! - **目标目录**：`HM_UI_TARGET_DIR` 给了就作为 trunk 子进程的 `CARGO_TARGET_DIR`；
//! - **路径前缀映射（只在 release 档）**：仓库根 → `/hm`、`$CARGO_HOME` → `/cargo`、`$RUSTUP_HOME` → `/rustup`，经
//!   `CARGO_ENCODED_RUSTFLAGS` 追加 `--remap-path-prefix`（已有的 `CARGO_ENCODED_RUSTFLAGS` / `RUSTFLAGS` 原样保留在前，
//!   并删掉 `RUSTFLAGS`）。`ui-size` 的「未映射」断言共用这里的映射表（[`local_prefixes`]）。
//!
//! 用法：`cargo xtask build-ui [--dev] [--measure] [--locked] [--force]`（未知参数忽略，同 JS 版）。
//! 与 JS 版的差别：trunk 退出码超出 0–255（只在 Windows 上可能）时退出码记 1；主窗开关读不出时报
//! `[xtask build-ui] …`（JS 是未捕获异常的栈）。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus};

use crate::main_window::{self, MainBuild};
use crate::util;

/// 路径前缀映射的目标（`ui-size` 的「未映射」断言共用）。
pub(crate) const REMAP_REPO: &str = "/hm";
pub(crate) const REMAP_CARGO_HOME: &str = "/cargo";
pub(crate) const REMAP_RUSTUP_HOME: &str = "/rustup";

/// 命令行与环境推出的选项。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Opts {
    dev: bool,
    /// 测量包：trunk `--features replay`
    measure: bool,
    locked: bool,
    force: bool,
}

/// 环境变量按「真」读：未设、空串、`0`、`false`（不分大小写）为假。
fn truthy(v: Option<&str>) -> bool {
    v.is_some_and(|v| !v.is_empty() && v != "0" && v.to_lowercase() != "false")
}

/// 命令行 + 环境变量 `CI` → 选项。
fn parse_args(argv: &[String], ci: Option<&str>) -> Opts {
    let has = |flag: &str| argv.iter().any(|a| a == flag);
    Opts {
        dev: has("--dev"),
        measure: has("--measure"),
        locked: has("--locked") || truthy(ci),
        force: has("--force"),
    }
}

/// trunk 的参数（工作目录 `crates/hm-ui`）。`--skip-version-check`：trunk 每次启动缺省去 crates.io 查新版本。
fn trunk_args(opts: Opts) -> Vec<&'static str> {
    let mut out = vec!["--skip-version-check", "build"];
    if !opts.dev {
        out.push("--release");
    }
    if opts.measure {
        out.extend(["--features", "replay"]);
    }
    if opts.locked {
        out.push("--locked");
    }
    out
}

/// 构建机绝对路径 → 固定前缀（JS 版 `remapPrefixes`）：同一目录只留第一条，按 `from` 的长度（UTF-16 码元数，与
/// JS `.length` 同口径）升序稳定排序——rustc 对同一路径取最后一条匹配的映射，更长（更具体）的放后面才生效。
/// 入参是已解析好的目录（None / 空串 = 取不到）。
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
/// 家目录 Windows 取 `USERPROFILE`、其余取 `HOME`（cargo / rustup 同口径）；显式给的目录按 `path.resolve` 口径
/// 相对当前目录解析。
pub(crate) fn local_prefixes(root: &Path) -> crate::Result<Vec<(String, &'static str)>> {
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

/// 映射表 → rustc 参数。
fn remap_flags(prefixes: &[(String, &'static str)]) -> Vec<String> {
    prefixes
        .iter()
        .map(|(from, to)| format!("--remap-path-prefix={from}={to}"))
        .collect()
}

/// 追加 rustc 参数后的 `CARGO_ENCODED_RUSTFLAGS`：取 cargo 原本会用的环境变量参数（`CARGO_ENCODED_RUSTFLAGS`
/// 优先，设了空串即「无参数」；否则 `RUSTFLAGS` 按空格切、去空项——与 cargo `rustflags_from_env` 同口径），接上
/// `extra`，以 `\x1f` 分隔。
fn with_rustflags(encoded: Option<&str>, rustflags: Option<&str>, extra: &[String]) -> String {
    let mut all: Vec<&str> = match (encoded, rustflags) {
        (Some(""), _) => Vec::new(),
        (Some(enc), _) => enc.split('\x1f').collect(),
        (None, Some(flags)) => flags
            .split(' ')
            .map(util::js_trim)
            .filter(|s| !s.is_empty())
            .collect(),
        (None, None) => Vec::new(),
    };
    all.extend(extra.iter().map(String::as_str));
    all.join("\x1f")
}

/// trunk 子进程环境相对当前环境的改动（`Some` 设、`None` 删）：`HM_UI_TARGET_DIR` → `CARGO_TARGET_DIR`；release 档
/// 再改写 `CARGO_ENCODED_RUSTFLAGS`、删 `RUSTFLAGS`。`get` 读当前环境，`prefixes` 是 release 档的映射表。
fn trunk_env_changes(
    get: &dyn Fn(&str) -> Option<String>,
    dev: bool,
    prefixes: &[(String, &'static str)],
) -> Vec<(&'static str, Option<String>)> {
    let mut out = Vec::new();
    if let Some(dir) = get("HM_UI_TARGET_DIR").filter(|v| !v.is_empty()) {
        out.push(("CARGO_TARGET_DIR", Some(dir)));
    }
    if !dev {
        let encoded = with_rustflags(
            get("CARGO_ENCODED_RUSTFLAGS").as_deref(),
            get("RUSTFLAGS").as_deref(),
            &remap_flags(prefixes),
        );
        out.push(("CARGO_ENCODED_RUSTFLAGS", Some(encoded)));
        out.push(("RUSTFLAGS", None));
    }
    out
}

fn env_lossy(key: &str) -> Option<String> {
    std::env::var_os(key).map(|v| v.to_string_lossy().into_owned())
}

/// 子进程被信号终止时的信号名（Node `spawnSync` 的 `signal` 字段）。
#[cfg(unix)]
fn signal_name(status: &ExitStatus) -> Option<String> {
    use std::os::unix::process::ExitStatusExt;
    let sig = status.signal()?;
    let name = match sig {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        6 => "SIGABRT",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        14 => "SIGALRM",
        15 => "SIGTERM",
        _ => return Some(sig.to_string()),
    };
    Some(name.to_string())
}

#[cfg(not(unix))]
fn signal_name(_status: &ExitStatus) -> Option<String> {
    None
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let root = util::repo_root()?;
    let opts = parse_args(args, env_lossy("CI").as_deref());
    if main_window::main_build(&root)? != MainBuild::Wasm && !opts.force {
        println!(
            "[build-ui] 主窗是 TS（tauri.conf.json 主窗 url = {}），跳过 hm-ui 构建（--force 照跑）",
            main_window::MAIN_PAGE_TS
        );
        return Ok(ExitCode::SUCCESS);
    }
    let trunk = trunk_args(opts);
    let prefixes = if opts.dev {
        Vec::new()
    } else {
        local_prefixes(&root)?
    };
    let changes = trunk_env_changes(&env_lossy, opts.dev, &prefixes);
    let target_dir = changes
        .iter()
        .find(|(k, _)| *k == "CARGO_TARGET_DIR")
        .and_then(|(_, v)| v.clone())
        .or_else(|| env_lossy("CARGO_TARGET_DIR"))
        .filter(|v| !v.is_empty())
        .map_or_else(String::new, |dir| format!("，CARGO_TARGET_DIR={dir}"));
    let remap = if opts.dev {
        String::new()
    } else {
        let pairs: Vec<String> = prefixes
            .iter()
            .map(|(from, to)| format!("{from} → {to}"))
            .collect();
        format!("，路径映射 {}", pairs.join("、"))
    };
    println!(
        "[build-ui] trunk {}（工作目录 {}{target_dir}{remap}）",
        trunk.join(" "),
        main_window::HM_UI_DIR
    );
    let mut cmd = Command::new("trunk");
    cmd.args(trunk)
        .current_dir(root.join(main_window::HM_UI_DIR));
    for (key, value) in &changes {
        match value {
            Some(v) => cmd.env(key, v),
            None => cmd.env_remove(key),
        };
    }
    let status = match cmd.status() {
        Ok(status) => status,
        Err(err) => {
            eprintln!(
                "[build-ui] 起不来 trunk：{}——先装 wasm32-unknown-unknown 目标与 trunk 0.21.14\
                 （crates/hm-ui/README.md「工具链」）",
                util::spawn_message("trunk", &err)
            );
            return Ok(ExitCode::from(1));
        }
    };
    let code = status.code();
    if code != Some(0) {
        let shown = match (code, signal_name(&status)) {
            (Some(c), _) => c.to_string(),
            (None, Some(sig)) => format!("信号 {sig}"),
            (None, None) => "信号 null".to_string(),
        };
        eprintln!("[build-ui] trunk 退出码 {shown}");
    }
    Ok(ExitCode::from(
        code.and_then(|c| u8::try_from(c).ok()).unwrap_or(1),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js_consts;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    /// 同 src/test/mainWindowSwitch.test.ts「w3-switch ①：build:ui 的 trunk 参数 / 环境」。
    #[test]
    fn trunk_args_and_options_follow_js() {
        let default = Opts::default();
        assert_eq!(
            trunk_args(default),
            ["--skip-version-check", "build", "--release"]
        );
        assert_eq!(
            trunk_args(Opts {
                dev: true,
                ..default
            }),
            ["--skip-version-check", "build"]
        );
        assert_eq!(
            trunk_args(Opts {
                locked: true,
                ..default
            }),
            ["--skip-version-check", "build", "--release", "--locked"]
        );
        assert_eq!(
            trunk_args(Opts {
                measure: true,
                locked: true,
                ..default
            }),
            [
                "--skip-version-check",
                "build",
                "--release",
                "--features",
                "replay",
                "--locked",
            ],
            "测量包（W10）：同 JS 版参数顺序"
        );
        assert_eq!(
            parse_args(&argv(&["--dev"]), None),
            Opts {
                dev: true,
                measure: false,
                locked: false,
                force: false
            }
        );
        assert_eq!(
            parse_args(&argv(&["--locked", "--force", "--bogus"]), None),
            Opts {
                dev: false,
                measure: false,
                locked: true,
                force: true
            }
        );
        assert!(parse_args(&argv(&["--measure"]), None).measure);
        assert!(parse_args(&[], Some("true")).locked);
        assert!(parse_args(&[], Some("1")).locked);
        for off in ["", "0", "false", "FALSE"] {
            assert!(!parse_args(&[], Some(off)).locked, "{off}");
        }
        assert!(!parse_args(&[], None).locked);
    }

    #[test]
    fn rustflags_are_appended_like_cargo_reads_them() {
        let extra = argv(&["--remap-path-prefix=/r=/hm"]);
        assert_eq!(
            with_rustflags(None, None, &extra),
            "--remap-path-prefix=/r=/hm"
        );
        assert_eq!(
            with_rustflags(None, Some(" -C  opt-level=1 "), &extra),
            "-C\x1fopt-level=1\x1f--remap-path-prefix=/r=/hm"
        );
        assert_eq!(
            with_rustflags(Some("-Ca\x1f-Cb"), Some("-Cignored"), &extra),
            "-Ca\x1f-Cb\x1f--remap-path-prefix=/r=/hm"
        );
        assert_eq!(
            with_rustflags(Some(""), Some("-Cignored"), &extra),
            "--remap-path-prefix=/r=/hm"
        );
        assert_eq!(with_rustflags(None, Some(""), &[]), "");
    }

    #[test]
    fn trunk_env_maps_target_dir_and_rustflags() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| (*v).to_string())
            }
        };
        let prefixes = vec![("/w/repo".to_string(), REMAP_REPO)];
        let get = env(&[("HM_UI_TARGET_DIR", "/data/x"), ("CARGO_TARGET_DIR", "/y")]);
        assert_eq!(
            trunk_env_changes(&get, true, &[]),
            [("CARGO_TARGET_DIR", Some("/data/x".to_string()))]
        );
        let get = env(&[("HM_UI_TARGET_DIR", ""), ("RUSTFLAGS", "-Cx")]);
        assert_eq!(
            trunk_env_changes(&get, false, &prefixes),
            [
                (
                    "CARGO_ENCODED_RUSTFLAGS",
                    Some("-Cx\x1f--remap-path-prefix=/w/repo=/hm".to_string())
                ),
                ("RUSTFLAGS", None),
            ]
        );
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
        assert_eq!(
            remap_flags(&[("/a b".to_string(), REMAP_REPO)]),
            ["--remap-path-prefix=/a b=/hm"]
        );
    }

    /// 常量与 `scripts/build-ui.mjs` 同值（同 r13-xtask ③）。
    #[test]
    fn constants_match_js() {
        let js = js_consts::script("build-ui.mjs");
        assert_eq!(js_consts::string(&js, "REMAP_REPO"), REMAP_REPO);
        assert_eq!(js_consts::string(&js, "REMAP_CARGO_HOME"), REMAP_CARGO_HOME);
        assert_eq!(
            js_consts::string(&js, "REMAP_RUSTUP_HOME"),
            REMAP_RUSTUP_HOME
        );
        // trunk 参数与两条提示文本照抄
        for needle in [
            "'--skip-version-check',\n    'build',",
            "...(dev ? [] : ['--release'])",
            "...(locked ? ['--locked'] : [])",
            "跳过 hm-ui 构建（--force 照跑）",
            "——先装 wasm32-unknown-unknown 目标与 trunk 0.21.14",
            "'（crates/hm-ui/README.md「工具链」）'",
            "trunk 退出码 ${r.status ?? `信号 ${r.signal}`}",
        ] {
            assert!(js.contains(needle), "build-ui.mjs 变了：{needle}");
        }
    }
}
