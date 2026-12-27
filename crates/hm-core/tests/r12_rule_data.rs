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

fn assert_only_opp_discard(tracker: &Tracker, card_id: &str) {
    let vm = tracker.opp_vm();
    let mut rows = vm.played.iter().filter(|row| row.card_id == card_id);
    let row = rows.next().expect("公开弃牌应有自己的历史行");
    assert_eq!(
        row.tag,
        Some(hm_contract::deck_panel::MyOtherTag::Discarded)
    );
    assert_eq!(row.count, 1);
    assert!(rows.next().is_none(), "弃掉的牌不能再进入已打出行");
}

#[test]
fn ring_toss_and_its_corrupted_face_offer_only_current_class_secret_spells() {
    let t = tracker_with([
        card("DMF_105", 99001, 4, "SPELL", "MAGE"),
        token("DMF_105t", 99002, 4, "SPELL", "MAGE"),
        with_mechanic(card("EX1_287", 113, 3, "SPELL", "MAGE"), "SECRET"),
        with_mechanic(card("HUNTER_SECRET", 99003, 2, "SPELL", "HUNTER"), "SECRET"),
        with_mechanic(card("NOT_SPELL", 99004, 3, "MINION", "MAGE"), "SECRET"),
    ]);
    for source in ["DMF_105", "DMF_105t"] {
        assert_eq!(ids(&t, source), want(&["EX1_287"]), "{source}");
    }
}

#[test]
fn random_spell_sources_do_not_cast_themselves_when_the_card_has_that_restriction() {
    let tracker = tracker_with([
        card("REV_365", 78_509, 10, "SPELL", "DRUID"),
        card("CORE_REV_365", 118_100, 10, "SPELL", "DRUID"),
        card("ULD_216", 53_442, 10, "SPELL", "MAGE"),
        card("TOY_372", 103_270, 7, "SPELL", "MAGE"),
        card("OG_134", 38_505, 10, "MINION", "NEUTRAL"),
    ]);

    for source in ["REV_365", "CORE_REV_365"] {
        assert_eq!(ids(&tracker, source), want(&["S_NATURE_DRUID"]));
    }
    let puzzle_box = ids(&tracker, "ULD_216").expect("Puzzle Box spell candidates");
    assert!(!puzzle_box.iter().any(|id| id == "ULD_216"));
    assert!(puzzle_box.iter().any(|id| id == "REV_365"));
    assert!(puzzle_box.iter().any(|id| id == "TOY_372"));
    assert!(puzzle_box.iter().any(|id| id == "S_MAGE_3"));

    let yogg = ids(&tracker, "OG_134").expect("Yogg-Saron spell candidates");
    assert!(yogg.iter().any(|id| id == "ULD_216"));
    assert!(yogg.iter().any(|id| id == "REV_365"));
}

#[test]
fn amazing_reno_power_lists_random_spell_candidates_across_classes() {
    use hm_contract::types::MatchSide;

    let tracker = tracker_with([CardData {
        collectible: false,
        ..card("YOD_009h", 56_075, 0, "HERO_POWER", "MAGE")
    }]);
    let mut expected = ALL_SPELLS;
    expected.sort_unstable();

    for side in [MatchSide::Me, MatchSide::Opp] {
        let pool = tracker
            .dynamic_related_for("YOD_009h", side, None)
            .expect("神奇的雷诺被动应有随机法术候选");
        let mut ids: Vec<_> = pool
            .cards
            .iter()
            .map(|card| card.card_id.as_str())
            .collect();
        ids.sort_unstable();
        assert_eq!(ids, expected);
    }
}

#[test]
fn nellies_ship_uses_the_same_eligible_pirates_as_its_captain() {
    use hm_contract::types::MatchSide;

    let pirate = |id, dbf, class| CardData {
        races: Some(vec!["PIRATE".into()]),
        ..card(id, dbf, 2, "MINION", class)
    };
    let tracker = tracker_with([
        card("TSC_660", 74_894, 7, "MINION", "WARRIOR"),
        CardData {
            collectible: false,
            ..card("TSC_660t", 74_895, 5, "MINION", "WARRIOR")
        },
        pirate("PIR_MAGE", 90_050, "MAGE"),
        pirate("PIR_PRIEST", 90_051, "PRIEST"),
        pirate("PIR_NEUTRAL", 90_052, "NEUTRAL"),
        CardData {
            collectible: false,
            ..pirate("PIR_TOKEN", 90_053, "NEUTRAL")
        },
    ]);

    for (side, own_pirate) in [(MatchSide::Me, "PIR_MAGE"), (MatchSide::Opp, "PIR_PRIEST")] {
        for source in ["TSC_660", "TSC_660t"] {
            let pool = tracker
                .dynamic_related_for(source, side, None)
                .expect("奈利与海盗船均应提供牌池候选");
            let mut ids: Vec<_> = pool
                .cards
                .iter()
                .map(|card| card.card_id.as_str())
                .collect();
            ids.sort_unstable();
            let mut expected = [own_pirate, "PIR_NEUTRAL"];
            expected.sort_unstable();
            assert_eq!(ids, expected);
        }
    }
}

#[test]
fn resort_valet_uses_the_latest_released_set_for_the_source_side() {
    use hm_contract::types::MatchSide;

    let printing = |id, dbf, class, set: &str| CardData {
        set: Some(set.into()),
        ..card(id, dbf, 4, "MINION", class)
    };
    let mut tracker = tracker_with([
        printing("VAC_432", 107851, "NEUTRAL", "ISLAND_VACATION"),
        printing("BE_169", 130027, "NEUTRAL", "BE"),
        printing("BE_150", 129872, "MAGE", "BE"),
        printing("BE_196", 130092, "PRIEST", "BE"),
        printing("TIME_430", 120458, "NEUTRAL", "TIME_TRAVEL"),
    ]);
    let ids_for = |tracker: &Tracker, side| {
        tracker
            .dynamic_related_for("VAC_432", side, None)
            .map(|pool| {
                pool.cards
                    .into_iter()
                    .map(|card| card.card_id)
                    .collect::<Vec<_>>()
            })
    };
    for build in [
        None,
        Some(254_477),
        Some(255_790),
        Some(258_741),
        Some(259_000),
    ] {
        tracker.on_power(&PowerEvent::GameMeta {
            build_number: build,
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            scenario_id: None,
        });
        if matches!(build, Some(255_790 | 258_741 | 259_000)) {
            assert_eq!(
                ids_for(&tracker, MatchSide::Me).unwrap(),
                ["BE_150", "BE_169"]
            );
            assert_eq!(
                ids_for(&tracker, MatchSide::Opp).unwrap(),
                ["BE_169", "BE_196"]
            );
        } else {
            assert!(ids_for(&tracker, MatchSide::Me).is_none());
            assert!(ids_for(&tracker, MatchSide::Opp).is_none());
        }
    }
}

fn want(list: &[&str]) -> Option<Vec<String>> {
    let mut v: Vec<String> = list.iter().map(|s| (*s).to_owned()).collect();
    v.sort();
    Some(v)
}

#[test]
fn deja_vu_discover_preserves_the_only_assembled_option_and_its_hand_entity() {
    let mut tracker = tracker_with([
        card("TIME_039", 120647, 1, "SPELL", "ROGUE"),
        card("CORE_SW_072", 102221, 3, "MINION", "NEUTRAL"),
        card("BE_749", 131157, 5, "MINION", "NEUTRAL"),
    ]);
    let mut parser = hm_core::log::power::PowerLogParser::new();
    tracker.feed_power_events(&scenario::ranked_header(&mut parser), false, true);
    scenario::power(
        &mut parser,
        &mut tracker,
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
         +60 TIME_039\n:t=S\n:p=1\n:z=HAND\n:COST=1\n\
         +70 CORE_SW_072\n:t=M\n:p=2\n:z=HAND\n:COST=3\n:ASSEMBLED_MINION=1\n\
         :CRAFTABLE_FIRST_HALF_DBID=102221\n:CRAFTABLE_SECOND_HALF_DBID=131157\n\
         >PLAY 60 0\n@60 z=PLAY\n>POWER 60 0\n\
         +71 CORE_SW_072\n:t=M\n:p=1\n:z=SETASIDE\n:COST=3\n:CREATOR=60\n\
         :COPIED_FROM_ENTITY_ID=70\n:ASSEMBLED_MINION=1\n\
         :CRAFTABLE_FIRST_HALF_DBID=102221\n:CRAFTABLE_SECOND_HALF_DBID=131157\n\
         @1 STEP=MAIN_ACTION",
        1,
    );

    assert_eq!(tracker.opp_vm().hand.len(), 1);
    let mut events = Vec::new();
    for line in [
        "id=3 Player=Alice#111 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
        "Source=60",
        "Entities[0]=71",
    ] {
        scenario::parse(&mut parser, &mut events, "EntityChoices", line);
    }
    tracker.feed_power_events(&events, false, true);
    let offer = tracker
        .discover_vm()
        .expect("single visible discover option");
    let [row] = offer.cards.as_slice() else {
        panic!("expected the sole copied entity: {:?}", offer.cards);
    };
    assert_eq!((row.entity_id, row.card_id.as_str()), (71, "CORE_SW_072"));
    assert_eq!(row.assemble_half, None);
    assert_eq!(row.name, "CORE_SW_072 · BE_749");
    let assembled = row.assemble.as_ref().expect("both completed halves");
    assert!(assembled.en[0].contains("Tradeable"));
    assert!(assembled.en[1].contains("Attack"));
    assert!(assembled.zh[0].contains("可交易"));
    assert!(assembled.zh[1].contains("攻击力"));

    events.clear();
    for line in ["id=3 Player=Alice#111 EntitiesCount=1", "Entities[0]=71"] {
        scenario::parse(&mut parser, &mut events, "EntitiesChosen", line);
    }
    tracker.feed_power_events(&events, false, true);
    scenario::power(
        &mut parser,
        &mut tracker,
        "@71 DISPLAYED_CREATOR=60\n@71 z=HAND\n.\n.\n@60 z=GRAVEYARD",
        1,
    );
    assert!(tracker.discover_vm().is_none());
    assert_eq!(
        tracker.cs.my_hand.get(&71).map(String::as_str),
        Some("CORE_SW_072")
    );
    assert_eq!(tracker.cs.assembled.get(&71), Some(&[102221, 131157]));
    assert!(tracker
        .opp_vm()
        .hand
        .iter()
        .any(|card| card.entity_id == 70));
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
    assert_alarashi_hand_transforms(&["POWER"], "EX1_310");
    assert_alarashi_hand_transforms(&["TRIGGER"], "EDR_493");
    assert_alarashi_hand_transforms(&["POWER", "TRIGGER"], "EDR_493");
}

#[test]
fn alarashi_details_report_only_stats_observed_in_the_transform_definition() {
    use hm_contract::types::{CardQueryContext, MatchSide};

    let mut felhound = card("EDR_891", 114497, 5, "MINION", "DEMONHUNTER");
    felhound.attack = Some(5);
    felhound.health = Some(3);
    let mut alarashi = card("EDR_493", 115928, 5, "MINION", "DEMONHUNTER");
    alarashi.attack = Some(5);
    alarashi.health = Some(5);
    let mut wheel = card("TOY_914", 104854, 8, "MINION", "WARLOCK");
    wheel.attack = Some(4);
    wheel.health = Some(4);
    let mut t = tracker_with([alarashi, felhound, wheel]);
    let mut p = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut p) {
        t.on_power(&event);
    }
    scenario::power(
        &mut p,
        &mut t,
        "\
+90 EDR_493\n:p=2\n:t=M\n:z=HAND\n\
+70\n:p=2\n:t=M\n:z=DECK\n+71\n:p=2\n:t=M\n:z=DECK\n+72\n:p=2\n:t=M\n:z=DECK\n\
@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n\
@70 z=HAND\n@70 COST=7\n@71 z=HAND\n@71 CARDTYPE=MINION\n@71 COST=2\n@71 ATK=9\n@71 HEALTH=9\n\
@72 z=HAND\n@72 COST=1\n\
>PLAY 90 0\n@90 z=PLAY\n>POWER 90 0\n\
!70 EDR_891\n:t=M\n:ATK=4\n:HEALTH=20\n!71 EDR_493\n!72 TOY_914\n:t=M\n:ATK=0\n\
.\n.\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(t.cs.hand_attack.get(&70), Some(&4));
    assert_eq!(t.cs.hand_attack.get(&71), Some(&9));
    assert_eq!(t.cs.hand_attack.get(&72), Some(&0));
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: t.match_started_at().expect("ranked scenario has a match"),
    };
    assert!(t
        .opponent_row_details("EDR_493", Some(&query))
        .played_reveals
        .is_empty());
    scenario::power(
        &mut p,
        &mut t,
        "~70 EDR_891\n:t=M\n:ATK=9\n:HEALTH=9\n~71 EDR_493\n~72 TOY_914\n@1 STEP=MAIN_ACTION",
        1,
    );
    let forms = t
        .opponent_row_details("EDR_493", Some(&query))
        .played_reveals;
    let observed: Vec<_> = forms
        .iter()
        .map(|card| {
            (
                card.card_id.as_str(),
                card.retained_cost,
                card.attack,
                card.health,
            )
        })
        .collect();
    assert_eq!(
        observed,
        [
            ("EDR_891", Some(7), Some(4), Some(20)),
            ("EDR_493", Some(2), None, None),
            ("TOY_914", Some(1), Some(0), None),
        ]
    );
}

