//! 出牌帧上的逐卡观测、待定入场落区、拼装待发布队列与法力/目标观察。

use super::*;

impl PowerLogParser {
    pub(super) fn gallywix_result(&self, entity: i64) -> Option<crate::events::GallywixBirth> {
        use crate::card_id::{strip_set_prefix, GALLYWIX, GALLYWIX_COIN};
        use crate::events::GallywixBirth;

        let (trigger, parents) = self.play_stack.split_last()?;
        let source = trigger.entity_id;
        let owner = trigger.actor_controller;
        if trigger.block_type != BlockType::Trigger
            || owner <= 0
            || source == entity
            || self.controller_of(source) != owner
            || self.tag_of(source, "ZONE") != Some("PLAY")
            || strip_set_prefix(self.card_id_str(source)) != GALLYWIX
        {
            return None;
        }
        let index = parents
            .iter()
            .rposition(|block| block.block_type == BlockType::Play)?;
        let cast = &parents[index];
        let caster = cast.actor_controller;
        let spell = self.card_id_str(cast.entity_id);
        if caster <= 0
            || caster == owner
            || !cast.root_hand_play
            || cast.counted_play_countered
            || self.tag_int(cast.entity_id, "COUNTERED") != 0
            || spell.is_empty()
            || strip_set_prefix(spell) == GALLYWIX_COIN
            || self.tag_of(cast.entity_id, "CARDTYPE") != Some("SPELL")
            || !matches!(
                self.tag_of(cast.entity_id, "ZONE"),
                Some("PLAY" | "GRAVEYARD")
            )
            || parents[index + 1..].iter().any(|block| {
                block.block_type != BlockType::Power
                    || block.entity_id != cast.entity_id
                    || block.actor_controller != caster
            })
        {
            return None;
        }
        let copied_from = self.tag_int(entity, "COPIED_FROM_ENTITY_ID");
        let recipient = self.controller_of(entity);
        if recipient == owner && (copied_from == 0 || copied_from == cast.entity_id) {
            Some(GallywixBirth {
                card_id: spell.to_owned(),
                copied_from: Some(NonZeroI64::new(cast.entity_id)?),
            })
        } else if recipient == caster && copied_from == 0 {
            Some(GallywixBirth {
                card_id: GALLYWIX_COIN.to_owned(),
                copied_from: None,
            })
        } else {
            None
        }
    }

    pub(super) fn orion_trigger(&self, controller: i64) -> Option<&PlayFrame> {
        self.play_stack.last().filter(|frame| {
            frame.block_type == BlockType::Trigger
                && controller > 0
                && frame.actor_controller == controller
                && crate::card_id::strip_set_prefix(self.card_id_str(frame.entity_id))
                    == crate::card_id::ORION_MANSION_MANAGER
        })
    }

    pub(super) fn observe_deck_cast(
        &mut self,
        id: i64,
        controller: i64,
        from: &str,
        to: &str,
    ) -> Option<crate::events::DeckCastAction> {
        use crate::card_id::{
            casts_from_deck_on_trigger, casts_secret_from_deck, strip_set_prefix,
        };
        use crate::events::DeckCastAction;

        if self.is_bg() || controller <= 0 || self.in_game_reset() {
            return None;
        }
        let effect = self.play_stack.last().filter(|frame| {
            matches!(frame.block_type, BlockType::Power | BlockType::Trigger)
                && frame.actor_controller == controller
                && frame.entity_id != id
        })?;
        let source = effect.entity_id;
        let source_id = strip_set_prefix(self.card_id_str(source));
        let shred = crate::card_id::casts_shred_of_time_from_deck(source_id);
        let secret_only = casts_secret_from_deck(source_id);
        let action = if casts_from_deck_on_trigger(source_id) {
            let trigger = self
                .play_stack
                .iter()
                .rfind(|frame| frame.block_type == BlockType::Trigger)?;
            if trigger.entity_id != source || trigger.actor_controller != controller {
                return None;
            }
            DeckCastAction::Trigger(NonZeroI64::new(trigger.seq)?)
        } else {
            if !shred && !secret_only && source_id != crate::card_id::VIOLET_TREASUREGILL {
                return None;
            }
            let play = self
                .play_stack
                .iter()
                .rfind(|frame| frame.block_type == BlockType::Play)?;
            if effect.block_type != BlockType::Power
                || play.entity_id != source
                || play.actor_controller != controller
            {
                return None;
            }
            DeckCastAction::Play(NonZeroI64::new(play.seq)?)
        };
        let card_id = self.card_id_str(id);
        let is_shred = card_id == crate::card_id::SHRED_OF_TIME;
        let displayed = self.tag_int(id, "DISPLAYED_CREATOR");
        // The dragons consume a deck entity and cast a newly revealed spell
        // in the same battlecry. Treasuregill casts the original deck entity.
        let shred_proxy = shred
            && is_shred
            && matches!(from, "SETASIDE" | "CREATED")
            && to == "PLAY"
            && self.tag_int(id, "CREATOR") == source
            && (displayed == 0 || displayed == source);
        let track_extraction = !shred || card_id.is_empty() || is_shred;
        let frame = self.play_stack.last_mut()?;
        if from == "DECK" && to == "SETASIDE" {
            if track_extraction {
                let entities = &mut frame.card_mut().deck_cast_entities;
                if !entities.contains(&id) {
                    entities.push(id);
                }
            }
            return None;
        }
        let extracted = from == "SETASIDE" && frame.card().deck_cast_entities.contains(&id);
        if let Some(card) = frame.card_opt_mut() {
            card.deck_cast_entities.retain(|entity| *entity != id);
        }
        if shred {
            let proxy = shred_proxy && frame.card().deck_cast_entities.len() == 1;
            if proxy {
                if let Some(card) = frame.card_opt_mut() {
                    card.deck_cast_entities.clear();
                }
            }
            return (proxy || (is_shred && to == "PLAY" && (from == "DECK" || extracted)))
                .then_some(action);
        }
        let cast_zone = to == "SECRET" || (to == "PLAY" && !secret_only);
        (cast_zone && (from == "DECK" || extracted)).then_some(action)
    }

    pub(super) fn observe_drawn_spell_shuffle(
        &mut self,
        id: i64,
        controller: i64,
        from: &str,
        to: &str,
    ) {
        let Some(frame) = self.play_stack.last().filter(|frame| {
            frame.card().drawn_spell_shuffle.is_some()
                && frame.actor_controller == controller
                && controller > 0
                && frame.entity_id != id
        }) else {
            return;
        };
        let selected = from == "SETASIDE" && to == "HAND";
        let copy = matches!(from, "CREATED" | "SETASIDE") && to == "DECK";
        if !selected && !copy {
            return;
        }
        let copy_limit =
            crate::card_id::fixed_drawn_spell_product(self.card_id_str(frame.entity_id))
                .map_or(2, |(_, count)| count);
        let Some(batch) = self
            .play_stack
            .last_mut()
            .and_then(PlayFrame::card_opt_mut)
            .and_then(|c| c.drawn_spell_shuffle.as_mut())
        else {
            return;
        };
        if selected {
            batch.ambiguous |= batch.selected.replace(id).is_some_and(|old| old != id);
        }
        if copy && !batch.copies.contains(&id) {
            if batch.copies.len() == copy_limit {
                batch.ambiguous = true;
            } else {
                batch.copies.push(id);
            }
        }
    }

    pub(super) fn emit_drawn_spell_copies(&mut self, frame: &PlayFrame) {
        let Some(batch) = frame
            .card()
            .drawn_spell_shuffle
            .as_ref()
            .filter(|batch| !batch.ambiguous)
        else {
            return;
        };
        let source_card = self.card_id_str(frame.entity_id);
        let Some(play) = self
            .play_stack
            .iter()
            .rfind(|play| play.block_type == BlockType::Play)
        else {
            return;
        };
        if play.entity_id != frame.entity_id
            || play.actor_controller != frame.actor_controller
            || self.in_game_reset()
        {
            return;
        }
        let fixed = crate::card_id::fixed_drawn_spell_product(source_card).map(|(id, _)| id);
        let card_id = if let Some(fixed) = fixed {
            fixed
        } else {
            let Some(selected) = batch.selected else {
                return;
            };
            if source_card != crate::card_id::RUNIC_ADORNMENT
                || self.tag_of(selected, "ZONE") != Some("HAND")
                || self.tag_of(selected, "CARDTYPE") != Some("SPELL")
                || self.controller_of(selected) != frame.actor_controller
                || !self.has_unambiguous_creator(selected, frame.entity_id)
            {
                return;
            }
            self.card_id_str(selected)
        };
        if card_id.is_empty() {
            return;
        }
        let Some(play_seq) = NonZeroI64::new(play.seq) else {
            return;
        };
        let entities: Vec<_> = batch
            .copies
            .iter()
            .copied()
            .filter(|&id| {
                self.tag_of(id, "ZONE") == Some("DECK")
                    && self.controller_of(id) == frame.actor_controller
                    && (self.tag_of(id, "CASTS_WHEN_DRAWN") == Some("1")
                        || self.tag_of(id, "1077") == Some("1"))
                    && (self.card_id_str(id) == card_id
                        || fixed.is_none() && self.card_id_str(id).is_empty())
                    && self.has_unambiguous_creator(id, frame.entity_id)
            })
            .collect();
        if !entities.is_empty() {
            self.emit(PowerEvent::DrawnSpellCopies {
                controller: frame.actor_controller,
                source_entity_id: frame.entity_id,
                source_card_id: source_card.to_owned(),
                play_seq,
                card_id: card_id.to_owned(),
                entities,
            });
        }
    }

