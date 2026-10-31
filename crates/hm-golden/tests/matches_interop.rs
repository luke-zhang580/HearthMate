//! **格式兼容实测**：同一份 `matches.json` / `.wal` / `.archive.jsonl`，
//! TypeScript 版写 → Rust 读，Rust 写 → TypeScript 读，两个方向逐字段一致。
//!
//! 这是规格 §0.1 第 3 条（用户数据目录与文件格式**向后兼容**、老用户升级零迁移）
//! 唯一能真正证伪的测试：`fixtures/golden/matches` 是静态夹具，
//! 证明不了「Rust 写出来的东西 TS 还认得」。
//!
//! # 测的是什么
//!
//! 两边跑**完全相同**的一串操作（记录由 Rust 生成后交给两边，不各写一份生成器）：
//!
//! ```text
//! 1. append_unique × 30   含 note / 战棋字段 / timeline / myPlayed / oppPlayed
//! 2. set_note             一条中文 + 引号 + 换行的笔记
//! 3. patch_missing_sidecar bgRating + rank（只补缺失，已有值不覆盖）
//! 4. set_note × 70        把 WAL 推过 MAX_WAL_OPS=100 → 触发一次 compact
//! 5. appendMatchArchive   4 条归档（批次前置换行的 JSONL）
//! ```
//!
//! 然后：
//!
//! - **TS 写 → Rust 读**：Rust 打开 TS 留下的目录，`list()` 与 TS 的 `list()` 逐字段相等，
//!   `archivedCount()` 也相等（说明归档 JSONL 与按月索引口径一致）；
//! - **Rust 写 → TS 读**：TS 打开 Rust 留下的目录，`list()` 与 Rust 的 `list()` 逐字段相等。
//!
//! # 前置条件
//!
//! 需要 TS 版的 `dist/main/stats.js` 与本机 `node`。2026-09-22 起 TS 主进程归档到
//! `archive/electron-ts`，主线的 `npm run build` 不再产出 `dist/main`（`verify-production-build`
//! 断言它不存在），所以两条用例在主线上**永远缺前置条件**。此前它们「打印跳过说明并通过」，
//! 每次都计进 passed 却什么都没比（C3-01 同类假绿）；现在标成 `#[ignore]`，在 `cargo test` 的
//! ignored 计数里可见。要实跑：在归档分支上 `npm run build` 产出 `dist/main/stats.js`，把它放到
//! 本仓库根的同一路径后执行
//! `cargo test -p hm-golden --test matches_interop -- --ignored`；前置条件缺失时显式失败。
//!
//! # 已知不在覆盖范围内的字段
//!
//! `bgLastCombat`：TS 侧走 `parseBgBoardExport` → `bgSimSanitize`，
//! 而 `bgSimSanitize` 属用户已定案**不移植**的战斗模拟一族（规格 §0.1 第 1 条）。
//! Rust 侧只做结构校验，两边对畸形输入的取舍可能不同，因此本测试不构造该字段
//!（战斗模拟不移植，这一差异是定案，不再对齐）。

use std::path::{Path, PathBuf};
use std::process::Command;

use hm_data::clock::{Clock, LocalTz};
use hm_data::matches::{
    append_match_archive, match_archive_path, sanitize_match_record, MatchStore, MatchStoreOptions,
};
use serde_json::{json, Value};

const NOTE: &str = "笔记：带\"引号\"、逗号，和\n换行";
const BASE: i64 = 1_768_478_400_000; // Date.UTC(2026, 0, 15, 12)
const DAY: i64 = 86_400_000;

fn repo_root() -> PathBuf {
    // hm_golden::golden_root() 是 <repo>/fixtures/golden
    hm_golden::golden_root()
        .join("..")
        .join("..")
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from("."))
}

