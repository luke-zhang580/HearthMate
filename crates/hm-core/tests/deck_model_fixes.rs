//! 卡组模型与重连的单点回归（2026-09-23 改进计划 WP-1B）。
//!
//! 每条先按旧行为写成红测，再修到绿。场景两种喂法：
//!
//! - [`PowerEvent`] 直接喂 [`Tracker`]（断言会话字段或 VM，出问题时能直接指到分支）；
//! - 原始日志行走「[`PowerLogParser`] → [`Tracker`]」全链路（解析器口径也一起锁住）。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::{MapCardsDb, SecretPoolRule};
use hm_core::tracker::Tracker;
use indexmap::IndexMap;

/// IR-G2-05：手抄的 `TinyDb`（13 个 `impl CardsDb` 方法）改用共用替身
/// `hm_core::test_support::MapCardsDb`（C3-14）——`secrets_by_mechanic` / `class_lookup`
/// 两个开关拼出与原 `TinyDb` 逐方法等价的行为（精确 id 查找、职业按 id 直查、奥秘池 =
/// 卡库里全部带 SECRET 机制的牌），其余方法用 `MapCardsDb` 的缺省值（均与原 `TinyDb` 一致：
/// `collectible_pool` / `is_dark_gift` / `special_pool_key` 空，`is_standard_set` 恒真，
/// `bg_minions_by_tier` 恒空）。同一模式已在 `constructed_fixes.rs` 用过。
fn db_of(cards: impl IntoIterator<Item = CardData>) -> MapCardsDb {
    MapCardsDb {
        class_lookup: true,
        secrets_by_mechanic: SecretPoolRule::AllMechanic,
        ..MapCardsDb::from_cards(cards)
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
    let db = db_of(cards);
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
        block_ctx: None,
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

fn known_edge(t: &Tracker, mine: bool, edge: hm_core::types::DeckPositionNamed) -> Vec<String> {
    let (known, count) = if mine {
        (&t.cs.my_deck_known, t.cs.counts.my_deck)
    } else {
        (&t.cs.opp_deck_known, t.cs.counts.opp_deck)
    };
    hm_core::tracker::model::known_at_deck_edge(
        &hm_core::tracker::model::deck_known_vms(known, &db_of([]), count),
        edge,
    )
    .into_iter()
    .map(|c| c.card_id)
    .collect()
}

#[test]
fn deck_order_position_before_identity_and_counts_is_not_lost() {
    use hm_core::types::DeckPositionNamed::{Bottom, Top};
    let mut t = started(vec![card("X", 31, "MINION"), card("Y", 32, "MINION")]);
    let mut parser = PowerLogParser::new();
    let mut lines = midgame_head();
    for (id, pos) in [(41, 1), (42, 2)] {
        lines.extend([
            pw(&format!("FULL_ENTITY - Creating ID={id} CardID=")),
            pw("    tag=CONTROLLER value=1"),
            pw("    tag=ZONE value=DECK"),
            pw(&format!("    tag=ZONE_POSITION value={pos}")),
        ]);
    }
    feed(&mut t, &parse(&mut parser, &lines));
    assert!(t.cs.my_deck_known.is_empty(), "未知身份不能凭位置展示");
    let mut reveal = Vec::new();
    for (id, cid) in [(41, "X"), (42, "Y")] {
        reveal.push(pw(&format!(
            "SHOW_ENTITY - Updating Entity={id} CardID={cid}"
        )));
        reveal.push(pw("    tag=CARDTYPE value=MINION"));
    }
    reveal.push(pw("TAG_CHANGE Entity=GameEntity tag=TURN value=3"));
    feed(&mut t, &parse(&mut parser, &reveal));
    assert_eq!(known_edge(&t, true, Top), ["X"]);
    assert_eq!(
        known_edge(&t, true, Bottom),
        ["Y"],
        "counts={:?}; positions={:?}",
        t.cs.counts,
        t.cs.deck_positions
    );
    feed(
        &mut t,
        &parse(
            &mut parser,
            &[
                pw("TAG_CHANGE Entity=41 tag=ZONE value=HAND"),
                pw("TAG_CHANGE Entity=42 tag=ZONE_POSITION value=1"),
            ],
        ),
    );
    assert_eq!(known_edge(&t, true, Top), ["Y"], "抽走顶牌后下一张成为顶牌");
    assert!(!t.cs.my_deck_known.contains_key(&41));
    feed(
        &mut t,
        &parse(
            &mut parser,
            &[pw("TAG_CHANGE Entity=42 tag=ZONE_POSITION value=0")],
        ),
    );
    assert!(
        known_edge(&t, true, Top).is_empty(),
        "位置归零不能保留顶牌标记"
    );
}

/// 2026-10-30 术士对牧师：保留真实日志的先创建后揭示、LINKED_ENTITY 与选择行顺序；省去个人信息。
#[test]
fn deck_order_imp_gangster_bottom_and_frame_up_top_follow_real_log_order() {
    use hm_core::types::DeckPositionNamed::{Bottom, Top};
    let mut t = started(vec![]);
    let mut parser = PowerLogParser::new();
    let mut lines = midgame_head();
    lines.extend([
        pw("BLOCK_START BlockType=TRIGGER Entity=[entityName=小鬼马仔 id=11 zone=GRAVEYARD zonePos=0 cardId=JAIL_399 player=1] EffectCardId= EffectIndex=0 Target=0"),
    ]);
    for id in [110, 111] {
        lines.extend([
            pw(&format!("FULL_ENTITY - Creating ID={id} CardID=")),
            pw("    tag=ZONE value=DECK"),
            pw("    tag=CONTROLLER value=1"),
            pw(&format!(
                "SHOW_ENTITY - Updating Entity={id} CardID=JAIL_399t1"
            )),
            pw("    tag=CONTROLLER value=1"),
            pw("    tag=CARDTYPE value=MINION"),
            pw("    tag=ZONE value=DECK"),
            pw("    tag=CREATOR value=11"),
            pw(&format!("HIDE_ENTITY - Entity={id} tag=ZONE value=DECK")),
        ]);
    }
    lines.push(pw("BLOCK_END"));
    feed(&mut t, &parse(&mut parser, &lines));
    assert_eq!(known_edge(&t, true, Bottom), ["JAIL_399t1", "JAIL_399t1"]);

    // 陷害选择的是 SETASIDE 副本，真正的库牌没有 ZONE_POSITION=1。
    let choice = vec![
        pw("FULL_ENTITY - Creating ID=135 CardID=JAIL_399t1"),
        pw("    tag=CONTROLLER value=2"), pw("    tag=ZONE value=SETASIDE"),
        pw("TAG_CHANGE Entity=135 tag=LINKED_ENTITY value=110"),
        "D 10:00:01.0000000 GameState.DebugPrintEntityChoices() - id=3 Player=Opp#456 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1".into(),
        "D 10:00:01.0000000 GameState.DebugPrintEntityChoices() - Source=[entityName=陷害 id=72 zone=GRAVEYARD zonePos=0 cardId=CAP_403 player=2]".into(),
        "D 10:00:01.0000000 GameState.DebugPrintEntityChoices() - Entities[0]=[entityName=小鬼奶奶 id=135 zone=SETASIDE zonePos=0 cardId=JAIL_399t1 player=2]".into(),
    ];
    feed(&mut t, &parse(&mut parser, &choice));
    let chosen = [
        "D 10:00:02.0000000 GameState.DebugPrintEntitiesChosen() - id=3 Player=Opp#456 EntitiesCount=1".into(),
        "D 10:00:02.0000000 GameState.DebugPrintEntitiesChosen() - Entities[0]=[entityName=小鬼奶奶 id=135 zone=SETASIDE zonePos=0 cardId=JAIL_399t1 player=2]".into(),
    ];
    // head 和选中实体跨轮询批次也要识别，不能把未选中的发现选项都记成顶牌。
    feed(&mut t, &parse(&mut parser, &chosen[..1]));
    assert!(known_edge(&t, true, Top).is_empty());
    feed(&mut t, &parse(&mut parser, &chosen[1..]));
    assert_eq!(known_edge(&t, true, Top), ["JAIL_399t1"]);
    assert_eq!(known_edge(&t, true, Bottom), ["JAIL_399t1"]);
    assert!(!t.cs.my_deck_known.contains_key(&135));

    feed(
        &mut t,
        &parse(&mut parser, &[pw("SHUFFLE_DECK PlayerID=1")]),
    );
    assert!(known_edge(&t, true, Top).is_empty());
    assert!(known_edge(&t, true, Bottom).is_empty());
    assert_eq!(
        t.cs.my_deck_known.len(),
        2,
        "洗牌只作废顺序，公开身份仍保留"
    );
}

#[test]
fn deck_order_shuffle_is_scoped_to_player_and_plain_reveal_has_no_edge() {
    use hm_core::types::{
        DeckPosition,
        DeckPositionNamed::{Bottom, Top},
    };
    let mut t = started(vec![]);
    for pid in [1, 2] {
        feed(
            &mut t,
            &[PowerEvent::DeckEdge {
                entity_id: pid + 40,
                controller: pid,
                card_id: format!("X{pid}"),
                edge: Bottom,
            }],
        );
    }
    t.cs.deck_positions.insert(43, (1, 1));
    feed(&mut t, &[PowerEvent::DeckShuffled { player_id: 1 }]);
    assert!(known_edge(&t, true, Bottom).is_empty());
    assert_eq!(known_edge(&t, false, Bottom), ["X2"]);
    assert!(t.cs.deck_positions.is_empty());
    t.note_deck_known(
        43,
        1,
        "REVEALED",
        hm_core::types::DeckKnownSource::Reveal,
        None,
    );
    assert!(known_edge(&t, true, Top).is_empty());
    assert_ne!(
        t.cs.my_deck_known[&43].position,
        Some(DeckPosition::Named(Top))
    );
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

/// B1-09：`DAMAGE` 从 i64::MAX 跳到 −i64::MAX 不 panic；没有 `Meta=DAMAGE` 也不算受伤。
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
    assert!(
        damages.is_empty(),
        "生命 DAMAGE 不算受伤，极值也不 panic：{damages:?}"
    );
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
        armor_absorbed: None,
        attacker_entity_id: None,
        attacker_controller: None,
        attacker_is_minion: None,
    };
    feed(&mut t, &[hit.clone(), hit]);
    assert_eq!(t.cs.my_damage_on_turn, i64::MAX);
}

/* ─────────────── IR-A-08：B1-09 漏掉的两处「日志数值直接累加」 ─────────────── */

/// 手牌 / 场上实体的一条标签（`zone` 由调用方给，法术在手里是 `HAND`）。
fn tag_in(
    entity_id: i64,
    controller: i64,
    card_id: &str,
    card_type: &str,
    zone: &str,
    tag: &str,
    value: i64,
) -> PowerEvent {
    PowerEvent::EntityTag {
        entity_id,
        controller,
        card_id: card_id.into(),
        tag: tag.into(),
        value,
        card_type: Some(card_type.into()),
        zone: Some(zone.into()),
    }
}

/// IR-A-08：法术法力 `my_spell_mana += spent` / `opp_spell_mana += spent` 裸加，`spent` 取自日志
/// `COST` 标签；畸形日志两张 `COST=i64::MAX` 的法术打出后 debug 档 panic、release 档回绕成负数。
#[test]
fn ir_a_08_spell_mana_saturates() {
    let mut t = started(vec![card("S", 12, "SPELL")]);
    feed(
        &mut t,
        &[
            zone(40, "S", 1, "DECK", "HAND"),
            zone(41, "S", 1, "DECK", "HAND"),
            tag_in(40, 1, "S", "SPELL", "HAND", "COST", i64::MAX),
            tag_in(41, 1, "S", "SPELL", "HAND", "COST", i64::MAX),
            played(40, "S", 1, "PLAY"),
            played(41, "S", 1, "PLAY"),
        ],
    );
    assert_eq!(t.cs.my_spell_mana, i64::MAX, "我方法术法力饱和");
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_spell_mana, i64::MAX);

    // 对手一侧同口径（`note_opp_play`）
    feed(
        &mut t,
        &[
            tag_in(50, 2, "S", "SPELL", "HAND", "COST", i64::MAX),
            tag_in(51, 2, "S", "SPELL", "HAND", "COST", i64::MAX),
            played(50, "S", 2, "PLAY"),
            played(51, "S", 2, "PLAY"),
        ],
    );
    assert_eq!(t.cs.opp_spell_mana, i64::MAX, "对手法术法力饱和");
}

