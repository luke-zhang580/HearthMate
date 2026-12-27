//! 基于已观测在场/手牌实体的相对费用与属性候选池；缺失实时费用时保持未知。

use crate::cards_db::{CardData, MechanicFacts};
use crate::rules::gen_pool::{GenPoolCostSource, GenPoolRelativeCost, GenPoolTargeting};
use hm_contract::types::{DynamicRelatedKind, DynamicRelatedVM, EffectKind, MatchSide};

use super::related::other_side;
use super::Tracker;

impl Tracker {
    pub(super) fn befuddled_summoner_targets(
        &self,
        side: MatchSide,
        source_entity: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        let player = self.related_player_id(side);
        let enemy = self.related_player_id(other_side(side));
        if self.bg.bg_mode
            || !self.cs.game.in_game
            || !self.supports_opponent_creator_pool()
            || player <= 0
            || enemy <= 0
            || player == enemy
            || self.relative_board_occupancy(player) >= 7
            || self
                .cs
                .unknown_type_in_play
                .values()
                .any(|&owner| owner <= 0 || owner == player || owner == enemy)
        {
            return None;
        }

        let source_card = crate::card_id::BEFUDDLED_SUMMONER;
        if let Some(entity) = source_entity {
            if let Some(source) = self.cs.minions_in_play.get(&entity) {
                if source.controller != player
                    || source.card_id != source_card
                    || !self.board_minion_targetable(entity, source, player, None)?
                    || self
                        .cs
                        .board
                        .get(&entity)
                        .is_some_and(|state| state.flags.silenced)
                {
                    return None;
                }
            } else if !self
                .identified_hand_cards(side)
                .iter()
                .any(|&(id, face)| id == entity && face == source_card)
            {
                return None;
            }
        }

        let mut cards = Vec::new();
        for (&entity, minion) in &self.cs.minions_in_play {
            if minion.controller == enemy
                && self.board_minion_targetable(entity, minion, player, None)?
            {
                cards.push(self.cards.get_by_alias(&minion.card_id)?.to_lite());
            }
        }
        (!cards.is_empty()).then_some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Affected,
            cards,
            ..Default::default()
        })
    }

    pub(super) fn played_hand_transforms(
        &self,
        effect: crate::events::HandCostEffect,
        hero: &super::session::GenerationHero,
        targets: &indexmap::IndexMap<i64, crate::events::HandCostTransform>,
        revealed: &indexmap::IndexMap<i64, String>,
    ) -> Option<hm_contract::types::DynamicRelatedVM> {
        use hm_contract::types::{DynamicRelatedBranchVM, DynamicRelatedKind, DynamicRelatedVM};
        use std::collections::BTreeMap;

        let mut branches = Vec::new();
        let public_cards: Vec<_> = revealed
            .values()
            .filter_map(|face| self.cards.get_by_alias(face))
            .map(|card| card.to_lite())
            .collect();
        if !public_cards.is_empty() {
            branches.push(DynamicRelatedBranchVM {
                label: "handTransformRevealed".into(),
                cards: public_cards,
                ..Default::default()
            });
        }
        let source = effect.card_id();
        let pool = self
            .rules
            .gen_pool_of(source)
            .cloned()
            .and_then(|mut filter| {
                let rule = filter.relative_cost.take()?;
                let cards = self
                    .supports_opponent_creator_pool()
                    .then(|| {
                        self.related_filter_for_hero(source, &filter, MatchSide::Opp, hero, None)
                    })??
                    .cards;
                Some((rule, cards))
            });
        let mut by_cost = BTreeMap::<i64, i64>::new();
        let mut unresolved = 0;
        for change in targets.values() {
            match change
                .previous_cost
                .filter(|_| self.known_hand_transform_cost(*change))
            {
                Some(cost) => *by_cost.entry(cost).or_default() += 1,
                None => unresolved += 1,
            }
        }
        for (cost, count) in by_cost {
            let candidates = pool.as_ref().and_then(|(rule, pool)| {
                let wanted = next_pool_cost(
                    cost,
                    self.transform_offset(source, rule.offset),
                    rule.evolve,
                )?;
                let cards: Vec<_> = pool
                    .iter()
                    .filter(|card| card.cost == wanted)
                    .cloned()
                    .collect();
                (!cards.is_empty()).then_some((wanted, cards))
            });
            if let Some((wanted, cards)) = candidates {
                branches.push(DynamicRelatedBranchVM {
                    label: format!("handTransformCost:{cost}:{wanted}"),
                    cards,
                    ..Default::default()
                });
            } else {
                unresolved += count;
            }
        }
        if unresolved > 0 {
            branches.push(DynamicRelatedBranchVM {
                label: "handTransformUncertain".into(),
                unknown_count: Some(unresolved),
                ..Default::default()
            });
        }
        (!branches.is_empty()).then_some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            branches: Some(branches),
            ..Default::default()
        })
    }

    pub(super) fn transform_offset(&self, card: &str, default: i64) -> i64 {
        if card == "RLK_545"
            && self
                .cs
                .meta
                .build_number
                .is_some_and(|n| n > 0 && n < 194_648)
        {
            2
        } else {
            default
        }
    }

    pub(super) fn known_hand_transform_cost(
        &self,
        change: crate::events::HandCostTransform,
    ) -> bool {
        use crate::events::HandCostEffect;
        let Some(cost) = change.previous_cost else {
            return false;
        };
        let build = self.cs.meta.build_number.filter(|&n| n > 0);
        match change.effect {
            HandCostEffect::EnergyShaper => build.is_some(),
            // Patch 32.2 established the modern behavior at and above the ten-mana ceiling.
            HandCostEffect::TheStarsAlign => cost <= 7 || build.is_some_and(|n| n >= 219_846),
        }
    }

    pub(super) fn relative_pool_costs(
        &self,
        rule: &GenPoolRelativeCost,
        side: MatchSide,
        entity: Option<i64>,
    ) -> Option<Vec<(i64, i64)>> {
        let player = self.related_player_id(side);
        if player <= 0 {
            return None;
        }
        let excluded = if rule.exclude_source {
            Some(entity?)
        } else {
            None
        };
        let current_cost = |eid: &i64| self.cs.entity_cost.get(eid).copied().filter(|n| *n >= 0);
        let relevant = |owner| {
            owner <= 0
                || match rule.source {
                    GenPoolCostSource::EnemyMinions => owner != player,
                    GenPoolCostSource::AllMinions => true,
                    _ => owner == player,
                }
        };
        if matches!(
            rule.source,
            GenPoolCostSource::FriendlyMinions
                | GenPoolCostSource::EnemyMinions
                | GenPoolCostSource::AllMinions
                | GenPoolCostSource::AdjacentMinions
        ) && (self
            .cs
            .unknown_type_in_play
            .values()
            .any(|owner| relevant(*owner))
            || self.cs.minions_in_play.values().any(|m| {
                relevant(m.controller)
                    && (m.controller <= 0 || self.cards.get_by_alias(&m.card_id).is_none())
            }))
        {
            return None;
        }
        let adjacent_to = if rule.source == GenPoolCostSource::AdjacentMinions {
            let source = entity?;
            if !self
                .cs
                .minions_in_play
                .get(&source)
                .is_some_and(|m| m.controller == player)
            {
                return None;
            }
            let &(owner, pos) = self.cs.board_positions.get(&source)?;
            if owner != player {
                return None;
            }
            let occupants = self
                .cs
                .minions_in_play
                .iter()
                .filter(|(_, m)| m.controller == player)
                .map(|(eid, _)| eid)
                .chain(
                    self.cs
                        .effects
                        .iter()
                        .filter(|(_, e)| e.controller == player && e.kind == EffectKind::Location)
                        .map(|(eid, _)| eid),
                );
            let mut positions = std::collections::BTreeSet::new();
            for eid in occupants {
                let &(owner, position) = self.cs.board_positions.get(eid)?;
                if owner != player || !(1..=7).contains(&position) || !positions.insert(position) {
                    return None;
                }
            }
            if positions.last().copied() != Some(positions.len() as i64) {
                return None;
            }
            Some(pos)
        } else {
            None
        };
        match rule.source {
            GenPoolCostSource::BothBoardSlots => {
                let other = self.related_player_id(super::related::other_side(side));
                let slots = [player, other].map(|owner| {
                    (owner > 0
                        && !self
                            .cs
                            .unknown_type_in_play
                            .values()
                            .any(|c| *c <= 0 || *c == owner)
                        && !self.cs.minions_in_play.values().any(|m| m.controller <= 0)
                        && !self
                            .cs
                            .effects
                            .values()
                            .any(|e| e.kind == EffectKind::Location && e.controller <= 0))
                    .then(|| self.relative_board_occupancy(owner) < 7)
                });
                let has_slot = slots.contains(&Some(true));
                if !has_slot && slots.contains(&None) {
                    return None;
                }
                Some(if has_slot {
                    vec![(rule.summon_before?, rule.offset)]
                } else {
                    Vec::new()
                })
            }
            GenPoolCostSource::FriendlyMinions
            | GenPoolCostSource::EnemyMinions
            | GenPoolCostSource::AllMinions
            | GenPoolCostSource::AdjacentMinions => {
                let mut costs = Vec::new();
                for (eid, m) in &self.cs.minions_in_play {
                    let placed = m.controller > 0
                        && Some(*eid) != excluded
                        && match rule.source {
                            GenPoolCostSource::FriendlyMinions
                            | GenPoolCostSource::AdjacentMinions => m.controller == player,
                            GenPoolCostSource::EnemyMinions => m.controller != player,
                            _ => true,
                        }
                        && adjacent_to.is_none_or(|pos| {
                            self.cs
                                .board_positions
                                .get(eid)
                                .is_some_and(|(_, here)| here.abs_diff(pos) == 1)
                        });
                    if !placed || !self.board_minion_targetable(*eid, m, player, rule.targeting)? {
                        continue;
                    }
                    let offset = if m.controller == player {
                        rule.offset
                    } else {
                        rule.opponent_offset.unwrap_or(rule.offset)
                    };
                    costs.push((current_cost(eid)?, offset));
                }
                if let Some(cost) = rule.summon_before {
                    let occupied = self.relative_board_occupancy(player);
                    if occupied < 7 {
                        costs.push((cost, rule.offset));
                    }
                }
                Some(costs)
            }
            GenPoolCostSource::FriendlyWeapon => {
                let weapon = self.related_weapon(player)?;
                Some(vec![(current_cost(&weapon.entity_id)?, rule.offset)])
            }
            // 动物伙伴升级（Q17 5b）：目标费用由 tracker 按升级账算出，偏移与封顶已算在里面，这里的偏移记 0。
            // 对手侧只有「还在对手手里、身份已知」的查询实体（弹回手的雷象一类）才加偏移——它还没打出；对手已打出的
            // 牌与列表查询不加，那次升级已记进账
            GenPoolCostSource::AnimalCompanion => {
                let queried_in_opp_hand = side == MatchSide::Opp
                    && entity.is_some_and(|e| {
                        self.cs
                            .opp_hand
                            .get(&e)
                            .is_some_and(|h| self.projected_opp_hand_card_id(h).is_some())
                    });
                Some(vec![(
                    self.animal_companion_target_cost(side, rule.offset, queried_in_opp_hand)?,
                    0,
                )])
            }
            GenPoolCostSource::HandCards
            | GenPoolCostSource::HandMinions
            | GenPoolCostSource::HandSpells => {
                let entries: Vec<_> = match side {
                    MatchSide::Me if self.cs.counts.hand_known.mine => self
                        .cs
                        .my_hand
                        .iter()
                        .map(|(eid, id)| (*eid, id.as_str()))
                        .collect(),
                    MatchSide::Opp if self.cs.counts.hand_known.opp => self
                        .cs
                        .opp_hand
                        .iter()
                        .map(|(eid, entry)| (*eid, entry.card_id.as_deref().unwrap_or_default()))
                        .collect(),
                    _ => return None,
                };
                let count = if side == MatchSide::Me {
                    self.cs.counts.hand.mine
                } else {
                    self.cs.counts.hand.opp
                };
                if entries.len() as i64 != count {
                    return None;
                }
                let excluded = excluded.filter(|eid| {
                    side == MatchSide::Me
                        || self
                            .cs
                            .opp_hand
                            .get(eid)
                            .is_some_and(|h| self.projected_opp_hand_card_id(h).is_some())
                });
                let mut costs = Vec::new();
                for (eid, id) in entries {
                    if Some(eid) == excluded {
                        continue;
                    }
                    let card = self.cards.get_by_alias(id)?;
                    let matches = match rule.source {
                        GenPoolCostSource::HandMinions => card.card_type.as_deref()? == "MINION",
                        GenPoolCostSource::HandSpells => card.card_type.as_deref()? == "SPELL",
                        _ => true,
                    };
                    if matches {
                        let cost = current_cost(&eid)?;
                        if rule.cost_must_match_printed && cost != card.cost {
                            return None;
                        }
                        costs.push((cost, rule.offset));
                    }
                }
                Some(costs)
            }
            GenPoolCostSource::DeckSpells => {
                let (known, count, observed) = match side {
                    MatchSide::Me => (
                        &self.cs.history.deck_known.mine,
                        self.cs.counts.deck.mine,
                        self.cs.counts.deck_known.mine,
                    ),
                    MatchSide::Opp => (
                        &self.cs.history.deck_known.opp,
                        self.cs.counts.deck.opp,
                        self.cs.counts.deck_known.opp,
                    ),
                };
                // A registered deck gives identities, not current in-deck COST values.
                // Do not treat an unobserved/missing card or cost as a complete pool.
                // R17.1-04 / R17.5-03：双侧均只统计纯凭公开事件即可保证仍在牌库的条目（严禁读 `hidden_left_deck`）。
                let hidden_exits = self.hidden_non_top_exits(side);
                let guaranteed: Vec<_> = known
                    .iter()
                    .filter(|(_, entry)| entry.seen_at_hidden_exits == hidden_exits)
                    .collect();
                if !observed || guaranteed.len() as i64 != count {
                    return None;
                }
                let mut costs = Vec::new();
                for (eid, entry) in guaranteed {
                    let card = self.cards.get_by_alias(&entry.card_id)?;
                    if card.card_type.as_deref()? == "SPELL" {
                        let cost = current_cost(eid)?;
                        if rule.cost_must_match_printed && cost != card.cost {
                            return None;
                        }
                        costs.push((cost, rule.offset));
                    }
                }
                Some(costs)
            }
        }
    }

    /// 场上随从算不算进费用来源：休眠的不算；要指定目标时，对方的潜行 / 免疫挡住，扰魔挡住非战吼。
    /// 关键词拿不准、且会改变结论时为 `None`。
    pub(super) fn board_minion_targetable(
        &self,
        entity: i64,
        minion: &super::session::MinionInPlay,
        player: i64,
        targeting: Option<GenPoolTargeting>,
    ) -> Option<bool> {
        let lacks = |tag| {
            self.relative_keyword(entity, &minion.card_id, tag)
                .map(|v| !v)
        };
        let targetable = if let Some(kind) = targeting {
            let visible = if minion.controller == player {
                Some(true)
            } else {
                all_known([
                    lacks("STEALTH"),
                    lacks("IMMUNE"),
                    lacks("CANT_BE_TARGETED_BY_OPPONENTS"),
                ])
            };
            let reachable = match kind {
                GenPoolTargeting::Battlecry => lacks("CANT_BE_TARGETED_BY_BATTLECRIES"),
                GenPoolTargeting::Spell => {
                    all_known([lacks("ELUSIVE"), lacks("CANT_BE_TARGETED_BY_SPELLS")])
                }
                GenPoolTargeting::HeroPower => {
                    all_known([lacks("ELUSIVE"), lacks("CANT_BE_TARGETED_BY_HERO_POWERS")])
                }
            };
            all_known([visible, reachable, lacks("CANT_BE_TARGETED")])
        } else {
            Some(true)
        };
        all_known([lacks("DORMANT"), targetable])
    }

    /// 实体当前有没有这个关键词。重连快照只列出部分关键词的实体（[`super::session::ConstructedSession::keywords_unlisted`]）：
    /// 表里预置的 `false` 只挡牌面回落，能确定的只有快照之后补发的真值与沉默，其余为 `None`。回落到卡面时，补充标签
    /// （休眠、免疫等）在补充事实未知的牌上说不准：卡面没有不代表没有。
    fn relative_keyword(&self, entity: i64, card: &str, tag: &str) -> Option<bool> {
        if let Some(values) = self.cs.entity_keywords.get(&entity) {
            let silenced = values.get("SILENCED") == Some(&true);
            if self.cs.keywords_unlisted(entity) {
                return match values.get(tag) {
                    Some(true) => Some(true),
                    _ => silenced.then_some(false),
                };
            }
            if let Some(value) = values.get(tag) {
                return Some(*value);
            }
            if silenced {
                return Some(false);
            }
        }
        let found = self.cards.get_by_alias(card);
        if found.is_some_and(|c| c.has_mechanic(tag)) {
            return Some(true);
        }
        let id = found.map_or(card, |c| c.id.as_str());
        if crate::rules::pools::is_supplement_mechanic(tag)
            && self.cards.mechanic_facts(id) == MechanicFacts::Unknown
        {
            return None;
        }
        Some(false)
    }

    fn relative_board_occupancy(&self, player: i64) -> usize {
        self.cs
            .minions_in_play
            .values()
            .filter(|m| m.controller == player)
            .count()
            + self
                .cs
                .effects
                .values()
                .filter(|e| e.controller == player && e.kind == EffectKind::Location)
                .count()
    }
}

