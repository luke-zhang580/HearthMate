//! `cargo xtask de-npm-check`（别名 `no-npm`）：去 npm 的判据（r15 规约 §3.3-5 / §3.4-6，r15-xtask-finish）。
//!
//! - **判据 1**：`git ls-files` 里 `*.ts` / `*.mjs` / `package*.json` / `tsconfig*.json` 计数为 0；
//! - **判据 2**：`.github/workflows/*.yml` 里没有 `setup-node` / `npm` / `npx` / `node scripts/`（整行注释不算）。
//!
//! 两项合计为 0 才算去 npm 完成。r15-de-npm 合入之前**预期为红**，用来跟踪进度（输出给出分类计数与
//! 工作流里逐行的位置）。另列「其它调用方」作提示、不计入判据：`crates/hm-app/tauri.conf.json` 的
//! `before*Command`、受控的 shell 脚本与 git 钩子、crates 的 `build.rs` 提示文字（规约 §3.4-1 要 grep 的那几处）。
//!
//! 用法：`cargo xtask de-npm-check [--list]`；`--list` 逐个列出判据 1 命中的文件与提示行。
//! 退出码：0 = 判据全部为 0；1 = 还有残留；2 = 参数错。

use std::path::Path;
use std::process::ExitCode;
use std::sync::LazyLock;

use regex::Regex;

use crate::util;

/// git 调钩子时导出的仓库位置变量（同 golden_diff）：带着它们跑 git，cwd 就不起作用了，一律去掉。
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

/// 判据 1 的四类文件。
pub(crate) const FILE_KINDS: [&str; 4] = ["*.ts", "*.mjs", "package*.json", "tsconfig*.json"];

/// 判据 2 的四种写法（ASCII 词边界：紧挨中文的 `npm` 也算）。
static WORKFLOW_PATTERNS: LazyLock<[(&str, Regex); 4]> = LazyLock::new(|| {
    let re = |p: &str| Regex::new(p).expect("de-npm-check 的正则");
    [
        ("setup-node", re(r"setup-node")),
        ("npm", re(r"(?-u:\b)npm(?-u:\b)")),
        ("npx", re(r"(?-u:\b)npx(?-u:\b)")),
        ("node scripts", re(r"(?-u:\b)node\s+scripts/")),
    ]
});

/// 受控文件属于判据 1 的哪一类（`FILE_KINDS` 的下标）。
pub(crate) fn classify(path: &str) -> Option<usize> {
    let base = path.rsplit('/').next().unwrap_or(path);
    if base.ends_with(".ts") {
        Some(0)
    } else if base.ends_with(".mjs") {
        Some(1)
    } else if base.starts_with("package") && base.ends_with(".json") {
        Some(2)
    } else if base.starts_with("tsconfig") && base.ends_with(".json") {
        Some(3)
    } else {
        None
    }
}

/// 本任务自己的子命令名：`-` 是 ASCII 词边界，`\bnpm\b` 会在 `de-npm-check` 里命中，扫描前先摘掉。
const SELF_COMMAND: &str = "de-npm-check";

/// 一份文本里命中的行：`(行号, 命中的写法)`。整行注释（`#` 开头）不算；本任务自己的调用（[`SELF_COMMAND`]）不算。
pub(crate) fn line_hits(text: &str) -> Vec<(usize, Vec<&'static str>)> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim_start().starts_with('#') {
            continue;
        }
        let line = line.replace(SELF_COMMAND, "");
        let hits: Vec<&'static str> = WORKFLOW_PATTERNS
            .iter()
            .filter(|(_, re)| re.is_match(&line))
            .map(|(name, _)| *name)
            .collect();
        if !hits.is_empty() {
            out.push((i + 1, hits));
        }
    }
    out
}

fn is_workflow(path: &str) -> bool {
    path.starts_with(".github/workflows/") && (path.ends_with(".yml") || path.ends_with(".yaml"))
}

/// 提示面（不计入判据）：tauri.conf.json、shell 脚本与 git 钩子、build.rs。
fn is_hint_surface(path: &str) -> bool {
    path == "crates/hm-app/tauri.conf.json"
        || path.ends_with(".sh")
        || path.starts_with("scripts/githooks/")
        || (path.starts_with("crates/") && path.ends_with("/build.rs"))
}

/// 判据 1 的分类计数，`*.ts` 另按前两级目录分组（看清 TS 还剩在哪）。
pub(crate) struct FileCounts {
    pub(crate) per_kind: [Vec<String>; 4],
}

