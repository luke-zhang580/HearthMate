//! 状态快照 / 就绪信号 / 语言 / 设置补丁。
//!
//! 四条命令的回包已类型化（契约 `hm_contract::ipc`，线上字节不变）——
//! `get-state` → `IpcReply<AppStateSnapshot>`（原样携带快照那棵树，形状是 `AppState`）、
//! `renderer-ready` → `IpcReply<()>`（成功 `null`）、`set-lang` / `set-setting` → `IpcApplied`。

// 命令返回 `Result<_, ()>`：失败一律走回包里的 `{ ok: false, error }`，`Err` 只在阻塞体 panic 时出现。
#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use hm_contract::ipc::{
    commands, AppStateSnapshot, IpcApplied, IpcErrorCode, IpcReply, IpcResult, SetUiModeReply,
};
use hm_contract::prev_settings::{
    restore_patch, RestorePrevSettingsReply, RestorePrevSettingsRequest, SettingsSnapshotKind,
    PREV_SETTINGS_SNAPSHOT_KEY,
};
use hm_contract::skin::SkinIssueVM;
use hm_core::bg::panel::{
    bg_pin_plan, bg_pins_vm, BgPanelSettings, BgPinPlan, BgPinReply, BgPinRequest, BgPins, BgPinsVM,
};
use hm_domain::settings_rules;
use serde_json::{Map, Value};
use tauri::{AppHandle, Manager, State, Window};

use crate::context::AppContext;
use crate::ipc::reply;
use crate::settings::{self, SettingsError};

/// 通道 `get-state`：完整快照（含 i18n 字典），渲染层首帧用。
///
/// 可选入参 `audience`：照本模块惯例是 `Option<Value>`，形状不对不拒，按没声明处理。取值与归一同
/// `subscribe-state-stream`（[`crate::state::FrameAudience::of_subscription`]）：
///
/// - hm-ui 主窗包声明主窗投影时，回包只带 `MAIN_PROJECTION_KEYS` 里的顶层键与字典；
/// - 悬浮层包（独立面板同包）不传，回包是按窗口 label 定受众的完整快照。
#[tauri::command]
pub async fn get_state(
    app: AppHandle,
    window: Window,
    audience: Option<Value>,
) -> Result<IpcReply<AppStateSnapshot>, ()> {
    crate::ipc::blocking(app, move |app| {
        get_state_blocking(window, app.state::<AppContext>(), audience.as_ref())
    })
    .await
}

fn get_state_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    audience: Option<&Value>,
) -> IpcReply<AppStateSnapshot> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-state") {
        return IpcReply::Failed(denied);
    }
    IpcReply::Data(snapshot_for(&ctx, window.label(), audience))
}

/// `label` 这扇窗、声明了 `audience`（`get-state` 的入参）时的快照回包。
///
/// 受众按订阅的规则归一（[`crate::state::FrameAudience::of_subscription`]）。与广播走同一条串行路径，seq 在构建时才取。
fn snapshot_for(ctx: &AppContext, label: &str, audience: Option<&Value>) -> AppStateSnapshot {
    let audience = crate::state::FrameAudience::of_subscription(label, audience);
    snapshot_reply(crate::app::state_snapshot_for(ctx, audience))
}

/// 快照 → `get-state` 的回包：原样携带那棵 JSON 树（`AppStateSnapshot` 是 `transparent`，线上字节不变）。
///
/// `state_snapshot` 恒回对象（`StateFrame::to_state_map` 加 `i18n`）；万一不是也不 panic，回空对象。
fn snapshot_reply(snapshot: Value) -> AppStateSnapshot {
    match snapshot {
        Value::Object(map) => AppStateSnapshot(map),
        _ => AppStateSnapshot::default(),
    }
}

/// 通道 `renderer-ready`：渲染层就绪。
///
/// **常规运行下也补发**快照（Tauri 的 webview 没有 `did-finish-load` 那样的事件）——
/// 页面刷新 / 独立面板新建之后不靠下一次 broadcast 才有内容。
#[tauri::command]
pub async fn renderer_ready(app: AppHandle, window: Window) -> Result<IpcReply<()>, ()> {
    crate::ipc::blocking(app, move |app| {
        renderer_ready_blocking(app.clone(), window, app.state::<AppContext>())
    })
    .await
}

fn renderer_ready_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
) -> IpcReply<()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), commands::RENDERER_READY) {
        return IpcReply::Failed(denied);
    }
    // 独立卡组面板就绪：先记下，它自己的首帧就带上；再广播给全屏悬浮层让出提示音
    let deck_panel_changed = crate::windows::note_extra_deck_window(&ctx, window.label(), true);
    crate::app::push_renderer_ready(&app, &ctx, window.label());
    if deck_panel_changed {
        crate::bus::broadcast(&app);
    }
    // 主窗已订阅 clipboard-deck：补扫一次，订阅前发出即丢的卡组码此刻补发
    if crate::clipboard::rescans_on_renderer_ready(window.label()) {
        crate::clipboard::on_main_renderer_ready(&app);
    }
    IpcReply::Data(())
}

/// 通道 `set-lang`：切语言。
///
/// 白名单归一化：非法值回退默认语言，不抛异常、不拼路径。
#[tauri::command]
pub async fn set_lang(
    app: AppHandle,
    window: Window,
    lang: Option<Value>,
) -> Result<IpcApplied, ()> {
    crate::ipc::blocking(app, move |app| {
        set_lang_blocking(app.clone(), window, app.state::<AppContext>(), lang)
    })
    .await
}

fn set_lang_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    lang: Option<Value>,
) -> IpcApplied {
    // 先认领到达序（被 ACL 拒掉的也认领，免得号一直挂在待认领表里）
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        SET_LANG_COMMAND,
        window.label(),
        lang.as_ref(),
    ));
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "set-lang") {
        return applied_from(denied);
    }
    // 依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    let safe = settings_rules::normalize_lang(lang.as_ref());
    let mut patch = Map::new();
    patch.insert("lang".to_string(), Value::from(safe));
    match ctx.write_settings_ordered(&mut patch, seq, false) {
        Ok(true) => {}
        // 更晚到达的切语言已经生效：这次什么也不做
        Ok(false) => return reply::ok_applied(&[]),
        Err(e) => {
            // settings 读失败会话 / 密钥后端不可用时 set 会失败：不能让渲染层拿到未处理拒绝
            tracing::warn!("[settings] set-lang 失败：{e}");
            return applied_failure(IpcErrorCode::Write);
        }
    }
    reply::ok_applied(&run_side_effects(
        &app,
        &ctx,
        &[SideEffect::ApplyLanguage(safe)],
    ))
}

