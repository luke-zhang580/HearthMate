//! 协同高亮（`card-support-questions.md` Q28）：悬停查询卡时，我方手牌 / 牌库 / 场上符合 `highlights.json` 过滤器的牌
//! 拼成独立 `highlight` 区块（`affected` + 标题 `pop.synergy`），卡图弹层据此点亮它们。
//!
//! 规则表用仓库里的真表（`data/rules`），卡库用最小替身（别名回退、按过滤器真算）；事件全经解析器：
//! `ranked_header` 开局（解析器自己从名字行认出本地玩家 1），场景行建手牌 / 牌库 / 场上实体，卡组码导入给牌库模型。
//! 手牌按已知实体判定；未绑定牌表时仅标记牌库内已公开的副本。缺少必要事实的候选不收。

use hm_contract::types::{
    CardQueryContext, DynamicRelatedKind, HighlightTargetZone, HighlightVM, MatchSide,
};
use hm_core::cards_db::CardData;
use hm_core::deckstring::DeckDefinition;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{dealt, lines, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

/* ───────────────────────────── 夹具 ───────────────────────────── */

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
        card_class: Some("NEUTRAL".into()),
        ..hm_core::test_support::scenario::card(id, dbf, card_type)
    }
}

fn with_race(mut c: CardData, race: &str) -> CardData {
    c.races = Some(vec![race.into()]);
    c
}

fn with_rarity(mut c: CardData, rarity: &str) -> CardData {
    c.rarity = Some(rarity.into());
    c
}

fn with_mechanic(mut c: CardData, mechanic: &str) -> CardData {
    c.mechanics = Some(vec![mechanic.into()]);
    c
}

/// 查询卡与候选牌。名称只给人读，断言都按卡号。
fn cards() -> Vec<CardData> {
    vec![
        // 查询卡：黑鳞巢母（手牌 + 牌库的龙）、麦迪文的凯旋（手牌 / 牌库 / 场上的传说牌，英雄牌除外）、
        // 释放野兽（任一分支：随从 | 传说随从）、梦缚信徒（灌注，补充表才有的机制）、牌库变形的伊莉达
        card("CATA_111", 901, "黑鳞巢母", 7, "MINION"),
        card("CATA_308", 902, "麦迪文的凯旋", 5, "SPELL"),
        card("JAIL_387", 903, "释放野兽", 3, "SPELL"),
        card("EDR_847", 904, "梦缚信徒", 2, "MINION"),
        card("JAIL_719", 905, "伊莉达", 6, "MINION"),
        card("WW_901", 906, "贪婪的伴侣", 2, "MINION"),
        // 候选
        with_race(card("D_1", 101, "牌库里的龙", 4, "MINION"), "DRAGON"),
        with_race(card("D_2", 102, "手里的龙", 3, "MINION"), "DRAGON"),
        card("M_1", 103, "普通随从", 2, "MINION"),
        card("M_2", 108, "牌库随从", 2, "MINION"),
        card("S_1", 201, "普通法术", 1, "SPELL"),
        with_rarity(card("L_1", 104, "传说随从", 8, "MINION"), "LEGENDARY"),
        with_rarity(card("L_B", 105, "场上的传说随从", 6, "MINION"), "LEGENDARY"),
        with_rarity(card("L_S", 202, "传说法术", 5, "SPELL"), "LEGENDARY"),
        with_rarity(card("L_H", 301, "传说英雄牌", 9, "HERO"), "LEGENDARY"),
        with_mechanic(card("I_1", 106, "灌注牌", 1, "SPELL"), "IMBUE"),
        card("HERO_08", 637, "吉安娜", 0, "HERO"),
    ]
}

fn tracker(unknown_facts: &[&str]) -> Tracker {
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        unknown_facts: unknown_facts.iter().map(|s| (*s).to_owned()).collect(),
        highlight_tags: cards()
            .iter()
            .filter(|c| !unknown_facts.contains(&c.id.as_str()))
            .map(|c| (c.id.clone(), Vec::new()))
            .collect(),
        ..MapCardsDb::from_cards(cards())
    };
    Tracker::new(Box::new(db))
        .with_rules(Box::new(repo_rules()))
        .with_now(Box::new(|| 36_000_000))
}

/// 把若干 dbfId 组成卡组码并导入：牌库模型从此可靠（没有整副变形 / 匿名离库）。
fn import_deck(t: &mut Tracker, cards: &[(i64, i64)]) {
    let def = DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: cards.to_vec(),
        sideboards: Vec::new(),
    };
    let code = hm_core::test_support::scenario::deck_code(&def);
    t.set_active_deck(&code).expect("导入卡组码");
}

/// 定义块最后一行是续行时补一条 STEP，让解析器封口。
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

/// 排位开局（解析器从名字行认出本地玩家 1），`deal` 的实体（`eid:card:controller:zone`）在发牌期建好，接着跑到第 3 回合。
fn begin(t: &mut Tracker, deal: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut p), false, true);
    assert_eq!(t.cs.my_player_id, 1, "解析器应从名字行认出本地玩家");
    log(
        t,
        &mut p,
        &(dealt(deal) + "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1"),
    );
    p
}

fn query(t: &Tracker, card_id: &str, side: MatchSide) -> Option<HighlightVM> {
    let ctx = CardQueryContext {
        side,
        entity_id: None,
        match_started_at: t.match_started_at().expect("对局中"),
    };
    let related = t.card_related_context(card_id, Some(&ctx));
    assert_eq!(related.query_side, Some(side), "查询应被接受");
    assert!(
        related.dynamic_parts.is_none(),
        "不是拼装牌，不该多出半段块"
    );
    related.highlight
}

// An empty scoped reply tells the overlay to suppress its static fallback too.
fn no_scoped_marks(highlight: Option<HighlightVM>) -> bool {
    highlight.is_some_and(|h| h.scoped_only && h.targets.is_empty() && h.cards.is_empty())
}

fn synergy(t: &Tracker, card_id: &str) -> Vec<String> {
    let vm = query(t, card_id, MatchSide::Me).expect("应出协同高亮块");
    assert!(!vm.targets.is_empty(), "展示清单必须有同次匹配的区域事实");
    vm.cards.into_iter().map(|c| c.card_id).collect()
}

/* ───────────────────────────── 用例 ───────────────────────────── */

#[test]
fn temporary_hand_marks_follow_the_generating_action_and_current_card() {
    let mut t = tracker(&[]);
    let mut p = begin(
        &mut t,
        "20:BT_006:1:HAND 21:TID_707:1:PLAY 22:TLC_449:1:PLAY 23:S_1:1:DECK",
    );
    let marked = |t: &Tracker| {
        let hand = t.deck_vm().unwrap().hand.unwrap();
        let mut rows: Vec<_> = hand
            .iter()
            .filter(|c| c.temporary == Some(true))
            .map(|c| c.entity_id)
            .collect();
        rows.sort_unstable();
        let mut targets: Vec<_> = query(t, "TLC_446", MatchSide::Me)
            .into_iter()
            .flat_map(|h| h.targets)
            .filter(|m| !m.secondary)
            .filter_map(|m| m.entity_id)
            .collect();
        targets.sort_unstable();
        assert_eq!(rows, targets);
        rows
    };
    log(&mut t, &mut p, "@22 CARDTYPE=LOCATION\n>PLAY 20 0\n@20 z=PLAY\n>POWER 20 0\n+30 S_1\n:t=S\n:p=1\n:z=HAND\n:CREATOR=20\n@23 z=HAND\n.\n.");
    assert_eq!(marked(&t), [30]);
    log(
        &mut t,
        &mut p,
        "@30 3630=0\n>TRIGGER 21 0\n+31 S_1\n:t=S\n:p=1\n:z=HAND\n:CREATOR=21\n.",
    );
    assert_eq!(marked(&t), [31]);
    log(
        &mut t,
        &mut p,
        "@31 DISPLAYED_CREATOR=20\n>POWER 21 0\n+32 S_1\n:t=S\n:p=1\n:z=HAND\n:CREATOR=21\n.",
    );
    assert!(marked(&t).is_empty());
    log(
        &mut t,
        &mut p,
        ">POWER 22 0\n+33 M_1\n:t=M\n:p=1\n:z=HAND\n:CREATOR=22\n@1 STEP=MAIN_ACTION",
    );
    assert!(marked(&t).is_empty());
    log(&mut t, &mut p, "@22 LOCATION_ACTION_COOLDOWN=1\n.");
    assert_eq!(marked(&t), [33]);
    log(&mut t, &mut p, "@33 z=GRAVEYARD\n@33 z=HAND");
    assert!(marked(&t).is_empty());
}

#[test]
fn yshaarj_progress_belongs_to_the_identified_hand_entity() {
    use hm_contract::presentation::UiText;
    let mut t = custom_tracker(
        vec![card("BE_784", 131851, "亚煞极，泰坦杀神", 9, "MINION")],
        &[],
        &[],
    );
    let mut p = begin(&mut t, "20:BE_784:1:HAND 21:BE_784:1:HAND 22:M_1:1:HAND");
    let note = |tracker: &Tracker, side, entity_id| {
        tracker
            .card_related_context(
                "BE_784",
                Some(&CardQueryContext {
                    side,
                    entity_id,
                    match_started_at: tracker.match_started_at().unwrap(),
                }),
            )
            .condition_note
    };
    log(&mut t, &mut p, "@20 TAG_SCRIPT_DATA_NUM_1=4");
    assert_eq!(
        note(&t, MatchSide::Me, Some(20)),
        Some(UiText::with_vars(
            "pop.yshaarjRemaining",
            [("n", UiText::raw("4"))],
        ))
    );
    assert_eq!(note(&t, MatchSide::Opp, Some(20)), None);
    assert_eq!(note(&t, MatchSide::Me, Some(21)), None);
    assert_eq!(note(&t, MatchSide::Me, None), None);
    log(&mut t, &mut p, "@20 TAG_SCRIPT_DATA_NUM_1=0");
    assert_eq!(
        note(&t, MatchSide::Me, Some(20)),
        Some(UiText::key("pop.yshaarjReady"))
    );
    log(&mut t, &mut p, "@20 TAG_SCRIPT_DATA_NUM_1=31");
    assert_eq!(note(&t, MatchSide::Me, Some(20)), None);
    log(
        &mut t,
        &mut p,
        "@20 TAG_SCRIPT_DATA_NUM_1=1\n@20 z=DECK\n@20 z=HAND",
    );
    assert_eq!(note(&t, MatchSide::Me, Some(20)), None);
}

#[test]
fn sundancer_blessing_distinguishes_hand_partners_board_targets_and_the_original_trigger() {
    let mut t = custom_tracker(
        vec![
            card("BE_152", 129131, "太阳舞者", 4, "MINION"),
            card("BE_152t", 130638, "太阳的祝福", 2, "SPELL"),
        ],
        &[],
        &[],
    );
    let mut p = begin(&mut t, "20:BE_152t:1:HAND 21:M_1:1:HAND 22:M_1:1:PLAY 23:M_1:2:PLAY 24:M_1:2:PLAY 25:BE_152:2:PLAY");
    log(&mut t, &mut p, "@22 CARDTYPE=MINION\n@23 CARDTYPE=MINION\n@24 CARDTYPE=MINION\n@25 CARDTYPE=MINION\n@22 STEALTH=1\n@24 STEALTH=1\n@25 ELUSIVE=1");
    let targets = |t: &Tracker, id, entity| {
        t.highlight_related(id, MatchSide::Me, Some(entity))
            .unwrap()
            .targets
            .into_iter()
            .filter_map(|m| m.entity_id)
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(targets(&t, "BE_152t", 20), [21, 22, 23].into());
    assert_eq!(targets(&t, "BE_152", 20), [21].into());
    log(&mut t, &mut p, "@22 332=1\n@23 311=1");
    assert_eq!(targets(&t, "BE_152t", 20), [21, 22].into());
    log(
        &mut t,
        &mut p,
        "@23 CANT_BE_TARGETED_BY_SPELLS=0\n@22 CANT_BE_TARGETED_BY_OPPONENTS=1",
    );
    assert_eq!(targets(&t, "BE_152t", 20), [21, 22, 23].into());
    log(&mut t, &mut p, "@3 CURRENT_PLAYER=1\n@1 STEP=MAIN_END\n>TRIGGER 25 0\n+90\n:p=2\n:z=HAND\n:CREATOR=25\n:DISPLAYED_CREATOR=25\n.\n.");
    let face = |t: &Tracker, entity| {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == entity)
            .unwrap()
            .card_id
    };
    assert_eq!(face(&t, 90).as_deref(), Some("BE_152t"));
    log(&mut t, &mut p, "@90 DISPLAYED_CREATOR=23");
    assert_eq!(face(&t, 90), None);
    log(&mut t, &mut p, "@1 STEP=MAIN_ACTION\n>TRIGGER 25 0\n+91\n:p=2\n:z=HAND\n:CREATOR=25\n:DISPLAYED_CREATOR=25\n.\n.");
    assert_eq!(face(&t, 91), None);
}

