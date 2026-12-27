//! Round 12 (`R12`) 全维度回归测试：
//! 覆盖 D1（计数器与光环）、D2（池/高亮/拼装）、D3（账本/信息泄露/奥秘/探底/手牌状态）与 D4（留牌个人口径/防跨切片泄漏）。

use std::path::PathBuf;

use hm_contract::counters::SpecialCounterId;
use hm_contract::types::{CardLiteVM, CardVM, DeckVM, MulliganDataSource};
use hm_core::cards_db::CardData;
use hm_core::log::power::PowerLogParser;
use hm_core::overlay_stage::{
    mulligan_deck_rows, ConstructedMulliganStageStat, MulliganStageInput, PersonalMulliganStageStat,
};
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, card, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::rules_api::RulesProvider;
use hm_core::tracker::Tracker;
use indexmap::IndexMap;
use serde_json::json;

fn rules() -> RuleSet {
    RuleSet::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules"),
    )
}

fn started_tracker(extra_cards: Vec<CardData>) -> (Tracker, PowerLogParser) {
    let mut cards = vec![card("HERO_08", 637, "HERO"), card("HERO_09", 813, "HERO")];
    cards[0].card_class = Some("MAGE".into());
    cards[1].card_class = Some("PRIEST".into());
    cards.extend(extra_cards);
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(cards)
    };
    let mut t = Tracker::new(Box::new(db))
        .with_rules(Box::new(rules()))
        .with_now(Box::new(|| 36_000_000));
    let mut p = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut p), false, true);
    assert_eq!(t.cs.my_player_id, 1);
    feed_script(
        &mut t,
        &mut p,
        "+4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
         +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5",
    );
    (t, p)
}

fn feed_script(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    let last = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    let closed = if last.starts_with(':') || last.starts_with(['+', '~', '!', '%']) {
        format!("{}\n@1 STEP=MAIN_ACTION\n", text.trim_end())
    } else {
        text.to_owned()
    };
    t.feed_power_events(&scenario::lines(p, &closed), false, true);
}

fn feed_raw(t: &mut Tracker, p: &mut PowerLogParser, lines: &[&str]) {
    let mut evs = Vec::new();
    for line in lines {
        p.handle_line_into(line, &mut evs);
    }
    t.feed_power_events(&evs, false, true);
}

#[test]
fn r12_p1_big_spells_uses_effective_cast_cost_and_ysondre_sees_grave() {
    let mut cheap_base = card("SP_4", 9101, "SPELL");
    cheap_base.cost = 4;
    let mut expensive_base = card("SP_6", 9102, "SPELL");
    expensive_base.cost = 6;
    let mut ysondre = card("EDR_465", 9103, "MINION");
    ysondre.cost = 7;

    let (mut t, mut p) = started_tracker(vec![cheap_base, expensive_base, ysondre]);
    feed_script(
        &mut t,
        &mut p,
        "+20 SP_6\n:p=1\n:t=SPELL\n:z=HAND\n:COST=4\n\
         +21 SP_4\n:p=1\n:t=SPELL\n:z=HAND\n:COST=5\n\
         +22 EDR_465\n:p=1\n:t=MINION\n:z=PLAY\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=5",
    );
    // 打出减费到 4 的 6 费法术：不得计入 >=5 费法术
    feed_script(&mut t, &mut p, ">PLAY 20 0\n@20 z=PLAY\n@20 z=GRAVEYARD\n.");
    let cvm = t.counters_vm().expect("counters vm");
    assert_eq!(
        cvm.my_big_spells, None,
        "减费至 4 费的原 6 费法术不得计入大法术"
    );

    // 打出涨费到 5 的 4 费法术：应计入 >=5 费法术
    feed_script(&mut t, &mut p, ">PLAY 21 0\n@21 z=PLAY\n@21 z=GRAVEYARD\n.");
    let cvm = t.counters_vm().expect("counters vm");
    assert_eq!(
        cvm.my_big_spells,
        Some(1),
        "涨费至 5 费的原 4 费法术应按实付费用计入大法术"
    );

    // 伊森德雷死亡进坟场后 ysondre_synergy 仍应保持开启
    feed_script(&mut t, &mut p, "@22 z=GRAVEYARD");
    let cvm = t.counters_vm().expect("counters vm");
    assert_eq!(
        cvm.my_ysondre_synergy,
        Some(true),
        "伊森德雷死进坟场后仍需激活计数协同"
    );
}

