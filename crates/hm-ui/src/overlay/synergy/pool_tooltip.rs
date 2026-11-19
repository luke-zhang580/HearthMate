use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use hm_contract::types::{
    AffectKind, CardDetailVM, CardLiteVM, CardQueryContext, DynamicRelatedKind, DynamicRelatedVM,
    MatchSide, OracleKind, PoolSource, PossibleCardVM,
};
use leptos::prelude::*;
use leptos::tachys::html::style::style as inline_style;
use wasm_bindgen::JsCast;
use web_sys::Element;

use super::OverlayCtx;
use crate::overlay::geometry::Rect;
use crate::components::{card_art_pool_face, card_details::fetch_details};

#[derive(Clone, PartialEq)]
struct Group {
    label: String,
    cards: Vec<CardLiteVM>,
    highlight: bool,
    unknown: usize,
    show_summon_stats: bool,
}

#[derive(Clone, Copy)]
struct Signals {
    ctx: OverlayCtx,
    hover: RwSignal<Vec<Group>>,
    opp: RwSignal<Vec<Group>>,
    hover_match: RwSignal<Option<i64>>,
    native_anchor: RwSignal<Option<AnchorPlacement>>,
    opp_anchor: RwSignal<Option<AnchorPlacement>>,
    hold_active: RwSignal<bool>,
    dismissed: RwSignal<bool>,
    played: RwSignal<Option<PlayedPanel>, LocalStorage>,
    played_content: RwSignal<PlayedContent>,
    played_anchor: RwSignal<Option<AnchorPlacement>>,
    played_request: RwSignal<u64>,
    opp_request: RwSignal<u64>,
    opp_fetching: RwSignal<bool>,
    fixed_shift_loaded: RwSignal<bool>,
    fixed_excavate: RwSignal<Option<(hm_contract::types::UiText, u64)>>,
    opp_revision: RwSignal<Option<(Option<u64>, u64)>>,
}

impl Signals {
    fn keeps_current_pool(self) -> bool {
        self.hold_active.get_untracked()
            && (self.dismissed.get_untracked() || self.has_hover_groups())
    }

