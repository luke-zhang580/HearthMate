use super::{
    apply_fresh_install_lang, attach_arena_package_hints, attach_store_lookups, os_locale,
    pick_os_locale, portable_autostart_command, DataPlane, EngineHsInput,
};
use crate::context::{I18n, ShellState};
struct Ctx {
    shell: ShellState,
    settings: SettingsStore,
    i18n: I18n,
    tracker: std::sync::Arc<crate::engine_host::EngineHost>,
}
impl std::ops::Deref for Ctx {
    type Target = ShellState;
    fn deref(&self) -> &ShellState {
        &self.shell
    }
}
impl std::ops::DerefMut for Ctx {
    fn deref_mut(&mut self) -> &mut ShellState {
        &mut self.shell
    }
}
use crate::secrets::FileStore;
use crate::settings::SettingsStore;
use crate::state::Broadcaster;
use crate::stores::StoreLookups;

// 这些辅助函数接收本模块的测试 Ctx（未经过 AppContext::with 上锁）。
// 先经 c.tracker 读取 EngineHost 已发布的快照，再与测试设置和壳状态组帧。
// collect 读取发布槽，不等同于测试专用 EngineHost::with 的 fixture 访问门；
// 后者的锁秩约束由 engine_lock_inside_ctx_panics_in_debug_builds 单独验证。

/// 生产的 `hs`（[`build_hs_vm_with`]；引擎那四项锁外先取）。
fn build_hs_vm(c: &Ctx, data: &DataPlane) -> hm_contract::types::HsVM {
    let engine = EngineHsInput::collect(&c.tracker);
    super::build_hs_vm_with(
        &c.shell,
        &crate::settings_state::HsSettings::of(&c.settings),
        &engine,
        data,
    )
}

/// 生产的 `hs` 序列化形态（与帧里的 `hs` 同一口径）。
fn hs_json(c: &Ctx, data: &DataPlane) -> serde_json::Value {
    serde_json::to_value(build_hs_vm(c, data)).expect("hs 序列化")
}

/// 一帧（[`super::serial_frame`] 三段的测试形态：引擎侧锁外先取 → [`super::build_frame_with`]）。
fn build_frame(c: &mut Ctx, seq: i64, data: &DataPlane) -> crate::state::StateFrame {
    let engine = super::EngineFrameInput::collect(&c.tracker);
    build_frame_with(c, engine, seq, data)
}

fn build_frame_with(
    c: &mut Ctx,
    engine: super::EngineFrameInput,
    seq: i64,
    data: &DataPlane,
) -> crate::state::StateFrame {
    let settings = crate::settings_state::FrameSettings::of(&mut c.settings, &c.i18n, false);
    super::build_frame_with(&c.shell, settings, engine, seq, data)
}

/// 将一帧合回完整 `AppState` 对象。
fn build_state_map(
    c: &mut Ctx,
    seq: i64,
    data: &DataPlane,
) -> serde_json::Map<String, serde_json::Value> {
    build_frame(c, seq, data).to_state_map()
}

/// 测试专用的 EngineHost::with 先取 fixture 门；它的 engine 锁秩在 ctx 之前。
/// 在 AppContext::with 闭包中调用该测试入口，debug 构建必须报告反序。
/// 此用例检查测试访问门的嵌套约束，不表示生产 actor 持有一把供外部访问的引擎内容锁。
#[cfg(debug_assertions)]
#[test]
fn engine_lock_inside_ctx_panics_in_debug_builds() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    let nested = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ctx.with(|_c| ctx.engine().with(|_e| ()))
    }));
    let msg = nested
        .expect_err("Ctx 锁内取引擎锁必须报反序")
        .downcast::<String>()
        .map(|m| *m)
        .unwrap_or_default();
    assert!(msg.contains("engine") && msg.contains("ctx"), "{msg}");
}

/// 记录型效果替身：按调用顺序记下每一步。
#[derive(Default)]
struct Recorder {
    calls: std::cell::RefCell<Vec<&'static str>>,
    refuse_claim: bool,
}

impl Recorder {
    fn push(&self, step: &'static str) {
        self.calls.borrow_mut().push(step);
    }

    fn take(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.calls.borrow_mut())
    }
}

impl super::ShutdownEffects for Recorder {
    fn claim_shutdown(&self) -> bool {
        self.push("claim");
        !self.refuse_claim
    }
    fn checkpoint_state(&self) {
        self.push("checkpoint");
    }
    fn stop_integrations(&self) {
        self.push("integrations");
    }
    fn destroy_extra_windows(&self) {
        self.push("panels");
    }
    fn unregister_hotkeys(&self) {
        self.push("hotkeys");
    }
    fn destroy_tray(&self) {
        self.push("tray");
    }
    fn close_logger(&self) {
        self.push("close_logger");
    }
}

/// 清理每步**开始前**记步骤（重启看门狗据此判断卡在哪一步、要不要自己落盘），关日志之后才记
/// 「清理完成」；闸门没抢到（已清理过 / 看门狗已接手）时一步都不记。
#[test]
fn shutdown_notes_each_stage_before_running_it() {
    use crate::shutdown_stage::ShutdownStage;
    #[derive(Default)]
    struct Stages {
        log: std::cell::RefCell<Vec<String>>,
        refuse: bool,
    }
    impl Stages {
        fn push(&self, entry: impl Into<String>) {
            self.log.borrow_mut().push(entry.into());
        }
    }
    impl super::ShutdownEffects for Stages {
        fn claim_shutdown(&self) -> bool {
            !self.refuse
        }
        fn checkpoint_state(&self) {
            self.push("checkpoint");
        }
        fn stop_integrations(&self) {
            self.push("integrations");
        }
        fn destroy_extra_windows(&self) {
            self.push("panels");
        }
        fn unregister_hotkeys(&self) {
            self.push("hotkeys");
        }
        fn destroy_tray(&self) {
            self.push("tray");
        }
        fn close_logger(&self) {
            self.push("close_logger");
        }
        fn note_stage(&self, stage: ShutdownStage) {
            self.push(format!("@{stage:?}"));
        }
    }
    let fx = Stages::default();
    super::shutdown_steps(&fx);
    assert_eq!(
        fx.log.take(),
        [
            "@Checkpoint",
            "checkpoint",
            "@Integrations",
            "integrations",
            "@Panels",
            "panels",
            "@Hotkeys",
            "hotkeys",
            "@Tray",
            "tray",
            "@CloseLogger",
            "close_logger",
            "@Done"
        ]
    );
    let refused = Stages {
        refuse: true,
        ..Stages::default()
    };
    super::shutdown_steps(&refused);
    assert!(refused.log.take().is_empty(), "闸门没抢到时不记步骤");
    // 生产记账面：步骤存进上下文的 RuntimeFlags，看门狗从那里读
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    assert_eq!(ctx.runtime().shutdown_stage(), ShutdownStage::NotStarted);
    ctx.runtime().note_shutdown_stage(ShutdownStage::Panels);
    assert_eq!(ctx.runtime().shutdown_stage(), ShutdownStage::Panels);
}

/// 退出清理里**关日志是最后一步**。旧实现先关日志再停集成 / 收面板几何 / 销毁托盘，
/// 这些步骤的告警和「清理完成」全被丢掉（`admit` 在关闭后恒 false），排查「退出后面板位置
/// 没存」「OBS 录像没停」时日志是空的。经 [`super::ShutdownEffects`] 记录调用序列断言顺序；
/// 退出闸门未获准时不再重复执行清理。
#[test]
fn shutdown_closes_the_log_file_last() {
    let fx = Recorder::default();
    super::shutdown_steps(&fx);
    assert_eq!(
        fx.take(),
        [
            "claim",
            "checkpoint",
            "integrations",
            "panels",
            "hotkeys",
            "tray",
            "close_logger"
        ],
        "关日志必须是最后一步"
    );
    let again = Recorder {
        refuse_claim: true,
        ..Recorder::default()
    };
    super::shutdown_steps(&again);
    assert_eq!(again.take(), ["claim"], "只跑一次：闸门没抢到就不再清理");
}

/// 「启动时最小化到托盘」三项同时满足才隐藏；
/// 没有托盘宿主时必须照常显示，否则应用等于没启动。
#[test]
fn start_hidden_needs_start_minimized_tray_setting_and_a_live_tray() {
    use super::start_hidden;
    assert!(start_hidden(true, true, true));
    assert!(!start_hidden(false, true, true));
    assert!(!start_hidden(true, false, true));
    assert!(
        !start_hidden(true, true, false),
        "托盘没建起来：必须显示主窗"
    );
}

impl super::ReadyEffects for Recorder {
    fn start_services(&self) {
        self.push("services");
    }
    fn schedule_pending_replay(&self) {
        self.push("replay");
    }
    fn start_store_tasks(&self) {
        self.push("store_tasks");
    }
    fn spawn_background(&self) {
        self.push("background");
    }
    fn broadcast(&self) {
        self.push("broadcast");
    }
    fn place_main_window(&self) {
        self.push("place_main");
    }
    fn show_main_window(&self) {
        self.push("show_main");
    }
}

/// Ready 回调（事件循环主线程）只做 [`super::ReadyEffects`] 这几步——战绩重投
/// 交持久化线程、面板建窗 / `log.config` / 集成同步整体交阻塞池（`background`），不在回调里同步做；
/// 末尾只在「非启动隐藏」时显示主窗（旧实现无条件 `show_main_window`，第一阶段刚按设置 hide 的
/// 主窗在每次登录时又弹出来并抢焦点）。
#[test]
fn boot_runtime_only_shows_main_window_when_not_start_hidden() {
    // 启动隐藏时也先摆好主窗（place_main），只是不显示
    const READY: [&str; 6] = [
        "services",
        "replay",
        "store_tasks",
        "background",
        "broadcast",
        "place_main",
    ];
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    let fx = Recorder::default();
    super::ready_steps(&ctx, &fx);
    let mut shown = READY.to_vec();
    shown.push("show_main");
    assert_eq!(fx.take(), shown, "常态：Ready 末尾显示主窗");
    let mut patch = serde_json::Map::new();
    patch.insert("startMinimized".to_string(), serde_json::json!(true));
    patch.insert("minimizeToTray".to_string(), serde_json::json!(true));
    ctx.write_settings(&patch).expect("写盘");
    ctx.with(|c| c.tray_present = true);
    super::ready_steps(&ctx, &fx);
    assert_eq!(fx.take(), READY, "启动隐藏：不显示主窗");
    ctx.with(|c| c.tray_present = false);
    super::ready_steps(&ctx, &fx);
    assert_eq!(fx.take(), shown, "托盘没建起来：照常显示主窗");
}

