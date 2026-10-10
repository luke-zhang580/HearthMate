//! 悬浮层跟窗、显隐与穿透（规格 §2.4）。
//!
//! 判定全部在 [`crate::policy`]（纯函数，可单测），本模块只做三件事：
//!
//! 1. **跟窗**：把 [`crate::context::Ctx::hs_window_vm`]（DIP）算出的目标矩形贴到窗口上；
//! 2. **显隐**：按 [`crate::policy::overlay_should_show`] 决定全屏层与四个面板的显隐；
//! 3. **穿透**：60 fps 轮询 `GetCursorPos`，对前端上报的可交互矩形做命中测试后
//!    `set_ignore_cursor_events`。锁定态平时直接忽略、连命中测试都不做；**按住 Alt** 时
//!    照常命中测试，光标压在面板上即临时取消穿透，松开恢复（D-12，WP-3A，见
//!    [`crate::policy::click_through_should_ignore`]），进出都经 `overlay-peek` 事件告诉前端。
//!
//! # 为什么穿透要轮询光标而不是听 hover
//!
//! Electron 版让渲染层自己听 `mouseenter/leave` 再打 `overlay-set-ignore(false/true)`。
//! 那条路在 Tauri/WebView2 上走不通：窗口一旦 `set_ignore_cursor_events(true)`，
//! **鼠标消息根本不会到达 webview**，于是「穿透了 → 收不到 hover → 永远不解除穿透」。
//! 所以命中测试必须在 Rust 侧做（通道 `overlay-set-ignore` 的入参因此改成矩形列表，
//! 见 [`crate::ipc`] 头注释）。
//!
//! # 待真机复验（Windows）
//!
//! - `GetCursorPos` 返回**物理**像素，矩形是逻辑像素：按窗口 `scale_factor` 换算；
//!   多显示器 + 混合 DPI 下 per-monitor DPI 的换算要在真机上核。
//! - 独占全屏（`HsWindowMode::Fullscreen`）下置顶窗画不上去，状态页提示改无边框（O4）。
//! - `set_ignore_cursor_events` 在 Windows 上对 `WS_EX_LAYERED` 透明窗的行为需真机确认。

use hm_core::types::DipRect;
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager as _, PhysicalPosition, PhysicalSize,
};

use crate::context::AppContext;
use crate::policy::{self, EXTRA_PANELS};

/// 跟窗目标矩形：跟窗成功就贴炉石客户区，否则回落主显示器工作区（O2 回落）。
#[must_use]
pub fn overlay_bounds_target(app: &AppHandle) -> DipRect {
    let fallback = crate::windows::primary_work_area(app);
    let Some(ctx) = app.try_state::<AppContext>() else {
        return fallback;
    };
    let now = crate::logging::now_ms();
    ctx.with(|c| policy::overlay_target_bounds(c.hs_window_vm.as_ref(), &fallback, now))
}

/// 全屏层是否该显示（TS `mainWindows.overlayShouldShow`）。
///
/// 对 `R: Runtime` 泛型（C1-09）：显隐读引擎发布的事实，MockRuntime 下有接线测试。
#[must_use]
pub fn overlay_should_show<R: tauri::Runtime>(app: &AppHandle<R>) -> bool {
    overlay_show_facts(app).show
}

/// 显隐判定一次取齐的事实：全屏层显不显示，外加独立面板窗分模式要的两项（IR-F-02）。
#[derive(Debug, Clone, Copy, Default)]
struct OverlayShowFacts {
    show: bool,
    battlegrounds: bool,
    arena_drafting: bool,
}

