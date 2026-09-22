//! 悬浮层 → 主窗的三条桥（TS `registerOverlayBridgeIpc`，§6.1 工具 1/3、§6.13）。
//!
//! 全部是**无自由文本**的窄接口：深链只收页签 + id，提示只收状态 + i18n 键。
//! 这三条是 W1-shell 的完整实现，没有 W2 占位。

use serde_json::Value;
use tauri::{AppHandle, State, Window};

use crate::context::AppContext;
use crate::guard;
use crate::ipc::{reply, validate};

/// 教练提示的展示次数上限（§7.5）。
pub const OVERLAY_HINTS_MAX: i64 = 9;

/// 通道 `focus-main`：把主窗拉到前台并跳到某页签 / 锚点。
#[tauri::command]
pub fn focus_main(app: AppHandle, window: Window, target: Option<Value>) -> Value {
    guard!(window, "focus-main");
    let Some(parsed) = validate::parse_focus_main_target(target.as_ref()) else {
        return reply::invalid();
    };
    crate::windows::show_main_window(&app);
    let Some(main) = super::core::main_window(&app) else {
        return reply::unavailable();
    };
    if let Err(e) = crate::app::emit_to_window(&app, main.label(), "focus-main", &parsed) {
        tracing::warn!("[bridge] focus-main 推送失败：{e}");
        return reply::unavailable();
    }
    reply::ok()
}

/// 通道 `overlay-hint-shown`：教练提示已展示一次。
///
/// 悬浮层**不直写** `overlayHintsSeen`（它不在写入白名单里），只发这条无参命令，
/// 由主进程自增并落盘，上限 9。
#[tauri::command]
pub fn overlay_hint_shown(app: AppHandle, window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "overlay-hint-shown");
    let seen = ctx.with(|c| {
        c.settings
            .get("overlayHintsSeen")
            .and_then(Value::as_i64)
            .unwrap_or(0)
    });
    if seen >= OVERLAY_HINTS_MAX {
        return reply::ok();
    }
    let mut patch = serde_json::Map::new();
    patch.insert(
        "overlayHintsSeen".to_string(),
        Value::from((seen + 1).min(OVERLAY_HINTS_MAX)),
    );
    if let Err(e) = ctx.with(|c| c.settings.set(&patch)) {
        tracing::warn!("[overlay] 提示计数落盘失败：{e}");
        return reply::write();
    }
    crate::app::broadcast(&app);
    reply::ok()
}

/// 通道 `overlay-notify`：悬浮层让主窗弹一句次要提示（锁定穿透 toast 等）。
#[tauri::command]
pub fn overlay_notify(app: AppHandle, window: Window, notice: Option<Value>) -> Value {
    guard!(window, "overlay-notify");
    let Some(parsed) = validate::parse_overlay_notice(notice.as_ref()) else {
        return reply::invalid();
    };
    let Some(main) = super::core::main_window(&app) else {
        return reply::unavailable();
    };
    if let Err(e) = crate::app::emit_to_window(&app, main.label(), "overlay-notify", &parsed) {
        tracing::warn!("[bridge] overlay-notify 推送失败：{e}");
        return reply::unavailable();
    }
    reply::ok()
}
