//! 主窗的两个文档级委托（M-00「全局框架」）：
//!
//! 1. **自绘 tooltip** `#hm-tip`（TS `ui/tip.ts`）：模板、落位、350 ms 计时与原生 `title` 暂存在两窗共用的
//!    [`crate::tip`]，这里只挂主窗的监听，并按模态框挡锚点：**模态框**（`showModal()` 打开的 `dialog:modal`）开着时
//!    框外是 inert 的，TS 的委托收不到那里的指针 / 焦点事件，开框前挂上的计时由开框时焦点移走的 `focusout` 收掉。这里不
//!    依赖那一下事件，直接按 inert 口径判：框外锚点不挂、不出，开框前已挂上 / 已显示的随后收起（w-d2b D-5，见
//!    [`behind_modal`]）。滚动 / 失焦 / Esc 立即收起。
//! 2. **下拉菜单收起**（TS `ui/disclosure.ts`，IR2-G-19）：`details.hero-more` / `details.decklib-more`
//!    在菜单外按下指针、焦点移出、Esc 时收起，Esc 且焦点在菜单里时回到它的 `<summary>`。
//!
//! 两者都挂在 document 上（捕获阶段），页面重建节点也不用重新绑定；安装一次，伴随页面整个生命周期。

use std::cell::Cell;

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

pub(crate) use crate::tip::hide_tip;
use crate::tip::{self, add_listener};

/// 受管的下拉菜单（新增同类菜单把选择器加在这里）
const DISCLOSURE_MENU_SELECTOR: &str = "details.hero-more, details.decklib-more";

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

fn document() -> Option<web_sys::Document> {
    web_sys::window().and_then(|w| w.document())
}

/* ───────────────────────── tooltip ───────────────────────── */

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
    let target = tip::tip_target(ev.target());
    // 只在有锚点可判时查模态框（mouseover 很密，没锚点也没目标的事件不走 querySelector）
    let current = tip::anchor();
    if target.is_some() || current.is_some() {
        if let Some(modal) = open_modal() {
            // 开框时焦点移进框里（focusin）：框外的旧锚点（开框前悬停 / 聚焦挂上的计时或已显示的 tip）收起
            if current.is_some_and(|a| !inside(&modal, &a)) {
                hide_tip();
            }
            // 框外目标是 inert 的，不挂 tip
            if target.as_ref().is_some_and(|t| !inside(&modal, t)) {
                return;
            }
        }
    }
    if let Some(target) = target {
        tip::hover(target);
    }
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

/// 装 tooltip 与下拉菜单两处文档级委托（幂等：重复调用只绑一次）。
pub fn install() {
    if INSTALLED.replace(true) {
        return;
    }
    let (Some(win), Some(doc)) = (web_sys::window(), document()) else {
        return;
    };
    tip::set_inert(behind_modal);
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
    add_listener(doc_target, "mouseover", true, on_over);
    add_listener(doc_target, "mouseout", true, tip::on_out);
    add_listener(doc_target, "focusin", true, on_over);
    add_listener(doc_target, "focusout", true, tip::on_out);
    add_listener(doc_target, "scroll", true, |_| hide_tip());
    add_listener(win_target, "blur", false, |_| hide_tip());
}
