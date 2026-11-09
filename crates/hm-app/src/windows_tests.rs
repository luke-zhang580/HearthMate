use super::{
    extra_panel_requested_size, fit_bounds_to_work_area, resolve_extra_panel_bounds,
    resolve_extra_panel_bounds_on_displays, taskbar_flash_spec, SavedBounds, TitleThemeGate,
    EXTRA_WIN_MIN_HEIGHT, EXTRA_WIN_MIN_WIDTH,
};
use tauri::Theme;

/// UI5：标题栏明暗只在变了时设；设失败不记账（下一帧重试）；读到旧设置的那一路后到不覆盖新的。
#[test]
fn title_theme_gate_sets_only_on_change_and_never_goes_back() {
    let mut gate = TitleThemeGate::default();
    // 第一次总要设（哪怕是「跟随系统」）
    assert!(gate.admit(1, None));
    gate.note_applied(1, None);
    // 明暗没变：不设，只记修订号
    assert!(!gate.admit(2, None));
    // 换成深色：设
    assert!(gate.admit(3, Some(Theme::Dark)));
    // 设失败（没 note）：下一帧同样的愿望照样放行
    assert!(gate.admit(4, Some(Theme::Dark)));
    gate.note_applied(4, Some(Theme::Dark));
    assert!(!gate.admit(5, Some(Theme::Dark)));
    // 并发的另一路读到的是更旧的设置（修订号 3 < 5）：不回退
    assert!(!gate.admit(3, Some(Theme::Light)));
    assert!(!gate.admit(3, None));
    // 同修订号、不同愿望（同一份设置不会出现，按「不比上次旧」放行）
    assert!(gate.admit(5, Some(Theme::Light)));
    gate.note_applied(5, Some(Theme::Light));
    // 回到跟随系统
    assert!(gate.admit(6, None));
}
use hm_contract::types::DipRect;
use hm_domain::policy::{ExtraPanel, MonitorArea};
use serde_json::json;

/// 配置里只有主窗一扇窗、label 是 [`hm_domain::labels::MAIN_LABEL`]（帧裁剪 / 托盘 / 单实例 / 深链 / reload 都按
/// label，不看 URL），url 只能是 WASM 主窗 `index.html`——与 `build.rs` 的 `MAIN_ENTRY` 同一页（回退见
/// `docs/rust/02-装配现状与出包.md` §7.3）；悬浮层 / 面板窗运行期建、恒载 hm-ui 悬浮层页（见下面的接线守卫）。
/// 宿主 CSP 只在 script-src 多 `'wasm-unsafe-eval'`，任何指令都不放行 `'unsafe-eval'` / `'unsafe-inline'`。
#[test]
fn tauri_conf_main_window_is_the_wasm_page() {
    let conf: serde_json::Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
    let windows = conf["app"]["windows"].as_array().expect("app.windows");
    assert_eq!(windows.len(), 1, "tauri.conf.json 只该声明主窗一扇窗");
    assert_eq!(windows[0]["label"], hm_domain::labels::MAIN_LABEL);
    let url = windows[0]["url"].as_str().expect("主窗 url");
    assert_eq!(
        url, "index.html",
        "主窗 url 只能是 WASM 主窗（TS 主窗 renderer/index.html 已在 r15 删除）"
    );
    assert_eq!(super::OVERLAY_PAGE, "overlay.html");
    let csp = conf["app"]["security"]["csp"]
        .as_str()
        .expect("app.security.csp");
    for directive in csp.split(';') {
        let mut parts = directive.split_whitespace();
        let name = parts.next().unwrap_or_default();
        let tokens: Vec<&str> = parts.collect();
        assert!(
            !tokens.contains(&"'unsafe-eval'") && !tokens.contains(&"'unsafe-inline'"),
            "{name} 放行了 unsafe-eval / unsafe-inline"
        );
        assert_eq!(
            tokens.contains(&"'wasm-unsafe-eval'"),
            name == "script-src",
            "'wasm-unsafe-eval' 只许（且必须）出现在 script-src：{name}"
        );
    }
}

/// 记录型效果替身共用的步骤表。
#[derive(Default)]
struct Steps(std::cell::RefCell<Vec<String>>);

impl Steps {
    fn push(&self, step: String) {
        self.0.borrow_mut().push(step);
    }

    fn take(&self) -> Vec<String> {
        self.0.take()
    }
}

/// 记录型 [`super::MainWindowShowEffects`]：`present` = 主窗在不在。
struct ShowRecorder {
    present: bool,
    steps: Steps,
}

impl super::MainWindowShowEffects for ShowRecorder {
    fn raise(&self) -> bool {
        self.steps.push("raise".to_string());
        self.present
    }

    fn after_shown(&self) {
        self.steps.push("clipboard".to_string());
    }
}

/// 主窗显示之后要补扫剪贴板、重算轮询节拍；主窗不在就不补。
/// 经效果替身断言调用序列，不钉 `show_main_window` 函数体的源码。
#[test]
fn show_main_window_resyncs_the_clipboard_watch() {
    for (present, want) in [(true, &["raise", "clipboard"][..]), (false, &["raise"][..])] {
        let fx = ShowRecorder {
            present,
            steps: Steps::default(),
        };
        super::show_main_window_steps(&fx);
        assert_eq!(fx.steps.take(), want, "主窗在不在：{present}");
    }
}

/// 主窗 `Destroyed` 必须走 `on_main_window_closed`（悬浮层与独立面板一并
/// 销毁），得到焦点停闪，其余事件不管。分流抽成 `main_window_event_plan`，回调对它穷尽
/// match；收尾本身的行为由 `wiring_tests::main_window_destroyed_tears_down_overlay_and_panels`
/// 在 MockRuntime 下断言。
#[test]
fn main_window_destroyed_event_routes_to_teardown() {
    use super::{main_window_event_plan as plan, MainWindowEventPlan as P};
    use tauri::WindowEvent as E;
    assert!(
        matches!(plan(&E::Destroyed), P::TearDown),
        "主窗销毁没有收尾（CR-53）"
    );
    assert!(matches!(plan(&E::Focused(true)), P::StopFlash));
    assert!(matches!(plan(&E::Focused(false)), P::Ignore));
    assert!(matches!(plan(&E::ThemeChanged(Theme::Dark)), P::Ignore));
}

