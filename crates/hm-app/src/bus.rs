//! 广播总线（L2.5，WP-2C 切法 B1 / P2-2）：定向投递、消息分发、每窗 Channel 摘除、建帧投递、80 ms 去抖广播、
//! 400 ms 设置合并写。
//!
//! # 为什么单独成模块
//!
//! 几乎每个服务模块（watcher / stores / windows / memory / hotkeys / tray …）都要「广播一帧」。这些函数原先住在
//! `app.rs`，服务层因此全都反向依赖装配层，hm-app 的模块图成了一个稠密大环。本模块只向下依赖（context、state、
//! lock_order、policy 与 settings 的常量），**不引用 app，也不引用任何服务模块**。
//!
//! # 钩子（app 启动时注册）
//!
//! 「投递一帧」以外的活都在上层，经两种钩子回调，总线对它们没有静态依赖：
//!
//! - **建帧**（[`register_serial_frame`]，进程级 `OnceLock`）：[`deliver_frame`] 用 app 的 `serial_frame` 建帧，
//!   广播锁随 [`SerialFrame`] 持着。建帧与 Runtime 无关，进程里只有这一份实现。
//! - **flush 后续**（[`FlushHooks`]，经 `app.manage` 按应用托管，对 `R: Runtime` 泛型）：[`flush_now`] 投完一帧之后
//!   的主窗标题栏主题、云刷新调度、回合闪烁（`after_flush`）；[`broadcast`] 去抖到点之后的悬浮层显隐刷新
//!   （`after_broadcast`）。按应用托管而不放进程级 static：MockRuntime 测试可以给自己的应用挂记录用的钩子，
//!   并行用例互不干扰；生产只有 Wry 一份。
//!
//! 没注册时（单测只托管了上下文）：缺建帧钩子就记 error 并跳过这一帧；缺 flush 后续就只投递。生产在
//! `app::boot` 托管 `AppContext` **之前**注册，之后任何广播都走得到。
//!
//! # 去抖语义（与搬迁前一致）
//!
//! [`broadcast`]：`claim_broadcast` 占槽，已有一拍在排队就直接返回（合并）；80 ms 后**先** `release_broadcast`
//! 放槽，**再**进阻塞池做 [`flush_now`]（含 `after_flush`）→ `after_broadcast`。放槽在建帧之前，flush 期间的新变化
//! 能占到下一拍，不会被吞。回归测试见本模块 `tests`。

use std::sync::OnceLock;

use serde_json::Value;
use tauri::{AppHandle, Emitter as _, Manager as _};

use crate::context::AppContext;
use crate::state::{Emit, EmitTarget};

/* ─────────────────────────────── 钩子 ─────────────────────────────── */

/// 建帧函数（app 的 `serial_frame`）：返回时广播锁仍持着；`want_dict` 为真时带整本字典。
pub type SerialFrameFn = for<'a> fn(&'a AppContext, bool) -> SerialFrame<'a>;

static SERIAL_FRAME: OnceLock<SerialFrameFn> = OnceLock::new();

/// 注册建帧函数（app 启动时调；进程里只有一份实现，重复注册是空操作）。
pub fn register_serial_frame(build: SerialFrameFn) {
    let _ = SERIAL_FRAME.set(build);
}

/// flush 之后的上层副作用（app 注册，经 `app.manage` 按应用托管）。
pub struct FlushHooks<R: tauri::Runtime> {
    /// [`flush_now`] 投完一帧之后：主窗标题栏跟皮肤、云侧刷新调度（入参取自本帧快照）、回合闪烁
    pub after_flush: fn(&AppHandle<R>, &AppContext),
    /// [`broadcast`] 去抖到点、[`flush_now`] 之后：悬浮层显隐刷新
    pub after_broadcast: fn(&AppHandle<R>),
}

impl<R: tauri::Runtime> std::fmt::Debug for FlushHooks<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FlushHooks").finish_non_exhaustive()
    }
}

/// 把 [`FlushHooks`] 挂到这个应用上（app 启动时调）。已经挂过就保留先挂的那份。
pub fn register_flush_hooks<R: tauri::Runtime>(app: &AppHandle<R>, hooks: FlushHooks<R>) {
    if !app.manage(hooks) {
        tracing::debug!("[broadcast] flush 钩子已注册过，保留先注册的那份");
    }
}

