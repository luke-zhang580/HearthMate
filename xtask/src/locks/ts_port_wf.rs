//! 删 TS 后补锁（r15 tsport-c）：TS 用例在 `69dee951` 整体删除时，`ciWorkflows`（8 条）、`toolchainConfig`
//! （Q1 / IR-G2-03 / Q2）、`installerHardening`（E1-11 183 / IR2-J-16 240）这 13 条工作流 / 配置锁在 xtask 里没有
//! 落点（台账 `docs/rust/ts-test-ledger.md` §0.4，原标「待迁·xtask」）。断言按 `a559ba34` 的 TS 原文逐条移植，每条
//! 用例的文档注释写原 TS 用例名与行号；逐条去向见 `review-archive/hearthmate-2026-09-23/impl/r15/reports/tsport.md`
//! 的「tsport-c」节。
//!
//! - 只读工作流 YAML、`.github/dependabot.yml`、`tauri.conf.json`、安装器钩子 `.nsh`、README，以及（仍在时的）
//!   `package.json` / `package-lock.json`，不读 `.rs`。按文本切块（xtask 不依赖 YAML 解析器），只锁关键行。
//! - 一律按「去 npm 之后」仍成立来写：不断言 setup-node / npm 步骤；JS 脚本与 xtask 两种写法都认
//!   （`node scripts/x.mjs` ↔ `cargo xtask x`，含别名）；ci.yml / windows-verify.yml 在不在都成立。
//! - 安全 / 结构锁（E1-02 钉 SHA 与表达式经 env、E1-01 写权限与构建隔离、A3-06 overwrite、IR-G2-03 并组）按
//!   全部工作流扫描，不写死作业；TS 原文点名的作业照样锁。
//! - 原断言本身锁 npm 步骤的（Q2「npm ci --ignore-scripts」）：供应链意图在 cargo 一侧落成「解析依赖的 cargo
//!   命令一律 --locked，`cargo xtask` 别名之前先 `cargo build --locked -p xtask`」；npm 安装步骤若还在，仍须
//!   --ignore-scripts。

use std::collections::BTreeSet;

use serde_json::Value;

use super::{index_of, must, must_not, read_raw, root};
use crate::util::js_re;

const RUST_YML: &str = ".github/workflows/rust.yml";
const RELEASE_YML: &str = ".github/workflows/release.yml";
const CI_YML: &str = ".github/workflows/ci.yml";
const BENCH_YML: &str = ".github/workflows/bench.yml";

/// 金标审计的两种写法：JS 版（去 npm 时删）与 xtask 版（含别名）。
const GOLDEN_AUDIT_RUN: &str =
    r"(?:node scripts/golden-diff-check\.mjs|cargo xtask golden-diff(?:-check)?)";

