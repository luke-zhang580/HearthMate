//! 对局动态关联的分派、候选与来源谓词回归。
//!
//! 动态关联是详情按需查询，不在热帧中；测试逐分支断言，不能由热帧金标替代。
//! 规则使用仓库 data/rules 真表，以覆盖同一卡登记多种规则时的优先级。
//! 来源谓词涵盖 gained、copiedFromOpponent、otherClass 与 includeDeck，
//! 卡文和具体身份依据保留在各用例旁。
//!
//! 区移动经 [`PowerLogParser`] 产生后喂 [`Tracker`]；英雄、牌库张数等其它事件仍直接构造。

use hm_contract::types::{AffectKind, CardQueryContext, DynamicRelatedKind, MatchSide, PoolSource};
use hm_core::cards_db::{AssembleCardPool, CardData};
use hm_core::deckstring::{encode_deckstring, DeckDefinition, SideboardCard};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{dealt, header, lines};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use indexmap::IndexMap;
use std::path::PathBuf;

/* ───────────────────────────── 夹具 ───────────────────────────── */

/// 最小卡库（共用替身）：别名回退、按别名取职业、生成池按过滤器真算。
fn tiny_db(cards: Vec<CardData>) -> MapCardsDb {
    MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(cards)
    }
}

fn repo_rules() -> RuleSet {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .join("rules");
    let rules = RuleSet::load(&dir);
    assert!(
        rules.rule_data_issues().is_empty(),
        "仓库规则表应当干净：{:?}",
        rules.rule_data_issues()
    );
    rules
}

fn card(id: &str, dbf: i64, name: &str, cost: i64, card_type: &str) -> CardData {
    CardData {
        name: name.into(),
        cost,
        card_class: Some("MAGE".into()),
        ..hm_core::test_support::scenario::card(id, dbf, card_type)
    }
}

fn with_mechanic(mut c: CardData, m: &str) -> CardData {
    c.mechanics = Some(vec![m.into()]);
    c
}

fn with_class(mut c: CardData, klass: &str) -> CardData {
    c.card_class = Some(klass.into());
    c
}

#[test]
fn shaladrassil_keeps_the_remaining_dreams_with_their_own_cast() {
    use hm_core::test_support::scenario;

    let mut cards = vec![card("EDR_846", 115090, "莎拉达希尔", 8, "SPELL")];
    for i in 1..=5 {
        for id in [format!("DREAM_0{i}"), format!("EDR_846t{i}")] {
            cards.push(CardData {
                collectible: false,
                ..card(
                    &id,
                    130000 + i + if id.starts_with("EDR") { 10 } else { 0 },
                    &id,
                    2,
                    "SPELL",
                )
            });
        }
    }
    let mut t = Tracker::new(Box::new(tiny_db(cards))).with_rules(Box::new(repo_rules()));
    let mut p = scenario::game(
        &mut t,
        "78:EDR_846:1:HAND 79:EDR_846:1:HAND 80:EDR_846:2:HAND 81:DREAM_05:2:HAND",
    );
    let mut metadata = Vec::new();
    for line in [
        "BuildNumber=258741",
        "GameType=GT_RANKED",
        "FormatType=FT_WILD",
    ] {
        scenario::parse(&mut p, &mut metadata, "Game", line);
    }
    t.feed_power_events(&metadata, false, true);
    let pool = |t: &Tracker, side, entity| {
        let mut ids: Vec<_> = t
            .card_related_context("EDR_846", Some(&scenario::ctx(side, Some(entity))))
            .dynamic
            .expect("dream candidates")
            .cards
            .into_iter()
            .map(|c| c.card_id)
            .collect();
        ids.sort();
        ids
    };
    let normal = ["DREAM_01", "DREAM_02", "DREAM_03", "DREAM_04", "DREAM_05"];
    let corrupted = [
        "EDR_846t1",
        "EDR_846t2",
        "EDR_846t3",
        "EDR_846t4",
        "EDR_846t5",
    ];
    let both = [normal, corrupted].concat();
    assert_eq!(pool(&t, MatchSide::Me, 78), both);
    scenario::power(
        &mut p,
        &mut t,
        "@78 386=1\n@79 POWERED_UP=0\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(pool(&t, MatchSide::Me, 78), corrupted);
    assert_eq!(pool(&t, MatchSide::Me, 79), normal);
    scenario::power(
        &mut p, &mut t,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +90\n:p=2\n:z=HAND\n:CREATOR=80\n+91\n:p=2\n:z=HAND\n:CREATOR=80\n+92\n:p=2\n:z=HAND\n:CREATOR=80\n.\n@80 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(pool(&t, MatchSide::Opp, 91), both);
    scenario::power(
        &mut p,
        &mut t,
        ">PLAY 81 0\n@81 z=PLAY\n.\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(pool(&t, MatchSide::Opp, 91), both);
    scenario::power(
        &mut p, &mut t,
        "~90 DREAM_04\n:p=2\n:t=S\n:z=HAND\n>PLAY 90 0\n@90 z=PLAY\n@90 z=GRAVEYARD\n.\n\
         @80 z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +100\n:p=2\n:z=HAND\n:CREATOR=80\n+101\n:p=2\n:z=HAND\n.\n.\n@101 DISPLAYED_CREATOR=80\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(
        pool(&t, MatchSide::Opp, 91),
        ["DREAM_01", "DREAM_02", "DREAM_03", "DREAM_05"]
    );
    assert_eq!(pool(&t, MatchSide::Opp, 101), both);
    scenario::power(
        &mut p, &mut t,
        "~100 EDR_846t1\n:p=2\n:t=S\n:z=HAND\n>PLAY 100 0\n@100 z=PLAY\n@100 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(
        pool(&t, MatchSide::Opp, 101),
        ["EDR_846t2", "EDR_846t3", "EDR_846t4", "EDR_846t5"]
    );
    assert_eq!(
        pool(&t, MatchSide::Opp, 91),
        ["DREAM_01", "DREAM_02", "DREAM_03", "DREAM_05"]
    );
    assert!(t
        .opp_vm()
        .hand
        .iter()
        .filter(|row| [91, 92, 101].contains(&row.entity_id))
        .all(|row| row.card_id.is_none() && row.live_creator_pool == Some(true)));
}

fn deck_cards() -> Vec<CardData> {
    vec![
        // 查询卡本身（弹层里点的那张）
        card("EX1_145", 901, "预备", 0, "SPELL"),
        card("DAL_752", 902, "卡组减费随从", 3, "MINION"),
        card("LOOT_211", 903, "抽随从", 2, "SPELL"),
        card("DAL_173", 904, "既抽又发现", 4, "SPELL"),
        card("AV_207", 905, "复活亡语", 5, "SPELL"),
        // 来源谓词的六张查询卡（名称取自随包快照 zhCN，见各断言的文档注释）
        with_class(card("REV_246", 906, "神秘访客", 2, "MINION"), "PRIEST"),
        with_class(card("JAIL_434", 907, "被奴役的影魔", 2, "MINION"), "PRIEST"),
        card("LOOT_537", 908, "魔网操控者", 4, "MINION"),
        card("TLC_364", 909, "时空之门的故事", 2, "SPELL"),
        with_class(card("KAR_070", 910, "虚灵商人", 5, "MINION"), "ROGUE"),
        with_class(card("VAC_463", 911, "前台礼宾", 3, "MINION"), "NEUTRAL"),
        // 池里的牌
        card("M_1", 101, "随从甲", 1, "MINION"),
        card("M_2", 102, "随从乙", 4, "MINION"),
        with_mechanic(card("M_DR", 103, "亡语随从", 6, "MINION"), "DEATHRATTLE"),
        card("S_1", 201, "法术甲", 2, "SPELL"),
        // 来源各异的手牌：同职业的敌方复制 / 异职业 / 中立 / 洗进牌库的异职业复制
        card("COPY_M", 301, "同职业复制", 3, "MINION"),
        with_class(card("P_1", 302, "牧师的牌", 5, "MINION"), "PRIEST"),
        with_class(card("N_1", 303, "中立的牌", 2, "MINION"), "NEUTRAL"),
        with_class(card("P_2", 304, "牌库里的牧师牌", 7, "MINION"), "PRIEST"),
        // 洗进牌库、带「复制对手牌」CREATOR 证据的两张
        with_class(card("P_3", 305, "洗入的敌方复制", 4, "MINION"), "PRIEST"),
        with_class(
            card("P_4", 306, "后补来源的敌方复制", 6, "MINION"),
            "PRIEST",
        ),
        // 我方英雄（决定 classOfPlayer，异职业启发式靠它）
        with_class(card("HERO_08", 637, "吉安娜", 0, "HERO"), "MAGE"),
        // EDR_001（满怀希望的树妖，中立）与 CORE_EDR_001（呓语魔橱，法师）
        // 剥前缀后同名 "EDR_001"，规则表按精确 id 分开登记后，两边各自的池子要对得上。
        card("SPELL_MAGE_1", 920, "法师法术甲", 2, "SPELL"),
        card("SPELL_MAGE_2", 921, "法师法术乙", 4, "SPELL"),
        with_class(card("DREAM_01", 922, "梦境牌甲", 1, "MINION"), "NEUTRAL"),
        with_class(card("DREAM_02", 923, "梦境牌乙", 3, "SPELL"), "NEUTRAL"),
        // TLC_479（死烂巨口）亡语召唤的邪能野兽，固定 3 张 token
        with_class(card("TLC_446t2", 924, "邪能野兽甲", 3, "MINION"), "WARLOCK"),
        with_class(card("TLC_446t3", 925, "邪能野兽乙", 4, "MINION"), "WARLOCK"),
        with_class(card("TLC_446t4", 926, "邪能野兽丙", 5, "MINION"), "WARLOCK"),
        // 星际研究员（GDB_728）「抽一张圣契」；卡库按界面语言装卡名（缺省 zh-CN）
        with_class(card("GDB_728", 930, "星际研究员", 2, "MINION"), "PALADIN"),
        with_class(card("BT_011", 931, "正义圣契", 1, "SPELL"), "PALADIN"),
        // 洗进牌库的已知法术（职业不是法师，免得混进 CORE_EDR_001 那条法师法术池）
        with_class(card("S_2", 202, "洗入的法术", 3, "SPELL"), "PRIEST"),
        // 双职业牌。跨越时空的 END_* 在快照里 cardClass 为空、只有 classes；
        // 通灵学园等系列是 cardClass = 其一、classes = 两个
        with_classes(
            card("END_X", 940, "双职业牌（牧师/术士）", 3, "MINION"),
            None,
            &["PRIEST", "WARLOCK"],
        ),
        with_classes(
            card("SCH_X", 941, "双职业牌（潜行者/法师）", 4, "MINION"),
            Some("ROGUE"),
            &["ROGUE", "MAGE"],
        ),
        // 亡者归来（LOE_026）的鱼人池
        with_race(card("MUR_1", 950, "我方鱼人", 1, "MINION"), "MURLOC"),
        with_race(card("MUR_2", 951, "对手鱼人", 2, "MINION"), "MURLOC"),
        // 「复制对手牌」的生成者（心灵咒术师），供只带 CREATOR_DBID 的用例按 dbf 反查
        with_class(card("EX1_193", 960, "心灵咒术师", 1, "MINION"), "PRIEST"),
    ]
}

fn with_race(mut c: CardData, race: &str) -> CardData {
    c.races = Some(vec![race.into()]);
    c
}

fn with_classes(mut c: CardData, card_class: Option<&str>, classes: &[&str]) -> CardData {
    c.card_class = card_class.map(str::to_owned);
    c.classes = Some(classes.iter().map(|s| (*s).to_owned()).collect());
    c
}

/// 将 dbfId 组装为卡组码并手动导入。
fn import_deck(t: &mut Tracker, cards: &[(i64, i64)]) {
    let def = DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: cards.to_vec(),
        sideboards: Vec::new(),
    };
    let code = encode_deckstring(&def).expect("编码卡组码");
    t.set_active_deck(&code).expect("导入卡组码");
}

fn tracker() -> Tracker {
    Tracker::new(Box::new(tiny_db(deck_cards())))
        .with_rules(Box::new(repo_rules()))
        .with_now(Box::new(|| 1_789_819_200_000))
}

/// 开局 + 认领本地玩家（`myPlayerId` 决定职业与「我方」归边）。
fn start(t: &mut Tracker) {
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
        ],
        false,
        true,
    );
}

/// [`start`] 的解析器版（本地 = 1、对手 = 2）：`deal` 的实体（`eid:card:controller:zone`）
/// 在开局发牌期建好，再接 `text`。
fn begin(t: &mut Tracker, deal: &str, text: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    t.feed_power_events(&header(&mut p), false, true);
    t.feed_power_events(
        &[PowerEvent::LocalPlayer {
            player_id: 1,
            name: Some("Me#1".into()),
        }],
        false,
        true,
    );
    log(t, &mut p, &(dealt(deal) + text));
    p
}

/// [`begin`] 到开局发牌期结束（第 3 回合，我方行动）。
fn begun(t: &mut Tracker, deal: &str) -> PowerLogParser {
    begin(
        t,
        deal,
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
    )
}

#[test]
fn befuddled_summoner_reads_the_current_enemy_board_and_keeps_actual_summons_separate() {
    const SOURCE: &str = "BE_196";
    for (side, owner, enemy) in [(MatchSide::Me, 1, 2), (MatchSide::Opp, 2, 1)] {
        let mut tracker = tracker_with(vec![
            card(SOURCE, 130_092, "Befuddled Summoner", 4, "MINION"),
            card("CS2_101t", 1652, "Silver Hand Recruit", 1, "MINION"),
            card("TEST_DORMANT", 9003, "Dormant enemy", 2, "MINION"),
            card("TEST_LOC", 9004, "Enemy location", 2, "LOCATION"),
        ]);
        let mut parser = begun(
            &mut tracker,
            &format!("40:{SOURCE}:{owner}:HAND 50:CS2_101t:{enemy}:PLAY 51:CS2_101t:{enemy}:PLAY 52:TEST_DORMANT:{enemy}:PLAY 53:M_2:{enemy}:HAND 54:M_1:{owner}:PLAY"),
        );
        tracker.on_power(&PowerEvent::GameMeta {
            build_number: Some(258741),
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            scenario_id: None,
        });
        log(
            &mut tracker,
            &mut parser,
            &format!("~40 {SOURCE}\n@40 CARDTYPE=MINION\n@50 CARDTYPE=MINION\n@50 DORMANT=0\n@50 STEALTH=1\n@51 DORMANT=0\n@52 DORMANT=1\n+55 TEST_LOC\n:p={enemy}\n:t=LOCATION\n:z=PLAY"),
        );
        let query = CardQueryContext {
            side,
            entity_id: Some(40),
            match_started_at: tracker.match_started_at().unwrap(),
        };
        let candidates = |tracker: &Tracker| {
            tracker
                .card_related_context(SOURCE, Some(&query))
                .dynamic
                .map(|pool| {
                    pool.cards
                        .into_iter()
                        .map(|card| card.card_id)
                        .collect::<Vec<_>>()
                })
        };
        assert_eq!(
            candidates(&tracker),
            Some(vec!["CS2_101t".into(); 2]),
            "{side:?}"
        );
        log(&mut tracker, &mut parser, ">PLAY 40 0\n@40 z=PLAY\n.");
        assert_eq!(candidates(&tracker), Some(vec!["CS2_101t".into(); 2]));

        log(
            &mut tracker,
            &mut parser,
            &format!("@1 STEP=MAIN_END\n>TRIGGER 40 0\n+70 CS2_101t\n:p={owner}\n:t=M\n:z=PLAY\n:CREATOR=40\n:COPIED_FROM_ENTITY_ID=51\n:ATK=3\n:HEALTH=2\n>ATTACK 70 51\n.\n.\n@51 z=GRAVEYARD"),
        );
        assert_eq!(candidates(&tracker), Some(vec!["CS2_101t".into()]));
        log(&mut tracker, &mut parser, "@40 SILENCED=1");
        assert!(candidates(&tracker).is_none());

        if side == MatchSide::Opp {
            let row = tracker.opponent_row_details(
                SOURCE,
                Some(&CardQueryContext {
                    entity_id: None,
                    ..query
                }),
            );
            assert!(row.dynamic.is_none());
            assert_eq!(row.later_summons.len(), 1);
            let summon = &row.later_summons[0];
            assert_eq!(summon.card_id, "CS2_101t");
            assert_eq!((summon.attack, summon.health), (Some(3), Some(2)));
        }
    }
}

