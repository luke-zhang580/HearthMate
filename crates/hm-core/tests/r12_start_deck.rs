//! “套牌中没有重复牌或法术牌”的条件区块，按英文 started with 的含义检查起始卡组。
//!
//! 孤胆游侠雷诺 `WW_0700` 等 9 张（HSJSON 256589 enUS "If your deck started with no duplicates"）与妖术长官 `JAIL_806`
//! （"If your deck started with no spells"）走 `poolRules.json` `deckCondition` 段的 `startDeck: true`：
//! 候选取导入卡组的起始张数（`DeckEntry::initial`），不随抽牌、洗入变化；标题用 `pop.conditionStartDupes` /
//! `pop.conditionStartSpells`，条件已满足仍是 `pop.conditionMet`。只看我方，卡组没导入 / 模型不可靠 / 带 Beatrix 的
//! merge 备牌区时不出。对照组是看当前牌库的雷诺·杰克逊 `LOE_011`（`duplicates: true`，zhCN「牌库」）。
//!
//! 区移动经 [`PowerLogParser`] 的场景行产生；规则表用仓库真表（`data/rules`）。洗入走真实的 `CREATED → DECK`
//! 记账（场上随从的 POWER 块里建一张已知牌进我方牌库 → `record_deck_entry` 记进 `created`），「模型不可靠」由打出
//! `deckModel.json` `taintOnPlay` 名单里的普瑞斯托女士 `SW_078` 触发（`note_my_play`），不直接写会话状态。

use hm_contract::types::{CardQueryContext, DynamicRelatedKind, HighlightTargetZone, MatchSide};
use hm_core::cards_db::CardData;
use hm_core::deckstring::{encode_deckstring, DeckDefinition, SideboardCard};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{dealt, lines, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

/* ───────────────────────────── 夹具 ───────────────────────────── */

/// 看起始卡组的 9 张“没有重复的牌”（用户 2026-11-07 19:40 裁定）。
const NO_DUPES: [&str; 9] = [
    "WW_0700", "DEEP_020", "DEEP_037", "WW_010", "WW_401", "WW_815", "WW_824", "WW_337", "WW_392",
];

/// 指挥官碧阿崔克丝 Commander Beatrix（`deckModel.json` 的 merge 备牌区：10 张复制组卡时进牌库；算不算起始卡组
/// 还没有真机证据，见 `Tracker::my_start_deck_copies`）。
const BEATRIX_DBF: i64 = 126_621;

/// 普瑞斯托女士 Lady Prestor（HSJSON 256589：6 费随从；`deckModel.json` `taintOnPlay`：打出后牌库里的随从全部变形）。
const PRESTOR: (&str, i64) = ("SW_078", 64_726);

fn card(id: &str, dbf: i64, cost: i64, card_type: &str) -> CardData {
    CardData {
        name: format!("卡{id}"),
        cost,
        card_class: Some("MAGE".into()),
        ..hm_core::test_support::scenario::card(id, dbf, card_type)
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

fn tracker() -> Tracker {
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards([
            card("WW_0700", 901, 8, "HERO"),
            card("JAIL_806", 902, 6, "MINION"),
            card("LOE_011", 903, 6, "MINION"),
            card("DEEP_037", 102_741, 6, "MINION"),
            card("DEEP_999t3", 104_579, 4, "SPELL"),
            CardData {
                races: Some(vec!["ELEMENTAL".into()]),
                ..card("ELEMENTAL", 904, 3, "MINION")
            },
            card("JAIL_397", BEATRIX_DBF, 5, "MINION"),
            card(PRESTOR.0, PRESTOR.1, 6, "MINION"),
            // 场上洗牌的来源随从（POWER 块的发起者），不在任何卡组里
            card("SRC", 401, 3, "MINION"),
            card("M_1", 101, 1, "MINION"),
            card("M_2", 102, 4, "MINION"),
            // 同一张牌的核心系列写法（`card-support-questions.md` Q16：两种写法都在时算不算重复没有证据）
            card("CORE_M_1", 111, 1, "MINION"),
            card("S_1", 201, 2, "SPELL"),
            card("S_2", 202, 3, "SPELL"),
            card("TWO_DROP", 301, 2, "MINION"),
        ])
    };
    Tracker::new(Box::new(db))
        .with_rules(Box::new(repo_rules()))
        .with_now(Box::new(|| 1_789_819_200_000))
}

/// 把若干 dbfId（含备牌区）组成卡组码并手动导入。
fn import_deck_with(t: &mut Tracker, cards: &[(i64, i64)], sideboards: Vec<SideboardCard>) {
    let def = DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: cards.to_vec(),
        sideboards,
    };
    let code = encode_deckstring(&def).expect("编码卡组码");
    t.set_active_deck(&code).expect("导入卡组码");
}

fn import_deck(t: &mut Tracker, cards: &[(i64, i64)]) {
    import_deck_with(t, cards, Vec::new());
}

/// 开局 + 认领本地玩家：解析器读 `CREATE_GAME` 与天梯形状的名字行（只打印本地玩家的真名）自己发 `GameStart` /
/// `LocalPlayer`（本地 = 1）；没有回合 / 区移动，条件区块不看牌库张数。
fn start(t: &mut Tracker) {
    let mut p = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut p), false, true);
}

