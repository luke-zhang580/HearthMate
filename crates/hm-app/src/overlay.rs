//! 悬浮层跟窗、显隐与穿透。
//!
//! 判定全部在 [`hm_domain::policy`]（纯函数，可单测），本模块只做三件事：
//!
//! 1. **跟窗**：把 [`crate::context::ShellState::hs_window_vm`]（DIP）算出的目标矩形贴到窗口上；
//! 2. **显隐**：按 [`hm_domain::policy::overlay_should_show`] 决定全屏层与四个面板的显隐；
//! 3. **穿透**：60 fps 轮询 `GetCursorPos`，对前端上报的可交互矩形做命中测试后
//!    `set_ignore_cursor_events`。锁定态平时直接忽略、连命中测试都不做；**按住 Alt** 时
//!    照常命中测试，光标压在面板上即临时取消穿透，松开恢复（见
//!    [`hm_domain::policy::click_through_should_ignore`]），进出都经 `overlay-peek` 事件告诉前端。
//!
//! # 为什么穿透要轮询光标而不是听 hover
//!
//! 让渲染层自己听 `mouseenter/leave` 再打 `overlay-set-ignore(false/true)`，
//! 这条路在 Tauri/WebView2 上走不通：窗口一旦 `set_ignore_cursor_events(true)`，
//! **鼠标消息根本不会到达 webview**，于是「穿透了 → 收不到 hover → 永远不解除穿透」。
//! 所以命中测试必须在 Rust 侧做（通道 `overlay-set-ignore` 的入参因此改成矩形列表，
//! 见 [`crate::ipc`] 头注释）。
//!
//! # 待真机复验（Windows）
//!
//! - `GetCursorPos` 返回**物理**像素，矩形是逻辑像素：按窗口 `scale_factor` 换算；
//!   多显示器 + 混合 DPI 下 per-monitor DPI 的换算要在真机上核。
//! - 独占全屏（`HsWindowMode::Fullscreen`）下置顶窗画不上去，状态页提示改无边框。
//! - `set_ignore_cursor_events` 在 Windows 上对 `WS_EX_LAYERED` 透明窗的行为需真机确认。

use hm_contract::types::DipRect;
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager as _, PhysicalPosition, PhysicalSize,
};

use crate::context::AppContext;
use hm_contract::hotkey::{PoolHoldBinding, POOL_HOLD_SETTING};
use hm_domain::policy::{self, EXTRA_PANELS};

/// 跟窗目标矩形：跟窗成功就贴炉石客户区，否则回落主显示器工作区。
#[must_use]
pub fn overlay_bounds_target(app: &AppHandle) -> DipRect {
    let fallback = crate::windows::primary_work_area(app);
    let Some(ctx) = app.try_state::<AppContext>() else {
        return fallback;
    };
    let now = hm_data::clock::system_now_ms();
    ctx.with(|c| policy::overlay_target_bounds(c.hs_window_vm.as_ref(), &fallback, now))
}

/// 全屏层是否该显示。
///
/// 对 `R: Runtime` 泛型：显隐读引擎发布的事实，MockRuntime 下有接线测试。
#[must_use]
pub fn overlay_should_show<R: tauri::Runtime>(app: &AppHandle<R>) -> bool {
    overlay_show_facts(app).show
}

/// 显隐判定一次取齐的事实：全屏层显不显示，外加独立面板窗分模式要的两项。
#[derive(Debug, Clone, Copy, Default)]
struct OverlayShowFacts {
    show: bool,
    trackers_in_background: bool,
    battlegrounds: bool,
    arena_drafting: bool,
}

fn overlay_show_facts<R: tauri::Runtime>(app: &AppHandle<R>) -> OverlayShowFacts {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return OverlayShowFacts::default();
    };
    // `Arena.log` 的 `SetDraftMode` 住在 `ArenaStore`（锁外），先取好再进 `Ctx` 锁
    let draft_mode = ctx.stores().arena().draft_mode();
    // 对局那三项读引擎发布的事实（不排引擎线程的队，也不在 `Ctx` 锁内等喂行）
    let facts = ctx.engine().facts();
    let settings = ctx.read_settings(|c| c.settings.typed());
    ctx.with(|c| {
        let (scene_gameplay, arena_drafting) = policy::overlay_scene_flags(
            facts.scene.as_deref(),
            // 内存侧车读到的三选一候选
            facts.arena_has_draft_choices,
            draft_mode.as_deref(),
        );
        let arena_drafting = arena_drafting
            || hm_core::log::arena::arena_ready_deck(
                facts.scene.as_deref(),
                draft_mode.as_deref(),
                facts.in_game,
            );
        // 战棋判定读发布事实里的本局 `game_type`，不在 Ctx 锁内取引擎
        let battlegrounds =
            hm_contract::game_type::is_battlegrounds_type(facts.game_type.as_deref());
        let show = policy::overlay_should_show(&policy::OverlayShowInput {
            overlay_enabled: settings.overlay_enabled,
            overlay_preview: settings.overlay_preview,
            hide_when_hs_exited: policy::hide_overlay_when_hs_exited(
                policy::Platform::current(),
                c.hs_process_running,
            ),
            in_game: facts.in_game,
            scene_gameplay,
            arena_drafting,
            hs_foreground: c.hs_window_vm.as_ref().and_then(|w| w.foreground),
            hs_minimized: c.hs_window_vm.as_ref().and_then(|w| w.minimized),
            hide_when_unfocused: settings.overlay_hide_when_unfocused,
            own_overlay_foreground: c.own_overlay_foreground,
            streamer_mode: settings.streamer_mode,
        });
        OverlayShowFacts {
            show,
            trackers_in_background: trackers_in_background(
                c,
                settings.overlay_hide_when_unfocused,
                settings.overlay_preview,
            ),
            battlegrounds,
            arena_drafting,
        }
    })
}

