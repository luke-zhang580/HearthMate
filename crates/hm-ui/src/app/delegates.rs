//! 主窗的两个文档级委托（M-00「全局框架」）：
//!
//! 1. **自绘 tooltip** `#hm-tip`（TS `ui/tip.ts`，FINAL-SPEC v1.1 §6.10 / §8）：一处委托接管全部
//!    `[data-tip] / [data-tip-kv] / [data-tip-legend] / [data-tip-title]`，三种模板（文本 / 键值表 /
//!    图例列表），350 ms 延迟，贴锚点上方居中、越界翻到下方并夹进视口；hover 期间摘掉原生 `title`
//!    （移开装回）；`data-tip-overflow` 只在内容真被截断时出、`data-tip-when-iconic` 只在按钮文案被
//!    窄宽规则裁掉时出；滚动 / 失焦 / Esc 立即收起。回退开关 `hm.tip.legacy = "true"` 时不接管。
//!    **350 ms 计时**同 TS 存 `setTimeout` 原样的 id、收起时原样 `clearTimeout`，回调再过一道代次闸
//!    （[`TipArming`]）：收起 / 换锚点之后，先前挂上的计时不会再把 tip 显示出来（fix13-tip；计时句柄见 [`crate::timers`]）。
//!    卡牌行（w1-cards 的 `CardRow`）的 `data-tip` / `data-tip-kv` 就靠它显示。锚点按 `Element` 处理
//!    （同 TS `closest()` 的返回），**不限 HTML 元素**：CardRow 品质 / 关联 / 来源图标是 `<svg>`，
//!    早先 `dyn_into::<HtmlElement>()` 把它们整类拒掉、tip 全不显示（R9-X3）。
//!    **模态框**（`showModal()` 打开的 `dialog:modal`）开着时框外是 inert 的：TS 的委托收不到那里的指针 /
//!    焦点事件，开框前挂上的计时由开框时焦点移走的 `focusout` 收掉。这里不依赖那一下事件，直接按 inert
//!    口径判：框外锚点不挂、不出，开框前已挂上 / 已显示的随后收起（w-d2b D-5，见 [`behind_modal`]）。
//! 2. **下拉菜单收起**（TS `ui/disclosure.ts`，IR2-G-19）：`details.hero-more` / `details.decklib-more`
//!    在菜单外按下指针、焦点移出、Esc 时收起，Esc 且焦点在菜单里时回到它的 `<summary>`。
//!
//! 两者都挂在 document 上（捕获阶段），页面重建节点也不用重新绑定；安装一次，伴随页面整个生命周期。

use std::cell::{Cell, RefCell};

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::bridge;

const SHOW_DELAY_MS: u32 = 350;
const EDGE: f64 = 8.0;
/// 带任一属性的元素就是 tip 锚点（TS `tipTarget` 的选择器 `[data-tip], [data-tip-kv], [data-tip-legend],
/// [data-tip-title]`）；[`nearest_tip_anchor`] 按这张表判定。
pub const TIP_ATTRS: [&str; 4] = [
    "data-tip",
    "data-tip-kv",
    "data-tip-legend",
    "data-tip-title",
];
/// 受管的下拉菜单（新增同类菜单把选择器加在这里）
const DISCLOSURE_MENU_SELECTOR: &str = "details.hero-more, details.decklib-more";
const SVG_NS: &str = "http://www.w3.org/2000/svg";