/// 解析器开一局（本地玩家 1）：`deal` 的实体（`eid:card:controller:zone`）在开局发牌期建好，到第 2 个半回合。
fn begin(t: &mut Tracker, deal: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut p), false, true);
    log(
        &mut p,
        t,
        &(dealt(deal) + "@1 TURN=2\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_READY"),
    );
    p
}

/// 场景行经解析器喂给 tracker（一批）。
fn log(p: &mut PowerLogParser, t: &mut Tracker, text: &str) {
    t.feed_power_events(&lines(p, text), false, true);
}

/// 场上的 39=SRC 在一个 POWER 块里把已知身份的 `card` 洗进我方牌库（实体 `eid`，`CREATED → DECK`；写法同
/// `deck_model_fixes.rs` 的 `shuffled_in`）。
fn shuffled_in(eid: i64, card: &str) -> String {
    format!(">POWER 39 0\n+{eid} {card}\n:p=1\n:CREATOR=39\n:z=DECK\n.")
}

/// 条件区块：`(标题键, 按 id 排序的卡)`；整块不出为 `None`。
fn condition(t: &Tracker, id: &str, side: MatchSide) -> Option<(String, Vec<String>)> {
    t.deck_condition_for(id, side).map(|vm| {
        assert_eq!(vm.kind, DynamicRelatedKind::Drawpool, "{id}");
        let mut ids: Vec<String> = vm.cards.into_iter().map(|c| c.card_id).collect();
        ids.sort();
        (vm.title_key.expect("条件区块总带标题键"), ids)
    })
}

fn mine(t: &Tracker, id: &str) -> Option<(String, Vec<String>)> {
    condition(t, id, MatchSide::Me)
}

fn want(title: &str, ids: &[&str]) -> Option<(String, Vec<String>)> {
    Some((
        title.to_owned(),
        ids.iter().map(|id| (*id).to_owned()).collect(),
    ))
}

/* ───────────────────────────── 断言 ───────────────────────────── */

/// 孤胆游侠雷诺列出起始卡组里有两张及以上的牌（每张列一次）；抽走一张、洗入一张都改变当前牌库（雷诺·杰克逊跟着变），
/// 起始卡组的列表不变；对手侧不出。
#[test]
fn reno_lists_duplicates_in_the_starting_deck_not_the_current_one() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2), (102, 1), (201, 2), (202, 1)]);
    let mut p = begin(&mut t, "11:M_1:1:DECK 39:SRC:1:PLAY");
    let start_dupes = want("pop.conditionStartDupes", &["M_1", "S_1"]);
    assert_eq!(mine(&t, "WW_0700"), start_dupes);
    assert_eq!(
        mine(&t, "LOE_011"),
        want("pop.conditionBlockers", &["M_1", "S_1"]),
        "开局两边一致"
    );
    assert_eq!(condition(&t, "WW_0700", MatchSide::Opp), None);

    // 抽走一张随从甲：当前牌库只剩一张，雷诺·杰克逊不再列它；起始卡组照旧
    log(&mut p, &mut t, "@11 z=HAND");
    assert_eq!(
        t.deck_vm()
            .expect("卡组面板")
            .cards
            .iter()
            .find(|c| c.card_id == "M_1")
            .map(|c| (c.initial, c.remaining)),
        Some((2, 1)),
        "抽牌扣的是 remaining，initial 不动"
    );
    assert_eq!(mine(&t, "LOE_011"), want("pop.conditionBlockers", &["S_1"]));
    assert_eq!(mine(&t, "WW_0700"), start_dupes);

    // 场上的随从把一张已知的随从乙洗进牌库（CREATED → DECK 记进 `created`）：当前牌库里它成了两张，起始卡组里仍是一张
    log(&mut p, &mut t, &shuffled_in(40, "M_2"));
    assert_eq!(
        t.cs.created.get("M_2"),
        Some(&1),
        "用例前提：洗入经真实路径记进 created"
    );
    assert_eq!(
        mine(&t, "LOE_011"),
        want("pop.conditionBlockers", &["M_2", "S_1"])
    );
    assert_eq!(mine(&t, "WW_0700"), start_dupes);

    // 卡面详情同一条路（宿主给标题键）
    let query = CardQueryContext {
        side: MatchSide::Me,
        entity_id: None,
        match_started_at: t.match_started_at().expect("对局已开始"),
    };
    let detail = t.card_related_context("WW_0700", Some(&query));
    assert_eq!(
        detail.condition.and_then(|c| c.title_key).as_deref(),
        Some("pop.conditionStartDupes")
    );
    assert!(
        t.dynamic_related("WW_0700").is_none(),
        "条件区块不占原有区块的位置"
    );
}