/// `card-support-questions.md` Q20（按 HDT `AbyssalCurseCounter`）：我方徽章是我给对手的诅咒、对手徽章是对手给我的，各取最近一次的
/// 伤害值，不相加（原 IR-A-08 相加溢出的问题随之没有了）；诅咒离手后值仍保留。
#[test]
fn q20_abyssal_curse_keeps_the_latest_value_given_to_the_other_side() {
    let mut t = tracker(vec![card("TSC_955t", 70, "SPELL")]).with_rules(Box::new(repo_rules()));
    let curse = |eid: i64, controller: i64, value: i64| {
        tag_in(
            eid,
            controller,
            "TSC_955t",
            "SPELL",
            "HAND",
            "TAG_SCRIPT_DATA_NUM_1",
            value,
        )
    };
    feed(
        &mut t,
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
            zone(60, "TSC_955t", 1, "SETASIDE", "HAND"),
            curse(60, 1, i64::MAX),
            zone(61, "TSC_955t", 1, "SETASIDE", "HAND"),
            curse(61, 1, i64::MAX),
            zone(70, "TSC_955t", 2, "SETASIDE", "HAND"),
            curse(70, 2, 3),
            curse(70, 2, 4),
        ],
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_abyssal_curse, Some(4), "我给对手的诅咒，取最近一次");
    assert_eq!(
        vm.opp_abyssal_curse,
        Some(i64::MAX),
        "对手给我的诅咒，不相加"
    );
    feed(&mut t, &[zone(70, "TSC_955t", 2, "HAND", "GRAVEYARD")]);
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_abyssal_curse, Some(4), "诅咒离手后值仍保留");
}

/* ─────────────── B1-03（= CR-08）：断线后先离开对局场景再重连 ─────────────── */

