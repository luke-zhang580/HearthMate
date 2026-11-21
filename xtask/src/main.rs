//! HearthMate 的 `cargo xtask`：仓库脚本的 Rust 实现，按子命令分派。
//!
//! 用法：`cargo xtask <任务> [参数…]`（别名在 `.cargo/config.toml`）；`cargo xtask help` 列出全部任务。
//! 离线生成器只在 `gen` 特性下编，用 `cargo xtask-gen <任务> [参数…]` 跑。

mod bundle_guard;
mod jscompat;
#[cfg(test)]
mod locks;
mod main_window;
#[cfg(test)]
mod repo_locks;
mod tasks;
mod util;

use std::process::ExitCode;

/// 任务函数的统一错误类型：任务内部的意外（读文件失败、子进程起不来）一律冒泡到 `main`，
/// 打印后以退出码 1 结束。
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// 任务入口的统一签名。
type TaskFn = fn(&[String]) -> Result<ExitCode>;

struct Task {
    /// 第一个是主名；其后是别名（只留仍有调用方的旧名）。
    names: &'static [&'static str],
    run: TaskFn,
    about: &'static str,
}

const TASKS: &[Task] = &[
    Task {
        names: &["golden-diff"],
        run: tasks::golden_diff::run,
        about:
            "金标 bless 后逐路径 diff 核对 / --audit 逐提交审计",
    },
    Task {
        names: &["d63-fixture"],
        run: tasks::d63_fixture::run,
        about: "D63 真实宿主高亮投影夹具校验、自检、准备与严格对拍（check-inputs / selftest / prepare / verify）",
    },
    Task {
        names: &["lint-attrs"],
        run: tasks::lint_attrs::run,
        about: "Rust 源码 allow / 缺 reason 的 expect 守卫",
    },
    Task {
        names: &["dead-pub-fns"],
        run: tasks::dead_pub_fns::run,
        about: "生产不可达 pub fn 与 Result<_, String> 棘轮",
    },
    Task {
        names: &["i18n-audit"],
        run: tasks::i18n_audit::run,
        about: "i18n 键对拍与引用审计，--check 门禁 / --json",
    },
    Task {
        names: &["versions"],
        run: tasks::versions::run,
        about:
            "版本一致：Cargo 工作区（真源）/ tauri.conf / Cargo.lock，--tag",
    },
    Task {
        names: &["installer-size"],
        run: tasks::installer_size::run,
        about: "安装包体积预算",
    },
    Task {
        names: &["ui-size"],
        run: tasks::ui_size::run,
        about: "hm-ui 两包体积门禁与棘轮，--update / --base",
    },
    Task {
        names: &["build-ui"],
        run: tasks::build_ui::run,
        about: "hm-ui 主窗包 trunk 构建，--dev / --locked",
    },
    Task {
        names: &["stage-tauri"],
        run: tasks::stage_tauri::run,
        about: "装配 Tauri 前端 dist/tauri（hm-ui 主窗页 / 悬浮层页与两个包，CSP 与自检）",
    },
    Task {
        names: &["gen-contract-fixture"],
        run: tasks::gen_contract_fixture::run,
        about: "按 hm-core 的类型化样本重写契约饱和夹具（转调夹具测试），--check 只比对",
    },
    Task {
        names: &["build-rule-fixture"],
        run: tasks::build_rule_fixture::run,
        about: "抽取规则表卡牌夹具",
    },
    Task {
        names: &["build-related-snapshot"],
        #[cfg(feature = "gen")]
        run: tasks::build_related_snapshot::run,
        #[cfg(not(feature = "gen"))]
        run: needs_gen,
        about: "从官网分页响应生成随包衍生关系快照（--pages <dir>，离线；gen 特性）",
    },
    Task {
        names: &["build-assemble-snapshot"],
        #[cfg(feature = "gen")]
        run: tasks::build_assemble_snapshot::run,
        #[cfg(not(feature = "gen"))]
        run: needs_gen,
        about: "从同 build CardDefs 抽取拼装组件及双语半卡文案（--card-defs <file> --source <url>；gen 特性）",
    },
    Task {
        names: &["build-assemble-pools"],
        #[cfg(feature = "gen")]
        run: tasks::build_assemble_pools::run,
        #[cfg(not(feature = "gen"))]
        run: needs_gen,
        about: "从 Firestone 四份 assemble-card-pools 生成随包拼装观测快照（--online 联网，或 --constructed 等四份离线文件；gen 特性）",
    },
    Task {
        names: &["build-genpool"],
        run: tasks::build_genpool::run,
        about: "生成 data/rules/genPool.json",
    },
    Task {
        names: &["build-cards-snapshot"],
        #[cfg(feature = "gen")]
        run: tasks::build_cards_snapshot::run,
        #[cfg(not(feature = "gen"))]
        run: needs_gen,
        about: "由本地 HSJSON cards.json 生成随包卡库快照 data/cards-snapshot-<locale>.json.gz（离线；gen 特性）",
    },
    Task {
        names: &["notices"],
        run: tasks::notices::run,
        about: "生成 / --check 第三方声明",
    },
    Task {
        names: &["verify-production-build", "verify-bundle"],
        run: tasks::verify_production_build::run,
        about: "生产构建自检：清单 / 版本 / 卡库快照 / 安装器 / 随包资源 / 许可 / 三份 CSP / hm-ui 两页",
    },
    Task {
        names: &["verify-restore"],
        run: tasks::verify_restore::run,
        about: "核对备份目录恢复所需文件",
    },
    Task {
        names: &["cross-win"],
        run: tasks::cross_win::run,
        about: "Linux 交叉编译 Windows exe",
    },
    Task {
        names: &["build-sidecar"],
        run: tasks::build_sidecar::run,
        about: "构建内存侧车 HmReader",
    },
    Task {
        names: &["min-tests"],
        run: tasks::min_tests::run,
        about: "cargo 测试用例数下限守卫（xtask/min-tests.json；--check / --run / --log）",
    },
    Task {
        names: &["pre-push"],
        run: tasks::pre_push::run,
        about: "推送前的 Rust 门禁组合：fmt → clippy（含 hm-ui wasm32、hm-browser）→ lint-attrs → de-npm-check → mod-cycles → dead-pub-fns → i18n-audit → golden-diff → d63-fixture → notices → min-tests → hm-browser 单测；重型步骤经 $HM_HEAVY",
    },
    Task {
        names: &["de-npm-check"],
        run: tasks::de_npm_check::run,
        about: "去 npm 判据：受控 JS / TS 文件、package*.json、tsconfig*.json 与 JS 锁文件计数，以及工作流里的 JS 工具链调用",
    },
    Task {
        names: &["mod-cycles"],
        run: tasks::mod_cycles::run,
        about: "crate 内模块依赖环棘轮（xtask/mod-cycles.json，只降不升、降了也要回写）；--check 校验 / --write 按实测回写（只给编排者用）",
    },
];

/// 离线生成器没编进来（没开 `gen` 特性）时的入口：不静默成功，提示怎么重跑。
#[cfg(not(feature = "gen"))]
fn needs_gen(_: &[String]) -> Result<ExitCode> {
    eprintln!(
        "这是离线生成器，只在 gen 特性下编：把 `cargo xtask` 换成 `cargo xtask-gen`（即 `cargo run -p xtask --features gen --`）重跑，参数不变"
    );
    Ok(ExitCode::from(2))
}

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

#[cfg(test)]
mod tests {
    use super::*;

    /// 离线生成器不开 `gen` 也列在任务表里：没编进来时（`needs_gen`）与缺参数时一样按用法错误退出，
    /// 不静默成功、不写文件、不出网（`build-assemble-pools` 要显式 `--online` 才联网）。
    #[test]
    fn generators_exit_with_usage_without_args_or_gen() {
        for name in [
            "build-cards-snapshot",
            "build-related-snapshot",
            "build-assemble-snapshot",
            "build-assemble-pools",
        ] {
            let task = TASKS.iter().find(|t| t.names.contains(&name)).expect(name);
            assert_eq!((task.run)(&[]).expect(name), ExitCode::from(2), "{name}");
        }
    }
}
