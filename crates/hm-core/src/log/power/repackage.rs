//! 重新打包（`TOY_879`）离场随从采集、礼盒封装内容与开盒回手追踪。

use super::{BlockType, PlayFrame, PowerLogParser};
use crate::card_id::{REPACKAGE, REPACKAGED_BOX};
use crate::events::PowerEvent;
use std::num::NonZeroI64;

impl PowerLogParser {
    pub(super) fn is_repackaged_box(&self, id: i64) -> bool {
        self.card_id_str(id) == REPACKAGED_BOX
            || self.entities.get(&id).is_some_and(|e| {
                e.repackaged_box
                    && !e.origin.identity_changed
                    && (e.card_id.is_empty() || e.card_id == REPACKAGED_BOX)
            })
    }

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

    pub(super) fn note_repackage_removed(
        &mut self,
        id: i64,
        controller: i64,
        from: &str,
        to: &str,
    ) {
        if self.is_bg()
            || from != "PLAY"
            || to != "REMOVEDFROMGAME"
            || controller <= 0
            || self.tag_of(id, "CARDTYPE") != Some("MINION")
            || !self.play_stack.last().is_some_and(|frame| {
                frame.block_type == BlockType::Power
                    && frame.actor_controller > 0
                    && self.card_id_str(frame.entity_id) == REPACKAGE
            })
        {
            return;
        }
        let face = self.card_id_str(id).to_owned();
        if !face.is_empty() {
            if let Some(frame) = self.play_stack.last_mut() {
                if !frame
                    .card()
                    .repackage_removed
                    .iter()
                    .any(|(existing, _)| *existing == id)
                {
                    frame.card_mut().repackage_removed.push((id, face));
                }
            }
        }
    }

    pub(super) fn emit_repackaged_box(&mut self, frame: &PlayFrame) {
        let candidates = &frame.card().repackage_entities;
        let removed_minions = &frame.card().repackage_removed;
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
        let removed_for_owner: Vec<&str> = removed_minions
            .iter()
            .filter_map(|&(orig, ref face)| {
                (self.controller_of(orig) == controller
                    && self.tag_of(orig, "ZONE") == Some("REMOVEDFROMGAME"))
                .then_some(face.as_str())
            })
            .collect();
        // 服务器按原随从顺序创建打包副本（含同名重复）。
        let mut contents: Vec<(i64, String)> = candidates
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
                        } else if original == 0 && !face.is_empty() {
                            face.to_owned()
                        } else {
                            String::new()
                        },
                    ))
                } else if matches!(card_type, None | Some("" | "INVALID")) && valid {
                    Some((id, original_face.to_owned()))
                } else if matches!(card_type, None | Some("" | "INVALID"))
                    && original == 0
                    && face.is_empty()
                    && !removed_for_owner.is_empty()
                {
                    Some((id, String::new()))
                } else {
                    None
                }
            })
            .collect();
        if !contents.is_empty()
            && contents.len() == removed_for_owner.len()
            && contents.iter().all(|(_, face)| face.is_empty())
        {
            for ((_, slot_face), &orig_face) in contents.iter_mut().zip(&removed_for_owner) {
                *slot_face = orig_face.to_owned();
            }
        }
        let play_seq = self
            .nearest_play()
            .filter(|play| play.entity_id == source && play.actor_controller == caster)
            .and_then(|play| NonZeroI64::new(play.seq));
        if let Some(ent) = self.entity_mut(entity) {
            ent.repackaged_box = true;
        }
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
