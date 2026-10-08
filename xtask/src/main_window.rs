//! `scripts/lib/mainWindow.mjs` 的移植（r14-xtask-port；r15-rebase-main 去掉 TS 主窗）：主窗页与 hm-ui 产物口径，供
//! `build-ui` / `stage-tauri` / `verify-production-build` 共用。
//!
//! `crates/hm-app/tauri.conf.json` 里 label = `main` 那扇窗的 `url`（相对 frontendDist）**只能**是 `index.html`
//! ——WASM 主窗（hm-ui 主窗包装配在 `dist/tauri` 根）。r13 时还能一行改回 `renderer/index.html`（TS 主窗）；r15 删掉
//! TS 主窗后写回去直接报错（[`assert_main_page`]），回退需 revert 删除提交（docs/rust/main-window-switch.md §4）。
//!
//! 只移植了三个任务用到的部分（bin crate 里没人调用的 `pub` 会触发 `dead_code`）。报错文本照抄 JS 版。
//!
//! r14-ovl-trial（JS 95f96ee2）：主窗是 WASM 时 hm-ui 悬浮层页 [`OVERLAY_PAGE_WASM`] 与悬浮层包也随包（[`HM_UI_SKIP`]
//! 去掉两条）；入口页自检按 [`HmUiEntry`] 分主窗 / 悬浮层两套口径（JS `HM_UI_PAGES`）。
//!
//! R13-X1（int/r13 c33cd5ec）：`ui-size` 也经 [`main_build`] 判开关，主窗为 TS（回退）时校验完预算即跳过体积门禁。
//! int/r13 那份同名文件只移植了开关判定一段（本文件的子集，同名同形），合进 int/r14 时取本文件。

use std::path::Path;

use regex::Regex;
use serde_json::Value;

use crate::util;

/// tauri 配置（相对仓库根）。
pub const TAURI_CONF: &str = "crates/hm-app/tauri.conf.json";
/// 主窗 label（与 `windows.rs` 的 `MAIN_LABEL` 一致）。
const MAIN_LABEL: &str = "main";
/// 主窗页（相对 frontendDist；`MAIN_PAGE`）：WASM 主窗（hm-ui 主窗包）。
pub const MAIN_PAGE: &str = "index.html";
/// r15 已删除的 TS 主窗页（相对 frontendDist；`REMOVED_TS_MAIN_PAGE`）：只用来把「一行回退」的旧写法报成可读的错，
/// 以及 stage / verify 反证 TS 树里没有它。
pub const REMOVED_TS_MAIN_PAGE: &str = "renderer/index.html";
/// 悬浮层 / 独立面板页（相对 frontendDist；出货仍是 TS，同 `windows.rs` 的 `OVERLAY_PAGE`）。
pub const OVERLAY_PAGE: &str = "renderer/overlay.html";
/// r14 悬浮层试用页（相对 frontendDist 根；同 `windows.rs` 的 `OVERLAY_PAGE_WASM`）：hm-ui 的 `overlay.html`，只在设置
/// `overlayEngine = "wasm"` 时由悬浮层 / 面板窗加载。与 TS 的 `renderer/overlay.html` 不同名，装配不会互相覆盖。
pub const OVERLAY_PAGE_WASM: &str = "overlay.html";
/// hm-ui crate 与它的 trunk 产物目录（相对仓库根）。
pub const HM_UI_DIR: &str = "crates/hm-ui";
pub const HM_UI_DIST: &str = "crates/hm-ui/dist";
/// hm-ui 主窗页的源码（CSP meta 的源头）。
pub const HM_UI_INDEX_SRC: &str = "crates/hm-ui/index.html";
/// hm-ui 悬浮层页的源码（trunk copy-file 原样拷进 dist，CSP meta 须与主窗页源码逐字相同）。
pub const HM_UI_OVERLAY_SRC: &str = "crates/hm-ui/overlay.html";

/// tauri 配置对象 → 主窗的 `url`；窗口没写 `url`（或不是字符串）时按 Tauri 缺省 `index.html`。
pub fn main_window_url(conf: &Value) -> Result<String, String> {
    let Some(Value::Array(windows)) = conf.get("app").and_then(|app| app.get("windows")) else {
        return Err(format!("{TAURI_CONF} 缺 app.windows"));
    };
    let main = windows
        .iter()
        .find(|w| w.get("label").and_then(Value::as_str) == Some(MAIN_LABEL))
        .ok_or_else(|| {
            format!("{TAURI_CONF} 的 app.windows 里没有 label=\"{MAIN_LABEL}\" 的窗口")
        })?;
    Ok(match main.get("url") {
        Some(Value::String(url)) => url.clone(),
        _ => MAIN_PAGE.to_string(),
    })
}

