//! 多分支生成池按支给未知数：纠缠宿命 `TIME_432`（"Discover a copy of a card from your deck and one from
//! your opponent's."）的两支分别取我方 / 对手牌库，Firestone 19.3.2
//! `libs/game-state/src/lib/services/cards/intertwined-fate.ts` 用 `knownDeckCardIds` 原样列双方牌库、
//! 没有类型谓词——所以两支不再限 `types`，牌库里的地标 / 英雄牌也是候选。
//!
//! 身份被游戏隐藏的牌（我方牌库里没揭示的洗入牌、对手牌库里卡库查不到的牌）确定在各自那一支里，
//! 每支自己带 `unknownCount`（契约 `DynamicRelatedBranchVM`），整块多于一支时不再给合计——合计分不到某一支，
//! 界面按支画背面牌。单支 / 无分支的整块 `unknownCount` 照旧。
//!
//! 事件一律由场景行经解析器产生（开局用 `scenario::ranked_header`，本地玩家由解析器自己认出）。

use hm_contract::types::{
    CardQueryContext, DynamicRelatedBranchVM, DynamicRelatedKind, DynamicRelatedVM, MatchSide,
    PoolSource,
};
use hm_core::cards_db::CardData;
use hm_core::deckstring::{encode_deckstring, DeckDefinition};
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{dealt, lines, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use indexmap::IndexMap;
use std::path::PathBuf;

/* ───────────────────────────── 夹具 ───────────────────────────── */

fn repo_rules() -> RuleSet {
    let rules = RuleSet::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules"),
    );
    assert!(
        rules.rule_data_issues().is_empty(),
        "仓库规则表应当干净：{:?}",
        rules.rule_data_issues()
    );
    rules
}

fn card(id: &str, dbf: i64, name: &str, cost: i64, card_type: &str, klass: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id: dbf,
        name: name.into(),
        cost,
        card_type: Some(card_type.into()),
        card_class: Some(klass.into()),
        collectible: true,
        ..CardData::default()
    }
}

/// 对手牌表里有一张卡库查不到的牌（dbfId 299）：导入后它按「身份未知」计。
const OPP_UNLISTED_DBF: i64 = 299;

fn cards() -> Vec<CardData> {
    vec![
        card("TIME_432", 120_001, "纠缠宿命", 3, "SPELL", "PRIEST"),
        // 追踪术：现有的单支 `source: deck` 池（"Discover a card from your deck"）
        card("DS1_184", 120_002, "追踪术", 1, "SPELL", "HUNTER"),
        card("HERO_09", 813, "安度因·乌瑞恩", 0, "HERO", "PRIEST"),
        // 我方卡组：四种类型各一张，地标 / 英雄牌证明类型不再限
        card("MY_S", 101, "我方法术", 1, "SPELL", "PRIEST"),
        card("MY_M", 102, "我方随从", 2, "MINION", "PRIEST"),
        card("MY_LOC", 103, "我方地标", 4, "LOCATION", "PRIEST"),
        card("MY_HERO", 104, "我方英雄牌", 7, "HERO", "PRIEST"),
        // 对手牌表
        card("OPP_LOC", 201, "对手地标", 2, "LOCATION", "MAGE"),
        card("OPP_M", 202, "对手随从", 3, "MINION", "MAGE"),
        card("OPP_HERO", 203, "对手英雄牌", 8, "HERO", "MAGE"),
        // 场上把身份隐藏的牌洗进我方牌库的随从
        card("SRC", 301, "洗牌者", 2, "MINION", "NEUTRAL"),
    ]
}

fn tracker() -> Tracker {
    tracker_with_rules(repo_rules())
}

fn tracker_with_rules(rules: RuleSet) -> Tracker {
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(cards())
    };
    Tracker::new(Box::new(db))
        .with_rules(Box::new(rules))
        .with_now(Box::new(|| 1_789_819_200_000))
}

