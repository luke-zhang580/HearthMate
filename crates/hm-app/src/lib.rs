//! # hm-app
//!
//! HearthMate 的 Tauri v2 壳：窗口 / 悬浮层 / 托盘 / 热键 / 自启 / 剪贴板 / 设置 /
//! IPC 命令 / 状态广播 / 日志 / 诊断 / 集成 / 更新检查。
//!
//! 本 crate 承担原 `src/main/**` 里与 Electron 绑定的那一半（规格 §3 末四行），
//! 并且是唯一允许出现 Win32 `unsafe` 调用的地方（另一处是 hm-memory 的 FFI）。
//!
//! 本提交只落**最小可运行壳**：
//!
//! - 主窗 `main` 加载 `dist/renderer/index.html`（`tauri.conf.json` 的
//!   `frontendDist: "../../dist/renderer"`，最小尺寸 820×600）；
//! - 一条命令 `get_state`（对应通道 `get-state`）与每秒一次的 `state` 事件推送；
//! - 六个插件只注册、不接业务；
//! - 三份 capability（`main` / `overlay` / `panel-*`）。
//!
//! 命令名与通道名的映射规则见 [`ipc`] 的模块头注释。

#![deny(missing_debug_implementations)]

use std::time::Duration;

use tauri::{Emitter, Manager};

pub mod ipc;
pub mod paths;

pub mod windows {
    //! 主窗 / 悬浮层 / 独立面板的创建与几何（`mainWindows` / `windowBounds`）。W1-shell 填充。
}

pub mod overlay {
    //! 悬浮层跟窗、穿透命中测试、显隐策略（`overlayPolicy`）。W1-shell 填充。
    //!
    //! 跟窗用 [`hm_memory::WindowTracker`]（不再需要侧车进程做这件事，规格 §2.4）。
}

pub mod tray {
    //! 托盘与托盘图标（`trayIcon`）。W1-shell 填充。
}

pub mod hotkeys {
    //! 全局热键注册与派发（`mainShell` 的热键段）。W1-shell 填充。
}

pub mod state {
    //! 状态装配与分片广播（`mainState` / `stateShards`）。W1-shell 填充。
}

pub mod policy {
    //! 窗口角色 ACL 的策略表（`ipcSchema` 的 49 条登记面）。W1-shell 填充。
    //!
    //! 三档白名单本体已在 [`crate::ipc`]（`ALL_WINDOWS` / `MAIN_ONLY` / `OVERLAY_WINDOWS`）。
}

pub mod logging {
    //! `tracing` + 滚动文件（沿用 `logs/` 目录与 2 MB × 5 口径）。W1-shell 填充。
}

pub mod diagnostics {
    //! 诊断包导出（`mainShell` 的 export-diagnostics）。W1-shell 填充。
}

pub mod settings {
    //! 设置读写、迁移与密钥封装（`settings` / `settingsMigrate` / `settingsSchema`）。W1-shell 填充。
}

/// OBS / Twitch / HTTP 覆盖页 / 主播模式脱敏 / 密钥存储（`obs` / `twitchBot` /
/// `httpOverlay` / `streamerMode` / `mainIntegrations` 的密钥段）。
///
/// 本体在 `src/integrations/`（W1-integrations 交付）；这里只保留模块声明，
/// 占位注释随实现一起迁进 `integrations/mod.rs` 的模块头。
pub mod integrations;

/// `state` 事件的推送周期。
///
/// 真实实现里热帧跟随解析节拍（`mainState`），这里只是骨架的心跳 demo。
pub const STATE_TICK: Duration = Duration::from_secs(1);

/// 组装并运行 Tauri 应用。
///
/// # Panics
///
/// 启动失败（WebView2 缺失、窗口创建失败等）时 panic —— 此时应用无论如何起不来，
/// 让它带栈退出比静默失败更容易排查。运行期的错误一律走 `Result`，不 unwrap。
pub fn run() {
    let mut builder = tauri::Builder::default();

    // 单实例必须最先注册（第二个实例启动时由它把参数转交给已有实例后立刻退出）
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            // 第二个实例：把主窗拉到前台（Electron 版 second-instance 同语义）
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }));
    }

    builder
        .plugin(tauri_plugin_log::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .manage(ipc::StateSeq::new())
        .invoke_handler(tauri::generate_handler![ipc::get_state])
        .setup(|app| {
            let handle = app.handle().clone();
            // 骨架心跳：每秒广播一帧 state。W1-shell 换成「按解析节拍 + 低频分片」的真实广播。
            tauri::async_runtime::spawn(async move {
                let mut ticker = tokio::time::interval(STATE_TICK);
                loop {
                    ticker.tick().await;
                    let seq = handle.state::<ipc::StateSeq>();
                    let snapshot = ipc::snapshot(&seq);
                    if let Err(e) = handle.emit("state", &snapshot) {
                        tracing::warn!("广播 state 失败：{e}");
                    }
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Tauri 应用启动失败");
}