/// Keep detached trackers interactive when one of HearthMate's own overlay windows has focus,
/// when preview mode is enabled, or when hiding on unfocus is turned off.
pub(crate) fn trackers_in_background(
    c: &crate::context::ShellState,
    overlay_hide_when_unfocused: bool,
    overlay_preview: bool,
) -> bool {
    if !overlay_hide_when_unfocused || overlay_preview {
        return false;
    }
    let foreground = c
        .hs_window
        .as_ref()
        .and_then(|w| w.foreground)
        .or_else(|| c.hs_window_vm.as_ref().and_then(|w| w.foreground));
    foreground == Some(false) && !c.own_overlay_foreground
}

/// 跟窗目标怎么下发：跟窗成功就是炉石客户区的物理像素，否则回落主显示器工作区（逻辑）。
fn overlay_placement_target(app: &AppHandle) -> policy::OverlayPlacement {
    let fallback = crate::windows::primary_work_area(app);
    let Some(ctx) = app.try_state::<AppContext>() else {
        return policy::OverlayPlacement::Logical(fallback);
    };
    let now = hm_data::clock::system_now_ms();
    ctx.with(|c| {
        crate::policy::overlay_placement(
            c.hs_window_vm.as_ref(),
            c.hs_window.as_ref(),
            &fallback,
            now,
        )
    })
}

/// 把全屏透明窗贴到炉石客户区。
///
/// 不贴显示器 workArea：窄边框全屏 + 可见任务栏时 workArea 比游戏矮约 40 px，
/// 而留牌 / 竞技场舞台按窗口 `innerHeight` 算，卡位会整体偏移。贴客户区之后舞台几何自然对齐。
///
/// 跟窗下发**物理**像素：炉石客户区本来就是物理像素；绕一圈逻辑坐标的话 tao 按悬浮层
/// 当前所在屏的缩放换回物理，混合 DPI 下首次贴窗落错。几何缓存同样按物理外框比对。
/// 移到另一块缩放不同的屏时 Windows 会发 `WM_DPICHANGED`、tao 按建议矩形再缩放一次：随后的
/// Resized / ScaleFactorChanged 事件把真实几何写回缓存，下一拍比对不等就再按物理像素贴一次（同屏
/// 内不再换 DPI，一拍收敛）。
pub fn apply_overlay_geometry(app: &AppHandle) {
    let Some(win) = crate::window_handles::overlay_window(app) else {
        return;
    };
    let placement = overlay_placement_target(app);
    let ctx = app.try_state::<AppContext>();
    // 先读几何缓存，缓存缺失才问窗口（跨线程往返主线程）
    let cached = ctx.as_ref().and_then(|c| c.overlay_geom());
    let current = cached.or_else(|| current_physical_geom(&win));
    if current.is_some_and(|g| policy::overlay_placement_matches(&g, &placement)) {
        return;
    }
    // 显示器刚被拔掉 / 窗口正在销毁：保留上次几何，不要把异常抛回广播链
    let applied = match &placement {
        policy::OverlayPlacement::Physical {
            x,
            y,
            width,
            height,
            ..
        } => win
            .set_position(PhysicalPosition::new(*x, *y))
            .map_err(|e| ("移动", e))
            .and_then(|()| {
                win.set_size(PhysicalSize::new(*width, *height))
                    .map_err(|e| ("缩放", e))
            }),
        policy::OverlayPlacement::Logical(target) => win
            .set_position(LogicalPosition::new(target.x, target.y))
            .map_err(|e| ("移动", e))
            .and_then(|()| {
                win.set_size(LogicalSize::new(target.width, target.height))
                    .map_err(|e| ("缩放", e))
            }),
    };
    if let Err((what, e)) = applied {
        tracing::warn!("[overlay] 跟窗{what}失败：{e}");
        return;
    }
    // 设完即写缓存（Moved / Resized 事件随后还会再校一次）
    if let Some(ctx) = ctx {
        // 缩放取「设几何之后」的缓存值：换屏时 ScaleFactorChanged 事件可能已在设几何期间写进来；
        // 窗口 getter 在锁外问（它要往返主线程）
        let fallback_scale = cached
            .map(|g| g.scale)
            .or_else(|| win.scale_factor().ok())
            .unwrap_or(1.0);
        let visible = cached.is_some_and(|g| g.visible);
        ctx.update_overlay_geom(|g| {
            let scale = g
                .as_ref()
                .map(|cur| cur.scale)
                .filter(|s| s.is_finite() && *s > 0.0)
                .unwrap_or(fallback_scale);
            *g = Some(overlay_geom_after(&placement, scale, visible));
        });
    }
}

/// 设完几何后的缓存值：物理目标原样记物理外框；逻辑目标按 `scale` 换算（同 tao）。
fn overlay_geom_after(
    placement: &policy::OverlayPlacement,
    scale: f64,
    visible: bool,
) -> policy::OverlayGeom {
    match placement {
        policy::OverlayPlacement::Physical {
            x,
            y,
            width,
            height,
            ..
        } => policy::OverlayGeom {
            visible,
            scale,
            x: *x,
            y: *y,
            width: *width,
            height: *height,
        },
        policy::OverlayPlacement::Logical(target) => {
            policy::OverlayGeom::from_logical(target, scale, visible)
        }
    }
}

/// 窗口此刻的物理几何（建窗时与几何缓存缺失时用；要往返主线程）。
pub(crate) fn current_physical_geom(win: &tauri::WebviewWindow) -> Option<policy::OverlayGeom> {
    let scale = win.scale_factor().ok()?;
    let pos = win.outer_position().ok()?;
    let size = win.inner_size().ok()?;
    Some(policy::OverlayGeom {
        visible: false,
        scale,
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
    })
}

