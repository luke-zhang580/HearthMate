//! `scripts/cross-build-windows.mjs` 的 Rust 移植（批 0 ④，x0-xtask-b）。
//!
//! 在 Linux / macOS 上把 hm-app 交叉编译成 Windows exe（只出 exe，不出安装包）。目标优先级与依据见
//! JS 版文件头：先试 `x86_64-pc-windows-msvc` + cargo-xwin（须开发者自己设 `XWIN_ACCEPT_LICENSE=1`
//! 接受微软 SDK 许可，E1-16），失败回落 `x86_64-pc-windows-gnu`（只作烟测，不得分发）。
//!
//! 参数与 JS 版相同：`--target <triple>`、`--debug`。环境变量 `CARGO_TARGET_DIR`、
//! `HEARTHMATE_CARGO_JOBS`、`XWIN_ACCEPT_LICENSE` 口径不变。与 JS 版的差别只在 cargo 起不来时
//! 括号里的原因文字（Node 是 `spawnSync cargo ENOENT`，这里是操作系统的错误描述）。

use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use super::build_genpool::json::{self, JsValue};
use super::build_genpool::node;

const MSVC: &str = "x86_64-pc-windows-msvc";
const GNU: &str = "x86_64-pc-windows-gnu";
/// cargo-xwin / xwin 下载的 CRT 与 Windows SDK 适用的微软许可（xwin 的 --accept-license 指向同一份）。
const XWIN_LICENSE_URL: &str = "https://go.microsoft.com/fwlink/?LinkId=2086102";

fn fail(message: &str) -> ExitCode {
    eprintln!("[cross-build] {message}");
    ExitCode::from(1)
}

/// 开发者是否自己显式接受了微软许可（E1-16：不代为设置）。
fn xwin_license_accepted() -> bool {
    matches!(
        std::env::var("XWIN_ACCEPT_LICENSE").as_deref(),
        Ok("1" | "true")
    )
}

fn xwin_license_hint() -> String {
    format!(
        "msvc 目标要由 cargo-xwin 下载微软 CRT / Windows SDK，须先接受微软许可：{XWIN_LICENSE_URL}\n  \
         阅读并同意后显式设置环境变量再重跑，例如：XWIN_ACCEPT_LICENSE=1 cargo xtask cross-win"
    )
}

struct Args {
    target: String,
    debug: bool,
}

/// 解析参数；出错时返回已打印好报错的退出码。
fn parse_args(argv: &[String]) -> Result<Args, ExitCode> {
    let mut out = Args {
        target: String::new(),
        debug: false,
    };
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--target" => {
                i += 1;
                match argv.get(i).filter(|v| !v.is_empty()) {
                    Some(value) => out.target = value.clone(),
                    None => return Err(fail("--target 需要一个 triple 参数")),
                }
            }
            "--debug" => out.debug = true,
            other => return Err(fail(&format!("未知参数：{other}"))),
        }
        i += 1;
    }
    Ok(out)
}

