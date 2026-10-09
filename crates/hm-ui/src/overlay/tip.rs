//! 悬浮层自绘 tooltip `#hm-tip`（TS `ui/tip.ts`，悬浮层 `overlay.ts` 的 `installTips` / `hideTip` 与
//! `overlayFrame.ts` 的 `showTipAtPoint` 引用的就是它；FINAL-SPEC v1.1 §6.10 / §8）。
//!
//! 一处文档级委托接管 `[data-tip] / [data-tip-kv] / [data-tip-legend] / [data-tip-title]` 三种模板
//! （文本 / 键值表 / 图例列表）：350 ms 延迟、贴锚点上方居中、越界翻到下方并夹进视口；hover 期间摘掉原生
//! `title`（移开装回）；`data-tip-overflow` 只在内容真被截断时出、`data-tip-when-iconic` 只在按钮文案被裁掉
//! 时出；滚动 / 失焦 / Esc 立即收起。回退开关 `hm.tip.legacy = "true"` 时不接管。
//!
//! 与主窗 `app/delegates.rs` 的同名逻辑口径相同（那份是主窗包的、在 A 组领地，模块私有，这里够不着），
//! 差异两条：
//! - 悬浮层没有模态框，不做 `dialog:modal` 的 inert 判定；
//! - 移开时装回的原生 `title` 只在锚点**此刻没有** `title` 时才写：Rust 版的行是原位 patch 的（TS 每帧整建、
//!   旧锚点早已脱离文档），hover 期间行数据变了、`CardRow` 已经写上新 `title` 时不能拿 hover 前的旧值盖回去；
//! - 同一原因，出 tip 后用一只 MutationObserver 盯住**当前锚点**的 `title` / `data-tip*`（审计 C-46）：面板悬停中原位
//!   改写提示时，新 `title` 收进暂存、已显示的 tip 按新属性重绘（[`on_anchor_mutations`]），面板不必逐处知会。
//!
//! 共用部件（`CardRow`）认锚点、改原生 `title` 走的是 `crate::app::is_tip_anchor` / `set_native_title`：[`install_tips`]
//! 经 `crate::app::set_tip_host` 把本模块的锚点与 [`set_native_title`] 登记过去（fix14-prereq，合并报告 merge-r13-into-r14
//! 风险点 5）。此前悬浮层里的 `CardRow` 读的是主窗委托的锚点（悬浮层里恒为空）：悬停中行提示变空时 R13-X3 的「DOM 现值相同
//! 不写」短路照样生效（现值已被摘成 `None`），暂存的旧 `title` 移开时被 [`hide_tip`] 装回；悬停中改成新值时则直接写上属性，
//! 系统气泡与自绘 tip 同时出现。
//!
//! 锁定穿透下 webview 收不到 mouseover，按住 Alt 时 w4-frame 在 mousemove 上调 [`show_tip_at_point`]
//! 按坐标立即唤出（不等 350 ms）。
//!
//! 计数徽章的文字浮窗（TS `showTextPop` / `hideTextPop`）不走 `#hm-tip`，走 `#card-pop` 的文字模式——
//! `#card-pop` 只由 w4-zoom 一家管（编排者裁定），这里的 [`show_text_pop`] / [`hide_text_pop`] 只是转调。

use std::cell::{Cell, RefCell};
use std::time::Duration;

use leptos::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::bridge;

/// 悬停出 tip 的延迟（TS `SHOW_DELAY_MS`）。
const SHOW_DELAY_MS: u64 = 350;
/// 视口边距（TS `EDGE`）。
const EDGE: f64 = 8.0;
/// 锚点选择器（TS `tipTarget` 的 `closest(…)`）。
const TIP_SELECTOR: &str = "[data-tip], [data-tip-kv], [data-tip-legend], [data-tip-title]";
const SVG_NS: &str = "http://www.w3.org/2000/svg";

/* ───────────────────────── 纯函数（原生单测） ───────────────────────── */