    pub(super) fn has_unambiguous_creator(&self, entity: i64, source: i64) -> bool {
        self.origin_observation(entity).is_some_and(|origin| {
            let refs = origin.creator.iter().chain(origin.displayed_creator.iter());
            !origin.identity_changed
                && refs.clone().any(|c| c.entity_id == source)
                && refs
                    .filter(|c| c.entity_id > 0)
                    .all(|c| c.entity_id == source)
        })
    }

    pub(super) fn note_produced_hand_entry(&mut self, id: i64) {
        use crate::card_id::{EMERGENCY_MEETING, FOOLS_GOLD, NOXIOUS_BRIBE, THISTLE_TEA_SET};

        let Some(frame) = self.play_stack.last() else {
            return;
        };
        if frame.block_type != BlockType::Power
            || !matches!(
                self.card_id_str(frame.entity_id),
                NOXIOUS_BRIBE | THISTLE_TEA_SET | FOOLS_GOLD | EMERGENCY_MEETING
            )
        {
            return;
        }
        if let Some(frame) = self.play_stack.last_mut() {
            let entries = &mut frame.card_mut().produced_hand_entries;
            if !entries.contains(&id) {
                entries.push(id);
            }
        }
    }

    pub(super) fn emit_tea_set_pair(&mut self, frame: &PlayFrame) {
        let [first, second] = frame.card().produced_hand_entries.as_slice() else {
            return;
        };
        let source = frame.entity_id;
        let controller = frame.actor_controller;
        let cards = [*first, *second];
        if self.card_id_str(source) != crate::card_id::THISTLE_TEA_SET
            || self.local_player_id <= 0
            || controller <= 0
            || controller == self.local_player_id
            || self.synthesized_snapshot_active
            || self.in_game_reset()
            || !cards.iter().all(|&id| {
                self.controller_of(id) == controller
                    && self.tag_of(id, "ZONE") == Some("HAND")
                    && self
                        .tag_of(id, "CARDTYPE")
                        .is_none_or(|kind| matches!(kind, "SPELL" | "INVALID"))
                    && self.has_unambiguous_creator(id, source)
            })
        {
            return;
        }
        let a = self.card_id_str(cards[0]);
        let b = self.card_id_str(cards[1]);
        if a.is_empty() || b.is_empty() || a == b {
            self.emit(PowerEvent::TeaSetHandPair {
                source,
                controller,
                cards,
            });
        }
    }

    fn controller_hand_is_full(&self, controller: i64) -> bool {
        let max_hand = self
            .players
            .get(&controller)
            .map(|p| self.tag_int(p.entity_id, "MAXHANDSIZE"))
            .filter(|&n| n > 0)
            .unwrap_or(10);
        let hand_count = self
            .entities
            .values()
            .filter(|e| {
                e.tags.get("ZONE").is_some_and(|z| z == "HAND")
                    && e.tags.get("CONTROLLER").and_then(|c| strict_int(c)) == Some(controller)
            })
            .count() as i64;
        hand_count >= max_hand
    }

    pub(super) fn emit_fools_gold_pair(&mut self, frame: &PlayFrame) {
        let source = frame.entity_id;
        let controller = frame.actor_controller;
        if self.card_id_str(source) != crate::card_id::FOOLS_GOLD
            || controller <= 0
            || self.synthesized_snapshot_active
            || self.in_game_reset()
        {
            return;
        }
        // 海盗与元素按卡面顺序进手；手牌已满时允许只收到前缀海盗。
        let (cards, present): ([i64; 2], &[i64]) =
            match frame.card().produced_hand_entries.as_slice() {
                [pirate, elemental] => ([*pirate, *elemental], &[*pirate, *elemental]),
                [pirate] if self.controller_hand_is_full(controller) => ([*pirate, 0], &[*pirate]),
                _ => return,
            };
        let _ = present;
        if !cards.iter().copied().filter(|&id| id > 0).all(|id| {
            self.controller_of(id) == controller
                && self.tag_of(id, "ZONE") == Some("HAND")
                && self
                    .tag_of(id, "CARDTYPE")
                    .is_none_or(|kind| matches!(kind, "MINION" | "INVALID"))
                && self.entities.get(&id).is_some_and(|entity| {
                    entity.origin.definition
                        == crate::events::OriginDefinition::LiveCreationObserved
                })
                && self.has_unambiguous_creator(id, source)
        }) {
            return;
        }
        if let Some(play_seq) = self
            .source_payment_play(source, controller)
            .and_then(|play| NonZeroI64::new(play.seq))
        {
            self.emit(PowerEvent::FoolsGoldHandPair {
                source,
                controller,
                play_seq,
                cards,
            });
        }
    }

    pub(super) fn emit_emergency_meeting_group(&mut self, frame: &PlayFrame) {
        let source = frame.entity_id;
        let controller = frame.actor_controller;
        if self.card_id_str(source) != crate::card_id::EMERGENCY_MEETING
            || self.local_player_id <= 0
            || controller <= 0
            || controller == self.local_player_id
            || self.synthesized_snapshot_active
            || self.in_game_reset()
        {
            return;
        }
        let entries = frame.card().produced_hand_entries.as_slice();
        let hand_full = self.controller_hand_is_full(controller);
        let cards = match entries {
            [first, second, third] => {
                let mut positions =
                    [*first, *second, *third].map(|id| (self.tag_int(id, "ZONE_POSITION"), id));
                positions.sort_unstable();
                let [(left, first), (middle, second), (right, third)] = positions;
                if left <= 0
                    || left.checked_add(1) != Some(middle)
                    || middle.checked_add(1) != Some(right)
                {
                    return;
                }
                [first, second, third]
            }
            [first, second] if hand_full => {
                let mut positions =
                    [*first, *second].map(|id| (self.tag_int(id, "ZONE_POSITION"), id));
                positions.sort_unstable();
                let [(left, first), (middle, second)] = positions;
                if left <= 0 || left.checked_add(1) != Some(middle) {
                    return;
                }
                [first, second, 0]
            }
            [first] if hand_full => {
                if self.tag_int(*first, "ZONE_POSITION") <= 0 {
                    return;
                }
                [*first, 0, 0]
            }
            _ => return,
        };
        if !cards.iter().copied().filter(|&id| id > 0).all(|id| {
            self.controller_of(id) == controller
                && self.tag_of(id, "ZONE") == Some("HAND")
                && self
                    .tag_of(id, "CARDTYPE")
                    .is_none_or(|kind| matches!(kind, "MINION" | "INVALID"))
                && self.origin_observation(id).is_some_and(|origin| {
                    origin.definition == crate::events::OriginDefinition::LiveCreationObserved
                })
                && self.has_unambiguous_creator(id, source)
        }) {
            return;
        }
        if let Some(play_seq) = self
            .source_payment_play(source, controller)
            .and_then(|play| NonZeroI64::new(play.seq))
        {
            self.emit(PowerEvent::EmergencyMeetingHandGroup {
                source,
                controller,
                play_seq,
                cards,
            });
        }
    }

    pub(super) fn emit_noxious_bribe_copy(&mut self, frame: &PlayFrame) {
        let local = self.local_player_id;
        let bribe_entries = &frame.card().produced_hand_entries;
        if bribe_entries.is_empty()
            || local <= 0
            || frame.actor_controller <= 0
            || self.card_id_str(frame.entity_id) != crate::card_id::NOXIOUS_BRIBE
        {
            return;
        }
        let source = frame.entity_id;
        let mut products = bribe_entries.iter().copied().filter(|&id| {
            self.tag_of(id, "ZONE") == Some("HAND") && self.is_noxious_bribe_product(id, source)
        });
        let Some(first) = products.next() else { return };
        let second = products.next();
        if products.next().is_some() {
            return;
        }
        let Some(second) = second else {
            if frame.actor_controller != local && self.controller_of(first) == local {
                self.defer_linked_noxious_bribe_copy(first, source, frame.actor_controller);
            }
            return;
        };
        let (visible, hidden) = if self.controller_of(first) == local {
            (first, second)
        } else {
            (second, first)
        };
        let controller = self.controller_of(hidden);
        let card_id = self.card_id_str(visible);
        if self.controller_of(visible) != local
            || controller <= 0
            || controller == local
            || card_id.is_empty()
            || !self.card_id_str(hidden).is_empty()
        {
            return;
        }
        // The local pick and its plain gift can lack a copy tag. The enemy's
        // hidden pick requires the explicit link from the visible gift.
        let linked = if frame.actor_controller == local {
            let copied_from = self.tag_int(hidden, "COPIED_FROM_ENTITY_ID");
            copied_from == 0 || copied_from == visible
        } else {
            frame.actor_controller == controller
                && self.tag_int(visible, "COPIED_FROM_ENTITY_ID") == hidden
        };
        if linked {
            self.emit(PowerEvent::NoxiousBribeCopy {
                entity_id: hidden,
                controller,
                source_entity_id: frame.entity_id,
                card_id: card_id.to_owned(),
            });
        }
    }