/// 主窗挪动 / 改尺寸 / 换缩放都走「防抖后重算最小尺寸」。`ScaleFactorChanged` 是
/// `#[non_exhaustive]`，tauri 之外造不出来；它与 `Moved` / `Resized` 在 `main_window_event_plan` 的同一个
/// 或模式分支里，这里断言的两个事件覆盖该分支。
#[test]
fn main_window_geometry_events_route_to_min_size_refit() {
    use super::{main_window_event_plan as plan, MainWindowEventPlan as P};
    use tauri::WindowEvent as E;
    assert!(
        matches!(
            plan(&E::Moved(tauri::PhysicalPosition::new(10, 20))),
            P::RefitMinSize
        ),
        "拖到另一块屏后最小尺寸没有按新屏重算（A09）"
    );
    assert!(
        matches!(
            plan(&E::Resized(tauri::PhysicalSize::new(800, 500))),
            P::RefitMinSize
        ),
        "最大化还原后最小尺寸没有补算（A09）"
    );
}

/// 主窗最小尺寸重算与面板落盘共用 `DebounceSlot`——一阵 Moved 只起一个定时器，
/// 睡着期间又动过就再睡一轮，静止了才重算；重算完再动又能起新的。
#[test]
fn main_min_size_refit_is_debounced_per_burst() {
    use super::{BoundsSettle, DebounceSlot};
    let slot = DebounceSlot::new();
    let spawned = (0..100).filter(|_| slot.note_event()).count();
    assert_eq!(spawned, 1, "一阵拖窗只留一个重算定时器");
    let seen = slot.generation();
    assert!(!slot.note_event(), "在途定时器还在，不再起新的");
    assert_eq!(slot.settle(seen), BoundsSettle::Wait);
    let seen = slot.generation();
    assert_eq!(slot.settle(seen), BoundsSettle::Save);
    assert!(slot.note_event(), "上一轮已退场，下一次挪窗要起新的定时器");
}

/// 记录型 [`super::BoundsSaveEffects`]。
#[derive(Default)]
struct BoundsRecorder(Steps);

impl super::BoundsSaveEffects for BoundsRecorder {
    fn start_timer(&self, panel: ExtraPanel) {
        self.0.push(format!("timer {}", panel.label()));
    }

    fn save_now(&self, panel: ExtraPanel) {
        self.0.push(format!("save {}", panel.label()));
    }

    fn note_user_close(&self, panel: ExtraPanel) {
        self.0.push(format!("user-close {}", panel.label()));
    }
}

/// 面板几何「500 ms 防抖」是真防抖——一阵 Moved / Resized 只起一个定时器（旧实现每个事件
/// 各起一个任务，拖 3 s ≈ 180 个），定时器睡着期间来过事件就再睡一轮、静止了才返回落盘；关面板
/// （`CloseRequested` 放行）时记用户关闭、同步落一次几何，在途定时器这一轮作废。经效果替身与
/// 注入的睡眠驱动断言 `schedule_save_bounds` / `CloseRequested` 分支；防抖器本身见
/// `bounds_save_debouncer_lands_once_per_burst`。
#[tokio::test]
async fn panel_bounds_save_is_debounced_and_flushed_on_close() {
    use super::{
        on_panel_geometry_event, on_panel_user_close, settle_bounds_timer, BoundsSaveDebouncer,
        BoundsSettle,
    };
    let d = BoundsSaveDebouncer::new();
    let p = ExtraPanel::Deck;
    let fx = BoundsRecorder::default();
    for _ in 0..100 {
        on_panel_geometry_event(&d, p, &fx);
    }
    let timer = format!("timer {}", p.label());
    assert_eq!(
        fx.0.take(),
        std::slice::from_ref(&timer),
        "一阵拖动只起一个定时器"
    );
    // 定时器：第一觉期间又来了事件 → 再睡一轮；第二觉静止 → 返回（随后落盘）
    let mut naps = 0;
    settle_bounds_timer(&d, p, || {
        naps += 1;
        if naps == 1 {
            on_panel_geometry_event(&d, p, &fx);
        }
        std::future::ready(())
    })
    .await;
    assert_eq!(naps, 2, "睡着期间来过事件要再睡一轮");
    assert!(
        fx.0.take().is_empty(),
        "定时器在途，睡着期间的事件不另起定时器"
    );
    // 定时器退场后再动：起新的
    on_panel_geometry_event(&d, p, &fx);
    assert_eq!(fx.0.take(), [timer]);
    // 关面板：记用户关闭、同步落一次，在途定时器这一轮作废
    let seen = d.generation(p);
    on_panel_user_close(&d, p, &fx);
    assert_eq!(
        fx.0.take(),
        [
            format!("user-close {}", p.label()),
            format!("save {}", p.label())
        ]
    );
    assert_eq!(
        d.settle(p, seen),
        BoundsSettle::Wait,
        "关面板后在途定时器不再落旧几何"
    );
}

/// 面板几何的即时写（拖动防抖到点 / 关面板时的 `save_panel_bounds_now`）也要按
/// 「此刻到达」领号记账。复现：更早到达的同键写（号先领）命令体排在后面，期间关面板先把当前几何
/// 写了进去——旧实现直接 `set_deferred`、不领号不记账，那次更早的写照写不误，最后留下的是旧几何。
#[test]
fn panel_bounds_writes_are_sequenced_by_arrival() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    let key = ExtraPanel::Deck.bounds_setting_key();
    let fp = "set_setting|main|early-bounds".to_string();
    ctx.settings_order().issue(fp.clone());
    let now = SavedBounds {
        x: 10.0,
        y: 20.0,
        w: 300.0,
        h: 400.0,
    };
    assert!(super::record_panel_bounds(
        &ctx,
        ExtraPanel::Deck,
        now,
        None
    ));
    // 更早到达的那次写这才跑到：同键已被更晚的写覆盖 → 剔除，整个补丁作废
    let seq = ctx.settings_order().claim(&fp);
    let mut stale = serde_json::Map::new();
    stale.insert(
        key.to_string(),
        json!({"x": 1.0, "y": 2.0, "w": 3.0, "h": 4.0}),
    );
    assert!(
        !ctx.write_settings_ordered(&mut stale, seq, true)
            .expect("合并写"),
        "更早到达的同键写不得盖回去"
    );
    ctx.read_settings(|c| assert_eq!(c.settings.get(key), Some(&now.to_value())));
}

