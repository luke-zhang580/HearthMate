//! 整应用重启的兜底（真机缺陷 #1 复测）。
//!
//! 重启走 Tauri 的 `request_restart`：事件循环收到退出请求 → `ExitRequested`（拦不住）→ [`crate::app::shutdown`]
//! → `RunEvent::Exit` → Tauri 拉起新进程。真机上浏览器进程第二次被杀、用户在崩溃框里点「是」之后，5 s 内没有新的
//! `[boot]`、旧进程仍在——这条链在某一步停住了，读码定不了是哪一步（事件循环没收到退出请求，或卡在清理的某一步）。
//!
//! 这里补两件事：
//! - 退出清理逐步记在 [`crate::context::RuntimeFlags`] 上（[`ShutdownStage`](crate::shutdown_stage::ShutdownStage)），`[shutdown]` 日志带每步用时；
//! - 发起重启时起一条看门狗线程（[`request_restart`](crate::restart_guard::request_restart)）：到点进程还在，就按清理走到哪一步（[`watchdog_plan`](crate::restart_guard::watchdog_plan)）限时落盘、
//!   自行拉起同一可执行文件（同参数，环境照常继承）并结束本进程。新进程带 [`RESTART_WAIT_PID_ENV`](crate::restart_guard::RESTART_WAIT_PID_ENV)，在单实例检查
//!   之前先等旧进程退出（[`wait_for_previous_instance`](crate::restart_guard::wait_for_previous_instance)）——否则单实例插件会把参数转交给还没退出的旧进程、自己退出。

#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};

pub use crate::shutdown_stage::ShutdownStage;

/// 发起重启后看门狗第一次检查的时刻：正常路径从发起到进程退出在 1 s 以内（真机自动重启 0.4–4 s 含新进程启动）。
pub const RESTART_WATCHDOG_FIRST_CHECK_MS: u64 = 2_000;
/// 检查点（等落库链排空 ≤ 3 s、存储检查点）还在进行时的复查间隔。
pub const RESTART_WATCHDOG_RECHECK_MS: u64 = 500;
/// 检查点最多等到发起后这么久；过了照样自行重启（清理卡死在检查点里时，再等也落不了盘）。
pub const RESTART_WATCHDOG_CHECKPOINT_GRACE_MS: u64 = 5_000;
/// 看门狗自己落盘（事件循环没进清理时）的时限。
pub const RESTART_EMERGENCY_FLUSH_MS: u64 = 1_500;
/// 看门狗关日志文件的时限。
pub const RESTART_CLOSE_LOGGER_MS: u64 = 500;
/// 新进程等旧进程退出的上限：到点照常往下走（单实例插件届时自行裁决）。
pub const PREVIOUS_INSTANCE_WAIT_MS: u32 = 10_000;

/// 看门狗拉起的新进程从这里读旧进程 pid（十进制）；读到后立即从环境里删掉，不再传给下一代。
pub const RESTART_WAIT_PID_ENV: &str = "HEARTHMATE_RESTART_WAIT_PID";

/// 看门狗到点时怎么办（纯函数 [`watchdog_plan`] 的结果）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchdogPlan {
    /// 检查点还在进行且没超宽限：过这么多毫秒再看
    Recheck(u64),
    /// 事件循环没进退出清理：看门狗抢清理闸、限时落盘后自行重启（抢不到 = 主线程刚进清理，改为复查）
    FlushThenRespawn,
    /// 检查点调用已返回或超过宽限：直接自行重启；实际落盘结果仍以检查点日志为准。
    Respawn,
}

// 「≤ 3 s 出现新进程」的预算：第一次检查 + 看门狗落盘时限不超过 3.5 s（编译期钉住）
const _: () = assert!(RESTART_WATCHDOG_FIRST_CHECK_MS + RESTART_EMERGENCY_FLUSH_MS <= 3_500);

/// 看门狗的决策（纯函数）：`stage` 是此刻清理走到的步骤，`waited_ms` 是发起重启至今的毫秒数。
#[must_use]
pub fn watchdog_plan(stage: ShutdownStage, waited_ms: u64) -> WatchdogPlan {
    match stage {
        ShutdownStage::NotStarted => WatchdogPlan::FlushThenRespawn,
        ShutdownStage::Checkpoint if waited_ms < RESTART_WATCHDOG_CHECKPOINT_GRACE_MS => {
            WatchdogPlan::Recheck(RESTART_WATCHDOG_RECHECK_MS)
        }
        _ => WatchdogPlan::Respawn,
    }
}