/// B1-03：读取批尾不能代替 GameEntity 头部结束；普通新局在首个 Player 行立即启动。
#[test]
fn b1_03_trailing_create_game_waits_for_header_end() {
    let mut parser = PowerLogParser::new();
    let mut out = Vec::new();
    parser.handle_line_into(&pw("CREATE_GAME"), &mut out);
    assert!(out.is_empty(), "头部没读完之前不定夺");
    parser.end_batch_into(&mut out);
    assert!(out.is_empty(), "批尾不能把尚未看到 STEP 的重连误判为新局");
    parser.handle_line_into(&pw("    GameEntity EntityID=1"), &mut out);
    parser.handle_line_into(&pw("        tag=CARDTYPE value=GAME"), &mut out);
    parser.end_batch_into(&mut out);
    assert!(out.is_empty(), "头部续行也可以跨批");
    parser.handle_line_into(
        &pw("    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]"),
        &mut out,
    );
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
    for split_create_game in [false, true] {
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
        let snapshot = b1_03_reconnect_snapshot();
        let evs = if split_create_game {
            let first = parse(&mut parser, &snapshot[..1]);
            assert!(first.is_empty(), "孤立的 CREATE_GAME 还不能判定对局身份");
            feed(&mut t, &first);
            assert!(!t.cs.game.in_game, "头部未完成，不能先按新局清掉恢复快照");
            parse(&mut parser, &snapshot[1..])
        } else {
            parse(&mut parser, &snapshot)
        };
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
}

/// IR-A-03：离场后重连走「清场 + 快照白名单恢复」，白名单漏了我方手牌入手回合与被反制账——
/// 整手牌入手回合被改写成重连回合（`turnsInHand` 归零），被反制的法术重新计入「本局法术」。
#[test]
fn ir_a_03_reconnect_after_leave_keeps_hand_enter_turn_and_countered_plays() {
    let mut t = tracker(vec![card("A", 11, "MINION"), card("S", 12, "SPELL")]);
    t.on_scene(Some("GAMEPLAY".into()));
    feed(
        &mut t,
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
                turn: 1,
                current_player_id: 1,
            },
            zone(20, "A", 1, "DECK", "HAND"),
            zone(21, "S", 1, "DECK", "HAND"),
            PowerEvent::Turn {
                turn: 3,
                current_player_id: 1,
            },
            // 对手的法术反制（奥秘 TRIGGER 里 COUNTER=1）落在我方这张法术上
            entity_tag(21, 1, "S", "COUNTER", 1),
            played(21, "S", 1, "PLAY"),
        ],
    );
    assert_eq!(t.cs.my_played.get("S"), Some(&1), "前置：打出照记");
    let before = t.counters_vm().expect("对局中");
    assert_eq!(before.my_spells_played, 0, "前置：被反制的法术不计");
    let hand_before = t.deck_vm().and_then(|vm| vm.hand).unwrap_or_default();
    assert_eq!(
        hand_before.iter().map(|h| h.turn).collect::<Vec<_>>(),
        vec![Some(1)],
        "前置：A 第 1 回合入手"
    );

    // 断线 → 客户端退回主界面（存快照并清场）→ 自动重连，快照把整手牌重放成 CREATED→HAND
    t.on_scene(Some("HUB".into()));
    assert!(!t.cs.game.in_game, "离场即清场");
    t.on_scene(Some("GAMEPLAY".into()));
    let mut replayed = zone(20, "A", 1, "CREATED", "HAND");
    if let PowerEvent::Zone {
        synthesized_snapshot,
        ..
    } = &mut replayed
    {
        *synthesized_snapshot = Some(true);
    }
    feed(
        &mut t,
        &[
            PowerEvent::GameStart {
                synthesized: None,
                reconnect: Some(true),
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
            replayed,
        ],
    );
    assert!(t.cs.game.in_game);
    assert_eq!(
        t.cs.my_played.get("S"),
        Some(&1),
        "前置：出牌历史从快照恢复"
    );
    let hand = t.deck_vm().and_then(|vm| vm.hand).unwrap_or_default();
    assert_eq!(
        hand.iter().map(|h| h.turn).collect::<Vec<_>>(),
        vec![Some(1)],
        "入手回合保留断线前的第 1 回合，不改写成重连回合"
    );
    assert_eq!(hand[0].turns_in_hand, Some(1), "在手 1 个游戏回合，不归零");
    let after = t.counters_vm().expect("对局中");
    assert_eq!(
        after.my_spells_played, before.my_spells_played,
        "被反制的法术不因重连重新计入本局法术"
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

/* ─────────────── B2-07 / CR-50：洗入按「块 × 牌库主人」计次、洗进对手牌库的来源 ─────────────── */

/// 对局已开打（第 3 回合、我方回合）的日志头，后面直接接块。
fn midgame_head() -> Vec<String> {
    let mut v = game_head(None);
    v.extend([
        pw("TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN"),
        pw("TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY"),
        pw("TAG_CHANGE Entity=GameEntity tag=TURN value=3"),
        pw("TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1"),
    ]);
    v
}

/// `[entityName=… id=… zone=… cardId=… player=…]` 形式的实体引用。
fn eref(id: i64, zone: &str, card_id: &str, player: i64) -> String {
    format!(
        "[entityName=卡{card_id} id={id} zone={zone} zonePos=1 cardId={card_id} player={player}]"
    )
}

/// 一次打出：手里的 `id` 进 PLAY 块，块内先落 ZONE=PLAY，再接 `inner`。
fn play_block(id: i64, card_id: &str, player: i64, inner: &[String]) -> Vec<String> {
    let mut v = vec![
        pw(&format!("SHOW_ENTITY - Updating Entity={} CardID={card_id}", eref(id, "DECK", "", player))),
        pw("    tag=CARDTYPE value=SPELL"),
        pw("    tag=ZONE value=HAND"),
        pw(&format!("    tag=CONTROLLER value={player}")),
        pw(&format!(
            "BLOCK_START BlockType=PLAY Entity={} EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1 ",
            eref(id, "HAND", card_id, player)
        )),
        pw(&format!("    TAG_CHANGE Entity={} tag=ZONE value=PLAY ", eref(id, "HAND", card_id, player))),
    ];
    v.extend(inner.iter().cloned());
    v.push(pw("BLOCK_END"));
    v
}

/// 块内新建一张进某方牌库的牌（身份可见，CREATOR 指向 `creator`）。
fn created_into_deck(id: i64, card_id: &str, controller: i64, creator: i64) -> Vec<String> {
    vec![
        pw(&format!(
            "    FULL_ENTITY - Creating ID={id} CardID={card_id}"
        )),
        pw("        tag=CARDTYPE value=SPELL"),
        pw(&format!("        tag=CONTROLLER value={controller}")),
        pw(&format!("        tag=CREATOR value={creator}")),
        pw("        tag=ZONE value=DECK"),
    ]
}

fn replay_lines(t: &mut Tracker, lines: &[String]) {
    let mut parser = PowerLogParser::new();
    let evs = parse(&mut parser, lines);
    feed(t, &evs);
}

/// B2-07：「洗入 3 张 X」一次效果 = 游戏里的 1 次洗入（Knockback / Underbrush Tracker 按「次」），
/// 旧实现按张记 3。
#[test]
fn b2_07_shuffle_counter_counts_times_not_cards() {
    let mut t = tracker(vec![card("SRC", 31, "SPELL"), card("X", 32, "SPELL")]);
    let mut lines = midgame_head();
    let mut inner = Vec::new();
    for id in 41..=43 {
        inner.extend(created_into_deck(id, "X", 1, 40));
    }
    lines.extend(play_block(40, "SRC", 1, &inner));
    replay_lines(&mut t, &lines);
    assert_eq!(t.cs.my_shuffled, 1, "一次效果洗入 3 张只算 1 次");
    assert_eq!(t.cs.created.get("X"), Some(&3), "牌库模型照样按张记");
}

/// B2-07：两次独立的洗入效果算 2 次。
#[test]
fn b2_07_separate_blocks_count_separately() {
    let mut t = tracker(vec![card("SRC", 31, "SPELL"), card("X", 32, "SPELL")]);
    let mut lines = midgame_head();
    lines.extend(play_block(40, "SRC", 1, &created_into_deck(41, "X", 1, 40)));
    lines.extend(play_block(50, "SRC", 1, &created_into_deck(51, "X", 1, 50)));
    replay_lines(&mut t, &lines);
    assert_eq!(t.cs.my_shuffled, 2);
}

/// B2-07：我方效果洗进**对手**牌库的牌不算对手的「洗入」；CR-50：它们在对手牌库已知牌里的来源是
/// 「我洗进去的」，不是「揭示」（生成牌没有 from_controller，旧实现按目标牌库控制者判成 reveal）。
#[test]
fn b2_07_cr50_my_shuffle_into_opp_deck() {
    let mut t = tracker(vec![card("SRC", 31, "SPELL"), card("BOMB", 33, "SPELL")]);
    let mut lines = midgame_head();
    let mut inner = created_into_deck(41, "BOMB", 2, 40);
    inner.extend(created_into_deck(42, "BOMB", 2, 40));
    lines.extend(play_block(40, "SRC", 1, &inner));
    replay_lines(&mut t, &lines);
    assert_eq!(t.cs.opp_shuffled, 0, "不是对手自己的效果");
    assert_eq!(t.cs.my_shuffled, 0);
    let sources: Vec<_> = t.cs.opp_deck_known.values().map(|e| e.source).collect();
    assert_eq!(
        sources,
        vec![
            hm_core::types::DeckKnownSource::ShuffledByMe,
            hm_core::types::DeckKnownSource::ShuffledByMe
        ]
    );
}

/* ─────────────── B2-01：伪装随从（Can be played on either side） ─────────────── */

fn repo_rules() -> hm_core::rules::RuleSet {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .join("rules");
    let rules = hm_core::rules::RuleSet::load(&dir);
    assert!(
        rules.rule_data_issues().is_empty(),
        "{:?}",
        rules.rule_data_issues()
    );
    rules
}

/// `player` 在自己的 PLAY 块里把手牌 `id`（伪装随从）打到 `to_side` 一侧。
/// `ctrl_first`：块内 CONTROLLER 先于 ZONE 改变（另一种顺序是 ZONE 先变）。
fn disguised_play(
    id: i64,
    card_id: &str,
    player: i64,
    to_side: i64,
    ctrl_first: bool,
) -> Vec<String> {
    let before = eref(id, "HAND", card_id, player);
    let mut v = vec![pw(&format!(
        "BLOCK_START BlockType=PLAY Entity={before} EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1 "
    ))];
    let ctrl = pw(&format!(
        "    TAG_CHANGE Entity={before} tag=CONTROLLER value={to_side} "
    ));
    if ctrl_first {
        let after = eref(id, "HAND", card_id, to_side);
        v.push(ctrl);
        v.push(pw(&format!(
            "    TAG_CHANGE Entity={after} tag=ZONE value=PLAY "
        )));
    } else {
        v.push(pw(&format!(
            "    TAG_CHANGE Entity={before} tag=ZONE value=PLAY "
        )));
        v.push(ctrl);
    }
    v.push(pw("BLOCK_END"));
    v
}

/// 我方手里的伪装随从 10（身份已揭示）。
fn my_disguised_in_hand(card_id: &str) -> Vec<String> {
    let mut v = midgame_head();
    v.extend([
        pw("FULL_ENTITY - Creating ID=10 CardID="),
        pw("    tag=ZONE value=DECK"),
        pw("    tag=CONTROLLER value=1"),
        pw("    tag=CARDTYPE value=INVALID"),
        pw(&format!(
            "SHOW_ENTITY - Updating Entity={} CardID={card_id}",
            eref(10, "DECK", "", 1)
        )),
        pw("    tag=CARDTYPE value=MINION"),
        pw("    tag=ZONE value=HAND"),
    ]);
    v
}

fn assert_my_disguised_play(t: &Tracker, card_id: &str) {
    assert_eq!(
        t.cs.my_played.get(card_id),
        Some(&1),
        "我打出的牌记在我方已打出"
    );
    assert_eq!(t.cs.opp_played.get(card_id), None, "不记成对手打出");
    assert_eq!(t.cs.opp_not_in_deck_played, 0);
    assert!(!t.cs.my_hand.contains_key(&10) && !t.cs.opp_hand.contains_key(&10));
    let timeline: Vec<_> =
        t.cs.play_timeline
            .iter()
            .map(|p| (p.side, p.card_id.as_str()))
            .collect();
    assert_eq!(timeline, vec![(hm_core::types::MatchSide::Me, card_id)]);
    assert_eq!(
        t.cs.minions_in_play.get(&10).map(|m| m.controller),
        Some(2),
        "场上它站在对手一侧"
    );
}

/// B2-01 顺序 A：CONTROLLER 先于 ZONE。旧实现先按「我的手牌被偷」挪进对手手牌，再记成对手打出。
#[test]
fn b2_01_disguised_ctrl_first_is_my_play() {
    let mut t = tracker(vec![card("JAIL_461", 21, "MINION")]);
    let mut lines = my_disguised_in_hand("JAIL_461");
    lines.extend(disguised_play(10, "JAIL_461", 1, 2, true));
    replay_lines(&mut t, &lines);
    assert_my_disguised_play(&t, "JAIL_461");
}

/// B2-01 顺序 B：ZONE 先于 CONTROLLER。旧实现两边都不计，这次打出整条消失。
#[test]
fn b2_01_disguised_zone_first_is_my_play() {
    let mut t = tracker(vec![card("JAIL_461", 21, "MINION")]);
    let mut lines = my_disguised_in_hand("JAIL_461");
    lines.extend(disguised_play(10, "JAIL_461", 1, 2, false));
    replay_lines(&mut t, &lines);
    assert_my_disguised_play(&t, "JAIL_461");
}

/// B2-01：对手在自己回合把伪装随从打到我方一侧。旧实现记成我方打出，并在对手回合按「我方打出随从」
/// 排除对手的奥秘（爆炸符文 / 狙击……）。
#[test]
fn b2_01_opp_disguised_onto_my_side_keeps_opp_secrets() {
    for ctrl_first in [true, false] {
        let mut t =
            tracker(vec![card("JAIL_455", 22, "MINION")]).with_rules(Box::new(repo_rules()));
        let mut lines = midgame_head();
        lines.extend([
            pw("TAG_CHANGE Entity=GameEntity tag=TURN value=4"),
            pw("TAG_CHANGE Entity=Opp#456 tag=CURRENT_PLAYER value=1"),
            pw("TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0"),
            pw("FULL_ENTITY - Creating ID=50 CardID="),
            pw("    tag=ZONE value=SECRET"),
            pw("    tag=CONTROLLER value=2"),
            pw("    tag=CARDTYPE value=INVALID"),
            pw("FULL_ENTITY - Creating ID=10 CardID="),
            pw("    tag=ZONE value=HAND"),
            pw("    tag=CONTROLLER value=2"),
            pw("    tag=CARDTYPE value=INVALID"),
        ]);
        lines.extend(disguised_play(10, "JAIL_455", 2, 1, ctrl_first));
        replay_lines(&mut t, &lines);
        assert!(!t.cs.game.my_turn, "前置：对手回合");
        assert_eq!(
            t.cs.opp_played.get("JAIL_455"),
            Some(&1),
            "对手打出（ctrl_first={ctrl_first}）"
        );
        assert_eq!(t.cs.my_played.get("JAIL_455"), None);
        assert_eq!(
            t.cs.minions_in_play.get(&10).map(|m| m.controller),
            Some(1),
            "场上它站在我方一侧"
        );
        let elim = &t.cs.active_secrets[&50];
        assert!(elim.is_empty(), "对手回合的动作不排除对手奥秘：{elim:?}");
    }
}

/// IR-A-04：对手打出的牌是隐藏的，PLAY 块里通常先有一条 `SHOW_ENTITY` 揭示身份；换控若写在
/// 这个定义块里（`tag=CONTROLLER value=<我>`），旧实现把它当成「对手手牌被偷到我手」发成 HAND 区
/// `ControlChange`，随后的 ZONE=PLAY 照常记成对手打出，我方手牌里却留下一条幽灵条目。
/// ⏳ 真实伪装随从日志的行序待真机核实（raw A.md IR-A-04），这里按防御口径锁住。
#[test]
fn ir_a_04_opp_disguised_ctrl_in_show_entity_block_leaves_no_ghost() {
    let mut t = tracker(vec![card("JAIL_455", 22, "MINION")]).with_rules(Box::new(repo_rules()));
    let hidden =
        "[entityName=UNKNOWN ENTITY [cardType=INVALID] id=10 zone=HAND zonePos=1 cardId= player=2]";
    let mut lines = midgame_head();
    lines.extend([
        pw("TAG_CHANGE Entity=GameEntity tag=TURN value=4"),
        pw("TAG_CHANGE Entity=Opp#456 tag=CURRENT_PLAYER value=1"),
        pw("TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0"),
        pw("FULL_ENTITY - Creating ID=10 CardID="),
        pw("    tag=ZONE value=HAND"),
        pw("    tag=CONTROLLER value=2"),
        pw("    tag=CARDTYPE value=INVALID"),
        pw(&format!(
            "BLOCK_START BlockType=PLAY Entity={hidden} EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1 "
        )),
        pw(&format!("    SHOW_ENTITY - Updating Entity={hidden} CardID=JAIL_455")),
        pw("        tag=CONTROLLER value=1"),
        pw("        tag=CARDTYPE value=MINION"),
        pw("        tag=ZONE value=HAND"),
        pw(&format!(
            "    TAG_CHANGE Entity={} tag=ZONE value=PLAY ",
            eref(10, "HAND", "JAIL_455", 1)
        )),
        pw("BLOCK_END"),
    ]);
    let mut parser = PowerLogParser::new();
    let evs = parse(&mut parser, &lines);
    assert!(
        !evs.iter()
            .any(|e| matches!(e, PowerEvent::ControlChange { entity_id: 10, .. })),
        "打出的一部分，不是偷牌：{evs:?}"
    );
    feed(&mut t, &evs);
    assert!(!t.cs.game.my_turn, "前置：对手回合");
    assert!(!t.cs.my_hand.contains_key(&10), "我方手牌不留幽灵条目");
    assert!(!t.cs.my_stolen_hand.contains(&10));
    assert!(!t.cs.my_hand_gained.contains_key(&10));
    assert_eq!(t.cs.opp_played.get("JAIL_455"), Some(&1), "记成对手打出");
    assert_eq!(t.cs.my_played.get("JAIL_455"), None);
    assert_eq!(
        t.cs.minions_in_play.get(&10).map(|m| m.controller),
        Some(1),
        "场上它站在我方一侧"
    );
}

/* ─────────────── B2-02 / B2-18 / B2-16：备牌区类型与牌库整体变形（deckModel.json） ─────────────── */

use hm_core::tracker::deck::{DeckstringCodec, DecodedDeck, SideboardCard};

/// 不解码真码：直接给出一副预设的解码结果。
struct FakeCodec(DecodedDeck);

impl DeckstringCodec for FakeCodec {
    fn extract(&self, text: &str) -> Option<String> {
        Some(text.to_owned())
    }
    fn decode(&self, _code: &str) -> Result<DecodedDeck, String> {
        Ok(self.0.clone())
    }
}

fn counts(my_deck: i64) -> PowerEvent {
    PowerEvent::Counts {
        hand: IndexMap::new(),
        deck: [("1".to_string(), my_deck), ("2".to_string(), 30)]
            .into_iter()
            .collect(),
    }
}

fn played(entity_id: i64, card_id: &str, controller: i64, to: &str) -> PowerEvent {
    let mut ev = zone(entity_id, card_id, controller, "HAND", to);
    if let PowerEvent::Zone { being_played, .. } = &mut ev {
        *being_played = true;
    }
    ev
}

/// 真实 Beatrix 卡组码（`AAECAYrlBgjw…`）的形状：主牌 29 + Beatrix×1，备牌区 JAIL_328 → JAIL_397。
fn beatrix_deck() -> DecodedDeck {
    DecodedDeck {
        heroes: vec![7],
        cards: vec![(11, 29), (126621, 1)],
        sideboards: vec![SideboardCard {
            card: 126618,
            owner: 126621,
            count: 1,
        }],
        format: 2,
    }
}

fn beatrix_cards() -> Vec<CardData> {
    vec![
        card("A", 11, "MINION"),
        card("JAIL_397", 126621, "MINION"),
        card("JAIL_328", 126618, "MINION"),
    ]
}

fn bound(cards: Vec<CardData>, deck: DecodedDeck) -> Tracker {
    let mut t = tracker(cards)
        .with_rules(Box::new(repo_rules()))
        .with_deckstring(Box::new(FakeCodec(deck)));
    t.set_active_deck("code").expect("绑卡组");
    feed(
        &mut t,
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
    );
    t
}

/// B2-02：Commander Beatrix 的 10 张复制组卡时就进牌库（共 40 张）。旧实现卡组列表没有这一行，
/// 10 张只落进「未知」；打出一张后备牌区那行显示「已用完」，牌库里其实还剩 9 张。
#[test]
fn b2_02_beatrix_copies_join_the_deck_model() {
    let mut t = bound(beatrix_cards(), beatrix_deck());
    feed(&mut t, &[counts(40)]);
    let vm = t.deck_vm().expect("有卡组");
    let bruiser = vm
        .cards
        .iter()
        .find(|c| c.card_id == "JAIL_328")
        .expect("Bruiser 在卡组列表里");
    assert_eq!((bruiser.initial, bruiser.remaining), (10, 10));
    assert_eq!(vm.unknown_count, 0, "40 张全部有身份");
    assert!(vm.sideboards.is_empty(), "并入牌库的备牌区不再单列");

    feed(
        &mut t,
        &[zone(10, "JAIL_328", 1, "DECK", "HAND"), counts(39)],
    );
    let vm = t.deck_vm().expect("有卡组");
    let bruiser = vm
        .cards
        .iter()
        .find(|c| c.card_id == "JAIL_328")
        .expect("Bruiser");
    assert_eq!(bruiser.remaining, 9, "抽到一张，牌库里还剩 9 张");
    assert_eq!(vm.unknown_count, 0);
    let gained =
        t.cs.my_hand_gained
            .get(&10)
            .expect("按游戏口径不算初始卡组");
    assert!(!gained.foreign, "不是异职业 / 卡组码外");

    feed(&mut t, &[played(10, "JAIL_328", 1, "PLAY")]);
    assert_eq!(
        t.cs.my_not_in_deck_played, 1,
        "Techysaurus 口径：打出一张不在初始卡组的牌"
    );
    feed(
        &mut t,
        &[
            zone(10, "JAIL_328", 1, "PLAY", "HAND"),
            played(10, "JAIL_328", 1, "PLAY"),
        ],
    );
    assert_eq!(
        t.cs.my_not_in_deck_played, 2,
        "并入备牌回手重打仍非初始卡组牌"
    );
    let vm = t.deck_vm().expect("有卡组");
    assert_eq!(
        vm.cards
            .iter()
            .find(|c| c.card_id == "JAIL_328")
            .map(|c| c.remaining),
        Some(9)
    );
}

/// B2-02：导入对手卡组码时同口径并入。
#[test]
fn b2_02_beatrix_copies_join_imported_opp_deck() {
    let mut t = bound(beatrix_cards(), DecodedDeck::default());
    t.deckstring = Box::new(FakeCodec(beatrix_deck()));
    t.import_opponent_deck("code").expect("导入对手卡组");
    let bruiser =
        t.cs.opp_entries
            .get(&126618)
            .expect("对手卡组里有 Bruiser 这一行");
    assert_eq!((bruiser.initial, bruiser.remaining), (10, 10));
}

/// E.T.C. / King of the Underbelly 的备牌区不进牌库（仍单列一组，旧口径）。
#[test]
fn b2_02_separate_sideboards_stay_out_of_the_deck() {
    let deck = DecodedDeck {
        heroes: vec![7],
        cards: vec![(11, 29), (90749, 1)],
        sideboards: vec![SideboardCard {
            card: 55,
            owner: 90749,
            count: 1,
        }],
        format: 2,
    };
    let mut t = bound(
        vec![
            card("A", 11, "MINION"),
            card("ETC_080", 90749, "MINION"),
            card("BAND", 55, "MINION"),
        ],
        deck,
    );
    feed(&mut t, &[counts(30)]);
    let vm = t.deck_vm().expect("有卡组");
    assert!(!vm.cards.iter().any(|c| c.card_id == "BAND"));
    assert_eq!(vm.sideboards.len(), 1);
    assert_eq!(vm.sideboards[0].cards[0].remaining, 1);
}

/// B2-18：Zilliax Deluxe 3000 的模块不会单独「打出」，旧实现永远显示剩余 1；本体卡库费用 0，
/// 按费用排序落在 0 费。改为模块剩余跟随本体、本体费用取模块之和。
#[test]
fn b2_18_zilliax_modules_follow_owner_and_cost_is_sum() {
    let zilliax = |id: &str, dbf: i64| CardData {
        name: "Zilliax Deluxe 3000".into(),
        cost: 0,
        ..card(id, dbf, "MINION")
    };
    let module = |id: &str, dbf: i64, cost: i64| CardData {
        cost,
        collectible: false,
        ..card(id, dbf, "MINION")
    };
    let deck = DecodedDeck {
        heroes: vec![7],
        cards: vec![(11, 29), (102983, 1)],
        sideboards: vec![
            SideboardCard {
                card: 104947,
                owner: 102983,
                count: 1,
            },
            SideboardCard {
                card: 104951,
                owner: 102983,
                count: 1,
            },
            SideboardCard {
                card: 110446,
                owner: 102983,
                count: 1,
            },
        ],
        format: 1,
    };
    let mut t = bound(
        vec![
            card("A", 11, "MINION"),
            zilliax("TOY_330", 102983),
            module("TOY_330t95", 104947, 3),
            module("TOY_330t99", 104951, 5),
            zilliax("TOY_330t11", 110446),
        ],
        deck,
    );
    feed(&mut t, &[counts(30)]);
    let vm = t.deck_vm().expect("有卡组");
    let z = vm
        .cards
        .iter()
        .find(|c| c.card_id == "TOY_330")
        .expect("本体");
    assert_eq!(z.cost, 8, "费用 = 模块 3 + 5");
    assert!(vm.sideboards[0].cards.iter().all(|c| c.remaining == 1));

    // 抽到本体（日志里是外观款的 id）
    feed(
        &mut t,
        &[zone(10, "TOY_330t11", 1, "DECK", "HAND"), counts(29)],
    );
    let vm = t.deck_vm().expect("有卡组");
    assert_eq!(
        vm.cards
            .iter()
            .find(|c| c.card_id == "TOY_330")
            .map(|c| c.remaining),
        Some(0)
    );
    let left: Vec<i64> = vm.sideboards[0].cards.iter().map(|c| c.remaining).collect();
    assert_eq!(left, vec![0, 0, 0], "模块跟着本体离开牌库");
}

/// B2-16：Envoy of the Glade / Irida Sinseeker 让牌库整体变形 / 送进虚空，逐张剩余不再可信：
/// 打「模型已污染」标记，界面降级而不是给错数。
#[test]
fn b2_16_deck_transform_cards_taint_my_deck_model() {
    // IR-A2-10：B2-16 只收了计划点名的两张标准卡；卡文「Transform … in your deck」的狂野同效卡
    // （龙眠净化者 / 利亚姆王子 / 普瑞斯托女士 / 愚人套牌）同样让逐张剩余不可信
    for taint in [
        "EDR_873", "JAIL_719", "DRG_062", "GIL_694", "SW_078", "DMF_108",
    ] {
        let mut t = bound(
            vec![card("A", 11, "MINION"), card(taint, 116495, "MINION")],
            DecodedDeck {
                heroes: vec![7],
                cards: vec![(11, 29), (116495, 1)],
                sideboards: Vec::new(),
                format: 2,
            },
        );
        assert_eq!(t.deck_vm().and_then(|v| v.model_tainted), None);
        feed(
            &mut t,
            &[
                zone(10, taint, 1, "DECK", "HAND"),
                played(10, taint, 1, "PLAY"),
            ],
        );
        assert_eq!(
            t.deck_vm().and_then(|v| v.model_tainted),
            Some(true),
            "{taint} 打出后我方卡组模型标记为已污染"
        );
    }
}

/// B2-16：我方牌库里的牌被变形（CHANGE_ENTITY 与离库同块）同样打标记。
#[test]
fn b2_16_identity_change_in_my_deck_taints_model() {
    let mut t = bound(
        vec![card("A", 11, "MINION"), card("DRUID_X", 77, "MINION")],
        DecodedDeck {
            heroes: vec![7],
            cards: vec![(11, 30)],
            sideboards: Vec::new(),
            format: 2,
        },
    );
    let mut ev = zone(10, "DRUID_X", 1, "DECK", "HAND");
    if let PowerEvent::Zone {
        identity_changed, ..
    } = &mut ev
    {
        *identity_changed = Some(true);
    }
    feed(&mut t, &[ev]);
    assert_eq!(t.deck_vm().and_then(|v| v.model_tainted), Some(true));
}

/// B2-16：Dragon Soul, Shattered 开局拆成 6 张精华，旧实现本体那行永远 1/1。过了调度即归零。
#[test]
fn b2_16_dragon_soul_is_consumed_after_mulligan() {
    let mut t = bound(
        vec![
            card("A", 11, "MINION"),
            card("CATA_EVENT_110", 123345, "SPELL"),
        ],
        DecodedDeck {
            heroes: vec![7],
            cards: vec![(11, 29), (123345, 1)],
            sideboards: Vec::new(),
            format: 2,
        },
    );
    feed(&mut t, &[PowerEvent::Mulligan { active: true }]);
    assert_eq!(
        t.deck.get(123345).map(|e| e.remaining),
        Some(1),
        "调度期还在"
    );
    feed(&mut t, &[PowerEvent::Mulligan { active: false }]);
    assert_eq!(t.deck.get(123345).map(|e| e.remaining), Some(0));
    assert_eq!(
        t.deck_vm().and_then(|v| v.model_tainted),
        None,
        "拆分是确定的，不降级"
    );
}

/* ─────────────── B2-08 / B2-19：牌库里的生成牌（created / 「?」桶） ─────────────── */

fn with_creator(mut ev: PowerEvent, creator: &str) -> PowerEvent {
    if let PowerEvent::Zone {
        creator_card_id, ..
    } = &mut ev
    {
        *creator_card_id = Some(creator.into());
    }
    ev
}

fn deck_reveal(entity_id: i64, card_id: &str) -> PowerEvent {
    PowerEvent::Reveal {
        entity_id,
        card_id: card_id.into(),
        controller: 1,
        zone: "DECK".into(),
        premium: 0,
        identity_changed: None,
        creator_dbf_id: None,
        creator_card_id: Some("SRC".into()),
    }
}

/// B2-08：已知身份的生成牌在牌库里被再次揭示（Xavius / 拼点 / 疏浚），created 被重复计数；
/// 两张都抽走后牌库面板还剩 1 张幽灵 X。
#[test]
fn b2_08_revealed_known_created_card_is_not_double_counted() {
    let mut t = started(vec![card("A", 11, "MINION"), card("X", 31, "SPELL")]);
    t.deck.add(11, 2);
    feed(
        &mut t,
        &[
            with_creator(zone(40, "X", 1, "CREATED", "DECK"), "SRC"),
            with_creator(zone(41, "X", 1, "CREATED", "DECK"), "SRC"),
            deck_reveal(40, "X"),
        ],
    );
    assert_eq!(t.cs.created.get("X"), Some(&2), "同一实体不第二次计入");
    feed(
        &mut t,
        &[
            zone(40, "X", 1, "DECK", "HAND"),
            zone(41, "X", 1, "DECK", "HAND"),
        ],
    );
    assert_eq!(t.cs.created.get("X"), Some(&0));
    let vm = t.deck_vm().expect("有卡组");
    assert!(
        !vm.created_cards.iter().any(|c| c.card_id == "X"),
        "不留幽灵"
    );
}

/// B2-08：隐藏的 CREATED→DECK 记进「?」桶；牌库内揭示时「转正」成具体卡，离库时按卡扣。
#[test]
fn b2_08_hidden_created_card_goes_to_unknown_bucket_then_converts() {
    let mut t = started(vec![card("A", 11, "MINION"), card("X", 31, "SPELL")]);
    t.deck.add(11, 2);
    feed(
        &mut t,
        &[with_creator(zone(40, "", 1, "CREATED", "DECK"), "SRC")],
    );
    assert_eq!(t.cs.created.get("?"), Some(&1), "隐藏洗入先记「?」");
    feed(&mut t, &[deck_reveal(40, "X")]);
    assert_eq!(t.cs.created.get("?"), Some(&0), "揭示即转正");
    assert_eq!(t.cs.created.get("X"), Some(&1));
    feed(&mut t, &[zone(40, "X", 1, "DECK", "HAND")]);
    assert_eq!(t.cs.created.get("X"), Some(&0));
    assert_eq!(t.cs.created.get("?"), Some(&0));
}

/// B2-19：「从牌库发现」的生成池（Xavius EDR_856，source=deck）不含已知身份的洗入牌。
#[test]
fn b2_19_deck_gen_pool_includes_known_shuffled_cards() {
    let mut t = started(vec![
        card("A", 11, "MINION"),
        card("X", 31, "MINION"),
        card("EDR_856", 500, "MINION"),
    ])
    .with_rules(Box::new(repo_rules()));
    t.deck.add(11, 2);
    feed(
        &mut t,
        &[with_creator(zone(40, "X", 1, "CREATED", "DECK"), "SRC")],
    );
    let related = t.dynamic_related("EDR_856").expect("有生成池");
    let ids: Vec<&str> = related.cards.iter().map(|c| c.card_id.as_str()).collect();
    assert!(ids.contains(&"A"), "卡组条目在池里：{ids:?}");
    assert!(ids.contains(&"X"), "已知身份的洗入牌也在牌库里：{ids:?}");
}

/* ─────────────── B2-13：洗入的复制 / 偷来的牌从牌库抽到后打出 ─────────────── */

/// B2-13：本局洗入一张卡组内同名牌的复制，抽到后打出——游戏口径（Techysaurus）算「不在初始卡组」，
/// 旧实现只看卡组码里有没有这张，记 0。
#[test]
fn b2_13_generated_copy_drawn_from_deck_counts_as_not_in_deck() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    t.deck.add(11, 2);
    feed(
        &mut t,
        &[
            with_creator(zone(40, "A", 1, "CREATED", "DECK"), "SRC"),
            zone(40, "A", 1, "DECK", "HAND"),
        ],
    );
    let gained =
        t.cs.my_hand_gained
            .get(&40)
            .expect("抽到的是生成牌：记「获得」");
    assert!(!gained.foreign, "卡组码里有这张，不是异职业");
    feed(&mut t, &[played(40, "A", 1, "PLAY")]);
    assert_eq!(t.cs.my_not_in_deck_played, 1);
    feed(
        &mut t,
        &[zone(40, "A", 1, "PLAY", "HAND"), played(40, "A", 1, "PLAY")],
    );
    assert_eq!(
        t.cs.my_not_in_deck_played, 2,
        "生成牌回手重打仍非初始卡组牌"
    );
    assert_eq!(t.deck.get(11).map(|e| e.remaining), Some(2), "卡组剩余不动");
}

/// B2-13 的反面：原卡组里的牌抽到打出仍不计。
#[test]
fn b2_13_original_deck_card_is_not_counted() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    t.deck.add(11, 2);
    feed(
        &mut t,
        &[
            zone(40, "A", 1, "DECK", "HAND"),
            PowerEvent::ControlChange {
                entity_id: 40,
                card_id: "A".into(),
                from_controller: 1,
                to_controller: 2,
                zone: "HAND".into(),
            },
            PowerEvent::ControlChange {
                entity_id: 40,
                card_id: "A".into(),
                from_controller: 2,
                to_controller: 1,
                zone: "HAND".into(),
            },
        ],
    );
    assert!(
        !t.cs.my_hand_gained.contains_key(&40),
        "原牌换控回来仍保留自己的牌库来源"
    );
    feed(
        &mut t,
        &[
            zone(40, "A", 1, "HAND", "DECK"),
            PowerEvent::ControlChange {
                entity_id: 40,
                card_id: "A".into(),
                from_controller: 1,
                to_controller: 2,
                zone: "DECK".into(),
            },
            PowerEvent::ControlChange {
                entity_id: 40,
                card_id: "A".into(),
                from_controller: 2,
                to_controller: 1,
                zone: "DECK".into(),
            },
        ],
    );
    assert_eq!(
        t.deck.get(11).map(|e| e.remaining),
        Some(2),
        "库中换控往返归还原始条目"
    );
    assert!(!t.cs.my_deck_generated.contains(&40));
    assert_eq!(t.cs.created.get("A").copied().unwrap_or(0), 0);
    feed(
        &mut t,
        &[zone(40, "A", 1, "DECK", "HAND"), played(40, "A", 1, "PLAY")],
    );
    assert_eq!(t.cs.my_not_in_deck_played, 0);
    assert_eq!(t.deck.get(11).map(|e| e.remaining), Some(1));
}

