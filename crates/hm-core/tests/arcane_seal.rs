//! Starting-deck evidence from Arcane Seal, through the production parser and tracker.

use hm_contract::types::{HighlightTargetZone, MatchSide};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{lines, named_card, parse, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::Path;

const SEAL: &str = "BE_EVENT_106";
const REMNANT: &str = "BE_EVENT_107";
const DEACON: &str = "BE_012";
const CTHUN: &str = "BE_013";
const SPAWN: &str = "BE_014";
const SLITHERER: &str = "BE_204";
const WATCH_OVER: &str = "BE_778";
const RITUAL: &str = "BE_726";
const LASH: &str = "BE_771";
const ABILITIES: [&str; 4] = ["BE_013t1", "BE_013t2", "BE_013t3", "BE_013t4"];

fn tracker() -> Tracker {
    let cards = MapCardsDb::from_cards(
        [
            named_card(4, SEAL, 132_663, "SPELL"),
            named_card(3, REMNANT, 132_533, "MINION"),
            named_card(3, DEACON, 132_348, "MINION"),
            named_card(10, CTHUN, 132_339, "MINION"),
            named_card(4, SPAWN, 132_347, "MINION"),
            named_card(6, SLITHERER, 128_215, "MINION"),
            named_card(6, WATCH_OVER, 131_357, "SPELL"),
            named_card(1, RITUAL, 130_281, "SPELL"),
            named_card(5, LASH, 131_262, "WEAPON"),
        ]
        .into_iter()
        .chain(
            ABILITIES
                .into_iter()
                .enumerate()
                .map(|(index, id)| named_card(0, id, 101 + index as i64, "SPELL")),
        ),
    );
    let rules = RuleSet::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"));
    Tracker::new(Box::new(cards))
        .with_rules(Box::new(rules))
        .with_now(Box::new(|| 36_000_000))
}

fn log(t: &mut Tracker, p: &mut PowerLogParser, script: &str) -> Vec<PowerEvent> {
    let events = lines(p, script);
    t.feed_power_events(&events, false, true);
    events
}

fn begin(t: &mut Tracker) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut p), false, true);
    log(
        t,
        &mut p,
        "@1 STEP=MAIN_READY\n@1 TURN=6\n@3 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
         +50\n:p=2\n:t=S\n:z=HAND\n\
         +51 BE_EVENT_106\n:p=1\n:t=S\n:z=HAND\n\
         @1 STEP=MAIN_ACTION",
    );
    p
}

fn seal_detail(t: &Tracker, side: MatchSide) -> hm_core::tracker::card_details::CardRelatedContext {
    let query = hm_contract::types::CardQueryContext {
        side,
        entity_id: None,
        match_started_at: t.match_started_at().expect("active match"),
    };
    t.card_related_context(SEAL, Some(&query))
}

fn played_ability_pool(t: &Tracker, source: &str) -> hm_contract::types::DynamicRelatedVM {
    t.card_related_context(
        source,
        Some(&hm_contract::types::CardQueryContext {
            side: MatchSide::Opp,
            entity_id: None,
            match_started_at: t.match_started_at().expect("active match"),
        }),
    )
    .dynamic
    .expect("ability details")
}

fn proved(t: &Tracker, side: MatchSide) -> bool {
    seal_detail(t, side).condition.is_some_and(|condition| {
        assert_eq!(condition.title_key.as_deref(), Some("pop.conditionMet"));
        assert_eq!(
            condition
                .cards
                .iter()
                .map(|c| c.card_id.as_str())
                .collect::<Vec<_>>(),
            [CTHUN]
        );
        true
    })
}

fn ability_events(events: &[PowerEvent]) -> Vec<(i64, i64, i64, &str)> {
    events
        .iter()
        .filter_map(|event| match event {
            PowerEvent::ArcaneSealAbility {
                source,
                controller,
                block_seq,
                ability_card_id,
            } => Some((
                *source,
                *controller,
                block_seq.get(),
                ability_card_id.as_str(),
            )),
            _ => None,
        })
        .collect()
}

