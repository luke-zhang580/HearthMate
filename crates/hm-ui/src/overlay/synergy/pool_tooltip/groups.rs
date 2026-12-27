//! 池浮层分组组装与当前对手/发现手牌预览提取（零单卡卡号硬编码）。

use hm_contract::types::{
    AffectKind, CardDetailGroupVM, CardDetailStats, CardDetailVM, CardLiteVM, DynamicRelatedKind,
    DynamicRelatedVM, MatchSide, OppHandCostKind, OracleKind, PoolSource, PossibleCardVM,
};
use leptos::prelude::*;

use super::{CardPreview, Group, MainCard, Query, StatsDisplay};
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

fn map_contract_group(ctx: OverlayCtx, g: &CardDetailGroupVM) -> Group {
    Group {
        label: ctx.tr.get(&g.label_key),
        cards: g.cards.clone(),
        highlight: g.checked == Some(false),
        stats_display: g.stats.map(|s| match s {
            CardDetailStats::OnSummon => StatsDisplay::OnSummon,
            CardDetailStats::OnTransform => StatsDisplay::OnTransform,
        }),
        checked: g.checked,
        ..Group::default()
    }
}

pub(super) fn detail_intel_rows(ctx: OverlayCtx, detail: &CardDetailVM) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    ctx.tr.assemble_tip(&mut rows, detail.assemble.as_ref());
    rows
}

fn push_dynamic_pool(ctx: OverlayCtx, pool: &DynamicRelatedVM, result: &mut Vec<Group>) {
    if let Some(asm) = pool.assemble.as_ref() {
        let has_structured = asm.first_options.as_ref().is_some_and(|v| !v.is_empty())
            || asm.body_options.as_ref().is_some_and(|v| !v.is_empty())
            || asm.second_options.as_ref().is_some_and(|v| !v.is_empty());
        if has_structured {
            if let Some(branches) = pool.branches.as_ref() {
                for branch in branches {
                    if matches!(
                        branch.label.as_str(),
                        "assembleSelectedFirst" | "assembleSelectedSecond"
                    ) && !branch.cards.is_empty()
                    {
                        let key = format!("pop.pool_{}", branch.label);
                        let label = if ctx.tr.has(&key) {
                            ctx.tr.get(&key)
                        } else {
                            branch.label.clone()
                        };
                        result.push(Group {
                            label,
                            cards: branch.cards.clone(),
                            highlight: true,
                            assemble_branch: true,
                            ..Group::default()
                        });
                    }
                }
            }
            let cards = asm.body_options.clone().unwrap_or_default();
            result.push(Group {
                label: ctx.tr.get("marker.ASSEMBLE"),
                cards,
                assemble_branch: true,
                assemble_pool: Some(asm.clone()),
                ..Group::default()
            });
            return;
        }
        if pool.cards.is_empty()
            && pool.branches.as_ref().is_none_or(Vec::is_empty)
            && !asm.components.is_empty()
        {
            let cards: Vec<CardLiteVM> = asm
                .components
                .iter()
                .map(|(cid, comp)| CardLiteVM {
                    card_id: cid.clone(),
                    name: ctx.tr.assemble_text(comp),
                    cost: -1,
                    ..CardLiteVM::default()
                })
                .collect();
            result.push(Group {
                label: ctx.tr.get("pop.pool_assemblePrimary"),
                cards,
                ..Group::default()
            });
            return;
        }
    }
    let is_assemble = pool.assemble.is_some();
    if let Some(branches) = pool.branches.as_ref().filter(|b| !b.is_empty()) {
        for branch in branches {
            let label = match branch.label.split_once(':') {
                Some(("observedChoice", n)) => ctx.tr.fmt("pop.observedChoiceNumber", &[("n", n)]),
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
                    let label = crate::overlay::opp::rune_names(ctx.tr, mask);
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
                assemble_branch: is_assemble,
                ..Group::default()
            });
        }
    } else if !pool.cards.is_empty() || pool.unknown_count.unwrap_or(0) > 0 {
        result.push(Group {
            label: pool_label(ctx, pool),
            cards: pool.cards.clone(),
            unknown: usize::try_from(pool.unknown_count.unwrap_or_default()).unwrap_or_default(),
            uniform_odds_bp: pool.uniform_odds_bp,
            discover_hit_bp: pool.discover_hit_bp,
            ..Group::default()
        });
    }
}

