use super::card_details::CardRelatedContext;
use super::Tracker;
use hm_contract::types::{
    CardQueryContext, DynamicRelatedBranchVM, DynamicRelatedKind, DynamicRelatedVM,
};

impl Tracker {
    /// 最高可达发掘档位（1 基：3 = 史诗封顶、4 = 传说封顶）。
    /// `cs.max_excavate_tier` 保存的是炉石日志原值（0 基 `MAX_EXCAVATE_TIER`：2 → 3 档、3 → 4 档）。
    pub(super) fn highest_reachable_excavate_tier(&self, owner: i64) -> Option<i64> {
        if !self.cs.game.in_game || self.bg.bg_mode {
            return None;
        }
        self.cs
            .max_excavate_tier
            .get(&owner)
            .filter(|v| matches!(**v, 2 | 3))
            .map(|v| v + 1)
    }

    pub(super) fn excavate_progress(&self, owner: i64) -> Option<i64> {
        if owner <= 0 {
            return None;
        }
        let current = match self.cs.excavate_tier.get(&owner) {
            Some(n) => *n,
            None if !self.cs.play_timeline.has_gap()
                && self.cs.unobserved_turn.is_none()
                && !self.cs.pending_overflowed
                && self.cs.reconnect_board_replay.is_idle() =>
            {
                0
            }
            None => return None,
        };
        let max_tag = self.cs.max_excavate_tier.get(&owner);
        ((0..=3).contains(&current) && max_tag.is_none_or(|&m| matches!(m, 2 | 3)))
            .then_some(current)
    }

    pub(super) fn excavate_rewards(&self, owner: i64, tier: i64) -> Vec<String> {
        let Some(families) = self.rules.card_families() else {
            return Vec::new();
        };
        if (1..=3).contains(&tier) {
            families.excavate_tier_treasures(tier).to_vec()
        } else if tier == 4 {
            let random = self
                .cs
                .hero_power_entity
                .get(&owner)
                .and_then(|id| self.cs.hero_power_cards.get(id))
                .is_some_and(|id| families.is_excavate_random_hero_power(id));
            let hero = self
                .cs
                .current_pool_heroes
                .get(&owner)
                .and_then(|(id, _)| self.cards.get_by_alias(id));
            let classes = hero
                .and_then(|card| card.classes.as_ref())
                .filter(|v| !v.is_empty());
            let primary = self.current_pool_hero_class(owner);
            families
                .excavate_legendaries()
                .iter()
                .filter(|(class, _)| {
                    random
                        || classes.is_some_and(|list| list.iter().any(|c| c == *class))
                        || primary.as_deref() == Some(class.as_str())
                })
                .map(|(_, id)| id.clone())
                .collect()
        } else {
            Vec::new()
        }
    }

    pub(super) fn excavator_legendaries(&self, id: &str, owner: i64) -> Option<Vec<String>> {
        use crate::rules::highlights::HighlightZone;
        // Use the same producer list as the Reliquary Researcher synergy. The
        // EXCAVATE mechanic alone also marks cards that only check past excavations.
        let rule = self.rules.highlight_of("WW_432")?;
        if !rule
            .filters_in(HighlightZone::Hand)
            .any(|(filter, _)| filter.ids.iter().flatten().any(|source| source == id))
        {
            return None;
        }
        Some(if self.highest_reachable_excavate_tier(owner) == Some(3) {
            Vec::new()
        } else {
            self.excavate_rewards(owner, 4)
        })
    }

    /// A live excavator can preview all its owner's rewards, including later tiers.
    pub(super) fn excavate_source_pool(
        &self,
        id: &str,
        query: &CardQueryContext,
    ) -> Option<DynamicRelatedVM> {
        let entity = query.entity_id?;
        let owner = self.related_player_id(query.side);
        let legendaries = self.excavator_legendaries(id, owner)?;
        let power = self.cs.hero_power_entity.get(&owner) == Some(&entity)
            && self
                .cs
                .hero_power_cards
                .get(&entity)
                .is_some_and(|face| face == id);
        if !power && !self.detail_zone_entity_matches(entity, id, query.side) {
            return None;
        }
        self.excavate_tiers_pool(&legendaries)
    }

    pub(super) fn excavate_tiers_pool(&self, legendaries: &[String]) -> Option<DynamicRelatedVM> {
        let families = self.rules.card_families()?;
        let tiers = [
            ("excavateCommon", families.excavate_tier_treasures(1)),
            ("excavateRare", families.excavate_tier_treasures(2)),
            ("excavateEpic", families.excavate_tier_treasures(3)),
            ("excavateLegendary", legendaries),
        ];
        let mut branches = Vec::new();
        for (label, rewards) in tiers {
            let cards: Vec<_> = rewards
                .iter()
                .filter_map(|reward| self.cards.get_by_alias(reward))
                .map(|card| card.to_lite())
                .collect();
            if !cards.is_empty() {
                branches.push(DynamicRelatedBranchVM {
                    label: label.into(),
                    cards,
                    ..Default::default()
                });
            }
        }
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some("pop.excavateTreasures".into()),
            cards: branches.first()?.cards.clone(),
            branches: Some(branches),
            ..Default::default()
        })
    }

    /// The counter previews the next excavation for this controller. The log records
    /// the last tier reached, wrapping to zero when the final treasure enters hand.
    pub fn excavate_preview(&self, query: &CardQueryContext) -> CardRelatedContext {
        let empty = CardRelatedContext::default();
        let owner = self.related_player_id(query.side);
        if self.bg.bg_mode
            || self.catchup
            || self.catchup_active
            || owner <= 0
            || query.entity_id.is_some()
            || query.match_started_at <= 0
            || self.retained_match_started_at() != Some(query.match_started_at)
        {
            return empty;
        }
        let Some(current) = self.excavate_progress(owner) else {
            return empty;
        };
        let max_tier = self
            .cs
            .max_excavate_tier
            .get(&owner)
            .copied()
            .filter(|v| matches!(*v, 2 | 3))
            .map(|v| v + 1);
        let next_tier = match (current, max_tier) {
            (3, Some(3)) => 1,
            (3, Some(4)) => 4,
            (3, None) => {
                if self.current_pool_hero_class(owner).is_some()
                    && self.excavate_rewards(owner, 4).is_empty()
                {
                    1
                } else {
                    return empty;
                }
            }
            (c, _) => c + 1,
        };
        let reward_ids = self.excavate_rewards(owner, next_tier);
        let cards: Vec<_> = reward_ids
            .iter()
            .filter_map(|id| self.cards.get_by_alias(id))
            .map(|card| card.to_lite())
            .collect();
        if cards.is_empty() {
            return empty;
        }
        let targets = match reward_ids.as_slice() {
            [reward] => self
                .dynamic_related_for(reward, query.side, None)
                .map(|mut pool| {
                    if reward == "WW_001t27" {
                        pool.title_key = Some("pop.azeriteOxSummons".to_owned());
                    }
                    pool
                }),
            _ => None,
        };
        let title_key = match next_tier {
            1 => "pop.nextExcavate1",
            2 => "pop.nextExcavate2",
            3 => "pop.nextExcavate3",
            _ => "pop.nextExcavate4",
        };
        CardRelatedContext {
            query_side: Some(query.side),
            condition: Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                title_key: Some(title_key.to_owned()),
                cards,
                ..Default::default()
            }),
            dynamic: targets,
            ..Default::default()
        }
    }
}
