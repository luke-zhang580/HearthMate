//! 退出：退出请求、第二实例、重启、退出前收尾的各步骤与 panic 兜底。

use super::*;

/// `RunEvent::ExitRequested`。
///
/// - 窗口全关（`code == None`）且托盘在、非退出中：拦下，驻留托盘；
/// - OBS 在跑且还没拦过：拦下、置退出中，锁外等 OBS 收尾（≤ 5.5 s）后清理并以原退出码重发退出；
/// - 其余直接清理（随后 Tauri 真正退出）。
///
/// 判定与三种去向的接线在 [`handle_exit_request`]（可测）；这里只把 Tauri 的 `ExitRequestApi`
/// 与真的清理 / OBS 收尾装成 [`ExitEffects`]。
pub fn on_exit_requested(app: &AppHandle, code: Option<i32>, api: &tauri::ExitRequestApi) {
    // 重启链逐段留痕（发起重启 → 事件循环收到退出请求 → 清理各步 → 清理完成）
    tracing::info!(
        "[shutdown] 事件循环收到退出请求（{}）",
        match code {
            Some(tauri::RESTART_EXIT_CODE) => "重启".to_string(),
            Some(c) => format!("退出码 {c}"),
            None => "窗口全关".to_string(),
        }
    );
    let Some(ctx) = app.try_state::<AppContext>() else {
        shutdown(app);
        return;
    };
    let obs_running = crate::integrations::host::obs_running(app);
    handle_exit_request(&ctx, code, obs_running, &TauriExit { app, api });
}

/// `ExitRequested` 三种去向的执行面。
///
/// 生产接 `ExitRequestApi` 与真的清理（`TauriExit`），接线测试接记录型替身——
/// 此前这段绑死 `AppHandle<Wry>` 与不可构造的 `ExitRequestApi`，三种去向回退了也没有测试会红。
pub trait ExitEffects {
    /// 拦下这次退出（`ExitRequestApi::prevent_exit`）。
    fn prevent_exit(&self);
    /// 直接清理（[`shutdown`]；随后 Tauri 真正退出）。
    fn shutdown(&self);
    /// 锁外等 OBS 收尾（≤ `OBS_SETTLE_QUIT_MS`）后清理，并以原退出码重发退出。
    fn settle_obs_then_exit(&self, code: Option<i32>);
}

/// 退出请求的判定 + 接线（[`on_exit_requested`] 的可测主体）；返回走了哪条路。
pub fn handle_exit_request(
    ctx: &AppContext,
    code: Option<i32>,
    obs_running: bool,
    fx: &impl ExitEffects,
) -> hm_domain::policy::ExitRequestPlan {
    use hm_domain::policy::ExitRequestPlan;
    let (has_tray, is_quitting) = ctx.with(|c| (c.tray_present, c.is_quitting));
    let plan = if code.is_none() && !is_quitting && ctx.runtime().main_rebuilding() {
        ExitRequestPlan::StayAliveForWindowRecovery
    } else {
        hm_domain::policy::exit_request_plan(hm_domain::policy::ExitRequestInput {
            all_windows_closed: code.is_none(),
            has_tray,
            is_quitting,
            obs_running,
            obs_settled: ctx.runtime().obs_quit_settled(),
            can_prevent: code != Some(tauri::RESTART_EXIT_CODE),
        })
    };
    match plan {
        ExitRequestPlan::StayAliveForWindowRecovery => {
            tracing::info!("[shutdown] 主窗恢复中，等待补建后继续运行");
            fx.prevent_exit();
        }
        ExitRequestPlan::StayAliveForTray => {
            tracing::info!("[shutdown] 窗口已全关，托盘驻留");
            fx.prevent_exit();
        }
        ExitRequestPlan::SettleObsThenExit => {
            if !ctx.runtime().claim_obs_quit_settle() {
                fx.shutdown();
                return plan;
            }
            fx.prevent_exit();
            ctx.with(|c| c.is_quitting = true);
            tracing::info!("[shutdown] 等 OBS 收尾后退出");
            fx.settle_obs_then_exit(code);
        }
        ExitRequestPlan::Shutdown => fx.shutdown(),
    }
    plan
}

