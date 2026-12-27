//! 奥秘助手与计数器回归。
//!
//! 区移动经 [`PowerLogParser`] 产生后喂 [`Tracker`]；
//! 其它事件（回合 / 揭示 / 发现 / 标签 / 元信息）仍可直接构造。牵涉解析器转发的条目
//! （CLASS / SECRET_LOCKED / COUNTER / PREPARE_REVEALED / 兆示 / 任务 TRIGGER）
//! 另走「日志行 → 解析器 → tracker」全链路。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, dealt, header};
use hm_core::test_support::{MapCardsDb, SecretPoolRule};
use hm_core::tracker::Tracker;
use serde_json::{json, Value};
use std::path::PathBuf;

const TEST_STANDARD_SETS: [&str; 2] = ["CORE", "TIME_TRAVEL"];
const TEST_ARENA_SETS: [&str; 2] = ["CORE", "REVENDRETH"];

/// 手抄的 `TinyDb`（按格式裁剪奥秘池：职业匹配、`VANILLA` 只在经典出、竞技场按
/// 系列白名单）改用共用替身 `hm_core::test_support::MapCardsDb`——`SecretPoolRule::ByClassAndFormat`
/// 就是给这份逐职业 / 逐赛制的奥秘池过滤逻辑加的三态开关。其余方法用缺省值：`is_standard_set`
/// 原逐 set 判定（只认 `TEST_STANDARD_SETS`）在 hm-core 内部没有任何调用点（唯二调用方
/// `hm-app::engine` / `hm-golden` 都在别的 crate，不在本文件的测试路径上），改用缺省的
/// 恒真不影响本文件任何断言。
fn db_of(cards: impl IntoIterator<Item = CardData>) -> MapCardsDb {
    MapCardsDb {
        class_lookup: true,
        arena_set_names: Some(TEST_ARENA_SETS.iter().map(|s| (*s).to_owned()).collect()),
        secrets_by_mechanic: SecretPoolRule::ByClassAndFormat {
            standard_sets: TEST_STANDARD_SETS.iter().map(|s| (*s).to_owned()).collect(),
            arena_sets: TEST_ARENA_SETS.iter().map(|s| (*s).to_owned()).collect(),
        },
        ..MapCardsDb::from_cards(cards)
    }
}

fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
    CardData {
        set: Some("CORE".into()),
        ..hm_core::test_support::scenario::named_card(2, id, dbf_id, card_type)
    }
}

fn secret(id: &str, dbf_id: i64, class: &str, set: &str) -> CardData {
    CardData {
        mechanics: Some(vec!["SECRET".into()]),
        card_class: Some(class.into()),
        set: Some(set.into()),
        ..card(id, dbf_id, "SPELL")
    }
}

fn hero(id: &str, dbf_id: i64, class: &str) -> CardData {
    CardData {
        card_class: Some(class.into()),
        ..card(id, dbf_id, "HERO")
    }
}

fn minion(id: &str, dbf_id: i64, races: &[&str], mechanics: &[&str]) -> CardData {
    CardData {
        races: (!races.is_empty()).then(|| races.iter().map(|r| (*r).to_owned()).collect()),
        mechanics: (!mechanics.is_empty())
            .then(|| mechanics.iter().map(|m| (*m).to_owned()).collect()),
        ..card(id, dbf_id, "MINION")
    }
}

fn spell(id: &str, dbf_id: i64, school: &str) -> CardData {
    CardData {
        spell_school: Some(school.into()),
        ..card(id, dbf_id, "SPELL")
    }
}

fn repo_rules() -> RuleSet {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .join("rules");
    let rules = RuleSet::load(&dir);
    assert!(rules.rule_data_issues().is_empty());
    rules
}

fn tracker(cards: Vec<CardData>) -> Tracker {
    let db = db_of(cards);
    Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(repo_rules()))
}

fn ev(v: Value) -> PowerEvent {
    serde_json::from_value(v).expect("测试事件应可反序列化")
}

fn turn(t: i64, current: i64) -> Value {
    json!({ "type": "turn", "turn": t, "currentPlayerId": current })
}

fn feed(t: &mut Tracker, evs: Vec<Value>) {
    let evs: Vec<PowerEvent> = evs.into_iter().map(ev).collect();
    t.feed_power_events(&evs, false, true);
}

fn feed_parsed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
}

/// 定义块最后一行是续行时补一条 STEP，让解析器封口（与金标 `lines` 同口径）。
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

/// 场景行经解析器喂给 tracker（一批）。
fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    feed_parsed(t, &scenario::lines(p, &close_def(text)));
}

/// 手里的 `eid` 打出（PLAY 块内进场）。
fn play(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n.")
}

/// 场景行版重连快照头。
const RECONNECT_SCENARIO: &str = "CREATE_GAME
GameEntity EntityID=1
:STEP=MAIN_ACTION
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
:t=PLAYER
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
:t=PLAYER
";

/// 只取重连快照里的区移动（不含 `GameStart`）。
fn snap_entities(entities: &str) -> Vec<PowerEvent> {
    let mut p = PowerLogParser::new();
    scenario::lines(
        &mut p,
        &format!("{RECONNECT_SCENARIO}{entities}@1 STEP=MAIN_ACTION"),
    )
    .into_iter()
    .filter(|e| {
        matches!(
            e,
            PowerEvent::Zone {
                synthesized_snapshot: true,
                ..
            }
        )
    })
    .collect()
}

fn begin(t: &mut Tracker, deal: &str, text: &str, opp_hero: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    feed_parsed(t, &header(&mut p));
    feed_parsed(
        t,
        &[
            PowerEvent::LocalPlayer {
                player_id: 1,
                name: Some("Me#1".into()),
            },
            PowerEvent::Hero {
                player_id: 2,
                hero_card_id: opp_hero.into(),
                card_class: None,
            },
        ],
    );
    log(t, &mut p, &(dealt(deal) + text));
    p
}

/// 解析器开一局到第 3 回合（我方回合），本地 = 1、对手 = 2；`opp_hero` 给对手英雄。
fn begun(cards: Vec<CardData>, opp_hero: &str) -> (Tracker, PowerLogParser) {
    let mut t = tracker(cards);
    let p = begin(
        &mut t,
        "",
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
        opp_hero,
    );
    (t, p)
}

/// 开局到第 3 回合（我方回合），本地 = 1、对手 = 2；`opp_hero` 给对手英雄。
/// 解析器转发用例仍走这条（随后再喂一整段含 CREATE_GAME 的日志）。
fn started(cards: Vec<CardData>, opp_hero: &str) -> Tracker {
    let mut t = tracker(cards);
    feed(
        &mut t,
        vec![
            json!({ "type": "gameStart" }),
            json!({ "type": "localPlayer", "playerId": 1, "name": "Me#1" }),
            json!({ "type": "hero", "playerId": 2, "heroCardId": opp_hero }),
            turn(3, 1),
        ],
    );
    t
}

fn candidates(t: &Tracker) -> Vec<(String, bool)> {
    t.secrets_vm()
        .expect("有在场奥秘")
        .candidates
        .into_iter()
        .map(|c| (c.card_id, c.possible))
        .collect()
}

fn possible_ids(t: &Tracker) -> Vec<String> {
    candidates(t)
        .into_iter()
        .filter(|(_, p)| *p)
        .map(|(id, _)| id)
        .collect()
}

const P: &str = "D 10:00:00.0000000 GameState.DebugPrintPower() - ";

/// 日志头：两名玩家（本地 = 1）+ GameType，已进第 5 回合我方回合。
fn log_head(game_type: &str) -> Vec<String> {
    let mut v: Vec<String> = [
        "CREATE_GAME",
        "    GameEntity EntityID=1",
        "        tag=CARDTYPE value=GAME",
        "    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]",
        "        tag=CONTROLLER value=1",
        "        tag=CARDTYPE value=PLAYER",
        "    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]",
        "        tag=CONTROLLER value=2",
        "        tag=CARDTYPE value=PLAYER",
    ]
    .iter()
    .map(|s| format!("{P}{s}"))
    .collect();
    let g = "D 10:00:00.0000000 GameState.DebugPrintGame() - ";
    v.push(format!("{g}GameType={game_type}"));
    v.push(format!("{g}FormatType=FT_WILD"));
    v.push(format!("{g}PlayerID=1, PlayerName=Me#1"));
    v.push(format!("{g}PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER"));
    for s in [
        "TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY",
        "TAG_CHANGE Entity=GameEntity tag=TURN value=5",
        "TAG_CHANGE Entity=Me#1 tag=CURRENT_PLAYER value=1",
    ] {
        v.push(format!("{P}{s}"));
    }
    v
}

fn push_lines(v: &mut Vec<String>, lines: &[&str]) {
    for s in lines {
        v.push(format!("{P}{s}"));
    }
}

fn parse(lines: &[String]) -> Vec<PowerEvent> {
    let mut parser = PowerLogParser::new();
    let mut events = Vec::new();
    for l in lines {
        parser.handle_line_into(l, &mut events);
    }
    events
}

fn entity_tags<'a>(events: &'a [PowerEvent], tag: &str) -> Vec<(&'a i64, &'a i64)> {
    events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::EntityTag {
                entity_id,
                tag: t,
                value,
                ..
            } if t == tag => Some((entity_id, value)),
            _ => None,
        })
        .collect()
}

/* ─────────────────────── 跨职业奥秘按实体 CLASS 取池 ─────────────────────── */

fn cross_class_cards() -> Vec<CardData> {
    vec![
        secret("EX1_610", 101, "HUNTER", "CORE"),
        secret("EX1_611", 102, "HUNTER", "CORE"),
        secret("EX1_287", 103, "MAGE", "CORE"),
        hero("HERO_01", 900, "WARRIOR"),
        hero("HERO_08", 901, "MAGE"),
    ]
}

/// 对手（战士）场上一个猎人奥秘（无面谜团等）：旧口径按英雄职业取池 → 候选为空。
#[test]
fn b2_03_secret_class_tag_picks_the_pool() {
    let (mut t, mut p) = begun(cross_class_cards(), "HERO_01");
    log(&mut t, &mut p, "+50\n:p=2\n:t=S\n:CLASS=HUNTER\n:z=SECRET");
    assert_eq!(possible_ids(&t), vec!["EX1_610", "EX1_611"]);
}

/// 对手（法师）两个奥秘，一个法师、一个猎人：候选取并集；只有猎人奥秘能是猎人卡。
#[test]
fn b2_03_mixed_class_secrets_union_pools() {
    let (mut t, mut p) = begun(cross_class_cards(), "HERO_08");
    log(
        &mut t,
        &mut p,
        "+50\n:p=2\n:t=S\n:CLASS=MAGE\n:z=SECRET\n+51\n:p=2\n:t=S\n:CLASS=HUNTER\n:z=SECRET",
    );
    let ids: Vec<String> = candidates(&t).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, vec!["EX1_287", "EX1_610", "EX1_611"]);
    // 没有 CLASS 的奥秘退回英雄职业（旧口径不变）
    let (mut t, mut p) = begun(cross_class_cards(), "HERO_08");
    log(&mut t, &mut p, "+50\n:p=2\n:t=S\n:z=SECRET");
    assert_eq!(possible_ids(&t), vec!["EX1_287"]);
}

