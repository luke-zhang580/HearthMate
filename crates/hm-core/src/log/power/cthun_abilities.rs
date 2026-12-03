//! Attribute a resolved C'Thun ability to the exact card and play that triggered it.

use std::num::NonZeroI64;

use crate::card_id::{
    ARCANE_SEAL, ARCANE_SEAL_DBF, CTHUN_ABILITIES, DARK_DEACON, DARK_DEACON_DBF,
    GARGANTUAN_SLITHERER, GARGANTUAN_SLITHERER_DBF, REMNANT_OF_THE_EMPIRE,
    REMNANT_OF_THE_EMPIRE_DBF, SPAWN_OF_CTHUN, SPAWN_OF_CTHUN_DBF, WATCH_OVER, WATCH_OVER_DBF,
};
use crate::events::PowerEvent;

use super::{strict_int, BlockType, PlayFrame, PowerLogParser};

impl PowerLogParser {
    /// An ability can write its live player tag directly in the source POWER,
    /// within its choice trigger, or inside a nested executed C'Thun ability token POWER
    /// (including `BE_013t6` Lifesteal sub-spell spawned under `BE_013t3`).
    pub(super) fn note_cthun_ability_tag(&mut self, controller: i64, ability: usize) {
        if controller <= 0
            || self.is_bg()
            || self.in_game_reset()
            || self.synthesized_snapshot_active
        {
            return;
        }
        let Some((index, _)) = self.cthun_source_power_for_stack(controller) else {
            return;
        };
        self.remember_cthun_ability(index, CTHUN_ABILITIES[ability]);
    }

    pub(super) fn finish_cthun_abilities(&mut self, frame: &PlayFrame) {
        if !matches!(
            frame.block_type,
            BlockType::Play | BlockType::Power | BlockType::Trigger
        ) || frame.actor_controller <= 0
            || self.is_bg()
            || self.in_game_reset()
            || self.synthesized_snapshot_active
            || frame.counted_play_countered
            || self.is_entity_countered(frame.entity_id)
        {
            return;
        }

        if frame.block_type == BlockType::Trigger {
            let resolved = &frame.card().cthun_abilities;
            let Some(((source_card, _), block_seq)) = self
                .cthun_trigger_source(frame)
                .zip(NonZeroI64::new(frame.seq))
                .filter(|_| !resolved.is_empty())
            else {
                return;
            };
            self.emit(PowerEvent::CthunAbilitiesTriggered {
                source_card_id: source_card.to_owned(),
                source: frame.entity_id,
                controller: frame.actor_controller,
                block_seq,
                ability_card_ids: resolved.iter().map(|&id| id.to_owned()).collect(),
            });
            return;
        }

        let Some((source_card, _)) = self.cthun_ability_source(frame) else {
            self.note_executed_cthun_token(frame);
            return;
        };
        let state = frame.card();
        let resolved = if state.completed_cthun_abilities.is_empty() {
            state.cthun_abilities.as_slice()
        } else {
            state.completed_cthun_abilities.as_slice()
        };
        let Some(&first) = resolved.first() else {
            return;
        };
        if let Some(index) = (frame.block_type == BlockType::Power)
            .then(|| self.enclosing_cthun_effect(frame.entity_id, frame.actor_controller))
            .flatten()
        {
            // A surrounding PLAY can still report a counter before it closes.
            self.play_stack[index]
                .card_mut()
                .completed_cthun_abilities
                .extend_from_slice(resolved);
            return;
        }
        if let Some(block_seq) = NonZeroI64::new(frame.seq) {
            self.emit(if source_card == ARCANE_SEAL && resolved.len() == 1 {
                PowerEvent::ArcaneSealAbility {
                    source: frame.entity_id,
                    controller: frame.actor_controller,
                    block_seq,
                    ability_card_id: first.to_owned(),
                }
            } else {
                PowerEvent::CthunAbilitiesResolved {
                    source_card_id: source_card.to_owned(),
                    source: frame.entity_id,
                    controller: frame.actor_controller,
                    block_seq,
                    ability_card_ids: resolved.iter().map(|&id| id.to_owned()).collect(),
                }
            });
        }
    }