/// 单实例插件的回调（第二个实例把参数转交过来并已自行退出）。
///
/// 常态把主窗拉到前台；本进程正在退出时（托盘「退出」后等 OBS 收尾 / 同步清理中）拉主窗没有意义——
/// 收尾完就没有任何实例在跑了，所以改为记下「收尾完重启一次」（`lib.rs` 的 `RunEvent::Exit` 分支
/// 在清理之后执行）。单实例互斥量在 `RunEvent::Exit` 里先由插件释放，重启出来的进程能拿到它。
pub fn on_second_instance(app: &AppHandle) {
    let plan = match app.try_state::<AppContext>() {
        Some(ctx) => note_second_instance(&ctx),
        None => hm_domain::policy::SecondInstancePlan::ShowMain,
    };
    if plan == hm_domain::policy::SecondInstancePlan::ShowMain {
        crate::windows::show_main_window(app);
    }
}

/// [`on_second_instance`] 的可测主体：按「是否正在退出」定去向；退出中记下「收尾完重启」。
pub(crate) fn note_second_instance(ctx: &AppContext) -> hm_domain::policy::SecondInstancePlan {
    let quitting = ctx.with(|c| c.is_quitting);
    let plan = hm_domain::policy::second_instance_plan(quitting, ctx.smoke());
    if plan == hm_domain::policy::SecondInstancePlan::RestartAfterExit {
        ctx.runtime().note_restart_after_exit();
        tracing::info!("[shutdown] 退出途中又被启动：收尾完重启一次");
    }
    plan
}

/// `RunEvent::Exit` 清理之后要不要重启一次（见 [`on_second_instance`]）。
#[must_use]
pub fn restart_after_exit_requested<R: tauri::Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<AppContext>()
        .is_some_and(|ctx| ctx.runtime().restart_after_exit())
}

impl ExitEffects for TauriExit<'_> {
    fn prevent_exit(&self) {
        self.api.prevent_exit();
    }

    fn shutdown(&self) {
        crate::app::shutdown(self.app);
    }

    fn settle_obs_then_exit(&self, code: Option<i32>) {
        let handle = self.app.clone();
        tauri::async_runtime::spawn(async move {
            settle_then_exit(
                code,
                crate::integrations::host::settle_obs(
                    &handle,
                    std::time::Duration::from_millis(crate::integrations::obs::OBS_SETTLE_QUIT_MS),
                ),
                || crate::app::shutdown(&handle),
                |code| handle.exit(code),
            )
            .await;
        });
    }
}

/// 等集成收尾后依次执行应用清理与退出请求，保留原退出码。
pub(super) async fn settle_then_exit(
    code: Option<i32>,
    settle: impl std::future::Future<Output = ()> + Send,
    cleanup: impl FnOnce(),
    exit: impl FnOnce(i32),
) {
    if let Err(payload) = crate::supervise::CatchUnwind::new(settle).await {
        note_shutdown_panic("OBS 异步收尾", payload.as_ref());
    }
    // 这条链运行在异步任务里，没有 RunEvent 的外层 guard；即使清理入口意外失败，
    // 也必须补发此前被 prevent_exit 拦住的退出请求。
    guard_shutdown_step("退出清理入口", cleanup);
    exit(code.unwrap_or(0));
}

/// 退出清理。只跑一次；每一步都兜底，不让一个失败挡住后面的。
pub fn shutdown(app: &AppHandle) {
    shutdown_steps(&TauriShutdown { app });
}

/// 退出清理的各步（A2-13 / A10：生产接 [`TauriShutdown`]，测试接记录型替身断言顺序）。
pub(crate) trait ShutdownEffects {
    /// 抢「只跑一次」的闸门；`false` = 已有人清理过。
    fn claim_shutdown(&self) -> bool;
    /// 置退出中、几何补丁落盘、取消补建、排空落库链、存储检查点。
    fn checkpoint_state(&self);
    /// 集成停机（OBS 的「我们开的才停」收尾在这一步里）。
    fn stop_integrations(&self);
    /// 面板几何先收齐再一次原子写并销毁独立面板。
    fn destroy_extra_windows(&self);
    /// 热键注销（投到主线程）。
    fn unregister_hotkeys(&self);
    /// 销毁托盘。
    fn destroy_tray(&self);
    /// 关滚动日志文件（[`crate::restart_guard::close_logger`]）。
    fn close_logger(&self);
    /// 记下清理走到的步骤（重启看门狗读）；替身缺省不记。
    fn note_stage(&self, _stage: crate::shutdown_stage::ShutdownStage) {}
}