/// 安全解析 `data-tip-kv` / `data-tip-legend`：坏 JSON 当没写；只收长度 ≥ 2 的数组项，取前两项转字符串。
pub fn tip_pairs(raw: Option<&str>) -> Vec<(String, String)> {
    let Some(raw) = raw.filter(|r| !r.is_empty()) else {
        return Vec::new();
    };
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let text = |v: &serde_json::Value| match v {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    items
        .iter()
        .filter_map(|item| match item {
            serde_json::Value::Array(pair) if pair.len() >= 2 => {
                Some((text(&pair[0]), text(&pair[1])))
            }
            _ => None,
        })
        .collect()
}

/// tip 落位（TS `place`）：锚点上方居中，左右夹进视口；上方放不下翻到下方，再夹进视口。
/// `anchor` = (left, top, width, height)，`tip` = (width, height)，`viewport` = (width, height)。
pub fn place_tip(
    anchor: (f64, f64, f64, f64),
    tip: (f64, f64),
    viewport: (f64, f64),
) -> (f64, f64) {
    let (a_left, a_top, a_w, a_h) = anchor;
    let (t_w, t_h) = tip;
    let (v_w, v_h) = viewport;
    let mut left = a_left + a_w / 2.0 - t_w / 2.0;
    left = left.min(v_w - t_w - EDGE).max(EDGE);
    let mut top = a_top - t_h - 8.0;
    if top < EDGE {
        top = a_top + a_h + 8.0;
    }
    top = top.min(v_h - t_h - EDGE).max(EDGE);
    (left.round(), top.round())
}

/// 「选中 tip 目标」的判定（TS `tipTarget` = `node.closest(选择器)`）：从事件目标起（含自身）沿父元素链
/// 找第一个带 [`TIP_ATTRS`] 任一属性的元素。**不按元素类型过滤**——SVG 图标与 HTML 元素一样是合法锚点
/// （R9-X3）。泛型只为能用假节点做原生单测；生产传 `web_sys::Element` 的 `parent_element` / `has_attribute`。
pub fn nearest_tip_anchor<N>(
    start: Option<N>,
    parent: impl Fn(&N) -> Option<N>,
    has_attr: impl Fn(&N, &str) -> bool,
) -> Option<N> {
    let mut cur = start;
    while let Some(node) = cur {
        if TIP_ATTRS.into_iter().any(|attr| has_attr(&node, attr)) {
            return Some(node);
        }
        cur = parent(&node);
    }
    None
}

/// 350 ms 计时的代次闸（TS `hideTip` 里 `clearTimeout(timer)` 的语义：收起 / 换锚点之后，先前挂上的计时**不再**
/// 出 tip）。TS 只靠清计时；这里计时回调先核对自己仍是在途的那一次再显示，清计时没生效时旧回调照样到点，
/// 也只会被这道闸挡掉（fix13-tip）。纯逻辑，原生单测覆盖。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TipArming {
    last: u64,
    pending: Option<u64>,
}

impl TipArming {
    pub const fn new() -> Self {
        Self {
            last: 0,
            pending: None,
        }
    }

    /// 挂一次新计时，返回它的代次；之前在途的那次随之作废。
    pub fn arm(&mut self) -> u64 {
        self.last = self.last.wrapping_add(1);
        self.pending = Some(self.last);
        self.last
    }

    /// 收起：在途的计时作废。
    pub fn cancel(&mut self) {
        self.pending = None;
    }

    /// 计时到点：是在途的那一次才放行（放行即消费，同一代次只出一次）。
    pub fn fire(&mut self, token: u64) -> bool {
        if self.pending != Some(token) {
            return false;
        }
        self.pending = None;
        true
    }
}

/* ───────────────────────── tooltip ───────────────────────── */

thread_local! {
    static ANCHOR: RefCell<Option<web_sys::Element>> = const { RefCell::new(None) };
    static STASHED_TITLE: RefCell<Option<String>> = const { RefCell::new(None) };
    /// 在途 350 ms 计时（存 `setTimeout` 原样的 id，不经 leptos 的 i32 句柄，见 [`crate::timers`]）
    static TIMER: Cell<Option<crate::timers::Timer>> = const { Cell::new(None) };
    static ARMING: Cell<TipArming> = const { Cell::new(TipArming::new()) };
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    /// 本窗口另登记的 tip 委托（[`set_tip_host`]；主窗不登记，走本模块）
    static TIP_HOST: Cell<Option<TipHost>> = const { Cell::new(None) };
}