/* ─────────────── B2-09（tracker 部分）：卡库没收录的新卡 ─────────────── */

/// B2-09：补丁日卡库落后，卡组里的新卡解析不出（`#dbf` 那行）。抽到这张时旧实现标「获得·异职业」、
/// 永不扣卡组；改为记「未知」（不标获得），卡库更新（`refresh_names`）后重算扣掉那一行。
#[test]
fn b2_09_unknown_card_draw_is_unresolved_then_reconciled_after_cards_refresh() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    t.deck.add(11, 2);
    t.deck.add(99, 1);
    feed(&mut t, &[zone(10, "NEW_X", 1, "DECK", "HAND")]);
    assert!(
        !t.cs.my_hand_gained.contains_key(&10),
        "卡组里还有未解析的新卡：查不到的抽牌记「未知」，不标获得 / 异职业"
    );
    assert_eq!(
        t.deck.get(99).map(|e| e.remaining),
        Some(1),
        "还扣不了（不知道是哪张）"
    );

    // 卡库刷新后收录了 NEW_X（dbf 99）
    t.cards = Box::new(db_of([
        card("A", 11, "MINION"),
        card("NEW_X", 99, "MINION"),
    ]));
    t.refresh_names();
    assert_eq!(
        t.deck.get(99).map(|e| e.remaining),
        Some(0),
        "卡库更新后补扣"
    );
    assert!(!t.cs.my_hand_gained.contains_key(&10));
    let hand = t.deck_vm().and_then(|v| v.hand).expect("手牌");
    assert_eq!(hand[0].gained, None);
}

