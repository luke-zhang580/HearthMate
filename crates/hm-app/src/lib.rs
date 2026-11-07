//! # hm-app
//!
//! HearthMate 的 Tauri v2 壳：窗口 / 悬浮层 / 托盘 / 热键 / 自启 / 剪贴板 / 设置 /
//! IPC 命令 / 状态广播 / 日志 / 诊断 / 集成 / 更新检查。
//!
//! 本 crate 承担原 `archive/electron-ts:src/main/**` 里与 Electron 绑定的那一半（规格 §3 末四行），
//! 并且是唯一允许出现 Win32 `unsafe` 调用的地方（另一处是 hm-memory 的 FFI）。
//!
//! # 模块地图（TS → Rust）
//!
//! | TS | Rust | 说明 |
//! | --- | --- | --- |
//! | `main.ts` | [`app`] | 启动顺序 / 状态装配 / 广播 / 退出清理 |
//! | `mainContext.ts` | [`context`] | `AppContext`、`Ctx`（设置 / 字典 / 壳层字段）、i18n |
//! | `mainWindows.ts` + `windowBounds.ts` | [`windows`] | 主窗 / 悬浮层 / 四个独立面板 |
//! | `overlayPolicy.ts` | [`hm_domain::policy`] + [`policy`] + [`overlay`] | 纯判定 / 原始跟窗快照换算 / 作用到窗口 |
//! | `mainShell.ts` | [`tray`] + [`hotkeys`] + [`clipboard`] + [`update`] | 托盘 / 热键 / 剪贴板 / 更新检查 |
//! | `mainIpc.ts` + `mainIpcHandlers.ts` + `ipcSchema.ts` | [`ipc`] | 全部命令（清单单源 `ipc/commands.rs`）、ACL、校验、返回形状 |
//! | `stateShards.ts` | [`state`] | 分片与广播 |
//! | `settings*.ts` + `shared/settingsMeta.ts` | [`settings`] | schema / 迁移 / 密钥 / 合并写 |
//! | `logFile.ts` | [`logging`] + [`diagnostics`] | 滚动日志 + 诊断包 |
//! | `hsPath.ts` | [`hs_path`] | 安装目录探测与进程判定 |
//! | `hs/logConfig.ts` | [`log_config`] | `log.config` 自检 |
//! | `hs/logWatcher.ts`（IO 部分） | [`watcher`] | 目录轮询与四文件 tail |
//! | `memoryReader.ts` | [`memory`] | 侧车进程 → 进程内跟窗线程 + 内存读取线程 |
//! | `mainBoot/bootTracker.ts` + `tracker.ts` 的宿主侧 | [`engine`] | `hm_core::tracker::Tracker` + 四个解析器的装配 |
//! | （新增，S5 / D-3） | [`engine_host`] | 引擎宿主：单写者的引擎槽 + 发布快照（FrameHub），引擎不在 `Ctx` 锁里 |
//! | `trayIcon.ts` | [`tray`] | 自绘图标（RGBA，不必编码 PNG） |
//! | `smokeArgs.ts` | [`smoke`] | `--smoke` 自检 |
//! | `cardArtCache.ts`（协议侧） | [`card_art`] | `card-art:` 自定义协议接线 |
//! | `mainBoot/{bootStores,bootStats,bootArena}.ts` + `mainCloud.ts` | [`stores`] | 数据层装配与编排 |
//! | `obs.ts` / `twitchBot.ts` / `httpOverlay.ts` | [`integrations`] | 三个集成 |
//!
//! # 注入件与占位点
//!
//! 数据层、引擎与规则 / 战棋接缝都已接上：数据层住在 [`stores::Stores`]（挂在
//! `AppContext` 的锁外），对局追踪器是 [`engine::Engine`]（住在 [`engine_host::EngineHost`]，
//! 同样在 `Ctx` 锁外，S5），两者的接线全在 [`drain::drain_engine`]。原占位的去向见下文「原占位的去向」。
//!
//! ## 已落地
//!
//! | 位置 | 实现 |
//! | --- | --- |
//! | [`engine_host::EngineHost`] 里的 [`engine::Engine`] | `hm_core::tracker::Tracker` + `PowerLogParser` / `DecksLogParser` / `ArenaLogParser` / `LoadingScreenParser` |
//! | [`watcher::TailState::read_new`] | `hm_core::log::tail::CatchupLineSplitter`；归并走 `merge_lines_by_time` / `interleave_decks_into_batches`，冷启动走 `locate_power_catchup_start_with`（按块回调推进）+ `plan_chunks` |
//! | [`app::serial_frame`] 的对局态（引擎锁内 [`app::EngineFrameInput::collect`]） | [`engine::Engine::state_snapshot`]（`game`/`deck`/`opp`/`secrets`/`grave`/`board`/`counters`/`effects`/`discover`/`session`/`bg`/`bgPool`） |
//! | [`app::serial_frame`] 的数据面（两把锁外 [`app::compose_frame`] 叠加） | [`app::DataPlane`]（cardsDb / cloud / metaStats 三片 / 两个 revision / hs 的竞技场与落库队列字段） |
//! | [`app::maybe_flash_turn`] 的 `my_turn` | [`engine::Engine::my_turn`] |
//! | [`memory`] 的内存读取那一半 | [`memory::spawn_memory_reader`]：`hm_memory::runner::App` 进程内线程 → [`engine::frame_to_mem_reader`] |
//! | [`ipc::deck`] 的七条 | `hm_core::deckstring` + `hm_data::cards::analysis` |
//! | [`ipc::deck`] 的卡组库五条 | `hm_data::decklib::DeckLibrary` |
//! | [`ipc::cards`] 的六条 | `hm_data::cards::CardsDb`（刷新 / 详情 / 搜索 / 英雄 dbf / 卡组统计） |
//! | [`ipc::cards::toggle_secret`] | `hm_core::tracker::Tracker::toggle_secret` |
//! | [`ipc::data`] 的十四条 | 战绩分页 / 汇总 / 备注、竞技场轮次、CSV / 备份 / 恢复 / 清除 / 分享图 / 回放 |
//! | [`ipc::shell`] 的皮肤两条 | 底图复制到 `userData/skins/current` 并回 `file://` |
//! | [`ipc::shell::get_http_overlay_url`] / [`ipc::shell::rotate_http_overlay_token`] | [`integrations::host`] |
//! | [`ipc::core::SideEffect`] 的六条 | [`integrations::host::sync`] / [`stores`] |
//! | [`ipc::cards::card_art_protocol`] | 异步协议：磁盘命中即字节，未命中排后台回源（单飞 + 有界线程）并回 404 |
//! | [`update::JsonFetcher`] | [`update::NetFetcher`]（`hm_data::net` 受限 fetch） |
//! | [`overlay::overlay_should_show`] 的 `arena_drafting` | [`engine::Engine::arena_has_draft_choices`] |
//! | 引擎 → 存储的落库链 | [`drain::drain_engine`]：战绩 / 竞技场事件 / 开局码 / 内存牌集 / 今日战绩切片 |
//! | `Tracker::rules` / `bg_ops` / `decks` / `deckstring` / `on_power_reset` / `archetypes` | 真实现，逐项见 [`engine`] 模块头「注入件装配」 |
//!
//! ## 原占位的去向（2026-09-22 核对，TD-14）
//!
//! 早先列在这里的四项占位均已落地，本节不再有未接的占位：
//!
//! | 原占位 | 现在 |
//! | --- | --- |
//! | `bg` 的云端英雄场均 / 前四、对手 MMR | `app::attach_store_lookups` 从 [`stores::StoreLookups`] 叠加（`hm_data::cloud` 战棋切片 + 排行榜） |
//! | `deck.record` / `opp.history` / `discover` 的 meta 胜率 | 同上（战绩库的卡组 W-L、重逢战绩、`discover_wr_of`） |
//! | [`ipc::shell`] 的 `validateSkin` 语义校验 | WASM 批 3 起宿主同校验：皮肤引擎下沉为 `hm_contract::skin`，`skin-import` / `set-setting` 的 `skinAdvancedJson` 都过 [`skin_vm`] 的写入闸（渲染层导入后仍 `validateAdvanced(true)` 给出具体原因） |
//! | [`ipc::shell::open_logs_dir`] | 已走 `tauri-plugin-opener`（Rust 侧调用，前端 capability 不下发 opener 权限，EN-08） |
//!
//! `engine.rs` 里的「叠加点」注释标的是**数据面叠加位置**（引擎只出对局态，数据面在
//! `attach_store_lookups` 里补），不是未接的占位。
//!
//! # 平台与「待真机复验」清单
//!
//! Win32 调用一律在 `#[cfg(windows)]` 后面并提供非 Windows 占位（返回「不可用」或安全
//! no-op，而非 panic）。`unsafe` 只用于边界很窄的 Win32 调用，前置条件逐条写在调用点。
//!
//! 本机无 Windows / 炉石 / 显示器，以下几项**只在 Linux + Xvfb 上验证过「不崩」**，
//! 行为要在真机上复验：
//!
//! 1. **穿透**：`set_ignore_cursor_events` 对 `WS_EX_LAYERED` 透明窗的实际效果；
//!    `GetCursorPos` 是物理像素，命中测试按窗口 `scale_factor` 换算，混合 DPI 多显示器待核。
//! 2. **跟窗**：`hm_memory::WindowTracker` 的采样在真机上的开销与 DPI 换算；
//!    独占全屏（`HsWindowMode::Fullscreen`）下置顶窗画不上去，状态页要提示改无边框（O4）。
//! 3. **置顶层级**：Electron 有 `screen-saver` 档，Tauri 只有布尔量
//!    （[`hm_domain::policy::OVERLAY_ALWAYS_ON_TOP`]）；盖不盖得住炉石待核。
//! 4. **任务栏闪烁**：[`app::maybe_flash_turn`] 已接 Win32 `FlashWindowEx`，真实任务栏行为待核。
//! 5. **托盘**：图标在 Windows 各 DPI 档（16/20/24/32）下的清晰度；双击展开主窗。
//! 6. **热键**：七个加速键在被别的程序占用时的失败码与提示。
//! 7. **密钥**：`keyring` 走 Windows 凭据管理器的读写（[`secrets::SecretStore`]）；设置里的 `keyring:v1:` 占位
//!    在凭据管理器里查不到、或读凭据管理器失败时，状态页分别给 `status.*SecretIssue.missing` / `.backendError`
//!    两种提示，要在真机上确认文案与重填流程。
//! 8. **自启**：Windows 上安装版与便携版都经 winreg 写当前用户 Run 项（带引号的 exe，
//!    便携版取 `PORTABLE_EXECUTABLE_FILE`，E1-07），并处理任务管理器的 StartupApproved；
//!    `tauri-plugin-autostart` 只剩非 Windows 开发宿主在用。真实注册表行为待核。
//! 9. **安装目录探测**：`product.db` 扫描与 125 条候选在真机上的命中与耗时。
//! 10. **`log.config`**：`%LOCALAPPDATA%` 下的读改写与炉石退出时回写的竞争。

