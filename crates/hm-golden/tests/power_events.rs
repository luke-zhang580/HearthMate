//! Power.log 逐事件金标对拍：`fixtures/golden/power/<case>/events.jsonl`
//! ←→ `hm_core::log::power::PowerLogParser`。
//!
//! 重放（按 `meta.json.chunks` 切批、批末收口）见 [`hm_golden::case_events`]，喂 tracker 的对拍取的是同一条重放。

use std::path::{Path, PathBuf};

use hm_core::log::power::PowerLogParser;
use serde_json::Value;

use hm_golden::split_log;

/// 一个 case 的重放结果。
struct Replayed {
    events: Vec<Value>,
}

fn replay(case: &Path) -> Replayed {
    let events = hm_golden::case_events(case).unwrap_or_else(|e| panic!("{}: {e}", case.display()));
    Replayed {
        events: events
            .iter()
            .map(|ev| serde_json::to_value(ev).expect("事件序列化失败"))
            .collect(),
    }
}

fn expected_events(case: &Path) -> Vec<Value> {
    let text = hm_golden::read_case_text(case, "events.jsonl").expect("读 events.jsonl 失败");
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("events.jsonl 行不是合法 JSON"))
        .collect()
}

/// 首个不一致事件的下标与两侧 JSON。
fn first_mismatch(got: &[Value], want: &[Value]) -> Option<String> {
    let n = got.len().max(want.len());
    for i in 0..n {
        match (got.get(i), want.get(i)) {
            (Some(g), Some(w)) if hm_golden::json_eq_canonical(g, w) => {}
            (g, w) => {
                return Some(format!(
                    "第 {i} 条事件不一致（共 got={} / want={}）\n  got : {}\n  want: {}",
                    got.len(),
                    want.len(),
                    g.map_or("<缺>".to_owned(), ToString::to_string),
                    w.map_or("<缺>".to_owned(), ToString::to_string),
                ));
            }
        }
    }
    None
}

/// 带逐事件金标的 case（`meta.hasEvents = false` 的真实整局日志只对拍 VM，见 [`hm_golden::case_has_events`]）。
fn power_cases() -> Vec<PathBuf> {
    let dir = hm_golden::golden_root().join("power");
    let mut out: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("读 fixtures/golden/power 失败")
        .filter_map(|e| {
            let e = e.ok()?;
            e.file_type().ok()?.is_dir().then(|| e.path())
        })
        .filter(|p| hm_golden::case_has_events(p))
        .collect();
    out.sort();
    out
}

/// 重写逐事件金标的开关（与 `tracker_vm` 同一个 `HM_GOLDEN_BLESS=1`）。
///
/// 解析器事件口径变动（B3-01 起战棋英雄的 `PLAYER_ID` 另发事件、攻击块不再要求 Target）
/// 没有第二个实现可以重跑，只能把当前产出写回；`events.jsonl` 不在 JSON 逐路径比对范围内，
/// 提交时须在 `BLESS.allow` 写 `raw` 行放行。
fn bless_requested() -> bool {
    matches!(
        std::env::var("HM_GOLDEN_BLESS").as_deref(),
        Ok("1" | "true")
    )
}

/// 事件流 → `events.jsonl` 文本（每行一条 canonical JSON，末尾换行）。
fn events_text(events: &[Value]) -> String {
    let mut out = String::new();
    for ev in events {
        out.push_str(&hm_golden::canonical_json(ev));
        out.push('\n');
    }
    out
}

