//! `scripts/verify-production-build.mjs` 的移植（r14-xtask-verify）：生产构建自检（`npm run build` 末步，在
//! stage-tauri 之前跑）。
//!
//! 逐节照抄 JS 版，顺序、判据与报错文本相同（理由全文见其头注释）。遇到第一处不合格即失败（JS 是第一条
//! `assert` 抛出）：
//! 1. 清单：package.json / package-lock.json 一致、没有生产依赖；版本号三方一致（[`versions`]）；
//! 2. 内置卡库快照在位且不超过 3 MiB；
//! 3. Windows 安装器形状：`embedBootstrapper`，NSIS 卸载钩子在勾选时删 `$APPDATA\HearthMate`；
//! 4. 随包资源：`bundle.resources` 的源都在、禁止进包（[`bundle_guard`]）、`data/` 与 `locales/` 的版本库文件逐个
//!    按同名路径进包（拿不到 git 时退回整目录扫描）；
//! 5. 许可与声明：LICENSE / NOTICE / THIRD-PARTY-NOTICES.txt 随包且声明与 Cargo.lock 同步（[`notices`]）；
//! 6. TS 两棵产物树与源码树一一对应、关键入口在位、没有 `dist/main`、相对 import 可解析、两份 TS 页只引各自入口；
//! 7. 主窗：开关取值、三份 CSP 同源、hm-ui 悬浮层页源码 CSP 与主窗页源码逐字相同；主窗是 WASM 时核 hm-ui 产物
//!    （主窗页与悬浮层页各自自检、wasm 文件头 `\0asm`、胶水 JS 的缺省导出）。
//!
//! **批 5 去 TS 时**：第 1 节的 package*.json 两段、第 6 节整节、第 7 节里与 TS 页 CSP 的那一比随 TS 渲染层删除
//! （届时提示文本里的 `npm run build:ui` 改成 `cargo xtask build-ui`）。迁移期两版并存，文本与 JS 版逐字相同。
//!
//! 路径一律按 Node `path.posix` 的字面口径拼接与规范化（不解析符号链接、保留尾部 `/`），报错里的仓库相对路径用 `/`。
//!
//! **共用库的本地副本**：本包与 fix14-compile（把 r14-ovl-trial 移植进 `stage-tauri` 与共用库）并行，按编排者要求
//! 不改 `main_window.rs` / `bundle_guard.rs` / `stage_tauri.rs`。下面这些是 JS 同名函数 / 常量的本地副本，合并时收拢到
//! 共用库：[`csp_add_token`]（`cspAddToken`）、[`tauri_csp`] 与 `TAURI_CSP_ADDITIONS`（`stage_tauri` 里是私有的）、
//! [`entry_refs`] / [`page_problems`]（`hmUiEntryRefs` / `hmUiPageProblems`，多了 `data-entry` 与悬浮层页口径）、
//! `HM_UI_INDEX_SRC` / `HM_UI_OVERLAY_SRC` / `OVERLAY_PAGE_WASM` / `HM_UI_OVERLAY_REQUIRED` / `*_JS_RE` / `*_WASM_RE`。
//!
//! 用法：`cargo xtask verify-production-build`（参数忽略，同 JS 版）。
//! 与 JS 版的差别：失败时打印 `[xtask verify-production-build] <原因>`（JS 打未捕获的 `AssertionError` / `Error` 的
//! 栈），退出码同为 1。

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use super::{notices, versions};
use crate::bundle_guard;
use crate::main_window::{self, MainBuild, HM_UI_DIST, HM_UI_REQUIRED, MAIN_PAGE_WASM};
use crate::util;

/// tauri 配置所在目录（相对仓库根；`bundle.resources` 与 `installerHooks` 相对它）。
const TAURI_CONF_DIR: &str = "crates/hm-app";
/// 内置卡库快照的体积上限。
const CARDS_SNAPSHOT_MAX_BYTES: u64 = 3 * 1024 * 1024;
/// 内置卡库快照的语言（JS 的循环顺序）。
const SNAPSHOT_LOCALES: [&str; 2] = ["zhCN", "enUS"];
/// 唯一允许的直接开发依赖（bgTribes 测试的交叉核对源）。
const REFERENCE_DATA: &str = "@firestone-hs/reference-data";
/// hm-app / hm-data 按文件名去读的随包资源（另点名：文件被误删时报错更可读）。
const RUNTIME_RESOURCES: [&str; 15] = [
    "data/cards-snapshot-zhCN.json.gz",
    "data/cards-snapshot-enUS.json.gz",
    "data/archetypes.json",
    "data/related-cards.json",
    "data/meta-stats.json",
    "data/firestone-pack.json",
    "data/rules/secrets.json",
    "data/rules/genPool.json",
    "data/rules/deckAffect.json",
    "data/rules/deckModel.json",
    "data/rules/specialCounters.json",
    "data/rules/oracles.json",
    "data/rules/poolRules.json",
    "locales/zh-CN.json",
    "locales/en-US.json",
];
/// 随包的许可与声明（关于页从资源根目录读）。
const LICENSE_FILES: [&str; 3] = ["LICENSE", "NOTICE", notices::THIRD_PARTY_NOTICES];

/// 一棵 TS 产物树（`scripts/lib/buildTree.mjs` 的 `BUILD_TREES`）：`exclude` 是源码相对路径的排除前缀。
struct BuildTree {
    src: &'static str,
    out: &'static str,
    esm: bool,
    exclude: Option<&'static str>,
}

const BUILD_TREES: [BuildTree; 2] = [
    // generated/ 是 `cargo test -p hm-app --test ts_contract` 写出的契约对照件（未入版本库），tsconfig 同样跳过
    BuildTree {
        src: "src/shared",
        out: "dist/shared",
        esm: true,
        exclude: Some("generated/"),
    },
    BuildTree {
        src: "src/renderer/src",
        out: "dist/renderer/js",
        esm: true,
        exclude: None,
    },
];
/// ESM 树里解析不到的说明符附的说明。
const ESM_HINT: &str = "（ESM 树：说明符必须带扩展名、原样存在）";

/// 结构断言之外的显式点名（相对仓库根, 称呼）。
const KEY_ENTRIES: [(&str, &str); 12] = [
    ("dist/renderer/index.html", "主窗口 HTML"),
    ("dist/renderer/overlay.html", "overlay HTML"),
    (
        "dist/renderer/js/app.entry.js",
        "主窗口入口脚本（index.html 引用）",
    ),
    ("dist/renderer/js/app.js", "主窗口脚本"),
    (
        "dist/renderer/js/overlay.entry.js",
        "overlay 入口脚本（overlay.html 引用）",
    ),
    ("dist/renderer/js/overlay.js", "overlay 脚本"),
    (
        "dist/renderer/styles/tokens.css",
        "设计令牌（两个宿主都先引它，缺了整套界面退回无样式）",
    ),
    (
        "dist/renderer/styles/components-main.css",
        "主窗组件层（index.html 在 main.css 之前引）",
    ),
    (
        "dist/renderer/styles/components-overlay.css",
        "悬浮层组件层（overlay.html 在 overlay.css 之前引）",
    ),
    ("dist/renderer/styles/main.css", "主窗口样式"),
    ("dist/renderer/styles/overlay.css", "overlay 样式"),
    ("dist/shared/package.json", "共享目录 ESM 标记"),
];
/// 每个 TS 宿主页恰好引用它自己的入口（D1-14）。
const HTML_ENTRY: [(&str, &str); 2] = [
    ("dist/renderer/index.html", "./js/app.entry.js"),
    ("dist/renderer/overlay.html", "./js/overlay.entry.js"),
];

// ── 共用库的本地副本（见模块注释） ──────────────────────────────────────────────

/// hm-ui 主窗页的源码（CSP meta 的源头；`mainWindow.mjs` 的 `HM_UI_INDEX_SRC`）。
const HM_UI_INDEX_SRC: &str = "crates/hm-ui/index.html";
/// hm-ui 悬浮层页的源码（trunk copy-file 原样拷进 dist；`HM_UI_OVERLAY_SRC`）。
const HM_UI_OVERLAY_SRC: &str = "crates/hm-ui/overlay.html";
/// r14 悬浮层试用页（相对 frontendDist 根；`OVERLAY_PAGE_WASM`）。
const OVERLAY_PAGE_WASM: &str = "overlay.html";
/// 悬浮层页运行期按相对路径取的文件（`HM_UI_OVERLAY_REQUIRED`）：（路径, 用途）。
const HM_UI_OVERLAY_REQUIRED: [(&str, &str); 5] = [
    ("styles/tokens.css", "设计令牌（boot.rs 插入）"),
    (
        "styles/components-overlay.css",
        "悬浮层组件层（boot.rs 插入）",
    ),
    ("styles/overlay.css", "悬浮层样式（boot.rs 插入）"),
    ("icons.svg", "图标 sprite（boot.js / boot.rs 注入）"),
    (
        "assets/skins/texture-1.jpg",
        "皮肤内置纹理（skin.rs asset_url）",
    ),
];
/// 主窗包 / 悬浮层包胶水 JS 与 wasm 的文件名，引导脚本的文件名（正则源码与 JS 相同，`\/` 写成 `/`）。
const MAIN_JS_RE: &str = r"(^|/)hm-ui(-[0-9a-f]+)?\.js$";
const MAIN_WASM_RE: &str = r"(^|/)hm-ui(-[0-9a-f]+)?_bg\.wasm$";
const OVERLAY_JS_RE: &str = r"(^|/)hm-ui-overlay\.js$";
const OVERLAY_WASM_RE: &str = r"(^|/)hm-ui-overlay_bg\.wasm$";
const BOOT_JS_RE: &str = r"(^|/)boot\.js$";
/// `data-entry` 不带时报错里的写法。
const NO_ENTRY: &str = "（不带）";

/// Tauri 下必须追加的 CSP 来源（`stage-tauri-frontend.mjs` 的 `TAURI_CSP_ADDITIONS`，键序即 JS 对象的键序）。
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