const OPEN_OPP_SEAL: &str = ">PLAY 50 0\n~50 BE_EVENT_106\n@50 z=PLAY\n>POWER 50 0";

#[test]
fn completed_seal_proves_the_starting_deck_even_after_cthun_was_drawn_and_played() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    log(
        &mut t,
        &mut p,
        "+30\n:p=2\n:t=M\n:z=DECK\n~30 BE_013\n@30 ZONE_POSITION=2",
    );
    let deck = t.opp_vm().deck_known;
    assert_eq!(
        (deck[0].entity_id, deck[0].card_id.as_str()),
        (Some(30), CTHUN)
    );
    assert!(!proved(&t, MatchSide::Opp));
    log(&mut t, &mut p, "@30 z=HAND\n>PLAY 30 0\n@30 z=PLAY\n.");
    assert!(t.opp_vm().deck_known.is_empty());
    assert!(t.opp_vm().played.iter().any(|card| card.card_id == CTHUN));
    assert!(!proved(&t, MatchSide::Opp));

    let open = log(&mut t, &mut p, OPEN_OPP_SEAL);
    let play_seq = open
        .iter()
        .find_map(|event| match event {
            PowerEvent::ActionCheckpoint {
                entity_id: 50,
                block_seq,
            } => Some(*block_seq),
            _ => None,
        })
        .expect("source PLAY boundary");
    let power_end = log(&mut t, &mut p, "@3 4760=1\n.");
    assert!(ability_events(&power_end).is_empty());
    assert!(!proved(&t, MatchSide::Opp));

    let completed = log(&mut t, &mut p, ".");
    assert_eq!(ability_events(&completed), [(50, 2, play_seq, "BE_013t2")]);
    assert!(proved(&t, MatchSide::Opp));
    assert!(!proved(&t, MatchSide::Me));
    assert!(t.opp_vm().deck_known.is_empty());
    let detail = seal_detail(&t, MatchSide::Opp);
    assert!(detail.highlight.is_none_or(|h| h.targets.is_empty()));
    let selected = detail.dynamic.expect("confirmed ability");
    assert_eq!(selected.title_key.as_deref(), Some("pop.playedChoice"));
    assert_eq!(selected.cards.len(), 1);
    assert_eq!(selected.cards[0].card_id, "BE_013t2");

    // Independent, current DECK evidence still powers the normal highlighter.
    log(
        &mut t,
        &mut p,
        "@30 z=DECK\n~30 BE_013\n@30 ZONE_POSITION=2\n\
         +52\n:p=2\n:t=S\n:z=HAND\n~52 BE_EVENT_106\n@1 STEP=MAIN_ACTION",
    );
    assert!(t
        .opp_vm()
        .deck_known
        .iter()
        .any(|card| card.entity_id == Some(30)));
    let current = hm_contract::types::CardQueryContext {
        side: MatchSide::Opp,
        entity_id: Some(52),
        match_started_at: t.match_started_at().unwrap(),
    };
    let highlight = t
        .card_related_context(SEAL, Some(&current))
        .highlight
        .expect("revealed copy in deck");
    assert_eq!(highlight.targets.len(), 1);
    assert_eq!(highlight.targets[0].entity_id, Some(30));
    assert_eq!(highlight.targets[0].zone, HighlightTargetZone::Deck);
    assert!(proved(&t, MatchSide::Opp));
}

