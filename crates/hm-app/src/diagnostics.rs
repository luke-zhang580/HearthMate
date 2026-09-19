//! 诊断包导出（`logFile.ts` 的第二半 + `mainIpcHandlers` 的 `export-diagnostics`，M1）。
//!
//! 产物是一个文件夹：滚动日志若干份 + 脱敏设置 + 环境说明。
//! **脱敏是硬要求**：诊断包是要发给别人的，密钥、http-overlay token、安装路径以外的
//! 绝对路径都不能进去。日志在写盘那一刻就过了 [`crate::logging::redact_log_text`]，
//! 设置走 [`crate::settings::redact_settings`]，这里再把设置里的 `hsPath` 保留、
//! 其余照原样（它本来就是用户要给我们看的东西）。

use serde_json::Value;
use tauri::{AppHandle, Manager as _};

use crate::context::AppContext;
use crate::ipc::reply;

/// 诊断目录名（TS `diagnosticsDirName`）：`hearthmate-diagnostics-<ISO 里的冒号点换成短横>`。
#[must_use]
pub fn diagnostics_dir_name(iso: &str) -> String {
    let safe: String = iso
        .chars()
        .map(|c| if c == ':' || c == '.' { '-' } else { c })
        .collect();
    format!("hearthmate-diagnostics-{safe}")
}

/// 环境说明里的一行行（TS `DiagnosticsEnvironment`）。
#[derive(Debug, Clone, Default)]
pub struct DiagnosticsEnvironment {
    pub created_at: String,
    pub app_version: String,
    pub platform: String,
    pub arch: String,
    pub locale: String,
    pub user_data: String,
    pub hs_path: Option<String>,
    pub logs_dir: Option<String>,
    pub hs_window_mode: Option<String>,
    /// 内存读取实现（Tauri 版是进程内线程，不再是侧车进程）
    pub memory_impl: String,
    /// 密钥后端（`windows-credential-manager` / `file-fallback`）
    pub secret_backend: String,
    /// 其它版本号（tauri / webview 等）
    pub versions: Vec<(String, String)>,
}

/// 纯文本环境说明；用户能自己先看一眼再决定发不发（TS `diagnosticsEnvironmentText`）。
#[must_use]
pub fn diagnostics_environment_text(env: &DiagnosticsEnvironment) -> String {
    let dash = || "-".to_string();
    let mut lines = vec![
        format!("createdAt      {}", env.created_at),
        format!("appVersion     {}", env.app_version),
        format!("platform       {} {}", env.platform, env.arch),
        format!("locale         {}", env.locale),
        format!("userData       {}", env.user_data),
        format!(
            "hsPath         {}",
            env.hs_path
                .clone()
                .unwrap_or_else(|| "(not found)".to_string())
        ),
        format!(
            "logsDir        {}",
            env.logs_dir
                .clone()
                .unwrap_or_else(|| "(not found)".to_string())
        ),
        format!(
            "hsWindowMode   {}",
            env.hs_window_mode
                .clone()
                .unwrap_or_else(|| "(untracked)".to_string())
        ),
        format!("memoryImpl     {}", env.memory_impl),
        format!("secrets        {}", env.secret_backend),
    ];
    for (k, v) in &env.versions {
        lines.push(format!(
            "{k:<14} {}",
            if v.is_empty() { dash() } else { v.clone() }
        ));
    }
    lines.push(String::new());
    lines.join("\n")
}

/// 导出到 `dest/<诊断目录名>/`（TS `export-diagnostics` 的主体）。
///
/// 返回 IPC 形状：成功 `{ ok:true, path, files }`，失败 `{ ok:false, error:'write' }`。
pub fn export(app: &AppHandle, dest: &std::path::Path) -> Value {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return reply::unavailable();
    };
    let iso = crate::logging::iso_ms(crate::logging::now_ms());
    let out_dir = dest.join(diagnostics_dir_name(&iso));
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        tracing::warn!("[diag] 建目录失败：{e}");
        return reply::write();
    }

    let mut files: Vec<String> = Vec::new();

    // 1. 日志（已在写盘时脱敏；这里只复制）
    if let Some(handle) = ctx.logger() {
        let (dir, names) = match handle.lock() {
            Ok(lg) => (lg.dir().to_path_buf(), lg.files()),
            Err(p) => {
                let lg = p.into_inner();
                (lg.dir().to_path_buf(), lg.files())
            }
        };
        for name in names {
            if std::fs::copy(dir.join(&name), out_dir.join(&name)).is_ok() {
                files.push(name);
            }
        }
    }

    // 2. 脱敏设置
    let redacted = ctx.with(|c| c.settings.redacted());
    if let Ok(text) = serde_json::to_string_pretty(&redacted) {
        if crate::settings::write_atomic(&out_dir.join("settings.json"), text.as_bytes()).is_ok() {
            files.push("settings.json".to_string());
        }
    }

    // 3. 环境说明
    let env = collect_environment(app, &iso);
    let text = diagnostics_environment_text(&env);
    if crate::settings::write_atomic(&out_dir.join("environment.txt"), text.as_bytes()).is_ok() {
        files.push("environment.txt".to_string());
    }

    if files.is_empty() {
        return reply::write();
    }
    serde_json::json!({
        "ok": true,
        "path": out_dir.to_string_lossy(),
        "files": files,
    })
}

