//! 奥秘助手与新机制计数器（2026-09-23 改进计划 WP-1C：B2-03 / 04 / 05 / 11 / 12 / 14 / 15 /
//! 17 / 20 / 21、A1-05）。
//!
//! 每条先按旧行为写成红测再修绿。事件一律经 JSON 构造（`serde_json::from_value`）：
//! `PowerEvent::Zone` 的可选字段缺省即省略，别的包往 Zone 上加字段不会把这里的字面量弄坏。
//! 牵涉解析器转发的条目（CLASS / SECRET_LOCKED / COUNTER / PREPARE_REVEALED / 兆示 /
//! 任务 TRIGGER）另走「日志行 → 解析器 → tracker」全链路。

use hm_core::cards_db::{BgMinionPool, CardData, CardPoolFormat, CardsDb, RelatedGroups};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::tracker::Tracker;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::path::PathBuf;

/// 按格式裁剪奥秘池的卡库（口径同生产：职业匹配、`VANILLA` 只在经典出、竞技场按系列白名单）。
#[derive(Debug, Default)]
struct TinyDb {
    by_id: IndexMap<String, CardData>,
}

const TEST_STANDARD_SETS: [&str; 2] = ["CORE", "TIME_TRAVEL"];
const TEST_ARENA_SETS: [&str; 2] = ["CORE", "REVENDRETH"];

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
    fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData> {
        self.by_id
            .values()
            .filter(|c| c.has_mechanic("SECRET") && c.card_class.as_deref() == Some(class))
            .filter(|c| {
                let set = c.set.as_deref().unwrap_or("");
                if (set == "VANILLA") != (format == CardPoolFormat::Classic) {
                    return false;
                }
                match format {
                    CardPoolFormat::Standard => TEST_STANDARD_SETS.contains(&set),
                    CardPoolFormat::Arena => TEST_ARENA_SETS.contains(&set),
                    CardPoolFormat::Wild | CardPoolFormat::Classic => true,
                    CardPoolFormat::None => false,
                }
            })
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
    fn is_standard_set(&self, set: &str) -> bool {
        TEST_STANDARD_SETS.contains(&set)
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
        set: Some("CORE".into()),
        ..CardData::default()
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
    let db = TinyDb {
        by_id: cards.into_iter().map(|c| (c.id.clone(), c)).collect(),
    };
    Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(repo_rules()))
}

fn ev(v: Value) -> PowerEvent {
    serde_json::from_value(v).expect("测试事件应可反序列化")
}

/// 普通区移动（可选字段按需覆盖）。
fn zone(entity_id: i64, card_id: &str, controller: i64, from: &str, to: &str) -> Value {
    json!({
        "type": "zone", "entityId": entity_id, "cardId": card_id, "controller": controller,
        "from": from, "to": to, "duringMulligan": false, "beingPlayed": false,
        "setupPhase": false, "premium": 0
    })
}

fn with(mut v: Value, key: &str, val: Value) -> Value {
    v[key] = val;
    v
}

fn played(entity_id: i64, card_id: &str, controller: i64, to: &str) -> Value {
    with(
        zone(entity_id, card_id, controller, "HAND", to),
        "beingPlayed",
        json!(true),
    )
}

fn entity_tag(entity_id: i64, controller: i64, tag: &str, value: i64) -> Value {
    json!({
        "type": "entityTag", "entityId": entity_id, "controller": controller,
        "cardId": "", "tag": tag, "value": value
    })
}

fn turn(t: i64, current: i64) -> Value {
    json!({ "type": "turn", "turn": t, "currentPlayerId": current })
}

fn feed(t: &mut Tracker, evs: Vec<Value>) {
    let evs: Vec<PowerEvent> = evs.into_iter().map(ev).collect();
    t.feed_power_events(&evs, false, true);
}

/// 开局到第 3 回合（我方回合），本地 = 1、对手 = 2；`opp_hero` 给对手英雄。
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

/* ─────────────────────── B2-03 跨职业奥秘按实体 CLASS 取池 ─────────────────────── */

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
    let mut t = started(cross_class_cards(), "HERO_01");
    feed(
        &mut t,
        vec![
            zone(50, "", 2, "HAND", "SECRET"),
            entity_tag(50, 2, "CLASS", 3), // HUNTER
        ],
    );
    assert_eq!(possible_ids(&t), vec!["EX1_610", "EX1_611"]);
}