/// 通道 `set-setting`：设置补丁 + 副作用。
///
/// 两段式：
/// 1. **只有「设置本身没写成」才回 `ipcWrite`**——`set` 失败时内存已回滚，确实等于没落盘；
/// 2. 落盘之后的副作用逐个隔离执行，单步失败只记名字，经 `applyErrors` 回给渲染层。
#[tauri::command]
pub async fn set_setting(
    app: AppHandle,
    window: Window,
    patch: Option<Value>,
) -> Result<IpcApplied, ()> {
    crate::ipc::blocking(app, move |app| {
        set_setting_blocking(app.clone(), window, app.state::<AppContext>(), patch)
    })
    .await
}

fn set_setting_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    patch: Option<Value>,
) -> IpcApplied {
    // 先认领到达序（被 ACL 拒掉的也认领，免得号一直挂在待认领表里）
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        SET_SETTING_COMMAND,
        window.label(),
        patch.as_ref(),
    ));
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "set-setting") {
        return applied_from(denied);
    }
    let raw = patch.unwrap_or(Value::Null);
    // 纵深：宿主不信任前端——非主窗角色只允许写 overlayPos* / overlaySize* 与
    // 三个就地工具条键，其余（含密钥 / 集成开关）丢弃
    let scoped = if window.label() == "main" {
        raw
    } else {
        settings_rules::restrict_settings_patch_to_overlay_keys(&raw)
    };
    let mut clean = settings::sanitize_settings_patch(&scoped);
    // 高级层皮肤 JSON 过与渲染层同一份的皮肤校验（hm_contract::skin），不过就摘掉。
    // 摘掉的原因随回包 `skinIssues` 回给渲染层（此前多键补丁照回 ok、只留 warn 日志，用户数据被静默丢弃）
    let skin_issues = crate::skin_vm::screen_skin_patch(&mut clean);
    if clean.is_empty() {
        return with_skin_issues(applied_failure(IpcErrorCode::Invalid), skin_issues);
    }

    // 取串行闸 → 读旧热键 → 写，守卫持到副作用跑完（见 `write_setting_patch`）
    let PatchWrite {
        serial: _serial,
        prev_hotkey,
        geometry_only,
        saved,
    } = write_setting_patch(&ctx, &mut clean, seq);
    match saved {
        Ok(true) => {}
        // 整个补丁都已被更晚到达的写覆盖：设置本身没问题，只是这次不用写（也不跑副作用）
        Ok(false) => return with_skin_issues(reply::ok_applied(&[]), skin_issues),
        Err(e) => {
            tracing::warn!("[settings] 保存失败：{e}");
            let mut failed = applied_failure(IpcErrorCode::Write);
            // toast 不只说「设置保存失败」，带上短因（权限 / 占用 / 磁盘满 / 本次会话拒写）
            failed.reason = Some(Box::new(write_failure_reason(&e)));
            return with_skin_issues(failed, skin_issues);
        }
    }
    if geometry_only {
        crate::bus::schedule_settings_flush(&app);
    }
    with_skin_issues(
        reply::ok_applied(&run_side_effects(
            &app,
            &ctx,
            &side_effects_for(&clean, &prev_hotkey),
        )),
        skin_issues,
    )
}

/// 通道 `set-ui-mode`：普通 / 专家模式的宿主原子写。
///
/// 渲染层只说「切到哪一档、从哪里切」，宿主在设置串行闸下读当前值、拼补丁（`hm_domain::onboarding::ui_mode_plan`）、
/// 按到达序写、跑副作用（`write_ui_mode`）。与 `set-setting` 同一把串行闸、同一个到达序（invoke 包装层领号，指纹参数 `payload`），
/// 两者交错时同键以后到达的为准。回包 `{ ok: true, snapshotSkipped, applyErrors? }`；入参不对 `invalid`、
/// 没写成 `write`、越权 `forbidden`。
#[tauri::command]
pub async fn set_ui_mode(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcReply<SetUiModeReply>, ()> {
    crate::ipc::blocking(app, move |app| {
        set_ui_mode_blocking(app.clone(), window, app.state::<AppContext>(), payload)
    })
    .await
}

fn set_ui_mode_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> IpcReply<SetUiModeReply> {
    // 先认领到达序（被 ACL 拒掉的 / 入参非法的也认领，免得号一直挂在待认领表里）
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        SET_UI_MODE_COMMAND,
        window.label(),
        payload.as_ref(),
    ));
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "set-ui-mode") {
        return IpcReply::Failed(denied);
    }
    let Some(req) = parse_set_ui_mode(payload.as_ref()) else {
        return IpcReply::failed(IpcErrorCode::Invalid);
    };
    // 取串行闸 → 读当前值拼补丁 → 按到达序写，守卫持到副作用跑完（见 `write_ui_mode`）
    let UiModeWrite {
        serial: _serial,
        prev_hotkey,
        patch,
        snapshot_skipped,
        saved,
    } = write_ui_mode(&ctx, &req, seq);
    match saved {
        Ok(true) => {}
        // 整个补丁都已被更晚到达的写覆盖：不跑副作用
        Ok(false) => {
            return IpcReply::Data(SetUiModeReply {
                ok: true,
                snapshot_skipped,
                apply_errors: None,
            })
        }
        Err(e) => {
            tracing::warn!("[settings] set-ui-mode 保存失败：{e}");
            return IpcReply::failed(IpcErrorCode::Write);
        }
    }
    let errors = run_side_effects(&app, &ctx, &side_effects_for(&patch, &prev_hotkey));
    IpcReply::Data(SetUiModeReply {
        ok: true,
        snapshot_skipped,
        apply_errors: (!errors.is_empty()).then_some(errors),
    })
}

/// `set-ui-mode` 的入参（通道入参 `payload`）；形状不对回 `None`（命令体回 `invalid`）。
fn parse_set_ui_mode(payload: Option<&Value>) -> Option<hm_contract::ipc::SetUiModeRequest> {
    crate::ipc::validate::parse_payload("set-ui-mode", payload)
}

