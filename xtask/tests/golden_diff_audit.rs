//! `cargo xtask golden-diff --audit` 端到端集成测试：在临时 `git init` 仓库中直接调用
//! 编译出的 `xtask` 二进制，完整覆盖原 `goldenDiffCheck` 端到端矩阵：
//! - `IR-G-01`：`raw` 放行修改可比对 JSON 的禁令仅在 `IR-G-01:raw-strict-since` 引入之后生效；
//! - `IR2-B-08`：数组逐下标求差与空路径语法报错仅在 `IR2-B-08:diff-strict-since` 引入之后生效；
//! - `A3-01`：跨多轮 bless 逐提交核对各自 `BLESS.allow`、缺清单 / 删清单 / 脏工作区失败、合并提交继承与冲突解决审计；
//! - `IR-G2-02` / `IR2-B-01`：`push` 审计全历史（不按 `--push-before` 截断）、跨分支合并越界提交、旧基线分支晚提交走严格口径、`AUDIT.waive` 豁免与错行拦截；
//! - `r13-xtask ⑤`：`reordered:` 审计模式只放行纯重排、拒绝带内容改动的重排。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const ALLOW: &str = "fixtures/golden/BLESS.allow";
const WAIVE: &str = "fixtures/golden/AUDIT.waive";
const MARKER_SCRIPT: &str = "scripts/golden-diff-check.mjs";
const RAW_MARKER: &str = "IR-G-01:raw-strict-since";
const DIFF_MARKER: &str = "IR2-B-08:diff-strict-since";
const VM_A: &str = "fixtures/golden/power/case-a/vm.json";
const RECORDS_A: &str = "fixtures/golden/power/case-a/records.json";
const EVENTS_A: &str = "fixtures/golden/power/case-a/events.jsonl";
const VM_B: &str = "fixtures/golden/power/case-b/vm.json";

const GIT_LOCATION_ENV: [&str; 8] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
];

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

/// 独立临时 git 仓库：内含最小 `Cargo.toml` 与 `xtask/Cargo.toml`，确保子进程 `xtask` 的
/// `util::repo_root()` 按 `current_dir` 解析到本临时仓库而非宿主仓库；离开作用域自动清理。
struct TempRepo {
    root: PathBuf,
}

struct CmdOut {
    ok: bool,
    stdout: String,
    stderr: String,
}