/// 对手（法师）两个奥秘，一个法师、一个猎人：候选取并集；只有猎人奥秘能是猎人卡。
#[test]
fn b2_03_mixed_class_secrets_union_pools() {
    let mut t = started(cross_class_cards(), "HERO_08");
    feed(
        &mut t,
        vec![
            zone(50, "", 2, "HAND", "SECRET"),
            entity_tag(50, 2, "CLASS", 4), // MAGE
            zone(51, "", 2, "HAND", "SECRET"),
            entity_tag(51, 2, "CLASS", 3), // HUNTER
        ],
    );
    let ids: Vec<String> = candidates(&t).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, vec!["EX1_287", "EX1_610", "EX1_611"]);
    // 没有 CLASS 的奥秘退回英雄职业（旧口径不变）
    let mut t = started(cross_class_cards(), "HERO_08");
    feed(&mut t, vec![zone(50, "", 2, "HAND", "SECRET")]);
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
    let mut t = started(cards, "HERO_01");
    feed(
        &mut t,
        vec![
            json!({
                "type": "discover", "choiceId": 7, "playerId": 1, "sourceCardId": "TIME_860",
                "cards": [{ "entityId": 60, "cardId": "EX1_610" }, { "entityId": 61, "cardId": "EX1_287" }]
            }),
            json!({ "type": "discoverEnd", "choiceId": 7 }),
            with(
                zone(61, "EX1_287", 1, "SETASIDE", "SECRET"),
                "creatorCardId",
                json!("TIME_860"),
            ),
            with(
                zone(62, "", 2, "SETASIDE", "SECRET"),
                "creatorCardId",
                json!("TIME_860"),
            ),
            entity_tag(62, 2, "CLASS", 3),
        ],
    );
    assert_eq!(possible_ids(&t), vec!["EX1_610"]);
}

/// 对手无面谜团：分给我的是 EX1_610，对手自己的猎人奥秘不会是它（HDT 同口径）。
#[test]
fn b2_03_opp_faceless_enigma_excludes_my_gift() {
    let mut t = started(cross_class_cards(), "HERO_01");
    feed(
        &mut t,
        vec![
            turn(4, 2),
            with(
                zone(61, "EX1_610", 1, "SETASIDE", "SECRET"),
                "creatorCardId",
                json!("TIME_860"),
            ),
            with(
                zone(62, "", 2, "SETASIDE", "SECRET"),
                "creatorCardId",
                json!("TIME_860"),
            ),
            entity_tag(62, 2, "CLASS", 3),
        ],
    );
    assert_eq!(possible_ids(&t), vec!["EX1_611"]);
}

/* ─────────────────────── B2-04 SECRET_LOCKED ─────────────────────── */

/// Tight-Lipped Witness 在场：奥秘不会揭示，我方打出随从也不能按「没触发」排除。
#[test]
fn b2_04_locked_secret_is_not_excluded() {
    let mut t = started(vec![minion("M1", 11, &[], &[])], "HERO_01");
    feed(
        &mut t,
        vec![
            zone(50, "", 2, "HAND", "SECRET"),
            entity_tag(50, 2, "SECRET_LOCKED", 1),
            zone(10, "M1", 1, "DECK", "HAND"),
            played(10, "M1", 1, "PLAY"),
        ],
    );
    assert!(
        t.cs.active_secrets[&50].is_empty(),
        "锁定期间不排除：{:?}",
        t.cs.active_secrets[&50]
    );
    // 解锁后照常排除
    feed(
        &mut t,
        vec![
            entity_tag(50, 2, "SECRET_LOCKED", 0),
            zone(11, "M1", 1, "DECK", "HAND"),
            played(11, "M1", 1, "PLAY"),
        ],
    );
    assert!(
        t.cs.active_secrets[&50].contains("EX1_609"),
        "解锁后排除狙击"
    );
}