/// 共用部件（`CardRow`）认锚点 / 改原生 `title` 所走的 tip 委托（fix14-prereq，合并报告 merge-r13-into-r14 风险点 5：
/// R13-X3 在悬浮层的同类）。[`is_tip_anchor`] / [`set_native_title`] 先看本窗口登记的这一份：主窗不登记、走本模块；悬浮层
/// `overlay::tip::install_tips` 登记自己那份——此前悬浮层里的 `CardRow` 读的是本模块的锚点（悬浮层里恒为空），悬停中提示
/// 变空时 R13-X3 的短路照样生效，暂存的旧 `title` 移开时被悬浮层 tip 装回。函数指针（同 `fatal::set_overlay_host`）：
/// 主窗包不链接悬浮层代码。
#[derive(Clone, Copy)]
pub(crate) struct TipHost {
    /// `el` 正是本窗口 hover 中的 tip 锚点
    pub(crate) is_anchor: fn(&web_sys::Element) -> bool,
    /// 反应式改原生 `title`（锚点上只改暂存值）
    pub(crate) set_title: fn(&web_sys::Element, Option<&str>),
}

/// 登记本窗口的 tip 委托（悬浮层 `install_tips` 调一次；主窗不调）。
pub(crate) fn set_tip_host(host: TipHost) {
    TIP_HOST.set(Some(host));
}

/// 代次闸的读改写（`Cell` 里存的是 `Copy` 值）。
fn with_arming<R>(f: impl FnOnce(&mut TipArming) -> R) -> R {
    ARMING.with(|cell| {
        let mut arming = cell.get();
        let out = f(&mut arming);
        cell.set(arming);
        out
    })
}

fn document() -> Option<web_sys::Document> {
    web_sys::window().and_then(|w| w.document())
}

fn tip_el() -> Option<web_sys::HtmlElement> {
    document()?
        .get_element_by_id("hm-tip")?
        .dyn_into::<web_sys::HtmlElement>()
        .ok()
}

fn legacy() -> bool {
    bridge::storage_get("hm.tip.legacy").as_deref() == Some("true")
}

fn is_same(a: &web_sys::Element, b: &web_sys::Element) -> bool {
    let b: &web_sys::Node = b.as_ref();
    a.is_same_node(Some(b))
}

pub fn hide_tip() {
    with_arming(TipArming::cancel);
    if let Some(timer) = TIMER.take() {
        timer.clear();
    }
    let anchor = ANCHOR.with_borrow_mut(Option::take);
    let stashed = STASHED_TITLE.with_borrow_mut(Option::take);
    if let (Some(anchor), Some(title)) = (anchor, stashed) {
        let _restored = anchor.set_attribute("title", &title);
    }
    if let Some(el) = tip_el() {
        let _removed = el.class_list().remove_1("show");
        el.set_hidden(true);
    }
}

fn new_el(doc: &web_sys::Document, tag: &str, class: &str) -> Option<web_sys::Element> {
    let el = doc.create_element(tag).ok()?;
    if !class.is_empty() {
        el.set_class_name(class);
    }
    Some(el)
}

fn small_icon(doc: &web_sys::Document, name: &str) -> Option<web_sys::Element> {
    let svg = doc.create_element_ns(Some(SVG_NS), "svg").ok()?;
    svg.set_attribute("class", "ic sm").ok()?;
    svg.set_attribute("aria-hidden", "true").ok()?;
    let use_el = doc.create_element_ns(Some(SVG_NS), "use").ok()?;
    use_el.set_attribute("href", &format!("#{name}")).ok()?;
    svg.append_child(&use_el).ok()?;
    Some(svg)
}

/// 按三模板渲染内容（TS `render`）；返回是否真的有东西可显示。
fn render_tip(el: &web_sys::HtmlElement, target: &web_sys::Element) -> bool {
    let Some(doc) = document() else {
        return false;
    };
    el.set_text_content(None);
    let title = target
        .get_attribute("data-tip-title")
        .filter(|t| !t.is_empty());
    if let Some(title) = &title {
        if let Some(h) = new_el(&doc, "div", "tip-title") {
            h.set_text_content(Some(title));
            let _appended = el.append_child(&h);
        }
    }
    let kv = tip_pairs(target.get_attribute("data-tip-kv").as_deref());
    if !kv.is_empty() {
        if let Some(tbl) = new_el(&doc, "div", "kv-tbl") {
            for (k, v) in &kv {
                for (cls, text) in [("key", k), ("val", v)] {
                    if let Some(span) = new_el(&doc, "span", cls) {
                        span.set_text_content(Some(text));
                        let _appended = tbl.append_child(&span);
                    }
                }
            }
            let _appended = el.append_child(&tbl);
        }
        return true;
    }
    let legend = tip_pairs(target.get_attribute("data-tip-legend").as_deref());
    if !legend.is_empty() {
        for (icon, text) in &legend {
            if let Some(row) = new_el(&doc, "div", "legend-row") {
                if let Some(svg) = small_icon(&doc, icon) {
                    let _appended = row.append_child(&svg);
                }
                if let Some(span) = new_el(&doc, "span", "") {
                    span.set_text_content(Some(text));
                    let _appended = row.append_child(&span);
                }
                let _appended = el.append_child(&row);
            }
        }
        return true;
    }
    if let Some(text) = target.get_attribute("data-tip").filter(|t| !t.is_empty()) {
        if let Some(p) = new_el(&doc, "div", "") {
            p.set_text_content(Some(&text));
            let _appended = el.append_child(&p);
        }
        return true;
    }
    title.is_some()
}