/// 解析器：SECRET 区实体入区时把 CLASS 以 EntityTag（CardClass 数值码）转发，名字 / 数值写法都认。
#[test]
fn b2_03_parser_forwards_secret_class_on_entry() {
    let mut lines = log_head("GT_RANKED");
    push_lines(
        &mut lines,
        &[
            "FULL_ENTITY - Creating ID=50 CardID=",
            "    tag=ZONE value=SECRET",
            "    tag=CONTROLLER value=2",
            "    tag=CARDTYPE value=SPELL",
            "    tag=CLASS value=HUNTER",
            "    tag=SECRET value=1",
            "FULL_ENTITY - Creating ID=51 CardID=",
            "    tag=ZONE value=SECRET",
            "    tag=CONTROLLER value=2",
            "    tag=CARDTYPE value=SPELL",
            "    tag=199 value=4",
            // 手牌里的 CLASS 不转发
            "FULL_ENTITY - Creating ID=52 CardID=",
            "    tag=ZONE value=HAND",
            "    tag=CONTROLLER value=2",
            "    tag=CLASS value=ROGUE",
        ],
    );
    let events = parse(&lines);
    assert_eq!(entity_tags(&events, "CLASS"), vec![(&50, &3), (&51, &4)]);
    // CLASS 跟在该奥秘的 Zone 事件之后（tracker 收到时奥秘已登记）
    let zone_at = events
        .iter()
        .position(|e| matches!(e, PowerEvent::Zone { entity_id: 50, .. }))
        .expect("有 50 的 Zone");
    let class_at = events
        .iter()
        .position(
            |e| matches!(e, PowerEvent::EntityTag { entity_id: 50, tag, .. } if tag == "CLASS"),
        )
        .expect("有 50 的 CLASS");
    assert!(class_at > zone_at);
    let mut t = started(cross_class_cards(), "HERO_01");
    t.feed_power_events(&events, false, true);
    assert!(
        possible_ids(&t).contains(&"EX1_610".to_owned()),
        "全链路：对手战士的猎人奥秘候选里有猎人卡"
    );
}

/// 我方无面谜团：两张里我选了法师那张，对手的奥秘只能是没选的猎人那张。
#[test]
fn b2_03_my_faceless_enigma_pins_the_unchosen_secret() {
    let mut cards = cross_class_cards();
    cards.push(card("TIME_860", 119_740, "MINION"));
    let (mut t, mut p) = begun(cards, "HERO_01");
    feed(
        &mut t,
        vec![
            json!({
                "type": "discover", "choiceId": 7, "playerId": 1, "sourceCardId": "TIME_860",
                "cards": [{ "entityId": 60, "cardId": "EX1_610" }, { "entityId": 61, "cardId": "EX1_287" }]
            }),
            json!({ "type": "discoverEnd", "choiceId": 7 }),
        ],
    );
    log(
        &mut t,
        &mut p,
        "+40 TIME_860\n:p=1\n:t=M\n:z=SETASIDE\n+61 EX1_287\n:p=1\n:t=S\n:CREATOR=40\n:z=SECRET\n+62\n:p=2\n:t=S\n:CREATOR=40\n:CLASS=HUNTER\n:z=SECRET",
    );
    assert_eq!(possible_ids(&t), vec!["EX1_610"]);
}

/// 对手无面谜团：分给我的是 EX1_610，对手自己的猎人奥秘不会是它（HDT 同口径）。
#[test]
fn b2_03_opp_faceless_enigma_excludes_my_gift() {
    let (mut t, mut p) = begun(cross_class_cards(), "HERO_01");
    feed(&mut t, vec![turn(4, 2)]);
    log(
        &mut t,
        &mut p,
        "+40 TIME_860\n:p=2\n:t=M\n:z=SETASIDE\n+61 EX1_610\n:p=1\n:t=S\n:CREATOR=40\n:z=SECRET\n+62\n:p=2\n:t=S\n:CREATOR=40\n:CLASS=HUNTER\n:z=SECRET",
    );
    assert_eq!(possible_ids(&t), vec!["EX1_611"]);
}

/* ─────────────────────── SECRET_LOCKED ─────────────────────── */

#[test]
fn firestone_secret_triggers_bargain_bin_requires_resolved_weapon_and_hand_space() {
    let cases = [
        ("@3 MAXHANDSIZE=10", 9, "", true),
        ("@3 MAXHANDSIZE=10", 10, "", false),
        ("@3 28=12", 10, "", true),
        ("@3 28=12", 12, "", false),
        ("", 9, "", false),
        ("@3 MAXHANDSIZE=10", 9, "@10 COUNTER=1\n", false),
    ];
    for (cap, hand_size, response, eliminated) in cases {
        let (mut t, mut p) = begun(
            vec![
                secret("MIS_105", 1, "HUNTER", "CORE"),
                hero("HERO_05", 2, "HUNTER"),
                card("TIME_875t1", 3, "WEAPON"),
            ],
            "HERO_05",
        );
        if !cap.is_empty() {
            log(&mut t, &mut p, cap);
        }
        log(
            &mut t,
            &mut p,
            "+50\n:p=2\n:t=S\n:CLASS=HUNTER\n:z=SECRET\n+10 TIME_875t1\n:p=1\n:t=WEAPON\n:z=HAND",
        );
        for id in 100..100 + hand_size {
            log(&mut t, &mut p, &format!("+{id}\n:p=2\n:z=HAND"));
        }
        assert!(t.cs.active_secrets[&50].is_empty());
        log(&mut t, &mut p, ">PLAY 10 0\n@10 z=PLAY");
        assert!(t.cs.active_secrets[&50].is_empty(), "武器结算未结束");
        log(&mut t, &mut p, &format!("{response}."));
        assert_eq!(
            t.cs.active_secrets[&50].contains("MIS_105"),
            eliminated,
            "上限 {cap:?}，手牌 {hand_size}，响应 {response:?}",
        );
    }
}

#[test]
fn firestone_secret_triggers_require_damage_to_the_opposing_hero() {
    for (id, class, hero_id) in [
        ("EX1_132", "PALADIN", "HERO_04"),
        ("LOOT_214", "ROGUE", "HERO_03"),
    ] {
        let (mut t, mut p) = begun(
            vec![secret(id, 11, class, "CORE"), hero(hero_id, 12, class)],
            hero_id,
        );
        log(&mut t, &mut p, "+50\n:p=2\n:t=S\n:z=SECRET");
        t.on_power(&PowerEvent::Attack {
            attacker_controller: 1,
            attacker_is_hero: false,
            target_controller: 2,
            target_is_hero: true,
            target_has_divine_shield: None,
            has_redirect_target: None,
            attack_resolution: None,
            secret_action: None,
        });
        assert!(!t.cs.active_secrets[&50].contains(id));
        let damage = |controller, is_hero, amount| PowerEvent::Damage {
            entity_id: 60,
            controller,
            card_id: hero_id.into(),
            is_hero,
            amount,
            armor_absorbed: Some(amount),
            attacker_entity_id: None,
            attacker_controller: None,
            attacker_is_minion: None,
            secret_action: None,
        };
        for event in [damage(1, true, 1), damage(2, false, 1), damage(2, true, 0)] {
            t.on_power(&event);
            assert!(!t.cs.active_secrets[&50].contains(id));
        }
        t.on_power(&damage(2, true, 1));
        assert!(t.cs.active_secrets[&50].contains(id));
    }
}

#[test]
fn mana_secrets_distinguish_payment_from_end_turn() {
    let three_mana = "@2 RESOURCES=3\n";
    let spend_three = "@2 RESOURCES_USED=3\n@2 NUM_RESOURCES_SPENT_THIS_GAME=3";
    let cases = [
        (
            "normal payment",
            three_mana,
            spend_three,
            "",
            false,
            (true, true),
        ),
        (
            "temporary mana spent",
            "@2 RESOURCES=1\n@2 TEMP_RESOURCES=2\n",
            "@2 TEMP_RESOURCES=0\n@2 RESOURCES_USED=1\n@2 NUM_RESOURCES_SPENT_THIS_GAME=3",
            "",
            false,
            (true, true),
        ),
        (
            "temporary mana expires",
            "@2 RESOURCES=1\n@2 RESOURCES_USED=1\n@2 TEMP_RESOURCES=1\n",
            "@2 TEMP_RESOURCES=0",
            "",
            false,
            (false, true),
        ),
        (
            "unspent mana",
            three_mana,
            "@2 RESOURCES_USED=2\n@2 NUM_RESOURCES_SPENT_THIS_GAME=2",
            "",
            false,
            (false, false),
        ),
        (
            "unknown balance",
            "",
            spend_three,
            "",
            false,
            (false, false),
        ),
        (
            "countered card",
            three_mana,
            spend_three,
            "@10 COUNTER=1\n",
            false,
            (false, true),
        ),
        (
            "full opponent board",
            three_mana,
            spend_three,
            "",
            true,
            (true, false),
        ),
    ];
    for (name, mana, payment, response, full_board, (double_cross, hidden_meaning)) in cases {
        let (mut t, mut p) = begun(
            vec![
                hero("HERO_08", 1, "MAGE"),
                card("CS2_029", 2, "SPELL"),
                card("M1", 3, "MINION"),
            ],
            "HERO_08",
        );
        log(
            &mut t,
            &mut p,
            &format!("{mana}+50\n:p=2\n:t=S\n:z=SECRET\n+10 CS2_029\n:p=1\n:t=S\n:z=HAND"),
        );
        if full_board {
            let board = (100..107)
                .map(|id| format!("+{id} M1\n:p=2\n:t=M\n:z=PLAY\n"))
                .collect::<String>();
            log(&mut t, &mut p, &board);
        }
        log(
            &mut t,
            &mut p,
            &format!(">PLAY 10 0\n{payment}\n@10 z=PLAY"),
        );
        assert!(
            !t.cs.active_secrets[&50].contains("REV_825"),
            "{name}, open PLAY"
        );
        log(&mut t, &mut p, &format!("{response}."));
        assert_eq!(
            t.cs.active_secrets[&50].contains("REV_825"),
            double_cross,
            "{name}"
        );
        log(&mut t, &mut p, "@1 STEP=MAIN_END");
        assert!(
            !t.cs.active_secrets[&50].contains("JAM_003"),
            "{name}, before handoff"
        );
        feed(&mut t, vec![turn(4, 2)]);
        assert_eq!(
            t.cs.active_secrets[&50].contains("JAM_003"),
            hidden_meaning,
            "{name}"
        );
    }
}