#[test]
fn mugzee_reads_the_starting_list_and_keeps_granted_powers_with_their_source() {
    let mut catalog = cards();
    catalog.extend([
        card("JAIL_800", 126416, "穆格·兹伊", 6, "MINION"),
        card("JAIL_800hp1", 127468, "穆格的魔法", 0, "HERO_POWER"),
        card("JAIL_800hp2", 127476, "兹伊的力量", 0, "HERO_POWER"),
    ]);
    let db = MapCardsDb {
        alias_lookup: true,
        ..MapCardsDb::from_cards(catalog)
    };
    let mut t = Tracker::new(Box::new(db)).with_rules(Box::new(repo_rules()));
    let _parser = begin(&mut t, "10:JAIL_800:1:DECK");
    let branches = |tracker: &Tracker, side, entity| {
        tracker
            .dynamic_related_for("JAIL_800", side, entity)
            .and_then(|pool| pool.branches)
            .unwrap_or_default()
            .into_iter()
            .map(|b| {
                (
                    b.label,
                    b.cards.into_iter().map(|c| c.card_id).collect::<Vec<_>>(),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    import_deck(&mut t, &[(126416, 1), (201, 1)]);
    let deck = branches(&t, MatchSide::Me, None);
    assert_eq!(deck["mugzeeEligible"], ["JAIL_800hp1"]);
    assert_eq!(deck["mugzeeSpells"], ["S_1"]);
    import_deck(&mut t, &[(126416, 2), (103, 1)]);
    let deck = branches(&t, MatchSide::Me, None);
    assert_eq!(deck["mugzeeEligible"], ["JAIL_800hp2"]);
    assert!(deck["mugzeeOtherMinions"].contains(&"JAIL_800".to_owned()));
    assert!(branches(&t, MatchSide::Opp, None).is_empty());
    t.on_power(&hm_core::events::PowerEvent::MugZeeOpeningPower {
        controller: 2,
        source: 53,
        entity: 70,
        card_id: "JAIL_800hp2".into(),
    });
    assert!(branches(&t, MatchSide::Opp, Some(54)).is_empty());
    assert_eq!(
        branches(&t, MatchSide::Opp, Some(53))["mugzeeGranted"],
        ["JAIL_800hp2"]
    );
}

#[test]
fn beatrix_uses_each_owners_selection_and_only_unchanged_opening_entities() {
    use hm_core::deckstring::SideboardCard;
    use hm_core::events::PowerEvent;

    let mut t = custom_tracker(
        vec![
            card("JAIL_397", 126621, "指挥官碧阿崔克丝", 5, "MINION"),
            card("JAIL_974", 9100, "竞技场固定随从", 2, "MINION"),
        ],
        &[],
        &[],
    );
    begin(&mut t, "");
    let code = |selected| {
        hm_core::test_support::scenario::deck_code(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(126621, 1)],
            sideboards: vec![SideboardCard {
                owner: 126621,
                card: selected,
                count: 1,
            }],
        })
    };
    let choice = |t: &Tracker, side| {
        t.dynamic_related_for("JAIL_397", side, None)
            .and_then(|pool| pool.cards.into_iter().next())
            .map(|card| card.card_id)
    };
    assert_eq!(choice(&t, MatchSide::Opp), None);
    t.set_active_deck(&code(103)).unwrap();
    t.import_opponent_deck(&code(108)).unwrap();
    assert_eq!(choice(&t, MatchSide::Me).as_deref(), Some("M_1"));
    assert_eq!(choice(&t, MatchSide::Opp).as_deref(), Some("M_2"));
    for mode in ["GT_ARENA", "GT_UNDERGROUND_ARENA"] {
        t.on_power(&PowerEvent::GameMeta {
            game_type: Some(mode.into()),
            build_number: None,
            format_type: None,
            scenario_id: None,
        });
        assert_eq!(choice(&t, MatchSide::Opp).as_deref(), Some("JAIL_974"));
    }
    t.on_power(&PowerEvent::GameMeta {
        game_type: Some("GT_RANKED".into()),
        build_number: None,
        format_type: None,
        scenario_id: None,
    });
    t.on_power(&PowerEvent::BeatrixDeckCopies {
        source: 50,
        controller: 2,
        copies: vec![(91, None), (92, None), (93, None)],
    });
    t.on_power(&PowerEvent::BeatrixCopyRevealed {
        source: 50,
        controller: 1,
        entity: 91,
        card_id: "M_1".into(),
    });
    assert_eq!(choice(&t, MatchSide::Opp).as_deref(), Some("M_2"));
    t.on_power(&PowerEvent::BeatrixCopyRevealed {
        source: 50,
        controller: 2,
        entity: 91,
        card_id: "M_1".into(),
    });
    t.on_power(&PowerEvent::CreatorUpdate {
        entity_id: 92,
        controller: 2,
        zone: "DECK".into(),
        creator_entity_id: Some(301),
        creator_card_id: None,
        creator_dbf_id: None,
    });
    let pool = t
        .dynamic_related_for("JAIL_397", MatchSide::Opp, Some(50))
        .unwrap();
    let branches = pool.branches.unwrap();
    assert_eq!(branches[0].cards[0].card_id, "M_1");
    assert_eq!(branches[1].cards.len(), 1);
    assert_eq!(branches[1].unknown_count, Some(2));
    let marks = query(&t, "JAIL_397", MatchSide::Opp).unwrap();
    let marked: Vec<_> = marks
        .targets
        .iter()
        .filter_map(|target| target.entity_id)
        .collect();
    assert_eq!(marked, [91, 93]);
}

#[test]
fn stampede_effect_row_tracks_the_casters_live_enchantment() {
    let mut tracker = custom_tracker(
        vec![
            card("UNG_916", 9603, "奔踏", 1, "SPELL"),
            card("UNG_916e", 9604, "奔踏效果", 0, "ENCHANTMENT"),
            with_race(card("BEAST", 9605, "野兽", 2, "MINION"), "BEAST"),
        ],
        &[],
        &[],
    );
    let mut parser = begin(&mut tracker, "20:UNG_916:1:HAND 21:BEAST:1:HAND 22:BEAST:2:HAND 23:M_1:2:HAND 24:UNG_916:2:HAND 25:BEAST:2:PLAY");
    let targets = |t: &Tracker, id: &str, side, entity| {
        t.card_related_context(
            id,
            Some(&CardQueryContext {
                side,
                entity_id: Some(entity),
                match_started_at: t.match_started_at().unwrap(),
            }),
        )
        .highlight
        .into_iter()
        .flat_map(|vm| vm.targets)
        .filter_map(|target| target.entity_id)
        .collect::<Vec<_>>()
    };
    assert_eq!(targets(&tracker, "UNG_916", MatchSide::Me, 20), [21]);
    assert_eq!(targets(&tracker, "UNG_916", MatchSide::Opp, 24), [22]);
    for entity in [70, 71] {
        log(
            &mut tracker,
            &mut parser,
            &format!("+{entity} UNG_916e\n:p=2\n:t=ENCHANTMENT\n:z=PLAY\n@1 STEP=MAIN_ACTION"),
        );
    }
    let effects = tracker.effects_vm().unwrap();
    assert!(effects.mine.is_empty());
    assert_eq!(effects.opp.len(), 1);
    let row = &effects.opp[0];
    assert_eq!(row.card_id, "UNG_916");
    assert_eq!(row.stacks, Some(2));
    let first = row.entity_id.unwrap();
    let other = if first == 70 { 71 } else { 70 };
    for id in ["UNG_916", "UNG_916e"] {
        assert_eq!(targets(&tracker, id, MatchSide::Opp, first), [22]);
        assert!(targets(&tracker, id, MatchSide::Me, first).is_empty());
    }
    log(
        &mut tracker,
        &mut parser,
        &format!("@{first} z=REMOVEDFROMGAME"),
    );
    assert_eq!(tracker.effects_vm().unwrap().opp[0].entity_id, Some(other));
    assert!(targets(&tracker, "UNG_916", MatchSide::Opp, first).is_empty());
    log(
        &mut tracker,
        &mut parser,
        &format!("@{other} z=REMOVEDFROMGAME"),
    );
    assert!(tracker.effects_vm().is_none());
}

#[test]
fn lock_and_load_active_effect_highlights_only_its_owners_spells() {
    let mut tracker = custom_tracker(
        vec![
            card("AT_061", 9606, "子弹上膛", 0, "SPELL"),
            card("AT_061e", 9607, "子弹上膛效果", 0, "ENCHANTMENT"),
            card("BAR_801", 9608, "击伤猎物", 1, "SPELL"),
        ],
        &[],
        &[],
    );
    let mut parser = begin(
        &mut tracker,
        "21:BAR_801:1:HAND 22:BAR_801:2:HAND 23:M_1:2:HAND",
    );
    log(
        &mut tracker,
        &mut parser,
        "+70 AT_061e\n:p=2\n:t=ENCHANTMENT\n:z=PLAY\n@1 STEP=MAIN_ACTION",
    );
    let effects = tracker.effects_vm().unwrap();
    assert!(effects.mine.is_empty());
    let row = &effects.opp[0];
    assert_eq!(row.entity_id, Some(70));
    let q = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: row.entity_id,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let result = tracker.card_related_context(&row.card_id, Some(&q));
    let targets: Vec<_> = result
        .highlight
        .unwrap()
        .targets
        .into_iter()
        .filter_map(|target| target.entity_id)
        .collect();
    assert_eq!(targets, [22]);
    log(&mut tracker, &mut parser, "@70 z=REMOVEDFROMGAME");
    assert!(tracker.effects_vm().is_none());
}

#[test]
fn carress_keeps_school_pairs_per_hand_entity_and_at_play_start() {
    let mut extra = vec![card("VAC_449", 9710, "歌唱明星卡瑞斯", 5, "MINION")];
    for n in 0..21 {
        let id = if n == 0 {
            "VAC_449t".to_owned()
        } else {
            format!("VAC_449t{n}")
        };
        extra.push(card(&id, 9720 + n, &id, 5, "MINION"));
    }
    for (id, school, dbf) in [("FIRE", "FIRE", 9742), ("FROST", "FROST", 9743)] {
        let mut spell = card(id, dbf, id, 2, "SPELL");
        spell.spell_school = Some(school.into());
        extra.push(spell);
    }
    let mut t = custom_tracker(extra, &[], &[]);
    let mut p = begin(
        &mut t,
        "20:VAC_449:1:HAND 21:VAC_449:2:HAND 31:FIRE:1:HAND 32:FROST:1:HAND 33:FIRE:1:HAND",
    );
    let forms = |t: &Tracker, entity, side| {
        t.card_related_context(
            "VAC_449",
            Some(&CardQueryContext {
                entity_id: Some(entity),
                side,
                match_started_at: t.match_started_at().unwrap(),
            }),
        )
        .dynamic
        .unwrap()
        .cards
    };
    log(&mut t, &mut p, "@31 CARDTYPE=SPELL\n>PLAY 31 0\n+22 VAC_449\n:p=1\n:t=MINION\n:z=HAND\n@31 z=PLAY\n@31 z=GRAVEYARD\n.");
    assert_eq!(forms(&t, 20, MatchSide::Me).len(), 6);
    assert_eq!(forms(&t, 22, MatchSide::Me).len(), 21);
    assert_eq!(forms(&t, 21, MatchSide::Opp).len(), 21);
    let targets = t
        .highlight_related("VAC_449", MatchSide::Me, Some(20))
        .unwrap()
        .targets;
    assert!(targets
        .iter()
        .any(|t| t.entity_id == Some(33) && t.secondary));
    assert!(targets
        .iter()
        .any(|t| t.entity_id == Some(32) && !t.secondary));
    log(
        &mut t,
        &mut p,
        "@32 CARDTYPE=SPELL\n>PLAY 32 0\n@32 z=PLAY\n@32 z=GRAVEYARD\n.",
    );
    let paired = forms(&t, 20, MatchSide::Me);
    assert_eq!(paired.len(), 1);
    assert_eq!(paired[0].card_id, "VAC_449t6");
    assert_eq!(forms(&t, 22, MatchSide::Me).len(), 6);
    log(&mut t, &mut p, "@20 z=DECK\n@20 z=HAND");
    assert_eq!(forms(&t, 20, MatchSide::Me).len(), 21);
}

#[test]
fn school_battlecries_remember_first_spell_from_each_school_for_each_hand_entity() {
    use hm_contract::presentation::UiText;
    let mut cards = vec![
        card("BE_171", 9701, "威能恐魔", 3, "MINION"),
        card("BE_303", 9702, "灼拳智者", 3, "MINION"),
    ];
    for (dbf, id, school) in [
        (9710, "F1", "FIRE"),
        (9711, "F2", "FIRE"),
        (9712, "FR", "FROST"),
        (9713, "AR", "ARCANE"),
    ] {
        let mut spell = card(id, dbf, id, 2, "SPELL");
        spell.spell_school = Some(school.into());
        cards.push(spell);
    }
    let mut t = custom_tracker(cards, &[], &[]);
    let mut parser = begin(&mut t, "20:BE_171:1:HAND 21:BE_303:2:HAND 22:BE_303:1:HAND 31:F1:1:HAND 32:F2:1:HAND 33:FR:1:HAND 34:AR:1:HAND 35:S_1:1:HAND");
    let detail = |t: &Tracker, card_id, entity, side| {
        t.card_related_context(
            card_id,
            Some(&CardQueryContext {
                side,
                entity_id: Some(entity),
                match_started_at: t.match_started_at().unwrap(),
            }),
        )
    };
    let cast = |t: &mut Tracker, p: &mut PowerLogParser, id| {
        log(
            t,
            p,
            &format!("@{id} CARDTYPE=SPELL\n>PLAY {id} 0\n@{id} z=PLAY\n@{id} z=GRAVEYARD\n."),
        );
    };
    cast(&mut t, &mut parser, 35);
    cast(&mut t, &mut parser, 31);
    log(&mut t, &mut parser, "+23 BE_171\n:p=1\n:t=MINION\n:z=HAND");
    let marks = detail(&t, "F2", 32, MatchSide::Me)
        .highlight
        .unwrap()
        .targets;
    assert!(marks.iter().any(|r| r.entity_id == Some(20)
        && r.secondary
        && r.spell_school.as_deref() == Some("FIRE")));
    assert!(marks
        .iter()
        .any(|r| r.entity_id == Some(23) && !r.secondary));
    assert!(!marks.iter().any(|r| r.entity_id == Some(21)));
    cast(&mut t, &mut parser, 32);
    let first = detail(&t, "BE_171", 20, MatchSide::Me);
    assert_eq!(first.dynamic.unwrap().cards[0].card_id, "F1");
    assert_eq!(
        first.condition_note,
        Some(UiText::with_vars(
            "pop.schoolsObserved",
            [("n", UiText::raw("1"))]
        ))
    );
    let marks = first.highlight.unwrap().targets;
    assert!(marks.iter().any(|r| r.entity_id == Some(33)
        && !r.secondary
        && r.spell_school.as_deref() == Some("FROST")));
    cast(&mut t, &mut parser, 33);
    cast(&mut t, &mut parser, 34);
    for (entity, id, ready) in [
        (20, "BE_171", "pop.primusReady"),
        (22, "BE_303", "pop.scholarReady"),
        (23, "BE_171", "pop.primusReady"),
    ] {
        let mine = detail(&t, id, entity, MatchSide::Me);
        assert_eq!(mine.condition_note, Some(UiText::key(ready)));
        let actual: Vec<_> = mine
            .dynamic
            .unwrap()
            .cards
            .into_iter()
            .map(|card| card.card_id)
            .collect();
        assert_eq!(actual, [if entity == 23 { "F2" } else { "F1" }, "FR", "AR"]);
    }
    assert!(detail(&t, "BE_303", 21, MatchSide::Opp).dynamic.is_none());
    log(&mut t, &mut parser, "@20 z=DECK\n@20 z=HAND");
    assert!(detail(&t, "BE_171", 20, MatchSide::Me).dynamic.is_none());
    assert_eq!(
        detail(&t, "BE_303", 22, MatchSide::Me)
            .dynamic
            .unwrap()
            .cards
            .len(),
        3
    );
}

#[test]
fn scorchfist_ready_tag_does_not_invent_spell_history() {
    use hm_contract::presentation::UiText;

    let scholar = card("BE_303", 131007, "灼拳智者", 5, "MINION");
    let mut fire = card("BE_302", 130974, "烈焰震击", 1, "SPELL");
    fire.spell_school = Some("FIRE".into());
    let mut tracker = custom_tracker(vec![scholar, fire], &[], &[]);
    let mut parser = begin(
        &mut tracker,
        "51:BE_303:1:HAND 52:BE_303:1:HAND 56:BE_302:1:HAND",
    );
    let detail = |tracker: &Tracker, face, entity| {
        tracker.card_related_context(
            face,
            Some(&CardQueryContext {
                side: MatchSide::Me,
                entity_id: Some(entity),
                match_started_at: tracker.match_started_at().expect("live test match"),
            }),
        )
    };
    let no_schools = Some(UiText::with_vars(
        "pop.schoolsObserved",
        [("n", UiText::raw("0"))],
    ));

    log(&mut tracker, &mut parser, "@51 386=1");
    let ready = detail(&tracker, "BE_303", 51);
    assert_eq!(ready.condition_note, Some(UiText::key("pop.scholarReady")));
    assert!(ready.dynamic.is_none());
    assert_eq!(detail(&tracker, "BE_303", 52).condition_note, no_schools);

    let forward = ready.highlight.expect("spell school partners");
    assert!(forward
        .targets
        .iter()
        .any(|target| target.entity_id == Some(56) && target.secondary));
    let reverse = detail(&tracker, "BE_302", 56)
        .highlight
        .expect("school battlecry holders");
    assert!(reverse
        .targets
        .iter()
        .any(|target| target.entity_id == Some(51) && target.secondary));
    assert!(reverse
        .targets
        .iter()
        .any(|target| target.entity_id == Some(52) && !target.secondary));

    log(&mut tracker, &mut parser, "@51 POWERED_UP=0");
    assert_eq!(detail(&tracker, "BE_303", 51).condition_note, no_schools);
    log(&mut tracker, &mut parser, "@51 POWERED_UP=1");
    log(&mut tracker, &mut parser, "@51 z=DECK\n@51 z=HAND");
    assert_eq!(detail(&tracker, "BE_303", 51).condition_note, no_schools);

    log(
        &mut tracker,
        &mut parser,
        "+53 BE_303\n:p=1\n:t=MINION\n:z=HAND\n:POWERED_UP=1",
    );
    let reattached = detail(&tracker, "BE_303", 53);
    assert_eq!(
        reattached.condition_note,
        Some(UiText::key("pop.scholarReady"))
    );
    assert!(reattached.dynamic.is_none());
}

#[test]
fn mastermind_distinguishes_future_summons_and_existing_imp_formants() {
    use hm_contract::presentation::UiText;
    let mut tracker = custom_tracker(
        vec![
            card("CAP_406", 9611, "暗金教主谋", 5, "MINION"),
            card("CAP_406e", 9612, "卧底大鬼", 0, "ENCHANTMENT"),
            card("CAP_400t2t", 9613, "卧底小鬼", 3, "MINION"),
        ],
        &[],
        &[],
    );
    import_deck(&mut tracker, &[(9613, 2)]);
    let mut parser = begin(&mut tracker, "20:CAP_406:1:HAND 21:CAP_400t2t:1:HAND 22:CAP_400t2t:2:HAND 23:CAP_400t2t:1:PLAY 24:CAP_400t2t:2:PLAY 25:M_1:2:PLAY 26:CAP_400t2t:1:DECK");
    let detail = |t: &Tracker, side, entity_id| {
        t.card_related_context(
            "CAP_406",
            Some(&CardQueryContext {
                side,
                entity_id: Some(entity_id),
                match_started_at: t.match_started_at().unwrap(),
            }),
        )
    };
    let held = detail(&tracker, MatchSide::Me, 20);
    assert_eq!(
        held.condition_note,
        Some(UiText::key("pop.impFormantsBattlecry"))
    );
    let targets = held.highlight.unwrap().targets;
    assert!(targets
        .iter()
        .any(|t| t.entity_id == Some(21) && !t.secondary));
    for id in [22, 23, 24] {
        assert!(targets
            .iter()
            .any(|t| t.entity_id == Some(id) && t.secondary));
    }
    assert!(!targets.iter().any(|t| t.entity_id == Some(25)));
    assert!(targets
        .iter()
        .any(|t| t.zone == HighlightTargetZone::Deck && t.side == MatchSide::Me && t.secondary));
    log(
        &mut tracker,
        &mut parser,
        "+70 CAP_406e\n:p=2\n:t=ENCHANTMENT\n:z=PLAY\n@1 STEP=MAIN_ACTION",
    );
    let opposite = detail(&tracker, MatchSide::Opp, 70);
    assert_eq!(
        opposite.condition_note,
        Some(UiText::key("pop.impFormantsActive"))
    );
    assert!(opposite
        .highlight
        .unwrap()
        .targets
        .iter()
        .any(|t| t.zone == HighlightTargetZone::Deck && t.side == MatchSide::Me && !t.secondary));
    assert_eq!(
        detail(&tracker, MatchSide::Me, 20).condition_note,
        Some(UiText::key("pop.impFormantsBattlecry"))
    );
}

#[test]
fn shakar_separates_rush_partners_battlecry_progress_and_active_effect() {
    use hm_contract::presentation::UiText;
    let mut t = custom_tracker(
        vec![
            card("BE_565", 9600, "巢穴女王沙卡尔", 5, "MINION"),
            card("BE_565e", 9601, "巢穴女王沙卡尔附魔", 0, "ENCHANTMENT"),
            with_mechanic(card("RUSHER", 9602, "突袭随从", 2, "MINION"), "RUSH"),
        ],
        &[],
        &[],
    );
    import_deck(&mut t, &[(9602, 2)]);
    let mut p = begin(&mut t, "20:BE_565:1:HAND 21:RUSHER:1:HAND 22:M_1:1:PLAY 23:RUSHER:1:PLAY 24:RUSHER:2:PLAY 25:BE_565:2:HAND 26:RUSHER:1:DECK");
    log(&mut t, &mut p, "@22 CARDTYPE=MINION\n@23 CARDTYPE=MINION\n@24 CARDTYPE=MINION\n@22 RUSH=1\n@23 RUSH=1\n@23 RUSH=0\n@24 RUSH=1\n@24 CHARGE=1");
    let marks = |tracker: &Tracker, side, entity| {
        tracker
            .highlight_related("BE_565", side, Some(entity))
            .unwrap()
            .targets
    };
    let mine = marks(&t, MatchSide::Me, 20);
    assert!(mine
        .iter()
        .any(|entry| entry.entity_id == Some(22) && !entry.secondary));
    assert!(mine
        .iter()
        .any(|entry| entry.zone == HighlightTargetZone::Deck && entry.card_id == "RUSHER"));
    assert!(mine.iter().any(|entry| entry.entity_id == Some(21)));
    assert!(!mine
        .iter()
        .any(|entry| matches!(entry.entity_id, Some(23 | 24))));
    assert!(marks(&t, MatchSide::Opp, 25)
        .iter()
        .any(|entry| entry.entity_id == Some(24) && entry.secondary));
    let detail = |tracker: &Tracker, side, entity_id| {
        tracker.card_related_context(
            "BE_565",
            Some(&CardQueryContext {
                side,
                entity_id: Some(entity_id),
                match_started_at: tracker.match_started_at().unwrap(),
            }),
        )
    };
    let remaining = |n: i64| {
        Some(UiText::with_vars(
            "pop.shakarRemaining",
            [("n", UiText::raw(n.to_string()))],
        ))
    };
    assert_eq!(detail(&t, MatchSide::Me, 20).condition_note, remaining(5));
    for id in 40..45 {
        log(
            &mut t,
            &mut p,
            &format!("+{id} M_1\n:p=1\n:t=MINION\n:z=PLAY\n@{id} z=GRAVEYARD"),
        );
    }
    assert_eq!(
        detail(&t, MatchSide::Me, 20).condition_note,
        Some(UiText::key("pop.shakarReady"))
    );
    assert_eq!(detail(&t, MatchSide::Opp, 25).condition_note, remaining(5));
    log(&mut t, &mut p, "@1 TURN=4\n@3 CURRENT_PLAYER=1");
    assert_eq!(detail(&t, MatchSide::Me, 20).condition_note, remaining(5));
    log(
        &mut t,
        &mut p,
        "+65 BE_565e\n:p=2\n:t=ENCHANTMENT\n:z=PLAY\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(
        detail(&t, MatchSide::Opp, 25).condition_note,
        Some(UiText::key("pop.shakarActive"))
    );
    assert_eq!(detail(&t, MatchSide::Me, 20).condition_note, remaining(5));
    log(&mut t, &mut p, "@2 398=4");
    assert_eq!(detail(&t, MatchSide::Me, 20).condition_note, remaining(1));
    log(
        &mut t,
        &mut p,
        "@2 NUM_FRIENDLY_MINIONS_THAT_DIED_THIS_TURN=5",
    );
    assert_eq!(
        detail(&t, MatchSide::Me, 20).condition_note,
        Some(UiText::key("pop.shakarReady"))
    );
    log(&mut t, &mut p, "@1 TURN=5\n@2 CURRENT_PLAYER=1");
    assert_eq!(detail(&t, MatchSide::Me, 20).condition_note, remaining(5));
}

#[test]
fn raith_marks_live_reborn_and_distinguishes_cards_that_grant_it() {
    let mut t = custom_tracker(
        vec![
            card("CAP_806", 127068, "雷斯·范盖斯特", 7, "MINION"),
            with_mechanic(card("CAP_803", 9011, "游荡之魂", 1, "MINION"), "REBORN"),
            card("ULD_265", 9012, "防腐仪式", 1, "SPELL"),
        ],
        &[("ULD_265", &["GIVES_REBORN"])],
        &[],
    );
    let mut p = begin(
        &mut t,
        "20:CAP_803:1:HAND 21:ULD_265:1:HAND 22:M_1:1:PLAY 23:CAP_803:1:PLAY 24:M_1:2:PLAY",
    );
    log(&mut t, &mut p, "@22 CARDTYPE=MINION\n@23 CARDTYPE=MINION\n@24 CARDTYPE=MINION\n@22 REBORN=1\n@23 REBORN=1\n@23 REBORN=0\n@24 REBORN=1");
    let marks = |side| {
        t.highlight_related("CAP_806", side, None)
            .unwrap()
            .targets
            .into_iter()
            .filter_map(|target| target.entity_id.map(|entity| (entity, target.secondary)))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    assert_eq!(
        marks(MatchSide::Me),
        [(20, false), (21, true), (22, false), (23, true)].into()
    );
    assert_eq!(marks(MatchSide::Opp), [(24, false)].into());
    assert!(t
        .dynamic_related_for("CAP_806", MatchSide::Me, None)
        .is_none());
}

#[test]
fn deck_rewards_and_summons_follow_the_cost_of_each_remaining_copy() {
    let mut ship = card("SHIP", 9512, "星舰", 0, "MINION");
    ship.mechanics = Some(vec!["STARSHIP".into()]);
    let mut t = custom_tracker(
        vec![
            card("JAIL_377", 126652, "神圣石索", 2, "SPELL"),
            card("JAIL_379", 126355, "尖塔保安", 3, "MINION"),
            card("JAIL_516", 127319, "血色招募者", 5, "MINION"),
            card("JAIL_327", 126617, "援军光环", 3, "SPELL"),
            card("BE_251", 129787, "星界之泉", 3, "LOCATION"),
            card("TEST_SPELL", 9510, "法术", 3, "SPELL"),
            card("TEST_MINION", 9511, "随从", 5, "MINION"),
            ship,
        ],
        &[],
        &[],
    );
    import_deck(&mut t, &[(9510, 2), (9511, 1), (9512, 1)]);
    let mut p = begin(&mut t, "20:TEST_SPELL:1:DECK 21:TEST_SPELL:1:DECK 22:TEST_MINION:1:DECK 23:SHIP:1:DECK 31:TEST_MINION:2:DECK");
    log(
        &mut t,
        &mut p,
        "@20 COST=2\n@21 COST=5\n@22 COST=1\n@31 COST=6",
    );
    let marks = |t: &Tracker, id| {
        t.highlight_related(id, MatchSide::Me, None)
            .unwrap()
            .targets
    };
    for (id, first_secondary, second_secondary) in
        [("JAIL_377", false, true), ("JAIL_379", true, false)]
    {
        let targets = marks(&t, id);
        for (entity, secondary) in [(20, first_secondary), (21, second_secondary)] {
            assert!(targets
                .iter()
                .any(|r| r.entity_id == Some(entity) && r.secondary == secondary));
        }
        assert!(!targets
            .iter()
            .any(|r| r.card_id == "TEST_SPELL" && r.entity_id.is_none()));
    }
    for id in ["JAIL_327", "JAIL_516"] {
        let q = CardQueryContext {
            side: MatchSide::Me,
            entity_id: None,
            match_started_at: t.match_started_at().unwrap(),
        };
        let pool = t.card_related_context(id, Some(&q)).dynamic.unwrap();
        assert_eq!(
            pool.cards
                .iter()
                .map(|c| (c.card_id.as_str(), c.cost))
                .collect::<Vec<_>>(),
            [("TEST_MINION", 1)]
        );
        assert_eq!(pool.unknown_count, Some(1));
        assert!(marks(&t, id).iter().any(|r| r.entity_id == Some(22)));
        assert!(t
            .highlight_related(id, MatchSide::Opp, None)
            .unwrap()
            .targets
            .is_empty());
    }
    let spring = marks(&t, "BE_251");
    assert!(spring
        .iter()
        .any(|r| r.card_id == "TEST_SPELL" && !r.secondary));
    assert!(spring
        .iter()
        .any(|r| r.card_id == "TEST_MINION" && r.secondary));
    log(&mut t, &mut p, "@22 COST=4\n@20 z=HAND");
    assert!(marks(&t, "JAIL_516").is_empty());
    assert!(!marks(&t, "JAIL_377")
        .iter()
        .any(|r| r.entity_id == Some(20)));
}

#[test]
fn treasuregill_uses_effective_deck_spell_cost_for_each_copy() {
    const SOURCE: &str = "TLC_438";
    let mut t = custom_tracker(
        vec![
            card(SOURCE, 117562, "紫色珍鳃鱼人", 2, "MINION"),
            card("DISCOUNTED", 9517, "获得减费的法术", 3, "SPELL"),
            card("SURCHARGED", 9518, "变贵的法术", 2, "SPELL"),
            with_mechanic(
                card("PASSIVE", 9519, "被动效果", 0, "SPELL"),
                "DUNGEON_PASSIVE_BUFF",
            ),
        ],
        &[],
        &[],
    );
    import_deck(&mut t, &[(9517, 2), (9518, 1), (9519, 1), (103, 1)]);
    let mut p = begin(
        &mut t,
        "10:TLC_438:1:HAND 11:TLC_438:2:HAND 20:DISCOUNTED:1:DECK 21:DISCOUNTED:1:DECK \
         22:SURCHARGED:1:DECK 23:M_1:1:DECK 24:PASSIVE:1:DECK 25:S_1:1:HAND \
         30:DISCOUNTED:2:DECK 31:DISCOUNTED:2:DECK 32::2:DECK",
    );
    log(
        &mut t,
        &mut p,
        "@20 COST=2\n@21 COST=4\n@22 COST=3\n@23 COST=0\n\
         ~30 DISCOUNTED\n:p=2\n:z=DECK\n:COST=1\n\
         ~31 DISCOUNTED\n:p=2\n:z=DECK\n:COST=3",
    );

    let detail = |t: &Tracker, side, entity| {
        t.card_related_context(
            SOURCE,
            Some(&CardQueryContext {
                side,
                entity_id: Some(entity),
                match_started_at: t.match_started_at().unwrap(),
            }),
        )
    };
    let targets = |highlight: HighlightVM, side| {
        assert!(highlight.scoped_only);
        highlight
            .targets
            .into_iter()
            .map(|target| {
                assert_eq!(target.side, side);
                assert_eq!(target.zone, HighlightTargetZone::Deck);
                assert_eq!(target.card_id, "DISCOUNTED");
                assert_eq!(target.known_deck_only, target.entity_id.is_some());
                target.entity_id
            })
            .collect::<Vec<_>>()
    };
    for (side, source, expected_copy, expected_cost) in
        [(MatchSide::Me, 10, 20, 2), (MatchSide::Opp, 11, 30, 1)]
    {
        let detail = detail(&t, side, source);
        let pool = detail.dynamic.expect("牌库施放候选");
        assert_eq!(
            pool.cards
                .iter()
                .map(|card| (card.card_id.as_str(), card.cost))
                .collect::<Vec<_>>(),
            [("DISCOUNTED", expected_cost)]
        );
        assert_eq!(
            targets(detail.highlight.expect("牌库协同"), side),
            [Some(expected_copy)]
        );
    }

    log(&mut t, &mut p, "@21 COST=1");
    assert_eq!(
        targets(
            detail(&t, MatchSide::Me, 10).highlight.unwrap(),
            MatchSide::Me,
        ),
        [Some(20), Some(21), None]
    );
    log(&mut t, &mut p, "@20 z=HAND");
    assert_eq!(
        targets(
            detail(&t, MatchSide::Me, 10).highlight.unwrap(),
            MatchSide::Me,
        ),
        [Some(21), None]
    );

    log(
        &mut t,
        &mut p,
        "@3 CURRENT_PLAYER=1\n~31 DISCOUNTED\n:p=2\n:z=DECK\n:COST=2\n@11 CARDTYPE=MINION\n@30 CARDTYPE=SPELL\n\
         >PLAY 11 0\n@11 z=PLAY\n>POWER 11 0\n@30 z=SETASIDE\n~30 DISCOUNTED\n:p=2\n:t=S\n:z=PLAY\n.\n.",
    );
    let played = t.opponent_row_details(
        SOURCE,
        Some(&CardQueryContext {
            side: MatchSide::Opp,
            entity_id: None,
            match_started_at: t.match_started_at().unwrap(),
        }),
    );
    assert_eq!(played.deck_casts.len(), 1);
    assert_eq!(played.deck_casts[0].card_id, "DISCOUNTED");
    assert!(played.dynamic.is_none());
    assert!(played.highlight.is_none_or(|h| h.targets.is_empty()));
}

#[test]
fn grand_magus_antonidas_highlights_fire_spell_partners_on_its_side() {
    let fire = CardData {
        spell_school: Some("FIRE".into()),
        ..card("FIRE", 9530, "火焰法术", 4, "SPELL")
    };
    let mut t = custom_tracker(
        vec![
            card("SW_113", 64438, "首席法师安东尼达斯", 8, "MINION"),
            fire.clone(),
            with_mechanic(
                CardData {
                    id: "PASSIVE_FIRE".into(),
                    dbf_id: 9531,
                    ..fire
                },
                "DUNGEON_PASSIVE_BUFF",
            ),
            card("FIRE_GENERATOR", 9532, "提供火焰法术的随从", 2, "MINION"),
            card("OTHER_GENERATOR", 9533, "提供其他法术的随从", 2, "MINION"),
        ],
        &[
            (
                "FIRE_GENERATOR",
                &["GENERATES_SPELL", "GENERATES_FIRE_SPELL"],
            ),
            ("OTHER_GENERATOR", &["GENERATES_SPELL"]),
        ],
        &[],
    );
    let mut p = begin(
        &mut t,
        "20:SW_113:1:HAND 21:FIRE:1:HAND 22:FIRE_GENERATOR:1:HAND 23:OTHER_GENERATOR:1:HAND \
         24::1:DECK 25:PASSIVE_FIRE:1:HAND 26:FIRE:1:GRAVEYARD \
         30:SW_113:2:HAND 31:FIRE:2:HAND 32::2:DECK",
    );
    log(&mut t, &mut p, "~24 FIRE\n~32 FIRE");
    for (side, source, expected) in [
        (MatchSide::Me, 20, vec![21, 22, 24]),
        (MatchSide::Opp, 30, vec![31, 32]),
    ] {
        let context = CardQueryContext {
            side,
            entity_id: Some(source),
            match_started_at: t.match_started_at().expect("current match"),
        };
        let highlight = t
            .card_related_context("SW_113", Some(&context))
            .highlight
            .expect("Antonidas fire spell partners");
        let mut entities: Vec<_> = highlight
            .targets
            .iter()
            .map(|target| {
                assert_eq!(target.side, side);
                assert!(matches!(
                    target.zone,
                    HighlightTargetZone::Hand | HighlightTargetZone::Deck
                ));
                target.entity_id.expect("known entity")
            })
            .collect();
        entities.sort_unstable();
        assert_eq!(entities, expected);
    }
}

#[test]
fn erupting_volcano_tracks_fire_partners_and_the_live_location_owner() {
    use hm_contract::presentation::UiText;

    const SOURCE: &str = "CATA_584";
    let spell = |id, dbf, school: &str| CardData {
        spell_school: Some(school.into()),
        ..card(id, dbf, id, 1, "SPELL")
    };
    let mut t = custom_tracker(
        vec![
            card(SOURCE, 123163, "喷发火山", 3, "LOCATION"),
            spell("FIRE", 9520, "FIRE"),
            spell("GENERATOR", 9521, "ARCANE"),
            spell("FROST", 9522, "FROST"),
            with_mechanic(spell("PASSIVE_FIRE", 9523, "FIRE"), "DUNGEON_PASSIVE_BUFF"),
        ],
        &[("GENERATOR", &["GENERATES_FIRE_SPELL"])],
        &[],
    );
    let mut p = begin(
        &mut t,
        "20:CATA_584:1:PLAY 21:CATA_584:1:HAND 22:FIRE:1:HAND 23:GENERATOR:1:HAND \
         24::1:DECK 25::1:DECK 26:FROST:1:HAND \
         30:CATA_584:2:PLAY 31:FIRE:2:HAND 32::2:DECK",
    );
    log(&mut t, &mut p, "~24 FIRE\n~25 PASSIVE_FIRE\n~32 FIRE");
    let detail = |t: &Tracker, id, side, entity_id| {
        t.card_related_context(
            id,
            Some(&CardQueryContext {
                side,
                entity_id,
                match_started_at: t.match_started_at().unwrap(),
            }),
        )
    };
    for (side, location, expected) in [
        (MatchSide::Me, 20, vec![22, 23, 24]),
        (MatchSide::Opp, 30, vec![31, 32]),
    ] {
        let highlight = detail(&t, SOURCE, side, Some(location)).highlight.unwrap();
        assert!(highlight.scoped_only);
        let mut ids = highlight
            .targets
            .into_iter()
            .map(|target| {
                assert_eq!(target.side, side);
                assert!(matches!(
                    target.zone,
                    HighlightTargetZone::Hand | HighlightTargetZone::Deck
                ));
                target.entity_id.unwrap()
            })
            .collect::<Vec<_>>();
        ids.sort_unstable();
        assert_eq!(ids, expected);
    }
    let reverse = |t: &Tracker, id, entity| {
        detail(t, id, MatchSide::Me, Some(entity))
            .highlight
            .is_some_and(|highlight| {
                highlight
                    .targets
                    .iter()
                    .any(|target| target.entity_id == Some(21))
            })
    };
    assert!(reverse(&t, "FIRE", 22));
    assert!(!reverse(&t, "GENERATOR", 23));

    let ready = |t: &Tracker, side, entity| {
        detail(t, SOURCE, side, Some(entity)).condition_note
            == Some(UiText::key("pop.conditionMet"))
    };
    assert!(!ready(&t, MatchSide::Me, 20));
    log(&mut t, &mut p, "@20 POWERED_UP=1");
    assert!(ready(&t, MatchSide::Me, 20));
    assert!(!ready(&t, MatchSide::Opp, 30));
    assert!(!ready(&t, MatchSide::Opp, 20));
    log(&mut t, &mut p, "@20 386=0");
    assert!(!ready(&t, MatchSide::Me, 20));
    log(
        &mut t,
        &mut p,
        "+40 FIRE\n:t=S\n:p=1\n:z=SETASIDE\n>POWER 40 0\n@40 z=PLAY\n@40 z=GRAVEYARD\n.",
    );
    assert!(!ready(&t, MatchSide::Me, 20));
    log(
        &mut t,
        &mut p,
        "@22 CARDTYPE=SPELL\n>PLAY 22 0\n@22 z=PLAY\n@22 COUNTER=1\n@22 z=GRAVEYARD\n.",
    );
    assert!(!ready(&t, MatchSide::Me, 20));
    log(
        &mut t,
        &mut p,
        "+41 FIRE\n:t=S\n:p=1\n:z=HAND\n>PLAY 41 0\n@41 z=PLAY",
    );
    assert!(!ready(&t, MatchSide::Me, 20));
    log(&mut t, &mut p, "@41 z=GRAVEYARD\n.");
    assert!(ready(&t, MatchSide::Me, 20));
    assert_eq!(
        detail(&t, SOURCE, MatchSide::Me, Some(21))
            .condition
            .and_then(|condition| condition.title_key)
            .as_deref(),
        Some("pop.conditionMet")
    );
    assert!(!ready(&t, MatchSide::Opp, 30));

    log(&mut t, &mut p, "@3 CURRENT_PLAYER=1");
    assert!(!ready(&t, MatchSide::Me, 20));
    log(&mut t, &mut p, "@1 TURN=4");
    assert!(!ready(&t, MatchSide::Me, 20));
    assert!(!ready(&t, MatchSide::Opp, 30));
    log(&mut t, &mut p, "~30 CATA_584\n:t=LOCATION\n:POWERED_UP=1");
    assert!(ready(&t, MatchSide::Opp, 30));
    log(&mut t, &mut p, "@30 z=GRAVEYARD");
    assert!(!ready(&t, MatchSide::Opp, 30));
}

#[test]
fn reinforcement_aura_records_only_its_own_recruits_after_play() {
    let mut t = custom_tracker(
        vec![
            card("JAIL_327", 9504, "援军光环", 3, "SPELL"),
            card("TEST_RECRUIT", 9512, "候选随从", 2, "MINION"),
        ],
        &[],
        &[],
    );
    let mut parser = begin(
        &mut t,
        "30:JAIL_327:2:HAND 31:TEST_RECRUIT:2:DECK 32:TEST_RECRUIT:2:DECK 33:TEST_RECRUIT:1:DECK",
    );
    log(&mut t, &mut parser, "@30 CARDTYPE=SPELL\n>PLAY 30 0\n@30 z=SECRET\n.\n@31 CARDTYPE=MINION\n@32 CARDTYPE=MINION\n@33 CARDTYPE=MINION\n>TRIGGER 30 0\n@31 z=PLAY\n>POWER 31 0\n@32 z=PLAY\n.\n@33 z=PLAY\n.");
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: t.match_started_at().unwrap(),
    };
    let row = t.opponent_row_details("JAIL_327", Some(&query));
    assert_eq!(
        row.later_summons
            .iter()
            .map(|card| card.card_id.as_str())
            .collect::<Vec<_>>(),
        ["TEST_RECRUIT"]
    );
    assert!(row.dynamic.is_none());
}

#[test]
fn unseen_atlas_counts_its_own_hand_slot_and_anonymous_cards_on_the_correct_side() {
    let mut t = custom_tracker(
        vec![
            card("JAIL_514", 9705, "秘密监控", 10, "SPELL"),
            card("OTHER", 9706, "其他牌", 1, "MINION"),
        ],
        &[],
        &[],
    );
    let mut p = begin(&mut t, "30:JAIL_514:1:HAND 31:OTHER:1:HAND 32:OTHER:1:DECK");
    log(&mut t, &mut p, "+40\n:p=2\n:z=HAND");
    let targets = |side| t.highlight_related("JAIL_514", side, None).unwrap().targets;
    let own = targets(MatchSide::Me);
    assert_eq!(
        own.iter().filter_map(|r| r.entity_id).collect::<Vec<_>>(),
        [30, 31]
    );
    assert!(own
        .iter()
        .all(|r| r.zone == HighlightTargetZone::Hand && r.side == MatchSide::Me));
    let opp = targets(MatchSide::Opp);
    assert!(opp
        .iter()
        .any(|r| r.entity_id == Some(40) && r.card_id.is_empty() && r.side == MatchSide::Opp));
    assert!(opp.iter().all(|r| r.entity_id != Some(30)));
    log(&mut t, &mut p, "@30 z=GRAVEYARD\n@40 z=DECK");
    assert!(t
        .highlight_related("JAIL_514", MatchSide::Me, None)
        .unwrap()
        .targets
        .iter()
        .all(|r| r.entity_id != Some(30)));
    assert!(t
        .highlight_related("JAIL_514", MatchSide::Opp, None)
        .unwrap()
        .targets
        .iter()
        .all(|r| r.entity_id != Some(40)));
}

#[test]
fn equipped_weapon_conditions_use_the_current_owner_and_live_slot() {
    let mut t = custom_tracker(
        vec![
            card("TRL_349", 9700, "血顶战略家", 3, "MINION"),
            card("WEAPON_A", 9701, "武器", 2, "WEAPON"),
            card("WEAPON_B", 9702, "替换武器", 2, "WEAPON"),
            card("EQUIP_SPELL", 9703, "装备武器的法术", 2, "SPELL"),
            card("ATTACK_ONLY", 9704, "只加攻击的法术", 2, "SPELL"),
        ],
        &[
            ("EQUIP_SPELL", &["EQUIPS_WEAPON"]),
            ("ATTACK_ONLY", &["GIVES_HERO_ATTACK"]),
        ],
        &[],
    );
    let mut p = begin(&mut t, "10:TRL_349:1:HAND 11:WEAPON_A:1:HAND 12:WEAPON_B:1:HAND 13:EQUIP_SPELL:1:HAND 14:ATTACK_ONLY:1:HAND 20:WEAPON_A:2:HAND 21:TRL_349:2:HAND");
    let hover = |tracker: &Tracker, side, entity| {
        let context = CardQueryContext {
            side,
            entity_id: Some(entity),
            match_started_at: tracker.match_started_at().unwrap(),
        };
        tracker.card_related_context("TRL_349", Some(&context))
    };
    let equipped = |tracker: &Tracker| tracker.condition_met_reason("TRL_349").is_some();
    log(&mut t, &mut p, "@20 CARDTYPE=WEAPON\n@20 z=PLAY");
    assert!(!equipped(&t));
    let mine = hover(&t, MatchSide::Me, 10);
    assert!(mine.dynamic.is_none());
    let targets = mine.highlight.unwrap().targets;
    assert!(targets
        .iter()
        .all(|r| r.secondary && r.side == MatchSide::Me));
    assert_eq!(
        targets
            .iter()
            .filter_map(|r| r.entity_id)
            .collect::<Vec<_>>(),
        [11, 12, 13]
    );
    let enemy = hover(&t, MatchSide::Opp, 21);
    assert!(
        enemy
            .highlight
            .as_ref()
            .unwrap()
            .targets
            .iter()
            .any(|r| r.entity_id == Some(20) && !r.secondary),
        "side={:?}, highlights={:?}, equipment={:?}, unknown={:?}",
        enemy.query_side,
        enemy.highlight,
        t.cs.effects,
        t.cs.unknown_type_in_play
    );
    log(&mut t, &mut p, "@11 CARDTYPE=WEAPON\n@11 z=PLAY");
    for id in ["TRL_349", "CS3_022", "WC_024", "BE_169"] {
        assert!(t.condition_met_reason(id).is_some(), "{id}");
    }
    let active = |tracker: &Tracker| {
        hover(tracker, MatchSide::Me, 10)
            .highlight
            .unwrap()
            .targets
            .into_iter()
            .filter(|r| !r.secondary)
            .map(|r| r.entity_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(active(&t), [Some(11)]);
    log(&mut t, &mut p, "+92\n:p=1\n:z=PLAY");
    assert!(equipped(&t));
    assert_eq!(active(&t), [Some(11)]);
    log(
        &mut t,
        &mut p,
        "@11 z=GRAVEYARD\n@12 CARDTYPE=WEAPON\n@12 z=PLAY",
    );
    assert_eq!(active(&t), [Some(12)]);
    log(&mut t, &mut p, "@12 z=GRAVEYARD");
    assert!(!equipped(&t));
    assert!(active(&t).is_empty());
    assert!(hover(&t, MatchSide::Me, 10).condition.is_none());
}

#[test]
fn cannoneer_synergy_tracks_the_controller_zone_and_silence_of_each_copy() {
    let mut t = custom_tracker(
        vec![
            card("CAP_103", 9601, "手持火炮", 3, "WEAPON"),
            card("CAP_106", 9602, "克罗雷船长", 5, "MINION"),
            card("CAP_107", 9603, "火炮长", 1, "MINION"),
            card("CAP_107t", 9604, "火炮手", 1, "MINION"),
            card("DED_519", 9605, "迪菲亚炮手", 3, "MINION"),
        ],
        &[],
        &[],
    );
    let mut p = begin(&mut t, "10:CAP_103:1:HAND 11:CAP_106:1:HAND 12:CAP_107:1:HAND 13:CAP_107t:1:HAND 14:DED_519:1:HAND 20:CAP_107t:1:HAND 21:CAP_107t:1:HAND 22:CAP_107t:2:HAND");
    log(&mut t, &mut p, "@20 CARDTYPE=MINION\n@20 z=PLAY\n@21 CARDTYPE=MINION\n@21 z=PLAY\n@21 SILENCED=1\n@22 CARDTYPE=MINION\n@22 z=PLAY");
    let hover = |tracker: &Tracker, entity, id: &str| {
        let context = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(entity),
            match_started_at: tracker.match_started_at().unwrap(),
        };
        tracker
            .card_related_context(id, Some(&context))
            .highlight
            .unwrap()
            .targets
    };
    for (entity, id) in [(10, "CAP_103"), (11, "CAP_106"), (12, "CAP_107")] {
        let targets = hover(&t, entity, id);
        assert!(targets
            .iter()
            .all(|r| r.side == MatchSide::Me && !matches!(r.entity_id, Some(14 | 22))));
        for (target, secondary) in [(13, true), (20, id == "CAP_107"), (21, true)] {
            assert!(
                targets
                    .iter()
                    .any(|r| r.entity_id == Some(target) && r.secondary == secondary),
                "{id} / {target}: {targets:?}"
            );
        }
    }
    let reverse = hover(&t, 13, "CAP_107t");
    for entity in [10, 11, 12] {
        assert!(reverse.iter().any(|r| r.entity_id == Some(entity)));
    }
    log(&mut t, &mut p, "@20 z=GRAVEYARD");
    assert!(hover(&t, 10, "CAP_103")
        .iter()
        .all(|r| r.entity_id != Some(20)));
}

#[test]
fn arcanomicon_marks_only_friendly_leylines_and_support() {
    let mut tracker = custom_tracker(
        vec![
            card("MEND_505", 9401, "魔网地图", 6, "SPELL"),
            card("MEND_500", 9402, "迸发魔网", 4, "SPELL"),
            card("MEND_506", 9403, "秘魔刃豹", 2, "MINION"),
            card("LOOT_537", 9404, "魔网操控者", 4, "MINION"),
        ],
        &[],
        &[],
    );
    begin(&mut tracker, "10:MEND_505:1:HAND 11:MEND_500:1:HAND 12:MEND_506:1:HAND 13:LOOT_537:1:HAND 14:MEND_505:1:HAND 20:MEND_505:2:HAND 21:MEND_500:2:HAND 22:LOOT_537:2:HAND");
    let hover = |side, entity, id: &str| {
        let query = CardQueryContext {
            side,
            entity_id: Some(entity),
            match_started_at: tracker.match_started_at().unwrap(),
        };
        tracker
            .card_related_context(id, Some(&query))
            .highlight
            .unwrap()
            .targets
    };
    let own = hover(MatchSide::Me, 10, "MEND_505");
    assert!(own
        .iter()
        .all(|t| t.side == MatchSide::Me && !matches!(t.entity_id, Some(10 | 13))));
    assert!(own.iter().any(|t| t.entity_id == Some(11) && !t.secondary));
    for entity in [12, 14] {
        assert!(own
            .iter()
            .any(|t| t.entity_id == Some(entity) && t.secondary));
    }
    assert!(hover(MatchSide::Me, 11, "MEND_500")
        .iter()
        .any(|t| t.entity_id == Some(10) && !t.secondary));
    let opponent = hover(MatchSide::Opp, 20, "MEND_505");
    assert_eq!(opponent.len(), 1);
    assert_eq!(
        (
            opponent[0].side,
            opponent[0].entity_id,
            opponent[0].secondary
        ),
        (MatchSide::Opp, Some(21), false)
    );
}

#[test]
fn bottom_three_demons_follow_the_exact_copies_until_shuffle() {
    use hm_contract::types::{DeckKnownSource, DeckPosition, DeckPositionNamed};
    use hm_core::events::PowerEvent;
    let mut t = custom_tracker(
        vec![
            card("JAIL_510", 9101, "毁灭", 8, "SPELL"),
            with_race(card("JAIL_399t1", 9102, "小鬼奶奶", 8, "MINION"), "DEMON"),
        ],
        &[],
        &[],
    );
    let mut p = begin(&mut t, "16:JAIL_510:1:HAND 21:JAIL_399t1:1:DECK 22:JAIL_399t1:1:DECK 23:D_1:1:DECK 24:JAIL_399t1:1:DECK 25:JAIL_399t1:1:DECK 26:JAIL_399t1:2:DECK");
    let ids = |t: &Tracker| {
        let vm = query(t, "JAIL_510", MatchSide::Me).unwrap();
        assert!(vm.scoped_only);
        vm.targets
            .into_iter()
            .map(|row| {
                assert_eq!(row.side, MatchSide::Me);
                assert!(row.known_deck_only);
                row.entity_id.unwrap()
            })
            .collect::<std::collections::BTreeSet<_>>()
    };
    for (entity, card) in [
        (21, "JAIL_399t1"),
        (22, "JAIL_399t1"),
        (23, "D_1"),
        (24, "JAIL_399t1"),
    ] {
        t.note_deck_known(
            entity,
            1,
            card,
            DeckKnownSource::Reveal,
            Some(DeckPosition::Named(DeckPositionNamed::Bottom)),
        );
    }
    assert_eq!(ids(&t), [22, 24].into());
    let reverse = |t: &Tracker, entity| {
        let request = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(entity),
            match_started_at: t.match_started_at().unwrap(),
        };
        t.card_related_context("JAIL_399t1", Some(&request))
            .highlight
            .is_some_and(|h| {
                h.targets.iter().any(|x| {
                    x.card_id == "JAIL_510"
                        && x.entity_id == Some(16)
                        && x.zone == HighlightTargetZone::Hand
                })
            })
    };
    assert!(reverse(&t, 22));
    assert!(!reverse(&t, 21));
    assert!(!reverse(&t, 26));
    log(&mut t, &mut p, "@24 ZONE=HAND");
    assert_eq!(ids(&t), [21, 22].into());
    t.on_power(&PowerEvent::DeckShuffled { player_id: 1 });
    assert!(ids(&t).is_empty());
    assert!(!reverse(&t, 22));
    log(&mut t, &mut p, "@25 ZONE_POSITION=2");
    assert_eq!(ids(&t), [25].into());
    let deck = t.deck_vm().unwrap();
    assert!(deck.bottom_known.is_empty());
    assert!(t.cs.history.deck_known.mine.contains_key(&25));
    log(&mut t, &mut p, "@25 ZONE_POSITION=0");
    assert!(ids(&t).is_empty());
    log(&mut t, &mut p, "@23 ZONE=HAND");
    assert_eq!(ids(&t), [21, 22, 25].into());
}

#[test]
fn hogger_separates_opening_copies_from_current_and_later_deck_entries() {
    use hm_core::test_support::scenario::parse;
    let mut t = custom_tracker(
        vec![with_rarity(
            card("JAIL_384", 9315, "破链灾星霍格", 7, "MINION"),
            "LEGENDARY",
        )],
        &[],
        &[],
    );
    import_deck(&mut t, &[(9315, 1), (104, 1), (103, 1)]);
    let mut p = begin(&mut t, "30:JAIL_384:1:DECK 31:JAIL_384:2:DECK");
    let trigger = |p: &mut PowerLogParser, t: &mut Tracker, source| {
        let mut events = Vec::new();
        parse(p, &mut events, "Power", &format!("BLOCK_START BlockType=TRIGGER Entity={source} EffectCardId= EffectIndex=1 Target=0 SubOption=-1 TriggerKeyword=START_OF_GAME_KEYWORD"));
        t.feed_power_events(&events, false, true);
    };
    trigger(&mut p, &mut t, 30);
    log(
        &mut t,
        &mut p,
        "+40 L_S\n:p=1\n:z=DECK\n:CREATOR=30\n+41\n:p=1\n:z=DECK\n\
        >TRIGGER 31 0\n+42 L_B\n:p=1\n:z=DECK\n:CREATOR=31\n.\n.",
    );
    trigger(&mut p, &mut t, 31);
    let opposing_events = lines(&mut p, "+45\n:p=2\n:z=DECK\n.");
    assert!(
        opposing_events.iter().any(|e| matches!(
            e,
            hm_core::events::PowerEvent::HoggerDeckCopies { controller: 2, .. }
        )),
        "{opposing_events:?}"
    );
    t.feed_power_events(&opposing_events, false, true);
    log(
        &mut t,
        &mut p,
        "+46 L_S\n:p=1\n:z=DECK\n:CREATOR=31\n@1 STEP=MAIN_ACTION",
    );
    let original = t
        .dynamic_related_for("JAIL_384", MatchSide::Me, Some(30))
        .unwrap();
    assert_eq!(
        original
            .cards
            .iter()
            .map(|card| card.card_id.as_str())
            .collect::<Vec<_>>(),
        ["L_S"]
    );
    assert_eq!(original.unknown_count, Some(1));
    let opponent = t
        .dynamic_related_for("JAIL_384", MatchSide::Opp, Some(31))
        .unwrap();
    assert!(opponent.cards.is_empty());
    assert_eq!(opponent.unknown_count, Some(1));
    log(&mut t, &mut p, "~45 L_B\n:CREATOR=31\n@1 STEP=MAIN_ACTION");
    let revealed = t
        .dynamic_related_for("JAIL_384", MatchSide::Opp, Some(31))
        .unwrap();
    assert_eq!(revealed.cards[0].card_id, "L_B");
    assert_eq!(revealed.unknown_count, None);
    log(
        &mut t,
        &mut p,
        "!41 L_B\n:CREATOR=30\n~41 L_B\n:CREATOR=30\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(
        t.dynamic_related_for("JAIL_384", MatchSide::Me, Some(30))
            .unwrap()
            .unknown_count,
        Some(1)
    );
    assert!(t
        .dynamic_related_for("JAIL_384", MatchSide::Me, Some(31))
        .is_none());
    let marks = t
        .highlight_related("JAIL_384", MatchSide::Me, Some(30))
        .unwrap()
        .targets;
    assert!(marks
        .iter()
        .any(|mark| mark.entity_id == Some(40) && mark.known_deck_only));
    assert!(!marks
        .iter()
        .any(|mark| mark.card_id == "JAIL_384" || matches!(mark.entity_id, Some(42 | 46))));
}

#[test]
fn epoch_keeps_last_turn_plays_separate_from_surviving_entities_and_destruction() {
    let mut t = custom_tracker(
        vec![card("TIME_714", 9314, "时光领主埃博克", 6, "MINION")],
        &[],
        &[],
    );
    let mut p = begin(
        &mut t,
        "20:M_1:1:HAND 21:M_1:1:HAND 22:M_1:1:DECK 30:TIME_714:2:HAND",
    );
    log(
        &mut t,
        &mut p,
        "@20 CARDTYPE=MINION\n@21 CARDTYPE=MINION\n@22 CARDTYPE=MINION\n\
        >PLAY 20 0\n@20 z=PLAY\n.\n>PLAY 21 0\n@21 z=PLAY\n.\n@22 z=PLAY\n\
        @1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1",
    );
    let targets = |t: &Tracker| {
        t.highlight_related("TIME_714", MatchSide::Opp, Some(30))
            .unwrap()
            .targets
            .into_iter()
            .filter_map(|target| target.entity_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(targets(&t), [20, 21]);
    log(&mut t, &mut p, "@21 z=HAND\n@21 z=PLAY");
    assert_eq!(
        targets(&t),
        [20],
        "the same entity was summoned on its return"
    );
    log(
        &mut t,
        &mut p,
        "@30 CARDTYPE=MINION\n>PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
        @20 TO_BE_DESTROYED=1\n>TRIGGER 22 0\n@21 TO_BE_DESTROYED=1\n.\n.\n.\n\
        @20 z=GRAVEYARD\n@1 TURN=5\n@3 CURRENT_PLAYER=0\n@2 CURRENT_PLAYER=1",
    );
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: None,
        match_started_at: t.match_started_at().unwrap(),
    };
    let branches = t
        .opponent_row_details("TIME_714", Some(&query))
        .dynamic
        .unwrap()
        .branches
        .unwrap();
    let ids = |label| {
        branches
            .iter()
            .find(|b| b.label == label)
            .unwrap()
            .cards
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids("epochLastTurn"), ["M_1", "M_1"]);
    assert_eq!(ids("frameJobDestroyTargets"), ["M_1"]);
}

#[test]
fn enemy_deck_effects_keep_board_hand_deck_and_prior_plays_separate() {
    use hm_contract::types::DeckKnownSource;
    let mut t = custom_tracker(
        vec![
            card("CAP_401", 9303, "腐败警员", 3, "MINION"),
            card("CAP_403", 9304, "陷害", 5, "SPELL"),
            card("CAP_400t2t", 9305, "卧底小鬼", 1, "MINION"),
        ],
        &[],
        &[],
    );
    let mut p = begin(&mut t, "10:CAP_401:1:HAND 11:CAP_403:1:HAND 20:CAP_400t2t:2:HAND 21:CAP_400t2t:2:DECK 22:M_1:2:HAND 23:M_1:2:DECK 24:S_1:2:DECK 25:M_1:1:HAND 30:CAP_403:2:HAND 31:CAP_401:2:HAND 32:CAP_400t2t:1:DECK");
    for (entity, owner, card) in [
        (21, 2, "CAP_400t2t"),
        (23, 2, "M_1"),
        (24, 2, "S_1"),
        (32, 1, "CAP_400t2t"),
    ] {
        t.note_deck_known(entity, owner, card, DeckKnownSource::Reveal, None);
    }
    log(
        &mut t,
        &mut p,
        "@22 CARDTYPE=MINION\n@22 z=PLAY\n@25 CARDTYPE=MINION\n@25 z=PLAY",
    );
    let marks = |t: &Tracker, id, side| t.highlight_related(id, side, None).unwrap().targets;
    let constable = marks(&t, "CAP_401", MatchSide::Me);
    assert_eq!(constable.len(), 2);
    assert!(constable
        .iter()
        .all(|r| r.side == MatchSide::Opp && r.card_id == "CAP_400t2t"));
    assert!(constable
        .iter()
        .any(|r| r.zone == HighlightTargetZone::Hand && r.entity_id == Some(20) && r.secondary));
    assert!(constable
        .iter()
        .any(|r| r.zone == HighlightTargetZone::Deck && !r.secondary));
    let spell = marks(&t, "CAP_403", MatchSide::Me);
    assert_eq!(spell.len(), 3, "targets {spell:?}");
    assert!(spell
        .iter()
        .any(|r| r.zone == HighlightTargetZone::Board && r.entity_id == Some(22) && !r.secondary));
    assert_eq!(
        spell
            .iter()
            .filter(|r| r.secondary && r.zone == HighlightTargetZone::Deck)
            .count(),
        2
    );
    assert!(marks(&t, "CAP_403", MatchSide::Opp)
        .iter()
        .any(|r| r.side == MatchSide::Me && r.entity_id == Some(25)));

    log(&mut t, &mut p, "@30 CARDTYPE=SPELL\n>PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n@25 TO_BE_DESTROYED=1\n@22 TO_BE_DESTROYED=1\n+89 CAP_400t2t\n:p=2\n:z=SETASIDE\n:LINKED_ENTITY=32");
    let mut events = Vec::new();
    let option = "Entities[0]=[entityName=卧底小鬼 id=89 zone=SETASIDE zonePos=0 cardId=CAP_400t2t player=2]";
    for (kind, text) in [
        ("Game", "PlayerID=2, PlayerName=Bob#222"),
        (
            "EntityChoices",
            "id=8 Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
        ),
        (
            "EntityChoices",
            "Source=[entityName=陷害 id=30 zone=PLAY zonePos=0 cardId=CAP_403 player=2]",
        ),
        ("EntityChoices", option),
        ("EntitiesChosen", "id=8 Player=Bob#222 EntitiesCount=1"),
        ("EntitiesChosen", option),
    ] {
        hm_core::test_support::scenario::parse(&mut p, &mut events, kind, text);
    }
    t.feed_power_events(&events, false, true);
    log(&mut t, &mut p, ".\n@30 z=GRAVEYARD\n.");
    let row = |t: &Tracker, id| {
        t.opponent_row_details(
            id,
            Some(&CardQueryContext {
                side: MatchSide::Opp,
                entity_id: None,
                match_started_at: t.match_started_at().unwrap(),
            }),
        )
    };
    let details = row(&t, "CAP_403");
    assert!(details.highlight.unwrap().targets.is_empty());
    let groups = details.dynamic.unwrap().branches.unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].label, "frameJobDestroyTargets");
    assert_eq!(groups[0].cards.len(), 1);
    assert_eq!(groups[1].label, "frameJobTop");
    assert_eq!(groups[1].cards[0].card_id, "CAP_400t2t");
    log(
        &mut t,
        &mut p,
        "@30 z=HAND\n>PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n.\n@30 z=GRAVEYARD\n.",
    );
    assert!(row(&t, "CAP_403")
        .dynamic
        .as_ref()
        .and_then(|pool| pool.branches.as_ref())
        .is_none_or(|branches| !branches.iter().any(|b| b.label.starts_with("frameJob"))));

    log(&mut t, &mut p, "@31 CARDTYPE=MINION\n>PLAY 31 0\n@31 z=PLAY\n>POWER 31 0\n+100 CAP_401e\n:p=2\n:t=ENCHANTMENT\n:z=PLAY\n:ATTACHED=32\n.\n.");
    let group = row(&t, "CAP_401")
        .dynamic
        .unwrap()
        .branches
        .unwrap()
        .remove(0);
    assert_eq!(group.label, "frameJobTop");
    assert_eq!(group.cards[0].card_id, "CAP_400t2t");
}

#[test]
fn crystalline_oracle_copies_from_the_other_deck_and_counts_unknown_copies() {
    use hm_contract::types::{DeckKnownSource, PoolSource};
    let mut t = custom_tracker(
        vec![card("UNG_032", 9301, "结晶预言者", 1, "MINION")],
        &[],
        &[],
    );
    let mut p = begin(&mut t, "16:UNG_032:1:HAND 25:M_1:1:DECK 26:M_1:1:DECK 27::1:DECK 36:UNG_032:2:PLAY 45:D_1:2:DECK 46::2:DECK");
    let details = |t: &Tracker, side, entity_id| {
        t.card_related_context(
            "UNG_032",
            Some(&CardQueryContext {
                side,
                entity_id: Some(entity_id),
                match_started_at: t.match_started_at().unwrap(),
            }),
        )
    };
    for id in [25, 26] {
        t.note_deck_known(id, 1, "M_1", DeckKnownSource::Reveal, None);
    }
    t.note_deck_known(45, 2, "D_1", DeckKnownSource::Reveal, None);
    log(&mut t, &mut p, "@36 CARDTYPE=MINION");
    // Establish the opposing board entity via its entry to play.
    log(&mut t, &mut p, "@36 ZONE=HAND\n@36 ZONE=PLAY");
    for (side, entity, expected, target_side) in [
        (MatchSide::Me, 16, "D_1", MatchSide::Opp),
        (MatchSide::Opp, 36, "M_1", MatchSide::Me),
    ] {
        let detail = details(&t, side, entity);
        assert_eq!(detail.query_side, Some(side));
        let pool = detail.dynamic.unwrap();
        assert_eq!(pool.pool_source, Some(PoolSource::OppDeck));
        assert_eq!(
            pool.cards
                .iter()
                .map(|c| c.card_id.as_str())
                .collect::<Vec<_>>(),
            [expected]
        );
        assert_eq!(pool.unknown_count, Some(1));
        let marks = detail.highlight.unwrap();
        let entities: Vec<_> = marks
            .targets
            .iter()
            .map(|target| {
                assert_eq!(target.side, target_side);
                assert_eq!(target.zone, HighlightTargetZone::Deck);
                assert_eq!(target.card_id, expected);
                assert!(target.known_deck_only);
                target.entity_id.unwrap()
            })
            .collect();
        assert_eq!(
            entities,
            if target_side == MatchSide::Me {
                vec![25, 26]
            } else {
                vec![45]
            }
        );
    }
    let code = hm_core::test_support::scenario::deck_code(&DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: vec![(101, 1), (103, 1)],
        sideboards: vec![],
    });
    t.import_opponent_deck(&code).unwrap();
    assert!(t.opp_vm().deck_model_reliable);
    t.note_deck_known(46, 2, "D_1", DeckKnownSource::Reveal, None);
    // The deck size still matches the import, but the imported list contains only one dragon.
    assert!(!t.opp_vm().deck_model_reliable);
    let pool = details(&t, MatchSide::Me, 16).dynamic.unwrap();
    assert_eq!(pool.cards.len(), 1);
    assert_eq!(pool.cards[0].card_id, "D_1");
    assert_eq!(pool.unknown_count, None);
}

