//! R26 构筑机制回归：奥术封印与克苏恩技能证据、古神低语永久减费、奥迪尔隔离区符文进度、辛艾萨莉之火牌库替换、鲁妮时间穿越与节拍侏儒抽牌费用锁定。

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

mod arcane_seal {
    use super::shared_rules;
    use hm_contract::types::{HighlightTargetZone, MatchSide};
    use hm_core::events::PowerEvent;
    use hm_core::log::power::PowerLogParser;
    use hm_core::test_support::scenario::{lines, named_card, parse, ranked_header};
    use hm_core::test_support::MapCardsDb;
    use hm_core::tracker::Tracker;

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
        Tracker::new(Box::new(cards))
            .with_rules(Box::new(shared_rules().clone()))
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

    fn seal_detail(
        t: &Tracker,
        side: MatchSide,
    ) -> hm_core::tracker::card_details::CardRelatedContext {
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
                PowerEvent::CthunAbilitiesResolved {
                    source_card_id,
                    source,
                    controller,
                    block_seq,
                    ability_card_ids,
                } if source_card_id == "BE_EVENT_106" && ability_card_ids.len() == 1 => Some((
                    *source,
                    *controller,
                    block_seq.get(),
                    ability_card_ids[0].as_str(),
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
        log(
            &mut t,
            &mut p,
            "@30 z=HAND\n>PLAY 30 0\n~30 BE_013\n:p=2\n:t=M\n:z=PLAY\n.",
        );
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
                    is_play: true,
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

        // 独立的当前牌库揭示仍驱动普通关联高亮。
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
        assert!(events.iter().any(|event| matches!(
            event,
            PowerEvent::DiscoverEnd {
                choice_id: Some(4),
                ..
            }
        )));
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
}

mod whispers_cost {
    use super::shared_rules;
    use hm_contract::types::{DeckKnownCardVM, MatchSide};
    use hm_core::events::PowerEvent;
    use hm_core::log::power::PowerLogParser;
    use hm_core::test_support::scenario::{lines, named_card, parse, ranked_header};
    use hm_core::test_support::MapCardsDb;
    use hm_core::tracker::Tracker;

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
        Tracker::new(Box::new(cards))
            .with_rules(Box::new(shared_rules().clone()))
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
                [deck.top_known, deck.bottom_known].concat()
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
             ~21 BE_013\n@21 ZONE_POSITION=1\n~30 BE_017\n~31 BE_784\n@1 STEP=MAIN_ACTION",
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
        log(
            &mut t,
            &mut p,
            "~31 BE_784\n:p=2\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION",
        );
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
             ~21 BE_009\n@21 ZONE_POSITION=1\n~30 BE_017\n@20 COST=9\n\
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
             +30 BE_017\n:p=2\n:t=M\n:z=HAND\n+31 BE_784\n:p=2\n:t=M\n:z=DECK\n:REVEALED=1\n\
             +60 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n+61 BE_EVENT_108\n:p=2\n:t=S\n:z=HAND\n\
             @20 COST=9\n@21 ZONE_POSITION=1\n@21 COST=8\n@22 COST=6\n@30 COST=12\n@31 COST=8",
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
            // 重放快照中的敌方手牌可能未携带其它费用修正标签。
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
}

mod uldir_quarantine {
    use hm_contract::types::{CardQueryContext, MatchSide, UiText};
    use hm_core::cards_db::{CardData, RuneCost};
    use hm_core::events::PowerEvent;
    use hm_core::log::power::PowerLogParser;
    use hm_core::test_support::scenario::{lines, named_card, parse, ranked_header};
    use hm_core::test_support::MapCardsDb;
    use hm_core::tracker::Tracker;

    const QUARANTINE: &str = "BE_780";
    const ALL_RUNES: &[&str] = &["rune.blood", "rune.frost", "rune.unholy"];

    struct Game {
        parser: PowerLogParser,
        tracker: Tracker,
    }

    impl Game {
        fn new(game_type: &str, format: Option<&str>) -> Self {
            let rune_card = |id, dbf, kind, blood, frost, unholy| CardData {
                rune_cost: Some(RuneCost {
                    blood,
                    frost,
                    unholy,
                }),
                ..named_card(3, id, dbf, kind)
            };
            let cards = MapCardsDb::from_cards([
                rune_card(QUARANTINE, 131_126, "LOCATION", 1, 1, 1),
                rune_card("BE_325", 129_224, "SPELL", 1, 1, 0),
                rune_card("EDR_813", 114_967, "SPELL", 1, 0, 1),
            ]);
            let mut tracker = Tracker::new(Box::new(cards)).with_now(Box::new(|| 36_000_000));
            let mut parser = PowerLogParser::new();
            tracker.feed_power_events(&ranked_header(&mut parser), false, true);
            tracker.on_power(&PowerEvent::GameMeta {
                build_number: Some(258_741),
                game_type: Some(game_type.into()),
                format_type: format.map(str::to_owned),
                scenario_id: None,
            });
            let mut game = Self { parser, tracker };
            game.feed("@1 STEP=MAIN_READY\n@1 TURN=4\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION");
            game
        }

        fn feed(&mut self, text: &str) {
            let events = lines(&mut self.parser, text);
            self.tracker.feed_power_events(&events, false, true);
        }

        fn play(&mut self, entity: i64, card: &str, player: i64, kind: &str) {
            self.feed(&format!(
                "+{entity} {card}\n:p={player}\n:t={kind}\n:z=HAND\n>PLAY {entity} 0\n@{entity} z=PLAY\n."
            ));
        }

        fn note(&self, entity: i64, side: MatchSide) -> Option<UiText> {
            let query = CardQueryContext {
                side,
                entity_id: Some(entity),
                match_started_at: self
                    .tracker
                    .match_started_at()
                    .expect("the replay has started a match"),
            };
            self.tracker
                .card_related_context(QUARANTINE, Some(&query))
                .condition_note
        }
    }

    fn missing(runes: &[&str]) -> Option<UiText> {
        Some(UiText::with_vars(
            "pop.uldirMissingRunes",
            [(
                "runes",
                UiText::join_key(
                    runes.iter().map(|&key| UiText::key(key)).collect(),
                    "list.sep",
                ),
            )],
        ))
    }

    #[test]
    fn the_rune_requirement_belongs_to_each_location_and_never_relocks_after_use() {
        let mut game = Game::new("GT_RANKED", Some("FT_STANDARD"));
        game.play(100, "EDR_813", 1, "SPELL");
        game.play(101, QUARANTINE, 1, "LOCATION");
        game.play(201, QUARANTINE, 2, "LOCATION");
        assert_eq!(game.note(101, MatchSide::Me), missing(ALL_RUNES));
        assert_eq!(game.note(201, MatchSide::Opp), missing(ALL_RUNES));
        assert_eq!(game.note(201, MatchSide::Me), None);

        game.play(102, "BE_325", 1, "SPELL");
        assert_eq!(game.note(101, MatchSide::Me), missing(&["rune.unholy"]));
        assert_eq!(game.note(201, MatchSide::Opp), missing(ALL_RUNES));

        game.play(103, QUARANTINE, 1, "LOCATION");
        let met = Some(UiText::key("pop.uldirRunesMet"));
        assert_eq!(game.note(101, MatchSide::Me), met);
        assert_eq!(game.note(103, MatchSide::Me), missing(ALL_RUNES));
        game.feed(">POWER 101 0\n@101 DAMAGE=1\n@101 LOCATION_ACTION_COOLDOWN=2\n.");
        assert_eq!(game.note(101, MatchSide::Me), met);

        game.feed("@101 z=HAND");
        assert_eq!(game.note(101, MatchSide::Me), None);
        game.feed(">PLAY 101 0\n@101 z=PLAY\n.");
        assert_eq!(game.note(101, MatchSide::Me), missing(ALL_RUNES));
        assert_eq!(game.note(103, MatchSide::Me), met);
    }

    #[test]
    fn incomplete_observations_only_show_fully_confirmed_unlocks() {
        let mut game = Game::new("GT_RANKED", Some("FT_STANDARD"));
        game.feed("+101 BE_780\n:p=1\n:t=LOCATION\n:z=PLAY");
        assert_eq!(game.note(101, MatchSide::Me), None);
        game.play(102, "BE_325", 1, "SPELL");
        assert_eq!(game.note(101, MatchSide::Me), None);
        game.play(103, "EDR_813", 1, "SPELL");
        assert_eq!(
            game.note(101, MatchSide::Me),
            Some(UiText::key("pop.uldirRunesMet"))
        );

        game.play(104, QUARANTINE, 1, "LOCATION");
        assert_eq!(game.note(104, MatchSide::Me), missing(ALL_RUNES));
        game.play(105, "UNKNOWN_RUNE_COST", 1, "SPELL");
        assert_eq!(game.note(104, MatchSide::Me), None);
        game.play(106, QUARANTINE, 1, "LOCATION");
        assert_eq!(
            game.note(104, MatchSide::Me),
            Some(UiText::key("pop.uldirRunesMet"))
        );
    }

    #[test]
    fn only_confirmed_hand_plays_supply_runes_for_each_side() {
        for (player, side) in [(1, MatchSide::Me), (2, MatchSide::Opp)] {
            let mut game = Game::new("GT_RANKED", Some("FT_STANDARD"));
            game.play(101, QUARANTINE, player, "LOCATION");
            game.play(102, "EDR_813", player, "SPELL");
            let needs_frost = missing(&["rune.frost"]);
            assert_eq!(game.note(101, side), needs_frost);

            game.feed(&format!(
                "+103 BE_325\n:p={player}\n:t=SPELL\n:z=DECK\n>POWER 103 0\n@103 z=GRAVEYARD\n."
            ));
            assert_eq!(game.note(101, side), needs_frost);

            game.feed(&format!(
                "+104 BE_325\n:p={player}\n:t=SPELL\n:z=HAND\n>PLAY 104 0\n@104 z=PLAY"
            ));
            assert_eq!(game.note(101, side), needs_frost);
            game.feed(">TRIGGER 201 0\n@104 COUNTER=1\n.\n.");
            assert_eq!(game.note(101, side), needs_frost);

            game.play(105, "BE_325", player, "SPELL");
            assert_eq!(game.note(101, side), Some(UiText::key("pop.uldirRunesMet")));
        }
    }

    #[test]
    fn a_deferred_play_cannot_credit_an_entity_that_reentered_after_it() {
        let mut game = Game::new("GT_RANKED", Some("FT_WILD"));
        game.play(101, QUARANTINE, 1, "LOCATION");
        game.play(102, "EDR_813", 1, "SPELL");
        game.feed("+103 BE_325\n:p=1\n:t=SPELL\n:z=HAND\n>PLAY 103 0\n@103 z=PLAY");
        game.feed("@101 z=HAND\n>PLAY 101 0\n@101 z=PLAY\n.\n.");
        assert_eq!(game.note(101, MatchSide::Me), missing(ALL_RUNES));

        game.play(104, "EDR_813", 1, "SPELL");
        assert_eq!(game.note(101, MatchSide::Me), missing(&["rune.frost"]));
    }

    #[test]
    fn a_play_awaiting_its_outcome_drops_a_location_that_leaves() {
        let mut game = Game::new("GT_RANKED", Some("FT_WILD"));
        game.play(101, QUARANTINE, 1, "LOCATION");
        game.play(102, "EDR_813", 1, "SPELL");
        game.feed(
            "+103 BE_325\n:p=1\n:t=SPELL\n:z=HAND\n>PLAY 103 0\n@103 z=PLAY\n@103 z=GRAVEYARD",
        );
        assert_eq!(game.note(101, MatchSide::Me), missing(&["rune.frost"]));
        game.feed("@101 z=HAND\n>PLAY 101 0\n@101 z=PLAY\n.\n.");
        assert_eq!(game.note(101, MatchSide::Me), missing(ALL_RUNES));
    }

    #[test]
    fn a_reconnected_location_does_not_claim_an_exact_missing_set() {
        let mut game = Game::new("GT_RANKED", Some("FT_STANDARD"));
        game.tracker.on_scene(Some("GAMEPLAY".into()));
        game.play(101, QUARANTINE, 1, "LOCATION");
        game.play(102, "BE_325", 1, "SPELL");
        assert_eq!(game.note(101, MatchSide::Me), missing(&["rune.unholy"]));

        let mut parser = PowerLogParser::new();
        let mut snapshot = lines(
            &mut parser,
            "CREATE_GAME\nGameEntity EntityID=1\n:STEP=MAIN_ACTION\n:TURN=6\n\
             Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n:CURRENT_PLAYER=1\n\
             Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n\
             +101 BE_780\n:p=1\n:t=LOCATION\n:z=PLAY\n@1 STEP=MAIN_ACTION",
        );
        parse(
            &mut parser,
            &mut snapshot,
            "Game",
            "PlayerID=1, PlayerName=Alice#111",
        );
        parse(
            &mut parser,
            &mut snapshot,
            "Game",
            "PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER",
        );
        assert!(snapshot.iter().any(|event| matches!(
            event,
            PowerEvent::GameStart {
                reconnect: Some(true),
                ..
            }
        )));
        game.tracker.feed_power_events(&snapshot, false, true);
        game.parser = parser;
        assert_eq!(game.note(101, MatchSide::Me), None);

        game.play(103, "EDR_813", 1, "SPELL");
        assert_eq!(game.note(101, MatchSide::Me), None);
        game.play(104, "BE_325", 1, "SPELL");
        assert_eq!(
            game.note(101, MatchSide::Me),
            Some(UiText::key("pop.uldirRunesMet"))
        );
    }
}

mod fires_of_zin_azshari {
    use super::shared_rules;
    use hm_contract::types::DeckKnownSource;
    use hm_core::deckstring::DeckDefinition;
    use hm_core::events::PowerEvent;
    use hm_core::log::power::PowerLogParser;
    use hm_core::test_support::{scenario, MapCardsDb};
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
        let rules = shared_rules();
        let tracker = || {
            let cards = MapCardsDb::from_cards([
                scenario::named_card(2, FIRES, 72_632, "SPELL"),
                scenario::named_card(15, REPLACEMENT, 128_389, "MINION"),
                scenario::named_card(0, "CS2_231", 179, "MINION"),
                scenario::named_card(0, "TSC_944e", 74_893, "ENCHANTMENT"),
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
}

mod runi_temporal_guardian {
    use super::shared_rules;
    use hm_contract::types::EffectKind;
    use hm_core::events::PowerEvent;
    use hm_core::log::power::PowerLogParser;
    use hm_core::test_support::scenario::{lines, named_card, ranked_header};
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

    fn make_tracker() -> Tracker {
        let cards = MapCardsDb::from_cards([
            named_card(5, RUNI, 121_676, "MINION"),
            named_card(0, TRAVERSAL, 123_414, "ENCHANTMENT"),
            named_card(0, RETURN_BUFF, 123_415, "ENCHANTMENT"),
            named_card(1, PROTECTOR, 69_705, "MINION"),
        ]);
        Tracker::new(Box::new(cards))
            .with_rules(Box::new(shared_rules().clone()))
            .with_now(Box::new(|| 36_000_000))
    }

    #[test]
    fn observed_temporal_traversal_and_returns_preserve_side_and_entity() {
        for controller in [1, 2] {
            run(make_tracker(), "GT_RANKED", "FT_WILD", controller);
        }
    }

    #[test]
    fn countered_runi_does_not_publish_traversal_or_move_hand_card() {
        let mut tracker = make_tracker();
        let mut parser = PowerLogParser::new();
        tracker.feed_power_events(&ranked_header(&mut parser), false, true);
        feed(
            &mut parser,
            &mut tracker,
            "@1 TURN=10\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
             +50 TIME_EVENT_998\n:p=1\n:t=M\n:z=HAND\n\
             +60 CORE_ICC_038\n:p=1\n:t=M\n:ATK=1\n:HEALTH=1\n:z=HAND\n\
             >PLAY 50 0\n@50 z=PLAY\n@50 COUNTER=1\n@50 z=GRAVEYARD\n.",
        );
        assert!(tracker.effects_vm().is_none());
        assert_eq!(
            tracker.cs.my_hand.get(&60).map(String::as_str),
            Some(PROTECTOR)
        );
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
        assert!(own[0].progress.is_none());
        assert_eq!(
            own[0].keywords,
            Some(vec![hm_contract::presentation::UiText::raw("1")])
        );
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
}

mod metrognome_draw {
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
}
