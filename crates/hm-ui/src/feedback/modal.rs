//! 确认对话框（FINAL-SPEC v1.1 §4.3；TS `ui/modal.ts` 的宿主节点）。说明框 `dialog#hm-info` 在 `feedback::info`。
//!
//! DOM 与 `index.html` 1:1：`dialog#hm-modal.hm-modal`（`h2#hm-modal-title` / `p#hm-modal-body` /
//! 隐藏的 `input#hm-modal-input` / `.actions` 里「取消」`#hm-modal-cancel` +「确认」
//! `#hm-modal-confirm`）。
//!
//! 行为同 TS `confirmModal`：
//! - `true` = 点了确认；Esc（原生 `close` 事件）/ 取消 / 点遮罩都算 `false`；
//! - **默认聚焦「取消」**（破坏性动作不该一个回车就执行，§4.3）；
//! - 点遮罩按坐标判：`showModal()` 下框内 padding 的点击 target 同样是 dialog 本体，落在包围盒外才算
//!   遮罩（D1-04）；
//! - 同一时刻只允许一个：已开着就直接回 `false`；
//! - 关闭后焦点回到触发元素；它已脱离文档 / 聚焦不上时依次退到「同 `data-focus-key` 的新节点」→ 当前页标题（UI-10，
//!   TS `restoreFocus`；页标题聚焦不滚动，同 TS `focusHeading`）。TS 还有一级调用方给的 `fallbackFocus`，TS 里没有
//!   调用方传它，这里不设这个字段；
//! - 没有宿主节点（壳没挂）时退回 `window.confirm`，不让破坏性动作变成静默执行。

use std::cell::{Cell, RefCell};

use leptos::prelude::*;
use wasm_bindgen::{JsCast, JsValue};

use crate::bridge::{self, Sender};
use crate::i18n::Tr;

/// 确认框的内容（WASM-BRIEF-w1 §2 约定字段）。`confirm_label` 为空串时用通用的 `modal.confirm`；
/// `danger` 时确认键走 `.btn.danger`（§4.3 / §10「破坏性动作 danger + 二次确认」）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConfirmSpec {
    pub title: String,
    pub body: String,
    pub confirm_label: String,
    pub danger: bool,
}

/// 渲染用的完整内容（按钮文案已解析）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ModalView {
    title: String,
    body: String,
    confirm_label: String,
    cancel_label: String,
    danger: bool,
}

#[derive(Clone, Copy)]
struct Store {
    view: RwSignal<ModalView>,
    tr: Tr,
}

