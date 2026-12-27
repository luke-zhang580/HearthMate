//! `card-support-questions.md` Q8：雷斯·范盖斯特 / 瓦洛 / 吉姆·雷诺的历史池。
//! 解析器已发 `HAS_BEEN_REBORN` / `IS_NIGHTMARE_BONUS` / `TAG_SCRIPT_DATA_NUM_6` /
//! `LAUNCHPAD` / `PARENT_CARD`；本文件只测消费侧。动物伙伴三张随 Q17 第 5b 批。

use hm_contract::types::{DynamicRelatedKind, MatchSide};
use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::named_card;
use hm_core::test_support::scenario::{effect_parser, lines};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

fn with_mechanic(mut c: CardData, mechanic: &str) -> CardData {
    c.mechanics = Some(vec![mechanic.into()]);
    c
}

fn tracker() -> Tracker {
    let rules = RuleSet::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules"),
    );
    assert!(rules.rule_data_issues().is_empty());
    let db = MapCardsDb::from_cards([
        named_card(4, "CAP_806", 806, "MINION"),
        named_card(4, "EDR_487", 487, "MINION"),
        named_card(4, "SC_400", 400, "MINION"),
        named_card(4, "SC_414", 414, "MINION"),
        named_card(4, "SC_414t", 415, "MINION"),
        with_mechanic(named_card(4, "MINION_A", 10, "MINION"), "REBORN"),
        with_mechanic(named_card(4, "MINION_B", 11, "MINION"), "REBORN"),
        named_card(4, "GIFT_A", 20, "SPELL"),
        named_card(4, "GIFT_B", 21, "SPELL"),
        named_card(4, "GIFT_E", 22, "ENCHANTMENT"),
        with_mechanic(named_card(4, "SHIP_A", 30, "MINION"), "STARSHIP"),
        with_mechanic(named_card(4, "PIECE_A", 31, "MINION"), "STARSHIP_PIECE"),
        with_mechanic(named_card(4, "PIECE_B", 32, "MINION"), "STARSHIP_PIECE"),
        with_mechanic(named_card(4, "NOT_SHIP", 33, "MINION"), "TAUNT"),
    ]);
    let mut t = Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(rules));
    feed(
        &mut t,
        vec![
            PowerEvent::GameStart {
                synthesized: None,
                reconnect: None,
                log_time: None,
            },
            PowerEvent::LocalPlayer {
                player_id: 1,
                name: Some("Me#1".into()),
            },
            PowerEvent::PlayerName {
                player_id: 2,
                name: "Opp#2".into(),
            },
            PowerEvent::Turn {
                turn: 3,
                current_player_id: 1,
            },
        ],
    );
    t
}

fn feed(t: &mut Tracker, evs: Vec<PowerEvent>) {
    t.feed_power_events(&evs, false, true);
}

fn tag(
    entity_id: i64,
    controller: i64,
    card_id: &str,
    name: &str,
    value: i64,
    card_type: &str,
    zone: &str,
) -> PowerEvent {
    PowerEvent::EntityTag {
        pending_one_mana_cancelled: false,
        pending_two_mana_cancelled: false,
        cached_cost: false,
        whispers_cost_blocks: Vec::new(),
        entity_id,
        controller,
        card_id: card_id.into(),
        tag: name.into(),
        value,
        card_type: Some(card_type.into()),
        zone: Some(zone.into()),
    }
}

/// 场景行经解析器喂给 tracker（一批）。
fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    feed(t, lines(p, text));
}

/// 解析器在对局中建好 `entities`（场景行，区移动喂给 tracker）。开局、本地玩家与回合已由 [`tracker`]
/// 直接喂入，解析器只补自己的实体表。
fn begun(t: &mut Tracker, entities: &str) -> PowerLogParser {
    let mut p = effect_parser();
    lines(&mut p, "@1 STEP=MAIN_READY");
    log(t, &mut p, &format!("{entities}\n@1 STEP=MAIN_ACTION"));
    p
}