/// [`RESTART_WAIT_PID_ENV`] 的值 → 要等的 pid（纯函数）。空 / 读不懂 / 0 / 本进程自己的 pid 一律不等。
#[must_use]
pub fn parse_restart_wait_pid(raw: Option<&str>, own_pid: u32) -> Option<u32> {
    raw?.trim()
        .parse::<u32>()
        .ok()
        .filter(|&pid| pid != 0 && pid != own_pid)
}

/// 本进程只起一条看门狗（自动重启与崩溃框两条路径可能先后发起）。
#[cfg(windows)]
static WATCHDOG_ARMED: AtomicBool = AtomicBool::new(false);

/// 发起整应用重启（浏览器进程退出后的自动重启、崩溃框里选「是」）：先起看门狗，再 `request_restart`。
///
/// `request_restart` 发不出退出请求时 Tauri 会就地清理并拉起新进程（不返回），所以看门狗必须先起。
pub fn request_restart<R: tauri::Runtime>(app: &tauri::AppHandle<R>, reason: &str) {
    tracing::warn!("[shutdown] 发起整应用重启（{reason}）");
    arm_watchdog(app);
    app.request_restart();
}

/// 看门狗只在 Windows 上起（两条重启路径都只在 Windows 上发生；自行拉起与结束进程走 Win32）。
#[cfg(windows)]
fn arm_watchdog<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if WATCHDOG_ARMED.swap(true, Ordering::AcqRel) {
        return;
    }
    let handle = app.clone();
    let spawned = std::thread::Builder::new()
        .name("restart-watchdog".to_string())
        .spawn(move || watchdog_loop(&handle));
    if let Err(e) = spawned {
        tracing::warn!("[shutdown] 重启看门狗起不来：{e}");
    }
}

#[cfg(not(windows))]
fn arm_watchdog<R: tauri::Runtime>(_app: &tauri::AppHandle<R>) {}

/// 清理此刻走到的步骤（上下文没装配上按「未开始」）。
#[cfg(windows)]
fn current_stage<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> ShutdownStage {
    use tauri::Manager;
    app.try_state::<crate::context::AppContext>()
        .map_or(ShutdownStage::NotStarted, |ctx| {
            ctx.runtime().shutdown_stage()
        })
}

#[cfg(windows)]
fn watchdog_loop<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Manager;
    let started = std::time::Instant::now();
    let mut wait_ms = RESTART_WATCHDOG_FIRST_CHECK_MS;
    let stage = loop {
        std::thread::sleep(std::time::Duration::from_millis(wait_ms));
        let stage = current_stage(app);
        let waited = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        match watchdog_plan(stage, waited) {
            WatchdogPlan::Recheck(ms) => wait_ms = ms,
            WatchdogPlan::Respawn => break stage,
            WatchdogPlan::FlushThenRespawn => {
                let claimed = app
                    .try_state::<crate::context::AppContext>()
                    .is_none_or(|ctx| ctx.runtime().claim_shutdown());
                if !claimed {
                    // 主线程刚好进了清理：按它的进度再判
                    wait_ms = RESTART_WATCHDOG_RECHECK_MS;
                    continue;
                }
                tracing::error!(
                    "[shutdown] 发起重启 {waited} ms 后事件循环仍未进入退出清理：看门狗限时落盘后自行重启"
                );
                let h = app.clone();
                let flushed = run_bounded(RESTART_EMERGENCY_FLUSH_MS, move || {
                    checkpoint_data(
                        &h,
                        std::time::Duration::from_millis(RESTART_EMERGENCY_FLUSH_MS - 500),
                    );
                });
                if flushed.is_err() {
                    tracing::warn!(
                        "[shutdown] 看门狗落盘 {RESTART_EMERGENCY_FLUSH_MS} ms 内未完成，照常重启"
                    );
                }
                break stage;
            }
        }
    };
    tracing::error!(
        "[shutdown] 发起重启 {} ms 后进程仍未退出（清理停在「{}」）：自行拉起新进程并结束本进程",
        started.elapsed().as_millis(),
        stage.name()
    );
    respawn_self();
    let h = app.clone();
    let _ = run_bounded(RESTART_CLOSE_LOGGER_MS, move || close_logger(&h));
    terminate_self();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoundedFailure {
    StartFailed,
    TimedOut,
    WorkerStopped,
}

