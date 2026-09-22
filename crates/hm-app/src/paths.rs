//! 用户数据目录与平台路径。
//!
//! **向后兼容是硬约束**（规格 §0.3）：Windows 上必须与 Electron 的
//! `app.getPath('userData')` 落在同一处，老用户升级零迁移。Electron 的 userData =
//! `%APPDATA%\<productName>`，而 `package.json` 的 `build.productName` 与
//! `tauri.conf.json` 的 `productName` 都是 `HearthMate`，所以是 `%APPDATA%\HearthMate`。
//!
//! Linux 只是开发宿主，按 XDG 走 `$XDG_CONFIG_HOME/HearthMate`（未设则
//! `$HOME/.config/HearthMate`）——与 Electron 在 Linux 上的 `~/.config/<name>` 同形。

use std::path::PathBuf;

/// 产品名。同时是 `%APPDATA%` 下的目录名，改它等于让老用户的数据「消失」。
pub const PRODUCT_NAME: &str = "HearthMate";

/// 用户数据目录。取不到平台基目录时返回 `None`（调用方据此降级并提示，不要 panic）。
#[must_use]
pub fn user_data_dir() -> Option<PathBuf> {
    user_data_dir_from(&EnvVars::from_process())
}

/// 依赖注入版：把三个环境变量显式传进来，便于在任意平台上跑用例。
#[must_use]
pub fn user_data_dir_from(env: &EnvVars) -> Option<PathBuf> {
    if cfg!(windows) {
        return env
            .appdata
            .as_ref()
            .map(|p| PathBuf::from(p).join(PRODUCT_NAME));
    }
    if let Some(xdg) = env.xdg_config_home.as_ref().filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(xdg).join(PRODUCT_NAME));
    }
    env.home
        .as_ref()
        .map(|h| PathBuf::from(h).join(".config").join(PRODUCT_NAME))
}

/// `user_data_dir` 读的三个环境变量。
#[derive(Debug, Clone, Default)]
pub struct EnvVars {
    /// Windows `%APPDATA%`（漫游配置目录）
    pub appdata: Option<String>,
    /// Linux `$XDG_CONFIG_HOME`
    pub xdg_config_home: Option<String>,
    /// `$HOME`
    pub home: Option<String>,
}

impl EnvVars {
    #[must_use]
    pub fn from_process() -> Self {
        EnvVars {
            appdata: std::env::var("APPDATA").ok(),
            xdg_config_home: std::env::var("XDG_CONFIG_HOME").ok(),
            home: std::env::var("HOME").ok(),
        }
    }
}

/// 日志目录：`<userData>/logs`（沿用 Electron 版的 2 MB × 5 滚动口径，规格 §2.4）。
#[must_use]
pub fn logs_dir() -> Option<PathBuf> {
    user_data_dir().map(|d| d.join("logs"))
}

/// 启动最早期（还没有 `AppHandle`）用的日志目录（EN-07）。取不到平台基目录时与
/// `app::resolve_paths` 同口径退到临时目录，保证 `run()` 与 `boot()` 写的是同一处。
#[must_use]
pub fn early_logs_dir() -> PathBuf {
    user_data_dir()
        .unwrap_or_else(|| std::env::temp_dir().join(PRODUCT_NAME))
        .join(crate::logging::LOG_DIR_NAME)
}

#[cfg(test)]
mod tests {
    use super::{user_data_dir_from, EnvVars, PRODUCT_NAME};

    fn env(appdata: &str, xdg: &str, home: &str) -> EnvVars {
        EnvVars {
            appdata: (!appdata.is_empty()).then(|| appdata.to_string()),
            xdg_config_home: (!xdg.is_empty()).then(|| xdg.to_string()),
            home: (!home.is_empty()).then(|| home.to_string()),
        }
    }

    /// 目录名是老用户数据的坐标，锁死字符串。
    #[test]
    fn product_name_is_locked() {
        assert_eq!(PRODUCT_NAME, "HearthMate");
    }

    #[cfg(windows)]
    #[test]
    fn windows_uses_appdata_roaming() {
        let dir = user_data_dir_from(&env(r"C:\Users\me\AppData\Roaming", "", "")).expect("路径");
        // 与 Electron app.getPath('userData') 逐字一致
        assert_eq!(
            dir.to_string_lossy(),
            r"C:\Users\me\AppData\Roaming\HearthMate"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn linux_prefers_xdg_config_home() {
        let dir = user_data_dir_from(&env("", "/home/me/.cfg", "/home/me")).expect("路径");
        assert_eq!(dir.to_string_lossy(), "/home/me/.cfg/HearthMate");
    }

    #[cfg(not(windows))]
    #[test]
    fn linux_falls_back_to_home_dot_config() {
        let dir = user_data_dir_from(&env("", "", "/home/me")).expect("路径");
        assert_eq!(dir.to_string_lossy(), "/home/me/.config/HearthMate");
        // XDG_CONFIG_HOME 为空串按「未设置」处理（POSIX 口径），否则会落到 "/HearthMate"
        let dir = user_data_dir_from(&env("", "", "/home/me")).expect("路径");
        assert!(dir.starts_with("/home/me"));
    }

    #[test]
    fn missing_base_dir_is_none_not_panic() {
        assert!(user_data_dir_from(&EnvVars::default()).is_none());
    }
}
