//! 教父卡扎库斯定制审判法术（`CAP_405tb*`）的组件子块完成判定。

use super::{BlockType, PlayFrame, PowerLogParser};
use crate::card_id::{is_kazakus_trial_component, kazakus_trial, POTION_OF_PERJURY};
use crate::events::PowerEvent;

impl PowerLogParser {
    pub(super) fn begin_perjury_target(&mut self) {
        let Some(frame) = self.play_stack.last() else {
            return;
        };
        if frame.block_type == BlockType::Power
            && self.card_id_str(frame.entity_id) == POTION_OF_PERJURY
            && !self.is_bg()
            && !self.in_game_reset()
            && !self.synthesized_snapshot_active
        {
            if let Some(frame) = self.play_stack.last_mut() {
                frame.card_mut().perjury_target_pending = true;
            }
        }
    }

    pub(super) fn note_perjury_target(&mut self, line: &str) {
        let Some(target) = line
            .strip_prefix("Info[0] = ")
            .and_then(Self::ref_entity_id)
        else {
            return;
        };
        // 刚换控的牌引用上可能仍写着原玩家。只认当前实体的 CONTROLLER 和 ZONE。
        let owner = self.controller_of(target);
        if target <= 0 || owner <= 0 || self.tag_of(target, "ZONE") != Some("HAND") {
            return;
        }
        if let Some(frame) = self
            .play_stack
            .last_mut()
            .filter(|f| f.actor_controller == owner)
        {
            let targets = &mut frame.card_mut().perjury_targets;
            if targets.len() < 16 && !targets.contains(&target) {
                targets.push(target);
            }
        }
    }

    pub(super) fn finish_kazakus_trial_component(&mut self, frame: &PlayFrame) {
        let component = frame.entity_id;
        let component_card_id = self.card_id_str(component);
        if frame.block_type != BlockType::Power
            || !is_kazakus_trial_component(component_card_id)
            || self.is_bg()
            || self.in_game_reset()
            || self.synthesized_snapshot_active
        {
            return;
        }
        let Some(parent) = self.play_stack.last() else {
            return;
        };
        let trial = parent.entity_id;
        let trial_card_id = self.card_id_str(trial);
        let Some((trial_dbf, _, turns)) = kazakus_trial(trial_card_id) else {
            return;
        };
        let controller = frame.actor_controller;
        let creator_dbf = self.tag_int(component, "CREATOR_DBID");
        let resolution = if turns == 0 {
            BlockType::Power
        } else {
            BlockType::Trigger
        };
        if parent.block_type != resolution
            || controller <= 0
            || parent.actor_controller != controller
            || self.controller_of(trial) != controller
            || self.controller_of(component) != controller
            || self.tag_int(component, "CREATOR") != trial
            || (creator_dbf != 0 && creator_dbf != trial_dbf)
            || [component, trial]
                .into_iter()
                .any(|id| self.tag_int(id, "COUNTER") != 0 || self.tag_int(id, "COUNTERED") != 0)
        {
            return;
        }

        self.emit(PowerEvent::KazakusTrialComponentResolved {
            trial,
            trial_card_id: trial_card_id.to_owned(),
            controller,
            component,
            component_card_id: component_card_id.to_owned(),
            discounted_hand_entities: frame.card().perjury_targets.clone(),
        });
    }
}