/// 刷新全屏层与四个面板的显隐。
///
/// 全屏层该显示却不存在时经补建闸门处理（[`request_overlay_rebuild`]）——
/// 窗口崩过之后不靠用户重启应用，WebView2 反复崩溃时也不会每拍建一次窗。
pub fn update_overlay_visibility(app: &AppHandle) {
    let facts = overlay_show_facts(app);
    let show = facts.show;
    // 独立面板窗按对局模式分窗显隐：非本模式的那几扇收起，不留空白置顶窗
    for (panel, visible) in extra_panel_visibility(facts) {
        if let Some(w) = app.get_webview_window(panel.label()) {
            crate::windows::apply_window_visibility(&w, visible);
        }
    }
    let Some(win) = crate::window_handles::overlay_window(app) else {
        if show {
            request_overlay_rebuild(app, show);
        }
        return;
    };
    // 先贴窗再显隐：show 之前就位，避免用户看到一帧旧位置
    if show {
        apply_overlay_geometry(app);
    }
    crate::windows::apply_window_visibility(&win, show);
    // show 之后窗口才 realize，此刻才能安全地下发穿透态（见 apply_overlay_ignore 的注释）
    if show {
        sync_overlay_ignore_after_show(app);
    }
}

/// 四扇独立面板窗各自该不该显示：各按 [`policy::extra_panel_should_show`] 分模式，
/// 不与全屏层共用同一个 `show`。
fn extra_panel_visibility(facts: OverlayShowFacts) -> [(policy::ExtraPanel, bool); 4] {
    let panels = policy::ExtraPanelShowInput {
        overlay_show: facts.show,
        battlegrounds: facts.battlegrounds,
        arena_drafting: facts.arena_drafting,
        trackers_in_background: facts.trackers_in_background,
    };
    EXTRA_PANELS.map(|panel| (panel, policy::extra_panel_should_show(panel, &panels)))
}

fn is_quitting(app: &AppHandle) -> bool {
    app.try_state::<AppContext>()
        .is_some_and(|ctx| ctx.with(|c| c.is_quitting))
}

/// 悬浮层「该显示却没有窗口」/ 窗口被销毁：经 [`policy::WindowRecovery`] 决定怎么补建。
///
/// 冷启动第一扇立即建；之后的丢失 400 ms 防抖、60 s 内至多 5 次；超预算只记一条日志。
pub fn request_overlay_rebuild(app: &AppHandle, should_show: bool) {
    use policy::{LostWindow, RecoveryPlan};
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let quitting = ctx.with(|c| c.is_quitting);
    let now = hm_data::clock::system_now_ms();
    let plan = ctx
        .recovery()
        .on_lost(LostWindow::Overlay, quitting, should_show, now);
    match plan {
        RecoveryPlan::CreateNow => {
            if let Err(e) = crate::windows::create_overlay_window(app) {
                tracing::warn!("[overlay] 创建失败：{e}");
            }
        }
        RecoveryPlan::Schedule(ms) => {
            tracing::warn!("[overlay] 悬浮层窗口丢失，{ms} ms 后补建");
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                let Some(ctx) = handle.try_state::<AppContext>() else {
                    return;
                };
                ctx.recovery().fire_overlay();
                if is_quitting(&handle) || crate::window_handles::overlay_window(&handle).is_some()
                {
                    return;
                }
                if !overlay_should_show(&handle) {
                    tracing::info!("[overlay] 补建取消：{}", policy::SKIP_NOT_WANTED);
                    return;
                }
                match crate::windows::create_overlay_window(&handle) {
                    Ok(()) => update_overlay_visibility(&handle),
                    Err(e) => tracing::warn!("[overlay] 补建失败：{e}"),
                }
            });
        }
        RecoveryPlan::AlreadyPending => {}
        RecoveryPlan::Skip(reason) => {
            if reason == policy::SKIP_STORM {
                if ctx.recovery().should_log_storm() {
                    tracing::error!("[overlay] 悬浮层不再补建：{reason}");
                }
            } else {
                tracing::debug!("[overlay] 悬浮层不补建：{reason}");
            }
        }
    }
}

/// 下发穿透状态。
///
/// `ignore` 是前端请求的值；锁定态压过它（锁定 + Alt 临时交互期间前端请求不生效，
/// 见 [`policy::overlay_ignore_from_request`]）。与**窗口上已生效的**值相同时不重复下发。
///
/// # 未显示的窗口一律不下发
///
/// Linux/GTK 上对尚未 realize（没 `show()` 过）的窗口调 `set_ignore_cursor_events`，
/// tao 会在 GTK 的 `extern "C"` 回调里 `unwrap()` 一个 `None` 并 abort 整个进程
/// （实测：`tao-0.35.3/src/platform_impl/linux/event_loop.rs:457`）。
/// 所以这里只更新期望值，真正的下发推迟到 [`sync_overlay_ignore_after_show`]。
pub fn apply_overlay_ignore<R: tauri::Runtime>(app: &AppHandle<R>, ignore: bool) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let peek = ctx.overlay_peek();
    let locked = ctx.read_settings(|c| c.settings.click_through_locked());
    let left_widget = ctx.with(|c| {
        // With direct click targets, only the native cursor sample can decide whether to pass through.
        if locked && !c.overlay_direct_rects.is_empty() {
            return false;
        }
        let prev = c.overlay_ignoring;
        c.overlay_ignoring =
            policy::overlay_ignore_from_request(locked, peek, ignore, c.overlay_ignoring);
        !prev && c.overlay_ignoring
    });
    sync_overlay_ignore_after_show(app);
    if left_widget {
        notify_overlay_state(app, hm_contract::ipc::events::OVERLAY_CURSOR_LEAVE, true);
    }
}

/// 轮询算出的穿透结论直接作期望值下发（锁定与 Alt 已在 [`policy::click_through_decision`] 里算过，
/// 不能再过一遍「锁定即穿透」——那样 Alt 临时交互永远生效不了）。
fn apply_polled_ignore<R: tauri::Runtime>(app: &AppHandle<R>, ignore: bool) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let left_widget = ctx.with(|c| {
        let prev = c.overlay_ignoring;
        c.overlay_ignoring = ignore;
        !prev && ignore
    });
    sync_overlay_ignore_after_show(app);
    if left_widget {
        notify_overlay_state(app, hm_contract::ipc::events::OVERLAY_CURSOR_LEAVE, true);
    }
}

