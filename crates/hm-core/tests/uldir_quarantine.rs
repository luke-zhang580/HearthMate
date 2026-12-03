use hm_contract::types::{CardQueryContext, MatchSide, UiText};
use hm_core::cards_db::{CardData, RuneCost};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::{lines, named_card, parse, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;

const QUARANTINE: &str = "BE_780";
const ALL_RUNES: &[&str] = &["rune.blood", "rune.frost", "rune.unholy"];

struct Game {
    parser: PowerLogParser,
    tracker: Tracker,
}

impl Game {
    fn new(game_type: &str, format: Option<&str>) -> Self {
        let rune_card = |id, dbf, kind, blood, frost, unholy| CardData {
            rune_cost: Some(RuneCost {
                blood,
                frost,
                unholy,
            }),
            ..named_card(3, id, dbf, kind)
        };
        let cards = MapCardsDb::from_cards([
            rune_card(QUARANTINE, 131_126, "LOCATION", 1, 1, 1),
            rune_card("BE_325", 129_224, "SPELL", 1, 1, 0),
            rune_card("EDR_813", 114_967, "SPELL", 1, 0, 1),
        ]);
        let mut tracker = Tracker::new(Box::new(cards)).with_now(Box::new(|| 36_000_000));
        let mut parser = PowerLogParser::new();
        tracker.feed_power_events(&ranked_header(&mut parser), false, true);
        tracker.on_power(&PowerEvent::GameMeta {
            build_number: Some(258_741),
            game_type: Some(game_type.into()),
            format_type: format.map(str::to_owned),
            scenario_id: None,
        });
        let mut game = Self { parser, tracker };
        game.feed("@1 STEP=MAIN_READY\n@1 TURN=4\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION");
        game
    }

    fn feed(&mut self, text: &str) {
        let events = lines(&mut self.parser, text);
        self.tracker.feed_power_events(&events, false, true);
    }

    fn play(&mut self, entity: i64, card: &str, player: i64, kind: &str) {
        self.feed(&format!(
            "+{entity} {card}\n:p={player}\n:t={kind}\n:z=HAND\n>PLAY {entity} 0\n@{entity} z=PLAY\n."
        ));
    }

    fn note(&self, entity: i64, side: MatchSide) -> Option<UiText> {
        let query = CardQueryContext {
            side,
            entity_id: Some(entity),
            match_started_at: self
                .tracker
                .match_started_at()
                .expect("the replay has started a match"),
        };
        self.tracker
            .card_related_context(QUARANTINE, Some(&query))
            .condition_note
    }
}

fn missing(runes: &[&str]) -> Option<UiText> {
    Some(UiText::with_vars(
        "pop.uldirMissingRunes",
        [(
            "runes",
            UiText::join_key(
                runes.iter().map(|&key| UiText::key(key)).collect(),
                "list.sep",
            ),
        )],
    ))
}

#[test]
fn the_rune_requirement_belongs_to_each_location_and_never_relocks_after_use() {
    for (game_type, format) in [
        ("GT_RANKED", Some("FT_STANDARD")),
        ("GT_RANKED", Some("FT_WILD")),
        ("GT_ARENA", None),
        ("GT_UNDERGROUND_ARENA", None),
    ] {
        let mut game = Game::new(game_type, format);
        game.play(100, "EDR_813", 1, "SPELL");
        game.play(101, QUARANTINE, 1, "LOCATION");
        game.play(201, QUARANTINE, 2, "LOCATION");
        assert_eq!(
            game.note(101, MatchSide::Me),
            missing(ALL_RUNES),
            "{game_type} {format:?}"
        );
        assert_eq!(game.note(201, MatchSide::Opp), missing(ALL_RUNES));
        assert_eq!(game.note(201, MatchSide::Me), None);

        game.play(102, "BE_325", 1, "SPELL");
        assert_eq!(game.note(101, MatchSide::Me), missing(&["rune.unholy"]));
        assert_eq!(game.note(201, MatchSide::Opp), missing(ALL_RUNES));

        game.play(103, QUARANTINE, 1, "LOCATION");
        let met = Some(UiText::key("pop.uldirRunesMet"));
        assert_eq!(game.note(101, MatchSide::Me), met);
        assert_eq!(game.note(103, MatchSide::Me), missing(ALL_RUNES));
        game.feed(">POWER 101 0\n@101 DAMAGE=1\n@101 LOCATION_ACTION_COOLDOWN=2\n.");
        assert_eq!(game.note(101, MatchSide::Me), met);

        game.feed("@101 z=HAND");
        assert_eq!(game.note(101, MatchSide::Me), None);
        game.feed(">PLAY 101 0\n@101 z=PLAY\n.");
        assert_eq!(game.note(101, MatchSide::Me), missing(ALL_RUNES));
        assert_eq!(game.note(103, MatchSide::Me), met);
    }
}

#[test]
fn incomplete_observations_only_show_fully_confirmed_unlocks() {
    let mut game = Game::new("GT_RANKED", Some("FT_STANDARD"));
    game.feed("+101 BE_780\n:p=1\n:t=LOCATION\n:z=PLAY");
    assert_eq!(game.note(101, MatchSide::Me), None);
    game.play(102, "BE_325", 1, "SPELL");
    assert_eq!(game.note(101, MatchSide::Me), None);
    game.play(103, "EDR_813", 1, "SPELL");
    assert_eq!(
        game.note(101, MatchSide::Me),
        Some(UiText::key("pop.uldirRunesMet"))
    );

    game.play(104, QUARANTINE, 1, "LOCATION");
    assert_eq!(game.note(104, MatchSide::Me), missing(ALL_RUNES));
    game.play(105, "UNKNOWN_RUNE_COST", 1, "SPELL");
    assert_eq!(game.note(104, MatchSide::Me), None);
    game.play(106, QUARANTINE, 1, "LOCATION");
    assert_eq!(
        game.note(104, MatchSide::Me),
        Some(UiText::key("pop.uldirRunesMet"))
    );
}

#[test]
fn only_confirmed_hand_plays_supply_runes_in_each_mode() {
    for (game_type, format) in [
        ("GT_RANKED", Some("FT_STANDARD")),
        ("GT_RANKED", Some("FT_WILD")),
        ("GT_ARENA", None),
        ("GT_UNDERGROUND_ARENA", None),
    ] {
        for (player, side) in [(1, MatchSide::Me), (2, MatchSide::Opp)] {
            let mut game = Game::new(game_type, format);
            game.play(101, QUARANTINE, player, "LOCATION");
            game.play(102, "EDR_813", player, "SPELL");
            let needs_frost = missing(&["rune.frost"]);
            assert_eq!(game.note(101, side), needs_frost);

            game.feed(&format!(
                "+103 BE_325\n:p={player}\n:t=SPELL\n:z=DECK\n>POWER 103 0\n@103 z=GRAVEYARD\n."
            ));
            assert_eq!(game.note(101, side), needs_frost);

            game.feed(&format!(
                "+104 BE_325\n:p={player}\n:t=SPELL\n:z=HAND\n>PLAY 104 0\n@104 z=PLAY"
            ));
            assert_eq!(game.note(101, side), needs_frost);
            game.feed(">TRIGGER 201 0\n@104 COUNTER=1\n.\n.");
            assert_eq!(game.note(101, side), needs_frost);

            game.play(105, "BE_325", player, "SPELL");
            assert_eq!(game.note(101, side), Some(UiText::key("pop.uldirRunesMet")));
        }
    }
}

#[test]
fn a_deferred_play_cannot_credit_an_entity_that_reentered_after_it() {
    let mut game = Game::new("GT_RANKED", Some("FT_WILD"));
    game.play(101, QUARANTINE, 1, "LOCATION");
    game.play(102, "EDR_813", 1, "SPELL");
    game.feed("+103 BE_325\n:p=1\n:t=SPELL\n:z=HAND\n>PLAY 103 0\n@103 z=PLAY");
    game.feed("@101 z=HAND\n>PLAY 101 0\n@101 z=PLAY\n.\n.");
    assert_eq!(game.note(101, MatchSide::Me), missing(ALL_RUNES));

    game.play(104, "EDR_813", 1, "SPELL");
    assert_eq!(game.note(101, MatchSide::Me), missing(&["rune.frost"]));
}

#[test]
fn a_play_awaiting_its_outcome_drops_a_location_that_leaves() {
    let mut game = Game::new("GT_RANKED", Some("FT_WILD"));
    game.play(101, QUARANTINE, 1, "LOCATION");
    game.play(102, "EDR_813", 1, "SPELL");
    game.feed("+103 BE_325\n:p=1\n:t=SPELL\n:z=HAND\n>PLAY 103 0\n@103 z=PLAY\n@103 z=GRAVEYARD");
    assert_eq!(game.note(101, MatchSide::Me), missing(&["rune.frost"]));
    game.feed("@101 z=HAND\n>PLAY 101 0\n@101 z=PLAY\n.\n.");
    assert_eq!(game.note(101, MatchSide::Me), missing(ALL_RUNES));
}

#[test]
fn a_reconnected_location_does_not_claim_an_exact_missing_set() {
    let mut game = Game::new("GT_RANKED", Some("FT_STANDARD"));
    game.tracker.on_scene(Some("GAMEPLAY".into()));
    game.play(101, QUARANTINE, 1, "LOCATION");
    game.play(102, "BE_325", 1, "SPELL");
    assert_eq!(game.note(101, MatchSide::Me), missing(&["rune.unholy"]));

    let mut parser = PowerLogParser::new();
    let mut snapshot = lines(
        &mut parser,
        "CREATE_GAME\nGameEntity EntityID=1\n:STEP=MAIN_ACTION\n:TURN=6\n\
         Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n:CURRENT_PLAYER=1\n\
         Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n\
         +101 BE_780\n:p=1\n:t=LOCATION\n:z=PLAY\n@1 STEP=MAIN_ACTION",
    );
    parse(
        &mut parser,
        &mut snapshot,
        "Game",
        "PlayerID=1, PlayerName=Alice#111",
    );
    parse(
        &mut parser,
        &mut snapshot,
        "Game",
        "PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER",
    );
    assert!(snapshot.iter().any(|event| matches!(
        event,
        PowerEvent::GameStart {
            reconnect: Some(true),
            ..
        }
    )));
    game.tracker.feed_power_events(&snapshot, false, true);
    game.parser = parser;
    assert_eq!(game.note(101, MatchSide::Me), None);

    game.play(103, "EDR_813", 1, "SPELL");
    assert_eq!(game.note(101, MatchSide::Me), None);
    game.play(104, "BE_325", 1, "SPELL");
    assert_eq!(
        game.note(101, MatchSide::Me),
        Some(UiText::key("pop.uldirRunesMet"))
    );
}
