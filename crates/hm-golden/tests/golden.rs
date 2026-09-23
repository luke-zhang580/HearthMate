//! 金标对拍测试。
//!
//! `fixtures/golden/` 由 TS 侧 `npm run dump-golden` 产出（阶段 0 的 P0-B 包）。
//! 目录尚不存在时**跳过而不是失败**：P0-A 与 P0-B 并行，工作区先落地也要能全绿。

use std::path::Path;

/// 目录不存在时打印提示并返回 false（调用方 `return`）。
fn require_golden(case: &str) -> bool {
    if hm_golden::golden_available() {
        return true;
    }
    println!(
        "skip: {case} —— 金标尚未导出（{}）。先跑 P0-B 的 `npm run dump-golden`。",
        hm_golden::golden_root().display()
    );
    false
}

#[test]
fn golden_layout_is_present() {
    if !require_golden("golden_layout_is_present") {
        return;
    }
    let root = hm_golden::golden_root();
    // 规格 §2.3 的目录清单；缺哪一档就说明 dump-golden 漏了一类夹具。
    for sub in ["power", "deckstring", "rules", "cloud", "matches", "arena"] {
        assert!(
            root.join(sub).is_dir(),
            "金标缺子目录 {sub}（见 docs/rust/00-架构与阶段.md §2.3）"
        );
    }
}

#[test]
fn power_cases_have_required_files() {
    if !require_golden("power_cases_have_required_files") {
        return;
    }
    let dir = hm_golden::golden_root().join("power");
    let mut cases = 0usize;
    for entry in std::fs::read_dir(&dir).expect("读 fixtures/golden/power 失败") {
        let entry = entry.expect("读目录项失败");
        if !entry.file_type().expect("file_type 失败").is_dir() {
            continue;
        }
        cases += 1;
        let case: &Path = &entry.path();
        for file in ["input.log", "vm.json", "meta.json"] {
            assert!(
                hm_golden::case_file_exists(case, file),
                "{} 缺 {file}",
                case.display()
            );
        }
        // 真实整局日志（B3-18）可以声明 hasEvents = false，只对拍 VM / 战绩
        if hm_golden::case_has_events(case) {
            assert!(
                hm_golden::case_file_exists(case, "events.jsonl"),
                "{} 缺 events.jsonl",
                case.display()
            );
        }
    }
    assert!(cases > 0, "fixtures/golden/power 下没有任何用例");
}

// 逐事件 / 逐 VM 的对拍断言在各自的测试文件里：
//   events.jsonl → tests/power_events.rs
//   vm.json      → tests/tracker_vm.rs / tests/bg_vm.rs
//   deckstring/ + rules/ → tests/deckstring.rs / tests/rules.rs
//   cloud/       → tests/cloud_parse.rs
//   matches/ + arena/ → tests/matches.rs / tests/arena.rs
