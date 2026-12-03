//! 池浮层的命令式 DOM 渲染、分页哨兵观察器与缺图回退。

use std::cell::Cell;
use std::rc::Rc;

use hm_contract::types::CardLiteVM;
use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{Document, Element};

use super::anchor::AnchorPlacement;
use super::{Group, PlayedContent, StatsDisplay, TooltipState};
use crate::components::card_art_pool_face;

/// 捕获阶段监听容器内 `<img>` 加载失败事件，原地替换为缺图文字节点。
#[inline(never)]
pub(super) fn replace_broken_face_event(ev: web_sys::Event) {
    let Some(img) = ev.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
        return;
    };
    if !img.tag_name().eq_ignore_ascii_case("IMG") {
        return;
    }
    let Some(parent) = img.parent_element() else {
        return;
    };
    let Some(doc) = crate::bridge::document() else {
        return;
    };
    let label = img.get_attribute("alt").unwrap_or_default();
    if let Ok(span) = doc.create_element("span") {
        span.set_class_name("hm-pool-face-missing");
        span.set_text_content(Some(&label));
        let _ = parent.replace_child(&span, &img);
    }
}

const HOVER_PREVIEW_COUNT: usize = 9;
const POOL_PAGE_SIZE: usize = 64;

pub(super) struct PoolPageObserver {
    observer: web_sys::IntersectionObserver,
    _callback: Closure<dyn FnMut(js_sys::Array)>,
}

