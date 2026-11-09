//! 删 TS 前补锁：TS 用例整体删除之后仍随产物出货、此前只有 TS 用例在锁的两样东西，在真 Chromium 里补行为锁。
//!
//! - TSPORT-B-01 ~ 03：hm-ui 引导脚本 `crates/hm-ui/boot.js`（产物根目录 `boot.js`；主窗 / 悬浮层两个 WASM 包都经它起，是
//!   wasm 起来之前唯一在跑的代码）。接替 `src/test/hmUiBootJs.test.ts` 的 4 条 happy-dom 用例（a559ba34 之后新建）。
//! - 主窗样式（产物 `styles/{tokens,components-main,main}.css`，WASM 主窗照样加载）的 UI10 中文最小字号兜底。
//!   接替 `src/test/r8UiCascade.test.ts`「NEW-ui-css-03」里 UI10（f32afc7c）新增的断言。
//! - 共享向量对拍（`tsp_b05`）：boot.js 与 Rust 两侧读同一份向量 `crates/hm-ui/boot-vectors.json`（选包规则、首屏预写的 token 白名单与
//!   值长上限），JS 一侧在这里跑产物 boot.js，Rust 一侧是 hm-ui 的原生单测。
//!
//! 都不走 [`Smoke::with_page`]（不开主窗、不注入宿主替身）：新上下文里先开一页同源的纯文本（产物里的 `boot.js` 本身——静态
//! 服务按 text/javascript 发、不带 CSP，`data:` 胶水模块与 CSSOM 写样式都不受拦），再照 Playwright `setContent` 的做法
//! `document.open / write` 换成场景自己的 HTML。`document.open` 不换全局对象：事先挂在 `window` 上的桩（`__TAURI__`、
//! `console.error`、`localStorage` 访问器）与种进 localStorage 的缓存都留着。每个子场景一个新上下文（localStorage 互不串）。

use super::checks::Outcome;
use super::Smoke;
use crate::browser::{PageOpts, Tab, R};
use crate::jobj;
use crate::json::{self, JsExt};
use serde_json::Value;

fn outcome(pass: bool, detail: Value, expect: &str) -> Outcome {
    Outcome {
        pass,
        detail,
        expect: json::js(expect),
    }
}

/// 场景页的落脚处：产物里一定有的同源纯文本（不带 `page` 参数——boot.js 看 `?page=` 选包）。
const HARNESS_PATH: &str = "boot.js?tsport-b";
const BOOT_TIMEOUT_MS: u64 = 10_000;

/// 记账桩：`window.__tsp` 收胶水探针 / 宿主调用 / 回包表；`console.error` 只计数（boot.js 的 bootFailed 第一句就是它，
/// 之后同步写完横幅，所以计数 > 0 即「失败兜底已落定」）。
const SETUP_JS: &str =
    "(() => { window.__tsp = { calls: [], replies: {}, failed: 0, init: false, atImport: null }; \
     console.error = () => { window.__tsp.failed += 1; }; return true; })()";

/// Tauri `core.invoke` 桩：记下 `[cmd, args]`；`__tsp.replies[cmd]` 有就照它回（可同步抛），否则回 `undefined`。
const TAURI_STUB_JS: &str = "(() => { window.__TAURI__ = { core: { invoke(cmd, args) { \
     window.__tsp.calls.push([cmd, args === undefined ? null : args]); const reply = window.__tsp.replies[cmd]; \
     return reply ? reply() : Promise.resolve(); } } }; return true; })()";

/// 上次生效的皮肤缓存：两条合规 token + 四条该拒的（非 --hm- 前缀 / 大写 / 超 200 字 / 不是字符串），meta 浅色 + 框式职业色。
const SEED_SKIN_JS: &str = "(() => { localStorage.setItem('hm.skin.vars', JSON.stringify({ '--hm-accent': '#3366ff', \
     '--hm-base': '#f4f1ea', color: 'red', '--HM-UPPER': 'x', '--hm-long': 'x'.repeat(201), '--hm-num': 5 })); \
     localStorage.setItem('hm.skin.meta', JSON.stringify({ base: 'light', classScheme: 'frame' })); return true; })()";

/// 探针胶水 JS：**求值时**（= boot.js 的 `import` 那一刻）拍一下 `<html>`；默认导出充当 wasm-bindgen 的 init。
const PROBE_GLUE: &str = "const probe = window.__tsp; const root = document.documentElement; \
     probe.atImport = { accent: root.style.getPropertyValue('--hm-accent').trim(), base: root.dataset.base ?? null, \
     classScheme: root.dataset.classScheme ?? null }; export default async function init() { probe.init = true; }";

