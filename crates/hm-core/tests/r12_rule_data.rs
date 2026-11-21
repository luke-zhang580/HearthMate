//! 生成池手写规则的逐条断言，取材依据为 Firestone 19.3.2 的卡牌服务实现。
//! 涉及规则与卡牌语义见 card-support-questions.md Q8。
//!
//! 规则表用仓库里的真表（`data/rules`），卡库用最小替身（只收可收藏牌、按过滤器真算），所以断言的是
//! 「这条规则在这些形状的牌上选中哪些」，不是生产卡库的实际张数。本地玩家是法师，对手是牧师。

use hm_core::cards_db::{CardData, CardPoolFormat};
use hm_core::events::PowerEvent;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, pool_cards, run};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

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

fn card(id: &str, dbf: i64, cost: i64, card_type: &str, klass: &str) -> CardData {
    CardData {
        name: id.into(),
        cost,
        card_class: Some(klass.into()),
        ..hm_core::test_support::scenario::card(id, dbf, card_type)
    }
}

fn token(id: &str, dbf: i64, cost: i64, card_type: &str, klass: &str) -> CardData {
    CardData {
        collectible: false,
        ..card(id, dbf, cost, card_type, klass)
    }
}

fn with_mechanic(mut c: CardData, m: &str) -> CardData {
    c.mechanics = Some(vec![m.into()]);
    c
}

fn with_race(mut c: CardData, race: &str) -> CardData {
    c.races = Some(vec![race.into()]);
    c
}

fn with_school(mut c: CardData, school: &str) -> CardData {
    c.spell_school = Some(school.into());
    c
}

fn with_rarity(mut c: CardData, rarity: &str) -> CardData {
    c.rarity = Some(rarity.into());
    c
}

fn cards() -> Vec<CardData> {
    let mut v = vec![
        card("HERO_08", 637, 0, "HERO", "MAGE"),
        card("HERO_09", 813, 0, "HERO", "PRIEST"),
        // 查询卡（可收藏的那些本身也在收藏池里，断言时按形状算进去）
        card("CATA_616", 1001, 9, "MINION", "NEUTRAL"),
        card("EDR_812", 1002, 3, "WEAPON", "DEATHKNIGHT"),
        card("TIME_714", 1003, 6, "MINION", "WARRIOR"),
        card("BE_588", 1004, 5, "MINION", "HUNTER"),
        card("BE_781", 1005, 7, "MINION", "DEATHKNIGHT"),
        card("ETC_111", 1006, 4, "MINION", "NEUTRAL"),
        card("JAIL_448", 1007, 5, "MINION", "PRIEST"),
        card("JAIL_851", 1008, 3, "MINION", "NEUTRAL"),
        card("JAIL_986", 1009, 3, "MINION", "NEUTRAL"),
        card("WON_145", 1010, 8, "MINION", "NEUTRAL"),
        token("CAP_002e", 1011, 0, "ENCHANTMENT", "ROGUE"),
        token("EDR_449p", 1012, 2, "HERO_POWER", "PRIEST"),
        token("EDR_463b", 1013, 2, "SPELL", "PRIEST"),
        token("END_000p", 1014, 2, "HERO_POWER", "ROGUE"),
        token("JAIL_201b", 1015, 1, "SPELL", "DRUID"),
        token("JAIL_504t3", 1016, 0, "SPELL", "ROGUE"),
        token("JAIL_504t5", 1017, 0, "SPELL", "NEUTRAL"),
        token("TIME_038t1", 1018, 8, "MINION", "NEUTRAL"),
        token("TIME_211t1", 1019, 4, "LOCATION", "DRUID"),
        token("TIME_211t1t", 1024, 4, "LOCATION", "DRUID"),
        token("TLC_900e", 1020, 0, "ENCHANTMENT", "DEMONHUNTER"),
        token("EDR_271t", 1021, 1, "MINION", "DRUID"),
        token("TIME_436t2", 1022, 4, "LOCATION", "PRIEST"),
        token("TIME_EVENT_999t", 1023, 1, "SPELL", "NEUTRAL"),
        // 固定身份的 token
        token("GAME_005", 1101, 0, "SPELL", "NEUTRAL"),
        token("JAIL_504t3p", 1102, 1, "SPELL", "NEUTRAL"),
        // 池里的牌：各职业 / 类型 / 费用 / 稀有度 / 机制 / 学派 / 种族各一两张
        card("M_MAGE_2", 2001, 2, "MINION", "MAGE"),
        card("M_NEU_2", 2002, 2, "MINION", "NEUTRAL"),
        card("M_PRIEST_2", 2003, 2, "MINION", "PRIEST"),
        with_rarity(card("M_LEG_NEU", 2004, 7, "MINION", "NEUTRAL"), "LEGENDARY"),
        with_rarity(
            card("M_LEG_WARLOCK", 2005, 6, "MINION", "WARLOCK"),
            "LEGENDARY",
        ),
        with_mechanic(card("M_STEALTH_MAGE", 2006, 3, "MINION", "MAGE"), "STEALTH"),
        with_mechanic(
            card("M_STEALTH_ROGUE", 2007, 3, "MINION", "ROGUE"),
            "STEALTH",
        ),
        with_race(
            card("M_DRAGON_5_NEU", 2008, 5, "MINION", "NEUTRAL"),
            "DRAGON",
        ),
        with_race(
            card("M_DRAGON_4_NEU", 2009, 4, "MINION", "NEUTRAL"),
            "DRAGON",
        ),
        with_race(
            card("M_DRAGON_9_PRIEST", 2010, 9, "MINION", "PRIEST"),
            "DRAGON",
        ),
        card("S_MAGE_3", 2101, 3, "SPELL", "MAGE"),
        card("S_NEU_1", 2102, 1, "SPELL", "NEUTRAL"),
        card("S_PRIEST_5", 2103, 5, "SPELL", "PRIEST"),
        card("S_PRIEST_7", 2104, 7, "SPELL", "PRIEST"),
        with_school(card("S_FEL_DH", 2105, 2, "SPELL", "DEMONHUNTER"), "FEL"),
        with_school(card("S_FEL_NEU", 2106, 4, "SPELL", "NEUTRAL"), "FEL"),
        with_school(card("S_NATURE_DRUID", 2107, 2, "SPELL", "DRUID"), "NATURE"),
        with_school(card("S_NATURE_MAGE", 2108, 6, "SPELL", "MAGE"), "NATURE"),
        card("W_DRUID_3", 2201, 3, "WEAPON", "DRUID"),
        card("L_DRUID_2", 2202, 2, "LOCATION", "DRUID"),
        card("M_DRUID_4", 2203, 4, "MINION", "DRUID"),
        // 米米尔隆观测名单里的两张，和一张不在名单里的科技牌
        card("EX1_085", 2301, 3, "MINION", "NEUTRAL"),
        card("REV_946", 2302, 5, "MINION", "NEUTRAL"),
        card("EX1_006", 2303, 2, "MINION", "NEUTRAL"),
    ];
    for i in 1..=19 {
        v.push(token(
            &format!("BE_781t{i}"),
            3000 + i,
            7,
            "MINION",
            "DEATHKNIGHT",
        ));
    }
    v
}

/// 替身卡库里全部可收藏法术（商品卖家 / 永恒之井的「任意职业法术」池）。
const ALL_SPELLS: [&str; 8] = [
    "S_MAGE_3",
    "S_NEU_1",
    "S_PRIEST_5",
    "S_PRIEST_7",
    "S_FEL_DH",
    "S_FEL_NEU",
    "S_NATURE_DRUID",
    "S_NATURE_MAGE",
];

fn tracker() -> Tracker {
    tracker_with([])
}