#[test]
fn uluu_shows_only_the_current_pair_on_the_held_entity() {
    let cards = [
        card("GDB_854", 110_940, "乌鲁，泛天巨兽", 4, "MINION"),
        card("SW_422b", 65_546, "肥料滋养", 1, "SPELL"),
        card("OG_047a", 38_332, "脊刺异变", 3, "SPELL"),
        card("ETC_375b", 97_388, "馨暖嬉笑", 1, "SPELL"),
        card("NEW1_007a", 1_161, "星辰漂流", 5, "SPELL"),
    ]
    .into_iter()
    .map(|face| with_class(face, "DRUID"))
    .collect();
    let mut t = Tracker::new(Box::new(tiny_db(cards)))
        .with_rules(Box::new(repo_rules()))
        .with_now(Box::new(|| 1_789_819_200_000));
    let mut p = begun(&mut t, "187:GDB_854:1:HAND 188:GDB_854:1:HAND");
    t.on_power(&PowerEvent::GameMeta {
        build_number: Some(258741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    let pair = |t: &Tracker, side, entity| {
        t.card_related_context(
            "GDB_854",
            Some(&CardQueryContext {
                side,
                entity_id: Some(entity),
                match_started_at: t.match_started_at().unwrap(),
            }),
        )
        .observed_choices
        .map(|pool| {
            pool.cards
                .into_iter()
                .map(|card| card.card_id)
                .collect::<Vec<_>>()
        })
    };
    log(
        &mut t,
        &mut p,
        ">TRIGGER 187 0\n\
         +196 SW_422b\n:p=1\n:t=S\n:z=SETASIDE\n:CREATOR=187\n@196 PARENT_CARD=187\n\
         +197 OG_047a\n:p=1\n:t=S\n:z=SETASIDE\n:CREATOR=187\n@197 PARENT_CARD=187\n\
         @187 CHOOSE_ONE=1\n@187 TAG_SCRIPT_DATA_NUM_1=196\n@187 TAG_SCRIPT_DATA_NUM_2=197\n.",
    );
    assert_eq!(
        pair(&t, MatchSide::Me, 187).unwrap(),
        ["SW_422b", "OG_047a"]
    );
    assert!(pair(&t, MatchSide::Me, 188).is_none());
    assert!(pair(&t, MatchSide::Opp, 187).is_none());
    log(
        &mut t,
        &mut p,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@1 TURN=4",
    );
    assert_eq!(
        pair(&t, MatchSide::Me, 187).unwrap(),
        ["SW_422b", "OG_047a"]
    );
    log(
        &mut t,
        &mut p,
        "@3 CURRENT_PLAYER=0\n@2 CURRENT_PLAYER=1\n@1 TURN=5",
    );
    assert!(pair(&t, MatchSide::Me, 187).is_none());
    log(
        &mut t,
        &mut p,
        ">TRIGGER 187 0\n@196 PARENT_CARD=0\n@197 PARENT_CARD=0\n\
         +220 ETC_375b\n:p=1\n:t=S\n:z=SETASIDE\n:CREATOR=187\n@220 PARENT_CARD=187\n\
         +221 NEW1_007a\n:p=1\n:t=S\n:z=SETASIDE\n@221 PARENT_CARD=188\n\
         @187 TAG_SCRIPT_DATA_NUM_1=220\n@187 TAG_SCRIPT_DATA_NUM_2=221\n.",
    );
    assert!(pair(&t, MatchSide::Me, 187).is_none());
    log(
        &mut t,
        &mut p,
        ">TRIGGER 187 0\n@221 316=187\n@187 2=220\n@187 3=221\n.",
    );
    assert_eq!(
        pair(&t, MatchSide::Me, 187).unwrap(),
        ["ETC_375b", "NEW1_007a"]
    );
    log(&mut t, &mut p, "@187 z=DECK\n@187 z=HAND");
    assert!(pair(&t, MatchSide::Me, 187).is_none());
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
    t.feed_power_events(&lines(p, &close_def(text)), false, true);
}

fn names(vm: &hm_contract::types::DynamicRelatedVM) -> Vec<&str> {
    vm.cards.iter().map(|c| c.card_id.as_str()).collect()
}

#[test]
fn sanctum_karazhan_shows_its_pool_and_confirmed_final_activation_summons() {
    let mut tracker = tracker_with(vec![
        with_class(
            card("TIME_890t2", 120068, "Karazhan the Sanctum", 10, "LOCATION"),
            "PRIEST",
        ),
        with_class(
            card("BE_994", 131454, "Stone Trogg", 8, "MINION"),
            "NEUTRAL",
        ),
        with_class(
            card("DINO_431", 118656, "Atlasaurus", 8, "MINION"),
            "PRIEST",
        ),
        with_class(
            card("CORE_EX1_414", 69643, "Grommash Hellscream", 8, "MINION"),
            "WARRIOR",
        ),
        card("TEST_SEVEN", 140001, "Seven", 7, "MINION"),
        card("TEST_EIGHT_SPELL", 140002, "Spell", 8, "SPELL"),
        with_mechanic(
            card("TEST_COLOSSAL", 140003, "Colossal", 8, "MINION"),
            "COLOSSAL",
        ),
    ]);
    let mut parser = begun(&mut tracker, "40:TIME_890t2:2:HAND");
    log(
        &mut tracker,
        &mut parser,
        "@40 CARDTYPE=LOCATION\n>PLAY 40 0\n@40 z=PLAY\n.",
    );
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    log(
        &mut tracker,
        &mut parser,
        ">PLAY 40 0\n>POWER 40 0\n@40 DAMAGE=2\n>DEATHS 1 0\n@40 z=GRAVEYARD\n.\n\
         +60 BE_994\n:t=M\n:p=2\n:z=PLAY\n:CREATOR=40\n:CREATOR_DBID=120068\n\
         +61 DINO_431\n:t=M\n:p=2\n:z=PLAY\n:CREATOR=40\n:CREATOR_DBID=120068\n\
         +62 TEST_SEVEN\n:t=M\n:p=2\n:z=PLAY\n:CREATOR=41\n:CREATOR_DBID=120068",
    );
    assert!(tracker
        .opponent_row_details("TIME_890t2", Some(&query))
        .later_summons
        .is_empty());
    log(
        &mut tracker,
        &mut parser,
        "@40 LOCATION_ACTION_COOLDOWN=1\n.\n.",
    );
    let row = tracker.opponent_row_details("TIME_890t2", Some(&query));
    assert!(row.played_summons.is_empty() && row.earlier_play_summons.is_empty());
    assert_eq!(
        row.later_summons
            .iter()
            .map(|card| card.card_id.as_str())
            .collect::<Vec<_>>(),
        ["BE_994", "DINO_431"]
    );
    let pool = row.dynamic.expect("Karazhan's random summon pool");
    assert_eq!(pool.kind, DynamicRelatedKind::Genpool);
    let mut ids = names(&pool);
    ids.sort_unstable();
    assert_eq!(ids, ["BE_994", "CORE_EX1_414", "DINO_431"]);
}

#[test]
fn amirdrassil_uses_each_locations_next_reported_summon_cost() {
    let cards = vec![
        with_class(
            card("FIR_907", 115631, "Amirdrassil", 5, "LOCATION"),
            "DRUID",
        ),
        with_class(card("TREE_ONE", 140010, "One", 1, "MINION"), "ROGUE"),
        with_class(card("TREE_TWO", 140011, "Two", 2, "MINION"), "WARRIOR"),
        card("TREE_THREE", 140012, "Three", 3, "MINION"),
        card("TREE_FOUR", 140013, "Four", 4, "MINION"),
        with_mechanic(
            card("TREE_COLOSSAL", 140014, "Colossal", 2, "MINION"),
            "COLOSSAL",
        ),
    ];
    let mut tracker = Tracker::new(Box::new(tiny_db(cards)))
        .with_rules(Box::new(repo_rules()))
        .with_now(Box::new(|| 1_789_819_200_000));
    let mut parser = begun(&mut tracker, "40:FIR_907:2:HAND\n41:FIR_907:2:HAND");
    let context = |tracker: &Tracker, entity_id| CardQueryContext {
        side: MatchSide::Opp,
        entity_id,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let pool = |tracker: &Tracker, entity| {
        tracker
            .card_related_context("FIR_907", Some(&context(tracker, Some(entity))))
            .dynamic
            .map(|pool| {
                pool.cards
                    .into_iter()
                    .map(|face| face.card_id)
                    .collect::<Vec<_>>()
            })
    };
    assert_eq!(pool(&tracker, 40).unwrap(), ["TREE_ONE"]);
    log(
        &mut tracker,
        &mut parser,
        "@40 CARDTYPE=LOCATION\n>PLAY 40 0\n@40 z=PLAY\n.",
    );
    assert_eq!(pool(&tracker, 40).unwrap(), ["TREE_ONE"]);
    log(
        &mut tracker,
        &mut parser,
        ">PLAY 40 0\n>POWER 40 0\n\
         +60 TREE_ONE\n:t=M\n:p=2\n:z=PLAY\n:CREATOR=40\n\
         @40 TAG_SCRIPT_DATA_NUM_1=2\n@40 LOCATION_ACTION_COOLDOWN=1\n.\n@40 DAMAGE=1\n.",
    );
    assert_eq!(pool(&tracker, 40).unwrap(), ["TREE_TWO"]);
    assert_eq!(pool(&tracker, 41).unwrap(), ["TREE_ONE"]);
    log(
        &mut tracker,
        &mut parser,
        ">PLAY 40 0\n>POWER 40 0\n@40 TAG_SCRIPT_DATA_NUM_1=3\n\
         @40 LOCATION_ACTION_COOLDOWN=1\n.\n@40 DAMAGE=2\n.",
    );
    assert_eq!(pool(&tracker, 40).unwrap(), ["TREE_THREE"]);
    let wrong_side = CardQueryContext {
        side: MatchSide::Me,
        ..context(&tracker, Some(40))
    };
    assert!(tracker
        .card_related_context("FIR_907", Some(&wrong_side))
        .dynamic
        .is_none());
    let row = tracker.opponent_row_details("FIR_907", Some(&context(&tracker, None)));
    assert_eq!(
        row.later_summons
            .iter()
            .map(|face| face.card_id.as_str())
            .collect::<Vec<_>>(),
        ["TREE_ONE"]
    );
    log(
        &mut tracker,
        &mut parser,
        "+62 FIR_907\n:t=LOCATION\n:p=2\n:z=PLAY\n@62 HEALTH=3\n@40 TAG_SCRIPT_DATA_NUM_1=-1",
    );
    assert!(pool(&tracker, 40).is_none());
    assert!(pool(&tracker, 62).is_none());
    log(&mut tracker, &mut parser, "@40 TAG_SCRIPT_DATA_NUM_1=4");
    assert_eq!(pool(&tracker, 40).unwrap(), ["TREE_FOUR"]);
    log(
        &mut tracker,
        &mut parser,
        "@62 TAG_SCRIPT_DATA_NUM_1=2\n@40 z=GRAVEYARD",
    );
    assert!(pool(&tracker, 40).is_none());
    assert_eq!(pool(&tracker, 62).unwrap(), ["TREE_TWO"]);
}

#[test]
fn dreadseed_numeric_board_tags_restore_keywords_without_counting_another_summon() {
    let mut tracker = tracker_with(vec![
        card("EDR_840", 114654, "Grim Harvest", 2, "SPELL"),
        card("EDR_840t2", 114661, "Serpent Dreadseed", 3, "MINION"),
    ]);
    let mut parser = begun(&mut tracker, "40:EDR_840:2:HAND");
    log(
        &mut tracker,
        &mut parser,
        ">PLAY 40 0\n@40 z=PLAY\n>POWER 40 0\n\
         +60 EDR_840t2\n:t=M\n:p=2\n:z=PLAY\n:ATK=5\n:HEALTH=5\n:CREATOR=40\n:TAUNT=1\n:LIFESTEAL=1\n\
         @60 190=0\n@60 685=0\n@60 1518=1\n.\n.",
    );
    let board_flags = |tracker: &Tracker| {
        let seed = tracker
            .board_vm()
            .unwrap()
            .opp
            .into_iter()
            .find(|card| card.entity_id == 60)
            .unwrap();
        (seed.dormant, seed.taunt, seed.lifesteal)
    };
    assert_eq!(board_flags(&tracker), (Some(true), None, None));
    log(
        &mut tracker,
        &mut parser,
        "@60 DORMANT=0\n@60 190=1\n@60 685=1",
    );
    assert_eq!(board_flags(&tracker), (None, Some(true), Some(true)));
    log(
        &mut tracker,
        &mut parser,
        "@60 DORMANT=1\n@60 1518=0\n@60 TAUNT=0\n@60 LIFESTEAL=0",
    );
    assert_eq!(board_flags(&tracker), (None, None, None));

    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let row = tracker.opponent_row_details("EDR_840", Some(&query));
    assert!(row.later_summons.is_empty());
    assert_eq!(row.played_summons.len(), 1);
    let summon = &row.played_summons[0];
    assert_eq!(summon.card_id, "EDR_840t2");
    assert_eq!((summon.attack, summon.health), (Some(5), Some(5)));
}

#[test]
fn instant_multiverse_keeps_reused_summon_slots_only_from_the_final_timeline() {
    let source = "TIME_014";
    let mut tracker = tracker_with(vec![
        card(source, 119_688, "瞬时多重宇宙", 6, "SPELL"),
        card("JAIL_313", 126_111, "偷贩炼金师", 5, "MINION"),
        card("JAIL_890", 127_155, "被俘的纳斯雷兹姆", 10, "MINION"),
        card("TIME_601", 120_788, "拾箭龙鹰", 2, "MINION"),
        card("M_1", 126_503, "原有随从", 1, "MINION"),
    ]);
    let mut parser = begun(&mut tracker, "30:M_1:2:PLAY 40:TIME_014:2:HAND");
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: tracker.match_started_at().expect("active match"),
    };
    log(
        &mut tracker,
        &mut parser,
        concat!(
            "@40 CARDTYPE=SPELL\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n",
            ">PLAY 40 0\n@40 z=PLAY\n>POWER 40 0\n",
            "+60 JAIL_313\n:p=2\n:t=M\n:z=PLAY\n:CREATOR=40\n",
            ".\n@40 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION"
        ),
    );
    let preview = tracker.opponent_row_details(source, Some(&query));
    assert_eq!(preview.played_summons[0].card_id, "JAIL_313");

    log(
        &mut tracker,
        &mut parser,
        concat!(
            "@40 USED_REWIND=1\n>GAME_RESET 40 0\n@40 USED_REWIND=1\n.\n",
            ">PLAY 40 0\n@40 z=PLAY\n>POWER 40 0\n",
            "FULL_ENTITY - Updating [entityName=Original id=60 zone=PLAY zonePos=2 cardId=JAIL_313 player=2] CardID=JAIL_890\n",
            ":p=2\n:t=M\n:z=PLAY\n:ATK=6\n:HEALTH=12\n:CREATOR=40\n",
            "FULL_ENTITY - Updating [entityName=Captive id=60 zone=PLAY zonePos=2 cardId=JAIL_890 player=2] CardID=JAIL_890\n",
            ":p=2\n:t=M\n:z=PLAY\n:CREATOR=40\n",
            "FULL_ENTITY - Updating [entityName=Existing id=30 zone=PLAY zonePos=1 cardId=M_1 player=2] CardID=M_1\n",
            ":p=2\n:t=M\n:z=PLAY\n:CREATOR=40\n",
            "+62 TIME_601\n:p=2\n:t=M\n:z=PLAY\n:CREATOR=40\n",
            ".\n@40 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION"
        ),
    );
    let final_timeline = tracker.opponent_row_details(source, Some(&query));
    let summons: Vec<_> = final_timeline
        .played_summons
        .iter()
        .map(|face| face.card_id.as_str())
        .collect();
    assert_eq!(summons, ["JAIL_890", "TIME_601"]);
    assert!(final_timeline.earlier_play_summons.is_empty());
    let reused = &final_timeline.played_summons[0];
    assert_eq!((reused.attack, reused.health), (Some(6), Some(12)));
}

#[test]
fn spire_of_solitude_details_keep_each_summons_stats_at_creation() {
    let mut demon = card("JAIL_511t", 126476, "Shivarra Infiltrator", 1, "MINION");
    demon.attack = Some(1);
    demon.health = Some(1);
    let mut tracker = tracker_with(vec![
        card("JAIL_511", 126129, "Spire of Solitude", 5, "LOCATION"),
        demon,
    ]);
    let mut parser = begun(&mut tracker, "40:JAIL_511:2:HAND");
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: tracker.match_started_at().expect("active match"),
    };
    log(
        &mut tracker,
        &mut parser,
        concat!(
            "@40 CARDTYPE=LOCATION\n>PLAY 40 0\n@40 z=PLAY\n.\n",
            ">PLAY 40 0\n>POWER 40 0\n@40 LOCATION_ACTION_COOLDOWN=1\n",
            "+60 JAIL_511t\n:t=M\n:p=2\n:z=PLAY\n:ATK=6\n:HEALTH=6\n:CREATOR=40\n.\n.\n",
            "@60 ATK=9\n@60 HEALTH=9\n@40 LOCATION_ACTION_COOLDOWN=0\n",
            ">PLAY 40 0\n>POWER 40 0\n@40 LOCATION_ACTION_COOLDOWN=1\n",
            "+61 JAIL_511t\n:t=M\n:p=2\n:z=PLAY\n:ATK=3\n:CREATOR=40\n.\n.\n@61 HEALTH=7\n",
        ),
    );
    let row = tracker.opponent_row_details("JAIL_511", Some(&query));
    assert!(row.played_summons.is_empty());
    let stats = |card: &hm_contract::types::CardLiteVM| (card.attack, card.health);
    assert_eq!(row.later_summons.len(), 2);
    assert_eq!(stats(&row.later_summons[0]), (Some(6), Some(6)));
    assert_eq!(stats(&row.later_summons[1]), (Some(3), None));
}

#[test]
fn army_of_nzoth_shows_the_actual_resurrections_after_play() {
    let mut soldier = with_mechanic(
        card("CATA_580t", 127_082, "Soldier of Ragnaros", 1, "MINION"),
        "DEATHRATTLE",
    );
    soldier.attack = Some(2);
    soldier.health = Some(1);
    let mut tracker = tracker_with(vec![
        card("BE_017", 128_389, "N'Zoth, Dream's End", 15, "MINION"),
        with_mechanic(
            card("CAP_803", 127_064, "Lingering Spirit", 4, "MINION"),
            "DEATHRATTLE",
        ),
        soldier,
    ]);
    let mut parser = begun(&mut tracker, "40:BE_017:2:HAND");
    log(
        &mut tracker,
        &mut parser,
        concat!(
            "@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n",
            ">PLAY 40 0\n@40 z=PLAY\n.\n",
            "+50 CATA_580t\n:t=M\n:p=2\n:z=PLAY\n:ATK=8\n:HEALTH=4\n@50 z=GRAVEYARD\n",
            ">PLAY 40 0 0\n>POWER 40 0 0\n",
            "+60 CATA_580t\n:t=M\n:p=2\n:z=PLAY\n:ATK=2\n:HEALTH=1\n:CREATOR=40\n",
            "+61 CAP_803\n:t=M\n:p=2\n:z=PLAY\n:ATK=3\n:HEALTH=3\n:CREATOR=40\n",
            "+62 CATA_580t\n:t=M\n:p=1\n:z=PLAY\n:ATK=8\n:HEALTH=4\n:CREATOR=40\n",
            ".\n@40 ACTIVATABLE_MINION_ABILITY_USED_1=1\n.\n",
            "@60 ATK=5\n@60 HEALTH=7\n",
            ">PLAY 40 0 2\n>POWER 40 0 2\n",
            "+63 CAP_803\n:t=M\n:p=2\n:z=PLAY\n:CREATOR=40\n.\n.\n",
        ),
    );
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let row = tracker.opponent_row_details("BE_017", Some(&query));
    assert_eq!(
        row.later_summons
            .iter()
            .map(|card| (card.card_id.as_str(), card.attack, card.health))
            .collect::<Vec<_>>(),
        [
            ("CATA_580t", Some(2), Some(1)),
            ("CAP_803", Some(3), Some(3))
        ]
    );
    assert!(row.played_summons.is_empty());
    assert!(row.earlier_play_summons.is_empty());
}

#[test]
fn forged_creation_protocol_reads_the_same_remaining_minions_as_the_printed_spell() {
    let mut t = tracker_with(vec![
        card("TTN_430", 97_261, "Creation Protocol", 2, "SPELL"),
        card("TTN_430t", 97_264, "Forged Creation Protocol", 2, "SPELL"),
        card("TTN_484", 98_252, "False Disciple", 2, "MINION"),
        card("WW_384", 101_955, "Benevolent Banker", 3, "MINION"),
        card("TIME_037", 120_547, "Disciple of the Dove", 3, "MINION"),
    ]);
    start(&mut t);
    t.on_power(&PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_UNDERGROUND_ARENA".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    import_deck(&mut t, &[(98_252, 1), (101_955, 1), (120_547, 1), (201, 1)]);

    for id in ["TTN_430", "TTN_430t"] {
        let pool = t
            .dynamic_related_for(id, MatchSide::Me, None)
            .unwrap_or_else(|| panic!("{id} deck candidates"));
        let mut candidates = names(&pool);
        candidates.sort_unstable();
        assert_eq!(candidates, ["TIME_037", "TTN_484", "WW_384"], "{id}");
    }
    assert_eq!(t.deck.get(120_547).map(|entry| entry.remaining), Some(1));
}

#[test]
fn hand_pool_excludes_only_the_hovered_source_copy() {
    let mut t = tracker_with(vec![
        with_mechanic(
            card("LOOT_412", 45936, "狗头人幻术师", 5, "MINION"),
            "DEATHRATTLE",
        ),
        card("BE_017", 128389, "恩佐斯，梦境之末", 15, "MINION"),
    ]);
    let mut p = begun(&mut t, "73:LOOT_412:1:HAND 74:LOOT_412:1:DECK");
    let query = CardQueryContext {
        side: MatchSide::Me,
        entity_id: Some(73),
        match_started_at: t.match_started_at().expect("active match"),
    };
    let pool = |tracker: &Tracker| {
        tracker
            .card_related_context("LOOT_412", Some(&query))
            .dynamic
            .expect("hand candidate pool")
    };
    assert!(pool(&t).cards.is_empty());

    log(
        &mut t,
        &mut p,
        "@74 z=HAND\n+80 BE_017\n:t=M\n:p=1\n:z=HAND",
    );
    let mut candidates: Vec<_> = pool(&t).cards.into_iter().map(|c| c.card_id).collect();
    candidates.sort_unstable();
    assert_eq!(candidates, ["BE_017", "LOOT_412"]);

    log(&mut t, &mut p, "@74 z=PLAY");
    assert_eq!(names(&pool(&t)), ["BE_017"]);
}

/* ───────────────────────────── 断言 ───────────────────────────── */

/// `EX1_145`（预备）：`deckAffect { source: hand, costReduce, type: SPELL }`。
/// 手牌里有法术 → `affected` + `costReduce`；手牌为空 → 该卡没有抽牌池可退，隐藏。
#[test]
fn hand_affect_lists_matching_hand_cards() {
    let mut t = tracker();
    start(&mut t);
    assert!(
        t.dynamic_related("EX1_145").is_none(),
        "手牌里没有法术时整块隐藏，而不是显示空列表"
    );

    t.cs.my_hand.insert(11, "S_1".into());
    t.cs.my_hand.insert(12, "M_1".into());
    let vm = t.dynamic_related("EX1_145").expect("应出减费列表");
    assert_eq!(vm.kind, DynamicRelatedKind::Affected);
    assert_eq!(vm.affect_kind, Some(AffectKind::CostReduce));
    assert_eq!(names(&vm), vec!["S_1"], "只列法术，随从不受预备影响");
}

/// 手牌来源的加成类（`SW_315`）标出手牌来源，界面据此用“会加成的手牌”标题；
/// 减费类（`EX1_145`）不标，保留原措辞。
#[test]
fn hand_buff_blocks_carry_the_hand_pool_source() {
    let mut t = tracker();
    start(&mut t);
    t.cs.my_hand.insert(11, "S_1".into());
    t.cs.my_hand.insert(12, "M_1".into());
    let buff = t.dynamic_related("SW_315").expect("应出加成列表");
    assert_eq!(buff.affect_kind, Some(AffectKind::Buff));
    assert_eq!(names(&buff), vec!["M_1"]);
    assert_eq!(buff.pool_source, Some(PoolSource::Hand));
    let reduce = t.dynamic_related("EX1_145").expect("应出减费列表");
    assert_eq!(reduce.pool_source, None);
}

/// `card-support-questions.md` Q14：绿色拉法姆只加成手牌里的其他拉法姆（CardDefs 256589 标签 3928 的
/// 其余 10 张），另一张绿色拉法姆与普通随从都不列。
#[test]
fn green_rafaam_lists_other_rafaams_in_hand() {
    let mut t = tracker_with(vec![
        card("TIME_005", 980, "时空大盗拉法姆", 10, "MINION"),
        card("TIME_005t2", 981, "绿色拉法姆", 2, "MINION"),
        card("TIME_005t9t", 982, "拉法姆绵羊", 1, "MINION"),
    ]);
    start(&mut t);
    for (eid, id) in [
        (11, "TIME_005"),
        (12, "TIME_005t2"),
        (13, "TIME_005t9t"),
        (14, "M_1"),
    ] {
        t.cs.my_hand.insert(eid, id.into());
    }
    let vm = t.dynamic_related("TIME_005t2").expect("应出加成列表");
    assert_eq!(vm.affect_kind, Some(AffectKind::Buff));
    assert_eq!(vm.pool_source, Some(PoolSource::Hand));
    let mut got = names(&vm);
    got.sort_unstable();
    assert_eq!(got, vec!["TIME_005", "TIME_005t9t"]);
}

/// `card-support-questions.md` Q19：登山地图发现“本局没打出过的类型”的随从，与万灵节计数同一套最大匹配，
/// `ALL` 恒入池；打出的牌卡库查不到时整块不出。
#[test]
fn mountain_map_offers_minions_with_unplayed_types() {
    let typed = |id: &str, dbf: i64, races: &[&str]| CardData {
        races: Some(races.iter().map(|r| (*r).to_owned()).collect()),
        ..card(id, dbf, id, 3, "MINION")
    };
    let mut t = tracker_with(vec![
        typed("DM_1", 990, &["DRAGON", "MECHANICAL"]),
        typed("DR_1", 991, &["DRAGON"]),
        typed("BM_1", 992, &["BEAST", "MECHANICAL"]),
        typed("AL_1", 993, &["ALL"]),
    ]);
    start(&mut t);
    t.feed_power_events(
        &[PowerEvent::Hero {
            player_id: 1,
            hero_card_id: "HERO_08".into(),
            card_class: Some("MAGE".into()),
        }],
        false,
        true,
    );
    t.cs.played.mine.insert("DM_1".into(), 1);
    t.cs.played.mine.insert("DR_1".into(), 1);
    let vm = t.dynamic_related("TLC_464").expect("应出候选池");
    let mut got = names(&vm);
    got.sort_unstable();
    // 龙、机械都已确定：纯龙与龙机械不进池；野兽机械还差野兽，全类型恒入池，鱼人照常
    assert_eq!(got, vec!["AL_1", "BM_1", "MUR_1", "MUR_2"]);
    t.cs.played.mine.insert("NOPE".into(), 1);
    assert!(t.dynamic_related("TLC_464").is_none());
}

/// `card-support-questions.md` Q8：克罗米抽“本局使用过的牌的另一张复制”——只列牌库里还有、且本局打出过同名的牌，
/// 打出过但牌库里已没有的（例如生成来的）不列。
#[test]
fn chromie_lists_deck_cards_already_played() {
    let mut t = tracker();
    start(&mut t);
    import_deck(&mut t, &[(101, 2), (102, 1), (201, 1)]);
    t.cs.played.mine.insert("M_1".into(), 1);
    t.cs.played.mine.insert("GEN_1".into(), 1);
    let vm = t.dynamic_related("TIME_103").expect("应出抽牌池");
    assert_eq!(vm.kind, DynamicRelatedKind::Drawpool);
    assert_eq!(names(&vm), vec!["M_1"]);
}

/// `card-support-questions.md` Q8：维伦只触发本局使用过的其他德莱尼里有战吼或亡语的，没有这两种效果的不列。
#[test]
fn velen_lists_only_draenei_with_battlecry_or_deathrattle() {
    let draenei = |id: &str, dbf: i64| CardData {
        races: Some(vec!["DRAENEI".to_owned()]),
        ..card(id, dbf, id, 3, "MINION")
    };
    let mut t = tracker_with(vec![
        with_mechanic(draenei("DR_BC", 994), "BATTLECRY"),
        with_mechanic(draenei("DR_DR", 995), "DEATHRATTLE"),
        draenei("DR_NO", 996),
        with_mechanic(draenei("GDB_131", 997), "DEATHRATTLE"),
    ]);
    start(&mut t);
    for id in ["DR_BC", "DR_DR", "DR_NO", "GDB_131"] {
        t.cs.played.mine.insert(id.into(), 1);
    }
    let vm = t.dynamic_related("GDB_131").expect("应出候选池");
    let mut got = names(&vm);
    got.sort_unstable();
    assert_eq!(
        got,
        vec!["DR_BC", "DR_DR"],
        "排除维伦自己与没有战吼 / 亡语的德莱尼"
    );
}

/// 备牌区主人的类型没在 deckModel 里登记时，不知道备牌怎么取用，
/// 和卡组面板一样不列出。
#[test]
fn unregistered_sideboard_owner_lists_nothing() {
    let mut t = tracker();
    start(&mut t);
    let def = DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: vec![(102, 1)],
        sideboards: vec![SideboardCard {
            card: 101,
            owner: 102,
            count: 1,
        }],
    };
    let code = encode_deckstring(&def).expect("编码卡组码");
    t.set_active_deck(&code).expect("导入卡组码");
    assert!(t.dynamic_related("M_2").is_none());
}

/// `card-support-questions.md` Q16：范达尔·鹿盔只说牌库里的抉择牌受影响，不是减费也不是加成（界面标题“受影响的牌”）。
#[test]
fn fandral_lists_choose_one_cards_in_the_deck_as_affected() {
    let mut cards = deck_cards();
    cards.push(with_mechanic(
        card("CO_1", 970, "抉择牌", 2, "SPELL"),
        "CHOOSE_ONE",
    ));
    let mut t = Tracker::new(Box::new(tiny_db(cards)))
        .with_rules(Box::new(repo_rules()))
        .with_now(Box::new(|| 1_789_819_200_000));
    start(&mut t);
    import_deck(&mut t, &[(970, 2), (101, 2)]);
    let vm = t.dynamic_related("OG_044").expect("应出受影响的牌");
    assert_eq!(vm.kind, DynamicRelatedKind::Affected);
    assert_eq!(vm.affect_kind, None);
    assert_eq!(names(&vm), vec!["CO_1"]);
}

/// `card-support-questions.md` Q16：蒸汽清洁器摧毁牌库里不在起始套牌的牌。列出已知的洗入牌；身份隐藏的洗入牌确定也在其中，
/// 按背面朝上计数。
#[test]
fn steamcleaner_lists_shuffled_in_cards_and_counts_hidden_ones() {
    let mut t = tracker();
    start(&mut t);
    import_deck(&mut t, &[(101, 2)]);
    t.cs.created.insert("S_2".into(), 1);
    let vm = t.dynamic_related("REV_946").expect("应出受影响的牌");
    assert_eq!(vm.affect_kind, None);
    assert_eq!(names(&vm), vec!["S_2"]);
    assert_eq!(vm.unknown_count, None);
    t.cs.created.insert("?".into(), 1);
    let vm = t
        .dynamic_related("REV_946")
        .expect("隐藏的洗入牌确定受影响");
    assert_eq!(vm.unknown_count, Some(1));
}

/// 牌库里只有身份隐藏的洗入牌时，“受影响的牌”同抽牌池一样按背面朝上计数；一张洗入牌都没有时整块不出。
#[test]
fn steamcleaner_shows_only_hidden_shuffled_cards_face_down() {
    let mut t = tracker();
    start(&mut t);
    import_deck(&mut t, &[(101, 2)]);
    assert!(t.dynamic_related("REV_946").is_none(), "没有洗入牌");
    t.cs.created.insert("?".into(), 2);
    let vm = t
        .dynamic_related("REV_946")
        .expect("只有隐藏的洗入牌也确定受影响");
    assert_eq!(vm.kind, DynamicRelatedKind::Affected);
    assert!(vm.cards.is_empty());
    assert_eq!(vm.unknown_count, Some(2));
}

#[test]
fn steamcleaner_highlights_only_own_added_copies_of_a_shared_face() {
    use hm_contract::types::{
        DeckKnownSource,
        HighlightTargetZone::{AddedDeck, Deck},
    };

    let mut t = tracker_with(vec![card("REV_946", 209, "Steamcleaner", 5, "MINION")]);
    import_deck(&mut t, &[(101, 2), (209, 1)]);
    let mut p = begun(
        &mut t,
        "11:REV_946:1:HAND 20:M_1:1:DECK 21:M_1:1:HAND 40:M_2:1:PLAY",
    );
    t.note_deck_known(20, 1, "M_1", DeckKnownSource::Reveal, None);
    log(
        &mut t,
        &mut p,
        ">POWER 40 0\n+51 M_1\n:p=1\n:t=M\n:z=DECK\n:CREATOR=40\n.\n>POWER 40 0\n+52 M_1\n:p=2\n:t=M\n:z=DECK\n:CREATOR=40\n.\n@1 STEP=MAIN_ACTION",
    );

    let context = CardQueryContext {
        side: MatchSide::Me,
        entity_id: Some(11),
        match_started_at: t.match_started_at().unwrap(),
    };
    let detail = t.card_related_context("REV_946", Some(&context));
    assert_eq!(names(&detail.dynamic.unwrap()), ["M_1"]);
    let highlight = detail.highlight.unwrap();
    assert!(highlight.scoped_only);
    assert!(highlight.cards.is_empty());
    assert_eq!(
        highlight
            .targets
            .iter()
            .map(|target| (
                target.card_id.as_str(),
                target.side,
                target.zone,
                target.entity_id,
                target.known_deck_only,
            ))
            .collect::<Vec<_>>(),
        [
            ("M_1", MatchSide::Me, AddedDeck, None, false),
            ("M_1", MatchSide::Me, Deck, Some(51), true),
        ]
    );

    log(&mut t, &mut p, "@51 ZONE=GRAVEYARD");
    let detail = t.card_related_context("REV_946", Some(&context));
    assert!(detail.dynamic.is_none());
    let highlight = detail.highlight.unwrap();
    assert!(highlight.scoped_only);
    assert!(highlight.targets.is_empty());
}

fn tracker_with(extra: Vec<CardData>) -> Tracker {
    let mut cards = deck_cards();
    cards.extend(extra);
    Tracker::new(Box::new(tiny_db(cards)))
        .with_rules(Box::new(repo_rules()))
        .with_now(Box::new(|| 1_789_819_200_000))
}

/// `card-support-questions.md` Q14：始祖龟旅行者“抽一张其他嘲讽随从牌”，牌库里另一张始祖龟旅行者不算候选。
#[test]
fn tortollan_traveler_skips_its_own_copies() {
    let mut t = tracker_with(vec![
        with_mechanic(card("VAC_518", 971, "始祖龟旅行者", 3, "MINION"), "TAUNT"),
        with_mechanic(card("TAUNT_1", 972, "嘲讽随从", 2, "MINION"), "TAUNT"),
    ]);
    start(&mut t);
    import_deck(&mut t, &[(971, 2), (972, 1), (101, 1)]);
    let vm = t.dynamic_related("VAC_518").expect("应出抽牌池");
    assert_eq!(vm.kind, DynamicRelatedKind::Drawpool);
    assert_eq!(names(&vm), vec!["TAUNT_1"]);
}

/// `card-support-questions.md` Q14：巨型图腾埃索尔给“所有其他图腾”加成，牌库里的另一张埃索尔不列为受影响。
#[test]
fn eysor_buffs_other_totems_but_not_its_own_copies() {
    let mut t = tracker_with(vec![
        with_race(card("DMF_709", 974, "巨型图腾埃索尔", 4, "MINION"), "TOTEM"),
        with_race(card("TOTEM_1", 975, "图腾随从", 2, "MINION"), "TOTEM"),
    ]);
    start(&mut t);
    import_deck(&mut t, &[(974, 2), (975, 1), (101, 1)]);
    let vm = t.dynamic_related("DMF_709").expect("应出受影响的牌");
    assert_eq!(vm.kind, DynamicRelatedKind::Affected);
    assert_eq!(vm.affect_kind, Some(AffectKind::Buff));
    assert_eq!(names(&vm), vec!["TOTEM_1"]);
}

/// `card-support-questions.md` Q14：追踪术“从你的牌库中发现一张牌”没有限定词，牌库里的另一张追踪术照常算候选。
#[test]
fn tracking_can_find_its_own_copy() {
    let mut t = tracker_with(vec![with_class(
        card("DS1_184", 973, "追踪术", 1, "SPELL"),
        "HUNTER",
    )]);
    start(&mut t);
    import_deck(&mut t, &[(973, 2), (101, 1)]);
    let vm = t.dynamic_related("DS1_184").expect("应出牌库发现池");
    assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
    let got = names(&vm);
    assert!(got.contains(&"DS1_184"), "{got:?}");
    assert!(got.contains(&"M_1"), "{got:?}");
}

/// 条件区块列出的牌，按 id 排序（同费牌按卡名定序，与本测试无关）。空列表的标题直接写“条件已满足”。
fn condition(t: &Tracker, id: &str) -> Option<Vec<String>> {
    t.deck_condition_for(id, MatchSide::Me).map(|vm| {
        assert_eq!(vm.kind, DynamicRelatedKind::Drawpool, "{id}");
        let want = if vm.cards.is_empty() {
            "pop.conditionMet"
        } else {
            "pop.conditionBlockers"
        };
        assert_eq!(vm.title_key.as_deref(), Some(want), "{id}");
        let mut ids: Vec<String> = vm.cards.into_iter().map(|c| c.card_id).collect();
        ids.sort();
        ids
    })
}

/// `card-support-questions.md` Q16：绵延传承“如果你的牌库里没有随从牌”——列出牌库里的随从；一张不剩就是空列表（条件已满足）；
/// 牌库里有身份隐藏的牌时拿不准，整块不出；对手的牌不看。
#[test]
fn lasting_legacy_lists_the_minions_keeping_its_condition_unmet() {
    let mut t = tracker();
    start(&mut t);
    import_deck(&mut t, &[(101, 2), (102, 1), (201, 1)]);
    assert_eq!(
        condition(&t, "TIME_449"),
        Some(vec!["M_1".into(), "M_2".into()])
    );
    assert!(
        t.dynamic_related("TIME_449").is_none(),
        "条件区块不占原有区块的位置"
    );
    let query = CardQueryContext {
        side: MatchSide::Me,
        entity_id: None,
        match_started_at: t.match_started_at().expect("对局已开始"),
    };
    let detail = t.card_related_context("TIME_449", Some(&query));
    assert_eq!(
        detail.condition.and_then(|c| c.title_key).as_deref(),
        Some("pop.conditionBlockers"),
        "条件区块随卡面详情给出（H-7：宿主给标题键）"
    );
    assert!(t.deck_condition_for("TIME_449", MatchSide::Opp).is_none());
    let mut t = tracker();
    start(&mut t);
    import_deck(&mut t, &[(201, 2)]);
    assert_eq!(condition(&t, "TIME_449"), Some(Vec::new()));
    t.cs.created.insert("?".into(), 1);
    assert_eq!(condition(&t, "TIME_449"), None);
}

#[test]
fn yogg_box_filters_at_five_only_when_the_deck_has_no_minions() {
    let mut t = tracker_with(vec![
        card("TOY_372", 103_270, "Yogg in the Box", 7, "SPELL"),
        card("S_FOUR", 61_010, "Four", 4, "SPELL"),
        card("S_FIVE", 61_011, "Five", 5, "SPELL"),
    ]);
    start(&mut t);
    let assert_pool = |t: &Tracker, has_four| {
        let pool = t.dynamic_related("TOY_372").expect("Yogg's spell pool");
        assert_eq!(names(&pool).contains(&"S_FOUR"), has_four);
        assert!(names(&pool).contains(&"S_FIVE"));
        assert!(!names(&pool).contains(&"TOY_372"));
    };
    assert_pool(&t, true);
    import_deck(&mut t, &[(101, 1), (201, 1)]);
    assert_pool(&t, true);
    import_deck(&mut t, &[(201, 2)]);
    assert_pool(&t, false);
    t.cs.created.insert("M_1".into(), 1);
    assert_pool(&t, true);
    t.cs.created.shift_remove("M_1");
    t.cs.created.insert("?".into(), 1);
    assert_pool(&t, true);
}

#[test]
fn yogg_box_played_row_keeps_the_deck_condition_at_that_cast() {
    let mut t = tracker_with(vec![
        card("TOY_372", 103_270, "Yogg in the Box", 7, "SPELL"),
        card("S_FOUR", 61_010, "Four", 4, "SPELL"),
        card("S_FIVE", 61_011, "Five", 5, "SPELL"),
    ]);
    let mut p = begun(&mut t, "30:TOY_372:2:HAND 31:TOY_372:2:HAND");
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: t.match_started_at().expect("active game"),
    };
    let assert_pool = |t: &Tracker, has_four, step| {
        let pool = t
            .opponent_row_details("TOY_372", Some(&query))
            .dynamic
            .expect("Yogg's spell pool on the played row");
        assert_eq!(names(&pool).contains(&"S_FOUR"), has_four, "{step}");
        assert!(names(&pool).contains(&"S_FIVE"));
    };
    let preview_has_four = |t: &Tracker| {
        let preview = t
            .dynamic_related_for("TOY_372", MatchSide::Opp, None)
            .expect("Yogg's spell pool for the current deck");
        names(&preview).contains(&"S_FOUR")
    };
    log(
        &mut t,
        &mut p,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+40 S_1\n:t=S\n:p=2\n:z=DECK",
    );
    assert!(!preview_has_four(&t), "deck publicly known");
    log(
        &mut t,
        &mut p,
        "@30 CARDTYPE=SPELL\n>PLAY 30 0\n@30 z=GRAVEYARD\n>POWER 30 0\n\
         +41 M_1\n:t=M\n:p=2\n:z=DECK\n.\n.",
    );
    assert!(preview_has_four(&t), "minion entered during the first cast");
    assert_pool(&t, false, "first cast used the prior deck");
    log(
        &mut t,
        &mut p,
        "@31 CARDTYPE=SPELL\n>PLAY 31 0\n@31 z=GRAVEYARD\n>POWER 31 0\n.\n.",
    );
    assert_pool(&t, true, "second cast with a minion");
    log(&mut t, &mut p, "~41 M_1\n:t=M\n:p=2\n:z=HAND");
    assert!(!preview_has_four(&t), "minion left after the second cast");
    assert_pool(&t, true, "minion drawn after second cast");
}

#[test]
fn apexis_blast_omits_summon_candidates_when_a_deck_minion_is_known() {
    let mut t = tracker_with(vec![
        card("BT_291", 57_217, "Apexis Blast", 5, "SPELL"),
        card("M_FIVE", 61_012, "Five", 5, "MINION"),
    ]);
    let mut p = begun(&mut t, "30:BT_291:2:HAND");
    let preview = |t: &Tracker, side| {
        t.dynamic_related_for("BT_291", side, None).map(|pool| {
            pool.cards
                .into_iter()
                .map(|card| card.card_id)
                .collect::<Vec<_>>()
        })
    };
    let candidates = preview(&t, MatchSide::Me).expect("possible summon pool for an unknown deck");
    assert!(candidates.iter().any(|id| id == "M_FIVE"));
    import_deck(&mut t, &[(101, 1), (201, 1)]);
    t.feed_power_events(
        &[PowerEvent::Counts {
            hand: IndexMap::new(),
            deck: IndexMap::from([("1".to_owned(), 2)]),
        }],
        false,
        true,
    );
    assert!(
        preview(&t, MatchSide::Me).is_none(),
        "a minion is in the imported deck"
    );
    import_deck(&mut t, &[(201, 2)]);
    assert_eq!(preview(&t, MatchSide::Me), Some(candidates.clone()));

    log(
        &mut t,
        &mut p,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+41 M_1\n:t=M\n:p=2\n:z=DECK",
    );
    assert!(
        preview(&t, MatchSide::Opp).is_none(),
        "a minion is visible in the opposing deck"
    );
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: t.match_started_at().expect("active game"),
    };
    log(
        &mut t,
        &mut p,
        "@30 CARDTYPE=SPELL\n>PLAY 30 0\n@30 z=GRAVEYARD\n>POWER 30 0\n.\n.\n@41 z=HAND",
    );
    assert_eq!(preview(&t, MatchSide::Opp), Some(candidates));
    let old_cast = t.opponent_row_details("BT_291", Some(&query));
    assert_eq!(old_cast.query_side, Some(MatchSide::Opp));
    assert!(old_cast.dynamic.is_none());
}