/// 一求值就抛的胶水 JS：代表胶水 JS / wasm 404、CSP 拦下 WebAssembly 编译、wasm 校验或实例化失败。
const BROKEN_GLUE: &str = "throw new Error('glue  404\\n not found');";

const PRIMED: &str = r##"{"accent":"#3366ff","base":"light","classScheme":"frame"}"##;
const NOT_PRIMED: &str = r#"{"accent":"","base":null,"classScheme":null}"#;

/// 换成「`body` + 一枚 boot.js 引导标签」的文档（trunk pattern_script 的形状；`data-js` 是场景自己的 `data:` 胶水模块，
/// `data-wasm` 给空的 data URL——胶水桩不真去取）。
fn write_boot_doc(body: &str, glue: &str, overlay: bool) -> String {
    format!(
        "((body, glue, overlay) => {{ const js = 'data:text/javascript,' + encodeURIComponent(glue); \
         const entry = overlay ? ' data-entry=\"overlay\"' : ''; document.open(); \
         document.write('<!doctype html><html><head><meta charset=\"utf-8\"></head><body>' + body + \
         '<script type=\"module\" src=\"/boot.js\" data-hm-boot data-js=\"' + js + \
         '\" data-wasm=\"data:application/wasm;base64,\"' + entry + '></' + 'script></body></html>'); \
         document.close(); return true; }})({}, {}, {overlay})",
        json::js(body).to_compact(),
        json::js(glue).to_compact(),
    )
}

/// 页面里已有的静态横幅（主窗壳 / 状态页照 index.html 渲染的那条；`hidden` = 还没出事）。
fn static_banner(text: &str, hidden: bool) -> String {
    format!(
        "<div id=\"fatal-banner\" class=\"fatal-banner{}\" role=\"alert\"><span id=\"fatal-banner-text\">{text}</span></div>",
        if hidden { " hidden" } else { "" }
    )
}

/// 横幅现状（P2-2 / U7 共用）。
const BANNER_PROBE: &str =
    "(() => { const $ = (id) => document.getElementById(id); const banner = $('fatal-banner'); \
     return { banners: document.querySelectorAll('#fatal-banner').length, \
       hidden: banner ? banner.classList.contains('hidden') : null, \
       text: $('fatal-banner-text')?.textContent ?? banner?.textContent ?? '', \
       logs: !!$('fatal-banner-logs'), diag: !!$('fatal-banner-diag'), \
       logsInBanner: !!banner && $('fatal-banner-logs')?.parentElement === banner, \
       calls: window.__tsp.calls.map((c) => c[0]), init: window.__tsp.init }; })()";

impl Smoke {
    /// 新上下文 + 同源纯文本页；`f` 里先装桩、再 `document.open / write`。
    async fn with_blank<T>(&self, f: impl AsyncFnOnce(&Tab) -> R<T>) -> R<T> {
        let tab = self
            .session
            .new_tab(&PageOpts {
                width: 1280,
                height: 800,
                color_scheme: "dark",
                locale: Some("zh-CN".to_owned()),
                timezone: Some("Asia/Shanghai"),
                init_scripts: Vec::new(),
                collect_logs: false,
            })
            .await?;
        let result = async {
            tab.goto(&format!("{}/{HARNESS_PATH}", self.origin)).await?;
            tab.eval(SETUP_JS).await?;
            f(&tab).await
        }
        .await;
        self.session.close_tab(tab).await;
        result
    }

    /// 起一遍会失败的引导（胶水 JS 一求值就抛），等 bootFailed 落定后读横幅现状。
    async fn failing_boot(&self, body: &str, tauri: bool, overlay: bool) -> R<Value> {
        let doc = write_boot_doc(body, BROKEN_GLUE, overlay);
        self.with_blank(async |tab: &Tab| {
            if tauri {
                tab.eval(TAURI_STUB_JS).await?;
            }
            tab.eval(&doc).await?;
            tab.wait_for("window.__tsp.failed > 0", BOOT_TIMEOUT_MS)
                .await?;
            tab.eval(BANNER_PROBE).await
        })
        .await
    }