/// 若存在非拼装的大动态池（条目数 `>= 16`），且静态协同/衍生组合计卡牌数在 `1..16` 之间，
/// 将小静态组前置到首个大动态池之前，避免核心衍生物被埋在滚动折线下方。
fn place_static_groups(result: &mut Vec<Group>, dyn_start: usize, static_groups: Vec<Group>) {
    if static_groups.is_empty() {
        return;
    }
    let static_cards: usize = static_groups.iter().map(|g| g.cards.len()).sum();
    let big_dyn_idx = (1..16)
        .contains(&static_cards)
        .then(|| {
            result[dyn_start..]
                .iter()
                .position(|g| !g.assemble_branch && g.cards.len().saturating_add(g.unknown) >= 16)
                .map(|offset| dyn_start + offset)
        })
        .flatten();
    if let Some(idx) = big_dyn_idx {
        result.splice(idx..idx, static_groups);
    } else {
        result.extend(static_groups);
    }
}

pub(super) fn groups(ctx: OverlayCtx, detail: &CardDetailVM) -> Vec<Group> {
    let mut result: Vec<Group> = Vec::new();
    if let Some(choice) = detail.played_choice.as_ref() {
        result.push(Group {
            label: ctx.tr.get("pop.playedChoice"),
            cards: vec![choice.clone()],
            highlight: true,
            ..Group::default()
        });
    }
    result.extend(
        detail
            .outcome_groups
            .iter()
            .map(|g| map_contract_group(ctx, g)),
    );
    if let Some(obs) = detail.observed_choices.as_ref() {
        push_dynamic_pool(ctx, obs, &mut result);
    }
    result.retain(|group| {
        !group.cards.is_empty() || group.unknown > 0 || group.assemble_pool.is_some()
    });
    let mut dyn_start = result.len();

    let pools = detail.followup_discovers.iter().chain(
        detail
            .dynamic
            .iter()
            .filter(|_| detail.dynamic_parts.is_none()),
    );
    for pool in pools {
        push_dynamic_pool(ctx, pool, &mut result);
    }
    if let Some(parts) = detail.dynamic_parts.as_ref() {
        for part in parts {
            let mut part_groups = Vec::new();
            push_dynamic_pool(ctx, &part.dynamic, &mut part_groups);
            let half_key = if part.half == 1 {
                "pop.assembleTop"
            } else {
                "pop.assembleBottom"
            };
            let half_prefix = ctx.tr.fmt(
                "pop.assembleHalfPart",
                &[
                    ("half", &ctx.tr.get(half_key)),
                    ("source", &part.source.name),
                ],
            );
            for mut g in part_groups {
                if !part.source.name.is_empty() {
                    g.label = if g.label.is_empty() {
                        half_prefix.clone()
                    } else {
                        format!("{half_prefix} · {}", g.label)
                    };
                }
                result.push(g);
            }
        }
    }
    if let Some(pool) = detail.next_hand_form.as_ref() {
        push_dynamic_pool(ctx, pool, &mut result);
    }
    result.retain(|group| {
        !group.cards.is_empty() || group.unknown > 0 || group.assemble_pool.is_some()
    });
    if let Some(note) = &detail.condition_note {
        result.insert(
            0,
            Group {
                label: crate::ui_text::render(ctx.tr, note, ""),
                highlight: true,
                ..Group::default()
            },
        );
        dyn_start += 1;
    }
    if let Some(condition) = detail.condition.as_ref().filter(|pool| {
        !pool.cards.is_empty() || pool.title_key.as_deref().is_some_and(|k| !k.is_empty())
    }) {
        result.insert(
            0,
            Group {
                label: pool_label(ctx, condition),
                cards: condition.cards.clone(),
                highlight: true,
                ..Group::default()
            },
        );
        dyn_start += 1;
    }
    let mut static_groups: Vec<Group> = Vec::new();
    if let Some(hit) = detail.highlight.as_ref().filter(|h| !h.cards.is_empty()) {
        static_groups.push(Group {
            label: ctx.tr.get("pop.synergy"),
            cards: hit.cards.clone(),
            highlight: true,
            ..Group::default()
        });
    }
    if !detail.related_groups.is_empty() {
        for rel in &detail.related_groups {
            let cards = filter_dedup_assemble_pool(&rel.cards, &result);
            if !cards.is_empty() {
                let mut mapped = map_contract_group(ctx, rel);
                mapped.cards = cards;
                static_groups.push(mapped);
            }
        }
    } else if !detail.related.is_empty() {
        let cards = filter_dedup_related(&detail.related, &result, &static_groups);
        if !cards.is_empty() {
            let rel_key =
                if detail.query_side == Some(MatchSide::Opp) && detail.played_choice.is_some() {
                    "pop.otherRelated"
                } else {
                    "pop.related"
                };
            static_groups.push(Group {
                label: ctx.tr.get(rel_key),
                cards,
                ..Group::default()
            });
        }
    }
    place_static_groups(&mut result, dyn_start, static_groups);
    if !detail.parents.is_empty() {
        let own_id = detail.card.as_ref().map(|c| c.card_id.as_str());
        let parents = filter_parent_cards(&detail.parents, own_id, &result);
        if !parents.is_empty() {
            result.push(Group {
                label: ctx.tr.get("pop.parents"),
                cards: parents,
                ..Group::default()
            });
        }
    }
    result
}

