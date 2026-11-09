//! 协同高亮（`card-support-questions.md` Q28）：悬停查询卡时，我方手牌 / 牌库 / 场上符合 `highlights.json` 过滤器的牌
//! 拼成独立 `highlight` 区块（`affected` + 标题 `pop.synergy`），卡图弹层据此点亮它们。
//!
//! 规则表用仓库里的真表（`data/rules`），卡库用最小替身（别名回退、按过滤器真算）；事件全经解析器：
//! `ranked_header` 开局（解析器自己从名字行认出本地玩家 1），场景行建手牌 / 牌库 / 场上实体，卡组码导入给牌库模型。
//! 只亮确定的：只看我方；手牌只算身份已知的实体；卡组模型不可靠时不亮牌库；补充事实未知的候选不收。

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
        // 候选
        with_race(card("D_1", 101, "牌库里的龙", 4, "MINION"), "DRAGON"),
        with_race(card("D_2", 102, "手里的龙", 3, "MINION"), "DRAGON"),
        card("M_1", 103, "普通随从", 2, "MINION"),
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

fn synergy(t: &Tracker, card_id: &str) -> Vec<String> {
    let vm = query(t, card_id, MatchSide::Me).expect("应出协同高亮块");
    assert!(!vm.targets.is_empty(), "展示清单必须有同次匹配的区域事实");
    vm.cards.into_iter().map(|c| c.card_id).collect()
}

/* ───────────────────────────── 用例 ───────────────────────────── */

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
        query(&t, "CATA_111", MatchSide::Me).is_none(),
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
    assert!(query(&t, "CATA_111", MatchSide::Opp).is_none());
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

fn class_card(id: &str, class: &str) -> CardData {
    CardData {
        card_class: Some(class.into()),
        ..card(id, 8001, id, 2, "MINION")
    }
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
fn printed_cost_is_used_after_a_real_entity_cost_change() {
    let mut t = custom_tracker(
        vec![
            with_race(card("FOUR_MURLOC", 8301, "Four", 4, "MINION"), "MURLOC"),
            with_race(card("THREE_MURLOC", 8302, "Three", 3, "MINION"), "MURLOC"),
        ],
        &[],
        &[],
    );
    let mut p = begin(&mut t, "10:FOUR_MURLOC:1:HAND 11:THREE_MURLOC:1:HAND");
    log(&mut t, &mut p, "@10 COST=3");
    assert_eq!(t.cs.entity_cost.get(&10), Some(&3));
    assert_eq!(synergy(&t, "CATA_180"), ["THREE_MURLOC"]);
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
    assert!(t
        .card_related_context("CATA_111", Some(&ctx))
        .highlight
        .is_none());
    ctx.match_started_at += 1;
    ctx.entity_id = Some(10);
    assert!(t
        .card_related_context("CATA_111", Some(&ctx))
        .highlight
        .is_none());
    assert!(t.card_related_context("CATA_111", None).highlight.is_none());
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
        ],
        &[("GAME_005", &["IS_COIN"])],
        &[],
    );
    begin(&mut t, "10:GAME_005:1:HAND 11:FAKE_COIN:1:HAND");
    assert_eq!(synergy(&t, "JAIL_503"), ["GAME_005"]);
    let mut t = custom_tracker(
        vec![card("UNKNOWN_COIN", 8603, "Coin", 0, "SPELL")],
        &[],
        &["UNKNOWN_COIN"],
    );
    begin(&mut t, "10:UNKNOWN_COIN:1:HAND");
    assert!(query(&t, "JAIL_503", MatchSide::Me).is_none());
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
    assert!(query(&t, "CATA_111", MatchSide::Opp).is_none());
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
        .is_some());
    let events = lines(&mut p, "@1 STEP=MAIN_ACTION");
    t.feed_power_events(&events, true, false);
    assert!(t
        .card_related_context("CATA_111", Some(&ctx))
        .highlight
        .is_none());
    t.finish_power_catchup();
    assert!(t
        .card_related_context("CATA_111", Some(&ctx))
        .highlight
        .is_some());
    log(&mut t, &mut p, "@10 ZONE=GRAVEYARD");
    assert!(t
        .card_related_context("CATA_111", Some(&ctx))
        .highlight
        .is_none());
}