    /* ───────── hmUiBootJs「R13-X2」两条 ───────── */
    /// 原 TS 用例：`R13-X2：主窗包在 import 胶水 JS 之前按 TS primeSkinFromCache 口径预写 <html>（白名单 / ≤200 字 / meta）`
    /// 与 `R13-X2：皮肤关闭 / 缓存损坏 / localStorage 不可用时静默跳过；悬浮层包不预写；都照常 init`。
    pub(super) async fn tsp_b01(&self) -> R<Outcome> {
        let primed_doc = write_boot_doc("", PROBE_GLUE, false);
        let primed = self
            .with_blank(async |tab: &Tab| {
                tab.eval(SEED_SKIN_JS).await?;
                tab.eval(&primed_doc).await?;
                tab.wait_for("!!window.__HM_BOOT__", BOOT_TIMEOUT_MS)
                    .await?;
                tab.eval(
                    "(() => { const s = document.documentElement.style; return { atImport: window.__tsp.atImport, \
                     init: window.__tsp.init, base: s.getPropertyValue('--hm-base').trim(), \
                     written: ['color', '--HM-UPPER', '--hm-long', '--hm-num'].filter((k) => s.getPropertyValue(k) !== '') }; })()",
                )
                .await
            })
            .await?;
        let mut pass = primed.prop("atImport").to_compact() == PRIMED
            && primed.prop("init").truthy()
            && primed.prop("base").as_str() == Some("#f4f1ea")
            && primed.prop("written").items().is_empty();

        // (名字, 布置脚本, 悬浮层包)
        let cases: [(&str, &str, bool); 5] = [
            (
                "hm.skin.enabled = \"false\"",
                "(() => { localStorage.setItem('hm.skin.enabled', 'false'); return true; })()",
                false,
            ),
            (
                "缓存不是合法 JSON",
                "(() => { localStorage.clear(); localStorage.setItem('hm.skin.vars', '{\"--hm-accent\": \"#3366ff\"'); \
                 localStorage.setItem('hm.skin.meta', '{\"base\":\"light\"}'); return true; })()",
                false,
            ),
            (
                "缓存是数组",
                "(() => { localStorage.clear(); localStorage.setItem('hm.skin.vars', '[\"--hm-accent\"]'); \
                 localStorage.setItem('hm.skin.meta', '{\"base\":\"light\"}'); return true; })()",
                false,
            ),
            (
                "读 localStorage 即抛（存储被禁用）",
                "(() => { Object.defineProperty(window, 'localStorage', { configurable: true, \
                 get() { throw new DOMException('storage disabled', 'SecurityError'); } }); return true; })()",
                false,
            ),
            ("悬浮层包（data-entry=\"overlay\"）", "true", true),
        ];
        let mut skipped = Vec::new();
        for (name, arrange, overlay) in cases {
            let doc = write_boot_doc("", PROBE_GLUE, overlay);
            let got = self
                .with_blank(async |tab: &Tab| {
                    // 先种一份合规缓存，再按场景改坏 / 关掉 / 拦掉
                    tab.eval(SEED_SKIN_JS).await?;
                    tab.eval(arrange).await?;
                    tab.eval(&doc).await?;
                    tab.wait_for("!!window.__HM_BOOT__", BOOT_TIMEOUT_MS)
                        .await?;
                    tab.eval("({ atImport: window.__tsp.atImport, init: window.__tsp.init })")
                        .await
                })
                .await?;
            let ok = got.prop("atImport").to_compact() == NOT_PRIMED && got.prop("init").truthy();
            pass &= ok;
            skipped.push(jobj! { "case" => name, "ok" => ok, "got" => got });
        }
        Ok(outcome(
            pass,
            jobj! { "primed" => primed, "skipped" => Value::Array(skipped) },
            "主窗包：胶水 JS 求值时 <html> 已按缓存预写 --hm-accent / data-base=light / data-class-scheme=frame，--hm-base 写上，\
             color / --HM-UPPER / 超 200 字 / 非字符串四项不写，照常 init；皮肤关闭、缓存非 JSON、缓存是数组、读 localStorage \
             即抛、悬浮层包五种都不预写且照常 init",
        ))
    }

