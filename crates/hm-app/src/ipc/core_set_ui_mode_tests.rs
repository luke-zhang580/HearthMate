use super::{settings_invoke_arg, write_setting_patch, write_ui_mode, SET_UI_MODE_COMMAND};
use hm_contract::counters::{CounterVis, SpecialCounterId};
use hm_contract::ipc::{CounterModeOverride, CounterSide, SetUiModeRequest, UiModeSource};
use hm_contract::types::UiMode;
use serde_json::json;

/// 出厂计数器表里「疲劳·我方」改成 never 的整表（设置页改一格后 `set-setting { counterModes }` 提交的形状）。
fn table_with_fatigue_mine_never() -> serde_json::Value {
    let mut table = hm_domain::settings_rules::default_settings_map()["counterModes"].clone();
    table["fatigue"]["mine"] = json!("never");
    table
}

/// 与 `set-setting` / `skin-*` 同口径：invoke 包装层按 `payload` 领号，命令体先认领（被 ACL 拒掉的
/// 也认领）、再在设置串行闸下按到达序写；指纹参数名与通道登记面一致。
#[test]
fn set_ui_mode_is_sequenced_by_invoke_arrival_under_the_serial_gate() {
    assert_eq!(
        settings_invoke_arg(SET_UI_MODE_COMMAND),
        Some(Some("payload"))
    );
    let policy = crate::ipc::IPC_CHANNEL_POLICY
        .iter()
        .find(|p| p.command() == SET_UI_MODE_COMMAND)
        .expect("set-ui-mode 已登记");
    assert_eq!(policy.args, &["payload"]);
    assert_eq!(policy.roles, crate::ipc::MAIN_ONLY);
}

/// 入参：严格按契约读，缺参、不是对象、缺字段都回 None（命令体回 invalid）。
#[test]
fn parse_set_ui_mode_rejects_bad_shapes() {
    use super::parse_set_ui_mode;
    assert!(parse_set_ui_mode(None).is_none());
    assert!(parse_set_ui_mode(Some(&json!("expert"))).is_none());
    assert!(parse_set_ui_mode(Some(&json!({ "mode": "expert" }))).is_none());
    let ok = parse_set_ui_mode(Some(&json!({ "mode": "expert", "source": "onboarding" })))
        .expect("合法");
    assert_eq!(
        (ok.mode, ok.source),
        (UiMode::Expert, UiModeSource::Onboarding)
    );
}

/// 端到端：设置页切专家 → 12 个模块全开、计数器抬成 always、`mode` 快照含旧值；再从首启切回普通（引导未完成）→
/// 四项模块关、计数器全 auto、`onboardingStep` 只点亮第 5 步那一位。
#[test]
fn write_ui_mode_applies_the_ts_patch_atomically() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    let expert = SetUiModeRequest {
        mode: UiMode::Expert,
        source: UiModeSource::Settings,
        ..SetUiModeRequest::default()
    };
    let w = write_ui_mode(&ctx, &expert, ctx.settings_order().fresh());
    assert!(matches!(w.saved, Ok(true)), "{:?}", w.saved);
    assert!(!w.snapshot_skipped);
    assert!(w.patch.contains_key("prevSettingsSnapshot"));
    drop(w);
    let read = |key: &str| ctx.read_settings(|c| c.settings.get(key).cloned());
    assert_eq!(read("uiMode"), Some(json!("expert")));
    assert_eq!(read("showEffects"), Some(json!(true)));
    assert_eq!(read("showSession"), Some(json!(true)));
    assert_eq!(
        read("counterModes").map(|m| m["fatigue"].clone()),
        Some(json!({ "mine": "always", "opp": "always" }))
    );
    let snapshot: serde_json::Value = serde_json::from_str(
        read("prevSettingsSnapshot")
            .and_then(|v| v.as_str().map(str::to_string))
            .as_deref()
            .unwrap_or("{}"),
    )
    .expect("快照是 JSON");
    assert_eq!(snapshot["mode"]["uiMode"], json!("normal"));
    assert_eq!(snapshot["mode"]["showEffects"], json!(false));
    // 首启第 5 步（引导未完成）切回普通
    ctx.write_settings(
        json!({ "onboardingDone": false, "onboardingStep": 4 })
            .as_object()
            .expect("对象"),
    )
    .expect("写");
    let normal = SetUiModeRequest {
        mode: UiMode::Normal,
        source: UiModeSource::Onboarding,
        ..SetUiModeRequest::default()
    };
    let w = write_ui_mode(&ctx, &normal, ctx.settings_order().fresh());
    assert!(matches!(w.saved, Ok(true)), "{:?}", w.saved);
    drop(w);
    assert_eq!(read("uiMode"), Some(json!("normal")));
    assert_eq!(
        read("onboardingStep"),
        Some(json!(5)),
        "预览位保留 + 选档位"
    );
    assert_eq!(read("showEffects"), Some(json!(false)));
    assert_eq!(
        read("showSession"),
        Some(json!(true)),
        "普通模式不碰 showSession"
    );
    assert_eq!(
        read("counterModes").map(|m| m["fatigue"].clone()),
        Some(json!({ "mine": "auto", "opp": "auto" }))
    );
    // 已过期的写（更早到达的号）整份被剔除：不改任何键
    let stale = SetUiModeRequest {
        mode: UiMode::Expert,
        source: UiModeSource::Settings,
        ..SetUiModeRequest::default()
    };
    let w = write_ui_mode(&ctx, &stale, 0);
    assert!(matches!(w.saved, Ok(false)), "{:?}", w.saved);
    drop(w);
    assert_eq!(read("uiMode"), Some(json!("normal")));
}

