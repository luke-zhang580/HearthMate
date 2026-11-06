//! Resolve a detail request against the current game, controller and exact entity.

use crate::types::{
    AssembleComponentVM, CardDynamicPartVM, CardQueryContext, DynamicRelatedVM, MatchSide,
};

use super::Tracker;

#[derive(Debug, Default)]
pub struct CardRelatedContext {
    /// None means that even static relations would describe an unconfirmed effect.
    pub effect_id: Option<String>,
    pub assemble: Option<AssembleComponentVM>,
    pub dynamic: Option<DynamicRelatedVM>,
    pub dynamic_parts: Option<Vec<CardDynamicPartVM>>,
}

impl Tracker {
    #[must_use]
    pub fn card_related_context(
        &self,
        card_id: &str,
        query: Option<&CardQueryContext>,
    ) -> CardRelatedContext {
        let mut result = CardRelatedContext {
            effect_id: Some(card_id.to_owned()),
            ..CardRelatedContext::default()
        };
        let Some(query) = query else { return result };
        if !self.cs.game.in_game
            || self.bg.bg_mode
            || self.catchup
            || self.catchup_active
            || query.match_started_at <= 0
            || self.game_vm().match_started_at != Some(query.match_started_at)
        {
            return CardRelatedContext::default();
        }
        if let Some(entity) = query.entity_id {
            if !self.detail_entity_matches(entity, card_id, query.side) {
                return CardRelatedContext::default();
            }
            let choice = self.live_assemble_choice(entity).is_some()
                || self
                    .cs
                    .discover
                    .as_ref()
                    .is_some_and(|d| d.cards.iter().any(|c| c.entity_id == entity));
            result.assemble = self.assembled_text(entity, card_id).or_else(|| {
                choice
                    .then(|| self.assemble_choice_text(entity, card_id))
                    .flatten()
            });
            if self
                .detail_assembled_halves(entity)
                .is_some_and(|halves| halves != [0, 0])
            {
                self.resolve_assembled_relations(card_id, query, &mut result);
                return result;
            }
        }
        if self
            .rules
            .assemble()
            .and_then(|r| r.relation_override(card_id))
            .is_some_and(|r| r.halves.iter().any(|half| !half.is_empty()))
        {
            self.resolve_assembled_relations(card_id, query, &mut result);
            // An ordinary printed card still owns its normal static relationships.
            result.effect_id = Some(card_id.to_owned());
            return result;
        }
        result.dynamic = result
            .effect_id
            .as_deref()
            .and_then(|id| self.dynamic_related_for(id, query.side, query.entity_id));
        result
    }

    fn detail_entity_matches(&self, entity: i64, id: &str, side: MatchSide) -> bool {
        if self.assembly_choice_hidden()
            && self
                .cs
                .discover
                .as_ref()
                .is_some_and(|d| d.cards.iter().any(|c| c.entity_id == entity))
        {
            return false;
        }
        self.detail_zone_entity_matches(entity, id, side)
            || (side == MatchSide::Me
                && self
                    .live_assemble_choice(entity)
                    .is_some_and(|c| c.card_id == id))
    }

    pub(super) fn detail_zone_entity_matches(
        &self,
        entity: i64,
        id: &str,
        side: MatchSide,
    ) -> bool {
        if entity <= 0 {
            return false;
        }
        if self.cs.my_player_id <= 0 {
            return false;
        }
        let owns = |controller| {
            controller > 0 && ((controller == self.cs.my_player_id) == (side == MatchSide::Me))
        };
        if side == MatchSide::Me && self.cs.my_hand.get(&entity).is_some_and(|c| c == id) {
            return true;
        }
        if side == MatchSide::Opp
            && self
                .cs
                .opp_hand
                .get(&entity)
                .and_then(|c| c.card_id.as_deref())
                == Some(id)
        {
            return true;
        }
        if self
            .cs
            .minions_in_play
            .get(&entity)
            .is_some_and(|c| c.card_id == id && owns(c.controller))
        {
            return true;
        }
        if self
            .cs
            .effects
            .get(&entity)
            .is_some_and(|c| c.card_id == id && owns(c.controller))
        {
            return true;
        }
        self.cs.discover.as_ref().is_some_and(|d| {
            owns(d.player_id.unwrap_or(self.cs.my_player_id))
                && d.cards
                    .iter()
                    .any(|c| c.entity_id == entity && c.card_id == id)
        })
    }
}