/// 把期望的穿透态真正下发到窗口上。窗口不存在 / 还没显示时是空操作。
///
/// 对 `R: Runtime` 泛型：穿透兜底（[`force_click_through`]）的下发要能在 MockRuntime 下接线测试。
pub fn sync_overlay_ignore_after_show<R: tauri::Runtime>(app: &AppHandle<R>) {
    let Some(win) = crate::window_handles::overlay_window(app) else {
        return;
    };
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    // 可见性读几何缓存（穿透轮询每拍都走到这里，不能每拍问一次主线程）
    let visible = ctx
        .overlay_geom()
        .map_or_else(|| win.is_visible().unwrap_or(false), |g| g.visible);
    if !visible {
        return;
    }
    // 比对 → 下发 → 记账同一把小锁：命令线程与 60 fps 轮询并发下发时，
    // 投递顺序 = 记账顺序，已生效值不会与窗口实际状态错开
    if let Some(Err(e)) = ctx.apply_overlay_ignore_with(|next| win.set_ignore_cursor_events(next)) {
        tracing::warn!("[overlay] 穿透下发失败：{e}");
    }
}

/// 炉石没在跑、悬浮层也不可见时的穿透轮询节拍。
///
/// 这时每拍都是空操作（[`click_through_tick`] 见不可见即返回），60 fps 只是白白唤醒；
/// 降到 4 Hz 后，炉石一起来或悬浮层一显示，最迟一个慢拍（≤ 250 ms）就回到 16 ms。
const CLICK_THROUGH_IDLE_POLL_MS: u64 = 250;

/// 穿透轮询下一拍的间隔。
///
/// 只要**炉石在跑或悬浮层可见**就保持 60 fps：
/// - 炉石在跑：悬浮层随时会（重新）显示，显示后不能留一段慢拍吃鼠标的空窗；
/// - 悬浮层可见（如 `overlayPreview` 下炉石没开）：用户正在点悬浮层，命中测试照旧。
///
/// 非 Windows 平台进程探测恒判「在跑」（[`crate::hs_path::hs_process_running_from_probe`]），
/// 节拍与改动前一致。悬浮层显隐逻辑不读这里，只读不改。
#[must_use]
fn click_through_poll_ms(hs_running: bool, overlay_visible: bool) -> u64 {
    if hs_running || overlay_visible {
        policy::CLICK_THROUGH_POLL_MS
    } else {
        CLICK_THROUGH_IDLE_POLL_MS
    }
}

/// 启动 60 fps 穿透命中测试轮询。
///
/// 锁定态没按 Alt 时直接忽略（连 `GetCursorPos` 都不调）；读不到光标时保持穿透（fail-open 到游戏可操作）。
/// 炉石没在跑且悬浮层不可见时降到 `CLICK_THROUGH_IDLE_POLL_MS` 一拍（见 `click_through_poll_ms`）；
/// 慢拍里命中测试照跑一拍，只是拉长间隔。
///
/// 每拍经 [`crate::supervise::Supervisor::tick`] 隔离 panic：panic 后**先强制下发一次
/// `ignore = true`**（循环恰好死在「不穿透」态时整屏吃鼠标、游戏点不动），再按退避重启。
pub fn spawn_click_through_loop(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_millis(
            policy::CLICK_THROUGH_POLL_MS,
        ));
        // 退避 / 休眠唤醒后不补拍：默认 Burst 会以 0 间隔连打一串命中测试
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut binding = (String::new(), None);
        let mut dismiss_sample = None;
        loop {
            ticker.tick().await;
            let Some(beat) = click_through_beat(&handle, || {
                click_through_tick(&handle, &mut binding, &mut dismiss_sample)
            }) else {
                return;
            };
            if let Some(backoff_ms) = beat.backoff_ms {
                crate::bus::broadcast(&handle);
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
            }
            // 慢拍：下一拍推到 period_ms 之后，此后 interval 仍按 16 ms 走——
            // 下一拍读到炉石在跑 / 悬浮层可见就不再推，自然回到 60 fps
            if beat.period_ms > policy::CLICK_THROUGH_POLL_MS {
                ticker.reset_after(std::time::Duration::from_millis(beat.period_ms));
            }
        }
    });
}

/// 穿透循环一拍的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClickThroughBeat {
    /// 下一拍的间隔：在这一拍**之前**按炉石进程与悬浮层可见性定好。
    period_ms: u64,
    /// 这一拍 panic 了：兜底已强制回到穿透，循环先退避这么久。
    backoff_ms: Option<u64>,
}

/// 穿透循环的一拍（从 [`spawn_click_through_loop`] 抽出，MockRuntime 下可驱动）：先定下一拍间隔
/// （[`click_through_poll_ms`]），再经 [`click_through_step`] 跑 `tick`，panic 时兜底
/// [`force_click_through`]。应用正在退出时返回 `None`（循环结束）；上下文未装配时
/// 这一拍什么都不做（按 60 fps 等下一拍）。
pub(crate) fn click_through_beat<R: tauri::Runtime>(
    handle: &AppHandle<R>,
    tick: impl FnOnce(),
) -> Option<ClickThroughBeat> {
    let Some(ctx) = handle.try_state::<AppContext>() else {
        return Some(ClickThroughBeat {
            period_ms: policy::CLICK_THROUGH_POLL_MS,
            backoff_ms: None,
        });
    };
    let (quitting, hs_running) = ctx.with(|c| (c.is_quitting, c.hs_process_running));
    if quitting {
        return None;
    }
    // 下一拍间隔在这一拍前定好（几何缓存一把小锁）
    let overlay_visible = ctx.overlay_geom().is_some_and(|g| g.visible);
    let period_ms = click_through_poll_ms(hs_running, overlay_visible);
    let backoff_ms = click_through_step(ctx.supervisor(), ctx.now_ms(), tick, || {
        force_click_through(handle);
    });
    Some(ClickThroughBeat {
        period_ms,
        backoff_ms,
    })
}