#![deny(missing_debug_implementations)]

pub mod app;
pub mod arena_mem_deck;
/// 阻塞池凭证（IR2-J-08 / IR2-J-11）：托盘开关、热键动作、进程探测的文件 IO 只在 `spawn_blocking` 里调得到。
pub mod blocking;
pub mod bus;
pub mod card_art;
pub mod clipboard;
pub mod context;
pub mod deck_switch;
pub mod diagnostics;
pub mod drain;
pub mod engine;
/// 引擎宿主（S5 / D-3）：`Engine` 移出 `Ctx`，单写者 + 发布快照（FrameHub）。
pub mod engine_host;
pub mod engine_persist;
pub mod engine_timers;
pub mod hotkeys;
pub mod hs_path;
/// 集成共享错误类型（OBS / Twitch / HTTP 覆盖页 / 密钥库，WP-2C P3-4 自 `integrations` 拆出的 L0 叶子）。
pub mod integration_error;
pub mod ipc;
/// 毒行跳过（外审 C5）：同一行让解析器连续 panic 3 次即跳过，不再无限次整段重放。
pub mod line_guard;
/// 存储层锁序的调试期断言（A2-04 = C1-02）：`Stores` 的锁与 `AppContext` / 引擎宿主上的设置闸、广播锁、订阅表、`Ctx`、FrameHub（IR2-A-08）各有一个秩（逐一见 [`lock_order::LockRank`]），反序取锁在 debug 构建里直接 panic。
pub mod lock_order;
pub mod log_config;
pub mod logging;
pub mod memory;
/// 首启引导开关走真实 `SettingsStore` 落盘的用例；首启引导 VM 与模式补丁本体在 `hm_domain::onboarding` /
/// `hm_domain::ui_mode`。
#[cfg(test)]
mod onboarding;
pub mod overlay;
pub mod paths;
pub mod policy;
pub mod renderer_log_gate;
/// `get-match-replay` 的请求闸（审阅 A07）：同键合并、全局限并发、无人等待不开工；挂在 `AppContext` 上的叶子模块。
pub mod replay_gate;
/// 整应用重启的兜底（wp18 S-1）：退出清理逐步记账、发起重启后的看门狗、看门狗拉起的新进程先等旧进程退出。
pub mod restart_guard;
pub mod secrets;
pub mod settings;
pub mod settings_state;
pub mod shutdown_stage;
pub mod skin_presets;
/// 宿主皮肤 VM（`AppState.skin` 低频分片，WASM 批 3，M-08）与 `set-setting` / `skin-import` 的皮肤校验闸；
/// 引擎本体在 `hm_contract::skin`。
pub mod skin_vm;
pub mod smoke;
pub mod state;
/// 状态页深链锚点用例（要读 hm-ui 源码目录，hm-domain 不许读文件）；状态页 VM 本体在 `hm_domain::status_page`。
#[cfg(test)]
mod status_page;
pub mod store_tasks;
/// 数据层装配与编排：卡库 / 战绩 / 竞技场 / 卡组库 / 品质 / 云统计 / 卡图缓存，
/// 以及给引擎的落库链与竞技场事件入口。本体在 `src/stores.rs`。
pub mod stores;
/// 常驻循环的 panic 隔离与退避重启（AR-05）。
pub mod supervise;
/// 代理「跟随系统」（IR2-D-02）：Windows 上按 WinHTTP 解析 PAC / WPAD、逐地址取代理；诊断摘要 `proxyRoute`。
pub mod system_proxy;
/// 进程级 rustls 加密实现（IR2-J-07）：`run()` 在一切出网之前统一安装。
pub mod tls;
pub mod tray;
pub mod update;
pub mod watcher;
pub mod window_handles;
pub mod windows;