/// 多奥秘时挂起的排除到落账时刻才查锁（HDT `Secret.Exclude` 在排除时查）。
#[test]
fn b2_04_pending_elimination_skips_secret_locked_before_landing() {
    let mut t = started(vec![minion("M1", 11, &[], &[])], "HERO_01");
    feed(
        &mut t,
        vec![
            zone(50, "", 2, "HAND", "SECRET"),
            zone(51, "", 2, "HAND", "SECRET"),
            zone(10, "M1", 1, "DECK", "HAND"),
            played(10, "M1", 1, "PLAY"),
            entity_tag(51, 2, "SECRET_LOCKED", 1),
            turn(4, 2),
        ],
    );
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

/* ─────────────────────── B2-05 格式口径 ─────────────────────── */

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

/// 竞技场：卡组奥秘用本赛季竞技场池（旧口径狂野全池）；有来源的生成奥秘放宽到狂野。
#[test]
fn b2_05_arena_deck_secret_uses_arena_pool() {
    let mut t = started(format_cards(), "HERO_08");
    feed(
        &mut t,
        vec![
            meta("GT_ARENA", "FT_STANDARD"),
            zone(50, "", 2, "HAND", "SECRET"),
        ],
    );
    assert_eq!(possible_ids(&t), vec!["CORE_S", "REV_S"]);
    let mut t = started(format_cards(), "HERO_08");
    feed(
        &mut t,
        vec![
            meta("GT_UNDERGROUND_ARENA", "FT_STANDARD"),
            with(
                zone(50, "", 2, "SETASIDE", "SECRET"),
                "creatorCardId",
                json!("REV_945"),
            ),
        ],
    );
    assert_eq!(
        possible_ids(&t),
        vec!["CORE_S", "REV_S", "OLD_S"],
        "生成奥秘按狂野，VANILLA 仍不出"
    );
}

/// 经典模式只取 VANILLA（旧口径狂野全池、且恰恰排除 VANILLA）。
#[test]
fn b2_05_classic_uses_vanilla_only() {
    let mut t = started(format_cards(), "HERO_08");
    feed(
        &mut t,
        vec![
            meta("GT_RANKED", "FT_CLASSIC"),
            zone(50, "", 2, "HAND", "SECRET"),
        ],
    );
    assert_eq!(possible_ids(&t), vec!["VAN_S"]);
}

/* ─────────────────────── B2-11 Shenanigans 回合门 ─────────────────────── */

/// 对手回合里我方抽了两张：奥秘在其控制者回合本就不触发，不得排除 Shenanigans。
#[test]
fn b2_11_card_drawn_on_opp_turn_keeps_shenanigans() {
    let mut t = started(vec![minion("A", 11, &[], &[])], "HERO_01");
    feed(
        &mut t,
        vec![
            turn(4, 2),
            zone(50, "", 2, "HAND", "SECRET"),
            zone(10, "A", 1, "DECK", "HAND"),
            zone(11, "A", 1, "DECK", "HAND"),
        ],
    );
    assert!(!t.cs.active_secrets[&50].contains("YOP_017"));
    // 对照：我方回合抽第二张照常排除
    feed(
        &mut t,
        vec![
            turn(5, 1),
            zone(12, "A", 1, "DECK", "HAND"),
            zone(13, "A", 1, "DECK", "HAND"),
        ],
    );
    assert!(t.cs.active_secrets[&50].contains("YOP_017"));
}

/* ─────────────────────── B2-12 明牌入区的对手奥秘 ─────────────────────── */

#[test]
fn b2_12_opp_secret_with_visible_id_is_tracked_as_known() {
    let mut t = started(cross_class_cards(), "HERO_08");
    feed(
        &mut t,
        vec![with(
            zone(50, "EX1_287", 2, "SETASIDE", "SECRET"),
            "creatorCardId",
            json!("TIME_860"),
        )],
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
    feed(&mut t, vec![zone(50, "EX1_287", 2, "SECRET", "GRAVEYARD")]);
    assert!(t.secrets_vm().is_none());
}

/* ─────────────────────── B2-14 Imbue / Starship ─────────────────────── */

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
}

/// 场上星舰零件（STARSHIP_PIECE）计数；已发射的星舰（STARSHIP）不是零件。
#[test]
fn b2_14_starship_pieces_count_piece_mechanic() {
    let mut t = started(
        vec![
            minion("GDB_101", 301, &[], &["STARSHIP_PIECE"]),
            minion("GDB_102", 302, &[], &["STARSHIP_PIECE"]),
            minion("GDB_100t2", 303, &[], &["STARSHIP"]),
        ],
        "HERO_01",
    );
    t.deck.add(301, 1);
    feed(
        &mut t,
        vec![
            zone(10, "GDB_101", 1, "HAND", "PLAY"),
            zone(11, "GDB_102", 1, "HAND", "PLAY"),
            zone(12, "GDB_100t2", 1, "SETASIDE", "PLAY"),
        ],
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_starship_pieces, 2);
    assert_eq!(vm.my_starship_synergy, Some(true), "卡组有零件即协同");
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

/* ─────────────────────── B2-15 被反制的法术 ─────────────────────── */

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
    assert_eq!(t.cs.my_played.get("FB"), Some(&1), "打出照记");
    assert_eq!(t.cs.my_spells_this_turn, 0, "被反制不计本回合法术");
    assert!(t.cs.my_spell_schools.is_empty(), "不计学派");
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_spells_played, 0, "不计本局法术");
    assert_eq!(vm.my_spell_mana, 0, "不计法术法力");
}

/* ─────────────────────── B2-17 濒死 / 休眠的动作方随从 ─────────────────────── */

