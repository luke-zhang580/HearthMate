use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::{lines, parse, ranked_header};

/// Opponent-facing log form: choices are anonymous when offered; the client
/// reveals the disposable proxies before creating one hand and two deck cards.
fn merchant(selected: i64, last_creator: i64) -> Vec<PowerEvent> {
    let mut parser = PowerLogParser::new();
    ranked_header(&mut parser);
    let mut events = lines(&mut parser, "+22 TLC_514\n:p=1\n:t=M\n:z=HAND\n@1 STEP=MAIN_READY\n@1 TURN=3\n>PLAY 22 0\n@22 z=PLAY\n>POWER 22 0");
    for id in [110, 111, 112] {
        events.extend(lines(&mut parser, &format!("+{id}\n:p=1\n:z=SETASIDE")));
    }
    parse(
        &mut parser,
        &mut events,
        "EntityChoices",
        "id=3 Player=Alice#111 TaskList=33 ChoiceType=GENERAL CountMin=1 CountMax=1",
    );
    parse(
        &mut parser,
        &mut events,
        "EntityChoices",
        "Source=[entityName=Merchant id=22 zone=PLAY zonePos=1 cardId=TLC_514 player=1]",
    );
    for (index, id) in [112, 110, 111].into_iter().enumerate() {
        parse(&mut parser, &mut events, "EntityChoices", &format!("Entities[{index}]=[entityName=UNKNOWN id={id} zone=SETASIDE zonePos=0 cardId= player=1]"));
    }
    parse(
        &mut parser,
        &mut events,
        "EntitiesChosen",
        "id=3 Player=Alice#111 EntitiesCount=1",
    );
    parse(&mut parser, &mut events, "EntitiesChosen", &format!("Entities[0]=[entityName=UNKNOWN id={selected} zone=SETASIDE zonePos=0 cardId= player=1]"));
    for (id, face) in [(111, "BAR_079"), (112, "EX1_190"), (110, "GDB_145")] {
        events.extend(lines(
            &mut parser,
            &format!("~{id} {face}\n:p=1\n:t=M\n:z=GRAVEYARD\n:CREATOR=22"),
        ));
    }
    for (id, zone, creator) in [
        (113, "HAND", 22),
        (114, "DECK", 22),
        (115, "DECK", last_creator),
    ] {
        events.extend(lines(
            &mut parser,
            &format!("+{id}\n:p=1\n:z={zone}\n@{id} DISPLAYED_CREATOR={creator}"),
        ));
    }
    events.extend(lines(&mut parser, ".\n."));
    events
}

