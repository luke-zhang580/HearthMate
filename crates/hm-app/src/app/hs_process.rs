//! 炉石进程：进程探测节拍、窗口句柄、日志 / 安装目录 / 客户端配置的刷新。

use super::*;

/// 跟窗线程记下的炉石窗口句柄（炉石在跑、窗口在时才给，免得闪到一个已被系统回收的句柄）。
pub(super) fn hs_window_handle(c: &ShellState) -> Option<isize> {
    if !c.hs_process_running {
        return None;
    }
    c.hs_window
        .as_ref()
        .filter(|w| w.present)
        .and_then(|w| w.hwnd)
        .and_then(|h| isize::try_from(h).ok())
}

/// 炉石进程探测循环。
///
/// **独立循环，2 s 一拍，不受 `memoryReaderEnabled` 门控**。旧实现 8 s 一拍且取
/// 跟窗帧的 `present`，而跟窗被内存读取开关门控 → 关掉内存读取后 `processRunning` 恒假：
/// OBS 永不开录、状态页显示炉石未运行。现在自己探 pid（阻塞调用进 `spawn_blocking`），
/// 结果同时写进 `Ctx::hs_pid` 给跟窗采样复用。跟窗同样不受门控，探 pid 只用进程快照与
/// 窗口枚举、不打开游戏进程（[`crate::memory::hearthstone_pid`]）。
///
/// 其它平台不跟进程走（[`crate::hs_path::hs_process_running_from_probe`]），
/// 循环仍在但恒判「在跑」，免得 Linux 开发宿主上悬浮层被 `hideWhenHsExited` 吞掉。
pub fn spawn_hs_process_check(app: &AppHandle) {
    use crate::supervise::{LoopId, Tick};
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_millis(
            crate::hs_path::HS_PROCESS_CHECK_MS,
        ));
        // 休眠唤醒 / 退避后不补拍（C6）：连探一串进程快照只会得到同一个结论
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let Some(ctx) = handle.try_state::<AppContext>() else {
                continue;
            };
            if ctx.with(|c| c.is_quitting) {
                return;
            }
            // 每拍隔离 panic
            let tick = ctx
                .supervisor()
                .tick_async(
                    LoopId::ProcessCheck,
                    crate::logging::now_ms,
                    hs_process_check_tick(&handle),
                )
                .await;
            if let Tick::Panicked { backoff_ms } = tick {
                broadcast(&handle);
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
            }
        }
    });
}

/// 进程探测的一拍。
pub(super) async fn hs_process_check_tick(handle: &AppHandle) {
    let Some(ctx) = handle.try_state::<AppContext>() else {
        return;
    };
    // 同一个 pid 的创建时间不会变：命中上一拍的就不再开进程句柄
    let known = ctx.with(|c| c.onboard.hs_launch);
    let probe = tauri::async_runtime::spawn_blocking(move || probe_hs_launch(known)).await;
    let detection_error = probe.is_err();
    let (pid, created_ms) = probe.ok().unwrap_or((None, None));
    let running =
        crate::hs_path::hs_process_running_from_probe(hm_domain::policy::Platform::current(), pid);
    let smoke = ctx.smoke();
    let (mut should_broadcast, exited) = ctx.with(|c| {
        let exited = c.onboard.hs_launch.pid.is_some() && pid.is_none();
        let mut changed = note_hs_process_probe(c, pid, running, detection_error);
        changed |= note_hs_launch(c, pid, created_ms);
        (changed, exited)
    });
    // 文件 IO（log.config 读改写、Logs 目录探测、安装目录候选与 product.db）与跨线程窗口 getter
    // 整体进阻塞池：断开的映射网络盘上 `exists` 可同步阻塞数十秒，不能占住与穿透轮询 /
    // 集成共用的 tokio 工作线程。阻塞池里的 panic 原样续抛，交给外层 `tick_async` 记账重启。
    // `hs_process_io_tick` 要阻塞池凭证作入参：在这个 async 拍体里直接调编译不过
    let io_handle = handle.clone();
    match crate::blocking::spawn(move |pool| hs_process_io_tick(&io_handle, exited, smoke, pool))
        .await
    {
        Ok(changed) => should_broadcast |= changed,
        Err(tauri::Error::JoinError(e)) if e.is_panic() => {
            std::panic::resume_unwind(e.into_panic())
        }
        Err(e) => tracing::warn!("[hs-process] 探测 IO 未完成：{e}"),
    }
    if should_broadcast {
        crate::clipboard::sync_clipboard_watch(handle);
        broadcast(handle);
    }
}

/// 进程探测一拍里的文件 IO 与显示器轮询（阻塞池里）；返回是否该广播。
pub(super) fn hs_process_io_tick(
    handle: &AppHandle,
    exited: bool,
    smoke: bool,
    pool: crate::blocking::OnBlockingPool,
) -> bool {
    let Some(ctx) = handle.try_state::<AppContext>() else {
        return false;
    };
    process_io_steps(
        exited,
        &TauriProcessIo {
            handle,
            ctx: &ctx,
            smoke,
            _pool: pool,
        },
    )
}