#[test]
fn dragonqueen_candidates_use_duplicates_at_the_time_of_play() {
    let mut t = tracker_with(vec![
        with_race(
            card("DRG_089", 55_441, "Dragonqueen Alexstrasza", 9, "MINION"),
            "DRAGON",
        ),
        with_race(card("DRAGON", 61_013, "Dragon", 4, "MINION"), "DRAGON"),
    ]);
    let mut p = begun(&mut t, "30:DRG_089:2:HAND 31:DRG_089:2:HAND");
    let preview = |t: &Tracker, side| t.dynamic_related_for("DRG_089", side, None);
    let mine = preview(&t, MatchSide::Me).expect("possible Dragons from an unknown deck");
    assert_eq!(names(&mine), vec!["DRAGON"]);
    import_deck(&mut t, &[(101, 2)]);
    t.feed_power_events(
        &[PowerEvent::Counts {
            hand: IndexMap::new(),
            deck: IndexMap::from([("1".to_owned(), 2)]),
        }],
        false,
        true,
    );
    assert!(preview(&t, MatchSide::Me).is_none());
    t.feed_power_events(
        &[PowerEvent::Counts {
            hand: IndexMap::new(),
            deck: IndexMap::from([("1".to_owned(), 1)]),
        }],
        false,
        true,
    );
    assert!(
        preview(&t, MatchSide::Me).is_some(),
        "two modeled copies cannot fit into the one observed slot"
    );

    log(
        &mut t,
        &mut p,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
         +40 M_1\n:t=M\n:p=2\n:z=DECK\n+41 M_1\n:t=M\n:p=2\n:z=DECK",
    );
    assert!(preview(&t, MatchSide::Opp).is_none());
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: t.match_started_at().expect("active game"),
    };
    let played = |t: &Tracker| t.opponent_row_details("DRG_089", Some(&query));
    log(
        &mut t,
        &mut p,
        ">PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n.\n.\n~41 M_1\n:t=M\n:p=2\n:z=HAND",
    );
    assert_eq!(
        names(&preview(&t, MatchSide::Opp).expect("one duplicate was drawn")),
        vec!["DRAGON"]
    );
    assert_eq!(played(&t).query_side, Some(MatchSide::Opp));
    assert!(played(&t).dynamic.is_none());

    log(
        &mut t,
        &mut p,
        ">PLAY 31 0\n@31 z=PLAY\n>POWER 31 0\n.\n.\n\
         +42 M_1\n:t=M\n:p=2\n:z=DECK",
    );
    assert!(preview(&t, MatchSide::Opp).is_none());
    assert_eq!(
        names(
            &played(&t)
                .dynamic
                .expect("second play used the previous deck")
        ),
        vec!["DRAGON"]
    );
}

