//! 池浮层（`#hm-pool-tooltip` / `#hm-played-pool`）状态与生命周期协调；
//! 分组组装、锚点定位、异步拉取与命令式 DOM 渲染分别位于 `pool_tooltip/{groups,anchor,fetch,dom}.rs`。

use std::cell::RefCell;

use hm_contract::types::{CardDetailVM, CardLiteVM, CardQueryContext, MatchSide, PossibleCardVM};
use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::Element;

use super::OverlayCtx;

mod anchor;
mod dom;
mod fetch;
mod groups;

use anchor::{anchor_style, native_anchor_style, played_anchor_style, AnchorPlacement};
use dom::{
    render_hover_dom, render_played_dom, replace_broken_face_event, update_hover_style,
    update_played_style, PoolPageObserver,
};
pub(in crate::overlay) use fetch::click_played;
use fetch::{excavate_selector, refresh_played, sync_excavate, sync_opponent, PLAYED_ROW};
use groups::{groups, match_started};

#[derive(Clone, PartialEq)]
struct Group {
    label: String,
    cards: Vec<CardLiteVM>,
    highlight: bool,
    unknown: usize,
    stats_display: Option<StatsDisplay>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatsDisplay {
    OnSummon,
    OnTransform,
}

/// 池浮层（`#hm-pool-tooltip` / `#hm-played-pool`）的全部状态与命令式 DOM 句柄，
/// 避免给两层独立浮窗生成数十套 Leptos 信号与 `<For>` 视图单态化。
struct TooltipState {
    ctx: OverlayCtx,
    hover_el: Option<Element>,
    played_el: Option<Element>,
    played_shown_request: Option<u64>,
    hover: Vec<Group>,
    opp: Vec<Group>,
    native_anchor: Option<AnchorPlacement>,
    opp_anchor: Option<AnchorPlacement>,
    hold_active: bool,
    hover_match: Option<i64>,
    dismissed: bool,
    played: Option<PlayedPanel>,
    played_content: PlayedContent,
    played_anchor: Option<AnchorPlacement>,
    played_request: u64,
    opp_request: u64,
    opp_fetching: bool,
    fixed_shift_loaded: bool,
    fixed_excavate: Option<(hm_contract::types::UiText, u64)>,
    opp_revision: Option<(Option<u64>, u64)>,
    hover_observers: Vec<PoolPageObserver>,
    played_observers: Vec<PoolPageObserver>,
    error_cb: Closure<dyn FnMut(web_sys::Event)>,
    hover_close_cb: Closure<dyn FnMut(web_sys::Event)>,
    played_close_cb: Closure<dyn FnMut(web_sys::Event)>,
}

impl TooltipState {
    fn new(ctx: OverlayCtx) -> Self {
        Self {
            ctx,
            hover_el: None,
            played_el: None,
            played_shown_request: None,
            hover: Vec::new(),
            opp: Vec::new(),
            native_anchor: None,
            opp_anchor: None,
            hold_active: false,
            hover_match: None,
            dismissed: false,
            played: None,
            played_content: PlayedContent::Loading,
            played_anchor: None,
            played_request: 0,
            opp_request: 0,
            opp_fetching: false,
            fixed_shift_loaded: false,
            fixed_excavate: None,
            opp_revision: None,
            hover_observers: Vec::new(),
            played_observers: Vec::new(),
            error_cb: Closure::new(replace_broken_face_event),
            hover_close_cb: Closure::new(|_: web_sys::Event| close_hover()),
            played_close_cb: Closure::new(|_: web_sys::Event| close_played()),
        }
    }

    fn has_hover_groups(&self) -> bool {
        !self.hover.is_empty() || !self.opp.is_empty()
    }

    fn keeps_current_pool(&self) -> bool {
        self.hold_active && (self.dismissed || self.has_hover_groups())
    }

