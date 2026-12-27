//! 局内发现 / 抉择 / 探底贴牌舞台 `#discover-stage`。
//!
//! 在对局内出现 2–4 张居中选择牌时，直接在原位卡牌下方贴附胜率、正负影响差值、「推荐」与「已就绪」条件胶囊；
//! 悬停统计盒即联动高亮记牌器协同牌并展开 `#hm-pool-tooltip` 衍生池。

use hm_contract::types::DiscoverCardVM;
use leptos::prelude::*;
use web_sys::Element;

use super::{dom_el, dom_text, dom_tip, install_stage_style, stage_pos, StageStyle, STAGE_MARGIN};
use crate::overlay::ctx::{use_overlay, OverlayCtx};
use crate::overlay::drag::{bind_stage_drag, StageKey};
use crate::overlay::geometry::{
    arena_draft_stage_pos, arena_draft_stage_rect, overlay_stage_scale,
};
use crate::overlay::layout::{use_viewport, Viewport};
use crate::ui_text;

#[derive(Clone, Debug, PartialEq)]
struct DiscoverSlot {
    entity_id: i64,
    card_id: String,
    name: String,
    best: bool,
    ready_tip: Option<String>,
    sample: Option<(String, bool)>,
    wr_text: Option<String>,
    delta_text: Option<(String, &'static str)>,
    is_global: bool,
}

fn stage_style(ctx: OverlayCtx, vp: Viewport, el: &Element) -> Option<StageStyle> {
    let (saved, font_scale) = ctx.frame.settings.with(|s| {
        s.as_ref().map(|s| {
            (
                s.overlay_pos_discover.clone(),
                overlay_stage_scale(s.overlay_font_scale, s.overlay_scale),
            )
        })
    })?;
    let rect = arena_draft_stage_rect(vp.w, vp.h);
    let saved = stage_pos(el, saved);
    let pos = arena_draft_stage_pos(Some(&saved), &rect, vp.w, vp.h, STAGE_MARGIN);
    Some(StageStyle::new(
        "--discover-font-scale",
        font_scale,
        true,
        &rect,
        pos,
    ))
}

const DISCOVER_MIN_BEST_SAMPLE: i64 = 100;

fn build_slots(ctx: OverlayCtx, cards: &[DiscoverCardVM], lang: &str) -> Vec<DiscoverSlot> {
    let tr = ctx.tr;
    let main_cards: Vec<&DiscoverCardVM> = cards
        .iter()
        .filter(|c| c.assemble_half.is_none() && !c.card_id.is_empty())
        .take(4)
        .collect();
    if main_cards.len() < 2 {
        return Vec::new();
    }
    let eligible = |c: &&DiscoverCardVM| c.wr_n.is_none_or(|n| n >= DISCOVER_MIN_BEST_SAMPLE);
    let eligible_cards: Vec<(usize, &DiscoverCardVM)> = main_cards
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, c)| eligible(c))
        .collect();
    let use_delta = !eligible_cards.is_empty()
        && eligible_cards
            .iter()
            .all(|(_, c)| c.wr_delta.is_some_and(f64::is_finite));
    let has_class_wr = eligible_cards
        .iter()
        .any(|(_, c)| c.arena_drawn_global != Some(true) && c.wr.is_some_and(f64::is_finite));
    let has_global_wr = eligible_cards
        .iter()
        .any(|(_, c)| c.arena_drawn_global == Some(true) && c.wr.is_some_and(f64::is_finite));
    let mixed_raw_scope = !use_delta && has_class_wr && has_global_wr;
    let score_of = |c: &DiscoverCardVM| {
        if use_delta {
            c.wr_delta.filter(|v| v.is_finite())
        } else if mixed_raw_scope && c.arena_drawn_global == Some(true) {
            None
        } else {
            c.wr.filter(|v| v.is_finite())
        }
    };
    let mut best_idx: Option<usize> = None;
    let mut best_val = f64::NEG_INFINITY;
    let mut min_val = f64::INFINITY;
    let mut scored_cnt = 0_usize;
    for (i, c) in &eligible_cards {
        if let Some(s) = score_of(c) {
            scored_cnt += 1;
            if s < min_val {
                min_val = s;
            }
            if s > best_val {
                best_val = s;
                best_idx = Some(*i);
            }
        }
    }
    if scored_cnt < 2 || (best_val - min_val).abs() < 0.05 {
        best_idx = None;
    }
    let slots: Vec<DiscoverSlot> = main_cards
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            let ready_tip = c
                .condition_ready
                .as_ref()
                .map(|t| ui_text::render(tr, t, lang))
                .filter(|s| !s.is_empty());
            let sample = c.wr_n.filter(|&n| n > 0).map(|n| {
                let low = n < DISCOVER_MIN_BEST_SAMPLE;
                let txt = if low {
                    format!("{} {}", tr.get("overlay.discoverLowSample"), n)
                } else {
                    let compact = if n >= 10_000 {
                        format!("{}k", n.saturating_add(500) / 1000)
                    } else if n >= 1_000 {
                        format!("{}k", crate::pages::to_fixed(n as f64 / 1000.0, 1))
                    } else {
                        n.to_string()
                    };
                    tr.fmt("meta.sampleN", &[("n", &compact)])
                };
                (txt, low)
            });
            let wr_text =
                c.wr.filter(|w| w.is_finite())
                    .map(|w| format!("{}%", crate::pages::to_fixed(w, 1)));
            let delta_text = c.wr_delta.filter(|d| d.is_finite()).map(|d| {
                let body = crate::pages::to_fixed(d, 1);
                let cls = if d > 0.05 {
                    "value impact-pos"
                } else if d < -0.05 {
                    "value impact-neg"
                } else {
                    "value impact-mid"
                };
                let signed = if body.starts_with('-') {
                    format!("{body}%")
                } else {
                    format!("+{body}%")
                };
                (signed, cls)
            });
            DiscoverSlot {
                entity_id: c.entity_id,
                card_id: c.card_id.clone(),
                name: c.name.clone(),
                best: best_idx == Some(i),
                ready_tip,
                sample,
                wr_text,
                delta_text,
                is_global: c.arena_drawn_global == Some(true),
            }
        })
        .collect();
    if !slots
        .iter()
        .any(|s| s.wr_text.is_some() || s.delta_text.is_some() || s.ready_tip.is_some())
    {
        return Vec::new();
    }
    slots
}

