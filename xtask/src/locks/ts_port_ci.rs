//! 删 TS 前补锁（r15 tsport-a）：`a559ba34`（prep/r15-stack 基线）之后在 `src/test/ciWorkflows.test.ts`、
//! `uiSizeBudget.test.ts`、`sharedModules.test.ts` 里新增或改动、xtask / Rust 侧又没有对应的断言，赶在 TS 用例
//! 整体删除前移到这里。每条用例的文档注释写原 TS 用例名；逐条分类见
//! `review-archive/hearthmate-2026-09-23/impl/r15/reports/tsport.md` 的「tsport-a」节。
//!
//! - **工作流锁**按文本切块（同 TS：xtask 不依赖 YAML 解析器）：作业 = `jobs:` 之后两格缩进的 `<id>:` 行起的块，
//!   步骤 = 六格缩进的 `- ` 行起的块；只锁关键行。
//! - 原按「去 npm 之后」仍成立来写；2026-10-10 r15 ci-denpm 去 npm 落地后按现状收紧：构建链只认 `cargo xtask`
//!   写法，`build-ui` 与 `stage-tauri` 写在同一步的 `&&` 链里（与 tauri.conf.json 的 before*Command 同链）
//!   也算先出 hm-ui；体积门禁步骤名只认去掉「(xtask)」后的「hm-ui size budget」；作业数是「必含这些作业」的名单，
//!   不锁总数。
//! - 读的是工作流 / TOML / JSON；只有密钥占位符一条读 `.rs` 的常量行（跨 crate 的副本，xtask 调不到生产入口）。

use std::collections::BTreeSet;

use serde_json::Value;

use super::{files_with_ext, must, must_not, read_raw, root};
use crate::util::{js_re, read_text};

const RUST_YML: &str = ".github/workflows/rust.yml";
const RELEASE_YML: &str = ".github/workflows/release.yml";
const SMOKE_RS_YML: &str = ".github/workflows/cascade-smoke-rs.yml";
/// 按 rust-toolchain.toml 装钉版工具链的本地 composite action（目录，作业里写 `uses: ./<目录>`）。
const TOOLCHAIN_ACTION: &str = ".github/actions/rust-toolchain";

/// ci-gate 必需项来自这两份工作流的全部作业（NEW-GW-01：2026-10-10 用户裁定 Rust 版真层叠冒烟转必过，
/// 连同同文件的 hm-browser 门禁一起进清单）。
const CI_GATE_WORKFLOWS: [&str; 2] = [RUST_YML, SMOKE_RS_YML];

