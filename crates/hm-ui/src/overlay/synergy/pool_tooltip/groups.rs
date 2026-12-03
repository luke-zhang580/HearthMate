//! 池浮层分组组装与当前对手/发现手牌预览提取。

use hm_contract::types::{
    AffectKind, CardDetailVM, CardLiteVM, DynamicRelatedKind, DynamicRelatedVM, MatchSide,
    OracleKind, PoolSource, PossibleCardVM,
};
use leptos::prelude::*;

use super::{CardPreview, Group, Query};
use crate::overlay::synergy::OverlayCtx;

pub(super) fn pool_label(ctx: OverlayCtx, pool: &DynamicRelatedVM) -> String {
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

pub(super) fn groups(ctx: OverlayCtx, detail: &CardDetailVM) -> Vec<Group> {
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
                stats_display: None,
            });
        }
    }
    let pools = detail
        .observed_choices
        .iter()
        .chain(&detail.followup_discovers)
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
        .chain(detail.next_hand_form.iter());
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
                    stats_display: None,
                });
            }
        } else {
            result.push(Group {
                label: pool_label(ctx, pool),
                cards: pool.cards.clone(),
                unknown: usize::try_from(pool.unknown_count.unwrap_or_default())
                    .unwrap_or_default(),
                highlight: false,
                stats_display: None,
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
                stats_display: None,
            },
        );
    }
    if let Some(condition) = detail.condition.as_ref().filter(|pool| {
        !pool.cards.is_empty()
            || matches!(
                pool.title_key.as_deref(),
                Some(
                    "pop.conditionMet"
                        | "pop.conditionLastTurnSpell"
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
                stats_display: None,
            },
        );
    }
    if let Some(hit) = detail.highlight.as_ref().filter(|h| !h.cards.is_empty()) {
        result.push(Group {
            label: ctx.tr.get("pop.synergy"),
            cards: hit.cards.clone(),
            highlight: true,
            unknown: 0,
            stats_display: None,
        });
    }
    // Related tokens and live synergy targets describe different things. A match
    // in hand must not hide what the hovered card can create. The host already
    // suppresses static relations for replaced effects and ambiguous entities.
    if detail.query_side == Some(MatchSide::Me) && !detail.related.is_empty() {
        let dark_gifts = detail
            .card
            .as_ref()
            .is_some_and(|card| card.card_id == "EDR_856")
            && detail
                .related
                .iter()
                .all(|card| card.card_id.starts_with("EDR_100t"));
        let mut related = detail.related.clone();
        if !dark_gifts {
            for group in result.iter().filter(|group| !group.highlight) {
                related.retain(|card| !group.cards.iter().any(|c| c.card_id == card.card_id));
            }
        }
        if !related.is_empty() {
            let label = if dark_gifts {
                "pop.darkGiftChoices"
            } else if result.iter().any(|group| !group.highlight) {
                "pop.otherRelated"
            } else {
                "pop.related"
            };
            push_related(ctx, &mut result, detail.card.as_ref(), label, related);
        }
    }
    result
}

/// Keep the source's choices distinct from secondary products, including
/// same-name amulets whose effect depends on who receives them.
pub(super) fn push_related(
    ctx: OverlayCtx,
    result: &mut Vec<Group>,
    source: Option<&CardLiteVM>,
    default_label: &str,
    cards: Vec<CardLiteVM>,
) {
    let mut push = |label: &str, cards: Vec<CardLiteVM>| {
        if !cards.is_empty() {
            result.push(Group {
                label: ctx.tr.get(label),
                cards,
                highlight: false,
                unknown: 0,
                stats_display: None,
            });
        }
    };
    match source.map(|c| c.card_id.as_str()) {
        Some("DRG_270") => {
            let (spells, other) = cards.into_iter().partition(|card| {
                card.card_type.as_deref() == Some("SPELL") && card.card_id.starts_with("DRG_270t")
            });
            push("pop.malygosUpgradedSpells", spells);
            push("pop.otherRelated", other);
        }
        Some("VAC_959") => {
            let mut genuine = Vec::new();
            let mut forgeries = Vec::new();
            let mut other = Vec::new();
            for card in cards {
                match card.card_id.strip_prefix("VAC_959t") {
                    Some("01t" | "05t" | "06t" | "07t" | "08t" | "09t" | "10t") => {
                        genuine.push(card)
                    }
                    Some("01" | "05" | "06" | "07" | "08" | "09" | "10") => forgeries.push(card),
                    _ => other.push(card),
                }
            }
            push("pop.griftahDiscoverAmulets", genuine);
            push("pop.griftahEnemyAmulets", forgeries);
            push("pop.otherRelated", other);
        }
        _ => push(default_label, cards),
    }
}

pub(super) fn match_started(ctx: OverlayCtx) -> Option<i64> {
    ctx.frame
        .game
        .with_untracked(|g| g.as_ref()?.match_started_at)
}

pub(super) fn current(ctx: OverlayCtx, query: &Query) -> Option<CardPreview> {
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
