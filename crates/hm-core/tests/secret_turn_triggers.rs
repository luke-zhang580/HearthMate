//! R21c：奥秘方回合开始（`OWNER_TURN_START`）、毒镖陷阱（`HERO_POWER_USED`）、非公平游戏
//! （`ownerHeroUndamagedThisTurn`）三处排除的接线（`card-support-questions.md` 本轮已自行确定）；
//! R21d：清算（`MINION_DEALT_DAMAGE`）按生命值真掉的部分。
//!
//! 事件一律经 JSON 构造；场上只有一个对手奥秘时排除立即落账，直接读 `active_secrets`。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::rules::RuleSet;
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use serde_json::{json, Value};
use std::path::PathBuf;

fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id,
        name: format!("卡{id}"),
        cost: 2,
        card_type: Some(card_type.into()),
        collectible: true,
        set: Some("CORE".into()),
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
    let db = MapCardsDb::from_cards([card("M2", 12, "MINION"), card("HERO_01", 900, "HERO")]);
    Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(rules))
}

fn feed(t: &mut Tracker, evs: Vec<Value>) {
    let evs: Vec<PowerEvent> = evs
        .into_iter()
        .map(|v| serde_json::from_value(v).expect("测试事件应可反序列化"))
        .collect();
    t.feed_power_events(&evs, false, true);
}

fn zone(entity_id: i64, card_id: &str, controller: i64, from: &str, to: &str) -> Value {
    json!({
        "type": "zone", "entityId": entity_id, "cardId": card_id, "controller": controller,
        "from": from, "to": to, "duringMulligan": false, "beingPlayed": false,
        "setupPhase": false, "premium": 0
    })
}

fn turn(t: i64, current: i64) -> Value {
    json!({ "type": "turn", "turn": t, "currentPlayerId": current })
}

/// 开局到第 3 回合（我方回合，本地 = 1、对手 = 2）；对手场上一个随从、一个奥秘（实体 50）。
fn started() -> Tracker {
    let mut t = tracker();
    feed(
        &mut t,
        vec![
            json!({ "type": "gameStart" }),
            json!({ "type": "localPlayer", "playerId": 1, "name": "Me#1" }),
            json!({ "type": "hero", "playerId": 2, "heroCardId": "HERO_01" }),
            turn(3, 1),
            zone(60, "M2", 2, "HAND", "PLAY"),
            zone(50, "", 2, "HAND", "SECRET"),
        ],
    );
    t
}

fn excluded(t: &Tracker, id: &str) -> bool {
    t.cs.active_secrets[&50].contains(id)
}

/// 正常交给对手：对手的回合开始，“当你的回合开始时”类奥秘没触发就排除（召唤结界要场上有随从、有空位）。
#[test]
fn owner_turn_start_secrets_are_judged_when_the_opponent_turn_starts() {
    let mut t = started();
    feed(&mut t, vec![turn(4, 2)]);
    assert!(excluded(&t, "DEEP_000"), "{:?}", t.cs.active_secrets[&50]);
    assert!(excluded(&t, "AT_073"));
}

/// 我方额外回合：对手的回合没有开始，“当你的回合开始时”类奥秘不能排除；我方回合照样结束了。
#[test]
fn my_extra_turn_does_not_start_the_opponent_turn() {
    let mut t = started();
    // TURN 先到、CURRENT_PLAYER 仍是我方；同一玩家的第二次通知确认额外回合
    feed(&mut t, vec![turn(4, 1), turn(4, 1)]);
    assert!(!excluded(&t, "DEEP_000"), "{:?}", t.cs.active_secrets[&50]);
    assert!(!excluded(&t, "AT_073"));
    assert!(!excluded(&t, "DMF_107"), "额外回合边界不判非公平游戏");
}

/// 毒镖陷阱：我方回合英雄技能使用次数上涨即排除；本局头一次从缺省（0）到 1 也算。
#[test]
fn hero_power_on_my_turn_excludes_dart_trap() {
    let mut t = started();
    let used = |n: i64| json!({ "type": "playerTag", "playerId": 1, "tag": "NUM_TIMES_HERO_POWER_USED_THIS_GAME", "value": n });
    feed(&mut t, vec![used(1)]);
    assert!(excluded(&t, "LOE_021"), "{:?}", t.cs.active_secrets[&50]);

    // 对手回合里的变化不是我方用了英雄技能
    let mut t = started();
    feed(&mut t, vec![turn(4, 2), used(1)]);
    assert!(!excluded(&t, "LOE_021"));
}

/// 非公平游戏：我方回合对手英雄没受伤、交给对手时排除；受过伤（含被护甲吸收的伤害）不排除。
#[test]
fn rigged_faire_game_needs_an_undamaged_opponent_turn() {
    let mut t = started();
    feed(&mut t, vec![turn(4, 2)]);
    assert!(excluded(&t, "DMF_107"), "{:?}", t.cs.active_secrets[&50]);

    let mut t = started();
    feed(
        &mut t,
        vec![
            json!({
                "type": "damage", "entityId": 64, "controller": 2, "cardId": "HERO_01",
                "isHero": true, "amount": 2
            }),
            turn(4, 2),
        ],
    );
    assert!(!excluded(&t, "DMF_107"));
}

/// 清算（用户第九轮乙）：我方随从单笔造成 3 点以上伤害就排除，打在英雄身上被护甲吸收的部分也算；吸收量未知不排除。
#[test]
fn reckoning_counts_armor_absorbed_damage() {
    let damage = |target: i64, is_hero: bool, amount: i64, absorbed: Option<i64>| {
        let card_id = if is_hero { "HERO_01" } else { "M2" };
        let mut ev = json!({
            "type": "damage", "entityId": target, "controller": 2,
            "cardId": card_id, "isHero": is_hero, "amount": amount,
            "attackerEntityId": 70, "attackerController": 1, "attackerIsMinion": true
        });
        if let Some(absorbed) = absorbed {
            ev["armorAbsorbed"] = json!(absorbed);
        }
        ev
    };
    for (ev, want) in [
        (damage(64, true, 4, Some(0)), true),
        (damage(64, true, 4, Some(2)), true),
        (damage(64, true, 2, Some(1)), false),
        (damage(64, true, 4, None), false),
        (damage(60, false, 3, None), true),
    ] {
        let context = ev.to_string();
        let mut t = started();
        feed(
            &mut t,
            vec![zone(70, "M2", 1, "HAND", "PLAY"), ev, turn(4, 2)],
        );
        assert_eq!(excluded(&t, "CS3_016"), want, "{context}");
    }
}