/// Windows 自启按「Run 值是否**逐字**等于带引号的当前 exe」判定要不要重写。
/// 插件写的旧值（不带引号、末尾多一个空格，CWE-428）与换过安装目录后的旧路径都要被纠正；
/// 任务管理器里被禁用时与插件同口径重新启用；关掉时有值才删。
#[test]
fn windows_autostart_plan_rewrites_unquoted_or_stale_run_values() {
    use super::{AutoLaunchSource, WindowsAutostartPlan as P};
    // 设置页主动打开（UserToggle）的口径；启动期对账见下一条
    let plan = |cur, disabled, want, cmd| {
        super::windows_autostart_plan(cur, disabled, want, cmd, AutoLaunchSource::UserToggle)
    };
    let cmd = r#""C:\Program Files\HearthMate\hearthmate.exe""#;
    assert_eq!(plan(Some(cmd), false, true, Some(cmd)), P::Keep);
    // 插件写的旧值：没引号、尾随空格
    assert_eq!(
        plan(
            Some(r"C:\Program Files\HearthMate\hearthmate.exe "),
            false,
            true,
            Some(cmd)
        ),
        P::Write
    );
    // 换了安装目录（按用户 → 全机）
    assert_eq!(
        plan(
            Some(r#""C:\Users\u\AppData\Local\Programs\HearthMate\hearthmate.exe""#),
            false,
            true,
            Some(cmd)
        ),
        P::Write
    );
    assert_eq!(plan(None, false, true, Some(cmd)), P::Write);
    assert_eq!(
        plan(Some(cmd), true, true, Some(cmd)),
        P::Write,
        "设置页主动打开 + 任务管理器禁用：一并置回启用"
    );
    assert_eq!(plan(Some(cmd), false, false, Some(cmd)), P::Delete);
    assert_eq!(plan(None, false, false, None), P::Keep);
    // 要开却拿不到可用路径：不写半截值
    assert_eq!(plan(None, false, true, None), P::Keep);
}

/// 启动期对账不把任务管理器里的「已禁用」改回「已启用」，只修 Run 值。
/// 旧实现 `windows_autostart_plan(Some(cmd), true, true, Some(cmd)) == Write`：用户在任务管理器
/// 里禁用之后手动打开一次应用，此后每次开机它又自动启动。
#[test]
fn boot_reconcile_respects_task_manager_disabled() {
    use super::{windows_autostart_plan as plan, AutoLaunchSource as S, WindowsAutostartPlan as P};
    let cmd = r#""C:\Program Files\HearthMate\hearthmate.exe""#;
    let stale = r"C:\Program Files\HearthMate\hearthmate.exe ";
    assert_eq!(
        plan(Some(cmd), true, true, Some(cmd), S::Boot),
        P::Keep,
        "启动 + 任务管理器禁用：什么都不改"
    );
    assert_eq!(
        plan(Some(stale), true, true, Some(cmd), S::Boot),
        P::RepairRun,
        "启动 + Run 值过期 + 任务管理器禁用：只修 Run 值，禁用保留"
    );
    assert_eq!(plan(None, false, true, Some(cmd), S::Boot), P::RepairRun);
    assert_eq!(plan(Some(cmd), false, true, Some(cmd), S::Boot), P::Keep);
    assert_eq!(
        plan(Some(cmd), true, true, Some(cmd), S::UserToggle),
        P::Write,
        "设置页主动打开 + 任务管理器禁用：一并置回启用"
    );
    // 关掉自启：两种来源都删 Run 值
    assert_eq!(plan(Some(cmd), true, false, Some(cmd), S::Boot), P::Delete);
    assert_eq!(
        plan(Some(cmd), true, false, Some(cmd), S::UserToggle),
        P::Delete
    );
}

/// 两个自启入口各自定死来源——启动期对账不把任务管理器里的「已禁用」改回启用，
/// 设置页主动打开才一并置回启用。入口经闭包驱动、接上真判定，
/// AutoLaunchSource 由入口固定，不由调用方传入。
#[test]
fn auto_launch_sources_are_wired_boot_and_user_toggle() {
    use super::{
        auto_launch_on_boot, auto_launch_user_toggle, windows_autostart_plan, AutoLaunchSource,
        WindowsAutostartPlan as P,
    };
    let cmd = r#""C:\Program Files\HearthMate\hearthmate.exe""#;
    // Run 值完好、任务管理器里已禁用、设置要开
    let plan =
        |source: AutoLaunchSource| windows_autostart_plan(Some(cmd), true, true, Some(cmd), source);
    assert_eq!(auto_launch_on_boot(|s| s), AutoLaunchSource::Boot);
    assert_eq!(auto_launch_user_toggle(|s| s), AutoLaunchSource::UserToggle);
    assert_eq!(
        auto_launch_on_boot(plan),
        P::Keep,
        "启动期对账不得把任务管理器里的「已禁用」改回启用"
    );
    assert_eq!(
        auto_launch_user_toggle(plan),
        P::Write,
        "设置页主动打开：连同「已禁用」一起置回启用"
    );
}

/// StartupApproved 值的「禁用」判定（与 auto-launch 同口径：末 8 字节全零 = 启用）。
#[test]
fn startup_approved_disabled_matches_task_manager_encoding() {
    use super::startup_approved_disabled as disabled;
    assert!(!disabled(&[0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    assert!(disabled(&[
        0x03, 0, 0, 0, 0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x01
    ]));
    assert!(
        !disabled(&[0x03]),
        "长度不够：按启用（不因读不懂就改用户设置）"
    );
}

#[test]
fn portable_autostart_command_accepts_only_one_absolute_executable() {
    assert_eq!(
        portable_autostart_command(r#"  "C:\Games\HearthMate\HearthMate.exe"  "#)
            .expect("合法盘符路径"),
        r#""C:\Games\HearthMate\HearthMate.exe""#
    );
    assert_eq!(
        portable_autostart_command(r"\\server\share\HearthMate.exe").expect("合法 UNC 路径"),
        r#""\\server\share\HearthMate.exe""#
    );
    for bad in [
        "",
        "HearthMate.exe",
        r"C:HearthMate.exe",
        "C:\\HearthMate.exe\" --evil",
        "C:\\HearthMate.exe\r\ncalc.exe",
        r"\\server",
    ] {
        assert!(
            portable_autostart_command(bad).is_err(),
            "必须拒绝不安全路径：{bad:?}"
        );
    }
}

/// 运行期契约测试的「全填满」夹具：`Ctx` 与数据面的每个输入都有值。
fn maximal_frame_inputs(dir: &std::path::Path) -> (Ctx, DataPlane) {
    // 预置一份带凭据占位、文件回落里却没有对应条目的 settings.json，让 obsSecretIssue /
    // twitchSecretIssue 在真实装配链上被点亮（而不是靠改 Ctx/DataPlane 造假字段）
    std::fs::write(
        dir.join("settings.json"),
        serde_json::json!({
            "settingsVersion": hm_domain::settings_rules::CURRENT_SETTINGS_VERSION,
            "obsPassword": "keyring:v1:obsPassword",
            "twitchOauth": "keyring:v1:twitchOauth",
        })
        .to_string(),
    )
    .expect("预置 settings.json");
    let mut c = ctx(dir);
    let mut patch = serde_json::Map::new();
    for key in ["obsEnabled", "twitchEnabled", "httpOverlayEnabled"] {
        patch.insert(key.to_string(), serde_json::json!(true));
    }
    c.settings.set(&patch).expect("写盘");
    c.hs_install_dir = r"C:\HS".to_string();
    c.watcher_logs_dir = Some(r"C:\HS\Logs".to_string());
    c.hs_process_running = true;
    c.hs_process_detection_error = true;
    c.log_config_changed = true;
    c.log_config_error = Some(hm_contract::types::HostErrorVM {
        kind: hm_contract::types::ErrKind::Perm,
        detail: "denied".to_string(),
    });
    c.update_available = Some("v9.9.9".to_string());
    c.update_check_error = Some(hm_contract::types::HostErrorVM {
        kind: hm_contract::types::ErrKind::Net,
        detail: "offline".to_string(),
    });
    c.hotkey_register_failures = vec![hm_contract::types::HotkeyRegisterFailure {
        key: "hotkeyToggleOverlay".to_string(),
        accel: "Alt+H".to_string(),
        // 可选字段也填满
        reason: Some(hm_contract::types::HotkeyFailureReason::Duplicate),
        conflicts_with: Some("hotkeyNextDeck".to_string()),
    }];
    c.auto_launch_error = Some(hm_contract::types::HostErrorVM {
        kind: hm_contract::types::ErrKind::Perm,
        detail: "reg".to_string(),
    });
    c.hs_window_vm = Some(hm_contract::types::HsWindowVM::default());
    c.onboard.hs_logs_silent = true;
    c.onboard.hs_path_reject = Some(crate::hs_path::HsPathReject::Missing);
    let db = hm_data::cards::CardsDb::new(
        dir.join("cards"),
        hm_data::cards::db::CardsDbOptions::default(),
    );
    let rules = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
    let mut engine = crate::engine::Engine::new(std::sync::Arc::new(db), "zhCN", &rules);
    engine.tracker_mut().scene = Some("GAMEPLAY".to_string());
    engine.set_watcher_error(Some("tail failed".to_string()));
    engine.set_watcher_issues(vec![hm_contract::types::IngestIssue {
        kind: hm_contract::types::IngestIssueKind::ReadFailing,
        n: 3,
        file: "Power.log".to_string(),
        detail: Some("tail failed".to_string()),
    }]);
    engine.set_catchup(Some(hm_contract::types::CatchupVM {
        phase: hm_contract::types::CatchupPhase::Replay,
        bytes_done: 1,
        bytes_total: 2,
    }));
    engine.set_mem_reader(
        Some(hm_contract::types::MemReaderVM {
            attached: true,
            ..Default::default()
        }),
        None,
    );
    c.tracker.install(engine);
    let data = DataPlane {
        arena_season: season_fixture(),
        arena_runs_total: 4,
        arena_draft_mode: Some("DRAFTING".to_string()),
        arena_offer: Some(hm_contract::types::ArenaOfferVM::default()),
        pending_match_writes: Some(hm_contract::types::PendingMatchWritesVM::default()),
        // 本次运行丢了局；计数为 0 时缺省，因此夹具显式设为非零。
        lost_matches: Some(hm_contract::types::LostMatchesVM {
            count: 1,
            last_at: 5,
        }),
        cloud_stats_updated_at: Some(1),
        cloud_stats_fetched_at: Some(2),
        cloud_stats_stale_at: Some(3),
        card_sets_degraded: true,
        update_source_configured: true,
        store_issues: vec![hm_contract::types::StoreIssue::default()],
        loop_health: hm_contract::types::LoopHealthVM::default(),
        restore_notice: Some(hm_contract::types::RestoreNoticeVM::default()),
        arena_redraft: Some(hm_contract::types::ArenaRedraftVM::default()),
        // 离线快照模式
        net_health: Some(hm_contract::types::NetHealthVM {
            slow: true,
            slow_since: Some(4),
            cn_fallback_error: Some(hm_core::err_kind::other("HTTP 503")),
        }),
        // 三个集成各自都有状态可报（连上 / 认证失败 / 已监听 / token 重生成）
        shell: crate::context::ShellPlane {
            integrations: crate::context::IntegrationsFrame {
                obs_connected: true,
                obs_foreign_recording: true,
                obs_auth_failed: true,
                obs_remote_blocked: true,
                twitch_connected: true,
                twitch_auth_error: Some("Login authentication failed".to_string()),
                http_overlay_ready: true,
                http_overlay_error: Some(hm_contract::types::HttpOverlayErrorVM {
                    kind: hm_contract::types::HttpOverlayErrorKind::PortInUse,
                    port: Some(9666),
                    detail: "address in use".to_string(),
                }),
                http_overlay_token_reset: true,
            },
            extra_deck_window_ready: true,
        },
        ..DataPlane::default()
    };
    (c, data)
}

fn season_fixture() -> hm_contract::types::ArenaSeasonVM {
    hm_contract::types::ArenaSeasonVM {
        start_ts: 1_700_000_000_000,
        underground: Some(hm_contract::types::ArenaSeasonModeVM {
            games: 3,
            wins: 12,
            losses: 5,
            high_wins: 1,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn ctx(dir: &std::path::Path) -> Ctx {
    Ctx {
        settings: SettingsStore::load(
            dir.join("settings.json"),
            Box::new(FileStore::in_dir(dir)),
            0,
        ),
        i18n: I18n::default(),
        tracker: crate::engine_host::EngineHost::shared(),
        shell: ShellState {
            hs_process_running: false,
            hs_process_detection_error: false,
            hs_pid: None,
            log_config_changed: false,
            log_config_error: None,
            log_ingest_error: None,
            obs_awaiting_fresh_game_state: false,
            watcher_logs_dir: None,
            hs_install_dir: String::new(),
            hs_window: None,
            hs_window_vm: None,
            hs_window_key: String::new(),
            is_quitting: false,
            tray_present: false,
            last_my_turn: false,
            update_available: None,
            update_check_error: None,
            update_check_scheduled: false,
            hotkey_register_failures: Vec::new(),
            auto_launch_error: None,
            last_clipboard_text: String::new(),
            last_announced_deck: String::new(),
            clipboard_watch: crate::context::ClipboardWatch::default(),
            overlay_ignoring: true,
            overlay_ignoring_applied: None,
            overlay_rects: Vec::new(),
            overlay_direct_rects: Vec::new(),
            overlay_played_pool: None,
            own_overlay_foreground: false,
            onboard: crate::context::OnboardDiag::default(),
        },
    }
}

/// 炉石进程刚退出（在跑 → 不在跑）时置 OBS「等新对局」闩，
/// 残留的「对局中」状态不得在炉石重开后误触发开录。探测失败 / 本来就没跑不置。
#[test]
fn hs_process_exit_arms_obs_awaiting_fresh_latch() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    c.hs_process_running = true;
    assert!(super::note_hs_process_probe(&mut c, None, false, false));
    assert!(c.obs_awaiting_fresh_game_state, "炉石退出要置闩");
    // 重开炉石不解闩（解闩归 OBS 那一拍：tracker 不在对局中时）
    assert!(super::note_hs_process_probe(&mut c, Some(42), true, false));
    assert!(c.obs_awaiting_fresh_game_state);
    let mut idle = ctx(dir.path());
    assert!(!super::note_hs_process_probe(&mut idle, None, false, false));
    assert!(!idle.obs_awaiting_fresh_game_state, "本来就没跑不置闩");
}

/// log.config 自检拆成「锁外 IO（`run_hs_log_config`）+ 锁内落账（`apply_hs_log_config`）」，
/// 落账那一半是纯内存：冒烟不动、拿不到 `%LOCALAPPDATA%` 记「不可用」、读改写结论照旧落进 `Ctx`。
#[test]
fn log_config_check_applies_an_out_of_lock_result() {
    use crate::context::apply_hs_log_config;
    use crate::log_config::{run_hs_log_config, HsLogConfigRun};
    const T: i64 = 1_758_600_000_000;
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    assert!(matches!(run_hs_log_config(true), HsLogConfigRun::Skipped));
    apply_hs_log_config(&mut c, HsLogConfigRun::Skipped, T);
    assert!(c.log_config_error.is_none() && !c.log_config_changed);
    apply_hs_log_config(&mut c, HsLogConfigRun::NoLocalAppData, T);
    assert_eq!(
        c.log_config_error,
        Some(hm_contract::types::HostErrorVM {
            kind: hm_contract::types::ErrKind::Other,
            detail: hm_domain::log_config_text::LOG_CONFIG_NO_LOCALAPPDATA.to_string(),
        })
    );
    apply_hs_log_config(
        &mut c,
        HsLogConfigRun::Done(Ok(("log.config".into(), false))),
        T,
    );
    assert!(c.log_config_error.is_none(), "读改写成功清掉错误");
}

/// 「我已重启」重跑发现文件已合规，不再等于「已生效」——只有炉石进程真换过
/// （创建时间晚于写入）才清「需要重启」。修前第二次自检 changed=false 直接把它清掉。
#[test]
fn log_config_restart_stays_pending_until_hearthstone_really_restarts() {
    const T: i64 = 1_758_600_000_000;
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    // 首启时炉石已经开着（进程创建于写入之前）
    super::note_hs_launch(&mut c, Some(7), Some(T - 60_000));
    crate::context::apply_log_config_result(&mut c, Ok(("log.config".into(), true)), T);
    assert!(c.log_config_changed, "炉石早于写入启动：需要重启");
    // 没重启就点「我已重启」：文件已合规（changed=false）
    crate::context::apply_log_config_result(&mut c, Ok(("log.config".into(), false)), T + 10_000);
    assert!(c.log_config_changed, "文件已合规不等于炉石已读到新配置");
    // 同一个进程再探一拍：仍需要
    assert!(!super::note_hs_launch(&mut c, Some(7), Some(T - 60_000)));
    assert!(c.log_config_changed);
    // 真重启：新进程创建于写入之后 → 翻转并清掉
    assert!(super::note_hs_launch(&mut c, Some(9), Some(T + 20_000)));
    assert!(!c.log_config_changed);
    assert_eq!(
        hs_json(&c, &DataPlane::default()).get("logConfigChanged"),
        None
    );
}

/// 日志配置重启提醒的反例：写入时炉石没开 → 之后启动的炉石自然读到新配置，不挂 warn。
#[test]
fn log_config_written_while_hearthstone_idle_is_not_pending() {
    const T: i64 = 1_758_600_000_000;
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    super::note_hs_launch(&mut c, None, None);
    crate::context::apply_log_config_result(&mut c, Ok(("log.config".into(), true)), T);
    assert!(!c.log_config_changed);
    assert!(!super::note_hs_launch(&mut c, Some(9), Some(T + 30_000)));
    assert!(!c.log_config_changed);
    // 启动期写入早于第一拍探测：未探测前暂按需要，第一拍探到「没在跑」即清
    let mut boot = ctx(dir.path());
    crate::context::apply_log_config_result(&mut boot, Ok(("log.config".into(), true)), T);
    assert!(boot.log_config_changed);
    assert!(super::note_hs_launch(&mut boot, None, None));
    assert!(!boot.log_config_changed);
}

/// 写失败：err 行而不是「需要重启」，进程探测也不把它改回来。
#[test]
fn log_config_write_failure_is_an_error_not_a_restart_prompt() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    super::note_hs_launch(&mut c, Some(7), Some(0));
    crate::context::apply_log_config_result(
        &mut c,
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "denied",
        )),
        1,
    );
    assert!(!c.log_config_changed);
    assert_eq!(
        c.log_config_error.as_ref().map(|e| e.kind),
        Some(hm_contract::types::ErrKind::Perm),
        "类别按 io 错误在源头判定"
    );
    assert!(!super::note_hs_launch(&mut c, Some(7), Some(0)));
    assert!(!c.log_config_changed);
}

/// 安装目录（临时目录）第一次知道就写出 `client.config`，同一个目录不强制时不再碰盘；只读文件写不进去：
/// 不提权、记下失败（状态页那一行露出），不挂「需要重启」；去掉只读后重试写成、那一行收起。
#[test]
fn client_config_follows_the_install_dir_and_records_failures() {
    use crate::test_support::set_readonly;
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    let install = dir.path().join("hs");
    std::fs::create_dir(&install).expect("建安装目录");
    let file = install.join("client.config");
    let error = || ctx.with(|c| c.onboard.client_config_error.clone());
    assert!(!super::refresh_client_config(&ctx, false, true));
    assert_eq!(error(), None, "还不知道安装目录：不写、不报错");
    ctx.with(|c| c.hs_install_dir = install.to_string_lossy().into_owned());
    assert!(!super::refresh_client_config(&ctx, false, false));
    assert_eq!(
        std::fs::read(&file).expect("写出"),
        b"[Log]\r\nFileSizeLimit.Int=-1\r\n"
    );
    std::fs::remove_file(&file).expect("删");
    assert!(!super::refresh_client_config(&ctx, false, false));
    assert!(!file.exists(), "同一个安装目录不强制时不重做");
    std::fs::write(&file, b"[Log]\r\nFileSizeLimit.Int=10240\r\n").expect("写");
    set_readonly(&file, true);
    let flipped = super::refresh_client_config(&ctx, false, true);
    set_readonly(&file, false);
    assert!(flipped, "写失败：那一行露出");
    let failed = error().expect("写失败要记下");
    assert!(failed.detail.contains("client.config"), "{failed:?}");
    assert_eq!(
        failed.kind,
        hm_contract::types::ErrKind::Perm,
        "只读文件是权限不足"
    );
    assert_eq!(
        std::fs::read(&file).expect("读回"),
        b"[Log]\r\nFileSizeLimit.Int=10240\r\n"
    );
    assert!(!ctx.with(|c| c.log_config_changed), "不挂「需要重启」");
    assert!(super::refresh_client_config(&ctx, false, true));
    assert_eq!(error(), None, "重试写成：那一行收起");
    assert_eq!(
        std::fs::read(&file).expect("读回"),
        b"[Log]\r\nFileSizeLimit.Int=-1\r\n"
    );
    ctx.with(|c| c.hs_install_dir.clear());
    assert!(!super::refresh_client_config(&ctx, false, false));
    assert_eq!(ctx.with(|c| c.onboard.client_config_dir.clone()), "");
}

/// `client.config` 写失败经壳层输入进状态页：帧里「日志大小上限」一行随失败露出、随清掉收起；`hs` 不多字段。
#[test]
fn status_page_shows_the_client_config_row_only_after_a_failed_write() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let row = |c: &mut Ctx| {
        let hot = build_frame(c, 1, &DataPlane::default()).hot_map();
        let found = hot["status"]["page"]["rows"]
            .as_array()
            .expect("状态页行")
            .iter()
            .find(|r| r["id"] == "st-clientconfig")
            .cloned();
        assert!(hot["hs"].get("clientConfigError").is_none());
        found
    };
    assert_eq!(row(&mut c), None);
    c.onboard.client_config_error = Some(hm_core::err_kind::other(
        "rename C:\\HS\\client.config 失败",
    ));
    let shown = row(&mut c).expect("写失败：露出");
    assert_eq!(shown["tone"], serde_json::json!("warn"));
    assert_eq!(
        shown["text"]["key"],
        serde_json::json!("clientConfig.writeFailed")
    );
    c.onboard.client_config_error = None;
    assert_eq!(row(&mut c), None);
}

/// 重算安装目录报「目录或拒绝原因变了」——进程探测一拍与 set-setting 的
/// 重算副作用据此广播；缓存新鲜时不重算、不报变化。
#[test]
fn refresh_hs_install_dir_reports_reject_changes() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    let set_path = |v: &str| {
        let mut patch = serde_json::Map::new();
        patch.insert("hsPath".to_string(), serde_json::json!(v));
        ctx.write_settings(&patch).expect("写盘");
    };
    // 先建立本机自动探测基线：Windows 开发机可能已安装炉石，首次探测允许改变目录。
    super::refresh_hs_install_dir_in(&ctx);
    assert!(
        !super::refresh_hs_install_dir_in(&ctx),
        "自动探测缓存新鲜：不报变化"
    );
    set_path(r"C:\no-such-dir");
    assert!(
        super::refresh_hs_install_dir_in(&ctx),
        "手填不存在的目录：拒绝原因出现"
    );
    assert_eq!(
        ctx.with(|c| c.onboard.hs_path_reject),
        Some(crate::hs_path::HsPathReject::Missing)
    );
    assert!(
        !super::refresh_hs_install_dir_in(&ctx),
        "缓存新鲜：不重算、不报变化"
    );
    set_path("");
    assert!(
        super::refresh_hs_install_dir_in(&ctx),
        "改回自动探测：拒绝原因消失"
    );
    assert_eq!(ctx.with(|c| c.onboard.hs_path_reject), None);
}

/// 主窗收在托盘里（没有任务栏按钮）时「我方回合」改闪炉石窗口；主窗在任务栏上照旧闪主窗；
/// 炉石没在跑 / 窗口不在时不拿句柄（旧实现只闪主窗，出厂设置下提醒不可见）。
#[test]
fn turn_flash_falls_back_to_the_hearthstone_window_when_main_is_in_the_tray() {
    use hm_domain::policy::{turn_flash_target, TurnFlashTarget as T};
    assert_eq!(turn_flash_target(true, Some(0xA0B2C)), T::Main);
    assert_eq!(
        turn_flash_target(false, Some(0xA0B2C)),
        T::Hearthstone(0xA0B2C),
        "主窗在托盘里：改闪炉石窗口"
    );
    assert_eq!(turn_flash_target(false, None), T::Nothing);
    let dir = tempfile::tempdir().expect("临时目录");
    let with_window = |c: &mut Ctx, running: bool, present: bool| {
        c.hs_process_running = running;
        c.hs_window = Some(hm_memory::protocol::HsWindow {
            present,
            hwnd: Some(0xA0B2C),
            ..hm_memory::protocol::HsWindow::absent(0)
        });
    };
    let mut c = ctx(dir.path());
    with_window(&mut c, true, true);
    assert_eq!(super::hs_window_handle(&c), Some(0xA0B2C));
    with_window(&mut c, false, true);
    assert_eq!(super::hs_window_handle(&c), None, "炉石没在跑");
    with_window(&mut c, true, false);
    assert_eq!(super::hs_window_handle(&c), None, "窗口不在");
}

/// 退出途中收到第二实例 → 计划为「收尾完重启」并记下标记；常态只拉主窗、不记标记；
/// 冒烟从不重启。接线（单实例回调 → `on_second_instance`，Exit 分支先清理后按标记重启）随 lib.rs 的
/// 主线程入口一起钉在 `crate::tests::main_thread_entry_points_are_guarded`（A10 白名单）。
#[test]
fn second_instance_during_quit_restarts_after_exit() {
    use hm_domain::policy::SecondInstancePlan as P;
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    assert_eq!(super::note_second_instance(&ctx), P::ShowMain);
    assert!(!ctx.runtime().restart_after_exit(), "常态不记重启");
    ctx.with(|c| c.is_quitting = true);
    assert_eq!(super::note_second_instance(&ctx), P::RestartAfterExit);
    assert!(
        ctx.runtime().restart_after_exit(),
        "退出中收到第二实例：收尾完重启"
    );
    assert_eq!(
        hm_domain::policy::second_instance_plan(true, true),
        P::ShowMain,
        "冒烟从不重启"
    );
}

/// 进程探测在持安装目录缓存锁期间 panic 过（监督器已重启循环、锁已毒化），之后的重算
/// 照常进行。旧实现 `lock() else return false`：此后整会话恒报「没变」，换了目录状态页也不跟。
#[test]
fn refresh_hs_install_dir_recovers_from_a_poisoned_cache_lock() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = std::sync::Arc::new(crate::context::test_context(dir.path()));
    let poison = std::sync::Arc::clone(&ctx);
    let joined = std::thread::spawn(move || {
        let _g = poison.runtime().hs_dir_cache.lock().expect("持锁");
        panic!("探测途中 panic");
    })
    .join();
    assert!(joined.is_err());
    assert!(ctx.runtime().hs_dir_cache.is_poisoned(), "夹具：锁已毒化");
    let mut patch = serde_json::Map::new();
    patch.insert("hsPath".to_string(), serde_json::json!(r"C:\no-such-dir"));
    ctx.write_settings(&patch).expect("写盘");
    assert!(
        super::refresh_hs_install_dir_in(&ctx),
        "锁毒化后仍要重算：手填不存在的目录，拒绝原因出现"
    );
    assert_eq!(
        ctx.with(|c| c.onboard.hs_path_reject),
        Some(crate::hs_path::HsPathReject::Missing)
    );
    assert!(!ctx.runtime().hs_dir_cache.is_poisoned(), "毒化标记已清");
    assert!(
        !super::refresh_hs_install_dir_in(&ctx),
        "恢复之后缓存照常生效：不重算、不报变化"
    );
}

#[test]
fn hs_vm_reports_custom_path_rejection() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    assert_eq!(
        hs_json(&c, &DataPlane::default()).get("hsPathRejected"),
        None
    );
    c.onboard.hs_path_reject = Some(crate::hs_path::HsPathReject::NotHearthstone);
    assert_eq!(
        hs_json(&c, &DataPlane::default())["hsPathRejected"],
        serde_json::json!("notHs")
    );
}

#[test]
fn hs_vm_reports_hearthstone_logs_silent() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    assert_eq!(hs_json(&c, &DataPlane::default()).get("logsSilent"), None);
    c.onboard.hs_logs_silent = true;
    assert_eq!(
        hs_json(&c, &DataPlane::default())["logsSilent"],
        serde_json::json!(true)
    );
}

/* ───────── 对手传说组提示 ───────── */

/// 竞技场对局里对手打出本机表里的面卡 → `opp.arenaPackageHints` 列出同组其余；
/// 非竞技场 / 空表不叠；卡库缺卡时卡名用 id。
#[test]
fn arena_package_hints_attach_only_in_arena_games() {
    use hm_data::arena::packages::{ArenaPackageGroup, ArenaPackageIndex};
    let groups: indexmap::IndexMap<String, ArenaPackageGroup> = indexmap::IndexMap::from([(
        "LEG_A".to_string(),
        ArenaPackageGroup {
            members: vec!["A_1".to_string(), "A_2".to_string()],
            ..ArenaPackageGroup::default()
        },
    )]);
    let index = ArenaPackageIndex::from_groups(&groups);
    let snap_of = |game_type: &str| hm_contract::types::AppState {
        game: hm_contract::types::GameVM {
            game_type: Some(game_type.to_string()),
            ..hm_contract::types::GameVM::default()
        },
        opp: hm_contract::types::OppVM {
            played: vec![hm_contract::types::OppCardVM {
                card_id: "LEG_A".to_string(),
                name: "传说 A".to_string(),
                cost: 5,
                count: 1,
                premium: None,
                rarity: None,
                ..hm_contract::types::OppCardVM::default()
            }],
            ..hm_contract::types::OppVM::default()
        },
        ..hm_contract::types::AppState::default()
    };
    let mut arena = snap_of("GT_UNDERGROUND_ARENA");
    attach_arena_package_hints(&mut arena, &index, None);
    let hints = arena
        .opp
        .arena_package_hints
        .clone()
        .expect("竞技场对局要叠提示");
    assert_eq!(hints.len(), 1);
    assert_eq!(hints[0].face.card_id, "LEG_A");
    let rest: Vec<&str> = hints[0].rest.iter().map(|c| c.card_id.as_str()).collect();
    assert_eq!(rest, vec!["A_1", "A_2"]);
    assert_eq!(hints[0].rest[0].name, "A_1", "卡库缺卡时卡名用 id");
    let json = serde_json::to_value(&arena.opp).expect("序列化");
    assert_eq!(
        json["arenaPackageHints"][0]["rest"][1]["cardId"],
        serde_json::json!("A_2")
    );

    let mut ranked = snap_of("GT_RANKED");
    attach_arena_package_hints(&mut ranked, &index, None);
    assert!(ranked.opp.arena_package_hints.is_none(), "非竞技场不叠");
    let mut empty = snap_of("GT_ARENA");
    attach_arena_package_hints(&mut empty, &ArenaPackageIndex::default(), None);
    assert!(empty.opp.arena_package_hints.is_none(), "空表不叠");
}

/* ───────── 数据面叠加（attach_store_lookups） ───────── */

fn lookups() -> StoreLookups {
    use crate::stores::MatchLite;
    // 指纹走与 `Stores::state_lookups()` 同一个函数，用例因此能覆盖「码不同但牌表相同」那条路
    let row = |deck: Option<&str>, opp: Option<&str>, result: &str| MatchLite {
        deck_fingerprint: hm_core::deckstring::deck_list_fingerprint(deck),
        deck_code: deck.map(str::to_owned),
        opp_name: opp.map(str::to_owned),
        opp_class: None,
        result: result.to_string(),
        game_type: None,
    };
    StoreLookups {
        matches: vec![
            row(Some(DECK_A), Some("Foo#1234"), "WON"),
            row(Some(DECK_A_SHARE), Some("Foo#1234"), "LOST"),
            row(Some(DECK_A), Some("Bar#9"), "WON"),
            row(Some(DECK_B), Some("Foo#1234"), "WON"),
            row(None, None, "WON"),
        ]
        .into(),
        ..StoreLookups::default()
    }
}

/// 一套真卡组（德鲁伊 + 三张牌）。
const DECK_A: &str = "AAECAa0GAewHAoYIicMCAA==";
/// 同一套牌的「分享卡组」整段文本。落库时 `deckCode` 可能是用户粘贴的这一整段，
/// 逐字比就漏了，`matchesShareDeckList` 先抽码再比牌表。
const DECK_A_SHARE: &str = "### 我的卡组\n# 职业：德鲁伊\nAAECAa0GAewHAoYIicMCAA==\n# 1x 蓝腮战士";
/// 另一套牌（同英雄、牌表不同），不得混进上面那套的战绩。
const DECK_B: &str = "AAECAa0GAAGGCAA=";

#[test]
fn deck_record_counts_only_matches_sharing_the_card_list() {
    let mut snap = hm_contract::types::AppState {
        deck: Some(hm_contract::types::DeckVM {
            code: Some(DECK_A.to_string()),
            ..hm_contract::types::DeckVM::default()
        }),
        ..hm_contract::types::AppState::default()
    };
    attach_store_lookups(&mut snap, &lookups());
    let record = snap
        .deck
        .as_ref()
        .and_then(|d| d.record.clone())
        .expect("应有战绩");
    assert_eq!(
        (record.w, record.l),
        (2, 1),
        "同牌表三局（含一局存的是分享文本），另一套牌与无码的那局都不算"
    );
    assert!(
        (record.rate - 67.0).abs() < 1e-9,
        "胜率是 0–100 的整数百分比"
    );
    // 战绩胶囊的形状通道随行下发（67 ≥ 56 → 高），渲染层不再 wrShapeClass
    assert_eq!(record.rate_tone, hm_contract::match_views::WrTone::High);
}