#[test]
fn r12_p1_bashana_tracks_batches_and_exhausts_when_treants_leave() {
    let mut bashana = card("MEND_046", 9110, "MINION");
    bashana.cost = 4;
    let mut treant = card("MEND_046t", 9111, "MINION");
    treant.cost = 3;
    let (mut t, mut p) = started_tracker(vec![bashana, treant]);
    feed_script(
        &mut t,
        &mut p,
        "+20 MEND_046\n:p=1\n:t=MINION\n:z=HAND\n@1 STEP=MAIN_ACTION\n@1 TURN=5",
    );
    // 打出巴沙纳 MEND_046，生成 1 张树人 MEND_046t 进入我方手牌
    feed_script(
        &mut t,
        &mut p,
        ">PLAY 20 0\n@20 z=PLAY\n+30 MEND_046t\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=20\n:COST=3\n.",
    );
    let slot_active = t
        .extra_counters()
        .slots
        .get(&SpecialCounterId::Bashana)
        .map(|s| (s.mine.value, s.mine.synergy));
    assert_eq!(slot_active, Some((Some(12), true)));

    // 打出该批次树人（耗费 3 费）后批次内已无存活树人 -> 巴沙纳剩余法力归零且不再激活协同
    feed_script(&mut t, &mut p, ">PLAY 30 0\n@30 z=PLAY\n.");
    let slot_done = t
        .extra_counters()
        .slots
        .get(&SpecialCounterId::Bashana)
        .map(|s| (s.mine.value, s.mine.synergy));
    assert_eq!(slot_done, Some((Some(0), false)));
}

#[test]
fn r12_p3_zero_info_leaks_across_copy_and_hide() {
    let mut secret_card = card("MY_SECRET_FACE", 9201, "SPELL");
    secret_card.name = "我方机密牌".into();
    let godfrey = card("JAIL_509", 9202, "MINION");

    let (mut t, mut p) = started_tracker(vec![secret_card, godfrey]);
    feed_script(
        &mut t,
        &mut p,
        "+20 MY_SECRET_FACE\n:p=1\n:t=SPELL\n:z=HAND\n\
         +30\n:p=2\n:z=DECK\n\
         +31 MY_SECRET_FACE\n:p=2\n:t=SPELL\n:z=HAND\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=4",
    );

    // 1. COPIED_FROM_ENTITY_ID 指向我方手牌 20 的对手牌库隐藏实体 30：不得从我方手牌泄露卡面
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=30 tag=COPIED_FROM_ENTITY_ID value=20",
        ],
    );
    assert!(
        !t.cs.history.deck_known.opp.contains_key(&30),
        "隐藏的对手牌库实体不得借 COPIED_FROM_ENTITY_ID 泄露我方手牌卡号"
    );

    // 2. HIDE_ENTITY / REVEALED=0 隐藏对手手牌 31：opp_hand 必须清掉卡号
    let opp_before = t.opp_vm();
    assert_eq!(
        opp_before
            .hand
            .iter()
            .find(|c| c.entity_id == 31)
            .and_then(|c| c.card_id.as_deref()),
        Some("MY_SECRET_FACE")
    );
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:02.0000000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=31 tag=ZONE value=HAND",
        ],
    );
    let opp_after = t.opp_vm();
    let card31 = opp_after
        .hand
        .iter()
        .find(|c| c.entity_id == 31)
        .expect("31 still in opp hand");
    assert!(
        card31.card_id.is_none(),
        "HIDE_ENTITY 后对手手牌必须清除已泄露的 card_id：{card31:?}"
    );
    assert_ne!(card31.known, Some(true));
}

#[test]
fn r12_p3_real_immolate_tags_and_opponent_suppression() {
    let mut c1 = card("CS2_029", 9301, "SPELL");
    c1.name = "火球术".into();
    let mut c2 = card("CS2_023", 9302, "SPELL");
    c2.name = "奥术智慧".into();
    let (mut t, mut p) = started_tracker(vec![c1, c2]);
    feed_script(
        &mut t,
        &mut p,
        "+20 CS2_029\n:p=1\n:t=SPELL\n:z=HAND\n\
         +30 CS2_023\n:p=2\n:t=SPELL\n:z=HAND\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=4",
    );
    // 我方手牌 20 挂真实 IMMOLATING=1, IMMOLATESTAGE=2 -> 剩余 2 回合；
    // 对手手牌 30 挂 IMMOLATING=1, IMMOLATESTAGE=1 且 SUPPRESS_IMMOLATE_VISUAL_FOR_OPPONENT=1 -> 对手不显示倒计时
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=2505 value=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=2600 value=2",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=30 tag=2505 value=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=30 tag=2600 value=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=30 tag=4213 value=1",
        ],
    );
    let my_hand = t.deck_vm().and_then(|d| d.hand).unwrap_or_default();
    let my20 = my_hand
        .iter()
        .find(|c| c.entity_id == 20)
        .expect("20 in hand");
    assert_eq!(my20.immolate_turns, Some(2));

    let opp = t.opp_vm();
    let opp30 = opp
        .hand
        .iter()
        .find(|c| c.entity_id == 30)
        .expect("30 in opp hand");
    assert_eq!(
        opp30.immolate_turns, None,
        "SUPPRESS_IMMOLATE_VISUAL_FOR_OPPONENT=1 必须抑制对手手牌焚烧倒计时"
    );
}