#[test]
fn remnant_condition_uses_current_armor_of_its_own_controller() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    log(
        &mut t,
        &mut p,
        "+4 HERO_01\n:p=1\n:t=HERO\n:z=PLAY\n:HEALTH=30\n@2 HERO_ENTITY=4\n\
         +5 HERO_01\n:p=2\n:t=HERO\n:z=PLAY\n:HEALTH=30\n@3 HERO_ENTITY=5\n\
         +54 BE_EVENT_107\n:p=1\n:t=M\n:z=HAND\n\
         +55 BE_EVENT_107\n:p=2\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    let condition = |t: &Tracker, side, entity_id| {
        let query = hm_contract::types::CardQueryContext {
            side,
            entity_id,
            match_started_at: t.match_started_at().expect("active match"),
        };
        t.card_related_context(REMNANT, Some(&query)).condition_note
    };
    let own = |t: &Tracker| condition(t, MatchSide::Me, Some(54));
    let opponent = |t: &Tracker| condition(t, MatchSide::Opp, Some(55));
    let ready = Some(hm_contract::presentation::UiText::key("pop.conditionMet"));
    assert_eq!(own(&t), None);
    assert_eq!(opponent(&t), None);
    log(&mut t, &mut p, "@4 ARMOR=2\n@5 ARMOR=5");
    assert_eq!(own(&t), None);
    assert_eq!(opponent(&t), ready);
    assert_eq!(condition(&t, MatchSide::Me, Some(55)), None);
    log(&mut t, &mut p, "@4 ARMOR=3\n@5 ARMOR=2");
    assert_eq!(own(&t), ready);
    assert_eq!(opponent(&t), None);
    log(&mut t, &mut p, "@4 ARMOR=0\n@5 ARMOR=3");
    assert_eq!(own(&t), None);
    assert_eq!(opponent(&t), ready);

    log(&mut t, &mut p, ">PLAY 55 0\n@55 z=PLAY\n.");
    assert_eq!(opponent(&t), None);
    assert_eq!(condition(&t, MatchSide::Opp, None), None);
}

#[test]
fn remnant_records_the_resolved_abilities_per_play_without_proving_starting_cthun() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    log(
        &mut t,
        &mut p,
        "+54 BE_EVENT_107\n:p=2\n:t=M\n:z=HAND\n\
         +55 BE_EVENT_107\n:p=2\n:t=M\n:z=HAND\n\
         >PLAY 54 0\n@54 z=PLAY\n>POWER 54 0\n\
         @3 CTHUN_ABILITY1_USED=1\n\
         +80 BE_013t1\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=54\n:CREATOR_DBID=132533\n\
         >POWER 80 0\n.\n.\n\
         >POWER 54 0\n>TRIGGER 54 0\n+81 BE_013t3\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=54\n:CREATOR_DBID=132533\n\
         >POWER 81 0\n.\n.\n.",
    );
    let pending = played_ability_pool(&t, REMNANT);
    assert_eq!(pending.title_key.as_deref(), Some("counter.cthunAbilities"));
    assert_eq!(pending.cards.len(), 4);

    log(&mut t, &mut p, ".");
    let resolved = played_ability_pool(&t, REMNANT);
    assert_eq!(resolved.title_key.as_deref(), Some("pop.playedChoice"));
    assert_eq!(
        resolved
            .cards
            .iter()
            .map(|card| card.card_id.as_str())
            .collect::<Vec<_>>(),
        ["BE_013t1", "BE_013t3"],
    );
    assert!(!proved(&t, MatchSide::Opp));

    log(
        &mut t,
        &mut p,
        ">PLAY 55 0\n@55 z=PLAY\n>POWER 55 0\n\
         @3 CTHUN_ABILITY1_USED=1\n\
         +82 BE_013t4\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=55\n:CREATOR_DBID=132663\n\
         >POWER 82 0\n.\n.\n.",
    );
    let unproved = played_ability_pool(&t, REMNANT);
    assert_eq!(
        unproved.title_key.as_deref(),
        Some("counter.cthunAbilities")
    );
    assert_eq!(unproved.cards.len(), 4);
    assert!(!proved(&t, MatchSide::Opp));
}

