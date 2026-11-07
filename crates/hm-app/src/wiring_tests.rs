//! 编排层接线测试（C1-09 / A2-17 / S5）：MockRuntime + 真 `AppContext` / 真引擎 / 真存储。
//!
//! 上一轮审阅（A2-17）同时回退 6 处接线后，hm-app 的 423 条测试全绿——测试只护组件、不护接线。
//! 这里每条都走生产的编排函数（对 `R: Runtime` 泛型化之后 MockRuntime 可以直接驱动），
//! 回退对应接线就会红：
//!
//! | 接线 | 用例 |
//! | --- | --- |
//! | AR-08 落库链「取走 + 入队」同一次持锁 | [`concurrent_drains_reach_the_persister_in_take_order`] |
//! | CR-52 / CR-53 `ExitRequested` 三种去向 | [`exit_request_routes_to_tray_obs_settle_or_shutdown`] |
//! | CR-53 主窗销毁 → 悬浮层 / 面板一并销毁 | [`main_window_destroyed_tears_down_overlay_and_panels`]（事件那一跳见 `windows::tests` 的源码守卫） |
//! | AR-01 set-setting 同键读改写串行 | [`set_setting_read_modify_write_is_serialized_but_geometry_is_not`] |
//! | AR-05 穿透循环 panic 兜底 | [`click_through_panic_falls_back_to_force_click_through`] |
//! | CR-54 / IR-D-07 进程探测随拍查显示器、安装目录变了要广播 | [`process_check_tick_polls_display_changes`]（[`crate::app::ProcessIoEffects`]；IO 交阻塞池由类型钉住：`hs_process_io_tick` 要 [`crate::blocking::OnBlockingPool`] 作入参） |
//! | 广播：引擎写入 → 每扇窗收到热帧 | [`deliver_frame_carries_engine_writes_to_every_window`] |
//! | 广播走每窗 Channel（w0-channel）：订阅了的窗口经 Channel 收热帧、其余收事件 | [`deliver_frame_writes_subscribed_windows_through_their_channel`] |
//! | 按窗口裁剪（r10-gaps-b）：悬浮层 / 面板的 Channel 帧无 `status.page` / `.onboarding`，主窗的无 `overlay`，`get-state` 全量 | [`channel_frames_are_trimmed_per_window_class`] |
//! | 定时器按注入时钟到点 | [`engine_timers_step_follows_the_injected_clock`] |
//! | IR-D-01 日志告警到点成立即广播 | [`engine_timers_broadcast_when_the_ingest_alert_flips`] |
//! | seq 随引擎发布序 | [`frames_with_larger_seq_never_carry_older_engine_revisions`] |
//! | 快照读者不取 `Ctx` 锁 | [`snapshot_readers_never_take_the_ctx_lock`] |
//! | 悬浮层显隐读引擎发布的事实 | [`overlay_visibility_follows_published_engine_facts`] |
//!
//! MockRuntime 不派发窗口事件、`ExitRequestApi` 不可构造：这两处分别用源码守卫与可注入的执行面
//! （[`crate::app::ExitEffects`]）补上。

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use tauri::{Listener as _, Manager as _};

use crate::context::AppContext;
use crate::test_support::{mock_app_with_ctx, real_arena_log_head, test_engine, within};

fn patch(v: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
    v.as_object().expect("对象").clone()
}

