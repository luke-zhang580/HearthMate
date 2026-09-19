//! 战绩 / 竞技场 / 备份导出（TS `registerMatchIpc` + `registerArenaIpc` + `registerExportIpc`）。
//!
//! 存储层在 hm-data（W1-stores）；本波次落 ACL、校验、文件对话框与返回形状。
//! 带文件对话框的几条统一走 `pick_save_file` / `pick_folder`（本模块私有），
//! 取消一律 [`reply::canceled`]。

// Tauri 的**异步**命令一旦带上 `State<'_, _>` 这样的生命周期参数，返回类型就必须是
// `Result<_, E>`（否则 `#[tauri::command]` 展开时借用活不过 future）。我们这几条命令
// 从不返回 `Err`——失败一律走 `reply::*` 的 `{ok:false,error}` 形状，与同步命令一致。
// 因此这里的 `Result<Value, ()>` 是纯粹的类型学噪声，显式豁免。
#![allow(clippy::result_unit_err)]
use serde_json::Value;
use tauri::{AppHandle, State, Window};
use tauri_plugin_dialog::DialogExt as _;

use crate::context::AppContext;
use crate::guard;
use crate::ipc::{reply, validate};

/* ───────────────────────────── 战绩 ───────────────────────────── */

/// 通道 `get-match-page`：分页 + 游标（R-28）。
#[tauri::command]
pub fn get_match_page(window: Window, ctx: State<'_, AppContext>, query: Option<Value>) -> Value {
    guard!(window, "get-match-page");
    let q = validate::parse_match_page_query(query.as_ref());
    // W2: hm_data::matches::MatchStore::page（+ 主播模式出口脱敏 visibleMatchRecords）
    ctx.with(|c| c.matches.page(&q))
}

/// 通道 `get-match-summary`。
#[tauri::command]
pub fn get_match_summary(
    window: Window,
    ctx: State<'_, AppContext>,
    filter: Option<Value>,
) -> Value {
    guard!(window, "get-match-summary");
    let f = validate::parse_match_filter(filter.as_ref());
    // W2: hm_data::matches::MatchStore::summary
    ctx.with(|c| c.matches.summary(&f))
}

/// 通道 `get-archive-summary`。
#[tauri::command]
pub fn get_archive_summary(window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "get-archive-summary");
    // W2: hm_data::matches::MatchStore::archive_summary
    ctx.with(|c| c.matches.archive_summary())
}

/// 通道 `set-match-note`。
#[tauri::command]
pub fn set_match_note(
    window: Window,
    _ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> Value {
    guard!(window, "set-match-note");
    let Some(_p) = validate::parse_match_note_payload(payload.as_ref()) else {
        return reply::invalid();
    };
    // W2: hm_data::matches::MatchStore::set_note → reply::ok_or_not_found
    reply::unavailable()
}

/// 通道 `import-opp-from-match`：把某条战绩里的对手卡组载入追踪器。
#[tauri::command]
pub fn import_opp_from_match(
    window: Window,
    _ctx: State<'_, AppContext>,
    key: Option<Value>,
) -> Value {
    guard!(window, "import-opp-from-match");
    let key = validate::parse_match_key(key.as_ref());
    if key.is_empty() {
        return reply::invalid();
    }
    // W2: hm_data::matches 取记录 → hm_core::tracker::import_opponent_deck
    reply::unavailable()
}

/* ───────────────────────────── 竞技场 ───────────────────────────── */

/// 通道 `get-arena-runs`。
#[tauri::command]
pub fn get_arena_runs(window: Window, _ctx: State<'_, AppContext>) -> Value {
    guard!(window, "get-arena-runs");
    // W2: hm_data::arena::ArenaStore::runs（按 arenaRevision + matchesRevision 记忆化）
    Value::Array(Vec::new())
}

/// 通道 `set-arena-mode`：手工纠正某轮的普通 / 地下模式。
#[tauri::command]
pub fn set_arena_mode(
    window: Window,
    _ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> Value {
    guard!(window, "set-arena-mode");
    let Some(_p) = validate::parse_arena_mode_payload(payload.as_ref()) else {
        return reply::invalid();
    };
    // W2: hm_data::arena::ArenaStore::set_run_mode
    reply::unavailable()
}

/* ─────────────────────────── 文件对话框 ─────────────────────────── */

/// 保存对话框；取消返回 `None`。
///
/// 用异步回调 + oneshot 而不是 `blocking_*`：`blocking_save_file` 在主线程上调用会死锁，
/// 而 Tauri 命令跑在哪个线程不由我们决定。
pub(crate) async fn pick_save_file(
    app: &AppHandle,
    default_name: &str,
    filter_name: &str,
    extensions: &[&str],
) -> Option<std::path::PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_file_name(default_name)
        .add_filter(filter_name, extensions)
        .save_file(move |p| {
            let _ = tx.send(p);
        });
    rx.await.ok().flatten().and_then(|p| p.into_path().ok())
}

/// 选目录；取消返回 `None`。
pub(crate) async fn pick_folder(app: &AppHandle) -> Option<std::path::PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |p| {
        let _ = tx.send(p);
    });
    rx.await.ok().flatten().and_then(|p| p.into_path().ok())
}

