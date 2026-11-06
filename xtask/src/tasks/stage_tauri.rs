//! `stage-tauri-frontend` 的移植（JS 版已随 de-npm 删除；r14-xtask-port；fix14-compile 补上 r14-ovl-trial 的悬浮层页，
//! r15-rebase-main 去掉 TS 主窗，r15-del-ovl-ts 去掉 TS 悬浮层）：Tauri 前端资产装配（`tauri.conf.json` 的
//! beforeDev / beforeBuild 末步）。
//!
//! 做的事照抄 JS 版（理由全文见其头注释）：
//! 0. 主窗 url 必须是 WASM 主窗页（[`main_window::assert_main_page`]）；
//! 1. 把 hm-ui 产物（`crates/hm-ui/dist`）按排除表装配到旁路目录 `dist/.tauri-next-<pid>` 的根（主窗页、悬浮层页
//!    `overlay.html` 与两个包），两页各追加 Tauri 专属 CSP 来源并整体自检（两页的 CSP 都必须与 tauri.conf.json 的
//!    `app.security.csp` 逐字相同）；hm-ui 源比产物新时只告警。旁路目录归本进程所有：中途失败也删掉（[`NextDir`]），
//!    别的进程的旁路目录不碰（可能正在装配）；
//! 2. 「禁止进包」检查（IR2-H-16）后发布到 `dist/tauri`：不先删 live 目录，运行时文件先覆盖、入口 HTML 最后覆盖，
//!    再清掉新树里没有的旧文件。
//!
//! 用法：`cargo xtask stage-tauri`（参数忽略，同 JS 版）。
//! 与 JS 版的差别：失败时打印 `[xtask stage-tauri] <原因>`（JS 是未捕获异常的栈），退出码同为 1；源树里的符号链接
//! 按所指内容复制（Node `cpSync` 缺省复制链接本身）。

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::bundle_guard;
use crate::main_window::{self, HmUiEntry, HM_UI_DIST, MAIN_PAGE, OVERLAY_PAGE};
use crate::util;

/// 装配根（相对仓库根）。
const STAGE_DIR: &str = "dist/tauri";

/// Tauri 下必须追加的 CSP 来源，按指令分组（顺序即 JS 对象的键序）。依据见 JS 版注释（tauri 2.11.5 源码）。
const TAURI_CSP_ADDITIONS: [(&str, &[&str]); 5] = [
    (
        "default-src",
        &[
            "tauri:",
            "http://tauri.localhost",
            "https://tauri.localhost",
        ],
    ),
    (
        "script-src",
        &[
            "tauri:",
            "http://tauri.localhost",
            "https://tauri.localhost",
        ],
    ),
    (
        "style-src",
        &[
            "tauri:",
            "http://tauri.localhost",
            "https://tauri.localhost",
        ],
    ),
    (
        "img-src",
        &[
            "tauri:",
            "http://tauri.localhost",
            "https://tauri.localhost",
            "http://card-art.localhost",
            "https://card-art.localhost",
            "asset:",
            "http://asset.localhost",
            "https://asset.localhost",
        ],
    ),
    (
        "connect-src",
        &[
            "ipc:",
            "http://ipc.localhost",
            "https://ipc.localhost",
            "tauri:",
            "http://tauri.localhost",
            "https://tauri.localhost",
        ],
    ),
];

/// 入口 HTML：最后覆盖（见 [`publish_stage`]）；根 `index.html` 是 WASM 主窗页、根 `overlay.html` 是悬浮层 / 独立面板页
/// （r15 起两窗都只有 hm-ui 这一种）。
const HOST_FILES: [&str; 2] = [MAIN_PAGE, OVERLAY_PAGE];
/// hm-ui 产物的源（相对仓库根）：任何一项比产物新就告警。
const HM_UI_SOURCES: [&str; 10] = [
    "crates/hm-ui/src",
    "crates/hm-ui/index.html",
    "crates/hm-ui/overlay.html",
    "crates/hm-ui/boot.js",
    "crates/hm-ui/Trunk.toml",
    "crates/hm-ui/Cargo.toml",
    "crates/hm-contract/src",
    "src/renderer/styles",
    "src/renderer/assets",
    "src/renderer/icons.svg",
];

/// A4 装配文件数锁：hm-ui 产物按排除表装配进 `dist/tauri` 后应恰好是这些文件（`/` 分隔、相对装配根，已排序），多一个
/// 少一个都红（[`staged_list_problems`]）。主窗包两个文件名带 trunk filehash（`Trunk.toml` `filehash = true`，
/// 不补前导零的 u64 十六进制），按 [`staged_shape`] 归一成 `{hash}`；悬浮层包文件名固定。
/// 来源：r15c 验收装配实测 14 个（审阅 D2 快照 app-accept-0130d221，去掉审阅工具另写的
/// `SOURCE_COMMIT`；`--measure` 包 measure-accept-0130d221 / 9303ae80 的 dist 19 个、排除 fixtures / locales / samples
/// 5 个后同为这 14 个）。两页 + 两包各 2 个，其余是 `main_window::HM_UI_REQUIRED` 的 5 个与悬浮层两份样式、boot.js。
/// 确需增删随包文件时同步改这里。
const EXPECTED_STAGED: [&str; 14] = [
    "assets/skins/texture-1.jpg",
    "boot.js",
    "hm-ui-overlay.js",
    "hm-ui-overlay_bg.wasm",
    // `{` 的字节值大于字母，主窗包的形状排在悬浮层包之后
    "hm-ui-{hash}.js",
    "hm-ui-{hash}_bg.wasm",
    "icons.svg",
    "index.html",
    "overlay.html",
    "styles/components-main.css",
    "styles/components-overlay.css",
    "styles/main.css",
    "styles/overlay.css",
    "styles/tokens.css",
];

