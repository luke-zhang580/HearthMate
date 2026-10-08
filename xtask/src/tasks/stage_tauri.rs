//! `scripts/stage-tauri-frontend.mjs` 的移植（r14-xtask-port；fix14-compile 补上 r14-ovl-trial 的悬浮层试用页，
//! r15-rebase-main 去掉 TS 主窗）：Tauri 前端资产装配（`tauri.conf.json` 的 beforeDev / beforeBuild 末步）。
//!
//! 做的事照抄 JS 版（理由全文见其头注释）：
//! 0. 主窗 url 必须是 WASM 主窗页（[`main_window::assert_main_page`]；r15 起 TS 主窗已删）；
//! 1. 把 TS 的两棵产物树 `dist/{renderer,shared}`（r15 起只剩悬浮层 / 独立面板窗）并进旁路目录
//!    `dist/.tauri-next-<pid>/{renderer,shared}`（shared 跳过声明件、增量缓存、sourcemap 与对拍向量），TS 悬浮层页的
//!    CSP 追加 Tauri 专属来源，反证 TS 树里没有 r15 删掉的 TS 主窗页，并校验每个相对 import 都落在 frontendDist 内；
//! 2. 把 hm-ui 产物（`crates/hm-ui/dist`）按排除表装配到旁路树根（r14-ovl-trial 起连同悬浮层试用页 `overlay.html` 与
//!    悬浮层包），主窗页与悬浮层页各追加 CSP 并整体自检（两页的 CSP 都必须与 tauri.conf.json 的 `app.security.csp`
//!    逐字相同）；hm-ui 源比产物新时只告警；
//! 3. 「禁止进包」检查（IR2-H-16）后发布到 `dist/tauri`：不先删 live 目录，运行时文件先覆盖、入口 HTML 最后覆盖，
//!    再清掉新树里没有的旧文件。
//!
//! **批 5 去 TS 时**：第 1 步（[`stage_ts_trees`]、`SHARED_SKIP`、两份 TS 页）随 TS 渲染层整段删除，第 2、3 步留下
//! （届时提示文本里的 `npm run build:ui` 改成 `cargo xtask build-ui`）。迁移期两版并存，文本与 JS 版逐字相同。
//!
//! 用法：`cargo xtask stage-tauri`（参数忽略，同 JS 版）。
//! 与 JS 版的差别：失败时打印 `[xtask stage-tauri] <原因>`（JS 是未捕获异常的栈），退出码同为 1；源树里的符号链接
//! 按所指内容复制（Node `cpSync` 缺省复制链接本身）。

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::bundle_guard;
use crate::main_window::{
    self, HmUiEntry, HM_UI_DIST, MAIN_PAGE, OVERLAY_PAGE, OVERLAY_PAGE_WASM, REMOVED_TS_MAIN_PAGE,
};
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

/// 共享层不进前端资产的后缀（声明件、增量缓存、sourcemap、只有测试读的对拍向量）。
const SHARED_SKIP: [&str; 4] = [".d.ts", ".tsbuildinfo", ".map", "contract/vectors.js"];
/// 入口 HTML：最后覆盖（见 [`publish_stage`]）；`renderer/overlay.html` 是 TS 悬浮层页，根 `index.html` 是 WASM 主窗页、
/// 根 `overlay.html` 是 WASM 悬浮层试用页（r15 删 TS 主窗后两页恒有）。
const HOST_FILES: [&str; 3] = [OVERLAY_PAGE, MAIN_PAGE, OVERLAY_PAGE_WASM];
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

// ── TS 两棵树（批 5 删；r15 起只剩悬浮层） ───────────────────────────────────────