/// [`write_ui_mode`] 的结论（同 [`PatchWrite`] 口径）。
#[derive(Debug)]
pub(crate) struct UiModeWrite<'a> {
    /// 设置类命令的串行闸守卫：调用方**持到副作用跑完**
    pub serial: crate::lock_order::Ranked<std::sync::MutexGuard<'a, ()>>,
    /// 写之前的 `hotkeyToggleOverlay`（副作用据此判「热键变了没有」）
    pub prev_hotkey: String,
    /// 净化后、按到达序剔除过期键之后真正写下的补丁（副作用按它算）
    pub patch: Map<String, Value>,
    /// 「恢复上次设置」快照放不下（拼的时候超限，或被净化按字节上限丢掉），这次没存
    pub snapshot_skipped: bool,
    /// 写入结论（`Ok(false)` = 整个补丁都已被更晚到达的写覆盖）
    pub saved: Result<bool, SettingsError>,
}

/// `set-ui-mode` 的「取串行闸 → 读当前值拼补丁 → 净化 → 按到达序写」段。
///
/// 读与写之间不放闸：同一时刻别的设置命令（`set-setting` 改计数器表、皮肤预设…）要么整段排在前面（读到它写下的值），
/// 要么整段排在后面（按到达序决定同键谁赢），不会出现「读到旧计数器表、覆盖掉刚写下的新值」。
/// 抽出来是为了让单测直接驱动它（命令体绑死 `AppHandle<Wry>`）。
pub(crate) fn write_ui_mode<'a>(
    ctx: &'a AppContext,
    req: &hm_contract::ipc::SetUiModeRequest,
    seq: u64,
) -> UiModeWrite<'a> {
    let serial = ctx.settings_serial();
    let (plan, prev_hotkey) = ctx.read_settings(|c| {
        (
            hm_domain::onboarding::ui_mode_plan(c.settings.raw(), req),
            c.settings.text("hotkeyToggleOverlay").to_string(),
        )
    });
    let wants_snapshot = plan.patch.contains_key("prevSettingsSnapshot");
    let mut patch = settings::sanitize_settings_patch(&Value::Object(plan.patch));
    let snapshot_skipped =
        plan.snapshot_skipped || (wants_snapshot && !patch.contains_key("prevSettingsSnapshot"));
    let saved = ctx.write_settings_ordered(&mut patch, seq, false);
    UiModeWrite {
        serial,
        prev_hotkey,
        patch,
        snapshot_skipped,
        saved,
    }
}

/// 通道 `restore-prev-settings`：皮肤画廊「恢复上一个」（`skin`）/ 系统组「恢复上次设置」（`mode`）的
/// 宿主原子写。
///
/// 此前渲染层读帧里的 `prevSettingsSnapshot`、自己拼「这一类快照键写回 + 槽位只清这一类」的补丁再 `set-setting`；
/// 现在渲染层只说恢复哪一类，宿主在设置串行闸下读落盘槽位、按
/// `hm_contract::prev_settings::restore_patch` 拼补丁、净化、按到达序写、跑副作用（`write_restore_prev`）。与 `set-setting`
/// 同一把串行闸、同一个到达序（invoke 包装层领号，指纹参数 `payload`）：恢复与同键的 `set-setting` / `set-ui-mode`
/// 交错时以后到达的为准，不会读到旧槽位又把刚写下的新快照冲掉。回包 `{ ok: true, restored, applyErrors? }`
/// （`restored: false` = 这一类没有可恢复的键，或整份补丁已被更晚到达的写覆盖——渲染层不提示）；入参不对 `invalid`、
/// 没写成 `write`（槽位保持原样，可以再点一次）、越权 `forbidden`。
#[tauri::command]
pub async fn restore_prev_settings(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcReply<RestorePrevSettingsReply>, ()> {
    crate::ipc::blocking(app, move |app| {
        restore_prev_settings_blocking(app.clone(), window, app.state::<AppContext>(), payload)
    })
    .await
}

fn restore_prev_settings_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> IpcReply<RestorePrevSettingsReply> {
    // 先认领到达序（被 ACL 拒掉的 / 入参非法的也认领，免得号一直挂在待认领表里）
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        RESTORE_PREV_SETTINGS_COMMAND,
        window.label(),
        payload.as_ref(),
    ));
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "restore-prev-settings") {
        return IpcReply::Failed(denied);
    }
    let Some(req) = parse_restore_prev_settings(payload.as_ref()) else {
        return IpcReply::failed(IpcErrorCode::Invalid);
    };
    // 取串行闸 → 读落盘槽位拼补丁 → 按到达序写，守卫持到副作用跑完（见 `write_restore_prev`）
    let RestorePrevWrite {
        serial: _serial,
        prev_hotkey,
        patch,
        skin_issues,
        saved,
    } = write_restore_prev(&ctx, req.kind, seq);
    let not_restored = IpcReply::Data(RestorePrevSettingsReply {
        ok: true,
        restored: false,
        apply_errors: None,
        skin_issues: skin_issues.clone(),
    });
    match saved {
        Some(Ok(true)) => {}
        // 这一类没有可恢复的键，或整份补丁已被更晚到达的写覆盖：不跑副作用
        None | Some(Ok(false)) => return not_restored,
        Some(Err(e)) => {
            tracing::warn!("[settings] restore-prev-settings 保存失败：{e}");
            return IpcReply::failed(IpcErrorCode::Write);
        }
    }
    let errors = run_side_effects(&app, &ctx, &side_effects_for(&patch, &prev_hotkey));
    IpcReply::Data(RestorePrevSettingsReply {
        ok: true,
        restored: true,
        apply_errors: (!errors.is_empty()).then_some(errors),
        skin_issues,
    })
}

/// `restore-prev-settings` 的入参（通道入参 `payload`）；形状不对回 `None`（命令体回 `invalid`）。
fn parse_restore_prev_settings(payload: Option<&Value>) -> Option<RestorePrevSettingsRequest> {
    crate::ipc::validate::parse_payload("restore-prev-settings", payload)
}

/// [`write_restore_prev`] 的结论（同 [`UiModeWrite`] 口径）。
#[derive(Debug)]
pub(crate) struct RestorePrevWrite<'a> {
    /// 设置类命令的串行闸守卫：调用方**持到副作用跑完**
    pub serial: crate::lock_order::Ranked<std::sync::MutexGuard<'a, ()>>,
    /// 写之前的 `hotkeyToggleOverlay`（副作用据此判「热键变了没有」）
    pub prev_hotkey: String,
    /// 净化后、按到达序剔除过期键之后真正写下的补丁（副作用按它算）；没有可恢复的键时为空
    pub patch: Map<String, Value>,
    /// 快照里的 `skinAdvancedJson` 没过宿主皮肤闸、被摘掉时的原因（与 `set-setting` 同一道闸）；`None` = 没摘
    pub skin_issues: Option<Vec<SkinIssueVM>>,
    /// 写入结论：`None` = 这一类没有可恢复的键、没写；`Some(Ok(false))` = 整个补丁都已被更晚到达的写覆盖
    pub saved: Option<Result<bool, SettingsError>>,
}

