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
    scenario::power(&mut p, &mut t, "+79 TID_712\n:t=M\n:p=2\n:z=HAND\n\
        +80 TID_715\n:t=S\n:p=2\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
        +90\n:p=2\n:CREATOR=80\n:z=HAND\n@90 DISPLAYED_CREATOR=80\n\
        +91 TID_712\n:t=M\n:p=1\n:CREATOR=80\n:z=HAND\n@91 DISPLAYED_CREATOR=80\n.\n@80 z=GRAVEYARD\n.", 1);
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
         +83 GVG_003\n:t=S\n:p=2\n:z=PLAY\n\
         >POWER 80 0\n+100\n:p=2\n:z=HAND\n:CREATOR=80\n.\n\
         >TRIGGER 81 0\n+101\n:p=2\n:z=HAND\n+102\n:p=2\n:z=HAND\n+103\n:p=2\n:z=HAND\n.\n\
         >POWER 83 0\n+104\n:p=2\n:z=HAND\n.\n\
         @101 CREATOR=81\n@102 DISPLAYED_CREATOR=81\n@103 CREATOR=82\n@104 DISPLAYED_CREATOR=83",
        usize::MAX,
    );
    for (entity, expected) in [
        (100, Some(-1)),
        (101, Some(-2)),
        (102, Some(-2)),
        (103, None),
        (104, Some(-3)),
    ] {
        assert_eq!(
            hand_card(&tracker, entity).cost_delta,
            expected,
            "entity {entity}"
        );
    }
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
    feed(&mut p, &mut t, "+80 EDR_105\n:t=M\n:p=2\n:z=HAND\n+81 EDR_105\n:t=M\n:p=2\n:z=PLAY\n\
        >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n+90 EDR_102t\n:t=S\n:p=2\n:z=SETASIDE\n:CREATOR=80\n\
        @90 DISPLAYED_CREATOR=80\n>POWER 90 0\n+91 CHOICE\n:t=M\n:p=2\n:z=SETASIDE\n:CREATOR=90\n\
        @91 DISPLAYED_CREATOR=80\n@91 z=HAND\n+92 OTHER_CHOICE\n:t=M\n:p=2\n:z=SETASIDE\n:CREATOR=90\n\
        @92 DISPLAYED_CREATOR=81\n@92 z=HAND\n.\n.\n.");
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
    feed(
        &mut p,
        &mut t,
        &format!(
            "@80 z=HAND\n>PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
        +91\n:p=2\n:z=HAND\n:CREATOR=80\n@91 DISPLAYED_CREATOR=80\n{frost}\n{unholy}\n.\n."
        ),
    );
    assert_eq!(ids(&t), ["DUAL"]);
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
        scenario::power(&mut parser, &mut tracker, &format!(
            "+{source} BE_870\n:t=M\n:p=2\n:z=HAND\n:ATK=3\n>PLAY {source} 0\n@{source} z=PLAY\n>POWER {source} 0\n\
             +{slot}\n:p=2\n:z=HAND\n:CREATOR={source}\n.\n.\n@{slot} DISPLAYED_CREATOR={source}"
        ), usize::MAX);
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
        pending_two_mana_cancelled: false,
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
        scenario::power(&mut p, &mut t, &format!("@5 DAMAGE={damage}\n@3 ALL_HEALING_DOUBLE={player_modifier}\n+61 {source}\n:p=2\n:t=M\n:z=HAND\n>PLAY 61 0\n@61 z=PLAY\n>POWER 61 0\n+88\n:p=2\n:z=SETASIDE\n:CREATOR=61\n@88 z=HAND"), usize::MAX);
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
            feed(&mut p, &mut t, "@88 ATK=5\n@88 HEALTH=7\n>PLAY 88 0\n@88 z=PLAY\n~88 TEST_FIRST\n:p=2\n:t=M\n:z=PLAY\n:ATK=6\n:HEALTH=8\n.");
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
fn deck_transform_forgets_old_faces_and_links_only_the_public_replacement() {
    use hm_contract::types::DeckKnownSource;
    let mut db = cards();
    db.push(card("DRG_062", 55407, "龙眠净化者", "MINION", 2));
    db.push(card("CS2_189", 389, "精灵弓箭手", "MINION", 1));
    db.push(card("EX1_128", 990, "隐藏", "SPELL", 1));
    let (mut t, mut p) = start_with_cards(rules(), db);
    let feed =
        |p: &mut PowerLogParser, t: &mut Tracker, s: &str| scenario::power(p, t, s, usize::MAX);
    let row =
        |t: &Tracker| t.opponent_row_details("DRG_062", Some(&scenario::ctx(MatchSide::Opp, None)));
    feed(&mut p, &mut t, "~20 CS2_189\n:p=2\n:t=M\n:z=DECK");
    t.note_deck_known(20, 2, "CS2_189", DeckKnownSource::Reveal, None);
    t.note_deck_known(21, 2, "CS2_189", DeckKnownSource::Reveal, None);
    feed(&mut p, &mut t, "+61 DRG_062\n:p=2\n:t=M\n:z=HAND\n>PLAY 61 0\n@61 z=PLAY\n>POWER 61 0\n@20 DISPLAYED_CREATOR=61\n.\n.");
    // A later position-only update must never restore the cached pre-transform face.
    feed(&mut p, &mut t, "@20 ZONE_POSITION=1");
    assert_eq!(
        t.opp_vm()
            .deck_known
            .iter()
            .map(|c| c.entity_id)
            .collect::<Vec<_>>(),
        [Some(21)]
    );
    feed(&mut p, &mut t, "@20 z=HAND\n+62 DRG_062\n:p=2\n:t=M\n:z=HAND\n>PLAY 62 0\n@62 z=PLAY\n>POWER 62 0\n@21 DISPLAYED_CREATOR=62\n.\n.");
    assert!(row(&t).played_reveals.is_empty() && row(&t).earlier_play_reveals.is_empty());
    feed(&mut p, &mut t, ">PLAY 20 0\n~20 EX1_128\n:p=2\n:t=S\n:z=PLAY\n:CREATOR=61\n:DISPLAYED_CREATOR=61\n@20 z=GRAVEYARD\n.");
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
    feed(&mut p, &mut t, "@21 z=HAND\n>PLAY 21 0\n~21 EX1_128\n:p=2\n:t=S\n:z=PLAY\n:CREATOR=61\n:DISPLAYED_CREATOR=62\n@21 z=GRAVEYARD\n.");
    assert!(row(&t).played_reveals.is_empty());
    // An explicit reveal followed by a repeated marker within the same effect is still known.
    feed(&mut p, &mut t, "+22 CS2_189\n:p=2\n:t=M\n:z=DECK\n@61 z=HAND\n>PLAY 61 0\n@61 z=PLAY\n>POWER 61 0\n\
        @22 DISPLAYED_CREATOR=61\n~22 EX1_128\n:p=2\n:t=S\n:z=DECK\n@22 DISPLAYED_CREATOR=61\n@22 ZONE_POSITION=1\n.\n.");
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
    scenario::power(&mut p, &mut t, "+61 GDB_874\n:p=2\n:t=M\n:z=HAND\n>PLAY 61 0\n@61 z=PLAY\n>POWER 61 0\n\
        +70 GDB_874e\n:p=2\n:t=ENCHANTMENT\n:z=SETASIDE\n:ATTACHED=3\n:CREATOR=61\n@70 z=PLAY\n.\n.\n>TRIGGER 70 0\n\
        +88\n:p=2\n:z=SETASIDE\n:CREATOR=70\n@88 z=HAND\n@88 DISPLAYED_CREATOR=70\n.", usize::MAX);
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
    feed(&mut p, &mut t, "+62 GDB_874\n:p=2\n:t=M\n:z=HAND\n>PLAY 62 0\n@62 z=PLAY\n>POWER 62 0\n\
        +71 GDB_874e\n:p=2\n:t=ENCHANTMENT\n:z=SETASIDE\n:ATTACHED=3\n:CREATOR=62\n@71 z=PLAY\n.\n.\n\
        >TRIGGER 71 0\n+89\n:p=2\n:z=SETASIDE\n:CREATOR=71\n@89 z=HAND\n.\n\
        ~89 CS2_004\n:p=2\n:z=HAND\n~88 EX1_622\n:p=2\n:z=HAND\n@88 COST=2");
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
    feed(&mut p, &mut t, "@62 z=HAND\n>PLAY 62 0\n@62 z=PLAY\n>POWER 62 0\n\
        +72 GDB_874e\n:p=2\n:t=ENCHANTMENT\n:z=SETASIDE\n:ATTACHED=3\n:CREATOR=62\n@72 z=PLAY\n.\n.\n\
        >TRIGGER 72 0\n+90 EX1_622\n:p=2\n:t=S\n:z=SETASIDE\n:CREATOR=72\n@90 z=HAND\n.");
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
fn opponent_blingtron_keeps_equips_by_hero_and_by_play() {
    let mut db = cards();
    db.push(card("GVG_119", 90084, "Blingtron 3000", "MINION", 5));
    for (id, dbf) in [("GVG_043", 90085), ("CS2_097", 90086), ("LOE_118", 90087)] {
        db.push(card(id, dbf, id, "WEAPON", 4));
    }
    let (mut t, mut p) = start_with_cards(rules(), db);
    let query = scenario::ctx(MatchSide::Opp, None);
    let row = |t: &Tracker| t.opponent_row_details("GVG_119", Some(&query));
    scenario::power(&mut p, &mut t, "+72 GVG_119\n:p=2\n:t=M\n:z=HAND\n>PLAY 72 0\n@72 z=PLAY\n>POWER 72 0\n\
        +131 GVG_043\n:p=2\n:t=WEAPON\n:z=PLAY\n:CREATOR=72\n+132 CS2_097\n:p=1\n:t=WEAPON\n:z=PLAY\n:CREATOR=72\n.\n.", usize::MAX);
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
