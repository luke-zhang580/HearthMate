use super::{
    settings_invoke_arg, write_restore_prev, write_ui_mode, RESTORE_PREV_SETTINGS_COMMAND,
};
use hm_contract::ipc::{SetUiModeRequest, UiModeSource};
use hm_contract::prev_settings::{SettingsSnapshotKind, PREV_SETTINGS_SNAPSHOT_MAX_BYTES};
use hm_contract::types::UiMode;
use serde_json::{json, Value};

/// 与 `set-setting` / `set-ui-mode` 同口径：invoke 包装层按 `payload` 领号，命令体先认领（被 ACL 拒掉的也认领）、
/// 再在设置串行闸下读落盘槽位、按到达序写；只有主窗有两个恢复入口。快照上限：宿主净化与契约常量同值。
#[test]
fn restore_prev_settings_is_sequenced_by_invoke_arrival_under_the_serial_gate() {
    assert_eq!(
        settings_invoke_arg(RESTORE_PREV_SETTINGS_COMMAND),
        Some(Some("payload"))
    );
    let policy = crate::ipc::IPC_CHANNEL_POLICY
        .iter()
        .find(|p| p.command() == RESTORE_PREV_SETTINGS_COMMAND)
        .expect("restore-prev-settings 已登记");
    assert_eq!(policy.args, &["payload"]);
    assert_eq!(policy.roles, crate::ipc::MAIN_ONLY);
    assert_eq!(
        hm_domain::settings_rules::setting_json_max_bytes("prevSettingsSnapshot"),
        PREV_SETTINGS_SNAPSHOT_MAX_BYTES,
        "设置页拼快照的上限必须与宿主净化同值（IR-G1c-09）"
    );
}