fn ids(t: &Tracker, card_id: &str, side: MatchSide, entity_id: Option<i64>) -> Option<Vec<String>> {
    let vm = t.dynamic_related_for(card_id, side, entity_id)?;
    assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
    Some(vm.cards.into_iter().map(|c| c.card_id).collect())
}

fn want(list: &[&str]) -> Option<Vec<String>> {
    Some(list.iter().map(|id| (*id).to_owned()).collect())
}

/// 每个复生实体列一次；同名实体各算一张，墓地仍算，进 SETASIDE 不算。
#[test]
fn reborn_pool_keeps_separate_entities_with_the_same_card_id() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+200 MINION_A\n:t=M\n:p=1\n:z=PLAY\n+201 MINION_A\n:t=M\n:p=1\n:z=PLAY\n\
         +202 MINION_B\n:t=M\n:p=1\n:z=PLAY\n+300 MINION_B\n:t=M\n:p=2\n:z=PLAY",
    );
    feed(
        &mut t,
        vec![
            tag(200, 1, "MINION_A", "HAS_BEEN_REBORN", 1, "MINION", "PLAY"),
            tag(200, 1, "MINION_A", "HAS_BEEN_REBORN", 1, "MINION", "PLAY"),
            tag(201, 1, "MINION_A", "HAS_BEEN_REBORN", 1, "MINION", "PLAY"),
            tag(202, 1, "MINION_B", "HAS_BEEN_REBORN", 1, "MINION", "PLAY"),
            tag(300, 2, "MINION_B", "HAS_BEEN_REBORN", 1, "MINION", "PLAY"),
        ],
    );
    let mut mine = ids(&t, "CAP_806", MatchSide::Me, None).expect("我方应出复生池");
    mine.sort();
    assert_eq!(mine, ["MINION_A", "MINION_A", "MINION_B"]);
    assert_eq!(
        ids(&t, "CAP_806", MatchSide::Opp, None),
        want(&["MINION_B"])
    );
    log(&mut t, &mut p, "@202 z=GRAVEYARD");
    let mut still = ids(&t, "CAP_806", MatchSide::Me, None).expect("墓地仍算");
    still.sort();
    assert_eq!(still, ["MINION_A", "MINION_A", "MINION_B"]);
    log(&mut t, &mut p, "@200 z=SETASIDE\n@201 z=SETASIDE");
    assert_eq!(
        ids(&t, "CAP_806", MatchSide::Me, None),
        want(&["MINION_B"]),
        "进 SETASIDE 后清掉；墓地里的另一张还在"
    );
}

/// 开局前带的复生标签不算；局内重连缺口整块不出。
#[test]
fn reborn_pool_skips_setup_and_hides_on_history_gap() {
    let mut t = Tracker::new(Box::new(MapCardsDb::from_cards([
        named_card(4, "CAP_806", 806, "MINION"),
        named_card(4, "MINION_A", 10, "MINION"),
    ])))
    .with_now(Box::new(|| 1_789_819_200_000))
    .with_rules(Box::new(RuleSet::default()));
    feed(
        &mut t,
        vec![tag(
            200,
            1,
            "MINION_A",
            "HAS_BEEN_REBORN",
            1,
            "MINION",
            "PLAY",
        )],
    );
    feed(
        &mut t,
        vec![
            PowerEvent::GameStart {
                synthesized: None,
                reconnect: None,
                log_time: None,
            },
            PowerEvent::LocalPlayer {
                player_id: 1,
                name: Some("Me#1".into()),
            },
        ],
    );
    assert!(
        ids(&t, "CAP_806", MatchSide::Me, None).is_none(),
        "开局前的标签不算"
    );
    feed(
        &mut t,
        vec![tag(
            201,
            1,
            "MINION_A",
            "HAS_BEEN_REBORN",
            1,
            "MINION",
            "PLAY",
        )],
    );
    assert_eq!(ids(&t, "CAP_806", MatchSide::Me, None), want(&["MINION_A"]));
    feed(
        &mut t,
        vec![PowerEvent::GameStart {
            synthesized: None,
            reconnect: Some(true),
            log_time: None,
        }],
    );
    assert!(
        ids(&t, "CAP_806", MatchSide::Me, None).is_none(),
        "局内重连缺口整块不出"
    );
}

