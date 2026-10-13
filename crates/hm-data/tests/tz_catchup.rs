//! 时区族回归（CR-01 / CR-02）：固定 UTC+8（+480 分钟）偏移下，
//! 「解析器 / Tracker 产出的时间戳」与「数据层按时间窗归档 / 去重」必须同钟。
//!
//! 金标与 CI 钉死 `TZ=UTC`，这两条在 UTC 下天然成立、在 UTC+8 下曾整体偏 8 / 16 h，
//! 所以只能用注入偏移的端到端用例看住。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hm_core::log::arena::{ArenaEvent, ArenaLogParser, SessionAnchor};
use hm_core::log::power::PowerLogParser;
use hm_core::log::tail::TickRollbackCounter;
use hm_core::log::time::{log_time_ticks, LocalOffset};
use hm_core::test_support::NullCardsDb;
use hm_core::tracker::Tracker;
use hm_core::types::MatchRecord;
use hm_data::arena::store::{ArenaStore, ArenaStoreOptions};
use hm_data::clock::{Clock, LocalTz};
use hm_data::matches::store::{MatchStore, MatchStoreOptions};

/// UTC+8。
const OFFSET_MIN: i32 = 480;
const HOUR: i64 = 60 * 60 * 1000;
/// 2026-09-10 00:00 **本地**（UTC+8）的 epoch。
const LOCAL_0910: i64 = 1_788_998_400_000 - 8 * HOUR;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("解析仓库根")
}

/// 真实竞技场对局（2026-09-10 21:37:31 → 21:41:38，本地时间）的 Power 行。
fn real_power_lines() -> Vec<String> {
    let path =
        repo_root().join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log");
    let text = std::fs::read_to_string(&path).expect("读真实 Power.log 夹具");
    hm_core::log::tail::split_catchup_log_lines(&text, hm_core::log::tail::MAX_CATCHUP_LINE_CHARS)
}

const SESSION: &str = "Logs/Hearthstone_2026_09_10_21_35_00";
const DAY: i64 = 24 * HOUR;
const MINUTE: i64 = 60 * 1000;

type Sink = Arc<Mutex<Vec<(MatchRecord, bool)>>>;

/// 按生产装配起一个 Tracker：会话键、本地偏移、墙钟、`Power.log` mtime 全部注入。
fn tracker(now: i64, mtime: i64, sink: Sink) -> Tracker {
    tracker_in(SESSION, LocalOffset::fixed(OFFSET_MIN), now, mtime, sink)
}

fn tracker_in(session: &str, tz: LocalOffset, now: i64, mtime: i64, sink: Sink) -> Tracker {
    let mut t = Tracker::new(Box::new(NullCardsDb::default())).with_now(Box::new(move || now));
    t.local_offset = tz;
    t.log_anchor = Box::new(move |_| mtime);
    t.on_match = Box::new(move |rec, catchup| {
        if let Ok(mut v) = sink.lock() {
            v.push((rec, catchup));
        }
    });
    t.reset_session(session);
    t
}

/// 与 watcher 的 64 KiB 块同构：逐批过解析器再喂 Tracker（不收口）。
fn feed(t: &mut Tracker, parser: &mut PowerLogParser, lines: &[String], catchup: bool) {
    for chunk in lines.chunks(500) {
        let mut events = Vec::new();
        for line in chunk {
            parser.handle_line_into(line, &mut events);
        }
        t.feed_power_events(&events, catchup, false);
    }
}

/// 同一组 Power 行喂一遍（逐批，与 watcher 的 64 KiB 块同构），返回投出的战绩。
fn run(lines: &[String], catchup: bool, now: i64, mtime: i64) -> Vec<(MatchRecord, bool)> {
    run_in(
        SESSION,
        LocalOffset::fixed(OFFSET_MIN),
        lines,
        catchup,
        now,
        mtime,
    )
}

fn run_in(
    session: &str,
    tz: LocalOffset,
    lines: &[String],
    catchup: bool,
    now: i64,
    mtime: i64,
) -> Vec<(MatchRecord, bool)> {
    let sink = Arc::new(Mutex::new(Vec::new()));
    let mut t = tracker_in(session, tz, now, mtime, Arc::clone(&sink));
    let mut parser = PowerLogParser::new();
    feed(&mut t, &mut parser, lines, catchup);
    if catchup {
        t.finish_power_catchup();
    }
    let out = sink.lock().map(|v| v.clone()).unwrap_or_default();
    out
}

