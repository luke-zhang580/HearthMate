//! 悬浮层自绘 tooltip `#hm-tip`：模板、落位、350 ms 计时、原生 `title` 暂存与锚点属性观察在两窗共用的
//! [`crate::tip`]，这里只挂悬浮层的监听（焦点也触发，滚动 / 失焦 / Esc 立即收起）。悬浮层不做主窗的 `dialog:modal`
//! 判定；锚点整个被带键 `<For>` 挪位 / 摘掉时没有属性记录，另由重涂轮 [`follow_anchor`] 跟随或收起。
//!
//! 锁定穿透下 webview 收不到 mouseover，按住 Alt 时 `hit.rs` 在 mousemove 上调 [`show_tip_at_point`]
//! 按坐标立即唤出（不等 350 ms）。
//!
//! 计数徽章也统一走 `#hm-tip`，悬停时暂存原生 `title`，避免重复提示。

use std::cell::Cell;

use wasm_bindgen::JsCast;

use crate::bridge::document;
pub(crate) use crate::tip::follow_anchor;
use crate::tip::{self, add_listener};

pub(crate) fn hide_tip() {
    super::synergy::pool_tooltip::opponent(None);
    tip::hide_tip();
}

thread_local! {
    /// 委托已装（[`install_tips`] 幂等）
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// mouseover / focusin 的处理（捕获阶段）。
fn on_over(ev: web_sys::Event) {
    super::synergy::pool_tooltip::opponent(ev.target().and_then(|target| target.dyn_into().ok()));
    if let Some(target) = tip::tip_target(ev.target()) {
        tip::hover(target);
    }
}

fn on_out(ev: web_sys::Event) {
    let next = ev
        .dyn_ref::<web_sys::MouseEvent>()
        .and_then(web_sys::MouseEvent::related_target)
        .and_then(|target| target.dyn_into().ok());
    super::synergy::pool_tooltip::opponent(next);
    tip::on_out(ev);
}

/// Esc 收起（keydown）。
fn on_keydown(ev: web_sys::Event) {
    let Some(key) = ev.dyn_ref::<web_sys::KeyboardEvent>() else {
        return;
    };
    if key.key() == "Escape" {
        super::synergy::pool_tooltip::close_played();
        super::synergy::pool_tooltip::close_hover();
        hide_tip();
    } else if matches!(key.key().as_str(), "Enter" | " ") {
        let Some(row) = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        else {
            return;
        };
        if row.has_attribute("data-opp-played") || row.has_attribute("data-opp-summoned") {
            ev.prevent_default();
            if !key.repeat() {
                super::synergy::pool_tooltip::click_played(&row);
            }
        }
    }
}

/// 装全局 tooltip 委托。幂等：重复调用只绑一次。
/// 焦点也触发（键盘用户拿得到同一份说明），滚动 / 失焦 / Esc 立即收起。
pub(crate) fn install_tips() {
    if INSTALLED.get() {
        return;
    }
    let (Some(win), Some(doc)) = (web_sys::window(), document()) else {
        return;
    };
    INSTALLED.set(true);
    let doc_target: &web_sys::EventTarget = doc.as_ref();
    let win_target: &web_sys::EventTarget = win.as_ref();
    add_listener(doc_target, "mouseover", true, on_over);
    add_listener(doc_target, "mouseout", true, on_out);
    add_listener(doc_target, "focusin", true, on_over);
    add_listener(doc_target, "focusout", true, on_out);
    add_listener(doc_target, "click", true, |event| {
        if let Some(target) = event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        {
            if super::synergy::pool_tooltip::click_played(&target) {
                tip::hide_tip();
            }
        }
    });
    add_listener(doc_target, "scroll", true, |_| hide_tip());
    add_listener(win_target, "blur", false, |_| hide_tip());
    add_listener(doc_target, "keydown", false, on_keydown);
}

/// 按坐标命中并**立即**显示（无 350 ms 延迟）：锁定穿透时 webview 收不到 mouseover，
/// `hit.rs` 在 mousemove 上判「按住了 Alt」再调这里。返回命中并显示；未命中顺手收起当前 tip。
pub(crate) fn show_tip_at_point(x: f64, y: f64) -> bool {
    let hit = document().and_then(|d| d.element_from_point(x as f32, y as f32));
    super::synergy::pool_tooltip::opponent(hit.clone());
    let Some(target) = tip::tip_target(hit.map(Into::into)) else {
        // A card-image pool can have a valid anchor without a text tooltip.
        tip::hide_tip();
        return false;
    };
    tip::show_now(target);
    true
}
