//! Roll back derived state with the parser's exact root PLAY checkpoint.

use indexmap::IndexMap;

use super::{model::DeckIndex, session::ConstructedSession, Tracker, TurnHistory};

pub(super) struct ActionCheckpoint {
    entity_id: i64,
    block_seq: i64,
    turn: i64,
    is_play: bool,
    cs: ConstructedSession,
    deck: DeckIndex,
    active_code: Option<String>,
    turn_history: TurnHistory,
    played_card_types: IndexMap<String, String>,
    cards_generation: u64,
    opp_deck_revision: u64,
}

impl Tracker {
    pub(super) fn session_before_root_play(&self, block_seq: i64) -> Option<&ConstructedSession> {
        self.action_checkpoints
            .values()
            .find(|saved| saved.block_seq == block_seq)
            .map(|saved| &saved.cs)
    }

    pub(super) fn checkpoint_action(&mut self, entity_id: i64, block_seq: i64, is_play: bool) {
        if self.bg.bg_mode {
            return;
        }
        let turn = self.cs.game.turn;
        self.action_checkpoints.retain(|_, cp| cp.turn == turn);
        // 与解析器同口径：同回合未回溯的顶层 PLAY 检查点不被同实体的后续 TRIGGER 覆写，
        // 且按 entity_id 去重替换 + 32 槽 FIFO 淘汰，确保两端 32 个槽位严格一一对应。
        if !is_play
            && self
                .action_checkpoints
                .get(&entity_id)
                .is_some_and(|cp| cp.is_play && cp.turn == turn)
        {
            return;
        }
        const MAX_CHECKPOINTS: usize = 32;
        self.action_checkpoints.shift_remove(&entity_id);
        while self.action_checkpoints.len() >= MAX_CHECKPOINTS {
            self.action_checkpoints.shift_remove_index(0);
        }
        self.action_checkpoints.insert(
            entity_id,
            Box::new(ActionCheckpoint {
                entity_id,
                block_seq,
                turn,
                is_play,
                cs: self.cs.clone(),
                deck: self.deck.clone(),
                active_code: self.active_code.clone(),
                turn_history: self.turn_history.clone(),
                played_card_types: self.played_card_types.clone(),
                cards_generation: self.cards_generation,
                opp_deck_revision: self.opp_deck_revision,
            }),
        );
    }