    pub(super) fn is_noxious_bribe_product(&self, id: i64, source: i64) -> bool {
        let Some(entity) = self.entities.get(&id) else {
            return false;
        };
        let origin = &entity.origin;
        let refs = origin.creator.iter().chain(origin.displayed_creator.iter());
        self.tag_of(id, "CARDTYPE") != Some("ENCHANTMENT")
            && self.card_id_str(id) != "JAIL_861e"
            && origin.definition == crate::events::OriginDefinition::LiveCreationObserved
            && origin.initial_controller == Some(self.controller_of(id))
            && !origin.identity_changed
            && origin.forged != Some(true)
            && refs.clone().any(|creator| creator.entity_id == source)
            && refs
                .filter(|creator| creator.entity_id > 0)
                .all(|creator| creator.entity_id == source)
    }

    pub(super) fn defer_linked_noxious_bribe_copy(
        &mut self,
        gift: i64,
        source: i64,
        controller: i64,
    ) {
        let hidden = self.tag_int(gift, "COPIED_FROM_ENTITY_ID");
        let card_id = self.card_id_str(gift);
        let current_owner = self.controller_of(hidden);
        if hidden <= 0
            || hidden == gift
            || hidden == source
            || card_id.is_empty()
            || !self.card_id_str(hidden).is_empty()
            || self
                .tag_of(hidden, "ZONE")
                .is_some_and(|zone| zone != "SETASIDE")
            || current_owner != 0 && current_owner != controller
        {
            return;
        }
        self.pending_bribe_copies.insert(
            hidden,
            PendingNoxiousBribeCopy {
                source,
                controller,
                gift,
                card_id: card_id.to_owned(),
            },
        );
    }

    pub(super) fn finish_linked_noxious_bribe_copy(
        &mut self,
        hidden: i64,
        copy: PendingNoxiousBribeCopy,
    ) {
        if self.controller_of(hidden) != copy.controller
            || copy.controller == self.local_player_id
            || !self.card_id_str(hidden).is_empty()
            || !self.is_noxious_bribe_product(hidden, copy.source)
            || self.controller_of(copy.gift) != self.local_player_id
            || self.tag_of(copy.gift, "ZONE") != Some("HAND")
            || self.tag_int(copy.gift, "COPIED_FROM_ENTITY_ID") != hidden
            || self.card_id_str(copy.gift) != copy.card_id
            || !self.is_noxious_bribe_product(copy.gift, copy.source)
        {
            return;
        }
        self.emit(PowerEvent::NoxiousBribeCopy {
            entity_id: hidden,
            controller: copy.controller,
            source_entity_id: copy.source,
            card_id: copy.card_id,
        });
    }

    pub(super) fn finish_archaedas_hammer_spell(&mut self, frame: &PlayFrame) {
        if frame.block_type != BlockType::Power
            || self.is_bg()
            || self.in_game_reset()
            || self.setup_phase
            || self.synthesized_snapshot_active
        {
            return;
        }
        let Some(trigger) = self.play_stack.last() else {
            return;
        };
        let spell = frame.entity_id;
        let weapon = trigger.entity_id;
        let controller = frame.actor_controller;
        let card_id = self.card_id_str(spell);
        // 最后一击可能在法术 `POWER` 闭合前先令战锤耐久耗尽破碎。
        if trigger.block_type != BlockType::Trigger
            || self.card_id_str(weapon) != crate::card_id::ARCHAEDAS_HAMMER
            || !matches!(self.tag_of(weapon, "ZONE"), Some("PLAY" | "GRAVEYARD"))
            || self.tag_int(weapon, "DISPLAY_CARD_ON_MOUSEOVER") > 0
            || controller <= 0
            || controller != trigger.actor_controller
            || controller != self.controller_of(weapon)
            || controller != self.controller_of(spell)
            || self.tag_int(spell, "CREATOR") != weapon
            || self.tag_int(spell, "REVEALED") != 1
            || self.tag_of(spell, "CARDTYPE") != Some("SPELL")
            || self.is_entity_countered(spell)
            || card_id.is_empty()
        {
            return;
        }

        self.emit(PowerEvent::ArchaedasHammerSpell {
            weapon,
            controller,
            card_id: card_id.to_owned(),
        });
    }

    pub(super) fn emit_drawn_spell_cast(&mut self, frame: &PlayFrame) {
        let Some(card_id) = frame.card().drawn_spell.as_ref() else {
            return;
        };
        let id = frame.entity_id;
        if self.controller_of(id) != frame.actor_controller
            || (!self.card_id_str(id).is_empty() && self.card_id_str(id) != card_id)
            || self.tag_int(id, "COUNTER") != 0
        {
            return;
        }
        let Some(origin) = self.origin_observation(id) else {
            return;
        };
        let mut creators = origin
            .creator
            .iter()
            .chain(origin.displayed_creator.iter())
            .map(|creator| creator.entity_id)
            .filter(|&creator| creator > 0);
        let creator_entity_id = creators.next().filter(|source| {
            !origin.identity_changed && creators.all(|creator| creator == *source)
        });
        self.emit(PowerEvent::DrawnSpellCast {
            entity_id: id,
            controller: frame.actor_controller,
            card_id: card_id.clone(),
            creator_entity_id,
            cast_seq: std::num::NonZeroI64::new(frame.seq),
        });
    }

    pub(super) fn observe_icebelt_zone(
        &mut self,
        id: i64,
        controller: i64,
        from: &str,
        to: &str,
        uncertain: bool,
    ) {
        let direct = self.play_stack.len() == 2;
        let Some(frame) = self.play_stack.get_mut(1) else {
            return;
        };
        let frame_actor_controller = frame.actor_controller;
        let frame_entity_id = frame.entity_id;
        let Some(cry) = frame.card_opt_mut().and_then(|c| c.icebelt.as_mut()) else {
            return;
        };
        if cry.draws.contains(&id) && (uncertain || (from == "HAND" && to != "HAND")) {
            cry.incomplete = true;
        }
        if !direct || frame_actor_controller != controller {
            return;
        }
        if uncertain {
            cry.incomplete = true;
        } else if from == "DECK" && to != "DECK" {
            if to == "HAND" && cry.draws.len() < 2 && !cry.draws.contains(&id) {
                cry.draws.push(id);
            } else {
                cry.incomplete = true;
            }
        } else if to == "PLAY"
            && matches!(from, "CREATED" | "SETASIDE")
            && self.entities.get(&id).is_some_and(|e| {
                matches!(e.card_id.as_str(), "CORE_CS2_033" | "CS2_033")
                    && !e.origin.identity_changed
                    && e.origin
                        .creator
                        .as_ref()
                        .is_some_and(|c| c.entity_id == frame_entity_id)
                    && e.origin
                        .displayed_creator
                        .as_ref()
                        .is_none_or(|c| c.entity_id == 0 || c.entity_id == frame_entity_id)
            })
        {
            if cry.draws.is_empty() {
                cry.incomplete = true;
            } else {
                let summoned = &mut cry.water_after_draw[cry.draws.len() - 1];
                if !summoned.contains(&id) {
                    summoned.push(id);
                }
            }
        }
    }

    pub(super) fn printed_icebelt(&self, id: i64) -> bool {
        self.card_id_str(id) == "BE_270"
            && self.tag_of(id, "ZONE") == Some("PLAY")
            && [
                "CRAFTABLE_FIRST_HALF_DBID",
                "CRAFTABLE_SECOND_HALF_DBID",
                "ASSEMBLED_MINION",
            ]
            .iter()
            .all(|tag| self.tag_of(id, tag).is_none_or(|v| v == "0"))
    }