/// `.github/workflows/*.yml` / `*.yaml`（相对仓库根，排序）。
pub(super) fn workflow_files() -> Vec<String> {
    let dir = root().join(".github/workflows");
    let mut out: Vec<String> = std::fs::read_dir(&dir)
        .unwrap_or_else(|err| panic!("{}：{err}", dir.display()))
        .map(|e| {
            e.expect("目录项")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|f| f.ends_with(".yml") || f.ends_with(".yaml"))
        .map(|f| format!(".github/workflows/{f}"))
        .collect();
    out.sort();
    assert!(out.len() >= 3, "只找到 {} 份工作流，扫描不作数", out.len());
    out
}

/// `.github/actions/<名>/action.yml`（相对仓库根，排序）：本地 composite action 的步骤跑在调用它的作业里，
/// 按全部工作流扫的安全锁要连它们一起扫。
pub(super) fn local_action_files() -> Vec<String> {
    let dir = root().join(".github/actions");
    let mut out: Vec<String> = std::fs::read_dir(&dir)
        .unwrap_or_else(|err| panic!("{}：{err}", dir.display()))
        .map(|e| {
            e.expect("目录项")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .map(|name| format!(".github/actions/{name}/action.yml"))
        .filter(|rel| root().join(rel).is_file())
        .collect();
    out.sort();
    assert!(
        !out.is_empty(),
        "{} 下没有 action.yml，扫描不作数",
        dir.display()
    );
    out
}

/// `text` 后面接上它经 `uses: ./<目录>` 引用的本地 action 正文（去掉整行注释）。
pub(super) fn with_local_actions(text: &str) -> String {
    let local = js_re(r"(?m)^[ \t]*(?:-[ \t]+)?uses:[ \t]*\./([^\s#]+?)/?[ \t]*$");
    let mut out = text.to_string();
    for c in local.captures_iter(text) {
        out.push('\n');
        out.push_str(&uncommented(&read_raw(&format!("{}/action.yml", &c[1]))));
    }
    out
}

/// 作业块（同 TS `jobBlocks`）：`jobs:` 之后按两格缩进的 `<id>:` 行切，返回（id, 块原文）。
pub(super) fn job_blocks(text: &str) -> Vec<(String, String)> {
    let at = text.find("\njobs:\n").expect("工作流没有顶层 jobs:");
    let head = js_re(r"^ {2}([A-Za-z0-9_-]+):\s*$");
    let mut jobs: Vec<(String, Vec<&str>)> = Vec::new();
    for line in text[at + "\njobs:\n".len()..].split('\n') {
        if let Some(c) = head.captures(line) {
            jobs.push((c[1].to_string(), Vec::new()));
        }
        if let Some((_, lines)) = jobs.last_mut() {
            lines.push(line);
        }
    }
    jobs.into_iter()
        .map(|(id, lines)| (id, lines.join("\n")))
        .collect()
}

/// [`job_blocks`] 结果里的某个作业块；找不到就 panic（列出现有作业）。
pub(super) fn block_of<'a>(jobs: &'a [(String, String)], rel: &str, id: &str) -> &'a str {
    if let Some((_, block)) = jobs.iter().find(|(i, _)| i == id) {
        return block;
    }
    let ids: Vec<&str> = jobs.iter().map(|(i, _)| i.as_str()).collect();
    panic!("{rel} 没有作业 {id}（现有：{}）", ids.join(", "));
}

/// 某份工作流里的某个作业块。
fn job(rel: &str, id: &str) -> String {
    block_of(&job_blocks(&read_raw(rel)), rel, id).to_string()
}

/// 步骤块（同 TS `stepBlocks`）：按六格缩进的 `- ` 行切；第 0 块是文件 / 作业头（runs-on / permissions 等）。
pub(super) fn step_blocks(text: &str) -> Vec<String> {
    let mut out: Vec<Vec<&str>> = vec![Vec::new()];
    for line in text.split('\n') {
        if line.starts_with("      - ") {
            out.push(Vec::new());
        }
        if let Some(block) = out.last_mut() {
            block.push(line);
        }
    }
    out.into_iter().map(|lines| lines.join("\n")).collect()
}

/// 作业的 check-run 名：作业级 `name:`（四格缩进），没有就是作业 id。
pub(super) fn check_run_name(id: &str, job: &str) -> String {
    js_re(r"(?m)^ {4}name:[ \t]*(.+?)[ \t]*$")
        .captures(job)
        .map_or_else(|| id.to_string(), |c| c[1].to_string())
}

/// 去掉整行注释（`^\s*#`）后的正文。
pub(super) fn uncommented(text: &str) -> String {
    text.split('\n')
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `found`（`<工作流>#<作业 id>`）必须含 `want` 列出的全部作业。
fn must_include(found: &BTreeSet<String>, want: &[(&str, &[&str])], what: &str) {
    for (rel, ids) in want {
        for id in *ids {
            let key = format!("{rel}#{id}");
            assert!(found.contains(&key), "{what}：缺 {key}（实际：{found:?}）");
        }
    }
}

/// ciWorkflows「跑 cargo 的作业都先显式装 rust-toolchain.toml 钉的工具链（windows-verify 原先靠 rustup 自动安装）」。
/// a559ba34 之后作业数 11 → 13（rust.yml 的 package：外审 C1 出包从 windows 拆出；cascade-smoke-rs.yml 的
/// hm-browser：外审 R3）。总数改成「必含」名单；windows-verify 的两个作业（侧车产物、依赖审计）与 release.yml
/// golden-audit 跑的也是 cargo / xtask，一并点名（JS 版 cascade-smoke 已整份删除）。
/// 「读 channel + 按它装」两步收在本地 action [`TOOLCHAIN_ACTION`] 里：作业在第一个跑 cargo 的步骤之前用它；action 先读
/// channel 再装，目标 / 组件原样转给安装动作，且不碰缓存（release.yml 的 build 作业也用它，E1-01）。
#[test]
fn cargo_jobs_install_pinned_toolchain_first() {
    let action_file = format!("{TOOLCHAIN_ACTION}/action.yml");
    let action = uncommented(&read_raw(&action_file));
    let channel = action
        .find("sed -n 's/^channel")
        .unwrap_or_else(|| panic!("{action_file} 没读 rust-toolchain.toml 的 channel"));
    let install = js_re(r"uses:\s*dtolnay/rust-toolchain@")
        .find(&action)
        .unwrap_or_else(|| panic!("{action_file} 没装工具链"))
        .start();
    assert!(channel < install, "{action_file}：先读 channel 再装");
    for (pat, what) in [
        (
            r"\n\s+toolchain:\s*\$\{\{ steps\.toolchain\.outputs\.channel \}\}",
            "按读出的 channel 装",
        ),
        (
            r"\n\s+targets:\s*\$\{\{ inputs\.targets \}\}",
            "目标原样转给安装动作",
        ),
        (
            r"\n\s+components:\s*\$\{\{ inputs\.components \}\}",
            "组件原样转给安装动作",
        ),
    ] {
        must(&action[install..], pat, &format!("{action_file}：{what}"));
    }
    must_not(
        &action,
        r"rust-cache|actions/cache@",
        &format!("{action_file} 不碰缓存（release.yml 的 build 作业也用它）"),
    );

    // 去 npm 后构建链只剩 `cargo xtask …` 写法，本身带 `cargo `
    let runs_cargo = js_re(r"run:[^\n]*(?-u:\b)cargo ");
    let uses_action = js_re(&format!(
        r"uses:\s*\./{}[ \t]*(?:\n|$)",
        regex::escape(TOOLCHAIN_ACTION)
    ));
    let mut found = BTreeSet::new();
    for rel in workflow_files() {
        for (id, job) in job_blocks(&read_raw(&rel)) {
            let steps = step_blocks(&job);
            let Some(first) = steps.iter().position(|b| runs_cargo.is_match(b)) else {
                continue;
            };
            match steps.iter().position(|b| uses_action.is_match(b)) {
                Some(i) => assert!(i < first, "{rel} {id}：cargo 跑在装工具链之前"),
                None => panic!(
                    "{rel} {id}：没按 rust-toolchain.toml 装工具链（用 ./{TOOLCHAIN_ACTION}）"
                ),
            }
            found.insert(format!("{rel}#{id}"));
        }
    }
    must_include(
        &found,
        &[
            (
                RUST_YML,
                &[
                    "golden-audit",
                    "linux",
                    "windows-clippy",
                    "windows",
                    "package",
                ][..],
            ),
            (RELEASE_YML, &["golden-audit", "build"][..]),
            (
                ".github/workflows/windows-verify.yml",
                &["sidecar", "deps-audit"][..],
            ),
            (".github/workflows/bench.yml", &["bench"][..]),
            (SMOKE_RS_YML, &["hm-browser", "cascade-smoke-rs"][..]),
        ],
        "跑 cargo 的作业",
    );
}

/// ciWorkflows「r13 w3-switch：先装配 dist/tauri 的作业都装 wasm32 目标与钉版 trunk，并先出 hm-ui 产物」。
/// a559ba34 之后作业数 8 → 9（rust.yml 的 package）。总数改成「必含」名单；去 npm（r15 ci-denpm）后只认
/// `cargo xtask` 写法（JS 版 cascade-smoke 已整份删除）。
/// 构建链与 tauri.conf.json 的 before*Command 同链写在一步里（`build-ui && stage-tauri && verify-bundle`）时，
/// 同一行里 build-ui 排在 stage-tauri 之前也算「装配之前先出 hm-ui」。
/// tauri.conf.json 的 beforeBuildCommand 由 `repo_locks::bundling_stages_the_frontend` 锁，这里不重复。
/// wasm32 目标经本地 action [`TOOLCHAIN_ACTION`] 的 `targets` 传入（action 原样转给安装动作，由
/// [`cargo_jobs_install_pinned_toolchain_first`] 锁）。
#[test]
fn ui_assembling_jobs_install_wasm32_and_pinned_trunk_first() {
    let trunk_toml = read_raw("crates/hm-ui/Trunk.toml");
    let pinned = js_re(r#"(?m)^trunk-version\s*=\s*">=([0-9.]+)""#)
        .captures(&trunk_toml)
        .map(|c| c[1].to_string())
        .expect("crates/hm-ui/Trunk.toml 缺 trunk-version");
    let install_trunk = format!("cargo install trunk --version {pinned} --locked");
    let needs_ui = js_re(r"run:[^\n]*(stage-tauri|cargo tauri build)");
    let action = js_re(&format!(
        r"uses:\s*\./{}[ \t]*(?:\n|$)",
        regex::escape(TOOLCHAIN_ACTION)
    ));
    let wasm = js_re(r"targets:[^\n]*wasm32-unknown-unknown");
    let build_ui = js_re(r"run:[^\n]*cargo xtask build-ui(?-u:\b)");
    let build_ui_cmd = js_re(r"cargo xtask build-ui(?-u:\b)");
    let stage_cmd = js_re(r"stage-tauri");
    let mut found = BTreeSet::new();
    for rel in workflow_files() {
        for (id, job) in job_blocks(&read_raw(&rel)) {
            let steps = step_blocks(&job);
            let Some(first) = steps.iter().position(|b| needs_ui.is_match(b)) else {
                continue;
            };
            let before = &steps[..first];
            assert!(
                before
                    .iter()
                    .any(|b| action.is_match(b) && wasm.is_match(b)),
                "{rel} {id}：装配前没装 wasm32-unknown-unknown 目标"
            );
            assert!(
                before.iter().any(|b| b.contains(&install_trunk)),
                "{rel} {id}：装配前没按 Trunk.toml 钉的 {pinned} 装 trunk"
            );
            // cargo tauri build 由 beforeBuildCommand 自己先出 hm-ui；其余装配步骤之前要先跑 build-ui——前面某一步，
            // 或同一步 run 行的 `&&` 链里排在 stage-tauri 之前
            if !steps[first].contains("cargo tauri build") {
                let chained = needs_ui.find(&steps[first]).is_some_and(|m| {
                    let line = steps[first][m.start()..]
                        .split('\n')
                        .next()
                        .unwrap_or_default();
                    matches!(
                        (build_ui_cmd.find(line), stage_cmd.find(line)),
                        (Some(b), Some(s)) if b.start() < s.start()
                    )
                });
                assert!(
                    chained || before.iter().any(|b| build_ui.is_match(b)),
                    "{rel} {id}：装配 dist/tauri 之前没跑 build-ui"
                );
            }
            found.insert(format!("{rel}#{id}"));
        }
    }
    must_include(
        &found,
        &[
            (
                RUST_YML,
                &["linux", "windows-clippy", "windows", "package"][..],
            ),
            (RELEASE_YML, &["build"][..]),
            (SMOKE_RS_YML, &["cascade-smoke-rs"][..]),
        ],
        "先装配 dist/tauri 的作业",
    );
}

/// rust.yml package 作业里「hm-ui size budget」那一步的下标（恰好一步）。
/// 并存期名字带「(xtask)」，r15 ci-denpm 删 JS 那步后改回「hm-ui size budget」，只认这个名字，且必须跑 `cargo xtask ui-size`。
fn xtask_size_gate(steps: &[String]) -> usize {
    let named = js_re(r"(?m)^ {6}- name: hm-ui size budget$");
    let xtask = js_re(r"cargo xtask ui-size(?-u:\b)");
    let hits: Vec<usize> = steps
        .iter()
        .enumerate()
        .filter(|(_, b)| named.is_match(b) && xtask.is_match(b))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "rust.yml package 作业应恰有一步跑 cargo xtask ui-size 的「hm-ui size budget」，找到 {hits:?}"
    );
    hits[0]
}

/// ciWorkflows「R12-X1：rust.yml 的 package 作业在 release 档 build:ui 之后跑 hm-ui 体积门禁（Git Bash 的 GNU gzip）」。
/// a559ba34 之后从 windows 作业搬到 package 作业（外审 C1）；改锁 xtask 版（JS 版的体积脚本与 release 档构建那两步
/// 随 r15 ci-denpm 删）。
#[test]
fn package_job_size_gate_runs_after_release_build_ui() {
    let steps = step_blocks(&job(RUST_YML, "package"));
    // release 档：`cargo xtask build-ui` 不带 `--dev`（debug 档不代表体积）
    let build_re = js_re(r"\n\s+run: cargo xtask build-ui([^\n]*)");
    let build = steps.iter().position(|b| {
        build_re
            .captures(b)
            .is_some_and(|c| !c[1].contains("--dev"))
    });
    let size = xtask_size_gate(&steps);
    let build = build.expect("package 作业没有 release 档的 cargo xtask build-ui");
    assert!(
        size > build,
        "hm-ui 体积门禁要跑在 release 档 build-ui 之后"
    );
    must(
        &steps[size],
        r"\n\s+shell: bash\n",
        "量法是 GNU gzip -9 -n：Windows runner 上走 Git Bash",
    );
}

/// ciWorkflows「R13-X7：package 作业的体积门禁带 --base <上一放行头>（推放行分支取 before，其余取与放行分支的
/// merge-base）」。a559ba34 之后从 windows 作业搬到 package 作业；体积那一步改锁 xtask 版。
#[test]
fn package_job_size_gate_compares_with_previous_release_head() {
    let steps = step_blocks(&job(RUST_YML, "package"));
    // merge-base 与 git show 基线提交里的预算文件都要完整历史
    let checkout = steps
        .iter()
        .find(|b| js_re(r"uses:\s*actions/checkout@").is_match(b))
        .expect("package 作业没有 checkout");
    must(
        checkout,
        r"(?m)^\s+fetch-depth:\s*0$",
        "package 作业要 fetch-depth: 0（--base 要历史）",
    );
    let resolve = steps
        .iter()
        .position(|b| js_re(r"\n\s+id: sizebase\n").is_match(b))
        .expect("package 作业没有 id: sizebase 的步骤");
    let size = xtask_size_gate(&steps);
    assert!(size > resolve, "先算上一放行头，再跑体积门禁");
    let r = &steps[resolve];
    must(
        r,
        r"PUSH_BEFORE: \$\{\{ github\.event\.before \}\}",
        "before 经 env 传",
    );
    must(r, r"rel=feat/rust-rewrite\n", "放行分支");
    must(
        r,
        r#"\[ "\$BRANCH" = "\$rel" \]"#,
        "只有推放行分支本身才取 before",
    );
    must(
        r,
        r#"git merge-base HEAD "refs/remotes/origin/\$rel""#,
        "其余取 merge-base",
    );
    must(r, r#"echo "base=\$base" >> "\$GITHUB_OUTPUT""#, "输出 base");
    must(
        r,
        r"::warning title=hm-ui size budget::算不出上一放行头",
        "算不出时告警",
    );
    let sz = &steps[size];
    must(
        sz,
        r"SIZE_BASE: \$\{\{ steps\.sizebase\.outputs\.base \}\}",
        "SIZE_BASE 经 env 传",
    );
    must(sz, r#"args=\(--base "\$SIZE_BASE"\)"#, "带 --base");
    must(
        sz,
        r#"cargo xtask ui-size "\$\{args\[@\]\}""#,
        "参数传给 xtask ui-size",
    );
    // 预警（含「基线无预算文件、--base 没有生效」）进注解；退出码照 xtask 的
    must(sz, r"grep -F '预警：'", "预警进注解");
    must(sz, r"::warning title=hm-ui size budget::", "注解标题");
    must(sz, r#"\n\s+exit "\$rc"\n?"#, "退出码照 xtask 的");
    // 事件字段只经 env 传，脚本里不直接内插表达式（分支名可被推送者控制）
    for b in [r, sz] {
        let at = b.find("run: |").expect("步骤没有多行 run: |");
        must_not(&b[at..], r"\$\{\{", "run 脚本里不许直接内插 ${{ … }}");
    }
    // 不在预算文件里记 releasedAt（被检的改动能顺手改掉自己的基线）
    assert!(!read_raw("crates/hm-ui/size-budget.json").contains("releasedAt"));
}

/// ciWorkflows「E1-04：发版先断言 tag 指向的提交上 ci.yml / rust.yml / cascade-smoke-rs.yml 全部作业已绿，清单与作业名同步」。
/// a559ba34 之后：清单加 cascade-smoke-rs.yml 两个作业（NEW-GW-01），两个 check-run 名写死，必需作业不许
/// continue-on-error、名字不带 optional。清单现在是 `CI_GATE_WORKFLOWS` 两份工作流的全部作业。
#[test]
fn release_ci_gate_lists_every_gate_workflow_job() {
    let release = read_raw(RELEASE_YML);
    let jobs = job_blocks(&release);
    let gate = block_of(&jobs, RELEASE_YML, "ci-gate");
    must(gate, r"checks:\s*read", "ci-gate 要 checks: read");
    must(
        gate,
        r#"gh api --paginate "repos/\$GH_REPO/commits/\$sha/check-runs"#,
        "ci-gate 按 tag 指向的提交查 check-runs",
    );
    must_not(
        gate,
        r"actions/checkout@|cargo ",
        "ci-gate 只读 API，不跑门禁",
    );
    must(
        block_of(&jobs, RELEASE_YML, "build"),
        r"\n\s+needs:\s*\[ci-gate, golden-audit\]\n",
        "CI 不绿就不开 windows 出包",
    );
    // 必需项清单 = CI_GATE_WORKFLOWS 全部作业的 check-run 名
    let open = "done <<'EOF'\n";
    let start = gate.find(open).expect("找不到必需项清单") + open.len();
    let mut required = Vec::new();
    let mut closed = false;
    for line in gate[start..].split('\n') {
        let t = line.trim();
        if t == "EOF" {
            closed = true;
            break;
        }
        if !t.is_empty() {
            required.push(t.to_string());
        }
    }
    assert!(closed, "必需项清单没有 EOF 收尾");
    required.sort();
    let mut expected = Vec::new();
    for rel in CI_GATE_WORKFLOWS {
        for (id, job) in job_blocks(&read_raw(rel)) {
            expected.push(check_run_name(&id, &job));
        }
    }
    expected.sort();
    assert_eq!(
        required, expected,
        "作业改名 / 增删后要同步 release.yml 的 ci-gate 清单"
    );
    // 两个冒烟相关的 check-run 名写死：改名要同步 GitHub 分支保护的必需检查
    for name in [
        "cascade smoke (hm-browser)",
        "hm-browser (fmt + clippy + test)",
    ] {
        assert!(
            required.iter().any(|r| r == name),
            "清单缺「{name}」：{required:?}"
        );
    }
    // 必需作业不许作业级 continue-on-error；cascade-smoke-rs.yml 连步骤级也不许（转必过前三步各自
    // continue-on-error，断言红了不拦）。rust.yml linux 作业覆盖率那一步是有意的步骤级例外
    for rel in CI_GATE_WORKFLOWS {
        for (id, job) in job_blocks(&read_raw(rel)) {
            let live = uncommented(&job);
            let pat = if rel == SMOKE_RS_YML {
                r"continue-on-error"
            } else {
                r"(?m)^ {4}continue-on-error:"
            };
            must_not(
                &live,
                pat,
                &format!("{rel} {id}：必需作业不许 continue-on-error"),
            );
            must_not(
                &live,
                r"(?m)^ {4}name:.*(?-u:\b)optional(?-u:\b)",
                &format!("{rel} {id}：必需作业名不该带 optional"),
            );
        }
    }
}

/// 文档提交也必须有补验入口，每个必需作业的检出都绑定 GitHub 记检查结果的提交；候选身份脚本的回归用例本身也在
/// 必需检查里。
#[test]
fn candidate_validation_reaches_all_required_gates_and_checks_checkout_identity() {
    for rel in CI_GATE_WORKFLOWS {
        let workflow = read_raw(rel);
        let on = workflow.split("\npermissions:").next().unwrap();
        must(on, r"(?m)^  workflow_dispatch:", "保留手动候选验证入口");
        must(on, r"(?m)^      candidate_sha:", "手动入口要求显式候选 SHA");
        must(
            on,
            r"(?m)^    tags: \['candidate/\*\*'\]$",
            "标签入口不受路径过滤影响",
        );
        for (id, job) in job_blocks(&workflow) {
            let steps = step_blocks(&job);
            let checkout = steps
                .iter()
                .position(|s| s.contains("uses: actions/checkout@"))
                .unwrap_or_else(|| panic!("{rel} {id} 缺检出"));
            let guard = steps
                .iter()
                .position(|s| s.contains("run: bash scripts/check-candidate.sh"))
                .unwrap_or_else(|| panic!("{rel} {id} 缺候选身份检查"));
            assert_eq!(guard, checkout + 1, "{rel} {id} 必须在检出后立即核验 SHA");
        }
    }
    // 候选身份脚本自己的回归用例也要是必需检查：脚本坏了，上面每个作业的身份核验都不作数
    let regression = "run: bash scripts/check-candidate.Tests.sh\n";
    assert!(
        CI_GATE_WORKFLOWS
            .iter()
            .any(|rel| uncommented(&read_raw(rel)).contains(regression)),
        "ci-gate 必需的工作流里没有跑 scripts/check-candidate.Tests.sh"
    );
    let audit = read_raw(".github/workflows/windows-verify.yml");
    must(
        &audit,
        r"tags: \['v\*', 'candidate/\*\*'\]",
        "候选也执行依赖审计",
    );
    must(
        &audit,
        r"branches: \['feat/rust-rewrite', 'master'\]",
        "合入默认分支后继续审计",
    );
    let release = read_raw(RELEASE_YML);
    must_not(
        release.split("\npermissions:").next().unwrap(),
        r"tags:.*candidate",
        "候选标签不能发布",
    );
}

/// ciWorkflows「NEW-GW-01：Rust 版真层叠冒烟必过——钉 Chrome for Testing（sha256 校验），红了照样出摘要与 artifact」。
#[test]
fn rust_cascade_smoke_pins_chrome_for_testing() {
    let job = job(SMOKE_RS_YML, "cascade-smoke-rs");
    must(
        &job,
        r"(?m)^ {4}name: cascade smoke \(hm-browser\)$",
        "check-run 名与 ci-gate 清单一致",
    );
    let steps = step_blocks(&job);
    let find = |name: &str| -> usize {
        let head = format!("- name: {name}\n");
        steps
            .iter()
            .position(|b| b.contains(&head))
            .unwrap_or_else(|| panic!("找不到步骤「{name}」"))
    };
    // 钉版 CfT：版本、地址、sha256 写死，地址里的版本与 CFT_VERSION 一致；先 sha256sum -c 再解包，再设 HM_CHROMIUM
    let cft_at = find("Install Chrome for Testing (pinned, sha256-verified)");
    let cft = &steps[cft_at];
    let version = js_re(r"\n\s+CFT_VERSION: ([0-9]+\.[0-9]+\.[0-9]+\.[0-9]+)\n")
        .captures(cft)
        .map(|c| c[1].to_string())
        .expect("缺 CFT_VERSION");
    assert!(
        cft.contains(&format!(
            "CFT_URL: https://storage.googleapis.com/chrome-for-testing-public/{version}/linux64/chrome-linux64.zip\n"
        )),
        "CFT_URL 要是 CfT 官方 linux64 包，且与 CFT_VERSION 同版本"
    );
    must(cft, r"\n\s+CFT_SHA256: [0-9a-f]{64}\n", "钉 sha256");
    let verify = cft.find("sha256sum -c");
    let unzip = cft.find("unzip ");
    let env = cft.find("HM_CHROMIUM=$chrome");
    assert!(
        matches!((verify, unzip, env), (Some(v), Some(u), Some(e)) if v > 0 && u > v && e > u),
        "先校验 sha256，再解包，再设 HM_CHROMIUM"
    );
    assert!(
        cft.contains(">> \"$GITHUB_STEP_SUMMARY\""),
        "Chrome 版本写进作业摘要"
    );
    // 不再用 runner 镜像自带的 Google Chrome stable（版本随镜像漂移）
    must_not(
        &job,
        r"google-chrome|dl\.google\.com/linux",
        "不用镜像自带的 Chrome",
    );
    // 字体与运行库在 CfT 之前装；整套都在冒烟之前
    let libs = find("Install fonts and Chrome runtime libs");
    assert!(steps[libs].contains("fonts-wqy-zenhei"), "装中文字体");
    assert!(steps[libs].contains("libnss3"), "装 Chrome 运行库");
    let run = find("Run cascade smoke (hm-browser)");
    assert!(libs < cft_at && cft_at < run, "运行库 → CfT → 冒烟");
    // schema 导出红时冒烟照跑（其余各条照出结果），但作业照红（不设 continue-on-error，见上一用例）
    must(
        &steps[run],
        r"\n\s+if: \$\{\{ success\(\) \|\| \(!cancelled\(\) && steps\.schema\.outcome == 'failure'\) \}\}\n",
        "schema 导出红时冒烟照跑",
    );
    // 红了照样出摘要、传 summary.json
    must(
        &steps[find("Summarize cascade smoke (job summary + annotations)")],
        r"\n\s+if: \$\{\{ always\(\)",
        "红了照样出摘要",
    );
    must(
        &steps[find("Upload smoke output (summary.json)")],
        r"\n\s+if: always\(\)\n",
        "红了照样传 summary.json",
    );
}

/// uiSizeBudget「R12-X1：仓库里的预算文件合法；两包 / 量法 / 阈值口径；写回格式与提交的字节一致」里 a559ba34 之后
/// 改的一句：预警按余量——余量 < warnRatio × 该包 margin，warnRatio 0.9 → 0.5（棘轮把上限定在实测 + margin，
/// 按到上限的百分比预警会常驻）。判定本身由 `ui_size.rs` 的 `vectors_evaluate_and_lower` 对拍跨语言向量。
#[test]
fn ui_size_budget_warns_below_half_margin() {
    let budget: Value = serde_json::from_str(&read_raw("crates/hm-ui/size-budget.json"))
        .expect("crates/hm-ui/size-budget.json 不是合法 JSON");
    assert_eq!(
        budget.get("warnRatio").and_then(Value::as_f64),
        Some(0.5),
        "余量不足 margin 一半才预警"
    );
}

/// sharedModules「IR-G3-02：密钥占位符 TS ↔ Rust 同值，安装目录形状校验拒 UNC / 设备路径 / 盘符相对路径」的占位符
/// 一半。TS 一侧（`src/shared/settingsMeta.ts`）随删，渲染层改锚 hm-ui：hm-ui 自抄的副本与宿主
/// `hm-domain` 的 `SECRET_PLACEHOLDER` 必须同值（不一致时渲染层回写的占位值会被宿主当成新密码存下，丢真密钥）。
/// hm-ui 侧的副本份数也锁住（审阅 work-fe：只数宿主时 hm-ui 两份一处都匹配不到也能过，同值比较形同虚设）：
/// 现剩 `pages/settings/actions.rs` 一份；`pages/status_page/model.rs` 已改引 hm-contract `settings_guard` 的定义，
/// 那份同样进同值比较。再有副本改引共享定义时同步下调 `HM_UI_COPIES`；hm-ui 与 hm-domain 都不再自留定义后，
/// 改锁「三个 crate 里只有 hm-contract 一处定义」。
#[test]
fn secret_placeholder_same_in_host_and_hm_ui() {
    const HM_UI_COPIES: usize = 1;
    let expected = "\u{2022}".repeat(6);
    let def = js_re(r#"(?m)^\s*(pub(\([a-z]+\))? )?const SECRET_PLACEHOLDER: &str = "([^"]*)";"#);
    let mut host = 0;
    let mut ui = 0;
    for dir in [
        "crates/hm-domain/src",
        "crates/hm-contract/src",
        "crates/hm-ui/src",
    ] {
        for path in files_with_ext(dir, "rs") {
            let src = read_text(&path).unwrap_or_else(|err| panic!("{}：{err}", path.display()));
            for c in def.captures_iter(&src) {
                assert_eq!(
                    &c[3],
                    expected,
                    "{} 的 SECRET_PLACEHOLDER 与宿主不同值",
                    path.display()
                );
                match dir {
                    "crates/hm-domain/src" => host += 1,
                    "crates/hm-ui/src" => ui += 1,
                    _ => {}
                }
            }
        }
    }
    assert_eq!(host, 1, "hm-domain 应恰有一处 SECRET_PLACEHOLDER 定义");
    assert!(
        ui >= 1,
        "hm-ui 一处 SECRET_PLACEHOLDER 副本都没匹配到，同值比较没有对象"
    );
    assert_eq!(
        ui, HM_UI_COPIES,
        "hm-ui 的 SECRET_PLACEHOLDER 副本份数变了：增删副本时同步改 HM_UI_COPIES"
    );
}

/// 冒烟要编的工作区内 crate：从 `roots`（`crates/<名>`）出发，沿各自 Cargo.toml 里的本仓库依赖递归——
/// `path = "../<名>"`，以及 `<名>.workspace = true` / `{ workspace = true, … }` 指向根 `[workspace.dependencies]` 里
/// `path = "crates/<名>"` 的条目；不分 `[dependencies]` / `[dev-dependencies]` / `[build-dependencies]` / 平台专属段
/// （冒烟跑的是 hm-app 的 cargo test，dev 依赖也编）。整行注释先去掉。返回 crate 目录名（含 roots 本身）。
fn workspace_path_deps(roots: &[&str]) -> BTreeSet<String> {
    let root_manifest = uncommented(&read_raw("Cargo.toml"));
    let ws_paths: Vec<(String, String)> =
        js_re(r#"(?m)^[ \t]*([A-Za-z0-9_-]+)[ \t]*=[ \t]*\{[^}\n]*path[ \t]*=[ \t]*"crates/([A-Za-z0-9_-]+)""#)
            .captures_iter(&root_manifest)
            .map(|c| (c[1].to_string(), c[2].to_string()))
            .collect();
    assert!(
        ws_paths.iter().any(|(name, _)| name == "hm-contract"),
        "根 Cargo.toml 的 [workspace.dependencies] 里没解析到 hm-contract 的 path 条目，口径可能坏了：{ws_paths:?}"
    );
    let by_path = js_re(r#"path[ \t]*=[ \t]*"\.\./([A-Za-z0-9_-]+)""#);
    let by_workspace = js_re(
        r"(?m)^[ \t]*([A-Za-z0-9_-]+)(?:\.workspace[ \t]*=[ \t]*true|[ \t]*=[ \t]*\{[^}\n]*workspace[ \t]*=[ \t]*true)",
    );
    let mut seen = BTreeSet::new();
    let mut todo: Vec<String> = roots.iter().map(|r| (*r).to_string()).collect();
    while let Some(krate) = todo.pop() {
        if !seen.insert(krate.clone()) {
            continue;
        }
        let manifest = uncommented(&read_raw(&format!("crates/{krate}/Cargo.toml")));
        todo.extend(by_path.captures_iter(&manifest).map(|c| c[1].to_string()));
        for c in by_workspace.captures_iter(&manifest) {
            if let Some((_, dir)) = ws_paths.iter().find(|(name, _)| *name == c[1]) {
                todo.push(dir.clone());
            }
        }
    }
    seen
}

/// 工作流 `on:` 下各事件的 `paths:` 清单（事件名, 路径集合）；整行注释跳过，引号去掉。
fn trigger_path_lists(text: &str) -> Vec<(String, BTreeSet<String>)> {
    let event_re = js_re(r"^ {2}([A-Za-z_]+):");
    let item_re = js_re(r##"^ {6}-[ \t]+['"]?([^'"#]+?)['"]?[ \t]*$"##);
    let mut out: Vec<(String, BTreeSet<String>)> = Vec::new();
    let (mut in_on, mut collecting) = (false, false);
    let mut event = String::new();
    for line in text.split('\n') {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if !line.starts_with(' ') {
            in_on = line.starts_with("on:");
            collecting = false;
            continue;
        }
        if !in_on {
            continue;
        }
        if let Some(c) = event_re.captures(line) {
            event = c[1].to_string();
            collecting = false;
            continue;
        }
        if line.trim_end() == "    paths:" {
            out.push((event.clone(), BTreeSet::new()));
            collecting = true;
            continue;
        }
        if collecting {
            if let (Some(c), Some((_, set))) = (item_re.captures(line), out.last_mut()) {
                set.insert(c[1].to_string());
                continue;
            }
            collecting = false;
        }
    }
    out
}

/// work-55 登记（r15d d-ci）：cascade-smoke-rs.yml 按路径触发，push 与 pull_request 两份 `paths:` 都要覆盖冒烟的全部
/// 构建输入，否则只改这些文件的提交上冒烟根本不跑（设置页 schema 的真源下沉 hm-domain 后，只改 hm-domain 曾漏触发）：
/// - 冒烟编的三个 crate——hm-app（导设置页 schema）、hm-ui（前端）、hm-browser（驱动）——及其在本仓库里的全部依赖，
///   按各自 Cargo.toml 推导（[`workspace_path_deps`]），每个都要有 `crates/<名>/**` 一行；
/// - 根工作区的 `Cargo.toml` / `Cargo.lock`（依赖版本、features、profile）、构建链 `xtask/**` 与 `cargo xtask` 别名所在的
///   `.cargo/config.toml`、钉版工具链、两个作业装工具链用的本地 action（`.github/actions/**`）与本文件。
///
/// 按字面逐行比（`crates/**` 这类更宽的通配也要求逐个写出，读的人一眼看得到哪些 crate 会触发）。
/// `ci_gates_are_covered`（pre_push.rs）只管 cargo 命令与本地 pre-push 对得上，不看触发路径，所以锁放这里。
#[test]
fn smoke_rs_paths_cover_build_inputs() {
    let lists = trigger_path_lists(&read_raw(SMOKE_RS_YML));
    let events: Vec<&str> = lists.iter().map(|(e, _)| e.as_str()).collect();
    assert_eq!(
        events,
        ["push", "pull_request"],
        "{SMOKE_RS_YML} 应恰有 push 与 pull_request 两份 paths（解析口径坏了也会到这里）"
    );
    let crates = workspace_path_deps(&["hm-app", "hm-ui", "hm-browser"]);
    for must_have in ["hm-domain", "hm-core", "hm-data", "hm-contract"] {
        assert!(
            crates.contains(must_have),
            "从 Cargo.toml 推导的依赖里没有 {must_have}，解析口径可能坏了：{crates:?}"
        );
    }
    let mut want: BTreeSet<String> = crates.iter().map(|c| format!("crates/{c}/**")).collect();
    for f in [
        "Cargo.toml",
        "Cargo.lock",
        "xtask/**",
        ".cargo/config.toml",
        "rust-toolchain.toml",
        ".github/actions/**",
        SMOKE_RS_YML,
    ] {
        want.insert(f.to_string());
    }
    for (event, paths) in &lists {
        let missing: Vec<&String> = want.iter().filter(|w| !paths.contains(*w)).collect();
        assert!(
            missing.is_empty(),
            "{SMOKE_RS_YML} 的 {event} paths 缺 {missing:?}（冒烟的构建输入；只改它们的提交上冒烟不触发）"
        );
    }
    assert_eq!(
        lists[0].1, lists[1].1,
        "push 与 pull_request 的 paths 要一致"
    );
}

/// work-55 登记（r15d d-ci）：任何工作流的非注释行都不许出现 `HM_SMOKE_ONLY`——它让 hm-browser 冒烟只跑指定场景，
/// summary 只剩几条，顶不了整套门禁。hm-browser 自己在 CI 下（`CI` / `GITHUB_ACTIONS` 非空）遇到它也直接报错退出，
/// summarize 另核条目与清单逐 id 对上；这里在工作流文本上先拦一道。
#[test]
fn workflows_never_set_hm_smoke_only() {
    let files = workflow_files();
    assert!(
        files.iter().any(|f| f == SMOKE_RS_YML),
        "扫描面里没有 {SMOKE_RS_YML}：{files:?}"
    );
    for rel in files {
        for (n, line) in uncommented(&read_raw(&rel)).split('\n').enumerate() {
            assert!(
                !line.contains("HM_SMOKE_ONLY"),
                "{rel}：工作流不许设 HM_SMOKE_ONLY（只跑指定场景，顶不了整套冒烟门禁）——第 {} 个非注释行「{}」",
                n + 1,
                line.trim()
            );
        }
    }
}
