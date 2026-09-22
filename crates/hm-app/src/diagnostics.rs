//! 诊断包导出（`logFile.ts` 的第二半 + `mainIpcHandlers` 的 `export-diagnostics`，M1）。
//!
//! 产物是一个文件夹：滚动日志若干份 + 脱敏设置 + 环境说明。整包先写同目录临时文件夹，
//! 完成后用 rename 原子发布，调用方不会看到半包。
//! **脱敏是硬要求**：日志即使落盘时已经脱敏，导出仍再过一次
//! [`crate::logging::redact_log_text`]；设置先走 [`crate::settings::redact_settings`]，
//! 序列化后再过同一道文本兜底；环境说明同样过一次（EN-12：主目录前缀换成 `<HOME>`）。

use serde_json::Value;
use std::path::{Path, PathBuf};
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
    let final_name = diagnostics_dir_name(&iso);
    let logs = if let Some(handle) = ctx.logger() {
        let (dir, names) = match handle.lock() {
            Ok(lg) => (lg.dir().to_path_buf(), lg.files()),
            Err(p) => {
                let lg = p.into_inner();
                (lg.dir().to_path_buf(), lg.files())
            }
        };
        names
            .into_iter()
            .map(|name| (dir.join(&name), name))
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let redacted = ctx.with(|c| c.settings.redacted());
    let env = collect_environment(app, &iso);
    let environment = diagnostics_environment_text(&env);
    match publish_diagnostics_dir(dest, &final_name, |temp| {
        write_diagnostics_payload(temp, &logs, &redacted, &environment)
    }) {
        Ok((out_dir, files)) => serde_json::json!({
            "ok": true,
            "path": out_dir.to_string_lossy(),
            "files": files,
        }),
        Err(e) => {
            tracing::warn!("[diag] 导出失败：{e}");
            reply::write()
        }
    }
}

/// 在目标目录旁写临时目录，再用同卷 rename 原子发布。
fn publish_diagnostics_dir<T>(
    parent: &Path,
    final_name: &str,
    populate: impl FnOnce(&Path) -> std::io::Result<T>,
) -> std::io::Result<(PathBuf, T)> {
    let final_dir = parent.join(final_name);
    let temp_dir = parent.join(format!(".{final_name}.tmp"));
    std::fs::create_dir(&temp_dir)?;
    let payload = match populate(&temp_dir) {
        Ok(payload) => payload,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&temp_dir);
            return Err(e);
        }
    };
    if let Err(e) = std::fs::rename(&temp_dir, &final_dir) {
        let _ = std::fs::remove_dir_all(&temp_dir);
        return Err(e);
    }
    Ok((final_dir, payload))
}

