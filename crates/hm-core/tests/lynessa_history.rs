use std::path::Path;

use hm_contract::types::{MatchSide, PoolSource};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{ctx, lines, named_card, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;

const LYNESSA: &str = "LOOT_216";

fn start(synthesized: bool) -> (Tracker, PowerLogParser) {
    let rules = RuleSet::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"));
    let db = MapCardsDb::from_cards([
        named_card(7, LYNESSA, 45_539, "MINION"),
        named_card(2, "BT_025", 56_555, "SPELL"),
        named_card(2, "BT_292", 57_546, "SPELL"),
        named_card(2, "SW_316", 64_525, "SPELL"),
        named_card(9, "BT_024", 56_554, "SPELL"),
        named_card(1, "CS2_087", 70, "SPELL"),
    ]);
    let mut tracker = Tracker::new(Box::new(db))
        .with_rules(Box::new(rules))
        .with_now(Box::new(|| 36_000_000));
    let mut parser = PowerLogParser::new();
    let mut header = ranked_header(&mut parser);
    if synthesized {
        let synthesized = header
            .iter_mut()
            .find_map(|event| match event {
                PowerEvent::GameStart { synthesized, .. } => Some(synthesized),
                _ => None,
            })
            .expect("game start");
        *synthesized = Some(true);
    }
    header.push(PowerEvent::GameMeta {
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        build_number: Some(258_741),
        scenario_id: None,
    });
    tracker.feed_power_events(&header, false, true);
    feed(
        &mut tracker,
        &mut parser,
        "+4 HERO_04\n:p=1\n:t=H\n:z=PLAY\n+5 HERO_04\n:p=2\n:t=H\n:z=PLAY\n\
         @2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n+22 CS2_101t\n:p=1\n:t=M\n:z=PLAY\n\
         +23 CS2_101t\n:p=2\n:t=M\n:z=PLAY\n@1 TURN=5\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
         +80 BT_292\n:p=1\n:t=S\n:z=HAND\n+81 LOOT_216\n:p=1\n:t=M\n:z=HAND\n\
         +83 LOOT_216\n:p=2\n:t=M\n:z=HAND\n+84 LOOT_216\n:p=2\n:t=M\n:z=HAND\n\
         @83 ZONE_POSITION=1\n@84 ZONE_POSITION=2",
    );
    (tracker, parser)
}

fn feed(tracker: &mut Tracker, parser: &mut PowerLogParser, log: &str) {
    tracker.feed_power_events(&lines(parser, log), false, true);
}

fn casts(tracker: &Tracker, side: MatchSide, entity: Option<i64>) -> Option<Vec<String>> {
    let query = ctx(side, entity);
    let detail = if side == MatchSide::Opp && entity.is_none() {
        tracker.opponent_row_details(LYNESSA, Some(&query))
    } else {
        tracker.card_related_context(LYNESSA, Some(&query))
    };
    let pool = detail.dynamic?;
    assert_eq!(pool.pool_source, Some(PoolSource::Cast));
    Some(pool.cards.into_iter().map(|card| card.card_id).collect())
}

#[test]
fn lynessa_counts_only_successful_manual_friendly_minion_casts_for_that_side() {
    let (mut tracker, mut parser) = start(false);
    feed(
        &mut tracker,
        &mut parser,
        ">PLAY 80 22\n@80 z=PLAY\n@80 z=GRAVEYARD\n.\n@1 TURN=6\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
         +70 BT_025\n:p=2\n:t=S\n:z=HAND\n>PLAY 70 0\n@70 z=PLAY\n@70 CARD_TARGET=23",
    );
    assert!(casts(&tracker, MatchSide::Opp, Some(83)).is_none_or(|cards| cards.is_empty()));
    feed(
        &mut tracker,
        &mut parser,
        "@70 z=GRAVEYARD\n.\n\
         +71 BT_025\n:p=2\n:t=S\n:z=HAND\n>PLAY 71 23\n@71 z=PLAY\n@71 z=GRAVEYARD\n.\n\
         +72 BT_292\n:p=2\n:t=S\n:z=HAND\n>PLAY 72 22\n@72 z=PLAY\n@72 z=GRAVEYARD\n.\n\
         +73 SW_316\n:p=2\n:t=S\n:z=HAND\n>PLAY 73 23\n@73 z=PLAY\n@73 COUNTER=1\n@73 z=GRAVEYARD\n.\n\
         +74 BT_024\n:p=2\n:t=S\n:z=HAND\n>PLAY 74 5\n@74 z=PLAY\n@74 z=GRAVEYARD\n.\n\
         +90 CS2_087\n:p=2\n:t=S\n:z=DECK\n>TRIGGER 23 0\n>POWER 90 23\n@90 z=PLAY\n@90 z=GRAVEYARD\n.\n.",
    );
    assert_eq!(
        casts(&tracker, MatchSide::Me, Some(81)).expect("own cast"),
        ["BT_292"]
    );
    assert_eq!(
        casts(&tracker, MatchSide::Opp, Some(83)).expect("enemy casts"),
        ["BT_025", "BT_025"]
    );
    feed(
        &mut tracker,
        &mut parser,
        ">PLAY 83 0\n@83 z=PLAY\n>POWER 83 0\n+91 BT_025\n:p=2\n:t=S\n:z=CREATED\n\
         >POWER 91 83\n@91 z=PLAY\n@91 z=GRAVEYARD\n.\n.\n.\n\
         +76 CS2_087\n:p=2\n:t=S\n:z=HAND\n>PLAY 76 23\n@76 z=PLAY\n@76 z=GRAVEYARD\n.",
    );
    assert_eq!(
        casts(&tracker, MatchSide::Opp, None).expect("first played row"),
        ["BT_025", "BT_025"]
    );
    assert_eq!(
        casts(&tracker, MatchSide::Opp, Some(84)).expect("current hand copy"),
        ["BT_025", "BT_025", "CS2_087"]
    );
    feed(&mut tracker, &mut parser, ">PLAY 84 0\n@84 z=PLAY\n.");
    assert_eq!(
        casts(&tracker, MatchSide::Opp, None).expect("second played row"),
        ["BT_025", "BT_025", "CS2_087"]
    );
}

#[test]
fn lynessa_hides_incomplete_history_instead_of_guessing_occurrences() {
    for synthesized in [false, true] {
        let (mut tracker, mut parser) = start(synthesized);
        feed(
            &mut tracker,
            &mut parser,
            ">PLAY 80 22\n@80 z=PLAY\n@80 z=GRAVEYARD\n.",
        );
        if !synthesized {
            assert_eq!(
                casts(&tracker, MatchSide::Me, Some(81)).expect("known cast"),
                ["BT_292"]
            );
            // Knowing one copy of this spell is eligible does not identify the other cast's target.
            feed(
                &mut tracker,
                &mut parser,
                "+82 BT_292\n:p=1\n:t=S\n:z=HAND\n>PLAY 82 122\n@82 z=PLAY\n@82 z=GRAVEYARD\n.",
            );
        }
        assert!(casts(&tracker, MatchSide::Me, Some(81)).is_none());
    }
}