/// 装配路径的形状：主窗包 `hm-ui-<1–16 位十六进制>.js` / `hm-ui-<…>_bg.wasm` 的 hash 换成 `{hash}`，其余原样。
fn staged_shape(rel: &str) -> String {
    util::js_re(r"^hm-ui-[0-9a-f]{1,16}(\.js|_bg\.wasm)$")
        .replace(rel, "hm-ui-{hash}$1")
        .into_owned()
}

/// A4：装配清单（`StagePlan::keep`）与 [`EXPECTED_STAGED`] 逐项比较（按形状计数，同形状出现两次——如两份不同 hash
/// 的主窗包——也算多了）→ 问题列表（先「多了」后「少了」，各按路径排序）。
fn staged_list_problems<S: AsRef<str>>(keep: &[S]) -> Vec<String> {
    let mut extra: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for rel in keep {
        let rel = rel.as_ref();
        extra
            .entry(staged_shape(rel))
            .or_default()
            .push(rel.to_string());
    }
    let mut missing = Vec::new();
    for want in EXPECTED_STAGED {
        match extra.get_mut(want) {
            Some(hits) if !hits.is_empty() => {
                hits.remove(0);
            }
            _ => missing.push(want),
        }
    }
    let mut out: Vec<String> = extra
        .into_values()
        .flatten()
        .map(|rel| format!("多了 {rel}"))
        .collect();
    out.sort();
    out.extend(missing.into_iter().map(|rel| format!("少了 {rel}")));
    out
}

// ── CSP ─────────────────────────────────────────────────────────────────────────

/// `"a 'self'; b x"` → `[(a, ['self']), (b, [x])]`（保序，供原样回写）。
fn parse_csp(csp: &str) -> Vec<(String, Vec<String>)> {
    csp.split(';')
        .map(util::js_trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut words = part
                .split(util::is_js_space)
                .filter(|w| !w.is_empty())
                .map(str::to_string);
            let name = words.next().unwrap_or_default();
            (name, words.collect())
        })
        .collect()
}