#[test]
fn dark_deacon_records_the_executed_token_for_the_same_battlecry() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    log(
        &mut t,
        &mut p,
        "+54\n:p=2\n:t=M\n:z=HAND\n+55 BE_012\n:p=2\n:t=M\n:z=HAND\n\
         >PLAY 54 0\n~54 BE_012\n:POWERED_UP=1\n@54 z=PLAY\n@54 POWERED_UP=0\n\
         >POWER 54 0\n+81 BE_013t4\n:p=2\n:t=S\n:z=PLAY\n:CREATOR=54\n:CREATOR_DBID=132348\n\
         >POWER 81 0\n@3 4770=1\n.\n.",
    );
    assert_eq!(played_ability_pool(&t, DEACON).cards.len(), 4);
    log(&mut t, &mut p, ".");
    let resolved = played_ability_pool(&t, DEACON);
    assert_eq!(resolved.title_key.as_deref(), Some("pop.playedChoice"));
    assert_eq!(resolved.cards.len(), 1);
    assert_eq!(resolved.cards[0].card_id, "BE_013t4");
    assert!(!proved(&t, MatchSide::Opp));

    log(
        &mut t,
        &mut p,
        ">PLAY 55 0\n@55 z=PLAY\n>POWER 55 0\n\
         +82 BE_013t4\n:p=2\n:t=S\n:z=PLAY\n:CREATOR=54\n:CREATOR_DBID=132348\n\
         >POWER 82 0\n.\n.\n.",
    );
    assert_eq!(played_ability_pool(&t, DEACON).cards.len(), 4);
    assert!(!proved(&t, MatchSide::Opp));
}

#[test]
fn cthun_battlecries_record_their_own_ability_and_spawn_proves_starting_cthun() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    log(
        &mut t,
        &mut p,
        "+54 BE_204\n:p=2\n:t=M\n:z=HAND\n+55 BE_014\n:p=2\n:t=M\n:z=HAND\n\
         +56 BE_204\n:p=2\n:t=M\n:z=HAND\n\
         >PLAY 54 0\n@54 z=PLAY\n>POWER 54 0\n>TRIGGER 54 0\n\
         +80 BE_013t1\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=54\n:CREATOR_DBID=128215\n\
         >POWER 80 0\n@3 CTHUN_ABILITY1_USED=1\n.\n.\n.",
    );
    assert_eq!(played_ability_pool(&t, SLITHERER).cards.len(), 4);

    log(&mut t, &mut p, ".");
    let played = played_ability_pool(&t, SLITHERER);
    assert_eq!(played.title_key.as_deref(), Some("pop.playedChoice"));
    assert_eq!(played.cards.len(), 1);
    assert_eq!(played.cards[0].card_id, "BE_013t1");
    assert!(!proved(&t, MatchSide::Opp));

    log(
        &mut t,
        &mut p,
        ">PLAY 55 0\n@55 z=PLAY\n>POWER 55 0\n@3 CTHUN_ABILITY2_USED=1\n.\n.",
    );
    let played = played_ability_pool(&t, SPAWN);
    assert_eq!(played.title_key.as_deref(), Some("pop.playedChoice"));
    assert_eq!(played.cards.len(), 1);
    assert_eq!(played.cards[0].card_id, "BE_013t2");
    assert!(proved(&t, MatchSide::Opp));
    assert!(!proved(&t, MatchSide::Me));

    log(
        &mut t,
        &mut p,
        ">PLAY 56 0\n@56 z=PLAY\n>POWER 56 0\n\
         +81 BE_013t4\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=54\n:CREATOR_DBID=128215\n\
         >POWER 81 0\n.\n.\n.",
    );
    assert_eq!(played_ability_pool(&t, SLITHERER).cards.len(), 4);
}

#[test]
fn watch_over_records_both_cthun_abilities_in_one_spell_power() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    log(
        &mut t,
        &mut p,
        "+54 BE_778\n:p=2\n:t=S\n:z=HAND\n>PLAY 54 0\n@54 z=PLAY\n>POWER 54 0\n\
         +80 BE_013t3\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=54\n:CREATOR_DBID=131357\n\
         >POWER 80 0\n+81 BE_013t6\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=80\n:CREATOR_DBID=132343\n\
         >POWER 81 0\n@3 CTHUN_ABILITY3_USED=1\n.\n.\n\
         @3 CTHUN_ABILITY4_USED=1\n\
         +82 BE_013t4\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=54\n:CREATOR_DBID=131357\n\
         >POWER 82 0\n.\n.",
    );
    assert_eq!(played_ability_pool(&t, WATCH_OVER).cards.len(), 4);

    log(&mut t, &mut p, ".");
    let played = played_ability_pool(&t, WATCH_OVER);
    assert_eq!(played.title_key.as_deref(), Some("pop.playedChoice"));
    assert_eq!(
        played
            .cards
            .iter()
            .map(|card| card.card_id.as_str())
            .collect::<Vec<_>>(),
        ["BE_013t3", "BE_013t4"]
    );
    assert!(!proved(&t, MatchSide::Opp));
}

