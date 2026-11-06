//! 引擎 actor 的运行时接线。应用提供时钟、发布通知与现有持久化队列，Engine 不反向依赖宿主。

/// 扫描节拍：`postGameTimer`（10 s）与 `detachTimer`（3 s）都不需要毫秒级精度。
pub const ENGINE_TIMER_TICK_MS: u64 = 250;

/// 给引擎 actor 接入既有时钟、持久化队列与发布通知。250 ms 节拍由 actor 自己串行处理，
/// 既不占 Tokio 工作线程，也不会与日志 / 内存输入并发改写 Engine。
pub fn spawn_engine_timers(app: &tauri::AppHandle) {
    use tauri::Manager as _;
    let Some(ctx) = app.try_state::<crate::context::AppContext>() else {
        return;
    };
    let now_handle = app.clone();
    let notify_handle = app.clone();
    let health_handle = app.clone();
    ctx.engine()
        .start_runtime(crate::engine_host::RuntimeHooks {
            persister: app
                .try_state::<crate::drain::DrainPersister>()
                .map(|p| p.inner().clone()),
            now: Box::new(move || now_handle.state::<crate::context::AppContext>().now_ms()),
            changed: Box::new(move || crate::bus::broadcast(&notify_handle)),
            health: Box::new(move |result| {
                let ctx = health_handle.state::<crate::context::AppContext>();
                let id = crate::supervise::LoopId::EngineTimers;
                match result {
                    Ok(()) => ctx.supervisor().note_ok(id, ctx.now_ms()),
                    Err(error) => {
                        ctx.supervisor().note_panic(id, &error);
                    }
                }
            }),
        });
}

/// 测试用注入时钟驱动一拍：与生产节拍执行同一条 `Tick` 命令再排空产出。生产节拍跑在引擎线程内部，
/// 不能经命令通道回调自身，故不复用本函数。
#[cfg(test)]
pub fn engine_timers_step<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    ctx: &crate::context::AppContext,
) -> bool {
    let fired = ctx.engine().tick(ctx.now_ms());
    let drained = crate::drain::drain_engine(app);
    fired || drained
}
