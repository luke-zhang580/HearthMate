//! 悬浮层自绘 tooltip `#hm-tip`：模板、落位、350 ms 计时、原生 `title` 暂存与锚点属性观察在两窗共用的
//! [`crate::tip`]，这里只挂悬浮层的监听（焦点也触发，滚动 / 失焦 / Esc 立即收起）。悬浮层不做主窗的 `dialog:modal`
//! 判定；锚点整个被带键 `<For>` 挪位 / 摘掉时没有属性记录，另由重涂轮 [`follow_anchor`] 跟随或收起。
//!
//! 锁定穿透下 webview 收不到 mouseover，按住 Alt 时 `hit.rs` 在 mousemove 上调 [`show_tip_at_point`]
//! 按坐标立即唤出（不等 350 ms）。
//!
//! 计数徽章也统一走 `#hm-tip`，悬停时暂存原生 `title`，避免重复提示。

use std::cell::{Cell, RefCell};
use std::time::Duration;

use hm_contract::counters_ui::{
    counter_side_available, side_label_key, vis_label_key, COUNTER_VIS_OPTIONS,
};
use hm_contract::ipc::CounterSide;
use hm_contract::types::{CounterVis, SpecialCounterId};
use leptos::prelude::{Set, WithUntracked};
use wasm_bindgen::JsCast;

use super::ctx::OverlayCtx;
use crate::bridge::document;
pub(crate) use crate::tip::follow_anchor;
use crate::tip::{self, add_listener};

/// 长卡名悬停满 200 ms 后平滑左滚露出全文，领先于溢出提示且快速扫过列表不乱晃。
const MARQUEE_DELAY_MS: u64 = 200;

fn clear_hover_highlights() {
    if let Some(ctx) = TIP_CTX.with_borrow(|c| *c) {
        if ctx
            .ui
            .arena_stage_hover
            .try_with_untracked(Option::is_some)
            .unwrap_or(false)
        {
            ctx.ui.arena_stage_hover.try_set(None);
        }
        if ctx
            .ui
            .bpo_hover_entity
            .try_with_untracked(Option::is_some)
            .unwrap_or(false)
        {
            ctx.ui.bpo_hover_entity.try_set(None);
        }
    }
}

pub(crate) fn hide_tip() {
    close_counter_menu();
    clear_hover_highlights();
    sync_row_marquee(None);
    super::synergy::pool_tooltip::opponent(None);
    tip::hide_tip();
}

/// 宿主 `OVERLAY_CURSOR_LEAVE` 离开命中矩形时的清理：保留已打开的 `#counter-ctx-menu`（避免边缘首帧竞态误关），
/// 同时收起跑马灯、池悬停、文字气泡与竞技场/入场序双向高亮。
pub(crate) fn on_cursor_leave() {
    clear_hover_highlights();
    sync_row_marquee(None);
    super::synergy::pool_tooltip::opponent(None);
    tip::hide_tip();
}

/// 退出 Alt 窥视：解锁态完全不动当前悬停浮窗/跑马灯；锁定态若指针正停在直达可交互面板或池浮窗上，
/// 保留池浮窗与跑马灯，仅收起非直达元素（锁标、血条等）的文字气泡。
pub(crate) fn end_alt_peek(pointer: Option<(f64, f64)>) {
    if !super::layout::locked_now() {
        return;
    }
    let hit = document().and_then(|d| {
        pointer
            .and_then(|(x, y)| d.element_from_point(x as f32, y as f32))
            .or_else(|| {
                d.query_selector(
                    ".row:hover, .ohm-chip:hover, .mulligan-card-widget:hover, .arena-draft-card-stats:hover, [data-counter-pool='1']:hover, #hm-pool-tooltip:hover",
                )
                .ok()
                .flatten()
            })
    });
    let on_direct = hit.as_ref().is_some_and(|el| {
        el.closest(hm_contract::overlay::OVERLAY_RECT_SEL_LOCKED)
            .ok()
            .flatten()
            .is_some()
            || el.closest("#hm-pool-tooltip").ok().flatten().is_some()
    });
    if on_direct {
        if hit
            .as_ref()
            .is_some_and(|el| el.closest(".lock-badge").ok().flatten().is_some())
        {
            tip::hide_tip();
        }
        return;
    }
    hide_tip();
}

