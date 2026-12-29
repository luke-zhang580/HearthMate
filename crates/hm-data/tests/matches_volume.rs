//! 战绩存储的体量回归。
//!
//! 基准（`#[ignore]`）按审阅口径：2000 活动 + 1 万归档、每条约 6 KB 紧凑 JSON。
//!
//! ```sh
//! CARGO_INCREMENTAL=0 CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
//!   nice -n 10 cargo test --release -p hm-data --test matches_volume -- --ignored --nocapture --test-threads=1
//! ```
//!
//! 当前测量：每个计时段结束后输出 `BENCH_SAMPLE` JSON，Windows 使用进程工作集 / 私有提交量，
//! Linux 保留 `/proc/self/status` VmRSS / VmHWM；失败输出 memoryError，不填 0。峰值包含造夹具，
//! 阶段快照不是该阶段瞬时峰值。`BENCH_INPUT` 保存数量、字节数和摘要；输入刚写完、文件缓存已热，
//! 首次索引指索引尚不存在，不是磁盘冷启动。新实测统一记录在 ROADMAP，不覆盖下方历史机器结果。
//! 计时段名沿用旧版基准的 `page(...)`，现在测的是列表 IPC 的 `MatchStore::page_view`（只投影列表行）；
//! 下方历史结果是当时的 `MatchStore::page`（还原整条记录）测的，两者不能直接对比。
//!
//! # 正式基准（`--release`，提交 c87c334d，aarch64 Linux，3 项全过，总耗时 22.57 s）
//!
//! 2000 活动 + 1 万归档（`bench_matches_volume`）：
//!
//! | 项 | 实测 |
//! | --- | --- |
//! | open | 551.8 ms |
//! | page(不含归档) 首次 / ×10 | 2.376 s / 34.9 ms |
//! | page(含归档) 首次 / ×10（「加载更早」连点） | 7.57 ms / 100.7 ms |
//! | summary(含归档) 首次 / 带筛选首次 / 带筛选命中缓存 | 25.2 ms / 22.2 ms / 9.4 µs |
//! | summary_reply(含归档) 首次（本体已缓存）/ 命中缓存 | 9.92 ms / 11.6 µs |
//! | summary_reply(含归档, 带筛选) 首次 / 命中缓存 | 9.21 ms / 9.3 µs |
//! | 落库后 summary_reply 含归档首次（整份现算）/ 不含归档首次 / 含归档命中缓存 | 30.95 ms / 3.57 ms / 16.9 µs |
//! | archetype_matrix(含归档) | 26.1 ms |
//! | deck_stats ×200 | 2.86 ms |
//! | all_records(含归档) + CSV | 2.40 s |
//! | RSS 增量 | 233 MB |
//!
//! 逐局落库后（`bench_page_after_each_new_match`）：稳态 page(不含归档) 2.48 ms，list() 33.6 ms，
//! 单局落库约 1.0～1.6 ms，落库后 page(不含归档) 约 2.4～2.5 ms，page(含归档) 7.3～7.5 ms，VmRSS 238 MB。
//!
//! 旧记录（无 `sourceKey`，`bench_summary_reply_legacy_records`）：open 509.6 ms，page(含归档) 首次 3.71 s，
//! summary(含归档) 首次 263.9 ms，summary_reply(含归档) 首次（本体已缓存）254.7 ms / 命中缓存 19.1 µs，
//! 落库后整份现算 274.0 ms。这一组是**活动集键增量记忆修复前**的数值：`scope(true)` 每次为活动集
//! 2000 条旧记录重算去重键（≈245 ms）。修后活动集键做内存增量记忆，实测（2026-10-11 @ 0130d221，
//! 同机同口径，只跑本项）：summary(含归档) 首次 24.9 ms，summary_reply(含归档) 首次（本体已缓存）13.4 ms / 命中缓存
//! 14.8 µs，带筛选首次 24.6 ms，落库后整份现算 29.9 ms——均低于百毫秒判据；open 521.7 ms、page(含归档) 首次 3.42 s 不在
//! 本次修复范围内。
//!
//! 上述数字是所列提交与环境下的历史测量；当前性能需用下列命令重新测量。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hm_data::clock::{Clock, LocalTz};
use hm_data::matches::store::{MatchListQuery, MatchStore, MatchStoreOptions};
use serde_json::{json, Value};

#[path = "support/process_memory.rs"]
mod process_memory;

