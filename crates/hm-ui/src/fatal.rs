//! 全局致命兜底（TS `renderer/src/shared/fatal.ts` 的 `bindFatalHandlers` / `showFatalBanner`，R-02 / O-02；
//! 验收登记 NEW-hmui-b1-03，批 3 前置）：
//!
//! - `window` 的 `error` / `unhandledrejection` → 顶部致命横幅「Unexpected error: …」，同时经 `renderer-log`
//!   落主进程日志（EN-07：release 包没有 stderr，渲染层异常只在 devtools 里可见）；
//! - panic：在 `console_error_panic_hook`（控制台打栈）之后再挂一层 hook，把 panic 文本交给同一条横幅；
//! - 入口初始化失败（壳的 `start_frames` 回调）→ [`show_fatal`]`(FatalKind::Init, …)`，与 TS
//!   `main().catch(showFatalBanner)` 同口径。
//!
//! **panic 路径的约束**：hm-ui 两档 profile 都是 `panic = "abort"`，hook 返回后 wasm 立刻 trap，实例此后
//! 不能再可靠运行（借用标记、响应式图都停在半途）。所以 hook 里只做**同步**的 DOM 写入和一次**同步发出**
//! 的 invoke：不 spawn、不 await、不读信号、RefCell 只用 `try_borrow`（借用冲突时退回英文文案，不再 panic）。
//! `renderer-log` 的 Promise 交给 JS 内建 `Boolean` 收尾（[`crate::bridge::invoke_detached`]），落定时不回 wasm；
//! 「关闭」按钮的点击处理是 `classList.toggle.bind(classList, "hidden", true)`——纯 JS 绑定函数，trap 之后也能关。
//! panic 之后再来的 `error`（trap 本身会以 `RuntimeError: unreachable` 冒到 window）不再改写横幅。
//! trap 后整窗停止响应（帧不再更新、按钮全失效；TS 的异常只中断一个回调），所以 panic 横幅在文案后追加一句
//! 「界面已停止响应」，并在「关闭」前加一颗「重新载入」，点击处理是 `location.reload.bind(location)`（同样是纯 JS
//! 绑定函数；r13 w3-parity-fix P2-4）。普通（非 panic）错误的横幅不变。
//!
//! 横幅 DOM / 类名同 TS：页面已有 `#fatal-banner`（主窗壳 / 状态页 PoC 照 `index.html` 渲染的静态节点）就复用，
//! 没有就照 TS `ensureBanner` 造一个（`banner err fatal fatal-banner hidden`、`role="alert"`、图标 + `.txt` 文案 +
//! `.btn.ghost` 关闭钮，最小内联样式经 CSSOM 写——CSP 安全）。文案：字典就绪时用 `fatal.init` / `fatal.unhandled` /
//! `fatal.dismiss`，否则英文回退同 TS；字典由壳在换字典时经 [`remember_dict`] 抄一份进来。

use std::cell::{Cell, RefCell};

use js_sys::{Array, Function, Object, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::i18n::I18n;

/// 单条上报的长度上限（同 TS `RENDERER_LOG_MAX_CHARS`；主进程另有截断）。
pub const RENDERER_LOG_MAX_CHARS: usize = 4000;
/// 横幅里错误原文的长度上限（同 TS `errorText(err)` 的缺省 `max = 200`）。
const DETAIL_MAX_CHARS: usize = 200;
const SVG_NS: &str = "http://www.w3.org/2000/svg";
/// 动态造的横幅在没有对应 CSS 的窗口里也要可见：最小内联样式（与 TS `ensureBanner` 逐字相同）。
const FALLBACK_CSS: &str =
    "position:fixed;top:0;left:0;right:0;z-index:var(--z-fatal,1100);display:flex;\
align-items:center;gap:12px;min-height:44px;padding:0 16px;\
background:var(--hm-err-soft,rgba(120,24,32,.94));color:var(--hm-err-text,#fff);\
border-bottom:1px solid var(--hm-err-line,transparent);\
font:13px/1.4 var(--hm-font,sans-serif)";

/// 致命错误的来源。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FatalKind {
    /// 入口初始化失败（TS `'init'`）
    Init,
    /// 未处理的 Promise 拒绝 / 未捕获异常（TS `'unhandled'`）
    Unhandled,
    /// Rust panic（横幅文案同 `Unhandled`；日志里单独标出）
    Panic,
}

