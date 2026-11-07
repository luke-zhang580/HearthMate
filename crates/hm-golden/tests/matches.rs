//! `fixtures/golden/matches/<case>/` 的逐字段对拍。
//!
//! 每个 case 初版由归档前的 TS 导出器（`archive/electron-ts:src/main/tools/goldenDomains.ts` 的
//! `dumpMatches`）产出：
//!
//! ```text
//! snapshot.json    原样写进临时目录的 matches.json（可能是半截 JSON / 元素级损坏）
//! wal.jsonl        原样写进 matches.json.wal（每帧前置换行；含坏尾用例）
//! archive.jsonl?   原样写进 matches.archive.jsonl（等价于 appendMatchArchive 首批的产物）
//! expected.json    TS 版 MatchStore 重放后的 list / page / summary / issues
//! ```
//!
//! 对拍口径与 `docs/rust/00-架构与阶段.md` §2.3 一致：canonical JSON 相等
//! （`1` 与 `1.0` 同值，浮点允许 1e-9 末位差）。
//!
//! 两处必须钉住的环境量，否则金标不可复现：
//!
//! - **时区**：导出器钉 `TZ=UTC`（`matchMonthKey` / CSV 都按本地日历算），
//!   这里对应 [`hm_data::clock::LocalTz::Fixed(0)`]；
//! - **墙钟**：`issues()` 的 `ts` 与 `.corrupt-<ts>` 文件名在导出时被归一化掉，
//!   这里同样只比结构性字段。

use std::path::Path;

use hm_data::clock::{Clock, LocalTz};
use hm_data::matches::store::MatchListQuery;
use hm_data::matches::{MatchFilter, MatchStore, MatchStoreOptions};
use serde_json::{json, Value};

const GOLDEN_NOW_MS: i64 = 1_789_819_200_000; // Date.UTC(2026, 8, 19, 12)

fn cases_dir() -> std::path::PathBuf {
    hm_golden::golden_root().join("matches")
}

/// `normalizeIssues`（TS `goldenDomains.ts`）：剥掉墙钟 `ts`，把 `backup` 归一为 `hasBackup`。
fn normalize_issues(store: &MatchStore) -> Value {
    let rows: Vec<Value> = store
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
        .collect();
    Value::Array(rows)
}

fn to_value<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("序列化金标产物失败")
}

/// 列表 IPC（`page_view`）的一页，按行键回查整条，还原 TS `page()` 的 `{records, total, archived?}`。
fn page(store: &mut MatchStore, offset: i64, limit: i64, include_archived: bool) -> Value {
    let reply = store.page_view(MatchListQuery {
        offset,
        limit,
        include_archived,
        ..MatchListQuery::default()
    });
    let records: Vec<Value> = reply
        .records
        .iter()
        .map(|row| {
            let record = store
                .find_record(&row.record_key, include_archived)
                .expect("分页行的键能查回整条");
            to_value(&record)
        })
        .collect();
    let mut out = json!({ "records": records, "total": reply.total });
    if let Some(archived) = reply.archived {
        out["archived"] = json!(archived);
    }
    out
}

/// 按 TS `dumpMatches` 的查询清单重放一个 case。
fn replay_case(case: &Path) -> Value {
    let work = tempfile::tempdir().expect("建临时工作目录");
    let file = work.path().join("matches.json");
    // 原样落盘：坏 JSON / 坏 WAL 尾都要原封不动地喂给 Rust 实现
    std::fs::copy(case.join("snapshot.json"), &file).expect("复制 snapshot.json");
    let wal = std::fs::read(case.join("wal.jsonl")).expect("读 wal.jsonl");
    if !wal.is_empty() {
        std::fs::write(work.path().join("matches.json.wal"), &wal).expect("写 WAL");
    }
    let archive_src = case.join("archive.jsonl");
    if archive_src.is_file() {
        std::fs::copy(archive_src, work.path().join("matches.archive.jsonl"))
            .expect("复制 archive.jsonl");
    }

    let mut store = MatchStore::open(
        &file,
        MatchStoreOptions {
            clock: Clock::Fixed(GOLDEN_NOW_MS),
            tz: LocalTz::Fixed(0),
            ..MatchStoreOptions::default()
        },
    );
    let ranked = MatchFilter {
        game_type: Some("GT_RANKED".to_string()),
        ..MatchFilter::default()
    };
    json!({
        "list": to_value(&store.list()),
        "total": store.len(),
        "archivedCount": store.archived_count(),
        "archiveIndex": to_value(&store.archive_index()),
        "archiveMonths": to_value(&store.archive_months()),
        "page_0_2": page(&mut store, 0, 2, false),
        "page_1_2": page(&mut store, 1, 2, false),
        "page_all_with_archive": page(&mut store, 0, 50, true),
        "summary": to_value(&store.summary(None, false)),
        "summary_ranked": to_value(&store.summary(Some(&ranked), false)),
        "summary_with_archive": to_value(&store.summary(None, true)),
        "issues": normalize_issues(&store),
    })
}

#[test]
fn matches_cases_match_ts_golden() {
    let dir = cases_dir();
    assert!(
        dir.is_dir(),
        "金标缺 {}（fixtures/golden 随仓库入库，缺失说明检出不完整）",
        dir.display()
    );
    let mut entries: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
        .expect("读 fixtures/golden/matches 失败")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    entries.sort();
    assert_eq!(
        entries.len(),
        7,
        "matches 金标应有 7 组（含损坏快照 / WAL 坏尾 / 含归档）"
    );
    let mut failures = Vec::new();
    for case in &entries {
        let name = case
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let expected: Value = serde_json::from_str(
            &std::fs::read_to_string(case.join("expected.json")).expect("读 expected.json"),
        )
        .expect("解析 expected.json");
        let actual = replay_case(case);
        if !hm_golden::json_eq_canonical(&actual, &expected) {
            let diff = hm_golden::first_diff(&actual, &expected)
                .unwrap_or_else(|| "(找不到具体差异点)".to_string());
            failures.push(format!("{name}: {diff}"));
        }
    }
    assert!(
        failures.is_empty(),
        "matches 金标不通过（{}/{}）：\n{}",
        failures.len(),
        entries.len(),
        failures.join("\n")
    );
}

/// 每个 case 的夹具文件齐全（缺哪一档就说明夹具漏了一类）。
#[test]
fn matches_cases_have_required_files() {
    let dir = cases_dir();
    assert!(dir.is_dir(), "金标缺 {}", dir.display());
    for entry in std::fs::read_dir(&dir).expect("读目录").flatten() {
        let case = entry.path();
        if !case.is_dir() {
            continue;
        }
        for file in ["snapshot.json", "wal.jsonl", "expected.json"] {
            assert!(case.join(file).is_file(), "{} 缺 {file}", case.display());
        }
    }
}