fn opts() -> MatchStoreOptions {
    MatchStoreOptions {
        pending_file: None,
        clock: Clock::Fixed(1_790_000_000_000),
        tz: LocalTz::Fixed(480),
        fingerprint: None,
    }
}

/// 列表 IPC 按偏移取一页（默认排序、无筛选）。
fn page_at(
    store: &mut MatchStore,
    offset: i64,
    limit: i64,
    include_archived: bool,
) -> hm_contract::ipc::MatchPageReply {
    store.page_view(MatchListQuery {
        offset,
        limit,
        include_archived,
        ..MatchListQuery::default()
    })
}

fn rec(i: i64) -> Value {
    json!({
        "ts": 1_780_000_000_000_i64 + i * 60_000,
        "sourceKey": format!("s:{i}"),
        "result": if i % 2 == 0 { "WON" } else { "LOST" },
        "gameType": "GT_RANKED",
        "formatType": "FT_STANDARD",
        "myClass": "MAGE",
        "oppClass": "PRIEST",
        "oppName": format!("对手甲乙丙#{}", 1000 + i),
        "deckName": "冰火法",
        "turns": 9,
        "durationSec": 420,
    })
}

/// 真实体量的一条战绩：出牌 / 时间轴带中文卡名（约 5–6 KB 紧凑 JSON）。
///
/// 带天梯段位（StarLevel 1–50 轮转、带量程标记），`summary_reply` 的段位折线才有真实的取点量
/// （此前 `rec()` 没有 `rank`，折线取点几乎空跑）。
fn heavy_rec(i: i64) -> Value {
    let mut v = rec(i);
    v["rank"] = json!({ "league": 5, "stars": (i % 50) + 1, "starScale": 50 });
    let played: Vec<Value> = (0..20)
        .map(|k| json!({ "cardId": format!("CORE_EX1_{k:03}"), "name": format!("大法师安东尼达斯{k}"), "count": 1 }))
        .collect();
    let timeline: Vec<Value> = (0..40)
        .map(|k| json!({ "turn": k / 2, "side": if k % 2 == 0 { "me" } else { "opp" }, "cardId": format!("TIME_{k:03}"), "name": format!("时光流汇扫荡者{k}") }))
        .collect();
    v["myPlayed"] = Value::Array(played.clone());
    v["oppPlayed"] = Value::Array(played);
    v["timeline"] = Value::Array(timeline);
    v["deckCode"] = json!("AAECAf0EHpYFlwWgBYoH7AfAuQPUvgPpvgPxvgOfwQPW0wOo3gP05QPE9gPu9gOBnwSIoASxoASyoATnoASBrQSDrQSWtwSNyQTQ+QXR+QXl+QXt+QX0+QUAAA==");
    v
}

/// 没有 `sourceKey` 的旧记录（去重键要把双方出牌 JSON 序列化后再 SHA-256，「含归档」的范围每次都为
/// 活动集逐条算一遍）。
fn legacy_heavy_rec(i: i64) -> Value {
    let mut v = heavy_rec(i);
    if let Some(obj) = v.as_object_mut() {
        obj.remove("sourceKey");
    }
    v
}

fn build_big_userdata(root: &Path, active: usize, archived: usize) -> PathBuf {
    build_userdata_with(root, active, archived, heavy_rec)
}

fn build_userdata_with(
    root: &Path,
    active: usize,
    archived: usize,
    make: fn(i64) -> Value,
) -> PathBuf {
    let file = root.join("matches.json");
    let mut arch = String::new();
    for i in 0..archived as i64 {
        let v = hm_data::matches::sanitize_match_record(&make(i)).expect("合法");
        arch.push_str(&serde_json::to_string(&v).expect("json"));
        arch.push('\n');
    }
    let archive_bytes = arch.len();
    let archive_sha256 = hm_core::util::sha256_hex(arch.as_bytes());
    std::fs::write(root.join("matches.archive.jsonl"), arch).expect("写归档");
    let recs: Vec<_> = (archived as i64..(archived + active) as i64)
        .map(|i| hm_data::matches::sanitize_match_record(&make(i)).expect("合法"))
        .collect();
    let bytes = hm_data::fs::to_json_bytes(&recs, Some(1)).expect("json");
    eprintln!(
        "BENCH_INPUT {}",
        json!({
            "active": active, "archived": archived,
            "activeBytes": bytes.len(), "archiveBytes": archive_bytes,
            "activeSha256": hm_core::util::sha256_hex(&bytes),
            "archiveSha256": archive_sha256,
        })
    );
    std::fs::write(&file, bytes).expect("写快照");
    file
}