impl TempRepo {
    fn new(label: &str) -> Self {
        let base = std::env::temp_dir()
            .canonicalize()
            .expect("解析系统临时目录");
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("系统时间有效")
            .as_nanos();
        let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let root = base.join(format!(
            "hm-gd-e2e-{label}-{}-{seq}-{nanos:x}",
            std::process::id()
        ));
        fs::create_dir_all(root.join("xtask")).expect("创建临时仓库目录");
        // 满足 xtask util::is_repo_root 判据（Cargo.toml + xtask/Cargo.toml）
        fs::write(root.join("Cargo.toml"), "[workspace]\n").expect("写根 Cargo.toml");
        fs::write(
            root.join("xtask/Cargo.toml"),
            "[package]\nname = \"dummy\"\n",
        )
        .expect("写 xtask/Cargo.toml");
        let repo = Self { root };
        repo.git(&["init", "--initial-branch=master"]);
        repo.git(&["config", "user.name", "Golden E2E"]);
        repo.git(&["config", "user.email", "golden-e2e@example.invalid"]);
        repo.git(&["config", "commit.gpgsign", "false"]);
        repo.git(&["add", "Cargo.toml", "xtask/Cargo.toml"]);
        repo.git_dated(&["commit", "-m", "init"], 1_700_000_000);
        repo
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("创建父目录");
        }
        fs::write(path, content).expect("写测试文件");
    }

    fn remove(&self, rel: &str) {
        fs::remove_file(self.root.join(rel)).expect("删除测试文件");
    }

    fn git_cmd(&self, args: &[&str], epoch: Option<u64>) -> Command {
        let mut cmd = Command::new("git");
        cmd.args(args).current_dir(&self.root);
        for key in GIT_LOCATION_ENV {
            cmd.env_remove(key);
        }
        if let Some(ts) = epoch {
            let stamp = format!("{ts} +0000");
            cmd.env("GIT_AUTHOR_DATE", &stamp);
            cmd.env("GIT_COMMITTER_DATE", &stamp);
        }
        cmd
    }

    fn git(&self, args: &[&str]) -> String {
        self.git_with_epoch(args, None)
    }

    fn git_dated(&self, args: &[&str], epoch: u64) -> String {
        self.git_with_epoch(args, Some(epoch))
    }

    fn git_with_epoch(&self, args: &[&str], epoch: Option<u64>) -> String {
        let out = self
            .git_cmd(args, epoch)
            .output()
            .expect("执行 git 子进程失败");
        assert!(
            out.status.success(),
            "git {args:?} 失败：\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn commit_all(&self, msg: &str, epoch: u64) -> String {
        self.git(&["add", "-A"]);
        self.git_dated(&["commit", "-m", msg], epoch);
        self.git(&["rev-parse", "HEAD"])
    }

    fn run_golden_diff(&self, extra_args: &[&str]) -> CmdOut {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_xtask"));
        cmd.arg("golden-diff")
            .args(extra_args)
            .current_dir(&self.root)
            .env_remove("CARGO_MANIFEST_DIR");
        for key in GIT_LOCATION_ENV {
            cmd.env_remove(key);
        }
        let out = cmd.output().expect("执行 xtask golden-diff 失败");
        CmdOut {
            ok: out.status.success(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    fn path(&self) -> &Path {
        &self.root
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// 初始化携带严格分界标记与 `case-a` 初始基线的临时仓。
fn setup_strict_repo(label: &str) -> TempRepo {
    let repo = TempRepo::new(label);
    repo.write(
        MARKER_SCRIPT,
        &format!("// {RAW_MARKER}\n// {DIFF_MARKER}\n"),
    );
    repo.write(ALLOW, "raw power/case-a/**\n");
    repo.write(VM_A, r#"{"a":1,"items":[1,2]}"#);
    repo.write(RECORDS_A, r#"{"result":"win"}"#);
    repo.commit_all("introduce strict markers and case-a", 1_700_000_100);
    repo
}

/// IR-G-01：raw 不放行「修改」过的 vm.json / records.json 仅在 `IR-G-01:raw-strict-since` 引入后生效；
/// 在标记之前用 raw 改 vm.json / records.json 保持通过，标记之后必须拦截（而 events.jsonl 与新增 case 仍可 raw 放行）。
#[test]
fn raw_strict_only_applies_after_marker_commit() {
    let repo = TempRepo::new("raw-strict");
    repo.write(ALLOW, "raw power/case-a/**\n");
    repo.write(VM_A, r#"{"v":1}"#);
    repo.write(RECORDS_A, r#"{"r":1}"#);
    repo.commit_all("seed case-a", 1_700_000_100);

    // 标记引入前：raw 可以放行修改过的 vm.json 与 records.json（旧口径）
    repo.write(ALLOW, "# legacy\nraw power/case-a/**\n");
    repo.write(VM_A, r#"{"v":2}"#);
    repo.write(RECORDS_A, r#"{"r":2}"#);
    repo.commit_all("legacy raw modify", 1_700_000_200);

    // 引入 IR-G-01 分界标记
    repo.write(MARKER_SCRIPT, &format!("// {RAW_MARKER}\n"));
    repo.commit_all("introduce IR-G-01 raw strict", 1_700_000_300);

    // 标记引入后：raw 可以继续放行 events.jsonl 与新增 case-b
    repo.write(
        ALLOW,
        "raw power/case-a/events.jsonl\nraw power/case-b/**\n",
    );
    repo.write(EVENTS_A, "{\"t\":1}\n");
    repo.write(VM_B, r#"{"v":1}"#);
    repo.commit_all("raw allows non-comparable and added case", 1_700_000_400);

    let pass = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(pass.ok, "stdout={}\nstderr={}", pass.stdout, pass.stderr);

    // 标记引入后：raw 不再放行修改过的 records.json / vm.json
    repo.write(ALLOW, "raw power/case-a/**\n");
    repo.write(RECORDS_A, r#"{"r":3}"#);
    repo.commit_all("strict rejects raw on modified records", 1_700_000_500);

    let fail = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(!fail.ok, "严格口径下 raw 修改 records.json 应失败");
    assert!(
        fail.stdout.contains("没有 power 的规则"),
        "应提示 power 缺少路径规则：{}",
        fail.stdout
    );
}

/// IR2-B-08：数组长度变化逐下标求差与空路径语法报错仅在 `IR2-B-08:diff-strict-since` 之后生效。
#[test]
fn diff_strict_elementwise_and_empty_path_only_apply_after_marker_commit() {
    const CLOUD_LIST: &str = "fixtures/golden/cloud/list.json";

    let repo = TempRepo::new("diff-strict");
    repo.write(ALLOW, "raw power/case-a/**\nraw cloud/**\n");
    repo.write(VM_A, r#"{"items":[1,2]}"#);
    repo.write(CLOUD_LIST, r#"[1,2]"#);
    repo.commit_all("seed", 1_700_000_100);

    // 标记引入前：旧口径允许空路径 `cloud changed:` 放行根数组长度变化，且 `changed:items` 掩盖数组内改动
    repo.write(ALLOW, "cloud changed:\nchanged:items\n");
    repo.write(CLOUD_LIST, r#"[1,2,3]"#);
    repo.write(VM_A, r#"{"items":[9,2,3]}"#);
    repo.commit_all("legacy empty path and array length", 1_700_000_200);

    // 引入 IR2-B-08 分界标记
    repo.write(
        MARKER_SCRIPT,
        &format!("// {RAW_MARKER}\n// {DIFF_MARKER}\n"),
    );
    repo.commit_all("introduce IR2-B-08 diff strict", 1_700_000_300);

    // 标记引入后：按逐下标放行新增元素通过
    repo.write(ALLOW, "added:items[*]\n");
    repo.write(VM_A, r#"{"items":[9,2,3,4]}"#);
    repo.commit_all("strict elementwise add", 1_700_000_400);

    let ok = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(ok.ok, "stdout={}\nstderr={}", ok.stdout, ok.stderr);

    // 标记引入后：在新增元素的同时篡改已有元素 [0]，`added:items[*]` 必须拦下
    repo.write(ALLOW, "# tamper\nadded:items[*]\n");
    repo.write(VM_A, r#"{"items":[99,2,3,4,5]}"#);
    repo.commit_all("strict catches tampered element", 1_700_000_500);

    let fail_tamper = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(!fail_tamper.ok, "篡改已有数组元素必须失败");
    assert!(
        fail_tamper.stdout.contains("changed items[0]"),
        "应精确报出 changed items[0]：{}",
        fail_tamper.stdout
    );

    // 标记引入后：空路径规则判语法错误（回退上一次越界以便单独验证语法错误）
    repo.git(&["reset", "--hard", "HEAD~1"]);
    repo.write(ALLOW, "cloud changed:\n");
    repo.write(CLOUD_LIST, r#"[1,2,3,4]"#);
    repo.commit_all("strict rejects empty path rule", 1_700_000_600);

    let fail_empty = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(!fail_empty.ok, "严格口径下空路径规则应判语法错误");
    assert!(
        fail_empty.stdout.contains("路径为空"),
        "应报空路径语法错误：{}",
        fail_empty.stdout
    );
}

/// A3-01：跨多轮 bless 时，每个提交用自己那一版的 `BLESS.allow` 核对自己的改动。
#[test]
fn multi_round_bless_audits_each_commit_with_its_own_manifest() {
    let repo = setup_strict_repo("multi-round");

    repo.write(ALLOW, "added:extra\n");
    repo.write(VM_A, r#"{"a":1,"items":[1,2],"extra":true}"#);
    repo.commit_all("round 1 add extra", 1_700_000_200);

    repo.write(ALLOW, "changed:a\n");
    repo.write(VM_A, r#"{"a":2,"items":[1,2],"extra":true}"#);
    repo.commit_all("round 2 change a", 1_700_000_300);

    repo.write(ALLOW, "removed:extra\n");
    repo.write(VM_A, r#"{"a":2,"items":[1,2]}"#);
    repo.commit_all("round 3 remove extra", 1_700_000_400);

    let res = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(res.ok, "stdout={}\nstderr={}", res.stdout, res.stderr);
    assert!(res.stdout.contains("审计通过"), "{}", res.stdout);
}

/// A3-01：清单未随提交修改、删除清单、以及工作区未提交金标改动（含未跟踪文件）均必须被拦下。
#[test]
fn missing_manifest_deleted_manifest_and_dirty_worktree_fail() {
    let repo = setup_strict_repo("manifest-guards");

    // 1) 清单未随本次金标变动一起提交
    repo.write(ALLOW, "changed:a\n");
    repo.write(VM_A, r#"{"a":2,"items":[1,2]}"#);
    repo.commit_all("valid change a", 1_700_000_200);

    // 不改 BLESS.allow，直接再改 vm.json
    repo.write(VM_A, r#"{"a":3,"items":[1,2]}"#);
    repo.commit_all("forgot to touch BLESS.allow", 1_700_000_300);
    let stale = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(!stale.ok, "未同提交改写 BLESS.allow 必须失败");
    assert!(
        stale.stdout.contains("未随本次金标变动一起提交"),
        "{}",
        stale.stdout
    );

    // 2) 删除 BLESS.allow
    repo.git(&["reset", "--hard", "HEAD~1"]);
    repo.remove(ALLOW);
    repo.commit_all("delete BLESS.allow", 1_700_000_400);
    let deleted = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(!deleted.ok, "删除 BLESS.allow 必须失败");
    assert!(
        deleted
            .stdout
            .contains("删除了 fixtures/golden/BLESS.allow"),
        "{}",
        deleted.stdout
    );

    // 3) 工作区未提交改动与未跟踪金标文件
    repo.git(&["reset", "--hard", "HEAD~1"]);
    repo.write(VM_B, r#"{"untracked":true}"#);
    let dirty = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(!dirty.ok, "工作区未放行的新增金标文件必须失败");
    assert!(
        dirty.stdout.contains("工作区（未提交）"),
        "{}",
        dirty.stdout
    );

    // 补写工作区 BLESS.allow 放行新增 case-b 后应通过
    repo.write(ALLOW, "raw power/case-b/**\n");
    let dirty_ok = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(
        dirty_ok.ok,
        "工作区 BLESS.allow 放行后应通过：\nstdout={}\nstderr={}",
        dirty_ok.stdout, dirty_ok.stderr
    );
    assert!(repo.path().join(VM_B).exists());
}

/// A3-01 / IR-G2-02 / IR2-B-01：push 模式审全部历史（不因 `--push-before` 放过越界提交），
/// 即使越界提交先在分支 X 产生再合并到 master、随后又追加新提交，仍能检出；
/// 而 PR 模式 `--pr-base` 只审 base 之后的新增提交。
#[test]
fn push_audits_full_history_and_catches_bad_commit_merged_from_other_branch() {
    let repo = setup_strict_repo("push-full-history");
    let base_sha = repo.git(&["rev-parse", "HEAD"]);

    // 在分支 feature-x 上引入一个越界提交
    repo.git(&["switch", "-c", "feature-x"]);
    repo.write(ALLOW, "changed:a\n");
    repo.write(VM_A, r#"{"a":1,"items":[9,2]}"#);
    repo.commit_all("bad commit on branch X", 1_700_000_200);

    // 合并进 master 并再做一次无关提交
    repo.git(&["switch", "master"]);
    repo.git_dated(
        &["commit", "--allow-empty", "-m", "master tick"],
        1_700_000_250,
    );
    repo.git_dated(
        &["merge", "--no-ff", "--no-edit", "feature-x"],
        1_700_000_300,
    );
    let after_merge = repo.git(&["rev-parse", "HEAD"]);
    repo.git_dated(
        &["commit", "--allow-empty", "-m", "post-merge doc"],
        1_700_000_400,
    );

    // push 模式即使把 --push-before 设为合并之后，仍审全部历史并抓出分支 X 的越界提交
    let push_res = repo.run_golden_diff(&[
        "--audit",
        "--push-before",
        &after_merge,
        "--branch",
        "master",
    ]);
    assert!(!push_res.ok, "push 模式必须检出历史分支上的越界提交");
    assert!(
        push_res.stdout.contains("bad commit on branch X"),
        "{}",
        push_res.stdout
    );

    // PR 模式排除 after_merge 时，只看 after_merge..HEAD（无金标改动），跳过通过
    let pr_after = repo.run_golden_diff(&["--audit", "--pr-base", &after_merge]);
    assert!(
        pr_after.ok,
        "stdout={}\nstderr={}",
        pr_after.stdout, pr_after.stderr
    );

    // PR 模式以 base_sha 为基线时，必须抓出合入的分支 X 越界提交
    let pr_base = repo.run_golden_diff(&["--audit", "--pr-base", &base_sha]);
    assert!(!pr_base.ok, "PR base 早于越界提交时必须检出");
}

/// IR2-B-01：从 `strict_since` 之前切出的旧基线分支，若提交时间晚于 `strict_since`，
/// 仍必须按严格口径判（防止用老分支绕过新口径）；提交时间早于 `strict_since` 的旧提交保持旧口径通过。
#[test]
fn branch_from_before_strict_since_with_later_timestamp_uses_strict_rules() {
    let repo = TempRepo::new("old-branch-timestamp");
    repo.write(ALLOW, "raw power/case-a/**\n");
    repo.write(VM_A, r#"{"v":1}"#);
    let pre_marker = repo.commit_all("seed before strict marker", 1_700_000_100);

    // master 上在 t=200 引入 IR-G-01 分界标记
    repo.write(MARKER_SCRIPT, &format!("// {RAW_MARKER}\n"));
    repo.commit_all("introduce strict marker at t=200", 1_700_000_200);

    // 从 pre_marker 切分支，但在 t=150（早于 t=200）提交 raw 修改：应按旧口径通过
    repo.git(&["switch", "-c", "early-old-branch", &pre_marker]);
    repo.write(ALLOW, "# early\nraw power/case-a/**\n");
    repo.write(VM_A, r#"{"v":2}"#);
    repo.commit_all("early commit before t=200", 1_700_000_150);

    repo.git(&["switch", "master"]);
    repo.git_dated(
        &["merge", "--no-ff", "--no-edit", "early-old-branch"],
        1_700_000_250,
    );
    let early_ok = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(
        early_ok.ok,
        "早于分界时间的旧分支提交应按旧口径通过：\nstdout={}\nstderr={}",
        early_ok.stdout, early_ok.stderr
    );

    // 从 pre_marker 切另一分支，但在 t=300（晚于 t=200）提交 raw 修改：必须按严格口径拒绝
    repo.git(&["switch", "-c", "late-old-branch", &pre_marker]);
    repo.write(ALLOW, "# late\nraw power/case-a/**\n");
    repo.write(VM_A, r#"{"v":3}"#);
    repo.commit_all("late commit after t=200 on old base", 1_700_000_300);

    repo.git(&["switch", "master"]);
    // 用 -X theirs 接受该旧分支的改动后合并
    repo.git_dated(
        &[
            "merge",
            "--no-ff",
            "--no-edit",
            "-X",
            "theirs",
            "late-old-branch",
        ],
        1_700_000_350,
    );
    let late_fail = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(
        !late_fail.ok,
        "旧基线分支上时间晚于分界的 raw 修改必须按严格口径失败"
    );
    assert!(
        late_fail
            .stdout
            .contains("late commit after t=200 on old base"),
        "{}",
        late_fail.stdout
    );
}

/// IR2-B-01：`AUDIT.waive` 精确登记完整 SHA 与理由可豁免历史越界提交；格式有误的条目本身判失败。
#[test]
fn audit_waive_waives_exact_sha_and_rejects_malformed_entries() {
    let repo = setup_strict_repo("audit-waive");

    repo.write(ALLOW, "changed:a\n");
    repo.write(VM_A, r#"{"a":1,"items":[99,2]}"#);
    let bad_sha = repo.commit_all("historical bad commit", 1_700_000_200);

    let fail = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(!fail.ok, "未豁免时越界提交必须失败");

    // 登记完整 40 位 SHA + 理由后应判豁免并通过
    repo.write(WAIVE, &format!("# 历史核对豁免\n{bad_sha} 已逐字段复核\n"));
    repo.commit_all("waive bad commit", 1_700_000_300);

    let waived = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(
        waived.ok,
        "豁免清单有效时应通过：\nstdout={}\nstderr={}",
        waived.stdout, waived.stderr
    );
    assert!(
        waived.stdout.contains("已在 AUDIT.waive 登记豁免"),
        "{}",
        waived.stdout
    );

    // 追加非法简写行应立即失败
    repo.write(
        WAIVE,
        &format!("{bad_sha} 已逐字段复核\n{} 简写不合法\n", &bad_sha[..7]),
    );
    let bad_waive = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(!bad_waive.ok, "AUDIT.waive 含简写 SHA 必须失败");
    assert!(
        bad_waive.stdout.contains("豁免清单有误"),
        "{}",
        bad_waive.stdout
    );
}

/// A3-01：合并提交的三种判定——纯继承父提交（MergeInherited）、冲突解决越界（MergeFail）、
/// 冲突解决被本合并提交 `BLESS.allow` 放行（MergePass）。
#[test]
fn merge_commit_inherits_clean_parents_and_judges_conflict_resolution() {
    let repo = setup_strict_repo("merge-judgement");
    repo.write(ALLOW, "raw power/case-b/**\n");
    repo.write(VM_B, r#"{"b":1}"#);
    let split = repo.commit_all("seed case-b", 1_700_000_150);

    // 1) 无冲突纯继承：分支 A 改 case-a，master 改 case-b
    repo.git(&["switch", "-c", "branch-a", &split]);
    repo.write(ALLOW, "changed:a\n");
    repo.write(VM_A, r#"{"a":2,"items":[1,2]}"#);
    repo.commit_all("branch-a changes case-a", 1_700_000_200);

    repo.git(&["switch", "master"]);
    repo.write(ALLOW, "changed:b\n");
    repo.write(VM_B, r#"{"b":2}"#);
    repo.commit_all("master changes case-b", 1_700_000_210);

    // 合并时仅 BLESS.allow 冲突，两份金标各完整继承父提交
    let merge_out = repo
        .git_cmd(
            &["merge", "--no-ff", "--no-commit", "branch-a"],
            Some(1_700_000_250),
        )
        .output()
        .expect("执行 merge");
    // 无论是否因 BLESS.allow 冲突停下，写入合并后的 BLESS.allow 并提交
    let _ = merge_out;
    repo.write(ALLOW, "# merge inherited\nchanged:a\nchanged:b\n");
    repo.git(&["add", "-A"]);
    repo.git_dated(&["commit", "-m", "clean merge"], 1_700_000_250);

    let inherited = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(
        inherited.ok,
        "纯继承父提交的合并应通过：\nstdout={}\nstderr={}",
        inherited.stdout, inherited.stderr
    );
    assert!(
        inherited.stdout.contains("金标改动都来自父提交"),
        "{}",
        inherited.stdout
    );

    // 2) 冲突解决产生与两个父提交都不同的新内容：未放行 → MergeFail
    let conflict_base = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["switch", "-c", "conflict-side", &conflict_base]);
    repo.write(ALLOW, "changed:a\n");
    repo.write(VM_A, r#"{"a":10,"items":[1,2]}"#);
    repo.commit_all("side sets a=10", 1_700_000_300);

    repo.git(&["switch", "master"]);
    repo.write(ALLOW, "changed:a\n");
    repo.write(VM_A, r#"{"a":20,"items":[1,2]}"#);
    repo.commit_all("master sets a=20", 1_700_000_310);

    let _ = repo
        .git_cmd(
            &["merge", "--no-ff", "--no-commit", "conflict-side"],
            Some(1_700_000_350),
        )
        .output()
        .expect("执行冲突合并");
    // 解决冲突时同时偷偷改了 items[0]（不在 BLESS.allow 里）
    repo.write(ALLOW, "changed:a\n");
    repo.write(VM_A, r#"{"a":30,"items":[99,2]}"#);
    repo.git(&["add", "-A"]);
    repo.git_dated(&["commit", "-m", "bad conflict merge"], 1_700_000_350);

    let merge_fail = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(!merge_fail.ok, "冲突合并引入越界改动必须失败");
    assert!(
        merge_fail.stdout.contains("解决冲突产生的改动越界"),
        "{}",
        merge_fail.stdout
    );

    // 3) 冲突解决改动被合并提交自己的 BLESS.allow 放行 → MergePass
    repo.git(&["reset", "--hard", "HEAD~1"]);
    let _ = repo
        .git_cmd(
            &["merge", "--no-ff", "--no-commit", "conflict-side"],
            Some(1_700_000_360),
        )
        .output()
        .expect("执行第二次冲突合并");
    repo.write(ALLOW, "# conflict resolution\nchanged:a\n");
    repo.write(VM_A, r#"{"a":30,"items":[1,2]}"#);
    repo.git(&["add", "-A"]);
    repo.git_dated(&["commit", "-m", "good conflict merge"], 1_700_000_360);

    let merge_pass = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(
        merge_pass.ok,
        "冲突合并被自身 BLESS.allow 放行应通过：\nstdout={}\nstderr={}",
        merge_pass.stdout, merge_pass.stderr
    );
    assert!(
        merge_pass
            .stdout
            .contains("解决冲突产生的改动被本提交清单放行"),
        "{}",
        merge_pass.stdout
    );
}

/// r13-xtask ⑤：审计模式下 `reordered:` 只放行纯重排；一旦重排同时改了元素内容必须拒绝。
#[test]
fn reordered_allows_pure_permutation_and_rejects_content_change_in_audit() {
    let repo = setup_strict_repo("reordered-audit");
    repo.write(ALLOW, "added:secrets\n");
    repo.write(
        VM_A,
        r#"{"a":1,"items":[1,2],"secrets":{"candidates":[{"id":"A","ok":true},{"id":"B","ok":false}]}}"#,
    );
    repo.commit_all("seed secrets candidates", 1_700_000_200);

    // 纯重排应通过
    repo.write(ALLOW, "reordered:secrets.candidates\n");
    repo.write(
        VM_A,
        r#"{"a":1,"items":[1,2],"secrets":{"candidates":[{"id":"B","ok":false},{"id":"A","ok":true}]}}"#,
    );
    repo.commit_all("pure reorder candidates", 1_700_000_300);

    let pass = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(pass.ok, "stdout={}\nstderr={}", pass.stdout, pass.stderr);
    assert!(
        pass.stdout.contains("reordered secrets.candidates"),
        "{}",
        pass.stdout
    );

    // 重排同时篡改元素字段 ok：仅靠 reordered: 必须拒绝
    repo.write(ALLOW, "# tamper\nreordered:secrets.candidates\n");
    repo.write(
        VM_A,
        r#"{"a":1,"items":[1,2],"secrets":{"candidates":[{"id":"A","ok":false},{"id":"B","ok":false}]}}"#,
    );
    repo.commit_all("reorder plus content tamper", 1_700_000_400);

    let fail = repo.run_golden_diff(&["--audit", "--full"]);
    assert!(!fail.ok, "重排同时修改字段必须被 reordered: 拦截");
}
