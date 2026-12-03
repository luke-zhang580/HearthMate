use hm_contract::types::DeckKnownSource;
use hm_core::deckstring::DeckDefinition;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario;
use hm_core::tracker::Tracker;

const FIRES: &str = "TSC_944";
const REPLACEMENT: &str = "BE_017";

fn feed(parser: &mut PowerLogParser, tracker: &mut Tracker, input: &str) -> Vec<PowerEvent> {
    let events = scenario::lines(parser, input);
    tracker.feed_power_events(&events, false, true);
    events
}

fn start(tracker: &mut Tracker, mode: &str, format: &str, caster: i64) -> PowerLogParser {
    let deck = DeckDefinition {
        heroes: vec![7],
        cards: vec![(38, 29), (72632, 1)],
        sideboards: Vec::new(),
        format: 1,
    };
    tracker
        .set_active_deck(&scenario::deck_code(&deck))
        .expect("valid deck list");
    let mut parser = PowerLogParser::new();
    let mut header = scenario::ranked_header(&mut parser);
    header.push(PowerEvent::GameMeta {
        game_type: Some(mode.into()),
        format_type: Some(format.into()),
        build_number: Some(258741),
        scenario_id: None,
    });
    tracker.feed_power_events(&header, false, true);
    feed(
        &mut parser,
        tracker,
        &format!(
            "@1 TURN=10\n@{} CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
             +50 {FIRES}\n:p={caster}\n:t=S\n:z=HAND\n\
             +20 CS2_231\n:p={caster}\n:t=M\n:z=DECK\n\
             +60 {REPLACEMENT}\n:p={caster}\n:t=M\n:z=HAND\n@60 ZONE_POSITION=2",
            caster + 1
        ),
    );
    parser
}

fn hand_cost(tracker: &Tracker, caster: i64, entity: i64) -> Option<i64> {
    if caster == 1 {
        tracker
            .deck_vm()?
            .hand?
            .into_iter()
            .find(|row| row.entity_id == entity)?
            .cost
    } else {
        tracker
            .opp_vm()
            .hand
            .into_iter()
            .find(|row| row.entity_id == entity)?
            .cost
    }
}

fn assert_replacement(mut tracker: Tracker, mode: &str, format: &str, caster: i64) {
    let mut parser = start(&mut tracker, mode, format, caster);
    let printed = hand_cost(&tracker, caster, 60).expect("original copy's printed cost");
    assert!(printed > 5);
    tracker.note_deck_known(20, caster, "CS2_231", DeckKnownSource::Reveal, None);
    feed(&mut parser, &mut tracker, ">PLAY 50 0\n@50 z=PLAY");
    assert_eq!(tracker.deck_vm().and_then(|vm| vm.model_tainted), None);

    let events = feed(
        &mut parser,
        &mut tracker,
        ">POWER 50 0\n@20 DISPLAYED_CREATOR=50\n.\n@50 z=GRAVEYARD\n.\n@1 TURN=11",
    );
    assert!(events.iter().any(|event| matches!(
        event, PowerEvent::DeckTransformTarget {
            entity_id: 20, source: 50, controller, face_revealed: false, ..
        } if *controller == caster
    )));
    let side = if caster == 1 { Some(true) } else { None };
    assert_eq!(tracker.deck_vm().and_then(|vm| vm.model_tainted), side);
    let known = if caster == 1 {
        &tracker.cs.history.deck_known.mine
    } else {
        &tracker.cs.history.deck_known.opp
    };
    assert!(!known.contains_key(&20), "the original face was replaced");

    let face = if caster == 1 {
        format!("~20 {REPLACEMENT}\n:p=1\n:t=M\n:z=DECK\n")
    } else {
        String::new()
    };
    feed(
        &mut parser,
        &mut tracker,
        &format!(
            "{face}@20 CREATOR=50\n+80 TSC_944e\n:p={caster}\n:t=ENCHANTMENT\n\
             :ATTACHED=20\n:z=PLAY\n@20 ZONE_POSITION=1",
        ),
    );
    if caster == 1 {
        let deck = tracker.deck_vm().expect("local deck projection");
        let still_in_deck = deck
            .top_known
            .iter()
            .chain(&deck.bottom_known)
            .chain(deck.other_known.iter().flatten())
            .find(|row| row.entity_id == Some(20))
            .expect("the replacement was publicly revealed in the deck");
        assert_eq!(still_in_deck.cost, 5);
    }
    feed(&mut parser, &mut tracker, "@20 z=HAND");
    assert_eq!(hand_cost(&tracker, caster, 20), Some(5));
    assert_eq!(hand_cost(&tracker, caster, 60), Some(printed));
    if caster == 2 {
        let row = tracker
            .opp_vm()
            .hand
            .into_iter()
            .find(|row| row.entity_id == 20)
            .expect("anonymous draw");
        assert!(row.card_id.is_none());
        assert_eq!(row.creator_card_id.as_deref(), Some(FIRES));
        assert_eq!(row.generation_cost, Some(5));
    }
    feed(&mut parser, &mut tracker, "@1 TURN=12");
    assert_eq!(hand_cost(&tracker, caster, 20), Some(5));
    feed(&mut parser, &mut tracker, "@20 COST=3");
    assert_eq!(hand_cost(&tracker, caster, 20), Some(3));
}

fn assert_countered(mut tracker: Tracker) {
    let mut parser = start(&mut tracker, "GT_RANKED", "FT_WILD", 1);
    feed(
        &mut parser,
        &mut tracker,
        ">PLAY 50 0\n@50 z=PLAY\n@50 COUNTER=1\n@50 z=GRAVEYARD\n.\n@1 TURN=11",
    );
    assert_eq!(tracker.deck_vm().and_then(|vm| vm.model_tainted), None);
}

fn assert_resolution_without_card_identities(mut tracker: Tracker) {
    let mut parser = start(&mut tracker, "GT_RANKED", "FT_WILD", 1);
    feed(
        &mut parser,
        &mut tracker,
        ">PLAY 50 0\n@50 z=PLAY\n>POWER 50 0\n.\n@50 z=GRAVEYARD\n.\n@1 TURN=11",
    );
    assert_eq!(
        tracker.deck_vm().and_then(|vm| vm.model_tainted),
        Some(true)
    );
}

#[test]
fn fires_replaces_the_casters_deck_and_sets_only_affected_costs() {
    use hm_core::rules::RuleSet;
    use hm_core::test_support::{scenario::named_card, MapCardsDb};
    use std::path::Path;

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
    let rules = RuleSet::load(&path);
    let tracker = || {
        let cards = MapCardsDb::from_cards([
            named_card(2, FIRES, 72_632, "SPELL"),
            named_card(15, REPLACEMENT, 128_389, "MINION"),
            named_card(0, "CS2_231", 179, "MINION"),
            named_card(0, "TSC_944e", 74_893, "ENCHANTMENT"),
        ]);
        Tracker::new(Box::new(cards))
            .with_rules(Box::new(rules.clone()))
            .with_now(Box::new(|| 36_000_000))
    };
    for caster in [1, 2] {
        assert_replacement(tracker(), "GT_RANKED", "FT_WILD", caster);
    }
    assert_countered(tracker());
    assert_resolution_without_card_identities(tracker());
}