/// 全屏悬浮层**点击不激活**（`focusable(false)`，Windows 上即
/// `WS_EX_NOACTIVATE`：未锁定时点面板会抢走炉石前台，Alt+F4 关掉的是悬浮层）且**显示不激活**
/// （`focused(false)`）；独立面板显示不激活（否则每次重新显示都走 `SW_SHOW`：抢炉石前台或让任务栏
/// 按钮闪烁），但**仍可聚焦**（搜索框、键盘导航只放在面板窗）。两个建窗函数只经
/// `FocusSpec::apply` 设焦点，这里断言取值。
#[test]
fn overlay_and_panel_windows_do_not_steal_focus() {
    use super::{FocusSpec, OVERLAY_FOCUS, PANEL_FOCUS};
    assert_eq!(
        OVERLAY_FOCUS,
        FocusSpec {
            focusable: false,
            focused: false
        }
    );
    assert_eq!(
        PANEL_FOCUS,
        FocusSpec {
            focusable: true,
            focused: false
        }
    );
}

/// 全屏悬浮层的关闭请求一律拦下（放行 = 销毁后 400 ms 补建，钉住的大图 / 展开的弹层
/// 全丢）；独立面板照常放行并记为用户关闭（随后的 `Destroyed` 不补建）。
/// 事件回调绑死 `AppHandle<Wry>`、MockRuntime 也不派发窗口事件：这里断言分流决策本身。
#[test]
fn overlay_close_request_is_prevented_panels_close_as_user() {
    use super::{close_request_plan, CloseRequestPlan};
    assert_eq!(close_request_plan(None), CloseRequestPlan::Prevent);
    for p in hm_domain::policy::EXTRA_PANELS {
        assert_eq!(close_request_plan(Some(p)), CloseRequestPlan::UserClose(p));
    }
    // 分流结论即上表；`CloseRequested` 回调按它 `match`（Prevent → prevent_close、UserClose → 记用户关闭），
    // 回调那一跳 MockRuntime 不派发窗口事件，归 Windows 真机清单
}

/// `ProcessFailed` 的路由——Windows 回调（建窗 / 接线时挂上，COM 回调归真机清单）交给
/// `on_render_process_failed`；后者按窗口类别给出 reload / 重建 / 停写 / 不处理（伪造事件驱动，
/// MockRuntime 下 reload / destroy 是空实现）。状态机本身见 `policy::tests`。
#[test]
fn render_process_failure_is_wired_and_routed_by_window() {
    use hm_domain::policy::{process_failed_kind as k, LostWindow, RenderFailurePlan as P};
    let (app, _dir) = crate::test_support::mock_app_with_ctx(&["main", "overlay", "panel-opp"]);
    let crash = hm_domain::policy::RenderProcessFailure {
        kind: k::RENDER_PROCESS_EXITED,
        reason: Some(3),
        exit_code: Some(1),
    };
    assert_eq!(
        super::on_main_navigation_completed(app.handle(), true, false),
        None
    );
    assert_eq!(
        super::on_main_navigation_completed(app.handle(), false, true),
        None
    );
    assert_eq!(
        super::on_render_process_failed(app.handle(), "overlay", crash),
        P::Rebuild(LostWindow::Overlay)
    );
    assert_eq!(
        super::on_render_process_failed(app.handle(), "panel-opp", crash),
        P::Rebuild(LostWindow::Panel(ExtraPanel::Opp))
    );
    assert!(matches!(
        super::on_render_process_failed(app.handle(), "main", crash),
        P::ReloadMain(_)
    ));
    assert_eq!(
        super::on_render_process_failed(app.handle(), "main", crash),
        P::AlreadyPending
    );
    assert_eq!(
        super::on_main_navigation_completed(app.handle(), false, false),
        Some(P::AlreadyPending),
        "载入失败与崩溃共用恢复闸门"
    );
    use tauri::Manager as _;
    // 未响应先停写，保留 30 s 恢复期；有效心跳 / 新订阅可取消到期恢复。
    let hung = hm_domain::policy::RenderProcessFailure {
        kind: k::RENDER_PROCESS_UNRESPONSIVE,
        reason: Some(1),
        exit_code: None,
    };
    let (overlay_channel, _got) = crate::test_support::capture_channel();
    {
        let ctx = app.state::<crate::context::AppContext>();
        assert!(ctx
            .frame_channels()
            .subscribe("overlay", overlay_channel)
            .is_none());
    }
    assert_eq!(
        super::on_render_process_failed(app.handle(), "overlay", hung),
        P::StallStream
    );
    assert_eq!(
        super::on_render_process_failed(app.handle(), "panel-opp", hung),
        P::StallStream,
        "没有订阅：同样的计划，停写落空"
    );
    let snap = app
        .state::<crate::context::AppContext>()
        .frame_channels()
        .diagnostics();
    assert_eq!(snap["windows"]["overlay"]["stalled"], true);
    assert_eq!(snap["windows"]["overlay"]["needResync"], true);
    assert_eq!(snap["windows"]["overlay"]["stalls"], 1);
    assert!(snap["windows"].get("panel-opp").is_none());
    use super::unresponsive::{Wake, Watch};
    use std::time::{Duration, Instant};
    let started = Instant::now();
    let later = |secs| started + Duration::from_secs(secs);
    let ctx = app.state::<crate::context::AppContext>();
    let mut watch = Watch::default();
    let progress = ctx.frame_channels().renderer_progress("overlay");
    assert!(watch.begin(progress, started));
    assert!(
        !watch.begin(progress, later(20)),
        "同次未响应不另起任务或延长期限"
    );
    assert_eq!(
        watch.wake(progress, later(29)),
        Wake::Wait(Duration::from_secs(1))
    );
    assert_eq!(watch.wake(progress, later(30)), Wake::Recover);

    assert!(watch.begin(progress, later(31)));
    let sub = ctx.frame_channels().sub_of("overlay").unwrap();
    assert!(matches!(
        ctx.frame_channels().ack("overlay", sub, 0),
        crate::state::StreamAck::Accepted { .. }
    ));
    let heartbeat = ctx.frame_channels().renderer_progress("overlay");
    assert_eq!(
        watch.wake(heartbeat, later(61)),
        Wake::Stop,
        "有效的零条数心跳也能取消恢复"
    );
    assert!(watch.begin(heartbeat, later(62)));
    ctx.frame_channels().ack("overlay", sub, 0);
    let next = ctx.frame_channels().renderer_progress("overlay");
    assert!(
        !watch.begin(next, later(70)),
        "恢复后再挂起换 episode，复用已有等待任务"
    );
    assert_eq!(
        watch.wake(next, later(92)),
        Wake::Wait(Duration::from_secs(8))
    );
    let (channel, _) = crate::test_support::capture_channel();
    let old = ctx.frame_channels().subscribe("overlay", channel);
    drop(old);
    let reloaded = ctx.frame_channels().renderer_progress("overlay");
    assert_eq!(
        watch.wake(reloaded, later(100)),
        Wake::Stop,
        "新订阅取消旧 episode"
    );
    assert!(watch.begin(reloaded, later(101)));
    watch.destroy();
    assert_eq!(
        watch.wake(reloaded, later(131)),
        Wake::Stop,
        "旧窗口计时器不触碰同名新窗"
    );
    assert!(!watch.begin(reloaded, later(132)));
    let mut fresh = Watch::default();
    assert!(fresh.begin(None, started));
    assert_eq!(
        fresh.wake(None, later(30)),
        Wake::Recover,
        "首帧前永久挂起也能恢复"
    );
    // 真机缺陷 #1：浏览器进程退出 → 整应用重启一次（不 reload、不原地补建），其余 webview 的同一事件不重复
    // （真的重启只在 Windows 上做，MockRuntime 下只验计划）
    let browser = hm_domain::policy::RenderProcessFailure {
        kind: k::BROWSER_PROCESS_EXITED,
        reason: Some(0),
        exit_code: Some(-1),
    };
    assert_eq!(
        super::on_render_process_failed(app.handle(), "panel-opp", browser),
        P::RestartApp
    );
    assert_eq!(
        super::on_render_process_failed(app.handle(), "main", browser),
        P::AlreadyPending
    );
    app.state::<crate::context::AppContext>()
        .with(|c| c.is_quitting = true);
    assert_eq!(
        super::on_render_process_failed(app.handle(), "overlay", crash),
        P::Skip(hm_domain::policy::SKIP_QUITTING)
    );
}