/// `.github/workflows/*.yml` / `*.yaml`（相对仓库根，排序）。ci.yml / windows-verify.yml 去 npm 时可能整份删除，
/// 下限按 3 份（rust / release / bench 必在）。
fn workflow_files() -> Vec<String> {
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

/// 去掉整行注释（`^\s*#`）后的正文。
fn uncommented(text: &str) -> String {
    text.split('\n')
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 读工作流并去掉整行注释（头注释里会提到 contents: write、Electron 等历史写法）。
fn workflow(rel: &str) -> String {
    uncommented(&read_raw(rel))
}

/// 顶层键 `key:` 的块（不含键行）：其后连续的缩进行 / 空行，遇到下一个顶格行为止；没有这个键为 None。
fn top_block(text: &str, key: &str) -> Option<String> {
    let head = format!("{key}:");
    let mut lines = text.split('\n');
    lines.by_ref().find(|l| l.trim_end() == head)?;
    Some(
        lines
            .take_while(|l| l.is_empty() || l.starts_with(' '))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// 作业块（同 TS `jobBlocks`）：`jobs:` 之后按两格缩进的 `<id>:` 行切，返回（id, 块原文）。
fn job_blocks(text: &str) -> Vec<(String, String)> {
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
fn block_of<'a>(jobs: &'a [(String, String)], rel: &str, id: &str) -> &'a str {
    if let Some((_, block)) = jobs.iter().find(|(i, _)| i == id) {
        return block;
    }
    let ids: Vec<&str> = jobs.iter().map(|(i, _)| i.as_str()).collect();
    panic!("{rel} 没有作业 {id}（现有：{}）", ids.join(", "));
}

/// 步骤块（同 TS `stepBlocks`）：按六格缩进的 `- ` 行切；第 0 块是文件 / 作业头。
fn step_blocks(text: &str) -> Vec<String> {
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
fn check_run_name(id: &str, job: &str) -> String {
    js_re(r"(?m)^ {4}name:[ \t]*(.+?)[ \t]*$")
        .captures(job)
        .map_or_else(|| id.to_string(), |c| c[1].to_string())
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// 每个 `run:` 的脚本：同行的值，加上缩进比 `run` 键深的后续行（块标量 `|` 的正文）与其间空行；按出现顺序返回
/// （行号, 脚本）。行号相对传入的文本。
fn run_scripts(text: &str) -> Vec<(usize, String)> {
    let head = js_re(r"^(\s*)(-\s+)?run:[ \t]*(.*)$");
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let Some(c) = head.captures(lines[i]) else {
            i += 1;
            continue;
        };
        let key_indent = c[1].len() + c.get(2).map_or(0, |m| m.as_str().len());
        let mut script = vec![c[3].to_string()];
        let mut j = i + 1;
        while j < lines.len() && (lines[j].trim().is_empty() || indent_of(lines[j]) > key_indent) {
            script.push(lines[j].to_string());
            j += 1;
        }
        out.push((i + 1, script.join("\n")));
        i = j;
    }
    out
}

/// 脚本里真正执行的部分：去掉 shell 注释行，续行（bash `\`、PowerShell `` ` ``）接成一行。
fn script_code(script: &str) -> String {
    let code = script
        .split('\n')
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    js_re(r"[\\`][ \t]*\n").replace_all(&code, " ").into_owned()
}

/// `on:` 块里 push 触发覆盖全部分支（`branches: ['**']`）。
fn pushes_every_branch(on: &str) -> bool {
    js_re(r"(?m)^ {2}push:[ \t]*\n(?: {4}.*\n)*? {4}branches:\s*\[\s*'\*\*'\s*\]").is_match(on)
}

/// `on:` 块里有 pull_request 触发。
fn runs_on_pull_request(on: &str) -> bool {
    js_re(r"(?m)^ {2}pull_request:").is_match(on)
}

/// 授予写权限的行（`<scope>: write`，或 `write-all`）。
fn grants_write(text: &str) -> bool {
    js_re(r"(?m)^[ \t]+[a-z-]+:[ \t]*write[ \t]*$|\bwrite-all\b").is_match(text)
}

/// ciWorkflows「E1-02：工作流里每个 uses: 都钉 40 位 commit SHA，行尾注释写版本」（ciWorkflows.test.ts:20）。
/// 同 TS：全部工作流逐行扫，仓库内本地 action（`./`）不用钉；`uses:` 下限 20 处（去 npm 删掉 setup-node 后仍有 40 处上下）。
#[test]
fn e1_02_every_uses_pinned_to_commit_sha_with_version_comment() {
    let line_re = js_re(r"^\s*(?:-\s+)?uses:\s*(\S+)(.*)$");
    let pinned = js_re(r"^[\w.-]+/[\w.-]+(?:/[\w./-]+)?@[0-9a-f]{40}$");
    let note = js_re(r"^\s+#\s*\S");
    let mut seen = 0;
    for rel in workflow_files() {
        for (i, line) in read_raw(&rel).split('\n').enumerate() {
            let Some(c) = line_re.captures(line) else {
                continue;
            };
            seen += 1;
            let (action, rest) = (&c[1], &c[2]);
            if action.starts_with("./") {
                continue; // 仓库内的本地 action 不用钉
            }
            assert!(
                pinned.is_match(action),
                "{rel}:{} 没钉 commit SHA：{action}",
                i + 1
            );
            assert!(
                note.is_match(rest),
                "{rel}:{} 行尾缺版本注释（Dependabot 靠它识别版本）",
                i + 1
            );
        }
    }
    assert!(seen >= 20, "只找到 {seen} 处 uses:，解析口径可能坏了");
}

/// ciWorkflows「E1-02：dependabot 每周检查 github-actions 升级」（ciWorkflows.test.ts:48）。逐条照搬。
#[test]
fn e1_02_dependabot_checks_github_actions_weekly() {
    let text = read_raw(".github/dependabot.yml");
    must(
        &text,
        r"(?m)^version:\s*2\s*$",
        "dependabot.yml 要 version: 2",
    );
    must(
        &text,
        r"package-ecosystem:\s*github-actions",
        "dependabot 要管 github-actions（钉 SHA 之后靠它提升级 PR）",
    );
    must(&text, r"interval:\s*weekly", "github-actions 升级按周检查");
}

/// ciWorkflows「E1-01：release 拆成只读的 build 与只管发布的 publish」（ciWorkflows.test.ts:123）的子断言「tag 名经
/// env 进脚本（E1-02）：run: 块里不直接内插 github.ref_name」，按全部工作流扫：任何 `run:` 脚本都不直接内插
/// `${{ … }}`（tag / 分支名 / PR 字段可被推送方控制，内插进脚本就是注入面），一律经 `env:` 传入再用 `"$VAR"`。
/// 读原文（不去注释）：`${{ }}` 在 shell 注释里同样会被 Actions 先展开。A3-02 那三步「脚本里不直接内插表达式」也由这条覆盖。
#[test]
fn e1_02_run_scripts_take_expressions_via_env_only() {
    let expr = js_re(r"\$\{\{[^}]*\}\}");
    let mut scripts = 0;
    for rel in workflow_files() {
        for (line, script) in run_scripts(&read_raw(&rel)) {
            scripts += 1;
            if let Some(m) = expr.find(&script) {
                panic!(
                    "{rel}:{line} 的 run: 脚本直接内插了 {}——经 env: 传入再用 \"$VAR\"",
                    m.as_str()
                );
            }
        }
    }
    assert!(scripts >= 40, "只找到 {scripts} 个 run: 脚本，扫描不作数");
    must(
        &workflow(RELEASE_YML),
        r"(?m)^[ \t]+TAG: \$\{\{ github\.ref_name \}\}[ \t]*$",
        "release.yml 的 tag 名要经 env（TAG）进脚本",
    );
}

/// ciWorkflows「A3-06：每个 upload-artifact 步骤都允许覆盖同名产物（重跑失败作业不撞 409）」（ciWorkflows.test.ts:58）。
/// 同 TS 扫全部工作流；去掉注释行再看（注释里的 `overwrite: true` 不算）。下限 5 → 4：ci.yml 去 npm 后可能整份删除。
#[test]
fn a3_06_every_upload_artifact_step_overwrites() {
    let upload = js_re(r"uses:\s*actions/upload-artifact@");
    let name = js_re(r"name:\s*(.+)");
    let mut uploads = 0;
    for rel in workflow_files() {
        for block in step_blocks(&workflow(&rel)) {
            if !upload.is_match(&block) {
                continue;
            }
            uploads += 1;
            let step = name
                .captures(&block)
                .map_or_else(|| "?".to_string(), |c| c[1].to_string());
            must(
                &block,
                r"\n\s+overwrite:\s*true\b",
                &format!("{rel} 的「{step}」缺 overwrite: true"),
            );
        }
    }
    assert!(uploads >= 4, "只找到 {uploads} 个 upload-artifact 步骤");
}

/// ciWorkflows「A3-02：windows 装包不传 /D=，安装目录读安装器写的注册表，smoke / replay / 卸载同源」
/// （ciWorkflows.test.ts:71）。装包与三步取输出照搬（rust.yml）；「递归列目录带 -ErrorAction SilentlyContinue」
/// 扩到全部工作流。
#[test]
fn a3_02_windows_install_reads_install_dir_from_registry() {
    let steps = step_blocks(&read_raw(RUST_YML));
    let install = steps
        .iter()
        .find(|b| js_re(r"name:\s*Install NSIS package").is_match(b))
        .expect("rust.yml 找不到装包步骤（Install NSIS package）");
    // installMode=both：Tauri 模板无条件 MULTIUSER_INIT，/D= 被 MultiUser.nsh 的 CURRENTUSER 分支覆盖
    must_not(install, r"/D=", "装包不传 /D=");
    must(
        install,
        r"CurrentVersion\\Uninstall\\\$product",
        "安装目录读安装器写的卸载注册表项",
    );
    must(install, "InstallLocation", "安装目录取 InstallLocation");
    let dir = install
        .find(r#""dir=$dir""#)
        .expect("装包步骤要写出 dir 输出");
    let exe = install
        .find("Test-Path -LiteralPath $exe")
        .expect("装包步骤要核对 exe");
    assert!(dir < exe, "dir 要先写出：exe 核对失败时卸载步骤照样能清场");
    // 诊断用的递归列目录不能在目录不存在（或边删边列）时抛异常把步骤打挂
    let recurse = js_re(r"Get-ChildItem[^\n|]*-Recurse[^\n|]*");
    for rel in workflow_files() {
        for m in recurse.find_iter(&workflow(&rel)) {
            assert!(
                m.as_str().contains("-ErrorAction SilentlyContinue"),
                "{rel}：递归列目录要 -ErrorAction SilentlyContinue：{}",
                m.as_str()
            );
        }
    }
    for name in [
        "Smoke (installed build)",
        "Replay golden (installed build)",
        "Uninstall (silent) and verify clean",
    ] {
        let step = steps
            .iter()
            .find(|b| b.contains(&format!("name: {name}")))
            .unwrap_or_else(|| panic!("rust.yml 找不到「{name}」"));
        must(
            step,
            r"\$\{\{ steps\.install\.outputs\.(?:exe|dir) \}\}",
            &format!("{name} 要取装包步骤的输出"),
        );
        let run = step
            .find("run: |")
            .unwrap_or_else(|| panic!("「{name}」没有 run: | 脚本"));
        must_not(
            &step[run..],
            r"\$\{\{",
            &format!("{name} 的脚本里不直接内插表达式"),
        );
    }
}

/// ciWorkflows「E1-05：cfg(windows) 代码进 lint 门禁（ubuntu 交叉 clippy x86_64-pc-windows-gnu，-D warnings）」
/// （ciWorkflows.test.ts:101）。TS 按整份 rust.yml 匹配，这里收紧到跑交叉 clippy 的那个作业：目标、mingw 链接器与
/// ubuntu runner 都在同一作业里。`pre_push::ci_gates_are_covered` 只把这一行登记成「CI 专属」，不断言它存在。
#[test]
fn e1_05_cfg_windows_code_goes_through_cross_clippy_gate() {
    let gate = "run: cargo clippy --locked --target x86_64-pc-windows-gnu --workspace --all-targets --all-features -- -D warnings";
    let jobs = job_blocks(&workflow(RUST_YML));
    let (id, job) = jobs
        .iter()
        .find(|(_, job)| job.contains(gate))
        .unwrap_or_else(|| panic!("rust.yml 没有交叉 clippy 门禁：{gate}"));
    must(
        job,
        r"runs-on:\s*ubuntu-",
        &format!("rust.yml#{id}：交叉 clippy 在 ubuntu 上跑"),
    );
    must(
        job,
        r"targets:[^\n]*\bx86_64-pc-windows-gnu\b",
        &format!("rust.yml#{id}：要装 x86_64-pc-windows-gnu 目标"),
    );
    must(
        job,
        r"apt-get install[^\n]*gcc-mingw-w64-x86-64",
        &format!("rust.yml#{id}：要装 mingw-w64 链接器"),
    );
}

/// ciWorkflows「E1-01：release 拆成只读的 build 与只管发布的 publish，写权限不和构建代码同作业」
/// （ciWorkflows.test.ts:123）的通用部分，按全部工作流扫：工作流级权限只读；任何授予写权限的作业都要 `needs:`
/// 别的作业、自己不检出、不跑 npm / cargo；有这种作业的工作流（发版）里，检出一律 `persist-credentials: false`、
/// 不读写缓存；`contents: write` 全仓只出现一次，且在 release.yml 的 publish 作业。
#[test]
fn e1_01_write_permission_never_shares_a_job_with_build_code() {
    let mut contents_write: Vec<String> = Vec::new();
    for rel in workflow_files() {
        let text = workflow(&rel);
        let at = text
            .find("\njobs:\n")
            .unwrap_or_else(|| panic!("{rel} 没有顶层 jobs:"));
        let head = &text[..at];
        must(
            head,
            r"(?m)^permissions:\n {2}contents: read[ \t]*$",
            &format!("{rel}：工作流级权限要只读（contents: read）"),
        );
        assert!(!grants_write(head), "{rel}：工作流级不得授予写权限");
        let jobs = job_blocks(&text);
        let writers: Vec<&(String, String)> =
            jobs.iter().filter(|(_, job)| grants_write(job)).collect();
        for (id, job) in &writers {
            must(
                job,
                r"(?m)^ {4}needs:",
                &format!("{rel}#{id} 有写权限，要等只读的构建作业（needs:）"),
            );
            must_not(
                job,
                r"actions/checkout@|npm |cargo ",
                &format!("{rel}#{id} 有写权限，不检出、不跑构建"),
            );
            contents_write.extend(
                js_re(r"contents:\s*write")
                    .find_iter(job)
                    .map(|_| format!("{rel}#{id}")),
            );
        }
        if writers.is_empty() {
            continue;
        }
        must_not(
            &text,
            r"Swatinem/rust-cache@|actions/cache@|\bcache:\s*(?:npm|yarn|pnpm)\b",
            &format!("{rel} 有写权限作业，同一工作流里的构建不读写缓存"),
        );
        for step in step_blocks(&text)
            .iter()
            .filter(|s| s.contains("actions/checkout@"))
        {
            must(
                step,
                r"persist-credentials:\s*false",
                &format!("{rel} 有写权限作业，检出一律 persist-credentials: false"),
            );
        }
    }
    assert_eq!(
        contents_write,
        [format!("{RELEASE_YML}#publish")],
        "contents: write 只出现一次，且在 release.yml 的 publish 作业里"
    );
}

/// ciWorkflows「E1-01：release 拆成只读的 build 与只管发布的 publish，写权限不和构建代码同作业」
/// （ciWorkflows.test.ts:123）点名 build / publish 的部分，逐条照搬（`cache: npm` 那半在去 npm 后自然恒真，保留无害）。
#[test]
fn e1_01_release_splits_readonly_build_and_publish() {
    let text = workflow(RELEASE_YML);
    must(
        &text,
        r"\npermissions:\n\s+contents: read\n",
        "release.yml 工作流级只读",
    );
    let jobs = job_blocks(&text);
    let build = block_of(&jobs, RELEASE_YML, "build");
    let publish = block_of(&jobs, RELEASE_YML, "publish");
    must(build, r"contents:\s*read", "build 作业只读");
    must_not(build, r"contents:\s*write", "build 作业不拿写权限");
    must(build, r"persist-credentials:\s*false", "build 检出不留凭据");
    must_not(
        build,
        r"rust-cache|cache:\s*npm|actions/cache@",
        "build 作业不读写缓存",
    );
    must(publish, r"needs:\s*build\b", "publish 等 build");
    must(publish, r"contents:\s*write", "publish 才有写权限");
    must_not(
        publish,
        r"actions/checkout@|npm |cargo ",
        "publish 不检出、不跑构建",
    );
    must(
        publish,
        r"actions/download-artifact@",
        "publish 只取 build 的产物",
    );
    must(
        publish,
        r"sha256sum -c SHA256SUMS",
        "publish 先核对 SHA256SUMS",
    );
    must(
        publish,
        r#"gh release create "\$TAG" --draft --verify-tag"#,
        "publish 只建草稿，且核对 tag",
    );
}

/// ciWorkflows「IR2-B-01：发版前独立按全部历史重跑金标审计（不信历史检查结论），build 等它；push 审计要完整历史」
/// （ciWorkflows.test.ts:318）。审计命令认 JS（`node scripts/golden-diff-check.mjs`）与 xtask（`cargo xtask
/// golden-diff`，含别名）两种写法；TS 的「审计作业不跑 cargo / npm（只要 Node + git 历史）」随 xtask 化失效，
/// 改成「只读、不 continue-on-error」。
#[test]
fn ir2_b_01_release_reruns_full_history_golden_audit() {
    let release = workflow(RELEASE_YML);
    let jobs = job_blocks(&release);
    let audit = block_of(&jobs, RELEASE_YML, "golden-audit");
    must(
        audit,
        r"fetch-depth:\s*0\b",
        "发版审计要完整历史（fetch-depth: 0）",
    );
    must(
        audit,
        r"persist-credentials:\s*false",
        "发版审计检出不留凭据",
    );
    must(
        audit,
        &format!(r"(?m)^\s+run: {GOLDEN_AUDIT_RUN} --audit --full\s*$"),
        "发版前按全部历史重跑金标审计（--audit --full）",
    );
    must_not(
        audit,
        r"contents:\s*write|continue-on-error:\s*true",
        "审计作业只读，红了就挡",
    );
    // ci-gate 只认 tag 提交上最新一次检查，洗绿过的越界 bless 拦不住；出包必须同时等这一作业
    must(
        block_of(&jobs, RELEASE_YML, "build"),
        r"\n\s+needs:\s*\[ci-gate, golden-audit\]\n",
        "出包等 ci-gate 与 golden-audit",
    );
    let push_jobs = job_blocks(&workflow(RUST_YML));
    let push = block_of(&push_jobs, RUST_YML, "golden-audit");
    must(push, r"fetch-depth:\s*0\b", "push 审计要完整历史");
    must(
        push,
        &format!(r#"run: {GOLDEN_AUDIT_RUN} --audit --pr-base "\$PR_BASE""#),
        "push / PR 审计按 PR base 审",
    );
}

/// ciWorkflows「IR2-H-08：#[ignore] 的性能基准有工作流跑（手动 / 每周），且不进 push 门禁与发版 ci-gate」
/// （ciWorkflows.test.ts:334）的工作流部分。TS 另读 `crates/hm-data/tests/matches_volume.rs` 锁单页 200 条与三个探针，
/// 是 `.rs` 源码锁，不在本模块读取面（未移植，见 tsport.md）。标题里「不进 push 门禁与 ci-gate」TS 只锁了触发器，这里
/// 补上：别的工作流不跑这几个基准，release.yml 的 ci-gate 清单不含基准作业。
#[test]
fn ir2_h_08_ignored_benchmarks_run_off_the_gates() {
    let bench = workflow(BENCH_YML);
    must(&bench, r"\n {2}workflow_dispatch:", "基准可手动跑");
    must(&bench, r"\n {2}schedule:\n\s+- cron: ", "基准每周定时跑");
    must_not(
        &bench,
        r"\n {2}(?:push|pull_request|pull_request_target):",
        "基准不在 push / PR 上跑",
    );
    for target in [
        "-p hm-data --test matches_volume -- --ignored",
        "-p hm-golden --test power_events -- --ignored real_log_parse_benchmark",
        "-p hm-golden --test tracker_vm -- --ignored tracker_end_to_end_benchmark",
    ] {
        assert!(
            bench.contains(&format!("cargo test --locked --release {target}")),
            "bench.yml 缺基准 {target}"
        );
    }
    for rel in workflow_files() {
        if rel == BENCH_YML {
            continue;
        }
        let text = workflow(&rel);
        for probe in [
            "--test matches_volume",
            "real_log_parse_benchmark",
            "tracker_end_to_end_benchmark",
        ] {
            assert!(
                !text.contains(probe),
                "{rel} 跑了 #[ignore] 基准（{probe}）：基准只在 bench.yml 跑，不进门禁"
            );
        }
    }
    let release_jobs = job_blocks(&workflow(RELEASE_YML));
    let gate = block_of(&release_jobs, RELEASE_YML, "ci-gate");
    for (id, job) in job_blocks(&bench) {
        let name = check_run_name(&id, &job);
        assert!(
            !gate.contains(&name),
            "release.yml 的 ci-gate 清单不该含基准作业「{name}」"
        );
    }
}

/// toolchainConfig「Q1：CI 在所有分支的 push 上触发，且 push 与 PR 归并到同一 concurrency 组」
/// （toolchainConfig.test.ts:207）。TS 读 ci.yml；ci.yml 去 npm 后可能整份删除，push 门禁落在 rust.yml，于是 rust.yml
/// 必须满足、ci.yml 在就照原文锁（含 ci- 前缀的组名）。
#[test]
fn q1_ci_runs_on_every_branch_push_and_pull_request() {
    let ci_present = root().join(CI_YML).is_file();
    let mut gates = vec![RUST_YML];
    if ci_present {
        gates.push(CI_YML);
    }
    for rel in gates {
        let on = top_block(&workflow(rel), "on").unwrap_or_else(|| panic!("{rel} 没有顶层 on:"));
        assert!(
            pushes_every_branch(&on),
            "{rel}：要在所有分支的 push 上触发（branches: ['**']），feature 分支推送不能零 CI"
        );
        assert!(runs_on_pull_request(&on), "{rel}：要在 pull_request 上触发");
    }
    if ci_present {
        let ci = workflow(CI_YML);
        must(
            &ci,
            r"group:\s*ci-\$\{\{ github\.workflow \}\}-\$\{\{ github\.head_ref \|\| github\.ref_name \}\}",
            "ci.yml 的 concurrency 组用 head_ref || ref_name 兜底",
        );
        must(
            &ci,
            r"cancel-in-progress:\s*true",
            "ci.yml 同组旧运行自动取消",
        );
    }
}

/// toolchainConfig「IR-G2-03：rust.yml 的 concurrency 组同样用 github.ref_name 兜底，push 与 PR 归并」
/// （toolchainConfig.test.ts:222）。rust.yml 照原文锁；另按全部工作流扫：凡是在全部分支 push 与 PR 上都触发的，
/// 顶层 concurrency 组都要用 `head_ref || ref_name`（不是带 refs/heads/ 前缀的 github.ref）兜底、开 cancel-in-progress。
#[test]
fn ir_g2_03_push_and_pr_runs_share_one_concurrency_group() {
    let rust = workflow(RUST_YML);
    must(
        &rust,
        r"group:\s*rust-\$\{\{ github\.workflow \}\}-\$\{\{ github\.head_ref \|\| github\.ref_name \}\}",
        "rust.yml 的 concurrency 组用 head_ref || ref_name 兜底",
    );
    must(
        &rust,
        r"cancel-in-progress:\s*true",
        "rust.yml 同组旧运行自动取消",
    );
    let mut merged: BTreeSet<String> = BTreeSet::new();
    for rel in workflow_files() {
        let text = workflow(&rel);
        let Some(on) = top_block(&text, "on") else {
            continue;
        };
        if !(pushes_every_branch(&on) && runs_on_pull_request(&on)) {
            continue;
        }
        let group = top_block(&text, "concurrency")
            .unwrap_or_else(|| panic!("{rel}：push 与 PR 都触发，却没有顶层 concurrency"));
        must(
            &group,
            r"(?m)^ {2}group:[^\n]*\$\{\{ github\.head_ref \|\| github\.ref_name \}\}",
            &format!("{rel}：concurrency 组要用 head_ref || ref_name 兜底，push 与 PR 才归并"),
        );
        must(
            &group,
            r"(?m)^ {2}cancel-in-progress:\s*true\b",
            &format!("{rel}：同组旧运行要自动取消"),
        );
        merged.insert(rel);
    }
    assert!(
        merged.contains(RUST_YML),
        "按触发器没认出 rust.yml（实际：{merged:?}），扫描不作数"
    );
}

/// toolchainConfig「Q2：CI 与仓库里不再有任何 Electron 面（归档到 archive/electron-ts 之后）」
/// （toolchainConfig.test.ts:231）的 Electron 部分：工作流（去注释）里一个 electron 字样都不剩（含 electron-node 作业、
/// ELECTRON_RUN_AS_NODE、node_modules/electron）；package.json / package-lock.json 去 npm 后已删，仍在就照原文锁；
/// 仓库根没有 electron-builder / electron.vite 一类配置。
#[test]
fn q2_no_electron_surface_in_ci_or_repo() {
    for rel in workflow_files() {
        must_not(
            &workflow(&rel),
            r"(?i)electron",
            &format!("{rel}：CI 不该再有 Electron 面"),
        );
    }
    let root = root();
    if root.join("package.json").is_file() {
        let pkg: Value =
            serde_json::from_str(&read_raw("package.json")).expect("package.json 不是 JSON");
        assert!(
            pkg.get("main").is_none(),
            "package.json 不该再有 Electron 入口 main 字段"
        );
        assert!(
            pkg.get("build").is_none(),
            "package.json 不该再有 electron-builder 配置块"
        );
        for table in ["devDependencies", "dependencies"] {
            for dep in ["electron", "electron-builder"] {
                assert!(
                    pkg.get(table).and_then(|t| t.get(dep)).is_none(),
                    "{table} 仍有 {dep}"
                );
            }
        }
    }
    if root.join("package-lock.json").is_file() {
        assert!(
            !read_raw("package-lock.json").contains("\"node_modules/electron\""),
            "package-lock.json 仍会把 electron 拉回来"
        );
    }
    let stray: Vec<String> = std::fs::read_dir(&root)
        .unwrap_or_else(|err| panic!("{}：{err}", root.display()))
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.to_ascii_lowercase().starts_with("electron"))
        .collect();
    assert!(stray.is_empty(), "仓库根仍有 Electron 配置：{stray:?}");
    assert!(
        root.join("crates/hm-app/tauri.conf.json").is_file(),
        "宿主是 Tauri：crates/hm-app/tauri.conf.json 要在"
    );
}

/// toolchainConfig「Q2：CI 与仓库里不再有任何 Electron 面」（toolchainConfig.test.ts:231）的子断言「check 作业仍然
/// npm ci --ignore-scripts（省额度，也是供应链习惯）」：去 npm 后 npm 安装步骤没了，供应链意图落到 cargo 一侧——
/// 全部工作流里解析依赖的 cargo 命令（build / test / clippy / run / install / deny / llvm-cov / tauri build …）一律带
/// `--locked`；`cargo xtask` 别名不带 --locked，同一作业里要先 `cargo build --locked -p xtask`。npm 安装步骤若还在，
/// 仍须 --ignore-scripts。
#[test]
fn q2_ci_dependency_resolution_stays_locked() {
    let resolve = js_re(
        r"\bcargo\s+(?:build|test|clippy|run|check|doc|install|deny|llvm-cov|metadata|nextest|bench|fetch|tree|tauri\s+build)\b",
    );
    let npm_install = js_re(r"\bnpm\s+(?:ci|install|i)\b");
    let built = js_re(r"\bcargo build --locked (?:-p|--package) xtask\b");
    let alias = js_re(r"\bcargo xtask\b");
    let mut cargo = 0;
    for rel in workflow_files() {
        for (id, job) in job_blocks(&read_raw(&rel)) {
            let code = run_scripts(&job)
                .iter()
                .map(|(_, s)| script_code(s))
                .collect::<Vec<_>>()
                .join("\n");
            for line in code.split('\n') {
                if resolve.is_match(line) {
                    cargo += 1;
                    assert!(
                        line.contains("--locked"),
                        "{rel}#{id}：「{}」没带 --locked",
                        line.trim()
                    );
                }
                if npm_install.is_match(line) {
                    assert!(
                        line.contains("--ignore-scripts"),
                        "{rel}#{id}：「{}」没带 --ignore-scripts",
                        line.trim()
                    );
                }
            }
            if let Some(used) = alias.find(&code) {
                let first_build = built.find(&code).map(|m| m.start());
                assert!(
                    first_build.is_some_and(|b| b < used.start()),
                    "{rel}#{id}：跑 cargo xtask 之前要先 cargo build --locked -p xtask（别名不带 --locked）"
                );
            }
        }
    }
    assert!(
        cargo >= 15,
        "只找到 {cargo} 条解析依赖的 cargo 命令，扫描不作数"
    );
}

/// 作业里的每条 shell 命令（去首尾空白，跳过空行与 `#` 注释行）：单行 `run: <命令>` 取冒号后的部分；
/// 多行 `run: |` / `run: >`（含 `|-`、`>+` 等块标记）取其后缩进比 `run:` 键深的各行，遇到不比它深的非空行即止。
/// 不解析 YAML，引号包起来的单行命令按原文（带引号）给出。
fn run_commands(job: &str) -> Vec<String> {
    let key = js_re(r"^([ \t]*(?:-[ \t]+)?)run:[ \t]*(.*?)[ \t]*$");
    let block_marker = js_re(r"^[|>][+-]?$");
    let mut out = Vec::new();
    let mut block: Option<usize> = None;
    for line in job.split('\n') {
        let t = line.trim();
        if let Some(col) = block {
            if t.is_empty() {
                continue;
            }
            if line.len() - line.trim_start().len() > col {
                if !t.starts_with('#') {
                    out.push(t.to_string());
                }
                continue;
            }
            block = None;
        }
        if let Some(c) = key.captures(line) {
            let value = &c[2];
            if block_marker.is_match(value) {
                block = Some(c[1].len());
            } else if !value.is_empty() && !value.starts_with('#') {
                out.push(value.to_string());
            }
        }
    }
    out
}

/// E1-11 的判定（纯函数）：作业里有出包命令 `cargo tauri build`（单行 `run:` 或 `run: |` 块里的一行，可在 `&&` / `;`
/// 链后面）时，之后的某条命令必须是安装包体积预算；返回 None＝不是出包作业，Some(是否跑了体积预算)。
fn installer_size_after_tauri_build(job: &str) -> Option<bool> {
    let build = js_re(r"(?:^|&&|;)[ \t]*cargo tauri build(?:[ \t]|$)");
    let size = js_re(
        r"^(?:node scripts/check-installer-size\.mjs|cargo xtask (?:check-)?installer-size) target/release/bundle$",
    );
    let cmds = run_commands(job);
    let at = cmds.iter().position(|c| build.is_match(c))?;
    Some(cmds[at + 1..].iter().any(|c| size.is_match(c)))
}

/// installerHardening「E1-11：rust.yml / release.yml 出包之后都跑体积预算」（installerHardening.test.ts:183）。
/// TS 按整份文本比下标；这里按作业：全部工作流里每个跑 `cargo tauri build` 的作业，之后都要跑安装包体积预算
/// （`node scripts/check-installer-size.mjs` 或 `cargo xtask installer-size` / `check-installer-size`），rust.yml 与
/// release.yml 都得有这种作业。出包与体积命令写成单行 `run:` 或写在 `run: |` 多行块里都认（work-55 登记：原先只认
/// 单行，块里的出包命令会漏查），判定见 [`installer_size_after_tauri_build`]，正反例见下一条用例。
#[test]
fn e1_11_installer_size_budget_runs_after_every_tauri_build() {
    let mut packaging: BTreeSet<String> = BTreeSet::new();
    for rel in workflow_files() {
        for (id, job) in job_blocks(&workflow(&rel)) {
            let Some(ok) = installer_size_after_tauri_build(&job) else {
                continue;
            };
            assert!(
                ok,
                "{rel}#{id} 出包（cargo tauri build）之后没跑安装包体积预算"
            );
            packaging.insert(rel.clone());
        }
    }
    for rel in [RUST_YML, RELEASE_YML] {
        assert!(
            packaging.contains(rel),
            "{rel} 没有出包作业（实际：{packaging:?}），扫描不作数"
        );
    }
}

/// E1-11 判定的正反例：单行 / 多行块两种写法的出包命令都要认出来，体积预算须在出包之后。
#[test]
fn e1_11_detects_tauri_build_in_single_line_and_block_runs() {
    let job = |steps: &str| format!("  package:\n    runs-on: windows-2025\n    steps:\n{steps}");
    // 单行出包 + 单行体积
    let single = job(
        "      - run: cargo tauri build --bundles nsis\n      - name: Size\n        run: cargo xtask installer-size target/release/bundle\n",
    );
    assert_eq!(installer_size_after_tauri_build(&single), Some(true));
    // 出包写在 run: | 块里（前面有别的命令、`&&` 链），体积写在另一步的块里
    let block = job(concat!(
        "      - name: Build\n",
        "        shell: bash\n",
        "        run: |\n",
        "          echo building\n",
        "\n",
        "          cargo xtask build-ui && cargo tauri build --bundles nsis\n",
        "      - name: Size\n",
        "        run: |\n",
        "          # 体积预算\n",
        "          cargo xtask check-installer-size target/release/bundle\n",
    ));
    assert_eq!(installer_size_after_tauri_build(&block), Some(true));
    // 反例：块里出包、之后没有体积预算（旧口径只认单行，这种会漏查）
    let block_no_size = job(concat!(
        "      - name: Build\n",
        "        run: |-\n",
        "          cargo tauri build\n",
        "      - name: Upload\n",
        "        run: echo done\n",
    ));
    assert_eq!(
        installer_size_after_tauri_build(&block_no_size),
        Some(false)
    );
    // 反例：体积预算跑在出包之前不算
    let size_first = job(concat!(
        "      - run: cargo xtask installer-size target/release/bundle\n",
        "      - run: |\n",
        "          cargo tauri build\n",
    ));
    assert_eq!(installer_size_after_tauri_build(&size_first), Some(false));
    // 块结束后的同级键不算块里的命令；块里的注释行、别的 tauri 子命令不算出包
    let not_packaging = job(concat!(
        "      - run: |\n",
        "          # cargo tauri build\n",
        "          cargo tauri info\n",
        "        env:\n",
        "          X: cargo tauri build\n",
    ));
    assert_eq!(installer_size_after_tauri_build(&not_packaging), None);
    assert_eq!(
        run_commands(&not_packaging),
        ["cargo tauri info".to_owned()],
        "块在缩进回到 run: 键这一级时结束"
    );
}

/// installerHardening「IR2-J-16：静默卸载可经 /DELETEAPPDATA 走「删除应用程序数据」，CI 真跑一遍并断言数据目录与
/// 凭据已删」（installerHardening.test.ts:240）。逐条照搬：钩子路径从 tauri.conf.json 取，PREUNINSTALL 认开关、
/// 还原寄存器；README 写明过肩提权的限制；rust.yml 的卸载步骤带开关、种凭据、卸后断言。
#[test]
fn ir2_j_16_silent_uninstall_deleteappdata_runs_in_ci() {
    let conf: Value = serde_json::from_str(&read_raw("crates/hm-app/tauri.conf.json"))
        .expect("tauri.conf.json 不是 JSON");
    let hooks = conf
        .pointer("/bundle/windows/nsis/installerHooks")
        .and_then(Value::as_str)
        .expect("缺 bundle.windows.nsis.installerHooks");
    let nsh = read_raw(&format!("crates/hm-app/{hooks}"));
    let pre = js_re(r"!macro NSIS_HOOK_PREUNINSTALL\n([\s\S]*?)!macroend")
        .captures(&nsh)
        .map_or_else(String::new, |c| c[1].to_string());
    must(
        &pre,
        r#"\$\{GetOptions\} \$CMDLINE "/DELETEAPPDATA" \$R0"#,
        "PREUNINSTALL 要认 /DELETEAPPDATA",
    );
    must(
        &pre,
        r"\$\{IfNot\} \$\{Errors\}\n\s*StrCpy \$DeleteAppDataCheckboxState 1",
        "带 /DELETEAPPDATA 时勾上「删除应用程序数据」",
    );
    must(&pre, r"Push \$R0[\s\S]*Pop \$R0", "借用的寄存器要还原");
    must(
        &read_raw("README.md"),
        "过肩提权",
        "README 写明按机器安装 + 过肩提权卸载的限制",
    );
    let rust = read_raw(RUST_YML);
    let at = rust
        .find("name: Uninstall (silent) and verify clean")
        .expect("rust.yml 找不到卸载步骤");
    let end = index_of(&rust, "\n      - name:", at + 1).unwrap_or(rust.len());
    let step = &rust[at..end];
    must(
        step,
        r"-ArgumentList '/CURRENTUSER', '/S', '/DELETEAPPDATA'",
        "卸载步骤带 /DELETEAPPDATA",
    );
    must(step, r#"cmdkey "/generic:\$cred""#, "卸前种凭据");
    must(
        step,
        r"\$cred = 'twitchOauth\.HearthMate'",
        "种的是 Twitch 令牌凭据",
    );
    must(step, "卸载后用户数据目录仍在", "卸后断言数据目录已删");
    must(step, r"卸载后凭据 \$cred 仍在", "卸后断言凭据已删");
}