    fn has_hover_groups(self) -> bool {
        !self.hover.with_untracked(Vec::is_empty) || !self.opp.with_untracked(Vec::is_empty)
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

pub(in crate::overlay) fn close_played() {
    if let Some(s) = SIGNALS.with_borrow(|s| *s) {
        let row = s.played.with_untracked(|p| p.as_ref().map(|p| p.row.clone()));
        if let Some(row) = row {
            let _ = row.set_attribute("aria-expanded", "false");
            s.played.set(None);
            s.played_anchor.set(None);
        }
    }
}

pub(in crate::overlay) fn close_hover() {
    let Some(s) = SIGNALS.with_borrow(|s| *s) else { return };
    // Invalidate a pending hidden-hand lookup even before its first group is visible.
    let had_query = QUERY.with_borrow_mut(|active| active.take().is_some());
    let had_counter = EXCAVATE.with_borrow_mut(|slot| slot.take().is_some());
    if !had_counter && !had_query && !s.has_hover_groups() {
        return;
    }
    s.opp_request.update(|id| *id = id.wrapping_add(1));
    s.opp_fetching.set(false);
    s.dismissed.set(s.hold_active.get_untracked());
    s.opp.set(Vec::new());
    s.hover.set(Vec::new());
    s.hover_match.set(None);
}

/// Open the card-image panel from a public opponent play row. Other clicks
/// dismiss it, while controls and scrolling inside it keep it open.
pub(in crate::overlay) fn click_played(target: &Element) -> bool {
    let Some(s) = SIGNALS.with_borrow(|s| *s) else {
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
    let Some(card_id) = row.get_attribute("data-card-id").filter(|id| !id.is_empty()) else {
        return false;
    };
    if s.played.with_untracked(|p| p.as_ref().is_some_and(|p| p.row == row)) {
        close_played();
        return true;
    }
    let Some((name, premium)) = s.ctx.frame.opp.with_untracked(|opp| {
        let opp = opp.as_ref()?;
        if row.has_attribute("data-opp-summoned") {
            return opp.summoned.iter().find(|c| c.card_id == card_id).map(|c| (c.name.clone(), 0));
        }
        let card = opp.played.iter().find(|c| c.card_id == card_id)?;
        Some((card.name.clone(), u8::try_from(card.premium.unwrap_or(0)).unwrap_or(0)))
    }) else {
        return false;
    };
    let request = s.played_request.get_untracked().wrapping_add(1);
    s.played_request.set(request);
    let started = match_started(s.ctx);
    let Some(anchor) = played_anchor_style(&row) else { return false };
    close_played();
    s.played_anchor.set(Some(anchor));
    let _ = row.set_attribute("aria-expanded", "true");
    s.played_content.set(PlayedContent::Loading);
    s.played.set(Some(PlayedPanel {
        request,
        card_id: card_id.clone(),
        row,
        started,
        name,
        premium,
        fetched_revision: None,
        fetching: false,
    }));
    refresh_played(s);
    true
}

fn pool_revision(s: Signals) -> (Option<u64>, u64) {
    s.ctx.state.with_untracked(|state| {
        state.as_ref().map_or((None, 0), |state| {
            (state.overlay.as_ref().and_then(|vm| vm.power_revision), state.cards_db.revision)
        })
    })
}

fn refresh_played(s: Signals) {
    let revision = pool_revision(s);
    let mut query = None;
    s.played.update_untracked(|panel| {
        if let Some(panel) = panel.as_mut().filter(|p| !p.fetching
            && played_needs_refresh(p.fetched_revision, revision)) {
            panel.fetching = true;
            query = Some((panel.request, panel.card_id.clone(), panel.premium, panel.started));
        }
    });
    let Some((request, card_id, premium, started)) = query else { return };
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
        if s.played.try_with_untracked(|p| p.as_ref().is_some_and(|p| p.request == request)) != Some(true) {
            return;
        }
        if match_started(s.ctx) != started {
            close_played();
            return;
        }
        let content = detail.map_or(PlayedContent::Unavailable, |d| {
            let candidates = if d.query_side == Some(MatchSide::Opp) {
                groups(s.ctx, &d)
            } else {
                Vec::new()
            };
            let mut groups = Vec::new();
            let selected_option = d.query_side == Some(MatchSide::Opp) && d.played_choice.is_some();
            if let Some(choice) = d.played_choice.filter(|_| selected_option) {
                groups.push(Group {
                    label: s.ctx.tr.get("pop.playedChoice"), cards: vec![choice], unknown: 0,
                    highlight: false, show_summon_stats: false,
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
                            label: s.ctx.tr.get(label),
                            cards,
                            highlight: false,
                            unknown: 0,
                            show_summon_stats: matches!(label, "pop.playedSummons" | "pop.earlierPlaySummons"),
                        });
                    }
                }
            }
            let tokens = d.related.into_iter().filter(|card| {
                !groups.iter().chain(&candidates)
                    .any(|group| group.cards.iter().any(|c| c.card_id == card.card_id))
            }).collect::<Vec<_>>();
            if !tokens.is_empty() {
                groups.push(Group {
                    label: s.ctx.tr.get(if selected_option { "pop.otherRelated" } else { "pop.related" }),
                    cards: tokens,
                    highlight: false,
                    unknown: 0,
                    show_summon_stats: false,
                });
            }
            groups.extend(candidates);
            PlayedContent::Ready(groups)
        });
        s.played.update_untracked(|panel| {
            if let Some(panel) = panel {
                panel.fetched_revision = Some(revision);
            }
        });
        if s.played_content.with_untracked(|previous| *previous != content
            && (!matches!(content, PlayedContent::Unavailable) || matches!(previous, PlayedContent::Loading)))
        {
            s.played_content.set(content);
        }
        // Coalesce log bursts and leave the current grid usable during refresh.
        set_timeout(move || {
            s.played.try_update_untracked(|panel| {
                if let Some(panel) = panel.as_mut().filter(|p| p.request == request) {
                    panel.fetching = false;
                }
            });
            if s.played.try_with_untracked(|p| p.as_ref().is_some_and(|p| p.request == request)) == Some(true) {
                refresh_played(s);
            }
        }, Duration::from_millis(150));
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
    static SIGNALS: RefCell<Option<Signals>> = const { RefCell::new(None) };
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
    let abilities = detail.card.as_ref().and_then(|card| match card.card_id.as_str() {
        "BE_009" => Some(("pop.oldGodAbilities", ["BE_009t1", "BE_009t2", "BE_009t3", "BE_009t4"])),
        "BE_013" => Some(("pop.oldGodAbilities", ["BE_013t1", "BE_013t2", "BE_013t3", "BE_013t4"])),
        "BE_017" => Some(("pop.nzothAbilities", ["BE_017t3", "BE_017t4", "BE_017t5", "BE_017t6"])),
        "BE_784" => Some(("pop.oldGodAbilities", ["BE_784t1", "BE_784t2", "BE_784t3", "BE_784t4"])),
        _ => None,
    });
    if let Some((label, ids)) = abilities.filter(|_| detail.query_side.is_some()) {
        let abilities: Vec<_> = ids.iter()
            .filter_map(|id| detail.related.iter().find(|card| card.card_id == *id).cloned())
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
    let pools = detail.observed_choices.iter().chain(detail
        .dynamic
        .iter()
        .filter(|_| detail.dynamic_parts.is_none()))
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
                    Some(("observedChoice", n)) => ctx.tr.fmt("pop.observedChoiceNumber", &[("n", n)]),
                    Some(("handTransformCost", costs)) if costs.contains(':') => {
                        let (before, after) = costs.split_once(':').unwrap_or_default();
                        ctx.tr.fmt("pop.handTransformCost", &[("from", before), ("to", after)])
                    }
                    Some(("latestAttack", attack)) => {
                        ctx.tr.fmt("pop.latestAttack", &[("attack", attack)])
                    }
                    Some(("earlierAttack", attack)) => {
                        ctx.tr.fmt("pop.earlierAttack", &[("attack", attack)])
                    }
                    Some((period @ ("latestRunes" | "earlierRunes"), mask)) => {
                        let mask = mask.parse::<u8>().unwrap_or_default();
                        let runes: Vec<_> = [(1, "pop.pool_blood"), (2, "pop.pool_frost"), (4, "pop.pool_unholy")]
                            .into_iter().filter(|(bit, _)| mask & bit != 0).map(|(_, key)| ctx.tr.get(key)).collect();
                        let label = if runes.is_empty() { ctx.tr.get("pop.anyRune") } else { runes.join(" + ") };
                        ctx.tr.fmt(&format!("pop.{period}"), &[("runes", &label)])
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
        result.insert(0, Group {
            label: crate::ui_text::render(ctx.tr, note, ""), cards: Vec::new(),
            highlight: true, unknown: 0, show_summon_stats: false,
        });
    }
    if let Some(condition) = detail.condition.as_ref().filter(|pool| {
        !pool.cards.is_empty() || matches!(pool.title_key.as_deref(), Some(
            "pop.conditionMet" | "pop.conditionNeedsMurloc" | "pop.conditionNeedsTreant" | "pop.conditionNeedsMech"
        ))
    }) {
        result.insert(0, Group {
            label: pool_label(ctx, condition),
            cards: condition.cards.clone(),
            highlight: true,
            unknown: 0,
            show_summon_stats: false,
        });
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
    let xavius = detail.card.as_ref().is_some_and(|card| card.card_id == "EDR_856");
    let partial_deck = detail.dynamic.as_ref().is_some_and(|pool| {
        pool.title_key.as_deref() == Some("pop.confirmedDeckCandidates")
    });
    if detail.query_side == Some(MatchSide::Me) && !detail.related.is_empty()
        && (xavius || partial_deck || result.is_empty())
    {
        let label = if xavius && detail.related.iter().all(|card| card.card_id.starts_with("EDR_100t")) {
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
    let Some(s) = SIGNALS.with_borrow(|s| *s) else {
        return;
    };
    if s.keeps_current_pool() {
        return;
    }
    let panels = detail
        .filter(|d| d.query_side.is_some() && s.ctx.solo.is_none())
        .map_or_else(Vec::new, |d| groups(s.ctx, d));
    s.native_anchor.set(point.and_then(native_anchor_style));
    if s.hover.with_untracked(|previous| *previous != panels) {
        s.hover_match.set(if panels.is_empty() {
            None
        } else {
            match_started(s.ctx)
        });
        s.hover.set(panels);
    }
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
        if !ctx.frame.settings.with_untracked(|s| s.as_ref().is_some_and(|s| s.show_discover)) {
            return None;
        }
        return ctx.frame.discover.with_untracked(|d| {
            let choice = d.as_ref()?.cards.iter().find(|c| {
                (c.entity_id == query.entity && c.card_id == query.card_id)
                    || c.dark_gift.as_ref().is_some_and(|g| g.entity_id == query.entity && g.card_id == query.card_id)
            })?;
            let mut faces = vec![PossibleCardVM {
                card_id: choice.card_id.clone(), name: choice.name.clone(), cost: choice.cost,
            }];
            if let Some(gift) = &choice.dark_gift {
                faces.push(PossibleCardVM {
                    card_id: gift.card_id.clone(), name: gift.name.clone(), cost: gift.cost,
                });
            }
            Some(CardPreview { cards: Some(faces), ..Default::default() })
        });
    }
    ctx.state.with_untracked(|state| {
        let state = state.as_ref()?;
        state.opp
            .hand
            .iter()
            .find(|c| {
                c.entity_id == query.entity
                    && match c.card_id.as_deref().filter(|id| !id.is_empty()) {
                        Some(id) => id == query.card_id && (c.live_creator_pool == Some(true)
                            || c.selected_dark_gifts.as_ref().is_some_and(|g| !g.is_empty())
                            || c.unchosen_options.as_ref().is_some_and(|cards| !cards.is_empty())),
                        None => query.card_id.is_empty()
                            || c.pool_anchor_id() == Some(query.card_id.as_str()),
                    }
            })
            .map(|card| CardPreview {
                cards: card.possible_cards.clone(),
                selected_gifts: card.selected_dark_gifts.clone().unwrap_or_default(),
                unchosen: card.unchosen_options.clone().unwrap_or_default(),
                choice_source: card.choice_source_name.clone(),
                live: card.live_creator_pool == Some(true),
                transform_cost: card.shifting_source_card_id.as_ref().and(card.generation_cost),
                transform_class: card.transform_class.clone(),
                transform_faction_hero: card.transform_faction_hero.clone(),
                mirror_roll: card.mirror_roll,
                fixed_shift: Some(state.game.format_type.as_deref().unwrap_or_default())
                    .filter(|format| card.mirror_roll.is_some() || (matches!(*format, "FT_STANDARD" | "FT_WILD")
                        && card.shifting_source_card_id.is_some()
                        && !hm_contract::game_type::is_arena_type(state.game.game_type.as_deref())))
                    .map(|format| (format.to_owned(), state.lang.clone(), state.cards_db.revision)),
                forged: card.forged == Some(true),
            })
    })
}

pub(in crate::overlay) fn reconcile() {
    let Some(s) = SIGNALS.with_borrow(|s| *s) else {
        return;
    };
    if s.hover_match
        .get_untracked()
        .is_some_and(|started| match_started(s.ctx) != Some(started))
    {
        s.hover.set(Vec::new());
        s.hover_match.set(None);
        s.dismissed.set(false);
    }
    sync_played_anchor();
    let counter = EXCAVATE.with_borrow(Clone::clone);
    if let Some(query) = counter {
        let badge = crate::bridge::document().and_then(|doc| doc.query_selector(excavate_selector(query.side)).ok().flatten());
        if match_started(s.ctx) == Some(query.match_started_at) && badge.is_some_and(|b| b.get_bounding_client_rect().width() > 0.0) {
            sync_excavate(s, query);
        } else {
            close_hover();
        }
        return;
    }
    let query = QUERY.with_borrow(|active| active.as_ref().map(|(query, _)| query.clone()));
    sync_opponent(s, query);
}

pub(in crate::overlay) fn sync_played_anchor() {
    let Some(s) = SIGNALS.with_borrow(|s| *s) else { return };
    let Some((mut row, started, card_id)) = s.played.with_untracked(|p| {
        p.as_ref().map(|p| (p.row.clone(), p.started, p.card_id.clone()))
    }) else { return };
    // Counts and late reveals rebuild the row while its details are open.
    // Rebind within the same section: a summoned copy may also have a played row.
    if match_started(s.ctx) == started && !row.is_connected() {
        let summoned = row.has_attribute("data-opp-summoned");
        let replacement = crate::bridge::document()
            .and_then(|doc| doc.query_selector_all(PLAYED_ROW).ok())
            .and_then(|rows| (0..rows.length()).find_map(|i| {
                let element = rows.item(i)?.dyn_into::<Element>().ok()?;
                (element.has_attribute("data-opp-summoned") == summoned
                    && element.get_attribute("data-card-id").as_deref() == Some(card_id.as_str()))
                    .then_some(element)
            }));
        if let Some(replacement) = replacement {
            let _ = replacement.set_attribute("aria-expanded", "true");
            row = replacement;
            s.played.update_untracked(|panel| {
                if let Some(panel) = panel { panel.row = row.clone(); }
            });
        }
    }
    let anchor = if match_started(s.ctx) == started {
        played_anchor_style(&row)
    } else {
        None
    };
    if anchor.is_none() {
        close_played();
    } else if s.played_anchor.with_untracked(|previous| *previous != anchor) {
        s.played_anchor.set(anchor);
    }
}

pub(in crate::overlay) fn opponent(node: Option<Element>) {
    let Some(s) = SIGNALS.with_borrow(|s| *s) else {
        return;
    };
    if s.keeps_current_pool() {
        return;
    }
    super::hover_effect_row(s.ctx, node.as_ref());
    if let Some((badge, side, started)) = node.as_ref().and_then(|node| {
        [MatchSide::Me, MatchSide::Opp].into_iter().find_map(|side| {
            Some((node.closest(excavate_selector(side)).ok()??, side, match_started(s.ctx)?))
        })
    }) {
        let placement = anchor_style(&badge, 550.0, 160.0, 0.0, false);
        if s.opp_anchor.get_untracked() != placement { s.opp_anchor.set(placement); }
        sync_excavate(s, CardQueryContext { side, entity_id: None, match_started_at: started });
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
            .closest("[data-card-side]")
            .ok()??
            .get_attribute("data-card-side")?;
        let side = match side.as_str() {
            "me" if anchor.closest(".discover-block").ok().flatten().is_some() => MatchSide::Me,
            "opp" => MatchSide::Opp,
            _ => return None,
        };
        let query = Query {
            side,
            entity: anchor.get_attribute("data-entity-id")?.parse().ok()?,
            card_id: anchor.get_attribute("data-card-id").unwrap_or_default(),
            started: match_started(s.ctx)?,
        };
        Some((query, anchor))
    });
    let query = source.map(|(query, anchor)| {
        let placement = anchor_style(&anchor, 550.0, 160.0, 0.0, false);
        if s.opp_anchor.get_untracked() != placement {
            s.opp_anchor.set(placement);
        }
        query
    });
    sync_opponent(s, query);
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
        Rect { x: rect.left(), y: rect.top(), w: rect.width(), h: rect.height() },
        viewport_size()?, max_width, min_width, min_viewport_share, allow_overlap, &[],
    )
}

fn played_anchor_style(row: &Element) -> Option<AnchorPlacement> {
    let viewport @ (width, height) = viewport_size()?;
    let body = row.closest("#opp-body").ok().flatten()?.get_bounding_client_rect();
    let row = row.get_bounding_client_rect();
    let left = row.left().max(body.left()).max(0.0);
    let top = row.top().max(body.top()).max(0.0);
    let right = row.right().min(body.right()).min(width);
    let bottom = row.bottom().min(body.bottom()).min(height);
    if right <= left || bottom <= top {
        return None;
    }
    let x = body.left().max(0.0);
    let panel = Rect { x, y: top, w: body.right().min(width) - x, h: bottom - top };
    place_anchor(panel, viewport, 760.0, 320.0, 0.72, true, &visible_tracker_rects(&["deck-panel"]))
}

fn viewport_size() -> Option<(f64, f64)> {
    let root = crate::bridge::document()?.document_element()?;
    Some((f64::from(root.client_width()), f64::from(root.client_height())))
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
    let rect = Rect { x: left, y: top, w: right - left, h: bottom - top };
    place_anchor(rect, viewport, 550.0, 160.0, 0.5, true, &visible_tracker_rects(&["deck-panel", "opp-panel"]))
}

fn visible_tracker_rects(ids: &[&str]) -> Vec<Rect> {
    let Some(doc) = crate::bridge::document() else { return Vec::new() };
    ids.iter()
        .filter_map(|id| doc.get_element_by_id(id))
        .filter(|element| !element.class_list().contains("hidden"))
        .map(|element| element.get_bounding_client_rect())
        .filter(|bounds| bounds.width() > 0.0 && bounds.height() > 0.0)
        .map(|bounds| Rect { x: bounds.left(), y: bounds.top(), w: bounds.width(), h: bounds.height() })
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
    let top = rect.y.clamp(8.0, (height - min_height).max(8.0));
    let panel_height = (height - top - 8.0).min(800.0);
    let (mut clear_left, mut clear_right) = (left, right);
    for panel in avoid.iter().filter(|panel| panel.y < top + panel_height && panel.y + panel.h > top) {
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
            left: format!("{}px", (width - panel_width) / 2.0),
            right: "auto".to_owned(),
            top: format!("{top}px"),
            width: format!("{panel_width}px"),
            height: format!("{}px", available.clamp(0.0, 800.0)),
        });
    } else if right >= max_width || right >= left {
        (format!("{}px", rect.x + rect.w + 8.0), "auto".to_owned(), right)
    } else {
        ("auto".to_owned(), format!("{}px", width - rect.x + 8.0), left)
    };
    if available < min_width {
        return None;
    }
    Some(AnchorPlacement {
        left,
        right,
        top: format!("{top}px"),
        width: format!("{}px", available.min(max_width)),
        height: format!("{panel_height}px"),
    })
}

