//! `fixtures/golden/arena/<case>/` 的逐字段对拍（W1-stores）。
//!
//! 每个 case 由 TS 侧 `npm run dump-golden`（`goldenDomains.ts` 的 `dumpArena`）产出：
//!
//! ```text
//! Arena.log   CRLF 连接的行序列（喂进 ArenaLogParser + ArenaStore）
//! Decks.log?  只随 case 一并落盘，**不参与**本 case 的重放（TS 侧同样没喂）
//! runs.json   { runs, current, draftMode, issues, nowMs }，轮次 id 已归一为 run-N
//! ```
//!
//! 三处必须与导出器对齐的口径：
//!
//! - **不传会话目录**：TS 侧 `feedArenaLog` 刻意 `parser.reset()` 不带目录——
//!   带了就会去 `stat(Arena.log).mtimeMs` 当锚点，而 mtime 随每次 clone / checkout 变，
//!   金标会跟着变。这里同样 `reset()` 不带锚点、逐行 `catchup = false`，只走实时锚。
//! - **墙钟钉死**：`GOLDEN_NOW_MS = Date.UTC(2026, 8, 19, 12)`，且 `TZ=UTC`。
//! - **轮次 id 归一**：`arenaStore.newId()` 是时钟 + 随机，Rust 侧也自有一套，
//!   逐字节对拍这个字段毫无意义。按时间序换成 `run-<序号>`，
//!   并**递归替换整棵 JSON 里出现的同一串**（`current.id` 等交叉引用跟着换）。
//!
//! # 走生产链路（EN-13a）
//!
//! 解析器是生产的 [`hm_core::log::arena::ArenaLogParser`]（曾经是 hm-golden 自带的
//! `MiniArenaLogParser`，生产解析器因此零金标覆盖）。事件经 [`to_data_event`] 折成
//! hm-data 的输入事件——它与 `hm_app::stores::data_arena_event` 逐变体等价（hm-golden
//! 不依赖 hm-app：那会把 tauri 整棵树拖进每次 `cargo test -p hm-golden`），
//! 再交给生产的 [`replay_arena_events`]。

use std::path::Path;

use hm_core::log::arena::{ArenaEvent as CoreArenaEvent, ArenaLogParser};
use hm_core::log::time::LocalOffset;
use hm_data::arena::{replay_arena_events, ArenaEvent, ArenaStore, ArenaStoreOptions};
use hm_data::clock::Clock;
use serde_json::{json, Map, Value};

const GOLDEN_NOW_MS: i64 = 1_789_819_200_000; // Date.UTC(2026, 8, 19, 12)

fn cases_dir() -> std::path::PathBuf {
    hm_golden::golden_root().join("arena")
}

/// `normalizeIssues`（TS `goldenDomains.ts`）：剥掉墙钟 `ts`，`backup` 归一为 `hasBackup`。
fn normalize_issues(store: &ArenaStore) -> Value {
    Value::Array(
        store
            .issues()
            .iter()
            .map(|issue| {
                let mut obj = serde_json::to_value(issue)
                    .ok()
                    .and_then(|v| v.as_object().cloned())
                    .unwrap_or_default();
                obj.remove("ts");
                if obj.remove("backup").is_some() {
                    obj.insert("hasBackup".into(), json!(true));
                }
                Value::Object(obj)
            })
            .collect(),
    )
}

/// `normalizeArenaRunIds`（TS `goldenPower.ts`）：按时间序把每个 id 换成 `run-<序号>`，
/// 递归替换整棵 JSON 里出现的同一串。
fn normalize_run_ids(value: &Value, ids: &[String]) -> Value {
    let mut map: Map<String, Value> = Map::new();
    for (i, id) in ids.iter().enumerate() {
        if !id.is_empty() && !map.contains_key(id) {
            map.insert(id.clone(), json!(format!("run-{i}")));
        }
    }
    fn walk(node: &Value, map: &Map<String, Value>) -> Value {
        match node {
            Value::String(s) => map.get(s).cloned().unwrap_or_else(|| node.clone()),
            Value::Array(items) => Value::Array(items.iter().map(|v| walk(v, map)).collect()),
            Value::Object(obj) => {
                Value::Object(obj.iter().map(|(k, v)| (k.clone(), walk(v, map))).collect())
            }
            other => other.clone(),
        }
    }
    walk(value, &map)
}