/// 测试夹具：MockRuntime 应用 + 按窗口计数的事件监听（AR-04 定向投递回归）、
/// 闸门 HTTP 桩（WP-3A 的锁外出网回归）。
#[cfg(test)]
pub(crate) mod test_support;

/// 编排层接线测试（C1-09 / A2-17）：MockRuntime + 真上下文 / 真引擎 / 真存储驱动生产的编排函数。
#[cfg(test)]
mod wiring_tests;

/// OBS / Twitch / HTTP 覆盖页 / 主播模式脱敏 / 密钥存储（`obs` / `twitchBot` /
/// `httpOverlay` / `streamerMode` / `mainIntegrations` 的密钥段）。本体在 `src/integrations/`；
/// 壳侧接线点在 [`crate::ipc::core::SideEffect`]（`SyncObs` / `SyncTwitch` / `SyncHttpOverlay`）与
/// [`crate::ipc::shell`]（`get-http-overlay-url` / `rotate-http-overlay-token`）已接通。
pub mod integrations;

/// 组装并运行 Tauri 应用。
///
/// 日志与 panic hook 在最前面装（EN-07，不依赖 `AppHandle`）：release 包没有 stderr，
/// 插件初始化 panic 与 `Builder::build` 失败（WebView2 缺失、窗口创建失败）此前都不落盘。
/// `build` 失败时写日志、在 Windows 上弹原生错误框，然后以退出码 1 结束。
pub fn run() {
    // 最先：关掉「驱动器中没有磁盘」之类的系统模态框（IR2-J-08），之后的任何文件探测都不会弹框
    suppress_critical_error_dialogs();
    // 重启看门狗拉起的新进程（wp18 S-1）：先等旧进程退出（单实例互斥量随之释放），再碰日志与 userData
    let restart_wait = restart_guard::wait_for_previous_instance();
    let argv: Vec<String> = std::env::args().collect();
    let smoke = smoke::is_smoke(&argv);
    let smoke_result = smoke::parse_smoke_result_file(&argv);
    let smoke_hold = match smoke::parse_smoke_hold(&argv) {
        Ok(hold) => hold,
        Err(error) => {
            let detail = format!("smoke-hold: {error}");
            eprintln!("[smoke] {detail}");
            std::process::exit(smoke::finish(smoke_result.as_deref(), false, Some(&detail)));
        }
    };
    // 冒烟隔离 userData（CR-55，TS main.ts 的 smoke 段）：必须在日志初始化与任何读 userData 之前
    let smoke_user_data = if smoke {
        match isolate_smoke_user_data() {
            Ok(data) => Some(data),
            Err(error) => {
                let detail = format!("user-data-isolation: {error}");
                eprintln!("[smoke] {detail}");
                std::process::exit(smoke::finish(smoke_result.as_deref(), false, Some(&detail)));
            }
        }
    } else {
        None
    };
    let logger = logging::init_logging_once(Some(paths::early_logs_dir()));
    if logger.is_none() {
        eprintln!("[boot] 文件日志不可用，只有 stderr");
    }
    if let Some(note) = restart_wait {
        tracing::warn!("[boot] {note}");
    }
    // IR2-J-07：进程级 rustls 加密实现在任何出网 / wss 之前统一装好（旧实现首连 wss 才懒装 ring，
    // 此后重建的 reqwest 客户端随之换栈）。日志之后装，好把结果记下来
    tracing::info!(
        "[boot] TLS 加密实现：{}",
        tls::install_process_crypto_provider()
    );
    // EN-07 / E1-11：WebView2 运行时预检（真机：`WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` 指到不存在的目录）。
    // tauri-runtime-wry 建窗时用同一个 `GetAvailableCoreWebView2BrowserVersionString`（同样认该环境变量 / 注册表覆盖）
    // 查，查不到就弹它自带的英文框「Could not find the WebView2 Runtime.」，关框后在事件循环 Ready 里 panic——
    // 日志没有原因，进程也不一定退出。这里在建应用之前先查：查不到就写日志、弹本应用的双语原生框、以退出码 1 退出
    #[cfg(windows)]
    {
        match tauri::webview_version() {
            Ok(version) => tracing::info!("[boot] WebView2 运行时：{version}"),
            Err(e) => {
                let folder = std::env::var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER").ok();
                report_startup_failure(&webview2_missing_detail(&e.to_string(), folder.as_deref()));
                std::process::exit(1);
            }
        }
    }
    // 宿主自发设置写（Twitch 落令牌，`context::write_host_settings`）的副作用执行器在命令面：根在任何写设置之前
    // 挂上（WP-2C W4 / P4-3：integrations 不再向上引用 ipc；进程级，重复注册是空操作）
    context::register_host_settings_effects(ipc::core::host_settings_effects);
    // EN-06：冒烟判定要知道哪些窗口的页面真的跑到了 `renderer-ready`
    let smoke_probe = smoke::SmokeProbe::default();

    let mut builder = tauri::Builder::default();

    // 单实例必须最先注册（第二个实例启动时由它把参数转交给已有实例后立刻退出）
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            // 第二个实例：把主窗拉到前台（Electron 版 second-instance 同语义）；本进程正在退出时
            // 改为收尾完重启一次（IR2-J-13，见 app::on_second_instance）
            supervise::guard_main("单实例回调", || app::on_second_instance(app));
        }));
    }

    let built = builder
        .register_asynchronous_uri_scheme_protocol(card_art::SCHEME, ipc::cards::card_art_protocol)
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .app_name(app::AUTOSTART_ENTRY_NAME)
                .build(),
        )
        .invoke_handler({
            // 冒烟时在分发前记下就绪信号（只读命令名与窗口 label，不改命令本身）
            let dispatch = ipc::handler();
            let probe = smoke_probe.clone();
            move |invoke| {
                if smoke {
                    probe.note_invoke(
                        invoke.message.command(),
                        invoke.message.webview_ref().label(),
                    );
                }
                // A2-09：这里在主线程上按 invoke 到达顺序执行——设置类命令在此领到达序，
                // 命令体（阻塞线程池里、起跑顺序不定）凭指纹认领，同键的旧值不会后落盘
                ipc::core::note_settings_invoke(&invoke.message);
                dispatch(invoke)
            }
        })
        // 页面开始（重新）加载（F5 / 渲染进程崩溃后的 reload；WebView2 的 ContentLoading 先于新页面任何
        // 脚本）：摘掉这扇窗旧页面的状态流 Channel，新页面自己重新订阅（w0-channel）
        .on_page_load({
            let probe = smoke_probe.clone();
            move |webview, payload| {
                if payload.event() == tauri::webview::PageLoadEvent::Started {
                    supervise::guard_main("页面加载", || {
                        if smoke {
                            probe.note_navigation_start(webview.label());
                        }
                        bus::forget_frame_channel(
                            tauri::Manager::app_handle(webview),
                            webview.label(),
                        );
                    });
                }
            }
        })
        // 事件循环主线程上的入口一律经 guard_main 兜住 panic（IR2-J-10：tao 会把回调 panic 攒到
        // 事件循环退出时 resume_unwind，整个进程随之退出）
        .on_menu_event(|app, event| {
            supervise::guard_main("托盘菜单", || {
                tray::on_menu_event(app, event.id().as_ref())
            });
        })
        .setup(move |tauri_app| {
            app::boot(&tauri_app.handle().clone(), smoke);
            if smoke {
                spawn_smoke_exit(
                    tauri_app.handle().clone(),
                    smoke_result.clone(),
                    smoke_probe.clone(),
                    smoke_hold,
                );
            }
            Ok(())
        })
        .build(tauri::generate_context!());
    let tauri_app = match built {
        Ok(app) => app,
        Err(e) => {
            report_startup_failure(&e.to_string());
            std::process::exit(1);
        }
    };
    tauri_app.run(move |app, event| match event {
        // 事件循环已经跑起来：这时才建悬浮层 / 独立面板并起常驻服务（见 app::boot_runtime）
        tauri::RunEvent::Ready => {
            supervise::guard_main("RunEvent::Ready", || app::boot_runtime(app));
        }
        tauri::RunEvent::ExitRequested { code, api, .. } => {
            supervise::guard_main("RunEvent::ExitRequested", || {
                app::on_exit_requested(app, code, &api);
            });
        }
        tauri::RunEvent::Exit => {
            // Windows 关机 / 注销也走这里（外部审阅 C7）：tao 的线程事件窗收到 `WM_ENDSESSION`（wParam 为真）时
            // 同步派发 LoopDestroyed → `RunEvent::Exit`，返回后系统才结束进程（`ExitRequested` 不经过）。
            // 清理只跑一次（`claim_shutdown` 闸门），托盘退出、等 OBS 收尾途中被关机也不会跑两遍
            supervise::guard_main("RunEvent::Exit", || app::shutdown(app));
            #[cfg(windows)]
            supervise::guard_main("RunEvent::Exit WebView 收尾", || {
                windows::close_webviews_on_exit(app);
            });
            // 冒烟的临时 userData 在清理（含关日志文件）之后删；失败不覆盖冒烟结果
            if let Some((dir, parent)) = &smoke_user_data {
                if !smoke::remove_smoke_user_data_dir(dir, parent) {
                    eprintln!("[smoke] 临时 userData 未删净：{}", dir.display());
                }
            }
            // 退出途中又被双击启动（IR2-J-13）：第二实例已转交参数并退出，这里收尾完重启一次。
            // 单实例插件的 Exit 处理先于本回调执行（互斥量已释放），重启出来的进程是新的第一实例
            if app::restart_after_exit_requested(app) {
                tauri::process::restart(&tauri::Manager::env(app));
            }
        }
        _ => {}
    });
}