fn overlay_show_facts<R: tauri::Runtime>(app: &AppHandle<R>) -> OverlayShowFacts {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return OverlayShowFacts::default();
    };
    // `Arena.log` 的 `SetDraftMode` 住在 `ArenaStore`（锁外），先取好再进 `Ctx` 锁
    let draft_mode = ctx
        .stores()
        .with_arena(|a| a.draft_mode().map(str::to_owned));
    // 对局那三项读引擎发布的事实（S5：不取引擎锁，也不在 `Ctx` 锁内等喂行）
    let facts = ctx.engine().facts();
    ctx.with(|c| {
        let (scene_gameplay, arena_drafting) = policy::overlay_scene_flags(
            facts.scene.as_deref(),
            // 内存侧车读到的三选一候选（TS `arenaHasDraftChoices`）
            facts.arena_has_draft_choices,
            draft_mode.as_deref(),
        );
        // 战棋判定同读发布事实（与 `Engine::is_battlegrounds_game` 同口径，不在 Ctx 锁内取引擎）
        let battlegrounds = hm_core::game_type::is_battlegrounds_type(facts.game_type.as_deref());
        let show = policy::overlay_should_show(&policy::OverlayShowInput {
            overlay_enabled: c.settings.flag("overlayEnabled"),
            overlay_preview: c.settings.flag("overlayPreview"),
            hide_when_hs_exited: policy::hide_overlay_when_hs_exited(
                policy::Platform::current(),
                c.hs_process_running,
            ),
            in_game: facts.in_game,
            scene_gameplay,
            arena_drafting,
            hs_foreground: c.hs_window_vm.as_ref().and_then(|w| w.foreground),
            hs_minimized: c.hs_window_vm.as_ref().and_then(|w| w.minimized),
            hide_when_unfocused: c.settings.flag("overlayHideWhenUnfocused"),
            own_overlay_foreground: c.own_overlay_foreground,
            streamer_mode: c.settings.flag("streamerMode"),
        });
        OverlayShowFacts {
            show,
            battlegrounds,
            arena_drafting,
        }
    })
}

/// 跟窗目标怎么下发（IR-D-23）：跟窗成功就是炉石客户区的物理像素，否则回落主显示器工作区（逻辑）。
fn overlay_placement_target(app: &AppHandle) -> policy::OverlayPlacement {
    let fallback = crate::windows::primary_work_area(app);
    let Some(ctx) = app.try_state::<AppContext>() else {
        return policy::OverlayPlacement::Logical(fallback);
    };
    let now = crate::logging::now_ms();
    ctx.with(|c| {
        policy::overlay_placement(
            c.hs_window_vm.as_ref(),
            c.hs_window.as_ref(),
            &fallback,
            now,
        )
    })
}

/// 把全屏透明窗贴到炉石客户区（TS `applyOverlayGeometry`）。
///
/// 此前 Electron 版贴的是显示器 workArea：窄边框全屏 + 可见任务栏时窗口比游戏矮约 40 px，
/// 而留牌 / 竞技场舞台按窗口 `innerHeight` 算，卡位整体偏移。贴客户区之后舞台几何自然对齐。
///
/// 跟窗下发**物理**像素（IR-D-23）：炉石客户区本来就是物理像素；绕一圈逻辑坐标的话 tao 按悬浮层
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
    // 先读几何缓存（AR-09），缓存缺失才问窗口（跨线程往返主线程）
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

/// 刷新全屏层与四个面板的显隐（TS `updateOverlayVisibility`）。
///
/// 全屏层该显示却不存在时经补建闸门处理（AR-10，[`request_overlay_rebuild`]）——
/// 窗口崩过之后不靠用户重启应用，WebView2 反复崩溃时也不会每拍建一次窗。
pub fn update_overlay_visibility(app: &AppHandle) {
    retire_preview_unlock_on_real_game(app);
    let facts = overlay_show_facts(app);
    let show = facts.show;
    // 独立面板窗按对局模式分窗显隐（IR-F-02）：非本模式的那几扇收起，不留空白置顶窗
    for (panel, visible) in extra_panel_visibility(facts) {
        if let Some(w) = app.get_webview_window(panel.label()) {
            crate::windows::apply_window_visibility(&w, visible);
        }
    }
    let overlay_show = policy::fullscreen_overlay_should_show(false, false, show);
    let Some(win) = crate::window_handles::overlay_window(app) else {
        if overlay_show {
            request_overlay_rebuild(app, overlay_show);
        }
        return;
    };
    // 先贴窗再显隐：show 之前就位，避免用户看到一帧旧位置
    if overlay_show {
        apply_overlay_geometry(app);
    }
    crate::windows::apply_window_visibility(&win, overlay_show);
    // show 之后窗口才 realize，此刻才能安全地下发穿透态（见 apply_overlay_ignore 的注释）
    if overlay_show {
        sync_overlay_ignore_after_show(app);
    }
}