/// 30 条记录：覆盖 note / 战棋（名次 / 英雄 / MMR）/ timeline / 出牌统计 /
/// 段位 / 先后手 / 多种模式与赛制，以及一条「字段基本全缺」的旧记录。
fn input_records() -> Vec<Value> {
    const RESULTS: [&str; 3] = ["WON", "LOST", "TIED"];
    const GAME_TYPES: [&str; 4] = ["GT_RANKED", "GT_CASUAL", "GT_ARENA", "GT_BATTLEGROUNDS"];
    const MY_CLASSES: [&str; 4] = ["MAGE", "DRUID", "ROGUE", "WARRIOR"];
    const OPP_CLASSES: [&str; 3] = ["PRIEST", "HUNTER", "SHAMAN"];
    (0..30i64)
        .map(|i| {
            let ts = BASE + i * DAY;
            let result = RESULTS[(i % 3) as usize];
            let game_type = GAME_TYPES[(i % 4) as usize];
            let format_type = if i % 2 == 0 { "FT_STANDARD" } else { "FT_WILD" };
            let my_class = MY_CLASSES[(i % 4) as usize];
            let opp_class = OPP_CLASSES[(i % 3) as usize];
            let coin_play = if i % 2 == 0 { "coin" } else { "play" };
            let mut rec = json!({
                "ts": ts,
                "sourceKey": format!("m-{i}"),
                "result": result,
                "turns": 6 + i % 9,
                "durationSec": 120 + i * 37,
                "gameType": game_type,
                "formatType": format_type,
                "myClass": my_class,
                "oppClass": opp_class,
                "myName": format!("我#{i}"),
                "oppName": format!("对手 \u{03a9}#{}", 1000 + i),
                "deckName": format!("卡组「{i}」"),
                "deckCode": format!("AAECAQ{i}"),
                "coinPlay": coin_play,
                "note": format!("第 {i} 局的备注 — dash & <tag>"),
            });
            let obj = rec.as_object_mut().expect("记录是对象");
            if i % 4 == 3 {
                // 战棋局：名次 / 英雄 / MMR
                obj.insert("bgPlace".into(), json!(1 + i % 8));
                obj.insert("bgHeroCardId".into(), json!(format!("BG_HERO_{i:02}")));
                obj.insert("bgHeroName".into(), json!(format!("战棋英雄 {i}")));
                // m-4 刻意不给 bgRating，留给 patch_missing_sidecar 补
                if i != 4 {
                    obj.insert("bgRating".into(), json!(5000 + i * 11));
                }
            } else {
                let timeline: Vec<Value> = (0..=(i % 5))
                    .map(|k| {
                        let side = if k % 2 == 0 { "me" } else { "opp" };
                        json!({
                            "turn": k + 1,
                            "side": side,
                            "cardId": format!("CS2_{:03}", k + i),
                            "name": format!("牌 {k}"),
                        })
                    })
                    .collect();
                obj.insert("timeline".into(), Value::Array(timeline));
                obj.insert(
                    "myPlayed".into(),
                    json!([{
                        "cardId": format!("CS2_{i:03}"),
                        "name": "火球术",
                        "count": 1 + i % 2,
                    }]),
                );
                obj.insert(
                    "oppPlayed".into(),
                    json!([{ "cardId": "EX1_116", "name": "李奥克", "count": 1 }]),
                );
                let legend = if i % 7 == 0 { 1 + i } else { 0 };
                obj.insert(
                    "rank".into(),
                    json!({ "league": i % 11, "stars": i % 6, "legend": legend }),
                );
            }
            rec
        })
        .collect()
}

/// 4 条归档记录（TS 与 Rust 都用 `appendMatchArchive` 写同一批）。
fn archive_records() -> Vec<Value> {
    (0..4i64)
        .map(|i| {
            let ts = BASE - (4 - i) * DAY;
            let result = if i % 2 == 0 { "WON" } else { "LOST" };
            json!({
                "ts": ts,
                "sourceKey": format!("arch-{i}"),
                "result": result,
                "turns": 5,
                "durationSec": 300,
                "gameType": "GT_RANKED",
                "formatType": "FT_STANDARD",
                "myClass": "MAGE",
                "oppClass": "ROGUE",
            })
        })
        .collect()
}