/// 在另一条线程上跑 `f`，最多等 `timeout_ms`；区分还在运行与未启动 / 异常退出。
/// Ok 仅表示闭包按时返回，内部各项写盘结果由调用方报告。
fn run_bounded(timeout_ms: u64, f: impl FnOnce() + Send + 'static) -> Result<(), BoundedFailure> {
    let started = std::time::Instant::now();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("restart-flush".to_string())
        .spawn(move || {
            f();
            let _ = tx.send(());
        })
        .map_err(|error| {
            tracing::warn!("[shutdown] 无法启动检查点线程：{error}");
            BoundedFailure::StartFailed
        })?;
    rx.recv_timeout(std::time::Duration::from_millis(timeout_ms).saturating_sub(started.elapsed()))
        .map_err(|error| match error {
            std::sync::mpsc::RecvTimeoutError::Timeout => BoundedFailure::TimedOut,
            std::sync::mpsc::RecvTimeoutError::Disconnected => BoundedFailure::WorkerStopped,
        })
}

/// 拉起同一可执行文件（同参数；环境照常继承，含 `HEARTHMATE_WEBVIEW_RESTART_AT` 的冷却标记），带上本进程 pid。
#[cfg(windows)]
fn respawn_self() {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => {
            tracing::error!("[shutdown] 取不到本程序路径，无法自行重启：{e}");
            return;
        }
    };
    match std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .env(RESTART_WAIT_PID_ENV, std::process::id().to_string())
        .spawn()
    {
        Ok(child) => tracing::warn!("[shutdown] 已拉起新进程 pid={}", child.id()),
        Err(e) => tracing::error!("[shutdown] 拉起新进程失败：{e}"),
    }
}

/// 立即结束本进程：主线程可能正卡着，不走 `ExitProcess` 的 DLL 卸载通知（数据在此之前已限时落盘）。
#[cfg(windows)]
fn terminate_self() -> ! {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    // SAFETY: GetCurrentProcess 返回本进程的伪句柄（无需关闭）；TerminateProcess 只按值接收句柄与退出码，
    // 成功时不返回。
    unsafe {
        TerminateProcess(GetCurrentProcess(), 0);
    }
    std::process::exit(0)
}

/// 看门狗拉起的新进程：在单实例检查之前等旧进程退出（它的单实例互斥量随退出释放）。
///
/// 返回给 `[boot]` 日志的一句话（日志此时还没初始化）；没有 [`RESTART_WAIT_PID_ENV`] 标记为 `None`。
/// 只在 `run()` 开头、建任何线程之前调（改环境变量）。
#[cfg(windows)]
pub fn wait_for_previous_instance() -> Option<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };
    let raw = std::env::var(RESTART_WAIT_PID_ENV).ok();
    std::env::remove_var(RESTART_WAIT_PID_ENV);
    let pid = parse_restart_wait_pid(raw.as_deref(), std::process::id())?;
    let started = std::time::Instant::now();
    // SAFETY: OpenProcess 只按值接收访问掩码 / 继承标志 / pid；失败返回空句柄，下面判空。
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return Some(format!("由重启看门狗拉起：上一个进程 pid={pid} 已退出"));
    }
    // SAFETY: `handle` 是上面判过非空、带 SYNCHRONIZE 权限的进程句柄，等待期间一直有效。
    let waited = unsafe { WaitForSingleObject(handle, PREVIOUS_INSTANCE_WAIT_MS) };
    // SAFETY: `handle` 由本函数的 OpenProcess 取得、只关闭这一次，关闭后不再使用。
    unsafe { CloseHandle(handle) };
    let ms = started.elapsed().as_millis();
    Some(if waited == WAIT_OBJECT_0 {
        format!("由重启看门狗拉起：等上一个进程 pid={pid} 退出用时 {ms} ms")
    } else {
        format!("由重启看门狗拉起：上一个进程 pid={pid} {ms} ms 内未退出，照常启动")
    })
}

#[cfg(not(windows))]
#[must_use]
pub fn wait_for_previous_instance() -> Option<String> {
    None
}

