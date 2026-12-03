use hm_contract::types::IcebeltDrawHint::{self, NonMinion, PairContainsNonMinion};
use hm_core::{
    log::power::PowerLogParser,
    test_support::{scenario, MapCardsDb},
    tracker::Tracker,
};

struct Game {
    parser: PowerLogParser,
    tracker: Tracker,
}

impl Game {
    fn new(source_tags: &str) -> Self {
        let cards = MapCardsDb::from_cards([
            scenario::card("CS2_182", 90, "MINION"),
            scenario::card("CS2_029", 315, "SPELL"),
        ]);
        let mut tracker = Tracker::new(Box::new(cards));
        let mut parser = PowerLogParser::new();
        for event in scenario::ranked_header(&mut parser) {
            tracker.on_power(&event);
        }
        let mut game = Self { parser, tracker };
        game.feed(&format!("@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n+110\n:p=2\n:z=DECK\n+111\n:p=2\n:z=DECK\n+90 BE_270\n:p=2\n:t=M\n:z=HAND\n{source_tags}\n>PLAY 90 0\n@90 z=PLAY\n>POWER 90 0"));
        game
    }

    fn feed(&mut self, log: &str) {
        scenario::power(&mut self.parser, &mut self.tracker, log, 1);
    }

    fn water(&mut self, id: i64, creator: i64) {
        self.feed(&format!(
            "+{id} CORE_CS2_033\n:p=2\n:t=M\n:CREATOR={creator}\n:z=PLAY"
        ));
    }

    fn hint(&self, id: i64) -> Option<IcebeltDrawHint> {
        self.tracker
            .opp_vm()
            .hand
            .iter()
            .find(|card| card.entity_id == id)?
            .icebelt_draw
    }
}

#[test]
fn two_hidden_draws_share_one_clue_until_a_face_is_public() {
    for (face, expected) in [("CS2_182", Some(NonMinion)), ("CS2_029", None)] {
        let mut game = Game::new("");
        game.feed("@110 z=HAND\n@111 z=HAND");
        game.water(121, 90);
        game.water(122, 90);
        game.feed(".\n.");
        assert_eq!(game.hint(110), Some(PairContainsNonMinion));
        assert_eq!(game.hint(111), Some(PairContainsNonMinion));
        game.feed(&format!("~110 {face}\n:p=2\n:z=HAND\n@110 z=PLAY"));
        assert_eq!(game.hint(111), expected);
    }
}

#[test]
fn interleaved_direct_summons_identify_both_hidden_draws() {
    for (extra_water, expected) in [(false, NonMinion), (true, PairContainsNonMinion)] {
        let mut game = Game::new("");
        game.feed("@110 z=HAND");
        game.water(121, 90);
        if extra_water {
            game.water(123, 90);
        }
        game.feed("@111 z=HAND");
        game.water(122, 90);
        assert_eq!(game.hint(110), None);
        assert_eq!(game.hint(111), None);
        game.feed(".\n.");
        assert_eq!(game.hint(110), Some(expected));
        assert_eq!(game.hint(111), Some(expected));
    }
}

#[test]
fn only_the_printed_battlecrys_own_summon_constrains_the_draws() {
    for (tags, creator, nested, expected) in [
        ("", 90, false, Some(NonMinion)),
        (":CRAFTABLE_SECOND_HALF_DBID=66858", 90, false, None),
        ("", 91, false, None),
        ("", 90, true, None),
    ] {
        let mut game = Game::new(tags);
        game.feed("@111 CARDTYPE=MINION");
        game.feed("@110 z=HAND");
        if nested {
            game.feed(">TRIGGER 91 0");
        }
        game.water(120, creator);
        if nested {
            game.feed(".");
        }
        game.feed("@111 z=HAND\n.\n.");
        assert_eq!(game.hint(110), expected);
        assert_eq!(game.hint(111), None);
    }
}