/// B2-09：卡库更新后仍对不上卡组（确实是卡组外的牌）→ 补记「获得·异职业」。
#[test]
fn b2_09_reconciled_card_outside_the_deck_is_marked_foreign() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    t.deck.add(11, 2);
    t.deck.add(99, 1);
    feed(&mut t, &[zone(10, "NEW_Y", 1, "DECK", "HAND")]);
    t.cards = Box::new(db_of([
        card("A", 11, "MINION"),
        card("NEW_X", 99, "MINION"),
        card("NEW_Y", 98, "MINION"),
    ]));
    t.refresh_names();
    assert_eq!(t.deck.get(99).map(|e| e.remaining), Some(1));
    assert!(t.cs.my_hand_gained.get(&10).is_some_and(|g| g.foreign));
}

/// B2-09：卡组全部解析得出时，查不到的抽牌仍按旧口径标「获得·异职业」。
#[test]
fn b2_09_unknown_draw_with_fully_resolved_deck_stays_foreign() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    t.deck.add(11, 2);
    feed(&mut t, &[zone(10, "NEW_X", 1, "DECK", "HAND")]);
    assert!(t.cs.my_hand_gained.get(&10).is_some_and(|g| g.foreign));
}

/* ─────────────── B2-06：回溯（Rewind）派生状态恢复 ─────────────── */

