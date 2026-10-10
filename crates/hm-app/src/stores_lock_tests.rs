//! `Stores` 锁序的回归测试（A2-04 = C1-02）。
//!
//! std `RwLock` 在有写者排队时挡住新读者（写优先，防写者饿死）。于是两把锁只要有一处
//! 「先 A 后 B」、另一处「先 B 后 A」，哪怕两边都只是读锁，再各来一个排队的写者就能成环。
//! 生产里的写者一直都在：每次 `flush_now` 的 `schedule_constructed_refresh`（cloud_state 写锁）、
//! 竞技场期间每帧的 `ensure_arena_class_stats`、卡库下载 / 切语言（cards 写锁）。
//!
//! 这里的死锁判定一律**限时**：修复回退时测试在超时后变红，不会把 CI 挂死
//! （卡死的线程泄漏到测试进程退出为止，它们只阻塞、不占 CPU）。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use super::{test_stores, ArenaOfferInput, ConstructedInput, Stores};

/// 死锁判定的等待上限：远大于任何一次正常完成的耗时（debug 构建、4 核满载也够）。
const DEADLOCK_TIMEOUT: Duration = Duration::from_secs(10);

/// 收 `n` 条完成信号，最多等 `timeout`；返回按完成顺序排列的名字。
fn wait_for(rx: &mpsc::Receiver<&'static str>, n: usize, timeout: Duration) -> Vec<&'static str> {
    let deadline = Instant::now() + timeout;
    let mut done = Vec::new();
    while done.len() < n {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(name) => done.push(name),
            Err(_) => break,
        }
    }
    done
}

/// 带一个进行中竞技场轮次的存储（`arena_runs_view` 未命中时才会真的去构建轮次行）。
fn stores_with_run() -> (tempfile::TempDir, Arc<Stores>) {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    stores.with_arena(|a| {
        a.begin_run(
            Some("draft:1"),
            Some(hm_data::clock::system_now_ms()),
            false,
        );
    });
    (dir, stores)
}

/// A2 的真函数复现改成回归：`arena_runs_payload`（旧实现持 memo 构建、构建里读 cloud_state）
/// 与 `cloud_shard`（旧实现持 cloud_state 读锁再取 memo）反序，加一个排队的 cloud_state 写者
/// 即三线程成环。测试线程只用 `with_matches` 占住 matches 锁来**排定先后**：
/// 让 `arena_runs_payload` 停在构建里（`build_arena_run_rows` 先取 matches 再读 cloud_state）。
#[test]
fn arena_view_cloud_shard_and_cloud_writer_do_not_deadlock() {
    let (dir, stores) = stores_with_run();
    let (tx, rx) = mpsc::channel::<&'static str>();
    stores.with_matches(|_| {
        // T_b：memo 未命中 → 构建 → 卡在 with_matches
        let (s, tx_b) = (Arc::clone(&stores), tx.clone());
        std::thread::spawn(move || {
            let _ = s.arena_runs_payload(true);
            let _ = tx_b.send("arena_runs_payload");
        });
        settle();
        // T_a：cloud_shard
        let (s, tx_a) = (Arc::clone(&stores), tx.clone());
        std::thread::spawn(move || {
            let _ = s.cloud_shard_enabled(true);
            let _ = tx_a.send("cloud_shard");
        });
        settle();
        // W：cloud_state 写者（生产里是每帧的 schedule_constructed_refresh）
        let (s, tx_w) = (Arc::clone(&stores), tx.clone());
        std::thread::spawn(move || {
            s.with_cloud_state_mut_for_test(|st| st.degraded = !st.degraded);
            let _ = tx_w.send("cloud_state writer");
        });
        settle();
    });
    // 放开 matches：旧实现里 T_b 接着读 cloud_state → 被排队的 W 挡住 → 成环
    let done = wait_for(&rx, 3, DEADLOCK_TIMEOUT);
    if done.len() < 3 {
        std::mem::forget(dir); // 卡死的线程还握着存储，别在它们脚下删目录
        panic!("memo ↔ cloud_state 锁环：限时内只完成了 {done:?}");
    }
}