    /* ───────── WASM 启动失败的日志与致命横幅 ───────── */
    /// 原 TS 用例：`r13 w3-parity-fix P2-2（da22d716）：wasm 起不来时落 renderer_log 并写双语致命横幅；wasm 已挂出的横幅不覆盖`。
    pub(super) async fn tsp_b02(&self) -> R<Outcome> {
        // ① 页面里没有横幅：照 fatal.rs ensure_banner 造一个；「打开日志目录」点击 / 被拒 / 桥同步抛
        let doc = write_boot_doc("", BROKEN_GLUE, false);
        let fresh = self
            .with_blank(async |tab: &Tab| {
                tab.eval(TAURI_STUB_JS).await?;
                tab.eval(&doc).await?;
                tab.wait_for("window.__tsp.failed > 0", BOOT_TIMEOUT_MS)
                    .await?;
                tab.eval(
                    "(async () => { const t = window.__tsp, $ = (id) => document.getElementById(id); \
                     const tick = () => new Promise((r) => setTimeout(r, 30)); \
                     const banner = $('fatal-banner'), logs = $('fatal-banner-logs'); \
                     const r = { init: t.init, role: banner?.getAttribute('role') ?? null, \
                       classes: banner ? [...banner.classList] : [], \
                       position: banner?.style.getPropertyValue('position') ?? '', text: banner?.textContent ?? '', \
                       firstCalls: JSON.parse(JSON.stringify(t.calls)), logsInBanner: !!logs && logs.parentElement === banner, \
                       logsClasses: logs ? [...logs.classList] : [], logsText: logs?.textContent ?? '' }; \
                     if (!banner || !logs) return r; \
                     logs.click(); await tick(); r.afterClick = JSON.parse(JSON.stringify(t.calls.slice(1))); \
                     window.__TAURI__ = { core: { invoke: () => Promise.reject(new Error('forbidden')) } }; logs.click(); \
                     window.__TAURI__ = { core: { invoke: () => { throw new Error('bridge gone'); } } }; logs.click(); \
                     await tick(); r.hiddenAfter = banner.classList.contains('hidden'); \
                     r.logsCount = document.querySelectorAll('#fatal-banner-logs').length; \
                     r.note = $('fatal-banner-note')?.textContent ?? ''; return r; })()",
                )
                .await
            })
            .await?;
        let classes: Vec<&str> = fresh
            .prop("classes")
            .items()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let logs_classes: Vec<&str> = fresh
            .prop("logsClasses")
            .items()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let text = fresh.prop("text").js_string();
        let first = fresh.prop("firstCalls");
        let log_call = first.idx(0);
        let fresh_ok = !fresh.prop("init").truthy()
            && fresh.prop("role").as_str() == Some("alert")
            && classes.contains(&"fatal-banner")
            && !classes.contains(&"hidden")
            && fresh.prop("position").as_str() == Some("fixed")
            && text.contains("HearthMate failed to start: glue 404 not found. Restart the app")
            && text.contains("HearthMate 界面启动失败，请重启应用")
            && first.items().len() == 1
            && log_call.idx(0).as_str() == Some("renderer_log")
            && log_call.idx(1).at(&["payload", "level"]).as_str() == Some("error")
            && log_call
                .idx(1)
                .at(&["payload", "message"])
                .js_string()
                .starts_with("[hm-ui] boot: glue 404 not found")
            && fresh.prop("logsInBanner").truthy()
            && logs_classes.contains(&"btn")
            && logs_classes.contains(&"secondary")
            && fresh
                .prop("logsText")
                .js_string()
                .contains("Open logs folder")
            && fresh.prop("logsText").js_string().contains("打开日志目录")
            && fresh.prop("afterClick").to_compact() == r#"[["open_app_dir",{"kind":"logs"}]]"#
            && *fresh.prop("hiddenAfter") == Value::Bool(false)
            && fresh.prop("logsCount").num() == 1.0
            && fresh.prop("note").js_string().contains("无法打开日志目录");

        // ② 隐藏的静态横幅：复用，文案写进 #fatal-banner-text，摘掉 hidden，钮挂在它里面
        let reused = self
            .failing_boot(&static_banner("", true), true, false)
            .await?;
        let reused_ok = reused.prop("banners").num() == 1.0
            && *reused.prop("hidden") == Value::Bool(false)
            && reused
                .prop("text")
                .js_string()
                .contains("HearthMate failed to start")
            && reused.prop("logsInBanner").truthy();

        // ③ wasm 的 panic 兜底已挂出可见横幅：只补日志、不覆盖、不加钮
        let kept = self
            .failing_boot(&static_banner("Unexpected error: boom", false), true, false)
            .await?;
        let kept_ok = kept.prop("text").as_str() == Some("Unexpected error: boom")
            && kept.prop("calls").to_compact() == r#"["renderer_log"]"#
            && !kept.prop("logs").truthy();

        // ④ 没有 Tauri 宿主 / 悬浮层包：横幅照写，不加「打开日志目录」「导出诊断」
        let no_host = self.failing_boot("", false, false).await?;
        let overlay = self.failing_boot("", true, true).await?;
        let bare_ok = |r: &Value| {
            *r.prop("hidden") == Value::Bool(false)
                && !r.prop("logs").truthy()
                && !r.prop("diag").truthy()
        };
        let no_host_ok = bare_ok(&no_host);
        let overlay_ok = bare_ok(&overlay);

        Ok(outcome(
            fresh_ok && reused_ok && kept_ok && no_host_ok && overlay_ok,
            jobj! {
                "fresh" => jobj! { "ok" => fresh_ok, "got" => fresh },
                "reuseHidden" => jobj! { "ok" => reused_ok, "got" => reused },
                "keepWasmBanner" => jobj! { "ok" => kept_ok, "got" => kept },
                "noHost" => jobj! { "ok" => no_host_ok, "got" => no_host },
                "overlay" => jobj! { "ok" => overlay_ok, "got" => overlay },
            },
            "胶水 JS 起不来：不 init；造 role=alert、类含 fatal-banner、内联 position:fixed 的可见横幅，英文「HearthMate failed to \
             start: glue 404 not found. Restart the app」+ 中文一句；renderer_log 只一条（level=error，message 以「[hm-ui] boot: glue \
             404 not found」起头）；「打开日志目录」.btn.secondary 在横幅里，点击发 open_app_dir {kind:logs}，被拒 / 桥同步抛不外抛、\
             钮不重复、补一句「无法打开日志目录」；隐藏的静态横幅复用；wasm 已挂出的横幅不覆盖、不加钮；无宿主 / 悬浮层包不加钮",
        ))
    }

