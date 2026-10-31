//! `Stores` 锁序的回归测试（A2-04 = C1-02）。
//!
//! std `RwLock` 在有写者排队时挡住新读者（写优先，防写者饿死）。于是两把锁只要有一处
//! 「先 A 后 B」、另一处「先 B 后 A」，哪怕两边都只是读锁，再各来一个排队的写者就能成环。
//! 这些既有交错与压力回归仍覆盖发布快照、存储 memo 和领域事务并发；云读者现在不借领域锁。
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

/// 沿用原 memo/cloud 并发回归：战绩写入闸和后端锁被持有时，热读仍须完成。
/// 这覆盖慢 WAL/归档 IO 与帧读取解耦；云提交同时进行也不能引入反向等待。
#[test]
fn arena_view_cloud_shard_and_cloud_writer_do_not_deadlock() {
    let (dir, stores) = stores_with_run();
    let (tx, rx) = mpsc::channel::<&'static str>();
    let done = stores.with_matches(|_| {
        // memo 未命中仍只读已发布轻量战绩，不等待这里的写入闸。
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
        // 云领域提交与两种帧读并行。
        let (s, tx_w) = (Arc::clone(&stores), tx.clone());
        std::thread::spawn(move || {
            s.with_cloud_state_mut_for_test(|st| st.degraded = !st.degraded);
            let _ = tx_w.send("cloud_state writer");
        });
        wait_for(&rx, 3, DEADLOCK_TIMEOUT)
    });
    if done.len() < 3 {
        std::mem::forget(dir); // 卡死的线程还握着存储，别在它们脚下删目录
        panic!("战绩写入锁未释放时热读必须完成，实际只完成了 {done:?}");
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
            let table: indexmap::IndexMap<_, _> = (0..400)
                .map(|i| {
                    (
                        format!("CARD_{class}_{i}"),
                        hm_data::cloud::parse::ArenaCardCloudStat::default(),
                    )
                })
                .collect();
            st.arena_by_class_normal
                .insert(format!("CLASS_{class}"), Arc::new(table));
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

/// 未变的构筑键只读发布快照；领域事务正在提交时，热帧仍可立即完成。
#[test]
fn unchanged_constructed_key_reads_published_snapshot_without_waiting_for_commit() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let input = ConstructedInput {
        preferred_card_ids: vec!["CS2_029".into(), "CS2_024".into()],
        format: "standard".into(),
        hero_class: "MAGE".into(),
        ..ConstructedInput::default()
    };
    assert!(
        stores.schedule_constructed_refresh(input.clone(), 1_000),
        "首帧：键变了，排一次刷新"
    );
    let (tx, rx) = mpsc::channel();
    stores.with_cloud_state_mut_for_test(|_| {
        let (s, input) = (Arc::clone(&stores), input.clone());
        std::thread::spawn(move || {
            let _ = tx.send(s.schedule_constructed_refresh(input, 2_000));
        });
        // 本线程持领域事务锁，另一线程只借已发布快照。
        let got = rx.recv_timeout(Duration::from_secs(5));
        assert_eq!(got, Ok(false), "键没变：不排刷新、也不等领域事务");
    });
}

/// 竞技场期间每帧的 `ensure_arena_class_stats`：职业分表已齐（或同键拉取在途）时只该要读锁。
/// 旧实现每帧都取 cloud_state 写锁。
#[test]
fn satisfied_arena_class_claim_is_deduplicated_with_a_retained_snapshot() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    stores.apply_cloud_settings(&super::SettingsSnapshot {
        cloud_stats_enabled: true,
        ..super::SettingsSnapshot::default()
    });
    stores.with_cloud_state_mut_for_test(|st| {
        st.arena_class_time_slice = "last-patch".into();
        st.arena_by_class_normal
            .insert("MAGE".into(), Arc::default());
        st.arena_by_class_ug.insert("MAGE".into(), Arc::default());
    });
    let (tx, rx) = mpsc::channel();
    stores.with_cloud_state(|_| {
        let s = Arc::clone(&stores);
        std::thread::spawn(move || {
            let _ = tx.send(s.claim_arena_class_fetch("MAGE").map(|f| f.requested()));
        });
        let got = rx.recv_timeout(Duration::from_secs(5));
        assert_eq!(got, Ok(None), "两份表都在：不认领、也不等写锁");
    });
    // 缺表时照常认领一次；同键再问不重复认领
    assert_eq!(
        stores
            .claim_arena_class_fetch("PRIEST")
            .map(|f| f.requested()),
        Some((true, true))
    );
    assert_eq!(
        stores
            .claim_arena_class_fetch("PRIEST")
            .map(|f| f.requested()),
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
        1_000,
    );
    let _ = stores
        .claim_arena_class_fetch("MAGE")
        .map(|f| f.requested());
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
    assert_eq!(payload.len(), 1);
}