/// 检查点里与窗口无关的一半：置退出中、设置补丁落盘、取消补建、排空落库链、存储检查点。
///
/// 重启看门狗在事件循环卡住时也走这一段：不问窗口——窗口 getter 跨线程要等主线程。
pub(crate) fn checkpoint_data<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    drain_timeout: std::time::Duration,
) {
    use tauri::Manager;
    let Some(ctx) = app.try_state::<crate::context::AppContext>() else {
        return;
    };
    ctx.with(|c| c.is_quitting = true);
    // 退出中不补建任何窗口
    ctx.recovery().cancel_all();
    // 背压期间另一条生产线程可能正持 persist_fallback 等队列空位。
    // 将整个检查点（包括这把串行闸和慢盘）纳入等待预算；超时后工作线程仍按原序
    // 尽力收尾，调用方不会绕过它另做存储检查点，也不会无限卡住事件循环。
    let handle = app.clone();
    let timeout_ms = u64::try_from(drain_timeout.as_millis()).unwrap_or(u64::MAX);
    let outcome = run_bounded(timeout_ms, move || {
        let Some(ctx) = handle.try_state::<crate::context::AppContext>() else {
            return;
        };
        if let Err(error) = ctx.flush_settings() {
            tracing::warn!(
                "[shutdown] 设置检查点写入失败，继续其余收尾，不能视为全部落盘：{error}"
            );
        }
        crate::watcher::checkpoint_before_exit(&handle, drain_timeout / 2);
        // 接收端关闭并处理已接受输入，最后一份 drain 入队，才可等持久化 FIFO 排空。
        {
            let _serial = ctx.persist_fallback();
            if let Some(drains) = ctx.engine().stop(drain_timeout) {
                crate::drain::deliver_fallback(&ctx, drains);
            } else {
                tracing::warn!("[shutdown] 引擎输入排空超时或线程不可用");
            }
        }
        crate::drain::flush_drains(&handle, drain_timeout);
        if !ctx.stores().shutdown() {
            tracing::warn!("[shutdown] 存储检查点已返回，但至少一项写入未完成；不能视为全部落盘");
        }
    });
    match outcome {
        Ok(()) => {}
        Err(BoundedFailure::TimedOut) => {
            tracing::warn!("[shutdown] 数据检查点在 {timeout_ms} ms 内未完成，后台仍在尝试收尾");
        }
        Err(BoundedFailure::StartFailed) => {
            tracing::warn!("[shutdown] 数据检查点未启动，不能视为全部落盘");
        }
        Err(BoundedFailure::WorkerStopped) => {
            tracing::warn!("[shutdown] 数据检查点线程异常结束，不能视为全部落盘");
        }
    }
}