/// AR-08：两条线程（watcher / 定时器）并发 `drain_engine`，持久化线程的投递顺序必须等于取走顺序。
///
/// 每条线程在引擎锁内写一个递增编号的侧车牌集（编号在锁内发放，于是「写」按锁序编号），
/// 随后取走投递：取走顺序下投出的编号严格递增。取走与入队若不在同一次持锁内（回退 AR-08），
/// 后取走的一份可能先入队，投递序列里就会出现逆序。
#[test]
fn concurrent_drains_reach_the_persister_in_take_order() {
    let (app, _dir) = mock_app_with_ctx(&[]);
    app.state::<AppContext>().engine().install(test_engine());
    let delivered = Arc::new(Mutex::new(Vec::<usize>::new()));
    let sink = Arc::clone(&delivered);
    let persister = crate::drain::DrainPersister::spawn(
        move |d| {
            let token = d
                .memory_deck
                .as_ref()
                .and_then(|m| m.choices.as_ref())
                .and_then(|c| c.first())
                .and_then(|t| t.parse::<usize>().ok());
            if let Some(token) = token {
                sink.lock().expect("记录").push(token);
            }
            false
        },
        |_| {},
        |_| {},
    )
    .expect("持久化线程");
    app.manage(persister);
    let next = Arc::new(AtomicUsize::new(0));
    let workers: Vec<_> = (0..2)
        .map(|_| {
            let handle = app.handle().clone();
            let next = Arc::clone(&next);
            std::thread::spawn(move || {
                for _ in 0..200 {
                    let ctx = handle.state::<AppContext>();
                    ctx.engine().with(|e| {
                        let n = next.fetch_add(1, Ordering::SeqCst);
                        e.set_mem_reader(
                            None,
                            Some(hm_memory::protocol::ArenaDraft {
                                choices: Some(vec![n.to_string()]),
                                ..hm_memory::protocol::ArenaDraft::default()
                            }),
                        );
                    });
                    assert!(
                        !crate::drain::drain_engine(&handle),
                        "交给持久化线程后调用方不必立刻广播"
                    );
                }
            })
        })
        .collect();
    for w in workers {
        w.join().expect("线程");
    }
    assert!(
        app.state::<crate::drain::DrainPersister>()
            .flush(Duration::from_secs(10)),
        "持久化线程排空"
    );
    let got = delivered.lock().expect("记录").clone();
    assert!(!got.is_empty(), "至少投出了一份");
    assert!(
        got.windows(2).all(|w| w[0] < w[1]),
        "投递顺序与取走顺序不一致（AR-08）：{:?}",
        &got[..got.len().min(40)]
    );

    // 清除也必须进入相同 FIFO：慢盘前已排队的局，以及引擎尚未 drain 的局，
    // 都先进入撤销包再清除。无专用线程时同一接线走宿主串行退路。
    for queued in [true, false] {
        let (app, _dir) = mock_app_with_ctx(&[]);
        let ctx = app.state::<AppContext>();
        ctx.engine().install(test_engine());
        ctx.engine().with(|engine| {
            engine.reset_session(
                "clear-fifo",
                1_788_998_400_000,
                hm_core::log::arena::SessionAnchor::default(),
            );
            for chunk in real_arena_log_head(usize::MAX).chunks(500) {
                engine.feed_power(chunk, true);
            }
            engine.finish_power_catchup();
        });
        let (release, gate) = mpsc::channel();
        if queued {
            let stores = ctx.stores();
            let after_stores = ctx.stores();
            let after_handle = app.handle().clone();
            let persister = crate::drain::DrainPersister::spawn(
                move |drain| crate::drain::deliver_drain(&stores, drain),
                move |_| {
                    // 与生产 after 相同的回喂入口；队列满时 actor 正在等空位，
                    // 这里必须只写派生输入槽，不能反向等待 actor。
                    crate::drain::sync_session_rows(
                        &after_handle.state::<AppContext>(),
                        &after_stores,
                    );
                },
                |_| {},
            )
            .expect("持久化线程");
            let (entered, blocked) = mpsc::channel();
            persister
                .run_job(Box::new(move || {
                    entered.send(()).expect("已阻塞");
                    gate.recv_timeout(Duration::from_secs(10))
                        .expect("放行慢盘");
                    false
                }))
                .map_err(|_| "排期失败")
                .expect("慢盘");
            blocked
                .recv_timeout(Duration::from_secs(5))
                .expect("等待慢盘");
            persister
                .send(crate::engine::EngineDrain {
                    matches: vec![(
                        hm_core::types::MatchRecord {
                            ts: 1,
                            source_key: Some("before-clear".into()),
                            result: "WON".into(),
                            game_type: Some("GT_RANKED".into()),
                            ..Default::default()
                        },
                        false,
                    )],
                    ..Default::default()
                })
                .expect("清除前排队");
            // 慢盘期间排满，随后清除命令会在 actor 投递已有产出时受到背压。
            // 空 drain 会合并，所以用独立作业占满真实额度。
            for _ in 1..persister.stats().capacity_messages {
                persister
                    .run_job(Box::new(|| false))
                    .unwrap_or_else(|_| panic!("填满队列"));
            }
            app.manage(persister);
        }
        let (done, result) = mpsc::channel();
        let handle = app.handle().clone();
        let worker = std::thread::spawn(move || {
            let out = tauri::async_runtime::block_on(crate::drain::clear_matches(&handle));
            done.send(out).expect("清除回包");
        });
        if queued {
            assert!(
                matches!(
                    result.recv_timeout(Duration::from_millis(200)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ),
                "不能绕过正在等待落盘的旧局提前完成清除"
            );
            let persister = app.state::<crate::drain::DrainPersister>();
            let pressure = persister.stats();
            assert_eq!(pressure.queued_messages, pressure.capacity_messages);
            assert_eq!(pressure.waiting_producers, 1);
            assert!(pressure.backpressure_count > 0);
            let handle = app.handle().clone();
            let observed = within(Duration::from_secs(2), move || {
                let ctx = handle.state::<AppContext>();
                ctx.write_settings(&patch(serde_json::json!({"overlayOpacity": 0.7})))
                    .expect("背压期间设置仍能落盘");
                let state = crate::app::serial_frame(&ctx, false).frame.to_state_map();
                state
            });
            release.send(()).expect("放行");
            assert_eq!(
                observed.expect("快照与设置不应等满载 actor").0["settings"]["overlayOpacity"],
                0.7
            );
        }
        let out = result
            .recv_timeout(Duration::from_secs(10))
            .expect("清除完成");
        worker.join().expect("清除线程");
        assert!(out.ok, "{out:?}");
        assert_eq!(
            out.cleared,
            if queued { 2 } else { 1 },
            "引擎现有产出也在清除范围内"
        );
        assert!(ctx.stores().match_snapshot().matches.is_empty());
        let backup = hm_data::matches::MatchStore::open(
            &out.undo_backup.expect("撤销包").join("matches.json"),
            Default::default(),
        );
        assert_eq!(backup.len() as i64, out.cleared);
        if queued {
            let persister = app.state::<crate::drain::DrainPersister>();
            assert!(persister.flush(Duration::from_secs(5)));
            let drained = persister.stats();
            assert_eq!(drained.queued_messages, 0);
            assert_eq!(drained.queued_estimated_bytes, 0);
            assert_eq!(drained.message_high_water, drained.capacity_messages);
        }
        ctx.engine().publish_pending();
        assert!(ctx.stores().match_snapshot().session.is_empty());
        assert_eq!(
            ctx.runtime().session_rows_revision.load(Ordering::Acquire),
            ctx.stores().matches_revision()
        );
        crate::restart_guard::checkpoint_data(app.handle(), Duration::from_secs(5));
        let stopped = tauri::async_runtime::block_on(crate::drain::clear_matches(app.handle()));
        assert!(!stopped.ok, "引擎已停止后拒绝清除，不能另起无序写作业");
    }
}

/// 记录型的退出执行面。
#[derive(Default)]
struct RecordedExit(Mutex<Vec<String>>);

impl RecordedExit {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().expect("记录"))
    }

    fn push(&self, what: String) {
        self.0.lock().expect("记录").push(what);
    }
}