    fn hover_visible(&self) -> bool {
        self.played.is_none() && self.has_hover_groups()
    }
}

#[derive(Clone)]
struct PlayedPanel {
    request: u64,
    card_id: String,
    row: Element,
    started: Option<i64>,
    name: String,
    premium: u8,
    fetched_revision: Option<(Option<u64>, u64)>,
    fetching: bool,
}

#[derive(Clone, PartialEq)]
enum PlayedContent {
    Loading,
    Ready(Vec<Group>),
    Unavailable,
}

fn with_state<R>(f: impl FnOnce(&mut TooltipState) -> R) -> Option<R> {
    STATE.with_borrow_mut(|slot| slot.as_mut().map(f))
}

fn current_ctx() -> Option<OverlayCtx> {
    STATE.with_borrow(|slot| slot.as_ref().map(|s| s.ctx))
}

pub(in crate::overlay) fn close_played() {
    let _ = with_state(|s| {
        if let Some(panel) = s.played.take() {
            let _ = panel.row.set_attribute("aria-expanded", "false");
            s.played_anchor = None;
            s.played_shown_request = None;
            s.played_observers.clear();
            if let Some(el) = s.played_el.take() {
                el.remove();
            }
            render_hover_dom(s);
        }
    });
}

pub(in crate::overlay) fn close_hover() {
    let had_query = QUERY.with_borrow_mut(|active| active.take().is_some());
    let had_counter = EXCAVATE.with_borrow_mut(|slot| slot.take().is_some());
    let _ = with_state(|s| {
        if !had_counter && !had_query && !s.has_hover_groups() {
            return;
        }
        s.opp_request = s.opp_request.wrapping_add(1);
        s.opp_fetching = false;
        s.dismissed = s.hold_active;
        s.hover_match = None;
        s.opp.clear();
        s.hover.clear();
        render_hover_dom(s);
    });
}

#[derive(Clone, PartialEq)]
struct Query {
    side: MatchSide,
    entity: i64,
    card_id: String,
    started: i64,
}

#[derive(Clone, Default, PartialEq)]
struct CardPreview {
    cards: Option<Vec<PossibleCardVM>>,
    selected_gifts: Vec<CardLiteVM>,
    unchosen: Vec<CardLiteVM>,
    choice_source: Option<String>,
    live: bool,
    fixed_shift: Option<(String, String, u64)>,
    transform_cost: Option<i64>,
    transform_class: Option<String>,
    transform_faction_hero: Option<String>,
    mirror_roll: Option<i64>,
    forged: bool,
}

thread_local! {
    static STATE: RefCell<Option<TooltipState>> = const { RefCell::new(None) };
    static EXCAVATE: RefCell<Option<CardQueryContext>> = const { RefCell::new(None) };
    static QUERY: RefCell<Option<(Query, CardPreview)>> = const { RefCell::new(None) };
}

pub(in crate::overlay) fn native(detail: Option<&CardDetailVM>, point: Option<[f64; 2]>) {
    let Some((ctx, keeps)) =
        STATE.with_borrow(|slot| slot.as_ref().map(|s| (s.ctx, s.keeps_current_pool())))
    else {
        return;
    };
    if keeps {
        return;
    }
    let panels = detail
        .filter(|d| d.query_side.is_some() && ctx.solo.is_none())
        .map_or_else(Vec::new, |d| groups(ctx, d));
    let anchor = point.and_then(native_anchor_style);
    let started = (!panels.is_empty()).then(|| match_started(ctx)).flatten();
    let _ = with_state(|s| {
        let anchor_changed = s.native_anchor != anchor;
        s.native_anchor = anchor;
        if s.hover != panels {
            s.hover_match = started;
            s.hover = panels;
            render_hover_dom(s);
        } else if anchor_changed {
            update_hover_style(s);
        }
    });
}

pub(in crate::overlay) fn reconcile() {
    let Some(ctx) = current_ctx() else {
        return;
    };
    let current_match = match_started(ctx);
    let _ = with_state(|s| {
        if s.hover_match
            .is_some_and(|started| current_match != Some(started))
        {
            s.hover.clear();
            s.hover_match = None;
            s.dismissed = false;
            render_hover_dom(s);
        }
    });
    sync_played_anchor();
    let counter = EXCAVATE.with_borrow(Clone::clone);
    if let Some(query) = counter {
        let badge = crate::bridge::document().and_then(|doc| {
            doc.query_selector(excavate_selector(query.side))
                .ok()
                .flatten()
        });
        if current_match == Some(query.match_started_at)
            && badge.is_some_and(|b| b.get_bounding_client_rect().width() > 0.0)
        {
            sync_excavate(query);
        } else {
            close_hover();
        }
        return;
    }
    let query = QUERY.with_borrow(|active| active.as_ref().map(|(query, _)| query.clone()));
    sync_opponent(query);
}

pub(in crate::overlay) fn sync_played_anchor() {
    let Some((ctx, mut row, started, card_id)) = STATE.with_borrow(|slot| {
        let s = slot.as_ref()?;
        let p = s.played.as_ref()?;
        Some((s.ctx, p.row.clone(), p.started, p.card_id.clone()))
    }) else {
        return;
    };
    // Counts and late reveals rebuild the row while its details are open.
    // Rebind within the same section: a summoned copy may also have a played row.
    if match_started(ctx) == started && !row.is_connected() {
        let summoned = row.has_attribute("data-opp-summoned");
        let replacement = crate::bridge::document()
            .and_then(|doc| doc.query_selector_all(PLAYED_ROW).ok())
            .and_then(|rows| {
                (0..rows.length()).find_map(|i| {
                    let element = rows.item(i)?.dyn_into::<Element>().ok()?;
                    (element.has_attribute("data-opp-summoned") == summoned
                        && element.get_attribute(super::attrs::CARD_ID).as_deref()
                            == Some(card_id.as_str()))
                    .then_some(element)
                })
            });
        if let Some(replacement) = replacement {
            let _ = replacement.set_attribute("aria-expanded", "true");
            row = replacement;
            let _ = with_state(|s| {
                if let Some(panel) = s.played.as_mut() {
                    panel.row = row.clone();
                }
            });
        }
    }
    let anchor = if match_started(ctx) == started {
        played_anchor_style(&row)
    } else {
        None
    };
    if anchor.is_none() {
        close_played();
    } else {
        let _ = with_state(|s| {
            if s.played_anchor != anchor {
                s.played_anchor = anchor;
                update_played_style(s);
            }
        });
    }
}

pub(in crate::overlay) fn opponent(node: Option<Element>) {
    let Some((ctx, keeps)) =
        STATE.with_borrow(|slot| slot.as_ref().map(|s| (s.ctx, s.keeps_current_pool())))
    else {
        return;
    };
    if keeps {
        return;
    }
    super::hover_effect_row(ctx, node.as_ref());
    if let Some((badge, side, started)) = node.as_ref().and_then(|node| {
        [MatchSide::Me, MatchSide::Opp]
            .into_iter()
            .find_map(|side| {
                Some((
                    node.closest(excavate_selector(side)).ok()??,
                    side,
                    match_started(ctx)?,
                ))
            })
    }) {
        let placement = anchor_style(&badge, 550.0, 160.0, 0.0, false);
        let _ = with_state(|s| {
            if s.opp_anchor != placement {
                s.opp_anchor = placement;
                update_hover_style(s);
            }
        });
        sync_excavate(CardQueryContext {
            side,
            entity_id: None,
            match_started_at: started,
        });
        return;
    }
    if EXCAVATE.with_borrow(|slot| slot.is_some()) {
        close_hover();
    }
    let source = node.and_then(|node| {
        let anchor = node
            .closest(".discover-block .row[data-card-id][data-entity-id], [data-possible-pool='1'][data-entity-id]")
            .ok()??;
        let side = anchor
            .closest(super::attrs::CARD_SIDE_SEL)
            .ok()??
            .get_attribute(super::attrs::CARD_SIDE)?;
        let side = match side.as_str() {
            "me" if anchor.closest(".discover-block").ok().flatten().is_some() => MatchSide::Me,
            "opp" => MatchSide::Opp,
            _ => return None,
        };
        let query = Query {
            side,
            entity: anchor.get_attribute(super::attrs::ENTITY_ID)?.parse().ok()?,
            card_id: anchor
                .get_attribute(super::attrs::CARD_ID)
                .unwrap_or_default(),
            started: match_started(ctx)?,
        };
        Some((query, anchor))
    });
    let query = source.map(|(query, anchor)| {
        let placement = anchor_style(&anchor, 550.0, 160.0, 0.0, false);
        let _ = with_state(|s| {
            if s.opp_anchor != placement {
                s.opp_anchor = placement;
                update_hover_style(s);
            }
        });
        query
    });
    sync_opponent(query);
}

#[component]
pub(in crate::overlay) fn PoolTooltip() -> AnyView {
    let ctx = crate::overlay::ctx::use_overlay();
    STATE.with_borrow_mut(|slot| *slot = Some(TooltipState::new(ctx)));
    let hover_ref = NodeRef::<leptos::html::Div>::new();
    hover_ref.on_load(move |el| {
        let el: Element = el.into();
        let _ = with_state(|s| {
            let _ = el.add_event_listener_with_callback_and_bool(
                "error",
                s.error_cb.as_ref().unchecked_ref(),
                true,
            );
            s.hover_el = Some(el);
            render_hover_dom(s);
        });
    });
    Effect::new(move |previous: Option<Option<PoolEffectKey>>| {
        let key = ctx.state.with(|state| {
            state.as_ref().map(|state| PoolEffectKey {
                match_started_at: state.game.match_started_at,
                power_revision: state.overlay.as_ref().and_then(|vm| vm.power_revision),
                cards_revision: state.cards_db.revision,
                game_type: state.game.game_type.clone(),
                format_type: state.game.format_type.clone(),
                lang: state.lang.clone(),
                pool_scroll_binding: state.settings.pool_scroll_binding.clone(),
            })
        });
        let static_copy_changed = pool_effect_static_copy_changed(previous.as_ref(), &key);
        crate::state::on_key_change(previous, key, || {
            reconcile();
            refresh_played();
            // 仅语言或快捷键文案真变时重绘静态浮窗；对局事件只走增量同步，保留滚轮与分页状态（RV-05）。
            if static_copy_changed {
                let _ = with_state(|s| {
                    if s.hover_visible() {
                        render_hover_dom(s);
                    }
                    if s.played.is_some() {
                        s.played_shown_request = None;
                        render_played_dom(s);
                    }
                });
            }
        })
    });
    if ctx.solo.is_some() {
        let viewport = super::super::layout::use_viewport();
        Effect::new(move |_| {
            viewport.track();
            super::super::layout::on_frame(sync_played_anchor);
        });
    }
    let event = hm_contract::ipc::events::OVERLAY_POOL_HOLD;
    if let Err(err) = crate::bridge::listen_event::<bool>(event, move |active| {
        let action = with_state(|s| {
            let transition = pool_hold_transition(s.hold_active, active);
            s.hold_active = active;
            match transition {
                PoolHoldTransition::Unchanged => PoolHoldTransition::Unchanged,
                PoolHoldTransition::Released => {
                    s.hover.clear();
                    s.hover_match = None;
                    s.dismissed = false;
                    PoolHoldTransition::Released
                }
                PoolHoldTransition::Engaged => {
                    render_hover_dom(s);
                    PoolHoldTransition::Engaged
                }
            }
        })
        .unwrap_or(PoolHoldTransition::Unchanged);
        if action == PoolHoldTransition::Released {
            opponent(None);
            let _ = with_state(render_hover_dom);
            super::invalidate_live_hover(ctx);
        }
    }) {
        if err != crate::bridge::BridgeError::NoHost {
            leptos::logging::warn!("[hm-ui] {event}: {err}");
        }
    }
    if ctx.solo.is_none() {
        let event = hm_contract::ipc::events::OVERLAY_PLAYED_POOL_DISMISS;
        if let Err(err) = crate::bridge::listen_event::<u64>(event, move |request| {
            let matches = STATE.with_borrow(|slot| {
                slot.as_ref()
                    .and_then(|s| s.played.as_ref())
                    .is_some_and(|p| p.request == request)
            });
            if matches {
                close_played();
            }
        }) {
            if err != crate::bridge::BridgeError::NoHost {
                leptos::logging::warn!("[hm-ui] {event}: {err}");
            }
        }
    }
    Effect::new(move |_| {
        let has_played =
            STATE.with_borrow(|slot| slot.as_ref().is_some_and(|s| s.played.is_some()));
        if !ctx.panel_shown(super::super::ctx::PanelName::Opp) && has_played {
            close_played();
        }
    });
    on_cleanup(|| {
        let _ = STATE.try_with(|slot| {
            if let Some(mut s) = slot.borrow_mut().take() {
                if let Some(el) = s.hover_el.take() {
                    let _ = el.remove_event_listener_with_callback_and_bool(
                        "error",
                        s.error_cb.as_ref().unchecked_ref(),
                        true,
                    );
                }
                if let Some(el) = s.played_el.take() {
                    let _ = el.remove_event_listener_with_callback_and_bool(
                        "error",
                        s.error_cb.as_ref().unchecked_ref(),
                        true,
                    );
                    el.remove();
                }
            }
        });
        let _ = EXCAVATE.try_with(|slot| slot.replace(None));
        let _ = QUERY.try_with(|slot| slot.replace(None));
    });
    view! { <div id="hm-pool-tooltip" hidden node_ref=hover_ref></div> }.into_any()
}

#[derive(Clone, PartialEq, Eq)]
struct PoolEffectKey {
    match_started_at: Option<i64>,
    power_revision: Option<u64>,
    cards_revision: u64,
    game_type: Option<String>,
    format_type: Option<String>,
    lang: String,
    pool_scroll_binding: String,
}

fn pool_effect_static_copy_changed(
    previous: Option<&Option<PoolEffectKey>>,
    current: &Option<PoolEffectKey>,
) -> bool {
    match (previous.and_then(Option::as_ref), current.as_ref()) {
        (Some(prev), Some(curr)) => {
            prev.lang != curr.lang || prev.pool_scroll_binding != curr.pool_scroll_binding
        }
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PoolHoldTransition {
    Unchanged,
    Engaged,
    Released,
}

fn pool_hold_transition(prior: bool, active: bool) -> PoolHoldTransition {
    match (prior, active) {
        (true, true) | (false, false) => PoolHoldTransition::Unchanged,
        (false, true) => PoolHoldTransition::Engaged,
        (true, false) => PoolHoldTransition::Released,
    }
}

#[cfg(test)]
mod effect_guard_tests {
    use super::*;

    fn key(power_revision: Option<u64>, lang: &str, binding: &str) -> Option<PoolEffectKey> {
        Some(PoolEffectKey {
            match_started_at: Some(100),
            power_revision,
            cards_revision: 1,
            game_type: Some("GT_RANKED".to_owned()),
            format_type: Some("FT_STANDARD".to_owned()),
            lang: lang.to_owned(),
            pool_scroll_binding: binding.to_owned(),
        })
    }

    #[test]
    fn power_revision_ticks_do_not_force_static_dom_rebuild() {
        let prev = key(Some(1), "zh-CN", "Alt");
        let next = key(Some(2), "zh-CN", "Alt");
        assert!(!pool_effect_static_copy_changed(Some(&prev), &next));
        assert!(!pool_effect_static_copy_changed(None, &prev));
        assert!(pool_effect_static_copy_changed(
            Some(&prev),
            &key(Some(2), "en-US", "Alt")
        ));
        assert!(pool_effect_static_copy_changed(
            Some(&prev),
            &key(Some(1), "zh-CN", "Mouse4")
        ));
    }

    #[test]
    fn duplicate_hold_events_are_no_ops() {
        assert_eq!(
            pool_hold_transition(false, false),
            PoolHoldTransition::Unchanged
        );
        assert_eq!(
            pool_hold_transition(true, true),
            PoolHoldTransition::Unchanged
        );
        assert_eq!(
            pool_hold_transition(false, true),
            PoolHoldTransition::Engaged
        );
        assert_eq!(
            pool_hold_transition(true, false),
            PoolHoldTransition::Released
        );
    }
}