#[test]
fn deck_record_absent_without_code() {
    let mut snap = hm_contract::types::AppState {
        deck: Some(hm_contract::types::DeckVM::default()),
        ..hm_contract::types::AppState::default()
    };
    attach_store_lookups(&mut snap, &lookups());
    assert!(snap.deck.as_ref().and_then(|d| d.record.as_ref()).is_none());
    assert!(
        snap.deck
            .as_ref()
            .and_then(|d| d.lib_deck_id.as_ref())
            .is_none(),
        "没有卡组码不认库里哪一套"
    );
}

/// `deck.libDeckId` 先认码文本相同的第一套（同牌表的分享整段排在前面也不抢），
/// 认不出再按牌表指纹认第一套；
/// 库里没有同牌表的一套时缺省。
#[test]
fn lib_deck_id_prefers_text_then_deck_list_fingerprint() {
    use crate::stores::DeckLibLite;
    let lite = |id: &str, code: &str| DeckLibLite {
        id: id.to_string(),
        code: code.to_string(),
        fingerprint: hm_core::deckstring::deck_list_fingerprint(Some(code)),
    };
    let current = |code: &str, lib: Vec<DeckLibLite>| {
        let mut snap = hm_contract::types::AppState {
            deck: Some(hm_contract::types::DeckVM {
                code: Some(code.to_string()),
                ..hm_contract::types::DeckVM::default()
            }),
            ..hm_contract::types::AppState::default()
        };
        let lk = StoreLookups {
            deck_lib: lib,
            ..StoreLookups::default()
        };
        attach_store_lookups(&mut snap, &lk);
        snap.deck.and_then(|d| d.lib_deck_id)
    };
    let full = || {
        vec![
            lite("b", DECK_B),
            lite("share", DECK_A_SHARE),
            lite("a", DECK_A),
        ]
    };
    assert_eq!(
        current(DECK_A, full()).as_deref(),
        Some("a"),
        "文本相同的先认"
    );
    assert_eq!(
        current(DECK_A, vec![lite("b", DECK_B), lite("share", DECK_A_SHARE)]).as_deref(),
        Some("share"),
        "文本认不出：按牌表指纹认分享整段那一套"
    );
    assert_eq!(current(DECK_B, full()).as_deref(), Some("b"));
    assert_eq!(
        current(DECK_B, vec![lite("a", DECK_A)]),
        None,
        "库里没有同牌表的一套"
    );
    // 解不开的码：只有文本相同才认（文本相等判断先于牌表指纹）
    assert_eq!(
        current("not-a-deck", vec![lite("x", "not-a-deck")]).as_deref(),
        Some("x")
    );
    assert_eq!(current("not-a-deck", vec![lite("y", "also-bad")]), None);
    assert_eq!(current(DECK_A, Vec::new()), None, "空库");
}

/// 旧版本「同一次启动先构筑后战棋」时，把构筑卡组码写进了战棋记录（佣兵同理）。
/// `deck.record`（主窗「当前卡组」与悬浮层卡组面板共用这一个出口）读时排除这类记录；
/// 战棋名次换算的 WON / LOST 也不进重逢战绩。
#[test]
fn deck_record_and_opp_history_skip_deckless_game_types() {
    use crate::stores::MatchLite;
    let row = |gt: Option<&str>, deck: Option<&str>, opp: Option<&str>, result: &str| MatchLite {
        deck_fingerprint: hm_core::deckstring::deck_list_fingerprint(deck),
        deck_code: deck.map(str::to_owned),
        opp_name: opp.map(str::to_owned),
        opp_class: None,
        result: result.to_string(),
        game_type: gt.map(str::to_owned),
    };
    let lk = StoreLookups {
        matches: vec![
            row(Some("GT_RANKED"), Some(DECK_A), Some("Foo#1234"), "LOST"),
            row(Some("GT_ARENA"), Some(DECK_A), None, "WON"),
            // 旧数据：战棋前四 / Duo 前二记 WON、佣兵胜，都带着上一局构筑的卡组码
            row(
                Some("GT_BATTLEGROUNDS"),
                Some(DECK_A),
                Some("Foo#1234"),
                "WON",
            ),
            row(Some("GT_BATTLEGROUNDS_DUO"), Some(DECK_A), None, "WON"),
            row(Some("GT_MERCENARIES_PVP"), Some(DECK_A), None, "WON"),
        ]
        .into(),
        ..StoreLookups::default()
    };
    let mut snap = hm_contract::types::AppState {
        deck: Some(hm_contract::types::DeckVM {
            code: Some(DECK_A.to_string()),
            ..hm_contract::types::DeckVM::default()
        }),
        opp: hm_contract::types::OppVM {
            name: Some("Foo#1234".to_string()),
            ..hm_contract::types::OppVM::default()
        },
        ..hm_contract::types::AppState::default()
    };
    attach_store_lookups(&mut snap, &lk);
    let record = snap
        .deck
        .as_ref()
        .and_then(|d| d.record.clone())
        .expect("构筑 + 竞技场两局");
    assert_eq!(
        (record.w, record.l),
        (1, 1),
        "只数天梯负 + 竞技场胜（竞技场有自己的卡组，不误伤）；旧实现 4-1"
    );
    let h = snap.opp.history.clone().expect("天梯交手过一局");
    assert_eq!((h.wins, h.losses), (0, 1), "战棋那条同名记录不算重逢");
}

#[test]
fn opp_history_needs_an_exact_battle_tag_and_a_decided_game() {
    let mut snap = hm_contract::types::AppState {
        opp: hm_contract::types::OppVM {
            name: Some("Foo#1234".to_string()),
            ..hm_contract::types::OppVM::default()
        },
        ..hm_contract::types::AppState::default()
    };
    attach_store_lookups(&mut snap, &lookups());
    let h = snap.opp.history.clone().expect("交手过三局");
    assert_eq!((h.wins, h.losses), (2, 1));

    // 没交手过的对手不填这一段（不是填 0-0）
    let mut fresh = hm_contract::types::AppState {
        opp: hm_contract::types::OppVM {
            name: Some("Nobody#1".to_string()),
            ..hm_contract::types::OppVM::default()
        },
        ..hm_contract::types::AppState::default()
    };
    attach_store_lookups(&mut fresh, &lookups());
    assert!(fresh.opp.history.is_none());
}

#[test]
fn discover_wr_falls_back_to_the_normalized_card_id() {
    let mut lk = lookups();
    std::sync::Arc::make_mut(&mut lk.discover_wr)
        .insert("EX1_001".to_string(), (57.5, Some(1200.0)));
    let mut snap = hm_contract::types::AppState {
        discover: Some(hm_contract::types::DiscoverVM {
            cards: vec![
                hm_contract::types::DiscoverCardVM {
                    // CORE_ 前缀归一到本体后才查得到（`MetaStatsDb::get` 的同款回退）
                    card_id: "CORE_EX1_001".to_string(),
                    ..hm_contract::types::DiscoverCardVM::default()
                },
                hm_contract::types::DiscoverCardVM {
                    card_id: "NO_SUCH_CARD".to_string(),
                    ..hm_contract::types::DiscoverCardVM::default()
                },
            ],
            ..hm_contract::types::DiscoverVM::default()
        }),
        ..hm_contract::types::AppState::default()
    };
    attach_store_lookups(&mut snap, &lk);
    let cards = &snap.discover.as_ref().expect("有发现面板").cards;
    assert_eq!(cards[0].wr, Some(57.5));
    assert_eq!(cards[0].wr_n, Some(1200));
    assert!(cards[1].wr.is_none(), "查不到就不下伪分");
}

#[test]
fn arena_discover_uses_drawn_stats_for_the_match_mode_and_scope() {
    use hm_contract::types::{ArenaMode, DiscoverCardVM, DiscoverVM};
    use hm_data::cloud::parse::{parse_arena_card_stats, parse_arena_class_stats};
    use serde_json::json;
    use std::sync::Arc;

    let table = |id, drawn, wins| {
        Arc::new(parse_arena_card_stats(
            &json!({"stats": [{
                "cardId": id, "stats": {"drawn": drawn, "drawnThenWin": wins,
                    "inStartingDeck": 1000, "inStartingDeckThenWin": 900}
            }]}),
            None,
        ))
    };
    let baseline = |games, wins| {
        Arc::new(parse_arena_class_stats(&json!({"stats": [{
            "playerClass": "priest", "totalGames": games, "totalsWins": wins
        }]})))
    };
    let mut cloud = crate::stores::CloudState::default();
    cloud
        .arena_by_class_normal
        .insert("priest".into(), table("BE_151", 280, 140));
    cloud
        .arena_by_class_ug
        .insert("priest".into(), table("BE_151", 1822, 1000));
    cloud.arena_cards = Some(table("BE_183", 1612, 988));
    cloud.arena_class_normal = Some(baseline(8194, 4492));
    cloud.arena_class_ug = Some(baseline(78928, 43056));
    cloud.arena_class_time_slice = "last-patch".into();
    cloud.arena_class_normal_time = "last-patch".into();
    cloud.arena_class_ug_time = "last-patch".into();
    cloud.arena_patch_start_ms = Some(1_793_732_400_000); // 37.0.2

    let discover = DiscoverVM {
        cards: ["BE_151", "BE_183", "BE_151", "EX1_001"]
            .into_iter()
            .enumerate()
            .map(|(i, id)| DiscoverCardVM {
                entity_id: i as i64 + 10,
                card_id: id.into(),
                assemble_half: (i == 2).then_some(1),
                ..DiscoverCardVM::default()
            })
            .collect(),
        ..DiscoverVM::default()
    };
    let mut lk = lookups();
    Arc::make_mut(&mut lk.discover_wr).insert("EX1_001".into(), (99.0, Some(1000.0)));
    let lookups = Arc::new(lk);
    let dir = tempfile::tempdir().unwrap();
    let mut c = ctx(dir.path());
    for (mode, game_type, drawn, wins, games, class_wins) in [
        (ArenaMode::Normal, "GT_ARENA", 280, 140, 8194, 4492),
        (
            ArenaMode::Underground,
            "GT_UNDERGROUND_ARENA",
            1822,
            1000,
            78928,
            43056,
        ),
    ] {
        let mut engine = super::EngineFrameInput::default();
        engine.snapshot.game.game_type = Some(game_type.into());
        engine.snapshot.game.my_class = Some("PRIEST".into());
        engine.snapshot.game.match_started_at = cloud.arena_patch_start_ms;
        engine.snapshot.discover = Some(discover.clone());
        let input =
            super::frame::arena_match_meta(&engine.snapshot.game, &cloud, true, None).unwrap();
        let data = DataPlane {
            arena_discover: super::frame::arena_discover_stats(&cloud, &input, &discover),
            lookups: Arc::clone(&lookups),
            ..DataPlane::default()
        };
        let frame = build_frame_with(&mut c, engine.clone(), 1, &data).hot_map();
        let rows = frame["discover"]["cards"]
            .as_array()
            .expect("discover rows in overlay frame");
        let wr = 100.0 * f64::from(wins) / f64::from(drawn);
        let delta = wr - 100.0 * f64::from(class_wins) / f64::from(games);
        assert_eq!(rows[0]["wrN"], json!(drawn));
        assert!((rows[0]["wr"].as_f64().unwrap() - wr).abs() < 0.001);
        assert!((rows[0]["arenaDrawnDelta"].as_f64().unwrap() - delta).abs() < 0.001);
        if mode == ArenaMode::Normal {
            assert_eq!(rows[1]["wrN"], json!(1612));
            assert_eq!(rows[1]["arenaDrawnGlobal"], json!(true));
            assert!(rows[1]["arenaDrawnDelta"].is_null());
        } else {
            assert!(
                rows[1]["wr"].is_null(),
                "normal table leaked into Underground"
            );
        }
        assert!(
            rows[2]["wr"].is_null(),
            "graft received ordinary Discover stats"
        );
        assert!(
            rows[3]["wr"].is_null(),
            "Constructed table leaked into Arena"
        );

        let data = DataPlane {
            lookups: Arc::clone(&lookups),
            ..DataPlane::default()
        };
        let frame = build_frame_with(&mut c, engine, 2, &data).hot_map();
        assert!(frame["discover"]["cards"][3]["wr"].is_null());
    }

    // The historical Underground fixture actually offered these three options.
    cloud.arena_ug_cards = Some(table("TIME_054", 742, 363));
    let mut engine = super::EngineFrameInput::default();
    engine.snapshot.game.game_type = Some("GT_UNDERGROUND_ARENA".into());
    engine.snapshot.game.match_started_at = Some(1_789_047_451_000);
    let mut historical_offer = discover;
    historical_offer.cards.truncate(3);
    for (card, id) in historical_offer
        .cards
        .iter_mut()
        .zip(["CAP_104", "CAP_107", "TIME_054"])
    {
        card.card_id = id.into();
        card.assemble_half = None;
    }
    engine.snapshot.discover = Some(historical_offer.clone());
    let input = super::frame::arena_match_meta(&engine.snapshot.game, &cloud, true, None).unwrap();
    assert_eq!(input.mode, ArenaMode::Underground);
    let data = DataPlane {
        arena_discover: super::frame::arena_discover_stats(&cloud, &input, &historical_offer),
        lookups,
        ..DataPlane::default()
    };
    assert!(data.arena_discover.is_none());
    let frame = build_frame_with(&mut c, engine, 3, &data).hot_map();
    let rows = frame["discover"]["cards"]
        .as_array()
        .expect("historical Discover rows");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2]["cardId"], json!("TIME_054"));
    assert!(rows[2]["wr"].is_null());
}

fn bg_with_two_heroes() -> hm_contract::types::AppState {
    let hero = |card: &str, mine: bool, player: Option<&str>| hm_contract::bg::BgHeroVM {
        hero_card_id: card.to_string(),
        is_mine: mine.then_some(true),
        player_name: player.map(str::to_owned),
        ..hm_contract::bg::BgHeroVM::default()
    };
    hm_contract::types::AppState {
        bg: Some(hm_contract::types::BgVM {
            heroes: vec![
                hero("HERO_MINE", true, Some("Me#1")),
                hero("HERO_OPP", false, Some("Rival#7")),
            ],
            hero_picks: Some(vec![hm_contract::bg::BgHeroPickVM {
                hero_card_id: "HERO_OPP".to_string(),
                ..hm_contract::bg::BgHeroPickVM::default()
            }]),
            ..hm_contract::types::BgVM::default()
        }),
        ..hm_contract::types::AppState::default()
    }
}

#[test]
fn bg_cloud_stats_land_on_both_seated_heroes_and_pick_candidates() {
    let mut lk = lookups();
    std::sync::Arc::make_mut(&mut lk.bg_heroes).insert(
        "HERO_OPP".to_string(),
        hm_data::cloud::parse::BgHeroCloudStat {
            avg_place: 4.2,
            n: 1234.0,
            top4: Some(52.5),
            top1: None,
        },
    );
    let mut snap = bg_with_two_heroes();
    attach_store_lookups(&mut snap, &lk);
    let bg = snap.bg.as_ref().expect("战棋面板");
    assert_eq!(bg.heroes[1].avg_place, Some(4.2));
    assert_eq!(bg.heroes[1].cloud_n, Some(1234));
    assert_eq!(bg.heroes[1].top4_pct, Some(52.5));
    assert!(bg.heroes[1].top1_pct.is_none(), "缺分布时不透出 0");
    assert!(bg.heroes[0].avg_place.is_none(), "榜上没有的英雄不动");
    // 决策发生在选之前：候选也要带同一份场均
    let picks = bg.hero_picks.as_ref().expect("候选");
    assert_eq!(picks[0].avg_place, Some(4.2));
}

/// 用皮肤的英雄（真实日志的候选 `TB_BaconShop_HERO_49_SKIN_A`）去掉 `_SKIN_*` 查云端统计。
#[test]
fn bg_cloud_stats_match_skinned_heroes_by_base_id() {
    let mut lk = lookups();
    std::sync::Arc::make_mut(&mut lk.bg_heroes).insert(
        "HERO_OPP".to_string(),
        hm_data::cloud::parse::BgHeroCloudStat {
            avg_place: 3.9,
            n: 10.0,
            top4: None,
            top1: None,
        },
    );
    let mut snap = bg_with_two_heroes();
    if let Some(bg) = snap.bg.as_mut() {
        bg.heroes[1].hero_card_id = "HERO_OPP_SKIN_A".to_string();
        if let Some(picks) = bg.hero_picks.as_mut() {
            picks[0].hero_card_id = "HERO_OPP_SKIN_B2".to_string();
        }
    }
    attach_store_lookups(&mut snap, &lk);
    let bg = snap.bg.as_ref().expect("战棋面板");
    assert_eq!(bg.heroes[1].avg_place, Some(3.9));
    assert_eq!(
        bg.hero_picks.as_ref().expect("候选")[0].avg_place,
        Some(3.9)
    );
}

/// 饰品候选叠 Firestone 统计（选取率换成百分比）与本机统计（按模式分桶）；
/// 云端没有的只叠本机，本机没出现过的不写；黑暗赠礼不查云端（没有公开统计）。
#[test]
fn bg_offer_candidates_get_cloud_and_personal_stats() {
    use hm_contract::bg::{BgOfferCandidateVM, BgOfferKind, BgOfferVM};
    let cand = |id: &str| BgOfferCandidateVM {
        card_id: id.to_string(),
        stat_id: Some(id.to_string()),
        ..BgOfferCandidateVM::default()
    };
    let mut lk = lookups();
    std::sync::Arc::make_mut(&mut lk.bg_trinkets).insert(
        "T_A".to_string(),
        hm_data::cloud::bg_trinkets::BgTrinketCloudStat {
            avg_place: 3.77,
            pick_rate: Some(0.336),
            n: 37860.0,
        },
    );
    std::sync::Arc::make_mut(&mut lk.bg_offer_mine).solo.insert(
        "T_B".to_string(),
        hm_core::bg::offers::BgOfferPersonalStat {
            offered: 4,
            picked: 2,
            placed: 2,
            place_sum: 7,
        },
    );
    std::sync::Arc::make_mut(&mut lk.bg_offer_mine).duo.insert(
        "T_A".to_string(),
        hm_core::bg::offers::BgOfferPersonalStat {
            offered: 1,
            picked: 1,
            placed: 1,
            place_sum: 1,
        },
    );
    let mut snap = hm_contract::types::AppState {
        game: hm_contract::types::GameVM {
            game_type: Some("GT_BATTLEGROUNDS".to_string()),
            ..hm_contract::types::GameVM::default()
        },
        bg: Some(hm_contract::types::BgVM {
            offer: Some(BgOfferVM {
                kind: BgOfferKind::Trinket,
                candidates: vec![cand("T_A"), cand("T_B"), cand("T_C")],
            }),
            ..hm_contract::types::BgVM::default()
        }),
        ..hm_contract::types::AppState::default()
    };
    attach_store_lookups(&mut snap, &lk);
    let offer = snap
        .bg
        .as_ref()
        .and_then(|b| b.offer.clone())
        .expect("候选表");
    let a = &offer.candidates[0];
    assert_eq!(a.cloud_avg_place, Some(3.77));
    assert!((a.cloud_pick_pct.expect("选取率") - 33.6).abs() < 1e-9);
    assert_eq!(a.cloud_n, Some(37860));
    assert!(a.my_offered.is_none(), "单人局不吃 Duo 那一桶");
    let b = &offer.candidates[1];
    assert!(b.cloud_avg_place.is_none(), "云端没有的不下伪分");
    assert_eq!((b.my_offered, b.my_picked), (Some(4), Some(2)));
    assert_eq!(b.my_avg_place, Some(3.5));
    let c = &offer.candidates[2];
    assert!(c.cloud_avg_place.is_none() && c.my_offered.is_none());

    // Duo 局换桶；黑暗赠礼不查云端
    snap.game.game_type = Some("GT_BATTLEGROUNDS_DUO".to_string());
    if let Some(o) = snap.bg.as_mut().and_then(|b| b.offer.as_mut()) {
        o.kind = BgOfferKind::DarkGift;
        o.candidates = vec![cand("T_A")];
    }
    attach_store_lookups(&mut snap, &lk);
    let a = snap
        .bg
        .as_ref()
        .and_then(|b| b.offer.clone())
        .expect("候选表")
        .candidates[0]
        .clone();
    assert!(a.cloud_avg_place.is_none(), "黑暗赠礼没有云端统计");
    assert_eq!((a.my_offered, a.my_picked), (Some(1), Some(1)));
}

#[test]
fn bg_opp_mmr_matches_opponent_names_only() {
    let mut lk = lookups();
    lk.leaderboard = vec![
        hm_core::bg::leaderboard::BgLeaderboardRow {
            name: "Rival".to_string(),
            rating: 12_345,
            rank: Some(3),
        },
        hm_core::bg::leaderboard::BgLeaderboardRow {
            name: "Me".to_string(),
            rating: 1,
            rank: Some(9),
        },
    ]
    .into();
    let mut snap = bg_with_two_heroes();
    attach_store_lookups(&mut snap, &lk);
    let mmr = snap
        .bg
        .as_ref()
        .and_then(|b| b.opp_mmr.clone())
        .expect("应查到对手 MMR");
    assert_eq!(mmr.len(), 1, "我自己那一格不查榜");
    assert_eq!(mmr[0].rating, 12_345);
    snap.game.game_type = Some("GT_BATTLEGROUNDS_DUO".into());
    attach_store_lookups(&mut snap, &lk);
    assert!(
        snap.bg.as_ref().expect("战棋").opp_mmr.is_none(),
        "Duo 帧不能沿用单人榜"
    );
    lk.leaderboard_duo = true;
    attach_store_lookups(&mut snap, &lk);
    assert_eq!(
        snap.bg
            .as_ref()
            .and_then(|b| b.opp_mmr.as_ref())
            .expect("Duo 榜")[0]
            .rating,
        12_345
    );
    snap.game.game_type = Some("GT_BATTLEGROUNDS".into());
    attach_store_lookups(&mut snap, &lk);
    assert!(
        snap.bg.as_ref().expect("战棋").opp_mmr.is_none(),
        "切回单人也不能沿用 Duo 榜"
    );
    lk.leaderboard_duo = false;
    attach_store_lookups(&mut snap, &lk);
    assert!(snap.bg.as_ref().expect("战棋").opp_mmr.is_some());
    lk.leaderboard = std::sync::Arc::default();
    attach_store_lookups(&mut snap, &lk);
    assert!(
        snap.bg.as_ref().expect("战棋").opp_mmr.is_none(),
        "空榜清掉旧评分"
    );
}