impl crate::app::ExitEffects for RecordedExit {
    fn prevent_exit(&self) {
        self.push("prevent".to_string());
    }

    fn shutdown(&self) {
        self.push("shutdown".to_string());
    }

    fn settle_obs_then_exit(&self, code: Option<i32>) {
        self.push(format!("settle:{code:?}"));
    }
}

/// CR-52 / CR-53：`ExitRequested` 的三种去向都真的接到了执行面——托盘驻留只拦不清理；
/// OBS 在跑时先拦下、置退出中、等 OBS 收尾（第二次退出才清理）；其余直接清理。
#[test]
fn exit_request_routes_to_tray_obs_settle_or_shutdown() {
    use crate::app::handle_exit_request;
    use hm_domain::policy::ExitRequestPlan;
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    let fx = RecordedExit::default();

    // ① 最后一扇窗关了、托盘在：拦下，驻留托盘，不清理
    ctx.with(|c| c.tray_present = true);
    assert_eq!(
        handle_exit_request(&ctx, None, false, &fx),
        ExitRequestPlan::StayAliveForTray
    );
    assert_eq!(fx.take(), vec!["prevent"]);
    assert!(!ctx.with(|c| c.is_quitting));

    // ② 显式退出、OBS 在跑：拦下、置退出中、锁外等 OBS 收尾（带原退出码）
    assert_eq!(
        handle_exit_request(&ctx, Some(3), true, &fx),
        ExitRequestPlan::SettleObsThenExit
    );
    assert_eq!(fx.take(), vec!["prevent", "settle:Some(3)"]);
    assert!(ctx.with(|c| c.is_quitting), "等 OBS 期间已置退出中");
    // 收尾后重发的退出（已拦过一次）：直接清理
    assert_eq!(
        handle_exit_request(&ctx, Some(3), true, &fx),
        ExitRequestPlan::Shutdown
    );
    assert_eq!(fx.take(), vec!["shutdown"]);

    // ③ 没有托盘、没有 OBS：直接清理
    let dir2 = tempfile::tempdir().expect("临时目录");
    let bare = crate::context::test_context(dir2.path());
    assert_eq!(
        handle_exit_request(&bare, None, false, &fx),
        ExitRequestPlan::Shutdown
    );
    assert_eq!(fx.take(), vec!["shutdown"]);
}

/// CR-53：主窗真的关了（没拦成隐藏）之后，悬浮层与独立面板一并销毁、记为我方销毁（不补建）。
/// 否则隐藏的悬浮层让 Tauri 永远等不到「最后一扇窗关了」，进程无窗无托盘地活着。
#[test]
fn main_window_destroyed_tears_down_overlay_and_panels() {
    use hm_domain::policy::{ExtraPanel, LostWindow, RecoveryPlan, SKIP_OWNED};
    let (app, _dir) = mock_app_with_ctx(&["main", "overlay", "panel-deck"]);
    let _ = crate::windows::destroy_probe::take();
    crate::windows::on_main_window_closed(app.handle());
    let destroyed = crate::windows::destroy_probe::take();
    assert!(
        destroyed.iter().any(|l| l == "overlay"),
        "悬浮层要一并销毁：{destroyed:?}"
    );
    assert!(
        destroyed.iter().any(|l| l == "panel-deck"),
        "独立面板要一并销毁：{destroyed:?}"
    );
    assert!(!destroyed.iter().any(|l| l == "main"));
    let ctx = app.state::<AppContext>();
    let now = ctx.now_ms();
    assert_eq!(
        ctx.recovery()
            .on_lost(LostWindow::Overlay, false, true, now),
        RecoveryPlan::Skip(SKIP_OWNED),
        "我方销毁的悬浮层不得补建"
    );
    assert_eq!(
        ctx.recovery()
            .on_lost(LostWindow::Panel(ExtraPanel::Deck), false, true, now),
        RecoveryPlan::Skip(SKIP_OWNED)
    );
    // r15 U3：主窗真的没了就是在退出（建不回来）。托盘常驻 + 关窗不最小化时托盘还在，
    // 随后窗口全关的 ExitRequested 必须清理退出，不能驻留成只剩托盘的僵尸进程
    assert!(ctx.with(|c| c.is_quitting), "主窗销毁要置退出中");
    ctx.with(|c| c.tray_present = true);
    let fx = RecordedExit::default();
    assert_eq!(
        crate::app::handle_exit_request(&ctx, None, false, &fx),
        hm_domain::policy::ExitRequestPlan::Shutdown
    );
    assert_eq!(fx.take(), vec!["shutdown"]);
}

