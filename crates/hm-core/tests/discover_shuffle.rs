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

#[test]
fn first_corrupted_keeps_exact_observed_faces_in_each_supported_mode() {
    use hm_contract::types::MatchSide::{Me, Opp};
    use hm_core::rules::RuleSet;
    use hm_core::test_support::scenario::{card, ctx, empty};

    const SOURCE: &str = "BE_EVENT_104";
    const CORRUPTED: [&str; 3] = ["DMF_054t", "DMF_117t", "DMF_117t2"];
    const OFFERED: [&str; 3] = ["DMF_117t", "DMF_117t2", "BAR_878"];
    let mut cards = vec![
        card(SOURCE, 132_666, "MINION"),
        card("BAR_878", 62_933, "MINION"),
    ];
    for (id, dbf) in CORRUPTED.into_iter().zip([62_151, 61_666, 61_667]) {
        let mut face = card(id, dbf, "SPELL");
        face.collectible = false;
        cards.push(face);
    }
    let rules = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
    for (game, format) in [
        ("GT_RANKED", "FT_STANDARD"),
        ("GT_RANKED", "FT_WILD"),
        ("GT_ARENA", "FT_WILD"),
        ("GT_UNDERGROUND_ARENA", "FT_WILD"),
    ] {
        let mut t = empty(cards.clone())
            .with_now(Box::new(|| 36_000_000))
            .with_rules(Box::new(RuleSet::load(&rules)));
        let mut parser = PowerLogParser::new();
        let mut events = ranked_header(&mut parser);
        events.push(PowerEvent::GameMeta {
            build_number: None,
            game_type: Some(game.into()),
            format_type: Some(format.into()),
            scenario_id: None,
        });
        events.extend(lines(&mut parser, "+22 BE_EVENT_104\n:p=1\n:t=M\n:z=HAND\n+23 BE_EVENT_104\n:p=1\n:t=M\n:z=HAND\n@1 STEP=MAIN_READY\n@1 TURN=3\n>PLAY 22 0\n@22 z=PLAY\n>POWER 22 0"));
        for (index, id) in OFFERED.into_iter().enumerate() {
            events.extend(lines(
                &mut parser,
                &format!(
                    "+{entity} {id}\n:p=1\n:t={kind}\n:z=SETASIDE",
                    entity = 110 + index,
                    kind = if id == "BAR_878" { "M" } else { "S" },
                ),
            ));
        }
        for line in [
            "id=3 Player=Alice#111 TaskList=33 ChoiceType=GENERAL CountMin=1 CountMax=1",
            "Source=[entityName=The First Corrupted id=22 zone=PLAY zonePos=1 cardId=BE_EVENT_104 player=1]",
        ] {
            parse(&mut parser, &mut events, "EntityChoices", line);
        }
        for (index, id) in OFFERED.into_iter().enumerate() {
            parse(&mut parser, &mut events, "EntityChoices", &format!("Entities[{index}]=[entityName=Corrupted id={entity} zone=SETASIDE zonePos=0 cardId={id} player=1]", entity = 110 + index));
        }
        events.extend(lines(&mut parser, "@1 RESOURCES=4"));
        t.feed_power_events(&events, false, true);

        let result = t.card_related_context(SOURCE, Some(&ctx(Me, Some(22))));
        let choices = result
            .observed_choices
            .or(result.dynamic)
            .unwrap_or_else(|| panic!("missing observed choices in {game} {format}"));
        assert_eq!(
            choices
                .cards
                .iter()
                .map(|face| face.card_id.as_str())
                .collect::<Vec<_>>(),
            OFFERED
        );
        assert_eq!(choices.unknown_count, None);
        let other_copy = t.card_related_context(SOURCE, Some(&ctx(Me, Some(23))));
        assert!(other_copy.observed_choices.is_none());
        let pool = other_copy
            .dynamic
            .expect("possible outcomes for another copy");
        let mut ids: Vec<_> = pool
            .cards
            .iter()
            .map(|card| card.card_id.as_str())
            .collect();
        ids.sort_unstable();
        assert_eq!(ids, CORRUPTED);
        let wrong_side = t.card_related_context(SOURCE, Some(&ctx(Opp, Some(22))));
        assert!(wrong_side.observed_choices.is_none() && wrong_side.dynamic.is_none());

        let mut chosen = Vec::new();
        for line in ["id=3 Player=Alice#111 EntitiesCount=1", "Entities[0]=111"] {
            parse(&mut parser, &mut chosen, "EntitiesChosen", line);
        }
        chosen.extend(lines(&mut parser, "@111 z=HAND\n.\n."));
        t.feed_power_events(&chosen, false, true);
        assert!(t.discover_vm().is_none());
        assert_eq!(t.cs.my_hand.get(&111).map(String::as_str), Some(OFFERED[1]));
        let observed = |t: &hm_core::tracker::Tracker, source_entity| {
            let detail = t.card_related_context(SOURCE, Some(&ctx(Me, Some(source_entity))));
            detail
                .observed_choices
                .or(detail.dynamic)
                .filter(|pool| pool.title_key.as_deref() == Some("pop.arenaObservedChoices"))
                .map(|pool| {
                    pool.cards
                        .into_iter()
                        .map(|card| card.card_id)
                        .collect::<Vec<_>>()
                })
        };
        assert_eq!(observed(&t, 22).expect("complete closed offer"), OFFERED);
        assert!(observed(&t, 23).is_none());

        let replay = lines(&mut parser, "@22 z=HAND\n>PLAY 22 0\n@22 z=PLAY\n.");
        t.feed_power_events(&replay, false, true);
        assert!(observed(&t, 22).is_none());
    }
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

#[test]
fn tea_set_reveals_only_the_twin_from_that_power() {
    use hm_core::test_support::{scenario, MapCardsDb};
    use hm_core::tracker::Tracker;

    let cards: Vec<_> = ["TOY_514", "TOY_645", "JAM_002"]
        .into_iter()
        .enumerate()
        .map(|(i, id)| scenario::card(id, i as i64 + 1, "SPELL"))
        .collect();
    let db = MapCardsDb {
        alias_lookup: true,
        ..MapCardsDb::from_cards(cards)
    };
    let mut t = Tracker::new(Box::new(db));
    let mut p = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut p), false, true);
    scenario::power(
        &mut p,
        &mut t,
        "@1 STEP=MAIN_READY\n@1 TURN=3\n+60 TOY_514\n:p=2\n:t=S\n:z=HAND\n>PLAY 60 0\n@60 z=PLAY",
        usize::MAX,
    );
    for (first, second, creator) in [(71, 72, 60), (81, 82, 60), (91, 92, 99), (101, 102, 60)] {
        let events = scenario::power(&mut p, &mut t, &format!(">POWER 60 0\n+{first}\n:p=2\n:z=SETASIDE\n:CREATOR=60\n@{first} z=HAND\n+{second}\n:p=2\n:z=HAND\n@{second} DISPLAYED_CREATOR={creator}\n."), usize::MAX);
        assert_eq!(events.iter().any(|e| matches!(e, PowerEvent::TeaSetHandPair { cards, .. } if cards == &[first, second])), creator == 60);
    }
    let face = |t: &Tracker, id: i64| {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|s| s.entity_id == id)
            .unwrap()
            .card_id
    };
    assert_eq!(face(&t, 72), None);
    scenario::power(
        &mut p,
        &mut t,
        ".\n~71 TOY_645\n:p=2\n:t=S\n:z=HAND\n@71 z=PLAY",
        usize::MAX,
    );
    assert_eq!(face(&t, 72).as_deref(), Some("TOY_645"));
    assert_eq!(face(&t, 82), None);
    scenario::power(
        &mut p,
        &mut t,
        "~82 JAM_002\n:p=2\n:t=S\n:z=HAND\n@82 ZONE_POSITION=2",
        usize::MAX,
    );
    assert_eq!(face(&t, 81).as_deref(), Some("JAM_002"));
    scenario::power(&mut p, &mut t, "@81 DISPLAYED_CREATOR=99", usize::MAX);
    assert_eq!(face(&t, 81), None);
    scenario::power(
        &mut p,
        &mut t,
        "~91 TOY_645\n:p=2\n:t=S\n:z=HAND\n@91 z=PLAY",
        usize::MAX,
    );
    assert_eq!(face(&t, 92), None);
    scenario::power(
        &mut p,
        &mut t,
        "!101 JAM_002\n:p=2\n:t=S\n:z=HAND\n@101 ZONE_POSITION=1",
        usize::MAX,
    );
    assert_eq!(face(&t, 101).as_deref(), Some("JAM_002"));
    assert_eq!(face(&t, 102), None);
    scenario::power(
        &mut p,
        &mut t,
        "!72 JAM_002\n:p=2\n:t=S\n:z=HAND\n@72 ZONE_POSITION=2",
        usize::MAX,
    );
    assert_eq!(face(&t, 72).as_deref(), Some("JAM_002"));
}