/// 行里的逐抓评分、标题张数与曲线使用同一份牌表，进行中 0 胜不附加成绩色或高胜名次。
#[test]
fn arena_rows_project_pick_count_and_curve_consistently() {
    let (_dir, stores) = stores_with_run();
    stores.with_arena(|a| {
        a.add_pick("CS2_029", "Fireball", Some(hm_data::clock::system_now_ms()));
        a.add_pick("CS2_213", "Kodo", Some(hm_data::clock::system_now_ms()));
    });
    stores.bump_arena_revision();
    let rows = stores.arena_runs_payload(true);
    let first = rows.first().expect("夹具里应有一轮");
    assert_eq!(first.picks.len(), 2);
    let curve = first.curve.as_ref().expect("曲线");
    assert_eq!((curve.len(), curve.iter().sum::<i64>()), (8, 2));
    assert_eq!(first.display_count, Some(2));
    assert!(first.tone.is_none());
    assert!(first.high_win_rank.is_none());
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
    stores.schedule_constructed_refresh(
        ConstructedInput {
            format: format!("test-{since_retry}"),
            ..Default::default()
        },
        1,
    );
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
    stores.schedule_constructed_refresh(
        ConstructedInput {
            format: format!("test-{since_retry}"),
            ..Default::default()
        },
        1,
    );
    tauri::async_runtime::block_on(super::store_flush_tick(&off, &stores, &mut since_retry));
    assert_eq!(off.spawned.load(Ordering::SeqCst), 0, "云统计关着不起");
}

