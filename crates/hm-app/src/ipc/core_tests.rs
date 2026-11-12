use super::{side_effects_for, SideEffect};
use crate::settings::sanitize_settings_patch;
use serde_json::json;

fn steps(patch: serde_json::Value, prev_hotkey: &str) -> Vec<SideEffect> {
    side_effects_for(&sanitize_settings_patch(&patch), prev_hotkey)
}

/// 包装层与命令体算出的指纹逐字相同（缺参数与 null 同形，窗口 / 命令不同就不同）。
#[test]
fn settings_invoke_fingerprint_matches_between_wrapper_and_body() {
    use super::{settings_invoke_fingerprint as fp, SET_LANG_COMMAND, SET_SETTING_COMMAND};
    let payload = json!({"patch": {"overlayOpacity": 0.5, "showGrave": true}});
    // 包装层：从原始载荷取；命令体：反序列化后的 Option<Value>
    let body: Option<serde_json::Value> =
        serde_json::from_value(payload["patch"].clone()).expect("反序列化");
    assert_eq!(
        fp(SET_SETTING_COMMAND, "main", payload.get("patch")),
        fp(SET_SETTING_COMMAND, "main", body.as_ref())
    );
    assert_eq!(
        fp(SET_SETTING_COMMAND, "main", None),
        fp(
            SET_SETTING_COMMAND,
            "main",
            Some(&json!(null)).filter(|v| !v.is_null())
        )
    );
    assert_ne!(
        fp(SET_SETTING_COMMAND, "main", body.as_ref()),
        fp(SET_SETTING_COMMAND, "overlay", body.as_ref()),
        "窗口不同：补丁过滤口径不同，不能互换"
    );
    assert_ne!(
        fp(SET_SETTING_COMMAND, "main", Some(&json!("en-US"))),
        fp(SET_LANG_COMMAND, "main", Some(&json!("en-US")))
    );
}

/// 接线守卫：`skin-remove-image` / `skin-preset-select` / `skin-preset-delete` 在 invoke
/// 包装层领号，命令体先认领（被 ACL 拒掉的也认领）再按到达序写；不得再走「此刻到达」的
/// `ctx.write_settings(`。指纹取的参数名必须与入参登记面（`IPC_CHANNEL_POLICY` 的 `args`）
/// 一致，否则包装层与命令体的指纹对不上、号永远认领不到。
#[test]
fn skin_commands_are_sequenced_by_invoke_arrival() {
    use super::{
        settings_invoke_arg, SET_LANG_COMMAND, SET_SETTING_COMMAND, SKIN_PRESET_DELETE_COMMAND,
        SKIN_PRESET_SELECT_COMMAND, SKIN_REMOVE_IMAGE_COMMAND,
    };
    assert_eq!(
        settings_invoke_arg(SET_SETTING_COMMAND),
        Some(Some("patch"))
    );
    assert_eq!(settings_invoke_arg(SET_LANG_COMMAND), Some(Some("lang")));
    assert_eq!(
        settings_invoke_arg(SKIN_PRESET_SELECT_COMMAND),
        Some(Some("id"))
    );
    assert_eq!(
        settings_invoke_arg(SKIN_PRESET_DELETE_COMMAND),
        Some(Some("id"))
    );
    assert_eq!(settings_invoke_arg(SKIN_REMOVE_IMAGE_COMMAND), Some(None));
    assert_eq!(settings_invoke_arg("skin_preset_list"), None);

    // 指纹取的参数名 = 通道登记面（`IPC_CHANNEL_POLICY`）的入参名
    for command in [
        SET_SETTING_COMMAND,
        SET_LANG_COMMAND,
        SKIN_PRESET_SELECT_COMMAND,
        SKIN_PRESET_DELETE_COMMAND,
        SKIN_REMOVE_IMAGE_COMMAND,
    ] {
        let policy = crate::ipc::IPC_CHANNEL_POLICY
            .iter()
            .find(|p| p.command() == command)
            .unwrap_or_else(|| panic!("{command} 不在 IPC_CHANNEL_POLICY 里"));
        assert!(policy.args.len() <= 1, "{command}：设置类命令至多一个入参");
        assert_eq!(
            settings_invoke_arg(command),
            Some(policy.args.first().copied()),
            "{command}：指纹参数名与通道登记面的入参名不一致"
        );
    }
}