/// `spawnSync(cmd, args)` 能起来且退出码为 0
fn has(cmd: &str, args: &[&str]) -> bool {
    Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// cargo metadata 里的 target_directory（尊重 CARGO_TARGET_DIR）。
fn target_dir(root: &Path) -> Option<String> {
    let out = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(root)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let meta = json::parse(if text.is_empty() { "{}" } else { text.as_str() }).ok()?;
    match meta.get("target_directory") {
        Some(JsValue::String(dir)) => Some(dir.clone()),
        _ => None,
    }
}

/// 跑一次 cargo 构建；成功返回 None，失败返回原因（`cargo exit N` 或起不来的错误）。
fn build_failure(root: &Path, target: &str, debug: bool) -> Option<String> {
    let mut args: Vec<String> = if target == MSVC {
        vec!["xwin".into(), "build".into()]
    } else {
        vec!["build".into()]
    };
    args.extend(["-p", "hm-app", "--target", target].map(String::from));
    if !debug {
        args.push("--release".into());
    }
    if let Ok(jobs) = std::env::var("HEARTHMATE_CARGO_JOBS") {
        if !jobs.is_empty() && jobs.bytes().all(|b| b.is_ascii_digit()) {
            args.push("-j".into());
            args.push(jobs);
        }
    }
    // E1-16：原样透传环境，不替开发者接受微软许可（XWIN_ACCEPT_LICENSE 只能由开发者自己设）
    println!("[cross-build] cargo {}", args.join(" "));
    match Command::new("cargo")
        .args(args)
        .current_dir(root)
        .env_remove("ELECTRON_RUN_AS_NODE")
        .status()
    {
        Err(e) => Some(e.to_string()),
        Ok(status) if status.success() => None,
        Ok(status) => Some(match status.code() {
            Some(code) => format!("cargo exit {code}"),
            None => "cargo exit null".to_string(),
        }),
    }
}

/// `(size / 1024 / 1024).toFixed(1)`：toFixed 取最接近的一位小数，正好一半时取大的
fn mib_one_decimal(size: u64) -> String {
    let tenths = (u128::from(size) * 10 + 524_288) / 1_048_576;
    format!("{}.{}", tenths / 10, tenths % 10)
}

pub fn run(argv: &[String]) -> crate::Result<ExitCode> {
    let root = node::repo_root()?;
    let args = match parse_args(argv) {
        Ok(args) => args,
        Err(code) => return Ok(code),
    };

    // IR-G2-07：tauri.conf.json 的 frontendDist 指向 dist/tauri；generate_context! 在编译期就要求它存在。
    // 判据与 hm-app build.rs 同口径：主窗入口 dist/tauri/index.html（WASM 主窗页；r15 起不再产出 TS 主窗页）
    let index = root.join("dist").join("tauri").join("index.html");
    if !index.exists() {
        return Ok(fail(
            "dist/tauri/index.html 不存在——先跑 `npm run build:ui && npm run build && npm run stage:tauri`\
             （tauri.conf.json 的 frontendDist 指向 dist/tauri，主窗页是 hm-ui 产物，装配在它的根）",
        ));
    }
    if !has("cargo", &["--version"]) {
        return Ok(fail(
            "未找到 cargo（安装 rustup 后重试：https://rustup.rs）",
        ));
    }

    let mut candidates: Vec<String> = if args.target.is_empty() {
        vec![MSVC.to_string(), GNU.to_string()]
    } else {
        vec![args.target.clone()]
    };
    if candidates.iter().any(|t| t == MSVC) && !has("cargo", &["xwin", "--version"]) {
        if args.target == MSVC {
            return Ok(fail("未找到 cargo-xwin：cargo install --locked cargo-xwin"));
        }
        eprintln!("[cross-build] 未找到 cargo-xwin，跳过 msvc 目标");
        candidates.retain(|t| t != MSVC);
    }
    if candidates.iter().any(|t| t == MSVC) && !xwin_license_accepted() {
        if args.target == MSVC {
            return Ok(fail(&xwin_license_hint()));
        }
        eprintln!("[cross-build] 跳过 msvc 目标：{}", xwin_license_hint());
        candidates.retain(|t| t != MSVC);
    }

    let mut built: Option<String> = None;
    let mut failures: Vec<String> = Vec::new();
    for target in &candidates {
        match build_failure(&root, target, args.debug) {
            None => {
                built = Some(target.clone());
                break;
            }
            Some(reason) => {
                failures.push(format!("{target}: {reason}"));
                eprintln!("[cross-build] {target} 失败（{reason}）");
            }
        }
    }
    let Some(built) = built else {
        return Ok(fail(&format!("全部目标都失败：{}", failures.join("；"))));
    };

    let Some(dir) = target_dir(&root) else {
        return Ok(fail("cargo metadata 读不出 target_directory"));
    };
    let profile = if args.debug { "debug" } else { "release" };
    let exe = node::normalize(
        &Path::new(&dir)
            .join(&built)
            .join(profile)
            .join("hearthmate.exe"),
    );
    if !exe.exists() {
        return Ok(fail(&format!("未产出预期文件：{}", exe.display())));
    }
    let size = std::fs::metadata(&exe)?.len();
    println!(
        "[cross-build] {built} → {}（{} MiB）",
        exe.display(),
        mib_one_decimal(size)
    );
    if built == GNU {
        eprintln!(
            "[cross-build] 注意：gnu 目标不被 Tauri 官方支持（WebView2 loader / 资源嵌入 / 签名都只按 MSVC 验证），\
             产物只作烟测，不得分发；发布件由 .github/workflows/rust.yml 的 windows-latest 作业出。"
        );
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::mib_one_decimal;

    /// r13-xtask ③：两个目标三元组与微软许可链接与 JS 版同值。
    #[test]
    fn constants_match_js() {
        use crate::js_consts;
        let js = js_consts::script("cross-build-windows.mjs");
        assert_eq!(js_consts::string(&js, "MSVC"), super::MSVC);
        assert_eq!(js_consts::string(&js, "GNU"), super::GNU);
        assert_eq!(
            js_consts::string(&js, "XWIN_LICENSE_URL"),
            super::XWIN_LICENSE_URL
        );
    }

    #[test]
    fn mib_rounds_like_to_fixed() {
        assert_eq!(mib_one_decimal(0), "0.0");
        assert_eq!(mib_one_decimal(1_048_576), "1.0");
        // 1.25 MiB 恰好是二进制可表示的一半：toFixed 取大的 1.3（Rust 的 {:.1} 会给 1.2）
        assert_eq!(mib_one_decimal(1_310_720), "1.3");
        assert_eq!(mib_one_decimal(12_345_678), "11.8");
    }
}
