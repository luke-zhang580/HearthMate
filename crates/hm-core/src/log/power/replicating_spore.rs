use indexmap::{IndexMap, IndexSet};

use super::{PlayFrame, PowerLogParser};
use crate::card_id::REPLICATING_SPORE;
use crate::events::PowerEvent;

#[derive(Debug, Clone, Default)]
pub(super) struct SporeResolution {
    created: IndexSet<i64>,
    summons: IndexMap<i64, SporeMinion>,
}

#[derive(Debug, Clone)]
struct SporeMinion {
    face: String,
    linked_at_entry: bool,
}

impl PowerLogParser {
    pub(super) fn note_spore_creation(&mut self, entity: i64) {
        if let Some(spore) = self
            .play_stack
            .last_mut()
            .and_then(PlayFrame::card_opt_mut)
            .and_then(|state| state.replicating_spore.as_deref_mut())
        {
            spore.created.insert(entity);
        }
    }

    pub(super) fn note_spore_entry(&mut self, entity: i64, controller: i64, from: &str, to: &str) {
        if to != "PLAY" || !matches!(from, "CREATED" | "SETASIDE") {
            return;
        }
        let Some(frame) = self.play_stack.last() else {
            return;
        };
        let Some(spore) = frame.card().replicating_spore.as_ref() else {
            return;
        };
        let face = self.card_id_str(entity);
        let creator = self.tag_int(entity, "CREATOR");
        let displayed_creator = self.tag_int(entity, "DISPLAYED_CREATOR");
        if frame.actor_controller != controller
            || !spore.created.contains(&entity)
            || face.is_empty()
            || self.tag_of(entity, "CARDTYPE") != Some("MINION")
            || self.tag_int(entity, "HAS_BEEN_REBORN") != 0
            || self
                .entities
                .get(&entity)
                .is_none_or(|state| state.origin.identity_changed)
            || (creator > 0 && creator != frame.entity_id)
            || (displayed_creator > 0 && displayed_creator != frame.entity_id)
        {
            return;
        }
        let summoned = SporeMinion {
            face: face.to_owned(),
            linked_at_entry: creator == frame.entity_id,
        };
        if let Some(spore) = self
            .play_stack
            .last_mut()
            .and_then(PlayFrame::card_opt_mut)
            .and_then(|state| state.replicating_spore.as_deref_mut())
        {
            // Freeze the identity as it entered play, even if a following effect transforms it.
            spore.summons.entry(entity).or_insert(summoned);
        }
    }

    pub(super) fn emit_spore_summons(&mut self, frame: &PlayFrame) {
        let Some(spore) = frame.card().replicating_spore.as_ref() else {
            return;
        };
        let source = frame.entity_id;
        if self.in_game_reset()
            || self.card_id_str(source) != REPLICATING_SPORE
            || self.is_entity_countered(source)
        {
            return;
        }
        let cards: Vec<_> = spore
            .summons
            .iter()
            .filter(|&(entity, summon)| {
                if self
                    .entities
                    .get(entity)
                    .is_some_and(|state| state.origin.identity_changed)
                {
                    return summon.linked_at_entry;
                }
                let displayed = self.tag_int(*entity, "DISPLAYED_CREATOR");
                self.tag_int(*entity, "CREATOR") == source
                    && (displayed == 0 || displayed == source)
            })
            .map(|(_, summon)| summon.face.clone())
            .collect();
        if !cards.is_empty() {
            self.emit(PowerEvent::ReplicatingSporeSummons {
                controller: frame.actor_controller,
                cards,
            });
        }
    }
}
