//! 状态快照 / 就绪信号 / 语言 / 设置补丁（TS `mainIpcHandlers.registerCoreIpc`）。

// 命令返回 `Result<Value, ()>`：失败一律走 `reply::*` 的形状，`Err` 只在阻塞体 panic 时出现。
#![allow(clippy::result_unit_err)]
use serde_json::{Map, Value};
use tauri::{AppHandle, Manager, State, Window};

use crate::context::AppContext;
use crate::guard;
use crate::ipc::reply;
use crate::settings::{self, SettingsError};

/// 通道 `get-state`：完整快照（含 i18n 字典），渲染层首帧用。
#[tauri::command]
pub async fn get_state(app: AppHandle, window: Window) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        get_state_blocking(window, app.state::<AppContext>())
    })
    .await
}

fn get_state_blocking(window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "get-state");
    let seq = ctx.next_seq();
    let label = window.label().to_string();
    // 数据面在锁外采（`Ctx` 锁内禁止 IO）
    let data = crate::app::DataPlane::collect(&ctx);
    ctx.with(|c| {
        let mut state = crate::app::build_state_map(c, seq, &data);
        // get-state 把字典一并给出，于是这个窗口就不欠 i18n 了（TS `noteI18nPushed`）
        state.insert("i18n".to_string(), c.i18n.all());
        let lang = c.i18n.lang().to_string();
        c.broadcaster.note_i18n_pushed(&label, &lang);
        Value::Object(state)
    })
}

/// 通道 `renderer-ready`：渲染层就绪。
///
/// 与 TS 的差别（刻意）：Electron 版只有 `--smoke` 消费这条，常规运行靠 `did-finish-load`
/// 补发快照。Tauri 的 webview 没有等价事件，所以这里**常规运行下也补发**——
/// 页面刷新 / 独立面板新建之后不靠下一次 broadcast 才有内容。
#[tauri::command]
pub async fn renderer_ready(app: AppHandle, window: Window) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        renderer_ready_blocking(app.clone(), window, app.state::<AppContext>())
    })
    .await
}

fn renderer_ready_blocking(app: AppHandle, window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "renderer-ready");
    let seq = ctx.next_seq();
    let label = window.label().to_string();
    let data = crate::app::DataPlane::collect(&ctx);
    let emits = ctx.with(|c| {
        let state = crate::app::build_state_map(c, seq, &data);
        let i18n = c.i18n.all();
        c.broadcaster.on_renderer_ready(&label, &state, &i18n, &[])
    });
    crate::app::dispatch(&app, &emits);
    Value::Null
}