thread_local! {
    /// 委托已装（[`install_tips`] 幂等）
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    static TIP_CTX: RefCell<Option<OverlayCtx>> = const { RefCell::new(None) };
    static MARQUEE_ROW: RefCell<Option<web_sys::Element>> = const { RefCell::new(None) };
    static MARQUEE_TIMER: Cell<Option<crate::timers::Timer>> = const { Cell::new(None) };
}

fn counter_menu_open() -> bool {
    document()
        .and_then(|d| d.get_element_by_id("counter-ctx-menu"))
        .is_some_and(|m| !m.has_attribute("hidden"))
}

fn close_counter_menu() {
    if let Some(menu) = document().and_then(|d| d.get_element_by_id("counter-ctx-menu")) {
        let _ = menu.set_attribute("hidden", "");
        menu.set_text_content(None);
    }
}

fn move_counter_menu_focus(key: &str) -> bool {
    let Some(menu) = document()
        .and_then(|d| d.get_element_by_id("counter-ctx-menu"))
        .filter(|m| !m.has_attribute("hidden"))
    else {
        return false;
    };
    let Ok(list) = menu.query_selector_all("[role='menuitemradio']") else {
        return false;
    };
    let len = list.length();
    if len == 0 {
        return false;
    }
    let active = document().and_then(|d| d.active_element());
    let cur = (0..len).find(|&i| {
        list.item(i)
            .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|el| active.as_ref() == Some(&el))
    });
    let next = match key {
        "ArrowDown" => cur.map_or(0, |i| (i + 1) % len),
        "ArrowUp" => cur.map_or(len - 1, |i| (i + len - 1) % len),
        "Home" => 0,
        "End" => len - 1,
        _ => return false,
    };
    if let Some(html) = list
        .item(next)
        .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
    {
        crate::pages::focus_no_scroll(&html);
    }
    true
}

#[inline(never)]
fn open_counter_menu(badge: &web_sys::Element, x: f64, y: f64) -> bool {
    let Some(ctx) = TIP_CTX.with_borrow(|c| *c) else {
        return false;
    };
    let Some(id) = badge
        .get_attribute("data-counter")
        .and_then(|k| SpecialCounterId::from_key(&k))
    else {
        return false;
    };
    let raw_side = if badge.get_attribute("data-counter-side").as_deref() == Some("opp")
        || badge.closest("#opp-counters").ok().flatten().is_some()
    {
        CounterSide::Opp
    } else {
        CounterSide::Mine
    };
    let side = if counter_side_available(id, raw_side) {
        raw_side
    } else {
        CounterSide::Mine
    };
    let (Some(doc), Some(menu)) = (
        document(),
        document().and_then(|d| d.get_element_by_id("counter-ctx-menu")),
    ) else {
        return false;
    };
    let side_s = match side {
        CounterSide::Mine => "mine",
        CounterSide::Opp => "opp",
    };
    let cur_vis = ctx.state.with_untracked(|s| {
        match s
            .as_ref()
            .and_then(|s| s.counter_modes_raw.get(id.as_str()))
            .and_then(|v| v.get(side_s))
            .and_then(|v| v.as_str())
        {
            Some("always") => CounterVis::Always,
            Some("never") => CounterVis::Never,
            _ => CounterVis::Auto,
        }
    });
    let dict = ctx.tr.now();
    menu.set_text_content(None);
    let label_txt = badge
        .query_selector(".counter-label")
        .ok()
        .flatten()
        .and_then(|el| el.text_content())
        .unwrap_or_default();
    if let Ok(hd) = doc.create_element("div") {
        hd.set_class_name("ctx-hd");
        hd.set_text_content(Some(&format!(
            "{} ({})",
            label_txt,
            dict.text(side_label_key(side))
        )));
        let _ = menu.append_child(&hd);
    }
    for vis in COUNTER_VIS_OPTIONS {
        let Ok(btn) = doc.create_element("button") else {
            continue;
        };
        let on = vis == cur_vis;
        btn.set_class_name(if on { "ctx-item on" } else { "ctx-item" });
        let _ = btn.set_attribute("type", "button");
        let _ = btn.set_attribute("role", "menuitemradio");
        let _ = btn.set_attribute("aria-checked", if on { "true" } else { "false" });
        let _ = btn.set_attribute("data-ctx-counter", id.as_str());
        let _ = btn.set_attribute("data-ctx-side", side_s);
        let _ = btn.set_attribute("data-ctx-vis", vis.as_str());
        btn.set_text_content(Some(&dict.text(vis_label_key(vis))));
        let _ = menu.append_child(&btn);
    }
    let _ = menu.remove_attribute("hidden");
    if let Some(html_el) = menu.dyn_ref::<web_sys::HtmlElement>() {
        let root = doc.document_element();
        let vw = root
            .as_ref()
            .map_or(1920.0, |r| f64::from(r.client_width()));
        let vh = root
            .as_ref()
            .map_or(1080.0, |r| f64::from(r.client_height()));
        let mw = f64::from(html_el.offset_width()).max(132.0);
        let mh = f64::from(html_el.offset_height()).max(60.0);
        let left = x.min((vw - mw - 8.0).max(8.0)).max(8.0);
        let top = y.min((vh - mh - 8.0).max(8.0)).max(8.0);
        let style = html_el.style();
        let _ = style.set_property("left", &super::layout::px(left));
        let _ = style.set_property("top", &super::layout::px(top));
    }
    if let Some(focus_el) = menu
        .query_selector(".ctx-item[aria-checked='true'], .ctx-item")
        .ok()
        .flatten()
        .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
    {
        crate::pages::focus_no_scroll(&focus_el);
    }
    super::hit::flush_rects_now();
    true
}