#[test]
fn main_rebuild_destroy_preserves_other_windows_and_clears_only_its_stream() {
    let (app, _dir) = mock_app_with_ctx(&["main", "overlay", "panel-deck"]);
    let ctx = app.state::<AppContext>();
    for label in ["main", "overlay"] {
        let (channel, _) = crate::test_support::capture_channel();
        ctx.frame_channels().subscribe(label, channel);
    }
    assert!(ctx.runtime().claim_main_rebuild());
    assert!(!ctx.runtime().claim_main_rebuild());
    ctx.runtime().begin_main_rebuild();
    let _ = crate::windows::destroy_probe::take();
    crate::windows::on_main_window_closed(app.handle());
    assert!(crate::windows::destroy_probe::take().is_empty());
    assert!(!ctx.with(|c| c.is_quitting));
    assert!(!ctx.frame_channels().contains("main"));
    assert!(ctx.frame_channels().contains("overlay"));
    let fx = RecordedExit::default();
    assert_eq!(
        crate::app::handle_exit_request(&ctx, None, false, &fx),
        hm_domain::policy::ExitRequestPlan::StayAliveForWindowRecovery
    );
    assert_eq!(fx.take(), vec!["prevent"]);
    ctx.runtime().finish_main_rebuild();
    assert_eq!(
        crate::app::handle_exit_request(&ctx, None, false, &fx),
        hm_domain::policy::ExitRequestPlan::Shutdown
    );
    assert_eq!(fx.take(), vec!["shutdown"]);
    assert!(ctx.runtime().claim_main_rebuild());
}

#[test]
fn main_rebuild_pending_does_not_reinterpret_a_user_close() {
    let (app, _dir) = mock_app_with_ctx(&["main", "overlay", "panel-deck"]);
    let ctx = app.state::<AppContext>();
    assert!(ctx.runtime().claim_main_rebuild());
    assert!(!ctx.runtime().main_rebuilding());
    let _ = crate::windows::destroy_probe::take();
    crate::windows::on_main_window_closed(app.handle());
    assert!(ctx.with(|c| c.is_quitting));
    let closed = crate::windows::destroy_probe::take();
    assert!(closed.iter().any(|label| label == "overlay"));
    assert!(closed.iter().any(|label| label == "panel-deck"));
}

#[test]
fn main_rebuild_never_swallows_explicit_exit_restart_or_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = crate::context::test_context(dir.path());
    assert!(ctx.runtime().claim_main_rebuild());
    ctx.runtime().begin_main_rebuild();
    let fx = RecordedExit::default();
    for code in [0, 3, tauri::RESTART_EXIT_CODE] {
        assert_eq!(
            crate::app::handle_exit_request(&ctx, Some(code), false, &fx),
            hm_domain::policy::ExitRequestPlan::Shutdown
        );
        assert_eq!(fx.take(), vec!["shutdown"]);
    }
    ctx.with(|c| c.is_quitting = true);
    assert_eq!(
        crate::app::handle_exit_request(&ctx, None, false, &fx),
        hm_domain::policy::ExitRequestPlan::Shutdown
    );
    assert_eq!(fx.take(), vec!["shutdown"]);
}

/// AR-01：set-setting 的「读旧值 → 写 → 按旧值跑副作用」整段串行——第二条非几何补丁要等第一条的
/// 副作用跑完才拿到串行闸；纯几何补丁（面板拖动）不排这把锁（A2-09）。
#[test]
fn set_setting_read_modify_write_is_serialized_but_geometry_is_not() {
    use crate::ipc::core::write_setting_patch;
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = Arc::new(crate::context::test_context(dir.path()));
    let log = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let (held, wait_held) = mpsc::channel();
    let first = {
        let (ctx, log) = (Arc::clone(&ctx), Arc::clone(&log));
        std::thread::spawn(move || {
            let mut p = patch(serde_json::json!({ "overlayOpacity": 0.5 }));
            let seq = ctx.settings_order().fresh();
            let w = write_setting_patch(&ctx, &mut p, seq);
            assert!(w.serial.is_some(), "非几何补丁要持串行闸");
            assert!(matches!(w.saved, Ok(true)));
            held.send(()).expect("通知");
            // 「副作用」跑 300 ms（建窗 / 注册热键之类），期间一直持着串行闸
            std::thread::sleep(Duration::from_millis(300));
            log.lock().expect("记录").push("first-release");
            drop(w);
        })
    };
    wait_held.recv().expect("第一条已持串行闸");
    let second = {
        let (ctx, log) = (Arc::clone(&ctx), Arc::clone(&log));
        std::thread::spawn(move || {
            let mut p = patch(serde_json::json!({ "overlayOpacity": 0.6 }));
            let seq = ctx.settings_order().fresh();
            let w = write_setting_patch(&ctx, &mut p, seq);
            log.lock().expect("记录").push("second-acquired");
            assert!(w.serial.is_some());
        })
    };
    // 纯几何补丁：不等第一条的副作用
    let mut geom = patch(serde_json::json!({
        "overlayPosDeck": { "x": 3, "y": 4, "anchor": { "h": "left", "x": 0.25, "y": 0.5 } }
    }));
    let seq = ctx.settings_order().fresh();
    let w = write_setting_patch(&ctx, &mut geom, seq);
    assert!(w.geometry_only && w.serial.is_none());
    log.lock().expect("记录").push("geometry");
    drop(w);
    first.join().expect("第一条");
    second.join().expect("第二条");
    let log = log.lock().expect("记录").clone();
    let at = |what: &str| log.iter().position(|x| *x == what).expect("记录里有");
    assert!(
        at("first-release") < at("second-acquired"),
        "同键读改写交错了（AR-01）：{log:?}"
    );
    assert!(
        at("geometry") < at("first-release"),
        "纯几何补丁排在了慢副作用后面（A2-09）：{log:?}"
    );
    assert_eq!(
        ctx.read_settings(|c| c.settings.get("overlayOpacity").cloned()),
        Some(serde_json::json!(0.6))
    );
}

