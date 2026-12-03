use hm_contract::types::{CardLiteVM, CardQueryContext, EffectKind, MatchSide};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::{lines, named_card, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::{card_details::CardRelatedContext, Tracker};

const KAZAKUS: &str = "CAP_405";
const DESTRUCTION: &str = "CAP_405t1";
const SMUGGLING: &str = "CAP_405t3";
const PERJURY: &str = "CAP_405t7";
const TYRANNY: &str = "CAP_405t9";
const ARCHIVED_RECIPE: [(&str, i64); 2] = [(SMUGGLING, 132_843), (PERJURY, 132_851)];
const CURRENT_GRUELING_RECIPE: [(&str, i64); 2] = [(DESTRUCTION, 132_837), (TYRANNY, 132_848)];
const TRIALS: [(&str, i64, &str, i64); 3] = [
    ("CAP_405tb1", 132_829, "CAP_405tb1b", 0),
    ("CAP_405tb2", 132_830, "CAP_405tb2b", 1),
    ("CAP_405tb3", 132_831, "CAP_405tb3b", 4),
];

struct Game {
    parser: PowerLogParser,
    tracker: Tracker,
}

impl Game {
    fn new(mode: &str, format: &str, player: i64) -> Self {
        let spells =
            TRIALS
                .into_iter()
                .zip([7, 4, 0])
                .flat_map(|((face, dbf, duration, turns), cost)| {
                    let mut trial = named_card(cost, face, dbf, "SPELL");
                    if turns > 0 {
                        trial.mechanics = Some(vec!["OBJECTIVE".into()]);
                    }
                    [trial, named_card(cost, duration, dbf + 44, "SPELL")]
                });
        let components = ARCHIVED_RECIPE
            .into_iter()
            .chain(CURRENT_GRUELING_RECIPE)
            .map(|(id, dbf)| named_card(0, id, dbf, "SPELL"));
        let cards = MapCardsDb::from_cards(
            std::iter::once(named_card(3, KAZAKUS, 127_067, "MINION"))
                .chain(components)
                .chain(spells),
        );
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
        game.feed(&format!(
            "@1 TURN=6\n@{} CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION",
            player + 1
        ));
        game
    }

    fn feed(&mut self, text: &str) -> Vec<PowerEvent> {
        let events = lines(&mut self.parser, text);
        self.tracker.feed_power_events(&events, false, true);
        events
    }

    fn craft(&mut self, trial: i64, player: i64) {
        self.feed(&format!(
            ">PLAY 50 0\n@50 z=PLAY\n>POWER 50 0\n\
             +{trial}\n:p={player}\n:t=S\n:z=SETASIDE\n\
             @{trial} DISPLAYED_CREATOR=50\n@{trial} z=HAND\n.\n."
        ));
    }

    fn begin_trial(&mut self, entity: i64, face: &str, zone: &str, turns: i64) {
        let [first, second] = recipe(face).map(|(_, dbf)| dbf);
        self.feed(&format!(
            ">PLAY {entity} 0\n~{entity} {face}\n@{entity} CREATOR=50\n\
             @{entity} CREATOR_DBID=127067\n@{entity} MODULAR_ENTITY_PART_1={first}\n\
             @{entity} 472={second}\n@{entity} QUEST_PROGRESS_TOTAL={turns}\n@{entity} z={zone}"
        ));
    }

    fn detail(&self, card: &str, side: MatchSide, entity_id: Option<i64>) -> CardRelatedContext {
        self.tracker.card_related_context(
            card,
            Some(&CardQueryContext {
                side,
                entity_id,
                match_started_at: self
                    .tracker
                    .match_started_at()
                    .expect("the replay header started a match"),
            }),
        )
    }
}

fn ids(cards: &[CardLiteVM]) -> Vec<&str> {
    cards.iter().map(|card| card.card_id.as_str()).collect()
}

fn recipe(face: &str) -> [(&'static str, i64); 2] {
    if face == "CAP_405tb2" {
        CURRENT_GRUELING_RECIPE
    } else {
        ARCHIVED_RECIPE
    }
}

fn components(events: &[PowerEvent]) -> Vec<(i64, i64, &str)> {
    events
        .iter()
        .filter_map(|event| match event {
            PowerEvent::KazakusTrialComponentResolved {
                trial,
                controller,
                component_card_id,
                ..
            } => Some((*trial, *controller, component_card_id.as_str())),
            _ => None,
        })
        .collect()
}

fn part(entity: i64, card: &str, player: i64, trial: i64, trial_dbf: i64) -> String {
    format!("+{entity} {card}\n:p={player}\n:t=S\n:CREATOR={trial}\n:CREATOR_DBID={trial_dbf}\n:z=PLAY\n>POWER {entity} 0\n.")
}

#[test]
fn exact_trial_choices_and_completed_effects_stay_with_the_same_side_and_entity() {
    for (mode, format) in [
        ("GT_RANKED", "FT_STANDARD"),
        ("GT_RANKED", "FT_WILD"),
        ("GT_ARENA", "FT_WILD"),
        ("GT_UNDERGROUND_ARENA", "FT_WILD"),
    ] {
        for (side, player) in [(MatchSide::Me, 1), (MatchSide::Opp, 2)] {
            for (face, dbf, duration, turns) in TRIALS {
                let [first_id, second_id] = recipe(face).map(|(id, _)| id);
                let mut game = Game::new(mode, format, player);
                game.feed(&format!(
                    "+50 {KAZAKUS}\n:p={player}\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION"
                ));
                game.craft(60, player);
                assert!(game.detail(face, side, Some(60)).dynamic.is_none());
                assert!(game.detail(KAZAKUS, side, None).played_reveals.is_empty());

                let zone = if turns == 0 { "PLAY" } else { "SECRET" };
                game.begin_trial(60, face, zone, turns);
                if turns == 0 {
                    game.feed(">POWER 60 0");
                } else {
                    game.feed(".");
                    let ui = game.tracker.effects_vm().expect("a trial is active");
                    let effect = ui
                        .mine
                        .iter()
                        .chain(&ui.opp)
                        .find(|effect| effect.entity_id == Some(60))
                        .expect("the effects row belongs to this trial");
                    assert_eq!(
                        (effect.kind, effect.total),
                        (EffectKind::Objective, Some(turns))
                    );
                    let detail = game.detail(face, side, Some(60));
                    assert_eq!(
                        ids(&detail.dynamic.expect("the trial's parts are public").cards),
                        [duration, first_id, second_id]
                    );
                    assert!(detail.trigger_reveals.is_empty());
                    let other = if side == MatchSide::Me {
                        MatchSide::Opp
                    } else {
                        MatchSide::Me
                    };
                    assert!(game.detail(face, other, Some(60)).dynamic.is_none());
                    for elapsed in 1..turns {
                        let interim = game.feed(&format!(
                            "@1 TURN={}\n>TRIGGER 60 0\n@60 QUEST_PROGRESS={elapsed}\n.",
                            6 + 2 * elapsed
                        ));
                        assert!(components(&interim).is_empty());
                    }
                    game.feed(&format!(
                        "@1 TURN={}\n>TRIGGER 60 0\n@60 QUEST_PROGRESS={turns}",
                        6 + 2 * turns
                    ));
                }
                let first = game.feed(&part(71, first_id, player, 60, dbf));
                assert_eq!(components(&first), [(60, player, first_id)]);
                let end_play = if turns == 0 { "\n." } else { "" };
                let second = game.feed(&format!(
                    "{}\n@60 z=GRAVEYARD\n.{end_play}",
                    part(72, second_id, player, 60, dbf)
                ));
                assert_eq!(components(&second), [(60, player, second_id)]);
                if side == MatchSide::Opp {
                    let source = game.detail(KAZAKUS, side, None);
                    assert_eq!(ids(&source.played_reveals), [face]);
                    let trial = game.detail(face, side, None);
                    assert_eq!(
                        ids(&trial
                            .dynamic
                            .expect("the played trial keeps its recipe")
                            .cards),
                        [duration, first_id, second_id]
                    );
                    let actual = if turns == 0 {
                        trial.played_reveals
                    } else {
                        trial.trigger_reveals
                    };
                    assert_eq!(ids(&actual), [first_id, second_id]);
                }
            }
        }
    }
}

#[test]
fn foreign_countered_or_open_component_blocks_do_not_confirm_execution() {
    let mut game = Game::new("GT_RANKED", "FT_STANDARD", 2);
    game.feed("+50 CAP_405\n:p=2\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION");
    game.craft(60, 2);
    game.begin_trial(60, "CAP_405tb1", "PLAY", 0);
    game.feed(">POWER 60 0");
    let wrong_creator = game.feed(&part(71, SMUGGLING, 2, 59, 132_829));
    assert!(components(&wrong_creator).is_empty());
    let wrong_dbf = game.feed(&part(72, SMUGGLING, 2, 60, 132_831));
    assert!(components(&wrong_dbf).is_empty());
    let wrong_side = game.feed(&part(73, PERJURY, 1, 60, 132_829));
    assert!(components(&wrong_side).is_empty());
    let open = game
        .feed("+74 CAP_405t3\n:p=2\n:t=S\n:CREATOR=60\n:CREATOR_DBID=132829\n:z=PLAY\n>POWER 74 0");
    assert!(components(&open).is_empty());
    let counter = game.feed("@74 COUNTER=1\n.");
    assert!(components(&counter).is_empty());
}

#[test]
fn replaying_the_same_kazakus_keeps_the_first_trials_original_play() {
    let mut game = Game::new("GT_RANKED", "FT_STANDARD", 2);
    game.feed("+50 CAP_405\n:p=2\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION");
    game.craft(60, 2);
    game.feed("@50 z=HAND");
    game.craft(61, 2);

    game.begin_trial(60, "CAP_405tb2", "SECRET", 1);
    game.feed(".");
    let detail = game.detail(KAZAKUS, MatchSide::Opp, None);
    assert!(detail.played_reveals.is_empty());
    assert_eq!(ids(&detail.earlier_play_reveals), ["CAP_405tb2"]);

    game.begin_trial(61, "CAP_405tb3", "SECRET", 4);
    game.feed(".");
    let detail = game.detail(KAZAKUS, MatchSide::Opp, None);
    assert_eq!(ids(&detail.played_reveals), ["CAP_405tb3"]);
    assert_eq!(ids(&detail.earlier_play_reveals), ["CAP_405tb2"]);
}