thread_local! {
    static STORE: Cell<Option<Store>> = const { Cell::new(None) };
    static PENDING: RefCell<Option<Sender<bool>>> = const { RefCell::new(None) };
    static RETURN_FOCUS: RefCell<Option<web_sys::HtmlElement>> = const { RefCell::new(None) };
    /// 触发元素的稳定身份（`data-focus-return` / `data-focus-key`）：关闭时它可能已被整块重建换掉，按键再找一次
    static RETURN_KEY: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn document() -> Option<web_sys::Document> {
    web_sys::window().and_then(|w| w.document())
}

fn element<T: JsCast>(id: &str) -> Option<T> {
    document()?.get_element_by_id(id)?.dyn_into::<T>().ok()
}

/// 点击坐标是否落在对话框包围盒外（= 点遮罩）。`rect` = (x, y, 宽, 高)。
pub fn outside_rect(rect: (f64, f64, f64, f64), x: f64, y: f64) -> bool {
    let (left, top, w, h) = rect;
    x < left || x > left + w || y < top || y > top + h
}

/// `dataset.focusReturn || dataset.focusKey || null`（空串算没有；`data-focus-return` 优先：菜单项收起后回到「更多」）。
fn pick_focus_key(focus_return: Option<String>, focus_key: Option<String>) -> Option<String> {
    focus_return
        .filter(|k| !k.is_empty())
        .or_else(|| focus_key.filter(|k| !k.is_empty()))
}

/// 元素的稳定焦点身份（TS `shared/dom.ts` 的 `focusKeyOf`：自己或最近祖先的 `data-focus-return` /
/// `data-focus-key`）。整块重建前记下、重建后按它找回；确认框、卡组库列表、组卡器列表共用这一份。
pub(crate) fn focus_key_of(el: &web_sys::Element) -> Option<String> {
    let owner = el
        .closest("[data-focus-return], [data-focus-key]")
        .ok()
        .flatten()?;
    pick_focus_key(
        owner.get_attribute("data-focus-return"),
        owner.get_attribute("data-focus-key"),
    )
}

/// `el.focus({ preventScroll: true })`（`FocusOptions` 不在 web-sys 已开特性里，经 Reflect）；返回焦点是否真的落上去。
/// 确认框、卡组库、组卡器共用这一份。
pub(crate) fn focus_quietly(el: &web_sys::Element) -> bool {
    let opts = js_sys::Object::new();
    let _set = js_sys::Reflect::set(&opts, &JsValue::from_str("preventScroll"), &JsValue::TRUE);
    let args = js_sys::Array::new();
    args.push(&opts);
    let _focused = bridge::call_js_method(el.as_ref(), "focus", &args);
    let node: &web_sys::Node = el.as_ref();
    document()
        .and_then(|d| d.active_element())
        .is_some_and(|a| a.is_same_node(Some(node)))
}

/// 按焦点键找重建后的新节点并聚焦（TS `refocusKey`）。
fn refocus_key(key: &str) -> bool {
    let escaped = key.replace('\\', "\\\\").replace('"', "\\\"");
    document()
        .and_then(|d| {
            d.query_selector(&format!("[data-focus-key=\"{escaped}\"]"))
                .ok()
                .flatten()
        })
        .is_some_and(|el| focus_quietly(&el))
}

/// 当前页标题聚焦（TS `focusHeading(document.querySelector('.tab.active'))`：补 `tabindex=-1`、不滚动）。
pub fn focus_active_heading() {
    let heading = document().and_then(|d| {
        d.query_selector(".tab.active h1, .tab.active h2")
            .ok()
            .flatten()
    });
    if let Some(h) = heading {
        if !h.has_attribute("tabindex") {
            let _set = h.set_attribute("tabindex", "-1");
        }
        focus_quietly(&h);
    }
}

/// 焦点回触发元素；它已脱离文档 / 聚焦不上时退到同 `data-focus-key` 的新节点，再退到当前页标题（TS
/// `restoreFocus`；NEW-hmui-b1-10：此前少了按键找回这一级，卡组库行菜单「删除」这类确认期间会被重建的触发点
/// 会直接落到页标题）。
fn restore_focus() {
    let target = RETURN_FOCUS.with_borrow_mut(Option::take);
    let key = RETURN_KEY.with_borrow_mut(Option::take);
    if let Some(el) = target {
        if el.is_connected() {
            let _focused = el.focus();
            let node: &web_sys::Node = el.as_ref();
            let active = document().and_then(|d| d.active_element());
            if active.is_some_and(|a| a.is_same_node(Some(node))) {
                return;
            }
        }
    }
    if key.is_some_and(|k| refocus_key(&k)) {
        return;
    }
    focus_active_heading();
}

/// 结束当前确认（重复调用无副作用：`close` 事件会在我们自己关框时再进来一次）。
fn finish(value: bool) {
    let Some(tx) = PENDING.with_borrow_mut(Option::take) else {
        return;
    };
    if let Some(dialog) = element::<web_sys::HtmlDialogElement>("hm-modal") {
        if dialog.open() {
            dialog.close();
        }
    }
    restore_focus();
    tx.send(value);
}

fn window_confirm(spec: &ConfirmSpec) -> bool {
    web_sys::window()
        .and_then(|w| {
            w.confirm_with_message(&format!("{}\n\n{}", spec.title, spec.body))
                .ok()
        })
        .unwrap_or(false)
}

/// 弹确认框（WASM-BRIEF-w1 §2 约定签名）。`true` = 用户点了确认。
pub async fn confirm(spec: ConfirmSpec) -> bool {
    let (Some(store), Some(dialog)) = (
        STORE.get(),
        element::<web_sys::HtmlDialogElement>("hm-modal"),
    ) else {
        return window_confirm(&spec);
    };
    if dialog.open() || PENDING.with_borrow(Option::is_some) {
        return false;
    }
    let dict = store.tr.now();
    let confirm_label = if spec.confirm_label.is_empty() {
        dict.text("modal.confirm")
    } else {
        spec.confirm_label
    };
    store.view.set(ModalView {
        title: spec.title,
        body: spec.body,
        confirm_label,
        cancel_label: dict.text("modal.cancel"),
        danger: spec.danger,
    });
    let active = document().and_then(|d| d.active_element());
    let key = active.as_ref().and_then(focus_key_of);
    let opener = active.and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok());
    RETURN_FOCUS.with_borrow_mut(|slot| *slot = opener);
    RETURN_KEY.with_borrow_mut(|slot| *slot = key);
    let (tx, rx) = bridge::oneshot();
    PENDING.with_borrow_mut(|slot| *slot = Some(tx));
    if let Err(err) = dialog.show_modal() {
        leptos::logging::warn!("[hm-ui] showModal 失败：{err:?}");
        finish(false);
    } else if let Some(cancel) = element::<web_sys::HtmlElement>("hm-modal-cancel") {
        // 默认焦点给「取消」（§4.3）
        let _focused = cancel.focus();
    }
    rx.await.unwrap_or(false)
}