/// 收集环境信息。
#[must_use]
pub fn collect_environment(app: &AppHandle, iso: &str) -> DiagnosticsEnvironment {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return DiagnosticsEnvironment::default();
    };
    ctx.with(|c| DiagnosticsEnvironment {
        created_at: iso.to_string(),
        app_version: ctx.app_version().to_string(),
        platform: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        locale: c.i18n.lang().to_string(),
        user_data: ctx.paths().user_data.to_string_lossy().into_owned(),
        hs_path: Some(c.hs_install_dir.clone()).filter(|s| !s.is_empty()),
        logs_dir: c.watcher_logs_dir.clone(),
        hs_window_mode: c
            .hs_window_vm
            .as_ref()
            .and_then(|w| w.mode)
            .map(|m| format!("{m:?}").to_lowercase()),
        // Tauri 版不再有侧车进程（规格 §2.4）
        memory_impl: "in-process (hm-memory lib)".to_string(),
        secret_backend: c.settings.secret_backend().to_string(),
        versions: vec![
            ("tauri".to_string(), tauri::VERSION.to_string()),
            (
                "updateRepo".to_string(),
                if ctx.update_repo().is_empty() {
                    "(unconfigured)".to_string()
                } else {
                    ctx.update_repo().to_string()
                },
            ),
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::{diagnostics_dir_name, diagnostics_environment_text, DiagnosticsEnvironment};

    #[test]
    fn dir_name_is_filesystem_safe() {
        assert_eq!(
            diagnostics_dir_name("2026-09-19T08:07:06.005Z"),
            "hearthmate-diagnostics-2026-09-19T08-07-06-005Z"
        );
        assert!(!diagnostics_dir_name("2026-09-19T08:07:06.005Z").contains(':'));
    }

    #[test]
    fn environment_text_has_every_field_and_placeholders() {
        let env = DiagnosticsEnvironment {
            created_at: "T".to_string(),
            app_version: "0.9.0".to_string(),
            platform: "windows".to_string(),
            arch: "x86_64".to_string(),
            locale: "zh-CN".to_string(),
            user_data: r"C:\Users\me\AppData\Roaming\HearthMate".to_string(),
            hs_path: None,
            logs_dir: None,
            hs_window_mode: None,
            memory_impl: "in-process".to_string(),
            secret_backend: "windows-credential-manager".to_string(),
            versions: vec![("tauri".to_string(), "2.11.5".to_string())],
        };
        let text = diagnostics_environment_text(&env);
        assert!(text.contains("appVersion     0.9.0"));
        assert!(text.contains("platform       windows x86_64"));
        assert!(text.contains("hsPath         (not found)"));
        assert!(text.contains("logsDir        (not found)"));
        assert!(text.contains("hsWindowMode   (untracked)"));
        assert!(text.contains("secrets        windows-credential-manager"));
        assert!(text.contains("tauri          2.11.5"));
        assert!(text.ends_with('\n'));
    }

    /// 诊断包不该泄露密钥：设置走 redact_settings，这里锁住那条口径。
    #[test]
    fn redacted_settings_carry_no_secret() {
        let redacted = crate::settings::redact_settings(serde_json::json!({
            "obsPassword": "hunter2",
            "twitchOauth": "oauth:abcdef",
            "hsPath": r"C:\HS"
        }));
        let text = serde_json::to_string(&redacted).expect("序列化");
        assert!(!text.contains("hunter2"));
        assert!(!text.contains("abcdef"));
        assert!(text.contains(r"C:\\HS"), "安装路径是用户要给我们看的，保留");
    }
}
