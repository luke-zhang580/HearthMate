//! 卡组模型与重连的单点回归（2026-09-23 改进计划 WP-1B）。
//!
//! 每条先按旧行为写成红测，再修到绿。场景两种喂法：
//!
//! - [`PowerEvent`] 直接喂 [`Tracker`]（断言会话字段或 VM，出问题时能直接指到分支）；
//! - 原始日志行走「[`PowerLogParser`] → [`Tracker`]」全链路（解析器口径也一起锁住）。

use hm_core::cards_db::{BgMinionPool, CardData, CardPoolFormat, CardsDb, RelatedGroups};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::tracker::Tracker;
use indexmap::IndexMap;

#[derive(Debug, Default)]
struct TinyDb {
    by_id: IndexMap<String, CardData>,
}

impl CardsDb for TinyDb {
    fn get(&self, card_id: &str) -> Option<&CardData> {
        self.by_id.get(card_id)
    }
    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        self.by_id.get(card_id)
    }
    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        self.by_id.values().find(|c| c.dbf_id == dbf_id)
    }
    fn related_groups_of(&self, _card_id: &str) -> RelatedGroups {
        RelatedGroups::default()
    }
    fn secrets_of_class(&self, _class: &str, _format: CardPoolFormat) -> Vec<CardData> {
        self.by_id
            .values()
            .filter(|c| c.has_mechanic("SECRET"))
            .cloned()
            .collect()
    }
    fn collectible_pool(
        &self,
        _filter: &hm_core::rules::gen_pool::GenPoolFilter,
        _format: CardPoolFormat,
        _klass: Option<&str>,
    ) -> Vec<CardData> {
        Vec::new()
    }
    fn class_of(&self, card_id: &str) -> Option<String> {
        self.by_id.get(card_id).and_then(|c| c.card_class.clone())
    }
    fn is_dark_gift(&self, _card_id: &str) -> bool {
        false
    }
    fn pool_looks_like_dark_gifts(&self, _ids: &[&str]) -> bool {
        false
    }
    fn special_pool_key(&self, _ids: &[&str]) -> Option<String> {
        None
    }
    fn is_standard_set(&self, _set: &str) -> bool {
        true
    }
    fn bg_minions_by_tier(&self) -> BgMinionPool {
        BgMinionPool::default()
    }
}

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

fn tracker(cards: Vec<CardData>) -> Tracker {
    let db = TinyDb {
        by_id: cards.into_iter().map(|c| (c.id.clone(), c)).collect(),
    };
    Tracker::new(Box::new(db)).with_now(Box::new(|| 1_789_819_200_000))
}

fn zone(entity_id: i64, card_id: &str, controller: i64, from: &str, to: &str) -> PowerEvent {
    PowerEvent::Zone {
        entity_id,
        card_id: card_id.into(),
        controller,
        from: from.into(),
        to: to.into(),
        during_mulligan: false,
        being_played: false,
        setup_phase: false,
        premium: 0,
        creator_card_id: None,
        creator_dbf_id: None,
        from_controller: None,
        secret_triggered: None,
        dormant: None,
        deathrattle: None,
        reborn: None,
        card_type: None,
        identity_changed: None,
        synthesized_snapshot: None,
        secret_triggered_in_play: None,
    }
}

/// 开局到第 3 回合（我方回合），本地 = 1、对手 = 2。
fn started(cards: Vec<CardData>) -> Tracker {
    let mut t = tracker(cards);
    t.feed_power_events(
        &[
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
        false,
        true,
    );
    t
}

fn feed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
}

fn entity_tag(entity_id: i64, controller: i64, card_id: &str, tag: &str, value: i64) -> PowerEvent {
    PowerEvent::EntityTag {
        entity_id,
        controller,
        card_id: card_id.into(),
        tag: tag.into(),
        value,
        card_type: Some("MINION".into()),
        zone: Some("PLAY".into()),
    }
}

/* ─────────────── 日志行工具 ─────────────── */

const P: &str = "D 10:00:00.0000000 GameState.DebugPrintPower() - ";
const G: &str = "D 10:00:00.0000000 GameState.DebugPrintGame() - ";

fn pw(s: &str) -> String {
    format!("{P}{s}")
}

