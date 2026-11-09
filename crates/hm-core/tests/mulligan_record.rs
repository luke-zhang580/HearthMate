//! 调度记录从 Power 事件走到 `MatchRecord.mulligan`。
//!
//! 状态机本身的分支在 `tracker::mulligan` 的单测里；这里验证它接进 Tracker 之后的整条链：
//! 事件缓冲 / 重放、战棋排除、幸运币两路证据、结算时写进战绩。
//! 真实日志（`real-arena-underground-2026-09-10`）的端到端断言在 hm-golden `tests/mulligan.rs`
//! 与 hm-app `tests/replay_e2e.rs`。

use std::sync::{Arc, Mutex};

use hm_contract::mulligan::MatchMulliganCard;
use hm_contract::types::MatchRecord;
use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::{dealt, header, lines};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;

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
    t = t.with_on_match(Box::new(move |rec, _| {
        if let Ok(mut v) = sink.lock() {
            v.push(rec);
        }
    }));
    (t, seen)
}

/// 解析器开一局：`deal` 在开局发牌期建好（`scenario::dealt`），返回解析器与开局事件。
fn game(deal: &str) -> (PowerLogParser, Vec<PowerEvent>) {
    let mut p = PowerLogParser::new();
    let mut evs = header(&mut p);
    evs.extend(lines(&mut p, &dealt(deal)));
    (p, evs)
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
    let (mut p, mut evs) =
        game("20:A:1:DECK 21:B:1:DECK 22:C:1:DECK 23:D:1:DECK 24:E:1:DECK 25:F:1:DECK");
    evs.extend(lines(&mut p, "@20 z=HAND"));
    evs.push(local_player());
    evs.push(meta("GT_RANKED"));
    evs.extend(lines(
        &mut p,
        "@21 z=HAND
@22 z=HAND
@23 z=HAND
+70 GAME_005
:p=1
:z=HAND
@1 STEP=BEGIN_MULLIGAN
@24 z=HAND
@21 z=DECK
@1 STEP=MAIN_READY
@1 TURN=2
@2 CURRENT_PLAYER=1
@25 z=HAND",
    ));
    evs.push(game_over());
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
    let (mut p, mut evs) = game("20:A:1:DECK 21:B:1:DECK 22:C:1:DECK 23:D:1:DECK");
    evs.push(local_player());
    evs.push(meta("GT_RANKED"));
    evs.extend(lines(
        &mut p,
        "@1 STEP=BEGIN_MULLIGAN
@20 z=HAND
@21 z=HAND
@22 z=HAND
@23 z=HAND
@1 STEP=MAIN_READY
+70 GAME_005
:p=1
:z=HAND
@1 STEP=MAIN_ACTION",
    ));
    evs.push(game_over());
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
    let (mut p, mut evs) = game("20:A:1:DECK 21:B:1:DECK");
    evs.push(local_player());
    evs.push(meta("GT_BATTLEGROUNDS"));
    evs.extend(lines(
        &mut p,
        "@1 STEP=BEGIN_MULLIGAN\n@20 z=HAND\n@21 z=HAND\n@1 STEP=MAIN_READY",
    ));
    evs.push(game_over());
    t.feed_power_events(&evs, false, true);
    assert!(only_record(&seen).mulligan.is_none());
}

/// 没见到起手（例如观战半路接入、日志从中途开始）：不写空记录。
#[test]
fn no_opening_hand_means_no_mulligan_record() {
    let (mut t, seen) = tracker();
    let (mut p, mut evs) = game("25:F:1:DECK");
    evs.push(local_player());
    evs.push(meta("GT_RANKED"));
    evs.extend(lines(
        &mut p,
        "@1 STEP=MAIN_READY\n@1 TURN=5\n@2 CURRENT_PLAYER=1\n@25 z=HAND",
    ));
    evs.push(game_over());
    t.feed_power_events(&evs, false, true);
    assert!(only_record(&seen).mulligan.is_none());
}

/// 客户端内断线重连：同一局重打 CREATE_GAME + 全量快照，调度记录冻结在断线前。
#[test]
fn in_client_reconnect_keeps_the_original_opening_hand() {
    let (mut t, seen) = tracker();
    let (mut p, mut evs) = game("20:A:1:DECK 21:B:1:DECK 22:C:1:DECK");
    evs.push(local_player());
    evs.push(meta("GT_RANKED"));
    evs.extend(lines(
        &mut p,
        "@20 z=HAND\n@21 z=HAND\n@22 z=HAND\n@1 STEP=BEGIN_MULLIGAN\n@1 STEP=MAIN_READY",
    ));
    t.feed_power_events(&evs, false, true);
    assert!(
        !t.cs.mulligan_capture.is_frozen(),
        "前提：调度后还没有区移动"
    );
    // 重连快照头已在对局中（STEP=MAIN_ACTION），快照里重新定义手牌
    let reconnect = lines(
        &mut p,
        "CREATE_GAME
GameEntity EntityID=1
:STEP=MAIN_ACTION
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
:t=PLAYER
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
:t=PLAYER
+30 D
:p=1
:z=HAND
@1 STEP=MAIN_ACTION",
    );
    assert!(
        reconnect.iter().any(|e| matches!(
            e,
            PowerEvent::GameStart {
                reconnect: Some(true),
                ..
            }
        )),
        "{reconnect:?}"
    );
    t.feed_power_events(&reconnect, false, true);
    assert!(t.cs.mulligan_capture.is_frozen(), "重连入口显式冻结");
    t.feed_power_events(&[game_over()], false, true);
    let m = only_record(&seen).mulligan.expect("有调度记录");
    assert_eq!(ids(&m.initial), ["A", "B", "C"]);
    assert_eq!(ids(&m.final_hand), ["A", "B", "C"]);
}
