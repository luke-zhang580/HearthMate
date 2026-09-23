//! 时间锚金标对拍：`fixtures/golden/time/vectors.json` ←→ `hm_core::log::time`。
//!
//! 金标导出进程钉死 `TZ=UTC`（`fixtures/golden/README.md`），Rust 侧按 UTC 折日，
//! 两边逐位可比。
//!
//! **本文件不覆盖本地时区**（A1-09）：这里只锁 UTC 口径的纯函数，回退任何一处墙钟换帧
//! 都照样全绿。时区族（CR-01～03、A1-01）的守护在 `hm-data/tests/tz_catchup.rs`、
//! `tracker_vm.rs` 的 UTC+8 变体与 `hm-app/tests/replay_e2e.rs` 的 `Fixed(480)` 用例。

use hm_core::log::time::{
    anchored_log_time_ms, day_start_ms, line_time_of_day_ms, log_time_of_day_ms, log_time_ticks,
    session_day_start_ms, LocalOffset, LogDayCursor,
};
use serde_json::Value;

fn vectors() -> Option<Value> {
    let file = hm_golden::golden_root().join("time").join("vectors.json");
    if !file.is_file() {
        println!("skip: 金标尚未导出（{}）", file.display());
        return None;
    }
    let text = std::fs::read_to_string(&file).expect("读 time/vectors.json 失败");
    Some(serde_json::from_str(&text).expect("time/vectors.json 不是合法 JSON"))
}

/// `null` ←→ `None`，数字 ←→ `Some(i64)`。
fn expect_opt(v: &Value) -> Option<i64> {
    if v.is_null() {
        None
    } else {
        Some(v.as_i64().expect("期望整数"))
    }
}

fn rows<'a>(root: &'a Value, key: &str) -> &'a Vec<Value> {
    root[key]
        .as_array()
        .unwrap_or_else(|| panic!("time/vectors.json 缺 {key}"))
}

#[test]
fn time_vectors_match_ts() {
    let Some(root) = vectors() else { return };
    assert_eq!(root["tz"], "UTC", "金标时区口径变了，Rust 侧折日假设失效");

    for row in rows(&root, "logTimeOfDayMs") {
        let input = row["input"].as_str().expect("input");
        assert_eq!(
            log_time_of_day_ms(Some(input)),
            expect_opt(&row["out"]),
            "logTimeOfDayMs({input:?})"
        );
    }

    for row in rows(&root, "logTimeTicks") {
        let input = row["input"].as_str().expect("input");
        assert_eq!(
            log_time_ticks(input),
            expect_opt(&row["out"]),
            "logTimeTicks({input:?})"
        );
    }

    for row in rows(&root, "lineTimeOfDayMs") {
        let input = row["input"].as_str().expect("input");
        assert_eq!(
            line_time_of_day_ms(input),
            expect_opt(&row["out"]),
            "lineTimeOfDayMs({input:?})"
        );
    }

    for row in rows(&root, "dayStartMs") {
        let input = row["input"].as_i64().expect("input");
        assert_eq!(
            day_start_ms(input),
            row["out"].as_i64().expect("out"),
            "dayStartMs({input})"
        );
    }

    for row in rows(&root, "sessionDayStartMs") {
        let input = row["input"].as_str().expect("input");
        assert_eq!(
            session_day_start_ms(input),
            row["out"].as_i64().expect("out"),
            "sessionDayStartMs({input:?})"
        );
    }

    for row in rows(&root, "anchoredLogTimeMs") {
        let anchor = row["anchor"].as_i64().expect("anchor");
        let tod_text = row["tod"].as_str().expect("tod");
        let tod = log_time_of_day_ms(Some(tod_text)).expect("向量里的 tod 必可解析");
        assert_eq!(
            anchored_log_time_ms(tod, anchor, &LocalOffset::utc()),
            expect_opt(&row["out"]),
            "anchoredLogTimeMs({tod_text}, {anchor})"
        );
    }

    for run in rows(&root, "logDayCursor") {
        let label = run["label"].as_str().unwrap_or("(无标签)");
        let start_day = run["startDay"].as_i64().expect("startDay");
        let limit = run["limit"].as_i64().expect("limit");
        let mut cursor = LogDayCursor::new();
        cursor.reset(start_day);
        assert_eq!(
            cursor.active(),
            run["active"].as_bool().expect("active"),
            "{label}: active"
        );
        for (i, step) in run["steps"].as_array().expect("steps").iter().enumerate() {
            let tod_text = step["tod"].as_str().expect("tod");
            let tod = log_time_of_day_ms(Some(tod_text)).expect("向量里的 tod 必可解析");
            let got = if cursor.active() {
                Some(cursor.resolve(tod, limit))
            } else {
                None
            };
            assert_eq!(
                got,
                expect_opt(&step["ts"]),
                "{label}: 第 {i} 步 {tod_text}"
            );
        }
    }
}
