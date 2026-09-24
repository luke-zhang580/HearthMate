//! 启动：URL 参数、文档准备（`<html>` 属性 / 按页挂样式表 / 注入图标 sprite）、就绪闸门。
//!
//! 一个 trunk 入口承载两个 PoC 页面（`?page=overlay` 默认 / `?page=status`），两页的样式表互斥
//! （overlay.css 与 main.css 都给 body 定样式），所以不在 index.html 里静态 `<link>`，而是由这里按页
//! 插入——文件本身由 trunk 从 `src/renderer/styles/` 原样拷到 `dist/styles/`（CSS 零改动，DOM / 类名与
//! TS 渲染层 1:1，才能截图对拍）。

use std::cell::Cell;
use std::rc::Rc;

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::bridge;

/// PoC 页面。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// 悬浮层卡组面板（`overlay.html` 的 `#deck-panel` 最小复刻）
    Overlay,
    /// 主窗状态页结论条（`index.html` 的 `.status-hero` 最小复刻）
    Status,
}

impl Page {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Overlay => "overlay",
            Self::Status => "status",
        }
    }

    /// 与 TS 两份 HTML 的 `<link rel="stylesheet">` 同序。
    fn stylesheets(self) -> [&'static str; 3] {
        match self {
            Self::Overlay => ["tokens.css", "components-overlay.css", "overlay.css"],
            Self::Status => ["tokens.css", "components-main.css", "main.css"],
        }
    }
}

/// 帧驱动的更新方式（都在同一套 DOM 上跑，便于横比）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// 细粒度：只改变化的行级信号（等价于 `reactive_stores` 的 Patch；宿主帧已在内存里）
    Fine,
    /// 同 Fine，但每帧先 `serde_json::from_str` 整帧（模拟台账 §4.3「状态流改 Channel、wasm 内反序列化」）
    Json,
    /// 粗粒度：每帧整表重建（对照 TS 现状的 `body.innerHTML = ''` + 重建）
    Rebuild,
}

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
/// `page=overlay|status`、`mode=fine|json|rebuild`、`frames=N`（计入统计的帧数，0 = 不开帧驱动，
/// 截图对拍用静态页）、`warmup=N`、`interval=毫秒`、`lang=zh-CN|en-US`（样例模式的字典）、
/// `base=light`（浅色基底）、`art=cdn`（卡牌行背景走 HearthstoneJSON 小图，缺省不加载卡图）。
#[derive(Clone, Debug)]
pub struct Params {
    pub page: Page,
    pub mode: Mode,
    pub frames: u32,
    pub warmup: u32,
    pub interval_ms: u32,
    pub lang: String,
    pub light: bool,
    pub art: bool,
    /// 有宿主桥（`window.__TAURI__`，真 Tauri 或审阅替身）时走 invoke / listen，否则读内置样例帧
    pub tauri: bool,
}

impl Params {
    pub fn from_location() -> Self {
        let search = web_sys::window()
            .and_then(|w| w.location().search().ok())
            .unwrap_or_default();
        Self::parse(&search, bridge::has_tauri())
    }

    fn parse(search: &str, tauri: bool) -> Self {
        let mut p = Self {
            page: Page::Overlay,
            mode: Mode::Fine,
            // 接宿主时默认不开合成帧驱动：真实帧与合成帧会互相覆盖
            frames: if tauri { 0 } else { 600 },
            warmup: 30,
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
                "page" if value == "status" => p.page = Page::Status,
                "page" => p.page = Page::Overlay,
                "mode" => {
                    p.mode = match value {
                        "json" => Mode::Json,
                        "rebuild" => Mode::Rebuild,
                        _ => Mode::Fine,
                    }
                }
                "frames" => p.frames = value.parse().unwrap_or(p.frames),
                "warmup" => p.warmup = value.parse().unwrap_or(p.warmup),
                "interval" => p.interval_ms = value.parse::<u32>().unwrap_or(p.interval_ms).max(1),
                "lang" if value == "en-US" => p.lang = "en-US".to_owned(),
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
}

impl Ready {
    pub fn new(css: u32) -> Rc<Self> {
        Rc::new(Self {
            css_pending: Cell::new(css),
            icons: Cell::new(false),
            frame: Cell::new(false),
        })
    }

    fn css_done(&self) {
        self.css_pending
            .set(self.css_pending.get().saturating_sub(1));
    }

    fn icons_done(&self) {
        self.icons.set(true);
    }

    pub fn frame_done(&self) {
        self.frame.set(true);
    }

    pub fn all(&self) -> bool {
        self.css_pending.get() == 0 && self.icons.get() && self.frame.get()
    }

    /// 写进性能节点的等待原因（排查「一直 waiting」用）。
    pub fn describe(&self) -> String {
        format!(
            "css_pending={} icons={} frame={}",
            self.css_pending.get(),
            self.icons.get(),
            self.frame.get()
        )
    }
}

fn document() -> Option<web_sys::Document> {
    web_sys::window().and_then(|w| w.document())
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

/// 文档准备：`<html>` 属性、按页挂三张样式表、异步注入图标 sprite。返回就绪闸门。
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
            for name in sheets {
                if let Err(err) = append_stylesheet(&doc, &head, name, &ready) {
                    leptos::logging::warn!("[hm-ui] 样式表 {name} 挂载失败：{err:?}");
                    ready.css_done();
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
fn inject_icons(ready: Rc<Ready>) {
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