/// 端到端：没有快照时不写；设置页切专家留下 `mode` 快照、再放一份 `skin` 快照 → 恢复 `mode` 退回普通口径
/// （uiMode / 模块开关 / 计数器表）且只清 `mode`；恢复 `skin` 写回皮肤键、槽位清空；再点一次无事可做；
/// 过期的号整份被剔除。
#[test]
fn write_restore_prev_restores_one_kind_and_keeps_the_other() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    let read = |key: &str| ctx.read_settings(|c| c.settings.get(key).cloned());
    let slot = || -> Value {
        serde_json::from_str(
            read("prevSettingsSnapshot")
                .and_then(|v| v.as_str().map(str::to_string))
                .as_deref()
                .unwrap_or("{}"),
        )
        .expect("快照是 JSON")
    };
    let w = write_restore_prev(
        &ctx,
        SettingsSnapshotKind::Mode,
        ctx.settings_order().fresh(),
    );
    assert!(w.saved.is_none() && w.patch.is_empty(), "没有快照不该写");
    drop(w);
    // 设置页切专家：mode 快照存切换前的普通口径
    let expert = SetUiModeRequest {
        mode: UiMode::Expert,
        source: UiModeSource::Settings,
        ..SetUiModeRequest::default()
    };
    let w = write_ui_mode(&ctx, &expert, ctx.settings_order().fresh());
    assert!(matches!(w.saved, Ok(true)), "{:?}", w.saved);
    drop(w);
    assert_eq!(read("showEffects"), Some(json!(true)));
    let mut both = slot();
    both["skin"] = json!({ "skinAccent": "#112233" });
    ctx.write_settings(
        json!({ "prevSettingsSnapshot": both.to_string(), "skinAccent": "#000000" })
            .as_object()
            .expect("对象"),
    )
    .expect("写");
    // 恢复上次设置（mode）：整组退回，skin 那一类留着
    let w = write_restore_prev(
        &ctx,
        SettingsSnapshotKind::Mode,
        ctx.settings_order().fresh(),
    );
    assert!(matches!(w.saved, Some(Ok(true))), "{:?}", w.saved);
    assert!(w.patch.contains_key("counterModes"));
    drop(w);
    assert_eq!(read("uiMode"), Some(json!("normal")));
    assert_eq!(read("showEffects"), Some(json!(false)), "模块开关一并退回");
    assert_eq!(
        read("counterModes").map(|m| m["fatigue"].clone()),
        Some(json!({ "mine": "auto", "opp": "auto" })),
        "计数器表一并退回"
    );
    assert_eq!(
        read("skinAccent"),
        Some(json!("#000000")),
        "模式恢复不碰皮肤键"
    );
    let rest = slot();
    assert_eq!(rest.get("mode"), None, "恢复后模式那一类应清掉");
    assert_eq!(
        rest["skin"]["skinAccent"],
        json!("#112233"),
        "皮肤快照被一并清掉"
    );
    // 恢复上一个（skin）：写回皮肤键，槽位两类都空 → `{}`
    let w = write_restore_prev(
        &ctx,
        SettingsSnapshotKind::Skin,
        ctx.settings_order().fresh(),
    );
    assert!(matches!(w.saved, Some(Ok(true))), "{:?}", w.saved);
    drop(w);
    assert_eq!(read("skinAccent"), Some(json!("#112233")));
    assert_eq!(read("uiMode"), Some(json!("normal")), "皮肤恢复不带模式键");
    assert_eq!(read("prevSettingsSnapshot"), Some(json!("{}")));
    let w = write_restore_prev(
        &ctx,
        SettingsSnapshotKind::Skin,
        ctx.settings_order().fresh(),
    );
    assert!(w.saved.is_none(), "再点一次：没有可恢复的键");
    drop(w);
    // 已过期的写（更早到达的号）整份被剔除：不改任何键，槽位原样
    ctx.write_settings(
        json!({ "prevSettingsSnapshot": r##"{"__v":2,"skin":{"skinAccent":"#445566"}}"## })
            .as_object()
            .expect("对象"),
    )
    .expect("写");
    let w = write_restore_prev(&ctx, SettingsSnapshotKind::Skin, 0);
    assert!(matches!(w.saved, Some(Ok(false))), "{:?}", w.saved);
    drop(w);
    assert_eq!(read("skinAccent"), Some(json!("#112233")));
    assert_eq!(slot()["skin"]["skinAccent"], json!("#445566"));
}

/// 快照里的高级层皮肤 JSON 过与 `set-setting` 同一道宿主皮肤闸——过不了就摘掉（不写、当前值不动），其余皮肤键
/// 照写、这一类槽位照常清掉，原因随结论带出（回包 `skinIssues`）；过得了的照常写回、不带原因。
#[test]
fn write_restore_prev_screens_the_snapshot_skin_json() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    let read = |key: &str| ctx.read_settings(|c| c.settings.get(key).cloned());
    let current = r##"{"accent":{"color":"#30b0c7"}}"##;
    let snapshot = json!({
        "__v": 2,
        "skin": { "skinAccent": "#112233", "skinAdvancedJson": r#"{"schemaVersion":2}"# }
    });
    ctx.write_settings(
        json!({
            "prevSettingsSnapshot": snapshot.to_string(),
            "skinAccent": "#000000",
            "skinAdvancedJson": current,
        })
        .as_object()
        .expect("对象"),
    )
    .expect("写");
    let w = write_restore_prev(
        &ctx,
        SettingsSnapshotKind::Skin,
        ctx.settings_order().fresh(),
    );
    assert!(matches!(w.saved, Some(Ok(true))), "{:?}", w.saved);
    assert!(
        !w.patch.contains_key("skinAdvancedJson"),
        "坏的高级层被摘掉"
    );
    let issues = serde_json::to_value(w.skin_issues.clone()).expect("序列化");
    drop(w);
    assert_eq!(
        issues,
        json!([{ "code": "schemaVersionTooNew", "params": { "v": 2.0, "max": 1.0 } }])
    );
    assert_eq!(read("skinAccent"), Some(json!("#112233")), "其余皮肤键照写");
    assert_eq!(
        read("skinAdvancedJson"),
        Some(json!(current)),
        "当前高级层不动"
    );
    assert_eq!(read("prevSettingsSnapshot"), Some(json!("{}")));
    // 过得了的高级层照常写回
    let good = r##"{"accent":{"color":"#d94f9a"}}"##;
    ctx.write_settings(
        json!({
            "prevSettingsSnapshot": json!({ "__v": 2, "skin": { "skinAdvancedJson": good } }).to_string(),
        })
        .as_object()
        .expect("对象"),
    )
    .expect("写");
    let w = write_restore_prev(
        &ctx,
        SettingsSnapshotKind::Skin,
        ctx.settings_order().fresh(),
    );
    assert!(matches!(w.saved, Some(Ok(true))), "{:?}", w.saved);
    assert!(w.skin_issues.is_none());
    drop(w);
    assert_eq!(read("skinAdvancedJson"), Some(json!(good)));
}
