//! 时区族回归（CR-01 / CR-02）：固定 UTC+8（+480 分钟）偏移下，
//! 「解析器 / Tracker 产出的时间戳」与「数据层按时间窗归档 / 去重」必须同钟。
//!
//! 金标与 CI 钉死 `TZ=UTC`，这两条在 UTC 下天然成立、在 UTC+8 下曾整体偏 8 / 16 h，
//! 所以只能用注入偏移的端到端用例看住。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hm_core::cards_db::{BgMinionPool, CardData, CardPoolFormat, CardsDb, RelatedGroups};
use hm_core::log::arena::{ArenaEvent, ArenaLogParser, SessionAnchor};
use hm_core::log::power::PowerLogParser;
use hm_core::log::time::LocalOffset;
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

/// 空卡库：本文件只看时间戳与去重，不看卡面。
#[derive(Debug, Default)]
struct NoCards;

impl CardsDb for NoCards {
    fn get(&self, _card_id: &str) -> Option<&CardData> {
        None
    }
    fn get_by_alias(&self, _card_id: &str) -> Option<&CardData> {
        None
    }
    fn get_by_dbf(&self, _dbf_id: i64) -> Option<&CardData> {
        None
    }
    fn related_groups_of(&self, _card_id: &str) -> RelatedGroups {
        RelatedGroups::default()
    }
    fn secrets_of_class(&self, _class: &str, _format: CardPoolFormat) -> Vec<CardData> {
        Vec::new()
    }
    fn collectible_pool(
        &self,
        _filter: &hm_core::rules::gen_pool::GenPoolFilter,
        _format: CardPoolFormat,
        _klass: Option<&str>,
    ) -> Vec<CardData> {
        Vec::new()
    }
    fn class_of(&self, _card_id: &str) -> Option<String> {
        None
    }
    fn is_dark_gift(&self, _card_id: &str) -> bool {
        false
    }
    fn pool_looks_like_dark_gifts(&self, _ids: &[&str]) -> bool {
        false
    }
    fn special_pool_key(&self, _ids: &[&str]) -> Option<String> {
        None
    }
    fn is_standard_set(&self, _set: &str) -> bool {
        true
    }
    fn bg_minions_by_tier(&self) -> BgMinionPool {
        BgMinionPool::default()
    }
}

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

/// 按生产装配起一个 Tracker：会话键、本地偏移、墙钟、`Power.log` mtime 全部注入。
fn tracker(now: i64, mtime: i64, sink: Arc<Mutex<Vec<(MatchRecord, bool)>>>) -> Tracker {
    let mut t = Tracker::new(Box::new(NoCards)).with_now(Box::new(move || now));
    t.local_offset = LocalOffset::fixed(OFFSET_MIN);
    t.log_anchor = Box::new(move |_| mtime);
    t.on_match = Box::new(move |rec, catchup| {
        if let Ok(mut v) = sink.lock() {
            v.push((rec, catchup));
        }
    });
    t.reset_session(SESSION);
    t
}

/// 同一组 Power 行喂一遍（逐批，与 watcher 的 64 KiB 块同构），返回投出的战绩。
fn run(lines: &[String], catchup: bool, now: i64, mtime: i64) -> Vec<(MatchRecord, bool)> {
    let sink = Arc::new(Mutex::new(Vec::new()));
    let mut t = tracker(now, mtime, Arc::clone(&sink));
    let mut parser = PowerLogParser::new();
    for chunk in lines.chunks(500) {
        let mut events = Vec::new();
        for line in chunk {
            parser.handle_line_into(line, &mut events);
        }
        t.feed_power_events(&events, catchup, false);
    }
    if catchup {
        t.finish_power_catchup();
    }
    let out = sink.lock().map(|v| v.clone()).unwrap_or_default();
    out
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

/// 把 hm-core 的竞技场事件接到 store（与 `hm-app::stores::data_arena_event` 同一张表的子集）。
fn apply(store: &mut ArenaStore, ev: &ArenaEvent) {
    match ev {
        ArenaEvent::Begin { run_key, ts } => {
            store.begin_run(run_key.as_deref(), *ts, false);
        }
        ArenaEvent::Pick { card_id, name, ts } => store.add_pick(card_id, name, *ts),
        ArenaEvent::Hero {
            hero_card_id, ts, ..
        } => store.set_hero(hero_card_id, false, *ts),
        _ => {}
    }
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