/// 通道 `export-matches-csv`。
///
/// **有意不做主播模式脱敏**——这是用户主动发起的本地数据导出，语义是「完整个人存档」，
/// 与屏幕 / 直播采集的展示口径不同。
#[tauri::command]
pub async fn export_matches_csv(
    app: AppHandle,
    window: Window,
    opts: Option<Value>,
) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "export-matches-csv") {
        return Ok(denied);
    }
    let _opts = validate::parse_csv_export_opts(opts.as_ref());
    let Some(path) =
        pick_save_file(&app, validate::MATCHES_CSV_DEFAULT_NAME, "CSV", &["csv"]).await
    else {
        return Ok(reply::canceled());
    };
    // W2: hm_data::matches → CSV 文本 → 原子写
    let _ = path;
    Ok(reply::unavailable())
}

/// 通道 `export-match-replay`：导出单局回放件。
#[tauri::command]
pub async fn export_match_replay(
    app: AppHandle,
    window: Window,
    key: Option<Value>,
) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "export-match-replay") {
        return Ok(denied);
    }
    let key = validate::parse_match_key(key.as_ref());
    if key.is_empty() {
        return Ok(reply::invalid());
    }
    let Some(path) = pick_save_file(&app, "hearthmate-replay.json", "JSON", &["json"]).await else {
        return Ok(reply::canceled());
    };
    // W2: hm_data::matches 取 WAL 片段 → 回放件
    let _ = path;
    Ok(reply::unavailable())
}

/// 通道 `save-share-image`：把渲染层画好的分享图落盘。
#[tauri::command]
pub async fn save_share_image(
    app: AppHandle,
    window: Window,
    data_url: Option<Value>,
) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "save-share-image") {
        return Ok(denied);
    }
    let Some(_png) = validate::parse_share_image_data_url(data_url.as_ref()) else {
        return Ok(reply::bad_data());
    };
    let name = validate::share_png_default_name(&crate::logging::iso_ms(crate::logging::now_ms()));
    let Some(path) = pick_save_file(&app, &name, "PNG", &["png"]).await else {
        return Ok(reply::canceled());
    };
    // W2: base64 解码 + 尺寸校验（share_image_size_ok）+ 原子写
    let _ = path;
    Ok(reply::unavailable())
}

/// 通道 `backup-data`：把 userData 打成一份备份。
#[tauri::command]
pub async fn backup_data(app: AppHandle, window: Window) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "backup-data") {
        return Ok(denied);
    }
    let Some(dir) = pick_folder(&app).await else {
        return Ok(reply::canceled());
    };
    // W2: settings.flush() + hm_data 各 store 的检查点 → 复制到 dir
    let _ = dir;
    Ok(reply::unavailable())
}

/// 通道 `restore-data`：从备份目录回填 userData，随后要求重启（M8）。
#[tauri::command]
pub async fn restore_data(app: AppHandle, window: Window) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "restore-data") {
        return Ok(denied);
    }
    let Some(dir) = pick_folder(&app).await else {
        return Ok(reply::canceled());
    };
    // W2: 校验备份目录 → 回填 → 提示重启
    let _ = dir;
    Ok(reply::unavailable())
}

/// 通道 `clear-matches`：清除全部战绩（先备份后清空，M-01 / Q1a）。
#[tauri::command]
pub async fn clear_matches(window: Window, _ctx: State<'_, AppContext>) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "clear-matches") {
        return Ok(denied);
    }
    // W2: 主进程二次确认对话框 → hm_data::matches::MatchStore::clear_all（先备份）
    Ok(reply::unavailable())
}

/// 通道 `export-diagnostics`：日志 + 脱敏设置 + 环境说明，用户选目录后落一个文件夹（M1）。
///
/// 这一条**不是** W2 占位：素材全在 hm-app 自己手里。
#[tauri::command]
pub async fn export_diagnostics(app: AppHandle, window: Window) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "export-diagnostics") {
        return Ok(denied);
    }
    let Some(dir) = pick_folder(&app).await else {
        return Ok(reply::canceled());
    };
    Ok(crate::diagnostics::export(&app, &dir))
}