/// AR-05：穿透循环一拍 panic（循环恰好死在「不穿透」态时整屏吃鼠标、游戏点不动）→
/// 兜底必须把悬浮层强制回穿透并**真的下发**到窗口；正常一拍不触发兜底。
#[test]
fn click_through_panic_falls_back_to_force_click_through() {
    let (app, _dir) = mock_app_with_ctx(&["overlay"]);
    let handle = app.handle().clone();
    let ctx = app.state::<AppContext>();
    ctx.with(|c| {
        c.overlay_ignoring = false;
        c.overlay_ignoring_applied = Some(false);
    });
    ctx.update_overlay_geom(|g| {
        *g = Some(hm_domain::policy::OverlayGeom::from_logical(
            &hm_core::types::DipRect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
            1.0,
            true,
        ));
    });
    let backoff = crate::overlay::click_through_step(
        ctx.supervisor(),
        ctx.now_ms(),
        || panic!("注入：穿透一拍 panic"),
        || crate::overlay::force_click_through(&handle),
    );
    assert!(backoff.is_some(), "panic 之后要退避");
    assert_eq!(
        ctx.with(|c| (c.overlay_ignoring, c.overlay_ignoring_applied)),
        (true, Some(true)),
        "兜底要把期望值与已生效值一起改回「忽略鼠标」"
    );
    let fired = AtomicBool::new(false);
    assert!(crate::overlay::click_through_step(
        ctx.supervisor(),
        ctx.now_ms(),
        || {},
        || fired.store(true, Ordering::SeqCst),
    )
    .is_none());
    assert!(!fired.load(Ordering::SeqCst), "正常一拍不触发兜底");
}

/// 记录型 [`crate::app::ProcessIoEffects`]：按调用顺序记下每一步，`install_dir_changed` / `client_config_changed`
/// 决定重算安装目录与 `client.config` 那一步的结论。
#[derive(Default)]
struct ProcessIoRecorder {
    calls: Mutex<Vec<&'static str>>,
    install_dir_changed: bool,
    client_config_changed: bool,
}

impl ProcessIoRecorder {
    fn push(&self, step: &'static str) {
        self.calls.lock().expect("记录").push(step);
    }

    fn take(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.calls.lock().expect("记录"))
    }
}

impl crate::app::ProcessIoEffects for ProcessIoRecorder {
    fn rerun_log_config(&self) -> bool {
        self.push("log_config");
        false
    }
    fn refresh_logs(&self) -> bool {
        self.push("logs");
        false
    }
    fn refresh_install_dir(&self) -> bool {
        self.push("install_dir");
        self.install_dir_changed
    }
    fn sync_client_config(&self, force: bool) -> bool {
        self.push(if force {
            "client_config(force)"
        } else {
            "client_config"
        });
        self.client_config_changed
    }
    fn refit_on_display_change(&self) {
        self.push("refit");
    }
}

/// CR-54：Tauri 没有 screen 事件，显示器增删 / 缩放变化随进程探测那一拍轮询——阻塞池那一半
/// （[`crate::app::process_io_steps`]）每拍都查显示器；炉石刚退出时先重跑 `log.config` 自检（F2-01）。
/// 安装目录 `client.config` 排在重算安装目录之后（用这一拍刚算出的目录），炉石刚退出时强制重做。
/// A10：经效果替身断言调用序列，替掉钉 `hs_process_io_tick` 函数体的源码锁。
#[test]
fn process_check_tick_polls_display_changes() {
    let fx = ProcessIoRecorder::default();
    assert!(
        !crate::app::process_io_steps(false, &fx),
        "什么都没变：不广播"
    );
    assert_eq!(fx.take(), ["logs", "install_dir", "client_config", "refit"]);
    assert!(!crate::app::process_io_steps(true, &fx));
    assert_eq!(
        fx.take(),
        [
            "log_config",
            "logs",
            "install_dir",
            "client_config(force)",
            "refit"
        ],
        "炉石刚退出：先重跑 log.config 自检，client.config 一起重做"
    );
}

/// `client.config` 那一步的结论变了（写失败露出 / 写成收起状态页那一行）：要广播。
#[test]
fn process_check_tick_broadcasts_client_config_changes() {
    let fx = ProcessIoRecorder {
        client_config_changed: true,
        ..ProcessIoRecorder::default()
    };
    assert!(crate::app::process_io_steps(false, &fx));
    assert_eq!(fx.take(), ["logs", "install_dir", "client_config", "refit"]);
}