/// 把每行行首 `HH:MM:SS` 平移 `delta_ms`（按 24 h 取模；小数秒不动）。
fn shift_lines(lines: &[String], delta_ms: i64) -> Vec<String> {
    lines
        .iter()
        .map(|l| {
            let b = l.as_bytes();
            if b.len() < 10 || b[1] != b' ' || b[4] != b':' || b[7] != b':' {
                return l.clone();
            }
            let num = |r: std::ops::Range<usize>| l[r].parse::<i64>().ok();
            let (Some(h), Some(m), Some(sec)) = (num(2..4), num(5..7), num(8..10)) else {
                return l.clone();
            };
            let tod = ((h * 60 + m) * 60 + sec) * 1000;
            let t = (tod + delta_ms).rem_euclid(DAY) / 1000;
            format!(
                "{}{:02}:{:02}:{:02}{}",
                &l[..2],
                t / 3600,
                (t / 60) % 60,
                t % 60,
                &l[10..]
            )
        })
        .collect()
}

/// 实时记一条 + 冷启动追赶重放一条，两条都落库：返回 (实时, 追赶, store 条数)。
fn live_then_catchup(
    session: &str,
    tz: &LocalOffset,
    lines: &[String],
    live_now: i64,
    restart: (i64, i64),
) -> (MatchRecord, MatchRecord, usize) {
    let live = run_in(session, tz.clone(), lines, false, live_now, live_now);
    assert_eq!(live.len(), 1, "实时应投出一条战绩：{live:?}");
    let replay = run_in(session, tz.clone(), lines, true, restart.0, restart.1);
    assert_eq!(replay.len(), 1, "追赶应重放出同一条战绩：{replay:?}");
    let (live_rec, replay_rec) = (live[0].0.clone(), replay[0].0.clone());
    assert_eq!(replay_rec.source_key, live_rec.source_key, "sourceKey 同源");
    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = match_store(dir.path());
    assert!(store
        .append_unique(&serde_json::to_value(&live_rec).expect("序列化"))
        .expect("实时落库"));
    let _ = store
        .append_unique(&serde_json::to_value(&replay_rec).expect("序列化"))
        .expect("追赶落库");
    let n = store.len();
    (live_rec, replay_rec, n)
}

fn match_store(dir: &Path) -> MatchStore {
    MatchStore::open(
        &dir.join("matches.json"),
        MatchStoreOptions {
            clock: Clock::Fixed(LOCAL_0910 + 23 * HOUR),
            tz: LocalTz::Fixed(OFFSET_MIN),
            ..MatchStoreOptions::default()
        },
    )
}

/// CR-02：UTC+8 下同一局先实时记一次，重启后冷启动追赶再重放一次——
/// 追赶出的 `ts` 必须与实时一致（差 ≤30 s），`append_unique` 才能认出是同一局。
/// 修复前追赶按 UTC 折日（偏 +8 h 后被钳成 mtime），走 collision 键**每次重启复制一条战绩**。
#[test]
fn utc8_live_then_catchup_dedupes_to_one_record() {
    let lines = real_power_lines();
    // 实时：对局刚结束（本地 21:42），Power.log mtime 就是「现在」
    let live_now = LOCAL_0910 + 21 * HOUR + 42 * 60 * 1000;
    let live = run(&lines, false, live_now, live_now);
    assert_eq!(live.len(), 1, "实时应投出一条战绩：{live:?}");
    let (live_rec, _) = &live[0];
    // 对局结束于本地 21:41:38
    let expect_end = LOCAL_0910 + 21 * HOUR + 41 * 60 * 1000 + 38_948;
    assert_eq!(
        live_rec.ts, expect_end,
        "实时 ts 应是本地 21:41:38 的 epoch"
    );

    // 重启：本地 23:30 冷启动追赶，Power.log 的 mtime 停在本地 23:00
    let restart_now = LOCAL_0910 + 23 * HOUR + 30 * 60 * 1000;
    let mtime = LOCAL_0910 + 23 * HOUR;
    let replay = run(&lines, true, restart_now, mtime);
    assert_eq!(replay.len(), 1, "追赶应重放出同一条战绩：{replay:?}");
    let (replay_rec, catchup) = &replay[0];
    assert!(*catchup);
    assert_eq!(replay_rec.source_key, live_rec.source_key, "sourceKey 同源");
    assert_eq!(
        replay_rec.ts,
        live_rec.ts,
        "追赶 ts 必须与实时同钟（差 {} ms）",
        replay_rec.ts - live_rec.ts
    );
    assert_eq!(replay_rec.duration_sec, live_rec.duration_sec);

    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = match_store(dir.path());
    let live_json = serde_json::to_value(live_rec).expect("序列化");
    let replay_json = serde_json::to_value(replay_rec).expect("序列化");
    assert!(store.append_unique(&live_json).expect("首次落库"));
    assert!(
        !store.append_unique(&replay_json).expect("追赶重放落库"),
        "追赶重放必须命中已有记录（Ok(false)）"
    );
    assert_eq!(store.len(), 1, "不得复制战绩");
}