fn deck_code(cards: &[(i64, i64)]) -> String {
    let def = DeckDefinition {
        format: 2,
        heroes: vec![813],
        cards: cards.to_vec(),
        sideboards: Vec::new(),
    };
    encode_deckstring(&def).expect("编码卡组码")
}

/// 我方卡组：纠缠宿命一张（起手就在手里）加四种类型的牌各一张。
fn import_my_deck(t: &mut Tracker) {
    t.set_active_deck(&deck_code(&[
        (120_001, 1),
        (101, 1),
        (102, 1),
        (103, 1),
        (104, 1),
    ]))
    .expect("导入卡组码");
}

/// 对手牌表：三张卡库认识的牌加一张卡库查不到的。
fn import_opp_deck(t: &mut Tracker) {
    t.import_opponent_deck(&deck_code(&[
        (201, 1),
        (202, 1),
        (203, 1),
        (OPP_UNLISTED_DBF, 1),
    ]))
    .expect("导入对手牌表");
}

/// 场景行经解析器喂给 tracker（一批）。
fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    t.feed_power_events(&lines(p, text), false, true);
}

/// 解析器开一局（天梯头：本地玩家由名字行认出为 1 号），`deal` 的实体在开局发牌期建好，到第 3 回合我方行动。
fn begin(t: &mut Tracker, deal: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut p), false, true);
    log(
        t,
        &mut p,
        &(dealt(deal) + "@50 z=HAND\n@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1"),
    );
    p
}

/// 实体 50 先在牌库；begin 明确给出 DECK→HAND 的起手抽牌，不能用 CREATED→HAND 冒充牌库消耗。
/// 洗牌者在我场上（39），其余我方牌库四张、对手牌库四张都还没揭示身份。
const DEAL: &str = "50:TIME_432:1:DECK 39:SRC:1:PLAY \
                    11::1:DECK 12::1:DECK 13::1:DECK 14::1:DECK \
                    21::2:DECK 22::2:DECK 23::2:DECK 24::2:DECK";

/// 洗牌者在自己的 POWER 块里把两张身份隐藏的牌洗进我方牌库。
const SHUFFLE_TWO_HIDDEN: &str =
    ">POWER 39 0\n+40\n:p=1\n:CREATOR=39\n:z=DECK\n+41\n:p=1\n:CREATOR=39\n:z=DECK\n.";

/// 卡面详情入口（`get-card-details`）的动态区块：查询方是我方、实体就是手里那张。
fn details(t: &Tracker, card_id: &str, entity_id: Option<i64>) -> Option<DynamicRelatedVM> {
    let query = CardQueryContext {
        side: MatchSide::Me,
        entity_id,
        match_started_at: t.match_started_at().expect("局内"),
    };
    let detail = t.card_related_context(card_id, Some(&query));
    assert_eq!(detail.query_side, Some(MatchSide::Me), "查询被接受");
    detail.dynamic
}

fn ids(cards: &[hm_contract::types::CardLiteVM]) -> Vec<&str> {
    cards.iter().map(|c| c.card_id.as_str()).collect()
}

fn branch<'a>(vm: &'a DynamicRelatedVM, label: &str) -> &'a DynamicRelatedBranchVM {
    vm.branches
        .as_deref()
        .unwrap_or_default()
        .iter()
        .find(|b| b.label == label)
        .unwrap_or_else(|| panic!("缺 {label} 支：{:?}", vm.branches))
}

/* ───────────────────────────── 断言 ───────────────────────────── */