/// r15 R13：把引擎发布的「真实对局进行中」报给设置（[`crate::settings::SettingsStore::note_real_game`]）。
/// 开局收回首启预览的临时解锁时，生效锁定态变了：重建托盘勾选、重发一次设置分片（悬浮层两种引擎读的是分片里的
/// 生效值）；窗口穿透由穿透轮询每拍读生效值跟上。每次广播之后都会走到这里（[`crate::bus::broadcast`]），
/// 电平没变是空操作。
fn retire_preview_unlock_on_real_game(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let in_game = ctx.engine().facts().in_game;
    if ctx.with(|c| c.settings.note_real_game(in_game)) {
        crate::tray::sync_tray_menu(app);
        crate::bus::broadcast(app);
    }
}

/// 四扇独立面板窗各自该不该显示（IR-F-02）：各按 [`policy::extra_panel_should_show`] 分模式，
/// 不与全屏层共用同一个 `show`。
fn extra_panel_visibility(facts: OverlayShowFacts) -> [(policy::ExtraPanel, bool); 4] {
    let panels = policy::ExtraPanelShowInput {
        overlay_show: facts.show,
        battlegrounds: facts.battlegrounds,
        arena_drafting: facts.arena_drafting,
    };
    EXTRA_PANELS.map(|panel| (panel, policy::extra_panel_should_show(panel, &panels)))
}

fn is_quitting(app: &AppHandle) -> bool {
    app.try_state::<AppContext>()
        .is_some_and(|ctx| ctx.with(|c| c.is_quitting))
}

/// 悬浮层「该显示却没有窗口」/ 窗口被销毁：经 [`policy::WindowRecovery`] 决定怎么补建（AR-10）。
///
/// 冷启动第一扇立即建；之后的丢失 400 ms 防抖、60 s 内至多 5 次；超预算只记一条日志。
pub fn request_overlay_rebuild(app: &AppHandle, should_show: bool) {
    use policy::{LostWindow, RecoveryPlan};
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let quitting = ctx.with(|c| c.is_quitting);
    let now = crate::logging::now_ms();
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

/// 下发穿透状态（TS `applyOverlayIgnore`）。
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
    ctx.with(|c| {
        // U2：生效值（首启预览期间临时解锁）
        let locked = c.settings.click_through_locked();
        c.overlay_ignoring =
            policy::overlay_ignore_from_request(locked, peek, ignore, c.overlay_ignoring);
    });
    sync_overlay_ignore_after_show(app);
}

/// 轮询算出的穿透结论直接作期望值下发（锁定与 Alt 已在 [`policy::click_through_decision`] 里算过，
/// 不能再过一遍「锁定即穿透」——那样 Alt 临时交互永远生效不了）。
fn apply_polled_ignore<R: tauri::Runtime>(app: &AppHandle<R>, ignore: bool) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    ctx.with(|c| c.overlay_ignoring = ignore);
    sync_overlay_ignore_after_show(app);
}