/// 诊断快照走真 `build_hs_vm`——引擎里的 memReader（`hoverCardId`、
/// `arenaDeckFrameStats`）进 `state.redacted.json`，路径里的主目录换成 `<HOME>`。
#[test]
fn diagnostics_state_carries_mem_reader_from_engine() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    c.hs_install_dir = r"C:\Users\alice\Games\Hearthstone".to_string();
    let db = hm_data::cards::CardsDb::new(
        dir.path().join("cards"),
        hm_data::cards::db::CardsDbOptions::default(),
    );
    let rules = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
    let mut engine = crate::engine::Engine::new(std::sync::Arc::new(db), "zhCN", &rules);
    let mut stats = indexmap::IndexMap::new();
    stats.insert(
        "run:nonEmpty:DRAFT".to_string(),
        hm_contract::types::ArenaDeckFrameStat {
            frames: 7,
            first_ts: 1,
            last_ts: 2,
        },
    );
    engine.set_mem_reader(
        Some(hm_contract::types::MemReaderVM {
            attached: true,
            hover_card_id: Some("CORE_CS2_029".to_string()),
            arena_deck_frame_stats: Some(stats),
            ..Default::default()
        }),
        None,
    );
    c.tracker.install(engine);
    let hs = hs_json(&c, &DataPlane::default());
    let state = crate::diagnostics::diagnostics_state_json(&crate::diagnostics::DiagnosticsState {
        hs,
        ..Default::default()
    });
    let mem = &state["hs"]["memReader"];
    assert_eq!(mem["attached"], true);
    assert_eq!(mem["hoverCardId"], "CORE_CS2_029");
    // 数据面没有计数时原样用引擎里的那份（计数不再是进程级 static，别的用例串不进来）
    assert_eq!(
        mem["arenaDeckFrameStats"]["run:nonEmpty:DRAFT"]["frames"], 7,
        "{mem}"
    );
    assert_eq!(state["hs"]["hsPath"], r"<HOME>\Games\Hearthstone");
}

/// 出口脱敏此前定义了但没接线：主播模式下对手名 / 战网名 / MMR 照样进广播帧。
#[test]
fn streamer_mode_masks_the_broadcast_frame() {
    // 直接构造引擎侧输入。
    let seated = || super::EngineFrameInput {
        snapshot: {
            let base = bg_with_two_heroes();
            hm_contract::types::AppState {
                opp: hm_contract::types::OppVM {
                    name: Some("Rival#7".to_string()),
                    ..base.opp
                },
                ..base
            }
        },
        local_player_name: Some("Me#1".to_string()),
        ..super::EngineFrameInput::default()
    };

    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let mut lk = lookups();
    lk.leaderboard = vec![hm_core::bg::leaderboard::BgLeaderboardRow {
        name: "Rival".to_string(),
        rating: 12_345,
        rank: Some(3),
    }]
    .into();
    let data = DataPlane {
        lookups: std::sync::Arc::new(lk),
        ..DataPlane::default()
    };

    // 关闭时原样下发
    let plain = build_frame_with(&mut c, seated(), 1, &data).to_state_map();
    assert_eq!(plain["opp"]["name"], serde_json::json!("Rival#7"));
    assert!(plain["bg"]["oppMmr"].is_array());

    let mut patch = serde_json::Map::new();
    patch.insert("streamerMode".to_string(), serde_json::json!(true));
    c.settings.set(&patch).expect("写盘");
    let masked = build_frame_with(&mut c, seated(), 2, &data).to_state_map();
    assert_eq!(masked["opp"]["name"], serde_json::json!("对手"));
    assert!(masked["bg"]["oppMmr"].is_null(), "官方榜 MMR 整体剥掉");
    let heroes = masked["bg"]["heroes"].as_array().expect("英雄");
    assert!(
        heroes.iter().all(|h| h.get("playerName").is_none()),
        "战网名剥掉"
    );
}

/// 对手手牌标记层：主播模式把对手手牌标记层换成收起态（3 张也收）；对手面板的手牌行与压缩行（`opp.hand`）和
/// 分区计数 / 调度 / 显隐（`oppPanel`）照旧。
#[test]
fn streamer_mode_collapses_hand_markers_but_not_the_opp_panel() {
    use serde_json::json;
    let hand_card = |turn: i64| hm_contract::types::OppHandCardVM {
        turn,
        origin: hm_contract::types::OppHandOrigin::Drawn,
        ..hm_contract::types::OppHandCardVM::default()
    };
    let engine = || super::EngineFrameInput {
        snapshot: hm_contract::types::AppState {
            game: hm_contract::types::GameVM {
                in_game: true,
                turn: 6,
                game_type: Some("GT_RANKED".to_string()),
                ..hm_contract::types::GameVM::default()
            },
            opp: hm_contract::types::OppVM {
                hand: vec![
                    // 身份已知由 tracker 组装手牌时标好（`game_view::decorate_opp_hand`），标记层只读它
                    hm_contract::types::OppHandCardVM {
                        card_id: Some("CS2_029".to_string()),
                        name: Some("火球术".to_string()),
                        cost: Some(4),
                        known: Some(true),
                        ..hand_card(5)
                    },
                    hand_card(3),
                    hand_card(1),
                ],
                deck_count: 20,
                ..hm_contract::types::OppVM::default()
            },
            ..hm_contract::types::AppState::default()
        },
        ..super::EngineFrameInput::default()
    };
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let data = DataPlane::default();
    let mut patch = serde_json::Map::new();
    patch.insert("overlayEnabled".to_string(), json!(true));
    patch.insert("showOppHandMarkers".to_string(), json!(true));
    c.settings.set(&patch).expect("写盘");
    let plain = build_frame_with(&mut c, engine(), 1, &data).hot_map();
    let markers = &plain["overlay"]["handMarkers"];
    assert_eq!(markers["compact"], json!(false), "{markers}");
    assert_eq!(markers["chips"][0]["name"], json!("火球术"), "{markers}");

    let mut patch = serde_json::Map::new();
    patch.insert("streamerMode".to_string(), json!(true));
    c.settings.set(&patch).expect("写盘");
    let streamer = build_frame_with(&mut c, engine(), 2, &data).hot_map();
    let markers = &streamer["overlay"]["handMarkers"];
    assert_eq!(markers["compact"], json!(true), "3 张也收起：{markers}");
    assert_eq!(
        markers["chips"].as_array().map(Vec::len),
        Some(3),
        "{markers}"
    );
    assert!(
        markers["chips"][0]["name"].is_null(),
        "收起态不出卡名：{markers}"
    );
    assert_eq!(
        streamer["opp"]["hand"], plain["opp"]["hand"],
        "对手面板的手牌行与压缩行"
    );
    for key in ["handCount", "mulligan", "sections"] {
        assert_eq!(
            streamer["oppPanel"][key], plain["oppPanel"][key],
            "oppPanel.{key}"
        );
    }
}

#[test]
fn state_carries_seq_lang_settings_and_hs() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let s = build_state_map(&mut c, 7, &DataPlane::default());
    assert_eq!(s["seq"], serde_json::json!(7));
    assert_eq!(s["lang"], serde_json::json!(""));
    assert!(s.contains_key("settings"));
    assert!(s.contains_key("hs"));
    assert!(!s.contains_key("i18n"), "字典另走 i18n 事件（M-04）");
}

/// 下发的设置必须是脱敏副本：密钥绝不能进 `state`（主播模式会把它照到直播画面上）。
#[test]
fn broadcast_settings_are_redacted() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let mut patch = serde_json::Map::new();
    patch.insert("twitchOauth".to_string(), serde_json::json!("oauth:secret"));
    c.settings.set(&patch).expect("写盘");
    let s = build_state_map(&mut c, 1, &DataPlane::default());
    let text = serde_json::to_string(&s["settings"]).expect("序列化");
    assert!(!text.contains("oauth:secret"));
    assert!(text.contains(hm_domain::settings_rules::SECRET_PLACEHOLDER));
}

#[test]
fn hs_vm_omits_absent_fields() {
    let dir = tempfile::tempdir().expect("临时目录");
    let c = ctx(dir.path());
    let hs = hs_json(&c, &DataPlane::default());
    assert_eq!(hs["processRunning"], serde_json::json!(false));
    assert!(hs.get("hsPath").is_none(), "没探测到就不下发这个键");
    assert!(hs.get("logConfigError").is_none());
    assert!(hs.get("updateAvailable").is_none());
}

#[test]
fn hs_vm_surfaces_errors_when_present() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    c.hs_install_dir = r"C:\HS".to_string();
    c.log_config_error = Some(hm_contract::types::HostErrorVM {
        kind: hm_contract::types::ErrKind::Perm,
        detail: "denied".to_string(),
    });
    c.hotkey_register_failures = vec![hm_contract::types::HotkeyRegisterFailure {
        key: "hotkeyToggleOverlay".to_string(),
        accel: "Alt+H".to_string(),
        ..Default::default()
    }];
    c.update_available = Some("v1.0.0".to_string());
    let hs = hs_json(&c, &DataPlane::default());
    assert_eq!(hs["hsPath"], serde_json::json!(r"C:\HS"));
    assert_eq!(
        hs["logConfigError"],
        serde_json::json!({ "kind": "perm", "detail": "denied" })
    );
    assert_eq!(
        hs["hotkeyRegisterFailures"][0]["accel"],
        serde_json::json!("Alt+H")
    );
    assert_eq!(hs["updateAvailable"], serde_json::json!("v1.0.0"));
}

#[test]
fn corrupt_settings_surface_as_store_issue() {
    let dir = tempfile::tempdir().expect("临时目录");
    std::fs::write(dir.path().join("settings.json"), "{ broken").expect("写夹具");
    let c = ctx(dir.path());
    let hs = hs_json(&c, &DataPlane::default());
    let issues = hs["storeIssues"].as_array().expect("有存档问题");
    assert_eq!(issues[0]["store"], serde_json::json!("settings"));
    assert_eq!(issues[0]["kind"], serde_json::json!("corrupt"));
}

/// 数据面字段与 `AppState` 契约的顶层形状对照。
///
/// 判据是「键集合等于 `AppState` 契约」——`hm_contract::types::AppState` 是契约单源，渲染层按同一份类型解码，
/// 所以这条断言等价于「build_state_map 不多不少地填满 `AppState`」。
#[test]
fn state_map_keys_match_the_app_state_contract() {
    use std::collections::BTreeSet;
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let data = DataPlane {
        cards_db: hm_contract::types::CardsDbVM {
            locale: "zhCN".to_string(),
            ..Default::default()
        },
        cloud: crate::state::ShardValue::by_content(serde_json::json!({ "degraded": true })),
        meta: crate::state::ShardValue::by_content(
            serde_json::json!({ "CS2_029": { "wr": 55.0 } }),
        ),
        meta_sources: crate::state::ShardValue::by_content(serde_json::Value::Null),
        meta_sample: true,
        matches_revision: 7,
        arena_revision: 9,
        ..DataPlane::default()
    };
    let s = build_state_map(&mut c, 3, &data);

    let contract = serde_json::to_value(hm_contract::types::AppState::default()).expect("契约");
    let mut want: BTreeSet<String> = contract
        .as_object()
        .expect("对象")
        .keys()
        .cloned()
        .collect();
    // 字典另走 `i18n` 事件，热帧里刻意不带
    want.remove("i18n");
    // `status` 在契约里是可选字段，缺省值不写出；
    // 生产装配每帧恒给
    want.insert("status".to_string());
    // `overlay` 同为可选字段、生产装配每帧恒给
    want.insert("overlay".to_string());
    // `counterBadges` 同样是可选字段、生产装配每帧恒给（无徽章时为空表）
    want.insert("counterBadges".to_string());
    // `skin` 是低频分片（`STATE_SHARD_KEYS`），整图里恒有
    want.insert("skin".to_string());
    // `oppPanel` 同样是可选字段、生产装配每帧恒给
    want.insert("oppPanel".to_string());
    // `deckPanel` 同样是可选字段、生产装配每帧恒给（告警为空表时也在）
    want.insert("deckPanel".to_string());
    let got: BTreeSet<String> = s.keys().cloned().collect();
    assert_eq!(got, want, "顶层键集合必须与 AppState 契约一致");
    let health = &s["status"]["health"];
    assert_eq!(
        health["groups"].as_array().map(Vec::len),
        Some(4),
        "健康汇总四组恒在：{health}"
    );
    assert!(health["pill"]["key"].is_string(), "{health}");

    // 数据面逐字段落位
    assert_eq!(s["cardsDb"]["count"], serde_json::json!(0));
    assert_eq!(s["cloud"]["degraded"], serde_json::json!(true));
    assert_eq!(s["metaStats"]["CS2_029"]["wr"], serde_json::json!(55.0));
    assert_eq!(s["metaStatsSources"], serde_json::Value::Null);
    assert_eq!(s["metaStatsSample"], serde_json::json!(true));
    assert_eq!(s["matchesRevision"], serde_json::json!(7));
    assert_eq!(s["arenaRevision"], serde_json::json!(9));
}

/// `status` 与 `game.isArena` 由帧装配叠上、进热帧——健康汇总读本帧的 `hs`（测试上下文
/// 没有安装目录 → 安装目录 err，胶囊说「未找到炉石」），竞技场上下文与 `isArena` 读本帧对局类型；
/// 非竞技场局 `isArena` 缺省（只写 `Some(true)`）。
#[test]
fn frame_carries_status_vm_and_is_arena() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let data = DataPlane::default();
    let engine = |game_type: &str| super::EngineFrameInput {
        snapshot: hm_contract::types::AppState {
            game: hm_contract::types::GameVM {
                game_type: Some(game_type.to_string()),
                ..hm_contract::types::GameVM::default()
            },
            ..hm_contract::types::AppState::default()
        },
        ..super::EngineFrameInput::default()
    };
    let hot = build_frame_with(&mut c, engine("GT_ARENA"), 1, &data).hot_map();
    assert_eq!(hot["game"]["isArena"], serde_json::json!(true));
    assert_eq!(hot["status"]["arenaContext"], serde_json::json!(true));
    let health = &hot["status"]["health"];
    assert_eq!(health["kind"], serde_json::json!("err"), "{health}");
    assert_eq!(
        health["firstErr"],
        serde_json::json!("st-hspath"),
        "{health}"
    );
    assert_eq!(
        health["pill"]["key"],
        serde_json::json!("status.health.err"),
        "{health}"
    );
    let ranked = build_frame_with(&mut c, engine("GT_RANKED"), 2, &data).hot_map();
    assert!(
        ranked["game"].get("isArena").is_none(),
        "{}",
        ranked["game"]
    );
    assert_eq!(ranked["status"]["arenaContext"], serde_json::json!(false));
}

/// 按窗口裁剪的两类对称——状态页整页 / 首启引导只给主窗（悬浮层 / 面板的 `status` 只留 `health` /
/// `arenaContext`），`overlay` 只给悬浮层类（主窗整键不带）；全量热帧（`get-state` / 事件回落）两样都带，
/// 其余字段三份相同（`scoped_fields` 的键名与契约 serde 名一致）。
#[test]
fn frame_scoped_fields_split_status_page_and_overlay() {
    type Obj = serde_json::Map<String, serde_json::Value>;
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let frame = build_frame(&mut c, 1, &DataPlane::default());
    let full = frame.hot_map();
    assert!(full["status"].get("page").is_some(), "全量带状态页整页");
    assert!(full["status"].get("onboarding").is_some(), "全量带首启引导");
    assert!(full.get("overlay").is_some(), "全量带悬浮层阶段机");
    let view = |audience: crate::state::FrameAudience| -> Obj {
        let json = frame
            .views()
            .iter()
            .find(|(a, _)| *a == audience)
            .map(|(_, json)| json.to_string())
            .expect("该受众有裁剪版");
        assert!(json.len() < frame.hot_json().len(), "{audience:?} 比全量小");
        serde_json::from_str(&json).expect("合法 JSON")
    };
    assert_eq!(
        frame.views().len(),
        3,
        "三个受众各一份裁剪版（含声明了主窗投影的 hm-ui 主窗）"
    );
    let mut main = view(crate::state::FrameAudience::Main);
    let mut lite = view(crate::state::FrameAudience::Overlay);
    assert!(main.get("overlay").is_none(), "主窗帧无 overlay");
    assert_eq!(main["status"], full["status"], "主窗收整份 status");
    assert!(
        lite["status"].get("page").is_none(),
        "悬浮层帧无 status.page"
    );
    assert!(
        lite["status"].get("onboarding").is_none(),
        "悬浮层帧无 status.onboarding"
    );
    assert_eq!(lite["status"]["health"], full["status"]["health"]);
    assert_eq!(
        lite["status"]["arenaContext"],
        full["status"]["arenaContext"]
    );
    assert_eq!(lite["overlay"], full["overlay"], "悬浮层收整份 overlay");
    // 计数徽章、对手面板与卡组面板同属悬浮层类：主窗帧整键不带，悬浮层收整份
    for key in ["counterBadges", "oppPanel", "deckPanel"] {
        assert!(full.get(key).is_some(), "全量带 {key}");
        assert!(main.get(key).is_none(), "主窗帧无 {key}");
        assert_eq!(lite[key], full[key], "悬浮层收整份 {key}");
    }
    let mut rest = full.clone();
    for obj in [&mut rest, &mut main, &mut lite] {
        obj.remove("status");
        obj.remove("overlay");
        obj.remove("counterBadges");
        obj.remove("oppPanel");
        obj.remove("deckPanel");
    }
    assert_eq!(main, rest, "其余字段与全量相同（主窗）");
    assert_eq!(lite, rest, "其余字段与全量相同（悬浮层）");
    // 契约字段名对拍：摘下再拼回的键就是 `AppState.status` / `.overlay`、`StatusVM.page` / `.onboarding` 的线上名
    let contract = serde_json::to_value(hm_contract::types::AppState {
        status: Some(hm_contract::types::StatusVM::default()),
        overlay: Some(hm_core::overlay_vm::OverlayVM::default()),
        deck_panel: Some(hm_core::deck_panel::DeckPanelVM::default()),
        ..hm_contract::types::AppState::default()
    })
    .expect("契约");
    assert!(contract["status"].get("page").is_some());
    assert!(contract["status"].get("onboarding").is_some());
    assert!(contract.get("overlay").is_some());
    assert!(contract.get("deckPanel").is_some());
}

