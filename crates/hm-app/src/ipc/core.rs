//! 状态快照 / 就绪信号 / 语言 / 设置补丁（TS `mainIpcHandlers.registerCoreIpc`）。
//!
//! WASM 批 0 ①（w0-typed-b）：四条命令的回包已类型化（契约 `hm_core::ipc`，线上字节不变）——
//! `get-state` → `IpcReply<AppStateSnapshot>`（原样携带快照那棵树，形状是 `AppState`）、
//! `renderer-ready` → `IpcReply<()>`（成功 `null`）、`set-lang` / `set-setting` → `IpcApplied`。

// 命令返回 `Result<_, ()>`：失败一律走回包里的 `{ ok: false, error }`，`Err` 只在阻塞体 panic 时出现。
#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use hm_core::bg::panel::{
    bg_pin_plan, bg_pins_vm, BgPanelSettings, BgPinPlan, BgPinReply, BgPinRequest, BgPins, BgPinsVM,
};
use hm_core::ipc::{AppStateSnapshot, IpcApplied, IpcReply, IpcResult, SetUiModeReply};
use hm_core::prev_settings::{
    restore_patch, RestorePrevSettingsReply, RestorePrevSettingsRequest, SettingsSnapshotKind,
    PREV_SETTINGS_SNAPSHOT_KEY,
};
use hm_core::skin::SkinIssueVM;
use serde_json::{Map, Value};
use tauri::{AppHandle, Manager, State, Window};

use crate::context::AppContext;
use crate::ipc::reply;
use crate::settings::{self, SettingsError};

/// 通道 `get-state`：完整快照（含 i18n 字典），渲染层首帧用。
///
/// 可选入参 `audience`（r14-getstate-audience）：照本模块惯例是 `Option<Value>`，形状不对不拒，按没声明处理。取值与归一同
/// `subscribe-state-stream`（[`crate::state::FrameAudience::of_subscription`]）：
///
/// - hm-ui 主窗包声明主窗投影时，回包只带 `MAIN_PROJECTION_KEYS` 里的顶层键与字典；
/// - TS 桥与悬浮层包不传，回包与改造前逐字节相同。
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
/// 受众按订阅的规则归一（[`crate::state::FrameAudience::of_subscription`]）。与广播走同一条串行路径，seq 在构建时才取
/// （AR-14）。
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
/// 与 TS 的差别（刻意）：Electron 版只有 `--smoke` 消费这条，常规运行靠 `did-finish-load`
/// 补发快照。Tauri 的 webview 没有等价事件，所以这里**常规运行下也补发**——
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
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "renderer-ready") {
        return IpcReply::Failed(denied);
    }
    // 独立卡组面板就绪（C2-02）：先记下，它自己的首帧就带上；再广播给全屏悬浮层让出提示音
    let deck_panel_changed = crate::app::note_extra_deck_window(&ctx, window.label(), true);
    crate::app::push_renderer_ready(&app, &ctx, window.label());
    if deck_panel_changed {
        crate::app::broadcast(&app);
    }
    // 主窗已订阅 clipboard-deck：补扫一次，订阅前发出即丢的卡组码此刻补发（IR-G-14）
    if window.label() == crate::windows::MAIN_LABEL {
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
    // A2-09：先认领到达序（被 ACL 拒掉的也认领，免得号一直挂在待认领表里）
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        SET_LANG_COMMAND,
        window.label(),
        lang.as_ref(),
    ));
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "set-lang") {
        return applied_from(denied);
    }
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    let safe = settings::normalize_lang(lang.as_ref());
    let mut patch = Map::new();
    patch.insert("lang".to_string(), Value::from(safe));
    match ctx.write_settings_ordered(&mut patch, seq, false) {
        Ok(true) => {}
        // 更晚到达的切语言已经生效：这次什么也不做（A2-09）
        Ok(false) => return reply::ok_applied(&[]),
        Err(e) => {
            // settings 读失败会话 / 密钥后端不可用时 set 会失败：不能让渲染层拿到未处理拒绝（M-07）
            tracing::warn!("[settings] set-lang 失败：{e}");
            return applied_failure("write");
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
/// 两段式（TS P2-33）：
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
    // A2-09：先认领到达序（被 ACL 拒掉的也认领，免得号一直挂在待认领表里）
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        SET_SETTING_COMMAND,
        window.label(),
        patch.as_ref(),
    ));
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "set-setting") {
        return applied_from(denied);
    }
    let raw = patch.unwrap_or(Value::Null);
    // P1-7 纵深：主进程不信任前端——非主窗角色只允许写 overlayPos* / overlaySize* 与
    // 三个就地工具条键，其余（含密钥 / 集成开关）丢弃
    let scoped = if window.label() == "main" {
        raw
    } else {
        settings::restrict_settings_patch_to_overlay_keys(&raw)
    };
    let mut clean = settings::sanitize_settings_patch(&scoped);
    // WASM 批 3（M-08）：高级层皮肤 JSON 过与渲染层同一份的皮肤校验（hm_core::skin），不过就摘掉。
    // P3-2：摘掉的原因随回包 `skinIssues` 回给渲染层（此前多键补丁照回 ok、只留 warn 日志，用户数据被静默丢弃）
    let skin_issues = crate::skin_vm::screen_skin_patch(&mut clean);
    if clean.is_empty() {
        return with_skin_issues(applied_failure("invalid"), skin_issues);
    }

    // AR-01：取串行闸 → 读旧热键 → 写，守卫持到副作用跑完（见 `write_setting_patch`）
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
            let failed = match e {
                SettingsError::LoadFailed | SettingsError::Write(_) => applied_failure("write"),
            };
            return with_skin_issues(failed, skin_issues);
        }
    }
    if geometry_only {
        crate::app::schedule_settings_flush(&app);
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

/// 通道 `set-ui-mode`（WASM 批 2，M-02）：普通 / 专家模式的宿主原子写。
///
/// 此前渲染层拼好整份补丁（`uiMode` + 12 个模块开关 + 57×2 计数器表 + 快照）再 `set-setting`；现在渲染层只说
/// 「切到哪一档、从哪里切」，宿主在设置串行闸下读当前值、按 TS `uiMode.ts` 的口径拼补丁、按到达序写、跑副作用
/// （`write_ui_mode`）。与 `set-setting` 同一把串行闸、同一个到达序（invoke 包装层领号，指纹参数 `payload`），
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
    // A2-09：先认领到达序（被 ACL 拒掉的 / 入参非法的也认领，免得号一直挂在待认领表里）
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        SET_UI_MODE_COMMAND,
        window.label(),
        payload.as_ref(),
    ));
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "set-ui-mode") {
        return IpcReply::Failed(denied);
    }
    let Some(req) = crate::onboarding::parse_set_ui_mode(payload.as_ref()) else {
        return IpcReply::failed("invalid");
    };
    // AR-01：取串行闸 → 读当前值拼补丁 → 按到达序写，守卫持到副作用跑完（见 `write_ui_mode`）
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
            return IpcReply::failed("write");
        }
    }
    let errors = run_side_effects(&app, &ctx, &side_effects_for(&patch, &prev_hotkey));
    IpcReply::Data(SetUiModeReply {
        ok: true,
        snapshot_skipped,
        apply_errors: (!errors.is_empty()).then_some(errors),
    })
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