fn render_slots_dom(host: &Element, ctx: OverlayCtx, slots: &[DiscoverSlot]) {
    host.set_text_content(None);
    if slots.is_empty() {
        let _ = host.remove_attribute("data-count");
        return;
    }
    let _ = host.set_attribute("data-count", &slots.len().to_string());
    let Some(doc) = host.owner_document() else {
        return;
    };
    let tr = ctx.tr;
    let rec_txt = tr.get("arena.offerRecommended");
    let ready_txt = tr.get("overlay.discoverReady");
    let wr_lbl = tr.get("arena.refDrawnWr");
    let delta_lbl = tr.get("arena.readyDeckImpact");
    let global_lbl = tr.get("overlay.mullArenaAllClasses");

    for slot in slots {
        let cls = if slot.best {
            "discover-card-widget discover-offer-best"
        } else {
            "discover-card-widget"
        };
        let Some(widget) = dom_el(&doc, "div", cls) else {
            continue;
        };
        let _ = widget.set_attribute("data-card-id", &slot.card_id);
        let _ = widget.set_attribute("data-entity-id", &slot.entity_id.to_string());
        let _ = widget.set_attribute("data-card-name", &slot.name);
        let _ = widget.set_attribute("data-card-side", "me");

        if slot.best || slot.ready_tip.is_some() {
            if let Some(pills) = dom_el(&doc, "div", "discover-pills") {
                if slot.best {
                    if let Some(b) = dom_text(&doc, "span", "discover-pill best", &rec_txt) {
                        let _ = pills.append_child(&b);
                    }
                }
                if let Some(tip) = &slot.ready_tip {
                    if let Some(r) = dom_text(&doc, "span", "discover-pill ready", &ready_txt) {
                        dom_tip(&r, Some(tip));
                        let _ = pills.append_child(&r);
                    }
                }
                let _ = widget.append_child(&pills);
            }
        }

        let has_stats =
            slot.wr_text.is_some() || slot.delta_text.is_some() || slot.sample.is_some();
        if has_stats {
            if let Some(box_el) = dom_el(&doc, "div", "discover-card-stats") {
                if let Some((sample_txt, low)) = &slot.sample {
                    let hd_cls = if *low {
                        "discover-card-head low"
                    } else {
                        "discover-card-head"
                    };
                    if let Some(hd) = dom_text(&doc, "div", hd_cls, sample_txt) {
                        let _ = box_el.append_child(&hd);
                    }
                }
                let name_txt = if slot.name.is_empty() {
                    &slot.card_id
                } else {
                    &slot.name
                };
                if let Some(nm) = dom_text(&doc, "div", "discover-card-title", name_txt) {
                    let _ = box_el.append_child(&nm);
                }
                if let Some(wr_val) = slot.wr_text.as_deref() {
                    append_stat_row(&doc, &box_el, &wr_lbl, wr_val, "value");
                }
                if let Some((d_val, d_cls)) = &slot.delta_text {
                    append_stat_row(&doc, &box_el, &delta_lbl, d_val, d_cls);
                }
                if slot.is_global {
                    if let Some(sc) = dom_text(&doc, "div", "discover-card-scope", &global_lbl) {
                        let _ = box_el.append_child(&sc);
                    }
                }
                let _ = widget.append_child(&box_el);
            }
        } else if !slot.best && slot.ready_tip.is_none() {
            let _ = widget.set_attribute("aria-hidden", "true");
        }
        let _ = host.append_child(&widget);
    }
}