/// 把 hm-core 的竞技场事件接到 store：直接走生产接线（TD-02 后两边同一个类型）。
fn apply(store: &mut ArenaStore, ev: &ArenaEvent) {
    hm_data::arena::repair::apply_arena_event(store, ev, false);
}

fn arena_store(dir: &Path, now: i64) -> ArenaStore {
    ArenaStore::open(
        &dir.join("arena.json"),
        ArenaStoreOptions {
            persist_debounce_ms: 0,
            clock: Clock::Fixed(now),
            rarity_of: None,
        },
    )
}

/// CR-01：旧轮 18:00 开轮、20:00 本地打了一局；21:00 本地新开一轮（实时行）。
/// 20:00 那局必须归旧轮——修复前实时行按 UTC 折日偏早 16 h，两轮都被挪到当天凌晨，
/// 20:00 的对局落进「新轮」的时间窗。
#[test]
fn utc8_live_arena_runs_keep_match_in_old_run() {
    let mut parser = ArenaLogParser::new().with_local_offset(LocalOffset::fixed(OFFSET_MIN));
    parser.reset();
    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = arena_store(dir.path(), LOCAL_0910 + 21 * HOUR);

    let old_now = LOCAL_0910 + 18 * HOUR + 5_000;
    for ev in parser.handle_line(
        "D 18:00:00.0000000 DraftManager.OnBegin - draft deck with ID 111",
        false,
        old_now,
    ) {
        apply(&mut store, &ev);
    }
    let new_now = LOCAL_0910 + 21 * HOUR + 5_000;
    for ev in parser.handle_line(
        "D 21:00:00.0000000 DraftManager.OnBegin - draft deck with ID 222",
        false,
        new_now,
    ) {
        apply(&mut store, &ev);
    }
    let runs = store.list();
    assert_eq!(runs.len(), 2);
    assert_eq!(
        runs[0].start_ts,
        LOCAL_0910 + 18 * HOUR,
        "旧轮开轮 = 本地 18:00"
    );
    assert_eq!(
        runs[1].start_ts,
        LOCAL_0910 + 21 * HOUR,
        "新轮开轮 = 本地 21:00"
    );

    // Tracker 实时路径给出的 20:00 本地对局 ts（本地折日，修复前就是对的）
    let match_ts = LOCAL_0910 + 20 * HOUR;
    let got = store.run_for_match_ts(match_ts).map(|r| r.run_key.clone());
    assert_eq!(
        got,
        Some(Some("draft:111".to_string())),
        "20:00 的对局必须归旧轮"
    );
}

/// CR-01（追赶）：冷启动整读 Arena.log，目录名 / mtime / now 必须在同一墙钟帧里换算。
/// 修复前追赶偏晚 8 h 并被钳到 now，所有事件挤到同一时刻。
#[test]
fn utc8_catchup_arena_events_land_on_local_epoch() {
    let session = "Hearthstone_2026_09_10_17_50_00";
    let text = "D 18:00:00.0000000 DraftManager.OnBegin - draft deck with ID 111\n\
                D 18:01:00.0000000 Client chooses: 火球术 (CS2_029)\n\
                D 21:00:00.0000000 DraftManager.OnBegin - draft deck with ID 222\n";
    let start = hm_core::log::arena::parse_hearthstone_session_dir_start_ms(session);
    let tod = start.rem_euclid(24 * HOUR);
    let mtime = LOCAL_0910 + 21 * HOUR + 60_000;
    let mut parser = ArenaLogParser::new().with_local_offset(LocalOffset::fixed(OFFSET_MIN));
    parser.reset_with_anchor(Some(SessionAnchor {
        session_start_ms: start,
        session_anchor_ms: mtime,
        scan: hm_core::log::arena::scan_catchup_day_rollbacks(text, tod),
    }));
    let now = LOCAL_0910 + 22 * HOUR;
    let ts: Vec<Option<i64>> = text
        .lines()
        .flat_map(|l| parser.handle_line(l, true, now))
        .map(|ev| match ev {
            ArenaEvent::Begin { ts, .. } | ArenaEvent::Pick { ts, .. } => ts,
            _ => None,
        })
        .collect();
    assert_eq!(
        ts,
        vec![
            Some(LOCAL_0910 + 18 * HOUR),
            Some(LOCAL_0910 + 18 * HOUR + 60_000),
            Some(LOCAL_0910 + 21 * HOUR),
        ]
    );
}