/// B2-06：真实日志以 GAME_RESET 恢复出牌前快照，然后在块外重新结算。
/// 原用例假定孤立 USED_REWIND 开启整回合重放，已被 2026-11 的真实输入证伪；
/// 保留各项独立预期，改为使用解析器确认的动作检查点 / 撤销协议。
#[test]
fn b2_06_rewind_does_not_double_count_plays_draws_or_deaths() {
    let mut t = started(vec![
        card("A", 11, "MINION"),
        card("B", 12, "MINION"),
        card("C", 13, "MINION"),
        card("M", 14, "MINION"),
        card("TIME_003", 15, "MINION"),
    ]);
    feed(
        &mut t,
        &[
            zone(40, "M", 1, "CREATED", "PLAY"),
            zone(20, "A", 1, "DECK", "HAND"),
            zone(30, "TIME_003", 1, "DECK", "HAND"),
            PowerEvent::ActionCheckpoint {
                entity_id: 30,
                block_seq: 1,
            },
            // 第一次结算：打出、抽到 B、M 阵亡
            played(30, "TIME_003", 1, "PLAY"),
            zone(21, "B", 1, "DECK", "HAND"),
            zone(40, "M", 1, "PLAY", "GRAVEYARD"),
        ],
    );
    assert_eq!(t.cs.my_cards_drawn, 3);
    assert_eq!(t.cs.my_minions_died, 1);
    // 回溯：整局退回打出之前，再重放
    feed(
        &mut t,
        &[
            PowerEvent::ActionRollback { block_seq: 1 },
            PowerEvent::Rewind {
                source: "GAME_RESET".into(),
            },
            played(30, "TIME_003", 1, "PLAY"),
            zone(22, "C", 1, "DECK", "HAND"),
        ],
    );
    assert_eq!(
        t.cs.my_played.get("TIME_003"),
        Some(&1),
        "同一张牌只算一次打出"
    );
    assert_eq!(
        t.cs.play_timeline
            .iter()
            .filter(|p| p.card_id == "TIME_003")
            .count(),
        1
    );
    assert_eq!(
        t.cs.my_cards_drawn, 3,
        "回滚的抽牌撤销，重放的抽牌照计（A、TIME_003、C）"
    );
    assert_eq!(t.cs.my_shuffled, 0, "回滚回库不是洗入");
    assert_eq!(t.cs.my_minions_died, 0, "回滚复活的随从不算阵亡");
    assert!(
        !t.cs.my_grave.values().any(|g| g.card_id == "M"),
        "墓地里不留幽灵：{:?}",
        t.cs.my_grave
    );
}