/// `restore-prev-settings` 的「取串行闸 → 读落盘槽位拼补丁 → 净化 → 按到达序写」段。
///
/// 「现行设置键」= 设置 schema 登记的键；快照里已不合法的旧值由净化丢掉。
/// 抽出来是为了让单测直接驱动它（命令体绑死 `AppHandle<Wry>`）。
pub(crate) fn write_restore_prev(
    ctx: &AppContext,
    kind: SettingsSnapshotKind,
    seq: u64,
) -> RestorePrevWrite<'_> {
    let serial = ctx.settings_serial();
    let (plan, prev_hotkey) = ctx.read_settings(|c| {
        let slot = c
            .settings
            .get(PREV_SETTINGS_SNAPSHOT_KEY)
            .and_then(Value::as_str)
            .unwrap_or("");
        (
            restore_patch(slot, kind, |key| {
                settings_rules::setting_kind(key).is_some()
            }),
            c.settings.text("hotkeyToggleOverlay").to_string(),
        )
    });
    let Some(plan) = plan else {
        return RestorePrevWrite {
            serial,
            prev_hotkey,
            patch: Map::new(),
            skin_issues: None,
            saved: None,
        };
    };
    let mut patch = settings::sanitize_settings_patch(&Value::Object(plan));
    // 快照里的高级层皮肤 JSON 过与 `set-setting` 同一道宿主皮肤闸（旧版本留下的值可能过不了），不过就摘掉、
    // 其余键照写，原因随回包 `skinIssues`
    let skin_issues = crate::skin_vm::screen_skin_patch(&mut patch);
    let saved = Some(ctx.write_settings_ordered(&mut patch, seq, false));
    RestorePrevWrite {
        serial,
        prev_hotkey,
        patch,
        skin_issues,
        saved,
    }
}

/// 通道 `bg-pin`：战棋随从 / 种族置顶与「记住置顶」开关的宿主写入。
///
/// 此前本局置顶存在渲染层的模块内存里（全屏层与独立战棋窗各一份），「记住」时渲染层自己拼 `bgPinned*` 补丁再
/// `set-setting`；现在渲染层只说翻转哪一项 / 开还是关，宿主在设置串行闸下读当前设置与战棋会话里的
/// 本局置顶，按 `hm_core::bg::panel::bg_pin_plan` 决定改本局置顶还是写设置（`write_bg_pin`）：写设置时按到达序写、跑副作用，
/// 只改本局置顶时直接推一帧。与 `set-setting` 同一把串行闸、同一个到达序（invoke 包装层领号，指纹参数 `payload`），
/// 两者交错时同键以后到达的为准。回包 `{ ok: true, pins, applyErrors? }`；入参不对 `invalid`、
/// 设置没写成 `write`、越权 `forbidden`（置顶入口只在悬浮层与独立面板）。
#[tauri::command]
pub async fn bg_pin(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcReply<BgPinReply>, ()> {
    crate::ipc::blocking(app, move |app| {
        bg_pin_blocking(app.clone(), window, app.state::<AppContext>(), payload)
    })
    .await
}

fn bg_pin_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> IpcReply<BgPinReply> {
    // 先认领到达序（被 ACL 拒掉的 / 入参非法的也认领，免得号一直挂在待认领表里）
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        BG_PIN_COMMAND,
        window.label(),
        payload.as_ref(),
    ));
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "bg-pin") {
        return IpcReply::Failed(denied);
    }
    let Some(req) = parse_bg_pin(payload.as_ref()) else {
        return IpcReply::failed(IpcErrorCode::Invalid);
    };
    // 取串行闸 → 读当前设置与本局置顶决策 → 换本局置顶 / 按到达序写，守卫持到副作用跑完（见 `write_bg_pin`）
    let Some(BgPinWrite {
        serial: _serial,
        prev_hotkey,
        patch,
        pins,
        saved,
    }) = write_bg_pin(&ctx, &req, seq)
    else {
        return IpcReply::failed(IpcErrorCode::Invalid);
    };
    let errors = match saved {
        // 写了设置：副作用里带推帧（本局置顶若也换了，此刻已在引擎里）
        Some(Ok(true)) => run_side_effects(&app, &ctx, &side_effects_for(&patch, &prev_hotkey)),
        Some(Err(e)) => {
            tracing::warn!("[settings] bg-pin 保存失败：{e}");
            return IpcReply::failed(IpcErrorCode::Write);
        }
        // 只换了本局置顶 / 什么都没变 / 整份补丁已被更晚到达的写覆盖：推一帧
        None | Some(Ok(false)) => {
            crate::bus::broadcast(&app);
            Vec::new()
        }
    };
    IpcReply::Data(BgPinReply {
        ok: true,
        pins,
        apply_errors: (!errors.is_empty()).then_some(errors),
    })
}

/// `bg-pin` 的入参（通道入参 `payload`）；形状不对回 `None`（命令体回 `invalid`）。
fn parse_bg_pin(payload: Option<&Value>) -> Option<BgPinRequest> {
    crate::ipc::validate::parse_payload("bg-pin", payload)
}

/// [`write_bg_pin`] 的结论（同 [`UiModeWrite`] 口径）。
#[derive(Debug)]
pub(crate) struct BgPinWrite<'a> {
    /// 设置类命令的串行闸守卫：调用方**持到副作用跑完**
    pub serial: crate::lock_order::Ranked<std::sync::MutexGuard<'a, ()>>,
    /// 写之前的 `hotkeyToggleOverlay`（副作用据此判「热键变了没有」）
    pub prev_hotkey: String,
    /// 净化后、按到达序剔除过期键之后真正写下的补丁（副作用按它算）；只换本局置顶时为空
    pub patch: Map<String, Value>,
    /// 回包的置顶：**提交时的快照**——写完后仍在设置串行闸内重读设置与本局置顶（与帧 `bgPanel.pins` 同口径）。补丁被更晚
    /// 到达的写部分 / 全部剔除时，它是实际生效值，不是决策值
    pub pins: BgPinsVM,
    /// 写入结论：`None` = 没有要写的设置（只换本局置顶或什么都没变）；`Some(Ok(false))` = 整份补丁已被更晚到达的写覆盖
    pub saved: Option<Result<bool, SettingsError>>,
}