/// 进程探测一拍里阻塞池那一半的五步（A10：生产接 [`TauriProcessIo`]，接线测试接记录型替身）。
pub(crate) trait ProcessIoEffects {
    /// 炉石刚退出：重跑 `log.config` 自检并落账，返回结论是否变了。
    fn rerun_log_config(&self) -> bool;
    /// 静默重探 Logs 目录，返回是否变了。
    fn refresh_logs(&self) -> bool;
    /// 重算安装目录，返回目录或 F2-05 拒绝原因是否变了。
    fn refresh_install_dir(&self) -> bool;
    /// 安装目录 `client.config` 的日志大小上限（[`refresh_client_config`]），返回状态页那一行是否变了。
    fn sync_client_config(&self, force: bool) -> bool;
    /// 显示器增删 / 缩放变化时重新贴合窗口。
    fn refit_on_display_change(&self);
}

/// [`hs_process_io_tick`] 的可测主体；返回是否该广播。
pub(crate) fn process_io_steps(exited: bool, fx: &impl ProcessIoEffects) -> bool {
    let mut should_broadcast = false;
    // 炉石退出时会重写 log.config：刚退出就重跑一遍自检，下次启动前把配置补回来
    if exited {
        should_broadcast |= fx.rerun_log_config();
    }
    should_broadcast |= fx.refresh_logs();
    // 安装目录：命中给长缓存，未命中按 2 的幂退避（M5）；目录或 F2-05 拒绝原因变了要推帧
    // （炉石没开时跟窗 / 内存读取 / watcher 都不广播，不在这里推就到不了设置页）
    should_broadcast |= fx.refresh_install_dir();
    // client.config 跟着刚算出的安装目录走：目录第一次知道或换了就写；炉石刚退出时与 log.config 自检一起重做
    should_broadcast |= fx.sync_client_config(exited);
    // 显示器增删 / 缩放变化：Tauri 没有 screen 事件，随这一拍轮询
    fx.refit_on_display_change();
    should_broadcast
}

impl ProcessIoEffects for TauriProcessIo<'_> {
    fn rerun_log_config(&self) -> bool {
        // 读改写在 `Ctx` 锁外，结论回锁落账
        let log_config = crate::log_config::run_hs_log_config(self.smoke);
        let now = crate::logging::now_ms();
        self.ctx.with(|c| {
            let before = (c.log_config_changed, c.log_config_error.clone());
            crate::context::apply_hs_log_config(c, log_config, now);
            before != (c.log_config_changed, c.log_config_error.clone())
        })
    }

    fn refresh_logs(&self) -> bool {
        refresh_hs_logs_silent(self.ctx)
    }

    fn refresh_install_dir(&self) -> bool {
        refresh_hs_install_dir(self.handle)
    }

    fn sync_client_config(&self, force: bool) -> bool {
        refresh_client_config(self.ctx, self.smoke, force)
    }

    fn refit_on_display_change(&self) {
        if crate::windows::refit_on_display_change(self.handle) {
            crate::tray::sync_tray_icon_scale(self.handle);
        }
    }
}

/// 进程探测一拍的结果写进 `Ctx`，返回是否该广播（TS `checkHsProcess` 的回调体）。
pub(crate) fn note_hs_process_probe(
    c: &mut ShellState,
    pid: Option<u32>,
    running: bool,
    detection_error: bool,
) -> bool {
    let changed = crate::hs_path::hs_process_state_should_broadcast(
        running,
        c.hs_process_running,
        c.hs_process_detection_error,
    ) || detection_error != c.hs_process_detection_error;
    // 炉石刚退出：置 OBS「等新对局」闩；解闩在 OBS 那一拍
    c.obs_awaiting_fresh_game_state = crate::integrations::obs::obs_awaiting_fresh_after_probe(
        c.obs_awaiting_fresh_game_state,
        c.hs_process_running,
        running,
    );
    c.hs_pid = pid;
    c.hs_process_running = running;
    c.hs_process_detection_error = detection_error;
    changed
}

/// 探一次炉石 pid 与进程创建时间；pid 与上一拍相同且已知创建时间时直接复用（阻塞调用）。
pub(crate) fn probe_hs_launch(
    known: hm_domain::log_config_text::HsLaunch,
) -> (Option<u32>, Option<i64>) {
    let pid = crate::memory::hearthstone_pid();
    let created = match pid {
        Some(p) if known.pid == Some(p) && known.created_ms.is_some() => known.created_ms,
        Some(p) => hm_memory::proc::process_created_ms(p),
        None => None,
    };
    (pid, created)
}

/// 进程探测一拍对首启诊断的影响：刷新炉石快照、重算「需要重启」，返回它是否翻转。
pub(crate) fn note_hs_launch(
    c: &mut ShellState,
    pid: Option<u32>,
    created_ms: Option<i64>,
) -> bool {
    c.onboard.hs_launch = hm_domain::log_config_text::HsLaunch {
        probed: true,
        pid,
        created_ms: pid.and(created_ms),
    };
    if c.log_config_error.is_some() {
        return false;
    }
    let pending = hm_domain::log_config_text::log_config_restart_pending(
        c.onboard.log_config_write.as_ref(),
        &c.onboard.hs_launch,
    );
    let flipped = pending != c.log_config_changed;
    c.log_config_changed = pending;
    flipped
}