/// 把期望的穿透态真正下发到窗口上。窗口不存在 / 还没显示时是空操作。
///
/// 对 `R: Runtime` 泛型（C1-09）：AR-05 的兜底下发要能在 MockRuntime 下接线测试。
pub fn sync_overlay_ignore_after_show<R: tauri::Runtime>(app: &AppHandle<R>) {
    let Some(win) = crate::window_handles::overlay_window(app) else {
        return;
    };
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    // 可见性读几何缓存（AR-09：穿透轮询每拍都走到这里，不能每拍问一次主线程）
    let visible = ctx
        .overlay_geom()
        .map_or_else(|| win.is_visible().unwrap_or(false), |g| g.visible);
    if !visible {
        return;
    }
    // 比对 → 下发 → 记账同一把小锁（A2-11）：命令线程与 60 fps 轮询并发下发时，
    // 投递顺序 = 记账顺序，已生效值不会与窗口实际状态错开
    if let Some(Err(e)) = ctx.apply_overlay_ignore_with(|next| win.set_ignore_cursor_events(next)) {
        tracing::warn!("[overlay] 穿透下发失败：{e}");
    }
}

/// 炉石没在跑、悬浮层也不可见时的穿透轮询节拍（C14）。
///
/// 这时每拍都是空操作（[`click_through_tick`] 见不可见即返回），60 fps 只是白白唤醒；
/// 降到 4 Hz 后，炉石一起来或悬浮层一显示，最迟一个慢拍（≤ 250 ms）就回到 16 ms。
const CLICK_THROUGH_IDLE_POLL_MS: u64 = 250;

/// 穿透轮询下一拍的间隔（C14）。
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

/// 启动 60 fps 穿透命中测试轮询（规格 §2.4）。
///
/// 锁定态没按 Alt 时直接忽略（连 `GetCursorPos` 都不调）；读不到光标时保持穿透（fail-open 到游戏可操作）。
/// 炉石没在跑且悬浮层不可见时降到 `CLICK_THROUGH_IDLE_POLL_MS` 一拍（C14，见 `click_through_poll_ms`）；
/// 慢拍里命中测试照跑一拍，只是拉长间隔。
///
/// 每拍经 [`crate::supervise::Supervisor::tick`] 隔离 panic（AR-05）：panic 后**先强制下发一次
/// `ignore = true`**（循环恰好死在「不穿透」态时整屏吃鼠标、游戏点不动），再按退避重启。
pub fn spawn_click_through_loop(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_millis(
            policy::CLICK_THROUGH_POLL_MS,
        ));
        // 退避 / 休眠唤醒后不补拍（C6）：默认 Burst 会以 0 间隔连打一串命中测试
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let Some(beat) = click_through_beat(&handle, || click_through_tick(&handle)) else {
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

/// 穿透循环一拍的结果（C14 / AR-05）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClickThroughBeat {
    /// 下一拍的间隔：在这一拍**之前**按炉石进程与悬浮层可见性定好（C14）。
    period_ms: u64,
    /// 这一拍 panic 了：兜底已强制回到穿透，循环先退避这么久（AR-05）。
    backoff_ms: Option<u64>,
}

/// 穿透循环的一拍（从 [`spawn_click_through_loop`] 抽出，MockRuntime 下可驱动）：先定下一拍间隔
/// （C14，[`click_through_poll_ms`]），再经 [`click_through_step`] 跑 `tick`，panic 时兜底
/// [`force_click_through`]（AR-05）。应用正在退出时返回 `None`（循环结束）；上下文未装配时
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
    // C14：下一拍间隔在这一拍前定好（几何缓存一把小锁，AR-09）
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

/// 穿透轮询的「一拍 + panic 兜底」（AR-05；A2-17 把它从循环里抽出来以便注入 panic）。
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
/// **只读几何缓存**（AR-09）：旧实现每拍 `is_visible` / `scale_factor` / `outer_position` /
/// `inner_size` 四次跨线程往返主线程，主线程一卡穿透就跟着停。
fn click_through_tick<R: tauri::Runtime>(handle: &AppHandle<R>) {
    click_through_tick_with(handle, alt_key_down, cursor_position);
}