#[inline(never)]
fn apply_counter_menu_click(item: &web_sys::Element) -> bool {
    let Some(ctx) = TIP_CTX.with_borrow(|c| *c) else {
        return false;
    };
    let Some(id) = item
        .get_attribute("data-ctx-counter")
        .and_then(|k| SpecialCounterId::from_key(&k))
    else {
        return false;
    };
    let side = if item.get_attribute("data-ctx-side").as_deref() == Some("opp") {
        CounterSide::Opp
    } else {
        CounterSide::Mine
    };
    let vis = match item.get_attribute("data-ctx-vis").as_deref() {
        Some("always") => CounterVis::Always,
        Some("never") => CounterVis::Never,
        _ => CounterVis::Auto,
    };
    let mut modes = ctx.state.with_untracked(|s| {
        s.as_ref()
            .map(|s| (*s.counter_modes_raw).clone())
            .unwrap_or_default()
    });
    let prev = modes.get(id.as_str());
    let mut mine = prev
        .and_then(|v| v.get("mine"))
        .and_then(|v| v.as_str())
        .unwrap_or("auto");
    let mut opp = prev
        .and_then(|v| v.get("opp"))
        .and_then(|v| v.as_str())
        .unwrap_or("auto");
    match side {
        CounterSide::Mine => mine = vis.as_str(),
        CounterSide::Opp if counter_side_available(id, CounterSide::Opp) => opp = vis.as_str(),
        CounterSide::Opp => {}
    }
    if mine == "auto" && opp == "auto" {
        modes.remove(id.as_str());
    } else {
        let mut pair = serde_json::Map::with_capacity(2);
        pair.insert(
            "mine".to_owned(),
            serde_json::Value::String(mine.to_owned()),
        );
        pair.insert("opp".to_owned(), serde_json::Value::String(opp.to_owned()));
        modes.insert(id.as_str().to_owned(), serde_json::Value::Object(pair));
    }
    super::tools::set_setting_one("counterModes", serde_json::Value::Object(modes));
    close_counter_menu();
    true
}

fn on_counter_art_media(ev: web_sys::Event) {
    let Some(el) = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .filter(|e| e.class_list().contains("counter-art"))
    else {
        return;
    };
    if ev.type_() == "error" {
        let _ = el.set_attribute("hidden", "");
    } else if !el.get_attribute("src").unwrap_or_default().is_empty() {
        let _ = el.remove_attribute("hidden");
    }
}

fn clear_marquee_el(row: &web_sys::Element) {
    if let Some(name) = row
        .query_selector(".name")
        .ok()
        .flatten()
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
    {
        let _ = name.class_list().remove_1("name-scroll");
        let _ = name.style().remove_property("--hm-marquee-x");
        let _ = name.style().remove_property("--hm-marquee-dur");
    }
}

