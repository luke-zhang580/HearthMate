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
    assert_eq!(
        faces(
            tracker
                .card_related_context("TOY_879t", Some(&context))
                .dynamic
        ),
        ["MIS_308", "MIS_308"],
    );
    assert!(tracker
        .dynamic_related_for("TOY_879t", MatchSide::Me, Some(100))
        .is_none());
    scenario::power(
        &mut parser,
        &mut tracker,
        "+110\n:t=S\n:p=2\n:COPIED_FROM_ENTITY_ID=100\n:z=HAND\n\
         +111 TOY_879t\n:t=S\n:p=2\n:z=HAND\n\
         @2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@1 TURN=9\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(
        faces(tracker.dynamic_related_for("TOY_879t", MatchSide::Opp, Some(110))),
        ["MIS_308", "MIS_308"],
    );
    assert!(tracker
        .dynamic_related_for("TOY_879t", MatchSide::Opp, Some(111))
        .is_none());
    scenario::power(
        &mut parser,
        &mut tracker,
        "~110 TOY_879t\n:t=S\n:p=2\n:z=HAND\n>PLAY 110 0\n@110 z=PLAY\n>POWER 110 0\n\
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
