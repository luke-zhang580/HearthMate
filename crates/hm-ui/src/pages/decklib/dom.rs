//! 卡组库页的少量 DOM 操作：页内锚点（滚动 + IntersectionObserver 同步当前区，TS `bindDeckLibNav`）、
//! 页头避让量（TS `pageStickyOffsetPx`）、整块变更后的焦点找回（TS `preserveFocus`，UI-10）、
//! 菜单项点完收起下拉、剪贴板。
//!
//! web-sys 没开特性的 API（`IntersectionObserver`、`scrollIntoView(options)`、`focus(options)`、
//! `navigator.clipboard`）一律经 `js_sys::Reflect` 调，不改 Cargo.toml。

use std::cell::RefCell;

use js_sys::{Array, Function, Object, Promise, Reflect};
use leptos::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use super::model::{focus_key_of, sticky_offset_px};
use crate::bridge;
use crate::pages::{attr_selector, js_num};

/// `#decklib-nav` 的四个锚点：(目标区块 id, 文案键)，与 `index.html` 同序。
pub(super) const NAV_ANCHORS: [(&str, &str); 4] = [
    ("decklib-list", "decklib.nav.list"),
    ("decklib-form", "decklib.nav.add"),
    ("builder-section", "decklib.nav.builder"),
    ("meta-decks-section", "decklib.nav.meta"),
];

pub(super) fn doc() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

fn js_prop(target: &JsValue, key: &str) -> Option<JsValue> {
    Reflect::get(target, &JsValue::from_str(key)).ok()
}

fn js_options(pairs: &[(&str, JsValue)]) -> JsValue {
    let obj = Object::new();
    for (k, v) in pairs {
        // Reflect::set 只在目标不是对象时失败，这里恒为新建的普通对象
        let _ = Reflect::set(&obj, &JsValue::from_str(k), v);
    }
    obj.into()
}

fn call1(target: &JsValue, method: &str, arg: &JsValue) -> Result<JsValue, JsValue> {
    let args = Array::new();
    args.push(arg);
    bridge::call_js_method(target, method, &args)
}

/* ───────────────────────── 页内锚点 ───────────────────────── */

/// 页头吸顶时的避让量：读 `#tab-decklib .page-head` 的 `position` 与页上的两个 CSS 变量。
fn page_sticky_offset_px() -> f64 {
    let Some(win) = web_sys::window() else {
        return sticky_offset_px(None, "", "");
    };
    let tab = win
        .document()
        .and_then(|d| d.get_element_by_id("tab-decklib"));
    let head = tab
        .as_ref()
        .and_then(|t| t.query_selector(".page-head").ok().flatten());
    let (Some(tab), Some(head)) = (tab, head) else {
        return sticky_offset_px(None, "", "");
    };
    let position = win
        .get_computed_style(&head)
        .ok()
        .flatten()
        .and_then(|s| s.get_property_value("position").ok())
        .unwrap_or_default();
    let tab_style = win.get_computed_style(&tab).ok().flatten();
    let var = |name: &str| {
        tab_style
            .as_ref()
            .and_then(|s| s.get_property_value(name).ok())
            .unwrap_or_default()
    };
    sticky_offset_px(
        Some(&position),
        &var("--hm-page-head-h"),
        &var("--hm-tab-gap"),
    )
}

/// 点击锚点：目标区块写 `scroll-margin-top`（CSSOM，CSP 安全）后平滑滚到顶部；目标不存在返回 `false`
/// （TS 同样不改高亮）。
pub(super) fn scroll_to_anchor(anchor: &str) -> bool {
    let Some(target) = doc().and_then(|d| d.get_element_by_id(anchor)) else {
        return false;
    };
    if let Some(el) = target.dyn_ref::<web_sys::HtmlElement>() {
        let px = format!("{}px", js_num(page_sticky_offset_px()));
        let _ = el.style().set_property("scroll-margin-top", &px);
    }
    let opts = js_options(&[
        ("behavior", JsValue::from_str("smooth")),
        ("block", JsValue::from_str("start")),
    ]);
    let _ = call1(target.as_ref(), "scrollIntoView", &opts);
    true
}

