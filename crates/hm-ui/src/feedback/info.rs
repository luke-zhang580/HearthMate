//! 说明框（FINAL-SPEC v1.1 §4.3；统一说明宿主）：标题 + 结构化正文 + 一排动作按钮 + 常驻「关闭」。
//!
//! 与确认框（[`super::confirm`]）分开：确认框只有「确认 / 取消」两个结果、正文是一段纯文本；说明框的正文是
//! 结构化节点（段落、目录行、来源列表），动作按钮各做各的事。宿主节点 `dialog#hm-info` 由壳挂一次
//! （[`InfoHost`]，`index.html` 同款：`h2#hm-info-title` / `div#hm-info-body` / `div#hm-info-actions` + 常驻
//! `#hm-info-close`）；没有宿主时 [`show_info`] 返回 `false`，调用方自己降级（TS 同口径）。
//!
//! 正文与动作行是一次性内容：每次打开前清空重铺，照 TS 的写法直接操作 DOM（`#hm-info-body` 在视图里没有子节点，
//! Leptos 不会去动它；动作按钮按 `[data-info-action]` 摘旧插新，常驻「关闭」不动）。Esc 关闭与焦点陷阱由
//! `showModal()` 原生提供；关闭后焦点回到打开前的触发元素（它已脱离文档时不动）。
//!
//! 调用方：原型库刷新的草稿报告（`pages::matches::archetype_matrix`）、「关于」（`pages::status_page::about`）。

use std::cell::{Cell, RefCell};

use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{Document, Element, HtmlDialogElement, HtmlElement};

use crate::i18n::Tr;

/// 说明框的一颗动作按钮（TS `InfoDialogAction`）：`button.btn.secondary[data-info-action=<键>]`，排在「关闭」之前。
pub struct InfoAction {
    /// 按钮文案键（同时写进 `data-info-action`）
    pub label_key: &'static str,
    /// 点完顺带关框（跳页 / 确认写入一类的动作）
    pub closes: bool,
    pub run: Box<dyn FnMut()>,
}

impl InfoAction {
    pub fn new(label_key: &'static str, closes: bool, run: impl FnMut() + 'static) -> Self {
        Self {
            label_key,
            closes,
            run: Box::new(run),
        }
    }
}

/// 正文宿主 `#hm-info-body` 的铺内容句柄（TS `build(body)` 的 `body`，外加 `infoParagraph` 一类小件）。
/// 只在 [`show_info`] 的 `build` 回调里拿得到。
pub struct InfoBody {
    doc: Document,
    root: Element,
}

impl InfoBody {
    pub(crate) fn from_root(root: Element) -> Option<Self> {
        Some(Self {
            doc: root.owner_document()?,
            root,
        })
    }

    /// 建一个元素（不挂）：`class` 为空串不写，`text` 为 `None` 不写。
    pub fn el(&self, tag: &str, class: &str, text: Option<&str>) -> Option<Element> {
        let node = self.doc.create_element(tag).ok()?;
        if !class.is_empty() {
            node.set_class_name(class);
        }
        if text.is_some() {
            node.set_text_content(text);
        }
        Some(node)
    }

    /// 挂到正文末尾（`None` 跳过：某个元素建不出来时只少这一段，不中断其余内容）。
    pub fn push(&self, child: Option<Element>) {
        if let Some(child) = child {
            let _appended = self.root.append_child(&child);
        }
    }

    /// 一个段落（TS `infoParagraph(text, className)`）。
    pub fn paragraph(&self, text: &str, class: &str) {
        self.push(self.el("p", class, Some(text)));
    }

    /// 小节标题 `h3`（`class` 为空串不写）。
    pub fn heading(&self, text: &str, class: &str) {
        self.push(self.el("h3", class, Some(text)));
    }

    /// 一个列表 `ul.<class> > li`（逐项纯文本）。
    pub fn list(&self, class: &str, items: &[String]) {
        let Some(ul) = self.el("ul", class, None) else {
            return;
        };
        for text in items {
            if let Some(li) = self.el("li", "", Some(text)) {
                let _appended = ul.append_child(&li);
            }
        }
        let _appended = self.root.append_child(&ul);
    }

    /// 给正文里的按钮挂点击回调（「关于」的目录行「打开」一类）。
    pub fn on_click(&self, node: &Element, run: impl FnMut() + 'static) {
        attach_click(node, run);
    }
}

thread_local! {
    /// 宿主挂着时的取词句柄（动作按钮的文案按键现取，同 TS `t(act.labelKey)`）
    static HOST: Cell<Option<Tr>> = const { Cell::new(None) };
    /// 打开前的焦点（关闭后送回）
    static RETURN_FOCUS: RefCell<Option<HtmlElement>> = const { RefCell::new(None) };
}

