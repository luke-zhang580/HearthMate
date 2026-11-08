//! 启动：URL 参数、文档准备（`<html>` 属性 / 按页挂样式表 / 注入图标 sprite）、就绪闸门。
//!
//! 入口按「主窗 main + 悬浮层 overlay」组织（台账 C.md §4.5）：两个 wasm 包（[`Entry`]）。选页规则——
//! `?page=` 优先，其次 Tauri 窗口 label（`main` → 主窗，其余窗口 → 悬浮层），都没有时是主窗——由 `boot.js` 用来
//! 选包（`index.html` 的 `?page=overlay|status` 改载悬浮层包），[`Params::parse`] 是同一规则的 Rust 侧（两侧读同一份向量
//! `boot-vectors.json` 对拍）；
//! 包内再按 [`Entry::page`] 收口：主窗包只挂主窗，悬浮层包挂悬浮层或 PoC 状态页结论条（`?page=status`，帧耗时打点页；
//! 只在测量包里，见 [`MEASURE`]）。
//! 拆包依据：w-size 报告 §3.5 / §10.5（悬浮层包 gz 约 122 KB，合包时悬浮层窗要载整份主窗代码）。
//!
//! 主窗与悬浮层的样式表互斥（overlay.css 与 main.css 都给 body 定样式）。`index.html` 为首帧骨架静态挂着主窗三张
//! （r13 w3-parity-fix P2-1：wasm 下载 / 编译期间页面已有 tokens 底色、无样式闪烁），本页要的不是这三张时（转载悬浮层包
//! 的入口）由 [`prepare_document`] 摘掉换挂；`overlay.html` 没有静态样式表，照旧全部由这里插。文件本身由 trunk 从
//! `src/renderer/styles/` 原样拷到 `dist/styles/`（构建仅复制，不转换 CSS）。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hm_contract::types::Lang;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::bridge;
use crate::bridge::document;

/// 根页面。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// 主窗（`index.html` 的 `#app`：侧栏 + 页签 + 反馈宿主），见 `app::MainApp`
    Main,
    /// 悬浮层正式实现（全屏悬浮层与独立面板窗 `?panel=`，见 `overlay` 模块；WASM 批 4 / 5）
    Overlay,
    /// 主窗状态页结论条（PoC 帧耗时打点页；正式状态页批 2 进主窗）。只有测量包挂它（[`MEASURE`]）；出货包解析照旧
    /// （与 `boot.js` 共用选包规则），挂页时收口成悬浮层（[`Entry::page`]）
    Status,
}

/// 本包带不带测量件（W10）：回放驱动、状态页 PoC 与帧耗时打点（`perf`）只在 feature `replay`（测量包）与原生单测里编译。
pub const MEASURE: bool = cfg!(any(test, feature = "replay"));

impl Page {
    /// 页名（写进 `#hm-perf[data-page]`、与共享向量对拍）；只有测量件用
    #[cfg(any(test, feature = "replay"))]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Overlay => "overlay",
            Self::Status => "status",
        }
    }

    /// 与 TS 两份 HTML 的 `<link rel="stylesheet">` 同序。
    fn stylesheets(self) -> [&'static str; 3] {
        match self {
            Self::Overlay => hm_contract::overlay::OVERLAY_STYLESHEETS,
            Self::Main | Self::Status => ["tokens.css", "components-main.css", "main.css"],
        }
    }

    /// 没写 `?page=` 时按窗口 label 选：`main` → 主窗；悬浮层 / 独立面板窗（`overlay`、`panel-*`）→
    /// 悬浮层；取不到 label（普通浏览器 / 审阅替身）或空串 → 主窗（同 `boot.js` 的 `windowLabel`：空串视为没有；
    /// `bridge::current_window_label` 本来也滤掉空串，这里收进规则本身，共享向量才能覆盖到）。
    pub fn for_window(label: Option<&str>) -> Self {
        match label {
            None | Some("" | "main") => Self::Main,
            Some(_) => Self::Overlay,
        }
    }
}

