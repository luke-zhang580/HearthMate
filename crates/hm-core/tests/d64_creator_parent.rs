//! 对手手牌来源标记（`card-support-questions.md` Q29）：日志里的 `CREATOR` 是附魔 / 衍生时，界面按
//! `deckModel.json` 的 `creatorDisplayParents` 只用于胶囊卡名和卡图锚点；候选先看原始创建者的确定身份规则；
//! 卡面点名的确定牌按 `genPool.json` 手写段的 `ids` 池给候选；来源账本仍按原始 `CREATOR` 判（找牌类的附魔在
//! `unreliableCreators` 里，抽到的牌不算本局生成）。
//!
//! 依据：Firestone 19.3.2 `libs/game-state/src/lib/services/cards/gift-creators.ts` / `card-tutors.ts` 的表义，
//! 卡号链与卡面按 HSJSON 256589。规则取仓库真表（`data/rules`），卡库是合成的最小库（只给卡名 / 类型 / 费用），
//! 事件全部经解析器产生：`ranked_header` 开局（本地玩家 1，对手 2）+ 场景行。实体 id 按创建顺序递增分配：
//! 对手起始牌库 20–21，场上来源 80–89，之后生成的牌从 90 起。

use std::path::PathBuf;

use hm_contract::types::{MatchSide, OppHandCardVM, OppHandOrigin};
use hm_core::cards_db::CardData;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, pool_cards, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;

fn rules() -> RuleSet {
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

fn card(id: &str, dbf_id: i64, name: &str, card_type: &str, cost: i64) -> CardData {
    CardData {
        name: name.into(),
        cost,
        card_class: Some("NEUTRAL".into()),
        collectible: card_type != "ENCHANTMENT",
        ..hm_core::test_support::scenario::card(id, dbf_id, card_type)
    }
}

/// 卡名用中文（HSJSON zhCN），断言胶囊显示的就是父卡名。双方英雄只为让对手的 playerId 可解析。
fn cards() -> Vec<CardData> {
    vec![
        card("HERO_08", 637, "吉安娜·普罗德摩尔", "HERO", 0),
        card("HERO_09", 813, "安度因·乌瑞恩", "HERO", 0),
        card("FIR_919", 115_646, "永燃火凤", "MINION", 4),
        card("FIR_919e", 126_379, "永燃", "ENCHANTMENT", 0),
        card("CATA_570", 123_006, "莫卓克", "MINION", 10),
        card("CATA_570e", 125_515, "灭世", "ENCHANTMENT", 0),
        card("EDR_102", 115_300, "狡诈拷问者", "MINION", 4),
        card("EDR_102t", 115_323, "黑暗之赐", "SPELL", 0),
        card("TIME_054", 120_955, "时空艇长", "MINION", 4),
        card("GAME_005", 1746, "幸运币", "SPELL", 0),
        card("TIME_020", 120_074, "布洛克斯加", "MINION", 2),
        card("TIME_020t5t", 120_169, "奔逃的恐惧卫士", "MINION", 4),
        card("TTN_481", 98_223, "拉登", "MINION", 10),
        card("CATA_591", 9010, "Spellbook", "LOCATION", 3),
        card("CATA_591e", 9011, "Spellbook effect", "ENCHANTMENT", 0),
        card("TLC_515", 9012, "Map", "SPELL", 2),
        card("TLC_515e", 9013, "Map effect", "ENCHANTMENT", 0),
        card("CS2_053", 9014, "Far Sight", "SPELL", 3),
        card("SYNTH_CHILD", 9015, "Synthetic effect", "ENCHANTMENT", 0),
        card("SW_433", 9040, "Quest", "SPELL", 1),
        card("SW_433t2", 9041, "Quest final step", "SPELL", 0),
        card("SW_433t3", 9042, "Quest reward", "MINION", 5),
        card("PLAIN_SRC", 9001, "普通生成者", "MINION", 3),
        card("M_GEN", 9002, "生成的随从", "MINION", 2),
    ]
}

/// 开一局：`ranked_header`（CREATE_GAME + 两名玩家 + 只印本地战网名 → 解析器自己给出 LocalPlayer 1），
/// 双方英雄在场、对手两张隐藏起始牌建在牌库，调度结束，第 3 个半回合我方行动。
fn start() -> (Tracker, PowerLogParser) {
    start_with_rules(rules())
}

fn start_with_rules(rules: RuleSet) -> (Tracker, PowerLogParser) {
    start_with_cards(rules, cards())
}

fn start_with_cards(rules: RuleSet, cards: Vec<CardData>) -> (Tracker, PowerLogParser) {
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(cards)
    };
    // 与 `scenario::ctx` 的 `match_started_at` 同一时钟，卡图弹层的上下文才会被接受
    let mut t = Tracker::new(Box::new(db))
        .with_rules(Box::new(rules))
        .with_now(Box::new(|| 36_000_000));
    let mut p = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut p), false, true);
    scenario::power(
        &mut p,
        &mut t,
        "+4 HERO_08\n:t=H\n:p=1\n:z=PLAY\n+5 HERO_09\n:t=H\n:p=2\n:z=PLAY\n\
         @2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n\
         +20\n:z=DECK\n:p=2\n+21\n:z=DECK\n:p=2\n@1 STEP=BEGIN_MULLIGAN\n@1 STEP=MAIN_READY\n\
         @1 TURN=3\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    (t, p)
}