/// 一局构筑的开头：GameEntity（STEP 可选）、两名玩家、双方英雄、名字与本地玩家。
fn game_head(step: Option<&str>) -> Vec<String> {
    let mut v = vec![
        pw("CREATE_GAME"),
        pw("    GameEntity EntityID=1"),
        pw("        tag=CARDTYPE value=GAME"),
        pw("        tag=ZONE value=PLAY"),
    ];
    if let Some(step) = step {
        v.push(pw(&format!("        tag=STEP value={step}")));
    }
    v.extend([
        pw("    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]"),
        pw("        tag=CONTROLLER value=1"),
        pw("        tag=CARDTYPE value=PLAYER"),
        pw("        tag=HERO_ENTITY value=4"),
        pw("    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]"),
        pw("        tag=CONTROLLER value=2"),
        pw("        tag=CARDTYPE value=PLAYER"),
        pw("        tag=HERO_ENTITY value=5"),
        pw("FULL_ENTITY - Creating ID=4 CardID=HERO_08"),
        pw("    tag=ZONE value=PLAY"),
        pw("    tag=CONTROLLER value=1"),
        pw("    tag=CARDTYPE value=HERO"),
        pw("FULL_ENTITY - Creating ID=5 CardID=HERO_01"),
        pw("    tag=ZONE value=PLAY"),
        pw("    tag=CONTROLLER value=2"),
        pw("    tag=CARDTYPE value=HERO"),
        format!("{G}GameType=GT_RANKED"),
        format!("{G}FormatType=FT_STANDARD"),
        format!("{G}PlayerID=1, PlayerName=Me#123"),
        format!("{G}PlayerID=2, PlayerName=Opp#456"),
    ]);
    v
}

/// 一批行过解析器（批尾 `end_batch_into`，与宿主同口径）。
fn parse(parser: &mut PowerLogParser, lines: &[String]) -> Vec<PowerEvent> {
    let mut out = Vec::new();
    for l in lines {
        parser.handle_line_into(l, &mut out);
    }
    parser.end_batch_into(&mut out);
    out
}

/* ─────────────── B1-09：i64 极值下的算术溢出 ─────────────── */

/// B1-09：`DAMAGE` 从 i64::MAX 跳到 −i64::MAX，差值裸减在 debug 档直接 panic。
#[test]
fn b1_09_extreme_damage_delta_does_not_overflow() {
    let mut parser = PowerLogParser::new();
    let mut lines = game_head(None);
    lines.push(pw(
        "TAG_CHANGE Entity=4 tag=DAMAGE value=9223372036854775807",
    ));
    lines.push(pw(
        "TAG_CHANGE Entity=4 tag=DAMAGE value=-9223372036854775807",
    ));
    let events = parse(&mut parser, &lines);
    let damages: Vec<i64> = events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::Damage { amount, .. } => Some(*amount),
            _ => None,
        })
        .collect();
    assert_eq!(damages, vec![i64::MAX], "负增量不发伤害事件，也不 panic");
}

/// B1-09：场上两个随从攻击力 1 与 i64::MAX，`counters_vm` 场攻求和溢出。
#[test]
fn b1_09_board_attack_sum_saturates() {
    let mut t = started(vec![card("M", 11, "MINION")]);
    feed(
        &mut t,
        &[
            zone(30, "M", 1, "CREATED", "PLAY"),
            zone(31, "M", 1, "CREATED", "PLAY"),
            entity_tag(30, 1, "M", "ATK", 1),
            entity_tag(31, 1, "M", "ATK", i64::MAX),
        ],
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_board_atk, i64::MAX);
}

/// B1-09：本回合英雄受伤累计 `+= amount` 裸加。
#[test]
fn b1_09_damage_on_turn_saturates() {
    let mut t = started(vec![]);
    let hit = PowerEvent::Damage {
        entity_id: 4,
        controller: 1,
        card_id: "HERO_08".into(),
        is_hero: true,
        amount: i64::MAX,
        attacker_entity_id: None,
        attacker_controller: None,
        attacker_is_minion: None,
    };
    feed(&mut t, &[hit.clone(), hit]);
    assert_eq!(t.cs.my_damage_on_turn, i64::MAX);
}

/* ─────────────── B1-03（= CR-08）：断线后先离开对局场景再重连 ─────────────── */

/// B1-03：running=false 时的 CREATE_GAME 要等 GameEntity 头部才定夺；日志恰好停在这一行时，
/// 批尾 `end_batch_into` 就地按新局发出，`gameStart` 不推迟到下一批。
#[test]
fn b1_03_trailing_create_game_settles_at_batch_end() {
    let mut parser = PowerLogParser::new();
    let mut out = Vec::new();
    parser.handle_line_into(&pw("CREATE_GAME"), &mut out);
    assert!(out.is_empty(), "头部没读完之前不定夺");
    parser.end_batch_into(&mut out);
    assert!(matches!(
        out.as_slice(),
        [PowerEvent::GameStart {
            reconnect: None,
            synthesized: None,
            ..
        }]
    ));
}

/// 本地 1 号位的一小段对局：牌库 3 张（20..22 隐藏），调度后抽到 20=A，第 3 回合打出。
fn b1_03_opening() -> Vec<String> {
    let mut v = game_head(None);
    for id in 20..=22 {
        v.push(pw(&format!("FULL_ENTITY - Creating ID={id} CardID=")));
        v.push(pw("    tag=ZONE value=DECK"));
        v.push(pw("    tag=CONTROLLER value=1"));
        v.push(pw("    tag=CARDTYPE value=INVALID"));
    }
    v.extend([
        pw("TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN"),
        pw("TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY"),
        pw("TAG_CHANGE Entity=GameEntity tag=TURN value=3"),
        pw("TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1"),
        pw("SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=A"),
        pw("    tag=CARDTYPE value=MINION"),
        pw("    tag=ZONE value=HAND"),
        pw("BLOCK_START BlockType=PLAY Entity=[entityName=卡A id=20 zone=HAND zonePos=1 cardId=A player=1] EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1 "),
        pw("    TAG_CHANGE Entity=[entityName=卡A id=20 zone=HAND zonePos=1 cardId=A player=1] tag=ZONE value=PLAY "),
        pw("BLOCK_END"),
    ]);
    v
}

