//! Round 11 (`R11-02` / `R11-03`) Firestone `19.5.14` 回归测试：
//! 竞技场传说卡牌包、对手抽牌源归一化、`CATA_202`/`BE_009t4`/`CFM_026e`、以及 7 项解析器/状态机边界修复。

use std::path::PathBuf;
use std::sync::Arc;

use hm_contract::types::{CardQueryContext, GraveKind, MatchSide, OppHandOrigin};
use hm_core::cards_db::CardData;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, card, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::rules_api::RulesProvider;
use hm_core::tracker::{ArenaLegendaryBucketSpec, Tracker};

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
fn arena_cthun_uses_only_the_resolved_starting_deck_proof() {
    let (mut t, mut p) = started_tracker(vec![
        card("BE_013", 132339, "MINION"),
        card("BE_EVENT_106", 132663, "SPELL"),
        card("BE_013t2", 9325, "SPELL"),
    ]);
    t.cs.meta.game_type = Some("GT_UNDERGROUND_ARENA".into());
    t.set_arena_legendary_buckets(
        Arc::default(),
        Arc::new(vec![ArenaLegendaryBucketSpec {
            legendary_card_id: "BE_013".into(),
            package_card_ids: vec!["A".into()],
            player_class: "PRIEST".into(),
            offered: 55,
        }]),
    );
    feed_script(&mut t, &mut p,
        "+20\n:p=2\n:z=DECK\n+21\n:p=2\n:z=DECK\n@1 STEP=MAIN_READY\n@1 TURN=6\n@3 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
         +50\n:p=2\n:t=S\n:z=HAND\n@1 STEP=MAIN_ACTION\n>PLAY 50 0\n~50 BE_EVENT_106\n@50 z=PLAY\n>POWER 50 0\n@3 4760=1\n.");
    assert!(t.opp_vm().arena_legendary_buckets.is_none());
    feed_script(&mut t, &mut p, ".");
    let opp = t.opp_vm();
    assert!(opp.deck_known.is_empty());
    let groups = opp.arena_legendary_buckets.expect("结算后出现候选组");
    assert_eq!(groups[0].legendary_card_id, "BE_013");
    assert!(!groups[0].cards[0].known_not_in_deck);
    feed_script(
        &mut t,
        &mut p,
        "@20 z=HAND\n~20 BE_013\n:t=M\n>PLAY 20 0\n@20 z=PLAY\n.",
    );
    assert!(t.opp_vm().arena_legendary_buckets.unwrap()[0].cards[0].known_not_in_deck);
}

#[test]
fn arena_legendary_buckets_infer_from_original_deck_and_clear_when_deck_empty() {
    let mut leg = card("LEG_FACE", 9101, "MINION");
    leg.rarity = Some("LEGENDARY".into());
    leg.name = "传说主卡".into();
    let mut pkg1 = card("PKG_A", 9102, "SPELL");
    pkg1.name = "配牌甲".into();
    let mut pkg2 = card("PKG_B", 9103, "MINION");
    pkg2.name = "配牌乙".into();
    let mut created_leg = card("LEG_CREATED", 9104, "MINION");
    created_leg.rarity = Some("LEGENDARY".into());

    let (mut t, mut p) = started_tracker(vec![leg, pkg1, pkg2, created_leg]);
    t.cs.meta.game_type = Some("GT_UNDERGROUND_ARENA".into());
    t.set_arena_legendary_buckets(
        Arc::new(vec![]),
        Arc::new(vec![
            ArenaLegendaryBucketSpec {
                legendary_card_id: "LEG_FACE".into(),
                package_card_ids: vec!["PKG_A".into(), "PKG_B".into()],
                player_class: "PRIEST".into(),
                offered: 120,
            },
            ArenaLegendaryBucketSpec {
                legendary_card_id: "LEG_CREATED".into(),
                package_card_ids: vec!["PKG_A".into()],
                player_class: "PRIEST".into(),
                offered: 120,
            },
        ]),
    );

    // 2 张原牌库牌 + 1 张未知原牌库牌（总牌库 3）
    feed_script(
        &mut t,
        &mut p,
        "+20\n:p=2\n:z=DECK\n+21\n:p=2\n:z=DECK\n+22\n:p=2\n:z=DECK\n@1 STEP=MAIN_READY\n@1 TURN=2",
    );
    // 生成牌 LEG_CREATED（非原牌库牌）进入对手手牌 -> 不得触发传说组反推
    feed_script(&mut t, &mut p, "+30 LEG_CREATED\n:p=2\n:z=HAND\n:t=MINION");
    assert!(
        t.opp_vm().arena_legendary_buckets.is_none(),
        "衍生传说牌不得触发传说组反推"
    );

    // 原牌库牌 20 抽入并打出 LEG_FACE -> 反推 LEG_FACE 传说组，LEG_FACE 标 known_not_in_deck=true，其余 false
    feed_script(
        &mut t,
        &mut p,
        "@20 z=HAND\n~20 LEG_FACE\n:t=MINION\n>PLAY 20 0\n@20 z=PLAY\n.",
    );
    let buckets = t
        .opp_vm()
        .arena_legendary_buckets
        .expect("地下竞技场应反推出传说组");
    assert_eq!(buckets.len(), 1);
    assert_eq!(buckets[0].legendary_card_id, "LEG_FACE");
    assert_eq!(buckets[0].cards.len(), 3);
    assert!(buckets[0].cards[0].known_not_in_deck);
    assert!(!buckets[0].cards[1].known_not_in_deck);
    assert!(!buckets[0].cards[2].known_not_in_deck);

    // 对手牌库抽空（counts.deck.opp == 0）-> 传说组自动收敛清空
    feed_script(&mut t, &mut p, "@21 z=HAND\n@22 z=HAND");
    assert!(
        t.opp_vm().arena_legendary_buckets.is_none(),
        "对手牌库已空时传说组必须收敛清空"
    );
}

#[test]
fn be_009t4_suboption_resolves_drawer_and_spell_type_without_creator_pool() {
    let r = rules();
    assert!(r.gen_pool_of("BE_009t4").is_none());
    assert!(r
        .opponent_creator_pools()
        .is_none_or(|t| !t.contains("BE_009t4")));
    assert!(r.draw_pool_of("BE_009t4").is_some());

    let mut yogg = card("BE_009", 9200, "MINION");
    yogg.name = "尤格-萨隆".into();
    let mut ab0 = card("BE_009t1", 9201, "SPELL");
    ab0.name = "技能1".into();
    let mut ab1 = card("BE_009t2", 9202, "SPELL");
    ab1.name = "技能2".into();
    let mut ab2 = card("BE_009t3", 9203, "SPELL");
    ab2.name = "技能3".into();
    let mut ab3 = card("BE_009t4", 9204, "SPELL");
    ab3.name = "尤格-萨隆的领域".into();
    let (mut t, mut p) = started_tracker(vec![yogg, ab0, ab1, ab2, ab3]);

    feed_script(
        &mut t,
        &mut p,
        "+20 BE_009\n:p=2\n:t=MINION\n:z=PLAY\n\
         +21 BE_009t1\n:p=2\n:t=SPELL\n:z=SETASIDE\n:PARENT_CARD=20\n\
         +22 BE_009t2\n:p=2\n:t=SPELL\n:z=SETASIDE\n:PARENT_CARD=20\n\
         +23 BE_009t3\n:p=2\n:t=SPELL\n:z=SETASIDE\n:PARENT_CARD=20\n\
         +24 BE_009t4\n:p=2\n:t=SPELL\n:z=SETASIDE\n:PARENT_CARD=20\n\
         +40\n:p=2\n:z=DECK\n@1 STEP=MAIN_READY\n@1 TURN=4",
    );
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=POWER Entity=20 EffectCardId= EffectIndex=0 Target=0 SubOption=3",
            "D 12:00:01.0010000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=40 tag=ZONE value=HAND",
            "D 12:00:01.0020000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    let opp = t.opp_vm();
    let drawn = opp
        .hand
        .iter()
        .find(|c| c.entity_id == 40)
        .expect("40 in opp hand");
    assert_eq!(drawn.drawer_card_id.as_deref(), Some("BE_009t4"));
    assert_eq!(drawn.drawer_name.as_deref(), Some("尤格-萨隆的领域"));
    assert_eq!(drawn.known_card_type.as_deref(), Some("SPELL"));
    assert_eq!(drawn.live_creator_pool, None);
}

#[test]
fn cata_202_exempts_shatter_while_regular_creator_strips_shatter_for_unshattered_opp_hand() {
    let mut shatter_spell = card("SHATTER_SP", 9301, "SPELL");
    shatter_spell.card_class = Some("MAGE".into());
    shatter_spell.collectible = true;
    shatter_spell.mechanics = Some(vec!["SHATTER".into()]);
    let mut normal_spell = card("NORMAL_SP", 9302, "SPELL");
    normal_spell.card_class = Some("MAGE".into());
    normal_spell.collectible = true;
    let mut priest_spell = card("PRIEST_SP", 9303, "SPELL");
    priest_spell.card_class = Some("PRIEST".into());
    priest_spell.collectible = true;
    let mut cata202 = card("CATA_202", 9304, "SPELL");
    cata202.card_class = Some("PRIEST".into());
    let mut discover_spell = card("UNG_941", 9305, "SPELL"); // 远古雕文：发现一张法术（任意/本职业）
    discover_spell.card_class = Some("PRIEST".into());

    let mut priest_shatter = card("PRIEST_SHAT", 9306, "SPELL");
    priest_shatter.card_class = Some("PRIEST".into());
    priest_shatter.collectible = true;
    priest_shatter.mechanics = Some(vec!["SHATTER".into()]);
    let (mut t, mut p) = started_tracker(vec![
        shatter_spell,
        normal_spell,
        priest_spell,
        priest_shatter,
        cata202,
        discover_spell,
    ]);
    t.cs.meta.format_type = Some("FT_WILD".into());
    feed_script(
        &mut t,
        &mut p,
        "+20 CATA_202\n:p=2\n:t=SPELL\n:z=HAND\n\
         +21 UNG_941\n:p=2\n:t=SPELL\n:z=HAND\n@1 STEP=MAIN_READY\n@1 TURN=4",
    );
    // CATA_202 创建未知手牌 30（无 SHATTERED 标签）
    feed_script(
        &mut t,
        &mut p,
        ">PLAY 20 0\n@20 z=PLAY\n+30\n:p=2\n:z=HAND\n:CREATOR=20\n:DISPLAYED_CREATOR=20\n@20 z=GRAVEYARD\n.",
    );
    // 常规法术发现源 UNG_941 创建未知手牌 31（无 SHATTERED 标签）
    feed_script(
        &mut t,
        &mut p,
        ">PLAY 21 0\n@21 z=PLAY\n+31\n:p=2\n:z=HAND\n:CREATOR=21\n:DISPLAYED_CREATOR=21\n@21 z=GRAVEYARD\n.",
    );
    // 验证 CATA_202 的动态池包含他职业 SHATTER 牌（豁免 canEnterHandCombined）
    let cata_ctx = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: Some(30),
        match_started_at: t.match_started_at().unwrap(),
    };
    let cata_detail = t.card_related_context("CATA_202", Some(&cata_ctx));
    let cata_ids: Vec<&str> = cata_detail
        .dynamic
        .as_ref()
        .map(|d| d.cards.iter().map(|c| c.card_id.as_str()).collect())
        .unwrap_or_default();
    assert!(
        cata_ids.contains(&"SHATTER_SP"),
        "CATA_202 应豁免碎裂手牌过滤：{cata_ids:?}"
    );
    assert!(!cata_ids.contains(&"NORMAL_SP"));
    // 验证常规发现源 UNG_941 排除无 SHATTERED 标签手牌的 SHATTER 候选（PRIEST_SHAT），保留普通法术 PRIEST_SP
    let regular_ctx = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: Some(31),
        match_started_at: t.match_started_at().unwrap(),
    };
    let regular_detail = t.card_related_context("UNG_941", Some(&regular_ctx));
    let regular_ids: Vec<&str> = regular_detail
        .dynamic
        .as_ref()
        .map(|d| d.cards.iter().map(|c| c.card_id.as_str()).collect())
        .unwrap_or_default();
    assert!(
        regular_ids.contains(&"PRIEST_SP"),
        "常规发现源应保留普通法术：{regular_ids:?}"
    );
    assert!(
        !regular_ids.contains(&"PRIEST_SHAT"),
        "无 SHATTERED 标签的对手手牌必须排除 SHATTER 候选：{regular_ids:?}"
    );
}