/// IR-D-07：进程探测一拍重算安装目录后，目录或 F2-05 拒绝原因变了就要广播——炉石没开时
/// 跟窗 / 内存读取 / watcher 都不推帧，旧实现只写进 `Ctx`，设置页的拒绝原因永远到不了渲染层。
/// 重算本身报不报变化见 `app::tests` 的 `refresh_hs_install_dir_reports_reject_changes`；
/// A10：经效果替身驱动 [`crate::app::process_io_steps`]，替掉源码锁。
#[test]
fn process_check_tick_broadcasts_install_dir_changes() {
    let fx = ProcessIoRecorder {
        install_dir_changed: true,
        ..ProcessIoRecorder::default()
    };
    assert!(
        crate::app::process_io_steps(false, &fx),
        "安装目录 / 拒绝原因变了：要广播（IR-D-07）"
    );
    assert_eq!(
        fx.take(),
        ["logs", "install_dir", "client_config", "refit"],
        "变了也照样查显示器"
    );
}

/// C1-09：广播接线端到端——引擎写入 → 建帧（引擎锁 → `Ctx` 短持 → 锁外序列化）→ 每扇窗各收到
/// 一份热帧，seq 随之前进。
#[test]
fn deliver_frame_carries_engine_writes_to_every_window() {
    let labels = ["main", "overlay", "panel-deck"];
    let (app, _dir) = mock_app_with_ctx(&labels);
    let counts = crate::test_support::count_window_events(
        app.handle(),
        &labels,
        crate::state::STATE_CHANNEL,
    );
    let last = Arc::new(Mutex::new(String::new()));
    {
        let sink = Arc::clone(&last);
        app.get_webview_window("overlay").expect("悬浮层").listen(
            crate::state::STATE_CHANNEL,
            move |e| {
                *sink.lock().expect("载荷") = e.payload().to_string();
            },
        );
    }
    let hot = || {
        let text = last.lock().expect("载荷").clone();
        serde_json::from_str::<serde_json::Value>(&text).expect("热帧 JSON")
    };
    let ctx = app.state::<AppContext>();
    ctx.engine().install(test_engine());
    crate::bus::deliver_frame(app.handle(), &ctx);
    for label in labels {
        assert_eq!(crate::test_support::count(&counts, label), 1, "{label}");
    }
    let first = hot();
    assert_eq!(first["game"]["inGame"], serde_json::json!(false));

    // 引擎写入（喂到开局）→ 下一帧带着它投到每扇窗
    ctx.engine()
        .with(|e| e.feed_power(&real_arena_log_head(400), false))
        .expect("已装配");
    crate::bus::deliver_frame(app.handle(), &ctx);
    for label in labels {
        assert_eq!(crate::test_support::count(&counts, label), 2, "{label}");
    }
    let second = hot();
    assert_eq!(
        second["game"]["inGame"],
        serde_json::json!(true),
        "热帧里是写入之后的对局态"
    );
    assert!(second["seq"].as_i64().expect("seq") > first["seq"].as_i64().expect("seq"));
}

/// w0-channel（WASM 批 0 ②）：广播接线走每窗 Channel——引擎写入 → `deliver_frame` → 订阅了 Channel 的
/// 悬浮层从自己的 Channel 收到带着写入的热帧（原始字节，载荷与事件路径同形），没订阅的主窗照旧收事件。
#[test]
fn deliver_frame_writes_subscribed_windows_through_their_channel() {
    use crate::test_support::{capture_channel, decode_frames};
    use hm_contract::ipc::StreamKind;
    let (app, _dir) = mock_app_with_ctx(&["main", "overlay"]);
    let main_states = crate::test_support::count_window_events(
        app.handle(),
        &["main"],
        crate::state::STATE_CHANNEL,
    );
    let ctx = app.state::<AppContext>();
    let (overlay, got) = capture_channel();
    ctx.frame_channels().subscribe("overlay", overlay);
    ctx.engine().install(test_engine());
    crate::bus::deliver_frame(app.handle(), &ctx);
    let hot = |frames: &[(StreamKind, serde_json::Value)]| {
        frames
            .iter()
            .rev()
            .find(|(k, _)| *k == StreamKind::State)
            .map(|(_, v)| v.clone())
            .expect("有一条热帧")
    };
    let first = decode_frames(&got);
    assert_eq!(
        first.first().map(|(k, _)| *k),
        Some(StreamKind::I18n),
        "首帧先发字典"
    );
    assert!(
        first.iter().any(|(k, _)| *k == StreamKind::Shard),
        "首帧带分片"
    );
    assert_eq!(
        hot(first.as_slice())["game"]["inGame"],
        serde_json::json!(false)
    );
    assert_eq!(crate::test_support::count(&main_states, "main"), 1);

    ctx.engine()
        .with(|e| e.feed_power(&real_arena_log_head(400), false))
        .expect("已装配");
    crate::bus::deliver_frame(app.handle(), &ctx);
    let second = decode_frames(&got);
    assert!(second.len() > first.len(), "写入之后再收一帧");
    let frame = hot(second.as_slice());
    assert_eq!(
        frame["game"]["inGame"],
        serde_json::json!(true),
        "热帧里是写入之后的对局态"
    );
    assert!(
        frame["seq"].as_i64().expect("seq") > hot(first.as_slice())["seq"].as_i64().expect("seq"),
        "写入之后收到的是新的一帧"
    );
    assert_eq!(crate::test_support::count(&main_states, "main"), 2);
}