impl FileCounts {
    pub(crate) fn of(files: &[String]) -> Self {
        let mut per_kind: [Vec<String>; 4] = Default::default();
        for f in files {
            if let Some(k) = classify(f) {
                per_kind[k].push(f.clone());
            }
        }
        FileCounts { per_kind }
    }

    pub(crate) fn total(&self) -> usize {
        self.per_kind.iter().map(Vec::len).sum()
    }

    /// `src/test 146、src/renderer 82` 一类的分组（按数量降序，同数按路径）。
    fn ts_groups(&self) -> String {
        let mut groups: Vec<(String, usize)> = Vec::new();
        for f in &self.per_kind[0] {
            let key = f.split('/').take(2).collect::<Vec<_>>().join("/");
            match groups.iter_mut().find(|(k, _)| *k == key) {
                Some(g) => g.1 += 1,
                None => groups.push((key, 1)),
            }
        }
        groups.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        groups
            .iter()
            .map(|(k, n)| format!("{k} {n}"))
            .collect::<Vec<_>>()
            .join("、")
    }

    fn line(&self) -> String {
        let parts: Vec<String> = FILE_KINDS
            .iter()
            .zip(&self.per_kind)
            .enumerate()
            .map(|(i, (kind, list))| {
                if i == 0 && !list.is_empty() {
                    format!("{kind} {}（{}）", list.len(), self.ts_groups())
                } else {
                    format!("{kind} {}", list.len())
                }
            })
            .collect();
        format!(
            "[de-npm-check] 判据 1 · git ls-files：{} —— 合计 {}",
            parts.join("、"),
            self.total()
        )
    }
}