/// 点击回调（一次性内容：回调交给 JS GC，同 leptos `request_animation_frame` 的 `into_js_value` 写法）。
fn attach_click(node: &Element, run: impl FnMut() + 'static) {
    if let Some(button) = node.dyn_ref::<HtmlElement>() {
        let cb = Closure::<dyn FnMut()>::new(run).into_js_value();
        button.set_onclick(Some(cb.unchecked_ref()));
    }
}

fn close_info() {
    let dialog = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("hm-info"))
        .and_then(|d| d.dyn_into::<HtmlDialogElement>().ok());
    if let Some(dialog) = dialog {
        dialog.close();
    }
}

/// 关闭后焦点回到触发元素（TS：`close` 事件里 `opener?.isConnected && opener.focus()`）。
fn restore_focus() {
    let opener = RETURN_FOCUS.with_borrow_mut(Option::take);
    if let Some(el) = opener.filter(|el| el.is_connected()) {
        let _focused = el.focus();
    }
}

/// 打开说明框（TS `showInfoDialog`）：标题 + `build` 往清空后的正文里铺内容 + `actions`（插在常驻「关闭」之前），
/// 焦点落到「关闭」。已开着时就地换内容（焦点记忆保留第一次打开时的触发元素）。宿主缺失返回 `false`。
pub fn show_info(title: &str, build: impl FnOnce(&InfoBody), actions: Vec<InfoAction>) -> bool {
    let Some(tr) = HOST.get() else {
        return false;
    };
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return false;
    };
    let dialog = doc
        .get_element_by_id("hm-info")
        .and_then(|d| d.dyn_into::<HtmlDialogElement>().ok());
    let close = doc
        .get_element_by_id("hm-info-close")
        .and_then(|d| d.dyn_into::<HtmlElement>().ok());
    let (Some(dialog), Some(head), Some(root), Some(row), Some(close)) = (
        dialog,
        doc.get_element_by_id("hm-info-title"),
        doc.get_element_by_id("hm-info-body"),
        doc.get_element_by_id("hm-info-actions"),
        close,
    ) else {
        return false;
    };
    if !dialog.open() {
        let opener = doc
            .active_element()
            .and_then(|e| e.dyn_into::<HtmlElement>().ok());
        RETURN_FOCUS.with_borrow_mut(|slot| *slot = opener);
    }
    head.set_text_content(Some(title));
    root.set_text_content(None);
    build(&InfoBody {
        doc: doc.clone(),
        root,
    });

    // 动作按钮排在「关闭」之前；「关闭」常驻
    while let Ok(Some(old)) = row.query_selector("[data-info-action]") {
        old.remove();
    }
    let dict = tr.now();
    let close_node: &web_sys::Node = close.as_ref();
    for InfoAction {
        label_key,
        closes,
        mut run,
    } in actions
    {
        let Ok(button) = doc.create_element("button") else {
            continue;
        };
        button.set_class_name("btn secondary");
        let _typed = button.set_attribute("type", "button");
        let _keyed = button.set_attribute("data-info-action", label_key);
        button.set_text_content(Some(&dict.text(label_key)));
        let target = dialog.clone();
        attach_click(&button, move || {
            if closes {
                target.close();
            }
            run();
        });
        let _inserted = row.insert_before(&button, Some(close_node));
    }

    if !dialog.open() && dialog.show_modal().is_err() {
        let _opened = dialog.set_attribute("open", "");
    }
    let _focused = close.focus();
    true
}

/// `dialog#hm-info`（说明型对话框）的宿主节点：壳挂一次，此后 [`show_info`] 都用它。
#[component]
pub fn InfoHost(tr: Tr) -> impl IntoView {
    HOST.set(Some(tr));
    on_cleanup(|| {
        HOST.set(None);
        RETURN_FOCUS.with_borrow_mut(|slot| *slot = None);
    });
    view! {
        <dialog
            id="hm-info"
            class="hm-modal hm-info"
            aria-labelledby="hm-info-title"
            on:close=move |_| restore_focus()
        >
            <h2 id="hm-info-title"></h2>
            <div id="hm-info-body" class="hm-info-body"></div>
            <div class="actions" id="hm-info-actions">
                <button
                    type="button"
                    id="hm-info-close"
                    class="btn primary"
                    on:click=move |_| close_info()
                >
                    <span data-i18n="fatal.dismiss">{tr.t("fatal.dismiss")}</span>
                </button>
            </div>
        </dialog>
    }
}