#[test]
#[cfg(any(windows, target_os = "linux"))]
fn current_process_reports_nonzero_resident_memory() {
    let sample = process_memory::read().expect("当前进程内存计数可读");
    assert!(
        sample.resident_bytes > 0,
        "当前测试进程的驻留内存不能静默变成 0"
    );
    // Linux 的 VmHWM 随 VmRSS 每次增长同步抬高，峰值不会低于当前值。
    #[cfg(target_os = "linux")]
    assert!(sample.peak_resident_bytes >= sample.resident_bytes);
    // Windows 的 `PeakWorkingSetSize` 由内存管理器惰性更新：同一二进制里并行用例猛分配、全机内存
    // 吃紧时，它会短暂落后于同一次读数里的 `WorkingSetSize`（全工作区并行跑时实测过一次），
    // 所以这里只钉「峰值可读且非零」，不比两者大小。
    #[cfg(windows)]
    assert!(
        sample.peak_resident_bytes > 0,
        "当前测试进程的峰值驻留内存不能静默变成 0"
    );
    #[cfg(windows)]
    assert!(sample.private_commit_bytes.is_some_and(|bytes| bytes > 0));
}

fn archived_env() -> usize {
    std::env::var("B4_ARCHIVED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000)
}

/// 渲染层单页条数：战绩页按 200 条一页拉，基准按同一
/// 口径量（此前按 50 条量，与生产差 4 倍）。
const PAGE: i64 = 200;

fn time<R>(label: &str, f: impl FnOnce() -> R) -> (R, Duration) {
    let t = Instant::now();
    let out = f();
    let took = t.elapsed();
    eprintln!("{label}: {took:?}");
    process_memory::report(label, Some(took.as_secs_f64() * 1000.0));
    (out, took)
}

/// CSV 生产路径分段：锁内快照、锁外记录与去重、CSV 编码；与查询缓存基准使用同一份输入。
fn csv_snapshot_bench(make: fn(i64) -> Value) {
    let dir = tempfile::tempdir().expect("临时目录");
    let archived = archived_env();
    let file = build_userdata_with(dir.path(), 2000, archived, make);
    process_memory::report("csv-fixture-ready", None);
    let (store, _) = time("csv open", || MatchStore::open(&file, opts()));
    let (snapshot, _) = time("csv snapshot", || store.export_snapshot(true));
    let ((records, error), _) = time("csv records", || snapshot.into_csv_records());
    assert!(error.is_none(), "{error:?}");
    assert_eq!(records.len(), 2000 + archived);
    let (csv, _) = time("csv encode", || {
        hm_data::matches::matches_to_csv(&records, LocalTz::Fixed(480))
    });
    assert_eq!(csv.lines().count(), records.len() + 1);
    eprintln!(
        "BENCH_OUTPUT {}",
        json!({
            "records": records.len(), "csvBytes": csv.len(),
            "csvSha256": hm_core::util::sha256_hex(csv.as_bytes()),
        })
    );
    drop((records, csv));
    process_memory::report("csv-store-retained", None);
}

#[test]
#[ignore = "体量基准：CSV 导出，固定 2000 活动 + B4_ARCHIVED 归档"]
fn bench_csv_export_snapshot() {
    csv_snapshot_bench(heavy_rec);
}

#[test]
#[ignore = "体量基准：无 sourceKey 旧记录的 CSV 导出"]
fn bench_csv_export_legacy_snapshot() {
    csv_snapshot_bench(legacy_heavy_rec);
}

#[test]
#[ignore = "体量基准：cargo test --release -- --ignored --nocapture"]
fn bench_matches_volume() {
    let dir = tempfile::tempdir().expect("临时目录");
    let archived = archived_env();
    let file = build_big_userdata(dir.path(), 2000, archived);
    let memory_before = process_memory::report("fixture-ready", None);
    let (mut store, _) = time("open", || MatchStore::open(&file, opts()));
    let (p, _) = time("page(不含归档) 首次", || {
        page_at(&mut store, 0, PAGE, false)
    });
    eprintln!("  total={} archived={:?}", p.total, p.archived);
    // 已验证的小索引应跨重开复用；纯活动首页不应为 archived_count 再解析整份 JSONL。
    drop(store);
    let (mut store, _) = time("reopen（活动集合未变）", || {
        MatchStore::open(&file, opts())
    });
    let (reopened, _) = time(
        "重开后 page(不含归档) 首次（查询索引命中）",
        || page_at(&mut store, 0, PAGE, false),
    );
    assert_eq!(reopened.archived, p.archived);
    assert_eq!(reopened.total, p.total);
    time("page(不含归档) ×10", || {
        for _ in 0..10 {
            let _ = page_at(&mut store, 0, PAGE, false);
        }
    });
    let (p, _) = time("page(含归档) 首次", || {
        page_at(&mut store, 0, PAGE, true)
    });
    eprintln!("  total={}", p.total);
    time(
        "page(含归档) ×10（「加载更早」连点十次）",
        || {
            for k in 0..10 {
                let _ = page_at(&mut store, PAGE * k, PAGE, true);
            }
        },
    );
    let (s, _) = time("summary(含归档) 首次", || store.summary(None, true));
    eprintln!("  total={}", s.total);
    // 战绩页带筛选的摘要、原型对阵矩阵、卡组库一屏 200 套各算一次战绩
    let filter = hm_data::matches::filter::MatchFilter {
        result: Some("WON".to_string()),
        my_class: Some("MAGE".to_string()),
        ..hm_data::matches::filter::MatchFilter::default()
    };
    let (s, _) = time("summary(含归档, 带筛选) 首次", || {
        store.summary(Some(&filter), true)
    });
    eprintln!("  total={}", s.total);
    time("summary(含归档, 带筛选) 命中缓存", || {
        store.summary(Some(&filter), true)
    });
    // `get-match-summary` 的回包 = 摘要本体 + 逐局序列（段位折线 / MMR 曲线 / 月度趋势…），整段持 matches 锁
    summary_reply_timings(&mut store, &filter);
    let label_of = |_: &str| -> Option<hm_data::archetypes::db::ArchetypeLabel> { None };
    let (m, _) = time("archetype_matrix(含归档)", || {
        store.archetype_matrix(None, true, &label_of)
    });
    eprintln!("  rows={} total={}", m.rows.len(), m.total);
    time(
        "deck_stats ×200（卡组库一屏 200 套，各不相同）",
        || {
            for k in 0..200 {
                let code = format!("AAECAf0E{k:04}");
                let name = format!("卡组{k}");
                let _ = store.deck_stats(&code, Some(name.as_str()));
            }
        },
    );
    let (all, _) = time("all_records(含归档) + CSV", || {
        let all = store.all_records(true);
        let _csv = hm_data::matches::matches_to_csv(&all, LocalTz::Fixed(480));
        all.len()
    });
    eprintln!("  rows={all}");
    if let (Some(before), Some(after)) = (
        memory_before,
        process_memory::report("store-retained", None),
    ) {
        eprintln!(
            "驻留内存变化 {:.2} MiB（基准进程整体，含分配器保留；非应用主进程）",
            (after.resident_bytes as i128 - before.resident_bytes as i128) as f64 / 1_048_576.0
        );
    }
}

/// `summary_reply` 的计时——本体已缓存时的首次派生、回包命中、带筛选首次，以及**每局落库后的首次**
/// （本体与回包一起作废、整份现算：生产里每局一次的真实代价）。性能判据：命中远低于
/// `page(含归档)` 单次；落库后首次若接近百毫秒级即视为退化。
fn summary_reply_timings(store: &mut MatchStore, filter: &hm_data::matches::filter::MatchFilter) {
    let (r, _) = time(
        "summary_reply(含归档) 首次（本体已缓存）",
        || store.summary_reply(None, true),
    );
    eprintln!(
        "  total={} rankPoints={} omitted={}",
        r.total,
        r.rank_series.as_ref().map_or(0, |s| s.points.len()),
        r.rank_series.as_ref().map_or(0, |s| s.omitted)
    );
    time("summary_reply(含归档) 命中缓存", || {
        store.summary_reply(None, true)
    });
    time("summary_reply(含归档, 带筛选) 首次", || {
        store.summary_reply(Some(filter), true)
    });
    time("summary_reply(含归档, 带筛选) 命中缓存", || {
        store.summary_reply(Some(filter), true)
    });
    store.append_unique(&heavy_rec(2_000_000)).expect("落库");
    time(
        "落库后 summary_reply(含归档) 首次（本体与回包都作废，整份现算）",
        || store.summary_reply(None, true),
    );
    time("落库后 summary_reply(不含归档) 首次", || {
        store.summary_reply(None, false)
    });
    time("落库后 summary_reply(含归档) 命中缓存", || {
        store.summary_reply(None, true)
    });
}

/// 基准的旧记录变体：活动集与归档全是没有 `sourceKey` 的旧记录——去重键要把双方出牌 JSON 序列化后再
/// SHA-256（release 约 120 µs / 条）。
///
/// 修复前实测：`scope(true)` **每次**为活动集 2000 条重算一遍（≈245 ms，持 matches 锁），不只是首次——每次
/// 落库后、每个新筛选、每次 `page(含归档)` / `archetype_matrix(含归档)` / 归档行 `find_record` 都再付；`set_note` /
/// `patch_missing_sidecar` 按键找活动集那一条也逐条现算。
///
/// 修后活动集键做内存增量记忆（不改写 `sourceKey`、不改落盘格式）：第一次含归档的取数现建一次（并进
/// 「page(含归档) 首次」，那一行仍以加载归档缓存的 1 万条 legacy 键为主，≈3.7 s 一次性），之后由写入点增量维护。
/// 期望（`--release`，编排者实跑后把实测回填到这里与文件头）：
///
/// | 项 | 修复前 | 期望（修后） | 实测 |
/// | --- | --- | --- | --- |
/// | page(含归档) 首次 | 3.71 s | ≈3.7 s（一次性：归档缓存 + 记忆现建） | 待回填 |
/// | summary(含归档) 首次 | 263.9 ms | 首次后 < 30 ms（≈ 主路径 25 ms） | 待回填 |
/// | summary_reply(含归档) 首次（本体已缓存） | 254.7 ms | < 15 ms（≈ 主路径 9.9 ms） | 待回填 |
/// | summary_reply(含归档, 带筛选) 首次 | 278.5 ms | < 15 ms | 待回填 |
/// | 落库后 summary_reply(含归档) 首次 | 274.0 ms | < 40 ms（≈ 主路径 31 ms） | 待回填 |
/// | page(含归档) ×10 | 未测（推算 ≈2.5 s） | ≈ 主路径 100 ms | 待回填 |
/// | 「加载更早」游标翻页 ×10 | 未测 | < 150 ms | 待回填 |
/// | archetype_matrix(含归档) | 未测（推算 ≈270 ms） | < 30 ms（≈ 主路径 26 ms） | 待回填 |
/// | find_record(归档行, 含归档) | 未测（推算 ≈490 ms） | < 15 ms | 待回填 |
/// | set_note（旧记录） | 未测（推算 ≈245 ms） | < 10 ms（WAL fsync 为主） | 待回填 |
/// | 改笔记后 summary_reply(含归档) 首次 | 未测（≈ 落库后 274 ms） | < 40 ms | 待回填 |
///
/// 判据：记忆建好之后，上面每一项都不应再出现「≈245 ms × 次数」的台阶；若仍接近百毫秒级，说明有调用点绕开了记忆。
#[test]
#[ignore = "体量基准：cargo test --release -- --ignored --nocapture"]
fn bench_summary_reply_legacy_records() {
    let dir = tempfile::tempdir().expect("临时目录");
    let archived = archived_env();
    let file = build_userdata_with(dir.path(), 2000, archived, legacy_heavy_rec);
    process_memory::report("legacy-fixture-ready", None);
    let (mut store, _) = time("open（旧记录）", || MatchStore::open(&file, opts()));
    time("page(含归档) 首次（旧记录）", || {
        page_at(&mut store, 0, PAGE, true)
    });
    time("summary(含归档) 首次（旧记录）", || {
        store.summary(None, true)
    });
    let filter = hm_data::matches::filter::MatchFilter {
        result: Some("WON".to_string()),
        ..hm_data::matches::filter::MatchFilter::default()
    };
    summary_reply_timings(&mut store, &filter);
    legacy_scope_timings(&mut store);
}

/// 旧记录路径上 `summary_reply` 之外每次都要「含归档」范围或按键找活动集的调用（修复前每次 ≈245 ms
/// 或更多，基准此前没测）。期望见 [`bench_summary_reply_legacy_records`] 的表。
fn legacy_scope_timings(store: &mut MatchStore) {
    time(
        "page(含归档) ×10（旧记录，「加载更早」按偏移连点十次）",
        || {
            for k in 0..10 {
                let _ = page_at(store, PAGE * k, PAGE, true);
            }
        },
    );
    // 游标翻页：渲染层带着已持有的最旧一行的行键和首页修订号要更早的一页
    time(
        "「加载更早」游标翻页 ×10（旧记录，含归档）",
        || {
            let mut page = page_at(store, 0, PAGE, true);
            for _ in 0..10 {
                let Some(oldest) = page.records.first() else {
                    break;
                };
                let cursor = oldest.record_key.clone();
                page = store.page_view(MatchListQuery {
                    limit: PAGE,
                    include_archived: true,
                    before: Some(cursor.as_str()),
                    base_revision: Some(page.revision),
                    ..MatchListQuery::default()
                });
            }
        },
    );
    let label_of = |_: &str| -> Option<hm_data::archetypes::db::ArchetypeLabel> { None };
    let (m, _) = time("archetype_matrix(含归档)（旧记录）", || {
        store.archetype_matrix(None, true, &label_of)
    });
    eprintln!("  rows={} total={}", m.rows.len(), m.total);
    // 归档里最旧的一局（不在活动集）：先在活动集按键找一遍，再在含归档的范围里找
    let archived_key = hm_data::matches::match_record_key(
        &hm_data::matches::sanitize_match_record(&legacy_heavy_rec(0)).expect("合法"),
    );
    let (found, _) = time("find_record(归档行, 含归档)（旧记录）", || {
        store.find_record(&archived_key, true).is_some()
    });
    eprintln!("  found={found}");
    let note_key = format!("ts:{}", store.list()[1000].ts);
    time(
        "set_note（旧记录，按 ts: 键找活动集中间一条）",
        || store.set_note(&note_key, "复盘").expect("写笔记"),
    );
    time("改笔记后 summary_reply(含归档) 首次", || {
        store.summary_reply(None, true)
    });
}

/// 满 2000 条之后的「每局一次」：新局落库 → 最旧一条滚进归档 → 渲染层随即拉
/// `get-match-page`（不含归档）。测的是这一次 page() 持 matches 锁的时长。
#[test]
#[ignore = "体量基准：cargo test --release -- --ignored --nocapture"]
fn bench_page_after_each_new_match() {
    let dir = tempfile::tempdir().expect("临时目录");
    let archived = archived_env();
    let file = build_big_userdata(dir.path(), 2000, archived);
    process_memory::report("incremental-fixture-ready", None);
    let mut store = MatchStore::open(&file, opts());
    // 预热：索引落盘、缓存就绪（稳态）
    let _ = page_at(&mut store, 0, PAGE, false);
    time("稳态 page(不含归档)", || {
        page_at(&mut store, 0, PAGE, false)
    });
    time("list()", || store.list().len());
    for round in 0..3 {
        let i = 1_000_000 + round;
        let (_, landed) = time(&format!("第 {} 局落库", round + 1), || {
            store.append_unique(&heavy_rec(i)).expect("落库")
        });
        let _ = landed;
        let (p, _) = time(
            &format!("第 {} 局后 page(不含归档)", round + 1),
            || page_at(&mut store, 0, PAGE, false),
        );
        eprintln!("  archived={:?}", p.archived);
    }
    // 含归档也走一遍：缓存已加载时应当是增量的
    for round in 3..5 {
        let i = 1_000_000 + round;
        store.append_unique(&heavy_rec(i)).expect("落库");
        time(&format!("第 {} 局后 page(含归档)", round + 1), || {
            page_at(&mut store, 0, PAGE, true)
        });
    }
    process_memory::report("incremental-store-retained", None);
}

/// 满 2000 条后每局一次的滚动归档必须**增量**更新索引——旧实现 size 一变就在下一次
/// `page(不含归档)` 里整份重读归档（1 万条实测 4–5 s，持 matches 锁）。
///
/// 判据不靠计时：滚动之后把归档**正文**里已有的行换成等长的垃圾（size 不变），
/// 增量实现从不重读，局数照旧；整份重读的实现会读出更少的条数。
#[test]
fn trim_updates_archive_index_incrementally() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = build_big_userdata(dir.path(), 2000, 30);
    let archive = dir.path().join("matches.archive.jsonl");
    let mut store = MatchStore::open(&file, opts());
    assert_eq!(page_at(&mut store, 0, 50, false).archived, Some(30));
    let first = store.page_view(MatchListQuery {
        limit: PAGE,
        ..MatchListQuery::default()
    });
    let first_bytes = serde_json::to_vec(&first).expect("首页 JSON").len();
    assert_eq!(first.records.len(), PAGE as usize);
    assert!(first_bytes <= 200 * 1024, "200行首页 {first_bytes} bytes");
    store.append_unique(&heavy_rec(1_000_000)).expect("落库");
    let delta = store.page_view(MatchListQuery {
        limit: PAGE,
        since_revision: Some(first.revision),
        oldest_key: first.records.first().map(|r| r.record_key.as_str()),
        ..MatchListQuery::default()
    });
    let delta_bytes = serde_json::to_vec(&delta).expect("增量 JSON").len();
    assert!(!delta.reset);
    assert_eq!(delta.records.len(), 1, "新局不重拉已有200行");
    assert!(
        delta.removed_keys.iter().any(|key| key == "source:s:30"),
        "滚动归档行离开活动集"
    );
    assert!(delta_bytes <= 50 * 1024, "单局增量 {delta_bytes} bytes");
    eprintln!("H05: 200行首页={first_bytes} bytes, 单局增量={delta_bytes} bytes");
    // 第 1 行换成等长空白：真去重读的实现会少一条
    let text = std::fs::read(&archive).expect("读");
    let first_nl = text.iter().position(|b| *b == b'\n').expect("有行");
    let mut patched = text.clone();
    for b in &mut patched[..first_nl] {
        *b = b' ';
    }
    std::fs::write(&archive, &patched).expect("写");
    assert_eq!(
        page_at(&mut store, 0, 50, false).archived,
        Some(31),
        "滚动后应增量 +1（不应整份重读归档）"
    );
    // 索引也已落盘：重开 store 不重读也是 31
    let index = hm_data::matches::match_archive_index_path(&archive);
    let on_disk: Value =
        serde_json::from_str(&std::fs::read_to_string(index).expect("索引")).expect("json");
    assert_eq!(on_disk["total"], json!(31));
    assert_eq!(
        on_disk["size"],
        json!(std::fs::metadata(&archive).expect("stat").len())
    );
}

