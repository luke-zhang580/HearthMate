use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use hm_contract::types::{
    AffectKind, CardDetailVM, CardLiteVM, CardQueryContext, DynamicRelatedKind, DynamicRelatedVM,
    MatchSide, OracleKind, PoolSource, PossibleCardVM,
};
use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{Document, Element};

use super::OverlayCtx;
use crate::components::{card_art_pool_face, card_details::fetch_details};
use crate::overlay::geometry::Rect;

#[derive(Clone, PartialEq)]
struct Group {
    label: String,
    cards: Vec<CardLiteVM>,
    highlight: bool,
    unknown: usize,
    show_summon_stats: bool,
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

const PLAYED_ROW: &str = ":is([data-opp-played='1'],[data-opp-summoned='1'])[data-card-id]";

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

/// Open the card-image panel from a public opponent play row. Other clicks
/// dismiss it, while controls and scrolling inside it keep it open.
pub(in crate::overlay) fn click_played(target: &Element) -> bool {
    let Some(ctx) = current_ctx() else {
        return false;
    };
    if target.closest("#hm-pool-tooltip").ok().flatten().is_some() {
        return false;
    }
    close_hover();
    if target.closest("#hm-played-pool").ok().flatten().is_some() {
        return false;
    }
    let Some(row) = target.closest(PLAYED_ROW).ok().flatten() else {
        close_played();
        return false;
    };
    let Some(card_id) = row
        .get_attribute(super::attrs::CARD_ID)
        .filter(|id| !id.is_empty())
    else {
        return false;
    };
    let same_row = STATE.with_borrow(|slot| {
        slot.as_ref()
            .and_then(|s| s.played.as_ref())
            .is_some_and(|p| p.row == row)
    });
    if same_row {
        close_played();
        return true;
    }
    let Some((name, premium)) = ctx.frame.opp.with_untracked(|opp| {
        let opp = opp.as_ref()?;
        if row.has_attribute("data-opp-summoned") {
            return opp
                .summoned
                .iter()
                .find(|c| c.card_id == card_id)
                .map(|c| (c.name.clone(), 0));
        }
        let card = opp.played.iter().find(|c| c.card_id == card_id)?;
        Some((
            card.name.clone(),
            u8::try_from(card.premium.unwrap_or(0)).unwrap_or(0),
        ))
    }) else {
        return false;
    };
    let started = match_started(ctx);
    let Some(anchor) = played_anchor_style(&row) else {
        return false;
    };
    close_played();
    let _ = with_state(|s| {
        s.played_request = s.played_request.wrapping_add(1);
        let request = s.played_request;
        s.played_anchor = Some(anchor);
        let _ = row.set_attribute("aria-expanded", "true");
        s.played_content = PlayedContent::Loading;
        s.played = Some(PlayedPanel {
            request,
            card_id: card_id.clone(),
            row,
            started,
            name,
            premium,
            fetched_revision: None,
            fetching: false,
        });
        render_hover_dom(s);
        render_played_dom(s);
    });
    refresh_played();
    true
}

fn pool_revision(ctx: OverlayCtx) -> (Option<u64>, u64) {
    ctx.state.with_untracked(|state| {
        state.as_ref().map_or((None, 0), |state| {
            (
                state.overlay.as_ref().and_then(|vm| vm.power_revision),
                state.cards_db.revision,
            )
        })
    })
}

fn refresh_played() {
    let Some(ctx) = current_ctx() else { return };
    let revision = pool_revision(ctx);
    let query = with_state(|s| {
        let panel = s.played.as_mut()?;
        if panel.fetching || !played_needs_refresh(panel.fetched_revision, revision) {
            return None;
        }
        panel.fetching = true;
        Some((
            panel.request,
            panel.card_id.clone(),
            panel.premium,
            panel.started,
        ))
    })
    .flatten();
    let Some((request, card_id, premium, started)) = query else {
        return;
    };
    leptos::task::spawn_local(async move {
        let detail = fetch_details(
            card_id,
            premium,
            started.map(|match_started_at| CardQueryContext {
                side: MatchSide::Opp,
                entity_id: None,
                match_started_at,
            }),
            true,
        )
        .await;
        let still_active = STATE.with_borrow(|slot| {
            slot.as_ref()
                .and_then(|s| s.played.as_ref())
                .is_some_and(|p| p.request == request)
        });
        if !still_active {
            return;
        }
        if match_started(ctx) != started {
            close_played();
            return;
        }
        let content = detail.map_or(PlayedContent::Unavailable, |d| {
            let candidates = if d.query_side == Some(MatchSide::Opp) {
                groups(ctx, &d)
            } else {
                Vec::new()
            };
            let mut groups = Vec::new();
            let selected_option = d.query_side == Some(MatchSide::Opp) && d.played_choice.is_some();
            if let Some(choice) = d.played_choice.filter(|_| selected_option) {
                groups.push(Group {
                    label: ctx.tr.get("pop.playedChoice"),
                    cards: vec![choice],
                    unknown: 0,
                    highlight: false,
                    show_summon_stats: false,
                });
            }
            if d.query_side == Some(MatchSide::Opp) {
                for (label, cards) in [
                    ("pop.discoverSelected", d.discover_selected),
                    ("pop.discoverShuffled", d.discover_shuffled),
                    ("pop.earlierDiscoverSelected", d.earlier_discover_selected),
                    ("pop.earlierDiscoverShuffled", d.earlier_discover_shuffled),
                    ("pop.playedSummons", d.played_summons),
                    ("pop.playedEquips", d.played_equips),
                    ("pop.equippedForUs", d.equipped_for_us),
                    ("pop.earlierPlaySummons", d.earlier_play_summons),
                    ("pop.earlierPlayEquips", d.earlier_play_equips),
                    ("pop.earlierEquippedForUs", d.earlier_equipped_for_us),
                    ("pop.givenToUs", d.given_to_us),
                    ("pop.earlierGivenToUs", d.earlier_given_to_us),
                    ("pop.laterSummons", d.later_summons),
                    ("pop.triggerReveals", d.trigger_reveals),
                    ("pop.locationReveals", d.location_reveals),
                    ("pop.deckCasts", d.deck_casts),
                    ("pop.earlierDeckCasts", d.earlier_deck_casts),
                    ("pop.triggeredDeckCasts", d.triggered_deck_casts),
                    ("pop.playedReveals", d.played_reveals),
                    ("pop.earlierPlayReveals", d.earlier_play_reveals),
                ] {
                    if !cards.is_empty() {
                        groups.push(Group {
                            label: ctx.tr.get(label),
                            cards,
                            highlight: false,
                            unknown: 0,
                            show_summon_stats: matches!(
                                label,
                                "pop.playedSummons" | "pop.earlierPlaySummons"
                            ),
                        });
                    }
                }
            }
            let tokens = d
                .related
                .into_iter()
                .filter(|card| {
                    !groups
                        .iter()
                        .chain(&candidates)
                        .any(|group| group.cards.iter().any(|c| c.card_id == card.card_id))
                })
                .collect::<Vec<_>>();
            if !tokens.is_empty() {
                groups.push(Group {
                    label: ctx.tr.get(if selected_option {
                        "pop.otherRelated"
                    } else {
                        "pop.related"
                    }),
                    cards: tokens,
                    highlight: false,
                    unknown: 0,
                    show_summon_stats: false,
                });
            }
            groups.extend(candidates);
            PlayedContent::Ready(groups)
        });
        let _ = with_state(|s| {
            if let Some(panel) = s.played.as_mut().filter(|p| p.request == request) {
                panel.fetched_revision = Some(revision);
                let should_update = s.played_content != content
                    && (!matches!(content, PlayedContent::Unavailable)
                        || matches!(s.played_content, PlayedContent::Loading));
                if should_update {
                    s.played_content = content;
                    render_played_results(s);
                }
            }
        });
        // Coalesce log bursts and leave the current grid usable during refresh.
        set_timeout(
            move || {
                let active = with_state(|s| {
                    if let Some(panel) = s.played.as_mut().filter(|p| p.request == request) {
                        panel.fetching = false;
                        return true;
                    }
                    false
                })
                .unwrap_or(false);
                if active {
                    refresh_played();
                }
            },
            Duration::from_millis(150),
        );
    });
}

// At settlement the event revision disappears. Keep the last play evidence,
// but still refresh names and card data when the card database changes.
fn played_needs_refresh(previous: Option<(Option<u64>, u64)>, current: (Option<u64>, u64)) -> bool {
    previous.is_none_or(|(power, cards)| {
        cards != current.1 || (current.0.is_some() && power != current.0)
    })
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

fn pool_label(ctx: OverlayCtx, pool: &DynamicRelatedVM) -> String {
    let key = pool.title_key.as_deref().filter(|key| ctx.tr.has(key));
    ctx.tr.get(
        key.unwrap_or(match (pool.kind, pool.affect_kind, pool.pool_source) {
            (DynamicRelatedKind::Sideboard, _, _) => "pop.sideboard",
            (_, Some(AffectKind::CostReduce), _) => "pop.costReduce",
            (_, Some(AffectKind::Buff), Some(PoolSource::Hand)) => "pop.handBuff",
            (_, Some(AffectKind::Buff), _) => "pop.deckBuff",
            (DynamicRelatedKind::Drawpool, _, _) => "pop.drawPool",
            (DynamicRelatedKind::Oracle, _, _) => match pool.oracle_kind {
                Some(OracleKind::Mixtape) => "pop.oracleMixtape",
                Some(OracleKind::Held3) => "pop.oracleHeld",
                Some(OracleKind::Fizzle) => "pop.oracleFizzle",
                Some(OracleKind::Macaw) => "pop.oracleMacaw",
                _ => "pop.oracle",
            },
            (DynamicRelatedKind::Genpool, _, source) => match source {
                Some(PoolSource::Deck) => "pop.genPoolDeck",
                Some(PoolSource::Hand) => "pop.genPoolHand",
                Some(PoolSource::Died) => "pop.genPoolDied",
                Some(PoolSource::OppDied) => "pop.genPoolOppDied",
                Some(PoolSource::OppDeck) => "pop.genPoolOppDeck",
                Some(PoolSource::OppClass) => "pop.genPoolOppClass",
                Some(PoolSource::Played) => "pop.genPoolPlayed",
                Some(PoolSource::Cast) => "pop.genPoolCast",
                Some(PoolSource::OppPlayed) => "pop.genPoolOppPlayed",
                Some(PoolSource::OppCast) => "pop.genPoolOppCast",
                Some(PoolSource::Discarded) => "pop.genPoolDiscarded",
                Some(PoolSource::StartingHand) => "pop.genPoolStartingHand",
                Some(PoolSource::SecretsTriggered) => "pop.genPoolSecretsTriggered",
                Some(PoolSource::Collectible) | None => "pop.genPool",
            },
            (DynamicRelatedKind::Affected, _, _) => "pop.affected",
        }),
    )
}

fn groups(ctx: OverlayCtx, detail: &CardDetailVM) -> Vec<Group> {
    let mut result = Vec::new();
    // Each Old God has four fixed abilities. Other related cards belong in their own groups.
    let abilities = detail
        .card
        .as_ref()
        .and_then(|card| match card.card_id.as_str() {
            "BE_009" => Some((
                "pop.oldGodAbilities",
                ["BE_009t1", "BE_009t2", "BE_009t3", "BE_009t4"],
            )),
            "BE_013" => Some((
                "pop.oldGodAbilities",
                ["BE_013t1", "BE_013t2", "BE_013t3", "BE_013t4"],
            )),
            "BE_017" => Some((
                "pop.nzothAbilities",
                ["BE_017t3", "BE_017t4", "BE_017t5", "BE_017t6"],
            )),
            "BE_784" => Some((
                "pop.oldGodAbilities",
                ["BE_784t1", "BE_784t2", "BE_784t3", "BE_784t4"],
            )),
            _ => None,
        });
    if let Some((label, ids)) = abilities.filter(|_| detail.query_side.is_some()) {
        let abilities: Vec<_> = ids
            .iter()
            .filter_map(|id| {
                detail
                    .related
                    .iter()
                    .find(|card| card.card_id == *id)
                    .cloned()
            })
            .collect();
        if !abilities.is_empty() {
            result.push(Group {
                label: ctx.tr.get(label),
                cards: abilities,
                highlight: false,
                unknown: 0,
                show_summon_stats: false,
            });
        }
    }
    let pools = detail
        .observed_choices
        .iter()
        .chain(
            detail
                .dynamic
                .iter()
                .filter(|_| detail.dynamic_parts.is_none()),
        )
        .chain(
            detail
                .dynamic_parts
                .iter()
                .flatten()
                .map(|part| &part.dynamic),
        )
        .chain(detail.next_hand_form.iter())
        .chain(detail.followup_discovers.iter());
    for pool in pools {
        if let Some(branches) = pool.branches.as_ref().filter(|b| !b.is_empty()) {
            for branch in branches {
                let label = match branch.label.split_once(':') {
                    Some(("observedChoice", n)) => {
                        ctx.tr.fmt("pop.observedChoiceNumber", &[("n", n)])
                    }
                    Some(("handTransformCost", costs)) if costs.contains(':') => {
                        let (before, after) = costs.split_once(':').unwrap_or_default();
                        ctx.tr
                            .fmt("pop.handTransformCost", &[("from", before), ("to", after)])
                    }
                    Some(("latestAttack", attack)) => {
                        ctx.tr.fmt("pop.latestAttack", &[("attack", attack)])
                    }
                    Some(("earlierAttack", attack)) => {
                        ctx.tr.fmt("pop.earlierAttack", &[("attack", attack)])
                    }
                    Some((period @ ("latestRunes" | "earlierRunes"), mask)) => {
                        let mask = mask.parse::<u8>().unwrap_or_default();
                        let runes: Vec<_> = [
                            (1, "pop.pool_blood"),
                            (2, "pop.pool_frost"),
                            (4, "pop.pool_unholy"),
                        ]
                        .into_iter()
                        .filter(|(bit, _)| mask & bit != 0)
                        .map(|(_, key)| ctx.tr.get(key))
                        .collect();
                        let label = if runes.is_empty() {
                            ctx.tr.get("pop.anyRune")
                        } else {
                            runes.join(" + ")
                        };
                        let key = if period == "latestRunes" {
                            "pop.latestRunes"
                        } else {
                            "pop.earlierRunes"
                        };
                        ctx.tr.fmt(key, &[("runes", &label)])
                    }
                    Some(("earlierHandCopy", number)) => {
                        ctx.tr.fmt("pop.earlierHandCopy", &[("number", number)])
                    }
                    _ => {
                        let key = format!("pop.pool_{}", branch.label);
                        if ctx.tr.has(&key) {
                            ctx.tr.get(&key)
                        } else {
                            branch.label.clone()
                        }
                    }
                };
                result.push(Group {
                    label,
                    cards: branch.cards.clone(),
                    unknown: usize::try_from(branch.unknown_count.unwrap_or_default())
                        .unwrap_or_default(),
                    highlight: false,
                    show_summon_stats: false,
                });
            }
        } else {
            result.push(Group {
                label: pool_label(ctx, pool),
                cards: pool.cards.clone(),
                unknown: usize::try_from(pool.unknown_count.unwrap_or_default())
                    .unwrap_or_default(),
                highlight: false,
                show_summon_stats: false,
            });
        }
    }
    result.retain(|group| !group.cards.is_empty() || group.unknown > 0);
    if let Some(note) = &detail.condition_note {
        result.insert(
            0,
            Group {
                label: crate::ui_text::render(ctx.tr, note, ""),
                cards: Vec::new(),
                highlight: true,
                unknown: 0,
                show_summon_stats: false,
            },
        );
    }
    if let Some(condition) = detail.condition.as_ref().filter(|pool| {
        !pool.cards.is_empty()
            || matches!(
                pool.title_key.as_deref(),
                Some(
                    "pop.conditionMet"
                        | "pop.conditionNeedsMurloc"
                        | "pop.conditionNeedsTreant"
                        | "pop.conditionNeedsMech"
                )
            )
    }) {
        result.insert(
            0,
            Group {
                label: pool_label(ctx, condition),
                cards: condition.cards.clone(),
                highlight: true,
                unknown: 0,
                show_summon_stats: false,
            },
        );
    }
    if let Some(hit) = detail.highlight.as_ref().filter(|h| !h.cards.is_empty()) {
        result.push(Group {
            label: ctx.tr.get("pop.synergy"),
            cards: hit.cards.clone(),
            highlight: true,
            unknown: 0,
            show_summon_stats: false,
        });
    }
    // Xavius offers a minion from the deck and a Dark Gift. Keep both sets of
    // cards accessible even when the hover gains or loses a known deck candidate.
    let xavius = detail
        .card
        .as_ref()
        .is_some_and(|card| card.card_id == "EDR_856");
    let partial_deck = detail
        .dynamic
        .as_ref()
        .is_some_and(|pool| pool.title_key.as_deref() == Some("pop.confirmedDeckCandidates"));
    if detail.query_side == Some(MatchSide::Me)
        && !detail.related.is_empty()
        && (xavius || partial_deck || result.is_empty())
    {
        let label = if xavius
            && detail
                .related
                .iter()
                .all(|card| card.card_id.starts_with("EDR_100t"))
        {
            "pop.darkGiftChoices"
        } else {
            "pop.related"
        };
        result.push(Group {
            label: ctx.tr.get(label),
            cards: detail.related.clone(),
            highlight: false,
            unknown: 0,
            show_summon_stats: false,
        });
    }
    result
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

fn match_started(ctx: OverlayCtx) -> Option<i64> {
    ctx.frame
        .game
        .with_untracked(|g| g.as_ref()?.match_started_at)
}

fn current(ctx: OverlayCtx, query: &Query) -> Option<CardPreview> {
    if match_started(ctx) != Some(query.started) {
        return None;
    }
    if query.side == MatchSide::Me {
        if !ctx
            .frame
            .settings
            .with_untracked(|s| s.as_ref().is_some_and(|s| s.show_discover))
        {
            return None;
        }
        return ctx.frame.discover.with_untracked(|d| {
            let choice = d.as_ref()?.cards.iter().find(|c| {
                (c.entity_id == query.entity && c.card_id == query.card_id)
                    || c.dark_gift
                        .as_ref()
                        .is_some_and(|g| g.entity_id == query.entity && g.card_id == query.card_id)
            })?;
            let mut faces = vec![PossibleCardVM {
                card_id: choice.card_id.clone(),
                name: choice.name.clone(),
                cost: choice.cost,
            }];
            if let Some(gift) = &choice.dark_gift {
                faces.push(PossibleCardVM {
                    card_id: gift.card_id.clone(),
                    name: gift.name.clone(),
                    cost: gift.cost,
                });
            }
            Some(CardPreview {
                cards: Some(faces),
                ..Default::default()
            })
        });
    }
    ctx.state.with_untracked(|state| {
        let state = state.as_ref()?;
        state
            .opp
            .hand
            .iter()
            .find(|c| {
                c.entity_id == query.entity
                    && match c.card_id.as_deref().filter(|id| !id.is_empty()) {
                        Some(id) => {
                            id == query.card_id
                                && (c.live_creator_pool == Some(true)
                                    || c.selected_dark_gifts
                                        .as_ref()
                                        .is_some_and(|g| !g.is_empty())
                                    || c.unchosen_options
                                        .as_ref()
                                        .is_some_and(|cards| !cards.is_empty()))
                        }
                        None => {
                            query.card_id.is_empty()
                                || c.pool_anchor_id() == Some(query.card_id.as_str())
                        }
                    }
            })
            .map(|card| CardPreview {
                cards: card.possible_cards.clone(),
                selected_gifts: card.selected_dark_gifts.clone().unwrap_or_default(),
                unchosen: card.unchosen_options.clone().unwrap_or_default(),
                choice_source: card.choice_source_name.clone(),
                live: card.live_creator_pool == Some(true),
                transform_cost: card
                    .shifting_source_card_id
                    .as_ref()
                    .and(card.generation_cost),
                transform_class: card.transform_class.clone(),
                transform_faction_hero: card.transform_faction_hero.clone(),
                mirror_roll: card.mirror_roll,
                fixed_shift: Some(state.game.format_type.as_deref().unwrap_or_default())
                    .filter(|format| {
                        card.mirror_roll.is_some()
                            || (matches!(*format, "FT_STANDARD" | "FT_WILD")
                                && card.shifting_source_card_id.is_some()
                                && !hm_contract::game_type::is_arena_type(
                                    state.game.game_type.as_deref(),
                                ))
                    })
                    .map(|format| {
                        (
                            format.to_owned(),
                            state.lang.clone(),
                            state.cards_db.revision,
                        )
                    }),
                forged: card.forged == Some(true),
            })
    })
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

#[derive(Clone, Default, PartialEq)]
struct AnchorPlacement {
    left: String,
    right: String,
    top: String,
    width: String,
    height: String,
}

fn anchor_style(
    anchor: &Element,
    max_width: f64,
    min_width: f64,
    min_viewport_share: f64,
    allow_overlap: bool,
) -> Option<AnchorPlacement> {
    let rect = anchor.get_bounding_client_rect();
    place_anchor(
        Rect {
            x: rect.left(),
            y: rect.top(),
            w: rect.width(),
            h: rect.height(),
        },
        viewport_size()?,
        max_width,
        min_width,
        min_viewport_share,
        allow_overlap,
        &[],
    )
}

fn played_anchor_style(row: &Element) -> Option<AnchorPlacement> {
    let viewport @ (width, height) = viewport_size()?;
    let body = row
        .closest("#opp-body")
        .ok()
        .flatten()?
        .get_bounding_client_rect();
    let row = row.get_bounding_client_rect();
    let left = row.left().max(body.left()).max(0.0);
    let top = row.top().max(body.top()).max(0.0);
    let right = row.right().min(body.right()).min(width);
    let bottom = row.bottom().min(body.bottom()).min(height);
    if right <= left || bottom <= top {
        return None;
    }
    let x = body.left().max(0.0);
    let panel = Rect {
        x,
        y: top,
        w: body.right().min(width) - x,
        h: bottom - top,
    };
    place_anchor(
        panel,
        viewport,
        760.0,
        320.0,
        0.72,
        true,
        &visible_tracker_rects(&["deck-panel"]),
    )
}

fn viewport_size() -> Option<(f64, f64)> {
    let root = crate::bridge::document()?.document_element()?;
    Some((
        f64::from(root.client_width()),
        f64::from(root.client_height()),
    ))
}

fn native_anchor_style([x, y]: [f64; 2]) -> Option<AnchorPlacement> {
    if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
        return None;
    }
    let viewport @ (width, height) = viewport_size()?;
    let (x, y) = (x * width, y * height);
    // Hearthstone enlarges the hovered card around the cursor. Keep enough
    // space for that card at the client scale, including when the cursor is
    // near one of its edges. The upper extent also lets a narrow layout put
    // the pool above a card in the player's hand.
    let card_width = height * 0.20;
    let left = (x - card_width).max(0.0);
    let right = (x + card_width).min(width);
    let top = (y - height * 0.28).max(0.0);
    let bottom = (y + height * 0.10).min(height);
    let rect = Rect {
        x: left,
        y: top,
        w: right - left,
        h: bottom - top,
    };
    place_anchor(
        rect,
        viewport,
        550.0,
        160.0,
        0.5,
        true,
        &visible_tracker_rects(&["deck-panel", "opp-panel"]),
    )
}

fn visible_tracker_rects(ids: &[&str]) -> Vec<Rect> {
    let Some(doc) = crate::bridge::document() else {
        return Vec::new();
    };
    ids.iter()
        .filter_map(|id| doc.get_element_by_id(id))
        .filter(|element| !element.class_list().contains("hidden"))
        .map(|element| element.get_bounding_client_rect())
        .filter(|bounds| bounds.width() > 0.0 && bounds.height() > 0.0)
        .map(|bounds| Rect {
            x: bounds.left(),
            y: bounds.top(),
            w: bounds.width(),
            h: bounds.height(),
        })
        .collect()
}

fn place_anchor(
    rect: Rect,
    (width, height): (f64, f64),
    max_width: f64,
    min_width: f64,
    min_viewport_share: f64,
    allow_overlap: bool,
    avoid: &[Rect],
) -> Option<AnchorPlacement> {
    let mut left = rect.x - 16.0;
    let mut right = width - (rect.x + rect.w) - 16.0;
    // Rows near the bottom still need room for several full cards in the pinned grid.
    let min_height = (height * min_viewport_share).clamp(240.0, 800.0);
    let top = rect.y.min((height - min_height).max(8.0)).max(8.0);
    let panel_height = (height - top - 8.0).min(800.0);
    let (mut clear_left, mut clear_right) = (left, right);
    for panel in avoid
        .iter()
        .filter(|panel| panel.y < top + panel_height && panel.y + panel.h > top)
    {
        let edge = panel.x + panel.w;
        if panel.x < rect.x - 8.0 {
            clear_left = clear_left.min(rect.x - edge - 16.0);
        }
        if edge > rect.x + rect.w + 8.0 {
            clear_right = clear_right.min(panel.x - (rect.x + rect.w) - 16.0);
        }
    }
    if clear_left.max(clear_right) >= min_width {
        (left, right) = (clear_left, clear_right);
    }
    let px = crate::overlay::layout::px;
    let (left, right, available) = if allow_overlap && left.max(right) < min_width {
        // In a narrow tracker window, place the panel below or above the
        // clicked row if that leaves enough room to show a card.
        let panel_width = (width - 24.0).min(max_width).max(0.0);
        let above = rect.y - 16.0;
        let below = height - (rect.y + rect.h) - 16.0;
        let (top, available) = if below >= 240.0 && below >= above {
            (rect.y + rect.h + 8.0, below)
        } else if above >= 240.0 {
            (8.0, above)
        } else {
            (8.0, height - 16.0)
        };
        return Some(AnchorPlacement {
            left: px((width - panel_width) / 2.0),
            right: "auto".to_owned(),
            top: px(top),
            width: px(panel_width),
            height: px(available.clamp(0.0, 800.0)),
        });
    } else if right >= max_width || right >= left {
        (px(rect.x + rect.w + 8.0), "auto".to_owned(), right)
    } else {
        ("auto".to_owned(), px(width - rect.x + 8.0), left)
    };
    if available < min_width {
        return None;
    }
    Some(AnchorPlacement {
        left,
        right,
        top: px(top),
        width: px(available.min(max_width)),
        height: px(panel_height),
    })
}

fn excavate_selector(side: MatchSide) -> &'static str {
    match side {
        MatchSide::Me => "#deck-counters [data-counter='excavate']",
        MatchSide::Opp => "#opp-counters [data-counter='excavate']",
    }
}

fn sync_excavate(query: CardQueryContext) {
    let Some(ctx) = current_ctx() else { return };
    let revision = pool_revision(ctx);
    let side = match query.side {
        MatchSide::Me => hm_contract::counters::CounterSide::Mine,
        MatchSide::Opp => hm_contract::counters::CounterSide::Opp,
    };
    let badge_version = ctx.frame.badges.with_untracked(|badges| {
        badges
            .iter()
            .find(|b| b.side == side && b.id == hm_contract::types::SpecialCounterId::Excavate)
            .map(|b| (b.text.clone(), revision.1))
    });
    let changed = EXCAVATE.with_borrow(|slot| slot.as_ref() != Some(&query));
    let request = with_state(|s| {
        if !changed && badge_version.is_some() && s.fixed_excavate == badge_version {
            return None;
        }
        if changed {
            s.fixed_excavate = None;
            QUERY.with_borrow_mut(|slot| {
                slot.take();
            });
            EXCAVATE.with_borrow_mut(|slot| *slot = Some(query.clone()));
            if !s.opp.is_empty() {
                s.opp.clear();
                render_hover_dom(s);
            }
        } else if s.opp_fetching || s.opp_revision == Some(revision) {
            return None;
        }
        s.opp_request = s.opp_request.wrapping_add(1);
        s.opp_revision = Some(revision);
        s.opp_fetching = true;
        Some(s.opp_request)
    })
    .flatten();
    let Some(request) = request else { return };
    leptos::task::spawn_local(async move {
        let detail = crate::components::card_details::fetch_excavate_preview(query.clone()).await;
        let active = with_state(|s| {
            if s.opp_request != request {
                return false;
            }
            s.opp_fetching = false;
            true
        })
        .unwrap_or(false);
        if !active {
            return;
        }
        if match_started(ctx) != Some(query.match_started_at) {
            close_hover();
            return;
        }
        let detail = detail.filter(|d| d.query_side == Some(query.side));
        // The first three pools depend only on the badge tier and card database.
        // Legendary effects can change with every death or board update.
        let fixed = detail
            .as_ref()
            .and_then(|d| d.condition.as_ref())
            .is_some_and(|p| {
                matches!(
                    p.title_key.as_deref(),
                    Some("pop.nextExcavate1" | "pop.nextExcavate2" | "pop.nextExcavate3")
                )
            });
        let panels = detail.map_or_else(Vec::new, |d| groups(ctx, &d));
        let _ = with_state(|s| {
            s.fixed_excavate = if fixed { badge_version } else { None };
            if s.opp != panels {
                s.opp = panels;
                render_hover_dom(s);
            }
        });
        if pool_revision(ctx) != revision {
            sync_excavate(query);
        }
    });
}

fn sync_opponent(query: Option<Query>) {
    let Some(ctx) = current_ctx() else { return };
    let active = query.and_then(|query| Some((query.clone(), current(ctx, &query)?)));
    let changed = QUERY.with_borrow_mut(|last| {
        if *last == active {
            return false;
        }
        last.clone_from(&active);
        true
    });
    let revision = pool_revision(ctx);
    let request = with_state(|s| {
        if changed {
            s.fixed_shift_loaded = false;
        } else {
            let refreshable = active.as_ref().is_some_and(|(_, p)| {
                p.live
                    && p.cards.as_ref().is_none_or(Vec::is_empty)
                    && (p.fixed_shift.is_none() || !s.fixed_shift_loaded)
            });
            if !refreshable || s.opp_fetching || s.opp_revision == Some(revision) {
                return None;
            }
        }
        s.opp_request = s.opp_request.wrapping_add(1);
        s.opp_fetching = false;
        Some(s.opp_request)
    })
    .flatten();
    let Some(request) = request else { return };
    let Some((q, preview)) = active else {
        let _ = with_state(|s| {
            if !s.opp.is_empty() {
                s.opp.clear();
                render_hover_dom(s);
            }
        });
        return;
    };
    let mut panels = Vec::new();
    if !preview.unchosen.is_empty() {
        panels.push(Group {
            label: preview.choice_source.as_deref().map_or_else(
                || ctx.tr.get("overlay.unchosenOptions"),
                |source| {
                    ctx.tr
                        .fmt("overlay.unchosenOptionsFrom", &[("source", source)])
                },
            ),
            cards: preview.unchosen.clone(),
            highlight: false,
            unknown: 0,
            show_summon_stats: false,
        });
    }
    if !preview.selected_gifts.is_empty() {
        panels.push(Group {
            label: ctx.tr.get("overlay.selectedDarkGift"),
            cards: preview.selected_gifts.clone(),
            highlight: false,
            unknown: 0,
            show_summon_stats: false,
        });
    }
    if let Some(cards) = preview.cards.as_ref().filter(|cards| !cards.is_empty()) {
        panels.push(Group {
            label: ctx.tr.get(if q.side == MatchSide::Me {
                "overlay.discover"
            } else {
                "pop.possiblePool"
            }),
            highlight: false,
            unknown: 0,
            show_summon_stats: false,
            cards: cards
                .iter()
                .map(|c| CardLiteVM {
                    card_id: c.card_id.clone(),
                    name: c.name.clone(),
                    cost: c.cost,
                    ..CardLiteVM::default()
                })
                .collect(),
        });
        let _ = with_state(|s| {
            s.opp = panels;
            render_hover_dom(s);
        });
    } else if preview.live && !q.card_id.is_empty() {
        let _ = with_state(|s| {
            if changed {
                s.opp = panels.clone();
                render_hover_dom(s);
            }
            s.opp_revision = Some(revision);
            s.opp_fetching = true;
        });
        leptos::task::spawn_local(async move {
            let detail = fetch_details(
                q.card_id.clone(),
                0,
                Some(CardQueryContext {
                    side: MatchSide::Opp,
                    entity_id: Some(q.entity),
                    match_started_at: q.started,
                }),
                false,
            )
            .await;
            let active = with_state(|s| {
                if s.opp_request != request {
                    return false;
                }
                s.opp_fetching = false;
                true
            })
            .unwrap_or(false);
            if !active {
                return;
            }
            if QUERY.with_borrow(|last| {
                last.as_ref()
                    .is_some_and(|(query, data)| query == &q && data == &preview)
            }) && current(ctx, &q).as_ref() == Some(&preview)
            {
                let mut fixed_loaded = false;
                if let Some(detail) = detail.filter(|d| d.query_side == Some(MatchSide::Opp)) {
                    let empty_transform = preview.live
                        && preview.transform_cost.is_some()
                        && matches!(q.card_id.as_str(), "TTN_485" | "RLK_545")
                        && detail.dynamic.is_none();
                    fixed_loaded = preview.fixed_shift.is_some()
                        && (empty_transform
                            || detail.dynamic.as_ref().is_some_and(|pool| {
                                preview.mirror_roll.is_some()
                                    || (matches!(
                                        pool.title_key.as_deref(),
                                        Some(
                                            "pop.shiftingHandForms"
                                                | "pop.alarashiHandForms"
                                                | "pop.transformedHandForms"
                                        )
                                    ) && !pool.cards.is_empty())
                            }));
                    panels.extend(groups(ctx, &detail));
                    if empty_transform {
                        panels.push(Group {
                            label: ctx.tr.get("pop.noHandTransformResults"),
                            cards: Vec::new(),
                            unknown: 0,
                            highlight: false,
                            show_summon_stats: false,
                        });
                    }
                }
                let _ = with_state(|s| {
                    s.fixed_shift_loaded = fixed_loaded;
                    if s.opp != panels {
                        s.opp = panels;
                        render_hover_dom(s);
                    }
                });
                if pool_revision(ctx) != revision {
                    sync_opponent(Some(q));
                }
            }
        });
    } else {
        let _ = with_state(|s| {
            s.opp = panels;
            render_hover_dom(s);
        });
    }
}

/// 捕获阶段监听容器内 `<img>` 加载失败事件，原地替换为缺图文字节点。
#[inline(never)]
fn replace_broken_face_event(ev: web_sys::Event) {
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

struct PoolPageObserver {
    observer: web_sys::IntersectionObserver,
    _callback: Closure<dyn FnMut(js_sys::Array)>,
}

impl Drop for PoolPageObserver {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

#[inline(never)]
fn anchor_css(anchor: Option<&AnchorPlacement>, auto_bottom: bool) -> String {
    let Some(a) = anchor else {
        return String::new();
    };
    let mut out = format!(
        "left:{};right:{};top:{};--hm-pool-width:{};--hm-pool-height:{};",
        a.left, a.right, a.top, a.width, a.height
    );
    if auto_bottom {
        out.push_str("bottom:auto;");
    }
    out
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
    show_summon_stats: bool,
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
    let annotation = card
        .retained_cost
        .map(|cost| tr.fmt("pop.retainedHandCost", &[("n", &cost.to_string())]))
        .or_else(|| {
            card.generation_cost
                .map(|cost| tr.fmt("pop.generatedHandCost", &[("n", &cost.to_string())]))
        })
        .or_else(|| {
            card.generation_discount
                .map(|amount| tr.fmt("pop.generatedDiscount", &[("n", &amount.to_string())]))
        })
        .or_else(|| {
            card.attack
                .zip(card.health)
                .filter(|_| show_summon_stats)
                .map(|(attack, health)| format!("{attack}/{health}"))
        });
    if let Some(stats) = annotation {
        if let (Ok(wrap), Ok(span)) = (doc.create_element("div"), doc.create_element("span")) {
            wrap.set_class_name("hm-pool-summon");
            span.set_class_name("hm-pool-summon-stats");
            span.set_text_content(Some(&stats));
            let _ = wrap.append_child(&art);
            let _ = wrap.append_child(&span);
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
                    group.show_summon_stats,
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
    let _ = sentinel.set_attribute("style", "height:1px");
    let _ = section.append_child(&sentinel);

    let shown = Rc::new(Cell::new(initial));
    let cards = Rc::new(group.cards.clone());
    let grid_cb = grid.clone();
    let sentinel_cb = sentinel.clone();
    let lang_cb = lang.to_owned();
    let show_stats = group.show_summon_stats;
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
                append_card_dom(&doc, &grid_cb, tr, cards.get(i), &lang_cb, show_stats);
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
            append_card_dom(doc, grid, tr, group.cards.get(i), lang, show_stats);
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
fn update_hover_style(s: &TooltipState) {
    let Some(el) = s.hover_el.as_ref() else {
        return;
    };
    let anchor = if s.opp.is_empty() {
        s.native_anchor.as_ref()
    } else {
        s.opp_anchor.as_ref()
    };
    let css = anchor_css(anchor, true);
    if css.is_empty() {
        let _ = el.remove_attribute("style");
    } else {
        let _ = el.set_attribute("style", &css);
    }
}

#[inline(never)]
fn render_hover_dom(s: &mut TooltipState) {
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
fn update_played_style(s: &TooltipState) {
    let Some(el) = s.played_el.as_ref() else {
        return;
    };
    let css = anchor_css(s.played_anchor.as_ref(), false);
    if css.is_empty() {
        let _ = el.remove_attribute("style");
    } else {
        let _ = el.set_attribute("style", &css);
    }
}

#[inline(never)]
fn render_played_dom(s: &mut TooltipState) {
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
fn render_played_results(s: &mut TooltipState) {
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