fn viewport() -> (f64, f64) {
    let Some(win) = web_sys::window() else {
        return (0.0, 0.0);
    };
    let w = win
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let h = win
        .inner_height()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    (w, h)
}

/// 贴着锚点定位（先临时显形量自身尺寸；left / top 走 CSSOM，CSP 安全）。
fn place(el: &web_sys::HtmlElement, target: &web_sys::Element) {
    let style = el.style();
    let _l = style.set_property("left", "0px");
    let _t = style.set_property("top", "0px");
    let _shown = el.class_list().add_1("show");
    let r = target.get_bounding_client_rect();
    let b = el.get_bounding_client_rect();
    let (left, top) = place_tip(
        (r.x(), r.y(), r.width(), r.height()),
        (b.width(), b.height()),
        viewport(),
    );
    let _l = style.set_property("left", &format!("{left}px"));
    let _t = style.set_property("top", &format!("{top}px"));
}

/// `data-tip-overflow`：内容没被截断时不出 tip（D2-28）。
fn hidden_unless_truncated(target: &web_sys::Element) -> bool {
    target.has_attribute("data-tip-overflow") && target.scroll_width() <= target.client_width()
}

/// `data-tip-when-iconic`：按钮文案（直接子 span）可见时不出 tip（IR2-E-11）。
fn hidden_while_label_shown(target: &web_sys::Element) -> bool {
    if !target.has_attribute("data-tip-when-iconic") {
        return false;
    }
    target
        .query_selector(":scope > span")
        .ok()
        .flatten()
        .is_some_and(|label| label.get_bounding_client_rect().width() > 1.0)
}

/// hover 期间摘掉原生 title（hide_tip 装回去）：自绘 tip 与系统气泡不能同时 / 替补出现。
fn stash_native_title(target: &web_sys::Element) {
    if let Some(native) = target.get_attribute("title") {
        STASHED_TITLE.with_borrow_mut(|s| *s = Some(native));
        let _removed = target.remove_attribute("title");
    }
}

/// `el` 正是 hover 中的 tip 锚点（350 ms 计时中或 tip 已显示）：它的原生 `title` 归委托管（已摘下暂存或即将摘下）。
/// 本窗口另登记了 tip 委托（悬浮层）时问它（[`TipHost`]）。
pub(crate) fn is_tip_anchor(el: &web_sys::Element) -> bool {
    if let Some(host) = TIP_HOST.get() {
        return (host.is_anchor)(el);
    }
    ANCHOR.with_borrow(|a| a.as_ref().is_some_and(|a| is_same(a, el)))
}

/// 反应式改原生 `title` 的入口（NEW-hmui-b1-15，卡牌行等「行数据会变」的锚点用）：元素正是 hover 中的 tip 锚点时
/// 只改暂存值、属性保持摘掉——自绘 tip 期间不冒系统气泡，移开时 [`hide_tip`] 装回的是新值而不是 hover 前的旧值；
/// 其余照常写 / 删属性。本窗口另登记了 tip 委托（悬浮层）时交给它（[`TipHost`]）。
pub(crate) fn set_native_title(el: &web_sys::Element, title: Option<&str>) {
    if let Some(host) = TIP_HOST.get() {
        (host.set_title)(el, title);
        return;
    }
    if is_tip_anchor(el) {
        STASHED_TITLE.with_borrow_mut(|s| *s = title.map(str::to_owned));
        let _removed = el.remove_attribute("title");
        return;
    }
    let _written = match title {
        Some(t) => el.set_attribute("title", t),
        None => el.remove_attribute("title"),
    };
}