/// AC-S5（C9）：慢机 / CI 的时间放大系数，读 `HM_TEST_TIME_SCALE`（正数，缺省 1）。
/// 乘到压测的 `run_for` 与 `stall` 上，两者同比放大，判死锁的相对口径不变；也乘到 [`settle`] 上。
/// CI 在 rust.yml 的测试步骤上设（ubuntu 3、windows 4）。
fn time_scale() -> f64 {
    std::env::var("HM_TEST_TIME_SCALE")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(1.0)
}

/// 测试线程「排先后」的墙钟等待：给刚起的线程留时间走到锁前（[`SETTLE`] × [`time_scale`]）。
/// 只影响排序是否到位，不影响判定上限：等得不够时回归可能漏报，不会误报。
fn settle() {
    std::thread::sleep(SETTLE.mul_f64(time_scale()));
}

/// [`settle`] 的基准时长（系数 1 时）。
const SETTLE: Duration = Duration::from_millis(200);

/// 压测里的一个动作：名字 + 循环体。
type Worker = (&'static str, Box<dyn Fn() + Send>);

/// 压测骨架：`workers` 各自循环跑一个动作，`stop` 置位后退出；`run_for` 之后检查进度。
///
/// 返回每个动作完成的次数。任一动作在最后 `stall` 时长内毫无进展即判死锁（panic）。
fn stress(
    name: &str,
    workers: Vec<Worker>,
    run_for: Duration,
    stall: Duration,
    keep_alive: tempfile::TempDir,
) -> Vec<u64> {
    let scale = time_scale();
    let (run_for, stall) = (run_for.mul_f64(scale), stall.mul_f64(scale));
    let stop = Arc::new(AtomicBool::new(false));
    let counters: Arc<Vec<AtomicU64>> =
        Arc::new((0..workers.len()).map(|_| AtomicU64::new(0)).collect());
    let labels: Vec<&'static str> = workers.iter().map(|(l, _)| *l).collect();
    for (i, (_, work)) in workers.into_iter().enumerate() {
        let (stop, counters) = (Arc::clone(&stop), Arc::clone(&counters));
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                work();
                counters[i].fetch_add(1, Ordering::Relaxed);
            }
        });
    }
    let read = || -> Vec<u64> { counters.iter().map(|c| c.load(Ordering::Relaxed)).collect() };
    let started = Instant::now();
    let mut last = read();
    // 逐个动作记「上次有进展」：别的动作还在跑，也照样揪得出单独卡死的那一个
    let mut last_change = vec![Instant::now(); labels.len()];
    while started.elapsed() < run_for {
        std::thread::sleep(Duration::from_millis(50));
        let now = read();
        for (i, (n, l)) in now.iter().zip(&last).enumerate() {
            if n != l {
                last_change[i] = Instant::now();
            } else if last_change[i].elapsed() > stall {
                stop.store(true, Ordering::Relaxed);
                std::mem::forget(keep_alive);
                panic!(
                    "{name}：{} 在 {stall:?} 内毫无进展（死锁），各动作 {labels:?} 计数 {now:?}",
                    labels[i]
                );
            }
        }
        last = now;
    }
    stop.store(true, Ordering::Relaxed);
    // 每个动作都得真的跑起来过（全卡在第一拍也是死锁）
    let final_counts = read();
    for (label, n) in labels.iter().zip(&final_counts) {
        if *n == 0 {
            std::mem::forget(keep_alive);
            // 卡死的线程停不下来；活着的那些随 stop 退出
            panic!("{name}：{label} 一次都没完成（死锁），计数 {final_counts:?}");
        }
    }
    final_counts
}

