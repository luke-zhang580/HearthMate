use super::{settings_invoke_arg, write_bg_pin, BG_PIN_COMMAND};
use hm_core::bg::panel::{BgPinKind, BgPinOp, BgPinRequest, BgPins, BG_PINS_MAX};
use serde_json::json;

fn toggle(kind: BgPinKind, id: &str) -> BgPinRequest {
    BgPinRequest {
        op: BgPinOp::Toggle,
        kind: Some(kind),
        id: Some(id.to_string()),
        on: None,
    }
}

fn remember(on: bool) -> BgPinRequest {
    BgPinRequest {
        op: BgPinOp::Remember,
        on: Some(on),
        ..BgPinRequest::default()
    }
}

/// 与 `set-setting` / `set-ui-mode` 同口径：invoke 包装层按 `payload` 领号，命令体先认领（被 ACL 拒掉的也认领）、
/// 再在设置串行闸下读当前值决策、按到达序写；置顶入口只在悬浮层与独立面板。置顶上限与设置净化同值。
#[test]
fn bg_pin_is_sequenced_by_invoke_arrival_under_the_serial_gate() {
    assert_eq!(settings_invoke_arg(BG_PIN_COMMAND), Some(Some("payload")));
    let policy = crate::ipc::IPC_CHANNEL_POLICY
        .iter()
        .find(|p| p.command() == BG_PIN_COMMAND)
        .expect("bg-pin 已登记");
    assert_eq!(policy.args, &["payload"]);
    assert_eq!(policy.roles, crate::ipc::OVERLAY_WINDOWS);
    assert_eq!(
        BG_PINS_MAX,
        hm_domain::settings_rules::MAX_SETTING_ID_LIST,
        "置顶上限与设置净化同值"
    );
}

/// 设置写段都在设置串行闸下跑——闸被别人占着时写不完、
/// 放闸后照常写完；纯几何补丁（拖动路径）不排闸。驱动的是命令体抽出来的写段本身（命令体绑死 `AppHandle<Wry>`）。
/// 宿主自发的设置写（Twitch 落令牌，在 context）同样排闸。
///
/// 两段墙钟按 `HM_TEST_TIME_SCALE` 放大（口径同 `stores_lock_tests::time_scale`）；
/// 纯几何补丁在闸还占着时按 `done_wait` 等，机器负载高时不误红。
#[test]
fn settings_writers_wait_on_the_serial_gate_and_geometry_does_not() {
    use std::sync::mpsc;
    use std::time::Duration;
    let scale = std::env::var("HM_TEST_TIME_SCALE")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(1.0);
    let early_wait = Duration::from_millis(200).mul_f64(scale);
    let done_wait = Duration::from_secs(5).mul_f64(scale);
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    ctx.engine().install(crate::test_support::test_engine());
    let ctx = &ctx;
    let run = |what: &str, gated: bool, write: &(dyn Fn() + Sync)| {
        let gate = ctx.settings_serial();
        std::thread::scope(|s| {
            let (done, finished) = mpsc::channel();
            s.spawn(move || {
                write();
                let _ = done.send(());
            });
            if gated {
                let early = finished.recv_timeout(early_wait);
                assert!(early.is_err(), "{what}：设置串行闸被占时不得写完");
                drop(gate);
                assert!(
                    finished.recv_timeout(done_wait).is_ok(),
                    "{what}：放闸后要写完"
                );
            } else {
                // 闸还占着：排了闸的写在放闸前永远等不到，长门限只吸收调度延迟。
                let early = finished.recv_timeout(done_wait);
                drop(gate);
                assert!(early.is_ok(), "{what}：纯几何补丁不该排设置串行闸");
            }
        });
    };
    run("set-setting", true, &|| {
        let mut clean = crate::settings::sanitize_settings_patch(&json!({ "showEffects": false }));
        drop(super::write_setting_patch(
            ctx,
            &mut clean,
            ctx.settings_order().fresh(),
        ));
    });
    let mut geometry = serde_json::Map::new();
    geometry.insert(
        "overlayPosDeck".to_string(),
        json!({ "x": 10, "y": 20, "anchor": { "h": "left", "x": 0.25, "y": 0.5 } }),
    );
    assert!(
        hm_domain::settings_rules::settings_patch_is_geometry_only(&geometry),
        "夹具：纯几何补丁"
    );
    run("纯几何补丁", false, &|| {
        let mut clean = geometry.clone();
        drop(super::write_setting_patch(
            ctx,
            &mut clean,
            ctx.settings_order().fresh(),
        ));
    });
    run("set-ui-mode", true, &|| {
        let req = hm_contract::ipc::SetUiModeRequest {
            mode: hm_contract::types::UiMode::Expert,
            source: hm_contract::ipc::UiModeSource::Settings,
            ..hm_contract::ipc::SetUiModeRequest::default()
        };
        drop(super::write_ui_mode(
            ctx,
            &req,
            ctx.settings_order().fresh(),
        ));
    });
    run("restore-prev-settings", true, &|| {
        drop(super::write_restore_prev(
            ctx,
            hm_contract::prev_settings::SettingsSnapshotKind::Mode,
            ctx.settings_order().fresh(),
        ));
    });
    run("bg-pin", true, &|| {
        drop(write_bg_pin(
            ctx,
            &toggle(BgPinKind::Minion, "BG_A"),
            ctx.settings_order().fresh(),
        ));
    });
    run("宿主写设置", true, &|| {
        let patch = crate::settings::sanitize_settings_patch(&json!({ "showEffects": true }));
        drop(ctx.write_host_settings_gated(&patch, |_| Vec::new()));
    });
}