fn triggered_abilities(t: &Tracker, source: &str) -> Option<Vec<String>> {
    let detail = t.opponent_row_details(
        source,
        Some(&hm_contract::types::CardQueryContext {
            side: MatchSide::Opp,
            entity_id: None,
            match_started_at: t.match_started_at().expect("active match"),
        }),
    );
    assert!(detail.played_choice.is_none());
    (!detail.trigger_reveals.is_empty()).then(|| {
        detail
            .trigger_reveals
            .into_iter()
            .map(|card| card.card_id)
            .collect()
    })
}

#[test]
fn cthun_delayed_ritual_waits_for_the_linked_skill_and_keeps_other_copies_separate() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    log(
        &mut t,
        &mut p,
        "+54 BE_726\n:p=2\n:t=S\n:z=HAND\n+55 BE_726\n:p=2\n:t=S\n:z=HAND\n\
         >PLAY 54 0\n@54 z=PLAY\n@54 z=GRAVEYARD\n.\n@1 TURN=10\n\
         >TRIGGER 54 0\n@3 CTHUN_ABILITY3_USED=1\n.",
    );
    assert_eq!(triggered_abilities(&t, RITUAL), None);

    log(
        &mut t,
        &mut p,
        ">TRIGGER 54 0\n\
         +80 BE_013t3\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=54\n:CREATOR_DBID=130281\n\
         >POWER 80 0\n+81 BE_013t6\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=80\n\
         >POWER 81 0\n.\n.",
    );
    assert_eq!(triggered_abilities(&t, RITUAL), None);
    log(&mut t, &mut p, ".");
    assert_eq!(
        triggered_abilities(&t, RITUAL),
        Some(vec!["BE_013t3".to_owned()])
    );
    assert_eq!(played_ability_pool(&t, RITUAL).cards.len(), 4);
    assert!(!proved(&t, MatchSide::Opp));

    log(
        &mut t,
        &mut p,
        ">PLAY 55 0\n@55 z=PLAY\n@55 z=GRAVEYARD\n.\n\
         >TRIGGER 54 0\n\
         +82 BE_013t4\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=54\n:CREATOR_DBID=130281\n\
         >POWER 82 0\n.\n.\n\
         >TRIGGER 55 0\n\
         +83 BE_013t2\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=55\n:CREATOR_DBID=131262\n\
         >POWER 83 0\n.\n.",
    );
    assert_eq!(triggered_abilities(&t, RITUAL), None);
    log(
        &mut t,
        &mut p,
        ">TRIGGER 55 0\n\
         +84 BE_013t1\n:p=1\n:t=S\n:z=SETASIDE\n:CREATOR=55\n:CREATOR_DBID=130281\n\
         >POWER 84 0\n.\n.",
    );
    assert_eq!(triggered_abilities(&t, RITUAL), None);

    log(
        &mut t,
        &mut p,
        ">TRIGGER 55 0\n\
         +85 BE_013t4\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=55\n:CREATOR_DBID=130281\n\
         >POWER 85 0\n.\n.",
    );
    assert_eq!(
        triggered_abilities(&t, RITUAL),
        Some(vec!["BE_013t4".to_owned()])
    );
}