impl FatalKind {
    /// 日志里的种类名（TS `reportRendererError(`[renderer] ${kind}`, …)`）。
    pub fn label(self) -> &'static str {
        match self {
            Self::Init => "init",
            Self::Unhandled => "unhandled",
            Self::Panic => "panic",
        }
    }
}

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    /// 已经因 panic 挂过横幅：之后的 `error`（多半就是 trap 冒出来的 `unreachable`）不再改写它
    static PANICKED: Cell<bool> = const { Cell::new(false) };
    /// 壳最近一次的字典快照（[`remember_dict`]）
    static DICT: RefCell<Option<I18n>> = const { RefCell::new(None) };
}

/* ───────────────────────── 纯函数（原生单测） ───────────────────────── */

/// 错误原文的展示形（TS `errorText` 的后半段）：空白折成一个空格、去首尾；空串写 `Unknown error`；
/// 超过 `max` 个字符截成 `max − 1` 个 + `…`（TS 按 UTF-16 码元计，这里按字符计）。
pub fn error_text(raw: &str, max: usize) -> String {
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return "Unknown error".to_owned();
    }
    if text.chars().count() <= max {
        return text;
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// 横幅文案（TS `showFatalBanner` 的两档 `fmtOr`）：字典有键用译文，没有就用英文回退。
pub fn banner_text(dict: &I18n, kind: FatalKind, detail: &str) -> String {
    let vars = [("err", detail)];
    match kind {
        FatalKind::Init => dict.format_or(
            "fatal.init",
            "HearthMate failed to initialize: {err}",
            &vars,
        ),
        FatalKind::Unhandled | FatalKind::Panic => {
            dict.format_or("fatal.unhandled", "Unexpected error: {err}", &vars)
        }
    }
}

/// panic 横幅追加的一句与「重新载入」钮的文案（P2-4）。字典里没有这两个键（panic 早于首个字典、借用冲突退回空字典、
/// 首帧前的启动字典）时用内置双语，英文在前、中文在后。
fn panic_texts(dict: &I18n) -> (String, String) {
    (
        dict.text_or(
            "fatal.stalled",
            "The interface has stopped responding; reload to continue. 界面已停止响应，请重新载入。",
        ),
        dict.text_or("fatal.reload", "Reload · 重新载入"),
    )
}

/// 一条异常的上报正文（TS `rendererLogText`）：`[hm-ui] <种类>: <正文>`，截到 [`RENDERER_LOG_MAX_CHARS`]。
pub fn log_text(kind: FatalKind, body: &str) -> String {
    format!("[hm-ui] {}: {body}", kind.label())
        .chars()
        .take(RENDERER_LOG_MAX_CHARS)
        .collect()
}

/// panic 载荷里的消息（`panic!("…")` 是 `&str`，带格式参数的是 `String`）。
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic".to_owned()
    }
}

/* ───────────────────────── 字典 ───────────────────────── */

/// 壳在换字典时抄一份进来（`Effect` 里调，随字典重跑）；致命路径只读、不订阅。
pub fn remember_dict(dict: I18n) {
    DICT.with(|d| {
        if let Ok(mut slot) = d.try_borrow_mut() {
            *slot = Some(dict);
        }
    });
}

/// 当前字典快照；没有 / 借用冲突（panic 正好发生在写字典途中）时用空字典 → 全部英文回退。
fn dict_snapshot() -> I18n {
    DICT.try_with(|d| d.try_borrow().ok().and_then(|slot| slot.clone()))
        .ok()
        .flatten()
        .unwrap_or_default()
}

/* ───────────────────────── 横幅 ───────────────────────── */

fn svg_icon(doc: &web_sys::Document, name: &str, class: &str) -> Option<web_sys::Element> {
    let svg = doc.create_element_ns(Some(SVG_NS), "svg").ok()?;
    svg.set_attribute("class", class).ok()?;
    svg.set_attribute("aria-hidden", "true").ok()?;
    let use_el = doc.create_element_ns(Some(SVG_NS), "use").ok()?;
    use_el.set_attribute("href", &format!("#{name}")).ok()?;
    svg.append_child(&use_el).ok()?;
    Some(svg)
}