/// `card-support-questions.md` Q16 延伸：雷诺按“有两张及以上”列出（洗入的同名牌也算），黑猫列出偶数费的牌，
/// 大主教伊瑞尔列出中立牌，多职业牌按职业牌算、不列（`card-support-questions.md` Q23 甲）。
#[test]
fn deck_conditions_cover_duplicates_parity_and_neutrals() {
    let tri_class = with_classes(
        card("CFM_321", 980, "三职业牌", 2, "MINION"),
        Some("NEUTRAL"),
        &["HUNTER", "PALADIN", "WARRIOR"],
    );
    let mut t = tracker_with(vec![tri_class]);
    start(&mut t);
    import_deck(&mut t, &[(101, 2), (102, 1), (201, 1), (303, 1)]);
    assert_eq!(condition(&t, "CORE_LOE_011"), Some(vec!["M_1".into()]));
    t.cs.created.insert("S_1".into(), 1);
    assert_eq!(
        condition(&t, "LOE_011"),
        Some(vec!["M_1".into(), "S_1".into()])
    );
    assert_eq!(
        condition(&t, "GIL_838"),
        Some(vec!["M_2".into(), "N_1".into(), "S_1".into()])
    );
    assert_eq!(condition(&t, "DMF_241"), Some(vec!["N_1".into()]));
    let mut t = tracker_with(vec![with_classes(
        card("CFM_321", 980, "三职业牌", 2, "MINION"),
        Some("NEUTRAL"),
        &["HUNTER", "PALADIN", "WARRIOR"],
    )]);
    start(&mut t);
    import_deck(&mut t, &[(303, 1), (980, 1)]);
    assert_eq!(
        condition(&t, "DMF_241"),
        Some(vec!["N_1".into()]),
        "三职业牌按职业牌算"
    );
    assert_eq!(
        condition(&t, "TIME_449"),
        Some(vec!["CFM_321".into(), "N_1".into()])
    );
}

/// `card-support-questions.md` Q16：乐坛灾星玛加萨列出抽到后会留在手里的牌（法术会交给对手）。
#[test]
fn magatha_lists_the_non_spells_you_keep() {
    let mut t = tracker_with(vec![card("WPN_1", 981, "武器", 3, "WEAPON")]);
    start(&mut t);
    import_deck(&mut t, &[(101, 1), (201, 2), (981, 1)]);
    let vm = t.dynamic_related("JAM_036").expect("应出牌库清单");
    assert_eq!(vm.kind, DynamicRelatedKind::Drawpool);
    assert_eq!(vm.title_key.as_deref(), Some("pop.keptAfterDraw"));
    assert_eq!(names(&vm), vec!["M_1", "WPN_1"]);
}