/// 读回 CRLF 日志的行序列（导出器写的是 `lines.join('\r\n') + '\r\n'`）。
fn read_log_lines(file: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(file).expect("读 Arena.log");
    text.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// `hm_core` 的解析器事件 → `hm_data` 的 store 输入事件。
///
/// 与 `hm_app::stores::data_arena_event` 逐变体等价：字段一一对应，唯一的折叠是
/// `Hero.snapshot`（`Option<bool>` → `bool`，缺省 false）。**穷举 match、不写通配臂**，
/// 解析器加变体时这里编译不过，逼着同步两处。
fn to_data_event(event: &CoreArenaEvent) -> ArenaEvent {
    match event {
        CoreArenaEvent::Begin { run_key, ts } => ArenaEvent::Begin {
            run_key: run_key.clone(),
            ts: *ts,
        },
        CoreArenaEvent::RedraftBegin { ts } => ArenaEvent::RedraftBegin { ts: *ts },
        CoreArenaEvent::Hero {
            hero_card_id,
            snapshot,
            ts,
        } => ArenaEvent::Hero {
            hero_card_id: hero_card_id.clone(),
            snapshot: snapshot.unwrap_or(false),
            ts: *ts,
        },
        CoreArenaEvent::Pick { card_id, name, ts } => ArenaEvent::Pick {
            card_id: card_id.clone(),
            name: name.clone(),
            ts: *ts,
        },
        CoreArenaEvent::ContainsBegin {
            run_key,
            related_run_key,
            ts,
        } => ArenaEvent::ContainsBegin {
            run_key: run_key.clone(),
            related_run_key: related_run_key.clone(),
            ts: *ts,
        },
        CoreArenaEvent::Contains { card_id, ts } => ArenaEvent::Contains {
            card_id: card_id.clone(),
            ts: *ts,
        },
        CoreArenaEvent::Mode { mode, ts } => ArenaEvent::Mode {
            mode: mode.clone(),
            ts: *ts,
        },
    }
}

/// 生产解析器、实时口径（`reset()` 不带锚点，逐行 `catchup = false`，墙钟 `now_ms`）。
fn parse_live(lines: &[String], tz: LocalOffset, now_ms: i64) -> Vec<ArenaEvent> {
    let mut parser = ArenaLogParser::new().with_local_offset(tz);
    parser.reset();
    lines
        .iter()
        .flat_map(|line| parser.handle_line(line, false, now_ms))
        .map(|ev| to_data_event(&ev))
        .collect()
}

fn case_events(case: &Path) -> Vec<ArenaEvent> {
    let lines = read_log_lines(&case.join("Arena.log"));
    parse_live(&lines, LocalOffset::utc(), GOLDEN_NOW_MS)
}

fn replay_case(case: &Path) -> Value {
    replay_events(&case_events(case), GOLDEN_NOW_MS)
}

/// 事件 → store（repair 口径的 `replay_arena_events`）→ 金标形状的 JSON。
fn replay_events(events: &[ArenaEvent], now_ms: i64) -> Value {
    let work = tempfile::tempdir().expect("建临时工作目录");
    let mut store = ArenaStore::open(
        &work.path().join("arena.json"),
        ArenaStoreOptions {
            // 导出器传 persistDebounceMs: 0 —— 每次改动立即落盘
            persist_debounce_ms: 0,
            clock: Clock::Fixed(now_ms),
            rarity_of: None,
        },
    );
    // TS 的 feedArenaLog 是实时口径（begin 不 resetPicks），末尾补一次 finishContains
    replay_arena_events(&mut store, events, false);

    let runs = store.list().to_vec();
    let ids: Vec<String> = runs.iter().map(|r| r.id.clone()).collect();
    let payload = json!({
        "runs": runs,
        "current": store.current().map_or(Value::Null, |r| serde_json::to_value(r).unwrap_or(Value::Null)),
        "draftMode": store.draft_mode().map_or(Value::Null, |m| json!(m)),
        "issues": normalize_issues(&store),
        "nowMs": now_ms,
    });
    normalize_run_ids(&payload, &ids)
}

#[test]
fn arena_cases_match_ts_golden() {
    let dir = cases_dir();
    assert!(
        dir.is_dir(),
        "金标缺 {}（先跑 `npm run dump-golden`）",
        dir.display()
    );
    let mut entries: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
        .expect("读 fixtures/golden/arena 失败")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    entries.sort();
    assert_eq!(entries.len(), 5, "arena 金标应有 5 组");
    let mut failures = Vec::new();
    for case in &entries {
        let name = case
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let expected: Value = serde_json::from_str(
            &std::fs::read_to_string(case.join("runs.json")).expect("读 runs.json"),
        )
        .expect("解析 runs.json");
        let actual = replay_case(case);
        if !hm_golden::json_eq_canonical(&actual, &expected) {
            let diff = hm_golden::first_diff(&actual, &expected)
                .unwrap_or_else(|| "(找不到具体差异点)".to_string());
            failures.push(format!("{name}: {diff}"));
        }
    }
    assert!(
        failures.is_empty(),
        "arena 金标不通过（{}/{}）：\n{}",
        failures.len(),
        entries.len(),
        failures.join("\n")
    );
}

#[test]
fn arena_cases_have_required_files() {
    let dir = cases_dir();
    assert!(dir.is_dir(), "金标缺 {}", dir.display());
    for entry in std::fs::read_dir(&dir).expect("读目录").flatten() {
        let case = entry.path();
        if !case.is_dir() {
            continue;
        }
        for file in ["Arena.log", "runs.json"] {
            assert!(case.join(file).is_file(), "{} 缺 {file}", case.display());
        }
    }
}

/// 重放两遍同一份日志不得把选择叠成两份——一次性修复（`arenaRepair`）正是这么用的。
///
/// 这条不在 TS 金标里（导出器只喂一遍），但它是 `reset_picks` 存在的理由，
/// 用真实 case 验一次比造合成数据可信。
#[test]
fn repeated_repair_replay_is_idempotent() {
    let case = cases_dir().join("real-fixture-arena-log");
    assert!(case.is_dir(), "金标缺 {}", case.display());
    let work = tempfile::tempdir().expect("建临时工作目录");
    let events = case_events(&case);
    let mut store = ArenaStore::open(
        &work.path().join("arena.json"),
        ArenaStoreOptions {
            persist_debounce_ms: 0,
            clock: Clock::Fixed(GOLDEN_NOW_MS),
            rarity_of: None,
        },
    );
    replay_arena_events(&mut store, &events, true);
    let first: Vec<_> = store.list().to_vec();
    replay_arena_events(&mut store, &events, true);
    assert_eq!(store.list().len(), first.len(), "重放不得多出轮次");
    assert_eq!(
        store.list()[0].picks.len(),
        first[0].picks.len(),
        "重放不得把同一次选择叠成两份"
    );
    assert_eq!(store.list()[0].deck, first[0].deck);
}

/// 原 `MiniArenaLogParser` 的单测挪到生产解析器上：实时锚刚过正午，23:50 的行属于前一天。
#[test]
fn live_line_after_rollback_window_lands_on_previous_day() {
    let lines = vec!["D 23:50:00.0000000 DraftManager.OnBegin()".to_string()];
    let events = parse_live(&lines, LocalOffset::utc(), GOLDEN_NOW_MS);
    match events.as_slice() {
        [ArenaEvent::Begin { ts, .. }] => assert_eq!(*ts, Some(1_789_775_400_000)),
        other => panic!("应是单个 begin 事件：{other:?}"),
    }
}

/* ───────────────────────── EN-13b：时区变体 ───────────────────────── */

/// 注入的本地偏移（UTC+8）。
const TZ_OFFSET_MIN: i32 = 480;
const TZ_OFFSET_MS: i64 = TZ_OFFSET_MIN as i64 * 60_000;

fn event_ts(ev: &ArenaEvent) -> Option<i64> {
    match ev {
        ArenaEvent::Begin { ts, .. }
        | ArenaEvent::RedraftBegin { ts }
        | ArenaEvent::Hero { ts, .. }
        | ArenaEvent::Pick { ts, .. }
        | ArenaEvent::ContainsBegin { ts, .. }
        | ArenaEvent::Contains { ts, .. }
        | ArenaEvent::Mode { ts, .. } => *ts,
    }
}

fn with_ts(ev: &ArenaEvent, value: Option<i64>) -> ArenaEvent {
    let mut out = ev.clone();
    match &mut out {
        ArenaEvent::Begin { ts, .. }
        | ArenaEvent::RedraftBegin { ts }
        | ArenaEvent::Hero { ts, .. }
        | ArenaEvent::Pick { ts, .. }
        | ArenaEvent::ContainsBegin { ts, .. }
        | ArenaEvent::Contains { ts, .. }
        | ArenaEvent::Mode { ts, .. } => *ts = value,
    }
    out
}

/// 把金标形状 JSON 里的 epoch 字段（`runs[].startTs` / `current.startTs` / `nowMs`）平移。
fn shift_epoch_fields(value: &Value, delta: i64) -> Value {
    match value {
        Value::Object(obj) => Value::Object(
            obj.iter()
                .map(|(k, v)| {
                    let v = match (k.as_str(), v.as_i64()) {
                        ("startTs" | "nowMs", Some(n)) => json!(n + delta),
                        _ => shift_epoch_fields(v, delta),
                    };
                    (k.clone(), v)
                })
                .collect(),
        ),
        Value::Array(items) => {
            Value::Array(items.iter().map(|v| shift_epoch_fields(v, delta)).collect())
        }
        other => other.clone(),
    }
}

/// EN-13b：五个竞技场 case（含真实 `Arena.log`）在 UTC+8 下重放。
///
/// 口径是「**同一墙钟时刻**」：UTC+8 这一轮的墙钟取 `GOLDEN_NOW_MS − 8h`，两轮的本地
/// 墙钟读数相同，跨午夜回卷 / 单调钳制走同一条分支。于是
///
/// 1. 逐事件：除 `ts` 外逐字相等，`ts` 恰好早 8 h（有 ts 的事件一条不漏）；
/// 2. store：轮次表（去重、合并、重抽、牌集）逐字相等，`startTs` 恰好早 8 h。
///
/// 偏移在任何一处被漏乘、按 UTC 折日（CR-01 那一族）都会让差值不再恰好 8 h。
#[test]
fn arena_tz_variant_shifts_ts_by_offset() {
    let mut entries: Vec<std::path::PathBuf> = std::fs::read_dir(cases_dir())
        .expect("读 fixtures/golden/arena 失败")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    entries.sort();
    assert_eq!(entries.len(), 5, "arena 金标应有 5 组");
    let mut stamped = 0usize;
    for case in &entries {
        let name = case
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let lines = read_log_lines(&case.join("Arena.log"));
        let utc = parse_live(&lines, LocalOffset::utc(), GOLDEN_NOW_MS);
        let tz_now = GOLDEN_NOW_MS - TZ_OFFSET_MS;
        let tz = parse_live(&lines, LocalOffset::fixed(TZ_OFFSET_MIN), tz_now);
        assert_eq!(utc.len(), tz.len(), "{name}: 事件条数");
        for (i, (a, b)) in utc.iter().zip(&tz).enumerate() {
            let want = event_ts(a).map(|t| t - TZ_OFFSET_MS);
            assert_eq!(event_ts(b), want, "{name}#{i}: ts 应恰好早 8 h");
            assert_eq!(&with_ts(b, event_ts(a)), a, "{name}#{i}: ts 之外的字段");
            stamped += usize::from(want.is_some());
        }
        let store_utc = replay_events(&utc, GOLDEN_NOW_MS);
        let store_tz = replay_events(&tz, tz_now);
        let back = shift_epoch_fields(&store_tz, TZ_OFFSET_MS);
        if !hm_golden::json_eq_canonical(&back, &store_utc) {
            panic!(
                "{name}: UTC+8 轮次表平移 8 h 后与 UTC 不等：{}",
                hm_golden::first_diff(&back, &store_utc).unwrap_or_default()
            );
        }
        // UTC 这一轮本身就是金标（防止两边一起错）
        let expected: Value = serde_json::from_str(
            &std::fs::read_to_string(case.join("runs.json")).expect("读 runs.json"),
        )
        .expect("解析 runs.json");
        assert!(
            hm_golden::json_eq_canonical(&store_utc, &expected),
            "{name}: UTC 轮次表与金标不等"
        );
    }
    assert!(stamped >= 50, "带 ts 的事件只有 {stamped} 条，扫描面塌了");
}
