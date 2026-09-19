//! # hm-app
//!
//! HearthMate 的 Tauri v2 壳：窗口 / 悬浮层 / 托盘 / 热键 / 自启 / 剪贴板 / 设置 /
//! IPC 命令 / 状态广播 / 日志 / 诊断 / 集成 / 更新检查。
//!
//! 本 crate 承担原 `src/main/**` 里与 Electron 绑定的那一半（规格 §3 末四行），
//! 并且是唯一允许出现 Win32 `unsafe` 调用的地方（另一处是 hm-memory 的 FFI）。
//!
//! # 模块地图（TS → Rust）
//!
//! | TS | Rust | 说明 |
//! | --- | --- | --- |
//! | `main.ts` | [`app`] | 启动顺序 / 状态装配 / 广播 / 退出清理 |
//! | `mainContext.ts` | [`context`] | `AppContext`、W2 trait 占位、i18n |
//! | `mainWindows.ts` + `windowBounds.ts` | [`windows`] | 主窗 / 悬浮层 / 四个独立面板 |
//! | `overlayPolicy.ts` | [`policy`] + [`overlay`] | 纯判定 / 作用到窗口 |
//! | `mainShell.ts` | [`tray`] + [`hotkeys`] + [`clipboard`] + [`update`] | 托盘 / 热键 / 剪贴板 / 更新检查 |
//! | `mainIpc.ts` + `mainIpcHandlers.ts` + `ipcSchema.ts` | [`ipc`] | 49 命令、ACL、校验、返回形状 |
//! | `stateShards.ts` | [`state`] | 分片与广播 |
//! | `settings*.ts` + `shared/settingsMeta.ts` | [`settings`] | schema / 迁移 / 密钥 / 合并写 |
//! | `logFile.ts` | [`logging`] + [`diagnostics`] | 滚动日志 + 诊断包 |
//! | `hsPath.ts` | [`hs_path`] | 安装目录探测与进程判定 |
//! | `hs/logConfig.ts` | [`log_config`] | `log.config` 自检 |
//! | `hs/logWatcher.ts`（IO 部分） | [`watcher`] | 目录轮询与四文件 tail |
//! | `memoryReader.ts` | [`memory`] | 侧车进程 → 进程内跟窗线程 + 内存读取线程 |
//! | `mainBoot/bootTracker.ts` + `tracker.ts` 的宿主侧 | [`engine`] | **W2-engine**：`hm_core::tracker::Tracker` + 四个解析器的装配 |
//! | `trayIcon.ts` | [`tray`] | 自绘图标（RGBA，不必编码 PNG） |
//! | `smokeArgs.ts` | [`smoke`] | `--smoke` 自检 |
//! | `cardArtCache.ts`（协议侧） | [`card_art`] | `card-art:` 自定义协议接线 |
//! | `mainBoot/{bootStores,bootStats,bootArena}.ts` + `mainCloud.ts` | [`stores`] | **W2-data** 数据层装配与编排 |
//! | `obs.ts` / `twitchBot.ts` / `httpOverlay.ts` | [`integrations`] | **W1-integrations 填充** |
//!
//! # W2 占位点清单
//!
//! W2-data 与 W2-engine 都已合入：数据层住在 [`stores::Stores`]（挂在 `AppContext` 的
//! 锁外），对局追踪器是 [`engine::Engine`]（经 [`context::TrackerLike`] 挂在 `Ctx` 锁内），
//! 两者的接线全在 [`app::drain_engine`]。余下占位逐处带 `// W2-core:` / `// W2-data:`
//! 注释（`rg "// W2-(core|data):" crates/hm-app` 一次列全）。
//!
//! ## 已落地
//!
//! | 位置 | 实现 |
//! | --- | --- |
//! | [`context::StubTracker`] → [`engine::Engine`] | `hm_core::tracker::Tracker` + `PowerLogParser` / `DecksLogParser` / `ArenaLogParser` / `LoadingScreenParser` |
//! | [`watcher::TailState::read_new`] | `hm_core::log::tail::CatchupLineSplitter`；归并走 `merge_lines_by_time` / `interleave_decks_into_batches`，冷启动走 `scan_create_game_offsets` + `plan_chunks` |
//! | [`app::build_state_map`] 的对局态 | [`engine::Engine::state_snapshot`]（`game`/`deck`/`opp`/`secrets`/`grave`/`board`/`counters`/`effects`/`discover`/`session`/`bg`/`bgPool`） |
//! | [`app::build_state_map`] 的数据面 | [`app::DataPlane`]（cardsDb / cloud / metaStats 三片 / 两个 revision / hs 的竞技场与落库队列字段） |
//! | [`app::maybe_flash_turn`] 的 `my_turn` | [`engine::Engine::my_turn`] |
//! | [`memory`] 的内存读取那一半 | [`memory::spawn_memory_reader`]：`hm_memory::runner::App` 进程内线程 → [`engine::frame_to_mem_reader`] |
//! | [`ipc::deck`] 的七条 | `hm_core::deckstring` + `hm_data::cards::analysis` |
//! | [`ipc::deck`] 的卡组库五条 | `hm_data::decklib::DeckLibrary` |
//! | [`ipc::cards`] 的六条 | `hm_data::cards::CardsDb`（刷新 / 详情 / 搜索 / 英雄 dbf / 卡组统计） |
//! | [`ipc::cards::toggle_secret`] | `hm_core::tracker::Tracker::toggle_secret` |
//! | [`ipc::data`] 的十三条 | 战绩分页 / 汇总 / 备注、竞技场轮次、CSV / 备份 / 恢复 / 清除 / 分享图 / 回放 |
//! | [`ipc::shell`] 的皮肤两条 | 底图复制到 `userData/skins/current` 并回 `file://` |
//! | [`ipc::shell::get_http_overlay_url`] / [`ipc::shell::rotate_http_overlay_token`] | [`integrations::host`] |
//! | [`ipc::core::SideEffect`] 的六条 | [`integrations::host::sync`] / [`stores`] |
//! | [`card_art::handle`] | 磁盘命中即字节，未命中排后台回源并回 404 |
//! | [`update::UnavailableFetcher`] | [`update::NetFetcher`]（`hm_data::net` 受限 fetch） |
//! | [`overlay::overlay_should_show`] 的 `arena_drafting` | [`engine::Engine::arena_has_draft_choices`] |
//! | 引擎 → 存储的落库链 | [`app::drain_engine`]：战绩 / 竞技场事件 / 开局码 / 内存牌集 / 今日战绩切片 |
//!
//! ## 仍是占位
//!
//! | 位置 | 换成什么 | 谁 |
//! | --- | --- | --- |
//! | `Tracker::rules` / `Tracker::bg_ops`（`engine.rs` 的 `// W2-core:` 两处） | 真实 `RulesProvider` / `BgOps` | W2-core |
//! | [`engine::Engine::feed_power`] 里的 `power.reset()` 代劳 | W2-core 改用 `with_power_reset` 回调后删 | W2-core |
//! | `bg` 的云端英雄场均 / 前四、英雄选择候选、对手 MMR | `hm_data::cloud` 的战棋切片（`engine.rs` 的 `// W2-data: cloud`） | 后续 |
//! | `deck.record`（卡组战绩）/ `opp.history`（重逢战绩）/ `discover` 的 meta 胜率 | 同上 | 后续 |
//! | [`ipc::shell`] 的 `validateSkin` 语义校验（颜色白名单 / 对比度兜底） | `shared/skin` | 后续 |
//! | [`ipc::shell::open_path`] 的 `tauri-plugin-opener` | 随集成包一起切 | 后续 |
//!
//! # 平台与「待真机复验」清单
//!
//! Win32 调用一律在 `#[cfg(windows)]` 后面并提供 Linux 占位（返回「不可用」而非 panic），
//! `cargo test` 在 Linux 全绿。本 crate 的 `unsafe` 只有一处：[`overlay::cursor_position`]
//! 的 `GetCursorPos`（前置条件逐条写在调用点）。
//!
//! 本机无 Windows / 炉石 / 显示器，以下几项**只在 Linux + Xvfb 上验证过「不崩」**，
//! 行为要在真机上复验：
//!
//! 1. **穿透**：`set_ignore_cursor_events` 对 `WS_EX_LAYERED` 透明窗的实际效果；
//!    `GetCursorPos` 是物理像素，命中测试按窗口 `scale_factor` 换算，混合 DPI 多显示器待核。
//! 2. **跟窗**：`hm_memory::WindowTracker` 的采样在真机上的开销与 DPI 换算；
//!    独占全屏（`HsWindowMode::Fullscreen`）下置顶窗画不上去，状态页要提示改无边框（O4）。
//! 3. **置顶层级**：Electron 有 `screen-saver` 档，Tauri 只有布尔量
//!    （[`policy::OVERLAY_ALWAYS_ON_TOP`]）；盖不盖得住炉石待核。
//! 4. **任务栏闪烁**：Tauri 没有 `flashFrame` 等价 API，[`app::maybe_flash_turn`] 目前只记账；
//!    真机上要么走 Win32 `FlashWindowEx`，要么改托盘气泡。
//! 5. **托盘**：图标在 Windows 各 DPI 档（16/20/24/32）下的清晰度；双击展开主窗。
//! 6. **热键**：七个加速键在被别的程序占用时的失败码与提示。
//! 7. **密钥**：`keyring` 走 Windows 凭据管理器的读写；老 `safeStorage:v1:` 密文按
//!    「已丢失」处理（不删原值），要在真机上确认提示文案与重填流程（见 [`settings::SecretStore`]）。
//! 8. **自启**：`tauri-plugin-autostart` 写的注册表 Run 项与便携版
//!    `PORTABLE_EXECUTABLE_FILE` 的关系（[`settings::auto_launch_login_settings`] 的口径还没接上插件）。
//! 9. **安装目录探测**：`product.db` 扫描与 125 条候选在真机上的命中与耗时。
//! 10. **`log.config`**：`%LOCALAPPDATA%` 下的读改写与炉石退出时回写的竞争。

