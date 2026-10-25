//! Power.log 逐事件金标对拍：`fixtures/golden/power/<case>/events.jsonl`
//! ←→ `hm_core::log::power::PowerLogParser`。
//!
//! 重放口径与导出器（`archive/electron-ts:src/main/tools/goldenPower.ts` 的 `replayPower`）一致：
//! 按 `meta.json.chunks` 把 `input.log` 切回当初 `Tracker.feedPower` 的批次，逐行喂解析器。
//!
//! `catchup` / `catchupFinal` 两个标志 **TS 侧并不传给 `PowerLogParser`**
//! （`tracker.ts:259` 的 `feedPower` 只用它们控制 tracker 自己的广播节流）；
//! 唯一会回流到解析器的是批末的 `finishPowerCatchup()`——它在「已离开对局场景 **或**
//! 重放出的对局已结束」时调用 `clearAfterGame('gameEnded')` → `power.reset()`。
//! 金标重放只喂 Power 行，`tracker.scene` 恒为 undefined，于是判据退化成
//! 「本批结束时对局已结束」，这里用解析器自己的事件流（gameStart / gameOver）复现。

use std::path::{Path, PathBuf};

use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use serde_json::Value;

struct Chunk {
    lines: usize,
    catchup: bool,
    catchup_final: bool,
}

use hm_golden::split_log;

fn read_chunks(meta: &Value) -> Vec<Chunk> {
    meta["chunks"]
        .as_array()
        .expect("meta.json 缺 chunks")
        .iter()
        .map(|c| Chunk {
            lines: usize::try_from(c["lines"].as_u64().expect("chunk.lines")).expect("行数溢出"),
            catchup: c["catchup"].as_bool().unwrap_or(false),
            catchup_final: c["catchupFinal"].as_bool().unwrap_or(true),
        })
        .collect()
}

/// 一个 case 的重放结果。
struct Replayed {
    events: Vec<Value>,
}

fn replay(case: &Path) -> Replayed {
    let meta: Value = serde_json::from_str(
        &std::fs::read_to_string(case.join("meta.json")).expect("读 meta.json 失败"),
    )
    .expect("meta.json 不是合法 JSON");
    let input = hm_golden::read_case_text(case, "input.log").expect("读 input.log 失败");
    let lines = split_log(&input);
    let chunks = read_chunks(&meta);
    let total: usize = chunks.iter().map(|c| c.lines).sum();
    assert_eq!(
        lines.len(),
        total,
        "{}: input.log 行数与 meta.chunks 不符",
        case.display()
    );

    let mut parser = PowerLogParser::new();
    let mut events: Vec<PowerEvent> = Vec::new();
    // Tracker 侧 `cs.game` 的两个可观测位：本批结束时是否还在对局、是否已有结果。
    let mut in_game = false;
    let mut has_result = false;
    let mut cursor = 0usize;
    for chunk in &chunks {
        let before = events.len();
        for line in &lines[cursor..cursor + chunk.lines] {
            parser.handle_line_into(line, &mut events);
        }
        // 宿主每批末尾调一次；未完的 CREATE_GAME 头部跨批保留。
        parser.end_batch_into(&mut events);
        cursor += chunk.lines;
        for ev in &events[before..] {
            match ev {
                PowerEvent::GameStart { .. } => {
                    in_game = true;
                    has_result = false;
                }
                PowerEvent::GameOver { .. } => {
                    in_game = false;
                    has_result = true;
                }
                _ => {}
            }
        }
        // Tracker.feedPower：catchup 批的收口才会调 finishPowerCatchup。
        // 当前 421 例里没有一例在 catchup 批末已结算完毕，这条分支因此不会触发；
        // 保留它是为了「导出器换了批次切分也照样对得上」——判据与 tracker.ts:288 一致。
        if chunk.catchup && chunk.catchup_final && !in_game && has_result {
            parser.reset();
            in_game = false;
            has_result = false;
        }
    }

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
