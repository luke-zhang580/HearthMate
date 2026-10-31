//! 确认对话框（FINAL-SPEC v1.1 §4.3；TS `ui/modal.ts` 的宿主节点）。说明框 `dialog#hm-info` 在 `feedback::info`。
//!
//! 对话框结构：`dialog#hm-modal.hm-modal`（`h2#hm-modal-title` / `p#hm-modal-body` /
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
//!
//! 带输入框的 [`prompt`] 同 TS `promptModal`（D1-18）：复用同一个 `dialog#hm-modal`，露出 `#hm-modal-input`：
//! - 初值写进输入框，**焦点给输入框并全选初值**（直接打字即替换）；有上限时写 `maxlength`，没有就去掉该属性；
//! - 输入框里 Enter（非输入法组字中）= 确认；Esc / 取消 / 点遮罩回 `None`；焦点陷阱由 `showModal()` 原生提供，关闭后
//!   焦点归还与确认框同一条路径；
//! - 确认回「截到上限、再去掉首尾空白（JS `trim` 口径）」的值；输入为空时确认键照样可点（TS 不置灰），回 `Some("")`，
//!   由调用方判空；
//! - 输入框显隐命令式切 `hidden`（TS `classList.toggle('hidden', !withInput)`），确认框不露出上一次的输入框；
//! - 没有宿主节点时退回 `window.prompt`（TS 同一条退路）。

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

/// 取名框的内容（TS `promptModal` 的 `PromptOptions`）。空串字段一律「不设」：`body` 空 = 不显示正文；`placeholder`
/// 空 = 不写该属性（TS 节点上没有）；`confirm_label` 空 = 通用 `modal.confirm`。`max_len` 是输入框 `maxlength`（UTF-16
/// 码元，同浏览器口径），`0` = 不限（TS `if (opts.maxLength)`）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PromptSpec {
    pub title: String,
    pub body: String,
    pub value: String,
    pub placeholder: String,
    pub confirm_label: String,
    pub max_len: u32,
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

/// 正在等的那一个：确认时送出结果（取名框 = 输入值，确认框 = 空串），取消时丢弃发送端（接收端得 `None`）。
/// `input`：取名框的上限（`Some(0)` = 不限）；`None` = 确认框，不读输入框。
struct Pending {
    tx: Sender<String>,
    input: Option<u32>,
}