    pub(super) fn restore_action(&mut self, block_seq: i64) {
        self.invalidate_live_assembly();
        let Some(entity_id) = self
            .action_checkpoints
            .values()
            .find(|saved| saved.block_seq == block_seq)
            .map(|saved| saved.entity_id)
        else {
            return;
        };
        let Some(saved) = self
            .action_checkpoints
            .shift_remove(&entity_id)
            .filter(|saved| saved.block_seq == block_seq)
        else {
            return;
        };
        self.action_checkpoints
            .retain(|_, cp| cp.block_seq < block_seq);
        let manual_excluded = std::mem::take(&mut self.cs.history.secret_manual_excluded);
        let opp_import = (self.opp_deck_revision != saved.opp_deck_revision).then(|| {
            (
                std::mem::take(&mut self.cs.history.opp_deck),
                self.cs.history.opp_deck_imported,
                self.cs.history.opp_beatrix_selection,
            )
        });
        let observed_mine = std::mem::take(&mut self.cs.counter_seen.mine);
        let observed_opp = std::mem::take(&mut self.cs.counter_seen.opp);
        self.cs = saved.cs;
        self.cs.spell_target_options.clear();
        self.cs.spell_target_branches.clear();
        // 动作计量可以回滚，但本局已经观察到的公开身份不会变回未知。
        self.cs.counter_seen.mine.extend(observed_mine);
        self.cs.counter_seen.opp.extend(observed_opp);
        self.cs.history.secret_manual_excluded = manual_excluded;
        self.turn_history = saved.turn_history;
        self.played_card_types = saved.played_card_types;
        // Deck selection, card database refresh and opponent deck import between
        // action and rollback are not game effects. Re-apply them on top of the
        // restored game history.
        if self.active_code == saved.active_code {
            self.deck = saved.deck;
        } else {
            self.apply_active_deck();
        }
        if self.cards_generation != saved.cards_generation {
            self.rebuild_card_lookups();
        }
        if let Some((deck, imported, selection)) = opp_import {
            self.cs.history.opp_beatrix_selection = selection;
            self.reapply_opponent_deck(deck, imported);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::events::PowerEvent;
    use crate::log::power::PowerLogParser;
    use crate::test_support::scenario::{card, deck_code, game, power, started};
    use crate::test_support::MapCardsDb;
    use crate::tracker::deck::DecodedDeck;
    use crate::tracker::Tracker;

    /// A real deckstring for `cards` (hero 7, wild); the tracker decodes it for real.
    fn deck(cards: &[(i64, i64)]) -> String {
        deck_code(&DecodedDeck {
            heroes: vec![7],
            cards: cards.to_vec(),
            format: 1,
            ..DecodedDeck::default()
        })
    }

    fn feed(t: &mut Tracker, events: &[PowerEvent]) {
        t.feed_power_events(events, false, true);
    }

    fn checkpoint() -> PowerEvent {
        PowerEvent::ActionCheckpoint {
            entity_id: 90,
            block_seq: 1,
            is_play: true,
        }
    }

    fn rollback() -> PowerEvent {
        PowerEvent::ActionRollback { block_seq: 1 }
    }

    /// `(dbf, initial, remaining)` per opponent deck row, ordered by dbf: the decoded
    /// deckstring lists singles before pairs, so the map's insertion order is not the
    /// order the test spelled the deck in.
    fn opp_remaining(t: &Tracker) -> Vec<(i64, i64, i64)> {
        let mut rows: Vec<_> =
            t.cs.history
                .opp_deck
                .values()
                .map(|e| (e.dbf_id, e.initial, e.remaining))
                .collect();
        rows.sort_unstable();
        rows
    }

    fn draw(p: &mut PowerLogParser, t: &mut Tracker, eid: i64) {
        power(p, t, &format!("@{eid} z=HAND"), 1);
    }

    fn opp_draw_revealed(p: &mut PowerLogParser, t: &mut Tracker, eid: i64, card_id: &str) {
        power(
            p,
            t,
            &format!("~{eid} {card_id}\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION"),
            usize::MAX,
        );
    }

    /// Deckstring of the opponent deck the three rollback tests import.
    fn opp_code() -> String {
        deck(&[(21, 2), (22, 1)])
    }

    fn opp_tracker() -> (Tracker, PowerLogParser) {
        let mut t = started(vec![card("O1", 21, "MINION"), card("O2", 22, "MINION")]);
        let mut p = game(&mut t, "50:O1:2:DECK 51:O2:2:DECK 52:O2:2:DECK");
        opp_draw_revealed(&mut p, &mut t, 50, "O1");
        (t, p)
    }

    #[test]
    fn opponent_import_after_checkpoint_survives_rollback() {
        let (mut t, mut p) = opp_tracker();
        feed(&mut t, &[checkpoint()]);
        opp_draw_revealed(&mut p, &mut t, 51, "O2");
        t.import_opponent_deck(&opp_code()).expect("import");
        assert_eq!(opp_remaining(&t), [(21, 2, 1), (22, 1, 0)]);

        feed(&mut t, &[rollback()]);
        assert!(t.cs.history.opp_deck_imported);
        assert!(t.opp_vm().deck_imported);
        assert_eq!(
            opp_remaining(&t),
            [(21, 2, 1), (22, 1, 1)],
            "the discarded branch's draw is not debited"
        );
        opp_draw_revealed(&mut p, &mut t, 52, "O2");
        assert_eq!(opp_remaining(&t), [(21, 2, 1), (22, 1, 0)]);
    }

    #[test]
    fn opponent_clear_after_checkpoint_survives_rollback() {
        let (mut t, _) = opp_tracker();
        t.import_opponent_deck(&opp_code()).expect("import");
        feed(&mut t, &[checkpoint()]);
        t.clear_opponent_deck();
        feed(&mut t, &[rollback()]);
        assert!(!t.cs.history.opp_deck_imported);
        assert!(t.cs.history.opp_deck.is_empty());
        assert!(t.opp_vm().deck.is_empty());
    }

    #[test]
    fn untouched_opponent_import_rolls_back_with_the_game() {
        let (mut t, mut p) = opp_tracker();
        t.import_opponent_deck(&opp_code()).expect("import");
        feed(&mut t, &[checkpoint()]);
        opp_draw_revealed(&mut p, &mut t, 51, "O2");
        assert_eq!(opp_remaining(&t), [(21, 2, 1), (22, 1, 0)]);
        feed(&mut t, &[rollback()]);
        assert_eq!(opp_remaining(&t), [(21, 2, 1), (22, 1, 1)]);
    }

    #[test]
    fn card_refresh_after_checkpoint_is_redone_on_rollback() {
        let mut t = started(vec![card("A", 11, "MINION")]);
        let mut p = game(&mut t, "10:NEW_X:1:DECK");
        t.deck.add(11, 2);
        t.deck.add(99, 1);
        t.import_opponent_deck(&deck(&[(99, 1)])).expect("import");
        draw(&mut p, &mut t, 10);
        assert_eq!(t.dbf_of("NEW_X"), None);
        assert_eq!(t.opp_dbf_of("NEW_X"), None);
        assert!(t.cs.history.my_unresolved_draws.contains_key(&10));

        feed(&mut t, &[checkpoint()]);
        t.cards = Box::new(MapCardsDb::from_cards([
            card("A", 11, "MINION"),
            card("NEW_X", 99, "MINION"),
        ]));
        t.refresh_names();
        assert_eq!(t.deck.get(99).map(|e| e.remaining), Some(0));

        feed(&mut t, &[rollback()]);
        assert!(t.cs.history.my_unresolved_draws.is_empty());
        assert_eq!(t.deck.get(99).map(|e| e.remaining), Some(0));
        assert_eq!(t.dbf_of("NEW_X"), Some(99), "no stale negative cache");
        assert_eq!(t.opp_dbf_of("NEW_X"), Some(99), "no stale negative cache");
    }
}