    pub(super) fn finish_icebelt(&mut self, frame: &PlayFrame, cry: &IcebeltBattlecry) {
        let [a, b] = cry.draws.as_slice() else { return };
        let cards = [*a, *b];
        let [after_first, after_second] = &cry.water_after_draw;
        if cry.incomplete
            || (after_first.is_empty() && after_second.is_empty())
            || !self.printed_icebelt(frame.entity_id)
            || self.controller_of(frame.entity_id) != frame.actor_controller
            || cards.iter().any(|&id| {
                self.controller_of(id) != frame.actor_controller
                    || self.tag_of(id, "ZONE") != Some("HAND")
                    || self
                        .entities
                        .get(&id)
                        .is_none_or(|e| e.origin.identity_changed)
            })
        {
            return;
        }
        let card_types = cards.map(|id| self.tag_of(id, "CARDTYPE").map(str::to_owned));
        let both_non_minions = matches!(
            (after_first.as_slice(), after_second.as_slice()),
            ([first], [second]) if first != second
        );
        self.emit(PowerEvent::IcebeltDrawPair {
            source: frame.entity_id,
            controller: frame.actor_controller,
            cards,
            card_types,
            both_non_minions,
        });
    }

    pub(super) fn is_assembled_hand_entry(
        &self,
        result: i64,
        source: i64,
        controller: i64,
        effect: &PlayFrame,
    ) -> bool {
        effect.block_type == BlockType::Power
            && effect.entity_id == source
            && effect.actor_controller == controller
            && controller > 0
            && self.controller_of(result) == controller
            && self.tag_of(result, "ZONE") == Some("HAND")
            && self
                .tag_by_alias(source, &["ASSEMBLE_TARGET", "4694"])
                .and_then(strict_int)
                == Some(result)
            && self.tag_int(result, "DISPLAYED_CREATOR") == source
            && !self.in_game_reset()
    }

    pub(super) fn assembly_option_compatible(&self, option: i64, pending: PendingAssembly) -> bool {
        self.entities.get(&option).is_some_and(|entity| {
            let owner = self.controller_of(option);
            !entity.origin.identity_changed
                && (owner == 0 || owner == pending.controller)
                && !matches!(
                    self.tag_of(option, "ZONE"),
                    Some("HAND" | "PLAY" | "DECK" | "SECRET")
                )
                && [&entity.origin.creator, &entity.origin.displayed_creator]
                    .into_iter()
                    .flatten()
                    .all(|creator| creator.entity_id == 0 || creator.entity_id == pending.source)
        })
    }

    pub(super) fn assembly_donor(
        &self,
        selected: i64,
        source: i64,
        controller: i64,
    ) -> Option<crate::events::AssemblyDonor> {
        let origin = &self.entities.get(&selected)?.origin;
        if self.controller_of(selected) != controller
            || origin.creator.as_ref()?.entity_id != source
            || !matches!(
                self.tag_of(selected, "ZONE"),
                Some("SETASIDE" | "GRAVEYARD" | "REMOVEDFROMGAME")
            )
            || origin.identity_changed
            || origin
                .displayed_creator
                .as_ref()
                .is_some_and(|c| c.entity_id != 0 && c.entity_id != source)
        {
            return None;
        }
        let half_value = |tag: &str| self.tag_of(selected, tag).map_or(Some(0), strict_int);
        let (half, value) = match (
            half_value("CRAFTABLE_FIRST_HALF_DBID")?,
            half_value("CRAFTABLE_SECOND_HALF_DBID")?,
        ) {
            (first, 1) if first == 0 || first > 1 => (1, first),
            (1, second) if second == 0 || second > 1 => (2, second),
            _ => return None,
        };
        if value == 0 && self.card_id_str(selected).is_empty() {
            return None;
        }
        Some(crate::events::AssemblyDonor {
            half,
            card_id: self.card_id_of(selected),
            override_dbf: NonZeroI64::new(value),
        })
    }

    /// 清除实体的待发布拼装选项（先只读判空，避免无待发布项时触发 `Arc::make_mut`）。
    pub(super) fn clear_pending_assembly(&mut self, id: i64) {
        if self
            .entities
            .get(&id)
            .is_some_and(|e| e.pending_assembly.is_some())
        {
            if let Some(entity) = self.entity_mut(id) {
                entity.pending_assembly = None;
            }
        }
    }

    pub(super) fn publish_pending_assembly(&mut self, option: i64) {
        let Some(&pending) = self
            .entities
            .get(&option)
            .and_then(|e| e.pending_assembly.as_deref())
        else {
            return;
        };
        if !self.assembly_option_compatible(option, pending)
            || self.synthesized_snapshot_active
            || self.is_bg()
            || self.in_game_reset()
            || self.tag_of(pending.target, "ZONE") != Some("HAND")
            || self.controller_of(pending.target) != pending.controller
            || self.tag_int(pending.target, "DISPLAYED_CREATOR") != pending.source
            || self
                .entities
                .get(&pending.target)
                .is_none_or(|e| e.origin.identity_changed)
        {
            self.clear_pending_assembly(option);
            return;
        }
        // 供体信息尚未齐全时必须保留 pending_assembly，等待后续标签或揭示再次触发发布。
        let Some(donor) = self.assembly_donor(option, pending.source, pending.controller) else {
            return;
        };
        self.clear_pending_assembly(option);
        self.emit(PowerEvent::AssemblyOptionRevealed {
            target: pending.target,
            source: pending.source,
            controller: pending.controller,
            option,
            donor,
        });
    }

    pub(super) fn note_rafaam_replacements(&mut self) {
        let [play, power] = self.play_stack.as_slice() else {
            return;
        };
        let source = power.entity_id;
        let controller = power.actor_controller;
        let source_card = self.card_id_str(source);
        if !play.root_hand_play
            || source != play.entity_id
            || controller <= 0
            || controller != play.actor_controller
            || play.counted_play_countered
            || self.tag_int(source, "COUNTER") != 0
            || self.tag_of(source, "ZONE") != Some("PLAY")
            || self.tag_int(source, "ASSEMBLED_MINION") != 0
            || self.tag_int(source, "CRAFTABLE_FIRST_HALF_DBID") != 0
            || self.tag_int(source, "CRAFTABLE_SECOND_HALF_DBID") != 0
        {
            return;
        }
        let Some(play_seq) = self.direct_deck_effect_play(source, source_card) else {
            return;
        };
        let cause = crate::events::HandTransformCause::Rafaam {
            source,
            play_seq,
            core_reprint: source_card == crate::card_id::ARCH_VILLAIN_RAFAAM_CORE,
        };
        // 战吼文本会替换这两个区域中已有的全部卡牌；须在内部嵌套抽牌或衍生效果前先冻结槽位。
        let affected: Vec<_> = self
            .entities
            .keys()
            .copied()
            .filter_map(|entity| {
                if entity == source || self.controller_of(entity) != controller {
                    return None;
                }
                match self.tag_of(entity, "ZONE")? {
                    "HAND" => Some((entity, true)),
                    "DECK" => Some((entity, false)),
                    _ => None,
                }
            })
            .collect();
        if let Some(power) = self.play_stack.last_mut() {
            power.card_mut().rafaam_replacements = Some(affected.clone());
        }
        for (entity, in_hand) in affected {
            if in_hand {
                self.conceal_rafaam_hand(entity, controller, cause);
            } else {
                self.note_deck_transform_target(entity, source);
            }
        }
    }

    /// 微缩与扩大在直接手牌打出期间生成带独立标记的衍生实体。
    pub(super) fn sized_copy_at_birth(&self, result: i64, play: &PlayFrame) -> Option<bool> {
        let source = play.entity_id;
        if source <= 0
            || source == result
            || play.block_type != BlockType::Play
            || !play.root_hand_play
            || play.actor_controller <= 0
            || self.tag_of(result, "ZONE") != Some("HAND")
        {
            return None;
        }
        let gigantic = match (
            self.tag_int(result, "CREATED_BY_MINIATURIZE"),
            self.tag_int(result, "CREATED_BY_GIGANTIFY"),
        ) {
            (mini, 0) if mini == source => false,
            (0, large) if large == source => true,
            _ => return None,
        };
        if self.controller_of(source) != play.actor_controller
            || self.controller_of(result) != play.actor_controller
            || self.tag_of(source, "ZONE") != Some("PLAY")
            || self.synthesized_snapshot_active
            || self.is_bg()
            || self.in_game_reset()
            || ["CREATOR", "DISPLAYED_CREATOR"].iter().any(|tag| {
                let creator = self.tag_int(result, tag);
                creator != 0 && creator != source
            })
        {
            return None;
        }
        let state = self.entities.get(&result)?;
        if state.origin.definition != crate::events::OriginDefinition::LiveCreationObserved
            || state.origin.identity_changed
        {
            return None;
        }
        Some(gigantic)
    }