/// B2-06：重复记账只靠 `ActionRollback` 恢复动作检查点的快照来撤销，追踪器不按「同一实体再次打出」猜测回溯；
/// 没有撤销时，「弹回手再打出」照常计两次。
#[test]
fn b2_06_bounce_replay_without_rewind_still_counts_twice() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    feed(
        &mut t,
        &[
            zone(20, "A", 1, "DECK", "HAND"),
            played(20, "A", 1, "PLAY"),
            zone(20, "A", 1, "PLAY", "HAND"),
            played(20, "A", 1, "PLAY"),
        ],
    );
    assert_eq!(t.cs.my_played.get("A"), Some(&2));
}

/// B2-06：单独的回溯标记（USED_REWIND 也出现在重新结算后的定义里）不撤销任何记账，再次打出照常计数。
#[test]
fn b2_06_lone_rewind_marker_does_not_dedupe_replays() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    feed(
        &mut t,
        &[
            zone(20, "A", 1, "DECK", "HAND"),
            played(20, "A", 1, "PLAY"),
            PowerEvent::Rewind {
                source: "USED_REWIND".into(),
            },
            zone(20, "A", 1, "PLAY", "HAND"),
            played(20, "A", 1, "PLAY"),
        ],
    );
    assert_eq!(t.cs.my_played.get("A"), Some(&2));
}