/// 三个集成共用一次同步，失败按集成归属、预期态不算失败。复现：Twitch 开着、
/// 频道还没填时改 OBS 密码——旧实现整次同步返回 Err，`applyErrors == ["syncObsClient"]`。
#[tokio::test]
async fn integration_failures_are_attributed_to_their_own_step() {
    use std::sync::Arc;

    use super::integration_step_result;
    use crate::integrations::{test_host::StubHost, IntegrationHost, Integrations};

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";
    let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
    let mut integrations = Integrations::default();
    let settings = hm_contract::types::AppSettings {
        obs_enabled: true,
        obs_url: "ws://127.0.0.1:1".to_owned(),
        twitch_enabled: true,
        twitch_channel: String::new(),
        ..hm_contract::types::AppSettings::default()
    };
    let apply_errors = |report: &Result<crate::integrations::IntegrationsSyncReport, String>,
                        patch: serde_json::Value| {
        steps(patch, "")
            .iter()
            .filter_map(|step| step.integration().map(|kind| (step.name(), kind)))
            .filter(|(_, kind)| integration_step_result(report, *kind).is_err())
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    };

    let report = Ok(integrations.sync(&settings, &host, TOKEN));
    assert!(
        apply_errors(&report, json!({"obsPassword": "x"})).is_empty(),
        "Twitch 配置不完整是预期态，也不该记到 OBS 头上"
    );
    assert!(apply_errors(&report, json!({"twitchEnabled": true})).is_empty());

    // 真正的失败（OBS 地址解析不出 ws/wss 端点）只记在 syncObsClient 上，一个补丁碰到两个集成
    // 也只记一次。`wss://` 已支持，这里用 opt-in 远程后的非 ws/wss scheme 触发 ObsBadUrl
    let bad = hm_contract::types::AppSettings {
        obs_url: "http://127.0.0.1:4455".to_owned(),
        obs_allow_remote: true,
        ..settings.clone()
    };
    let report = Ok(integrations.sync(&bad, &host, TOKEN));
    assert_eq!(
        apply_errors(
            &report,
            json!({"obsUrl": "http://127.0.0.1:4455", "twitchChannel": ""})
        ),
        vec!["syncObsClient"]
    );
    assert!(apply_errors(&report, json!({"twitchNick": "x"})).is_empty());

    // 集成没装配：每个集成步骤都失败
    let missing: Result<crate::integrations::IntegrationsSyncReport, String> =
        Err("集成未装配".to_owned());
    assert_eq!(
        apply_errors(
            &missing,
            json!({"obsPassword": "x", "httpOverlayPort": 9700})
        ),
        vec!["syncObsClient", "syncHttpOverlay"]
    );
    integrations.stop_all();
}

#[test]
fn plain_patch_only_broadcasts() {
    assert_eq!(
        steps(json!({"showGrave": false}), ""),
        vec![SideEffect::Broadcast]
    );
}

#[test]
fn overlay_preview_flushes_on_open_and_close() {
    for preview in [true, false] {
        assert_eq!(
            steps(json!({"overlayPreview": preview}), ""),
            vec![SideEffect::SyncTrayMenu, SideEffect::OverlayPreviewFlush]
        );
    }
}

#[test]
fn language_patch_runs_apply_language_then_tray_then_broadcast() {
    let s = steps(json!({"lang": "en-US"}), "");
    assert_eq!(
        s,
        vec![
            SideEffect::ApplyLanguage("en-US"),
            // lang 在 SETTINGS_TRAY_MENU_KEYS 里
            SideEffect::SyncTrayMenu,
            SideEffect::Broadcast
        ]
    );
}

#[test]
fn hotkey_group_change_reregisters_once() {
    // 同一个值不算变，但它在 SETTINGS_HOTKEY_KEYS 里
    // 仍会触发整组重注册——两条判据是 or，结果只推一步
    let s = steps(json!({"hotkeyToggleOverlay": "Alt+H"}), "Alt+H");
    assert_eq!(
        s.iter()
            .filter(|x| **x == SideEffect::RegisterHotkeys)
            .count(),
        1
    );
    let s2 = steps(json!({"hotkeyPanelBg": "Alt+B"}), "Alt+H");
    assert!(s2.contains(&SideEffect::RegisterHotkeys));
}

/// 托盘建 / 拆看 `trayResident`，两键任一改动都要重同步托盘（各推一次）。
#[test]
fn tray_resident_or_minimize_change_syncs_tray_once() {
    let count = |s: Vec<SideEffect>| s.iter().filter(|x| **x == SideEffect::SyncTray).count();
    assert_eq!(count(steps(json!({"trayResident": false}), "")), 1);
    assert_eq!(count(steps(json!({"minimizeToTray": true}), "")), 1);
    assert_eq!(
        count(steps(
            json!({"trayResident": false, "minimizeToTray": false}),
            ""
        )),
        1
    );
    assert_eq!(count(steps(json!({"showGrave": false}), "")), 0);
}