fn assert_alarashi_hand_transforms(blocks: &[&str], result: &str) {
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
    let opening = blocks
        .iter()
        .map(|block| format!(">{block} 90 0\n"))
        .collect::<String>();
    let closing = ".\n".repeat(blocks.len());
    scenario::power(&mut parser, &mut t,
        &format!("@71 COST=2\n>PLAY 90 0\n@90 z=PLAY\n{opening}!70 \n!71 {result}\n~71 {result}\n>TRIGGER 91 0\n!72 \n.\n{closing}.\n@1 STEP=MAIN_ACTION"), 1);
    let hand = t.opp_vm().hand;
    for (entity, source) in [(70, Some("EDR_493")), (71, Some("EDR_493")), (72, None)] {
        let slot = hand
            .iter()
            .find(|card| card.entity_id == entity)
            .expect("transformed slot stays in the opponent's hand");
        assert_eq!(slot.shifting_source_card_id.as_deref(), source);
        assert!(slot.card_id.is_none());
    }
    let row = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: t.match_started_at().expect("ranked scenario has a match"),
    };
    assert!(t
        .opponent_row_details("EDR_493", Some(&row))
        .played_reveals
        .is_empty());
    scenario::power(
        &mut parser,
        &mut t,
        &format!(">TRIGGER 91 0\n!70 \n.\n~71 {result}\n@1 STEP=MAIN_ACTION"),
        1,
    );
    let hand = t.opp_vm().hand;
    assert!(hand
        .iter()
        .all(|slot| slot.shifting_source_card_id.is_none()));
    assert_eq!(
        hand.iter()
            .find(|slot| slot.entity_id == 71)
            .expect("revealed slot stays in the opponent's hand")
            .card_id
            .as_deref(),
        Some(result)
    );
    let revealed = t.opponent_row_details("EDR_493", Some(&row)).played_reveals;
    assert_eq!(revealed.len(), 1);
    assert_eq!(revealed[0].card_id, result);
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
    assert_only_opp_discard(&t, "EDR_421");
    assert!(t.opp_vm().played.iter().all(|row| row.card_id != "TOY_914"));
}

#[test]
fn researcher_excludes_only_its_controllers_active_secrets_at_that_play() {
    use hm_contract::types::{CardQueryContext, MatchSide};

    let mut t = tracker_with([
        card("WW_432", 101939, 4, "MINION", "MAGE"),
        with_mechanic(card("EX1_287", 113, 3, "SPELL", "MAGE"), "SECRET"),
        with_mechanic(card("EX1_289", 621, 3, "SPELL", "MAGE"), "SECRET"),
    ]);
    let mut p = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut p) {
        t.on_power(&event);
    }
    let build = |t: &mut Tracker, n| {
        t.on_power(&PowerEvent::GameMeta {
            build_number: Some(n),
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            scenario_id: None,
        })
    };
    build(&mut t, 189384);
    run!(p, t, 1; "@1 STEP=MAIN_READY\n@1 TURN=6\n@2 CURRENT_EXCAVATE_TIER=2\n@3 CURRENT_EXCAVATE_TIER=2\n+50 WW_432\n:p=2\n:t=M\n:z=HAND\n+51 WW_432\n:p=1\n:t=M\n:z=HAND\n+52 WW_432\n:p=2\n:t=M\n:z=HAND\n+60 EX1_287\n:p=2\n:t=S\n:z=SECRET\n+61 EX1_289\n:p=1\n:t=S\n:z=SECRET\n+62\n:p=2\n:z=SECRET\n@1 STEP=MAIN_ACTION");
    let pool = |t: &Tracker, side, entity_id| {
        t.card_related_context(
            "WW_432",
            Some(&CardQueryContext {
                side,
                entity_id,
                match_started_at: t.match_started_at().unwrap(),
            }),
        )
        .dynamic
        .into_iter()
        .flat_map(|p| p.cards)
        .map(|c| c.card_id)
        .collect::<Vec<_>>()
    };
    assert_eq!(pool(&t, MatchSide::Opp, Some(50)).len(), 2);
    build(&mut t, 256589);
    assert_eq!(pool(&t, MatchSide::Opp, Some(50)), ["EX1_289"]);
    assert_eq!(pool(&t, MatchSide::Me, Some(51)), ["EX1_287"]);
    run!(p, t, 1; ">PLAY 50 0\n@50 z=PLAY\n>POWER 50 0\n+63 EX1_289\n:p=2\n:t=S\n:CREATOR=50\n:z=SECRET\n.\n.\n@60 z=GRAVEYARD\n@1 STEP=MAIN_ACTION");
    assert_eq!(pool(&t, MatchSide::Opp, None), ["EX1_289"]);
    assert_eq!(pool(&t, MatchSide::Opp, Some(52)), ["EX1_287"]);
    // 一张持续目标法术与三张未识别奥秘区实体同样占用槽位。
    run!(p, t, 1; "+64 AV_147\n:p=2\n:t=S\n:z=SECRET\n+65\n:p=2\n:z=SECRET\n+66\n:p=2\n:z=SECRET\n@1 STEP=MAIN_ACTION");
    assert!(pool(&t, MatchSide::Opp, Some(52)).is_empty());
    assert_eq!(pool(&t, MatchSide::Me, Some(51)), ["EX1_287"]);
    run!(p, t, 1; "@66 z=GRAVEYARD\n@1 STEP=MAIN_ACTION");
    assert_eq!(pool(&t, MatchSide::Opp, Some(52)), ["EX1_287"]);
    run!(p, t, 1; ">PLAY 52 0\n@52 z=PLAY\n.\n@1 STEP=MAIN_ACTION");
    assert_eq!(pool(&t, MatchSide::Opp, None), ["EX1_287"]);
}