/// 穿透轮询的「一拍 + panic 兜底」（从循环里抽出来，以便测试注入 panic）。
///
/// `tick` 经监督器隔离 panic；panic 了就**先强制回到穿透**（`fallback`，生产是
/// [`force_click_through`]：循环恰好死在「不穿透」态时整屏吃鼠标、游戏点不动），再交回退避时长。
/// 兜底下发本身也可能再 panic（窗口正在销毁等）：同样接住，不让循环整条死掉。
pub(crate) fn click_through_step(
    supervisor: &crate::supervise::Supervisor,
    now_ms: i64,
    tick: impl FnOnce(),
    fallback: impl FnOnce(),
) -> Option<u64> {
    use crate::supervise::{LoopId, Tick};
    match supervisor.tick(LoopId::ClickThrough, now_ms, tick) {
        Tick::Ok(()) => None,
        Tick::Panicked { backoff_ms } => {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(fallback));
            Some(backoff_ms)
        }
    }
}

/// 穿透轮询的一拍。
///
/// **只读几何缓存**：旧实现每拍 `is_visible` / `scale_factor` / `outer_position` /
/// `inner_size` 四次跨线程往返主线程，主线程一卡穿透就跟着停。
fn click_through_tick<R: tauri::Runtime>(
    handle: &AppHandle<R>,
    binding: &mut (String, Option<PoolHoldBinding>),
    dismiss_sample: &mut Option<(u64, [i16; 2])>,
) {
    let (played_pool, outside) =
        click_through_tick_with(handle, alt_key_down, cursor_position, |raw, alt| {
            if binding.0 != raw {
                raw.clone_into(&mut binding.0);
                binding.1 = PoolHoldBinding::parse(raw);
            }
            binding
                .1
                .is_some_and(|binding| binding.held(alt, physical_key_down))
        });
    let Some(request) = played_pool else {
        *dismiss_sample = None;
        return;
    };
    const ESCAPE: i32 = 0x1b;
    let sample = [
        physical_key_state(primary_mouse_button()),
        physical_key_state(ESCAPE),
    ];
    let Some((previous_request, previous)) = dismiss_sample.replace((request, sample)) else {
        return;
    };
    if previous_request != request {
        return;
    }
    // A short press may finish between polls. The recent-press bit can help
    // in that case, but Windows lets another process consume it first.
    let just_pressed = |key: usize| previous[key] >= 0 && (sample[key] < 0 || sample[key] & 1 != 0);
    // Poll only while a played-card grid is open. A game click reaches the
    // game normally. Clicks delivered to the overlay already have a DOM handler.
    let outside_click = outside && just_pressed(0);
    let escape = just_pressed(1);
    if outside_click || escape {
        let event = hm_contract::ipc::events::OVERLAY_PLAYED_POOL_DISMISS;
        let payload = serde_json::json!({
            "request": request,
            "escape": !outside_click,
        });
        if let Err(err) =
            crate::bus::emit_to_window(handle, hm_domain::labels::OVERLAY_LABEL, event, payload)
        {
            tracing::debug!("[overlay] {event} 投递失败：{err}");
        }
    }
}

/// [`click_through_tick`] 的本体，Alt 键态与光标位置经参数读入（测试替身注入）。
fn click_through_tick_with<R: tauri::Runtime>(
    handle: &AppHandle<R>,
    read_alt: impl FnOnce() -> bool,
    read_cursor: impl FnOnce() -> Option<(f64, f64)>,
    read_pool_hold: impl FnOnce(&str, bool) -> bool,
) -> (Option<u64>, bool) {
    let Some(ctx) = handle.try_state::<AppContext>() else {
        return (None, false);
    };
    let geom = ctx.overlay_geom();
    let visible = geom.is_some_and(|g| g.visible);
    let alt = visible && read_alt();
    let (locked, held) = ctx.read_settings(|c| {
        (
            c.settings.click_through_locked(),
            visible && read_pool_hold(c.settings.text(POOL_HOLD_SETTING), alt),
        )
    });
    if ctx.set_overlay_pool_held(held) {
        notify_pool_hold(handle, held);
    }
    if !visible {
        return (None, false);
    }
    let direct_only = locked && !alt;
    let has_targets = !direct_only || ctx.with(|c| !c.overlay_direct_rects.is_empty());
    let cursor = if has_targets { read_cursor() } else { None };
    let (decision, played_pool) = ctx.with(|c| {
        let rects = if direct_only {
            &c.overlay_direct_rects
        } else {
            &c.overlay_rects
        };
        (
            policy::click_through_decision(geom.as_ref(), false, alt, rects, cursor),
            c.overlay_played_pool,
        )
    });
    let Some(ignore) = decision else {
        return (None, false);
    };
    // 先切换临时交互态再下发：命令线程据此决定是否理会前端的穿透请求
    let peek = policy::alt_peek_active(locked, alt, ignore);
    if ctx.set_overlay_peek(peek) {
        notify_overlay_state(handle, policy::OVERLAY_PEEK_CHANNEL, peek);
    }
    // 下发自带去重，只有状态真变了才真的打到窗口上
    apply_polled_ignore(handle, ignore);
    (played_pool, ignore && cursor.is_some())
}

/// The click-through window cannot reliably receive its own key-up or mouse-out events.
fn notify_overlay_state<R: tauri::Runtime>(app: &AppHandle<R>, event: &str, active: bool) {
    if let Err(e) = crate::bus::emit_to_window(app, hm_domain::labels::OVERLAY_LABEL, event, active)
    {
        tracing::debug!("[overlay] {event} 投递失败：{e}");
    }
}

