use hm_contract::types::{CardQueryContext, MatchSide};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::{lines, ranked_header};
use hm_core::tracker::Tracker;

const CHAMPIONS: &str = "WON_113";
const ALLIANCE: [&str; 5] = ["AT_072", "EX1_350", "EX1_383", "EX1_559", "LOE_077"];
const HORDE: [&str; 5] = ["BAR_080", "EX1_016", "EX1_110", "EX1_414", "RLK_593"];

fn check_champions(mut tracker: Tracker, game: &str, format: &str, source: &str) {
    let mut parser = PowerLogParser::new();
    let mut header = ranked_header(&mut parser);
    header.push(PowerEvent::GameMeta {
        game_type: Some(game.into()),
        format_type: Some(format.into()),
        build_number: Some(258_741),
        scenario_id: None,
    });
    tracker.feed_power_events(&header, false, true);
    let (actor, branch_open, branch_close) = if source == CHAMPIONS {
        (80, String::new(), "")
    } else {
        (
            81,
            format!("+81 {source}\n:p=2\n:t=S\n:CREATOR=80\n:z=SETASIDE\n>POWER 81 0\n"),
            ".\n",
        )
    };
    let (real, printed) = if source == "WON_113b" {
        ("BAR_080", 5)
    } else {
        ("LOE_077", 3)
    };
    let play = format!(
        "+4 HERO_08\n:p=1\n:t=H\n:z=PLAY\n+5 HERO_09\n:p=2\n:t=H\n:z=PLAY\n\
         @2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n@1 TURN=9\n@3 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
         +92 {real}\n:p=2\n:t=M\n:z=HAND\n+80 {CHAMPIONS}\n:p=2\n:t=S\n:z=HAND\n\
         >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n{branch_open}\
         +90\n:p=2\n:t=M\n:z=SETASIDE\n@90 CREATOR={actor}\n@90 DISPLAYED_CREATOR={actor}\n@90 z=HAND\n\
         {branch_close}.\n@80 z=GRAVEYARD\n.\n@90 ZONE_POSITION=2",
    );
    tracker.feed_power_events(&lines(&mut parser, &play), false, true);
    let hand = tracker.opp_vm().hand;
    let gained = hand
        .iter()
        .find(|row| row.entity_id == 90)
        .expect("added card");
    assert!(gained.card_id.is_none());
    assert_eq!(gained.creator_card_id.as_deref(), Some(source));
    assert_eq!(gained.cost_delta, Some(-2));
    assert_eq!(
        hand.iter()
            .find(|row| row.entity_id == 92)
            .expect("original copy")
            .cost,
        Some(printed)
    );

    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: Some(90),
        match_started_at: tracker.match_started_at().expect("active match"),
    };
    let related = tracker
        .card_related_context(source, Some(&query))
        .dynamic
        .expect("fixed pool");
    let mut actual: Vec<_> = related
        .cards
        .iter()
        .map(|card| card.card_id.as_str())
        .collect();
    actual.sort_unstable();
    let mut expected = match source {
        "WON_113a" => ALLIANCE.to_vec(),
        "WON_113b" => HORDE.to_vec(),
        _ => ALLIANCE.into_iter().chain(HORDE).collect(),
    };
    expected.sort_unstable();
    assert_eq!(actual, expected);
    assert!(related
        .cards
        .iter()
        .all(|card| card.generation_discount == Some(2)));

    let reveal = format!("~90 {real}\n:p=2\n:t=M\n:z=HAND\n@90 ZONE_POSITION=2");
    tracker.feed_power_events(&lines(&mut parser, &reveal), false, true);
    let read_cost = |tracker: &Tracker| {
        tracker
            .opp_vm()
            .hand
            .into_iter()
            .find(|row| row.entity_id == 90)
            .expect("revealed copy")
            .cost
    };
    assert_eq!(read_cost(&tracker), Some(printed - 2));
    tracker.feed_power_events(&lines(&mut parser, "@90 COST=0"), false, true);
    assert_eq!(read_cost(&tracker), Some(0));
}

#[test]
fn champions_each_branch_has_five_fixed_results_and_only_new_cards_get_discount() {
    use hm_core::rules::RuleSet;
    use hm_core::test_support::{scenario::named_card, MapCardsDb};
    use std::path::Path;

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
    let rules = RuleSet::load(&path);
    for source in [CHAMPIONS, "WON_113a", "WON_113b"] {
        let minion = |(ix, id): (usize, &str)| {
            let cost = match id {
                "LOE_077" => 3,
                "BAR_080" => 5,
                _ => 7,
            };
            named_card(cost, id, 1000 + ix as i64, "MINION")
        };
        let db = MapCardsDb::from_cards(
            ALLIANCE
                .into_iter()
                .chain(HORDE)
                .enumerate()
                .map(minion)
                .chain([
                    named_card(4, CHAMPIONS, 102_657, "SPELL"),
                    named_card(4, "WON_113a", 118_312, "SPELL"),
                    named_card(4, "WON_113b", 118_313, "SPELL"),
                ]),
        );
        let tracker = Tracker::new(Box::new(db))
            .with_rules(Box::new(rules.clone()))
            .with_now(Box::new(|| 36_000_000));
        check_champions(tracker, "GT_RANKED", "FT_WILD", source);
    }
}
