//! `scripts/lib/mainWindow.mjs` 的主窗开关部分（R13-X1，fix13-ci-docs）：`ui-size` 按主窗开关跳过体积门禁用。
//!
//! **唯一开关**是 `crates/hm-app/tauri.conf.json` 里 label = `main` 那扇窗的 `url`（相对 frontendDist）：
//! `index.html` → WASM 主窗（hm-ui 主窗包装配在 `dist/tauri` 根）；`renderer/index.html` → TS 主窗（回退）。
//!
//! 只移植了开关判定这一段；与 r14-xtask-port 的 `xtask/src/main_window.rs`（另含 hm-ui 产物装配口径）逐行同源，合进
//! int/r14 时以那一份为准（它是本文件的超集，`main_build` / `MainBuild` / `TAURI_CONF` / `MAIN_PAGE_TS` 同名同形）。
//! 报错文本照抄 JS 版。

use std::path::Path;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js_consts;
    use serde_json::json;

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

    /// 常量与 `scripts/lib/mainWindow.mjs` 同值（同 r13-xtask ③）。
    #[test]
    fn constants_match_js() {
        let js = js_consts::script("lib/mainWindow.mjs");
        assert_eq!(js_consts::string(&js, "TAURI_CONF"), TAURI_CONF);
        assert_eq!(js_consts::string(&js, "MAIN_LABEL"), MAIN_LABEL);
        assert_eq!(
            js_consts::string_list(&js, "MAIN_PAGES"),
            [MAIN_PAGE_WASM, MAIN_PAGE_TS]
        );
    }
}