#[test]
fn write_bg_pin_moves_pins_between_session_and_settings() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    ctx.engine().install(crate::test_support::test_engine());
    let read = |key: &str| ctx.read_settings(|c| c.settings.get(key).cloned());
    let session = || {
        ctx.engine()
            .read(|e| e.tracker().bg.bg_session_pins.clone())
            .expect("引擎已装配")
    };

    // 不在战棋局：本局置顶不落、不写设置
    let w = write_bg_pin(
        &ctx,
        &toggle(BgPinKind::Minion, "BG_A"),
        ctx.settings_order().fresh(),
    )
    .expect("入参齐全");
    assert!(w.saved.is_none() && w.patch.is_empty());
    drop(w);
    assert_eq!(session(), BgPins::default());

    // 战棋局、没开「记住」：只改本局置顶（金卡按根 id 记），不写设置
    let _ = ctx.engine().with(|e| e.tracker_mut().bg.bg_mode = true);
    let w = write_bg_pin(
        &ctx,
        &toggle(BgPinKind::Minion, "BG_MURLOC_G"),
        ctx.settings_order().fresh(),
    )
    .expect("入参齐全");
    assert!(w.saved.is_none(), "没开「记住」不写设置");
    assert_eq!(w.pins.minions, ["BG_MURLOC"]);
    drop(w);
    assert_eq!(session().minions, ["BG_MURLOC"]);
    assert_ne!(read("bgPinnedMinions"), Some(json!(["BG_MURLOC"])));

    // 打开「记住」：本局这份写进设置
    let w = write_bg_pin(&ctx, &remember(true), ctx.settings_order().fresh()).expect("入参齐全");
    assert!(matches!(w.saved, Some(Ok(true))), "{:?}", w.saved);
    drop(w);
    assert_eq!(read("bgPinsRemember"), Some(json!(true)));
    assert_eq!(read("bgPinnedMinions"), Some(json!(["BG_MURLOC"])));

    // 开着时翻转：改写设置（种族按部落口径），不动本局置顶
    let w = write_bg_pin(
        &ctx,
        &toggle(BgPinKind::Race, "MECHANICAL"),
        ctx.settings_order().fresh(),
    )
    .expect("入参齐全");
    assert!(matches!(w.saved, Some(Ok(true))), "{:?}", w.saved);
    assert!(w.pins.remember);
    drop(w);
    assert_eq!(read("bgPinnedRaces"), Some(json!(["MECH"])));
    assert!(session().races.is_empty());

    // 关掉「记住」：设置清空，当前这份留在本局
    let w = write_bg_pin(&ctx, &remember(false), ctx.settings_order().fresh()).expect("入参齐全");
    assert!(matches!(w.saved, Some(Ok(true))), "{:?}", w.saved);
    drop(w);
    assert_eq!(read("bgPinsRemember"), Some(json!(false)));
    assert_eq!(read("bgPinnedMinions"), Some(json!([])));
    assert_eq!(read("bgPinnedRaces"), Some(json!([])));
    let kept = session();
    assert_eq!(kept.minions, ["BG_MURLOC"]);
    assert_eq!(kept.races, ["MECH"]);

    // 入参缺字段：不成立（命令体回 invalid）
    let incomplete = BgPinRequest {
        op: BgPinOp::Remember,
        ..BgPinRequest::default()
    };
    assert!(write_bg_pin(&ctx, &incomplete, ctx.settings_order().fresh()).is_none());
}