/// 产物里相对模块说明符（静态 import / 动态 import() / require()；`buildTree.mjs` 的 `SPEC_RE`）。
static SPEC_RE: LazyLock<Regex> = LazyLock::new(|| {
    util::js_re(
        r#"(?:(?-u:\b)from<ws>*|(?-u:\b)import<ws>*|(?-u:\b)import<ws>*\(<ws>*|(?-u:\b)require<ws>*\(<ws>*)['"](\.{1,2}/[^'"]*)['"]"#,
    )
});

pub fn run(_args: &[String]) -> crate::Result<ExitCode> {
    let root = root_str(&util::repo_root()?);
    let build = verify(&root)?;
    let label = match build {
        MainBuild::Wasm => "WASM",
        MainBuild::Ts => "TS",
    };
    println!("production build manifest verified（主窗 {label}）");
    Ok(ExitCode::SUCCESS)
}

/// 全部检查（JS 的模块顶层，逐节）；返回主窗构建。
fn verify(root: &str) -> crate::Result<MainBuild> {
    check_manifest(root)?;
    check_snapshots(root)?;
    check_installer(root)?;
    let conf = read_json(root, main_window::TAURI_CONF)?;
    let resources = resource_map(root, &conf)?;
    check_forbidden(root, &resources)?;
    check_runtime_resources(root, &resources)?;
    check_licenses(root, &resources)?;
    check_build_trees(root)?;
    check_entries(root)?;
    check_imports(root)?;
    check_html_entries(root)?;
    check_main_window(root, &conf)
}

// ── 小件：路径（Node `path.posix` 口径）、读文件、JS 值语义 ─────────────────────

/// `path.posix.normalize`：按字面消去 `.` / `..` 与重复的 `/`，保留尾部 `/`；绝对路径不越过根。
fn normalize(p: &str) -> String {
    if p.is_empty() {
        return ".".to_string();
    }
    let absolute = p.starts_with('/');
    let trailing = p.ends_with('/');
    let mut segs: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if segs.last().is_some_and(|last| *last != "..") {
                    segs.pop();
                } else if !absolute {
                    segs.push("..");
                }
            }
            other => segs.push(other),
        }
    }
    let mut out = segs.join("/");
    if out.is_empty() {
        return match (absolute, trailing) {
            (true, _) => "/".to_string(),
            (false, true) => "./".to_string(),
            (false, false) => ".".to_string(),
        };
    }
    if trailing {
        out.push('/');
    }
    if absolute {
        format!("/{out}")
    } else {
        out
    }
}

/// `path.posix.join(a, b)`：空段跳过，再规范化。
fn join(a: &str, b: &str) -> String {
    let parts: Vec<&str> = [a, b].into_iter().filter(|s| !s.is_empty()).collect();
    normalize(&parts.join("/"))
}

/// `path.posix.dirname`（输入是规范化后的路径）。
fn dirname(p: &str) -> &str {
    match p.trim_end_matches('/').rfind('/') {
        Some(0) => "/",
        Some(i) => &p[..i],
        None => ".",
    }
}

/// `path.posix.relative(from, to)`（两者都是规范化后的绝对路径）。
fn relative(from: &str, to: &str) -> String {
    let f: Vec<&str> = from.split('/').filter(|s| !s.is_empty()).collect();
    let t: Vec<&str> = to.split('/').filter(|s| !s.is_empty()).collect();
    let common = f.iter().zip(&t).take_while(|(a, b)| a == b).count();
    let mut out: Vec<&str> = vec![".."; f.len() - common];
    out.extend(&t[common..]);
    out.join("/")
}

/// 仓库根 → `/` 分隔、无尾部 `/` 的绝对路径串（Windows 的 `\` 换成 `/`，std::fs 照样认）。
fn root_str(root: &Path) -> String {
    let s = normalize(&root.to_string_lossy().replace('\\', "/"));
    if s.len() > 1 {
        s.trim_end_matches('/').to_string()
    } else {
        s
    }
}

/// `existsSync`（任何错误都算不存在）。
fn exists(p: &str) -> bool {
    Path::new(p).exists()
}

/// `readFileSync(p, 'utf8')`。
fn read(p: &str) -> crate::Result<String> {
    util::read_text(Path::new(p))
}

/// `JSON.parse(readFileSync(path.join(root, rel), 'utf8'))`。
fn read_json(root: &str, rel: &str) -> crate::Result<Value> {
    let path = join(root, rel);
    serde_json::from_str(&read(&path)?).map_err(|err| format!("{path} 不是合法 JSON：{err}").into())
}

/// 目录下的全部文件（递归、跟随符号链接、同层按字节序，同 JS 的 `walk`）；目录不存在返回空。
fn walk(dir: &str) -> crate::Result<Vec<String>> {
    let mut out = Vec::new();
    if exists(dir) {
        walk_into(dir, &mut out)?;
    }
    Ok(out)
}

fn walk_into(dir: &str, out: &mut Vec<String>) -> crate::Result<()> {
    for name in util::sorted_dir_names(Path::new(dir))? {
        let full = join(dir, &name);
        if fs::metadata(&full)?.is_dir() {
            walk_into(&full, out)?;
        } else {
            out.push(full);
        }
    }
    Ok(())
}

/// 保序去重（JS `new Set([...])` 的迭代序）。
fn unique(items: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    items
        .into_iter()
        .filter(|s| seen.insert(s.clone()))
        .collect()
}

/// 条件不成立即以 `msg` 失败（JS `assert.*` 抛出）。
fn ensure(ok: bool, msg: impl FnOnce() -> String) -> crate::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(msg().into())
    }
}

/// `root.key`：`root` 是 `JSON.parse` 的结果，`null` 上取属性是 TypeError，其余非对象取不到（undefined）。
fn prop<'a>(root: &'a Value, key: &str) -> crate::Result<Option<&'a Value>> {
    if root.is_null() {
        return Err(format!("Cannot read properties of null (reading '{key}')").into());
    }
    Ok(root.get(key))
}

/// `v?.key`。
fn opt<'a>(v: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    v.and_then(|v| v.get(key))
}

/// `a === b`（两份独立解析出来的值：对象 / 数组永远不全等；`None` 即 undefined）。
fn strict_eq(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) | (Some(Value::Null), Some(Value::Null)) => true,
        (Some(Value::Bool(x)), Some(Value::Bool(y))) => x == y,
        (Some(Value::Number(x)), Some(Value::Number(y))) => {
            matches!((x.as_f64(), y.as_f64()), (Some(x), Some(y)) if x == y)
        }
        (Some(Value::String(x)), Some(Value::String(y))) => x == y,
        _ => false,
    }
}

/// JS 真值。
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

/// `Object.keys(v ?? {}).length > 0`（字符串 / 数组按下标算键）。
fn has_keys(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Object(map)) => !map.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::String(s)) => !s.is_empty(),
        _ => false,
    }
}

/// Node `path.join` 收到非字符串参数时 `ERR_INVALID_ARG_TYPE` 的正文。
fn invalid_path_arg(v: Option<&Value>) -> String {
    let received = match v {
        Some(Value::Number(n)) => format!(
            "type number ({})",
            util::js_number_string(n.as_f64().unwrap_or(f64::NAN))
        ),
        Some(Value::Bool(b)) => format!("type boolean ({b})"),
        Some(Value::Array(_)) => "an instance of Array".to_string(),
        Some(Value::Object(_)) => "an instance of Object".to_string(),
        Some(Value::String(_)) | Some(Value::Null) | None => "undefined".to_string(),
    };
    format!("The \"path\" argument must be of type string. Received {received}")
}

/// 正则片段：ASCII 字母按 JS 非 Unicode 模式的 `i` 标志展开成 `[aA]`（同 `main_window` 的私有 `ascii_ci`）。
fn ascii_ci(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphabetic() {
                format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase())
            } else {
                regex::escape(&c.to_string())
            }
        })
        .collect()
}

/// JS 模板串里 `${x}` 对 `string | null` 的写法：`null` 打成 `null`。
fn js_opt(v: Option<&str>) -> &str {
    v.unwrap_or("null")
}

// ── 1. 清单一致性 ──────────────────────────────────────────────────────────────

fn check_manifest(root: &str) -> crate::Result<()> {
    let pkg = read_json(root, "package.json")?;
    let lock = read_json(root, "package-lock.json")?;
    let root_lock = opt(prop(&lock, "packages")?, "");
    ensure(
        strict_eq(prop(&lock, "version")?, prop(&pkg, "version")?),
        || "package-lock 顶层版本必须与 package.json 一致".to_string(),
    )?;
    ensure(
        strict_eq(opt(root_lock, "version"), prop(&pkg, "version")?),
        || "package-lock 根包版本必须与 package.json 一致".to_string(),
    )?;
    // TD-04：运行时是 Tauri 的 WebView + Rust 宿主，node_modules 不进安装包，生产依赖应为零
    ensure(!has_keys(prop(&pkg, "dependencies")?), || {
        "package.json 不应再有生产依赖（node_modules 不进 Tauri 安装包）".to_string()
    })?;
    ensure(!has_keys(opt(root_lock, "dependencies")), || {
        "package-lock 根包不应再有生产依赖".to_string()
    })?;
    let pkg_ref = opt(prop(&pkg, "devDependencies")?, REFERENCE_DATA);
    ensure(truthy(pkg_ref), || {
        "reference-data 应在 devDependencies（bgTribes 测试的交叉核对源）".to_string()
    })?;
    ensure(
        strict_eq(
            opt(opt(root_lock, "devDependencies"), REFERENCE_DATA),
            pkg_ref,
        ),
        || "reference-data 必须是同步到 lockfile 的直接开发依赖".to_string(),
    )?;
    ensure(
        strict_eq(
            opt(opt(root_lock, "engines"), "node"),
            opt(prop(&pkg, "engines")?, "node"),
        ),
        || "Node engines 必须同步到 lockfile".to_string(),
    )?;
    // EN-11：三处版本号（安装包 / 启动日志 / 更新检查各读一处）必须一致
    let sources = versions::read_sources_in(Path::new(root))?;
    ensure(
        versions::version_mismatches(&sources, None)?.is_empty(),
        || "版本号三方不一致".to_string(),
    )
}