/// `set-ui-mode` 的「取串行闸 → 读当前值拼补丁 → 净化 → 按到达序写」段（AR-01 / A2-09）。
///
/// 读与写之间不放闸：同一时刻别的设置命令（`set-setting` 改计数器表、皮肤预设…）要么整段排在前面（读到它写下的值），
/// 要么整段排在后面（按到达序决定同键谁赢），不会出现「读到旧计数器表、覆盖掉刚写下的新值」。
/// 抽出来是为了让单测直接驱动它（命令体绑死 `AppHandle<Wry>`）。
pub(crate) fn write_ui_mode<'a>(
    ctx: &'a AppContext,
    req: &hm_core::ipc::SetUiModeRequest,
    seq: u64,
) -> UiModeWrite<'a> {
    let serial = ctx.settings_serial();
    let (plan, prev_hotkey) = ctx.with(|c| {
        (
            crate::onboarding::ui_mode_plan(c.settings.raw(), req),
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

/// 通道 `restore-prev-settings`（WASM 批 3，M-08 ③）：皮肤画廊「恢复上一个」（`skin`）/ 系统组「恢复上次设置」（`mode`）的
/// 宿主原子写。
///
/// 此前渲染层读帧里的 `prevSettingsSnapshot`、自己拼「这一类快照键写回 + 槽位只清这一类」的补丁再 `set-setting`
/// （TS `appSettings.ts` 的 `restorePrev`）；现在渲染层只说恢复哪一类，宿主在设置串行闸下读落盘槽位、按
/// `hm_core::prev_settings::restore_patch` 拼补丁、净化、按到达序写、跑副作用（`write_restore_prev`）。与 `set-setting`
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
    // A2-09：先认领到达序（被 ACL 拒掉的 / 入参非法的也认领，免得号一直挂在待认领表里）
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        RESTORE_PREV_SETTINGS_COMMAND,
        window.label(),
        payload.as_ref(),
    ));
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "restore-prev-settings") {
        return IpcReply::Failed(denied);
    }
    let Some(req) = parse_restore_prev_settings(payload.as_ref()) else {
        return IpcReply::failed("invalid");
    };
    // AR-01：取串行闸 → 读落盘槽位拼补丁 → 按到达序写，守卫持到副作用跑完（见 `write_restore_prev`）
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
        // 这一类没有可恢复的键（TS `if (!keys.length) return`），或整份补丁已被更晚到达的写覆盖：不跑副作用
        None | Some(Ok(false)) => return not_restored,
        Some(Err(e)) => {
            tracing::warn!("[settings] restore-prev-settings 保存失败：{e}");
            return IpcReply::failed("write");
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
    serde_json::from_value(payload?.clone()).ok()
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
    /// 快照里的 `skinAdvancedJson` 没过宿主皮肤闸、被摘掉时的原因（P3-1：与 `set-setting` 同一道闸）；`None` = 没摘
    pub skin_issues: Option<Vec<SkinIssueVM>>,
    /// 写入结论：`None` = 这一类没有可恢复的键、没写；`Some(Ok(false))` = 整个补丁都已被更晚到达的写覆盖
    pub saved: Option<Result<bool, SettingsError>>,
}

/// `restore-prev-settings` 的「取串行闸 → 读落盘槽位拼补丁 → 净化 → 按到达序写」段（AR-01 / A2-09）。
///
/// 「现行设置键」= 设置 schema 登记的键（TS `key in s`）；快照里已不合法的旧值由净化丢掉（与 TS 经 `set-setting` 同）。
/// 抽出来是为了让单测直接驱动它（命令体绑死 `AppHandle<Wry>`）。
pub(crate) fn write_restore_prev(
    ctx: &AppContext,
    kind: SettingsSnapshotKind,
    seq: u64,
) -> RestorePrevWrite<'_> {
    let serial = ctx.settings_serial();
    let (plan, prev_hotkey) = ctx.with(|c| {
        let slot = c
            .settings
            .get(PREV_SETTINGS_SNAPSHOT_KEY)
            .and_then(Value::as_str)
            .unwrap_or("");
        (
            restore_patch(slot, kind, |key| settings::setting_kind(key).is_some()),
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
    // P3-1：快照里的高级层皮肤 JSON 过与 `set-setting` 同一道宿主皮肤闸（旧版本留下的值可能过不了），不过就摘掉、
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

/// 通道 `bg-pin`（WASM 批 5，O-05）：战棋随从 / 种族置顶与「记住置顶」开关的宿主写入。
///
/// 此前本局置顶存在渲染层的模块内存里（全屏层与独立战棋窗各一份），「记住」时渲染层自己拼 `bgPinned*` 补丁再
/// `set-setting`（TS `overlayBg/pins.ts`）；现在渲染层只说翻转哪一项 / 开还是关，宿主在设置串行闸下读当前设置与战棋会话里的
/// 本局置顶，按 `hm_core::bg::panel::bg_pin_plan` 决定改本局置顶还是写设置（`write_bg_pin`）：写设置时按到达序写、跑副作用，
/// 只改本局置顶时直接推一帧。与 `set-setting` 同一把串行闸、同一个到达序（invoke 包装层领号，指纹参数 `payload`）——TS 悬浮层
/// 照旧 `set-setting` 写这三个键，两者交错时同键以后到达的为准。回包 `{ ok: true, pins, applyErrors? }`；入参不对 `invalid`、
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
    // A2-09：先认领到达序（被 ACL 拒掉的 / 入参非法的也认领，免得号一直挂在待认领表里）
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        BG_PIN_COMMAND,
        window.label(),
        payload.as_ref(),
    ));
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "bg-pin") {
        return IpcReply::Failed(denied);
    }
    let Some(req) = parse_bg_pin(payload.as_ref()) else {
        return IpcReply::failed("invalid");
    };
    // AR-01：取串行闸 → 读当前设置与本局置顶决策 → 换本局置顶 / 按到达序写，守卫持到副作用跑完（见 `write_bg_pin`）
    let Some(BgPinWrite {
        serial: _serial,
        prev_hotkey,
        patch,
        pins,
        saved,
    }) = write_bg_pin(&ctx, &req, seq)
    else {
        return IpcReply::failed("invalid");
    };
    let errors = match saved {
        // 写了设置：副作用里带推帧（本局置顶若也换了，此刻已在引擎里）
        Some(Ok(true)) => run_side_effects(&app, &ctx, &side_effects_for(&patch, &prev_hotkey)),
        Some(Err(e)) => {
            tracing::warn!("[settings] bg-pin 保存失败：{e}");
            return IpcReply::failed("write");
        }
        // 只换了本局置顶 / 什么都没变 / 整份补丁已被更晚到达的写覆盖：推一帧
        None | Some(Ok(false)) => {
            crate::app::broadcast(&app);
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
    serde_json::from_value(payload?.clone()).ok()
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
    /// 到达的写部分 / 全部剔除时，它是实际生效值，不是决策值（NEW-r10-panels-04）
    pub pins: BgPinsVM,
    /// 写入结论：`None` = 没有要写的设置（只换本局置顶或什么都没变）；`Some(Ok(false))` = 整份补丁已被更晚到达的写覆盖
    pub saved: Option<Result<bool, SettingsError>>,
}

/// `bg-pin` 的「取串行闸 → 读当前设置与本局置顶 → 决策 → 换本局置顶 / 净化后按到达序写」段（AR-01 / A2-09）；入参缺字段回
/// `None`。
///
/// 锁序：设置串行闸下依次短持 `Ctx`（读设置）→ 引擎（读本局置顶）→ 引擎（换本局置顶）→ 写设置，彼此不嵌套，与
/// `set-ui-mode` 同属「闸下先 `Ctx` 再引擎」，无新锁。本局置顶挂在战棋会话上：引擎未装配 / 不在战棋局时按空表读、不落。
/// 抽出来是为了让单测直接驱动它（命令体绑死 `AppHandle<Wry>`）。
pub(crate) fn write_bg_pin<'a>(
    ctx: &'a AppContext,
    req: &BgPinRequest,
    seq: u64,
) -> Option<BgPinWrite<'a>> {
    let serial = ctx.settings_serial();
    let (current, prev_hotkey) = ctx.with(|c| {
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
        let _ = ctx.engine().with(|e| {
            let bg = &mut e.tracker_mut().bg;
            if bg.bg_mode {
                bg.bg_session_pins = next;
            }
        });
    }
    let mut patch = settings::sanitize_settings_patch(&Value::Object(patch));
    let saved = (!patch.is_empty()).then(|| ctx.write_settings_ordered(&mut patch, seq, false));
    // NEW-r10-panels-04：回包取提交时的快照。`write_settings_ordered` 会剔除已被更晚到达的写覆盖的键（`drop_stale`），
    // 此时决策值（`_planned`）比实际生效值说得多；串行闸仍在手里（同键的设置写都排这把闸），此刻重读到的就是本次提交后的
    // 状态，与随后那一帧的 `bgPanel.pins` 一致。不在战棋局时本局置顶不落，重读也按空表（决策值会说「已置顶」）。
    let pins = bg_pins_vm(
        &ctx.with(|c| BgPanelSettings::from_settings_map(c.settings.raw())),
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
    ctx.engine()
        .read(|e| {
            let bg = &e.tracker().bg;
            bg.bg_mode.then(|| bg.bg_session_pins.clone())
        })
        .flatten()
        .unwrap_or_default()
}

/// 设置写入失败（入参非法 `invalid` / 没写成 `write`）：与 `{ ok: false, error }` 同形（`applyErrors` 缺省）。
fn applied_failure(code: &str) -> IpcApplied {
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
    }
}