/// 主窗 `url` 必须是 WASM 主窗页，返回 [`MAIN_PAGE`]：去掉开头的 `/`、`?` / `#` 之后的部分再比。认不出的一律报错
/// ——宁可构建期红，也不装配出一个主窗页不存在的 frontendDist。写回 r13 的回退值 `renderer/index.html` 时单独说明。
pub fn assert_main_page(url: &str) -> Result<&'static str, String> {
    let clean = url.trim_start_matches('/');
    let clean = clean.split(['?', '#']).next().unwrap_or_default();
    if clean == MAIN_PAGE {
        return Ok(MAIN_PAGE);
    }
    if clean == REMOVED_TS_MAIN_PAGE {
        return Err(format!(
            "{TAURI_CONF} 的主窗 url「{url}」是 r15 已删除的 TS 主窗页——一行回退已不可用，\
             回退需 revert 删除 TS 主窗的提交（docs/rust/main-window-switch.md §4）"
        ));
    }
    Err(format!(
        "{TAURI_CONF} 的主窗 url「{url}」不是 WASM 主窗（{MAIN_PAGE}）"
    ))
}

/// 读仓库里的 tauri 配置。
pub fn read_tauri_conf(root: &Path) -> crate::Result<Value> {
    let text = util::read_text(&root.join(TAURI_CONF))?;
    Ok(serde_json::from_str(&text)?)
}

/// 仓库当前的主窗页（读 tauri.conf.json 并按 [`assert_main_page`] 核对）。
pub fn main_page(root: &Path) -> crate::Result<&'static str> {
    Ok(assert_main_page(&main_window_url(&read_tauri_conf(
        root,
    )?)?)?)
}

// ── hm-ui 产物的装配口径 ─────────────────────────────────────────────────────────

/// hm-ui 产物里**不进** frontendDist 的路径（相对 `crates/hm-ui/dist`，`/` 分隔）：（正则, 原因）。
/// 正则与 JS 版 `HM_UI_SKIP` 的源码相同（只是 `\/` 写成 `/`）。
///
/// r14-ovl-trial：悬浮层页 `overlay.html` 与悬浮层包 `hm-ui-overlay.js` / `hm-ui-overlay_bg.wasm` 从本表移出、随包
/// （r13 时它们是没有窗口加载的 PoC）。改回「不随包」要同时把 JS 版的两条加回来、并拿掉两边 stage 的悬浮层页自检。
const HM_UI_SKIP: [(&str, &str); 4] = [
    (r"(^|/)\.", "隐藏文件 / trunk 中断后残留的 .stage"),
    (
        r"^fixtures/",
        "悬浮层 / 状态页 PoC 的样例帧（测试夹具，bundleGuard 也会拦）",
    ),
    (r"^samples/", "无宿主时的样例整帧（Tauri 下恒有宿主）"),
    (
        r"^locales/",
        "无宿主时才读的字典（有宿主时字典随 get-state 来；随包字典另在 bundle.resources）",
    ),
];