/// `bg-pin` 的「取串行闸 → 读当前设置与本局置顶 → 决策 → 换本局置顶 / 净化后按到达序写」段；入参缺字段回
/// `None`。
///
/// 设置串行闸下先短持设置内容锁读设置，再短持 FrameHub 发布槽读锁取本局置顶；
/// 换置顶通过单写者引擎命令完成，随后按到达序写设置，内容锁与发布槽锁彼此不嵌套。
/// 本局置顶挂在战棋会话上：引擎未装配 / 不在战棋局时按空表读、不落。
/// 抽出来是为了让单测直接驱动它（命令体绑死 `AppHandle<Wry>`）。
pub(crate) fn write_bg_pin<'a>(
    ctx: &'a AppContext,
    req: &BgPinRequest,
    seq: u64,
) -> Option<BgPinWrite<'a>> {
    let serial = ctx.settings_serial();
    let (current, prev_hotkey) = ctx.read_settings(|c| {
        (
            BgPanelSettings::from_settings_map(c.settings.raw()),
            c.settings.text("hotkeyToggleOverlay").to_string(),
        )
    });
    let session = session_bg_pins(ctx);
    let BgPinPlan {
        session: next_session,
        patch,
        pins: _planned,
    } = bg_pin_plan(req, &current, &session)?;
    if let Some(next) = next_session {
        ctx.engine().set_session_pins(next);
    }
    let mut patch = settings::sanitize_settings_patch(&Value::Object(patch));
    let saved = (!patch.is_empty()).then(|| ctx.write_settings_ordered(&mut patch, seq, false));
    // 回包取提交时的快照。`write_settings_ordered` 会剔除已被更晚到达的写覆盖的键（`drop_stale`），
    // 此时决策值（`_planned`）比实际生效值说得多；串行闸仍在手里（同键的设置写都排这把闸），此刻重读到的就是本次提交后的
    // 状态，与随后那一帧的 `bgPanel.pins` 一致。不在战棋局时本局置顶不落，重读也按空表（决策值会说「已置顶」）。
    let pins = bg_pins_vm(
        &ctx.read_settings(|c| BgPanelSettings::from_settings_map(c.settings.raw())),
        &session_bg_pins(ctx),
    );
    Some(BgPinWrite {
        serial,
        prev_hotkey,
        patch,
        pins,
        saved,
    })
}

/// 战棋会话里的本局置顶：引擎未装配 / 不在战棋局时按空表。
fn session_bg_pins(ctx: &AppContext) -> BgPins {
    let snapshot = ctx.engine().snapshot();
    if snapshot.snapshot.bg.is_some() {
        snapshot.bg_session_pins.clone()
    } else {
        BgPins::default()
    }
}

/// 设置写入失败（入参非法 `invalid` / 没写成 `write`）：与 `{ ok: false, error }` 同形（`applyErrors` 缺省）。
fn applied_failure(code: IpcErrorCode) -> IpcApplied {
    applied_from(IpcResult::failure(code))
}

/// `{ ok, error }` 信封 → 设置写入的回包（越权 `forbidden` 等）：字段一一对应、`applyErrors` 缺省，
/// 线上字节与信封相同。
fn applied_from(result: IpcResult) -> IpcApplied {
    IpcApplied {
        ok: result.ok,
        error: result.error,
        apply_errors: None,
        skin_issues: None,
        reason: None,
    }
}

/// 设置没写成的短因（[`IpcApplied::reason`]）：启动时读失败、本次会话一律拒写 → `err.kind.readOnly`；
/// 落盘失败按源头判定的类别写短因（toast 口径，判不出的落 `err.kind.otherToast`）。
pub(crate) fn write_failure_reason(e: &SettingsError) -> hm_contract::presentation::UiText {
    match e {
        SettingsError::LoadFailed => hm_contract::presentation::UiText::key("err.kind.readOnly"),
        SettingsError::Write(err) => hm_domain::status_page::err_toast_text(err),
    }
}

/// `set-setting` 的回包附上宿主皮肤闸摘掉 `skinAdvancedJson` 的原因（[`crate::skin_vm::screen_skin_patch`]）；
/// `None`（没摘）时原样返回，线上字节不变。
fn with_skin_issues(mut reply: IpcApplied, issues: Option<Vec<SkinIssueVM>>) -> IpcApplied {
    reply.skin_issues = issues;
    reply
}

/// [`write_setting_patch`] 的结论。
#[derive(Debug)]
pub(crate) struct PatchWrite<'a> {
    /// 设置类命令的串行闸守卫（纯几何补丁为 `None`）：调用方**持到副作用跑完**
    pub serial: Option<crate::lock_order::Ranked<std::sync::MutexGuard<'a, ()>>>,
    /// 写之前的 `hotkeyToggleOverlay`（副作用据此判「热键变了没有」）
    pub prev_hotkey: String,
    /// 纯几何补丁（面板拖动 / 缩放）：走合并写，调用方随后排一次落盘
    pub geometry_only: bool,
    /// 写入结论（`Ok(false)` = 整个补丁都已被更晚到达的写覆盖）
    pub saved: Result<bool, SettingsError>,
}

/// `set-setting` 的「取串行闸 → 读旧热键 → 写」段。
///
/// 非几何补丁取 [`AppContext::settings_serial`] 并把守卫交回调用方：读旧值 → 写盘 → 按旧值算副作用 →
/// 跑副作用整段串行。否则两条同键的读改写会交错——两边都以为旧热键是 A，各注销一次 A、各注册
/// 一个新值，泄漏一个全局热键。纯几何补丁（面板拖动 / 缩放）不排这把锁：它只改内存、合并写，
/// 副作用只有广播；排在「开独立面板同步建 4 个 WebView2」之类的慢副作用后面会超过渲染层 1.5 s 的
/// 回显超时，面板先闪回旧位置再跳到新位置。几何补丁不在拖动路径上同步写盘；同键上已过期的写
/// 被剔除。
///
/// 从命令体里抽出来，接线测试直接并发驱动它（此前回退串行闸也没有测试会红）。
pub(crate) fn write_setting_patch<'a>(
    ctx: &'a AppContext,
    clean: &mut Map<String, Value>,
    seq: u64,
) -> PatchWrite<'a> {
    let geometry_only = settings_rules::settings_patch_is_geometry_only(clean);
    let serial = (!geometry_only).then(|| ctx.settings_serial());
    let prev_hotkey = ctx.read_settings(|c| c.settings.text("hotkeyToggleOverlay").to_string());
    let saved = ctx.write_settings_ordered(clean, seq, geometry_only);
    PatchWrite {
        serial,
        prev_hotkey,
        geometry_only,
        saved,
    }
}