/// 同一局同时出现在活动集与归档（恢复旧备份 / 「归档已写、Trim WAL 未写」的崩溃窗口）
/// 时，含归档的列表与汇总按 `match_record_key` 去重、活动集优先。
#[test]
fn records_in_scope_dedupes_active_over_archive() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    {
        let mut s = MatchStore::open(&file, opts());
        for i in 0..5 {
            s.append_unique(&rec(i)).expect("append");
        }
    }
    // 归档里有 3 条：其中 2 条与活动集同键（s:0 / s:1），1 条只在归档（s:-1）；s:-1 还重复了一次
    let mut arch = String::new();
    for i in [-1, 0, 1, -1] {
        let v = hm_data::matches::sanitize_match_record(&rec(i)).expect("合法");
        arch.push_str(&serde_json::to_string(&v).expect("json"));
        arch.push('\n');
    }
    std::fs::write(dir.path().join("matches.archive.jsonl"), arch).expect("写归档");
    let mut s = MatchStore::open(&file, opts());
    let all = s.all_records(true);
    let mut keys: Vec<String> = all.iter().map(hm_data::matches::match_record_key).collect();
    assert_eq!(keys.len(), 6, "5 条活动 + 1 条只在归档：{keys:?}");
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), 6);
    assert_eq!(page_at(&mut s, 0, 50, true).total, 6);
    assert_eq!(s.summary(None, true).total, 6);
    // 归档索引与范围同口径去重——「已归档 N 局」= 勾上「含归档」后实际多出的局数
    assert_eq!(
        s.archived_count(),
        1,
        "s:0 / s:1 在活动集里、s:-1 两行算一局"
    );
    let active_only = page_at(&mut s, 0, 50, false);
    assert_eq!(
        active_only.total + active_only.archived.expect("archived"),
        page_at(&mut s, 0, 50, true).total
    );
    let months_total: i64 = s.archive_months().values().map(|b| b.total).sum();
    assert_eq!(months_total, 1, "按月胜负也不重复计");
}

