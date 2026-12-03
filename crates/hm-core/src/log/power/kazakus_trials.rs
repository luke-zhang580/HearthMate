use super::{BlockType, PlayFrame, PowerLogParser};
use crate::card_id::{is_kazakus_trial_component, kazakus_trial};
use crate::events::PowerEvent;

impl PowerLogParser {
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
        });
    }
}