/// C1 §3.9 的压测改成回归：A 循环 `cloud_shard`，B 循环「抬竞技场版本号 + `arena_season`」
/// （每次都未命中 → 重建轮次行），C 循环写 cloud_state。旧实现在 A + B + C 下几秒内三方停住。
#[test]
fn cloud_shard_arena_rebuild_and_cloud_writer_keep_progressing() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    // 轮次 + 战绩让重建有分量（旧实现里 B 在持 memo 的构建期间读 cloud_state）
    let base = hm_data::clock::system_now_ms() - 40 * 3_600_000;
    stores.with_arena(|a| {
        for i in 0..20_i64 {
            a.begin_run(
                Some(&format!("draft:{i}")),
                Some(base + i * 3_600_000),
                false,
            );
        }
    });
    for i in 0..200_i64 {
        let rec = serde_json::json!({
            "ts": base + i * 600_000,
            "result": if i % 2 == 0 { "WON" } else { "LOST" },
            "gameType": "GT_ARENA",
            "myClass": "MAGE",
            "oppClass": "DRUID",
            "sourceKey": format!("stress:{i}"),
        });
        assert!(stores.on_match(&rec, true).appended, "夹具第 {i} 条落库");
    }
    let (a, b, c) = (
        Arc::clone(&stores),
        Arc::clone(&stores),
        Arc::clone(&stores),
    );
    stress(
        "cloud_shard × 竞技场重建 × cloud_state 写者",
        vec![
            (
                "cloud_shard",
                Box::new(move || {
                    let _ = a.cloud_shard_enabled(true);
                }),
            ),
            (
                "arena_season 重建",
                Box::new(move || {
                    b.bump_arena_revision();
                    let _ = b.arena_season(true);
                }),
            ),
            (
                "cloud_state 写者",
                Box::new(move || {
                    c.with_cloud_state_mut_for_test(|st| st.degraded = !st.degraded);
                    std::thread::sleep(Duration::from_micros(200));
                }),
            ),
        ],
        Duration::from_millis(2_500),
        Duration::from_secs(2),
        dir,
    );
}

/// cards ↔ cloud_state：`build_arena_run_rows`（旧实现先读 cloud_state 再读 cards）与
/// `build_arena_offer`（先 cards 后 cloud_state）反序；两个写者（卡库提交、cloud_state）
/// 排队即成环。职业分表灌大一点，拉长旧实现「持 cloud_state、还没拿 cards」的窗口。
#[test]
fn arena_rows_and_offer_readers_with_queued_writers_do_not_deadlock() {
    let (dir, stores) = stores_with_run();
    stores.with_cloud_state_mut_for_test(|st| {
        for class in 0..12 {
            let table = (0..400)
                .map(|i| {
                    (
                        format!("CARD_{class}_{i}"),
                        hm_data::cloud::parse::ArenaCardCloudStat::default(),
                    )
                })
                .collect();
            st.arena_by_class_normal
                .insert(format!("CLASS_{class}"), table);
        }
    });
    let offer_input = ArenaOfferInput {
        choices: Some(vec!["CS2_029".into(), "CS2_024".into(), "CS2_023".into()]),
        packages: None,
        package_popup: None,
        scene: Some("DRAFT".into()),
    };
    let (r1, r2, w1, w2) = (
        Arc::clone(&stores),
        Arc::clone(&stores),
        Arc::clone(&stores),
        Arc::clone(&stores),
    );
    stress(
        "轮次行 × 三选一 × 两个写者",
        vec![
            (
                "arena_runs_payload 重建",
                Box::new(move || {
                    r1.bump_arena_revision();
                    let _ = r1.arena_runs_payload(true);
                }),
            ),
            (
                "build_arena_offer",
                Box::new(move || {
                    let _ = r2.build_arena_offer(&offer_input, true);
                }),
            ),
            (
                "cards 写者",
                Box::new(move || {
                    w1.with_cards_mut(|_| ());
                    std::thread::sleep(Duration::from_micros(100));
                }),
            ),
            (
                "cloud_state 写者",
                Box::new(move || {
                    w2.with_cloud_state_mut_for_test(|st| st.degraded = !st.degraded);
                    std::thread::sleep(Duration::from_micros(100));
                }),
            ),
        ],
        Duration::from_millis(2_500),
        Duration::from_secs(2),
        dir,
    );
}

/// 每帧的 `schedule_constructed_refresh`：键没变（绝大多数帧）只该要读锁。旧实现每帧都取
/// cloud_state 写锁——既是上面那几个环里常驻的写者，也会在任何读者持锁时把广播任务堵住。
#[test]
fn unchanged_constructed_key_only_needs_the_read_lock() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let input = ConstructedInput {
        preferred_card_ids: vec!["CS2_029".into(), "CS2_024".into()],
        format: "standard".into(),
        hero_class: "MAGE".into(),
        ..ConstructedInput::default()
    };
    assert!(
        stores.schedule_constructed_refresh(input.clone(), false, 1_000),
        "首帧：键变了，排一次刷新"
    );
    let (tx, rx) = mpsc::channel();
    stores.with_cloud_state(|_| {
        let (s, input) = (Arc::clone(&stores), input.clone());
        std::thread::spawn(move || {
            let _ = tx.send(s.schedule_constructed_refresh(input, false, 2_000));
        });
        // 本线程持着读锁：键没变的那一帧必须只凭读锁就返回
        let got = rx.recv_timeout(Duration::from_secs(5));
        assert_eq!(got, Ok(false), "键没变：不排刷新、也不等写锁");
    });
}