/// 页面在时的 IntersectionObserver（回调闭包与它同寿命）。
struct NavObserver {
    observer: JsValue,
    _callback: Closure<dyn FnMut(JsValue)>,
}

thread_local! {
    static NAV_OBSERVER: RefCell<Option<NavObserver>> = const { RefCell::new(None) };
}

/// 观察回调：取正在相交的条目里最靠上的那一个的目标 id（TS 按 `boundingClientRect.top` 升序取首个）。
fn topmost_intersecting(entries: &JsValue) -> Option<String> {
    let list = Array::from(entries);
    let mut best: Option<(f64, String)> = None;
    for i in 0..list.length() {
        let entry = list.get(i);
        let hit = js_prop(&entry, "isIntersecting")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if !hit {
            continue;
        }
        let top = js_prop(&entry, "boundingClientRect")
            .and_then(|r| js_prop(&r, "top"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let id = js_prop(&entry, "target")
            .and_then(|t| js_prop(&t, "id"))
            .and_then(|v| v.as_string())
            .unwrap_or_default();
        if best.as_ref().is_none_or(|(t, _)| top < *t) {
            best = Some((top, id));
        }
    }
    best.map(|(_, id)| id).filter(|id| !id.is_empty())
}

/// 装 IntersectionObserver：滚动时把当前区同步到 `active`（观察线与锚点滚动同源避让，IR-E2-10）。
/// 没有 IntersectionObserver 的环境只保留点击高亮（同 TS）。
pub(super) fn observe_nav(active: RwSignal<&'static str>) {
    disconnect_nav();
    let Some(win) = web_sys::window() else {
        return;
    };
    let Some(document) = win.document() else {
        return;
    };
    let Some(ctor) =
        js_prop(&win, "IntersectionObserver").and_then(|c| c.dyn_into::<Function>().ok())
    else {
        return;
    };
    let callback = Closure::<dyn FnMut(JsValue)>::new(move |entries: JsValue| {
        let anchor = topmost_intersecting(&entries)
            .and_then(|id| NAV_ANCHORS.iter().find(|(a, _)| *a == id).map(|(a, _)| *a));
        if let Some(anchor) = anchor {
            // 页面已卸载时写入是空操作
            active.set(anchor);
        }
    });
    let margin = format!("-{}px 0px -55% 0px", js_num(page_sticky_offset_px()));
    let opts = js_options(&[
        ("rootMargin", JsValue::from_str(&margin)),
        ("threshold", JsValue::from_f64(0.0)),
    ]);
    let args = Array::new();
    args.push(callback.as_ref());
    args.push(&opts);
    let Ok(observer) = Reflect::construct(&ctor, &args) else {
        return;
    };
    for (anchor, _) in NAV_ANCHORS {
        if let Some(el) = document.get_element_by_id(anchor) {
            let _ = call1(&observer, "observe", el.as_ref());
        }
    }
    NAV_OBSERVER.with_borrow_mut(|slot| {
        *slot = Some(NavObserver {
            observer,
            _callback: callback,
        });
    });
}

/// 页面卸载：断开观察并释放回调。
pub(super) fn disconnect_nav() {
    if let Some(nav) = NAV_OBSERVER.with_borrow_mut(Option::take) {
        let _ = bridge::call_js_method(&nav.observer, "disconnect", &Array::new());
    }
}

/* ───────────────────────── 焦点找回（UI-10） ───────────────────────── */

/// 变更前记下的焦点：是否在 `#decklib-list` 里、它的焦点身份。
#[derive(Clone, Debug, Default)]
pub(super) struct FocusMemo {
    inside: bool,
    key: Option<String>,
}

/// 记下当前焦点（TS `preserveFocus` 的前半：只管列表里的焦点）。
pub(super) fn capture_focus() -> FocusMemo {
    let Some(d) = doc() else {
        return FocusMemo::default();
    };
    let (Some(active), Some(list)) = (d.active_element(), d.get_element_by_id("decklib-list"))
    else {
        return FocusMemo::default();
    };
    let node: &web_sys::Node = &active;
    if !list.contains(Some(node)) {
        return FocusMemo::default();
    }
    let owner = active
        .closest("[data-focus-return], [data-focus-key]")
        .ok()
        .flatten();
    let key = owner.and_then(|o| {
        focus_key_of(
            o.get_attribute("data-focus-return"),
            o.get_attribute("data-focus-key"),
        )
    });
    FocusMemo { inside: true, key }
}

/// `el.focus({ preventScroll: true })`（`FocusOptions` 不在已开特性里）；返回焦点是否真的落上去了。
fn focus_no_scroll(el: &web_sys::Element) -> bool {
    let opts = js_options(&[("preventScroll", JsValue::TRUE)]);
    if call1(el.as_ref(), "focus", &opts).is_err() {
        return false;
    }
    let target: &web_sys::Node = el;
    doc()
        .and_then(|d| d.active_element())
        .is_some_and(|a| a.is_same_node(Some(target)))
}

fn restore_focus(key: Option<&str>) {
    let Some(d) = doc() else {
        return;
    };
    let Some(list) = d.get_element_by_id("decklib-list") else {
        return;
    };
    if let Some(active) = d.active_element() {
        let node: &web_sys::Node = &active;
        // 原节点还在（没被重建）或用户已把焦点放到别处：都不抢
        if list.contains(Some(node)) || active.tag_name() != "BODY" {
            return;
        }
    }
    let by_key = key
        .and_then(|k| {
            list.query_selector(&attr_selector("data-focus-key", k))
                .ok()
                .flatten()
        })
        .is_some_and(|el| focus_no_scroll(&el));
    if by_key {
        return;
    }
    // 那一项被删了：落到列表里第一张卡组的「使用」；列表空了落到卡组库标题
    let first_use = list
        .query_selector("[data-focus-key^=\"decklib:use:\"]")
        .ok()
        .flatten()
        .is_some_and(|el| focus_no_scroll(&el));
    if first_use {
        return;
    }
    let heading = d
        .get_element_by_id("tab-decklib")
        .and_then(|t| t.query_selector("h1").ok().flatten());
    if let Some(h1) = heading {
        if !h1.has_attribute("tabindex") {
            let _ = h1.set_attribute("tabindex", "-1");
        }
        let _ = focus_no_scroll(&h1);
    }
}

/// 变更落到 DOM 之后（下一帧）按记下的身份找回焦点（TS `preserveFocus` 的后半）。
pub(super) fn restore_focus_later(memo: FocusMemo) {
    if !memo.inside {
        return;
    }
    request_animation_frame(move || restore_focus(memo.key.as_deref()));
}

/* ───────────────────────── 下拉菜单 / 剪贴板 ───────────────────────── */

/// 菜单项点完即收起（TS `asMenuItem`：`more.open = false`），焦点回到它的「更多」按钮
/// （TS 靠整表重建时的 `data-focus-return` 落到同一处）。
pub(super) fn close_menu(ev: &web_sys::MouseEvent) {
    let details = ev
        .current_target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .and_then(|el| el.closest("details").ok().flatten());
    let Some(details) = details else {
        return;
    };
    let _ = details.remove_attribute("open");
    if let Some(summary) = details.query_selector("summary").ok().flatten() {
        let _ = focus_no_scroll(&summary);
    }
}

/// `navigator.clipboard.writeText(text)`；剪贴板不可用或被拒为 `false`。
pub(super) async fn write_clipboard(text: &str) -> bool {
    let Some(win) = web_sys::window() else {
        return false;
    };
    let clipboard = js_prop(&win, "navigator")
        .filter(JsValue::is_object)
        .and_then(|n| js_prop(&n, "clipboard"))
        .filter(JsValue::is_object);
    let Some(clipboard) = clipboard else {
        return false;
    };
    let promise = call1(&clipboard, "writeText", &JsValue::from_str(text))
        .ok()
        .and_then(|p| p.dyn_into::<Promise>().ok());
    match promise {
        Some(p) => bridge::promise_future(&p).await.is_ok(),
        None => false,
    }
}