#![deny(missing_debug_implementations)]

pub mod app;
pub mod card_art;
pub mod clipboard;
pub mod context;
pub mod diagnostics;
pub mod engine;
pub mod hotkeys;
pub mod hs_path;
pub mod ipc;
pub mod log_config;
pub mod logging;
pub mod memory;
pub mod overlay;
pub mod paths;
pub mod policy;
pub mod settings;
pub mod smoke;
pub mod state;
/// 数据层装配与编排（**W2-data**）：卡库 / 战绩 / 竞技场 / 卡组库 / 品质 / 云统计 / 卡图缓存，
/// 以及给 W2-engine 的落库链与竞技场事件入口。本体在 `src/stores.rs`。
pub mod stores;
pub mod tray;
pub mod update;
pub mod watcher;
pub mod windows;

/// OBS / Twitch / HTTP 覆盖页 / 主播模式脱敏 / 密钥存储（`obs` / `twitchBot` /
/// `httpOverlay` / `streamerMode` / `mainIntegrations` 的密钥段）。本体在 `src/integrations/`（W1-integrations）；
/// 壳侧接线点在 [`crate::ipc::core::SideEffect`]（`SyncObs` / `SyncTwitch` / `SyncHttpOverlay`）与
/// [`crate::ipc::shell`]（`get-http-overlay-url` / `rotate-http-overlay-token`），波次 2 接通。
pub mod integrations;