/// `set-setting` 的回包附上宿主皮肤闸摘掉 `skinAdvancedJson` 的原因（P3-2，[`crate::skin_vm::screen_skin_patch`]）；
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

/// `set-setting` 的「取串行闸 → 读旧热键 → 写」段（AR-01 / A2-09）。
///
/// 非几何补丁取 [`AppContext::settings_serial`] 并把守卫交回调用方：读旧值 → 写盘 → 按旧值算副作用 →
/// 跑副作用整段串行。否则两条同键的读改写会交错——两边都以为旧热键是 A，各注销一次 A、各注册
/// 一个新值，泄漏一个全局热键。纯几何补丁（面板拖动 / 缩放）不排这把锁（A2-09）：它只改内存、合并写，
/// 副作用只有广播；排在「开独立面板同步建 4 个 WebView2」之类的慢副作用后面会超过渲染层 1.5 s 的
/// 回显超时，面板先闪回旧位置再跳到新位置。M6：几何补丁不在拖动路径上同步写盘；同键上已过期的写
/// 被剔除（A2-09）。
///
/// A2-17：从命令体里抽出来，接线测试直接并发驱动它（此前回退串行闸也没有测试会红）。
pub(crate) fn write_setting_patch<'a>(
    ctx: &'a AppContext,
    clean: &mut Map<String, Value>,
    seq: u64,
) -> PatchWrite<'a> {
    let geometry_only = settings::settings_patch_is_geometry_only(clean);
    let serial = (!geometry_only).then(|| ctx.settings_serial());
    let prev_hotkey = ctx.with(|c| c.settings.text("hotkeyToggleOverlay").to_string());
    let saved = ctx.write_settings_ordered(clean, seq, geometry_only);
    PatchWrite {
        serial,
        prev_hotkey,
        geometry_only,
        saved,
    }
}

/// 宿主自己发起的设置写（U6：Twitch 授权落令牌 / 断开清令牌，[`crate::integrations::twitch_auth`]）。
///
/// 与 `set-setting` 同一把串行闸：取 [`AppContext::settings_serial`] → 读旧热键 → 按「此刻到达」领号写
/// （[`AppContext::write_settings`]）→ 按旧值算副作用并跑完，守卫持到副作用结束。补丁由宿主拼好，不经渲染层的
/// 净化 / 角色裁剪。返回失败的副作用步骤名（设置已落盘，副作用失败不等于保存失败）。
///
/// **只在非主线程调**：副作用里有要同步等主线程的步骤。
pub(crate) fn write_host_settings(
    app: &AppHandle,
    patch: &Map<String, Value>,
) -> Result<Vec<String>, SettingsError> {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return Err(SettingsError::Write("宿主上下文未装配".to_string()));
    };
    let _serial = ctx.settings_serial();
    let prev_hotkey = ctx.with(|c| c.settings.text("hotkeyToggleOverlay").to_string());
    ctx.write_settings(patch)?;
    Ok(run_side_effects(
        app,
        &ctx,
        &side_effects_for(patch, &prev_hotkey),
    ))
}

/// `set-setting` 的命令名（Tauri 把渲染层的 `set-setting` 换成下划线形式分发）。
pub const SET_SETTING_COMMAND: &str = "set_setting";
/// `set-lang` 的命令名。
pub const SET_LANG_COMMAND: &str = "set_lang";
/// `skin-remove-image` 的命令名（IR-D-17）。
pub const SKIN_REMOVE_IMAGE_COMMAND: &str = "skin_remove_image";
/// `skin-preset-select` 的命令名（IR-D-17）。
pub const SKIN_PRESET_SELECT_COMMAND: &str = "skin_preset_select";
/// `skin-preset-delete` 的命令名（IR-D-17）。
pub const SKIN_PRESET_DELETE_COMMAND: &str = "skin_preset_delete";
/// `set-ui-mode` 的命令名（WASM 批 2，M-02）。
pub const SET_UI_MODE_COMMAND: &str = "set_ui_mode";
/// `restore-prev-settings` 的命令名（WASM 批 3，M-08 ③）。
pub const RESTORE_PREV_SETTINGS_COMMAND: &str = "restore_prev_settings";
/// `bg-pin` 的命令名（WASM 批 5，O-05）。
pub const BG_PIN_COMMAND: &str = "bg_pin";

