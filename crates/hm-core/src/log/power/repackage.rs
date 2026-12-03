use super::{BlockType, PlayFrame, PowerLogParser};
use crate::card_id::{REPACKAGE, REPACKAGED_BOX};
use crate::events::PowerEvent;
use std::num::NonZeroI64;

impl PowerLogParser {
    pub(super) fn note_repackage_entity(&mut self, id: i64) {
        if self.is_bg()
            || !self.play_stack.last().is_some_and(|frame| {
                frame.block_type == BlockType::Power
                    && frame.actor_controller > 0
                    && self.card_id_str(frame.entity_id) == REPACKAGE
            })
        {
            return;
        }
        if let Some(frame) = self.play_stack.last_mut() {
            frame.card_mut().repackage_entities.push(id);
        }
    }

    pub(super) fn emit_repackaged_box(&mut self, frame: &PlayFrame) {
        let candidates = &frame.card().repackage_entities;
        let source = frame.entity_id;
        let caster = frame.actor_controller;
        if candidates.is_empty()
            || self.in_game_reset()
            || self.card_id_str(source) != REPACKAGE
            || self.is_entity_countered(source)
        {
            return;
        }
        let mut boxes = candidates.iter().copied().filter(|&id| {
            let displayed = self.tag_int(id, "DISPLAYED_CREATOR");
            self.card_id_str(id) == REPACKAGED_BOX
                && self.tag_of(id, "ZONE") == Some("DECK")
                && self.tag_int(id, "CREATOR") == source
                && self.controller_of(id) > 0
                && self.controller_of(id) != caster
                && (displayed == 0 || displayed == source)
        });
        let Some(entity) = boxes.next() else { return };
        if boxes.next().is_some() {
            return;
        }
        let controller = self.controller_of(entity);
        // The server creates these in order, including separate entities for duplicate faces.
        let contents = candidates
            .iter()
            .copied()
            .filter_map(|id| {
                if self.controller_of(id) != controller
                    || self.tag_of(id, "ZONE") != Some("SETASIDE")
                    || self.tag_int(id, "CREATOR") != source
                {
                    return None;
                }
                let card_type = self.tag_of(id, "CARDTYPE");
                let original = self.tag_int(id, "COPIED_FROM_ENTITY_ID");
                let face = self.card_id_str(id);
                let original_face = self.card_id_str(original);
                let valid = original > 0
                    && self.tag_of(original, "ZONE") == Some("REMOVEDFROMGAME")
                    && self.tag_of(original, "CARDTYPE") == Some("MINION")
                    && (face.is_empty() || face == original_face);
                if card_type == Some("MINION") {
                    Some((
                        id,
                        if valid {
                            original_face.to_owned()
                        } else {
                            String::new()
                        },
                    ))
                } else if matches!(card_type, None | Some("" | "INVALID")) && valid {
                    // Hidden opponent SETASIDE copies may omit CARDTYPE or emit INVALID;
                    // accept them only when COPIED_FROM_ENTITY_ID proves a REMOVEDFROMGAME minion.
                    Some((id, original_face.to_owned()))
                } else {
                    None
                }
            })
            .collect();
        let play_seq = self
            .nearest_play()
            .filter(|play| play.entity_id == source && play.actor_controller == caster)
            .and_then(|play| NonZeroI64::new(play.seq));
        self.emit(PowerEvent::RepackagedBox {
            source,
            source_controller: caster,
            play_seq,
            entity,
            controller,
            contents,
        });
    }
}