#[test]
fn shade_separates_copied_cards_from_cards_that_make_copies() {
    let mut t = custom_tracker(
        vec![
            card("UNG_032", 9301, "结晶预言者", 1, "MINION"),
            card("JAIL_434", 9302, "被奴役的影魔", 2, "MINION"),
        ],
        &[("UNG_032", &["COPIES_FROM_OPPONENT"])],
        &[],
    );
    let mut p = begin(
        &mut t,
        "16:JAIL_434:1:HAND 20:UNG_032:1:HAND 22:M_1:1:HAND 25:UNG_032:1:PLAY 30:M_1:2:DECK",
    );
    log(&mut t, &mut p, "@25 CARDTYPE=MINION\n@30 CARDTYPE=MINION\n>TRIGGER 25 0\n+100 M_1\n:p=1\n:t=M\n:z=HAND\n:CREATOR=25\n.");
    let check = |t: &Tracker| {
        let ctx = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(16),
            match_started_at: t.match_started_at().unwrap(),
        };
        t.card_related_context("JAIL_434", Some(&ctx))
    };
    let detail = check(&t);
    let vm = detail.highlight.unwrap();
    assert!(vm.scoped_only);
    assert!(vm
        .targets
        .iter()
        .any(|r| r.entity_id == Some(20) && r.secondary));
    assert!(vm
        .targets
        .iter()
        .any(|r| r.entity_id == Some(100) && !r.secondary));
    assert!(!vm.targets.iter().any(|r| r.entity_id == Some(22)));
    assert_eq!(detail.dynamic.unwrap().cards[0].card_id, "M_1");
    for (id, entity, planned) in [("UNG_032", 20, true), ("M_1", 100, false)] {
        let ctx = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(entity),
            match_started_at: t.match_started_at().unwrap(),
        };
        let reverse = t.card_related_context(id, Some(&ctx)).highlight.unwrap();
        assert!(reverse
            .targets
            .iter()
            .any(|r| r.card_id == "JAIL_434" && r.entity_id == Some(16) && r.secondary == planned));
    }
    log(&mut t, &mut p, "@100 ZONE=GRAVEYARD");
    assert!(check(&t).dynamic.is_none());
    log(&mut t, &mut p, "+101 M_1\n:p=1\n:t=M\n:z=HAND\n:COPIED_FROM_ENTITY_ID=30\n+102 M_1\n:p=1\n:t=M\n:z=HAND\n:COPIED_FROM_ENTITY_ID=22\n+103 S_1\n:p=1\n:t=S\n:z=HAND\n:COPIED_FROM_ENTITY_ID=30\n@1 STEP=MAIN_ACTION");
    let vm = check(&t).highlight.unwrap();
    let direct = vm
        .targets
        .iter()
        .filter(|r| !r.secondary)
        .map(|r| r.entity_id)
        .collect::<Vec<_>>();
    assert_eq!(direct, [Some(101)]);
}