/// 最终退出时直接移除 WebView，而不依赖已经停止的窗口事件循环处理 destroy 消息。
/// MockRuntime 验证 Tauri 管理表与重复调用；真实控制器释放由 Windows 原生 smoke 验证。
#[cfg(windows)]
#[test]
fn final_exit_closes_every_webview_and_can_be_repeated() {
    use tauri::Manager;

    let (app, _dir) = crate::test_support::mock_app_with_ctx(&[
        "main",
        "overlay",
        "panel-opp",
        "independent-exit-probe",
    ]);
    assert_eq!(app.webview_windows().len(), 4);

    // 已关闭的 WebView 不阻断其它窗口；覆盖窗口名不在固定面板清单里的情况。
    let window = app.get_webview_window("panel-opp").unwrap();
    let view: &tauri::Webview<_> = window.as_ref();
    view.close().unwrap();
    assert_eq!(app.webview_windows().len(), 3);

    super::close_webviews_on_exit(app.handle());
    assert!(app.webview_windows().is_empty());
    super::close_webviews_on_exit(app.handle());
    assert!(app.webview_windows().is_empty());
}

/// 自动重启标记只认整数毫秒（前后空白容忍），坏值当没有。
#[test]
fn browser_restart_marker_parses_only_integer_millis() {
    assert_eq!(
        super::parse_browser_restart_marker(Some("1700000000000")),
        Some(1_700_000_000_000)
    );
    assert_eq!(
        super::parse_browser_restart_marker(Some(" 42 \n")),
        Some(42)
    );
    assert_eq!(super::parse_browser_restart_marker(Some("")), None);
    assert_eq!(super::parse_browser_restart_marker(Some("soon")), None);
    assert_eq!(super::parse_browser_restart_marker(None), None);
}

/// 崩溃对话框给出路（是 = 立即重启、否 = 保持运行并指路托盘退出），双语、带日志目录。
#[test]
fn render_failure_dialog_offers_restart_and_names_logs() {
    let text = super::render_failure_dialog_text(std::path::Path::new("C:\\hm\\logs"));
    assert!(text.contains("是否立即重启 HearthMate"));
    assert!(text.contains("托盘菜单退出"));
    assert!(text.contains("Restart HearthMate now?"));
    assert!(text.contains("C:\\hm\\logs"));
}

