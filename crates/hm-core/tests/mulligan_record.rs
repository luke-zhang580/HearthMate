//! WP-4B（F1-02）：调度记录从 Power 事件走到 `MatchRecord.mulligan`。
//!
//! 状态机本身的分支在 `tracker::mulligan` 的单测里；这里验证它接进 Tracker 之后的整条链：
//! 事件缓冲 / 重放、战棋排除、幸运币两路证据、结算时写进战绩。
//! 真实日志（`real-arena-underground-2026-09-10`）的端到端断言在 hm-golden `tests/mulligan.rs`
//! 与 hm-app `tests/replay_e2e.rs`。

use std::sync::{Arc, Mutex};

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use hm_core::types::{MatchMulliganCard, MatchRecord};

const NOW: i64 = 1_789_819_200_000;

fn card(id: &str, name: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id: 1000 + id.len() as i64,
        name: name.into(),
        cost: 1,
        card_type: Some("MINION".into()),
        ..CardData::default()
    }
}

fn tracker() -> (Tracker, Arc<Mutex<Vec<MatchRecord>>>) {
    let db = MapCardsDb::from_cards(vec![
        card("A", "甲"),
        card("B", "乙"),
        card("C", "丙"),
        card("D", "丁"),
        card("E", "戊"),
        card("F", "己"),
    ]);
    let mut t = Tracker::new(Box::new(db)).with_now(Box::new(|| NOW));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    t.on_match = Box::new(move |rec, _| {
        if let Ok(mut v) = sink.lock() {
            v.push(rec);
        }
    });
    (t, seen)
}

