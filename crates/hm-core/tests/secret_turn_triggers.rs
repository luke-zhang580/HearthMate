//! R21c：奥秘方回合开始（`OWNER_TURN_START`）、毒镖陷阱（`HERO_POWER_USED`）、非公平游戏
//! （`ownerHeroUndamagedThisTurn`）三处排除的接线（`card-support-questions.md` 本轮已自行确定）；
//! R21d：清算（`MINION_DEALT_DAMAGE`）按生命值真掉的部分。
//!
//! 区移动经 [`PowerLogParser`] 产生后喂 [`Tracker`]；回合 / 伤害 / 玩家标签仍直接构造。
//! 场上只有一个对手奥秘时排除立即落账，直接读 `active_secrets`。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use serde_json::{json, Value};
use std::path::PathBuf;

fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
    CardData {
        set: Some("CORE".into()),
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

fn feed_parsed(t: &mut Tracker, evs: &[PowerEvent]) {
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
    feed_parsed(t, &scenario::lines(p, &close_def(text)));
}

fn turn(t: i64, current: i64) -> Value {
    json!({ "type": "turn", "turn": t, "currentPlayerId": current })
}

/// 开局到第 3 回合（我方回合，本地 = 1、对手 = 2）；对手场上一个随从、一个奥秘（实体 50）。
fn started() -> (Tracker, PowerLogParser) {
    let mut t = new_tracker();
    let mut p = PowerLogParser::new();
    feed_parsed(&mut t, &header(&mut p));
    feed_parsed(
        &mut t,
        &[
            PowerEvent::LocalPlayer {
                player_id: 1,
                name: Some("Me#1".into()),
            },
            PowerEvent::Hero {
                player_id: 2,
                hero_card_id: "HERO_01".into(),
                card_class: None,
            },
        ],
    );
    log(
        &mut t,
        &mut p,
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n+60 M2\n:p=2\n:t=M\n:z=PLAY\n+50\n:p=2\n:t=S\n:z=SECRET",
    );
    (t, p)
}

fn excluded(t: &Tracker, id: &str) -> bool {
    t.cs.active_secrets[&50].contains(id)
}

/// 正常交给对手：对手的回合开始，“当你的回合开始时”类奥秘没触发就排除（召唤结界要场上有随从、有空位）。
#[test]
fn owner_turn_start_secrets_are_judged_when_the_opponent_turn_starts() {
    let (mut t, _) = started();
    feed(&mut t, vec![turn(4, 2)]);
    assert!(excluded(&t, "DEEP_000"), "{:?}", t.cs.active_secrets[&50]);
    assert!(excluded(&t, "AT_073"));
}

/// 我方额外回合：对手的回合没有开始，“当你的回合开始时”类奥秘不能排除；我方回合照样结束了。
#[test]
fn my_extra_turn_does_not_start_the_opponent_turn() {
    let (mut t, _) = started();
    // TURN 先到、CURRENT_PLAYER 仍是我方；同一玩家的第二次通知确认额外回合
    feed(&mut t, vec![turn(4, 1), turn(4, 1)]);
    assert!(!excluded(&t, "DEEP_000"), "{:?}", t.cs.active_secrets[&50]);
    assert!(!excluded(&t, "AT_073"));
    assert!(!excluded(&t, "DMF_107"), "额外回合边界不判非公平游戏");
}

/// 毒镖陷阱需要同一英雄技能效果和次数，根 PLAY 封口后排除。
#[test]
fn hero_power_on_my_turn_excludes_dart_trap() {
    let (mut t, mut p) = started();
    let mut events = Vec::new();
    for command in [
        "FULL_ENTITY - Creating ID=61 CardID=CS2_034",
        "    tag=CONTROLLER value=1",
        "    tag=CARDTYPE value=HERO_POWER",
        "    tag=ZONE value=PLAY",
        "BLOCK_START BlockType=PLAY Entity=61 EffectCardId= EffectIndex=0 Target=0",
        "    BLOCK_START BlockType=POWER Entity=61 EffectCardId= EffectIndex=0 Target=0",
        "    BLOCK_END",
        "    TAG_CHANGE Entity=2 tag=NUM_TIMES_HERO_POWER_USED_THIS_GAME value=1",
    ] {
        p.handle_line_into(
            &format!("D 10:00:00.0000000 GameState.DebugPrintPower() - {command}"),
            &mut events,
        );
    }
    feed_parsed(&mut t, &events);
    assert!(!excluded(&t, "LOE_021"));
    events.clear();
    p.handle_line_into(
        "D 10:00:00.0000000 GameState.DebugPrintPower() - BLOCK_END",
        &mut events,
    );
    feed_parsed(&mut t, &events);
    assert!(excluded(&t, "LOE_021"), "{:?}", t.cs.active_secrets[&50]);

    // 累计标签也会来自快照，不能单独作为一次操作。
    let (mut t, _) = started();
    let used = |n: i64| json!({ "type": "playerTag", "playerId": 1, "tag": "NUM_TIMES_HERO_POWER_USED_THIS_GAME", "value": n });
    feed(&mut t, vec![used(1)]);
    assert!(!excluded(&t, "LOE_021"));

    // 对手回合里的变化不是我方用了英雄技能
    let (mut t, _) = started();
    feed(&mut t, vec![turn(4, 2), used(1)]);
    assert!(!excluded(&t, "LOE_021"));
}

/// 非公平游戏：我方回合对手英雄没受伤、交给对手时排除；受过伤（含被护甲吸收的伤害）不排除。
#[test]
fn rigged_faire_game_needs_an_undamaged_opponent_turn() {
    let (mut t, _) = started();
    feed(&mut t, vec![turn(4, 2)]);
    assert!(excluded(&t, "DMF_107"), "{:?}", t.cs.active_secrets[&50]);

    let (mut t, _) = started();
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

/// 清算（用户 2026-11-07 裁定，见 `card-support-questions.md`「本轮已自行确定、无需裁定的事项」）：我方随从单笔造成 3 点以上伤害
/// 就排除，打在英雄身上被护甲吸收的部分也算；吸收量未知不排除。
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
        let (mut t, mut p) = started();
        log(&mut t, &mut p, "+70 M2\n:p=1\n:t=M\n:z=PLAY");
        feed(&mut t, vec![ev, turn(4, 2)]);
        assert_eq!(excluded(&t, "CS3_016"), want, "{context}");
    }
}