/// 切换界面语言后，存活的独立面板窗逐个换成新语言的标题；没开的面板不动。
/// MockRuntime 的 `set_title` / `title` 是空实现，标题内容在 `extra_panel_titles` 上断言，
/// 「对每扇存活面板都设了」由返回的扇数断言（`ipc::core` 的 `ApplyLanguage` 接线归 ipc 包）。
#[test]
fn language_switch_retitles_live_panel_windows() {
    use tauri::Manager as _;
    let (app, dir) = crate::test_support::mock_app_with_ctx(&["main", "panel-deck", "panel-bg"]);
    let locales = dir.path().join("locales-j15");
    std::fs::create_dir_all(&locales).expect("建字典目录");
    // 根因（测试夹具，非实现回归）：`ExtraPanel::{Deck,Bg}::title_fallback()` 分别恰好就是
    // "HearthMate — Deck" / "HearthMate — Battlegrounds"（policy.rs）。`test_context` 的默认
    // `I18n` 是空字典，`extra_panel_titles` 缺键时回落到这两个常量——本用例原先把「切换后」的
    // 字典值也写成同样的字符串，导致「切换前」（走 fallback）与「切换后」（走字典）逐字节相同，
    // `assert_ne!` 恒假，与 `retitle_extra_panels` / `extra_panel_titles` 的实现无关。改成与
    // fallback 不同的文案，真正验证「换了字典就换了标题」。
    std::fs::write(
        locales.join("en-US.json"),
        r#"{"win.extraDeckTitle":"HearthMate — Deck (EN)","win.extraBgTitle":"HearthMate — Battlegrounds (EN)"}"#,
    )
    .expect("写字典");
    let ctx = app.state::<crate::context::AppContext>();
    let before = super::extra_panel_titles(&ctx);
    ctx.replace_i18n(crate::context::I18n::read(&locales, "en-US"));
    let after = super::extra_panel_titles(&ctx);
    let title = |v: &[(ExtraPanel, String)], p: ExtraPanel| {
        v.iter()
            .find(|(q, _)| *q == p)
            .map(|(_, t)| t.clone())
            .expect("四个面板都有标题")
    };
    assert_ne!(title(&before, ExtraPanel::Deck), "HearthMate — Deck (EN)");
    assert_eq!(title(&after, ExtraPanel::Deck), "HearthMate — Deck (EN)");
    assert_ne!(
        title(&before, ExtraPanel::Bg),
        "HearthMate — Battlegrounds (EN)"
    );
    assert_eq!(
        title(&after, ExtraPanel::Bg),
        "HearthMate — Battlegrounds (EN)"
    );
    assert_eq!(
        super::retitle_extra_panels(app.handle()),
        2,
        "两扇存活的面板都换标题，没开的不算"
    );
}

/// 显隐刷新的计数替身：记下跨线程 getter（`is_visible`）与 show / hide 的次数。
struct CountingWindow {
    label: &'static str,
    visible: std::cell::Cell<bool>,
    getter_calls: std::cell::Cell<usize>,
    shows: std::cell::Cell<usize>,
    hides: std::cell::Cell<usize>,
}

impl CountingWindow {
    fn new(label: &'static str, visible: bool) -> Self {
        CountingWindow {
            label,
            visible: std::cell::Cell::new(visible),
            getter_calls: std::cell::Cell::new(0),
            shows: std::cell::Cell::new(0),
            hides: std::cell::Cell::new(0),
        }
    }
}

impl super::VisibilityTarget for CountingWindow {
    fn label(&self) -> &str {
        self.label
    }

    fn query_visible(&self) -> bool {
        self.getter_calls.set(self.getter_calls.get() + 1);
        self.visible.get()
    }

    fn show_window(&self) -> bool {
        self.shows.set(self.shows.get() + 1);
        self.visible.set(true);
        true
    }

    fn hide_window(&self) -> bool {
        self.hides.set(self.hides.get() + 1);
        self.visible.set(false);
        true
    }
}

/// 广播之后的显隐刷新（悬浮层 + 四扇独立面板）在可见性记账命中时一次 `is_visible`
/// 都不问（旧实现每扇窗每次广播一次跨线程往返 = 5 次）；显 / 隐照常下发、记账随之更新。
#[test]
fn visibility_refresh_reads_the_cache_instead_of_asking_windows() {
    use super::apply_visibility_with;
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    // 建窗时的记账：悬浮层几何缓存（visible = false）、面板「隐藏」
    ctx.update_overlay_geom(|g| {
        *g = Some(hm_domain::policy::OverlayGeom::from_logical(
            &wa(),
            1.0,
            false,
        ));
    });
    for p in hm_domain::policy::EXTRA_PANELS {
        ctx.runtime().note_panel_visibility(p, Some(false));
    }
    let windows: Vec<CountingWindow> = std::iter::once("overlay")
        .chain(hm_domain::policy::EXTRA_PANELS.iter().map(|p| p.label()))
        .map(|l| CountingWindow::new(l, false))
        .collect();
    for round in [true, true, false, false, true] {
        for w in &windows {
            apply_visibility_with(w, Some(&ctx), round);
        }
    }
    for w in &windows {
        assert_eq!(w.getter_calls.get(), 0, "{} 问了窗口可见性", w.label);
        assert_eq!(w.shows.get(), 2, "{}：两次由隐到显", w.label);
        assert_eq!(w.hides.get(), 1, "{}：一次由显到隐", w.label);
    }
    assert_eq!(ctx.overlay_geom().map(|g| g.visible), Some(true));
    assert_eq!(ctx.runtime().panel_visibility(ExtraPanel::Deck), Some(true));
}

/// 记账缺失（窗口刚销毁重建、未知窗口）时才问窗口，问过就记下，下一次不再问。
#[test]
fn visibility_refresh_asks_the_window_only_when_the_cache_is_missing() {
    use super::apply_visibility_with;
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    let w = CountingWindow::new("panel-opp", true);
    assert_eq!(ctx.runtime().panel_visibility(ExtraPanel::Opp), None);
    apply_visibility_with(&w, Some(&ctx), true);
    assert_eq!(w.getter_calls.get(), 1, "记账缺失：问一次");
    assert_eq!(w.shows.get(), 0, "本来就可见：不重复 show");
    assert_eq!(ctx.runtime().panel_visibility(ExtraPanel::Opp), Some(true));
    apply_visibility_with(&w, Some(&ctx), true);
    assert_eq!(w.getter_calls.get(), 1, "记下之后不再问");
    // 销毁即作废（Destroyed 分支）→ 重新问
    ctx.runtime().note_panel_visibility(ExtraPanel::Opp, None);
    apply_visibility_with(&w, Some(&ctx), false);
    assert_eq!(w.getter_calls.get(), 2);
    assert_eq!(w.hides.get(), 1);
    // 没有上下文（启动极早期）：照旧问窗口
    let lone = CountingWindow::new("overlay", false);
    apply_visibility_with(&lone, None, true);
    assert_eq!((lone.getter_calls.get(), lone.shows.get()), (1, 1));
}