/// 两支都出：我方支列牌库里身份已知的牌（含地标 / 英雄牌）、带两张洗入牌的背面数；对手支列导入牌表里
/// 卡库认识的三张、带一张查不到的背面数；整块不给合计，顶层 `cards` / `poolSource` 仍是第一支的。
#[test]
fn intertwined_fate_gives_each_deck_branch_its_own_unknown_count() {
    let mut t = tracker();
    import_my_deck(&mut t);
    let mut p = begin(&mut t, DEAL);
    // 对手导入属于本局；CREATE_GAME 会清掉上一局的导入状态。
    import_opp_deck(&mut t);
    log(&mut t, &mut p, SHUFFLE_TWO_HIDDEN);

    let vm = details(&t, "TIME_432", Some(50)).expect("应出两支牌库池");
    assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
    let labels: Vec<&str> = vm
        .branches
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|b| b.label.as_str())
        .collect();
    assert_eq!(labels, ["mine", "opp"]);

    let mine = branch(&vm, "mine");
    assert_eq!(mine.pool_source, Some(PoolSource::Deck));
    assert_eq!(
        ids(&mine.cards),
        ["MY_S", "MY_M", "MY_LOC", "MY_HERO"],
        "我方牌库里身份已知的牌全列，地标 / 英雄牌不再被类型限制剔掉"
    );
    assert_eq!(mine.unknown_count, Some(2), "两张洗入牌身份隐藏，归我方支");

    let opp = branch(&vm, "opp");
    assert_eq!(opp.pool_source, Some(PoolSource::OppDeck));
    assert_eq!(
        ids(&opp.cards),
        ["OPP_LOC", "OPP_M", "OPP_HERO"],
        "对手牌表里卡库认识的牌全列，含地标 / 英雄牌"
    );
    assert_eq!(
        opp.unknown_count,
        Some(1),
        "卡库查不到的那张按身份未知计，归对手支"
    );

    assert_eq!(
        vm.unknown_count, None,
        "两支各有归属，整块不再给分不清归属的合计"
    );
    assert_eq!(ids(&vm.cards), ids(&mine.cards), "顶层 cards 仍是第一支");
    assert_eq!(vm.pool_source, Some(PoolSource::Deck));

    let wire = serde_json::to_value(&vm).expect("序列化");
    assert_eq!(wire["branches"][0]["unknownCount"], serde_json::json!(2));
    assert_eq!(wire["branches"][1]["unknownCount"], serde_json::json!(1));
    assert!(
        wire.get("unknownCount").is_none(),
        "整块的合计缺省不写出：{wire}"
    );
}

/// 没导入对手牌表：对手牌库里一张身份都不知道，但每一张都确定在对手支里——对手支照出，列表为空、背面牌 = 对手
/// 牌库张数（与单支的对手牌库池同口径）；我方支不受影响。
#[test]
fn opponent_branch_without_an_imported_list_is_all_backs() {
    let mut t = tracker();
    import_my_deck(&mut t);
    let mut p = begin(&mut t, DEAL);
    log(&mut t, &mut p, SHUFFLE_TWO_HIDDEN);

    let vm = details(&t, "TIME_432", Some(50)).expect("应出两支牌库池");
    let mine = branch(&vm, "mine");
    assert_eq!(ids(&mine.cards), ["MY_S", "MY_M", "MY_LOC", "MY_HERO"]);
    assert_eq!(mine.unknown_count, Some(2));
    let opp = branch(&vm, "opp");
    assert!(
        opp.cards.is_empty(),
        "没有已知的对手牌库牌：{:?}",
        ids(&opp.cards)
    );
    assert_eq!(
        opp.unknown_count,
        Some(4),
        "对手牌库四张都是确定在池里的背面牌"
    );
    assert_eq!(vm.unknown_count, None);
}

/// 我方没绑卡组：我方牌库列不出来，我方支整支不出；只剩对手一支时整块的合计就是这一支的未知数
/// （界面按单支画背面牌）。
#[test]
fn a_single_remaining_branch_keeps_the_block_total() {
    let mut t = tracker();
    let mut p = begin(&mut t, DEAL);
    import_opp_deck(&mut t);
    log(&mut t, &mut p, SHUFFLE_TWO_HIDDEN);

    let vm = details(&t, "TIME_432", Some(50)).expect("对手支还能看");
    let labels: Vec<&str> = vm
        .branches
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|b| b.label.as_str())
        .collect();
    assert_eq!(labels, ["opp"], "我方卡组没导入：我方支不出，不是整块隐藏");
    let opp = branch(&vm, "opp");
    assert_eq!(ids(&opp.cards), ["OPP_LOC", "OPP_M", "OPP_HERO"]);
    assert_eq!(opp.unknown_count, Some(1));
    assert_eq!(vm.unknown_count, Some(1), "只剩一支：整块合计 = 这一支的");
    assert_eq!(vm.pool_source, Some(PoolSource::OppDeck));
}

