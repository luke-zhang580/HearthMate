//! Controlled Power.log scenarios for the persistent reduction from BE_EVENT_108.

use hm_contract::types::{DeckKnownCardVM, MatchSide};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{lines, named_card, parse, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::Path;

const WHISPERS: &str = "BE_EVENT_108";

fn tracker() -> Tracker {
    let cards = MapCardsDb::from_cards([
        named_card(4, WHISPERS, 132_536, "SPELL"),
        named_card(9, "BE_009", 132_547, "MINION"),
        named_card(10, "BE_013", 132_339, "MINION"),
        named_card(15, "BE_017", 128_389, "MINION"),
        named_card(9, "BE_784", 131_851, "MINION"),
        named_card(4, "BE_703", 129_945, "MINION"),
    ]);
    let rules = RuleSet::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"));
    Tracker::new(Box::new(cards))
        .with_rules(Box::new(rules))
        .with_now(Box::new(|| 36_000_000))
}

fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) -> Vec<PowerEvent> {
    let events = lines(p, text);
    t.feed_power_events(&events, false, true);
    events
}

fn begin(t: &mut Tracker) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut p), false, true);
    log(
        t,
        &mut p,
        "@1 STEP=MAIN_READY\n@1 TURN=5\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION",
    );
    p
}

fn own_hand_cost(t: &Tracker, entity: i64) -> (Option<i64>, Option<i64>) {
    let card = t
        .deck_vm()
        .and_then(|deck| deck.hand)
        .unwrap_or_default()
        .into_iter()
        .find(|card| card.entity_id == entity)
        .expect("known own hand entity");
    (card.cost, card.base_cost)
}

fn opp_hand_cost(t: &Tracker, entity: i64) -> (Option<String>, Option<i64>, Option<i64>) {
    let card = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|card| card.entity_id == entity)
        .expect("opponent hand entity");
    (card.card_id, card.cost, card.cost_delta)
}

fn known_deck_cost(t: &Tracker, side: MatchSide, entity: i64) -> Option<i64> {
    let rows: Vec<DeckKnownCardVM> = match side {
        MatchSide::Me => {
            let deck = t.deck_vm().expect("active deck view");
            [
                deck.top_known,
                deck.bottom_known,
                deck.other_known.unwrap_or_default(),
            ]
            .concat()
        }
        MatchSide::Opp => t.opp_vm().deck_known,
    };
    rows.into_iter()
        .find(|card| card.entity_id == Some(entity))
        .map(|card| card.cost)
}

#[test]
fn resolved_costs_follow_the_casting_side_and_later_draws() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    log(
        &mut t,
        &mut p,
        "+20 BE_009\n:p=1\n:t=M\n:z=HAND\n\
         +21\n:p=1\n:t=M\n:z=DECK\n\
         +22\n:p=1\n:t=M\n:z=DECK\n\
         +23 BE_703\n:p=1\n:t=M\n:z=HAND\n\
         +30\n:p=2\n:t=M\n:z=HAND\n\
         +31\n:p=2\n:t=M\n:z=DECK\n\
         +32\n:p=2\n:t=M\n:z=HAND\n\
         +60 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n\
         +61\n:p=2\n:t=S\n:z=HAND\n\
         ~21 BE_013\n~30 BE_017\n~31 BE_784\n@1 STEP=MAIN_ACTION",
    );
    log(&mut t, &mut p, ">PLAY 60 0\n@60 z=PLAY\n>POWER 60 0");
    assert_eq!(own_hand_cost(&t, 20), (Some(9), None));
    log(&mut t, &mut p, ".\n.\n@60 z=GRAVEYARD");
    assert_eq!(own_hand_cost(&t, 20), (Some(7), Some(9)));
    assert_eq!(own_hand_cost(&t, 23), (Some(4), None));
    assert_eq!(known_deck_cost(&t, MatchSide::Me, 21), Some(8));
    assert_eq!(known_deck_cost(&t, MatchSide::Me, 22), None);
    assert_eq!(
        opp_hand_cost(&t, 30),
        (Some("BE_017".into()), Some(15), None)
    );
    assert_eq!(known_deck_cost(&t, MatchSide::Opp, 31), Some(9));

    log(
        &mut t,
        &mut p,
        "~22 BE_013\n@22 z=HAND\n@60 z=HAND\n\
         >PLAY 60 0\n@60 z=PLAY\n>POWER 60 0\n.\n.\n@60 z=GRAVEYARD",
    );
    assert_eq!(own_hand_cost(&t, 20), (Some(5), Some(9)));
    assert_eq!(own_hand_cost(&t, 22), (Some(6), Some(10)));
    assert_eq!(known_deck_cost(&t, MatchSide::Me, 21), Some(6));

    log(
        &mut t,
        &mut p,
        "@1 TURN=6\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
         >PLAY 61 0\n~61 BE_EVENT_108\n@61 z=PLAY\n>POWER 61 0\n.\n.\n@61 z=GRAVEYARD",
    );
    assert_eq!(own_hand_cost(&t, 20), (Some(5), Some(9)));
    assert_eq!(
        opp_hand_cost(&t, 30),
        (Some("BE_017".into()), Some(13), Some(-2))
    );
    assert_eq!(opp_hand_cost(&t, 32), (None, None, None));
    assert_eq!(known_deck_cost(&t, MatchSide::Opp, 31), Some(7));
    log(&mut t, &mut p, "@31 z=HAND");
    assert_eq!(
        opp_hand_cost(&t, 31),
        (Some("BE_784".into()), Some(7), Some(-2))
    );
    assert_eq!(known_deck_cost(&t, MatchSide::Opp, 31), None);

    log(
        &mut t,
        &mut p,
        ">POWER 60 0\n.\n>POWER 60 0\n.\n>POWER 60 0\n.",
    );
    assert_eq!(own_hand_cost(&t, 20), (Some(0), Some(9)));
}