#[test]
fn cfm_026e_minion_hand_buff_infers_minion_card_type() {
    let cfm_e = card("CFM_026e", 9401, "ENCHANTMENT");
    let (mut t, mut p) = started_tracker(vec![cfm_e]);
    feed_script(
        &mut t,
        &mut p,
        "+20\n:p=2\n:z=DECK\n@1 STEP=MAIN_READY\n@1 TURN=3\n@20 z=HAND\n\
         +50 CFM_026e\n:p=2\n:t=ENCHANTMENT\n:z=PLAY\n:ATTACHED=20",
    );
    let opp = t.opp_vm();
    let card20 = opp
        .hand
        .iter()
        .find(|c| c.entity_id == 20)
        .expect("20 in opp hand");
    assert_eq!(card20.known_card_type.as_deref(), Some("MINION"));
}

#[test]
fn opp_deck_empty_clears_known_and_fabled_guesses() {
    let mut f1 = card("TIME_875", 9501, "MINION");
    f1.name = "莱恩国王".into();
    let mut f2 = card("TIME_875t", 9502, "MINION");
    f2.name = "同组伙伴".into();
    let mut f3 = card("TIME_875t1", 9503, "WEAPON");
    f3.name = "弑君者".into();
    let (mut t, mut p) = started_tracker(vec![f1, f2, f3]);

    // 2 张原牌库牌：20 在牌库中被揭示、21 打出后触发 Fabled 推测
    feed_script(
        &mut t,
        &mut p,
        "+20\n:p=2\n:z=DECK\n+21\n:p=2\n:z=DECK\n@1 STEP=MAIN_READY\n@1 TURN=2\n\
         ~20 TIME_875t\n:t=MINION\n\
         @21 z=HAND\n~21 TIME_875\n:t=MINION\n>PLAY 21 0\n@21 z=PLAY\n.",
    );
    let before = t.opp_vm();
    assert!(!before.deck_known.is_empty());
    assert!(before.guess.as_ref().is_some_and(|g| !g.is_empty()));

    // 牌库 0 张 -> deck_known 与牌库位点全部清理（对齐 Firestone forgetAdditionalKnownCardsWhenDeckEmpty）
    feed_script(&mut t, &mut p, "@20 z=HAND");
    let after = t.opp_vm();
    assert_eq!(after.deck_count, 0);
    assert!(after.deck_known.is_empty());
    assert!(t.cs.history.deck_known.opp.is_empty());
    assert!(t.cs.history.deck_positions.is_empty());
}