/// 悬浮层 / 独立面板那份 `status` 只有 `health`、`arenaContext` 两键（次序同契约），全量那份照契约整份序列化。
#[test]
fn overlay_status_view_is_health_and_arena_context_only() {
    let status = hm_contract::types::StatusVM {
        arena_context: true,
        ..hm_contract::types::StatusVM::default()
    };
    let health = serde_json::to_string(&status.health).expect("health");
    let full = serde_json::to_string(&status).expect("status");
    let mut snapshot = hm_contract::types::AppState {
        status: Some(status),
        ..hm_contract::types::AppState::default()
    };
    let fields = super::scoped_fields(&mut snapshot);
    let status = fields
        .iter()
        .find(|f| f.key == "status")
        .expect("status 字段");
    assert_eq!(status.full.as_deref(), Some(full.as_str()));
    assert_eq!(
        status.views,
        vec![(
            crate::state::FrameAudience::Overlay,
            Some(format!(r#"{{"health":{health},"arenaContext":true}}"#))
        )]
    );
}

/// 生产装配的一帧里，声明了主窗投影的 hm-ui 主窗只收 `MAIN_PROJECTION_KEYS`——热帧恰好少对局态 7 键
/// （`secrets` / `grave` / `board` / `counters` / `effects` / `discover` / `bg`）与本帧在场的悬浮层类字段，`status` 收整份；
/// 分片恰好少 `metaStats` / `metaStatsSources` / `metaStatsSample` / `bgPool`。没声明受众的主窗那份照旧带对局态 7 键。
#[test]
fn frame_main_projection_view_keeps_only_main_projection_keys() {
    use crate::state::FrameAudience;
    use serde_json::json;
    type Obj = serde_json::Map<String, serde_json::Value>;
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let data = DataPlane {
        meta: crate::state::ShardValue::by_content(json!({ "CS2_029": { "wr": 55.0 } })),
        meta_sample: true,
        lookups: std::sync::Arc::new(StoreLookups {
            deck_lib_revision: 2,
            ..StoreLookups::default()
        }),
        ..DataPlane::default()
    };
    let engine = super::EngineFrameInput {
        snapshot: hm_contract::types::AppState {
            game: hm_contract::types::GameVM {
                in_game: true,
                turn: 3,
                game_type: Some("GT_RANKED".to_string()),
                ..hm_contract::types::GameVM::default()
            },
            secrets: Some(hm_contract::types::SecretVM::default()),
            grave: Some(hm_contract::types::GraveVM::default()),
            board: Some(hm_contract::types::BoardVM::default()),
            counters: Some(hm_contract::types::CountersVM {
                my_max_resources: 7,
                opp_max_resources: 8,
                my_deathrattle_summons: Some(3),
                ..hm_contract::types::CountersVM::default()
            }),
            effects: Some(hm_contract::types::EffectsVM::default()),
            discover: Some(hm_contract::types::DiscoverVM::default()),
            ..hm_contract::types::AppState::default()
        },
        ..super::EngineFrameInput::default()
    };
    let frame = build_frame_with(&mut c, engine, 1, &data);
    let full = frame.hot_map();
    let view = |audience: FrameAudience| -> Obj {
        let json = frame
            .views()
            .iter()
            .find(|(a, _)| *a == audience)
            .map(|(_, json)| json.to_string())
            .expect("该受众有裁剪版");
        serde_json::from_str(&json).expect("合法 JSON")
    };
    let lean = view(FrameAudience::MainProjection);
    let main = view(FrameAudience::Main);
    let overlay = view(FrameAudience::Overlay);
    assert_eq!(lean["deckLibRevision"], 2);
    assert_eq!(
        overlay["counters"],
        json!({"myMaxResources": 7, "oppMaxResources": 8})
    );
    assert_eq!(full["counters"]["myDeathrattleSummons"], 3);
    const HOT_7: [&str; 7] = [
        "secrets", "grave", "board", "counters", "effects", "discover", "bg",
    ];
    const OVERLAY_CLASS: [&str; 6] = [
        "overlay",
        "counterBadges",
        "arenaDraft",
        "oppPanel",
        "deckPanel",
        "bgPanel",
    ];
    for key in HOT_7 {
        assert!(full.contains_key(key), "全量带 {key}");
        assert_eq!(main.get(key), full.get(key), "没声明的主窗照收 {key}");
        assert!(lean.get(key).is_none(), "主窗投影不收 {key}");
    }
    let dropped: Vec<&str> = full
        .keys()
        .map(String::as_str)
        .filter(|k| !lean.contains_key(*k))
        .collect();
    assert!(
        dropped
            .iter()
            .all(|k| HOT_7.contains(k) || OVERLAY_CLASS.contains(k)),
        "只少对局态 7 键与悬浮层类字段：{dropped:?}"
    );
    for (key, value) in &lean {
        assert!(
            hm_contract::ipc::MAIN_PROJECTION_KEYS.contains(&key.as_str()),
            "{key} 不在主窗投影键表里"
        );
        if key != "seq" {
            assert_eq!(Some(value), full.get(key), "{key} 与全量同值");
        }
    }
    assert!(lean["status"].get("page").is_some(), "status 收整份");
    // 投影里的热帧键（分片键与 seq 之外）本帧全都在
    for key in hm_contract::ipc::MAIN_PROJECTION_KEYS {
        if key != "seq" && !crate::state::STATE_SHARD_KEYS.contains(&key) {
            assert!(lean.contains_key(key), "主窗投影缺 {key}");
        }
    }

    // 分片：整份补发里主窗投影那份恰好是 settings / cloud / skin
    let mut b = crate::state::Broadcaster::new();
    let replay = b.on_renderer_ready("main", &frame, &std::sync::Arc::from("{}"));
    let shard = replay
        .iter()
        .find(|e| e.channel == crate::state::STATE_SHARD_CHANNEL)
        .expect("分片");
    let full_shards: Vec<String> = shard
        .payload_value()
        .as_object()
        .expect("对象")
        .keys()
        .cloned()
        .collect();
    assert_eq!(full_shards, crate::state::STATE_SHARD_KEYS, "全量七片照旧");
    let lean_shards: serde_json::Value = shard
        .views
        .iter()
        .find(|(a, _)| *a == FrameAudience::MainProjection)
        .map(|(_, json)| serde_json::from_str(json).expect("合法 JSON"))
        .expect("主窗投影有裁剪版");
    let lean_keys: Vec<&str> = lean_shards
        .as_object()
        .expect("对象")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(lean_keys, ["settings", "cloud", "skin"]);
    assert_eq!(
        shard.views.len(),
        1,
        "只有主窗投影一份裁剪版：悬浮层与没声明的主窗收全量"
    );
}

/// `overlay` 由帧装配叠上、进热帧——场景 / 本局标识读本帧对局态，阶段标记读设置里的
/// 预览开关与本帧卡组，自动展开读普通模式的开关，`extraWindows` 开着时全屏层收起列表面板。
#[test]
fn frame_carries_overlay_vm() {
    use serde_json::json;
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let mut patch = serde_json::Map::new();
    for (key, value) in [
        ("overlayPreview", json!(true)),
        ("clickThroughLocked", json!(false)),
        ("uiMode", json!("normal")),
        ("showEffects", json!(true)),
        ("showPlayOrder", json!(false)),
        ("extraWindows", json!(false)),
    ] {
        patch.insert(key.to_string(), value);
    }
    c.settings.set(&patch).expect("写盘");
    let data = DataPlane::default();
    let engine = |in_game: bool, turn: i64, with_deck: bool| super::EngineFrameInput {
        snapshot: hm_contract::types::AppState {
            game: hm_contract::types::GameVM {
                in_game,
                turn,
                match_started_at: Some(1_700_000_000_000),
                game_type: Some("GT_RANKED".to_string()),
                ..hm_contract::types::GameVM::default()
            },
            deck: with_deck.then(|| hm_contract::types::DeckVM {
                cards: vec![hm_contract::types::CardVM {
                    card_id: "CS2_029".to_string(),
                    initial: 2,
                    remaining: 2,
                    ..hm_contract::types::CardVM::default()
                }],
                ..hm_contract::types::DeckVM::default()
            }),
            ..hm_contract::types::AppState::default()
        },
        ..super::EngineFrameInput::default()
    };

    // 局外、预览开着：全屏层与独立卡组窗都进等待态，普通模式等待场景不自动展开
    let hot = build_frame_with(&mut c, engine(false, 0, true), 1, &data).hot_map();
    let ov = &hot["overlay"];
    assert_eq!(ov["scene"], json!("wait"), "{ov}");
    assert_eq!(ov["matchKey"], json!("1700000000000|0"), "{ov}");
    assert_eq!(ov["phase"], json!("waiting"), "{ov}");
    assert_eq!(ov["solo"]["deckPhase"], json!("waiting"), "{ov}");
    assert_eq!(ov["panels"]["deck"], json!(true), "{ov}");
    assert_eq!(ov["autoExpand"], json!([]), "{ov}");

    // 局内对方回合、没认出卡组：nodeck；持续物开着 → 我方 / 对方持续物 + 对方回合的奥秘助手
    let hot = build_frame_with(&mut c, engine(true, 4, false), 2, &data).hot_map();
    let ov = &hot["overlay"];
    assert_eq!(ov["scene"], json!("opp"), "{ov}");
    assert_eq!(ov["phase"], json!("nodeck"), "{ov}");
    assert_eq!(
        ov["autoExpand"],
        json!([
            "fxMine",
            "fxOpp",
            "voidMine",
            "voidOpp",
            "godfreyMine",
            "godfreyOpp",
            "secrets"
        ]),
        "{ov}"
    );

    // 炉石切到后台时：预览模式开着仍保持可见；关掉预览且失焦隐藏开启时隐藏，回到前台或关失焦隐藏后恢复。
    c.hs_window_vm = Some(hm_contract::types::HsWindowVM {
        foreground: Some(false),
        ..Default::default()
    });
    let hot = build_frame_with(&mut c, engine(true, 4, true), 3, &data).hot_map();
    assert_eq!(hot["overlay"]["panels"]["deck"], json!(true));
    assert_eq!(hot["overlay"]["panels"]["opp"], json!(true));
    let mut no_preview = serde_json::Map::new();
    no_preview.insert("overlayPreview".to_string(), json!(false));
    c.settings.set(&no_preview).expect("写盘");
    let hot = build_frame_with(&mut c, engine(true, 4, true), 4, &data).hot_map();
    assert_eq!(hot["overlay"]["panels"]["deck"], json!(false));
    assert_eq!(hot["overlay"]["panels"]["opp"], json!(false));
    let mut keep_unfocused = serde_json::Map::new();
    keep_unfocused.insert("overlayHideWhenUnfocused".to_string(), json!(false));
    c.settings.set(&keep_unfocused).expect("写盘");
    let hot = build_frame_with(&mut c, engine(true, 4, true), 5, &data).hot_map();
    assert_eq!(hot["overlay"]["panels"]["deck"], json!(true));
    assert_eq!(hot["overlay"]["panels"]["opp"], json!(true));
    let mut restore_hide = serde_json::Map::new();
    restore_hide.insert("overlayHideWhenUnfocused".to_string(), json!(true));
    c.settings.set(&restore_hide).expect("写盘");
    c.hs_window_vm.as_mut().unwrap().foreground = Some(true);
    let hot = build_frame_with(&mut c, engine(true, 4, true), 6, &data).hot_map();
    assert_eq!(hot["overlay"]["panels"]["deck"], json!(true));
    assert_eq!(hot["overlay"]["panels"]["opp"], json!(true));

    // 面板在独立窗：全屏层收起列表面板；局内有卡组不挂阶段标记
    let mut detach = serde_json::Map::new();
    detach.insert("extraWindows".to_string(), json!(true));
    c.settings.set(&detach).expect("写盘");
    let hot = build_frame_with(&mut c, engine(true, 4, true), 5, &data).hot_map();
    let ov = &hot["overlay"];
    assert_eq!(ov["panels"]["deck"], json!(false), "{ov}");
    assert_eq!(ov["panels"]["opp"], json!(false), "{ov}");
    assert!(ov.get("phase").is_none(), "{ov}");
}

/// 调度期帧带留牌舞台的逐格评分（`overlay.mulligan`），评分读本帧下发的 metaStats / metaStatsSources /
/// metaStatsSample 与云统计 `constructed.aggregate`；门关着（离开调度）不带。
#[test]
fn frame_carries_mulligan_stage() {
    use serde_json::json;
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let lite = |id: &str, name: &str, cost: i64, pos: Option<i64>| hm_contract::types::CardLiteVM {
        card_id: id.to_string(),
        name: name.to_string(),
        cost,
        pos,
        ..hm_contract::types::CardLiteVM::default()
    };
    let engine = |during: bool| super::EngineFrameInput {
        snapshot: hm_contract::types::AppState {
            game: hm_contract::types::GameVM {
                in_game: true,
                turn: 1,
                during_mulligan: Some(during),
                game_type: Some("GT_RANKED".to_string()),
                ..hm_contract::types::GameVM::default()
            },
            deck: Some(hm_contract::types::DeckVM {
                mulligan_hand: Some(vec![
                    lite("GAME_005", "幸运币", 0, None),
                    lite("C3", "丙", 3, Some(3)),
                    lite("A1", "甲", 1, Some(1)),
                    lite("B2", "乙", 2, Some(2)),
                ]),
                ..hm_contract::types::DeckVM::default()
            }),
            ..hm_contract::types::AppState::default()
        },
        ..super::EngineFrameInput::default()
    };
    let data = DataPlane {
        meta: crate::state::ShardValue::by_content(json!({
            "A1": { "mullKeep": 61.5, "mullWr": 52.25, "mullKeepN": 1200, "mullKeepReliable": true },
            "CORE_B2": { "mullKeep": 40.0, "mullKeepN": 30, "mullKeepReliable": true },
        })),
        meta_sources: crate::state::ShardValue::by_content(json!({
            "A1": { "mullKeep": "local" },
            "B2": { "mullKeep": "cloud" },
        })),
        cloud: crate::state::ShardValue::by_content(json!({
            "constructed": { "aggregate": true },
        })),
        ..DataPlane::default()
    };

    let hot = build_frame_with(&mut c, engine(true), 1, &data).hot_map();
    let ov = &hot["overlay"];
    assert_eq!(ov["panels"]["mulliganStage"], json!(true), "{ov}");
    let stage = &ov["mulligan"];
    let ids: Vec<&str> = stage["cards"]
        .as_array()
        .expect("cards 数组")
        .iter()
        .filter_map(|c| c["cardId"].as_str())
        .collect();
    assert_eq!(
        ids,
        ["A1", "B2", "C3"],
        "去币、按 ZONE_POSITION 排：{stage}"
    );
    assert_eq!(stage["withHead"], json!(true), "{stage}");
    let a = &stage["cards"][0];
    assert_eq!(a["tone"], json!("keep"), "{a}");
    assert_eq!(a["advice"]["key"], json!("overlay.mullAdvKeep"), "{a}");
    assert_eq!(a["keepText"]["raw"], json!("61.5%"), "{a}");
    assert_eq!(a["wrText"]["raw"], json!("52.3%"), "{a}");
    assert_eq!(a["sample"]["vars"]["n"]["raw"], json!("1.2k"), "{a}");
    // 云端来源 + 跨原型聚合：数值、建议与色阶照常，不挂 ○、不写原因（多键回查命中 CORE_B2）
    let b = &stage["cards"][1];
    assert_eq!(b["keepText"]["raw"], json!("40%"), "{b}");
    assert_eq!(b["advice"]["key"], json!("overlay.mullAdvSwap"), "{b}");
    assert_eq!(b["tone"], json!("swap"), "{b}");
    // 没有留牌率：空白卡位，不写「—」与原因，也不挂提示
    let c3 = &stage["cards"][2];
    assert_eq!(c3["advice"], json!({}), "{c3}");
    assert_eq!(c3["keepText"], json!({}), "{c3}");
    assert!(c3.get("tip").is_none(), "{c3}");

    // 已离开换牌（MAIN_*）：无驻留起手快照时门关着，不带舞台；带上引擎驻留起手快照则继续产出供驻留期切切片
    let hot = build_frame_with(&mut c, engine(false), 2, &data).hot_map();
    let ov = &hot["overlay"];
    assert_eq!(ov["panels"]["mulliganStage"], json!(false), "{ov}");
    assert!(ov.get("mulligan").is_none(), "{ov}");

    let linger_input = super::EngineFrameInput {
        mulligan_linger_hand: Some(vec![
            lite("A1", "甲", 1, Some(1)),
            lite("B2", "乙", 2, Some(2)),
            lite("C3", "丙", 3, Some(3)),
        ]),
        ..engine(false)
    };
    let hot = build_frame_with(&mut c, linger_input, 20, &data).hot_map();
    let ov = &hot["overlay"];
    assert_eq!(ov["panels"]["mulliganStage"], json!(false), "{ov}");
    let linger_ids: Vec<&str> = ov["mulligan"]["cards"]
        .as_array()
        .expect("驻留期继续携带留牌舞台评分")
        .iter()
        .filter_map(|c| c["cardId"].as_str())
        .collect();
    assert_eq!(linger_ids, ["A1", "B2", "C3"]);

    // 引擎带出的牌桌状态是门——调度中但牌桌还没淡入，不带舞台
    use hm_core::overlay_vm::ClientTable;
    for (seq, table, shown) in [
        (3, ClientTable::Elsewhere, false),
        (4, ClientTable::Loading, false),
        (5, ClientTable::Ready, true),
    ] {
        let input = super::EngineFrameInput {
            client_table: table,
            ..engine(true)
        };
        let hot = build_frame_with(&mut c, input, seq, &data).hot_map();
        let ov = &hot["overlay"];
        assert_eq!(
            ov["panels"]["mulliganStage"],
            json!(shown),
            "{table:?}: {ov}"
        );
        assert_eq!(ov.get("mulligan").is_some(), shown, "{table:?}: {ov}");
    }
}

#[test]
fn mulligan_stage_uses_personal_samples_from_the_exact_deck_and_queue() {
    use hm_contract::presentation::UiText;
    use hm_contract::types::CoinPlay;
    use hm_data::matches::{service::MatchService, MatchStoreOptions};
    use serde_json::json;
    const DECK_A: &str = "AAECAa0GAewHAoYIicMCAA==";
    const DECK_A_SHARE: &str =
        "### 我的卡组\n# 职业：德鲁伊\nAAECAa0GAewHAoYIicMCAA==\n# 1x 蓝腮战士";
    const DECK_B: &str = "AAECAa0GAAGGCAA=";
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let lite = |id: &str, pos: i64| hm_contract::types::CardLiteVM {
        card_id: id.to_string(),
        name: id.to_string(),
        cost: pos,
        pos: Some(pos),
        ..hm_contract::types::CardLiteVM::default()
    };
    let engine = |code: &str, format: &str| super::EngineFrameInput {
        snapshot: hm_contract::types::AppState {
            game: hm_contract::types::GameVM {
                in_game: true,
                turn: 1,
                during_mulligan: Some(true),
                game_type: Some("GT_RANKED".to_string()),
                format_type: Some(format.into()),
                coin_play: Some(CoinPlay::Play),
                ..hm_contract::types::GameVM::default()
            },
            deck: Some(hm_contract::types::DeckVM {
                code: Some(code.to_string()),
                mulligan_hand: Some(vec![lite("A1", 1), lite("B2", 2), lite("C3", 3)]),
                ..hm_contract::types::DeckVM::default()
            }),
            opp: hm_contract::types::OppVM {
                klass: Some("MAGE".into()),
                ..Default::default()
            },
            ..hm_contract::types::AppState::default()
        },
        ..super::EngineFrameInput::default()
    };
    let store = MatchService::open(
        &dir.path().join("personal-matches.json"),
        &dir.path().join("personal-pending.json"),
        MatchStoreOptions::default(),
    );
    for (seq, format, mode, opponent, coin, id, replaced) in [
        (1, "FT_STANDARD", "GT_RANKED", "MAGE", "play", "A1", false),
        (2, "FT_STANDARD", "GT_RANKED", "MAGE", "coin", "A1", true),
        (3, "FT_STANDARD", "GT_RANKED", "ROGUE", "play", "B2", true),
        (4, "FT_WILD", "GT_RANKED", "MAGE", "play", "OTHER", false),
        (5, "FT_WILD", "GT_CASUAL", "MAGE", "play", "A1", true),
    ] {
        let card = json!({ "cardId": id, "name": id });
        assert!(store.on_match(&json!({
            "ts": 1794400000000_i64 + seq, "sourceKey": format!("personal-{seq}"),
            "formatType": format, "gameType": mode, "oppClass": opponent, "coinPlay": coin,
            "deckCode": DECK_A_SHARE, "result": "WON", "turns": 12, "durationSec": 90,
            "mulligan": {"initial": [card.clone()], "replaced": replaced.then_some(card).into_iter().collect::<Vec<_>>(), "final": [], "coin": coin == "coin"},
        }), true).appended);
    }
    let data = DataPlane {
        lookups: std::sync::Arc::new(StoreLookups {
            personal_mulligan: store.snapshot().personal_mulligan.clone(),
            ..StoreLookups::default()
        }),
        cloud_stats_enabled: Some(false),
        ..DataPlane::default()
    };
    let hot = build_frame_with(&mut c, engine(DECK_A, "FT_STANDARD"), 1, &data).hot_map();
    let stage = &hot["overlay"]["mulligan"];
    let rate = |rate| {
        serde_json::to_value(UiText::with_vars(
            "overlay.mullPersonalValue",
            [("rate", UiText::raw(rate)), ("n", UiText::raw("1"))],
        ))
        .unwrap()
    };
    assert!(stage["miss"].is_null());
    assert_eq!(stage["cards"][0]["personalKeep"], rate("100%"));
    assert_eq!(stage["cards"][1]["personalKeep"], rate("0%"));
    assert!(stage["cards"][0]["tone"].is_null());
    let wild = build_frame_with(&mut c, engine(DECK_A, "FT_WILD"), 2, &data).hot_map();
    assert_eq!(
        wild["overlay"]["mulligan"]["miss"]["parts"][1]["key"],
        "overlay.mullMissLocal"
    );
    let other = build_frame_with(&mut c, engine(DECK_B, "FT_STANDARD"), 3, &data).hot_map();
    assert_eq!(
        other["overlay"]["mulligan"]["miss"]["key"],
        "overlay.mullMissDisabled"
    );
}

#[test]
fn arena_mulligan_uses_its_mode_and_opponent_sample() {
    use hm_contract::overlay::OverlayVM;
    use hm_contract::presentation::UiText;
    use hm_contract::types::{AppState, ArenaMode, CardLiteVM, DeckVM, OppVM};
    use hm_data::cloud::parse::{parse_arena_card_stats, parse_arena_class_stats};
    use serde_json::json;
    use std::sync::Arc;

    // Public Firestone cache samples, Priest vs. Death Knight, last-patch slice.
    let table = |card_id, aggregate, matchup| {
        Arc::new(parse_arena_card_stats(
            &json!({"stats": [{
                "cardId": card_id,
                "stats": aggregate,
                "matchups": [{"opponentClass": "deathknight", "stats": matchup}]
            }]}),
            None,
        ))
    };
    let normal = table(
        "TIME_003",
        json!({"drawnBeforeMulligan": 74, "keptInMulligan": 36,
            "inHandAfterMulligan": 63, "inHandAfterMulliganThenWin": 21}),
        json!({"drawnBeforeMulligan": 18, "keptInMulligan": 10,
            "inHandAfterMulligan": 14, "inHandAfterMulliganThenWin": 3}),
    );
    let underground = table(
        "BE_327",
        json!({"drawnBeforeMulligan": 1178, "keptInMulligan": 783,
            "inHandAfterMulligan": 1525, "inHandAfterMulliganThenWin": 855}),
        json!({"drawnBeforeMulligan": 290, "keptInMulligan": 187,
            "inHandAfterMulligan": 375, "inHandAfterMulliganThenWin": 202}),
    );
    let mut cloud = crate::stores::CloudState::default();
    cloud.arena_by_class_normal.insert("priest".into(), normal);
    cloud.arena_by_class_ug.insert("priest".into(), underground);
    let priest_baseline = |games, wins, vs_games, vs_wins| {
        json!({
            "playerClass": "priest", "totalGames": games, "totalsWins": wins,
            "matchups": [{"opponentClass": "deathknight", "totalGames": vs_games, "totalsWins": vs_wins}],
        })
    };
    cloud.arena_class_normal = Some(Arc::new(parse_arena_class_stats(&json!({"stats": [
        priest_baseline(8773, 4822, 1722, 886),
    ]}))));
    cloud.arena_class_ug = Some(Arc::new(parse_arena_class_stats(&json!({"stats": [
        priest_baseline(73262, 39988, 16950, 8947),
        priest_baseline(6, 4, 4, 3),
        priest_baseline(3, 1, 1, 0),
        priest_baseline(7, 3, 2, 1),
    ]}))));
    cloud.arena_class_normal_time = "last-patch".into();
    cloud.arena_class_ug_time = "last-patch".into();
    cloud.arena_class_time_slice = "last-patch".into();
    let hand: Vec<_> = ["TIME_003", "BE_327", "EX1_001"]
        .into_iter()
        .enumerate()
        .map(|(index, id)| CardLiteVM {
            card_id: id.to_string(),
            pos: Some(index as i64 + 1),
            ..CardLiteVM::default()
        })
        .collect();
    let opp = OppVM {
        klass: Some("DEATHKNIGHT".into()),
        ..OppVM::default()
    };

    for (mode, game_type, index, sample, keep, opening_win, reliable, impact, baseline_n) in [
        (
            ArenaMode::Normal,
            "GT_ARENA",
            0,
            18,
            "55.6%",
            "21.4%",
            false,
            "-30.0",
            1722,
        ),
        (
            ArenaMode::Underground,
            "GT_UNDERGROUND_ARENA",
            1,
            290,
            "64.5%",
            "53.9%",
            true,
            "+1.1",
            16957,
        ),
    ] {
        let hand_ids: Vec<String> = hand.iter().map(|c| c.card_id.clone()).collect();
        let arena_mulligan = super::frame::arena_mulligan_stats(
            &cloud,
            &crate::stores::ArenaMetaInput {
                mode,
                hero_class: Some("PRIEST".into()),
                power_context: None,
                cloud_enabled: true,
            },
            &opp,
            &hand_ids,
            hm_contract::types::MulliganOppFilter::Current,
        );
        let data = DataPlane {
            arena_mulligan,
            meta: crate::state::ShardValue::by_content(json!({"EX1_001": {"mullKeep": 99}})),
            ..DataPlane::default()
        };
        let mut snapshot = AppState {
            deck: Some(DeckVM {
                mulligan_hand: Some(hand.clone()),
                ..DeckVM::default()
            }),
            overlay: Some(OverlayVM::default()),
            ..AppState::default()
        };
        snapshot.game.game_type = Some(game_type.to_string());
        snapshot.overlay.as_mut().unwrap().panels.mulligan_stage = true;
        super::frame::attach_mulligan_stage(&mut snapshot, None, &serde_json::Value::Null, &data);
        let stage = snapshot.overlay.unwrap().mulligan.unwrap();
        assert!(stage.miss.is_none());
        assert_eq!(stage.cards[index].keep_text, UiText::raw(keep));
        assert_eq!(stage.cards[index].wr_text, UiText::raw(opening_win));
        assert_eq!(
            stage.cards[index].wr_label,
            Some(UiText::key("overlay.mullArenaOpeningWr"))
        );
        assert_eq!(
            stage.cards[index].wr_impact,
            Some(UiText::with_vars(
                "overlay.mullArenaImpactValue",
                [("value", UiText::raw(impact))],
            ))
        );
        assert_eq!(stage.cards[index].tone.is_some(), reliable);
        let stats = data.arena_mulligan.unwrap();
        let row = &stats[&hand[index].card_id];
        assert_eq!(row.entry.mull_keep_n, Some(sample));
        assert_eq!(row.baseline.unwrap().1, baseline_n);
        assert!(stage.cards[1 - index].keep_pct.is_none());
        assert!(
            stage.cards[2].keep_pct.is_none(),
            "Constructed stats leaked into Arena"
        );
    }
    cloud.arena_class_ug_time = "past-3".into();
    let hand_ids: Vec<String> = hand.iter().map(|c| c.card_id.clone()).collect();
    let stats = super::frame::arena_mulligan_stats(
        &cloud,
        &crate::stores::ArenaMetaInput {
            mode: ArenaMode::Underground,
            hero_class: Some("PRIEST".into()),
            power_context: None,
            cloud_enabled: true,
        },
        &opp,
        &hand_ids,
        hm_contract::types::MulliganOppFilter::Current,
    )
    .unwrap();
    assert!(stats["BE_327"].baseline.is_none());
    assert!(stats["BE_327"].entry.mull_wr.is_some());
}

/// 设置开关逐键落到 `OverlayFlags`：全新安装的设置（出厂值 `default_settings_map`）与契约 `AppSettings::default()`
/// 同口径——金标 `tracker_vm` 的 `overlay` 子树按后者取设置，两边不得漂移。
#[test]
fn overlay_flags_follow_factory_settings() {
    let dir = tempfile::tempdir().expect("临时目录");
    let c = ctx(dir.path());
    let d = hm_contract::types::AppSettings::default();
    assert_eq!(
        super::overlay_flags_of(&c.settings),
        hm_core::overlay_vm::OverlayFlags {
            overlay_enabled: d.overlay_enabled,
            overlay_preview: d.overlay_preview,
            extra_windows: d.extra_windows,
            expert: d.ui_mode == hm_contract::types::UiMode::Expert,
            click_through_locked: d.click_through_locked,
            show_opponent_panel: d.show_opponent_panel,
            show_secrets: d.show_secrets,
            show_opp_hand_markers: d.show_opp_hand_markers,
            show_effects: d.show_effects,
            show_play_order: d.show_play_order,
            show_bg_panel: d.show_bg_panel,
            streamer_mode: d.streamer_mode,
        }
    );
}

/// `counterBadges` 由帧装配叠上、进热帧——读本帧 `counters` / `game` / `opp` 与 `Ctx`
/// 里的设置（下发给渲染层的那份分片）。计数器模块关着（出厂值）时是空表、键仍在；打开后按 Auto 口径出我方
/// 「英雄技能」（存在协同且用过 2 次）一枚；该侧改成 never 即消失。
#[test]
fn frame_carries_counter_badges() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let data = DataPlane::default();
    let engine = || super::EngineFrameInput {
        snapshot: hm_contract::types::AppState {
            game: hm_contract::types::GameVM {
                in_game: true,
                game_type: Some("GT_RANKED".to_string()),
                my_class: Some("MAGE".to_string()),
                ..hm_contract::types::GameVM::default()
            },
            // 对手牌库给满：否则缺省 0 张会让对手疲劳按「牌库 ≤ 6」自动亮出来
            opp: hm_contract::types::OppVM {
                klass: Some("WARRIOR".to_string()),
                deck_count: 30,
                ..hm_contract::types::OppVM::default()
            },
            counters: Some(hm_contract::types::CountersVM {
                my_hero_power: 2,
                my_hero_power_synergy: Some(true),
                ..hm_contract::types::CountersVM::default()
            }),
            ..hm_contract::types::AppState::default()
        },
        ..super::EngineFrameInput::default()
    };
    let off = build_frame_with(&mut c, engine(), 1, &data).hot_map();
    assert_eq!(
        off["counterBadges"],
        serde_json::json!([]),
        "计数器模块出厂关：空表"
    );

    let mut patch = serde_json::Map::new();
    patch.insert("showCounters".to_string(), serde_json::json!(true));
    c.settings.set(&patch).expect("写盘");
    let on = build_frame_with(&mut c, engine(), 2, &data).hot_map();
    let badges = on["counterBadges"].as_array().expect("徽章表");
    assert_eq!(badges.len(), 1, "{badges:?}");
    let hero_power = &badges[0];
    assert_eq!(hero_power["id"], serde_json::json!("heroPower"));
    assert_eq!(hero_power["side"], serde_json::json!("mine"));
    assert_eq!(hero_power["tone"], serde_json::json!("match"));
    assert_eq!(
        hero_power["label"],
        serde_json::json!({ "key": "counter.heroPower" })
    );
    assert_eq!(hero_power["text"], serde_json::json!({ "raw": "2" }));
    assert_eq!(hero_power["visible"], serde_json::json!(true));
    assert!(hero_power.get("danger").is_none(), "{hero_power}");
    assert!(hero_power.get("zero").is_none(), "{hero_power}");

    let mut never = serde_json::Map::new();
    never.insert(
        "counterModes".to_string(),
        serde_json::json!({ "heroPower": { "mine": "never", "opp": "auto" } }),
    );
    c.settings.set(&never).expect("写盘");
    let hidden = build_frame_with(&mut c, engine(), 3, &data).hot_map();
    assert_eq!(hidden["counterBadges"], serde_json::json!([]));
}

/// 引擎锁内带出的「施放结果丢失」进帧装配——丢失那一侧只数成功施放的徽章（连 Always 也）不出，
/// 另一侧与不靠施放结果的计数照常。
#[test]
fn lost_spell_results_hide_that_sides_cast_badges_in_the_frame() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let data = DataPlane::default();
    let mut patch = serde_json::Map::new();
    patch.insert("showCounters".to_string(), serde_json::json!(true));
    patch.insert(
        "counterModes".to_string(),
        serde_json::json!({
            "spellsPlayed": { "mine": "always", "opp": "always" },
            "played": { "mine": "always", "opp": "always" },
        }),
    );
    c.settings.set(&patch).expect("写盘");
    let engine = |spell_results_lost| super::EngineFrameInput {
        snapshot: hm_contract::types::AppState {
            game: hm_contract::types::GameVM {
                in_game: true,
                game_type: Some("GT_RANKED".to_string()),
                my_class: Some("MAGE".to_string()),
                ..hm_contract::types::GameVM::default()
            },
            opp: hm_contract::types::OppVM {
                klass: Some("WARRIOR".to_string()),
                deck_count: 30,
                ..hm_contract::types::OppVM::default()
            },
            counters: Some(hm_contract::types::CountersVM::default()),
            ..hm_contract::types::AppState::default()
        },
        spell_results_lost,
        ..super::EngineFrameInput::default()
    };
    let mut seq = 0;
    let mut badges = |lost| {
        seq += 1;
        let frame = build_frame_with(&mut c, engine(lost), seq, &data).hot_map();
        let mut out: Vec<String> = frame["counterBadges"]
            .as_array()
            .expect("徽章表")
            .iter()
            .map(|b| {
                format!(
                    "{}/{}",
                    b["id"].as_str().unwrap_or("?"),
                    b["side"].as_str().unwrap_or("?")
                )
            })
            .collect();
        out.sort();
        out
    };
    let all = [
        "played/mine",
        "played/opp",
        "spellsPlayed/mine",
        "spellsPlayed/opp",
    ];
    assert_eq!(badges((false, false)), all, "都没丢：四枚");
    assert_eq!(
        badges((true, false)),
        ["played/mine", "played/opp", "spellsPlayed/opp"],
        "我方丢了施放结果"
    );
    assert_eq!(
        badges((false, true)),
        ["played/mine", "played/opp", "spellsPlayed/mine"],
        "对手丢了施放结果"
    );
}