fn rec(ts: i64, duration: Option<i64>, deck_name: Option<&str>) -> serde_json::Value {
    let mut v = serde_json::json!({
        "ts": ts,
        "sourceKey": "k-cr02b",
        "result": "WON",
        "turns": 9,
        "gameType": "GT_RANKED",
        "formatType": "FT_STANDARD",
    });
    if let Some(d) = duration {
        v["durationSec"] = serde_json::json!(d);
    }
    if let Some(n) = deck_name {
        v["deckName"] = serde_json::json!(n);
    }
    v
}

/// CR-02b（兜底）：追赶重放命中同 sourceKey 的已有记录时，`ts` / `durationSec`
/// 以原记录为准，追赶只补缺失字段——否则错时区的追赶 ts 会改写正确的实时 ts。
#[test]
fn replay_merge_keeps_original_ts_and_duration() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = match_store(dir.path());
    let t = LOCAL_0910 + 20 * HOUR;
    assert!(store.append_unique(&rec(t, Some(240), None)).expect("实时"));
    // 追赶重放：ts 偏了 20 s（仍在同局判定窗口内）、时长算错，但带来了卡组名
    assert!(!store
        .append_unique(&rec(t + 20_000, Some(0), Some("快攻贼")))
        .expect("追赶"));
    let list = store.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].ts, t, "ts 以原记录为准");
    assert_eq!(list[0].duration_sec, 240, "时长以原记录为准");
    assert_eq!(
        list[0].deck_name.as_deref(),
        Some("快攻贼"),
        "其余字段照旧由重放补齐"
    );

    // 原记录缺时长（落库口径为 0）：追赶补上
    let dir2 = tempfile::tempdir().expect("临时目录");
    let mut store2 = match_store(dir2.path());
    assert!(store2.append_unique(&rec(t, None, None)).expect("实时"));
    assert!(!store2
        .append_unique(&rec(t + 1_000, Some(230), None))
        .expect("追赶"));
    let list = store2.list();
    assert_eq!(list[0].ts, t);
    assert_eq!(list[0].duration_sec, 230, "缺失（0）由追赶补齐");
}

/// A1-01 ①（跨午夜）：炉石 09-09 23:00 启动（目录名日期 09-09），00:37 开打、00:41 结束。
/// 01:30 重启追赶：游标首行必须参照目录名的**完整时刻**（23:00 → 00:37 是回退 → 进一天），
/// 否则整局落到 09-09 00:41（比会话启动还早 22 h）→ 与实时差 24 h → 每次重启复制一条。
#[test]
fn utc8_catchup_after_midnight_session_start_keeps_the_day() {
    let lines = shift_lines(&real_power_lines(), -21 * HOUR);
    let tz = LocalOffset::fixed(OFFSET_MIN);
    let (live, replay, n) = live_then_catchup(
        "Logs/Hearthstone_2026_09_09_23_00_00",
        &tz,
        &lines,
        LOCAL_0910 + 42 * MINUTE,
        (LOCAL_0910 + 90 * MINUTE, LOCAL_0910 + 60 * MINUTE),
    );
    assert_eq!(
        live.ts,
        LOCAL_0910 + 41 * MINUTE + 38_948,
        "实时 ts = 本地 00:41:38"
    );
    assert_eq!(replay.ts - live.ts, 0, "追赶 ts 必须与实时同日");
    assert_eq!(n, 1, "不得复制战绩");
}