/// 进程错误模式（IR2-J-08）：`SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX`。
///
/// 安装目录探测、日志目录轮询会对不存在 / 无介质的盘符调 `exists`；未设这两位时空读卡器、无盘光驱
/// 会弹系统模态框「驱动器中没有磁盘」（Node 主进程里 libuv 初始化时替 Electron 版设过，Rust 版要自己设）。
#[cfg(windows)]
fn suppress_critical_error_dialogs() {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOOPENFILEERRORBOX,
    };
    // SAFETY: SetErrorMode 只改本进程的错误模式标志位，没有指针参数、没有前置条件；返回值是旧模式。
    let _previous = unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX) };
}

/// 非 Windows 没有这类系统弹框。
#[cfg(not(windows))]
fn suppress_critical_error_dialogs() {}

/// `--smoke`：在 `HEARTHMATE_SMOKE_USER_DATA`（缺省系统临时目录）下新建独占的临时 userData，
/// 设为进程级覆盖。返回 `(临时目录, 父目录)` 供退出时删除；失败交给调用方在日志初始化前退出。
fn isolate_smoke_user_data() -> std::io::Result<(std::path::PathBuf, std::path::PathBuf)> {
    let env = std::env::var("HEARTHMATE_SMOKE_USER_DATA").ok();
    let parent = smoke::smoke_user_data_parent(env.as_deref(), &std::env::temp_dir());
    let dir = smoke::create_smoke_user_data_dir(&parent)?;
    if !paths::set_user_data_override(dir.clone()) {
        smoke::remove_smoke_user_data_dir(&dir, &parent);
        return Err(std::io::Error::other("userData 覆盖已初始化"));
    }
    eprintln!("[smoke] userData 隔离到 {}", dir.display());
    Ok((dir, parent))
}