/// 三值「且」：有一项确定为假就是假；否则有一项未知就是未知。
fn all_known<const N: usize>(values: [Option<bool>; N]) -> Option<bool> {
    if values.contains(&Some(false)) {
        return Some(false);
    }
    values.iter().all(Option::is_some).then_some(true)
}

pub(super) fn restrict_costs(
    mut cards: Vec<CardData>,
    costs: Vec<(i64, i64)>,
    rule: &GenPoolRelativeCost,
) -> Option<Vec<CardData>> {
    let available: std::collections::BTreeSet<_> = cards.iter().map(|c| c.cost).collect();
    let mut wanted = std::collections::BTreeSet::new();
    for (mut cost, offset) in costs {
        if rule.max_input_cost.is_some_and(|max| cost > max) {
            return None;
        }
        for _ in 0..rule.steps.unwrap_or(1).clamp(1, 3) {
            // Official 32.2: evolve <=10 caps at10; >10 retains its cost.
            let desired = next_pool_cost(cost, offset, rule.evolve)?;
            // Devolve gaps search DOWN, not toward the old cost or the nearest bucket.
            let result = if rule.evolve && offset < 0 {
                available.range(..=desired).next_back().copied()
            } else {
                available.get(&desired).copied()
            };
            // 进化 / 退化落空时游戏如何取目标没有来源证据，不能静默丢掉这个目标。
            let Some(next) = result else {
                if rule.missing_cost_unknown || rule.evolve {
                    return None;
                }
                break;
            };
            wanted.insert(next);
            cost = next;
        }
    }
    cards.retain(|c| wanted.contains(&c.cost));
    Some(cards)
}