/// [`shutdown`] 的可测主体。各阶段独立兜底，日志最后关，失败步骤与耗时先写入文件。
pub(crate) fn shutdown_steps(fx: &impl ShutdownEffects) {
    if !fx.claim_shutdown() {
        return;
    }
    use crate::shutdown_stage::ShutdownStage as S;
    let started = std::time::Instant::now();
    tracing::info!("[shutdown] 开始清理");
    // 每步开始前记步骤（看门狗据此判断卡在哪），结束记用时；某步卡住时日志停在上一步的用时行
    // 数组逐项求值，不用会短路的 && / all：前项失败仍须尝试所有后项。
    let steps = [
        shutdown_step(fx, S::Checkpoint, || fx.checkpoint_state()),
        shutdown_step(fx, S::Integrations, || fx.stop_integrations()),
        shutdown_step(fx, S::Panels, || fx.destroy_extra_windows()),
        shutdown_step(fx, S::Hotkeys, || fx.unregister_hotkeys()),
        shutdown_step(fx, S::Tray, || fx.destroy_tray()),
    ];
    let panic_steps = steps.into_iter().filter(|ok| !ok).count();
    if panic_steps == 0 {
        tracing::info!(
            elapsed_ms = started.elapsed().as_millis(),
            "[shutdown] 清理阶段调用已返回，准备关闭日志"
        );
    } else {
        tracing::warn!(
            panic_steps,
            elapsed_ms = started.elapsed().as_millis(),
            "[shutdown] 清理阶段仍有异常，已尝试后续步骤，准备关闭日志"
        );
    }
    fx.note_stage(S::CloseLogger);
    guard_shutdown_step(S::CloseLogger.name(), || fx.close_logger());
    fx.note_stage(S::Done);
}

/// 退出清理的一步：先记步骤，独立接住 panic，跑完记用时与调用是否正常返回。
pub(super) fn shutdown_step(
    fx: &impl ShutdownEffects,
    stage: crate::shutdown_stage::ShutdownStage,
    step: impl FnOnce(),
) -> bool {
    fx.note_stage(stage);
    let started = std::time::Instant::now();
    let returned = guard_shutdown_step(stage.name(), step);
    tracing::info!(
        returned,
        "[shutdown] {} 用时 {} ms",
        stage.name(),
        started.elapsed().as_millis()
    );
    returned
}

pub(super) fn guard_shutdown_step(what: &str, step: impl FnOnce()) -> bool {
    // 与主线程回调守卫相同：跨阶段资源的锁由各所有者按毒化恢复；失败阶段的局部状态
    // 随展开丢弃。这里只尝试剩余独立收尾，不重试可能已经执行了部分副作用的阶段。
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(step)) {
        Ok(()) => true,
        Err(payload) => {
            note_shutdown_panic(what, payload.as_ref());
            false
        }
    }
}

pub(super) fn note_shutdown_panic(what: &str, payload: &(dyn std::any::Any + Send)) {
    tracing::error!(
        "[shutdown] {what} panic：{}；此步骤未完成，继续其余退出流程",
        crate::logging::panic_payload_text(payload),
    );
}

impl ShutdownEffects for TauriShutdown<'_> {
    fn claim_shutdown(&self) -> bool {
        // 闸门在上下文里；上下文都没装配上时没有可重复的清理，照跑一遍无害
        match self.app.try_state::<AppContext>() {
            Some(ctx) => ctx.runtime().claim_shutdown(),
            None => true,
        }
    }

    fn checkpoint_state(&self) {
        if let Some(ctx) = self.app.try_state::<AppContext>() {
            ctx.with(|c| c.is_quitting = true);
            // 外审 UI2：托盘「退出」等不经关窗的退出也记下主窗几何（主窗已销毁时什么也不做），随下面一并落盘
            crate::windows::record_main_bounds(self.app);
        }
        crate::restart_guard::checkpoint_data(self.app, std::time::Duration::from_secs(3));
    }

    fn stop_integrations(&self) {
        crate::integrations::host::stop_all(self.app);
    }

    fn destroy_extra_windows(&self) {
        crate::windows::destroy_extra_windows(self.app);
    }

    fn unregister_hotkeys(&self) {
        // `SettleObsThenExit` 在 tokio 线程上走到这里，旧实现在此持插件锁等主线程，期间按一下热键
        // 进程就挂在退出途中
        let app = self.app;
        crate::hotkeys::unregister_overlay_hotkeys(app);
    }

    fn destroy_tray(&self) {
        crate::tray::destroy_tray(self.app);
    }

    fn close_logger(&self) {
        crate::restart_guard::close_logger(self.app);
    }

    fn note_stage(&self, stage: crate::shutdown_stage::ShutdownStage) {
        if let Some(ctx) = self.app.try_state::<AppContext>() {
            ctx.runtime().note_shutdown_stage(stage);
        }
    }
}