#[test]
fn ley_walker_links_his_random_leyline_to_the_matching_deathrattle() {
    let mut db = cards();
    db.extend([
        card("MEND_501", 123_496, "魔力行者", "MINION", 3),
        card("MEND_500", 123_495, "迸发魔网", "SPELL", 4),
        card("MEND_502", 123_504, "晶化魔网", "SPELL", 5),
        card("MEND_504", 123_508, "魔网枢纽", "SPELL", 2),
    ]);
    let (mut t, mut p) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_STANDARD".into()),
        scenario_id: None,
    });
    scenario::power(
        &mut p,
        &mut t,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+80 MEND_501\n:p=2\n:t=M\n:z=HAND\n\
         >PLAY 80 0\n@80 z=PLAY\n.\n+81 MEND_501\n:p=2\n:t=M\n:z=PLAY\n\
         @80 z=GRAVEYARD\n>TRIGGER 80 0 DEATHRATTLE\n\
         SUB_SPELL_START - SpellPrefabGUID=MEND_505_Arcanomicon_SpawnToHand_Super:e3fb64c686961724f880586d2430aa2c Source=0 TargetCount=0\n\
         +90\n:p=2\n:z=HAND\n:ZONE_POSITION=1\n@90 DISPLAYED_CREATOR=80\n\
         SUB_SPELL_END\n.\n>TRIGGER 80 0 DEATHRATTLE\n\
         +91\n:p=2\n:z=HAND\n:ZONE_POSITION=2\n@91 DISPLAYED_CREATOR=81\n.\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let hand = t.opp_vm().hand;
    let hidden = hand.iter().find(|row| row.entity_id == 90).unwrap();
    assert!(hidden.card_id.is_none());
    assert_eq!(hidden.creator_card_id.as_deref(), Some("MEND_501"));
    assert_eq!(hidden.live_creator_pool, Some(true));
    let wrong_source = hand.iter().find(|row| row.entity_id == 91).unwrap();
    assert!(wrong_source.live_creator_pool.is_none());

    let detail = t.card_related_context("MEND_501", Some(&scenario::ctx(MatchSide::Opp, Some(90))));
    let pool = detail.dynamic.expect("hidden Leyline candidates");
    assert_eq!(
        pool.cards
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["MEND_504", "MEND_500", "MEND_502"]
    );
    let played = |t: &Tracker| {
        t.opponent_row_details("MEND_501", Some(&scenario::ctx(MatchSide::Opp, None)))
    };
    assert!(played(&t).trigger_reveals.is_empty());

    scenario::power(
        &mut p,
        &mut t,
        "~91 MEND_502\n:t=S\n:p=2\n:z=HAND\n:CREATOR=81\n@1 STEP=MAIN_ACTION\n\
         ~90 MEND_504\n:t=S\n:p=2\n:z=HAND\n:COST=1\n:CREATOR=80\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let row = played(&t);
    assert!(row.played_reveals.is_empty());
    assert_eq!(row.trigger_reveals.len(), 1);
    assert_eq!(row.trigger_reveals[0].card_id, "MEND_504");
}

#[test]
fn drink_server_keeps_only_the_full_drink_from_its_own_deathrattle() {
    let mut db = cards();
    db.extend([
        card("VAC_461", 109_334, "饮品侍者", "MINION", 2),
        card("VAC_520", 106_369, "银樽海韵", "SPELL", 1),
        card("VAC_916", 106_433, "神圣佳酿", "SPELL", 1),
        card("VAC_404", 106_521, "夜影花茶", "SPELL", 1),
        card("VAC_323", 106_532, "麦芽岩浆", "SPELL", 2),
        card("VAC_338", 107_767, "腱力金杯", "SPELL", 1),
        card("VAC_951", 107_923, "“健康”饮品", "SPELL", 3),
        card("VAC_916t2", 107_066, "神圣佳酿", "SPELL", 1),
    ]);
    let (mut t, mut p) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(
        &mut p,
        &mut t,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+80 VAC_461\n:p=2\n:t=M\n:z=HAND\n\
         >PLAY 80 0\n@80 z=PLAY\n.\n+81 VAC_461\n:p=2\n:t=M\n:z=PLAY\n\
         @80 z=GRAVEYARD\n>TRIGGER 80 0 DEATHRATTLE\n\
         +90\n:p=2\n:z=HAND\n:ZONE_POSITION=1\n@90 DISPLAYED_CREATOR=80\n\
         +91\n:p=2\n:z=HAND\n:ZONE_POSITION=2\n@91 DISPLAYED_CREATOR=81\n.\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let hand = t.opp_vm().hand;
    let hidden = hand.iter().find(|row| row.entity_id == 90).unwrap();
    assert!(hidden.card_id.is_none());
    assert_eq!(hidden.creator_card_id.as_deref(), Some("VAC_461"));
    assert_eq!(hidden.live_creator_pool, Some(true));
    let wrong_source = hand.iter().find(|row| row.entity_id == 91).unwrap();
    assert!(wrong_source.live_creator_pool.is_none());

    let detail = t.card_related_context("VAC_461", Some(&scenario::ctx(MatchSide::Opp, Some(90))));
    let pool = detail.dynamic.expect("full Drink candidates");
    let candidates = pool
        .cards
        .iter()
        .map(|card| card.card_id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        candidates,
        ["VAC_520", "VAC_916", "VAC_404", "VAC_323", "VAC_338", "VAC_951"]
            .into_iter()
            .collect()
    );
    let played =
        |t: &Tracker| t.opponent_row_details("VAC_461", Some(&scenario::ctx(MatchSide::Opp, None)));
    assert!(played(&t).trigger_reveals.is_empty());

    scenario::power(
        &mut p,
        &mut t,
        "~91 VAC_404\n:t=S\n:p=2\n:z=HAND\n:CREATOR=81\n@1 STEP=MAIN_ACTION\n\
         ~90 VAC_916\n:t=S\n:p=2\n:z=HAND\n:COST=1\n:CREATOR=80\n@1 STEP=MAIN_ACTION\n\
         >PLAY 90 0\n@90 z=PLAY\n+92 VAC_916t2\n:t=S\n:p=2\n:z=HAND\n:CREATOR=90\n\
         @92 DISPLAYED_CREATOR=90\n@90 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let row = played(&t);
    assert!(row.played_reveals.is_empty());
    assert_eq!(row.trigger_reveals.len(), 1);
    assert_eq!(row.trigger_reveals[0].card_id, "VAC_916");
}

#[test]
fn sized_hand_copies_require_their_own_play_and_birth_tag() {
    let mut db = cards();
    db.extend([
        card("MIS_025", 106_232, "复制鬼才", "MINION", 5),
        card("MIS_025t", 108_628, "复制鬼才", "MINION", 1),
        card("MIS_025t1", 108_629, "复制鬼才", "MINION", 8),
        card("TOY_307", 102_784, "甜蜜雪灵", "MINION", 3),
        card("TOY_307t", 102_785, "甜蜜雪灵", "MINION", 1),
    ]);
    let (mut t, mut p) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(
        &mut p,
        &mut t,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+80 MIS_025\n:p=2\n:t=M\n:z=HAND\n\
         +81 MIS_025\n:p=2\n:t=M\n:z=PLAY\n+82 TOY_307\n:p=2\n:t=M\n:z=HAND\n\
         >PLAY 80 0\n@80 z=PLAY\n\
         +90\n:p=2\n:z=HAND\n:DISPLAYED_CREATOR=80\n:CREATED_BY_MINIATURIZE=80\n\
         +91\n:p=2\n:z=HAND\n:385=80\n:3434=80\n\
         +92\n:p=2\n:z=HAND\n:DISPLAYED_CREATOR=80\n\
         +93\n:p=2\n:z=HAND\n:DISPLAYED_CREATOR=80\n:3433=80\n:3434=80\n\
         +94\n:p=2\n:z=HAND\n:DISPLAYED_CREATOR=80\n:3433=80\n.\n\
         >PLAY 82 0\n@82 z=PLAY\n\
         +95\n:p=2\n:z=HAND\n:3433=82\n>POWER 82 0\n\
         +96\n:p=2\n:z=HAND\n:DISPLAYED_CREATOR=82\n.\n.\n\
         +97\n:p=2\n:z=DECK\n:3433=82\n@97 z=HAND\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let current_card = |t: &Tracker, entity| {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|card| card.entity_id == entity)
            .unwrap_or_else(|| panic!("Missing hand entity {entity}"))
    };
    assert_eq!(current_card(&t, 90).card_id.as_deref(), Some("MIS_025t"));
    assert_eq!(current_card(&t, 91).card_id.as_deref(), Some("MIS_025t1"));
    assert_eq!(current_card(&t, 94).card_id.as_deref(), Some("MIS_025t"));
    assert_eq!(current_card(&t, 95).card_id.as_deref(), Some("TOY_307t"));
    assert_eq!(
        current_card(&t, 95).creator_card_id.as_deref(),
        Some("TOY_307")
    );
    for entity in [92, 93, 96, 97] {
        assert!(hand_card(&t, entity).card_id.is_none(), "slot {entity}");
    }
    scenario::power(
        &mut p,
        &mut t,
        "@90 DISPLAYED_CREATOR=81\n~91 MIS_025t1\n:p=2\n:t=M\n:z=HAND\n:CREATOR=80\n\
         >PLAY 94 0\n~94 M_GEN\n:p=2\n:t=M\n:z=PLAY\n:CREATOR=80\n.\n\
         >PLAY 95 0\n~95 TOY_307t\n:p=2\n:t=M\n:z=PLAY\n.\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert!(hand_card(&t, 90).card_id.is_none());
    assert_eq!(current_card(&t, 91).card_id.as_deref(), Some("MIS_025t1"));
    let played = t.opponent_row_details("MIS_025", Some(&scenario::ctx(MatchSide::Opp, None)));
    assert_eq!(played.played_reveals.len(), 1);
    assert_eq!(played.played_reveals[0].card_id, "MIS_025t1");
    assert!(t.opp_vm().played.iter().any(|row| row.card_id == "M_GEN"));
    let snowflurry = t.opponent_row_details("TOY_307", Some(&scenario::ctx(MatchSide::Opp, None)));
    assert_eq!(snowflurry.played_reveals.len(), 1);
    assert_eq!(snowflurry.played_reveals[0].card_id, "TOY_307t");
}

#[test]
fn feral_gibberer_tracks_only_copies_from_its_own_hero_attack() {
    let mut db = cards();
    db.push(card("LOOT_218", 45_547, "凶猛的聒噪怪", "MINION", 1));
    let (mut t, mut p) = start_with_cards(rules(), db);
    scenario::power(
        &mut p,
        &mut t,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@1 TURN=4\n\
         +70 M_GEN\n:p=1\n:t=M\n:z=PLAY\n+75 PET_2_2\n:p=2\n:z=COSMETIC\n\
         +80 LOOT_218\n:p=2\n:t=M\n:z=HAND\n+81 LOOT_218\n:p=2\n:t=M\n:z=PLAY\n\
         +82\n:p=2\n:z=DECK\n\
         >PLAY 80 0\n@80 z=PLAY\n.\n\
         >ATTACK 80 4\n>TRIGGER 80 0\n\
         +90\n:p=2\n:z=HAND\n:CREATOR=80\n:DISPLAYED_CREATOR=80\n\
         +91\n:p=2\n:z=HAND\n:CREATOR=81\n:DISPLAYED_CREATOR=80\n\
         @82 z=HAND\n.\n>TRIGGER 81 0\n\
         +92\n:p=2\n:z=HAND\n:CREATOR=81\n:DISPLAYED_CREATOR=81\n.\n.\n\
         >ATTACK 80 4\n@70 DEFENDING=1\n>TRIGGER 80 0\n\
         +93\n:p=2\n:z=HAND\n:CREATOR=80\n:DISPLAYED_CREATOR=80\n.\n.\n\
         >TRIGGER 80 0\n+94\n:p=2\n:z=HAND\n:CREATOR=80\n:DISPLAYED_CREATOR=80\n.\n\
         >ATTACK 80 4\n.\n>TRIGGER 75 0\n.\n>TRIGGER 80 0\n\
         +95 LOOT_218\n:p=2\n:t=M\n:z=HAND\n@95 DISPLAYED_CREATOR=80\n\
         +96\n:p=2\n:z=HAND\n.\n\
         >ATTACK 80 4\n.\n@1 TURN=5\n>TRIGGER 80 0\n\
         +97\n:p=2\n:z=HAND\n:CREATOR=80\n:DISPLAYED_CREATOR=80\n.\n\
         @1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let copy = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|row| row.entity_id == 90)
        .unwrap();
    assert_eq!(copy.card_id.as_deref(), Some("LOOT_218"));
    assert_eq!(copy.creator_card_id.as_deref(), Some("LOOT_218"));
    assert_eq!(copy.origin, OppHandOrigin::Created);
    for entity in [82, 91, 92, 93, 94, 96, 97] {
        hand_card(&t, entity);
    }
    let row = |t: &Tracker| {
        t.opponent_row_details("LOOT_218", Some(&scenario::ctx(MatchSide::Opp, None)))
    };
    assert_eq!(row(&t).trigger_reveals.len(), 1);
    assert_eq!(row(&t).trigger_reveals[0].card_id, "LOOT_218");
    scenario::power(
        &mut p,
        &mut t,
        ">PLAY 90 0\n~90 LOOT_218\n:p=2\n:t=M\n:z=PLAY\n.\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert_eq!(row(&t).trigger_reveals.len(), 2);
    assert!(row(&t)
        .trigger_reveals
        .iter()
        .all(|face| face.card_id == "LOOT_218"));
}

fn sabretooth_board() -> (Tracker, PowerLogParser) {
    let mut db = cards();
    db.extend([
        card("TLC_247", 118_235, "原始剑齿豹", "MINION", 4),
        card("WW_331", 100_101, "奇迹推销员", "MINION", 1),
    ]);
    let (mut t, mut p) = start_with_cards(rules(), db);
    scenario::power(
        &mut p,
        &mut t,
        "@1 TURN=4\n@3 CURRENT_PLAYER=1\n\
         +63 WW_331\n:p=1\n:t=M\n:HEALTH=2\n:z=PLAY\n\
         +64 M_GEN\n:p=1\n:t=M\n:HEALTH=2\n:z=PLAY\n\
         +72 PET_2_2\n:p=2\n:z=COSMETIC\n\
         +129 TLC_247\n:p=2\n:t=M\n:HEALTH=3\n:z=HAND\n>PLAY 129 0\n@129 z=PLAY\n.\n\
         +130 TLC_247\n:p=2\n:t=M\n:HEALTH=3\n:z=PLAY\n\
         @129 CARD_TARGET=63\n@63 LAST_AFFECTED_BY=129",
        1,
    );
    (t, p)
}

const SABRETOOTH_HIT: &str = concat!(
    "META_DATA - Meta=DAMAGE Data=5 InfoCount=1\nInfo[0] = 63\n",
    "@63 LAST_AFFECTED_BY=129\n@63 DAMAGE=5\n"
);

#[test]
fn primal_sabretooth_copy_waits_for_the_creator_of_the_same_lethal_attack() {
    let (mut t, mut p) = sabretooth_board();
    scenario::power(
        &mut p,
        &mut t,
        &format!(
            ">ATTACK 129 63\n{SABRETOOTH_HIT}.\n\
             >TRIGGER 72 0 TRIGGER_VISUAL\n@72 PET_SMALL_XP_TRIGGER_COUNT=4\n.\n\
             >TRIGGER 129 0 TRIGGER_VISUAL\n+136\n:p=2\n:z=HAND\n@136 ZONE_POSITION=1"
        ),
        1,
    );
    hand_card(&t, 136);
    scenario::power(&mut p, &mut t, "@136 DISPLAYED_CREATOR=129\n.", 1);
    let copy = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|row| row.entity_id == 136)
        .expect("the copied entity is still in hand");
    assert_eq!(copy.card_id.as_deref(), Some("WW_331"));
    assert_eq!(copy.creator_card_id.as_deref(), Some("TLC_247"));
    assert_eq!(copy.origin, OppHandOrigin::Created);

    scenario::power(
        &mut p,
        &mut t,
        ">DEATHS 1 0\n@63 z=GRAVEYARD\n.\n\
         >PLAY 136 0\n~136 WW_331\n:p=2\n:t=M\n:z=PLAY\n:CREATOR=129\n:DISPLAYED_CREATOR=129\n.",
        1,
    );
    let details = t.opponent_row_details("TLC_247", Some(&scenario::ctx(MatchSide::Opp, None)));
    assert_eq!(details.trigger_reveals.len(), 1);
    assert_eq!(details.trigger_reveals[0].card_id, "WW_331");
}

#[test]
fn primal_sabretooth_copy_uses_only_current_combat_and_explicit_creator_evidence() {
    let complete = format!(">ATTACK 129 63\n{SABRETOOTH_HIT}.\n");
    let nested = format!(">ATTACK 129 63\n{SABRETOOTH_HIT}");
    let stale_attribution = concat!(
        ">ATTACK 129 63\nMETA_DATA - Meta=DAMAGE Data=5 InfoCount=1\nInfo[0] = 63\n",
        "@63 DAMAGE=5\n.\n"
    );
    let wrong_attacker = concat!(
        ">ATTACK 129 63\nMETA_DATA - Meta=DAMAGE Data=5 InfoCount=1\nInfo[0] = 63\n",
        "@63 LAST_AFFECTED_BY=130\n@63 DAMAGE=5\n.\n"
    );
    let nonlethal = concat!(
        ">ATTACK 129 63\nMETA_DATA - Meta=DAMAGE Data=1 InfoCount=1\nInfo[0] = 63\n",
        "@63 LAST_AFFECTED_BY=129\n@63 DAMAGE=1\n.\n"
    );
    for (case, attack, between, trigger, tags, expect) in [
        (
            "nested trigger",
            nested.as_str(),
            "",
            ">TRIGGER 129 0",
            "@136 DISPLAYED_CREATOR=129\n",
            Some("WW_331"),
        ),
        (
            "stale damage source",
            stale_attribution,
            "",
            ">TRIGGER 129 0",
            "@136 DISPLAYED_CREATOR=129\n",
            None,
        ),
        (
            "missing damage packet",
            ">ATTACK 129 63\n@63 LAST_AFFECTED_BY=129\n@63 DAMAGE=5\n.\n",
            "",
            ">TRIGGER 129 0",
            "@136 DISPLAYED_CREATOR=129\n",
            None,
        ),
        (
            "another attacker",
            wrong_attacker,
            "",
            ">TRIGGER 129 0",
            "@136 DISPLAYED_CREATOR=129\n",
            None,
        ),
        (
            "nonlethal damage",
            nonlethal,
            "",
            ">TRIGGER 129 0",
            "@136 DISPLAYED_CREATOR=129\n",
            None,
        ),
        (
            "defender stayed alive",
            complete.as_str(),
            "@63 HEALTH=7\n",
            ">TRIGGER 129 0",
            "@136 DISPLAYED_CREATOR=129\n",
            None,
        ),
        (
            "unrelated trigger",
            complete.as_str(),
            ">TRIGGER 130 0\n.\n",
            ">TRIGGER 129 0",
            "@136 DISPLAYED_CREATOR=129\n",
            None,
        ),
        (
            "new turn",
            complete.as_str(),
            "@1 TURN=5\n",
            ">TRIGGER 129 0",
            "@136 DISPLAYED_CREATOR=129\n",
            None,
        ),
        (
            "other trigger entity of the same card",
            complete.as_str(),
            "",
            ">TRIGGER 130 0",
            "@136 DISPLAYED_CREATOR=130\n",
            None,
        ),
        (
            "other trigger target",
            complete.as_str(),
            "",
            ">TRIGGER 129 64 -1",
            "@136 DISPLAYED_CREATOR=129\n",
            None,
        ),
        (
            "missing creator",
            complete.as_str(),
            "",
            ">TRIGGER 129 0",
            "",
            None,
        ),
        (
            "other creator of the same card",
            complete.as_str(),
            "",
            ">TRIGGER 129 0",
            "@136 DISPLAYED_CREATOR=130\n",
            None,
        ),
        (
            "conflicting late creator tags",
            complete.as_str(),
            "",
            ">TRIGGER 129 0",
            "@136 DISPLAYED_CREATOR=129\n@136 CREATOR=130\n",
            None,
        ),
    ] {
        let (mut t, mut p) = sabretooth_board();
        scenario::power(
            &mut p,
            &mut t,
            &format!("{attack}{between}{trigger}\n+136\n:p=2\n:z=HAND\n{tags}."),
            1,
        );
        let row = t
            .opp_vm()
            .hand
            .into_iter()
            .find(|row| row.entity_id == 136)
            .expect("test hand entity exists even without proof of its face");
        assert_eq!(row.card_id.as_deref(), expect, "{case}");
    }
}

#[test]
fn guitar_soloist_keeps_draws_separate_from_creations_and_from_later_plays() {
    let mut db = cards();
    db.extend([
        card("ETC_026", 9800, "吉他独演者", "MINION", 5),
        card("WORK_014", 9801, "恶魔交易", "SPELL", 3),
        card("SCH_700", 9802, "精魂狱卒", "MINION", 1),
    ]);
    let (mut t, mut p) = start_with_cards(rules(), db);
    let row =
        |t: &Tracker| t.opponent_row_details("ETC_026", Some(&scenario::ctx(MatchSide::Opp, None)));
    let hand_type = |t: &Tracker, entity| {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|h| h.entity_id == entity)
            .unwrap()
            .known_card_type
    };
    scenario::power(&mut p, &mut t, "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+80 ETC_026\n:p=2\n:t=M\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n@20 z=HAND\n@21 z=HAND\n.\n.\n@1 STEP=MAIN_ACTION", usize::MAX);
    let draws = row(&t).dynamic.unwrap();
    assert_eq!(draws.unknown_count, Some(2));
    assert!(draws.cards.is_empty());
    assert_eq!((hand_type(&t, 20), hand_type(&t, 21)), (None, None));
    scenario::power(
        &mut p,
        &mut t,
        "~21 SCH_700\n:p=2\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert_eq!(hand_type(&t, 20).as_deref(), Some("SPELL"));
    assert_eq!(row(&t).dynamic.unwrap().unknown_count, Some(1));
    scenario::power(
        &mut p,
        &mut t,
        "~20 WORK_014\n:p=2\n:t=S\n:z=HAND\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert_eq!(
        row(&t)
            .dynamic
            .unwrap()
            .cards
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["WORK_014", "SCH_700"]
    );
    scenario::power(
        &mut p,
        &mut t,
        "@80 z=HAND\n>PLAY 80 0\n@80 z=PLAY\n.\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert!(row(&t).dynamic.is_none());
    assert_eq!(row(&t).earlier_play_reveals.len(), 2);
}

#[test]
fn prismatic_lens_uses_the_two_direct_draws_and_observed_hand_costs() {
    let mut db = cards();
    db.extend([
        card("BOT_436", 48_764, "棱彩透镜", "SPELL", 4),
        card("ETC_026", 9800, "吉他独演者", "MINION", 5),
        card("EX1_277", 9801, "奥术飞弹", "SPELL", 1),
    ]);
    let (mut t, mut p) = start_with_cards(rules(), db);
    let row =
        |t: &Tracker| t.opponent_row_details("BOT_436", Some(&scenario::ctx(MatchSide::Opp, None)));
    scenario::power(
        &mut p,
        &mut t,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+80 BOT_436\n:p=2\n:t=S\n:z=HAND\n\
         >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n@20 z=HAND\n@21 z=HAND\n\
         @20 COST=1\n@21 COST=5\n.\n.\n@80 z=GRAVEYARD\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    for (entity, kind, cost) in [(20, "MINION", 1), (21, "SPELL", 5)] {
        let draw = t
            .opp_vm()
            .hand
            .into_iter()
            .find(|card| card.entity_id == entity)
            .expect("direct draw");
        assert_eq!(draw.known_card_type.as_deref(), Some(kind));
        assert_eq!(draw.cost, Some(cost));
        assert_eq!(draw.card_id, None);
        assert_eq!(draw.origin, OppHandOrigin::Drawn);
        assert_eq!(draw.creator_card_id, None);
    }
    assert_eq!(row(&t).dynamic.unwrap().unknown_count, Some(2));
    scenario::power(
        &mut p,
        &mut t,
        "~20 ETC_026\n:p=2\n:t=M\n:z=HAND\n~21 EX1_277\n:p=2\n:t=S\n:z=HAND\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert_eq!(
        row(&t)
            .dynamic
            .unwrap()
            .cards
            .iter()
            .map(|card| card.card_id.as_str())
            .collect::<Vec<_>>(),
        ["ETC_026", "EX1_277"]
    );
}

#[test]
fn prismatic_lens_separates_a_spell_cast_on_draw_from_the_replacement() {
    let mut db = cards();
    db.push(card("BOT_436", 48_764, "棱彩透镜", "SPELL", 4));
    let (mut t, mut p) = start_with_cards(rules(), db);
    scenario::power(
        &mut p,
        &mut t,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+22\n:p=2\n:z=DECK\n\
         +80 BOT_436\n:p=2\n:t=S\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         @20 z=HAND\n>TRIGGER 21 0 CASTS_WHEN_DRAWN\n@21 z=SETASIDE\n@22 z=HAND\n.\n\
         @20 COST=0\n.\n.\n@80 z=GRAVEYARD\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let draw = |entity| {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|card| card.entity_id == entity)
            .unwrap()
    };
    assert_eq!(draw(20).known_card_type.as_deref(), Some("MINION"));
    assert_eq!(draw(20).cost, Some(0));
    assert_eq!(draw(22).known_card_type, None);
    assert_eq!(draw(22).origin, OppHandOrigin::Drawn);
    let row = t.opponent_row_details("BOT_436", Some(&scenario::ctx(MatchSide::Opp, None)));
    assert_eq!(row.dynamic.unwrap().unknown_count, Some(2));

    scenario::power(
        &mut p,
        &mut t,
        "+23\n:p=2\n:z=DECK\n@80 z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         @23 z=HAND\n.\n.\n@80 z=GRAVEYARD\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let hand = t.opp_vm().hand;
    assert_eq!(
        hand.iter()
            .find(|card| card.entity_id == 20)
            .unwrap()
            .known_card_type
            .as_deref(),
        Some("MINION")
    );
    assert_eq!(
        hand.iter()
            .find(|card| card.entity_id == 23)
            .unwrap()
            .known_card_type,
        None
    );
    let row = t.opponent_row_details("BOT_436", Some(&scenario::ctx(MatchSide::Opp, None)));
    assert_eq!(row.dynamic.unwrap().unknown_count, Some(1));
}

#[test]
fn saxophone_soloist_shows_a_copy_only_on_the_play_that_created_it() {
    let mut db = cards();
    db.push(card("ETC_358", 9800, "萨克斯独演者", "MINION", 2));
    let (mut t, mut p) = start_with_cards(rules(), db);
    let row =
        |t: &Tracker| t.opponent_row_details("ETC_358", Some(&scenario::ctx(MatchSide::Opp, None)));
    scenario::power(&mut p, &mut t, "+80 ETC_358\n:t=M\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n+90\n:p=2\n:CREATOR=80\n:z=HAND\n@90 DISPLAYED_CREATOR=80\n.\n.\n@1 STEP=MAIN_ACTION",usize::MAX);
    assert_eq!(row(&t).dynamic.unwrap().cards[0].card_id, "ETC_358");
    scenario::power(&mut p, &mut t, "@80 z=HAND\n+91 PLAIN_SRC\n:t=M\n:p=2\n:z=PLAY\n>PLAY 80 0\n@80 z=PLAY\n.\n@1 STEP=MAIN_ACTION",usize::MAX);
    assert!(row(&t).dynamic.is_none());
}

#[test]
fn swampqueen_hagatha_teaches_shaman_spells_but_gives_the_horror() {
    let mut db = cards();
    db.extend([
        card("DAL_431", 52_409, "沼泽女王哈加莎", "MINION", 7),
        CardData {
            collectible: false,
            card_class: Some("SHAMAN".into()),
            ..card("DAL_431t", 52_812, "德鲁斯瓦恐魔", "MINION", 5)
        },
        CardData {
            card_class: Some("SHAMAN".into()),
            ..card("EX1_246", 766, "妖术", "SPELL", 3)
        },
        CardData {
            card_class: Some("MAGE".into()),
            ..card("EX1_277", 564, "奥术飞弹", "SPELL", 1)
        },
    ]);
    let (mut t, mut p) = start_with_cards(rules(), db);
    let pool = t
        .dynamic_related_for("DAL_431", MatchSide::Opp, None)
        .expect("teaching pool");
    assert_eq!(
        pool.cards
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["EX1_246"]
    );
    scenario::power(
        &mut p,
        &mut t,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+80 DAL_431\n:t=M\n:p=2\n:z=HAND\n\
         >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n+90\n:p=2\n:z=HAND\n+91\n:p=2\n:t=S\n:z=HAND\n\
         +92\n:p=2\n:z=HAND\n.\n.\n@90 DISPLAYED_CREATOR=80\n@91 DISPLAYED_CREATOR=80\n\
         @92 DISPLAYED_CREATOR=80\n+93\n:p=2\n:z=HAND\n@93 DISPLAYED_CREATOR=80\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let hand = t.opp_vm().hand;
    let get = |entity| hand.iter().find(|item| item.entity_id == entity).unwrap();
    for entity in [90, 92] {
        let horror = get(entity);
        assert_eq!(horror.card_id.as_deref(), Some("DAL_431t"));
        assert_eq!(horror.creator_card_id.as_deref(), Some("DAL_431"));
        assert_eq!(horror.origin, OppHandOrigin::Created);
        assert_eq!(horror.cost, Some(5));
    }
    for entity in [91, 93] {
        assert_eq!(get(entity).card_id, None);
        assert_ne!(get(entity).live_creator_pool, Some(true));
    }
}

#[test]
fn espionage_excludes_its_own_face_from_candidates_and_preserves_published_results() {
    let mut db = cards();
    db.extend([
        CardData {
            card_class: Some("ROGUE".into()),
            ..card("WORK_004", 110_754, "旅社谍战", "SPELL", 4)
        },
        CardData {
            card_class: Some("MAGE".into()),
            ..card("CS2_029", 315, "火球术", "SPELL", 4)
        },
    ]);
    let (mut t, mut p) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        build_number: Some(258741),
        scenario_id: None,
    });
    let pool = t
        .dynamic_related_for("WORK_004", MatchSide::Opp, None)
        .expect("priest playing a rogue card");
    assert!(pool.cards.iter().any(|face| face.card_id == "CS2_029"));
    assert!(pool.cards.iter().all(|face| face.card_id != "WORK_004"));
    scenario::power(
        &mut p,
        &mut t,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
         +70 WORK_004\n:p=2\n:t=S\n:z=HAND\n>PLAY 70 0\n@70 z=PLAY\n>POWER 70 0\n\
         +80 CS2_029\n:p=2\n:t=S\n:z=DECK\n:CREATOR=70\n:DISPLAYED_CREATOR=70\n\
         @80 COST=1\n~80 CS2_029\n:p=2\n:t=S\n:z=HAND\n\
         +81 WORK_004\n:p=2\n:t=S\n:z=DECK\n:CREATOR=70\n:DISPLAYED_CREATOR=70\n\
         @81 COST=1\n.\n@70 z=GRAVEYARD\n.\n~81 WORK_004\n:p=2\n:t=S\n:z=HAND\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    // 即使建模收藏池排除了该卡面，明确的日志证据依然保留。
    let details = t.opponent_row_details("WORK_004", Some(&scenario::ctx(MatchSide::Opp, None)));
    assert_eq!(
        details
            .played_reveals
            .iter()
            .map(|face| face.card_id.as_str())
            .collect::<Vec<_>>(),
        ["CS2_029", "WORK_004"]
    );
}

#[test]
fn vuja_de_excludes_its_source_from_already_played_spells() {
    let mut db = cards();
    db.push(card("TOT_108", 51_049, "相似曾识", "SPELL", 1));
    let (mut t, mut p) = start_with_cards(rules(), db);
    scenario::power(
        &mut p,
        &mut t,
        "+80 TOT_108\n:p=1\n:t=S\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n@80 z=GRAVEYARD\n.\n\
         +81 CS2_053\n:p=1\n:t=S\n:z=HAND\n>PLAY 81 0\n@81 z=PLAY\n@81 z=GRAVEYARD\n.\n\
         +82 CATA_570\n:p=1\n:t=M\n:z=HAND\n>PLAY 82 0\n@82 z=PLAY\n.\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let pool = t
        .dynamic_related_for("TOT_108", MatchSide::Me, None)
        .expect("already played cards");
    let found: std::collections::BTreeSet<_> = pool
        .branches
        .iter()
        .flatten()
        .flat_map(|branch| branch.cards.iter().map(|card| card.card_id.as_str()))
        .collect();
    assert_eq!(found, ["CATA_570", "CS2_053"].into_iter().collect());
}

#[test]
fn candidate_self_policy_preserves_real_deck_and_graveyard_choices() {
    let mut db = cards();
    db.extend([
        CardData {
            card_class: Some("PALADIN".into()),
            ..card("HERO_04", 671, "乌瑟尔", "HERO", 0)
        },
        card("UNG_029", 41_169, "暗影视界", "SPELL", 2),
        CardData {
            card_class: Some("PALADIN".into()),
            attack: Some(4),
            ..card("TTN_857", 98_059, "提尔", "MINION", 6)
        },
        CardData {
            mechanics: Some(vec!["DEATHRATTLE".into()]),
            ..card("GDB_468", 111_678, "灵魂唤醒者", "MINION", 10)
        },
        CardData {
            mechanics: Some(vec!["DEATHRATTLE".into()]),
            ..card("EX1_016", 1721, "希尔瓦娜斯·风行者", "MINION", 6)
        },
    ]);
    let (mut t, mut p) = start_with_cards(rules(), db);
    t.cs.heroes.insert(1, "HERO_04".into());
    t.deck.add(41_169, 1);
    let deck = t
        .dynamic_related_for("UNG_029", MatchSide::Me, None)
        .expect("known spell in the deck");
    assert!(deck.cards.iter().any(|card| card.card_id == "UNG_029"));
    scenario::power(
        &mut p,
        &mut t,
        "+90 TTN_857\n:p=1\n:t=M\n:ATK=4\n:z=PLAY\n@90 z=GRAVEYARD\n\
         +91 GDB_468\n:p=1\n:t=M\n:z=PLAY\n@91 z=GRAVEYARD\n\
         +92 EX1_016\n:p=1\n:t=M\n:z=PLAY\n@92 z=GRAVEYARD\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let tyr = t
        .dynamic_related_for("TTN_857", MatchSide::Me, None)
        .unwrap();
    assert!(tyr
        .branches
        .iter()
        .flatten()
        .any(|b| b.label == "atk4" && b.cards.iter().any(|card| card.card_id == "TTN_857")));
    let wakener = t
        .dynamic_related_for("GDB_468", MatchSide::Me, None)
        .unwrap();
    assert!(wakener.cards.iter().any(|card| card.card_id == "EX1_016"));
    assert!(wakener.cards.iter().all(|card| card.card_id != "GDB_468"));
}

#[test]
fn golden_kobold_tracks_the_replaced_hand_and_uses_the_patch_discount() {
    let mut db = cards();
    db.extend([
        CardData {
            collectible: false,
            ..card("LOOT_998k", 45_727, "黄金狗头人", "MINION", 3)
        },
        CardData {
            collectible: false,
            ..card("VAC_702t4", 114_404, "黄金狗头人", "MINION", 3)
        },
        CardData {
            rarity: Some("LEGENDARY".into()),
            ..card("EX1_012", 749, "血法师萨尔诺斯", "MINION", 2)
        },
        CardData {
            rarity: Some("LEGENDARY".into()),
            card_class: Some("WARLOCK".into()),
            ..card("LOOT_415", 46_004, "林恩", "MINION", 6)
        },
        CardData {
            rarity: Some("LEGENDARY".into()),
            ..card("UNG_028", 41_428, "打开时空之门", "SPELL", 1)
        },
    ]);
    for source in ["LOOT_998k", "VAC_702t4"] {
        for (build, discount) in [(209_698, Some(1)), (208_591, None)] {
            let (mut t, mut p) = start_with_cards(rules(), db.clone());
            let mut meta = Vec::new();
            scenario::parse(&mut p, &mut meta, "Game", &format!("BuildNumber={build}"));
            scenario::parse(&mut p, &mut meta, "Game", "GameType=GT_RANKED");
            scenario::parse(&mut p, &mut meta, "Game", "FormatType=FT_WILD");
            t.feed_power_events(&meta, false, true);
            scenario::power(
                &mut p,
                &mut t,
                &format!(
                    "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+79 PLAIN_SRC\n:p=2\n:z=PLAY\n\
                     +80 {source}\n:p=2\n:t=M\n:z=HAND\n\
                     +81 CS2_053\n:p=2\n:t=S\n:z=HAND\n:CREATOR=79\n:COST=3\n\
                     +82 CS2_053\n:p=2\n:t=S\n:z=HAND\n\
                     +83 CS2_053\n:p=1\n:t=S\n:z=HAND\n@1 STEP=MAIN_ACTION"
                ),
                usize::MAX,
            );
            let preview = t
                .card_related_context(source, Some(&scenario::ctx(MatchSide::Opp, Some(80))))
                .dynamic
                .unwrap();
            assert_eq!(
                preview
                    .cards
                    .iter()
                    .map(|c| c.card_id.as_str())
                    .collect::<Vec<_>>(),
                ["EX1_012", "LOOT_415"]
            );
            assert!(preview
                .cards
                .iter()
                .all(|c| c.generation_discount == discount));

            scenario::power(
                &mut p,
                &mut t,
                &format!(
                    ">PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
                     !81 EX1_012\n:p=2\n:z=HAND\n:CREATOR=80\n:COST=2\n\
                     @81 COST={}\n~81 EX1_012\n:p=2\n:z=HAND\n\
                     CHANGE_ENTITY - Updating Entity=82 CardID=\n:p=2\n:z=HAND\n.\n.\n@1 STEP=MAIN_ACTION",
                    2 - discount.unwrap_or_default()
                ),
                usize::MAX,
            );
            let hand = t.opp_vm().hand;
            for entity in [81, 82] {
                let replaced = hand.iter().find(|row| row.entity_id == entity).unwrap();
                assert_eq!(replaced.creator_card_id.as_deref(), Some(source));
                assert_eq!(replaced.card_id, None);
                assert_eq!(replaced.known_card_type.as_deref(), Some("MINION"));
                assert_eq!(replaced.known_rarity.as_deref(), Some("LEGENDARY"));
                let detail = t.card_related_context(
                    source,
                    Some(&scenario::ctx(MatchSide::Opp, Some(entity))),
                );
                let pool = detail.dynamic.unwrap();
                assert_eq!(
                    pool.cards
                        .iter()
                        .map(|c| c.card_id.as_str())
                        .collect::<Vec<_>>(),
                    ["EX1_012", "LOOT_415"]
                );
                assert!(pool.cards.iter().all(|c| c.generation_discount == discount));
            }
            assert_eq!(t.cs.my_hand.get(&83).map(String::as_str), Some("CS2_053"));
            let row = scenario::ctx(MatchSide::Opp, None);
            assert!(t
                .opponent_row_details(source, Some(&row))
                .played_reveals
                .is_empty());
            scenario::power(
                &mut p,
                &mut t,
                "~81 EX1_012\n:p=2\n:t=M\n:z=HAND\n~82 EX1_012\n:p=2\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION",
                usize::MAX,
            );
            let actual = t.opponent_row_details(source, Some(&row)).played_reveals;
            assert_eq!(actual.len(), 2);
            assert!(actual
                .iter()
                .all(|c| c.card_id == "EX1_012" && c.generation_discount == discount));
        }

        let (mut t, mut p) = start_with_cards(rules(), db.clone());
        scenario::power(
            &mut p,
            &mut t,
            &format!(
                "+79 PLAIN_SRC\n:p=1\n:z=PLAY\n+80 {source}\n:p=1\n:t=M\n:z=HAND\n\
                 +81 EX1_012\n:p=1\n:t=M\n:z=HAND\n:CREATOR=79\n:COST=5\n@1 STEP=MAIN_ACTION"
            ),
            1,
        );
        assert_eq!(
            t.cs.history.my_hand_creator.get(&81).map(String::as_str),
            Some("PLAIN_SRC")
        );
        scenario::power(
            &mut p,
            &mut t,
            ">PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n!81 EX1_012\n:p=1\n:t=M\n:z=HAND\n:CREATOR=80\n:COST=2\n@81 COST=1\n.\n.\n@1 STEP=MAIN_ACTION",
            1,
        );
        assert_eq!(t.cs.my_hand.get(&81).map(String::as_str), Some("EX1_012"));
        assert_eq!(
            t.cs.history.my_hand_creator.get(&81).map(String::as_str),
            Some(source)
        );
        assert_eq!(t.cs.entity_cost.get(&81), Some(&1));
    }
}

#[test]
fn arch_villain_rafaam_replaces_existing_hand_and_deck_slots_for_both_printings() {
    let mut db = cards();
    db.extend([
        card("DAL_422", 52_119, "至尊盗王拉法姆", "MINION", 7),
        card("CORE_DAL_422", 111_455, "至尊盗王拉法姆", "MINION", 7),
        CardData {
            rarity: Some("LEGENDARY".into()),
            ..card("EX1_012", 749, "血法师萨尔诺斯", "MINION", 2)
        },
        CardData {
            rarity: Some("LEGENDARY".into()),
            ..card("EX1_016", 1721, "希尔瓦娜斯·风行者", "MINION", 6)
        },
        card("TOY_700", 102_983, "酷炫的威兹班", "MINION", 1),
    ]);
    for (source, trigger_start, trigger_end) in [
        ("DAL_422", "", ""),
        ("CORE_DAL_422", "", ""),
        ("DAL_422", ">TRIGGER 80 0\n", ".\n"),
        ("CORE_DAL_422", ">TRIGGER 80 0\n", ".\n"),
    ] {
        let (mut t, mut p) = start_with_cards(rules(), db.clone());
        scenario::power(
            &mut p,
            &mut t,
            &format!(
                "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+79 TOY_700\n:p=2\n:z=SETASIDE\n\
                 ~20 CS2_053\n:p=2\n:t=S\n:z=DECK\n:CREATOR=79\n\
                 +81 CS2_053\n:p=2\n:t=S\n:z=HAND\n:COST=3\n:CREATOR=79\n\
                 +82 CS2_053\n:p=1\n:t=S\n:z=HAND\n\
                 +80 {source}\n:p=2\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION"
            ),
            usize::MAX,
        );
        assert_eq!(
            t.opp_vm()
                .hand
                .into_iter()
                .find(|row| row.entity_id == 81)
                .unwrap()
                .card_id
                .as_deref(),
            Some("CS2_053")
        );
        t.note_deck_known(
            20,
            2,
            "CS2_053",
            hm_contract::types::DeckKnownSource::Reveal,
            None,
        );
        scenario::power(
            &mut p,
            &mut t,
            &format!(
                ">PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n{trigger_start}\
             !81 EX1_012\n:p=2\n:t=M\n:z=HAND\n\
             !20 EX1_016\n:p=2\n:t=M\n:z=DECK\n\
             ~81 EX1_012\n~20 EX1_016\n\
             +83 CS2_053\n:p=2\n:t=S\n:z=HAND\n@83 DISPLAYED_CREATOR=80\n{trigger_end}.\n.\n\
             @20 z=HAND\n@1 STEP=MAIN_ACTION"
            ),
            usize::MAX,
        );
        let hand = t.opp_vm().hand;
        let get = |entity| hand.iter().find(|row| row.entity_id == entity).unwrap();
        for entity in [81, 20] {
            let replaced = get(entity);
            assert_eq!(replaced.creator_card_id.as_deref(), Some(source));
            assert_eq!(replaced.card_id, None);
            assert_eq!(replaced.known_card_type.as_deref(), Some("MINION"));
            assert_eq!(replaced.known_rarity.as_deref(), Some("LEGENDARY"));
            assert_eq!(replaced.cost, None);
        }
        assert_eq!(get(83).card_id.as_deref(), Some("CS2_053"));
        assert_eq!(get(83).known_rarity, None);
        assert!(!t.cs.history.deck_known.opp.contains_key(&20));
        assert!(t.cs.history.opp_hidden_transformed.contains(&20));
        assert_eq!(t.cs.my_hand.get(&82).map(String::as_str), Some("CS2_053"));
        scenario::power(
            &mut p,
            &mut t,
            "~81 EX1_012\n:p=2\n:t=M\n:z=HAND\n~20 EX1_016\n:p=2\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION",
            usize::MAX,
        );
        let details = t.opponent_row_details(source, Some(&scenario::ctx(MatchSide::Opp, None)));
        assert_eq!(
            details
                .played_reveals
                .iter()
                .map(|c| c.card_id.as_str())
                .collect::<Vec<_>>(),
            ["EX1_012", "EX1_016"]
        );
    }
}

#[test]
fn arch_villain_rafaam_refreshes_own_named_faces_after_the_battlecry() {
    let mut db = cards();
    db.extend([
        card("DAL_422", 52_119, "至尊盗王拉法姆", "MINION", 7),
        CardData {
            rarity: Some("LEGENDARY".into()),
            ..card("EX1_012", 749, "血法师萨尔诺斯", "MINION", 2)
        },
        CardData {
            rarity: Some("LEGENDARY".into()),
            ..card("EX1_016", 1721, "希尔瓦娜斯·风行者", "MINION", 6)
        },
    ]);
    let (mut t, mut p) = start_with_cards(rules(), db);
    scenario::power(
        &mut p,
        &mut t,
        "+80 DAL_422\n:p=1\n:t=M\n:z=HAND\n+81 CS2_053\n:p=1\n:t=S\n:z=HAND\n\
         +82 CS2_053\n:p=1\n:t=S\n:z=DECK\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    t.note_deck_known(
        82,
        1,
        "CS2_053",
        hm_contract::types::DeckKnownSource::Reveal,
        None,
    );
    scenario::power(
        &mut p,
        &mut t,
        ">POWER 80 0\n.\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert_eq!(t.cs.my_hand.get(&81).map(String::as_str), Some("CS2_053"));
    assert!(t.cs.history.deck_known.mine.contains_key(&82));
    scenario::power(
        &mut p,
        &mut t,
        ">PLAY 80 0\n@80 z=PLAY\n>POWER 80 0",
        usize::MAX,
    );
    assert_eq!(t.cs.my_hand.get(&81).map(String::as_str), Some(""));
    assert!(!t.cs.history.deck_known.mine.contains_key(&82));
    scenario::power(
        &mut p,
        &mut t,
        "!81 EX1_012\n:p=1\n:t=M\n:z=HAND\n:CREATOR=80\n\
         !82 EX1_016\n:p=1\n:t=M\n:z=DECK\n:CREATOR=80\n.\n.\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert_eq!(t.cs.my_hand.get(&81).map(String::as_str), Some("EX1_012"));
    assert_eq!(
        t.cs.history.deck_known.mine.get(&82).unwrap().card_id,
        "EX1_016"
    );
    assert_eq!(t.deck_vm().and_then(|vm| vm.model_tainted), Some(true));
}

#[test]
fn known_play_products_require_their_own_creation_and_matching_public_source() {
    for (source, source_kind, product, kind) in [
        ("JAIL_312", "SPELL", "EX1_277", "SPELL"),
        ("BE_802", "SPELL", "BE_802t", "MINION"),
        ("JAIL_436", "SPELL", "JAIL_436t", "SPELL"),
        ("MEND_100", "MINION", "MEND_100t", "SPELL"),
        ("TLC_841", "MINION", "TLC_841t", "MINION"),
    ] {
        let mut db = cards();
        db.extend([
            card(source, 9800, source, source_kind, 2),
            card(product, 9801, product, kind, 2),
        ]);
        let (mut t, mut p) = start_with_cards(rules(), db);
        let face = |t: &Tracker, entity| {
            t.opp_vm()
                .hand
                .into_iter()
                .find(|card| card.entity_id == entity)
                .expect("card present")
                .card_id
        };
        scenario::power(
            &mut p,
            &mut t,
            &format!(
                "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+79 PLAIN_SRC\n:t=M\n:p=2\n:z=PLAY\n\
                 +80 {source}\n:t={source_kind}\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
                 +90\n:p=2\n:z=HAND\n+91\n:p=2\n:z=HAND\n+92\n:p=2\n:z=HAND\n\
                 @20 z=HAND\n.\n.\n@1 STEP=MAIN_ACTION"
            ),
            usize::MAX,
        );
        assert_eq!(face(&t, 90), None, "{source} without public attribution");
        scenario::power(
            &mut p,
            &mut t,
            "@90 DISPLAYED_CREATOR=80\n@91 DISPLAYED_CREATOR=79\n@92 DISPLAYED_CREATOR=80\n\
             @20 DISPLAYED_CREATOR=80\n+93\n:p=2\n:z=HAND\n@93 DISPLAYED_CREATOR=80\n\
             @1 STEP=MAIN_ACTION",
            usize::MAX,
        );
        assert_eq!(face(&t, 90).as_deref(), Some(product), "{source}");
        assert_eq!(face(&t, 92).as_deref(), Some(product), "{source}");
        assert_eq!(face(&t, 91), None, "{source} with a different creator");
        assert_eq!(face(&t, 20), None, "{source} with a card drawn from deck");
        assert_eq!(face(&t, 93), None, "{source} outside the generating play");
        scenario::power(
            &mut p,
            &mut t,
            "~92 CS2_053\n:p=2\n:t=S\n:z=HAND\n@1 STEP=MAIN_ACTION",
            usize::MAX,
        );
        assert_eq!(face(&t, 92).as_deref(), Some("CS2_053"), "{source} reveal");
    }
}

#[test]
fn fools_gold_restricts_each_hidden_product_only_after_a_complete_pair() {
    let mut db = cards();
    db.iter_mut()
        .find(|card| card.id == "HERO_09")
        .unwrap()
        .card_class = Some("ROGUE".into());
    db.push(card("DEEP_022", 102_421, "Fool's Gold", "SPELL", 1));
    for (id, dbf, class, race) in [
        ("WON_065", 102_259, "PRIEST", "PIRATE"),
        ("WW_024", 100_007, "SHAMAN", "ELEMENTAL"),
    ] {
        let mut face = card(id, dbf, id, "MINION", 3);
        face.card_class = Some(class.into());
        face.set = Some("WILD_WEST".into());
        face.races = Some(vec![race.into()]);
        db.push(face);
    }
    let (mut t, mut p) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    let candidates = |tracker: &Tracker, entity| {
        let detail = tracker.card_related_context(
            "DEEP_022",
            Some(&scenario::ctx(MatchSide::Opp, Some(entity))),
        );
        let mut ids: Vec<String> = detail
            .dynamic
            .into_iter()
            .flat_map(|pool| pool.cards.into_iter().map(|card| card.card_id))
            .collect();
        ids.sort_unstable();
        ids
    };
    scenario::power(
        &mut p,
        &mut t,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+80 DEEP_022\n:t=S\n:p=2\n:z=HAND\n\
         >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +90\n:t=M\n:p=2\n:CREATOR=80\n:z=HAND\n@90 DISPLAYED_CREATOR=80\n\
         +91\n:t=M\n:p=2\n:CREATOR=80\n:z=HAND\n@91 DISPLAYED_CREATOR=80",
        usize::MAX,
    );
    assert_eq!(candidates(&t, 90), ["WON_065", "WW_024"]);
    assert_eq!(candidates(&t, 91), ["WON_065", "WW_024"]);
    scenario::power(&mut p, &mut t, ".\n.\n@1 STEP=MAIN_ACTION", usize::MAX);
    assert_eq!(candidates(&t, 90), ["WON_065"]);
    assert_eq!(candidates(&t, 91), ["WW_024"]);
    scenario::power(
        &mut p,
        &mut t,
        "@90 z=GRAVEYARD\n@80 z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +92\n:t=M\n:p=2\n:CREATOR=80\n:z=HAND\n@92 DISPLAYED_CREATOR=80\n.\n.\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert_eq!(candidates(&t, 91), ["WW_024"]);
    assert_eq!(candidates(&t, 92), ["WON_065", "WW_024"]);
    scenario::power(
        &mut p,
        &mut t,
        "+79 PLAIN_SRC\n:t=M\n:p=2\n:z=PLAY\n@80 z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +93\n:t=M\n:p=2\n:CREATOR=80\n:z=HAND\n@93 DISPLAYED_CREATOR=80\n\
         +94\n:t=M\n:p=2\n:CREATOR=80\n:z=HAND\n@94 DISPLAYED_CREATOR=79\n.\n.\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert_eq!(candidates(&t, 93), ["WON_065", "WW_024"]);
}

#[test]
fn pandaren_importer_uses_the_starting_deck_and_keeps_cards_added_later() {
    use hm_core::deckstring::{encode_deckstring, DeckDefinition};

    let mut db = cards();
    db.iter_mut()
        .find(|face| face.id == "HERO_08")
        .unwrap()
        .card_class = Some("MAGE".into());
    db.push(card("SW_065", 64_713, "熊猫人进口商", "MINION", 2));
    for (id, dbf_id, class) in [
        ("SYNTH_START", 9800, "MAGE"),
        ("CORE_SYNTH_START", 9801, "MAGE"),
        ("SYNTH_ADDED", 9802, "MAGE"),
        ("SYNTH_FOREIGN", 9803, "PRIEST"),
    ] {
        let mut face = card(id, dbf_id, id, "SPELL", 2);
        face.card_class = Some(class.into());
        face.set = Some("WILD_WEST".into());
        db.push(face);
    }
    let mut tracker = Tracker::new(Box::new(MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(db)
    }))
    .with_rules(Box::new(rules()))
    .with_now(Box::new(|| 36_000_000));
    let deck = encode_deckstring(&DeckDefinition {
        format: 1,
        heroes: vec![637],
        cards: vec![(9801, 1)],
        sideboards: Vec::new(),
    })
    .unwrap();
    tracker.set_active_deck(&deck).unwrap();
    let mut parser = PowerLogParser::new();
    tracker.feed_power_events(&ranked_header(&mut parser), false, true);
    tracker.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(
        &mut parser,
        &mut tracker,
        "+4 HERO_08\n:t=H\n:p=1\n:z=PLAY\n@2 HERO_ENTITY=4\n\
         +20 CORE_SYNTH_START\n:t=S\n:p=1\n:z=DECK\n@1 STEP=BEGIN_MULLIGAN\n\
         @1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
         @20 z=HAND\n>PLAY 20 0\n@20 z=PLAY\n.\n@20 z=GRAVEYARD\n\
         +22 PLAIN_SRC\n:t=M\n:p=1\n:z=PLAY\n+23 SYNTH_ADDED\n:t=S\n:p=1\n:CREATOR=22\n:z=DECK",
        usize::MAX,
    );
    let result = tracker.card_related_context("SW_065", Some(&scenario::ctx(MatchSide::Me, None)));
    let selected: Vec<_> = result
        .dynamic
        .unwrap()
        .cards
        .into_iter()
        .filter(|face| face.card_id.contains("SYNTH"))
        .map(|face| face.card_id)
        .collect();
    assert_eq!(selected, ["SYNTH_ADDED"]);
}

#[test]
fn hipster_excludes_only_current_deck_spells_and_freezes_each_play() {
    use hm_core::deckstring::{encode_deckstring, DeckDefinition};

    let mut db = cards();
    for (id, class) in [("HERO_08", "MAGE"), ("HERO_09", "PRIEST")] {
        db.iter_mut().find(|face| face.id == id).unwrap().card_class = Some(class.into());
    }
    db.push(card("ETC_103", 91_989, "风潮浪客", "MINION", 2));
    for (id, dbf, class) in [
        ("SYNTH_COPY", 9800, "MAGE"),
        ("CORE_SYNTH_COPY", 9801, "MAGE"),
        ("SYNTH_SOLO", 9802, "MAGE"),
        ("SYNTH_READY", 9803, "MAGE"),
        ("SYNTH_NEUTRAL", 9804, "NEUTRAL"),
        ("SYNTH_FOREIGN", 9805, "PRIEST"),
    ] {
        let mut face = card(id, dbf, id, "SPELL", 2);
        face.card_class = Some(class.into());
        face.set = Some("WILD_WEST".into());
        db.push(face);
    }
    let mut tracker = Tracker::new(Box::new(MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(db)
    }))
    .with_rules(Box::new(rules()))
    .with_now(Box::new(|| 36_000_000));
    let deck = encode_deckstring(&DeckDefinition {
        format: 1,
        heroes: vec![637],
        cards: vec![(9801, 2), (9802, 1)],
        sideboards: Vec::new(),
    })
    .unwrap();
    tracker.set_active_deck(&deck).unwrap();
    let mut parser = PowerLogParser::new();
    tracker.feed_power_events(&ranked_header(&mut parser), false, true);
    tracker.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(
        &mut parser, &mut tracker,
        "+4 HERO_08\n:t=H\n:p=1\n:z=PLAY\n+5 HERO_09\n:t=H\n:p=2\n:z=PLAY\n@2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n\
         +20\n:p=1\n:z=DECK\n+21\n:p=1\n:z=DECK\n+22\n:p=1\n:z=DECK\n\
         @1 STEP=BEGIN_MULLIGAN\n@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
         ~22 SYNTH_SOLO\n:t=S\n:p=1\n:z=HAND\n~20 CORE_SYNTH_COPY\n:t=S\n:p=1\n:z=HAND\n\
         @2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@1 TURN=4\n@1 STEP=MAIN_ACTION\n\
         +80 ETC_103\n:t=M\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +90\n:p=2\n:z=SETASIDE\n@90 z=HAND\n@90 DISPLAYED_CREATOR=80\n.\n.\n@1 STEP=MAIN_ACTION",
        1,
    );
    let candidate_ids = |pool: Option<hm_contract::types::DynamicRelatedVM>| {
        let mut ids: Vec<_> = pool
            .unwrap()
            .cards
            .into_iter()
            .filter(|face| face.card_id.contains("SYNTH"))
            .map(|face| face.card_id)
            .collect();
        ids.sort_unstable();
        ids
    };
    let held = |t: &Tracker| {
        candidate_ids(
            t.card_related_context("ETC_103", Some(&scenario::ctx(MatchSide::Opp, Some(90))))
                .dynamic,
        )
    };
    let played = |t: &Tracker| {
        candidate_ids(
            t.opponent_row_details("ETC_103", Some(&scenario::ctx(MatchSide::Opp, None)))
                .dynamic,
        )
    };
    let live = |t: &Tracker| candidate_ids(t.dynamic_related_for("ETC_103", MatchSide::Opp, None));
    assert_eq!(live(&tracker), ["SYNTH_READY", "SYNTH_SOLO"]);
    assert_eq!(held(&tracker), ["SYNTH_READY", "SYNTH_SOLO"]);
    assert_eq!(played(&tracker), ["SYNTH_READY", "SYNTH_SOLO"]);
    scenario::power(
        &mut parser, &mut tracker,
        "~21 CORE_SYNTH_COPY\n:t=S\n:p=1\n:z=HAND\n\
         +23 PLAIN_SRC\n:t=M\n:p=1\n:z=PLAY\n+24 SYNTH_READY\n:t=S\n:p=1\n:CREATOR=23\n:z=DECK\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(
        live(&tracker),
        ["CORE_SYNTH_COPY", "SYNTH_COPY", "SYNTH_SOLO"]
    );
    assert_eq!(held(&tracker), ["SYNTH_READY", "SYNTH_SOLO"]);
    assert_eq!(played(&tracker), ["SYNTH_READY", "SYNTH_SOLO"]);
}

#[test]
fn prince_malchezaar_keeps_opening_additions_distinct_from_the_starting_deck() {
    let mut db = cards();
    db.iter_mut()
        .find(|face| face.id == "HERO_09")
        .unwrap()
        .card_class = Some("PRIEST".into());
    for (id, dbf, class) in [
        ("KAR_096", 39_840, "NEUTRAL"),
        ("SYNTH_ORIGINAL", 9800, "PRIEST"),
        ("SYNTH_REVEALED", 9801, "PRIEST"),
        ("SYNTH_LEGENDARY", 9802, "NEUTRAL"),
        ("SYNTH_WRONG_CLASS", 9803, "MAGE"),
    ] {
        let mut face = card(id, dbf, id, "MINION", 5);
        face.card_class = Some(class.into());
        face.rarity = Some("LEGENDARY".into());
        face.set = Some("KARA".into());
        db.push(face);
    }
    let mut tracker = Tracker::new(Box::new(MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(db)
    }))
    .with_rules(Box::new(rules()))
    .with_now(Box::new(|| 36_000_000));
    let mut parser = PowerLogParser::new();
    tracker.feed_power_events(&ranked_header(&mut parser), false, true);
    tracker.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(
        &mut parser, &mut tracker,
        "+4 HERO_08\n:t=H\n:p=1\n:z=PLAY\n+5 HERO_09\n:t=H\n:p=2\n:z=PLAY\n@2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n\
         +20 SYNTH_ORIGINAL\n:t=M\n:p=2\n:z=DECK\n\
         +79 PLAIN_SRC\n:t=M\n:p=2\n:z=PLAY\n+80 KAR_096\n:t=M\n:p=2\n:z=DECK\n\
         @1 STEP=BEGIN_MULLIGAN\n>TRIGGER 80 0\n\
         +81\n:p=2\n:z=SETASIDE\n~81 KAR_096\n:t=M\n:p=2\n:CREATOR=80\n:z=SETASIDE\n\
         +90\n:p=2\n:DISPLAYED_CREATOR=81\n:z=DECK\n+91\n:p=2\n:CREATOR=80\n:z=DECK\n\
         +92\n:p=2\n:CREATOR=79\n:DISPLAYED_CREATOR=81\n:z=DECK\n.\n\
         @1 STEP=MAIN_READY\n@1 TURN=3\n@3 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
         @20 z=HAND\n>PLAY 20 0\n~20 SYNTH_ORIGINAL\n:t=M\n:p=2\n:z=PLAY\n.\n@90 z=HAND\n@92 z=HAND\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let source_for = |t: &Tracker, entity| {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|card| card.entity_id == entity)
            .unwrap()
            .creator_card_id
    };
    let candidates = |t: &Tracker| {
        let result =
            t.card_related_context("KAR_096", Some(&scenario::ctx(MatchSide::Opp, Some(90))));
        let mut names: Vec<_> = result
            .dynamic
            .unwrap()
            .cards
            .into_iter()
            .map(|card| card.card_id)
            .collect();
        names.sort_unstable();
        names
    };
    assert_eq!(source_for(&tracker, 90).as_deref(), Some("KAR_096"));
    assert_ne!(source_for(&tracker, 92).as_deref(), Some("KAR_096"));
    assert_eq!(candidates(&tracker), ["SYNTH_LEGENDARY", "SYNTH_REVEALED"]);
    scenario::power(
        &mut parser,
        &mut tracker,
        "~91 SYNTH_REVEALED\n:t=M\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert_eq!(candidates(&tracker), ["SYNTH_LEGENDARY"]);
}

#[test]
fn faelin_attributes_only_colossals_from_the_confirmed_deck_entry() {
    let mut db = cards();
    db.push(card("TSC_067", 74_907, "费林大使", "MINION", 4));
    let mut colossal = card("TSC_026", 71_712, "可拉克", "MINION", 7);
    colossal.mechanics = Some(vec!["COLOSSAL".into()]);
    colossal.set = Some("THE_SUNKEN_CITY".into());
    db.push(colossal);
    let (mut tracker, mut parser) = start_with_cards(rules(), db);
    tracker.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(
        &mut parser,
        &mut tracker,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+79 PLAIN_SRC\n:t=M\n:p=2\n:z=PLAY\n\
         +80 TSC_067\n:t=M\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +90\n:p=2\n:z=SETASIDE\n@90 DISPLAYED_CREATOR=80\n@90 z=DECK\n\
         +91\n:p=2\n:CREATOR=79\n:z=DECK\n@91 DISPLAYED_CREATOR=80\n\
         +92 PLAIN_SRC\n:t=M\n:p=2\n:CREATOR=80\n:z=DECK\n@92 DISPLAYED_CREATOR=80\n\
         .\n.\n@90 z=HAND\n@91 z=HAND\n~92 PLAIN_SRC\n:t=M\n:p=2\n:z=HAND\n@20 z=HAND\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let details = |t: &Tracker, entity| {
        t.card_related_context(
            "TSC_067",
            Some(&scenario::ctx(MatchSide::Opp, Some(entity))),
        )
    };
    let hidden = tracker
        .opp_vm()
        .hand
        .into_iter()
        .find(|card| card.entity_id == 90)
        .unwrap();
    assert_eq!(hidden.creator_card_id.as_deref(), Some("TSC_067"));
    assert!(hidden.card_id.is_none());
    assert_eq!(
        details(&tracker, 90).dynamic.unwrap().cards[0].card_id,
        "TSC_026"
    );
    for unrelated in [20, 91, 92] {
        assert!(details(&tracker, unrelated).dynamic.is_none());
    }
    scenario::power(
        &mut parser,
        &mut tracker,
        "~90 TSC_026\n:p=2\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert!(tracker
        .opp_vm()
        .hand
        .iter()
        .any(|card| card.entity_id == 90 && card.card_id.as_deref() == Some("TSC_026")));
}

#[test]
fn emergency_meeting_uses_the_recorded_middle_hand_slot() {
    let mut db = cards();
    db.push(card("GDB_119", 111_075, "紧急会议", "SPELL", 1));
    let mut crew = card("GDB_471t", 110_883, "Crewmate", "MINION", 4);
    crew.collectible = false;
    db.push(crew);
    for (id, dbf, cost) in [("SMALL_DEMON", 9800, 3), ("LARGE_DEMON", 9801, 4)] {
        let mut face = card(id, dbf, id, "MINION", cost);
        face.card_class = Some("WARLOCK".into());
        face.races = Some(vec!["DEMON".into()]);
        face.set = Some("ISLAND_VACATION".into());
        db.push(face);
    }
    let (mut tracker, mut parser) = start_with_cards(rules(), db);
    tracker.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    let candidates = |tracker: &Tracker, entity| {
        let result = tracker.card_related_context(
            "GDB_119",
            Some(&scenario::ctx(MatchSide::Opp, Some(entity))),
        );
        let mut ids: Vec<_> = result
            .dynamic
            .expect("hidden creation candidates")
            .cards
            .into_iter()
            .map(|card| card.card_id)
            .collect();
        ids.sort_unstable();
        ids
    };
    scenario::power(
        &mut parser,
        &mut tracker,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+80 GDB_119\n:t=S\n:p=2\n:z=HAND\n\
         >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +90\n:t=M\n:p=2\n:z=SETASIDE\n@90 DISPLAYED_CREATOR=80\n@90 z=HAND\n@90 ZONE_POSITION=3\n\
         +91\n:t=M\n:p=2\n:z=SETASIDE\n@91 DISPLAYED_CREATOR=80\n@91 z=HAND\n@91 ZONE_POSITION=5\n\
         +92\n:t=M\n:p=2\n:z=SETASIDE\n@92 DISPLAYED_CREATOR=80\n@92 z=HAND\n@92 ZONE_POSITION=4",
        usize::MAX,
    );
    assert_eq!(candidates(&tracker, 92), ["GDB_471t", "SMALL_DEMON"]);
    let resolution = scenario::lines(&mut parser, ".\n.\n@1 STEP=MAIN_ACTION");
    assert!(
        resolution.iter().any(|event| matches!(
            event,
            hm_core::events::PowerEvent::EmergencyMeetingHandGroup {
                cards: [90, 92, 91],
                ..
            }
        )),
        "{resolution:?}"
    );
    tracker.feed_power_events(&resolution, false, true);
    assert_eq!(candidates(&tracker, 90), ["GDB_471t"]);
    assert_eq!(candidates(&tracker, 91), ["GDB_471t"]);
    assert_eq!(candidates(&tracker, 92), ["SMALL_DEMON"]);

    scenario::power(
        &mut parser,
        &mut tracker,
        "@90 z=GRAVEYARD\n@92 ZONE_POSITION=3\n@91 ZONE_POSITION=4\n@80 z=HAND\n\
         >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +93\n:t=M\n:p=2\n:z=SETASIDE\n@93 DISPLAYED_CREATOR=80\n@93 z=HAND\n@93 ZONE_POSITION=5\n\
         +94\n:t=M\n:p=2\n:z=SETASIDE\n@94 DISPLAYED_CREATOR=80\n@94 z=HAND\n@94 ZONE_POSITION=6\n\
         @20 z=HAND\n.\n.\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert_eq!(candidates(&tracker, 92), ["SMALL_DEMON"]);
    assert_eq!(candidates(&tracker, 93), ["GDB_471t", "SMALL_DEMON"]);
    assert_eq!(candidates(&tracker, 94), ["GDB_471t", "SMALL_DEMON"]);
    assert!(tracker
        .opp_vm()
        .hand
        .iter()
        .filter(|card| matches!(card.entity_id, 91..=94))
        .all(|card| card.card_id.is_none()));
}

#[test]
fn savory_deviate_delight_shows_the_pool_for_either_sides_hidden_replacement() {
    for caster in [1, 2] {
        let mut db = cards();
        db.push(card("WC_017", 63_359, "美味变异鱼", "SPELL", 1));
        for (id, dbf, kind, class, race, mechanic) in [
            ("VAC_407", 106_571, "MINION", "HUNTER", Some("PIRATE"), None),
            (
                "GIL_608",
                47_262,
                "MINION",
                "WARLOCK",
                None,
                Some("STEALTH"),
            ),
            ("NON_MINION", 9800, "SPELL", "HUNTER", None, Some("STEALTH")),
            ("PLAIN_BEAST", 9801, "MINION", "HUNTER", Some("BEAST"), None),
        ] {
            let mut face = card(id, dbf, id, kind, 3);
            face.card_class = Some(class.into());
            face.set = Some("ISLAND_VACATION".into());
            face.races = race.map(|race| vec![race.into()]);
            face.mechanics = mechanic.map(|mechanic| vec![mechanic.into()]);
            db.push(face);
        }
        let (mut tracker, mut parser) = start_with_cards(rules(), db);
        tracker.on_power(&hm_core::events::PowerEvent::GameMeta {
            build_number: Some(258_741),
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            scenario_id: None,
        });
        scenario::power(
            &mut parser,
            &mut tracker,
            &format!(
                "+79 PLAIN_SRC\n:t=M\n:p=2\n:z=PLAY\n\
                 +80 WC_017\n:t=S\n:p={caster}\n:z=HAND\n\
                 +81\n:t=M\n:p=2\n:z=HAND\n\
                 >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
                 @81 z=REMOVEDFROMGAME\n\
                 +90\n:t=M\n:p=2\n:z=SETASIDE\n@90 DISPLAYED_CREATOR=80\n@90 z=HAND\n\
                 +91\n:t=M\n:p=2\n:z=SETASIDE\n@91 CREATOR=80\n@91 DISPLAYED_CREATOR=79\n@91 z=HAND\n\
                 @20 z=HAND\n.\n.\n@1 STEP=MAIN_ACTION"
            ),
            usize::MAX,
        );
        let hand = tracker.opp_vm().hand;
        assert!(hand.iter().all(|card| card.entity_id != 81));
        let replacement = hand.iter().find(|card| card.entity_id == 90).unwrap();
        assert_eq!(replacement.creator_card_id.as_deref(), Some("WC_017"));
        assert!(replacement.card_id.is_none());
        for other in [20, 91] {
            let other = hand.iter().find(|card| card.entity_id == other).unwrap();
            assert_ne!(other.creator_card_id.as_deref(), Some("WC_017"));
            assert!(tracker
                .card_related_context(
                    "WC_017",
                    Some(&scenario::ctx(MatchSide::Opp, Some(other.entity_id))),
                )
                .dynamic
                .is_none());
        }
        let details =
            tracker.card_related_context("WC_017", Some(&scenario::ctx(MatchSide::Opp, Some(90))));
        let mut ids: Vec<_> = details
            .dynamic
            .expect("hidden replacement candidates")
            .cards
            .into_iter()
            .map(|card| card.card_id)
            .collect();
        ids.sort_unstable();
        assert_eq!(ids, ["GIL_608", "VAC_407"]);
        scenario::power(
            &mut parser,
            &mut tracker,
            "~90 VAC_407\n:t=M\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
            usize::MAX,
        );
        assert!(tracker
            .opp_vm()
            .hand
            .iter()
            .any(|card| card.entity_id == 90 && card.card_id.as_deref() == Some("VAC_407")));
    }
}

#[test]
fn soloist_history_requires_its_own_discovery_or_secret_cast() {
    let mut db = cards();
    db.iter_mut()
        .find(|c| c.id == "HERO_09")
        .unwrap()
        .card_class = Some("HUNTER".into());
    db.push(card("ETC_028", 9800, "口琴独演者", "MINION", 5));
    let mut trap = card("AT_060", 9801, "捕熊陷阱", "SPELL", 2);
    trap.card_class = Some("HUNTER".into());
    trap.mechanics = Some(vec!["SECRET".into()]);
    db.push(trap);
    let (mut t, mut p) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(256589),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    let row =
        |t: &Tracker| t.opponent_row_details("ETC_028", Some(&scenario::ctx(MatchSide::Opp, None)));
    let offered = |t: &Tracker| {
        row(t)
            .dynamic
            .is_some_and(|pool| pool.cards.iter().any(|card| card.card_id == "AT_060"))
    };
    let run = |p: &mut PowerLogParser, t: &mut Tracker, text| {
        scenario::power(p, t, text, usize::MAX);
    };
    run(
        &mut p,
        &mut t,
        "+78 PLAIN_SRC\n:t=M\n:p=2\n:z=PLAY\n+80 ETC_028\n:t=M\n:p=2\n:z=HAND\n\
        >PLAY 80 0\n@80 z=PLAY\n.\n@78 z=GRAVEYARD\n@1 STEP=MAIN_ACTION",
    );
    assert!(row(&t).dynamic.is_none());

    // 同一物理随从的后续打出在任何产物可见前先打开了一次选择。
    run(
        &mut p,
        &mut t,
        "@80 z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n+81\n:p=2\n:z=SETASIDE",
    );
    let mut events = Vec::new();
    for line in [
        "id=17 Player=UNKNOWN HUMAN PLAYER ChoiceType=GENERAL CountMin=1 CountMax=1",
        "Source=80",
        "Entities[0]=81",
    ] {
        scenario::parse(&mut p, &mut events, "EntityChoices", line);
    }
    t.feed_power_events(&events, false, true);
    run(&mut p, &mut t, ".\n.\n@1 STEP=MAIN_ACTION");
    assert!(offered(&t));
    assert!(row(&t).played_reveals.is_empty());

    // 第三次打出没有选择日志行，一枚匿名奥秘在自身 `POWER` 期间直接入场。
    run(
        &mut p,
        &mut t,
        "@80 z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
        +90\n:p=2\n:z=SETASIDE\n@90 SECRET=1\n@90 z=SECRET\n.\n.\n@1 STEP=MAIN_ACTION",
    );
    assert!(offered(&t));
    assert!(row(&t).played_reveals.is_empty());
    run(
        &mut p,
        &mut t,
        "~90 AT_060\n:p=2\n:t=S\n:z=SECRET\n:CREATOR=80\n@90 z=GRAVEYARD\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(row(&t).played_reveals[0].card_id, "AT_060");
    run(&mut p, &mut t, "+91 PLAIN_SRC\n:p=2\n:t=M\n:z=PLAY\n@80 z=HAND\n>PLAY 80 0\n@80 z=PLAY\n.\n@1 STEP=MAIN_ACTION");
    let latest = row(&t);
    assert!(latest.dynamic.is_none() && latest.played_reveals.is_empty());
    assert_eq!(latest.earlier_play_reveals[0].card_id, "AT_060");
}

#[test]
fn a_hidden_secret_play_and_its_trigger_product_become_public_separately() {
    let mut db = cards();
    for (id, dbf, class) in [("MAW_018", 9901, "ROGUE"), ("MAW_006", 9902, "MAGE")] {
        let mut secret = card(id, dbf, id, "SPELL", 2);
        secret.mechanics = Some(vec!["SECRET".into()]);
        secret.card_class = Some(class.into());
        db.push(secret);
    }
    let (mut t, mut p) = start_with_cards(rules(), db);
    let played = |t: &Tracker, id: &str| t.opp_vm().played.iter().any(|card| card.card_id == id);
    let row =
        |t: &Tracker| t.opponent_row_details("MAW_018", Some(&scenario::ctx(MatchSide::Opp, None)));
    scenario::power(
        &mut p,
        &mut t,
        "+80\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 SECRET=1\n@80 z=SECRET\n.\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert!(!played(&t, "MAW_018"));
    scenario::power(
        &mut p,
        &mut t,
        "~80 MAW_018\n:t=S\n:p=2\n:z=SECRET\n>TRIGGER 80 0\n@80 z=SETASIDE\n\
         +90\n:p=2\n:z=SETASIDE\n@90 SECRET=1\n@90 z=SECRET\n.\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert!(played(&t, "MAW_018"));
    assert!(row(&t).trigger_reveals.is_empty());
    scenario::power(
        &mut p,
        &mut t,
        "~90 MAW_006\n:t=S\n:p=2\n:CREATOR=80\n:z=SECRET\n@90 z=GRAVEYARD\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert_eq!(
        row(&t)
            .trigger_reveals
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["MAW_006"]
    );
    assert!(!played(&t, "MAW_006"));
}

#[test]
fn delayed_class_on_an_unknown_starting_skin_survives_a_hero_replacement() {
    let mut parser = PowerLogParser::new();
    let mut tracker = Tracker::new(Box::new(MapCardsDb::from_cards(Vec::new())));
    tracker.feed_power_events(&ranked_header(&mut parser), false, true);
    scenario::power(
        &mut parser,
        &mut tracker,
        "+4 FUTURE_SKIN\n:t=H\n:p=1\n:z=PLAY\n@2 HERO_ENTITY=4",
        usize::MAX,
    );
    assert_eq!(tracker.class_of_player(1), None);
    scenario::power(&mut parser, &mut tracker, "@4 CLASS=SHAMAN", usize::MAX);
    assert_eq!(tracker.class_of_player(1).as_deref(), Some("SHAMAN"));
    scenario::power(
        &mut parser,
        &mut tracker,
        "+6 REPLACEMENT\n:t=H\n:p=1\n:z=PLAY\n@2 HERO_ENTITY=6\n@6 CLASS=MAGE",
        usize::MAX,
    );
    assert_eq!(tracker.class_of_player(1).as_deref(), Some("SHAMAN"));
}

/// 对手的来源实体 `source`（卡号 `card_id`、类型 `card_type`，在场）的一个 TRIGGER 块把隐藏的 `made` 生成进对手手牌，
/// `CREATOR` 指向来源实体。
fn opp_creates(
    p: &mut PowerLogParser,
    t: &mut Tracker,
    source: i64,
    card_id: &str,
    card_type: &str,
    made: i64,
) {
    scenario::power(
        p,
        t,
        &format!(
            "+{source} {card_id}\n:t={card_type}\n:p=2\n:z=PLAY\n\
             >TRIGGER {source} 0\n+{made}\n:p=2\n:z=HAND\n:CREATOR={source}\n."
        ),
        usize::MAX,
    );
}

/// 对手打出隐藏手牌 `id`，PLAY 块内揭示为随从 `card_id`。
fn opp_plays_minion(p: &mut PowerLogParser, t: &mut Tracker, id: i64, card_id: &str) {
    scenario::power(
        p,
        t,
        &format!(">PLAY {id} 0\n~{id} {card_id}\n:p=2\n:t=M\n:z=PLAY\n."),
        usize::MAX,
    );
}

fn hand_card(t: &Tracker, entity_id: i64) -> OppHandCardVM {
    let hand = t.opp_vm().hand;
    let card = hand
        .iter()
        .find(|c| c.entity_id == entity_id)
        .cloned()
        .unwrap_or_else(|| panic!("对手手牌里应有实体 {entity_id}：{hand:?}"));
    assert!(
        card.card_id.is_none() && card.name.is_none(),
        "Hidden identity must remain unknown"
    );
    card
}

fn candidate_ids(c: &OppHandCardVM) -> Option<Vec<String>> {
    c.possible_cards
        .as_ref()
        .map(|pool| pool.iter().map(|p| p.card_id.clone()).collect())
}

#[test]
fn fixed_cost_hand_products_follow_the_loaded_action_side() {
    let mut texts = read_rule_texts();
    let mut pools: serde_json::Value =
        serde_json::from_str(&texts["opponentCreatorPools.json"]).unwrap();
    pools["fixedCostHandProducts"]["anyPlay"] = serde_json::json!([]);
    pools["fixedCostHandProducts"]["oppPlay"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!("GIL_213"));
    texts.insert("opponentCreatorPools.json".to_owned(), pools.to_string());

    for (rules, expected_by_side) in [
        (rules(), [Some(2), Some(2)]),
        (RuleSet::from_texts(&texts), [None, Some(2)]),
    ] {
        let mut db = cards();
        db.push(card("GIL_213", 46_665, "Tanglefur Mystic", "MINION", 3));
        let (mut t, mut p) = start_with_cards(rules, db);
        t.on_power(&hm_core::events::PowerEvent::GameMeta {
            build_number: Some(258_741),
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            scenario_id: None,
        });
        for (controller, source, product, expected) in [
            (1, 80, 90, expected_by_side[0]),
            (2, 81, 91, expected_by_side[1]),
        ] {
            scenario::power(
                &mut p,
                &mut t,
                &format!(
                    "+{source} GIL_213\n:t=M\n:p={controller}\n:z=HAND\n\
                     >PLAY {source} 0\n@{source} z=PLAY\n>POWER {source} 0\n\
                     +{product}\n:t=M\n:p=2\n:CREATOR={source}\n:z=HAND\n\
                     @{product} DISPLAYED_CREATOR={source}\n.\n."
                ),
                1,
            );
            let row = hand_card(&t, product);
            assert_eq!(row.creator_card_id.as_deref(), Some("GIL_213"));
            assert_eq!(row.generated_printed_cost, expected, "source {source}");
            assert_eq!(row.live_creator_pool, expected.map(|_| true));
            let detail = t.card_related_context(
                "GIL_213",
                Some(&scenario::ctx(MatchSide::Opp, Some(product))),
            );
            assert_eq!(
                detail
                    .dynamic
                    .is_some_and(|pool| pool.cards.iter().any(|card| card.card_id == "M_GEN")),
                expected.is_some(),
                "source {source}"
            );
        }
    }
}

#[test]
fn clash_discount_belongs_to_the_casters_generated_copy() {
    let mut db = cards();
    db.push(card("TID_715", 75633, "巨型剧斗", "SPELL", 3));
    let mut neptulon = card("TID_712", 75583, "猎潮者耐普图隆", "MINION", 10);
    neptulon.mechanics = Some(vec!["COLOSSAL".into()]);
    db.push(neptulon);
    let (mut t, mut p) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(256589),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(
        &mut p,
        &mut t,
        "+79 TID_712\n:t=M\n:p=2\n:z=HAND\n\
        +80 TID_715\n:t=S\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
        +90\n:p=2\n:CREATOR=80\n:z=HAND\n@90 DISPLAYED_CREATOR=80\n\
        +91 TID_712\n:t=M\n:p=1\n:CREATOR=80\n:z=HAND\n@91 DISPLAYED_CREATOR=80\n.\n@80 z=GRAVEYARD\n.",
        1,
    );
    let hand = |t: &Tracker, id| {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == id)
            .unwrap()
    };
    let ctx = hm_contract::types::CardQueryContext {
        side: hm_contract::types::MatchSide::Opp,
        entity_id: None,
        match_started_at: t.match_started_at().unwrap(),
    };
    let before = t.opponent_row_details("TID_715", Some(&ctx));
    assert!(before.played_reveals.is_empty());
    assert_eq!(before.given_to_us.len(), 1);
    assert_eq!(before.given_to_us[0].generation_discount, None);
    assert_eq!(hand(&t, 90).visible_cost(), None);
    scenario::power(
        &mut p,
        &mut t,
        "~90 TID_712\n:p=2\n:z=HAND\n:CREATOR=80\n:DISPLAYED_CREATOR=80\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(hand(&t, 79).visible_cost(), Some(10));
    assert_eq!(hand(&t, 90).visible_cost(), Some(8));
    scenario::power(&mut p, &mut t, "@90 COST=5", 1);
    assert_eq!(hand(&t, 90).visible_cost(), Some(5));
    let detail = t.opponent_row_details("TID_715", Some(&ctx));
    assert_eq!(detail.played_reveals.len(), 1);
    assert_eq!(detail.played_reveals[0].generation_discount, Some(2));
    assert_eq!(detail.given_to_us[0].generation_discount, None);
}

#[test]
fn flame_behemoth_shows_both_zero_cost_mechs_only_after_their_reveals() {
    let mut db = cards();
    db.push(card("TTN_716", 97593, "烈焰猛兽", "MINION", 6));
    for (id, dbf, name) in [
        ("TTN_077", 97005, "酷冰机器人"),
        ("TTN_852", 98054, "崇高的迷你机"),
    ] {
        let mut mech = card(id, dbf, name, "MINION", 2);
        mech.races = Some(vec!["MECHANICAL".into()]);
        mech.mechanics = Some(vec!["MAGNETIC".into()]);
        db.push(mech);
    }
    let (mut tracker, mut parser) = start_with_cards(rules(), db);
    tracker.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(256589),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    let query = scenario::ctx(MatchSide::Opp, None);
    scenario::power(
        &mut parser,
        &mut tracker,
        "+80 TTN_716\n:t=M\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
        +90\n:p=2\n:CREATOR=80\n:z=HAND\n@90 DISPLAYED_CREATOR=80\n\
        +91\n:p=2\n:CREATOR=80\n:z=HAND\n@91 DISPLAYED_CREATOR=80\n.\n.",
        1,
    );
    let cost = |tracker: &Tracker, id| {
        tracker
            .opp_vm()
            .hand
            .into_iter()
            .find(|card| card.entity_id == id)
            .unwrap()
            .visible_cost()
    };
    for (entity, face) in [(90, "TTN_077"), (91, "TTN_852")] {
        assert_eq!(hand_card(&tracker, entity).visible_cost(), None);
        scenario::power(
            &mut parser,
            &mut tracker,
            &format!("~{entity} {face}\n:p=2\n:z=HAND\n:CREATOR=80\n@1 STEP=MAIN_ACTION"),
            1,
        );
        assert_eq!(cost(&tracker, entity), Some(0));
    }
    scenario::power(&mut parser, &mut tracker, "@91 COST=4", 1);
    assert_eq!(cost(&tracker, 91), Some(4));
    let details = tracker.opponent_row_details("TTN_716", Some(&query));
    let generated: Vec<_> = details
        .played_reveals
        .iter()
        .map(|c| (c.card_id.as_str(), c.generation_discount))
        .collect();
    assert_eq!(generated, [("TTN_077", Some(2)), ("TTN_852", Some(2))]);
}

#[test]
fn frantic_forger_hidden_spell_keeps_the_mana_from_its_battlecry() {
    const FORGER: &str = "JAIL_986";
    for (resources, source_cost, payment, expected_costs) in [
        (7, 1, Some(1), Some(&[0, 4, 6][..])),
        (7, 3, Some(3), Some(&[0, 4][..])),
        (2, 2, Some(2), Some(&[0][..])),
        (7, 3, None, None),
    ] {
        let mut db: Vec<_> = cards()
            .into_iter()
            .filter(|card| matches!(card.id.as_str(), "HERO_08" | "HERO_09"))
            .collect();
        db.push(card(FORGER, 126_937, "Frantic Forger", "MINION", 2));
        for (id, dbf, cost) in [
            ("FORGER_SPELL_0", 9003, 0),
            ("FORGER_SPELL_4", 9004, 4),
            ("FORGER_SPELL_6", 9005, 6),
            ("FORGER_SPELL_7", 9006, 7),
        ] {
            db.push(CardData {
                card_class: Some("MAGE".into()),
                ..card(id, dbf, id, "SPELL", cost)
            });
        }
        let (mut tracker, mut parser) = start_with_cards(rules(), db);
        tracker.on_power(&hm_core::events::PowerEvent::GameMeta {
            build_number: Some(258_741),
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_STANDARD".into()),
            scenario_id: None,
        });
        scenario::power(
            &mut parser,
            &mut tracker,
            &format!(
                "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
                 @3 RESOURCES={resources}\n@3 TEMP_RESOURCES=0\n@3 RESOURCES_USED=0\n\
                 @3 NUM_RESOURCES_SPENT_THIS_GAME=10\n\
                 +80 {FORGER}\n:t=M\n:p=2\n:z=HAND\n:COST={source_cost}\n\
                 +81 {FORGER}\n:t=M\n:p=2\n:z=PLAY\n@1 STEP=MAIN_ACTION"
            ),
            usize::MAX,
        );
        let paid_tag = payment.map_or_else(String::new, |amount| {
            format!("@3 NUM_RESOURCES_SPENT_THIS_GAME={}\n", 10 + amount)
        });
        scenario::power(
            &mut parser,
            &mut tracker,
            &format!(
                ">PLAY 80 0\n@3 RESOURCES_USED={source_cost}\n{paid_tag}@80 z=PLAY\n>POWER 80 0\n\
                 +90\n:p=2\n:CREATOR=80\n:z=HAND\n:3630=1\n@90 DISPLAYED_CREATOR=80\n.\n.\n\
                 @1 STEP=MAIN_ACTION"
            ),
            usize::MAX,
        );
        let query = scenario::ctx(MatchSide::Opp, Some(90));
        let costs = |tracker: &Tracker| {
            tracker
                .card_related_context(FORGER, Some(&query))
                .dynamic
                .map(|pool| {
                    let mut costs = pool
                        .cards
                        .into_iter()
                        .map(|card| card.cost)
                        .collect::<Vec<_>>();
                    costs.sort_unstable();
                    costs
                })
        };
        let hand = hand_card(&tracker, 90);
        assert_eq!(hand.creator_card_id.as_deref(), Some(FORGER));
        assert_eq!(hand.temporary, Some(true));
        assert!(hand.card_id.is_none());
        assert_eq!(hand.live_creator_pool, expected_costs.map(|_| true));
        assert_eq!(costs(&tracker).as_deref(), expected_costs);

        scenario::power(&mut parser, &mut tracker, "@3 TEMP_RESOURCES=3", 1);
        assert_eq!(costs(&tracker).as_deref(), expected_costs);

        if payment == Some(1) {
            scenario::power(&mut parser, &mut tracker, "@90 DISPLAYED_CREATOR=81", 1);
            assert!(costs(&tracker).is_none());
            assert_ne!(hand_card(&tracker, 90).live_creator_pool, Some(true));
        }
    }
}

#[test]
fn nellie_crew_price_follows_the_triggering_ship_and_patch() {
    let mut db = cards();
    let mut ship = card("TSC_660t", 74895, "Nellie's Pirate Ship", "MINION", 5);
    ship.collectible = false;
    db.push(ship);
    db.push(card("TSC_660", 74894, "Nellie", "MINION", 7));
    for (id, dbf, name, cost) in [
        ("NEW1_027", 680, "Southsea Captain", 3),
        ("NEW1_018", 999, "Bloodsail Raider", 2),
        ("AT_070", 2757, "Skycap'n Kragg", 7),
    ] {
        let mut pirate = card(id, dbf, name, "MINION", cost);
        pirate.races = Some(vec!["PIRATE".into()]);
        db.push(pirate);
    }
    let rules = rules();
    for (build_number, fixed, delta, price) in [
        (Some(260_747), Some(1), None, Some(1)),
        (Some(195_635), Some(1), None, Some(1)),
        (Some(195_634), None, Some(-2), Some(1)),
        (Some(163_976), None, Some(-2), Some(1)),
        (Some(163_975), None, Some(-1), Some(2)),
        (Some(141_643), None, Some(-1), Some(2)),
        (Some(141_642), Some(1), None, Some(1)),
        (Some(135_540), Some(1), None, Some(1)),
        // 版本缺失或早于上线时，仅保留已知卡的印刷费用。
        (Some(135_539), None, None, Some(3)),
        (None, None, None, Some(3)),
    ] {
        let (mut t, mut p) = start_with_cards(rules.clone(), db.clone());
        t.on_power(&hm_core::events::PowerEvent::GameMeta {
            build_number,
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            scenario_id: None,
        });
        scenario::power(
            &mut p,
            &mut t,
            "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+80 TSC_660t\n:t=M\n:p=2\n:z=PLAY\n\
             +81 TSC_660t\n:t=M\n:p=2\n:z=PLAY\n+82 TSC_660\n:t=M\n:p=2\n:z=PLAY\n\
             @80 z=GRAVEYARD\n>TRIGGER 80 0 DEATHRATTLE\n\
             +90\n:p=2\n:CREATOR=80\n:z=HAND\n@90 DISPLAYED_CREATOR=80\n\
             +91 NEW1_027\n:t=M\n:p=2\n:CREATOR=80\n:z=HAND\n\
             +92\n:p=2\n:CREATOR=80\n:z=HAND\n@92 DISPLAYED_CREATOR=81\n\
             +95\n:p=2\n:z=HAND\n@95 DISPLAYED_CREATOR=80\n\
             +96\n:p=2\n:z=HAND\n.\n\
             +93\n:p=2\n:CREATOR=80\n:z=HAND\n\
             >TRIGGER 82 0\n+94\n:p=2\n:CREATOR=82\n:z=HAND\n.\n\
             >TRIGGER 81 0 END_TURN\n+97\n:p=2\n:CREATOR=81\n:z=HAND\n.\n@1 STEP=MAIN_ACTION",
            1,
        );
        let hidden = hand_card(&t, 90);
        assert_eq!(
            (hidden.generation_cost, hidden.cost_delta),
            (fixed, delta),
            "{build_number:?}"
        );
        let hand = |t: &Tracker, id| {
            t.opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == id)
                .unwrap()
        };
        assert_eq!(hand(&t, 91).visible_cost(), price);
        let shown = hand_card(&t, 95);
        assert_eq!((shown.generation_cost, shown.cost_delta), (fixed, delta));
        for id in [92, 93, 94, 96, 97] {
            let other = hand_card(&t, id);
            assert_ne!(other.live_creator_pool, Some(true), "{id}");
            assert_eq!(
                (other.generation_cost, other.cost_delta),
                (None, None),
                "{id}"
            );
        }
        let ctx = scenario::ctx(MatchSide::Opp, Some(90));
        let pool = t
            .card_related_context("TSC_660t", Some(&ctx))
            .dynamic
            .unwrap();
        let candidate = pool.cards.iter().find(|c| c.card_id == "NEW1_027").unwrap();
        let expected = (3, fixed, delta.map(|n| -n));
        assert_eq!(
            (
                candidate.cost,
                candidate.generation_cost,
                candidate.generation_discount
            ),
            expected
        );
        scenario::power(
            &mut p,
            &mut t,
            "~90 NEW1_027\n:p=2\n:t=M\n:z=HAND\n:CREATOR=80\n@1 STEP=MAIN_ACTION\n\
             ~95 NEW1_018\n:p=2\n:t=M\n:z=HAND\n:CREATOR=80\n@1 STEP=MAIN_ACTION",
            usize::MAX,
        );
        assert_eq!(hand(&t, 90).visible_cost(), price);
        assert_eq!(
            hand(&t, 95).visible_cost(),
            fixed.or(Some(2 + delta.unwrap_or_default()))
        );
        scenario::power(&mut p, &mut t, "@90 COST=5\n@1 STEP=MAIN_ACTION", 1);
        assert_eq!(hand(&t, 90).visible_cost(), Some(5));
        let row = t.opponent_row_details("TSC_660t", Some(&scenario::ctx(MatchSide::Opp, None)));
        let mut results: Vec<_> = row
            .trigger_reveals
            .iter()
            .map(|c| (c.cost, c.generation_cost, c.generation_discount))
            .collect();
        results.sort_unstable();
        assert_eq!(results, [(2, fixed, expected.2), expected, expected]);
    }
}

#[test]
fn supernova_spells_keep_their_price_when_revealed() {
    let mut db = cards();
    db.push(card("GDB_301", 111896, "Supernova", "SPELL", 8));
    let mut trial = card("TTN_470", 97700, "Trial by Fire", "SPELL", 7);
    trial.spell_school = Some("FIRE".into());
    db.push(trial);
    let (mut t, mut p) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(256589),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(
        &mut p,
        &mut t,
        "+80 GDB_301\n:t=S\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
        +90\n:p=2\n:CREATOR=80\n:z=HAND\n@90 DISPLAYED_CREATOR=80\n\
        +91 TTN_470\n:t=S\n:p=2\n:CREATOR=80\n:z=HAND\n@91 DISPLAYED_CREATOR=80\n\
        +92\n:p=2\n:CREATOR=80\n:z=HAND\n@92 DISPLAYED_CREATOR=5\n.\n@80 z=GRAVEYARD\n.",
        1,
    );
    let hand = |t: &Tracker, id| {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == id)
            .unwrap()
    };
    assert_eq!(hand(&t, 90).generation_cost, Some(1));
    assert_eq!(hand(&t, 91).visible_cost(), Some(1));
    let conflict = hand(&t, 92);
    assert_eq!(
        (
            conflict.generation_cost,
            conflict.live_creator_pool,
            conflict.known_card_type
        ),
        (None, None, None)
    );
    scenario::power(
        &mut p,
        &mut t,
        "~90 TTN_470\n:p=2\n:t=S\n:z=HAND\n:CREATOR=80\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(hand(&t, 90).visible_cost(), Some(1));
    scenario::power(&mut p, &mut t, "@90 COST=5", 1);
    let changed = hand(&t, 90);
    assert_eq!(
        (changed.visible_cost(), changed.generation_cost),
        (Some(5), Some(1))
    );
    assert_eq!(hand(&t, 91).visible_cost(), Some(1));
    let query = scenario::ctx(MatchSide::Opp, None);
    let detail = t.opponent_row_details("GDB_301", Some(&query));
    let copies: Vec<_> = detail
        .played_reveals
        .iter()
        .map(|card| (card.card_id.as_str(), card.cost, card.generation_cost))
        .collect();
    assert_eq!(copies, [("TTN_470", 7, Some(1)); 2]);
}

#[test]
fn generated_card_discount_uses_the_confirmed_source_entity() {
    let (mut tracker, mut parser) = start();
    scenario::power(
        &mut parser,
        &mut tracker,
        "+80 CORE_GIL_836\n:t=S\n:p=2\n:z=PLAY\n\
         +81 JAIL_458t4\n:p=2\n:z=PLAY\n+82 JAIL_458t4\n:p=2\n:z=PLAY\n\
         +83 GVG_003\n:t=S\n:p=2\n:z=PLAY\n+84 TIME_857\n:t=S\n:p=2\n:z=PLAY\n\
         >POWER 80 0\n+100\n:p=2\n:z=HAND\n:CREATOR=80\n.\n\
         >TRIGGER 81 0\n+101\n:p=2\n:z=HAND\n+102\n:p=2\n:z=HAND\n+103\n:p=2\n:z=HAND\n.\n\
         >POWER 83 0\n+104\n:p=2\n:z=HAND\n.\n\
         >POWER 84 0\n+105\n:p=2\n:CREATOR=84\n:z=HAND\n+106\n:p=2\n:z=HAND\n+107\n:p=2\n:z=HAND\n.\n\
         @101 CREATOR=81\n@102 DISPLAYED_CREATOR=81\n@103 CREATOR=82\n@104 DISPLAYED_CREATOR=83\n\
         @106 DISPLAYED_CREATOR=84",
        usize::MAX,
    );
    for (entity, expected) in [
        (100, Some(-1)),
        (101, Some(-2)),
        (102, Some(-2)),
        (103, None),
        (104, Some(-3)),
        (105, Some(-2)),
        (106, Some(-2)),
        (107, None),
    ] {
        assert_eq!(
            hand_card(&tracker, entity).cost_delta,
            expected,
            "entity {entity}"
        );
    }
}

#[test]
fn announce_darkness_prices_candidates_and_only_confirmed_products() {
    let mut db = cards();
    for mut card in [
        card("VAC_941", 107807, "Announce Darkness", "SPELL", 1),
        card("BT_196", 57326, "Keli'dan the Breaker", "MINION", 6),
        card("AV_308", 67826, "Grave Defiler", "MINION", 1),
    ] {
        card.card_class = Some("WARLOCK".into());
        db.push(card);
    }
    let (mut t, mut p) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(
        &mut p,
        &mut t,
        "+70 VAC_941\n:t=S\n:p=1\n:z=HAND\n@1 STEP=MAIN_ACTION",
        1,
    );
    let own_query = scenario::ctx(MatchSide::Me, Some(70));
    let candidates = |details: hm_core::tracker::card_details::CardRelatedContext| {
        let pool = details.dynamic.expect("Warlock replacement candidates");
        pool.cards
            .into_iter()
            .map(|card| (card.card_id, card.cost, card.generation_discount))
            .collect::<Vec<_>>()
    };
    let expect_pool = [
        ("AV_308".to_owned(), 1, Some(1)),
        ("BT_196".to_owned(), 6, Some(1)),
    ];
    let mut own = candidates(t.card_related_context("VAC_941", Some(&own_query)));
    own.sort_unstable();
    assert_eq!(own, expect_pool);

    scenario::power(
        &mut p,
        &mut t,
        "+80 VAC_941\n:t=S\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +90\n:p=2\n:t=M\n:CREATOR=80\n:z=HAND\n@90 DISPLAYED_CREATOR=80\n\
         +91 AV_308\n:p=2\n:t=M\n:CREATOR=80\n:z=HAND\n@91 DISPLAYED_CREATOR=80\n.\n.\n\
         ~20 AV_308\n:p=2\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION",
        1,
    );
    let opp_query = scenario::ctx(MatchSide::Opp, None);
    let mut opp = candidates(t.card_related_context("VAC_941", Some(&opp_query)));
    opp.sort_unstable();
    assert_eq!(opp, expect_pool);
    let hidden = hand_card(&t, 90);
    assert_eq!((hidden.visible_cost(), hidden.cost_delta), (None, Some(-1)));
    scenario::power(
        &mut p,
        &mut t,
        "~90 BT_196\n:p=2\n:z=HAND\n:CREATOR=80\n@1 STEP=MAIN_ACTION",
        1,
    );
    let cost = |t: &Tracker, entity| {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|card| card.entity_id == entity)
            .expect("opponent hand entity")
            .visible_cost()
    };
    assert_eq!(cost(&t, 90), Some(5));
    assert_eq!(cost(&t, 91), Some(0));
    assert_eq!(cost(&t, 20), Some(1));
    scenario::power(&mut p, &mut t, "@90 COST=4", 1);
    assert_eq!(cost(&t, 90), Some(4));
}

#[test]
fn aya_coin_variant_requires_a_public_reveal_from_the_same_resolution() {
    let (mut tracker, mut parser) = start();
    let feed = |p: &mut PowerLogParser, t: &mut Tracker, lines: &str| {
        scenario::power(p, t, lines, usize::MAX);
    };
    let transform = |targets: &[i64]| {
        let mut text = ">POWER 80 0\n".to_owned();
        for id in targets {
            text.push_str(
                "SUB_SPELL_START - SpellPrefabGUID=JAILFX_AyaLotusKingpin_CardInHand_Transform_Super:abc Source=0 TargetCount=1\n",
            );
            text.push_str(&format!(
                "Targets[0] = [entityName=UNKNOWN ENTITY [cardType=INVALID] id={id} zone=HAND zonePos=1 cardId= player=2]\nSUB_SPELL_END\n"
            ));
        }
        text.push('.');
        text
    };
    let id_in_hand = |t: &Tracker, entity| {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == entity)
            .unwrap()
            .card_id
    };
    feed(
        &mut parser,
        &mut tracker,
        "+80 JAIL_504\n:t=M\n:p=2\n:z=PLAY\n\
         +100 GAME_005\n:t=S\n:p=2\n:z=HAND\n+101\n:p=2\n:z=HAND\n\
         +102\n:p=2\n:z=HAND\n+103\n:p=2\n:z=HAND\n+104\n:p=2\n:z=HAND\n\
         +105\n:p=2\n:z=SETASIDE\n~105 JAIL_504t2\n:p=2\n:z=GRAVEYARD\n@1 STEP=MAIN_ACTION",
    );
    feed(&mut parser, &mut tracker, &transform(&[100, 101, 102]));
    for target in [100, 101, 102] {
        assert_eq!(hand_card(&tracker, target).coin, Some(true));
    }
    assert_eq!(hand_card(&tracker, 103).coin, None);

    feed(
        &mut parser,
        &mut tracker,
        "~100 JAIL_504t\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(id_in_hand(&tracker, 101).as_deref(), Some("JAIL_504t"));
    assert_eq!(id_in_hand(&tracker, 102).as_deref(), Some("JAIL_504t"));
    assert_eq!(id_in_hand(&tracker, 103), None);

    feed(
        &mut parser,
        &mut tracker,
        "+81 TIME_713t\n:t=M\n:p=1\n:z=PLAY\n>TRIGGER 81 0\n\
         +106\n:p=2\n:z=HAND\n@106 DISPLAYED_CREATOR=81\n\
         +107\n:p=2\n:z=HAND\n@107 DISPLAYED_CREATOR=80\n.",
    );
    assert_eq!(id_in_hand(&tracker, 106).as_deref(), Some("JAIL_504t"));
    assert_eq!(id_in_hand(&tracker, 107), None);

    feed(&mut parser, &mut tracker, &transform(&[101, 103, 104]));
    assert_eq!(id_in_hand(&tracker, 101), None);
    assert_eq!(id_in_hand(&tracker, 102).as_deref(), Some("JAIL_504t"));
    feed(
        &mut parser,
        &mut tracker,
        "~101 JAIL_504t3\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(id_in_hand(&tracker, 104).as_deref(), Some("JAIL_504t3"));
    // A later public Aya resolution with no observed transform must also
    // invalidate the active replacement for future cards.
    feed(
        &mut parser,
        &mut tracker,
        ">POWER 80 0\n.\n>TRIGGER 81 0\n+108\n:p=2\n:z=HAND\n@108 DISPLAYED_CREATOR=81\n.",
    );
    assert_eq!(id_in_hand(&tracker, 108), None);
    assert_eq!(id_in_hand(&tracker, 104).as_deref(), Some("JAIL_504t3"));
    feed(
        &mut parser,
        &mut tracker,
        "~103 JAIL_504t2\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(hand_card(&tracker, 104).coin, Some(true));
    assert_eq!(id_in_hand(&tracker, 102).as_deref(), Some("JAIL_504t"));
    assert_eq!(id_in_hand(&tracker, 106).as_deref(), Some("JAIL_504t"));
}

#[test]
fn bewitch_uses_the_shaman_spell_pool_for_a_confirmed_hero_power_creator() {
    let mut db = cards();
    db.extend([
        CardData {
            collectible: false,
            ..card("GIL_504h", 47_631, "蛊惑", "HERO_POWER", 0)
        },
        CardData {
            card_class: Some("SHAMAN".into()),
            ..card("SHAMAN_SPELL", 9016, "萨满法术", "SPELL", 2)
        },
        CardData {
            card_class: Some("SHAMAN".into()),
            ..card("SHAMAN_MINION", 9017, "萨满随从", "MINION", 2)
        },
        CardData {
            card_class: Some("PRIEST".into()),
            ..card("PRIEST_SPELL", 9018, "牧师法术", "SPELL", 2)
        },
    ]);
    let (mut tracker, mut parser) = start_with_cards(rules(), db);
    tracker.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });

    scenario::power(
        &mut parser,
        &mut tracker,
        "+80 GIL_504h\n:p=2\n:CARDTYPE=HERO_POWER\n:z=PLAY\n\
         >TRIGGER 80 0\n+90\n:p=2\n:z=HAND\n:CREATOR=80\n\
         +91\n:p=2\n:z=HAND\n.\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );

    assert_eq!(
        pool_ids(&tracker, "GIL_504h"),
        Some(vec!["SHAMAN_SPELL".into()])
    );
    let hidden = hand_card(&tracker, 90);
    assert!(hidden.card_id.is_none());
    assert_eq!(hidden.creator_card_id.as_deref(), Some("GIL_504h"));
    assert_eq!(hidden.live_creator_pool, Some(true));
    let query = scenario::ctx(MatchSide::Opp, Some(90));
    let related = tracker
        .card_related_context("GIL_504h", Some(&query))
        .dynamic
        .expect("已确认直接创建的蛊惑暗牌应有候选");
    assert_eq!(related.cards.len(), 1);
    assert_eq!(related.cards[0].card_id, "SHAMAN_SPELL");
    assert_ne!(hand_card(&tracker, 91).live_creator_pool, Some(true));
}

#[test]
fn hidden_creator_pool_uses_actor_at_birth() {
    let mut cards = cards();
    for c in &mut cards {
        match c.id.as_str() {
            "HERO_08" => c.card_class = Some("MAGE".into()),
            "HERO_09" => c.card_class = Some("PRIEST".into()),
            _ => {}
        }
    }
    for (id, dbf, kind, class) in [
        ("LOE_003", 2999, "MINION", "MAGE"),
        ("MAGE_SPELL", 9005, "SPELL", "MAGE"),
        ("PRIEST_SPELL", 9006, "SPELL", "PRIEST"),
        ("WARRIOR_SPELL", 9007, "SPELL", "WARRIOR"),
        ("HERO_01", 7, "HERO", "WARRIOR"),
        ("WW_0700", 103471, "HERO", "NEUTRAL"),
    ] {
        cards.push(CardData {
            card_class: Some(class.into()),
            ..card(id, dbf, id, kind, 2)
        });
    }
    let (mut t, mut p) = start_with_cards(rules(), cards);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(256589),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(
        &mut p,
        &mut t,
        "+80 LOE_003\n:t=M\n:p=2\n:z=PLAY\n+81 LOE_003\n:t=M\n:p=1\n:z=PLAY\n\
         >TRIGGER 80 0\n+90\n:p=2\n:z=HAND\n:CREATOR=80\n+91\n:p=2\n:z=HAND\n\
         +93\n:p=2\n:z=HAND\n+94\n:p=2\n:z=HAND\n.\n\
         >TRIGGER 81 0\n+92\n:p=2\n:z=HAND\n:CREATOR=81\n.\n\
         +6 HERO_01\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=6\n\
         @91 DISPLAYED_CREATOR=80\n@93 DISPLAYED_CREATOR=81\n@94 CREATOR=80\n\
         >TRIGGER 80 0\n+95\n:p=2\n:z=HAND\n:CREATOR=80\n.\n\
         +7 WW_0700\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=7\n\
         >TRIGGER 80 0\n+96\n:p=2\n:z=HAND\n:CREATOR=80\n.",
        usize::MAX,
    );
    assert_eq!(t.class_of_player(2).as_deref(), Some("PRIEST"));
    for (entity, expected) in [
        (90, "PRIEST_SPELL"),
        (91, "PRIEST_SPELL"),
        (92, "MAGE_SPELL"),
        (94, "PRIEST_SPELL"),
        (95, "WARRIOR_SPELL"),
        (96, "WARRIOR_SPELL"),
    ] {
        let query = scenario::ctx(MatchSide::Opp, Some(entity));
        let related = t.card_related_context("LOE_003", Some(&query));
        let pool = related
            .dynamic
            .unwrap_or_else(|| panic!("missing pool for {entity}"));
        assert!(
            pool.cards.iter().any(|card| card.card_id == expected),
            "{entity}"
        );
        assert_eq!(
            pool.cards
                .iter()
                .filter(|card| card.card_id.ends_with("_SPELL"))
                .count(),
            1,
            "{entity}"
        );
    }
    let query = scenario::ctx(MatchSide::Opp, Some(93));
    let related = t.card_related_context("LOE_003", Some(&query));
    assert!(related.dynamic.is_none());
    assert!(related.suppress_creator_relations);
}

#[test]
fn visions_of_darkness_separates_the_retained_spell_from_the_discover_pick() {
    let mut db = cards();
    db.iter_mut()
        .find(|c| c.id == "HERO_09")
        .unwrap()
        .card_class = Some("PRIEST".into());
    db.push(card("RLK_816t3", 85_059, "Visions of Darkness", "SPELL", 3));
    db.push(CardData {
        card_class: Some("PRIEST".into()),
        spell_school: Some("SHADOW".into()),
        ..card("SHADOW_SPELL", 9005, "Shadow spell", "SPELL", 2)
    });
    let (mut t, mut p) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(
        &mut p,
        &mut t,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+80 RLK_816t3\n:t=S\n:p=2\n:z=HAND\n\
         >PLAY 80 0\n@80 z=PLAY\n+90\n:p=2\n:z=HAND\n:CREATOR=80\n:CREATOR_DBID=85059\n\
         >POWER 80 0\n+91\n:p=2\n:z=SETASIDE\n:CREATOR=80\n@91 z=HAND\n.\n\
         +92\n:p=2\n:z=HAND\n:CREATOR=80\n.\n",
        usize::MAX,
    );
    let retained = scenario::ctx(MatchSide::Opp, Some(90));
    assert!(t
        .card_related_context("RLK_816t3", Some(&retained))
        .dynamic
        .is_none());
    for entity in [91, 92] {
        let pick = scenario::ctx(MatchSide::Opp, Some(entity));
        assert!(t
            .card_related_context("RLK_816t3", Some(&pick))
            .dynamic
            .unwrap()
            .cards
            .iter()
            .any(|card| card.card_id == "SHADOW_SPELL"));
    }
}

#[test]
fn public_dark_gift_result_requires_the_same_play_parent_and_proxy() {
    let mut db = cards();
    db.iter_mut()
        .find(|c| c.id == "HERO_09")
        .unwrap()
        .card_class = Some("PRIEST".into());
    db.push(card("EDR_105", 113973, "疯狂生物", "MINION", 2));
    db.push(card("CHOICE", 9905, "三费随从", "MINION", 3));
    db.push(card("OTHER_CHOICE", 9906, "其他三费随从", "MINION", 3));
    let (mut t, mut p) = start_with_cards(rules(), db);
    let feed =
        |p: &mut PowerLogParser, t: &mut Tracker, s: &str| scenario::power(p, t, s, usize::MAX);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_STANDARD".into()),
        build_number: Some(256589),
        scenario_id: None,
    });
    feed(
        &mut p,
        &mut t,
        "+80 EDR_105\n:t=M\n:p=2\n:z=HAND\n+81 EDR_105\n:t=M\n:p=2\n:z=PLAY\n\
        >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n+90 EDR_102t\n:t=S\n:p=2\n:z=SETASIDE\n:CREATOR=80\n\
        @90 DISPLAYED_CREATOR=80\n>POWER 90 0\n+91 CHOICE\n:t=M\n:p=2\n:z=SETASIDE\n:CREATOR=90\n\
        @91 DISPLAYED_CREATOR=80\n@91 z=HAND\n+92 OTHER_CHOICE\n:t=M\n:p=2\n:z=SETASIDE\n:CREATOR=90\n\
        @92 DISPLAYED_CREATOR=81\n@92 z=HAND\n.\n.\n.",
    );
    let row = t.opponent_row_details("EDR_105", Some(&scenario::ctx(MatchSide::Opp, None)));
    assert_eq!(
        row.played_reveals
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["CHOICE"]
    );
}

#[test]
fn merch_seller_binds_a_hidden_draw_to_the_cross_deck_trigger() {
    let mut db = cards();
    db.push(card("CORE_ETC_111", 130822, "商品卖家", "MINION", 4));
    db.push(card("JAIL_436", 90001, "毒蛛噬咬", "SPELL", 2));
    let (mut t, mut p) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_STANDARD".into()),
        build_number: Some(256589),
        scenario_id: None,
    });
    scenario::power(
        &mut p,
        &mut t,
        "+80 CORE_ETC_111\n:t=M\n:p=1\n:z=PLAY\n>TRIGGER 80 0\n\
         +90\n:p=2\n:z=DECK\n@90 DISPLAYED_CREATOR=80\n\
         +91\n:p=2\n:z=DECK\n@91 DISPLAYED_CREATOR=999\n.\n\
         >POWER 80 0\n+92\n:p=2\n:z=DECK\n@92 DISPLAYED_CREATOR=80\n.\n\
         +81 CORE_ETC_111\n:t=M\n:p=2\n:z=PLAY\n>TRIGGER 81 0\n\
         +93\n:p=2\n:z=DECK\n@93 DISPLAYED_CREATOR=81\n.\n\
         @90 z=HAND\n@91 z=HAND\n@92 z=HAND\n@93 z=HAND",
        usize::MAX,
    );
    let hand = t.opp_vm().hand;
    for entity in [90, 91, 92, 93] {
        let slot = hand.iter().find(|card| card.entity_id == entity).unwrap();
        assert!(slot.card_id.is_none());
        assert_eq!(slot.live_creator_pool == Some(true), entity == 90);
        let ctx = scenario::ctx(MatchSide::Opp, Some(entity));
        let result = t.card_related_context("CORE_ETC_111", Some(&ctx));
        assert_eq!(result.dynamic.is_some(), entity == 90);
    }
}

#[test]
fn tidestone_keeps_the_new_spell_separate_from_its_ordinary_draws() {
    let mut db = cards();
    db.extend([
        card("TSC_641td", 73_736, "高戈奈斯潮汐之石", "SPELL", 1),
        card("CORE_SCH_512", 59_221, "通窍", "SPELL", 5),
    ]);
    let (mut t, mut parser) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(
        &mut parser,
        &mut t,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n+80 TSC_641td\n:t=S\n:p=2\n:z=HAND\n\
         +81 TSC_641td\n:t=S\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +90\n:p=2\n:z=DECK\n@90 DISPLAYED_CREATOR=80\n+91\n:p=2\n:z=DECK\n@91 DISPLAYED_CREATOR=80\n\
         @20 z=HAND\n.\n.\n@91 DISPLAYED_CREATOR=81\n@1 TURN=5\n@90 z=HAND\n@91 z=HAND",
        usize::MAX,
    );
    let vm = t.opp_vm();
    for entity in [20, 90, 91] {
        let slot = vm
            .hand
            .iter()
            .find(|card| card.entity_id == entity)
            .unwrap();
        assert!(slot.card_id.is_none());
        assert_eq!(slot.generation_cost, (entity == 90).then_some(1));
        assert_eq!(slot.live_creator_pool == Some(true), entity == 90);
    }
    let ctx = scenario::ctx(MatchSide::Opp, Some(90));
    assert!(t
        .card_related_context("TSC_641td", Some(&ctx))
        .dynamic
        .unwrap()
        .cards
        .iter()
        .any(|card| card.card_id == "CORE_SCH_512"));
}

#[test]
fn a_late_sideboard_creator_names_the_source_without_revealing_the_pick() {
    let mut data = cards();
    data.extend([
        card("JAIL_831", 125_998, "下水道之王", "MINION", 6),
        card("DINO_401", 118_404, "伟岸的德拉克雷斯", "MINION", 8),
        card("EDR_259", 114_868, "乌索尔", "MINION", 8),
        card("EDR_471", 114_353, "托尔托拉", "MINION", 10),
    ]);
    for (mode, format) in [
        ("GT_RANKED", Some("FT_STANDARD")),
        ("GT_RANKED", Some("FT_WILD")),
        ("GT_ARENA", None),
        ("GT_UNDERGROUND_ARENA", None),
    ] {
        let mut parser = PowerLogParser::new();
        let mut t = Tracker::new(Box::new(MapCardsDb::from_cards(data.clone())))
            .with_rules(Box::new(rules()))
            .with_now(Box::new(|| 36_000_000));
        t.feed_power_events(&ranked_header(&mut parser), false, true);
        t.on_power(&hm_core::events::PowerEvent::GameMeta {
            build_number: Some(258_741),
            game_type: Some(mode.into()),
            format_type: format.map(str::to_owned),
            scenario_id: None,
        });
        scenario::power(
            &mut parser,
            &mut t,
            "@1 STEP=MAIN_READY\n@1 TURN=3\n@3 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
             +80 JAIL_831\n:p=2\n:t=M\n:z=HAND\n+81 JAIL_831\n:p=2\n:t=M\n:z=HAND\n\
             >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n+90\n:p=2\n:z=SETASIDE\n@90 z=HAND",
            usize::MAX,
        );
        let slot = |t: &Tracker| {
            t.opp_vm()
                .hand
                .into_iter()
                .find(|card| card.entity_id == 90)
                .expect("chosen slot")
        };
        assert!(slot(&t).creator_card_id.is_none());
        let event = |creator: i64| format!("@90 DISPLAYED_CREATOR={creator}");
        scenario::power(&mut parser, &mut t, &event(80), usize::MAX);
        let hand = slot(&t);
        assert_eq!(hand.creator_card_id.as_deref(), Some("JAIL_831"), "{mode}");
        assert!(hand.card_id.is_none(), "{mode}");
        assert_eq!(hand.cost_delta, Some(-3), "{mode}");
        assert_eq!(hand.live_creator_pool.is_some(), format.is_none(), "{mode}");
        let query = hm_contract::types::CardQueryContext {
            side: MatchSide::Opp,
            entity_id: Some(90),
            match_started_at: t.match_started_at().expect("current match"),
        };
        let detail = t.card_related_context("JAIL_831", Some(&query));
        assert_eq!(
            detail.dynamic.map(|pool| pool.cards.len()),
            format.is_none().then_some(3)
        );
        scenario::power(&mut parser, &mut t, &event(81), usize::MAX);
        let conflicting = slot(&t);
        assert!(conflicting.creator_card_id.is_none(), "{mode}");
        assert!(conflicting.card_id.is_none(), "{mode}");
        assert!(conflicting.live_creator_pool.is_none(), "{mode}");
    }
}

#[test]
fn shuffled_sunwell_spells_are_identified_only_after_a_matching_public_reveal() {
    let mut db = cards();
    db.extend([
        card("RLK_590", 86228, "太阳之井", "SPELL", 9),
        card("CORE_SCH_512", 59221, "通窍", "SPELL", 5),
    ]);
    let (mut t, mut parser) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        build_number: Some(256589),
        scenario_id: None,
    });
    let feed =
        |p: &mut PowerLogParser, t: &mut Tracker, s: &str| scenario::power(p, t, s, usize::MAX);
    feed(
        &mut parser,
        &mut t,
        "+80 RLK_590\n:t=S\n:p=2\n:z=HAND\n+81 RLK_590\n:t=S\n:p=2\n:z=HAND\n\
        >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
        +90\n:p=2\n:z=HAND\n@90 DISPLAYED_CREATOR=80\n\
        +91\n:p=2\n:z=HAND\n@91 DISPLAYED_CREATOR=80\n.\n.\n@90 z=DECK\n@91 z=DECK",
    );
    let revealed = |t: &Tracker| {
        t.opponent_row_details("RLK_590", Some(&scenario::ctx(MatchSide::Opp, None)))
            .played_reveals
    };
    assert!(revealed(&t).is_empty());
    feed(
        &mut parser,
        &mut t,
        "@91 CREATOR=81\n~91 CORE_SCH_512\n:p=2\n:z=GRAVEYARD\n:CREATOR=81\n@1 TURN=4",
    );
    assert!(revealed(&t).is_empty());
    feed(
        &mut parser,
        &mut t,
        "~90 CORE_SCH_512\n:p=2\n:z=GRAVEYARD\n:CREATOR=80\n@1 TURN=5",
    );
    assert_eq!(
        revealed(&t)
            .iter()
            .map(|card| card.card_id.as_str())
            .collect::<Vec<_>>(),
        ["CORE_SCH_512"]
    );
}

#[test]
fn named_discards_keep_the_discovery_play_and_reject_a_different_creator_entity() {
    let mut db = cards();
    db.iter_mut()
        .find(|c| c.id == "HERO_09")
        .unwrap()
        .card_class = Some("PRIEST".into());
    db.extend([
        card("TRL_349", 100001, "血顶战略家", "MINION", 3),
        card("EX1_567", 100002, "毁灭之锤", "WEAPON", 5),
        CardData {
            card_class: Some("PRIEST".into()),
            ..card("CS2_004", 613, "真言术：盾", "SPELL", 1)
        },
    ]);
    let (mut t, mut p) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        build_number: Some(256589),
        scenario_id: None,
    });
    let feed =
        |p: &mut PowerLogParser, t: &mut Tracker, s: &str| scenario::power(p, t, s, usize::MAX);
    feed(
        &mut p,
        &mut t,
        "+79 EX1_567\n:t=WEAPON\n:p=2\n:z=HAND\n@79 z=PLAY\n\
        +80 TRL_349\n:t=M\n:p=2\n:z=HAND\n+81 TRL_349\n:t=M\n:p=2\n:z=HAND\n\
        >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
        +90\n:p=2\n:z=SETASIDE\n@90 CREATOR=80\n@90 DISPLAYED_CREATOR=80\n@90 z=HAND\n\
        +91\n:p=2\n:z=SETASIDE\n@91 CREATOR=80\n@91 DISPLAYED_CREATOR=80\n@91 z=HAND\n.\n.",
    );
    assert!(
        t.card_related_context("TRL_349", Some(&scenario::ctx(MatchSide::Opp, Some(90))))
            .dynamic
            .is_some(),
        "{:?}",
        t.cs.opp_hand.get(&90)
    );
    feed(
        &mut p,
        &mut t,
        "@91 DISPLAYED_CREATOR=81\n~91 CS2_004\n:p=2\n:z=HAND\n@91 z=GRAVEYARD\n\
        ~90 CS2_004\n:p=2\n:z=HAND\n@90 z=GRAVEYARD",
    );
    let detail =
        |t: &Tracker| t.opponent_row_details("TRL_349", Some(&scenario::ctx(MatchSide::Opp, None)));
    let result = detail(&t);
    assert_eq!(
        result
            .played_reveals
            .iter()
            .map(|card| card.card_id.as_str())
            .collect::<Vec<_>>(),
        ["CS2_004"]
    );
    feed(&mut p, &mut t, "@79 z=GRAVEYARD\n>PLAY 81 0\n@81 z=PLAY\n.");
    let result = detail(&t);
    assert!(result.played_reveals.is_empty());
    assert_eq!(
        result
            .earlier_play_reveals
            .iter()
            .map(|card| card.card_id.as_str())
            .collect::<Vec<_>>(),
        ["CS2_004"]
    );
}

#[test]
fn primus_hand_candidates_follow_the_ability_that_created_each_slot() {
    let mut db = cards();
    db.push(card("TTN_737", 98_285, "兵主", "MINION", 8));
    for (i, (id, blood, frost, unholy)) in [
        ("RUNE_BLOOD", 2, 0, 0),
        ("RUNE_FROST", 0, 1, 0),
        ("RUNE_UNHOLY", 0, 0, 2),
        ("RUNE_MIXED", 1, 0, 1),
    ]
    .into_iter()
    .enumerate()
    {
        let mut face = card(id, 171_030 + i as i64, id, "SPELL", 2);
        face.card_class = Some("DEATHKNIGHT".into());
        face.rune_cost = Some(hm_core::cards_db::RuneCost {
            blood,
            frost,
            unholy,
        });
        db.push(face);
    }
    let (mut tracker, mut parser) = start_with_cards(rules(), db);
    tracker.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    let feed = |parser: &mut PowerLogParser, tracker: &mut Tracker, input: &str| {
        scenario::power(parser, tracker, input, usize::MAX);
    };
    let candidates = |tracker: &Tracker, entity| {
        let detail = tracker.card_related_context(
            "TTN_737",
            Some(&scenario::ctx(MatchSide::Opp, Some(entity))),
        );
        assert!(detail.suppress_creator_relations);
        assert_eq!(detail.entity_pool_confirmed, detail.dynamic.is_some());
        detail.dynamic.map(|pool| {
            assert!(pool.branches.is_none());
            let mut ids: Vec<_> = pool.cards.into_iter().map(|card| card.card_id).collect();
            ids.sort_unstable();
            ids
        })
    };
    feed(
        &mut parser,
        &mut tracker,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
         +80 TTN_737\n:t=M\n:p=2\n:z=PLAY\n+81 TTN_737\n:t=M\n:p=2\n:z=PLAY\n\
         >PLAY 80 0\n@80 ACTIVATABLE_MINION_ABILITY_USED_1=1\n>TRIGGER 80 0\n\
         +90\n:p=2\n:z=HAND\n:CREATOR=80\n.\n.\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(
        candidates(&tracker, 90).unwrap(),
        ["RUNE_BLOOD", "RUNE_MIXED"]
    );
    feed(
        &mut parser,
        &mut tracker,
        ">PLAY 80 0\n@80 3141=1\n>TRIGGER 80 0\n\
         +91\n:p=2\n:z=SETASIDE\n@91 z=HAND\n@91 385=80\n.\n.\n\
         >PLAY 81 0\n@81 TITAN_ABILITY_USED_3=1\n>TRIGGER 81 0\n\
         +92\n:p=2\n:z=HAND\n:CREATOR=81\n.\n.\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(
        candidates(&tracker, 90).unwrap(),
        ["RUNE_BLOOD", "RUNE_MIXED"]
    );
    assert_eq!(candidates(&tracker, 91).unwrap(), ["RUNE_FROST"]);
    assert_eq!(
        candidates(&tracker, 92).unwrap(),
        ["RUNE_MIXED", "RUNE_UNHOLY"]
    );
    feed(
        &mut parser,
        &mut tracker,
        "@91 DISPLAYED_CREATOR=81\n\
         >TRIGGER 80 0\n+93\n:p=2\n:z=HAND\n:CREATOR=80\n.\n\
         >PLAY 81 0\n@81 3140=1\n@81 3141=1\n>TRIGGER 81 0\n\
         +94\n:p=2\n:z=HAND\n:CREATOR=81\n.\n.\n@1 STEP=MAIN_ACTION",
    );
    assert!(candidates(&tracker, 91).is_none());
    assert!(candidates(&tracker, 93).is_none());
    assert!(candidates(&tracker, 94).is_none());
}

#[test]
fn cheese_tracks_summon_cost_separately_from_the_held_spell_cost() {
    let mut db = cards();
    db.extend([
        card("VAC_955", 108346, "戈贡佐姆", "MINION", 3),
        card("VAC_955t", 109395, "美味奶酪", "SPELL", 2),
    ]);
    let (mut t, mut p) = start_with_cards(rules(), db);
    let feed =
        |p: &mut PowerLogParser, t: &mut Tracker, s: &str| scenario::power(p, t, s, usize::MAX);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(260_747),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_STANDARD".into()),
        scenario_id: None,
    });
    let cheese = |t: &Tracker| {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == 90)
            .unwrap()
    };
    // Public battlecry evidence survives HIDE_ENTITY even when the later
    // trigger omits both the source face and the explicit FX source.
    feed(
        &mut p,
        &mut t,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
        +80 VAC_955\n:p=2\n:t=M\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
        +90\n:z=HAND\n:p=2\n:ZONE_POSITION=9\n\
        @90 DISPLAYED_CREATOR=80\nSHOW_ENTITY - Updating Entity=90 CardID=VAC_955t\n\
        :p=2\n:t=S\n:COST=2\n:TAG_SCRIPT_DATA_NUM_1=1\n:z=HAND\n:ZONE_POSITION=9\n\
        :CREATOR=80\n:DISPLAYED_CREATOR=80\n:REVEALED=1\n\
        HIDE_ENTITY - Entity=90 tag=ZONE value=HAND\n@90 REVEALED=0\n.\n.",
    );
    assert_eq!(cheese(&t).cheese_summon_cost, Some(1));
    let upgrade = ">TRIGGER 90 0\nSUB_SPELL_START - SpellPrefabGUID=VACFX_Gorgonzormu_Hand_Buff_Super:abc Source=0 TargetCount=1\nTargets[0] = [entityName=Card id=90 zone=HAND zonePos=1 cardId= player=2]\nSUB_SPELL_END\n.";
    feed(&mut p, &mut t, &upgrade.replace("id=90", "id=91"));
    feed(&mut p, &mut t, &upgrade.replace("Source=0", "Source=91"));
    assert_eq!(cheese(&t).cheese_summon_cost, Some(1));
    feed(&mut p, &mut t, &format!("{upgrade}\n{upgrade}"));
    assert_eq!(cheese(&t).cheese_summon_cost, Some(2));
    feed(&mut p, &mut t, "@90 TAG_SCRIPT_DATA_NUM_1=7");
    assert_eq!(cheese(&t).cheese_summon_cost, Some(7));
    assert_eq!(cheese(&t).cost, Some(2));
    feed(
        &mut p,
        &mut t,
        "!90 VAC_955\n:t=M\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(cheese(&t).cheese_summon_cost, None);
}

#[test]
fn scion_replayed_from_hand_keeps_runes_and_reveals_with_each_pick() {
    let mut db = cards();
    let mut source = card("BE_298", 171000, "洞见之子", "MINION", 3);
    source.card_class = Some("DEATHKNIGHT".into());
    db.push(source);
    for (i, (id, frost, unholy)) in [("FROST", 1, 0), ("UNHOLY", 0, 1), ("DUAL", 1, 1)]
        .into_iter()
        .enumerate()
    {
        let mut c = card(id, 171001 + i as i64, id, "SPELL", 2);
        c.card_class = Some("DEATHKNIGHT".into());
        c.rune_cost = Some(hm_core::cards_db::RuneCost {
            blood: 0,
            frost,
            unholy,
        });
        db.push(c);
    }
    let (mut t, mut p) = start_with_cards(rules(), db);
    let feed =
        |p: &mut PowerLogParser, t: &mut Tracker, s: &str| scenario::power(p, t, s, usize::MAX);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        build_number: Some(260_747),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_STANDARD".into()),
        scenario_id: None,
    });
    let keyword = |rune: &str| {
        format!(
            "SUB_SPELL_START - SpellPrefabGUID={rune}:abc Source=80 TargetCount=1\n\
         Targets[0] = [entityName=洞见之子 id=80 zone=PLAY zonePos=1 cardId=BE_298 player=2]\nSUB_SPELL_END"
        )
    };
    let frost = keyword("ReuseFX_Frost_BuffImpact_Small_Super");
    let unholy = keyword("ReuseFX_Necrotic_DeathKnight_BuffImpact_Small_Super");
    let detail =
        |t: &Tracker| t.card_related_context("BE_298", Some(&scenario::ctx(MatchSide::Opp, None)));
    let ids = |t: &Tracker| {
        detail(t)
            .dynamic
            .unwrap()
            .cards
            .into_iter()
            .map(|c| c.card_id)
            .collect::<Vec<_>>()
    };
    feed(
        &mut p,
        &mut t,
        &format!(
            "+80 BE_298\n:t=M\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
        +90\n:p=2\n:z=HAND\n:CREATOR=80\n@90 DISPLAYED_CREATOR=80\n{frost}\n.\n."
        ),
    );
    assert_eq!(ids(&t), ["FROST"]);
    assert_eq!(hand_card(&t, 90).scion_runes, Some(2));
    feed(
        &mut p,
        &mut t,
        &format!(
            "@80 z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
        +91\n:p=2\n:z=HAND\n:CREATOR=80\n@91 DISPLAYED_CREATOR=80\n{frost}\n{unholy}\n.\n."
        ),
    );
    assert_eq!(ids(&t), ["DUAL"]);
    assert_eq!(hand_card(&t, 90).scion_runes, Some(2));
    assert_eq!(hand_card(&t, 91).scion_runes, Some(6));
    feed(
        &mut p,
        &mut t,
        "~90 FROST\n:p=2\n:z=HAND\n~91 DUAL\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    let shown = detail(&t);
    let groups = shown.dynamic.unwrap().branches.unwrap();
    assert_eq!(
        groups
            .iter()
            .map(|g| (g.label.as_str(), g.cards[0].card_id.as_str()))
            .collect::<Vec<_>>(),
        [("latestRunes:6", "DUAL"), ("earlierRunes:2", "FROST")]
    );
    assert_eq!(
        shown
            .played_reveals
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["DUAL"]
    );
    assert_eq!(
        shown
            .earlier_play_reveals
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["FROST"]
    );
    feed(
        &mut p,
        &mut t,
        "+81 BE_298\n:t=M\n:p=2\n:z=PLAY\n@91 DISPLAYED_CREATOR=81",
    );
    assert!(detail(&t).played_reveals.is_empty());
    assert_eq!(detail(&t).earlier_play_reveals.len(), 1);
}

#[test]
fn madness_keeps_the_generating_hero_class_after_a_hero_change_and_replay() {
    let mut db = cards();
    db.iter_mut()
        .find(|card| card.id == "HERO_09")
        .unwrap()
        .card_class = Some("PRIEST".into());
    db.extend([
        card("BE_870", 170011, "癫狂元素", "MINION", 3),
        card("CS2_024", 170012, "寒冰箭", "SPELL", 2),
        card("CATA_561", 170013, "能量仪式", "SPELL", 2),
    ]);
    let (mut t, mut p) = start_with_cards(rules(), db);
    scenario::power(
        &mut p,
        &mut t,
        "+80 BE_870\n:t=M\n:p=2\n:z=HAND\n:ATK=2\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +90\n:p=2\n:z=HAND\n:CREATOR=80\n.\n.\n@90 DISPLAYED_CREATOR=80",
        usize::MAX,
    );
    let pool = |t: &Tracker| {
        t.card_related_context("BE_870", Some(&scenario::ctx(MatchSide::Opp, None)))
            .dynamic
            .expect("opponent played row")
    };
    let herald =
        |cards: &[hm_contract::types::CardLiteVM]| cards.iter().any(|c| c.card_id == "CATA_561");
    let priest = pool(&t);
    assert!(priest.cards.iter().any(|c| c.card_id == "CS2_024"));
    assert!(!herald(&priest.cards));
    t.on_power(&hm_core::events::PowerEvent::CurrentHero {
        keep_prior_class: false,
        player_id: 2,
        hero_card_id: "HERO_02".into(),
        card_class: Some("SHAMAN".into()),
    });
    assert_eq!(
        pool(&t).cards,
        priest.cards,
        "played row after the hero change"
    );
    let original_slot = hand_card(&t, 90)
        .possible_cards
        .expect("generated hand card");
    assert!(original_slot.iter().any(|c| c.card_id == "CS2_024"));
    assert!(!original_slot.iter().any(|c| c.card_id == "CATA_561"));
    scenario::power(
        &mut p,
        &mut t,
        "@80 z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +91\n:p=2\n:z=HAND\n:CREATOR=80\n.\n.\n@91 DISPLAYED_CREATOR=80",
        usize::MAX,
    );
    let replay = pool(&t);
    assert!(herald(&replay.cards));
    let branches = replay.branches.unwrap();
    assert!(branches
        .iter()
        .any(|b| b.label == "latestAttack:2" && herald(&b.cards)));
    assert!(branches
        .iter()
        .any(|b| b.label == "earlierAttack:2" && b.cards == priest.cards));
    assert_eq!(
        hand_card(&t, 90).possible_cards.as_ref(),
        Some(&original_slot)
    );
    assert!(hand_card(&t, 91)
        .possible_cards
        .unwrap()
        .iter()
        .any(|c| c.card_id == "CATA_561"));
}

#[test]
fn generated_spell_keeps_the_active_starcraft_hero_at_the_time_of_its_battlecry() {
    use hm_core::deckstring::{encode_deckstring, DeckDefinition};
    let mut db = cards();
    for (n, (id, kind)) in [
        ("BE_870", "MINION"),
        ("SC_015", "SPELL"),
        ("SC_410", "SPELL"),
        ("SC_760", "SPELL"),
        ("SC_004", "HERO"),
        ("SC_400", "HERO"),
        ("SC_754", "HERO"),
        ("WW_0700", "HERO"),
    ]
    .into_iter()
    .enumerate()
    {
        db.push(card(id, 175_000 + n as i64, id, kind, 3));
    }
    let (mut tracker, mut parser) = start_with_cards(rules(), db);
    let deck = DeckDefinition {
        format: 2,
        heroes: vec![813],
        cards: vec![(175_000, 2)],
        sideboards: vec![],
    };
    tracker
        .import_opponent_deck(&encode_deckstring(&deck).unwrap())
        .unwrap();
    fn faction_spells<'a>(ids: impl Iterator<Item = &'a str>) -> Vec<String> {
        ids.filter(|id| id.starts_with("SC_"))
            .map(str::to_owned)
            .collect()
    }
    let mut slots = Vec::new();
    for (turn, (hero, spell)) in [
        ("HERO_09", None),
        ("SC_004", Some("SC_015")),
        ("SC_400", Some("SC_410")),
        ("SC_754", Some("SC_760")),
        ("WW_0700", None),
    ]
    .into_iter()
    .enumerate()
    {
        let face = 100 + turn * 3;
        let source = face + 1;
        let slot = (source + 1) as i64;
        if turn > 0 {
            scenario::power(
                &mut parser,
                &mut tracker,
                &format!("+{face} {hero}\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY={face}"),
                usize::MAX,
            );
        }
        scenario::power(
            &mut parser,
            &mut tracker,
            &format!(
                "+{source} BE_870\n:t=M\n:p=2\n:z=HAND\n:ATK=3\n>PLAY {source} 0\n@{source} z=PLAY\n>POWER {source} 0\n\
             +{slot}\n:p=2\n:z=HAND\n:CREATOR={source}\n.\n.\n@{slot} DISPLAYED_CREATOR={source}"
            ),
            usize::MAX,
        );
        let expected: Vec<_> = spell.into_iter().map(str::to_owned).collect();
        let row =
            tracker.card_related_context("BE_870", Some(&scenario::ctx(MatchSide::Opp, None)));
        let pool = row.dynamic.unwrap();
        assert_eq!(
            faction_spells(pool.cards.iter().map(|c| c.card_id.as_str())),
            expected,
            "{hero} played row"
        );
        slots.push((slot, expected));
        for (prior, expected) in &slots {
            let cards = hand_card(&tracker, *prior).possible_cards.unwrap();
            assert_eq!(
                &faction_spells(cards.iter().map(|c| c.card_id.as_str())),
                expected,
                "{hero} hand entity {prior}"
            );
        }
    }
}

#[test]
fn murozond_infers_only_unrevealed_members_of_the_same_battlecry() {
    let mut db = cards();
    for (i, (id, kind)) in [
        ("TOT_332", "MINION"),
        ("TIME_211", "MINION"),
        ("TIME_211t1", "LOCATION"),
        ("TIME_211t2", "LOCATION"),
        ("TIME_211b", "SPELL"),
        ("TIME_020", "MINION"),
        ("TIME_875t1", "WEAPON"),
        ("TIME_609", "MINION"),
    ]
    .into_iter()
    .enumerate()
    {
        db.push(card(id, 170000 + i as i64, id, kind, 2));
    }
    let (mut t, mut p) = start_with_cards(rules(), db);
    scenario::power(
        &mut p,
        &mut t,
        "+80 TOT_332\n:t=M\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +90\n:p=2\n:z=HAND\n:CREATOR=80\n+91\n:p=2\n:z=HAND\n:CREATOR=80\n\
         +92\n:p=2\n:z=HAND\n:CREATOR=80\n.\n>POWER 80 0\n\
         +93\n:p=2\n:z=HAND\n:CREATOR=80\n.\n\
         >POWER 80 0\n+94 TIME_211t1\n:t=LOCATION\n:p=2\n:z=HAND\n:CREATOR=80\n\
         +95\n:p=2\n:z=HAND\n:CREATOR=80\n.\n\
         >POWER 80 0\n+96 TIME_211t1\n:t=LOCATION\n:p=2\n:z=HAND\n:CREATOR=80\n\
         +97\n:p=2\n:z=HAND\n:CREATOR=80\n+98\n:p=2\n:z=HAND\n:CREATOR=80\n\
         +99\n:p=2\n:z=HAND\n:CREATOR=80\n.\n.\n@90 DISPLAYED_CREATOR=80",
        usize::MAX,
    );
    let _ = hand_card(&t, 90);
    let result = t.card_related_context("TOT_332", Some(&scenario::ctx(MatchSide::Opp, Some(90))));
    assert!(result.entity_pool_confirmed);
    let ids: Vec<_> = result
        .dynamic
        .unwrap()
        .cards
        .into_iter()
        .map(|c| c.card_id)
        .collect();
    assert_eq!(ids, ["TIME_211", "TIME_211t1", "TIME_211t2", "TIME_609"]);
    scenario::power(
        &mut p,
        &mut t,
        "~90 TIME_211\n:p=2\n:z=HAND\n>PLAY 90 0\n@90 z=PLAY\n.",
        usize::MAX,
    );
    let candidates = |t: &Tracker, entity| {
        t.card_related_context(
            "TOT_332",
            Some(&scenario::ctx(MatchSide::Opp, Some(entity))),
        )
        .dynamic
        .unwrap()
        .cards
        .into_iter()
        .map(|c| c.card_id)
        .collect::<Vec<_>>()
    };
    assert_eq!(candidates(&t, 91), ["TIME_211t1", "TIME_211t2"]);
    assert_eq!(candidates(&t, 92), ["TIME_211t1", "TIME_211t2"]);
    assert_eq!(candidates(&t, 93), ids, "separate POWER in the same PLAY");
    scenario::power(
        &mut p,
        &mut t,
        "~91 TIME_211t2\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let view = t.opp_vm();
    let last = view.hand.iter().find(|c| c.entity_id == 92).unwrap();
    assert_eq!(last.card_id.as_deref(), Some("TIME_211t1"));
    assert_eq!(candidates(&t, 93), ids);
    assert_eq!(
        candidates(&t, 97),
        ids,
        "too many siblings for the revealed group"
    );
    scenario::power(&mut p, &mut t, "@99 z=DECK", usize::MAX);
    assert_eq!(
        candidates(&t, 97),
        ids,
        "moving a hidden extra member cannot validate the group"
    );
    assert_eq!(
        candidates(&t, 95),
        ["TIME_211", "TIME_211t2"],
        "a location already public at birth"
    );
    scenario::power(
        &mut p,
        &mut t,
        "+81 TOT_332\n:t=M\n:p=2\n:z=PLAY\n@91 DISPLAYED_CREATOR=81",
        usize::MAX,
    );
    assert_eq!(
        candidates(&t, 92),
        ["TIME_211t1", "TIME_211t2"],
        "conflicting creator retracts the deduction"
    );
}

fn pool_ids(t: &Tracker, query: &str) -> Option<Vec<String>> {
    pool_cards(t, query).map(|cards| cards.into_iter().map(|c| c.card_id).collect())
}

/// ① 永燃火凤的附魔「永燃」当创建者：胶囊按父卡显示（卡号 / 卡名都是永燃火凤），候选 = 卡面确定的另一张永燃火凤。
#[test]
fn enchantment_creator_shows_its_parent_and_the_fixed_identity_pool() {
    let (mut t, mut p) = start();
    opp_creates(&mut p, &mut t, 86, "FIR_919e", "ENCHANTMENT", 90);
    let c = hand_card(&t, 90);
    assert_eq!(c.card_id, None, "身份仍隐藏");
    assert_eq!(c.origin, OppHandOrigin::Created);
    assert_eq!(c.creator_card_id.as_deref(), Some("FIR_919"), "附魔 → 父卡");
    assert_eq!(c.creator_name.as_deref(), Some("永燃火凤"));
    assert_eq!(candidate_ids(&c), Some(vec!["FIR_919".to_owned()]));
}

/// ② 莫卓克的附魔「灭世」当创建者：显示莫卓克；它在不可信创建者名单里，来源账本不把这张牌当本局生成——
/// 打出后「本局打出的非起始随从」（`TTN_481`）查不出确定结果；对照：普通随从当创建者的生成牌照常进历史。
#[test]
fn tutor_enchantment_displays_the_parent_but_is_not_a_live_creation() {
    let (mut t, mut p) = start();
    opp_creates(&mut p, &mut t, 85, "CATA_570e", "ENCHANTMENT", 91);
    let c = hand_card(&t, 91);
    assert_eq!(c.creator_card_id.as_deref(), Some("CATA_570"));
    assert_eq!(c.creator_name.as_deref(), Some("莫卓克"));
    assert_eq!(
        candidate_ids(&c),
        None,
        "原始创建者命中不可信名单，隐藏来源上下文不给候选池"
    );
    opp_plays_minion(&mut p, &mut t, 91, "M_GEN");
    assert_eq!(
        pool_ids(&t, "^TTN_481"),
        None,
        "CREATOR 是找牌类附魔：账本按原始 CREATOR 判为不可信，这次打出的来源未知"
    );

    let (mut t, mut p) = start();
    opp_creates(&mut p, &mut t, 87, "PLAIN_SRC", "M", 92);
    assert_eq!(
        hand_card(&t, 92).creator_card_id.as_deref(),
        Some("PLAIN_SRC"),
        "没登记父卡的创建者照原 id"
    );
    opp_plays_minion(&mut p, &mut t, 92, "M_GEN");
    assert_eq!(
        pool_ids(&t, "^TTN_481"),
        Some(vec!["M_GEN".to_owned()]),
        "对照：可信创建者的生成牌是本局打出的非起始随从"
    );
}

/// ③ 黑暗之赐 `EDR_102t` 不映射父卡（`EDR_102` 只是前缀巧合）：名字仍是黑暗之赐，没有确定牌池。
#[test]
fn dark_gift_keeps_its_own_identity_without_a_pool() {
    let (mut t, mut p) = start();
    opp_creates(&mut p, &mut t, 88, "EDR_102t", "S", 93);
    let c = hand_card(&t, 93);
    assert_eq!(c.creator_card_id.as_deref(), Some("EDR_102t"));
    assert_eq!(c.creator_name.as_deref(), Some("黑暗之赐"));
    assert_eq!(candidate_ids(&c), None);
}

/// ④ 时空艇长给的牌：候选 = 幸运币；悬停对手已打出的时空艇长本体，生成池也是幸运币。
#[test]
fn time_skipper_gift_is_the_coin() {
    let (mut t, mut p) = start();
    opp_creates(&mut p, &mut t, 89, "TIME_054", "M", 94);
    let c = hand_card(&t, 94);
    assert_eq!(c.creator_card_id.as_deref(), Some("TIME_054"));
    assert_eq!(c.creator_name.as_deref(), Some("时空艇长"));
    assert_eq!(candidate_ids(&c), Some(vec!["GAME_005".to_owned()]));
    assert_eq!(
        pool_ids(&t, "^TIME_054"),
        Some(vec!["GAME_005".to_owned()]),
        "创建者本体的卡图弹层按 ids 池给幸运币"
    );
}

#[test]
fn a_public_coin_tag_updates_only_its_slot_in_a_crowded_hand() {
    use hm_core::events::PowerEvent;
    use hm_core::overlay_vm::{overlay_vm, ClientTable, OverlayFlags, OverlayInput};

    let (mut t, mut p) = start();
    for entity in 90..98 {
        scenario::power(
            &mut p,
            &mut t,
            &format!("+{entity}\n:p=2\n:z=HAND"),
            usize::MAX,
        );
    }
    let tag = |value| PowerEvent::EntityTag {
        entity_id: 94,
        controller: 2,
        card_id: "GAME_005".into(),
        tag: "COIN_CARD".into(),
        value,
        card_type: Some("SPELL".into()),
        zone: Some("HAND".into()),
        pending_one_mana_cancelled: false,
        pending_two_mana_cancelled: false,
        cached_cost: false,
        whispers_cost_blocks: Vec::new(),
    };
    assert_eq!(hand_card(&t, 94).card_id, None);
    t.on_power(&tag(1));
    let opp = t.opp_vm();
    let index = opp.hand.iter().position(|c| c.entity_id == 94).unwrap();
    assert_eq!(opp.hand[index].card_id.as_deref(), Some("GAME_005"));
    assert_eq!(
        opp.hand
            .iter()
            .filter(|card| card.coin == Some(true))
            .count(),
        1
    );
    let overlay = overlay_vm(&OverlayInput {
        game: &t.game_vm(),
        hs: &Default::default(),
        deck: None,
        opp: &opp,
        has_bg: false,
        arena_draft_ui: false,
        client_table: ClientTable::Ready,
        trackers_in_background: false,
        flags: OverlayFlags {
            overlay_enabled: true,
            show_opp_hand_markers: true,
            ..Default::default()
        },
    });
    let markers = overlay.hand_markers.unwrap();
    assert!(markers.compact);
    assert_eq!(markers.chips[index].name.as_deref(), Some("幸运币"));
    t.on_power(&tag(0));
    let slot = hand_card(&t, 94);
    assert_eq!((slot.card_id, slot.coin), (None, None));
}

/// ⑤ 召唤物的创建者同样走父卡回退：奔逃的恐惧卫士当创建者显示成布洛克斯加。
#[test]
fn summoned_minions_show_the_display_parent_of_their_creator() {
    let (mut t, mut p) = start();
    scenario::power(
        &mut p,
        &mut t,
        "+80 TIME_020t5t\n:t=M\n:p=2\n:z=PLAY\n>TRIGGER 80 0\n+95 M_GEN\n:t=M\n:p=2\n:z=PLAY\n:CREATOR=80\n.",
        usize::MAX,
    );
    let summoned = t.opp_vm().summoned;
    let s = summoned
        .iter()
        .find(|s| s.card_id == "M_GEN")
        .unwrap_or_else(|| panic!("召唤区应有 M_GEN：{summoned:?}"));
    assert_eq!(s.creator_card_id.as_deref(), Some("TIME_020"));
    assert_eq!(s.creator_name.as_deref(), Some("布洛克斯加"));
}

/// ⑥ 没登记父卡、也没有确定牌池的创建者，以及卡库查不到的创建者：字段与此前一致（原 id、卡库有名才有名、无候选）。
#[test]
fn creators_without_a_parent_or_a_pool_are_unchanged() {
    let (mut t, mut p) = start();
    opp_creates(&mut p, &mut t, 87, "PLAIN_SRC", "M", 96);
    let plain = hand_card(&t, 96);
    assert_eq!(plain.creator_card_id.as_deref(), Some("PLAIN_SRC"));
    assert_eq!(plain.creator_name.as_deref(), Some("普通生成者"));
    assert_eq!(candidate_ids(&plain), None);

    opp_creates(&mut p, &mut t, 83, "NOT_IN_DB", "M", 97);
    let unknown = hand_card(&t, 97);
    assert_eq!(unknown.creator_card_id.as_deref(), Some("NOT_IN_DB"));
    assert_eq!(unknown.creator_name, None, "卡库查不到就没有名字，不猜");
    assert_eq!(candidate_ids(&unknown), None);
}

#[test]
fn hidden_tutor_context_suppresses_only_the_exact_displayed_creator() {
    for (raw, displayed) in [
        ("CATA_570e", "CATA_570"),
        ("CATA_591e", "CATA_591"),
        ("TLC_515e", "TLC_515"),
    ] {
        let (mut t, mut p) = start();
        opp_creates(&mut p, &mut t, 80, raw, "ENCHANTMENT", 90);
        let c = hand_card(&t, 90);
        assert_eq!(c.creator_card_id.as_deref(), Some(displayed));
        assert!(c.possible_cards.is_none());
        let q = scenario::ctx(MatchSide::Opp, Some(90));
        let resolved = t.card_related_context(displayed, Some(&q));
        assert!(resolved.suppress_creator_relations, "{raw}");
        assert_eq!(resolved.query_side, Some(MatchSide::Opp));
        assert_eq!(
            resolved.effect_id.as_deref(),
            Some(displayed),
            "No sentinel effect ID"
        );
        assert!(
            !t.card_related_context(raw, Some(&q))
                .suppress_creator_relations,
            "Exact displayed ID required"
        );
        assert!(
            !t.card_related_context("FIR_919", Some(&q))
                .suppress_creator_relations
        );
        assert!(
            !t.card_related_context(displayed, None)
                .suppress_creator_relations
        );
        for q in [
            scenario::ctx(MatchSide::Me, Some(90)),
            scenario::ctx(MatchSide::Opp, None),
            scenario::ctx(MatchSide::Opp, Some(999)),
            scenario::ctx(MatchSide::Opp, Some(0)),
        ] {
            assert!(
                !t.card_related_context(displayed, Some(&q))
                    .suppress_creator_relations
            );
        }
        let mut stale = q.clone();
        stale.match_started_at -= 1;
        assert!(
            !t.card_related_context(displayed, Some(&stale))
                .suppress_creator_relations
        );
        scenario::power(
            &mut p,
            &mut t,
            "~90 M_GEN\n:p=2\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION",
            usize::MAX,
        );
        let revealed = t
            .opp_vm()
            .hand
            .into_iter()
            .find(|card| card.entity_id == 90)
            .expect("revealed hand entity");
        assert_eq!(
            revealed.card_id.as_deref(),
            Some("M_GEN"),
            "SHOW definition reached tracker"
        );
        assert_eq!(revealed.name.as_deref(), Some("生成的随从"));
        assert!(
            !t.card_related_context(displayed, Some(&q))
                .suppress_creator_relations,
            "Revealed hand entity is no longer a hidden creator context"
        );
        opp_plays_minion(&mut p, &mut t, 90, "M_GEN");
        assert!(
            !t.card_related_context(displayed, Some(&q))
                .suppress_creator_relations,
            "Removed hand entity cannot bind the old context"
        );
    }
}

#[test]
fn creator_display_exclusions_do_not_change_origin_evidence() {
    for raw in [
        "WW_337e", "OG_073", "UNG_060", "GIL_691", "WW_383e", "TLC_247",
    ] {
        let rs = rules();
        assert!(rs.deck_model().creator_pool_excluded(raw));
        assert!(
            !rs.deck_model().is_unreliable_creator(raw),
            "{raw}: independent display policy"
        );
        let (mut t, mut p) = start();
        opp_creates(&mut p, &mut t, 80, raw, "ENCHANTMENT", 90);
        let c = hand_card(&t, 90);
        assert!(c.possible_cards.is_none());
        let displayed = c.creator_card_id.as_deref().expect("creator identity");
        assert!(
            t.card_related_context(displayed, Some(&scenario::ctx(MatchSide::Opp, Some(90))))
                .suppress_creator_relations
        );
        opp_plays_minion(&mut p, &mut t, 90, "M_GEN");
        assert_eq!(
            pool_ids(&t, "^TTN_481"),
            Some(vec!["M_GEN".to_owned()]),
            "Display suppression must not erase trusted creation provenance: {raw}"
        );
    }
}

#[test]
fn source_rule_lookup_preserves_reviewed_target_versions() {
    let rs = rules();
    for (source, expected) in [
        ("EX1_137", "EX1_137"),
        ("VAN_EX1_137", "VAN_EX1_137"),
        ("EX1_559", "CORE_CS2_029"),
        ("CORE_EX1_559", "CORE_CS2_029"),
        ("VAN_EX1_559", "VAN_CS2_029"),
    ] {
        let rule = rs
            .gen_pool_of(source)
            .expect("Reviewed exact source or fallback rule");
        assert_eq!(
            rule.ids.as_deref(),
            Some([expected.to_owned()].as_slice()),
            "{source}"
        );
        assert_eq!(rule.exclude_self, Some(false));
    }
    for id in ["CORE_DS1_184", "TIME_701", "TLC_451", "EDR_856", "JAIL_734"] {
        assert!(
            rs.gen_pool_of(id).is_some(),
            "Existing normal body pool: {id}"
        );
        assert!(!rs.deck_model().is_unreliable_creator(id));
        let (t, _) = start();
        assert!(
            !t.card_related_context(id, Some(&scenario::ctx(MatchSide::Opp, None)))
                .suppress_creator_relations
        );
    }
    assert!(
        rs.gen_pool_of("TIME_861").is_some(),
        "Existing past pool is preserved"
    );
    for id in ["EDR_253", "TSC_654", "TSC_908"] {
        assert!(
            !rs.deck_model().is_unreliable_creator(id),
            "Withdrawn or commented entry: {id}"
        );
    }
}

fn read_rule_texts() -> indexmap::IndexMap<String, String> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
    let mut texts = indexmap::IndexMap::new();
    for entry in std::fs::read_dir(dir).expect("rule directory") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|s| s.to_str()) == Some("json") {
            texts.insert(
                path.file_name()
                    .expect("rule file name")
                    .to_string_lossy()
                    .into_owned(),
                std::fs::read_to_string(path).expect("read rule file"),
            );
        }
    }
    texts
}

#[test]
fn mapped_parent_denial_does_not_rewrite_the_origin_ledger() {
    let mut texts = read_rule_texts();
    let mut model: serde_json::Value = serde_json::from_str(&texts["deckModel.json"]).unwrap();
    model["creatorDisplayParents"]["SYNTH_CHILD"] = serde_json::json!("CS2_053");
    texts.insert("deckModel.json".to_owned(), model.to_string());
    let (mut t, mut p) = start_with_rules(RuleSet::from_texts(&texts));
    opp_creates(&mut p, &mut t, 80, "SYNTH_CHILD", "ENCHANTMENT", 90);
    let c = hand_card(&t, 90);
    assert_eq!(c.creator_card_id.as_deref(), Some("CS2_053"));
    assert!(c.possible_cards.is_none());
    assert!(
        t.card_related_context("CS2_053", Some(&scenario::ctx(MatchSide::Opp, Some(90))))
            .suppress_creator_relations
    );
    opp_plays_minion(&mut p, &mut t, 90, "M_GEN");
    assert_eq!(
        pool_ids(&t, "^TTN_481"),
        Some(vec!["M_GEN".to_owned()]),
        "Raw creator is trusted even when the display parent is not"
    );
}

#[test]
fn stale_creator_context_is_rejected_during_catchup_and_after_new_game() {
    let (mut t, mut p) = start();
    opp_creates(&mut p, &mut t, 80, "CATA_570e", "ENCHANTMENT", 90);
    let q = scenario::ctx(MatchSide::Opp, Some(90));
    assert!(
        t.card_related_context("CATA_570", Some(&q))
            .suppress_creator_relations
    );
    t.feed_power_events(&[], true, false);
    assert!(
        !t.card_related_context("CATA_570", Some(&q))
            .suppress_creator_relations
    );
    t.finish_power_catchup();
    let mut new_parser = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut new_parser), false, true);
    assert!(
        !t.card_related_context("CATA_570", Some(&q))
            .suppress_creator_relations
    );
}