/// 组装并运行 Tauri 应用。
///
/// # Panics
///
/// 只有 `tauri::Builder::run` 会 panic——WebView2 缺失、窗口创建失败等，此时应用
/// 无论如何起不来，让它带栈退出比静默失败更容易排查。运行期的错误一律走 `Result`。
pub fn run() {
    let argv: Vec<String> = std::env::args().collect();
    let smoke = smoke::is_smoke(&argv);
    let smoke_result = smoke::parse_smoke_result_file(&argv);

    let mut builder = tauri::Builder::default();

    // 单实例必须最先注册（第二个实例启动时由它把参数转交给已有实例后立刻退出）
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            // 第二个实例：把主窗拉到前台（Electron 版 second-instance 同语义）
            windows::show_main_window(app);
        }));
    }

    builder
        .register_uri_scheme_protocol(card_art::SCHEME, card_art::handle)
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .invoke_handler(ipc::handler())
        .on_menu_event(|app, event| tray::on_menu_event(app, event.id().as_ref()))
        .setup(move |tauri_app| {
            app::boot(&tauri_app.handle().clone(), smoke);
            if smoke {
                spawn_smoke_exit(tauri_app.handle().clone(), smoke_result.clone());
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Tauri 应用启动失败")
        .run(move |app, event| match event {
            // 事件循环已经跑起来：这时才建悬浮层 / 独立面板并起常驻服务（见 app::boot_runtime）
            tauri::RunEvent::Ready => app::boot_runtime(app),
            tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit => app::shutdown(app),
            _ => {}
        });
}

/// `--smoke`：等渲染层起来（或超时）后写结果文件并退出。
fn spawn_smoke_exit(app: tauri::AppHandle, result_file: Option<std::path::PathBuf>) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(
            smoke::SMOKE_RENDERER_TIMEOUT_MS,
        ))
        .await;
        // 主窗还在 = 页面没把进程带崩，算通过（渲染层真的画没画由截图测试管）
        let ok = windows::main_window(&app).is_some();
        tracing::info!(
            "{}",
            smoke::smoke_coverage_line(&[
                ("window", if ok { "ok" } else { "fail" }),
                ("runtime", "skipped"),
            ])
        );
        let code = smoke::finish(result_file.as_deref(), ok, (!ok).then_some("no-window"));
        app::shutdown(&app);
        app.exit(code);
    });
}