/// 宿主自发设置写的副作用：[`crate::context::write_host_settings`] 的执行器，`lib::run` 启动时经
/// [`crate::context::register_host_settings_effects`] 注册。context 负责写段（串行闸 → 读旧热键 → 落盘），
/// Twitch 授权落令牌无需依赖命令面；这里只按写前的旧热键算清单、逐步隔离执行，返回失败的步骤名。
/// 调用时串行闸仍在写段手里（持到副作用跑完）。
pub(crate) fn host_settings_effects(
    app: &AppHandle,
    ctx: &AppContext,
    patch: &Map<String, Value>,
    prev_hotkey: &str,
) -> Vec<String> {
    run_side_effects(app, ctx, &side_effects_for(patch, prev_hotkey))
}

/// `set-setting` 的命令名（Tauri 把渲染层的 `set-setting` 换成下划线形式分发）。
pub const SET_SETTING_COMMAND: &str = "set_setting";
/// `set-lang` 的命令名。
pub const SET_LANG_COMMAND: &str = "set_lang";
/// `skin-remove-image` 的命令名。
pub const SKIN_REMOVE_IMAGE_COMMAND: &str = "skin_remove_image";
/// `skin-preset-select` 的命令名。
pub const SKIN_PRESET_SELECT_COMMAND: &str = "skin_preset_select";
/// `skin-preset-delete` 的命令名。
pub const SKIN_PRESET_DELETE_COMMAND: &str = "skin_preset_delete";
/// `set-ui-mode` 的命令名。
pub const SET_UI_MODE_COMMAND: &str = "set_ui_mode";
/// `restore-prev-settings` 的命令名。
pub const RESTORE_PREV_SETTINGS_COMMAND: &str = "restore_prev_settings";
/// `bg-pin` 的命令名。
pub const BG_PIN_COMMAND: &str = "bg_pin";

/// 在 invoke 包装层领到达序的设置类命令→ 指纹取的那一个参数名
/// （内层 `None` = 无参数，指纹只含命令与窗口）；别的命令 `None`。
///
/// 除 `set-setting` / `set-lang` 外，用户一点就改设置、会与同键 `set-setting` 竞速的 `skin-*`
/// 也在这里领号（先点内置配色、马上又点自定义预设，两条命令体的执行顺序不保证）。
/// 不在这里领号的设置写入走 [`AppContext::write_settings`]，按「此刻到达」领号并记账：
/// 带文件对话框的（`pick-hs-install-dir`、`skin-pick-image`，用户的决定发生在对话框关闭时）、
/// 可交换的计数（`overlay-hint-shown`：按到达序剔除会丢掉并发的自增）与非 IPC 写入（面板几何）。
fn settings_invoke_arg(command: &str) -> Option<Option<&'static str>> {
    match command {
        SET_SETTING_COMMAND => Some(Some("patch")),
        SET_LANG_COMMAND => Some(Some("lang")),
        SKIN_PRESET_SELECT_COMMAND | SKIN_PRESET_DELETE_COMMAND => Some(Some("id")),
        SKIN_REMOVE_IMAGE_COMMAND => Some(None),
        // 与同键 `set-setting`（模块开关 / 计数器表）竞速，按 invoke 到达序领号
        SET_UI_MODE_COMMAND => Some(Some("payload")),
        // 恢复快照与同键 `set-setting` / `set-ui-mode`（快照槽位、皮肤 / 模式键）竞速
        RESTORE_PREV_SETTINGS_COMMAND => Some(Some("payload")),
        // 「记住置顶」时写 `bgPinned*` / `bgPinsRemember`，与同键的 `set-setting` 竞速
        BG_PIN_COMMAND => Some(Some("payload")),
        _ => None,
    }
}

/// 设置类调用的指纹：命令 + 窗口 + 参数的 JSON。缺参数与 `null` 同形。
///
/// invoke 包装层从原始载荷里取参数、命令体从反序列化后的参数取，两边序列化同一个 `Value`，
/// 结果逐字相同。指纹相同的调用内容完全一样，互换号码不影响结果。
#[must_use]
pub fn settings_invoke_fingerprint(command: &str, label: &str, arg: Option<&Value>) -> String {
    let body = arg.map_or_else(|| "null".to_string(), Value::to_string);
    format!("{command}\u{1f}{label}\u{1f}{body}")
}

/// invoke 包装层的领号：`lib.rs` 的 `invoke_handler` 在**主线程上按到达顺序**逐条调用，
/// 设置类命令在这里领到达序，命令体（阻塞线程池里、顺序不定）凭指纹认领。别的命令直接返回。
pub fn note_settings_invoke<R: tauri::Runtime>(message: &tauri::ipc::InvokeMessage<R>) {
    let Some(arg) = settings_invoke_arg(message.command()) else {
        return;
    };
    let tauri::ipc::InvokeBody::Json(payload) = message.payload() else {
        return;
    };
    let webview = message.webview_ref();
    let Some(ctx) = webview.try_state::<AppContext>() else {
        return;
    };
    let fingerprint = settings_invoke_fingerprint(
        message.command(),
        webview.label(),
        arg.and_then(|a| payload.get(a)).filter(|v| !v.is_null()),
    );
    ctx.settings_order().issue(fingerprint);
}

/// `set-setting` 之后要跑的副作用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SideEffect {
    /// 重载字典 → 重建托盘文案 → 广播（→ 后台切卡库语言）
    ApplyLanguage(&'static str),
    /// 锁定穿透：先把 ignoring 置成与目标相反，再强制下发一次
    ClickThroughLocked(bool),
    RegisterHotkeys,
    SyncTrayMenu,
    SyncTray,
    ApplyAutoLaunch,
    SyncClipboardWatch,
    ScheduleUpdateCheck,
    SyncExtraWindows,
    /// 三个集成：OBS / Twitch / HTTP 覆盖页
    SyncObs,
    SyncTwitch,
    SyncHttpOverlay,
    /// 数据层：代理 / 云统计 / 演示模式 / 内存读取
    ApplyProxy,
    SyncCloudStats,
    SyncMetaDemoMode,
    SyncMemoryReader,
    /// 手填安装目录（`hsPath`）：当场重算安装目录与拒绝原因，变了就推帧
    RefreshHsInstallDir,
    /// 打开主播模式必须立刻推脱敏快照，不能走 80 ms 合并
    StreamerFlush,
    /// 预览是用户就地操作，立即推帧和刷新悬浮层显隐。
    OverlayPreviewFlush,
    Broadcast,
}

