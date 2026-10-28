//! `cargo xtask de-npm-check`（别名 `no-npm`）：去 npm 的判据（r15 规约 §3.3-5 / §3.4-6，r15-xtask-finish）。
//!
//! - **判据 1**：`git ls-files` 里 `*.ts`（含 `.tsx` / `.mts` / `.cts` / `.d.ts`）/ `*.mjs` / `*.js`（含 `.jsx`）/
//!   `*.cjs` / `package*.json` / `tsconfig*.json` / JS 包管理器的锁文件（[`LOCKFILES`]）计数为 0；合法的运行期 JS
//!   只有 [`JS_ALLOWLIST`] 里那几份（浏览器里执行、不经 Node），不计——但它们必须仍受控，删了就报「白名单过期」并计入；
//! - **判据 2**：`.github/workflows/*.yml` 里没有 `setup-node` / `npm` / `npx` / `pnpm` / `yarn` / `bun`（`bunx`）/
//!   `node <参数>`（`node -e`、`node scripts/…` 一类的调用；`node_modules`、`node-version` 不算）（整行注释不算）。
//!
//! 两项合计为 0 才算去 npm 完成（r15 去 npm 后应为 0；r15d d-npm 扩判据：原先不计 `.js` / `.cjs`、锁文件与
//! pnpm / yarn / bun / `node -e`）。输出给出分类计数与工作流里逐行的位置。另列「其它调用方」作提示、不计入判据：`crates/hm-app/tauri.conf.json` 的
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

/// 判据 1 的七类文件（`*.ts` 一类另按前两级目录分组）。
pub(crate) const FILE_KINDS: [&str; 7] = [
    "*.ts",
    "*.mjs",
    "*.js",
    "*.cjs",
    "package*.json",
    "tsconfig*.json",
    "lockfile",
];

/// JS 包管理器的锁文件（按文件名精确匹配，任何目录下都算）：进了仓库就说明又挂上了一棵 JS 依赖树。
/// `package-lock.json` 归这一类，不归 `package*.json`。
pub(crate) const LOCKFILES: [&str; 6] = [
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lockb",
    "bun.lock",
];

/// 合法的运行期 JS：`(路径, 理由)`。都在浏览器里执行、不经 Node / 包管理器，判据 1 不计。
/// 白名单只能精确到文件；某份被删或改名时 run 报「白名单过期」并计入判据（从这里摘掉，别让白名单悄悄放宽）。
pub(crate) const JS_ALLOWLIST: [(&str, &str); 8] = [
    (
        "crates/hm-ui/boot.js",
        "hm-ui 引导脚本：Trunk.toml 的 pattern_script 把内联模块脚本换成外链的它（CSP script-src 'self' 不放行内联脚本，\
         只能是独立文件），index.html 经 copy-file 拷进 dist、overlay.html 直接引用；按 data-js / data-wasm 载 wasm-bindgen \
         胶水并初始化 wasm",
    ),
    (
        "crates/hm-browser/assets/tauri-mock.js",
        "cascade-smoke 的 Tauri 宿主替身：hm-browser 以 include_str! 编进二进制，在页面脚本之前注入真实 Chromium，\
         只替 IPC 面（层叠 / 布局走真实渲染）",
    ),
    (
        "crates/hm-browser/assets/async-card-details.js",
        "hm-browser 以 include_str! 编入详情回归场景，在 Chromium 中运行真实 WASM，控制宿主回包次序检查旧详情失效",
    ),
    (
        "crates/hm-browser/assets/async-match-pages.js",
        "hm-browser 以 include_str! 编入分页回归场景，在 Chromium 中运行真实 WASM，检查新增、清除及排序后的异步追平",
    ),
    (
        "crates/hm-browser/assets/async-replay-retry.js",
        "hm-browser 以 include_str! 编入回放回归场景，在 Chromium 中运行真实 WASM，检查繁忙重试、单飞及旧回包失效",
    ),
    (
        "crates/hm-browser/assets/tooltip-updates.js",
        "hm-browser 以 include_str! 编入提示回归场景，在 Chromium 中运行真实 WASM，检查语言切换与锚点标题更新",
    ),
    (
        "crates/hm-browser/assets/export-focus.js",
        "hm-browser 以 include_str! 编入导出焦点回归场景，在 Chromium 中运行真实 WASM，检查保存、取消及迟到回包后的焦点归还",
    ),
    (
        "crates/hm-browser/assets/overlay-count-contrast.js",
        "hm-browser 以 include_str! 编入数量对比度回归场景，在 Chromium 中运行真实 WASM，核算卡图、遮罩、底片与文字的合成对比度",
    ),
];