/// `target[method].bind(target, ...args)`：纯 JS 绑定函数。挂到按钮的 `onclick` 后点击不经 wasm，trap 之后照样能用。
fn js_bound(target: &JsValue, method: &str, args: &[JsValue]) -> Option<Function> {
    let func = Reflect::get(target, &JsValue::from_str(method)).ok()?;
    let bind: Function = Reflect::get(&func, &JsValue::from_str("bind"))
        .ok()?
        .dyn_into()
        .ok()?;
    let list = Array::new();
    list.push(target);
    for arg in args {
        list.push(arg);
    }
    Reflect::apply(&bind, &func, &list)
        .ok()?
        .dyn_into::<Function>()
        .ok()
}

/// 「关闭」：`banner.classList.toggle.bind(banner.classList, "hidden", true)` 挂到按钮的 `onclick`
/// （纯 JS 绑定函数，trap 之后也能关；属性赋值天然幂等，重复挂不会叠监听）。
fn bind_dismiss(button: &web_sys::Element, banner: &web_sys::Element) {
    let Some(button) = button.dyn_ref::<web_sys::HtmlElement>() else {
        return;
    };
    let list: JsValue = banner.class_list().into();
    let args = [JsValue::from_str("hidden"), JsValue::TRUE];
    if let Some(hide) = js_bound(&list, "toggle", &args) {
        button.set_onclick(Some(&hide));
    }
}

/// panic 横幅的「重新载入」（P2-4）：`.btn.secondary`（同更新横幅的动作钮）+ 刷新图标 + 文案，点击处理是
/// `location.reload.bind(location)`。`margin-left: auto` 经 CSSOM 写，把它和「关闭」并到右侧（主窗 `.fatal-banner`
/// 是 `justify-content: space-between`，三个子节点时它会落在正中）。
fn reload_button(doc: &web_sys::Document, label: &str) -> Option<web_sys::Element> {
    let button = doc.create_element("button").ok()?;
    button.set_attribute("type", "button").ok()?;
    button.set_id("fatal-banner-reload");
    button.set_class_name("btn secondary");
    let icon = svg_icon(doc, "i-refresh", "ic")?;
    let text = doc.create_element("span").ok()?;
    text.set_text_content(Some(label));
    button.append_child(&icon).ok()?;
    button.append_child(&text).ok()?;
    let html = button.dyn_ref::<web_sys::HtmlElement>()?;
    let _margin = html.style().set_property("margin-left", "auto");
    let location: JsValue = web_sys::window()?.location().into();
    html.set_onclick(Some(&js_bound(&location, "reload", &[])?));
    Some(button)
}

/// 「重新载入」插在「关闭」之前（已经有就不再加：每个实例只 panic 一次，这里只是防御）。
fn add_reload(doc: &web_sys::Document, banner: &web_sys::Element, label: &str) {
    if doc.get_element_by_id("fatal-banner-reload").is_some() {
        return;
    }
    let Some(button) = reload_button(doc, label) else {
        return;
    };
    let dismiss = doc.get_element_by_id("fatal-banner-dismiss");
    if banner.insert_before(&button, dismiss.as_deref()).is_err() {
        let _appended = banner.append_child(&button);
    }
}

/// 横幅两个节点：外框与文案槽。
struct BannerNodes {
    banner: web_sys::Element,
    text: web_sys::Element,
}