/// `card-support-questions.md` Q16：克洛诺戈尔分两支——你抽走费用最高的两张（同费的 B、C 都可能），对手再抽走最低的两张。
#[test]
fn chronogor_shows_your_draws_and_your_opponents() {
    let mut t = tracker_with(vec![
        card("CH_A", 982, "Ten", 10, "MINION"),
        card("CH_B", 983, "Eight A", 8, "MINION"),
        card("CH_C", 984, "Eight B", 8, "SPELL"),
        card("CH_E", 985, "Three", 3, "SPELL"),
    ]);
    start(&mut t);
    import_deck(&mut t, &[(982, 1), (983, 1), (984, 1), (101, 2), (985, 1)]);
    let vm = t.dynamic_related("TIME_032").expect("应出牌库清单");
    assert_eq!(vm.kind, DynamicRelatedKind::Drawpool);
    assert_eq!(vm.title_key, None);
    let branches = vm.branches.as_deref().expect("两支");
    let got: Vec<(&str, Vec<&str>)> = branches
        .iter()
        .map(|b| {
            (
                b.label.as_str(),
                b.cards.iter().map(|c| c.card_id.as_str()).collect(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("selfDraws", vec!["CH_B", "CH_C", "CH_A"]),
            ("oppDraws", vec!["M_1"]),
        ]
    );
    assert_eq!(
        names(&vm),
        vec!["CH_B", "CH_C", "CH_A"],
        "没有分支渲染时先显示你抽的"
    );
}

/// 菲兹尔打出前的快照预览，手牌里有身份为空的实体时整块不出，不把少掉的列表当成完整快照。
#[test]
fn fizzle_preview_hides_while_a_hand_card_is_unknown() {
    let mut t = tracker();
    start(&mut t);
    t.cs.my_hand.insert(11, "S_1".into());
    t.cs.my_hand.insert(12, "ETC_113".into());
    let vm = t.dynamic_related("ETC_113").expect("快照预览");
    assert_eq!(names(&vm), vec!["S_1"]);
    t.cs.my_hand.insert(13, String::new());
    assert!(t.dynamic_related("ETC_113").is_none());
}

/// 苔丝重放其他职业的牌，卡库查不到职业的已打出牌拿不准，整块不出。
#[test]
fn tess_hides_while_a_played_card_has_no_class() {
    let mut t = tracker();
    start(&mut t);
    t.feed_power_events(
        &[PowerEvent::Hero {
            player_id: 1,
            hero_card_id: "HERO_08".into(),
            card_class: Some("MAGE".into()),
        }],
        false,
        true,
    );
    t.cs.played.mine.insert("P_1".into(), 1);
    let vm = t.dynamic_related("GIL_598").expect("苔丝的重放池");
    assert_eq!(names(&vm), vec!["P_1"]);
    assert_eq!(vm.unknown_count, None);
    t.cs.played.mine.insert("NOT_IN_DB".into(), 1);
    assert!(t.dynamic_related("GIL_598").is_none());
}

/// `LOOT_211`：只有抽牌池规则 `{ type: MINION }`。
/// 没导入卡组 → 隐藏（不猜牌库内容）；导入后列出 `remaining > 0` 的随从。
#[test]
fn draw_pool_needs_an_imported_deck() {
    let mut t = tracker();
    start(&mut t);
    assert!(
        t.dynamic_related("LOOT_211").is_none(),
        "没有卡组时抽牌池隐藏"
    );

    import_deck(&mut t, &[(101, 2), (102, 1), (201, 2)]);
    let vm = t.dynamic_related("LOOT_211").expect("应出抽牌池");
    assert_eq!(vm.kind, DynamicRelatedKind::Drawpool);
    assert_eq!(vm.affect_kind, None, "这张卡没有减费规则");
    assert_eq!(names(&vm), vec!["M_1", "M_2"], "按费用升序，法术不进池");

    // 255026：附加抽牌分支也须出现；光环是 PALADIN_AURA 标记的法术，
    // HSJSON 不把它列为 AURA mechanic，不能误收常驻光环随从。
    let mut cards = deck_cards();
    let mut pirate = card("PIRATE", 10001, "海盗", 2, "MINION");
    pirate.races = Some(vec!["PIRATE".into()]);
    let mut elemental = card("ELEMENTAL", 10002, "元素", 3, "MINION");
    elemental.races = Some(vec!["ELEMENTAL".into()]);
    cards.extend([
        pirate,
        elemental,
        card("WEAPON", 10003, "武器", 2, "WEAPON"),
        with_mechanic(
            card("SHIELD", 10004, "圣盾随从", 1, "MINION"),
            "DIVINE_SHIELD",
        ),
        with_mechanic(
            card("MINION_AURA", 10005, "常驻光环随从", 4, "MINION"),
            "AURA",
        ),
        card("TTN_908", 96917, "十字军光环", 4, "SPELL"),
        card("YOP_011t", 95401, "审判圣契", 7, "WEAPON"),
    ]);
    let mut t = Tracker::new(Box::new(tiny_db(cards))).with_rules(Box::new(repo_rules()));
    start(&mut t);
    import_deck(
        &mut t,
        &[
            (10001, 1),
            (10002, 1),
            (10003, 1),
            (10004, 1),
            (10005, 1),
            (96917, 1),
            (95401, 1),
            (201, 1),
        ],
    );
    for (query, included, excluded) in [
        (
            "TRL_124",
            vec!["PIRATE", "WEAPON"],
            vec!["ELEMENTAL", "S_1"],
        ),
        ("TOY_352", vec!["ELEMENTAL", "S_1"], vec!["WEAPON"]),
        ("WC_005", vec!["ELEMENTAL", "S_1"], vec!["PIRATE", "WEAPON"]),
        ("DMF_515", vec!["PIRATE", "S_1"], vec!["WEAPON"]),
        (
            "TOY_882",
            vec!["SHIELD", "TTN_908"],
            vec!["MINION_AURA", "S_1"],
        ),
        ("GDB_728", vec!["YOP_011t"], vec!["WEAPON", "S_1"]),
    ] {
        let vm = t.dynamic_related(query).expect("已导入牌库应给出候选");
        assert_eq!(vm.kind, DynamicRelatedKind::Drawpool);
        let ids = names(&vm);
        for id in included {
            assert!(ids.contains(&id), "{query} 遗漏 {id}");
        }
        for id in excluded {
            assert!(!ids.contains(&id), "{query} 误收 {id}");
        }
    }
}

/// `DAL_752`：同时有 `drawPool { type: MINION }` 与
/// `deckAffect { source: deck, costReduce, type: MINION }`。
/// 抽牌池优先并附带 affectKind，不分别生成两个重复区块。
#[test]
fn deck_affect_rides_on_the_draw_pool_block() {
    let mut t = tracker();
    start(&mut t);
    import_deck(&mut t, &[(101, 2), (201, 2)]);
    let vm = t.dynamic_related("DAL_752").expect("应出抽牌池");
    assert_eq!(vm.kind, DynamicRelatedKind::Drawpool);
    assert_eq!(
        vm.affect_kind,
        Some(AffectKind::CostReduce),
        "抽牌池块上要带减费标记"
    );
    assert_eq!(names(&vm), vec!["M_1"]);
}

/// `AV_207`：`genPool { source: died, anyClass, type: MINION, mechanic: DEATHRATTLE }`。
/// 我方墓地里的亡语随从进池，普通随从不进；带费用分桶与 `poolSource`。
#[test]
fn gen_pool_reads_the_graveyard() {
    let mut t = tracker();
    let mut p = begun(&mut t, "21:M_DR:1:PLAY 22:M_1:1:PLAY");
    assert!(
        t.dynamic_related("AV_207")
            .is_some_and(|vm| vm.cards.is_empty()),
        "墓地为空时仍是 genpool 块（只是空池），不隐藏"
    );

    log(&mut t, &mut p, "@21 z=GRAVEYARD\n@22 z=GRAVEYARD");
    let vm = t.dynamic_related("AV_207").expect("应出生成池");
    assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
    assert_eq!(vm.pool_source, Some(PoolSource::Died));
    assert_eq!(names(&vm), vec!["M_DR"], "只有亡语随从进复活池");
}

#[test]
fn imp_formants_keep_shuffle_and_cross_side_draw_summon_on_their_source() {
    let mut tracker = tracker_with(vec![
        card("CAP_404", 127058, "Harsh Sentence", 2, "SPELL"),
        card("CAP_400t2t", 127024, "Imp-formant", 3, "MINION"),
    ]);
    let mut parser = begun(&mut tracker, "30:CAP_404:2:HAND 31:CAP_404:2:HAND");
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    log(
        &mut tracker,
        &mut parser,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@30 CARDTYPE=SPELL\n\
         >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
         +40 CAP_400t2t\n:p=2\n:t=M\n:z=SETASIDE\n:CREATOR=30\n:CREATOR_DBID=127058\n\
         @40 CONTROLLER=1\n@40 z=DECK\n\
         +41 CAP_400t2t\n:p=1\n:t=M\n:z=SETASIDE\n:CREATOR=30\n:CREATOR_DBID=127058\n@41 z=DECK\n\
         +42 CAP_400t2t\n:p=1\n:t=M\n:z=SETASIDE\n:CREATOR=30\n:CREATOR_DBID=127051\n@42 z=DECK\n\
         .\n@30 z=GRAVEYARD\n.",
    );
    let row = tracker.opponent_row_details("CAP_404", Some(&query));
    assert_eq!(row.discover_shuffled.len(), 2);
    assert!(row.later_summons.is_empty());
    for entity in [40, 41] {
        let entry = &tracker.cs.history.deck_known.mine[&entity];
        assert_eq!(entry.card_id, "CAP_400t2t");
        assert_eq!(entry.position, None);
    }
    log(
        &mut tracker,
        &mut parser,
        "@40 z=HAND\n>TRIGGER 40 0 SUMMONED_WHEN_DRAWN\n@40 z=SETASIDE\n\
         +50 CAP_400t2t\n:p=2\n:t=M\n:z=PLAY\n:ATK=5\n:HEALTH=5\n:CREATOR=40\n:CREATOR_DBID=127024\n.\n\
         @41 z=HAND\n>TRIGGER 41 0 DEATHRATTLE\n@41 z=SETASIDE\n\
         +51 CAP_400t2t\n:p=2\n:t=M\n:z=PLAY\n:CREATOR=41\n:CREATOR_DBID=127024\n.\n\
         @42 z=HAND\n>TRIGGER 42 0 SUMMONED_WHEN_DRAWN\n@42 z=SETASIDE\n\
         +52 CAP_400t2t\n:p=2\n:t=M\n:z=PLAY\n:CREATOR=42\n:CREATOR_DBID=127024\n.",
    );
    let row = tracker.opponent_row_details("CAP_404", Some(&query));
    let summons: Vec<_> = row
        .later_summons
        .iter()
        .map(|c| c.card_id.as_str())
        .collect();
    assert_eq!(summons, ["CAP_400t2t"]);
    assert_eq!(
        (row.later_summons[0].attack, row.later_summons[0].health),
        (Some(5), Some(5))
    );
    assert!(row.played_summons.is_empty());
    log(
        &mut tracker,
        &mut parser,
        "@31 CARDTYPE=SPELL\n>PLAY 31 0\n@31 z=GRAVEYARD\n.",
    );
    let row = tracker.opponent_row_details("CAP_404", Some(&query));
    assert!(row.discover_shuffled.is_empty());
    assert_eq!(row.earlier_discover_shuffled.len(), 2);
    assert_eq!(row.later_summons.len(), 1);
}

#[test]
fn scramble_for_gear_links_five_copies_and_drawn_casts_to_the_original_play() {
    let mut tracker = tracker_with(vec![
        card("JAIL_386", 125893, "Scramble for Gear", 1, "SPELL"),
        card("JAIL_386t", 127174, "Found Gear!", 1, "SPELL"),
    ]);
    let mut parser = begun(&mut tracker, "30:JAIL_386:2:HAND");
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let mut play = String::from(
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@30 CARDTYPE=SPELL\n\
         >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n",
    );
    for copy in 40..45 {
        play.push_str(&format!(
            "+{copy} JAIL_386t\n:p=2\n:t=S\n:z=DECK\n:CREATOR=30\n:CASTS_WHEN_DRAWN=1\n"
        ));
    }
    play.push_str(".\n@30 z=GRAVEYARD\n.");
    log(&mut tracker, &mut parser, &play);
    let row = tracker.opponent_row_details("JAIL_386", Some(&query));
    assert_eq!(row.played_reveals.len(), 5);
    assert!(row.deck_casts.is_empty());
    log(
        &mut tracker,
        &mut parser,
        "@40 z=HAND\n>TRIGGER 40 0 CASTS_WHEN_DRAWN\n@40 z=GRAVEYARD\n.\n\
         @42 z=HAND\n>TRIGGER 42 0 CASTS_WHEN_DRAWN\n@42 z=GRAVEYARD\n.",
    );
    let row = tracker.opponent_row_details("JAIL_386", Some(&query));
    assert_eq!(row.played_reveals.len(), 5);
    assert_eq!(row.deck_casts.len(), 2);
    assert!(row
        .deck_casts
        .iter()
        .all(|card| card.card_id == "JAIL_386t"));
}

#[test]
fn harsh_sentence_surfaces_the_tax_on_the_other_players_side() {
    use hm_contract::types::EffectKind;

    let mut tracker = tracker_with(vec![
        card("CAP_404", 127058, "Harsh Sentence", 2, "SPELL"),
        card("CAP_404e", 127059, "Harshing My Vibe", 0, "ENCHANTMENT"),
    ]);
    let mut parser = begun(&mut tracker, "30:CAP_404:1:HAND 31:CAP_404:2:HAND");
    assert!(tracker.effects_vm().is_none());
    log(
        &mut tracker,
        &mut parser,
        concat!(
            "+40 CAP_404e\n:p=1\n:t=ENCHANTMENT\n:z=PLAY\n:ATTACHED=3\n:CREATOR=30\n",
            "+41 CAP_404e\n:p=2\n:t=ENCHANTMENT\n:z=PLAY\n:ATTACHED=2\n:CREATOR=31\n",
            "@1 STEP=MAIN_ACTION",
        ),
    );
    let both = tracker.effects_vm().unwrap();
    for side in [&both.mine, &both.opp] {
        assert_eq!(side.len(), 1);
        assert_eq!(side[0].kind, EffectKind::Temporary);
        assert_eq!(side[0].card_id, "CAP_404");
    }
    log(&mut tracker, &mut parser, "@41 z=GRAVEYARD");
    let after_expiry = tracker.effects_vm().unwrap();
    assert!(after_expiry.mine.is_empty());
    assert_eq!(after_expiry.opp[0].card_id, "CAP_404");
    log(&mut tracker, &mut parser, "@40 z=GRAVEYARD");
    assert!(tracker.effects_vm().is_none());
}

#[test]
fn tome_translator_history_shows_only_the_form_decoded_by_that_play() {
    let source = "BE_327";
    let mut tracker = tracker_with(vec![
        card(source, 129235, "Tome Translator", 4, "MINION"),
        card("BE_327t", 129236, "Tome Translator", 4, "MINION"),
        card("BE_327t2", 129237, "Tome Translator", 4, "MINION"),
        card("BE_572", 130567, "Tol'vir Vanguard", 2, "MINION"),
    ]);
    let mut parser = begun(&mut tracker, "30:BE_327:2:HAND 31:BE_327:2:HAND");
    log(
        &mut tracker,
        &mut parser,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
         @30 CARDTYPE=MINION\n>PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
         +40 BE_572\n:p=2\n:t=M\n:z=PLAY\n:CREATOR=30\n:CREATOR_DBID=129235\n\
         !30 BE_327t\n:t=M\n:z=PLAY\n.\n.",
    );
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let row = tracker.opponent_row_details(source, Some(&query));
    let decoded = row.dynamic.unwrap();
    assert_eq!(
        decoded.title_key.as_deref(),
        Some("pop.pool_handTransformRevealed")
    );
    assert_eq!(names(&decoded), ["BE_327t"]);
    assert!(row.suppress_static_tokens);
    assert_eq!(row.played_summons[0].card_id, "BE_572");

    log(
        &mut tracker,
        &mut parser,
        "@31 CARDTYPE=MINION\n>PLAY 31 0\n@31 z=PLAY\n.\n\
         >POWER 31 0\n!31 BE_327t2\n:t=M\n:z=PLAY\n.",
    );
    let row = tracker.opponent_row_details(source, Some(&query));
    assert!(row.dynamic.is_none());
    assert!(!row.suppress_static_tokens);
    assert!(row.played_summons.is_empty());
    assert_eq!(row.earlier_play_summons[0].card_id, "BE_572");
}

#[test]
fn azure_oathstone_keeps_each_friendly_dragon_that_died() {
    let mut tracker = tracker_with(vec![
        card("TIME_852t3", 119525, "Azure Oathstone", 8, "SPELL"),
        with_race(card("TEST_DRAGON", 140101, "Dragon", 4, "MINION"), "DRAGON"),
        with_race(
            card("TEST_OTHER_DRAGON", 140102, "Other Dragon", 6, "MINION"),
            "DRAGON",
        ),
    ]);
    let mut parser = begun(
        &mut tracker,
        "20:TEST_DRAGON:1:PLAY 21:TEST_DRAGON:1:PLAY 22:TEST_OTHER_DRAGON:2:PLAY \
         23:TEST_OTHER_DRAGON:1:PLAY 24:M_1:1:PLAY 25:TEST_OTHER_DRAGON:1:HAND",
    );
    log(&mut tracker, &mut parser, "@20 z=GRAVEYARD\n@21 z=GRAVEYARD\n@22 z=GRAVEYARD\n@23 z=HAND\n@24 z=GRAVEYARD\n@25 z=GRAVEYARD");

    for (side, expected) in [
        (MatchSide::Me, &["TEST_DRAGON", "TEST_DRAGON"][..]),
        (MatchSide::Opp, &["TEST_OTHER_DRAGON"][..]),
    ] {
        let pool = tracker
            .dynamic_related_for("TIME_852t3", side, None)
            .unwrap();
        assert_eq!(pool.pool_source, Some(PoolSource::Died));
        assert_eq!(names(&pool), expected);
    }
}

#[test]
fn azure_oathstone_keeps_its_cast_pool_and_observed_revives_separate() {
    let source = "TIME_852t3";
    let mut tracker = tracker_with(vec![
        card(source, 119525, "Azure Oathstone", 8, "SPELL"),
        with_race(card("TEST_DRAGON", 140101, "Dragon", 4, "MINION"), "DRAGON"),
        with_race(
            card("TEST_LATE_DRAGON", 140102, "Late Dragon", 6, "MINION"),
            "DRAGON",
        ),
    ]);
    let mut parser = begun(
        &mut tracker,
        "20:TEST_DRAGON:2:PLAY 21:TEST_DRAGON:2:PLAY 22:TEST_LATE_DRAGON:2:PLAY \
         30:TIME_852t3:2:HAND 31:TIME_852t3:2:HAND",
    );
    log(&mut tracker, &mut parser, "@20 z=GRAVEYARD\n@21 z=GRAVEYARD\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@30 CARDTYPE=SPELL");
    log(
        &mut tracker,
        &mut parser,
        ">PLAY 30 0\n@30 z=GRAVEYARD\n>POWER 30 0\n+40 TEST_DRAGON\n:t=M\n:p=2\n:z=PLAY\n:CREATOR=30\n:CREATOR_DBID=119525\n.\n.",
    );
    log(&mut tracker, &mut parser, "@22 z=GRAVEYARD");
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let row = tracker.opponent_row_details(source, Some(&query));
    let pool = row.dynamic.unwrap();
    assert_eq!(pool.pool_source, Some(PoolSource::Died));
    assert_eq!(names(&pool), ["TEST_DRAGON", "TEST_DRAGON"]);
    let actual: Vec<_> = row
        .played_summons
        .iter()
        .map(|c| c.card_id.as_str())
        .collect();
    assert_eq!(actual, ["TEST_DRAGON"]);

    log(
        &mut tracker,
        &mut parser,
        "@31 CARDTYPE=SPELL\n>PLAY 31 0\n@31 COUNTER=1\n@31 z=GRAVEYARD\n.",
    );
    let without_observed_resolution = tracker.opponent_row_details(source, Some(&query));
    assert!(without_observed_resolution.dynamic.is_none());
    assert!(without_observed_resolution.played_summons.is_empty());
    assert_eq!(without_observed_resolution.earlier_play_summons.len(), 1);
}

/// 分支结果各带自己的来源。`VAC_457` 两支分别取我方 / 对手墓地，旧 VM 的分支
/// 没有 `poolSource`，弹层标题退回「发现/生成池」、空态退回收藏池那句文案。
#[test]
fn gen_pool_branches_carry_their_pool_source() {
    let mut t = tracker();
    start(&mut t);
    let vm = t.dynamic_related("VAC_457").expect("应出分支生成池");
    assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
    let got: Vec<(String, Option<PoolSource>)> = vm
        .branches
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|b| (b.label.clone(), b.pool_source))
        .collect();
    assert_eq!(
        got,
        vec![
            ("mine".to_owned(), Some(PoolSource::Died)),
            ("opp".to_owned(), Some(PoolSource::OppDied)),
        ]
    );
    assert_eq!(
        vm.pool_source,
        Some(PoolSource::Died),
        "顶层 cards 是第一支，来源随之"
    );

    // 黑暗帝国：牌库候选与随机回退同时存在；未知牌库不能冒充空牌库。
    let mut cards = vec![card("HERO_08", 637, "Mage", 0, "HERO")];
    for (i, id) in ["BE_009", "BE_013", "BE_017", "BE_784"].iter().enumerate() {
        cards.push(card(id, 10_000 + i as i64, id, 10, "MINION"));
    }
    for atk in 0..=3 {
        let mut c = card(&format!("M{atk}"), 20_000 + atk, "Minion", 1, "MINION");
        c.attack = Some(atk);
        cards.push(c);
    }
    let mut holy = card("SPELL", 30_000, "Spell", 1, "SPELL");
    holy.spell_school = Some("HOLY".into());
    cards.push(holy);
    cards.push(card("BE_153t", 129250, "Final Reckoning", 2, "SPELL"));
    let mut t = Tracker::new(Box::new(tiny_db(cards))).with_rules(Box::new(repo_rules()));
    start(&mut t);
    let unknown = t.dynamic_related("BE_703").unwrap();
    let branches = unknown.branches.unwrap();
    assert_eq!(branches.len(), 1);
    assert_eq!(branches[0].label, "oldGodFallback");
    assert_eq!(branches[0].cards.len(), 4);
    import_deck(
        &mut t,
        &[
            (10_000, 1),
            (20_000, 1),
            (20_001, 1),
            (20_002, 1),
            (20_003, 1),
            (30_000, 1),
        ],
    );
    let branches = t.dynamic_related("BE_703").unwrap().branches.unwrap();
    assert_eq!(branches[0].pool_source, Some(PoolSource::Deck));
    assert_eq!(
        branches[0]
            .cards
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["BE_009"]
    );
    assert_eq!(branches[1].cards.len(), 4);
    let summon = t.dynamic_related("BE_790").unwrap();
    assert_eq!(summon.kind, DynamicRelatedKind::Genpool);
    for (attack, branch) in summon.branches.unwrap().iter().enumerate() {
        assert_eq!(branch.pool_source, Some(PoolSource::Deck));
        assert_eq!(branch.cards.len(), 1);
        assert_eq!(branch.cards[0].card_id, format!("M{attack}"));
    }
    assert!(
        t.dynamic_related("BE_150").is_none(),
        "发现池需要当前英雄职业"
    );
    t.feed_power_events(
        &[PowerEvent::Hero {
            player_id: 1,
            hero_card_id: "HERO_08".into(),
            card_class: None,
        }],
        false,
        true,
    );
    for (id, label, source, expected) in [
        (
            "BE_143",
            "shuffleCastWhenDrawn",
            Some(PoolSource::Deck),
            "SPELL",
        ),
        ("BE_150", "generateTopReduce2", None, "SPELL"),
        ("BE_153", "shuffleIntoDeck", None, "BE_153t"),
        ("BE_250", "moveSpellsToTop", Some(PoolSource::Deck), "SPELL"),
    ] {
        let branches = t
            .dynamic_related(id)
            .unwrap_or_else(|| panic!("未来效果候选 {id}"))
            .branches
            .unwrap();
        assert_eq!(branches[0].label, label);
        assert_eq!(branches[0].pool_source, source);
        assert!(branches[0].cards.iter().any(|c| c.card_id == expected));
    }
    assert!(t.cs.created.is_empty(), "预览候选不制造实际洗入牌");
}

/// 星光雏龙 / 超时空鳍侠：调度结束后的起手（不含幸运币，含这张牌自己）；调度还没结束、对手侧都不出。
#[test]
fn starting_hand_pools_follow_the_mulligan() {
    let mut cards = vec![card("HERO_08", 637, "Mage", 0, "HERO")];
    for (i, id) in ["TTN_718", "TIME_706", "A1", "B2", "C3", "D4", "E5"]
        .iter()
        .enumerate()
    {
        cards.push(card(id, 50_000 + i as i64, id, 2, "MINION"));
    }
    let mut t = Tracker::new(Box::new(tiny_db(cards))).with_rules(Box::new(repo_rules()));
    // 开局发牌期发四张起手与幸运币；调度期换入 D4、洗回 C3
    let mut p = begin(
        &mut t,
        "10:TTN_718:1:DECK 11:A1:1:DECK 12:B2:1:DECK 13:C3:1:DECK 14:D4:1:DECK 15:E5:1:DECK",
        "@10 z=HAND\n@11 z=HAND\n@12 z=HAND\n@13 z=HAND\n+70 GAME_005\n:p=1\n:z=HAND\n\
         @1 STEP=BEGIN_MULLIGAN\n@14 z=HAND\n@13 z=DECK",
    );
    assert!(t.dynamic_related("TTN_718").is_none(), "调度还没结束");
    log(&mut t, &mut p, "@1 STEP=MAIN_READY\n@15 z=HAND");
    for id in ["TTN_718", "TIME_706"] {
        let vm = t.dynamic_related(id).unwrap_or_else(|| panic!("{id}"));
        assert_eq!(vm.pool_source, Some(PoolSource::StartingHand));
        let mut got = names(&vm);
        got.sort_unstable();
        assert_eq!(
            got,
            ["A1", "B2", "D4", "TTN_718"],
            "{id}：换掉的 C3、幸运币与回合抽到的 E5 不算"
        );
    }
    assert!(
        t.dynamic_related_for("TTN_718", hm_contract::types::MatchSide::Opp, None)
            .is_none(),
        "对手侧不出"
    );
}

/// 幼虫三张：11 张职业幼虫去掉玩家当前职业那张；职业未识别时整块不出。
#[test]
fn larvae_pools_exclude_the_player_class() {
    let classes = [
        "PRIEST",
        "SHAMAN",
        "ROGUE",
        "PALADIN",
        "HUNTER",
        "DRUID",
        "WARLOCK",
        "MAGE",
        "WARRIOR",
        "DEMONHUNTER",
        "DEATHKNIGHT",
    ];
    let mut cards = vec![card("HERO_08", 637, "Mage", 0, "HERO")];
    for (i, class) in classes.iter().enumerate() {
        let id = format!("BE_720t{}", i + 1);
        cards.push(with_class(
            card(&id, 40_000 + i as i64, &id, 1, "MINION"),
            class,
        ));
    }
    let mut t = Tracker::new(Box::new(tiny_db(cards))).with_rules(Box::new(repo_rules()));
    start(&mut t);
    assert!(t.dynamic_related("BE_720").is_none(), "职业未识别时不出");
    t.feed_power_events(
        &[PowerEvent::Hero {
            player_id: 1,
            hero_card_id: "HERO_08".into(),
            card_class: None,
        }],
        false,
        true,
    );
    for id in ["BE_720", "BE_722", "BE_724"] {
        let vm = t.dynamic_related(id).unwrap_or_else(|| panic!("{id}"));
        assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
        let ids: Vec<&str> = vm.cards.iter().map(|c| c.card_id.as_str()).collect();
        assert_eq!(ids.len(), 10, "{id}");
        assert!(!ids.contains(&"BE_720t8"), "{id} 不列法师幼虫");
    }
}

/// 没有观测统计时：拼装主体按卡面条件与职业，组件取全部可拼装随从（Firestone 没有按费用配对的规则）；
/// 拉基没有统计又没有可靠卡面条件、或职业未识别时整块不出。
#[test]
fn assemble_components_respect_source_constraints_and_hide_unknown_pools() {
    let mut cards = vec![card("HERO_08", 637, "Mage", 0, "HERO")];
    for (i, (id, cost, class, kind)) in [
        ("BE_008", 3, "NEUTRAL", "MINION"),
        ("BE_207", 1, "NEUTRAL", "MINION"),
        ("BE_861", 4, "NEUTRAL", "MINION"),
        ("CATA_458", 4, "MAGE", "MINION"),
        ("BE_256", 5, "MAGE", "MINION"),
        ("BE_204", 6, "NEUTRAL", "MINION"),
        ("BE_994", 8, "NEUTRAL", "MINION"),
        ("EX1_310", 5, "WARLOCK", "MINION"),
        ("CATA_528", 1, "DEMONHUNTER", "SPELL"),
        ("UNMARKED", 4, "MAGE", "MINION"),
    ]
    .into_iter()
    .enumerate()
    {
        cards.push(with_class(
            card(id, 50_000 + i as i64, id, cost, kind),
            class,
        ));
    }
    let mut t = Tracker::new(Box::new(tiny_db(cards))).with_rules(Box::new(repo_rules()));
    start(&mut t);
    assert!(t.dynamic_related("BE_044").is_none(), "职业还没识别");
    t.feed_power_events(
        &[PowerEvent::Hero {
            player_id: 1,
            hero_card_id: "HERO_08".into(),
            card_class: Some("MAGE".into()),
        }],
        false,
        true,
    );
    let vm = t.dynamic_related("BE_044").unwrap();
    let metadata = vm.assemble.unwrap();
    assert_eq!(metadata.game_build, "260747");
    assert!(!metadata.components["BE_861"].en[0].is_empty());
    assert!(!metadata.components["BE_861"].zh[1].is_empty());
    let branches = vm.branches.unwrap();
    assert_eq!(branches[0].label, "assemblePrimary");
    let primary: Vec<_> = branches[0]
        .cards
        .iter()
        .map(|c| c.card_id.as_str())
        .collect();
    assert_eq!(primary, ["BE_861", "CATA_458"]);
    let secondary: Vec<_> = branches[1]
        .cards
        .iter()
        .map(|c| c.card_id.as_str())
        .collect();
    assert_eq!(
        secondary,
        ["BE_207", "BE_008", "BE_861", "CATA_458", "BE_256", "BE_204", "BE_994"]
    );
    let mismatch = t.dynamic_related("BE_045").unwrap().branches.unwrap();
    assert!(mismatch[0].cards.iter().all(|c| c.cost <= 3));
    assert!(mismatch[1].cards.iter().any(|c| c.card_id == "BE_994"));
    assert!(mismatch[1].cards.iter().all(|c| c.cost >= 5));
    let mage_only = t.dynamic_related("BE_257").unwrap().branches.unwrap();
    assert_eq!(
        mage_only[0]
            .cards
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["CATA_458", "BE_256"]
    );
    assert!(mage_only[1].cards.iter().any(|c| c.card_id == "BE_861"));
    t.feed_power_events(
        &[PowerEvent::Hero {
            player_id: 1,
            hero_card_id: "HERO_10".into(),
            card_class: Some("DEMONHUNTER".into()),
        }],
        false,
        true,
    );
    let sigil = t.dynamic_related("BE_262").unwrap().branches.unwrap();
    assert!(sigil[0].cards.iter().all(|c| c.card_id != "CATA_528"));
    assert!(sigil[1].cards.iter().any(|c| c.card_id == "CATA_528"));
    assert!(t.dynamic_related("BE_004").is_none(), "拉基的精选名单未定");
    assert!(t.cs.created.is_empty(), "组件预览不改变实际对局");
}

/// `card-support-questions.md` Q3：有观测统计时照 Firestone——主体是统计里见过的可拼装随从（不限职业），组件是见过的
/// 组件再过卡面组件条件，都按出现局数排、占比四舍五入为 0 的不列；拉基有统计就出。
#[test]
fn assemble_follows_observed_stats_when_present() {
    let mut cards = vec![card("HERO_08", 637, "Mage", 0, "HERO")];
    for (i, (id, cost, class)) in [
        ("BE_008", 3, "NEUTRAL"),
        ("BE_861", 4, "NEUTRAL"),
        ("CATA_458", 4, "MAGE"),
        ("BE_204", 6, "NEUTRAL"),
        ("BE_994", 8, "NEUTRAL"),
        ("EX1_310", 5, "WARLOCK"),
    ]
    .into_iter()
    .enumerate()
    {
        cards.push(with_class(
            card(id, 51_000 + i as i64, id, cost, "MINION"),
            class,
        ));
    }
    let games = |pairs: &[(&str, i64)]| -> IndexMap<String, i64> {
        pairs.iter().map(|(k, n)| ((*k).to_owned(), *n)).collect()
    };
    let mut db = tiny_db(cards);
    db.assemble.insert(
        "BE_004".into(),
        AssembleCardPool {
            bases: games(&[("BE_861", 1), ("EX1_310", 930), ("BE_204", 2100)]),
            donors: games(&[("CATA_458", 0), ("BE_008", 10), ("BE_994", 50)]),
            ..AssembleCardPool::default()
        },
    );
    db.assemble.insert(
        "BE_045".into(),
        AssembleCardPool {
            bases: games(&[("BE_008", 5)]),
            donors: games(&[("BE_861", 9), ("BE_994", 3)]),
            ..AssembleCardPool::default()
        },
    );
    let mut t = Tracker::new(Box::new(db)).with_rules(Box::new(repo_rules()));
    start(&mut t);
    t.feed_power_events(
        &[PowerEvent::Hero {
            player_id: 1,
            hero_card_id: "HERO_08".into(),
            card_class: Some("MAGE".into()),
        }],
        false,
        true,
    );
    let ids = |b: &hm_contract::types::DynamicRelatedBranchVM| -> Vec<String> {
        b.cards.iter().map(|c| c.card_id.clone()).collect()
    };
    let rajh = t
        .dynamic_related("BE_004")
        .expect("拉基有统计就出")
        .branches
        .unwrap();
    assert_eq!(
        ids(&rajh[0]),
        ["BE_204", "EX1_310"],
        "按局数排；1 / 3031 四舍五入为 0 不列；术士随从也算"
    );
    assert_eq!(ids(&rajh[1]), ["BE_994", "BE_008"], "0 局的组件不列");
    let mismatch = t.dynamic_related("BE_045").unwrap().branches.unwrap();
    assert_eq!(ids(&mismatch[0]), ["BE_008"]);
    assert_eq!(
        ids(&mismatch[1]),
        ["BE_994"],
        "组件仍过卡面的“法力值消耗不少于 5”"
    );
}

/// 待真机核实：「亡者归来」（`LOE_026`）卡文「召唤 7 个在本局死亡的鱼人」不带
/// 「友方」，双方阵亡的鱼人都会被召唤；同表其余条目都写「友方」。旧实现只取我方墓地。
#[test]
fn anyfin_pool_reads_both_graveyards() {
    let mut t = tracker();
    let mut p = begun(&mut t, "31:MUR_1:1:PLAY 41:MUR_2:2:PLAY 42:M_1:2:PLAY");
    log(
        &mut t,
        &mut p,
        "@31 z=GRAVEYARD\n@41 z=GRAVEYARD\n@42 z=GRAVEYARD",
    );
    let vm = t.dynamic_related("LOE_026").expect("应出鱼人池");
    assert_eq!(vm.kind, DynamicRelatedKind::Affected);
    assert_eq!(
        names(&vm),
        vec!["MUR_1", "MUR_2"],
        "对手阵亡的鱼人也在池里，非鱼人不进"
    );
    // 只写「友方」的同族规则仍只看我方墓地（AV_207：我方亡语随从）
    let vm = t.dynamic_related("AV_207").expect("应出生成池");
    assert!(names(&vm).is_empty(), "对手阵亡的随从不进我方墓地池");
}

/// 分派顺序（修过的语义差异）：`DAL_173` 同时登记了
/// `drawPool { type: MINION }` 与 `genPool { source: deck, … }`。
/// 抽牌池在前，命中就 `return`；继续往后派会显示生成池，是错的。
#[test]
fn draw_pool_wins_over_gen_pool() {
    let mut t = tracker();
    start(&mut t);
    import_deck(&mut t, &[(101, 2), (201, 2)]);
    let vm = t.dynamic_related("DAL_173").expect("应出抽牌池");
    assert_eq!(
        vm.kind,
        DynamicRelatedKind::Drawpool,
        "抽牌池优先于生成池（TS 的分派顺序）"
    );
    assert!(vm.pool_source.is_none(), "抽牌池块不带 poolSource");
}

/// `CORE_EDR_001`（呓语魔橱，法师，`genPool{poolClasses:[MAGE],type:SPELL}`）
/// 与 `EDR_001`（满怀希望的树妖，中立，卡文「随机获取一张梦境牌」）剥前缀后撞成同一张表项，
/// 生成器按剥前缀合表、树妖被当成魔橱：树妖弹层曾显示法师法术，而不是梦境牌。
/// 规则表按精确 id 分开登记后，两个查询各自要拿到自己的池。
#[test]
fn edr_001_core_id_collision_resolves_by_exact_id_first() {
    let mut t = tracker();
    start(&mut t);

    let dryad = t.dynamic_related("EDR_001").expect("树妖应出生成池");
    assert_eq!(dryad.kind, DynamicRelatedKind::Genpool);
    assert_eq!(
        names(&dryad),
        vec!["DREAM_01", "DREAM_02"],
        "EDR_001（树妖）必须是梦境牌固定集，不是法师法术"
    );

    // 夹具的 `card()` 缺省就是「法师 + 可收藏」，所以卡库里所有法术（包括前面几条断言的
    // 查询卡 EX1_145 / LOOT_211 / TLC_364 / DAL_173 / AV_207 与池牌 S_1）都满足
    // `{poolClasses:[MAGE], type:SPELL}`，按（费用，卡名拼音序）排序整列出现。要害是**不是**树妖那份
    // 梦境牌固定集——剥前缀撞表时这里拿到的正是 ["DREAM_01", "DREAM_02"]。
    let bookcase = t.dynamic_related("CORE_EDR_001").expect("魔橱应出生成池");
    assert_eq!(bookcase.kind, DynamicRelatedKind::Genpool);
    assert_eq!(
        names(&bookcase),
        vec![
            "EX1_145",
            "LOOT_211",
            "SPELL_MAGE_1",
            "S_1",
            "TLC_364",
            "SPELL_MAGE_2",
            "DAL_173",
            "AV_207",
        ],
        "CORE_EDR_001（魔橱）必须是法师法术，查表须先按精确 id 命中，\
         不能被剥前缀撞到树妖的表项"
    );
}

/// `TLC_479`（死烂巨口）卡文「亡语：随机召唤一只邪能野兽」，规则表原写成
/// `type:SPELL + race:BEAST + spellSchool:FEL` 自相矛盾，快照上恒为空池；
/// 邪能野兽是固定的 3 个 token（`TLC_446t2/t3/t4`），改用精确 id 固定集。
#[test]
fn tlc_479_fel_beast_pool_is_the_three_named_tokens() {
    let mut t = tracker();
    start(&mut t);

    let vm = t
        .dynamic_related("TLC_479")
        .expect("死烂巨口应出生成池（哪怕规则写错也不该隐藏）");
    assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
    assert_eq!(
        names(&vm),
        vec!["TLC_446t2", "TLC_446t3", "TLC_446t4"],
        "邪能野兽是固定 3 token，不是「类型+种族+学派」的自相矛盾过滤器（恒空）"
    );
}

/// `GDB_728` 星际研究员「战吼和法术迸发：抽一张圣契」。抽牌池原写成
/// `namePrefix: "Libram of"`，拿英文前缀比**本地化**卡名——中文界面（缺省语言）下圣契叫
/// 「正义圣契 / 智慧圣契……」，池恒空。改按 id 登记后与卡名语言无关。
#[test]
fn gdb_728_libram_pool_ignores_localized_names() {
    let mut t = tracker();
    start(&mut t);
    import_deck(&mut t, &[(931, 2), (101, 1)]);
    let vm = t.dynamic_related("GDB_728").expect("应出抽牌池");
    assert_eq!(vm.kind, DynamicRelatedKind::Drawpool);
    assert_eq!(
        names(&vm),
        vec!["BT_011"],
        "中文卡名「正义圣契」不以 Libram of 开头，照样按 id 进池；随从 M_1 不进"
    );
}

/// 抽牌池、生成池 Deck 来源和 deckAffect 的 deck 来源都应包含已知洗入牌。
/// 同一卡同时登记多个池时，前序命中的抽牌池也必须包含这部分，不能仅修后序分支。
#[test]
fn draw_pool_and_deck_affect_include_known_shuffled_cards() {
    let mut t = tracker();
    let mut p = begun(&mut t, "");
    import_deck(&mut t, &[(101, 2), (201, 1)]);
    log(
        &mut t,
        &mut p,
        "+15 M_2\n:p=1\n:z=DECK\n+16 S_2\n:p=1\n:z=DECK",
    );
    for id in ["TIME_870", "DAL_173"] {
        let vm = t
            .dynamic_related(id)
            .unwrap_or_else(|| panic!("{id} 应出抽牌池"));
        assert_eq!(vm.kind, DynamicRelatedKind::Drawpool, "{id}");
        assert_eq!(
            names(&vm),
            vec!["M_1", "M_2"],
            "{id}：洗入的已知随从 M_2 也在牌库里（与生成池 Deck 源同口径）"
        );
    }
    // `BT_002` 咒术洪流：deckAffect { source: deck, costReduce, type: SPELL }
    let vm = t.dynamic_related("BT_002").expect("应出受影响列表");
    assert_eq!(vm.kind, DynamicRelatedKind::Affected);
    assert_eq!(vm.affect_kind, Some(AffectKind::CostReduce));
    assert_eq!(names(&vm), vec!["S_1", "S_2"], "洗入的已知法术同样受影响");
}

/* ─────────── 来源谓词（gained / copiedFromOpponent / otherClass / includeDeck） ─────────── */

/// `REV_246` 神秘访客（PRIEST 随从 2 费，随包快照 zhCN）：
/// 「<b>战吼：</b>使你从对手处复制的卡牌的法力值消耗减少（3）点。」
///
/// 卡文不限区域，所以 `{ gained, copiedFromOpponent, includeDeck }` 三项全开：手牌里的敌方
/// 复制 + 牌库里已知的复制 + 身份未知的复制数。这条规则取代了 `tracker/pools.rs`
/// 原先的硬编码分支，列表与 `unknownCount` 的语义都与它一致。
#[test]
fn rev246_lists_gained_foreign_cards_in_hand_and_deck() {
    let mut t = tracker();
    seed_mixed_hand(&mut t);

    let vm = t.dynamic_related("REV_246").expect("应出受影响列表");
    assert_eq!(vm.kind, DynamicRelatedKind::Affected);
    assert_eq!(vm.affect_kind, Some(AffectKind::CostReduce));
    assert_eq!(
        names(&vm),
        vec!["COPY_M"],
        "只认来源确定的敌方复制（IR-A2-06：「从对手复制」与「另一职业」是两个谓词）——\
         凭空进手的牧师牌 P_1（发现 / 生成）与没有来源证据的洗入牌 P_2 都不是从对手复制来的；\
         自己牌库抽到的 M_1 与中立的 N_1 也不算"
    );
    assert_eq!(t.unknown_in_deck_count(), 0);
    assert_eq!(
        vm.unknown_count, None,
        "牌库里有身份未知的牌时整块不出（见 rev246_hides_while_the_deck_has_unknown_copies）"
    );

    // 核心系列变体同样命中（规则表按剥前缀后的 id 查）
    assert!(t.dynamic_related("CORE_REV_246").is_some());
}

/// `JAIL_434` 被奴役的影魔（PRIEST 随从 2 费）：
/// 「<b>亡语：</b>使你手牌中\n从对手处复制的牌的法力值消耗减少（1）点。」
///
/// 与神秘访客同样是 `gained + copiedFromOpponent`，但卡文写死了「手牌中」——所以**不开**
/// `includeDeck`：洗进牌库的那张 `P_2` 不进列表，也不报未知数。
#[test]
fn jail434_stays_inside_the_hand() {
    let mut t = tracker();
    let mut p = seed_mixed_hand(&mut t);
    assert!(
        t.dynamic_related("JAIL_434").is_none(),
        "套牌码以外的牌可以有多种来源"
    );
    log(&mut t, &mut p, "+80 COPY_M\n:p=2\n:t=M\n:z=HAND\n+81 COPY_M\n:p=1\n:t=M\n:z=HAND\n:COPIED_FROM_ENTITY_ID=80");
    let vm = t.dynamic_related("JAIL_434").expect("应出受影响列表");
    assert_eq!(vm.affect_kind, Some(AffectKind::CostReduce));
    assert_eq!(
        names(&vm),
        vec!["COPY_M"],
        "牌库里的复制不算；发现来的他职业牌 P_1 不是从对手复制的（IR-A2-06）"
    );
    assert_eq!(vm.unknown_count, None, "只看手牌的卡不谈牌库未知数");
}

/// 只认「不是牌库起始牌」，不论职业：
///
/// * `LOOT_537` 魔网操控者（MAGE 随从 4 费）：「<b>战吼：</b>如果你的手牌中有你的
///   套牌之外的牌，则这些牌的法力值消耗减少（2）点。」
/// * `TLC_364` 时空之门的故事（MAGE 法术 2 费）：「使你手牌中套牌之外的牌的
///   法力值消耗减少（1）点。」
#[test]
fn gained_only_rules_ignore_class() {
    let mut t = tracker();
    seed_mixed_hand(&mut t);

    for id in ["LOOT_537", "TLC_364"] {
        let vm = t
            .dynamic_related(id)
            .unwrap_or_else(|| panic!("{id} 应出列表"));
        assert_eq!(vm.kind, DynamicRelatedKind::Affected);
        assert_eq!(
            names(&vm),
            vec!["N_1", "COPY_M", "P_1"],
            "{id}：中立的 N_1 也是套牌之外的牌；只有卡组码里抽到的 M_1 不算"
        );
        assert_eq!(vm.unknown_count, None, "{id}：没开 includeDeck");
    }
}

/// 只认「另一个职业 / 对手」，不论是不是牌库起始牌：
///
/// * `KAR_070` 虚灵商人（ROGUE 随从 5 费）：「<b>战吼：</b>如果你的手牌中有另一
///   职业的卡牌，则其法力值消耗减少（2）点。」
/// * `VAC_463` 前台礼宾（NEUTRAL 随从 3 费）：「你的其他职业的\n牌法力值消耗
///   减少（1）点。」
#[test]
fn foreign_only_rules_ignore_provenance() {
    let mut t = tracker();
    seed_mixed_hand(&mut t);

    for id in ["KAR_070", "VAC_463"] {
        let vm = t
            .dynamic_related(id)
            .unwrap_or_else(|| panic!("{id} 应出列表"));
        assert_eq!(
            names(&vm),
            vec!["P_1"],
            "{id}：同职业的敌方复制 COPY_M 不是「其他职业」（IR-A2-06）；\
             中立的 N_1、自己牌库的 M_1 也不是"
        );
    }
}

/// 「另一职业」与 tess 同一个职业判定——多职业卡看 `classes`（含我方职业即不算
/// 他职业），单职业卡才看 `cardClass`。旧实现只看 `cardClass`：`END_*` 双职业牌（`cardClass`
/// 为空）永远判不成他职业，`cardClass=ROGUE, classes=[ROGUE, MAGE]` 在法师手里却被判成他职业。
#[test]
fn other_class_uses_the_classes_list_like_tess() {
    let mut t = tracker();
    let mut p = begun(&mut t, "11:M_1:1:DECK");
    t.feed_power_events(
        &[PowerEvent::Hero {
            player_id: 1,
            hero_card_id: "HERO_08".into(),
            card_class: None,
        }],
        false,
        true,
    );
    import_deck(&mut t, &[(101, 2)]);
    log(
        &mut t,
        &mut p,
        "@11 z=HAND\n+21 END_X\n:p=1\n:z=HAND\n+22 SCH_X\n:p=1\n:z=HAND",
    );
    for id in ["KAR_070", "VAC_463"] {
        let vm = t
            .dynamic_related(id)
            .unwrap_or_else(|| panic!("{id} 应出列表"));
        assert_eq!(
            names(&vm),
            vec!["END_X"],
            "{id}：牧师/术士双职业牌是他职业；潜行者/法师双职业牌对法师不是"
        );
    }
}

/// 直接进手牌的敌方复制——身份窃贼（`REV_253`）发现来的、思维窃取（`EX1_339`）
/// 复制的、心灵咒术师（`EX1_193`）复制的——都是凭空进手、CREATOR 指向那张复制卡。r5 把
/// 「从对手复制」与「另一职业」拆开后只认裂魂者与「抽到却不在卡组码里」两条证据，这些一张都
/// 不列（fail-closed 假阴性）。按「复制对手牌」的 creator 表（`deckAffect.json` 的
/// `copiedFromOpponentCreators`）认：核心系列变体剥前缀命中，只有 CREATOR_DBID 的按卡库反查。
#[test]
fn hand_copies_are_recognized_by_their_creator() {
    let mut t = tracker();
    // 生成者只要有实体让 CREATOR 指得到：开局发在我方墓地，不进手牌 / 牌库的账
    let mut p = begun(
        &mut t,
        "11:M_1:1:DECK 91:CORE_REV_253:1:GRAVEYARD 92:EX1_339:1:GRAVEYARD 93:LOOT_537:1:GRAVEYARD",
    );
    t.feed_power_events(
        &[PowerEvent::Hero {
            player_id: 1,
            hero_card_id: "HERO_08".into(),
            card_class: None,
        }],
        false,
        true,
    );
    import_deck(&mut t, &[(101, 2)]);
    log(
        &mut t,
        &mut p,
        &[
            "@11 z=HAND",
            "+180 P_1\n:p=2\n:t=M\n:z=HAND\n+181 N_1\n:p=2\n:t=M\n:z=DECK\n+182 M_2\n:p=2\n:t=M\n:z=DECK",
            // 身份窃贼（核心系列变体）发现来的对手牌：牧师牌
            "+210 P_1\n:p=1\n:CREATOR=91\n:COPIED_FROM_ENTITY_ID=180\n:z=HAND",
            // 思维窃取复制的对手牌：中立
            "+211 N_1\n:p=1\n:CREATOR=92\n:COPIED_FROM_ENTITY_ID=181\n:z=HAND",
            // 心灵咒术师：只带 CREATOR_DBID；同职业（法师）的牌同样是从对手复制来的
            "+212 M_2\n:p=1\n:CREATOR_DBID=960\n:COPIED_FROM_ENTITY_ID=182\n:z=HAND",
            // 对照：CREATOR 不是复制卡（发现 / 生成来的牌）
            "+213 P_2\n:p=1\n:CREATOR=93\n:z=HAND",
        ]
        .join("\n"),
    );
    for id in ["REV_246", "JAIL_434"] {
        let vm = t
            .dynamic_related(id)
            .unwrap_or_else(|| panic!("{id} 应出受影响列表"));
        assert_eq!(vm.kind, DynamicRelatedKind::Affected, "{id}");
        assert_eq!(
            names(&vm),
            vec!["N_1", "M_2", "P_1"],
            "{id}：三张 CREATOR 是复制卡的都是从对手复制来的，不论职业；\
             P_2 的 CREATOR 不是复制卡，卡组码里抽到的 M_1 也不算"
        );
    }
    // 「另一职业」只看职业，不看来源
    let vm = t.dynamic_related("KAR_070").expect("应出受影响列表");
    assert_eq!(names(&vm), vec!["P_1", "P_2"]);
}

/// 牌库侧的已知洗入牌（`created`）只按 cardId 记张数、没有逐张来源，r5 起一律
/// 不算「从对手复制」——大主教本尼迪塔斯（`ICC_215`）洗进来的对手牌库复制在神秘访客（卡文不限
/// 区域，`includeDeck`）的列表里一张都不出。改为按实体记下牌库里的 CREATOR：有「复制对手牌」
/// 证据的逐张认出（CREATOR 在入库之后才补到的也算）；没有证据的洗入牌（`P_2`）照旧不列。
#[test]
fn rev246_lists_known_shuffled_copies_with_creator_evidence() {
    let mut t = tracker();
    let mut p = seed_mixed_hand(&mut t);
    log(
        &mut t,
        &mut p,
        &[
            // 生成者只要有实体让 CREATOR 指得到：放进我方墓地，不进手牌 / 牌库的账
            "+81 ICC_215\n:p=1\n:z=GRAVEYARD\n+82 CORE_ICC_215\n:p=1\n:z=GRAVEYARD",
            // 大主教本尼迪塔斯：把对手牌库的复制洗进我的牌库（身份可见）
            "+85 P_3\n:p=2\n:t=M\n:z=DECK\n+116 P_3\n:p=1\n:CREATOR=81\n:COPIED_FROM_ENTITY_ID=85\n:z=DECK",
            // 创建者标签在入库之后才补到（块外 TAG_CHANGE CREATOR → CreatorUpdate），核心系列变体
            "+117 P_4\n:p=1\n:z=DECK\n@117 CREATOR=82",
        ]
        .join("\n"),
    );
    let vm = t.dynamic_related("REV_246").expect("应出受影响列表");
    assert_eq!(
        names(&vm),
        vec!["COPY_M", "P_3", "P_4"],
        "牌库里带复制证据的已知洗入牌逐张列出；没有证据的 P_2 不列"
    );
    assert!(
        t.dynamic_related("JAIL_434").is_none(),
        "已确认的复制仍在牌库"
    );

    // 抽到手里：牌库侧不再计这张，手牌侧接上（它仍是从对手复制来的）
    log(&mut t, &mut p, "@116 z=HAND");
    let vm = t.dynamic_related("JAIL_434").expect("应出受影响列表");
    assert_eq!(
        names(&vm),
        vec!["P_3"],
        "只有从对手逐实体复制后抽到的牌才减费"
    );
    let vm = t.dynamic_related("REV_246").expect("应出受影响列表");
    assert_eq!(names(&vm), vec!["COPY_M", "P_3", "P_4"]);
}

/// 手牌与获得账都空时整块隐藏——包括神秘访客（未知复制数为 0 时没得可说）。
#[test]
fn provenance_rules_hide_when_nothing_qualifies() {
    let mut t = tracker();
    let mut p = begun(&mut t, "11:M_1:1:DECK");
    t.feed_power_events(
        &[PowerEvent::Hero {
            player_id: 1,
            hero_card_id: "HERO_08".into(),
            card_class: None,
        }],
        false,
        true,
    );
    import_deck(&mut t, &[(101, 2)]);
    log(&mut t, &mut p, "@11 z=HAND");
    assert_eq!(t.unknown_in_deck_count(), 0, "没有未知复制");

    for id in [
        "REV_246", "JAIL_434", "LOOT_537", "TLC_364", "KAR_070", "VAC_463",
    ] {
        assert!(
            t.dynamic_related(id).is_none(),
            "{id}：手牌里一张都不符合时隐藏，而不是显示空列表"
        );
    }
}

/// `includeDeck` 的另一半语义：牌库里还有身份未知的牌时，拿不准它们是不是从对手复制来的，
/// 神秘访客整块不出；不开 `includeDeck` 的同族规则照旧隐藏。
#[test]
fn rev246_hides_while_the_deck_has_unknown_copies() {
    let mut t = tracker();
    start(&mut t);
    t.feed_power_events(
        &[PowerEvent::Hero {
            player_id: 1,
            hero_card_id: "HERO_08".into(),
            card_class: None,
        }],
        false,
        true,
    );
    import_deck(&mut t, &[(101, 2)]);
    // 实时牌库计数比「已知剩余」多 2 张 → 两张身份未知的复制
    t.feed_power_events(
        &[PowerEvent::Counts {
            hand: IndexMap::new(),
            deck: IndexMap::from([("1".to_string(), 4_i64)]),
        }],
        false,
        true,
    );
    assert_eq!(t.unknown_in_deck_count(), 2);

    assert!(t.dynamic_related("REV_246").is_none());
    assert!(
        t.dynamic_related("JAIL_434").is_none(),
        "只看手牌的卡不因牌库未知数而出块"
    );
}

/// 空规则表（`NoRules`）下这三支一律不出：宁可什么都不显示，也不按残表乱显示。
#[test]
fn without_rules_the_three_branches_stay_silent() {
    let mut t = Tracker::new(Box::new(tiny_db(deck_cards()))).with_now(Box::new(|| 0));
    start(&mut t);
    import_deck(&mut t, &[(101, 2)]);
    t.cs.my_hand.insert(11, "S_1".into());
    for id in ["EX1_145", "LOOT_211", "DAL_752", "DAL_173", "AV_207"] {
        assert!(t.dynamic_related(id).is_none(), "{id} 在空规则表下应静默");
    }
}

/// 铺一局「各种来源的手牌都有一张」的局面，六条来源谓词规则共用；返回解析器，用例可接着往下写。
///
/// 全部走真事件，不直接写 `cs`：`myHandGained.foreign` 只有在
/// 「从自己牌库抽到、却不在卡组码里」这条路径上才会被置真，写死会把它绕过去。
/// 11 / 12 开局发在牌库里，13–15 局中生成。
///
/// | 实体 | 卡 | 怎么来的 | gained | copiedFromOpponent | otherClass |
/// | --- | --- | --- | --- | --- | --- |
/// | 11 | `M_1` 法师 | 卡组码里的牌，正常抽到 | 否 | 否 | 否 |
/// | 12 | `COPY_M` 法师 | 从牌库抽到但不在卡组码里（敌方复制） | 是 | **是**（来源确定） | 否 |
/// | 13 | `P_1` 牧师 | 凭空进手（发现 / 生成，没有 CREATOR 证据） | 是 | 否 | 是 |
/// | 14 | `N_1` 中立 | 凭空进手 | 是 | 否 | 否（中立不算他职业） |
/// | 15 | `P_2` 牧师 | 凭空进**牌库**（洗入，没有 CREATOR 证据） | 是 | 否 | 是 |
fn seed_mixed_hand(t: &mut Tracker) -> PowerLogParser {
    let mut p = begun(t, "11:M_1:1:DECK 12:COPY_M:1:DECK");
    t.feed_power_events(
        &[PowerEvent::Hero {
            player_id: 1,
            hero_card_id: "HERO_08".into(),
            card_class: None,
        }],
        false,
        true,
    );
    import_deck(t, &[(101, 2), (201, 2)]);
    log(
        t,
        &mut p,
        "@11 z=HAND\n@12 z=HAND\n+13 P_1\n:p=1\n:z=HAND\n+14 N_1\n:p=1\n:z=HAND\n\
         +15 P_2\n:p=1\n:z=DECK",
    );
    p
}

/* ─────────────── 经典模式的收藏池生成 ─────────────── */

/// 格式感知的卡库替身：`collectible_pool` 按生产卡库（`hm-data` 的 `cards/db.rs`）同一条
/// [`hm_core::cards_db::format_allows`] 裁 `VANILLA`——经典只取 `VANILLA`，其余格式一律排除
/// （共用替身 `MapCardsDb` 不看格式；这里的卡都带系列，标准 / 竞技场白名单一律放行）。
struct VanillaAwareDb(MapCardsDb);

impl hm_core::cards_db::CardsDb for VanillaAwareDb {
    fn get(&self, card_id: &str) -> Option<&CardData> {
        self.0.get(card_id)
    }
    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        self.0.get_by_alias(card_id)
    }
    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        self.0.get_by_dbf(dbf_id)
    }
    fn related_groups_of(&self, card_id: &str) -> hm_core::cards_db::RelatedGroups {
        self.0.related_groups_of(card_id)
    }
    fn related_groups_in(
        &self,
        card_id: &str,
        scope: Option<hm_core::cards_db::RelatedParentScope>,
    ) -> hm_core::cards_db::RelatedGroups {
        self.0.related_groups_in(card_id, scope)
    }
    fn secrets_of_class(
        &self,
        class: &str,
        format: hm_core::cards_db::CardPoolFormat,
    ) -> Vec<CardData> {
        self.0.secrets_of_class(class, format)
    }
    fn collectible_pool(
        &self,
        filter: &hm_core::rules::gen_pool::GenPoolFilter,
        format: hm_core::cards_db::CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        self.0
            .collectible_pool(filter, format, klass)
            .into_iter()
            .filter(|c| {
                hm_core::cards_db::format_allows(format, c.set.as_deref(), |_| true, |_| true)
            })
            .collect()
    }
    fn class_of(&self, card_id: &str) -> Option<String> {
        self.0.class_of(card_id)
    }
    fn past_pool(
        &self,
        filter: &hm_core::rules::gen_pool::GenPoolFilter,
        klass: Option<&str>,
    ) -> Option<Vec<CardData>> {
        self.0.past_pool(filter, klass)
    }
    fn is_dark_gift(&self, card_id: &str) -> bool {
        self.0.is_dark_gift(card_id)
    }
    fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool {
        self.0.pool_looks_like_dark_gifts(ids)
    }
    fn special_pool_key(&self, ids: &[&str]) -> Option<String> {
        self.0.special_pool_key(ids)
    }
    fn is_standard_set(&self, set: &str) -> bool {
        self.0.is_standard_set(set)
    }
    fn bg_minions_by_tier(&self) -> hm_core::cards_db::BgMinionPool {
        self.0.bg_minions_by_tier()
    }
}

