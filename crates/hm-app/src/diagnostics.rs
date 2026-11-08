//! 诊断包导出（`logFile.ts` 的第二半 + `mainIpcHandlers` 的 `export-diagnostics`，M1）。
//!
//! 产物是一个文件夹：滚动日志若干份 + 脱敏设置 + 环境说明 + 状态快照
//! （`state.redacted.json`：HsVM 与 memReader，EN-05；验收计划 §2.2 E 看 `hoverCardId`、
//! §5 Q6 看 `hs.memReader.arenaDeckFrameStats`）。整包先写同目录临时文件夹，
//! 完成后用 rename 原子发布，调用方不会看到半包。
//! **脱敏是硬要求**：日志即使落盘时已经脱敏，导出仍再过一次
//! [`crate::logging::redact_log_text`]；设置先走 [`hm_domain::settings_rules::redact_settings`]，
//! 序列化后再过同一道文本兜底；环境说明同样过一次（EN-12：主目录前缀换成 `<HOME>`）。

use serde_json::Value;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager as _};

use crate::context::AppContext;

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

/* ─────────────────────── state.redacted.json（EN-05） ─────────────────────── */

/// 诊断快照的文件名。
pub const STATE_SNAPSHOT_FILE: &str = "state.redacted.json";
/// BattleTag 的占位符。
pub const BATTLE_TAG_PLACEHOLDER: &str = "<BattleTag>";
/// 玩家名类字段的占位符。
pub const NAME_PLACEHOLDER: &str = "<redacted>";

/// 值整体换成 [`NAME_PLACEHOLDER`] 的键：玩家名 / 对手名 / 战网名 / 官方榜 MMR。
/// 与主播模式出口脱敏（`hm_domain::streamer::mask_opponent_names`）剥掉的是同一批东西，
/// 只是诊断包**不看开关**——包是要发给别人的，一律按主播模式开启的口径处理。
const NAME_KEYS: &[&str] = &[
    "playerName",
    "oppName",
    "opponentName",
    "myName",
    "localPlayerName",
    "battleTag",
    "oppMmr",
];

/// 值整体换成 `***` 的键：凡是名字里带这些片段的（大小写不敏感）。
const SECRET_KEY_PARTS: &[&str] = &["password", "token", "oauth", "secret", "apikey"];

fn is_secret_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    SECRET_KEY_PARTS.iter().any(|p| lower.contains(p))
}

/// BattleTag 名字部分允许的字符（战网规则：字母数字，含非 ASCII）。
fn is_tag_name_char(c: char) -> bool {
    c.is_alphanumeric()
}

/// 文本里的 `名字#1234`（3–8 位数字）换成 [`BATTLE_TAG_PLACEHOLDER`]。
/// `#` 前没有名字（`#123456` 色值、`#1` 序号）不动。
#[must_use]
pub fn mask_battle_tags(text: &str) -> String {
    if !text.contains('#') {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut emitted = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '#' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            let digits = j - i - 1;
            let boundary = j == chars.len() || !chars[j].is_alphanumeric();
            let mut k = i;
            while k > emitted && is_tag_name_char(chars[k - 1]) {
                k -= 1;
            }
            if (3..=8).contains(&digits) && boundary && k < i {
                out.extend(&chars[emitted..k]);
                out.push_str(BATTLE_TAG_PLACEHOLDER);
                emitted = j;
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out.extend(&chars[emitted..]);
    out
}

/// 单个字符串的脱敏：密钥三形态 + 主目录前缀（[`crate::logging::redact_log_text`]）
/// → BattleTag → 已知玩家名（本机玩家名不一定带 `#`，逐个按原文替换）。
fn redact_state_string(s: &str, known_names: &[String]) -> String {
    let mut out = mask_battle_tags(&crate::logging::redact_log_text(s));
    for name in known_names.iter().filter(|n| n.chars().count() >= 2) {
        if out.contains(name.as_str()) {
            out = out.replace(name.as_str(), NAME_PLACEHOLDER);
        }
    }
    out
}

/// 诊断快照整棵树脱敏（EN-05）：键名命中玩家名 / 密钥的整值替换，其余字符串逐个过
/// [`redact_state_string`]。在 `Value` 层做而不是序列化后做，Windows 路径的反斜杠
/// 不会先被 JSON 转义成 `\\` 再去匹配。
#[must_use]
pub fn redact_state_value(value: Value, known_names: &[String]) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| {
                    let v = if v.is_null() {
                        v
                    } else if NAME_KEYS.iter().any(|n| n.eq_ignore_ascii_case(&k)) {
                        Value::from(NAME_PLACEHOLDER)
                    } else if is_secret_key(&k) {
                        Value::from("***")
                    } else {
                        redact_state_value(v, known_names)
                    };
                    (k, v)
                })
                .collect(),
        ),
        Value::Array(list) => Value::Array(
            list.into_iter()
                .map(|v| redact_state_value(v, known_names))
                .collect(),
        ),
        Value::String(s) => Value::String(redact_state_string(&s, known_names)),
        other => other,
    }
}