#[test]
fn streamer_on_flushes_instead_of_debounced_broadcast() {
    let s = steps(json!({"streamerMode": true}), "");
    assert!(s.contains(&SideEffect::StreamerFlush));
    assert!(
        !s.contains(&SideEffect::Broadcast),
        "隐私边界不走 80ms 合并"
    );
    // 关掉主播模式走正常广播
    let off = steps(json!({"streamerMode": false}), "");
    assert!(off.contains(&SideEffect::Broadcast));
    assert!(!off.contains(&SideEffect::StreamerFlush));
}

#[test]
fn update_check_only_scheduled_when_turned_on() {
    assert!(steps(json!({"checkUpdates": true}), "").contains(&SideEffect::ScheduleUpdateCheck));
    assert!(!steps(json!({"checkUpdates": false}), "").contains(&SideEffect::ScheduleUpdateCheck));
}

#[test]
fn multi_key_patch_keeps_every_step_and_ts_order() {
    let s = steps(
        json!({
            "lang": "zh-CN", "clickThroughLocked": true, "minimizeToTray": true,
            "autoLaunch": true, "clipboardWatch": true, "extraWindows": true,
            "obsEnabled": true, "twitchEnabled": true, "httpOverlayEnabled": true,
            "proxyMode": "direct", "cloudStatsEnabled": true, "metaDemoMode": true,
            "memoryReaderEnabled": true
        }),
        "",
    );
    let names: Vec<_> = s.iter().map(SideEffect::name).collect();
    assert_eq!(
        names,
        vec![
            "applyLanguage",
            "clickThroughLocked",
            "syncTrayMenu",
            "syncTray",
            "applyAutoLaunch",
            "syncClipboardWatch",
            "syncExtraWindows",
            "syncObsClient",
            "syncTwitchBot",
            "syncHttpOverlay",
            "applyProxySettings",
            "syncCloudStats",
            "syncMetaDemoMode",
            "syncMemoryReader",
            "broadcast",
        ]
    );
}

/// 设置页手填 `hsPath` 要当场重算安装目录，且排在推帧之前——旧实现只排一次
/// 80 ms 广播，那一刻还没重算；重算要等下一拍进程探测、结果又不广播，炉石没开时拒绝原因
/// （「目录不存在 / 不是炉石目录」）永远到不了渲染层。
#[test]
fn hs_path_patch_recomputes_install_dir_before_broadcast() {
    for value in ["C:\\Games\\Hearthstone", ""] {
        let names: Vec<_> = steps(json!({ "hsPath": value }), "")
            .iter()
            .map(SideEffect::name)
            .collect();
        assert_eq!(
            names,
            vec!["refreshHsInstallDir", "broadcast"],
            "hsPath={value:?}"
        );
    }
    // 同补丁打开主播模式：重算仍在同步推帧之前
    let names: Vec<_> = steps(json!({ "hsPath": "", "streamerMode": true }), "")
        .iter()
        .map(SideEffect::name)
        .collect();
    assert_eq!(names, vec!["refreshHsInstallDir", "streamerFlush"]);
    // 别的键不触发重算
    assert!(!steps(json!({"showGrave": true}), "")
        .iter()
        .any(|s| s.name() == "refreshHsInstallDir"));
}

#[test]
fn click_through_carries_the_target_value() {
    assert_eq!(
        steps(json!({"clickThroughLocked": true}), "")[0],
        SideEffect::ClickThroughLocked(true)
    );
    assert_eq!(
        steps(json!({"clickThroughLocked": false}), "")[0],
        SideEffect::ClickThroughLocked(false)
    );
}

/* ── 回包与手拼的 JSON 逐字节对拍 ── */

fn wire<T: serde::Serialize>(x: &T) -> String {
    serde_json::to_string(x).expect("序列化")
}