/// 恢复一份不含归档的备份（备份时还没滚动过）——现存归档（其中的记录在备份快照里仍在活动集）要一并挪进
/// 回滚目录，否则同一局同时在活动集与归档里，且之后每次滚动还会把它们再归档一遍。
#[test]
fn restoring_a_backup_without_archive_does_not_duplicate_records() {
    use hm_data::fs::backup::BACKUP_USER_DATA_FILES;
    use hm_data::fs::restore::{apply_pending_restore, prepare_restore, stage_restore};
    let dir = tempfile::tempdir().expect("临时目录");
    let ud = dir.path().join("ud");
    std::fs::create_dir_all(&ud).expect("mkdir");
    let file = ud.join("matches.json");
    {
        let mut s = MatchStore::open(&file, opts());
        for i in 0..1990 {
            s.append_unique(&rec(i)).expect("append");
        }
    }
    let (backup, _) = hm_data::fs::backup::publish_backup(
        &dir.path().join("pkgs"),
        &ud,
        "test",
        "2026-11-07T00:00:00.000Z",
        1,
        "",
        &[],
        |staging| {
            hm_data::fs::backup::backup_copy_user_data_files(
                &["matches.json", "matches.json.wal"],
                &ud,
                staging,
            )
        },
    )
    .expect("不含归档的备份");
    {
        let mut s = MatchStore::open(&file, opts());
        for i in 1990..2020 {
            s.append_unique(&rec(i)).expect("append");
        }
        assert_eq!(s.archived_count(), 20, "20 条滚进了归档");
    }
    let prepared = prepare_restore(
        &BACKUP_USER_DATA_FILES,
        &backup,
        &ud,
        &hm_data::restore_checks::body_checkers(),
    )
    .expect("预览")
    .expect("有内容");
    stage_restore(prepared).expect("确认");
    apply_pending_restore(&ud).expect("换入");
    let mut s = MatchStore::open(&file, opts());
    assert_eq!(s.len(), 1990);
    assert_eq!(s.archived_count(), 0, "旧归档随恢复挪进回滚目录");
    assert_eq!(s.summary(None, true).total, 1990);
}