/// 通道 `set-lang`：切语言。
///
/// 白名单归一化：非法值回退默认语言，不抛异常、不拼路径。
#[tauri::command]
pub async fn set_lang(app: AppHandle, window: Window, lang: Option<Value>) -> Result<Value, ()> {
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
) -> Value {
    guard!(window, "set-lang");
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    let safe = settings::normalize_lang(lang.as_ref());
    let mut patch = Map::new();
    patch.insert("lang".to_string(), Value::from(safe));
    if let Err(e) = ctx.with(|c| c.settings.set(&patch)) {
        // settings 读失败会话 / 密钥后端不可用时 set 会失败：不能让渲染层拿到未处理拒绝（M-07）
        tracing::warn!("[settings] set-lang 失败：{e}");
        return reply::write();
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
) -> Result<Value, ()> {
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
) -> Value {
    guard!(window, "set-setting");
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    let raw = patch.unwrap_or(Value::Null);
    // P1-7 纵深：主进程不信任前端——非主窗角色只允许写 overlayPos* / overlaySize* 与
    // 三个就地工具条键，其余（含密钥 / 集成开关）丢弃
    let scoped = if window.label() == "main" {
        raw
    } else {
        settings::restrict_settings_patch_to_overlay_keys(&raw)
    };
    let clean = settings::sanitize_settings_patch(&scoped);
    if clean.is_empty() {
        return reply::invalid();
    }

    let prev_hotkey = ctx.with(|c| c.settings.text("hotkeyToggleOverlay").to_string());
    let geometry_only = settings::settings_patch_is_geometry_only(&clean);
    let saved = ctx.with(|c| {
        if geometry_only {
            // M6：纯几何补丁（面板拖动 / 缩放）走合并写，不在拖动路径上同步写盘
            c.settings.set_deferred(&clean);
            Ok(())
        } else {
            c.settings.set(&clean)
        }
    });
    if let Err(e) = saved {
        tracing::warn!("[settings] 保存失败：{e}");
        return match e {
            SettingsError::LoadFailed | SettingsError::Write(_) => reply::write(),
        };
    }
    if geometry_only {
        crate::app::schedule_settings_flush(&app);
    }
    reply::ok_applied(&run_side_effects(
        &app,
        &ctx,
        &side_effects_for(&clean, &prev_hotkey),
    ))
}

/// `set-setting` 之后要跑的副作用（TS 的 `steps` 数组）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SideEffect {
    /// 重载字典 → 重建托盘文案 → 广播（→ 后台切卡库语言，W2）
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
    /// W1-integrations：OBS / Twitch / HTTP 覆盖页
    SyncObs,
    SyncTwitch,
    SyncHttpOverlay,
    /// 数据层：代理 / 云统计 / 演示模式 / 内存读取
    ApplyProxy,
    SyncCloudStats,
    SyncMetaDemoMode,
    SyncMemoryReader,
    /// 打开主播模式必须立刻推脱敏快照，不能走 80 ms 合并
    StreamerFlush,
    Broadcast,
}

impl SideEffect {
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
    if has("minimizeToTray") {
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
    // 设置此刻已落盘，先同步再跑副作用，免得副作用里读到旧值。
    ctx.with(|c| {
        let typed = c.settings.typed();
        if let Some(e) = c.tracker.as_engine_mut() {
            e.apply_settings(typed);
        }
    });
    let mut failed = Vec::new();
    for step in steps {
        if let Err(e) = run_one(app, ctx, step) {
            tracing::warn!("[settings] 副作用失败：{} — {e}", step.name());
            failed.push(step.name().to_string());
        }
    }
    failed
}

fn run_one(app: &AppHandle, ctx: &State<'_, AppContext>, step: &SideEffect) -> Result<(), String> {
    match step {
        SideEffect::ApplyLanguage(lang) => {
            let dir = ctx.paths().locales.clone();
            ctx.with(|c| c.i18n.load(&dir, lang));
            // 托盘文案要重建（菜单是不可变模板）
            crate::tray::sync_tray_menu(app);
            crate::app::broadcast(app);
            // 卡库按新语言重载（TS `applyLanguageToCards`）：出网的那一半放后台，
            // 拉完推一份新快照给 Tracker（卡名随语言变）并再试一轮待绑定的竞技场开局码。
            let locale = hm_data::cards::CardsDb::locale_of(lang).to_string();
            let stores = ctx.stores();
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
                if stores.flush_arena_queue_codes() {
                    stores.bump_arena_revision();
                }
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
        SideEffect::ApplyAutoLaunch => crate::app::apply_auto_launch(app),
        SideEffect::SyncClipboardWatch => {
            crate::clipboard::sync_clipboard_watch(app);
            Ok(())
        }
        SideEffect::ScheduleUpdateCheck => {
            crate::update::schedule_update_check(app);
            Ok(())
        }
        SideEffect::SyncExtraWindows => crate::windows::sync_extra_windows(app),
        // W1-integrations：接线点留在这里，实现进 crate::integrations
        SideEffect::SyncObs | SideEffect::SyncTwitch | SideEffect::SyncHttpOverlay => {
            crate::integrations::host::sync(app)
        }
        // 代理 / 云统计 / 演示模式（W2-data）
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
}