fn show_for(target: &web_sys::Element) {
    // 350 ms 计时期间开了模态框（点版本号开「关于」即此）：锚点已在 inert 区，收起而不是出 tip（D-5）
    if behind_modal(target) {
        hide_tip();
        return;
    }
    let Some(el) = tip_el() else {
        return;
    };
    if hidden_unless_truncated(target) || hidden_while_label_shown(target) {
        stash_native_title(target);
        return;
    }
    el.set_hidden(false);
    if !render_tip(&el, target) {
        el.set_hidden(true);
        return;
    }
    place(&el, target);
    stash_native_title(target);
}

/// 事件目标 → tip 锚点。只要求是 `Element`（TS `node instanceof Element`），锚点本身也按 `Element` 返回。
fn tip_target(node: Option<web_sys::EventTarget>) -> Option<web_sys::Element> {
    let el = node?.dyn_into::<web_sys::Element>().ok()?;
    nearest_tip_anchor(
        Some(el),
        |e: &web_sys::Element| e.parent_element(),
        |e: &web_sys::Element, attr: &str| e.has_attribute(attr),
    )
}

/// 当前打开的模态对话框（`showModal()` 打开的那个；`show()` / `open` 属性开的非模态框不算，同 inert 口径）。
fn open_modal() -> Option<web_sys::Element> {
    document()?.query_selector("dialog:modal").ok().flatten()
}

fn inside(root: &web_sys::Element, el: &web_sys::Element) -> bool {
    let node: &web_sys::Node = el.as_ref();
    root.contains(Some(node))
}

/// 锚点在打开着的模态框外（= inert：TS 的委托收不到它的指针 / 焦点事件，tip 不会挂上也不会留着）。
fn behind_modal(target: &web_sys::Element) -> bool {
    open_modal().is_some_and(|modal| !inside(&modal, target))
}

fn on_over(ev: web_sys::Event) {
    let target = tip_target(ev.target());
    // 只在有锚点可判时查模态框（mouseover 很密，没锚点也没目标的事件不走 querySelector）
    if target.is_some() || ANCHOR.with_borrow(Option::is_some) {
        if let Some(modal) = open_modal() {
            // 开框时焦点移进框里（focusin）：框外的旧锚点（开框前悬停 / 聚焦挂上的计时或已显示的 tip）收起
            if ANCHOR.with_borrow(|a| a.as_ref().is_some_and(|a| !inside(&modal, a))) {
                hide_tip();
            }
            // 框外目标是 inert 的，不挂 tip
            if target.as_ref().is_some_and(|t| !inside(&modal, t)) {
                return;
            }
        }
    }
    let Some(target) = target else {
        return;
    };
    let same = ANCHOR.with_borrow(|a| a.as_ref().is_some_and(|a| is_same(a, &target)));
    if same {
        return;
    }
    hide_tip();
    ANCHOR.with_borrow_mut(|a| *a = Some(target.clone()));
    let token = with_arming(TipArming::arm);
    let armed = crate::timers::timeout(
        move || {
            // 已收起 / 已换锚点的旧计时：什么都不做（不碰新计时的 id，也不出 tip）
            if !with_arming(|a| a.fire(token)) {
                return;
            }
            TIMER.set(None);
            show_for(&target);
        },
        std::time::Duration::from_millis(u64::from(SHOW_DELAY_MS)),
    );
    match armed {
        Ok(timer) => TIMER.set(Some(timer)),
        Err(err) => leptos::logging::warn!("[hm-ui] tip 计时失败：{err:?}"),
    }
}