/// 判据 2 的写法（ASCII 词边界：紧挨中文的 `npm` 也算；`pnpm` 不会误中 `npm`）。
static WORKFLOW_PATTERNS: LazyLock<[(&str, Regex); 7]> = LazyLock::new(|| {
    let re = |p: &str| Regex::new(p).expect("de-npm-check 的正则");
    [
        ("setup-node", re(r"setup-node")),
        ("npm", re(r"(?-u:\b)npm(?-u:\b)")),
        ("npx", re(r"(?-u:\b)npx(?-u:\b)")),
        ("pnpm", re(r"(?-u:\b)pnpm(?-u:\b)")),
        ("yarn", re(r"(?-u:\b)yarn(?-u:\b)")),
        ("bun", re(r"(?-u:\b)bunx?(?-u:\b)")),
        // `node` 后跟空白再跟参数：`node -e …`、`node scripts/x.mjs`；`node_modules` / `node-version-file` / `setup-node@` 不中
        ("node", re(r"(?-u:\b)node\s+\S")),
    ]
});

/// 受控文件属于判据 1 的哪一类（`FILE_KINDS` 的下标）。只看文件名，不看白名单（白名单在 [`FileCounts::of`] 里剔）。
pub(crate) fn classify(path: &str) -> Option<usize> {
    let base = path.rsplit('/').next().unwrap_or(path);
    let ends = |exts: &[&str]| exts.iter().any(|e| base.ends_with(e));
    if LOCKFILES.contains(&base) {
        Some(6)
    } else if ends(&[".ts", ".tsx", ".mts", ".cts"]) {
        Some(0)
    } else if base.ends_with(".mjs") {
        Some(1)
    } else if ends(&[".js", ".jsx"]) {
        Some(2)
    } else if base.ends_with(".cjs") {
        Some(3)
    } else if base.starts_with("package") && base.ends_with(".json") {
        Some(4)
    } else if base.starts_with("tsconfig") && base.ends_with(".json") {
        Some(5)
    } else {
        None
    }
}

fn is_allowlisted(path: &str) -> bool {
    JS_ALLOWLIST.iter().any(|(p, _)| *p == path)
}

/// 白名单过期：白名单里不在 `files`（git ls-files）中的条目。
pub(crate) fn stale_allowlist(files: &[String]) -> Vec<&'static str> {
    JS_ALLOWLIST
        .iter()
        .map(|(p, _)| *p)
        .filter(|p| !files.iter().any(|f| f == p))
        .collect()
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

/// 判据 1 的分类计数，`*.ts` 另按前两级目录分组（看清 TS 还剩在哪）；白名单里的文件不计，过期的白名单条目计入。
pub(crate) struct FileCounts {
    pub(crate) per_kind: [Vec<String>; 7],
    pub(crate) stale_allowlist: Vec<&'static str>,
}

impl FileCounts {
    pub(crate) fn of(files: &[String]) -> Self {
        let mut per_kind: [Vec<String>; 7] = Default::default();
        for f in files {
            if is_allowlisted(f) {
                continue;
            }
            if let Some(k) = classify(f) {
                per_kind[k].push(f.clone());
            }
        }
        FileCounts {
            per_kind,
            stale_allowlist: stale_allowlist(files),
        }
    }

