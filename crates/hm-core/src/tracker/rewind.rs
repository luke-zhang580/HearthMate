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
    cards_generation: u64,
    opp_deck_revision: u64,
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
            cards_generation: self.cards_generation,
            opp_deck_revision: self.opp_deck_revision,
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
        let opp_import = (self.opp_deck_revision != saved.opp_deck_revision).then(|| {
            (
                std::mem::take(&mut self.cs.opp_entries),
                self.cs.opp_deck_imported,
            )
        });
        self.cs = saved.cs;
        self.cs.secret_manual_excluded = manual_excluded;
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
        if let Some((entries, imported)) = opp_import {
            self.reapply_opponent_deck(entries, imported);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::events::PowerEvent;
    use crate::log::power::PowerLogParser;
    use crate::test_support::scenario::{card, game, power, started};
    use crate::test_support::MapCardsDb;
    use crate::tracker::deck::{DeckstringCodec, DecodedDeck};
    use crate::tracker::Tracker;

    struct FakeCodec(DecodedDeck);

    impl DeckstringCodec for FakeCodec {
        fn extract(&self, text: &str) -> Option<String> {
            Some(text.to_owned())
        }
        fn decode(&self, _code: &str) -> Result<DecodedDeck, String> {
            Ok(self.0.clone())
        }
    }

    fn deck(cards: &[(i64, i64)]) -> DecodedDeck {
        DecodedDeck {
            heroes: vec![7],
            cards: cards.to_vec(),
            ..DecodedDeck::default()
        }
    }

    fn feed(t: &mut Tracker, events: &[PowerEvent]) {
        t.feed_power_events(events, false, true);
    }

    fn checkpoint() -> PowerEvent {
        PowerEvent::ActionCheckpoint {
            entity_id: 90,
            block_seq: 1,
        }
    }

    fn rollback() -> PowerEvent {
        PowerEvent::ActionRollback { block_seq: 1 }
    }

    fn opp_remaining(t: &Tracker) -> Vec<(i64, i64, i64)> {
        t.cs.opp_entries
            .values()
            .map(|e| (e.dbf_id, e.initial, e.remaining))
            .collect()
    }

    fn draw(p: &mut PowerLogParser, t: &mut Tracker, eid: i64) {
        power(p, t, &format!("@{eid} z=HAND"), 1);
    }

    fn opp_tracker() -> (Tracker, PowerLogParser) {
        let mut t = started(vec![card("O1", 21, "MINION"), card("O2", 22, "MINION")]);
        t.deckstring = Box::new(FakeCodec(deck(&[(21, 2), (22, 1)])));
        let mut p = game(&mut t, "50:O1:2:DECK 51:O2:2:DECK 52:O2:2:DECK");
        draw(&mut p, &mut t, 50);
        (t, p)
    }

    #[test]
    fn opponent_import_after_checkpoint_survives_rollback() {
        let (mut t, mut p) = opp_tracker();
        feed(&mut t, &[checkpoint()]);
        draw(&mut p, &mut t, 51);
        t.import_opponent_deck("code").expect("import");
        assert_eq!(opp_remaining(&t), [(21, 2, 1), (22, 1, 0)]);

        feed(&mut t, &[rollback()]);
        assert!(t.cs.opp_deck_imported);
        assert!(t.opp_vm().deck_imported);
        assert_eq!(
            opp_remaining(&t),
            [(21, 2, 1), (22, 1, 1)],
            "the discarded branch's draw is not debited"
        );
        draw(&mut p, &mut t, 52);
        assert_eq!(opp_remaining(&t), [(21, 2, 1), (22, 1, 0)]);
    }

    #[test]
    fn opponent_clear_after_checkpoint_survives_rollback() {
        let (mut t, _) = opp_tracker();
        t.import_opponent_deck("code").expect("import");
        feed(&mut t, &[checkpoint()]);
        t.clear_opponent_deck();
        feed(&mut t, &[rollback()]);
        assert!(!t.cs.opp_deck_imported);
        assert!(t.cs.opp_entries.is_empty());
        assert!(t.opp_vm().deck.is_empty());
    }

    #[test]
    fn untouched_opponent_import_rolls_back_with_the_game() {
        let (mut t, mut p) = opp_tracker();
        t.import_opponent_deck("code").expect("import");
        feed(&mut t, &[checkpoint()]);
        draw(&mut p, &mut t, 51);
        assert_eq!(opp_remaining(&t), [(21, 2, 1), (22, 1, 0)]);
        feed(&mut t, &[rollback()]);
        assert_eq!(opp_remaining(&t), [(21, 2, 1), (22, 1, 1)]);
    }

    #[test]
    fn card_refresh_after_checkpoint_is_redone_on_rollback() {
        let mut t = started(vec![card("A", 11, "MINION")]);
        t.deckstring = Box::new(FakeCodec(deck(&[(99, 1)])));
        let mut p = game(&mut t, "10:NEW_X:1:DECK");
        t.deck.add(11, 2);
        t.deck.add(99, 1);
        t.import_opponent_deck("code").expect("import");
        draw(&mut p, &mut t, 10);
        assert_eq!(t.dbf_of("NEW_X"), None);
        assert_eq!(t.opp_dbf_of("NEW_X"), None);
        assert!(t.cs.my_unresolved_draws.contains_key(&10));

        feed(&mut t, &[checkpoint()]);
        t.cards = Box::new(MapCardsDb::from_cards([
            card("A", 11, "MINION"),
            card("NEW_X", 99, "MINION"),
        ]));
        t.refresh_names();
        assert_eq!(t.deck.get(99).map(|e| e.remaining), Some(0));

        feed(&mut t, &[rollback()]);
        assert!(t.cs.my_unresolved_draws.is_empty());
        assert_eq!(t.deck.get(99).map(|e| e.remaining), Some(0));
        assert_eq!(t.dbf_of("NEW_X"), Some(99), "no stale negative cache");
        assert_eq!(t.opp_dbf_of("NEW_X"), Some(99), "no stale negative cache");
    }
}