/// 在 invoke 包装层领到达序的设置类命令（A2-09 / IR-D-17）→ 指纹取的那一个参数名
/// （内层 `None` = 无参数，指纹只含命令与窗口）；别的命令 `None`。
///
/// 除 `set-setting` / `set-lang` 外，用户一点就改设置、会与同键 `set-setting` 竞速的 `skin-*`
/// 也在这里领号（IR-D-17：先点内置配色、马上又点自定义预设，两条命令体的执行顺序不保证）。
/// 不在这里领号的设置写入走 [`AppContext::write_settings`]，按「此刻到达」领号并记账：
/// 带文件对话框的（`pick-hs-install-dir`、`skin-pick-image`，用户的决定发生在对话框关闭时）、
/// 可交换的计数（`overlay-hint-shown`：按到达序剔除会丢掉并发的自增）与非 IPC 写入（面板几何）。
fn settings_invoke_arg(command: &str) -> Option<Option<&'static str>> {
    match command {
        SET_SETTING_COMMAND => Some(Some("patch")),
        SET_LANG_COMMAND => Some(Some("lang")),
        SKIN_PRESET_SELECT_COMMAND | SKIN_PRESET_DELETE_COMMAND => Some(Some("id")),
        SKIN_REMOVE_IMAGE_COMMAND => Some(None),
        // WASM 批 2（M-02）：与同键 `set-setting`（模块开关 / 计数器表）竞速，按 invoke 到达序领号
        SET_UI_MODE_COMMAND => Some(Some("payload")),
        // WASM 批 3（M-08 ③）：恢复快照与同键 `set-setting` / `set-ui-mode`（快照槽位、皮肤 / 模式键）竞速
        RESTORE_PREV_SETTINGS_COMMAND => Some(Some("payload")),
        // WASM 批 5（O-05）：「记住置顶」时写 `bgPinned*` / `bgPinsRemember`，与 TS 悬浮层同键的 `set-setting` 竞速
        BG_PIN_COMMAND => Some(Some("payload")),
        _ => None,
    }
}

/// 设置类调用的指纹（A2-09）：命令 + 窗口 + 参数的 JSON。缺参数与 `null` 同形。
///
/// invoke 包装层从原始载荷里取参数、命令体从反序列化后的参数取，两边序列化同一个 `Value`，
/// 结果逐字相同。指纹相同的调用内容完全一样，互换号码不影响结果。
#[must_use]
pub fn settings_invoke_fingerprint(command: &str, label: &str, arg: Option<&Value>) -> String {
    let body = arg.map_or_else(|| "null".to_string(), Value::to_string);
    format!("{command}\u{1f}{label}\u{1f}{body}")
}

/// invoke 包装层的领号（A2-09）：`lib.rs` 的 `invoke_handler` 在**主线程上按到达顺序**逐条调用，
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

/// `set-setting` 之后要跑的副作用（TS 的 `steps` 数组）。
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
    /// 手填安装目录（`hsPath`）：当场重算安装目录与 F2-05 拒绝原因，变了就推帧（IR-D-07）
    RefreshHsInstallDir,
    /// 打开主播模式必须立刻推脱敏快照，不能走 80 ms 合并
    StreamerFlush,
    Broadcast,
}

impl SideEffect {
    /// 三个集成同步步骤对应的集成（IR-D-12：同步失败按集成归属）；别的步骤 `None`。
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

    /// 诊断名（失败时进 `applyErrors`，与 TS 的字符串逐字相同）。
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
            SideEffect::Broadcast => "broadcast",
        }
    }
}