#[test]
fn r12_p3_dredge_marks_opp_hand_drawn_from_dredged_deck_entity() {
    let mut dr = card("TSC_001", 9310, "SPELL");
    dr.name = "探底牌".into();
    let (mut t, mut p) = started_tracker(vec![dr]);
    feed_script(
        &mut t,
        &mut p,
        "+20\n:p=2\n:z=DECK\n+21 TSC_001\n:p=2\n:t=SPELL\n:z=HAND\n@1 STEP=MAIN_ACTION\n@1 TURN=4",
    );
    // 对手打出带 DREDGE(2332) 标签的牌，在 POWER 块中通过 META_DATA HISTORY_TARGET 指向牌库实体 20
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=21 tag=2332 value=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=POWER Entity=21 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     META_DATA - Meta=HISTORY_TARGET Data=0 InfoCount=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -         Info[0] = 20",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - BLOCK_END",
            "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=ZONE value=HAND",
        ],
    );
    let opp = t.opp_vm();
    let card20 = opp
        .hand
        .iter()
        .find(|c| c.entity_id == 20)
        .expect("20 drawn to opp hand");
    assert_eq!(
        card20.dredged,
        Some(true),
        "对手抽起被探底的牌必须标 dredged=true"
    );
}

#[test]
fn r12_p3_hand_buff_meta_data_target_narrows_opp_hand_pool() {
    let mut outfitter = card("CFM_026", 9320, "MINION");
    outfitter.card_class = Some("PALADIN".into());
    let mut p_minion = card("P_MIN", 9321, "MINION");
    p_minion.card_class = Some("PRIEST".into());
    p_minion.collectible = true;
    let mut p_spell = card("P_SPL", 9322, "SPELL");
    p_spell.card_class = Some("PRIEST".into());
    p_spell.collectible = true;

    let (mut t, mut p) = started_tracker(vec![outfitter, p_minion, p_spell]);
    t.cs.meta.format_type = Some("FT_WILD".into());
    feed_script(
        &mut t,
        &mut p,
        "+20\n:p=2\n:z=DECK\n+21 CFM_026\n:p=2\n:t=MINION\n:z=HAND\n@1 STEP=MAIN_ACTION\n@1 TURN=4\n@20 z=HAND",
    );
    // 对手打出 CFM_026（只 Buff 随从），POWER 块内以 META_DATA Meta=TARGET 指向手牌 20（无显式附魔）
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=POWER Entity=21 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     META_DATA - Meta=TARGET Data=0 InfoCount=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -         Info[0] = 20",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    let opp = t.opp_vm();
    let card20 = opp
        .hand
        .iter()
        .find(|c| c.entity_id == 20)
        .expect("20 in opp hand");
    assert_eq!(
        card20.known_card_type.as_deref(),
        Some("MINION"),
        "CFM_026 META_DATA TARGET 命中必须推断对手手牌为 MINION"
    );
}

#[test]
fn r12_p3_hand_stat_change_uses_weapon_durability_and_skips_assembled_minion() {
    let mut weapon = card("WPN_1", 9330, "WEAPON");
    weapon.attack = Some(3);
    weapon.durability = Some(2);
    weapon.health = None;
    let mut assembled = card("BE_500", 9331, "MINION");
    assembled.attack = Some(1);
    assembled.health = Some(1);
    let mut part1 = card("PART_A", 9332, "MINION");
    part1.attack = Some(4);
    part1.health = Some(5);
    let mut part2 = card("PART_B", 9333, "MINION");
    part2.attack = Some(1);
    part2.health = Some(1);
    let (mut t, mut p) = started_tracker(vec![weapon, assembled, part1, part2]);
    feed_script(
        &mut t,
        &mut p,
        "+20 WPN_1\n:p=1\n:t=WEAPON\n:z=HAND\n:ATK=4\n:DURABILITY=3\n\
         +21 BE_500\n:p=1\n:t=MINION\n:z=HAND\n:ATK=5\n:HEALTH=6\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=4",
    );
    t.cs.assembled.insert(21, [9332, 9333]);
    let hand = t.deck_vm().and_then(|d| d.hand).unwrap_or_default();
    let w20 = hand
        .iter()
        .find(|c| c.entity_id == 20)
        .expect("weapon in hand");
    assert_eq!(
        w20.stat_change,
        Some([1, 1]),
        "武器手牌属性变化必须用 durability 而不是 health"
    );
    let a21 = hand
        .iter()
        .find(|c| c.entity_id == 21)
        .expect("assembled in hand");
    assert_eq!(
        a21.stat_change, None,
        "拼装卡不得以占位白板身材误算手牌 Buff 差值"
    );
}

