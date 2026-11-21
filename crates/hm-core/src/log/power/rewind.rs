//! One action of rollback state. Rewind restores the pre-PLAY snapshot and then
//! the log executes a new branch outside GAME_RESET (including hero powers).

use super::{BlockType, HsEntity, PendingDiscover, PowerEvent, PowerLogParser, PublishedHero};
use indexmap::IndexMap;
use std::sync::Arc;

#[derive(Debug)]
pub(super) struct ActionCheckpoint {
    entity_id: i64,
    seq: i64,
    turn: i64,
    /// Shares unchanged entities with the parser; writes after the checkpoint
    /// copy the touched entity first.
    entities: IndexMap<i64, Arc<HsEntity>>,
    origin_entity_high_water: i64,
    hand_count: IndexMap<i64, i64>,
    deck_count: IndexMap<i64, i64>,
    hero_wanted: IndexMap<i64, i64>,
    current_hero_by_pid: IndexMap<i64, i64>,
    hero_emitted: IndexMap<i64, PublishedHero>,
    current_player_id: i64,
    terminal_since: IndexMap<i64, i64>,
    last_counts: Option<(IndexMap<i64, i64>, IndexMap<i64, i64>)>,
    pending_discover: Option<PendingDiscover>,
    chosen_deck_effect: Option<PendingDiscover>,
    chosen_aya: Option<PendingDiscover>,
}

impl PowerLogParser {
    pub(super) fn is_discarded_rewind_identity(&self, id: i64, card_id: &str) -> bool {
        self.entities
            .get(&id)
            .and_then(|e| e.rewind_discarded_card_id.as_deref())
            == Some(card_id)
    }

    pub(super) fn rewound_play_power(&self) -> Option<i64> {
        let effect = self.play_stack.last()?;
        if effect.block_type != BlockType::Power
            || self.tag_int(effect.entity_id, "USED_REWIND") <= 0
            || self.in_game_reset()
        {
            return None;
        }
        self.play_stack
            .iter()
            .rfind(|block| block.block_type == BlockType::Play)
            .filter(|play| play.entity_id == effect.entity_id)
            .map(|play| play.entity_id)
    }

    pub(super) fn checkpoint_action(&mut self, entity_id: i64, seq: i64) {
        // The original card may still be hidden, and hero powers are already in
        // PLAY. Never infer rewindability from cardId, keywords or HAND alone.
        self.action_checkpoint = Some(ActionCheckpoint {
            entity_id,
            seq,
            turn: self.last_turn,
            entities: self.entities.clone(),
            origin_entity_high_water: self.origin_entity_high_water,
            hand_count: self.hand_count.clone(),
            deck_count: self.deck_count.clone(),
            hero_wanted: self.hero_wanted.clone(),
            current_hero_by_pid: self.current_hero_by_pid.clone(),
            hero_emitted: self.hero_emitted.clone(),
            current_player_id: self.current_player_id,
            terminal_since: self.terminal_since.clone(),
            last_counts: self.last_counts.clone(),
            pending_discover: self.pending_discover.clone(),
            chosen_deck_effect: self.chosen_deck_effect.clone(),
            chosen_aya: self.chosen_aya.clone(),
        });
        self.emit(PowerEvent::ActionCheckpoint {
            entity_id,
            block_seq: seq,
        });
    }

    pub(super) fn restore_action(&mut self, entity_id: i64) {
        let Some(saved) = self
            .action_checkpoint
            .take()
            .filter(|saved| saved.entity_id == entity_id && saved.turn == self.last_turn)
        else {
            return;
        };
        // Restore tags, identities and membership together: inverse ZONE moves
        // cannot remove entities created only by the discarded branch, undo a
        // transformation, or clear keywords absent from FULL_ENTITY snapshots.
        self.entities = saved.entities;
        self.origin_entity_high_water = saved.origin_entity_high_water;
        self.hand_count = saved.hand_count;
        self.deck_count = saved.deck_count;
        self.hero_wanted = saved.hero_wanted;
        self.current_hero_by_pid = saved.current_hero_by_pid;
        self.hero_emitted = saved.hero_emitted;
        self.current_player_id = saved.current_player_id;
        self.terminal_since = saved.terminal_since;
        self.last_counts = saved.last_counts;
        self.pending_discover = saved.pending_discover;
        self.chosen_deck_effect = saved.chosen_deck_effect;
        self.chosen_aya = saved.chosen_aya;
        self.pending_entity = None;
        self.pending_play_zones.clear();
        self.suppressed_play_ctrl.clear();
        self.emit_secret_triggered_in_play = false;
        self.pending_joust_infos = 0;
        self.pending_damage_meta = None;
        self.damage_meta_targets.clear();
        // Keep monotonic block_seq, diagnostics, identity resolution, metadata
        // and output already emitted on this line. They are not game effects.
        self.emit(PowerEvent::ActionRollback {
            block_seq: saved.seq,
        });
    }
}