#[test]
fn reconnect_snapshot_replaces_the_hidden_creator_binding() {
    let (mut t, mut p) = start();
    opp_creates(&mut p, &mut t, 80, "CATA_570e", "ENCHANTMENT", 90);
    let q = scenario::ctx(MatchSide::Opp, Some(90));
    assert!(
        t.card_related_context("CATA_570", Some(&q))
            .suppress_creator_relations
    );
    let mut snapshot = PowerLogParser::new();
    scenario::power(
        &mut snapshot,
        &mut t,
        "CREATE_GAME\nGameEntity EntityID=1\n:STEP=MAIN_ACTION\nPlayer EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\nPlayer EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n+4 HERO_08\n:t=H\n:p=1\n:z=PLAY\n+5 HERO_09\n:t=H\n:p=2\n:z=PLAY\n+80 CATA_570e\n:t=ENCHANTMENT\n:p=2\n:z=PLAY\n+90 M_GEN\n:t=M\n:p=2\n:z=GRAVEYARD\n+91\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    assert!(
        !t.card_related_context("CATA_570", Some(&q))
            .suppress_creator_relations,
        "Snapshot removes the old hand entity"
    );
    let now = t.match_started_at().expect("current game");
    let new_query = hm_contract::types::CardQueryContext {
        side: MatchSide::Opp,
        entity_id: Some(91),
        match_started_at: now,
    };
    assert!(
        !t.card_related_context("CATA_570", Some(&new_query))
            .suppress_creator_relations,
        "No creator on the new hidden entity: do not borrow the old binding"
    );
}