/// 经典卡「末日灾祸」（`VAN_EX1_320` → 剥前缀命中 genPool 手写段 `EX1_320`：
/// `{ type: MINION, race: DEMON, anyClass }`）+ 一经典一非经典两只恶魔。
fn vanilla_tracker(game_type: &str, format_type: &str) -> Tracker {
    let in_set = |id: &str, dbf: i64, card_type: &str, set: &str| CardData {
        id: id.into(),
        dbf_id: dbf,
        name: id.into(),
        cost: 4,
        card_type: Some(card_type.into()),
        card_class: Some("WARLOCK".into()),
        set: Some(set.into()),
        collectible: true,
        ..CardData::default()
    };
    let cards = vec![
        in_set("VAN_EX1_320", 900_320, "SPELL", "VANILLA"),
        with_race(in_set("VAN_CS2_059", 900_059, "MINION", "VANILLA"), "DEMON"),
        with_race(in_set("BT_199", 900_199, "MINION", "BLACK_TEMPLE"), "DEMON"),
    ];
    let mut t = Tracker::new(Box::new(VanillaAwareDb(tiny_db(cards))))
        .with_rules(Box::new(repo_rules()))
        .with_now(Box::new(|| 1_789_819_200_000));
    start(&mut t);
    t.feed_power_events(
        &[PowerEvent::GameMeta {
            build_number: None,
            game_type: Some(game_type.into()),
            format_type: Some(format_type.into()),
            scenario_id: None,
        }],
        false,
        true,
    );
    t
}