fn zone(
    eid: i64,
    card_id: &str,
    ctrl: i64,
    from: &str,
    to: &str,
    setup: bool,
    mull: bool,
) -> PowerEvent {
    PowerEvent::Zone {
        entity_id: eid,
        card_id: card_id.into(),
        controller: ctrl,
        from: from.into(),
        to: to.into(),
        during_mulligan: mull,
        being_played: false,
        setup_phase: setup,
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

fn game_start() -> PowerEvent {
    PowerEvent::GameStart {
        synthesized: None,
        reconnect: None,
        log_time: None,
    }
}

fn local_player() -> PowerEvent {
    PowerEvent::LocalPlayer {
        player_id: 1,
        name: Some("Me#1".into()),
    }
}

fn meta(game_type: &str) -> PowerEvent {
    PowerEvent::GameMeta {
        build_number: None,
        game_type: Some(game_type.into()),
        format_type: Some("FT_STANDARD".into()),
        scenario_id: None,
    }
}

fn game_over() -> PowerEvent {
    PowerEvent::GameOver {
        result: "WON".into(),
        turns: 9,
        my_name: None,
        opp_name: None,
        local_resolved: true,
        log_time: None,
        spectated: None,
    }
}

fn ids(list: &[MatchMulliganCard]) -> Vec<&str> {
    list.iter().map(|c| c.card_id.as_str()).collect()
}

fn only_record(seen: &Arc<Mutex<Vec<MatchRecord>>>) -> MatchRecord {
    let got = seen.lock().map(|v| v.clone()).unwrap_or_default();
    assert_eq!(got.len(), 1, "该投出且只投出一条战绩");
    got.into_iter().next().expect("一条")
}

/// 真实日志的形态：开局发牌期发起手（事件先于 localPlayer，进缓冲后按原序重放）+ 幸运币，
/// 调度期先换入后洗回，回合开始后的抽牌不进记录。
#[test]
fn constructed_game_records_opening_hand_swaps_and_coin() {
    let (mut t, seen) = tracker();
    let evs = vec![
        game_start(),
        zone(20, "A", 1, "DECK", "HAND", true, false),
        local_player(),
        meta("GT_RANKED"),
        zone(21, "B", 1, "DECK", "HAND", true, false),
        zone(22, "C", 1, "DECK", "HAND", true, false),
        zone(23, "D", 1, "DECK", "HAND", true, false),
        zone(70, "GAME_005", 1, "CREATED", "HAND", true, false),
        PowerEvent::Mulligan { active: true },
        zone(24, "E", 1, "DECK", "HAND", false, true),
        zone(21, "B", 1, "HAND", "DECK", false, true),
        PowerEvent::Mulligan { active: false },
        PowerEvent::Turn {
            turn: 2,
            current_player_id: 1,
        },
        zone(25, "F", 1, "DECK", "HAND", false, false),
        game_over(),
    ];
    t.feed_power_events(&evs, false, true);
    let rec = only_record(&seen);
    let m = rec.mulligan.expect("构筑局带调度记录");
    assert_eq!(ids(&m.initial), ["A", "B", "C", "D"]);
    assert_eq!(ids(&m.replaced), ["B"]);
    assert_eq!(
        ids(&m.final_hand),
        ["A", "C", "D", "E"],
        "回合抽到的 F 不算"
    );
    assert!(m.coin);
    assert_eq!(m.initial[0].name, "甲", "卡名按卡库解析");
    assert!(
        m.initial.iter().all(|c| c.advice.is_none()),
        "建议由落库时的 hm-app 写"
    );
}

/// 老客户端的幸运币在调度结束后才发：状态机已冻结，靠先后手判定兜底记后手。
#[test]
fn late_coin_falls_back_to_opening_coin_play() {
    let (mut t, seen) = tracker();
    let evs = vec![
        game_start(),
        local_player(),
        meta("GT_RANKED"),
        PowerEvent::Mulligan { active: true },
        zone(20, "A", 1, "DECK", "HAND", false, true),
        zone(21, "B", 1, "DECK", "HAND", false, true),
        zone(22, "C", 1, "DECK", "HAND", false, true),
        zone(23, "D", 1, "DECK", "HAND", false, true),
        PowerEvent::Mulligan { active: false },
        zone(70, "GAME_005", 1, "CREATED", "HAND", false, false),
        game_over(),
    ];
    t.feed_power_events(&evs, false, true);
    let m = only_record(&seen).mulligan.expect("有调度记录");
    assert_eq!(ids(&m.initial), ["A", "B", "C", "D"]);
    assert!(m.replaced.is_empty());
    assert!(m.coin, "幸运币晚到仍记后手（opening_coin_play）");
}

/// 战棋的英雄三选一也发生在调度期（英雄进手牌），不能当成起手写进战绩。
#[test]
fn battlegrounds_games_have_no_mulligan_record() {
    let (mut t, seen) = tracker();
    let evs = vec![
        game_start(),
        local_player(),
        meta("GT_BATTLEGROUNDS"),
        PowerEvent::Mulligan { active: true },
        zone(20, "A", 1, "DECK", "HAND", false, true),
        zone(21, "B", 1, "DECK", "HAND", false, true),
        PowerEvent::Mulligan { active: false },
        game_over(),
    ];
    t.feed_power_events(&evs, false, true);
    assert!(only_record(&seen).mulligan.is_none());
}

/// 没见到起手（例如观战半路接入、日志从中途开始）：不写空记录。
#[test]
fn no_opening_hand_means_no_mulligan_record() {
    let (mut t, seen) = tracker();
    let evs = vec![
        game_start(),
        local_player(),
        meta("GT_RANKED"),
        PowerEvent::Turn {
            turn: 5,
            current_player_id: 1,
        },
        zone(25, "F", 1, "DECK", "HAND", false, false),
        game_over(),
    ];
    t.feed_power_events(&evs, false, true);
    assert!(only_record(&seen).mulligan.is_none());
}

/// 客户端内断线重连：同一局重打 CREATE_GAME + 全量快照，调度记录冻结在断线前。
#[test]
fn in_client_reconnect_keeps_the_original_opening_hand() {
    let (mut t, seen) = tracker();
    let evs = vec![
        game_start(),
        local_player(),
        meta("GT_RANKED"),
        zone(20, "A", 1, "DECK", "HAND", true, false),
        zone(21, "B", 1, "DECK", "HAND", true, false),
        zone(22, "C", 1, "DECK", "HAND", true, false),
        PowerEvent::Mulligan { active: true },
        PowerEvent::Mulligan { active: false },
        PowerEvent::GameStart {
            synthesized: None,
            reconnect: Some(true),
            log_time: None,
        },
        // 重连快照里的手牌（真实形态是 CREATED→HAND；这里故意写成 DECK→HAND 验冻结）
        zone(30, "D", 1, "DECK", "HAND", true, false),
        game_over(),
    ];
    t.feed_power_events(&evs, false, true);
    let m = only_record(&seen).mulligan.expect("有调度记录");
    assert_eq!(ids(&m.initial), ["A", "B", "C"]);
    assert_eq!(ids(&m.final_hand), ["A", "B", "C"]);
}