#[test]
fn customs_enforcer_marks_only_the_created_copy_of_a_known_opposing_deck_card() {
    use hm_contract::types::DeckKnownSource;
    let mut t = custom_tracker(
        vec![card("VAC_440", 9201, "海关执法者", 4, "MINION")],
        &[],
        &[],
    );
    let mut p = begin(&mut t, "16:VAC_440:1:HAND 27:M_1:2:DECK 60:M_2:2:PLAY");
    log(&mut t, &mut p, "+61 HERO_08\n:p=2\n:t=H\n:z=PLAY\n@3 HERO_ENTITY=61\n@60 CARDTYPE=MINION\n>TRIGGER 60 0\n+128 M_1\n:p=2\n:t=M\n:z=DECK\n:CREATOR=60\n.");
    for entity in [27, 128] {
        t.note_deck_known(entity, 2, "M_1", DeckKnownSource::Reveal, None);
    }
    let vm = query(&t, "VAC_440", MatchSide::Me).unwrap();
    let copies: Vec<_> = vm
        .targets
        .iter()
        .filter(|r| r.zone == HighlightTargetZone::Deck)
        .map(|r| (r.entity_id, r.side, r.known_deck_only))
        .collect();
    assert_eq!(copies, [(Some(128), MatchSide::Opp, true)]);
}

#[test]
fn cost_highlights_match_observed_hand_slots_and_mark_deck_planning_separately() {
    let mut t = tracker(&[]);
    import_deck(&mut t, &[(108, 1), (201, 1)]);
    let mut p = begin(&mut t, "16:WW_901:1:HAND 17:WW_901:1:HAND 21:M_1:1:HAND 22:M_1:1:HAND 23:D_2:1:HAND 24:M_1:1:HAND 25:M_1:2:HAND");
    log(
        &mut t,
        &mut p,
        "+@16 ZONE_POSITION=1
@17 ZONE_POSITION=2
@21 ZONE_POSITION=3
@22 ZONE_POSITION=4
@23 ZONE_POSITION=5
@24 ZONE_POSITION=6
@25 ZONE_POSITION=1
@16 COST=2
@17 COST=2
@21 COST=3
@22 COST=2
@23 COST=2
@25 COST=2",
    );
    let query = CardQueryContext {
        side: MatchSide::Me,
        entity_id: Some(16),
        match_started_at: t.match_started_at().expect("对局中"),
    };
    let vm = t
        .card_related_context("WW_901", Some(&query))
        .highlight
        .expect("费用高亮");
    let hand_targets = |vm: &HighlightVM| {
        let mut positions = vm
            .targets
            .iter()
            .filter(|target| target.zone == HighlightTargetZone::Hand)
            .map(|target| {
                assert_eq!(target.side, MatchSide::Me);
                assert!(!target.secondary);
                target.hand_position.expect("精确手牌槽")
            })
            .collect::<Vec<_>>();
        positions.sort_unstable();
        positions
    };
    assert_eq!(hand_targets(&vm), [2, 4, 5]);
    assert!(vm.targets.iter().any(|target| {
        target.zone == HighlightTargetZone::Deck && target.card_id == "M_2" && target.secondary
    }));
    log(&mut t, &mut p, "@22 COST=3\n@23 COST=INVALID");
    let changed = t
        .card_related_context("WW_901", Some(&query))
        .highlight
        .expect("剩余同名实体");
    assert_eq!(hand_targets(&changed), [2]);
    let line_dance = crate::query(&t, "WW_433", MatchSide::Me).expect("3 费手牌");
    assert_eq!(hand_targets(&line_dance), [3, 4]);
}

/// 黑鳞巢母 `CATA_111`（Firestone 19.3.2 `card-id-selectors.ts`：`and(side(inputSide), or(inHand, inDeck), dragon)`）：
/// 手里的龙与牌库里剩余的龙都亮，非龙的随从 / 法术不亮；按（费用，卡名）排序。
#[test]
fn broodmother_lights_dragons_in_hand_and_deck() {
    let mut t = tracker(&[]);
    begin(&mut t, "10:D_2:1:HAND 11:M_1:1:HAND 12:S_1:1:HAND");
    import_deck(&mut t, &[(101, 2), (103, 1), (201, 1)]);
    assert_eq!(synergy(&t, "CATA_111"), ["D_2", "D_1"]);
    assert!(
        query(&t, "M_1", MatchSide::Me).is_none(),
        "没有高亮规则的卡不出任何动态区块"
    );
}

#[test]
fn ghoulish_alchemist_lights_known_concoctions_and_generators_in_hand_and_deck() {
    let mut concoction = card("RLK_570t1", 8801, "Concoction", 3, "SPELL");
    concoction.collectible = false;
    let mut t = custom_tracker(
        vec![
            concoction,
            card("RLK_568", 8802, "Concoctor", 1, "MINION"),
            card("RLK_569", 8803, "Potion Belt", 2, "SPELL"),
            card("FAKE_POTION", 8804, "Concoction", 2, "SPELL"),
            card("RLK_570", 8805, "Ghoulish Alchemist", 2, "MINION"),
        ],
        &[],
        &[],
    );
    begin(
        &mut t,
        "10:RLK_570t1:1:HAND 11:FAKE_POTION:1:HAND 12:RLK_568:1:PLAY 13:RLK_569:2:HAND",
    );
    import_deck(&mut t, &[(8802, 1), (8804, 1)]);
    let vm = query(&t, "RLK_570", MatchSide::Me).expect("fixed Firestone card IDs match");
    let targets: Vec<_> = vm
        .targets
        .iter()
        .map(|target| (target.card_id.as_str(), target.zone))
        .collect();
    assert_eq!(targets.len(), 2);
    assert!(targets.contains(&("RLK_570t1", HighlightTargetZone::Hand)));
    assert!(targets.contains(&("RLK_568", HighlightTargetZone::Deck)));
}

/// 麦迪文的凯旋 `CATA_308`（`and(side(inputSide), or(inDeck, inHand, inPlay), legendary, not(cardType(HERO)))`）：
/// 手牌里的传说法术、牌库里的传说随从、我方场上的传说随从都亮；传说英雄牌与非传说不亮；对手场上的传说随从不算我方。
#[test]
fn medivhs_triumph_lights_legendaries_in_hand_deck_and_play_but_not_hero_cards() {
    let mut t = tracker(&[]);
    begin(
        &mut t,
        "10:L_S:1:HAND 11:L_H:1:HAND 12:M_1:1:HAND 40:L_B:1:PLAY 41:L_1:2:PLAY",
    );
    import_deck(&mut t, &[(104, 1), (103, 2)]);
    assert_eq!(synergy(&t, "CATA_308"), ["L_S", "L_B", "L_1"]);
}

/// 释放野兽 `JAIL_387`（`highlightConditions(and(…, minion), and(…, minion, legendary))`）：任一分支命中即亮，
/// 两支合并成一个集合、不分强弱——手牌与牌库里的随从都亮，法术不亮。
#[test]
fn release_the_beasts_lights_any_branch_as_one_set() {
    let mut t = tracker(&[]);
    begin(&mut t, "10:M_1:1:HAND 11:S_1:1:HAND 12:L_1:1:HAND");
    import_deck(&mut t, &[(101, 1), (201, 2)]);
    assert_eq!(synergy(&t, "JAIL_387"), ["M_1", "D_1", "L_1"]);
}

/// 卡组模型不可靠时只亮手牌、不亮牌库：没导入卡组，或打出过把牌库整副变形的牌（伊莉达 `JAIL_719`，`deckModel.json`
/// 的 `taintOnPlay`）之后。
#[test]
fn deck_is_skipped_while_the_deck_model_is_unreliable() {
    let mut t = tracker(&[]);
    let mut p = begin(&mut t, "10:D_2:1:HAND 11:M_1:1:HAND 50:JAIL_719:1:HAND");
    assert_eq!(synergy(&t, "CATA_111"), ["D_2"], "没导入卡组：只亮手牌");
    import_deck(&mut t, &[(101, 2), (103, 1)]);
    assert_eq!(synergy(&t, "CATA_111"), ["D_2", "D_1"], "导入后牌库也亮");
    log(&mut t, &mut p, ">PLAY 50 0\n@50 z=PLAY\n.");
    assert!(t.cs.deck_model_tainted.mine, "打出伊莉达后牌库模型不再可信");
    assert_eq!(synergy(&t, "CATA_111"), ["D_2"], "变形后只亮手牌");
    for countered in [false, true] {
        let mut t = tracker(&[]);
        let mut p = begin(&mut t, "50:JAIL_719:2:HAND 51:M_1:2:DECK");
        log(&mut t, &mut p, ">PLAY 50 0\n@50 z=PLAY");
        if countered {
            log(&mut t, &mut p, "@50 COUNTER=1");
        }
        log(&mut t, &mut p, ".");
        assert_eq!(
            (t.cs.deck_model_tainted.mine, t.cs.deck_model_tainted.opp),
            (false, !countered)
        );
    }
}

/// 手牌里身份未知的实体（日志没给卡号）不亮也不计数；一张已知的都不符合时整块不出。
#[test]
fn unknown_hand_identities_are_not_lit() {
    let mut t = tracker(&[]);
    begin(&mut t, "10::1:HAND 11::1:HAND 12:D_2:1:HAND");
    assert_eq!(synergy(&t, "CATA_111"), ["D_2"]);
    let mut t = tracker(&[]);
    begin(&mut t, "10::1:HAND 11:M_1:1:HAND");
    assert!(
        no_scoped_marks(query(&t, "CATA_111", MatchSide::Me)),
        "手里没有已知的龙：不出块，身份未知的牌不当成龙"
    );
}

/// 对手侧查询不出：对手手牌 / 牌库的身份不全，Firestone 的 `side(inputSide)` 在这里只有我方成立。
#[test]
fn opponent_side_queries_light_nothing() {
    let mut t = tracker(&[]);
    begin(&mut t, "10:D_2:1:HAND 20:D_1:2:HAND");
    import_deck(&mut t, &[(101, 2)]);
    assert_eq!(synergy(&t, "CATA_111"), ["D_2", "D_1"]);
    assert!(no_scoped_marks(query(&t, "CATA_111", MatchSide::Opp)));
}

/// 梦缚信徒 `EDR_847`（`and(side(inputSide), or(inHand, inDeck), imbue)`）：灌注只有补充表提供。补充事实都已审阅时按
/// 机制亮；手里 / 牌库里补充事实未知的候选不收，不抹掉另一张可确定命中的牌。
#[test]
fn supplement_mechanics_light_only_when_the_facts_are_known() {
    let mut t = tracker(&[]);
    begin(&mut t, "10:I_1:1:HAND 11:M_1:1:HAND");
    import_deck(&mut t, &[(106, 1), (103, 1)]);
    assert_eq!(synergy(&t, "EDR_847"), ["I_1"]);

    let mut t = tracker(&["M_1"]);
    begin(&mut t, "10:I_1:1:HAND 11:M_1:1:HAND");
    import_deck(&mut t, &[(106, 1)]);
    assert_eq!(
        synergy(&t, "EDR_847"),
        ["I_1"],
        "手里的未知候选不影响已知候选"
    );

    let mut t = tracker(&["M_1"]);
    begin(&mut t, "10:I_1:1:HAND");
    import_deck(&mut t, &[(106, 1), (103, 1)]);
    assert_eq!(
        synergy(&t, "EDR_847"),
        ["I_1"],
        "牌库里的未知候选不影响已知候选"
    );

    // 补充事实未知的牌不影响不点名补充标签的规则
    let mut t = tracker(&["M_1"]);
    begin(&mut t, "10:D_2:1:HAND 11:M_1:1:HAND");
    import_deck(&mut t, &[(101, 1), (103, 1)]);
    assert_eq!(synergy(&t, "CATA_111"), ["D_2", "D_1"]);
}

fn custom_tracker(extra: Vec<CardData>, tags: &[(&str, &[&str])], unknown: &[&str]) -> Tracker {
    let mut all = cards();
    all.extend(extra);
    let mut db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        highlight_tags: all
            .iter()
            .filter(|c| !unknown.contains(&c.id.as_str()))
            .map(|c| (c.id.clone(), Vec::new()))
            .collect(),
        ..MapCardsDb::from_cards(all)
    };
    for (id, values) in tags {
        db.highlight_tags
            .insert((*id).into(), values.iter().map(|s| (*s).into()).collect());
    }
    Tracker::new(Box::new(db))
        .with_rules(Box::new(repo_rules()))
        .with_now(Box::new(|| 36_000_000))
}