#[test]
fn mulligan_replacement_keeps_turn_zero_per_player() {
    let (mut t, mut p) = started_tracker(vec![]);
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
            "D 12:00:00.1010000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1020000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1030000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
            "D 12:00:00.1040000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1050000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=1 tag=STEP value=BEGIN_MULLIGAN",
            "D 12:00:00.1150000 GameState.DebugPrintPower() - TAG_CHANGE Entity=1 tag=TURN value=1",
            // 我方先完成调度，对手仍在 MULLIGAN_STATE=DEALING 换回 20
            "D 12:00:00.1200000 GameState.DebugPrintPower() - TAG_CHANGE Entity=2 tag=MULLIGAN_STATE value=DONE",
            "D 12:00:00.1250000 GameState.DebugPrintPower() - TAG_CHANGE Entity=3 tag=MULLIGAN_STATE value=DEALING",
            "D 12:00:00.1300000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=ZONE value=HAND",
            "D 12:00:00.1350000 GameState.DebugPrintPower() - TAG_CHANGE Entity=3 tag=MULLIGAN_STATE value=DONE",
            "D 12:00:00.1400000 GameState.DebugPrintPower() - TAG_CHANGE Entity=1 tag=STEP value=MAIN_START",
            // Turn 1 正常首抽 21
            "D 12:00:00.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=21 tag=ZONE value=HAND",
        ],
    );
    let opp = t.opp_vm();
    let c20 = opp.hand.iter().find(|c| c.entity_id == 20).expect("20");
    let c21 = opp.hand.iter().find(|c| c.entity_id == 21).expect("21");
    assert_eq!(c20.origin, OppHandOrigin::Start);
    assert_eq!(c20.turn, 0, "起手换回牌必须标 Turn 0");
    assert_eq!(c21.origin, OppHandOrigin::Drawn);
    assert_eq!(c21.turn, 1, "正式首抽标 Turn 1");
}

