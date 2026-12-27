//! 追踪每次沙拉达希尔结算产生的梦境牌。

use indexmap::IndexSet;

use hm_contract::types::{DynamicRelatedVM, MatchSide};

use crate::card_id::{shaladrassil_dream_is_corrupted, SHALADRASSIL};
use crate::tracker::{session::ShaladrassilDream, Tracker};

use super::ZoneEv;

impl Tracker {
    pub(super) fn note_shaladrassil_reveal(
        &mut self,
        entity: i64,
        controller: i64,
        card_id: &str,
        creator_card_id: Option<&str>,
    ) {
        let Some(dream) = self.cs.history.shaladrassil_dreams.get_mut(&entity) else {
            return;
        };
        let displayed = self.cs.displayed_hand_creators.get(&entity).copied();
        if dream.played_face.is_none()
            && dream.cast.controller == controller
            && creator_card_id.is_none_or(|card| card == SHALADRASSIL)
            && displayed.is_none_or(|creator| creator == dream.cast.source)
            && (dream.creator_observed || displayed.is_some())
            && shaladrassil_dream_is_corrupted(card_id).is_some()
        {
            dream.played_face = Some(card_id.to_owned());
        }
    }

    pub(super) fn note_shaladrassil_zone(&mut self, ev: &ZoneEv<'_>) {
        let entity = ev.entity_id;
        if ev.identity_changed
            || ev.from_controller.is_some_and(|from| from != ev.controller)
            || ev.synthesized_snapshot
        {
            self.retire_unplayed_shaladrassil_dream(entity);
            return;
        }
        if ev.setup_phase || ev.during_mulligan || ev.block_ctx.in_game_reset {
            return;
        }
        if ev.to == "HAND" && matches!(ev.from, "CREATED" | "SETASIDE") {
            if let Some((cast, creator_observed)) = ev.block_ctx.shaladrassil_cast {
                crate::tracker::session::bounded_entry(
                    &mut self.cs.history.shaladrassil_dreams,
                    entity,
                    || ShaladrassilDream {
                        cast,
                        creator_observed,
                        played_face: None,
                    },
                );
            }
        }
        if ev.from == "HAND" && ev.to != "HAND" {
            let revealed = if let Some(dream) = self.cs.history.shaladrassil_dreams.get_mut(&entity)
            {
                let matches_dream = dream.played_face.is_none()
                    && dream.cast.controller == ev.controller
                    && ev.creator_card_id.is_none_or(|card| card == SHALADRASSIL)
                    && ev
                        .block_ctx
                        .creator_entity_id
                        .is_none_or(|creator| creator.get() == dream.cast.source)
                    && self
                        .cs
                        .displayed_hand_creators
                        .get(&entity)
                        .is_none_or(|creator| *creator == dream.cast.source)
                    && (dream.creator_observed
                        || ev.block_ctx.creator_entity_id.is_some()
                        || self.cs.displayed_hand_creators.contains_key(&entity))
                    && shaladrassil_dream_is_corrupted(ev.card_id).is_some();
                if matches_dream {
                    dream.played_face = Some(ev.card_id.to_owned());
                }
                dream.played_face.is_some()
            } else {
                true
            };
            if !revealed {
                self.retire_unplayed_shaladrassil_dream(entity);
            }
        }
    }

    pub(super) fn retire_unplayed_shaladrassil_dream(&mut self, entity: i64) {
        let dreams = &mut self.cs.history.shaladrassil_dreams;
        if dreams
            .get(&entity)
            .is_some_and(|dream| dream.played_face.is_none())
        {
            dreams.swap_remove(&entity);
        }
    }

    pub(in crate::tracker) fn shaladrassil_form_pool(
        &self,
        corrupted: bool,
    ) -> Option<DynamicRelatedVM> {
        let mut pool = self.dynamic_related_for(SHALADRASSIL, MatchSide::Me, None)?;
        pool.cards
            .retain(|card| shaladrassil_dream_is_corrupted(&card.card_id) == Some(corrupted));
        Some(pool)
    }

    pub(in crate::tracker) fn shaladrassil_hand_pool(
        &self,
        entity: i64,
    ) -> Option<DynamicRelatedVM> {
        let hand = self.cs.opp_hand.get(&entity)?;
        let dreams = &self.cs.history.shaladrassil_dreams;
        let dream = dreams.get(&entity)?;
        let displayed = self.cs.displayed_hand_creators.get(&entity).copied();
        if self.projected_opp_hand_card_id(hand).is_some()
            || dream.played_face.is_some()
            || !self.is_opponent_controller(dream.cast.controller)
            || hand
                .creator_card_id
                .as_deref()
                .is_some_and(|card| card != SHALADRASSIL)
            || displayed.is_some_and(|source| source != dream.cast.source)
            || (!dream.creator_observed && displayed.is_none())
        {
            return None;
        }
        let played: IndexSet<_> = dreams
            .values()
            .filter(|product| product.cast == dream.cast)
            .filter_map(|product| product.played_face.as_deref())
            .collect();
        let normal = played
            .iter()
            .any(|card| shaladrassil_dream_is_corrupted(card) == Some(false));
        let corrupted = played
            .iter()
            .any(|card| shaladrassil_dream_is_corrupted(card) == Some(true));
        let form = (normal != corrupted).then_some(corrupted);
        let mut pool = self.dynamic_related_for(SHALADRASSIL, MatchSide::Opp, None)?;
        pool.cards.retain(|card| {
            !played.contains(card.card_id.as_str())
                && form
                    .is_none_or(|want| shaladrassil_dream_is_corrupted(&card.card_id) == Some(want))
        });
        self.restamp_uniform_pool_odds(SHALADRASSIL, &mut pool);
        Some(pool)
    }
}