/// 经典生成池选择 VANILLA，而不是会排除 VANILLA 的狂野池。
#[test]
fn ir2_i2_03_classic_game_generates_from_the_vanilla_pool() {
    let t = vanilla_tracker("GT_RANKED", "FT_CLASSIC");
    assert_eq!(
        t.constructed_format(),
        hm_core::cards_db::CardPoolFormat::Classic
    );
    let vm = t.dynamic_related("VAN_EX1_320").expect("应出生成池");
    assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
    assert_eq!(names(&vm), vec!["VAN_CS2_059"], "经典局只出经典卡");
}

/// 狂野局照旧排除 `VANILLA`；竞技场的生成池按狂野（与有来源奥秘同口径，
/// 竞技场生成 / 发现是否受当季竞技场池限制未证）。
#[test]
fn ir2_i2_03_wild_and_arena_generate_from_the_wild_pool() {
    let wild = vanilla_tracker("GT_RANKED", "FT_WILD");
    assert_eq!(
        wild.constructed_format(),
        hm_core::cards_db::CardPoolFormat::Wild
    );
    let vm = wild.dynamic_related("VAN_EX1_320").expect("应出生成池");
    assert_eq!(names(&vm), vec!["BT_199"]);
    let arena = vanilla_tracker("GT_ARENA", "FT_WILD");
    assert_eq!(
        arena.constructed_format(),
        hm_core::cards_db::CardPoolFormat::Wild
    );
    assert_eq!(
        arena.secret_pool_format(false),
        hm_core::cards_db::CardPoolFormat::Arena,
        "卡组里带来的奥秘仍按本赛季竞技场池"
    );
}