fn on_out(ev: web_sys::Event) {
    // mouseout / focusout 的 relatedTarget 仍在锚点里：不算离开
    let ev_js: &JsValue = ev.as_ref();
    let related = js_sys::Reflect::get(ev_js, &JsValue::from_str("relatedTarget"))
        .ok()
        .and_then(|r| r.dyn_into::<web_sys::Node>().ok());
    if let Some(related) = related {
        let inside = ANCHOR.with_borrow(|a| a.as_ref().is_some_and(|a| a.contains(Some(&related))));
        if inside {
            return;
        }
    }
    hide_tip();
}

/* ───────────────────────── 下拉菜单 ───────────────────────── */

/// 当前展开的受管菜单（`querySelectorAll` 要 web-sys 的 NodeList 特性，这里逐个 `:open` 取）。
fn open_menus() -> Vec<web_sys::Element> {
    let Some(doc) = document() else {
        return Vec::new();
    };
    // 同时展开的受管菜单最多一两个；每次取「第一个未处理的展开菜单」，收起后再取下一个
    let mut out = Vec::new();
    for selector in DISCLOSURE_MENU_SELECTOR.split(',') {
        let open = format!("{}[open]", selector.trim());
        if let Ok(Some(menu)) = doc.query_selector(&open) {
            out.push(menu);
        }
    }
    out
}

fn close_menus_outside(target: Option<web_sys::EventTarget>) {
    let target = target.and_then(|t| t.dyn_into::<web_sys::Node>().ok());
    for menu in open_menus() {
        if target.as_ref().is_some_and(|t| menu.contains(Some(t))) {
            continue;
        }
        let _closed = menu.remove_attribute("open");
    }
}

fn on_menu_keydown(ev: web_sys::Event) {
    let ev_js: &JsValue = ev.as_ref();
    let key = js_sys::Reflect::get(ev_js, &JsValue::from_str("key"))
        .ok()
        .and_then(|k| k.as_string());
    if key.as_deref() != Some("Escape") {
        return;
    }
    hide_tip();
    let menus = open_menus();
    if menus.is_empty() {
        return;
    }
    let doc = document();
    let active = doc.as_ref().and_then(web_sys::Document::active_element);
    let body = doc.as_ref().and_then(web_sys::Document::body);
    for menu in menus {
        let focus_inside = active.as_ref().is_some_and(|a| {
            let a: &web_sys::Node = a.as_ref();
            menu.contains(Some(a))
        });
        let on_body = match (&active, &body) {
            (None, _) => true,
            (Some(a), Some(b)) => {
                let b: &web_sys::Node = b.as_ref();
                a.is_same_node(Some(b))
            }
            (Some(_), None) => false,
        };
        let _closed = menu.remove_attribute("open");
        if focus_inside || on_body {
            let summary = menu
                .query_selector(":scope > summary")
                .ok()
                .flatten()
                .and_then(|s| s.dyn_into::<web_sys::HtmlElement>().ok());
            if let Some(summary) = summary {
                let _focused = summary.focus();
            }
        }
    }
}

/* ───────────────────────── 安装 ───────────────────────── */

fn add_listener(
    target: &web_sys::EventTarget,
    event: &str,
    capture: bool,
    handler: fn(web_sys::Event),
) {
    let cb = Closure::<dyn FnMut(JsValue)>::new(move |ev: JsValue| {
        handler(ev.unchecked_into::<web_sys::Event>());
    });
    let res = target.add_event_listener_with_callback_and_bool(
        event,
        cb.as_ref().unchecked_ref(),
        capture,
    );
    match res {
        // 委托伴随页面整个生命周期，回调交给 JS GC
        Ok(()) => cb.forget(),
        Err(err) => leptos::logging::warn!("[hm-ui] 绑定 {event} 失败：{err:?}"),
    }
}