/// 替身卡库 = [`cards`] + `extra`（个别用例要多几张特定形状的牌，不动共用夹具）。
fn tracker_with(extra: impl IntoIterator<Item = CardData>) -> Tracker {
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(cards().into_iter().chain(extra))
    };
    let mut t = Tracker::new(Box::new(db)).with_rules(Box::new(repo_rules()));
    scenario::reset(&mut t);
    t.cs.heroes.insert(1, "HERO_08".into());
    t.cs.heroes.insert(2, "HERO_09".into());
    t
}

fn ids(t: &Tracker, query: &str) -> Option<Vec<String>> {
    pool_cards(t, query).map(|cards| {
        let mut ids: Vec<String> = cards.into_iter().map(|c| c.card_id).collect();
        ids.sort();
        ids
    })
}

fn want(list: &[&str]) -> Option<Vec<String>> {
    let mut v: Vec<String> = list.iter().map(|s| (*s).to_owned()).collect();
    v.sort();
    Some(v)
}

#[test]
fn dark_gift_keeps_the_servers_selectable_entity_in_both_log_formats() {
    for (listed, link, paired) in [
        (322, "@322 4865=325\n@322 3880=1", true),
        (322, "@322 HAS_DARK_GIFT=325", true),
        (325, "@325 TAG_SCRIPT_DATA_ENT_1=322", true),
        (322, "@322 HAS_DARK_GIFT=1", false),
        (
            322,
            "@322 DARK_GIFT_ENTITY=325\n@322 HAS_DARK_GIFT=326",
            false,
        ),
    ] {
        let mut t = tracker();
        let mut parser = hm_core::log::power::PowerLogParser::new();
        t.feed_power_events(&scenario::ranked_header(&mut parser), false, true);
        scenario::power(
            &mut parser,
            &mut t,
            &format!(
                "+321 EDR_102t\n:t=S\n:p=1\n:z=SETASIDE\n\
             +322 CORE_ULD_723\n:t=M\n:p=1\n:z=SETASIDE\n:CREATOR=321\n\
             +325 EDR_100t5\n:t=S\n:p=1\n:z=SETASIDE\n:CREATOR=321\n:IS_NIGHTMARE_BONUS=1\n{link}"
            ),
            1,
        );
        let mut events = Vec::new();
        for line in [
            "id=19 Player=Alice#111 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
            "Source=321",
            &format!("Entities[0]={listed}"),
        ] {
            scenario::parse(&mut parser, &mut events, "EntityChoices", line);
        }
        let option = events
            .iter()
            .rev()
            .find_map(|event| match event {
                PowerEvent::Discover { cards, .. } => cards.first(),
                _ => None,
            })
            .expect("public choice");
        assert_eq!(option.entity_id, listed);
        t.feed_power_events(&events, false, true);
        let view = t.discover_vm().expect("local offer");
        let row = &view.cards[0];
        assert_eq!((row.entity_id, row.card_id.as_str()), (322, "CORE_ULD_723"));
        let gift = row
            .dark_gift
            .as_ref()
            .map(|gift| (gift.entity_id, gift.card_id.as_str()));
        assert_eq!(gift, paired.then_some((325, "EDR_100t5")));
    }
}

#[test]
fn played_choice_uses_the_numbered_option_for_that_hand_entity() {
    use hm_contract::types::{CardQueryContext, MatchSide};
    let mut tracker = tracker_with([
        card("DAL_350", 99020, 1, "SPELL", "DRUID"),
        token("DAL_350a", 99021, 1, "SPELL", "DRUID"),
        token("DAL_350b", 99022, 1, "SPELL", "DRUID"),
    ]);
    let mut parser = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut parser) {
        tracker.on_power(&event);
    }
    scenario::power(&mut parser, &mut tracker,
        "@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n+90 DAL_350\n:p=2\n:t=S\n:z=HAND\n:443=1\n+91 DAL_350a\n:p=2\n:t=S\n:z=SETASIDE\n:PARENT_CARD=90\n+92 DAL_350b\n:p=2\n:t=S\n:z=SETASIDE\n:PARENT_CARD=90\n@1 STEP=MAIN_ACTION", 1);
    let mut ev = Vec::new();
    for line in [
        "id=12",
        "option 1 type=POWER mainEntity=90 error=NONE errorParam=",
        "subOption 0 entity=92 error=NONE errorParam=",
        "subOption 1 entity=91 error=NONE errorParam=",
    ] {
        scenario::parse(&mut parser, &mut ev, "Options", line);
    }
    tracker.feed_power_events(&ev, false, false);
    scenario::power(
        &mut parser,
        &mut tracker,
        ">PLAY 90 0 0\n@90 z=PLAY\n>POWER 90 0\n.\n@90 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION",
        1,
    );
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let choice = tracker
        .opponent_row_details("DAL_350", Some(&query))
        .played_choice
        .unwrap();
    assert_eq!(choice.card_id, "DAL_350b");
    scenario::power(
        &mut parser,
        &mut tracker,
        "@90 z=HAND\n>PLAY 90 0 0\n@90 z=PLAY\n@90 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(tracker
        .opponent_row_details("DAL_350", Some(&query))
        .played_choice
        .is_none());
}

#[test]
fn opponent_choose_one_pool_follows_the_latest_play_option() {
    use hm_contract::types::{CardQueryContext, MatchSide};

    let mut tracker = tracker_with([
        card("JAIL_201", 99001, 0, "SPELL", "DRUID"),
        card("TTN_955", 99002, 2, "SPELL", "DRUID"),
    ]);
    let mut parser = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut parser) {
        tracker.on_power(&event);
    }
    scenario::power(
        &mut parser,
        &mut tracker,
        "@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1",
        1,
    );
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    for (index, (source, option, triggered)) in [
        ("JAIL_201", 1, true),
        ("JAIL_201", 0, false),
        ("TTN_955", 0, true),
        ("TTN_955", 1, false),
        ("TTN_955", -1, false),
    ]
    .into_iter()
    .enumerate()
    {
        let id = 90 + index;
        let play = format!("+{id} {source}\n:p=2\n:t=S\n:z=HAND\n>PLAY {id} 0 {option}\n@{id} z=PLAY\n>POWER {id} 0\n.\n@{id} z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION");
        scenario::power(&mut parser, &mut tracker, &play, 1);
        let row = tracker.opponent_row_details(source, Some(&query));
        assert_eq!(
            row.dynamic.is_some_and(|pool| !pool.cards.is_empty()),
            triggered,
            "{source} option {option}"
        );
        assert!(tracker
            .dynamic_related_for(source, MatchSide::Me, None)
            .is_some());
    }
}