/// `card-support-questions.md` Q24（按 Firestone 19.3.2）：克苏恩、迦拉克隆、灌注、兆示与星际派系的牌，
/// 生成方起始牌库里有同组的牌才进普通随机生成池；起始牌库未知时按职业猜。`BOT_101` 的池是任意职业随从。
#[test]
fn start_deck_groups_gate_random_generation() {
    let mut cards = vec![
        card("HERO_08", 637, "Mage", 0, "HERO"),
        card("BOT_101", 61_000, "BOT_101", 3, "SPELL"),
    ];
    for (i, id) in [
        "M_1", "OG_280", "OG_162", "EDR_226", "CATA_156", "SC_000", "SC_750", "SC_405",
    ]
    .iter()
    .enumerate()
    {
        cards.push(card(id, 61_001 + i as i64, id, 2, "MINION"));
    }
    let mut t = Tracker::new(Box::new(tiny_db(cards))).with_rules(Box::new(repo_rules()));
    start(&mut t);
    t.feed_power_events(
        &[PowerEvent::Hero {
            player_id: 1,
            hero_card_id: "HERO_08".into(),
            card_class: None,
        }],
        false,
        true,
    );
    let pool = |t: &Tracker| {
        let vm = t.dynamic_related("BOT_101").expect("BOT_101");
        let mut got: Vec<String> = names(&vm).into_iter().map(str::to_owned).collect();
        got.sort_unstable();
        got
    };
    assert_eq!(
        pool(&t),
        ["EDR_226", "M_1", "SC_405", "SC_750"],
        "没绑卡组的法师：灌注、星灵按职业放行，克苏恩组一律不出，兆示、异虫不放行，SC_405 永远可生成"
    );
    import_deck(&mut t, &[(61_003, 1), (61_005, 2)]);
    assert_eq!(
        pool(&t),
        ["CATA_156", "M_1", "OG_162", "OG_280", "SC_405"],
        "起始牌库有克苏恩组与兆示的牌：这两组放行，灌注、星灵不再按职业猜"
    );
    let opp = t
        .dynamic_related_for("BOT_101", hm_contract::types::MatchSide::Opp, None)
        .expect("对手侧");
    let mut got = names(&opp);
    got.sort_unstable();
    assert_eq!(
        got,
        ["M_1", "SC_405"],
        "对手起始牌库与职业都未知：各组都不放行"
    );
    let def = DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: vec![(61_003, 1)],
        sideboards: Vec::new(),
    };
    t.import_opponent_deck(&encode_deckstring(&def).expect("编码卡组码"))
        .expect("导入对手卡组码");
    let opp = t
        .dynamic_related_for("BOT_101", hm_contract::types::MatchSide::Opp, None)
        .expect("对手侧");
    let mut got = names(&opp);
    got.sort_unstable();
    assert_eq!(
        got,
        ["M_1", "OG_162", "OG_280", "SC_405"],
        "导入的对手卡组码就是对手的起始牌库：克苏恩组放行，其余组没有牌就不放行"
    );
}