/// 清除后仍能有界按来源族 / legacy 时间桶查询；保留摘要的磁盘成本单独列出。
#[test]
#[ignore = "release 体量测量：2,000 活动 + 10,000 归档，含备份与实际写盘"]
fn bench_clear_identity_boundary() {
    use hm_data::matches::pending::PENDING_MATCHES_FILE;
    use hm_data::matches::service::{MatchLanded, MatchService};

    for (label, make) in [
        ("source", heavy_rec as fn(i64) -> Value),
        ("legacy", legacy_heavy_rec as fn(i64) -> Value),
    ] {
        let dir = tempfile::tempdir().expect("临时目录");
        let total = 12_000;
        let file = build_userdata_with(dir.path(), 2_000, 10_000, make);
        let pending = dir.path().join(PENDING_MATCHES_FILE);
        let open = || MatchService::open(&file, &pending, opts());
        let service = open();
        process_memory::report(&format!("clear-{label}-before"), None);
        let (cleared, _) = time(&format!("clear-{label}-transaction"), || {
            service.clear(1_790_000_000_000, "2026-10-27T00:00:00.000Z", "bench")
        });
        assert!(cleared.ok, "{cleared:?}");
        let bytes = std::fs::read(&pending).expect("清除摘要");
        let metadata: Value = serde_json::from_slice(&bytes).expect("JSON");
        let identities: usize = metadata["catchupClearedMatches"]["matches"]
            .as_object()
            .expect("身份族")
            .values()
            .map(|v| v.as_array().expect("身份列表").len())
            .sum();
        assert_eq!(identities, total);
        assert!(bytes.len() < total * 750, "不保留明细体量");
        time(&format!("clear-{label}-checkpoint"), || {
            service.flush().expect("检查点")
        });
        assert_eq!(std::fs::read(&pending).expect("检查点后身份"), bytes);
        drop(service);
        let (reopened, _) = time(&format!("clear-{label}-reopen"), open);
        time(&format!("clear-{label}-replay-{total}"), || {
            for i in 0..total as i64 {
                let mut row = make(i);
                // 来源键允许重新锚定日期；无来源的旧记录只按原 legacy 键精确去重。
                if label == "source" {
                    row["ts"] = json!(1_900_000_000_000_i64 + i);
                }
                assert_eq!(
                    reopened.on_match(&row, true),
                    MatchLanded::default(),
                    "{label} {i}"
                );
            }
        });
        assert!(reopened.snapshot().matches.is_empty());
        if label == "legacy" {
            // 不再按相近时刻猜测来源身份：新来源键不能被已清除的 legacy 键误拦。
            let mut upgraded = make(0);
            upgraded["sourceKey"] = json!("upgraded:0");
            assert!(reopened.on_match(&upgraded, true).appended);
        }
        let mut unseen = heavy_rec(total as i64);
        unseen["ts"] = json!(1_700_000_000_000_i64);
        assert!(reopened.on_match(&unseen, true).appended);
        eprintln!(
            "CLEAR_IDENTITY_SAMPLE {}",
            json!({
                "kind": label, "records": total, "pendingBytes": bytes.len(),
                "pendingSha256": hm_core::util::sha256_hex(&bytes),
                "bytesPerIdentity": bytes.len() as f64 / total as f64,
            })
        );
    }
}
