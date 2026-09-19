//! 全局热键组（`mainShell.ts` 的热键段，O5）。
//!
//! 七个键：整层开关 `hotkeyToggleOverlay` + [`crate::policy::OVERLAY_HOTKEY_BINDINGS`] 的六个。
//! 任一热键改动都要**整组重注册**（`unregister_all` 后重来）。
//!
//! 失败（被别的程序占用）只记第一个失败的加速键给状态页，其余照常注册——
//! 一个键被占用不该把整组热键都废掉。
//!
//! # 加速键语法
//!
//! Electron 的 `globalShortcut` 用 `Alt+H` / `CommandOrControl+Shift+O`；
//! Tauri 的 `tauri-plugin-global-shortcut` 用同一套（`Shortcut: FromStr`），
//! 既有 settings.json 里的字符串**不用迁移**。解析不了的串按「未配置」处理
//! （[`parse_accelerator`]），不让一个手改坏的设置值把整组热键带崩。

use tauri::{AppHandle, Manager as _};
use tauri_plugin_global_shortcut::{GlobalShortcutExt as _, Shortcut};

use crate::context::AppContext;
use crate::policy::{self, OverlayHotkeyAction, OverlayHotkeyPayload, OVERLAY_HOTKEY_BINDINGS};

/// 解析加速键；空白与非法串都回 `None`（TS `overlayHotkeyAccel` + 注册失败兜底）。
#[must_use]
pub fn parse_accelerator(raw: &str) -> Option<Shortcut> {
    let accel = policy::overlay_hotkey_accel(Some(raw));
    if accel.is_empty() {
        return None;
    }
    accel.parse::<Shortcut>().ok()
}

/// 注册全部全局热键（TS `registerOverlayHotkey`）。
///
/// # Errors
///
/// `unregister_all` 失败时返回错误串（此时新的注册可能与旧的冲突）。
/// 单个键注册失败不算错误，只写进 `hotkeyRegisterError` 供状态页提示。
pub fn register_overlay_hotkeys(app: &AppHandle) -> Result<(), String> {
    let gs = app.global_shortcut();
    if let Err(e) = gs.unregister_all() {
        tracing::warn!("[hotkey] 反注册失败：{e}");
    }
    let Some(ctx) = app.try_state::<AppContext>() else {
        return Err("上下文未装配".to_string());
    };
    let mut wanted: Vec<(String, Option<OverlayHotkeyPayload>)> = Vec::with_capacity(7);
    ctx.with(|c| {
        wanted.push((c.settings.text("hotkeyToggleOverlay").to_string(), None));
        for (key, payload) in OVERLAY_HOTKEY_BINDINGS {
            wanted.push((c.settings.text(key).to_string(), Some(payload)));
        }
    });

    let mut first_failed: Option<String> = None;
    for (raw, payload) in wanted {
        let accel = policy::overlay_hotkey_accel(Some(&raw)).to_string();
        if accel.is_empty() {
            continue;
        }
        let Some(shortcut) = parse_accelerator(&accel) else {
            tracing::warn!("[hotkey] 无法解析加速键：{accel}");
            first_failed.get_or_insert(accel);
            continue;
        };
        let handle = app.clone();
        let registered = gs.on_shortcut(shortcut, move |_app, _sc, event| {
            // 只响应按下，否则一次按键会触发两遍（按下 + 抬起）
            if event.state() != tauri_plugin_global_shortcut::ShortcutState::Pressed {
                return;
            }
            // settings 读失败拒写会返回 Err；未捕获会打穿命令线程
            if let Err(e) = run_hotkey(&handle, payload) {
                tracing::warn!("[hotkey] 动作失败：{e}");
            }
        });
        if let Err(e) = registered {
            tracing::warn!("[hotkey] 注册失败 {accel}：{e}");
            first_failed.get_or_insert(accel);
        }
    }
    set_hotkey_register_error(app, first_failed);
    Ok(())
}