#[test]
fn explicit_cost_during_and_after_resolution_has_priority() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    log(
        &mut t,
        &mut p,
        "+20 BE_013\n:p=1\n:t=M\n:z=HAND\n\
         +21\n:p=1\n:t=M\n:z=DECK\n\
         +30\n:p=2\n:t=M\n:z=HAND\n\
         +60 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n\
         +61 BE_EVENT_108\n:p=2\n:t=S\n:z=HAND\n\
         ~21 BE_009\n~30 BE_017\n@20 COST=9\n\
         >POWER 60 0\n@20 COST=7\n@21 COST=3\n.\n>POWER 61 0\n@30 COST=4\n.",
    );
    assert_eq!(own_hand_cost(&t, 20), (Some(7), Some(10)));
    assert_eq!(known_deck_cost(&t, MatchSide::Me, 21), Some(3));
    assert_eq!(
        opp_hand_cost(&t, 30),
        (Some("BE_017".into()), Some(4), None)
    );
    log(&mut t, &mut p, "@20 COST=0\n@21 COST=6\n@30 COST=0");
    assert_eq!(own_hand_cost(&t, 20), (Some(0), Some(10)));
    assert_eq!(known_deck_cost(&t, MatchSide::Me, 21), Some(6));
    assert_eq!(
        opp_hand_cost(&t, 30),
        (Some("BE_017".into()), Some(0), None)
    );
    log(
        &mut t,
        &mut p,
        "@20 COST=invalid\n@21 COST=invalid\n@30 COST=invalid",
    );
    assert_eq!(own_hand_cost(&t, 20), (Some(8), Some(10)));
    assert_eq!(known_deck_cost(&t, MatchSide::Me, 21), Some(7));
    assert_eq!(
        opp_hand_cost(&t, 30),
        (Some("BE_017".into()), Some(13), Some(-2))
    );
}

#[test]
fn old_cost_observations_only_receive_unobserved_whispers_reductions() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    log(
        &mut t,
        &mut p,
        "+20 BE_013\n:p=1\n:t=M\n:z=HAND\n+21 BE_009\n:p=1\n:t=M\n:z=DECK\n\
         +22 BE_009\n:p=1\n:t=M\n:z=DECK\n\
         +30 BE_017\n:p=2\n:t=M\n:z=HAND\n+31 BE_784\n:p=2\n:t=M\n:z=DECK\n\
         +60 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n+61 BE_EVENT_108\n:p=2\n:t=S\n:z=HAND\n\
         @20 COST=9\n@21 COST=8\n@22 COST=6\n@30 COST=12\n@31 COST=8",
    );
    assert_eq!(own_hand_cost(&t, 20), (Some(9), Some(10)));
    assert_eq!(known_deck_cost(&t, MatchSide::Me, 21), Some(8));

    log(&mut t, &mut p, ">POWER 60 0\n@22 z=HAND\n.");
    assert_eq!(own_hand_cost(&t, 20), (Some(7), Some(10)));
    assert_eq!(known_deck_cost(&t, MatchSide::Me, 21), Some(6));
    assert_eq!(own_hand_cost(&t, 22), (Some(4), Some(9)));
    assert_eq!(opp_hand_cost(&t, 30).1, Some(12));
    assert_eq!(known_deck_cost(&t, MatchSide::Opp, 31), Some(8));

    log(
        &mut t,
        &mut p,
        ">POWER 60 0\n@21 COST=4\n.\n>POWER 61 0\n@30 COST=10\n.",
    );
    assert_eq!(own_hand_cost(&t, 20), (Some(5), Some(10)));
    assert_eq!(known_deck_cost(&t, MatchSide::Me, 21), Some(4));
    assert_eq!(opp_hand_cost(&t, 30).1, Some(10));
    assert_eq!(known_deck_cost(&t, MatchSide::Opp, 31), Some(6));

    log(&mut t, &mut p, "@20 COST=9");
    assert_eq!(own_hand_cost(&t, 20), (Some(9), Some(10)));
    log(&mut t, &mut p, "@20 COST=2\n@21 COST=3\n@31 COST=5");
    assert_eq!(own_hand_cost(&t, 20), (Some(2), Some(10)));
    assert_eq!(known_deck_cost(&t, MatchSide::Me, 21), Some(3));
    assert_eq!(known_deck_cost(&t, MatchSide::Opp, 31), Some(5));
}