/// 本 wasm 包是哪个入口（`src/main.rs` 主窗包 / `src/bin/hm-ui-overlay.rs` 悬浮层包）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// 主窗包（`index.html`）
    Main,
    /// 悬浮层包（`overlay.html`；`index.html` 的 `?page=overlay|status` 也由 `boot.js` 转载本包）
    Overlay,
}

impl Entry {
    /// 本包实际挂哪一页：主窗包只有主窗；悬浮层包是悬浮层，请求状态页 PoC 时是状态页（只在测量包里，[`MEASURE`]；
    /// 出货包没有状态页，按悬浮层挂）。
    /// 选包在 `boot.js`，这里兜底保证每个包只挂自己链接进来的页面（`overlay.html` 不带参数时是悬浮层）。
    pub fn page(self, requested: Page) -> Page {
        match (self, requested) {
            (Self::Main, _) => Page::Main,
            (Self::Overlay, Page::Status) if MEASURE => Page::Status,
            (Self::Overlay, Page::Main | Page::Overlay | Page::Status) => Page::Overlay,
        }
    }
}

/// 帧驱动的更新方式（都在同一套 DOM 上跑，便于横比）。只有测量件用（[`MEASURE`]）。
#[cfg(any(test, feature = "replay"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// 细粒度：只改变化的行级信号（等价于 `reactive_stores` 的 Patch；宿主帧已在内存里）
    Fine,
    /// 同 Fine，但每帧先 `serde_json::from_str` 整帧（模拟台账 §4.3「状态流改 Channel、wasm 内反序列化」）
    Json,
    /// 粗粒度：每帧整表重建（对照 TS 现状的 `body.innerHTML = ''` + 重建）
    Rebuild,
}

#[cfg(any(test, feature = "replay"))]
impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fine => "fine",
            Self::Json => "json",
            Self::Rebuild => "rebuild",
        }
    }
}

/// URL 参数（全部可缺省）：
/// `page=main|overlay|status`（缺省按窗口 label，见 [`Page::for_window`]）、`mode=fine|json|rebuild`、`frames=N`（计入统计的帧数，0 = 不开帧驱动，
/// 截图对拍用静态页）、`warmup=N`、`interval=毫秒`、`lang=zh-CN|en-US`（样例模式的字典）、
/// `base=light`（浅色基底）、`art=cdn`（卡牌行背景走 HearthstoneJSON 小图，缺省不加载卡图）。
/// `mode` / `frames` / `warmup` / `interval` 只给测量件（[`MEASURE`]），出货包不认这几个参数（W10）。
#[derive(Clone, Debug)]
pub struct Params {
    pub page: Page,
    #[cfg(any(test, feature = "replay"))]
    pub mode: Mode,
    #[cfg(any(test, feature = "replay"))]
    pub frames: u32,
    #[cfg(any(test, feature = "replay"))]
    pub warmup: u32,
    #[cfg(any(test, feature = "replay"))]
    pub interval_ms: u32,
    pub lang: String,
    pub light: bool,
    pub art: bool,
    /// 有宿主桥（`window.__TAURI__`，真 Tauri 或审阅替身）时走 invoke / listen，否则读内置样例帧
    pub tauri: bool,
}

impl Params {
    /// 读当前页面的 URL 参数，页面按本包入口收口（[`Entry::page`]）。
    pub fn from_location(entry: Entry) -> Self {
        let search = web_sys::window()
            .and_then(|w| w.location().search().ok())
            .unwrap_or_default();
        let label = bridge::current_window_label();
        let mut p = Self::parse(&search, bridge::has_tauri(), label.as_deref());
        p.page = entry.page(p.page);
        p
    }