/// 给 CSP 追加 Tauri 来源（JS `tauriCsp`；verify-production-build 同 JS 从这里取）。`connect-src` 在源码 CSP 里没有显式声明（回落到 `default-src`）时，先用
/// `default-src` 的 token 做种子——否则新增一条只含 `ipc:` 的 `connect-src` 会收紧其它连接。
///
/// 同名指令出现多次时与 JS 的 `new Map(directives)` 同口径：查的、改的都是**最后**一条。
pub(crate) fn tauri_csp(csp: &str) -> String {
    let mut directives = parse_csp(csp);
    let last = |ds: &[(String, Vec<String>)], name: &str| ds.iter().rposition(|(n, _)| n == name);
    if last(&directives, "connect-src").is_none() {
        if let Some(i) = last(&directives, "default-src") {
            let seeded = directives[i].1.clone();
            directives.push(("connect-src".to_string(), seeded));
        }
    }
    for (name, additions) in TAURI_CSP_ADDITIONS {
        let Some(i) = last(&directives, name) else {
            continue;
        };
        for token in additions {
            if !directives[i].1.iter().any(|t| t == token) {
                directives[i].1.push((*token).to_string());
            }
        }
    }
    directives
        .iter()
        .map(|(name, tokens)| {
            std::iter::once(name.as_str())
                .chain(tokens.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// 把 HTML 里第一条 `content="…default-src…"` 换成 Tauri 版；没有就报错。
fn stage_html(html: &str) -> Result<String, String> {
    let re = util::js_re(r#"content="([^"]*default-src[^"]*)""#);
    let Some(m) = re.captures(html).and_then(|c| c.get(1)) else {
        return Err("HTML 里应有且只有一条 CSP meta，实得 0 条".to_string());
    };
    Ok(format!(
        "{}{}{}",
        &html[..m.start()],
        tauri_csp(m.as_str()),
        &html[m.end()..]
    ))
}

// ── 文件树 ───────────────────────────────────────────────────────────────────────

/// 目录下的全部文件（递归；跟随符号链接；同层按字节序，与 Node `readdirSync` 在 POSIX 上一致）。目录不存在返回空。
fn walk(dir: &Path) -> crate::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    if dir.exists() {
        walk_into(dir, &mut out)?;
    }
    Ok(out)
}

fn walk_into(dir: &Path, out: &mut Vec<PathBuf>) -> crate::Result<()> {
    for name in util::sorted_dir_names(dir)? {
        let full = dir.join(&name);
        if fs::metadata(&full)?.is_dir() {
            walk_into(&full, out)?;
        } else {
            out.push(full);
        }
    }
    Ok(())
}

/// `path.relative(root, file)`（`file` 在 `root` 下；分隔符保持本机口径，同 JS 版不替换的地方）。
fn rel_native(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .unwrap_or(file)
        .to_string_lossy()
        .into_owned()
}

/// 按字面消去 `.` / `..`（Node `path.join` / `path.resolve` 的规范化；不解析符号链接）。在 Windows 上顺带把
/// `/` 统一成 `\`。
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// 递归复制（Node `cpSync(from, to, { recursive: true, force: true, filter })`）：`keep(src)` 为假的条目（含目录）
/// 整个跳过；目标里已有的文件覆盖。
fn copy_tree(from: &Path, to: &Path, keep: &dyn Fn(&Path) -> bool) -> crate::Result<()> {
    if !keep(from) {
        return Ok(());
    }
    if fs::metadata(from)?.is_dir() {
        fs::create_dir_all(to)?;
        for name in util::sorted_dir_names(from)? {
            copy_tree(&from.join(&name), &to.join(&name), keep)?;
        }
    } else {
        fs::copy(from, to)?;
    }
    Ok(())
}

/// `rmSync(dir, { recursive: true, force: true })`。
fn remove_dir_force(dir: &Path) -> crate::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
        _ => Ok(()),
    }
}

/// `rmSync(file, { force: true })`。
fn remove_file_force(file: &Path) -> crate::Result<()> {
    match fs::remove_file(file) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
        _ => Ok(()),
    }
}

/// 本进程的旁路装配目录（`dist/.tauri-next-<pid>`）：drop 时删掉，经 `?` 提前返回也不留下。只删自己这一个——
/// 并行的另一个装配进程在用它自己 pid 的目录。
struct NextDir(PathBuf);

impl NextDir {
    /// 清掉同名残留（同一 pid 的旧进程留下的）后新建。
    fn create(path: PathBuf) -> crate::Result<Self> {
        let dir = NextDir(path);
        remove_dir_force(&dir.0)?;
        fs::create_dir_all(&dir.0)?;
        Ok(dir)
    }
}

impl Drop for NextDir {
    fn drop(&mut self) {
        remove_dir_force(&self.0).ok();
    }
}

/// 把已完整自检的旁路树发布到 live stage：不先删 live 目录（开发版 WebView 正从这里取资源），运行时代码先覆盖、
/// 入口 HTML 最后覆盖，最后才清理新树里不存在的旧文件（空目录留着，同 JS 版）。
fn publish_stage(next_root: &Path, stage_root: &Path) -> crate::Result<()> {
    fs::create_dir_all(stage_root)?;
    copy_tree(next_root, stage_root, &|src| {
        let rel = rel_native(next_root, src).replace('\\', "/");
        !HOST_FILES.contains(&rel.as_str())
    })?;
    let expected: HashSet<String> = walk(next_root)?
        .iter()
        .map(|f| rel_native(next_root, f))
        .collect();
    for file in walk(stage_root)? {
        if !expected.contains(&rel_native(stage_root, &file)) {
            remove_file_force(&file)?;
        }
    }
    for rel in HOST_FILES {
        let from = next_root.join(rel);
        if from.exists() {
            fs::copy(from, stage_root.join(rel))?;
        }
    }
    Ok(())
}

// ── hm-ui 主窗页与悬浮层页 ─────────────────────────────────────────────────────

/// 文件或目录树（取其中最新的文件）的修改时间；空目录为纪元起点（同 JS 的 0）。
fn newest_mtime(path: &Path) -> crate::Result<SystemTime> {
    if !fs::metadata(path)?.is_dir() {
        return Ok(fs::metadata(path)?.modified()?);
    }
    let mut newest = UNIX_EPOCH;
    for file in walk(path)? {
        newest = newest.max(fs::metadata(file)?.modified()?);
    }
    Ok(newest)
}

/// hm-ui 源比产物新时告警（不拦）。trunk 每次构建最后才写主窗页，它的修改时间即「上次构建」。
fn warn_if_hm_ui_stale(root: &Path, dist_dir: &Path) -> crate::Result<()> {
    let index = dist_dir.join(MAIN_PAGE);
    let built = if index.exists() {
        fs::metadata(index)?.modified()?
    } else {
        UNIX_EPOCH
    };
    let mut stale = Vec::new();
    for rel in HM_UI_SOURCES {
        let abs = root.join(rel);
        if abs.exists() && newest_mtime(&abs)? > built {
            stale.push(rel);
        }
    }
    if !stale.is_empty() {
        eprintln!(
            "[stage] {HM_UI_DIST} 比这些源旧：{}——装配进去的是上次构建的主窗，要最新的先跑 cargo xtask build-ui",
            stale.join("、")
        );
    }
    Ok(())
}

/// 把 hm-ui 产物装配进旁路树根：按排除表跳过不进包的路径，其余原样拷贝；主窗页与悬浮层页（[`OVERLAY_PAGE`]）各过
/// [`stage_html`] 后整体自检（悬浮层页按 [`HmUiEntry::Overlay`] 口径）。
/// `expect_csp` 给了就要求装配后两页的 CSP 都与它逐字相同。返回（装配数, 排除数）。
fn stage_hm_ui(
    dist_dir: &Path,
    next_root: &Path,
    expect_csp: Option<&str>,
) -> crate::Result<(usize, usize)> {
    let index_src = dist_dir.join(MAIN_PAGE);
    if !index_src.exists() {
        return Err(format!(
            "缺少 {}——主窗是 WASM（tauri.conf.json 主窗 url = {MAIN_PAGE}），先跑 cargo xtask build-ui",
            index_src.display()
        )
        .into());
    }
    let rels: Vec<String> = walk(dist_dir)?
        .iter()
        .map(|f| rel_native(dist_dir, f))
        .collect();
    let plan = main_window::hm_ui_stage_plan(&rels);
    for rel in &plan.keep {
        let to = next_root.join(rel);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(dist_dir.join(rel), to)?;
    }
    let exists = |rel: &str| next_root.join(rel).exists();
    let index = next_root.join(MAIN_PAGE);
    let html = stage_html(&util::read_text(&index)?)?;
    fs::write(index, &html)?;
    let problems = main_window::hm_ui_page_problems(&html, &exists, expect_csp, HmUiEntry::Main);
    if !problems.is_empty() {
        return Err(format!(
            "hm-ui 主窗装配自检失败（{MAIN_PAGE}）:\n  {}",
            problems.join("\n  ")
        )
        .into());
    }
    // 悬浮层页与主窗页同一做法（过 stage_html、CSP 与宿主逐字相同、引用与必需文件在位）
    let overlay = next_root.join(OVERLAY_PAGE);
    if !overlay.exists() {
        return Err(format!(
            "hm-ui 产物缺悬浮层页 {}（悬浮层 / 独立面板窗载它）——重跑 cargo xtask build-ui",
            dist_dir.join(OVERLAY_PAGE).display()
        )
        .into());
    }
    let overlay_html = stage_html(&util::read_text(&overlay)?)?;
    fs::write(overlay, &overlay_html)?;
    let overlay_problems =
        main_window::hm_ui_page_problems(&overlay_html, &exists, expect_csp, HmUiEntry::Overlay);
    if !overlay_problems.is_empty() {
        return Err(format!(
            "hm-ui 悬浮层装配自检失败（{OVERLAY_PAGE}）:\n  {}",
            overlay_problems.join("\n  ")
        )
        .into());
    }
    // A4 文件数锁：放在两页自检之后，缺页 / 缺必需文件先报更具体的原因
    let unexpected = staged_list_problems(&plan.keep);
    if !unexpected.is_empty() {
        return Err(format!(
            "hm-ui 装配清单与期望（stage_tauri.rs 的 EXPECTED_STAGED，{} 个）不一致（确需增删随包文件就同步改那张表）:\n  {}",
            EXPECTED_STAGED.len(),
            unexpected.join("\n  ")
        )
        .into());
    }
    Ok((plan.keep.len(), plan.skip.len()))
}

/// 装配 hm-ui（r15 起两窗都只有 hm-ui，恒装；CSP 以 tauri.conf.json 的 `app.security.csp` 为准）。
fn stage_hm_ui_from_repo(
    root: &Path,
    conf: &Value,
    next_root: &Path,
) -> crate::Result<(usize, usize)> {
    let dist_dir = normalize(&root.join(HM_UI_DIST));
    let host_csp = conf
        .get("app")
        .and_then(|app| app.get("security"))
        .and_then(|sec| sec.get("csp"))
        .and_then(Value::as_str)
        .ok_or("tauri.conf.json 缺 app.security.csp（hm-ui 两页的 CSP 要与它逐字相同）")?;
    warn_if_hm_ui_stale(root, &dist_dir)?;
    stage_hm_ui(&dist_dir, next_root, Some(host_csp))
}

pub fn run(_args: &[String]) -> crate::Result<ExitCode> {
    let summary = stage(&util::repo_root()?)?;
    println!("{summary}");
    Ok(ExitCode::SUCCESS)
}

/// 装配 `<root>/dist/tauri`，返回汇总行。
fn stage(root: &Path) -> crate::Result<String> {
    // 主窗页（tauri.conf.json 主窗 url）必须是 WASM 主窗
    let conf = main_window::read_tauri_conf(root)?;
    main_window::assert_main_page(&main_window::main_window_url(&conf)?)?;
    let stage_root = normalize(&root.join(STAGE_DIR));

    // 先在旁路目录装配并完整自检；live stage 在发布前始终保持可用
    let next_path = root
        .join("dist")
        .join(format!(".tauri-next-{}", std::process::id()));
    let next = NextDir::create(next_path)?;
    let next_root = next.0.as_path();
    // hm-ui 产物（主窗页 + 悬浮层页 + 两个包）装配到根；装配后两页的 CSP 必须与宿主 CSP 逐字相同
    let (staged, skipped) = stage_hm_ui_from_repo(root, &conf, next_root)?;

    // 禁止进包（IR2-H-16）：frontendDist 整棵进安装包，测试夹具 / 测试文件 / sourcemap 混进来要在构建期红
    let all: Vec<String> = walk(next_root)?
        .iter()
        .map(|f| rel_native(next_root, f).replace('\\', "/"))
        .collect();
    let forbidden = bundle_guard::forbidden_bundle_paths(&all);
    if !forbidden.is_empty() {
        return Err(format!(
            "dist/tauri 混进了不该进安装包的文件:\n  {}",
            forbidden.join("\n  ")
        )
        .into());
    }

    publish_stage(next_root, &stage_root)?;
    remove_dir_force(next_root)?;
    let files = walk(&stage_root)?.len();
    let detail = format!(
        "；主窗 WASM：hm-ui 装配 {staged} 个、排除 {skipped} 个，含悬浮层页 {OVERLAY_PAGE}"
    );
    Ok(format!(
        "tauri frontend staged: {STAGE_DIR} ({files} files{detail})"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试用临时目录（用完即删）。
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("hm-xtask-{name}-{}", std::process::id()));
            remove_dir_force(&dir).unwrap();
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            remove_dir_force(&self.0).ok();
        }
    }

    fn put(root: &Path, rel: &str, body: &str) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }

    fn read(root: &Path, rel: &str) -> String {
        fs::read_to_string(root.join(rel)).unwrap()
    }

    fn repo_text(rel: &str) -> String {
        util::read_text(&util::repo_root().unwrap().join(rel)).unwrap()
    }

    /// hm-ui 主窗页源码 CSP 与 tauri.conf.json 的宿主 CSP。
    fn csps() -> (String, String) {
        let ui = main_window::csp_of(&repo_text("crates/hm-ui/index.html")).unwrap();
        let conf: Value = serde_json::from_str(&repo_text(main_window::TAURI_CONF)).unwrap();
        let host = conf["app"]["security"]["csp"].as_str().unwrap().to_string();
        (ui, host)
    }

    /// 同 src/test/tauriBridge.test.ts「装配：CSP 追加 IPC 与资产来源且幂等」与 mainWindowSwitch 的 parity P1-②。
    #[test]
    fn csp_additions_seed_connect_src_and_are_idempotent() {
        let out =
            tauri_csp("default-src 'self'; img-src 'self' card-art: data:; script-src 'self'");
        let by_name = parse_csp(&out);
        let tokens = |name: &str| {
            by_name
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, t)| t.clone())
                .unwrap()
        };
        assert!(tokens("connect-src").contains(&"ipc:".to_string()));
        assert!(tokens("connect-src").contains(&"http://ipc.localhost".to_string()));
        assert!(tokens("connect-src").contains(&"'self'".to_string()));
        assert!(tokens("img-src").contains(&"http://card-art.localhost".to_string()));
        assert_eq!(tauri_csp(&out), out, "再跑一遍不重复堆 token");
        // 同名指令：追加到最后一条（JS Map 口径）；没有 default-src 时不造 connect-src
        assert_eq!(
            tauri_csp("img-src a; img-src b"),
            "img-src a; img-src b tauri: http://tauri.localhost https://tauri.localhost \
             http://card-art.localhost https://card-art.localhost asset: http://asset.localhost \
             https://asset.localhost"
        );
        assert!(stage_html(
            r#"<meta http-equiv="Content-Security-Policy" content="default-src 'self'" />"#
        )
        .unwrap()
        .contains("connect-src 'self' ipc:"));
        assert!(stage_html("<!doctype html><body></body>")
            .unwrap_err()
            .contains("CSP"));
        let (ui, host) = csps();
        assert_eq!(
            tauri_csp(&ui),
            host,
            "hm-ui 源码 CSP 装配后应与 tauri.conf.json 逐字相同"
        );
    }

    /// 原同 overlayEngineTrial.test.ts「CSP 一致」（该 TS 用例随试用开关删除）：hm-ui 悬浮层页源码 CSP 与主窗页逐字相同、
    /// 装配后等于宿主 CSP；宿主 CSP 里 `'wasm-unsafe-eval'` 只在 script-src，且不放行 `'unsafe-eval'` / `'unsafe-inline'`。
    /// r15 起 TS 两份宿主页都已删除，「只比 TS 页多 script-src 的 `'wasm-unsafe-eval'`」那一比随之删除。
    #[test]
    fn overlay_page_csp_matches_host_and_only_adds_wasm_unsafe_eval() {
        let (ui, host) = csps();
        let overlay = main_window::csp_of(&repo_text("crates/hm-ui/overlay.html")).unwrap();
        assert_eq!(overlay, ui, "悬浮层页与主窗页源码 CSP 不同");
        assert_eq!(tauri_csp(&overlay), host);
        for (name, tokens) in parse_csp(&host) {
            assert!(
                !tokens
                    .iter()
                    .any(|t| t == "'unsafe-eval'" || t == "'unsafe-inline'"),
                "{name}"
            );
            assert_eq!(
                tokens.iter().any(|t| t == "'wasm-unsafe-eval'"),
                name == "script-src",
                "{name}"
            );
        }
    }

    /// 同 tauriBridge.test.ts 的两条 publishStage 用例（r15：TS 两窗都已删除，入口只剩根 `index.html` / `overlay.html`；
    /// r15 前装配进 live 的 TS 两棵树与上一版 hm-ui 产物随发布清掉）。
    #[test]
    fn publish_overwrites_hosts_last_and_cleans_leftovers() {
        let tmp = TempDir::new("publish");
        let (next, live) = (tmp.0.join("next"), tmp.0.join("live"));
        let old_wasm = "hm-ui-0123456789abcdef_bg.wasm";
        let wasm = "hm-ui-fedcba9876543210_bg.wasm";
        put(&next, MAIN_PAGE, "new-index");
        put(&next, OVERLAY_PAGE, "new-overlay");
        put(&next, wasm, "wasm");
        put(&live, MAIN_PAGE, "old-index");
        put(&live, OVERLAY_PAGE, "old-overlay");
        put(&live, old_wasm, "old-wasm");
        put(&live, "renderer/index.html", "ts-index");
        put(&live, "renderer/overlay.html", "ts-overlay");
        put(&live, "shared/i18n.js", "ts-js");
        put(&live, "stale.js", "stale");
        publish_stage(&next, &live).unwrap();
        assert_eq!(read(&live, MAIN_PAGE), "new-index");
        assert_eq!(read(&live, OVERLAY_PAGE), "new-overlay");
        assert_eq!(read(&live, wasm), "wasm");
        for rel in [
            "stale.js",
            old_wasm,
            "renderer/index.html",
            "renderer/overlay.html",
            "shared/i18n.js",
        ] {
            assert!(!live.join(rel).exists(), "{rel} 没清掉");
        }
        // 旁路树里没有 hm-ui 产物时，live 里的根页、悬浮层页与包都被清掉
        for rel in [MAIN_PAGE, OVERLAY_PAGE, wasm] {
            fs::remove_file(next.join(rel)).unwrap();
        }
        publish_stage(&next, &live).unwrap();
        for rel in [MAIN_PAGE, OVERLAY_PAGE, wasm] {
            assert!(!live.join(rel).exists(), "{rel} 没清掉");
        }
    }

    const JS: &str = "hm-ui-341cfd74561944d8.js";
    const WASM: &str = "hm-ui-341cfd74561944d8_bg.wasm";

    /// 一棵假的 hm-ui dist（同 mainWindowSwitch.test.ts / overlayEngineTrial.test.ts 的 fakeDist）：悬浮层页是仓库
    /// 真源码（trunk copy-file 原样拷）。`overlay` 给了就替换悬浮层页全文。
    fn fake_dist(dir: &Path, csp: &str, omit: &[&str]) {
        fake_dist_with(dir, csp, omit, None);
    }

    fn fake_dist_with(dir: &Path, csp: &str, omit: &[&str], overlay: Option<&str>) {
        let overlay_src = repo_text("crates/hm-ui/overlay.html");
        let html = format!(
            "<!doctype html><html lang=zh-CN><meta charset=utf-8><meta content=\"{csp}\" http-equiv=Content-Security-Policy>\
             <script data-hm-boot data-js=/{JS} data-wasm=/{WASM} src=/boot.js type=module></script>\
             <link crossorigin href=/{JS} rel=modulepreload></head><body></body></html>"
        );
        let files = [
            ("index.html", html.as_str()),
            ("boot.js", "// boot"),
            (JS, "export { initSync, __wbg_init as default };"),
            (WASM, "\0asm"),
            ("styles/tokens.css", ":root{}"),
            ("styles/components-main.css", ".a{}"),
            ("styles/main.css", "body{}"),
            ("styles/components-overlay.css", ".b{}"),
            ("styles/overlay.css", "body{}"),
            ("icons.svg", "<svg></svg>"),
            ("assets/skins/texture-1.jpg", "jpg"),
            ("overlay.html", overlay.unwrap_or(overlay_src.as_str())),
            (
                "hm-ui-overlay.js",
                "export { initSync, __wbg_init as default };",
            ),
            ("hm-ui-overlay_bg.wasm", "\0asm"),
            ("fixtures/deck-frame.json", "{}"),
            ("samples/appstate.sample.json", "{}"),
            ("locales/zh-CN.json", "{}"),
            (".stage/leftover.js", ""),
        ];
        for (rel, body) in files {
            if !omit.contains(&rel) {
                put(dir, rel, body);
            }
        }
    }

    /// 同 mainWindowSwitch.test.ts「stageHmUi 把 hm-ui 产物装到根、过 stageHtml、CSP 与宿主逐字相同」。
    #[test]
    fn hm_ui_is_staged_at_root_with_host_csp() {
        let (ui, host) = csps();
        let tmp = TempDir::new("stage-ui");
        let (dist, next) = (tmp.0.join("dist"), tmp.0.join("next"));
        fake_dist(&dist, &ui, &[]);
        assert_eq!(stage_hm_ui(&dist, &next, Some(&host)).unwrap(), (14, 4));
        for rel in [
            "boot.js",
            JS,
            WASM,
            "styles/main.css",
            "icons.svg",
            "assets/skins/texture-1.jpg",
            OVERLAY_PAGE,
            "hm-ui-overlay.js",
            "hm-ui-overlay_bg.wasm",
            "styles/components-overlay.css",
        ] {
            assert!(next.join(rel).exists(), "{rel} 没装进来");
        }
        for rel in ["fixtures", "samples", "locales", ".stage"] {
            assert!(!next.join(rel).exists(), "{rel} 不该进包");
        }
        let staged = read(&next, "index.html");
        assert!(staged.contains(&format!("content=\"{host}\"")));
        // 悬浮层页：CSP 换成宿主那份、data-entry 照旧，其余逐字是源码
        let overlay = read(&next, OVERLAY_PAGE);
        assert_eq!(
            main_window::csp_of(&overlay).as_deref(),
            Some(host.as_str())
        );
        assert!(overlay.contains("script-src 'self' 'wasm-unsafe-eval' tauri:"));
        assert!(overlay.contains("connect-src 'self' ipc: http://ipc.localhost"));
        let src = repo_text("crates/hm-ui/overlay.html");
        let src_csp = main_window::csp_of(&src).unwrap();
        assert_eq!(overlay.replace(&host, ""), src.replace(&src_csp, ""));

        // 缺悬浮层页 / 缺悬浮层样式 / 缺悬浮层 wasm / 悬浮层页 CSP 走样：构建期红
        let err_of = |omit: &[&str], page: Option<&str>, i: usize| {
            let d = tmp.0.join(format!("dist-ovl-{i}"));
            fake_dist_with(&d, &ui, omit, page);
            stage_hm_ui(&d, &tmp.0.join(format!("next-ovl-{i}")), Some(&host))
                .unwrap_err()
                .to_string()
        };
        assert!(err_of(&[OVERLAY_PAGE], None, 0).contains("缺悬浮层页"));
        let e = err_of(&["styles/components-overlay.css"], None, 1);
        assert!(
            e.contains("悬浮层装配自检失败") && e.contains("components-overlay.css"),
            "{e}"
        );
        assert!(err_of(&["hm-ui-overlay_bg.wasm"], None, 2)
            .contains("data-wasm 指向的 hm-ui-overlay_bg.wasm 不存在"));
        // 只换 meta 里那一处（节首注释里也写着 'wasm-unsafe-eval'）
        let bad = src.replace(
            "script-src 'self' 'wasm-unsafe-eval'",
            "script-src 'self' 'unsafe-eval'",
        );
        assert!(err_of(&[], Some(&bad), 3).contains("悬浮层页 CSP 与期望不一致"));

        let err = |r: crate::Result<(usize, usize)>| r.unwrap_err().to_string();
        assert!(
            err(stage_hm_ui(&dist, &tmp.0.join("next2"), Some(&ui))).contains("CSP 与期望不一致")
        );
        let dist2 = tmp.0.join("dist2");
        fake_dist(&dist2, &ui, &["assets/skins/texture-1.jpg"]);
        assert!(err(stage_hm_ui(&dist2, &tmp.0.join("next3"), None)).contains("texture-1.jpg"));
        assert!(err(stage_hm_ui(
            &tmp.0.join("missing"),
            &tmp.0.join("next4"),
            None
        ))
        .contains("cargo xtask build-ui"));
    }

    /// 旁路目录 drop 即删；同名残留先清掉；别的进程的旁路目录不碰。
    #[test]
    fn next_dir_removes_only_itself() {
        let tmp = TempDir::new("next-dir");
        let mine = tmp.0.join("dist/.tauri-next-1");
        let other = tmp.0.join("dist/.tauri-next-2");
        put(&mine, "stale.js", "stale");
        put(&other, MAIN_PAGE, "other");
        {
            let next = NextDir::create(mine.clone()).unwrap();
            assert!(!next.0.join("stale.js").exists(), "同名残留没清掉");
            put(&next.0, MAIN_PAGE, "mine");
        }
        assert!(!mine.exists(), "drop 后旁路目录还在");
        assert_eq!(read(&other, MAIN_PAGE), "other");
    }

    /// 装配中途失败（这里缺 hm-ui 产物）经 `?` 返回时，本进程的旁路目录也删掉；别的进程的旁路目录不碰。
    #[test]
    fn failed_stage_leaves_no_next_dir() {
        let tmp = TempDir::new("stage-leak");
        put(
            &tmp.0,
            main_window::TAURI_CONF,
            &repo_text(main_window::TAURI_CONF),
        );
        let other = tmp.0.join("dist/.tauri-next-0");
        put(&other, MAIN_PAGE, "other");
        let err = stage(&tmp.0).unwrap_err().to_string();
        assert!(err.contains("先跑 cargo xtask build-ui"), "{err}");
        let mine = tmp
            .0
            .join(format!("dist/.tauri-next-{}", std::process::id()));
        assert!(!mine.exists(), "失败后旁路目录还在：{}", mine.display());
        assert_eq!(read(&other, MAIN_PAGE), "other");
        assert!(!tmp.0.join(STAGE_DIR).exists(), "失败时不该动 live stage");
    }

    /// A4：期望清单本身——14 个、已排序无重复，含两页与主窗运行期必需文件（`HM_UI_REQUIRED`）。
    #[test]
    fn expected_staged_list_is_locked() {
        assert_eq!(EXPECTED_STAGED.len(), 14, "r15c 验收装配实测 14 个");
        let mut sorted = EXPECTED_STAGED.to_vec();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted, EXPECTED_STAGED.to_vec(), "已排序、无重复");
        for rel in HOST_FILES {
            assert!(EXPECTED_STAGED.contains(&rel), "{rel}");
        }
        for (rel, _) in main_window::HM_UI_REQUIRED {
            assert!(EXPECTED_STAGED.contains(&rel), "{rel}");
        }
        assert_eq!(staged_shape(JS), "hm-ui-{hash}.js");
        assert_eq!(staged_shape(WASM), "hm-ui-{hash}_bg.wasm");
        assert_eq!(staged_shape("hm-ui-overlay.js"), "hm-ui-overlay.js");
        assert_eq!(
            staged_shape("hm-ui-341cfd74561944d.js"),
            "hm-ui-{hash}.js",
            "trunk 以 {{hash:x}} 格式化 u64，不补前导零"
        );
        assert_eq!(staged_shape("hm-ui-0_bg.wasm"), "hm-ui-{hash}_bg.wasm");
        assert_eq!(staged_shape("hm-ui-.js"), "hm-ui-.js");
        assert_eq!(
            staged_shape("hm-ui-1341cfd74561944d8a.js"),
            "hm-ui-1341cfd74561944d8a.js"
        );
        assert_eq!(
            staged_shape("x/hm-ui-341cfd74561944d8.js"),
            "x/hm-ui-341cfd74561944d8.js"
        );
    }

    /// A4：装配清单逐项比较——恰好相等无问题；多了 / 少了 / 两份主窗包各报一条。
    #[test]
    fn staged_list_problems_flag_extra_and_missing() {
        let real: Vec<String> = EXPECTED_STAGED
            .iter()
            .map(|rel| rel.replace("{hash}", "48bab8386cfb341e"))
            .collect();
        assert_eq!(staged_list_problems(&real), Vec::<String>::new());

        let mut more = real.clone();
        more.push("styles/extra.css".to_string());
        more.push("snippets/hm-ui-1/inline0.js".to_string());
        assert_eq!(
            staged_list_problems(&more),
            vec![
                "多了 snippets/hm-ui-1/inline0.js".to_string(),
                "多了 styles/extra.css".to_string(),
            ]
        );

        let fewer: Vec<&String> = real
            .iter()
            .filter(|r| !r.ends_with("overlay.css"))
            .collect();
        assert_eq!(
            staged_list_problems(&fewer),
            vec![
                "少了 styles/components-overlay.css".to_string(),
                "少了 styles/overlay.css".to_string(),
            ]
        );

        // 旧构建残留第二份主窗包：形状相同也算多了
        let mut twice = real.clone();
        twice.push("hm-ui-0123456789abcdef.js".to_string());
        assert_eq!(
            staged_list_problems(&twice),
            vec!["多了 hm-ui-0123456789abcdef.js".to_string()]
        );

        assert_eq!(
            staged_list_problems::<&str>(&[]).len(),
            14,
            "空清单 14 条少了"
        );
    }

    /// A4：stage_hm_ui 装配清单多一个文件即红（假 dist 恰好是期望的 14 个时通过，见上一条用例的 `(14, 4)`）。
    #[test]
    fn stage_hm_ui_rejects_unexpected_files() {
        let (ui, host) = csps();
        let tmp = TempDir::new("stage-a4");
        let dist = tmp.0.join("dist");
        fake_dist(&dist, &ui, &[]);
        put(&dist, "styles/extra.css", ".x{}");
        let e = stage_hm_ui(&dist, &tmp.0.join("next"), Some(&host))
            .unwrap_err()
            .to_string();
        assert!(e.contains("hm-ui 装配清单与期望"), "{e}");
        assert!(e.contains("EXPECTED_STAGED，14 个"), "{e}");
        assert!(e.contains("多了 styles/extra.css"), "{e}");
        assert!(!e.contains("少了"), "{e}");
    }
}