/// 竞技场期间每帧的 `ensure_arena_class_stats`：职业分表已齐（或同键拉取在途）时只该要读锁。
/// 旧实现每帧都取 cloud_state 写锁。
#[test]
fn satisfied_arena_class_claim_only_needs_the_read_lock() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    stores.with_cloud_state_mut_for_test(|st| {
        st.arena_by_class_normal
            .insert("MAGE".into(), indexmap::IndexMap::new());
        st.arena_by_class_ug
            .insert("MAGE".into(), indexmap::IndexMap::new());
    });
    let (tx, rx) = mpsc::channel();
    stores.with_cloud_state(|_| {
        let s = Arc::clone(&stores);
        std::thread::spawn(move || {
            let _ = tx.send(s.claim_arena_class_fetch("MAGE", "MAGE@last-patch"));
        });
        let got = rx.recv_timeout(Duration::from_secs(5));
        assert_eq!(got, Ok(None), "两份表都在：不认领、也不等写锁");
    });
    // 缺表时照常认领一次；同键再问不重复认领
    assert_eq!(
        stores.claim_arena_class_fetch("PRIEST", "PRIEST@last-patch"),
        Some((true, true))
    );
    assert_eq!(
        stores.claim_arena_class_fetch("PRIEST", "PRIEST@last-patch"),
        None,
        "同键拉取在途"
    );
}

/// 单线程把每帧 / 竞技场页 / 云刷新会走到的存储入口挨个跑一遍：debug 构建里任何一处反序取锁
/// 都会被 [`crate::lock_order`] 当场报出来（旧实现的 `arena_runs_payload` 持 memo 取 arena、
/// `build_arena_run_rows` 持 cloud_state 取 cards，都会在这里 panic）。
#[test]
fn store_entry_points_follow_the_lock_order() {
    let (_dir, stores) = stores_with_run();
    let _ = stores.arena_runs_payload(true);
    let _ = stores.arena_season(true);
    let _ = stores.arena_season(false);
    let _ = stores.cloud_shard_enabled(true);
    let _ = stores.meta_shard(None);
    let _ = stores.meta_sources_shard(None);
    let _ = stores.cards_db_vm();
    let _ = stores.state_lookups();
    let _ = stores.build_arena_offer(
        &ArenaOfferInput {
            choices: Some(vec!["CS2_029".into(), "CS2_024".into(), "CS2_023".into()]),
            scene: Some("DRAFT".into()),
            ..ArenaOfferInput::default()
        },
        true,
    );
    let _ = stores.schedule_constructed_refresh(
        ConstructedInput {
            preferred_card_ids: vec!["CS2_029".into()],
            format: "standard".into(),
            hero_class: "MAGE".into(),
            ..ConstructedInput::default()
        },
        false,
        1_000,
    );
    let _ = stores.claim_arena_class_fetch("MAGE", "MAGE@last-patch");
    let _ = stores.apply_cloud_settings(&super::SettingsSnapshot {
        cloud_stats_enabled: false,
        ..super::SettingsSnapshot::default()
    });
    let _ = stores.pending_match_writes_vm();
    let _ = stores.store_issues();
    stores.flush_dirty();
}