#[test]
fn five_existing_body_deck_pools_keep_their_normal_dynamic_results() {
    use hm_core::deckstring::{encode_deckstring, DeckDefinition};
    let bodies = ["CORE_DS1_184", "TIME_701", "TLC_451", "EDR_856", "JAIL_734"];
    let mut all_cards = cards();
    for (index, id) in bodies.iter().enumerate() {
        all_cards.push(card(id, 9020 + index as i64, id, "SPELL", 2));
    }
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(all_cards)
    };
    let mut t = Tracker::new(Box::new(db))
        .with_rules(Box::new(rules()))
        .with_now(Box::new(|| 36_000_000));
    let code = encode_deckstring(&DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: vec![(9002, 1), (1746, 1)],
        sideboards: Vec::new(),
    })
    .expect("production deck code");
    t.set_active_deck(&code).expect("import deck");
    let mut p = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut p), false, true);
    scenario::power(
        &mut p,
        &mut t,
        "+4 HERO_08\n:t=H\n:p=1\n:z=PLAY\n+5 HERO_09\n:t=H\n:p=2\n:z=PLAY\n@2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n+20 M_GEN\n:t=M\n:p=1\n:z=DECK\n+21 GAME_005\n:t=S\n:p=1\n:z=DECK\n@1 STEP=BEGIN_MULLIGAN\n@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let q = scenario::ctx(MatchSide::Me, None);
    let before: Vec<_> = bodies
        .iter()
        .map(|id| {
            let resolved = t.card_related_context(id, Some(&q));
            assert!(!resolved.suppress_creator_relations);
            let dynamic = resolved.dynamic.expect("existing body deck pool");
            let mut ids: Vec<_> = dynamic.cards.iter().map(|c| c.card_id.as_str()).collect();
            ids.sort_unstable();
            let expected = if *id == "EDR_856" {
                vec!["M_GEN"]
            } else {
                vec!["GAME_005", "M_GEN"]
            };
            assert_eq!(ids, expected, "{id}");
            serde_json::to_value(dynamic).unwrap()
        })
        .collect();
    opp_creates(&mut p, &mut t, 80, "CATA_591e", "ENCHANTMENT", 90);
    assert!(
        t.card_related_context("CATA_591", Some(&scenario::ctx(MatchSide::Opp, Some(90))))
            .suppress_creator_relations
    );
    for (id, expected) in bodies.iter().zip(before) {
        let resolved = t.card_related_context(id, Some(&q));
        assert!(!resolved.suppress_creator_relations);
        assert_eq!(
            serde_json::to_value(resolved.dynamic.expect("unchanged normal body pool")).unwrap(),
            expected,
            "{id}"
        );
    }
}