/// 原生错误框的标题（此时 i18n 还没加载，固定双语）。
pub const STARTUP_FAILURE_TITLE: &str = "HearthMate";

/// 启动失败时给用户看的正文（纯函数，便于测试）：原因 + WebView2 提示 + 日志位置。
#[must_use]
pub fn startup_failure_text(detail: &str, logs_dir: &std::path::Path) -> String {
    format!(
        "HearthMate 启动失败 / HearthMate failed to start.\n\n{detail}\n\n\
         若提示缺少 WebView2，请安装 Microsoft Edge WebView2 Runtime 后重试。\n\
         If WebView2 is missing, install the Microsoft Edge WebView2 Runtime and retry.\n\n\
         日志 / Logs: {}",
        logs_dir.display()
    )
}

/// WebView2 运行时预检失败时的原因（纯函数，便于测试）：双语说明 + 加载器原文；设了
/// `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` 时点名它（固定版运行时路径写错是最常见的来由）。
#[must_use]
pub fn webview2_missing_detail(error: &str, override_folder: Option<&str>) -> String {
    let folder_line = override_folder
        .filter(|f| !f.trim().is_empty())
        .map_or_else(String::new, |folder| {
            format!(
                "\n\n环境变量 / Environment variable WEBVIEW2_BROWSER_EXECUTABLE_FOLDER = {folder}"
            )
        });
    format!(
        "找不到可用的 Microsoft Edge WebView2 运行时。\n\
         The Microsoft Edge WebView2 Runtime could not be found.\n({error}){folder_line}"
    )
}