#[test]
fn a_shuffled_spells_summons_follow_the_play_that_created_its_copy() {
    use hm_contract::types::MatchSide;
    use hm_core::test_support::{scenario, MapCardsDb};
    use hm_core::tracker::Tracker;

    let cards = [
        scenario::card("JAIL_879", 1, "SPELL"),
        scenario::card("JAIL_879t", 2, "SPELL"),
        scenario::card("MIS_914", 3, "MINION"),
        scenario::card("BOT_573", 4, "MINION"),
    ];
    let db = MapCardsDb::from_cards(cards);
    let mut t = Tracker::new(Box::new(db)).with_now(Box::new(|| 36_000_000));
    let mut p = PowerLogParser::new();
    let mut ev = ranked_header(&mut p);
    ev.extend(lines(&mut p, "@1 STEP=MAIN_READY\n@1 TURN=3"));
    // Play the same spell twice. Its older copy activates after the second shuffle.
    for (spell, copy) in [(40, 50), (41, 51)] {
        ev.extend(lines(&mut p, &format!(
            "+{spell} JAIL_879\n:p=2\n:t=S\n:z=HAND\n>PLAY {spell} 0\n@{spell} z=PLAY\n>POWER {spell} 0\n+{copy} JAIL_879t\n:p=2\n:t=S\n:CREATOR={spell}\n:CASTS_WHEN_DRAWN=1\n:z=DECK\n.\n.\n@{spell} z=GRAVEYARD"
        )));
    }
    for (copy, summoned, beast, nested, attack, health) in [
        (51, 61, "BOT_573", false, 4, 3),
        (50, 60, "MIS_914", true, 5, 2),
    ] {
        parse(&mut p, &mut ev, "Power", &format!(
            "BLOCK_START BlockType=TRIGGER Entity={copy} EffectCardId= EffectIndex=0 Target=0 TriggerKeyword=CASTS_WHEN_DRAWN"
        ));
        if nested {
            ev.extend(lines(&mut p, &format!(">POWER {copy} 0")));
        }
        ev.extend(lines(&mut p, &format!(
            "+{summoned} {beast}\n:p=2\n:t=M\n:CREATOR={copy}\n:z=PLAY\n:ATK={attack}\n:HEALTH={health}\n+{} {beast}\n:p=2\n:t=M\n:CREATOR=999\n:z=PLAY", summoned + 10
        )));
        if nested {
            ev.extend(lines(&mut p, "."));
        }
        ev.extend(lines(&mut p, "."));
    }
    t.feed_power_events(&ev, false, true);
    let row = t.opponent_row_details("JAIL_879", Some(&scenario::ctx(MatchSide::Opp, None)));
    let names = |cards: &[hm_contract::types::CardLiteVM]| {
        cards.iter().map(|c| c.card_id.clone()).collect::<Vec<_>>()
    };
    assert_eq!(names(&row.deck_casts), ["JAIL_879t"]);
    assert_eq!(names(&row.earlier_deck_casts), ["JAIL_879t"]);
    assert_eq!(names(&row.deck_cast_summons), ["BOT_573"]);
    assert_eq!(names(&row.earlier_deck_cast_summons), ["MIS_914"]);
    let stats = |card: &hm_contract::types::CardLiteVM| card.attack.zip(card.health);
    assert_eq!(stats(&row.deck_cast_summons[0]), Some((4, 3)));
    assert_eq!(stats(&row.earlier_deck_cast_summons[0]), Some((5, 2)));
}