#[test]
fn mixed_recipient_discover_creators_are_not_blanket_opponent_copies() {
    let rs = rules();
    for id in ["JAIL_861", "REV_000", "REV_002", "REV_006", "NX2_044"] {
        assert!(
            !rs.deck_affect().copies_from_opponent(id),
            "{id}: discovered original and gifted copy share this creator"
        );
    }
}

#[test]
fn quest_reward_uses_the_creator_card_id_at_the_reward_step() {
    let (mut t, mut p) = start();
    scenario::power(
        &mut p,
        &mut t,
        "+80 SW_433\n:t=S\n:p=2\n:z=PLAY\n~80 SW_433t2\n>TRIGGER 80 0\n+90\n:p=2\n:z=HAND\n:CREATOR=80\n.",
        usize::MAX,
    );
    let c = hand_card(&t, 90);
    assert_eq!(
        c.creator_card_id.as_deref(),
        Some("SW_433t2"),
        "No parent mapping to the first-step deck pool"
    );
    assert_eq!(candidate_ids(&c), Some(vec!["SW_433t3".to_owned()]));
}

#[test]
fn highfather_discover_uses_only_the_cost_of_its_own_verified_heal() {
    let mut db = cards();
    db.retain(|c| !matches!(c.id.as_str(), "TTN_481" | "M_GEN" | "TIME_020"));
    db.iter_mut()
        .find(|c| c.id == "HERO_09")
        .expect("opposing priest")
        .card_class = Some("PRIEST".into());
    db.extend([
        CardData {
            card_class: Some("PRIEST".into()),
            ..card("TTN_745", 98_434, "众神之父的恩赐", "SPELL", 3)
        },
        CardData {
            card_class: Some("PRIEST".into()),
            ..card("TTN_481", 98_223, "莱登", "MINION", 6)
        },
        card("ETC_087", 91_078, "音频切分机", "MINION", 2),
        card("WW_434", 101_969, "日斑巨龙", "MINION", 6),
        card("EX1_298", 374, "炎魔之王拉格纳罗斯", "MINION", 8),
        card("BE_036", 128_132, "纯净圣母", "MINION", 10),
    ]);
    let (mut t, mut p) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        build_number: Some(258741),
        scenario_id: None,
    });
    let row =
        |t: &Tracker| t.opponent_row_details("TTN_745", Some(&scenario::ctx(MatchSide::Opp, None)));
    let hand_pool = |t: &Tracker, entity: i64| {
        scenario::pool_cards(t, &format!("^TTN_745#{entity}")).map(|cards| {
            cards
                .into_iter()
                .map(|card| card.card_id)
                .collect::<Vec<_>>()
        })
    };
    scenario::power(
        &mut p,
        &mut t,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@5 HEALTH=30\n@5 DAMAGE=2\n\
        +80 TTN_745\n:t=S\n:p=2\n:z=HAND\n>PLAY 80 5\n@80 z=PLAY\n>POWER 80 5\n\
        META_DATA - Meta=HEALING Data=2 InfoCount=1\nInfo[0] = 5\n@5 DAMAGE=0\n\
        +90\n:p=2\n:CREATOR=80\n:z=SETASIDE\n@90 z=HAND\n.\n@80 z=GRAVEYARD\n.",
        1,
    );
    let first = hand_card(&t, 90);
    assert_eq!(first.creator_card_id.as_deref(), Some("TTN_745"));
    assert_eq!(first.live_creator_pool, Some(true));
    assert_eq!(first.discovered_printed_cost, Some(6));
    assert_eq!(first.generation_cost, None);
    let first_pool = hand_pool(&t, 90).expect("verified six-cost hand pool");
    assert_eq!(first_pool.len(), 2);
    assert!(first_pool.contains(&"TTN_481".to_owned()));
    assert!(first_pool.contains(&"WW_434".to_owned()));
    assert_eq!(
        row(&t).dynamic.expect("verified played pool").cards.len(),
        2
    );

    scenario::power(
        &mut p,
        &mut t,
        "+60 TTN_481\n:t=M\n:p=2\n:HEALTH=8\n:DAMAGE=6\n:z=PLAY\n\
        +81 TTN_745\n:t=S\n:p=2\n:z=HAND\n>PLAY 81 60\n@81 z=PLAY\n>POWER 81 60\n\
        META_DATA - Meta=HEALING Data=6 InfoCount=1\nInfo[0] = 60\n@60 DAMAGE=0\n\
        +91\n:p=2\n:CREATOR=81\n:z=SETASIDE\n@91 z=HAND\n.\n@81 z=GRAVEYARD\n.",
        1,
    );
    assert_eq!(hand_pool(&t, 90), Some(first_pool));
    let second = hand_pool(&t, 91).expect("verified two-cost hand pool");
    assert!(second.contains(&"ETC_087".to_owned()));
    assert!(!second.contains(&"TTN_481".to_owned()));
    scenario::power(
        &mut p,
        &mut t,
        "~91 ETC_087\n:z=HAND\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(row(&t)
        .played_reveals
        .iter()
        .any(|c| c.card_id == "ETC_087"));

    // 修饰效果可能改变尝试治疗量，而实际生效的治疗量仍为 2 点。
    scenario::power(
        &mut p,
        &mut t,
        "+65 EX1_350\n:t=M\n:p=2\n:z=PLAY\n@5 DAMAGE=2\n\
        +82 TTN_745\n:t=S\n:p=2\n:z=HAND\n>PLAY 82 5\n@82 z=PLAY\n>POWER 82 5\n\
        META_DATA - Meta=HEALING Data=2 InfoCount=1\nInfo[0] = 5\n@5 DAMAGE=0\n\
        +92\n:p=2\n:CREATOR=82\n:z=SETASIDE\n@92 z=HAND\n.\n@82 z=GRAVEYARD\n.",
        1,
    );
    assert_ne!(hand_card(&t, 92).live_creator_pool, Some(true));
    assert!(hand_pool(&t, 92).is_none());
    assert!(row(&t).dynamic.is_none());
    scenario::power(
        &mut p,
        &mut t,
        "~92 BE_036\n:z=HAND\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(row(&t).played_reveals.iter().any(|c| c.card_id == "BE_036"));

    scenario::power(&mut p, &mut t, "@65 z=GRAVEYARD", 1);
    for (source, damage, healing, hand, expected) in [
        (83, 0, "", Some(93), Some(8)),
        (84, 8, "META_DATA - Meta=HEALING Data=8 InfoCount=1\nInfo[0] = 5\n@5 DAMAGE=0\n", None, None),
        (85, 2, "META_DATA - Meta=HEALING Data=2 InfoCount=1\nInfo[0] = 4\n@5 DAMAGE=0\n", Some(95), None),
        (86, 2, "META_DATA - Meta=HEALING Data=2 InfoCount=1\nInfo[0] = 5\n@5 DAMAGE=0\n+67 HERO_08\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=67\n", Some(96), None),
    ] {
        let birth = hand.map_or_else(String::new, |id| {
            format!("+{id}\n:p=2\n:CREATOR={source}\n:z=SETASIDE\n@{id} z=HAND\n")
        });
        scenario::power(
            &mut p,
            &mut t,
            &format!(
                "@5 DAMAGE={damage}\n+{source} TTN_745\n:t=S\n:p=2\n:z=HAND\n\
                 >PLAY {source} 5\n@{source} z=PLAY\n>POWER {source} 5\n\
                 {healing}{birth}.\n@{source} z=GRAVEYARD\n."
            ),
            1,
        );
        assert_eq!(
            hand.and_then(|id| hand_card(&t, id).discovered_printed_cost),
            expected,
            "play {source}"
        );
        assert_eq!(
            row(&t).dynamic.map(|pool| pool.cards.len()),
            expected.map(|_| 1),
            "play {source}"
        );
    }
}