fn notify_pool_hold<R: tauri::Runtime>(app: &AppHandle<R>, active: bool) {
    let event = hm_contract::ipc::events::OVERLAY_POOL_HOLD;
    notify_overlay_state(app, event, active);
    for panel in EXTRA_PANELS {
        let label = panel.label();
        if app.get_webview_window(label).is_some() {
            if let Err(err) = crate::bus::emit_to_window(app, label, event, active) {
                tracing::debug!("[overlay] {event} 投递失败：{err}");
            }
        }
    }
}

/// 强制回到「穿透」（穿透循环 panic 后的兜底）：把期望值与已生效值一起重置后下发，绕过去重。
///
/// 期望值只改这一次：锁定态 / 前端上报在下一拍照常接管。对 `R: Runtime` 泛型。
pub fn force_click_through<R: tauri::Runtime>(app: &AppHandle<R>) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    ctx.with(|c| {
        c.overlay_ignoring = true;
        c.overlay_ignoring_applied = None;
    });
    // 兜底回到穿透即退出 Alt 临时交互态（前端据此收起 Alt 唤出的说明）
    if ctx.set_overlay_peek(false) {
        notify_overlay_state(app, policy::OVERLAY_PEEK_CHANNEL, false);
    }
    if ctx.set_overlay_pool_held(false) {
        notify_pool_hold(app, false);
    }
    sync_overlay_ignore_after_show(app);
}

/// 屏幕坐标下的光标位置（**物理像素**）。读不到返回 `None`。
#[cfg(windows)]
#[must_use]
pub fn cursor_position() -> Option<(f64, f64)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

    let mut pt = POINT { x: 0, y: 0 };
    // SAFETY: 前置条件——
    // - `pt` 是本函数栈上的有效 POINT，生命周期覆盖整个调用；
    // - GetCursorPos 只写这 8 个字节，不保存指针；
    // - 失败时返回 0 且不触碰 `pt`，我们据此回 None，不读未初始化值（POINT 已初始化为 0）。
    let ok = unsafe { GetCursorPos(&raw mut pt) };
    if ok == 0 {
        return None;
    }
    Some((f64::from(pt.x), f64::from(pt.y)))
}

/// Linux 占位：返回「读不到」而非 panic。
///
/// 后果是 Linux 上悬浮层恒穿透——开发宿主上正是想要的（不挡住别的窗口）。
#[cfg(not(windows))]
#[must_use]
pub fn cursor_position() -> Option<(f64, f64)> {
    None
}

/// Alt（左右任一）此刻是否按着。
///
/// 悬浮层窗口不抢焦点，键盘消息到不了它；`GetAsyncKeyState` 读的是全局物理键态，
/// 与哪个窗口在前台无关。最高位 = 当前按下。
#[cfg(windows)]
#[must_use]
pub fn alt_key_down() -> bool {
    physical_key_down(PoolHoldBinding::ALT)
}

#[cfg(windows)]
fn physical_key_down(key: i32) -> bool {
    physical_key_state(key) < 0
}

#[cfg(windows)]
fn physical_key_state(key: i32) -> i16 {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

    // SAFETY: GetAsyncKeyState 只读一个虚拟键码的全局键态，不接收指针、
    // 不保存状态，任何线程调用都安全；返回值为 i16，最高位（负数）表示此刻按下。
    unsafe { GetAsyncKeyState(key) }
}

#[cfg(windows)]
fn primary_mouse_button() -> i32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
    // SAFETY: SM_SWAPBUTTON only reads the current mouse button mapping.
    if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
        0x02
    } else {
        0x01
    }
}

/// Linux 占位：恒「没按」——Linux 上锁定态本来就恒穿透（读不到光标），Alt 没有意义。
#[cfg(not(windows))]
#[must_use]
pub fn alt_key_down() -> bool {
    false
}

#[cfg(not(windows))]
fn physical_key_down(_key: i32) -> bool {
    false
}

#[cfg(not(windows))]
fn physical_key_state(_key: i32) -> i16 {
    0
}

#[cfg(not(windows))]
fn primary_mouse_button() -> i32 {
    0x01
}

#[cfg(test)]
mod tests {
    use tauri::Manager as _;

    use super::cursor_position;
    use crate::context::AppContext;
    use crate::test_support::mock_app_with_ctx;
    use hm_core::overlay_vm::OverlayRectVM;
    use hm_domain::policy::{OverlayGeom, CLICK_THROUGH_POLL_MS};

    /// 几何缓存：原点 (0, 0)、100 × 100、缩放 1（物理 = 逻辑）。
    fn set_geom(ctx: &AppContext, visible: bool) {
        ctx.update_overlay_geom(|g| {
            *g = Some(OverlayGeom::from_logical(
                &hm_contract::types::DipRect {
                    x: 0.0,
                    y: 0.0,
                    width: 100.0,
                    height: 100.0,
                },
                1.0,
                visible,
            ));
        });
    }

    /// 写锁定态（只改内存）；同时标记引导已完成，免得首启预览的临时解锁盖过它。
    fn set_locked(ctx: &AppContext, locked: bool) {
        let mut patch = serde_json::Map::new();
        patch.insert(
            "clickThroughLocked".to_string(),
            serde_json::Value::Bool(locked),
        );
        patch.insert("onboardingDone".to_string(), serde_json::Value::Bool(true));
        ctx.with_settings_mut(|c| c.settings.set_deferred(&patch));
        assert_eq!(
            ctx.read_settings(|c| c.settings.click_through_locked()),
            locked
        );
    }

    fn ignoring(ctx: &AppContext) -> (bool, Option<bool>) {
        ctx.with(|c| (c.overlay_ignoring, c.overlay_ignoring_applied))
    }