#[test]
fn hovered_hand_cards_find_service_partners_by_entity_and_card_text() {
    let mut holy = card("HOLY_TEST", 9501, "神圣法术", 1, "SPELL");
    holy.spell_school = Some("HOLY".into());
    let suppliers = [
        ("BE_541", "MINION"),
        ("JAIL_718", "MINION"),
        ("JAIL_880", "MINION"),
        ("JAIL_802", "MINION"),
        ("VAC_954", "MINION"),
        ("BE_209", "MINION"),
        ("BE_725", "MINION"),
        ("BE_723", "MINION"),
        ("JAIL_503", "WEAPON"),
        ("JAIL_504", "MINION"),
    ];
    let mut extra = vec![
        holy,
        with_mechanic(
            card("DR_TEST", 9502, "亡语随从", 3, "MINION"),
            "DEATHRATTLE",
        ),
        with_race(
            with_mechanic(card("BC_TEST", 9503, "战吼元素", 3, "MINION"), "BATTLECRY"),
            "ELEMENTAL",
        ),
        with_mechanic(card("CM_TEST", 9504, "连击随从", 2, "MINION"), "COMBO"),
        with_mechanic(card("CS_TEST", 9505, "连击法术", 2, "SPELL"), "COMBO"),
        card("GAME_005", 9506, "幸运币", 0, "SPELL"),
    ];
    for (i, (id, kind)) in suppliers.iter().enumerate() {
        extra.push(card(id, 9600 + i as i64, id, 3, kind));
    }
    for (id, first, expected) in [
        ("HOLY_TEST", 0, vec![31, 34]),
        ("DR_TEST", 0, vec![22, 30, 32]),
        ("BC_TEST", 2, vec![22, 33, 35]),
        ("CM_TEST", 5, vec![22, 36, 37]),
        ("CS_TEST", 0, vec![31]),
        ("CS_TEST", 5, vec![37]),
        ("GAME_005", 5, vec![38, 39]),
    ] {
        let mut t = custom_tracker(extra.clone(), &[("GAME_005", &["IS_COIN"])], &[]);
        let mut deal = format!("16:{id}:1:HAND 22:JAIL_387:1:HAND 23:BE_725:2:HAND");
        for (i, (supplier, _)) in suppliers.iter().enumerate().skip(first).take(5) {
            deal.push_str(&format!(" {}:{supplier}:1:HAND", i + 30));
        }
        let _parser = begin(&mut t, &deal);
        let entity = 16;
        let ctx = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(entity),
            match_started_at: t.match_started_at().unwrap(),
        };
        let mut actual: Vec<_> = t
            .card_related_context(id, Some(&ctx))
            .highlight
            .unwrap()
            .targets
            .iter()
            .filter_map(|target| target.entity_id)
            .collect();
        actual.sort_unstable();
        assert_eq!(actual, expected, "{id}");
    }
}

#[test]
fn chromie_highlights_only_played_cards_still_in_the_friendly_deck() {
    let mut t = custom_tracker(
        vec![card("TIME_103", 121_672, "克罗米", 6, "MINION")],
        &[],
        &[],
    );
    let mut p = begin(
        &mut t,
        "14:S_1:1:HAND 15:M_2:1:HAND 16:TIME_103:1:HAND 30::1:DECK 31::1:DECK 32::2:DECK",
    );
    log(
        &mut t,
        &mut p,
        "~30 S_1\n~32 S_1\n>PLAY 14 0\n@14 z=PLAY\n@14 z=GRAVEYARD\n.",
    );
    let match_started_at = t.match_started_at().unwrap();
    let ctx = CardQueryContext {
        side: MatchSide::Me,
        entity_id: Some(16),
        match_started_at,
    };
    let view = t.card_related_context("TIME_103", Some(&ctx));
    let highlight = view.highlight.unwrap();
    assert!(highlight.scoped_only);
    assert_eq!(highlight.targets.len(), 1);
    let result = &highlight.targets[0];
    assert_eq!(result.card_id, "S_1");
    assert_eq!(result.side, MatchSide::Me);
    assert_eq!(result.entity_id, Some(30));
    assert_eq!(result.zone, HighlightTargetZone::Deck);
    assert!(result.known_deck_only);
    log(&mut t, &mut p, "@30 z=HAND");
    assert!(t
        .card_related_context("TIME_103", Some(&ctx))
        .highlight
        .unwrap()
        .targets
        .is_empty());
}

#[test]
fn unbound_deck_highlights_follow_revealed_copies_in_both_directions() {
    let mut holy = card("HOLY_TEST", 9501, "神圣法术", 1, "SPELL");
    holy.spell_school = Some("HOLY".into());
    let mut t = custom_tracker(
        vec![holy, card("BE_171", 9502, "威能恐魔", 3, "MINION")],
        &[],
        &[],
    );
    let mut p = begin(&mut t,
        "16:HOLY_TEST:1:HAND 17:CATA_111:1:HAND 18:BE_171:1:HAND 30::1:DECK 31::1:DECK 32::1:DECK 33::2:DECK 34::1:DECK");
    log(
        &mut t,
        &mut p,
        "~30 D_1\n~31 BE_171\n~32 HOLY_TEST\n~33 BE_171",
    );
    let in_deck = |t: &Tracker, id: &str, entity| {
        let query = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(entity),
            match_started_at: t.match_started_at().unwrap(),
        };
        t.card_related_context(id, Some(&query))
            .highlight
            .into_iter()
            .flat_map(|highlight| highlight.targets)
            .filter(|target| target.zone == HighlightTargetZone::Deck)
            .map(|target| (target.entity_id, target.known_deck_only, target.secondary))
            .collect::<Vec<_>>()
    };
    assert_eq!(in_deck(&t, "CATA_111", 17), [(Some(30), true, true)]);
    assert_eq!(in_deck(&t, "BE_171", 18), [(Some(32), true, false)]);
    assert_eq!(in_deck(&t, "HOLY_TEST", 16), [(Some(31), true, true)]);
    log(&mut t, &mut p, "@30 z=HAND\n@31 z=HAND\n@32 z=HAND");
    for (id, entity) in [("CATA_111", 17), ("BE_171", 18), ("HOLY_TEST", 16)] {
        assert!(in_deck(&t, id, entity).is_empty());
    }
}

#[test]
fn mastermind_yogg_highlights_only_known_deck_spells() {
    let mut t = custom_tracker(
        vec![
            card("BE_009", 132547, "古神主谋尤格-萨隆", 10, "MINION"),
            card("BE_009t4", 132551, "尤格-萨隆的领域", 0, "SPELL"),
        ],
        &[],
        &[],
    );
    let mut p = begin(
        &mut t,
        "16:BE_009:1:HAND 17:BE_009t4:1:HAND 18:S_1:1:HAND 19:BE_009:2:HAND 30::1:DECK 31::1:DECK 32::2:DECK 33::1:DECK",
    );
    log(&mut t, &mut p, "~30 S_1\n~31 M_1\n~32 S_1");

    for source in ["BE_009", "BE_009t4"] {
        let highlight = query(&t, source, MatchSide::Me).expect("两张牌均有牌库规则");
        assert_eq!(highlight.targets.len(), 1);
        let target = &highlight.targets[0];
        assert_eq!(target.card_id, "S_1");
        assert_eq!(target.side, MatchSide::Me);
        assert_eq!(target.zone, HighlightTargetZone::Deck);
        assert_eq!(target.entity_id, Some(30));
        assert!(target.known_deck_only);
        let opponent = query(&t, source, MatchSide::Opp);
        assert!(
            opponent
                .as_ref()
                .is_none_or(|highlight| highlight.targets.is_empty() && highlight.cards.is_empty()),
            "{source}: {opponent:?}"
        );
    }

    log(&mut t, &mut p, "@30 z=HAND");
    for source in ["BE_009", "BE_009t4"] {
        assert!(query(&t, source, MatchSide::Me)
            .is_none_or(|highlight| highlight.targets.is_empty() && highlight.cards.is_empty()));
    }
}

#[test]
fn old_god_event_cards_highlight_only_friendly_hand_and_deck() {
    let mut t = custom_tracker(
        vec![
            card("BE_EVENT_105", 132665, "Fallen Horusath", 6, "MINION"),
            card(
                "BE_EVENT_108",
                132536,
                "Whispers of the Old Gods",
                4,
                "SPELL",
            ),
            card("BE_009", 132547, "Mastermind Yogg-Saron", 10, "MINION"),
            card("BE_013", 132339, "C'Thun, Eye of the Empire", 9, "MINION"),
            card("BE_017", 128389, "N'Zoth, Dream's End", 9, "MINION"),
            card("BE_784", 131851, "Y'Shaarj, Titan Bane", 9, "MINION"),
        ],
        &[],
        &[],
    );
    let mut p = begin(
        &mut t,
        "16:BE_EVENT_105:1:HAND 17:BE_EVENT_108:1:HAND 20:BE_009:1:HAND 21:BE_017:1:HAND 22:BE_009:2:HAND 23:M_1:1:HAND 30::1:DECK 31::1:DECK 32::2:DECK 33::1:DECK",
    );
    log(&mut t, &mut p, "~30 BE_013\n~31 BE_784\n~32 BE_784");

    let targets = |t: &Tracker, source: &str| {
        let mut targets = query(t, source, MatchSide::Me)
            .expect("两张活动牌均有古神高亮规则")
            .targets
            .into_iter()
            .map(|target| {
                assert_eq!(target.side, MatchSide::Me);
                (target.entity_id, target.zone, target.known_deck_only)
            })
            .collect::<Vec<_>>();
        targets.sort_by_key(|target| target.0);
        targets
    };
    for source in ["BE_EVENT_105", "BE_EVENT_108"] {
        assert_eq!(
            targets(&t, source),
            [
                (Some(20), HighlightTargetZone::Hand, false),
                (Some(21), HighlightTargetZone::Hand, false),
                (Some(30), HighlightTargetZone::Deck, true),
                (Some(31), HighlightTargetZone::Deck, true),
            ],
            "{source}"
        );
    }

    log(&mut t, &mut p, "@20 z=PLAY\n@30 z=GRAVEYARD");
    for source in ["BE_EVENT_105", "BE_EVENT_108"] {
        assert_eq!(
            targets(&t, source),
            [
                (Some(21), HighlightTargetZone::Hand, false),
                (Some(31), HighlightTargetZone::Deck, true),
            ],
            "{source}"
        );
    }
}

#[test]
fn horusath_condition_uses_successful_old_god_plays_by_its_controller() {
    const SOURCE: &str = "BE_EVENT_105";
    let mut t = custom_tracker(
        vec![
            card(SOURCE, 132665, "Fallen Horusath", 6, "MINION"),
            card("OG_280", 38857, "C'Thun", 10, "MINION"),
            card("BE_009", 132547, "Mastermind Yogg-Saron", 9, "MINION"),
            card("BE_013", 132339, "C'Thun, Eye of the Empire", 9, "MINION"),
            card("BE_017", 128389, "N'Zoth, Dream's End", 9, "MINION"),
            card("BE_784", 131851, "Y'Shaarj, Titan Bane", 9, "MINION"),
        ],
        &[],
        &[],
    );
    let mut p = begin(
        &mut t,
        "16:BE_EVENT_105:1:HAND 17:BE_EVENT_105:2:HAND 20:OG_280:1:HAND \
         21:BE_009:1:DECK 22:BE_013:1:HAND 23:BE_017:2:HAND 24:BE_784:1:HAND \
         25:BE_EVENT_105:1:DECK",
    );
    let condition = |t: &Tracker, side, entity| {
        let query = CardQueryContext {
            side,
            entity_id: entity,
            match_started_at: t.match_started_at().unwrap(),
        };
        t.card_related_context(SOURCE, Some(&query))
            .condition
            .map(|condition| {
                assert_eq!(condition.title_key.as_deref(), Some("pop.conditionMet"));
                condition
                    .cards
                    .into_iter()
                    .map(|card| card.card_id)
                    .collect::<Vec<_>>()
            })
    };
    let own = |t: &Tracker| condition(t, MatchSide::Me, Some(16));
    let opp = |t: &Tracker| condition(t, MatchSide::Opp, Some(17));
    assert_eq!(own(&t), None);
    assert_eq!(opp(&t), None);
    log(&mut t, &mut p, ">PLAY 20 0\n@20 z=PLAY\n.\n@21 z=PLAY");
    assert_eq!(own(&t), None);
    log(
        &mut t,
        &mut p,
        ">PLAY 22 0\n@22 z=PLAY\n@22 COUNTER=1\n@22 z=GRAVEYARD\n.",
    );
    assert_eq!(own(&t), None);
    log(&mut t, &mut p, ">PLAY 23 0\n@23 z=PLAY\n.");
    assert_eq!(opp(&t), Some(vec!["BE_017".to_owned()]));
    assert_eq!(own(&t), None);
    log(&mut t, &mut p, ">PLAY 24 0\n@24 z=PLAY\n.");
    assert_eq!(own(&t), Some(vec!["BE_784".to_owned()]));
    assert_eq!(condition(&t, MatchSide::Me, None), own(&t));
    assert_eq!(condition(&t, MatchSide::Me, Some(17)), None);
    log(&mut t, &mut p, ">PLAY 17 0\n@17 z=PLAY\n.");
    assert_eq!(condition(&t, MatchSide::Opp, None), None);
    let mut restored = PowerLogParser::new();
    let snapshot = lines(
        &mut restored,
        &format!(
            "CREATE_GAME\nGameEntity EntityID=1\n:TURN=4\n:STEP=MAIN_ACTION\n\
             Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n:CURRENT_PLAYER=1\n\
             Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n:CURRENT_PLAYER=0\n\
             {}@1 STEP=MAIN_ACTION",
            dealt("16:BE_EVENT_105:1:HAND 17:BE_EVENT_105:2:PLAY 25:BE_EVENT_105:1:DECK"),
        ),
    );
    t.feed_power_events(&snapshot, false, true);
    assert_eq!(own(&t), Some(vec!["BE_784".to_owned()]));
    log(&mut t, &mut restored, ">PLAY 16 0\n@16 z=PLAY\n.");
    assert_eq!(own(&t), None);
}

#[test]
fn arcane_seal_highlights_only_the_exact_friendly_cthun_in_deck() {
    let mut t = custom_tracker(
        vec![
            card("BE_EVENT_106", 132663, "Arcane Seal", 4, "SPELL"),
            card("BE_013", 132339, "C'Thun, Eye of the Empire", 9, "MINION"),
            card("OG_280", 38857, "C'Thun", 10, "MINION"),
        ],
        &[],
        &[],
    );
    let mut p = begin(
        &mut t,
        "16:BE_EVENT_106:1:HAND 20:BE_013:1:HAND 30::1:DECK 31::1:DECK 32::2:DECK 33::1:DECK",
    );
    log(&mut t, &mut p, "~30 BE_013\n~31 OG_280\n~32 BE_013");

    let highlight = query(&t, "BE_EVENT_106", MatchSide::Me).expect("奥术封印有牌库高亮");
    let [target] = highlight.targets.as_slice() else {
        panic!("只应命中己方牌库内的精确卡号：{:?}", highlight.targets);
    };
    assert_eq!(target.card_id, "BE_013");
    assert_eq!(target.entity_id, Some(30));
    assert_eq!(target.side, MatchSide::Me);
    assert_eq!(target.zone, HighlightTargetZone::Deck);
    assert!(target.known_deck_only);

    log(&mut t, &mut p, "@30 z=HAND");
    assert!(query(&t, "BE_EVENT_106", MatchSide::Me)
        .is_none_or(|highlight| highlight.targets.is_empty() && highlight.cards.is_empty()));
}

#[test]
fn treant_partners_distinguish_the_board_hand_and_generator_forms() {
    use hm_contract::arena_draft::ArenaDraftCondition;
    use hm_core::rules::arena_draft::{arena_draft_cards_link, ArenaDraftGeneration};
    let mut t = custom_tracker(
        vec![
            card("BOT_419", 9900, "Dendrologist", 2, "MINION"),
            card("JAM_028", 9901, "Blood Treant", 5, "MINION"),
            card("CORE_BOT_420", 9902, "Landscaping", 3, "SPELL"),
            card("REV_336t4", 9903, "Infused Plot of Sin", 3, "SPELL"),
            card("EDR_271", 9904, "Grove Shaper", 4, "MINION"),
            card("TTN_950t", 9905, "Sapling", 1, "MINION"),
            card("REV_336", 9906, "Plot of Sin", 3, "SPELL"),
        ],
        &[("JAM_028", &["IS_TREANT"])],
        &[],
    );
    let rules = repo_rules();
    let deck = [
        "CORE_BOT_420",
        "EDR_271",
        "REV_336",
        "REV_336t4",
        "TTN_950t",
        "JAM_028",
    ];
    let options = [
        "BOT_419", "DRG_319", "TTN_927", "TTN_954", "BOT_523", "END_009",
    ];
    let draft = ArenaDraftGeneration::new(&*t.cards, Some(&rules), Some("DRUID"), &deck, &options);
    for source in options {
        for partner in deck {
            for (left, right) in [(source, partner), (partner, source)] {
                let condition = matches!(partner, "CORE_BOT_420" | "EDR_271" | "REV_336")
                    .then_some(ArenaDraftCondition::ProvideTreant);
                assert_eq!(
                    draft.condition(&*t.cards, left, right),
                    condition,
                    "{left} + {right}"
                );
            }
            assert_eq!(
                arena_draft_cards_link(&*t.cards, Some(&rules), source, partner),
                partner == "JAM_028",
                "{source} + {partner}"
            );
        }
    }

    let mut p = begin(&mut t, "10:BOT_419:1:HAND 11:CORE_BOT_420:1:HAND 12:EDR_271:1:HAND 13:REV_336t4:1:HAND 14:TTN_950t:1:PLAY 15:JAM_028:1:PLAY 16:JAM_028:2:PLAY 17:JAM_028:1:HAND");
    let targets = |t: &Tracker, source, id| {
        let q = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(id),
            match_started_at: t.match_started_at().unwrap(),
        };
        let mut rows: Vec<_> = t
            .card_related_context(source, Some(&q))
            .highlight
            .into_iter()
            .flat_map(|h| h.targets)
            .filter_map(|r| Some((r.entity_id?, r.secondary)))
            .collect();
        rows.sort_unstable();
        rows
    };
    assert_eq!(
        targets(&t, "BOT_419", 10),
        [(11, true), (12, true), (15, false), (17, true)]
    );
    assert!(targets(&t, "CORE_BOT_420", 11).contains(&(10, true)));
    log(&mut t, &mut p, "@15 DORMANT=1");
    assert!(!targets(&t, "BOT_419", 10)
        .iter()
        .any(|&(entity, _)| entity == 15));
    log(&mut t, &mut p, ">PLAY 10 0\n@10 z=PLAY\n.");
    assert!(!targets(&t, "CORE_BOT_420", 11)
        .iter()
        .any(|&(entity, _)| entity == 10));
    assert!(targets(&t, "BOT_419", 10).is_empty());
}

#[test]
fn outcast_partners_distinguish_playable_cards_from_their_generators() {
    use hm_contract::arena_draft::ArenaDraftCondition;
    use hm_core::rules::arena_draft::{arena_draft_cards_link, arena_draft_condition};
    let mut tracker = custom_tracker(
        vec![
            card("RLK_210", 9901, "Wretched Exile", 2, "MINION"),
            card("DMF_217", 9902, "Line Hopper", 3, "MINION"),
            card("DMF_222", 9903, "Redeemed Pariah", 2, "MINION"),
            card("RLK_215", 9904, "Felerin", 4, "MINION"),
            card("NX2_025", 9905, "Calamity's Grasp", 1, "WEAPON"),
            card("CORE_YOP_001", 9906, "Illidari Studies", 1, "SPELL"),
            with_mechanic(
                card("BE_264", 9907, "Blind Harrower", 1, "MINION"),
                "OUTCAST",
            ),
            with_mechanic(
                card("BT_480", 9908, "Crimson Sigil Runner", 1, "MINION"),
                "OUTCAST",
            ),
        ],
        &[],
        &[],
    );
    let rules = repo_rules();
    for consumer in ["RLK_210", "DMF_217", "DMF_222"] {
        for (partner, direct, condition) in [
            (
                "CORE_YOP_001",
                false,
                Some(ArenaDraftCondition::GenerateOutcast),
            ),
            ("RLK_215", false, Some(ArenaDraftCondition::GenerateOutcast)),
            ("NX2_025", false, Some(ArenaDraftCondition::GenerateOutcast)),
            ("BE_264", true, None),
            ("BT_480", true, None),
            ("M_1", false, None),
        ] {
            for (a, b) in [(consumer, partner), (partner, consumer)] {
                assert_eq!(
                    arena_draft_cards_link(&*tracker.cards, Some(&rules), a, b),
                    direct,
                    "{a} + {b}"
                );
                assert_eq!(
                    arena_draft_condition(&*tracker.cards, Some(&rules), a, b),
                    condition,
                    "{a} + {b}"
                );
            }
        }
    }
    let mut p = begin(&mut tracker, "10:RLK_210:1:PLAY 11:RLK_215:1:HAND 12:NX2_025:1:HAND 13:CORE_YOP_001:1:HAND 14:BE_264:1:HAND 15:BT_480:1:HAND 16:M_1:1:HAND");
    log(&mut tracker, &mut p, "@10 CARDTYPE=MINION");
    let targets = |t: &Tracker, id, card| {
        let query = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(id),
            match_started_at: t.match_started_at().unwrap(),
        };
        let mut v: Vec<_> = t
            .card_related_context(card, Some(&query))
            .highlight
            .into_iter()
            .flat_map(|h| h.targets)
            .filter_map(|row| Some((row.entity_id?, row.secondary)))
            .collect();
        v.sort_unstable();
        v
    };
    assert_eq!(
        targets(&tracker, 10, "RLK_210"),
        [(11, true), (12, true), (13, true), (14, false), (15, false)]
    );
    assert!(targets(&tracker, 11, "RLK_215").contains(&(10, true)));
    log(&mut tracker, &mut p, "@10 SILENCED=1");
    assert!(!targets(&tracker, 11, "RLK_215")
        .iter()
        .any(|(id, _)| *id == 10));
}

#[test]
fn outcast_partners_that_draw_require_a_remaining_outcast_card() {
    use hm_contract::arena_draft::ArenaDraftCondition;
    use hm_core::rules::arena_draft::ArenaDraftGeneration;
    let mut t = custom_tracker(
        vec![
            card("RLK_210", 9901, "Wretched Exile", 2, "MINION"),
            card("SCH_422", 9910, "Double Jump", 1, "SPELL"),
            card("WW_408", 9911, "Bartend-O-Bot", 2, "MINION"),
            with_mechanic(
                card("BT_480", 9908, "Crimson Sigil Runner", 1, "MINION"),
                "OUTCAST",
            ),
        ],
        &[],
        &[],
    );
    let rules = repo_rules();
    // A different offered card cannot supply the target of the option being picked.
    for (deck, expected) in [
        (vec!["RLK_210"], None),
        (
            vec!["RLK_210", "BT_480"],
            Some(ArenaDraftCondition::DrawOutcast),
        ),
    ] {
        let draft = ArenaDraftGeneration::new(
            &*t.cards,
            Some(&rules),
            Some("DEMONHUNTER"),
            &deck,
            &["SCH_422", "WW_408", "BT_480"],
        );
        for tutor in ["SCH_422", "WW_408"] {
            assert_eq!(draft.condition(&*t.cards, "RLK_210", tutor), expected);
            assert_eq!(draft.condition(&*t.cards, tutor, "RLK_210"), expected);
        }
    }

    import_deck(&mut t, &[(9908, 1), (9901, 1), (9910, 1), (9911, 1)]);
    let mut p = begin(
        &mut t,
        "10:RLK_210:1:PLAY 11:SCH_422:1:HAND 12:WW_408:1:HAND 30:BT_480:1:DECK",
    );
    log(&mut t, &mut p, "@10 CARDTYPE=MINION");
    let linked = |t: &Tracker, source, id, target| {
        let q = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(id),
            match_started_at: t.match_started_at().unwrap(),
        };
        t.card_related_context(source, Some(&q))
            .highlight
            .into_iter()
            .flat_map(|h| h.targets)
            .any(|row| row.entity_id == Some(target) && row.secondary)
    };
    for (tutor, id) in [("SCH_422", 11), ("WW_408", 12)] {
        assert!(linked(&t, "RLK_210", 10, id));
        assert!(linked(&t, tutor, id, 10));
    }
    log(&mut t, &mut p, "@30 z=HAND");
    for (tutor, id) in [("SCH_422", 11), ("WW_408", 12)] {
        assert!(!linked(&t, "RLK_210", 10, id));
        assert!(!linked(&t, tutor, id, 10));
    }
}