fn group_assemble_contains_card(group: &Group, card_id: &str) -> bool {
    group.assemble_pool.as_ref().is_some_and(|asm| {
        asm.extra_cards
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|c| c.card_id == card_id)
            || asm
                .body_options
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .any(|c| c.card_id == card_id)
    })
}

fn group_contains_card(group: &Group, card_id: &str) -> bool {
    group.cards.iter().any(|c| c.card_id == card_id) || group_assemble_contains_card(group, card_id)
}

/// 过滤结构化 `detail.related_groups`：剔除已在拼装池（`extra_cards` / `body_options`）中展示的附带衍生物（如 `BE_553t`）。
fn filter_dedup_assemble_pool(cards: &[CardLiteVM], result: &[Group]) -> Vec<CardLiteVM> {
    cards
        .iter()
        .filter(|card| {
            !result
                .iter()
                .any(|g| group_assemble_contains_card(g, &card.card_id))
        })
        .cloned()
        .collect()
}

/// 过滤回退 `detail.related`：剔除已在动态/拼装（含 `assemble.extra_cards` / `body_options`）/结果/联动分组中展示的卡面。
fn filter_dedup_related(
    related: &[CardLiteVM],
    result: &[Group],
    static_groups: &[Group],
) -> Vec<CardLiteVM> {
    related
        .iter()
        .filter(|card| {
            !result
                .iter()
                .chain(static_groups.iter())
                .any(|g| group_contains_card(g, &card.card_id))
        })
        .cloned()
        .collect()
}

/// 过滤来源卡牌：剔除本体以及已在前序分组（联动 / 衍生 / 效果分支 / 拼装附带衍生物）中出现的重复卡面，避免同一张卡重复占位。
fn filter_parent_cards(
    parents: &[CardLiteVM],
    own_id: Option<&str>,
    existing: &[Group],
) -> Vec<CardLiteVM> {
    parents
        .iter()
        .filter(|p| {
            Some(p.card_id.as_str()) != own_id
                && !existing.iter().any(|g| group_contains_card(g, &p.card_id))
        })
        .cloned()
        .collect()
}

pub(super) fn match_started(ctx: OverlayCtx) -> Option<i64> {
    ctx.frame
        .game
        .with_untracked(|g| g.as_ref()?.match_started_at)
}

