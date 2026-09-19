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
//!   金标会跟着变。这里的 [`MiniArenaLogParser`] 同样只走实时锚。
//! - **墙钟钉死**：`GOLDEN_NOW_MS = Date.UTC(2026, 8, 19, 12)`，且 `TZ=UTC`。
//! - **轮次 id 归一**：`arenaStore.newId()` 是时钟 + 随机，Rust 侧也自有一套，
//!   逐字节对拍这个字段毫无意义。按时间序换成 `run-<序号>`，
//!   并**递归替换整棵 JSON 里出现的同一串**（`current.id` 等交叉引用跟着换）。
//!
//! 解析器是 hm-golden 自带的最小实现（见 [`hm_golden::arena_log`] 的模块文档）：
//! `hm_data::arena` 里一行解析代码都没有，波次 2 换成 `hm_core::log::arena` 即可。

use std::path::Path;

use hm_data::arena::{replay_arena_events, ArenaStore, ArenaStoreOptions};
use hm_data::clock::Clock;
use hm_golden::arena_log::MiniArenaLogParser;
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

fn replay_case(case: &Path) -> Value {
    let work = tempfile::tempdir().expect("建临时工作目录");
    let lines = read_log_lines(&case.join("Arena.log"));
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let events = MiniArenaLogParser::parse(GOLDEN_NOW_MS, &refs);

    let mut store = ArenaStore::open(
        &work.path().join("arena.json"),
        ArenaStoreOptions {
            // 导出器传 persistDebounceMs: 0 —— 每次改动立即落盘
            persist_debounce_ms: 0,
            clock: Clock::Fixed(GOLDEN_NOW_MS),
            rarity_of: None,
        },
    );
    // TS 的 feedArenaLog 是实时口径（begin 不 resetPicks），末尾补一次 finishContains
    replay_arena_events(&mut store, &events, false);

    let runs = store.list().to_vec();
    let ids: Vec<String> = runs.iter().map(|r| r.id.clone()).collect();
    let payload = json!({
        "runs": runs,
        "current": store.current().map_or(Value::Null, |r| serde_json::to_value(r).unwrap_or(Value::Null)),
        "draftMode": store.draft_mode().map_or(Value::Null, |m| json!(m)),
        "issues": normalize_issues(&store),
        "nowMs": GOLDEN_NOW_MS,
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
    let lines = read_log_lines(&case.join("Arena.log"));
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let events = MiniArenaLogParser::parse(GOLDEN_NOW_MS, &refs);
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
