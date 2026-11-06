//! Roll back derived state with the parser's exact root PLAY checkpoint.

use indexmap::IndexMap;

use super::{model::DeckIndex, session::ConstructedSession, Tracker, TurnHistory};

pub(super) struct ActionCheckpoint {
    block_seq: i64,
    cs: ConstructedSession,
    deck: DeckIndex,
    active_code: Option<String>,
    turn_history: TurnHistory,
    played_card_types: IndexMap<String, String>,
}

impl Tracker {
    pub(super) fn checkpoint_action(&mut self, block_seq: i64) {
        if self.bg.bg_mode {
            return;
        }
        self.action_checkpoint = Some(ActionCheckpoint {
            block_seq,
            cs: self.cs.clone(),
            deck: self.deck.clone(),
            active_code: self.active_code.clone(),
            turn_history: self.turn_history.clone(),
            played_card_types: self.played_card_types.clone(),
        });
    }

    pub(super) fn restore_action(&mut self, block_seq: i64) {
        self.invalidate_live_assembly();
        let Some(saved) = self
            .action_checkpoint
            .take()
            .filter(|saved| saved.block_seq == block_seq)
        else {
            return;
        };
        let manual_excluded = std::mem::take(&mut self.cs.secret_manual_excluded);
        self.cs = saved.cs;
        self.cs.secret_manual_excluded = manual_excluded;
        self.turn_history = saved.turn_history;
        self.played_card_types = saved.played_card_types;
        // A user's deck selection between action and rollback is not a game
        // effect. Reconstruct that selection using the restored game history.
        if self.active_code == saved.active_code {
            self.deck = saved.deck;
        } else {
            self.apply_active_deck();
        }
    }
}