/// 我方瓦洛列进手之后给的黑暗之赐法术，同一项两次列两次；实体 id 不大于瓦洛自己的不算。
#[test]
fn nightmare_pool_lists_spells_after_wallow() {
    let mut t = tracker();
    let mut p = begun(&mut t, "+52 GIFT_B\n:t=S\n:p=1\n:z=DECK");
    feed(
        &mut t,
        vec![
            tag(40, 1, "GIFT_A", "IS_NIGHTMARE_BONUS", 1, "SPELL", "HAND"),
            tag(50, 1, "EDR_487", "COST", 7, "MINION", "HAND"),
            tag(51, 1, "GIFT_A", "IS_NIGHTMARE_BONUS", 1, "SPELL", "HAND"),
            tag(52, 1, "GIFT_B", "IS_NIGHTMARE_BONUS", 1, "SPELL", "DECK"),
            tag(53, 2, "GIFT_B", "IS_NIGHTMARE_BONUS", 1, "SPELL", "HAND"),
        ],
    );
    assert_eq!(
        ids(&t, "EDR_487", MatchSide::Me, Some(50)),
        want(&["GIFT_A", "GIFT_B"])
    );
    log(&mut t, &mut p, "@52 z=SETASIDE");
    assert_eq!(
        ids(&t, "EDR_487", MatchSide::Me, Some(50)),
        want(&["GIFT_A"])
    );
}

/// 对手瓦洛看法术日志看不到，改用附魔上的 `TAG_SCRIPT_DATA_NUM_6` 还原原卡。
#[test]
fn nightmare_pool_restores_opponent_gifts_from_enchant_script() {
    let mut t = tracker();
    feed(
        &mut t,
        vec![
            tag(
                80,
                2,
                "GIFT_E",
                "IS_NIGHTMARE_BONUS",
                1,
                "ENCHANTMENT",
                "PLAY",
            ),
            tag(
                80,
                2,
                "GIFT_E",
                "TAG_SCRIPT_DATA_NUM_6",
                20,
                "ENCHANTMENT",
                "PLAY",
            ),
        ],
    );
    assert_eq!(ids(&t, "EDR_487", MatchSide::Opp, None), want(&["GIFT_A"]));
}

/// 对手有一件附魔还原不了（缺 `NUM_6`）时整块不出，不把其余几件当完整列表。
#[test]
fn nightmare_pool_hides_opponent_when_any_enchant_cannot_restore() {
    let mut t = tracker();
    feed(
        &mut t,
        vec![
            tag(
                80,
                2,
                "GIFT_E",
                "IS_NIGHTMARE_BONUS",
                1,
                "ENCHANTMENT",
                "PLAY",
            ),
            tag(
                80,
                2,
                "GIFT_E",
                "TAG_SCRIPT_DATA_NUM_6",
                20,
                "ENCHANTMENT",
                "PLAY",
            ),
            tag(
                81,
                2,
                "GIFT_E",
                "IS_NIGHTMARE_BONUS",
                1,
                "ENCHANTMENT",
                "PLAY",
            ),
        ],
    );
    assert!(
        ids(&t, "EDR_487", MatchSide::Opp, None).is_none(),
        "一件缺 NUM_6 就不能把另一件当完整列表"
    );
}