/// 把诊断内容写进尚未发布的临时目录；单个可选文件失败不阻断其它文件。
fn write_diagnostics_payload(
    out_dir: &Path,
    logs: &[(PathBuf, String)],
    redacted_settings: &Value,
    environment: &str,
) -> std::io::Result<Vec<String>> {
    let mut files = Vec::new();
    for (source, name) in logs {
        let Ok(text) = std::fs::read_to_string(source) else {
            continue;
        };
        let safe = crate::logging::redact_log_text(&text);
        if std::fs::write(out_dir.join(name), safe).is_ok() {
            files.push(name.clone());
        }
    }

    let text = serde_json::to_string_pretty(redacted_settings)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let safe = crate::logging::redact_log_text(&text);
    std::fs::write(out_dir.join("settings.redacted.json"), safe)?;
    files.push("settings.redacted.json".to_string());

    // EN-12：userData / logsDir 等路径里的主目录前缀换成 `<HOME>`
    std::fs::write(
        out_dir.join("environment.txt"),
        crate::logging::redact_log_text(environment),
    )?;
    files.push("environment.txt".to_string());
    Ok(files)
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
    use super::{
        diagnostics_dir_name, diagnostics_environment_text, publish_diagnostics_dir,
        write_diagnostics_payload, DiagnosticsEnvironment,
    };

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

    #[test]
    fn payload_uses_expected_name_and_redacts_logs_again() {
        let dir = tempfile::tempdir().expect("临时目录");
        let source = dir.path().join("source.log");
        std::fs::write(&source, "oauth:secret http://127.0.0.1/?token=deadbeef")
            .expect("写日志夹具");
        let out = dir.path().join("out");
        std::fs::create_dir(&out).expect("建输出目录");
        let settings = serde_json::json!({ "note": "url?token=still-secret" });
        let files = write_diagnostics_payload(
            &out,
            &[(source, "hearthmate.log".to_string())],
            &settings,
            "environment",
        )
        .expect("写诊断包");
        assert!(files.contains(&"settings.redacted.json".to_string()));
        assert!(!out.join("settings.json").exists());
        let log = std::fs::read_to_string(out.join("hearthmate.log")).expect("读导出日志");
        assert_eq!(log, "oauth:*** http://127.0.0.1/?token=***");
        let settings =
            std::fs::read_to_string(out.join("settings.redacted.json")).expect("读脱敏设置");
        assert!(!settings.contains("still-secret"));
        assert!(settings.contains("token=***"));
    }

    /// EN-12：environment.txt 与设置里的主目录前缀换成 `<HOME>`（REVIEW §4.5 #7「脱敏后无绝对路径」）。
    #[test]
    fn payload_replaces_home_prefix_in_environment_and_settings() {
        let dir = tempfile::tempdir().expect("临时目录");
        let out = dir.path().join("out");
        std::fs::create_dir(&out).expect("建输出目录");
        let env = DiagnosticsEnvironment {
            user_data: r"C:\Users\alice\AppData\Roaming\HearthMate".to_string(),
            hs_path: Some(r"D:\Games\Hearthstone".to_string()),
            logs_dir: Some(r"C:\Users\alice\AppData\Local\Blizzard\Hearthstone\Logs".to_string()),
            ..DiagnosticsEnvironment::default()
        };
        let settings = serde_json::json!({ "skinImage": r"C:\Users\alice\Pictures\bg.png" });
        write_diagnostics_payload(&out, &[], &settings, &diagnostics_environment_text(&env))
            .expect("写诊断包");
        let text = std::fs::read_to_string(out.join("environment.txt")).expect("读环境");
        assert!(!text.contains("alice"), "{text}");
        assert!(text.contains(r"userData       <HOME>\AppData\Roaming\HearthMate"));
        assert!(text.contains(r"logsDir        <HOME>\AppData\Local"));
        assert!(text.contains(r"hsPath         D:\Games\Hearthstone"));
        let settings =
            std::fs::read_to_string(out.join("settings.redacted.json")).expect("读脱敏设置");
        assert!(!settings.contains("alice"), "{settings}");
        assert!(settings.contains("<HOME>"));
    }

    #[test]
    fn directory_is_published_by_rename_and_failed_temp_is_cleaned() {
        let parent = tempfile::tempdir().expect("临时目录");
        let final_name = "hearthmate-diagnostics-T";
        let final_dir = parent.path().join(final_name);
        let (published, marker) = publish_diagnostics_dir(parent.path(), final_name, |temp| {
            assert!(!final_dir.exists(), "填充期间不能暴露最终目录");
            std::fs::write(temp.join("marker"), b"complete")?;
            Ok(7)
        })
        .expect("原子发布");
        assert_eq!(published, final_dir);
        assert_eq!(marker, 7);
        assert_eq!(
            std::fs::read(published.join("marker")).expect("读发布文件"),
            b"complete"
        );
        assert!(!parent.path().join(format!(".{final_name}.tmp")).exists());

        let failed_name = "hearthmate-diagnostics-failed";
        let failed = publish_diagnostics_dir(parent.path(), failed_name, |temp| {
            std::fs::write(temp.join("partial"), b"partial")?;
            Err::<(), _>(std::io::Error::other("boom"))
        });
        assert!(failed.is_err());
        assert!(!parent.path().join(failed_name).exists());
        assert!(!parent.path().join(format!(".{failed_name}.tmp")).exists());
    }
}
