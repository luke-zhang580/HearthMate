//! `card-support-questions.md` Q17 第 3 批的接线：死亡之翼减费、葛拉卡、基尔加丹按 `TAG_SCRIPT_DATA_NUM_1` / `NUM_2`
//! 记，友方攻击按攻击块、野兽进场按进场计。
//!
//! 区移动经 [`PowerLogParser`] 产生后喂 [`Tracker`]；攻击块与实体标签仍直接构造。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

fn card(id: &str, dbf_id: i64, card_type: &str, races: &[&str]) -> CardData {
    CardData {
        races: (!races.is_empty()).then(|| races.iter().map(|r| (*r).to_owned()).collect()),
        ..hm_core::test_support::scenario::named_card(2, id, dbf_id, card_type)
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
        card("CATA_497e", 10, "ENCHANTMENT", &[]),
        card("TLC_426", 11, "SPELL", &[]),
        card("GDB_145e", 12, "ENCHANTMENT", &[]),
        card("BEAST_A", 13, "MINION", &["BEAST"]),
        card("ALL_A", 14, "MINION", &["ALL"]),
        card("MURLOC_A", 15, "MINION", &["MURLOC"]),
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

fn tag(entity_id: i64, controller: i64, card_id: &str, tag: &str, value: i64) -> PowerEvent {
    PowerEvent::EntityTag {
        pending_one_mana_cancelled: false,
        pending_two_mana_cancelled: false,
        cached_cost: false,
        whispers_cost_blocks: Vec::new(),
        entity_id,
        controller,
        card_id: card_id.into(),
        tag: tag.into(),
        value,
        card_type: Some("ENCHANTMENT".into()),
        zone: Some("PLAY".into()),
    }
}

fn attack(attacker_controller: i64, attacker_is_hero: bool) -> PowerEvent {
    PowerEvent::Attack {
        attacker_controller,
        attacker_is_hero,
        target_controller: 3 - attacker_controller,
        target_is_hero: true,
        target_has_divine_shield: None,
        has_redirect_target: None,
        attack_resolution: None,
        secret_action: None,
    }
}

/// 死亡之翼减费：本侧每张奥卓克希昂附魔记的减费相加（同一张附魔再发一次不重复算）；葛拉卡、基尔加丹取本侧最近一次的值。
#[test]
fn script_data_counters_follow_their_cards() {
    let (mut t, _) = begun();
    feed(
        &mut t,
        &[
            tag(200, 1, "CATA_497e", "TAG_SCRIPT_DATA_NUM_1", 3),
            tag(201, 1, "CATA_497e", "TAG_SCRIPT_DATA_NUM_1", 4),
            tag(200, 1, "CATA_497e", "TAG_SCRIPT_DATA_NUM_1", 3),
            tag(202, 2, "CATA_497e", "TAG_SCRIPT_DATA_NUM_1", 2),
            tag(300, 1, "TLC_426", "TAG_SCRIPT_DATA_NUM_1", 1),
            tag(300, 1, "TLC_426", "TAG_SCRIPT_DATA_NUM_1", 2),
            tag(301, 2, "GDB_145e", "TAG_SCRIPT_DATA_NUM_2", 4),
            tag(302, 1, "GDB_145e", "TAG_SCRIPT_DATA_NUM_1", 9),
        ],
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!((vm.my_deathwing, vm.opp_deathwing), (Some(7), Some(2)));
    assert_eq!((vm.my_golakka, vm.opp_golakka), (Some(2), None));
    assert_eq!(
        (vm.my_kiljaeden, vm.opp_kiljaeden),
        (None, Some(4)),
        "传送门只看 NUM_2"
    );
}

/// 友方攻击：英雄与随从的每个攻击块都算；野兽进场含 ALL，其他种族不算。
#[test]
fn friendly_attacks_and_beasts_summoned_are_counted_per_side() {
    let (mut t, mut p) = begun();
    feed(
        &mut t,
        &[attack(1, true), attack(1, false), attack(2, false)],
    );
    log(
        &mut t,
        &mut p,
        "+60 BEAST_A\n:p=1\n:t=M\n:z=PLAY\n+61 ALL_A\n:p=1\n:t=M\n:z=PLAY\n+62 MURLOC_A\n:p=1\n:t=M\n:z=PLAY\n+63 BEAST_A\n:p=2\n:t=M\n:z=PLAY",
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        (vm.my_friendly_attacks, vm.opp_friendly_attacks),
        (Some(2), Some(1))
    );
    assert_eq!(
        (vm.my_beasts_summoned, vm.opp_beasts_summoned),
        (Some(2), Some(1))
    );
}