/// 快照的原始内容（脱敏前）。
#[derive(Debug, Clone, Default)]
pub struct DiagnosticsState {
    pub created_at: String,
    pub app_version: String,
    /// 导出时主播模式开关（只作记录；脱敏不看它）
    pub streamer_mode: bool,
    /// `HsVM` 全量（含 `memReader`：`arenaDeckFrameStats`、`hoverCardId` 等）
    pub hs: Value,
    /// `renderer-log` 通道计数（EN-07）
    pub renderer_log: Value,
    /// 最近一次发布的 `arenaDeckFrameStats`（不随 `memReader` 断开而消失；Q6 取证用）
    pub arena_deck_frame_stats: Value,
    /// 状态流快照（审阅 A08，[`crate::state::FrameChannels::diagnostics`]）：各窗订阅的在途 / 确认账、
    /// 停写 / 待整份重发 / 降级，外加各窗跨订阅遗留字节。键是窗口 label，值全是计数与布尔，无隐私
    pub state_stream: Value,
    /// 持久化队列的容量、积压、高水位与等待时间；只有计数，不含战绩或玩家信息。
    pub persistence_queue: Value,
    /// 回放准入、合并、实际执行与等待者的计数；不含战绩键或回放内容。
    pub replay_queue: Value,
    /// 需要按原文替换的玩家名（本机 BattleTag 等）
    pub known_names: Vec<String>,
}

/// 组装并脱敏 `state.redacted.json` 的内容。
#[must_use]
pub fn diagnostics_state_json(state: &DiagnosticsState) -> Value {
    let raw = serde_json::json!({
        "createdAt": state.created_at,
        "appVersion": state.app_version,
        "streamerMode": state.streamer_mode,
        "hs": state.hs,
        "rendererLog": state.renderer_log,
        "arenaDeckFrameStats": state.arena_deck_frame_stats,
        "stateStream": state.state_stream,
        "persistenceQueue": state.persistence_queue,
        "replayQueue": state.replay_queue,
    });
    redact_state_value(raw, &state.known_names)
}