/// `arenaDraft` 只在选秀界面帧里有值（SetDraftMode 允许选秀、场景 DRAFT、不在对局——与
/// `overlay.panels.arenaStage` 同一判定），内容读本帧 `hs.arenaOffer` 与设置分片里的内存读取 / 云统计开关；
/// 悬浮层类帧收整份、主窗帧整键不带；进了对局整键缺省。
#[test]
fn frame_carries_arena_draft_for_overlay_only() {
    use serde_json::json;
    type Obj = serde_json::Map<String, serde_json::Value>;
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let mut patch = serde_json::Map::new();
    patch.insert("memoryReaderEnabled".to_string(), json!(true));
    patch.insert("cloudStatsEnabled".to_string(), json!(false));
    c.settings.set(&patch).expect("写盘");
    let bare = |id: &str| hm_contract::types::ArenaOfferCard {
        card_id: id.to_string(),
        name: id.to_string(),
        cost: 1,
        ..hm_contract::types::ArenaOfferCard::default()
    };
    let data = DataPlane {
        arena_draft_mode: Some("DRAFTING".to_string()),
        arena_offer: Some(hm_contract::types::ArenaOfferVM {
            cards: vec![bare("A"), bare("B"), bare("C")],
            ..hm_contract::types::ArenaOfferVM::default()
        }),
        ..DataPlane::default()
    };
    let engine = |scene: &str, in_game: bool| super::EngineFrameInput {
        snapshot: hm_contract::types::AppState {
            game: hm_contract::types::GameVM {
                in_game,
                ..hm_contract::types::GameVM::default()
            },
            ..hm_contract::types::AppState::default()
        },
        hs: super::EngineHsInput {
            scene: Some(scene.to_string()),
            ..super::EngineHsInput::default()
        },
        ..super::EngineFrameInput::default()
    };

    let frame = build_frame_with(&mut c, engine("DRAFT", false), 1, &data);
    let full = frame.hot_map();
    let draft = &full["arenaDraft"];
    // 三张候选都没有统计、云统计关着：舞台出指向开关的原因胶囊，列表照常三行、顶上一行说明
    assert_eq!(draft["stage"]["kind"], json!("miss"), "{draft}");
    assert_eq!(
        draft["stage"]["miss"],
        json!({ "key": "arena.offerNeedCloud" }),
        "{draft}"
    );
    assert_eq!(draft["list"]["kind"], json!("offer"), "{draft}");
    assert_eq!(
        draft["list"]["rows"].as_array().map(Vec::len),
        Some(3),
        "{draft}"
    );
    assert_eq!(
        draft["list"]["statsMiss"],
        json!({ "key": "arena.offerNeedCloud" }),
        "{draft}"
    );
    assert_eq!(
        full["overlay"]["panels"]["arenaStage"],
        json!(true),
        "与阶段机同一判定"
    );
    let view = |audience: crate::state::FrameAudience| -> Obj {
        let json = frame
            .views()
            .iter()
            .find(|(a, _)| *a == audience)
            .map(|(_, json)| json.to_string())
            .expect("该受众有裁剪版");
        serde_json::from_str(&json).expect("合法 JSON")
    };
    let main = view(crate::state::FrameAudience::Main);
    let lite = view(crate::state::FrameAudience::Overlay);
    assert!(main.get("arenaDraft").is_none(), "主窗帧无 arenaDraft");
    assert_eq!(lite["arenaDraft"], full["arenaDraft"], "悬浮层收整份");

    // 进了竞技场对局：不再是选秀界面，整键缺省
    let hot = build_frame_with(&mut c, engine("GAMEPLAY", true), 2, &data).hot_map();
    assert!(hot.get("arenaDraft").is_none(), "对局中不给 arenaDraft");
    // 契约字段名对拍：摘下再拼回的键就是 `AppState.arenaDraft` 的线上名
    let contract = serde_json::to_value(hm_contract::types::AppState {
        arena_draft: Some(hm_contract::arena_draft::ArenaDraftVM::default()),
        ..hm_contract::types::AppState::default()
    })
    .expect("契约");
    assert!(contract.get("arenaDraft").is_some());
}

/// `opp.archetype.cloudWr` 读云统计分片、进热帧（主窗也收）；`oppPanel` 由帧装配叠上、只给悬浮层类
/// 窗口——昵称 chip 读主播脱敏之后的名字，副标题提示带云端胜率与切片，区块显隐读设置。
#[test]
fn frame_carries_opp_panel() {
    use serde_json::json;
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let data = DataPlane {
        cloud: crate::state::ShardValue::by_content(json!({
            "archetypes": { "treant-druid": { "wr": 55.0, "n": 1000 } },
            "constructed": {
                "source": "Firestone",
                "format": "standard",
                "rank": "legend",
                "time": "last-patch",
                "aggregate": true,
            },
        })),
        ..DataPlane::default()
    };
    let engine = || super::EngineFrameInput {
        snapshot: hm_contract::types::AppState {
            game: hm_contract::types::GameVM {
                in_game: true,
                game_type: Some("GT_RANKED".to_string()),
                ..hm_contract::types::GameVM::default()
            },
            opp: hm_contract::types::OppVM {
                klass: Some("DRUID".to_string()),
                name: Some("Foo#1234".to_string()),
                archetype: Some(hm_contract::types::OppArchetypeVM {
                    name: "攻击德（树人德）".to_string(),
                    matched_count: 4,
                    cloud_key: Some("treant-druid".to_string()),
                    ..hm_contract::types::OppArchetypeVM::default()
                }),
                ..hm_contract::types::OppVM::default()
            },
            ..hm_contract::types::AppState::default()
        },
        ..super::EngineFrameInput::default()
    };
    let frame = build_frame_with(&mut c, engine(), 1, &data);
    let full = frame.hot_map();
    assert_eq!(
        full["opp"]["archetype"]["cloudWr"],
        json!({ "wr": 55.0, "n": 1000 }),
        "中文显示名按云端键查到环境胜率"
    );
    let panel = &full["oppPanel"];
    let kinds: Vec<&str> = panel["chips"]
        .as_array()
        .expect("chip 表")
        .iter()
        .filter_map(|c| c["kind"].as_str())
        .collect();
    assert_eq!(kinds, ["klass", "name", "archetype"]);
    assert_eq!(panel["chips"][1]["text"], json!({ "raw": "Foo" }));
    let lines = panel["subTip"]["parts"].as_array().expect("副标题提示分行");
    assert_eq!(lines.len(), 3, "原型名 / 环境胜率 / 切片：{lines:?}");
    assert_eq!(lines[1]["key"], json!("cloud.archetypeWrSample"));
    assert_eq!(lines[1]["vars"]["wr"], json!({ "raw": "55.0" }));
    assert_eq!(lines[2]["key"], json!("cloud.slice"));
    // 出厂是普通模式：墓地恒出、奥秘助手不进面板（走贴屏浮窗）
    assert_eq!(panel["sections"]["grave"], json!(true));
    assert_eq!(panel["sections"]["secrets"], json!(false));
    let main_json = frame
        .views()
        .iter()
        .find(|(a, _)| *a == crate::state::FrameAudience::Main)
        .map(|(_, json)| json.to_string())
        .expect("主窗有裁剪版");
    let main: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&main_json).expect("合法 JSON");
    assert!(main.get("oppPanel").is_none(), "主窗帧无 oppPanel");
    assert_eq!(main["opp"]["archetype"]["cloudWr"]["n"], json!(1000));

    // 主播模式：昵称 chip 跟着脱敏后的对手名走，不漏原 BattleTag
    let mut patch = serde_json::Map::new();
    patch.insert("streamerMode".to_string(), json!(true));
    c.settings.set(&patch).expect("写盘");
    let masked = build_frame_with(&mut c, engine(), 2, &data).hot_map();
    let nick = &masked["oppPanel"]["chips"][1]["text"]["raw"];
    assert_eq!(nick, &masked["opp"]["name"], "昵称取脱敏之后的名字");
    assert_ne!(nick, &json!("Foo"));
}

/// 卡组面板的逐行口径由帧装配叠进 `deck`，面板级 VM 挂 `deckPanel`——概率读本帧牌库，
/// meta 胜率按卡 id 在 `metaStats` 分片原值里多键回查（`CORE_EX1_277` 命中表里的 `EX1_277`），联动读对手生成牌的
/// 可能牌；关掉概率设置后概率与胜率行一起撤掉。出厂设置下思考胶囊在、今日会话缺省时没有胶囊。
#[test]
fn frame_carries_deck_panel() {
    use serde_json::json;
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let data = DataPlane {
        meta: crate::state::ShardValue::by_content(json!({
            "CS2_029": { "wr": 55.0, "wrN": 1200 },
            "EX1_277": { "wr": 48.25, "wrReliable": false },
        })),
        meta_sources: crate::state::ShardValue::by_content(json!({
            "CS2_029": { "wr": "local" },
        })),
        ..DataPlane::default()
    };
    let card = |id: &str, remaining: i64| hm_contract::types::CardVM {
        card_id: id.to_string(),
        initial: 2,
        remaining,
        ..hm_contract::types::CardVM::default()
    };
    let engine = || super::EngineFrameInput {
        snapshot: hm_contract::types::AppState {
            game: hm_contract::types::GameVM {
                in_game: true,
                turn: 3,
                game_type: Some("GT_RANKED".to_string()),
                ..hm_contract::types::GameVM::default()
            },
            deck: Some(hm_contract::types::DeckVM {
                cards: vec![
                    card("CS2_029", 2),
                    card("CORE_EX1_277", 1),
                    card("CS2_032", 0),
                ],
                total_remaining: 3,
                ..hm_contract::types::DeckVM::default()
            }),
            opp: hm_contract::types::OppVM {
                hand: vec![hm_contract::types::OppHandCardVM {
                    origin: hm_contract::types::OppHandOrigin::Created,
                    creator_card_id: Some("SRC_001".to_string()),
                    possible_cards: Some(vec![hm_contract::types::PossibleCardVM {
                        card_id: "VAN_EX1_277".to_string(),
                        ..hm_contract::types::PossibleCardVM::default()
                    }]),
                    ..hm_contract::types::OppHandCardVM::default()
                }],
                ..hm_contract::types::OppVM::default()
            },
            ..hm_contract::types::AppState::default()
        },
        ..super::EngineFrameInput::default()
    };
    let hot = build_frame_with(&mut c, engine(), 1, &data).hot_map();
    let cards = &hot["deck"]["cards"];
    assert_eq!(
        cards[0]["drawOdds"],
        json!({ "pct": "66.7%", "within": [
            { "draws": 2, "pct": "100.0%" },
            { "draws": 3, "pct": "100.0%" },
        ] })
    );
    assert_eq!(
        cards[0]["meta"],
        json!({ "line": { "key": "meta.wr", "vars": { "wr": { "raw": "55" } } }, "sampleN": 1200 })
    );
    assert_eq!(cards[1]["linked"], json!(true), "对手生成牌的可能牌含它");
    assert_eq!(
        cards[1]["meta"]["line"],
        json!({ "key": "meta.wr", "vars": { "wr": { "raw": "48.3" } } })
    );
    assert_eq!(
        cards[2]["depleted"],
        json!(true),
        "抽光的行灰显留位（出厂「显示已抽」开）"
    );
    assert!(cards[2].get("drawOdds").is_none(), "抽光的行不写概率");
    assert!(cards[2].get("hidden").is_none());
    assert_eq!(hot["deck"]["linkKeys"], json!(["CS2_029", "EX1_277"]));
    assert_eq!(hot["deck"]["oddsColumn"], json!(true));
    let panel = &hot["deckPanel"];
    assert_eq!(panel["alerts"], json!([]));
    assert!(panel.get("session").is_none(), "今日会话缺省：不出胶囊");
    assert_eq!(panel["think"]["key"], json!("counter.think"));

    let mut patch = serde_json::Map::new();
    patch.insert("overlayDrawOdds".to_string(), json!(false));
    patch.insert("overlayShowDrawn".to_string(), json!(false));
    c.settings.set(&patch).expect("写盘");
    let off = build_frame_with(&mut c, engine(), 2, &data).hot_map();
    let cards = &off["deck"]["cards"];
    assert!(cards[0].get("drawOdds").is_none() && cards[0].get("meta").is_none());
    assert!(off["deck"].get("oddsColumn").is_none());
    assert_eq!(
        cards[2]["hidden"],
        json!(true),
        "「显示已抽」关：抽光的行不进主列表"
    );
    assert!(cards[2].get("depleted").is_none());
}