#[test]
fn third_successful_play_checks_secrets_for_every_card_type() {
    for (third_type, fills_board) in [
        ("WEAPON", false),
        ("LOCATION", false),
        ("HERO", false),
        ("WEAPON", true),
    ] {
        let (mut t, mut p) = begun(
            vec![
                card("CS2_029", 1, "SPELL"),
                card("M1", 2, "MINION"),
                card("THIRD", 3, third_type),
                hero("HERO_08", 4, "MAGE"),
            ],
            "HERO_08",
        );
        log(
            &mut t,
            &mut p,
            &format!(
                "@3 MAXHANDSIZE=10\n+50\n:p=2\n:t=S\n:z=SECRET\n\
                 +10 CS2_029\n:p=1\n:t=S\n:z=HAND\n\
                 +11 CS2_029\n:p=1\n:t=S\n:z=HAND\n\
                 +12 M1\n:p=1\n:t=M\n:z=HAND\n\
                 +13 THIRD\n:p=1\n:t={third_type}\n:z=HAND"
            ),
        );
        log(
            &mut t,
            &mut p,
            ">PLAY 10 0\n@2 NUM_CARDS_PLAYED_THIS_TURN=1\n@10 z=PLAY\n@10 COUNTER=1\n@10 COUNTER=0\n.\n\
             >PLAY 11 0\n@2 269=2\n@11 z=PLAY\n.\n\
             >PLAY 12 0\n@2 NUM_CARDS_PLAYED_THIS_TURN=3\n@12 z=PLAY\n.",
        );
        for id in ["BAR_550", "GIL_577", "GIL_903", "MAW_010", "MAW_010t"] {
            assert!(
                !t.cs.active_secrets[&50].contains(id),
                "only two successful plays, {id}"
            );
        }
        log(
            &mut t,
            &mut p,
            ">PLAY 13 0\n@2 NUM_CARDS_PLAYED_THIS_TURN=4\n@13 z=PLAY",
        );
        assert!(
            !t.cs.active_secrets[&50].contains("MAW_010"),
            "the PLAY is still open"
        );
        if fills_board {
            let board = (100..107)
                .map(|id| format!("+{id} M1\n:p=2\n:t=M\n:z=PLAY\n"))
                .collect::<String>();
            log(&mut t, &mut p, &board);
        }
        log(&mut t, &mut p, ".");
        for id in ["BAR_550", "GIL_577", "GIL_903", "MAW_010", "MAW_010t"] {
            let has_room = !fills_board || !matches!(id, "BAR_550" | "GIL_577");
            assert_eq!(
                t.cs.active_secrets[&50].contains(id),
                has_room,
                "{third_type} is the third success, {id}"
            );
        }
    }
}

#[test]
fn secret_responses_are_scoped_to_their_root_action() {
    let cards = || {
        vec![
            card("M1", 1, "MINION"),
            card("CS2_029", 2, "SPELL"),
            hero("HERO_05", 3, "HUNTER"),
            secret("EX1_289", 4, "MAGE", "CORE"),
        ]
    };
    let setup = "+50\n:p=2\n:t=S\n:z=SECRET\n\
                 +60 HERO_05\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=60\n\
                 +70 M1\n:p=1\n:t=M\n:z=PLAY\n@2 RESOURCES=3\n\
                 +10 CS2_029\n:p=1\n:t=S\n:z=HAND";
    let other_secret = "+51 EX1_289\n:p=2\n:t=S\n:z=SECRET";
    let response = ">TRIGGER 51 0 SECRET\n@51 z=GRAVEYARD\n.";
    let hit = "META_DATA - Meta=DAMAGE Data=1 InfoCount=1\nInfo[0] = 60";

    for split in [false, true] {
        let (mut t, mut p) = begun(cards(), "HERO_05");
        log(&mut t, &mut p, setup);
        log(&mut t, &mut p, other_secret);
        let chunks = [
            ">PLAY 10 0\n@2 RESOURCES_USED=3\n@2 NUM_RESOURCES_SPENT_THIS_GAME=3",
            &format!(">ATTACK 70 60\n{hit}\n."),
            response,
            "@10 z=PLAY\n.",
        ];
        if split {
            for chunk in chunks {
                log(&mut t, &mut p, chunk);
                assert!(!t.cs.active_secrets[&50].contains("REV_825"));
            }
        } else {
            log(&mut t, &mut p, &chunks.join("\n"));
        }
        assert!(
            !t.cs.active_secrets[&50].contains("REV_825"),
            "same root responded, split={split}"
        );
        assert!(
            !t.cs.active_secrets[&50].contains("EX1_610"),
            "nested attack did not settle independently"
        );
        assert!(
            !t.cs.active_secrets[&50].contains("EX1_132"),
            "nested damage waits for the same root"
        );
    }

    let (mut t, mut p) = begun(cards(), "HERO_05");
    log(&mut t, &mut p, setup);
    log(&mut t, &mut p, other_secret);
    log(&mut t, &mut p, &format!(">ATTACK 70 60\n.\n{response}"));
    assert!(
        t.cs.active_secrets[&50].contains("EX1_610"),
        "a later root cannot cancel the completed attack"
    );

    let (mut t, mut p) = begun(cards(), "HERO_05");
    log(&mut t, &mut p, setup);
    log(&mut t, &mut p, &format!(">ATTACK 70 60\n{hit}"));
    assert!(
        !t.cs.active_secrets[&50].contains("EX1_610"),
        "one slot still waits for closure"
    );
    assert!(
        !t.cs.active_secrets[&50].contains("EX1_132"),
        "damage also waits for closure"
    );
    log(&mut t, &mut p, ".");
    assert!(t.cs.active_secrets[&50].contains("EX1_610"));
    assert!(t.cs.active_secrets[&50].contains("EX1_132"));
}

/// Tight-Lipped Witness 在场：奥秘不会揭示，我方打出随从也不能按「没触发」排除。
#[test]
fn b2_04_locked_secret_is_not_excluded() {
    let (mut t, mut p) = begun(vec![minion("M1", 11, &[], &[])], "HERO_01");
    log(
        &mut t,
        &mut p,
        &format!(
            "+50\n:p=2\n:t=S\n:SECRET_LOCKED=1\n:z=SECRET\n+10 M1\n:p=1\n:t=M\n:z=HAND\n{}",
            play(10)
        ),
    );
    assert!(
        t.cs.active_secrets[&50].is_empty(),
        "锁定期间不排除：{:?}",
        t.cs.active_secrets[&50]
    );
    // 解锁后照常排除
    log(
        &mut t,
        &mut p,
        &format!(
            "@50 SECRET_LOCKED=0\n+11 M1\n:p=1\n:t=M\n:z=HAND\n{}",
            play(11)
        ),
    );
    assert!(
        t.cs.active_secrets[&50].contains("EX1_609"),
        "解锁后排除狙击"
    );
}

/// 多奥秘在同一动作封口前锁定时，落账仍要查锁。
#[test]
fn b2_04_pending_elimination_skips_secret_locked_before_landing() {
    let (mut t, mut p) = begun(vec![minion("M1", 11, &[], &[])], "HERO_01");
    log(
        &mut t,
        &mut p,
        "+50\n:p=2\n:t=S\n:z=SECRET\n+51\n:p=2\n:t=S\n:z=SECRET\n\
         +10 M1\n:p=1\n:t=M\n:z=HAND\n>PLAY 10 0\n@10 z=PLAY",
    );
    log(&mut t, &mut p, "@51 SECRET_LOCKED=1\n.");
    assert!(t.cs.active_secrets[&50].contains("EX1_609"));
    assert!(t.cs.active_secrets[&51].is_empty(), "落账前已锁：不排除");
}

/// 解析器：`SECRET_LOCKED` 的名字与数值（2676）写法都转发成 `SECRET_LOCKED`。
#[test]
fn b2_04_parser_forwards_secret_locked() {
    let mut lines = log_head("GT_RANKED");
    push_lines(
        &mut lines,
        &[
            "FULL_ENTITY - Creating ID=50 CardID=",
            "    tag=ZONE value=SECRET",
            "    tag=CONTROLLER value=2",
            "    tag=2676 value=1",
            "TAG_CHANGE Entity=50 tag=2676 value=0",
            "TAG_CHANGE Entity=50 tag=SECRET_LOCKED value=1",
        ],
    );
    let events = parse(&lines);
    assert_eq!(
        entity_tags(&events, "SECRET_LOCKED"),
        vec![(&50, &1), (&50, &0), (&50, &1)],
        "入区时带锁补发一次，之后逐次转发"
    );
}

/* ─────────────────────── 赛制口径 ─────────────────────── */

fn format_cards() -> Vec<CardData> {
    vec![
        secret("CORE_S", 201, "MAGE", "CORE"),
        secret("REV_S", 202, "MAGE", "REVENDRETH"),
        secret("OLD_S", 203, "MAGE", "DALARAN"),
        secret("VAN_S", 204, "MAGE", "VANILLA"),
        hero("HERO_08", 901, "MAGE"),
    ]
}

fn meta(game_type: &str, format_type: &str) -> Value {
    json!({ "type": "gameMeta", "gameType": game_type, "formatType": format_type })
}

/// 竞技场：卡组奥秘和普通收藏池生成的奥秘使用当季系列。
#[test]
fn b2_05_arena_deck_secret_uses_arena_pool() {
    let (mut t, mut p) = begun(format_cards(), "HERO_08");
    feed(&mut t, vec![meta("GT_ARENA", "FT_STANDARD")]);
    log(&mut t, &mut p, "+50\n:p=2\n:t=S\n:z=SECRET");
    assert_eq!(possible_ids(&t), vec!["CORE_S", "REV_S"]);
    let (mut t, mut p) = begun(format_cards(), "HERO_08");
    feed(&mut t, vec![meta("GT_UNDERGROUND_ARENA", "FT_STANDARD")]);
    log(
        &mut t,
        &mut p,
        "+40 GIL_116\n:p=2\n:t=M\n:z=SETASIDE\n+50\n:p=2\n:t=S\n:CREATOR=40\n:z=SECRET",
    );
    assert_eq!(
        possible_ids(&t),
        vec!["CORE_S", "REV_S"],
        "奥术锁匠发现的奥秘只来自竞技场赛季系列"
    );
}