#[test]
fn a_play_attempt_and_nested_or_duplicate_log_notifications_do_not_count() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    log(
        &mut t,
        &mut p,
        "+20 BE_013\n:p=1\n:t=M\n:z=HAND\n\
         +60 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n\
         +61 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n\
         >PLAY 60 0\n@60 z=PLAY\n.\n@60 z=HAND\n\
         >PLAY 60 0\n@60 z=PLAY\n@60 COUNTER=1\n>POWER 60 0\n.\n.",
    );
    assert_eq!(own_hand_cost(&t, 20), (Some(10), None));

    let duplicate = "D 10:00:00.0000000 PowerTaskList.DebugPrintPower() - ";
    assert!(p
        .handle_line(&format!(
            "{duplicate}BLOCK_START BlockType=POWER Entity=61 EffectCardId= EffectIndex=0 Target=0"
        ))
        .is_empty());
    assert!(p.handle_line(&format!("{duplicate}BLOCK_END")).is_empty());
    let events = log(&mut t, &mut p, ">POWER 61 0\n>POWER 61 0\n.\n.");
    assert_eq!(events.iter().filter(|event| matches!(event, PowerEvent::PowerBlockEnd { card_id, .. } if card_id == WHISPERS)).count(), 1);
    assert_eq!(own_hand_cost(&t, 20), (Some(8), Some(10)));
}

fn reconnect(t: &mut Tracker) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    let mut events = lines(
        &mut p,
        "CREATE_GAME\nGameEntity EntityID=1\n:STEP=MAIN_ACTION\n:TURN=6\n\
         Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n:CURRENT_PLAYER=1\n\
         Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n\
         +20 BE_013\n:p=1\n:t=M\n:z=HAND\n\
         +21\n:p=1\n:t=M\n:z=DECK\n\
         +30\n:p=2\n:t=M\n:z=HAND\n\
         +60 BE_EVENT_108\n:p=1\n:t=S\n:z=GRAVEYARD\n\
         +61 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n\
         +62 BE_EVENT_108\n:p=2\n:t=S\n:z=GRAVEYARD\n\
         +63 BE_EVENT_108e\n:p=1\n:t=ENCHANTMENT\n:z=PLAY\n:ATTACHED=20\n\
         @1 STEP=MAIN_ACTION",
    );
    parse(
        &mut p,
        &mut events,
        "Game",
        "PlayerID=1, PlayerName=Alice#111",
    );
    parse(
        &mut p,
        &mut events,
        "Game",
        "PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER",
    );
    assert!(events.iter().any(|ev| matches!(
        ev,
        PowerEvent::GameStart {
            reconnect: Some(true),
            ..
        }
    )));
    t.feed_power_events(&events, false, true);
    p
}

#[test]
fn reconnect_retains_observed_casts_without_counting_snapshot_cards() {
    for leave_gameplay in [false, true] {
        let mut t = tracker();
        let mut p = begin(&mut t);
        t.on_scene(Some("GAMEPLAY".into()));
        log(
            &mut t,
            &mut p,
            "+20 BE_013\n:p=1\n:t=M\n:z=HAND\n\
             +60 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n\
             +62 BE_EVENT_108\n:p=2\n:t=S\n:z=HAND\n\
             >PLAY 60 0\n@60 z=PLAY\n>POWER 60 0\n.\n.\n@60 z=GRAVEYARD\n\
             >POWER 62 0\n.\n@62 z=GRAVEYARD",
        );
        if leave_gameplay {
            t.on_scene(Some("HUB".into()));
            t.on_scene(Some("GAMEPLAY".into()));
        }
        let mut p = reconnect(&mut t);
        assert_eq!(own_hand_cost(&t, 20), (Some(8), Some(10)));
        assert_eq!(opp_hand_cost(&t, 30), (None, None, None));
        log(
            &mut t,
            &mut p,
            "~21 BE_009\n@21 z=HAND\n>POWER 61 0\n.\n~30 BE_784\n@1 STEP=MAIN_ACTION",
        );
        assert_eq!(own_hand_cost(&t, 21), (Some(5), Some(9)));
        // A replayed hand can still be missing its other cost modifiers.
        assert_eq!(
            opp_hand_cost(&t, 30),
            (Some("BE_784".into()), Some(7), None)
        );

        let mut p = begin(&mut t);
        log(
            &mut t,
            &mut p,
            "+20 BE_013\n:p=1\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION",
        );
        assert_eq!(own_hand_cost(&t, 20), (Some(10), None));
    }

    let mut cold = tracker();
    let mut p = reconnect(&mut cold);
    assert_eq!(own_hand_cost(&cold, 20), (Some(10), None));
    log(&mut cold, &mut p, "@20 COST=6");
    assert_eq!(own_hand_cost(&cold, 20), (Some(6), Some(10)));
}