/// 复用页面里的 `#fatal-banner`，没有就照 TS `ensureBanner` 造一个插到 `<body>` 最前。
fn ensure_banner(doc: &web_sys::Document, dismiss_label: &str) -> Option<BannerNodes> {
    if let (Some(banner), Some(text)) = (
        doc.get_element_by_id("fatal-banner"),
        doc.get_element_by_id("fatal-banner-text"),
    ) {
        if let Some(button) = doc.get_element_by_id("fatal-banner-dismiss") {
            bind_dismiss(&button, &banner);
        }
        return Some(BannerNodes { banner, text });
    }
    let banner = doc.create_element("div").ok()?;
    banner.set_id("fatal-banner");
    // FINAL-SPEC §4.3「Banner」：.banner.err；旧类名 .fatal-banner 保留（各窗口 CSS 与测试都认它）
    banner.set_class_name("banner err fatal fatal-banner hidden");
    banner.set_attribute("role", "alert").ok()?;
    if let Some(html) = banner.dyn_ref::<web_sys::HtmlElement>() {
        html.style().set_css_text(FALLBACK_CSS);
    }
    let icon = svg_icon(doc, "i-err-f", "ic lg f")?;
    let text = doc.create_element("span").ok()?;
    text.set_id("fatal-banner-text");
    text.set_class_name("txt");
    let button = doc.create_element("button").ok()?;
    button.set_attribute("type", "button").ok()?;
    button.set_id("fatal-banner-dismiss");
    button.set_class_name("btn ghost");
    // 文案槽结构与 index.html 一致：图标是兄弟 <svg>，文案在内层 <span>（§2.4 按钮结构）
    let close = svg_icon(doc, "i-close", "ic")?;
    let label = doc.create_element("span").ok()?;
    label.set_text_content(Some(dismiss_label));
    button.append_child(&close).ok()?;
    button.append_child(&label).ok()?;
    banner.append_child(&icon).ok()?;
    banner.append_child(&text).ok()?;
    banner.append_child(&button).ok()?;
    doc.body()?.prepend_with_node_1(&banner).ok()?;
    bind_dismiss(&button, &banner);
    Some(BannerNodes { banner, text })
}

/// 写横幅（同步，只碰 DOM）：重复调用覆盖为最新一条。`reload_label` 有值（panic）时加「重新载入」。
fn paint_banner(text: &str, dismiss_label: &str, reload_label: Option<&str>) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let Some(nodes) = ensure_banner(&doc, dismiss_label) else {
        return;
    };
    nodes.text.set_text_content(Some(text));
    if let Some(label) = reload_label {
        add_reload(&doc, &nodes.banner, label);
    }
    let _shown = nodes.banner.class_list().remove_1("hidden");
    // .hidden 由各窗口 CSS 定义；动态造的横幅清掉内联 display 兜底（同 TS `style.display = ''`）
    if let Some(html) = nodes.banner.dyn_ref::<web_sys::HtmlElement>() {
        let _cleared = html.style().set_property("display", "");
    }
}

/// panic 横幅挂出后让它看得见、点得到（R13-X5）。只在 panic 时做：trap 之后整窗冻住，只剩横幅上的纯 JS 按钮能点；
/// TS 的异常不冻界面，横幅同位（`#content` 顶端）、不吸顶、也不关框，hm-ui 普通错误同 TS 不动。
/// - 主窗横幅在 `#content` 滚动区顶端：用户下滚过就看不到「界面已停止响应 / 重新载入」——同步滚回顶部（只写
///   `scrollTop`，`scroll` 事件异步派发，不重入 wasm）；
/// - 模态框（`showModal()`）开着时框外是 inert 的，横幅上的按钮点不到——把打开着的 `<dialog>` 关掉。`close()` 会同步
///   派发焦点事件（委托的 focusout 在 wasm 里），hook 里不能重入，所以交给 `setTimeout` + 纯 JS 绑定函数
///   （`dialog.close.bind(dialog)`），trap 之后由 JS 自己执行，与按 Esc 走原生 `cancel` 相同；关框还焦点之后再滚回顶部一次
///   （同样是绑定函数 `content.scrollTo.bind(content, 0, 0)`）。
fn bring_banner_into_reach(doc: &web_sys::Document) {
    let content = doc.get_element_by_id("content");
    if let Some(content) = &content {
        content.set_scroll_top(0);
    }
    let Some(win) = web_sys::window() else {
        return;
    };
    let selector = Array::new();
    selector.push(&JsValue::from_str("dialog[open]"));
    let Ok(open) = crate::bridge::call_js_method(doc.as_ref(), "querySelectorAll", &selector)
    else {
        return;
    };
    let mut closing = false;
    for dialog in Array::from(&open).iter() {
        if let Some(close) = js_bound(&dialog, "close", &[]) {
            closing |= win.set_timeout_with_callback(&close).is_ok();
        }
    }
    let zero = JsValue::from_f64(0.0);
    let rescroll = content
        .filter(|_| closing)
        .and_then(|c| js_bound(c.as_ref(), "scrollTo", &[zero.clone(), zero]));
    if let Some(rescroll) = rescroll {
        let _timer = win.set_timeout_with_callback(&rescroll);
    }
}