fn sync_row_marquee(hit: Option<&web_sys::Element>) {
    let next_row = hit.and_then(|el| el.closest(".row").ok().flatten());
    let unchanged = MARQUEE_ROW.with_borrow(|cur| cur.as_ref() == next_row.as_ref());
    if unchanged {
        return;
    }
    if let Some(timer) = MARQUEE_TIMER.take() {
        timer.clear();
    }
    if let Some(prev) = MARQUEE_ROW.with_borrow_mut(|cur| cur.replace_with(&next_row)) {
        clear_marquee_el(&prev);
    }
    let Some(row) = next_row else {
        return;
    };
    let armed = crate::timers::timeout(
        move || {
            MARQUEE_TIMER.set(None);
            if !row.is_connected() {
                return;
            }
            let Some(name) = row
                .query_selector(".name")
                .ok()
                .flatten()
                .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
            else {
                return;
            };
            let overflow = name.scroll_width() - name.client_width();
            if overflow > 2 {
                let dur = overflow.saturating_mul(6).max(300);
                let _ = name
                    .style()
                    .set_property("--hm-marquee-x", &format!("-{overflow}px"));
                let _ = name
                    .style()
                    .set_property("--hm-marquee-dur", &format!("{dur}ms"));
                let _ = name.class_list().add_1("name-scroll");
            }
        },
        Duration::from_millis(MARQUEE_DELAY_MS),
    );
    if let Some(t) = armed {
        MARQUEE_TIMER.set(Some(t));
    }
}

trait OptionReplaceExt<T: Clone> {
    fn replace_with(&mut self, next: &Option<T>) -> Option<T>;
}

impl<T: Clone> OptionReplaceExt<T> for Option<T> {
    fn replace_with(&mut self, next: &Option<T>) -> Option<T> {
        std::mem::replace(self, next.clone())
    }
}

/// mouseover / focusin 的处理（捕获阶段）。
fn on_over(ev: web_sys::Event) {
    if counter_menu_open() {
        return;
    }
    let hit = ev
        .target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok());
    sync_row_marquee(hit.as_ref());
    super::synergy::pool_tooltip::opponent(hit);
    if let Some(target) = tip::tip_target(ev.target()) {
        if super::synergy::pool_tooltip::suppresses_tip(&target) {
            tip::suppress_on(target);
        } else {
            tip::hover(target);
        }
    }
}

fn on_out(ev: web_sys::Event) {
    let next = ev
        .dyn_ref::<web_sys::MouseEvent>()
        .and_then(web_sys::MouseEvent::related_target)
        .or_else(|| {
            ev.dyn_ref::<web_sys::FocusEvent>()
                .and_then(web_sys::FocusEvent::related_target)
        })
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok());
    sync_row_marquee(next.as_ref());
    super::synergy::pool_tooltip::opponent(next);
    tip::on_out(ev);
}

/// Esc / Backspace / Enter / Space 键盘交互（keydown）。
fn on_keydown(ev: web_sys::Event) {
    let Some(key) = ev.dyn_ref::<web_sys::KeyboardEvent>() else {
        return;
    };
    let k = key.key();
    if k == "Escape" {
        close_counter_menu();
        if let Some(ctx) = TIP_CTX.with_borrow(|c| *c) {
            super::tools::close_tool_pops(ctx);
        }
        super::legend::hide_legend();
        if super::synergy::pool_tooltip::handle_dom_escape(key.repeat()) {
            ev.prevent_default();
            return;
        }
        hide_tip();
    } else if matches!(k.as_str(), "ArrowDown" | "ArrowUp" | "Home" | "End")
        && move_counter_menu_focus(&k)
    {
        ev.prevent_default();
    } else if k == "Backspace" {
        let is_editable = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|el| {
                matches!(
                    el.tag_name().to_ascii_uppercase().as_str(),
                    "INPUT" | "TEXTAREA" | "SELECT"
                )
            });
        if !is_editable && super::synergy::pool_tooltip::pop_pool_drill() {
            ev.prevent_default();
        }
    } else if matches!(k.as_str(), "Enter" | " ") {
        let Some(target) = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        else {
            return;
        };
        if !key.repeat() {
            if target.closest("#hm-pool-tooltip").ok().flatten().is_some() {
                if !target.tag_name().eq_ignore_ascii_case("BUTTON")
                    && super::synergy::pool_tooltip::activate_pool_card_key(&target)
                {
                    ev.prevent_default();
                    tip::hide_tip();
                }
            } else if super::synergy::pool_tooltip::click_played_key(&target) {
                ev.prevent_default();
                tip::hide_tip();
            }
        } else if super::synergy::pool_tooltip::is_pinnable_target(&target) {
            ev.prevent_default();
        }
    }
}