/// 采一份诊断快照（与 `get-state` 同口径）：数据面、引擎侧与状态流帧表锁外先采（S5：引擎只取引擎锁；
/// 帧表锁不在 `Ctx` 锁内取），`HsVM` 在 `Ctx` 锁内组装。
fn collect_state(
    ctx: &AppContext,
    iso: &str,
    persister: Option<&crate::engine_persist::DrainPersister>,
) -> Value {
    let engine = ctx.engine().snapshot();
    let data = crate::app::DataPlane::collect(ctx, &engine);
    // 限流闸与帧计数都住在上下文 / 存储里（C1-10），锁外先取好
    // 直接借上下文里的闸取快照，diagnostics 不向上引用 ipc（WP-2C B4）
    let renderer_log = ctx.renderer_log_gate(|g| g.stats());
    // 下面几处序列化的都是只含字符串键与数值字段的计数结构，失败不了；`null` 只表示「没有这一项」
    let arena_deck_frame_stats = data
        .arena_deck_frame_stats
        .as_ref()
        .map_or(Value::Null, |s| {
            serde_json::to_value(s).expect("竞技场卡组帧计数按字符串键")
        });
    // 诊断字段与用于脱敏的名字来自同一次完整发布。
    let engine_hs = &engine.hs;
    let (my_name, opp_name) = (
        engine.local_player_name.clone(),
        engine.snapshot.opp.name.clone(),
    );
    // 审阅 A08：状态流的在途 / 停写 / 遗留（帧表锁单独取、马上放）
    let state_stream = ctx.frame_channels().diagnostics();
    let persistence_queue = persister.map_or(Value::Null, |p| {
        serde_json::to_value(p.stats()).expect("持久化队列计数只有数值字段")
    });
    let replay_queue =
        serde_json::to_value(ctx.replay_gate().stats()).expect("回放闸计数只有数值字段");
    let (streamer_mode, settings) = ctx.read_settings(|c| {
        (
            c.settings.flag("streamerMode"),
            crate::settings_state::HsSettings::of(&c.settings),
        )
    });
    let state = ctx.with(|c| {
        let mut known_names: Vec<String> = my_name.into_iter().collect();
        if let Some(opp) = opp_name {
            known_names.push(opp);
        }
        DiagnosticsState {
            created_at: iso.to_string(),
            app_version: ctx.app_version().to_string(),
            streamer_mode,
            hs: serde_json::to_value(crate::app::build_hs_vm_with(c, &settings, engine_hs, &data))
                .expect("HsVM 是契约结构体，与状态帧同一份序列化"),
            renderer_log,
            arena_deck_frame_stats,
            state_stream,
            persistence_queue,
            replay_queue,
            known_names,
        }
    });
    diagnostics_state_json(&state)
}

/// 导出到 `dest/<诊断目录名>/`（TS `export-diagnostics` 的主体）。
///
/// 返回 IPC 回包（契约 `hm_contract::ipc::DiagnosticsExportReply`，WASM 批 0 ①）：成功 `{ ok:true, path, files }`，
/// 失败 `{ ok:false, error:'write' }`（宿主状态没装配好时 `unavailable`）。
pub fn export(app: &AppHandle, dest: &std::path::Path) -> hm_contract::ipc::DiagnosticsExportReply {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return hm_contract::ipc::DiagnosticsExportReply::failed(
            hm_contract::ipc::IpcErrorCode::Unavailable,
        );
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
    // E1-09：诊断包那份另对 proxyUrl / obsUrl 的账号密码打码（广播给渲染层的那份不动）
    let redacted = hm_domain::settings_rules::redact_settings_for_diagnostics(
        ctx.read_settings(|c| c.settings.redacted()),
    );
    let env = collect_environment(app, &iso);
    let environment = diagnostics_environment_text(&env);
    let persister = app.try_state::<crate::engine_persist::DrainPersister>();
    let state = collect_state(&ctx, &iso, persister.as_deref());
    match publish_diagnostics_dir(dest, &final_name, |temp| {
        write_diagnostics_payload(temp, &logs, &redacted, &environment, &state)
    }) {
        Ok((out_dir, files)) => hm_contract::ipc::DiagnosticsExportReply::exported(
            out_dir.to_string_lossy().into_owned(),
            files,
        ),
        Err(e) => {
            tracing::warn!("[diag] 导出失败：{e}");
            hm_contract::ipc::DiagnosticsExportReply::failed(hm_contract::ipc::IpcErrorCode::Write)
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
            discard_temp_dir(&temp_dir);
            return Err(e);
        }
    };
    if let Err(e) = std::fs::rename(&temp_dir, &final_dir) {
        discard_temp_dir(&temp_dir);
        return Err(e);
    }
    Ok((final_dir, payload))
}

/// 没发布成的临时目录收掉；删不掉只记日志。
fn discard_temp_dir(dir: &Path) {
    hm_data::fs::removal_logged(
        dir,
        "[diag] 删除没发布的临时目录",
        std::fs::remove_dir_all(dir),
    );
}