#[test]
fn myrmidon_marks_both_hover_directions_only_for_reachable_friendly_copies() {
    let mut tracker = custom_tracker(
        vec![
            card("TID_098", 9511, "纳迦侍从", 3, "MINION"),
            card("BT_025", 9512, "智慧圣契", 2, "SPELL"),
            card("TSC_952", 9513, "神圣寿司卷", 1, "SPELL"),
            card("BOT_234", 9514, "萎缩射线", 5, "SPELL"),
        ],
        &[("BT_025", &["SYNERGY_TARGETS_MYRMIDON"])],
        &[],
    );
    let mut p = begin(&mut tracker, "10:TID_098:1:PLAY 11:TID_098:1:PLAY 12:TID_098:2:PLAY 13:TID_098:1:HAND 14:BT_025:1:HAND 15:TSC_952:1:HAND 16:BOT_234:1:HAND");
    log(&mut tracker, &mut p, "@10 CARDTYPE=MINION\n@11 CARDTYPE=MINION\n@12 CARDTYPE=MINION\n@10 IMMUNE=1\n@11 CANT_BE_TARGETED_BY_SPELLS=1");
    let partners = |t: &Tracker, card_id: &str, entity| {
        let ctx = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(entity),
            match_started_at: t.match_started_at().unwrap(),
        };
        let mut ids: Vec<_> = t
            .card_related_context(card_id, Some(&ctx))
            .highlight
            .into_iter()
            .flat_map(|highlight| highlight.targets)
            .filter_map(|target| target.entity_id)
            .collect();
        ids.sort_unstable();
        ids
    };
    for (id, entity) in [("BT_025", 14), ("TSC_952", 15)] {
        assert_eq!(partners(&tracker, id, entity), [10, 13]);
    }
    assert_eq!(partners(&tracker, "TID_098", 10), [14, 15]);
    assert_eq!(partners(&tracker, "TID_098", 13), [14, 15]);
    assert!(partners(&tracker, "TID_098", 11).is_empty());
    assert!(partners(&tracker, "BOT_234", 16).is_empty());
    log(
        &mut tracker,
        &mut p,
        "@11 CANT_BE_TARGETED_BY_SPELLS=0\n@10 SILENCED=1",
    );
    assert_eq!(partners(&tracker, "BT_025", 14), [11, 13]);
    log(&mut tracker, &mut p, "@11 DORMANT=1");
    assert_eq!(partners(&tracker, "TSC_952", 15), [13]);
}

#[test]
fn myrmidon_choose_one_uses_only_the_current_branch_and_target_copy() {
    let mut t = custom_tracker(
        vec![
            card("TID_098", 9511, "纳迦侍从", 3, "MINION"),
            card("EDR_570", 9520, "凶险梦魇", 1, "SPELL"),
            card("EDR_570A", 9521, "噩梦爆发", 1, "SPELL"),
            card("EDR_570B", 9522, "动荡能量", 1, "SPELL"),
        ],
        &[],
        &[],
    );
    let mut p = begin(&mut t, "10:TID_098:1:PLAY 11:TID_098:1:PLAY 14:EDR_570:1:HAND 15:EDR_570A:1:SETASIDE 16:EDR_570B:1:SETASIDE");
    log(&mut t, &mut p, "@10 CARDTYPE=MINION\n@10 DAMAGE=1\n@11 CARDTYPE=MINION\n@14 CARDTYPE=SPELL\n@14 CHOOSE_ONE=1");
    let options = |p: &mut PowerLogParser, t: &mut Tracker, rows: &[&str]| {
        let mut events = Vec::new();
        for row in rows {
            p.handle_line_into(
                &format!("D 21:40:06.5853332 GameState.DebugPrintOptions() - {row}"),
                &mut events,
            );
        }
        t.feed_power_events(&events, false, true);
    };
    let context = |t: &Tracker, face: &str, id| {
        t.card_related_context(
            face,
            Some(&CardQueryContext {
                side: MatchSide::Me,
                entity_id: Some(id),
                match_started_at: t.match_started_at().unwrap(),
            }),
        )
    };
    let marked = |t: &Tracker, face, id| {
        context(t, face, id)
            .highlight
            .into_iter()
            .flat_map(|h| h.targets)
            .filter_map(|r| r.entity_id.map(|entity| (entity, r.secondary)))
            .collect::<Vec<_>>()
    };
    options(
        &mut p,
        &mut t,
        &[
            "id=7",
            "  option 3 type=POWER mainEntity=14 error=NONE errorParam=",
            "    subOption 0 entity=15 error=NONE errorParam=",
            "    subOption 1 entity=16 error=NONE errorParam=",
            "      target 0 entity=10 error=NONE errorParam=",
            "      target 1 entity=11 error=REQ_DAMAGED_TARGET errorParam=",
            "    target 0 entity=11 error=NONE errorParam=",
        ],
    );
    assert_eq!(marked(&t, "TID_098", 10), [(14, true)]);
    assert!(marked(&t, "TID_098", 11).is_empty());
    assert_eq!(marked(&t, "EDR_570", 14), [(10, true)]);
    assert_eq!(
        context(&t, "EDR_570", 14).condition.unwrap().cards[0].card_id,
        "EDR_570B"
    );
    assert_eq!(marked(&t, "EDR_570B", 16), [(10, false)]);
    assert!(marked(&t, "EDR_570A", 15).is_empty());
    assert!(marked(&t, "EDR_570B", 15).is_empty());
    options(
        &mut p,
        &mut t,
        &[
            "id=8",
            "  option 3 type=POWER mainEntity=14 error=NONE errorParam=",
            "    subOption 1 entity=16 error=REQ_TARGET_TO_PLAY errorParam=",
            "      target 0 entity=10 error=NONE errorParam=",
        ],
    );
    assert!(context(&t, "EDR_570", 14).condition.is_none());
    assert!(marked(&t, "EDR_570B", 16).is_empty());
    assert!(marked(&t, "TID_098", 10).is_empty());
}

#[test]
fn myrmidon_uses_each_spells_current_target_packet_in_both_directions() {
    let mut t = custom_tracker(
        vec![
            card("TID_098", 9511, "纳迦侍从", 3, "MINION"),
            card("EX1_622", 9512, "暗言术：灭", 2, "SPELL"),
        ],
        &[],
        &[],
    );
    let mut p = begin(
        &mut t,
        "10:TID_098:1:PLAY 11:TID_098:1:PLAY 12:S_1:1:HAND 13:EX1_622:1:HAND",
    );
    log(&mut t, &mut p, "@10 CARDTYPE=MINION\n@11 CARDTYPE=MINION\n@10 ATK=3\n@11 ATK=5\n@12 CARDTYPE=SPELL\n@13 CARDTYPE=SPELL");
    let options = |t: &mut Tracker, p: &mut PowerLogParser, rows: &[&str]| {
        let mut events = Vec::new();
        for row in rows {
            p.handle_line_into(
                &format!("D 10:00:00.0000000 GameState.DebugPrintOptions() - {row}"),
                &mut events,
            );
        }
        t.feed_power_events(&events, false, true);
    };
    let partners = |t: &Tracker, card: &str, entity| {
        let ctx = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(entity),
            match_started_at: t.match_started_at().unwrap(),
        };
        let mut hits: Vec<_> = t
            .card_related_context(card, Some(&ctx))
            .highlight
            .into_iter()
            .flat_map(|h| h.targets)
            .filter_map(|r| r.entity_id.map(|id| (id, r.secondary)))
            .collect();
        hits.sort_unstable();
        hits
    };
    assert_eq!(partners(&t, "EX1_622", 13), [(11, true)]);
    options(&mut t, &mut p, &[
        "id=23", "option 1 type=POWER mainEntity=[entityName=法术 id=12 zone=HAND zonePos=1 cardId=S_1 player=1] error=NONE errorParam=",
        "target 0 entity=[entityName=纳迦侍从 id=10 zone=PLAY zonePos=1 cardId=TID_098 player=1] error=NONE errorParam=",
        "target 1 entity=11 error=REQ_DAMAGED_TARGET errorParam=",
        "option 2 type=POWER mainEntity=13 error=NONE errorParam=", "target 0 entity=11 error=REQ_ENEMY_TARGET errorParam=",
    ]);
    assert_eq!(partners(&t, "S_1", 12), [(10, true)]);
    assert_eq!(partners(&t, "TID_098", 10), [(12, true)]);
    assert!(partners(&t, "TID_098", 11).is_empty());
    assert!(partners(&t, "EX1_622", 13).is_empty());
    options(
        &mut t,
        &mut p,
        &[
            "id=24",
            "option 1 type=POWER mainEntity=12 error=NONE errorParam=",
            "subOption 0 entity=99 error=NONE errorParam=",
            "target 0 entity=11 error=NONE errorParam=",
        ],
    );
    assert!(partners(&t, "S_1", 12).is_empty());
    assert_eq!(partners(&t, "EX1_622", 13), [(11, true)]);
    options(
        &mut t,
        &mut p,
        &[
            "option 2 type=POWER mainEntity=12 error=NONE errorParam=",
            "target 0 entity=10 error=NONE errorParam=",
        ],
    );
    log(&mut t, &mut p, "@10 ATK=6");
    assert!(partners(&t, "S_1", 12).is_empty());
    assert_eq!(partners(&t, "EX1_622", 13), [(10, true), (11, true)]);
}

#[test]
fn targeted_spell_partners_stop_when_the_board_supplier_loses_its_ability() {
    let mut tracker = custom_tracker(
        vec![
            card("BT_254", 9600, "Sethekk Veilweaver", 2, "MINION"),
            card("CS2_029", 9601, "Fireball", 4, "SPELL"),
            card("CS2_032", 9602, "Flamestrike", 7, "SPELL"),
            card("CATA_557", 9604, "Sylvanas’s Triumph", 2, "SPELL"),
            with_mechanic(
                card("PASSIVE", 9603, "Passive", 0, "SPELL"),
                "DUNGEON_PASSIVE_BUFF",
            ),
        ],
        &[
            ("M_1", &["GENERATES_SPELL"]),
            ("PASSIVE", &["SYNERGY_TARGETS_MINION"]),
        ],
        &[],
    );
    let mut p = begin(&mut tracker, "10:BT_254:1:PLAY 11:CS2_029:1:HAND 12:CS2_032:1:HAND 13:M_1:1:HAND 14:PASSIVE:1:HAND 15:CATA_557:1:HAND 16:CATA_557:1:HAND");
    log(&mut tracker, &mut p, "@10 CARDTYPE=MINION");
    let partners = |t: &Tracker| {
        let query = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(10),
            match_started_at: t.match_started_at().unwrap(),
        };
        let mut found: Vec<_> = t
            .card_related_context("BT_254", Some(&query))
            .highlight
            .into_iter()
            .flat_map(|h| h.targets)
            .map(|h| (h.entity_id, h.secondary))
            .collect();
        found.sort_unstable();
        found
    };
    assert_eq!(
        partners(&tracker),
        [
            (Some(11), false),
            (Some(13), true),
            (Some(15), false),
            (Some(16), false)
        ]
    );
    log(
        &mut tracker,
        &mut p,
        ">PLAY 15 0\n@15 z=PLAY\n@15 z=GRAVEYARD\n.",
    );
    assert_eq!(partners(&tracker), [(Some(11), false), (Some(13), true)]);
    log(&mut tracker, &mut p, "@10 DORMANT=1");
    assert!(partners(&tracker).is_empty());
    log(&mut tracker, &mut p, "@10 DORMANT=0\n@10 SILENCED=1");
    assert!(partners(&tracker).is_empty());
}

#[test]
fn neutral_deck_blockers_belong_to_the_unplayed_copy() {
    let mut tracker = custom_tracker(
        vec![
            card("DRG_231", 9600, "Lightforged Crusader", 7, "MINION"),
            class_card("PALADIN_TEST", "PALADIN"),
        ],
        &[],
        &[],
    );
    let mut p = begin(
        &mut tracker,
        "10:DRG_231:1:HAND 15:DRG_231:1:PLAY 30::1:DECK 31::1:DECK",
    );
    log(
        &mut tracker,
        &mut p,
        "@15 CARDTYPE=MINION\n~30 M_1\n~31 PALADIN_TEST",
    );
    let details = |entity| {
        let query = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(entity),
            match_started_at: tracker.match_started_at().unwrap(),
        };
        tracker.card_related_context("DRG_231", Some(&query))
    };
    let held = details(10);
    let deck: Vec<_> = held
        .highlight
        .unwrap()
        .targets
        .into_iter()
        .filter(|r| r.zone == HighlightTargetZone::Deck)
        .map(|r| (r.entity_id, r.secondary))
        .collect();
    assert_eq!(deck, [(Some(30), false)]);
    let played = details(15);
    assert!(played.condition.is_none());
    assert!(played.highlight.is_none_or(|r| r.targets.is_empty()));
}

#[test]
fn cleric_and_atiesh_follow_their_own_entity_and_zone() {
    let mut t = custom_tracker(
        vec![
            card("WC_803", 7101, "安瑟教士", 1, "MINION"),
            card("TIME_890t", 7102, "圣杖埃提耶什", 4, "WEAPON"),
            card("TIME_890", 7103, "麦迪文", 8, "MINION"),
            card("CS2_007", 7104, "治疗之触", 3, "SPELL"),
            card("CS2_029", 7105, "火球术", 4, "SPELL"),
        ],
        &[
            ("CS2_007", &["RESTORE_HEALTH"]),
            ("CS2_029", &["DEAL_DAMAGE"]),
        ],
        &[],
    );
    let mut p = begin(&mut t, "10:WC_803:1:HAND 11:WC_803:1:HAND 12:TIME_890t:1:HAND 13:TIME_890:1:PLAY 14:TIME_890:2:PLAY 15:CS2_007:1:HAND 16:CS2_029:1:HAND");
    log(&mut t, &mut p, "@13 CARDTYPE=MINION\n@14 CARDTYPE=MINION");
    let targets = |t: &Tracker, card: &str, entity| {
        let query = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(entity),
            match_started_at: t.match_started_at().unwrap(),
        };
        t.card_related_context(card, Some(&query))
            .highlight
            .into_iter()
            .flat_map(|h| h.targets)
            .filter_map(|r| r.entity_id.map(|id| (id, r.secondary)))
            .collect::<Vec<_>>()
    };
    for id in [10, 11] {
        assert!(targets(&t, "CS2_007", 15).contains(&(id, false)));
    }
    log(&mut t, &mut p, "@10 386=1");
    assert!(targets(&t, "WC_803", 10).is_empty());
    assert!(targets(&t, "WC_803", 11).is_empty());
    log(&mut t, &mut p, "@1 TURN=4");
    assert!(targets(&t, "WC_803", 10).contains(&(15, false)));
    // A cumulative value on its own can come from an earlier turn. The delta belongs to
    // the player who healed, including when the healed character belongs to the opponent.
    log(&mut t, &mut p, "@2 AMOUNT_HEALED_THIS_GAME=6\n@2 AMOUNT_HEALED_THIS_GAME=6\n@3 AMOUNT_HEALED_THIS_GAME=3\n@3 AMOUNT_HEALED_THIS_GAME=5");
    assert!(targets(&t, "WC_803", 11).contains(&(15, false)));
    log(&mut t, &mut p, "@2 958=7");
    assert!(targets(&t, "WC_803", 11).is_empty());
    log(&mut t, &mut p, "@10 ZONE=PLAY");
    assert!(!targets(&t, "CS2_007", 15).iter().any(|(id, _)| *id == 10));
    let staff = targets(&t, "TIME_890t", 12);
    assert!(staff.contains(&(13, false)) && staff.contains(&(16, true)));
    assert!(!staff.iter().any(|(id, _)| *id == 14));
    log(&mut t, &mut p, "@12 CARDTYPE=WEAPON\n@12 ZONE=PLAY");
    let staff = targets(&t, "TIME_890t", 12);
    assert!(staff.contains(&(16, false)) && !staff.iter().any(|(id, _)| *id == 13));
    assert!(targets(&t, "CS2_029", 16).contains(&(12, false)));
    log(&mut t, &mut p, "@12 ZONE=GRAVEYARD");
    assert!(!targets(&t, "CS2_029", 16).iter().any(|(id, _)| *id == 12));
}

#[test]
fn medivh_fabled_cost_partners_follow_current_control() {
    use hm_contract::presentation::UiText;

    let mut tracker = custom_tracker(
        vec![
            card("TIME_890", 120060, "Medivh the Hallowed", 10, "MINION"),
            card("TIME_890t", 120064, "Atiesh the Greatstaff", 10, "WEAPON"),
            card("TIME_890t2", 120068, "Karazhan the Sanctum", 10, "LOCATION"),
            card("TEST_WEAPON", 120069, "Other weapon", 1, "WEAPON"),
        ],
        &[],
        &[],
    );
    import_deck(&mut tracker, &[(120068, 2)]);
    let mut parser = begin(
        &mut tracker,
        "20:TIME_890:1:HAND 21:TIME_890t2:1:HAND 22:TIME_890t:1:HAND 23:TIME_890t2:1:DECK \
         25:TIME_890t2:1:HAND 26:TEST_WEAPON:1:HAND 30:TIME_890:2:HAND \
         31:TIME_890t2:2:HAND 32:TIME_890t:2:HAND",
    );
    let hints = |tracker: &Tracker, id, side, entity_id| {
        tracker.card_related_context(
            id,
            Some(&CardQueryContext {
                side,
                entity_id,
                match_started_at: tracker.match_started_at().unwrap(),
            }),
        )
    };
    let targets = |tracker: &Tracker, id: &str, side, entity| {
        tracker
            .highlight_related(id, side, Some(entity))
            .into_iter()
            .flat_map(|highlight| highlight.targets)
            .map(|target| (target.side, target.zone, target.secondary))
            .collect::<Vec<_>>()
    };
    let hand_card = |tracker: &Tracker, entity| {
        tracker
            .deck_vm()
            .unwrap()
            .hand
            .unwrap()
            .into_iter()
            .find(|card| card.entity_id == entity)
            .unwrap()
    };
    let me = MatchSide::Me;
    let opp = MatchSide::Opp;
    let medivh = "TIME_890";
    let staff = "TIME_890t";
    let sanctum = "TIME_890t2";
    let board = HighlightTargetZone::Board;
    let hand = HighlightTargetZone::Hand;
    let deck = HighlightTargetZone::Deck;
    let controls_karazhan = Some(UiText::key("cond.karazhanInPlay"));
    let controls_medivh = Some(UiText::key("cond.controlMedivh"));
    let wields_atiesh = Some(UiText::key("cond.atieshEquipped"));

    log(
        &mut tracker,
        &mut parser,
        "@31 CARDTYPE=LOCATION\n>PLAY 31 0\n@31 z=PLAY\n.",
    );
    let marks = targets(&tracker, medivh, me, 20);
    assert!(marks.contains(&(me, hand, true)) && marks.contains(&(me, deck, true)));
    assert!(marks
        .iter()
        .all(|(side, zone, _)| *side == me && *zone != board));
    assert_eq!(hints(&tracker, medivh, me, Some(20)).condition_note, None);
    assert_eq!(
        hints(&tracker, medivh, opp, Some(30)).condition_note,
        controls_karazhan
    );
    assert_eq!(targets(&tracker, medivh, opp, 30), [(opp, board, false)]);
    assert_eq!(targets(&tracker, sanctum, me, 21), [(me, hand, true)]);
    log(
        &mut tracker,
        &mut parser,
        "@30 CARDTYPE=MINION\n>PLAY 30 0\n@30 z=PLAY\n.",
    );
    assert_eq!(
        hints(&tracker, staff, opp, Some(32)).condition_note,
        Some(UiText::key("cond.medivhInPlay"))
    );

    log(&mut tracker, &mut parser, "@25 CARDTYPE=LOCATION\n>PLAY 25 0\n@25 z=PLAY\n@25 HEALTH=2\n.\n@25 LOCATION_ACTION_COOLDOWN=1\n@20 COST=0");
    assert_eq!(
        hints(&tracker, medivh, me, Some(20)).condition_note,
        controls_karazhan
    );
    assert_eq!(hand_card(&tracker, 20).condition_met, controls_karazhan);
    assert_eq!(hand_card(&tracker, 20).cost, Some(0));
    assert!(targets(&tracker, medivh, me, 20).contains(&(me, board, false)));
    log(&mut tracker, &mut parser, "@20 COST=2");
    assert_eq!(hand_card(&tracker, 20).condition_met, controls_karazhan);
    assert_eq!(hand_card(&tracker, 20).cost, Some(2));
    log(&mut tracker, &mut parser, "@25 DAMAGE=2\n@20 COST=10");
    assert_eq!(hints(&tracker, medivh, me, Some(20)).condition_note, None);
    assert_eq!(hand_card(&tracker, 20).condition_met, None);
    assert_eq!(hand_card(&tracker, 20).cost, Some(10));
    assert!(!targets(&tracker, medivh, me, 20).contains(&(me, board, false)));

    log(
        &mut tracker,
        &mut parser,
        "@20 CARDTYPE=MINION\n>PLAY 20 0\n@20 z=PLAY\n.\n@22 COST=0",
    );
    assert_eq!(hand_card(&tracker, 22).condition_met, controls_medivh);
    assert_eq!(
        hints(&tracker, staff, me, Some(22)).condition_note,
        controls_medivh
    );
    assert!(targets(&tracker, medivh, me, 20).is_empty());
    log(
        &mut tracker,
        &mut parser,
        "@22 CARDTYPE=WEAPON\n>PLAY 22 0\n@22 z=PLAY\n.\n@21 COST=0",
    );
    assert_eq!(targets(&tracker, sanctum, me, 21), [(me, board, false)]);
    assert_eq!(
        hints(&tracker, sanctum, me, Some(21)).condition_note,
        wields_atiesh
    );
    assert_eq!(hand_card(&tracker, 21).condition_met, wields_atiesh);
    assert_eq!(hints(&tracker, sanctum, opp, None).condition_note, None);
    assert!(hints(&tracker, sanctum, opp, None)
        .highlight
        .is_none_or(|marks| marks.targets.is_empty()));

    log(&mut tracker, &mut parser, "@26 CARDTYPE=WEAPON\n@26 z=PLAY");
    assert_eq!(hints(&tracker, sanctum, me, Some(21)).condition_note, None);
    log(&mut tracker, &mut parser, "@22 z=GRAVEYARD\n@21 COST=10");
    assert!(targets(&tracker, sanctum, me, 21).is_empty());
    assert_eq!(hints(&tracker, sanctum, me, Some(21)).condition_note, None);
    assert_eq!(hand_card(&tracker, 21).condition_met, None);
    assert_eq!(hand_card(&tracker, 21).cost, Some(10));
}

#[test]
fn self_damage_synergies_keep_health_payments_and_enemy_targets_out() {
    let mut tracker = custom_tracker(
        vec![
            card("VAC_942", 107812, "Fearless Flamejuggler", 2, "MINION"),
            card("WORK_032", 110850, "Job Shadower", 3, "MINION"),
            card("FIR_955", 115754, "Emberroot Destroyer", 3, "MINION"),
            card("VAC_404t2", 108857, "Nightshade Tea", 1, "SPELL"),
            card("BOT_222", 48113, "Spirit Bomb", 1, "SPELL"),
            card("CS2_062", 950, "Hellfire", 3, "SPELL"),
            card("CS2_029", 315, "Fireball", 4, "SPELL"),
            card("TIME_612", 121011, "Blood Draw", 3, "SPELL"),
            card("REV_504", 77642, "Solid Alibi", 3, "SPELL"),
        ],
        &[],
        &[],
    );
    import_deck(&mut tracker, &[(950, 1)]);
    let mut parser = begin(
        &mut tracker,
        "20:VAC_942:1:HAND 21:WORK_032:1:HAND 22:FIR_955:1:HAND \
         30:VAC_404t2:1:HAND 31:BOT_222:1:HAND 32:TIME_612:1:HAND \
         33:REV_504:1:HAND 34:CS2_029:1:HAND 40:BOT_222:2:HAND",
    );
    let marks = |tracker: &Tracker, card_id, entity_id| {
        tracker
            .card_related_context(
                card_id,
                Some(&CardQueryContext {
                    side: MatchSide::Me,
                    entity_id: Some(entity_id),
                    match_started_at: tracker.match_started_at().unwrap(),
                }),
            )
            .highlight
            .into_iter()
            .flat_map(|highlight| highlight.targets)
            .collect::<Vec<_>>()
    };
    for (supplier, source) in [("VAC_942", 20), ("WORK_032", 21), ("FIR_955", 22)] {
        let forward = marks(&tracker, supplier, source);
        assert!(forward.iter().all(|target| target.side == MatchSide::Me));
        assert!(forward.iter().any(|target| target.entity_id == Some(30)));
        assert!(forward.iter().any(|target| target.entity_id == Some(31)));
        assert!(forward.iter().any(|target| {
            target.card_id == "CS2_062" && target.zone == HighlightTargetZone::Deck
        }));
        assert!(forward
            .iter()
            .all(|target| !matches!(target.entity_id, Some(32..=34 | 40))));
        assert!(marks(&tracker, "BOT_222", 31)
            .iter()
            .any(|target| target.entity_id == Some(source)));
    }
    log(&mut tracker, &mut parser, "@20 CARDTYPE=MINION\n@20 z=PLAY");
    assert!(marks(&tracker, "VAC_942", 20).is_empty());
    assert!(!marks(&tracker, "BOT_222", 31)
        .iter()
        .any(|target| target.entity_id == Some(20)));
}