#[test]
fn maruut_candidates_use_starting_duplicates_even_after_drawing_or_shuffling() {
    let set_context = |t: &mut Tracker| {
        t.feed_power_events(
            &[
                PowerEvent::GameMeta {
                    build_number: Some(258741),
                    game_type: Some("GT_RANKED".into()),
                    format_type: Some("FT_WILD".into()),
                    scenario_id: None,
                },
                PowerEvent::Hero {
                    player_id: 1,
                    hero_card_id: "HERO_08".into(),
                    card_class: Some("MAGE".into()),
                },
            ],
            false,
            true,
        );
    };
    let candidates = |t: &Tracker, side| {
        t.dynamic_related_for("DEEP_037", side, None).map(|pool| {
            pool.cards
                .into_iter()
                .map(|card| card.card_id)
                .collect::<Vec<_>>()
        })
    };
    let mut unknown_deck = tracker();
    start(&mut unknown_deck);
    set_context(&mut unknown_deck);
    let unknown = candidates(&unknown_deck, MatchSide::Me).expect("possible Elementals");
    assert!(unknown.iter().any(|id| id == "ELEMENTAL"));

    let mut duplicate_deck = tracker();
    import_deck(&mut duplicate_deck, &[(101, 2), (201, 1)]);
    let mut parser = begin(
        &mut duplicate_deck,
        "11:M_1:1:DECK 12:M_1:1:DECK 21:S_1:1:DECK",
    );
    set_context(&mut duplicate_deck);
    assert!(candidates(&duplicate_deck, MatchSide::Me).is_none());
    assert_eq!(
        duplicate_deck.dynamic_related("DEEP_999t3").map(|pool| {
            pool.cards
                .into_iter()
                .map(|card| card.card_id)
                .collect::<Vec<_>>()
        }),
        Some(unknown.clone()),
        "World Pillar Fragment has no starting-deck condition"
    );
    log(&mut parser, &mut duplicate_deck, "@11 z=HAND");
    assert_eq!(
        mine(&duplicate_deck, "LOE_011"),
        want("pop.conditionMet", &[])
    );
    assert!(candidates(&duplicate_deck, MatchSide::Me).is_none());

    let mut singleton_deck = tracker();
    import_deck(&mut singleton_deck, &[(101, 1), (201, 1)]);
    let mut parser = begin(
        &mut singleton_deck,
        "11:M_1:1:DECK 21:S_1:1:DECK 39:SRC:1:PLAY",
    );
    set_context(&mut singleton_deck);
    assert_eq!(
        candidates(&singleton_deck, MatchSide::Me),
        Some(unknown.clone())
    );
    log(&mut parser, &mut singleton_deck, &shuffled_in(40, "M_1"));
    assert_eq!(
        mine(&singleton_deck, "LOE_011"),
        want("pop.conditionBlockers", &["M_1"])
    );
    assert_eq!(candidates(&singleton_deck, MatchSide::Me), Some(unknown));
}