    fn parse(search: &str, tauri: bool, window_label: Option<&str>) -> Self {
        let mut p = Self {
            page: Page::for_window(window_label),
            #[cfg(any(test, feature = "replay"))]
            mode: Mode::Fine,
            // 接宿主时默认不开合成帧驱动：真实帧与合成帧会互相覆盖
            #[cfg(any(test, feature = "replay"))]
            frames: if tauri { 0 } else { 600 },
            #[cfg(any(test, feature = "replay"))]
            warmup: 30,
            #[cfg(any(test, feature = "replay"))]
            interval_ms: 16,
            lang: "zh-CN".to_owned(),
            light: false,
            art: false,
            tauri,
        };
        for pair in search.trim_start_matches('?').split('&') {
            if pair.is_empty() {
                continue;
            }
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            match key {
                "page" => {
                    p.page = match value {
                        "status" => Page::Status,
                        "overlay" => Page::Overlay,
                        _ => Page::Main,
                    }
                }
                #[cfg(any(test, feature = "replay"))]
                "mode" => {
                    p.mode = match value {
                        "json" => Mode::Json,
                        "rebuild" => Mode::Rebuild,
                        _ => Mode::Fine,
                    }
                }
                #[cfg(any(test, feature = "replay"))]
                "frames" => p.frames = value.parse().unwrap_or(p.frames),
                #[cfg(any(test, feature = "replay"))]
                "warmup" => p.warmup = value.parse().unwrap_or(p.warmup),
                #[cfg(any(test, feature = "replay"))]
                "interval" => p.interval_ms = value.parse::<u32>().unwrap_or(p.interval_ms).max(1),
                "lang" => p.lang = Lang::from_tag(value).tag().to_owned(),
                "base" => p.light = value == "light",
                "art" => p.art = value == "cdn",
                _ => {}
            }
        }
        p
    }
}

/// 就绪闸门：样式表全部加载、图标 sprite 已注入、首帧已上屏，帧驱动才开始计时。
pub struct Ready {
    css_pending: Cell<u32>,
    icons: Cell<bool>,
    frame: Cell<bool>,
    /// 闸门全开时各跑一次的回调（[`Ready::on_all`]；悬浮层据此在异步插入的样式表落定后补量一次，r15 ②）
    waiters: RefCell<Vec<Box<dyn FnOnce()>>>,
}

impl Ready {
    pub fn new(css: u32) -> Rc<Self> {
        Rc::new(Self {
            css_pending: Cell::new(css),
            icons: Cell::new(false),
            frame: Cell::new(false),
            waiters: RefCell::new(Vec::new()),
        })
    }

    fn css_done(&self) {
        self.css_pending
            .set(self.css_pending.get().saturating_sub(1));
        self.flush();
    }

    fn icons_done(&self) {
        self.icons.set(true);
        self.flush();
    }

    pub fn frame_done(&self) {
        self.frame.set(true);
        self.flush();
    }

    pub fn all(&self) -> bool {
        self.css_pending.get() == 0 && self.icons.get() && self.frame.get()
    }

    /// 闸门全开时跑一次 `f`：已全开就立即跑，否则排队、等 [`Ready::all`] 成立的那一刻跑（之后不再跑）。
    pub fn on_all(&self, f: impl FnOnce() + 'static) {
        if self.all() {
            f();
        } else {
            self.waiters.borrow_mut().push(Box::new(f));
        }
    }

    /// 闸门全开：清空等待队列并逐个执行（先取出再执行，回调里再调 [`Ready::on_all`] 不会重复借用）。
    fn flush(&self) {
        if !self.all() {
            return;
        }
        let waiters = std::mem::take(&mut *self.waiters.borrow_mut());
        for f in waiters {
            f();
        }
    }

    /// 写进性能节点的等待原因（排查「一直 waiting」用；只有测量件用）。
    #[cfg(any(test, feature = "replay"))]
    pub fn describe(&self) -> String {
        format!(
            "css_pending={} icons={} frame={}",
            self.css_pending.get(),
            self.icons.get(),
            self.frame.get()
        )
    }
}

/// `<html>` 上的 CSS 变量（CSSOM `style.setProperty`，CSP `style-src 'self'` 下合法；
/// 禁止写 `style="…"` 字面属性，台账 §4.1 R4）。
pub fn set_root_style(name: &str, value: &str) {
    let root = document()
        .and_then(|d| d.document_element())
        .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok());
    if let Some(root) = root {
        if let Err(err) = root.style().set_property(name, value) {
            leptos::logging::warn!("[hm-ui] setProperty {name} 失败：{err:?}");
        }
    }
}

