//! 引擎的常驻计时器（L3 服务）：[`spawn_engine_timers`] 与它每拍调的 [`engine_timers_step`]。
//!
//! 从 `src/engine.rs` 整段搬来（WP-2C W1 / P1-3，切法 B6）：这两个函数要取
//! [`crate::context::AppContext`]、调 [`crate::drain::drain_engine`] / [`crate::bus::broadcast`]，
//! 留在 engine.rs 就让引擎反向依赖 app / context。搬走后 engine.rs 只剩对局逻辑；
//! 它原位置暂留 `pub use`，调用方（`app.rs` 的启动接线、`wiring_tests`）不改，
//! 由后续调用点包改成直接引用本模块后再删。

/// 扫描节拍：`postGameTimer`（10 s）与 `detachTimer`（3 s）都不需要毫秒级精度。
pub const ENGINE_TIMER_TICK_MS: u64 = 250;

/// 驱动 `fire_post_game_clear` / `detach_session` 与落库链（[`crate::drain::drain_engine`]）的
/// tokio 任务。
///
/// 每拍经 [`crate::supervise::Supervisor::tick`] 隔离 panic（AR-05），panic 后按退避继续。
/// 本循环没有私有状态要重建：定时器状态住在引擎里（引擎锁毒化按「继续使用」处理）。
pub fn spawn_engine_timers(app: &tauri::AppHandle) {
    use crate::supervise::{LoopId, Tick};
    use tauri::Manager as _;
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut ticker =
            tokio::time::interval(std::time::Duration::from_millis(ENGINE_TIMER_TICK_MS));
        // 休眠唤醒 / 退避后不补拍（C6）：定时器按墙钟判到期，补拍只会空转
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let Some(ctx) = handle.try_state::<crate::context::AppContext>() else {
                continue;
            };
            if ctx.with(|c| c.is_quitting) {
                return;
            }
            let now = ctx.now_ms();
            let tick = ctx.supervisor().tick(LoopId::EngineTimers, now, || {
                if engine_timers_step(&handle, &ctx) {
                    crate::bus::broadcast(&handle);
                }
            });
            if let Tick::Panicked { backoff_ms } = tick {
                crate::bus::broadcast(&handle);
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
            }
        }
    });
}

/// 引擎定时器的一拍：到点的清场 / 解绑在引擎锁内做（S5：不进 `Ctx`），落库链在锁外
/// （存储调用会读写磁盘）。返回是否该广播。
///
/// C1-09：对 `R: Runtime` 泛型、时刻取自上下文注入的时钟（[`crate::context::AppContext::now_ms`]），
/// MockRuntime 下可以直接驱动（`wiring_tests`）。
pub fn engine_timers_step<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    ctx: &crate::context::AppContext,
) -> bool {
    let now = ctx.now_ms();
    let fired = ctx
        .engine()
        .with(|e| {
            let fired = e.tick_timers(now);
            // IR-D-01：日志告警按注入时钟到点翻转也算变化
            let changed = e.take_changed_at(now);
            fired || changed
        })
        .unwrap_or(false);
    let drained = crate::drain::drain_engine(app);
    fired || drained
}
