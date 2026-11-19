use super::card_details::CardRelatedContext;
use super::Tracker;
use hm_contract::types::{CardQueryContext, DynamicRelatedBranchVM, DynamicRelatedKind, DynamicRelatedVM};

const TREASURES: [[&str; 6]; 3] = [
    ["WW_001t4", "WW_001t3", "WW_001t18", "WW_001t", "WW_001t2", "DEEP_999t1"],
    ["WW_001t9", "WW_001t7", "WW_001t5", "WW_001t8", "WW_001t16", "DEEP_999t2"],
    ["WW_001t14", "WW_001t12", "WW_001t17", "WW_001t11", "WW_001t13", "DEEP_999t3"],
];

const LEGENDARIES: [(&str, &str); 7] = [
    ("DEATHKNIGHT", "WW_001t26"),
    ("MAGE", "WW_001t24"),
    ("ROGUE", "WW_001t23"),
    ("WARLOCK", "WW_001t25"),
    ("WARRIOR", "WW_001t27"),
    ("SHAMAN", "DEEP_999t5"),
    ("PALADIN", "DEEP_999t4"),
];

impl Tracker {
    pub fn is_excavate_reward(id: &str) -> bool {
        TREASURES.iter().any(|tier| tier.contains(&id))
            || LEGENDARIES.iter().any(|&(_, reward)| reward == id)
    }

    pub(super) fn excavate_max(&self, owner: i64) -> Option<i64> {
        if !self.cs.game.in_game || self.bg.bg_mode { return None; }
        self.cs.max_excavate_tier.get(&owner).filter(|v| matches!(**v, 2 | 3)).map(|v| v + 1)
    }

    pub(super) fn excavate_progress(&self, owner: i64) -> Option<i64> {
        if owner <= 0 { return None; }
        let current = match self.cs.excavate_tier.get(&owner) {
            Some(n) => *n,
            None if !self.cs.play_timeline.has_gap() && self.cs.unobserved_turn.is_none()
                && !self.cs.pending_overflowed && self.cs.reconnect_board_replay.is_idle() => 0,
            None => return None,
        };
        let max = self.cs.max_excavate_tier.get(&owner);
        ((0..=3).contains(&current) && max.is_none_or(|&m| matches!(m, 2 | 3) && current <= m))
            .then_some(current)
    }

    pub(super) fn excavate_rewards(&self, owner: i64, tier: i64) -> Vec<&'static str> {
        if (1..=3).contains(&tier) {
            TREASURES[(tier - 1) as usize].to_vec()
        } else if tier == 4 {
            let random = self.cs.hero_power_entity.get(&owner)
                .and_then(|id| self.cs.hero_power_cards.get(id))
                .is_some_and(|id| matches!(id.as_str(), "THD_100p" | "THD_100p2" | "THD_100p3"));
            let hero = self.cs.current_pool_heroes.get(&owner)
                .and_then(|(id, _)| self.cards.get_by_alias(id));
            let classes = hero.and_then(|card| card.classes.as_ref()).filter(|v| !v.is_empty());
            let primary = self.current_pool_hero_class(owner);
            LEGENDARIES.iter().filter(|(class, _)| random
                || classes.is_some_and(|list| list.iter().any(|c| c == class))
                || primary.as_deref() == Some(*class)).map(|(_, id)| *id).collect()
        } else { Vec::new() }
    }

    pub(super) fn excavator_legendaries(&self, id: &str, owner: i64) -> Option<Vec<&'static str>> {
        use crate::rules::highlights::HighlightZone;
        // Use the same producer list as the Reliquary Researcher synergy. The
        // EXCAVATE mechanic alone also marks cards that only check past excavations.
        let rule = self.rules.highlight_of("WW_432")?;
        if !rule.filters_in(HighlightZone::Hand).any(|(filter, _)|
            filter.ids.iter().flatten().any(|source| source == id)) {
            return None;
        }
        Some(if self.excavate_max(owner) == Some(3) { Vec::new() } else { self.excavate_rewards(owner, 4) })
    }

    /// A live excavator can preview all its owner's rewards, including later tiers.
    pub(super) fn excavate_source_pool(&self, id: &str, query: &CardQueryContext) -> Option<DynamicRelatedVM> {
        let entity = query.entity_id?;
        let owner = self.related_player_id(query.side);
        let legendaries = self.excavator_legendaries(id, owner)?;
        let power = self.cs.hero_power_entity.get(&owner) == Some(&entity)
            && self.cs.hero_power_cards.get(&entity).is_some_and(|face| face == id);
        if !power && !self.detail_zone_entity_matches(entity, id, query.side) {
            return None;
        }
        self.excavate_tiers_pool(&legendaries)
    }

    pub(super) fn excavate_tiers_pool(&self, legendaries: &[&str]) -> Option<DynamicRelatedVM> {
        let tiers = [
            ("excavateCommon", TREASURES[0].as_slice()), ("excavateRare", TREASURES[1].as_slice()),
            ("excavateEpic", TREASURES[2].as_slice()), ("excavateLegendary", legendaries),
        ];
        let mut branches = Vec::new();
        for (label, rewards) in tiers {
            let cards: Vec<_> = rewards.iter()
                .filter_map(|reward| self.cards.get_by_alias(reward)).map(|card| card.to_lite()).collect();
            if !cards.is_empty() {
                branches.push(DynamicRelatedBranchVM { label: label.into(), cards, ..Default::default() });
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
        if self.bg.bg_mode || self.catchup || self.catchup_active || owner <= 0
            || query.entity_id.is_some() || query.match_started_at <= 0
            || self.match_started_at() != Some(query.match_started_at)
        {
            return empty;
        }
        let Some(current) = self.excavate_progress(owner) else { return empty };
        if current == 3 && self.excavate_max(owner) != Some(4) { return empty; }
        let reward_ids = self.excavate_rewards(owner, current + 1);
        let cards: Vec<_> = reward_ids.iter().filter_map(|id| self.cards.get_by_alias(id))
            .map(|card| card.to_lite()).collect();
        if cards.is_empty() { return empty; }
        let targets = match reward_ids.as_slice() {
            [reward] => self.dynamic_related_for(reward, query.side, None).map(|mut pool| {
                if *reward == "WW_001t27" {
                    pool.title_key = Some("pop.azeriteOxSummons".to_owned());
                }
                pool
            }),
            _ => None,
        };
        CardRelatedContext {
            query_side: Some(query.side),
            condition: Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                title_key: Some(format!("pop.nextExcavate{}", current + 1)),
                cards,
                ..Default::default()
            }),
            dynamic: targets,
            ..Default::default()
        }
    }
}
