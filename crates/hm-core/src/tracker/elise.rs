//! Elise's crafted locations publish two component dbf IDs when revealed.

use hm_contract::types::{DynamicRelatedVM, MatchSide};

use super::constructed::ZoneEv;
use super::session::OppHandRec;
use super::Tracker;

pub(super) const ELISE: &str = "TLC_100";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RunicDiscovery {
    source_entity: i64,
    pub location_id: &'static str,
    component_id: &'static str,
    pub discount: i64,
    pub hero: super::session::GenerationHero,
}

pub(super) fn is_elise_location(id: &str) -> bool {
    location_data(id).is_some()
}

fn location_data(id: &str) -> Option<(&'static str, &'static str, i64)> {
    Some(match id {
        "TLC_100t1" => ("TLC_100t1", "TLC_100t13", -1),
        "TLC_100t2" => ("TLC_100t2", "TLC_100t23", -4),
        "TLC_100t3" => ("TLC_100t3", "TLC_100t33", -7),
        _ => return None,
    })
}

impl Tracker {
    fn runic_component(&self, entity: i64, id: &str) -> Option<(&'static str, &'static str, i64)> {
        let (location, runic, discount) = location_data(id)?;
        let [first, second] = *self.cs.elise_location_parts.get(&entity)?;
        let first = self.cards.get_by_dbf(first)?.id.as_str();
        let second = self.cards.get_by_dbf(second)?.id.as_str();
        let is_component = |id: &str| {
            matches!(
                id.strip_prefix(location).map(str::as_bytes),
                Some([b'1'..=b'7'])
            )
        };
        (first != second
            && is_component(first)
            && is_component(second)
            && [first, second].contains(&runic))
        .then_some((location, runic, discount))
    }

    pub(super) fn runic_discovery_at_birth(&self, ev: &ZoneEv<'_>) -> Option<RunicDiscovery> {
        let block = ev.block_ctx;
        let source_entity = block.block_source_entity?;
        let (observed, controller) = block.hidden_hand_pool_source?;
        if block.in_game_reset || source_entity != observed || controller != ev.controller {
            return None;
        }
        let id = block.draw_source_card_id.as_deref()?;
        let (location_id, component_id, discount) = self.runic_component(source_entity, id)?;
        Some(RunicDiscovery {
            source_entity,
            location_id,
            component_id,
            discount,
            hero: self.generation_hero(controller),
        })
    }

    pub(super) fn confirmed_runic_discovery<'a>(
        &self,
        hand: &'a OppHandRec,
    ) -> Option<&'a RunicDiscovery> {
        let pick = hand.runic_discovery.as_ref()?;
        (self.cs.displayed_hand_creators.get(&hand.entity_id) == Some(&pick.source_entity)
            && hand
                .creator_card_id
                .as_deref()
                .is_none_or(|id| id == pick.location_id))
        .then_some(pick)
    }

    pub(super) fn runic_discovery_related(
        &self,
        pick: &RunicDiscovery,
    ) -> Option<DynamicRelatedVM> {
        if !self.supports_opponent_creator_pool() {
            return None;
        }
        let filter = self.rules.gen_pool_of(pick.component_id)?;
        pick.hero.class.as_ref()?;
        self.related_filter_for_hero(
            pick.component_id,
            filter,
            MatchSide::Opp,
            &pick.hero,
            None,
        )
    }

    pub(super) fn elise_location_related(
        &self,
        id: &str,
        side: MatchSide,
        entity: i64,
    ) -> Option<DynamicRelatedVM> {
        let (_, component, _) = self.runic_component(entity, id)?;
        let filter = self.rules.gen_pool_of(component)?;
        let hero = self.generation_hero(self.related_player_id(side));
        hero.class.as_ref()?;
        self.related_filter_for_hero(component, filter, side, &hero, None)
    }
}