/// `<html>` 上的 data 属性（悬浮层 CSS 按 `html[data-host] / [data-locked] / [data-halo]` 分支）。
pub fn set_root_attr(name: &str, value: &str) {
    if let Some(root) = document().and_then(|d| d.document_element()) {
        if let Err(err) = root.set_attribute(name, value) {
            leptos::logging::warn!("[hm-ui] setAttribute {name} 失败：{err:?}");
        }
    }
}

/// 文档准备：`<html>` 属性、按页挂三张样式表、注入图标 sprite。返回就绪闸门。
///
/// 样式表（P2-1）：页面里现有的样式表正好是本页要的三张且同序（`index.html` 的主窗包、`index.html?page=status`）就
/// 原样沿用；不是（`index.html` 转载悬浮层包的 `?page=overlay` / 非 main 窗口，或 `overlay.html` 一张都没有）就摘掉
/// 现有的、按页插——三条路最终挂的样式表与改前「全部由这里插」相同。
pub fn prepare_document(params: &Params) -> Rc<Ready> {
    let sheets = params.page.stylesheets();
    let ready = Ready::new(sheets.len() as u32);
    set_root_attr("lang", &params.lang);
    if params.page == Page::Overlay {
        set_root_attr("data-host", "overlay");
    }
    if params.light {
        set_root_attr("data-base", "light");
    }
    let head = document().and_then(|d| d.head().map(|h| (d, h)));
    match head {
        Some((doc, head)) => {
            let present = head_stylesheets(&head);
            let hrefs: Vec<String> = present.iter().map(web_sys::HtmlLinkElement::href).collect();
            if sheets_match(&hrefs, &sheets) {
                // 静态 <link> 在 boot.js（模块脚本）执行前已落定：模块脚本要等文档里「阻塞脚本的样式表」加载完
                // （或失败）才执行（HTML 规范 the end 一节 / script-blocking style sheet），直接记为就绪
                for _ in sheets {
                    ready.css_done();
                }
            } else {
                for link in present {
                    link.remove();
                }
                for name in sheets {
                    if let Err(err) = append_stylesheet(&doc, &head, name, &ready) {
                        leptos::logging::warn!("[hm-ui] 样式表 {name} 挂载失败：{err:?}");
                        ready.css_done();
                    }
                }
            }
        }
        None => {
            for _ in sheets {
                ready.css_done();
            }
        }
    }
    inject_icons(Rc::clone(&ready));
    ready
}

/// `<head>` 里现有的样式表链接（文档序）。
fn head_stylesheets(head: &web_sys::HtmlHeadElement) -> Vec<web_sys::HtmlLinkElement> {
    let mut out = Vec::new();
    let mut next = head.first_element_child();
    while let Some(el) = next {
        next = el.next_element_sibling();
        if let Ok(link) = el.dyn_into::<web_sys::HtmlLinkElement>() {
            if link.rel() == "stylesheet" {
                out.push(link);
            }
        }
    }
    out
}

/// 现有样式表（解析后的 `href`，文档序）是否正好是 `wanted` 那几张 `styles/<名>`、且同序。
fn sheets_match(hrefs: &[String], wanted: &[&str]) -> bool {
    hrefs.len() == wanted.len()
        && hrefs.iter().zip(wanted).all(|(href, &name)| {
            href.strip_suffix(name)
                .is_some_and(|dir| dir.ends_with("/styles/"))
        })
}

fn append_stylesheet(
    doc: &web_sys::Document,
    head: &web_sys::HtmlHeadElement,
    name: &str,
    ready: &Rc<Ready>,
) -> Result<(), JsValue> {
    let link = doc
        .create_element("link")?
        .dyn_into::<web_sys::HtmlLinkElement>()
        .map_err(JsValue::from)?;
    link.set_rel("stylesheet");
    link.set_href(&format!("./styles/{name}"));
    let on_load = {
        let ready = Rc::clone(ready);
        Closure::<dyn FnMut()>::new(move || ready.css_done())
    };
    let on_error = {
        let ready = Rc::clone(ready);
        let name = name.to_owned();
        Closure::<dyn FnMut()>::new(move || {
            leptos::logging::warn!("[hm-ui] 样式表 {name} 加载失败");
            ready.css_done();
        })
    };
    link.set_onload(Some(on_load.as_ref().unchecked_ref()));
    link.set_onerror(Some(on_error.as_ref().unchecked_ref()));
    // 一次性回调、页面生命周期内只挂三次：交给 JS GC 管理
    on_load.forget();
    on_error.forget();
    head.append_child(&link)?;
    Ok(())
}