fn excavate_selector(side: MatchSide) -> &'static str {
    match side {
        MatchSide::Me => "#deck-counters [data-counter='excavate']",
        MatchSide::Opp => "#opp-counters [data-counter='excavate']",
    }
}

fn sync_excavate(s: Signals, query: CardQueryContext) {
    let revision = pool_revision(s);
    let side = match query.side {
        MatchSide::Me => hm_contract::counters::CounterSide::Mine,
        MatchSide::Opp => hm_contract::counters::CounterSide::Opp,
    };
    let badge_version = s.ctx.frame.badges.with_untracked(|badges| badges.iter()
        .find(|b| b.side == side && b.id == hm_contract::types::SpecialCounterId::Excavate)
        .map(|b| (b.text.clone(), revision.1)));
    let changed = EXCAVATE.with_borrow(|slot| slot.as_ref() != Some(&query));
    if !changed && badge_version.is_some() && s.fixed_excavate.get_untracked() == badge_version {
        return;
    }
    if changed {
        s.fixed_excavate.set(None);
        QUERY.with_borrow_mut(|slot| { slot.take(); });
        EXCAVATE.with_borrow_mut(|slot| *slot = Some(query.clone()));
        s.opp.set(Vec::new());
    } else if s.opp_fetching.get_untracked() || s.opp_revision.get_untracked() == Some(revision) {
        return;
    }
    let request = s.opp_request.get_untracked().wrapping_add(1);
    s.opp_request.set(request);
    s.opp_revision.set(Some(revision));
    s.opp_fetching.set(true);
    leptos::task::spawn_local(async move {
        let detail = crate::components::card_details::fetch_excavate_preview(query.clone()).await;
        if s.opp_request.try_get_untracked() != Some(request) { return; }
        s.opp_fetching.set(false);
        if match_started(s.ctx) != Some(query.match_started_at) { close_hover(); return; }
        let detail = detail.filter(|d| d.query_side == Some(query.side));
        // The first three pools depend only on the badge tier and card database.
        // Legendary effects can change with every death or board update.
        let fixed = detail.as_ref().and_then(|d| d.condition.as_ref())
            .is_some_and(|p| matches!(p.title_key.as_deref(), Some(
                "pop.nextExcavate1" | "pop.nextExcavate2" | "pop.nextExcavate3"
            )));
        s.fixed_excavate.set(if fixed { badge_version } else { None });
        let panels = detail.map_or_else(Vec::new, |d| groups(s.ctx, &d));
        if s.opp.with_untracked(|prev| prev != &panels) { s.opp.set(panels); }
        if pool_revision(s) != revision { sync_excavate(s, query); }
    });
}