#[test]
fn revealed_shuffle_choices_belong_to_their_own_resolution() {
    let results = |events: Vec<PowerEvent>| {
        events
            .into_iter()
            .filter_map(|event| match event {
                PowerEvent::DiscoverShuffleResult {
                    hand_entity_id,
                    selected,
                    shuffled,
                    ..
                } => Some((hand_entity_id, selected, shuffled)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        results(merchant(110, 22)),
        [(
            113,
            "GDB_145".into(),
            vec!["EX1_190".into(), "BAR_079".into()]
        )]
    );
    assert!(results(merchant(120, 22)).is_empty());
    assert!(results(merchant(110, 77)).is_empty());
}

// Reconstructed from HearthSim's zilliax_deluxe_3000_opposing.195635,
// block 414. The three proxies are revealed before two anonymous hand births.
#[test]
fn world_pillar_keeps_the_two_hand_cards_unordered() {
    use hm_contract::types::MatchSide;
    use hm_core::test_support::{scenario, MapCardsDb};
    use hm_core::tracker::Tracker;

    let cards: Vec<_> = ["DEEP_999t3", "DEEP_034", "DEEP_035", "WW_440"]
        .into_iter()
        .enumerate()
        .map(|(i, id)| scenario::card(id, i as i64 + 1, if i == 0 { "SPELL" } else { "MINION" }))
        .collect();
    let db = MapCardsDb {
        alias_lookup: true,
        ..MapCardsDb::from_cards(cards)
    };
    for creator in [204, 99] {
        let mut t = Tracker::new(Box::new(db.clone())).with_now(Box::new(|| 36_000_000));
        let mut p = PowerLogParser::new();
        let mut events = ranked_header(&mut p);
        events.extend(lines(&mut p, "@1 STEP=MAIN_READY\n@1 TURN=3\n+204 DEEP_999t3\n:p=2\n:t=S\n:z=HAND\n>PLAY 204 0\n@204 z=PLAY\n>POWER 204 0"));
        for eid in 235..=237 {
            events.extend(lines(&mut p, &format!("+{eid}\n:p=2\n:z=SETASIDE")));
        }
        parse(
            &mut p,
            &mut events,
            "EntityChoices",
            "id=4 Player=3 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
        );
        parse(
            &mut p,
            &mut events,
            "EntityChoices",
            "Source=[entityName=Fragment id=204 zone=PLAY zonePos=0 cardId=DEEP_999t3 player=2]",
        );
        for (index, eid) in [237, 236, 235].into_iter().enumerate() {
            parse(&mut p, &mut events, "EntityChoices", &format!("Entities[{index}]=[entityName=UNKNOWN id={eid} zone=SETASIDE zonePos=0 cardId= player=2]"));
        }
        parse(
            &mut p,
            &mut events,
            "EntitiesChosen",
            "id=4 Player=3 EntitiesCount=1",
        );
        parse(
            &mut p,
            &mut events,
            "EntitiesChosen",
            "Entities[0]=[entityName=UNKNOWN id=235 zone=SETASIDE zonePos=0 cardId= player=2]",
        );
        for (eid, face) in [(236, "DEEP_034"), (237, "DEEP_035"), (235, "WW_440")] {
            events.extend(lines(
                &mut p,
                &format!("~{eid} {face}\n:p=2\n:t=M\n:z=GRAVEYARD\n:CREATOR=204"),
            ));
        }
        events.extend(lines(&mut p, &format!("+238 WW_440\n:p=2\n:t=M\n:z=PLAY\n:CREATOR=204\n+239\n:p=2\n:z=HAND\n@239 DISPLAYED_CREATOR=204\n+240\n:p=2\n:z=HAND\n@240 DISPLAYED_CREATOR={creator}\n.\n.")));
        assert_eq!(
            events
                .iter()
                .any(|e| matches!(e, PowerEvent::WorldPillarHand { .. })),
            creator == 204
        );
        t.feed_power_events(&events, false, true);
        let row = t.card_related_context("DEEP_999t3", Some(&scenario::ctx(MatchSide::Opp, None)));
        let ids = |cards: &[hm_contract::types::CardLiteVM]| {
            cards.iter().map(|c| c.card_id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(ids(&row.played_summons), ["WW_440"]);
        if creator != 204 {
            assert!(row.played_reveals.is_empty());
            continue;
        }
        assert_eq!(ids(&row.played_reveals), ["DEEP_035", "DEEP_034"]);
        for eid in [239, 240] {
            let hand = t
                .opp_vm()
                .hand
                .into_iter()
                .find(|h| h.entity_id == eid)
                .unwrap();
            assert!(hand.card_id.is_none() && hand.unchosen_options.is_none());
            assert_eq!(hand.possible_cards.unwrap().len(), 2);
            let slot = t.card_related_context(
                "DEEP_999t3",
                Some(&scenario::ctx(MatchSide::Opp, Some(eid))),
            );
            assert_eq!(ids(&slot.dynamic.unwrap().cards), ["DEEP_035", "DEEP_034"]);
        }
        scenario::power(
            &mut p,
            &mut t,
            "~239 DEEP_035\n:p=2\n:t=M\n:z=HAND\n:CREATOR=204\n@239 ZONE_POSITION=1",
            usize::MAX,
        );
        let remaining = t.card_related_context(
            "DEEP_999t3",
            Some(&scenario::ctx(MatchSide::Opp, Some(240))),
        );
        assert_eq!(ids(&remaining.dynamic.unwrap().cards), ["DEEP_034"]);
    }
}

#[test]
fn dark_gift_choices_keep_the_minion_and_gift_bound_to_their_own_source() {
    use hm_core::test_support::MapCardsDb;
    use hm_core::tracker::Tracker;

    for (owner, creator, link, paired) in [
        (1, 251, "252", true),
        (1, 250, "252", false),
        (1, 251, "252junk", false),
        (2, 251, "252", false),
    ] {
        let mut p = PowerLogParser::new();
        let mut events = ranked_header(&mut p);
        events.extend(lines(
            &mut p,
            &format!(
                "@1 STEP=MAIN_READY\n@1 TURN=3\n+251 EDR_102t\n:p={owner}\n:t=S\n:z=PLAY\n\
             +252 MIS_006\n:p={owner}\n:t=M\n:z=SETASIDE\n:CREATOR={creator}\n\
             +255 EDR_100t\n:p={owner}\n:t=S\n:z=SETASIDE\n:CREATOR=251\n:3567=1\n@255 4={link}"
            ),
        ));
        let name = if owner == 1 { "Alice#111" } else { "3" };
        parse(
            &mut p,
            &mut events,
            "EntityChoices",
            &format!("id=11 Player={name} TaskList=292 ChoiceType=GENERAL CountMin=1 CountMax=1"),
        );
        parse(&mut p, &mut events, "EntityChoices", &format!("Source=[entityName=Dark Gift id=251 zone=PLAY zonePos=0 cardId=EDR_102t player={owner}]"));
        parse(&mut p, &mut events, "EntityChoices", &format!("Entities[0]=[entityName=Gift id=255 zone=SETASIDE zonePos=0 cardId=EDR_100t player={owner}]"));
        let mut tracker = Tracker::new(Box::new(MapCardsDb::default()));
        tracker.feed_power_events(&events, false, true);
        if owner == 2 {
            assert!(tracker.discover_vm().is_none());
            continue;
        }
        let vm = tracker.discover_vm().unwrap();
        let card = &vm.cards[0];
        if paired {
            assert_eq!((card.card_id.as_str(), card.entity_id), ("MIS_006", 252));
            let gift = card.dark_gift.as_ref().unwrap();
            assert_eq!((gift.card_id.as_str(), gift.entity_id), ("EDR_100t", 255));
        } else {
            assert_eq!(card.card_id, "EDR_100t");
            assert!(card.dark_gift.is_none());
        }
    }
}
