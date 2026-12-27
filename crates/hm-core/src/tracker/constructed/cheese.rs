use super::*;
use crate::card_id::{DELICIOUS_CHEESE, GORGONZORMU};
use crate::tracker::session::{CreatorPoolAction, OppHandRec};

impl Tracker {
    pub(in crate::tracker) fn note_cheese_upgrade(&mut self, entity: i64, controller: i64) {
        if controller <= 0
            || controller == self.cs.my_player_id
            || self.cs.game.my_turn
            || self.cs.game.turn <= 0
        {
            return;
        }
        let Some(card) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        // A newly made cheese starts at 1. A copied or already upgraded one
        // needs its own script value rather than an age inferred from hand entry.
        if card.turn <= 0 || !self.is_fresh_cheese(card) {
            return;
        }
        let upgrades = self.cs.cheese_upgrades.entry(entity).or_default();
        if upgrades.last_turn < self.cs.game.turn {
            upgrades.last_turn = self.cs.game.turn;
            upgrades.count = (upgrades.count + 1).min(9);
        }
    }

    pub(in crate::tracker) fn cheese_held_cost(&self, entity: i64) -> Option<i64> {
        let observed = self
            .cs
            .script_data_num1
            .get(&entity)
            .copied()
            .filter(|n| *n > 0);
        let upgraded = self
            .cs
            .cheese_upgrades
            .get(&entity)
            .map(|progress| 1 + progress.count)
            .or_else(|| {
                self.cs
                    .opp_hand
                    .get(&entity)
                    .filter(|card| self.is_fresh_cheese(card))
                    .map(|_| 1)
            });
        observed.max(upgraded).map(|cost| cost.min(10))
    }

    fn is_fresh_cheese(&self, card: &OppHandRec) -> bool {
        self.confirmed_public_hand_birth(card)
            .is_some_and(|(actor, source, _)| {
                source == GORGONZORMU
                    && matches!(actor.action.as_ref(), Some(CreatorPoolAction::Play(_)))
                    && card
                        .visible_card_id()
                        .is_none_or(|id| id == DELICIOUS_CHEESE)
            })
    }

    pub(super) fn note_cheese_play(&mut self, ev: &ZoneEv<'_>) {
        if ev.card_id != DELICIOUS_CHEESE || ev.synthesized_snapshot || ev.block_ctx.in_game_reset {
            return;
        }
        let cost = ev.block_ctx.cheese_play_cost.or_else(|| {
            self.cs
                .cheese_upgrades
                .contains_key(&ev.entity_id)
                .then(|| self.cheese_held_cost(ev.entity_id))
                .flatten()
        });
        if let (Some(seq), Some(cost)) = (ev.block_ctx.first_play_zone_seq, cost) {
            self.cs
                .history
                .opp_play_pools
                .insert((ev.entity_id, seq), PlayedPoolEvidence::CheeseCost(cost));
        }
    }
}