/// r10-gaps-b：按窗口裁剪的两类对称——经 Channel 收流的悬浮层 / 独立面板的热帧不带状态页整页与首启引导
/// （`status.page` / `status.onboarding`，主窗专属，每帧 3–6 KB），健康汇总照带；主窗的热帧不带悬浮层阶段机
/// （`overlay`，悬浮层类专属）。`get-state` 全量快照两样都带。回退 `compose_frame` 的受众拼装（或投递不按受众挑
/// 字节）即红。
#[test]
fn channel_frames_are_trimmed_per_window_class() {
    use crate::test_support::{capture_channel, decode_frames, CapturedFrames};
    use hm_contract::ipc::StreamKind;
    let (app, _dir) = mock_app_with_ctx(&["main", "overlay", "panel-deck"]);
    let ctx = app.state::<AppContext>();
    let (main, got_main) = capture_channel();
    let (overlay, got_overlay) = capture_channel();
    let (panel, got_panel) = capture_channel();
    ctx.frame_channels().subscribe("main", main);
    ctx.frame_channels().subscribe("overlay", overlay);
    ctx.frame_channels().subscribe("panel-deck", panel);
    ctx.engine().install(test_engine());
    crate::bus::deliver_frame(app.handle(), &ctx);
    let hot = |got: &CapturedFrames| {
        decode_frames(got)
            .into_iter()
            .rev()
            .find(|(k, _)| *k == StreamKind::State)
            .map(|(_, v)| v)
            .expect("有一条热帧")
    };
    let main_frame = hot(&got_main);
    assert!(
        main_frame["status"].get("page").is_some(),
        "主窗帧带状态页整页"
    );
    assert!(main_frame["status"].get("onboarding").is_some());
    assert!(main_frame.get("overlay").is_none(), "主窗帧无 overlay");
    for (label, got) in [("overlay", &got_overlay), ("panel-deck", &got_panel)] {
        let frame = hot(got);
        assert!(
            frame["status"].get("page").is_none(),
            "{label} 帧无 status.page"
        );
        assert!(
            frame["status"].get("onboarding").is_none(),
            "{label} 帧无 status.onboarding"
        );
        assert_eq!(
            frame["status"]["health"], main_frame["status"]["health"],
            "{label} 仍有健康汇总"
        );
        assert!(frame.get("overlay").is_some(), "{label} 帧带 overlay");
        assert_eq!(frame["seq"], main_frame["seq"], "{label} 与主窗是同一帧");
        assert_eq!(frame["game"], main_frame["game"], "{label}");
    }
    // `get-state` 的完整快照（事件回落的窗口也靠它）是全量
    let snapshot = crate::app::state_snapshot(&ctx);
    assert!(snapshot["status"].get("page").is_some());
    assert!(snapshot.get("overlay").is_some());
}

/// C1-09：引擎定时器按上下文注入的时钟到点（旧实现直接读墙钟，定时器一拍测不了）。
#[test]
fn engine_timers_step_follows_the_injected_clock() {
    use hm_data::clock::Clock;
    let (app, _dir) = mock_app_with_ctx(&[]);
    let ctx = app.state::<AppContext>();
    ctx.engine().install(test_engine());
    ctx.set_clock(Clock::Fixed(500));
    // 启动那几拍：今日战绩首拍必回喂（随后置变化标志），先吸收掉
    for _ in 0..3 {
        let _ = crate::engine_timers::engine_timers_step(app.handle(), &ctx);
    }
    assert!(!crate::engine_timers::engine_timers_step(
        app.handle(),
        &ctx
    ));
    ctx.engine().with(|e| e.arm_detach(1_000)).expect("已装配");
    ctx.set_clock(Clock::Fixed(1_500));
    assert!(
        !crate::engine_timers::engine_timers_step(app.handle(), &ctx),
        "按注入时钟：宽限未到不触发"
    );
    ctx.set_clock(Clock::Fixed(1_000 + 3_000));
    assert!(
        crate::engine_timers::engine_timers_step(app.handle(), &ctx),
        "按注入时钟：到点解绑"
    );
}

/// IR-D-01：「GAMEPLAY 有行无事件」告警（B1-13）到点成立的那一拍，引擎定时器必须广播——
/// 按上下文注入的时钟判到点。旧实现定时器只看 `tick_timers` / `take_changed`，告警翻转不推帧，
/// 离开 GAMEPLAY 时监视器清零，告警从没上过屏。
#[test]
fn engine_timers_broadcast_when_the_ingest_alert_flips() {
    use hm_data::clock::Clock;
    let (app, _dir) = mock_app_with_ctx(&[]);
    let ctx = app.state::<AppContext>();
    ctx.engine().install(test_engine());
    let t0 = hm_data::clock::system_now_ms();
    ctx.engine()
        .with(|e| {
            e.feed_loading(&[
                "D 10:00:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=HUB currMode=GAMEPLAY"
                    .to_string(),
            ]);
            // 客户端改版把 Power 行前缀整个改掉：行在涨、解析器零事件
            let renamed: Vec<String> = (0..hm_core::log::tail::POWER_SILENCE_MIN_LINES)
                .map(|i| {
                    format!("D 10:00:01.0000000 GameState.PrintPowerV2() - TAG_CHANGE value={i}")
                })
                .collect();
            e.feed_power(&renamed, false);
        })
        .expect("已装配");
    ctx.set_clock(Clock::Fixed(t0));
    // 场景变化 / 今日战绩首拍回喂：先吸收掉
    for _ in 0..3 {
        let _ = crate::engine_timers::engine_timers_step(app.handle(), &ctx);
    }
    assert!(
        !crate::engine_timers::engine_timers_step(app.handle(), &ctx),
        "未满 60 s：不广播"
    );
    ctx.set_clock(Clock::Fixed(
        t0 + hm_core::log::tail::POWER_SILENCE_ALERT_MS + 5_000,
    ));
    assert!(
        crate::engine_timers::engine_timers_step(app.handle(), &ctx),
        "告警成立的那一拍要广播"
    );
    assert!(
        !crate::engine_timers::engine_timers_step(app.handle(), &ctx),
        "同一条告警只广播一次"
    );
}