#[test]
fn azure_dragons_require_another_live_friendly_dragon_for_arcane_spells() {
    for (supplier, dbf) in [("TIME_852", 119524), ("TIME_852t1", 119527)] {
        let mut arcane = card("TEST_ARCANE", 140114, "Arcane spell", 2, "SPELL");
        arcane.spell_school = Some("ARCANE".into());
        let mut fire = card("TEST_FIRE", 140115, "Fire spell", 2, "SPELL");
        fire.spell_school = Some("FIRE".into());
        let mut tracker = custom_tracker(
            vec![
                with_race(card(supplier, dbf, supplier, 5, "MINION"), "DRAGON"),
                with_race(card("TEST_DRAGON", 140113, "Dragon", 4, "MINION"), "DRAGON"),
                arcane,
                fire,
                card("TEST_GENERATOR", 140116, "Generator", 2, "MINION"),
            ],
            &[(
                "TEST_GENERATOR",
                &["GENERATES_SPELL", "GENERATES_ARCANE_SPELL"],
            )],
            &[],
        );
        let mut parser = begin(
            &mut tracker,
            &format!(
                "20:{supplier}:1:HAND 21:{supplier}:1:HAND 22:TEST_DRAGON:2:PLAY \
                      30:TEST_ARCANE:1:HAND 31:TEST_FIRE:1:HAND 32:TEST_GENERATOR:1:HAND \
                      40:TEST_ARCANE:2:HAND"
            ),
        );
        let marks = |tracker: &Tracker, id, entity_id| {
            tracker
                .card_related_context(
                    id,
                    Some(&CardQueryContext {
                        side: MatchSide::Me,
                        entity_id: Some(entity_id),
                        match_started_at: tracker.match_started_at().unwrap(),
                    }),
                )
                .highlight
                .into_iter()
                .flat_map(|highlight| highlight.targets)
                .filter_map(|target| {
                    target
                        .entity_id
                        .map(|id| (id, target.zone, target.secondary))
                })
                .collect::<Vec<_>>()
        };
        let hand = HighlightTargetZone::Hand;
        let board = HighlightTargetZone::Board;

        assert!(marks(&tracker, supplier, 20).contains(&(30, hand, true)));
        log(&mut tracker, &mut parser, "@20 CARDTYPE=MINION\n@20 z=PLAY");
        let planned = marks(&tracker, supplier, 20);
        assert!(planned.contains(&(30, hand, true)));
        assert_eq!(planned.contains(&(21, hand, true)), supplier == "TIME_852");
        assert!(!planned
            .iter()
            .any(|(id, _, _)| [20, 22, 31, 40].contains(id)));
        assert!(marks(&tracker, "TEST_ARCANE", 30).contains(&(20, board, true)));

        log(&mut tracker, &mut parser, "@21 CARDTYPE=MINION\n@21 z=PLAY");
        let active = marks(&tracker, supplier, 20);
        assert!(active.contains(&(21, board, false)));
        assert!(active.contains(&(30, hand, false)));
        assert!(active.contains(&(32, hand, true)));
        assert!(marks(&tracker, "TEST_ARCANE", 30).contains(&(20, board, false)));
        assert!(marks(&tracker, "TEST_GENERATOR", 32).contains(&(20, board, true)));

        log(&mut tracker, &mut parser, "@21 DORMANT=1");
        assert!(marks(&tracker, supplier, 20).contains(&(30, hand, true)));
        assert!(marks(&tracker, "TEST_ARCANE", 30).contains(&(20, board, true)));
        log(&mut tracker, &mut parser, "@21 DORMANT=0\n@21 SILENCED=1");
        assert!(marks(&tracker, supplier, 20).contains(&(30, hand, false)));
        log(&mut tracker, &mut parser, "@20 SILENCED=1");
        assert!(marks(&tracker, supplier, 20).is_empty());
        assert!(!marks(&tracker, "TEST_ARCANE", 30)
            .iter()
            .any(|(id, _, _)| *id == 20));
    }
}

#[test]
fn disciple_of_the_dove_highlights_friendly_draw_and_health_targets() {
    let mut tracker = custom_tracker(
        vec![
            card("TIME_037", 120547, "Disciple of the Dove", 3, "MINION"),
            card("TIME_890", 120060, "Medivh the Hallowed", 10, "MINION"),
            card("BE_228", 129530, "Servant of Zuramat", 1, "MINION"),
            card("TEST_SPELL", 140066, "Other spell", 1, "SPELL"),
        ],
        &[],
        &[],
    );
    import_deck(&mut tracker, &[(120060, 1), (140066, 2)]);
    let mut parser = begin(
        &mut tracker,
        "20:TIME_037:1:HAND 21:BE_228:1:HAND 22:TIME_890:1:DECK 23:BE_228:2:HAND \
         24:TEST_SPELL:1:HAND 25:TEST_SPELL:1:DECK 26:BE_228:1:PLAY",
    );
    let marks = |tracker: &Tracker| {
        tracker
            .highlight_related("TIME_037", MatchSide::Me, Some(20))
            .into_iter()
            .flat_map(|highlight| highlight.targets)
            .collect::<Vec<_>>()
    };
    let ready = marks(&tracker);
    assert_eq!(ready.len(), 2);
    assert!(ready.iter().all(|target| target.side == MatchSide::Me));
    assert!(ready.iter().any(|target| {
        target.card_id == "TIME_890" && target.zone == HighlightTargetZone::Deck && target.secondary
    }));
    assert!(ready.iter().any(|target| {
        target.entity_id == Some(21)
            && target.zone == HighlightTargetZone::Hand
            && !target.secondary
    }));
    log(&mut tracker, &mut parser, ">PLAY 20 0\n@20 z=PLAY\n.");
    assert!(marks(&tracker).is_empty());
}

#[test]
fn lifeweaver_uses_current_healing_sources_and_their_controller() {
    let mut t = custom_tracker(
        vec![
            card("DAL_355", 51791, "织命者", 3, "MINION"),
            card("CS2_007", 773, "治疗之触", 3, "SPELL"),
            with_mechanic(
                card("CS2_117", 1651, "大地之环先知", 3, "MINION"),
                "BATTLECRY",
            ),
        ],
        &[
            ("CS2_007", &["RESTORE_HEALTH"]),
            ("CS2_117", &["RESTORE_HEALTH"]),
        ],
        &[],
    );
    let mut p = begin(
        &mut t,
        "10:DAL_355:1:PLAY 11:CS2_117:1:PLAY 12:CS2_007:1:HAND 13:CS2_117:2:PLAY",
    );
    log(
        &mut t,
        &mut p,
        "@10 CARDTYPE=MINION\n@11 CARDTYPE=MINION\n@13 CARDTYPE=MINION",
    );
    let matches = |t: &Tracker| {
        t.highlight_related("DAL_355", MatchSide::Me, Some(10))
            .into_iter()
            .flat_map(|h| h.targets)
            .filter_map(|r| r.entity_id)
            .collect::<Vec<_>>()
    };
    // The Farseer's Battlecry has already resolved. Lifesteal can make it relevant again.
    assert_eq!(matches(&t), [12]);
    log(
        &mut t,
        &mut p,
        "@11 LIFESTEAL=1\n@13 LIFESTEAL=1\n@3 HEALING_DOES_DAMAGE=1",
    );
    assert_eq!(matches(&t), [12, 11]);
    log(&mut t, &mut p, "@2 326=1");
    assert!(matches(&t).is_empty());
    log(&mut t, &mut p, "@2 HEALING_DOES_DAMAGE=0\n@11 SILENCED=1");
    assert_eq!(matches(&t), [12]);
    log(&mut t, &mut p, "@11 LIFESTEAL=1");
    assert_eq!(matches(&t), [12, 11]);
    log(&mut t, &mut p, "@10 SILENCED=1");
    assert!(matches(&t).is_empty());
}

#[test]
fn lifeweaver_distinguishes_open_cooling_and_spent_fan_clubs() {
    let mut t = custom_tracker(
        vec![
            card("DAL_355", 51791, "织命者", 3, "MINION"),
            card("ETC_449", 9991, "粉丝俱乐部", 1, "LOCATION"),
        ],
        &[],
        &[],
    );
    let mut p = begin(
        &mut t,
        "10:DAL_355:1:HAND 11:ETC_449:1:PLAY 12:ETC_449:2:PLAY",
    );
    log(&mut t, &mut p, "@11 CARDTYPE=LOCATION\n@12 CARDTYPE=LOCATION\n@11 HEALTH=3\n@11 DAMAGE=0\n@12 LOCATION_ACTION_COOLDOWN=0");
    let clubs = |t: &Tracker| {
        t.highlight_related("DAL_355", MatchSide::Me, Some(10))
            .into_iter()
            .flat_map(|h| h.targets)
            .filter(|r| r.card_id == "ETC_449")
            .map(|r| (r.entity_id, r.secondary))
            .collect::<Vec<_>>()
    };
    log(&mut t, &mut p, "@11 LOCATION_ACTION_COOLDOWN=0");
    assert_eq!(clubs(&t), [(Some(11), false)]);
    log(&mut t, &mut p, "@11 LOCATION_ACTION_COOLDOWN=1");
    assert_eq!(clubs(&t), [(Some(11), true)]);
    log(&mut t, &mut p, "@11 DAMAGE=3");
    assert!(clubs(&t).is_empty());
}

#[test]
fn death_partner_keeps_its_tribe_after_silence_but_the_source_loses_its_trigger() {
    let mut t = custom_tracker(
        vec![
            with_race(card("DMF_707", 9651, "鱼人魔术师", 3, "MINION"), "MURLOC"),
            with_race(card("YOG_520", 9652, "燃魂者瓦利亚", 3, "MINION"), "UNDEAD"),
            card("GIL_819", 9653, "女巫的坩埚", 3, "MINION"),
            with_race(card("GIL_681", 9654, "梦魇融合怪", 3, "MINION"), "ALL"),
        ],
        &[],
        &[],
    );
    let mut p = begin(
        &mut t,
        "10:DMF_707:1:PLAY 11:YOG_520:1:PLAY 12:GIL_819:1:PLAY 13:GIL_681:1:PLAY 14:GIL_681:2:PLAY",
    );
    log(&mut t, &mut p, "@10 CARDTYPE=MINION\n@11 CARDTYPE=MINION\n@12 CARDTYPE=MINION\n@13 CARDTYPE=MINION\n@14 CARDTYPE=MINION\n@13 SILENCED=1");
    let targets = |tracker: &Tracker, id: &str, entity| {
        tracker
            .highlight_related(id, MatchSide::Me, Some(entity))
            .into_iter()
            .flat_map(|h| h.targets)
            .filter(|r| r.zone == HighlightTargetZone::Board)
            .map(|r| (r.entity_id, r.secondary))
            .collect::<Vec<_>>()
    };
    for (id, entity) in [("DMF_707", 10), ("YOG_520", 11), ("GIL_819", 12)] {
        let active = targets(&t, id, entity);
        assert!(active.contains(&(Some(13), false)), "{id}");
        assert!(active
            .iter()
            .all(|(e, _)| *e != Some(entity) && *e != Some(14)));
        log(&mut t, &mut p, &format!("@{entity} SILENCED=1"));
        assert!(targets(&t, id, entity).is_empty(), "{id}");
    }
}