/// 建帧的产物：广播锁仍持着（投递完再放），外加这一帧与字典。
#[derive(Debug)]
pub struct SerialFrame<'a> {
    /// 广播锁（带秩，IR2-A-08）
    pub broadcaster:
        crate::lock_order::Ranked<std::sync::MutexGuard<'a, crate::state::Broadcaster>>,
    pub frame: crate::state::StateFrame,
    /// 字典 JSON（`i18n` 事件载荷）
    pub i18n: std::sync::Arc<str>,
    /// 整本字典（只有 `get-state` 要，`want_dict = true` 时才克隆）
    pub dict: Option<Value>,
    /// 这一帧采的引擎快照的修订号（测试核对 seq 与引擎修订号同序）
    #[cfg(test)]
    pub engine_revision: u64,
}

/* ─────────────────────────────── 投递 ─────────────────────────────── */

/// 定向投递（AR-04）：只发给 `label` 这一扇 webview 窗口。
///
/// **不要用 `WebviewWindow::emit`**：Tauri v2 里它是全局广播（tauri 2.11.5
/// `webview/webview_window.rs` 的 `Emitter` 实现走 `manager.emit`，所有监听器都收），
/// 对 N 扇窗逐个 `emit` 就是每扇窗收 N 份——热键在「悬浮层 + 1 个面板」下翻两次等于没翻。
/// 前端 shim 的 `listen` 同样带 `{ target: { kind: 'WebviewWindow', label } }`：
/// 目标为 Any 的监听器会吃掉**所有**定向事件（`event/listener.rs::match_any_or_filter`），两边必须同改。
///
/// # Errors
///
/// 事件名非法 / 载荷序列化失败时返回 tauri 的错误。
pub fn emit_to_window<R: tauri::Runtime, S: serde::Serialize + Clone>(
    app: &AppHandle<R>,
    label: &str,
    channel: &str,
    payload: S,
) -> tauri::Result<()> {
    app.emit_to(tauri::EventTarget::webview_window(label), channel, payload)
}

/// 把算好的消息按顺序发出去（i18n → state-shard → state），返回实际投递的条数。
///
/// 订阅表取自托管的 [`AppContext`]（没有托管上下文时只走事件）；见 [`dispatch_via`]。
pub fn dispatch<R: tauri::Runtime>(app: &AppHandle<R>, emits: &[Emit]) -> usize {
    let ctx = app.try_state::<AppContext>();
    dispatch_via(app, ctx.as_deref(), emits)
}

/// 把算好的消息按顺序发出去，返回实际投递的条数（每条消息经任一路投出即算一条）。
///
/// 两路（WASM 批 0 ②，w0-channel；见 [`crate::state`] 模块头「每窗 Channel」）：
///
/// 1. **每窗 Channel**：订阅了的窗口（`ctx` 的 [`crate::state::FrameChannels`]）经自己的 Channel 收原始字节，
///    全局消息与发给它的定向补发都走这一路；窗口已不在 / 写失败的订阅就地摘掉，丢弃放在订阅表锁外；
/// 2. **事件**（回落）：全局消息照旧 `emit_str` 一次——tauri 只在**有该事件 JS 监听**的 webview 里 eval，
///    订阅了 Channel 的窗口不挂监听、不再解析；定向补发只对没订阅的窗口走 `emit_str_to`。
///
/// 载荷是 [`crate::state::Broadcaster`] 已经序列化好的 JSON，不再逐窗口 `to_string`（AR-06）。
/// 调用方持着广播锁（投递顺序 = seq 顺序）；订阅表锁排在广播锁之后（正序）。
pub fn dispatch_via<R: tauri::Runtime>(
    app: &AppHandle<R>,
    ctx: Option<&AppContext>,
    emits: &[Emit],
) -> usize {
    let mut routed = vec![false; emits.len()];
    if let Some(ctx) = ctx {
        let alive = |label: &str| app.get_webview_window(label).is_some();
        let delivery = ctx.frame_channels().deliver(emits, &alive);
        // 订阅表的守卫已放：换下的 Channel 在锁外析构（析构会往那扇 webview eval 一条 `end`）
        drop(delivery.dropped);
        routed = delivery.routed;
    }
    let mut sent = 0;
    for (e, via_channel) in emits.iter().zip(routed) {
        let result = match &e.target {
            EmitTarget::All => app.emit_str(e.channel, e.payload.to_string()),
            EmitTarget::Window(_) if via_channel => Ok(()),
            EmitTarget::Window(label) => {
                if app.get_webview_window(label).is_none() {
                    continue;
                }
                let target = tauri::EventTarget::webview_window(label);
                app.emit_str_to(target, e.channel, e.payload.to_string())
            }
        };
        match result {
            Ok(()) => sent += 1,
            Err(err) => tracing::warn!(
                "[broadcast] 发送 {} 失败（{:?}）：{err}",
                e.channel,
                e.target
            ),
        }
    }
    sent
}