/// 旁路树里 TS 两棵树的相对 import 中解析不到、或越出 frontendDist 的（`<文件> → <说明符>`）。
fn import_problems(next_root: &Path) -> crate::Result<Vec<String>> {
    let re =
        util::js_re(r#"(?:^|[<ws>;(])(?:import|export)(?-u:\b)[^'"]*?from<ws>*['"](\.[^'"]+)['"]"#);
    let mut files = walk(&next_root.join("renderer"))?;
    files.extend(walk(&next_root.join("shared"))?);
    let next_str = next_root.to_string_lossy().into_owned();
    let mut missing = Vec::new();
    for file in files
        .iter()
        .filter(|f| f.to_string_lossy().ends_with(".js"))
    {
        let code = util::read_text(file)?;
        let from = rel_native(next_root, file);
        let dir = file.parent().unwrap_or(next_root);
        for caps in re.captures_iter(&code) {
            let spec = &caps[1];
            let target = normalize(&dir.join(spec));
            if !target.exists() {
                missing.push(format!("{from} → {spec}"));
            }
            if !target.to_string_lossy().starts_with(&next_str) {
                missing.push(format!("{from} → {spec}（越出 frontendDist）"));
            }
        }
    }
    Ok(missing)
}

/// 把 `dist/{renderer,shared}` 并进旁路树、TS 悬浮层页追加 CSP、反证 TS 主窗页不在、核相对 import。
fn stage_ts_trees(root: &Path, next_root: &Path) -> crate::Result<()> {
    let renderer_src = root.join("dist").join("renderer");
    let shared_src = root.join("dist").join("shared");
    for (label, dir) in [
        ("dist/renderer", &renderer_src),
        ("dist/shared", &shared_src),
    ] {
        if !dir.exists() {
            return Err(format!("缺少 {label}——先跑 npm run build").into());
        }
    }
    // 先在旁路目录装配并完整自检；live stage 在发布前始终保持可用。
    remove_dir_force(next_root)?;
    fs::create_dir_all(next_root)?;
    copy_tree(&renderer_src, &next_root.join("renderer"), &|_| true)?;
    copy_tree(&shared_src, &next_root.join("shared"), &|src| {
        let norm = src.to_string_lossy().replace('\\', "/");
        !SHARED_SKIP.iter().any(|ext| norm.ends_with(ext))
    })?;
    // TS 树里只剩悬浮层 / 独立面板页（r15 删 TS 主窗页）；主窗页另由 stage_hm_ui 过 stage_html
    let overlay = next_root.join(OVERLAY_PAGE);
    let html = stage_html(&util::read_text(&overlay)?)?;
    fs::write(overlay, html)?;
    if next_root.join(REMOVED_TS_MAIN_PAGE).exists() {
        return Err(format!(
            "dist/renderer 里又出现了 TS 主窗页 {REMOVED_TS_MAIN_PAGE}（r15 已删）——检查 scripts/copy-assets.mjs"
        )
        .into());
    }
    let missing = import_problems(next_root)?;
    if !missing.is_empty() {
        return Err(format!(
            "装配后仍有解析不到的相对 import（Tauri 资产协议会 404）:\n  {}",
            missing.join("\n  ")
        )
        .into());
    }
    Ok(())
}

// ── hm-ui 主窗页与悬浮层试用页 ───────────────────────────────────────────────────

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
            "[stage] {HM_UI_DIST} 比这些源旧：{}——装配进去的是上次构建的主窗，要最新的先跑 npm run build:ui",
            stale.join("、")
        );
    }
    Ok(())
}

/// 把 hm-ui 产物装配进旁路树根：按排除表跳过不进包的路径，其余原样拷贝；主窗页与悬浮层页（r14 试用，
/// [`OVERLAY_PAGE_WASM`]）各过 [`stage_html`] 后整体自检（悬浮层页按 [`HmUiEntry::Overlay`] 口径）。
/// `expect_csp` 给了就要求装配后两页的 CSP 都与它逐字相同。返回（装配数, 排除数）。
fn stage_hm_ui(
    dist_dir: &Path,
    next_root: &Path,
    expect_csp: Option<&str>,
) -> crate::Result<(usize, usize)> {
    let index_src = dist_dir.join(MAIN_PAGE);
    if !index_src.exists() {
        return Err(format!(
            "缺少 {}——主窗是 WASM（tauri.conf.json 主窗 url = {MAIN_PAGE}），先跑 npm run build:ui",
            index_src.display()
        )
        .into());
    }
    let rels: Vec<String> = walk(dist_dir)?
        .iter()
        .map(|f| rel_native(dist_dir, f))
        .collect();
    let plan = main_window::hm_ui_stage_plan(&rels);
    let ts_tree = util::js_re(r"^(renderer|shared)(/|$)");
    let clash: Vec<&str> = plan
        .keep
        .iter()
        .filter(|rel| ts_tree.is_match(rel))
        .map(String::as_str)
        .collect();
    if !clash.is_empty() {
        return Err(format!(
            "hm-ui 产物与 TS 树同名（会互相覆盖）:\n  {}",
            clash.join("\n  ")
        )
        .into());
    }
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
    // r14-ovl-trial：悬浮层试用页与主窗页同一做法（过 stage_html、CSP 与宿主逐字相同、引用与必需文件在位）
    let overlay = next_root.join(OVERLAY_PAGE_WASM);
    if !overlay.exists() {
        return Err(format!(
            "hm-ui 产物缺悬浮层页 {}（overlayEngine = \"wasm\" 时悬浮层窗口载它）——重跑 npm run build:ui",
            dist_dir.join(OVERLAY_PAGE_WASM).display()
        )
        .into());
    }
    let overlay_html = stage_html(&util::read_text(&overlay)?)?;
    fs::write(overlay, &overlay_html)?;
    let overlay_problems =
        main_window::hm_ui_page_problems(&overlay_html, &exists, expect_csp, HmUiEntry::Overlay);
    if !overlay_problems.is_empty() {
        return Err(format!(
            "hm-ui 悬浮层装配自检失败（{OVERLAY_PAGE_WASM}）:\n  {}",
            overlay_problems.join("\n  ")
        )
        .into());
    }
    Ok((plan.keep.len(), plan.skip.len()))
}