impl Drop for PoolPageObserver {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

#[inline(never)]
fn apply_anchor(el: &Element, anchor: Option<&AnchorPlacement>, auto_bottom: bool) {
    let Some(el) = el.dyn_ref::<web_sys::HtmlElement>() else {
        return;
    };
    let empty = AnchorPlacement::default();
    let placement = anchor.unwrap_or(&empty);
    for (name, value) in [
        ("left", placement.left.as_str()),
        ("right", placement.right.as_str()),
        ("top", placement.top.as_str()),
        ("--hm-pool-width", placement.width.as_str()),
        ("--hm-pool-height", placement.height.as_str()),
    ] {
        crate::overlay::layout::write_style(el, name, value);
    }
    if auto_bottom {
        crate::overlay::layout::write_style(
            el,
            "bottom",
            if anchor.is_some() { "auto" } else { "" },
        );
    }
}

#[inline(never)]
fn make_face_el(doc: &Document, card_id: &str, label: &str, lang: &str) -> Option<Element> {
    let wrap = doc.create_element("div").ok()?;
    wrap.set_class_name("hm-pool-face");
    if let Some(src) = card_art_pool_face(card_id, lang) {
        let img = doc.create_element("img").ok()?;
        let _ = img.set_attribute("src", &src);
        let _ = img.set_attribute("alt", label);
        let _ = img.set_attribute("loading", "lazy");
        let _ = img.set_attribute("decoding", "async");
        let _ = wrap.append_child(&img);
    } else {
        let span = doc.create_element("span").ok()?;
        span.set_class_name("hm-pool-face-missing");
        span.set_text_content(Some(label));
        let _ = wrap.append_child(&span);
    }
    Some(wrap)
}

#[inline(never)]
fn append_card_dom(
    doc: &Document,
    grid: &Element,
    tr: crate::i18n::Tr,
    card: Option<&CardLiteVM>,
    lang: &str,
    stats_display: Option<StatsDisplay>,
) {
    let Some(card) = card else {
        if let Ok(back) = doc.create_element("div") {
            back.set_class_name("hm-pool-face hm-pool-back");
            let _ = back.set_attribute("aria-hidden", "true");
            let _ = grid.append_child(&back);
        }
        return;
    };
    let cost = card
        .retained_cost
        .or(card.generation_cost)
        .unwrap_or(card.cost);
    let label = format!("{cost} {}", card.name);
    let Some(art) = make_face_el(doc, &card.card_id, &label, lang) else {
        return;
    };
    let cost_annotation = card
        .retained_cost
        .map(|cost| tr.fmt("pop.retainedHandCost", &[("n", &cost.to_string())]))
        .or_else(|| {
            card.generation_cost
                .map(|cost| tr.fmt("pop.generatedHandCost", &[("n", &cost.to_string())]))
        })
        .or_else(|| {
            card.generation_discount
                .map(|amount| tr.fmt("pop.generatedDiscount", &[("n", &amount.to_string())]))
        });
    let stat_bonus = (|| {
        let ([attack, health], full_label, bonus_label) = if let Some(bonus) = card.finale_bonus {
            (
                bonus,
                "pop.finaleGeneratedStats",
                "pop.finaleGeneratedBonus",
            )
        } else {
            (
                card.generation_stat_bonus?,
                "pop.generatedStats",
                "pop.generatedBonus",
            )
        };
        let bonus = format!("{attack:+}/{health:+}");
        let base = card.attack.zip(card.health);
        Some(match base {
            Some((a, h)) => {
                let stats = format!("{}/{}", a.saturating_add(attack), h.saturating_add(health));
                tr.fmt(full_label, &[("bonus", &bonus), ("stats", &stats)])
            }
            None => tr.fmt(bonus_label, &[("bonus", &bonus)]),
        })
    })();
    let stats = stats_display.and_then(|display| match (card.attack, card.health) {
        (Some(attack), Some(health)) => Some(format!("{attack}/{health}")),
        (Some(attack), None) => Some(tr.fmt("pop.summonAttackOnly", &[("n", &attack.to_string())])),
        (None, Some(health)) => Some(tr.fmt("pop.summonHealthOnly", &[("n", &health.to_string())])),
        (None, None) if display == StatsDisplay::OnSummon => Some(tr.get("pop.summonStatsUnknown")),
        (None, None) => None,
    });
    let uncertainty = (card.unconfirmed_self_candidate == Some(true))
        .then(|| tr.get("pop.unconfirmedSelfCandidate"));
    if cost_annotation.is_some() || stat_bonus.is_some() || stats.is_some() || uncertainty.is_some()
    {
        if let Ok(wrap) = doc.create_element("div") {
            wrap.set_class_name("hm-pool-summon");
            if let Some(display) =
                stats_display.filter(|_| card.attack.is_some() || card.health.is_some())
            {
                let tip_key = match display {
                    StatsDisplay::OnSummon => "pop.summonStatsAtCreation",
                    StatsDisplay::OnTransform => "pop.transformStatsAtChange",
                };
                let _ = wrap.set_attribute("data-tip", &tr.get(tip_key));
            }
            let _ = wrap.append_child(&art);
            for label in cost_annotation
                .iter()
                .chain(&stat_bonus)
                .chain(&stats)
                .chain(&uncertainty)
            {
                if let Ok(span) = doc.create_element("span") {
                    span.set_class_name("hm-pool-summon-stats");
                    span.set_text_content(Some(label));
                    let _ = wrap.append_child(&span);
                }
            }
            let _ = grid.append_child(&wrap);
        }
    } else {
        let _ = grid.append_child(&art);
    }
}

#[inline(never)]
fn append_group_dom(
    doc: &Document,
    parent: &Element,
    observers: &mut Vec<PoolPageObserver>,
    tr: crate::i18n::Tr,
    lang: &str,
    group: &Group,
    expanded: bool,
) {
    let Ok(section) = doc.create_element("section") else {
        return;
    };
    if group.highlight {
        section.set_class_name("hm-pool-synergy");
    }
    let count = group.cards.len().saturating_add(group.unknown);
    if let (Ok(header), Ok(heading_el)) = (doc.create_element("header"), doc.create_element("div"))
    {
        header.set_class_name("hm-pool-header");
        heading_el.set_class_name("hm-pool-heading");
        let heading = if count > 0 {
            format!("{} · {count}", group.label)
        } else {
            group.label.clone()
        };
        heading_el.set_text_content(Some(&heading));
        let _ = header.append_child(&heading_el);
        let _ = section.append_child(&header);
    }
    if count > 0 {
        if let Ok(grid) = doc.create_element("div") {
            grid.set_class_name("hm-pool-grid");
            let initial = if expanded {
                count.min(POOL_PAGE_SIZE)
            } else {
                count.min(HOVER_PREVIEW_COUNT)
            };
            for i in 0..initial {
                append_card_dom(
                    doc,
                    &grid,
                    tr,
                    group.cards.get(i),
                    lang,
                    group.stats_display,
                );
            }
            let _ = section.append_child(&grid);
            if expanded && count > initial {
                attach_page_sentinel(doc, &section, &grid, observers, tr, lang, group);
            }
        }
    }
    let _ = parent.append_child(&section);
}

#[inline(never)]
fn attach_page_sentinel(
    doc: &Document,
    section: &Element,
    grid: &Element,
    observers: &mut Vec<PoolPageObserver>,
    tr: crate::i18n::Tr,
    lang: &str,
    group: &Group,
) {
    let count = group.cards.len().saturating_add(group.unknown);
    let initial = count.min(POOL_PAGE_SIZE);
    let Ok(sentinel) = doc.create_element("div") else {
        return;
    };
    let _ = sentinel.set_attribute("aria-hidden", "true");
    sentinel.set_class_name("hm-pool-page-sentinel");
    let _ = section.append_child(&sentinel);

    let shown = Rc::new(Cell::new(initial));
    let cards = Rc::new(group.cards.clone());
    let grid_cb = grid.clone();
    let sentinel_cb = sentinel.clone();
    let lang_cb = lang.to_owned();
    let stats_display = group.stats_display;
    let callback = Closure::<dyn FnMut(js_sys::Array)>::new(move |entries: js_sys::Array| {
        let hit = entries.iter().any(|entry| {
            entry
                .unchecked_into::<web_sys::IntersectionObserverEntry>()
                .is_intersecting()
        });
        if !hit {
            return;
        }
        let start = shown.get();
        if start >= count {
            return;
        }
        let end = start.saturating_add(POOL_PAGE_SIZE).min(count);
        shown.set(end);
        if let Some(doc) = crate::bridge::document() {
            for i in start..end {
                append_card_dom(&doc, &grid_cb, tr, cards.get(i), &lang_cb, stats_display);
            }
        }
        if end >= count {
            let _ = sentinel_cb.set_attribute("hidden", "");
        }
    });
    if let Ok(observer) = web_sys::IntersectionObserver::new(callback.as_ref().unchecked_ref()) {
        observer.observe(&sentinel);
        observers.push(PoolPageObserver {
            observer,
            _callback: callback,
        });
    } else {
        for i in initial..count {
            append_card_dom(doc, grid, tr, group.cards.get(i), lang, stats_display);
        }
        let _ = sentinel.set_attribute("hidden", "");
    }
}

#[inline(never)]
fn scroll_hint_text(s: &TooltipState) -> Option<String> {
    let has_cards = |groups: &[Group]| {
        groups
            .iter()
            .any(|group| !group.cards.is_empty() || group.unknown > 0)
    };
    if !has_cards(&s.opp) && !has_cards(&s.hover) {
        return None;
    }
    let binding = s
        .ctx
        .frame
        .settings
        .with_untracked(|settings| settings.as_ref().map(|v| v.pool_scroll_binding.clone()))
        .unwrap_or_else(hm_contract::hotkey::default_pool_hold);
    if binding.is_empty() {
        return None;
    }
    let key = match binding.as_str() {
        "MouseMiddle" => s.ctx.tr.get("pop.poolMouseMiddle"),
        "Mouse4" => s.ctx.tr.get("pop.poolMouse4"),
        "Mouse5" => s.ctx.tr.get("pop.poolMouse5"),
        _ => binding,
    };
    Some(s.ctx.tr.fmt("pop.poolScrollHint", &[("key", &key)]))
}

#[inline(never)]
pub(super) fn update_hover_style(s: &TooltipState) {
    let Some(el) = s.hover_el.as_ref() else {
        return;
    };
    let anchor = if s.opp.is_empty() {
        s.native_anchor.as_ref()
    } else {
        s.opp_anchor.as_ref()
    };
    apply_anchor(el, anchor, true);
}

#[inline(never)]
pub(super) fn render_hover_dom(s: &mut TooltipState) {
    let Some(el) = s.hover_el.clone() else { return };
    let visible = s.hover_visible();
    if visible {
        let _ = el.remove_attribute("hidden");
    } else {
        let _ = el.set_attribute("hidden", "");
    }
    if visible && s.hold_active {
        let _ = el.set_attribute("data-scroll", "1");
    } else {
        let _ = el.remove_attribute("data-scroll");
    }
    update_hover_style(s);
    s.hover_observers.clear();
    el.set_text_content(None);
    if !visible {
        return;
    }
    let Some(doc) = crate::bridge::document() else {
        return;
    };
    if let Ok(header) = doc.create_element("header") {
        header.set_class_name("hm-hover-pool-controls");
        if let Some(hint) = scroll_hint_text(s) {
            if let Ok(span) = doc.create_element("span") {
                span.set_text_content(Some(&hint));
                let _ = header.append_child(&span);
            }
        }
        if let Ok(btn) = doc.create_element("button") {
            let _ = btn.set_attribute("type", "button");
            let _ = btn.set_attribute("aria-label", &s.ctx.tr.get("pop.playedPoolClose"));
            if !s.hold_active {
                let _ = btn.set_attribute("hidden", "");
            }
            btn.set_text_content(Some("×"));
            let _ = btn.add_event_listener_with_callback(
                "click",
                s.hover_close_cb.as_ref().unchecked_ref(),
            );
            let _ = header.append_child(&btn);
        }
        let _ = el.append_child(&header);
    }
    let lang = s.ctx.frame.lang.get_untracked();
    let groups_list: Vec<Group> = if !s.opp.is_empty() {
        s.opp.clone()
    } else {
        s.hover.clone()
    };
    let paired = groups_list.len() == 2
        && groups_list
            .iter()
            .all(|group| group.cards.len().saturating_add(group.unknown) == 1);
    let _ = el.toggle_attribute_with_force("data-paired", paired);
    for group in &groups_list {
        append_group_dom(
            &doc,
            &el,
            &mut s.hover_observers,
            s.ctx.tr,
            &lang,
            group,
            s.hold_active,
        );
    }
}

#[inline(never)]
pub(super) fn update_played_style(s: &TooltipState) {
    let Some(el) = s.played_el.as_ref() else {
        return;
    };
    apply_anchor(el, s.played_anchor.as_ref(), false);
}

#[inline(never)]
pub(super) fn render_played_dom(s: &mut TooltipState) {
    let Some(panel) = s.played.clone() else {
        s.played_shown_request = None;
        s.played_observers.clear();
        if let Some(el) = s.played_el.take() {
            el.remove();
        }
        return;
    };
    if s.played_shown_request == Some(panel.request) && s.played_el.is_some() {
        update_played_style(s);
        render_played_results(s);
        return;
    }
    s.played_observers.clear();
    if let Some(old) = s.played_el.take() {
        old.remove();
    }
    let Some(doc) = crate::bridge::document() else {
        return;
    };
    let Ok(aside) = doc.create_element("aside") else {
        return;
    };
    aside.set_id("hm-played-pool");
    let _ = aside.set_attribute("data-played-request", &panel.request.to_string());
    let _ = aside.set_attribute("aria-label", &panel.name);
    let _ = aside.add_event_listener_with_callback_and_bool(
        "error",
        s.error_cb.as_ref().unchecked_ref(),
        true,
    );
    if let Ok(head) = doc.create_element("header") {
        head.set_class_name("hm-played-pool-head");
        if let Ok(title) = doc.create_element("strong") {
            title.set_text_content(Some(&panel.name));
            let _ = head.append_child(&title);
        }
        if let Ok(btn) = doc.create_element("button") {
            let _ = btn.set_attribute("type", "button");
            let _ = btn.set_attribute("aria-label", &s.ctx.tr.get("pop.playedPoolClose"));
            btn.set_text_content(Some("×"));
            let _ = btn.add_event_listener_with_callback(
                "click",
                s.played_close_cb.as_ref().unchecked_ref(),
            );
            let _ = head.append_child(&btn);
        }
        let _ = aside.append_child(&head);
    }
    let lang = s.ctx.frame.lang.get_untracked();
    if let (Ok(content), Ok(source_el), Ok(results_el)) = (
        doc.create_element("div"),
        doc.create_element("div"),
        doc.create_element("div"),
    ) {
        content.set_class_name("hm-played-pool-content");
        source_el.set_class_name("hm-played-pool-source");
        results_el.set_class_name("hm-played-pool-results");
        if let Some(face_el) = make_face_el(&doc, &panel.card_id, &panel.name, &lang) {
            let _ = source_el.append_child(&face_el);
        }
        let _ = content.append_child(&source_el);
        let _ = content.append_child(&results_el);
        let _ = aside.append_child(&content);
    }
    let inserted = s.hover_el.as_ref().and_then(|hover| {
        let parent = hover.parent_node()?;
        parent
            .insert_before(&aside, hover.next_sibling().as_ref())
            .ok()
    });
    if inserted.is_none() {
        if let Some(body) = doc.body() {
            let _ = body.append_child(&aside);
        }
    }
    s.played_el = Some(aside);
    s.played_shown_request = Some(panel.request);
    update_played_style(s);
    render_played_results(s);
}

#[inline(never)]
pub(super) fn render_played_results(s: &mut TooltipState) {
    let Some(aside) = s.played_el.as_ref() else {
        return;
    };
    let Ok(Some(results_el)) = aside.query_selector(".hm-played-pool-results") else {
        return;
    };
    let Some(doc) = crate::bridge::document() else {
        return;
    };
    s.played_observers.clear();
    results_el.set_text_content(None);
    let tr = s.ctx.tr;
    let lang = s.ctx.frame.lang.get_untracked();
    let (status, groups_list): (Option<String>, Vec<Group>) = match &s.played_content {
        PlayedContent::Loading => (Some(tr.get("pop.playedPoolLoading")), Vec::new()),
        PlayedContent::Unavailable => (Some(tr.get("pop.playedPoolUnavailable")), Vec::new()),
        PlayedContent::Ready(groups) if groups.is_empty() => {
            (Some(tr.get("pop.playedPoolEmpty")), Vec::new())
        }
        PlayedContent::Ready(groups) => (None, groups.clone()),
    };
    if let Some(text) = status {
        if let Ok(status_el) = doc.create_element("div") {
            status_el.set_class_name("hm-played-pool-status");
            let _ = status_el.set_attribute("role", "status");
            status_el.set_text_content(Some(&text));
            let _ = results_el.append_child(&status_el);
        }
    }
    for group in &groups_list {
        append_group_dom(
            &doc,
            &results_el,
            &mut s.played_observers,
            tr,
            &lang,
            group,
            true,
        );
    }
}