#[test]
fn r12_p3_kingslayer_whiff_rules_loaded() {
    let r = rules();
    assert!(r.is_silent_deck_removal("TIME_875t"));
    assert!(!r.is_silent_deck_removal("CS2_029"));
}

#[test]
fn r12_p4_mulligan_personal_promotes_metrics_and_blocks_cross_slice_fallback() {
    let deck = DeckVM {
        cards: vec![
            CardVM {
                card_id: "CARD_A".into(),
                name: "牌甲".into(),
                cost: 2,
                initial: 2,
                remaining: 2,
                ..CardVM::default()
            },
            CardVM {
                card_id: "CARD_B".into(),
                name: "牌乙".into(),
                cost: 3,
                initial: 1,
                remaining: 1,
                ..CardVM::default()
            },
        ],
        mulligan_hand: Some(vec![CardLiteVM {
            card_id: "CARD_A".into(),
            name: "牌甲".into(),
            cost: 2,
            pos: Some(1),
            ..CardLiteVM::default()
        }]),
        ..DeckVM::default()
    };
    let meta = json!({
        "CARD_A": { "mullKeep": 70.0, "mullWr": 58.0, "wr": 57.0, "mullKeepN": 5000 },
        "CARD_B": { "mullKeep": 40.0, "mullWr": 48.0, "wr": 47.0, "mullKeepN": 4000 }
    });
    let constructed_vm = hm_contract::types::CloudConstructedVM {
        archetype_id: Some(42),
        aggregate: false,
        ..hm_contract::types::CloudConstructedVM::default()
    };
    let cloud = json!({
        "constructed": constructed_vm
    });
    let mut personal = IndexMap::new();
    personal.insert(
        "CARD_A".into(),
        PersonalMulliganStageStat {
            offered: 10,
            kept: 8,
            kept_wins: 6,
            kept_decided: 8,
            baseline_wr: Some(50.0),
            source: hm_contract::presentation::UiText::raw("personal"),
        },
    );
    let mut scoped_obs = IndexMap::new();
    scoped_obs.insert(
        "CARD_A".into(),
        ConstructedMulliganStageStat {
            entry: hm_contract::types::MetaStatEntry {
                mull_keep: Some(66.0),
                mull_wr: Some(55.0),
                mull_keep_n: Some(1200),
                ..Default::default()
            },
            baseline: Some((52.0, 4000)),
        },
    );
    let empty_sources = json!({});

    // 1. Personal 模式：把个人数据提升到主列（keep_pct / wr_impact），清空 personal_* / drawn_wr
    let input_personal = MulliganStageInput {
        hand: deck.mulligan_hand.as_deref().unwrap_or_default(),
        meta: &meta,
        sources: &empty_sources,
        sample: false,
        cloud: Some(&cloud),
        has_local: true,
        personal: Some(&personal),
        arena: None,
        constructed_observations: Some(&scoped_obs),
        miss_key: None,
        data_source: MulliganDataSource::Personal,
    };
    let p_rows = mulligan_deck_rows(&deck, &input_personal);
    let row_a = p_rows.iter().find(|r| r.card_id == "CARD_A").unwrap();
    assert_eq!(row_a.keep_pct, Some(80.0));
    assert_eq!(row_a.wr_impact, Some(25.0));
    assert_eq!(
        row_a.personal_keep, None,
        "Personal 模式不得重复填 personal_keep"
    );
    assert_eq!(
        row_a.personal_wr_impact, None,
        "Personal 模式不得重复填 personal_wr_impact"
    );
    assert_eq!(row_a.drawn_wr, None);
    assert_eq!(row_a.sample, Some(10));

    // 2. Community 模式且存在非聚合切片观测：CARD_B 缺席切片时不得回落污染 i.meta 跨切片数据
    let input_community = MulliganStageInput {
        data_source: MulliganDataSource::Community,
        ..input_personal
    };
    let c_rows = mulligan_deck_rows(&deck, &input_community);
    let row_b = c_rows.iter().find(|r| r.card_id == "CARD_B").unwrap();
    assert_eq!(
        row_b.keep_pct, None,
        "非聚合切片激活时缺席卡牌不得回落到 i.meta 跨切片数据"
    );
    assert_eq!(row_b.wr_impact, None);
    assert_eq!(row_b.drawn_wr, None);
}

