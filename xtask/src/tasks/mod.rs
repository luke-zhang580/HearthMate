//! 子命令实现。每个模块导出同一个入口：
//!
//! ```text
//! pub fn run(args: &[String]) -> crate::Result<std::process::ExitCode>
//! ```
//!
//! `args` 是任务名之后的命令行参数（与 JS 版 `process.argv.slice(2)` 对应）。

// 门禁类（x0-xtask-a）
pub mod dead_pub_fns;
pub mod golden_diff;
pub mod i18n_audit;
pub mod installer_size;
pub mod lint_attrs;
pub mod ui_size;
pub mod versions;

// 生成 / 构建类（x0-xtask-b）
pub mod build_assemble_snapshot;
pub mod build_cards_snapshot;
pub mod build_genpool;
pub mod build_related_snapshot;
pub mod build_rule_fixture;
pub mod build_sidecar;
pub mod build_ui;
pub mod cross_win;
pub mod gen_contract_fixture;
pub mod notices;
pub mod stage_tauri;
pub mod verify_production_build;
pub mod verify_restore;

// 去 npm（r15-xtask-finish）：没有 JS 版的新任务
pub mod de_npm_check;
pub mod min_tests;
pub mod pre_push;

// WP-2C（r15）：业务下沉与解环的防回退，同样没有 JS 版
pub mod mod_cycles;