// ── 2. 内置卡库快照（D1）：文件在位且没有悄悄撑大安装包 ─────────────────────────

fn check_snapshots(root: &str) -> crate::Result<()> {
    for locale in SNAPSHOT_LOCALES {
        let snapshot = join(root, &format!("data/cards-snapshot-{locale}.json.gz"));
        ensure(exists(&snapshot), || {
            format!(
                "缺内置卡库快照 data/cards-snapshot-{locale}.json.gz（生成器已随 src/main 归档，\
                 Rust 侧的读写口径在 hm-data::cards::snapshot）"
            )
        })?;
        let bytes = fs::metadata(snapshot)?.len();
        ensure(bytes > 0 && bytes <= CARDS_SNAPSHOT_MAX_BYTES, || {
            format!("内置卡库快照 {locale} 体积 {bytes} 字节超出 {CARDS_SNAPSHOT_MAX_BYTES}")
        })?;
    }
    Ok(())
}

// ── 3. Windows 安装器形状（E1-11 / F2-17） ─────────────────────────────────────

fn check_installer(root: &str) -> crate::Result<()> {
    let conf = read_json(root, main_window::TAURI_CONF)?;
    // `bundle?.windows ?? {}`：取不到时后面的 `?.` 一律 undefined
    let win = opt(prop(&conf, "bundle")?, "windows");
    ensure(
        opt(opt(win, "webviewInstallMode"), "type").and_then(Value::as_str)
            == Some("embedBootstrapper"),
        || {
            "tauri.conf.json 的 bundle.windows.webviewInstallMode 必须是 embedBootstrapper（D-17）"
                .to_string()
        },
    )?;
    let hooks = opt(opt(win, "nsis"), "installerHooks");
    ensure(truthy(hooks), || {
        "tauri.conf.json 缺 bundle.windows.nsis.installerHooks（F2-17 卸载删数据）".to_string()
    })?;
    let Some(Value::String(hooks)) = hooks else {
        return Err(invalid_path_arg(hooks).into());
    };
    let hooks_path = join(&join(root, TAURI_CONF_DIR), hooks);
    ensure(exists(&hooks_path), || {
        format!("installerHooks 指向的文件不存在: {hooks}")
    })?;
    let re = util::js_re(
        r#"NSIS_HOOK_POSTUNINSTALL(?s:.)*\$DeleteAppDataCheckboxState(?s:.)*RmDir /r "\$APPDATA\\HearthMate""#,
    );
    ensure(re.is_match(&read(&hooks_path)?), || {
        r"installerHooks 必须在勾选删除数据时删 $APPDATA\HearthMate".to_string()
    })
}

// ── 4. 随包资源（EN-01）与禁止进包（IR2-H-16） ─────────────────────────────────

/// `bundle.resources` 的一条：源（仓库相对、`/` 分隔、已规范化）→ 包内路径（去掉尾部 `/`）。
struct Resource {
    src_rel: String,
    dest: String,
}

fn resource_map(root: &str, conf: &Value) -> crate::Result<Vec<Resource>> {
    let Some(Value::Object(map)) = opt(prop(conf, "bundle")?, "resources") else {
        return Err("tauri.conf.json 的 bundle.resources 必须是 { 源路径: 包内路径 } 映射".into());
    };
    resource_entries(root, map)
}

/// `Object.entries(resources).map(…)`：键序同 JS（数组下标形式的键在前）。
fn resource_entries(root: &str, map: &Map<String, Value>) -> crate::Result<Vec<Resource>> {
    let mut out = Vec::new();
    for src in util::js_object_keys(map) {
        let src_rel = join(TAURI_CONF_DIR, &src.replace('\\', "/"));
        ensure(exists(&join(root, &src_rel)), || {
            format!("bundle.resources 的源不存在: {src}")
        })?;
        let dest = util::js_value_string(map.get(src).unwrap_or(&Value::Null));
        out.push(Resource {
            src_rel,
            dest: dest.trim_end_matches('/').to_string(),
        });
    }
    Ok(out)
}

/// 映射的源 / 包内路径、以及目录型资源下的每个文件，都不得是测试夹具、测试文件、测试目录或 sourcemap。
fn check_forbidden(root: &str, resources: &[Resource]) -> crate::Result<()> {
    let mut candidates: Vec<String> = Vec::new();
    for r in resources {
        candidates.push(r.src_rel.clone());
        candidates.push(r.dest.clone());
        let abs = join(root, &r.src_rel);
        if fs::metadata(&abs)?.is_dir() {
            candidates.extend(walk(&abs)?.iter().map(|f| relative(root, f)));
        }
    }
    let forbidden = bundle_guard::forbidden_bundle_paths(&candidates);
    ensure(forbidden.is_empty(), || {
        format!(
            "bundle.resources 混进了不该进安装包的文件:\n  {}",
            forbidden.join("\n  ")
        )
    })
}

/// 仓库相对路径 → 打进包里的相对路径（未覆盖返回 None）。
fn bundled_path_of(resources: &[Resource], repo_rel: &str) -> Option<String> {
    for r in resources {
        if repo_rel == r.src_rel {
            return Some(r.dest.clone());
        }
        if let Some(rest) = repo_rel.strip_prefix(&format!("{}/", r.src_rel)) {
            return Some(format!("{}/{rest}", r.dest));
        }
    }
    None
}

/// 版本库跟踪的 `dir` 下文件（`git ls-files -z -- <dir>`，cwd 为仓库根）；拿不到 git（源码包构建）时退回整目录扫描。
/// 同 `execFileSync` 不给 stdio：git 的 stderr 原样转写到本进程 stderr（成功、失败都转）。
fn tracked_under(root: &str, dir: &str) -> crate::Result<Vec<String>> {
    let output = Command::new("git")
        .args(["ls-files", "-z", "--", dir])
        .current_dir(root)
        .stdin(Stdio::null())
        .output();
    if let Ok(out) = output {
        eprint!("{}", String::from_utf8_lossy(&out.stderr));
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout)
                .split('\0')
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect());
        }
    }
    Ok(walk(&join(root, dir))?
        .iter()
        .map(|f| relative(root, f))
        .collect())
}

/// `data/` 与 `locales/` 下的每个版本库文件（另加点名的运行期资源）都要按**同名**包内路径进 bundle.resources。
fn check_runtime_resources(root: &str, resources: &[Resource]) -> crate::Result<()> {
    let mut files: Vec<String> = RUNTIME_RESOURCES.iter().map(|s| (*s).to_string()).collect();
    files.extend(tracked_under(root, "data")?);
    files.extend(tracked_under(root, "locales")?);
    for repo_rel in unique(files) {
        ensure(exists(&join(root, &repo_rel)), || {
            format!("运行期资源缺失: {repo_rel}")
        })?;
        let Some(bundled) = bundled_path_of(resources, &repo_rel).filter(|b| !b.is_empty()) else {
            return Err(format!(
                "{repo_rel} 没有进 tauri.conf.json 的 bundle.resources（安装版会缺这份数据）"
            )
            .into());
        };
        ensure(bundled == repo_rel, || {
            format!("{repo_rel} 在包内的路径必须与仓库相对路径一致（实为 {bundled}）")
        })?;
    }
    Ok(())
}

// ── 5. 许可与声明（E1-12） ─────────────────────────────────────────────────────

fn check_licenses(root: &str, resources: &[Resource]) -> crate::Result<()> {
    for file in LICENSE_FILES {
        ensure(exists(&join(root, file)), || {
            format!("缺 {file}（安装包必须附许可与声明，E1-12）")
        })?;
        ensure(
            bundled_path_of(resources, file).as_deref() == Some(file),
            || {
                format!(
                    "{file} 必须经 tauri.conf.json 的 bundle.resources 打进安装包资源根目录（关于页从这里读）"
                )
            },
        )?;
    }
    let notices_text = read(&join(root, notices::THIRD_PARTY_NOTICES))?;
    let cargo_lock = read(&join(root, "Cargo.lock"))?;
    let problems = notices::lock_sync_problems(&notices_text, &cargo_lock)?;
    ensure(problems.is_empty(), || problems.join("\n"))
}

// ── 6. TS 产物树（E-03）、关键入口、相对 import、宿主页入口（批 5 整节删） ─────────

/// 源码相对路径 → 期望的 .js 产物相对路径（`.d.ts` 与排除前缀不产 .js；`expectedProducts`）。
fn expected_products(tree: &BuildTree, sources: &[String]) -> Vec<String> {
    sources
        .iter()
        .filter(|rel| !rel.ends_with(".d.ts") && !tree.exclude.is_some_and(|p| rel.starts_with(p)))
        .filter_map(|rel| rel.strip_suffix(".ts"))
        .map(|stem| format!("{stem}.js"))
        .collect()
}

fn check_build_trees(root: &str) -> crate::Result<()> {
    for tree in &BUILD_TREES {
        let src_root = join(root, tree.src);
        let out_root = join(root, tree.out);
        let sources: Vec<String> = walk(&src_root)?
            .iter()
            .map(|f| relative(&src_root, f))
            .filter(|f| f.ends_with(".ts"))
            .collect();
        let expected = unique(expected_products(tree, &sources));
        let actual = unique(
            walk(&out_root)?
                .iter()
                .map(|f| relative(&out_root, f))
                .filter(|f| f.ends_with(".js"))
                .collect(),
        );
        let expected_set: HashSet<&str> = expected.iter().map(String::as_str).collect();
        let actual_set: HashSet<&str> = actual.iter().map(String::as_str).collect();
        let missing: Vec<&str> = expected
            .iter()
            .map(String::as_str)
            .filter(|f| !actual_set.contains(f))
            .collect();
        let zombies: Vec<&str> = actual
            .iter()
            .map(String::as_str)
            .filter(|f| !expected_set.contains(f))
            .collect();
        ensure(missing.is_empty(), || {
            format!("{} 缺少源文件对应的产物: {}", tree.out, missing.join(", "))
        })?;
        ensure(zombies.is_empty(), || {
            format!(
                "{} 存在无源文件的僵尸产物（测试 / 已删模块残留）: {}",
                tree.out,
                zombies.join(", ")
            )
        })?;
        ensure(expected.len() == actual.len(), || {
            format!(
                "{} 产物数 {} != 源文件数 {}",
                tree.out,
                actual.len(),
                expected.len()
            )
        })?;
    }
    Ok(())
}

