//! `Tracker::dynamic_related` 五支分派的单点断言（补齐 drawpool / genpool /
//! affected 三支之后）。
//!
//! 金标 `vm.json` 只比 11 个 VM 键，**不含** `dynamicRelated`（它是卡图弹层的按需查询，
//! 不进热帧），所以这条路径没有对拍兜底，只能逐分支写断言。
//!
//! 规则表用**仓库里的真表**（`data/rules`）而不是合成表：分派顺序的对错只有在真表的
//! 「同一张卡同时登记了两类规则」上才看得出来，合成表容易把 bug 一起合成没了。
//! 用到的五张卡（`EX1_145` / `DAL_752` / `LOOT_211` / `DAL_173` / `AV_207`）的规则在
//! 文件头逐条注明，赛季改表时这些断言会红——那正是要人看一眼的时候。
//!
//! 文件后半段是**来源谓词**（`gained` / `copiedFromOpponent` / `otherClass` / `includeDeck`）的六张卡，
//! 它们取代了 `tracker/pools.rs` 里的 `REV_246` 硬编码分支。每条断言的文档注释
//! 里抄了随包快照（`data/cards-snapshot-zhCN.json.gz`，build 251952）里的卡名与
//! 卡文，说明这条规则凭什么这么写。

use hm_core::cards_db::{AssembleCardPool, CardData};
use hm_core::deckstring::{encode_deckstring, DeckDefinition, SideboardCard};
use hm_core::events::PowerEvent;
use hm_core::rules::RuleSet;
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::deckstring_impl::HmDeckstring;
use hm_core::tracker::Tracker;
use hm_core::types::{AffectKind, CardQueryContext, DynamicRelatedKind, MatchSide, PoolSource};
use indexmap::IndexMap;
use std::path::PathBuf;

/* ───────────────────────────── 夹具 ───────────────────────────── */

/// 最小卡库（共用替身，C3-14）：别名回退、按别名取职业、生成池按过滤器真算。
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
        id: id.into(),
        dbf_id: dbf,
        name: name.into(),
        cost,
        card_type: Some(card_type.into()),
        card_class: Some("MAGE".into()),
        collectible: true,
        ..CardData::default()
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
        // IR-A2-06-r1：洗进牌库、带「复制对手牌」CREATOR 证据的两张
        with_class(card("P_3", 305, "洗入的敌方复制", 4, "MINION"), "PRIEST"),
        with_class(
            card("P_4", 306, "后补来源的敌方复制", 6, "MINION"),
            "PRIEST",
        ),
        // 我方英雄（决定 classOfPlayer，异职业启发式靠它）
        with_class(card("HERO_08", 637, "吉安娜", 0, "HERO"), "MAGE"),
        // IR-A2-01：EDR_001（满怀希望的树妖，中立）与 CORE_EDR_001（呓语魔橱，法师）
        // 剥前缀后同名 "EDR_001"，规则表按精确 id 分开登记后，两边各自的池子要对得上。
        card("SPELL_MAGE_1", 920, "法师法术甲", 2, "SPELL"),
        card("SPELL_MAGE_2", 921, "法师法术乙", 4, "SPELL"),
        with_class(card("DREAM_01", 922, "梦境牌甲", 1, "MINION"), "NEUTRAL"),
        with_class(card("DREAM_02", 923, "梦境牌乙", 3, "SPELL"), "NEUTRAL"),
        // TLC_479（死烂巨口）亡语召唤的邪能野兽，固定 3 张 token
        with_class(card("TLC_446t2", 924, "邪能野兽甲", 3, "MINION"), "WARLOCK"),
        with_class(card("TLC_446t3", 925, "邪能野兽乙", 4, "MINION"), "WARLOCK"),
        with_class(card("TLC_446t4", 926, "邪能野兽丙", 5, "MINION"), "WARLOCK"),
        // IR-A2-04：星际研究员（GDB_728）「抽一张圣契」；卡库按界面语言装卡名（缺省 zh-CN）
        with_class(card("GDB_728", 930, "星际研究员", 2, "MINION"), "PALADIN"),
        with_class(card("BT_011", 931, "正义圣契", 1, "SPELL"), "PALADIN"),
        // IR-A2-05：洗进牌库的已知法术（职业不是法师，免得混进 CORE_EDR_001 那条法师法术池）
        with_class(card("S_2", 202, "洗入的法术", 3, "SPELL"), "PRIEST"),
        // IR-A2-06：双职业牌。跨越时空的 END_* 在快照里 cardClass 为空、只有 classes；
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
        // IR-A2-09：亡者归来（LOE_026）的鱼人池
        with_race(card("MUR_1", 950, "我方鱼人", 1, "MINION"), "MURLOC"),
        with_race(card("MUR_2", 951, "对手鱼人", 2, "MINION"), "MURLOC"),
        // IR-A2-06-r2：「复制对手牌」的生成者（心灵咒术师），供只带 CREATOR_DBID 的用例按 dbf 反查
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