/// 点遮罩关闭：目标是 dialog 本体**且**坐标在框外。
fn on_backdrop(ev: web_sys::MouseEvent) {
    let Some(dialog) = element::<web_sys::HtmlDialogElement>("hm-modal") else {
        return;
    };
    let on_dialog = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .is_some_and(|el| el.id() == "hm-modal");
    if !on_dialog {
        return;
    }
    let r = dialog.get_bounding_client_rect();
    if outside_rect(
        (r.x(), r.y(), r.width(), r.height()),
        f64::from(ev.client_x()),
        f64::from(ev.client_y()),
    ) {
        finish(false);
    }
}

/// `dialog#hm-modal`：壳挂一次，此后 [`confirm`] 都用它。
#[component]
pub fn ModalHost(tr: Tr) -> impl IntoView {
    let content = RwSignal::new(ModalView::default());
    STORE.set(Some(Store { view: content, tr }));
    on_cleanup(|| {
        STORE.set(None);
        finish(false);
    });
    let title = move || content.with(|v| v.title.clone());
    let body = move || content.with(|v| v.body.clone());
    let body_empty = move || content.with(|v| v.body.is_empty());
    let cancel_label = move || content.with(|v| v.cancel_label.clone());
    let confirm_label = move || content.with(|v| v.confirm_label.clone());
    let confirm_class = move || {
        if content.with(|v| v.danger) {
            "btn danger"
        } else {
            "btn primary"
        }
    };
    view! {
        <dialog
            id="hm-modal"
            class="hm-modal"
            aria-labelledby="hm-modal-title"
            aria-describedby="hm-modal-body"
            on:close=move |_| finish(false)
            on:click=on_backdrop
        >
            <h2 id="hm-modal-title">{title}</h2>
            <p id="hm-modal-body" class:hidden=body_empty>
                {body}
            </p>
            <input
                type="text"
                id="hm-modal-input"
                class="hm-modal-input hidden"
                autocomplete="off"
                spellcheck="false"
                aria-labelledby="hm-modal-title"
            />
            <div class="actions">
                <button
                    type="button"
                    id="hm-modal-cancel"
                    class="btn secondary"
                    on:click=move |_| finish(false)
                >
                    {cancel_label}
                </button>
                <button
                    type="button"
                    id="hm-modal-confirm"
                    class=confirm_class
                    on:click=move |_| finish(true)
                >
                    {confirm_label}
                </button>
            </div>
        </dialog>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backdrop_hit_test_is_outside_bounding_box_only() {
        let rect = (100.0, 50.0, 420.0, 200.0);
        assert!(!outside_rect(rect, 100.0, 50.0), "左上角在框上");
        assert!(!outside_rect(rect, 310.0, 150.0), "框内 padding");
        assert!(!outside_rect(rect, 520.0, 250.0), "右下角在框上");
        assert!(outside_rect(rect, 99.0, 150.0));
        assert!(outside_rect(rect, 521.0, 150.0));
        assert!(outside_rect(rect, 310.0, 49.0));
        assert!(outside_rect(rect, 310.0, 251.0));
    }

    /// TS `focusKeyOf`：`data-focus-return` 优先，其次 `data-focus-key`，空串算没有（原卡组库 model 的同名用例并入这里）。
    #[test]
    fn focus_key_prefers_focus_return() {
        let s = |v: &str| Some(v.to_owned());
        assert_eq!(
            pick_focus_key(s("decklib:more:d1"), s("x")),
            s("decklib:more:d1")
        );
        assert_eq!(pick_focus_key(None, s("row:7")), s("row:7"));
        assert_eq!(
            pick_focus_key(s(""), s("decklib:use:d1")),
            s("decklib:use:d1"),
            "空串算没有"
        );
        assert_eq!(pick_focus_key(s(""), s("")), None);
        assert_eq!(pick_focus_key(None, None), None);
    }

    #[test]
    fn confirm_spec_default_is_non_destructive() {
        let spec = ConfirmSpec::default();
        assert!(!spec.danger);
        assert!(spec.confirm_label.is_empty(), "空串 = 通用「确定」");
    }
}