/// 经 `renderer-log` 落主进程日志（同步发出、不等回包；无宿主时什么都不做）。
fn report(message: &str) {
    let payload = Object::new();
    let _level = Reflect::set(
        &payload,
        &JsValue::from_str("level"),
        &JsValue::from_str("error"),
    );
    let _message = Reflect::set(
        &payload,
        &JsValue::from_str("message"),
        &JsValue::from_str(message),
    );
    let args = Object::new();
    let _payload = Reflect::set(&args, &JsValue::from_str("payload"), &payload);
    let _sent = crate::bridge::invoke_detached("renderer_log", &args);
}

/// 致命错误的统一出口：控制台、主进程日志、顶部横幅（TS `showFatalBanner`）。
/// `detail` 是给人看的原文（会再按 TS `errorText` 折空白、截 200 字），`log` 是日志正文（可带栈）。
fn raise(kind: FatalKind, detail: &str, log: &str) {
    if kind != FatalKind::Panic {
        if PANICKED.try_with(Cell::get).unwrap_or(true) {
            return;
        }
        leptos::logging::error!("[hm-ui] fatal {}: {detail}", kind.label());
    }
    report(&log_text(kind, log));
    let dict = dict_snapshot();
    let mut text = banner_text(&dict, kind, &error_text(detail, DETAIL_MAX_CHARS));
    // panic = "abort"：hook 返回即 trap，界面从此冻住——说清楚，并给一颗 trap 后仍能点的「重新载入」（P2-4）
    let reload = (kind == FatalKind::Panic).then(|| {
        let (stalled, reload) = panic_texts(&dict);
        text.push(' ');
        text.push_str(&stalled);
        reload
    });
    paint_banner(
        &text,
        &dict.text_or("fatal.dismiss", "Dismiss"),
        reload.as_deref(),
    );
    if kind == FatalKind::Panic {
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            bring_banner_into_reach(&doc);
        }
    }
}

/// 页面主动报致命错误（壳的入口初始化失败等）。
pub fn show_fatal(kind: FatalKind, detail: &str) {
    raise(kind, detail, detail);
}

/* ───────────────────────── 事件与 panic hook ───────────────────────── */

/// JS 异常 / 拒绝值 → 原文（TS `errorText` 的前半段：null / undefined 为空，其余同 `bridge::js_error_text`）。
fn js_detail(value: &JsValue) -> String {
    if value.is_null() || value.is_undefined() {
        return String::new();
    }
    crate::bridge::js_error_text(value)
}

/// 日志正文：原文 + 栈（有则附，同 TS `rendererLogText`）。
fn js_log(value: &JsValue, detail: &str) -> String {
    let stack = if value.is_object() {
        Reflect::get(value, &JsValue::from_str("stack"))
            .ok()
            .and_then(|s| s.as_string())
    } else {
        None
    };
    match stack {
        Some(stack) => format!("{detail}\n{stack}"),
        None => detail.to_owned(),
    }
}

/// `window` 的 `error`：TS `e.error ?? e.message`。
fn on_error(ev: web_sys::Event) {
    let ev_js: &JsValue = ev.as_ref();
    let error = Reflect::get(ev_js, &JsValue::from_str("error"))
        .ok()
        .filter(|e| !e.is_null() && !e.is_undefined());
    let value = error.unwrap_or_else(|| {
        Reflect::get(ev_js, &JsValue::from_str("message")).unwrap_or(JsValue::UNDEFINED)
    });
    let detail = js_detail(&value);
    raise(FatalKind::Unhandled, &detail, &js_log(&value, &detail));
}