/// C1-04：每帧的 `arena_season`（`DataPlane::collect`）与竞技场页共用一份 `Arc` 视图——
/// 键没变的连续两帧既不重建、也不深拷贝轮次行；键一变才重建一次。
#[test]
fn arena_view_is_shared_across_frames_without_rebuild_or_copy() {
    let (_dir, stores) = stores_with_run();
    let first = stores.arena_runs_view(true);
    let second = stores.arena_runs_view(true);
    assert!(
        Arc::ptr_eq(&first, &second),
        "键没变：同一份视图（旧实现每帧深拷贝两遍，500 轮 +73 ms / 帧）"
    );
    let (season, total) = stores.arena_season(true);
    let _ = stores.arena_season(true);
    assert_eq!(total, first.rows.len() as i64);
    assert_eq!(season, first.season_vm);
    assert_eq!(stores.arena_runs_builds(), 1, "连续多帧只建一次");
    // 竞技场数据变了（新一抓 / 新一局）：重建一次，之后又是同一份
    stores.bump_arena_revision();
    let third = stores.arena_runs_view(true);
    assert!(!Arc::ptr_eq(&first, &third));
    assert!(Arc::ptr_eq(&third, &stores.arena_runs_view(true)));
    assert_eq!(stores.arena_runs_builds(), 2);
    // 竞技场页的载荷照旧：倒序、按赛季窗口
    let payload = stores.arena_runs_payload(true);
    assert_eq!(payload.as_array().map(Vec::len), Some(1));
}

/// IR2-C-05 / IR2-A-04：`get-arena-runs` 的行以契约类型 [`hm_core::ipc::ArenaRunRow`] 为准——
/// 真实构建出的行（`build_arena_run_rows`：`ArenaRun` 各键 + 逐抓评分 + 宿主派生键）按该类型读回再
/// 写出必须逐键相等。构建处新增 / 改名一个键而契约没跟（渲染层手写形状时 `statsContext` 就这样漂移过），
/// 或类型不符，这里红。
#[test]
fn arena_rows_conform_to_contract() {
    let (_dir, stores) = stores_with_run();
    stores.with_arena(|a| {
        a.add_pick("CS2_029", "Fireball", Some(hm_data::clock::system_now_ms()));
        a.add_pick("CS2_213", "Kodo", Some(hm_data::clock::system_now_ms()));
    });
    stores.bump_arena_revision();
    let payload = stores.arena_runs_payload(true);
    let rows = payload.as_array().expect("轮次行是数组");
    assert!(!rows.is_empty(), "夹具里应有一轮：{payload}");
    for row in rows {
        let typed: hm_core::ipc::ArenaRunRow = serde_json::from_value(row.clone())
            .unwrap_or_else(|e| panic!("轮次行读不回 ArenaRunRow：{e}\n{row}"));
        assert_eq!(
            serde_json::to_value(&typed).expect("序列化"),
            *row,
            "轮次行与契约 ArenaRunRow 不逐键相等（有未声明的键或缺省口径不同）"
        );
    }
    let first = rows[0].as_object().expect("对象");
    assert_eq!(
        first.get("picks").and_then(|p| p.as_array()).map(Vec::len),
        Some(2),
        "逐抓评分覆盖到 picks：{payload}"
    );
    // WASM 批 1：竞技场页此前现算的口径随行下发（曲线 8 档、合计即两抓；无 deck 取 picks 张数；
    // 进行中 0 胜不上色、不进高胜列表）
    let curve: Vec<i64> = first
        .get("curve")
        .and_then(|c| c.as_array())
        .map(|c| c.iter().filter_map(serde_json::Value::as_i64).collect())
        .unwrap_or_default();
    assert_eq!(
        (curve.len(), curve.iter().sum::<i64>()),
        (8, 2),
        "{payload}"
    );
    assert_eq!(first.get("displayCount"), Some(&serde_json::json!(2)));
    assert!(first.get("tone").is_none(), "进行中 0 胜不上色：{payload}");
    assert!(first.get("highWinRank").is_none());
}