/// 把诊断内容写进尚未发布的临时目录；单个可选文件失败不阻断其它文件。
fn write_diagnostics_payload(
    out_dir: &Path,
    logs: &[(PathBuf, String)],
    redacted_settings: &Value,
    environment: &str,
    state: &Value,
) -> std::io::Result<Vec<String>> {
    let mut files = Vec::new();
    // 收不进来的日志列在 environment.txt 末尾：拿到诊断包的人知道缺了哪份、为什么缺
    let mut missing = Vec::new();
    for (source, name) in logs {
        // B4-13：按字节读、有损解码——日志尾行被截在多字节字符中间（进程被杀 / 正在写）时，
        // 旧实现 `read_to_string` 整份跳过，诊断包里偏偏缺了出事那份日志（TS 是二进制复制）
        let bytes = match std::fs::read(source) {
            Ok(bytes) => bytes,
            Err(e) => {
                tracing::warn!("[diag] 日志 {name} 读不出，诊断包里缺这一份：{e}");
                missing.push(format!("{name}（读取失败：{e}）"));
                continue;
            }
        };
        let text = String::from_utf8_lossy(&bytes);
        let safe = crate::logging::redact_log_text(&text);
        match std::fs::write(out_dir.join(name), safe) {
            Ok(()) => files.push(name.clone()),
            Err(e) => {
                tracing::warn!("[diag] 日志 {name} 写不进诊断包：{e}");
                missing.push(format!("{name}（写入失败：{e}）"));
            }
        }
    }

    let text = serde_json::to_string_pretty(redacted_settings)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let safe = crate::logging::redact_log_text(&text);
    std::fs::write(out_dir.join("settings.redacted.json"), safe)?;
    files.push("settings.redacted.json".to_string());

    let mut environment = environment.to_string();
    if !missing.is_empty() && !environment.ends_with('\n') {
        environment.push('\n');
    }
    for item in &missing {
        environment.push_str(&format!("{:<14} {item}\n", "missingFile"));
    }
    // EN-12：userData / logsDir 等路径里的主目录前缀换成 `<HOME>`
    std::fs::write(
        out_dir.join("environment.txt"),
        crate::logging::redact_log_text(&environment),
    )?;
    files.push("environment.txt".to_string());

    // EN-05：HsVM + memReader 快照。`state` 已在 Value 层脱敏（diagnostics_state_json），
    // 这里只是序列化；可选文件，失败不阻断整包
    if !state.is_null() {
        if let Ok(text) = serde_json::to_string_pretty(state) {
            if std::fs::write(out_dir.join(STATE_SNAPSHOT_FILE), text).is_ok() {
                files.push(STATE_SNAPSHOT_FILE.to_string());
            }
        }
    }
    Ok(files)
}

/// 收集环境信息。
#[must_use]
pub fn collect_environment(app: &AppHandle, iso: &str) -> DiagnosticsEnvironment {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return DiagnosticsEnvironment::default();
    };
    let (locale, secret_backend) = ctx.read_settings(|c| {
        (
            c.i18n.lang().to_string(),
            c.settings.secret_backend().to_string(),
        )
    });
    ctx.with(|c| DiagnosticsEnvironment {
        created_at: iso.to_string(),
        app_version: ctx.app_version().to_string(),
        platform: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        locale,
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
        secret_backend,
        versions: environment_versions(ctx.update_repo()),
    })
}