    /* ───────── hmUiBootJs「外部审阅 U7」 ───────── */
    /// 原 TS 用例：`外部审阅 U7：打开日志目录失败时横幅给出日志路径；「导出诊断」成功给目录、失败说一句、取消不提示`。
    pub(super) async fn tsp_b03(&self) -> R<Outcome> {
        let doc = write_boot_doc("", BROKEN_GLUE, false);
        let got = self
            .with_blank(async |tab: &Tab| {
                tab.eval(TAURI_STUB_JS).await?;
                tab.eval(&doc).await?;
                tab.wait_for("window.__tsp.failed > 0", BOOT_TIMEOUT_MS)
                    .await?;
                tab.eval(U7_SCRIPT).await
            })
            .await?;
        let note_saved = got.prop("noteSaved").js_string();
        let refused = got.prop("noteRefused").js_string();
        let checks = [
            ("buttons", !got.prop("missing").truthy()),
            ("diagInBanner", got.prop("diagInBanner").truthy()),
            ("diagFollowsLogs", got.prop("diagFollowsLogs").truthy()),
            (
                "diagClasses",
                got.prop("diagClasses").to_compact().contains("\"btn\"")
                    && got
                        .prop("diagClasses")
                        .to_compact()
                        .contains("\"secondary\""),
            ),
            (
                "diagText",
                got.prop("diagText")
                    .js_string()
                    .contains("Export diagnostics")
                    && got.prop("diagText").js_string().contains("导出诊断"),
            ),
            ("openOkNoNote", got.prop("noteAfterOpenOk").truthy()),
            (
                "refusedCalls",
                got.prop("callsAfterRefuse").to_compact() == r#"["open_app_dir","get_about_info"]"#,
            ),
            (
                "refusedNote",
                refused.contains("Could not open the logs folder")
                    && refused.contains("无法打开日志目录")
                    && refused.contains("C:\\HM\\logs"),
            ),
            ("noteBeforeLogs", got.prop("noteBeforeLogs").truthy()),
            (
                "bridgeGoneNote",
                got.prop("noteBridgeGone").as_str()
                    == Some("Could not open the logs folder. 无法打开日志目录。"),
            ),
            (
                "exportCall",
                got.prop("lastCall").as_str() == Some("export_diagnostics"),
            ),
            (
                "savedNote",
                note_saved.contains("D:\\diag\\hm-1") && note_saved.contains("诊断包已导出"),
            ),
            (
                "cancelKeepsNote",
                got.prop("noteCancel")
                    .js_string()
                    .contains("D:\\diag\\hm-1"),
            ),
            (
                "writeFailNote",
                got.prop("noteWriteFail").as_str()
                    == Some("Could not export diagnostics. 导出诊断失败。"),
            ),
            (
                "rejectedNote",
                got.prop("noteRejected").as_str()
                    == Some("Could not export diagnostics. 导出诊断失败。"),
            ),
            ("oneNote", got.prop("noteCount").num() == 1.0),
            ("bannerShown", *got.prop("hidden") == Value::Bool(false)),
        ];
        let failed: Vec<Value> = checks
            .iter()
            .filter(|(_, ok)| !ok)
            .map(|(k, _)| json::js(*k))
            .collect();
        Ok(outcome(
            failed.is_empty(),
            jobj! { "failed" => Value::Array(failed), "got" => got },
            "「导出诊断」.btn.secondary 紧跟「打开日志目录」；打开成功不提示；回 {ok:false} 时依次调 open_app_dir、get_about_info，\
             短句（双语 + 日志路径）插在按钮之前；桥同步抛且路径取不到只说失败；导出成功给落地目录、取消不改提示、失败 / 拒绝说一句；\
             短句始终一条、横幅不藏",
        ))
    }

