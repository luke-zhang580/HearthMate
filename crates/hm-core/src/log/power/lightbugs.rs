//! Capture a Swarm's own summons and the exact bottle that arrived in hand.

use super::{strict_int, BlockType, PlayFrame, PowerLogParser, SubSpellFrame};
use crate::card_id::{BOTTLED_LIGHTBUGS, LIGHTBUG, LIGHTBUG_BOTTLE_TAG, SWARM_OF_LIGHTBUGS};
use crate::events::PowerEvent;
use indexmap::IndexSet;

const SWARM_SPAWN: &str = "ReuseFX_Generic_OverrideSpawn_FlyIn_Super_Random_Quick";
const BOTTLE_TO_HAND: &str = "ReuseFX_Holy_SpawnToHand_Hero_Super";

#[derive(Debug, Clone, Default)]
pub(super) struct LightbugSwarm {
    created: IndexSet<i64>,
    summoned: IndexSet<i64>,
    spawn_completed: Option<bool>,
    unscoped_summon: bool,
    bottle: Option<i64>,
    conflicting_bottles: bool,
}

impl PowerLogParser {
    pub(super) fn start_lightbug_swarm(
        &self,
        block_type: &BlockType,
        source: Option<i64>,
        controller: i64,
    ) -> Option<Box<LightbugSwarm>> {
        (*block_type == BlockType::Power
            && source.is_some_and(|id| self.card_id_str(id) == SWARM_OF_LIGHTBUGS)
            && controller > 0
            && !self.is_bg()
            && !self.setup_phase
            && !self.synthesized_snapshot_active
            && !self.in_game_reset())
        .then(Box::default)
    }

    fn lightbug_swarm_mut(&mut self) -> Option<&mut LightbugSwarm> {
        self.play_stack
            .last_mut()?
            .card_opt_mut()?
            .lightbug_swarm
            .as_deref_mut()
    }

    pub(super) fn note_lightbug_creation(&mut self, entity: i64) {
        if let Some(swarm) = self.lightbug_swarm_mut() {
            swarm.created.insert(entity);
        }
    }

    pub(super) fn note_lightbug_zone(
        &mut self,
        entity: i64,
        controller: i64,
        from: &str,
        to: &str,
    ) {
        if !matches!(from, "CREATED" | "SETASIDE") || to != "PLAY" {
            return;
        }
        let Some(block) = self.play_stack.last().filter(|block| {
            block.actor_controller == controller
                && block
                    .card()
                    .lightbug_swarm
                    .as_ref()
                    .is_some_and(|swarm| swarm.created.contains(&entity))
        }) else {
            return;
        };
        let in_spawn = self.sub_spells.last().is_some_and(|sub| {
            sub.prefab == SWARM_SPAWN
                && sub.source_entity_id == block.entity_id
                && sub.depth == self.play_stack.len()
        });
        let lightbug = self.card_id_str(entity) == LIGHTBUG;
        if let Some(swarm) = self.lightbug_swarm_mut() {
            if in_spawn {
                swarm.summoned.insert(entity);
            } else if lightbug {
                swarm.unscoped_summon = true;
            }
        }
    }

    pub(super) fn note_lightbug_sub_spell(&mut self, sub: &SubSpellFrame) {
        if sub.depth != self.play_stack.len()
            || self.play_stack.last().map(|f| f.entity_id) != Some(sub.source_entity_id)
        {
            return;
        }
        let Some(swarm) = self.lightbug_swarm_mut() else {
            return;
        };
        match sub.prefab.as_str() {
            SWARM_SPAWN => {
                swarm.spawn_completed = Some(
                    swarm.spawn_completed.is_none()
                        && sub.expected_targets == Some(0)
                        && sub.targets.is_empty(),
                );
            }
            BOTTLE_TO_HAND => match sub.targets.as_slice() {
                &[entity] if sub.expected_targets == Some(1) && swarm.bottle.is_none() => {
                    swarm.bottle = Some(entity);
                }
                _ => swarm.conflicting_bottles = true,
            },
            _ => {}
        }
    }

    fn lightbug_bottle_native_tag(&self, entity: i64) -> Option<&str> {
        self.tag_of(entity, "TAG_SCRIPT_DATA_NUM_1")
            .or_else(|| self.tag_of(entity, "2"))
    }

    pub(super) fn capture_defined_lightbug_count(&mut self, entity: i64, value: &str) {
        if self.is_bg() || self.card_id_str(entity) != BOTTLED_LIGHTBUGS {
            return;
        }
        if let Some(def) = self.pending_entity.as_mut().filter(|def| def.id == entity) {
            def.entity_tags
                .push((LIGHTBUG_BOTTLE_TAG.into(), strict_int(value).unwrap_or(-1)));
        }
    }

    pub(super) fn emit_lightbug_bottle(&mut self, frame: &PlayFrame) {
        let Some(swarm) = frame.card().lightbug_swarm.as_ref() else {
            return;
        };
        let Some(entity) = swarm.bottle.filter(|_| !swarm.conflicting_bottles) else {
            return;
        };
        let source = frame.entity_id;
        let controller = frame.actor_controller;
        if self.in_game_reset()
            || self.is_entity_countered(source)
            || self.card_id_str(source) != SWARM_OF_LIGHTBUGS
            || self.controller_of(source) != controller
            || self.controller_of(entity) != controller
            || !swarm.created.contains(&entity)
            || self.tag_of(entity, "ZONE") != Some("HAND")
            || !matches!(self.card_id_str(entity), "" | BOTTLED_LIGHTBUGS)
            || !self
                .tag_of(entity, "CARDTYPE")
                .is_none_or(|kind| matches!(kind, "INVALID" | "SPELL"))
            || !self.is_unmodified_swarm_product(entity, source)
        {
            return;
        }
        let count = if let Some(native) = self.lightbug_bottle_native_tag(entity) {
            strict_int(native)
        } else {
            let summoned = swarm.summoned.len();
            // A complete spawn batch is required. An absent batch is not evidence
            // that the board was full or that no Lightbugs were summoned.
            (swarm.spawn_completed == Some(true)
                && !swarm.unscoped_summon
                && (1..=7).contains(&summoned)
                && swarm.summoned.iter().copied().all(|child| {
                    self.card_id_str(child) == LIGHTBUG
                        && self.controller_of(child) == controller
                        && self.is_unmodified_swarm_product(child, source)
                }))
            .then_some(10 - summoned as i64)
        };
        self.emit_lightbug_count(entity, controller, count);
    }

    fn is_unmodified_swarm_product(&self, entity: i64, source: i64) -> bool {
        let displayed = self.tag_int(entity, "DISPLAYED_CREATOR");
        self.tag_int(entity, "CREATOR") == source
            && (displayed == 0 || displayed == source)
            && self
                .entities
                .get(&entity)
                .is_some_and(|e| !e.origin.identity_changed)
    }

    pub(super) fn emit_lightbug_count(&mut self, entity: i64, controller: i64, count: Option<i64>) {
        self.emit(PowerEvent::EntityTag {
            entity_id: entity,
            controller,
            card_id: BOTTLED_LIGHTBUGS.to_owned(),
            tag: LIGHTBUG_BOTTLE_TAG.to_owned(),
            value: count.filter(|n| (0..=10).contains(n)).unwrap_or(-1),
            pending_two_mana_cancelled: false,
            cached_cost: false,
            card_type: Some("SPELL".into()),
            zone: self.tag_opt(entity, "ZONE"),
        });
    }
}