/// 装全局 tooltip 与计数徽章右键快捷菜单委托。幂等：重复调用只绑一次。
/// 焦点也触发（键盘用户拿得到同一份说明），滚动 / 失焦 / Esc 立即收起。
pub(crate) fn install_tips() {
    let ctx = super::ctx::use_overlay();
    TIP_CTX.with_borrow_mut(|slot| *slot = Some(ctx));
    if INSTALLED.get() {
        return;
    }
    let (Some(win), Some(doc)) = (web_sys::window(), document()) else {
        return;
    };
    INSTALLED.set(true);
    tip::set_inert(super::synergy::pool_tooltip::suppresses_tip);
    let doc_target: &web_sys::EventTarget = doc.as_ref();
    let win_target: &web_sys::EventTarget = win.as_ref();
    add_listener(doc_target, "mouseover", true, on_over);
    add_listener(doc_target, "mouseout", true, on_out);
    add_listener(doc_target, "focusin", true, on_over);
    add_listener(doc_target, "focusout", true, on_out);
    add_listener(doc_target, "load", true, on_counter_art_media);
    add_listener(doc_target, "error", true, on_counter_art_media);
    add_listener(doc_target, "click", true, |event| {
        if let Some(target) = event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        {
            if let Some(item) = target.closest("[data-ctx-counter]").ok().flatten() {
                event.prevent_default();
                event.stop_propagation();
                let _ = apply_counter_menu_click(&item);
                return;
            }
            if target.closest("#counter-ctx-menu").ok().flatten().is_none() {
                close_counter_menu();
            }
            if super::synergy::pool_tooltip::click_played(&target) {
                tip::hide_tip();
            }
        }
    });
    add_listener(doc_target, "contextmenu", false, |event| {
        let target_el = event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
        if let Some(badge) = target_el
            .as_ref()
            .and_then(|el| el.closest("[data-counter]").ok().flatten())
        {
            if let Some(me) = event.dyn_ref::<web_sys::MouseEvent>() {
                event.prevent_default();
                event.stop_propagation();
                super::synergy::pool_tooltip::close_played();
                super::synergy::pool_tooltip::close_hover();
                tip::hide_tip();
                let _ =
                    open_counter_menu(&badge, f64::from(me.client_x()), f64::from(me.client_y()));
                return;
            }
        }
        close_counter_menu();
        let in_bg_pool =
            target_el.is_some_and(|el| el.closest(".bg-pool-block").ok().flatten().is_some());
        if !in_bg_pool {
            if super::synergy::pool_tooltip::has_pinned_pool() {
                event.prevent_default();
                super::synergy::pool_tooltip::close_played();
            }
            super::synergy::pool_tooltip::close_hover();
            tip::hide_tip();
        }
    });
    add_listener(doc_target, "scroll", true, |ev| {
        close_counter_menu();
        let inside_pool = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|el| el.closest("#hm-pool-tooltip").ok().flatten().is_some());
        if !inside_pool {
            super::synergy::pool_tooltip::opponent(None);
            super::hit::opponent_body_scrolled();
            tip::hide_tip();
        }
    });
    add_listener(win_target, "blur", false, |_| {
        close_counter_menu();
        hide_tip();
    });
    add_listener(doc_target, "keydown", false, on_keydown);
}

/// 按坐标命中并**立即**显示（无 350 ms 延迟）：锁定穿透时 webview 收不到 mouseover，
/// `hit.rs` 在 mousemove 上判「按住了 Alt」再调这里。返回命中并显示；未命中顺手收起当前 tip。
pub(crate) fn show_tip_at_point(x: f64, y: f64) -> bool {
    if counter_menu_open() {
        return false;
    }
    let hit = document().and_then(|d| d.element_from_point(x as f32, y as f32));
    super::synergy::pool_tooltip::opponent(hit.clone());
    let Some(target) = tip::tip_target(hit.map(Into::into)) else {
        // 卡图候选池可能有合法锚点但不带文字 tooltip。
        tip::hide_tip();
        return false;
    };
    if super::synergy::pool_tooltip::suppresses_tip(&target) {
        tip::suppress_on(target);
        return false;
    }
    tip::show_now(target);
    true
}
