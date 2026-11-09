//! 持续未响应的主窗不能靠排队 reload 解开同步脚本；释放旧 WebView 后按原配置重建。

use std::time::Duration;

use tauri::{AppHandle, Manager as _, WebviewWindow};

use crate::context::AppContext;
use hm_domain::policy::{RenderFailurePlan, RenderProcessFailure};

use super::WindowError;
use hm_domain::labels::MAIN_LABEL;

#[derive(Debug, Clone, Copy)]
struct Presentation {
    visible: bool,
    focused: bool,
    minimized: bool,
    maximized: bool,
    fullscreen: bool,
}

impl Presentation {
    fn capture(window: &WebviewWindow) -> Self {
        Self {
            visible: window.is_visible().unwrap_or(false),
            focused: window.is_focused().unwrap_or(false),
            minimized: window.is_minimized().unwrap_or(false),
            maximized: window.is_maximized().unwrap_or(false),
            fullscreen: window.is_fullscreen().unwrap_or(false),
        }
    }

    fn restore(self, window: &WebviewWindow) {
        use crate::logging::ResultExt as _;
        if self.maximized {
            window.maximize().warn_err("[windows] 重建后恢复主窗最大化");
        }
        if self.fullscreen {
            window
                .set_fullscreen(true)
                .warn_err("[windows] 重建后恢复主窗全屏");
        }
        if self.visible {
            window.show().warn_err("[windows] 重建后显示主窗");
        }
        if self.minimized {
            window.minimize().warn_err("[windows] 重建后恢复主窗最小化");
        } else if self.focused {
            window.set_focus().warn_err("[windows] 重建后聚焦主窗");
        }
    }
}

pub(super) fn recover(app: &AppHandle, progress: Option<(u64, u64)>) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    if !ctx.runtime().claim_main_rebuild() {
        return;
    }
    let quitting = ctx.with(|c| c.is_quitting);
    // 与崩溃、导航失败共用原来的主窗恢复额度，不为未响应另开无限重试。
    let plan = hm_domain::policy::render_failure_plan(
        MAIN_LABEL,
        &RenderProcessFailure {
            kind: hm_domain::policy::process_failed_kind::RENDER_PROCESS_EXITED,
            reason: None,
            exit_code: None,
        },
        quitting,
        &mut ctx.recovery(),
        hm_data::clock::system_now_ms(),
    );
    if let RenderFailurePlan::ReloadMain(delay) = plan {
        tracing::warn!("[windows] 主窗持续未响应，{delay} ms 后销毁并重建 WebView");
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            if let Some(ctx) = app.try_state::<AppContext>() {
                ctx.recovery().fire_main_reload();
            }
            let (send, receive) = tokio::sync::oneshot::channel();
            let handle = app.clone();
            if app
                .run_on_main_thread(move || {
                    let result = crate::supervise::guard_main("主窗恢复销毁", || {
                        begin_destroy(&handle, progress)
                    });
                    let _ = send.send(result);
                })
                .is_err()
            {
                fail(&app, "无法派发销毁");
                return;
            }
            let presentation = match receive.await {
                Ok(Some(Ok(Some(presentation)))) => presentation,
                Ok(Some(Ok(None))) => {
                    finish(&app);
                    return;
                }
                other => {
                    tracing::error!("[windows] 主窗恢复销毁失败：{other:?}");
                    fail(&app, "无法销毁旧窗口");
                    return;
                }
            };
            // destroy 只排事件；等原窗口从 Tauri 管理表摘除，再使用相同 label 建窗。
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            while app.get_webview_window(MAIN_LABEL).is_some() {
                if tokio::time::Instant::now() >= deadline {
                    fail(&app, "等待旧窗口销毁超时");
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let handle = app.clone();
            if app
                .run_on_main_thread(move || {
                    let result = crate::supervise::guard_main("主窗恢复补建", || {
                        recreate(&handle, presentation)
                    });
                    finish(&handle);
                    match result {
                        Some(Ok(())) => {}
                        Some(Err(error)) => {
                            tracing::error!("[windows] 主窗补建失败：{error}");
                            fail(&handle, "补建失败");
                        }
                        None => fail(&handle, "补建异常"),
                    }
                })
                .is_err()
            {
                fail(&app, "无法派发补建");
            }
        });
    } else {
        finish(app);
        if plan == (RenderFailurePlan::Storm { announce: true }) {
            super::announce_main_render_failure(app);
        }
    }
}

fn begin_destroy(
    app: &AppHandle,
    progress: Option<(u64, u64)>,
) -> Result<Option<Presentation>, WindowError> {
    let ctx = app
        .try_state::<AppContext>()
        .ok_or(WindowError::NoContext)?;
    if ctx.with(|c| c.is_quitting) || ctx.frame_channels().renderer_progress(MAIN_LABEL) != progress
    {
        return Ok(None);
    }
    let window = super::main_window(app).ok_or(WindowError::MainMissing)?;
    let presentation = Presentation::capture(&window);
    if super::record_main_bounds(app) {
        crate::bus::schedule_settings_flush(app);
    }
    ctx.runtime().begin_main_rebuild();
    window.destroy()?;
    Ok(Some(presentation))
}

fn recreate(app: &AppHandle, presentation: Presentation) -> Result<(), WindowError> {
    let ctx = app
        .try_state::<AppContext>()
        .ok_or(WindowError::NoContext)?;
    if ctx.with(|c| c.is_quitting) {
        return Ok(());
    }
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == MAIN_LABEL)
        .ok_or(WindowError::MainConfigMissing)?;
    let window = tauri::WebviewWindowBuilder::from_config(app, config)?
        .focused(presentation.focused)
        .build()?;
    super::attach_main_window(app);
    super::place_main_window(app);
    *crate::supervise::lock_recover(&super::MAIN_TITLE_THEME).0 = super::TitleThemeGate::default();
    super::sync_main_title_theme(app, &ctx);
    presentation.restore(&window);
    // 主窗几何已合并进设置；其它窗口继续存活，也要收到更新后的设置分片。
    crate::bus::broadcast(app);
    tracing::info!("[windows] 主窗 WebView 重建完成，等待新页面就绪");
    Ok(())
}

fn finish(app: &AppHandle) {
    if let Some(ctx) = app.try_state::<AppContext>() {
        ctx.runtime().finish_main_rebuild();
    }
}

fn fail(app: &AppHandle, reason: &str) {
    finish(app);
    tracing::error!("[windows] 主窗未响应恢复失败：{reason}");
    super::announce_main_render_failure(app);
}