#[test]
fn keysmith_play_row_uses_slots_before_its_secret_enters_play() {
    use hm_contract::types::MatchSide;

    for (game_type, format, hero_id, class) in [
        ("GT_RANKED", "FT_WILD", "HERO_08", "MAGE"),
        ("GT_RANKED", "FT_STANDARD", "HERO_03", "ROGUE"),
        ("GT_UNDERGROUND_ARENA", "FT_STANDARD", "HERO_04", "PALADIN"),
    ] {
        let mut cards = format_cards();
        if hero_id != "HERO_08" {
            cards.push(hero(hero_id, 902, class));
        }
        cards.push(CardData {
            card_class: Some("MAGE".into()),
            ..card("GIL_116", 46_654, "MINION")
        });
        let mut db = db_of(cards);
        db.gen_pool = true;
        let mut t = Tracker::new(Box::new(db))
            .with_now(Box::new(|| 1_789_819_200_000))
            .with_rules(Box::new(repo_rules()));
        let mut p = begin(
            &mut t,
            "",
            "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
            hero_id,
        );
        feed(
            &mut t,
            vec![
                json!({"type": "gameMeta", "gameType": game_type, "formatType": format, "buildNumber": 258741}),
            ],
        );
        log(
            &mut t,
            &mut p,
            "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
             +100\n:p=2\n:t=M\n:z=HAND\n~100 GIL_116\n\
             +150\n:p=2\n:t=S\n:z=SECRET\n\
             +151\n:p=2\n:t=S\n:z=SECRET\n\
             +152\n:p=2\n:t=S\n:z=SECRET\n\
             +153\n:p=2\n:t=S\n:z=SECRET\n\
             @1 STEP=MAIN_ACTION",
        );
        let query = |t: &Tracker, entity_id| hm_contract::types::CardQueryContext {
            side: MatchSide::Opp,
            entity_id,
            match_started_at: t.match_started_at().expect("active match"),
        };
        let candidates = |detail: hm_core::tracker::card_details::CardRelatedContext| {
            detail
                .dynamic
                .into_iter()
                .flat_map(|pool| pool.cards)
                .map(|card| card.card_id)
                .collect::<Vec<_>>()
        };
        let before = candidates(t.card_related_context("GIL_116", Some(&query(&t, Some(100)))));
        assert!(
            !before.is_empty(),
            "{format} {class}: four slots before play"
        );

        log(
            &mut t,
            &mut p,
            ">PLAY 100 0\n@100 z=PLAY\n>POWER 100 0\n\
             +154\n:p=2\n:t=S\n:CREATOR=100\n:z=SECRET\n.\n.",
        );
        let secrets = t.secrets_vm().expect("five opposing secret slots");
        assert_eq!(secrets.count, 5);
        assert!(secrets.known.is_none_or(|cards| cards.is_empty()));
        let row = t.opponent_row_details("GIL_116", Some(&query(&t, None)));
        assert!(row.played_choice.is_none());
        assert_eq!(
            candidates(row),
            before,
            "{format} {class}: Keysmith filled the fifth slot"
        );

        log(
            &mut t,
            &mut p,
            "@100 z=HAND\n>PLAY 100 0\n@100 z=PLAY\n>POWER 100 0\n.\n.\n@154 z=GRAVEYARD",
        );
        assert_eq!(t.secrets_vm().unwrap().count, 4);
        assert!(candidates(t.opponent_row_details("GIL_116", Some(&query(&t, None)))).is_empty());
    }
}

/// 经典模式只取 VANILLA（旧口径狂野全池、且恰恰排除 VANILLA）。
#[test]
fn b2_05_classic_uses_vanilla_only() {
    let (mut t, mut p) = begun(format_cards(), "HERO_08");
    feed(&mut t, vec![meta("GT_RANKED", "FT_CLASSIC")]);
    log(&mut t, &mut p, "+50\n:p=2\n:t=S\n:z=SECRET");
    assert_eq!(possible_ids(&t), vec!["VAN_S"]);
}

/* ─────────────────────── Shenanigans 回合门 ─────────────────────── */

/// 对手回合里我方抽了两张：奥秘在其控制者回合本就不触发，不得排除 Shenanigans。
#[test]
fn b2_11_card_drawn_on_opp_turn_keeps_shenanigans() {
    let mut t = tracker(vec![minion("A", 11, &[], &[])]);
    let mut p = begin(
        &mut t,
        "10:A:1:DECK 11:A:1:DECK 12:A:1:DECK 13:A:1:DECK",
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
        "HERO_01",
    );
    feed(&mut t, vec![turn(4, 2)]);
    log(
        &mut t,
        &mut p,
        "+50\n:p=2\n:t=S\n:z=SECRET\n@10 z=HAND\n@11 z=HAND",
    );
    assert!(!t.cs.active_secrets[&50].contains("YOP_017"));
    // 对照：我方回合抽第二张照常排除
    feed(&mut t, vec![turn(5, 1)]);
    log(&mut t, &mut p, "@12 z=HAND\n@13 z=HAND");
    assert!(t.cs.active_secrets[&50].contains("YOP_017"));
}

/* ─────────────────────── 明牌入区的对手奥秘 ─────────────────────── */

#[test]
fn b2_12_opp_secret_with_visible_id_is_tracked_as_known() {
    let (mut t, mut p) = begun(cross_class_cards(), "HERO_08");
    log(
        &mut t,
        &mut p,
        "+40 TIME_860\n:p=1\n:t=M\n:z=SETASIDE\n+50 EX1_287\n:p=2\n:t=S\n:CREATOR=40\n:z=SECRET",
    );
    let vm = t.secrets_vm().expect("对手在场奥秘计数");
    assert_eq!(vm.count, 1);
    let known: Vec<String> = vm
        .known
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.card_id)
        .collect();
    assert_eq!(known, vec!["EX1_287"]);
    assert!(vm.candidates.is_empty(), "唯一的奥秘身份已知：无候选可猜");
    // 离区照常清掉
    log(&mut t, &mut p, "@50 z=GRAVEYARD");
    assert!(t.secrets_vm().is_none());
}

/* ─────────────────────── 灌注与星舰 ─────────────────────── */

/// HSJSON 形状：Bitterbloom Knight 的 mechanics 只有 BATTLECRY（IMBUE 在 referencedTags）。
#[test]
fn b2_14_imbue_synergy_lights_from_table() {
    let knight = CardData {
        mechanics: Some(vec!["BATTLECRY".into()]),
        card_class: Some("PALADIN".into()),
        ..card("EDR_852", 115_000, "MINION")
    };
    let mut t = started(vec![knight], "HERO_01");
    t.deck.add(115_000, 2);
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_imbue_synergy, Some(true));

    // 发现来的灌注牌不属于初始卡组，进手即激活，打出离手后仍保留。
    let (mut gained, mut p) = begun(vec![], "HERO_01");
    assert_eq!(gained.counters_vm().unwrap().my_imbue_synergy, Some(false));
    log(&mut gained, &mut p, "+100 EDR_852\n:p=1\n:t=M\n:z=HAND");
    assert!(gained.deck.is_empty());
    assert_eq!(gained.counters_vm().unwrap().my_imbue_synergy, Some(true));
    log(&mut gained, &mut p, &play(100));
    assert!(gained.cs.my_hand.is_empty());
    assert_eq!(gained.counters_vm().unwrap().my_imbue_synergy, Some(true));
    gained.bg.bg_mode = true;
    assert_eq!(gained.counters_vm().unwrap().my_imbue_synergy, Some(false));
}

/// 场上星舰零件（STARSHIP_PIECE）计数；已发射的星舰（STARSHIP）不是零件。
#[test]
fn b2_14_starship_pieces_count_piece_mechanic() {
    let (mut t, mut p) = begun(
        vec![
            minion("GDB_101", 301, &[], &["STARSHIP_PIECE"]),
            minion("GDB_102", 302, &[], &["STARSHIP_PIECE"]),
            minion("GDB_100t2", 303, &[], &["STARSHIP"]),
            minion("BAR_074", 304, &[], &[]),
            minion("BAR_075", 305, &[], &[]),
        ],
        "HERO_01",
    );
    t.deck.add(301, 1);
    log(
        &mut t,
        &mut p,
        "+10 GDB_101\n:p=1\n:t=M\n:z=HAND\n@10 z=PLAY\n+11 GDB_102\n:p=1\n:t=M\n:z=HAND\n@11 z=PLAY\n+12 GDB_100t2\n:p=1\n:t=M\n:z=SETASIDE\n@12 z=PLAY",
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_starship_pieces, 2);
    assert_eq!(vm.my_starship_synergy, Some(true), "卡组有零件即协同");

    // 同一入场钩子给卡戈尔计召唤数：效果召唤、复活与手打均算，重复 / 快照不重计。
    log(
        &mut t,
        &mut p,
        &format!(
            "+20 BAR_074\n:p=1\n:t=M\n:z=PLAY\n@20 z=PLAY\n@20 z=GRAVEYARD\n@20 z=PLAY\n+21 BAR_075\n:p=1\n:t=M\n:z=HAND\n{}\n+30 BAR_074\n:p=2\n:t=M\n:z=SETASIDE\n@30 z=PLAY",
            play(21)
        ),
    );
    feed_parsed(&mut t, &snap_entities("+31 BAR_074\n:p=2\n:t=M\n:z=PLAY\n"));
    let vm = t.counters_vm().unwrap();
    assert_eq!(vm.my_watch_post, 3);
    assert_eq!(vm.opp_watch_post, 1);
    assert_eq!(t.cs.played.mine.get("BAR_075"), Some(&1));
    assert!(!t.cs.played.mine.contains_key("BAR_074"));
}

/// 解析器：灌注计数的数值写法 3527（HDT 按数值读）同 IMBUES_THIS_GAME。
#[test]
fn b2_14_parser_maps_numeric_imbue_tag() {
    let mut lines = log_head("GT_RANKED");
    push_lines(&mut lines, &["TAG_CHANGE Entity=Me#1 tag=3527 value=2"]);
    let events = parse(&lines);
    assert!(events.iter().any(|e| matches!(
        e,
        PowerEvent::PlayerTag { player_id: 1, tag, value: 2 } if tag == "IMBUES_THIS_GAME"
    )));
}

/* ─────────────────────── 被反制的法术 ─────────────────────── */

/// 全链路：对手法术反制（奥秘 TRIGGER 里 COUNTER=1）我方火球 → 法术类计数都不涨。
#[test]
fn b2_15_countered_spell_does_not_count_for_spell_counters() {
    let mut lines = log_head("GT_RANKED");
    push_lines(
        &mut lines,
        &[
            "FULL_ENTITY - Creating ID=40 CardID=FB",
            "    tag=ZONE value=HAND",
            "    tag=CONTROLLER value=1",
            "    tag=CARDTYPE value=SPELL",
            "FULL_ENTITY - Creating ID=50 CardID=",
            "    tag=ZONE value=SECRET",
            "    tag=CONTROLLER value=2",
            "    tag=CARDTYPE value=SPELL",
            "    tag=SECRET value=1",
            "BLOCK_START BlockType=PLAY Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "    TAG_CHANGE Entity=40 tag=ZONE value=PLAY",
            "    BLOCK_START BlockType=TRIGGER Entity=50 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "        SHOW_ENTITY - Updating Entity=50 CardID=CORE_EX1_287",
            "            tag=ZONE value=SECRET",
            "        TAG_CHANGE Entity=40 tag=COUNTER value=1",
            "        TAG_CHANGE Entity=50 tag=ZONE value=GRAVEYARD",
            "    BLOCK_END",
            "    TAG_CHANGE Entity=40 tag=ZONE value=GRAVEYARD",
            "BLOCK_END",
        ],
    );
    let events = parse(&lines);
    assert_eq!(entity_tags(&events, "COUNTER"), vec![(&40, &1)]);
    let mut t = started(
        vec![
            spell("FB", 13, "FIRE"),
            secret("CORE_EX1_287", 14, "MAGE", "CORE"),
        ],
        "HERO_01",
    );
    t.feed_power_events(&events, false, true);
    assert_eq!(t.cs.played.mine.get("FB"), Some(&1), "打出照记");
    assert_eq!(t.cs.spells_this_turn.mine, 0, "被反制不计本回合法术");
    assert!(t.cs.history.spell_schools.mine.is_empty(), "不计学派");
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_spells_played, 0, "不计本局法术");
    assert_eq!(vm.my_spell_mana, 0, "不计法术法力");
}

