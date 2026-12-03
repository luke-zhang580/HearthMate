use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::{lines, named_card, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;

const ALARM: &str = "JAIL_502";
const DETECTIVE: &str = "JAIL_447";
const CLOTHES: &str = "JAIL_447t";

struct Game {
    parser: PowerLogParser,
    tracker: Tracker,
}

impl Game {
    fn new(mode: &str, format: &str) -> Self {
        let cards = MapCardsDb::from_cards([
            named_card(3, ALARM, 125_986, "MINION"),
            named_card(4, DETECTIVE, 126_479, "MINION"),
            named_card(4, CLOTHES, 126_480, "SPELL"),
        ]);
        let mut tracker = Tracker::new(Box::new(cards)).with_now(Box::new(|| 36_000_000));
        let mut parser = PowerLogParser::new();
        let mut header = ranked_header(&mut parser);
        header.push(PowerEvent::GameMeta {
            game_type: Some(mode.into()),
            format_type: Some(format.into()),
            build_number: Some(258_741),
            scenario_id: None,
        });
        tracker.feed_power_events(&header, false, true);
        let mut game = Self { parser, tracker };
        game.feed("@1 TURN=7\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION");
        game
    }

    fn feed(&mut self, text: &str) {
        self.tracker
            .feed_power_events(&lines(&mut self.parser, text), false, true);
    }

    fn opp_hand_face(&self, entity: i64) -> Option<String> {
        self.tracker
            .opp_vm()
            .hand
            .into_iter()
            .find(|row| row.entity_id == entity)
            .expect("the replay put the entity into the opponent's hand")
            .card_id
    }
}

#[test]
fn alarm_swaps_the_existing_entities_between_hand_and_board() {
    let mut game = Game::new("GT_RANKED", "FT_WILD");
    game.feed(
        "+50 JAIL_502\n:p=1\n:t=M\n:z=PLAY\n+60\n:p=2\n:t=M\n:z=HAND\n\
         +61\n:p=2\n:t=S\n:z=HAND\n>TRIGGER 50 0\n\
         @50 CONTROLLER=2\n@50 z=HAND\n~60 JAIL_447\n@60 CONTROLLER=1\n@60 z=PLAY\n.",
    );
    assert_eq!(game.opp_hand_face(50).as_deref(), Some(ALARM));
    assert_eq!(game.opp_hand_face(61), None);
    assert!(game
        .tracker
        .opp_vm()
        .hand
        .iter()
        .all(|row| row.entity_id != 60));
    assert!(!game.tracker.cs.my_hand.contains_key(&60));

    let mut game = Game::new("GT_RANKED", "FT_STANDARD");
    game.feed(
        "+50 JAIL_502\n:p=2\n:t=M\n:z=PLAY\n+60 JAIL_447\n:p=1\n:t=M\n:z=HAND\n\
         @1 TURN=8\n@3 CURRENT_PLAYER=1\n>TRIGGER 50 0\n\
         @50 z=HAND\n@50 CONTROLLER=1\n@60 z=PLAY\n@60 CONTROLLER=2\n.",
    );
    assert_eq!(
        game.tracker.cs.my_hand.get(&50).map(String::as_str),
        Some(ALARM)
    );
    assert!(!game.tracker.cs.my_hand.contains_key(&60));
    assert!(game.tracker.opp_vm().hand.is_empty());
}

#[test]
fn detectives_deathrattle_identifies_only_its_own_fixed_spell() {
    for (mode, format) in [
        ("GT_RANKED", "FT_STANDARD"),
        ("GT_RANKED", "FT_WILD"),
        ("GT_ARENA", "FT_WILD"),
        ("GT_UNDERGROUND_ARENA", "FT_WILD"),
    ] {
        let mut game = Game::new(mode, format);
        game.feed(
            "+50 JAIL_447\n:p=2\n:t=M\n:DEATHRATTLE=1\n:z=PLAY\n\
             +51 JAIL_447\n:p=2\n:t=M\n:DEATHRATTLE=1\n:z=PLAY\n\
             +52 JAIL_502\n:p=2\n:t=M\n:z=PLAY\n\
             @50 z=GRAVEYARD\n>TRIGGER 50 0\n\
             +70\n:p=2\n:t=S\n:CREATOR=50\n:CREATOR_DBID=126479\n:DISPLAYED_CREATOR=50\n:z=HAND\n\
             +71\n:p=2\n:t=S\n:CREATOR=52\n:CREATOR_DBID=125986\n:DISPLAYED_CREATOR=52\n:z=HAND\n\
             +73\n:p=2\n:t=S\n:CREATOR=50\n:CREATOR_DBID=125986\n:DISPLAYED_CREATOR=50\n:z=HAND\n.\n\
             >TRIGGER 51 0\n\
             +72\n:p=2\n:t=S\n:CREATOR=51\n:CREATOR_DBID=126479\n:DISPLAYED_CREATOR=51\n:z=HAND\n.",
        );
        assert_eq!(game.opp_hand_face(70).as_deref(), Some(CLOTHES));
        assert_eq!(game.opp_hand_face(71), None);
        assert_eq!(game.opp_hand_face(72), None);
        assert_eq!(game.opp_hand_face(73), None);
        game.feed("@70 DISPLAYED_CREATOR=52");
        assert_eq!(game.opp_hand_face(70), None);
    }
}
