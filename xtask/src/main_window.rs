//! `scripts/lib/mainWindow.mjs` 的移植（r14-xtask-port）：主窗开关与 hm-ui 产物口径，供 `build-ui` / `stage-tauri`
//! 共用。
//!
//! **唯一开关**是 `crates/hm-app/tauri.conf.json` 里 label = `main` 那扇窗的 `url`（相对 frontendDist）：
//! `index.html` → WASM 主窗（hm-ui 主窗包装配在 `dist/tauri` 根）；`renderer/index.html` → TS 主窗（回退）。
//!
//! 只移植了 `build-ui` 与 `stage-tauri` 用到的部分；`cspAddToken` / `HM_UI_INDEX_SRC`（verify-production-build 用）、
//! `OVERLAY_PAGE` 与 `smokeMainBuild`（cascade-smoke 用）等到移植对应脚本时再补（bin crate 里没人调用的 `pub`
//! 会触发 `dead_code`）。报错文本照抄 JS 版。

use std::path::Path;

use regex::Regex;
use serde_json::Value;

use crate::util;

/// tauri 配置（相对仓库根）。
pub const TAURI_CONF: &str = "crates/hm-app/tauri.conf.json";
/// 主窗 label（与 `windows.rs` 的 `MAIN_LABEL` 一致）。
const MAIN_LABEL: &str = "main";
/// WASM 主窗页（相对 frontendDist；`MAIN_PAGES.wasm`）。
pub const MAIN_PAGE_WASM: &str = "index.html";
/// TS 主窗页（相对 frontendDist；`MAIN_PAGES.ts`）。
pub const MAIN_PAGE_TS: &str = "renderer/index.html";
/// hm-ui crate 与它的 trunk 产物目录（相对仓库根）。
pub const HM_UI_DIR: &str = "crates/hm-ui";
pub const HM_UI_DIST: &str = "crates/hm-ui/dist";

/// 主窗是哪一种构建（JS 版的 `'wasm'` / `'ts'`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainBuild {
    Wasm,
    Ts,
}

/// `MAIN_PAGES` 的条目顺序（`Object.entries` 序：wasm 在前）。
const MAIN_PAGES: [(MainBuild, &str); 2] = [
    (MainBuild::Wasm, MAIN_PAGE_WASM),
    (MainBuild::Ts, MAIN_PAGE_TS),
];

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
        _ => MAIN_PAGE_WASM.to_string(),
    })
}

/// 主窗 `url` → 构建种类：去掉开头的 `/`、`?` / `#` 之后的部分再比。认不出的一律报错——宁可构建期红，也不装配出
/// 一个主窗页不存在的 frontendDist。
pub fn main_build_of(url: &str) -> Result<MainBuild, String> {
    let clean = url.trim_start_matches('/');
    let clean = clean.split(['?', '#']).next().unwrap_or_default();
    MAIN_PAGES
        .iter()
        .find(|(_, page)| clean == *page)
        .map(|(build, _)| *build)
        .ok_or_else(|| {
            format!(
                "{TAURI_CONF} 的主窗 url「{url}」既不是 WASM 主窗（{MAIN_PAGE_WASM}）也不是 TS 主窗（{MAIN_PAGE_TS}）"
            )
        })
}

/// 读仓库里的 tauri 配置。
pub fn read_tauri_conf(root: &Path) -> crate::Result<Value> {
    let text = util::read_text(&root.join(TAURI_CONF))?;
    Ok(serde_json::from_str(&text)?)
}

/// 仓库当前的主窗构建。
pub fn main_build(root: &Path) -> crate::Result<MainBuild> {
    Ok(main_build_of(&main_window_url(&read_tauri_conf(root)?)?)?)
}

// ── hm-ui 产物的装配口径 ─────────────────────────────────────────────────────────