/* ─────────────────────── 濒死或休眠的动作方随从 ─────────────────────── */

/// 我方 AOE 同时打死自己唯一的随从：DEATHS 在 PLAY 块之后结算，打出时它还在场上但已濒死。
/// Pressure Plate（ULD_152，要我方有随从）不该被这次施法排除。
#[test]
fn b2_17_dying_actor_minion_does_not_count() {
    let (mut t, mut p) = begun(
        vec![minion("M1", 11, &[], &[]), spell("AOE", 12, "FIRE")],
        "HERO_01",
    );
    log(
        &mut t,
        &mut p,
        &format!(
            "+50\n:p=2\n:t=S\n:z=SECRET\n+10 M1\n:p=1\n:t=M\n:z=HAND\n{}",
            play(10)
        ),
    );
    feed(&mut t, vec![turn(4, 2), turn(5, 1)]);
    log(
        &mut t,
        &mut p,
        &format!(
            "@10 HEALTH=2\n@10 DAMAGE=2\n+20 AOE\n:p=1\n:t=S\n:z=HAND\n{}",
            play(20)
        ),
    );
    assert!(
        !t.cs.active_secrets[&50].contains("ULD_152"),
        "濒死随从不算合法目标：{:?}",
        t.cs.active_secrets[&50]
    );
}

/// 休眠随从同理（Flames of Infinity 回合结束时要我方有随从）。
#[test]
fn b2_17_dormant_actor_minion_does_not_count() {
    let (mut t, mut p) = begun(vec![minion("M1", 11, &[], &[])], "HERO_01");
    log(
        &mut t,
        &mut p,
        "+50\n:p=2\n:t=S\n:z=SECRET\n+10 M1\n:p=1\n:t=M\n:DORMANT=1\n:z=PLAY\n@10 DORMANT=1",
    );
    feed(&mut t, vec![turn(4, 2)]);
    assert!(
        !t.cs.active_secrets[&50].contains("END_024"),
        "休眠随从不算：{:?}",
        t.cs.active_secrets[&50]
    );
}

/* ─────────────────────── 对手手牌已预备标志 ─────────────────────── */

#[test]
fn b2_20_prepared_marker_on_opp_hand_card() {
    let mut lines = log_head("GT_RANKED");
    push_lines(
        &mut lines,
        &[
            "FULL_ENTITY - Creating ID=80 CardID=",
            "    tag=ZONE value=HAND",
            "    tag=CONTROLLER value=2",
            "BLOCK_START BlockType=DECK_ACTION Entity=80 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "    TAG_CHANGE Entity=80 tag=PREPARE_REVEALED value=1",
            "    TAG_CHANGE Entity=80 tag=PREPARE value=0",
            "    TAG_CHANGE Entity=80 tag=PREPARE_REVEALED value=0",
            "BLOCK_END",
        ],
    );
    let events = parse(&lines);
    assert_eq!(
        entity_tags(&events, "PREPARE_REVEALED"),
        vec![(&80, &1), (&80, &0)]
    );
    let (mut t, mut p) = begun(Vec::new(), "HERO_01");
    log(
        &mut t,
        &mut p,
        "+80\n:p=2\n:z=HAND\n>DECK_ACTION 80 0\n@80 PREPARE_REVEALED=1\n@80 PREPARE=0\n@80 PREPARE_REVEALED=0\n.",
    );
    let hand = t.opp_vm().hand;
    assert_eq!(hand.len(), 1);
    assert_eq!(
        hand[0].prepared,
        Some(true),
        "PREPARE_REVEALED 1→0 后标记仍在"
    );
    // 打出后标记随牌离手
    log(&mut t, &mut p, &play(80));
    assert!(!t.cs.history.opp_prepared.contains_key(&80));
}

/* ─────────────────────── 计数器字段与协同 ─────────────────────── */

#[test]
fn b2_21_herald_counter_and_synergy() {
    let tech = minion("CATA_780", 401, &[], &["BATTLECRY"]);
    let mut t = started(vec![tech], "HERO_01");
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_herald, None);
    assert_eq!(vm.my_herald_synergy, None);
    t.deck.add(401, 2);
    feed(
        &mut t,
        vec![
            json!({ "type": "playerTag", "playerId": 1, "tag": "HERALD_COLOSSAL_AMOUNT", "value": 2 }),
            json!({ "type": "playerTag", "playerId": 1, "tag": "HERALD_COLOSSAL_AMOUNT", "value": 0 }),
            json!({ "type": "playerTag", "playerId": 2, "tag": "HERALD_COLOSSAL_AMOUNT", "value": 1 }),
        ],
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_herald, Some(2), "0 值不覆盖（HDT 同口径）");
    assert_eq!(vm.opp_herald, Some(1));
    assert_eq!(vm.my_herald_synergy, Some(true));
}

/// 解析器：`HERALD_COLOSSAL_AMOUNT`（4327）挂在任意实体上都按 CONTROLLER 归到玩家。
#[test]
fn b2_21_parser_forwards_herald_amount() {
    let mut lines = log_head("GT_RANKED");
    push_lines(
        &mut lines,
        &[
            "FULL_ENTITY - Creating ID=70 CardID=CATA_780",
            "    tag=ZONE value=PLAY",
            "    tag=CONTROLLER value=1",
            "TAG_CHANGE Entity=70 tag=4327 value=3",
        ],
    );
    let events = parse(&lines);
    assert!(events.iter().any(|e| matches!(
        e,
        PowerEvent::PlayerTag { player_id: 1, tag, value: 3 } if tag == "HERALD_COLOSSAL_AMOUNT"
    )));
}

#[test]
fn b2_21_kindred_shows_last_turn_types_and_schools() {
    let (mut t, mut p) = begun(
        vec![
            minion("BEAST1", 11, &["BEAST"], &[]),
            minion("AMAL", 12, &["ALL"], &[]),
            spell("FIRE1", 13, "FIRE"),
            minion("TLC_366", 14, &["DRAGON"], &["RUSH"]),
        ],
        "HERO_01",
    );
    t.deck.add(14, 2);
    log(
        &mut t,
        &mut p,
        &format!(
            "+10 BEAST1\n:p=1\n:t=M\n:z=HAND\n{}\n+11 FIRE1\n:p=1\n:t=S\n:z=HAND\n{}\n+12 AMAL\n:p=1\n:t=M\n:z=SETASIDE\n@12 z=PLAY",
            play(10),
            play(11)
        ),
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        vm.my_kindred_races, None,
        "本回合打出的要到下回合才算「上一回合」"
    );
    feed(&mut t, vec![turn(4, 2)]);
    log(
        &mut t,
        &mut p,
        &format!("+20 BEAST1\n:p=2\n:t=M\n:z=HAND\n{}", play(20)),
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_kindred_races, Some(vec!["BEAST".to_owned()]));
    assert_eq!(vm.my_kindred_schools, Some(vec!["FIRE".to_owned()]));
    assert_eq!(vm.my_kindred_synergy, Some(true));
    assert_eq!(vm.opp_kindred_races, None, "对手这回合的还没滚动");
    // 我方下一回合结束时滚动；这回合没打牌 → 清空
    feed(&mut t, vec![turn(5, 1), turn(6, 2)]);
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_kindred_races, None);
    assert_eq!(vm.opp_kindred_races, Some(vec!["BEAST".to_owned()]));
}

#[test]
fn b2_21_rafaam_counts_distinct_rafaams_played() {
    let (mut t, mut p) = begun(
        vec![
            minion("TIME_005", 500, &[], &["BATTLECRY"]),
            minion("TIME_005t1", 501, &[], &[]),
            minion("TIME_005t2", 502, &[], &[]),
        ],
        "HERO_01",
    );
    t.deck.add(500, 1);
    log(
        &mut t,
        &mut p,
        &format!(
            "+10 TIME_005t1\n:p=1\n:t=M\n:z=HAND\n{}\n+11 TIME_005t1\n:p=1\n:t=M\n:z=HAND\n{}\n+12 TIME_005t2\n:p=1\n:t=M\n:z=HAND\n{}",
            play(10),
            play(11),
            play(12)
        ),
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_rafaam, Some(2), "同一个拉法姆打两次只算一次");
    assert_eq!(vm.my_rafaam_synergy, Some(true));
    assert_eq!(vm.opp_rafaam, None);
}

/// 新计数器缺省不写出（391 份老金标的 `counters` 不因加字段漂移）。
#[test]
fn b2_21_new_counter_fields_are_omitted_when_empty() {
    let t = started(Vec::new(), "HERO_01");
    let vm = serde_json::to_value(t.counters_vm().expect("对局中")).expect("序列化");
    for key in [
        "myHerald",
        "oppHerald",
        "myHeraldSynergy",
        "myKindredRaces",
        "myKindredSchools",
        "myKindredSynergy",
        "myRafaam",
        "myRafaamSynergy",
    ] {
        assert!(vm.get(key).is_none(), "{key} 缺省应省略");
    }
}

/* ─────────────────────── 奥秘响应标志仅认对手奥秘 ─────────────────────── */

fn quest_log(trigger_entity: i64) -> Vec<String> {
    let mut lines = log_head("GT_RANKED");
    push_lines(
        &mut lines,
        &[
            "FULL_ENTITY - Creating ID=40 CardID=FB",
            "    tag=ZONE value=HAND",
            "    tag=CONTROLLER value=1",
            "    tag=CARDTYPE value=SPELL",
            // 我方在场任务（任务 / 支线任务都在 SECRET 区）
            "FULL_ENTITY - Creating ID=45 CardID=QUEST_X",
            "    tag=ZONE value=SECRET",
            "    tag=CONTROLLER value=1",
            "    tag=CARDTYPE value=SPELL",
            "    tag=QUEST value=1",
            // 对手一个未知奥秘
            "FULL_ENTITY - Creating ID=50 CardID=",
            "    tag=ZONE value=SECRET",
            "    tag=CONTROLLER value=2",
            "    tag=CARDTYPE value=SPELL",
            "BLOCK_START BlockType=PLAY Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "    TAG_CHANGE Entity=40 tag=ZONE value=PLAY",
        ],
    );
    let trigger = format!(
        "    BLOCK_START BlockType=TRIGGER Entity={trigger_entity} EffectCardId= EffectIndex=0 Target=0 SubOption=-1"
    );
    push_lines(
        &mut lines,
        &[trigger.as_str(), "    BLOCK_END", "BLOCK_END"],
    );
    lines
}

fn play_flag(events: &[PowerEvent]) -> bool {
    events
        .iter()
        .find_map(|e| match e {
            PowerEvent::Zone {
                entity_id: 40,
                to,
                secret_triggered_in_play,
                ..
            } if to == "PLAY" => Some(*secret_triggered_in_play),
            _ => None,
        })
        .expect("有 40 进 PLAY 的 Zone 事件")
}