/// `renderer-ready` / `set-lang` / `set-setting`：每条出口的回包与手拼的 JSON 逐字节相同，
/// 并能按同一类型读回。
#[test]
fn core_replies_match_the_hand_built_json() {
    use super::{applied_failure, applied_from};
    use crate::ipc::reply;
    use hm_contract::ipc::{IpcApplied, IpcErrorCode, IpcReply, IpcResult};

    // renderer-ready：成功 null；越权 forbidden 信封
    let ready: IpcReply<()> = IpcReply::Data(());
    assert_eq!(wire(&ready), "null");
    let denied: IpcReply<()> = IpcReply::Failed(IpcResult::failure(IpcErrorCode::Forbidden));
    assert_eq!(wire(&denied), r#"{"ok":false,"error":"forbidden"}"#);
    assert_eq!(
        serde_json::from_str::<IpcReply<()>>(&wire(&ready)).expect("读回"),
        ready
    );
    assert_eq!(
        serde_json::from_str::<IpcReply<()>>(&wire(&denied)).expect("读回"),
        denied
    );

    // set-lang / set-setting：成功（含部分副作用失败）、入参非法、没写成、越权
    let cases: [(IpcApplied, serde_json::Value); 5] = [
        (reply::ok_applied(&[]), json!({"ok": true, "error": null})),
        (
            reply::ok_applied(&["syncTray".to_string(), "syncObsClient".to_string()]),
            json!({"ok": true, "error": null, "applyErrors": ["syncTray", "syncObsClient"]}),
        ),
        (
            applied_failure(IpcErrorCode::Invalid),
            json!({"ok": false, "error": "invalid"}),
        ),
        (
            applied_failure(IpcErrorCode::Write),
            json!({"ok": false, "error": "write"}),
        ),
        (
            applied_from(IpcResult::failure(IpcErrorCode::Forbidden)),
            json!({"ok": false, "error": "forbidden"}),
        ),
    ];
    for (typed, old) in cases {
        assert_eq!(wire(&typed), wire(&old));
        let back: IpcApplied = serde_json::from_str(&wire(&old)).expect("读回");
        assert_eq!(back, typed);
    }
}

/// `set-setting` 补丁里的 `skinAdvancedJson` 被宿主皮肤闸摘掉时，回包带原因——多键补丁 `ok` +
/// `skinIssues`（其余键照写），只剩它时 `invalid` + `skinIssues`；没摘时线上字节与改前相同。
#[test]
fn set_setting_reply_reports_screened_skin_json() {
    use super::{applied_failure, with_skin_issues};
    use crate::ipc::reply;
    use hm_contract::ipc::{IpcApplied, IpcErrorCode};

    let mut patch = serde_json::Map::new();
    patch.insert("skinAccent".into(), json!("#e0a13a"));
    patch.insert("skinAdvancedJson".into(), json!(r#"{"schemaVersion":2}"#));
    let issues = crate::skin_vm::screen_skin_patch(&mut patch);
    assert_eq!(
        patch.keys().map(String::as_str).collect::<Vec<_>>(),
        ["skinAccent"],
        "只摘坏的高级层，其余键照写"
    );
    let want_issues = json!([
        { "code": "schemaVersionTooNew", "params": { "v": 2.0, "max": 1.0 } }
    ]);
    let multi = with_skin_issues(reply::ok_applied(&[]), issues.clone());
    assert_eq!(
        wire(&multi),
        wire(&json!({ "ok": true, "error": null, "skinIssues": want_issues }))
    );
    let only = with_skin_issues(applied_failure(IpcErrorCode::Invalid), issues);
    assert_eq!(
        wire(&only),
        wire(&json!({ "ok": false, "error": "invalid", "skinIssues": want_issues }))
    );
    for typed in [multi, only] {
        let back: IpcApplied = serde_json::from_str(&wire(&typed)).expect("读回");
        assert_eq!(back, typed);
    }
    // 没摘：与改前同字节
    assert_eq!(
        wire(&with_skin_issues(reply::ok_applied(&[]), None)),
        wire(&json!({ "ok": true, "error": null }))
    );
}

/// `get-state`：回包原样携带快照那棵树（与直接回 `Value` 逐字节相同），形状是 `AppState`
/// （顶层键集与 `AppState` 相同；首键 `seq`、末键 `i18n`，与广播同一条拼装路径）。
#[test]
fn get_state_snapshot_is_wire_transparent_and_app_state_shaped() {
    use hm_contract::ipc::{AppStateSnapshot, IpcReply};
    use std::collections::BTreeSet;

    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    let old = crate::app::state_snapshot(&ctx);
    let reply: IpcReply<AppStateSnapshot> = IpcReply::Data(super::snapshot_reply(old.clone()));
    assert_eq!(wire(&reply), wire(&old), "线上字节必须与改造前相同");
    let back: IpcReply<AppStateSnapshot> = serde_json::from_str(&wire(&reply)).expect("读回");
    assert_eq!(back, reply);

    let map = old.as_object().expect("快照是对象");
    let keys: BTreeSet<&str> = map.keys().map(String::as_str).collect();
    let shape = serde_json::to_value(hm_contract::types::AppState::default()).expect("序列化");
    let mut want: BTreeSet<&str> = shape
        .as_object()
        .expect("AppState 是对象")
        .keys()
        .map(String::as_str)
        .collect();
    // `status`（StatusVM）是 Option + skip_serializing_if：默认值不写出，快照里恒有
    want.insert("status");
    // `overlay`（悬浮层阶段机）同上：可选字段、快照里恒有
    want.insert("overlay");
    // `counterBadges`（计数徽章）同上：可选字段，快照里恒有
    want.insert("counterBadges");
    // `oppPanel`（对手面板）同上：可选字段，快照里恒有
    want.insert("oppPanel");
    // `deckPanel`（卡组面板告警行 / 底栏胶囊）同上：可选字段，快照里恒有
    want.insert("deckPanel");
    // `skin`（SkinFrameVM）同样默认不写出；它是分片，快照里恒有
    want.insert("skin");
    assert_eq!(keys, want, "get-state 的顶层键集必须就是 AppState 的字段集");
    assert_eq!(map.keys().next().map(String::as_str), Some("seq"));
    assert_eq!(map.keys().next_back().map(String::as_str), Some("i18n"));
    // 不是对象（不会发生）时回空对象而不是 panic
    assert_eq!(
        super::snapshot_reply(serde_json::Value::Null),
        AppStateSnapshot::default()
    );
}

/// `get-state` 的 `audience` 与 `subscribe-state-stream` 同一套归一。
///
/// - 没声明、`null`、不认识的值、非主窗声明：回包与改造前同字节（`seq` 除外，每取一次前进一格）；
/// - 主窗声明主窗投影：顶层键恰好是 `MAIN_PROJECTION_KEYS` 加 `i18n`，字典照带、与全量同值。
#[test]
fn get_state_trims_only_for_a_declared_main_projection() {
    use hm_contract::ipc::{AppStateSnapshot, MAIN_PROJECTION_KEYS, STATE_STREAM_AUDIENCE_MAIN};
    use std::collections::BTreeSet;

    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    ctx.stores()
        .with_deck_lib_mut(|lib| lib.sync_collection_deck(1, "测试卡组", "AAECAQcGkAI=", None))
        .expect("保存收藏卡组");
    let locales = dir.path().join("locales");
    std::fs::create_dir_all(&locales).expect("建字典目录");
    std::fs::write(locales.join("zh-CN.json"), r#"{"status.title":"状态"}"#).expect("写字典");
    ctx.replace_i18n(crate::context::I18n::read(&locales, "zh-CN"));
    // 两次取快照之间只有 seq 会变：抹成同一个值再比字节（覆写已有键不改键序）
    let same_seq = |mut snap: AppStateSnapshot| {
        snap.0.insert("seq".to_string(), json!(0));
        wire(&snap)
    };
    let old = {
        let serde_json::Value::Object(map) = crate::app::state_snapshot(&ctx) else {
            panic!("快照是对象")
        };
        same_seq(AppStateSnapshot(map))
    };
    let declared = json!(STATE_STREAM_AUDIENCE_MAIN);
    for (label, audience) in [
        ("main", None),
        ("main", Some(serde_json::Value::Null)),
        ("main", Some(json!("overlay"))),
        ("main", Some(json!({ "keys": ["seq"] }))),
        ("overlay", Some(declared.clone())),
        ("panel-deck", Some(declared.clone())),
    ] {
        assert_eq!(
            same_seq(super::snapshot_for(&ctx, label, audience.as_ref())),
            old,
            "{label} / {audience:?}：回包与改造前同字节"
        );
    }

    let lean = super::snapshot_for(&ctx, "main", Some(&declared)).0;
    let keys: BTreeSet<&str> = lean.keys().map(String::as_str).collect();
    let mut want: BTreeSet<&str> = MAIN_PROJECTION_KEYS.into_iter().collect();
    want.insert("i18n");
    assert_eq!(keys, want, "主窗投影键与字典");
    assert_eq!(lean["deckLibRevision"], 1);
    assert_eq!(lean.keys().next().map(String::as_str), Some("seq"));
    assert_eq!(lean.keys().next_back().map(String::as_str), Some("i18n"));
    let full: serde_json::Value = serde_json::from_str(&old).expect("合法 JSON");
    assert_eq!(lean["i18n"], full["i18n"], "字典不按受众裁");
    assert_eq!(
        lean["i18n"]["status.title"],
        json!("状态"),
        "字典照带：hm-ui 首帧靠它取词"
    );
}
