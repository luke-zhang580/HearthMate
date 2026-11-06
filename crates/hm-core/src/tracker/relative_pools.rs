//! Candidate costs from observed entities. Never fill a missing COST with printed stats.

use crate::cards_db::{CardData, MechanicFacts};
use crate::rules::gen_pool::{
    GenPoolCostSource, GenPoolFilter, GenPoolRelativeCost, GenPoolTargeting,
};
use crate::types::{EffectKind, MatchSide};

use super::Tracker;

/// 生成池不附「按当前…预览」的说明（U-7）：`DynamicRelatedVM.preview` 与分支的 `preview` 恒为 `None`。
pub(super) fn preview(_filter: &GenPoolFilter) -> Option<String> {
    None
}

impl Tracker {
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
                    if !placed || !self.relative_minion_counts(*eid, m, player, rule)? {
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
            GenPoolCostSource::HandCards
            | GenPoolCostSource::HandMinions
            | GenPoolCostSource::HandSpells => {
                let entries: Vec<_> = match side {
                    MatchSide::Me if self.cs.counts.my_hand_known => self
                        .cs
                        .my_hand
                        .iter()
                        .map(|(eid, id)| (*eid, id.as_str()))
                        .collect(),
                    MatchSide::Opp if self.cs.counts.opp_hand_known => self
                        .cs
                        .opp_hand
                        .iter()
                        .map(|(eid, entry)| (*eid, entry.card_id.as_deref().unwrap_or_default()))
                        .collect(),
                    _ => return None,
                };
                let count = if side == MatchSide::Me {
                    self.cs.counts.my_hand
                } else {
                    self.cs.counts.opp_hand
                };
                if entries.len() as i64 != count {
                    return None;
                }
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
                        &self.cs.my_deck_known,
                        self.cs.counts.my_deck,
                        self.cs.counts.my_deck_known,
                    ),
                    MatchSide::Opp => (
                        &self.cs.opp_deck_known,
                        self.cs.counts.opp_deck,
                        self.cs.counts.opp_deck_known,
                    ),
                };
                // A registered deck gives identities, not current in-deck COST values.
                // Do not treat an unobserved/missing card or cost as a complete pool.
                if !observed || known.len() as i64 != count {
                    return None;
                }
                let mut costs = Vec::new();
                for (eid, entry) in known {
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
    fn relative_minion_counts(
        &self,
        entity: i64,
        minion: &super::session::MinionInPlay,
        player: i64,
        rule: &GenPoolRelativeCost,
    ) -> Option<bool> {
        let lacks = |tag| {
            self.relative_keyword(entity, &minion.card_id, tag)
                .map(|v| !v)
        };
        let targetable = if rule.targeting.is_none() {
            Some(true)
        } else {
            let visible = if minion.controller == player {
                Some(true)
            } else {
                all_known([lacks("STEALTH"), lacks("IMMUNE")])
            };
            let reachable = if rule.targeting == Some(GenPoolTargeting::Battlecry) {
                Some(true)
            } else {
                lacks("ELUSIVE")
            };
            all_known([visible, reachable])
        };
        all_known([lacks("DORMANT"), targetable])
    }

    /// 实体当前有没有这个关键词。重连快照只列出部分关键词的实体（[`super::session::ConstructedSession::keywords_unlisted`]）：
    /// 表里预置的 `false` 只挡牌面回落，能确定的只有快照之后补发的真值与沉默，其余为 `None`。回落到卡面时，补充标签
    /// （休眠、免疫等）在补充事实未知的牌上说不准：卡面没有不代表没有（CDB-2）。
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
            let desired = if rule.evolve && offset > 0 {
                if cost > 10 {
                    cost
                } else {
                    cost.saturating_add(offset).min(10)
                }
            } else {
                let desired = cost.checked_add(offset)?;
                if desired < 0 {
                    return None;
                }
                desired
            };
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

#[cfg(test)]
mod tests {
    use super::{preview, restrict_costs};
    use crate::cards_db::CardData;
    use crate::rules::gen_pool::{GenPoolFilter, GenPoolRelativeCost};

    /// U7-A-04：按手牌 / 牌库 / 场面现费或当前状态算出的池不再附「触发时可能变化」的预览说明。
    #[test]
    fn relative_and_state_pools_carry_no_preview_note() {
        for json in [
            serde_json::json!({ "relativeCost": { "source": "handCards" } }),
            serde_json::json!({ "relativeCost": { "source": "deckSpells" } }),
            serde_json::json!({ "relativeCost": { "source": "friendlyMinions" } }),
            serde_json::json!({ "costState": "remainingMana" }),
        ] {
            let filter: GenPoolFilter = serde_json::from_value(json).unwrap();
            assert_eq!(preview(&filter), None, "{filter:?}");
        }
    }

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