    /* ───────── r8UiCascade「NEW-ui-css-03」的 UI10 新增断言 ───────── */
    /// 原 TS 用例：`NEW-ui-css-03：内容区 ≤949（出厂 1000 宽）选牌行胜率格只留形状、让宽给卡名；1280 宽与参考榜不变`
    /// （a559ba34 之后 UI10 方案 2 改 / 加的字号断言）。
    pub(super) async fn tsp_b04(&self) -> R<Outcome> {
        let got = self
            .with_blank(async |tab: &Tab| {
                tab.eval(UI10_DOC).await?;
                tab.wait_for(
                    "(() => { const l = [...document.querySelectorAll('link[rel=stylesheet]')]; \
                     return l.length === 3 && l.every((x) => !!x.sheet); })()",
                    BOOT_TIMEOUT_MS,
                )
                .await?;
                tab.eval(UI10_PROBE).await
            })
            .await?;
        let want = jobj! {
            "noLang" => jobj! { "ref794" => "11px", "ref614" => "11px", "pick1084" => "11px", "pick1500" => "11px" },
            "zh" => jobj! { "ref1500" => "12px", "pick794" => "0px" },
            "en" => jobj! { "ref1500" => "11px" },
        };
        Ok(outcome(
            got.to_compact() == want.to_compact(),
            jobj! { "got" => got, "want" => want },
            "<html> 无 lang：--hm-fs-min-zh 取 :root 缺省 0px，参考榜胜率格（794 / 614）与选牌胜率格（1084 / 1500）字号都是原 11px；\
             lang=zh-CN 时参考榜兜底到 12px，收窄档（794）的选牌胜率数字仍是 0（只留形状）；lang=en-US 不兜底（11px）",
        ))
    }

    /* ───────── boot.js 与 Rust 读同一份向量（crates/hm-ui/boot-vectors.json） ───────── */
    /// 选包规则：截取产物 boot.js `<boot-rules>` 段的三个函数放进沙箱，逐条喂 `page` 段的 `search` / `label`（label 分别经
    /// webviewWindow API 与 `__TAURI_INTERNALS__` 两条路给），`wantsOverlay()` 要等于向量的 `overlay`（Rust 一侧读同一段的是
    /// hm-ui `boot::tests::page_rules_match_the_shared_boot_vectors`）。首屏预写：把 `skinVars` 段整份种进 `hm.skin.vars`、
    /// 起一遍主窗包，写上 `<html>` 的恰是 `primed` 为真的那几项（Rust 一侧是 hm-ui `skin::tests` 的同名向量用例）。
    pub(super) async fn tsp_b05(&self) -> R<Outcome> {
        let vectors = super::scenarios::load_json(&self.repo, BOOT_VECTORS)?;
        let page = vectors.prop("page").clone();
        let (cache, keys) = skin_cache(vectors.prop("skinVars"))?;
        let rules = self
            .with_blank(async |tab: &Tab| {
                tab.eval(&format!("({PAGE_RULES_JS})({})", page.to_compact()))
                    .await
            })
            .await?;
        let doc = write_boot_doc("", PROBE_GLUE, false);
        let written = self
            .with_blank(async |tab: &Tab| {
                tab.eval(&format!(
                    "(() => {{ localStorage.setItem('hm.skin.vars', JSON.stringify({})); return true; }})()",
                    cache.to_compact()
                ))
                .await?;
                tab.eval(&doc).await?;
                tab.wait_for("!!window.__HM_BOOT__", BOOT_TIMEOUT_MS)
                    .await?;
                tab.eval(&format!(
                    "({}).filter((k) => document.documentElement.style.getPropertyValue(k) !== '')",
                    keys.to_compact()
                ))
                .await
            })
            .await?;
        let mut bad: Vec<String> = Vec::new();
        if let Some(err) = rules.prop("error").as_str() {
            bad.push(err.to_owned());
        }
        let rows = rules.prop("rows").items();
        if rows.len() < page.len() {
            bad.push(format!(
                "选包规则只跑了 {} 条（向量 {} 条）",
                rows.len(),
                page.len()
            ));
        }
        for row in rows.iter().filter(|r| !r.prop("ok").truthy()) {
            bad.push(format!("选包规则与向量不符：{}", row.to_compact()));
        }
        let on: Vec<&str> = written.items().iter().filter_map(Value::as_str).collect();
        for v in vectors.prop("skinVars").items() {
            let key = v.prop("key").js_string();
            let want = v.prop("primed").truthy();
            if on.contains(&key.as_str()) != want {
                bad.push(format!(
                    "首屏预写 {key}：{}（向量 primed={want}，{}）",
                    if want {
                        "没写上"
                    } else {
                        "不该写却写了"
                    },
                    v.prop("note").js_string()
                ));
            }
        }
        Ok(outcome(
            bad.is_empty(),
            jobj! { "bad" => Value::Array(bad.into_iter().map(json::js).collect()), "rules" => rules, "written" => written },
            "boot.js <boot-rules> 段逐条跑 boot-vectors.json 的 page 向量（label 经两条取法各跑一遍）：wantsOverlay() 都等于向量的 overlay；\
             skinVars 向量整份种进 hm.skin.vars 起主窗包：写上 <html> 的恰是 primed 为真的项（白名单、200 个 UTF-16 码元上限，含满 emoji 的边界）",
        ))
    }
}