/// [`click_through_tick`] 的本体，Alt 键态与光标位置经参数读入（测试替身注入）。
fn click_through_tick_with<R: tauri::Runtime>(
    handle: &AppHandle<R>,
    read_alt: impl FnOnce() -> bool,
    read_cursor: impl FnOnce() -> Option<(f64, f64)>,
) {
    let Some(ctx) = handle.try_state::<AppContext>() else {
        return;
    };
    let geom = ctx.overlay_geom();
    if !geom.is_some_and(|g| g.visible) {
        return;
    }
    let locked = ctx.with(|c| c.settings.click_through_locked());
    // D-12：锁定态只在按住 Alt 时才需要光标；没按就连 GetCursorPos 都省掉
    let alt = locked && read_alt();
    let cursor = if locked && !alt { None } else { read_cursor() };
    let decision = ctx.with(|c| {
        policy::click_through_decision(geom.as_ref(), locked, alt, &c.overlay_rects, cursor)
    });
    let Some(ignore) = decision else {
        return;
    };
    // 先切换临时交互态再下发：命令线程据此决定是否理会前端的穿透请求
    let peek = policy::alt_peek_active(locked, alt, ignore);
    if ctx.set_overlay_peek(peek) {
        notify_overlay_peek(handle, peek);
    }
    // 下发自带去重，只有状态真变了才真的打到窗口上
    apply_polled_ignore(handle, ignore);
}

/// 告诉悬浮层 Alt 临时交互的进出（D-12）。退出时 webview 已收不到鼠标事件，
/// Alt 唤出的说明 / 卡牌大图只能靠这条事件收起。
fn notify_overlay_peek<R: tauri::Runtime>(app: &AppHandle<R>, peek: bool) {
    if let Err(e) = crate::bus::emit_to_window(
        app,
        hm_domain::labels::OVERLAY_LABEL,
        policy::OVERLAY_PEEK_CHANNEL,
        peek,
    ) {
        tracing::debug!("[overlay] overlay-peek 投递失败：{e}");
    }
}

/// 强制回到「穿透」（AR-05 的兜底）：把期望值与已生效值一起重置后下发，绕过去重。
///
/// 期望值只改这一次：锁定态 / 前端上报在下一拍照常接管。对 `R: Runtime` 泛型（C1-09）。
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
        notify_overlay_peek(app, false);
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

/// Linux 占位：返回「读不到」而非 panic（规格 §2.4 的平台约定）。
///
/// 后果是 Linux 上悬浮层恒穿透——开发宿主上正是想要的（不挡住别的窗口）。
#[cfg(not(windows))]
#[must_use]
pub fn cursor_position() -> Option<(f64, f64)> {
    None
}

/// Alt（左右任一）此刻是否按着（D-12，WP-3A）。
///
/// 悬浮层窗口不抢焦点，键盘消息到不了它；`GetAsyncKeyState` 读的是全局物理键态，
/// 与哪个窗口在前台无关。最高位 = 当前按下。
#[cfg(windows)]
#[must_use]
pub fn alt_key_down() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU};

    // SAFETY: GetAsyncKeyState 只读一个虚拟键码的全局键态，不接收指针、
    // 不保存状态，任何线程调用都安全；返回值为 i16，最高位（负数）表示此刻按下。
    let state = unsafe { GetAsyncKeyState(i32::from(VK_MENU)) };
    state < 0
}