/// 补丁 → 副作用清单（纯函数，顺序与 TS 逐条一致，便于单测）。
#[must_use]
pub fn side_effects_for(patch: &Map<String, Value>, prev_hotkey: &str) -> Vec<SideEffect> {
    let has = |k: &str| patch.contains_key(k);
    let has_any = |keys: &[&str]| settings::settings_patch_has_any(patch, keys);
    let mut steps = Vec::new();
    if has("lang") {
        steps.push(SideEffect::ApplyLanguage(settings::normalize_lang(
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
    if hotkey_changed || has_any(&settings::SETTINGS_HOTKEY_KEYS) {
        steps.push(SideEffect::RegisterHotkeys);
    }
    if has_any(&settings::SETTINGS_TRAY_MENU_KEYS) {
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
    if has_any(&settings::SETTINGS_OBS_SYNC_KEYS) {
        steps.push(SideEffect::SyncObs);
    }
    if has_any(&settings::SETTINGS_TWITCH_SYNC_KEYS) {
        steps.push(SideEffect::SyncTwitch);
    }
    if has_any(&settings::SETTINGS_HTTP_OVERLAY_SYNC_KEYS) {
        steps.push(SideEffect::SyncHttpOverlay);
    }
    if has_any(&settings::SETTINGS_PROXY_SYNC_KEYS) {
        steps.push(SideEffect::ApplyProxy);
    }
    if has_any(&settings::SETTINGS_CLOUD_SYNC_KEYS) {
        steps.push(SideEffect::SyncCloudStats);
    }
    if has("metaDemoMode") {
        steps.push(SideEffect::SyncMetaDemoMode);
    }
    if has("memoryReaderEnabled") {
        steps.push(SideEffect::SyncMemoryReader);
    }
    // IR-D-07：必须排在推帧之前——否则这一帧里还是旧目录 / 旧拒绝原因，而重算要等下一拍
    // 进程探测（炉石没开时那一拍之后也没有别的循环推帧）
    if has("hsPath") {
        steps.push(SideEffect::RefreshHsInstallDir);
    }
    if patch.get("streamerMode") == Some(&Value::Bool(true)) {
        steps.push(SideEffect::StreamerFlush);
    } else {
        steps.push(SideEffect::Broadcast);
    }
    steps
}

/// 副作用的隔离执行器（TS `runSettingsSideEffects`）。
///
/// 设置此刻**已经落盘**，此后任何副作用失败都不等于「保存失败」：逐个执行、逐个兜底，
/// 单步失败只记名字并继续后续步骤，返回失败的步骤名。
fn run_side_effects(
    app: &AppHandle,
    ctx: &State<'_, AppContext>,
    steps: &[SideEffect],
) -> Vec<String> {
    // `Tracker::settings` 由宿主推（TS 里是每次 `getSettings()` 现读）。
    // 设置此刻已落盘，先同步再跑副作用，免得副作用里读到旧值。`Ctx` 与引擎依次取、不嵌套（S5）
    let typed = ctx.with(|c| c.settings.typed());
    ctx.engine().with(|e| e.apply_settings(typed));
    let mut failed = Vec::new();
    // IR-D-12：三个集成共用**一次**同步（它本来就拉起全部三个），每一步只认自己那个集成的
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

/// 集成同步步骤的结论（IR-D-12）：只看本集成那一项；预期态不算失败；集成没装配时每一步都失败。
pub(crate) fn integration_step_result(
    report: &Result<crate::integrations::IntegrationsSyncReport, String>,
    kind: crate::integrations::IntegrationKind,
) -> Result<(), String> {
    match report {
        Ok(report) => report.failure(kind).map_or(Ok(()), |e| Err(e.to_string())),
        Err(e) => Err(e.clone()),
    }
}

fn run_one(app: &AppHandle, ctx: &State<'_, AppContext>, step: &SideEffect) -> Result<(), String> {
    match step {
        SideEffect::ApplyLanguage(lang) => {
            let dir = ctx.paths().locales.clone();
            // C1-06：字典在 `Ctx` 锁外读好再整份换入（旧实现持 `Ctx` 读文件）
            let loaded = crate::context::I18n::read(&dir, lang);
            ctx.with(|c| c.i18n = loaded);
            // 托盘文案要重建（菜单是不可变模板）
            crate::tray::sync_tray_menu(app);
            // 独立面板窗的标题只在建窗时取一次：任务栏 / Alt+Tab 跟着换语言（IR2-J-15）
            crate::windows::retitle_extra_panels(app);
            crate::app::broadcast(app);
            // 卡库按新语言重载（TS `applyLanguageToCards`）：出网的那一半放后台，
            // 拉完推一份新快照给 Tracker（卡名随语言变）并再试一轮待绑定的竞技场开局码。
            let locale = hm_data::cards::CardsDb::locale_of(lang).to_string();
            let stores = ctx.stores();
            // IR-C-08：先记下目标语言，已在排队的旧请求轮到时也按它加载
            stores.set_cards_locale(&locale);
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                let stores_bg = std::sync::Arc::clone(&stores);
                let loc = locale.clone();
                let _ = tauri::async_runtime::spawn_blocking(move || {
                    let http = stores_bg.http();
                    stores_bg.load_cards(http.as_ref(), &loc, false);
                })
                .await;
                crate::stores::push_cards_snapshot(&handle, &locale);
                // 竞技场：挂起的开局码重投 + 稀有度折叠补做（C2-03 / C2-10）
                stores.retry_pending_arena_decks();
                crate::app::broadcast(&handle);
            });
            Ok(())
        }
        SideEffect::ClickThroughLocked(locked) => {
            ctx.with(|c| {
                c.overlay_ignoring = crate::policy::overlay_ignoring_force_refresh_seed(*locked);
            });
            crate::overlay::apply_overlay_ignore(app, true);
            Ok(())
        }
        SideEffect::RegisterHotkeys => crate::hotkeys::register_overlay_hotkeys(app),
        SideEffect::SyncTrayMenu => {
            crate::tray::sync_tray_menu(app);
            Ok(())
        }
        SideEffect::SyncTray => crate::tray::sync_tray(app),
        // 设置页主动改了「开机自启」：打开时连同任务管理器的「已禁用」一起置回启用（IR2-J-06）
        SideEffect::ApplyAutoLaunch => {
            crate::app::apply_auto_launch(app, crate::app::AutoLaunchSource::UserToggle)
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
        // 三个集成：`run_side_effects` 按集成归属、只同步一次（IR-D-12），不走到这里；
        // 保留分支让单步调用仍然成立
        SideEffect::SyncObs | SideEffect::SyncTwitch | SideEffect::SyncHttpOverlay => {
            crate::integrations::host::sync(app)
        }
        // 代理 / 云统计 / 演示模式（数据面）
        SideEffect::ApplyProxy => {
            let snapshot = ctx.with(|c| crate::stores::SettingsSnapshot::of(&c.settings));
            ctx.stores().apply_proxy(&snapshot);
            Ok(())
        }
        SideEffect::SyncCloudStats => {
            crate::stores::sync_cloud_stats(app);
            Ok(())
        }
        SideEffect::SyncMetaDemoMode => {
            let on = ctx.with(|c| c.settings.flag("metaDemoMode"));
            if ctx.stores().set_meta_demo_mode(on) {
                crate::app::broadcast(app);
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
                crate::app::broadcast(app);
            }
            Ok(())
        }
        SideEffect::StreamerFlush => {
            // 隐私边界不走 80 ms 合并：同步推一帧已脱敏快照
            crate::app::flush_now(app);
            crate::overlay::update_overlay_visibility(app);
            Ok(())
        }
        SideEffect::Broadcast => {
            crate::app::broadcast(app);
            Ok(())
        }
    }
}

/// 主窗是否存在且可发消息（给 `bridge` 用）。
pub(crate) fn main_window(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    app.get_webview_window("main")
}

#[cfg(test)]
mod tests {
    use super::{side_effects_for, SideEffect};
    use crate::settings::sanitize_settings_patch;
    use serde_json::json;

    fn steps(patch: serde_json::Value, prev_hotkey: &str) -> Vec<SideEffect> {
        side_effects_for(&sanitize_settings_patch(&patch), prev_hotkey)
    }

    /// A2-09：包装层与命令体算出的指纹逐字相同（缺参数与 null 同形，窗口 / 命令不同就不同）。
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

    /// A2-09 接线守卫：invoke 包装层领号、命令体认领并按到达序写；纯几何补丁不排 `settings_serial`。
    /// 命令体绑死 `AppHandle<Wry>`，在源码上钉住。
    #[test]
    fn settings_commands_use_arrival_order_and_geometry_skips_the_serial_gate() {
        let lib = include_str!("../lib.rs");
        assert!(
            lib.contains("ipc::core::note_settings_invoke(&invoke.message);"),
            "invoke 包装层没有给设置类命令领号"
        );
        fn body_of<'s>(src: &'s str, head: &str) -> &'s str {
            src.split(head)
                .nth(1)
                .and_then(|s| s.split("\n}\n").next())
                .expect("函数体")
        }
        let src = include_str!("core.rs");
        // set-setting 的写入段抽到了 `write_setting_patch`（A2-17：接线测试并发驱动它）
        for (head, writer) in [
            ("fn set_setting_blocking(", "write_setting_patch("),
            ("fn set_lang_blocking(", "write_settings_ordered("),
        ] {
            let body = body_of(src, head);
            let claim = body.find("settings_order().claim(").expect("认领到达序");
            // ACL 自查（w0-typed-b 起命令体回类型化回包，`guard!` 换成 `deny_reply`）
            let acl = body.find("crate::ipc::deny_reply(").expect("ACL 自查");
            assert!(claim < acl, "{head}：被拒的调用也要认领");
            assert!(body.contains(writer), "{head}：要按到达序写");
            assert!(
                !body.contains("c.settings.set("),
                "{head}：不得绕过到达序直接写"
            );
        }
        let helper = body_of(src, "pub(crate) fn write_setting_patch<'a>(");
        assert!(helper.contains("write_settings_ordered("), "要按到达序写");
        assert!(
            helper.contains("(!geometry_only).then(|| ctx.settings_serial())"),
            "纯几何补丁不该排设置闸"
        );
    }

    /// IR-D-17 接线守卫：`skin-remove-image` / `skin-preset-select` / `skin-preset-delete` 在 invoke
    /// 包装层领号，命令体先认领（被 ACL 拒掉的也认领）再按到达序写；不得再走「此刻到达」的
    /// `ctx.write_settings(`。指纹取的参数名必须与渲染层登记面（`tauri/api.ts` 的 `IPC_ARG_NAMES`）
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

        // 指纹取的参数名 = 通道登记面的入参名（r7-wasm0a 起对 Rust 单源 `IPC_CHANNEL_POLICY` 比，不再读
        // api.ts；登记面 ↔ 渲染层 `IPC_ARG_NAMES` 由对拍向量 `ipcArgNames` 在 src/test/tauriBridge.test.ts 锁）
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

        fn body_of<'s>(src: &'s str, head: &str) -> &'s str {
            src.split(head)
                .nth(1)
                .and_then(|s| s.split("\n}\n").next())
                .expect("函数体")
        }
        let shell = include_str!("shell.rs");
        for (head, command) in [
            (
                "fn skin_remove_image_blocking(",
                "SKIN_REMOVE_IMAGE_COMMAND",
            ),
            (
                "fn skin_preset_select_blocking(",
                "SKIN_PRESET_SELECT_COMMAND",
            ),
            (
                "fn skin_preset_delete_blocking(",
                "SKIN_PRESET_DELETE_COMMAND",
            ),
        ] {
            let body = body_of(shell, head);
            let claim = body.find("settings_order().claim(").expect("认领到达序");
            // ACL 自查（w0-typed-b 起命令体回类型化回包，`guard!` 换成 `deny_reply`）
            let acl = body.find("crate::ipc::deny_reply(").expect("ACL 自查");
            assert!(claim < acl, "{head}：被拒的调用也要认领");
            assert!(body.contains(command), "{head}：指纹要用本命令名");
            assert!(
                !body.contains("ctx.write_settings("),
                "{head}：不得绕过到达序直接写"
            );
        }
        let select = body_of(shell, "fn select_preset_settings(");
        assert!(
            select.contains("write_settings_ordered("),
            "选预设要按到达序写"
        );
        // P3-1：选预设的补丁过与 set-setting 同一道宿主皮肤闸（写之前）
        assert!(
            select.find("preset_select_patch(").expect("补丁经闸")
                < select.find("write_settings_ordered(").expect("写"),
            "先过闸再写"
        );
        assert!(
            body_of(shell, "fn preset_select_patch(").contains("screen_skin_patch("),
            "选预设的高级层过宿主皮肤闸"
        );
        assert!(
            body_of(shell, "fn skin_remove_image_blocking(").contains("write_settings_ordered(")
        );
        assert!(
            body_of(shell, "fn skin_preset_delete_blocking(").contains("write_settings_ordered(")
        );
    }

    /// IR-D-12：三个集成共用一次同步，失败按集成归属、预期态不算失败。复现：Twitch 开着、
    /// 频道还没填时改 OBS 密码——旧实现整次同步返回 Err，`applyErrors == ["syncObsClient"]`。
    #[tokio::test]
    async fn integration_failures_are_attributed_to_their_own_step() {
        use std::sync::Arc;

        use super::integration_step_result;
        use crate::integrations::{test_host::StubHost, IntegrationHost, Integrations};

        const TOKEN: &str = "0123456789abcdef0123456789abcdef";
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let mut integrations = Integrations::default();
        let settings = hm_core::types::AppSettings {
            obs_enabled: true,
            obs_url: "ws://127.0.0.1:1".to_owned(),
            twitch_enabled: true,
            twitch_channel: String::new(),
            ..hm_core::types::AppSettings::default()
        };
        let apply_errors =
            |report: &Result<crate::integrations::IntegrationsSyncReport, String>,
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
        // 也只记一次。`wss://` 已支持（IR-D-14），这里用 opt-in 远程后的非 ws/wss scheme 触发 ObsBadUrl
        let bad = hm_core::types::AppSettings {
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

        // 接线：`run_side_effects` 只同步一次、按集成归属
        let src = include_str!("core.rs");
        let body = src
            .split("fn run_side_effects(")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("函数体");
        assert!(body.contains("get_or_insert_with(|| crate::integrations::host::sync_report(app))"));
        assert!(body.contains("integration_step_result("));
    }

    #[test]
    fn plain_patch_only_broadcasts() {
        assert_eq!(
            steps(json!({"showGrave": false}), ""),
            vec![SideEffect::Broadcast]
        );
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
        // 同一个值不算变（TS settingsPatchHotkeyChanged），但它在 SETTINGS_HOTKEY_KEYS 里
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

    /// r15 U3：托盘建 / 拆看 `trayResident`，两键任一改动都要重同步托盘（各推一次）。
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
        assert!(
            !steps(json!({"checkUpdates": false}), "").contains(&SideEffect::ScheduleUpdateCheck)
        );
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

    /// IR-D-07：设置页手填 `hsPath`（F2-05）要当场重算安装目录，且排在推帧之前——旧实现只排一次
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

    /* ── WASM 批 0 ①（w0-typed-b）：类型化回包与改造前手拼的 JSON 逐字节对拍 ── */

    fn wire<T: serde::Serialize>(x: &T) -> String {
        serde_json::to_string(x).expect("序列化")
    }

    /// `renderer-ready` / `set-lang` / `set-setting`：每条出口的新回包与旧写法（`Value::Null` /
    /// `reply::*`）逐字节相同，并能按同一类型读回。
    #[test]
    fn core_replies_match_the_hand_built_json() {
        use super::{applied_failure, applied_from};
        use crate::ipc::reply;
        use hm_core::ipc::{IpcApplied, IpcReply, IpcResult};

        // renderer-ready：成功 null；越权 forbidden 信封
        let ready: IpcReply<()> = IpcReply::Data(());
        assert_eq!(wire(&ready), wire(&serde_json::Value::Null));
        let denied: IpcReply<()> = IpcReply::Failed(IpcResult::failure("forbidden"));
        assert_eq!(wire(&denied), wire(&reply::forbidden()));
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
            (applied_failure("invalid"), reply::invalid()),
            (applied_failure("write"), reply::write()),
            (
                applied_from(IpcResult::failure("forbidden")),
                reply::forbidden(),
            ),
        ];
        for (typed, old) in cases {
            assert_eq!(wire(&typed), wire(&old));
            let back: IpcApplied = serde_json::from_str(&wire(&old)).expect("读回");
            assert_eq!(back, typed);
        }
    }

    /// P3-2：`set-setting` 补丁里的 `skinAdvancedJson` 被宿主皮肤闸摘掉时，回包带原因——多键补丁 `ok` +
    /// `skinIssues`（其余键照写），只剩它时 `invalid` + `skinIssues`；没摘时线上字节与改前相同。
    #[test]
    fn set_setting_reply_reports_screened_skin_json() {
        use super::{applied_failure, with_skin_issues};
        use crate::ipc::reply;
        use hm_core::ipc::IpcApplied;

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
        let only = with_skin_issues(applied_failure("invalid"), issues);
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

    /// `get-state`：回包原样携带快照那棵树（与改造前直接回 `Value` 逐字节相同），形状是 `AppState`
    /// （顶层键集与 `AppState` 相同；首键 `seq`、末键 `i18n`，与广播同一条拼装路径）。
    #[test]
    fn get_state_snapshot_is_wire_transparent_and_app_state_shaped() {
        use hm_core::ipc::{AppStateSnapshot, IpcReply};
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
        let shape = serde_json::to_value(hm_core::types::AppState::default()).expect("序列化");
        let mut want: BTreeSet<&str> = shape
            .as_object()
            .expect("AppState 是对象")
            .keys()
            .map(String::as_str)
            .collect();
        // `status`（WASM 批 1 w1-host 的 StatusVM）是 Option + skip_serializing_if：默认值不写出，快照里恒有
        want.insert("status");
        // `overlay`（WASM 批 4 O-00 的悬浮层阶段机）同上：可选字段、快照里恒有
        want.insert("overlay");
        // `counterBadges`（WASM 批 4 O-03 的计数徽章）同上：可选字段，快照里恒有
        want.insert("counterBadges");
        // `oppPanel`（WASM 批 4 O-02 的对手面板）同上：可选字段，快照里恒有
        want.insert("oppPanel");
        // `deckPanel`（WASM 批 4 O-01 的卡组面板告警行 / 底栏胶囊）同上：可选字段，快照里恒有
        want.insert("deckPanel");
        // `skin`（WASM 批 3 的 SkinFrameVM）同样默认不写出；它是分片，快照里恒有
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

    /// r14-getstate-audience：`get-state` 的 `audience` 与 `subscribe-state-stream` 同一套归一。
    ///
    /// - 没声明、`null`、不认识的值、非主窗声明：回包与改造前同字节（`seq` 除外，每取一次前进一格）；
    /// - 主窗声明主窗投影：顶层键恰好是 `MAIN_PROJECTION_KEYS` 加 `i18n`，字典照带、与全量同值。
    #[test]
    fn get_state_trims_only_for_a_declared_main_projection() {
        use hm_core::ipc::{AppStateSnapshot, MAIN_PROJECTION_KEYS, STATE_STREAM_AUDIENCE_MAIN};
        use std::collections::BTreeSet;

        let dir = tempfile::tempdir().expect("临时目录");
        let ctx = crate::context::test_context(dir.path());
        let locales = dir.path().join("locales");
        std::fs::create_dir_all(&locales).expect("建字典目录");
        std::fs::write(locales.join("zh-CN.json"), r#"{"status.title":"状态"}"#).expect("写字典");
        ctx.with(|c| c.i18n = crate::context::I18n::read(&locales, "zh-CN"));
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
        assert_eq!(keys, want, "主窗投影：14 键加字典");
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
}

/// `set-ui-mode`（WASM 批 2，M-02）：按到达序领号与写入的接线守卫、宿主原子写的端到端（真 `AppContext`）。
#[cfg(test)]
mod set_ui_mode_tests {
    use super::{settings_invoke_arg, write_setting_patch, write_ui_mode, SET_UI_MODE_COMMAND};
    use hm_core::ipc::{CounterModeOverride, CounterSide, SetUiModeRequest, UiModeSource};
    use hm_core::types::{CounterVis, SpecialCounterId, UiMode};
    use serde_json::json;

    /// 出厂计数器表里「疲劳·我方」改成 never 的整表（设置页改一格后 `set-setting { counterModes }` 提交的形状）。
    fn table_with_fatigue_mine_never() -> serde_json::Value {
        let mut table = crate::settings::default_settings_map()["counterModes"].clone();
        table["fatigue"]["mine"] = json!("never");
        table
    }

    fn body_of<'s>(src: &'s str, head: &str) -> &'s str {
        src.split(head)
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("函数体")
    }

    /// 与 `set-setting` / `skin-*` 同口径（A2-09 / IR-D-17）：invoke 包装层按 `payload` 领号，命令体先认领（被 ACL 拒掉的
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
        let src = include_str!("core.rs");
        let body = body_of(src, "fn set_ui_mode_blocking(");
        let claim = body.find("settings_order().claim(").expect("认领到达序");
        let acl = body.find("crate::ipc::deny_reply(").expect("ACL 自查");
        assert!(claim < acl, "被拒的调用也要认领");
        assert!(body.contains("SET_UI_MODE_COMMAND"), "指纹要用本命令名");
        assert!(body.contains("write_ui_mode("));
        let helper = body_of(src, "pub(crate) fn write_ui_mode<'a>(");
        let gate = helper.find("ctx.settings_serial()").expect("取设置串行闸");
        let read = helper.find("ui_mode_plan(").expect("闸内读当前值拼补丁");
        assert!(gate < read, "先取闸再读");
        assert!(helper.contains("sanitize_settings_patch("), "补丁照常净化");
        assert!(helper.contains("write_settings_ordered("), "按到达序写");
        assert!(!helper.contains(".settings.set("), "不得绕过到达序直接写");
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
        let read = |key: &str| ctx.with(|c| c.settings.get(key).cloned());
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

    /// NEW-w2-status-06：部分键过期的交错。到达序 1 = 设置页切专家（`set-ui-mode`），2 = `set-setting { showEffects: false,
    /// counterModes: X }`；命令体按 2 → 1 执行（阻塞池不保序）。切专家只剔掉被 seq 2 写过的那两键（同键后到达者胜），
    /// 其余模块开关照写成专家值，`uiMode` 与「恢复上次设置」快照照写且可读。
    #[test]
    fn ui_mode_drops_only_the_keys_a_later_set_setting_wrote() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ctx = crate::context::test_context(dir.path());
        let read = |key: &str| ctx.with(|c| c.settings.get(key).cloned());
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
        for (key, on) in crate::onboarding::ui_mode_show_patch(UiMode::Expert) {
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

    /// IR-E-22（NEW-w2-status-05 的宿主侧）：到达序 1 = 设置页改一格计数器（`set-setting { counterModes }`），2 = 紧接着
    /// 切专家；命令体按 2 → 1 执行。切专家读到的是旧表；seq 1 的整表随后因同键已被 seq 2 写过而整份剔除。请求带上渲染层
    /// 的待确认层时刚改的那一格保住（never 不抬）；不带（批 2 hm-ui 写死空层）就被冲成专家默认 always——这正是要防的。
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
                .with(|c| c.settings.get("counterModes").cloned())
                .map(|m| m["fatigue"].clone());
            assert_eq!(
                fatigue,
                Some(json!({ "mine": want_mine, "opp": "always" })),
                "带待确认层 = {with_pending}"
            );
        }
    }
}

/// `restore-prev-settings`（WASM 批 3，M-08 ③）：按到达序领号与写入的接线守卫、宿主原子写的端到端（真 `AppContext`）。
/// 平移 rendererSettingsSnapshot（IR-E-02：两个恢复入口各读各的）、r7UiBMainDom（IR2-G-25：恢复一类不清另一类）、
/// mainR7aDom（「恢复上次设置」退回切换前的整组值，模块开关与计数器表一并退回）。
#[cfg(test)]
mod restore_prev_settings_tests {
    use super::{
        settings_invoke_arg, write_restore_prev, write_ui_mode, RESTORE_PREV_SETTINGS_COMMAND,
    };
    use hm_core::ipc::{SetUiModeRequest, UiModeSource};
    use hm_core::prev_settings::{SettingsSnapshotKind, PREV_SETTINGS_SNAPSHOT_MAX_BYTES};
    use hm_core::types::UiMode;
    use serde_json::{json, Value};

    fn body_of<'s>(src: &'s str, head: &str) -> &'s str {
        src.split(head)
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("函数体")
    }

    /// 与 `set-setting` / `set-ui-mode` 同口径（A2-09）：invoke 包装层按 `payload` 领号，命令体先认领（被 ACL 拒掉的也认领）、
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
        let src = include_str!("core.rs");
        let body = body_of(src, "fn restore_prev_settings_blocking(");
        let claim = body.find("settings_order().claim(").expect("认领到达序");
        let acl = body.find("crate::ipc::deny_reply(").expect("ACL 自查");
        assert!(claim < acl, "被拒的调用也要认领");
        assert!(
            body.contains("RESTORE_PREV_SETTINGS_COMMAND"),
            "指纹要用本命令名"
        );
        assert!(body.contains("write_restore_prev("));
        let helper = body_of(src, "pub(crate) fn write_restore_prev(");
        let gate = helper.find("ctx.settings_serial()").expect("取设置串行闸");
        let read = helper.find("restore_patch(").expect("闸内读落盘槽位拼补丁");
        assert!(gate < read, "先取闸再读");
        assert!(helper.contains("sanitize_settings_patch("), "补丁照常净化");
        assert!(helper.contains("write_settings_ordered("), "按到达序写");
        // P3-1：与 set-setting 同一道宿主皮肤闸，在净化之后、写之前
        let screen = helper
            .find("screen_skin_patch(")
            .expect("快照里的高级层过宿主皮肤闸");
        assert!(
            helper.find("sanitize_settings_patch(").expect("净化") < screen
                && screen < helper.find("write_settings_ordered(").expect("写"),
            "净化 → 皮肤闸 → 写"
        );
        assert!(!helper.contains(".settings.set("), "不得绕过到达序直接写");
        assert_eq!(
            crate::settings::setting_json_max_bytes("prevSettingsSnapshot"),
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
        let read = |key: &str| ctx.with(|c| c.settings.get(key).cloned());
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

    /// P3-1：快照里的高级层皮肤 JSON 过与 `set-setting` 同一道宿主皮肤闸——过不了就摘掉（不写、当前值不动），其余皮肤键
    /// 照写、这一类槽位照常清掉，原因随结论带出（回包 `skinIssues`）；过得了的照常写回、不带原因。
    #[test]
    fn write_restore_prev_screens_the_snapshot_skin_json() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ctx = crate::context::test_context(dir.path());
        let read = |key: &str| ctx.with(|c| c.settings.get(key).cloned());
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
}

/// `bg-pin`（WASM 批 5，O-05）：按到达序领号与写入的接线守卫、宿主读写的端到端（真 `AppContext` + 真引擎）。
/// 平移 bgPinsDom 三条 DOM 用例的读写口径：没开「记住」只改本局置顶、不写设置；打开「记住」把本局这份写进设置；
/// 开着时翻转改写设置（只写那一类）；关掉时设置清空、当前这份留在本局；不在战棋局时本局置顶不落。
#[cfg(test)]
mod bg_pin_tests {
    use super::{settings_invoke_arg, write_bg_pin, BG_PIN_COMMAND};
    use hm_core::bg::panel::{BgPinKind, BgPinOp, BgPinRequest, BgPins, BG_PINS_MAX};
    use serde_json::json;

    fn body_of<'s>(src: &'s str, head: &str) -> &'s str {
        src.split(head)
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("函数体")
    }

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

    /// 与 `set-setting` / `set-ui-mode` 同口径（A2-09）：invoke 包装层按 `payload` 领号，命令体先认领（被 ACL 拒掉的也认领）、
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
        let src = include_str!("core.rs");
        let body = body_of(src, "fn bg_pin_blocking(");
        let claim = body.find("settings_order().claim(").expect("认领到达序");
        let acl = body.find("crate::ipc::deny_reply(").expect("ACL 自查");
        assert!(claim < acl, "被拒的调用也要认领");
        assert!(body.contains("BG_PIN_COMMAND"), "指纹要用本命令名");
        assert!(body.contains("write_bg_pin("));
        let helper = body_of(src, "pub(crate) fn write_bg_pin<'a>(");
        let gate = helper.find("ctx.settings_serial()").expect("取设置串行闸");
        let plan = helper.find("bg_pin_plan(").expect("闸内读当前值决策");
        assert!(gate < plan, "先取闸再读");
        assert!(helper.contains("sanitize_settings_patch("), "补丁照常净化");
        assert!(helper.contains("write_settings_ordered("), "按到达序写");
        assert!(!helper.contains(".settings.set("), "不得绕过到达序直接写");
        assert_eq!(
            BG_PINS_MAX,
            crate::settings::MAX_SETTING_ID_LIST,
            "置顶上限与设置净化同值"
        );
    }

    #[test]
    fn write_bg_pin_moves_pins_between_session_and_settings() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ctx = crate::context::test_context(dir.path());
        ctx.engine().install(crate::test_support::test_engine());
        let read = |key: &str| ctx.with(|c| c.settings.get(key).cloned());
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
        let w =
            write_bg_pin(&ctx, &remember(true), ctx.settings_order().fresh()).expect("入参齐全");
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
        let w =
            write_bg_pin(&ctx, &remember(false), ctx.settings_order().fresh()).expect("入参齐全");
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

    /// NEW-r10-panels-04：`bg-pin` 先到达、命令体后跑，期间一条更晚到达的 `set-setting` 已先写了同一个置顶键——按到达序
    /// 本次补丁整份被剔除（`Ok(false)`），回包必须是提交时的快照（那条后到的写的值），不是决策值「再加一项」；
    /// 部分剔除（打开「记住」的三个键里只有一个被后到的写盖掉）时同理，回包与设置 / 下一帧的 `bgPanel.pins` 一致。
    #[test]
    fn bg_pin_reply_is_the_committed_snapshot_when_a_later_write_wins() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ctx = crate::context::test_context(dir.path());
        ctx.engine().install(crate::test_support::test_engine());
        let _ = ctx.engine().with(|e| e.tracker_mut().bg.bg_mode = true);
        let read = |key: &str| ctx.with(|c| c.settings.get(key).cloned());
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
}