/// B1-07：美东用户 2026-03-08 00:30（EST）开炉石、10:00（EDT）打完一局后才启动 HearthMate。
/// 追赶游标必须在墙钟帧推进、出口逐条 `from_wall`；按「epoch 午夜 + 本地时刻」推进会晚 1 h。
#[test]
fn dst_spring_forward_catchup_matches_live() {
    // 2026-03-08 07:00Z = 02:00 EST → 03:00 EDT
    const DST_START: i64 = 1_772_953_200_000;
    let ny = LocalOffset::from_fn(|ms| if ms >= DST_START { -240 } else { -300 });
    // 2026-03-08 00:00Z
    const D0308: i64 = 1_772_928_000_000;
    // 真实对局 21:37:31 → 21:41:38 平移到本地 10:00:xx → 10:04:07（EDT = UTC-4）
    let lines = shift_lines(&real_power_lines(), -(11 * HOUR + 37 * MINUTE + 31_000));
    let end_local_tod = 10 * HOUR + 4 * MINUTE + 7_000;
    let live_now = D0308 + 4 * HOUR + end_local_tod + 60_000;
    let restart = (D0308 + 16 * HOUR, D0308 + 15 * HOUR);
    let (live, replay, n) = live_then_catchup(
        "Logs/Hearthstone_2026_03_08_00_30_00",
        &ny,
        &lines,
        live_now,
        restart,
    );
    assert_eq!(
        live.ts - live.ts % 1000,
        D0308 + 4 * HOUR + end_local_tod,
        "实时 ts = 本地 10:04:07 EDT = 14:04:07Z"
    );
    assert_eq!(replay.ts - live.ts, 0, "追赶 ts 跨夏令时不得偏 1 h");
    assert_eq!(n, 1);
}

/// A1-06 ①（Tracker 追赶，目录名无日期）：回落「mtime 所在的**本地**日」。
/// mtime 落在本地 00:00–08:00（UTC 还是前一天），两个时间帧才分得开。
#[test]
fn utc8_catchup_without_dir_date_folds_on_local_mtime_day() {
    // 真实对局平移到本地 05:00:xx → 05:04:07（09-10）
    let lines = shift_lines(&real_power_lines(), -(16 * HOUR + 37 * MINUTE + 31_000));
    let tz = LocalOffset::fixed(OFFSET_MIN);
    let (live, replay, n) = live_then_catchup(
        "Logs/NoDateHere",
        &tz,
        &lines,
        LOCAL_0910 + 5 * HOUR + 5 * MINUTE,
        (LOCAL_0910 + 7 * HOUR + 30 * MINUTE, LOCAL_0910 + 7 * HOUR),
    );
    assert_eq!(
        live.ts - live.ts % 1000,
        LOCAL_0910 + 5 * HOUR + 4 * MINUTE + 7_000
    );
    assert_eq!(replay.ts - live.ts, 0);
    assert_eq!(n, 1);
}

/// watcher 的预扫（`replay_power_stream` → `TickRollbackCounter::day_hint`）：
/// mtime 换进墙钟帧后锚死最后一行，按回退次数反推首行所在日。
fn tail_day_hint(
    lines: &[String],
    tz: &LocalOffset,
    mtime: i64,
) -> hm_core::log::time::CatchupDayHint {
    let mut c = TickRollbackCounter::new();
    for l in lines {
        c.push(log_time_ticks(l));
    }
    c.day_hint(tz.anchor_to_wall(mtime)).expect("有带时间的行")
}

/// 追赶一遍（可带 watcher 预扫的起始日），返回投出的战绩。
fn catchup_with_hint(
    session: &str,
    lines: &[String],
    now: i64,
    mtime: i64,
    hint: bool,
) -> Vec<MatchRecord> {
    let tz = LocalOffset::fixed(OFFSET_MIN);
    let sink: Sink = Arc::new(Mutex::new(Vec::new()));
    let mut t = tracker_in(session, tz.clone(), now, mtime, Arc::clone(&sink));
    if hint {
        t.set_catchup_day_hint(Some(tail_day_hint(lines, &tz, mtime)));
    }
    let mut parser = PowerLogParser::new();
    feed(&mut t, &mut parser, lines, true);
    t.finish_power_catchup();
    let out = sink
        .lock()
        .map(|v| v.iter().map(|(r, _)| r.clone()).collect())
        .unwrap_or_default();
    out
}

/// A1-01 ② / B1-08（跨多日）：炉石 09-08 09:00 启动一直开着，09-10 21:37 打了这局。
/// 目录名日期 + 首行参照都推不出「已过两天」（中间没有回退）；watcher 预扫回放区间、
/// 以 mtime 锚死最后一行，Tracker 首行才落在 09-10。
#[test]
fn utc8_multiday_session_catchup_uses_tail_anchor() {
    let lines = real_power_lines();
    let session = "Logs/Hearthstone_2026_09_08_09_00_00";
    let expect_end = LOCAL_0910 + 21 * HOUR + 41 * MINUTE + 38_948;
    let (now, mtime) = (LOCAL_0910 + 23 * HOUR + 30 * MINUTE, LOCAL_0910 + 23 * HOUR);
    let replay = catchup_with_hint(session, &lines, now, mtime, true);
    assert_eq!(replay.len(), 1);
    assert_eq!(replay[0].ts, expect_end, "尾锚：首行落在 09-10");
    // 没有预扫（旧口径）：从目录名日期起算，早整两天
    let stale = catchup_with_hint(session, &lines, now, mtime, false);
    assert_eq!(stale[0].ts - expect_end, -2 * DAY);
}

