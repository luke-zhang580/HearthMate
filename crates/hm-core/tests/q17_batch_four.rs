//! `card-support-questions.md` Q17 第 4 批的接线：星界自动机、青玉展品、白银之手新兵增益按附魔进场计（同一附魔实体只算一次），
//! 治疗量取玩家实体的 `AMOUNT_HEALED_THIS_GAME`。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::rules::RuleSet;
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id,
        name: format!("卡{id}"),
        cost: 2,
        card_type: Some(card_type.into()),
        collectible: true,
        ..CardData::default()
    }
}

fn tracker() -> Tracker {
    let rules = RuleSet::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules"),
    );
    assert!(rules.rule_data_issues().is_empty());
    let db = MapCardsDb::from_cards([
        card("TTN_401e", 10, "ENCHANTMENT"),
        card("TOY_803e", 11, "ENCHANTMENT"),
        card("MEND_803e", 12, "ENCHANTMENT"),
        card("MEND_800e", 13, "ENCHANTMENT"),
        card("MEND_801e", 14, "ENCHANTMENT"),
    ]);
    let mut t = Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(rules));
    feed(
        &mut t,
        vec![
            PowerEvent::GameStart {
                synthesized: None,
                reconnect: None,
                log_time: None,
            },
            PowerEvent::LocalPlayer {
                player_id: 1,
                name: Some("Me#1".into()),
            },
            PowerEvent::Turn {
                turn: 3,
                current_player_id: 1,
            },
        ],
    );
    t
}

fn feed(t: &mut Tracker, evs: Vec<PowerEvent>) {
    t.feed_power_events(&evs, false, true);
}

fn attached(entity_id: i64, controller: i64, card_id: &str) -> PowerEvent {
    PowerEvent::EntityTag {
        pending_two_mana_cancelled: false,
        entity_id,
        controller,
        card_id: card_id.into(),
        tag: "ATTACHED".into(),
        value: 1 + controller,
        card_type: Some("ENCHANTMENT".into()),
        zone: Some("PLAY".into()),
    }
}

/// 同一附魔实体再报 `ATTACHED`（改挂、亮明）不重复算；身份还没亮明的那次不算，亮明后补上。
#[test]
fn enchant_counters_count_each_enchantment_once() {
    let mut t = tracker();
    feed(
        &mut t,
        vec![
            attached(200, 1, "TTN_401e"),
            attached(200, 1, "TTN_401e"),
            attached(201, 1, "TTN_401e"),
            attached(202, 1, ""),
            attached(210, 2, "TOY_803e"),
            attached(220, 1, "MEND_803e"),
            attached(221, 1, "MEND_800e"),
            attached(222, 2, "MEND_801e"),
        ],
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!((vm.my_automaton, vm.opp_automaton), (Some(2), None));
    assert_eq!((vm.my_jade_display, vm.opp_jade_display), (None, Some(1)));
    assert_eq!(
        (vm.my_recruit_buff_atk, vm.my_recruit_buff_hp),
        (Some(2), Some(1))
    );
    assert_eq!(
        (vm.opp_recruit_buff_atk, vm.opp_recruit_buff_hp),
        (None, Some(1))
    );
    feed(&mut t, vec![attached(202, 1, "TTN_401e")]);
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_automaton, Some(3), "亮明身份后补算");
}

/// 治疗量取玩家实体的 `AMOUNT_HEALED_THIS_GAME`，0 不显示。
#[test]
fn healed_follows_the_player_tag() {
    let mut t = tracker();
    feed(
        &mut t,
        vec![
            PowerEvent::PlayerTag {
                player_id: 1,
                tag: "AMOUNT_HEALED_THIS_GAME".into(),
                value: 6,
            },
            PowerEvent::PlayerTag {
                player_id: 2,
                tag: "AMOUNT_HEALED_THIS_GAME".into(),
                value: 0,
            },
        ],
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!((vm.my_healed, vm.opp_healed), (Some(6), None));
}