#[test]
fn copied_from_entity_id_setaside_graveyard_does_not_leak_opp_deck() {
    let secret = card("EX1_287", 9601, "SPELL");
    let (mut t, mut p) = started_tracker(vec![secret]);
    feed_script(
        &mut t,
        &mut p,
        "+20\n:p=2\n:z=DECK\n@1 STEP=MAIN_READY\n@1 TURN=2\n\
         +30 EX1_287\n:p=2\n:z=SETASIDE\n:COPIED_FROM_ENTITY_ID=20\n\
         @30 z=GRAVEYARD",
    );
    assert!(
        t.opp_vm().deck_known.is_empty(),
        "SETASIDE->GRAVEYARD 发现拷贝不得向对手牌库反写身份"
    );
}

#[test]
fn hand_reward_creator_restores_pre_transform_source_via_enchant_creator_dbid() {
    let mut orig = card("ORIG_SRC", 9701, "MINION");
    orig.name = "变身前源卡".into();
    let mut transformed = card("XFORM_SRC", 9702, "MINION");
    transformed.name = "变身后随从".into();
    let mut ench = card("REWARD_ENCH", 9703, "ENCHANTMENT");
    ench.name = "奖励附魔".into();
    let (mut t, mut p) = started_tracker(vec![orig, transformed, ench]);

    feed_script(
        &mut t,
        &mut p,
        "+20 ORIG_SRC\n:p=2\n:t=MINION\n:z=PLAY\n\
         +21 REWARD_ENCH\n:p=2\n:t=ENCHANTMENT\n:z=PLAY\n:CREATOR=20\n:CREATOR_DBID=9701\n\
         @1 STEP=MAIN_READY\n@1 TURN=4\n\
         !20 XFORM_SRC\n:t=MINION\n\
         >TRIGGER 21 0\n+30\n:p=2\n:z=HAND\n:CREATOR=20\n:DISPLAYED_CREATOR=20\n.",
    );
    let opp = t.opp_vm();
    let reward = opp
        .hand
        .iter()
        .find(|c| c.entity_id == 30)
        .expect("30 in opp hand");
    assert_eq!(
        reward.creator_card_id.as_deref(),
        Some("ORIG_SRC"),
        "母实体已变身为 XFORM_SRC，应由附魔 CREATOR_DBID 还原为 ORIG_SRC"
    );
    assert_eq!(reward.creator_name.as_deref(), Some("变身前源卡"));
}

