//! 昆虫学家托鲁（`TLC_841`）手牌移出与标本罐（`TLC_841t`）目标配对窗口追踪。

use super::{BlockType, PlayFrame, PowerLogParser, SubSpellFrame};
use crate::card_id::{ENTOMOLOGIST_TORU, SPECIMEN_JAR};
use crate::events::PowerEvent;
use indexmap::{IndexMap, IndexSet};

#[derive(Debug, Clone, Default)]
pub(super) struct SpecimenJarBatch {
    created: IndexSet<i64>,
    arrivals: Vec<i64>,
    removed_from_hand: IndexMap<i64, Box<str>>,
    windows: Vec<JarTargetWindow>,
}

#[derive(Debug, Clone)]
struct JarTargetWindow {
    first_arrival: usize,
    targets: Vec<i64>,
    complete: bool,
}

impl PowerLogParser {
    pub(super) fn start_specimen_jars(
        &self,
        block_type: &BlockType,
        source: Option<i64>,
        controller: i64,
    ) -> Option<Box<SpecimenJarBatch>> {
        let source = source?;
        (*block_type == BlockType::Power
            && self.card_id_str(source) == ENTOMOLOGIST_TORU
            && controller > 0
            && !self.is_bg()
            && !self.setup_phase
            && !self.synthesized_snapshot_active
            && !self.in_game_reset())
        .then(Box::default)
    }

    fn specimen_jars_mut(&mut self) -> Option<&mut SpecimenJarBatch> {
        self.play_stack
            .last_mut()?
            .card_opt_mut()?
            .specimen_jars
            .as_deref_mut()
    }

    pub(super) fn note_specimen_jar_creation(&mut self, id: i64) {
        if let Some(batch) = self.specimen_jars_mut() {
            batch.created.insert(id);
        }
    }

    pub(super) fn note_specimen_jar_zone(
        &mut self,
        id: i64,
        controller: i64,
        from: &str,
        to: &str,
    ) {
        let Some(frame) = self
            .play_stack
            .last()
            .filter(|frame| frame.actor_controller == controller && frame.entity_id != id)
        else {
            return;
        };
        let Some(batch) = frame.card().specimen_jars.as_deref() else {
            return;
        };
        if matches!((from, to), ("CREATED" | "SETASIDE", "HAND"))
            && batch.created.contains(&id)
            && !batch.arrivals.contains(&id)
        {
            if let Some(batch) = self.specimen_jars_mut() {
                batch.arrivals.push(id);
            }
        } else if from == "HAND"
            && matches!(to, "SETASIDE" | "REMOVEDFROMGAME" | "GRAVEYARD")
            && self
                .tag_of(id, "CARDTYPE")
                .is_none_or(|kind| matches!(kind, "INVALID" | "MINION"))
        {
            let face = Box::from(self.card_id_str(id));
            if let Some(batch) = self.specimen_jars_mut() {
                batch.removed_from_hand.entry(id).or_insert(face);
            }
        }
    }

    pub(super) fn specimen_jar_arrival_marker(&self, source: i64) -> Option<usize> {
        let frame = self
            .play_stack
            .last()
            .filter(|frame| frame.entity_id == source)?;
        Some(frame.card().specimen_jars.as_ref()?.arrivals.len())
    }

    pub(super) fn note_specimen_jar_targets(&mut self, frame: &SubSpellFrame) {
        let Some(first_arrival) = frame.jar_first_arrival else {
            return;
        };
        if frame.depth != self.play_stack.len()
            || self
                .specimen_jar_arrival_marker(frame.source_entity_id)
                .is_none()
            || (frame.expected_targets == Some(0) && frame.targets.is_empty())
        {
            return;
        }
        if let Some(batch) = self.specimen_jars_mut() {
            batch.windows.push(JarTargetWindow {
                first_arrival,
                targets: frame.targets.clone(),
                complete: !frame.targets.is_empty()
                    && frame.expected_targets == Some(frame.targets.len()),
            });
        }
    }

    fn is_created_specimen_jar(&self, id: i64, source: i64, controller: i64) -> bool {
        let face = self.card_id_str(id);
        let creator = self.tag_int(id, "CREATOR");
        let displayed = self.tag_int(id, "DISPLAYED_CREATOR");
        self.controller_of(id) == controller
            && !self
                .entities
                .get(&id)
                .is_some_and(|entity| entity.origin.identity_changed)
            && matches!(face, "" | SPECIMEN_JAR)
            && self
                .tag_of(id, "CARDTYPE")
                .is_none_or(|kind| matches!(kind, "INVALID" | "MINION"))
            && (creator == 0 || creator == source)
            && (displayed == source
                || (displayed == 0 && creator == source && face == SPECIMEN_JAR))
    }

    pub(super) fn emit_specimen_jar_contents(&mut self, frame: &PlayFrame) {
        let Some(batch) = frame.card().specimen_jars.as_deref() else {
            return;
        };
        let source = frame.entity_id;
        let controller = frame.actor_controller;
        if self.card_id_str(source) != ENTOMOLOGIST_TORU
            || self.controller_of(source) != controller
            || self.in_game_reset()
            || self.is_entity_countered(source)
            || self.sub_spells.iter().any(|pending| {
                pending.source_entity_id == source
                    && pending.jar_first_arrival.is_some()
                    && pending.depth > self.play_stack.len()
            })
        {
            return;
        }
        let valid_windows: Vec<&JarTargetWindow> = batch
            .windows
            .iter()
            .filter(|w| {
                !w.targets.is_empty()
                    && w.targets
                        .iter()
                        .all(|id| batch.removed_from_hand.contains_key(id))
            })
            .collect();
        if batch.removed_from_hand.keys().any(|entity| {
            !valid_windows
                .iter()
                .any(|window| window.targets.contains(entity))
        }) {
            return;
        }
        let mut used_targets = IndexSet::new();
        for (index, window) in valid_windows.iter().enumerate() {
            let targets: IndexSet<_> = window.targets.iter().copied().collect();
            let repeats_target = targets.iter().any(|id| used_targets.contains(id));
            used_targets.extend(targets.iter().copied());
            if !window.complete || repeats_target || targets.len() != window.targets.len() {
                continue;
            }
            // 按托鲁子法术窗口与新入手标本罐一一配对；无关的非手牌子法术不挤移切片边界。
            let next = valid_windows.get(index + 1);
            let start = if index == 0 { 0 } else { window.first_arrival };
            let end = next.map_or(batch.arrivals.len(), |next| next.first_arrival);
            let Some(arrivals) = batch.arrivals.get(start..end) else {
                continue;
            };
            let jars: Vec<_> = arrivals
                .iter()
                .copied()
                .filter(|&id| self.is_created_specimen_jar(id, source, controller))
                .collect();
            if jars.len() != targets.len()
                || targets
                    .iter()
                    .any(|id| !batch.removed_from_hand.contains_key(id))
            {
                continue;
            }
            for (entity_id, target) in jars.into_iter().zip(targets) {
                let contents = &batch.removed_from_hand[&target];
                if !matches!(contents.as_ref(), "" | SPECIMEN_JAR)
                    && self.tag_of(entity_id, "ZONE") == Some("HAND")
                    && self.tag_int(entity_id, "SILENCED") == 0
                    && self.tag_of(entity_id, "TAG_SCRIPT_DATA_NUM_6").is_none()
                {
                    self.emit(PowerEvent::SpecimenJarContents {
                        entity_id,
                        contents_card_id: contents.to_string(),
                    });
                }
            }
        }
    }
}