/// R25-06：旧卡组刷新在真实 HTTP 闸门上等待时，连续换牌表、环境和留牌切片。
/// 驱动生产 flush 节拍完成补刷，走真实端点解析/缓存/发布链，不直接注入云状态。
#[test]
fn store_flush_tick_catches_up_latest_cloud_identity_after_blocked_round() {
    use crate::test_support::GatedHttp;
    use hm_data::cloud::parse::ConstructedSelection;
    use hm_data::net::http_client::HttpError;
    use serde_json::json;

    struct OpenOnDrop(Arc<GatedHttp>);
    impl Drop for OpenOnDrop {
        fn drop(&mut self) {
            self.0.open();
        }
    }
    struct Host {
        stores: Arc<Stores>,
        settings: super::SettingsSnapshot,
        spawned: AtomicU64,
        done: mpsc::Sender<bool>,
    }
    impl super::FlushHost for Host {
        fn cloud_stats_enabled(&self) -> bool {
            true
        }
        fn spawn_constructed_cloud_refresh(&self) {
            self.spawned.fetch_add(1, Ordering::SeqCst);
            let (stores, settings, done) = (
                Arc::clone(&self.stores),
                self.settings.clone(),
                self.done.clone(),
            );
            std::thread::spawn(move || {
                let committed = super::refresh_cloud_stats_blocking(&stores, &settings);
                let _ = done.send(committed);
            });
        }
        fn broadcast(&self) {}
    }
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let settings = super::SettingsSnapshot {
        cloud_stats_enabled: true,
        ..Default::default()
    };
    stores.apply_cloud_settings(&settings);
    let input = |prefix: &str, format: &str, coin: Option<&str>| ConstructedInput {
        preferred_card_ids: (1..=6).map(|i| format!("R25_{prefix}_{i}")).collect(),
        format: format.into(),
        hero_class: "MAGE".into(),
        mulligan: hm_data::cloud::parse::constructed_mulligan_slice_from(coin, Some("WARRIOR")),
    };
    let old = input("OLD", "standard", Some("play"));
    let middle = input("MIDDLE", "standard", Some("coin"));
    let latest = input("LATEST", "wild", Some("coin"));
    let (http, entered) = GatedHttp::new(|req| {
        let payload = if req.url.contains("bgs/hero-stats/") {
            json!({ "heroStats": [{ "heroCardId": "BG_R25", "averagePosition": 3.5, "dataPoints": 1000 }] })
        } else if req.url.contains("constructed/stats/archetypes/") {
            let (id, prefix) = if req.url.contains("/wild/") {
                (9, "LATEST")
            } else {
                (7, "OLD")
            };
            if req.url.contains("/archetype/") {
                let rows = |kept| {
                    (1..=6).map(|i| json!({
                    "cardId": format!("R25_{prefix}_{i}"), "drawn": 300, "drawnThenWin": 165,
                    "drawnBeforeMulligan": 120, "keptInMulligan": kept,
                    "inHandAfterMulligan": 90, "inHandAfterMulliganThenWin": 54,
                })).collect::<Vec<_>>()
                };
                json!({ "cardsData": rows(24), "matchupInfo": [{ "opponentClass": "WARRIOR",
                    "cardsData": rows(48), "coinPlayInfo": [{ "coinPlay": "coin", "cardsData": rows(96) }] }] })
            } else {
                json!({ "archetypeStats": [{ "id": id, "name": prefix, "playerClass": "MAGE", "winrate": 0.55, "totalGames": 1200 }] })
            }
        } else {
            return Err(HttpError::Network("unused R25 fixture endpoint".into()));
        };
        Ok(serde_json::to_vec(&payload).expect("HTTP 夹具"))
    });
    let _release = OpenOnDrop(Arc::clone(&http));
    stores.set_http_for_test(http.clone());
    let (done, finished) = mpsc::channel();
    let host = Host {
        stores: Arc::clone(&stores),
        settings,
        spawned: AtomicU64::new(0),
        done,
    };
    let mut since_retry = 0;
    stores.schedule_constructed_refresh(old.clone(), 1);
    tauri::async_runtime::block_on(super::store_flush_tick(&host, &stores, &mut since_retry));
    let first_url = entered.recv_timeout(DEADLOCK_TIMEOUT).expect("旧轮已出网");
    assert_eq!(host.spawned.load(Ordering::SeqCst), 1);
    stores.schedule_constructed_refresh(middle.clone(), 2);
    stores.schedule_constructed_refresh(latest.clone(), 3);
    for _ in 0..3 {
        tauri::async_runtime::block_on(super::store_flush_tick(&host, &stores, &mut since_retry));
    }
    assert_eq!(
        host.spawned.load(Ordering::SeqCst),
        1,
        "在途不能重复开工或消费补刷"
    );
    assert_eq!(http.calls.load(Ordering::SeqCst), 1, "HTTP 仍被闸住");
    assert_eq!(since_retry, 4, "flush 继续推进，没有等待网络");
    http.open();
    assert!(finished.recv_timeout(DEADLOCK_TIMEOUT).expect("旧轮完成"));
    let after_old = stores.cloud_snapshot();
    assert_eq!(after_old.state.constructed_deck_key, latest.key());
    assert!(after_old
        .state
        .bg_heroes
        .as_ref()
        .is_some_and(|v| v.contains_key("BG_R25")));
    assert!(
        !after_old.state.constructed_loaded,
        "旧构筑结果不能标记新卡组已加载"
    );
    assert!(!after_old.meta.has_external(), "旧构筑回包不能补进 meta");
    assert!(!after_old.constructed_context_matches(&old));
    assert!(!after_old.constructed_context_matches(&latest));

    tauri::async_runtime::block_on(super::store_flush_tick(&host, &stores, &mut since_retry));
    assert!(finished
        .recv_timeout(DEADLOCK_TIMEOUT)
        .expect("最新补刷完成"));
    for _ in 0..3 {
        tauri::async_runtime::block_on(super::store_flush_tick(&host, &stores, &mut since_retry));
    }
    assert_eq!(
        host.spawned.load(Ordering::SeqCst),
        2,
        "连续更换只补刷最后一份输入一次"
    );
    let current = stores.cloud_snapshot();
    assert!(current.state.constructed_loaded);
    assert!(current.constructed_context_matches(&latest));
    assert!(!current.constructed_context_matches(&old));
    assert!(!current.constructed_context_matches(&middle));
    assert!(
        matches!(current.state.constructed_selection.as_ref(), Some(ConstructedSelection::Archetype {
        archetype_id: 9, matched_cards: 6, coin_play: Some(coin), opponent_class: Some(class), ..
    }) if coin == "coin" && class == "warrior")
    );
    let card = current.meta.get("R25_LATEST_1").expect("最新牌表的云数据");
    assert_eq!(card.wr, Some(55.0));
    assert_eq!(
        card.mull_keep,
        Some(80.0),
        "使用后手对战士切片，非通用 20% 或对阵 40%"
    );
    assert!(current.meta.get("R25_OLD_1").is_none());
    assert!(current.meta.get("R25_MIDDLE_1").is_none());
    assert!(
        !after_old.meta.has_external(),
        "发布新结果不改变已保留的旧快照"
    );
    let urls: Vec<_> = std::iter::once(first_url)
        .chain(entered.try_iter())
        .collect();
    for path in [
        "/standard/legend-diamond/last-patch/archetype/7",
        "/wild/legend-diamond/last-patch/archetype/9",
    ] {
        assert!(
            urls.iter().any(|url| url.contains(path)),
            "未实际请求 {path}: {urls:?}"
        );
    }
    assert_eq!(http.max_in_flight.load(Ordering::SeqCst), 1);
}