#[test]
fn cthun_delayed_lash_keeps_repeated_actual_skills_after_its_final_attack() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    log(
        &mut t,
        &mut p,
        "+54 BE_771\n:p=2\n:t=W\n:z=HAND\n>PLAY 54 0\n@54 z=PLAY\n.\n",
    );
    for token in [80, 81] {
        let leave_play = if token == 81 { "@54 z=GRAVEYARD\n" } else { "" };
        log(
            &mut t,
            &mut p,
            &format!(
                ">TRIGGER 54 0\n{leave_play}\
                 +{token} BE_013t4\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=54\n:CREATOR_DBID=131262\n\
                 >POWER {token} 0\n.\n."
            ),
        );
    }
    assert_eq!(
        triggered_abilities(&t, LASH),
        Some(vec!["BE_013t4".to_owned(), "BE_013t4".to_owned()])
    );
    assert_eq!(played_ability_pool(&t, LASH).cards.len(), 4);

    log(&mut t, &mut p, "@54 z=HAND\n>PLAY 54 0\n@54 z=PLAY\n.");
    assert_eq!(triggered_abilities(&t, LASH), None);
}

#[test]
fn executed_linked_ability_proves_both_sides_even_if_the_used_bit_was_already_set() {
    for (side, owner, player_entity, source) in
        [(MatchSide::Me, 1, 2, 51), (MatchSide::Opp, 2, 3, 50)]
    {
        let mut t = tracker();
        let mut p = begin(&mut t);
        let events = log(
            &mut t,
            &mut p,
            &format!(
                "@{player_entity} CTHUN_ABILITY4_USED=1\n~{source} BE_EVENT_106\n\
                 >POWER {source} 0\n>TRIGGER {source} 0\n+83\n:p={owner}\n:t=S\n:z=SETASIDE\n\
                 ~83 BE_013t4\n:CREATOR={source}\n:CREATOR_DBID=132663\n\
                 >POWER 83 0\n.\n.\n."
            ),
        );
        let receipts = ability_events(&events);
        assert!(
            matches!(receipts.as_slice(), [(s, pid, _, "BE_013t4")] if *s == source && *pid == owner)
        );
        assert!(proved(&t, side));
        assert!(t.opp_vm().deck_known.is_empty());
    }
}

#[test]
fn sealed_casts_without_attributable_execution_leave_the_condition_unknown() {
    for (label, before, inside, after_power) in [
        ("mana only", "", "@3 RESOURCES=6", ""),
        ("other controller", "", "@2 CTHUN_ABILITY1_USED=1", ""),
        ("unchanged used bit", "@3 4760=1", "@3 CTHUN_ABILITY2_USED=1", ""),
        ("tag from entity definition", "", "%3 \n:CTHUN_ABILITY2_USED=1", ""),
        ("different power source", "", "+80 BE_013\n:p=2\n:t=M\n:z=PLAY\n>POWER 80 0\n@3 CTHUN_ABILITY3_USED=1\n.", ""),
        ("skill token from another entity", "", "+83 BE_013t4\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=51\n>POWER 83 0\n.", ""),
        ("trigger from another entity", "", "+52 BE_EVENT_106\n:p=2\n:t=S\n:z=PLAY\n>TRIGGER 52 0\n+83 BE_013t4\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=50\n:CREATOR_DBID=132663\n>POWER 83 0\n.\n.", ""),
        ("conflicting creator DBF", "", "+83 BE_013t4\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=50\n:CREATOR_DBID=132533\n>POWER 83 0\n.", ""),
        ("counter reported before PLAY closes", "", "@3 CTHUN_ABILITY1_USED=1", "@50 COUNTER=1"),
    ] {
        let mut t = tracker();
        let mut p = begin(&mut t);
        let events = log(&mut t, &mut p, &format!("{before}\n{OPEN_OPP_SEAL}\n{inside}\n.\n{after_power}\n."));
        assert!(ability_events(&events).is_empty(), "{label}");
        assert!(!proved(&t, MatchSide::Opp), "{label}");
        assert!(t.opp_vm().deck_known.is_empty(), "{label}");
    }
}