/// `window` 的 `unhandledrejection`：TS `e.reason`。
fn on_rejection(ev: web_sys::Event) {
    let ev_js: &JsValue = ev.as_ref();
    let reason = Reflect::get(ev_js, &JsValue::from_str("reason")).unwrap_or(JsValue::UNDEFINED);
    let detail = js_detail(&reason);
    raise(FatalKind::Unhandled, &detail, &js_log(&reason, &detail));
}

/// panic hook 的第二层（第一层 `console_error_panic_hook` 已把完整栈打到控制台）。
fn on_panic(info: &std::panic::PanicHookInfo<'_>) {
    if PANICKED.try_with(|p| p.replace(true)).unwrap_or(true) {
        // 同一实例第二次 panic（或 TLS 不可用）：不再碰 DOM
        return;
    }
    let detail = panic_message(info.payload());
    raise(FatalKind::Panic, &detail, &info.to_string());
}

fn add_window_listener(win: &web_sys::Window, event: &str, handler: fn(web_sys::Event)) {
    let cb = Closure::<dyn FnMut(JsValue)>::new(move |ev: JsValue| {
        handler(ev.unchecked_into::<web_sys::Event>());
    });
    let target: &web_sys::EventTarget = win.as_ref();
    match target.add_event_listener_with_callback(event, cb.as_ref().unchecked_ref()) {
        // 兜底伴随页面整个生命周期，回调交给 JS GC
        Ok(()) => cb.forget(),
        Err(err) => leptos::logging::warn!("[hm-ui] 绑定 window.{event} 失败：{err:?}"),
    }
}