/// The public healing packet can narrow exactly one hidden spell. At full health
/// it only establishes a floor, and a healing modifier invalidates the inference.
#[test]
fn ivory_knight_public_heal_narrows_only_its_own_spell() {
    for (damage, modifier, source) in [
        (16, 0, "KAR_057"),
        (2, 0, "CORE_KAR_057"),
        (16, 1, "WON_045"),
        (16, 2, "KAR_057"),
    ] {
        let mut db = cards();
        db.iter_mut()
            .find(|c| c.id == "HERO_09")
            .unwrap()
            .card_class = Some("PRIEST".into());
        db.push(card(source, 9800, "象牙骑士", "MINION", 6));
        for (id, cost) in [("CS2_004", 1), ("EX1_622", 2), ("CS1_112", 4)] {
            db.push(CardData {
                card_class: Some("PRIEST".into()),
                ..card(id, 9800 + cost, id, "SPELL", cost)
            });
        }
        let (mut t, mut p) = start_with_cards(rules(), db);
        t.on_power(&hm_core::events::PowerEvent::GameMeta {
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            build_number: Some(256589),
            scenario_id: None,
        });
        if modifier == 2 {
            scenario::power(
                &mut p,
                &mut t,
                "+70 BOT_236\n:t=M\n:p=2\n:z=PLAY",
                usize::MAX,
            );
        }
        let player_modifier = i64::from(modifier == 1);
        scenario::power(
            &mut p,
            &mut t,
            &format!(
                "@5 DAMAGE={damage}\n@3 ALL_HEALING_DOUBLE={player_modifier}\n+61 {source}\n:p=2\n:t=M\n:z=HAND\n>PLAY 61 0\n@61 z=PLAY\n>POWER 61 0\n+88\n:p=2\n:z=SETASIDE\n:CREATOR=61\n@88 z=HAND"
            ),
            usize::MAX,
        );
        let mut events = Vec::new();
        scenario::parse(
            &mut p,
            &mut events,
            "Power",
            "META_DATA - Meta=HEALING Data=2 InfoCount=1",
        );
        scenario::parse(&mut p, &mut events, "Power", "Info[0] = 5");
        events.extend(scenario::lines(
            &mut p,
            &format!("@5 DAMAGE={}\n.\n.", damage - 2),
        ));
        assert_eq!(
            events.iter().any(|event| matches!(
                event,
                hm_core::events::PowerEvent::IvoryDiscoveryCost { .. }
            )),
            modifier == 0
        );
        t.feed_power_events(&events, false, true);
        let hand = t
            .opp_vm()
            .hand
            .into_iter()
            .find(|h| h.entity_id == 88)
            .unwrap();
        assert_eq!(
            hand.discovered_printed_cost,
            (damage > 2 && modifier == 0).then_some(2)
        );
        assert_eq!(
            hand.minimum_discovered_cost,
            (damage == 2 && modifier == 0).then_some(2)
        );
        if modifier == 0 {
            let slot = t.card_related_context(
                source,
                Some(&scenario::ctx(hm_contract::types::MatchSide::Opp, Some(88))),
            );
            assert!(slot.entity_pool_confirmed);
            let costs: Vec<_> = slot
                .dynamic
                .unwrap()
                .cards
                .into_iter()
                .map(|c| c.cost)
                .collect();
            assert!(costs.contains(&2));
            assert_eq!(costs.contains(&4), damage == 2, "{source}: {costs:?}");
            assert!(!costs.contains(&1));
        }
    }
}