/// A1-01 ③：Power.log 超 64 MiB、回放窗口从会话中途（09-09 23:00 那局）起放。
/// 窗口首行不在会话首日，也不比目录名时刻回退；预扫数到 1 次回退（23:04 → 21:37），
/// 以 mtime（09-10 23:00）锚死最后一行 → 首行 = 09-09。两局都必须落在正确的日期。
#[test]
fn utc8_catchup_mid_file_window_uses_tail_anchor() {
    let real = real_power_lines();
    // 窗口第一局：同一份对局平移到 09-09 23:00:00 → 23:04:07
    let mut lines = shift_lines(&real, HOUR + 22 * MINUTE + 29_000);
    lines.extend(real);
    let session = "Logs/Hearthstone_2026_09_08_09_00_00";
    let (now, mtime) = (LOCAL_0910 + 23 * HOUR + 30 * MINUTE, LOCAL_0910 + 23 * HOUR);
    let replay = catchup_with_hint(session, &lines, now, mtime, true);
    let ts: Vec<i64> = replay.iter().map(|r| r.ts).collect();
    assert_eq!(
        ts,
        vec![
            LOCAL_0910 - DAY + 23 * HOUR + 4 * MINUTE + 7_948,
            LOCAL_0910 + 21 * HOUR + 41 * MINUTE + 38_948,
        ],
        "两局各在 09-09 23:04 与 09-10 21:41"
    );
    assert_ne!(replay[0].source_key, replay[1].source_key);
    // 旧口径：首行被放到目录名那天（09-08），两局都早一天
    let stale = catchup_with_hint(session, &lines, now, mtime, false);
    assert_eq!(stale[0].ts - ts[0], -DAY);
    assert_eq!(stale[1].ts - ts[1], -DAY);
}

/// A1-01 ③（兜底）/ 真机缺陷 #3（wp17 A-3）：`sourceKey` 完全相同（含会话键与 100 ns 精度的行时刻）时，
/// `append_unique` 不再看时刻——追赶游标错日（整日偏差）、被 Power.log 修改时间钳住、截断后写回按当天折日
/// （非整日偏差）都还是同一局，不复制战绩；时刻以原记录为准。
#[test]
fn same_source_key_tolerates_any_ts_offset() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = match_store(dir.path());
    let t = LOCAL_0910 + 21 * HOUR;
    assert!(store.append_unique(&rec(t, Some(240), None)).expect("实时"));
    for off in [
        -2 * DAY,
        -DAY + 25_000,
        DAY - 29_000,
        -HOUR,
        -DAY + 31_000,
        31 * DAY + 3 * HOUR + 17 * MINUTE,
    ] {
        assert!(
            !store
                .append_unique(&rec(t + off, Some(0), None))
                .expect("追赶"),
            "偏 {off} ms 仍是同一局"
        );
    }
    assert_eq!(store.len(), 1);
    assert_eq!(store.list()[0].ts, t, "ts 以原记录为准");
    // 同键但结果或回合不同：仍是另一局，按碰撞键分流
    let mut other = rec(t + HOUR, Some(0), None);
    other["turns"] = serde_json::json!(12);
    assert!(store.append_unique(&other).expect("回合不同"));
    let mut lost = rec(t, Some(0), None);
    lost["result"] = serde_json::json!("LOST");
    assert!(store.append_unique(&lost).expect("结果不同"));
    assert_eq!(store.len(), 3);
}