fn case_name(case: &Path) -> String {
    case.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[test]
fn power_events_match_golden() {
    let _ = hm_golden::require_golden();
    let cases = power_cases();
    assert!(!cases.is_empty(), "fixtures/golden/power 下没有任何用例");

    let mut failures: Vec<String> = Vec::new();
    let mut passed = 0usize;
    let bless = bless_requested();
    let actuals_dir = std::env::var_os("HM_GOLDEN_ACTUALS_DIR").map(PathBuf::from);
    let mut rewritten: Vec<String> = Vec::new();
    for case in &cases {
        let got = replay(case).events;
        if bless {
            match hm_golden::write_case_text(case, "events.jsonl", &events_text(&got)) {
                Ok(true) => rewritten.push(case_name(case)),
                Ok(false) => {}
                Err(e) => failures.push(format!("[{}] {e}", case_name(case))),
            }
            passed += 1;
            continue;
        }
        let want = expected_events(case);
        match first_mismatch(&got, &want) {
            None => passed += 1,
            Some(detail) => {
                if let Some(root) = &actuals_dir {
                    let dest = root.join(case_name(case));
                    std::fs::create_dir_all(&dest).expect("创建金标差异诊断目录");
                    std::fs::write(dest.join("events.jsonl"), events_text(&got))
                        .expect("导出实际事件流");
                }
                failures.push(format!("[{}] {detail}", case_name(case)));
            }
        }
    }
    if bless {
        println!(
            "── HM_GOLDEN_BLESS=1：改写 {} 份 events.jsonl：{rewritten:?}",
            rewritten.len()
        );
    }
    println!("power 金标：{passed}/{} 通过", cases.len());
    assert!(
        failures.is_empty(),
        "{} / {} 个 power case 与金标不一致：\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

/// 真实日志（`meta.source == "real"`）必须单独可见地通过——它是唯一一份非合成输入。
#[test]
fn real_log_case_matches_golden() {
    let _ = hm_golden::require_golden();
    if bless_requested() {
        println!("skip: 正在 bless");
        return;
    }
    let mut checked = 0usize;
    for case in power_cases() {
        let meta: Value = serde_json::from_str(
            &std::fs::read_to_string(case.join("meta.json")).expect("读 meta.json 失败"),
        )
        .expect("meta.json 不是合法 JSON");
        if meta["source"].as_str() != Some("real") {
            continue;
        }
        checked += 1;
        let want = expected_events(&case);
        let got = replay(&case).events;
        if let Some(detail) = first_mismatch(&got, &want) {
            panic!("真实日志 case [{}] 不一致：{detail}", case_name(&case));
        }
    }
    assert!(checked > 0, "金标里没有 source=real 的 case");
}

/// 性能基准（`#[ignore]`，手动跑）：真实 11.5k 行日志的解析耗时。
/// 2026-10-18 release 五次实测中位数 9.11 ms，按约两倍收为 1.6 µs/行；debug 只记数字。
#[test]
#[ignore = "基准：cargo test -p hm-golden --release -- --ignored real_log_parse_benchmark --nocapture"]
fn real_log_parse_benchmark() {
    let case = hm_golden::require_golden()
        .join("power")
        .join("real-arena-underground-2026-09-10");
    let input = hm_golden::read_case_text(&case, "input.log").expect("读 input.log 失败");
    let lines = split_log(&input);
    // 预热一遍再计时，排除首次正则编译（LazyLock）的摊销
    for _ in 0..2 {
        let mut parser = PowerLogParser::new();
        let mut sink = Vec::new();
        for line in &lines {
            parser.handle_line_into(line, &mut sink);
        }
    }
    let started = std::time::Instant::now();
    let mut parser = PowerLogParser::new();
    let mut sink = Vec::new();
    for line in &lines {
        parser.handle_line_into(line, &mut sink);
    }
    let elapsed = started.elapsed();
    println!(
        "真实日志解析：{} 行 → {} 事件，耗时 {:.2} ms（{}）",
        lines.len(),
        sink.len(),
        elapsed.as_secs_f64() * 1000.0,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );
    if !cfg!(debug_assertions) {
        let limit = std::time::Duration::from_nanos(lines.len() as u64 * 1_600);
        assert!(
            elapsed < limit,
            "release 下解析 {} 行耗时 {:?}，超过 1.6 µs/行门槛 {:?}",
            lines.len(),
            elapsed,
            limit,
        );
    }
}