/// 摘掉 `label` 这扇窗的状态流 Channel（w0-channel）：窗口销毁、页面开始（重新）加载时调，宿主不再往
/// 已死 / 已换页的 Channel 写；新页面重新订阅即换上新的。
///
/// 在事件循环主线程上被调（窗口事件 / `on_page_load`）：不持任何带秩锁，只短持订阅表。被摘的 Channel
/// 挪到阻塞池里析构——析构要往那扇 webview eval 一条 `end`，不在 WebView2 的回调里同步做。
pub(crate) fn forget_frame_channel<R: tauri::Runtime>(app: &AppHandle<R>, label: &str) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let removed = ctx.frame_channels().remove(label);
    if let Some(channel) = removed {
        tracing::info!("[broadcast] 窗口 {label} 关闭 / 重新加载：摘掉状态流 Channel");
        tauri::async_runtime::spawn_blocking(move || drop(channel));
    }
}

/// 窗口销毁：摘掉 `label` 的状态流 Channel 并清掉这扇窗跨订阅遗留的未确认字节（审阅 A08：tauri 的队列随 webview
/// 一起清，同 label 补建的新窗从零起步）。页面重载走 [`forget_frame_channel`]（遗留照记）。
pub(crate) fn forget_window_frame_channel<R: tauri::Runtime>(app: &AppHandle<R>, label: &str) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let removed = ctx.frame_channels().forget_window(label);
    if let Some(channel) = removed {
        tracing::info!("[broadcast] 窗口 {label} 销毁：摘掉状态流 Channel");
        tauri::async_runtime::spawn_blocking(move || drop(channel));
    }
}

/// 立刻推一帧（TS `flushState`）。主播模式开关等隐私边界走这条，不排去抖。
///
/// 投完之后的主窗标题栏主题、云刷新调度、回合闪烁是 app 注册的 [`FlushHooks::after_flush`]，顺序同搬迁前；
/// 没注册时只投递。
pub fn flush_now<R: tauri::Runtime>(app: &AppHandle<R>) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    deliver_frame(app, &ctx);
    if let Some(hooks) = app.try_state::<FlushHooks<R>>() {
        (hooks.after_flush)(app, &ctx);
    }
}

/// 建一帧并全局投递（[`flush_now`] 的前半段）。
///
/// 序列化在锁外；投递仍在广播锁内，保证与 seq 同序。全局投递，与窗口数无关（D-4）。
/// C1-09：对 `R: Runtime` 泛型——MockRuntime 下能从「引擎写入」一路测到「窗口收到热帧」。
///
/// 建帧走 app 注册的建帧函数（[`register_serial_frame`]，B1：总线不引用 app）；没注册时记 error、不投递。
pub fn deliver_frame<R: tauri::Runtime>(app: &AppHandle<R>, ctx: &AppContext) {
    let Some(serial_frame) = SERIAL_FRAME.get() else {
        tracing::error!("[broadcast] 建帧函数未注册（app::install_bus_hooks 没跑），这一帧不投递");
        return;
    };
    let mut sf = serial_frame(ctx, false);
    let emits = sf.broadcaster.flush(&sf.frame, &sf.i18n);
    dispatch_via(app, Some(ctx), &emits);
}

/* ─────────────────────────────── 去抖 ─────────────────────────────── */

/// 80 ms 去抖广播（TS `broadcast`）。
///
/// 时序（`tests::broadcast_burst_coalesces_into_one_flush_after_debounce` 锁住）：占槽失败即合并；到点**先放槽**
/// 再建帧，flush 期间的新变化能占到下一拍；到点后的同步活依次是 [`flush_now`]（含 `after_flush`）、`after_broadcast`。
pub fn broadcast<R: tauri::Runtime>(app: &AppHandle<R>) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    if !ctx.runtime().claim_broadcast() {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(
            hm_domain::policy::BROADCAST_DEBOUNCE_MS,
        ))
        .await;
        if let Some(ctx) = handle.try_state::<AppContext>() {
            ctx.runtime().release_broadcast();
        }
        // 建帧 / 投递 / 显隐刷新全是同步活（取锁、序列化、emit、窗口 setter）：放进阻塞池，
        // 不在 tokio 工作线程上同步等锁（C1-07 / S5 的遗留项）。先后仍由广播锁保证
        tauri::async_runtime::spawn_blocking(move || {
            flush_now(&handle);
            if let Some(hooks) = handle.try_state::<FlushHooks<R>>() {
                (hooks.after_broadcast)(&handle);
            }
        });
    });
}

