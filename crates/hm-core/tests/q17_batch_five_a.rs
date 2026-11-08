//! `card-support-questions.md` Q17 第 5a 批的接线：星灵减费按灵能之力进场计（阿塔尼斯给的减 2，同一附魔实体只算一次），
//! 阿沙隆的完美异变两格进化转成卡名，魔网三段（解封魔网附魔、`LEYLINE_EFFECT_INCREASE`、`LEYLINE_EXTRA_TRIGGER`），
//! 小行星取玩家的 `ASTEROID_EXTRA_DAMAGE`。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{effect_parser, lines};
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
        card("SC_755e", 10, "ENCHANTMENT"),
        card("SC_754", 11, "HERO"),
        card("SC_753", 12, "SPELL"),
        card("TLC_229t14e", 13, "ENCHANTMENT"),
        card("MEND_501t2e", 14, "ENCHANTMENT"),
        card("ADAPT_A", 30, "SPELL"),
        card("ADAPT_B", 31, "SPELL"),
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

/// 场景行经解析器喂给 tracker（一批）。
fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    feed(t, lines(p, text));
}

/// 解析器在对局中建好创建者实体（阿塔尼斯 11 / 光子炮台 12，双方各一份），开局、本地玩家与回合已由
/// [`tracker`] 直接喂入，解析器只补自己的实体表。
fn begun(t: &mut Tracker) -> PowerLogParser {
    let mut p = effect_parser();
    lines(&mut p, "@1 STEP=MAIN_READY");
    log(
        t,
        &mut p,
        "+11 SC_754\n:t=H\n:p=1\n:z=PLAY\n+12 SC_753\n:t=S\n:p=1\n:z=PLAY\n\
         +22 SC_753\n:t=S\n:p=2\n:z=PLAY\n@1 STEP=MAIN_ACTION",
    );
    p
}

/// 附魔在 SETASIDE 创建（带 `CREATOR`）后 `TAG_CHANGE ZONE=PLAY` 进场，与真实日志里揭示后进场的形态相同。
fn enchant_enters(entity_id: i64, controller: i64, card_id: &str, creator_entity: i64) -> String {
    format!(
        "+{entity_id} {card_id}\n:t=ENCHANTMENT\n:p={controller}\n:z=SETASIDE\n:CREATOR={creator_entity}\n\
         @{entity_id} z=PLAY"
    )
}

fn entity_tag(entity_id: i64, controller: i64, card_id: &str, tag: &str, value: i64) -> PowerEvent {
    PowerEvent::EntityTag {
        pending_two_mana_cancelled: false,
        entity_id,
        controller,
        card_id: card_id.into(),
        tag: tag.into(),
        value,
        card_type: Some("ENCHANTMENT".into()),
        zone: Some("PLAY".into()),
    }
}

fn player_tag(player_id: i64, tag: &str, value: i64) -> PowerEvent {
    PowerEvent::PlayerTag {
        player_id,
        tag: tag.into(),
        value,
    }
}

/// 阿塔尼斯给的灵能之力减 2、光子炮台给的减 1；同一实体再进场（揭示、重连快照）不重复算；对手另算。
#[test]
fn protoss_discount_sums_psionic_power() {
    let mut t = tracker();
    let mut p = begun(&mut t);
    log(&mut t, &mut p, &enchant_enters(200, 1, "SC_755e", 11));
    // 同一附魔实体再次进场（揭示 / 重连快照重放）：只算一次
    log(&mut t, &mut p, "@200 z=SETASIDE\n@200 z=PLAY");
    log(&mut t, &mut p, &enchant_enters(201, 1, "SC_755e", 12));
    log(&mut t, &mut p, &enchant_enters(210, 2, "SC_755e", 22));
    let vm = t.counters_vm().expect("对局中");
    assert_eq!((vm.my_protoss, vm.opp_protoss), (Some(3), Some(1)));
}

/// 完美异变两格各是一次进化的卡牌编号，转成卡名按格序列出；还没进化的格（0）不列。
#[test]
fn ashalon_lists_the_recorded_adaptations() {
    let mut t = tracker();
    feed(
        &mut t,
        vec![entity_tag(
            300,
            1,
            "TLC_229t14e",
            "TAG_SCRIPT_DATA_NUM_1",
            30,
        )],
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_ashalon, Some(vec!["卡ADAPT_A".to_owned()]));
    assert_eq!(vm.opp_ashalon, None);
    feed(
        &mut t,
        vec![entity_tag(
            300,
            1,
            "TLC_229t14e",
            "TAG_SCRIPT_DATA_NUM_2",
            31,
        )],
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        vm.my_ashalon,
        Some(vec!["卡ADAPT_A".to_owned(), "卡ADAPT_B".to_owned()])
    );
}

/// 解封魔网按附魔实体计（对手一次导通生成两张，计 2）；效果加成、额外触发取玩家标签。
#[test]
fn leyline_has_three_segments() {
    let mut t = tracker();
    let attached = |entity_id: i64| entity_tag(entity_id, 2, "MEND_501t2e", "ATTACHED", 3);
    feed(
        &mut t,
        vec![
            attached(140),
            attached(141),
            attached(141),
            player_tag(1, "LEYLINE_EFFECT_INCREASE", 1),
            player_tag(1, "LEYLINE_EXTRA_TRIGGER", 2),
        ],
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!((vm.my_leyline_cost, vm.opp_leyline_cost), (None, Some(2)));
    assert_eq!(
        (vm.my_leyline_effect, vm.opp_leyline_effect),
        (Some(1), None)
    );
    assert_eq!(
        (vm.my_leyline_trigger, vm.opp_leyline_trigger),
        (Some(2), None)
    );
}

/// 小行星额外伤害取玩家标签，0 不显示。
#[test]
fn asteroid_follows_the_player_tag() {
    let mut t = tracker();
    feed(
        &mut t,
        vec![
            player_tag(1, "ASTEROID_EXTRA_DAMAGE", 2),
            player_tag(2, "ASTEROID_EXTRA_DAMAGE", 0),
        ],
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!((vm.my_asteroid, vm.opp_asteroid), (Some(2), None));
}
