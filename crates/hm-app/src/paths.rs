//! 用户数据目录与平台路径。
//!
//! **向后兼容是硬约束**（规格 §0.3）：Windows 上必须与 Electron 的
//! `app.getPath('userData')` 落在同一处，老用户升级零迁移。Electron 的 userData =
//! `%APPDATA%\<productName>`，而 `package.json` 的 `build.productName` 与
//! `tauri.conf.json` 的 `productName` 都是 `HearthMate`，所以是 `%APPDATA%\HearthMate`。
//!
//! Linux 只是开发宿主，按 XDG 走 `$XDG_CONFIG_HOME/HearthMate`（未设则
//! `$HOME/.config/HearthMate`）——与 Electron 在 Linux 上的 `~/.config/<name>` 同形。

use std::path::{Path, PathBuf};

/// 产品名。同时是 `%APPDATA%` 下的目录名，改它等于让老用户的数据「消失」。
pub const PRODUCT_NAME: &str = "HearthMate";

/// 进程级 userData 覆盖（TS `app.setPath('userData', …)`）：只有 `--smoke` 用，把本次运行
/// 整个隔离到临时目录（CR-55），免得 CI 装包自检写进真实 userData。
static USER_DATA_OVERRIDE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// 设进程级 userData 覆盖。必须在第一次读 [`user_data_dir`] 之前调（日志初始化之前）；
/// 只能设一次，已设过返回 `false`。
pub fn set_user_data_override(dir: PathBuf) -> bool {
    USER_DATA_OVERRIDE.set(dir).is_ok()
}

/// 用户数据目录。取不到平台基目录时返回 `None`（调用方据此降级并提示，不要 panic）。
#[must_use]
pub fn user_data_dir() -> Option<PathBuf> {
    user_data_dir_with(
        USER_DATA_OVERRIDE.get().map(PathBuf::as_path),
        &EnvVars::from_process(),
    )
}

/// 依赖注入版：覆盖优先，否则按平台基目录（[`user_data_dir_from`]）。
#[must_use]
pub fn user_data_dir_with(override_dir: Option<&Path>, env: &EnvVars) -> Option<PathBuf> {
    override_dir
        .map(Path::to_path_buf)
        .or_else(|| user_data_dir_from(env))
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

/// 皮肤目录：`<userData>/skins`（当前底图在 `current/`，预设各占一个子目录）。
///
/// 这是渲染层经 `asset:` 协议读自定义底图的**唯一**放行根（EN-02）：`tauri.conf.json` 里不写
/// 静态 scope——Tauri v2 的 `$APPDATA` 解析成 `%APPDATA%\<identifier>`（`com.hearthmate.app`），
/// 与 [`user_data_dir`] 的 `%APPDATA%\HearthMate` 不是一处，静态写法会把底图全部拒掉。
#[must_use]
pub fn skins_dir(user_data: &Path) -> PathBuf {
    user_data.join("skins")
}

/// boot 时交给 `asset_protocol_scope().allow_directory(_, true)` 的目录（EN-02）。
///
/// Tauri 判定时会先把请求路径 canonicalize 再匹配，而 userData 可能经过符号链接 / 8.3 短名，
/// 所以原样路径与 canonicalize 后的路径（目录已存在时）都放行；两者相同则只留一条。
#[must_use]
pub fn asset_scope_dirs(user_data: &Path) -> Vec<PathBuf> {
    let raw = skins_dir(user_data);
    let mut dirs = vec![raw.clone()];
    if let Ok(canonical) = raw.canonicalize() {
        if canonical != raw {
            dirs.push(canonical);
        }
    }
    dirs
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
    use super::{
        asset_scope_dirs, skins_dir, user_data_dir_from, user_data_dir_with, EnvVars, PRODUCT_NAME,
    };

    fn env(appdata: &str, xdg: &str, home: &str) -> EnvVars {
        EnvVars {
            appdata: (!appdata.is_empty()).then(|| appdata.to_string()),
            xdg_config_home: (!xdg.is_empty()).then(|| xdg.to_string()),
            home: (!home.is_empty()).then(|| home.to_string()),
        }
    }

    /// CR-55：冒烟的临时 userData 覆盖平台基目录；没有覆盖时照旧。
    #[test]
    fn override_wins_over_platform_dir() {
        let e = env(r"C:\Users\me\AppData\Roaming", "/home/me/.cfg", "/home/me");
        let tmp = std::path::Path::new("/tmp/hearthmate-smoke-1-00");
        assert_eq!(user_data_dir_with(Some(tmp), &e).as_deref(), Some(tmp));
        assert_eq!(user_data_dir_with(None, &e), user_data_dir_from(&e));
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

    /// EN-02：asset 协议放行的是 `user_data_dir()/skins`，不是 Tauri 的 `$APPDATA`（= identifier 目录）。
    #[test]
    fn asset_scope_covers_user_data_skins() {
        let env = if cfg!(windows) {
            env(r"C:\Users\me\AppData\Roaming", "", "")
        } else {
            env("", "/home/me/.cfg", "/home/me")
        };
        let user_data = user_data_dir_from(&env).expect("路径");
        let skins = skins_dir(&user_data);
        assert_eq!(skins, user_data.join("skins"));
        assert!(skins.starts_with(&user_data));
        assert!(
            !skins.to_string_lossy().contains("com.hearthmate.app"),
            "不能落到 Tauri identifier 目录"
        );
        // 目录不存在时只有原样路径一条
        assert_eq!(asset_scope_dirs(&user_data), vec![skins]);
    }

    /// 目录存在时原样路径排第一，canonicalize 结果与之不同才追加。
    #[test]
    fn asset_scope_dirs_adds_canonical_form_when_different() {
        let tmp = tempfile::tempdir().expect("临时目录");
        let user_data = tmp.path().join("a").join("..").join("HearthMate");
        std::fs::create_dir_all(skins_dir(&user_data)).expect("建目录");
        let dirs = asset_scope_dirs(&user_data);
        assert_eq!(dirs[0], skins_dir(&user_data));
        let canonical = skins_dir(&user_data).canonicalize().expect("canonicalize");
        assert!(dirs.contains(&canonical));
        assert_eq!(dirs.len(), 2);
        // 已是规范路径时不重复
        let clean = tmp
            .path()
            .canonicalize()
            .expect("canonicalize")
            .join("HearthMate");
        std::fs::create_dir_all(skins_dir(&clean)).expect("建目录");
        assert_eq!(asset_scope_dirs(&clean), vec![skins_dir(&clean)]);
    }

    /// EN-02：`tauri.conf.json` 不得再写静态 assetProtocol scope（`$APPDATA` 解析错位）。
    #[test]
    fn tauri_conf_has_no_static_asset_scope() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        let asset = &conf["app"]["security"]["assetProtocol"];
        assert_eq!(asset["enable"], serde_json::Value::Bool(true));
        let scope_empty = match &asset["scope"] {
            serde_json::Value::Null => true,
            serde_json::Value::Array(a) => a.is_empty(),
            _ => false,
        };
        assert!(
            scope_empty,
            "静态 scope 应删除，改由 boot 时 allow_directory 放行"
        );
    }

    #[test]
    fn missing_base_dir_is_none_not_panic() {
        assert!(user_data_dir_from(&EnvVars::default()).is_none());
    }
}