    /// 显示后的下发经 `apply_overlay_ignore_with` 记下已生效值（比对 → 下发 → 记账同锁的原子性见
    /// `context::tests::overlay_ignore_compare_send_record_is_atomic`）；窗口未显示时不下发（GTK 上会 abort）。
    #[test]
    fn sync_after_show_records_the_applied_ignore_only_when_visible() {
        let (app, _dir) = mock_app_with_ctx(&["overlay"]);
        let ctx = app.state::<AppContext>();
        ctx.with(|c| {
            c.overlay_ignoring = true;
            c.overlay_ignoring_applied = None;
        });
        set_geom(&ctx, false);
        super::sync_overlay_ignore_after_show(app.handle());
        assert_eq!(ignoring(&ctx), (true, None), "未显示的窗口不下发");
        set_geom(&ctx, true);
        super::sync_overlay_ignore_after_show(app.handle());
        assert_eq!(ignoring(&ctx), (true, Some(true)));
        ctx.with(|c| c.overlay_ignoring = false);
        super::sync_overlay_ignore_after_show(app.handle());
        assert_eq!(ignoring(&ctx), (false, Some(false)), "期望值变了才再下发");
    }

    /// 穿透循环的一拍经监督器跑 `tick`；panic 的兜底是 `force_click_through`（期望值与
    /// 已生效值一起回到「忽略鼠标」）并交回退避；正常一拍照跑、不退避；退出中循环结束、不再跑。
    #[test]
    fn click_through_beat_falls_back_to_force_click_through() {
        let (app, _dir) = mock_app_with_ctx(&["overlay"]);
        let ctx = app.state::<AppContext>();
        ctx.with(|c| {
            c.overlay_ignoring = false;
            c.overlay_ignoring_applied = Some(false);
            c.hs_process_running = true;
        });
        set_geom(&ctx, true);
        let ran = std::cell::Cell::new(false);
        let beat = super::click_through_beat(app.handle(), || ran.set(true)).expect("没在退出");
        assert!(ran.get(), "正常一拍要跑");
        assert_eq!(beat.backoff_ms, None, "正常一拍不退避");
        assert_eq!(ignoring(&ctx), (false, Some(false)), "正常一拍不触发兜底");
        let beat = super::click_through_beat(app.handle(), || panic!("注入：穿透一拍 panic"))
            .expect("没在退出");
        assert!(beat.backoff_ms.is_some(), "panic 之后要退避");
        assert_eq!(
            ignoring(&ctx),
            (true, Some(true)),
            "兜底要把期望值与已生效值一起改回「忽略鼠标」并真的下发"
        );
        ctx.with(|c| c.is_quitting = true);
        assert!(
            super::click_through_beat(app.handle(), || panic!("退出中不该再跑这一拍")).is_none(),
            "退出中循环结束"
        );
    }

    /// 下一拍间隔按**这一拍之前**的炉石进程与悬浮层可见性定（读 `hs_process_running` 与几何缓存）；
    /// 只有两者都否才降频。
    #[test]
    fn click_through_beat_picks_the_next_period_before_the_tick() {
        let (app, _dir) = mock_app_with_ctx(&["overlay"]);
        let ctx = app.state::<AppContext>();
        ctx.with(|c| c.hs_process_running = false);
        set_geom(&ctx, false);
        let beat =
            super::click_through_beat(app.handle(), || set_geom(&ctx, true)).expect("没在退出");
        assert_eq!(
            beat.period_ms,
            super::CLICK_THROUGH_IDLE_POLL_MS,
            "炉石没在跑、悬浮层不可见：降频（按这一拍之前的状态）"
        );
        let beat = super::click_through_beat(app.handle(), || {}).expect("没在退出");
        assert_eq!(
            beat.period_ms, CLICK_THROUGH_POLL_MS,
            "悬浮层可见照旧 60 fps"
        );
        set_geom(&ctx, false);
        ctx.with(|c| c.hs_process_running = true);
        let beat = super::click_through_beat(app.handle(), || {}).expect("没在退出");
        assert_eq!(beat.period_ms, CLICK_THROUGH_POLL_MS, "炉石在跑照旧 60 fps");
    }

    /// 炉石没在跑**且**悬浮层不可见才降频；任一为真都是 16 ms。慢拍不超过 250 ms，
    /// 炉石启动后最迟一个慢拍回到 60 fps。
    #[test]
    fn click_through_poll_slows_only_when_hs_down_and_overlay_hidden() {
        use super::click_through_poll_ms;
        assert_eq!(click_through_poll_ms(true, true), CLICK_THROUGH_POLL_MS);
        assert_eq!(
            click_through_poll_ms(true, false),
            CLICK_THROUGH_POLL_MS,
            "炉石在跑"
        );
        assert_eq!(
            click_through_poll_ms(false, true),
            CLICK_THROUGH_POLL_MS,
            "悬浮层可见（预览）照旧 60 fps"
        );
        let idle = click_through_poll_ms(false, false);
        assert!(idle > CLICK_THROUGH_POLL_MS, "空闲要降频");
        assert!(idle <= 250, "炉石启动后须 250 ms 内恢复 16 ms 轮询");
    }

    #[cfg(not(windows))]
    #[test]
    fn linux_cursor_is_unavailable_not_panicking() {
        assert!(cursor_position().is_none());
        assert!(!super::alt_key_down(), "Linux 占位恒「没按」");
    }

