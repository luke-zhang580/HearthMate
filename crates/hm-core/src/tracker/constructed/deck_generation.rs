use super::*;
use crate::tracker::session::{CreatorPoolAction, DeckGenerationBirth, DrawnSpellCopy};

impl Tracker {
    pub(super) fn note_drawn_spell_copies(
        &mut self,
        controller: i64,
        source: i64,
        source_id: &str,
        seq: std::num::NonZeroI64,
        card_id: &str,
        entities: &[i64],
    ) {
        if self.bg.bg_mode || controller <= 0 || !self.is_spell_card(card_id) {
            return;
        }
        for &entity in entities {
            self.note_deck_known(entity, controller, card_id, DeckKnownSource::Reveal, None);
        }
        if controller == self.cs.my_player_id {
            return;
        }
        for &entity in entities {
            self.cs.history.opp_drawn_spell_copies.insert(
                entity,
                DrawnSpellCopy {
                    controller,
                    source,
                    seq,
                    card_id: card_id.to_owned(),
                    source_card_id: source_id.to_owned(),
                },
            );
        }
        let actor = self.direct_pool_actor(
            controller,
            source,
            source_id,
            Some(CreatorPoolAction::Play(seq)),
        );
        self.record_played_creator_pool(actor, false);
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&(source, seq))
        {
            for &entity in entities {
                revealed.entry(entity).or_insert_with(|| card_id.to_owned());
            }
        }
    }

    pub(super) fn note_shuffled_spell_cast(
        &mut self,
        entity: i64,
        controller: i64,
        card_id: &str,
        creator: Option<i64>,
    ) {
        let history = &mut self.cs.history;
        let Some(copy) = history.opp_drawn_spell_copies.swap_remove(&entity) else {
            return;
        };
        if copy.controller == controller && copy.card_id == card_id && creator == Some(copy.source)
        {
            history
                .opp_shuffled_spell_casts
                .entry((copy.source, copy.seq))
                .or_default()
                .insert(entity, copy);
        }
    }

    pub(super) fn check_shuffled_spell_creator(
        &mut self,
        entity: i64,
        controller: i64,
        creator: i64,
    ) {
        if self
            .cs
            .shuffled_hand_products
            .get(&entity)
            .is_some_and(|(source, _)| {
                (creator > 0 && creator != *source) || controller == self.cs.my_player_id
            })
        {
            self.cs.shuffled_hand_products.swap_remove(&entity);
        }
        let copies = &mut self.cs.history.opp_drawn_spell_copies;
        if copies.get(&entity).is_some_and(|copy| {
            (creator > 0 && creator != copy.source)
                || (controller > 0 && controller != copy.controller)
        }) {
            copies.swap_remove(&entity);
        }
    }

    /// A hand slot disappears on shuffle. Keep its proven source action long enough
    /// to attribute a later public reveal, without exposing its face in the deck.
    pub(super) fn track_shuffled_hand_product(&mut self, ev: &ZoneEv<'_>) {
        let child = ev.entity_id;
        let returning = ev.from == "HAND" && ev.to == "DECK";
        if !returning && !self.cs.shuffled_hand_products.contains_key(&child) {
            return;
        }
        if ev.controller <= 0
            || self.cs.my_player_id <= 0
            || ev.controller == self.cs.my_player_id
            || ev.from_controller.is_some_and(|old| old != ev.controller)
            || ev.identity_changed
            || ev.synthesized_snapshot
            || ev.block_ctx.in_game_reset
            || ev.block_ctx.origin.as_deref().is_some_and(|o| {
                o.identity_changed
                    || o.forged == Some(true)
                    || o.transform_count.unwrap_or(0) > 0
                    || o.transformed_from_card.is_some_and(|id| id > 0)
            })
        {
            self.cs.shuffled_hand_products.swap_remove(&child);
            return;
        }
        if returning {
            let Some(hand) = self.cs.opp_hand.get(&child) else {
                return;
            };
            let Some(key) = hand.generation_action else {
                return;
            };
            let Some(creator) = hand
                .creator_pool_actor
                .as_ref()
                .and_then(|a| a.displayed_source_card_id.as_deref())
            else {
                return;
            };
            if hand.origin == OppHandOrigin::Created
                && !hand.forged_in_hand
                && !hand.private_discover_draw(Some(creator))
                && self
                    .cs
                    .displayed_hand_creators
                    .get(&child)
                    .is_none_or(|shown| *shown == key.0)
                && ev.block_ctx.origin.as_deref().is_some_and(|origin| {
                    origin
                        .creator
                        .iter()
                        .chain(&origin.displayed_creator)
                        .all(|reported| {
                            reported.entity_id == key.0
                                && (reported.card_id.is_empty() || reported.card_id == creator)
                        })
                })
                && self.observed_creator_filter(creator, child).is_some()
                && self
                    .confirmed_creator_pool_actor(hand, creator)
                    .is_some_and(|a| {
                        a.side == MatchSide::Opp
                            && a.displayed_source == Some(key.0)
                            && a.action
                                .as_ref()
                                .is_some_and(|action| action.seq() == key.1)
                    })
            {
                self.cs.shuffled_hand_products.insert(child, key);
            }
            return;
        }
        if matches!(ev.to, "DECK" | "HAND") {
            return;
        }
        let Some(key) = self.cs.shuffled_hand_products.swap_remove(&child) else {
            return;
        };
        if !matches!(ev.from, "DECK" | "HAND")
            || !matches!(ev.to, "PLAY" | "GRAVEYARD")
            || ev.card_id.is_empty()
        {
            return;
        }
        let Some(origin) = ev.block_ctx.origin.as_deref() else {
            return;
        };
        let Some(PlayedPoolEvidence::Creator { actor, revealed }) =
            self.cs.history.opp_play_pools.get_mut(&key)
        else {
            return;
        };
        let Some(id) = actor.displayed_source_card_id.as_deref() else {
            return;
        };
        let Some(real) = origin.creator.as_ref() else {
            return;
        };
        if real.entity_id == key.0
            && real.card_id == id
            && origin.displayed_creator.as_ref().is_none_or(|shown| {
                shown.entity_id == key.0 && (shown.card_id.is_empty() || shown.card_id == id)
            })
            && origin.initial_controller == Some(ev.controller)
        {
            revealed
                .entry(child)
                .or_insert_with(|| ev.card_id.to_owned());
        }
    }

    pub(super) fn track_generated_deck_card(&mut self, ev: &ZoneEv<'_>) {
        if matches!(ev.to, "HAND" | "PLAY" | "GRAVEYARD") && !ev.card_id.is_empty() {
            if let Some(actor) = self.generated_deck_origin(ev) {
                if let (MatchSide::Opp, Some(source), Some(action)) =
                    (actor.side, actor.displayed_source, actor.action.as_ref())
                {
                    let record = self
                        .cs
                        .history
                        .opp_play_pools
                        .entry((source, action.seq()))
                        .or_insert_with(|| PlayedPoolEvidence::Creator {
                            actor: Box::new(actor),
                            revealed: Default::default(),
                        });
                    if let PlayedPoolEvidence::Creator { revealed, .. } = record {
                        revealed
                            .entry(ev.entity_id)
                            .or_insert_with(|| ev.card_id.to_owned());
                    }
                }
            }
        }
        if ev.synthesized_snapshot
            || ev.identity_changed
            || ev.block_ctx.in_game_reset
            || !matches!(ev.to, "DECK" | "HAND")
            || self
                .cs
                .history
                .opp_deck_generation_births
                .get(&ev.entity_id)
                .is_some_and(|birth| birth.controller != ev.controller)
        {
            self.cs
                .history
                .opp_deck_generation_births
                .swap_remove(&ev.entity_id);
            return;
        }
        if self.bg.bg_mode
            || self.cs.my_player_id <= 0
            || ev.controller <= 0
            || ev.to != "DECK"
            || ev.setup_phase
        {
            return;
        }
        let block = ev.block_ctx;
        let (Some(source), Some(source_id)) = (
            block.block_source_entity,
            block.draw_source_card_id.as_deref(),
        ) else {
            return;
        };
        // Cultivator puts the selected discover entity into the deck. The other
        // offered entities never make this transition.
        let expected_from = if source_id == crate::card_id::KALDOREI_CULTIVATOR {
            "SETASIDE"
        } else {
            "CREATED"
        };
        if ev.from != expected_from {
            return;
        }
        let (side, source_controller, other_controller, action) =
            if crate::card_id::strip_set_prefix(source_id) == crate::card_id::MERCH_SELLER {
                let Some(seq) = block.related_pool_trigger_seq else {
                    return;
                };
                let source_side = if ev.controller == self.cs.my_player_id {
                    MatchSide::Opp
                } else {
                    MatchSide::Me
                };
                (
                    source_side,
                    self.related_player_id(source_side),
                    ev.controller,
                    CreatorPoolAction::Trigger(seq),
                )
            } else {
                let Some(seq) = block.deck_generation_play_seq else {
                    return;
                };
                if ev.controller == self.cs.my_player_id {
                    return;
                }
                (
                    MatchSide::Opp,
                    ev.controller,
                    self.cs.my_player_id,
                    CreatorPoolAction::Play(seq),
                )
            };
        let actor = CreatorPoolActor {
            side,
            hero: self.generation_hero(source_controller),
            opponent_class: self.current_pool_hero_class(other_controller),
            opponent_class_changed: false,
            displayed_source: Some(source),
            displayed_source_card_id: Some(source_id.into()),
            astrobiologist_play: None,
            dark_gift_proxy: None,
            deck_candidates: None,
            confirmed_by_creator: false,
            action: Some(action),
            discover_mana: None,
            sands_of_time_rewound: None,
            moon_blessing: None,
            public_hand_birth: None,
        };
        self.cs.history.opp_deck_generation_births.insert(
            ev.entity_id,
            DeckGenerationBirth {
                controller: ev.controller,
                actor,
            },
        );
        if let Some(origin) = block.origin.as_deref() {
            let mut creators = origin
                .creator
                .iter()
                .chain(origin.displayed_creator.iter())
                .filter(|creator| creator.entity_id > 0)
                .peekable();
            if creators.peek().is_some() {
                if creators.all(|creator| creator.entity_id == source) {
                    self.note_deck_generation_creator(ev.entity_id, ev.controller, source);
                } else {
                    self.cs
                        .history
                        .opp_deck_generation_births
                        .swap_remove(&ev.entity_id);
                }
            }
        }
    }

    pub(super) fn note_deck_generation_creator(
        &mut self,
        entity: i64,
        controller: i64,
        source: i64,
    ) {
        let history = &mut self.cs.history;
        let Some(birth) = history.opp_deck_generation_births.get_mut(&entity) else {
            return;
        };
        if controller != birth.controller || birth.actor.displayed_source != Some(source) {
            let old_source = birth.actor.displayed_source;
            history.opp_deck_generation_births.swap_remove(&entity);
            if let Some(hand) = self.cs.opp_hand.get_mut(&entity) {
                if hand
                    .creator_pool_actor
                    .as_ref()
                    .and_then(|actor| actor.displayed_source)
                    == old_source
                {
                    hand.creator_card_id = None;
                    hand.creator_pool_actor = None;
                }
            }
            return;
        }
        birth.actor.confirmed_by_creator = true;
        if birth.actor.side != MatchSide::Opp {
            return;
        }
        let Some(action) = birth.actor.action.as_ref() else {
            return;
        };
        history
            .opp_play_pools
            .entry((source, action.seq()))
            .or_insert_with(|| PlayedPoolEvidence::Creator {
                actor: Box::new(birth.actor.clone()),
                revealed: Default::default(),
            });
    }

    pub(super) fn generated_deck_origin(&self, ev: &ZoneEv<'_>) -> Option<CreatorPoolActor> {
        if !matches!(ev.from, "DECK" | "HAND")
            || ev
                .from_controller
                .is_some_and(|controller| controller != ev.controller)
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.block_ctx.in_game_reset
        {
            return None;
        }
        let origin = ev.block_ctx.origin.as_deref()?;
        if origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
        {
            return None;
        }
        let birth = self
            .cs
            .history
            .opp_deck_generation_births
            .get(&ev.entity_id)?;
        let source = birth.actor.displayed_source?;
        let source_id = birth.actor.displayed_source_card_id.as_deref()?;
        let deck_transform = crate::card_id::transforms_cards_in_own_deck(source_id);
        if ev.from == "HAND"
            && ((!deck_transform && source_id != crate::card_id::KALDOREI_CULTIVATOR)
                || ev.card_id.is_empty())
        {
            return None;
        }
        // A displayed creator identifies the affected slot. Only a later matching
        // real creator ties a revealed face to the replacement.
        if deck_transform
            && !origin
                .creator
                .as_ref()
                .is_some_and(|creator| creator.entity_id == source && creator.card_id == source_id)
        {
            return None;
        }
        if crate::card_id::strip_set_prefix(source_id) == crate::card_id::MERCH_SELLER
            && !ev.card_id.is_empty()
            && !self.is_spell_card(ev.card_id)
        {
            return None;
        }
        let mut creators = origin
            .creator
            .iter()
            .chain(origin.displayed_creator.iter())
            .filter(|creator| creator.entity_id > 0)
            .peekable();
        (birth.controller == ev.controller
            && (deck_transform
                || birth.actor.confirmed_by_creator
                || source_id == crate::card_id::KALDOREI_CULTIVATOR)
            && creators.peek().is_some()
            && creators.all(|creator| {
                creator.entity_id == source
                    && (creator.card_id.is_empty() || creator.card_id == source_id)
            }))
        .then(|| CreatorPoolActor {
            confirmed_by_creator: true,
            ..birth.actor.clone()
        })
    }
}