/// 我方 AOE 同时打死自己唯一的随从：DEATHS 在 PLAY 块之后结算，打出时它还在场上但已濒死。
/// Pressure Plate（ULD_152，要我方有随从）不该被这次施法排除。
#[test]
fn b2_17_dying_actor_minion_does_not_count() {
    let mut t = started(
        vec![minion("M1", 11, &[], &[]), spell("AOE", 12, "FIRE")],
        "HERO_01",
    );
    feed(
        &mut t,
        vec![
            zone(50, "", 2, "HAND", "SECRET"),
            played(10, "M1", 1, "PLAY"),
            turn(4, 2),
            turn(5, 1),
            entity_tag(10, 1, "HEALTH", 2),
            entity_tag(10, 1, "DAMAGE", 2),
            zone(20, "AOE", 1, "DECK", "HAND"),
            played(20, "AOE", 1, "PLAY"),
        ],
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
    let mut t = started(vec![minion("M1", 11, &[], &[])], "HERO_01");
    feed(
        &mut t,
        vec![
            zone(50, "", 2, "HAND", "SECRET"),
            with(
                zone(10, "M1", 1, "SETASIDE", "PLAY"),
                "dormant",
                json!(true),
            ),
            json!({
                "type": "entityTag", "entityId": 10, "controller": 1, "cardId": "M1",
                "tag": "DORMANT", "value": 1, "cardType": "MINION", "zone": "PLAY"
            }),
            turn(4, 2),
        ],
    );
    assert!(
        !t.cs.active_secrets[&50].contains("END_024"),
        "休眠随从不算：{:?}",
        t.cs.active_secrets[&50]
    );
}

/* ─────────────────────── B2-20 对手手牌「已预备」 ─────────────────────── */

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
    let mut t = started(Vec::new(), "HERO_01");
    t.feed_power_events(&events, false, true);
    let hand = t.opp_vm().hand;
    assert_eq!(hand.len(), 1);
    assert_eq!(
        hand[0].prepared,
        Some(true),
        "PREPARE_REVEALED 1→0 后标记仍在"
    );
    // 打出后标记随牌离手
    feed(&mut t, vec![played(80, "", 2, "PLAY")]);
    assert!(!t.cs.opp_prepared.contains(&80));
}

/* ─────────────────────── B2-21 新机制计数器 ─────────────────────── */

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
    let mut t = started(
        vec![
            minion("BEAST1", 11, &["BEAST"], &[]),
            minion("AMAL", 12, &["ALL"], &[]),
            spell("FIRE1", 13, "FIRE"),
            minion("TLC_366", 14, &["DRAGON"], &["RUSH"]),
        ],
        "HERO_01",
    );
    t.deck.add(14, 2);
    feed(
        &mut t,
        vec![
            played(10, "BEAST1", 1, "PLAY"),
            played(11, "FIRE1", 1, "PLAY"),
            // 召唤不算打出
            zone(12, "AMAL", 1, "SETASIDE", "PLAY"),
        ],
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        vm.my_kindred_races, None,
        "本回合打出的要到下回合才算「上一回合」"
    );
    feed(&mut t, vec![turn(4, 2), played(20, "BEAST1", 2, "PLAY")]);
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
    let mut t = started(
        vec![
            minion("TIME_005", 500, &[], &["BATTLECRY"]),
            minion("TIME_005t1", 501, &[], &[]),
            minion("TIME_005t2", 502, &[], &[]),
        ],
        "HERO_01",
    );
    t.deck.add(500, 1);
    feed(
        &mut t,
        vec![
            played(10, "TIME_005t1", 1, "PLAY"),
            played(11, "TIME_005t1", 1, "PLAY"),
            played(12, "TIME_005t2", 1, "PLAY"),
        ],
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

/* ─────────────────────── A1-05 「奥秘已响应」标记只认对手奥秘 ─────────────────────── */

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

fn play_flag(events: &[PowerEvent]) -> Option<bool> {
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
    assert_eq!(play_flag(&events), None);
    let mut t = started(vec![spell("FB", 13, "FIRE")], "HERO_01");
    t.feed_power_events(&events, false, true);
    assert!(
        t.cs.active_secrets[&50].contains("BT_709"),
        "施放法术类奥秘照常排除：{:?}",
        t.cs.active_secrets[&50]
    );
}

/// 对照：对手奥秘在我方 PLAY 块里 TRIGGER，照旧打标记（CR-46）。
#[test]
fn a1_05_opponent_secret_trigger_still_marks_the_play() {
    let events = parse(&quest_log(50));
    assert_eq!(play_flag(&events), Some(true));
}