impl SideEffect {
    /// 三个集成同步步骤对应的集成（同步失败按集成归属）；别的步骤 `None`。
    #[must_use]
    pub fn integration(&self) -> Option<crate::integrations::IntegrationKind> {
        use crate::integrations::IntegrationKind;
        match self {
            SideEffect::SyncObs => Some(IntegrationKind::Obs),
            SideEffect::SyncTwitch => Some(IntegrationKind::Twitch),
            SideEffect::SyncHttpOverlay => Some(IntegrationKind::HttpOverlay),
            _ => None,
        }
    }

    /// 诊断名（失败时进 `applyErrors`）。
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            SideEffect::ApplyLanguage(_) => "applyLanguage",
            SideEffect::ClickThroughLocked(_) => "clickThroughLocked",
            SideEffect::RegisterHotkeys => "registerOverlayHotkey",
            SideEffect::SyncTrayMenu => "syncTrayMenu",
            SideEffect::SyncTray => "syncTray",
            SideEffect::ApplyAutoLaunch => "applyAutoLaunch",
            SideEffect::SyncClipboardWatch => "syncClipboardWatch",
            SideEffect::ScheduleUpdateCheck => "scheduleUpdateCheck",
            SideEffect::SyncExtraWindows => "syncExtraWindows",
            SideEffect::SyncObs => "syncObsClient",
            SideEffect::SyncTwitch => "syncTwitchBot",
            SideEffect::SyncHttpOverlay => "syncHttpOverlay",
            SideEffect::ApplyProxy => "applyProxySettings",
            SideEffect::SyncCloudStats => "syncCloudStats",
            SideEffect::SyncMetaDemoMode => "syncMetaDemoMode",
            SideEffect::SyncMemoryReader => "syncMemoryReader",
            SideEffect::RefreshHsInstallDir => "refreshHsInstallDir",
            SideEffect::StreamerFlush => "streamerFlush",
            SideEffect::OverlayPreviewFlush => "overlayPreviewFlush",
            SideEffect::Broadcast => "broadcast",
        }
    }
}

/// 补丁 → 副作用清单（纯函数，便于单测）。
#[must_use]
pub fn side_effects_for(patch: &Map<String, Value>, prev_hotkey: &str) -> Vec<SideEffect> {
    let has = |k: &str| patch.contains_key(k);
    let has_any = |keys: &[&str]| settings_rules::settings_patch_has_any(patch, keys);
    let mut steps = Vec::new();
    if has("lang") {
        steps.push(SideEffect::ApplyLanguage(settings_rules::normalize_lang(
            patch.get("lang"),
        )));
    }
    if has("clickThroughLocked") {
        steps.push(SideEffect::ClickThroughLocked(
            patch
                .get("clickThroughLocked")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        ));
    }
    let hotkey_changed = patch
        .get("hotkeyToggleOverlay")
        .and_then(Value::as_str)
        .is_some_and(|v| v != prev_hotkey);
    if hotkey_changed || has_any(&settings_rules::SETTINGS_HOTKEY_KEYS) {
        steps.push(SideEffect::RegisterHotkeys);
    }
    if has_any(&settings_rules::SETTINGS_TRAY_MENU_KEYS) {
        steps.push(SideEffect::SyncTrayMenu);
    }
    if has("minimizeToTray") || has("trayResident") {
        steps.push(SideEffect::SyncTray);
    }
    if has("autoLaunch") {
        steps.push(SideEffect::ApplyAutoLaunch);
    }
    if has("clipboardWatch") {
        steps.push(SideEffect::SyncClipboardWatch);
    }
    if patch.get("checkUpdates") == Some(&Value::Bool(true)) {
        steps.push(SideEffect::ScheduleUpdateCheck);
    }
    if has("extraWindows") {
        steps.push(SideEffect::SyncExtraWindows);
    }
    if has_any(&settings_rules::SETTINGS_OBS_SYNC_KEYS) {
        steps.push(SideEffect::SyncObs);
    }
    if has_any(&settings_rules::SETTINGS_TWITCH_SYNC_KEYS) {
        steps.push(SideEffect::SyncTwitch);
    }
    if has_any(&settings_rules::SETTINGS_HTTP_OVERLAY_SYNC_KEYS) {
        steps.push(SideEffect::SyncHttpOverlay);
    }
    if has_any(&settings_rules::SETTINGS_PROXY_SYNC_KEYS) {
        steps.push(SideEffect::ApplyProxy);
    }
    if has_any(&settings_rules::SETTINGS_CLOUD_SYNC_KEYS) {
        steps.push(SideEffect::SyncCloudStats);
    }
    if has("metaDemoMode") {
        steps.push(SideEffect::SyncMetaDemoMode);
    }
    if has("memoryReaderEnabled") {
        steps.push(SideEffect::SyncMemoryReader);
    }
    // 必须排在推帧之前——否则这一帧里还是旧目录 / 旧拒绝原因，而重算要等下一拍
    // 进程探测（炉石没开时那一拍之后也没有别的循环推帧）
    if has("hsPath") {
        steps.push(SideEffect::RefreshHsInstallDir);
    }
    if patch.get("streamerMode") == Some(&Value::Bool(true)) {
        steps.push(SideEffect::StreamerFlush);
    } else if has("overlayPreview") {
        steps.push(SideEffect::OverlayPreviewFlush);
    } else {
        steps.push(SideEffect::Broadcast);
    }
    steps
}

/// 副作用的隔离执行器。
///
/// 设置此刻**已经落盘**，此后任何副作用失败都不等于「保存失败」：逐个执行、逐个兜底，
/// 单步失败只记名字并继续后续步骤，返回失败的步骤名。
fn run_side_effects(app: &AppHandle, ctx: &AppContext, steps: &[SideEffect]) -> Vec<String> {
    // `Tracker::settings` 由宿主推。
    // 设置此刻已落盘，先同步再跑副作用，免得副作用里读到旧值。`Ctx` 与引擎依次取、不嵌套
    let (revision, typed) = ctx.read_settings(|c| (c.settings.revision(), c.settings.typed()));
    ctx.stores()
        .set_replay_capture_enabled(typed.save_replay_snippets);
    ctx.engine().apply_settings(revision, typed);
    let mut failed = Vec::new();
    // 三个集成共用**一次**同步（它本来就拉起全部三个），每一步只认自己那个集成的
    // 结果；预期态（远程被拒 / Twitch 配置不完整 / 端口被占）经 `hs` 字段呈现，不算失败
    let mut integrations: Option<Result<crate::integrations::IntegrationsSyncReport, String>> =
        None;
    for step in steps {
        let result = match step.integration() {
            Some(kind) => integration_step_result(
                integrations.get_or_insert_with(|| crate::integrations::host::sync_report(app)),
                kind,
            ),
            None => run_one(app, ctx, step),
        };
        if let Err(e) = result {
            tracing::warn!("[settings] 副作用失败：{} — {e}", step.name());
            failed.push(step.name().to_string());
        }
    }
    failed
}