fn sync_opponent(s: Signals, query: Option<Query>) {
    let active = query.and_then(|query| Some((query.clone(), current(s.ctx, &query)?)));
    let changed = QUERY.with_borrow_mut(|last| {
        if *last == active {
            return false;
        }
        last.clone_from(&active);
        true
    });
    let revision = pool_revision(s);
    if changed {
        s.fixed_shift_loaded.set(false);
    } else {
        let refreshable = active.as_ref().is_some_and(|(_, p)| p.live
            && p.cards.as_ref().is_none_or(Vec::is_empty)
            && (p.fixed_shift.is_none() || !s.fixed_shift_loaded.get_untracked()));
        if !refreshable || s.opp_fetching.get_untracked() || s.opp_revision.get_untracked() == Some(revision) {
            return;
        }
    }
    let request = s.opp_request.get_untracked().wrapping_add(1);
    s.opp_request.set(request);
    s.opp_fetching.set(false);
    let Some((q, preview)) = active else {
        s.opp.set(Vec::new());
        return;
    };
    let mut panels = Vec::new();
    if !preview.unchosen.is_empty() {
        panels.push(Group {
            label: preview.choice_source.as_deref().map_or_else(|| s.ctx.tr.get("overlay.unchosenOptions"),
                |source| s.ctx.tr.fmt("overlay.unchosenOptionsFrom", &[("source", source)])),
            cards: preview.unchosen.clone(),
            highlight: false,
            unknown: 0,
            show_summon_stats: false,
        });
    }
    if !preview.selected_gifts.is_empty() {
        panels.push(Group {
            label: s.ctx.tr.get("overlay.selectedDarkGift"),
            cards: preview.selected_gifts.clone(),
            highlight: false,
            unknown: 0,
            show_summon_stats: false,
        });
    }
    if let Some(cards) = preview.cards.as_ref().filter(|cards| !cards.is_empty()) {
        panels.push(Group {
            label: s.ctx.tr.get(if q.side == MatchSide::Me { "overlay.discover" } else { "pop.possiblePool" }),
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
        s.opp.set(panels);
    } else if preview.live && !q.card_id.is_empty() {
        if changed {
            s.opp.set(panels.clone());
        }
        s.opp_revision.set(Some(revision));
        s.opp_fetching.set(true);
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
            if s.opp_request.try_get_untracked() != Some(request) {
                return;
            }
            s.opp_fetching.set(false);
            if QUERY.with_borrow(|last| {
                last.as_ref()
                    .is_some_and(|(query, data)| query == &q && data == &preview)
            }) && current(s.ctx, &q).as_ref() == Some(&preview)
            {
                if let Some(detail) = detail.filter(|d| d.query_side == Some(MatchSide::Opp)) {
                    let empty_transform = preview.live && preview.transform_cost.is_some()
                        && matches!(q.card_id.as_str(), "TTN_485" | "RLK_545")
                        && detail.dynamic.is_none();
                    s.fixed_shift_loaded.set(preview.fixed_shift.is_some()
                        && (empty_transform || detail.dynamic.as_ref().is_some_and(|pool|
                            preview.mirror_roll.is_some() || (matches!(pool.title_key.as_deref(), Some("pop.shiftingHandForms" | "pop.alarashiHandForms" | "pop.transformedHandForms"))
                                && !pool.cards.is_empty()))));
                    panels.extend(groups(s.ctx, &detail));
                    if empty_transform {
                        panels.push(Group {
                            label: s.ctx.tr.get("pop.noHandTransformResults"), cards: Vec::new(), unknown: 0,
                            highlight: false, show_summon_stats: false,
                        });
                    }
                }
                if s.opp.with_untracked(|previous| previous != &panels) {
                    s.opp.set(panels);
                }
                if pool_revision(s) != revision {
                    sync_opponent(s, Some(q));
                }
            }
        });
    } else {
        s.opp.set(panels);
    }
}