/// 一次热键动作。
///
/// `toggle-lock` 与 `next-deck` 的**权威动作在主进程**（改设置 / 换卡组），
/// 推送只是让悬浮层能就地给一句反馈；`toggle-panel` 纯粹是渲染层的显隐，主进程只转发。
fn run_hotkey(app: &AppHandle, payload: Option<OverlayHotkeyPayload>) -> Result<(), String> {
    let Some(payload) = payload else {
        // 整层开关
        crate::tray::toggle_overlay_enabled(app);
        return Ok(());
    };
    match payload.action {
        OverlayHotkeyAction::ToggleLock => crate::tray::toggle_click_through_lock(app),
        OverlayHotkeyAction::NextDeck => switch_to_next_deck(app)?,
        OverlayHotkeyAction::TogglePanel => {}
    }
    send_overlay_hotkey(app, payload);
    Ok(())
}

/// 切换到卡组库里的下一套（O5）；库为空时什么也不做。
fn switch_to_next_deck(app: &AppHandle) -> Result<(), String> {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return Err("上下文未装配".to_string());
    };
    // 卡组码取自卡组库（锁外：DeckLibrary 的读会碰磁盘缓存），导入仍进 Ctx 锁
    let codes: Vec<String> = ctx
        .stores()
        .with_deck_lib(|lib| lib.list().into_iter().map(|d| d.code).collect());
    let err = ctx.with(|c| {
        let current = c.tracker.deck_code();
        let code = policy::next_deck_code(&codes, current.as_deref())?;
        // W2-engine: hm_core::tracker::Tracker::import_deck
        c.tracker.import_deck(&code)
    });
    if let Some(e) = err {
        return Err(e);
    }
    crate::app::broadcast(app);
    Ok(())
}

/// 把热键事件推给悬浮层与独立面板（TS `sendOverlayHotkey`）。
///
/// 主窗不在收件人里：它自己有完整界面，用不着热键事件。
pub fn send_overlay_hotkey(app: &AppHandle, payload: OverlayHotkeyPayload) {
    use tauri::Emitter as _;
    let mut targets = vec![crate::windows::OVERLAY_LABEL.to_string()];
    targets.extend(policy::EXTRA_PANELS.iter().map(|p| p.label().to_string()));
    for label in targets {
        let Some(win) = app.get_webview_window(&label) else {
            continue;
        };
        if let Err(e) = win.emit(policy::OVERLAY_HOTKEY_CHANNEL, payload) {
            tracing::warn!("[hotkey] 推送失败 {label}：{e}");
        }
    }
}

/// 状态页透出（D4）：仅在值变化时广播，避免设置保存路径上的重复推送。
fn set_hotkey_register_error(app: &AppHandle, accel: Option<String>) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let changed = ctx.with(|c| {
        if c.hotkey_register_error == accel {
            return false;
        }
        c.hotkey_register_error = accel;
        true
    });
    if changed {
        crate::app::broadcast(app);
    }
}

#[cfg(test)]
mod tests {
    use super::parse_accelerator;
    use crate::policy::{overlay_hotkey_accel, OVERLAY_HOTKEY_BINDINGS};

    #[test]
    fn blank_accelerators_are_unconfigured() {
        assert_eq!(overlay_hotkey_accel(Some("   ")), "");
        assert_eq!(overlay_hotkey_accel(None), "");
        assert!(parse_accelerator("").is_none());
        assert!(parse_accelerator("   ").is_none());
    }

    /// settings.json 里的既有加速键串不用迁移：Tauri 与 Electron 用同一套语法。
    #[test]
    fn electron_style_accelerators_parse() {
        for accel in ["Alt+H", "Control+Shift+O", "CommandOrControl+Alt+L", "F8"] {
            assert!(
                parse_accelerator(accel).is_some(),
                "{accel} 解析不了，老用户的热键会失效"
            );
        }
    }

    #[test]
    fn broken_accelerator_does_not_take_the_group_down() {
        // 手改坏的设置值按「未配置」处理，注册流程继续跑完其余六个
        assert!(parse_accelerator("NotAKey+++").is_none());
        assert!(parse_accelerator("💥").is_none());
    }

    #[test]
    fn seven_hotkeys_total() {
        // 六个绑定 + 整层开关
        assert_eq!(OVERLAY_HOTKEY_BINDINGS.len() + 1, 7);
    }
}