/// Linux 占位：恒「没按」——Linux 上锁定态本来就恒穿透（读不到光标），Alt 没有意义。
#[cfg(not(windows))]
#[must_use]
pub fn alt_key_down() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use tauri::Manager as _;

    use super::cursor_position;
    use crate::context::AppContext;
    use crate::policy::{InteractiveRect, OverlayGeom, CLICK_THROUGH_POLL_MS};
    use crate::test_support::mock_app_with_ctx;

    /// 几何缓存：原点 (0, 0)、100 × 100、缩放 1（物理 = 逻辑）。
    fn set_geom(ctx: &AppContext, visible: bool) {
        ctx.update_overlay_geom(|g| {
            *g = Some(OverlayGeom::from_logical(
                &hm_core::types::DipRect {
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
        ctx.with(|c| c.settings.set_deferred(&patch));
        assert_eq!(ctx.with(|c| c.settings.click_through_locked()), locked);
    }

    fn ignoring(ctx: &AppContext) -> (bool, Option<bool>) {
        ctx.with(|c| (c.overlay_ignoring, c.overlay_ignoring_applied))
    }

    /// A2-11：显示后的下发经 `apply_overlay_ignore_with` 记下已生效值（比对 → 下发 → 记账同锁的原子性见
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

    /// A2-17 / AR-05：穿透循环的一拍经监督器跑 `tick`；panic 的兜底是 `force_click_through`（期望值与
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

    /// C14：下一拍间隔按**这一拍之前**的炉石进程与悬浮层可见性定（读 `hs_process_running` 与几何缓存）；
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

    /// C14：炉石没在跑**且**悬浮层不可见才降频；任一为真都是 16 ms。慢拍不超过 250 ms，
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

    /// IR-F-02：四扇独立面板窗各按 `extra_panel_should_show` 分模式显隐，不与全屏层共用同一个 `show`。
    #[test]
    fn extra_panel_windows_use_per_mode_visibility() {
        use super::{extra_panel_visibility, OverlayShowFacts};
        use crate::policy::{ExtraPanel, EXTRA_PANELS};
        let vis = |show: bool, battlegrounds: bool, arena_drafting: bool, panel: ExtraPanel| {
            extra_panel_visibility(OverlayShowFacts {
                show,
                battlegrounds,
                arena_drafting,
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

    /// D-12：轮询结论直接作期望值（锁定 + Alt + 光标压在面板上即临时解除穿透，不被「锁定即穿透」压回），
    /// 进出临时交互态先于下发切换；锁定没按 Alt 时连光标都不读，未锁定时不读 Alt。前端请求走
    /// `overlay_ignore_from_request`：锁定时压回穿透，Alt 临时交互期间不理会。
    #[test]
    fn polled_decision_bypasses_lock_and_tracks_peek() {
        let (app, _dir) = mock_app_with_ctx(&["overlay"]);
        let ctx = app.state::<AppContext>();
        set_geom(&ctx, true);
        ctx.with(|c| {
            c.overlay_rects = vec![InteractiveRect {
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
        );
        assert_eq!(ignoring(&ctx), (true, Some(true)));
        assert!(!ctx.overlay_peek());
        // 锁定 + Alt + 光标压在面板上：临时解除穿透
        super::click_through_tick_with(app.handle(), || true, on_panel);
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
        super::click_through_tick_with(app.handle(), || false, || None);
        assert_eq!(ignoring(&ctx), (true, Some(true)));
        assert!(!ctx.overlay_peek(), "退出 Alt 临时交互态");
        // 锁定时前端请求「不穿透」被压回
        super::apply_overlay_ignore(app.handle(), false);
        assert_eq!(ignoring(&ctx), (true, Some(true)));
        // 未锁定：不读 Alt，照光标命中；前端请求照收
        set_locked(&ctx, false);
        super::click_through_tick_with(app.handle(), || panic!("未锁定不该读 Alt"), on_panel);
        assert_eq!(ignoring(&ctx), (false, Some(false)));
        assert!(!ctx.overlay_peek(), "未锁定没有临时交互态");
        super::apply_overlay_ignore(app.handle(), true);
        assert_eq!(ignoring(&ctx), (true, Some(true)));
    }

    #[cfg(windows)]
    #[test]
    fn windows_cursor_returns_finite_coords_or_none() {
        if let Some((x, y)) = cursor_position() {
            assert!(x.is_finite() && y.is_finite());
        }
    }
}