    pub(crate) fn total(&self) -> usize {
        self.per_kind.iter().map(Vec::len).sum::<usize>() + self.stale_allowlist.len()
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

    /// 白名单一行：在库的不计；过期的逐条列出（已计入合计）。
    fn allowlist_line(&self) -> String {
        if self.stale_allowlist.is_empty() {
            format!(
                "[de-npm-check] 运行期 JS 白名单 {} 份，均在库、不计",
                JS_ALLOWLIST.len()
            )
        } else {
            format!(
                "[de-npm-check] 白名单过期 {}：{} 已不在 git ls-files，从 de_npm_check.rs 的 JS_ALLOWLIST 摘掉（已计入合计）",
                self.stale_allowlist.len(),
                self.stale_allowlist.join("、")
            )
        }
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
    println!("{}", counts.allowlist_line());
    if list {
        for (kind, paths) in FILE_KINDS.iter().zip(&counts.per_kind) {
            for p in paths {
                println!("  {kind}  {p}");
            }
        }
    }

    let mut per_pattern = vec![0usize; WORKFLOW_PATTERNS.len()];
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
        "[de-npm-check] 未达成：判据计数 {total}（受控文件 {} + 工作流 {} 行；受控文件含过期白名单 {}）",
        counts.total(),
        workflow_lines.len(),
        counts.stale_allowlist.len()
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
            ("src/renderer/App.tsx", Some(0)),
            ("vite.config.mts", Some(0)),
            ("scripts/x.cts", Some(0)),
            ("scripts/i18n-audit.mjs", Some(1)),
            ("eslint.config.mjs", Some(1)),
            ("scripts/check.js", Some(2)),
            ("src/renderer/View.jsx", Some(2)),
            // classify 只看文件名：白名单在 FileCounts::of 里剔，这里照样归 *.js
            ("crates/hm-ui/boot.js", Some(2)),
            (".eslintrc.cjs", Some(3)),
            ("package.json", Some(4)),
            ("src/shared/package.json", Some(4)),
            ("tsconfig.json", Some(5)),
            ("tsconfig.renderer.test.json", Some(5)),
            ("package-lock.json", Some(6)),
            ("npm-shrinkwrap.json", Some(6)),
            ("pnpm-lock.yaml", Some(6)),
            ("yarn.lock", Some(6)),
            ("bun.lockb", Some(6)),
            ("tools/web/bun.lock", Some(6)),
            ("scripts/hsreplay-xml-to-power-log.py", None),
            ("locales/zh-CN.json", None),
            ("crates/hm-ui/src/i18n.rs", None),
            ("docs/tsconfig-notes.md", None),
            ("xtask/fixtures/ui-size-vectors.json", None),
            ("Cargo.lock", None),
            ("crates/hm-ui/boot-vectors.json", None),
            ("docs/notes.json5", None),
            ("pnpm-workspace.md", None),
            ("assets/app.js.map", None),
        ] {
            assert_eq!(classify(path), kind, "{path}");
        }
        let files: Vec<String> = [
            "src/test/a.test.ts",
            "src/test/b.test.ts",
            "src/shared/c.ts",
            "scripts/x.mjs",
            "scripts/y.js",
            "scripts/z.cjs",
            "package.json",
            "yarn.lock",
            "Cargo.toml",
        ]
        .iter()
        .chain(JS_ALLOWLIST.iter().map(|(p, _)| p))
        .map(|s| (*s).to_string())
        .collect();
        let counts = FileCounts::of(&files);
        assert_eq!(counts.total(), 8, "精确白名单不计");
        assert_eq!(
            counts.line(),
            "[de-npm-check] 判据 1 · git ls-files：*.ts 3（src/test 2、src/shared 1）、*.mjs 1、*.js 1、*.cjs 1、\
             package*.json 1、tsconfig*.json 0、lockfile 1 —— 合计 8"
        );
        assert!(counts.stale_allowlist.is_empty());
        assert_eq!(
            counts.allowlist_line(),
            "[de-npm-check] 运行期 JS 白名单 8 份，均在库、不计"
        );
    }

