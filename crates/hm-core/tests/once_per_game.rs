//! U-8 每局一次：从手牌打出且没被反制（战吼）、施放完成且没被反制（法术）才算用掉；同名族（剥 `CORE_` / `VAN_`）共用一次，
//! 按打出 / 施放的那一方记；用掉之后这张牌的候选与关联不出。
//!
//! 区移动经 [`PowerLogParser`] 产生后喂 [`Tracker`]；被拉上场是无 PLAY 块的进场，打出是 PLAY 块。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use hm_core::types::MatchSide::{Me, Opp};
use std::path::PathBuf;

fn card(id: &str, dbf_id: i64, card_type: &str, races: &[&str]) -> CardData {
    CardData {
        id: id.into(),
        dbf_id,
        name: format!("卡{id}"),
        cost: 2,
        card_type: Some(card_type.into()),
        races: (!races.is_empty()).then(|| races.iter().map(|r| (*r).to_owned()).collect()),
        collectible: true,
        ..CardData::default()
    }
}

fn new_tracker() -> Tracker {
    let rules = RuleSet::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules"),
    );
    assert!(rules.rule_data_issues().is_empty());
    let db = MapCardsDb::from_cards([
        card("RLK_803", 1, "MINION", &[]),
        card("GIFT_01", 2, "MINION", &[]),
        card("CORE_GIFT_01", 3, "MINION", &[]),
        card("TOY_385", 4, "MINION", &["DRAGON"]),
        card("UNG_028t", 5, "SPELL", &[]),
        card("D1", 6, "MINION", &["DRAGON"]),
    ]);
    Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(rules))
}

fn feed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
}

fn close_def(text: &str) -> String {
    let last = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    if last.starts_with(':') || last.starts_with(['+', '~', '!', '%']) {
        format!("{}\n@1 STEP=MAIN_ACTION", text.trim_end())
    } else {
        text.to_string()
    }
}

fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    feed(t, &scenario::lines(p, &close_def(text)));
}

fn play(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n.")
}

fn begun() -> (Tracker, PowerLogParser) {
    let mut t = new_tracker();
    let mut p = PowerLogParser::new();
    feed(&mut t, &header(&mut p));
    feed(
        &mut t,
        &[PowerEvent::LocalPlayer {
            player_id: 1,
            name: Some("Me#1".into()),
        }],
    );
    log(
        &mut t,
        &mut p,
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
    );
    (t, p)
}

fn into_play(eid: i64, card_id: &str, controller: i64, being_played: bool) -> String {
    let create = format!("+{eid} {card_id}\n:p={controller}\n:t=M\n:z=HAND");
    if being_played {
        format!("{create}\n{}", play(eid))
    } else {
        format!("{create}\n@{eid} z=PLAY")
    }
}

/// 罗曼斯：被拉上场不算，从手牌打出才算；按打出方记，用掉之后这一方的候选不出。
#[test]
fn battlecry_is_used_only_when_played_from_hand() {
    let (mut t, mut p) = begun();
    log(&mut t, &mut p, &into_play(60, "RLK_803", 1, false));
    assert!(!t.once_per_game_used(Me, "RLK_803"), "被拉上场不算");
    log(&mut t, &mut p, &into_play(61, "RLK_803", 1, true));
    assert!(t.once_per_game_used(Me, "RLK_803"));
    assert!(!t.once_per_game_used(Opp, "RLK_803"), "按打出方记");
    assert!(t.dynamic_related_for("RLK_803", Me, None).is_none());
}

/// 哈斯·石酒：对手打出原版后，对手的核心版也算用过；我方不受影响。
#[test]
fn same_name_family_shares_one_use_per_side() {
    let (mut t, mut p) = begun();
    log(&mut t, &mut p, &into_play(70, "GIFT_01", 2, true));
    assert!(t.once_per_game_used(Opp, "CORE_GIFT_01"));
    assert!(!t.once_per_game_used(Me, "GIFT_01"));
}

/// 扎里米：本局已召唤过 8 条其他龙才算用掉，7 条不算；卡文是“召唤”，被拉上场的龙也算（复审 H-34）。
#[test]
fn zarimi_needs_eight_other_dragons() {
    for (others, played, used) in [(7, true, false), (8, true, true), (8, false, true)] {
        let (mut t, mut p) = begun();
        for i in 0..others {
            log(&mut t, &mut p, &into_play(100 + i, "D1", 1, played));
        }
        log(&mut t, &mut p, &into_play(90, "TOY_385", 1, true));
        assert_eq!(
            t.once_per_game_used(Me, "TOY_385"),
            used,
            "其他龙 {others} 条，打出 {played}"
        );
    }
}

/// 时空扭曲：施放完成即用掉。
#[test]
fn spell_is_used_when_the_cast_completes() {
    let (mut t, mut p) = begun();
    log(
        &mut t,
        &mut p,
        &format!("+80 UNG_028t\n:p=1\n:t=S\n:z=HAND\n{}", play(80)),
    );
    assert!(t.once_per_game_used(Me, "UNG_028t"));
}
