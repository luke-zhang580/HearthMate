//! `card-support-questions.md` Q8：雷斯·范盖斯特 / 瓦洛 / 吉姆·雷诺的历史池。
//! 解析器已发 `HAS_BEEN_REBORN` / `IS_NIGHTMARE_BONUS` / `TAG_SCRIPT_DATA_NUM_6` /
//! `LAUNCHPAD` / `PARENT_CARD`；本文件只测消费侧。动物伙伴三张随 Q17 第 5b 批。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::rules::RuleSet;
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use hm_core::types::{DynamicRelatedKind, MatchSide};
use std::path::PathBuf;

fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id,
        name: format!("卡{id}"),
        cost: 4,
        card_type: Some(card_type.into()),
        collectible: true,
        ..CardData::default()
    }
}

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
        card("CAP_806", 806, "MINION"),
        card("EDR_487", 487, "MINION"),
        card("SC_400", 400, "MINION"),
        card("SC_414", 414, "MINION"),
        card("SC_414t", 415, "MINION"),
        with_mechanic(card("MINION_A", 10, "MINION"), "REBORN"),
        with_mechanic(card("MINION_B", 11, "MINION"), "REBORN"),
        card("GIFT_A", 20, "SPELL"),
        card("GIFT_B", 21, "SPELL"),
        card("GIFT_E", 22, "ENCHANTMENT"),
        with_mechanic(card("SHIP_A", 30, "MINION"), "STARSHIP"),
        with_mechanic(card("PIECE_A", 31, "MINION"), "STARSHIP_PIECE"),
        with_mechanic(card("PIECE_B", 32, "MINION"), "STARSHIP_PIECE"),
        with_mechanic(card("NOT_SHIP", 33, "MINION"), "TAUNT"),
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
        entity_id,
        controller,
        card_id: card_id.into(),
        tag: name.into(),
        value,
        card_type: Some(card_type.into()),
        zone: Some(zone.into()),
    }
}

fn zone(entity_id: i64, card_id: &str, controller: i64, from: &str, to: &str) -> PowerEvent {
    PowerEvent::Zone {
        entity_id,
        card_id: card_id.into(),
        controller,
        from: from.into(),
        to: to.into(),
        during_mulligan: false,
        being_played: false,
        setup_phase: false,
        premium: 0,
        creator_card_id: None,
        creator_dbf_id: None,
        from_controller: None,
        secret_triggered: None,
        dormant: None,
        deathrattle: None,
        reborn: None,
        card_type: None,
        identity_changed: None,
        synthesized_snapshot: None,
        secret_triggered_in_play: None,
        block_ctx: None,
    }
}

fn ids(t: &Tracker, card_id: &str, side: MatchSide, entity_id: Option<i64>) -> Option<Vec<String>> {
    let vm = t.dynamic_related_for(card_id, side, entity_id)?;
    assert_eq!(vm.kind, DynamicRelatedKind::Genpool);
    Some(vm.cards.into_iter().map(|c| c.card_id).collect())
}

fn want(list: &[&str]) -> Option<Vec<String>> {
    Some(list.iter().map(|id| (*id).to_owned()).collect())
}

/// 开局后 `HAS_BEEN_REBORN=1` 按卡号去重列出；墓地仍算，进 SETASIDE 不算。
#[test]
fn reborn_pool_lists_unique_minions_after_game_start() {
    let mut t = tracker();
    feed(
        &mut t,
        vec![
            tag(200, 1, "MINION_A", "HAS_BEEN_REBORN", 1, "MINION", "PLAY"),
            tag(201, 1, "MINION_A", "HAS_BEEN_REBORN", 1, "MINION", "PLAY"),
            tag(202, 1, "MINION_B", "HAS_BEEN_REBORN", 1, "MINION", "PLAY"),
            tag(300, 2, "MINION_B", "HAS_BEEN_REBORN", 1, "MINION", "PLAY"),
        ],
    );
    let mut mine = ids(&t, "CAP_806", MatchSide::Me, None).expect("我方应出复生池");
    mine.sort();
    assert_eq!(mine, ["MINION_A", "MINION_B"]);
    assert_eq!(
        ids(&t, "CAP_806", MatchSide::Opp, None),
        want(&["MINION_B"])
    );
    feed(&mut t, vec![zone(202, "MINION_B", 1, "PLAY", "GRAVEYARD")]);
    let mut still = ids(&t, "CAP_806", MatchSide::Me, None).expect("墓地仍算");
    still.sort();
    assert_eq!(still, ["MINION_A", "MINION_B"]);
    feed(
        &mut t,
        vec![
            zone(200, "MINION_A", 1, "PLAY", "SETASIDE"),
            zone(201, "MINION_A", 1, "PLAY", "SETASIDE"),
        ],
    );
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
        card("CAP_806", 806, "MINION"),
        card("MINION_A", 10, "MINION"),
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
    feed(&mut t, vec![zone(52, "GIFT_B", 1, "DECK", "SETASIDE")]);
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