/// 我方任务在我方施法的 PLAY 块里推进：不是「奥秘响应了这次打出」，对手奥秘照常按施法排除。
#[test]
fn a1_05_own_quest_trigger_does_not_mark_the_play() {
    let events = parse(&quest_log(45));
    assert!(!play_flag(&events));
    let mut t = started(vec![spell("FB", 13, "FIRE")], "HERO_01");
    t.feed_power_events(&events, false, true);
    assert!(
        t.cs.active_secrets[&50].contains("BT_709"),
        "施放法术类奥秘照常排除：{:?}",
        t.cs.active_secrets[&50]
    );
}

/// 对照：对手奥秘在我方 PLAY 块里 TRIGGER，照旧打标记。
#[test]
fn a1_05_opponent_secret_trigger_still_marks_the_play() {
    let events = parse(&quest_log(50));
    assert!(play_flag(&events));
}

/* ─────────────────────── 黑暗帝国的统治 ─────────────────────── */

/// 喂一段 TAG_CHANGE（每个标签 value=1），取出 `pick` 选中的 `PlayerTag` / `EntityTag`（实体 70 = 场上的 BE_013）。
fn f1_01_tags(entity: &str, tags: &[&str], pick: fn(&str) -> bool) -> Vec<(i64, String, i64)> {
    let mut lines = log_head("GT_RANKED");
    let mut owned: Vec<String> = vec![
        "FULL_ENTITY - Creating ID=70 CardID=BE_013".to_owned(),
        "    tag=ZONE value=PLAY".to_owned(),
        "    tag=CONTROLLER value=1".to_owned(),
        "    tag=CARDTYPE value=MINION".to_owned(),
    ];
    owned.extend(
        tags.iter()
            .map(|t| format!("TAG_CHANGE Entity={entity} tag={t} value=1")),
    );
    let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
    push_lines(&mut lines, &refs);
    parse(&lines)
        .into_iter()
        .filter_map(|e| match e {
            PowerEvent::PlayerTag {
                player_id,
                tag,
                value,
            } if pick(&tag) => Some((player_id, tag, value)),
            PowerEvent::EntityTag {
                entity_id,
                tag,
                value,
                ..
            } if pick(&tag) => Some((entity_id, tag, value)),
            _ => None,
        })
        .collect()
}

/// 解析器：克苏恩四技能标签名字 / 数值两种写法转发成同一组 `PlayerTag`；挂在克苏恩实体上按 CONTROLLER 归玩家。
#[test]
fn f1_01_parser_cthun_ability_tags_name_and_number() {
    let pick: fn(&str) -> bool = |t| t.starts_with("CTHUN_ABILITY");
    let named = f1_01_tags(
        "Me#1",
        &[
            "CTHUN_ABILITY1_USED",
            "CTHUN_ABILITY2_USED",
            "CTHUN_ABILITY3_USED",
            "CTHUN_ABILITY4_USED",
        ],
        pick,
    );
    assert_eq!(named.len(), 4, "{named:?}");
    assert!(
        named.iter().all(|(pid, _, v)| *pid == 1 && *v == 1),
        "{named:?}"
    );
    assert_eq!(
        named,
        f1_01_tags("Me#1", &["4527", "4760", "4769", "4770"], pick)
    );
    assert_eq!(
        named,
        f1_01_tags("70", &["4527", "4760", "4769", "4770"], pick),
        "挂在克苏恩实体上"
    );
}

/// 解析器：泰坦旧名、37.0 新名 `ACTIVATABLE_MINION_ABILITY_USED_n`、数值 3140–3142 / 4790 统一成同一组 `EntityTag`。
#[test]
fn f1_01_parser_old_god_ability_tags_name_and_number() {
    let pick: fn(&str) -> bool = |t| t.contains("ABILITY_USED_");
    let old = f1_01_tags(
        "70",
        &[
            "TITAN_ABILITY_USED_1",
            "TITAN_ABILITY_USED_2",
            "TITAN_ABILITY_USED_3",
            "ACTIVATABLE_MINION_ABILITY_USED_4",
        ],
        pick,
    );
    assert_eq!(old.len(), 4, "{old:?}");
    let new = f1_01_tags(
        "70",
        &[
            "ACTIVATABLE_MINION_ABILITY_USED_1",
            "ACTIVATABLE_MINION_ABILITY_USED_2",
            "ACTIVATABLE_MINION_ABILITY_USED_3",
            "ACTIVATABLE_MINION_ABILITY_USED_4",
        ],
        pick,
    );
    assert_eq!(old, new);
    assert_eq!(
        old,
        f1_01_tags("70", &["3140", "3141", "3142", "4790"], pick)
    );
}

/// 解析器：拼装四标签名字 / 数值写法事件一致；数值写法记「按数字收到」与「拼装随从」诊断（每局每标签一次）。
#[test]
fn f1_01_parser_assemble_tags_and_diag_notes() {
    let pick: fn(&str) -> bool = |t| t.starts_with("CRAFTABLE_") || t.starts_with("ASSEMBLE");
    let named = f1_01_tags(
        "70",
        &[
            "CRAFTABLE_FIRST_HALF_DBID",
            "CRAFTABLE_SECOND_HALF_DBID",
            "ASSEMBLE_TARGET",
            "ASSEMBLED_MINION",
        ],
        pick,
    );
    assert_eq!(named.len(), 4, "{named:?}");
    assert_eq!(
        named,
        f1_01_tags("70", &["4572", "4573", "4694", "4957"], pick)
    );

    let mut lines = log_head("GT_RANKED");
    push_lines(
        &mut lines,
        &[
            "FULL_ENTITY - Creating ID=70 CardID=BE_013",
            "    tag=ZONE value=HAND",
            "    tag=CONTROLLER value=1",
            "    tag=4572 value=132339",
            "    tag=4573 value=128215",
            "TAG_CHANGE Entity=70 tag=4573 value=128215",
        ],
    );
    let mut parser = PowerLogParser::new();
    let mut events = Vec::new();
    for l in &lines {
        parser.handle_line_into(l, &mut events);
    }
    let notes = parser.take_diag_notes();
    assert!(
        notes
            .iter()
            .any(|n| n.contains("拼装随从：实体 70 卡号 BE_013 前半 dbf 132339 后半 dbf 128215")),
        "{notes:?}"
    );
    let numeric = notes.iter().filter(|n| n.contains("tag=4573")).count();
    assert_eq!(numeric, 1, "每局每标签一次：{notes:?}");

    // 37.2 常规命名标签（含选择哨兵 1 与常规成品）不应刷出「拼装随从」WARN 诊断
    let mut named_lines = log_head("GT_RANKED");
    push_lines(
        &mut named_lines,
        &[
            "FULL_ENTITY - Creating ID=71 CardID=BE_013",
            "    tag=ZONE value=SETASIDE",
            "    tag=CONTROLLER value=2",
            "    tag=CRAFTABLE_SECOND_HALF_DBID value=1",
            "TAG_CHANGE Entity=71 tag=CRAFTABLE_SECOND_HALF_DBID value=126892",
            "TAG_CHANGE Entity=71 tag=ASSEMBLED_MINION value=1",
        ],
    );
    let mut named_parser = PowerLogParser::new();
    let mut named_events = Vec::new();
    for l in &named_lines {
        named_parser.handle_line_into(l, &mut named_events);
    }
    let named_notes = named_parser.take_diag_notes();
    assert!(
        !named_notes.iter().any(|n| n.contains("拼装随从")),
        "命名态 37.2 拼装标签不应产生误报诊断：{named_notes:?}"
    );
}

/// 解析器：构筑双人模式（名字或数值 14 / 15）记「未支持的模式」，GameType 统一成名字。
#[test]
fn f1_01_parser_constructed_duos_noted() {
    for raw in ["GT_HEARTHSTONE_DUOS_TEAMS", "15"] {
        let lines = log_head(raw);
        let mut parser = PowerLogParser::new();
        let mut events = Vec::new();
        for l in &lines {
            parser.handle_line_into(l, &mut events);
        }
        let notes = parser.take_diag_notes();
        assert!(
            notes
                .iter()
                .any(|n| n.starts_with("未支持的模式：GameType=")),
            "{raw}: {notes:?}"
        );
        assert!(
            events.iter().any(|e| matches!(
                e,
                PowerEvent::GameMeta { game_type: Some(gt), .. } if gt == "GT_HEARTHSTONE_DUOS_TEAMS"
            )),
            "{raw}"
        );
    }
}

/// Tracker：克苏恩技能计数按种类去重（0 值不清位），激活牌 = BE_013 等 7 张。
#[test]
fn f1_01_cthun_abilities_counter_and_synergy() {
    let mut t = started(vec![minion("BE_013", 132339, &[], &[])], "HERO_01");
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_cthun_abilities, None);
    assert_eq!(vm.my_cthun_abilities_synergy, None);
    t.deck.add(132339, 1);
    let tag = |pid: i64, n: i64, value: i64| json!({ "type": "playerTag", "playerId": pid, "tag": format!("CTHUN_ABILITY{n}_USED"), "value": value });
    feed(
        &mut t,
        vec![tag(1, 1, 1), tag(1, 3, 2), tag(1, 3, 0), tag(2, 2, 1)],
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_cthun_abilities, Some(2), "同种重复不重计、0 值不清位");
    assert_eq!(vm.opp_cthun_abilities, Some(1));
    assert_eq!(vm.my_cthun_abilities_synergy, Some(true));
    feed(&mut t, vec![tag(1, 2, 1), tag(1, 4, 1)]);
    assert_eq!(t.counters_vm().expect("对局中").my_cthun_abilities, Some(4));
}

#[test]
fn r7_03_magnetized_play_skips_minion_played_secrets() {
    let cards = vec![
        secret("EX1_294", 201, "MAGE", "CORE"), // Mirror Entity (MINION_PLAYED)
        secret("EX1_287", 202, "MAGE", "CORE"), // Counterspell (SPELL_PLAYED)
        minion("BOT_312", 501, &["MECH"], &["MAGNETIC"]),
        hero("HERO_08", 901, "MAGE"),
    ];
    let mut t = tracker(cards);
    let mut p = begin(
        &mut t,
        "10:BOT_312:1:HAND",
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
        "HERO_08",
    );
    log(&mut t, &mut p, "+50\n:p=2\n:t=S\n:z=SECRET");
    // 磁力合体打出：附魔带 CREATOR=10 与 tag=849=1（MAGNETIC），随从不进战场或带磁力合体
    log(
        &mut t,
        &mut p,
        ">PLAY 10 0\n+99\n:p=1\n:t=E\n:CREATOR=10\n:849=1\n:z=PLAY\n@10 z=SETASIDE\n.",
    );
    assert!(
        !t.cs.active_secrets[&50].contains("EX1_294"),
        "磁力合体不应触发 MINION_PLAYED 排除镜像实体"
    );
}