#[test]
fn current_deck_condition_highlights_only_the_remaining_blockers() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 1), (201, 2)]);
    let mut p = begin(&mut t, "11:M_1:1:DECK 39:SRC:1:PLAY");
    let query = CardQueryContext {
        side: MatchSide::Me,
        entity_id: None,
        match_started_at: t.match_started_at().expect("对局已开始"),
    };
    let deck_blockers = ["TIME_448", "TOY_374", "TIME_446"];
    for card_id in deck_blockers {
        let detail = t.card_related_context(card_id, Some(&query));
        let condition = detail.condition.expect("当前牌库条件");
        assert_eq!(
            condition.title_key.as_deref(),
            Some("pop.conditionBlockers")
        );
        let highlight = detail.highlight.expect("剩余随从描边");
        assert_eq!(highlight.targets.len(), 1, "{card_id}");
        let target = &highlight.targets[0];
        assert_eq!(target.card_id, "M_1");
        assert_eq!(target.zone, HighlightTargetZone::Deck);
        assert_eq!(target.side, MatchSide::Me);
    }
    let duplicate = t.card_related_context("LOE_011", Some(&query));
    assert_eq!(duplicate.highlight.unwrap().targets[0].card_id, "S_1");
    let starting = t.card_related_context("WW_0700", Some(&query));
    assert_eq!(starting.condition.unwrap().cards[0].card_id, "S_1");
    assert!(starting.highlight.is_none());

    log(&mut p, &mut t, "@11 z=HAND");
    for card_id in deck_blockers {
        let detail = t.card_related_context(card_id, Some(&query));
        let condition = detail.condition.expect("条件已满足");
        assert_eq!(condition.title_key.as_deref(), Some("pop.conditionMet"));
        let highlights = detail.highlight.expect("区域限定阻止通用同名高亮");
        assert!(
            highlights.scoped_only && highlights.cards.is_empty() && highlights.targets.is_empty(),
            "{card_id}"
        );
    }

    log(&mut p, &mut t, &shuffled_in(40, "M_2"));
    let shuffled = t.card_related_context("TIME_448", Some(&query));
    assert_eq!(shuffled.highlight.unwrap().targets[0].card_id, "M_2");
    let opposing = CardQueryContext {
        side: MatchSide::Opp,
        ..query
    };
    let unrelated = t.card_related_context("TIME_448", Some(&opposing));
    assert!(unrelated.condition.is_none());
    assert!(unrelated
        .highlight
        .is_none_or(|h| h.scoped_only && h.targets.is_empty() && h.cards.is_empty()));
}

/// 起始卡组没有重复时 9 张都给空列表 + “条件已满足”；复刻前缀的查询同样命中。
#[test]
fn nine_no_duplicate_cards_report_the_condition_met() {
    let mut t = tracker();
    start(&mut t);
    import_deck(&mut t, &[(101, 1), (102, 1), (201, 1), (202, 1)]);
    for id in NO_DUPES {
        assert_eq!(mine(&t, id), want("pop.conditionMet", &[]), "{id}");
    }
    assert_eq!(mine(&t, "CORE_WW_0700"), want("pop.conditionMet", &[]));
    import_deck(&mut t, &[(101, 1), (102, 2), (201, 1)]);
    for id in NO_DUPES {
        assert_eq!(
            mine(&t, id),
            want("pop.conditionStartDupes", &["M_2"]),
            "{id}"
        );
    }
}

/// 妖术长官列出起始卡组里的法术；一张法术都没有就是条件已满足，之后洗进牌库的法术不算。
#[test]
fn hexmarshal_lists_spells_in_the_starting_deck() {
    let mut t = tracker();
    let mut p = begin(&mut t, "39:SRC:1:PLAY");
    import_deck(&mut t, &[(101, 1), (201, 2), (202, 1)]);
    assert_eq!(
        mine(&t, "JAIL_806"),
        want("pop.conditionStartSpells", &["S_1", "S_2"])
    );
    assert_eq!(condition(&t, "JAIL_806", MatchSide::Opp), None);
    import_deck(&mut t, &[(101, 2), (102, 1)]);
    assert_eq!(mine(&t, "JAIL_806"), want("pop.conditionMet", &[]));
    // 场上的随从把一张已知的法术洗进牌库：当前牌库里有法术了，起始卡组里仍没有
    log(&mut p, &mut t, &shuffled_in(40, "S_2"));
    assert_eq!(
        t.cs.created.get("S_2"),
        Some(&1),
        "用例前提：洗入经真实路径记进 created"
    );
    assert_eq!(
        mine(&t, "JAIL_806"),
        want("pop.conditionMet", &[]),
        "洗入的法术不在起始卡组里"
    );
}

