//! 悬浮层 → 主窗的三条桥（TS `registerOverlayBridgeIpc`，§6.1 工具 1/3、§6.13）。
//!
//! 全部是**无自由文本**的窄接口：深链只收页签 + id，提示只收状态 + i18n 键。
//! 这三条是完整实现，没有占位。
//!
//! WASM 批 0 ①（w0-typed-b）：三条的回包都是 `{ ok, error }` 信封，类型化为契约 `IpcResult`
//! （`hm_contract::ipc`，线上字节不变）。

// 命令返回 `Result<_, ()>`：失败一律走回包里的 `{ ok: false, error }`，`Err` 只在阻塞体 panic 时出现。
#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use hm_contract::ipc::{events, IpcErrorCode, IpcResult};
use hm_domain::ipc_validate as validate;
use serde_json::Value;
use tauri::{AppHandle, Manager as _, State, Window};

use crate::context::AppContext;

/// 教练提示的展示次数上限（§7.5）。
pub const OVERLAY_HINTS_MAX: i64 = 9;

/// 通道 `focus-main`：把主窗拉到前台并跳到某页签 / 锚点。
#[tauri::command]
pub async fn focus_main(
    app: AppHandle,
    window: Window,
    target: Option<Value>,
) -> Result<IpcResult, ()> {
    crate::ipc::blocking(app, move |app| focus_main_blocking(app, window, target)).await
}

fn focus_main_blocking(app: AppHandle, window: Window, target: Option<Value>) -> IpcResult {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "focus-main") {
        return denied;
    }
    let Some(parsed) = validate::parse_focus_main_target(target.as_ref()) else {
        return IpcResult::failure(IpcErrorCode::Invalid);
    };
    crate::windows::show_main_window(&app);
    let Some(main) = super::core::main_window(&app) else {
        return IpcResult::failure(IpcErrorCode::Unavailable);
    };
    if let Err(e) = crate::bus::emit_to_window(&app, main.label(), events::FOCUS_MAIN, &parsed) {
        tracing::warn!("[bridge] focus-main 推送失败：{e}");
        return IpcResult::failure(IpcErrorCode::Unavailable);
    }
    IpcResult::success()
}

/// 通道 `overlay-hint-shown`：教练提示已展示一次。
///
/// 悬浮层**不直写** `overlayHintsSeen`（它不在写入白名单里），只发这条无参命令，
/// 由主进程自增并落盘，上限 9。
#[tauri::command]
pub async fn overlay_hint_shown(app: AppHandle, window: Window) -> Result<IpcResult, ()> {
    crate::ipc::blocking(app, move |app| {
        overlay_hint_shown_blocking(app.clone(), window, app.state::<AppContext>())
    })
    .await
}

fn overlay_hint_shown_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
) -> IpcResult {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "overlay-hint-shown") {
        return denied;
    }
    let (out, changed) = record_overlay_hint_shown(&ctx);
    if changed {
        crate::bus::broadcast(&app);
    }
    out
}

/// `overlay-hint-shown` 的业务体：计数 +1（上限 9）并落盘。返回 `(回复, 是否改了)`。
///
/// 读-改-写两次进出 `Ctx`：必须在 [`AppContext::settings_serial`] 下做（AR-01），否则两条
/// 并发的调用读到同一个旧值，丢一次计数。
pub(crate) fn record_overlay_hint_shown(ctx: &AppContext) -> (IpcResult, bool) {
    let _serial = ctx.settings_serial();
    let seen = ctx.read_settings(|c| {
        c.settings
            .get("overlayHintsSeen")
            .and_then(Value::as_i64)
            .unwrap_or(0)
    });
    if seen >= OVERLAY_HINTS_MAX {
        return (IpcResult::success(), false);
    }
    let mut patch = serde_json::Map::new();
    patch.insert(
        "overlayHintsSeen".to_string(),
        Value::from((seen + 1).min(OVERLAY_HINTS_MAX)),
    );
    if let Err(e) = ctx.write_settings(&patch) {
        tracing::warn!("[overlay] 提示计数落盘失败：{e}");
        return (IpcResult::failure(IpcErrorCode::Write), false);
    }
    (IpcResult::success(), true)
}