#[test]
fn r7_03_multi_secret_fixed_point_uniqueness_and_focused_meta() {
    let cards = vec![
        secret("EX1_294", 201, "MAGE", "CORE"), // MINION_PLAYED
        secret("EX1_287", 202, "MAGE", "CORE"), // SPELL_PLAYED
        secret("EX1_289", 203, "MAGE", "CORE"), // ATTACK_HERO
        minion("CS2_182", 501, &[], &[]),
        hero("HERO_08", 901, "MAGE"),
    ];
    let (mut t, mut p) = begun(cards, "HERO_08");
    // 槽位 50 先挂出，被排除掉 EX1_294 和 EX1_289，只剩唯一候选 EX1_287
    log(&mut t, &mut p, "+50\n:p=2\n:t=S\n:z=SECRET");
    t.cs.active_secrets
        .get_mut(&50)
        .unwrap()
        .insert("EX1_294".to_owned());
    t.cs.active_secrets
        .get_mut(&50)
        .unwrap()
        .insert("EX1_289".to_owned());
    // 槽位 51 后挂出，原本包含全部 3 张，经不动点传播应排除已被槽位 50 锁定的 EX1_287
    log(&mut t, &mut p, "+51\n:p=2\n:t=S\n:z=SECRET");

    let meta_all = t.secret_cand_meta_focused(None);
    let cs_meta = meta_all
        .iter()
        .find(|m| m.card_id == "EX1_287")
        .expect("EX1_287 meta");
    assert_eq!(cs_meta.narrowest_pool, 1, "槽位 50 唯一锁定 EX1_287");
    assert_eq!(
        cs_meta.slot_hits, 1,
        "不动点传播已从槽位 51 划掉 EX1_287，不应再命中 2 个槽位"
    );
    let mirror_meta = meta_all
        .iter()
        .find(|m| m.card_id == "EX1_294")
        .expect("EX1_294 meta");
    assert_eq!(mirror_meta.narrowest_pool, 2, "槽位 51 收缩为 2 选 1");
    assert_eq!(mirror_meta.slot_hits, 1);

    // 单球聚焦到槽位 51：EX1_287 已排除，且单球 meta 不带多余槽位计数
    let (focused_vm, slot_info) = t.secrets_vm_focused(Some(51));
    assert_eq!(slot_info, Some((2, 2)));
    let vm = focused_vm.expect("focused vm");
    let cs_cand = vm
        .candidates
        .iter()
        .find(|c| c.card_id == "EX1_287")
        .expect("EX1_287 in focused");
    assert!(
        !cs_cand.possible,
        "聚焦槽位 51 时被槽位 50 锁定的 EX1_287 应已排除"
    );
    let focused_meta = t.secret_cand_meta_focused(Some(51));
    let f_cs = focused_meta
        .iter()
        .find(|m| m.card_id == "EX1_287")
        .expect("focused EX1_287 meta");
    assert_eq!(f_cs.slot_hits, 0);
    assert_eq!(f_cs.narrowest_pool, 999);
}

#[test]
fn r7_03_open_the_cages_and_plagiarize_and_arena_unclassified_pool() {
    // 1. 竞技场未归类来源奥秘同样走当季竞技场池
    let (mut t, mut p) = begun(format_cards(), "HERO_08");
    feed(&mut t, vec![meta("GT_ARENA", "FT_STANDARD")]);
    log(
        &mut t,
        &mut p,
        "+40 UNCLASSIFIED_CREATOR\n:p=2\n:t=M\n:z=SETASIDE\n+50\n:p=2\n:t=S\n:CREATOR=40\n:z=SECRET",
    );
    assert_eq!(
        possible_ids(&t),
        vec!["CORE_S", "REV_S"],
        "竞技场未归类来源奥秘应使用竞技场池而非狂野池"
    );

    // 2. Open the Cages (DMF_123): minionsAtLeast 2（3 个随从仍排除），休眠随从不计入活跃随从数
    use hm_core::rules::secrets::SecretTrigger;
    let rules = repo_rules();
    let ctx_three = hm_core::rules::secrets::SecretTriggerCtx {
        owner_minions_in_play: Some(3),
        owner_board_occupancy: Some(3),
        owner_has_unknown_in_play: Some(false),
        ..Default::default()
    };
    let elim_three = rules.secrets_eliminated_by(SecretTrigger::OwnerTurnStart, Some(&ctx_three));
    assert!(
        elim_three.iter().any(|id| id == "DMF_123"),
        "3 个非休眠随从且未满场应满足 Open the Cages 条件"
    );
    assert!(elim_three.iter().any(|id| id == "AV_113t8"));

    // 3. Plagiarize (SCH_706): 对手满手（10 张）时不排除，9 张时排除
    let ctx_full = hm_core::rules::secrets::SecretTriggerCtx {
        actor_cards_played_this_turn: Some(1),
        owner_hand_size: Some(10),
        ..Default::default()
    };
    let elim_full = rules.secrets_eliminated_by(SecretTrigger::EndMyTurn, Some(&ctx_full));
    assert!(
        !elim_full.iter().any(|id| id == "SCH_706"),
        "对手满手 10 张时抄袭不触发、不得自动排除"
    );
    let ctx_nine = hm_core::rules::secrets::SecretTriggerCtx {
        actor_cards_played_this_turn: Some(1),
        owner_hand_size: Some(9),
        ..Default::default()
    };
    let elim_nine = rules.secrets_eliminated_by(SecretTrigger::EndMyTurn, Some(&ctx_nine));
    assert!(elim_nine.iter().any(|id| id == "SCH_706"));
}

#[test]
fn r7_05_effective_board_atk_and_counter_logic_fixes() {
    use hm_contract::counters::{CounterSideModes, CounterVis, SpecialCounterId as C};
    use hm_contract::ipc::CounterSide;
    use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings};

    // 1. 有效场攻：风怒 ×2、超级风怒 ×4，排除冻结 / 休眠 / 无法攻击 / 未发射星舰 / 当回合无冲锋随从，计入英雄攻击
    let mut wind = minion("M_WIND", 601, &[], &["WINDFURY"]);
    wind.cost = 2;
    let mut mega = minion("M_MEGA", 602, &[], &[]);
    mega.cost = 4;
    let mut chg = minion("M_CHG", 603, &[], &["CHARGE"]);
    chg.cost = 3;
    let mut norm = minion("M_NORM", 604, &[], &[]);
    norm.cost = 2;
    let mut frz = minion("M_FRZ", 605, &[], &[]);
    frz.cost = 2;
    let mut yso = minion("EDR_465", 606, &["DRAGON"], &["DEATHRATTLE"]);
    yso.cost = 7;
    let mut kael = minion("BT_255", 607, &[], &[]);
    kael.cost = 7;
    let mut bonelord = minion("RLK_591", 608, &[], &["DEATHRATTLE"]);
    bonelord.cost = 6;
    let mut warp = CardData {
        id: "SC_751e".into(),
        dbf_id: 609,
        name: "Warp Conduit".into(),
        card_type: Some("ENCHANTMENT".into()),
        ..Default::default()
    };
    warp.cost = 0;
    let mut ceaseless = minion("GDB_142", 610, &[], &[]);
    ceaseless.cost = 125; // 验证从卡库读取印刷费而非写死 100
    let mut sp_piece = minion("GDB_100", 611, &[], &["STARSHIP_PIECE"]);
    sp_piece.cost = 2;
    let mut sp_pad = minion("GDB_905", 612, &[], &["STARSHIP"]);
    sp_pad.cost = 5;
    let cards = vec![
        hero("HERO_08", 901, "MAGE"),
        hero("HERO_07", 902, "WARLOCK"),
        wind,
        mega,
        chg,
        norm,
        frz,
        yso,
        kael,
        bonelord,
        warp,
        ceaseless,
        sp_piece,
        sp_pad,
    ];
    let mut t = tracker(cards);
    let mut p = begin(
        &mut t,
        "",
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
        "HERO_07",
    );
    log(
        &mut t,
        &mut p,
        "+10 HERO_08\n:p=1\n:t=H\n:z=PLAY\n\
         +20 M_WIND\n:p=1\n:t=M\n:z=PLAY\n\
         +21 M_MEGA\n:p=1\n:t=M\n:z=PLAY\n\
         +22 M_FRZ\n:p=1\n:t=M\n:z=PLAY\n\
         @1 TURN=4\n@3 CURRENT_PLAYER=1\n\
         @1 TURN=5\n@2 CURRENT_PLAYER=1\n\
         @20 ATK=3\n@21 ATK=2\n@21 MEGA_WINDFURY=1\n@22 ATK=5\n@22 FROZEN=1\n\
         +23 M_NORM\n:p=1\n:t=M\n:z=PLAY\n@23 ATK=4\n\
         +24 M_CHG\n:p=1\n:t=M\n:z=PLAY\n@24 ATK=3\n\
         @10 ATK=2",
    );
    let vm = t.counters_vm().expect("counters");
    // M_WIND(3*2=6) + M_MEGA(2*4=8) + M_CHG(3, 有冲锋) + Hero(2) = 19；M_FRZ(冻结) 与 M_NORM(当回合入场无冲锋) 均排除
    assert_eq!(
        vm.my_board_atk, 19,
        "有效场攻应计入风怒/超级风怒/冲锋/英雄并排除冻结与召唤失调"
    );

    // 2. Protoss SC_751e 在场期间 -3，离场清除
    log(&mut t, &mut p, "+70 SC_751e\n:p=1\n:t=ENCHANTMENT\n:z=PLAY");
    assert_eq!(t.counters_vm().unwrap().my_protoss, Some(3));
    log(&mut t, &mut p, "@70 z=GRAVEYARD");
    assert_eq!(t.counters_vm().unwrap().my_protoss, None);

    // 3. Ysondre 统计双方阵亡总和
    log(
        &mut t,
        &mut p,
        "+80 EDR_465\n:p=1\n:t=M\n:z=PLAY\n@80 z=GRAVEYARD\n\
         +81 EDR_465\n:p=2\n:t=M\n:z=PLAY\n@81 z=GRAVEYARD",
    );
    let vm = t.counters_vm().unwrap();
    assert_eq!(vm.my_ysondre, Some(2));
    assert_eq!(vm.opp_ysondre, Some(2));

    // 4. StarshipPieces 包含挂入未发射发射台的零件
    log(
        &mut t,
        &mut p,
        "+85 GDB_905\n:p=1\n:t=M\n:z=PLAY\n@85 LAUNCHPAD=1\n\
         +86 GDB_100\n:p=1\n:t=M\n:z=SETASIDE\n@86 PARENT_CARD=85",
    );
    assert_eq!(t.counters_vm().unwrap().my_starship_pieces, 1);

    // 5. Ceaseless 统计牌库被摧毁的牌 + 从卡库读基础费 125
    let before = t.counters_vm().unwrap().ceaseless;
    log(
        &mut t,
        &mut p,
        "+88 M_NORM\n:p=2\n:t=M\n:z=DECK\n@88 z=GRAVEYARD",
    );
    let after = t.counters_vm().unwrap().ceaseless;
    assert_eq!(after, before + 1, "牌库烧毁应计入无界空宇减费");
    let extra = t.extra_counters();
    let mut settings = BadgeSettings {
        show_counters: true,
        ..Default::default()
    };
    settings.counter_modes.insert(
        C::Ceaseless,
        CounterSideModes {
            mine: CounterVis::Always,
            opp: CounterVis::Never,
        },
    );
    settings.counter_modes.insert(
        C::KaelthasSpellCycle,
        CounterSideModes {
            mine: CounterVis::Always,
            opp: CounterVis::Never,
        },
    );
    let cvm = t.counters_vm().unwrap();
    let badges = counter_badges(&BadgeInput {
        counters: Some(&cvm),
        settings: &settings,
        in_game: true,
        game_type: Some("GT_RANKED"),
        my_class: Some("MAGE"),
        opp_class: Some("WARLOCK"),
        my_deck_left: Some(20),
        opp_deck_left: 20,
        my_spell_results_lost: false,
        opp_spell_results_lost: false,
        history_gap: None,
        turn: 5,
        unknown: &[],
        unreachable: &[],
        my_starship_pool: false,
        opp_starship_pool: false,
        extra: Some(&extra),
    });
    let cease_badge = badges
        .iter()
        .find(|b| b.id == C::Ceaseless && b.side == CounterSide::Mine)
        .expect("ceaseless badge");
    let want_cost = 125_i64.saturating_sub(after).max(0);
    assert_eq!(
        cease_badge.text.raw.as_deref(),
        Some(format!("{want_cost} ({after})").as_str())
    );

    // 6. BonelordFrostwhisper 超过 3 个己方回合（6 半回合）后自动隐藏
    log(
        &mut t,
        &mut p,
        "+89 RLK_591\n:p=1\n:t=M\n:z=PLAY\n@89 z=GRAVEYARD",
    );
    assert_eq!(
        t.extra_counters().slots[&C::BonelordFrostwhisper]
            .mine
            .value,
        Some(3)
    );
    t.cs.game.turn = 11; // 11 - 5 = 6 >= 6 -> 自动隐藏
    assert_eq!(
        t.extra_counters().slots[&C::BonelordFrostwhisper]
            .mine
            .value,
        None
    );

    // 7. KaelthasSpellCycle 仅在场时自动显示（在手牌不拉起），且 3 次施法展示 3/3 而非 0/3
    t.cs.my_hand.insert(91, "BT_255".to_owned());
    assert!(
        !t.extra_counters().slots[&C::KaelthasSpellCycle]
            .mine
            .synergy,
        "凯尔萨斯仅在手牌时不得自动显示"
    );
    t.cs.spells_this_turn.mine = 3;
    let extra2 = t.extra_counters();
    let cvm2 = t.counters_vm().unwrap();
    let badges2 = counter_badges(&BadgeInput {
        counters: Some(&cvm2),
        settings: &settings,
        in_game: true,
        game_type: Some("GT_RANKED"),
        my_class: Some("MAGE"),
        opp_class: Some("WARLOCK"),
        my_deck_left: Some(20),
        opp_deck_left: 20,
        my_spell_results_lost: false,
        opp_spell_results_lost: false,
        history_gap: None,
        turn: 5,
        unknown: &[],
        unreachable: &[],
        my_starship_pool: false,
        opp_starship_pool: false,
        extra: Some(&extra2),
    });
    let kael_b = badges2
        .iter()
        .find(|b| b.id == C::KaelthasSpellCycle && b.side == CounterSide::Mine)
        .expect("kael badge");
    assert_eq!(kael_b.text.raw.as_deref(), Some("3/3"));
}