#[test]
fn alarashi_changes_only_the_hand_entities_transformed_in_its_battlecry() {
    use hm_contract::types::{CardQueryContext, MatchSide};
    let mut t = tracker_with([
        card("EDR_493", 115928, 5, "MINION", "DEMONHUNTER"),
        card("EX1_310", 631, 5, "MINION", "WARLOCK"),
    ]);
    let mut parser = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut parser) {
        t.on_power(&event);
    }
    let setup = "+90 EDR_493\n:p=2\n:t=M\n:z=HAND\n+91 CS2_182\n:p=2\n:t=M\n:z=PLAY\n+70\n:p=2\n:z=DECK\n+71\n:p=2\n:z=DECK\n+72\n:p=2\n:z=DECK\n@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n@70 z=HAND\n@71 z=HAND\n@72 z=HAND";
    scenario::power(&mut parser, &mut t, setup, 1);
    scenario::power(&mut parser, &mut t,
        "@71 COST=2\n>PLAY 90 0\n@90 z=PLAY\n>POWER 90 0\n!70 \n!71 EX1_310\n~71 EX1_310\n>TRIGGER 91 0\n!72 \n.\n.\n.\n@1 STEP=MAIN_ACTION", 1);
    let hand = t.opp_vm().hand;
    for (entity, source) in [(70, Some("EDR_493")), (71, Some("EDR_493")), (72, None)] {
        let slot = hand.iter().find(|card| card.entity_id == entity).unwrap();
        assert_eq!(slot.shifting_source_card_id.as_deref(), source);
        assert!(slot.card_id.is_none());
    }
    let row = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: t.match_started_at().unwrap(),
    };
    assert!(t
        .opponent_row_details("EDR_493", Some(&row))
        .played_reveals
        .is_empty());
    scenario::power(
        &mut parser,
        &mut t,
        ">TRIGGER 91 0\n!70 \n.\n~71 EX1_310\n@1 STEP=MAIN_ACTION",
        1,
    );
    let hand = t.opp_vm().hand;
    assert!(hand
        .iter()
        .all(|slot| slot.shifting_source_card_id.is_none()));
    assert_eq!(
        hand.iter()
            .find(|slot| slot.entity_id == 71)
            .unwrap()
            .card_id
            .as_deref(),
        Some("EX1_310")
    );
    let revealed = t.opponent_row_details("EDR_493", Some(&row)).played_reveals;
    assert_eq!(revealed.len(), 1);
    assert_eq!(revealed[0].card_id, "EX1_310");
    assert_eq!(revealed[0].retained_cost, Some(2));
}

#[test]
fn alarashi_own_hand_shows_each_retained_cost_and_later_cost_changes() {
    let mut t = tracker_with([
        card("EDR_493", 115928, 5, "MINION", "DEMONHUNTER"),
        card("EDR_780", 115174, 3, "MINION", "NEUTRAL"),
        card("SC_023", 113673, 2, "MINION", "WARLOCK"),
        card("EDR_421", 113606, 10, "MINION", "DEMONHUNTER"),
        card("TOY_914", 104854, 8, "MINION", "WARLOCK"),
    ]);
    let mut parser = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut parser) {
        t.on_power(&event);
    }
    scenario::power(&mut parser, &mut t,
        "+90 EDR_493\n:p=1\n:t=M\n:z=HAND\n+70 EDR_780\n:p=1\n:t=M\n:z=HAND\n+71 SC_023\n:p=1\n:t=M\n:z=HAND\n@1 STEP=MAIN_READY\n@1 TURN=4\n@2 CURRENT_PLAYER=1\n@70 COST=1\n@70 ATK=2\n@71 COST=2\n@71 ATK=2\n>PLAY 90 0\n@90 z=PLAY\n>POWER 90 0\nTRANSFORMING_ENTITY - Id=70 CardID=EDR_421\n!71 TOY_914\n:COST=2\n:ATK=2\n.\n.\n@1 STEP=MAIN_ACTION", 1);
    let row = |t: &Tracker, id| {
        t.deck_vm()
            .unwrap()
            .hand
            .unwrap()
            .into_iter()
            .find(|row| row.entity_id == id)
            .unwrap()
    };
    for (id, face, cost, printed) in [(70, "EDR_421", 1, 10), (71, "TOY_914", 2, 8)] {
        let entry = row(&t, id);
        assert_eq!(
            (entry.card_id.as_str(), entry.cost, entry.base_cost),
            (face, Some(cost), Some(printed))
        );
        assert_eq!(t.cs.hand_attack.get(&id), Some(&2));
    }
    scenario::power(&mut parser, &mut t, "@70 COST=0\n@1 STEP=MAIN_ACTION", 1);
    assert_eq!(row(&t, 70).cost, Some(0));
    assert_eq!(row(&t, 71).cost, Some(2));
}

#[test]
fn alarashi_records_public_hand_exits_without_requiring_a_play() {
    use hm_contract::types::{CardQueryContext, MatchSide};
    let mut t = tracker_with([
        card("EDR_493", 115928, 5, "MINION", "DEMONHUNTER"),
        card("EDR_421", 113606, 10, "MINION", "DEMONHUNTER"),
        card("TOY_914", 104854, 8, "MINION", "WARLOCK"),
    ]);
    let mut p = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut p) {
        t.on_power(&event);
    }
    scenario::power(
        &mut p,
        &mut t,
        "+90 EDR_493\n:p=2\n:t=M\n:z=HAND\n@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1",
        1,
    );
    for id in 70..74 {
        scenario::power(
            &mut p,
            &mut t,
            &format!("+{id}\n:p=2\n:z=DECK\n@{id} z=HAND"),
            1,
        );
    }
    scenario::power(&mut p, &mut t,
        "@70 COST=1\n@71 COST=2\n>PLAY 90 0\n@90 z=PLAY\n>POWER 90 0\n!70 \n!71 \n!72 \n!73 \n.\n.\n@1 STEP=MAIN_ACTION", 1);
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: t.match_started_at().unwrap(),
    };
    let results = |t: &Tracker| {
        t.opponent_row_details("EDR_493", Some(&query))
            .played_reveals
    };
    scenario::power(&mut p, &mut t,
        "TAG_CHANGE Entity=[entityName=hidden id=72 zone=HAND zonePos=3 cardId=EDR_421 player=2] tag=ZONE value=DECK\n@73 z=GRAVEYARD\n@1 STEP=MAIN_ACTION", 1);
    assert!(results(&t).is_empty());
    scenario::power(&mut p, &mut t,
        "TAG_CHANGE Entity=[entityName=discard id=70 zone=HAND zonePos=1 cardId=EDR_421 player=2] tag=ZONE value=GRAVEYARD\nTAG_CHANGE Entity=[entityName=summon id=71 zone=HAND zonePos=2 cardId=TOY_914 player=2] tag=ZONE value=PLAY\n@1 STEP=MAIN_ACTION", 1);
    let found: Vec<_> = results(&t)
        .into_iter()
        .map(|card| (card.card_id, card.retained_cost))
        .collect();
    assert_eq!(
        found,
        [("EDR_421".into(), Some(1)), ("TOY_914".into(), Some(2))]
    );
    assert!(t
        .opp_vm()
        .played
        .iter()
        .all(|row| !matches!(row.card_id.as_str(), "EDR_421" | "TOY_914")));
}