fn append_stat_row(
    doc: &web_sys::Document,
    parent: &Element,
    label: &str,
    value: &str,
    val_cls: &str,
) {
    let Some(row) = dom_el(doc, "div", "discover-stat") else {
        return;
    };
    if let Some(l) = dom_text(doc, "span", "label", label) {
        let _ = row.append_child(&l);
    }
    if let Some(v) = dom_text(doc, "span", val_cls, value) {
        let _ = row.append_child(&v);
    }
    let _ = parent.append_child(&row);
}

#[component]
pub(crate) fn DiscoverStage() -> AnyView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let solo = ctx.solo.is_some();
    let slots = crate::state::memo(move |_| {
        if solo {
            return Vec::new();
        }
        let enabled = ctx
            .frame
            .settings
            .with(|s| s.as_ref().is_some_and(|s| s.show_discover));
        let in_game = ctx
            .frame
            .game
            .with(|g| g.as_ref().is_some_and(|g| g.in_game))
            && ctx.frame.overlay.with(|o| {
                o.as_ref()
                    .is_none_or(|o| !o.panels.mulligan_stage && !o.trackers_in_background)
            });
        if !enabled || !in_game {
            return Vec::new();
        }
        ctx.frame.lang.with(|lang| {
            ctx.frame.discover.with(|d| {
                d.as_ref()
                    .map_or_else(Vec::new, |d| build_slots(ctx, &d.cards, lang))
            })
        })
    });
    let shown = crate::state::memo(move |_| slots.with(|s| !s.is_empty()));
    let vp = use_viewport();
    let stage_ref = NodeRef::<leptos::html::Div>::new();
    let handle_ref = NodeRef::<leptos::html::Div>::new();
    let opts_ref = NodeRef::<leptos::html::Div>::new();
    install_stage_style(stage_ref, shown, move |el| stage_style(ctx, vp.get(), el));
    if !solo {
        bind_stage_drag(StageKey::Discover, stage_ref, handle_ref);
    }
    crate::state::fx(move |_| {
        let cur = slots.get();
        if let Some(el) = opts_ref.get() {
            let host: Element = el.into();
            render_slots_dom(&host, ctx, &cur);
        }
    });

    view! {
        <div
            id="discover-stage"
            class="discover-stage"
            class:hidden=move || !shown.get()
            aria-hidden=move || if shown.get() { "false" } else { "true" }
            data-card-side="me"
            node_ref=stage_ref
        >
            <div
                class="discover-handle"
                id="discover-handle"
                role="button"
                tabindex="0"
                data-i18n-aria="a11y.dragDiscoverScores"
                aria-label=tr.t("a11y.dragDiscoverScores")
                title=tr.t("a11y.dragDiscoverScores")
                node_ref=handle_ref
            >
                <svg class="ic xs" aria-hidden="true">
                    <use href="#i-drag"></use>
                </svg>
                <span class="handle-label" aria-hidden="true">
                    {tr.t("overlay.handleLabel.discover")}
                </span>
            </div>
            <div id="discover-options" class="discover-options" node_ref=opts_ref></div>
        </div>
    }
    .into_any()
}