    /// 黑暗幻象保留在手中的本体会在同一次打出的发现 `POWER` 之前先进入手牌。
    pub(super) fn retained_vision_at_birth(&self, result: i64, play: &PlayFrame) -> bool {
        let source = play.entity_id;
        let displayed_creator = self.tag_int(result, "DISPLAYED_CREATOR");
        play.block_type == BlockType::Play
            && play.root_hand_play
            && !play.card().visions_discover_started
            && source != result
            && self.card_id_str(source) == crate::card_id::VISIONS_OF_DARKNESS
            && self.tag_of(source, "ZONE") == Some("PLAY")
            && self.tag_of(result, "ZONE") == Some("HAND")
            && self.controller_of(source) == play.actor_controller
            && self.controller_of(result) == play.actor_controller
            && self.tag_int(result, "CREATOR") == source
            && (displayed_creator == 0 || displayed_creator == source)
            && matches!(
                self.card_id_str(result),
                "" | crate::card_id::VISIONS_OF_DARKNESS
            )
            && self
                .tag_of(result, "CARDTYPE")
                .is_none_or(|kind| matches!(kind, "INVALID" | "SPELL"))
            && !self.synthesized_snapshot_active
            && self.entities.get(&result).is_some_and(|entity| {
                entity.origin.definition == crate::events::OriginDefinition::LiveCreationObserved
                    && !entity.origin.identity_changed
            })
    }

    fn is_gibberer_hero_attack(&self, attack: &PlayFrame) -> bool {
        attack.block_type == BlockType::Attack
            && attack.actor_controller > 0
            && self.card_id_str(attack.entity_id) == crate::card_id::FERAL_GIBBERER
            && !self.is_bg()
            && !self.in_game_reset()
            && attack.target_entity_id.is_some_and(|target| {
                self.tag_of(target, "CARDTYPE") == Some("HERO")
                    && self.is_constructed_current_hero(target)
            })
    }

    pub(super) fn sabretooth_trigger_target(
        &self,
        line: &str,
        block: &BlockType,
        source: Option<i64>,
    ) -> Option<i64> {
        if *block != BlockType::Trigger
            || self.card_id_str(source?) != crate::card_id::PRIMAL_SABRETOOTH
        {
            return None;
        }
        Self::explicit_block_target(line)
    }

    /// 仅在当前活动 `ATTACK` 的防御方读到正数 `DAMAGE` 元数据包时调用。
    pub(super) fn note_sabretooth_combat_damage(
        &mut self,
        attacker: i64,
        defender: i64,
        amount: i64,
    ) {
        if self.card_id_str(attacker) != crate::card_id::PRIMAL_SABRETOOTH
            || self.tag_of(attacker, "ZONE") != Some("PLAY")
            || self.tag_of(defender, "ZONE") != Some("PLAY")
        {
            return;
        }
        if let Some(attack) = self.play_stack.last_mut() {
            attack.card_mut().sabretooth_damage = Some(SabretoothDamage {
                defender,
                amount,
                attacker_recorded: false,
                damaged_by_attacker: false,
                lethal_card: None,
            });
        }
    }

    pub(super) fn note_sabretooth_damage_tag(
        &mut self,
        id: i64,
        tag: &str,
        value: &str,
        old: Option<&str>,
    ) {
        let face = self.card_id_str(id).to_owned();
        let health = self.tag_int(id, "HEALTH");
        let reported = strict_int(value);
        let Some(attack) = self.play_stack.iter_mut().rfind(|frame| {
            frame.block_type == BlockType::Attack && frame.target_entity_id == Some(id)
        }) else {
            return;
        };
        let attacker = attack.entity_id;
        let Some(damage) = attack
            .card_opt_mut()
            .and_then(|card| card.sabretooth_damage.as_mut())
        else {
            return;
        };
        if matches!(tag, "TO_BE_DESTROYED" | "42") {
            if reported == Some(1)
                && (damage.attacker_recorded || damage.damaged_by_attacker)
                && !face.is_empty()
            {
                damage.lethal_card = Some(Box::from(face.as_str()));
            }
            return;
        }
        if tag == "LAST_AFFECTED_BY" {
            damage.attacker_recorded = reported == Some(attacker) && damage.amount > 0;
            return;
        }
        let before = strict_int(old.unwrap_or("0"));
        let hit_by_attacker = damage.attacker_recorded
            && reported.zip(before).is_some_and(|(after, before)| {
                before >= 0 && after > before && after.checked_sub(before) == Some(damage.amount)
            });
        let lethal_card = hit_by_attacker
            .then(|| {
                let (after, before) = reported.zip(before)?;
                (health > 0 && before < health && after >= health && !face.is_empty())
                    .then(|| Box::from(face.as_str()))
            })
            .flatten();
        damage.damaged_by_attacker |= hit_by_attacker;
        damage.amount = 0;
        if lethal_card.is_some() {
            damage.lethal_card = lethal_card;
        }
    }

    fn sabretooth_victim(attack: &PlayFrame) -> Option<(i64, &str)> {
        let damage = attack.card().sabretooth_damage.as_ref()?;
        (attack.block_type == BlockType::Attack && attack.target_entity_id == Some(damage.defender))
            .then_some((damage.defender, damage.lethal_card.as_deref()?))
    }

    pub(super) fn note_completed_attack_copy(&mut self, frame: &PlayFrame) {
        if frame.block_type == BlockType::Deaths
            || (frame.block_type == BlockType::Trigger
                && self.tag_of(frame.entity_id, "ZONE") == Some("COSMETIC"))
        {
            return;
        }
        let defeated = Self::sabretooth_victim(frame);
        self.completed_attack_copy = (defeated.is_some() || self.is_gibberer_hero_attack(frame))
            .then(|| CompletedAttackCopy {
                source: frame.entity_id,
                controller: frame.actor_controller,
                turn: self.last_turn,
                defeated: defeated.map(|(entity, face)| (entity, Box::from(face))),
            });
    }