/// `LAUNCHPAD` 1 → 0 记一艘，当时 `PARENT_CARD` 指向它的部件跟在后面；被偷走仍算原主人。
#[test]
fn starship_pool_lists_launch_and_pieces_by_pad_owner() {
    let mut t = tracker();
    feed(
        &mut t,
        vec![
            tag(90, 1, "PIECE_A", "PARENT_CARD", 100, "MINION", "PLAY"),
            tag(91, 1, "PIECE_B", "PARENT_CARD", 100, "MINION", "PLAY"),
            tag(100, 1, "SHIP_A", "LAUNCHPAD", 1, "MINION", "PLAY"),
            tag(100, 2, "SHIP_A", "LAUNCHPAD", 0, "MINION", "PLAY"),
            tag(110, 1, "NOT_SHIP", "LAUNCHPAD", 1, "MINION", "PLAY"),
            tag(110, 1, "NOT_SHIP", "LAUNCHPAD", 0, "MINION", "PLAY"),
        ],
    );
    assert_eq!(
        ids(&t, "SC_400", MatchSide::Me, None),
        want(&["SHIP_A", "PIECE_A", "PIECE_B"])
    );
    assert_eq!(
        ids(&t, "SC_414", MatchSide::Me, None),
        want(&["SHIP_A", "PIECE_A", "PIECE_B"])
    );
    assert!(
        ids(&t, "SC_400", MatchSide::Opp, None).is_none(),
        "发射时控制者已换，仍记在 LAUNCHPAD=1 的原主人名下"
    );
}

/// 复生过的随从原地变形（`CHANGE_ENTITY` 只发揭示、不换区）：旧卡号随身份一起清掉，与换区变形同一口径。
#[test]
fn reborn_pool_forgets_minion_transformed_in_place() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "+200 MINION_A\n:t=M\n:p=1\n:z=PLAY\n+201 MINION_B\n:t=M\n:p=1\n:z=PLAY",
    );
    feed(
        &mut t,
        vec![
            tag(200, 1, "MINION_A", "HAS_BEEN_REBORN", 1, "MINION", "PLAY"),
            tag(201, 1, "MINION_B", "HAS_BEEN_REBORN", 1, "MINION", "PLAY"),
        ],
    );
    let mut before = ids(&t, "CAP_806", MatchSide::Me, None).expect("变形前两张都在");
    before.sort();
    assert_eq!(before, ["MINION_A", "MINION_B"]);
    // 定义块由下一行收口（同 `begun`）；只发 Reveal，不发区移动
    log(&mut t, &mut p, "!200 NOT_SHIP\n:t=M\n@1 STEP=MAIN_ACTION");
    assert_eq!(
        ids(&t, "CAP_806", MatchSide::Me, None),
        want(&["MINION_B"]),
        "原地变形后旧卡号清掉；另一张仍在"
    );
}

/// 发射当时有部件的卡号未知（`PARENT_CARD` 来时没卡号）：不能把星舰加其余部件当完整清单，整块不出；
/// 部件都已知的另一侧发射照常列。
#[test]
fn starship_pool_hides_launch_with_unknown_piece() {
    let mut t = tracker();
    feed(
        &mut t,
        vec![
            tag(90, 1, "PIECE_A", "PARENT_CARD", 100, "MINION", "PLAY"),
            tag(91, 1, "", "PARENT_CARD", 100, "MINION", "SETASIDE"),
            tag(100, 1, "SHIP_A", "LAUNCHPAD", 1, "MINION", "PLAY"),
            tag(100, 1, "SHIP_A", "LAUNCHPAD", 0, "MINION", "PLAY"),
            tag(190, 2, "PIECE_B", "PARENT_CARD", 200, "MINION", "PLAY"),
            tag(200, 2, "SHIP_A", "LAUNCHPAD", 1, "MINION", "PLAY"),
            tag(200, 2, "SHIP_A", "LAUNCHPAD", 0, "MINION", "PLAY"),
        ],
    );
    assert!(
        ids(&t, "SC_400", MatchSide::Me, None).is_none(),
        "一件部件卡号未知就不能把星舰加其余部件当完整清单"
    );
    assert_eq!(
        ids(&t, "SC_400", MatchSide::Opp, None),
        want(&["SHIP_A", "PIECE_B"]),
        "部件都已知的那一侧不受影响"
    );
}