/// 图标 sprite：`icons.svg` 由 trunk 拷进 dist，启动时注入一次（台账 §4.5，取代 sync-icons.mjs
/// 「全文写进两份 HTML」）。插在 body 最前，与 TS 两份 HTML 的位置相同，`<use href="#i-*">` 照旧解析。
/// `boot.js` 已在 wasm 挂载前注入（P2-1：页面一挂上图标就在）时不再取；它没取到才由这里补。
fn inject_icons(ready: Rc<Ready>) {
    let injected = document()
        .and_then(|d| d.query_selector("body > svg > symbol").ok().flatten())
        .is_some();
    if injected {
        ready.icons_done();
        return;
    }
    bridge::fetch_text("./icons.svg", move |res| {
        match res {
            Ok(svg) => {
                // 源文件根元素是 style="display: none"：内联样式属性在 CSP style-src 'self' 下被拦，
                // sprite 会按 300×150 的默认尺寸占位。与 sync-icons.mjs 写进 HTML 的形态一致，改成 class="hidden"。
                let svg = svg.replacen("style=\"display: none\"", "class=\"hidden\"", 1);
                let body = document().and_then(|d| d.body());
                match body.map(|b| b.insert_adjacent_html("afterbegin", &svg)) {
                    Some(Ok(())) => {}
                    Some(Err(err)) => leptos::logging::warn!("[hm-ui] 注入图标失败：{err:?}"),
                    None => leptos::logging::warn!("[hm-ui] 注入图标失败：没有 body"),
                }
            }
            Err(err) => leptos::logging::warn!("[hm-ui] 读取 icons.svg 失败：{err:?}"),
        }
        ready.icons_done();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_defaults_follow_window_label() {
        assert_eq!(Params::parse("", false, None).page, Page::Main);
        assert_eq!(Params::parse("", true, Some("main")).page, Page::Main);
        assert_eq!(Params::parse("", true, Some("overlay")).page, Page::Overlay);
        assert_eq!(
            Params::parse("", true, Some("panel-deck")).page,
            Page::Overlay
        );
    }

    #[test]
    fn page_param_wins_over_label() {
        assert_eq!(
            Params::parse("?page=overlay", true, Some("main")).page,
            Page::Overlay
        );
        assert_eq!(
            Params::parse("?page=status", false, None).page,
            Page::Status
        );
        assert_eq!(
            Params::parse("?page=main", true, Some("overlay")).page,
            Page::Main
        );
        assert_eq!(Params::parse("?page=bogus", false, None).page, Page::Main);
    }

    /// NEW-r11-size-split-04：`boot.js` 的选包规则（`pageParam` / `windowLabel` / `wantsOverlay`）与本文件的
    /// [`Params::parse`] 对拍——共享向量 `crates/hm-ui/boot-vectors.json` 的 `page` 段，JS 一侧由 hm-browser
    /// cascade-smoke（`smoke/tsport_b.rs`）在 Chromium 里跑产物 boot.js 的同一段规则（boot.js 选悬浮层包 ⇔ 这里解析出的页不是主窗）。
    #[test]
    fn page_rules_match_the_shared_boot_vectors() {
        let all: serde_json::Value =
            serde_json::from_str(include_str!("../boot-vectors.json")).expect("向量是 JSON");
        let vectors = all["page"].as_array().expect("page 段是数组");
        assert!(vectors.len() >= 20, "向量太少：{}", vectors.len());
        for v in vectors {
            let search = v["search"].as_str().expect("search 是字符串");
            let page = Params::parse(search, true, v["label"].as_str()).page;
            assert_eq!(
                page.as_str(),
                v["page"].as_str().expect("page 是字符串"),
                "{v}"
            );
            assert_eq!(
                page != Page::Main,
                v["overlay"].as_bool().expect("overlay 是布尔"),
                "{v}"
            );
        }
    }

    #[test]
    fn each_package_mounts_only_its_own_pages() {
        for page in [Page::Main, Page::Overlay, Page::Status] {
            assert_eq!(Entry::Main.page(page), Page::Main, "主窗包：{page:?}");
        }
        assert_eq!(Entry::Overlay.page(Page::Overlay), Page::Overlay);
        assert_eq!(Entry::Overlay.page(Page::Status), Page::Status);
        // overlay.html 不带 `?page=`、取不到 label（普通浏览器）时解析成主窗，悬浮层包按悬浮层挂
        assert_eq!(
            Entry::Overlay.page(Params::parse("", false, None).page),
            Page::Overlay
        );
        assert_eq!(
            Entry::Overlay.page(Params::parse("?page=status&frames=0", false, None).page),
            Page::Status
        );
    }

    /// P2-1：index.html 静态挂的主窗三张只在本页要的正是它们时沿用；悬浮层页 / 顺序不同 / 一张都没有都要重挂。
    #[test]
    fn static_sheets_kept_only_when_they_are_the_pages_own() {
        let main: Vec<String> = ["tokens.css", "components-main.css", "main.css"]
            .iter()
            .map(|n| format!("http://localhost/styles/{n}"))
            .collect();
        assert!(sheets_match(&main, &Page::Main.stylesheets()));
        assert!(
            sheets_match(&main, &Page::Status.stylesheets()),
            "状态页 PoC 用主窗三张"
        );
        assert!(!sheets_match(&main, &Page::Overlay.stylesheets()));
        assert!(
            !sheets_match(&[], &Page::Overlay.stylesheets()),
            "overlay.html 没有静态样式表"
        );
        let swapped = [main[1].clone(), main[0].clone(), main[2].clone()];
        assert!(
            !sheets_match(&swapped, &Page::Main.stylesheets()),
            "顺序不同"
        );
        let elsewhere: Vec<String> = main.iter().map(|h| h.replace("/styles/", "/x/")).collect();
        assert!(!sheets_match(&elsewhere, &Page::Main.stylesheets()));
    }

    #[test]
    fn frame_driver_defaults_depend_on_host() {
        let no_host = Params::parse("", false, None);
        assert_eq!(no_host.frames, 600, "无宿主：合成帧驱动");
        let host = Params::parse("", true, Some("main"));
        assert_eq!(host.frames, 0, "有宿主：不开合成帧");
        let p = Params::parse(
            "?frames=10&warmup=2&interval=0&lang=en-US&base=light",
            false,
            None,
        );
        assert_eq!((p.frames, p.warmup, p.interval_ms), (10, 2, 1));
        assert_eq!(p.lang, "en-US");
        assert!(p.light);
        assert_eq!(Params::parse("?lang=zh-CN", false, None).lang, "zh-CN");
        assert_eq!(Params::parse("?lang=", false, None).lang, "zh-CN");
        assert_eq!(Params::parse("?lang=en", false, None).lang, "en-US");
    }

    /// r15 ②：闸门已全开时 `on_all` 立即执行。
    #[test]
    fn on_all_runs_at_once_when_already_ready() {
        let ready = Ready::new(0);
        ready.icons_done();
        ready.frame_done();
        assert!(ready.all());
        let hits = Rc::new(Cell::new(0_u32));
        let h = Rc::clone(&hits);
        ready.on_all(move || h.set(h.get() + 1));
        assert_eq!(hits.get(), 1);
    }

    /// r15 ②：闸门未全开时 `on_all` 排队，等 `all()` 成立的那一刻执行一次；之后各项再报完成不再执行。
    #[test]
    fn on_all_waits_until_ready_then_runs_once() {
        let ready = Ready::new(2);
        let hits = Rc::new(Cell::new(0_u32));
        let h = Rc::clone(&hits);
        ready.on_all(move || h.set(h.get() + 1));
        ready.frame_done();
        ready.icons_done();
        ready.css_done();
        assert!(!ready.all());
        assert_eq!(hits.get(), 0, "还差一张样式表");
        ready.css_done();
        assert!(ready.all());
        assert_eq!(hits.get(), 1, "全开时执行");
        ready.frame_done();
        ready.css_done();
        ready.icons_done();
        assert_eq!(hits.get(), 1, "只执行一次");
    }
}