    fn attack_copy_target(&self, trigger: &PlayFrame) -> Option<AttackCopyFace<'_>> {
        match self.play_stack.as_slice() {
            [_] => self
                .completed_attack_copy
                .as_ref()
                .filter(|attack| {
                    attack.source == trigger.entity_id
                        && attack.controller == trigger.actor_controller
                        && attack.turn == self.last_turn
                })
                .map(|attack| match &attack.defeated {
                    Some((entity, card)) => AttackCopyFace::Defender {
                        entity: *entity,
                        card,
                    },
                    None => AttackCopyFace::Attacker,
                }),
            [.., attack, _]
                if attack.entity_id == trigger.entity_id
                    && attack.actor_controller == trigger.actor_controller =>
            {
                Self::sabretooth_victim(attack)
                    .map(|(entity, card)| AttackCopyFace::Defender { entity, card })
                    .or_else(|| {
                        self.is_gibberer_hero_attack(attack)
                            .then_some(AttackCopyFace::Attacker)
                    })
            }
            _ => None,
        }
    }

    pub(super) fn attack_copy_at_birth(
        &self,
        result: i64,
        trigger: &PlayFrame,
    ) -> Option<AttackCopyFace<'_>> {
        use crate::card_id::{FERAL_GIBBERER, PRIMAL_SABRETOOTH};
        let source = trigger.entity_id;
        let controller = trigger.actor_controller;
        let source_face = self.card_id_str(source);
        if trigger.block_type != BlockType::Trigger
            || !matches!(source_face, FERAL_GIBBERER | PRIMAL_SABRETOOTH)
            || source == result
            || controller <= 0
            || self.controller_of(source) != controller
            || self.controller_of(result) != controller
            || self.tag_of(source, "ZONE") != Some("PLAY")
            || self.tag_of(result, "ZONE") != Some("HAND")
            || self
                .tag_of(result, "CARDTYPE")
                .is_some_and(|kind| !matches!(kind, "INVALID" | "MINION"))
            || self.is_bg()
            || self.in_game_reset()
            || self.synthesized_snapshot_active
        {
            return None;
        }
        let creator = self.tag_int(result, "CREATOR");
        let displayed = self.tag_int(result, "DISPLAYED_CREATOR");
        if (creator != 0 && creator != source) || (displayed != 0 && displayed != source) {
            return None;
        }
        // 独立的 `DISPLAYED_CREATOR` 标签行可能晚于实体定义到达；追踪器仍须凭该关系才能确认隐藏牌身份。
        let copy = self.attack_copy_target(trigger)?;
        let face = match (source_face, &copy) {
            (FERAL_GIBBERER, AttackCopyFace::Attacker) => FERAL_GIBBERER,
            (PRIMAL_SABRETOOTH, AttackCopyFace::Defender { entity, card }) => {
                let defender = *entity;
                let still_lethal = match self.tag_of(defender, "ZONE") {
                    Some("PLAY") => {
                        let health = self.tag_int(defender, "HEALTH");
                        health > 0 && self.tag_int(defender, "DAMAGE") >= health
                    }
                    Some("GRAVEYARD") => true,
                    _ => false,
                };
                if !still_lethal
                    || trigger
                        .target_entity_id
                        .is_some_and(|target| target != defender)
                    || self.card_id_str(defender) != *card
                {
                    return None;
                }
                card
            }
            _ => return None,
        };
        self.entities
            .get(&result)
            .is_some_and(|entity| {
                entity.origin.definition == crate::events::OriginDefinition::LiveCreationObserved
                    && !entity.origin.identity_changed
                    && (entity.card_id.is_empty() || entity.card_id == face)
            })
            .then_some(copy)
    }

    /// Bind effects that require more than the creator's printed card ID.
    pub(super) fn public_hand_effect_at_birth(
        &self,
        result: i64,
        source: i64,
        controller: i64,
        effect: &PlayFrame,
    ) -> Option<crate::card_id::PublicHandEffect> {
        use crate::card_id::{
            fixed_location_hand_card, fixed_play_hand_card, fixed_trigger_hand_card,
            PublicHandEffect, BREAKOUT_ARCHITECT, ENTOMOLOGIST_TORU, FERAL_GIBBERER, FLAMESPITTER,
            MERITHRA_OF_THE_DREAM, RECKLESS_DETECTIVE, SUNDANCER, SWAMPQUEEN_HAGATHA, TINKER,
        };

        if effect.entity_id != source
            || effect.actor_controller != controller
            || self.controller_of(result) != controller
            || self.in_game_reset()
        {
            return None;
        }
        let card = self.card_id_str(source);
        if card == crate::card_id::MUROZOND
            && effect.block_type == BlockType::Power
            && self.entities.get(&result).is_some_and(|entity| {
                entity.origin.definition == crate::events::OriginDefinition::LiveCreationObserved
                    && !entity.origin.identity_changed
            })
        {
            return Some(PublicHandEffect::FabledBundle(NonZeroI64::new(effect.seq)));
        }
        if card == crate::card_id::SUNDANCER
            && effect.block_type == BlockType::Trigger
            && controller == self.current_player_id
            && self.tag_of(self.game_entity_id, "STEP") == Some("MAIN_END")
            && self.tag_of(source, "ZONE") == Some("PLAY")
            && [
                "CRAFTABLE_FIRST_HALF_DBID",
                "CRAFTABLE_SECOND_HALF_DBID",
                "ASSEMBLED_MINION",
            ]
            .iter()
            .all(|tag| self.tag_of(source, tag).is_none_or(|value| value == "0"))
            && self
                .tag_of(result, "CARDTYPE")
                .is_none_or(|kind| matches!(kind, "INVALID" | "SPELL"))
            && self.entities.get(&result).is_some_and(|entity| {
                entity.origin.definition == crate::events::OriginDefinition::LiveCreationObserved
                    && !entity.origin.identity_changed
            })
        {
            return Some(PublicHandEffect::Fixed);
        }
        if self.reckless_detective_clothes_birth(result, source, effect) {
            return Some(PublicHandEffect::Fixed);
        }
        let base_card = crate::card_id::strip_set_prefix(card);
        if fixed_trigger_hand_card(base_card).is_some()
            && !matches!(base_card, SUNDANCER | RECKLESS_DETECTIVE | FERAL_GIBBERER)
            && effect.block_type == BlockType::Trigger
            && self.entities.get(&result).is_some_and(|entity| {
                entity.origin.definition == crate::events::OriginDefinition::LiveCreationObserved
                    && !entity.origin.identity_changed
            })
        {
            return Some(PublicHandEffect::Fixed);
        }
        if fixed_location_hand_card(base_card).is_some()
            && effect.block_type == BlockType::Power
            && self.tag_of(source, "CARDTYPE") == Some("LOCATION")
            && self.entities.get(&result).is_some_and(|entity| {
                entity.origin.definition == crate::events::OriginDefinition::LiveCreationObserved
                    && !entity.origin.identity_changed
            })
        {
            return Some(PublicHandEffect::Fixed);
        }
        if fixed_play_hand_card(card).is_some()
            && effect.block_type == BlockType::Power
            && self.source_payment_play(source, controller).is_some()
            && (!matches!(
                crate::card_id::strip_set_prefix(card),
                SWAMPQUEEN_HAGATHA | ENTOMOLOGIST_TORU
            ) || self
                .tag_of(result, "CARDTYPE")
                .is_none_or(|kind| matches!(kind, "INVALID" | "MINION")))
            && self.entities.get(&result).is_some_and(|entity| {
                entity.origin.definition == crate::events::OriginDefinition::LiveCreationObserved
                    && !entity.origin.identity_changed
            })
        {
            return Some(PublicHandEffect::Fixed);
        }
        let product = match (
            crate::card_id::strip_set_prefix(card),
            self.tag_of(result, "CARDTYPE"),
        ) {
            (crate::card_id::FRANTIC_FORGER, None | Some("INVALID" | "SPELL")) => {
                let play = self.source_payment_play(source, controller)?;
                let remaining_mana = self.mana_after_source_payment(play)?;
                Some(PublicHandEffect::FranticForgerSpell { remaining_mana })
            }
            ("ETC_206", None | Some("INVALID" | "SPELL")) => {
                Some(PublicHandEffect::FixedDiscount(1))
            }
            ("GDB_123", Some("MINION")) => Some(PublicHandEffect::FixedDiscount(2)),
            ("GDB_123", Some("SPELL")) => Some(PublicHandEffect::RepeatableSpell),
            (crate::card_id::JADE_GUARDIANS, None | Some("INVALID" | "MINION")) => {
                let pending = self
                    .pending_play_zones
                    .iter()
                    .filter(|play| {
                        let payment = &play.observed.block_ctx;
                        play.from_controller == Some(controller)
                            && play.from != "PLAY"
                            && payment.first_play_zone_seq.is_some()
                            && payment.play_payment_order.is_some()
                            && payment.play_payment == Some(2)
                            && !payment.play_payer_cancelled
                            && self.tag_of(play.entity_id, "CARDTYPE") != Some("HERO_POWER")
                    })
                    .count();
                Some(PublicHandEffect::JadeGuardians {
                    unpublished_payments: pending.min(8) as u8,
                })
            }
            _ => None,
        };
        if let Some(product) = product.filter(|product| {
            effect.block_type == BlockType::Power
                && (matches!(product, PublicHandEffect::JadeGuardians { .. })
                    || self.source_payment_play(source, controller).is_some())
                && self.entities.get(&result).is_some_and(|entity| {
                    entity.origin.definition
                        == crate::events::OriginDefinition::LiveCreationObserved
                        && !entity.origin.identity_changed
                })
        }) {
            return Some(product);
        }
        if card == MERITHRA_OF_THE_DREAM
            && effect.block_type == BlockType::Power
            // An explicit zero is required. Missing or invalid counters cannot confirm readiness.
            && self.tag_of(source, "TAG_SCRIPT_DATA_NUM_1").and_then(strict_int) == Some(0)
            && self.play_stack.iter().rfind(|block| block.block_type == BlockType::Play)
                .is_some_and(|block| block.entity_id == source && block.actor_controller == controller)
            && self.sub_spells.last().is_some_and(|frame| {
                frame.depth == self.play_stack.len()
                    && frame.prefab == MERITHRA_SPAWN_TO_HAND
                    && frame.source_entity_id == source
            })
        {
            return Some(PublicHandEffect::MerithraDiscount);
        }
        if card == BREAKOUT_ARCHITECT
            && effect.block_type == BlockType::Power
            && self.tag_int(source, "ASSEMBLED_MINION") == 0
            && self
                .play_stack
                .iter()
                .rfind(|block| block.block_type == BlockType::Play)
                .is_some_and(|block| {
                    block.entity_id == source && block.actor_controller == controller
                })
        {
            return Some(PublicHandEffect::BreakoutSpell);
        }
        // Tinker's two products use different public signals within the same POWER block.
        let tinker = card == TINKER && effect.block_type == BlockType::Power;
        if self.is_assembled_hand_entry(result, source, controller, effect) {
            return Some(PublicHandEffect::Assembly {
                selected_half: None,
            });
        }
        let animation = self.sub_spells.last().filter(|frame| {
            frame.depth == self.play_stack.len() && frame.prefab == MECH_SPAWN_TO_HAND
        })?;
        let actor = animation.source_entity_id;
        let flamespitter =
            card == FLAMESPITTER && effect.block_type == BlockType::Trigger && actor == source;
        let hero = tinker
            && self.controller_of(actor) == controller
            && self.tag_of(actor, "ZONE") == Some("PLAY")
            && self.tag_of(actor, "CARDTYPE") == Some("HERO");
        (flamespitter || hero).then_some(PublicHandEffect::Overdrive)
    }

    fn reckless_detective_clothes_birth(
        &self,
        result: i64,
        source: i64,
        effect: &PlayFrame,
    ) -> bool {
        self.card_id_str(source) == crate::card_id::RECKLESS_DETECTIVE
            && effect.block_type == BlockType::Trigger
            && self.tag_of(source, "ZONE") == Some("GRAVEYARD")
            && self.tag_of(source, "DEATHRATTLE") == Some("1")
            && self.tag_int(result, "CREATOR") == source
            && self.tag_int(result, "CREATOR_DBID") == crate::card_id::RECKLESS_DETECTIVE_DBF
            && self.tag_int(result, "DISPLAYED_CREATOR") == source
            && self
                .tag_of(result, "CARDTYPE")
                .is_none_or(|kind| matches!(kind, "INVALID" | "SPELL"))
            && self.entities.get(&result).is_some_and(|entity| {
                entity.origin.definition == crate::events::OriginDefinition::LiveCreationObserved
                    && !entity.origin.identity_changed
            })
    }

    pub(super) fn attack_pool_pick_at_birth(
        &self,
        id: i64,
        raw_creator: i64,
        effect: Option<&PlayFrame>,
    ) -> Option<crate::events::AttackPoolPick> {
        let shown = self.tag_int(id, "DISPLAYED_CREATOR");
        let exact_creator = if shown > 0 { shown } else { raw_creator };
        let alakir = self
            .sub_spells
            .last()
            .filter(|frame| {
                frame.prefab == ALAKIR_SPAWN_TO_HAND
                    && frame.depth == self.play_stack.len()
                    && effect.is_some_and(|block| {
                        block.block_type == BlockType::Power
                            && block.entity_id == frame.source_entity_id
                    })
                    && !self.in_game_reset()
            })
            .map(|frame| frame.source_entity_id);
        let source = if exact_creator > 0 {
            exact_creator
        } else {
            alakir?
        };
        let controller = self.controller_of(source);
        if source <= 0 || source == id || controller <= 0 || controller != self.controller_of(id) {
            return None;
        }
        let creator = if alakir == Some(source) {
            let source_id = self.card_id_str(source);
            let alakir_id = crate::card_id::ALAKIR_LORD_OF_STORMS;
            if !source_id.is_empty() && crate::card_id::strip_set_prefix(source_id) != alakir_id {
                return None;
            }
            alakir_id
        } else {
            if self.tag_of(source, "ZONE") != Some("PLAY") {
                return None;
            }
            crate::card_id::attack_pool_creator(self.card_id_str(source))?
        };
        Some(crate::events::AttackPoolPick {
            creator,
            source_entity: source,
            attack: self
                .tag_of(source, "ATK")
                .and_then(strict_int)
                .filter(|atk| *atk >= 0),
            needs_displayed_creator: exact_creator <= 0,
        })
    }

    pub(super) fn hand_recovery_at_entry(
        &self,
        id: i64,
        effect: &PlayFrame,
    ) -> Option<crate::events::HandRecovery> {
        use crate::card_id::{GODFREY_ATLAS, IRIDA_VOID};
        use crate::events::HandRecovery;

        if self.is_bg()
            || self.tag_of(id, "ZONE") != Some("HAND")
            || effect.block_type != BlockType::Trigger
            || effect.actor_controller <= 0
            || self.controller_of(id) != effect.actor_controller
            || self.in_game_reset()
        {
            return None;
        }
        let frame = self
            .sub_spells
            .last()
            .filter(|frame| frame.depth == self.play_stack.len())?;
        match (self.card_id_str(effect.entity_id), frame.prefab.as_str()) {
            (GODFREY_ATLAS, GODFREY_RETURN)
                if frame.source_entity_id == id && frame.targets.as_slice() == [id] =>
            {
                // 对齐 Firestone `godfreythe-betrayer.ts` (`guessCardId: () => null // Force to null to avoid info leaks`)：
                // 敌方高弗雷回收手牌绝不反查墓地/历史贴片暴露精确卡面，只保留燃烧池与 -1 费用标注。
                let mirrored_id = if self.local_player_id > 0
                    && effect.actor_controller != self.local_player_id
                {
                    None
                } else {
                    self.godfrey_linked_cards(effect.entity_id, effect.actor_controller, "HAND")
                        .get(&id)
                        .and_then(|card| card.map(str::to_owned))
                };
                Some(HandRecovery::Godfrey { mirrored_id })
            }
            (IRIDA_VOID, IRIDA_RETURN) => Some(HandRecovery::Irida),
            _ => None,
        }
    }

    /// Count tags inside an Atlas trigger precede the public copy. Publish the
    /// completed block so both observations can reach the tracker together.
    pub(super) fn note_godfrey_queue_count(&mut self, atlas: i64) {
        if self.is_bg()
            || self.card_id_str(atlas) != crate::card_id::GODFREY_ATLAS
            || self.is_entity_definition(atlas)
        {
            return;
        }
        if let Some(frame) = self
            .play_stack
            .last_mut()
            .filter(|frame| frame.block_type == BlockType::Trigger && frame.entity_id == atlas)
        {
            frame.card_mut().godfrey_queue_dirty = true;
        } else {
            self.emit_godfrey_queue(atlas);
        }
    }

    pub(super) fn emit_godfrey_queue(&mut self, atlas: i64) {
        if self.is_bg()
            || self.card_id_str(atlas) != crate::card_id::GODFREY_ATLAS
            || self.tag_of(atlas, "ZONE") != Some("PLAY")
            || self.in_game_reset()
        {
            return;
        }
        let controller = self.controller_of(atlas);
        let Some(count) = self
            .tag_by_alias(atlas, &["TAG_SCRIPT_DATA_NUM_2", "3"])
            .and_then(strict_int)
            .filter(|count| controller > 0 && *count >= 0)
        else {
            return;
        };
        let known_cards = if count > 0 {
            self.godfrey_linked_cards(atlas, controller, "SETASIDE")
                .into_iter()
                .filter_map(|(id, card)| card.map(|card| (id, card.to_owned())))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        self.emit(PowerEvent::GodfreyQueue {
            atlas_entity_id: atlas,
            controller,
            count,
            known_cards,
        });
    }

    pub(super) fn godfrey_linked_cards(
        &self,
        atlas: i64,
        controller: i64,
        token_zone: &str,
    ) -> IndexMap<i64, Option<&str>> {
        let mut cards = IndexMap::new();
        for (&id, entity) in &self.entities {
            if self.tag_int(id, "CREATOR") != atlas || self.controller_of(id) != controller {
                continue;
            }
            let copied = self.tag_int(id, "COPIED_FROM_ENTITY_ID");
            if copied <= 0 || copied == id {
                continue;
            }
            let (token, card) = if self.tag_of(id, "ZONE") == Some("SETASIDE")
                && self.tag_of(copied, "ZONE") == Some(token_zone)
                && self.controller_of(copied) == controller
                && self.tag_by_alias(id, &["REVEALED", "410"]) == Some("1")
            {
                // Public history tile pointing at the real pending token.
                (copied, entity.card_id.as_str())
            } else if token_zone == "SETASIDE"
                && self.tag_of(id, "ZONE") == Some("SETASIDE")
                && self.tag_of(copied, "ZONE") == Some("GRAVEYARD")
            {
                // The pending token itself can explicitly copy the burned original.
                let original = self.card_id_str(copied);
                if !entity.card_id.is_empty() && !original.is_empty() && entity.card_id != original
                {
                    continue;
                }
                let card = if original.is_empty() {
                    entity.card_id.as_str()
                } else {
                    original
                };
                (id, card)
            } else {
                continue;
            };
            if !card.is_empty() {
                let known = cards.entry(token).or_insert(Some(card));
                if *known != Some(card) {
                    *known = None;
                }
            }
        }
        cards
    }

    /// The original may only be revealed after the Atlas's copy trigger ends.
    pub(super) fn refresh_godfrey_queue_for_burn(&mut self, original: i64) {
        if self.is_bg() {
            return;
        }
        let atlases = self
            .entities
            .keys()
            .filter_map(|&id| {
                if self.tag_of(id, "ZONE") != Some("SETASIDE")
                    || self.tag_int(id, "COPIED_FROM_ENTITY_ID") != original
                {
                    return None;
                }
                let creator = self.tag_int(id, "CREATOR");
                (self.card_id_str(creator) == crate::card_id::GODFREY_ATLAS).then_some(creator)
            })
            .collect::<IndexSet<_>>();
        for atlas in atlases {
            self.emit_godfrey_queue(atlas);
        }
    }

    pub(super) fn moon_blessing_pick(
        &self,
        effect: &PlayFrame,
        source: i64,
        controller: i64,
    ) -> Option<crate::events::MoonBlessingPick> {
        if effect.block_type != BlockType::Power
            || effect.entity_id != source
            || effect.actor_controller != controller
            || self.card_id_str(source) != crate::card_id::MOON_BLESSING
            || self.in_game_reset()
        {
            return None;
        }
        let play = self.source_payment_play(source, controller)?;
        Some(crate::events::MoonBlessingPick {
            source_entity: source,
            remaining_mana: self.mana_after_source_payment(play),
        })
    }

    pub(super) fn observe_tome_translation(
        &mut self,
        source: i64,
        new_card: &str,
        changes_identity: bool,
    ) {
        use crate::card_id::{is_tome_translation, TOME_TRANSLATOR};

        if !changes_identity
            || self.card_id_str(source) != TOME_TRANSLATOR
            || !is_tome_translation(new_card)
            || self.synthesized_snapshot_active
            || self.tag_of(source, "ZONE") != Some("PLAY")
        {
            return;
        }
        let [play, power] = self.play_stack.as_slice() else {
            return;
        };
        let controller = self.controller_of(source);
        if !play.root_hand_play
            || play.entity_id != source
            || play.actor_controller != controller
            || power.block_type != BlockType::Power
            || power.entity_id != source
            || power.actor_controller != controller
            || play.counted_play_countered
            || self.tag_int(source, "COUNTER") != 0
        {
            return;
        }
        if let Some(play_seq) = NonZeroI64::new(play.seq) {
            self.emit(PowerEvent::TomeTranslatorDecoded {
                source,
                controller,
                play_seq,
                card_id: new_card.to_owned(),
            });
        }
    }

    pub(super) fn source_payment_play(&self, source: i64, controller: i64) -> Option<&PlayFrame> {
        let play = self
            .play_stack
            .iter()
            .rfind(|block| block.block_type == BlockType::Play)?;
        (play.entity_id == source && play.actor_controller == controller && !play.payment_cancelled)
            .then_some(play)
    }

    pub(super) fn mana_after_source_payment(&self, play: &PlayFrame) -> Option<i64> {
        let player = self.players.get(&play.actor_controller)?.entity_id;
        if !play
            .payment
            .is_some_and(|(_, payer, amount)| payer == player && amount > 0)
            && self.tag_of(play.entity_id, "COST").and_then(strict_int) != Some(0)
        {
            return None;
        }
        self.observed_remaining_mana(play.actor_controller)
    }

    pub(super) fn observed_remaining_mana(&self, player_id: i64) -> Option<i64> {
        let player = self.players.get(&player_id)?.entity_id;
        let fresh = !self.synthesized_start && !self.resumed_from_snapshot;
        let resource = |tag, zero_at_start| match self.tag_of(player, tag) {
            Some(raw) => strict_int(raw).filter(|value| *value >= 0),
            None if fresh && zero_at_start => Some(0),
            None => None,
        };
        resource("RESOURCES", false)?
            .checked_add(resource("TEMP_RESOURCES", true)?)?
            .checked_sub(resource("RESOURCES_USED", true)?)
            .filter(|remaining| *remaining >= 0)
    }

    pub(super) fn observe_play_target(&self, id: i64) -> crate::events::PlayTarget {
        use crate::events::PlayTarget;
        if id == 0 {
            return PlayTarget::NoTarget;
        }
        match self.tag_of(id, "CARDTYPE") {
            Some(card_type @ ("HERO" | "MINION")) if self.controller_of(id) > 0 => {
                PlayTarget::Character {
                    controller: self.controller_of(id),
                    minion: card_type == "MINION",
                }
            }
            Some(
                "SPELL" | "WEAPON" | "LOCATION" | "HERO_POWER" | "ENCHANTMENT" | "GAME" | "PLAYER",
            ) => PlayTarget::NonCharacter {
                controller: self.controller_of(id),
            },
            _ => PlayTarget::Unknown,
        }
    }

    pub(super) fn note_play_target(&mut self, source: i64, value: &str) {
        let target = strict_int(value).filter(|id| *id >= 0);
        let observed = target
            .map(|id| self.observe_play_target(id))
            .unwrap_or_default();
        let Some(frame) = self
            .play_stack
            .iter_mut()
            .rfind(|b| b.block_type == BlockType::Play && b.entity_id == source)
        else {
            return;
        };
        // B001 keep_fill：只认 PLAY 首次正目标，之后的 CARD_TARGET 改写与清零一律忽略，
        // 这一点与 Firestone 19.3.2 一致。块头 `Target=0` 或缺省时允许第一次正 CARD_TARGET
        // 补全，是本仓库保留的口径（Firestone 只读 `parentAction.Target`）。
        // 块头 `Target=0` 且尚未补到正目标时，畸形值会把本次目标定为未知并停止补全。
        // 块头缺省时，畸形值与已有 `None` 同值早退，之后的正目标仍可补全。
        if frame.play_target_conflicted || frame.target_entity_id == target {
            return;
        }
        if frame.target_entity_id.is_some_and(|id| id > 0) {
            return;
        }
        if target.is_none() {
            frame
                .obs
                .play_target
                .set(crate::events::PlayTarget::Unknown);
            frame.play_target_conflicted = true;
            return;
        }
        if target.is_some_and(|id| id > 0) {
            frame.target_entity_id = target;
            frame.obs.play_target.set(observed);
        }
    }

    /// 实体若是某个进行中 PLAY 块的发起者，返回该块开始时的控制者（最内层那个；0 视为未知）。
    pub(super) fn play_actor_controller(&self, id: i64) -> Option<i64> {
        self.play_stack
            .iter()
            .rev()
            .find(|b| b.block_type == BlockType::Play && b.entity_id == id)
            .map(|b| b.actor_controller)
            .filter(|c| *c != 0)
    }

    /// PLAY 块结束：被压住的手牌换控若到块尾都没有移区，按原样补发。
    pub(super) fn release_suppressed_play_ctrl(&mut self) {
        let Some(actor) = self.play_stack.last().map(|b| b.entity_id) else {
            return;
        };
        let Some(c) = self.suppressed_play_ctrl.shift_remove(&actor) else {
            return;
        };
        if !self.entities.contains_key(&actor) {
            return;
        }
        let ev = PowerEvent::ControlChange {
            entity_id: actor,
            card_id: self.public_control_change_card_id(actor, c.to, false),
            from_controller: c.from,
            to_controller: c.to,
            zone: self.tag_str(actor, "ZONE"),
        };
        self.emit(ev);
        self.emit_counts();
    }

    /// `BLOCK_END`：构筑只发出属于当前结束块的区移动。没有挂起移动的嵌套 PLAY
    /// （或已因再次移区提前发出的内层）不能消费外层尚待奥秘结算的移动。
    /// 战棋保持按栈弹出最近一条：真实战棋日志会漏掉外层 PLAY 的 `BLOCK_END`（139963）。
    pub(super) fn flush_pending_play_zone(&mut self) {
        let at = if self.is_bg() {
            self.pending_play_zones.len().checked_sub(1)
        } else {
            let Some(seq) = self.play_stack.last().map(|b| b.seq) else {
                return;
            };
            self.pending_play_zones
                .iter()
                .position(|p| p.block_seq == seq)
        };
        if let Some(at) = at {
            let pending = self.pending_play_zones.remove(at);
            self.emit_pending_play_zone(Some(pending));
        }
    }

    /// 同一实体再次移区前先把它自己的挂起发掉，不动栈里别人的。
    pub(super) fn flush_pending_play_zone_for(&mut self, entity_id: i64) {
        let Some(at) = self
            .pending_play_zones
            .iter()
            .position(|item| item.entity_id == entity_id)
        else {
            return;
        };
        let pending = self.pending_play_zones.remove(at);
        self.emit_pending_play_zone(Some(pending));
    }

    pub(super) fn emit_pending_play_zone(&mut self, pending: Option<PendingPlayZone>) {
        let Some(pending) = pending else { return };
        if !self.entities.contains_key(&pending.entity_id) {
            return;
        }
        self.emit_secret_triggered_in_play = pending.secret_triggered_in_play;
        if let Some(cost) = pending.cost {
            self.emit_entity_tag(pending.entity_id, "COST", &cost.to_string());
        }
        self.emit_observed = Some(pending.observed);
        self.emit_zone_change(
            pending.entity_id,
            &pending.from,
            &pending.to,
            pending.from_controller,
            ZoneEmitFlags {
                identity_changed: false,
                synthesized_snapshot: false,
                revealed_by_block: pending.reveal,
            },
        );
        if pending.reveal {
            self.emit_reveal(
                pending.entity_id,
                &pending.to,
                false,
                crate::events::LiveDeckReveal::None,
            );
        }
        if pending.to == "PLAY" {
            self.emit_cached_constructed_play_combat(pending.entity_id, &[]);
        }
        if pending.to == "HAND" {
            self.emit_cached_hand_state(pending.entity_id, false);
        }
    }

    /// 顶层触发只发一次；公开身份迟到时等待，块尾仍未知则保留空身份计数。
    pub(super) fn emit_secret_trigger(&mut self, ending: bool) {
        let Some(root_block_seq) = self.play_stack.first().map(|b| b.seq) else {
            return;
        };
        let Some(frame) = self.play_stack.last_mut() else {
            return;
        };
        let Some(card_id) = frame.secret_trigger.as_ref() else {
            return;
        };
        if card_id.is_empty() && !ending {
            return;
        }
        let event = PowerEvent::SecretTriggered {
            entity_id: frame.entity_id,
            card_id: frame.secret_trigger.take().unwrap_or_default(),
            controller: frame.actor_controller,
            block_seq: frame.seq,
            root_block_seq,
        };
        self.emit(event);
    }
}