/// 连发 100 个 Moved / Resized 事件只起一个定时器、只落盘一次；落完之后再动又能起新的；
/// 四个面板互不干扰；关面板（`cancel`）作废在途定时器这一轮。
#[test]
fn bounds_save_debouncer_lands_once_per_burst() {
    use super::{BoundsSaveDebouncer, BoundsSettle};
    let d = BoundsSaveDebouncer::new();
    let p = ExtraPanel::Deck;
    // 一阵拖动：只有第一个事件起定时器
    let spawned = (0..100).filter(|_| d.note_event(p)).count();
    assert_eq!(spawned, 1, "每个面板只留一个待落盘定时器");
    // 定时器睡前记下代际；睡着期间又来了 50 个事件 → 再睡一轮，不落盘
    let seen = d.generation(p);
    let more = (0..50).filter(|_| d.note_event(p)).count();
    assert_eq!(more, 0, "在途定时器还在，不再起新的");
    assert_eq!(d.settle(p, seen), BoundsSettle::Wait);
    // 静止满一轮：落盘一次，定时器退场
    let seen = d.generation(p);
    assert_eq!(d.settle(p, seen), BoundsSettle::Save);
    // 落完之后再动：起新的定时器
    assert!(d.note_event(p), "上一轮已退场，新一阵拖动要起新的定时器");
    // 其它面板互不干扰
    assert!(d.note_event(ExtraPanel::Opp));
    assert!(!d.note_event(ExtraPanel::Opp));
    // 关面板：同步落过一次，在途定时器的这一轮作废
    let seen = d.generation(p);
    d.cancel(p);
    assert_eq!(d.settle(p, seen), BoundsSettle::Wait);
    let seen = d.generation(p);
    assert_eq!(d.settle(p, seen), BoundsSettle::Save);
}

fn wa() -> DipRect {
    DipRect {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 1040.0,
    }
}

#[test]
fn taskbar_flash_plan_starts_until_foreground_and_stops_cleanly() {
    let start = taskbar_flash_spec(true);
    assert_eq!(start.flags, 0x0f);
    assert_eq!(start.count, u32::MAX);
    assert_eq!(
        taskbar_flash_spec(false),
        super::TaskbarFlashSpec { flags: 0, count: 0 }
    );
}

#[cfg(windows)]
#[test]
fn taskbar_flash_plan_matches_win32_constants() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FLASHW_ALL, FLASHW_STOP, FLASHW_TIMERNOFG};
    let start = taskbar_flash_spec(true);
    assert_eq!(start.flags, FLASHW_ALL | FLASHW_TIMERNOFG);
    assert_eq!(taskbar_flash_spec(false).flags, FLASHW_STOP);
}

#[test]
fn fit_clamps_size_then_origin() {
    let b = fit_bounds_to_work_area(
        -500.0,
        -500.0,
        300.0,
        600.0,
        &wa(),
        EXTRA_WIN_MIN_WIDTH,
        EXTRA_WIN_MIN_HEIGHT,
    );
    assert_eq!((b.x, b.y), (0.0, 0.0));
    assert_eq!((b.width, b.height), (300.0, 600.0));
    // 超出右下：左上角回退到刚好放得下
    let b2 = fit_bounds_to_work_area(
        5000.0,
        5000.0,
        300.0,
        600.0,
        &wa(),
        EXTRA_WIN_MIN_WIDTH,
        EXTRA_WIN_MIN_HEIGHT,
    );
    assert_eq!((b2.x, b2.y), (1620.0, 440.0));
    // 比工作区还大：夹到工作区尺寸
    let b3 = fit_bounds_to_work_area(
        0.0,
        0.0,
        9999.0,
        9999.0,
        &wa(),
        EXTRA_WIN_MIN_WIDTH,
        EXTRA_WIN_MIN_HEIGHT,
    );
    assert_eq!((b3.width, b3.height), (1920.0, 1040.0));
    // 小于最小尺寸：抬到最小
    let b4 = fit_bounds_to_work_area(
        0.0,
        0.0,
        10.0,
        10.0,
        &wa(),
        EXTRA_WIN_MIN_WIDTH,
        EXTRA_WIN_MIN_HEIGHT,
    );
    assert_eq!((b4.width, b4.height), (240.0, 300.0));
}

#[test]
fn saved_bounds_round_trip() {
    let v = json!({"x": 1, "y": 2, "w": 3, "h": 4});
    let b = SavedBounds::from_value(Some(&v));
    assert_eq!((b.x, b.y, b.w, b.h), (1.0, 2.0, 3.0, 4.0));
    assert_eq!(
        b.to_value(),
        json!({"x": 1.0, "y": 2.0, "w": 3.0, "h": 4.0})
    );
    // 缺字段按哨兵
    assert!(SavedBounds::from_value(None).is_sentinel());
    assert!(SavedBounds::from_value(Some(&json!({}))).is_sentinel());
    assert!(!SavedBounds::from_value(Some(&json!({"x": 0, "y": 0}))).is_sentinel());
}

#[test]
fn requested_size_falls_back_to_defaults() {
    assert_eq!(
        extra_panel_requested_size(SavedBounds {
            x: -1.0,
            y: -1.0,
            w: -1.0,
            h: -1.0
        }),
        (300.0, 600.0)
    );
    assert_eq!(
        extra_panel_requested_size(SavedBounds {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0
        }),
        (240.0, 300.0),
        "存过的尺寸也要抬到最小值"
    );
}