fn check_entries(root: &str) -> crate::Result<()> {
    for (rel, description) in KEY_ENTRIES {
        ensure(exists(&join(root, rel)), || {
            format!("生产构建缺少{description}")
        })?;
    }
    ensure(!exists(&join(root, "dist/main")), || {
        "生产构建不得再生成 dist/main（Electron 主进程已归档到 archive/electron-ts）".to_string()
    })
}

/// 一份 JS 产物里全部相对模块说明符（`importSpecifiers`）。
fn import_specifiers(source: &str) -> Vec<String> {
    SPEC_RE
        .captures_iter(source)
        .map(|c| c[1].to_string())
        .collect()
}

/// 按模块格式找文件（`resolveRelativeImport`）：CJS 依次试原样 / `.js` / `.json` / `/index.js`；ESM 只认原样路径。
fn resolve_relative_import(
    from_dir: &str,
    spec: &str,
    exists: &dyn Fn(&str) -> bool,
    esm: bool,
) -> Option<String> {
    let base = join(from_dir, spec);
    let candidates = if esm {
        vec![base]
    } else {
        vec![
            base.clone(),
            format!("{base}.js"),
            format!("{base}.json"),
            join(&base, "index.js"),
        ]
    };
    candidates.into_iter().find(|c| exists(c))
}

fn check_imports(root: &str) -> crate::Result<()> {
    let mut missing = Vec::new();
    for tree in &BUILD_TREES {
        for file in walk(&join(root, tree.out))?
            .iter()
            .filter(|f| f.ends_with(".js"))
        {
            let source = read(file)?;
            for spec in import_specifiers(&source) {
                if resolve_relative_import(dirname(file), &spec, &exists, tree.esm).is_none() {
                    let hint = if tree.esm { ESM_HINT } else { "" };
                    missing.push(format!("{} -> {spec}{hint}", relative(root, file)));
                }
            }
        }
    }
    ensure(missing.is_empty(), || {
        format!("产物相对 import 无法解析: {}", missing.join(", "))
    })
}

/// 每个宿主 HTML 恰好引用它自己的入口，且引用的脚本存在、是 `type=module`（只认带引号的 `src`，同 JS）。
fn check_html_entries(root: &str) -> crate::Result<()> {
    let tag_re = util::js_re(&format!("<{}(?-u:\\b)[^>]*>", ascii_ci("script")));
    let src_re = util::js_re(&format!(
        r#"(?:^|<ws>){}=["']([^"']+)["']"#,
        ascii_ci("src")
    ));
    let type_re = util::js_re(&format!(
        r#"{}=["']{}["']"#,
        ascii_ci("type"),
        ascii_ci("module")
    ));
    for (html_rel, entry) in HTML_ENTRY {
        let html_path = join(root, html_rel);
        let html = read(&html_path)?;
        let mut srcs: Vec<&str> = Vec::new();
        for tag in tag_re.find_iter(&html).map(|m| m.as_str()) {
            let Some(src) = src_re.captures(tag).and_then(|c| c.get(1)) else {
                continue;
            };
            let src = src.as_str();
            srcs.push(src);
            ensure(exists(&join(dirname(&html_path), src)), || {
                format!("{html_rel} 引用的脚本不存在: {src}")
            })?;
            ensure(type_re.is_match(tag), || {
                format!("{html_rel} 的 {src} 必须是 type=module")
            })?;
        }
        ensure(srcs == [entry], || {
            format!(
                "{html_rel} 必须且只能引用入口 {entry}（实为 {}）",
                srcs.join(", ")
            )
        })?;
    }
    Ok(())
}

// ── 7. 主窗（r13 w3-switch）与悬浮层试用页（r14-ovl-trial） ─────────────────────

/// 开关取值、三份 CSP 同源、悬浮层页源码 CSP 与主窗页逐字相同；主窗是 WASM 时核 hm-ui 产物。
fn check_main_window(root: &str, conf: &Value) -> crate::Result<MainBuild> {
    // 开关 = tauri.conf.json 主窗 url；认不出的取值直接报错
    let build = main_window::main_build_of(&main_window::main_window_url(conf)?)?;
    let ts_csp = main_window::csp_of(&read(&join(root, "src/renderer/index.html"))?);
    let ui_csp = main_window::csp_of(&read(&join(root, HM_UI_INDEX_SRC))?);
    let (Some(ts_csp), Some(ui_csp)) = (ts_csp, ui_csp) else {
        return Err(format!("src/renderer/index.html 与 {HM_UI_INDEX_SRC} 都要有 CSP meta").into());
    };
    // 页面 meta 与宿主响应头取交集：hm-ui 页只许比 TS 页多 WebAssembly 编译这一项
    let widened = csp_add_token(&ts_csp, "script-src", "'wasm-unsafe-eval'")?;
    ensure(ui_csp == widened, || {
        format!("{HM_UI_INDEX_SRC} 的 CSP 只能比 TS 页多 script-src 的 'wasm-unsafe-eval'")
    })?;
    let host_csp = opt(opt(prop(conf, "app")?, "security"), "csp");
    ensure(
        host_csp.and_then(Value::as_str) == Some(tauri_csp(&ui_csp).as_str()),
        || {
            "tauri.conf.json 的 app.security.csp 必须等于 hm-ui 主窗页 CSP 装配后（stageHtml）的样子"
                .to_string()
        },
    )?;
    let overlay_csp = main_window::csp_of(&read(&join(root, HM_UI_OVERLAY_SRC))?);
    ensure(overlay_csp.as_deref() == Some(ui_csp.as_str()), || {
        format!("{HM_UI_OVERLAY_SRC} 的 CSP 必须与 {HM_UI_INDEX_SRC} 逐字相同")
    })?;
    if build == MainBuild::Wasm {
        check_hm_ui_dist(root, &ui_csp)?;
    }
    Ok(build)
}

/// 主窗是 WASM 时的 hm-ui 产物（`crates/hm-ui/dist`，先跑 `npm run build:ui`）：主窗页、悬浮层页逐页自检，两个包的
/// wasm 文件头与胶水 JS。
fn check_hm_ui_dist(root: &str, ui_csp: &str) -> crate::Result<()> {
    let dist = join(root, HM_UI_DIST);
    let index = join(&dist, MAIN_PAGE_WASM);
    ensure(exists(&index), || {
        format!(
            "主窗是 WASM（tauri.conf.json 主窗 url = {MAIN_PAGE_WASM}），缺 {HM_UI_DIST}/{MAIN_PAGE_WASM}——\
             先跑 npm run build:ui"
        )
    })?;
    let in_dist = |rel: &str| exists(&join(&dist, rel));
    let html = read(&index)?;
    let problems = page_problems(&html, &in_dist, Some(ui_csp), Entry::Main);
    ensure(problems.is_empty(), || {
        format!(
            "hm-ui 产物自检（{HM_UI_DIST}）:\n  {}",
            problems.join("\n  ")
        )
    })?;
    check_package_files(&dist, &html)?;
    // r14-ovl-trial：悬浮层试用页（stage 装到 dist/tauri 根，overlayEngine = "wasm" 时悬浮层 / 面板窗载它）
    let overlay_page = join(&dist, OVERLAY_PAGE_WASM);
    ensure(exists(&overlay_page), || {
        format!(
            "缺 {HM_UI_DIST}/{OVERLAY_PAGE_WASM}（hm-ui 悬浮层页，index.html 的 copy-file 拷进 dist）——先跑 npm run build:ui"
        )
    })?;
    let overlay_html = read(&overlay_page)?;
    let problems = page_problems(&overlay_html, &in_dist, Some(ui_csp), Entry::Overlay);
    ensure(problems.is_empty(), || {
        format!(
            "hm-ui 悬浮层页自检（{HM_UI_DIST}/{OVERLAY_PAGE_WASM}）:\n  {}",
            problems.join("\n  ")
        )
    })?;
    check_package_files(&dist, &overlay_html)
}

/// 页面引导脚本指向的包（页面自检已过，引用必在）：wasm 文件头是 `\0asm`（不是 404 页 / 空文件）；胶水 JS 是
/// wasm-bindgen 的 ESM（有缺省导出的 init）。
fn check_package_files(dist: &str, html: &str) -> crate::Result<()> {
    const UNREACHABLE: &str = "hm-ui 页面自检已通过却取不到引导脚本的引用";
    let refs = entry_refs(html);
    let boot = refs
        .boot
        .and_then(|i| refs.scripts.get(i))
        .ok_or(UNREACHABLE)?;
    let wasm_rel = main_window::dist_rel_of(boot.wasm.as_deref()).ok_or(UNREACHABLE)?;
    let wasm = fs::read(join(dist, &wasm_rel))?;
    ensure(wasm.get(..4) == Some(&b"\0asm"[..]), || {
        format!(
            r"{} 不是 WebAssembly 模块（文件头应为 \0asm）",
            js_opt(boot.wasm.as_deref())
        )
    })?;
    let js_rel = main_window::dist_rel_of(boot.js.as_deref()).ok_or(UNREACHABLE)?;
    let glue = read(&join(dist, &js_rel))?;
    let default_export = util::js_re(r"(?-u:\b)export<ws>*\{[^}]*(?-u:\b)as default(?-u:\b)");
    ensure(default_export.is_match(&glue), || {
        format!(
            "{} 不像 wasm-bindgen（--target web）的胶水 JS（缺缺省导出的 init）",
            js_opt(boot.js.as_deref())
        )
    })
}