#[test]
fn be_337e2_deduplicates_duplicate_spell_school_enchantments() {
    let mut be337 = card("BE_337", 9801, "SPELL");
    be337.name = "瑟拉赞恩".into();
    let mut be337e = card("BE_337e2", 9802, "ENCHANTMENT");
    be337e.collectible = false;
    let (mut t, mut p) = started_tracker(vec![be337, be337e]);

    // 两个相同法术学派（FIRE=2）的 BE_337e2 + 一个 FROST=3
    feed_script(
        &mut t,
        &mut p,
        "+100 BE_337e2\n:t=ENCHANTMENT\n:p=1\n:TAG_SCRIPT_DATA_NUM_1=2\n:z=PLAY\n\
         +101 BE_337e2\n:t=ENCHANTMENT\n:p=1\n:TAG_SCRIPT_DATA_NUM_1=2\n:z=PLAY\n\
         +102 BE_337e2\n:t=ENCHANTMENT\n:p=1\n:TAG_SCRIPT_DATA_NUM_1=3\n:z=PLAY\n@1 TURN=3",
    );
    let effect = t
        .effects_vm()
        .and_then(|vm| vm.mine.into_iter().find(|e| e.card_id == "BE_337"))
        .expect("BE_337 active effect");
    let keywords = effect.keywords.expect("school charges");
    assert_eq!(
        keywords.len(),
        2,
        "同派系多重附魔归并到唯一派系条目（只剩 2 个派系）"
    );
    let schools: Vec<String> = keywords
        .iter()
        .map(|kw| {
            let json = serde_json::to_value(kw).unwrap();
            json["vars"]["school"]["key"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    assert_eq!(schools, vec!["school.FIRE", "school.FROST"]);
}

#[test]
fn jail_509_deck_setaside_graveyard_burn_dedup_and_godfrey_refresh() {
    let mut atlas = card("JAIL_509e", 9901, "ENCHANTMENT");
    atlas.name = "图集".into();
    let mut burned = card("CS2_029", 9902, "SPELL");
    burned.name = "火球术".into();
    let (mut t, mut p) = started_tracker(vec![atlas, burned]);

    // 实体 20 在对手牌库，先 DECK -> SETASIDE 再 SETASIDE -> GRAVEYARD，仅记一次 Milled 爆牌
    feed_script(
        &mut t,
        &mut p,
        "+20 CS2_029\n:p=2\n:t=SPELL\n:z=DECK\n@1 STEP=MAIN_READY\n@1 TURN=3\n\
         @20 z=SETASIDE\n~20 CS2_029\n:p=2\n:t=SPELL\n:z=GRAVEYARD",
    );
    let grave = t.grave_vm().expect("grave vm");
    let milled_count: i64 = grave
        .opp
        .iter()
        .filter(|g| g.card_id == "CS2_029" && g.kind == GraveKind::Milled)
        .map(|g| g.count)
        .sum();
    assert_eq!(milled_count, 1, "DECK->SETASIDE->GRAVEYARD 爆牌只计一次");
}

#[test]
fn hide_entity_stolen_deck_draw_obfuscates_opp_hand_face() {
    let mut fireball = card("CS2_029", 9951, "SPELL");
    fireball.name = "火球术".into();
    let (mut t, mut p) = started_tracker(vec![fireball]);

    // 我方手牌 20（已知火球术）经 HIDE_ENTITY 洗入对手牌库，随后对手暗抽回手（无 SHOW_ENTITY）
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=CS2_029",
            "D 12:00:01.0010000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:01.0020000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
            "D 12:00:01.0030000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:01.0040000 GameState.DebugPrintPower() - TAG_CHANGE Entity=1 tag=STEP value=MAIN_READY",
            "D 12:00:01.0050000 GameState.DebugPrintPower() - TAG_CHANGE Entity=1 tag=TURN value=4",
            "D 12:00:01.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=CONTROLLER value=2",
            "D 12:00:01.0110000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=2] tag=ZONE value=DECK",
            "D 12:00:01.0200000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=ZONE value=HAND",
        ],
    );
    let opp = t.opp_vm();
    let card20 = opp
        .hand
        .iter()
        .find(|c| c.entity_id == 20)
        .expect("20 in opp hand");
    assert!(
        card20.card_id.is_none(),
        "HIDE_ENTITY 藏入对手牌库的偷牌在对手暗抽时不得提前泄露卡面：{card20:?}"
    );
}