/// 「炉石在跑却没有对局日志」一拍：文件探测在锁外做，返回结论是否翻转。
pub(super) fn refresh_hs_logs_silent(ctx: &AppContext) -> bool {
    let (hs, blocked, logs_dir) = ctx.with(|c| {
        let logs_dir = crate::hs_path::resolve_hs_logs_dir(
            c.watcher_logs_dir.as_deref(),
            &c.hs_install_dir,
            |p| std::path::Path::new(p).is_dir(),
        );
        (
            c.onboard.hs_launch,
            c.log_config_changed || c.log_config_error.is_some(),
            logs_dir,
        )
    });
    let now = crate::logging::now_ms();
    // 「需要重启」已经在说同一件事；配置写失败另有一行：这两种情况不再叠一条
    let silent = !blocked
        && hs.created_ms.is_some_and(|c| {
            now.saturating_sub(c) >= hm_domain::log_config_text::HS_LOGS_SILENT_GRACE_MS
        })
        && hm_domain::log_config_text::hs_logs_silent(
            &hs,
            now,
            crate::log_config::probe_session_logs(&logs_dir),
        );
    ctx.with(|c| {
        let flipped = c.onboard.hs_logs_silent != silent;
        c.onboard.hs_logs_silent = silent;
        flipped
    })
}

/// 按缓存节奏重解析安装目录。
///
/// 返回安装目录或 F2-05 拒绝原因是否变了：变了调用方要广播。
pub(crate) fn refresh_hs_install_dir(app: &AppHandle) -> bool {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return false;
    };
    refresh_hs_install_dir_in(&ctx)
}

/// [`refresh_hs_install_dir`] 的本体：只要上下文（单测直接驱动）。
pub(crate) fn refresh_hs_install_dir_in(ctx: &AppContext) -> bool {
    // 进程探测 2 s 一拍已拿到的 pid：候选与 product.db 都落空时反查映像路径
    let custom = ctx.read_settings(|c| c.settings.text("hsPath").to_string());
    let pid = ctx.with(|c| c.hs_pid);
    let now = crate::logging::now_ms();
    // 缓存住在上下文里（原函数内 static）。上一拍在持锁探测时 panic 过（监督器已重启循环）：
    // 恢复并整份重置缓存再算（旧实现 `lock() else return false`，此后整会话不再重算）
    let (mut cache, poisoned) = crate::supervise::lock_recover(&ctx.runtime().hs_dir_cache);
    if poisoned {
        tracing::warn!("[hs-path] 安装目录缓存锁曾被 panic 毒化：已恢复并重置缓存");
        *cache = crate::hs_path::HsDirCache::default();
    }
    if cache.fresh_for_pid(&custom, now, pid) {
        return false;
    }
    cache.probed_pid = pid;
    let exists = |p: &str| std::path::Path::new(p).exists();
    // 自定义路径先过一遍解析：上一级 / 选中 exe 自动纠正，不合格记下原因给设置页，
    // 不再静默跳过、只剩一句「未找到」
    let (custom_dir, reject) = match crate::hs_path::resolve_custom_hs_path(&custom, &exists) {
        Ok(dir) => (dir, None),
        Err(r) => (None, Some(r)),
    };
    // 静态候选只探本地固定盘（空读卡器 / 断开的网络盘上 `exists` 会弹框或阻塞数十秒）
    let candidates = crate::hs_path::hs_install_candidates_on_drives(
        custom_dir.as_deref(),
        crate::hs_path::probe_safe_drives(),
    );
    let dir = crate::hs_path::pick_hs_install_dir(
        &candidates,
        &exists,
        &|| crate::hs_path::detect_hs_install_dirs(std::env::var("PROGRAMDATA").ok().as_deref()),
        &|| pid.and_then(crate::hs_path::process_image_path),
    );
    cache.record(&custom, dir.clone(), now);
    ctx.with(|c| {
        let changed = c.hs_install_dir != dir || c.onboard.hs_path_reject != reject;
        c.hs_install_dir = dir;
        c.onboard.hs_path_reject = reject;
        changed
    })
}

/// 安装目录 `client.config` 的日志大小上限：读改写在 `Ctx` 锁外，结论回锁落账；返回状态页那一行是否变了。
///
/// 不强制时只在安装目录与上次做过的不同（第一次知道、换了目录、又不知道了）时做，失败不会每拍重试；
/// `force`（炉石刚退出、`recheck-log-config`）照做一遍，与 `log.config` 自检的重试时机一致。
pub(crate) fn refresh_client_config(ctx: &AppContext, smoke: bool, force: bool) -> bool {
    let (dir, done) = ctx.with(|c| {
        (
            c.hs_install_dir.clone(),
            c.onboard.client_config_dir.clone(),
        )
    });
    if !force && dir == done {
        return false;
    }
    let run = crate::log_config::run_client_config(smoke, &dir);
    ctx.with(|c| crate::context::apply_client_config(c, run))
}