// ── 共用库本地副本：CSP ────────────────────────────────────────────────────────

/// 给 CSP 的某条指令追加一个来源（`cspAddToken`）：已有则该条原样保留；同名指令每一条都追加；指令不存在时报错。
fn csp_add_token(csp: &str, directive: &str, token: &str) -> Result<String, String> {
    let mut found = false;
    let mut out: Vec<String> = Vec::new();
    for part in csp.split(';').map(util::js_trim).filter(|p| !p.is_empty()) {
        let mut words = part.split(util::is_js_space).filter(|w| !w.is_empty());
        let name = words.next().unwrap_or_default();
        if name != directive {
            out.push(part.to_string());
            continue;
        }
        found = true;
        let tokens: Vec<&str> = words.collect();
        if tokens.contains(&token) {
            out.push(part.to_string());
        } else {
            let all: Vec<&str> = std::iter::once(name)
                .chain(tokens)
                .chain(std::iter::once(token))
                .collect();
            out.push(all.join(" "));
        }
    }
    if !found {
        return Err(format!("CSP 里没有 {directive}"));
    }
    Ok(out.join("; "))
}

/// `"a 'self'; b x"` → `[(a, ['self']), (b, [x])]`（保序，供原样回写；`stage-tauri-frontend.mjs` 的 `parseCsp`）。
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