/// A2-08：存储 flush 一拍（写盘防抖 / 竞技场静默窗 / 重试队列）**不 await 云刷新**——一轮云统计
/// 7+ 个端点顺序出网（单端点超时 15 s），内联等待期间静默窗不提交、脏数据不落盘、重试队列不重投。
/// 一拍只拿得到 [`super::FlushHost`]：云刷新只能经同步的 `spawn_constructed_cloud_refresh`「另起」
/// （类型上就没有可 await 的云 future）。这里用记录桩驱动真 `store_flush_tick`：合并窗到期且开着云统计
/// 才另起一轮、到期即消费；关着云统计不起；一拍照常走完（`since_retry` 计数）。
/// 每拍经 supervisor 隔离 panic 的行为见 `supervise.rs` 的 `async_tick_catches_a_panic_after_an_await_point`。
#[test]
fn store_flush_tick_spawns_the_cloud_round_and_never_awaits_it() {
    struct Host {
        cloud: bool,
        spawned: AtomicU64,
    }
    impl super::FlushHost for Host {
        fn cloud_stats_enabled(&self) -> bool {
            self.cloud
        }
        fn spawn_constructed_cloud_refresh(&self) {
            self.spawned.fetch_add(1, Ordering::SeqCst);
        }
        fn broadcast(&self) {}
    }
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let mut since_retry = 0u32;
    let on = Host {
        cloud: true,
        spawned: AtomicU64::new(0),
    };
    stores.constructed_due.store(1, Ordering::SeqCst);
    tauri::async_runtime::block_on(super::store_flush_tick(&on, &stores, &mut since_retry));
    assert_eq!(
        on.spawned.load(Ordering::SeqCst),
        1,
        "合并窗到期：另起一轮云刷新"
    );
    assert_eq!(since_retry, 1, "一拍照常走完，不等云刷新");
    tauri::async_runtime::block_on(super::store_flush_tick(&on, &stores, &mut since_retry));
    assert_eq!(
        on.spawned.load(Ordering::SeqCst),
        1,
        "到期即消费，下一拍不再起"
    );
    assert_eq!(since_retry, 2);

    let off = Host {
        cloud: false,
        spawned: AtomicU64::new(0),
    };
    stores.constructed_due.store(1, Ordering::SeqCst);
    tauri::async_runtime::block_on(super::store_flush_tick(&off, &stores, &mut since_retry));
    assert_eq!(off.spawned.load(Ordering::SeqCst), 0, "云统计关着不起");
}

/// 一条待重投的战绩（`on_match` 落库失败时入队的形态）。
fn pending_write(ts: i64) -> hm_data::matches::pending::PendingMatchWrite {
    hm_data::matches::pending::PendingMatchWrite {
        record: hm_core::types::MatchRecord {
            ts,
            result: "WON".into(),
            source_key: Some(format!("test:{ts}")),
            ..hm_core::types::MatchRecord::default()
        },
        context: hm_data::matches::pending::PendingContext { catchup: false },
        attempts: 1,
    }
}

/// IR2-A-13：spill 写盘与队列快照串行——并发时最后落盘的一定是较新的快照。
///
/// 旧实现「持 queue 取快照 → 放锁 → 再持 spill 写」：flush 循环（T1）取完快照、卡在 spill 上时，
/// 落库线程往队列里加了一局，T1 随后把不含那一局的旧快照写上去；进程若此后退出，那一局既不在
/// `matches.json` 也不在 spill。测试线程占住 spill 锁排定先后：T1 调 `persist_queue`（新实现在
/// 取快照之前就卡在 spill 上）→ 测试线程往队列里加一局 → 放开 spill，看 T1 写下的内容。
#[test]
fn persist_queue_last_writer_has_latest_snapshot() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let (tx, rx) = mpsc::channel::<&'static str>();
    {
        let _spill = stores.spill.lock();
        let (s, tx1) = (Arc::clone(&stores), tx.clone());
        std::thread::spawn(move || {
            s.persist_queue();
            let _ = tx1.send("persist_queue");
        });
        // 给 T1 足够时间走到 spill 锁前（旧实现此时已经取完快照）
        settle();
        // 落库线程的入队（生产里是 deliver_match 写盘失败）；持 spill（秩 4）取 queue（秩 5）是正序
        stores.queue.lock().pending.push(pending_write(7));
    }
    let done = wait_for(&rx, 1, DEADLOCK_TIMEOUT);
    assert_eq!(done, vec!["persist_queue"], "T1 应在放开 spill 后写完");
    let spill: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join("pending-matches.json")).expect("读 spill"),
    )
    .expect("spill 是 JSON");
    let keys: Vec<&str> = spill["pending"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|r| r["record"]["sourceKey"].as_str())
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(
        keys,
        vec!["test:7"],
        "最后落盘的快照必须含后入队的那一局：{spill}"
    );
    assert!(stores
        .pending_match_writes_vm()
        .is_some_and(|vm| vm.spill_error.is_none()));
}