/// 装配 hm-ui（r15 起主窗只有 WASM，恒装；CSP 以 tauri.conf.json 的 `app.security.csp` 为准）。
fn stage_wasm_main(root: &Path, conf: &Value, next_root: &Path) -> crate::Result<(usize, usize)> {
    let dist_dir = normalize(&root.join(HM_UI_DIST));
    let host_csp = conf
        .get("app")
        .and_then(|app| app.get("security"))
        .and_then(|sec| sec.get("csp"))
        .and_then(Value::as_str)
        .ok_or("tauri.conf.json 缺 app.security.csp（WASM 主窗页的 CSP 要与它逐字相同）")?;
    warn_if_hm_ui_stale(root, &dist_dir)?;
    stage_hm_ui(&dist_dir, next_root, Some(host_csp))
}

pub fn run(_args: &[String]) -> crate::Result<ExitCode> {
    let root = util::repo_root()?;
    // 主窗页（tauri.conf.json 主窗 url）必须是 WASM 主窗：r15 起 TS 主窗已删，写回 renderer/index.html 直接报错
    let conf = main_window::read_tauri_conf(&root)?;
    main_window::assert_main_page(&main_window::main_window_url(&conf)?)?;
    let stage_root = normalize(&root.join(STAGE_DIR));
    let next_root = root
        .join("dist")
        .join(format!(".tauri-next-{}", std::process::id()));

    stage_ts_trees(&root, &next_root)?;
    // WASM 主窗（r13 w3-switch；r15 起是唯一的主窗）：hm-ui 产物装配到根（r14 起连同悬浮层试用页 / 悬浮层包）
    let (staged, skipped) = stage_wasm_main(&root, &conf, &next_root)?;

    // 禁止进包（IR2-H-16）：frontendDist 整棵进安装包，测试夹具 / 测试文件 / sourcemap 混进来要在构建期红
    let all: Vec<String> = walk(&next_root)?
        .iter()
        .map(|f| rel_native(&next_root, f).replace('\\', "/"))
        .collect();
    let forbidden = bundle_guard::forbidden_bundle_paths(&all);
    if !forbidden.is_empty() {
        return Err(format!(
            "dist/tauri 混进了不该进安装包的文件:\n  {}",
            forbidden.join("\n  ")
        )
        .into());
    }

    publish_stage(&next_root, &stage_root)?;
    remove_dir_force(&next_root)?;
    let files = walk(&stage_root)?.len();
    let detail = format!(
        "；主窗 WASM：hm-ui 装配 {staged} 个、排除 {skipped} 个，含悬浮层试用页 {OVERLAY_PAGE_WASM}"
    );
    println!("tauri frontend staged: {STAGE_DIR} ({files} files{detail})");
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js_consts;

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

    /// 同 overlayEngineTrial.test.ts「CSP 一致」：hm-ui 悬浮层页源码 CSP 与主窗页逐字相同、装配后等于宿主 CSP；
    /// 宿主 CSP 里 `'wasm-unsafe-eval'` 只在 script-src，且不放行 `'unsafe-eval'` / `'unsafe-inline'`；与 TS 悬浮层页相比
    /// 只多 script-src 的 `'wasm-unsafe-eval'`（放宽只落在 hm-ui 页上：页面 meta 与响应头取交集）。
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
        let ts = main_window::csp_of(&repo_text("src/renderer/overlay.html")).unwrap();
        let mut widened = parse_csp(&ts);
        for (name, tokens) in &mut widened {
            if name == "script-src" {
                tokens.push("'wasm-unsafe-eval'".to_string());
            }
        }
        assert_eq!(
            widened,
            parse_csp(&overlay),
            "hm-ui 悬浮层页只能比 TS 页多 script-src 的 'wasm-unsafe-eval'"
        );
    }

    /// 同 tauriBridge.test.ts 的两条 publishStage 用例与 overlayEngineTrial.test.ts 的发布用例（r15：TS 宿主页只剩
    /// `renderer/overlay.html`，入口另有根 `index.html` / `overlay.html`）。
    #[test]
    fn publish_overwrites_hosts_last_and_cleans_leftovers() {
        let tmp = TempDir::new("publish");
        let (next, live) = (tmp.0.join("next"), tmp.0.join("live"));
        put(&next, "renderer/overlay.html", "new-overlay");
        put(&next, "index.html", "new-index");
        put(&next, "shared/i18n.js", "new-js");
        put(&live, "renderer/overlay.html", "old-overlay");
        put(&live, "index.html", "old-index");
        put(&live, "stale.js", "stale");
        publish_stage(&next, &live).unwrap();
        assert_eq!(read(&live, "renderer/overlay.html"), "new-overlay");
        assert_eq!(read(&live, "index.html"), "new-index");
        assert_eq!(read(&live, "shared/i18n.js"), "new-js");
        assert!(!live.join("stale.js").exists());

        // r15 前留在 live 里的 TS 主窗页与上一版 hm-ui 产物被清掉；悬浮层试用页随入口最后发布
        let old_wasm = "hm-ui-0123456789abcdef_bg.wasm";
        let wasm = "hm-ui-fedcba9876543210_bg.wasm";
        put(&live, "renderer/index.html", "ts-index");
        put(&live, old_wasm, "old-wasm");
        put(&next, "index.html", "wasm-index");
        put(&next, "overlay.html", "wasm-overlay");
        put(&next, wasm, "wasm");
        publish_stage(&next, &live).unwrap();
        assert_eq!(read(&live, "index.html"), "wasm-index");
        assert_eq!(read(&live, "overlay.html"), "wasm-overlay");
        assert_eq!(read(&live, wasm), "wasm");
        assert!(
            !live.join("renderer/index.html").exists(),
            "r15 前装配的 TS 主窗页没清掉"
        );
        assert!(!live.join(old_wasm).exists(), "上一版 hm-ui 产物没清掉");
        assert_eq!(read(&live, "renderer/overlay.html"), "new-overlay");
        // 旁路树里没有 hm-ui 产物时，live 里的根页、悬浮层试用页与包都被清掉
        for rel in ["index.html", "overlay.html", wasm] {
            fs::remove_file(next.join(rel)).unwrap();
        }
        publish_stage(&next, &live).unwrap();
        for rel in ["index.html", "overlay.html", wasm] {
            assert!(!live.join(rel).exists(), "{rel} 没清掉");
        }
        assert_eq!(read(&live, "renderer/overlay.html"), "new-overlay");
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
        put(&next, "renderer/overlay.html", "ts-overlay");
        assert_eq!(stage_hm_ui(&dist, &next, Some(&host)).unwrap(), (14, 4));
        for rel in [
            "boot.js",
            JS,
            WASM,
            "styles/main.css",
            "icons.svg",
            "assets/skins/texture-1.jpg",
            OVERLAY_PAGE_WASM,
            "hm-ui-overlay.js",
            "hm-ui-overlay_bg.wasm",
            "styles/components-overlay.css",
        ] {
            assert!(next.join(rel).exists(), "{rel} 没装进来");
        }
        for rel in ["fixtures", "samples", "locales", ".stage"] {
            assert!(!next.join(rel).exists(), "{rel} 不该进包");
        }
        assert_eq!(
            read(&next, "renderer/overlay.html"),
            "ts-overlay",
            "TS 悬浮层页被覆盖了"
        );
        let staged = read(&next, "index.html");
        assert!(staged.contains(&format!("content=\"{host}\"")));
        // 悬浮层页：CSP 换成宿主那份、data-entry 照旧，其余逐字是源码
        let overlay = read(&next, OVERLAY_PAGE_WASM);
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
        assert!(err_of(&[OVERLAY_PAGE_WASM], None, 0).contains("缺悬浮层页"));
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
        .contains("npm run build:ui"));
        // 产物里出现与 TS 树同名的目录即红
        put(&dist, "renderer/x.js", "");
        assert!(err(stage_hm_ui(&dist, &tmp.0.join("next5"), None)).contains("与 TS 树同名"));
    }

    /// r15：TS 树只过悬浮层页；TS 主窗页回到 dist/renderer 即红（同 JS `main()` 的反证）。
    #[test]
    fn ts_trees_stage_only_the_overlay_page_and_reject_the_removed_main_page() {
        let tmp = TempDir::new("ts-trees");
        let (root, next) = (tmp.0.join("repo"), tmp.0.join("next"));
        let page = "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'self'\" />";
        put(&root, "dist/renderer/overlay.html", page);
        put(
            &root,
            "dist/renderer/js/overlay.js",
            "import { t } from '../../shared/i18n.js';\nvoid t;\n",
        );
        put(&root, "dist/shared/i18n.js", "export const t = 1;\n");
        put(
            &root,
            "dist/shared/i18n.d.ts",
            "export declare const t: number;\n",
        );
        stage_ts_trees(&root, &next).unwrap();
        assert!(read(&next, "renderer/overlay.html").contains("connect-src 'self' ipc:"));
        assert!(!next.join("shared/i18n.d.ts").exists());
        put(&root, "dist/renderer/index.html", page);
        let err = stage_ts_trees(&root, &next).unwrap_err().to_string();
        assert_eq!(
            err,
            "dist/renderer 里又出现了 TS 主窗页 renderer/index.html（r15 已删）——检查 scripts/copy-assets.mjs"
        );
    }

    #[test]
    fn relative_imports_must_resolve_inside_the_stage() {
        let tmp = TempDir::new("imports");
        let next = tmp.0.join("next");
        put(
            &next,
            "renderer/js/overlay.entry.js",
            "import { start } from './overlay.js';\nstart();\n",
        );
        put(
            &next,
            "renderer/js/overlay.js",
            "import { t } from '../../shared/i18n.js';\nexport { x } from \"./gone.js\";\nexport function start() {}\n",
        );
        put(
            &next,
            "shared/i18n.js",
            "import '../renderer/x.js';\nexport const t = 1;\n",
        );
        put(
            &next,
            "shared/out.js",
            "export * from '../../outside.js';\n",
        );
        put(&tmp.0, "outside.js", "");
        put(
            &next,
            "renderer/readme.txt",
            "import { a } from './nope.js';",
        );
        let got = import_problems(&next).unwrap();
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(
            got,
            [
                format!("renderer{sep}js{sep}overlay.js → ./gone.js"),
                format!("shared{sep}out.js → ../../outside.js（越出 frontendDist）"),
            ]
        );
    }

    /// 常量与 `scripts/stage-tauri-frontend.mjs` 同值（同 r13-xtask ③）。
    #[test]
    fn constants_match_js() {
        let js = js_consts::script("stage-tauri-frontend.mjs");
        assert_eq!(js_consts::string(&js, "STAGE_DIR"), STAGE_DIR);
        assert_eq!(js_consts::string_list(&js, "SHARED_SKIP"), SHARED_SKIP);
        assert_eq!(
            js_consts::string_list(&js, "HOST_FILES"),
            &HOST_FILES[..1],
            "后两项是 MAIN_PAGE / OVERLAY_PAGE_WASM"
        );
        assert_eq!(
            js_consts::rhs(&js, "HOST_FILES").trim(),
            "['renderer/overlay.html', MAIN_PAGE, OVERLAY_PAGE_WASM]"
        );
        let flat: Vec<&str> = TAURI_CSP_ADDITIONS
            .iter()
            .flat_map(|(name, tokens)| std::iter::once(*name).chain(tokens.iter().copied()))
            .collect();
        assert_eq!(js_consts::string_list(&js, "TAURI_CSP_ADDITIONS"), flat);
        for rel in HM_UI_SOURCES {
            assert!(js.contains(&format!("'{rel}',")), "stale 源清单变了：{rel}");
        }
        for needle in [
            "tauri frontend staged: ${STAGE_DIR} (${files} files${detail})",
            "`；主窗 WASM：hm-ui 装配 ${hmUi.staged} 个、排除 ${hmUi.skipped} 个，含悬浮层试用页 ${OVERLAY_PAGE_WASM}`",
            "`hm-ui 产物缺悬浮层页 ${path.join(distDir, OVERLAY_PAGE_WASM)}（overlayEngine = \"wasm\" 时悬浮层窗口载它）` +",
            "'——重跑 npm run build:ui',",
            "`hm-ui 悬浮层装配自检失败（${OVERLAY_PAGE_WASM}）:\\n  ${overlayProblems.join('\\n  ')}`,",
            "`缺少 ${label}——先跑 npm run build`",
            "\n  assertMainPage(mainWindowUrl(conf));\n",
            "const file = path.join(nextRoot, OVERLAY_PAGE);",
            "`dist/renderer 里又出现了 TS 主窗页 ${REMOVED_TS_MAIN_PAGE}（r15 已删）——检查 scripts/copy-assets.mjs`",
            "/(?:^|[\\s;(])(?:import|export)\\b[^'\"]*?from\\s*['\"](\\.[^'\"]+)['\"]/g",
        ] {
            assert!(
                js.contains(needle),
                "stage-tauri-frontend.mjs 变了：{needle}"
            );
        }
    }
}
