//! Round 9 (`R9-03`) 引擎、协同高亮、对手手牌、回溯解析与奥秘回归测试。

use std::path::PathBuf;

use hm_contract::types::{CardQueryContext, MatchSide};
use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, card, deck_code, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::deck::DecodedDeck;
use hm_core::tracker::Tracker;

fn rules() -> RuleSet {
    RuleSet::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules"),
    )
}

fn spell(id: &str, dbf: i64, cost: i64, school: Option<&str>, mechs: &[&str]) -> CardData {
    let mut c = card(id, dbf, "SPELL");
    c.cost = cost;
    c.spell_school = school.map(str::to_owned);
    if !mechs.is_empty() {
        c.mechanics = Some(mechs.iter().map(|s| (*s).to_owned()).collect());
    }
    c
}

fn minion(
    id: &str,
    dbf: i64,
    cost: i64,
    atk: i64,
    hp: i64,
    races: &[&str],
    mechs: &[&str],
) -> CardData {
    let mut c = card(id, dbf, "MINION");
    c.cost = cost;
    c.attack = Some(atk);
    c.health = Some(hp);
    if !races.is_empty() {
        c.races = Some(races.iter().map(|s| (*s).to_owned()).collect());
    }
    if !mechs.is_empty() {
        c.mechanics = Some(mechs.iter().map(|s| (*s).to_owned()).collect());
    }
    c
}

fn started_tracker(extra_cards: Vec<CardData>) -> (Tracker, PowerLogParser) {
    let mut cards = vec![card("HERO_08", 637, "HERO"), card("HERO_09", 813, "HERO")];
    cards[0].card_class = Some("MAGE".into());
    cards[1].card_class = Some("PRIEST".into());
    cards.extend(extra_cards);
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        ..MapCardsDb::from_cards(cards)
    };
    let mut t = Tracker::new(Box::new(db))
        .with_rules(Box::new(rules()))
        .with_now(Box::new(|| 36_000_000));
    let mut p = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut p), false, true);
    assert_eq!(t.cs.my_player_id, 1);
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