/// 通道 `overlay-notify`：悬浮层让主窗弹一句次要提示（锁定穿透 toast 等）。
#[tauri::command]
pub async fn overlay_notify(
    app: AppHandle,
    window: Window,
    notice: Option<Value>,
) -> Result<IpcResult, ()> {
    crate::ipc::blocking(app, move |app| overlay_notify_blocking(app, window, notice)).await
}

fn overlay_notify_blocking(app: AppHandle, window: Window, notice: Option<Value>) -> IpcResult {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "overlay-notify") {
        return denied;
    }
    let Some(parsed) = validate::parse_overlay_notice(notice.as_ref()) else {
        return IpcResult::failure(IpcErrorCode::Invalid);
    };
    let Some(main) = super::core::main_window(&app) else {
        return IpcResult::failure(IpcErrorCode::Unavailable);
    };
    if let Err(e) = crate::bus::emit_to_window(&app, main.label(), events::OVERLAY_NOTIFY, &parsed)
    {
        tracing::warn!("[bridge] overlay-notify 推送失败：{e}");
        return IpcResult::failure(IpcErrorCode::Unavailable);
    }
    IpcResult::success()
}

#[cfg(test)]
mod tests {
    use super::record_overlay_hint_shown;
    use crate::context::{AppContext, AppPaths, I18n};
    use crate::secrets::FileStore;
    use crate::settings::SettingsStore;

    fn ctx(dir: &std::path::Path) -> AppContext {
        let paths = AppPaths::from_user_data(dir.to_path_buf(), dir.join("locales"));
        let settings = SettingsStore::load(
            paths.settings_file.clone(),
            Box::new(FileStore::in_dir(dir)),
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
            let seen = ctx.read_settings(|c| {
                c.settings
                    .get("overlayHintsSeen")
                    .and_then(serde_json::Value::as_i64)
            });
            assert_eq!(seen, Some(8), "第 {round} 轮丢了计数");
        }
    }

    /// 三条桥命令的回包（`IpcResult`）逐字节对上手写 JSON，并能读回。
    /// `overlay-hint-shown` 走真实业务体：计到上限前 `{ ok: true, error: null }` 且落盘，到上限后同形不再改。
    #[test]
    fn bridge_replies_match_the_hand_built_json() {
        use hm_contract::ipc::{IpcErrorCode, IpcResult};
        const OK: &str = r#"{"ok":true,"error":null}"#;

        let dir = tempfile::tempdir().expect("临时目录");
        let ctx = ctx(dir.path());
        for n in 1..=super::OVERLAY_HINTS_MAX {
            let (out, changed) = record_overlay_hint_shown(&ctx);
            assert!(changed, "第 {n} 次应计数");
            assert_eq!(wire(&out), OK);
        }
        let (out, changed) = record_overlay_hint_shown(&ctx);
        assert!(!changed, "到上限后不再改");
        assert_eq!(wire(&out), OK);

        // focus-main / overlay-notify 的各出口（命令体绑死 AppHandle，这里核构造出的形状）
        for (typed, bytes) in [
            (IpcResult::success(), OK),
            (
                IpcResult::failure(IpcErrorCode::Invalid),
                r#"{"ok":false,"error":"invalid"}"#,
            ),
            (
                IpcResult::failure(IpcErrorCode::Unavailable),
                r#"{"ok":false,"error":"unavailable"}"#,
            ),
            (
                IpcResult::failure(IpcErrorCode::Write),
                r#"{"ok":false,"error":"write"}"#,
            ),
            (
                IpcResult::failure(IpcErrorCode::Forbidden),
                r#"{"ok":false,"error":"forbidden"}"#,
            ),
        ] {
            assert_eq!(wire(&typed), bytes);
            let back: IpcResult = serde_json::from_str(bytes).expect("读回");
            assert_eq!(back, typed);
        }
    }

    /// 线上字节（Tauri 回包即 `serde_json::to_string` 的结果）。
    fn wire<T: serde::Serialize>(x: &T) -> String {
        serde_json::to_string(x).expect("序列化")
    }
}