/// `bgPanel` 由帧装配叠上——只在有战棋 VM 的帧里有、只发悬浮层类窗口（主窗帧整键不带）；
/// 置顶读引擎带出的本局置顶，「记住置顶」开着时改读下发设置分片里的那两份。
#[test]
fn frame_carries_bg_panel_for_overlay_windows_only() {
    use crate::state::FrameAudience;
    type Obj = serde_json::Map<String, serde_json::Value>;
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let data = DataPlane::default();
    let engine = || super::EngineFrameInput {
        snapshot: bg_with_two_heroes(),
        bg_session_pins: hm_core::bg::panel::BgPins {
            minions: vec!["BG_SESSION".to_string()],
            ..Default::default()
        },
        ..super::EngineFrameInput::default()
    };
    let frame = build_frame_with(&mut c, engine(), 1, &data);
    let full = frame.hot_map();
    let panel = full.get("bgPanel").expect("全量帧带战棋面板");
    assert_eq!(
        panel["heroes"].as_array().map(Vec::len),
        Some(2),
        "英雄行与 bg.heroes 逐下标对齐"
    );
    assert_eq!(
        panel["pins"],
        serde_json::json!({ "minions": ["BG_SESSION"], "races": [], "remember": false })
    );
    let view = |audience: FrameAudience| -> Obj {
        frame
            .views()
            .iter()
            .find(|(a, _)| *a == audience)
            .map(|(_, json)| serde_json::from_str(json).expect("合法 JSON"))
            .unwrap_or_else(|| full.clone())
    };
    assert!(
        view(FrameAudience::Main).get("bgPanel").is_none(),
        "主窗帧无 bgPanel"
    );
    assert_eq!(
        view(FrameAudience::Overlay).get("bgPanel"),
        Some(panel),
        "悬浮层收整份"
    );

    // 「记住置顶」开着：生效的是设置里那份
    let mut patch = serde_json::Map::new();
    patch.insert("bgPinsRemember".to_string(), serde_json::json!(true));
    patch.insert("bgPinnedRaces".to_string(), serde_json::json!(["MECH"]));
    c.settings.set(&patch).expect("写盘");
    let remembered = build_frame_with(&mut c, engine(), 2, &data).hot_map();
    assert_eq!(
        remembered["bgPanel"]["pins"],
        serde_json::json!({ "minions": [], "races": ["MECH"], "remember": true })
    );

    // 非战棋局：本帧没有这个键
    let constructed =
        build_frame_with(&mut c, super::EngineFrameInput::default(), 3, &data).hot_map();
    assert!(constructed.get("bgPanel").is_none());
}

/// 分片键必须全部在（否则渲染层第一帧拿不到 settings / metaStats）。
#[test]
fn every_state_shard_key_is_present() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let s = build_state_map(&mut c, 1, &DataPlane::default());
    for key in crate::state::STATE_SHARD_KEYS {
        assert!(s.contains_key(key), "缺分片键 {key}");
    }
}

/// `hs` 里的数据面字段：有值才下发，缺省不占位。
#[test]
fn hs_vm_carries_data_plane_fields() {
    let dir = tempfile::tempdir().expect("临时目录");
    let c = ctx(dir.path());
    let bare = hs_json(&c, &DataPlane::default());
    assert!(bare.get("arenaSeason").is_some(), "赛季摘要每帧都有");
    assert!(bare.get("arenaRunsTotal").is_none());
    assert!(bare.get("pendingMatchWrites").is_none());
    assert!(bare.get("cloudStatsFetchedAt").is_none());
    assert!(bare.get("cardSetsDegraded").is_none());

    let data = DataPlane {
        arena_season: season_fixture(),
        arena_runs_total: 4,
        arena_draft_mode: Some("DRAFTING".to_string()),
        pending_match_writes: Some(hm_contract::types::PendingMatchWritesVM {
            retrying: 2,
            ..Default::default()
        }),
        cloud_stats_fetched_at: Some(1_700_000_000_000),
        cloud_stats_stale_at: Some(1_600_000_000_000),
        card_sets_degraded: true,
        store_issues: vec![hm_contract::types::StoreIssue {
            ts: 1,
            ..Default::default()
        }],
        ..DataPlane::default()
    };
    let hs = hs_json(&c, &data);
    assert_eq!(
        hs["arenaSeason"]["underground"]["wins"],
        serde_json::json!(12)
    );
    assert_eq!(hs["arenaRunsTotal"], serde_json::json!(4));
    assert_eq!(hs["arenaDraftMode"], serde_json::json!("DRAFTING"));
    assert_eq!(hs["pendingMatchWrites"]["retrying"], serde_json::json!(2));
    assert_eq!(
        hs["cloudStatsFetchedAt"],
        serde_json::json!(1_700_000_000_000_i64)
    );
    assert_eq!(hs["cardSetsDegraded"], serde_json::json!(true));
    // 存档问题：存储那几条在前，settings 的在后
    assert_eq!(hs["storeIssues"][0]["store"], serde_json::json!("matches"));
}

/// 运行期契约：**生产实际发出的** `hs`（`build_frame` 的热帧）必须覆盖
/// 契约类型 `HsVM` 的全部字段，且不多出契约不认识的键。字段表取 Rust 真源
/// （`test_support::contract_fields`）。
///
/// 夹具把每一个输入都填上（设置开着三个集成、引擎里有场景 / 追赶 / 内存侧车、数据面
/// 每个字段都有值）：只要有字段在装配链上被丢掉（手拼漏键、数据面没带、集成状态拿不到），
/// 这里就失败；仅比较类型定义的静态守卫无法证明实际装配字段齐全。
#[test]
fn production_hs_covers_every_ts_field() {
    let dir = tempfile::tempdir().expect("临时目录");
    let (mut c, data) = maximal_frame_inputs(dir.path());
    let frame = build_frame(&mut c, 1, &data);
    let hot = frame.hot_map();
    let hs = hot["hs"].as_object().expect("hs 是对象");
    let got: std::collections::BTreeSet<String> = hs.keys().cloned().collect();
    let want = crate::test_support::contract_fields::<hm_contract::types::HsVM>();
    assert!(
        want.len() >= 35,
        "字段表读少了：HsVM 只取到 {} 个字段",
        want.len()
    );
    let missing: Vec<_> = want.difference(&got).collect();
    let extra: Vec<_> = got.difference(&want).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "生产 hs 与契约类型 HsVM 的字段表不一致：缺 {missing:?}，多 {extra:?}"
    );
}

/// 集成状态按开关过滤后进帧——开关关着一律缺省；开着时布尔照实下发
/// （`false` 也下发，状态页据此显示「未连接」「启动失败」），认证错误只在有时下发。
#[test]
fn integration_fields_follow_when_enabled() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let mut data = DataPlane::default();
    data.shell.integrations = crate::context::IntegrationsFrame {
        obs_auth_failed: true,
        twitch_auth_error: Some("bad token".to_string()),
        http_overlay_ready: true,
        http_overlay_token_reset: true,
        ..Default::default()
    };
    let off = hs_json(&c, &data);
    for key in [
        "obsConnected",
        "obsAuthError",
        "obsForeignRecording",
        "obsRemoteBlocked",
        "twitchConnected",
        "twitchAuthError",
        "httpOverlayReady",
        "httpOverlayTokenReset",
    ] {
        assert!(off.get(key).is_none(), "开关关着不下发 {key}");
    }
    let mut patch = serde_json::Map::new();
    for key in ["obsEnabled", "twitchEnabled", "httpOverlayEnabled"] {
        patch.insert(key.to_string(), serde_json::json!(true));
    }
    c.settings.set(&patch).expect("写盘");
    let on = hs_json(&c, &data);
    assert_eq!(
        on["obsConnected"],
        serde_json::json!(false),
        "未连接也要下发 false"
    );
    assert_eq!(
        on["obsAuthError"],
        serde_json::json!("status.obsAuthFailed")
    );
    assert_eq!(on["obsRemoteBlocked"], serde_json::json!(false));
    assert_eq!(on["twitchConnected"], serde_json::json!(false));
    assert_eq!(on["twitchAuthError"], serde_json::json!("bad token"));
    // 旧实现恒缺省 → 状态页恒报「HTTP 覆盖页启动失败」、复制地址按钮恒禁用
    assert_eq!(on["httpOverlayReady"], serde_json::json!(true));
    assert_eq!(on["httpOverlayTokenReset"], serde_json::json!(true));
    data.shell.integrations.http_overlay_token_reset = false;
    assert!(hs_json(&c, &data).get("httpOverlayTokenReset").is_none());
}

/// OBS 密码 / Twitch OAuth 在设置加载时被判定不可用时（凭据后端读失败 /
/// 占位指向别的条目），要在 `hs` 里逐键标出具体原因，而不是静默折成空串——
/// 状态页与设置页据此提示「需要重填」，用户才知道 OBS 认证失败 / 机器人不连是密钥丢了，
/// 不是密码本身错了。同 `obsAuthError` 等字段一样套 `whenEnabled`：开关关着不下发。
#[test]
fn secret_issues_reach_hs_distinctly() {
    let dir = tempfile::tempdir().expect("临时目录");
    // 文件回落的 secrets.json 读不懂：按占位读本键的凭据就是后端读失败
    std::fs::write(dir.path().join("secrets.json"), "{ broken").expect("预置 secrets.json");
    std::fs::write(
        dir.path().join("settings.json"),
        serde_json::json!({
            "settingsVersion": hm_domain::settings_rules::CURRENT_SETTINGS_VERSION,
            "obsPassword": "keyring:v1:obsPassword",
            "twitchOauth": "keyring:v1:obsPassword",
        })
        .to_string(),
    )
    .expect("预置 settings.json");
    let mut c = ctx(dir.path());
    let mut patch = serde_json::Map::new();
    for key in ["obsEnabled", "twitchEnabled"] {
        patch.insert(key.to_string(), serde_json::json!(true));
    }
    c.settings.set(&patch).expect("写盘");
    let hs = hs_json(&c, &DataPlane::default());
    assert_eq!(
        hs["obsSecretIssue"],
        serde_json::json!("backend-error"),
        "凭据后端读失败，要标成 backend-error"
    );
    assert_eq!(
        hs["twitchSecretIssue"],
        serde_json::json!("missing"),
        "占位指向别的条目（不去读凭据），要标成 missing"
    );

    // 开关关着时不下发（与 obsAuthError / twitchAuthError 同一口径）
    let mut off = serde_json::Map::new();
    off.insert("obsEnabled".to_string(), serde_json::json!(false));
    off.insert("twitchEnabled".to_string(), serde_json::json!(false));
    c.settings.set(&off).expect("写盘");
    let hs_off = hs_json(&c, &DataPlane::default());
    assert!(hs_off.get("obsSecretIssue").is_none(), "关着不下发");
    assert!(hs_off.get("twitchSecretIssue").is_none(), "关着不下发");
}

/// `panel-deck` 渲染层就绪 → `hs.extraDeckWindowReady = true`（全屏悬浮层让出回合
/// 提示音）；窗口销毁 → false。别的窗口不影响；同值重复上报不算变化（不重复广播）。
#[test]
fn extra_deck_window_ready_follows_panel_lifecycle() {
    use crate::windows::note_extra_deck_window;
    let dir = tempfile::tempdir().expect("临时目录");
    let app = crate::context::test_context(dir.path());
    // [lock-order] `hs_json` / `build_hs_vm`（本模块的测试入口）只收裸 `Ctx`（未经 `AppContext::with`
    // 上锁），内部经 `c.tracker` 取引擎。这里的 `app` 是真的 `AppContext`，engine 秩排在 Ctx 之前
    // （Ctx 是叶子秩），若在 `app.with` 闭包里再走它们会反序取锁。按生产 `serial_frame`
    // 的顺序：先在 Ctx 锁外取引擎，再持 Ctx 走 `build_hs_vm_with`。
    let frame_flag = |app: &crate::context::AppContext| {
        let snapshot = app.engine().snapshot();
        let data = DataPlane::collect(app, &snapshot);
        let engine = &snapshot.hs;
        let settings = app.frame_settings(false);
        let hs = app.with(|c| super::build_hs_vm_with(c, &settings.hs, engine, &data));
        serde_json::to_value(hs).expect("hs 序列化")["extraDeckWindowReady"].clone()
    };
    assert_eq!(
        frame_flag(&app),
        serde_json::json!(false),
        "没开面板就是 false"
    );
    assert!(!note_extra_deck_window(&app, "overlay", true));
    assert_eq!(frame_flag(&app), serde_json::json!(false));
    assert!(note_extra_deck_window(&app, "panel-deck", true));
    assert!(
        !note_extra_deck_window(&app, "panel-deck", true),
        "同值不算变化"
    );
    assert_eq!(frame_flag(&app), serde_json::json!(true));
    assert!(note_extra_deck_window(&app, "panel-deck", false));
    assert_eq!(frame_flag(&app), serde_json::json!(false));
}

/// 云端构筑 meta 的来源注记包含设置中的 `constructedRank` / `constructedTime`，
/// 避免来源提示缺少用户所选的段位与时间切片。
/// 切片变了记忆化键也要变（否则换了段位仍发旧分片）。
#[test]
fn cloud_constructed_view_carries_the_selected_slice() {
    let dir = tempfile::tempdir().expect("临时目录");
    let app = crate::context::test_context(dir.path());
    let set = |rank: &str, time: &str| {
        let mut patch = serde_json::Map::new();
        patch.insert("cloudStatsEnabled".to_string(), serde_json::json!(true));
        patch.insert("constructedRank".to_string(), serde_json::json!(rank));
        patch.insert("constructedTime".to_string(), serde_json::json!(time));
        app.with_settings_mut(|c| c.settings.set(&patch))
            .expect("写盘");
    };
    set("legend", "past-seven");
    app.stores().with_cloud_state_mut_for_test(|st| {
        st.constructed_loaded = true;
        st.constructed_format = "standard".to_string();
    });
    let data = DataPlane::collect(&app, &app.engine().snapshot());
    let constructed = &data.cloud.value["constructed"];
    assert_eq!(constructed["rank"], serde_json::json!("legend"));
    assert_eq!(constructed["time"], serde_json::json!("past-seven"));
    set("legend-diamond", "past-three");
    let again = DataPlane::collect(&app, &app.engine().snapshot());
    assert_ne!(again.cloud.rev, data.cloud.rev, "切片变了分片要重发");
    assert_eq!(
        again.cloud.value["constructed"]["rank"],
        serde_json::json!("legend-diamond")
    );
    assert_eq!(
        again.cloud.value["constructed"]["time"],
        serde_json::json!("past-three")
    );
    let old = crate::stores::ConstructedInput {
        preferred_card_ids: vec!["OLD_DECK_CARD".into()],
        format: "standard".into(),
        hero_class: "MAGE".into(),
        ..Default::default()
    };
    app.stores().with_cloud_state_mut_for_test(|st| {
        st.constructed_input = old.clone();
        st.constructed_meta_input = Some(old.clone());
        st.constructed_deck_key = old.key();
    });
    app.stores()
        .cloud()
        .test_merge_meta(&indexmap::IndexMap::from([(
            "OLD_DECK_CARD".into(),
            hm_data::meta::MetaCardStats {
                mull_keep: Some(80.0),
                mull_keep_n: Some(800.0),
                mull_keep_reliable: Some(true),
                ..Default::default()
            },
        )]));
    let first = super::serial_frame(&app, false);
    let meta = first
        .frame
        .shards
        .iter()
        .find(|(key, _)| *key == "metaStats")
        .expect("meta 分片");
    assert!(
        meta.1.value.get("OLD_DECK_CARD").is_none(),
        "新上下文的首帧就撤下旧卡组统计"
    );
    drop(first);
    // actor 后续状态与当前要装配的帧可以不同；候选和竞技场 meta 都只能读传入的同一帧。
    let mut captured = super::EngineFrameInput::default();
    captured.snapshot.game.game_type = Some("GT_ARENA".into());
    captured.snapshot.game.my_class = Some("MAGE".into());
    captured.hs.scene = Some("DRAFT".into());
    captured.hs.mem_reader = Some(hm_contract::types::MemReaderVM {
        arena_choices: Some(vec!["HERO_01".into(), "HERO_02".into(), "HERO_03".into()]),
        ..Default::default()
    });
    let arena_data = DataPlane::collect(&app, &captured);
    assert_ne!(
        arena_data.meta.rev, again.meta.rev,
        "meta 采用捕获帧的竞技场模式 / 职业"
    );
    assert_eq!(
        arena_data.arena_offer.expect("捕获帧里的选英雄").cards[0].card_id,
        "HERO_01"
    );
}

/// 换入结论经数据面进 `hs.restoreNotice`（渲染层首帧 toast 一次）；没有就缺省。
#[test]
fn restore_notice_reaches_hs() {
    let dir = tempfile::tempdir().expect("临时目录");
    let c = ctx(dir.path());
    assert!(hs_json(&c, &DataPlane::default())
        .get("restoreNotice")
        .is_none());
    let hs = hs_json(
        &c,
        &DataPlane {
            restore_notice: Some(hm_contract::types::RestoreNoticeVM {
                kind: hm_contract::types::RestoreNoticeKind::Applied,
                files: 2,
                attempts: 0,
                error: None,
                pending_set_aside: None,
                ts: 1,
            }),
            ..DataPlane::default()
        },
    );
    assert_eq!(hs["restoreNotice"]["kind"], serde_json::json!("applied"));
    assert_eq!(hs["restoreNotice"]["files"], serde_json::json!(2));
}

/// `hs.updateSourceConfigured` 不是恒 false：`update_repo` 在 `AppContext` 上，
/// 经 [`DataPlane`] 带进锁内（早先的缺口）。
#[test]
fn update_source_configured_comes_from_the_data_plane() {
    let dir = tempfile::tempdir().expect("临时目录");
    let c = ctx(dir.path());
    let off = hs_json(&c, &DataPlane::default());
    assert_eq!(off["updateSourceConfigured"], serde_json::json!(false));
    let on = hs_json(
        &c,
        &DataPlane {
            update_source_configured: true,
            ..DataPlane::default()
        },
    );
    assert_eq!(on["updateSourceConfigured"], serde_json::json!(true));
    // 判据就是 `update::update_source_configured`（`owner/repo` 形状）
    assert!(crate::update::update_source_configured(
        "hearthmate/hearthmate"
    ));
    assert!(!crate::update::update_source_configured(""));
}

/// 并发构建时 seq 顺序必须等于构建（也即投递）顺序。
///
/// 旧口径先取 seq、再采数据面、再进锁：先取到 seq 的线程可能后构建，前端按 seq 单调
/// 合并时把**更新**的那一帧当旧帧丢掉。
#[test]
fn serial_frames_take_seq_in_build_order() {
    use std::sync::atomic::AtomicI64;
    use std::sync::{Arc, Mutex};
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = Arc::new(crate::context::test_context(dir.path()));
    let order = Arc::new(AtomicI64::new(0));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let (ctx, order, seen) = (Arc::clone(&ctx), Arc::clone(&order), Arc::clone(&seen));
            std::thread::spawn(move || {
                for _ in 0..100 {
                    let sf = super::serial_frame(&ctx, false);
                    // 仍持广播锁：这里的先后就是构建 / 投递的先后
                    let o = order.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    seen.lock().expect("锁").push((o, sf.frame.seq));
                    drop(sf);
                }
            })
        })
        .collect();
    for w in workers {
        w.join().expect("线程");
    }
    let mut seen = seen.lock().expect("锁").clone();
    seen.sort_unstable();
    let seqs: Vec<i64> = seen.iter().map(|(_, s)| *s).collect();
    assert!(
        seqs.windows(2).all(|w| w[0] < w[1]),
        "seq 与构建顺序不一致：{:?}",
        &seqs[..seqs.len().min(40)]
    );
}

/// 设置没变时 `settings` 分片复用同一个 `Arc`、版本号不变（旧实现每帧
/// `redacted()` 整份克隆 + 脱敏 + 序列化取指纹，都在 `Ctx` 锁内）；改了设置才换新版本。
#[test]
fn settings_shard_is_memoized_by_settings_revision() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut c = ctx(dir.path());
    let data = DataPlane::default();
    let shard = |f: &crate::state::StateFrame| {
        f.shards
            .iter()
            .find(|(k, _)| *k == "settings")
            .map(|(_, v)| v.clone())
            .expect("settings 分片")
    };
    let a = shard(&build_frame(&mut c, 1, &data));
    let b = shard(&build_frame(&mut c, 2, &data));
    assert_eq!(a.rev, b.rev);
    assert!(
        std::sync::Arc::ptr_eq(&a.value, &b.value),
        "设置没变：复用同一份脱敏副本"
    );
    let mut patch = serde_json::Map::new();
    patch.insert("notifyTurnFlash".to_string(), serde_json::json!(true));
    c.settings.set(&patch).expect("写盘");
    let after = shard(&build_frame(&mut c, 3, &data));
    assert_ne!(after.rev, a.rev, "改了设置：换新版本");
    assert!(!std::sync::Arc::ptr_eq(&after.value, &a.value));
    assert_eq!(after.value["notifyTurnFlash"], serde_json::json!(true));
}

/// 数据面在广播锁**内**采——拿到更大 seq 的帧不会带着更旧的数据面。
///
/// 复现：测试线程先占住广播锁；构建线程随后开始构建（旧实现此刻已把数据面采走、再去排锁）；
/// 测试线程推进 `matchesRevision` 后才放锁。旧实现那一帧的 seq 取在放锁之后，
/// 却带着推进之前的 revision（渲染层据此重拉的那一轮白跑）。
#[test]
fn serial_frame_collects_the_data_plane_under_the_broadcast_lock() {
    use std::sync::Arc;
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = Arc::new(crate::context::test_context(dir.path()));
    let before = ctx.stores().matches_revision();
    let guard = ctx.broadcaster();
    let worker = {
        let ctx = Arc::clone(&ctx);
        std::thread::spawn(move || {
            let sf = super::serial_frame(&ctx, false);
            let map = sf.frame.to_state_map();
            drop(sf);
            map["matchesRevision"].clone()
        })
    };
    // 让构建线程走到「排广播锁」那一步（旧实现此时数据面已经采完）
    std::thread::sleep(std::time::Duration::from_millis(300));
    let writer = Arc::clone(&ctx);
    std::thread::spawn(move || {
        writer.stores().with_matches(|matches| {
            matches
                .append_unique(&serde_json::json!({"ts": 1, "result": "WON"}))
                .expect("真实落库推进版本");
        })
    })
    .join()
    .expect("落库线程");
    let bumped = ctx.stores().matches_revision();
    assert!(bumped > before);
    drop(guard);
    let got = worker.join().expect("构建线程");
    assert_eq!(got, serde_json::json!(bumped), "新 seq 带旧数据面（C1-13）");
}

