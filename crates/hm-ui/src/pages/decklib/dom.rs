//! 卡组库页的少量 DOM 操作：整块变更后的焦点找回（TS `preserveFocus`，UI-10）、菜单项点完收起下拉；
//! 剪贴板写入转出 [`crate::bridge::write_clipboard`]。

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::bridge::document;
pub(super) use crate::bridge::write_clipboard;
use crate::feedback::{focus_key_of, focus_quietly};
use crate::pages::attr_selector;

/* ───────────────────────── 焦点找回（UI-10） ───────────────────────── */

/// 变更前记下的焦点：是否在 `#decklib-list` 里、它的焦点身份。
#[derive(Clone, Debug, Default)]
pub(super) struct FocusMemo {
    inside: bool,
    key: Option<String>,
}

/// 记下当前焦点（TS `preserveFocus` 的前半：只管列表里的焦点）。
pub(super) fn capture_focus() -> FocusMemo {
    let Some(d) = document() else {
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
    let key = focus_key_of(&active);
    FocusMemo { inside: true, key }
}

fn restore_focus(key: Option<&str>) {
    let Some(d) = document() else {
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
        .is_some_and(|el| focus_quietly(&el));
    if by_key {
        return;
    }
    // 那一项被删了：落到列表里第一张卡组的「使用」；列表空了落到卡组库标题
    let first_use = list
        .query_selector("[data-focus-key^=\"decklib:use:\"]")
        .ok()
        .flatten()
        .is_some_and(|el| focus_quietly(&el));
    if first_use {
        return;
    }
    let heading = d
        .get_element_by_id("tab-decklib")
        .and_then(|t| t.query_selector("h1").ok().flatten());
    if let Some(h1) = heading {
        if !h1.has_attribute("tabindex") {
            // 属性名是字面量，setAttribute 不会抛
            let _set = h1.set_attribute("tabindex", "-1");
        }
        // 标题是最后的落点，落不上也没有别处可找
        focus_quietly(&h1);
    }
}

/// 变更落到 DOM 之后（下一帧）按记下的身份找回焦点（TS `preserveFocus` 的后半）。
pub(super) fn restore_focus_later(memo: FocusMemo) {
    if !memo.inside {
        return;
    }
    request_animation_frame(move || restore_focus(memo.key.as_deref()));
}

/* ───────────────────────── 下拉菜单 ───────────────────────── */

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
    // 属性名是字面量，removeAttribute 不会抛
    let _closed = details.remove_attribute("open");
    if let Some(summary) = details.query_selector("summary").ok().flatten() {
        // 菜单已收起，焦点落不上就留在原处
        focus_quietly(&summary);
    }
}
