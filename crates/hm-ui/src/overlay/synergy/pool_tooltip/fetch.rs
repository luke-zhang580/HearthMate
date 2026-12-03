//! 池浮层的异步详情查询（已出牌行、发掘计数器与对手悬停卡）。

use std::time::Duration;

use hm_contract::card_id::strip_set_prefix;
use hm_contract::types::{CardLiteVM, CardQueryContext, MatchSide};
use leptos::prelude::*;
use web_sys::Element;

use super::anchor::played_anchor_style;
use super::dom::{render_hover_dom, render_played_dom, render_played_results};
use super::groups::{current, groups, match_started, push_related};
use super::{
    close_hover, close_played, current_ctx, with_state, Group, PlayedContent, PlayedPanel, Query,
    StatsDisplay, EXCAVATE, QUERY, STATE,
};
use crate::components::card_details::fetch_details;
use crate::overlay::synergy::{attrs, OverlayCtx};

pub(super) const PLAYED_ROW: &str =
    ":is([data-opp-played='1'],[data-opp-summoned='1'])[data-card-id]";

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
        .get_attribute(attrs::CARD_ID)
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

pub(super) fn pool_revision(ctx: OverlayCtx) -> (Option<u64>, u64) {
    ctx.state.with_untracked(|state| {
        state.as_ref().map_or((None, 0), |state| {
            (
                state.overlay.as_ref().and_then(|vm| vm.power_revision),
                state.cards_db.revision,
            )
        })
    })
}

pub(super) fn refresh_played() {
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
        let symphony = card_id == "ETC_085";
        let alarashi = strip_set_prefix(&card_id) == "EDR_493";
        let (deck_result, earlier_deck_result) =
            if matches!(card_id.as_str(), "CAP_402" | "CAP_404") {
                ("pop.putIntoDeckThisTime", "pop.previouslyPutIntoDeck")
            } else {
                ("pop.discoverShuffled", "pop.earlierDiscoverShuffled")
            };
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
                    stats_display: None,
                });
            }
            if d.query_side == Some(MatchSide::Opp) {
                let (selected, earlier_selected) = if symphony {
                    ("pop.performedMovement", "pop.earlierPerformedMovement")
                } else {
                    ("pop.discoverSelected", "pop.earlierDiscoverSelected")
                };
                for (label, cards) in [
                    (selected, d.discover_selected),
                    (deck_result, d.discover_shuffled),
                    (earlier_selected, d.earlier_discover_selected),
                    (earlier_deck_result, d.earlier_discover_shuffled),
                    ("pop.playedSummons", d.played_summons),
                    ("pop.playedEquips", d.played_equips),
                    ("pop.summonedForUs", d.summoned_for_us),
                    ("pop.equippedForUs", d.equipped_for_us),
                    ("pop.earlierPlaySummons", d.earlier_play_summons),
                    ("pop.earlierPlayEquips", d.earlier_play_equips),
                    ("pop.earlierSummonedForUs", d.earlier_summoned_for_us),
                    ("pop.earlierEquippedForUs", d.earlier_equipped_for_us),
                    ("pop.givenToUs", d.given_to_us),
                    ("pop.earlierGivenToUs", d.earlier_given_to_us),
                    ("pop.laterSummons", d.later_summons),
                    ("pop.triggerGifts", d.trigger_gifts),
                    ("pop.triggerReveals", d.trigger_reveals),
                    ("pop.locationReveals", d.location_reveals),
                    ("pop.deckCasts", d.deck_casts),
                    ("pop.earlierDeckCasts", d.earlier_deck_casts),
                    ("pop.deckCastSummons", d.deck_cast_summons),
                    ("pop.earlierDeckCastSummons", d.earlier_deck_cast_summons),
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
                            stats_display: match label {
                                "pop.playedSummons"
                                | "pop.earlierPlaySummons"
                                | "pop.summonedForUs"
                                | "pop.earlierSummonedForUs"
                                | "pop.laterSummons"
                                | "pop.deckCastSummons"
                                | "pop.earlierDeckCastSummons" => Some(StatsDisplay::OnSummon),
                                "pop.playedReveals" | "pop.earlierPlayReveals" if alarashi => {
                                    Some(StatsDisplay::OnTransform)
                                }
                                _ => None,
                            },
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
            push_related(
                ctx,
                &mut groups,
                d.card.as_ref(),
                if selected_option {
                    "pop.otherRelated"
                } else {
                    "pop.related"
                },
                tokens,
            );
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

pub(super) fn excavate_selector(side: MatchSide) -> &'static str {
    match side {
        MatchSide::Me => "#deck-counters [data-counter='excavate']",
        MatchSide::Opp => "#opp-counters [data-counter='excavate']",
    }
}

pub(super) fn sync_excavate(query: CardQueryContext) {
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

pub(super) fn sync_opponent(query: Option<Query>) {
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
            stats_display: None,
        });
    }
    if !preview.selected_gifts.is_empty() {
        panels.push(Group {
            label: ctx.tr.get("overlay.selectedDarkGift"),
            cards: preview.selected_gifts.clone(),
            highlight: false,
            unknown: 0,
            stats_display: None,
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
            stats_display: None,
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
                                                | "pop.currentHandPoisonous"
                                                | "pop.currentHandSpellDamage"
                                                | "pop.currentHandStealth"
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
                            stats_display: None,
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