#[test]
fn alter_time_shows_generation_discount_for_observed_options() {
    use hm_contract::types::MatchSide::Me;
    use hm_core::test_support::scenario::{card, ctx, empty};

    const SOURCE: &str = "TIME_857";
    const OFFER: [(&str, i64, i64); 3] = [
        ("RLK_544", 84_428, 8),
        ("LOOT_106", 43_424, 5),
        ("GVG_003", 1_929, 2),
    ];
    let mut cards = vec![card(SOURCE, 119_633, "SPELL")];
    cards.extend(OFFER.map(|(id, dbf_id, cost)| {
        let mut face = card(id, dbf_id, "SPELL");
        face.cost = cost;
        face
    }));

    for (game, format) in [
        ("GT_RANKED", Some("FT_STANDARD")),
        ("GT_RANKED", Some("FT_WILD")),
        ("GT_ARENA", None),
        ("GT_UNDERGROUND_ARENA", None),
    ] {
        let mut tracker = empty(cards.clone()).with_now(Box::new(|| 36_000_000));
        let mut parser = PowerLogParser::new();
        let mut events = ranked_header(&mut parser);
        events.push(PowerEvent::GameMeta {
            build_number: Some(258_741),
            game_type: Some(game.to_owned()),
            format_type: format.map(str::to_owned),
            scenario_id: None,
        });
        events.extend(lines(
            &mut parser,
            "+22 TIME_857\n:p=1\n:t=S\n:z=HAND\n@1 STEP=MAIN_READY\n@1 TURN=9\n>PLAY 22 0\n@22 z=PLAY\n>POWER 22 0",
        ));
        for (index, (id, _, _)) in OFFER.into_iter().enumerate() {
            events.extend(lines(
                &mut parser,
                &format!(
                    "+{entity} {id}\n:p=1\n:t=S\n:z=SETASIDE",
                    entity = 60 + index
                ),
            ));
        }
        for line in [
            "id=1 Player=Alice#111 TaskList=33 ChoiceType=GENERAL CountMin=1 CountMax=1",
            "Source=[entityName=Alter Time id=22 zone=PLAY zonePos=1 cardId=TIME_857 player=1]",
        ] {
            parse(&mut parser, &mut events, "EntityChoices", line);
        }
        for (index, (id, _, _)) in OFFER.into_iter().enumerate() {
            parse(
                &mut parser,
                &mut events,
                "EntityChoices",
                &format!("Entities[{index}]=[entityName={id} id={entity} zone=SETASIDE zonePos=0 cardId={id} player=1]", entity = 60 + index),
            );
        }
        tracker.feed_power_events(&events, false, true);
        let details = tracker.card_related_context(SOURCE, Some(&ctx(Me, Some(22))));
        let choices = details.observed_choices.or(details.dynamic).unwrap();
        assert_eq!(
            choices
                .cards
                .iter()
                .map(|card| (card.card_id.as_str(), card.cost, card.generation_discount))
                .collect::<Vec<_>>(),
            OFFER.map(|(id, _, cost)| (id, cost, Some(2))),
            "{game} {format:?}",
        );
    }
}