#[test]
fn sethekk_trigger_products_stay_separate_from_the_spell_cast_on_it() {
    use hm_contract::types::{CardQueryContext, MatchSide};
    let mut wave = card("SCH_250", 59083, 1, "SPELL", "PALADIN");
    wave.classes = Some(vec!["PALADIN".into(), "PRIEST".into()]);
    let mut tracker = tracker_with([
        card("BT_254", 56603, 2, "MINION", "PRIEST"),
        card("CS1_130", 279, 1, "SPELL", "PRIEST"),
        card("BT_252", 56595, 1, "SPELL", "PRIEST"),
        card("BT_198", 57160, 7, "SPELL", "PRIEST"),
        card("LEG_CS3_028", 130585, 2, "SPELL", "PRIEST"),
        wave,
    ]);
    let mut parser = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut parser) {
        tracker.on_power(&event);
    }
    tracker.on_power(&PowerEvent::GameMeta {
        build_number: Some(256589),
        game_type: Some("GT_RANKED".into()),
        format_type: None,
        scenario_id: None,
    });
    scenario::power(&mut parser, &mut tracker,
        "+5 HERO_09\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=5\n@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n+45 BT_254\n:t=M\n:p=2\n:z=HAND\n>PLAY 45 0\n@45 z=PLAY\n.\n+50 CS1_130\n:t=S\n:p=2\n:z=HAND\n+51 BT_252\n:t=S\n:p=2\n:z=HAND\n+70 CS2_182\n:t=M\n:p=1\n:z=PLAY", 1);
    scenario::power(&mut parser, &mut tracker,
        ">PLAY 50 70\n@50 z=PLAY\n>TRIGGER 45 0\n+80\n:p=2\n:z=HAND\n@80 DISPLAYED_CREATOR=45\n.\n.\n>PLAY 51 45\n@51 z=PLAY\n>POWER 51 45\n+81 BT_198\n:p=2\n:t=S\n:CREATOR=51\n:z=HAND\n.\n>TRIGGER 45 0\n+82\n:p=2\n:z=HAND\n@82 DISPLAYED_CREATOR=45\n.\n.\n@1 STEP=MAIN_ACTION", 1);
    let q = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let results = |t: &Tracker| t.opponent_row_details("BT_254", Some(&q)).trigger_reveals;
    assert!(results(&tracker).is_empty());
    for (entity, face) in [(80, "LEG_CS3_028"), (82, "SCH_250")] {
        scenario::power(&mut parser, &mut tracker,
            &format!("~{entity} {face}\n:p=2\n:z=HAND\n:CREATOR=45\n:DISPLAYED_CREATOR=45\n@{entity} z=GRAVEYARD"), 1);
        if entity == 80 {
            assert_eq!(results(&tracker)[0].card_id, face);
            assert!(tracker
                .opponent_row_details("BT_254", Some(&q))
                .dynamic
                .is_none());
            tracker.on_power(&PowerEvent::GameMeta {
                build_number: Some(256589),
                game_type: Some("GT_RANKED".into()),
                format_type: Some("FT_WILD".into()),
                scenario_id: None,
            });
        }
    }
    assert_eq!(
        results(&tracker)
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["LEG_CS3_028", "SCH_250"]
    );
    assert!(tracker
        .opp_vm()
        .played
        .iter()
        .all(|row| row.card_id != "BT_198" && row.card_id != "SCH_250"));
}