#[test]
fn ivory_rook_requires_its_own_armor_subspell_and_hand_entity() {
    for (sub_source, creator, expected) in [(61, 61, Some(3)), (70, 61, None), (61, 70, None)] {
        let (mut t, mut p) = start();
        scenario::power(
            &mut p,
            &mut t,
            &format!(
                "@5 ARMOR=2\n+61 WON_116\n:p=2\n:t=M\n:z=HAND\n>PLAY 61 0\n@61 z=PLAY\n>POWER 61 0\n\
             +88\n:p=2\n:z=HAND\n:CREATOR={creator}\n\
             SUB_SPELL_START - SpellPrefabGUID=TestArmor Source={sub_source} TargetCount=0\n\
             @5 ARMOR=5\nSUB_SPELL_END\n.\n."
            ),
            usize::MAX,
        );
        let row = t
            .opp_vm()
            .hand
            .into_iter()
            .find(|card| card.entity_id == 88)
            .unwrap();
        assert_eq!(row.discovered_printed_cost, expected);
        assert_eq!(row.minimum_discovered_cost, None);
    }
}

#[test]
fn trust_fall_only_uses_stats_of_the_two_original_hand_entities() {
    use hm_contract::types::MatchSide;
    for (extra_buff, bounce, board_reveal, expected_bonus, expected_filter) in [
        (false, false, false, true, true),
        (true, false, false, true, false),
        (false, true, false, false, false),
        (false, false, true, true, true),
        (true, false, true, true, false),
    ] {
        let mut db = cards();
        db.iter_mut()
            .find(|c| c.id == "HERO_09")
            .unwrap()
            .card_class = Some("PRIEST".into());
        db.push(card("WORK_001", 9800, "Trust Fall", "SPELL", 3));
        for (id, n, atk, hp) in [("TEST_FIRST", 9801, 2, 3), ("TEST_SECOND", 9802, 3, 4)] {
            db.push(CardData {
                attack: Some(atk),
                health: Some(hp),
                ..card(id, n, id, "MINION", 3)
            });
        }
        let (mut t, mut p) = start_with_cards(rules(), db);
        t.on_power(&hm_core::events::PowerEvent::GameMeta {
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            build_number: Some(256589),
            scenario_id: None,
        });
        let feed =
            |p: &mut PowerLogParser, t: &mut Tracker, s: &str| scenario::power(p, t, s, usize::MAX);
        feed(
            &mut p,
            &mut t,
            "+61 WORK_001\n:p=2\n:t=S\n:z=HAND\n>PLAY 61 0\n@61 z=PLAY\n>POWER 61 0\n\
            +88\n:p=2\n:z=SETASIDE\n:CREATOR=61\n@88 z=HAND\n+89\n:p=2\n:z=HAND\n:CREATOR=61\n\
            +91 WORK_001e\n:p=2\n:t=ENCHANTMENT\n:z=PLAY\n:ATTACHED=88\n:CREATOR=61\n.\n.",
        );
        if extra_buff {
            feed(
                &mut p,
                &mut t,
                "+93 OTHER_BUFF\n:p=2\n:t=ENCHANTMENT\n:z=PLAY\n:ATTACHED=88",
            );
        }
        if bounce {
            feed(&mut p, &mut t, "@88 z=DECK\n@88 z=HAND");
        }
        if board_reveal {
            feed(
                &mut p,
                &mut t,
                "@88 ATK=5\n@88 HEALTH=7\n>PLAY 88 0\n@88 z=PLAY\n~88 TEST_FIRST\n:p=2\n:t=M\n:z=PLAY\n:ATK=6\n:HEALTH=8\n.",
            );
        } else {
            feed(
                &mut p,
                &mut t,
                ">PLAY 88 0\n~88 TEST_FIRST\n:p=2\n:t=M\n:z=HAND\n:ATK=5\n:HEALTH=7\n@88 z=PLAY\n.",
            );
        }
        let hand = t
            .opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == 89)
            .unwrap();
        assert_eq!(hand.generation_stat_bonus, expected_bonus.then_some([2, 3]));
        assert_eq!(hand.creator_card_id.as_deref(), Some("WORK_001"));
        assert_eq!(hand.live_creator_pool, Some(true));
        let detail =
            t.card_related_context("WORK_001", Some(&scenario::ctx(MatchSide::Opp, Some(89))));
        let ids: Vec<_> = detail
            .dynamic
            .unwrap()
            .cards
            .into_iter()
            .map(|c| c.card_id)
            .collect();
        assert!(ids.iter().any(|id| id == "TEST_SECOND"));
        assert_eq!(
            ids.iter().any(|id| id == "TEST_FIRST"),
            !expected_filter,
            "{ids:?}"
        );
    }
}

#[test]
fn trust_fall_keeps_explicit_hand_stats_through_the_source_block_end() {
    use hm_core::events::PowerEvent;

    for (health, later, expected) in [
        (":HEALTH=7\n", "", Some([5, 7])),
        ("", "", None),
        (":HEALTH=7\n", "@88 ATK=8\n", None),
    ] {
        let mut db = cards();
        db.extend([
            card("WORK_001", 110844, "Trust Fall", "SPELL", 4),
            CardData {
                attack: Some(2),
                health: Some(3),
                ..card("TEST_FIRST", 9801, "First choice", "MINION", 3)
            },
        ]);
        let (mut t, mut p) = start_with_cards(rules(), db);
        let events = scenario::power(
            &mut p,
            &mut t,
            &format!(
                "+61 WORK_001\n:p=2\n:t=S\n:z=HAND\n>PLAY 61 0\n@61 z=PLAY\n>POWER 61 0\n\
                 +88\n:p=2\n:z=HAND\n:CREATOR=61\n+89\n:p=2\n:z=HAND\n:CREATOR=61\n\
                 +91 WORK_001e\n:p=2\n:t=ENCHANTMENT\n:z=PLAY\n:ATTACHED=88\n:CREATOR=61\n\
                 ~88 TEST_FIRST\n:p=2\n:t=M\n:z=HAND\n:ATK=5\n{health}{later}.\n."
            ),
            1,
        );
        let facts: Vec<_> = events
            .into_iter()
            .filter_map(|event| match event {
                PowerEvent::TrustFallPartner {
                    hand,
                    source,
                    controller,
                    revealed,
                    combined,
                } => Some((hand, source, controller, revealed, combined)),
                _ => None,
            })
            .collect();
        assert_eq!(facts, [(89, 61, 2, "TEST_FIRST".into(), expected)]);
    }
}

#[test]
fn deck_transform_forgets_old_faces_and_links_only_the_public_replacement() {
    use hm_contract::types::DeckKnownSource;
    let mut db = cards();
    db.push(card("DRG_062", 55407, "龙眠净化者", "MINION", 2));
    db.push(card("CS2_189", 389, "精灵弓箭手", "MINION", 1));
    db.push(CardData {
        card_class: Some("ROGUE".into()),
        ..card("EX1_128", 990, "隐藏", "SPELL", 1)
    });
    let (mut t, mut p) = start_with_cards(rules(), db);
    let feed =
        |p: &mut PowerLogParser, t: &mut Tracker, s: &str| scenario::power(p, t, s, usize::MAX);
    let row =
        |t: &Tracker| t.opponent_row_details("DRG_062", Some(&scenario::ctx(MatchSide::Opp, None)));
    feed(&mut p, &mut t, "~20 CS2_189\n:p=2\n:t=M\n:z=DECK");
    t.note_deck_known(20, 2, "CS2_189", DeckKnownSource::Reveal, None);
    t.note_deck_known(21, 2, "CS2_189", DeckKnownSource::Reveal, None);
    // 职业牌（非中立）公开豁免 DRG_062 变形；另一张中立牌 21 必须随公开规则对称清除防 World A/B 暗抽泄密（R17.4-05）。
    t.note_deck_known(22, 2, "EX1_128", DeckKnownSource::Reveal, None);
    feed(
        &mut p,
        &mut t,
        "+61 DRG_062\n:p=2\n:t=M\n:z=HAND\n>PLAY 61 0\n@61 z=PLAY\n>POWER 61 0\n@20 DISPLAYED_CREATOR=61\n.\n.",
    );
    // A later position-only update must never restore the cached pre-transform face.
    feed(&mut p, &mut t, "@20 ZONE_POSITION=1");
    assert_eq!(
        t.opp_vm()
            .deck_known
            .iter()
            .map(|c| c.entity_id)
            .collect::<Vec<_>>(),
        [Some(22)]
    );
    feed(
        &mut p,
        &mut t,
        "@20 z=HAND\n+62 DRG_062\n:p=2\n:t=M\n:z=HAND\n>PLAY 62 0\n@62 z=PLAY\n>POWER 62 0\n@21 DISPLAYED_CREATOR=62\n.\n.",
    );
    assert!(row(&t).played_reveals.is_empty() && row(&t).earlier_play_reveals.is_empty());
    feed(
        &mut p,
        &mut t,
        ">PLAY 20 0\n~20 EX1_128\n:p=2\n:t=S\n:z=PLAY\n:CREATOR=61\n:DISPLAYED_CREATOR=61\n@20 z=GRAVEYARD\n.",
    );
    let details = row(&t);
    assert!(details.played_reveals.is_empty());
    assert_eq!(
        details
            .earlier_play_reveals
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["EX1_128"]
    );
    // The displayed creator alone cannot confirm a new, subsequently revealed face.
    feed(
        &mut p,
        &mut t,
        "@21 z=HAND\n>PLAY 21 0\n~21 EX1_128\n:p=2\n:t=S\n:z=PLAY\n:CREATOR=61\n:DISPLAYED_CREATOR=62\n@21 z=GRAVEYARD\n.",
    );
    assert!(row(&t).played_reveals.is_empty());
    // An explicit reveal followed by a repeated marker within the same effect is still known.
    feed(
        &mut p,
        &mut t,
        "+22 CS2_189\n:p=2\n:t=M\n:z=DECK\n@61 z=HAND\n>PLAY 61 0\n@61 z=PLAY\n>POWER 61 0\n\
        @22 DISPLAYED_CREATOR=61\n~22 EX1_128\n:p=2\n:t=S\n:z=DECK\n@22 DISPLAYED_CREATOR=61\n@22 ZONE_POSITION=1\n.\n.",
    );
    assert!(t
        .opp_vm()
        .deck_known
        .iter()
        .any(|c| c.entity_id == Some(22) && c.card_id == "EX1_128"));
}

#[test]
fn summoned_copy_links_to_its_parent_from_the_same_play() {
    let mut db = cards();
    db.push(card("VAC_702t", 114400, "扎罗格的王冠", "SPELL", 3));
    db.push(card("END_037", 121203, "末世的姆诺兹多", "MINION", 9));
    let (mut tracker, mut parser) = start_with_cards(rules(), db);
    let row = |tracker: &Tracker| {
        tracker.opponent_row_details("VAC_702t", Some(&scenario::ctx(MatchSide::Opp, None)))
    };
    scenario::power(
        &mut parser,
        &mut tracker,
        "+70 VAC_702t\n:p=2\n:t=S\n:z=HAND\n>PLAY 70 0\n@70 z=PLAY\n>POWER 70 0\n\
         +80 END_037\n:p=2\n:t=M\n:z=PLAY\n:CREATOR=70\n\
         +81 END_037\n:p=2\n:t=M\n:z=PLAY\n:CREATOR=80\n.\n.",
        usize::MAX,
    );
    assert_eq!(
        row(&tracker)
            .played_summons
            .iter()
            .map(|card| card.card_id.as_str())
            .collect::<Vec<_>>(),
        ["END_037", "END_037"]
    );
    scenario::power(
        &mut parser,
        &mut tracker,
        "+71 VAC_702t\n:p=2\n:t=S\n:z=HAND\n>PLAY 71 0\n@71 z=PLAY\n>POWER 71 0\n\
         +82 END_037\n:p=2\n:t=M\n:z=PLAY\n:CREATOR=80\n.\n.",
        usize::MAX,
    );
    let second = row(&tracker);
    assert!(second.played_summons.is_empty());
    assert_eq!(second.earlier_play_summons.len(), 2);
}

