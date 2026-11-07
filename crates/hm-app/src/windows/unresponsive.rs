//! WebView2 已报告未响应后的恢复期；每个原生窗口一份状态、至多一个等待任务。

#[cfg(windows)]
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(windows)]
use tauri::{AppHandle, Manager as _, WebviewWindow};

#[cfg(windows)]
use crate::context::AppContext;

const GRACE: Duration = Duration::from_secs(30);
type Progress = Option<(u64, u64)>;

struct Episode {
    progress: Progress,
    deadline: Instant,
}

#[derive(Default)]
pub(super) struct Watch {
    destroyed: bool,
    timer_running: bool,
    episode: Option<Episode>,
}

#[derive(Debug, PartialEq)]
pub(super) enum Wake {
    Stop,
    Wait(Duration),
    Recover,
}

impl Watch {
    /// 相同进展的重复事件不推迟期限；上次事件后有 ACK / 新订阅，则是一次新的未响应。
    pub(super) fn begin(&mut self, progress: Progress, now: Instant) -> bool {
        if self.destroyed {
            return false;
        }
        if self.episode.as_ref().is_none_or(|e| e.progress != progress) {
            self.episode = Some(Episode {
                progress,
                deadline: now + GRACE,
            });
        }
        !std::mem::replace(&mut self.timer_running, true)
    }

    pub(super) fn wake(&mut self, progress: Progress, now: Instant) -> Wake {
        if self.destroyed
            || self
                .episode
                .as_ref()
                .is_none_or(|e| progress.is_some() && progress != e.progress)
        {
            self.episode = None;
            self.timer_running = false;
            return Wake::Stop;
        }
        let Some(episode) = &self.episode else {
            self.timer_running = false;
            return Wake::Stop;
        };
        if now < episode.deadline {
            return Wake::Wait(episode.deadline - now);
        }
        self.episode = None;
        self.timer_running = false;
        Wake::Recover
    }

    pub(super) fn destroy(&mut self) {
        self.destroyed = true;
        self.episode = None;
    }
}

/// Watch 与本次原生窗口挂载绑定；同 label 的后继窗口会得到自己的 Watch。
#[cfg(windows)]
pub(super) fn attach(win: &WebviewWindow) -> Arc<Mutex<Watch>> {
    let watch = Arc::new(Mutex::new(Watch::default()));
    let destroyed = watch.clone();
    win.on_window_event(move |event| {
        crate::supervise::guard_main("窗口无响应恢复生命周期", || {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                destroyed
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .destroy();
            }
        });
    });
    watch
}

#[cfg(windows)]
pub(super) fn reported(app: &AppHandle, label: &str, watch: &Arc<Mutex<Watch>>) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let progress = ctx.frame_channels().renderer_progress(label);
    if !watch
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .begin(progress, Instant::now())
    {
        return;
    }
    let app = app.clone();
    let label = label.to_owned();
    let watch = watch.clone();
    tauri::async_runtime::spawn(async move {
        let mut wait = GRACE;
        loop {
            tokio::time::sleep(wait).await;
            let handle = app.clone();
            let label = label.clone();
            let watched = watch.clone();
            let (send, receive) = tokio::sync::oneshot::channel();
            // 与 Destroyed / ProcessFailed 串行派发，避免到期检查后窗口已经被替换。
            if app
                .run_on_main_thread(move || {
                    let next = crate::supervise::guard_main("未响应恢复", || {
                        let Some(ctx) = handle.try_state::<AppContext>() else {
                            return Wake::Stop;
                        };
                        if ctx.with(|c| c.is_quitting)
                            || handle.get_webview_window(&label).is_none()
                        {
                            watched.lock().unwrap_or_else(|p| p.into_inner()).destroy();
                            return Wake::Stop;
                        }
                        let progress = ctx.frame_channels().renderer_progress(&label);
                        let next = watched
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .wake(progress, Instant::now());
                        if next == Wake::Recover {
                            tracing::error!(
                                "[process] {label} 持续未响应 30 s 且没有有效确认，按渲染失败恢复"
                            );
                            if label == hm_domain::labels::MAIN_LABEL {
                                super::main_rebuild::recover(&handle, progress);
                            } else {
                                super::apply_render_failure(
                                &handle,
                                &label,
                                hm_domain::policy::RenderProcessFailure {
                                    kind: hm_domain::policy::process_failed_kind::RENDER_PROCESS_EXITED,
                                    reason: None,
                                    exit_code: None,
                                },
                                );
                            }
                        }
                        next
                    });
                    let _ = send.send(next);
                })
                .is_err()
            {
                watch.lock().unwrap_or_else(|p| p.into_inner()).destroy();
                break;
            }
            match receive.await {
                Ok(Some(Wake::Wait(remaining))) => wait = remaining,
                _ => break,
            }
        }
    });
}