#[test]
fn sentinel_centers_with_panel_offset() {
    let deck = resolve_extra_panel_bounds(
        SavedBounds {
            x: -1.0,
            y: -1.0,
            w: 300.0,
            h: 600.0,
        },
        ExtraPanel::Deck.offset_x(),
        &wa(),
    );
    // (1920-300)/2 = 810，再 -170
    assert_eq!(deck.x, 640.0);
    assert_eq!(deck.y, 220.0);
    let arena = resolve_extra_panel_bounds(
        SavedBounds {
            x: -1.0,
            y: -1.0,
            w: 300.0,
            h: 600.0,
        },
        ExtraPanel::Arena.offset_x(),
        &wa(),
    );
    assert_eq!(arena.x, 1150.0);
    // 四个面板不会重叠在同一处
    assert_ne!(deck.x, arena.x);
}

/// 双屏布局——主屏 1920×1040（工作区），右侧副屏 2560×1400（工作区）。
fn two_monitors() -> Vec<MonitorArea> {
    vec![
        MonitorArea {
            bounds: DipRect {
                x: 0.0,
                y: 0.0,
                width: 1920.0,
                height: 1080.0,
            },
            work: wa(),
        },
        MonitorArea {
            bounds: DipRect {
                x: 1920.0,
                y: 0.0,
                width: 2560.0,
                height: 1440.0,
            },
            work: DipRect {
                x: 1920.0,
                y: 0.0,
                width: 2560.0,
                height: 1400.0,
            },
        },
    ]
}

/// 副屏上的面板重启 / 显示器变化后保持原位（旧实现一律按主屏夹，落到主屏右缘 1620）。
#[test]
fn panel_on_secondary_display_keeps_its_position() {
    let saved = SavedBounds {
        x: 2600.0,
        y: 300.0,
        w: 300.0,
        h: 600.0,
    };
    let b = resolve_extra_panel_bounds_on_displays(
        saved,
        ExtraPanel::Deck.offset_x(),
        &two_monitors(),
        &wa(),
    );
    assert_eq!((b.x, b.y, b.width, b.height), (2600.0, 300.0, 300.0, 600.0));
    // 跨在两屏交界：按重叠更大的那块屏的工作区夹（这里主要在副屏上 → 不被拉回主屏）
    let straddle = resolve_extra_panel_bounds_on_displays(
        SavedBounds {
            x: 1800.0,
            y: 100.0,
            w: 300.0,
            h: 600.0,
        },
        ExtraPanel::Deck.offset_x(),
        &two_monitors(),
        &wa(),
    );
    assert_eq!(
        straddle.x, 1920.0,
        "重叠 180 vs 120：归副屏，左缘夹到副屏工作区"
    );
}

/// 副屏被拔掉后，存下的位置与任何显示器都不重叠 → 取最近的显示器（主屏）夹回来。
#[test]
fn panel_returns_to_primary_when_secondary_is_unplugged() {
    let primary_only = vec![two_monitors()[0].clone()];
    let b = resolve_extra_panel_bounds_on_displays(
        SavedBounds {
            x: 2600.0,
            y: 300.0,
            w: 300.0,
            h: 600.0,
        },
        ExtraPanel::Deck.offset_x(),
        &primary_only,
        &wa(),
    );
    assert_eq!((b.x, b.y), (1620.0, 300.0));
    // 读不到任何显示器：回落主屏工作区（与旧行为一致）
    let none = resolve_extra_panel_bounds_on_displays(
        SavedBounds {
            x: 2600.0,
            y: 300.0,
            w: 300.0,
            h: 600.0,
        },
        ExtraPanel::Deck.offset_x(),
        &[],
        &wa(),
    );
    assert_eq!((none.x, none.y), (1620.0, 300.0));
}

/// 哨兵（还没摆过）才用主屏居中，哪怕副屏更大。
#[test]
fn sentinel_panel_centers_on_primary_even_with_a_secondary_display() {
    let b = resolve_extra_panel_bounds_on_displays(
        SavedBounds {
            x: -1.0,
            y: -1.0,
            w: 300.0,
            h: 600.0,
        },
        ExtraPanel::Deck.offset_x(),
        &two_monitors(),
        &wa(),
    );
    assert_eq!((b.x, b.y), (640.0, 220.0));
}

/// 混合 DPI 的显示器布局：低 DPI 主屏 1920×1080@100%（物理 0–1920），右侧高 DPI 副屏
/// 3840×2160@150%（物理 1920–5760，逻辑矩形 1280–3840 与主屏逻辑矩形重叠）。
fn mixed_dpi() -> Vec<hm_domain::policy::DisplaySig> {
    let sig = |x: i32, w: u32, h: u32, work_h: u32, scale: f64| hm_domain::policy::DisplaySig {
        x,
        y: 0,
        width: w,
        height: h,
        work_x: x,
        work_y: 0,
        work_width: w,
        work_height: work_h,
        scale_bits: scale.to_bits(),
    };
    vec![
        sig(0, 1920, 1080, 1040, 1.0),
        sig(1920, 3840, 2160, 2100, 1.5),
    ]
}

/// 按生产的两步（建窗器按逻辑坐标 + tao 挑屏，必要时再按物理像素修正）算出面板最终的物理左上角。
fn effective_physical(
    placement: &super::PanelPlacement,
    displays: &[hm_domain::policy::DisplaySig],
) -> (i32, i32) {
    if let Some(fix) = placement.physical_fix {
        return (fix.x, fix.y);
    }
    let pick = super::tao_creation_display(placement.logical.x, placement.logical.y, displays)
        .expect("夹具：落在某块屏里");
    let s = displays[pick].scale();
    (
        (placement.logical.x * s).round() as i32,
        (placement.logical.y * s).round() as i32,
    )
}

