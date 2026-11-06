//! 金标对拍测试：目录布局与每个 case 的文件齐全。
//!
//! `fixtures/golden/` 初版由已归档的 TS 导出器产出，现为 Rust 回归快照（ROADMAP R7）。
//! 目录缺失一律**失败**（C3-01，见 [`hm_golden::require_golden`]），不再 `return` 成通过。

use std::path::Path;

#[test]
fn golden_layout_is_present() {
    let root = hm_golden::require_golden();
    // 规格 §2.3 的目录清单；缺哪一档就说明检出不完整或夹具被误删。
    for sub in ["power", "deckstring", "rules", "cloud", "matches", "arena"] {
        assert!(
            root.join(sub).is_dir(),
            "金标缺子目录 {sub}（见 docs/rust/00-架构与阶段.md §2.3）"
        );
    }
}

#[test]
fn power_cases_have_required_files() {
    let dir = hm_golden::require_golden().join("power");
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
//   vm.json      → tests/tracker_vm.rs
//   deckstring/ + rules/ → tests/deckstring.rs / tests/rules.rs
//   cloud/       → tests/cloud_parse.rs
//   matches/ + arena/ → tests/matches.rs / tests/arena.rs

/// IR-A-05：口径改了之后把期望 bless 成 0，会让一个计数器在金标层失去全部正向断言——
/// 以后改坏它，336 份金标照样全绿。这里列出的计数器，至少要有一份 case 的 `vm.json` 里是非零值。
///
/// `counters-890dadc5a7dd`（「场上星舰零件」）的夹具卡已改回 `STARSHIP_PIECE`，`myStarshipPieces = 1`。
#[test]
fn watched_counters_keep_a_positive_golden_case() {
    const WATCHED: [&str; 1] = ["myStarshipPieces"];
    let dir = hm_golden::require_golden().join("power");
    let mut hits = [0usize; WATCHED.len()];
    for entry in std::fs::read_dir(&dir).expect("读 fixtures/golden/power 失败") {
        let case = entry.expect("读目录项失败").path();
        let Ok(text) = hm_golden::read_case_text(&case, "vm.json") else {
            continue;
        };
        let vm: serde_json::Value = serde_json::from_str(&text).expect("vm.json 不是合法 JSON");
        for (i, key) in WATCHED.iter().enumerate() {
            if vm["counters"][*key].as_i64().is_some_and(|n| n != 0) {
                hits[i] += 1;
            }
        }
    }
    for (key, n) in WATCHED.iter().zip(hits) {
        assert!(
            n > 0,
            "金标里 counters.{key} 非零的 case 一份都没有（正向断言丢失）"
        );
    }
}

/// 明文可以超过 [`hm_golden::GZIP_THRESHOLD_BYTES`] 的例外（IR2-B-05）：CI 的 Replay 步骤
/// （`.github/workflows/rust.yml`）与 hm-app / hm-data 的端到端用例按明文路径直接复制 / 读取它。
const PLAIN_OVERSIZE_ALLOWED: [&str; 1] = ["power/real-arena-underground-2026-09-10/input.log"];

/// IR2-B-05：金标里超过阈值的文本文件一律以 `.gz` 入库（读取端 `read_case_text` 明文优先、否则
/// 读 `<name>.gz`）。阈值原先 20 MiB，两份真实战棋日志（12 MB / 10 MB）与几份 1–3 MB 的合成大回归
/// 一直以明文入库，clone / CI 的 `fetch-depth: 0` 每次都要拉这约 33 MB。
#[test]
fn oversize_golden_files_are_gzipped() {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("读金标目录失败") {
            let path = entry.expect("读目录项失败").path();
            if path.is_dir() {
                walk(&path, root, out);
                continue;
            }
            let is_gz = path.extension().is_some_and(|e| e == "gz");
            let len = std::fs::metadata(&path).map_or(0, |m| m.len());
            let limit = u64::try_from(hm_golden::GZIP_THRESHOLD_BYTES).unwrap_or(u64::MAX);
            if !is_gz && len > limit {
                let rel = path
                    .strip_prefix(root)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                if !PLAIN_OVERSIZE_ALLOWED.contains(&rel.as_str()) {
                    out.push(format!("{rel}（{len} 字节）"));
                }
            }
        }
    }
    let root = hm_golden::require_golden();
    let mut oversize = Vec::new();
    walk(&root, &root, &mut oversize);
    assert!(
        oversize.is_empty(),
        "超过 {} 字节的金标明文应改存 .gz（gzip -9n）：{oversize:?}",
        hm_golden::GZIP_THRESHOLD_BYTES
    );
    for rel in PLAIN_OVERSIZE_ALLOWED {
        assert!(
            root.join(rel).is_file(),
            "例外清单里的 {rel} 不存在（清单该同步删掉）"
        );
    }
}

