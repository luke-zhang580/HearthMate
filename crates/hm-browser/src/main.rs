//! hm-browser：无头 Chrome（CDP，chromiumoxide）驱动的浏览器工具（r15，用户 10-08 裁定 U3）。
//!
//! ```text
//! hm-browser cascade-smoke [--repo <仓库根>] [--dist <frontendDist>] [--out <输出目录>] [--main wasm]
//!     WASM 主窗 / 悬浮层真层叠冒烟，20 项断言（替代 scripts/cascade-smoke/run.mjs）+ A10 W 类接线场景与删 TS 前补锁场景；<out>/summary.json
//! hm-browser cascade-smoke summarize [--out <输出目录>]
//!     summary.json → 作业摘要（$GITHUB_STEP_SUMMARY）+ ::error / ::warning 注解（替代 summarize.mjs）
//! hm-browser cascade-smoke probe <scenario> <lang> <w> <h> <theme> '<js 表达式>' [actions]
//!     单场景量取（替代 scripts/cascade-smoke/measure.mjs）
//! hm-browser cascade-smoke dump-scenario <scenario> [lang] [settings-json]
//!     打印注入页面的场景 JSON（与 JS 版对拍）
//! hm-browser cascade-smoke serve [--root <dir>] [--port 4790]
//!     只起静态服务（替代 server.mjs 的命令行入口）
//! hm-browser measure [--dist <dir>] [--pages …] [--modes …] [--frames N] [--warmup N] [--interval ms]
//!                    [--runs N] [--out <json>] [--sizes-only] [--timeout-ms ms]
//!     hm-ui 帧耗时 / DOM 变更数 / 体积（替代 crates/hm-ui/tools/measure.mjs）
//! ```
//! 缺省值：`--repo` 从当前目录向上找含 `crates/hm-app/tauri.conf.json` 的目录；`--dist` = `<repo>/dist/tauri`；
//! `--out` = `<repo>/target/cascade-smoke`（`/target` 已被 .gitignore 忽略）。Chrome：`HM_CHROMIUM=<可执行文件>`，
//! 没设时按 chromiumoxide 的探测找 PATH 里的 chrome / chromium。

mod browser;
mod json;
mod measure;
mod server;
mod smoke;

use std::path::{Path, PathBuf};

/// 编译期的 crate 目录（找不到仓库根时的兜底；`measure` 的缺省 `--dist` 是 `crates/hm-ui/dist`）。
const MANIFEST_DIR: &str = env!("CARGO_MANIFEST_DIR");

fn find_repo() -> PathBuf {
    let marker = Path::new("crates/hm-app/tauri.conf.json");
    if let Ok(cwd) = std::env::current_dir() {
        for dir in cwd.ancestors() {
            if dir.join(marker).is_file() {
                return dir.to_path_buf();
            }
        }
    }
    Path::new(MANIFEST_DIR).join("../..")
}

fn usage() -> i32 {
    eprintln!(
        "用法：hm-browser cascade-smoke [summarize | probe … | dump-scenario … | serve …] [--repo <dir>] [--dist <dir>] \
         [--out <dir>] [--main wasm]\n      hm-browser measure [--dist <dir>] [--pages …] [--modes …] [--frames N] …"
    );
    2
}

fn parse_smoke_args(argv: &[String]) -> Result<smoke::Args, String> {
    let mut args = smoke::Args {
        repo: PathBuf::new(),
        dist: None,
        out: None,
        main: None,
        rest: Vec::new(),
    };
    let mut repo = None;
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        let mut value = |flag: &str| it.next().cloned().ok_or_else(|| format!("{flag} 缺参数值"));
        match a.as_str() {
            "--repo" => repo = Some(PathBuf::from(value("--repo")?)),
            "--dist" => args.dist = Some(PathBuf::from(value("--dist")?)),
            "--out" => args.out = Some(PathBuf::from(value("--out")?)),
            "--main" => args.main = Some(value("--main")?),
            s if s.starts_with("--main=") => args.main = Some(s["--main=".len()..].to_owned()),
            _ => args.rest.push(a.clone()),
        }
    }
    args.repo = repo.unwrap_or_else(find_repo);
    Ok(args)
}

async fn run(argv: Vec<String>) -> i32 {
    let Some(cmd) = argv.first() else {
        return usage();
    };
    match cmd.as_str() {
        "cascade-smoke" => {
            let (sub, rest) = match argv.get(1).map(String::as_str) {
                Some(s @ ("summarize" | "probe" | "dump-scenario" | "serve")) => (s, &argv[2..]),
                _ => ("run", &argv[1..]),
            };
            let args = match parse_smoke_args(rest) {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("[cascade-smoke] {e}");
                    return 2;
                }
            };
            if sub == "run" && !args.rest.is_empty() {
                eprintln!("[cascade-smoke] 未知参数 {}", args.rest.join(" "));
                return 2;
            }
            let res = match sub {
                "summarize" => Ok(smoke::summarize(&args)),
                "probe" => smoke::probe(&args).await,
                "dump-scenario" => smoke::dump_scenario(&args),
                "serve" => smoke::serve(&args).await,
                _ => smoke::run(&args).await,
            };
            res.unwrap_or_else(|e| {
                eprintln!("[cascade-smoke] {e}");
                1
            })
        }
        "measure" => {
            let crate_dir = find_repo().join("crates/hm-ui");
            measure::main(&argv[1..], &crate_dir).await
        }
        "-h" | "--help" | "help" => {
            usage();
            0
        }
        _ => usage(),
    }
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("[hm-browser] 建 tokio 运行时失败：{e}");
            std::process::exit(2);
        }
    };
    // 浏览器 / 服务都在 run() 里收尾（Session::close），这里退出时不会留下孤儿进程
    let code = runtime.block_on(run(argv));
    drop(runtime);
    std::process::exit(code);
}