/// 关滚动日志文件（结算折叠计数、刷盘）。关闭后 `admit` 恒拒，所以只能是退出清理的最后一步。
pub(crate) fn close_logger<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Manager;
    let Some(ctx) = app.try_state::<crate::context::AppContext>() else {
        return;
    };
    if let Some(h) = ctx.logger() {
        // 毒化也要关：否则折叠计数不结算、最后几行不落盘
        crate::supervise::lock_recover(h).0.close();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        parse_restart_wait_pid, watchdog_plan, ShutdownStage, WatchdogPlan,
        RESTART_WATCHDOG_CHECKPOINT_GRACE_MS, RESTART_WATCHDOG_FIRST_CHECK_MS,
        RESTART_WATCHDOG_RECHECK_MS,
    };

    #[test]
    fn bounded_checkpoint_distinguishes_running_failed_and_completed_workers() {
        use super::{run_bounded, BoundedFailure};
        use std::sync::mpsc;
        use std::time::Duration;
        let (release, gate) = mpsc::channel();
        let (finished, done) = mpsc::channel();
        let waiting = run_bounded(0, move || {
            gate.recv_timeout(Duration::from_secs(5)).unwrap();
            finished.send(()).unwrap();
        });
        assert_eq!(waiting, Err(BoundedFailure::TimedOut));
        release.send(()).unwrap();
        done.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            run_bounded(5_000, || panic!("注入：检查点线程异常结束")),
            Err(BoundedFailure::WorkerStopped)
        );
        assert_eq!(run_bounded(5_000, || {}), Ok(()));
    }

    #[test]
    fn checkpoint_budget_includes_a_producer_waiting_with_the_fallback_guard() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};
        use tauri::Manager as _;

        let (app, _dir) = crate::test_support::mock_app_with_ctx(&[]);
        app.state::<crate::context::AppContext>()
            .engine()
            .install(crate::test_support::test_engine());
        let (entered, started) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let handle = app.handle().clone();
        let producer = std::thread::spawn(move || {
            let ctx = handle.state::<crate::context::AppContext>();
            let _serial = ctx.persist_fallback();
            entered.send(()).unwrap();
            let _ = gate.recv_timeout(Duration::from_secs(5));
        });
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        let before = Instant::now();
        super::checkpoint_data(app.handle(), Duration::from_millis(20));
        let elapsed = before.elapsed();
        let _ = release.send(());
        producer.join().unwrap();
        assert!(
            elapsed < Duration::from_secs(2),
            "串行闸等待绕过了退出预算：{elapsed:?}"
        );
        // 释放生产者之后，后台检查点仍可排空；再次等候不需要跳过原串行边界。
        super::checkpoint_data(app.handle(), Duration::from_secs(2));
        assert_eq!(
            tauri::async_runtime::block_on(
                app.state::<crate::context::AppContext>()
                    .engine()
                    .import_deck_async("AAEC".into(), false)
            ),
            Some(hm_contract::ipc::IpcErrorCode::Unavailable)
        );
    }

    /// 事件循环没进清理 → 看门狗自己落盘再重启；检查点进行中 → 宽限内复查、超宽限照样重启；
    /// 检查点之后的任何一步卡住（数据已落盘）或清理完了进程还在 → 直接重启。
    #[test]
    fn watchdog_plan_follows_shutdown_progress() {
        let first = RESTART_WATCHDOG_FIRST_CHECK_MS;
        assert_eq!(
            watchdog_plan(ShutdownStage::NotStarted, first),
            WatchdogPlan::FlushThenRespawn
        );
        assert_eq!(
            watchdog_plan(ShutdownStage::Checkpoint, first),
            WatchdogPlan::Recheck(RESTART_WATCHDOG_RECHECK_MS)
        );
        assert_eq!(
            watchdog_plan(
                ShutdownStage::Checkpoint,
                RESTART_WATCHDOG_CHECKPOINT_GRACE_MS
            ),
            WatchdogPlan::Respawn
        );
        for stage in [
            ShutdownStage::Integrations,
            ShutdownStage::Panels,
            ShutdownStage::Hotkeys,
            ShutdownStage::Tray,
            ShutdownStage::CloseLogger,
            ShutdownStage::Done,
        ] {
            assert_eq!(
                watchdog_plan(stage, first),
                WatchdogPlan::Respawn,
                "{stage:?}"
            );
        }
    }

    /// 步骤编码往返；越界值按「清理完成」（看门狗直接重启，不重复落盘）。
    #[test]
    fn shutdown_stage_round_trips_through_u8() {
        for stage in [
            ShutdownStage::NotStarted,
            ShutdownStage::Checkpoint,
            ShutdownStage::Integrations,
            ShutdownStage::Panels,
            ShutdownStage::Hotkeys,
            ShutdownStage::Tray,
            ShutdownStage::CloseLogger,
            ShutdownStage::Done,
        ] {
            assert_eq!(ShutdownStage::from_u8(stage as u8), stage);
            assert!(!stage.name().is_empty());
        }
        assert_eq!(ShutdownStage::from_u8(200), ShutdownStage::Done);
    }

    /// 新进程等旧进程的 pid 标记：空 / 非数字 / 0 / 自己的 pid 都不等。
    #[test]
    fn restart_wait_pid_marker_parses_strictly() {
        assert_eq!(parse_restart_wait_pid(Some(" 4242 "), 7), Some(4242));
        assert_eq!(parse_restart_wait_pid(None, 7), None);
        assert_eq!(parse_restart_wait_pid(Some(""), 7), None);
        assert_eq!(parse_restart_wait_pid(Some("abc"), 7), None);
        assert_eq!(parse_restart_wait_pid(Some("-3"), 7), None);
        assert_eq!(parse_restart_wait_pid(Some("0"), 7), None);
        assert_eq!(parse_restart_wait_pid(Some("7"), 7), None);
    }
}