#[test]
fn a_standalone_trigger_does_not_prove_a_seal_resolution() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    let events = log(
        &mut t,
        &mut p,
        "~50 BE_EVENT_106\n@50 z=PLAY\n>TRIGGER 50 0\n@3 CTHUN_ABILITY1_USED=1\n\
         +83 BE_013t1\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=50\n:CREATOR_DBID=132663\n\
         >POWER 83 0\n.\n.",
    );
    assert!(ability_events(&events).is_empty());
    assert!(!proved(&t, MatchSide::Opp));
}

#[test]
fn a_choice_even_if_selected_does_not_prove_execution() {
    let mut t = tracker();
    let mut p = begin(&mut t);
    log(
        &mut t,
        &mut p,
        &format!("{OPEN_OPP_SEAL}\n+80 BE_013t1\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=50"),
    );
    let mut events = Vec::new();
    for text in [
        "id=4 Player=UNKNOWN HUMAN PLAYER TaskList=10 ChoiceType=GENERAL CountMin=1 CountMax=1",
        "Source=[entityName=Seal id=50 zone=PLAY zonePos=0 cardId=BE_EVENT_106 player=2]",
        "Entities[0]=[entityName=Skill id=80 zone=SETASIDE zonePos=0 cardId=BE_013t1 player=2]",
    ] {
        parse(&mut p, &mut events, "EntityChoices", text);
    }
    for text in [
        "id=4 Player=UNKNOWN HUMAN PLAYER EntitiesCount=1",
        "Entities[0]=[entityName=Skill id=80 zone=SETASIDE zonePos=0 cardId=BE_013t1 player=2]",
    ] {
        parse(&mut p, &mut events, "EntitiesChosen", text);
    }
    assert!(events
        .iter()
        .any(|event| matches!(event, PowerEvent::DiscoverEnd { choice_id: Some(4) })));
    t.feed_power_events(&events, false, true);
    assert!(ability_events(&log(&mut t, &mut p, ".\n.")).is_empty());
    assert!(!proved(&t, MatchSide::Opp));
}

fn reconnect(t: &mut Tracker) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    let mut events = lines(
        &mut p,
        "CREATE_GAME\nGameEntity EntityID=1\n:STEP=MAIN_ACTION\n:TURN=6\n\
         Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n\
         Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n:CURRENT_PLAYER=1\n:CTHUN_ABILITY1_USED=1\n\
         +50 BE_EVENT_106\n:p=2\n:t=S\n:z=GRAVEYARD\n\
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
    assert!(events.iter().any(|event| matches!(
        event,
        PowerEvent::GameStart {
            reconnect: Some(true),
            ..
        }
    )));
    t.feed_power_events(&events, false, true);
    p
}

#[test]
fn reconnect_keeps_only_completed_cast_evidence_and_new_games_clear_it() {
    for closed in [false, true] {
        let mut t = tracker();
        let mut p = begin(&mut t);
        t.on_scene(Some("GAMEPLAY".into()));
        log(
            &mut t,
            &mut p,
            &format!("{OPEN_OPP_SEAL}\n@3 CTHUN_ABILITY1_USED=1\n."),
        );
        if closed {
            log(&mut t, &mut p, ".");
        }
        assert_eq!(proved(&t, MatchSide::Opp), closed);
        t.on_scene(Some("HUB".into()));
        t.on_scene(Some("GAMEPLAY".into()));

        let mut p = reconnect(&mut t);
        assert_eq!(proved(&t, MatchSide::Opp), closed);
        let orphan = log(&mut t, &mut p, "+81 BE_013t3\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=50\n:CREATOR_DBID=132663\n>POWER 81 0\n@3 CTHUN_ABILITY3_USED=1\n.");
        assert!(ability_events(&orphan).is_empty());
        assert_eq!(proved(&t, MatchSide::Opp), closed);
        assert!(t.opp_vm().deck_known.is_empty());

        begin(&mut t);
        assert!(!proved(&t, MatchSide::Opp));
    }

    let mut cold = tracker();
    reconnect(&mut cold);
    assert!(!proved(&cold, MatchSide::Opp));
}
