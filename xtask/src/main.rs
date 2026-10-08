//! HearthMate 的 `cargo xtask`（IR2 C.md §5.1 批 0 ④）：仓库脚本（`scripts/*.mjs`）的 Rust 实现，
//! 按子命令分派。
//!
//! 用法：`cargo xtask <任务> [参数…]`（别名在 `.cargo/config.toml`）；`cargo xtask help` 列出全部任务。
//! 每个任务与对应的 JS 脚本同输入同退出码、同报错文本（迁移期两版并存，编排者对跑比较；CI 暂不切换）。
//! 列表末尾几项（min-tests、mod-cycles 等）是去 npm 之后新加的，没有 JS 版。
//! 对跑时直接执行构建出的二进制（`cargo run` 自己会往 stderr 打 Compiling / Running 行）。

mod bundle_guard;
#[cfg(test)]
mod js_consts;
#[cfg(test)]
mod locks;
mod main_window;
#[cfg(test)]
mod repo_locks;
mod tasks;
mod util;

use std::process::ExitCode;

/// 任务函数的统一错误类型：任务内部的意外（读文件失败、子进程起不来）一律冒泡到 `main`，
/// 打印后以退出码 1 结束（JS 版这类情况是未捕获异常，同样退出码 1）。
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// 任务入口的统一签名。
type TaskFn = fn(&[String]) -> Result<ExitCode>;

struct Task {
    /// 第一个是主名；其后是别名（对应的 JS 脚本名、IR2 C.md 里的简称）。
    names: &'static [&'static str],
    run: TaskFn,
    about: &'static str,
}