/// hm-ui 产物里**不进** frontendDist 的路径（相对 `crates/hm-ui/dist`，`/` 分隔）：（正则, 原因）。
/// 正则与 JS 版 `HM_UI_SKIP` 的源码相同（只是 `\/` 写成 `/`）。
const HM_UI_SKIP: [(&str, &str); 6] = [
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
    (
        r"^overlay\.html$",
        "悬浮层 PoC 页（本波悬浮层 / 独立面板仍是 TS 的 renderer/overlay.html）",
    ),
    (
        r"^hm-ui-overlay(\.js|_bg\.wasm)$",
        "悬浮层包（没有窗口加载它）",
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

/// 正则片段：ASCII 字母按 JS 非 Unicode 模式的 `i` 标志展开成 `[aA]`（不交给 Rust 的 Unicode 大小写折叠：
/// 那样 `s` 会匹配 U+017F、`k` 会匹配 U+212A），其余字符转义。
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

/// 主窗页里的一个 `<script>`。
pub struct ScriptRef {
    pub src: Option<String>,
    pub kind: Option<String>,
    pub boot: bool,
    pub js: Option<String>,
    pub wasm: Option<String>,
    pub inline: bool,
}

/// 主窗页里的入口引用：全部脚本、data-hm-boot 引导脚本（恰好一个时）、预载链接、CSP。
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
const BOOT_JS_RE: &str = r"(^|/)boot\.js$";

/// JS 模板串里 `${x}` 对 `string | null` 的写法：`null` 打成 `null`。
fn js_opt(v: Option<&str>) -> &str {
    v.unwrap_or("null")
}

/// 核一棵含 hm-ui 主窗页的目录（`crates/hm-ui/dist`，或装配后的 `dist/tauri`）：返回问题清单，空 = 通过。
/// `exists(rel)`：相对页面目录的文件是否存在；`expect_csp` 给了就要求页面 CSP 与它逐字相同。
pub fn hm_ui_page_problems(
    html: &str,
    exists: &dyn Fn(&str) -> bool,
    expect_csp: Option<&str>,
) -> Vec<String> {
    let mut out = Vec::new();
    let refs = hm_ui_entry_refs(html);
    for s in &refs.scripts {
        if s.inline {
            out.push("主窗页有内联脚本（CSP script-src 不放行内联，会被拦下）".to_string());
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
                ("data-js", &boot.js, MAIN_JS_RE),
                ("data-wasm", &boot.wasm, MAIN_WASM_RE),
            ] {
                match dist_rel_of(reference.as_deref()) {
                    Some(rel) if util::js_re(re).is_match(&rel) => {
                        if !exists(&rel) {
                            out.push(format!("引导脚本的 {attr} 指向的 {rel} 不存在"));
                        }
                    }
                    _ => out.push(format!(
                        "引导脚本的 {attr}「{}」不是主窗包产物",
                        js_opt(reference.as_deref())
                    )),
                }
            }
        }
        _ => out.push(format!(
            "主窗页应有且只有一个 data-hm-boot 引导脚本（实得 {}）",
            refs.boot_count
        )),
    }
    for reference in &refs.preloads {
        if let Some(rel) = dist_rel_of(reference.as_deref()) {
            if !exists(&rel) {
                out.push(format!(
                    "预载链接 {} 指向的文件不存在",
                    js_opt(reference.as_deref())
                ));
            }
        }
    }
    for (rel, why) in HM_UI_REQUIRED {
        if !exists(rel) {
            out.push(format!("缺 {rel}（{why}）"));
        }
    }
    match (&refs.csp, expect_csp) {
        (None, _) => out.push("主窗页缺 CSP meta".to_string()),
        (Some(csp), Some(expect)) if csp != expect => out.push(format!(
            "主窗页 CSP 与期望不一致\n    实际：{csp}\n    期望：{expect}"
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

    #[test]
    fn main_switch_accepts_only_the_two_pages() {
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
        assert_eq!(main_build_of("index.html"), Ok(MainBuild::Wasm));
        assert_eq!(main_build_of("/index.html?x=1"), Ok(MainBuild::Wasm));
        assert_eq!(main_build_of("renderer/index.html"), Ok(MainBuild::Ts));
        assert_eq!(main_build_of("index.html#a"), Ok(MainBuild::Wasm));
        for bad in ["renderer/overlay.html", "wasm/index.html", ""] {
            assert!(main_build_of(bad).unwrap_err().contains("既不是"), "{bad}");
        }
        // 仓库里的开关取值合法
        assert!(main_build(&util::repo_root().unwrap()).is_ok());
    }

    #[test]
    fn stage_plan_skips_poc_samples_locales_and_hidden() {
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
                "snippets/hm-ui-1/inline0.js",
            ]
        );
        let skipped: Vec<&str> = plan.skip.iter().map(|(rel, _)| rel.as_str()).collect();
        assert_eq!(
            skipped,
            [
                "overlay.html",
                "hm-ui-overlay.js",
                "hm-ui-overlay_bg.wasm",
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
            hm_ui_page_problems(&html, &has, Some(&csp)),
            Vec::<String>::new()
        );
        let joined = |p: Vec<String>| p.join("\n");
        let without_wasm = |r: &str| r != WASM && has(r);
        assert!(joined(hm_ui_page_problems(&html, &without_wasm, None))
            .contains(&format!("data-wasm 指向的 {WASM} 不存在")));
        let without_tex = |r: &str| r != "assets/skins/texture-1.jpg" && has(r);
        assert!(joined(hm_ui_page_problems(&html, &without_tex, None))
            .contains("缺 assets/skins/texture-1.jpg（皮肤内置纹理（skin.rs asset_url））"));
        assert!(
            joined(hm_ui_page_problems(&html, &has, Some("default-src x")))
                .contains("CSP 与期望不一致")
        );
        let inline = html.replace("</head>", "<script>alert(1)</script></head>");
        assert!(joined(hm_ui_page_problems(&inline, &has, None)).contains("内联脚本"));
        let overlay_js = html.replace(&format!("data-js=/{JS}"), "data-js=/hm-ui-overlay.js");
        assert!(joined(hm_ui_page_problems(&overlay_js, &|_| true, None))
            .contains("data-js「/hm-ui-overlay.js」不是主窗包产物"));
        let no_boot = util::js_re(r"<script(?s:.)*?</script>").replace(&html, "");
        assert!(joined(hm_ui_page_problems(&no_boot, &|_| true, None))
            .contains("data-hm-boot 引导脚本（实得 0）"));
        // 没有 type 的外链脚本按 JS `String(null)` 报
        let no_type = html.replace(" type=module></script>", "></script>");
        assert!(joined(hm_ui_page_problems(&no_type, &has, None))
            .contains("脚本 /boot.js 必须是 type=module"));
        assert!(
            joined(hm_ui_page_problems("<html></html>", &has, None)).contains("主窗页缺 CSP meta")
        );
    }

    /// 常量与 `scripts/lib/mainWindow.mjs` 同值（同 r13-xtask ③）。
    #[test]
    fn constants_match_js() {
        let js = js_consts::script("lib/mainWindow.mjs");
        assert_eq!(js_consts::string(&js, "TAURI_CONF"), TAURI_CONF);
        assert_eq!(js_consts::string(&js, "MAIN_LABEL"), MAIN_LABEL);
        assert_eq!(js_consts::string(&js, "HM_UI_DIR"), HM_UI_DIR);
        assert_eq!(js_consts::string(&js, "HM_UI_DIST"), HM_UI_DIST);
        assert_eq!(
            js_consts::string_list(&js, "MAIN_PAGES"),
            [MAIN_PAGE_WASM, MAIN_PAGE_TS]
        );
        let required: Vec<&str> = HM_UI_REQUIRED.iter().flat_map(|(a, b)| [*a, *b]).collect();
        assert_eq!(js_consts::string_list(&js, "HM_UI_REQUIRED"), required);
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
        for (name, rust) in [("MAIN_JS_RE", MAIN_JS_RE), ("MAIN_WASM_RE", MAIN_WASM_RE)] {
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
        assert!(js.contains(r"['src', refs.boot.src, /(^|\/)boot\.js$/]"));
    }
}