#[test]
fn reverse_hand_only_marks_a_friendly_active_board_supplier() {
    let mut t = custom_tracker(
        vec![
            card("JAIL_718", 9500, "黑市拍卖师", 4, "MINION"),
            card("VAC_954", 9501, "顶流主唱", 3, "MINION"),
        ],
        &[],
        &[],
    );
    let mut parser = begin(
        &mut t,
        "16:S_1:1:HAND 17:JAIL_718:1:PLAY 18:JAIL_718:2:PLAY 19:VAC_954:1:PLAY",
    );
    log(
        &mut t,
        &mut parser,
        "@17 CARDTYPE=MINION\n@18 CARDTYPE=MINION\n@19 CARDTYPE=MINION",
    );
    let board = |t: &Tracker| {
        let ctx = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(16),
            match_started_at: t.match_started_at().unwrap(),
        };
        t.card_related_context("S_1", Some(&ctx))
            .highlight
            .into_iter()
            .flat_map(|vm| vm.targets)
            .filter(|r| r.zone == HighlightTargetZone::Board)
            .filter_map(|r| r.entity_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(board(&t), vec![17]);
    log(&mut t, &mut parser, "@17 DORMANT=1");
    assert!(board(&t).is_empty());
    log(&mut t, &mut parser, "@17 DORMANT=0");
    assert_eq!(board(&t), vec![17]);
    log(&mut t, &mut parser, "@17 SILENCED=1");
    assert!(board(&t).is_empty());
}

fn class_card(id: &str, class: &str) -> CardData {
    CardData {
        card_class: Some(class.into()),
        ..card(id, 8001, id, 2, "MINION")
    }
}

#[test]
fn deck_replacement_spells_require_a_successful_cast_and_an_affected_deck() {
    let mut dual = class_card("DUAL_LOCK", "PRIEST");
    dual.classes = Some(vec!["PRIEST".into(), "WARLOCK".into()]);
    for (spell, affected, exempt) in [("VAC_941", "M_1", "DUAL_LOCK"), ("DMF_108", "S_1", "M_1")] {
        for owner in [1, 2] {
            for (in_deck, counter, expect_taint) in [
                (affected, false, true),
                (affected, true, false),
                (exempt, false, false),
            ] {
                let mut t = custom_tracker(
                    vec![card(spell, 950, spell, 2, "SPELL"), dual.clone()],
                    &[],
                    &[],
                );
                let mut p = begin(&mut t, &format!("40:{spell}:{owner}:HAND 41::{owner}:DECK"));
                log(&mut t, &mut p, &format!("~41 {in_deck}"));
                log(&mut t, &mut p, ">PLAY 40 0\n@40 z=PLAY");
                assert!(!t.cs.deck_model_tainted.mine && !t.cs.deck_model_tainted.opp);
                if counter {
                    log(&mut t, &mut p, "@40 COUNTER=1");
                }
                log(&mut t, &mut p, ".\n@1 STEP=MAIN_ACTION");
                assert_eq!(
                    (t.cs.deck_model_tainted.mine, t.cs.deck_model_tainted.opp),
                    (owner == 1 && expect_taint, owner == 2 && expect_taint),
                    "{spell} owner={owner} remaining={in_deck} counter={counter}"
                );
            }
        }
    }
}

#[test]
fn announced_replacements_publish_new_faces_and_their_observed_costs() {
    let mut t = custom_tracker(
        vec![
            card("VAC_941", 950, "弃明投暗", 2, "SPELL"),
            class_card("LOCK", "WARLOCK"),
        ],
        &[],
        &[],
    );
    let mut p = begin(
        &mut t,
        "30:VAC_941:1:HAND 31:M_1:1:HAND 32::1:DECK 33:M_1:2:HAND 34:LOCK:1:HAND",
    );
    log(
        &mut t,
        &mut p,
        "~32 M_1\n@31 COST=3\n@32 COST=3\n>PLAY 30 0\n@30 z=PLAY",
    );
    log(&mut t, &mut p, "!31 LOCK\n:COST=1\n!32 LOCK\n:COST=0\n.");
    let deck = t.deck_vm().expect("有公开手牌及牌库实体");
    let hand = deck.hand.unwrap();
    let changed = hand.iter().find(|row| row.entity_id == 31).unwrap();
    assert_eq!(
        (changed.card_id.as_str(), changed.cost, changed.base_cost),
        ("LOCK", Some(1), Some(2))
    );
    assert_eq!(
        hand.iter().find(|row| row.entity_id == 34).unwrap().cost,
        Some(2)
    );
    assert_eq!(t.cs.opp_hand[&33].card_id.as_deref(), Some("M_1"));
    let in_deck = &t.cs.history.deck_known.mine[&32];
    assert_eq!(
        (in_deck.card_id.as_str(), in_deck.observed_cost),
        ("LOCK", Some(0))
    );
}

#[test]
fn a_hero_power_can_change_face_in_place_and_then_yield_to_another_entity() {
    let powers = ["WW_0700p", "WW_0700p2", "WW_0700p4"];
    let mut t = custom_tracker(
        powers
            .iter()
            .enumerate()
            .map(|(i, id)| card(id, 8200 + i as i64, id, 2, "HERO_POWER"))
            .collect(),
        &[],
        &[],
    );
    let mut p = begin(&mut t, "199:WW_0700p:2:PLAY 201:WW_0700p4:2:SETASIDE");
    let accepted = |t: &Tracker, entity, face| {
        let ctx = CardQueryContext {
            side: MatchSide::Opp,
            entity_id: Some(entity),
            match_started_at: t.match_started_at().unwrap(),
        };
        t.card_related_context(face, Some(&ctx)).query_side == Some(MatchSide::Opp)
    };
    log(&mut t, &mut p, "!199 WW_0700p2");
    assert!(accepted(&t, 199, powers[1]));
    assert!(!accepted(&t, 199, powers[0]));
    log(&mut t, &mut p, "@201 z=PLAY\n@199 z=GRAVEYARD");
    assert_eq!(t.cs.hero_power_entity.get(&2), Some(&201));
    assert!(!accepted(&t, 199, powers[1]));
    assert!(accepted(&t, 201, powers[2]));
}

#[test]
fn fixed_class_filters_and_branch_regions_are_enforced() {
    for source in ["JAIL_329", "REV_961", "RLK_927"] {
        let mut multi = class_card("DUAL", "NEUTRAL");
        multi.classes = Some(vec!["MAGE".into(), "PALADIN".into()]);
        let mut t = custom_tracker(
            vec![
                class_card("PAL", "PALADIN"),
                class_card("NEUTRAL", "NEUTRAL"),
                multi,
            ],
            &[],
            &[],
        );
        begin(&mut t, "10:PAL:1:HAND 11:NEUTRAL:1:HAND 12:DUAL:1:HAND");
        assert_eq!(synergy(&t, source), ["DUAL", "PAL"], "{source}");
    }
    let mut t = custom_tracker(
        vec![
            class_card("PAL_BOARD", "PALADIN"),
            class_card("ATTACK_BOARD", "NEUTRAL"),
            class_card("ATTACK_HAND", "NEUTRAL"),
        ],
        &[
            ("ATTACK_BOARD", &["GIVES_HERO_ATTACK"]),
            ("ATTACK_HAND", &["GIVES_HERO_ATTACK"]),
        ],
        &[],
    );
    begin(
        &mut t,
        "10:PAL_BOARD:1:PLAY 11:ATTACK_BOARD:1:PLAY 12:ATTACK_HAND:1:HAND",
    );
    assert_eq!(synergy(&t, "JAIL_329"), ["ATTACK_HAND", "PAL_BOARD"]);
}

#[test]
fn conjunction_requires_both_facts_and_unknown_is_not_absence() {
    let make = |unknown| {
        custom_tracker(
            vec![
                with_mechanic(card("BOTH", 8101, "Both", 1, "MINION"), "DISCOVER"),
                with_mechanic(
                    card("ONLY_DISCOVER", 8102, "Discover", 2, "MINION"),
                    "DISCOVER",
                ),
                card("ONLY_REFERENCE", 8103, "Reference", 3, "MINION"),
                with_mechanic(card("UNRESOLVED", 8104, "Unknown", 4, "MINION"), "DISCOVER"),
            ],
            &[
                ("BOTH", &["REF_DARK_GIFT"]),
                ("ONLY_REFERENCE", &["REF_DARK_GIFT"]),
            ],
            unknown,
        )
    };
    let mut t = make(&[]);
    begin(
        &mut t,
        "10:BOTH:1:HAND 11:ONLY_DISCOVER:1:HAND 12:ONLY_REFERENCE:1:HAND",
    );
    assert_eq!(synergy(&t, "EDR_654"), ["BOTH"]);
    let mut t = make(&["UNRESOLVED"]);
    begin(&mut t, "10:BOTH:1:HAND 11:UNRESOLVED:1:HAND");
    assert_eq!(synergy(&t, "EDR_654"), ["BOTH"]);
    let mut t = custom_tracker(
        vec![
            with_mechanic(card("BOTH", 8101, "Both", 1, "MINION"), "DISCOVER"),
            card(
                "UNKNOWN_NO_DISCOVER",
                8105,
                "Unknown but excluded",
                4,
                "MINION",
            ),
        ],
        &[("BOTH", &["REF_DARK_GIFT"])],
        &["UNKNOWN_NO_DISCOVER"],
    );
    begin(&mut t, "10:BOTH:1:HAND 11:UNKNOWN_NO_DISCOVER:1:HAND");
    assert_eq!(
        synergy(&t, "EDR_654"),
        ["BOTH"],
        "a known false conjunct wins over an unknown tag"
    );
}

#[test]
fn a_known_union_branch_wins_over_unknown_derived_tags() {
    let mut t = custom_tracker(
        vec![with_mechanic(
            card("CHOICE", 8201, "Choice", 1, "SPELL"),
            "CHOOSE_ONE",
        )],
        &[],
        &["CHOICE"],
    );
    begin(&mut t, "10:CHOICE:1:HAND");
    assert_eq!(synergy(&t, "DAL_732"), ["CHOICE"]);
}

#[test]
fn holding_a_dragon_distinguishes_the_source_other_copies_and_future_draws() {
    let mut t = custom_tracker(
        vec![
            with_race(card("LOOT_410", 8911, "破晓之龙", 4, "MINION"), "DRAGON"),
            with_race(
                card("DRAGON_IN_DECK", 8912, "牌库龙", 5, "MINION"),
                "DRAGON",
            ),
            card("SCH_233", 8913, "龙族研习", 1, "SPELL"),
        ],
        &[],
        &[],
    );
    import_deck(&mut t, &[(8912, 1)]);
    begin(
        &mut t,
        "10:LOOT_410:1:HAND 11:LOOT_410:1:HAND 12:SCH_233:1:HAND",
    );
    let context = CardQueryContext {
        side: MatchSide::Me,
        entity_id: Some(10),
        match_started_at: t.match_started_at().unwrap(),
    };
    let targets = t
        .card_related_context("LOOT_410", Some(&context))
        .highlight
        .unwrap()
        .targets;
    let dragons: Vec<_> = targets.iter().filter(|r| r.card_id == "LOOT_410").collect();
    assert_eq!(dragons.len(), 1);
    assert_eq!(dragons[0].entity_id, Some(11));
    assert!(!dragons[0].secondary);
    assert!(targets
        .iter()
        .any(|r| r.card_id == "SCH_233" && r.entity_id == Some(12)));
    assert!(targets.iter().any(|r| r.card_id == "DRAGON_IN_DECK"
        && r.zone == HighlightTargetZone::Deck
        && r.secondary));
}

#[test]
fn holding_a_dragon_on_board_applies_only_to_an_active_deathrattle() {
    for source in [
        "AT_123",
        "CORE_AT_123",
        "DRG_304",
        "LOOT_410",
        "CORE_KAR_062",
        "END_033",
    ] {
        let deathrattle = matches!(source, "AT_123" | "CORE_AT_123" | "DRG_304");
        let mut tracker = custom_tracker(
            vec![
                card(source, 8920, source, 4, "MINION"),
                with_race(card("PARTNER", 8921, "Dragon", 2, "MINION"), "DRAGON"),
            ],
            &[],
            &[],
        );
        let mut parser = begin(
            &mut tracker,
            &format!("10:{source}:1:HAND 11:PARTNER:1:HAND"),
        );
        log(&mut tracker, &mut parser, "@10 CARDTYPE=MINION");
        let links = |t: &Tracker, id, entity, partner| {
            let q = CardQueryContext {
                side: MatchSide::Me,
                entity_id: Some(entity),
                match_started_at: t.match_started_at().unwrap(),
            };
            t.card_related_context(id, Some(&q))
                .highlight
                .into_iter()
                .flat_map(|h| h.targets)
                .any(|target| target.entity_id == Some(partner) && !target.secondary)
        };
        assert!(links(&tracker, source, 10, 11), "{source} in hand");
        assert!(links(&tracker, "PARTNER", 11, 10));
        log(&mut tracker, &mut parser, ">PLAY 10 0\n@10 z=PLAY\n.");
        assert_eq!(
            links(&tracker, source, 10, 11),
            deathrattle,
            "{source} on board"
        );
        assert_eq!(links(&tracker, "PARTNER", 11, 10), deathrattle);
        log(&mut tracker, &mut parser, "@10 DORMANT=1");
        assert!(!links(&tracker, source, 10, 11));
        assert!(!links(&tracker, "PARTNER", 11, 10));
        log(&mut tracker, &mut parser, "@10 DORMANT=0\n@10 SILENCED=1");
        assert!(!links(&tracker, source, 10, 11));
        assert!(!links(&tracker, "PARTNER", 11, 10));
    }
}

#[test]
fn current_hand_cost_and_deck_draw_filters_use_their_own_zones() {
    let mut t = custom_tracker(
        vec![
            with_race(card("FOUR_MURLOC", 8301, "Four", 4, "MINION"), "MURLOC"),
            with_race(card("THREE_MURLOC", 8302, "Three", 3, "MINION"), "MURLOC"),
            with_mechanic(card("HAND_DR", 8303, "Hand", 5, "MINION"), "DEATHRATTLE"),
            with_mechanic(card("DECK_DR", 8304, "Deck", 3, "MINION"), "DEATHRATTLE"),
            card("HERO_08", 637, "吉安娜", 0, "HERO"),
        ],
        &[],
        &[],
    );
    import_deck(&mut t, &[(8304, 1)]);
    let mut p = begin(
        &mut t,
        "10:FOUR_MURLOC:1:HAND 11:THREE_MURLOC:1:HAND 12:HAND_DR:1:HAND",
    );
    log(
        &mut t,
        &mut p,
        "@10 ZONE_POSITION=1\n@11 ZONE_POSITION=2\n@12 ZONE_POSITION=3\n@10 COST=3\n@11 COST=4\n@12 COST=3",
    );
    assert_eq!(synergy(&t, "CATA_180"), ["FOUR_MURLOC"]);

    let razorboar = query(&t, "BAR_325", MatchSide::Me).expect("亡语召唤");
    assert!(razorboar.targets.iter().any(|target| {
        target.card_id == "HAND_DR"
            && target.zone == HighlightTargetZone::Hand
            && target.hand_position == Some(3)
            && !target.secondary
    }));
    assert!(razorboar.targets.iter().any(|target| {
        target.card_id == "DECK_DR" && target.zone == HighlightTargetZone::Deck && target.secondary
    }));

    let raptor = query(&t, "TLC_432", MatchSide::Me).expect("从牌库抽亡语随从");
    assert_eq!(raptor.targets.len(), 1);
    assert_eq!(raptor.targets[0].card_id, "DECK_DR");
    assert_eq!(raptor.targets[0].zone, HighlightTargetZone::Deck);
}

#[test]
fn other_region_covers_known_local_board_without_guessing_other_zones() {
    let mut legendary = card("BOARD_LEGEND", 8403, "Legend", 2, "MINION");
    legendary.rarity = Some("LEGENDARY".into());
    let mut t = custom_tracker(
        vec![
            with_mechanic(card("HAND_TRADE", 8401, "Hand", 1, "MINION"), "TRADEABLE"),
            with_mechanic(card("BOARD_TRADE", 8402, "Board", 1, "MINION"), "TRADEABLE"),
            legendary,
            with_mechanic(
                card("BOARD_EXCAVATE", 8404, "Excavate", 3, "MINION"),
                "EXCAVATE",
            ),
            with_mechanic(
                card("SETASIDE_TRADE", 8405, "Set aside", 1, "MINION"),
                "TRADEABLE",
            ),
            with_mechanic(
                card("OPP_TRADE", 8406, "Opponent", 1, "MINION"),
                "TRADEABLE",
            ),
        ],
        &[],
        &[],
    );
    begin(&mut t, "10:HAND_TRADE:1:HAND 11:BOARD_TRADE:1:PLAY 12:BOARD_LEGEND:1:PLAY 13:BOARD_EXCAVATE:1:PLAY 14:SETASIDE_TRADE:1:SETASIDE 15:OPP_TRADE:2:PLAY 16::1:PLAY");
    assert_eq!(
        synergy(&t, "WW_003"),
        [
            "BOARD_TRADE",
            "HAND_TRADE",
            "BOARD_LEGEND",
            "BOARD_EXCAVATE"
        ]
    );
    assert!(repo_rules()
        .highlights()
        .highlight_of("WW_003")
        .unwrap()
        .zones
        .contains(&hm_core::rules::highlights::HighlightZone::Other));
}

#[test]
fn stale_or_wrong_entity_context_never_exposes_highlights() {
    let mut t = tracker(&[]);
    begin(&mut t, "10:D_2:1:HAND");
    let mut ctx = CardQueryContext {
        side: MatchSide::Me,
        entity_id: None,
        match_started_at: t.match_started_at().unwrap() - 1,
    };
    assert!(no_scoped_marks(
        t.card_related_context("CATA_111", Some(&ctx)).highlight
    ));
    ctx.match_started_at += 1;
    ctx.entity_id = Some(10);
    assert!(no_scoped_marks(
        t.card_related_context("CATA_111", Some(&ctx)).highlight
    ));
    assert!(no_scoped_marks(
        t.card_related_context("CATA_111", None).highlight
    ));
}

#[test]
fn static_highlight_keeps_an_existing_generation_pool() {
    let mut holy = card("HOLY_HAND", 8501, "Holy", 1, "SPELL");
    holy.spell_school = Some("HOLY".into());
    let mut all = cards();
    all.extend([
        holy,
        card("TLC_817t", 8502, "Source", 3, "MINION"),
        card("TLC_817t3", 8503, "Generated", 3, "MINION"),
    ]);
    let db = MapCardsDb {
        gen_pool: true,
        alias_lookup: true,
        class_lookup: true,
        highlight_tags: all.iter().map(|c| (c.id.clone(), Vec::new())).collect(),
        ..MapCardsDb::from_cards(all)
    };
    let mut t = Tracker::new(Box::new(db))
        .with_rules(Box::new(repo_rules()))
        .with_now(Box::new(|| 36_000_000));
    begin(&mut t, "10:HOLY_HAND:1:HAND");
    let query = CardQueryContext {
        side: MatchSide::Me,
        entity_id: None,
        match_started_at: t.match_started_at().unwrap(),
    };
    let detail = t.card_related_context("TLC_817t", Some(&query));
    let pool = detail.dynamic.expect("existing generated pool");
    assert_eq!(pool.kind, DynamicRelatedKind::Genpool);
    assert_eq!(
        pool.cards
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["TLC_817t3"]
    );
    let highlight = detail.highlight.expect("independent highlight");
    assert_eq!(
        highlight
            .cards
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["HOLY_HAND"]
    );
}

#[test]
fn coin_highlight_accepts_only_known_coin_facts_in_hand() {
    let mut t = custom_tracker(
        vec![
            card("GAME_005", 8601, "Coin", 0, "SPELL"),
            card("FAKE_COIN", 8602, "Coin name is not evidence", 0, "SPELL"),
            card("LOOT_144", 8604, "Hoarding Dragon", 4, "MINION"),
        ],
        &[("GAME_005", &["IS_COIN"])],
        &[],
    );
    begin(
        &mut t,
        "10:GAME_005:1:HAND 11:FAKE_COIN:1:HAND 12:LOOT_144:1:HAND",
    );
    assert_eq!(synergy(&t, "JAIL_503"), ["GAME_005"]);
    let held_coin = CardQueryContext {
        side: MatchSide::Me,
        entity_id: Some(10),
        match_started_at: t.match_started_at().unwrap(),
    };
    let highlight = t
        .card_related_context("GAME_005", Some(&held_coin))
        .highlight
        .unwrap();
    assert!(highlight.scoped_only && highlight.targets.is_empty());
    let mut t = custom_tracker(
        vec![card("UNKNOWN_COIN", 8603, "Coin", 0, "SPELL")],
        &[],
        &["UNKNOWN_COIN"],
    );
    begin(&mut t, "10:UNKNOWN_COIN:1:HAND");
    assert!(no_scoped_marks(query(&t, "JAIL_503", MatchSide::Me)));
}

#[test]
fn unknown_derived_facts_do_not_erase_other_proven_candidates() {
    let mut t = custom_tracker(
        vec![
            card("KNOWN_WEAPON", 8701, "Weapon", 2, "WEAPON"),
            card("UNKNOWN_MINION", 8702, "Unreviewed", 2, "MINION"),
        ],
        &[],
        &["KNOWN_WEAPON", "UNKNOWN_MINION"],
    );
    begin(&mut t, "10:KNOWN_WEAPON:1:HAND 11:UNKNOWN_MINION:1:HAND");
    assert_eq!(synergy(&t, "BE_169"), ["KNOWN_WEAPON"]);
    assert!(query(&t, "CATA_472", MatchSide::Me).is_none());
}

#[test]
fn same_card_retains_only_its_successful_branch_regions() {
    let mut t = custom_tracker(
        vec![
            class_card("ATTACK", "NEUTRAL"),
            class_card("PAL", "PALADIN"),
        ],
        &[("ATTACK", &["GIVES_HERO_ATTACK"])],
        &[],
    );
    begin(
        &mut t,
        "10:ATTACK:1:HAND 11:ATTACK:1:PLAY 12:PAL:1:HAND 13:PAL:1:PLAY",
    );
    let vm = query(&t, "JAIL_329", MatchSide::Me).unwrap();
    let actual: Vec<_> = vm
        .targets
        .iter()
        .map(|v| (v.card_id.as_str(), v.zone))
        .collect();
    assert!(actual.contains(&("ATTACK", HighlightTargetZone::Hand)));
    assert!(!actual.contains(&("ATTACK", HighlightTargetZone::Board)));
    assert!(actual.contains(&("PAL", HighlightTargetZone::Hand)));
    assert!(actual.contains(&("PAL", HighlightTargetZone::Board)));
    assert_eq!(actual.len(), 3);
    assert_eq!(vm.cards.iter().filter(|c| c.card_id == "PAL").count(), 1);
}

#[test]
fn same_card_can_match_hand_and_deck_without_a_board_qualification() {
    let mut t = tracker(&[]);
    begin(&mut t, "10:D_2:1:HAND 11:D_2:1:PLAY 12:D_2:2:HAND");
    import_deck(&mut t, &[(102, 2)]);
    let vm = query(&t, "CATA_111", MatchSide::Me).unwrap();
    assert_eq!(vm.cards.iter().filter(|c| c.card_id == "D_2").count(), 1);
    let zones: Vec<_> = vm
        .targets
        .iter()
        .filter(|t| t.card_id == "D_2")
        .map(|t| t.zone)
        .collect();
    assert_eq!(
        zones,
        [HighlightTargetZone::Hand, HighlightTargetZone::Deck]
    );
    assert!(no_scoped_marks(query(&t, "CATA_111", MatchSide::Opp)));
}

#[test]
fn derived_fact_targets_do_not_spread_to_a_version_alias() {
    let mut t = custom_tracker(
        vec![
            card("EX1_259", 8801, "Lightning", 3, "SPELL"),
            card("VAN_EX1_259", 8802, "Classic lightning", 3, "SPELL"),
        ],
        &[("EX1_259", &["DEAL_DAMAGE"])],
        &["VAN_EX1_259"],
    );
    begin(&mut t, "10:EX1_259:1:HAND 11:VAN_EX1_259:1:HAND");
    let vm = query(&t, "CATA_487", MatchSide::Me).unwrap();
    assert_eq!(
        vm.cards
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["EX1_259"]
    );
    assert_eq!(vm.targets.len(), 1);
    assert_eq!(vm.targets[0].card_id, "EX1_259");
    assert_eq!(vm.targets[0].zone, HighlightTargetZone::Hand);
}

#[test]
fn other_matches_emit_only_the_confirmed_board_subset() {
    let mut t = custom_tracker(
        vec![with_rarity(
            card("LEGEND", 8901, "Legend", 3, "MINION"),
            "LEGENDARY",
        )],
        &[],
        &[],
    );
    begin(
        &mut t,
        "10:LEGEND:1:PLAY 11:LEGEND:1:SETASIDE 12:LEGEND:2:PLAY",
    );
    let vm = query(&t, "WW_003", MatchSide::Me).unwrap();
    assert_eq!(vm.targets.len(), 1);
    assert_eq!(vm.targets[0].card_id, "LEGEND");
    assert_eq!(vm.targets[0].zone, HighlightTargetZone::Board);
}

#[test]
fn catchup_and_removed_hand_identity_drop_the_highlight() {
    let mut t = tracker(&[]);
    let mut p = begin(&mut t, "10:D_2:1:HAND");
    let ctx = CardQueryContext {
        side: MatchSide::Me,
        entity_id: None,
        match_started_at: t.match_started_at().unwrap(),
    };
    assert!(t
        .card_related_context("CATA_111", Some(&ctx))
        .highlight
        .is_some_and(|h| h.targets.iter().any(|target| target.card_id == "D_2")));
    let events = lines(&mut p, "@1 STEP=MAIN_ACTION");
    t.feed_power_events(&events, true, false);
    assert!(no_scoped_marks(
        t.card_related_context("CATA_111", Some(&ctx)).highlight
    ));
    t.finish_power_catchup();
    assert!(t
        .card_related_context("CATA_111", Some(&ctx))
        .highlight
        .is_some_and(|h| h.targets.iter().any(|target| target.card_id == "D_2")));
    log(&mut t, &mut p, "@10 ZONE=GRAVEYARD");
    assert!(no_scoped_marks(
        t.card_related_context("CATA_111", Some(&ctx)).highlight
    ));
}

#[test]
fn firestone_20_0_12_distinguishes_zones_types_and_tagged_suppliers() {
    let mut t = custom_tracker(
        vec![
            card("LOOT_044", 9901, "铁刃护手", 2, "WEAPON"),
            card("CORE_LOOT_044", 9902, "铁刃护手", 2, "WEAPON"),
            card("TTN_811", 9903, "奥丁", 9, "MINION"),
            card("BE_554", 9904, "轰炸", 4, "SPELL"),
            card("WW_809", 9905, "骷髅牛", 3, "MINION"),
            card("BE_154", 9906, "审判", 1, "SPELL"),
            card("BE_208", 9907, "型如泰坦", 3, "SPELL"),
            card("END_022", 9908, "时光扭曲先知", 3, "MINION"),
            card("CORE_EDR_003", 9909, "法瑞克", 3, "MINION"),
            card("YOG_514", 9910, "混乱触须", 1, "MINION"),
            card("YOG_515", 9911, "触须来源", 2, "MINION"),
            card("GAIN", 9912, "获得残骸", 1, "SPELL"),
            card("SPEND", 9913, "消耗残骸", 2, "SPELL"),
            card("SPEND_HAND", 9914, "手牌消耗残骸", 2, "SPELL"),
            card("BE_730", 9915, "发条群猪", 2, "SPELL"),
            with_race(card("ROBOT", 9916, "场上机械", 1, "MINION"), "MECHANICAL"),
            with_race(card("BEAST", 9917, "野兽", 1, "MINION"), "BEAST"),
            card("ARMOR", 9918, "获得护甲", 2, "MINION"),
            card("DAMAGE", 9919, "伤害法术", 1, "SPELL"),
            card("BUFF", 9920, "加攻", 2, "SPELL"),
            card("ENEMY", 9921, "敌方护甲", 2, "MINION"),
        ],
        &[
            ("GAIN", &["GENERATE_CORPSE"]),
            ("SPEND", &["SPEND_CORPSE"]),
            ("SPEND_HAND", &["SPEND_CORPSE"]),
            ("BE_730", &["SUMMONS_MECH"]),
            ("ARMOR", &["GIVES_ARMOR", "DEAL_DAMAGE"]),
            ("ENEMY", &["GIVES_ARMOR"]),
            ("DAMAGE", &["DEAL_DAMAGE"]),
            ("BUFF", &["GIVES_MINION_ATTACK"]),
        ],
        &[],
    );
    import_deck(&mut t, &[(9913, 1), (9917, 1)]);
    begin(
        &mut t,
        "20:GAIN:1:HAND 21:SPEND:1:DECK 22:SPEND_HAND:1:HAND 23:BE_730:1:HAND \
        24:ROBOT:1:PLAY 25:BEAST:1:DECK 26:ARMOR:1:HAND 27:DAMAGE:1:HAND 28:BUFF:1:HAND \
        29:ENEMY:2:PLAY 30:YOG_515:1:HAND",
    );
    let check = |id: &str, want: &[&str]| {
        let vm = query(&t, id, MatchSide::Me).expect(id);
        let mut got: Vec<_> = vm
            .targets
            .iter()
            .map(|target| target.card_id.as_str())
            .collect();
        got.sort_unstable();
        got.dedup();
        assert_eq!(got, want, "{id}");
    };
    for id in ["LOOT_044", "CORE_LOOT_044", "TTN_811"] {
        check(id, &["ARMOR"]);
    }
    check("BE_554", &["BE_730", "ROBOT"]);
    check("CORE_EDR_003", &["GAIN", "SPEND"]);
    check("BE_154", &["BEAST"]);
    check("BE_208", &["BEAST"]);
    check("WW_809", &["BUFF"]);
    check("END_022", &["DAMAGE"]);
    check("YOG_514", &["YOG_515"]);
}

#[test]
fn firestone_19_5_14_highlights_and_blank_card_id_guard() {
    let mut undead = card("UNDEAD_M", 9801, "亡灵随从", 2, "MINION");
    undead.races = Some(vec!["UNDEAD".into()]);
    let mut t = custom_tracker(
        vec![
            card("LOOT_130", 43483, "奥术统御者", 5, "MINION"),
            card("BE_259", 129851, "伊西塞特", 6, "MINION"),
            card("DAL_575", 52502, "卡德加", 2, "MINION"),
            card("CORE_DAL_575", 126975, "卡德加(核心)", 2, "MINION"),
            card("BE_270", 129889, "冰带法师", 4, "MINION"),
            card("CORE_WON_351", 102001, "蹩脚海盗", 1, "MINION"),
            card("END_026", 120026, "虚无碎片", 3, "MINION"),
            card("YOG_512", 101512, "病态污垢行者", 4, "MINION"),
            card("TTN_477", 9802, "熔岩符文", 3, "SPELL"),
            card("TTN_477t1", 9803, "熔岩符文(锻造)", 3, "SPELL"),
            card("SPELL_5", 9804, "五费法术", 5, "SPELL"),
            card("SPELL_3", 9805, "三费法术", 3, "SPELL"),
            card("TARGET_SPELL", 9806, "指向随从法术", 2, "SPELL"),
            card("SUMMON_SPELL", 9807, "召唤亡灵法术", 4, "SPELL"),
            card("SUMMON_MINION", 9808, "召唤随从的随从", 3, "MINION"),
            card("PLAIN_MINION", 9809, "普通随从", 2, "MINION"),
            card("PLAIN_WEAPON", 9810, "武器", 2, "WEAPON"),
            card("YOG_515", 9811, "混乱之眼", 3, "MINION"),
            card("YOG_523", 9812, "寄生看守", 5, "MINION"),
            card("YOG_517", 9813, "触须看管者", 1, "MINION"),
            card("YOG_526", 9814, "触须缠握", 2, "SPELL"),
            card("TLC_452t33", 9815, "泰坦图师奥斯克衍生物", 3, "MINION"),
            card("YOG_516", 9816, "释放的尤格-萨隆", 9, "MINION"),
            card("YOG_516t3", 9817, "触须狂潮", 0, "SPELL"),
            undead,
        ],
        &[
            ("TARGET_SPELL", &["SYNERGY_TARGETS_MINION"]),
            ("SUMMON_SPELL", &["SUMMONS_MINIONS", "SUMMONS_UNDEAD"]),
            ("SUMMON_MINION", &["SUMMONS_MINIONS"]),
        ],
        &[],
    );
    import_deck(
        &mut t,
        &[
            (9804, 1),
            (9805, 1),
            (9807, 1),
            (9809, 1),
            (9810, 1),
            (9811, 1),
            (9813, 1),
        ],
    );
    let mut p = begin(
        &mut t,
        "20:SPELL_5:1:DECK 21:SPELL_3:1:DECK 22:PLAIN_MINION:1:DECK 23:PLAIN_WEAPON:1:DECK \
         24::1:DECK 25:TTN_477:1:HAND 26:TTN_477t1:1:HAND 27:TARGET_SPELL:1:HAND \
         28:PLAIN_MINION:1:HAND 29:UNDEAD_M:1:HAND 30:SUMMON_SPELL:1:DECK 31:SUMMON_MINION:1:HAND \
         32:YOG_515:1:HAND 33:YOG_523:1:HAND 34:YOG_517:1:DECK 35:YOG_526:1:HAND \
         36:TLC_452t33:1:HAND 37:YOG_516:1:HAND 38:YOG_516t3:1:HAND 39:YOG_515:1:HAND",
    );
    // Add an unknown/blank cardId entity in opponent hand and deck to verify zero false highlights.
    log(&mut t, &mut p, "+40\n:p=1\n:z=HAND\n+41\n:p=2\n:z=DECK");

    // 1. LOOT_130: deck + SPELL + baseCost >= 5
    let loot130 = query(&t, "LOOT_130", MatchSide::Me).expect("LOOT_130");
    assert!(loot130.targets.iter().any(|r| r.card_id == "SPELL_5"));
    assert!(!loot130.targets.iter().any(|r| r.card_id == "SPELL_3"));
    assert!(!loot130.targets.iter().any(|r| r.card_id == "TARGET_SPELL"));

    // 2. BE_259: deck + SPELL
    let be259 = t
        .highlight_related("BE_259", MatchSide::Me, None)
        .expect("BE_259");
    assert!(be259.targets.iter().any(|r| r.card_id == "SPELL_5"));
    assert!(be259.targets.iter().any(|r| r.card_id == "SPELL_3"));
    assert!(!be259.targets.iter().any(|r| r.card_id == "PLAIN_MINION"));

    // 3. DAL_575 / CORE_DAL_575: hand/deck + SUMMONS_MINIONS
    for khadgar in ["DAL_575", "CORE_DAL_575"] {
        let kh = query(&t, khadgar, MatchSide::Me).expect(khadgar);
        assert!(kh.targets.iter().any(|r| r.card_id == "SUMMON_SPELL"));
        assert!(kh.targets.iter().any(|r| r.card_id == "SUMMON_MINION"));
        assert!(!kh.targets.iter().any(|r| r.card_id == "SPELL_5"));
    }

    // 4. BE_270: deck + type != MINION, NEVER highlights blank/unknown cardId
    let be270 = t
        .highlight_related("BE_270", MatchSide::Me, None)
        .expect("BE_270");
    assert!(be270.targets.iter().any(|r| r.card_id == "SPELL_5"));
    assert!(be270.targets.iter().any(|r| r.card_id == "PLAIN_WEAPON"));
    assert!(!be270.targets.iter().any(|r| r.card_id == "PLAIN_MINION"));
    assert!(
        be270
            .targets
            .iter()
            .all(|r| !r.card_id.is_empty() && !matches!(r.entity_id, Some(24 | 40 | 41))),
        "blank/unknown entity must never be highlighted: {:?}",
        be270.targets
    );

    // 5. CORE_WON_351 shares WON_351
    let core_won = query(&t, "CORE_WON_351", MatchSide::Me).expect("CORE_WON_351");
    assert!(core_won.targets.iter().any(|r| r.card_id == "PLAIN_WEAPON"));

    // 6. END_026: dual-channel (ch1 primary minion-target spell + TTN_477/TTN_477t1, ch2 secondary MINION)
    let end026 = query(&t, "END_026", MatchSide::Me).expect("END_026");
    for id in ["TARGET_SPELL", "TTN_477", "TTN_477t1"] {
        assert!(
            end026
                .targets
                .iter()
                .any(|r| r.card_id == id && !r.secondary && r.channel == Some(1)),
            "END_026 primary ch1 should include {id}: {:?}",
            end026.targets
        );
    }
    assert!(end026
        .targets
        .iter()
        .any(|r| r.card_id == "PLAIN_MINION" && r.secondary && r.channel == Some(2)));
    assert!(!end026.targets.iter().any(|r| r.card_id == "SPELL_5"));

    // 7. YOG_512: hand/deck + (UNDEAD OR (SPELL + SUMMONS_UNDEAD))
    let yog512 = query(&t, "YOG_512", MatchSide::Me).expect("YOG_512");
    assert!(yog512.targets.iter().any(|r| r.card_id == "UNDEAD_M"));
    assert!(yog512.targets.iter().any(|r| r.card_id == "SUMMON_SPELL"));
    assert!(!yog512.targets.iter().any(|r| r.card_id == "SUMMON_MINION"));

    // 8. Chaotic Tendril generators: mutual highlight in hand/deck excluding self
    let tendrils = [
        "YOG_515",
        "YOG_523",
        "YOG_517",
        "YOG_526",
        "TLC_452t33",
        "YOG_516",
        "YOG_516t3",
    ];
    for src in tendrils {
        let vm = query(&t, src, MatchSide::Me).expect(src);
        assert!(
            vm.targets.iter().all(|r| r.card_id != src),
            "{src} must exclude itself: {:?}",
            vm.targets
        );
        for other in tendrils.iter().copied().filter(|id| *id != src) {
            assert!(
                vm.targets.iter().any(|r| r.card_id == other),
                "{src} should highlight {other}: {:?}",
                vm.targets
            );
        }
    }
}