pub(super) fn next_pool_cost(cost: i64, offset: i64, evolve: bool) -> Option<i64> {
    if evolve && offset > 0 {
        Some(if cost > 10 {
            cost
        } else {
            cost.saturating_add(offset).min(10)
        })
    } else {
        cost.checked_add(offset).filter(|&n| n >= 0)
    }
}

#[cfg(test)]
mod tests {
    use super::restrict_costs;
    use crate::cards_db::CardData;
    use crate::rules::gen_pool::GenPoolRelativeCost;

    fn costs(
        available: &[i64],
        inputs: &[(i64, i64)],
        rule: &serde_json::Value,
    ) -> Option<Vec<i64>> {
        let cards = available
            .iter()
            .map(|cost| CardData {
                id: format!("C{cost}"),
                cost: *cost,
                ..CardData::default()
            })
            .collect();
        let rule: GenPoolRelativeCost = serde_json::from_value(rule.clone()).unwrap();
        let cards = restrict_costs(cards, inputs.to_vec(), &rule)?;
        Some(cards.iter().map(|c| c.cost).collect())
    }

    #[test]
    fn evolve_without_a_target_bucket_is_unknown() {
        let evolve =
            serde_json::json!({ "source": "friendlyMinions", "offset": 1, "evolve": true });
        assert_eq!(costs(&[3, 10, 12], &[(10, 1)], &evolve), Some(vec![10]));
        assert_eq!(costs(&[3, 10, 12], &[(12, 1)], &evolve), Some(vec![12]));
        assert_eq!(
            costs(&[3, 10, 12], &[(11, 1)], &evolve),
            None,
            "超 10 费保留原费却没有该费用档"
        );
        let devolve = serde_json::json!({ "source": "enemyMinions", "offset": -1, "evolve": true });
        assert_eq!(costs(&[3, 10], &[(5, -1)], &devolve), Some(vec![3]));
        assert_eq!(
            costs(&[3, 10], &[(3, -1)], &devolve),
            None,
            "更低处没有费用档"
        );
        let copy = serde_json::json!({ "source": "friendlyMinions", "offset": 0 });
        assert_eq!(
            costs(&[3], &[(5, 0)], &copy),
            Some(vec![]),
            "非进化规则维持原口径"
        );
    }
}