/// 装配计划：`keep` 进 frontendDist；`skip` 是（路径, 原因）。路径里的 `\` 先换成 `/`。
pub struct StagePlan {
    pub keep: Vec<String>,
    pub skip: Vec<(String, &'static str)>,
}

pub fn hm_ui_stage_plan<S: AsRef<str>>(rel_paths: &[S]) -> StagePlan {
    let rules: Vec<(Regex, &'static str)> = HM_UI_SKIP
        .iter()
        .map(|(re, why)| (util::js_re(re), *why))
        .collect();
    let mut plan = StagePlan {
        keep: Vec::new(),
        skip: Vec::new(),
    };
    for raw in rel_paths {
        let rel = raw.as_ref().replace('\\', "/");
        match rules.iter().find(|(re, _)| re.is_match(&rel)) {
            Some((_, why)) => plan.skip.push((rel, *why)),
            None => plan.keep.push(rel),
        }
    }
    plan
}

/// 主窗包运行期按相对路径取、却不在 index.html 里引用的文件（相对页面目录）：（路径, 用途）。
pub const HM_UI_REQUIRED: [(&str, &str); 5] = [
    ("styles/tokens.css", "设计令牌（boot.rs 插入）"),
    ("styles/components-main.css", "主窗组件层（boot.rs 插入）"),
    ("styles/main.css", "主窗样式（boot.rs 插入）"),
    ("icons.svg", "图标 sprite（boot.rs 注入）"),
    (
        "assets/skins/texture-1.jpg",
        "皮肤内置纹理（skin.rs asset_url）",
    ),
];

/// 悬浮层页（[`OVERLAY_PAGE_WASM`]）运行期按相对路径取的文件（相对页面目录，即 frontendDist 根）：（路径, 用途）。
/// 悬浮层三张样式表由 `boot.rs` 的 `Page::Overlay` 按页插入（与主窗三张互斥）；图标与内置纹理同主窗。
pub const HM_UI_OVERLAY_REQUIRED: [(&str, &str); 5] = [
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

/// 正则片段：ASCII 字母按 JS 非 Unicode 模式的 `i` 标志展开成 `[aA]`（不交给 Rust 的 Unicode 大小写折叠：
/// 那样 `s` 会匹配 U+017F、`k` 会匹配 U+212A），其余字符转义。
pub fn ascii_ci(name: &str) -> String {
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

/// 开标签里某属性的值：兼容双引号 / 单引号 / 不加引号（trunk `--release` 的 minify 会去掉能去的引号）。
/// 无值属性返回 `Some("")`，没有返回 `None`。
///
/// JS 版的正则以先行断言 `(?=[\s/>])` 收尾；regex crate 不支持先行断言，这里把它换成**消耗**一个同样的字符——
/// 只改变匹配的终点、不改变起点与捕获组（regex crate 是 leftmost-first 语义，与回溯引擎的优先级相同）。
pub fn tag_attr(tag: &str, name: &str) -> Option<String> {
    let re = util::js_re(&format!(
        r#"<ws>{}(?:<ws>*=<ws>*(?:"([^"]*)"|'([^']*)'|([^<ws>"'=<>`]+)))?[<ws>/>]"#,
        ascii_ci(name)
    ));
    let caps = re.captures(tag)?;
    Some(
        caps.get(1)
            .or_else(|| caps.get(2))
            .or_else(|| caps.get(3))
            .map_or_else(String::new, |m| m.as_str().to_string()),
    )
}

/// 给 CSP 的某条指令追加一个来源（`cspAddToken`）：已有则该条原样保留；同名指令每一条都追加；指令不存在时报错。
pub fn csp_add_token(csp: &str, directive: &str, token: &str) -> Result<String, String> {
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

/// HTML 里那条 CSP meta 的内容（`content="…default-src…"`）；没有返回 `None`。
pub fn csp_of(html: &str) -> Option<String> {
    util::js_re(r#"content="([^"]*default-src[^"]*)""#)
        .captures(html)
        .map(|c| c[1].to_string())
}

/// 页面里的引用 → 相对页面目录的文件路径（`/x`、`./x` 去掉前缀，`?` / `#` 之后去掉）；空、或带 scheme 的
/// （含 `data:`）返回 `None`。
pub fn dist_rel_of(reference: Option<&str>) -> Option<String> {
    let reference = reference.filter(|r| !r.is_empty())?;
    if util::js_re(r"^[a-zA-Z][a-zA-Z0-9+.-]*:").is_match(reference) {
        return None;
    }
    let stripped = util::js_re(r"^\.?/+").replace(reference, "");
    Some(
        stripped
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .to_string(),
    )
}

/// 入口页里的一个 `<script>`。
pub struct ScriptRef {
    pub src: Option<String>,
    pub kind: Option<String>,
    pub boot: bool,
    pub js: Option<String>,
    pub wasm: Option<String>,
    /// `data-entry`（悬浮层页的引导脚本固定 `overlay`，主窗页不带）
    pub entry: Option<String>,
    pub inline: bool,
}

/// 入口页里的入口引用：全部脚本、data-hm-boot 引导脚本（恰好一个时）、预载链接、CSP。
pub struct EntryRefs {
    pub scripts: Vec<ScriptRef>,
    /// `scripts` 里那个引导脚本的下标（恰好一个时）。
    pub boot: Option<usize>,
    pub boot_count: usize,
    pub preloads: Vec<Option<String>>,
    pub csp: Option<String>,
}

pub fn hm_ui_entry_refs(raw_html: &str) -> EntryRefs {
    // 同 JS `hmUiEntryRefs`：先去 HTML 注释再扫（trunk dev 档保留注释，注释里的字面 `<script …>` 会被当成脚本）
    let comment_re = util::js_re(r"<!--(?s:.)*?-->");
    let html_owned = comment_re.replace_all(raw_html, "");
    let html: &str = &html_owned;
    let script_re = util::js_re(&format!(
        r"<{}(?-u:\b)([^>]*)>((?s:.)*?)</{}<ws>*>",
        ascii_ci("script"),
        ascii_ci("script")
    ));
    let scripts: Vec<ScriptRef> = script_re
        .captures_iter(html)
        .map(|m| {
            let tag = format!("<script {}>", &m[1]);
            ScriptRef {
                src: tag_attr(&tag, "src"),
                kind: tag_attr(&tag, "type"),
                boot: tag_attr(&tag, "data-hm-boot").is_some(),
                js: tag_attr(&tag, "data-js"),
                wasm: tag_attr(&tag, "data-wasm"),
                entry: tag_attr(&tag, "data-entry"),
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
        .filter(|tag| preload_re.is_match(&tag_attr(tag, "rel").unwrap_or_default()))
        .map(|tag| tag_attr(tag, "href"))
        .collect();
    let boots: Vec<usize> = (0..scripts.len()).filter(|&i| scripts[i].boot).collect();
    EntryRefs {
        boot: (boots.len() == 1).then(|| boots[0]),
        boot_count: boots.len(),
        scripts,
        preloads,
        csp: csp_of(html),
    }
}

/// 主窗包胶水 JS / wasm 的文件名（trunk `filehash = true` 时带十六进制 hash；悬浮层包 `hm-ui-overlay*` 不算）。
const MAIN_JS_RE: &str = r"(^|/)hm-ui(-[0-9a-f]+)?\.js$";
const MAIN_WASM_RE: &str = r"(^|/)hm-ui(-[0-9a-f]+)?_bg\.wasm$";
/// 悬浮层包胶水 JS / wasm 的文件名（trunk 对 `data-type="worker"` 的链接不加 hash，固定名）。
const OVERLAY_JS_RE: &str = r"(^|/)hm-ui-overlay\.js$";
const OVERLAY_WASM_RE: &str = r"(^|/)hm-ui-overlay_bg\.wasm$";
const BOOT_JS_RE: &str = r"(^|/)boot\.js$";

/// hm-ui 的两个入口页（JS `HM_UI_PAGES` 的两个键 `main` / `overlay`；JS 版收到别的键当场抛，这里由类型排除）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HmUiEntry {
    /// 主窗页 [`MAIN_PAGE`]
    Main,
    /// r14 悬浮层试用页 [`OVERLAY_PAGE_WASM`]
    Overlay,
}

/// 一个入口页的核对口径（JS `HM_UI_PAGES[entry]`）：问题清单里的称呼、引导脚本要指向的包、`data-entry`
/// （主窗页由 trunk 注入的引导脚本不带；悬浮层页固定 `overlay`，boot.js 据此直接载悬浮层包）、运行期必需文件。
pub struct HmUiPage {
    pub label: &'static str,
    js: &'static str,
    wasm: &'static str,
    pub entry: Option<&'static str>,
    pub required: &'static [(&'static str, &'static str)],
}

impl HmUiEntry {
    pub const fn page(self) -> HmUiPage {
        match self {
            HmUiEntry::Main => HmUiPage {
                label: "主窗",
                js: MAIN_JS_RE,
                wasm: MAIN_WASM_RE,
                entry: None,
                required: &HM_UI_REQUIRED,
            },
            HmUiEntry::Overlay => HmUiPage {
                label: "悬浮层",
                js: OVERLAY_JS_RE,
                wasm: OVERLAY_WASM_RE,
                entry: Some("overlay"),
                required: &HM_UI_OVERLAY_REQUIRED,
            },
        }
    }
}

/// JS 模板串里 `${x}` 对 `string | null` 的写法：`null` 打成 `null`。
pub fn js_opt(v: Option<&str>) -> &str {
    v.unwrap_or("null")
}

/// 核一棵含 hm-ui 入口页的目录（`crates/hm-ui/dist`，或装配后的 `dist/tauri`）：返回问题清单，空 = 通过。
/// `exists(rel)`：相对页面目录的文件是否存在；`expect_csp` 给了就要求页面 CSP 与它逐字相同；`entry` 选主窗页 /
/// 悬浮层页口径（[`HmUiEntry::page`]，JS 的 `entry` 参数，缺省 `main`）。
pub fn hm_ui_page_problems(
    html: &str,
    exists: &dyn Fn(&str) -> bool,
    expect_csp: Option<&str>,
    entry: HmUiEntry,
) -> Vec<String> {
    let spec = entry.page();
    let label = spec.label;
    let mut out = Vec::new();
    let refs = hm_ui_entry_refs(html);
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
    match refs.boot {
        Some(i) if refs.boot_count == 1 => {
            let boot = &refs.scripts[i];
            for (attr, reference, re) in [
                ("src", &boot.src, BOOT_JS_RE),
                ("data-js", &boot.js, spec.js),
                ("data-wasm", &boot.wasm, spec.wasm),
            ] {
                match dist_rel_of(reference.as_deref()) {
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
            // JS `(refs.boot.entry ?? null) !== spec.entry`：无值的 `data-entry` 是空串，与「不带」不同
            if boot.entry.as_deref() != spec.entry {
                out.push(format!(
                    "{label}页引导脚本的 data-entry 应为 {}（实得 {}）",
                    spec.entry.unwrap_or("（不带）"),
                    boot.entry.as_deref().unwrap_or("（不带）")
                ));
            }
        }
        _ => out.push(format!(
            "{label}页应有且只有一个 data-hm-boot 引导脚本（实得 {}）",
            refs.boot_count
        )),
    }
    // JS `if (rel && !exists(rel))`：空串（引用是 `/` 之类）不算
    for reference in &refs.preloads {
        if let Some(rel) = dist_rel_of(reference.as_deref()).filter(|r| !r.is_empty()) {
            if !exists(&rel) {
                out.push(format!(
                    "预载链接 {} 指向的文件不存在",
                    js_opt(reference.as_deref())
                ));
            }
        }
    }
    for (rel, why) in spec.required {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js_consts;
    use serde_json::json;

    /// hm-ui 主窗页源码 CSP（与 crates/hm-ui/index.html 同一串）。
    fn ui_csp() -> String {
        let html =
            util::read_text(&util::repo_root().unwrap().join("crates/hm-ui/index.html")).unwrap();
        util::js_re(r#"http-equiv="Content-Security-Policy"<ws>+content="([^"]+)""#)
            .captures(&html)
            .map(|c| c[1].to_string())
            .expect("crates/hm-ui/index.html 缺 CSP meta")
    }

    const JS: &str = "hm-ui-341cfd74561944d8.js";
    const WASM: &str = "hm-ui-341cfd74561944d8_bg.wasm";

    /// trunk `--release` 的真实产物形状（同 src/test/mainWindowSwitch.test.ts 的 MINIFIED）。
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

    /// 同一页的源码式写法（属性带引号）。
    fn quoted(csp: &str) -> String {
        format!(
            "<!doctype html><html lang=\"zh-CN\"><head><meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\" />\
             <script type=\"module\" src=\"/boot.js\" data-hm-boot data-js=\"/{JS}\" data-wasm=\"/{WASM}\"></script>\
             <link crossorigin href=\"/{JS}\" rel=\"modulepreload\"></head><body></body></html>"
        )
    }

    /// 同 mainWindowSwitch.test.ts「w3-switch ④ / r15：主窗页只认 index.html（WASM）」。
    #[test]
    fn main_page_accepts_only_the_wasm_page() {
        let conf = |url: Option<&str>| {
            let mut main = json!({ "label": "main" });
            if let Some(url) = url {
                main["url"] = json!(url);
            }
            json!({ "app": { "windows": [{ "label": "other", "url": "x.html" }, main] } })
        };
        assert_eq!(
            main_window_url(&conf(Some("renderer/index.html"))).unwrap(),
            "renderer/index.html"
        );
        assert_eq!(main_window_url(&conf(None)).unwrap(), "index.html");
        let err =
            main_window_url(&json!({ "app": { "windows": [{ "label": "x" }] } })).unwrap_err();
        assert!(err.contains("label=\"main\""), "{err}");
        assert!(main_window_url(&json!({}))
            .unwrap_err()
            .contains("app.windows"));
        assert_eq!(assert_main_page("index.html"), Ok(MAIN_PAGE));
        assert_eq!(assert_main_page("/index.html?x=1"), Ok(MAIN_PAGE));
        assert_eq!(assert_main_page("index.html#a"), Ok(MAIN_PAGE));
        // TS 主窗 r15 已删：写回一行回退要报得出「回退需 revert」
        let removed = assert_main_page("renderer/index.html").unwrap_err();
        assert!(
            removed.contains("r15 已删除的 TS 主窗页") && removed.contains("revert"),
            "{removed}"
        );
        for bad in ["renderer/overlay.html", "wasm/index.html", ""] {
            assert!(
                assert_main_page(bad)
                    .unwrap_err()
                    .contains("不是 WASM 主窗（index.html）"),
                "{bad}"
            );
        }
        // 仓库里的主窗页取值合法
        assert_eq!(main_page(&util::repo_root().unwrap()).unwrap(), MAIN_PAGE);
    }

    /// r14-ovl-trial 起悬浮层页与悬浮层包随包（同 mainWindowSwitch.test.ts 的排除表用例）。
    #[test]
    fn stage_plan_skips_samples_locales_and_hidden() {
        let plan = hm_ui_stage_plan(&[
            "index.html",
            "boot.js",
            JS,
            WASM,
            "styles\\main.css",
            "icons.svg",
            "assets/skins/texture-1.jpg",
            "overlay.html",
            "hm-ui-overlay.js",
            "hm-ui-overlay_bg.wasm",
            "fixtures/deck-frame.json",
            "samples/appstate.sample.json",
            "locales/en-US.json",
            ".stage/x.js",
            "snippets/hm-ui-1/inline0.js",
            "a/.hidden",
        ]);
        assert_eq!(
            plan.keep,
            [
                "index.html",
                "boot.js",
                JS,
                WASM,
                "styles/main.css",
                "icons.svg",
                "assets/skins/texture-1.jpg",
                "overlay.html",
                "hm-ui-overlay.js",
                "hm-ui-overlay_bg.wasm",
                "snippets/hm-ui-1/inline0.js",
            ]
        );
        let skipped: Vec<&str> = plan.skip.iter().map(|(rel, _)| rel.as_str()).collect();
        assert_eq!(
            skipped,
            [
                "fixtures/deck-frame.json",
                "samples/appstate.sample.json",
                "locales/en-US.json",
                ".stage/x.js",
                "a/.hidden",
            ]
        );
    }

    #[test]
    fn tag_attr_and_dist_rel_follow_js() {
        let t = |tag: &str, name: &str| tag_attr(tag, name);
        assert_eq!(
            t("<script data-hm-boot src=/boot.js type=module>", "src").as_deref(),
            Some("/boot.js")
        );
        assert_eq!(
            t(
                "<script data-hm-boot src=/boot.js type=module>",
                "data-hm-boot"
            )
            .as_deref(),
            Some("")
        );
        assert_eq!(t("<script data-src=\"x\" type=\"module\">", "src"), None);
        assert_eq!(
            t("<link rel='preload' href='/a.wasm'>", "href").as_deref(),
            Some("/a.wasm")
        );
        // 大小写不敏感；等号两侧可有空白
        assert_eq!(
            t("<SCRIPT SRC = \"/x.js\">", "src").as_deref(),
            Some("/x.js")
        );
        // 先行断言的回溯：不加引号的值后面紧跟引号时，退到值里最后一个 `/` 之前（JS 同此结果）
        assert_eq!(t("<a href=ab/cd\"e>", "href").as_deref(), Some("ab"));
        // 带值的写法整体不成立时退回「无值属性」
        assert_eq!(t("<a href=\"x\"y>", "href"), None);
        assert_eq!(t("<a href >", "href").as_deref(), Some(""));
        // JS 非 Unicode 的 i：U+017F 不等于 s
        assert_eq!(t("<script \u{17F}rc=/x.js>", "src"), None);

        assert_eq!(dist_rel_of(Some("/hm-ui.js")).as_deref(), Some("hm-ui.js"));
        assert_eq!(
            dist_rel_of(Some("./styles/main.css?v=1")).as_deref(),
            Some("styles/main.css")
        );
        assert_eq!(dist_rel_of(Some(".x/y")).as_deref(), Some(".x/y"));
        assert_eq!(dist_rel_of(Some("data:,")), None);
        assert_eq!(dist_rel_of(Some("https://x/y.js")), None);
        assert_eq!(dist_rel_of(Some("")), None);
        assert_eq!(dist_rel_of(None), None);
    }

    #[test]
    fn entry_refs_and_page_problems() {
        let csp = ui_csp();
        for html in [minified(&csp), quoted(&csp)] {
            let refs = hm_ui_entry_refs(&html);
            assert_eq!(refs.boot_count, 1);
            let boot = &refs.scripts[refs.boot.unwrap()];
            assert_eq!(boot.src.as_deref(), Some("/boot.js"));
            assert_eq!(boot.js.as_deref(), Some(&*format!("/{JS}")));
            assert_eq!(boot.wasm.as_deref(), Some(&*format!("/{WASM}")));
            assert_eq!(refs.csp.as_deref(), Some(&*csp));
            assert!(refs.preloads.contains(&Some(format!("/{JS}"))));
            assert!(refs
                .scripts
                .iter()
                .all(|s| !s.inline && s.kind.as_deref() == Some("module")));
        }
        // trunk dev 档保留注释：注释里的字面 <script …> 不算脚本（同 JS mainWindowSwitch 用例）
        let commented = format!(
            "<!-- 说明：trunk 默认注入内联 <script type=\"module\">，这里改成外链 -->\n{}",
            minified(&csp)
        );
        let refs = hm_ui_entry_refs(&commented);
        assert_eq!(refs.boot_count, 1);
        assert!(refs.scripts.iter().all(|s| !s.inline));
        assert_eq!(refs.csp.as_deref(), Some(&*csp));

        let mut all: Vec<String> = vec!["boot.js".into(), JS.into(), WASM.into()];
        all.extend(HM_UI_REQUIRED.iter().map(|(rel, _)| rel.to_string()));
        let has = |r: &str| all.iter().any(|a| a == r);
        let html = minified(&csp);
        assert_eq!(
            hm_ui_page_problems(&html, &has, Some(&csp), HmUiEntry::Main),
            Vec::<String>::new()
        );
        let joined = |p: Vec<String>| p.join("\n");
        let without_wasm = |r: &str| r != WASM && has(r);
        assert!(joined(hm_ui_page_problems(
            &html,
            &without_wasm,
            None,
            HmUiEntry::Main
        ))
        .contains(&format!("data-wasm 指向的 {WASM} 不存在")));
        let without_tex = |r: &str| r != "assets/skins/texture-1.jpg" && has(r);
        assert!(joined(hm_ui_page_problems(
            &html,
            &without_tex,
            None,
            HmUiEntry::Main
        ))
        .contains("缺 assets/skins/texture-1.jpg（皮肤内置纹理（skin.rs asset_url））"));
        assert!(joined(hm_ui_page_problems(
            &html,
            &has,
            Some("default-src x"),
            HmUiEntry::Main
        ))
        .contains("CSP 与期望不一致"));
        let inline = html.replace("</head>", "<script>alert(1)</script></head>");
        assert!(
            joined(hm_ui_page_problems(&inline, &has, None, HmUiEntry::Main)).contains("内联脚本")
        );
        let overlay_js = html.replace(&format!("data-js=/{JS}"), "data-js=/hm-ui-overlay.js");
        assert!(joined(hm_ui_page_problems(
            &overlay_js,
            &|_| true,
            None,
            HmUiEntry::Main
        ))
        .contains("data-js「/hm-ui-overlay.js」不是主窗包产物"));
        let no_boot = util::js_re(r"<script(?s:.)*?</script>").replace(&html, "");
        assert!(joined(hm_ui_page_problems(
            &no_boot,
            &|_| true,
            None,
            HmUiEntry::Main
        ))
        .contains("data-hm-boot 引导脚本（实得 0）"));
        // 没有 type 的外链脚本按 JS `String(null)` 报
        let no_type = html.replace(" type=module></script>", "></script>");
        assert!(
            joined(hm_ui_page_problems(&no_type, &has, None, HmUiEntry::Main))
                .contains("脚本 /boot.js 必须是 type=module")
        );
        assert!(joined(hm_ui_page_problems(
            "<html></html>",
            &has,
            None,
            HmUiEntry::Main
        ))
        .contains("主窗页缺 CSP meta"));
    }

    /// 同 overlayEngineTrial.test.ts「CSP 一致……入口页口径各管各的包」的口径段：仓库悬浮层页源码按悬浮层口径零问题；
    /// 缺 data-entry、指向主窗包、主窗页误带 data-entry 各报各的。
    #[test]
    fn overlay_entry_checks_its_own_bundle() {
        let src =
            util::read_text(&util::repo_root().unwrap().join("crates/hm-ui/overlay.html")).unwrap();
        let csp = csp_of(&src).expect("crates/hm-ui/overlay.html 缺 CSP meta");
        assert_eq!(csp, ui_csp(), "悬浮层页与主窗页源码 CSP 不同");
        let all = |_: &str| true;
        assert_eq!(
            hm_ui_page_problems(&src, &all, Some(&csp), HmUiEntry::Overlay),
            Vec::<String>::new()
        );
        assert_eq!(
            hm_ui_entry_refs(&src)
                .scripts
                .iter()
                .find(|s| s.boot)
                .and_then(|s| s.entry.clone()),
            Some("overlay".to_string())
        );
        let problems = |html: &str, entry| hm_ui_page_problems(html, &all, None, entry).join("\n");
        let no_entry = util::js_re(r#"<ws>+data-entry="overlay""#).replace(&src, "");
        assert!(problems(&no_entry, HmUiEntry::Overlay)
            .contains("悬浮层页引导脚本的 data-entry 应为 overlay（实得 （不带））"));
        let main_js = src.replace(
            "data-js=\"/hm-ui-overlay.js\"",
            &format!("data-js=\"/{JS}\""),
        );
        assert!(problems(&main_js, HmUiEntry::Overlay)
            .contains(&format!("data-js「/{JS}」不是悬浮层包产物")));
        let main_with_entry =
            minified(&csp).replace("data-hm-boot ", "data-hm-boot data-entry=overlay ");
        assert!(problems(&main_with_entry, HmUiEntry::Main)
            .contains("主窗页引导脚本的 data-entry 应为 （不带）（实得 overlay）"));
        // 悬浮层口径要悬浮层的三张样式表
        let no_style = |r: &str| r != "styles/components-overlay.css";
        assert!(
            hm_ui_page_problems(&src, &no_style, None, HmUiEntry::Overlay)
                .join("\n")
                .contains("缺 styles/components-overlay.css（悬浮层组件层（boot.rs 插入））")
        );
        assert!(hm_ui_page_problems(&src, &all, None, HmUiEntry::Overlay)
            .iter()
            .all(|p| !p.contains("主窗")));
    }

    /// 常量与 `scripts/lib/mainWindow.mjs` 同值（同 r13-xtask ③）。
    #[test]
    fn constants_match_js() {
        let js = js_consts::script("lib/mainWindow.mjs");
        for (name, rust) in [
            ("TAURI_CONF", TAURI_CONF),
            ("MAIN_LABEL", MAIN_LABEL),
            ("MAIN_PAGE", MAIN_PAGE),
            ("REMOVED_TS_MAIN_PAGE", REMOVED_TS_MAIN_PAGE),
            ("OVERLAY_PAGE", OVERLAY_PAGE),
            ("OVERLAY_PAGE_WASM", OVERLAY_PAGE_WASM),
            ("HM_UI_DIR", HM_UI_DIR),
            ("HM_UI_DIST", HM_UI_DIST),
            ("HM_UI_INDEX_SRC", HM_UI_INDEX_SRC),
            ("HM_UI_OVERLAY_SRC", HM_UI_OVERLAY_SRC),
        ] {
            assert_eq!(js_consts::string(&js, name), rust, "{name}");
        }
        let required: Vec<&str> = HM_UI_REQUIRED.iter().flat_map(|(a, b)| [*a, *b]).collect();
        assert_eq!(js_consts::string_list(&js, "HM_UI_REQUIRED"), required);
        let overlay_required: Vec<&str> = HM_UI_OVERLAY_REQUIRED
            .iter()
            .flat_map(|(a, b)| [*a, *b])
            .collect();
        assert_eq!(
            js_consts::string_list(&js, "HM_UI_OVERLAY_REQUIRED"),
            overlay_required
        );
        // HM_UI_PAGES 里的字符串字面量：两页的称呼与悬浮层页的 data-entry（主窗页 entry: null）
        let (main, overlay) = (HmUiEntry::Main.page(), HmUiEntry::Overlay.page());
        assert_eq!(main.entry, None);
        assert_eq!(
            js_consts::string_list(&js, "HM_UI_PAGES"),
            [main.label, overlay.label, overlay.entry.unwrap()]
        );
        assert!(js_consts::rhs(&js, "HM_UI_PAGES").contains("required: HM_UI_OVERLAY_REQUIRED,"));
        // HM_UI_SKIP：正则源码（`\/` 归一成 `/`）与原因逐条相同。正则字面量里有 `\//`，js_consts 会把它当成
        // 行注释，所以这里直接按「声明行 … 行首 `]);`」截取
        let start = js.find("export const HM_UI_SKIP = ").unwrap();
        let skip = &js[start..start + js[start..].find("\n]);").unwrap()];
        let res: Vec<String> = Regex::new(r"re:\s*/(.*?)/[a-z]*,")
            .unwrap()
            .captures_iter(skip)
            .map(|c| c[1].replace(r"\/", "/"))
            .collect();
        let whys: Vec<String> = Regex::new(r"why:\s*'([^']*)'")
            .unwrap()
            .captures_iter(skip)
            .map(|c| c[1].to_string())
            .collect();
        assert_eq!(res, HM_UI_SKIP.map(|(re, _)| re));
        assert_eq!(whys, HM_UI_SKIP.map(|(_, why)| why));
        for (name, rust) in [
            ("MAIN_JS_RE", MAIN_JS_RE),
            ("MAIN_WASM_RE", MAIN_WASM_RE),
            ("OVERLAY_JS_RE", OVERLAY_JS_RE),
            ("OVERLAY_WASM_RE", OVERLAY_WASM_RE),
        ] {
            let src = js_consts::rhs(&js, name);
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
            "`${label}页有内联脚本（CSP script-src 不放行内联，会被拦下）`",
            "`${label}页应有且只有一个 data-hm-boot 引导脚本（实得 ${refs.bootCount}）`",
            "`引导脚本的 ${attr}「${ref}」不是${label}包产物`",
            "`${label}页 CSP 与期望不一致\\n    实际：${refs.csp}\\n    期望：${expectCsp}`",
            "是 r15 已删除的 TS 主窗页——一行回退已不可用，",
            "'回退需 revert 删除 TS 主窗的提交（docs/rust/main-window-switch.md §4）'",
            "`${TAURI_CONF} 的主窗 url「${url}」不是 WASM 主窗（${MAIN_PAGE}）`",
        ] {
            assert!(js.contains(needle), "mainWindow.mjs 变了：{needle}");
        }
    }
}