pub(super) fn build_preview_groups(
    ctx: OverlayCtx,
    side: MatchSide,
    preview: &CardPreview,
) -> Vec<Group> {
    let mut panels = Vec::new();
    if let Some(note) = preview.source_note.as_ref() {
        panels.push(Group {
            label: note.clone(),
            highlight: true,
            ..Group::default()
        });
    }
    if let Some((note, src)) = preview.source_card.as_ref() {
        panels.push(Group {
            label: note.clone(),
            cards: vec![CardLiteVM {
                card_id: src.card_id.clone(),
                name: src.name.clone(),
                cost: src.cost.unwrap_or(-1),
                ..CardLiteVM::default()
            }],
            ..Group::default()
        });
    }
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
            ..Group::default()
        });
    }
    if !preview.selected_gifts.is_empty() {
        panels.push(Group {
            label: ctx.tr.get("overlay.selectedDarkGift"),
            cards: preview.selected_gifts.clone(),
            ..Group::default()
        });
    }
    if let Some(cards) = preview.cards.as_ref().filter(|cards| !cards.is_empty()) {
        panels.push(Group {
            label: ctx.tr.get(if side == MatchSide::Me {
                "overlay.discover"
            } else {
                "pop.possiblePool"
            }),
            cards: cards
                .iter()
                .map(|c| CardLiteVM {
                    card_id: c.card_id.clone(),
                    name: c.name.clone(),
                    cost: c.cost,
                    card_type: c.card_type.clone(),
                    rarity: c.rarity.clone(),
                    attack: c.attack,
                    health: c.health,
                    mechanics: c.mechanics.clone(),
                    generation_cost: c.generation_cost,
                    generation_discount: c.generation_discount,
                    generation_stat_bonus: c.generation_stat_bonus,
                    finale_bonus: c.finale_bonus,
                    ..CardLiteVM::default()
                })
                .collect(),
            ..Group::default()
        });
    }
    panels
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
                ..PossibleCardVM::default()
            }];
            if let Some(gift) = &choice.dark_gift {
                faces.push(PossibleCardVM {
                    card_id: gift.card_id.clone(),
                    name: gift.name.clone(),
                    cost: gift.cost,
                    ..PossibleCardVM::default()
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
                        Some(id) => query.card_id.is_empty() || id == query.card_id,
                        None => {
                            query.card_id.is_empty()
                                || c.pool_anchor_id() == Some(query.card_id.as_str())
                        }
                    }
            })
            .map(|card| {
                let known_card =
                    card.card_id
                        .as_deref()
                        .filter(|id| !id.is_empty() && card.known == Some(true))
                        .map(|id| {
                            let has_hint = card.known_card_type.is_some()
                                || card.known_rarity.is_some()
                                || card.markers.as_ref().is_some_and(|ms| !ms.is_empty());
                            MainCard {
                                card_id: id.to_owned(),
                                name: card.name.clone().unwrap_or_else(|| id.to_owned()),
                                cost: card.cost,
                                premium: None,
                                lite: has_hint.then(|| CardLiteVM {
                                    card_id: id.to_owned(),
                                    name: card.name.clone().unwrap_or_else(|| id.to_owned()),
                                    cost: card.cost.unwrap_or(0),
                                    card_type: card.known_card_type.clone(),
                                    rarity: card.known_rarity.clone(),
                                    mechanics: card.markers.as_ref().map(|ms| {
                                        ms.iter().map(|m| m.as_str().to_owned()).collect()
                                    }),
                                    ..CardLiteVM::default()
                                }),
                                assemble: card.assemble.clone(),
                            }
                        });
                let known_cost_of = |cid: &str| -> Option<i64> {
                    state
                        .opp
                        .played
                        .iter()
                        .find(|c| c.card_id == cid)
                        .map(|c| c.cost)
                        .or_else(|| {
                            state
                                .opp
                                .summoned
                                .iter()
                                .find(|c| c.card_id == cid)
                                .map(|c| c.cost)
                        })
                        .or_else(|| {
                            state
                                .opp
                                .deck
                                .iter()
                                .find(|c| c.card_id == cid)
                                .map(|c| c.cost)
                        })
                        .or_else(|| {
                            state
                                .deck
                                .as_ref()
                                .and_then(|d| d.cards.iter().find(|c| c.card_id == cid))
                                .map(|c| c.cost)
                        })
                };
                let creator_source = card
                    .shifting_source_card_id
                    .as_deref()
                    .or(card.creator_card_id.as_deref())
                    .filter(|id| !id.is_empty())
                    .map(|id| {
                        let raw_name = card
                            .creator_name
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .unwrap_or(id);
                        let (_, note) =
                            crate::overlay::opp::hand_creator_tip(ctx.tr, card, raw_name);
                        (
                            note,
                            MainCard::plain(id.to_owned(), raw_name.to_owned(), known_cost_of(id)),
                        )
                    });
                let drawer_source = card
                    .drawer_card_id
                    .as_deref()
                    .filter(|id| !id.is_empty())
                    .map(|id| {
                        let raw_name = card
                            .drawer_name
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .unwrap_or(id);
                        let note = crate::overlay::opp::hand_drawer_tip(ctx.tr, card)
                            .map_or_else(|| raw_name.to_owned(), |(_, desc)| desc);
                        (
                            note,
                            MainCard::plain(id.to_owned(), raw_name.to_owned(), known_cost_of(id)),
                        )
                    });
                let drawer_main =
                    known_card.is_none() && creator_source.is_none() && drawer_source.is_some();
                let (main_card, known_main, source_note, source_card) =
                    if let Some(known) = known_card {
                        let extra = creator_source
                            .or(drawer_source)
                            .filter(|(_, src)| src.card_id != known.card_id);
                        (Some(known), true, None, extra)
                    } else if let Some((note, src)) = creator_source {
                        let turn_suffix = (card.turn > 0 && card.opening_coin != Some(true))
                            .then(|| ctx.tr.fmt("overlay.turn", &[("n", &card.turn.to_string())]));
                        let full_note = match turn_suffix {
                            Some(t) => format!("{note} · {t}"),
                            None => note,
                        };
                        let extra_drawer =
                            drawer_source.filter(|(_, dsrc)| dsrc.card_id != src.card_id);
                        (Some(src), false, Some(full_note), extra_drawer)
                    } else if let Some((note, src)) = drawer_source {
                        let turn_suffix = (card.turn > 0 && card.opening_coin != Some(true))
                            .then(|| ctx.tr.fmt("overlay.turn", &[("n", &card.turn.to_string())]));
                        let full_note = match turn_suffix {
                            Some(t) => format!("{note} · {t}"),
                            None => note,
                        };
                        (Some(src), false, Some(full_note), None)
                    } else {
                        (None, false, None, None)
                    };
                let intel = crate::overlay::opp::hand_intel_rows(ctx.tr, card);
                let live = card.live_creator_pool == Some(true) || card.known == Some(true);
                CardPreview {
                    main_card,
                    known_main,
                    intel,
                    anchor_card_id: card
                        .pool_anchor_id()
                        .filter(|id| !id.is_empty())
                        .map(str::to_owned),
                    source_note,
                    source_card,
                    cards: card.possible_cards.clone(),
                    selected_gifts: card.selected_dark_gifts.clone().unwrap_or_default(),
                    unchosen: card.unchosen_options.clone().unwrap_or_default(),
                    choice_source: card.choice_source_name.clone(),
                    live,
                    drawer_static_only: drawer_main && !live,
                    cost_transform: card.cost_kind == Some(OppHandCostKind::CostTransform),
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
                }
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lite(id: &str) -> CardLiteVM {
        CardLiteVM {
            card_id: id.to_owned(),
            name: id.to_owned(),
            cost: 1,
            ..CardLiteVM::default()
        }
    }

    #[test]
    fn filter_parent_cards_dedupes_own_card_and_already_listed_groups() {
        let existing = vec![Group {
            label: "related".to_owned(),
            cards: vec![lite("CARD_TOKEN_1"), lite("CARD_TOKEN_2")],
            ..Group::default()
        }];
        let parents = vec![
            lite("CARD_SELF"),
            lite("CARD_TOKEN_1"),
            lite("CARD_TOKEN_2"),
            lite("CARD_PARENT"),
        ];
        let kept = filter_parent_cards(&parents, Some("CARD_SELF"), &existing);
        let ids: Vec<&str> = kept.iter().map(|c| c.card_id.as_str()).collect();
        assert_eq!(ids, vec!["CARD_PARENT"]);

        let all_dup = vec![lite("CARD_SELF"), lite("CARD_TOKEN_1")];
        assert!(filter_parent_cards(&all_dup, Some("CARD_SELF"), &existing).is_empty());
    }

    fn make_group(label: &str, n: usize, assemble_branch: bool) -> Group {
        Group {
            label: label.to_owned(),
            cards: (0..n).map(|i| lite(&format!("{label}_{i}"))).collect(),
            assemble_branch,
            ..Group::default()
        }
    }

    #[test]
    fn small_static_groups_promote_above_big_dynamic_pool_only() {
        // 正例：大动态池（>=16）且小静态组（1..16）→ 静态组前置到大动态池之前，保留前序条件组。
        let mut promoted = vec![
            make_group("condition", 2, false),
            make_group("small_dyn", 3, false),
            make_group("big_dyn", 18, false),
        ];
        place_static_groups(
            &mut promoted,
            1,
            vec![
                make_group("synergy", 2, false),
                make_group("related", 1, false),
            ],
        );
        let labels: Vec<&str> = promoted.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(
            labels,
            vec!["condition", "small_dyn", "synergy", "related", "big_dyn"]
        );

        // 反例 1：动态池 < 16 → 保持原顺序在末尾。
        let mut small_pool = vec![make_group("small_dyn", 15, false)];
        place_static_groups(&mut small_pool, 0, vec![make_group("related", 2, false)]);
        let labels: Vec<&str> = small_pool.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(labels, vec!["small_dyn", "related"]);

        // 反例 2：拼装双栏（assemble_branch = true）即使 >=16 也不前置打断双栏。
        let mut assemble = vec![
            make_group("primary", 20, true),
            make_group("secondary", 20, true),
        ];
        place_static_groups(&mut assemble, 0, vec![make_group("related", 1, false)]);
        let labels: Vec<&str> = assemble.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(labels, vec!["primary", "secondary", "related"]);

        // 反例 3：静态组合计 >= 16 → 不前置。
        let mut big_static = vec![make_group("big_dyn", 20, false)];
        place_static_groups(&mut big_static, 0, vec![make_group("related", 16, false)]);
        let labels: Vec<&str> = big_static.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(labels, vec!["big_dyn", "related"]);
    }

    #[test]
    fn assemble_extra_cards_are_deduped_from_related_fallback() {
        let extra = lite("OVERCLOCK_TOK");
        let kept = lite("OTHER_TOK");
        let asm_group = Group {
            label: "拼装".to_owned(),
            assemble_pool: Some(hm_contract::types::AssemblePoolVM {
                extra_cards: Some(vec![extra.clone()]),
                ..Default::default()
            }),
            ..Group::default()
        };
        let filtered = filter_dedup_related(
            std::slice::from_ref(&extra),
            std::slice::from_ref(&asm_group),
            &[],
        );
        assert!(
            filtered.is_empty(),
            "extra_cards 中的衍生物不得再被 detail.related 回退重复渲染"
        );
        let grp_filtered = filter_dedup_assemble_pool(
            std::slice::from_ref(&extra),
            std::slice::from_ref(&asm_group),
        );
        assert!(
            grp_filtered.is_empty(),
            "extra_cards 中的衍生物不得再被 detail.related_groups 重复渲染"
        );
        let pair = [extra, kept.clone()];
        let partial = filter_dedup_related(&pair, std::slice::from_ref(&asm_group), &[]);
        assert_eq!(partial.len(), 1);
        assert_eq!(partial[0].card_id, kept.card_id);
        let grp_partial = filter_dedup_assemble_pool(&pair, std::slice::from_ref(&asm_group));
        assert_eq!(grp_partial.len(), 1);
        assert_eq!(grp_partial[0].card_id, kept.card_id);
    }
}
