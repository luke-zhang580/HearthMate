use hm_contract::types::EffectKind;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
#[cfg(test)]
use hm_core::rules::RuleSet;
#[cfg(test)]
use hm_core::test_support::scenario::named_card;
use hm_core::test_support::scenario::{lines, ranked_header};
#[cfg(test)]
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;

const RUNI: &str = "TIME_EVENT_998";
const TRAVERSAL: &str = "TIME_EVENT_998e1";
const RETURN_BUFF: &str = "TIME_EVENT_998e2";
const PROTECTOR: &str = "CORE_ICC_038";

fn feed(parser: &mut PowerLogParser, tracker: &mut Tracker, input: &str) -> Vec<PowerEvent> {
    let events = lines(parser, input);
    tracker.feed_power_events(&events, false, true);
    events
}

#[test]
fn observed_temporal_traversal_and_returns_preserve_side_and_entity() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
    let rules = RuleSet::load(&path);
    assert!(rules.rule_data_issues().is_empty());
    for (mode, format) in [
        ("GT_RANKED", "FT_STANDARD"),
        ("GT_RANKED", "FT_WILD"),
        ("GT_ARENA", "FT_WILD"),
        ("GT_UNDERGROUND_ARENA", "FT_WILD"),
    ] {
        for controller in [1, 2] {
            let cards = MapCardsDb::from_cards([
                named_card(5, RUNI, 121_676, "MINION"),
                named_card(0, TRAVERSAL, 123_414, "ENCHANTMENT"),
                named_card(0, RETURN_BUFF, 123_415, "ENCHANTMENT"),
                named_card(1, PROTECTOR, 69_705, "MINION"),
            ]);
            let tracker = Tracker::new(Box::new(cards))
                .with_rules(Box::new(rules.clone()))
                .with_now(Box::new(|| 36_000_000));
            run(tracker, mode, format, controller);
        }
    }
}

fn run(mut tracker: Tracker, mode: &str, format: &str, controller: i64) {
    let mut parser = PowerLogParser::new();
    let mut header = ranked_header(&mut parser);
    header.push(PowerEvent::GameMeta {
        game_type: Some(mode.into()),
        format_type: Some(format.into()),
        build_number: Some(258_741),
        scenario_id: None,
    });
    tracker.feed_power_events(&header, false, true);

    let player = controller + 1;
    let face = if controller == 1 { PROTECTOR } else { "" };
    feed(
        &mut parser,
        &mut tracker,
        &format!(
            "@1 TURN=10\n@{player} CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
             +50 {RUNI}\n:p={controller}\n:t=M\n:z=HAND\n\
             +60 {face}\n:p={controller}\n:t=M\n:ATK=1\n:HEALTH=1\n:z=HAND\n\
             >PLAY 50 0\n@50 z=PLAY\n>POWER 50 0\n@60 z=SETASIDE"
        ),
    );
    assert!(
        tracker.effects_vm().is_none(),
        "playing Runi supplies no active marker"
    );
    assert!(!tracker.cs.my_hand.contains_key(&60));
    assert!(!tracker.opp_vm().hand.iter().any(|row| row.entity_id == 60));

    feed(
        &mut parser,
        &mut tracker,
        &format!(
            "+80 {TRAVERSAL}\n:p={controller}\n:t=ENCHANTMENT\n:CREATOR=50\n\
             :ATTACHED={player}\n:z=PLAY\n.\n.\n@1 TURN=12"
        ),
    );
    let vm = tracker
        .effects_vm()
        .expect("the published traversal is active");
    let (own, other) = if controller == 1 {
        (vm.mine, vm.opp)
    } else {
        (vm.opp, vm.mine)
    };
    assert_eq!(own.len(), 1);
    assert_eq!(own[0].card_id, RUNI);
    assert_eq!(own[0].kind, EffectKind::Temporary);
    assert!(own[0].progress.is_none() && own[0].keywords.is_none());
    assert!(other.is_empty());

    let returned = feed(
        &mut parser,
        &mut tracker,
        &format!(
            "@1 TURN=14\n>TRIGGER 80 0\n+81 {RETURN_BUFF}\n:p={controller}\n:t=ENCHANTMENT\n\
             :ATTACHED=60\n:z=PLAY\n@60 z=HAND\n@60 ATK=6\n@60 HEALTH=6\n\
             +61 {face}\n:p={controller}\n:t=M\n:ATK=1\n:HEALTH=1\n:z=HAND\n\
             @80 z=REMOVEDFROMGAME\n."
        ),
    );
    assert!(returned
        .iter()
        .any(|event| matches!(event, PowerEvent::Zone {
        entity_id: 60, controller: player, from, to, ..
    } if *player == controller && from == "SETASIDE" && to == "HAND")));
    assert!(tracker.effects_vm().is_none());
    if controller == 1 {
        assert_eq!(
            tracker.cs.my_hand.get(&60).map(String::as_str),
            Some(PROTECTOR)
        );
        assert_eq!(
            tracker.cs.my_hand.get(&61).map(String::as_str),
            Some(PROTECTOR)
        );
    } else {
        let hand = tracker.opp_vm().hand;
        let returned = hand
            .iter()
            .find(|row| row.entity_id == 60)
            .expect("the same hand entity returned");
        let other = hand
            .iter()
            .find(|row| row.entity_id == 61)
            .expect("the other card remains distinct");
        assert!(returned.card_id.is_none() && other.card_id.is_none());
        let buffs = returned
            .buffs
            .as_ref()
            .expect("the visible enchantment follows its host");
        assert_eq!(buffs.len(), 1);
        assert_eq!(buffs[0].card_id, RETURN_BUFF);
        assert!(other.buffs.is_none());
    }
}