    fn cthun_token_ability(face: &str) -> Option<&'static str> {
        if let Some(ability) = CTHUN_ABILITIES.into_iter().find(|&ability| ability == face) {
            return Some(ability);
        }
        // `BE_013t6` is the Lifesteal sub-spell of `BE_013t3` (`CREATOR_DBID=132343`).
        (face == "BE_013t6").then_some("BE_013t3")
    }

    /// The executed token can prove the effect even when the used bit was already set.
    fn note_executed_cthun_token(&mut self, frame: &PlayFrame) {
        if frame.block_type != BlockType::Power {
            return;
        }
        let face = self.card_id_str(frame.entity_id);
        let Some(ability) = Self::cthun_token_ability(face) else {
            return;
        };
        let creator = self.tag_creator_int(frame.entity_id);
        let Some((index, creator_dbf)) = self
            .cthun_source_power(creator, frame.actor_controller)
            .or_else(|| {
                let index = self.play_stack.len().checked_sub(1)?;
                let trigger = &self.play_stack[index];
                if trigger.entity_id != creator
                    || trigger.actor_controller != frame.actor_controller
                {
                    return None;
                }
                self.cthun_trigger_source(trigger)
                    .map(|(_, dbf_id)| (index, dbf_id))
            })
        else {
            return;
        };
        if self
            .tag_of(frame.entity_id, "CREATOR_DBID")
            .is_none_or(|dbf| strict_int(dbf).is_some_and(|dbf| dbf == 0 || dbf == creator_dbf))
        {
            self.remember_cthun_ability(index, ability);
        }
    }

    /// Walk past any nested C'Thun ability token POWER frames (e.g. `BE_013t3` -> `BE_013t6`)
    /// linked by `CREATOR` to reach the enclosing source POWER frame for `controller`.
    fn cthun_source_power_for_stack(&self, controller: i64) -> Option<(usize, i64)> {
        let mut cursor = self.play_stack.len();
        let mut expected_entity: Option<i64> = None;
        while cursor > 0 {
            let idx = cursor - 1;
            let frame = &self.play_stack[idx];
            if let Some(want) = expected_entity {
                if frame.entity_id != want {
                    return None;
                }
            }
            if let Some(found) =
                self.cthun_source_power_at(idx, frame.entity_id, controller)
            {
                return Some(found);
            }
            if frame.block_type == BlockType::Power
                && frame.actor_controller == controller
                && Self::cthun_token_ability(self.card_id_str(frame.entity_id)).is_some()
            {
                let creator = self.tag_creator_int(frame.entity_id);
                if creator <= 0 {
                    return None;
                }
                expected_entity = Some(creator);
                cursor = idx;
                continue;
            }
            return None;
        }
        None
    }

    fn cthun_source_power_at(
        &self,
        top_idx: usize,
        source: i64,
        controller: i64,
    ) -> Option<(usize, i64)> {
        let index = self.play_stack[..=top_idx].iter().rposition(|frame| {
            frame.block_type != BlockType::Trigger
                || frame.entity_id != source
                || frame.actor_controller != controller
        })?;
        let frame = &self.play_stack[index];
        if frame.block_type != BlockType::Power
            || frame.entity_id != source
            || frame.actor_controller != controller
        {
            return None;
        }
        let (_, dbf_id) = self.cthun_ability_source(frame)?;
        Some((index, dbf_id))
    }

    /// The choice can run in a TRIGGER owned by the source itself. Every
    /// intervening frame must belong to that same entity and controller.
    fn enclosing_cthun_effect(&self, source: i64, controller: i64) -> Option<usize> {
        let index = self.play_stack.iter().rposition(|frame| {
            frame.block_type != BlockType::Trigger
                || frame.entity_id != source
                || frame.actor_controller != controller
        })?;
        let frame = &self.play_stack[index];
        (matches!(frame.block_type, BlockType::Play | BlockType::Power)
            && frame.entity_id == source
            && frame.actor_controller == controller)
            .then_some(index)
    }

    fn cthun_source_power(&self, source: i64, controller: i64) -> Option<(usize, i64)> {
        let index = self.enclosing_cthun_effect(source, controller)?;
        let frame = &self.play_stack[index];
        if frame.block_type != BlockType::Power {
            return None;
        }
        let (_, dbf_id) = self.cthun_ability_source(frame)?;
        Some((index, dbf_id))
    }

    fn cthun_ability_source(&self, frame: &PlayFrame) -> Option<(&'static str, i64)> {
        if frame.actor_controller <= 0 {
            return None;
        }
        match self.card_id_str(frame.entity_id) {
            ARCANE_SEAL => Some((ARCANE_SEAL, ARCANE_SEAL_DBF)),
            REMNANT_OF_THE_EMPIRE => Some((REMNANT_OF_THE_EMPIRE, REMNANT_OF_THE_EMPIRE_DBF)),
            DARK_DEACON => Some((DARK_DEACON, DARK_DEACON_DBF)),
            SPAWN_OF_CTHUN => Some((SPAWN_OF_CTHUN, SPAWN_OF_CTHUN_DBF)),
            GARGANTUAN_SLITHERER => Some((GARGANTUAN_SLITHERER, GARGANTUAN_SLITHERER_DBF)),
            WATCH_OVER => Some((WATCH_OVER, WATCH_OVER_DBF)),
            _ => None,
        }
    }

    fn cthun_trigger_source(&self, frame: &PlayFrame) -> Option<(&'static str, i64)> {
        if frame.block_type != BlockType::Trigger || frame.actor_controller <= 0 {
            return None;
        }
        crate::card_id::delayed_cthun_source(self.card_id_str(frame.entity_id))
    }

    fn remember_cthun_ability(&mut self, index: usize, ability: &'static str) {
        let abilities = &mut self.play_stack[index].card_mut().cthun_abilities;
        if !abilities.contains(&ability) {
            abilities.push(ability);
        }
    }
}