/// 部分键过期的交错。到达序 1 = 设置页切专家（`set-ui-mode`），2 = `set-setting { showEffects: false,
/// counterModes: X }`；命令体按 2 → 1 执行（阻塞池不保序）。切专家只剔掉被 seq 2 写过的那两键（同键后到达者胜），
/// 其余模块开关照写成专家值，`uiMode` 与「恢复上次设置」快照照写且可读。
#[test]
fn ui_mode_drops_only_the_keys_a_later_set_setting_wrote() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    let read = |key: &str| ctx.read_settings(|c| c.settings.get(key).cloned());
    let seq_mode = ctx.settings_order().fresh();
    let seq_setting = ctx.settings_order().fresh();
    let table = table_with_fatigue_mine_never();
    let mut clean = crate::settings::sanitize_settings_patch(
        &json!({ "showEffects": false, "counterModes": table.clone() }),
    );
    let w = write_setting_patch(&ctx, &mut clean, seq_setting);
    assert!(matches!(w.saved, Ok(true)), "{:?}", w.saved);
    drop(w);
    let expert = SetUiModeRequest {
        mode: UiMode::Expert,
        source: UiModeSource::Settings,
        ..SetUiModeRequest::default()
    };
    let w = write_ui_mode(&ctx, &expert, seq_mode);
    assert!(matches!(w.saved, Ok(true)), "{:?}", w.saved);
    assert!(
        !w.patch.contains_key("showEffects") && !w.patch.contains_key("counterModes"),
        "被更晚到达的 set-setting 写过的键应剔掉：{:?}",
        w.patch.keys().collect::<Vec<_>>()
    );
    assert!(w.patch.contains_key("uiMode") && w.patch.contains_key("prevSettingsSnapshot"));
    drop(w);
    assert_eq!(read("uiMode"), Some(json!("expert")));
    assert_eq!(read("showEffects"), Some(json!(false)), "保持 seq 2 的值");
    assert_eq!(read("counterModes"), Some(table), "保持 seq 2 的计数器表");
    for (key, on) in hm_domain::ui_mode::ui_mode_show_patch(UiMode::Expert) {
        if key != "showEffects" {
            assert_eq!(read(key), Some(json!(on)), "{key} 应照写成专家值");
        }
    }
    let snapshot: serde_json::Value = serde_json::from_str(
        read("prevSettingsSnapshot")
            .and_then(|v| v.as_str().map(str::to_string))
            .as_deref()
            .unwrap_or("{}"),
    )
    .expect("快照是 JSON");
    assert_eq!(snapshot["mode"]["uiMode"], json!("normal"));
}

/// 到达序 1 = 设置页改一格计数器（`set-setting { counterModes }`），2 = 紧接着
/// 切专家；命令体按 2 → 1 执行。切专家读到的是旧表；seq 1 的整表随后因同键已被 seq 2 写过而整份剔除。请求带上渲染层
/// 的待确认层时刚改的那一格保住（never 不抬）；不带（写死空层）就被冲成专家默认 always——这正是要防的。
#[test]
fn pending_counter_layer_survives_a_reordered_set_setting() {
    for (with_pending, want_mine) in [(true, "never"), (false, "always")] {
        let dir = tempfile::tempdir().expect("临时目录");
        let ctx = crate::context::test_context(dir.path());
        let seq_setting = ctx.settings_order().fresh();
        let seq_mode = ctx.settings_order().fresh();
        let pending = if with_pending {
            vec![CounterModeOverride {
                id: SpecialCounterId::Fatigue,
                side: CounterSide::Mine,
                vis: CounterVis::Never,
            }]
        } else {
            Vec::new()
        };
        let expert = SetUiModeRequest {
            mode: UiMode::Expert,
            source: UiModeSource::Settings,
            pending_counter_modes: pending,
            ..SetUiModeRequest::default()
        };
        let w = write_ui_mode(&ctx, &expert, seq_mode);
        assert!(matches!(w.saved, Ok(true)), "{:?}", w.saved);
        drop(w);
        let mut clean = crate::settings::sanitize_settings_patch(
            &json!({ "counterModes": table_with_fatigue_mine_never() }),
        );
        let w = write_setting_patch(&ctx, &mut clean, seq_setting);
        assert!(
            matches!(w.saved, Ok(false)),
            "同键已被更晚到达的 set-ui-mode 写过，整份剔除：{:?}",
            w.saved
        );
        drop(w);
        let fatigue = ctx
            .read_settings(|c| c.settings.get("counterModes").cloned())
            .map(|m| m["fatigue"].clone());
        assert_eq!(
            fatigue,
            Some(json!({ "mine": want_mine, "opp": "always" })),
            "带待确认层 = {with_pending}"
        );
    }
}