    /// 白名单只放过精确路径；白名单文件不在库时报过期并计入合计。
    #[test]
    fn js_allowlist_is_exact_and_goes_stale() {
        // 每条都要写理由；路径都是 .js（白名单只为运行期 JS 开口子）
        for (path, why) in JS_ALLOWLIST {
            assert_eq!(classify(path), Some(2), "{path}");
            assert!(why.chars().count() >= 20, "{path} 的理由太短");
        }
        // 同名但换了目录、或旁边新加的 .js 都不在白名单里
        let files: Vec<String> = [
            "crates/hm-ui/dist/boot.js",
            "crates/hm-browser/assets/extra.js",
        ]
        .iter()
        .chain(JS_ALLOWLIST.iter().map(|(p, _)| p))
        .map(|s| (*s).to_string())
        .collect();
        let counts = FileCounts::of(&files);
        assert_eq!(
            counts.per_kind[2],
            [
                "crates/hm-ui/dist/boot.js",
                "crates/hm-browser/assets/extra.js"
            ]
        );
        assert_eq!(counts.total(), 2);

        // 删了 tauri-mock.js：白名单过期 1 条，计入合计
        let files = files
            .into_iter()
            .filter(|path| is_allowlisted(path) && path != "crates/hm-browser/assets/tauri-mock.js")
            .collect::<Vec<_>>();
        let counts = FileCounts::of(&files);
        assert_eq!(
            counts.stale_allowlist,
            ["crates/hm-browser/assets/tauri-mock.js"]
        );
        assert_eq!(counts.total(), 1);
        assert_eq!(
            counts.allowlist_line(),
            "[de-npm-check] 白名单过期 1：crates/hm-browser/assets/tauri-mock.js 已不在 git ls-files，\
             从 de_npm_check.rs 的 JS_ALLOWLIST 摘掉（已计入合计）"
        );
        // 空仓库：所有白名单都过期
        assert_eq!(FileCounts::of(&[]).total(), JS_ALLOWLIST.len());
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
        assert_eq!(lines, [2, 3, 4, 5, 6, 8, 10]);
        assert_eq!(hits[0].1, ["setup-node"]);
        assert_eq!(hits[3].1, ["npx"]);
        assert_eq!(hits[4].1, ["node"]);
        assert_eq!(hits[5].1, ["pnpm"], "pnpm 单算，不误中 npm");
        assert_eq!(hits[6].1, ["npm"], "紧挨中文的 npm 也算");
        assert!(line_hits("      - run: cargo xtask i18n-audit --check\n").is_empty());
        // 本任务自己的调用行不算命中（CI 里要能原样写 `cargo xtask de-npm-check`）
        assert!(line_hits("        run: cargo xtask de-npm-check\n").is_empty());
        assert_eq!(
            line_hits("        run: cargo xtask de-npm-check && npm ci\n").len(),
            1
        );
    }

    /// r15d 扩的写法：pnpm / yarn / bun(x) / `node <参数>`；反例是名字里带这些字母但不是调用的行。
    #[test]
    fn workflow_lines_cover_other_js_runners() {
        for (line, want) in [
            ("      - run: pnpm -r build", "pnpm"),
            (
                "      - run: corepack enable && yarn install --immutable",
                "yarn",
            ),
            ("      - run: yarn", "yarn"),
            (
                "      - uses: oven-sh/setup-bun@v2\n        with: { bun-version: 1 }",
                "bun",
            ),
            ("      - run: bun run check", "bun"),
            ("      - run: bunx eslint .", "bun"),
            ("        run: node -e \"console.log(1)\"", "node"),
            ("        run: node scripts/check-ui-size.mjs", "node"),
            ("        run: node\tbuild.cjs", "node"),
            ("        run: test -f out.txt && node verify.js", "node"),
        ] {
            let hits = line_hits(line);
            assert!(
                hits.iter().any(|(_, h)| h.contains(&want)),
                "{line:?} 应命中 {want}，实得 {hits:?}"
            );
        }
        for line in [
            "      - run: ls node_modules/.bin",
            "          node-version-file: .nvmrc",
            "      - run: cargo xtask build-ui --dev",
            "    runs-on: ubuntu-24.04",
            "      - run: cargo test -p hm-node-sidecar",
            "      - run: echo node",
            "      - run: cargo xtask bundle-size --yarnless",
            "      # - run: pnpm install（整行注释）",
            "      - name: unbundled",
        ] {
            assert!(line_hits(line).is_empty(), "{line:?} 不应命中");
        }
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

    /// 仓库实物：去 npm 已完成，受控文件不能重新引入未登记的 JS / 包管理器文件。
    #[test]
    fn scans_the_repo() {
        let root = util::repo_root().unwrap();
        let files = tracked_files(&root).unwrap();
        assert!(files.iter().any(|f| f == "Cargo.toml"));
        assert!(files.iter().filter(|f| is_workflow(f)).count() >= 5);
        // 白名单与实仓同步：运行期 JS 都还在库（删了就该从 JS_ALLOWLIST 摘掉）
        assert_eq!(stale_allowlist(&files), Vec::<&str>::new());
        assert_eq!(FileCounts::of(&files).total(), 0);
    }
}