/// 装 tooltip 与下拉菜单两处文档级委托（幂等：重复调用只绑一次）。
pub fn install() {
    if INSTALLED.replace(true) {
        return;
    }
    let (Some(win), Some(doc)) = (web_sys::window(), document()) else {
        return;
    };
    let doc_target: &web_sys::EventTarget = doc.as_ref();
    let win_target: &web_sys::EventTarget = win.as_ref();
    // 下拉菜单：指针按在菜单外 / 焦点移出 → 收起；Esc → 收起（Esc 同时收 tip）
    add_listener(doc_target, "pointerdown", true, |ev| {
        close_menus_outside(ev.target())
    });
    add_listener(doc_target, "focusin", false, |ev| {
        close_menus_outside(ev.target())
    });
    add_listener(doc_target, "keydown", false, on_menu_keydown);
    if legacy() {
        return;
    }
    add_listener(doc_target, "mouseover", true, on_over);
    add_listener(doc_target, "mouseout", true, on_out);
    add_listener(doc_target, "focusin", true, on_over);
    add_listener(doc_target, "focusout", true, on_out);
    add_listener(doc_target, "scroll", true, |_| hide_tip());
    add_listener(win_target, "blur", false, |_| hide_tip());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tip_pairs_accepts_pairs_and_ignores_garbage() {
        assert_eq!(
            tip_pairs(Some(r#"[["生命","24"],["护甲",0],["x"]]"#)),
            vec![
                ("生命".to_owned(), "24".to_owned()),
                ("护甲".to_owned(), "0".to_owned())
            ]
        );
        assert!(tip_pairs(Some("not json")).is_empty());
        assert!(tip_pairs(Some(r#"{"a":1}"#)).is_empty());
        assert!(tip_pairs(Some("")).is_empty());
        assert!(tip_pairs(None).is_empty());
    }

    /// 假节点：祖先链上的一个元素（标签名只作断言用，判定不看它）与它的属性表。
    struct FakeEl {
        tag: &'static str,
        attrs: Vec<&'static str>,
        parent: Option<usize>,
    }

    fn fake(tag: &'static str, attrs: &[&'static str], parent: Option<usize>) -> FakeEl {
        FakeEl {
            tag,
            attrs: attrs.to_vec(),
            parent,
        }
    }

    fn pick(chain: &[FakeEl], start: Option<usize>) -> Option<&'static str> {
        nearest_tip_anchor(
            start,
            |&i: &usize| chain[i].parent,
            |&i: &usize, attr: &str| chain[i].attrs.contains(&attr),
        )
        .map(|i| chain[i].tag)
    }

    /// R9-X3：CardRow 的品质 / 关联 / 来源图标是 `<svg data-tip>`（指针落在 `<use>` 上，事件目标是它），
    /// 必须被选成锚点，不能因为不是 HTML 元素被拒掉、或退回到外层行的 `data-tip-kv`。
    #[test]
    fn svg_icon_with_data_tip_is_a_tip_anchor() {
        // 0 = <div class="deck-row" data-tip-kv>，1 = <div class="marks">，2 = <svg data-tip>，3 = <use>
        let chain = [
            fake(
                "div.deck-row",
                &["data-tip-kv", "data-tip-title", "title"],
                None,
            ),
            fake("div.marks", &[], Some(0)),
            fake("svg.ic", &["data-tip", "title", "aria-hidden"], Some(1)),
            fake("use", &["href"], Some(2)),
        ];
        assert_eq!(pick(&chain, Some(3)), Some("svg.ic"), "从 <use> 找到 <svg>");
        assert_eq!(pick(&chain, Some(2)), Some("svg.ic"), "命中自身");
        assert_eq!(
            pick(&chain, Some(1)),
            Some("div.deck-row"),
            "图标外落到行级 tip"
        );
    }

    #[test]
    fn tip_anchor_accepts_each_tip_attribute_and_nothing_else() {
        for attr in TIP_ATTRS {
            let chain = [fake("span", &[attr], None)];
            assert_eq!(pick(&chain, Some(0)), Some("span"), "{attr}");
        }
        // 只有原生 title / aria-label 的不算锚点（TS 选择器同）
        let chain = [
            fake("body", &[], None),
            fake("button", &["title", "aria-label"], Some(0)),
        ];
        assert_eq!(pick(&chain, Some(1)), None);
        assert_eq!(pick(&chain, None), None, "事件目标不是 Element");
    }

    /// 锚点类型锁：事件目标与锚点都按 `Element` 处理（改回 `HtmlElement` 会在这里编不过）。
    #[test]
    fn tip_target_is_typed_on_element() {
        let _typed: fn(Option<web_sys::EventTarget>) -> Option<web_sys::Element> = tip_target;
    }

    /// fix13-tip：收起（hide_tip）之后到点的旧计时不放行；换锚点后旧计时作废、新计时放行且只放行一次。
    #[test]
    fn tip_arming_drops_cancelled_and_superseded_timers() {
        let mut a = TipArming::new();
        // 悬停 ⋯ → 350 ms 内点到菜单外（mouseout / focusout → hide_tip）→ 旧计时到点
        let t1 = a.arm();
        a.cancel();
        assert!(!a.fire(t1), "收起后旧计时不得再出 tip");
        // 悬停 A → 移到 B：A 的计时作废，B 的放行一次
        let ta = a.arm();
        let tb = a.arm();
        assert!(!a.fire(ta), "换锚点后旧计时作废");
        assert!(a.fire(tb), "当前计时放行");
        assert!(!a.fire(tb), "同一代次只放行一次");
        // 旧计时晚到不影响随后挂上的新计时
        let tc = a.arm();
        assert!(!a.fire(tb));
        assert!(a.fire(tc));
    }

    /// 源码锁（fix13-tip；r14-timers 起计时句柄走共用的 [`crate::timers`]）：tip 计时不经 leptos 的 i32 计时句柄
    /// （截断后 `clearTimeout` 清不到），原样存 `setTimeout` 的 id、收起时原样清，回调先过代次闸。只看非注释行。
    /// R13-X10（int/r13 49ef34b1）的「闭包须 `into_js_value`、不得 `once_into_js`」随实现搬到 `timers.rs`，两份都扫。
    #[test]
    fn tip_timer_keeps_raw_js_id_and_checks_generation() {
        let production = |src: &'static str| -> String {
            src.split("#[cfg(test)]")
                .next()
                .unwrap_or_default()
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let code = production(include_str!("delegates.rs"));
        let timers = production(include_str!("../timers.rs"));
        // R13-X10：once_into_js 只在被调用时释放，取消的计时会泄漏闭包与锚点元素
        for banned in ["set_timeout_with_handle", "TimeoutHandle", "once_into_js"] {
            assert!(!code.contains(banned), "tip 计时不得用 {banned}");
            assert!(!timers.contains(banned), "timers.rs 不得用 {banned}");
        }
        // tip 计时的回调闭包在 timers.rs 里建（`crate::timers::timeout`）：须 into_js_value（GC 可回收）
        for needed in ["Closure::<dyn FnMut()>::new(", "into_js_value()"] {
            assert!(
                timers.contains(needed),
                "tip 计时闭包须 {needed}（GC 可回收，R13-X10）"
            );
        }
        for needed in [
            "static TIMER: Cell<Option<crate::timers::Timer>>",
            "crate::timers::timeout(",
            "timer.clear()",
            "with_arming(TipArming::cancel)",
            "with_arming(|a| a.fire(token))",
        ] {
            assert!(code.contains(needed), "缺 {needed}");
        }
    }

    #[test]
    fn tip_sits_above_anchor_centered() {
        // 锚点 (100,200) 40×20，tip 60×30，视口 1000×800
        assert_eq!(
            place_tip((100.0, 200.0, 40.0, 20.0), (60.0, 30.0), (1000.0, 800.0)),
            (90.0, 162.0)
        );
    }

    #[test]
    fn tip_flips_below_when_no_room_above() {
        assert_eq!(
            place_tip((100.0, 10.0, 40.0, 20.0), (60.0, 30.0), (1000.0, 800.0)),
            (90.0, 38.0)
        );
    }

    #[test]
    fn tip_is_clamped_into_viewport() {
        // 贴右缘：left 夹到 1000 − 60 − 8
        let (left, _) = place_tip((990.0, 400.0, 10.0, 10.0), (60.0, 30.0), (1000.0, 800.0));
        assert_eq!(left, 932.0);
        // 贴左缘：left 夹到 8
        let (left, _) = place_tip((0.0, 400.0, 4.0, 10.0), (60.0, 30.0), (1000.0, 800.0));
        assert_eq!(left, 8.0);
        // 翻到下方仍越过底边：top 夹到 800 − 30 − 8
        let (_, top) = place_tip((100.0, 5.0, 40.0, 790.0), (60.0, 30.0), (1000.0, 800.0));
        assert_eq!(top, 762.0);
    }
}