thread_local! {
    static STORE: Cell<Option<Store>> = const { Cell::new(None) };
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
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

/// 文档里全部同键节点（`querySelectorAll`，文档序；它要 web-sys 的 NodeList 特性，经 Reflect 调）。
fn focus_key_nodes(key: &str) -> Vec<web_sys::Element> {
    let escaped = key.replace('\\', "\\\\").replace('"', "\\\"");
    let Some(doc) = document() else {
        return Vec::new();
    };
    let args = js_sys::Array::new();
    args.push(&JsValue::from_str(&format!(
        "[data-focus-key=\"{escaped}\"]"
    )));
    bridge::call_js_method(doc.as_ref(), "querySelectorAll", &args)
        .map(|list| {
            js_sys::Array::from(&list)
                .iter()
                .filter_map(|node| node.dyn_into::<web_sys::Element>().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// 依次试候选，焦点真的落上去即停（TS `refocusKey` 的循环）；返回有没有一个成功。
fn first_focused<T>(candidates: &[T], focus: impl FnMut(&T) -> bool) -> bool {
    candidates.iter().any(focus)
}

/// 按焦点键找重建后的新节点并聚焦（TS `refocusKey`）：同键节点**逐个**试，第一个聚焦不上（隐藏 / 禁用 / 不可聚焦）时
/// 接着试下一个，都不行才算找不回（NEW-r11-hmui-04：此前只试第一个，失败就直接落到页标题）。
fn refocus_key(key: &str) -> bool {
    first_focused(&focus_key_nodes(key), focus_quietly)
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

/// 前缀截到 `max` 个 UTF-16 码元以内（输入框 `maxlength` 的计数口径），不把代理对拆成半个；`max == 0` = 不限。
fn clamp_utf16(s: &str, max: u32) -> &str {
    if max == 0 {
        return s;
    }
    let mut units = 0usize;
    for (at, c) in s.char_indices() {
        units += c.len_utf16();
        if units > max as usize {
            return &s[..at];
        }
    }
    s
}

/// JS `String.prototype.trim` 的空白口径：WhiteSpace（含 U+FEFF）+ LineTerminator。与 Rust `char::is_whitespace`
/// 只差两处——U+FEFF 算（Rust 不算）、U+0085 不算（Rust 算）。
fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c == '\u{FEFF}' || (c.is_whitespace() && c != '\u{85}'))
}

/// 输入框的初值：截到上限（`value` 赋值不受 `maxlength` 约束，先截齐，看到的就是会交出去的）。
fn initial_value(value: &str, max: u32) -> &str {
    clamp_utf16(value, max)
}

/// 确认时交出的值：先截到上限（浏览器对键入的约束），再去首尾空白（TS `input.value.trim()`）。全是空白时为空串。
fn submit_value(raw: &str, max: u32) -> String {
    js_trim(clamp_utf16(raw, max)).to_owned()
}

/// 结束当前对话框（重复调用无副作用：`close` 事件会在我们自己关框时再进来一次）。确认时先取走输入框当下的值，再关框、
/// 还焦点；取消时丢弃发送端。
fn finish(confirmed: bool) {
    let Some(pending) = PENDING.with_borrow_mut(Option::take) else {
        return;
    };
    let value = match pending.input {
        Some(max) if confirmed => element::<web_sys::HtmlInputElement>("hm-modal-input")
            .map(|input| submit_value(&input.value(), max))
            .unwrap_or_default(),
        _ => String::new(),
    };
    if let Some(dialog) = element::<web_sys::HtmlDialogElement>("hm-modal") {
        if dialog.open() {
            dialog.close();
        }
        let _reset = dialog.class_list().remove_1("has-details");
    }
    if let Some(details) = element::<web_sys::Element>("hm-modal-details") {
        details.set_text_content(None);
        let _hidden = details.class_list().add_1("hidden");
    }
    restore_focus();
    if confirmed {
        pending.tx.send(value);
    }
}

fn window_confirm(spec: &ConfirmSpec) -> bool {
    web_sys::window()
        .and_then(|w| {
            w.confirm_with_message(&format!("{}\n\n{}", spec.title, spec.body))
                .ok()
        })
        .unwrap_or(false)
}

/// 没有宿主节点时的退路（TS `promptModal` 同一条）：`window.prompt(title, value)`，取消回 `None`。
fn window_prompt(spec: &PromptSpec) -> Option<String> {
    let raw = web_sys::window()?
        .prompt_with_message_and_default(&spec.title, &spec.value)
        .ok()??;
    Some(submit_value(&raw, spec.max_len))
}

/// 已挂的宿主（壳没挂时 `None`，调用方走原生退路）。
fn host() -> Option<(Store, web_sys::HtmlDialogElement)> {
    Some((
        STORE.get()?,
        element::<web_sys::HtmlDialogElement>("hm-modal")?,
    ))
}

/// 同一时刻只允许一个：已开着就不再开。
fn busy(dialog: &web_sys::HtmlDialogElement) -> bool {
    dialog.open() || PENDING.with_borrow(Option::is_some)
}

/// `confirm_label` 空串 → 通用 `modal.confirm`。
fn confirm_text(tr: Tr, label: String) -> (String, String) {
    let dict = tr.now();
    let confirm = if label.is_empty() {
        dict.text("modal.confirm")
    } else {
        label
    };
    (confirm, dict.text("modal.cancel"))
}

/// 两种对话框共用的开框骨架（TS `openModal`）。`input` 为 `Some(上限)` 时是取名框。确认回 `Some`，其余回 `None`。
async fn open(
    store: Store,
    dialog: web_sys::HtmlDialogElement,
    view: ModalView,
    input: Option<u32>,
) -> Option<String> {
    store.view.set(view);
    // 输入框显隐命令式切：`class:hidden` 的渲染效果要到下一个微任务才跑，而下面立刻要把焦点给它（display:none 聚焦不上）
    let field = element::<web_sys::HtmlInputElement>("hm-modal-input");
    if let Some(f) = &field {
        let _toggled = f.class_list().toggle_with_force("hidden", input.is_none());
    }
    let active = document().and_then(|d| d.active_element());
    let key = active.as_ref().and_then(focus_key_of);
    let opener = active.and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok());
    RETURN_FOCUS.with_borrow_mut(|slot| *slot = opener);
    RETURN_KEY.with_borrow_mut(|slot| *slot = key);
    let (tx, rx) = bridge::oneshot();
    PENDING.with_borrow_mut(|slot| *slot = Some(Pending { tx, input }));
    if let Err(err) = dialog.show_modal() {
        leptos::logging::warn!("[hm-ui] showModal 失败：{err:?}");
        finish(false);
    } else if let (Some(f), Some(_)) = (&field, input) {
        // 取名框：焦点给输入框并全选初值，直接打字即替换
        let _focused = f.focus();
        f.select();
    } else if let Some(cancel) = element::<web_sys::HtmlElement>("hm-modal-cancel") {
        // 默认焦点给「取消」（§4.3）
        let _focused = cancel.focus();
    }
    rx.await
}

/// 弹确认框（WASM-BRIEF-w1 §2 约定签名）。`true` = 用户点了确认。
pub async fn confirm(spec: ConfirmSpec) -> bool {
    confirm_content(spec, None).await
}

/// 沿用确认框的取消、焦点和 Esc 行为，附加一次性的结构化审核内容。
pub(crate) async fn confirm_content(
    mut spec: ConfirmSpec,
    content: Option<web_sys::Element>,
) -> bool {
    let Some((store, dialog)) = host() else {
        if let Some(content) = content {
            spec.body.push('\n');
            spec.body
                .push_str(&content.text_content().unwrap_or_default());
        }
        return window_confirm(&spec);
    };
    if busy(&dialog) {
        return false;
    }
    let details = element::<web_sys::Element>("hm-modal-details");
    if content.is_some() && details.is_none() {
        return false;
    }
    if let Some(details) = details {
        details.set_text_content(None);
        let expanded = content.is_some();
        let _hidden = details.class_list().toggle_with_force("hidden", !expanded);
        let _wide = dialog
            .class_list()
            .toggle_with_force("has-details", expanded);
        if let Some(content) = content {
            if details.append_child(&content).is_err() {
                return false;
            }
        }
    }
    let (confirm_label, cancel_label) = confirm_text(store.tr, spec.confirm_label);
    let view = ModalView {
        title: spec.title,
        body: spec.body,
        confirm_label,
        cancel_label,
        danger: spec.danger,
    };
    open(store, dialog, view, None).await.is_some()
}

/// 弹取名框（TS `promptModal`，D1-18）。确认回截到上限、去掉首尾空白的输入（可能是空串，调用方判空）；取消 / Esc /
/// 点遮罩 / 已有对话框开着都回 `None`。
pub async fn prompt(spec: PromptSpec) -> Option<String> {
    let (Some((store, dialog)), Some(input)) = (
        host(),
        element::<web_sys::HtmlInputElement>("hm-modal-input"),
    ) else {
        return window_prompt(&spec);
    };
    // 先判占用再动输入框（TS 先写值后判，第二个取名框会改掉正开着那个的输入）
    if busy(&dialog) {
        return None;
    }
    input.set_value(initial_value(&spec.value, spec.max_len));
    let _max = if spec.max_len > 0 {
        input.set_attribute("maxlength", &spec.max_len.to_string())
    } else {
        input.remove_attribute("maxlength")
    };
    let _placeholder = if spec.placeholder.is_empty() {
        input.remove_attribute("placeholder")
    } else {
        input.set_attribute("placeholder", &spec.placeholder)
    };
    let (confirm_label, cancel_label) = confirm_text(store.tr, spec.confirm_label);
    let view = ModalView {
        title: spec.title,
        body: spec.body,
        confirm_label,
        cancel_label,
        danger: false,
    };
    open(store, dialog, view, Some(spec.max_len)).await
}

/// 输入框里回车 = 确认（原生 prompt 的肌肉记忆；输入法组字中的回车不算）。确认框时输入框是隐藏的，收不到键。
fn on_input_key(ev: web_sys::KeyboardEvent) {
    if ev.key() != "Enter" || ev.is_composing() {
        return;
    }
    ev.prevent_default();
    finish(true);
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

/// `dialog#hm-modal`：壳挂一次，此后 [`confirm`] / [`prompt`] 都用它。`#hm-modal-input` 的 `hidden` 类、值、
/// `maxlength` / `placeholder` 都由 [`prompt`] / [`confirm`] 命令式写（同 TS），这里只给初始形状。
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
            <div id="hm-modal-details" class="hm-modal-details hidden"></div>
            <input
                type="text"
                id="hm-modal-input"
                class="hm-modal-input hidden"
                autocomplete="off"
                spellcheck="false"
                aria-labelledby="hm-modal-title"
                on:keydown=on_input_key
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

    /// NEW-r11-hmui-04：同键节点逐个试（TS `refocusKey` 遍历 `querySelectorAll`），第一个聚焦不上接着试下一个，
    /// 落上即停；全都不行才退到页标题。
    #[test]
    fn refocus_tries_every_same_key_node_until_one_takes_focus() {
        let mut tried = Vec::new();
        let ok = first_focused(&["hidden", "live", "later"], |el| {
            tried.push(*el);
            *el == "live"
        });
        assert!(ok);
        assert_eq!(tried, ["hidden", "live"], "第一个失败接着试，成功即停");
        let mut none = 0;
        assert!(!first_focused(&["a", "b"], |_| {
            none += 1;
            false
        }));
        assert_eq!(none, 2, "全部试过才算找不回");
        assert!(!first_focused::<&str>(&[], |_| true), "没有同键节点");
    }

    #[test]
    fn confirm_spec_default_is_non_destructive() {
        let spec = ConfirmSpec::default();
        assert!(!spec.danger);
        assert!(spec.confirm_label.is_empty(), "空串 = 通用「确定」");
    }

    #[test]
    fn prompt_spec_default_sets_nothing() {
        let spec = PromptSpec::default();
        assert_eq!(spec.max_len, 0, "0 = 不限（不写 maxlength）");
        assert!(spec.body.is_empty(), "空正文 = 隐藏 #hm-modal-body");
        assert!(spec.placeholder.is_empty(), "空 = 不写 placeholder 属性");
        assert!(spec.confirm_label.is_empty(), "空串 = 通用「确定」");
        assert!(spec.value.is_empty());
    }

    /// `maxlength` 按 UTF-16 码元计：BMP 字（含中文）一个算 1，emoji 等辅助平面字符算 2 且不能拆半。
    #[test]
    fn clamp_counts_utf16_units_without_splitting_pairs() {
        assert_eq!(clamp_utf16("abcdef", 0), "abcdef", "0 = 不限");
        assert_eq!(clamp_utf16("abcdef", 4), "abcd");
        assert_eq!(clamp_utf16("abcd", 4), "abcd", "恰好到上限不截");
        assert_eq!(clamp_utf16("", 4), "");
        assert_eq!(clamp_utf16("深海皮肤改", 3), "深海皮");
        assert_eq!(clamp_utf16("ab😀", 3), "ab", "代理对放不下就整个丢掉");
        assert_eq!(clamp_utf16("ab😀", 4), "ab😀");
        assert_eq!(clamp_utf16("😀😀😀", 5), "😀😀");
        let long = "名".repeat(70);
        assert_eq!(clamp_utf16(&long, 64).chars().count(), 64);
    }

    /// JS `trim`：WhiteSpace（含 NBSP / U+3000 / U+FEFF）与行终止符都去；U+0085 不算空白。只去首尾。
    #[test]
    fn js_trim_matches_js_whitespace_set() {
        assert_eq!(js_trim("  深海改  "), "深海改");
        assert_eq!(js_trim("\t\n\r\u{0B}\u{0C}x\u{2028}\u{2029}"), "x");
        assert_eq!(
            js_trim("\u{A0}\u{3000}名\u{FEFF}"),
            "名",
            "NBSP、全角空格、BOM"
        );
        assert_eq!(
            js_trim("\u{85}名\u{85}"),
            "\u{85}名\u{85}",
            "NEL 在 JS 里不是空白"
        );
        assert_eq!(js_trim("a  b"), "a  b", "中间的空白保留");
        assert_eq!(js_trim("   "), "");
    }

    /// 初值只截不去空白（TS 原样写进输入框）；交出的值先截再去空白，全是空白时为空串（确认键不置灰，由调用方判空）。
    #[test]
    fn prompt_values_clamp_then_trim() {
        assert_eq!(initial_value(" 我的皮肤 ", 64), " 我的皮肤 ");
        assert_eq!(initial_value("abcdef", 3), "abc");
        assert_eq!(initial_value("abcdef", 0), "abcdef");
        assert_eq!(
            submit_value("  深海改  ", 64),
            "深海改",
            "TS 用例：回车确认回填去空白的值"
        );
        assert_eq!(submit_value("   ", 64), "", "空值确认回空串");
        assert_eq!(submit_value("", 0), "");
        assert_eq!(
            submit_value("ab  cd", 4),
            "ab",
            "先截到 4 个码元，再去尾部空白"
        );
        assert_eq!(submit_value("  abcdef", 4), "ab");
    }
}