/// 真实对局之后同一会话里又开了一局（本地 22:30 开、22:40 时还没打完）。
fn second_game_lines() -> Vec<String> {
    [
        "D 22:30:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
        "D 22:30:00.0000000 GameState.DebugPrintPower() -     GameEntity EntityID=1",
        "D 22:30:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=GAME",
        "D 22:30:00.0000000 GameState.DebugPrintPower() -     Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]",
        "D 22:30:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=PLAYER",
        "D 22:30:00.0000000 GameState.DebugPrintPower() -     Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]",
        "D 22:30:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=PLAYER",
        "D 22:35:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=2",
        "D 22:40:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=3",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect()
}

/// A1-02（CR-07 残留）：回放读失败后从 `line_start` 整段重放。重放前必须
/// `restart_power_catchup()`——日期游标（单调水位停在失败点 22:40）与在途对局一起作废，
/// 否则同一局第二次投出的 ts 被钳到 22:40（与首轮差 ~58 分钟）→ `append_unique` 走碰撞键复制战绩。
#[test]
fn utc8_catchup_retry_restarts_the_day_cursor() {
    let mut lines = real_power_lines();
    lines.extend(second_game_lines());
    let (now, mtime) = (LOCAL_0910 + 23 * HOUR, LOCAL_0910 + 22 * HOUR + 41 * MINUTE);
    let sink: Sink = Arc::new(Mutex::new(Vec::new()));
    let mut t = tracker(now, mtime, Arc::clone(&sink));
    let mut parser = PowerLogParser::new();
    // 首轮：全部块都喂过，随后某块读失败
    feed(&mut t, &mut parser, &lines, true);
    // watcher 失败分支：`Engine::restart_power_catchup`（解析器 + Tracker 追赶状态）
    parser.reset();
    t.restart_power_catchup();
    feed(&mut t, &mut parser, &lines, true);
    t.finish_power_catchup();

    let recs: Vec<MatchRecord> = sink
        .lock()
        .map(|v| v.iter().map(|(r, _)| r.clone()).collect())
        .unwrap_or_default();
    assert_eq!(recs.len(), 2, "首轮与重放各投一次：{recs:?}");
    let expect_end = LOCAL_0910 + 21 * HOUR + 41 * MINUTE + 38_948;
    assert_eq!(recs[0].ts, expect_end);
    assert_eq!(recs[1].ts, expect_end, "重放 ts 不得被陈旧水位钳到失败点");
    assert_eq!(recs[1].duration_sec, recs[0].duration_sec);

    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = match_store(dir.path());
    for r in &recs {
        let _ = store
            .append_unique(&serde_json::to_value(r).expect("序列化"))
            .expect("落库");
    }
    assert_eq!(store.len(), 1, "同一局只落一条");
}

/// IR-A-01（A1-01 / B1-08 残留）：炉石常开不关，会话目录 09-09 19:00；09-09 20:00 打 A、
/// 次日 09-10 19:45 打 B，两局都被实时记过。09-10 20:20 重启追赶：B 的开局时刻比 A 的结束时刻
/// 早不到 1 h，游标判为「乱序」不进日；旧实现的单调水位跨局共用，把 B 整局钳到 A 的结束时刻
/// （20:04:07），与实时差 15 min——既不在 ±30 s 内、也不是整日倍数，A1-01 ③ 的 24 h 兜底接不住，
/// 每次重启复制一条 B。水位只在同一局内生效：B 的追赶 ts 与实时差 0 或整日倍数，落库合并。
/// 预扫尾锚（B1-08）同样判不出这次跨日，带不带预扫两种口径都要成立。
#[test]
fn utc8_catchup_next_day_game_is_not_clamped_to_previous_game_end() {
    let real = real_power_lines();
    let session = "Logs/Hearthstone_2026_09_09_19_00_00";
    let tz = LocalOffset::fixed(OFFSET_MIN);
    // 真实对局 21:37:31 → 21:41:38；A 平移到 09-09 20:00:00 → 20:04:07，B 到 09-10 19:45:00 → 19:49:07
    let game_a = shift_lines(&real, -(HOUR + 37 * MINUTE + 31_000));
    let game_b = shift_lines(&real, -(HOUR + 52 * MINUTE + 31_000));
    let now_a = LOCAL_0910 - DAY + 20 * HOUR + 5 * MINUTE;
    let now_b = LOCAL_0910 + 19 * HOUR + 50 * MINUTE;
    let live_a = run_in(session, tz.clone(), &game_a, false, now_a, now_a);
    let live_b = run_in(session, tz.clone(), &game_b, false, now_b, now_b);
    assert_eq!((live_a.len(), live_b.len()), (1, 1), "两局都被实时记过");
    let (live_a, live_b) = (live_a[0].0.clone(), live_b[0].0.clone());
    assert_eq!(live_a.ts, LOCAL_0910 - DAY + 20 * HOUR + 4 * MINUTE + 7_948);
    assert_eq!(live_b.ts, LOCAL_0910 + 19 * HOUR + 49 * MINUTE + 7_948);

    let mut lines = game_a;
    lines.extend(game_b);
    let (now, mtime) = (
        LOCAL_0910 + 20 * HOUR + 20 * MINUTE,
        LOCAL_0910 + 20 * HOUR + 15 * MINUTE,
    );
    for hint in [true, false] {
        let replay = catchup_with_hint(session, &lines, now, mtime, hint);
        assert_eq!(replay.len(), 2, "hint={hint}：两局各重放一条");
        assert_eq!(replay[0].source_key, live_a.source_key);
        assert_eq!(replay[1].source_key, live_b.source_key);
        for (live, rep) in [(&live_a, &replay[0]), (&live_b, &replay[1])] {
            let diff = rep.ts - live.ts;
            assert_eq!(
                diff.rem_euclid(DAY),
                0,
                "hint={hint}：追赶 ts 与实时差 {diff} ms，不是 0 或整日倍数"
            );
        }
        assert!(
            replay[1].duration_sec > 0,
            "hint={hint}：B 的开局 / 结算不得被钳成同一时刻"
        );

        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = match_store(dir.path());
        for live in [&live_a, &live_b] {
            assert!(store
                .append_unique(&serde_json::to_value(live).expect("序列化"))
                .expect("实时落库"));
        }
        for rep in &replay {
            assert!(
                !store
                    .append_unique(&serde_json::to_value(rep).expect("序列化"))
                    .expect("追赶落库"),
                "hint={hint}：追赶重放必须命中已有记录"
            );
        }
        assert_eq!(store.len(), 2, "hint={hint}：不得复制战绩");
    }
}

/// 竞技场追赶：喂一份 Arena.log（`catchup = true`），返回各事件的 ts。
fn arena_catchup_ts(session: &str, text: &str, mtime: i64, now: i64) -> Vec<Option<i64>> {
    let start = hm_core::log::arena::parse_hearthstone_session_dir_start_ms(session);
    let tod = start.rem_euclid(24 * HOUR);
    let mut parser = ArenaLogParser::new().with_local_offset(LocalOffset::fixed(OFFSET_MIN));
    parser.reset_with_anchor(Some(SessionAnchor {
        session_start_ms: start,
        session_anchor_ms: mtime,
        scan: hm_core::log::arena::scan_catchup_day_rollbacks(text, tod),
    }));
    text.lines()
        .flat_map(|l| parser.handle_line(l, true, now))
        .map(|ev| match ev {
            ArenaEvent::Begin { ts, .. } | ArenaEvent::Pick { ts, .. } => ts,
            _ => None,
        })
        .collect()
}

/// A1-06 ①（竞技场追赶 + 多日回退 + mtime 落在本地 00:00–08:00）：P2-13 的文件尾对齐必须
/// 在墙钟帧里折 mtime（arena.rs `prepare_catchup_alignment`）。本地 09-10 06:40 = 09-09 22:40Z：
/// 按 UTC 折日锚点就早一天，对齐不生效，首轮落到目录名那天（09-08）。
#[test]
fn utc8_arena_catchup_aligns_on_local_mtime_day() {
    // 炉石 09-08 09:00 启动；09-09 10:00 开轮、11:00 抽牌，09-10 06:30 再开一轮
    let text = "D 10:00:00.0000000 DraftManager.OnBegin - draft deck with ID 111\n\
                D 11:00:00.0000000 Client chooses: 火球术 (CS2_029)\n\
                D 06:30:00.0000000 DraftManager.OnBegin - draft deck with ID 222\n";
    let mtime = LOCAL_0910 + 6 * HOUR + 40 * MINUTE;
    let ts = arena_catchup_ts("Hearthstone_2026_09_08_09_00_00", text, mtime, mtime + HOUR);
    assert_eq!(
        ts,
        vec![
            Some(LOCAL_0910 - DAY + 10 * HOUR),
            Some(LOCAL_0910 - DAY + 11 * HOUR),
            Some(LOCAL_0910 + 6 * HOUR + 30 * MINUTE),
        ]
    );
}

/// A1-06 ①（竞技场追赶，目录名无日期）：回落 mtime 单次回卷，锚点必须先换进墙钟帧
/// （arena.rs `resolve_line_wall` 的 `anchor_to_wall(session_anchor_ms)`）。
#[test]
fn utc8_arena_catchup_without_dir_date_folds_on_local_mtime() {
    let text = "D 06:00:00.0000000 DraftManager.OnBegin - draft deck with ID 333\n\
                D 06:10:00.0000000 Client chooses: 火球术 (CS2_029)\n";
    // 本地 09-10 06:20 = 09-09 22:20Z
    let mtime = LOCAL_0910 + 6 * HOUR + 20 * MINUTE;
    let ts = arena_catchup_ts("NoDateHere", text, mtime, mtime + HOUR);
    assert_eq!(
        ts,
        vec![
            Some(LOCAL_0910 + 6 * HOUR),
            Some(LOCAL_0910 + 6 * HOUR + 10 * MINUTE),
        ]
    );
}