/// 重连快照：CREATE_GAME 的 GameEntity 带当前 STEP，随后整局实体重放。
fn b1_03_reconnect_snapshot() -> Vec<String> {
    let mut v = game_head(Some("MAIN_ACTION"));
    v.extend([
        pw("FULL_ENTITY - Creating ID=20 CardID=A"),
        pw("    tag=ZONE value=PLAY"),
        pw("    tag=CONTROLLER value=1"),
        pw("    tag=CARDTYPE value=MINION"),
    ]);
    for id in 21..=22 {
        v.push(pw(&format!("FULL_ENTITY - Creating ID={id} CardID=")));
        v.push(pw("    tag=ZONE value=DECK"));
        v.push(pw("    tag=CONTROLLER value=1"));
        v.push(pw("    tag=CARDTYPE value=INVALID"));
    }
    v.push(pw("TAG_CHANGE Entity=GameEntity tag=TURN value=3"));
    v
}

/// 离开对局场景：tracker 存快照并清场，宿主随之 `PowerLogParser::reset()`（`with_power_reset`）。
fn leave_gameplay(t: &mut Tracker, parser: &mut PowerLogParser) {
    t.on_scene(Some("HUB".into()));
    parser.reset();
}

/// B1-03：构筑局中断线 → 客户端退回主界面 → 自动重连。重连快照的 `CREATE_GAME` 此前在
/// `running=false` 下被当成新局，快照白存：出牌历史丢失、抽牌数归零。
#[test]
fn b1_03_reconnect_after_leaving_gameplay_restores_snapshot() {
    let mut parser = PowerLogParser::new();
    let mut t = tracker(vec![card("A", 11, "MINION")]);
    t.on_scene(Some("GAMEPLAY".into()));
    let evs = parse(&mut parser, &b1_03_opening());
    feed(&mut t, &evs);
    assert_eq!(t.cs.my_played.get("A"), Some(&1), "前置：断线前打出了 A");
    assert_eq!(t.cs.my_cards_drawn, 1, "前置：断线前抽了 1 张");

    leave_gameplay(&mut t, &mut parser);
    assert!(!t.cs.game.in_game, "离场即清场");

    t.on_scene(Some("GAMEPLAY".into()));
    let evs = parse(&mut parser, &b1_03_reconnect_snapshot());
    assert!(
        evs.iter().any(|e| matches!(
            e,
            PowerEvent::GameStart {
                reconnect: Some(true),
                ..
            }
        )),
        "解析器按 GameEntity 头部的 STEP 判重连，不看 running"
    );
    feed(&mut t, &evs);
    assert!(t.cs.game.in_game);
    assert_eq!(t.cs.my_played.get("A"), Some(&1), "出牌历史从快照恢复");
    assert_eq!(t.cs.play_timeline.len(), 1, "出牌时间线从快照恢复");
    assert_eq!(t.cs.my_cards_drawn, 1, "抽牌数从快照恢复");
    let zones: Vec<bool> = evs
        .iter()
        .filter_map(|e| match e {
            PowerEvent::Zone {
                from,
                synthesized_snapshot,
                ..
            } if from == "CREATED" => Some(*synthesized_snapshot == Some(true)),
            _ => None,
        })
        .collect();
    assert!(
        !zones.is_empty() && zones.iter().all(|s| *s),
        "重连快照的整局实体按「快照对齐」发出：{zones:?}"
    );
}

/// B1-03 的反面：离场后开的是**新局**（GameEntity 头部没有 MAIN_* STEP），快照必须作废。
#[test]
fn b1_03_new_game_after_leaving_discards_snapshot() {
    let mut parser = PowerLogParser::new();
    let mut t = tracker(vec![card("A", 11, "MINION")]);
    t.on_scene(Some("GAMEPLAY".into()));
    let evs = parse(&mut parser, &b1_03_opening());
    feed(&mut t, &evs);
    leave_gameplay(&mut t, &mut parser);
    t.on_scene(Some("GAMEPLAY".into()));
    let evs = parse(&mut parser, &game_head(None));
    assert!(evs.iter().any(|e| matches!(
        e,
        PowerEvent::GameStart {
            reconnect: None,
            synthesized: None,
            ..
        }
    )));
    feed(&mut t, &evs);
    assert!(t.cs.game.in_game);
    assert!(t.cs.my_played.is_empty(), "新局不继承上一局的快照");
    assert_eq!(t.cs.my_cards_drawn, 0);
}