/// S5 / AR-14：并发建帧、引擎同时在被写——seq 更大的帧，引擎修订号不会更小
/// （引擎在广播锁内采；若挪到取广播锁之前，先采的一帧可能后拿锁、拿到更大的 seq）。
#[test]
fn frames_with_larger_seq_never_carry_older_engine_revisions() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = Arc::new(crate::context::test_context(dir.path()));
    ctx.engine().install(test_engine());
    let stop = Arc::new(AtomicBool::new(false));
    let writer = {
        let (ctx, stop) = (Arc::clone(&ctx), Arc::clone(&stop));
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let _ = ctx.engine().with(|e| e.take_changed());
            }
        })
    };
    let seen = Arc::new(Mutex::new(Vec::<(i64, u64)>::new()));
    let builders: Vec<_> = (0..3)
        .map(|_| {
            let (ctx, seen) = (Arc::clone(&ctx), Arc::clone(&seen));
            std::thread::spawn(move || {
                for _ in 0..60 {
                    let sf = crate::app::serial_frame(&ctx, false);
                    // 仍持广播锁：记录的先后就是建帧的先后
                    seen.lock()
                        .expect("记录")
                        .push((sf.frame.seq, sf.engine_revision));
                    drop(sf);
                }
            })
        })
        .collect();
    for b in builders {
        b.join().expect("建帧线程");
    }
    stop.store(true, Ordering::SeqCst);
    writer.join().expect("写者");
    let seen = seen.lock().expect("记录").clone();
    assert!(
        seen.windows(2).all(|w| w[0].0 < w[1].0),
        "seq 没有随建帧单调递增：{:?}",
        &seen[..seen.len().min(40)]
    );
    assert!(
        seen.windows(2).all(|w| w[0].1 <= w[1].1),
        "seq 更大的帧带着更旧的引擎修订号：{:?}",
        &seen[..seen.len().min(40)]
    );
}

/// S5：快照读者（OBS 调和、HTTP 覆盖页 / Twitch `!deck`、竞技场三选一入参、战棋榜、回合提醒）
/// 不取 `Ctx` 锁——`Ctx` 被长时间占着时它们照样立即返回。
#[test]
fn snapshot_readers_never_take_the_ctx_lock() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = Arc::new(crate::context::test_context(dir.path()));
    ctx.engine().install(test_engine());
    ctx.engine()
        .with(|e| e.feed_power(&real_arena_log_head(400), false))
        .expect("已装配");
    let (entered, wait_entered) = mpsc::channel();
    let (release, wait_release) = mpsc::channel::<()>();
    let holder = {
        let ctx = Arc::clone(&ctx);
        std::thread::spawn(move || {
            ctx.with(|_| {
                entered.send(()).expect("通知");
                let _ = wait_release.recv_timeout(Duration::from_secs(5));
            });
        })
    };
    wait_entered.recv().expect("Ctx 已被占住");
    let readers = {
        let ctx = Arc::clone(&ctx);
        within(Duration::from_secs(2), move || {
            (
                crate::integrations::host::host_in_game(&ctx),
                crate::integrations::host::host_game_has_result(&ctx),
                crate::integrations::host::host_deck_vm(&ctx).is_some(),
                crate::app::arena_offer_input(&ctx.engine().snapshot().hs).scene,
                ctx.engine().facts().bg_leaderboard_probe(),
                ctx.engine().facts().my_turn,
            )
        })
    };
    release.send(()).expect("放行");
    holder.join().expect("持锁线程");
    let ((in_game, has_result, _deck, _scene, (bg_mode, _), _my_turn), _) =
        readers.expect("快照读者被 Ctx 锁挡住了（S5）");
    assert!(in_game, "喂到开局之后读者看到「对局中」");
    assert!(!has_result);
    assert!(!bg_mode, "竞技场对局不是战棋");
}

/// S5 显隐接线：悬浮层显隐读引擎发布的事实——喂到开局之后「对局中」立刻让悬浮层该显示
/// （旧实现在 `Ctx` 锁内问引擎；读的若是陈旧快照，开局那一拍悬浮层不出来）。
#[test]
fn overlay_visibility_follows_published_engine_facts() {
    let (app, _dir) = mock_app_with_ctx(&[]);
    let ctx = app.state::<AppContext>();
    ctx.engine().install(test_engine());
    // Windows 上炉石没在跑就整层隐藏：钉成「在跑」，两个平台同口径
    ctx.with(|c| c.hs_process_running = true);
    ctx.write_settings(&patch(serde_json::json!({
        "overlayEnabled": true,
        "overlayPreview": false,
    })))
    .expect("写盘");
    assert!(
        !crate::overlay::overlay_should_show(app.handle()),
        "不在对局中：不显示"
    );
    ctx.engine()
        .with(|e| e.feed_power(&real_arena_log_head(400), false))
        .expect("已装配");
    assert!(
        crate::overlay::overlay_should_show(app.handle()),
        "对局中：显示"
    );
}