/// 把若干 dbfId 组成卡组码并手动导入（= TS 的 `importDeck`）。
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
        .with_deckstring(Box::new(HmDeckstring))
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

fn names(vm: &hm_core::types::DynamicRelatedVM) -> Vec<&str> {
    vm.cards.iter().map(|c| c.card_id.as_str()).collect()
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

/// UI-15：手牌来源的加成类（`SW_315`）标出手牌来源，界面据此用“会加成的手牌”标题；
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
    t.cs.my_played.insert("DM_1".into(), 1);
    t.cs.my_played.insert("DR_1".into(), 1);
    let vm = t.dynamic_related("TLC_464").expect("应出候选池");
    let mut got = names(&vm);
    got.sort_unstable();
    // 龙、机械都已确定：纯龙与龙机械不进池；野兽机械还差野兽，全类型恒入池，鱼人照常
    assert_eq!(got, vec!["AL_1", "BM_1", "MUR_1", "MUR_2"]);
    t.cs.my_played.insert("NOPE".into(), 1);
    assert!(t.dynamic_related("TLC_464").is_none());
}

/// `card-support-questions.md` Q8：克罗米抽“本局使用过的牌的另一张复制”——只列牌库里还有、且本局打出过同名的牌，
/// 打出过但牌库里已没有的（例如生成来的）不列。
#[test]
fn chromie_lists_deck_cards_already_played() {
    let mut t = tracker();
    start(&mut t);
    import_deck(&mut t, &[(101, 2), (102, 1), (201, 1)]);
    t.cs.my_played.insert("M_1".into(), 1);
    t.cs.my_played.insert("GEN_1".into(), 1);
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
        t.cs.my_played.insert(id.into(), 1);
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

/// TRK-08（U-7）：备牌区主人的类型没在 deckModel 里登记时，不知道备牌怎么取用，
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
        .with_deckstring(Box::new(HmDeckstring))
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

/// 复审 H-9：牌库里只有身份隐藏的洗入牌时，“受影响的牌”同抽牌池一样按背面朝上计数；一张洗入牌都没有时整块不出。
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

fn tracker_with(extra: Vec<CardData>) -> Tracker {
    let mut cards = deck_cards();
    cards.extend(extra);
    Tracker::new(Box::new(tiny_db(cards)))
        .with_rules(Box::new(repo_rules()))
        .with_deckstring(Box::new(HmDeckstring))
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

/// U-7：菲兹尔打出前的快照预览，手牌里有身份为空的实体时整块不出，不把少掉的列表当成完整快照。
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

/// U-7：苔丝重放其他职业的牌，卡库查不到职业的已打出牌拿不准，整块不出。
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
    t.cs.my_played.insert("P_1".into(), 1);
    let vm = t.dynamic_related("GIL_598").expect("苔丝的重放池");
    assert_eq!(names(&vm), vec!["P_1"]);
    assert_eq!(vm.unknown_count, None);
    t.cs.my_played.insert("NOT_IN_DB".into(), 1);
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
    let mut t = Tracker::new(Box::new(tiny_db(cards)))
        .with_rules(Box::new(repo_rules()))
        .with_deckstring(Box::new(HmDeckstring));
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
/// TS 的顺序是「抽牌池优先，顺带挂上 affectKind」——不是两块各出一份。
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
    start(&mut t);
    assert!(
        t.dynamic_related("AV_207")
            .is_some_and(|vm| vm.cards.is_empty()),
        "墓地为空时仍是 genpool 块（只是空池），不隐藏"
    );

    for (eid, id) in [(21, "M_DR"), (22, "M_1")] {
        t.feed_power_events(&[zone(eid, id, 1, "PLAY", "GRAVEYARD")], false, true);
    }
    let vm = t.dynamic_related("AV_207").expect("应出生成池");
    assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
    assert_eq!(vm.pool_source, Some(PoolSource::Died));
    assert_eq!(names(&vm), vec!["M_DR"], "只有亡语随从进复活池");
}

/// IR-A2-07：分支结果各带自己的来源。`VAC_457` 两支分别取我方 / 对手墓地，旧 VM 的分支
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
    let mut t = Tracker::new(Box::new(tiny_db(cards)))
        .with_rules(Box::new(repo_rules()))
        .with_deckstring(Box::new(HmDeckstring));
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

/// R22 N2 星光雏龙 / 超时空鳍侠：调度结束后的起手（不含幸运币，含这张牌自己）；调度还没结束、对手侧都不出。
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
    start(&mut t);
    let zone = |eid: i64, card_id: &str, from: &str, to: &str, setup: bool, mull: bool| {
        serde_json::from_value::<PowerEvent>(serde_json::json!({
            "type": "zone", "entityId": eid, "cardId": card_id, "controller": 1, "from": from,
            "to": to, "duringMulligan": mull, "beingPlayed": false, "setupPhase": setup,
            "premium": 0
        }))
        .expect("zone")
    };
    t.feed_power_events(
        &[
            zone(10, "TTN_718", "DECK", "HAND", true, false),
            zone(11, "A1", "DECK", "HAND", true, false),
            zone(12, "B2", "DECK", "HAND", true, false),
            zone(13, "C3", "DECK", "HAND", true, false),
            zone(70, "GAME_005", "CREATED", "HAND", true, false),
            zone(14, "D4", "DECK", "HAND", false, true),
            zone(13, "C3", "HAND", "DECK", false, true),
        ],
        false,
        true,
    );
    assert!(t.dynamic_related("TTN_718").is_none(), "调度还没结束");
    t.feed_power_events(&[zone(15, "E5", "DECK", "HAND", false, false)], false, true);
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
        t.dynamic_related_for("TTN_718", hm_core::types::MatchSide::Opp, None)
            .is_none(),
        "对手侧不出"
    );
}