    /// 四扇独立面板窗各按 `extra_panel_should_show` 分模式显隐，不与全屏层共用同一个 `show`。
    #[test]
    fn extra_panel_windows_use_per_mode_visibility() {
        use super::{extra_panel_visibility, OverlayShowFacts};
        use hm_domain::policy::{ExtraPanel, EXTRA_PANELS};
        let vis = |show: bool, battlegrounds: bool, arena_drafting: bool, panel: ExtraPanel| {
            extra_panel_visibility(OverlayShowFacts {
                show,
                battlegrounds,
                arena_drafting,
                trackers_in_background: false,
            })
            .into_iter()
            .find(|(p, _)| *p == panel)
            .map(|(_, v)| v)
            .expect("四扇面板都有结论")
        };
        // 构筑局：只出卡组与对手两扇
        assert!(vis(true, false, false, ExtraPanel::Deck));
        assert!(vis(true, false, false, ExtraPanel::Opp));
        assert!(
            !vis(true, false, false, ExtraPanel::Bg),
            "构筑局里战棋窗又跟着全屏层显示"
        );
        assert!(!vis(true, false, false, ExtraPanel::Arena));
        let background = extra_panel_visibility(OverlayShowFacts {
            show: true,
            trackers_in_background: true,
            ..OverlayShowFacts::default()
        });
        assert!(background.iter().all(|(_, show)| !show));
        // 战棋局：只出战棋窗
        assert!(vis(true, true, false, ExtraPanel::Bg));
        assert!(!vis(true, true, false, ExtraPanel::Deck));
        // 竞技场选秀：只出竞技场窗
        assert!(vis(true, false, true, ExtraPanel::Arena));
        assert!(!vis(true, false, true, ExtraPanel::Opp));
        // 全屏层不显示：一律收起
        for panel in EXTRA_PANELS {
            assert!(!vis(false, true, true, panel), "{panel:?}");
        }
    }

    /// 轮询结论直接作期望值（锁定 + Alt + 光标压在面板上即临时解除穿透，不被「锁定即穿透」压回），
    /// 进出临时交互态先于下发切换；锁定没按 Alt 时只看已使用牌及其候选面板。前端请求走
    /// `overlay_ignore_from_request`：锁定时压回穿透，Alt 临时交互期间不理会。
    #[test]
    fn polled_decision_bypasses_lock_and_tracks_peek() {
        let (app, _dir) = mock_app_with_ctx(&["overlay"]);
        let ctx = app.state::<AppContext>();
        set_geom(&ctx, true);
        ctx.with(|c| {
            c.overlay_rects = vec![OverlayRectVM {
                x: 10.0,
                y: 10.0,
                w: 20.0,
                h: 20.0,
            }];
            c.overlay_ignoring = true;
            c.overlay_ignoring_applied = Some(true);
        });
        let on_panel = || Some((15.0, 15.0));
        set_locked(&ctx, true);
        super::click_through_tick_with(
            app.handle(),
            || false,
            || panic!("锁定且没按 Alt 不该读光标"),
            |_, alt| alt,
        );
        assert_eq!(ignoring(&ctx), (true, Some(true)));
        assert!(!ctx.overlay_peek());
        // 锁定 + Alt + 光标压在面板上：临时解除穿透
        super::click_through_tick_with(app.handle(), || true, on_panel, |_, alt| alt);
        assert_eq!(
            ignoring(&ctx),
            (false, Some(false)),
            "轮询结论被锁定态压回了穿透"
        );
        assert!(ctx.overlay_peek(), "进入 Alt 临时交互态");
        // 临时交互期间前端的穿透请求不生效
        super::apply_overlay_ignore(app.handle(), true);
        assert_eq!(
            ignoring(&ctx),
            (false, Some(false)),
            "Alt 期间前端请求盖回了穿透"
        );
        // 松开 Alt：回到穿透、退出临时态
        super::click_through_tick_with(app.handle(), || false, || None, |_, alt| alt);
        assert_eq!(ignoring(&ctx), (true, Some(true)));
        assert!(!ctx.overlay_peek(), "退出 Alt 临时交互态");
        // 锁定时前端请求「不穿透」被压回
        super::apply_overlay_ignore(app.handle(), false);
        assert_eq!(ignoring(&ctx), (true, Some(true)));
        ctx.with(|c| {
            c.overlay_direct_rects = vec![OverlayRectVM {
                x: 20.0,
                y: 20.0,
                w: 10.0,
                h: 10.0,
            }];
        });
        super::click_through_tick_with(app.handle(), || false, on_panel, |_, _| true);
        assert_eq!(ignoring(&ctx), (true, Some(true)));
        super::click_through_tick_with(app.handle(), || false, || Some((25.0, 25.0)), |_, _| true);
        assert_eq!(ignoring(&ctx), (false, Some(false)));
        assert!(!ctx.overlay_peek());
        super::apply_overlay_ignore(app.handle(), true);
        assert_eq!(ignoring(&ctx), (false, Some(false)));
        // 未锁定：Alt 不影响穿透判定，前端请求照收
        set_locked(&ctx, false);
        super::click_through_tick_with(app.handle(), || true, on_panel, |_, alt| alt);
        assert_eq!(ignoring(&ctx), (false, Some(false)));
        assert!(!ctx.overlay_peek(), "未锁定没有临时交互态");
        super::apply_overlay_ignore(app.handle(), true);
        assert_eq!(ignoring(&ctx), (true, Some(true)));
    }

    #[test]
    fn trackers_in_background_respects_hide_when_unfocused_and_preview_mode() {
        let (app, _dir) = mock_app_with_ctx(&["overlay"]);
        let ctx = app.state::<AppContext>();
        ctx.with(|shell| {
            shell.hs_window_vm = Some(hm_contract::types::HsWindowVM {
                foreground: Some(false),
                ..hm_contract::types::HsWindowVM::default()
            });
            assert!(
                super::trackers_in_background(shell, true, false),
                "失焦隐藏开启且非预览时，炉石后台必须收起追踪器"
            );
            assert!(
                !super::trackers_in_background(shell, true, true),
                "overlayPreview=true 预览模式打开时，炉石在后台也必须保持可见"
            );
            assert!(
                !super::trackers_in_background(shell, false, false),
                "overlayHideWhenUnfocused=false 时，炉石失焦不得隐藏追踪器"
            );
            shell.own_overlay_foreground = true;
            assert!(
                !super::trackers_in_background(shell, true, false),
                "焦点落在记牌器自身独立窗时不得隐藏"
            );
        });
    }

    #[cfg(windows)]
    #[test]
    fn windows_cursor_returns_finite_coords_or_none() {
        if let Some((x, y)) = cursor_position() {
            assert!(x.is_finite() && y.is_finite());
        }
    }
}