#[test]
fn brawl_shows_brightwings_public_result_without_a_ranked_wild_pool() {
    let mut db = cards();
    db.push(card("EX1_189", 54839, "光明之翼", "MINION", 2));
    db.push(CardData {
        rarity: Some("LEGENDARY".into()),
        ..card("ULD_173", 53990, "维西纳", "MINION", 4)
    });
    let (mut tracker, mut parser) = start_with_cards(rules(), db);
    tracker.on_power(&hm_core::events::PowerEvent::GameMeta {
        game_type: Some("GT_TAVERNBRAWL".into()),
        format_type: Some("FT_WILD".into()),
        build_number: None,
        scenario_id: None,
    });
    let row = |tracker: &Tracker| {
        tracker.opponent_row_details("EX1_189", Some(&scenario::ctx(MatchSide::Opp, None)))
    };
    scenario::power(
        &mut parser,
        &mut tracker,
        "+61 EX1_189\n:p=2\n:t=M\n:z=HAND\n>PLAY 61 0\n@61 z=PLAY\n>POWER 61 0\n\
         +88\n:z=HAND\n:p=2\n@88 DISPLAYED_CREATOR=61\n.\n.",
        usize::MAX,
    );
    let hidden = row(&tracker);
    assert_eq!(hidden.query_side, Some(MatchSide::Opp));
    assert!(hidden.dynamic.is_none() && hidden.played_reveals.is_empty());
    scenario::power(
        &mut parser,
        &mut tracker,
        ">PLAY 88 0\n~88 ULD_173\n:p=2\n:t=M\n:z=PLAY\n:CREATOR=61\n:DISPLAYED_CREATOR=61\n.",
        usize::MAX,
    );
    let public = row(&tracker);
    assert!(public.dynamic.is_none());
    assert_eq!(
        public
            .played_reveals
            .iter()
            .map(|card| card.card_id.as_str())
            .collect::<Vec<_>>(),
        ["ULD_173"]
    );
}

#[test]
fn astrobiologist_delayed_discovery_uses_the_spells_of_the_triggering_player() {
    use hm_contract::types::MatchSide;
    let mut db = cards();
    db.iter_mut()
        .find(|c| c.id == "HERO_09")
        .unwrap()
        .card_class = Some("PRIEST".into());
    db.push(card("GDB_874", 9800, "Astrobiologist", "MINION", 2));
    db.push(card("GDB_874e", 9801, "Astrobiologist", "ENCHANTMENT", 0));
    for (id, dbf, cost) in [("CS2_004", 613, 1), ("EX1_622", 1363, 2)] {
        db.push(CardData {
            card_class: Some("PRIEST".into()),
            ..card(id, dbf, id, "SPELL", cost)
        });
    }
    let (mut t, mut p) = start_with_cards(rules(), db);
    t.on_power(&hm_core::events::PowerEvent::GameMeta {
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        build_number: Some(256589),
        scenario_id: None,
    });
    scenario::power(
        &mut p,
        &mut t,
        "+61 GDB_874\n:p=2\n:t=M\n:z=HAND\n>PLAY 61 0\n@61 z=PLAY\n>POWER 61 0\n\
        +70 GDB_874e\n:p=2\n:t=ENCHANTMENT\n:z=SETASIDE\n:ATTACHED=3\n:CREATOR=61\n@70 z=PLAY\n.\n.\n>TRIGGER 70 0\n\
        +88\n:p=2\n:z=SETASIDE\n:CREATOR=70\n@88 z=HAND\n@88 DISPLAYED_CREATOR=70\n.",
        usize::MAX,
    );
    let hand = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 88)
        .unwrap();
    assert_eq!(hand.creator_card_id.as_deref(), Some("GDB_874"));
    assert_eq!(hand.live_creator_pool, Some(true));
    let detail = t.card_related_context("GDB_874", Some(&scenario::ctx(MatchSide::Opp, Some(88))));
    let pool = detail
        .dynamic
        .expect("spell candidates for this hand entity");
    assert!(!pool.cards.is_empty());
    assert!(pool
        .cards
        .iter()
        .all(|c| c.card_type.as_deref() == Some("SPELL")));
    let row = |tracker: &Tracker| {
        tracker.opponent_row_details("GDB_874", Some(&scenario::ctx(MatchSide::Opp, None)))
    };
    let feed = |p: &mut PowerLogParser, t: &mut Tracker, input: &str| {
        scenario::power(p, t, input, usize::MAX);
    };
    assert!(row(&t).played_reveals.is_empty());
    feed(&mut p, &mut t, "@88 DISPLAYED_CREATOR=71");
    assert!(t
        .card_related_context("GDB_874", Some(&scenario::ctx(MatchSide::Opp, Some(88))))
        .dynamic
        .is_none());
    feed(&mut p, &mut t, "@88 DISPLAYED_CREATOR=70");
    // A second physical copy is played while the first result is still hidden.
    feed(
        &mut p,
        &mut t,
        "+62 GDB_874\n:p=2\n:t=M\n:z=HAND\n>PLAY 62 0\n@62 z=PLAY\n>POWER 62 0\n\
        +71 GDB_874e\n:p=2\n:t=ENCHANTMENT\n:z=SETASIDE\n:ATTACHED=3\n:CREATOR=62\n@71 z=PLAY\n.\n.\n\
        >TRIGGER 71 0\n+89\n:p=2\n:z=SETASIDE\n:CREATOR=71\n@89 z=HAND\n.\n\
        ~89 CS2_004\n:p=2\n:z=HAND\n~88 EX1_622\n:p=2\n:z=HAND\n@88 COST=2",
    );
    let details = row(&t);
    assert_eq!(
        details
            .played_reveals
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["CS2_004"]
    );
    assert_eq!(
        details
            .earlier_play_reveals
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["EX1_622"]
    );
    feed(&mut p, &mut t, "@88 DISPLAYED_CREATOR=71");
    assert!(row(&t).earlier_play_reveals.is_empty());
    assert_eq!(row(&t).played_reveals.len(), 1);
    // The same minion can return and be played again. An immediately public result
    // belongs to the new PLAY sequence even though the minion entity is unchanged.
    feed(
        &mut p,
        &mut t,
        "@62 z=HAND\n>PLAY 62 0\n@62 z=PLAY\n>POWER 62 0\n\
        +72 GDB_874e\n:p=2\n:t=ENCHANTMENT\n:z=SETASIDE\n:ATTACHED=3\n:CREATOR=62\n@72 z=PLAY\n.\n.\n\
        >TRIGGER 72 0\n+90 EX1_622\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=72\n@90 z=HAND\n.",
    );
    let details = row(&t);
    assert_eq!(
        details
            .played_reveals
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["EX1_622"],
        "{:?}",
        t.cs.opp_hand.get(&90)
    );
    assert_eq!(
        details
            .earlier_play_reveals
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["CS2_004"]
    );
}

#[test]
fn suspicious_pirate_guess_returns_to_the_original_play_after_equipping_the_weapon() {
    let mut db = cards();
    db.push(card("REV_006", 75910, "海盗", "MINION", 3));
    db.push(card("EX1_411", 1300, "血吼", "WEAPON", 7));
    let (mut t, mut p) = start_with_cards(rules(), db);
    let q = scenario::ctx(MatchSide::Opp, None);
    let row = |t: &Tracker| t.opponent_row_details("REV_006", Some(&q));
    scenario::power(
        &mut p,
        &mut t,
        "+31 REV_006\n:t=M\n:p=2\n:z=HAND\n>PLAY 31 0\n@31 z=PLAY\n>POWER 31 0\n\
         +95 EX1_411\n:t=W\n:p=2\n:z=SETASIDE\n@95 z=HAND\n@95 DISPLAYED_CREATOR=31\n\
         +96 REV_000e\n:p=2\n:z=PLAY\n:CREATOR=31\n:ATTACHED=31\n.\n.\n\
         >PLAY 95 0\n@95 z=PLAY\n.\n@31 z=HAND\n>PLAY 31 0\n@31 z=PLAY\n>POWER 31 0\n\
         +101\n:p=2\n:z=SETASIDE\n@101 z=HAND\n@101 DISPLAYED_CREATOR=31\n\
         +102 REV_000e\n:p=2\n:z=PLAY\n:CREATOR=31\n:ATTACHED=31\n.\n.",
        usize::MAX,
    );
    // 较早的猜牌标记发出了奖励复制；较新标记的猜测从未进入手牌。
    for (marker, first, selected, won) in [(96, 110, 111, true), (102, 120, 121, false)] {
        let second = first + 1;
        let third = first + 2;
        scenario::power(
            &mut p,
            &mut t,
            &format!(
            ">TRIGGER {marker} 0\n+{first} EX1_567\n:t=W\n:p=1\n:z=SETASIDE\n:CREATOR={marker}\n\
             +{second} EX1_411\n:t=W\n:p=1\n:z=SETASIDE\n:CREATOR={marker}\n\
             +{third} CS2_106\n:t=W\n:p=1\n:z=SETASIDE\n:CREATOR={marker}"),
            usize::MAX,
        );
        let mut events = Vec::new();
        for line in [
            format!("id={marker} Player=Alice#111 ChoiceType=GENERAL CountMin=1 CountMax=1"),
            format!("Source={marker}"),
            format!("Entities[0]={first}"),
            format!("Entities[1]={second}"),
        ] {
            scenario::parse(&mut p, &mut events, "EntityChoices", &line);
        }
        if !won {
            scenario::parse(
                &mut p,
                &mut events,
                "EntityChoices",
                &format!("Entities[2]={third}"),
            );
        }
        scenario::parse(
            &mut p,
            &mut events,
            "EntitiesChosen",
            &format!("id={marker} Player=Alice#111 EntitiesCount=1"),
        );
        scenario::parse(
            &mut p,
            &mut events,
            "EntitiesChosen",
            &format!("Entities[0]={selected}"),
        );
        t.feed_power_events(&events, false, true);
        let end = if won {
            format!("@{selected} z=HAND\n@{selected} DISPLAYED_CREATOR=31\n.")
        } else {
            ".".to_owned()
        };
        scenario::power(&mut p, &mut t, &end, usize::MAX);
    }
    let detail = row(&t);
    assert!(detail.given_to_us.is_empty());
    assert_eq!(
        detail
            .earlier_given_to_us
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["EX1_411"]
    );
    assert!(t
        .opp_vm()
        .hand
        .iter()
        .find(|c| c.entity_id == 101)
        .unwrap()
        .card_id
        .is_none());
}

#[test]
fn opponent_play_keeps_our_gift_apart_from_the_opponents_hidden_card() {
    let mut db = cards();
    for (id, dbf) in [("ULD_289", 90081), ("DAL_433", 90082), ("GVG_064", 90083)] {
        db.push(card(id, dbf, id, "MINION", 2));
    }
    let (mut t, mut p) = start_with_cards(rules(), db);
    let query = scenario::ctx(MatchSide::Opp, None);
    let row = |t: &Tracker| t.opponent_row_details("ULD_289", Some(&query));
    scenario::power(
        &mut p,
        &mut t,
        "+70 ULD_289\n:p=2\n:t=M\n:z=HAND\n>PLAY 70 0\n@70 z=PLAY\n>POWER 70 0\n\
        +90\n:p=2\n:z=HAND\n:CREATOR=70\n+91 DAL_433\n:p=1\n:t=M\n:z=HAND\n:CREATOR=70\n\
        +92 DAL_433\n:p=1\n:t=M\n:z=SETASIDE\n:CREATOR=70\n.\n.",
        usize::MAX,
    );
    let first = row(&t);
    assert_eq!(
        first
            .given_to_us
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["DAL_433"]
    );
    assert!(first.played_reveals.is_empty());
    scenario::power(
        &mut p,
        &mut t,
        "@70 z=HAND\n>PLAY 70 0\n@70 z=PLAY\n>POWER 70 0\n\
        @92 z=HAND\n+93 GVG_064\n:p=1\n:t=M\n:z=SETASIDE\n:CREATOR=70\n@93 z=HAND\n\
        +94 DAL_433\n:p=1\n:t=M\n:z=HAND\n:CREATOR=71\n.\n.",
        usize::MAX,
    );
    let second = row(&t);
    assert_eq!(
        second
            .given_to_us
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["GVG_064"]
    );
    assert_eq!(
        second
            .earlier_given_to_us
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["DAL_433"]
    );
    assert!(second.played_reveals.is_empty());
}

#[test]
fn opposing_champion_records_only_minions_it_created_on_our_board() {
    let mut db = cards();
    for (dbf, id) in [
        "TIME_872",
        "CORE_ICC_038",
        "EDR_485",
        "EDR_456",
        "CORE_RLK_814",
        "TLC_514",
    ]
    .into_iter()
    .enumerate()
    {
        db.push(card(id, 92000 + dbf as i64, id, "MINION", 1));
    }
    let (mut t, mut p) = start_with_cards(rules(), db);
    let ctx = scenario::ctx(MatchSide::Opp, None);
    let row = |t: &Tracker| t.opponent_row_details("TIME_872", Some(&ctx));
    scenario::power(
        &mut p,
        &mut t,
        "+70 TIME_872\n:p=2\n:t=M\n:z=HAND\n+71 EDR_456\n:p=1\n:t=M\n:z=PLAY\n+72 TLC_514\n:p=1\n:t=M\n:z=PLAY\n>PLAY 70 0\n@70 z=PLAY\n>POWER 70 0",
        usize::MAX,
    );
    let ids = [
        "CORE_ICC_038",
        "EDR_485",
        "EDR_456",
        "CORE_RLK_814",
        "TLC_514",
    ];
    for (i, id) in ids.iter().enumerate() {
        let entity = 90 + i;
        let health = if i < 3 { 1 } else { 2 };
        scenario::power(
            &mut p,
            &mut t,
            &format!(
                "+{entity} {id}\n:p=1\n:t=M\n:z=SETASIDE\n:ATK=1\n:HEALTH={health}\n:CREATOR=70\n@{entity} z=PLAY"
            ),
            usize::MAX,
        );
    }
    scenario::power(&mut p, &mut t, ".\n.", usize::MAX);
    let first = row(&t);
    assert_eq!(
        first
            .summoned_for_us
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ids
    );
    assert_eq!(
        (
            first.summoned_for_us[4].attack,
            first.summoned_for_us[4].health
        ),
        (Some(1), Some(2))
    );
    assert!(first.played_summons.is_empty() && first.given_to_us.is_empty());
    scenario::power(
        &mut p,
        &mut t,
        "@90 z=GRAVEYARD\n@70 z=HAND\n>PLAY 70 0\n@70 z=PLAY\n>POWER 70 0\n+95 EDR_485\n:p=1\n:t=M\n:z=PLAY\n:CREATOR=70\n+96 TLC_514\n:p=1\n:t=M\n:z=PLAY\n:CREATOR=71\n.\n.",
        usize::MAX,
    );
    let second = row(&t);
    assert_eq!(
        second
            .summoned_for_us
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["EDR_485"]
    );
    assert_eq!(second.earlier_summoned_for_us.len(), 5);
}

#[test]
fn opponent_blingtron_keeps_equips_by_hero_and_by_play() {
    let mut db = cards();
    db.push(card("GVG_119", 90084, "Blingtron 3000", "MINION", 5));
    for (id, dbf) in [("GVG_043", 90085), ("CS2_097", 90086), ("LOE_118", 90087)] {
        db.push(card(id, dbf, id, "WEAPON", 4));
    }
    let (mut t, mut p) = start_with_cards(rules(), db);
    let query = scenario::ctx(MatchSide::Opp, None);
    let row = |t: &Tracker| t.opponent_row_details("GVG_119", Some(&query));
    scenario::power(
        &mut p,
        &mut t,
        "+72 GVG_119\n:p=2\n:t=M\n:z=HAND\n>PLAY 72 0\n@72 z=PLAY\n>POWER 72 0\n\
        +131 GVG_043\n:p=2\n:t=WEAPON\n:z=PLAY\n:CREATOR=72\n+132 CS2_097\n:p=1\n:t=WEAPON\n:z=PLAY\n:CREATOR=72\n.\n.",
        usize::MAX,
    );
    let first = row(&t);
    assert_eq!(
        first
            .played_equips
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["GVG_043"]
    );
    assert_eq!(
        first
            .equipped_for_us
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["CS2_097"]
    );
    scenario::power(
        &mut p,
        &mut t,
        "@72 z=HAND\n>PLAY 72 0\n@72 z=PLAY\n>POWER 72 0\n\
        +143 LOE_118\n:p=1\n:t=WEAPON\n:z=SETASIDE\n:CREATOR=72\n@143 z=PLAY\n\
        +144 GVG_043\n:p=1\n:t=WEAPON\n:z=PLAY\n:CREATOR=73\n.\n.",
        usize::MAX,
    );
    let second = row(&t);
    assert_eq!(
        second
            .equipped_for_us
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["LOE_118"]
    );
    assert_eq!(
        second
            .earlier_equipped_for_us
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["CS2_097"]
    );
    assert!(second.played_equips.is_empty() && second.given_to_us.is_empty());
}

#[test]
fn lock_and_load_results_follow_the_printed_source_of_each_enchantment() {
    use hm_contract::types::MatchSide;
    let sources = [
        ("AT_061", 2484),
        ("CORE_AT_061", 69690),
        ("WON_023", 102546),
    ];
    let mut db = cards();
    for (face, dbf) in sources {
        db.push(card(face, dbf, "子弹上膛", "SPELL", 0));
    }
    db.push(card("AT_061e", 9909, "子弹上膛效果", "ENCHANTMENT", 0));
    db.push(CardData {
        card_class: Some("HUNTER".into()),
        ..card("BT_212", 56694, "莫克纳萨将狮", "MINION", 4)
    });
    let (mut tracker, mut parser) = start_with_cards(rules(), db);
    tracker.on_power(&hm_core::events::PowerEvent::GameMeta {
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        build_number: Some(256589),
        scenario_id: None,
    });
    for (i, (source, _)) in sources.iter().enumerate() {
        let spell = 60 + i;
        let effect = 70 + i;
        let child = 80 + i;
        let events = format!(
            "+{spell} {source}\n:p=2\n:t=SPELL\n:z=HAND\n>PLAY {spell} 0\n@{spell} z=PLAY\n>POWER {spell} 0\n\
             +{effect} AT_061e\n:p=2\n:t=ENCHANTMENT\n:z=SETASIDE\n:ATTACHED=3\n:CREATOR={spell}\n@{effect} z=PLAY\n.\n@{spell} z=GRAVEYARD\n.\n\
             >TRIGGER {effect} 0\n+{child}\n:p=2\n:z=HAND\n:CREATOR={effect}\n@{child} DISPLAYED_CREATOR={effect}\n."
        );
        scenario::power(&mut parser, &mut tracker, &events, usize::MAX);
    }
    let query = scenario::ctx(MatchSide::Opp, None);
    for (i, (source, _)) in sources.iter().enumerate() {
        let child = 80 + i;
        scenario::power(
            &mut parser,
            &mut tracker,
            &format!(">PLAY {child} 0\n~{child} BT_212\n:p=2\n:t=M\n:z=HAND\n@{child} z=PLAY\n."),
            usize::MAX,
        );
        for (j, (printed, _)) in sources.iter().enumerate() {
            let row = tracker.opponent_row_details(printed, Some(&query));
            assert_eq!(
                row.played_reveals.len(),
                usize::from(j <= i),
                "{source} -> {printed}"
            );
            assert!(row.earlier_play_reveals.is_empty());
        }
    }
}

#[test]
fn ritual_of_excess_marks_only_its_completed_deck_draws_with_the_cost_delta() {
    let (mut tracker, mut parser) = start_with_cards(
        rules(),
        vec![
            card("BE_005", 132346, "充盈仪式", "SPELL", 3),
            card("JAIL_509", 126125, "背叛者高弗雷", "MINION", 4),
            card("CS2_182", 90, "冰风雪人", "MINION", 4),
        ],
    );
    scenario::power(
        &mut parser,
        &mut tracker,
        "@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n\
         +90 BE_005\n:p=2\n:t=S\n:z=SECRET\n:535=2\n+91 CS2_182\n:p=2\n:t=M\n:z=PLAY\n\
         +110\n:p=2\n:z=DECK\n+111 JAIL_509\n:p=2\n:t=M\n:z=DECK\n:COST=4\n\
         +112\n:p=2\n:z=DECK\n+113\n:p=2\n:z=DECK\n+114\n:p=2\n:z=DECK\n\
         >TRIGGER 90 0 OBJECTIVE\n@90 534=1\n@112 z=HAND\n.\n\
         >TRIGGER 90 0 OBJECTIVE\n@90 534=2\n@110 z=HAND\n\
         >POWER 91 0\n@113 z=HAND\n.\n@111 z=HAND\n@90 z=GRAVEYARD\n.\n@114 z=HAND",
        1,
    );
    let hand = tracker.opp_vm().hand;
    for (entity, drawer, delta) in [
        (110, Some("BE_005"), Some(-2)),
        (111, Some("BE_005"), Some(-2)),
        (112, Some("BE_005"), None),
        (113, Some("CS2_182"), None),
        (114, None, None),
    ] {
        let row = hand.iter().find(|row| row.entity_id == entity).unwrap();
        assert_eq!(row.origin, OppHandOrigin::Drawn);
        assert_eq!(row.drawer_card_id.as_deref(), drawer, "entity {entity}");
        assert_eq!(row.creator_card_id, None, "entity {entity}");
        assert_eq!(row.cost_delta, delta, "entity {entity}");
        assert_eq!(row.visible_cost(), None, "entity {entity}");
    }

    scenario::power(
        &mut parser,
        &mut tracker,
        "~110 JAIL_509\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
        1,
    );
    let hand = tracker.opp_vm().hand;
    let revealed = hand.iter().find(|row| row.entity_id == 110).unwrap();
    assert_eq!(revealed.card_id.as_deref(), Some("JAIL_509"));
    assert_eq!(revealed.cost_delta, Some(-2));
    assert_eq!(revealed.visible_cost(), None);

    scenario::power(&mut parser, &mut tracker, "@110 COST=1", 1);
    let hand = tracker.opp_vm().hand;
    let priced = hand.iter().find(|row| row.entity_id == 110).unwrap();
    assert_eq!(priced.cost_delta, Some(-2));
    assert_eq!(priced.visible_cost(), Some(1));

    scenario::power(
        &mut parser,
        &mut tracker,
        "!110 CS2_182\n:p=2\n:t=M\n:z=HAND\n@111 z=DECK\n@111 z=HAND",
        1,
    );
    let hand = tracker.opp_vm().hand;
    for entity in [110, 111] {
        let row = hand.iter().find(|row| row.entity_id == entity).unwrap();
        assert_eq!(row.cost_delta, None, "entity {entity}");
        assert_eq!(row.drawer_card_id, None, "entity {entity}");
    }
}

/// 回归：对手手牌先由 CATA_200 产出硬币，随后被 JAIL_504 阿雅原地变形为莲花币时，
/// 必须清空残留的 `displayed_hand_creators` 与旧创建者 `CATA_200`，改归属到 `JAIL_504` 并消除错误硬币池。
#[test]
fn aya_coin_transform_clears_stale_cata200_creator_and_pool() {
    let mut db = cards();
    db.push(card("CATA_200", 123_200, "古神的眼线", "MINION", 2));
    db.push(card("JAIL_504", 126_504, "阿雅·黑掌", "MINION", 5));
    db.push(card("JAIL_504t", 126_505, "青玉币", "SPELL", 0));
    db.push(card("JAIL_504t2", 126_506, "潜行币", "SPELL", 0));
    db.push(card("JAIL_504t3", 126_507, "连击币", "SPELL", 0));
    let (mut tracker, mut parser) = start_with_cards(rules(), db);
    scenario::power(
        &mut parser,
        &mut tracker,
        "+70 CATA_200\n:t=M\n:p=2\n:z=PLAY\n\
         >TRIGGER 70 0\n+100\n:p=2\n:z=HAND\n:CREATOR=70\n:DISPLAYED_CREATOR=70\n.\n\
         +80 JAIL_504\n:t=M\n:p=2\n:z=PLAY\n\
         >POWER 80 0\n\
         SUB_SPELL_START - SpellPrefabGUID=JAILFX_AyaLotusKingpin_CardInHand_Transform_Super:abc Source=0 TargetCount=1\n\
         Targets[0] = [entityName=UNKNOWN ENTITY [cardType=INVALID] id=100 zone=HAND zonePos=1 cardId= player=2]\n\
         SUB_SPELL_END\n.",
        usize::MAX,
    );
    let slot = hand_card(&tracker, 100);
    assert_eq!(slot.coin, Some(true));
    assert_eq!(
        slot.creator_card_id.as_deref(),
        Some("JAIL_504"),
        "变形后创建者应更新为阿雅而非残留 CATA_200"
    );
    assert_eq!(
        slot.pool_anchor_id(),
        Some("JAIL_504"),
        "池锚点应切向 JAIL_504 而非 CATA_200"
    );
    assert!(
        slot.possible_cards.is_none(),
        "未揭晓阿雅硬币不应保留旧创建者的静态 possible_cards"
    );
}

/// 回归：37.2 `TLC_461` 在 `PLAY -> POWER -> TRIGGER` 同源嵌套触发块里产出发现牌时，
/// 仍应正常记录 `cost_bound_discover` 并按剩余法力费（4 费）锁定实时发现池。
#[test]
fn tlc_461_nested_trigger_inside_power_keeps_cost_bound_discover() {
    let mut db = cards();
    db.iter_mut()
        .find(|c| c.id == "HERO_09")
        .unwrap()
        .card_class = Some("SHAMAN".into());
    db.push(CardData {
        card_class: Some("SHAMAN".into()),
        ..card("TLC_461", 118_461, "拾荒清道夫", "MINION", 2)
    });
    db.push(CardData {
        card_class: Some("SHAMAN".into()),
        ..card("TWO_COST_CARD", 99_202, "二费随从", "MINION", 2)
    });
    db.push(CardData {
        card_class: Some("SHAMAN".into()),
        ..card("FOUR_COST_CARD", 99_404, "四费随从", "MINION", 4)
    });
    let (mut tracker, mut parser) = start_with_cards(rules(), db);
    tracker.on_power(&hm_core::events::PowerEvent::GameMeta {
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_STANDARD".into()),
        build_number: Some(258_741),
        scenario_id: None,
    });
    scenario::power(
        &mut parser,
        &mut tracker,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
         @3 RESOURCES=6\n@3 TEMP_RESOURCES=0\n@3 RESOURCES_USED=0\n\
         @3 NUM_RESOURCES_SPENT_THIS_GAME=10\n\
         +80 TLC_461\n:t=M\n:p=2\n:COST=2\n:z=HAND\n\
         >PLAY 80 0\n@3 RESOURCES_USED=2\n@3 NUM_RESOURCES_SPENT_THIS_GAME=12\n@80 z=PLAY\n\
         >POWER 80 0\n\
         >TRIGGER 80 0\n\
         +90\n:p=2\n:CREATOR=80\n:DISPLAYED_CREATOR=80\n:z=SETASIDE\n@90 z=HAND\n\
         .\n.\n.",
        1,
    );
    let card_90 = hand_card(&tracker, 90);
    assert_eq!(card_90.creator_card_id.as_deref(), Some("TLC_461"));
    assert_eq!(
        card_90.live_creator_pool,
        Some(true),
        "TLC_461 在 POWER 内嵌同源 TRIGGER 产牌时应开启实时发现池"
    );
    let pool = tracker
        .card_related_context("TLC_461", Some(&scenario::ctx(MatchSide::Opp, Some(90))))
        .dynamic
        .expect("应按剩余 4 费解析出发现候选池");
    let pool_ids: Vec<&str> = pool.cards.iter().map(|c| c.card_id.as_str()).collect();
    assert!(
        pool_ids.contains(&"FOUR_COST_CARD") && !pool_ids.contains(&"TWO_COST_CARD"),
        "应仅包含剩余 4 费候选：{pool_ids:?}"
    );
    assert!(
        pool.cards.iter().all(|c| c.cost == 4),
        "全部候选费用应等于剩余法力 4：{:?}",
        pool.cards
            .iter()
            .map(|c| (&c.card_id, c.cost))
            .collect::<Vec<_>>()
    );
}