/// U7 的点击序列（同原 TS 用例的顺序与回包）。
const U7_SCRIPT: &str = r#"(async () => {
  const t = window.__tsp, $ = (id) => document.getElementById(id);
  const tick = () => new Promise((r) => setTimeout(r, 30));
  const note = () => $('fatal-banner-note')?.textContent ?? '';
  const banner = $('fatal-banner'), logs = $('fatal-banner-logs'), diag = $('fatal-banner-diag');
  if (!banner || !logs || !diag) return { missing: true };
  const r = { diagInBanner: diag.parentElement === banner, diagFollowsLogs: logs.nextElementSibling === diag,
    diagClasses: [...diag.classList], diagText: diag.textContent ?? '' };
  logs.click(); await tick();
  r.noteAfterOpenOk = $('fatal-banner-note') === null;
  t.replies = { open_app_dir: () => Promise.resolve({ ok: false, error: 'unavailable' }),
    get_about_info: () => Promise.resolve({ logsDir: 'C:\\HM\\logs' }) };
  logs.click(); await tick();
  r.callsAfterRefuse = t.calls.slice(-2).map((c) => c[0]);
  r.noteRefused = note();
  r.noteBeforeLogs = $('fatal-banner-note')?.nextElementSibling === logs;
  t.replies = { open_app_dir: () => { throw new Error('bridge gone'); },
    get_about_info: () => Promise.reject(new Error('forbidden')) };
  logs.click(); await tick();
  r.noteBridgeGone = note();
  const saved = { ok: true, path: 'D:\\diag\\hm-1', files: ['main.log'] };
  t.replies = { export_diagnostics: () => Promise.resolve(saved) };
  diag.click(); await tick();
  r.lastCall = t.calls[t.calls.length - 1]?.[0] ?? null;
  r.noteSaved = note();
  t.replies = { export_diagnostics: () => Promise.resolve({ ok: false, error: 'cancel' }) };
  diag.click(); await tick();
  r.noteCancel = note();
  t.replies = { export_diagnostics: () => Promise.resolve({ ok: false, error: 'write' }) };
  diag.click(); await tick();
  r.noteWriteFail = note();
  t.replies = { export_diagnostics: () => Promise.resolve(saved) };
  diag.click(); await tick();
  t.replies = { export_diagnostics: () => Promise.reject(new Error('bridge gone')) };
  diag.click(); await tick();
  r.noteRejected = note();
  r.noteCount = document.querySelectorAll('#fatal-banner-note').length;
  r.hidden = banner.classList.contains('hidden');
  return r;
})()"#;