/// 集成同步步骤的结论：只看本集成那一项；预期态不算失败；集成没装配时每一步都失败。
pub(crate) fn integration_step_result(
    report: &Result<crate::integrations::IntegrationsSyncReport, String>,
    kind: crate::integrations::IntegrationKind,
) -> Result<(), String> {
    match report {
        Ok(report) => report.failure(kind).map_or(Ok(()), |e| Err(e.to_string())),
        Err(e) => Err(e.clone()),
    }
}

fn run_one(app: &AppHandle, ctx: &AppContext, step: &SideEffect) -> Result<(), String> {
    match step {
        SideEffect::ApplyLanguage(lang) => {
            let dir = ctx.paths().locales.clone();
            // 字典在 `Ctx` 锁外读好再整份换入（旧实现持 `Ctx` 读文件）
            let loaded = crate::context::I18n::read(&dir, lang);
            ctx.replace_i18n(loaded);
            // 托盘文案要重建（菜单是不可变模板）
            crate::tray::sync_tray_menu(app);
            // 独立面板窗的标题只在建窗时取一次：任务栏 / Alt+Tab 跟着换语言
            crate::windows::retitle_extra_panels(app);
            crate::bus::broadcast(app);
            // 卡名随语言变：卡库按新语言重载
            crate::store_tasks::reload_cards_for_language(app, lang);
            Ok(())
        }
        SideEffect::ClickThroughLocked(locked) => {
            ctx.with(|c| {
                // 先写成与锁定态相反，随后的 apply 才会真正下发
                c.overlay_ignoring = !*locked;
            });
            crate::overlay::apply_overlay_ignore(app, true);
            Ok(())
        }
        SideEffect::RegisterHotkeys => {
            crate::hotkeys::register_overlay_hotkeys(app).map_err(|e| e.to_string())
        }
        SideEffect::SyncTrayMenu => {
            crate::tray::sync_tray_menu(app);
            Ok(())
        }
        SideEffect::SyncTray => crate::tray::sync_tray(app).map_err(|e| e.to_string()),
        // 设置页主动改了「开机自启」：打开时连同任务管理器的「已禁用」一起置回启用
        SideEffect::ApplyAutoLaunch => {
            crate::app::apply_auto_launch_user_toggle(app).map_err(|e| e.to_string())
        }
        SideEffect::SyncClipboardWatch => {
            crate::clipboard::sync_clipboard_watch(app);
            Ok(())
        }
        SideEffect::ScheduleUpdateCheck => {
            crate::update::schedule_update_check(app);
            Ok(())
        }
        SideEffect::SyncExtraWindows => {
            crate::windows::sync_extra_windows(app).map_err(|e| e.to_string())
        }
        // 三个集成：`run_side_effects` 按集成归属、只同步一次，不走到这里；
        // 保留分支让单步调用仍然成立
        SideEffect::SyncObs | SideEffect::SyncTwitch | SideEffect::SyncHttpOverlay => {
            crate::integrations::host::sync(app)
        }
        // 代理 / 云统计 / 演示模式（数据面）
        SideEffect::ApplyProxy => {
            let snapshot = ctx.read_settings(|c| crate::stores::SettingsSnapshot::of(&c.settings));
            ctx.stores()
                .apply_proxy(&snapshot)
                .map_err(|error| error.to_string())
        }
        SideEffect::SyncCloudStats => {
            crate::store_tasks::sync_cloud_stats(app);
            Ok(())
        }
        SideEffect::SyncMetaDemoMode => {
            let on = ctx.read_settings(|c| c.settings.flag("metaDemoMode"));
            if ctx.stores().set_meta_demo_mode(on) {
                crate::bus::broadcast(app);
            }
            Ok(())
        }
        SideEffect::SyncMemoryReader => {
            crate::memory::sync_memory_reader(app);
            Ok(())
        }
        SideEffect::RefreshHsInstallDir => {
            // 设置已落盘：缓存按 `hsPath` 失效，这里当场重算；随后的 Broadcast / StreamerFlush
            // 推的那一帧就带上新目录与拒绝原因
            if crate::app::refresh_hs_install_dir(app) {
                crate::bus::broadcast(app);
            }
            Ok(())
        }
        SideEffect::StreamerFlush | SideEffect::OverlayPreviewFlush => {
            // 隐私边界和用户主动预览都不走 80 ms 合并。先推帧，再刷新显隐。
            crate::bus::flush_now(app);
            crate::overlay::update_overlay_visibility(app);
            Ok(())
        }
        SideEffect::Broadcast => {
            crate::bus::broadcast(app);
            Ok(())
        }
    }
}

/// 主窗是否存在且可发消息（给 `bridge` 用）。
pub(crate) fn main_window(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    app.get_webview_window("main")
}

#[cfg(test)]
#[path = "core_tests.rs"]
mod tests;

/// `set-ui-mode`：按到达序领号与写入的接线守卫、宿主原子写的端到端（真 `AppContext`）。
#[cfg(test)]
#[path = "core_set_ui_mode_tests.rs"]
mod set_ui_mode_tests;

/// `restore-prev-settings`：按到达序领号与写入的接线守卫、宿主原子写的端到端（真 `AppContext`）。
/// 平移 rendererSettingsSnapshot（两个恢复入口各读各的）、r7UiBMainDom（恢复一类不清另一类）、
/// mainR7aDom（「恢复上次设置」退回切换前的整组值，模块开关与计数器表一并退回）。
#[cfg(test)]
#[path = "core_restore_prev_settings_tests.rs"]
mod restore_prev_settings_tests;

/// `bg-pin`：按到达序领号与写入的接线守卫、宿主读写的端到端（真 `AppContext` + 真引擎）。
/// 平移 bgPinsDom 三条 DOM 用例的读写口径：没开「记住」只改本局置顶、不写设置；打开「记住」把本局这份写进设置；
/// 开着时翻转改写设置（只写那一类）；关掉时设置清空、当前这份留在本局；不在战棋局时本局置顶不落。
#[cfg(test)]
#[path = "core_bg_pin_tests.rs"]
mod bg_pin_tests;

#[cfg(test)]
#[path = "core_write_reason_tests.rs"]
mod write_reason_tests;