/// R22b 幼虫三张：11 张职业幼虫去掉玩家当前职业那张；职业未识别时整块不出（U-7）。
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
/// 拉基没有统计又没有可靠卡面条件、或职业未识别时整块不出（U-7）。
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
    assert_eq!(metadata.game_build, "256589");
    assert!(
        metadata.notice.is_empty(),
        "范围是按职业、环境与费用筛出的确定结果，不附免责句"
    );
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
        },
    );
    db.assemble.insert(
        "BE_045".into(),
        AssembleCardPool {
            bases: games(&[("BE_008", 5)]),
            donors: games(&[("BE_861", 9), ("BE_994", 3)]),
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
    let ids = |b: &hm_core::types::DynamicRelatedBranchVM| -> Vec<String> {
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

/// IR-A2-09（⏳ 真机核实）：「亡者归来」（`LOE_026`）卡文「召唤 7 个在本局死亡的鱼人」不带
/// 「友方」，双方阵亡的鱼人都会被召唤；同表其余条目都写「友方」。旧实现只取我方墓地。
#[test]
fn anyfin_pool_reads_both_graveyards() {
    let mut t = tracker();
    start(&mut t);
    t.feed_power_events(
        &[
            zone(31, "MUR_1", 1, "PLAY", "GRAVEYARD"),
            zone(41, "MUR_2", 2, "PLAY", "GRAVEYARD"),
            zone(42, "M_1", 2, "PLAY", "GRAVEYARD"),
        ],
        false,
        true,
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

/// IR-A2-01：`CORE_EDR_001`（呓语魔橱，法师，`genPool{poolClasses:[MAGE],type:SPELL}`）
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
    // `{poolClasses:[MAGE], type:SPELL}`，按（费用，卡名）排序整列出现。要害是**不是**树妖那份
    // 梦境牌固定集——剥前缀撞表时这里拿到的正是 ["DREAM_01", "DREAM_02"]。
    let bookcase = t.dynamic_related("CORE_EDR_001").expect("魔橱应出生成池");
    assert_eq!(bookcase.kind, DynamicRelatedKind::Genpool);
    assert_eq!(
        names(&bookcase),
        vec![
            "EX1_145",
            "LOOT_211",
            "TLC_364",
            "SPELL_MAGE_1",
            "S_1",
            "DAL_173",
            "SPELL_MAGE_2",
            "AV_207",
        ],
        "CORE_EDR_001（魔橱）必须是法师法术，查表须先按精确 id 命中，\
         不能被剥前缀撞到树妖的表项"
    );
}

/// IR-A2-01：`TLC_479`（死烂巨口）卡文「亡语：随机召唤一只邪能野兽」，规则表原写成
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

/// IR-A2-04：`GDB_728` 星际研究员「战吼和法术迸发：抽一张圣契」。抽牌池原写成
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

/// IR-A2-05：B2-19 只把「已知身份的洗入牌」并进了生成池 `Deck` 源；同语义的抽牌池
/// （「抽一张 X / 从牌库召唤 X」）与 `deckAffect source:deck` 仍只看卡组条目。
/// `DAL_173` / `TIME_870` 等 5 张同时登记了抽牌池与生成池 `Deck` 源，抽牌池先命中，
/// B2-19 的修复对它们整段不可达。
#[test]
fn draw_pool_and_deck_affect_include_known_shuffled_cards() {
    let mut t = tracker();
    start(&mut t);
    import_deck(&mut t, &[(101, 2), (201, 1)]);
    t.feed_power_events(
        &[
            zone(15, "M_2", 1, "", "DECK"),
            zone(16, "S_2", 1, "", "DECK"),
        ],
        false,
        true,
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
    seed_mixed_hand(&mut t);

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

/// IR-A2-06：「另一职业」与 tess 同一个职业判定——多职业卡看 `classes`（含我方职业即不算
/// 他职业），单职业卡才看 `cardClass`。旧实现只看 `cardClass`：`END_*` 双职业牌（`cardClass`
/// 为空）永远判不成他职业，`cardClass=ROGUE, classes=[ROGUE, MAGE]` 在法师手里却被判成他职业。
#[test]
fn other_class_uses_the_classes_list_like_tess() {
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
    t.feed_power_events(
        &[
            zone(11, "M_1", 1, "DECK", "HAND"),
            zone(21, "END_X", 1, "", "HAND"),
            zone(22, "SCH_X", 1, "", "HAND"),
        ],
        false,
        true,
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

/// IR-A2-06-r2：直接进手牌的敌方复制——身份窃贼（`REV_253`）发现来的、思维窃取（`EX1_339`）
/// 复制的、心灵咒术师（`EX1_193`）复制的——都是凭空进手、CREATOR 指向那张复制卡。r5 把
/// 「从对手复制」与「另一职业」拆开后只认裂魂者与「抽到却不在卡组码里」两条证据，这些一张都
/// 不列（fail-closed 假阴性）。按「复制对手牌」的 creator 表（`deckAffect.json` 的
/// `copiedFromOpponentCreators`）认：核心系列变体剥前缀命中，只有 CREATOR_DBID 的按卡库反查。
#[test]
fn hand_copies_are_recognized_by_their_creator() {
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
    t.feed_power_events(
        &[
            zone(11, "M_1", 1, "DECK", "HAND"),
            // 身份窃贼（核心系列变体）发现来的对手牌：牧师牌
            zone_created_by(21, "P_1", "", "HAND", Some("CORE_REV_253"), None),
            // 思维窃取复制的对手牌：中立
            zone_created_by(22, "N_1", "", "HAND", Some("EX1_339"), None),
            // 心灵咒术师：只带 CREATOR_DBID；同职业（法师）的牌同样是从对手复制来的
            zone_created_by(23, "M_2", "", "HAND", None, Some(960)),
            // 对照：CREATOR 不是复制卡（发现 / 生成来的牌）
            zone_created_by(24, "P_2", "", "HAND", Some("LOOT_537"), None),
        ],
        false,
        true,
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

/// IR-A2-06-r1：牌库侧的已知洗入牌（`created`）只按 cardId 记张数、没有逐张来源，r5 起一律
/// 不算「从对手复制」——大主教本尼迪塔斯（`ICC_215`）洗进来的对手牌库复制在神秘访客（卡文不限
/// 区域，`includeDeck`）的列表里一张都不出。改为按实体记下牌库里的 CREATOR：有「复制对手牌」
/// 证据的逐张认出（CREATOR 在入库之后才补到的也算）；没有证据的洗入牌（`P_2`）照旧不列。
#[test]
fn rev246_lists_known_shuffled_copies_with_creator_evidence() {
    let mut t = tracker();
    seed_mixed_hand(&mut t);
    t.feed_power_events(
        &[
            // 大主教本尼迪塔斯：把对手牌库的复制洗进我的牌库（身份可见）
            zone_created_by(16, "P_3", "", "DECK", Some("ICC_215"), None),
            // 创建者标签在入库之后才补到（块外 TAG_CHANGE CREATOR → CreatorUpdate），核心系列变体
            zone(17, "P_4", 1, "", "DECK"),
            PowerEvent::CreatorUpdate {
                entity_id: 17,
                controller: 1,
                zone: "DECK".into(),
                creator_card_id: Some("CORE_ICC_215".into()),
                creator_dbf_id: None,
            },
        ],
        false,
        true,
    );
    let vm = t.dynamic_related("REV_246").expect("应出受影响列表");
    assert_eq!(
        names(&vm),
        vec!["COPY_M", "P_3", "P_4"],
        "牌库里带复制证据的已知洗入牌逐张列出；没有证据的 P_2 不列"
    );
    let vm = t.dynamic_related("JAIL_434").expect("应出受影响列表");
    assert_eq!(names(&vm), vec!["COPY_M"], "只看手牌的卡不列牌库里的复制");

    // 抽到手里：牌库侧不再计这张，手牌侧接上（它仍是从对手复制来的）
    t.feed_power_events(
        &[zone_created_by(
            16,
            "P_3",
            "DECK",
            "HAND",
            Some("ICC_215"),
            None,
        )],
        false,
        true,
    );
    let vm = t.dynamic_related("JAIL_434").expect("应出受影响列表");
    assert_eq!(names(&vm), vec!["COPY_M", "P_3"]);
    let vm = t.dynamic_related("REV_246").expect("应出受影响列表");
    assert_eq!(names(&vm), vec!["COPY_M", "P_3", "P_4"]);
}

/// 手牌与获得账都空时整块隐藏——包括神秘访客（未知复制数为 0 时没得可说）。
#[test]
fn provenance_rules_hide_when_nothing_qualifies() {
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
    t.feed_power_events(&[zone(11, "M_1", 1, "DECK", "HAND")], false, true);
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
/// 神秘访客整块不出（U-7）；不开 `includeDeck` 的同族规则照旧隐藏。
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
    let mut t = Tracker::new(Box::new(tiny_db(deck_cards())))
        .with_deckstring(Box::new(HmDeckstring))
        .with_now(Box::new(|| 0));
    start(&mut t);
    import_deck(&mut t, &[(101, 2)]);
    t.cs.my_hand.insert(11, "S_1".into());
    for id in ["EX1_145", "LOOT_211", "DAL_752", "DAL_173", "AV_207"] {
        assert!(t.dynamic_related(id).is_none(), "{id} 在空规则表下应静默");
    }
}

/// 铺一局「各种来源的手牌都有一张」的局面，六条来源谓词规则共用。
///
/// 全部走真事件，不直接写 `cs`：`myHandGained.foreign` 只有在
/// 「从自己牌库抽到、却不在卡组码里」这条路径上才会被置真，写死会把它绕过去。
///
/// | 实体 | 卡 | 怎么来的 | gained | copiedFromOpponent | otherClass |
/// | --- | --- | --- | --- | --- | --- |
/// | 11 | `M_1` 法师 | 卡组码里的牌，正常抽到 | 否 | 否 | 否 |
/// | 12 | `COPY_M` 法师 | 从牌库抽到但不在卡组码里（敌方复制） | 是 | **是**（来源确定） | 否 |
/// | 13 | `P_1` 牧师 | 凭空进手（发现 / 生成，没有 CREATOR 证据） | 是 | 否 | 是 |
/// | 14 | `N_1` 中立 | 凭空进手 | 是 | 否 | 否（中立不算他职业） |
/// | 15 | `P_2` 牧师 | 凭空进**牌库**（洗入，没有 CREATOR 证据） | 是 | 否 | 是 |
fn seed_mixed_hand(t: &mut Tracker) {
    start(t);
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
    t.feed_power_events(
        &[
            zone(11, "M_1", 1, "DECK", "HAND"),
            zone(12, "COPY_M", 1, "DECK", "HAND"),
            zone(13, "P_1", 1, "", "HAND"),
            zone(14, "N_1", 1, "", "HAND"),
            zone(15, "P_2", 1, "", "DECK"),
        ],
        false,
        true,
    );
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

/// 我方一侧带 CREATOR 的区位移动（敌方复制的来源证据在 CREATOR / CREATOR_DBID 上）。
fn zone_created_by(
    entity_id: i64,
    card_id: &str,
    from: &str,
    to: &str,
    creator: Option<&str>,
    creator_dbf: Option<i64>,
) -> PowerEvent {
    let mut ev = zone(entity_id, card_id, 1, from, to);
    if let PowerEvent::Zone {
        creator_card_id,
        creator_dbf_id,
        ..
    } = &mut ev
    {
        *creator_card_id = creator.map(str::to_owned);
        *creator_dbf_id = creator_dbf;
    }
    ev
}

/* ─────────────── IR2-I2-03：经典模式的收藏池生成 ─────────────── */

/// 格式感知的卡库替身：`collectible_pool` 按生产卡库（`hm-data` 的 `cards/db.rs`）的口径裁
/// `VANILLA`——经典只取 `VANILLA`，其余格式一律排除（共用替身 `MapCardsDb` 不看格式）。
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
        let classic = format == hm_core::cards_db::CardPoolFormat::Classic;
        self.0
            .collectible_pool(filter, format, klass)
            .into_iter()
            .filter(|c| (c.set.as_deref() == Some("VANILLA")) == classic)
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

/// IR2-I2-03：经典模式（`FT_CLASSIC`）的生成 / 发现池按经典池取——B2-05 只改了奥秘池，这里曾
/// 把经典当狂野，而狂野池恰好排除 `VANILLA`：候选一张经典卡都没有。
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

/// IR2-I2-03 的对照：狂野局照旧排除 `VANILLA`；竞技场的生成池按狂野（与有来源奥秘同口径，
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
    let mut t = Tracker::new(Box::new(tiny_db(cards)))
        .with_rules(Box::new(repo_rules()))
        .with_deckstring(Box::new(HmDeckstring));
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
        .dynamic_related_for("BOT_101", hm_core::types::MatchSide::Opp, None)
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
        .dynamic_related_for("BOT_101", hm_core::types::MatchSide::Opp, None)
        .expect("对手侧");
    let mut got = names(&opp);
    got.sort_unstable();
    assert_eq!(
        got,
        ["M_1", "OG_162", "OG_280", "SC_405"],
        "导入的对手卡组码就是对手的起始牌库：克苏恩组放行，其余组没有牌就不放行"
    );
}