/// UI10 夹具：主窗三份样式 + 一个 inline-size 容器（代内容区，@container 按它的宽）里选牌榜 / 参考榜各一行（同原 TS 夹具）。
const UI10_DOC: &str = r#"(() => {
  const row = (id) => `<div class="deck-row hm-cardrow" id="${id}"><div class="shade"></div><div class="gem">4</div>` +
    '<div class="name"><span>Frostbitten Freebooter</span></div><div class="cnt">48.0</div>' +
    '<div class="pct wr-high shape good">55%</div></div>';
  const links = ['tokens', 'components-main', 'main'].map((n) => `<link rel="stylesheet" href="/styles/${n}.css">`).join('');
  document.open();
  document.write('<!doctype html><html><head><meta charset="utf-8">' + links + '</head><body>' +
    '<div id="box" style="container-type:inline-size;width:1500px">' +
    `<div class="deck-list arena-picks">${row('pick')}</div>` +
    `<div class="deck-list arena-picks arena-ref-list">${row('ref')}</div></div></body></html>`);
  document.close();
  return true;
})()"#;

/// 按「lang × 容器宽」量胜率格的计算字号。
const UI10_PROBE: &str = r#"(() => {
  const box = document.getElementById('box'), root = document.documentElement;
  const fs = (id, w, lang) => {
    if (lang === null) root.removeAttribute('lang'); else root.setAttribute('lang', lang);
    box.style.width = `${w}px`;
    void box.offsetWidth;
    return getComputedStyle(document.querySelector(`#${id} .pct`)).fontSize;
  };
  return {
    noLang: { ref794: fs('ref', 794, null), ref614: fs('ref', 614, null), pick1084: fs('pick', 1084, null), pick1500: fs('pick', 1500, null) },
    zh: { ref1500: fs('ref', 1500, 'zh-CN'), pick794: fs('pick', 794, 'zh-CN') },
    en: { ref1500: fs('ref', 1500, 'en-US') },
  };
})()"#;

/// 产物与 Rust 两侧共用的向量（相对仓库根）。
const BOOT_VECTORS: &str = "crates/hm-ui/boot-vectors.json";

/// 选包规则的沙箱：取产物 boot.js（同源静态服务）`// <boot-rules>` 与 `// </boot-rules>` 之间的三个函数，以
/// `location` / `window` 为形参包成函数（段内只读这两个名字），每条向量按 label 的两条取法各跑一遍。
const PAGE_RULES_JS: &str = r"(async (vectors) => {
  const src = await (await fetch('/boot.js')).text();
  const a = src.indexOf('// <boot-rules>');
  const b = src.indexOf('// </boot-rules>');
  if (a < 0 || b < a) return { error: 'boot.js 里找不到 <boot-rules> 段', rows: [] };
  const run = new Function('location', 'window',
    `${src.slice(a, b)}\nreturn { page: pageParam(), label: windowLabel(), overlay: wantsOverlay() };`);
  const rows = [];
  for (const v of vectors) {
    const ways = v.label === null ? [['none', {}]] : [
      ['webviewWindow', { __TAURI__: { webviewWindow: { getCurrentWebviewWindow: () => ({ label: v.label }) } } }],
      ['internals', { __TAURI_INTERNALS__: { metadata: { currentWebview: { label: v.label } } } }],
    ];
    for (const [way, win] of ways) {
      const got = run({ search: v.search }, win);
      rows.push({ search: v.search, label: v.label, way, got, want: v.overlay, ok: got.overlay === v.overlay });
    }
  }
  return { rows };
})";

/// `skinVars` 段 → 种进 `hm.skin.vars` 的对象（`repeat` × `times` 展开成字符串，否则用 `value` 原样）与键表。
fn skin_cache(vectors: &Value) -> R<(Value, Value)> {
    let mut cache = jobj! {};
    let mut keys = Vec::new();
    for v in vectors.items() {
        let key = v.prop("key").js_string();
        let value = match (v.prop("repeat").as_str(), v.prop("times").as_num().as_ref()) {
            (Some(unit), Some(n)) if *n >= 0.0 => json::js(unit.repeat(*n as usize)),
            _ => v.prop("value").clone(),
        };
        if !cache.prop(&key).is_undef() {
            return Err(format!("{BOOT_VECTORS} 的 skinVars 键重复：{key}"));
        }
        cache.set(&key, value);
        keys.push(json::js(key));
    }
    if keys.is_empty() {
        return Err(format!("{BOOT_VECTORS} 缺 skinVars 段"));
    }
    Ok((cache, Value::Array(keys)))
}
