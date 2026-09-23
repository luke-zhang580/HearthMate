//! 悬浮层 → 主窗的三条桥（TS `registerOverlayBridgeIpc`，§6.1 工具 1/3、§6.13）。
//!
//! 全部是**无自由文本**的窄接口：深链只收页签 + id，提示只收状态 + i18n 键。
//! 这三条是完整实现，没有占位。

// 命令返回 `Result<Value, ()>`：失败一律走 `reply::*` 的形状，`Err` 只在阻塞体 panic 时出现。
#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use serde_json::Value;
use tauri::{AppHandle, Manager as _, State, Window};

use crate::context::AppContext;
use crate::guard;
use crate::ipc::{reply, validate};

/// 教练提示的展示次数上限（§7.5）。
pub const OVERLAY_HINTS_MAX: i64 = 9;

/// 通道 `focus-main`：把主窗拉到前台并跳到某页签 / 锚点。
#[tauri::command]
pub async fn focus_main(
    app: AppHandle,
    window: Window,
    target: Option<Value>,
) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| focus_main_blocking(app, window, target)).await
}

fn focus_main_blocking(app: AppHandle, window: Window, target: Option<Value>) -> Value {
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
pub async fn overlay_hint_shown(app: AppHandle, window: Window) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        overlay_hint_shown_blocking(app.clone(), window, app.state::<AppContext>())
    })
    .await
}

fn overlay_hint_shown_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
) -> Value {
    guard!(window, "overlay-hint-shown");
    let (out, changed) = record_overlay_hint_shown(&ctx);
    if changed {
        crate::app::broadcast(&app);
    }
    out
}

/// `overlay-hint-shown` 的业务体：计数 +1（上限 9）并落盘。返回 `(回复, 是否改了)`。
///
/// 读-改-写两次进出 `Ctx`：必须在 [`AppContext::settings_serial`] 下做（AR-01），否则两条
/// 并发的调用读到同一个旧值，丢一次计数。
pub(crate) fn record_overlay_hint_shown(ctx: &AppContext) -> (Value, bool) {
    let _serial = ctx.settings_serial();
    let seen = ctx.with(|c| {
        c.settings
            .get("overlayHintsSeen")
            .and_then(Value::as_i64)
            .unwrap_or(0)
    });
    if seen >= OVERLAY_HINTS_MAX {
        return (reply::ok(), false);
    }
    let mut patch = serde_json::Map::new();
    patch.insert(
        "overlayHintsSeen".to_string(),
        Value::from((seen + 1).min(OVERLAY_HINTS_MAX)),
    );
    if let Err(e) = ctx.with(|c| c.settings.set(&patch)) {
        tracing::warn!("[overlay] 提示计数落盘失败：{e}");
        return (reply::write(), false);
    }
    (reply::ok(), true)
}

/// 通道 `overlay-notify`：悬浮层让主窗弹一句次要提示（锁定穿透 toast 等）。
#[tauri::command]
pub async fn overlay_notify(
    app: AppHandle,
    window: Window,
    notice: Option<Value>,
) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| overlay_notify_blocking(app, window, notice)).await
}

fn overlay_notify_blocking(app: AppHandle, window: Window, notice: Option<Value>) -> Value {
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

#[cfg(test)]
mod tests {
    use super::record_overlay_hint_shown;
    use crate::context::{AppContext, AppPaths, I18n};
    use crate::settings::{FileSecretStore, SettingsStore};

    fn ctx(dir: &std::path::Path) -> AppContext {
        let paths = AppPaths::from_user_data(dir.to_path_buf(), dir.join("locales"));
        let settings = SettingsStore::load(
            paths.settings_file.clone(),
            Box::new(FileSecretStore::new(dir)),
            0,
        );
        AppContext::new(
            paths,
            settings,
            I18n::default(),
            false,
            None,
            String::new(),
            crate::stores::test_stores(dir),
        )
    }

    /// AR-01：命令异步化后，两条并发的 `overlay-hint-shown` 不再被主线程隐式串行；
    /// 计数的读-改-写要靠命令级互斥，否则丢计数。8 条并发 × 10 轮，每轮都必须恰好 +8。
    #[test]
    fn concurrent_hint_bumps_do_not_lose_counts() {
        for round in 0..10 {
            let dir = tempfile::tempdir().expect("临时目录");
            let ctx = std::sync::Arc::new(ctx(dir.path()));
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
            let workers: Vec<_> = (0..8)
                .map(|_| {
                    let (ctx, barrier) =
                        (std::sync::Arc::clone(&ctx), std::sync::Arc::clone(&barrier));
                    std::thread::spawn(move || {
                        barrier.wait();
                        record_overlay_hint_shown(&ctx);
                    })
                })
                .collect();
            for w in workers {
                w.join().expect("线程");
            }
            let seen = ctx.with(|c| {
                c.settings
                    .get("overlayHintsSeen")
                    .and_then(serde_json::Value::as_i64)
            });
            assert_eq!(seen, Some(8), "第 {round} 轮丢了计数");
        }
    }
}