/// 两边共用的操作序列（TS 侧在 `interop.cjs` 里逐字照抄）。
fn run_ops_with_rust(dir: &Path, records: &[Value]) -> Vec<Value> {
    let file = dir.join("matches.json");
    let mut store = MatchStore::open(
        &file,
        MatchStoreOptions {
            clock: Clock::Fixed(BASE),
            tz: LocalTz::Fixed(0),
            ..MatchStoreOptions::default()
        },
    );
    for rec in records {
        store.append_unique(rec).expect("append_unique");
    }
    store.set_note("source:m-3", NOTE).expect("set_note");
    store
        .patch_missing_sidecar(
            "source:m-4",
            Some(7200.0),
            Some(&json!({ "league": 5, "stars": 2 })),
        )
        .expect("patch_missing_sidecar");
    // 把 WAL 推过 MAX_WAL_OPS=100，触发一次 compact
    for i in 0..70 {
        store
            .set_note("source:m-5", &format!("n{i}"))
            .expect("set_note");
    }
    let archive: Vec<_> = archive_records()
        .iter()
        .map(|v| sanitize_match_record(v).expect("归档记录清洗"))
        .collect();
    append_match_archive(&match_archive_path(&file), &archive).expect("appendMatchArchive");
    serde_json::to_value(store.list())
        .expect("序列化 list")
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn rust_list_of(dir: &Path) -> (Vec<Value>, i64) {
    let mut store = MatchStore::open(
        &dir.join("matches.json"),
        MatchStoreOptions {
            clock: Clock::Fixed(BASE),
            tz: LocalTz::Fixed(0),
            ..MatchStoreOptions::default()
        },
    );
    let list = serde_json::to_value(store.list())
        .expect("序列化 list")
        .as_array()
        .cloned()
        .unwrap_or_default();
    (list, store.archived_count())
}

/// TS 侧脚本（CommonJS；`dist/main` 由 tsc 输出为 CJS）。
const INTEROP_CJS: &str = r#"
// 由 crates/hm-golden/tests/matches_interop.rs 在运行期写出；勿手改。
// 用法：node interop.cjs write|read <repoRoot> <dir> <inputJson|-> <outJson>
'use strict';
const path = require('node:path');
const fs = require('node:fs');
const [, , mode, repoRoot, dir, inputJson, outJson] = process.argv;
const stats = require(path.join(repoRoot, 'dist', 'main', 'stats.js'));
const { MatchStore, matchArchivePath, appendMatchArchive } = stats;
const file = path.join(dir, 'matches.json');
const NOTE = '笔记：带"引号"、逗号，和\n换行';

const store = new MatchStore(file);
if (mode === 'write') {
  const payload = JSON.parse(fs.readFileSync(inputJson, 'utf8'));
  for (const rec of payload.records) store.appendUnique(rec);
  store.setNote('source:m-3', NOTE);
  store.patchMissingSidecar('source:m-4', { bgRating: 7200, rank: { league: 5, stars: 2 } });
  for (let i = 0; i < 70; i++) store.setNote('source:m-5', `n${i}`);
  appendMatchArchive(matchArchivePath(file), payload.archive);
}
fs.writeFileSync(
  outJson,
  JSON.stringify({
    list: store.list(),
    archivedCount: store.archivedCount(),
    issues: store.issues().map((i) => i.kind),
  }),
);
"#;

/// 跑一次 node；node 或 `dist/main/stats.js` 缺失时返回 `None`（调用方跳过）。
fn run_node(script: &Path, args: &[&str]) -> Option<()> {
    let output = Command::new("node").arg(script).args(args).output().ok()?;
    if !output.status.success() {
        panic!(
            "node {} {:?} 失败：\n--- stdout ---\n{}\n--- stderr ---\n{}",
            script.display(),
            args,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }
    Some(())
}

/// 前置条件（只在 `--ignored` 显式运行时求值）：缺哪一样就直接失败，不再静默通过。
fn prerequisites() -> PathBuf {
    let root = repo_root();
    let stats = root.join("dist/main/stats.js");
    assert!(
        stats.is_file(),
        "缺 {}：它来自归档分支 archive/electron-ts 的 `npm run build`（主线不再产出 dist/main）",
        stats.display()
    );
    assert!(
        Command::new("node").arg("--version").output().is_ok(),
        "本机没有 node，无法跑 TS 一侧"
    );
    root
}

fn read_json(file: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(file).expect("读 node 输出"))
        .expect("解析 node 输出")
}

fn assert_lists_match(actual: &[Value], expected: &[Value], direction: &str) {
    assert_eq!(
        actual.len(),
        expected.len(),
        "{direction}：条数不一致（{} vs {}）",
        actual.len(),
        expected.len()
    );
    for (i, (a, b)) in actual.iter().zip(expected).enumerate() {
        assert!(
            hm_golden::json_eq_canonical(a, b),
            "{direction}：第 {i} 条不一致 —— {}",
            hm_golden::first_diff(a, b).unwrap_or_else(|| "(找不到差异点)".to_string())
        );
    }
}

#[test]
#[ignore = "需要归档分支 archive/electron-ts 的 dist/main/stats.js（主线不产出）；见文件头「前置条件」"]
fn ts_written_store_reads_identically_in_rust() {
    let root = prerequisites();
    let work = tempfile::tempdir().expect("临时目录");
    let script = work.path().join("interop.cjs");
    std::fs::write(&script, INTEROP_CJS).expect("写脚本");
    let ts_dir = work.path().join("ts");
    std::fs::create_dir_all(&ts_dir).expect("建目录");
    let input = work.path().join("input.json");
    std::fs::write(
        &input,
        json!({ "records": input_records(), "archive": archive_records() }).to_string(),
    )
    .expect("写输入");
    let out = work.path().join("ts-out.json");

    run_node(
        &script,
        &[
            "write",
            &root.to_string_lossy(),
            &ts_dir.to_string_lossy(),
            &input.to_string_lossy(),
            &out.to_string_lossy(),
        ],
    )
    .expect("跑 TS 写入");

    let ts_out = read_json(&out);
    let ts_list = ts_out["list"].as_array().cloned().unwrap_or_default();
    assert_eq!(ts_list.len(), 30, "TS 侧应写入 30 条");
    assert!(
        ts_dir.join("matches.json").is_file(),
        "WAL 过 100 条必须触发一次 compact，快照要落地"
    );

    let (rust_list, rust_archived) = rust_list_of(&ts_dir);
    assert_lists_match(&rust_list, &ts_list, "TS 写 → Rust 读");
    assert_eq!(
        rust_archived,
        ts_out["archivedCount"].as_i64().unwrap_or(-1),
        "归档条数不一致"
    );
    assert_eq!(rust_archived, 4);
    // 笔记里的中文 / 引号 / 换行必须原样过来
    assert_eq!(rust_list[3]["note"].as_str(), Some(NOTE));
    // patchMissingSidecar 只补缺失：m-4 原本没有 bgRating
    assert_eq!(rust_list[4]["bgRating"].as_i64(), Some(7200));
}

#[test]
#[ignore = "需要归档分支 archive/electron-ts 的 dist/main/stats.js（主线不产出）；见文件头「前置条件」"]
fn rust_written_store_reads_identically_in_ts() {
    let root = prerequisites();
    let work = tempfile::tempdir().expect("临时目录");
    let script = work.path().join("interop.cjs");
    std::fs::write(&script, INTEROP_CJS).expect("写脚本");
    let rust_dir = work.path().join("rust");
    std::fs::create_dir_all(&rust_dir).expect("建目录");

    let rust_list = run_ops_with_rust(&rust_dir, &input_records());
    assert_eq!(rust_list.len(), 30);
    assert!(
        rust_dir.join("matches.json").is_file(),
        "Rust 侧同样应在 WAL 过阈值时 compact"
    );

    let out = work.path().join("rust-out.json");
    run_node(
        &script,
        &[
            "read",
            &root.to_string_lossy(),
            &rust_dir.to_string_lossy(),
            "-",
            &out.to_string_lossy(),
        ],
    )
    .expect("跑 TS 读取");

    let ts_out = read_json(&out);
    let ts_list = ts_out["list"].as_array().cloned().unwrap_or_default();
    assert_lists_match(&ts_list, &rust_list, "Rust 写 → TS 读");
    assert_eq!(ts_out["archivedCount"].as_i64(), Some(4));
    let issues = ts_out["issues"].as_array().cloned().unwrap_or_default();
    assert!(
        issues.is_empty(),
        "TS 打开 Rust 写的存档不得报任何存档问题：{issues:?}"
    );
}