const TASKS: &[Task] = &[
    Task {
        names: &["golden-diff", "golden-diff-check"],
        run: tasks::golden_diff::run,
        about:
            "金标 bless 后逐路径 diff 核对 / --audit 逐提交审计（scripts/golden-diff-check.mjs）",
    },
    Task {
        names: &["lint-attrs", "rust-lint-attrs"],
        run: tasks::lint_attrs::run,
        about: "Rust 源码 allow / 缺 reason 的 expect 守卫（scripts/rust-lint-attrs.mjs）",
    },
    Task {
        names: &["dead-pub-fns"],
        run: tasks::dead_pub_fns::run,
        about: "生产不可达 pub fn 与 Result<_, String> 棘轮（scripts/dead-pub-fns.mjs）",
    },
    Task {
        names: &["i18n-audit"],
        run: tasks::i18n_audit::run,
        about: "i18n 键对拍与引用审计，--check 门禁 / --json（scripts/i18n-audit.mjs）",
    },
    Task {
        names: &["versions", "check-versions"],
        run: tasks::versions::run,
        about:
            "版本一致：Cargo 工作区（真源）/ tauri.conf / Cargo.lock，package.json 在时对拍，--tag（scripts/check-versions.mjs）",
    },
    Task {
        names: &["installer-size", "check-installer-size"],
        run: tasks::installer_size::run,
        about: "安装包体积预算（scripts/check-installer-size.mjs）",
    },
    Task {
        names: &["ui-size", "check-ui-size"],
        run: tasks::ui_size::run,
        about: "hm-ui 两包体积门禁与棘轮，--update / --base；主窗为 TS 时跳过、--force 照量（scripts/check-ui-size.mjs）",
    },
    Task {
        names: &["build-ui", "build:ui"],
        run: tasks::build_ui::run,
        about: "hm-ui 主窗包 trunk 构建，--dev / --locked（scripts/build-ui.mjs）",
    },
    Task {
        names: &["stage-tauri", "stage-tauri-frontend", "stage:tauri"],
        run: tasks::stage_tauri::run,
        about: "装配 Tauri 前端 dist/tauri（TS 悬浮层两棵树 + hm-ui 主窗页 / 悬浮层页，CSP 与自检）（scripts/stage-tauri-frontend.mjs）",
    },
    Task {
        names: &[
            "gen-contract-fixture",
            "contract-fixture",
            "gen-rust-contract-fixture",
        ],
        run: tasks::gen_contract_fixture::run,
        about: "生成 Rust 契约饱和夹具（scripts/gen-rust-contract-fixture.mjs）",
    },
    Task {
        names: &["build-rule-fixture", "rule-fixture"],
        run: tasks::build_rule_fixture::run,
        about: "抽取规则表卡牌夹具（scripts/build-rule-fixture.mjs）",
    },
    Task {
        names: &["build-genpool", "genpool"],
        run: tasks::build_genpool::run,
        about: "生成 data/rules/genPool.json（scripts/build-genpool.mjs）",
    },
    Task {
        names: &["notices", "gen-third-party-notices"],
        run: tasks::notices::run,
        about: "生成 / --check 第三方声明（scripts/gen-third-party-notices.mjs）",
    },
    Task {
        names: &["verify-production-build", "verify-build", "verify-bundle"],
        run: tasks::verify_production_build::run,
        about: "生产构建自检：清单 / 版本 / 随包资源 / 许可 / 产物树 / 三份 CSP / hm-ui 两页（scripts/verify-production-build.mjs）",
    },
    Task {
        names: &["verify-restore"],
        run: tasks::verify_restore::run,
        about: "核对备份目录恢复所需文件（scripts/verify-restore.mjs）",
    },
    Task {
        names: &["cross-win", "cross-build-windows"],
        run: tasks::cross_win::run,
        about: "Linux 交叉编译 Windows exe（scripts/cross-build-windows.mjs）",
    },
    Task {
        names: &["build-sidecar", "sidecar"],
        run: tasks::build_sidecar::run,
        about: "构建内存侧车 HmReader（scripts/build-sidecar.mjs）",
    },
    // r15-xtask-finish：去 npm 之后才有的任务（没有对应的 JS 版）
    Task {
        names: &["min-tests", "test-floor"],
        run: tasks::min_tests::run,
        about: "cargo 测试用例数下限守卫（xtask/min-tests.json；--check / --run / --log，接替 run-tests.mjs 的 MIN_TESTS）",
    },
    Task {
        names: &["pre-push"],
        run: tasks::pre_push::run,
        about: "推送前的 Rust 门禁组合：fmt → clippy（含 hm-ui wasm32）→ lint-attrs → mod-cycles → i18n-audit → golden-diff → notices → min-tests；重型步骤经 $HM_HEAVY",
    },
    Task {
        names: &["de-npm-check", "no-npm"],
        run: tasks::de_npm_check::run,
        about: "去 npm 判据：受控 *.ts / *.mjs / package*.json / tsconfig*.json 计数与工作流里的 npm 调用（r15 期间预期为红）",
    },
    // WP-2C P0-1：模块环棘轮（没有 JS 版）
    Task {
        names: &["mod-cycles"],
        run: tasks::mod_cycles::run,
        about: "crate 内模块依赖环棘轮（xtask/mod-cycles.json，只降不升、降了也要回写）；--check 校验 / --write 按实测回写（只给编排者用）",
    },
];

fn usage() -> String {
    let mut out = String::from("用法：cargo xtask <任务> [参数…]\n\n任务：\n");
    for task in TASKS {
        let aliases = if task.names.len() > 1 {
            format!("（别名 {}）", task.names[1..].join(" / "))
        } else {
            String::new()
        };
        out.push_str(&format!("  {:<25}{}{aliases}\n", task.names[0], task.about));
    }
    out
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((name, rest)) = args.split_first() else {
        eprint!("{}", usage());
        return ExitCode::from(2);
    };
    if matches!(name.as_str(), "help" | "-h" | "--help") {
        print!("{}", usage());
        return ExitCode::SUCCESS;
    }
    let Some(task) = TASKS.iter().find(|t| t.names.contains(&name.as_str())) else {
        eprintln!("xtask：未知任务 {name}\n");
        eprint!("{}", usage());
        return ExitCode::from(2);
    };
    match (task.run)(rest) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("[xtask {}] {err}", task.names[0]);
            ExitCode::FAILURE
        }
    }
}