/// B2-06：解析器识别三种回溯标记（GAME_RESET 块 / RESET_GAME 行 / USED_REWIND 标签），
/// GAME_RESET 块内的区移动带 `in_game_reset`。
#[test]
fn b2_06_parser_emits_rewind_boundaries() {
    let mut parser = PowerLogParser::new();
    let mut lines = midgame_head();
    lines.extend([
        pw("FULL_ENTITY - Creating ID=40 CardID=M"),
        pw("    tag=CARDTYPE value=MINION"),
        pw("    tag=CONTROLLER value=1"),
        pw("    tag=ZONE value=GRAVEYARD"),
        pw("BLOCK_START BlockType=GAME_RESET Entity=GameEntity EffectCardId= EffectIndex=0 Target=0 SubOption=-1 "),
        pw("    TAG_CHANGE Entity=[entityName=卡M id=40 zone=GRAVEYARD zonePos=0 cardId=M player=1] tag=ZONE value=PLAY "),
        pw("BLOCK_END"),
        pw("RESET_GAME"),
        pw("TAG_CHANGE Entity=Me#123 tag=USED_REWIND value=1"),
    ]);
    let evs = parse(&mut parser, &lines);
    let sources: Vec<&str> = evs
        .iter()
        .filter_map(|e| match e {
            PowerEvent::Rewind { source } => Some(source.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(sources, vec!["GAME_RESET", "RESET_GAME", "USED_REWIND"]);
    let back = evs
        .iter()
        .find_map(|e| match e {
            PowerEvent::Zone {
                entity_id: 40,
                from,
                block_ctx,
                ..
            } if from == "GRAVEYARD" => block_ctx.clone(),
            _ => None,
        })
        .expect("GAME_RESET 块里的回滚移动");
    assert!(back.in_game_reset);
}

/// B2-20：真实 POWER 块→未知手牌来源→重连→奥秘池；重新洗入后普通抽牌不能沿用旧限制。
#[test]
fn b2_20_drawer_survives_reconnect_and_constrains_secret() {
    let mut parser = PowerLogParser::new();
    let mut lines = midgame_head();
    lines.extend([
        pw("FULL_ENTITY - Creating ID=40 CardID=FIR_929"),
        pw("    tag=CARDTYPE value=MINION"),
        pw("    tag=CONTROLLER value=2"),
        pw("    tag=ZONE value=PLAY"),
        pw("FULL_ENTITY - Creating ID=50 CardID="),
        pw("    tag=CARDTYPE value=SPELL"),
        pw("    tag=CONTROLLER value=2"),
        pw("    tag=ZONE value=DECK"),
        pw("BLOCK_START BlockType=POWER Entity=[entityName=Living Flame id=40 zone=PLAY zonePos=1 cardId=FIR_929 player=2] EffectCardId= EffectIndex=0 Target=0 SubOption=-1"),
        pw("    TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY id=50 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND"),
        pw("BLOCK_END"),
    ]);
    let events = parse(&mut parser, &lines);
    let secret = |id, dbf, school: &str| CardData {
        mechanics: Some(vec!["SECRET".into()]),
        spell_school: Some(school.into()),
        card_class: Some("MAGE".into()),
        ..card(id, dbf, "SPELL")
    };
    let mut t = tracker(vec![
        card("FIR_929", 40, "MINION"),
        secret("FIRE", 50, "FIRE"),
        secret("FROST", 51, "FROST"),
    ])
    .with_rules(Box::new(hm_core::rules::RuleSet::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"),
    )));
    feed(&mut t, &events);
    t.cs.hero_classes.insert(2, "MAGE".into());
    let hand = t.opp_vm().hand;
    assert_eq!(hand.len(), 1);
    assert_eq!(hand[0].drawer_card_id.as_deref(), Some("FIR_929"));
    assert_eq!(hand[0].creator_card_id, None, "抽到不是生成");
    let history = hm_core::tracker::reconnect::capture_reconnect_history(&t.cs);
    t.cs.entity_drawers.clear();
    hm_core::tracker::reconnect::restore_reconnect_history(&mut t.cs, &history);
    feed(&mut t, &[zone(50, "", 2, "HAND", "SECRET")]);
    let candidates = t.secrets_vm().unwrap().candidates;
    assert!(
        candidates
            .iter()
            .find(|c| c.card_id == "FIRE")
            .unwrap()
            .possible
    );
    assert!(
        !candidates
            .iter()
            .find(|c| c.card_id == "FROST")
            .unwrap()
            .possible
    );
    feed(
        &mut t,
        &[
            zone(50, "", 2, "SECRET", "DECK"),
            zone(50, "", 2, "DECK", "HAND"),
            zone(50, "", 2, "HAND", "SECRET"),
        ],
    );
    assert!(t
        .secrets_vm()
        .unwrap()
        .candidates
        .iter()
        .all(|c| c.possible));
    // 生成器没有 RELATED tokens 时，用现有生成池识别火焰。
    feed(&mut t, &[zone(50, "", 2, "SECRET", "GRAVEYARD")]);
    let mut generated = zone(51, "", 2, "HAND", "SECRET");
    if let PowerEvent::Zone {
        creator_card_id, ..
    } = &mut generated
    {
        *creator_card_id = Some("ETC_540".into()); // Pyrotechnician
    }
    feed(&mut t, &[generated]);
    let candidates = t.secrets_vm().unwrap().candidates;
    assert!(
        candidates
            .iter()
            .find(|c| c.card_id == "FIRE")
            .unwrap()
            .possible
    );
    assert!(
        !candidates
            .iter()
            .find(|c| c.card_id == "FROST")
            .unwrap()
            .possible
    );
}

/// F1-01：随从实际付款与亡语召唤走不同证据；法术付款、重复/重连进场不冒充进度。
#[test]
fn f1_01_old_god_progress_uses_payment_and_summon_events() {
    let mut parser = PowerLogParser::new();
    let mut lines = midgame_head();
    lines.extend([
        pw("FULL_ENTITY - Creating ID=40 CardID=DR"),
        pw("    tag=CARDTYPE value=MINION"),
        pw("    tag=DEATHRATTLE value=1"),
        pw("    tag=CONTROLLER value=1"),
        pw("    tag=ZONE value=HAND"),
        pw("FULL_ENTITY - Creating ID=41 CardID=SPELL"),
        pw("    tag=CARDTYPE value=SPELL"),
        pw("    tag=CONTROLLER value=1"),
        pw("    tag=ZONE value=HAND"),
        pw("TAG_CHANGE Entity=Me#123 tag=NUM_RESOURCES_SPENT_THIS_GAME value=0"),
        pw("BLOCK_START BlockType=PLAY Entity=[entityName=DR id=40 zone=HAND zonePos=1 cardId=DR player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1"),
        pw("TAG_CHANGE Entity=Me#123 tag=418 value=2"),
        pw("TAG_CHANGE Entity=Me#123 tag=NUM_RESOURCES_SPENT_THIS_GAME value=2"),
        pw("TAG_CHANGE Entity=[entityName=DR id=40 zone=HAND zonePos=1 cardId=DR player=1] tag=ZONE value=PLAY"),
        pw("BLOCK_END"),
        pw("BLOCK_START BlockType=PLAY Entity=[entityName=SPELL id=41 zone=HAND zonePos=1 cardId=SPELL player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1"),
        pw("TAG_CHANGE Entity=Me#123 tag=NUM_RESOURCES_SPENT_THIS_GAME value=6"),
        pw("BLOCK_END"),
        pw("FULL_ENTITY - Creating ID=50 CardID="),
        pw("    tag=CARDTYPE value=INVALID"),
        pw("    tag=CONTROLLER value=2"),
        pw("    tag=ZONE value=HAND"),
        pw("BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY id=50 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=0 Target=0 SubOption=-1"),
        pw("TAG_CHANGE Entity=Opp#456 tag=NUM_RESOURCES_SPENT_THIS_GAME value=5"),
        pw("SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY id=50 zone=HAND zonePos=1 cardId= player=2] CardID=DR"),
        pw("    tag=CARDTYPE value=MINION"),
        pw("    tag=CONTROLLER value=2"),
        pw("    tag=ZONE value=PLAY"),
        pw("BLOCK_END"),
        pw("TAG_CHANGE Entity=Me#123 tag=4914 value=31"),
        pw("TAG_CHANGE Entity=Me#123 tag=BACON_OLD_GOD_HEALTH value=42"),
    ]);
    let events = parse(&mut parser, &lines);
    let deity: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::PlayerTag { tag, value, .. } if tag.starts_with("BACON_OLD_GOD_") => {
                Some((tag.as_str(), *value))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        deity,
        [("BACON_OLD_GOD_ATTACK", 31), ("BACON_OLD_GOD_HEALTH", 42)]
    );
    let mut t = tracker(vec![
        card("DR", 40, "MINION"),
        card("SPELL", 41, "SPELL"),
        card("BE_017", 17, "MINION"),
        card("BE_784", 784, "MINION"),
    ]);
    feed(&mut t, &events);
    feed(
        &mut t,
        &[
            zone(60, "BE_017", 1, "DECK", "HAND"),
            zone(61, "BE_784", 1, "DECK", "HAND"),
        ],
    );
    let vm = t.counters_vm().unwrap();
    assert_eq!(vm.my_minion_mana, Some(2), "累计花费6中只有2付给随从");
    assert_eq!(
        vm.opp_minion_mana,
        Some(5),
        "对手付款后才揭示身份，不能漏计"
    );
    assert_eq!(vm.my_deathrattle_summons, Some(1));
    assert_eq!(vm.my_minion_mana_synergy, Some(true));
    assert_eq!(vm.my_deathrattle_summons_synergy, Some(true));
    let history = hm_core::tracker::reconnect::capture_reconnect_history(&t.cs);
    t.cs.my_minion_mana = 0;
    t.cs.my_deathrattle_summons = 0;
    hm_core::tracker::reconnect::restore_reconnect_history(&mut t.cs, &history);
    let mut replay = zone(40, "DR", 1, "CREATED", "PLAY");
    if let PowerEvent::Zone {
        synthesized_snapshot,
        deathrattle,
        ..
    } = &mut replay
    {
        *synthesized_snapshot = Some(true);
        *deathrattle = Some(true);
    }
    feed(&mut t, &[replay]);
    assert_eq!(t.cs.my_minion_mana, 2);
    assert_eq!(t.cs.my_deathrattle_summons, 1);
}