/// IR2-B-06：`MANIFEST.json` 的计数与目录树一致。
///
/// 旧 MANIFEST 停在 2026-09-19（power 421 例 / 真实 1 例，实际 336 / 7），没有任何代码读取或核对，
/// 改夹具不会让它变红。现在只保留能核对的字段——power 的 case 数与真实日志数、以目录为单位的
/// 三个域（arena / cloud / matches）的 case 数、墙钟 / 时区 / gzip 阈值——并在这里逐项核对；
/// `cardsSnapshot`（固定历史快照的 build / 卡数 / locale / SHA-256）由
/// `tests/cards_snapshot.rs::replay_snapshot_build_matches_manifest` 核对。
/// 增删 case 时同提交改 MANIFEST（`raw MANIFEST.json`）。
#[test]
fn manifest_counts_match_tree() {
    let root = hm_golden::require_golden();
    let path = root.join("MANIFEST.json");
    hm_golden::require_file(&path);
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("读 MANIFEST.json 失败"))
            .expect("解析 MANIFEST.json 失败");
    let case_dirs = |sub: &str| -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(root.join(sub))
            .unwrap_or_else(|e| panic!("读 fixtures/golden/{sub} 失败：{e}"))
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        names
    };
    let power = case_dirs("power");
    assert_eq!(
        manifest["power"]["cases"].as_u64(),
        Some(power.len() as u64),
        "MANIFEST.power.cases 与 fixtures/golden/power 下的 case 数不符"
    );
    let real = power.iter().filter(|n| n.starts_with("real-")).count();
    assert_eq!(
        manifest["power"]["realCases"].as_u64(),
        Some(real as u64),
        "MANIFEST.power.realCases 与 real-* case 数不符"
    );
    let domains = manifest["domains"]
        .as_object()
        .expect("MANIFEST.domains 应是对象");
    let mut listed: Vec<&str> = domains.keys().map(String::as_str).collect();
    listed.sort_unstable();
    assert_eq!(
        listed,
        ["arena", "cloud", "matches"],
        "只登记以目录为 case 的域"
    );
    for (name, entry) in domains {
        assert_eq!(
            entry["cases"].as_u64(),
            Some(case_dirs(name).len() as u64),
            "MANIFEST.domains.{name}.cases 与目录不符"
        );
    }
    assert_eq!(
        manifest["gzipThresholdBytes"].as_u64(),
        u64::try_from(hm_golden::GZIP_THRESHOLD_BYTES).ok(),
        "MANIFEST.gzipThresholdBytes 与 hm_golden::GZIP_THRESHOLD_BYTES 不符"
    );
    // 金标墙钟 Date.UTC(2026, 8, 19, 12)（各对拍用例里的 GOLDEN_NOW_MS / NOW_MS 同值）
    assert_eq!(manifest["nowMs"].as_i64(), Some(1_789_819_200_000));
    assert_eq!(manifest["tz"].as_str(), Some("UTC"));
}
