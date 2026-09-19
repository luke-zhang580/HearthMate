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
//! | `memoryReader.ts` | [`memory`] | 侧车进程 → 进程内跟窗线程 |
//! | `trayIcon.ts` | [`tray`] | 自绘图标（RGBA，不必编码 PNG） |
//! | `smokeArgs.ts` | [`smoke`] | `--smoke` 自检 |
//! | `obs.ts` / `twitchBot.ts` / `httpOverlay.ts` | [`integrations`] | **W1-integrations 填充** |
//!
//! # W2 占位点
//!
//! hm-core / hm-data 在本波次并行开发。所有接缝用 [`context::TrackerLike`] /
//! [`context::DeckLibLike`] / [`context::MatchStoreLike`] 画出来，命令体里逐处带
//! `// W2:` 注释。波次 2 把三个 trait 换成真实现，命令体一行不用改。
//!
//! # 平台
//!
//! Win32 调用一律在 `#[cfg(windows)]` 后面并提供 Linux 占位（返回「不可用」而非 panic），
//! `cargo test` 在 Linux 全绿。本 crate 的 `unsafe` 只有一处：[`overlay::cursor_position`]
//! 的 `GetCursorPos`。

#![deny(missing_debug_implementations)]

pub mod app;
pub mod clipboard;
pub mod context;
pub mod diagnostics;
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
pub mod tray;
pub mod update;
pub mod watcher;
pub mod windows;

pub mod integrations {
    //! OBS / Twitch / HTTP 覆盖页（`obs` / `twitchBot` / `httpOverlay`）。W1-integrations 填充。
    //!
    //! 接线点已在 [`crate::ipc::core::SideEffect`]（`SyncObs` / `SyncTwitch` / `SyncHttpOverlay`）
    //! 与 [`crate::ipc::shell`]（`get-http-overlay-url` / `rotate-http-overlay-token`）留好。
}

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
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit = event {
                app::shutdown(app);
            }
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