#[test]
fn r12_p2_zombeast_crafters_match_hunter_and_neutral_beasts_up_to_5() {
    let rs = rules();
    for crafter in ["TLC_EVENT_400", "ICC_828p", "RLK_821"] {
        let filter = rs
            .gen_pool()
            .gen_pool_of(crafter)
            .expect("zombeast genPool rule");
        let hunter_5 = hm_core::rules::gen_pool::GenPoolCard {
            id: Some("END_015".into()),
            card_type: Some("MINION".into()),
            races: Some(vec!["BEAST".into()]),
            card_class: Some("HUNTER".into()),
            cost: 5,
            ..Default::default()
        };
        let neutral_1 = hm_core::rules::gen_pool::GenPoolCard {
            id: Some("CS3_037".into()),
            card_type: Some("MINION".into()),
            races: Some(vec!["BEAST".into()]),
            card_class: Some("NEUTRAL".into()),
            cost: 1,
            ..Default::default()
        };
        let expensive_6 = hm_core::rules::gen_pool::GenPoolCard {
            cost: 6,
            ..hunter_5.clone()
        };
        let druid_beast = hm_core::rules::gen_pool::GenPoolCard {
            card_class: Some("DRUID".into()),
            ..hunter_5.clone()
        };
        // 即使由德鲁伊触发围攻城门，仍按猎人+中立 <=5 费野兽池展开
        assert!(
            hm_core::rules::gen_pool::card_matches_gen_pool(&hunter_5, filter, Some("DRUID")),
            "{crafter} 必须命中 5 费猎人野兽 END_015"
        );
        assert!(
            hm_core::rules::gen_pool::card_matches_gen_pool(&neutral_1, filter, Some("DRUID")),
            "{crafter} 必须命中 1 费中立野兽 CS3_037"
        );
        assert!(
            !hm_core::rules::gen_pool::card_matches_gen_pool(&expensive_6, filter, Some("HUNTER")),
            "{crafter} 不得命中 >5 费野兽"
        );
        assert!(
            !hm_core::rules::gen_pool::card_matches_gen_pool(&druid_beast, filter, Some("DRUID")),
            "{crafter} 不得命中德鲁伊职业野兽"
        );
    }
}

#[test]
fn r12_p3_hidden_deck_steal_taints_and_settles_on_opponent_play() {
    let mut a = card("CS2_029", 315, "SPELL");
    a.name = "火球术".into();
    let mut b = card("CS2_023", 555, "SPELL");
    b.name = "奥术智慧".into();
    let (mut t, mut p) = started_tracker(vec![a, b]);
    let code = hm_core::deckstring::encode_deckstring(&hm_core::deckstring::DeckDefinition {
        format: 1,
        heroes: vec![637],
        cards: vec![(315, 2), (555, 1)],
        sideboards: Vec::new(),
    })
    .expect("encode test deckstring");
    t.set_active_deck(&code).expect("set active deck");
    feed_script(
        &mut t,
        &mut p,
        "+20\n:p=1\n:z=DECK\n+21\n:p=1\n:z=DECK\n+22\n:p=1\n:z=DECK\n@1 STEP=MAIN_ACTION\n@1 TURN=4",
    );
    // 对手匿名从我方牌库偷走 1 张（饥荒仪式式 CONTROLLER 换控 + ZONE=HAND）
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=CONTROLLER value=2",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=ZONE value=HAND",
        ],
    );
    let d1 = t.deck_vm().expect("deck vm");
    let sum1: i64 = d1.cards.iter().map(|c| c.remaining).sum();
    let pending1 = t.cs.pending_deck_exit.values().filter(|x| x.mine).count() as i64;
    assert_eq!(d1.total_remaining, 2);
    assert_eq!(sum1, 3);
    assert_eq!(pending1, 1);
    assert_eq!(sum1 - pending1, d1.total_remaining);
    assert_eq!(d1.model_tainted, Some(true));

    // 对手随后揭示并打出被偷的牌 20 (CS2_029)：立即补扣对应行并解除污染
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:02.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=20 CardID=CS2_029",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
            "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    let d2 = t.deck_vm().expect("deck vm");
    let sum2: i64 = d2.cards.iter().map(|c| c.remaining).sum();
    assert_eq!(d2.total_remaining, 2);
    assert_eq!(sum2, 2);
    assert_eq!(d2.model_tainted, None);
}