/// `Builder::build` 失败（EN-07）：写日志；Windows 上再弹原生错误框——此时没有窗口也没有
/// webview，用户否则只会看到「双击没反应」。Linux 只有日志（与 stderr）。
fn report_startup_failure(detail: &str) {
    tracing::error!("[boot] Tauri 应用启动失败：{detail}");
    let text = startup_failure_text(detail, &paths::early_logs_dir());
    eprintln!("{text}");
    #[cfg(windows)]
    show_native_error(STARTUP_FAILURE_TITLE, &text);
}

/// Win32 `MessageBoxW`（无父窗口、阻塞到用户点确定）：启动失败框。
#[cfg(windows)]
pub(crate) fn show_native_error(title: &str, text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK};
    native_message_box(title, text, MB_OK | MB_ICONERROR);
}

/// 原生「是 / 否」错误框（无父窗口、阻塞到用户选择），选「是」返回 `true`。渲染进程反复崩溃的告警用
/// （IR2-D-01 / S-5，另起线程调，不占主线程）；按钮文字由系统按系统语言显示。
#[cfg(windows)]
pub(crate) fn ask_native_yes_no(title: &str, text: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONERROR, MB_YESNO};
    native_message_box(title, text, MB_YESNO | MB_ICONERROR) == IDYES
}

#[cfg(windows)]
fn native_message_box(
    title: &str,
    text: &str,
    style: windows_sys::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE,
) -> windows_sys::Win32::UI::WindowsAndMessaging::MESSAGEBOX_RESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW;
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let (title, text) = (wide(title), wide(text));
    // SAFETY: 两个缓冲都以 NUL 结尾、在调用期间存活；hwnd 为空 = 无父窗口，MessageBoxW 允许。
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), style) }
}