/// 下载尚未返回时，常驻 flush 节拍也要发布进度；结束后撤掉进度，静置时不重复推帧。
/// 这是普通运行与跳过常驻服务的 smoke 的边界，不能只验证主动 get_state 读到了新值。
#[test]
fn store_flush_tick_publishes_card_progress_while_network_is_blocked() {
    use crate::test_support::{within, GatedHttp};
    use hm_core::types::{CardsDbStatus, CardsDbVM};
    use std::sync::Mutex;

    struct Host {
        stores: Arc<Stores>,
        frames: Mutex<Vec<CardsDbVM>>,
    }
    impl super::FlushHost for Host {
        fn cloud_stats_enabled(&self) -> bool {
            false
        }
        fn spawn_constructed_cloud_refresh(&self) {
            panic!("本场景未启用云统计");
        }
        fn broadcast(&self) {
            self.frames
                .lock()
                .expect("发布记录")
                .push(self.stores.cards_db_vm());
        }
    }

    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let host = Arc::new(Host {
        stores: Arc::clone(&stores),
        frames: Mutex::new(Vec::new()),
    });
    let (http, entered) = GatedHttp::failing();
    let (finished, done) = mpsc::channel();
    {
        let stores = Arc::clone(&stores);
        let http = Arc::clone(&http);
        std::thread::spawn(move || {
            stores.load_cards(http.as_ref(), "enUS", true);
            let _ = finished.send(());
        });
    }
    let entered = entered.recv_timeout(DEADLOCK_TIMEOUT);
    if entered.is_err() {
        http.open();
    }
    entered.expect("下载请求应到达关闭的闸门");

    let tick_twice = |host: Arc<Host>| {
        within(DEADLOCK_TIMEOUT, move || {
            let mut since_retry = 0;
            tauri::async_runtime::block_on(async {
                for _ in 0..2 {
                    super::store_flush_tick(host.as_ref(), &host.stores, &mut since_retry).await;
                }
            });
            host.frames.lock().expect("发布记录").clone()
        })
    };
    let pending = tick_twice(Arc::clone(&host));
    // 即使上面的节拍回归成死锁，也先释放 HTTP，再报告失败，不让测试进程留下在途下载。
    http.open();
    done.recv_timeout(DEADLOCK_TIMEOUT).expect("下载应结束");
    let (pending, _) = pending.expect("下载阻塞时 flush 节拍也应完成");
    assert_eq!(pending.len(), 1, "进度变化只发布一次，下一拍不重复推帧");
    assert_eq!(pending[0].status, CardsDbStatus::Downloading);
    assert_eq!(pending[0].downloaded_bytes, Some(0));
    assert_eq!(pending[0].total_bytes, None);

    let (completed, _) = tick_twice(host).expect("下载结束后的 flush 节拍应完成");
    assert_eq!(completed.len(), 2, "结束只追加一次发布，静置不再推帧");
    assert_ne!(completed[1].status, CardsDbStatus::Downloading);
    assert_eq!(completed[1].downloaded_bytes, None);
    assert_eq!(completed[1].total_bytes, None);
}