/// 全局兜底：入口在 `console_error_panic_hook::set_once()` 之后、挂载之前调一次（幂等）。
pub fn install() {
    if INSTALLED.replace(true) {
        return;
    }
    let console_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        console_hook(info);
        on_panic(info);
    }));
    let Some(win) = web_sys::window() else {
        return;
    };
    add_window_listener(&win, "unhandledrejection", on_rejection);
    add_window_listener(&win, "error", on_error);
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn dict(pairs: &[(&str, &str)]) -> I18n {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        I18n::new("zh-CN".to_owned(), map)
    }

    /// 字典没就绪（getState 失败时常见）：英文回退与 TS `fmtOr` 的回退串逐字相同。
    #[test]
    fn banner_text_falls_back_to_ts_english() {
        let empty = I18n::default();
        assert_eq!(
            banner_text(&empty, FatalKind::Init, "boom"),
            "HearthMate failed to initialize: boom"
        );
        assert_eq!(
            banner_text(&empty, FatalKind::Unhandled, "boom"),
            "Unexpected error: boom"
        );
        assert_eq!(
            banner_text(&empty, FatalKind::Panic, "index out of bounds"),
            "Unexpected error: index out of bounds",
            "panic 走 unhandled 文案"
        );
    }

    #[test]
    fn banner_text_uses_locale_when_ready() {
        let zh = dict(&[
            ("fatal.init", "HearthMate 初始化失败：{err}。"),
            ("fatal.unhandled", "发生未处理的错误：{err}"),
        ]);
        assert_eq!(
            banner_text(&zh, FatalKind::Init, "x"),
            "HearthMate 初始化失败：x。"
        );
        assert_eq!(
            banner_text(&zh, FatalKind::Panic, "y"),
            "发生未处理的错误：y"
        );
    }

    /// P2-4：panic 横幅的追加句与「重新载入」——字典有键用译文，没有（含首帧前的启动字典）用内置双语。
    #[test]
    fn panic_texts_use_locale_or_bilingual_fallback() {
        let (stalled, reload) = panic_texts(&I18n::default());
        assert!(stalled.contains("stopped responding") && stalled.contains("界面已停止响应"));
        assert!(reload.contains("Reload") && reload.contains("重新载入"));
        let zh = dict(&[
            ("fatal.stalled", "界面已停止响应，请重新载入。"),
            ("fatal.reload", "重新载入"),
        ]);
        assert_eq!(
            panic_texts(&zh),
            (
                "界面已停止响应，请重新载入。".to_owned(),
                "重新载入".to_owned()
            )
        );
    }

    /// TS `errorText`：空白折叠、去首尾、空串兜底、200 字截断加省略号。
    #[test]
    fn error_text_matches_ts_error_text() {
        assert_eq!(error_text("  a \n\t b  ", 200), "a b");
        assert_eq!(error_text("   ", 200), "Unknown error");
        assert_eq!(error_text("", 200), "Unknown error");
        assert_eq!(error_text("abcdef", 6), "abcdef");
        assert_eq!(error_text("abcdefg", 6), "abcde…");
        assert_eq!(
            error_text("中文错误原文很长", 4),
            "中文错…",
            "按字符截，不切坏 UTF-8"
        );
    }

    #[test]
    fn log_text_prefixes_kind_and_caps_length() {
        assert_eq!(log_text(FatalKind::Init, "x"), "[hm-ui] init: x");
        assert_eq!(log_text(FatalKind::Unhandled, "x"), "[hm-ui] unhandled: x");
        assert_eq!(log_text(FatalKind::Panic, "x"), "[hm-ui] panic: x");
        let long = "长".repeat(RENDERER_LOG_MAX_CHARS * 2);
        assert_eq!(
            log_text(FatalKind::Panic, &long).chars().count(),
            RENDERER_LOG_MAX_CHARS
        );
    }

    /// 源码里 `head` 起到函数结尾（下一个顶格 `}`）的片段。
    fn fn_body<'a>(src: &'a str, head: &str) -> &'a str {
        let at = src
            .find(head)
            .unwrap_or_else(|| panic!("源码里找不到 `{head}`"));
        let len = src[at..].find("\n}\n").map_or(src.len() - at, |e| e + 3);
        &src[at..at + len]
    }

    /// R13-X5：panic 横幅挂出之后（只在 panic 时）`#content` 滚回顶部、打开着的 `<dialog>` 经 `setTimeout` + 纯 JS 绑定
    /// 函数关掉——hook 里不同步 `close()`（会同步派发焦点事件重入 wasm）。DOM 行为原生单测里跑不到，锁接线（真机核对
    /// 见报告）：用户下滚后 panic 能看到「重新载入」，模态框开着时 panic 也点得到。
    #[test]
    fn panic_banner_is_brought_into_view_and_out_of_inert() {
        let src = include_str!("fatal.rs");
        let raise = fn_body(src, "fn raise(kind: FatalKind");
        let paint = raise.find("paint_banner(").expect("raise 挂横幅");
        let reach = raise
            .find("bring_banner_into_reach(&doc)")
            .expect("panic 横幅挂出后没有滚回 / 关框");
        assert!(paint < reach, "先挂横幅，再滚回 / 关框");
        let gate = raise[..reach]
            .rfind("if kind == FatalKind::Panic {")
            .expect("只在 panic 时做（普通错误界面照常可用，同 TS 不动）");
        assert!(paint < gate);

        let reach_fn = fn_body(src, "fn bring_banner_into_reach(");
        assert!(
            reach_fn.contains(r#"get_element_by_id("content")"#)
                && reach_fn.contains("set_scroll_top(0)"),
            "#content 滚回顶部"
        );
        assert!(reach_fn.contains(r#""dialog[open]""#), "关掉所有打开着的框");
        assert!(
            reach_fn.contains(r#"js_bound(&dialog, "close", &[])"#)
                && reach_fn.contains("set_timeout_with_callback(&close)"),
            "关框交给 setTimeout + 纯 JS 绑定函数"
        );
        assert!(
            !reach_fn.contains(".close()"),
            "hook 里不同步 close()（同步派发焦点事件会重入 wasm）"
        );
        assert!(
            reach_fn.contains(r#""scrollTo""#),
            "关框还焦点后再滚回顶部一次"
        );
    }

    #[test]
    fn panic_message_reads_static_and_formatted_payloads() {
        let s: Box<dyn std::any::Any + Send> = Box::new("static msg");
        assert_eq!(panic_message(&*s), "static msg");
        let f: Box<dyn std::any::Any + Send> = Box::new(format!("idx {}", 3));
        assert_eq!(panic_message(&*f), "idx 3");
        let other: Box<dyn std::any::Any + Send> = Box::new(42_u8);
        assert_eq!(panic_message(&*other), "panic");
    }
}