/// 环境说明末尾的版本 / 实现行：tauri 版本、更新仓库、进程级 TLS 加密实现（IR2-J-07：出网与
/// OBS `wss://` 用的是哪套 rustls 加密实现，排查中间盒握手问题时要看）、出网代理口径（IR2-D-02：
/// 「跟随系统」这次走的是 WPAD、PAC、固定代理还是直连，见 [`crate::system_proxy::proxy_route_report`]）。
#[must_use]
pub fn environment_versions(update_repo: &str) -> Vec<(String, String)> {
    vec![
        ("tauri".to_string(), tauri::VERSION.to_string()),
        (
            "updateRepo".to_string(),
            if update_repo.is_empty() {
                "(unconfigured)".to_string()
            } else {
                update_repo.to_string()
            },
        ),
        (
            "tlsProvider".to_string(),
            crate::tls::process_crypto_provider_name().to_string(),
        ),
        (
            "proxyRoute".to_string(),
            crate::system_proxy::proxy_route_report(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::{
        diagnostics_dir_name, diagnostics_environment_text, diagnostics_state_json,
        environment_versions, mask_battle_tags, publish_diagnostics_dir, redact_state_value,
        write_diagnostics_payload, DiagnosticsEnvironment, DiagnosticsState,
        BATTLE_TAG_PLACEHOLDER, NAME_PLACEHOLDER, STATE_SNAPSHOT_FILE,
    };

    /// IR2-J-07：环境说明记进程级 TLS 加密实现（启动时装的 aws-lc-rs；没走 `run()` 时如实写 none /
    /// preinstalled）。先装一次，免得与并行的用例抢着装而读到中间态。
    #[test]
    fn environment_versions_record_tls_provider() {
        let installed = crate::tls::install_process_crypto_provider();
        let versions = environment_versions("");
        let tls = versions
            .iter()
            .find(|(k, _)| k == "tlsProvider")
            .map(|(_, v)| v.as_str());
        assert_eq!(tls, Some(installed));
        assert_eq!(installed, crate::tls::TLS_PROVIDER_AWS_LC_RS);
        assert!(versions
            .iter()
            .any(|(k, v)| k == "updateRepo" && v == "(unconfigured)"));
        let text = diagnostics_environment_text(&DiagnosticsEnvironment {
            versions,
            ..DiagnosticsEnvironment::default()
        });
        assert!(text.contains("tlsProvider"), "{text}");
    }

    /// IR2-D-02：环境说明带出网代理口径（真机排查「跟随系统」走了 PAC / WPAD / 固定代理 / 直连）。
    #[test]
    fn environment_versions_record_proxy_route() {
        let versions = environment_versions("");
        let route = versions
            .iter()
            .find(|(k, _)| k == "proxyRoute")
            .map(|(_, v)| v.clone())
            .expect("有 proxyRoute 行");
        assert!(!route.is_empty());
        let text = diagnostics_environment_text(&DiagnosticsEnvironment {
            versions,
            ..DiagnosticsEnvironment::default()
        });
        assert!(text.contains("proxyRoute"), "{text}");
    }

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
        let redacted = hm_domain::settings_rules::redact_settings(serde_json::json!({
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
            &serde_json::Value::Null,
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

    /// B4-13：尾行被截在多字节字符中间的日志照样进诊断包（有损解码）——旧实现
    /// `read_to_string` 整份跳过，偏偏缺了出事那份日志。
    #[test]
    fn payload_keeps_logs_with_a_torn_utf8_tail() {
        let dir = tempfile::tempdir().expect("临时目录");
        let source = dir.path().join("source.log");
        let mut bytes = "[warn] 第一行\n[error] 第二行".as_bytes().to_vec();
        bytes.extend_from_slice(&"截断".as_bytes()[..4]); // 截在「断」的中间
        std::fs::write(&source, &bytes).expect("写日志夹具");
        let out = dir.path().join("out");
        std::fs::create_dir(&out).expect("建输出目录");
        let files = write_diagnostics_payload(
            &out,
            &[(source, "hearthmate.log".to_string())],
            &serde_json::json!({}),
            "environment",
            &serde_json::Value::Null,
        )
        .expect("写诊断包");
        assert!(files.contains(&"hearthmate.log".to_string()), "{files:?}");
        let log = std::fs::read_to_string(out.join("hearthmate.log")).expect("读导出日志");
        assert!(log.contains("第二行"));
    }

    /// TD-E-09：读不出的日志不阻断整包，但要在 environment.txt 末尾写明缺了哪一份。
    #[test]
    fn payload_lists_logs_it_could_not_copy() {
        let dir = tempfile::tempdir().expect("临时目录");
        let present = dir.path().join("present.log");
        std::fs::write(&present, "[info] ok").expect("写日志夹具");
        let out = dir.path().join("out");
        std::fs::create_dir(&out).expect("建输出目录");
        let files = write_diagnostics_payload(
            &out,
            &[
                (dir.path().join("gone.log"), "hearthmate.1.log".to_string()),
                (present, "hearthmate.log".to_string()),
            ],
            &serde_json::json!({}),
            "environment",
            &serde_json::Value::Null,
        )
        .expect("写诊断包");
        assert!(files.contains(&"hearthmate.log".to_string()), "{files:?}");
        assert!(
            !files.contains(&"hearthmate.1.log".to_string()),
            "{files:?}"
        );
        let text = std::fs::read_to_string(out.join("environment.txt")).expect("读环境");
        assert!(
            text.starts_with("environment\nmissingFile    hearthmate.1.log（读取失败："),
            "{text}"
        );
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
        write_diagnostics_payload(
            &out,
            &[],
            &settings,
            &diagnostics_environment_text(&env),
            &serde_json::Value::Null,
        )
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

    /// EN-05：诊断包带 state.redacted.json——HsVM 与 memReader（含 `arenaDeckFrameStats`、
    /// `hoverCardId`）原样在，BattleTag / 玩家名 / 密钥 / 主目录路径都不在。
    #[test]
    fn payload_writes_redacted_state_snapshot() {
        let dir = tempfile::tempdir().expect("临时目录");
        let out = dir.path().join("out");
        std::fs::create_dir(&out).expect("建输出目录");
        let hs = serde_json::json!({
            "hsPath": r"C:\Users\alice\Games\Hearthstone",
            "logsDir": r"C:\Users\alice\AppData\Local\Blizzard\Hearthstone\Logs",
            "memReader": {
                "attached": true,
                "hoverCardId": "CORE_CS2_029",
                "arenaMiss": "read failed for Alice#1234 at /home/alice/x",
                "arenaDeckFrameStats": { "run:nonEmpty:DRAFT": { "frames": 3 } },
            },
            "storeIssues": [{
                "store": "matches",
                "detail": "Bob#99887 corrupt; LocalHero last seen",
                "backup": r"C:\Users\alice\AppData\Roaming\HearthMate\matches.corrupt-1.json",
            }],
            "playerName": "MyName#5555",
            "obsPassword": "hunter2",
            "note": "url?token=deadbeef color #123456",
        });
        let state = DiagnosticsState {
            created_at: "T".to_string(),
            app_version: "0.9.0".to_string(),
            streamer_mode: false,
            hs,
            renderer_log: serde_json::json!({ "accepted": 1, "dropped": 2 }),
            arena_deck_frame_stats: serde_json::json!({ "run:nonEmpty:DRAFT": { "frames": 3 } }),
            state_stream: serde_json::json!({
                "windows": { "overlay": {
                    "sub": 2, "sent": 40, "acked": 12, "unacked": 28, "inflightBytes": 65_536,
                    "stalled": true, "needResync": true, "stalls": 1, "degraded": false,
                } },
                "orphaned": { "panel-deck": { "bytes": 4096, "degraded": false } },
            }),
            persistence_queue: serde_json::json!({ "capacityMessages": 128, "queuedMessages": 3 }),
            replay_queue: serde_json::json!({ "inFlight": 8, "active": 2, "busy": 56 }),
            known_names: vec!["LocalHero".to_string()],
        };
        let files = write_diagnostics_payload(
            &out,
            &[],
            &serde_json::json!({}),
            "env",
            &diagnostics_state_json(&state),
        )
        .expect("写诊断包");
        assert!(
            files.contains(&STATE_SNAPSHOT_FILE.to_string()),
            "{files:?}"
        );
        let text = std::fs::read_to_string(out.join(STATE_SNAPSHOT_FILE)).expect("读快照");
        for leaked in [
            "alice",
            "Alice#1234",
            "Bob#99887",
            "MyName",
            "hunter2",
            "deadbeef",
            "LocalHero",
        ] {
            assert!(!text.contains(leaked), "{leaked} 泄露：{text}");
        }
        let v: serde_json::Value = serde_json::from_str(&text).expect("合法 JSON");
        let mem = &v["hs"]["memReader"];
        assert_eq!(v["persistenceQueue"]["queuedMessages"], 3);
        assert_eq!(v["replayQueue"], state.replay_queue);
        assert_eq!(mem["hoverCardId"], "CORE_CS2_029");
        assert_eq!(
            mem["arenaDeckFrameStats"]["run:nonEmpty:DRAFT"]["frames"],
            3
        );
        assert_eq!(v["arenaDeckFrameStats"]["run:nonEmpty:DRAFT"]["frames"], 3);
        assert_eq!(v["rendererLog"]["dropped"], 2);
        // 审阅 A08：状态流快照只有窗口 label、计数与布尔，原样进包
        assert_eq!(
            v["stateStream"]["windows"]["overlay"]["inflightBytes"],
            65_536
        );
        assert_eq!(v["stateStream"]["windows"]["overlay"]["stalled"], true);
        assert_eq!(v["stateStream"]["orphaned"]["panel-deck"]["bytes"], 4096);
        assert_eq!(v["streamerMode"], false);
        assert_eq!(v["hs"]["playerName"], NAME_PLACEHOLDER);
        assert_eq!(v["hs"]["obsPassword"], "***");
        assert_eq!(
            v["hs"]["logsDir"],
            r"<HOME>\AppData\Local\Blizzard\Hearthstone\Logs"
        );
        assert_eq!(
            mem["arenaMiss"],
            format!("read failed for {BATTLE_TAG_PLACEHOLDER} at <HOME>/x")
        );
        assert_eq!(v["hs"]["note"], "url?token=*** color #123456");
    }

    /// 审阅 A08：诊断快照从上下文的帧表取状态流——停写中的窗口、待整份重发在包里看得见；没有订阅时是空表。
    #[test]
    fn collected_state_carries_state_stream_snapshot() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ctx = crate::context::test_context(dir.path());
        let empty = super::collect_state(&ctx, "T", None);
        assert!(empty["persistenceQueue"].is_null());
        assert_eq!(
            empty["stateStream"],
            serde_json::json!({ "windows": {}, "orphaned": {} })
        );
        let (overlay, _got) = crate::test_support::capture_channel();
        assert!(ctx.frame_channels().subscribe("overlay", overlay).is_none());
        assert!(ctx.frame_channels().stall("overlay", "渲染进程未响应"));
        let v = super::collect_state(&ctx, "T", None);
        let w = &v["stateStream"]["windows"]["overlay"];
        assert_eq!(w["stalled"], true, "{v}");
        assert_eq!(w["needResync"], true);
        assert_eq!(w["stalls"], 1);
        assert_eq!(w["inflightBytes"], 0);
    }

    #[test]
    fn collected_state_reports_replay_pressure_without_waiting_or_exposing_keys() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ctx = crate::context::test_context(dir.path());
        let replay_gate = ctx.replay_gate().clone();
        let (entered, started) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let caller = tauri::async_runtime::spawn(async move {
            replay_gate
                .run(
                    ("source:PrivateReplayKey".into(), "zh-CN".into(), 42),
                    move || {
                        entered.send(()).expect("开工报到");
                        wait.recv_timeout(std::time::Duration::from_secs(5))
                            .expect("释放回放任务");
                        hm_contract::ipc::IpcReply::failed(hm_contract::ipc::IpcErrorCode::NotFound)
                    },
                )
                .await
        });
        started
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("回放已开工");
        let pending = super::collect_state(&ctx, "T", None);
        release.send(()).expect("诊断没有等待业务体结束");
        tauri::async_runtime::block_on(caller)
            .expect("调用方")
            .expect("业务错误也正常回包");
        let queue = &pending["replayQueue"];
        assert_eq!(queue["maxConcurrent"], 2);
        assert_eq!(queue["maxFlights"], 8);
        assert_eq!(queue["inFlight"], 1);
        assert_eq!(queue["waiters"], 1);
        assert_eq!(queue["active"], 1);
        assert_eq!(queue["started"], 1);
        assert_eq!(queue["finished"], 0);
        assert!(queue
            .as_object()
            .unwrap()
            .values()
            .all(serde_json::Value::is_u64));
        assert!(!pending.to_string().contains("PrivateReplayKey"));
        let idle = super::collect_state(&ctx, "T", None);
        let queue = &idle["replayQueue"];
        assert_eq!(queue["inFlight"], 0);
        assert_eq!(queue["waiters"], 0);
        assert_eq!(queue["active"], 0);
        assert_eq!(queue["finished"], 1);
        assert_eq!(queue["panicked"], 0);
        assert_eq!(queue["peakActive"], 1);
        assert_eq!(queue["peakInFlight"], 1);
    }

    #[test]
    fn collected_state_reports_persistence_pressure_without_waiting_for_io() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ctx = crate::context::test_context(dir.path());
        let (entered, started) = std::sync::mpsc::channel();
        let (release, gate) = std::sync::mpsc::channel();
        let persister = crate::engine_persist::DrainPersister::spawn(|_| false, |_| {}, |_| {})
            .expect("持久化线程");
        persister
            .run_job(Box::new(move || {
                entered.send(()).unwrap();
                gate.recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
                false
            }))
            .unwrap_or_else(|_| panic!("慢 IO"));
        started
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        persister.send(Default::default()).expect("排队");
        let pending = super::collect_state(&ctx, "T", Some(&persister));
        release.send(()).unwrap();
        assert!(persister.flush(std::time::Duration::from_secs(5)));
        let queue = &pending["persistenceQueue"];
        assert_eq!(queue["capacityMessages"], 128);
        assert_eq!(queue["capacityEstimatedBytes"], 32 * 1024 * 1024);
        assert_eq!(queue["queuedMessages"], 1);
        assert!(queue["queuedEstimatedBytes"].as_u64().unwrap() > 0);
        assert_eq!(queue["producerHeldEstimatedBytes"], 0);
        assert_eq!(queue["oversizedWaiting"], 0);
        assert_eq!(queue["emptyDrainPending"], true);
        assert_eq!(queue["coalescedEmptyDrains"], 0);
        assert_eq!(queue["closed"], false);
    }

    #[test]
    fn battle_tags_are_masked_but_hex_colors_and_ordinals_are_not() {
        assert_eq!(mask_battle_tags("vs Alice#1234."), "vs <BattleTag>.");
        assert_eq!(
            mask_battle_tags("对手 张三#51234 胜"),
            "对手 <BattleTag> 胜"
        );
        assert_eq!(
            mask_battle_tags("#123456 #1 x#12 y#123456789"),
            "#123456 #1 x#12 y#123456789"
        );
        assert_eq!(mask_battle_tags("a#1234b"), "a#1234b");
        assert_eq!(mask_battle_tags("A#1234,B#5678"), "<BattleTag>,<BattleTag>");
    }

    /// 玩家名类键整值替换（大小写不敏感），null 保持 null；数组里逐项处理。
    #[test]
    fn state_value_redacts_name_keys_and_walks_arrays() {
        let v = redact_state_value(
            serde_json::json!({
                "OppName": "X",
                "bgHeroes": [{ "playerName": "Y" }, { "playerName": null }],
                "twitchOauth": "oauth:abc",
                "count": 3,
            }),
            &[],
        );
        assert_eq!(v["OppName"], NAME_PLACEHOLDER);
        assert_eq!(v["bgHeroes"][0]["playerName"], NAME_PLACEHOLDER);
        assert!(v["bgHeroes"][1]["playerName"].is_null());
        assert_eq!(v["twitchOauth"], "***");
        assert_eq!(v["count"], 3);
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
