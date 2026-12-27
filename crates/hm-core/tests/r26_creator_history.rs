//! R26 衍生与施放历史回归：卡扎库斯审判配方与结算、重新打包盒内随从与复制、瓶装荧光虫数量回溯、复制孢子公开召唤记忆、莱妮莎友方随从施法历史、艾泽拉斯的勇士分支减费与监狱公开衍生来源。

use hm_core::rules::RuleSet;
use std::path::Path;
use std::sync::OnceLock;

fn shared_rules() -> &'static RuleSet {
    static RULES: OnceLock<RuleSet> = OnceLock::new();
    RULES.get_or_init(|| {
        let rules = RuleSet::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"));
        assert!(rules.rule_data_issues().is_empty());
        rules
    })
}

mod kazakus_trials {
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
            let spells = TRIALS.into_iter().zip([7, 4, 0]).flat_map(
                |((face, dbf, duration, turns), cost)| {
                    let mut trial = named_card(cost, face, dbf, "SPELL");
                    if turns > 0 {
                        trial.mechanics = Some(vec!["OBJECTIVE".into()]);
                    }
                    [trial, named_card(cost, duration, dbf + 44, "SPELL")]
                },
            );
            let components = ARCHIVED_RECIPE
                .into_iter()
                .chain(CURRENT_GRUELING_RECIPE)
                .map(|(id, dbf)| named_card(0, id, dbf, "SPELL"));
            let cards = MapCardsDb::from_cards(
                std::iter::once(named_card(3, KAZAKUS, 127_067, "MINION"))
                    .chain([named_card(10, "JAIL_890", 127_155, "MINION")])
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

        fn detail(
            &self,
            card: &str,
            side: MatchSide,
            entity_id: Option<i64>,
        ) -> CardRelatedContext {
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

    const HISTORY: &str =
        "META_DATA - Meta=HISTORY_TARGET_DONT_DUPLICATE_UNTIL_END Data=0 InfoCount=1";

    #[test]
    fn perjury_tracks_each_confirmed_hand_target_once_across_formats() {
        for (mode, format) in [
            ("GT_RANKED", "FT_STANDARD"),
            ("GT_RANKED", "FT_WILD"),
            ("GT_ARENA", "FT_STANDARD"),
            ("GT_UNDERGROUND_ARENA", "FT_STANDARD"),
        ] {
            let mut game = Game::new(mode, format, 2);
            game.feed("+60 CAP_405tb3\n:p=2\n:t=S\n:z=SECRET\n+38\n:p=2\n:z=HAND\n+67\n:p=2\n:z=HAND\n+204 JAIL_890\n:p=1\n:t=M\n:z=HAND\n@204 p=2\n+39\n:p=2\n:z=HAND\n+40\n:p=1\n:z=HAND\n+41\n:p=2\n:z=DECK\n>TRIGGER 60 0");
            let start = part(213, PERJURY, 2, 60, 132_831);
            game.feed(start.trim_end_matches('.'));
            game.feed(&format!("{HISTORY}\nInfo[0] = 38\n{HISTORY}\nInfo[0] = 38\n{HISTORY}\nInfo[0] = 67\n{HISTORY}\nInfo[0] = [entityName=Card id=204 zone=HAND zonePos=5 cardId=JAIL_890 player=1]\n{HISTORY}\nInfo[0] = 40\n{HISTORY}\nInfo[0] = 41"));
            assert_eq!(game.tracker.opp_hand_cost_delta(38), None);
            let events = game.feed(".\n.");
            let receipt = events
                .iter()
                .find(|event| {
                    matches!(event,
                PowerEvent::KazakusTrialComponentResolved { discounted_hand_entities, .. }
                if discounted_hand_entities == &[38, 67, 204])
                })
                .expect("three independent targets");
            let saved = serde_json::to_string(receipt).unwrap();
            game.tracker
                .feed_power_events(&[serde_json::from_str(&saved).unwrap()], false, true);
            let hand = game.tracker.opp_vm().hand;
            for target in [38, 67, 204] {
                let card = hand.iter().find(|c| c.entity_id == target).unwrap();
                assert_eq!(card.cost_delta, Some(-2), "{mode} {target}");
                if target != 204 {
                    assert!(card.card_id.is_none());
                } else {
                    assert_eq!(card.cost, Some(8));
                }
            }
            game.feed("@204 COST=8");
            let hand = game.tracker.opp_vm().hand;
            assert_eq!(
                hand.iter().find(|c| c.entity_id == 204).unwrap().cost,
                Some(8)
            );
            assert_eq!(game.tracker.opp_hand_cost_delta(39), None);
            game.feed("@38 z=DECK\n@38 z=HAND\n@67 p=1\n@1 STEP=MAIN_ACTION");
            assert_eq!(game.tracker.opp_hand_cost_delta(38), None);
            assert_eq!(game.tracker.opp_hand_cost_delta(67), None);
            assert_eq!(game.tracker.opp_hand_cost_delta(204), Some(-2));
        }
    }

    #[test]
    fn perjury_ignores_unrelated_or_incomplete_history() {
        let mut game = Game::new("GT_RANKED", "FT_STANDARD", 2);
        game.feed("+60 CAP_405tb1\n:p=2\n:t=S\n:z=PLAY\n+38\n:p=2\n:z=HAND\n>POWER 60 0");
        for (entity, card, dbf, meta) in [
            (70, SMUGGLING, 132_829, HISTORY.to_owned()),
            (71, PERJURY, 132_830, HISTORY.to_owned()),
            (
                72,
                PERJURY,
                132_829,
                format!("{HISTORY}\n@38 ZONE_POSITION=1"),
            ),
            (
                73,
                PERJURY,
                132_829,
                HISTORY.replace("InfoCount=1", "InfoCount=2"),
            ),
            (74, PERJURY, 132_829, format!("@74 COUNTER=1\n{HISTORY}")),
        ] {
            let start = part(entity, card, 2, 60, dbf);
            let events = game.feed(&format!(
                "{}{meta}\nInfo[0] = 38\n.",
                start.trim_end_matches('.')
            ));
            assert_eq!(game.tracker.opp_hand_cost_delta(38), None, "{entity}");
            for event in events
                .iter()
                .filter(|e| matches!(e, PowerEvent::KazakusTrialComponentResolved { .. }))
            {
                let text = serde_json::to_string(event).unwrap();
                assert!(!text.contains("discountedHandEntities"));
                assert!(serde_json::from_str::<PowerEvent>(&text).is_ok());
            }
        }
    }

    #[test]
    fn exact_trial_choices_and_completed_effects_stay_with_the_same_side_and_entity() {
        for (side, player) in [(MatchSide::Me, 1), (MatchSide::Opp, 2)] {
            for (face, dbf, duration, turns) in TRIALS {
                let [first_id, second_id] = recipe(face).map(|(id, _)| id);
                let mut game = Game::new("GT_RANKED", "FT_WILD", player);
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
        let open = game.feed(
            "+74 CAP_405t3\n:p=2\n:t=S\n:CREATOR=60\n:CREATOR_DBID=132829\n:z=PLAY\n>POWER 74 0",
        );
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
}

mod repackage {
    use hm_contract::types::{DynamicRelatedVM, MatchSide};
    use hm_core::events::PowerEvent;
    use hm_core::log::power::PowerLogParser;
    use hm_core::test_support::{scenario, MapCardsDb};
    use hm_core::tracker::reconnect::{capture_reconnect_history, restore_reconnect_history};
    use hm_core::tracker::Tracker;

    fn start() -> (PowerLogParser, Tracker) {
        let cards = [
            ("TOY_879", 105_472, "SPELL"),
            ("TOY_879t", 108_611, "SPELL"),
            ("MIS_308", 108_980, "MINION"),
            ("VAC_332", 107_757, "MINION"),
            ("CS2_024", 662, "SPELL"),
        ]
        .map(|(id, dbf, kind)| scenario::card(id, dbf, kind));
        let mut parser = PowerLogParser::new();
        let mut tracker = Tracker::new(Box::new(MapCardsDb {
            alias_lookup: true,
            ..MapCardsDb::from_cards(cards)
        }))
        .with_now(Box::new(|| 36_000_000));
        tracker.feed_power_events(&scenario::ranked_header(&mut parser), false, true);
        tracker.on_power(&PowerEvent::GameMeta {
            build_number: Some(258_741),
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            scenario_id: None,
        });
        scenario::power(
            &mut parser,
            &mut tracker,
            "@1 STEP=BEGIN_MULLIGAN\n@1 STEP=MAIN_READY\n@1 TURN=8\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION",
            1,
        );
        (parser, tracker)
    }

    fn faces(vm: Option<DynamicRelatedVM>) -> Vec<String> {
        vm.expect("packed cards")
            .cards
            .into_iter()
            .map(|card| card.card_id)
            .collect()
    }

    #[test]
    fn box_reveals_public_contents_and_only_confirmed_hand_results() {
        let (mut parser, mut tracker) = start();
        let events = scenario::power(
            &mut parser,
            &mut tracker,
            "+21 MIS_308\n:t=M\n:p=1\n:z=PLAY\n+22 MIS_308\n:t=M\n:p=2\n:z=PLAY\n\
             +23 VAC_332\n:t=M\n:p=2\n:DORMANT=1\n:z=PLAY\n\
             +30 TOY_879\n:t=S\n:p=1\n:z=HAND\n>PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
             +100\n:p=2\n:z=DECK\n@100 DISPLAYED_CREATOR=30\n\
             ~100 TOY_879t\n:t=S\n:p=2\n:CREATOR=30\n:z=DECK\n\
             HIDE_ENTITY - Entity=100 tag=ZONE value=DECK\n\
             +101 MIS_308\n:t=M\n:p=2\n:CREATOR=30\n:z=SETASIDE\n@101 COPIED_FROM_ENTITY_ID=21\n@21 z=REMOVEDFROMGAME\n\
             +102 MIS_308\n:t=M\n:p=2\n:CREATOR=30\n:z=SETASIDE\n@102 COPIED_FROM_ENTITY_ID=22\n@22 z=REMOVEDFROMGAME\n\
             .\n@30 z=GRAVEYARD\n.\n@100 z=HAND\n@1 STEP=MAIN_ACTION",
            1,
        );
        assert!(events.iter().any(|event| matches!(event,
            PowerEvent::RepackagedBox { source: 30, source_controller: 1, entity: 100, controller: 2, contents, .. }
            if contents == &[(101, "MIS_308".into()), (102, "MIS_308".into())]
        )));
        let context = scenario::ctx(MatchSide::Opp, Some(100));
        assert!(
            tracker
                .card_related_context("TOY_879t", Some(&context))
                .dynamic
                .is_none(),
            "hidden opp hand slot 100 must NOT expose TOY_879t details before reveal"
        );
        assert_eq!(
            faces(tracker.dynamic_related_for("TOY_879t", MatchSide::Opp, Some(100))),
            ["MIS_308", "MIS_308"],
        );
        assert!(tracker
            .dynamic_related_for("TOY_879t", MatchSide::Me, Some(100))
            .is_none());
        let hidden_hand = tracker.opp_vm().hand;
        assert_eq!(
            hidden_hand
                .iter()
                .find(|row| row.entity_id == 100)
                .expect("100 in opp hand")
                .card_id,
            None,
            "hidden Repackaged Box 100 drawn into opp hand must NOT leak TOY_879t face"
        );
        scenario::power(
            &mut parser,
            &mut tracker,
            "+110\n:t=S\n:p=2\n:COPIED_FROM_ENTITY_ID=100\n:z=HAND\n\
             +111 TOY_879t\n:t=S\n:p=2\n:z=HAND\n\
             @2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@1 TURN=9\n@1 STEP=MAIN_ACTION",
            1,
        );
        let hidden_hand = tracker.opp_vm().hand;
        assert_eq!(
            hidden_hand
                .iter()
                .find(|row| row.entity_id == 100)
                .unwrap()
                .card_id,
            None
        );
        assert_eq!(
            hidden_hand
                .iter()
                .find(|row| row.entity_id == 110)
                .unwrap()
                .card_id,
            None,
            "hidden copy 110 of concealed box 100 must stay hidden before reveal"
        );
        assert!(
            tracker
                .dynamic_related_for("TOY_879t", MatchSide::Opp, Some(110))
                .is_none(),
            "hidden copy 110 must NOT link box contents before SHOW_ENTITY reveals it as TOY_879t"
        );
        assert!(tracker
            .dynamic_related_for("TOY_879t", MatchSide::Opp, Some(111))
            .is_none());
        scenario::power(
            &mut parser,
            &mut tracker,
            "~110 TOY_879t\n:t=S\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
            1,
        );
        assert_eq!(
            faces(tracker.dynamic_related_for("TOY_879t", MatchSide::Opp, Some(110))),
            ["MIS_308", "MIS_308"],
            "once 110 is publicly revealed as TOY_879t, its linked public box contents become available"
        );
        scenario::power(
            &mut parser,
            &mut tracker,
            ">PLAY 110 0\n@110 z=PLAY\n>POWER 110 0\n\
             +120\n:t=M\n:p=2\n:CREATOR=110\n:COPIED_FROM_ENTITY_ID=101\n:z=HAND\n\
             +121\n:t=M\n:p=2\n:CREATOR=110\n:COPIED_FROM_ENTITY_ID=23\n:z=HAND\n\
             +122 MIS_308\n:t=M\n:p=2\n:CREATOR=110\n:COPIED_FROM_ENTITY_ID=102\n:z=GRAVEYARD\n\
             .\n@110 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION",
            1,
        );
        let hand = tracker.opp_vm().hand;
        assert_eq!(
            hand.iter()
                .find(|row| row.entity_id == 120)
                .unwrap()
                .card_id
                .as_deref(),
            Some("MIS_308")
        );
        assert_eq!(
            hand.iter()
                .find(|row| row.entity_id == 121)
                .unwrap()
                .card_id,
            None
        );
        let played = scenario::ctx(MatchSide::Opp, None);
        assert_eq!(
            faces(
                tracker
                    .opponent_row_details("TOY_879t", Some(&played))
                    .dynamic
            ),
            ["MIS_308"]
        );
        scenario::power(
            &mut parser,
            &mut tracker,
            ">PLAY 100 0\n@100 z=PLAY\n>POWER 100 0\n\
             @101 z=HAND\n@102 z=GRAVEYARD\n.\n@100 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION",
            1,
        );
        assert_eq!(
            faces(
                tracker
                    .opponent_row_details("TOY_879t", Some(&played))
                    .dynamic
            ),
            ["MIS_308"]
        );
        scenario::power(
            &mut parser,
            &mut tracker,
            "!100 CS2_024\n:t=S\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
            1,
        );
        assert!(tracker
            .dynamic_related_for("TOY_879t", MatchSide::Opp, Some(100))
            .is_none());
    }

    #[test]
    fn played_row_uses_the_newest_physical_cast_and_boxes_keep_their_own_contents() {
        let (mut parser, mut tracker) = start();
        scenario::power(
            &mut parser,
            &mut tracker,
            "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
             +30 TOY_879\n:t=S\n:p=2\n:z=HAND\n\
             +21 MIS_308\n:t=M\n:p=1\n:z=PLAY\n\
             >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
             +100 TOY_879t\n:t=S\n:p=1\n:CREATOR=30\n:z=DECK\n\
             +101 MIS_308\n:t=M\n:p=1\n:CREATOR=30\n:COPIED_FROM_ENTITY_ID=21\n:z=SETASIDE\n@21 z=REMOVEDFROMGAME\n\
             .\n@30 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION",
            1,
        );
        let played = scenario::ctx(MatchSide::Opp, None);
        assert_eq!(
            faces(
                tracker
                    .opponent_row_details("TOY_879", Some(&played))
                    .dynamic
            ),
            ["MIS_308"]
        );
        scenario::power(
            &mut parser,
            &mut tracker,
            "@30 z=HAND\n+22 VAC_332\n:t=M\n:p=2\n:z=PLAY\n\
             >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
             +110 TOY_879t\n:t=S\n:p=1\n:CREATOR=30\n:z=DECK\n\
             +111 VAC_332\n:t=M\n:p=1\n:CREATOR=30\n:COPIED_FROM_ENTITY_ID=22\n:z=SETASIDE\n@22 z=REMOVEDFROMGAME\n\
             .\n@30 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION",
            1,
        );
        assert_eq!(
            faces(
                tracker
                    .opponent_row_details("TOY_879", Some(&played))
                    .dynamic
            ),
            ["VAC_332"]
        );
        assert_eq!(
            faces(tracker.dynamic_related_for("TOY_879t", MatchSide::Me, Some(100))),
            ["MIS_308"]
        );
        assert_eq!(
            faces(tracker.dynamic_related_for("TOY_879t", MatchSide::Me, Some(110))),
            ["VAC_332"]
        );

        let history = capture_reconnect_history(&tracker.cs);
        restore_reconnect_history(&mut tracker.cs, &history);
        assert!(tracker
            .dynamic_related_for("TOY_879t", MatchSide::Me, Some(100))
            .is_none());
        assert_eq!(
            faces(
                tracker
                    .opponent_row_details("TOY_879", Some(&played))
                    .dynamic
            ),
            ["VAC_332"]
        );
        scenario::power(
            &mut parser,
            &mut tracker,
            "~100 TOY_879t\n:t=S\n:p=1\n:z=DECK\n@1 STEP=MAIN_ACTION",
            1,
        );
        assert_eq!(
            faces(tracker.dynamic_related_for("TOY_879t", MatchSide::Me, Some(100))),
            ["MIS_308"]
        );
        assert!(tracker
            .dynamic_related_for("TOY_879t", MatchSide::Me, Some(110))
            .is_none());
    }
}

mod bottled_lightbugs {
    use hm_contract::types::{CardQueryContext, MatchSide};
    use hm_core::{
        events::PowerEvent,
        log::power::PowerLogParser,
        test_support::scenario::{self, named_card},
        tracker::Tracker,
    };

    const SWARM: &str = "WW_052";
    const LIGHTBUG: &str = "WW_052t";
    const BOTTLE: &str = "WW_052t2";
    const BOTTLE_ENTITY: i64 = 80;

    fn tracker() -> Tracker {
        scenario::empty(vec![
            named_card(5, SWARM, 101_110, "SPELL"),
            named_card(1, LIGHTBUG, 102_058, "MINION"),
            named_card(1, BOTTLE, 102_057, "SPELL"),
            named_card(2, "A", 20, "SPELL"),
        ])
    }

    fn note(t: &Tracker, entity: i64, side: MatchSide) -> Option<String> {
        t.card_related_context(
            BOTTLE,
            Some(&CardQueryContext {
                side,
                entity_id: Some(entity),
                match_started_at: t.match_started_at().expect("the scenario started a match"),
            }),
        )
        .condition_note?
        .raw
    }

    struct Cast<'a> {
        amount_tag: &'a str,
        close_spawn: bool,
        first_creator: i64,
        bottle_creator: i64,
        hidden: bool,
    }

    fn swarm(t: &mut Tracker, p: &mut PowerLogParser, owner: i64, case: Cast<'_>) {
        let face = if case.hidden { "" } else { BOTTLE };
        let close = if case.close_spawn {
            "SUB_SPELL_END\n"
        } else {
            ""
        };
        let body = format!(
            ">PLAY 35 0\n@35 z=PLAY\n>POWER 35 0\n\
             SUB_SPELL_START - SpellPrefabGUID=ReuseFX_Generic_OverrideSpawn_FlyIn_Super_Random_Quick:abcd Source=35 TargetCount=0\n\
             +70 {LIGHTBUG}\n:p={owner}\n:t=M\n:z=PLAY\n:CREATOR={}\n\
             +71 {LIGHTBUG}\n:p={owner}\n:t=M\n:z=PLAY\n:CREATOR=35\n\
             {close}+{BOTTLE_ENTITY} {face}\n:p={owner}\n:t=S\n:z=SETASIDE\n:CREATOR={}\n{}\n\
             SUB_SPELL_START - SpellPrefabGUID=ReuseFX_Holy_SpawnToHand_Hero_Super:abcd Source=0 TargetCount=1\n\
             Targets[0] = {BOTTLE_ENTITY}\n@{BOTTLE_ENTITY} z=HAND\nSUB_SPELL_END\n.\n.",
            case.first_creator, case.bottle_creator, case.amount_tag
        );
        scenario::power(p, t, &body, 1);
    }

    #[test]
    fn bottled_lightbugs_require_native_amount_or_the_same_completed_summon_batch() {
        for (name, amount, closed, bug_creator, bottle_creator, expected) in [
            (
                "native count",
                ":TAG_SCRIPT_DATA_NUM_1=5",
                true,
                35,
                35,
                Some("卡WW_052t × 5"),
            ),
            ("numeric zero", ":2=0", true, 35, 35, Some("卡WW_052t × 0")),
            ("completed summons", "", true, 35, 35, Some("卡WW_052t × 8")),
            ("other creator", "", true, 34, 35, None),
            ("unclosed summon effect", "", false, 35, 35, None),
            ("other bottle creator", "", true, 35, 36, None),
            (
                "malformed native count",
                ":TAG_SCRIPT_DATA_NUM_1=oops",
                true,
                35,
                35,
                None,
            ),
        ] {
            for (owner, side) in [(1, MatchSide::Me), (2, MatchSide::Opp)] {
                let mut t = tracker();
                let mut p = scenario::game(&mut t, &format!("35:{SWARM}:{owner}:HAND"));
                swarm(
                    &mut t,
                    &mut p,
                    owner,
                    Cast {
                        amount_tag: amount,
                        close_spawn: closed,
                        first_creator: bug_creator,
                        bottle_creator,
                        hidden: owner == 2,
                    },
                );
                assert_eq!(
                    note(&t, BOTTLE_ENTITY, side).as_deref(),
                    expected,
                    "{name} {side:?}"
                );
                if owner == 2 {
                    let hand = t.opp_vm().hand;
                    let projected = hand
                        .iter()
                        .find(|card| card.entity_id == BOTTLE_ENTITY)
                        .expect("the generated bottle entered the opponent's hand");
                    assert_eq!(
                        projected.card_id.as_deref(),
                        (bottle_creator == 35).then_some(BOTTLE),
                        "{name}"
                    );
                    if name == "completed summons" {
                        scenario::power(&mut p, &mut t, "@80 TAG_SCRIPT_DATA_NUM_1=6", 1);
                        assert_eq!(
                            note(&t, BOTTLE_ENTITY, side).as_deref(),
                            Some("卡WW_052t × 6")
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn changing_identity_clears_the_previous_bottle_count() {
        let mut t = tracker();
        let mut p = scenario::game(&mut t, "80:WW_052t2:1:HAND 81:WW_052t2:1:HAND");
        let detail = |t: &Tracker, entity| note(t, entity, MatchSide::Me);
        scenario::power(&mut p, &mut t, "@80 TAG_SCRIPT_DATA_NUM_1=4\n@81 2=6", 1);
        assert_eq!(detail(&t, 80).as_deref(), Some("卡WW_052t × 4"));
        assert_eq!(detail(&t, 81).as_deref(), Some("卡WW_052t × 6"));
        scenario::power(&mut p, &mut t, "!80 A\n:p=1\n:t=S\n:z=HAND\n@1 TURN=4", 1);
        scenario::power(
            &mut p,
            &mut t,
            "!80 WW_052t2\n:p=1\n:t=S\n:z=HAND\n@1 TURN=5",
            1,
        );
        assert_eq!(detail(&t, 80), None);
        assert_eq!(detail(&t, 81).as_deref(), Some("卡WW_052t × 6"));
        scenario::power(&mut p, &mut t, "@80 TAG_SCRIPT_DATA_NUM_1=9", 1);
        assert_eq!(detail(&t, 80).as_deref(), Some("卡WW_052t × 9"));
        scenario::power(&mut p, &mut t, "!81 A\n:p=1\n:t=S\n:z=HAND\n@1 TURN=6", 1);
        scenario::power(
            &mut p,
            &mut t,
            "!81 WW_052t2\n:p=1\n:t=S\n:z=HAND\n:2=7\n@1 TURN=7",
            1,
        );
        assert_eq!(detail(&t, 81).as_deref(), Some("卡WW_052t × 7"));
    }

    #[test]
    fn reconnect_requires_the_bottles_contents_to_be_observed_again() {
        let mut t = tracker();
        let mut p = scenario::game(&mut t, "80:WW_052t2:1:HAND 81:WW_052t2:1:HAND");
        scenario::power(&mut p, &mut t, "@80 TAG_SCRIPT_DATA_NUM_1=5\n@81 2=6", 1);
        assert_eq!(
            note(&t, 80, MatchSide::Me).as_deref(),
            Some("卡WW_052t × 5")
        );
        let mut snapshot = PowerLogParser::new();
        let observed = scenario::power(
            &mut snapshot,
            &mut t,
            "CREATE_GAME\nGameEntity EntityID=1\n:TURN=3\n:STEP=MAIN_ACTION\n\
             Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=1]\n:p=1\n:CURRENT_PLAYER=1\n\
             Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=2]\n:p=2\n:CURRENT_PLAYER=0\n\
             +80 WW_052t2\n:p=1\n:t=S\n:z=HAND\n\
             +81 WW_052t2\n:p=1\n:t=S\n:z=HAND\n:TAG_SCRIPT_DATA_NUM_1=4\n@1 STEP=MAIN_ACTION",
            1,
        );
        assert!(observed.iter().any(|event| matches!(
            event,
            PowerEvent::GameStart {
                reconnect: Some(true),
                ..
            }
        )));
        assert_eq!(note(&t, 80, MatchSide::Me), None);
        assert_eq!(
            note(&t, 81, MatchSide::Me).as_deref(),
            Some("卡WW_052t × 4")
        );
    }
}

mod replicating_spores {
    use hm_contract::types::{CardQueryContext, MatchSide};
    use hm_core::{
        log::power::PowerLogParser,
        test_support::scenario::{self, named_card},
        tracker::Tracker,
    };

    const SPORE: &str = "GDB_234t";
    const DREADWING: &str = "EDR_572";
    const DOOMGUARD: &str = "EX1_310";
    const GRIZZLY: &str = "GIL_623";

    fn tracker() -> Tracker {
        scenario::empty(vec![
            named_card(5, SPORE, 111_919, "SPELL"),
            named_card(5, DREADWING, 116_673, "MINION"),
            named_card(5, DOOMGUARD, 631, "MINION"),
            named_card(5, GRIZZLY, 47_346, "MINION"),
            named_card(6, "GDB_234", 110_921, "MINION"),
        ])
    }

    fn remembered(tracker: &Tracker, entity: i64, side: MatchSide) -> Vec<String> {
        let query = CardQueryContext {
            side,
            entity_id: Some(entity),
            match_started_at: tracker
                .match_started_at()
                .expect("the scenario started a match"),
        };
        tracker
            .card_related_context(SPORE, Some(&query))
            .condition
            .into_iter()
            .flat_map(|pool| pool.cards)
            .map(|card| card.card_id)
            .collect()
    }

    #[test]
    fn replicating_spores_remember_each_sides_public_summons() {
        let mut tracker = tracker();
        let mut parser = scenario::game(
            &mut tracker,
            "35:GDB_234t:1:HAND 36:GDB_234t:1:HAND 80:GDB_234t:1:HAND 81:GDB_234t:2:HAND",
        );
        assert!(remembered(&tracker, 80, MatchSide::Me).is_empty());
        scenario::power(
            &mut parser,
            &mut tracker,
            ">PLAY 35 0\n@35 z=PLAY\n>POWER 35 0\n+90 EDR_572\n:p=1\n:t=M\n:z=PLAY\n:CREATOR=35\n.\n.",
            1,
        );
        assert_eq!(remembered(&tracker, 80, MatchSide::Me), [DREADWING]);
        assert!(remembered(&tracker, 81, MatchSide::Opp).is_empty());
        scenario::power(
            &mut parser,
            &mut tracker,
            ">PLAY 36 0\n@36 z=PLAY\n>POWER 36 0\n\
             +91 EX1_310\n:p=1\n:t=M\n:z=PLAY\n:CREATOR=36\n\
             +92 EDR_572\n:p=1\n:t=M\n:z=SETASIDE\n:CREATOR=36\n@92 z=PLAY\n.\n.",
            1,
        );
        assert_eq!(
            remembered(&tracker, 80, MatchSide::Me),
            [DREADWING, DOOMGUARD]
        );
    }

    #[test]
    fn repeats_count_within_one_resolution_and_survive_board_changes_and_reconnect() {
        let mut tracker = tracker();
        let mut parser = scenario::game(
            &mut tracker,
            "35:GDB_234t:1:HAND 36:GDB_234t:1:HAND 37:GDB_234t:1:HAND 80:GDB_234t:1:HAND",
        );
        scenario::power(
            &mut parser,
            &mut tracker,
            ">PLAY 35 0\n@35 z=PLAY\n>POWER 35 0\n\
             +90 EDR_572\n:p=1\n:t=M\n:z=PLAY\n:CREATOR=35\n\
             !90 GIL_623\n:p=1\n:t=M\n:z=PLAY\n:DISPLAYED_CREATOR=40\n.\n.",
            1,
        );
        assert_eq!(remembered(&tracker, 80, MatchSide::Me), [DREADWING]);
        scenario::power(
            &mut parser,
            &mut tracker,
            ">PLAY 36 0\n@36 z=PLAY\n>POWER 36 0\n\
             +91 EDR_572\n:p=1\n:t=M\n:z=PLAY\n:CREATOR=36\n\
             +92 EDR_572\n:p=1\n:t=M\n:z=PLAY\n:CREATOR=36\n.\n.\n\
             >PLAY 37 0\n@37 z=PLAY\n>POWER 37 0\n\
             +93 EDR_572\n:p=1\n:t=M\n:z=PLAY\n:CREATOR=37\n.\n.",
            1,
        );
        assert_eq!(remembered(&tracker, 80, MatchSide::Me), [DREADWING; 2]);

        let mut snapshot = PowerLogParser::new();
        let observed = scenario::power(
            &mut snapshot,
            &mut tracker,
            "CREATE_GAME\nGameEntity EntityID=1\n:TURN=3\n:STEP=MAIN_ACTION\n\
             Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=1]\n:p=1\n:CURRENT_PLAYER=1\n\
             Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=2]\n:p=2\n:CURRENT_PLAYER=0\n\
             +80 GDB_234t\n:p=1\n:t=S\n:z=HAND\n@1 STEP=MAIN_ACTION",
            1,
        );
        assert!(observed.iter().any(|event| matches!(
            event,
            hm_core::events::PowerEvent::GameStart {
                reconnect: Some(true),
                ..
            }
        )));
        assert_eq!(remembered(&tracker, 80, MatchSide::Me), [DREADWING; 2]);
    }

    #[test]
    fn only_new_minions_of_the_exact_completed_spore_count() {
        let mut tracker = tracker();
        let mut parser = scenario::game(
            &mut tracker,
            "40:GDB_234:2:HAND 42:GDB_234t:2:HAND 80:GDB_234t:1:HAND 81:GDB_234t:2:HAND 90:GIL_623:2:SETASIDE",
        );
        scenario::power(
            &mut parser,
            &mut tracker,
            ">PLAY 40 0\n@40 z=PLAY\n>POWER 40 0\n\
             +41 GDB_234t\n:p=2\n:t=S\n:z=PLAY\n:CREATOR=40\n>POWER 41 0\n\
             @90 CREATOR=41\n@90 z=PLAY\n\
             +92 GIL_623\n:p=1\n:t=M\n:z=PLAY\n:CREATOR=41\n\
             +93 GIL_623\n:p=2\n:t=M\n:z=PLAY\n:CREATOR=40\n\
             +94 GIL_623\n:p=2\n:t=M\n:z=PLAY\n:CREATOR=41\n:DISPLAYED_CREATOR=40\n\
             +95 EX1_310\n:p=2\n:t=M\n:z=PLAY\n@95 CREATOR=41",
            1,
        );
        assert!(remembered(&tracker, 81, MatchSide::Opp).is_empty());
        scenario::power(&mut parser, &mut tracker, ".\n.\n.", 1);
        assert_eq!(remembered(&tracker, 81, MatchSide::Opp), [DOOMGUARD]);
        assert!(remembered(&tracker, 80, MatchSide::Me).is_empty());

        scenario::power(
            &mut parser,
            &mut tracker,
            ">PLAY 42 0\n@42 z=PLAY\n>POWER 42 0\n\
             +96 GIL_623\n:p=2\n:t=M\n:z=PLAY\n:CREATOR=42\n@42 COUNTER=1\n.\n.",
            1,
        );
        assert_eq!(remembered(&tracker, 81, MatchSide::Opp), [DOOMGUARD]);
    }
}

mod lynessa_history {
    use super::shared_rules;
    use hm_contract::types::{MatchSide, PoolSource};
    use hm_core::events::PowerEvent;
    use hm_core::log::power::PowerLogParser;
    use hm_core::test_support::scenario::{ctx, lines, named_card, ranked_header};
    use hm_core::test_support::MapCardsDb;
    use hm_core::tracker::Tracker;

    const LYNESSA: &str = "LOOT_216";

    fn start(synthesized: bool) -> (Tracker, PowerLogParser) {
        let db = MapCardsDb::from_cards([
            named_card(7, LYNESSA, 45_539, "MINION"),
            named_card(2, "BT_025", 56_555, "SPELL"),
            named_card(2, "BT_292", 57_546, "SPELL"),
            named_card(2, "SW_316", 64_525, "SPELL"),
            named_card(9, "BT_024", 56_554, "SPELL"),
            named_card(1, "CS2_087", 70, "SPELL"),
        ]);
        let mut tracker = Tracker::new(Box::new(db))
            .with_rules(Box::new(shared_rules().clone()))
            .with_now(Box::new(|| 36_000_000));
        let mut parser = PowerLogParser::new();
        let mut header = ranked_header(&mut parser);
        if synthesized {
            let synthesized = header
                .iter_mut()
                .find_map(|event| match event {
                    PowerEvent::GameStart { synthesized, .. } => Some(synthesized),
                    _ => None,
                })
                .expect("game start");
            *synthesized = Some(true);
        }
        header.push(PowerEvent::GameMeta {
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            build_number: Some(258_741),
            scenario_id: None,
        });
        tracker.feed_power_events(&header, false, true);
        feed(
            &mut tracker,
            &mut parser,
            "+4 HERO_04\n:p=1\n:t=H\n:z=PLAY\n+5 HERO_04\n:p=2\n:t=H\n:z=PLAY\n\
             @2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n+22 CS2_101t\n:p=1\n:t=M\n:z=PLAY\n\
             +23 CS2_101t\n:p=2\n:t=M\n:z=PLAY\n@1 TURN=5\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
             +80 BT_292\n:p=1\n:t=S\n:z=HAND\n+81 LOOT_216\n:p=1\n:t=M\n:z=HAND\n\
             +83 LOOT_216\n:p=2\n:t=M\n:z=HAND\n+84 LOOT_216\n:p=2\n:t=M\n:z=HAND\n\
             @83 ZONE_POSITION=1\n@84 ZONE_POSITION=2",
        );
        (tracker, parser)
    }

    fn feed(tracker: &mut Tracker, parser: &mut PowerLogParser, log: &str) {
        tracker.feed_power_events(&lines(parser, log), false, true);
    }

    fn casts(tracker: &Tracker, side: MatchSide, entity: Option<i64>) -> Option<Vec<String>> {
        let query = ctx(side, entity);
        let detail = if side == MatchSide::Opp && entity.is_none() {
            tracker.opponent_row_details(LYNESSA, Some(&query))
        } else {
            tracker.card_related_context(LYNESSA, Some(&query))
        };
        let pool = detail.dynamic?;
        assert_eq!(pool.pool_source, Some(PoolSource::Cast));
        Some(pool.cards.into_iter().map(|card| card.card_id).collect())
    }

    #[test]
    fn lynessa_counts_only_successful_manual_friendly_minion_casts_for_that_side() {
        let (mut tracker, mut parser) = start(false);
        feed(
            &mut tracker,
            &mut parser,
            ">PLAY 80 22\n@80 z=PLAY\n@80 z=GRAVEYARD\n.\n@1 TURN=6\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
             +70 BT_025\n:p=2\n:t=S\n:z=HAND\n>PLAY 70 0\n@70 z=PLAY\n@70 CARD_TARGET=23",
        );
        assert!(casts(&tracker, MatchSide::Opp, Some(83)).is_none_or(|cards| cards.is_empty()));
        feed(
            &mut tracker,
            &mut parser,
            "@70 z=GRAVEYARD\n.\n\
             +71 BT_025\n:p=2\n:t=S\n:z=HAND\n>PLAY 71 23\n@71 z=PLAY\n@71 z=GRAVEYARD\n.\n\
             +72 BT_292\n:p=2\n:t=S\n:z=HAND\n>PLAY 72 22\n@72 z=PLAY\n@72 z=GRAVEYARD\n.\n\
             +73 SW_316\n:p=2\n:t=S\n:z=HAND\n>PLAY 73 23\n@73 z=PLAY\n@73 COUNTER=1\n@73 z=GRAVEYARD\n.\n\
             +74 BT_024\n:p=2\n:t=S\n:z=HAND\n>PLAY 74 5\n@74 z=PLAY\n@74 z=GRAVEYARD\n.\n\
             +90 CS2_087\n:p=2\n:t=S\n:z=DECK\n>TRIGGER 23 0\n>POWER 90 23\n@90 z=PLAY\n@90 z=GRAVEYARD\n.\n.",
        );
        assert_eq!(
            casts(&tracker, MatchSide::Me, Some(81)).expect("own cast"),
            ["BT_292"]
        );
        assert_eq!(
            casts(&tracker, MatchSide::Opp, Some(83)).expect("enemy casts"),
            ["BT_025", "BT_025"]
        );
        feed(
            &mut tracker,
            &mut parser,
            ">PLAY 83 0\n@83 z=PLAY\n>POWER 83 0\n+91 BT_025\n:p=2\n:t=S\n:z=CREATED\n\
             >POWER 91 83\n@91 z=PLAY\n@91 z=GRAVEYARD\n.\n.\n.\n\
             +76 CS2_087\n:p=2\n:t=S\n:z=HAND\n>PLAY 76 23\n@76 z=PLAY\n@76 z=GRAVEYARD\n.",
        );
        assert_eq!(
            casts(&tracker, MatchSide::Opp, None).expect("first played row"),
            ["BT_025", "BT_025"]
        );
        assert_eq!(
            casts(&tracker, MatchSide::Opp, Some(84)).expect("current hand copy"),
            ["BT_025", "BT_025", "CS2_087"]
        );
        feed(&mut tracker, &mut parser, ">PLAY 84 0\n@84 z=PLAY\n.");
        assert_eq!(
            casts(&tracker, MatchSide::Opp, None).expect("second played row"),
            ["BT_025", "BT_025", "CS2_087"]
        );
    }

    #[test]
    fn lynessa_hides_incomplete_history_instead_of_guessing_occurrences() {
        for synthesized in [false, true] {
            let (mut tracker, mut parser) = start(synthesized);
            feed(
                &mut tracker,
                &mut parser,
                ">PLAY 80 22\n@80 z=PLAY\n@80 z=GRAVEYARD\n.",
            );
            if !synthesized {
                assert_eq!(
                    casts(&tracker, MatchSide::Me, Some(81)).expect("known cast"),
                    ["BT_292"]
                );
                // 已知一张同名法术满足条件，不能推断另一张目标未知的施放。
                feed(
                    &mut tracker,
                    &mut parser,
                    "+82 BT_292\n:p=1\n:t=S\n:z=HAND\n>PLAY 82 122\n@82 z=PLAY\n@82 z=GRAVEYARD\n.",
                );
            }
            assert!(casts(&tracker, MatchSide::Me, Some(81)).is_none());
        }
    }
}

mod champions_of_azeroth {
    use super::shared_rules;
    use hm_contract::types::{CardQueryContext, MatchSide};
    use hm_core::events::PowerEvent;
    use hm_core::log::power::PowerLogParser;
    use hm_core::test_support::scenario::{lines, named_card, ranked_header};
    use hm_core::test_support::MapCardsDb;
    use hm_core::tracker::Tracker;

    const CHAMPIONS: &str = "WON_113";
    const ALLIANCE: [&str; 5] = ["AT_072", "EX1_350", "EX1_383", "EX1_559", "LOE_077"];
    const HORDE: [&str; 5] = ["BAR_080", "EX1_016", "EX1_110", "EX1_414", "RLK_593"];

    fn check_champions(mut tracker: Tracker, game: &str, format: &str, source: &str) {
        let mut parser = PowerLogParser::new();
        let mut header = ranked_header(&mut parser);
        header.push(PowerEvent::GameMeta {
            game_type: Some(game.into()),
            format_type: Some(format.into()),
            build_number: Some(258_741),
            scenario_id: None,
        });
        tracker.feed_power_events(&header, false, true);
        let (actor, branch_open, branch_close) = if source == CHAMPIONS {
            (80, String::new(), "")
        } else {
            (
                81,
                format!("+81 {source}\n:p=2\n:t=S\n:CREATOR=80\n:z=SETASIDE\n>POWER 81 0\n"),
                ".\n",
            )
        };
        let (real, printed) = if source == "WON_113b" {
            ("BAR_080", 5)
        } else {
            ("LOE_077", 3)
        };
        let play = format!(
            "+4 HERO_08\n:p=1\n:t=H\n:z=PLAY\n+5 HERO_09\n:p=2\n:t=H\n:z=PLAY\n\
             @2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n@1 TURN=9\n@3 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
             +92 {real}\n:p=2\n:t=M\n:z=HAND\n+80 {CHAMPIONS}\n:p=2\n:t=S\n:z=HAND\n\
             >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n{branch_open}\
             +90\n:p=2\n:t=M\n:z=SETASIDE\n@90 CREATOR={actor}\n@90 DISPLAYED_CREATOR={actor}\n@90 z=HAND\n\
             {branch_close}.\n@80 z=GRAVEYARD\n.\n@90 ZONE_POSITION=2",
        );
        tracker.feed_power_events(&lines(&mut parser, &play), false, true);
        let hand = tracker.opp_vm().hand;
        let gained = hand
            .iter()
            .find(|row| row.entity_id == 90)
            .expect("added card");
        assert!(gained.card_id.is_none());
        assert_eq!(gained.creator_card_id.as_deref(), Some(source));
        assert_eq!(gained.cost_delta, Some(-2));
        assert_eq!(
            hand.iter()
                .find(|row| row.entity_id == 92)
                .expect("original copy")
                .cost,
            Some(printed)
        );

        let query = CardQueryContext {
            side: MatchSide::Opp,
            entity_id: Some(90),
            match_started_at: tracker.match_started_at().expect("active match"),
        };
        let related = tracker
            .card_related_context(source, Some(&query))
            .dynamic
            .expect("fixed pool");
        let mut actual: Vec<_> = related
            .cards
            .iter()
            .map(|card| card.card_id.as_str())
            .collect();
        actual.sort_unstable();
        let mut expected = match source {
            "WON_113a" => ALLIANCE.to_vec(),
            "WON_113b" => HORDE.to_vec(),
            _ => ALLIANCE.into_iter().chain(HORDE).collect(),
        };
        expected.sort_unstable();
        assert_eq!(actual, expected);
        assert!(related
            .cards
            .iter()
            .all(|card| card.generation_discount == Some(2)));

        let reveal = format!("~90 {real}\n:p=2\n:t=M\n:z=HAND\n@90 ZONE_POSITION=2");
        tracker.feed_power_events(&lines(&mut parser, &reveal), false, true);
        let read_cost = |tracker: &Tracker| {
            tracker
                .opp_vm()
                .hand
                .into_iter()
                .find(|row| row.entity_id == 90)
                .expect("revealed copy")
                .cost
        };
        assert_eq!(read_cost(&tracker), Some(printed - 2));
        tracker.feed_power_events(&lines(&mut parser, "@90 COST=0"), false, true);
        assert_eq!(read_cost(&tracker), Some(0));
    }

    #[test]
    fn champions_each_branch_has_five_fixed_results_and_only_new_cards_get_discount() {
        let rules = shared_rules();
        for source in [CHAMPIONS, "WON_113a", "WON_113b"] {
            let minion = |(ix, id): (usize, &str)| {
                let cost = match id {
                    "LOE_077" => 3,
                    "BAR_080" => 5,
                    _ => 7,
                };
                named_card(cost, id, 1000 + ix as i64, "MINION")
            };
            let db = MapCardsDb::from_cards(
                ALLIANCE
                    .into_iter()
                    .chain(HORDE)
                    .enumerate()
                    .map(minion)
                    .chain([
                        named_card(4, CHAMPIONS, 102_657, "SPELL"),
                        named_card(4, "WON_113a", 118_312, "SPELL"),
                        named_card(4, "WON_113b", 118_313, "SPELL"),
                    ]),
            );
            let tracker = Tracker::new(Box::new(db))
                .with_rules(Box::new(rules.clone()))
                .with_now(Box::new(|| 36_000_000));
            check_champions(tracker, "GT_RANKED", "FT_WILD", source);
        }
    }
}

mod jail_public_creators {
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
        let mut game = Game::new("GT_RANKED", "FT_WILD");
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