fn tracked_files(root: &Path) -> crate::Result<Vec<String>> {
    let out = util::run_capture("git", &["ls-files", "-z"], root, None, &GIT_LOCATION_ENV)?;
    Ok(out
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect())
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let mut list = false;
    for a in args {
        match a.as_str() {
            "--list" => list = true,
            other => {
                eprintln!(
                    "[de-npm-check] 未知参数 {other}（用法：cargo xtask de-npm-check [--list]）"
                );
                return Ok(ExitCode::from(2));
            }
        }
    }
    let root = util::repo_root()?;
    let files = tracked_files(&root)?;
    let counts = FileCounts::of(&files);
    println!("{}", counts.line());
    if list {
        for (kind, paths) in FILE_KINDS.iter().zip(&counts.per_kind) {
            for p in paths {
                println!("  {kind}  {p}");
            }
        }
    }

    let mut per_pattern = [0usize; 4];
    let mut workflow_lines = Vec::new();
    let mut workflows = 0;
    for f in files.iter().filter(|f| is_workflow(f)) {
        workflows += 1;
        let text = util::read_text(&root.join(f))?;
        for (line, hits) in line_hits(&text) {
            for h in &hits {
                if let Some(i) = WORKFLOW_PATTERNS.iter().position(|(n, _)| n == h) {
                    per_pattern[i] += 1;
                }
            }
            let content = text.lines().nth(line - 1).unwrap_or("").trim();
            workflow_lines.push(format!("  {f}:{line}  [{}]  {content}", hits.join(" / ")));
        }
    }
    let pattern_part: Vec<String> = WORKFLOW_PATTERNS
        .iter()
        .zip(per_pattern)
        .map(|((name, _), n)| format!("{name} {n}"))
        .collect();
    println!(
        "[de-npm-check] 判据 2 · 工作流（{workflows} 份）：{} 行（{}）",
        workflow_lines.len(),
        pattern_part.join("、")
    );
    for l in &workflow_lines {
        println!("{l}");
    }

    let mut hints = Vec::new();
    for f in files.iter().filter(|f| is_hint_surface(f)) {
        let path = root.join(f);
        if !path.is_file() {
            continue;
        }
        let text = util::read_text(&path)?;
        let hits = line_hits(&text);
        if hits.is_empty() {
            continue;
        }
        hints.push(format!("{f} {} 行", hits.len()));
        if list {
            for (line, _) in &hits {
                let content = text.lines().nth(line - 1).unwrap_or("").trim();
                hints.push(format!("    {f}:{line}  {content}"));
            }
        }
    }
    if !hints.is_empty() {
        println!("[de-npm-check] 提示（不计入判据）：{}", hints.join("；"));
    }

    let total = counts.total() + workflow_lines.len();
    if total == 0 {
        println!("[de-npm-check] ok：去 npm 判据全部为 0");
        return Ok(ExitCode::SUCCESS);
    }
    eprintln!(
        "[de-npm-check] 未达成：判据计数 {total}（受控文件 {} + 工作流 {} 行）；r15-de-npm 合入之前预期为红",
        counts.total(),
        workflow_lines.len()
    );
    Ok(ExitCode::FAILURE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_kinds() {
        for (path, kind) in [
            ("src/renderer/src/app.ts", Some(0)),
            ("src/shared/i18n.d.ts", Some(0)),
            ("scripts/i18n-audit.mjs", Some(1)),
            ("eslint.config.mjs", Some(1)),
            ("package.json", Some(2)),
            ("package-lock.json", Some(2)),
            ("src/shared/package.json", Some(2)),
            ("tsconfig.json", Some(3)),
            ("tsconfig.renderer.test.json", Some(3)),
            ("crates/hm-ui/boot.js", None),
            ("scripts/hsreplay-xml-to-power-log.py", None),
            ("locales/zh-CN.json", None),
            ("crates/hm-ui/src/i18n.rs", None),
            ("docs/tsconfig-notes.md", None),
            ("xtask/fixtures/ui-size-vectors.json", None),
        ] {
            assert_eq!(classify(path), kind, "{path}");
        }
        let files: Vec<String> = [
            "src/test/a.test.ts",
            "src/test/b.test.ts",
            "src/shared/c.ts",
            "scripts/x.mjs",
            "package.json",
            "Cargo.toml",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        let counts = FileCounts::of(&files);
        assert_eq!(counts.total(), 5);
        assert_eq!(
            counts.line(),
            "[de-npm-check] 判据 1 · git ls-files：*.ts 3（src/test 2、src/shared 1）、*.mjs 1、package*.json 1、tsconfig*.json 0 —— 合计 5"
        );
        assert_eq!(FileCounts::of(&[]).total(), 0);
    }

    #[test]
    fn workflow_lines_are_found_and_comments_skipped() {
        let yml = "\
# 注释里的 npm ci 不算
      - uses: actions/setup-node@49933ea5288caeca8642d1e84afbd3f7d6820020 # v4.4.0
          cache: npm
      - run: npm ci --ignore-scripts
      - run: npx playwright-core install chromium
        run: node scripts/check-ui-size.mjs --base \"$SIZE_BASE\"
      - run: cargo xtask ui-size
      - run: pnpm install
          node-version-file: .nvmrc
        run: echo 用npm跑
      - run: ls node_modules/.bin
";
        let hits = line_hits(yml);
        let lines: Vec<usize> = hits.iter().map(|(l, _)| *l).collect();
        assert_eq!(lines, [2, 3, 4, 5, 6, 10]);
        assert_eq!(hits[0].1, ["setup-node"]);
        assert_eq!(hits[3].1, ["npx"]);
        assert_eq!(hits[4].1, ["node scripts"]);
        assert_eq!(hits[5].1, ["npm"], "紧挨中文的 npm 也算");
        assert!(line_hits("      - run: cargo xtask i18n-audit --check\n").is_empty());
        // 本任务自己的调用行不算命中（CI 里要能原样写 `cargo xtask de-npm-check`）
        assert!(line_hits("        run: cargo xtask de-npm-check\n").is_empty());
        assert_eq!(
            line_hits("        run: cargo xtask de-npm-check && npm ci\n").len(),
            1
        );
    }

    #[test]
    fn surfaces() {
        assert!(is_workflow(".github/workflows/ci.yml"));
        assert!(is_workflow(".github/workflows/x.yaml"));
        assert!(!is_workflow(".github/dependabot.yml"));
        for hint in [
            "crates/hm-app/tauri.conf.json",
            "scripts/pre-push.sh",
            "scripts/xtask-parity.sh",
            "scripts/githooks/pre-push",
            "crates/hm-app/build.rs",
        ] {
            assert!(is_hint_surface(hint), "{hint}");
        }
        assert!(!is_hint_surface("crates/hm-app/src/lib.rs"));
        assert!(!is_hint_surface("README.md"));
    }

    /// 仓库实物：扫得到受控文件与全部工作流（计数本身随去 npm 进度变化，这里不锁）。
    #[test]
    fn scans_the_repo() {
        let root = util::repo_root().unwrap();
        let files = tracked_files(&root).unwrap();
        assert!(files.iter().any(|f| f == "Cargo.toml"));
        assert!(files.iter().filter(|f| is_workflow(f)).count() >= 5);
    }
}