#[test]
fn hand_transform_history_uses_the_cost_before_each_change() {
    use hm_contract::types::{CardQueryContext, MatchSide};

    let mut tracker = tracker_with([
        card("TTN_485", 98253, 3, "SPELL", "PRIEST"),
        card("FORM_3", 99003, 3, "MINION", "NEUTRAL"),
        card("SC_008", 99004, 3, "MINION", "HUNTER"),
        card("SC_004", 99005, 7, "HERO", "NEUTRAL"),
    ]);
    let mut parser = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut parser) {
        tracker.on_power(&event);
    }
    tracker.on_power(&PowerEvent::GameMeta {
        build_number: Some(256589),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(&mut parser, &mut tracker,
        "+4 HERO_08\n:t=H\n:p=1\n:z=PLAY\n@2 HERO_ENTITY=4\n+5 HERO_09\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=5", 1);
    scenario::power(&mut parser, &mut tracker,
        "@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n+90 TTN_485\n:p=2\n:t=S\n:z=HAND\n+70\n:p=2\n:z=DECK\n@70 z=HAND\n+71\n:p=2\n:z=DECK\n@71 z=HAND\n@70 COST=0\n>PLAY 90 0\n@90 z=PLAY\n>POWER 90 0\n!70 FORM_3\n@70 COST=8\n!70 \n!71 \n@71 COST=9\n.\n.\n@1 STEP=MAIN_ACTION", 1);
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let row = tracker.opponent_row_details("TTN_485", Some(&query));
    let branches = row.dynamic.unwrap().branches.unwrap();
    assert!(branches.iter().any(|b| b.label == "handTransformCost:0:3"
        && b.cards.iter().any(|c| c.card_id == "FORM_3")
        && b.cards.iter().all(|c| c.cost == 3)));
    assert!(branches
        .iter()
        .any(|b| b.label == "handTransformUncertain" && b.unknown_count == Some(1)));
    assert!(branches.iter().all(|b| b.label != "handTransformRevealed"));
    let hand_query = CardQueryContext {
        entity_id: Some(70),
        ..query.clone()
    };
    let hand_before = tracker
        .card_related_context("TTN_485", Some(&hand_query))
        .dynamic
        .unwrap();
    assert!(!hand_before
        .cards
        .iter()
        .any(|card| card.card_id == "SC_008"));
    scenario::power(
        &mut parser,
        &mut tracker,
        "+97 SC_004\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=97",
        1,
    );
    assert_eq!(
        tracker
            .card_related_context("TTN_485", Some(&hand_query))
            .dynamic
            .unwrap(),
        hand_before
    );
    assert_eq!(
        tracker
            .opponent_row_details("TTN_485", Some(&query))
            .dynamic
            .unwrap()
            .branches
            .unwrap(),
        branches
    );
    // Incidental tags can still carry the pre-transform face. Only the later
    // public zone movement identifies which card was actually played.
    scenario::power(&mut parser, &mut tracker,
        "TAG_CHANGE Entity=[entityName=old id=70 zone=HAND zonePos=1 cardId=OLD_FACE player=2] tag=COST value=0\n>PLAY 70 0\nTAG_CHANGE Entity=[entityName=form id=70 zone=HAND zonePos=1 cardId=FORM_3 player=2] tag=ZONE value=PLAY\n.\n+95 TTN_485\n:p=2\n:t=S\n:z=HAND\n>PLAY 95 0\n@95 z=PLAY\n.\n@1 STEP=MAIN_ACTION", 1);
    let replayed = tracker.opponent_row_details("TTN_485", Some(&query));
    assert!(replayed.dynamic.is_none());
    assert_eq!(
        replayed
            .earlier_play_reveals
            .iter()
            .map(|c| &*c.card_id)
            .collect::<Vec<_>>(),
        ["FORM_3"]
    );
}

#[test]
fn hidden_shifter_uses_the_hero_at_each_roll_until_publicly_revealed() {
    use hm_contract::types::{CardQueryContext, MatchSide};
    let mut tracker = tracker_with([
        card("OG_123", 99010, 1, "MINION", "NEUTRAL"),
        card("SC_008", 99011, 3, "MINION", "HUNTER"),
        card("SC_004", 99012, 7, "HERO", "NEUTRAL"),
    ]);
    let mut parser = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut parser) {
        tracker.on_power(&event);
    }
    tracker.on_power(&PowerEvent::GameMeta {
        build_number: Some(256589),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(&mut parser, &mut tracker,
        "+5 HERO_09\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=5\n@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n+70\n:p=2\n:z=DECK\n@70 z=HAND\n>TRIGGER 70 0\n+79 OG_123e\n:p=2\n:t=ENCHANTMENT\n:ATTACHED=70\n:z=PLAY\n.\n@1 STEP=MAIN_ACTION", 1);
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: Some(70),
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let pool = |tracker: &Tracker| {
        tracker
            .card_related_context("OG_123", Some(&query))
            .dynamic
            .unwrap()
            .cards
    };
    let before = pool(&tracker);
    assert!(!before.iter().any(|c| c.card_id == "SC_008"));
    scenario::power(&mut parser, &mut tracker,
        "+97 SC_004\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=97\n~79 OG_123e\n:ATTACHED=70\n@1 STEP=MAIN_ACTION", 1);
    assert_eq!(pool(&tracker), before);
    // A turn-start roll can be an empty public block (zerus2.hsreplay:2820).
    scenario::power(
        &mut parser,
        &mut tracker,
        ">TRIGGER 79 0\n.\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(pool(&tracker), before);
    scenario::power(
        &mut parser,
        &mut tracker,
        "@1 STEP=MAIN_START_TRIGGERS\n>TRIGGER 79 0\n.\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(pool(&tracker).iter().any(|c| c.card_id == "SC_008"));
    scenario::power(
        &mut parser,
        &mut tracker,
        ">TRIGGER 79 0\n!70 SC_008\n~70 SC_008\n.\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(pool(&tracker).iter().any(|c| c.card_id == "SC_008"));
    let slot = tracker
        .opp_vm()
        .hand
        .into_iter()
        .find(|slot| slot.entity_id == 70)
        .unwrap();
    assert!(slot.card_id.is_none());
    assert_eq!(slot.transform_faction_hero.as_deref(), Some("SC_004"));
    scenario::power(
        &mut parser,
        &mut tracker,
        "~70 SC_008\n@1 STEP=MAIN_ACTION",
        1,
    );
    let slot = tracker
        .opp_vm()
        .hand
        .into_iter()
        .find(|slot| slot.entity_id == 70)
        .unwrap();
    assert_eq!(slot.card_id.as_deref(), Some("SC_008"));
    assert!(slot.shifting_source_card_id.is_none());
}

#[test]
fn opponent_hand_mirror_keeps_the_zone_at_the_roll_and_hides_the_private_face() {
    use hm_contract::types::{CardQueryContext, MatchSide};
    let mut tracker = tracker_with([card("GIL_142", 99013, 1, "MINION", "PRIEST")]);
    let mut parser = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut parser) {
        tracker.on_power(&event);
    }
    scenario::power(&mut parser, &mut tracker,
        "@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n+55 GAME_005\n:p=1\n:z=HAND\n+70\n:p=2\n:z=HAND\n>TRIGGER 70 0\n+79 GIL_142e\n:p=2\n:t=ENCHANTMENT\n:ATTACHED=70\n:z=PLAY\n.\n@1 STEP=MAIN_ACTION", 1);
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: Some(70),
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let pool = |t: &Tracker| {
        t.card_related_context("GIL_142", Some(&query))
            .dynamic
            .into_iter()
            .flat_map(|pool| pool.cards)
            .map(|card| card.card_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(pool(&tracker), ["GAME_005"]);
    scenario::power(
        &mut parser,
        &mut tracker,
        "@55 z=GRAVEYARD\n+57 M_NEU_2\n:p=1\n:z=HAND\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(pool(&tracker), ["GAME_005"]);
    scenario::power(&mut parser, &mut tracker,
        "@1 STEP=MAIN_START_TRIGGERS\n>TRIGGER 79 0\n@79 z=REMOVEDFROMGAME\n!70 M_NEU_2\n~70 M_NEU_2\n+80 GIL_142e\n:p=2\n:t=ENCHANTMENT\n:ATTACHED=70\n:z=PLAY\n.\n@1 STEP=MAIN_ACTION", 1);
    assert_eq!(pool(&tracker), ["M_NEU_2"]);
    let slot = |t: &Tracker| {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|slot| slot.entity_id == 70)
            .unwrap()
    };
    assert!(slot(&tracker).card_id.is_none());
    scenario::power(
        &mut parser,
        &mut tracker,
        "~70 M_NEU_2\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(slot(&tracker).card_id.as_deref(), Some("M_NEU_2"));
    assert_eq!(slot(&tracker).live_creator_pool, Some(true));
    scenario::power(
        &mut parser,
        &mut tracker,
        "@57 z=GRAVEYARD\n+58 S_MAGE_3\n:p=1\n:z=HAND\n@1 STEP=MAIN_ACTION",
        1,
    );
    let next = tracker
        .card_related_context("M_NEU_2", Some(&query))
        .next_hand_form
        .unwrap();
    assert_eq!(next.title_key.as_deref(), Some("pop.currentCopyOwnHand"));
    assert_eq!(
        next.cards
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["S_MAGE_3"]
    );
    scenario::power(
        &mut parser,
        &mut tracker,
        "@80 z=REMOVEDFROMGAME\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(tracker
        .card_related_context("M_NEU_2", Some(&query))
        .next_hand_form
        .is_none());
    assert_ne!(slot(&tracker).live_creator_pool, Some(true));
}

#[test]
fn hand_followup_discovers_bind_the_selected_copy_until_its_effect_ends() {
    use hm_contract::types::{CardQueryContext, MatchSide};
    let mut tracker = tracker_with([
        card("GDB_136", 99101, 5, "MINION", "MAGE"),
        card("TTN_317", 99102, 1, "SPELL", "SHAMAN"),
        card("SCH_507", 99103, 3, "MINION", "SHAMAN"),
    ]);
    let mut parser = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut parser) {
        tracker.on_power(&event);
    }
    tracker.on_power(&PowerEvent::GameMeta {
        build_number: Some(256589),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(&mut parser, &mut tracker,
        "+4 HERO_08\n:t=H\n:p=1\n:z=PLAY\n@2 HERO_ENTITY=4\n+5 HERO_09\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=5\n@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n+70 S_NATURE_MAGE\n:p=1\n:z=HAND\n+71 S_NATURE_MAGE\n:p=1\n:z=HAND\n+79 TTN_317e\n:p=1\n:t=ENCHANTMENT\n:ATTACHED=70\n:z=PLAY\n@1 STEP=MAIN_ACTION", 1);
    let pools = |t: &Tracker, face: &str, entity, side| {
        t.card_related_context(
            face,
            Some(&CardQueryContext {
                side,
                entity_id: Some(entity),
                match_started_at: t.match_started_at().unwrap(),
            }),
        )
        .followup_discovers
    };
    let mine = MatchSide::Me;
    let nature = pools(&tracker, "S_NATURE_MAGE", 70, mine);
    assert_eq!(nature.len(), 1);
    assert_eq!(
        nature[0]
            .cards
            .iter()
            .map(|c| &*c.card_id)
            .collect::<Vec<_>>(),
        ["S_NATURE_MAGE"]
    );
    assert!(pools(&tracker, "S_NATURE_MAGE", 71, mine).is_empty());
    assert!(pools(&tracker, "S_MAGE_3", 70, mine).is_empty());
    scenario::power(&mut parser, &mut tracker,
        "@79 z=SETASIDE\n+80 SCH_507e\n:p=1\n:t=ENCHANTMENT\n:ATTACHED=2\n:z=PLAY\n@80 TAG_SCRIPT_DATA_NUM_1=71\n@1 STEP=MAIN_ACTION", 1);
    assert!(pools(&tracker, "S_NATURE_MAGE", 70, mine).is_empty());
    assert_eq!(
        pools(&tracker, "S_NATURE_MAGE", 71, mine)[0]
            .title_key
            .as_deref(),
        Some("pop.followupSpellOne")
    );
    scenario::power(&mut parser, &mut tracker,
        "@1 TURN=4\n@3 CURRENT_PLAYER=1\n+85 S_PRIEST_5\n:p=2\n:z=HAND\n~85 S_PRIEST_5\n+86 GDB_136e\n:p=2\n:t=ENCHANTMENT\n:ATTACHED=85\n:z=PLAY\n@1 STEP=MAIN_ACTION", 1);
    assert!(pools(&tracker, "S_NATURE_MAGE", 71, mine).is_empty());
    let opp = pools(&tracker, "S_PRIEST_5", 85, MatchSide::Opp);
    assert_eq!(
        opp[0].title_key.as_deref(),
        Some("pop.followupSpellDiscount")
    );
    assert!(opp[0].cards.iter().any(|c| c.card_id == "S_PRIEST_5"));
    assert_eq!(
        tracker
            .opp_vm()
            .hand
            .iter()
            .find(|c| c.entity_id == 85)
            .unwrap()
            .live_creator_pool,
        Some(true)
    );
    scenario::power(
        &mut parser,
        &mut tracker,
        "@86 ATTACHED=0\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(pools(&tracker, "S_PRIEST_5", 85, MatchSide::Opp).is_empty());
}

#[test]
fn disguised_kthir_uses_the_opposing_deck_for_its_next_form() {
    use hm_contract::types::{CardQueryContext, MatchSide};
    let mut tracker = tracker_with([card("TTN_741", 99014, 3, "MINION", "PRIEST")]);
    let mut parser = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut parser) {
        tracker.on_power(&event);
    }
    scenario::power(&mut parser, &mut tracker,
        "@1 STEP=MAIN_READY\n@1 TURN=4\n+60\n:p=2\n:z=DECK\n+61\n:p=2\n:z=DECK\n~60 M_NEU_2\n+62 GAME_005\n:p=2\n:z=HAND\n+70 TTN_741\n:p=1\n:z=HAND\n+71 GAME_005\n:p=1\n:z=HAND\n@1 STEP=MAIN_ACTION", 1);
    let query = CardQueryContext {
        side: MatchSide::Me,
        entity_id: Some(70),
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let before = tracker.card_related_context("TTN_741", Some(&query));
    let expected = before.dynamic.unwrap();
    assert!(before.next_hand_form.is_none());
    assert_eq!(
        expected
            .cards
            .iter()
            .map(|c| &*c.card_id)
            .collect::<Vec<_>>(),
        ["M_NEU_2"]
    );
    assert_eq!(expected.unknown_count, Some(1));
    scenario::power(&mut parser, &mut tracker,
        ">TRIGGER 70 0\n!70 GAME_005\n+79 TTN_741e\n:p=1\n:t=ENCHANTMENT\n:ATTACHED=70\n:z=PLAY\n.\n@1 STEP=MAIN_ACTION", 1);
    assert_eq!(
        tracker
            .card_related_context("GAME_005", Some(&query))
            .next_hand_form,
        Some(expected)
    );
    let other_coin = CardQueryContext {
        entity_id: Some(71),
        ..query.clone()
    };
    assert!(tracker
        .card_related_context("GAME_005", Some(&other_coin))
        .next_hand_form
        .is_none());
    scenario::power(
        &mut parser,
        &mut tracker,
        "@60 z=HAND\n@1 STEP=MAIN_ACTION",
        1,
    );
    let remaining = tracker
        .card_related_context("GAME_005", Some(&query))
        .next_hand_form
        .unwrap();
    assert!(remaining.cards.is_empty());
    assert_eq!(remaining.unknown_count, Some(1));
    scenario::power(
        &mut parser,
        &mut tracker,
        "@79 z=REMOVEDFROMGAME\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(tracker
        .card_related_context("GAME_005", Some(&query))
        .next_hand_form
        .is_none());
}

#[test]
fn transmogrifier_replaces_only_the_drawn_slot_named_by_its_trigger() {
    for (target, displayed, change, expected) in [
        (110, 90, true, Some("LEGENDARY")),
        (111, 90, true, None),
        (110, 91, true, None),
        (110, 90, false, None),
    ] {
        let mut t = tracker();
        let mut parser = hm_core::log::power::PowerLogParser::new();
        for event in scenario::ranked_header(&mut parser) {
            t.on_power(&event);
        }
        let log = format!("+90 DRG_092\n:t=M\n:p=2\n:z=PLAY\n+91 CS2_182\n:t=M\n:p=2\n:z=PLAY\n+110\n:p=2\n:z=DECK\n+111\n:p=2\n:z=HAND\n@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n@110 z=HAND\n~110 S_MAGE_3\n>TRIGGER 90 {target}");
        scenario::power(&mut parser, &mut t, &log, 1);
        if change {
            scenario::power(
                &mut parser,
                &mut t,
                "CHANGE_ENTITY - Updating Entity=110 CardID=",
                1,
            );
        }
        scenario::power(
            &mut parser,
            &mut t,
            &format!("@110 DISPLAYED_CREATOR={displayed}\n.\n@1 STEP=MAIN_ACTION"),
            1,
        );
        let hand = t.opp_vm().hand;
        let slot = hand.iter().find(|card| card.entity_id == 110).unwrap();
        assert_eq!(slot.card_id.as_deref(), (!change).then_some("S_MAGE_3"));
        assert_eq!(slot.known_rarity.as_deref(), expected);
        assert_eq!(slot.known_card_type.as_deref(), expected.map(|_| "MINION"));
        assert_ne!(
            hand.iter()
                .find(|card| card.entity_id == 111)
                .unwrap()
                .known_rarity
                .as_deref(),
            Some("LEGENDARY")
        );
    }
}

#[test]
fn spellburst_discard_keeps_its_source_without_an_arena_rotation() {
    use hm_contract::types::{CardQueryContext, MatchSide};

    let mut tracker = tracker_with([card("SCH_230", 58971, 5, "MINION", "NEUTRAL")]);
    let mut parser = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut parser) {
        tracker.on_power(&event);
    }
    tracker.on_power(&PowerEvent::GameMeta {
        build_number: Some(54613),
        game_type: Some("GT_ARENA".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(
        &mut parser,
        &mut tracker,
        "+5 HERO_09
:t=H
:p=2
:z=PLAY
@3 HERO_ENTITY=5
@1 STEP=MAIN_READY
@1 TURN=4
@3 CURRENT_PLAYER=1
+45 SCH_230
:t=M
:p=2
:z=HAND
>PLAY 45 0
@45 z=PLAY
.
>TRIGGER 45 0
+124
:p=2
:z=HAND
@124 DISPLAYED_CREATOR=45
.
@1 STEP=MAIN_ACTION",
        1,
    );
    let opp = tracker.opp_vm();
    let slot = opp.hand.iter().find(|c| c.entity_id == 124).unwrap();
    assert_eq!(slot.known_card_type.as_deref(), Some("SPELL"));
    assert_eq!(slot.creator_card_id.as_deref(), Some("SCH_230"));
    assert_ne!(slot.live_creator_pool, Some(true));
    scenario::power(
        &mut parser,
        &mut tracker,
        "~124 S_PRIEST_5
:p=2
:z=HAND
:CREATOR=45
:DISPLAYED_CREATOR=45
@124 z=GRAVEYARD",
        1,
    );
    let context = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let detail = tracker.opponent_row_details("SCH_230", Some(&context));
    assert_eq!(
        detail
            .trigger_reveals
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["S_PRIEST_5"]
    );
    assert!(detail.played_reveals.is_empty());
    assert!(tracker
        .opp_vm()
        .played
        .iter()
        .all(|card| card.card_id != "S_PRIEST_5"));
}

#[test]
fn karov_rarity_stays_with_the_hidden_card_created_by_its_trigger() {
    let mut t = tracker();
    let mut parser = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut parser) {
        t.on_power(&event);
    }
    t.on_power(&PowerEvent::GameMeta {
        build_number: Some(256589),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_STANDARD".into()),
        scenario_id: None,
    });
    let log = "+4 HERO_08
:t=H
:p=1
:z=PLAY
@2 HERO_ENTITY=4
+5 HERO_09
:t=H
:p=2
:z=PLAY
@3 HERO_ENTITY=5
@1 STEP=MAIN_READY
@1 TURN=4
@3 CURRENT_PLAYER=1
+90 JAIL_448
:t=M
:p=2
:z=PLAY
+91 CS2_182
:t=M
:p=2
:z=PLAY
>TRIGGER 90 0
+110
:p=2
:z=HAND
@110 DISPLAYED_CREATOR=90
+111
:p=2
:z=HAND
@111 DISPLAYED_CREATOR=91
.
@1 STEP=MAIN_ACTION";
    scenario::power(&mut parser, &mut t, log, 1);
    let hand = t.opp_vm().hand;
    let confirmed = hand.iter().find(|card| card.entity_id == 110).unwrap();
    assert!(confirmed.card_id.is_none());
    assert_eq!(confirmed.known_card_type.as_deref(), Some("MINION"));
    assert_eq!(confirmed.known_rarity.as_deref(), Some("LEGENDARY"));
    let unrelated = hand.iter().find(|card| card.entity_id == 111).unwrap();
    assert!(unrelated.known_rarity.is_none());
}

/// 收藏池规则：任意职业 / 本职业 + 中立（发现） / 仅本职业 / 其他职业四种职业口径各自选对，类型 / 费用 /
/// 稀有度 / 机制 / 学派 / 种族按过滤器算。
#[test]
fn collectible_rules_pick_by_type_class_and_shape() {
    let t = tracker();
    // #29 商品卖家：随机法术，任意职业；CORE_ 前缀经剥前缀命中同一条
    assert_eq!(ids(&t, "ETC_111"), want(&ALL_SPELLS));
    assert_eq!(ids(&t, "CORE_ETC_111"), want(&ALL_SPELLS));
    // #30 卡洛夫：随机传说随从，任意职业
    assert_eq!(ids(&t, "JAIL_448"), want(&["M_LEG_NEU", "M_LEG_WARLOCK"]));
    // 衍生 #8 克劳沃斯倒带体：同父卡
    assert_eq!(ids(&t, "TIME_038t1"), want(&["M_LEG_NEU", "M_LEG_WARLOCK"]));
    // 衍生 #1 追寻足迹：发现潜行随从 = 本职业（法师）+ 中立
    assert_eq!(ids(&t, "CAP_002e"), want(&["M_STEALTH_MAGE"]));
    // 衍生 #4 控制藤蔓：随机 2 费随从，任意职业（`EX1_006` 也是 2 费中立随从）
    assert_eq!(
        ids(&t, "EDR_463b"),
        want(&["M_MAGE_2", "M_NEU_2", "M_PRIEST_2", "EX1_006"])
    );
    // 衍生 #5 青铜祝福：其他职业的随从——不含本职业（法师）、不含中立
    assert_eq!(
        ids(&t, "END_000p"),
        want(&[
            "M_PRIEST_2",
            "M_LEG_WARLOCK",
            "M_STEALTH_ROGUE",
            "M_DRAGON_9_PRIEST",
            "M_DRUID_4",
            "TIME_714",
            "BE_588",
            "BE_781",
            "JAIL_448",
        ])
    );
    // 衍生 #6 加一点那个：随机德鲁伊牌——卡文不限类型，地标也算（Firestone 同）
    assert_eq!(
        ids(&t, "JAIL_201b"),
        want(&["S_NATURE_DRUID", "W_DRUID_3", "M_DRUID_4", "L_DRUID_2"])
    );
    // 衍生 #9 永恒之井：随机法术，任意职业（同已有的 TIME_211t1t）
    assert_eq!(ids(&t, "TIME_211t1"), want(&ALL_SPELLS));
    assert_eq!(ids(&t, "TIME_211t1"), ids(&t, "TIME_211t1t"));
    // 衍生 #10 虫巢地图附魔：发现邪能法术 = 本职业 + 中立
    assert_eq!(ids(&t, "TLC_900e"), want(&["S_FEL_NEU"]));
    // 衍生 #13 生机树人：随机自然法术，任意职业（HSJSON 256589 新卡文）
    assert_eq!(
        ids(&t, "EDR_271t"),
        want(&["S_NATURE_DRUID", "S_NATURE_MAGE"])
    );
    // 衍生 #15 未来汇流：发现 ≥5 费的龙 = 本职业 + 中立
    assert_eq!(ids(&t, "TIME_436t2"), want(&["M_DRAGON_5_NEU"]));
    // 衍生 #17 时间之沙：你职业的法术——仅本职业，不含中立
    assert_eq!(
        ids(&t, "TIME_EVENT_999t"),
        want(&["S_MAGE_3", "S_NATURE_MAGE"])
    );
    // #38 具象炉石：全部可用牌（任意职业、任意类型）
    let avatar = ids(&t, "WON_145").expect("具象炉石应出生成池");
    for must in ["M_NEU_2", "M_PRIEST_2", "S_NEU_1", "W_DRUID_3", "L_DRUID_2"] {
        assert!(
            avatar.iter().any(|id| id == must),
            "具象炉石池缺 {must}：{avatar:?}"
        );
    }
    assert_eq!(ids(&t, "CORE_WON_145"), Some(avatar));
}

/// 格式感知的卡库替身（同 `dynamic_related.rs` 的 `VanillaAwareDb`）：标准池只留 `CORE` 系列，
/// 其余格式不裁剪——共用替身 `MapCardsDb` 不看格式，看不出 `format` 键有没有生效。
struct StandardAwareDb(MapCardsDb);

impl hm_core::cards_db::CardsDb for StandardAwareDb {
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
    fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData> {
        self.0.secrets_of_class(class, format)
    }
    fn collectible_pool(
        &self,
        filter: &hm_core::rules::gen_pool::GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        let standard = format == CardPoolFormat::Standard;
        self.0
            .collectible_pool(filter, format, klass)
            .into_iter()
            .filter(|c| !standard || c.set.as_deref() == Some("CORE"))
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

/// #38 具象炉石「标准模式可用的牌」：规则写死 `format: standard`，狂野局也只给标准池（Firestone 同口径）；
/// 没写 `format` 的规则（商品卖家）照旧随对局给狂野池。
#[test]
fn avatar_of_hearthstone_keeps_the_standard_pool_in_wild_games() {
    let in_set = |id: &str, dbf: i64, card_type: &str, set: &str| CardData {
        set: Some(set.into()),
        ..card(id, dbf, 3, card_type, "NEUTRAL")
    };
    let cards = vec![
        card("HERO_08", 637, 0, "HERO", "MAGE"),
        in_set("WON_145", 1010, "MINION", "CORE"),
        in_set("ETC_111", 1006, "MINION", "CORE"),
        in_set("M_CORE", 2001, "MINION", "CORE"),
        in_set("S_CORE", 2002, "SPELL", "CORE"),
        in_set("M_GVG", 2003, "MINION", "GVG"),
        in_set("S_GVG", 2004, "SPELL", "GVG"),
    ];
    let db = StandardAwareDb(MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(cards)
    });
    let mut t = Tracker::new(Box::new(db)).with_rules(Box::new(repo_rules()));
    scenario::reset(&mut t);
    t.cs.heroes.insert(1, "HERO_08".into());
    t.feed_power_events(
        &[PowerEvent::GameMeta {
            build_number: None,
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            scenario_id: None,
        }],
        false,
        true,
    );
    assert_eq!(
        t.constructed_format(),
        CardPoolFormat::Wild,
        "用例前提：这是狂野局"
    );
    let avatar = ids(&t, "WON_145").expect("具象炉石应出生成池");
    assert!(
        avatar.iter().all(|id| !id.contains("GVG")),
        "狂野局里具象炉石仍只给标准池：{avatar:?}"
    );
    for must in ["M_CORE", "S_CORE"] {
        assert!(
            avatar.iter().any(|id| id == must),
            "标准池缺 {must}：{avatar:?}"
        );
    }
    // 对照：没有 format 键的规则随对局给狂野池
    assert_eq!(ids(&t, "ETC_111"), want(&["S_CORE", "S_GVG"]));
}

/// 精确 id 集：腐臭吞噬者 19 张变形、米米尔隆观测名单（只列卡库里有的，再按本方职业 + 中立裁剪）、
/// 固定身份（幸运币、卡扎库斯药水）。
#[test]
fn fixed_id_pools_list_tokens_and_fixed_identities() {
    let t = tracker();
    let mut fetid: Vec<String> = (1..=19).map(|i| format!("BE_781t{i}")).collect();
    fetid.sort();
    assert_eq!(ids(&t, "BE_781"), Some(fetid));
    // 名单里卡库有的三张中进池的是两张中立；卡洛夫 JAIL_448 也在观测名单里，但它是牧师牌、本方是法师，
    // 按发现的通用口径「本方职业 + 中立」裁掉（`playerClassOrNeutral`，H 01:21 (b)）；名单外的科技牌（EX1_006）不进。
    // 逐职业的正反例见 `r12_mimiron.rs`。
    assert_eq!(ids(&t, "BE_588"), want(&["EX1_085", "REV_946"]));
    assert_eq!(ids(&t, "JAIL_851"), want(&["GAME_005"]));
    assert_eq!(ids(&t, "JAIL_504t3"), want(&["JAIL_504t3p"]));
    assert_eq!(ids(&t, "JAIL_504t5"), want(&["JAIL_504t3p"]));
}

/// 打出记录池：戈隆巨人 / 符文剑列本方上一张打出的牌（任意类型）；埃博克列对手上回合打出的随从。
#[test]
fn play_history_rules_follow_the_timeline() {
    let mut t = tracker();
    let mut p = scenario::game(&mut t, "");
    assert!(
        ids(&t, "CATA_616").is_none_or(|v| v.is_empty()),
        "没打出过牌时没有候选"
    );
    // 我方第 3 回合先打随从再打法术：上一张 = 法术
    run!(p, t, 1; "+100 M_MAGE_2\n:t=M\n:p=1\n:z=HAND\n>PLAY 100 0\n@100 z=PLAY\n.");
    run!(p, t, 1; "+101 S_MAGE_3\n:t=S\n:p=1\n:z=HAND\n>PLAY 101 0\n@101 z=PLAY\n@101 z=GRAVEYARD\n.");
    assert_eq!(ids(&t, "CATA_616"), want(&["S_MAGE_3"]));
    assert_eq!(ids(&t, "EDR_812"), want(&["S_MAGE_3"]));
    // 对手第 4 回合打出一个随从和一张法术
    run!(p, t, 1; "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1");
    run!(p, t, 1; "+200 M_PRIEST_2\n:t=M\n:p=2\n:z=HAND\n>PLAY 200 0\n@200 z=PLAY\n.");
    run!(p, t, 1; "+201 S_PRIEST_5\n:t=S\n:p=2\n:z=HAND\n>PLAY 201 0\n@201 z=PLAY\n@201 z=GRAVEYARD\n.");
    // 回到我方第 5 回合：埃博克列对手上回合打出的随从，法术不算
    run!(p, t, 1; "@1 TURN=5\n@3 CURRENT_PLAYER=0\n@2 CURRENT_PLAYER=1");
    assert_eq!(ids(&t, "TIME_714"), want(&["M_PRIEST_2"]));
    // 我方的「上一张」仍是第 3 回合的法术（对手的打出不算）
    assert_eq!(ids(&t, "CATA_616"), want(&["S_MAGE_3"]));
}

/// 「可用的」费用上限：造假者 = 剩余法力 − 造假者当前费用；月亮的祝福 = 剩余法力 − 在场英雄技能实体的当前
/// `COST` + 灌注层数（Firestone 19.3.2 `blessing-of-the-moon.ts`，不钳零）。
#[test]
fn playable_cost_states_resolve_as_upper_bounds() {
    // 多一张 0 费牧师法术：区分「上限 0 → 只剩它」与「上限为负 → 整块不出」
    let mut t = tracker_with([card("S_PRIEST_0", 2109, 0, "SPELL", "PRIEST")]);
    let mut p = scenario::game(&mut t, "");
    // 10 水晶、已用 3、无临时水晶 → 剩余 7
    run!(p, t, 1; "@2 RESOURCES=10\n@2 TEMP_RESOURCES=0\n@2 RESOURCES_USED=3");
    // 造假者在手、当前费用 3 → 可用 4：任意职业、消耗 ≤ 4 的法术
    run!(p, t, 1; "+100 JAIL_986\n:t=M\n:p=1\n:z=HAND\n:COST=3\n@1 STEP=MAIN_ACTION");
    assert_eq!(
        ids(&t, "JAIL_986#100"),
        want(&[
            "S_PRIEST_0",
            "S_MAGE_3",
            "S_NEU_1",
            "S_FEL_DH",
            "S_FEL_NEU",
            "S_NATURE_DRUID"
        ])
    );
    assert!(
        ids(&t, "JAIL_986").is_none(),
        "没有实体就不知道造假者在不在手里，不猜"
    );
    assert!(ids(&t, "JAIL_986#999").is_none(), "不在手里的实体不猜");
    // 月亮的祝福：在场英雄技能实体 64 费用 2、灌注 1 层 → 上限 7 − 2 + 1 = 6：牧师的随从 / 法术（卡洛夫 5 费也是
    // 牧师随从），7 费以上不算。没有在场英雄技能实体 → 不知道技能费用，不按印刷费 2 猜，不出。
    run!(p, t, 1; "@2 IMBUES_THIS_GAME=1");
    assert!(
        ids(&t, "EDR_449p").is_none(),
        "没有在场英雄技能实体：技能费用未知，不出"
    );
    run!(p, t, 1; "+64 EDR_449p\n:t=P\n:p=1\n:z=PLAY\n@1 STEP=MAIN_ACTION");
    assert_eq!(
        t.cs.hero_power_entity.get(&1),
        Some(&64),
        "在场英雄技能登记"
    );
    assert!(
        ids(&t, "EDR_449p").is_none(),
        "技能实体没给 COST：费用未知，不出"
    );
    run!(p, t, 1; "@64 COST=2");
    assert_eq!(
        ids(&t, "EDR_449p"),
        want(&["S_PRIEST_0", "M_PRIEST_2", "S_PRIEST_5", "JAIL_448"])
    );
    // 灌注再加 2 层 → 上限 8：7 费的牧师法术也进来
    run!(p, t, 1; "@2 IMBUES_THIS_GAME=3");
    assert_eq!(
        ids(&t, "EDR_449p"),
        want(&[
            "S_PRIEST_0",
            "M_PRIEST_2",
            "S_PRIEST_5",
            "S_PRIEST_7",
            "JAIL_448"
        ])
    );
    // 技能被减费到 1：上限随实体费用走（7 − 1 + 3 = 9），不是印刷费推出来的 8
    run!(p, t, 1; "@64 COST=1");
    assert_eq!(
        ids(&t, "EDR_449p"),
        want(&[
            "S_PRIEST_0",
            "M_PRIEST_2",
            "S_PRIEST_5",
            "S_PRIEST_7",
            "M_DRAGON_9_PRIEST",
            "JAIL_448"
        ])
    );
    // 技能付不起：剩余 1、技能费 2、灌注 0 → 上限 −1，不钳到 0（Firestone 不钳），不列 0 费牧师牌，整块不出
    run!(p, t, 1; "@64 COST=2\n@2 IMBUES_THIS_GAME=0\n@2 RESOURCES_USED=9");
    assert!(
        ids(&t, "EDR_449p").is_none(),
        "付不起技能：上限为负，整块不出"
    );
    // 恰好付得起：剩余 2 → 上限 0，只剩 0 费牧师牌（空池不等于隐藏）
    run!(p, t, 1; "@2 RESOURCES_USED=8");
    assert_eq!(ids(&t, "EDR_449p"), want(&["S_PRIEST_0"]));
    // 指名别的实体不出；指名在场技能实体照常
    assert!(
        t.dynamic_related_for("EDR_449p", hm_contract::types::MatchSide::Me, Some(100))
            .is_none(),
        "指名的实体不是在场的技能"
    );
    assert!(t
        .dynamic_related_for("EDR_449p", hm_contract::types::MatchSide::Me, Some(64))
        .is_some());
    // 剩余法力未知（没有资源标签）→ 不猜
    let t2 = tracker();
    assert!(ids(&t2, "EDR_449p").is_none());
}
