//! # hm-app
//!
//! HearthMate 的 Tauri v2 壳：窗口 / 悬浮层 / 托盘 / 热键 / 自启 / 剪贴板 / 设置 /
//! IPC 命令 / 状态广播 / 日志 / 诊断 / 集成 / 更新检查。
//!
//! 本 crate 承担原 `src/main/**` 里与 Electron 绑定的那一半（规格 §3 末四行），
//! 并且是唯一允许出现 Win32 `unsafe` 调用的地方（另一处是 hm-memory 的 FFI）。
//!
//! 模块划分见 `docs/rust/00-架构与阶段.md` §3；Tauri 依赖与 `tauri.conf.json`
//! 在「hm-app 最小 Tauri v2 应用」一提交里接入，本提交只落骨架与文档。

#![deny(missing_debug_implementations)]

pub mod paths {
    //! 用户数据目录等平台路径（Windows `%APPDATA%\\HearthMate`）。下一提交填充。
}

pub mod windows {
    //! 主窗 / 悬浮层 / 独立面板的创建与几何（`mainWindows` / `windowBounds`）。W1-shell 填充。
}

pub mod overlay {
    //! 悬浮层跟窗、穿透命中测试、显隐策略（`overlayPolicy`）。W1-shell 填充。
}

pub mod tray {
    //! 托盘与托盘图标（`trayIcon`）。W1-shell 填充。
}

pub mod hotkeys {
    //! 全局热键注册与派发（`mainShell` 的热键段）。W1-shell 填充。
}

pub mod ipc {
    //! 49 条命令与入参校验（`mainIpc*` / `ipcSchema`）。W1-shell 填充。
}

pub mod state {
    //! 状态装配与分片广播（`mainState` / `stateShards`）。W1-shell 填充。
}

pub mod policy {
    //! 窗口角色 ACL（`ipcSchema` 的 MAIN_ONLY / OVERLAY_WINDOWS / ALL_WINDOWS）。W1-shell 填充。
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

pub mod integrations {
    //! OBS / Twitch / HTTP 覆盖页（`obs` / `twitchBot` / `httpOverlay`）。W1-integrations 填充。
}