/// 卡组没导入、起始卡组里有卡库查不到的牌、或模型不可靠（导入的可能不是这副）时整块不出。「模型不可靠」由
/// 真实路径触发——打出手里的普瑞斯托女士 `SW_078`（`taintOnPlay`，整副牌库的随从变形）→ `note_my_play` 置
/// `my_deck_model_tainted`；它本局内不会再恢复（重新导入也不清），所以放在最后一步。
#[test]
fn start_deck_conditions_hide_without_a_reliable_imported_deck() {
    let mut t = tracker();
    let mut p = begin(&mut t, "50:SW_078:1:HAND");
    assert_eq!(mine(&t, "WW_0700"), None, "没导入卡组");
    assert_eq!(mine(&t, "JAIL_806"), None);
    let deck = [(101, 2), (201, 1), (PRESTOR.1, 1)];
    import_deck(&mut t, &deck);
    assert_eq!(
        mine(&t, "WW_0700"),
        want("pop.conditionStartDupes", &["M_1"])
    );
    import_deck(&mut t, &[(101, 2), (999, 1)]);
    assert_eq!(mine(&t, "WW_0700"), None, "卡库查不到的牌");
    t.clear_manual_deck();
    assert_eq!(mine(&t, "WW_0700"), None, "解绑后又没有卡组");
    import_deck(&mut t, &deck);
    assert_eq!(
        mine(&t, "WW_0700"),
        want("pop.conditionStartDupes", &["M_1"]),
        "重新导入可靠的卡组即恢复"
    );
    assert!(!t.cs.deck_model_tainted.mine, "用例前提：此前模型一直可靠");
    // 打出普瑞斯托女士：牌库里的随从全部变形，导入的牌表不再是牌库里的那副
    log(&mut p, &mut t, ">PLAY 50 0\n@50 z=PLAY\n.");
    assert!(
        t.cs.deck_model_tainted.mine,
        "用例前提：taintOnPlay 经 note_my_play 置了不可靠标记"
    );
    assert_eq!(mine(&t, "WW_0700"), None, "模型不可靠");
    assert_eq!(mine(&t, "JAIL_806"), None);
}

/// Commander Beatrix 组卡时并进牌库的 10 张复制算不算起始卡组还没有真机证据（`deckModel.json` 按 wiki 记「不算
/// 初始卡组」，zhCN 卡文却是「十张复制会加入你的套牌」，而条件卡文用「套牌」指起始卡组）：带 merge 备牌区的卡组，
/// 起始卡组条件整块隐藏；当前牌库条件的雷诺·杰克逊仍把它们计作重复。主卡组只是带着该牌时，
/// 备牌区没选牌时照常判。
#[test]
fn beatrix_merged_copies_hide_the_starting_deck_conditions() {
    let beatrix = |card| SideboardCard {
        card,
        owner: BEATRIX_DBF,
        count: 1,
    };
    let mut t = tracker();
    start(&mut t);
    import_deck_with(
        &mut t,
        &[(BEATRIX_DBF, 1), (101, 1), (102, 1)],
        vec![beatrix(301)],
    );
    assert_eq!(
        t.deck_vm()
            .expect("卡组面板")
            .cards
            .iter()
            .find(|c| c.card_id == "TWO_DROP")
            .map(|c| c.initial),
        Some(10),
        "复制已并进牌库"
    );
    assert_eq!(
        mine(&t, "WW_0700"),
        None,
        "并入的复制算不算起始卡组没有证据，不猜"
    );
    assert_eq!(mine(&t, "JAIL_806"), None);
    assert_eq!(
        mine(&t, "LOE_011"),
        want("pop.conditionBlockers", &["TWO_DROP"]),
        "当前牌库不受影响"
    );
    import_deck_with(
        &mut t,
        &[(BEATRIX_DBF, 1), (301, 2), (101, 1)],
        vec![beatrix(301)],
    );
    assert_eq!(
        mine(&t, "WW_0700"),
        None,
        "主卡组本身有重复也一样不出（整块一个口径）"
    );
    import_deck(&mut t, &[(BEATRIX_DBF, 1), (101, 1), (102, 1)]);
    assert_eq!(
        mine(&t, "WW_0700"),
        want("pop.conditionMet", &[]),
        "备牌区没选牌：没有并入的复制，照常判"
    );
    assert_eq!(mine(&t, "JAIL_806"), want("pop.conditionMet", &[]));
}

/// `card-support-questions.md` Q16：同一张牌的 `CORE_X` 与 `X` 两种写法都在起始卡组里时算不算重复没有证据，整块不出。
#[test]
fn both_prefix_forms_in_the_starting_deck_hide_the_block() {
    let mut t = tracker();
    start(&mut t);
    import_deck(&mut t, &[(101, 1), (111, 1), (201, 1)]);
    assert_eq!(mine(&t, "WW_0700"), None);
    assert_eq!(
        mine(&t, "JAIL_806"),
        want("pop.conditionStartSpells", &["S_1"]),
        "法术条件不看重复，不受影响"
    );
}