/// `bg-pin` 先到达、命令体后跑，期间一条更晚到达的 `set-setting` 已先写了同一个置顶键——按到达序
/// 本次补丁整份被剔除（`Ok(false)`），回包必须是提交时的快照（那条后到的写的值），不是决策值「再加一项」；
/// 部分剔除（打开「记住」的三个键里只有一个被后到的写盖掉）时同理，回包与设置 / 下一帧的 `bgPanel.pins` 一致。
#[test]
fn bg_pin_reply_is_the_committed_snapshot_when_a_later_write_wins() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    ctx.engine().install(crate::test_support::test_engine());
    let _ = ctx.engine().with(|e| e.tracker_mut().bg.bg_mode = true);
    let read = |key: &str| ctx.read_settings(|c| c.settings.get(key).cloned());
    let write = |patch: serde_json::Value, seq: u64| {
        let mut patch = patch.as_object().cloned().expect("补丁是对象");
        ctx.write_settings_ordered(&mut patch, seq, false)
    };

    // 开着「记住」、设置里置顶了 BG_X
    write(
        json!({ "bgPinsRemember": true, "bgPinnedMinions": ["BG_X"] }),
        ctx.settings_order().fresh(),
    )
    .expect("写设置");
    // bg-pin 先领号；随后到达的 set-setting 先跑完，把随从置顶改成 BG_Z
    let pin_seq = ctx.settings_order().fresh();
    write(
        json!({ "bgPinnedMinions": ["BG_Z"] }),
        ctx.settings_order().fresh(),
    )
    .expect("写设置");
    let w = write_bg_pin(&ctx, &toggle(BgPinKind::Minion, "BG_Y"), pin_seq).expect("入参齐全");
    assert!(
        matches!(w.saved, Some(Ok(false))),
        "整份补丁已被后到的写覆盖：{:?}",
        w.saved
    );
    assert_eq!(
        w.pins.minions,
        ["BG_Z"],
        "回包是生效值，不是决策值 [BG_Z, BG_Y]"
    );
    assert!(w.pins.remember);
    drop(w);
    assert_eq!(read("bgPinnedMinions"), Some(json!(["BG_Z"])));

    // 部分剔除：「关掉记住」先领号，另一扇窗随后到达的 `{bgPinsRemember: true}` 先跑完——本次三个键里
    // bgPinsRemember 被剔除、两份列表照写清空。决策值会说「记住已关、本局置顶 [BG_Z]」，实际生效的是
    // 「记住仍开、设置里两份已空」：回包随实际
    let pin_seq = ctx.settings_order().fresh();
    write(
        json!({ "bgPinsRemember": true }),
        ctx.settings_order().fresh(),
    )
    .expect("写设置");
    let w = write_bg_pin(&ctx, &remember(false), pin_seq).expect("入参齐全");
    assert!(matches!(w.saved, Some(Ok(true))), "{:?}", w.saved);
    assert!(
        !w.patch.contains_key("bgPinsRemember"),
        "被后到的写盖过的键已剔除"
    );
    assert!(w.pins.remember, "记住仍开着");
    assert!(
        w.pins.minions.is_empty() && w.pins.races.is_empty(),
        "{:?}",
        w.pins
    );
    drop(w);
    assert_eq!(read("bgPinsRemember"), Some(json!(true)));
    assert_eq!(read("bgPinnedMinions"), Some(json!([])));
}