/// 单支池照旧：追踪术 `DS1_184`（`source: deck`，不限类型）没有分支，整块的 `unknownCount` 仍是我方牌库里
/// 身份隐藏的张数，列表里同样有地标 / 英雄牌。
#[test]
fn single_source_deck_pools_keep_the_block_unknown_count() {
    let mut t = tracker();
    import_my_deck(&mut t);
    let mut p = begin(&mut t, DEAL);
    log(&mut t, &mut p, SHUFFLE_TWO_HIDDEN);

    let vm = details(&t, "DS1_184", None).expect("应出牌库发现池");
    assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
    assert!(vm.branches.is_none(), "{:?}", vm.branches);
    assert_eq!(vm.pool_source, Some(PoolSource::Deck));
    assert_eq!(ids(&vm.cards), ["MY_S", "MY_M", "MY_LOC", "MY_HERO"]);
    assert_eq!(vm.unknown_count, Some(2));
}

/// Player identity is known, but no zone count has been observed yet. A
/// missing opponent count cannot be turned into an empty, complete pool.
#[test]
fn opponent_branch_without_an_observed_count_is_hidden() {
    let mut t = tracker();
    import_my_deck(&mut t);
    let mut p = PowerLogParser::new();
    let events = ranked_header(&mut p);
    t.feed_power_events(&events, false, true);
    log(
        &mut t,
        &mut p,
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(t.cs.my_player_id, 1);
    assert!(
        !t.cs.counts.deck_known.opp,
        "the log has no opponent deck count"
    );
    let vm = details(&t, "TIME_432", None).expect("the local branch remains available");
    let branches = vm.branches.as_ref().expect("deck branches");
    assert_eq!(
        branches
            .iter()
            .map(|b| b.label.as_str())
            .collect::<Vec<_>>(),
        ["mine"]
    );
    assert!(!branch(&vm, "mine").cards.is_empty());
}

/// A known zone size does not establish that its hidden cards are minions.
/// This intentionally constrained pool exercises the membership guard without
/// changing the production rule for Intertwined Fate.
#[test]
fn hidden_opponent_cards_with_uncertain_membership_hide_only_that_branch() {
    let filter = serde_json::json!({
        "schema": "hearthmate.rules.genPool/1",
        "gameBuild": "256589",
        "manual": { "src": "membership boundary fixture", "verified": "2026-11-08", "rules": {
            "TIME_432": { "branches": [
                { "label": "mine", "filter": { "source": "deck" } },
                { "label": "opp", "filter": { "source": "oppDeck", "type": "MINION" } }
            ] }
        } }
    });
    let rules = RuleSet::from_texts(&IndexMap::from([(
        "genPool.json".into(),
        filter.to_string(),
    )]));
    let mut t = tracker_with_rules(rules);
    import_my_deck(&mut t);
    let mut p = begin(&mut t, DEAL);
    log(&mut t, &mut p, SHUFFLE_TWO_HIDDEN);
    assert!(t.cs.counts.deck_known.opp);
    assert_eq!(t.cs.counts.deck.opp, 4);
    let vm = details(&t, "TIME_432", Some(50)).expect("the local branch remains available");
    let branches = vm.branches.as_ref().expect("deck branches");
    assert_eq!(
        branches
            .iter()
            .map(|b| b.label.as_str())
            .collect::<Vec<_>>(),
        ["mine"]
    );
    assert_eq!(branch(&vm, "mine").unknown_count, Some(2));
    assert_eq!(
        ids(&branch(&vm, "mine").cards),
        ["MY_S", "MY_M", "MY_LOC", "MY_HERO"]
    );
}