/// 混合 DPI 下副屏左段的面板，保存 → 重启复位后物理坐标不变（旧实现只存逻辑坐标：
/// 1333 同时落在主屏逻辑矩形里，选屏与 tao 建窗都取主屏，面板跳到主屏物理 (1333, 66)）。
#[test]
fn mixed_dpi_panel_restores_to_its_saved_physical_position() {
    use super::{panel_bounds_value, resolve_extra_panel_placement, PhysAnchor};
    let displays = mixed_dpi();
    // 面板在副屏物理 (2000, 99)、逻辑尺寸 300×600：落盘（逻辑 = 物理 / 1.5）
    let saved = SavedBounds {
        x: 2000.0 / 1.5,
        y: 99.0 / 1.5,
        w: 300.0,
        h: 600.0,
    };
    let anchor = PhysAnchor { x: 2000, y: 99 };
    let value = panel_bounds_value(saved, Some(anchor));
    // 设置净化层保留物理坐标（与生产同一条路径）
    let stored = crate::settings::sanitize_settings_patch(&json!({ "extraWinDeckBounds": value }));
    let stored = stored.get("extraWinDeckBounds");
    let (saved2, anchor2) = (
        SavedBounds::from_value(stored),
        PhysAnchor::from_value(stored),
    );
    assert_eq!(anchor2, Some(anchor), "物理左上角随设置落盘");
    let primary = displays[0].monitor_area().work;
    let placement = resolve_extra_panel_placement(
        saved2,
        anchor2,
        ExtraPanel::Deck.offset_x(),
        &displays,
        &primary,
    );
    assert_eq!(
        effective_physical(&placement, &displays),
        (2000, 99),
        "重启后应回到副屏物理 (2000, 99)"
    );
    assert!(
        placement.physical_fix.is_some(),
        "tao 会把逻辑 (1333, 66) 挑到主屏：必须按物理像素修正"
    );
    // 只有逻辑四项（旧版本写的）：按哨兵默认落位，尺寸照留
    let legacy = resolve_extra_panel_placement(
        saved2,
        None,
        ExtraPanel::Deck.offset_x(),
        &displays,
        &primary,
    );
    let unplaced = SavedBounds {
        x: -1.0,
        y: -1.0,
        ..saved2
    };
    assert_eq!(
        legacy,
        resolve_extra_panel_placement(
            unplaced,
            None,
            ExtraPanel::Deck.offset_x(),
            &displays,
            &primary
        )
    );
    assert_eq!(legacy.physical_fix, None);
    assert_ne!(effective_physical(&legacy, &displays), (1333, 66));
    // 读不到显示器：没有物理路径，仍按逻辑坐标夹进主屏
    let blind =
        resolve_extra_panel_placement(saved2, None, ExtraPanel::Deck.offset_x(), &[], &primary);
    assert_eq!(
        blind.logical,
        super::resolve_extra_panel_bounds_on_displays(
            saved2,
            ExtraPanel::Deck.offset_x(),
            &[],
            &primary
        )
    );
}

/// 副屏右段（逻辑坐标只落在副屏里）不需要修正；反向布局（高 DPI 主屏）同样不需要。
#[test]
fn panel_outside_the_ambiguous_band_needs_no_physical_fix() {
    use super::{resolve_extra_panel_placement, PhysAnchor};
    let displays = mixed_dpi();
    let primary = displays[0].monitor_area().work;
    let saved = SavedBounds {
        x: 4000.0 / 1.5,
        y: 300.0 / 1.5,
        w: 300.0,
        h: 600.0,
    };
    let p = resolve_extra_panel_placement(
        saved,
        Some(PhysAnchor { x: 4000, y: 300 }),
        ExtraPanel::Deck.offset_x(),
        &displays,
        &primary,
    );
    assert_eq!(p.physical_fix, None);
    assert_eq!(effective_physical(&p, &displays), (4000, 300));
}

/// 保存时那块屏被拔掉 → 按物理坐标取最近的屏并夹进它的工作区。
#[test]
fn panel_on_an_unplugged_display_is_clamped_into_the_nearest_one() {
    use super::{physical_panel_target, PhysAnchor};
    let primary_only = vec![mixed_dpi()[0]];
    let t = physical_panel_target(
        SavedBounds {
            x: 2000.0 / 1.5,
            y: 66.0,
            w: 300.0,
            h: 600.0,
        },
        PhysAnchor { x: 2000, y: 99 },
        &primary_only,
    )
    .expect("有显示器");
    assert_eq!(t.display, 0);
    assert_eq!(t.anchor, PhysAnchor { x: 1620, y: 99 }, "夹回主屏右缘");
    assert_eq!((t.logical.width, t.logical.height), (300.0, 600.0));
}

#[test]
fn saved_position_is_clamped_into_work_area() {
    let b = resolve_extra_panel_bounds(
        SavedBounds {
            x: -3000.0,
            y: 500.0,
            w: 300.0,
            h: 600.0,
        },
        ExtraPanel::Opp.offset_x(),
        &wa(),
    );
    assert_eq!(b.x, 0.0, "拔掉副屏后面板要回到主屏");
    assert_eq!(b.y, 440.0, "500+600 超出 1040，回退到刚好放得下");
}

/// 接线守卫：全屏悬浮层与 4 扇面板恒载 hm-ui 悬浮层页 [`super::OVERLAY_PAGE`]（frontendDist
/// 根的 `overlay.html`，面板再拼 `?panel=`）。两个建窗函数只经 [`super::overlay_window_path`] 取 URL，它不读设置、
/// 不探资源表；建窗函数绑死 `AppHandle<Wry>`，接线那一跳归 Windows 真机清单（不加源码锁）。
#[test]
fn overlay_and_panel_windows_always_load_the_hm_ui_overlay_page() {
    use super::{overlay_window_path, OVERLAY_PAGE};
    use hm_domain::policy::EXTRA_PANELS;

    // 与 xtask `main_window::OVERLAY_PAGE` 同值：hm-ui 悬浮层页装在 frontendDist 根，不在 renderer/ 下
    assert_eq!(OVERLAY_PAGE, "overlay.html");
    assert_eq!(overlay_window_path(None), "overlay.html");
    let urls: Vec<String> = EXTRA_PANELS
        .iter()
        .map(|p| overlay_window_path(Some(*p)))
        .collect();
    assert_eq!(
        urls,
        [
            "overlay.html?panel=deck",
            "overlay.html?panel=opp",
            "overlay.html?panel=bg",
            "overlay.html?panel=arena",
        ]
    );
}
