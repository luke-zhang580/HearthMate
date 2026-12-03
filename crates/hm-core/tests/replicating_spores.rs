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