/// 安全解析 `data-tip-kv` / `data-tip-legend`（TS `pairs`）：坏 JSON 当没写；只收长度 ≥ 2 的数组项，取前两项转字符串。
fn tip_pairs(raw: Option<&str>) -> Vec<(String, String)> {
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
/// 结果已取整（TS `Math.round`；夹过之后恒 ≥ [`EDGE`]，正数上 `f64::round` 与它同值）。
fn place_tip(anchor: (f64, f64, f64, f64), tip: (f64, f64), viewport: (f64, f64)) -> (f64, f64) {
    let (a_left, a_top, a_w, a_h) = anchor;
    let (t_w, t_h) = tip;
    let (v_w, v_h) = viewport;
    let left = (a_left + a_w / 2.0 - t_w / 2.0)
        .min(v_w - t_w - EDGE)
        .max(EDGE);
    let mut top = a_top - t_h - 8.0;
    if top < EDGE {
        top = a_top + a_h + 8.0;
    }
    let top = top.min(v_h - t_h - EDGE).max(EDGE);
    (left.round(), top.round())
}

/// 已取整的像素值 → `"<n>px"`（整数格式化，不链接 Rust 浮点 `Display`，体积规约 W-7）。
fn int_px(v: f64) -> String {
    // 取整后的有限值；越界 / NaN 时 `as` 饱和成 0 或边界值，与 CSSOM 拒收非法值的结果一样无害
    format!("{}px", v as i64)
}

/* ───────────────────────── 会话状态 ───────────────────────── */

thread_local! {
    /// 当前锚点（悬停 / 聚焦中、计时中或已显示）
    static ANCHOR: RefCell<Option<web_sys::Element>> = const { RefCell::new(None) };
    /// hover 期间摘下的原生 `title`
    static STASHED_TITLE: RefCell<Option<String>> = const { RefCell::new(None) };
    /// 350 ms 出 tip 的计时
    static TIMER: Cell<Option<crate::timers::Timer>> = const { Cell::new(None) };
    /// 委托已装（[`install_tips`] 幂等）
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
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

/// 回退开关（TS `legacy`）：`hm.tip.legacy = "true"` 时完全不接管，退回原生 `title`。
fn legacy() -> bool {
    bridge::storage_get("hm.tip.legacy").as_deref() == Some("true")
}

fn is_same(a: &web_sys::Element, b: &web_sys::Element) -> bool {
    let b: &web_sys::Node = b.as_ref();
    a.is_same_node(Some(b))
}

fn is_anchor(el: &web_sys::Element) -> bool {
    ANCHOR.with_borrow(|a| a.as_ref().is_some_and(|a| is_same(a, el)))
}

/// 收起 tip（TS `hideTip`）：断开锚点观察、清计时、装回原生 `title`、`#hm-tip` 去 `.show` 并 `hidden`。
/// 锁定翻转 / 点锁定角标 / Alt 窥视退出 / 收起浮层时由别的模块调用。
pub(crate) fn hide_tip() {
    unwatch_anchor();
    if let Some(handle) = TIMER.take() {
        handle.clear();
    }
    let anchor = ANCHOR.with_borrow_mut(Option::take);
    let stashed = STASHED_TITLE.with_borrow_mut(Option::take);
    if let (Some(anchor), Some(title)) = (anchor, stashed) {
        // 原位 patch 的锚点在 hover 期间可能已被写上新 title：那份才是当前的，不拿旧值盖回去（见模块头）
        if !anchor.has_attribute("title") {
            let _restored = anchor.set_attribute("title", &title);
        }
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

/// tip 里的小图标（TS `svgIcon(name, 'ic sm')`）。
fn small_icon(doc: &web_sys::Document, name: &str) -> Option<web_sys::Element> {
    let svg = doc.create_element_ns(Some(SVG_NS), "svg").ok()?;
    svg.set_attribute("class", "ic sm").ok()?;
    svg.set_attribute("aria-hidden", "true").ok()?;
    let use_el = doc.create_element_ns(Some(SVG_NS), "use").ok()?;
    use_el.set_attribute("href", &format!("#{name}")).ok()?;
    svg.append_child(&use_el).ok()?;
    Some(svg)
}

fn append_text(
    doc: &web_sys::Document,
    parent: &web_sys::Element,
    tag: &str,
    class: &str,
    text: &str,
) {
    if let Some(node) = new_el(doc, tag, class) {
        node.set_text_content(Some(text));
        let _appended = parent.append_child(&node);
    }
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
        append_text(&doc, el, "div", "tip-title", title);
    }
    let kv = tip_pairs(target.get_attribute("data-tip-kv").as_deref());
    if !kv.is_empty() {
        if let Some(tbl) = new_el(&doc, "div", "kv-tbl") {
            for (k, v) in &kv {
                append_text(&doc, &tbl, "span", "key", k);
                append_text(&doc, &tbl, "span", "val", v);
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
                append_text(&doc, &row, "span", "", text);
                let _appended = el.append_child(&row);
            }
        }
        return true;
    }
    if let Some(text) = target.get_attribute("data-tip").filter(|t| !t.is_empty()) {
        append_text(&doc, el, "div", "", &text);
        return true;
    }
    title.is_some()
}

fn viewport() -> (f64, f64) {
    let Some(win) = web_sys::window() else {
        return (0.0, 0.0);
    };
    let read = |v: Result<JsValue, JsValue>| v.ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
    (read(win.inner_width()), read(win.inner_height()))
}

/// 贴着锚点定位（TS `place`：先临时显形量自身尺寸；left / top 走 CSSOM，CSP 安全）。
fn place(el: &web_sys::HtmlElement, target: &web_sys::Element) {
    let r = target.get_bounding_client_rect();
    let style = el.style();
    let _l = style.set_property("left", "0px");
    let _t = style.set_property("top", "0px");
    let _shown = el.class_list().add_1("show");
    let b = el.get_bounding_client_rect();
    let (left, top) = place_tip(
        (r.x(), r.y(), r.width(), r.height()),
        (b.width(), b.height()),
        viewport(),
    );
    let _l = style.set_property("left", &int_px(left));
    let _t = style.set_property("top", &int_px(top));
}

/// `data-tip-overflow`：内容没被截断时不出 tip（TS `hiddenUnlessTruncated`，D2-28）。
fn hidden_unless_truncated(target: &web_sys::Element) -> bool {
    target.has_attribute("data-tip-overflow") && target.scroll_width() <= target.client_width()
}

/// `data-tip-when-iconic`：按钮文案（直接子 span）可见时不出 tip（TS `hiddenWhileLabelShown`，IR2-E-11）。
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

/// hover 期间摘掉原生 title（TS `stashNativeTitle`；[`hide_tip`] 装回去）。
fn stash_native_title(target: &web_sys::Element) {
    if let Some(native) = target.get_attribute("title") {
        STASHED_TITLE.with_borrow_mut(|s| *s = Some(native));
        let _removed = target.remove_attribute("title");
    }
}

/// 共用部件改原生 `title` 的入口：主窗 `app::delegates::set_native_title` 的悬浮层版，[`install_tips`] 经
/// `crate::app::set_tip_host` 登记（见模块头）。元素正是当前锚点（计时中或 tip 已显示）时新值只进暂存、属性保持摘掉——
/// 不叠系统气泡；提示变空即清空暂存，移开时 [`hide_tip`] 不再装回 hover 前的旧值。其余照常写 / 删属性。
fn set_native_title(el: &web_sys::Element, title: Option<&str>) {
    if is_anchor(el) {
        STASHED_TITLE.with_borrow_mut(|s| *s = title.map(str::to_owned));
        let _removed = el.remove_attribute("title");
        return;
    }
    let _written = match title {
        Some(t) => el.set_attribute("title", t),
        None => el.remove_attribute("title"),
    };
}

/// TS `showFor`。
fn show_for(target: &web_sys::Element) {
    let Some(el) = tip_el() else {
        return;
    };
    if hidden_unless_truncated(target) || hidden_while_label_shown(target) {
        // 不出自绘 tip，也不让原生 title 在 ~1 s 后顶上来当替补
        stash_native_title(target);
        watch_anchor(target);
        return;
    }
    el.set_hidden(false);
    if !render_tip(&el, target) {
        el.set_hidden(true);
        return;
    }
    place(&el, target);
    stash_native_title(target);
    watch_anchor(target);
}

/// 事件目标 → tip 锚点（TS `tipTarget`：`node instanceof Element` 才找，`closest` 含自身）。
/// 锚点按 `Element` 处理，SVG 图标与 HTML 元素一样是合法锚点（主窗 R9-X3 的教训）。
fn tip_target(node: Option<web_sys::EventTarget>) -> Option<web_sys::Element> {
    let el = node?.dyn_into::<web_sys::Element>().ok()?;
    el.closest(TIP_SELECTOR).ok().flatten()
}

/// TS `onOver`（mouseover / focusin，捕获阶段）。
fn on_over(ev: web_sys::Event) {
    let Some(target) = tip_target(ev.target()) else {
        return;
    };
    if is_anchor(&target) {
        return;
    }
    hide_tip();
    ANCHOR.with_borrow_mut(|a| *a = Some(target.clone()));
    let armed = crate::timers::timeout(
        move || {
            TIMER.set(None);
            show_for(&target);
        },
        Duration::from_millis(SHOW_DELAY_MS),
    );
    match armed {
        Ok(handle) => TIMER.set(Some(handle)),
        Err(err) => leptos::logging::warn!("[hm-ui] overlay tip 计时失败：{err:?}"),
    }
}

/// TS `onOut`（mouseout / focusout，捕获阶段）：`relatedTarget` 仍在锚点里不算离开。
fn on_out(ev: web_sys::Event) {
    // MouseEvent / FocusEvent 都有 relatedTarget：经 Reflect 取，两种事件一份处理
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

/// Esc 收起（TS `installTips` 里的 keydown）。
fn on_keydown(ev: web_sys::Event) {
    let is_escape = ev
        .dyn_ref::<web_sys::KeyboardEvent>()
        .is_some_and(|k| k.key() == "Escape");
    if is_escape {
        hide_tip();
    }
}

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
        // 委托伴随窗口整个生命周期，回调交给 JS GC
        Ok(()) => cb.forget(),
        Err(err) => leptos::logging::warn!("[hm-ui] overlay 绑定 {event} 失败：{err:?}"),
    }
}

/// 装全局 tooltip 委托（TS `installTips`）。幂等：重复调用只绑一次；回退开关开着时不接管。
/// 焦点也触发（键盘用户拿得到同一份说明），滚动 / 失焦 / Esc 立即收起。
pub(crate) fn install_tips() {
    if INSTALLED.get() || legacy() {
        return;
    }
    let (Some(win), Some(doc)) = (web_sys::window(), document()) else {
        return;
    };
    INSTALLED.set(true);
    // 共用部件（CardRow）认锚点 / 改原生 title 走本窗口这份（回退开关开着时不登记：原生 title 照常直写）
    crate::app::set_tip_host(crate::app::TipHost {
        is_anchor,
        set_title: set_native_title,
    });
    let doc_target: &web_sys::EventTarget = doc.as_ref();
    let win_target: &web_sys::EventTarget = win.as_ref();
    add_listener(doc_target, "mouseover", true, on_over);
    add_listener(doc_target, "mouseout", true, on_out);
    add_listener(doc_target, "focusin", true, on_over);
    add_listener(doc_target, "focusout", true, on_out);
    add_listener(doc_target, "scroll", true, |_| hide_tip());
    add_listener(win_target, "blur", false, |_| hide_tip());
    add_listener(doc_target, "keydown", false, on_keydown);
}

/// 按坐标命中并**立即**显示（TS `showTipAtPoint`，无 350 ms 延迟）：锁定穿透时 webview 收不到 mouseover，
/// w4-frame 在 mousemove 上判「按住了 Alt」再调这里。返回命中并显示；未命中顺手收起当前 tip。
pub(crate) fn show_tip_at_point(x: f64, y: f64) -> bool {
    if legacy() {
        return false;
    }
    let hit = document().and_then(|d| d.element_from_point(x as f32, y as f32));
    let Some(target) = tip_target(hit.map(Into::into)) else {
        hide_tip();
        return false;
    };
    if is_anchor(&target) {
        return true;
    }
    hide_tip();
    ANCHOR.with_borrow_mut(|a| *a = Some(target.clone()));
    show_for(&target);
    true
}

/* ───────────────────────── 锚点属性原位改写（审计 C-46，r15 收口） ───────────────────────── */

/// 盯住的锚点属性：原生 `title` + [`render_tip`] 读的四种模板属性（[`TIP_SELECTOR`]）。
const WATCHED_ATTRS: [&str; 5] = [
    "title",
    "data-tip",
    "data-tip-kv",
    "data-tip-title",
    "data-tip-legend",
];

thread_local! {
    /// 当前锚点的属性观察器：懒建一只、整页复用；[`show_for`] 换锚点时重挂，[`hide_tip`] 断开
    static ANCHOR_OBSERVER: RefCell<Option<web_sys::MutationObserver>> = const { RefCell::new(None) };
}

/// 锚点被改写后暂存的原生 `title` 怎么变（纯函数）。`retitled` = 这批记录里有 `title`；`current` = 节点上此刻的
/// `title`；`still_tip` = 节点还挂着任一种提示属性。返回 `None` = 暂存不动，`Some(v)` = 暂存换成 `v`。
/// - 有 `title` 记录：hover 期间 `title` 恒被摘着，面板写回 = 新增属性、必有记录，节点上的值就是面板的新值；
/// - 没有 `title` 记录、提示属性也全没了：面板把这条提示清空了。悬浮层各处 `title` 与提示属性同出一份值，
///   它的 `title` 也已清掉——摘一个本就不在的属性不产生记录，只能这样推断（否则移开时会装回陈旧的 `title`）；
/// - 其余：`title` 没变。
fn restash(retitled: bool, current: Option<String>, still_tip: bool) -> Option<Option<String>> {
    if retitled {
        Some(current)
    } else if still_tip {
        None
    } else {
        Some(None)
    }
}

/// 懒建观察器（没有 MutationObserver 的宿主返回 `None`：悬停中改写的提示退化为等下次悬停才换）。
fn anchor_observer() -> Option<web_sys::MutationObserver> {
    if let Some(observer) = ANCHOR_OBSERVER.with_borrow(Clone::clone) {
        return Some(observer);
    }
    let cb = Closure::<dyn FnMut(JsValue)>::new(move |records: JsValue| {
        on_anchor_mutations(&records);
    });
    let observer = web_sys::MutationObserver::new(cb.as_ref().unchecked_ref()).ok()?;
    // 观察器与回调与页面同寿
    cb.forget();
    ANCHOR_OBSERVER.with_borrow_mut(|o| *o = Some(observer.clone()));
    Some(observer)
}

/// 盯住当前锚点的提示属性（[`show_for`] 摘完原生 `title` 之后调；在那之前的改写 `show_for` 已按当下属性读过）。
fn watch_anchor(target: &web_sys::Element) {
    let Some(observer) = anchor_observer() else {
        return;
    };
    observer.disconnect();
    let init = web_sys::MutationObserverInit::new();
    init.set_attributes(true);
    let filter = js_sys::Array::new();
    for name in WATCHED_ATTRS {
        filter.push(&JsValue::from_str(name));
    }
    init.set_attribute_filter(&JsValue::from(filter));
    if let Err(err) = observer.observe_with_options(target, &init) {
        leptos::logging::warn!("[hm-ui] overlay tip 锚点观察失败：{err:?}");
    }
}

/// 不再盯锚点（[`hide_tip`] 开头调：之后装回 `title` 不进记录；`disconnect` 同时清掉未投递的记录）。
fn unwatch_anchor() {
    ANCHOR_OBSERVER.with_borrow(|o| {
        if let Some(observer) = o {
            observer.disconnect();
        }
    });
}

/// 当前锚点的提示属性被面板原位改写了（TS 整建换节点，悬停中的旧锚点随之脱离文档；hm-ui 原位 patch）：新 `title`
/// 收进暂存并从节点上摘掉（不叠系统气泡，移开时 [`hide_tip`] 装回的是新值），已显示的 tip 按新属性重绘、没东西可显示
/// 就收起；计时中的到点由 [`show_for`] 读新属性。一处委托收住所有面板（随从池名字 / 图钉、今日战棋行、商店 / 部落
/// chip、金币胶囊、血线、英雄行……），面板不必逐处知会。
fn on_anchor_mutations(records: &JsValue) {
    let Some(anchor) = ANCHOR.with_borrow(Clone::clone) else {
        return;
    };
    let retitled = records.dyn_ref::<js_sys::Array>().is_none_or(|list| {
        list.iter().any(|rec| {
            rec.unchecked_into::<web_sys::MutationRecord>()
                .attribute_name()
                .as_deref()
                == Some("title")
        })
    });
    let still_tip = anchor.matches(TIP_SELECTOR).unwrap_or(true);
    if let Some(stash) = restash(retitled, anchor.get_attribute("title"), still_tip) {
        if stash.is_some() {
            let _removed = anchor.remove_attribute("title");
            // 自己摘 title 的那条记录当场丢掉，不回灌成「面板把 title 清了」
            ANCHOR_OBSERVER.with_borrow(|o| {
                if let Some(observer) = o {
                    let _own = observer.take_records();
                }
            });
        }
        STASHED_TITLE.with_borrow_mut(|s| *s = stash);
    }
    let Some(tip) = tip_el() else {
        return;
    };
    if tip.hidden() {
        return;
    }
    if render_tip(&tip, &anchor) {
        place(&tip, &anchor);
    } else {
        hide_tip();
    }
}

/* ───────────────────────── 计数徽章文字浮窗（转调 w4-zoom） ───────────────────────── */

/// 计数徽章的文字浮窗（TS `showTextPop(title, body, anchor)`）：`#card-pop` 的文字模式，由 w4-zoom 实现。
pub(crate) fn show_text_pop(title: &str, body: &str, anchor: &web_sys::HtmlElement) {
    super::zoom::show_text_pop(title, body, anchor);
}

/// 收起文字浮窗（TS `hideTextPop`）。
pub(crate) fn hide_text_pop() {
    super::zoom::hide_text_pop();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tip_pairs_accepts_pairs_and_ignores_garbage() {
        assert_eq!(
            tip_pairs(Some(
                r#"[["样本量","1,204 局"],["来源","云端"],["x"],[3,4]]"#
            )),
            vec![
                ("样本量".to_owned(), "1,204 局".to_owned()),
                ("来源".to_owned(), "云端".to_owned()),
                ("3".to_owned(), "4".to_owned()),
            ]
        );
        assert!(tip_pairs(Some("not json")).is_empty());
        assert!(tip_pairs(Some(r#"{"a":1}"#)).is_empty());
        assert!(tip_pairs(Some("")).is_empty());
        assert!(tip_pairs(None).is_empty());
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
        let (left, _) = place_tip((990.0, 400.0, 10.0, 10.0), (60.0, 30.0), (1000.0, 800.0));
        assert_eq!(left, 932.0);
        let (left, _) = place_tip((0.0, 400.0, 4.0, 10.0), (60.0, 30.0), (1000.0, 800.0));
        assert_eq!(left, 8.0);
        let (_, top) = place_tip((100.0, 5.0, 40.0, 790.0), (60.0, 30.0), (1000.0, 800.0));
        assert_eq!(top, 762.0);
    }

    #[test]
    fn int_px_writes_whole_pixels() {
        assert_eq!(int_px(90.0), "90px");
        assert_eq!(int_px(8.0), "8px");
    }

    /// fix14-prereq（merge-r13-into-r14 风险点 5，R13-X3 在悬浮层的同类）的接线锁（tip 委托与 DOM 跑不到原生单测里）。
    /// 复现路径（修前）：悬浮层里悬停一行 `CardRow`（350 ms 后本委托摘下 `title` 暂存）→ 行数据原位重建、提示变空 →
    /// `CardRow` 问 `crate::app::is_tip_anchor`，读的是主窗委托的锚点（悬浮层恒为空）→ `title_write_needed(false, None,
    /// None)` 短路不写 → 移开时 [`hide_tip`] 见锚点没有 `title`，把暂存的旧值装回。现在：回退开关之外 [`install_tips`]
    /// 把本模块的锚点与 [`set_native_title`] 登记给 `crate::app`，那两个入口先走登记的这一份；锚点上新值只进暂存。
    #[test]
    fn card_rows_ask_the_overlay_tip_delegate() {
        fn body<'a>(prod: &'a str, head: &str) -> &'a str {
            let at = &prod[prod.find(head).unwrap_or_else(|| panic!("缺 {head}"))..];
            &at[..at.find("\n}\n").expect("函数结尾")]
        }
        let src = include_str!("tip.rs");
        let prod = &src[..src.find("#[cfg(test)]").expect("测试段")];
        let install = body(prod, "pub(crate) fn install_tips()");
        let legacy = install.find("legacy()").expect("回退开关");
        let hook = install
            .find("crate::app::set_tip_host(crate::app::TipHost {")
            .expect("登记本窗口的 tip 委托");
        assert!(legacy < hook, "回退开关开着时不登记（原生 title 照常直写）");
        assert!(install[hook..].contains("set_title: set_native_title"));

        let set = body(
            prod,
            "fn set_native_title(el: &web_sys::Element, title: Option<&str>)",
        );
        let anchor = set.find("if is_anchor(el)").expect("先认锚点");
        let stash = set
            .find("STASHED_TITLE.with_borrow_mut(|s| *s = title.map(str::to_owned))")
            .expect("锚点上新值只进暂存（变空即清空）");
        let strip = set
            .find("el.remove_attribute(\"title\")")
            .expect("属性保持摘掉");
        let done = set.find("return;").expect("锚点上不直写属性");
        assert!(anchor < stash && stash < strip && strip < done);

        let delegates = include_str!("../app/delegates.rs");
        for head in [
            "pub(crate) fn is_tip_anchor(",
            "pub(crate) fn set_native_title(",
        ] {
            let at = &delegates[delegates.find(head).expect(head)..];
            let first = at.lines().nth(1).unwrap_or_default();
            assert!(
                first.contains("if let Some(host) = TIP_HOST.get()"),
                "{head} 先走本窗口登记的 tip 委托"
            );
        }
        let card_row = include_str!("../components/card_row.rs");
        assert!(card_row.contains("let hovered = crate::app::is_tip_anchor(&el);"));
        assert!(card_row.contains("crate::app::set_native_title(&el, native.as_deref());"));
    }

    /// 锚点选择器与 TS `tipTarget` 逐字相同（四个属性，顺序无关）。
    #[test]
    fn tip_selector_lists_the_four_anchor_attributes() {
        for attr in [
            "data-tip",
            "data-tip-kv",
            "data-tip-legend",
            "data-tip-title",
        ] {
            assert!(TIP_SELECTOR.contains(&format!("[{attr}]")), "{attr}");
        }
        assert_eq!(TIP_SELECTOR.matches('[').count(), 4);
    }

    /// 源码锁（cardRowTipDom「卡名 tip：没截断不出（原生 title 也暂摘），截断了才出完整卡名」，r15-test-ledger G27）：
    /// - 卡牌行卡名 `.name` 同时挂 `data-tip`、`title`、`data-tip-overflow`（`CardRow` 与悬浮层自绘的四种卡名行同写法）；
    /// - `show_for` 遇 `data-tip-overflow` 且内容没溢出（`scrollWidth <= clientWidth`）时只摘原生 `title`、不亮 `#hm-tip`，
    ///   要出 tip 的那支同样摘 `title`；
    /// - `hide_tip` 把暂存的 `title` 装回锚点（锚点在 `show_for` 之前已登记，两支都装得回）。
    ///
    /// 量宽是 DOM 行为，长名 / 短名两行的悬停实测交 D2 探针（ts-test-ledger.md §3.3）。
    #[test]
    fn name_tip_only_when_truncated_and_title_is_stashed() {
        for (file, src) in [
            (
                "components/card_row.rs",
                include_str!("../components/card_row.rs"),
            ),
            ("opp/hand.rs", include_str!("opp/hand.rs")),
            ("hud/mod.rs", include_str!("hud/mod.rs")),
            ("bg/pool.rs", include_str!("bg/pool.rs")),
            ("arena/list.rs", include_str!("arena/list.rs")),
        ] {
            let ok = src.lines().any(|l| {
                l.contains("<div class=\"name\"")
                    && l.contains("data-tip=")
                    && l.contains("title=")
                    && l.contains("data-tip-overflow")
            });
            assert!(ok, "{file}：卡名缺 data-tip / title / data-tip-overflow");
        }
        let me = include_str!("tip.rs");
        let body = |head: &str| -> &'static str {
            me.split(head)
                .nth(1)
                .and_then(|b| b.split("\n}\n").next())
                .unwrap_or_default()
        };
        let truncated = body("fn hidden_unless_truncated(target: &web_sys::Element) -> bool {");
        assert!(
            truncated.contains("has_attribute(\"data-tip-overflow\")")
                && truncated.contains("scroll_width() <= target.client_width()"),
            "{truncated}"
        );
        let show = body("fn show_for(target: &web_sys::Element) {");
        let (hidden, shown) = show.split_once("el.set_hidden(false);").unwrap_or_default();
        assert!(
            hidden.contains("hidden_unless_truncated(target)")
                && hidden.contains("stash_native_title(target);")
                && hidden.contains("return;"),
            "{hidden}"
        );
        assert!(shown.contains("stash_native_title(target)"), "{shown}");
        let hide = body("pub(crate) fn hide_tip() {");
        assert!(hide.contains("set_attribute(\"title\", &title)"), "{hide}");
    }

    /// C-46：锚点被改写后暂存的 `title` 怎么变——有 `title` 记录取节点上的新值（含被清成没有）；没有 `title` 记录但提示
    /// 属性全没了，按「面板把提示连同 title 一起清了」清暂存；其余不动。
    #[test]
    fn restash_follows_title_records_and_cleared_tips() {
        let s = |v: &str| Some(v.to_owned());
        assert_eq!(restash(true, s("取消置顶"), true), Some(s("取消置顶")));
        assert_eq!(restash(true, None, true), Some(None));
        assert_eq!(restash(true, s("新"), false), Some(s("新")));
        assert_eq!(
            restash(false, None, true),
            None,
            "只改了 data-tip*：title 没变"
        );
        assert_eq!(restash(false, None, false), Some(None), "提示整条清空");
    }

    /// C-46 接线锁（MutationObserver 与 DOM 跑不到原生单测里）：
    /// - 只盯当前锚点的 `title` 与四种提示属性（属性过滤，不看子树）；
    /// - `show_for` 两支都在摘完原生 `title` 之后才挂观察（P-G27 的「悬停期间摘 title」不变）；`hide_tip` 先断开再装回；
    /// - 回调：按 `restash` 定暂存 → 摘节点上的新 `title` 并丢掉自己那条记录 → 写暂存 → 已显示才重绘、没内容就收起；
    /// - 面板不再逐处知会（r14 fix-c 的 `follow_tip` / `anchor_retitled` 已删，避免同一次改写处理两遍）。
    #[test]
    fn anchor_observer_restashes_and_redraws() {
        let me = include_str!("tip.rs");
        let prod = &me[..me.find("#[cfg(test)]").expect("tests 模块")];
        let body = |head: &str| -> &'static str {
            let from = prod.find(head).unwrap_or_else(|| panic!("缺 {head}"));
            let rest = &prod[from..];
            &rest[..rest.find("\n}\n").unwrap_or(rest.len())]
        };
        for attr in ["\"title\"", "\"data-tip\"", "\"data-tip-kv\""] {
            assert!(body("const WATCHED_ATTRS").contains(attr), "{attr}");
        }
        let watch = body("fn watch_anchor(");
        assert!(watch.contains("set_attributes(true)") && watch.contains("set_attribute_filter("));
        assert!(!watch.contains("set_subtree(true)") && !watch.contains("set_child_list(true)"));
        let show = body("fn show_for(");
        assert_eq!(show.matches("watch_anchor(target)").count(), 2, "两支都挂");
        for part in show
            .split("return;")
            .filter(|p| p.contains("watch_anchor(target)"))
        {
            let stash = part.find("stash_native_title(target)").expect("先摘 title");
            assert!(
                stash < part.find("watch_anchor(target)").unwrap_or(0),
                "{part}"
            );
        }
        let hide = body("pub(crate) fn hide_tip() {");
        let unwatch = hide.find("unwatch_anchor()").expect("hide_tip 断开观察");
        assert!(unwatch < hide.find("set_attribute(\"title\"").unwrap_or(0));
        let cb = body("fn on_anchor_mutations(");
        let order = [
            "restash(retitled",
            "anchor.remove_attribute(\"title\")",
            "take_records()",
            "STASHED_TITLE.with_borrow_mut(|s| *s = stash)",
            "if tip.hidden()",
            "render_tip(&tip, &anchor)",
            "hide_tip()",
        ];
        let at: Vec<usize> = order
            .iter()
            .map(|p| cb.find(p).unwrap_or_else(|| panic!("缺 {p}")))
            .collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
        for (file, src) in [
            ("bg/mod.rs", include_str!("bg/mod.rs")),
            ("bg/env.rs", include_str!("bg/env.rs")),
            ("bg/heroes.rs", include_str!("bg/heroes.rs")),
            ("bg/pool.rs", include_str!("bg/pool.rs")),
        ] {
            assert!(!src.contains("follow_tip("), "{file} 仍逐处知会");
        }
        assert!(!prod.contains("fn anchor_retitled("));
    }
}