#[test]
fn saddle_up_binds_the_pool_to_the_carrier_and_the_summons_to_the_spell() {
    use hm_contract::types::{CardQueryContext, MatchSide};

    let mut t = tracker_with([
        card("WW_812", 100178, 3, "SPELL", "HUNTER"),
        token("WW_812e", 100190, 0, "ENCHANTMENT", "HUNTER"),
        with_race(card("TSC_632", 72417, 1, "MINION", "NEUTRAL"), "BEAST"),
        with_race(card("RLK_711", 80663, 2, "MINION", "DEATHKNIGHT"), "BEAST"),
    ]);
    let mut p = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut p) {
        t.on_power(&event);
    }
    t.on_power(&PowerEvent::GameMeta {
        build_number: Some(256589),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    scenario::power(&mut p, &mut t,
        "@1 STEP=MAIN_READY\n@1 TURN=5\n+40 WW_812\n:p=2\n:t=S\n:z=HAND\n+41 TSC_632\n:p=2\n:t=M\n:z=PLAY\n+42 TSC_632\n:p=2\n:t=M\n:z=PLAY\n>PLAY 40 0\n@40 z=PLAY\n>POWER 40 0\n+50 WW_812e\n:p=2\n:t=ENCHANTMENT\n:CREATOR=40\n:ATTACHED=41\n:z=PLAY\n.\n@40 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION", 1);
    let q = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: t.match_started_at().unwrap(),
    };
    let preview = |t: &Tracker, entity_id| {
        t.card_related_context(
            "TSC_632",
            Some(&CardQueryContext {
                entity_id: Some(entity_id),
                ..q.clone()
            }),
        )
        .followup_discovers
        .into_iter()
        .any(|p| {
            p.title_key.as_deref() == Some("pop.saddleUpBeasts")
                && p.cards.iter().any(|c| c.card_id == "RLK_711")
        })
    };
    assert!(preview(&t, 41));
    assert!(!preview(&t, 42));
    let grant = |p: &mut hm_core::log::power::PowerLogParser, t: &mut Tracker, enchant| {
        scenario::power(p, t, &format!("+{enchant} WW_812e\n:p=2\n:t=ENCHANTMENT\n:CREATOR=40\n:ATTACHED=42\n:z=PLAY\n@1 STEP=MAIN_ACTION"), 1);
    };
    grant(&mut p, &mut t, 51);
    assert!(preview(&t, 42));
    scenario::power(&mut p, &mut t, "@42 SILENCED=1\n@1 STEP=MAIN_ACTION", 1);
    assert!(!preview(&t, 42));
    grant(&mut p, &mut t, 52);
    grant(&mut p, &mut t, 53);
    scenario::power(&mut p, &mut t, "@52 ATTACHED=0\n@1 STEP=MAIN_ACTION", 1);
    assert!(preview(&t, 42));
    scenario::power(&mut p, &mut t, "@53 ATTACHED=0\n@1 STEP=MAIN_ACTION", 1);
    assert!(!preview(&t, 42));
    grant(&mut p, &mut t, 54);
    scenario::power(
        &mut p,
        &mut t,
        "@42 z=HAND\n@42 z=PLAY\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(!preview(&t, 42));
    grant(&mut p, &mut t, 55);
    assert!(preview(&t, 42));
    scenario::power(
        &mut p,
        &mut t,
        "!42 RLK_711\n!42 TSC_632\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(!preview(&t, 42));
    assert!(preview(&t, 41));
    scenario::power(&mut p, &mut t,
        "@41 z=GRAVEYARD\n>TRIGGER 50 0\n+60 RLK_711\n:p=2\n:t=M\n:CREATOR=41\n:z=PLAY\n+61 RLK_711\n:p=2\n:t=M\n:CREATOR=42\n:z=PLAY\n+62 TSC_632\n:p=2\n:t=M\n:CREATOR=50\n:DISPLAYED_CREATOR=42\n:z=PLAY\n.\n>TRIGGER 41 0\n+63 TSC_632\n:p=2\n:t=M\n:CREATOR=41\n:z=PLAY\n.\n@50 z=GRAVEYARD\n@1 STEP=MAIN_ACTION", 1);
    assert!(!preview(&t, 41));
    let summons = t.opponent_row_details("WW_812", Some(&q)).later_summons;
    assert_eq!(
        summons
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["RLK_711"]
    );
}

#[test]
fn opposing_triggers_give_visible_cards_to_our_hand() {
    use hm_contract::types::{CardQueryContext, MatchSide};

    let mut tracker = tracker_with([
        token("ETC_098t", 94860, 2, "MINION", "NEUTRAL"),
        card("ETC_813", 90781, 3, "WEAPON", "SHAMAN"),
        card("BE_997", 132135, 2, "MINION", "NEUTRAL"),
    ]);
    let mut parser = hm_core::log::power::PowerLogParser::new();
    for event in scenario::ranked_header(&mut parser) {
        tracker.on_power(&event);
    }
    scenario::power(&mut parser, &mut tracker,
        "@1 STEP=MAIN_READY\n@1 TURN=4\n+45 ETC_098t\n:p=2\n:t=M\n:z=PLAY\n+46 BE_997\n:p=2\n:t=M\n:z=PLAY\n+47 ETC_098t\n:p=1\n:t=M\n:z=PLAY\n@1 STEP=MAIN_ACTION", 1);
    let q = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let gifts = |t: &Tracker, id: &str| {
        t.opponent_row_details(id, Some(&q))
            .trigger_gifts
            .into_iter()
            .map(|card| card.card_id)
            .collect::<Vec<_>>()
    };
    scenario::power(&mut parser, &mut tracker,
        ">TRIGGER 45 0\n+80 ETC_813\n:p=1\n:CREATOR=45\n:z=HAND\n+81 S_PRIEST_5\n:p=1\n:CREATOR=45\n:z=HAND\n+82 ETC_813\n:p=1\n:CREATOR=47\n:z=HAND\n.\n>TRIGGER 46 0\n+83 S_PRIEST_5\n:p=1\n:CREATOR=46\n:z=HAND\n.\n>TRIGGER 47 0\n+84 ETC_813\n:p=1\n:CREATOR=47\n:z=HAND\n.\n@1 STEP=MAIN_ACTION", 1);
    assert_eq!(gifts(&tracker, "ETC_098t"), ["ETC_813"]);
    assert_eq!(gifts(&tracker, "BE_997"), ["S_PRIEST_5"]);
    scenario::power(
        &mut parser,
        &mut tracker,
        "@80 DISPLAYED_CREATOR=47\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(gifts(&tracker, "ETC_098t").is_empty());
    assert_eq!(gifts(&tracker, "BE_997"), ["S_PRIEST_5"]);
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
    assert_only_opp_discard(&tracker, "LEG_CS3_028");
    assert_only_opp_discard(&tracker, "SCH_250");
    assert!(tracker
        .opp_vm()
        .played
        .iter()
        .all(|row| row.card_id != "BT_198"));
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
fn follow_the_ghosts_uses_the_exact_hand_attachment_for_one_turn() {
    use hm_contract::types::MatchSide;

    let mut tracker = tracker_with([
        card("CAP_802", 127062, 2, "SPELL", "PRIEST"),
        card("TOY_877", 105473, 4, "SPELL", "PRIEST"),
        token("CAP_802t", 127063, 2, "MINION", "PRIEST"),
        token("CAP_802e1", 132351, 0, "ENCHANTMENT", "PRIEST"),
    ]);
    let mut parser = scenario::game(&mut tracker, "41:TOY_877:1:HAND 42:TOY_877:1:HAND");
    tracker.on_power(&PowerEvent::GameMeta {
        build_number: Some(258741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_STANDARD".into()),
        scenario_id: None,
    });
    let pools = |tracker: &Tracker, entity, side| {
        tracker
            .card_related_context("TOY_877", Some(&scenario::ctx(side, Some(entity))))
            .followup_discovers
    };
    scenario::power(
        &mut parser,
        &mut tracker,
        "@1 TURN=3\n@2 CURRENT_PLAYER=1\n@3 CURRENT_PLAYER=0\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(pools(&tracker, 41, MatchSide::Me).is_empty());
    let grant = |parser: &mut _, tracker: &mut _, entity| {
        scenario::power(parser, tracker,
            &format!("+{entity} CAP_802e1\n:p=1\n:t=ENCHANTMENT\n:ATTACHED=41\n:z=PLAY\n@1 STEP=MAIN_ACTION"), 1);
    };
    grant(&mut parser, &mut tracker, 50);
    let output = pools(&tracker, 41, MatchSide::Me);
    assert_eq!(output.len(), 1);
    assert_eq!(
        output[0].title_key.as_deref(),
        Some("pop.pool_summonMinion")
    );
    assert_eq!(output[0].cards.len(), 1);
    assert_eq!(output[0].cards[0].card_id, "CAP_802t");
    assert!(pools(&tracker, 42, MatchSide::Me).is_empty());
    assert!(pools(&tracker, 41, MatchSide::Opp).is_empty());
    scenario::power(
        &mut parser,
        &mut tracker,
        "@1 TURN=5\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(pools(&tracker, 41, MatchSide::Me).is_empty());
    grant(&mut parser, &mut tracker, 51);
    assert_eq!(pools(&tracker, 41, MatchSide::Me).len(), 1);
    scenario::power(
        &mut parser,
        &mut tracker,
        "@51 ATTACHED=0\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(pools(&tracker, 41, MatchSide::Me).is_empty());
    grant(&mut parser, &mut tracker, 52);
    scenario::power(
        &mut parser,
        &mut tracker,
        "@41 z=DECK\n@41 z=HAND\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(pools(&tracker, 41, MatchSide::Me).is_empty());
}

fn footsteps_match() -> (hm_core::log::power::PowerLogParser, Tracker) {
    let mut tracker = tracker_with([
        card("CAP_002", 127041, 1, "SPELL", "ROGUE"),
        card("GVG_109", 99104, 2, "MINION", "NEUTRAL"),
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
    scenario::power(
        &mut parser,
        &mut tracker,
        "+5 HERO_08\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=5\n@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n\
         +45 CAP_002\n:p=2\n:z=GRAVEYARD\n+51 GVG_109\n:t=M\n:p=2\n:z=HAND\n+50 GVG_109\n:t=M\n:p=2\n:z=HAND\n\
         >PLAY 50 0\n@50 z=PLAY\n>POWER 50 0\n\
         +60 CAP_002e\n:p=2\n:t=ENCHANTMENT\n:ATTACHED=51\n:CREATOR=45\n:z=PLAY\n\
         +70\n:p=2\n:z=HAND\n@70 DISPLAYED_CREATOR=50\n+71\n:p=2\n:z=HAND\n@71 DISPLAYED_CREATOR=50\n\
         +80 CAP_101e2\n:t=ENCHANTMENT\n:p=2\n:ATTACHED=3\n:CREATOR=50\n:z=PLAY\n\
         @80 TAG_SCRIPT_DATA_NUM_1=70\n@80 TAG_SCRIPT_DATA_NUM_2=127041\n@1 STEP=MAIN_ACTION",
        1,
    );
    (parser, tracker)
}

#[test]
fn repeated_footsteps_matches_the_selected_hand_and_its_physical_carrier() {
    use hm_contract::types::{CardQueryContext, MatchSide};
    let (mut parser, mut tracker) = footsteps_match();
    let source = |tracker: &Tracker, entity| {
        tracker
            .opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == entity)
            .unwrap()
            .creator_card_id
    };
    assert_ne!(
        source(&tracker, 70).as_deref(),
        Some("CAP_002"),
        "another copy carries the enchant"
    );
    scenario::power(
        &mut parser,
        &mut tracker,
        "@80 TAG_SCRIPT_DATA_NUM_2=127013\n@60 ATTACHED=50\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_ne!(
        source(&tracker, 70).as_deref(),
        Some("CAP_002"),
        "different Follow spell"
    );
    scenario::power(
        &mut parser,
        &mut tracker,
        "@80 TAG_SCRIPT_DATA_NUM_2=127041\n@1 STEP=MAIN_ACTION",
        1,
    );
    scenario::power(&mut parser, &mut tracker, ".\n.\n@1 STEP=MAIN_ACTION", 1);
    assert_eq!(source(&tracker, 70).as_deref(), Some("CAP_002"));
    assert_ne!(source(&tracker, 71).as_deref(), Some("CAP_002"));
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: Some(70),
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let slot = tracker
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 70)
        .unwrap();
    assert!(slot.card_id.is_none());
    let pool = tracker
        .card_related_context("CAP_002", Some(&query))
        .dynamic
        .unwrap();
    assert!(pool.cards.iter().any(|c| c.card_id == "M_STEALTH_MAGE"));
    assert!(!pool.cards.iter().any(|c| c.card_id == "M_STEALTH_ROGUE"));
    scenario::power(
        &mut parser,
        &mut tracker,
        "~70 M_STEALTH_MAGE\n~80 CAP_101e2\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(
        tracker
            .card_related_context("M_STEALTH_MAGE", Some(&query))
            .followup_discovers[0]
            .title_key
            .as_deref(),
        Some("pop.followupStealth")
    );
    scenario::power(
        &mut parser,
        &mut tracker,
        "@71 DISPLAYED_CREATOR=51\n~71 M_STEALTH_MAGE\n@80 TAG_SCRIPT_DATA_NUM_1=71\n@1 STEP=MAIN_ACTION",
        1,
    );
    let other = CardQueryContext {
        entity_id: Some(71),
        ..query.clone()
    };
    assert!(tracker
        .card_related_context("M_STEALTH_MAGE", Some(&other))
        .followup_discovers
        .is_empty());
    scenario::power(
        &mut parser,
        &mut tracker,
        "@80 TAG_SCRIPT_DATA_NUM_1=70\n@1 STEP=MAIN_ACTION",
        1,
    );
    scenario::power(
        &mut parser,
        &mut tracker,
        "@80 z=GRAVEYARD\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(tracker
        .card_related_context("M_STEALTH_MAGE", Some(&query))
        .followup_discovers
        .is_empty());
    assert_eq!(
        source(&tracker, 70).as_deref(),
        Some("CAP_002"),
        "the generation source survives effect expiry"
    );
    let row_query = CardQueryContext {
        entity_id: None,
        ..query
    };
    tracker.on_power(&PowerEvent::UnchosenHandOptions {
        target: 70,
        source: 50,
        source_card: "GVG_109".into(),
        cards: vec!["M_STEALTH_ROGUE".into(), "UNKNOWN_TO_CATALOG".into()],
        cost_delta: None,
    });
    let row = tracker.opponent_row_details("GVG_109", Some(&row_query));
    assert!(row
        .followup_discovers
        .iter()
        .any(|g| g.title_key.as_deref() == Some("pop.footstepsPoolAtPlay")));
    assert_eq!(
        row.discover_selected
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["M_STEALTH_MAGE"]
    );
    scenario::power(
        &mut parser,
        &mut tracker,
        ">PLAY 51 0\n@51 z=PLAY\n.\n@1 STEP=MAIN_ACTION",
        1,
    );
    let row = tracker.opponent_row_details("GVG_109", Some(&row_query));
    assert!(row.discover_selected.is_empty());
    assert_eq!(
        row.earlier_discover_selected
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["M_STEALTH_MAGE"]
    );
    assert_eq!(row.followup_discovers.len(), 1);
    let earlier = &row.followup_discovers[0];
    assert_eq!(
        earlier.title_key.as_deref(),
        Some("pop.footstepsEarlierUnchosen")
    );
    assert_eq!(earlier.cards[0].card_id, "M_STEALTH_ROGUE");
    assert_eq!(earlier.unknown_count, Some(1));
}

#[test]
fn footsteps_history_follows_a_public_exit_and_retracts_a_conflicting_creator() {
    use hm_contract::types::{CardQueryContext, MatchSide};
    for (event, expected) in [
        ("~70 M_STEALTH_MAGE\n:z=PLAY", Some("M_STEALTH_MAGE")),
        ("~70 M_STEALTH_MAGE\n:z=GRAVEYARD", Some("M_STEALTH_MAGE")),
        ("~70 M_STEALTH_MAGE\n@70 DISPLAYED_CREATOR=51", None),
    ] {
        let (mut parser, mut tracker) = footsteps_match();
        scenario::power(
            &mut parser,
            &mut tracker,
            "@60 ATTACHED=50\n.\n.\n@1 STEP=MAIN_ACTION",
            1,
        );
        let query = CardQueryContext {
            side: MatchSide::Opp,
            entity_id: None,
            match_started_at: tracker.match_started_at().unwrap(),
        };
        let before = tracker.opponent_row_details("GVG_109", Some(&query));
        assert!(!before.followup_discovers.is_empty());
        assert!(before.discover_selected.is_empty());
        scenario::power(
            &mut parser,
            &mut tracker,
            &format!("{event}\n@1 STEP=MAIN_ACTION"),
            1,
        );
        let row = tracker.opponent_row_details("GVG_109", Some(&query));
        assert_eq!(
            row.discover_selected.first().map(|c| c.card_id.as_str()),
            expected,
            "{event}"
        );
        if expected.is_none() {
            assert!(row.followup_discovers.is_empty());
            let hand = CardQueryContext {
                entity_id: Some(70),
                ..query
            };
            assert!(tracker
                .card_related_context("M_STEALTH_MAGE", Some(&hand))
                .followup_discovers
                .is_empty());
        }
    }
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
fn larva_keeps_its_zerg_pool_only_on_the_attached_hand_entity() {
    use hm_contract::types::{DynamicRelatedVM, MatchSide};

    let faces = |pool: Option<DynamicRelatedVM>| {
        let mut cards = pool
            .unwrap()
            .cards
            .into_iter()
            .map(|card| card.card_id)
            .collect::<Vec<_>>();
        cards.sort();
        cards
    };
    let mut tracker = tracker_with([
        card("HERO_05", 31, 0, "HERO", "HUNTER"),
        with_mechanic(card("SC_003", 112834, 3, "MINION", "HUNTER"), "ZERG"),
        with_mechanic(card("SC_009", 112862, 4, "MINION", "DEMONHUNTER"), "ZERG"),
        with_mechanic(card("SC_012", 112872, 2, "MINION", "HUNTER"), "ZERG"),
        with_mechanic(card("SC_015", 113576, 3, "SPELL", "HUNTER"), "ZERG"),
        with_mechanic(token("SC_003t", 113569, 1, "MINION", "HUNTER"), "ZERG"),
        card("TOY_382", 103493, 3, "MINION", "PRIEST"),
    ]);
    let mut parser = scenario::game(&mut tracker, "41:SC_003t:1:HAND 42:SC_009:1:HAND");
    tracker.cs.heroes.insert(1, "HERO_05".into());
    tracker.on_power(&PowerEvent::GameMeta {
        build_number: Some(258741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    let side = MatchSide::Me;
    let detail = |tracker: &Tracker, face, entity| {
        tracker.card_related_context(face, Some(&scenario::ctx(side, Some(entity))))
    };
    let expected = ["SC_009", "SC_012"];
    assert_eq!(
        faces(tracker.dynamic_related_for("SC_003", side, None)),
        expected
    );
    let initial = detail(&tracker, "SC_003t", 41);
    assert_eq!(faces(initial.dynamic), expected);
    assert!(initial.next_hand_form.is_none());

    scenario::power(
        &mut parser, &mut tracker,
        ">TRIGGER 41 0\n!41 SC_009\n+51 SC_003te\n:p=1\n:t=ENCHANTMENT\n:40=41\n:z=PLAY\n.\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(
        faces(detail(&tracker, "SC_009", 41).next_hand_form),
        expected
    );
    assert!(detail(&tracker, "SC_009", 42).next_hand_form.is_none());
    scenario::power(
        &mut parser, &mut tracker,
        ">TRIGGER 51 0\n@51 z=REMOVEDFROMGAME\n!41 SC_012\n+52 SC_003te\n:p=1\n:t=ENCHANTMENT\n:ATTACHED=41\n:z=PLAY\n.\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(
        faces(detail(&tracker, "SC_012", 41).next_hand_form),
        expected
    );
    scenario::power(
        &mut parser,
        &mut tracker,
        "@52 40=0\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(detail(&tracker, "SC_012", 41).next_hand_form.is_none());
}

#[test]
fn specimen_jar_shows_the_confirmed_contents_of_each_live_entity() {
    use hm_contract::types::MatchSide;

    let mut tracker = tracker_with([
        token("TLC_841t", 120598, 1, "MINION", "DEMONHUNTER"),
        card("SC_012", 112872, 2, "MINION", "HUNTER"),
        token("CAP_802t", 127063, 2, "MINION", "PRIEST"),
        card("TOY_877", 105473, 4, "SPELL", "PRIEST"),
    ]);
    let mut parser = scenario::game(
        &mut tracker,
        "41:TLC_841t:1:HAND 42:TLC_841t:1:HAND 43::2:HAND 49:SC_012:1:HAND",
    );
    tracker.on_power(&PowerEvent::GameMeta {
        build_number: Some(258741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_STANDARD".into()),
        scenario_id: None,
    });
    let contents = |tracker: &Tracker, side, entity| {
        tracker
            .card_related_context("TLC_841t", Some(&scenario::ctx(side, Some(entity))))
            .dynamic
            .map(|pool| {
                assert_eq!(pool.cards.len(), 1);
                pool.cards[0].card_id.clone()
            })
    };
    let mine = MatchSide::Me;
    let opp = MatchSide::Opp;
    assert!(contents(&tracker, mine, 41).is_none());
    scenario::power(
        &mut parser, &mut tracker,
        "@41 2921=112872\n@42 TAG_SCRIPT_DATA_NUM_6=127063\n@43 2921=112872\n+44 TLC_841t\n:p=2\n:t=M\n:z=PLAY\n:2921=127063\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(contents(&tracker, mine, 41).as_deref(), Some("SC_012"));
    assert_eq!(contents(&tracker, mine, 42).as_deref(), Some("CAP_802t"));
    assert_eq!(contents(&tracker, opp, 44).as_deref(), Some("CAP_802t"));
    assert!(contents(&tracker, opp, 41).is_none());
    assert!(contents(&tracker, opp, 43).is_none());
    assert!(tracker
        .dynamic_related_for("TLC_841t", mine, None)
        .is_none());

    scenario::power(
        &mut parser, &mut tracker,
        "@41 z=PLAY\n@42 2921=120598\n!49 TLC_841t\n:p=1\n:t=M\n:z=HAND\n:2921=127063\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert_eq!(contents(&tracker, mine, 41).as_deref(), Some("SC_012"));
    assert!(contents(&tracker, mine, 42).is_none());
    assert_eq!(contents(&tracker, mine, 49).as_deref(), Some("CAP_802t"));
    scenario::power(
        &mut parser, &mut tracker,
        "@41 2921=105473\n@44 z=GRAVEYARD\n@44 z=PLAY\n@49 TAG_SCRIPT_DATA_NUM_6=0\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(contents(&tracker, mine, 41).is_none());
    assert!(contents(&tracker, opp, 44).is_none());
    assert!(contents(&tracker, mine, 49).is_none());
    scenario::power(
        &mut parser,
        &mut tracker,
        "@44 2921=112872\n!41 SC_012\n!41 TLC_841t\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(contents(&tracker, mine, 41).is_none());
    assert_eq!(contents(&tracker, opp, 44).as_deref(), Some("SC_012"));
    scenario::power(
        &mut parser,
        &mut tracker,
        "@44 188=1\n@44 2921=112872\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(contents(&tracker, opp, 44).is_none());
}

#[test]
fn toru_binds_untagged_jars_in_target_order_without_revealing_an_unknown_minion() {
    use hm_contract::types::MatchSide;

    for (player, side) in [(1, MatchSide::Me), (2, MatchSide::Opp)] {
        let mut tracker = tracker_with([
            card("TLC_841", 119755, 8, "MINION", "DEMONHUNTER"),
            token("TLC_841t", 120598, 1, "MINION", "DEMONHUNTER"),
            card("SC_012", 112872, 2, "MINION", "HUNTER"),
            token("CAP_802t", 127063, 2, "MINION", "PRIEST"),
        ]);
        let mut parser = scenario::game(
            &mut tracker,
            &format!("40:TLC_841:{player}:HAND 41:CAP_802t:{player}:HAND 42:SC_012:{player}:HAND 43::{player}:HAND"),
        );
        if player == 2 {
            scenario::power(
                &mut parser,
                &mut tracker,
                "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1",
                1,
            );
        }
        let face = if player == 1 { "TLC_841t" } else { "" };
        scenario::power(
            &mut parser,
            &mut tracker,
            &format!(
                ">PLAY 40 0\n@40 z=PLAY\n>POWER 40 0\n\
                 SUB_SPELL_START - SpellPrefabGUID=Fixture:0 Source=40 TargetCount=3\n\
                 Targets[0] = 42\nTargets[1] = 43\nTargets[2] = 41\n\
                 @41 z=SETASIDE\n@43 z=REMOVEDFROMGAME\n@42 z=SETASIDE\nSUB_SPELL_END\n\
                 +80 {face}\n:p={player}\n:t=M\n:z=HAND\n:DISPLAYED_CREATOR=40\n\
                 +81 {face}\n:p={player}\n:t=M\n:z=HAND\n:DISPLAYED_CREATOR=40\n\
                 +82 {face}\n:p={player}\n:t=M\n:z=SETASIDE\n:DISPLAYED_CREATOR=40\n\
                 @82 z=HAND\n.\n.\n@1 STEP=MAIN_ACTION"
            ),
            1,
        );
        let contents = |tracker: &Tracker, entity| {
            tracker
                .card_related_context("TLC_841t", Some(&scenario::ctx(side, Some(entity))))
                .dynamic
                .and_then(|pool| pool.cards.into_iter().next())
                .map(|card| card.card_id)
        };
        assert_eq!(
            contents(&tracker, 80).as_deref(),
            Some("SC_012"),
            "{side:?}"
        );
        assert_eq!(contents(&tracker, 81), None, "{side:?}");
        assert_eq!(
            contents(&tracker, 82).as_deref(),
            Some("CAP_802t"),
            "{side:?}"
        );

        if player == 2 {
            scenario::power(
                &mut parser,
                &mut tracker,
                "~80 TLC_841t\n:p=2\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION",
                1,
            );
        }
        scenario::power(
            &mut parser,
            &mut tracker,
            "@80 z=PLAY\n@82 2921=112872\n@1 STEP=MAIN_ACTION",
            1,
        );
        assert_eq!(
            contents(&tracker, 80).as_deref(),
            Some("SC_012"),
            "{side:?}"
        );
        assert_eq!(
            contents(&tracker, 82).as_deref(),
            Some("SC_012"),
            "{side:?}"
        );
        scenario::power(
            &mut parser,
            &mut tracker,
            "@80 2921=0\n@1 STEP=MAIN_ACTION",
            1,
        );
        assert_eq!(contents(&tracker, 80), None, "{side:?}");
    }
}

#[test]
fn toru_keeps_resolutions_separate_and_uses_explicit_jar_tags_first() {
    use hm_contract::types::MatchSide;

    for (second_tag, expected) in [
        ("", Some("CAP_802t")),
        (":2921=112872\n", Some("SC_012")),
        (":2921=0\n", None),
    ] {
        let mut tracker = tracker_with([
            card("TLC_841", 119755, 8, "MINION", "DEMONHUNTER"),
            token("TLC_841t", 120598, 1, "MINION", "DEMONHUNTER"),
            card("SC_012", 112872, 2, "MINION", "HUNTER"),
            token("CAP_802t", 127063, 2, "MINION", "PRIEST"),
        ]);
        let mut parser = scenario::game(
            &mut tracker,
            "40:TLC_841:1:HAND 41:SC_012:1:HAND 42:CAP_802t:1:HAND 43:SC_012:1:HAND",
        );
        scenario::power(
            &mut parser,
            &mut tracker,
            &format!(
                ">PLAY 40 0\n@40 z=PLAY\n>POWER 40 0\n\
             +80 TLC_841t\n:p=1\n:t=M\n:z=HAND\n:CREATOR=40\n\
             SUB_SPELL_START - SpellPrefabGUID=Fixture:0 Source=40 TargetCount=2\n\
             Targets[0] = 41\n@41 z=SETASIDE\nSUB_SPELL_END\n\
             SUB_SPELL_START - SpellPrefabGUID=Fixture:0 Source=40 TargetCount=1\n\
             Targets[0] = 42\n@42 z=SETASIDE\nSUB_SPELL_END\n\
             +81 TLC_841t\n:p=1\n:t=M\n:z=HAND\n:CREATOR=40\n{second_tag}\
             SUB_SPELL_START - SpellPrefabGUID=Fixture:0 Source=40 TargetCount=2\n\
             Targets[0] = 43\nTargets[1] = 43\n@43 z=SETASIDE\nSUB_SPELL_END\n\
             +82 TLC_841t\n:p=1\n:t=M\n:z=HAND\n:DISPLAYED_CREATOR=40\n\
             +83 TLC_841t\n:p=1\n:t=M\n:z=HAND\n:DISPLAYED_CREATOR=40\n\
             SUB_SPELL_START - SpellPrefabGUID=Fixture:0 Source=40 TargetCount=1\n\
             Targets[0] = 41\nSUB_SPELL_END\n\
             +84 TLC_841t\n:p=1\n:t=M\n:z=HAND\n:DISPLAYED_CREATOR=40\n.\n.\n@1 STEP=MAIN_ACTION"
            ),
            1,
        );
        let contents = |entity| {
            tracker
                .card_related_context(
                    "TLC_841t",
                    Some(&scenario::ctx(MatchSide::Me, Some(entity))),
                )
                .dynamic
                .and_then(|pool| pool.cards.into_iter().next())
                .map(|card| card.card_id)
        };
        assert_eq!(contents(80), None);
        assert_eq!(contents(81).as_deref(), expected, "{second_tag}");
        assert_eq!(contents(82), None);
        assert_eq!(contents(83), None);
        assert_eq!(contents(84), None);
    }
}

#[test]
fn toru_never_borrows_a_jar_from_an_unclosed_effect() {
    use hm_contract::types::MatchSide;

    let mut tracker = tracker_with([
        card("TLC_841", 119755, 8, "MINION", "DEMONHUNTER"),
        token("TLC_841t", 120598, 1, "MINION", "DEMONHUNTER"),
        card("SC_012", 112872, 2, "MINION", "HUNTER"),
        token("CAP_802t", 127063, 2, "MINION", "PRIEST"),
    ]);
    let mut parser = scenario::game(
        &mut tracker,
        "40:TLC_841:1:HAND 41:SC_012:1:HAND 42:CAP_802t:1:HAND",
    );
    scenario::power(
        &mut parser,
        &mut tracker,
        ">PLAY 40 0\n@40 z=PLAY\n>POWER 40 0\n\
         SUB_SPELL_START - SpellPrefabGUID=Fixture:0 Source=40 TargetCount=1\n\
         Targets[0] = 41\n@41 z=SETASIDE\nSUB_SPELL_END\n\
         SUB_SPELL_START - SpellPrefabGUID=Fixture:1 Source=40 TargetCount=1\n\
         Targets[0] = 42\n@42 z=SETASIDE\n\
         +80 TLC_841t\n:p=1\n:t=M\n:z=HAND\n:CREATOR=40\n.\n.\n@1 STEP=MAIN_ACTION",
        1,
    );
    assert!(tracker
        .card_related_context("TLC_841t", Some(&scenario::ctx(MatchSide::Me, Some(80))))
        .dynamic
        .is_none());
}

#[test]
fn chalk_artist_separates_drawn_minions_from_legendary_replacements() {
    use hm_contract::types::{MatchSide, OppHandOrigin, PoolSource};
    use hm_core::deckstring::DeckDefinition;

    let source = "TOY_388";
    let mut t = tracker_with([
        card(source, 103_566, 4, "MINION", "MAGE"),
        with_rarity(card("S_LEG", 103_001, 4, "SPELL", "MAGE"), "LEGENDARY"),
        with_rarity(
            token("M_LEG_TOKEN", 103_002, 0, "MINION", "NEUTRAL"),
            "LEGENDARY",
        ),
    ]);
    let mut p = scenario::game(&mut t, "80:TOY_388:2:HAND 90::2:DECK 91::2:DECK 92::2:DECK");
    t.on_power(&PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_STANDARD".into()),
        scenario_id: None,
    });
    t.set_active_deck(&scenario::deck_code(&DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: vec![(103_566, 1), (2001, 1), (2101, 1)],
        sideboards: Vec::new(),
    }))
    .expect("active deck");
    let pool = t.dynamic_related_for(source, MatchSide::Me, None).unwrap();
    let branches = pool.branches.unwrap();
    let draw = branches
        .iter()
        .find(|b| b.pool_source == Some(PoolSource::Deck))
        .expect("known deck minions");
    let draw_ids: Vec<_> = draw.cards.iter().map(|c| c.card_id.as_str()).collect();
    assert_eq!(want(&draw_ids), want(&[source, "M_MAGE_2"]));
    let replacement = branches.iter().find(|b| b.pool_source.is_none()).unwrap();
    let legendary = want(&["M_LEG_NEU", "M_LEG_WARLOCK"]);
    let ids: Vec<_> = replacement
        .cards
        .iter()
        .map(|c| c.card_id.as_str())
        .collect();
    assert_eq!(want(&ids), legendary);

    scenario::power(
        &mut p,
        &mut t,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
         @90 z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         @91 z=HAND\nCHANGE_ENTITY - Updating Entity=91 CardID=\n\
         @91 DISPLAYED_CREATOR=80\n.\n.\n@90 DISPLAYED_CREATOR=80\n@92 z=HAND\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let hand = t.opp_vm().hand;
    for entity in [90, 91, 92] {
        let slot = hand.iter().find(|card| card.entity_id == entity).unwrap();
        assert_eq!(slot.origin, OppHandOrigin::Drawn);
        assert!(slot.card_id.is_none());
        assert_eq!(slot.live_creator_pool, (entity == 91).then_some(true));
        assert_eq!(
            slot.creator_card_id.as_deref(),
            (entity == 91).then_some(source)
        );
        assert_eq!(
            slot.known_card_type.as_deref(),
            (entity == 91).then_some("MINION")
        );
        assert_eq!(
            slot.known_rarity.as_deref(),
            (entity == 91).then_some("LEGENDARY")
        );
        assert!(slot.generation_cost.is_none());
    }
    let detail = t.card_related_context(source, Some(&scenario::ctx(MatchSide::Opp, Some(91))));
    let pool = detail
        .dynamic
        .expect("explicitly attributed hand replacement");
    assert!(pool.branches.is_none());
    let ids: Vec<_> = pool.cards.iter().map(|c| c.card_id.as_str()).collect();
    assert_eq!(want(&ids), legendary);

    scenario::power(
        &mut p,
        &mut t,
        "@91 DISPLAYED_CREATOR=0\n@1 STEP=MAIN_ACTION",
        usize::MAX,
    );
    let hand = t.opp_vm().hand;
    let slot = hand.iter().find(|card| card.entity_id == 91).unwrap();
    assert!(slot.live_creator_pool.is_none());
    assert!(slot.known_rarity.is_none());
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
    assert_only_opp_discard(&tracker, "S_PRIEST_5");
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
    fn related_groups_in(
        &self,
        card_id: &str,
        scope: Option<hm_core::cards_db::RelatedParentScope>,
    ) -> hm_core::cards_db::RelatedGroups {
        self.0.related_groups_in(card_id, scope)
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

#[test]
fn malygos_offers_only_the_nine_upgraded_spells_to_either_class() {
    use hm_contract::types::MatchSide;

    let spells = [
        "DRG_270t1",
        "DRG_270t11",
        "DRG_270t2",
        "DRG_270t4",
        "DRG_270t5",
        "DRG_270t6",
        "DRG_270t7",
        "DRG_270t8",
        "DRG_270t9",
    ];
    let mut t = tracker_with(
        spells
            .into_iter()
            .enumerate()
            .map(|(index, id)| token(id, 80_000 + index as i64, 1, "SPELL", "MAGE"))
            .chain([
                card("DRG_270", 56_161, 5, "MINION", "MAGE"),
                token("DRG_270t6t", 56_373, 1, "MINION", "NEUTRAL"),
                card("CS2_029", 315, 4, "SPELL", "MAGE"),
            ]),
    );
    let mut parser = scenario::game(&mut t, "");
    t.on_power(&PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    for side in [MatchSide::Me, MatchSide::Opp] {
        let pool = t.dynamic_related_for("DRG_270", side, None).unwrap();
        let mut ids: Vec<_> = pool
            .cards
            .iter()
            .map(|card| card.card_id.as_str())
            .collect();
        ids.sort_unstable();
        assert_eq!(ids, spells);
    }

    scenario::power(
        &mut parser,
        &mut t,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
        +80 DRG_270\n:t=M\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n\
        >POWER 80 0\n+90\n:p=2\n:z=HAND\n:CREATOR=80\n.\n.\n",
        1,
    );
    let opp = t.opp_vm();
    let slot = opp.hand.iter().find(|slot| slot.entity_id == 90).unwrap();
    assert!(slot.card_id.is_none());
    assert_eq!(slot.creator_card_id.as_deref(), Some("DRG_270"));
    let query = scenario::ctx(MatchSide::Opp, Some(90));
    let hand = t.card_related_context("DRG_270", Some(&query));
    let pool = hand
        .dynamic
        .expect("the anonymous card has a verified source");
    let mut ids: Vec<_> = pool
        .cards
        .iter()
        .map(|card| card.card_id.as_str())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, spells);
}

#[test]
fn garroshs_gift_stays_fixed_and_marks_its_product_temporary() {
    use hm_contract::types::MatchSide;

    let mut t = tracker_with([
        card("GIFT_07", 103_660, 1, "SPELL", "WARRIOR"),
        card("CS2_108", 785, 1, "SPELL", "WARRIOR"),
        card("EX1_407", 75, 5, "SPELL", "WARRIOR"),
        card("EX1_606", 1023, 2, "SPELL", "WARRIOR"),
        token("SCH_259t", 62_233, 0, "SPELL", "NEUTRAL"),
    ]);
    let mut p = scenario::game(&mut t, "");
    t.on_power(&PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    assert_eq!(ids(&t, "GIFT_07"), want(&["CS2_108", "EX1_407", "EX1_606"]));
    scenario::power(
        &mut p,
        &mut t,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
        +80 GIFT_07\n:t=S\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n\
        >POWER 80 0\n+90\n:p=2\n:z=HAND\n:CREATOR=80\n.\n@80 z=GRAVEYARD\n.\n\
        +91\n:p=2\n:z=DECK\n@91 z=HAND\n",
        1,
    );
    let cards = t.opp_vm().hand;
    let gift_card = cards.iter().find(|slot| slot.entity_id == 90).unwrap();
    assert!(gift_card.card_id.is_none());
    assert_eq!(gift_card.temporary, Some(true));
    assert_eq!(gift_card.live_creator_pool, Some(true));
    assert_eq!(
        cards
            .iter()
            .find(|slot| slot.entity_id == 91)
            .unwrap()
            .temporary,
        None
    );
    let query = scenario::ctx(MatchSide::Opp, Some(90));
    let pool = t
        .card_related_context("GIFT_07", Some(&query))
        .dynamic
        .unwrap();
    let mut got: Vec<_> = pool.cards.into_iter().map(|card| card.card_id).collect();
    got.sort_unstable();
    assert_eq!(Some(got), want(&["CS2_108", "EX1_407", "EX1_606"]));
    scenario::power(&mut p, &mut t, "@90 3630=0\n", 1);
    assert_eq!(
        t.opp_vm()
            .hand
            .iter()
            .find(|slot| slot.entity_id == 90)
            .unwrap()
            .temporary,
        None
    );
}

#[test]
fn osks_deathrattle_face_applies_the_discount_for_its_own_play() {
    use hm_contract::types::MatchSide;

    let mut t = tracker_with([
        card("TLC_452", 117_956, 6, "MINION", "MAGE"),
        token("TLC_452t4", 121_299, 6, "MINION", "MAGE"),
        with_mechanic(
            card("DR_PICK", 88_001, 5, "MINION", "NEUTRAL"),
            "DEATHRATTLE",
        ),
        with_mechanic(card("DR_MAGE", 88_002, 3, "MINION", "MAGE"), "DEATHRATTLE"),
    ]);
    let mut p = scenario::game(&mut t, "");
    t.on_power(&PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    t.cs.heroes.insert(1, "HERO_08".into());
    t.cs.heroes.insert(2, "HERO_09".into());
    assert!(ids(&t, "TLC_452").is_none());
    assert_eq!(ids(&t, "TLC_452t4"), want(&["DR_MAGE", "DR_PICK"]));
    scenario::power(
        &mut p,
        &mut t,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
        +80 TLC_452t4\n:t=M\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n\
        >POWER 80 0\n+90 DR_PICK\n:t=M\n:p=2\n:z=HAND\n:CREATOR=80\n.\n.\n",
        1,
    );
    let cards = t.opp_vm().hand;
    let product = cards.iter().find(|slot| slot.entity_id == 90).unwrap();
    assert_eq!(product.card_id.as_deref(), Some("DR_PICK"));
    assert_eq!(product.cost, Some(2));
    let query = scenario::ctx(MatchSide::Opp, None);
    let details = t.opponent_row_details("TLC_452t4", Some(&query));
    let pool = details.dynamic.unwrap();
    assert_eq!(pool.cards.len(), 1);
    assert_eq!(pool.cards[0].card_id, "DR_PICK");
    assert_eq!(pool.cards[0].generation_discount, Some(3));

    t.cs.heroes.insert(2, "HERO_08".into());
    let preview = t
        .dynamic_related_for("TLC_452t4", MatchSide::Opp, None)
        .unwrap();
    assert!(preview.cards.iter().any(|card| card.card_id == "DR_MAGE"));
    let history = t
        .opponent_row_details("TLC_452t4", Some(&query))
        .dynamic
        .unwrap();
    assert_eq!(history.cards.len(), 1);
    assert_eq!(history.cards[0].card_id, "DR_PICK");
}

#[test]
fn relics_count_each_resolved_cast_and_keep_xymoxs_direct_results() {
    use hm_contract::types::MatchSide;

    let mut t = tracker_with([
        card("REV_937t", 84_549, 8, "MINION", "DEMONHUNTER"),
        card("REV_943", 77_616, 3, "SPELL", "DEMONHUNTER"),
        card("REV_834", 78_469, 1, "SPELL", "DEMONHUNTER"),
        card("REV_508", 78_122, 5, "SPELL", "DEMONHUNTER"),
    ]);
    let mut p = scenario::game(&mut t, "");
    t.on_power(&PowerEvent::GameMeta {
        build_number: Some(258_741),
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        scenario_id: None,
    });
    let count = |t: &Tracker| t.counters_vm().unwrap().opp_relic;
    assert_eq!(count(&t), 0);
    scenario::power(
        &mut p, &mut t,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
        +80 REV_937t\n:t=M\n:p=2\n:z=HAND\n+81 GEN_SRC\n:t=M\n:p=2\n:z=PLAY\n\
        >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
        +90 REV_943\n:t=S\n:p=2\n:z=SETASIDE\n@90 z=PLAY\n>POWER 90 0\n.\n>POWER 90 0\n.\n@90 z=GRAVEYARD\n\
        +91 REV_834\n:t=S\n:p=2\n:z=SETASIDE\n@91 z=PLAY\n>POWER 91 0\n.\n@91 z=GRAVEYARD\n\
        +92 REV_508\n:t=S\n:p=2\n:z=SETASIDE\n@92 z=PLAY\n>POWER 92 0\n\
        >TRIGGER 81 0\n+93 REV_943\n:t=S\n:p=2\n:z=SETASIDE\n@93 z=PLAY\n>POWER 93 0\n.\n@93 z=GRAVEYARD\n.\n\
        .\n@92 z=GRAVEYARD\n.\n.\n",
        1,
    );
    assert_eq!(count(&t), 4);
    let query = scenario::ctx(MatchSide::Opp, None);
    let played = t.opponent_row_details("REV_937t", Some(&query));
    let revealed: Vec<_> = played
        .played_reveals
        .iter()
        .map(|c| c.card_id.as_str())
        .collect();
    assert_eq!(revealed, ["REV_943", "REV_834", "REV_508"]);

    scenario::power(
        &mut p, &mut t,
        "+94 REV_943\n:t=S\n:p=2\n:z=HAND\n>PLAY 94 0\n@94 z=PLAY\n>POWER 94 0\n.\n@94 z=GRAVEYARD\n.\n\
        +95 REV_834\n:t=S\n:p=2\n:z=HAND\n>PLAY 95 0\n@95 z=PLAY\n>POWER 95 0\n.\n@95 COUNTER=1\n@95 z=GRAVEYARD\n.\n",
        1,
    );
    assert_eq!(count(&t), 5);
}

#[test]
fn relics_use_reported_progress_and_count_a_confirmed_repeat() {
    let mut t = tracker_with([card("REV_943", 77_616, 3, "SPELL", "DEMONHUNTER")]);
    let mut p = scenario::game(&mut t, "");
    let events = scenario::power(
        &mut p, &mut t,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@3 2363=5\n\
        +96 REV_943\n:t=S\n:p=2\n:z=HAND\n>PLAY 96 0\n@96 z=PLAY\n\
        >POWER 96 0\n@3 2363=6\n.\n\
        >POWER 96 0\n\
        SUB_SPELL_START - SpellPrefabGUID=REVFX_Relics_RestOfGameAE_Super:9ea28ddf8f971ca4f9249a36fa3a68bf Source=0 TargetCount=0\n\
        SUB_SPELL_END\n.\n@96 z=GRAVEYARD\n.\n",
        1,
    );
    let casts: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            PowerEvent::RelicCast {
                entity_id: 96,
                total_observed,
                ..
            } => Some(*total_observed),
            _ => None,
        })
        .collect();
    assert_eq!(casts, [true, false]);
    let counters = t.counters_vm().unwrap();
    assert_eq!((counters.my_relic, counters.opp_relic), (0, 7));
    scenario::power(&mut p, &mut t, "@3 2363=7\n@3 2363=-1\n", 1);
    assert_eq!(t.counters_vm().unwrap().opp_relic, 7);
}

#[test]
fn symphony_records_the_movement_and_six_observed_deck_entries() {
    use hm_contract::types::MatchSide;

    let movements = [
        "ETC_085t",
        "ETC_085t2",
        "ETC_085t3",
        "ETC_085t4",
        "ETC_085t6",
        "ETC_085t7",
        "ETC_085t8",
    ];
    let mut t = tracker_with(
        movements
            .iter()
            .enumerate()
            .map(|(i, id)| token(id, 81_000 + i as i64, 3, "SPELL", "WARLOCK"))
            .chain([card("ETC_085", 91_001, 5, "SPELL", "WARLOCK")]),
    );
    let mut p = scenario::game(&mut t, "");
    let mut script = "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
        +80 ETC_085\n:t=S\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
        +90 ETC_085t\n:t=S\n:p=2\n:z=SETASIDE\n:CREATOR=80\n@90 z=PLAY\n>POWER 90 0\n.\n@90 z=GRAVEYARD\n".to_owned();
    for (index, id) in movements.iter().enumerate().skip(1) {
        let entity = 90 + index;
        script +=
            &format!("+{entity} {id}\n:t=S\n:p=2\n:z=SETASIDE\n:CREATOR=80\n@{entity} z=DECK\n");
    }
    script += ".\n@80 z=GRAVEYARD\n.\n";
    scenario::power(&mut p, &mut t, &script, 1);
    let query = scenario::ctx(MatchSide::Opp, None);
    let row = t.opponent_row_details("ETC_085", Some(&query));
    let ids = |cards: Vec<hm_contract::types::CardLiteVM>| {
        let mut ids: Vec<_> = cards.into_iter().map(|card| card.card_id).collect();
        ids.sort_unstable();
        ids
    };
    assert_eq!(ids(row.discover_selected), ["ETC_085t"]);
    assert_eq!(ids(row.discover_shuffled), &movements[1..]);
    assert_eq!(ids(row.dynamic.unwrap().cards), movements);
}

#[test]
fn explorer_rafaam_binds_the_deck_entity_and_freezes_the_offered_pool() {
    use hm_contract::types::{MatchSide, PoolSource};

    let source = "TIME_005t3";
    let mut t = tracker_with([
        token(source, 119_441, 4, "MINION", "WARLOCK"),
        token("TIME_005t4", 119_443, 5, "MINION", "WARLOCK"),
        token("TIME_005t9t", 119_562, 1, "MINION", "WARLOCK"),
        card("DAL_422", 52_119, 7, "MINION", "WARLOCK"),
    ]);
    let mut p = scenario::game(
        &mut t,
        "20::2:DECK 21:TIME_005t4:2:HAND 22:TIME_005t9t:2:HAND 23:DAL_422:2:HAND 24:TIME_005t3:2:HAND 80:TIME_005t3:2:HAND",
    );
    scenario::power(
        &mut p,
        &mut t,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@21 z=DECK\n@22 z=DECK\n@23 z=DECK\n@24 z=DECK\n",
        1,
    );
    let ids = |pool: &hm_contract::types::DynamicRelatedVM| {
        let mut ids: Vec<_> = pool.cards.iter().map(|card| card.card_id.clone()).collect();
        ids.sort_unstable();
        ids
    };
    let held = scenario::ctx(MatchSide::Opp, Some(80));
    let pool = t.card_related_context(source, Some(&held)).dynamic.unwrap();
    assert_eq!(pool.pool_source, Some(PoolSource::Deck));
    assert_eq!(ids(&pool), [source, "TIME_005t4", "TIME_005t9t"]);

    scenario::power(
        &mut p,
        &mut t,
        ">PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n+91\n:p=2\n:z=SETASIDE\n+92\n:p=2\n:z=SETASIDE\n",
        1,
    );
    let mut menu = Vec::new();
    for (kind, row) in [
        ("EntityChoices", "id=3 Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1"),
        ("EntityChoices", "Source=[entityName=Explorer id=80 zone=PLAY zonePos=1 cardId=TIME_005t3 player=2]"),
        ("EntityChoices", "Entities[0]=[entityName=UNKNOWN ENTITY id=91 zone=SETASIDE zonePos=0 cardId= player=2]"),
        ("EntityChoices", "Entities[1]=[entityName=UNKNOWN ENTITY id=92 zone=SETASIDE zonePos=0 cardId= player=2]"),
        ("EntitiesChosen", "id=3 Player=Bob#222 EntitiesCount=1"),
        ("EntitiesChosen", "Entities[0]=[entityName=UNKNOWN ENTITY id=91 zone=SETASIDE zonePos=0 cardId= player=2]"),
    ] {
        scenario::parse(&mut p, &mut menu, kind, row);
    }
    t.feed_power_events(&menu, false, true);
    let events = scenario::power(
        &mut p,
        &mut t,
        "~91 TIME_005t4\n:p=2\n:t=M\n:z=GRAVEYARD\n:CREATOR=80\n:262=21\n:1565=21\n@21 z=HAND\n.\n.\n",
        1,
    );
    let cards = events
        .iter()
        .find_map(|event| match event {
            PowerEvent::HandDiscoveryResult {
                source: 80, cards, ..
            } => Some(cards),
            _ => None,
        })
        .expect("selected proxy resolved through the physical deck exit");
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].entity_id, 21);
    assert_eq!(cards[0].card_id.as_deref(), Some("TIME_005t4"));

    scenario::power(&mut p, &mut t, "@22 z=HAND\n@24 z=HAND\n", 1);
    let row = t.opponent_row_details(source, Some(&scenario::ctx(MatchSide::Opp, None)));
    assert_eq!(
        ids(&row.dynamic.unwrap()),
        [source, "TIME_005t4", "TIME_005t9t"]
    );
    assert_eq!(row.discover_selected.len(), 1);
    assert_eq!(row.discover_selected[0].card_id, "TIME_005t4");
    assert!(row.given_to_us.is_empty());
}

#[test]
fn tracking_can_select_a_second_tracking_and_preserves_both_play_results() {
    use hm_contract::types::{MatchSide, OppHandOrigin, PoolSource};

    let source = "CORE_DS1_184";
    let mut t = tracker_with([
        card(source, 69_545, 1, "SPELL", "HUNTER"),
        card("CORE_BAR_801", 117_039, 1, "SPELL", "HUNTER"),
    ]);
    let mut p = scenario::game(
        &mut t,
        "19::2:DECK 22:CORE_DS1_184:2:HAND 23:CORE_BAR_801:2:HAND 80:CORE_DS1_184:2:HAND",
    );
    scenario::power(
        &mut p,
        &mut t,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@22 z=DECK\n@23 z=DECK\n",
        1,
    );
    let query = scenario::ctx(MatchSide::Opp, None);
    for (choice, caster, selected, original, face) in [
        (4, 80, 91, 22, "CORE_DS1_184"),
        (5, 22, 92, 23, "CORE_BAR_801"),
    ] {
        let start = format!(
            ">PLAY {caster} 0\n@{caster} z=PLAY\n>POWER {caster} 0\n+{selected}\n:p=2\n:z=SETASIDE\n"
        );
        scenario::power(&mut p, &mut t, &start, 1);
        let chooser = format!(
            "id={choice} Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1"
        );
        let from = format!(
            "Source=[entityName=Tracking id={caster} zone=PLAY zonePos=0 cardId={source} player=2]"
        );
        let option = format!(
            "Entities[0]=[entityName=UNKNOWN ENTITY id={selected} zone=SETASIDE zonePos=0 cardId= player=2]"
        );
        let picked = format!("id={choice} Player=Bob#222 EntitiesCount=1");
        let mut menu = Vec::new();
        for (kind, row) in [
            ("EntityChoices", &chooser),
            ("EntityChoices", &from),
            ("EntityChoices", &option),
            ("EntitiesChosen", &picked),
            ("EntitiesChosen", &option),
        ] {
            scenario::parse(&mut p, &mut menu, kind, row);
        }
        t.feed_power_events(&menu, false, true);
        let end = format!(
            "~{selected} {face}\n:p=2\n:t=S\n:z=GRAVEYARD\n:CREATOR={caster}\n:262={original}\n:1565={original}\n\
             ~{original} {face}\n:p=2\n:t=S\n:z=HAND\n.\n@{caster} z=GRAVEYARD\n.\n",
        );
        scenario::power(&mut p, &mut t, &end, 1);
        let record = t.opponent_row_details(source, Some(&query));
        assert_eq!(record.discover_selected.len(), 1);
        assert_eq!(record.discover_selected[0].card_id, face);
        let pool = record.dynamic.unwrap();
        assert_eq!(pool.pool_source, Some(PoolSource::Deck));
        assert!(pool.cards.iter().any(|card| card.card_id == face));
        let vm = t.opp_vm();
        let drawn = vm
            .hand
            .iter()
            .find(|card| card.entity_id == original)
            .unwrap();
        assert_eq!(drawn.origin, OppHandOrigin::Drawn);
        assert!(drawn.creator_card_id.is_none() && drawn.temporary.is_none());
    }
    let result = t.opponent_row_details(source, Some(&query));
    assert_eq!(result.earlier_discover_selected.len(), 1);
    assert_eq!(result.earlier_discover_selected[0].card_id, source);
    assert!(result.given_to_us.is_empty());
}

#[test]
fn naielle_tracking_power_records_each_completed_use() {
    use hm_contract::types::{MatchSide, PoolSource};

    let power = "GDB_846hp";
    let mut t = tracker_with([token(power, 114_016, 1, "HERO_POWER", "HUNTER")]);
    let mut p = scenario::game(
        &mut t,
        "19::2:DECK 21:S_PRIEST_5:2:HAND 22:S_PRIEST_7:2:HAND 23:S_MAGE_3:1:HAND",
    );
    scenario::power(
        &mut p,
        &mut t,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@21 z=DECK\n@22 z=DECK\n@23 z=DECK\n\
         +80 GDB_846hp\n:p=2\n:t=P\n:COST=1\n:z=PLAY\n@1 STEP=MAIN_ACTION\n",
        1,
    );
    let query = scenario::ctx(MatchSide::Opp, Some(80));
    let detail = t.card_related_context(power, Some(&query));
    let pool = detail.dynamic.unwrap();
    assert_eq!(pool.pool_source, Some(PoolSource::Deck));
    assert_eq!(
        pool.cards
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["S_PRIEST_5", "S_PRIEST_7"]
    );

    scenario::power(
        &mut p,
        &mut t,
        ">PLAY 80 0\n>POWER 80 0\n+91\n:p=2\n:z=SETASIDE\n",
        1,
    );
    let mut menu = Vec::new();
    for (kind, line) in [
        ("EntityChoices", "id=3 Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1"),
        ("EntityChoices", "Source=[entityName=Tracking id=80 zone=PLAY zonePos=0 cardId=GDB_846hp player=2]"),
        ("EntityChoices", "Entities[0]=[entityName=UNKNOWN ENTITY id=91 zone=SETASIDE zonePos=0 cardId= player=2]"),
        ("EntitiesChosen", "id=3 Player=Bob#222 EntitiesCount=1"),
        ("EntitiesChosen", "Entities[0]=[entityName=UNKNOWN ENTITY id=91 zone=SETASIDE zonePos=0 cardId= player=2]"),
    ] {
        scenario::parse(&mut p, &mut menu, kind, line);
    }
    t.feed_power_events(&menu, false, true);
    scenario::power(
        &mut p,
        &mut t,
        "~91 S_PRIEST_5\n:p=2\n:t=S\n:z=GRAVEYARD\n:CREATOR=80\n:262=21\n:1565=21\n\
         ~21 S_PRIEST_5\n:p=2\n:t=S\n:z=HAND\n.\n.\n",
        1,
    );
    let first = t.card_related_context(power, Some(&query));
    assert_eq!(first.discover_selected.len(), 1);
    assert_eq!(first.discover_selected[0].card_id, "S_PRIEST_5");
    assert_eq!(first.dynamic.unwrap().cards[0].card_id, "S_PRIEST_7");

    scenario::power(
        &mut p,
        &mut t,
        "@1 TURN=6\n>PLAY 80 0\n>POWER 80 0\n.\n.\n",
        1,
    );
    let next = t.card_related_context(power, Some(&query));
    assert!(next.discover_selected.is_empty());
    assert_eq!(next.earlier_discover_selected.len(), 1);
    assert_eq!(next.earlier_discover_selected[0].card_id, "S_PRIEST_5");
    assert!(!t.opp_vm().played.iter().any(|card| card.card_id == power));

    scenario::power(
        &mut p,
        &mut t,
        "+81 GDB_846hp\n:p=2\n:t=P\n:COST=1\n:z=PLAY\n@80 z=REMOVEDFROMGAME\n",
        1,
    );
    assert!(t
        .card_related_context(power, Some(&query))
        .dynamic
        .is_none());
    let replacement = scenario::ctx(MatchSide::Opp, Some(81));
    let active = t.card_related_context(power, Some(&replacement));
    assert_eq!(active.dynamic.unwrap().cards[0].card_id, "S_PRIEST_7");
    assert!(active.discover_selected.is_empty() && active.earlier_discover_selected.is_empty());
}

#[test]
fn benevolent_banker_preserves_the_deck_used_by_each_play() {
    use hm_contract::types::{MatchSide, PoolSource};

    let source = "WW_384";
    let mut t = tracker_with([card(source, 101_955, 3, "MINION", "PRIEST")]);
    let mut p = scenario::game(
        &mut t,
        "19::1:DECK 20::2:DECK 21:S_MAGE_3:1:HAND 22:M_MAGE_2:1:HAND \
         31:S_PRIEST_5:2:HAND 32:M_PRIEST_2:2:HAND 70:WW_384:2:HAND 80:WW_384:2:DECK",
    );
    scenario::power(
        &mut p,
        &mut t,
        "@21 z=DECK\n@22 z=DECK\n@31 z=DECK\n@32 z=DECK\n\
         @1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n~80 WW_384\n:p=2\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION\n",
        1,
    );
    let query = scenario::ctx(MatchSide::Opp, None);
    for (choice, caster, option, original, face, pool_source) in [
        (4, 80, 91, 21, "S_MAGE_3", PoolSource::OppDeck),
        (5, 70, 92, 31, "S_PRIEST_5", PoolSource::Deck),
    ] {
        let held = scenario::ctx(MatchSide::Opp, Some(caster));
        let before = t.card_related_context(source, Some(&held)).dynamic.unwrap();
        assert_eq!(before.pool_source, Some(pool_source));
        assert_eq!(before.cards.len(), 1);
        assert_eq!(before.cards[0].card_id, face);

        let start = format!(
            ">PLAY {caster} 0\n@{caster} z=PLAY\n>POWER {caster} 0\n\
             +{option} {face}\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR={caster}\n\
             :262={original}\n:1565={original}\n",
        );
        scenario::power(&mut p, &mut t, &start, 1);
        let chooser = format!(
            "id={choice} Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1"
        );
        let from = format!(
            "Source=[entityName=Banker id={caster} zone=PLAY zonePos=0 cardId={source} player=2]"
        );
        let offered = format!(
            "Entities[0]=[entityName=Spell id={option} zone=SETASIDE zonePos=0 cardId={face} player=2]"
        );
        let picked = format!("id={choice} Player=Bob#222 EntitiesCount=1");
        let mut menu = Vec::new();
        for (kind, row) in [
            ("EntityChoices", &chooser),
            ("EntityChoices", &from),
            ("EntityChoices", &offered),
            ("EntitiesChosen", &picked),
            ("EntitiesChosen", &offered),
        ] {
            scenario::parse(&mut p, &mut menu, kind, row);
        }
        assert!(menu.iter().any(|event| matches!(
            event,
            PowerEvent::DeckDiscoverOffered { source: id, enemy_deck_controller, .. }
                if *id == caster
                    && *enemy_deck_controller == (pool_source == PoolSource::OppDeck).then_some(1)
        )));
        t.feed_power_events(&menu, false, true);

        let end = format!(
            "@{option} z=GRAVEYARD\n~{original} {face}\n:p=2\n:t=S\n:z=DECK\n~{original} {face}\n:p=2\n:t=S\n:z=HAND\n.\n.\n"
        );
        scenario::power(&mut p, &mut t, &end, 1);
        let played = t.opponent_row_details(source, Some(&query));
        assert_eq!(played.discover_selected.len(), 1);
        assert_eq!(played.discover_selected[0].card_id, face);
        let pool = played.dynamic.unwrap();
        assert_eq!(pool.pool_source, Some(pool_source));
        assert_eq!(pool.cards.len(), 1);
        assert_eq!(pool.cards[0].card_id, face);
    }
    let played = t.opponent_row_details(source, Some(&query));
    assert_eq!(played.earlier_discover_selected.len(), 1);
    assert_eq!(played.earlier_discover_selected[0].card_id, "S_MAGE_3");
}

#[test]
fn forged_creation_protocol_keeps_two_copies_and_the_deck_original_separate() {
    use hm_contract::types::{DynamicRelatedKind, MatchSide, OppHandOrigin};

    let source = "TTN_430t";
    let face = "M_PRIEST_2";
    let mut t = tracker_with([token(source, 97_264, 2, "SPELL", "PRIEST")]);
    let mut p = scenario::game(&mut t, "21:M_PRIEST_2:2:HAND 80:TTN_430t:2:HAND");
    scenario::power(
        &mut p,
        &mut t,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@21 z=DECK\n\
         >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +91 M_PRIEST_2\n:p=2\n:t=M\n:z=SETASIDE\n:CREATOR=80\n:1565=21\n",
        1,
    );
    let option =
        "Entities[0]=[entityName=Minion id=91 zone=SETASIDE zonePos=0 cardId=M_PRIEST_2 player=2]";
    let mut menu = Vec::new();
    for (kind, line) in [
        ("EntityChoices", "id=3 Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1"),
        ("EntityChoices", "Source=[entityName=Creation Protocol id=80 zone=PLAY zonePos=0 cardId=TTN_430t player=2]"),
        ("EntityChoices", option),
        ("EntitiesChosen", "id=3 Player=Bob#222 EntitiesCount=1"),
        ("EntitiesChosen", option),
    ] {
        scenario::parse(&mut p, &mut menu, kind, line);
    }
    t.feed_power_events(&menu, false, true);

    let resolved = scenario::power(
        &mut p,
        &mut t,
        "@91 z=HAND\n+92\n:p=2\n:z=HAND\n@92 385=80\n.\n@80 z=GRAVEYARD\n.\n",
        1,
    );
    let copies = resolved
        .iter()
        .find_map(|event| match event {
            PowerEvent::HandDiscoveryResult {
                source: 80, cards, ..
            } => Some(cards),
            _ => None,
        })
        .expect("forged menu produced two independently attributed hand entities");
    assert_eq!(
        copies
            .iter()
            .map(|card| (card.entity_id, card.card_id.as_deref()))
            .collect::<Vec<_>>(),
        [(91, Some(face)), (92, None)]
    );
    let query = scenario::ctx(MatchSide::Opp, None);
    let selected = |t: &Tracker| {
        t.opponent_row_details(source, Some(&query))
            .discover_selected
            .iter()
            .map(|card| card.card_id.to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(selected(&t), [face]);
    assert!(!t.opp_vm().hand.iter().any(|card| card.entity_id == 21));
    scenario::power(
        &mut p,
        &mut t,
        "~92 M_PRIEST_2\n:p=2\n:t=M\n:z=HAND\n:385=80\n@21 z=HAND\n",
        1,
    );
    assert_eq!(selected(&t), [face, face]);
    let original = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|card| card.entity_id == 21)
        .expect("the actual deck card can still be drawn");
    assert_eq!(original.origin, OppHandOrigin::Drawn);
    assert!(original.creator_card_id.is_none());
    let snapshot = t
        .opponent_row_details(source, Some(&query))
        .dynamic
        .expect("the played row keeps the deck snapshot from the offer");
    assert_eq!(snapshot.kind, DynamicRelatedKind::Drawpool);
    assert_eq!(
        snapshot
            .cards
            .iter()
            .map(|card| card.card_id.as_str())
            .collect::<Vec<_>>(),
        [face]
    );
}

#[test]
fn cursed_catacombs_marks_the_linked_deck_card_temporary_while_held() {
    use hm_contract::types::{MatchSide, OppHandOrigin, PoolSource};

    let source = "TLC_451";
    let mut t = tracker_with([
        card(source, 117_892, 0, "SPELL", "WARLOCK"),
        token("TIME_005t7", 119_446, 8, "MINION", "WARLOCK"),
    ]);
    let mut p = scenario::game(
        &mut t,
        "19::2:DECK 21:TIME_005t7:2:HAND 22:TIME_005t7:2:HAND 23:TLC_451:2:HAND 80:TLC_451:2:HAND",
    );
    scenario::power(
        &mut p,
        &mut t,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n@21 z=DECK\n@23 z=DECK\n@22 z=DECK\n@22 z=HAND\n\
         >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n+91\n:p=2\n:z=SETASIDE\n",
        1,
    );
    let mut menu = Vec::new();
    for (kind, row) in [
        ("EntityChoices", "id=3 Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1"),
        ("EntityChoices", "Source=[entityName=Catacombs id=80 zone=PLAY zonePos=0 cardId=TLC_451 player=2]"),
        ("EntityChoices", "Entities[0]=[entityName=UNKNOWN ENTITY id=91 zone=SETASIDE zonePos=0 cardId= player=2]"),
        ("EntitiesChosen", "id=3 Player=Bob#222 EntitiesCount=1"),
        ("EntitiesChosen", "Entities[0]=[entityName=UNKNOWN ENTITY id=91 zone=SETASIDE zonePos=0 cardId= player=2]"),
    ] {
        scenario::parse(&mut p, &mut menu, kind, row);
    }
    t.feed_power_events(&menu, false, true);
    scenario::power(
        &mut p,
        &mut t,
        "~91 TIME_005t7\n:p=2\n:t=M\n:z=GRAVEYARD\n:CREATOR=80\n:262=21\n:1565=21\n\
         @21 z=HAND\n.\n@80 z=GRAVEYARD\n.\n",
        1,
    );
    let hand = |t: &Tracker, entity| {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|card| card.entity_id == entity)
            .unwrap_or_else(|| panic!("entity {entity} is missing from hand"))
    };
    let drawn = hand(&t, 21);
    assert_eq!(drawn.temporary, Some(true));
    assert_eq!(drawn.origin, OppHandOrigin::Drawn);
    assert!(drawn.creator_card_id.is_none());
    assert_eq!(hand(&t, 22).temporary, None);
    let query = scenario::ctx(MatchSide::Opp, None);
    let row = t.opponent_row_details(source, Some(&query));
    assert_eq!(row.discover_selected.len(), 1);
    assert_eq!(row.discover_selected[0].card_id, "TIME_005t7");
    let pool = row.dynamic.unwrap();
    assert_eq!(pool.pool_source, Some(PoolSource::Deck));
    assert_eq!(pool.cards.len(), 1);
    assert_eq!(pool.cards[0].card_id, "TIME_005t7");

    scenario::power(&mut p, &mut t, "@21 3630=0\n", 1);
    assert_eq!(hand(&t, 21).temporary, None);
    scenario::power(&mut p, &mut t, "@21 z=DECK\n@21 z=HAND\n", 1);
    assert_eq!(hand(&t, 21).temporary, None);
    assert_eq!(
        t.opponent_row_details(source, Some(&query))
            .discover_selected[0]
            .card_id,
        "TIME_005t7"
    );
}

#[test]
fn griftah_keeps_the_real_amulet_and_the_received_counterfeit_in_one_play() {
    use hm_contract::types::MatchSide;

    let mut t = tracker_with([
        card("VAC_959", 108_967, 4, "MINION", "NEUTRAL"),
        token("VAC_959t01t", 108_978, 1, "SPELL", "NEUTRAL"),
        token("VAC_959t01", 108_974, 1, "SPELL", "NEUTRAL"),
        token("VAC_959t05t", 109_035, 1, "SPELL", "NEUTRAL"),
        token("VAC_959t05", 109_034, 1, "SPELL", "NEUTRAL"),
    ]);
    let mut p = scenario::game(&mut t, "");
    let q = scenario::ctx(MatchSide::Opp, None);
    let row = |t: &Tracker| t.opponent_row_details("VAC_959", Some(&q));
    scenario::power(
        &mut p,
        &mut t,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
        +80 VAC_959\n:t=M\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
        +91 VAC_959t01t\n:t=S\n:p=2\n:z=SETASIDE\n:CREATOR=80\n@91 z=HAND\n\
        +92\n:p=1\n:z=HAND\n@92 DISPLAYED_CREATOR=80\n\
        +93 VAC_959t05t\n:t=S\n:p=1\n:z=HAND\n:CREATOR=80\n.\n.\n",
        1,
    );
    let first = row(&t);
    assert_eq!(first.discover_selected.len(), 1);
    assert_eq!(first.discover_selected[0].card_id, "VAC_959t01t");
    assert!(first.given_to_us.is_empty());
    scenario::power(
        &mut p,
        &mut t,
        "~92 VAC_959t01\n:t=S\n:p=1\n:z=HAND\n:CREATOR=80\n@1 STEP=MAIN_ACTION\n",
        1,
    );
    let revealed = row(&t);
    assert_eq!(revealed.given_to_us.len(), 1);
    assert_eq!(revealed.given_to_us[0].card_id, "VAC_959t01");
    assert_eq!(
        t.cs.my_hand.get(&92).map(String::as_str),
        Some("VAC_959t01")
    );
    scenario::power(
        &mut p,
        &mut t,
        "+81 VAC_959\n:t=M\n:p=2\n:z=HAND\n>PLAY 81 0\n@81 z=PLAY\n>POWER 81 0\n\
        +95 VAC_959t05t\n:t=S\n:p=2\n:z=SETASIDE\n:CREATOR=81\n@95 z=HAND\n\
        +96 VAC_959t05\n:t=S\n:p=1\n:z=HAND\n:CREATOR=81\n.\n.\n",
        1,
    );
    let second = row(&t);
    assert_eq!(second.given_to_us.len(), 1);
    assert_eq!(second.given_to_us[0].card_id, "VAC_959t05");
    assert_eq!(second.earlier_given_to_us[0].card_id, "VAC_959t01");
}

#[test]
fn potion_belt_keeps_two_identical_picks_and_links_the_late_mixture() {
    use hm_contract::types::MatchSide;

    let mut t = tracker_with(
        [
            "RLK_570t1",
            "RLK_570t2",
            "RLK_570t3",
            "RLK_570t4",
            "RLK_570t5",
        ]
        .iter()
        .enumerate()
        .map(|(i, id)| token(id, 90_000 + i as i64, 3, "SPELL", "ROGUE"))
        .chain([
            card("RLK_569", 86_111, 2, "SPELL", "ROGUE"),
            token("RLK_570t3t", 88_177, 3, "SPELL", "ROGUE"),
        ]),
    );
    let mut p = scenario::game(&mut t, "");
    let q = scenario::ctx(MatchSide::Opp, None);
    let row = |t: &Tracker| t.opponent_row_details("RLK_569", Some(&q));
    scenario::power(
        &mut p, &mut t,
        "@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
        +80 RLK_569\n:t=S\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
        +91 RLK_570t3\n:t=S\n:p=2\n:z=SETASIDE\n:CREATOR=80\n@91 z=HAND\n\
        +92 RLK_570t3\n:t=S\n:p=2\n:z=SETASIDE\n@92 z=HAND\n>TRIGGER 91 0\n@91 435=86156\n\
        SUB_SPELL_START - SpellPrefabGUID=BARFX_RankedSpell_Upgrade_Impact_Sneaky_Rogue:82287664ac59b8c4c901a02b2ff91ead Source=91 TargetCount=1\n\
        Targets[0] = 91\nSUB_SPELL_END\n@92 z=SETASIDE\n@91 z=SETASIDE\n\
        +94\n:p=2\n:z=HAND\n.\n@92 DISPLAYED_CREATOR=80\n.\n@80 z=GRAVEYARD\n.\n",
        1,
    );
    let first = row(&t);
    assert_eq!(first.discover_selected.len(), 2);
    assert!(first
        .discover_selected
        .iter()
        .all(|c| c.card_id == "RLK_570t3"));
    assert!(first.played_reveals.is_empty());
    assert_eq!(first.dynamic.unwrap().cards.len(), 5);
    scenario::power(
        &mut p,
        &mut t,
        "~94 RLK_570t3t\n:t=S\n:p=2\n:z=HAND\n:CREATOR=91\n@1 STEP=MAIN_ACTION\n",
        1,
    );
    let mixed = row(&t).played_reveals;
    assert_eq!(mixed.len(), 1);
    assert_eq!(mixed[0].card_id, "RLK_570t3t");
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

#[test]
fn unexpected_results_resolves_only_the_casters_current_spell_damage() {
    let mut t = tracker_with([
        card("BOT_254", 48_803, 3, "SPELL", "MAGE"),
        with_mechanic(
            card("M_COLOSSAL_4", 30_310, 4, "MINION", "NEUTRAL"),
            "COLOSSAL",
        ),
        card("S_OTHER_4", 30_311, 4, "SPELL", "PALADIN"),
    ]);
    let mut p = scenario::game(&mut t, "");
    t.cs.meta.build_number = Some(258_741);
    let at_four = want(&["ETC_111", "M_DRAGON_4_NEU", "M_DRUID_4"]);
    run!(p, t, 1; "+100 BOT_254\n:t=S\n:p=1\n:z=HAND\n\
        @2 291=1\n@2 2258=1\n@3 CURRENT_SPELLPOWER_BASE=5\n\
        @2 CURRENT_TEMP_SPELLPOWER_FIRE=3\n@100 CURRENT_TEMP_SPELLPOWER_BASE=4\n\
        @2 SPELLPOWER_DOUBLE=1\n@1 STEP=MAIN_ACTION");
    assert_eq!(ids(&t, "BOT_254#100"), at_four);
    assert!(ids(&t, "BOT_254#999").is_none());

    t.cs.meta.build_number = Some(127_581);
    assert!(ids(&t, "BOT_254#100").is_none());
    t.cs.meta.build_number = None;
    assert!(ids(&t, "BOT_254#100").is_none());
    t.cs.meta.build_number = Some(133_923);
    assert_eq!(ids(&t, "BOT_254#100"), at_four);

    run!(p, t, 1; "@2 CURRENT_TEMP_SPELLPOWER_BASE=0");
    let at_three = pool_cards(&t, "BOT_254#100").expect("base Spell Damage is still 1");
    assert!(at_three
        .iter()
        .any(|card| card.card_id == "M_STEALTH_ROGUE"));
    assert!(at_three.iter().all(|card| card.cost == 3));

    // 断线重连会使两项计数同时失效，单独一条新标签不足以恢复候选池。
    t.on_power(&PowerEvent::GameStart {
        synthesized: None,
        reconnect: Some(true),
        log_time: None,
    });
    assert!(ids(&t, "BOT_254").is_none());
    run!(p, t, 1; "@2 CURRENT_SPELLPOWER=1");
    assert!(ids(&t, "BOT_254").is_none());
    run!(p, t, 1; "@2 CURRENT_TEMP_SPELLPOWER=1");
    assert_eq!(ids(&t, "BOT_254"), at_four);
}

#[test]
fn scullery_uses_this_sides_hero_attacks_and_this_copys_script() {
    use hm_contract::types::MatchSide;

    let mut t = tracker_with([
        card("JAIL_200", 127_815, 5, "SPELL", "DRUID"),
        card("M_NEU_8", 30_312, 8, "MINION", "NEUTRAL"),
        card("M_NEU_10", 30_313, 10, "MINION", "NEUTRAL"),
    ]);
    let mut p = scenario::game(&mut t, "");
    t.cs.meta.build_number = Some(258_741);
    run!(p, t, 1; "+4 HERO_08\n:p=1\n:t=H\n:z=PLAY\n+5 HERO_09\n:p=2\n:t=H\n:z=PLAY\n\
        @2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n+100 JAIL_200\n:t=S\n:p=1\n:z=HAND\n\
        +101 JAIL_200\n:t=S\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION");
    let costs = |t: &Tracker, side, entity| {
        let query = scenario::ctx(side, Some(entity));
        t.card_related_context("JAIL_200", Some(&query))
            .dynamic
            .map(|pool| {
                pool.cards
                    .into_iter()
                    .map(|card| card.cost)
                    .collect::<Vec<_>>()
            })
    };
    assert!(costs(&t, MatchSide::Me, 100)
        .unwrap()
        .into_iter()
        .all(|cost| cost == 2));
    for _ in 0..3 {
        run!(p, t, 1; ">ATTACK 4 5\n.\n@1 STEP=MAIN_ACTION");
    }
    run!(p, t, 1; "@100 TAG_SCRIPT_DATA_NUM_1=2\n@101 2=8");
    assert!(costs(&t, MatchSide::Me, 100)
        .unwrap()
        .into_iter()
        .all(|cost| cost == 5));
    let eight = costs(&t, MatchSide::Opp, 101).unwrap();
    assert!(!eight.is_empty() && eight.into_iter().all(|cost| cost == 8));
    for _ in 0..8 {
        run!(p, t, 1; ">ATTACK 4 5\n.\n@1 STEP=MAIN_ACTION");
    }
    let ten = costs(&t, MatchSide::Me, 100).unwrap();
    assert!(!ten.is_empty() && ten.into_iter().all(|cost| cost == 10));
    t.cs.meta.build_number = Some(253_931);
    run!(p, t, 1; "@100 TAG_SCRIPT_DATA_NUM_1=3");
    assert!(costs(&t, MatchSide::Me, 100)
        .unwrap()
        .into_iter()
        .all(|cost| cost == 3));
}

#[test]
fn conditional_discover_discounts_follow_the_powered_hand_entity() {
    use hm_core::log::power::PowerLogParser;

    for (id, kind, card_type, dbf, cost, discount) in [
        ("WW_404", "S", "SPELL", 100_361, 1, 1),
        ("RLK_834", "M", "MINION", 85_154, 3, 2),
    ] {
        let mut t = tracker_with([
            card(id, dbf, cost, card_type, "NEUTRAL"),
            with_race(card("M_NAGA", 30_322, 3, "MINION", "NEUTRAL"), "NAGA"),
        ]);
        let mut p = PowerLogParser::new();
        t.feed_power_events(&scenario::ranked_header(&mut p), false, true);
        t.on_power(&PowerEvent::GameMeta {
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_WILD".into()),
            build_number: Some(258_741),
            scenario_id: None,
        });
        run!(p, t, 1; "+4 HERO_08\n:p=1\n:t=H\n:z=PLAY\n+5 HERO_09\n:p=2\n:t=H\n:z=PLAY\n\
            @2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION");
        let definition = format!(
            "+80 {id}\n:p=1\n:t={kind}\n:z=HAND\n:POWERED_UP=1\n\
             +81 {id}\n:p=1\n:t={kind}\n:z=HAND\n+82\n:p=1\n:z=HAND\n\
             +83 {id}\n:p=2\n:t={kind}\n:z=HAND\n:386=1\n@1 STEP=MAIN_ACTION"
        );
        scenario::power(&mut p, &mut t, &definition, 1);
        let mine = format!("{id}#80");
        let other = format!("{id}#81");
        let hidden = format!("{id}#82");
        let opposing = format!("^{id}#83");
        let assert_discount = |t: &Tracker, query: &str, want| {
            let cards = pool_cards(t, query).unwrap_or_else(|| panic!("no pool for {query}"));
            assert!(!cards.is_empty());
            assert!(
                cards.iter().all(|card| card.generation_discount == want),
                "{query}"
            );
        };
        assert_discount(&t, &mine, Some(discount));
        assert_discount(&t, &other, None);
        assert_discount(&t, &opposing, Some(discount));
        assert!(ids(&t, &format!("^{id}#80")).is_none());

        run!(p, t, 1; "@82 386=1\n@1 STEP=MAIN_ACTION");
        assert!(ids(&t, &hidden).is_none());
        let reveal = format!("~82 {id}\n:p=1\n:t={kind}\n:z=HAND\n@1 STEP=MAIN_ACTION");
        scenario::power(&mut p, &mut t, &reveal, 1);
        assert_discount(&t, &hidden, Some(discount));

        run!(p, t, 1; "@80 386=0\n@83 z=GRAVEYARD\n@83 z=HAND\n@1 STEP=MAIN_ACTION");
        assert_discount(&t, &mine, None);
        assert_discount(&t, &opposing, None);
    }
}

#[test]
fn script_cost_pools_read_both_tag_spellings_per_copy() {
    let sources = [
        ("JAIL_732", "SPELL", 126_662),
        ("MEND_100t", "SPELL", 123_854),
        ("YOG_514", "MINION", 101_021),
        ("SW_035", "SPELL", 64_356),
        ("EDR_445pt3", "SPELL", 114_070),
    ];
    for (id, kind, dbf) in sources {
        let mut t = tracker_with([
            token(id, dbf, 1, kind, "NEUTRAL"),
            with_race(card("M_DEMON_4", 30_320, 4, "MINION", "WARLOCK"), "DEMON"),
            with_race(card("M_DEMON_5", 30_321, 5, "MINION", "WARLOCK"), "DEMON"),
        ]);
        let mut p = scenario::game(&mut t, "");
        run!(p, t, 1; "+4 HERO_08\n:p=1\n:t=H\n:z=PLAY\n+5 HERO_09\n:p=2\n:t=H\n:z=PLAY\n\
            @2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n@1 STEP=MAIN_ACTION");
        let definition = format!(
            "+80 {id}\n:p=1\n:t={kind}\n:z=HAND\n:2=4\n\
             +81 {id}\n:p=2\n:t={kind}\n:z=HAND\n:TAG_SCRIPT_DATA_NUM_1=5\n\
             +82 {id}\n:p=1\n:t={kind}\n:z=HAND\n@1 STEP=MAIN_ACTION"
        );
        scenario::power(&mut p, &mut t, &definition, 1);
        let mine = format!("{id}#80");
        let opp = format!("^{id}#81");
        let check_cost = |t: &Tracker, query: &str, cost| {
            let cards = pool_cards(t, query).unwrap_or_else(|| panic!("no pool for {query}"));
            assert!(
                !cards.is_empty() && cards.iter().all(|c| c.cost == cost),
                "{query}"
            );
        };
        check_cost(&t, &mine, 4);
        check_cost(&t, &opp, 5);
        assert!(ids(&t, &format!("{id}#82")).is_none());
        assert!(ids(&t, &format!("^{id}#80")).is_none());

        run!(p, t, 1; "@80 TAG_SCRIPT_DATA_NUM_1=5\n@81 2=4");
        check_cost(&t, &mine, 5);
        check_cost(&t, &opp, 4);
        run!(p, t, 1; "@80 2=0\n@81 2=invalid");
        assert!(ids(&t, &mine).is_none() && ids(&t, &opp).is_none());
    }
}

#[test]
fn charged_call_includes_colossal_minions_at_the_observed_cost() {
    let mut t = tracker_with([
        card("SW_035", 64_356, 3, "SPELL", "SHAMAN"),
        card("M_CHARGED_CALL_8", 30_814, 8, "MINION", "NEUTRAL"),
        card("M_CHARGED_CALL_10", 30_815, 10, "MINION", "NEUTRAL"),
        with_mechanic(card("TID_711", 75_580, 8, "MINION", "NEUTRAL"), "COLOSSAL"),
        with_mechanic(card("TID_712", 75_583, 10, "MINION", "NEUTRAL"), "COLOSSAL"),
    ]);
    let mut p = scenario::game(&mut t, "");
    run!(p, t, 1; "+4 HERO_08\n:p=1\n:t=H\n:z=PLAY\n+5 HERO_09\n:p=2\n:t=H\n:z=PLAY\n\
        @2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n@1 STEP=MAIN_ACTION\n\
        +80 SW_035\n:p=1\n:t=SPELL\n:z=HAND\n:2=8\n\
        +81 SW_035\n:p=2\n:t=SPELL\n:z=HAND\n:TAG_SCRIPT_DATA_NUM_1=10\n@1 STEP=MAIN_ACTION");

    for (query, expected, other_rank) in [
        ("SW_035#80", "TID_711", "TID_712"),
        ("^SW_035#81", "TID_712", "TID_711"),
    ] {
        let candidates = ids(&t, query).expect("charged call candidates");
        assert!(
            candidates.iter().any(|id| id == expected),
            "{query}: {candidates:?}"
        );
        assert!(
            !candidates.iter().any(|id| id == other_rank),
            "{query}: {candidates:?}"
        );
    }
}

#[test]
fn emerald_portal_uses_the_public_deck_copys_script_rank() {
    let mut t = tracker_with([token("EDR_445pt3", 114_070, 1, "SPELL", "MAGE")]);
    let mut p = scenario::game(&mut t, "");
    run!(p, t, 1; "+90\n:p=1\n:z=DECK\n+91\n:p=2\n:z=DECK\n\
        +92\n:p=2\n:z=DECK\n\
        ~90 EDR_445pt3\n:p=1\n:t=S\n:z=DECK\n:TAG_SCRIPT_DATA_NUM_1=4\n\
        ~91 EDR_445pt3\n:p=2\n:t=S\n:z=DECK\n:2=5\n@1 STEP=MAIN_ACTION");

    assert_eq!(
        t.cs.history
            .deck_known
            .mine
            .get(&90)
            .map(|c| c.card_id.as_str()),
        Some("EDR_445pt3")
    );
    let opp = t.opp_vm().deck_known;
    assert!(opp
        .iter()
        .any(|c| c.card_id == "EDR_445pt3" && c.entity_id == Some(91)));
    assert_eq!(ids(&t, "EDR_445pt3#90"), want(&["M_DRAGON_4_NEU"]));
    assert_eq!(ids(&t, "^EDR_445pt3#91"), want(&["M_DRAGON_5_NEU"]));
    assert!(ids(&t, "^EDR_445pt3#92").is_none());
    assert!(ids(&t, "EDR_445pt3#91").is_none());

    run!(p, t, 1; "@90 2=5\n@1 STEP=MAIN_ACTION");
    assert_eq!(ids(&t, "EDR_445pt3#90"), want(&["M_DRAGON_5_NEU"]));
    run!(p, t, 1; "@90 z=SETASIDE\n@90 2=4\n@1 STEP=MAIN_ACTION");
    assert!(ids(&t, "EDR_445pt3#90").is_none());
    assert_eq!(ids(&t, "^EDR_445pt3#91"), want(&["M_DRAGON_5_NEU"]));
}

#[test]
fn moment_of_discovery_preserves_the_affordable_druid_pool_at_resolution() {
    use hm_contract::types::MatchSide;
    use hm_core::log::power::PowerLogParser;

    let mut t = tracker_with([
        token("TOY_700t", 105_092, 0, "SPELL", "DRUID"),
        card("S_DRUID_FREE", 30_314, 0, "SPELL", "DRUID"),
        card("S_ROGUE_FREE", 30_315, 0, "SPELL", "ROGUE"),
    ]);
    let mut p = PowerLogParser::new();
    t.feed_power_events(&scenario::ranked_header(&mut p), false, true);
    t.on_power(&PowerEvent::GameMeta {
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_WILD".into()),
        build_number: Some(258_741),
        scenario_id: None,
    });
    run!(p, t, 1; "+4 HERO_08\n:p=1\n:t=H\n:z=PLAY\n:HEALTH=30\n+5 HERO_09\n:p=2\n:t=H\n:z=PLAY\n:HEALTH=30\n\
        @2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION");
    run!(p, t, 1; "@2 RESOURCES=5\n@2 TEMP_RESOURCES=1\n@2 RESOURCES_USED=3\n\
        @3 RESOURCES=6\n@3 TEMP_RESOURCES=0\n@3 RESOURCES_USED=2\n\
        +100 TOY_700t\n:t=S\n:p=1\n:z=HAND\n:COST=1\n\
        +101 TOY_700t\n:t=S\n:p=2\n:z=HAND\n:COST=0\n@1 STEP=MAIN_ACTION");
    let own = ids(&t, "TOY_700t#100").unwrap();
    for card in ["S_DRUID_FREE", "S_NATURE_DRUID", "M_NEU_2"] {
        assert!(own.iter().any(|id| id == card));
    }
    for card in ["S_NEU_1", "M_DRUID_4", "M_MAGE_2", "S_ROGUE_FREE"] {
        assert!(own.iter().all(|id| id != card));
    }
    run!(p, t, 1; "@100 COST=3");
    assert_eq!(ids(&t, "TOY_700t#100"), want(&["S_DRUID_FREE"]));
    run!(p, t, 1; "@100 COST=4");
    assert!(ids(&t, "TOY_700t#100").is_none());

    run!(p, t, 1; "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
        >PLAY 101 0\n@101 z=PLAY\n>POWER 101 0\n\
        +102\n:p=2\n:z=HAND\n:ZONE_POSITION=1\n@102 DISPLAYED_CREATOR=101\n.\n@101 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION");
    let query = scenario::ctx(MatchSide::Opp, Some(102));
    let details = |t: &Tracker| {
        t.card_related_context("TOY_700t", Some(&query))
            .dynamic
            .unwrap()
            .cards
    };
    let before = details(&t);
    assert!(before.iter().any(|card| card.card_id == "M_DRUID_4"));
    assert!(before.iter().all(|card| card.cost <= 4));
    let hand = |t: &Tracker| {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|card| card.entity_id == 102)
            .unwrap()
    };
    assert!(
        hand(&t).cost.is_none(),
        "the upper bound is not the card's price"
    );
    run!(p, t, 1; "@3 RESOURCES=10\n@3 RESOURCES_USED=0");
    assert_eq!(details(&t), before);
    run!(p, t, 1; "~102 S_NATURE_DRUID\n:p=2\n:t=S\n:z=HAND\n:COST=2\n:CREATOR=101\n@1 STEP=MAIN_ACTION");
    assert_eq!(hand(&t).card_id.as_deref(), Some("S_NATURE_DRUID"));
    assert_eq!(hand(&t).cost, Some(2));

    run!(p, t, 1; "@3 RESOURCES=7\n@3 RESOURCES_USED=0\n@3 NUM_RESOURCES_SPENT_THIS_GAME=0\n\
        +103 TOY_700t\n:t=S\n:p=2\n:z=HAND\n:COST=2\n\
        >PLAY 103 0\n@3 RESOURCES_USED=2\n@3 NUM_RESOURCES_SPENT_THIS_GAME=2\n@103 z=PLAY\n>POWER 103 0\n\
        +104\n:p=2\n:z=HAND\n:ZONE_POSITION=2\n@104 DISPLAYED_CREATOR=103\n.\n@103 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION");
    let paid = t
        .card_related_context("TOY_700t", Some(&scenario::ctx(MatchSide::Opp, Some(104))))
        .dynamic
        .unwrap()
        .cards;
    assert!(paid.iter().any(|card| card.cost == 5));
    assert!(paid.iter().all(|card| card.cost <= 5));

    run!(p, t, 1; "+105 TOY_700t\n:t=S\n:p=2\n:z=HAND\n:COST=2\n\
        >PLAY 105 0\n@105 z=PLAY\n>POWER 105 0\n\
        +106\n:p=2\n:z=HAND\n:ZONE_POSITION=3\n@106 DISPLAYED_CREATOR=105\n.\n@105 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION");
    assert!(t
        .card_related_context("TOY_700t", Some(&scenario::ctx(MatchSide::Opp, Some(106))))
        .dynamic
        .is_none());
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