/// `--smoke`：建悬浮层、显示两窗，等两者的渲染层都发出 `renderer-ready`（或超时）后写结果文件并退出。
///
/// 常规运行里悬浮层由 `app::boot_runtime`（事件循环 Ready 之后）按显隐策略补建；冒烟不起第二阶段，
/// 所以这里直接排到主线程上建出来。两窗都 `show()`：隐藏的 webview 在部分平台上不导航 / 被节流，
/// 判的是「装好的包能把两个页面跑起来」，不是显隐策略。
fn spawn_smoke_exit(
    app: tauri::AppHandle,
    result_file: Option<std::path::PathBuf>,
    probe: smoke::SmokeProbe,
    hold: std::time::Duration,
) {
    use crate::logging::ResultExt as _;
    let handle = app.clone();
    if let Err(e) = app.run_on_main_thread(move || {
        if let Err(e) = windows::create_overlay_window(&handle) {
            tracing::error!("[smoke] 悬浮层建窗失败：{e}");
        }
        windows::show_main_window(&handle);
        if let Some(w) = window_handles::overlay_window(&handle) {
            w.show().warn_err("[smoke] 显示悬浮层");
        }
    }) {
        tracing::error!("[smoke] 排不进主线程：{e}");
    }
    tauri::async_runtime::spawn(async move {
        let started = std::time::Instant::now();
        let timeout = std::time::Duration::from_millis(smoke::SMOKE_RENDERER_TIMEOUT_MS);
        let mut verdict = loop {
            let ready = probe.ready_labels();
            let verdict = smoke::smoke_verdict(
                |l| tauri::Manager::get_webview_window(&app, l).is_some(),
                &ready,
            );
            match verdict {
                Ok(()) => break Ok(()),
                Err(reason) if started.elapsed() >= timeout => {
                    break Err(smoke::smoke_timeout_detail(
                        smoke::SMOKE_RENDERER_TIMEOUT_MS,
                        &reason,
                    ))
                }
                Err(_) => {
                    tokio::time::sleep(std::time::Duration::from_millis(
                        smoke::SMOKE_POLL_INTERVAL_MS,
                    ))
                    .await;
                }
            }
        };
        if verdict.is_ok() && !hold.is_zero() {
            tracing::info!("SMOKE_READY hold_ms={}", hold.as_millis());
            let deadline = tokio::time::Instant::now() + hold;
            loop {
                if let Some(ctx) = tauri::Manager::try_state::<context::AppContext>(&app) {
                    println!("SMOKE_STATE_STREAM {}", ctx.frame_channels().diagnostics());
                    if let Ok(replay) = serde_json::to_string(&ctx.replay_gate().stats()) {
                        println!("SMOKE_REPLAY_QUEUE {replay}");
                    }
                }
                let now = tokio::time::Instant::now();
                if now >= deadline {
                    break;
                }
                tokio::time::sleep_until((now + std::time::Duration::from_secs(1)).min(deadline))
                    .await;
            }
            verdict = smoke::smoke_verdict(
                |label| tauri::Manager::get_webview_window(&app, label).is_some(),
                &probe.ready_labels(),
            );
        }
        let ok = verdict.is_ok();
        let ready = probe.ready_labels();
        let mark = |label: &str| {
            if ready.contains(label) {
                "ok"
            } else {
                "fail"
            }
        };
        tracing::info!(
            "{}",
            smoke::smoke_coverage_line(&[
                ("main", mark(hm_domain::labels::MAIN_LABEL)),
                ("overlay", mark(hm_domain::labels::OVERLAY_LABEL)),
                ("runtime", "skipped"),
            ])
        );
        tracing::info!(
            "[smoke] 用时 {} ms：{}",
            started.elapsed().as_millis(),
            verdict.as_ref().err().map_or("到齐", String::as_str)
        );
        let code = smoke::finish(
            result_file.as_deref(),
            ok,
            verdict.as_ref().err().map(String::as_str),
        );
        app::shutdown(&app);
        app.exit(code);
    });
}

#[cfg(test)]
mod tests {
    use super::{startup_failure_text, webview2_missing_detail};