fn face(card_id: &str, label: String, lang: &str) -> impl IntoView {
    let src = card_art_pool_face(card_id, lang);
    let failed = RwSignal::new(false);
    view! {
        <div class="hm-pool-face">
            {move || if failed.get() || src.is_none() {
                view! { <span class="hm-pool-face-missing">{label.clone()}</span> }.into_any()
            } else {
                view! { <img src=src.clone() alt=label.clone() loading="lazy" decoding="async"
                    on:error=move |_| failed.set(true)/> }.into_any()
            }}
        </div>
    }
}

const HOVER_PREVIEW_COUNT: usize = 9;
const POOL_PAGE_SIZE: usize = 64;

struct PoolPageObserver {
    observer: web_sys::IntersectionObserver,
    _callback: wasm_bindgen::closure::Closure<dyn FnMut(js_sys::Array)>,
}

impl Drop for PoolPageObserver {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

fn page_sentinel(limit: RwSignal<usize>, count: usize) -> impl IntoView {
    let node = NodeRef::<leptos::html::Div>::new();
    let observer_slot = StoredValue::new_local(None::<PoolPageObserver>);
    node.on_load(move |element| {
        let callback = wasm_bindgen::closure::Closure::<dyn FnMut(js_sys::Array)>::new(
            move |entries: js_sys::Array| {
                if entries.iter().any(|entry| entry.unchecked_into::<web_sys::IntersectionObserverEntry>().is_intersecting()) {
                    limit.try_update(|n| *n = n.saturating_add(POOL_PAGE_SIZE).min(count));
                }
            },
        );
        if let Ok(observer) = web_sys::IntersectionObserver::new(callback.as_ref().unchecked_ref()) {
            observer.observe(&element);
            observer_slot.set_value(Some(PoolPageObserver { observer, _callback: callback }));
        } else {
            limit.set(count);
        }
    });
    view! { <div node_ref=node aria-hidden="true" style="height:1px"></div> }
}

fn pool_group(s: Signals, group: Group, lang: String, pinned: bool) -> impl IntoView {
    let count = group.cards.len().saturating_add(group.unknown);
    let limit = RwSignal::new(count.min(POOL_PAGE_SIZE));
    let cards = Arc::new(group.cards);
    let show_summon_stats = group.show_summon_stats;
    view! {
        <section class:hm-pool-synergy=group.highlight>
            <header class="hm-pool-header">
                <div class="hm-pool-heading">{group.label}{(count > 0).then(|| format!(" · {count}"))}</div>
            </header>
            {(count > 0).then(|| view! { <div class="hm-pool-grid">
                <For each=move || 0..if pinned || s.hold_active.get() { limit.get() } else { count.min(HOVER_PREVIEW_COUNT) }
                    key=|index| *index children=move |index| {
                        cards.get(index).map_or_else(
                            || view! { <div class="hm-pool-face hm-pool-back" aria-hidden="true"></div> }.into_any(),
                            |card| {
                                let cost = card.retained_cost.or(card.generation_cost).unwrap_or(card.cost);
                                let art = face(&card.card_id, format!("{} {}", cost, card.name), &lang);
                                let annotation = card.retained_cost.map(|cost|
                                    s.ctx.tr.fmt("pop.retainedHandCost", &[("n", &cost.to_string())])
                                ).or_else(|| card.generation_cost.map(|cost|
                                    s.ctx.tr.fmt("pop.generatedHandCost", &[("n", &cost.to_string())])
                                )).or_else(|| card.generation_discount.map(|amount|
                                    s.ctx.tr.fmt("pop.generatedDiscount", &[("n", &amount.to_string())])
                                )).or_else(|| card.attack.zip(card.health).filter(|_| show_summon_stats)
                                    .map(|(attack, health)| format!("{attack}/{health}")));
                                if let Some(stats) = annotation {
                                    view! { <div class="hm-pool-summon">
                                        {art}
                                        <span class="hm-pool-summon-stats">{stats}</span>
                                    </div> }.into_any()
                                } else {
                                    art.into_any()
                                }
                            },
                        )
                    }
                />
            </div> })}
            <Show when=move || (pinned || s.hold_active.get()) && limit.get() < count>
                <For each=move || [limit.get()] key=|end| *end
                    children=move |_| page_sentinel(limit, count)/>
            </Show>
        </section>
    }
}

#[component]
pub(in crate::overlay) fn PoolTooltip() -> impl IntoView {
    let s = Signals {
        ctx: crate::overlay::ctx::use_overlay(),
        hover: RwSignal::new(Vec::new()),
        opp: RwSignal::new(Vec::new()),
        hover_match: RwSignal::new(None),
        native_anchor: RwSignal::new(None),
        opp_anchor: RwSignal::new(None),
        hold_active: RwSignal::new(false),
        dismissed: RwSignal::new(false),
        played: RwSignal::new_local(None),
        played_content: RwSignal::new(PlayedContent::Loading),
        played_anchor: RwSignal::new(None),
        played_request: RwSignal::new(0),
        opp_request: RwSignal::new(0),
        opp_fetching: RwSignal::new(false),
        fixed_shift_loaded: RwSignal::new(false),
        fixed_excavate: RwSignal::new(None),
        opp_revision: RwSignal::new(None),
    };
    SIGNALS.with_borrow_mut(|slot| *slot = Some(s));
    Effect::new(move |previous| {
        let key = s.ctx.state.with(|state| state.as_ref().map(|state| (
            state.game.match_started_at,
            state.overlay.as_ref().and_then(|vm| vm.power_revision),
            state.cards_db.revision,
            state.game.game_type.clone(),
            state.game.format_type.clone(),
            state.lang.clone(),
        )));
        crate::state::on_key_change(previous, key, || {
            reconcile();
            refresh_played(s);
        })
    });
    if s.ctx.solo.is_some() {
        let viewport = super::super::layout::use_viewport();
        Effect::new(move |_| {
            viewport.track();
            super::super::layout::on_frame(sync_played_anchor);
        });
    }
    let event = hm_contract::ipc::events::OVERLAY_POOL_HOLD;
    if let Err(err) = crate::bridge::listen_event::<bool>(event, move |active| {
        if let Some(s) = SIGNALS.with_borrow(|slot| *slot) {
            s.hold_active.set(active);
        }
    }) {
        if err != crate::bridge::BridgeError::NoHost {
            leptos::logging::warn!("[hm-ui] {event}: {err}");
        }
    }
    if s.ctx.solo.is_none() {
        let event = hm_contract::ipc::events::OVERLAY_PLAYED_POOL_DISMISS;
        if let Err(err) = crate::bridge::listen_event::<u64>(event, move |request| {
            if s.played.with_untracked(|p| p.as_ref().is_some_and(|p| p.request == request)) {
                close_played();
            }
        }) {
            if err != crate::bridge::BridgeError::NoHost {
                leptos::logging::warn!("[hm-ui] {event}: {err}");
            }
        }
    }
    Effect::new(move |_| {
        if !s.ctx.panel_shown(super::super::ctx::PanelName::Opp)
            && s.played.with_untracked(Option::is_some)
        {
            close_played();
        }
    });
    Effect::new(move |prior| {
        let scrolling = s.hold_active.get();
        if prior == Some(true) && !scrolling {
            opponent(None);
            s.hover.set(Vec::new());
            s.hover_match.set(None);
            s.dismissed.set(false);
            super::invalidate_live_hover(s.ctx);
        }
        scrolling
    });
    on_cleanup(|| {
        let _ = SIGNALS.try_with(|slot| slot.replace(None));
        let _ = EXCAVATE.try_with(|slot| slot.replace(None));
        let _ = QUERY.try_with(|slot| slot.replace(None));
    });
    let hover_anchor = Memo::new(move |_| {
        if s.opp.with(Vec::is_empty) { s.native_anchor.get() } else { s.opp_anchor.get() }
    });
    let hover_visible = Memo::new(move |_| {
        s.played.with(Option::is_none)
            && (!s.opp.with(Vec::is_empty) || !s.hover.with(Vec::is_empty))
    });
    let hover_size = (
        inline_style(("--hm-pool-width", move || hover_anchor.with(|a| a.as_ref().map(|a| a.width.clone())))),
        inline_style(("--hm-pool-height", move || hover_anchor.with(|a| a.as_ref().map(|a| a.height.clone())))),
    );
    let scroll_hint = Memo::new(move |_| {
        let has_cards = |groups: &Vec<Group>| {
            groups.iter().any(|group| !group.cards.is_empty() || group.unknown > 0)
        };
        if !s.opp.with(has_cards) && !s.hover.with(has_cards) {
            return None;
        }
        let binding = s.ctx.frame.settings.with(|settings| {
            settings.as_ref().and_then(|v| v.pool_scroll_binding.clone())
        }).unwrap_or_else(hm_contract::hotkey::default_pool_hold);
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
    });
    view! {
        <div id="hm-pool-tooltip" hidden=move || !hover_visible.get()
            data-scroll=move || (hover_visible.get() && s.hold_active.get()).then_some("1")
            style:left=move || hover_anchor.with(|a| a.as_ref().map(|a| a.left.clone()))
            style:right=move || hover_anchor.with(|a| a.as_ref().map(|a| a.right.clone()))
            style:top=move || hover_anchor.with(|a| a.as_ref().map(|a| a.top.clone()))
            style:bottom=move || hover_anchor.with(|a| a.is_some().then_some("auto"))
            {..hover_size}>
            <header class="hm-hover-pool-controls">
                {move || scroll_hint.get().map(|hint| view! { <span>{hint}</span> })}
                <button type="button" hidden=move || !s.hold_active.get()
                    aria-label=s.ctx.tr.t("pop.playedPoolClose") on:click=move |_| close_hover()>"×"</button>
            </header>
            {move || {
                if s.played.with(Option::is_some) { return Vec::new(); }
                let mut groups = s.opp.get();
                if groups.is_empty() { groups = s.hover.get(); }
                let lang = s.ctx.frame.lang.get();
                groups.into_iter().map(|group| pool_group(s, group, lang.clone(), false)).collect_view()
            }}
        </div>
        {move || s.played.get().map(|panel| {
            let tr = s.ctx.tr;
            let lang = s.ctx.frame.lang.get();
            let source = face(&panel.card_id, panel.name.clone(), &lang);
            let accessible_name = panel.name.clone();
            let anchor = s.played_anchor;
            let size = (
                inline_style(("--hm-pool-width", move || anchor.with(|a| a.as_ref().map(|a| a.width.clone())))),
                inline_style(("--hm-pool-height", move || anchor.with(|a| a.as_ref().map(|a| a.height.clone())))),
            );
            view! {
                <aside id="hm-played-pool"
                    data-played-request=panel.request.to_string()
                    style:left=move || anchor.with(|a| a.as_ref().map(|a| a.left.clone()))
                    style:right=move || anchor.with(|a| a.as_ref().map(|a| a.right.clone()))
                    style:top=move || anchor.with(|a| a.as_ref().map(|a| a.top.clone()))
                    aria-label={accessible_name} {..size}>
                    <header class="hm-played-pool-head">
                        <strong>{panel.name}</strong>
                        <button type="button" aria-label=tr.t("pop.playedPoolClose") on:click=move |_| close_played()>"×"</button>
                    </header>
                    <div class="hm-played-pool-content">
                        <div class="hm-played-pool-source">{source}</div>
                        <div class="hm-played-pool-results">
                            {move || {
                                let (status, groups) = match s.played_content.get() {
                                    PlayedContent::Loading => (Some(tr.get("pop.playedPoolLoading")), Vec::new()),
                                    PlayedContent::Unavailable => (Some(tr.get("pop.playedPoolUnavailable")), Vec::new()),
                                    PlayedContent::Ready(groups) if groups.is_empty() => {
                                        (Some(tr.get("pop.playedPoolEmpty")), groups)
                                    }
                                    PlayedContent::Ready(groups) => (None, groups),
                                };
                                let groups = groups.into_iter()
                                    .map(|group| pool_group(s, group, lang.clone(), true)).collect_view();
                                view! {
                                    {status.map(|text| view! { <div class="hm-played-pool-status" role="status">{text}</div> })}
                                    {groups}
                                }
                            }}
                        </div>
                    </div>
                </aside>
            }
        })}
    }
}