/// 版本号跳变之后的竞技场轮次视图重建发生在**取广播锁之前**（预热），
/// 锁内的数据面只取现成的 `Arc`——旧实现在锁内整份重建，`get-state` / `renderer-ready` 补发 /
/// 其它广播全排在后面。计数断言：选秀五抓各重建一次，其中持着广播锁的 0 次。
#[test]
fn arena_view_rebuild_happens_outside_the_broadcast_lock() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    let stores = ctx.stores();
    stores.with_arena(|a| {
        a.begin_run(
            Some("draft:1"),
            Some(hm_data::clock::system_now_ms()),
            false,
        );
    });
    stores.bump_arena_revision();
    drop(super::serial_frame(&ctx, false));
    let builds = stores.arena_runs_builds();
    assert!(builds >= 1, "首帧建过一次");
    for i in 0..5 {
        stores.with_arena(|a| a.add_pick(&format!("CARD_{i}"), "x", None));
        stores.bump_arena_revision();
        drop(super::serial_frame(&ctx, false));
    }
    assert_eq!(stores.arena_runs_builds(), builds + 5, "每抓重建一次");
    assert_eq!(
        stores.arena_runs_builds_locked(),
        0,
        "O(轮次) 的重建不得在广播锁内"
    );
}

/// 广播锁排在全部存储锁之前——持着任何存储锁再取广播锁（例如在存储方法里同步推帧），
/// debug 构建当场报反序，而不是等真撞上 `A → 广播锁 → A` 的环时整个进程挂死。
#[cfg(debug_assertions)]
#[test]
fn broadcast_lock_under_a_store_lock_panics_in_debug() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    let stores = ctx.stores();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        stores.with_quality(|_| drop(ctx.broadcaster()));
    }));
    let msg = r
        .expect_err("持 quality 再取广播锁必须报反序")
        .downcast::<String>()
        .map(|s| *s)
        .unwrap_or_default();
    assert!(
        msg.contains("broadcast") && msg.contains("quality"),
        "{msg}"
    );
    // 整条建帧路径同样拦得住（报在它碰到的第一把反序锁上）
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        stores.with_deck_lib(|_| drop(super::serial_frame(&ctx, false)));
    }));
    let msg = r
        .expect_err("持存储锁调 serial_frame 必须报反序")
        .downcast::<String>()
        .map(|s| *s)
        .unwrap_or_default();
    assert!(msg.contains("[lock-order]"), "{msg}");
    // 展开时守卫都析构了：记账复原，正序照常建帧
    drop(super::serial_frame(&ctx, false));
    // `Ctx` 是叶子：持着它取广播锁同样是反序
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ctx.with(|_| drop(ctx.broadcaster()));
    }));
    assert!(r.is_err(), "持 Ctx 取广播锁必须报反序");
}

fn hot_only_frame() -> crate::state::StateFrame {
    let serde_json::Value::Object(state) =
        serde_json::json!({ "seq": 1, "lang": "zh-CN", "game": {} })
    else {
        unreachable!()
    };
    crate::state::StateFrame::from_state_map(&state)
}

/// 一次广播每扇窗恰好收到一份热帧，且热帧只投递**一次**。
///
/// 逐窗调用全局 emit 会让 N 扇窗收到 N 份；逐窗定向但仍执行 N 次 emit 也会让
/// tauri 对每个有监听的 webview 重复 eval 载荷。因此此用例同时核对接收数与 emit 次数。
#[test]
fn dispatch_delivers_one_frame_per_window_with_a_single_emit() {
    let sets: [&[&str]; 3] = [
        &["main"],
        &["main", "overlay", "panel-deck"],
        &[
            "main",
            "overlay",
            "panel-deck",
            "panel-opp",
            "panel-bg",
            "panel-arena",
        ],
    ];
    for labels in sets {
        let app = crate::test_support::mock_app(labels);
        let got = crate::test_support::count_window_events(
            app.handle(),
            labels,
            crate::state::STATE_CHANNEL,
        );
        let mut b = Broadcaster::new();
        let emits = b.flush(&hot_only_frame(), &std::sync::Arc::from("{}"));
        let hot: Vec<_> = emits
            .iter()
            .filter(|e| e.channel == crate::state::STATE_CHANNEL)
            .collect();
        assert_eq!(hot.len(), 1, "{} 扇窗：热帧投递次数", labels.len());
        assert_eq!(hot[0].target, crate::state::EmitTarget::All);
        assert_eq!(crate::bus::dispatch(app.handle(), &emits), emits.len());
        for label in labels {
            assert_eq!(
                crate::test_support::count(&got, label),
                1,
                "{label} 收到的热帧份数"
            );
        }
    }
}

/// `renderer-ready` 的整份补发是唯一的定向投递——只有那一扇窗回调；
/// 窗口已不在时不投递。
#[test]
fn renderer_ready_replay_reaches_only_that_window() {
    let labels = ["main", "overlay", "panel-deck"];
    let app = crate::test_support::mock_app(&labels);
    let states = crate::test_support::count_window_events(
        app.handle(),
        &labels,
        crate::state::STATE_CHANNEL,
    );
    let dicts =
        crate::test_support::count_window_events(app.handle(), &labels, crate::state::I18N_CHANNEL);
    let mut b = Broadcaster::new();
    let dict: std::sync::Arc<str> = std::sync::Arc::from("{}");
    let frame = hot_only_frame();
    crate::bus::dispatch(app.handle(), &b.flush(&frame, &dict));
    crate::bus::dispatch(
        app.handle(),
        &b.on_renderer_ready("panel-deck", &frame, &dict),
    );
    for (label, want) in [("main", 1), ("overlay", 1), ("panel-deck", 2)] {
        assert_eq!(
            crate::test_support::count(&states, label),
            want,
            "{label} 热帧"
        );
        assert_eq!(
            crate::test_support::count(&dicts, label),
            want,
            "{label} 字典"
        );
    }
    assert_eq!(
        crate::bus::dispatch(app.handle(), &b.on_renderer_ready("gone", &frame, &dict)),
        0,
        "窗口不在：定向补发不投递"
    );
}

/// 订阅了状态流 Channel 的窗口经自己的 Channel 收三条流（原始字节），没订阅的窗口照旧
/// 收事件；全局事件照发一次（给回落窗口），投递条数口径不变。
#[test]
fn channel_windows_get_frames_through_their_channel_and_others_through_events() {
    use crate::test_support::{capture_channel, decode_frames};
    use hm_contract::ipc::StreamKind;
    let (app, _dir) = crate::test_support::mock_app_with_ctx(&["main", "overlay"]);
    let states = crate::test_support::count_window_events(
        app.handle(),
        &["main"],
        crate::state::STATE_CHANNEL,
    );
    let ctx = tauri::Manager::state::<crate::context::AppContext>(app.handle());
    let (overlay, got) = capture_channel();
    assert!(ctx.frame_channels().subscribe("overlay", overlay).is_none());
    let mut b = Broadcaster::new();
    let emits = b.flush(&hot_only_frame(), &std::sync::Arc::from(r#"{"k":"v"}"#));
    assert_eq!(crate::bus::dispatch(app.handle(), &emits), emits.len());
    assert_eq!(
        crate::test_support::count(&states, "main"),
        1,
        "main 走事件"
    );
    let frames = decode_frames(&got);
    let kinds: Vec<StreamKind> = frames.iter().map(|(k, _)| *k).collect();
    assert_eq!(kinds, vec![StreamKind::I18n, StreamKind::State]);
    assert_eq!(frames[0].1, serde_json::json!({ "k": "v" }));
    assert_eq!(frames[1].1["seq"], serde_json::json!(1));
    // 同一批再发一次（热帧没变）：广播器整帧跳过，Channel 也不多写
    let again = b.flush(&hot_only_frame(), &std::sync::Arc::from(r#"{"k":"v"}"#));
    assert!(again.is_empty());
    assert_eq!(crate::bus::dispatch(app.handle(), &again), 0);
    assert_eq!(decode_frames(&got).len(), 2);
}

/// `renderer-ready` 的整份补发对订阅了 Channel 的窗口只走 Channel（定向事件不再发），
/// 对没订阅的窗口走定向事件（回落路径）。
#[test]
fn renderer_ready_replay_uses_the_channel_when_subscribed_else_events() {
    use crate::test_support::{capture_channel, decode_frames};
    let labels = ["main", "overlay"];
    let (app, _dir) = crate::test_support::mock_app_with_ctx(&labels);
    let states = crate::test_support::count_window_events(
        app.handle(),
        &labels,
        crate::state::STATE_CHANNEL,
    );
    let ctx = tauri::Manager::state::<crate::context::AppContext>(app.handle());
    let (overlay, got) = capture_channel();
    ctx.frame_channels().subscribe("overlay", overlay);
    let mut b = Broadcaster::new();
    let dict: std::sync::Arc<str> = std::sync::Arc::from("{}");
    let frame = hot_only_frame();
    let replay = b.on_renderer_ready("overlay", &frame, &dict);
    assert_eq!(crate::bus::dispatch(app.handle(), &replay), replay.len());
    assert_eq!(
        decode_frames(&got).len(),
        2,
        "字典 + 热帧（无分片）进 Channel"
    );
    assert_eq!(
        crate::test_support::count(&states, "overlay"),
        0,
        "订阅了 Channel：定向事件不再发"
    );
    let replay = b.on_renderer_ready("main", &frame, &dict);
    assert_eq!(crate::bus::dispatch(app.handle(), &replay), replay.len());
    assert_eq!(
        crate::test_support::count(&states, "main"),
        1,
        "回落：走定向事件"
    );
    assert_eq!(
        decode_frames(&got).len(),
        2,
        "别的窗口的补发不进 overlay 的 Channel"
    );
}

/// 窗口已不在 / 写失败的订阅在投递时摘掉，之后不再往死 Channel 写；关窗 / 页面重载经
/// `forget_frame_channel` 摘掉。
#[test]
fn dead_channels_are_dropped_and_forget_removes_the_subscription() {
    use crate::test_support::{capture_channel, failing_channel};
    let (app, _dir) = crate::test_support::mock_app_with_ctx(&["main", "overlay"]);
    let ctx = tauri::Manager::state::<crate::context::AppContext>(app.handle());
    let (gone, got_gone) = capture_channel();
    let (dead, dead_calls) = failing_channel();
    let (main, _got_main) = capture_channel();
    ctx.frame_channels().subscribe("panel-deck", gone); // 窗口不存在
    ctx.frame_channels().subscribe("overlay", dead); // 写失败
    ctx.frame_channels().subscribe("main", main);
    let mut b = Broadcaster::new();
    let emits = b.flush(&hot_only_frame(), &std::sync::Arc::from("{}"));
    crate::bus::dispatch(app.handle(), &emits);
    assert!(
        got_gone.lock().expect("抓包").is_empty(),
        "窗口不在：一条不写"
    );
    assert!(!ctx.frame_channels().contains("panel-deck"));
    assert!(!ctx.frame_channels().contains("overlay"), "写失败即摘掉");
    let calls = dead_calls.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(calls, 1);
    let mut next = hot_only_frame();
    next.hot_key ^= 1; // 内容「变了」：广播器再发一帧
    crate::bus::dispatch(app.handle(), &b.flush(&next, &std::sync::Arc::from("{}")));
    assert_eq!(
        dead_calls.load(std::sync::atomic::Ordering::SeqCst),
        calls,
        "摘掉之后不再写"
    );
    assert!(ctx.frame_channels().contains("main"));
    crate::bus::forget_frame_channel(app.handle(), "main");
    assert!(
        !ctx.frame_channels().contains("main"),
        "关窗 / 重载摘掉订阅"
    );
    crate::bus::forget_frame_channel(app.handle(), "main"); // 没有订阅：什么也不做
}

/// 订阅表带秩（`frame_channels`，存储锁之后、`Ctx` 之前）——投递时持广播锁取它是正序；
/// `Ctx` 锁内碰它 debug 构建当场报反序。
#[cfg(debug_assertions)]
#[test]
fn frame_channel_table_is_ranked_after_broadcast_and_before_ctx() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    {
        let _b = ctx.broadcaster();
        assert!(
            !ctx.frame_channels().contains("main"),
            "广播锁 → 订阅表：正序"
        );
    }
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ctx.with(|_| drop(ctx.frame_channels()));
    }));
    let msg = r
        .expect_err("持 Ctx 取订阅表必须报反序")
        .downcast::<String>()
        .map(|s| *s)
        .unwrap_or_default();
    assert!(
        msg.contains("frame_channels") && msg.contains("ctx"),
        "{msg}"
    );
    // 展开时守卫都析构了：记账复原
    drop(ctx.frame_channels());
}

#[test]
fn os_locale_prefers_the_platform_locale() {
    // Windows 上 LANG / LC_ALL 通常不存在，必须以系统 API 给的 locale 为准
    let no_env = |_: &str| None;
    assert_eq!(pick_os_locale(Some("zh-CN".into()), no_env), "zh-CN");
    assert_eq!(
        hm_domain::settings_rules::default_lang_for_locale(&pick_os_locale(
            Some("zh-CN".into()),
            no_env
        )),
        "zh-CN"
    );
    // 平台给空串 / 没有 → 退回环境变量（Linux 现状）→ 再退 en-US
    let env = |k: &str| (k == "LANG").then(|| "zh_CN.UTF-8".to_string());
    assert_eq!(pick_os_locale(Some(String::new()), env), "zh_CN.UTF-8");
    assert_eq!(pick_os_locale(None, env), "zh_CN.UTF-8");
    assert_eq!(pick_os_locale(None, no_env), "en-US");
    // 环境变量优先级不变：LC_ALL > LC_MESSAGES > LANG
    let all = |k: &str| match k {
        "LC_ALL" => Some("en_GB.UTF-8".to_string()),
        "LANG" => Some("zh_CN.UTF-8".to_string()),
        _ => None,
    };
    assert_eq!(pick_os_locale(None, all), "en_GB.UTF-8");
}

#[test]
fn os_locale_is_never_empty() {
    assert!(!os_locale().is_empty());
}

/// 全新安装按系统 locale 落一次语言；已有设置文件时一个字节都不改。
///
/// `SettingsStore::load` 会铺上非空默认 lang，不能以 lang 是否为空判断全新安装。
/// 这里直接测试 `apply_fresh_install_lang` 按设置文件是否原已存在决定是否写入系统语言。
#[test]
fn fresh_install_lang_follows_os_locale_existing_file_untouched() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("settings.json");

    // 全新安装（文件还不存在）：en-US 系统 locale → lang 落地为 en-US
    let mut fresh = SettingsStore::load(
        file.clone(),
        Box::new(FileStore::in_dir(dir.path())),
        1_700_000_000_000,
    );
    assert!(fresh.fresh(), "settings.json 加载前不存在，必须是 fresh");
    apply_fresh_install_lang(&mut fresh, "en-US");
    assert_eq!(fresh.text("lang"), "en-US");

    // 上一步已经把结果落盘；同一个文件再 load 一次就不是全新安装了，不该再被改写
    let mut existing = SettingsStore::load(
        file,
        Box::new(FileStore::in_dir(dir.path())),
        1_700_000_000_001,
    );
    assert!(!existing.fresh(), "文件已存在，不该再被当成全新安装");
    apply_fresh_install_lang(&mut existing, "zh-CN");
    assert_eq!(
        existing.text("lang"),
        "en-US",
        "已有设置文件时，系统 locale 再怎么变都不该覆盖用户已保存的语言"
    );
}

#[test]
fn r12_p4_arena_mulligan_omits_personal_pill_and_clamps_to_community() {
    use hm_contract::types::{AppState, CardLiteVM, DeckVM, MetaStatEntry};
    use hm_core::overlay_stage::ArenaMulliganStageStat;

    let hand = vec![
        CardLiteVM {
            card_id: "CS2_029".into(),
            name: "火球术".into(),
            cost: 4,
            pos: Some(1),
            ..CardLiteVM::default()
        },
        CardLiteVM {
            card_id: "CS2_023".into(),
            name: "奥术智慧".into(),
            cost: 3,
            pos: Some(2),
            ..CardLiteVM::default()
        },
        CardLiteVM {
            card_id: "CS2_033".into(),
            name: "水元素".into(),
            cost: 4,
            pos: Some(3),
            ..CardLiteVM::default()
        },
    ];
    let mut arena_stats = indexmap::IndexMap::new();
    arena_stats.insert(
        "CS2_029".into(),
        ArenaMulliganStageStat {
            entry: MetaStatEntry {
                mull_keep: Some(64.0),
                mull_keep_n: Some(1500),
                mull_wr: Some(58.0),
                ..MetaStatEntry::default()
            },
            source: hm_contract::presentation::UiText::raw("arena"),
            baseline: Some((52.0, 20000)),
        },
    );
    let data = DataPlane {
        arena_mulligan: Some(arena_stats),
        ..DataPlane::default()
    };
    let mut snapshot = AppState {
        deck: Some(DeckVM {
            mulligan_hand: Some(hand),
            ..DeckVM::default()
        }),
        overlay: Some(hm_contract::overlay::OverlayVM::default()),
        ..AppState::default()
    };
    snapshot.game.game_type = Some("GT_ARENA".into());
    snapshot.overlay.as_mut().unwrap().panels.mulligan_stage = true;
    // 即便构筑遗留了 mulliganDataSource = "personal"，竞技场也必须钳回社区并隐藏来源胶囊
    let settings = serde_json::json!({ "mulliganDataSource": "personal" });
    super::frame::attach_mulligan_stage(&mut snapshot, None, &settings, &data);
    let stage = snapshot.overlay.unwrap().mulligan.expect("arena mulligan");
    assert!(
        !stage
            .filters
            .iter()
            .any(|p| p.setting_key == "mulliganDataSource"),
        "竞技场留牌顶栏不得暴露个人数据来源胶囊：{:?}",
        stage.filters
    );
    assert_eq!(stage.cards[0].keep_pct, Some(64.0));
}

#[test]
fn r14_d4_01_arena_mulligan_data_plane_collects_from_linger_hand_and_unbound_deck() {
    use hm_contract::types::{CardLiteVM, DeckVM, GameVM, HsVM};
    use hm_data::cloud::parse::{parse_arena_card_stats, parse_arena_class_stats};
    use serde_json::json;
    use std::sync::Arc;
    let dir = tempfile::tempdir().expect("临时目录");
    let app = crate::context::test_context(dir.path());
    let mage_cards = Arc::new(parse_arena_card_stats(
        &json!({"stats": [{
            "cardId": "CS2_029",
            "stats": {
                "drawnBeforeMulligan": 800,
                "keptInMulligan": 544,
                "inHandAfterMulligan": 800,
                "inHandAfterMulliganThenWin": 488
            }
        }]}),
        None,
    ));
    let mage_baseline = Arc::new(parse_arena_class_stats(&json!({"stats": [{
        "playerClass": "mage",
        "totalGames": 10000,
        "totalsWins": 5100,
        "matchups": []
    }]})));
    app.stores().with_cloud_state_mut_for_test(|st| {
        st.arena_by_class_normal.insert("mage".into(), mage_cards);
        st.arena_class_normal = Some(mage_baseline);
        st.arena_class_normal_time = "last-patch".into();
        st.arena_class_time_slice = "last-patch".into();
    });
    let hand = vec![
        CardLiteVM {
            card_id: "CS2_029".into(),
            name: "火球术".into(),
            cost: 4,
            pos: Some(1),
            ..CardLiteVM::default()
        },
        CardLiteVM {
            card_id: "CS2_023".into(),
            name: "奥术智慧".into(),
            cost: 3,
            pos: Some(2),
            ..CardLiteVM::default()
        },
        CardLiteVM {
            card_id: "CS2_033".into(),
            name: "水元素".into(),
            cost: 4,
            pos: Some(3),
            ..CardLiteVM::default()
        },
    ];
    // 1. 竞技场 Turn 2+ persist 模式：deck.mulligan_hand 已为 None，但 engine.mulligan_linger_hand 存在
    let engine_t2 = super::EngineFrameInput {
        snapshot: hm_contract::types::AppState {
            game: GameVM {
                in_game: true,
                turn: 3,
                during_mulligan: Some(false),
                game_type: Some("GT_ARENA".into()),
                my_class: Some("MAGE".into()),
                ..GameVM::default()
            },
            deck: Some(DeckVM {
                mulligan_hand: None,
                ..DeckVM::default()
            }),
            hs: HsVM::default(),
            ..hm_contract::types::AppState::default()
        },
        mulligan_linger_hand: Some(hand.clone()),
        ..super::EngineFrameInput::default()
    };
    let data_t2 = DataPlane::collect(&app, &engine_t2);
    assert!(
        data_t2
            .arena_mulligan
            .as_ref()
            .is_some_and(|m| m.contains_key("CS2_029")),
        "竞技场 Turn 2+ persist 必须经 mulligan_linger_hand 查到 arena_mulligan，而非落空报 mullMissArenaCloud"
    );

    // 2. 竞技场未绑卡组（deck == None）但已有起手驻留快照
    let engine_unbound = super::EngineFrameInput {
        snapshot: hm_contract::types::AppState {
            game: GameVM {
                in_game: true,
                turn: 1,
                during_mulligan: Some(false),
                game_type: Some("GT_ARENA".into()),
                my_class: Some("MAGE".into()),
                ..GameVM::default()
            },
            deck: None,
            ..hm_contract::types::AppState::default()
        },
        mulligan_linger_hand: Some(hand),
        ..super::EngineFrameInput::default()
    };
    let data_unbound = DataPlane::collect(&app, &engine_unbound);
    assert!(
        data_unbound
            .arena_mulligan
            .as_ref()
            .is_some_and(|m| m.contains_key("CS2_029")),
        "竞技场未绑卡组时也必须能收集 arena_mulligan"
    );
}
include!("app/h160_replay_export.rs");
