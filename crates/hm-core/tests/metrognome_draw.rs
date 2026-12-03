use hm_contract::types::OppHandOrigin;
use hm_core::{
    log::power::PowerLogParser,
    test_support::{scenario, MapCardsDb},
    tracker::Tracker,
};

#[test]
fn metrognome_freezes_each_draws_cost_until_stronger_information_arrives() {
    let mut parser = PowerLogParser::new();
    let mut tracker = Tracker::new(Box::new(MapCardsDb::from_cards([scenario::card(
        "ETC_422", 91215, "MINION",
    )])));
    for event in scenario::ranked_header(&mut parser) {
        tracker.on_power(&event);
    }
    scenario::power(
        &mut parser,
        &mut tracker,
        "@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n\
         +90 ETC_422\n:p=2\n:t=M\n:z=PLAY\n:TAG_SCRIPT_DATA_NUM_2=2\n\
         +91 CS2_182\n:p=2\n:t=M\n:z=PLAY\n\
         +110\n:p=2\n:z=DECK\n+111\n:p=2\n:z=DECK\n+112\n:p=2\n:z=DECK\n\
         +113\n:p=2\n:z=DECK\n+114\n:p=2\n:z=DECK\n\
         >TRIGGER 90 0\n@110 z=HAND\n@90 3=3\n.\n\
         >TRIGGER 90 0\n>TRIGGER 91 0\n@112 z=HAND\n.\n@111 z=HAND\n.\n\
         @90 TAG_SCRIPT_DATA_NUM_2=3x\n>TRIGGER 90 0\n@113 z=HAND\n.\n\
         @90 3=4\n@114 z=HAND",
        1,
    );
    let hand = tracker.opp_vm().hand;
    for (entity, expected, source) in [
        (110, Some(2), Some("ETC_422")),
        (111, Some(3), Some("ETC_422")),
        (112, None, Some("CS2_182")),
        (113, None, Some("ETC_422")),
        (114, None, None),
    ] {
        let card = hand.iter().find(|card| card.entity_id == entity).unwrap();
        assert_eq!(card.origin, OppHandOrigin::Drawn);
        assert!(card.card_id.is_none());
        assert_eq!(card.drawer_card_id.as_deref(), source, "entity {entity}");
        assert_eq!(card.visible_cost(), expected, "entity {entity}");
    }

    scenario::power(
        &mut parser,
        &mut tracker,
        "@110 COST=1\n@111 z=DECK\n@111 z=HAND",
        2,
    );
    let hand = tracker.opp_vm().hand;
    let observed = hand.iter().find(|card| card.entity_id == 110).unwrap();
    let drawn_again = hand.iter().find(|card| card.entity_id == 111).unwrap();
    assert_eq!(observed.visible_cost(), Some(1));
    assert_eq!(drawn_again.visible_cost(), None);
    assert_eq!(drawn_again.drawer_card_id, None);
}