/// R8-00：有效场攻扣除随从当回合已攻击次数（含风怒减半与额外攻击）、排除 `CANNOT_ATTACK_HEROES` 随从/武器/英雄、
/// `Ceaseless` 预览与徽章共用 `ceaseless_extra_destroyed`、对手圣骑士 ≥2 神圣法术自动显露 `C::Holy`。
#[test]
fn r8_00_board_atk_attacks_cannot_attack_heroes_ceaseless_and_holy_opp() {
    use hm_contract::counters::SpecialCounterId as C;
    use hm_contract::ipc::CounterSide;
    use hm_contract::types::{CardQueryContext, MatchSide};
    use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings};

    let mut wind = card("M_WIND", 9901, "MINION");
    wind.mechanics = Some(vec!["WINDFURY".to_owned()]);
    let big = card("M_BIG", 9902, "MINION");
    let icehowl = card("M_NOFACE", 9903, "MINION");
    let weapon = card("W_NOFACE", 9904, "WEAPON");
    let mut ceaseless = card("GDB_142", 9905, "MINION");
    ceaseless.cost = 125;
    let mut holy = card("S_HOLY", 9906, "SPELL");
    holy.spell_school = Some("HOLY".to_owned());

    let mut t = tracker(vec![wind, big, icehowl, weapon, ceaseless, holy]);
    let mut p = begin(
        &mut t,
        "",
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
        "HERO_04",
    );
    log(
        &mut t,
        &mut p,
        "+10 HERO_08\n:p=1\n:t=H\n:z=PLAY\n\
         +20 M_BIG\n:p=1\n:t=M\n:z=PLAY\n\
         +21 M_WIND\n:p=1\n:t=M\n:z=PLAY\n\
         +22 M_NOFACE\n:p=1\n:t=M\n:z=PLAY\n\
         @1 TURN=4\n@3 CURRENT_PLAYER=1\n\
         @1 TURN=5\n@2 CURRENT_PLAYER=1\n\
         @20 ATK=8\n@21 ATK=5\n@22 ATK=10\n@22 413=1",
    );
    // M_BIG(8) + M_WIND(5*2=10) = 18；M_NOFACE 带 CANNOT_ATTACK_HEROES(413=1) 排除
    assert_eq!(t.counters_vm().unwrap().my_board_atk, 18);

    // 随从 M_BIG 攻击 1 次（NUM_ATTACKS_THIS_TURN / 297 = 1）→ 归 0；M_WIND 攻击 1 次 → 剩 5
    log(&mut t, &mut p, "@20 297=1\n@21 NUM_ATTACKS_THIS_TURN=1");
    assert_eq!(t.counters_vm().unwrap().my_board_atk, 5);

    // M_WIND 获得额外攻击次数（EXTRA_ATTACKS_THIS_TURN / 444 = 1）→ 5 * (2 - 1 + 1) = 10
    log(&mut t, &mut p, "@21 444=1");
    assert_eq!(t.counters_vm().unwrap().my_board_atk, 10);

    // 武器带 CANNOT_ATTACK_HEROES 时英雄攻击力不计入场攻；英雄自身带 CANNOT_ATTACK_HEROES 同理
    log(
        &mut t,
        &mut p,
        "@10 ATK=3\n+25 W_NOFACE\n:p=1\n:t=WEAPON\n:z=PLAY\n:413=1",
    );
    assert_eq!(
        t.counters_vm().unwrap().my_board_atk,
        10,
        "不能打脸的武器在场时英雄攻击力不得计入场攻"
    );
    log(&mut t, &mut p, "@25 z=GRAVEYARD");
    assert_eq!(
        t.counters_vm().unwrap().my_board_atk,
        13,
        "武器摧毁后英雄 3 攻恢复计入场攻"
    );
    log(&mut t, &mut p, "@10 413=1");
    assert_eq!(t.counters_vm().unwrap().my_board_atk, 10);

    // 回合切换后清空当回合已攻击次数
    log(
        &mut t,
        &mut p,
        "@10 413=0\n@1 TURN=6\n@3 CURRENT_PLAYER=1\n@1 TURN=7\n@2 CURRENT_PLAYER=1",
    );
    assert_eq!(
        t.counters_vm().unwrap().my_board_atk,
        21,
        "新回合重置 M_BIG(8) + M_WIND(10) + Hero(3)"
    );

    // Ceaseless 悬停预览必须包含 ceaseless_extra_destroyed（刚刚摧毁的武器 W_NOFACE + 牌库烧毁）
    log(
        &mut t,
        &mut p,
        "+88 M_BIG\n:p=2\n:t=M\n:z=DECK\n@88 z=GRAVEYARD",
    );
    let ceaseless_val = t.counters_vm().unwrap().ceaseless;
    let started_at = t
        .game_vm()
        .match_started_at
        .expect("game_vm match_started_at");
    let preview = t
        .counter_preview(
            C::Ceaseless,
            &CardQueryContext {
                side: MatchSide::Me,
                entity_id: None,
                match_started_at: started_at,
            },
        )
        .expect("ceaseless preview");
    let preview_cost = preview
        .dynamic
        .as_ref()
        .into_iter()
        .flat_map(|d| &d.cards)
        .chain(&preview.related)
        .chain(preview.related_groups.iter().flat_map(|g| &g.cards))
        .find(|c| c.card_id == "GDB_142")
        .map(|c| c.cost)
        .expect("GDB_142 in preview");
    assert_eq!(
        preview_cost,
        125_i64.saturating_sub(ceaseless_val).max(0),
        "Ceaseless 预览费用须与徽章计数（含爆牌/武器摧毁）完全一致"
    );

    // 对手圣骑士施放 2 张神圣法术，无 MIS_918 协同时自动显露 C::Holy
    let mut holy_lines = Vec::new();
    push_lines(
        &mut holy_lines,
        &[
            "FULL_ENTITY - Creating ID=90 CardID=S_HOLY",
            "    tag=ZONE value=HAND",
            "    tag=CONTROLLER value=2",
            "    tag=CARDTYPE value=SPELL",
            "BLOCK_START BlockType=PLAY Entity=90 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "    TAG_CHANGE Entity=90 tag=ZONE value=PLAY",
            "    TAG_CHANGE Entity=90 tag=ZONE value=GRAVEYARD",
            "BLOCK_END",
            "FULL_ENTITY - Creating ID=91 CardID=S_HOLY",
            "    tag=ZONE value=HAND",
            "    tag=CONTROLLER value=2",
            "    tag=CARDTYPE value=SPELL",
            "BLOCK_START BlockType=PLAY Entity=91 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "    TAG_CHANGE Entity=91 tag=ZONE value=PLAY",
            "    TAG_CHANGE Entity=91 tag=ZONE value=GRAVEYARD",
            "BLOCK_END",
        ],
    );
    let mut holy_evs = Vec::new();
    for line in &holy_lines {
        p.handle_line_into(line, &mut holy_evs);
    }
    feed_parsed(&mut t, &holy_evs);
    let cvm = t.counters_vm().unwrap();
    assert_eq!(cvm.opp_holy, 2);
    assert_ne!(cvm.opp_holy_synergy, Some(true));
    let badges = counter_badges(&BadgeInput {
        counters: Some(&cvm),
        settings: &BadgeSettings {
            show_counters: true,
            ..Default::default()
        },
        in_game: true,
        game_type: Some("GT_RANKED"),
        my_class: Some("MAGE"),
        opp_class: Some("PALADIN"),
        my_deck_left: Some(20),
        opp_deck_left: 20,
        my_spell_results_lost: false,
        opp_spell_results_lost: false,
        history_gap: None,
        turn: 7,
        unknown: &[],
        unreachable: &[],
        my_starship_pool: false,
        opp_starship_pool: false,
        extra: None,
    });
    assert!(
        badges
            .iter()
            .any(|b| b.id == C::Holy && b.side == CounterSide::Opp && b.visible),
        "对手圣骑士打出 ≥2 张神圣法术应自动显露 C::Holy 徽章"
    );
}