#[test]
fn uncast_spell_schools_highlight_filters_cast_schools_and_empties_when_all_seven_cast() {
    let cards = vec![
        spell("TTN_476", 1001, 1, Some("ARCANE"), &[]),
        spell("S_FIRE", 1002, 1, Some("FIRE"), &[]),
        spell("S_FROST", 1003, 1, Some("FROST"), &[]),
        spell("S_ARCANE", 1004, 1, Some("ARCANE"), &[]),
        spell("S_NATURE", 1005, 1, Some("NATURE"), &[]),
        spell("S_HOLY", 1006, 1, Some("HOLY"), &[]),
        spell("S_SHADOW", 1007, 1, Some("SHADOW"), &[]),
        spell("S_FEL", 1008, 1, Some("FEL"), &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "+10 TTN_476\n:p=1\n:t=S\n:z=HAND\n\
         +11 S_FIRE\n:p=1\n:t=S\n:z=HAND\n\
         +12 S_FROST\n:p=1\n:t=S\n:z=HAND\n\
         +13 S_ARCANE\n:p=1\n:t=S\n:z=HAND\n\
         +14 S_NATURE\n:p=1\n:t=S\n:z=HAND\n\
         +15 S_HOLY\n:p=1\n:t=S\n:z=HAND\n\
         +16 S_SHADOW\n:p=1\n:t=S\n:z=HAND\n\
         +17 S_FEL\n:p=1\n:t=S\n:z=HAND\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n",
    );
    let q = CardQueryContext {
        side: MatchSide::Me,
        entity_id: Some(10),
        match_started_at: t.match_started_at().unwrap(),
    };
    // Cast S_FIRE -> S_FIRE should no longer be highlighted by TTN_476 (`uncastSpellSchools`).
    feed_script(
        &mut t,
        &mut p,
        ">PLAY 11 0\n@11 z=PLAY\n@11 z=GRAVEYARD\n.\n",
    );
    let hl = t
        .card_related_context("TTN_476", Some(&q))
        .highlight
        .expect("uncast schools highlight");
    let ids: Vec<&str> = hl.cards.iter().map(|c| c.card_id.as_str()).collect();
    assert!(!ids.contains(&"S_FIRE"), "已施放的火焰学派不应继续高亮");
    assert!(ids.contains(&"S_FROST"), "未施放的冰霜学派应继续高亮");

    // Cast all remaining 6 schools -> UncastSpellSchools must NOT fall back to highlighting everything.
    for eid in 12..=17 {
        feed_script(
            &mut t,
            &mut p,
            &format!(">PLAY {eid} 0\n@{eid} z=PLAY\n@{eid} z=GRAVEYARD\n.\n"),
        );
    }
    feed_script(&mut t, &mut p, "+18 S_FROST\n:p=1\n:t=S\n:z=HAND\n");
    let hl_after = t.card_related_context("TTN_476", Some(&q)).highlight;
    assert!(
        hl_after.as_ref().is_none_or(|h| h.cards.is_empty()),
        "七大学派均已施放后 uncastSpellSchools 必须为空：{hl_after:?}"
    );
}

#[test]
fn deal_damage_spell_unions_explicit_highlight_with_generic_spellpower() {
    let cards = vec![
        spell("BE_227", 2001, 2, Some("SHADOW"), &[]),
        spell("DMG_SHAD", 2002, 2, Some("SHADOW"), &["DEAL_DAMAGE"]),
        minion("SP_GUY", 2003, 2, 2, 2, &[], &["SPELLPOWER"]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "+10 DMG_SHAD\n:p=1\n:t=S\n:z=HAND\n\
         +11 SP_GUY\n:p=1\n:t=M\n:z=HAND\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n",
    );
    let q = CardQueryContext {
        side: MatchSide::Me,
        entity_id: Some(10),
        match_started_at: t.match_started_at().unwrap(),
    };
    let hl = t
        .card_related_context("DMG_SHAD", Some(&q))
        .highlight
        .expect("DEAL_DAMAGE spell should highlight SPELLPOWER minions");
    assert!(
        hl.cards.iter().any(|c| c.card_id == "SP_GUY"),
        "伤害法术应经通用机制高亮法术伤害随从：{:?}",
        hl.cards
    );
}

#[test]
fn assembled_be_270_uses_first_half_and_dual_half_merges_highlights() {
    let cards = vec![
        minion("BE_270", 131_400, 4, 4, 4, &[], &["BATTLECRY"]),
        minion("FIR_952", 116_601, 5, 5, 5, &[], &["BATTLECRY"]),
        spell("FEL_SPELL", 2101, 2, Some("FEL"), &[]),
        minion("PLAIN_M", 2102, 2, 2, 3, &[], &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    let assemble = rules().assemble().clone();
    assert_eq!(
        assemble
            .relation_override("BE_270")
            .and_then(|r| r.highlight_halves.as_deref()),
        Some(&[1][..]),
        "BE_270 应仅允许前半段贡献高亮"
    );
    assert_eq!(
        assemble
            .relation_override("FIR_952")
            .and_then(|r| r.highlight_halves.as_deref()),
        Some(&[1, 2][..]),
        "FIR_952 应允许双半段贡献高亮"
    );
    assert!(
        assemble.components.contains_key("CORE_RLK_121"),
        "CORE_RLK_121 应已登记到 assemble.json::components"
    );
    // Smoke-check assembled entity with half1=BE_270 (131400), half2=FIR_952 (116601)
    feed_script(
        &mut t,
        &mut p,
        "+10 BE_270\n:p=1\n:t=M\n:z=HAND\n:CRAFTABLE_FIRST_HALF_DBID=131400\n:CRAFTABLE_SECOND_HALF_DBID=116601\n\
         +11 FEL_SPELL\n:p=1\n:t=S\n:z=HAND\n\
         +12 PLAIN_M\n:p=1\n:t=M\n:z=HAND\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n",
    );
    let q = CardQueryContext {
        side: MatchSide::Me,
        entity_id: Some(10),
        match_started_at: t.match_started_at().unwrap(),
    };
    let ctx = t.card_related_context("BE_270", Some(&q));
    let highlight_ids = ctx.highlight_ids.as_deref().unwrap_or_default();
    assert!(
        highlight_ids.contains(&"BE_270".to_owned())
            && highlight_ids.contains(&"FIR_952".to_owned()),
        "双半拼装卡应同时收集两半的高亮来源：{:?}",
        ctx.highlight_ids
    );
}

#[test]
fn opp_deck_birth_snapshot_keeps_ex1_193_pool_after_player_draws() {
    let cards = vec![
        minion("CORE_EX1_193", 69566, 1, 1, 2, &[], &["BATTLECRY"]),
        minion("EX1_193", 59754, 1, 1, 2, &[], &["BATTLECRY"]),
        minion("MY_CARD_A", 3001, 2, 2, 3, &[], &[]),
        minion("MY_CARD_B", 3002, 4, 4, 5, &[], &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    let code = deck_code(&DecodedDeck {
        heroes: vec![637],
        cards: vec![(3001, 1), (3002, 1)],
        format: 2,
        ..DecodedDeck::default()
    });
    t.set_active_deck(&code).expect("导入我方卡组码");
    t.feed_power_events(
        &[PowerEvent::GameMeta {
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_STANDARD".into()),
            scenario_id: None,
            build_number: Some(258_741),
        }],
        false,
        true,
    );
    feed_script(
        &mut t,
        &mut p,
        "+10 MY_CARD_A\n:p=1\n:t=M\n:z=DECK\n\
         +11 MY_CARD_B\n:p=1\n:t=M\n:z=DECK\n\
         +20 CORE_EX1_193\n:p=2\n:t=M\n:z=HAND\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=2\n@3 CURRENT_PLAYER=1\n",
    );
    // Opponent plays CORE_EX1_193 and generates hidden card 21 copying from our deck.
    feed_script(
        &mut t,
        &mut p,
        ">PLAY 20 0\n@20 z=PLAY\n>POWER 20 0\n+21\n:p=2\n:z=HAND\n:CREATOR=20\n:DISPLAYED_CREATOR=20\n.\n.\n",
    );
    // Later we draw MY_CARD_A from our deck.
    feed_script(&mut t, &mut p, "@10 z=HAND\n");
    let q = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: Some(21),
        match_started_at: t.match_started_at().unwrap(),
    };
    let ctx = t.card_related_context("CORE_EX1_193", Some(&q));
    let pool = ctx
        .dynamic
        .expect("CORE_EX1_193 隐藏手牌应有建生时刻对手牌库快照池");
    let ids: Vec<&str> = pool.cards.iter().map(|c| c.card_id.as_str()).collect();
    assert!(
        ids.contains(&"MY_CARD_A") && ids.contains(&"MY_CARD_B"),
        "我方事后抽走 MY_CARD_A 不应使其从出生快照池中消失：{ids:?}"
    );
}

#[test]
fn be_150_deck_generation_discount_applies_when_drawn() {
    let cards = vec![
        minion("BE_150", 4001, 3, 3, 3, &[], &["BATTLECRY"]),
        spell("MAGE_SP", 4002, 4, Some("FIRE"), &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "+20 BE_150\n:p=2\n:t=M\n:z=HAND\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=2\n@3 CURRENT_PLAYER=1\n\
         >PLAY 20 0\n@20 z=PLAY\n>POWER 20 0\n+21\n:p=2\n:z=DECK\n:CREATOR=20\n:DISPLAYED_CREATOR=20\n.\n.\n\
         @21 z=HAND\n",
    );
    let rec = t.cs.opp_hand.get(&21).expect("21 drawn into opp hand");
    assert_eq!(
        rec.creation_cost_delta,
        Some(-2),
        "BE_150 洗入牌库顶的发现牌被抽起时应带上 -2 费用修正"
    );
}

#[test]
fn copy_links_tlc_888_excludes_self_and_be_541_links_unique_deathrattle() {
    let cards = vec![
        minion(
            "TLC_888",
            5001,
            3,
            3,
            3,
            &["ELEMENTAL", "DRAGON"],
            &["BATTLECRY"],
        ),
        minion("EL_ONE", 5002, 2, 2, 2, &["ELEMENTAL"], &[]),
        minion("BE_541", 5003, 3, 3, 3, &[], &["DEATHRATTLE"]),
        minion("DR_ONE", 5004, 2, 2, 2, &[], &["DEATHRATTLE"]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "+20 TLC_888\n:p=2\n:t=M\n:z=HAND\n:ZONE_POSITION=1\n\
         +21 EL_ONE\n:p=2\n:t=M\n:z=HAND\n:ZONE_POSITION=2\n\
         +22 TLC_888\n:p=2\n:t=M\n:z=HAND\n:ZONE_POSITION=3\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=2\n@3 CURRENT_PLAYER=1\n\
         >PLAY 22 0\n@22 z=PLAY\n>POWER 22 0\n+23\n:p=2\n:z=HAND\n:ZONE_POSITION=3\n:CREATOR=22\n:DISPLAYED_CREATOR=22\n.\n.\n",
    );
    // Hand has TLC_888 (20, excluded as self!) and EL_ONE (21) -> unique link to 21!
    let opp_vm = t.opp_vm();
    let vm20 = opp_vm
        .hand
        .iter()
        .find(|h| h.entity_id == 20)
        .expect("20 in opp hand");
    let vm21 = opp_vm
        .hand
        .iter()
        .find(|h| h.entity_id == 21)
        .expect("21 in opp hand");
    let vm23 = opp_vm
        .hand
        .iter()
        .find(|h| h.entity_id == 23)
        .expect("23 in opp hand");
    assert!(
        vm23.sequence_info.is_some() && vm23.sequence_info == vm21.sequence_info,
        "TLC_888 排除自身后唯一候选应与 21 同 sequence_info：21={:?} 23={:?}",
        vm21.sequence_info,
        vm23.sequence_info
    );
    assert_ne!(
        vm20.sequence_info, vm23.sequence_info,
        "TLC_888 不应把另一张 TLC_888 算作复制目标"
    );

    // Now test BE_541 deathrattle copy link: hand has BE_541 (24, self) + DR_ONE (25) -> unique link to 25!
    let (mut t2, mut p2) = started_tracker(vec![
        minion("BE_541", 5003, 3, 3, 3, &[], &["DEATHRATTLE"]),
        minion("DR_ONE", 5004, 2, 2, 2, &[], &["DEATHRATTLE"]),
    ]);
    feed_script(
        &mut t2,
        &mut p2,
        "+24 BE_541\n:p=2\n:t=M\n:z=HAND\n:ZONE_POSITION=1\n\
         +25 DR_ONE\n:p=2\n:t=M\n:z=HAND\n:ZONE_POSITION=2\n\
         +26 BE_541\n:p=2\n:t=M\n:z=PLAY\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=2\n@3 CURRENT_PLAYER=1\n\
         >TRIGGER 26 0\n+27\n:p=2\n:z=HAND\n:ZONE_POSITION=3\n:CREATOR=26\n:DISPLAYED_CREATOR=26\n.\n",
    );
    let opp_vm2 = t2.opp_vm();
    let vm25 = opp_vm2
        .hand
        .iter()
        .find(|h| h.entity_id == 25)
        .expect("25 in opp hand");
    let vm27 = opp_vm2
        .hand
        .iter()
        .find(|h| h.entity_id == 27)
        .expect("27 in opp hand");
    assert!(
        vm27.sequence_info.is_some() && vm27.sequence_info == vm25.sequence_info,
        "BE_541 应将复制手牌与唯一不同亡语随从 25 编入同一 sequence_info：25={:?} 27={:?}",
        vm25.sequence_info,
        vm27.sequence_info
    );
}

#[test]
fn zakajz_shifts_known_opp_hand_costs_and_twilight_medium_stamps_unknown_top_draw_zero() {
    let cards = vec![
        minion("BE_728", 6001, 7, 7, 7, &[], &["BATTLECRY"]),
        minion("OPP_M", 6002, 5, 5, 5, &[], &[]),
        spell("OPP_S", 6003, 3, None, &[]),
        minion("VAC_423", 6004, 5, 4, 5, &[], &["BATTLECRY"]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "+20 BE_728\n:p=2\n:t=M\n:z=HAND\n\
         +21 OPP_M\n:p=2\n:t=M\n:z=HAND\n\
         +22 OPP_S\n:p=2\n:t=S\n:z=HAND\n\
         +23\n:p=2\n:z=DECK\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=2\n@3 CURRENT_PLAYER=1\n\
         >PLAY 20 0\n@20 z=PLAY\n>POWER 20 0\n.\n.\n",
    );
    assert_eq!(
        t.opp_hand_cost_delta(21),
        Some(-1),
        "扎卡兹应使已知对手手牌随从 -1"
    );
    assert_eq!(
        t.opp_hand_cost_delta(22),
        Some(1),
        "扎卡兹应使已知对手手牌法术 +1"
    );

    // VAC_423 Twilight Medium hits an unknown top deck card -> next direct opp draw gets cost 0.
    t.feed_power_events(
        &[PowerEvent::SubSpellEnd {
            prefab: "ReuseFX_Shadow_DeckAE_DeckBuff_Super".to_owned(),
            source_entity_id: 24,
            source_card_id: "VAC_423".to_owned(),
            controller: 2,
            targets: Vec::new(),
            result_entity_id: None,
            aya_coin_batch: None,
            deck_draw_or_burn: false,
        }],
        false,
        true,
    );
    assert_eq!(t.cs.top_deck_zero_cost.opp, 1);
    feed_script(&mut t, &mut p, "@23 z=HAND\n");
    assert_eq!(t.cs.top_deck_zero_cost.opp, 0);
    assert_eq!(
        t.cs.entity_cost.get(&23).copied(),
        Some(0),
        "暮光灵媒未知牌库顶抽起后应标记为 0 费"
    );
}

#[test]
fn hand_stored_values_capture_sandwich_dragon_breath_torch_and_bones() {
    let cards = vec![
        spell("VAC_525t2", 7001, 2, None, &[]),
        minion("SAND_A", 7002, 3, 3, 4, &[], &[]),
        minion("SAND_B", 7003, 5, 5, 5, &[], &[]),
        minion("CATA_464", 7004, 4, 6, 4, &[], &["DEATHRATTLE"]),
        spell("CATA_464t", 7005, 2, None, &[]),
        spell("CATA_585", 7006, 3, Some("FIRE"), &[]),
        minion("TLC_252", 7007, 3, 3, 3, &[], &["BATTLECRY"]),
        spell("TLC_829t", 7008, 1, None, &[]),
        minion("VICTIM", 7009, 4, 4, 7, &[], &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "+10 SAND_A\n:p=1\n:t=M\n:z=HAND\n\
         +11 SAND_B\n:p=1\n:t=M\n:z=HAND\n\
         +12 CATA_464\n:p=1\n:t=M\n:z=PLAY\n:ATK=6\n:HEALTH=4\n\
         +13 VICTIM\n:p=1\n:t=M\n:z=PLAY\n:ATK=4\n:HEALTH=7\n\
         +14 TLC_252\n:p=1\n:t=M\n:z=HAND\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=5\n@2 CURRENT_PLAYER=1\n",
    );
    // 1) VAC_525t2 Minion Sandwich captures setaside minions in same POWER block.
    feed_script(
        &mut t,
        &mut p,
        ">POWER 99 0\n@10 z=SETASIDE\n@11 z=SETASIDE\n+15 VAC_525t2\n:p=1\n:t=S\n:z=HAND\n.\n",
    );
    let q15 = CardQueryContext {
        side: MatchSide::Me,
        entity_id: Some(15),
        match_started_at: t.match_started_at().unwrap(),
    };
    let sand = t
        .card_related_context("VAC_525t2", Some(&q15))
        .dynamic
        .expect("随从三明治应展示封存随从");
    let sand_ids: Vec<&str> = sand.cards.iter().map(|c| c.card_id.as_str()).collect();
    assert_eq!(sand_ids, ["SAND_A", "SAND_B"]);

    // 2) CATA_464 dies with 6 ATK -> CATA_464t Dragon Breath stores 6 damage.
    feed_script(
        &mut t,
        &mut p,
        ">TRIGGER 12 0\n@12 z=GRAVEYARD\n+16 CATA_464t\n:p=1\n:t=S\n:z=HAND\n:CREATOR=12\n.\n",
    );
    let q16 = CardQueryContext {
        side: MatchSide::Me,
        entity_id: Some(16),
        match_started_at: t.match_started_at().unwrap(),
    };
    assert_eq!(
        t.card_related_context("CATA_464t", Some(&q16))
            .condition_note,
        Some(hm_contract::presentation::UiText::raw("6")),
        "龙息应记录黑翼实验体阵亡时的 6 点攻击伤害"
    );

    // 3) TLC_252 destroys 4/7 VICTIM -> TLC_829t Bones stores +4/+7.
    feed_script(
        &mut t,
        &mut p,
        ">PLAY 14 13\n@14 z=PLAY\n>POWER 14 13\n@13 z=GRAVEYARD\n+17 TLC_829t\n:p=1\n:t=S\n:z=HAND\n:CREATOR=14\n.\n.\n",
    );
    let q17 = CardQueryContext {
        side: MatchSide::Me,
        entity_id: Some(17),
        match_started_at: t.match_started_at().unwrap(),
    };
    assert_eq!(
        t.card_related_context("TLC_829t", Some(&q17))
            .condition_note,
        Some(hm_contract::presentation::UiText::raw("+4/+7")),
        "骨头应记录溶解软泥怪吞噬随从的 +4/+7 增益"
    );

    // 4) CATA_585 Torch with TAG_SCRIPT_DATA_NUM_1=5 surfaces 5 damage.
    feed_script(
        &mut t,
        &mut p,
        "+18 CATA_585\n:p=1\n:t=S\n:z=HAND\n:TAG_SCRIPT_DATA_NUM_1=5\n",
    );
    let q18 = CardQueryContext {
        side: MatchSide::Me,
        entity_id: Some(18),
        match_started_at: t.match_started_at().unwrap(),
    };
    assert_eq!(
        t.card_related_context("CATA_585", Some(&q18))
            .condition_note,
        Some(hm_contract::presentation::UiText::raw("5")),
        "火炬应展示 TAG_SCRIPT_DATA_NUM_1 记录的剩余伤害"
    );
}

#[test]
fn rewind_parser_checkpoints_root_trigger_without_spurious_event() {
    let mut p = PowerLogParser::new();
    let header = ranked_header(&mut p);
    assert!(!header.is_empty());
    let events = scenario::lines(
        &mut p,
        "+50 MINION_A\n:p=1\n:t=M\n:z=PLAY\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n\
         >TRIGGER 50 0\n+51 TEMP_TOKEN\n:p=1\n:t=M\n:z=PLAY\n.\n\
         >GAME_RESET 50 0\n.\n",
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, PowerEvent::ActionCheckpoint { is_play: true, .. })),
        "根 TRIGGER 检查点不应发出伪造的 PLAY ActionCheckpoint 事件"
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, PowerEvent::ActionCheckpoint { is_play: false, .. })),
        "根 TRIGGER 检查点应发出非 PLAY 检查点供回溯状态回滚"
    );
    // After GAME_RESET on entity 50, parser should have rolled back TEMP_TOKEN entity 51.
    let after = scenario::lines(&mut p, "@51 z=GRAVEYARD\n");
    assert!(
        after
            .iter()
            .all(|e| !matches!(e, PowerEvent::Zone { card_id, .. } if card_id == "TEMP_TOKEN")),
        "GAME_RESET 后解析器应回滚掉根 TRIGGER 内创建的临时实体"
    );
}

#[test]
fn brilliant_macaw_works_for_opponent_and_secrets_rev_828_and_ex1_294_respect_gates() {
    let cards = vec![
        minion("DED_509", 8001, 3, 3, 3, &["BEAST"], &["BATTLECRY"]),
        minion("OPP_BC", 8002, 2, 2, 2, &[], &["BATTLECRY"]),
        minion("IMM_M", 8003, 2, 2, 2, &[], &[]),
        minion("SUICIDE_M", 8004, 2, 2, 2, &[], &["BATTLECRY"]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    // 1) Brilliant Macaw opponent-side oracle
    feed_script(
        &mut t,
        &mut p,
        "+20 OPP_BC\n:p=2\n:t=M\n:z=HAND\n\
         +21 DED_509\n:p=2\n:t=M\n:z=HAND\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=2\n@3 CURRENT_PLAYER=1\n\
         >PLAY 20 0\n@20 z=PLAY\n.\n",
    );
    let q_macaw = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: Some(21),
        match_started_at: t.match_started_at().unwrap(),
    };
    let macaw_pool = t
        .card_related_context("DED_509", Some(&q_macaw))
        .dynamic
        .expect("DED_509 对手侧应可查询对手上一张战吼");
    assert_eq!(macaw_pool.cards.len(), 1);
    assert_eq!(macaw_pool.cards[0].card_id, "OPP_BC");

    // 2) Secrets: REV_828 (Kidnap) not eliminated when played minion is IMMUNE,
    //    and EX1_294 (Mirror Entity) not eliminated when played minion dies inside its own battlecry.
    feed_script(
        &mut t,
        &mut p,
        "+31\n:p=2\n:t=S\n:z=SECRET\n:CLASS=ROGUE\n\
         +40 IMM_M\n:p=1\n:t=M\n:z=HAND\n:IMMUNE=1\n\
         +41 SUICIDE_M\n:p=1\n:t=M\n:z=HAND\n\
         @1 TURN=3\n@2 CURRENT_PLAYER=1\n",
    );
    // Play IMMUNE minion -> REV_828 must NOT be eliminated on Rogue secret 31.
    feed_script(&mut t, &mut p, ">PLAY 40 0\n@40 z=PLAY\n.\n");
    assert!(
        !t.cs
            .active_secrets
            .get(&31)
            .is_some_and(|set| set.contains("REV_828")),
        "免疫随从打出时绑票 REV_828 不应被排除"
    );

    // Put fresh Mage secret 30 in play, then play SUICIDE_M which dies inside its own PLAY block ->
    // EX1_294 must NOT be eliminated on Mage secret 30, while other MinionPlayed secrets (LOOT_101) settle!
    feed_script(
        &mut t,
        &mut p,
        "+30\n:p=2\n:t=S\n:z=SECRET\n:CLASS=MAGE\n\
         >PLAY 41 0\n@41 z=PLAY\n>POWER 41 0\n@41 z=GRAVEYARD\n.\n.\n\
         @1 TURN=4\n@3 CURRENT_PLAYER=1\n",
    );
    let mage_elim = t.cs.active_secrets.get(&30).expect("mage secret active");
    assert!(
        !mage_elim.contains("EX1_294"),
        "随从在战吼内自亡时镜像实体 EX1_294 不应被排除：{mage_elim:?}"
    );
    assert!(
        mage_elim.contains("LOOT_101"),
        "随从在战吼内自亡时爆炸符文 LOOT_101 等仍应正常排除：{mage_elim:?}"
    );
}