/// 给 CSP 追加 Tauri 来源（`tauriCsp`）：`connect-src` 没有显式声明时先用 `default-src` 的 token 做种子；同名指令按
/// JS `new Map(directives)` 的口径查、改**最后**一条。
fn tauri_csp(csp: &str) -> String {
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

// ── 共用库本地副本：hm-ui 入口页 ───────────────────────────────────────────────

/// hm-ui 的两个入口页（`HM_UI_PAGES` 的键）。
#[derive(Clone, Copy)]
enum Entry {
    Main,
    Overlay,
}

/// 一个入口页的核对口径：问题清单里的称呼、引导脚本要指向的包、`data-entry`、运行期必需文件。
struct PageSpec {
    label: &'static str,
    js: &'static str,
    wasm: &'static str,
    entry: Option<&'static str>,
    required: &'static [(&'static str, &'static str)],
}

impl Entry {
    fn spec(self) -> PageSpec {
        match self {
            Entry::Main => PageSpec {
                label: "主窗",
                js: MAIN_JS_RE,
                wasm: MAIN_WASM_RE,
                entry: None,
                required: &HM_UI_REQUIRED,
            },
            Entry::Overlay => PageSpec {
                label: "悬浮层",
                js: OVERLAY_JS_RE,
                wasm: OVERLAY_WASM_RE,
                entry: Some("overlay"),
                required: &HM_UI_OVERLAY_REQUIRED,
            },
        }
    }
}

/// 入口页里的一个 `<script>`。
struct Script {
    src: Option<String>,
    kind: Option<String>,
    boot: bool,
    js: Option<String>,
    wasm: Option<String>,
    entry: Option<String>,
    inline: bool,
}

/// 入口页里的引用：全部脚本、data-hm-boot 引导脚本（恰好一个时的下标）、预载链接、CSP。
struct Refs {
    scripts: Vec<Script>,
    boot: Option<usize>,
    boot_count: usize,
    preloads: Vec<Option<String>>,
    csp: Option<String>,
}

/// `hmUiEntryRefs`：先去 HTML 注释再扫（trunk dev 档保留注释，注释里的字面 `<script …>` 会被当成脚本）。
fn entry_refs(raw_html: &str) -> Refs {
    let html_owned = util::js_re(r"<!--(?s:.)*?-->").replace_all(raw_html, "");
    let html: &str = &html_owned;
    let script_re = util::js_re(&format!(
        r"<{}(?-u:\b)([^>]*)>((?s:.)*?)</{}<ws>*>",
        ascii_ci("script"),
        ascii_ci("script")
    ));
    let scripts: Vec<Script> = script_re
        .captures_iter(html)
        .map(|m| {
            let tag = format!("<script {}>", &m[1]);
            Script {
                src: main_window::tag_attr(&tag, "src"),
                kind: main_window::tag_attr(&tag, "type"),
                boot: main_window::tag_attr(&tag, "data-hm-boot").is_some(),
                js: main_window::tag_attr(&tag, "data-js"),
                wasm: main_window::tag_attr(&tag, "data-wasm"),
                entry: main_window::tag_attr(&tag, "data-entry"),
                inline: !util::js_trim(&m[2]).is_empty(),
            }
        })
        .collect();
    let link_re = util::js_re(&format!(r"<{}(?-u:\b)[^>]*>", ascii_ci("link")));
    let preload_re = util::js_re(&format!(
        "^({}|{})$",
        ascii_ci("modulepreload"),
        ascii_ci("preload")
    ));
    let preloads = link_re
        .find_iter(html)
        .map(|m| m.as_str())
        .filter(|tag| preload_re.is_match(&main_window::tag_attr(tag, "rel").unwrap_or_default()))
        .map(|tag| main_window::tag_attr(tag, "href"))
        .collect();
    let boots: Vec<usize> = (0..scripts.len()).filter(|&i| scripts[i].boot).collect();
    Refs {
        boot: (boots.len() == 1).then(|| boots[0]),
        boot_count: boots.len(),
        scripts,
        preloads,
        csp: main_window::csp_of(html),
    }
}

/// `hmUiPageProblems`：核一个 hm-ui 入口页，返回问题清单（空 = 通过）。`exists(rel)` 是相对页面目录的文件是否存在；
/// `expect_csp` 给了就要求页面 CSP 与它逐字相同。
fn page_problems(
    html: &str,
    exists: &dyn Fn(&str) -> bool,
    expect_csp: Option<&str>,
    entry: Entry,
) -> Vec<String> {
    let spec = entry.spec();
    let label = spec.label;
    let mut out = Vec::new();
    let refs = entry_refs(html);
    for s in &refs.scripts {
        if s.inline {
            out.push(format!(
                "{label}页有内联脚本（CSP script-src 不放行内联，会被拦下）"
            ));
        }
        if let Some(src) = &s.src {
            if js_opt(s.kind.as_deref()).to_lowercase() != "module" {
                out.push(format!("脚本 {src} 必须是 type=module"));
            }
        }
    }
    match refs.boot.and_then(|i| refs.scripts.get(i)) {
        Some(boot) if refs.boot_count == 1 => boot_problems(boot, &spec, exists, &mut out),
        _ => out.push(format!(
            "{label}页应有且只有一个 data-hm-boot 引导脚本（实得 {}）",
            refs.boot_count
        )),
    }
    for reference in &refs.preloads {
        if let Some(rel) = main_window::dist_rel_of(reference.as_deref()).filter(|r| !r.is_empty())
        {
            if !exists(&rel) {
                out.push(format!(
                    "预载链接 {} 指向的文件不存在",
                    js_opt(reference.as_deref())
                ));
            }
        }
    }
    for &(rel, why) in spec.required {
        if !exists(rel) {
            out.push(format!("缺 {rel}（{why}）"));
        }
    }
    match (&refs.csp, expect_csp) {
        (None, _) => out.push(format!("{label}页缺 CSP meta")),
        (Some(csp), Some(expect)) if csp != expect => out.push(format!(
            "{label}页 CSP 与期望不一致\n    实际：{csp}\n    期望：{expect}"
        )),
        _ => {}
    }
    out
}

/// 引导脚本的 `src` / `data-js` / `data-wasm` 指向本页的包且在位，`data-entry` 合本页口径。
fn boot_problems(
    boot: &Script,
    spec: &PageSpec,
    exists: &dyn Fn(&str) -> bool,
    out: &mut Vec<String>,
) {
    let label = spec.label;
    for (attr, reference, re) in [
        ("src", &boot.src, BOOT_JS_RE),
        ("data-js", &boot.js, spec.js),
        ("data-wasm", &boot.wasm, spec.wasm),
    ] {
        match main_window::dist_rel_of(reference.as_deref()) {
            Some(rel) if !rel.is_empty() && util::js_re(re).is_match(&rel) => {
                if !exists(&rel) {
                    out.push(format!("引导脚本的 {attr} 指向的 {rel} 不存在"));
                }
            }
            _ => out.push(format!(
                "引导脚本的 {attr}「{}」不是{label}包产物",
                js_opt(reference.as_deref())
            )),
        }
    }
    if boot.entry.as_deref() != spec.entry {
        out.push(format!(
            "{label}页引导脚本的 data-entry 应为 {}（实得 {}）",
            spec.entry.unwrap_or(NO_ENTRY),
            boot.entry.as_deref().unwrap_or(NO_ENTRY)
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js_consts;
    use std::path::PathBuf;

    /// 测试用临时目录（用完即删）。
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("hm-xtask-{name}-{}", std::process::id()));
            fs::remove_dir_all(&dir).ok();
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }

        fn root(&self) -> String {
            root_str(&self.0)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn put(root: &str, rel: &str, body: &[u8]) {
        let path = PathBuf::from(join(root, rel));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }

    fn real_root() -> String {
        root_str(&util::repo_root().unwrap())
    }

    fn repo_text(rel: &str) -> String {
        read(&join(&real_root(), rel)).unwrap()
    }

    /// hm-ui 主窗页源码 CSP（与 crates/hm-ui/index.html 同一串）。
    fn ui_csp() -> String {
        main_window::csp_of(&repo_text(HM_UI_INDEX_SRC))
            .expect("crates/hm-ui/index.html 缺 CSP meta")
    }

    const JS: &str = "hm-ui-341cfd74561944d8.js";
    const WASM: &str = "hm-ui-341cfd74561944d8_bg.wasm";

    /// trunk `--release` 的主窗页形状（同 src/test/mainWindowSwitch.test.ts 的 MINIFIED）。
    fn minified(csp: &str) -> String {
        format!(
            "<!doctype html><html lang=zh-CN><meta charset=utf-8><meta content=\"{csp}\" http-equiv=Content-Security-Policy>\
             <title>HearthMate</title><link href=data:, rel=icon>\
             <script data-hm-boot data-js=/{JS} data-wasm=/{WASM} src=/boot.js type=module></script>\
             <link crossorigin href=/{JS} integrity=sha384-omjAWOwc rel=modulepreload>\
             <link as=fetch crossorigin href=/{WASM} integrity=sha384-e4IoTJYV rel=preload type=application/wasm>\
             </head><body></body></html>"
        )
    }

    /// 同一页的源码式写法（属性带引号；同 QUOTED）。
    fn quoted(csp: &str) -> String {
        format!(
            "<!doctype html><html lang=\"zh-CN\"><head><meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\" />\
             <script type=\"module\" src=\"/boot.js\" data-hm-boot data-js=\"/{JS}\" data-wasm=\"/{WASM}\"></script>\
             <link crossorigin href=\"/{JS}\" rel=\"modulepreload\"></head><body></body></html>"
        )
    }

    #[test]
    fn posix_paths_follow_node() {
        assert_eq!(normalize("a/./b/../c/"), "a/c/");
        assert_eq!(normalize("/a/../../b"), "/b");
        assert_eq!(normalize("../a/.."), "..");
        assert_eq!(normalize("a/../.."), "..");
        assert_eq!(normalize(""), ".");
        assert_eq!(normalize("./"), "./");
        assert_eq!(normalize("/.."), "/");
        assert_eq!(join("crates/hm-app", "../../data"), "data");
        assert_eq!(join("crates/hm-app", "../../data/rules/"), "data/rules/");
        assert_eq!(join("crates/hm-app", ""), "crates/hm-app");
        assert_eq!(join("crates/hm-app", "../../../x"), "../x");
        assert_eq!(join("/r/crates/hm-app", "/etc/x"), "/r/crates/hm-app/etc/x");
        assert_eq!(relative("/r", "/r/data/a.json"), "data/a.json");
        assert_eq!(relative("/r/s", "/r/x/y"), "../x/y");
        assert_eq!(relative("/r", "/r"), "");
        assert_eq!(dirname("/r/a.js"), "/r");
        assert_eq!(dirname("/a"), "/");
        assert_eq!(dirname("a"), ".");
        assert_eq!(root_str(Path::new("/r/")), "/r");
        assert_eq!(root_str(Path::new("/")), "/");
    }

    /// 平移 buildManifest.test.ts「E-03：两棵构建树覆盖全部 tsconfig 输出，.d.ts 不产 .js」。
    #[test]
    fn build_trees_and_expected_products_follow_js() {
        let shape: Vec<(&str, bool)> = BUILD_TREES.iter().map(|t| (t.out, t.esm)).collect();
        assert_eq!(shape, [("dist/shared", true), ("dist/renderer/js", true)]);
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        let shared = &BUILD_TREES[0];
        assert_eq!(
            expected_products(shared, &s(&["format.ts", "env.d.ts", "notes.md"])),
            ["format.js"]
        );
        assert_eq!(
            expected_products(shared, &s(&["generated/AppState.ts", "types.ts"])),
            ["types.js"]
        );
        let renderer = &BUILD_TREES[1];
        assert_eq!(
            expected_products(renderer, &s(&["app.ts", "types.d.ts", "generated/x.ts"])),
            ["app.js", "generated/x.js"]
        );
    }

    /// 平移 buildManifest.test.ts「E-03：相对 import 抽取…；CJS 树兜底、ESM 树不兜底」（posix 那一半）。
    #[test]
    fn import_specifiers_and_resolution_follow_js() {
        let src = [
            r#"const a = require("./tracker");"#,
            "const b = require('../shared/format.js');",
            "import { x } from './hs/powerLog.js';",
            "import './side-effect.js';",
            "const c = await import('./lazy');",
            "const notImport = path.join(__dirname, './bgSimPro.worker.js');",
            "const external = require('electron');",
        ]
        .join("\n");
        assert_eq!(
            import_specifiers(&src),
            [
                "./tracker",
                "../shared/format.js",
                "./hs/powerLog.js",
                "./side-effect.js",
                "./lazy"
            ]
        );
        let files = ["/d/tracker.js", "/d/lazy/index.js", "/shared/format.js"];
        let has = |p: &str| files.contains(&p);
        let r = |spec: &str, esm: bool| resolve_relative_import("/d", spec, &has, esm);
        assert_eq!(r("./tracker", false).as_deref(), Some("/d/tracker.js"));
        assert_eq!(r("./lazy", false).as_deref(), Some("/d/lazy/index.js"));
        assert_eq!(
            r("../shared/format.js", false).as_deref(),
            Some("/shared/format.js")
        );
        assert_eq!(r("./missing", false), None);
        // ESM 树：没有扩展名补全、没有目录 index
        assert_eq!(r("./tracker", true), None);
        assert_eq!(r("./lazy", true), None);
        assert_eq!(r("./tracker.js", true).as_deref(), Some("/d/tracker.js"));
        assert_eq!(
            r("../shared/format.js", true).as_deref(),
            Some("/shared/format.js")
        );
    }

    /// 平移 mainWindowSwitch.test.ts ⑤ 的 cspAddToken 三条。
    #[test]
    fn csp_add_token_follows_js() {
        assert_eq!(
            csp_add_token(
                "default-src 'self'; script-src 'self'",
                "script-src",
                "'wasm-unsafe-eval'"
            )
            .unwrap(),
            "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'"
        );
        assert_eq!(
            csp_add_token("script-src 'self' 'x'", "script-src", "'x'").unwrap(),
            "script-src 'self' 'x'"
        );
        assert!(csp_add_token("default-src 'self'", "script-src", "'x'")
            .unwrap_err()
            .contains("script-src"));
        // 已含该来源的那条原样保留（含原有的多余空白）；同名指令每条都追加
        assert_eq!(
            csp_add_token(" a  1 ; b 2;a 3 ", "a", "1").unwrap(),
            "a  1; b 2; a 3 1"
        );
    }

    /// 平移 tauriBridge.test.ts「装配：CSP 追加 IPC 与资产来源且幂等」（本地副本与 stage_tauri 同口径）。
    #[test]
    fn tauri_csp_seeds_connect_src_and_is_idempotent() {
        let out =
            tauri_csp("default-src 'self'; img-src 'self' card-art: data:; script-src 'self'");
        assert!(out.contains("connect-src 'self' ipc: http://ipc.localhost"));
        assert!(out.contains("http://card-art.localhost"));
        assert_eq!(tauri_csp(&out), out, "再跑一遍不重复堆 token");
        assert_eq!(
            tauri_csp("img-src a; img-src b"),
            "img-src a; img-src b tauri: http://tauri.localhost https://tauri.localhost \
             http://card-art.localhost https://card-art.localhost asset: http://asset.localhost \
             https://asset.localhost"
        );
    }

    /// 平移 mainWindowSwitch.test.ts「w3-switch ⑤：主窗页入口解析兼容 trunk 去掉引号的写法；问题清单逐项报」。
    #[test]
    fn main_page_problems_follow_js() {
        let csp = ui_csp();
        for html in [minified(&csp), quoted(&csp)] {
            let refs = entry_refs(&html);
            assert_eq!(refs.boot_count, 1);
            let boot = &refs.scripts[refs.boot.unwrap()];
            assert_eq!(boot.src.as_deref(), Some("/boot.js"));
            assert_eq!(boot.js.as_deref(), Some(&*format!("/{JS}")));
            assert_eq!(boot.wasm.as_deref(), Some(&*format!("/{WASM}")));
            assert_eq!(boot.entry, None);
            assert_eq!(refs.csp.as_deref(), Some(&*csp));
            assert!(refs.preloads.contains(&Some(format!("/{JS}"))));
            assert!(refs
                .scripts
                .iter()
                .all(|s| !s.inline && s.kind.as_deref() == Some("module")));
        }
        // trunk dev 档保留注释：注释里出现字面 <script …> 不能被当成脚本
        let commented = format!(
            "<!-- 说明：trunk 默认注入内联 <script type=\"module\">，这里改成外链 -->\n{}",
            minified(&csp)
        );
        let refs = entry_refs(&commented);
        assert_eq!(refs.boot_count, 1);
        assert!(refs.scripts.iter().all(|s| !s.inline));

        let mut all: Vec<String> = vec!["boot.js".into(), JS.into(), WASM.into()];
        all.extend(HM_UI_REQUIRED.iter().map(|(rel, _)| (*rel).to_string()));
        let has = |r: &str| all.iter().any(|a| a == r);
        let html = minified(&csp);
        let p = |html: &str, exists: &dyn Fn(&str) -> bool, expect: Option<&str>| {
            page_problems(html, exists, expect, Entry::Main).join("\n")
        };
        assert_eq!(p(&html, &has, Some(&csp)), "");
        assert_eq!(p(&commented, &has, Some(&csp)), "");
        let without_wasm = |r: &str| r != WASM && has(r);
        assert!(p(&html, &without_wasm, None).contains(&format!("data-wasm 指向的 {WASM} 不存在")));
        let without_tex = |r: &str| r != "assets/skins/texture-1.jpg" && has(r);
        assert!(p(&html, &without_tex, None)
            .contains("缺 assets/skins/texture-1.jpg（皮肤内置纹理（skin.rs asset_url））"));
        assert_eq!(
            p(&html, &has, Some("default-src x")),
            format!("主窗页 CSP 与期望不一致\n    实际：{csp}\n    期望：default-src x")
        );
        let inline = html.replace("</head>", "<script>alert(1)</script></head>");
        assert!(p(&inline, &has, None).contains("主窗页有内联脚本"));
        let overlay_js = html.replace(&format!("data-js=/{JS}"), "data-js=/hm-ui-overlay.js");
        assert!(
            p(&overlay_js, &|_| true, None).contains("data-js「/hm-ui-overlay.js」不是主窗包产物")
        );
        let no_boot = util::js_re(r"<script(?s:.)*?</script>").replace(&html, "");
        assert!(p(&no_boot, &|_| true, None).contains("data-hm-boot 引导脚本（实得 0）"));
        let no_type = html.replace(" type=module></script>", "></script>");
        assert!(p(&no_type, &has, None).contains("脚本 /boot.js 必须是 type=module"));
        assert_eq!(
            p("<html></html>", &has, None),
            "主窗页应有且只有一个 data-hm-boot 引导脚本（实得 0）\n主窗页缺 CSP meta"
        );
    }

    /// 平移 overlayEngineTrial.test.ts「CSP 一致——…入口页口径各管各的包」的页面口径部分。
    #[test]
    fn overlay_page_problems_follow_js() {
        let overlay_src = repo_text(HM_UI_OVERLAY_SRC);
        let overlay_csp = main_window::csp_of(&overlay_src).unwrap();
        let rels: Vec<&str> = HM_UI_OVERLAY_REQUIRED.iter().map(|(rel, _)| *rel).collect();
        assert_eq!(
            rels,
            [
                "styles/tokens.css",
                "styles/components-overlay.css",
                "styles/overlay.css",
                "icons.svg",
                "assets/skins/texture-1.jpg",
            ]
        );
        let all = |_: &str| true;
        let p = |html: &str, entry: Entry| page_problems(html, &all, None, entry).join("\n");
        assert_eq!(
            page_problems(&overlay_src, &all, Some(&overlay_csp), Entry::Overlay),
            Vec::<String>::new()
        );
        assert_eq!(entry_refs(&overlay_src).boot_count, 1);
        let no_entry = util::js_re(r#"<ws>+data-entry="overlay""#).replace(&overlay_src, "");
        assert_eq!(
            p(&no_entry, Entry::Overlay),
            "悬浮层页引导脚本的 data-entry 应为 overlay（实得 （不带））"
        );
        let main_js = overlay_src.replace(
            "data-js=\"/hm-ui-overlay.js\"",
            &format!("data-js=\"/{JS}\""),
        );
        assert!(p(&main_js, Entry::Overlay).contains(&format!("data-js「/{JS}」不是悬浮层包产物")));
        let main_html = minified(&ui_csp());
        assert_eq!(p(&main_html, Entry::Main), "");
        let tagged = main_html.replace("data-hm-boot ", "data-hm-boot data-entry=overlay ");
        assert_eq!(
            p(&tagged, Entry::Main),
            "主窗页引导脚本的 data-entry 应为 （不带）（实得 overlay）"
        );
        // 无值的 data-entry：取到空串（不是「不带」）
        let bare = main_html.replace("data-hm-boot ", "data-hm-boot data-entry ");
        assert_eq!(
            p(&bare, Entry::Main),
            "主窗页引导脚本的 data-entry 应为 （不带）（实得 ）"
        );
        // 悬浮层页缺悬浮层组件层样式表
        let no_css = |r: &str| r != "styles/components-overlay.css";
        assert_eq!(
            page_problems(&overlay_src, &no_css, None, Entry::Overlay),
            ["缺 styles/components-overlay.css（悬浮层组件层（boot.rs 插入））"]
        );
    }

    /// 仓库里的三份 CSP 同源（平移 tauriBridge.test.ts D1-19 与 overlayEngineTrial.test.ts 的仓库断言）。
    #[test]
    fn repo_csps_are_one_source() {
        let ts = main_window::csp_of(&repo_text("src/renderer/index.html")).unwrap();
        let ui = ui_csp();
        assert_eq!(
            csp_add_token(&ts, "script-src", "'wasm-unsafe-eval'").unwrap(),
            ui
        );
        let conf: Value = serde_json::from_str(&repo_text(main_window::TAURI_CONF)).unwrap();
        assert_eq!(
            conf["app"]["security"]["csp"].as_str(),
            Some(&*tauri_csp(&ui))
        );
        assert_eq!(
            main_window::csp_of(&repo_text(HM_UI_OVERLAY_SRC)).as_deref(),
            Some(&*ui)
        );
    }

    /// 仓库源文件那几节在当前检出上通过（平移 installerHardening E1-11 / F2-17 / IR2-H-16、licenseNotices E1-12 的仓库断言）。
    #[test]
    fn repo_sources_pass_the_source_sections() {
        let root = real_root();
        check_manifest(&root).unwrap();
        check_snapshots(&root).unwrap();
        check_installer(&root).unwrap();
        let conf = read_json(&root, main_window::TAURI_CONF).unwrap();
        let resources = resource_map(&root, &conf).unwrap();
        check_forbidden(&root, &resources).unwrap();
        check_runtime_resources(&root, &resources).unwrap();
        check_licenses(&root, &resources).unwrap();
        for file in LICENSE_FILES {
            assert_eq!(bundled_path_of(&resources, file).as_deref(), Some(file));
        }
        assert_eq!(
            bundled_path_of(&resources, "data/rules/secrets.json").as_deref(),
            Some("data/rules/secrets.json")
        );
        assert_eq!(bundled_path_of(&resources, "fixtures/x.json"), None);
    }

    /// 一棵能过全部检查的最小树：仓库的真源文件 + 假的 TS 产物树与 hm-ui 产物。
    fn minimal_tree(dir: &str) {
        let real = real_root();
        let conf: Value = serde_json::from_str(&repo_text(main_window::TAURI_CONF)).unwrap();
        let hooks = conf["bundle"]["windows"]["nsis"]["installerHooks"]
            .as_str()
            .unwrap();
        let mut files: Vec<String> = [
            "Cargo.toml",
            "Cargo.lock",
            "package.json",
            "package-lock.json",
            "LICENSE",
            "NOTICE",
            notices::THIRD_PARTY_NOTICES,
            main_window::TAURI_CONF,
            "src/renderer/index.html",
            "src/renderer/overlay.html",
            HM_UI_INDEX_SRC,
            HM_UI_OVERLAY_SRC,
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        files.push(join(TAURI_CONF_DIR, hooks));
        files.extend(tracked_under(&real, "data").unwrap());
        files.extend(tracked_under(&real, "locales").unwrap());
        for rel in &files {
            put(dir, rel, &fs::read(join(&real, rel)).unwrap());
        }
        for rel in [
            "src/shared/i18n.ts",
            "src/shared/contract/types.ts",
            "src/shared/env.d.ts",
            "src/shared/generated/AppState.ts",
            "src/renderer/src/app.entry.ts",
            "src/renderer/src/app.ts",
            "src/renderer/src/overlay.entry.ts",
            "src/renderer/src/overlay.ts",
            "src/renderer/src/types.d.ts",
        ] {
            put(dir, rel, b"export {};\n");
        }
        let ts_page = |name: &str| fs::read(join(&real, &format!("src/renderer/{name}"))).unwrap();
        put(dir, "dist/renderer/index.html", &ts_page("index.html"));
        put(dir, "dist/renderer/overlay.html", &ts_page("overlay.html"));
        for (rel, body) in [
            (
                "dist/renderer/js/app.entry.js",
                "import { start } from './app.js';\nstart();\n",
            ),
            (
                "dist/renderer/js/app.js",
                "import { t } from '../../shared/i18n.js';\nexport const start = () => t;\n",
            ),
            (
                "dist/renderer/js/overlay.entry.js",
                "import { mount } from './overlay.js';\nmount();\n",
            ),
            (
                "dist/renderer/js/overlay.js",
                "export const mount = () => import('../../shared/i18n.js');\n",
            ),
            ("dist/renderer/styles/tokens.css", ":root{}"),
            ("dist/renderer/styles/components-main.css", ":root{}"),
            ("dist/renderer/styles/components-overlay.css", ":root{}"),
            ("dist/renderer/styles/main.css", ":root{}"),
            ("dist/renderer/styles/overlay.css", ":root{}"),
            ("dist/shared/package.json", "{\"type\":\"module\"}\n"),
            (
                "dist/shared/i18n.js",
                "export * from './contract/types.js';\nexport const t = 1;\n",
            ),
            ("dist/shared/i18n.d.ts", "export declare const t: number;\n"),
            ("dist/shared/i18n.js.map", "{}"),
            ("dist/shared/contract/types.js", "export const TYPES = 1;\n"),
        ] {
            put(dir, rel, body.as_bytes());
        }
        let dist = |rel: &str| format!("{HM_UI_DIST}/{rel}");
        put(dir, &dist("index.html"), minified(&ui_csp()).as_bytes());
        put(
            dir,
            &dist("overlay.html"),
            repo_text(HM_UI_OVERLAY_SRC).as_bytes(),
        );
        let glue = b"export { initSync, __wbg_init as default };\n";
        for (rel, body) in [
            ("boot.js", &b"// boot\n"[..]),
            (JS, &glue[..]),
            (WASM, &b"\0asm\x01"[..]),
            ("hm-ui-overlay.js", &glue[..]),
            ("hm-ui-overlay_bg.wasm", &b"\0asm\x01"[..]),
            ("styles/tokens.css", &b":root{}"[..]),
            ("styles/components-main.css", &b":root{}"[..]),
            ("styles/main.css", &b":root{}"[..]),
            ("styles/components-overlay.css", &b":root{}"[..]),
            ("styles/overlay.css", &b":root{}"[..]),
            ("icons.svg", &b"<svg></svg>"[..]),
            ("assets/skins/texture-1.jpg", &b"jpg"[..]),
        ] {
            put(dir, &dist(rel), body);
        }
    }

    /// 端到端：最小树通过；缺产物 / 僵尸产物 / 解析不到的 import / 内联脚本 / 缺悬浮层页 / 悬浮层包缺 wasm / 胶水 JS
    /// 没有缺省导出逐一报出；TS 主窗不看 hm-ui 产物。
    #[test]
    fn verify_end_to_end_on_a_minimal_tree() {
        let tmp = TempDir::new("verify-e2e");
        let root = tmp.root();
        minimal_tree(&root);
        let run = |root: &str| verify(root).map_err(|e| e.to_string());
        assert_eq!(run(&root), Ok(MainBuild::Wasm));
        let err = |root: &str| verify(root).unwrap_err().to_string();
        let path = |rel: &str| PathBuf::from(join(&root, rel));

        fs::rename(path("dist/renderer/js/overlay.js"), path("overlay.js.bak")).unwrap();
        assert_eq!(
            err(&root),
            "dist/renderer/js 缺少源文件对应的产物: overlay.js"
        );
        fs::rename(path("overlay.js.bak"), path("dist/renderer/js/overlay.js")).unwrap();

        put(&root, "dist/shared/stale.js", b"");
        assert_eq!(
            err(&root),
            "dist/shared 存在无源文件的僵尸产物（测试 / 已删模块残留）: stale.js"
        );
        fs::remove_file(path("dist/shared/stale.js")).unwrap();

        let app = fs::read_to_string(path("dist/renderer/js/app.js")).unwrap();
        put(
            &root,
            "dist/renderer/js/app.js",
            format!("{app}import './gone';\n").as_bytes(),
        );
        assert_eq!(
            err(&root),
            format!("产物相对 import 无法解析: dist/renderer/js/app.js -> ./gone{ESM_HINT}")
        );
        put(&root, "dist/renderer/js/app.js", app.as_bytes());

        let index = fs::read_to_string(path("crates/hm-ui/dist/index.html")).unwrap();
        let inline = index.replace("</head>", "<script>alert(1)</script></head>");
        put(&root, "crates/hm-ui/dist/index.html", inline.as_bytes());
        assert_eq!(
            err(&root),
            "hm-ui 产物自检（crates/hm-ui/dist）:\n  主窗页有内联脚本（CSP script-src 不放行内联，会被拦下）"
        );
        put(&root, "crates/hm-ui/dist/index.html", index.as_bytes());

        let overlay = fs::read(path("crates/hm-ui/dist/overlay.html")).unwrap();
        fs::remove_file(path("crates/hm-ui/dist/overlay.html")).unwrap();
        assert!(err(&root).starts_with("缺 crates/hm-ui/dist/overlay.html（hm-ui 悬浮层页"));
        put(&root, "crates/hm-ui/dist/overlay.html", &overlay);

        fs::remove_file(path("crates/hm-ui/dist/hm-ui-overlay_bg.wasm")).unwrap();
        let msg = err(&root);
        assert!(
            msg.starts_with("hm-ui 悬浮层页自检（crates/hm-ui/dist/overlay.html）:"),
            "{msg}"
        );
        assert!(
            msg.contains("引导脚本的 data-wasm 指向的 hm-ui-overlay_bg.wasm 不存在"),
            "{msg}"
        );
        put(
            &root,
            "crates/hm-ui/dist/hm-ui-overlay_bg.wasm",
            b"<!doctype html>",
        );
        assert_eq!(
            err(&root),
            r"/hm-ui-overlay_bg.wasm 不是 WebAssembly 模块（文件头应为 \0asm）"
        );
        put(&root, "crates/hm-ui/dist/hm-ui-overlay_bg.wasm", b"\0asm");

        put(
            &root,
            &format!("{HM_UI_DIST}/{JS}"),
            b"export function init() {}\n",
        );
        assert_eq!(
            err(&root),
            format!("/{JS} 不像 wasm-bindgen（--target web）的胶水 JS（缺缺省导出的 init）")
        );

        // TS 主窗：不核 hm-ui 产物
        let conf = repo_text(main_window::TAURI_CONF).replacen(
            "\"url\": \"index.html\"",
            "\"url\": \"renderer/index.html\"",
            1,
        );
        put(&root, main_window::TAURI_CONF, conf.as_bytes());
        fs::remove_dir_all(path(HM_UI_DIST)).unwrap();
        assert_eq!(run(&root), Ok(MainBuild::Ts));
    }

    /// 常量、正则源码与报错文本和 JS 版同源（同 r13-xtask ③）。
    #[test]
    fn constants_match_js() {
        let js = js_consts::script("verify-production-build.mjs");
        assert_eq!(
            js_consts::integer(&js, "CARDS_SNAPSHOT_MAX_BYTES"),
            CARDS_SNAPSHOT_MAX_BYTES
        );
        assert_eq!(js_consts::string(&js, "TAURI_CONF_DIR"), TAURI_CONF_DIR);
        assert_eq!(
            js_consts::string_list(&js, "RUNTIME_RESOURCES"),
            RUNTIME_RESOURCES
        );
        let html_entry: Vec<&str> = HTML_ENTRY.iter().flat_map(|(a, b)| [*a, *b]).collect();
        assert_eq!(js_consts::string_list(&js, "HTML_ENTRY"), html_entry);
        for (rel, description) in KEY_ENTRIES {
            assert!(js.contains(&format!("'{rel}'")), "关键入口变了：{rel}");
            assert!(
                js.contains(&format!("'{description}'")),
                "关键入口称呼变了：{description}"
            );
        }
        assert!(js.contains("for (const locale of ['zhCN', 'enUS'])"));
        assert!(js.contains("for (const file of ['LICENSE', 'NOTICE', THIRD_PARTY_NOTICES])"));
        for needle in [
            r#"/NSIS_HOOK_POSTUNINSTALL[\s\S]*\$DeleteAppDataCheckboxState[\s\S]*RmDir \/r "\$APPDATA\\HearthMate"/"#,
            r"html.matchAll(/<script\b[^>]*>/gi)",
            r#"/(?:^|\s)src=["']([^"']+)["']/i.exec(tag[0])"#,
            r#"/type=["']module["']/i"#,
            r"/\bexport\s*\{[^}]*\bas default\b/",
            "cspAddToken(tsCsp, 'script-src', \"'wasm-unsafe-eval'\")",
            "'（ESM 树：说明符必须带扩展名、原样存在）'",
            "`production build manifest verified（主窗 ${mainBuild === 'wasm' ? 'WASM' : 'TS'}）`",
            "`${tree.out} 产物数 ${actual.size} != 源文件数 ${expected.size}`",
            "`hm-ui 悬浮层页自检（${HM_UI_DIST}/${OVERLAY_PAGE_WASM}）:\\n  ${overlayProblems.join('\\n  ')}`",
            "`${refs.boot.wasm} 不是 WebAssembly 模块（文件头应为 \\\\0asm）`",
        ] {
            assert!(js.contains(needle), "verify-production-build.mjs 变了：{needle}");
        }

        let tree = js_consts::script("lib/buildTree.mjs");
        let shared = &BUILD_TREES[0];
        assert!(tree.contains(&format!(
            "src: '{}',\n    out: '{}',\n    esm: {},\n    exclude: (rel) => rel.startsWith('{}'),",
            shared.src,
            shared.out,
            shared.esm,
            shared.exclude.unwrap()
        )));
        let renderer = &BUILD_TREES[1];
        assert!(renderer.exclude.is_none());
        assert!(tree.contains(&format!(
            "{{ src: '{}', out: '{}', esm: {} }},",
            renderer.src, renderer.out, renderer.esm
        )));
        assert!(tree.contains(
            r#"/(?:\bfrom\s*|\bimport\s*|\bimport\s*\(\s*|\brequire\s*\(\s*)['"](\.{1,2}\/[^'"]*)['"]/g;"#
        ));

        let lib = js_consts::script("lib/mainWindow.mjs");
        assert_eq!(js_consts::string(&lib, "HM_UI_INDEX_SRC"), HM_UI_INDEX_SRC);
        assert_eq!(
            js_consts::string(&lib, "HM_UI_OVERLAY_SRC"),
            HM_UI_OVERLAY_SRC
        );
        assert_eq!(
            js_consts::string(&lib, "OVERLAY_PAGE_WASM"),
            OVERLAY_PAGE_WASM
        );
        let required: Vec<&str> = HM_UI_OVERLAY_REQUIRED
            .iter()
            .flat_map(|(a, b)| [*a, *b])
            .collect();
        assert_eq!(
            js_consts::string_list(&lib, "HM_UI_OVERLAY_REQUIRED"),
            required
        );
        for (name, rust) in [
            ("MAIN_JS_RE", MAIN_JS_RE),
            ("MAIN_WASM_RE", MAIN_WASM_RE),
            ("OVERLAY_JS_RE", OVERLAY_JS_RE),
            ("OVERLAY_WASM_RE", OVERLAY_WASM_RE),
        ] {
            let src = js_consts::rhs(&lib, name);
            assert_eq!(
                src.trim()
                    .trim_start_matches('/')
                    .trim_end_matches('/')
                    .replace(r"\/", "/"),
                rust,
                "{name}"
            );
        }
        for needle in [
            r"['src', refs.boot.src, /(^|\/)boot\.js$/]",
            "label: '主窗',",
            "label: '悬浮层',",
            "entry: 'overlay',",
            "`${label}页有内联脚本（CSP script-src 不放行内联，会被拦下）`",
            "`${label}页应有且只有一个 data-hm-boot 引导脚本（实得 ${refs.bootCount}）`",
            "`引导脚本的 ${attr}「${ref}」不是${label}包产物`",
            "`${label}页引导脚本的 data-entry 应为 ${spec.entry ?? '（不带）'}（实得 ${refs.boot.entry ?? '（不带）'}）`",
            "`${label}页 CSP 与期望不一致\\n    实际：${refs.csp}\\n    期望：${expectCsp}`",
            "throw new Error(`CSP 里没有 ${directive}`)",
        ] {
            assert!(lib.contains(needle), "mainWindow.mjs 变了：{needle}");
        }

        let stage = js_consts::script("stage-tauri-frontend.mjs");
        let flat: Vec<&str> = TAURI_CSP_ADDITIONS
            .iter()
            .flat_map(|(name, tokens)| std::iter::once(*name).chain(tokens.iter().copied()))
            .collect();
        assert_eq!(js_consts::string_list(&stage, "TAURI_CSP_ADDITIONS"), flat);
    }
}