    /// A10 白名单：`unsafe` 安全不变量（禁未注明前置条件的 `unsafe`），Windows 专属分支 Linux 上的 clippy 看不到。
    ///
    /// IR-G3-08：hm-app 的每个 `unsafe` 块都要紧挨一条 clippy 认得的 `// SAFETY:` 注释（半角冒号；
    /// 全角「SAFETY：」或「SAFETY 前置条件：」`undocumented_unsafe_blocks` 认不出），工作区 lint 表
    /// 开着这条。Win32 分支只在 Windows 目标上编译，Linux 上的 clippy 看不到，这里在源码上补一道。
    /// 扫整个 `src/`（WP-2C P0-2）：旧版写死 6 个文件名，新增 / 搬走的含 `unsafe` 文件会静默漏扫。
    #[test]
    fn every_unsafe_block_has_a_safety_comment() {
        let manifest = include_str!("../../../Cargo.toml");
        assert!(
            manifest.contains("undocumented_unsafe_blocks = \"warn\""),
            "工作区 lint 表没开 undocumented_unsafe_blocks"
        );
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut pending = vec![root.clone()];
        let mut sources = Vec::new();
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir).expect("读 src 目录") {
                let path = entry.expect("目录项").path();
                if path.is_dir() {
                    pending.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let name = path
                        .strip_prefix(&root)
                        .expect("src 内")
                        .display()
                        .to_string();
                    sources.push((name, std::fs::read_to_string(&path).expect("读源码")));
                }
            }
        }
        sources.sort();
        let needle = concat!("unsafe", " {");
        let mut blocks = 0;
        for (name, src) in &sources {
            let src = src.as_str();
            let prod = src.split("\n#[cfg(test)]\nmod tests").next().unwrap_or(src);
            let lines: Vec<&str> = prod.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                let code = line.trim_start();
                if code.starts_with("//") || !code.contains(needle) {
                    continue;
                }
                blocks += 1;
                // 语句可能折成两行（`let x =` 换行 `unsafe { … }`）：往上跳过至多一行代码，再看紧挨着的注释块
                let mut j = i;
                if j > 0 && !lines[j - 1].trim_start().starts_with("//") {
                    j -= 1;
                }
                let mut documented = false;
                while j > 0 && lines[j - 1].trim_start().starts_with("//") {
                    j -= 1;
                    let text = lines[j].trim_start().trim_start_matches('/').trim_start();
                    documented |= text.starts_with("SAFETY:");
                }
                assert!(
                    documented,
                    "{name}:{} 的 unsafe 块缺 clippy 认得的 `// SAFETY:` 注释",
                    i + 1
                );
            }
        }
        assert!(
            blocks >= 7,
            "夹具：应扫到 hm-app 的全部 unsafe 块（实际 {blocks}）"
        );
    }

    /// A10 白名单：Windows 专属——`run()` 首行必须先关系统错误弹窗，Win32 错误模式位只在 Windows 目标上存在，无替身可测（编排者 10-09 裁 K）。
    ///
    /// IR2-J-08：进程最早处就设好错误模式（此后任何文件探测都不弹「驱动器中没有磁盘」），
    /// Windows 实现确实设了 `SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX`。
    #[test]
    fn critical_error_dialogs_are_suppressed_first_thing() {
        let lib = include_str!("lib.rs").replace("\r\n", "\n");
        let run = lib
            .split("pub fn run() {")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("run 的函数体");
        let first = run
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("//"))
            .unwrap_or_default();
        assert_eq!(
            first, "suppress_critical_error_dialogs();",
            "run() 的第一步"
        );
        let win = lib
            .split("#[cfg(windows)]\nfn suppress_critical_error_dialogs() {")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("Windows 实现");
        assert!(win.contains("SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX)"));
    }

    /// A10 白名单：主线程回调里的 panic 不得越过事件循环（越过即 abort），MockRuntime 不派发这些事件、无行为替身。
    ///
    /// IR2-J-10 接线守卫：`run()` 里 `RunEvent` 各分支与单实例 / 托盘菜单 / 页面加载回调一律经 `supervise::guard_main`
    /// 进入。MockRuntime 不派发这些事件，只能在源码上钉住；`guard_main` 本身的行为见 `supervise::tests`。窗口事件、
    /// 托盘图标、全局热键三处回调由 xtask 的 crate 级 lint `hm_app_main_thread_callbacks_enter_through_guard_main`
    /// 扫全 crate 守住，这里不再重复读 windows.rs / tray.rs / hotkeys.rs（NEW-GW-03）；那条 lint 不看 `.run(` 的
    /// `RunEvent` 分支与 Exit 分支「先清理后重启」的顺序，故本用例只留 lib.rs 这一段。
    #[test]
    fn main_thread_entry_points_are_guarded() {
        let lib = include_str!("lib.rs");
        for entry in [
            "supervise::guard_main(\"单实例回调\"",
            "supervise::guard_main(\"托盘菜单\"",
            "supervise::guard_main(\"页面加载\"",
            "supervise::guard_main(\"RunEvent::Ready\"",
            "supervise::guard_main(\"RunEvent::ExitRequested\"",
            "supervise::guard_main(\"RunEvent::Exit\"",
        ] {
            assert!(lib.contains(entry), "lib.rs 缺主线程入口守卫：{entry}");
        }
        // IR2-J-13（自 `app::tests::second_instance_during_quit_restarts_after_exit` 并入）：单实例回调
        // 交 `on_second_instance`；Exit 分支先清理、再按标记重启（`restart` 不返回，放前面清理就不跑了）
        assert!(
            lib.contains("supervise::guard_main(\"单实例回调\", || app::on_second_instance(app))")
        );
        let exit = lib
            .split("tauri::RunEvent::Exit => {")
            .nth(1)
            .and_then(|s| s.split("\n        }\n").next())
            .expect("Exit 分支");
        let cleanup = exit.find("app::shutdown(app)").expect("先清理");
        let restart = exit.find("tauri::process::restart(").expect("按标记重启");
        assert!(cleanup < restart, "清理之后才重启");
        assert!(exit.contains("app::restart_after_exit_requested(app)"));
    }

    /// EN-07：启动失败框写明原因、WebView2 提示与日志位置（双语，此时 i18n 未加载）。
    #[test]
    fn startup_failure_text_names_cause_webview2_and_logs() {
        let text = startup_failure_text(
            "failed to create webview: WebView2 not found",
            std::path::Path::new("/tmp/HearthMate/logs"),
        );
        assert!(text.contains("HearthMate 启动失败"));
        assert!(text.contains("failed to start"));
        assert!(text.contains("failed to create webview: WebView2 not found"));
        assert!(text.contains("WebView2 Runtime"));
        assert!(text.ends_with("日志 / Logs: /tmp/HearthMate/logs"));
    }

    /// E1-11：WebView2 预检失败的原因双语、带加载器原文；设了固定版运行时目录的环境变量时点名它，空值不点名。
    #[test]
    fn webview2_missing_detail_names_runtime_and_override_folder() {
        let plain = webview2_missing_detail("HRESULT 0x80070002", None);
        assert!(plain.contains("找不到可用的 Microsoft Edge WebView2 运行时"));
        assert!(plain.contains("WebView2 Runtime could not be found"));
        assert!(plain.contains("HRESULT 0x80070002"));
        assert!(!plain.contains("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER"));
        let with_folder = webview2_missing_detail("e", Some("C:\\no-such-webview2"));
        assert!(with_folder.contains("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER = C:\\no-such-webview2"));
        assert!(!webview2_missing_detail("e", Some("  ")).contains("WEBVIEW2_BROWSER"));
        // 进启动失败框：原因在正文里，日志目录在末尾
        let text = startup_failure_text(&with_folder, std::path::Path::new("/tmp/HearthMate/logs"));
        assert!(text.contains("C:\\no-such-webview2"));
        assert!(text.ends_with("日志 / Logs: /tmp/HearthMate/logs"));
    }
}
