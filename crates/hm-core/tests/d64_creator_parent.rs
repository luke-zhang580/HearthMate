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

use hm_core::cards_db::CardData;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, pool_cards, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use hm_core::types::{MatchSide, OppHandCardVM, OppHandOrigin};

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
        id: id.into(),
        dbf_id,
        name: name.into(),
        cost,
        card_type: Some(card_type.into()),
        card_class: Some("NEUTRAL".into()),
        collectible: card_type != "ENCHANTMENT",
        ..CardData::default()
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
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(cards())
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
        .find(|c| c.entity_id == Some(entity_id))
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
            .find(|card| card.entity_id == Some(90))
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

#[test]
fn mapped_parent_denial_does_not_rewrite_the_origin_ledger() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
    let mut texts = indexmap::IndexMap::new();
    for entry in std::fs::read_dir(dir).expect("rule directory") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|s| s.to_str()) == Some("json") {
            texts.insert(
                path.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read_to_string(path).unwrap(),
            );
        }
    }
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
    scenario::power(&mut snapshot, &mut t,
        "CREATE_GAME\nGameEntity EntityID=1\n:STEP=MAIN_ACTION\nPlayer EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\nPlayer EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n+4 HERO_08\n:t=H\n:p=1\n:z=PLAY\n+5 HERO_09\n:t=H\n:p=2\n:z=PLAY\n+80 CATA_570e\n:t=ENCHANTMENT\n:p=2\n:z=PLAY\n+90 M_GEN\n:t=M\n:p=2\n:z=GRAVEYARD\n+91\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION", usize::MAX);
    assert!(
        !t.card_related_context("CATA_570", Some(&q))
            .suppress_creator_relations,
        "Snapshot removes the old hand entity"
    );
    let now = t.match_started_at().expect("current game");
    let new_query = hm_core::types::CardQueryContext {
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
    scenario::power(&mut p, &mut t,
        "+4 HERO_08\n:t=H\n:p=1\n:z=PLAY\n+5 HERO_09\n:t=H\n:p=2\n:z=PLAY\n@2 HERO_ENTITY=4\n@3 HERO_ENTITY=5\n+20 M_GEN\n:t=M\n:p=1\n:z=DECK\n+21 GAME_005\n:t=S\n:p=1\n:z=DECK\n@1 STEP=BEGIN_MULLIGAN\n@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION", usize::MAX);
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
    scenario::power(&mut p, &mut t, "+80 SW_433\n:t=S\n:p=2\n:z=PLAY\n~80 SW_433t2\n>TRIGGER 80 0\n+90\n:p=2\n:z=HAND\n:CREATOR=80\n.", usize::MAX);
    let c = hand_card(&t, 90);
    assert_eq!(
        c.creator_card_id.as_deref(),
        Some("SW_433t2"),
        "No parent mapping to the first-step deck pool"
    );
    assert_eq!(candidate_ids(&c), Some(vec!["SW_433t3".to_owned()]));
}