/// 发布已合并的几何设置，并排一次 400 ms 落盘（TS `SettingsStore.setDeferred` 里的定时器）。
/// 状态发布独立于落盘槽：在途写盘合并了后续保存，也不能吞掉窗口需要的最新设置片。
pub fn schedule_settings_flush<R: tauri::Runtime>(app: &AppHandle<R>) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    broadcast(app);
    if !ctx.runtime().claim_settings_flush() {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(
            hm_domain::settings_rules::SETTINGS_WRITE_DEBOUNCE_MS,
        ))
        .await;
        if let Err(error) = tauri::async_runtime::spawn_blocking(move || {
            if let Some(ctx) = handle.try_state::<AppContext>() {
                // 开工时先放去抖槽：写盘期间的新几何变化仍能排下一拍，不能留成未调度的脏值。
                // settings_io 继续串行全部落盘（含退出冲刷），等待它和 fsync 都不占运行线程。
                ctx.runtime().release_settings_flush();
                // 失败已记录且待写状态保留；由下一次定时、备份或退出冲刷重试。
                let _ = ctx.flush_settings();
            }
        })
        .await
        {
            tracing::error!("[settings] 定时落盘任务异常退出：{error}");
        }
    });
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use tauri::test::MockRuntime;
    use tauri::{AppHandle, Manager as _};

    use super::{broadcast, register_flush_hooks, FlushHooks};
    use crate::context::AppContext;
    use hm_domain::policy::BROADCAST_DEBOUNCE_MS;

    /// 钩子记下的每一步：哪个钩子、何时、那一刻去抖槽是否空着。
    #[derive(Debug, Default)]
    struct Probe {
        log: Mutex<Vec<(&'static str, Instant, bool)>>,
    }

    /// 去抖槽此刻是否空着：占得到就是空的，占到了立刻放回，不扰动被测的去抖。
    fn slot_free(ctx: &AppContext) -> bool {
        let free = ctx.runtime().claim_broadcast();
        if free {
            ctx.runtime().release_broadcast();
        }
        free
    }

    fn note(app: &AppHandle<MockRuntime>, what: &'static str, free: bool) {
        app.state::<Probe>()
            .log
            .lock()
            .expect("探针")
            .push((what, Instant::now(), free));
    }

    fn probe_after_flush(app: &AppHandle<MockRuntime>, ctx: &AppContext) {
        note(app, "after_flush", slot_free(ctx));
    }

    fn probe_after_broadcast(app: &AppHandle<MockRuntime>) {
        let free = slot_free(&app.state::<AppContext>());
        note(app, "after_broadcast", free);
    }

    fn probe_log(app: &tauri::App<MockRuntime>) -> Vec<(&'static str, Instant, bool)> {
        app.state::<Probe>().log.lock().expect("探针").clone()
    }

    /// 等探针记满 `n` 条（最多 `within`），再多等三个去抖窗，确认后面没有多出来的 flush。
    fn settle(
        app: &tauri::App<MockRuntime>,
        n: usize,
        within: Duration,
    ) -> Vec<(&'static str, Instant, bool)> {
        let deadline = Instant::now() + within;
        while probe_log(app).len() < n && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(3 * BROADCAST_DEBOUNCE_MS));
        probe_log(app)
    }

    /// P2-2 回归（WP-2C 方案 §5「broadcast 防抖语义」）：flush 改成钩子之后，去抖的合并与时序与搬迁前一致。
    ///
    /// - 80 ms 窗内连发 5 次只 flush 一次，窗口只收一份热帧，且不早于去抖窗；
    /// - 到点先放槽再建帧：`after_flush` 那一刻槽是空的（flush 期间的新变化能占到下一拍）；
    /// - `after_flush`（标题栏 / 云刷新 / 闪烁）先于 `after_broadcast`（悬浮层显隐）；
    /// - 一拍放完之后再广播会排下一拍，同样合并成一次。
    #[test]
    fn broadcast_burst_coalesces_into_one_flush_after_debounce() {
        let (app, _dir) = crate::test_support::mock_app_with_ctx(&["main"]);
        app.manage(Probe::default());
        register_flush_hooks(
            app.handle(),
            FlushHooks {
                after_flush: probe_after_flush,
                after_broadcast: probe_after_broadcast,
            },
        );
        app.state::<AppContext>()
            .engine()
            .install(crate::test_support::test_engine());
        let counts = crate::test_support::count_window_events(
            app.handle(),
            &["main"],
            crate::state::STATE_CHANNEL,
        );

        // 第一拍：去抖窗内连发 5 次
        let started = Instant::now();
        for _ in 0..5 {
            broadcast(app.handle());
        }
        let first = settle(&app, 2, Duration::from_secs(10));
        let steps: Vec<&str> = first.iter().map(|e| e.0).collect();
        assert_eq!(
            steps,
            ["after_flush", "after_broadcast"],
            "5 次合并成一拍；after_flush 先于 after_broadcast"
        );
        assert!(
            first[0].1.duration_since(started) >= Duration::from_millis(BROADCAST_DEBOUNCE_MS),
            "flush 不早于去抖窗"
        );
        assert!(first[0].2, "到点先放槽再建帧：flush 期间槽是空的");
        assert!(first[1].2, "after_broadcast 时槽同样是空的");
        assert_eq!(
            crate::test_support::count(&counts, "main"),
            1,
            "合并后窗口只收一份热帧"
        );

        // 第二拍：放槽之后再广播，排下一拍
        broadcast(app.handle());
        broadcast(app.handle());
        let second = settle(&app, 4, Duration::from_secs(10));
        let steps: Vec<&str> = second.iter().map(|e| e.0).collect();
        assert_eq!(
            steps,
            [
                "after_flush",
                "after_broadcast",
                "after_flush",
                "after_broadcast"
            ],
            "放槽之后的广播排下一拍，同样合并成一次"
        );
    }

    /// 原生面板补记 px/py 后，宿主设置已变、三扇窗仍收不到设置片；几何落盘调度也必须安排广播。
    /// 落盘槽已占用时再次保存仍要发布，不能让 400 ms 合并写吞掉后来的 80 ms 状态更新。
    #[test]
    fn geometry_flush_publishes_latest_settings_while_disk_flush_is_pending() {
        use crate::test_support::{capture_channel, decode_frames};
        use hm_contract::ipc::StreamKind;
        use serde_json::json;

        let labels = ["main", "panel-opp", "panel-deck"];
        let (app, _dir) = crate::test_support::mock_app_with_ctx(&labels);
        let ctx = app.state::<AppContext>();
        ctx.engine().install(crate::test_support::test_engine());
        let captures: Vec<_> = labels
            .iter()
            .map(|label| {
                let (channel, frames) = capture_channel();
                ctx.frame_channels().subscribe(label, channel);
                frames
            })
            .collect();
        super::flush_now(app.handle());
        // 控制落盘槽保持占用，避免靠墙钟抢在 400 ms 定时器前写第二次；广播必须独立工作。
        assert!(ctx.runtime().claim_settings_flush());
        for (key, bounds) in [
            (
                "extraWinOppBounds",
                json!({"x":50,"y":30,"w":420,"h":1320,"px":75,"py":45}),
            ),
            (
                "extraWinOppBounds",
                json!({"x":60,"y":40,"w":420,"h":1320,"px":90,"py":60}),
            ),
            (
                "mainWinBounds",
                json!({"x":100,"y":50,"w":1000,"h":700,"px":150,"py":75}),
            ),
        ] {
            let mut patch = serde_json::Map::from_iter([(key.to_string(), bounds.clone())]);
            assert!(ctx
                .write_settings_ordered(&mut patch, ctx.settings_order().fresh(), true)
                .expect("合并几何"));
            super::schedule_settings_flush(app.handle());
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let received = captures.iter().all(|frames| {
                    decode_frames(frames).iter().rev().any(|(kind, value)| {
                        *kind == StreamKind::Shard && value["settings"][key] == bounds
                    })
                });
                if received {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "落盘仍待调度时，三扇窗也应收到最新 {key}: {bounds}"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(
                !ctx.runtime().claim_settings_flush(),
                "广播不释放或重新占用落盘槽"
            );
        }
        ctx.runtime().release_settings_flush();
        ctx.flush_settings().expect("最终落盘");
    }
}
