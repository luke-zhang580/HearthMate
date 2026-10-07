//! 状态页 / 首启引导的动作（TS `app.ts` 1220–1330 / 2340–2410 的修复动作与结论条按钮）：宿主给的
//! [`StatusActionVM::kind`] 14 种逐一接到现有命令或页内行为（[`run_action`]），外加结论条常驻按钮与
//! 首启第 5 步的 `set-ui-mode`。
//!
//! 反馈口径照 TS：设置写入失败 `settings.saveFailed` err toast；打开目录 / 导出诊断包失败 err toast；
//! 按钮 loading 态只切 `.is-loading` + `disabled`（不量宽写 `min-width`，同 `pages/deck.rs`）。
//! 命令失败（桥拒绝 / 回包解不开）一律先 [`bridge::report_error`] 落宿主日志，再按 TS 给反馈。

use hm_contract::ipc::{
    DiagnosticsExportReply, IpcApplied, IpcOpenResult, IpcReply, PickHsInstallDirReply,
    RecheckLogConfigReply, SetUiModeReply, SetUiModeRequest, UiModeSource,
};
use hm_contract::types::{StatusActionKind, StatusActionVM, StatusPageRowVM, StatusTone, UiMode};
use js_sys::{Array, Promise, Reflect};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;
use serde_json::{json, Value};
use wasm_bindgen::{JsCast, JsValue};

use super::about::open_about;
use crate::app::{AppCtx, Tab};
use crate::bridge::{self, BridgeError};
use crate::feedback::{toast, ToastKind};
use crate::i18n::Tr;
use crate::pages::{go_settings, lang_or_default};
use crate::ui_text;

/// 状态页各处动作共用的句柄（全是 `Copy`）：上下文 + 三颗结论条常驻按钮的 loading 态（行上的同类动作
/// 也让对应的常驻按钮转圈，同 TS `runRefreshCards` 按 id 取 `#btn-refresh-cards`）。
#[derive(Clone, Copy)]
pub(crate) struct Env {
    pub(crate) ctx: AppCtx,
    pub(crate) preview_busy: RwSignal<bool>,
    pub(crate) refresh_busy: RwSignal<bool>,
    pub(crate) diag_busy: RwSignal<bool>,
}

impl Env {
    /// 须在页面组件里调用（信号随页面 Owner 存活）。
    pub(crate) fn new(ctx: AppCtx) -> Self {
        Self {
            ctx,
            preview_busy: RwSignal::new(false),
            refresh_busy: RwSignal::new(false),
            diag_busy: RwSignal::new(false),
        }
    }
}

/// `settings.saveFailed`（TS `SAVE_FAILED`）。
fn save_failed(tr: Tr) -> String {
    tr.now()
        .text_or("settings.saveFailed", "Failed to save setting")
}

/// 桥失败的可读文本（TS `errorText(err)`：reject 原文，超长截断到 200 字）。
fn err_text(err: &BridgeError) -> String {
    let text = match err {
        BridgeError::Rejected(s) => s.clone(),
        other => other.to_string(),
    };
    if text.chars().count() > 200 {
        let head: String = text.chars().take(200).collect();
        format!("{head}…")
    } else {
        text
    }
}

/// 发一条宿主命令（入参一律是 JSON 值：`Value::Null` = 不带参数），失败先落宿主日志。
async fn call<Resp: serde::de::DeserializeOwned>(
    name: &str,
    args: Value,
) -> Result<Resp, BridgeError> {
    let res = bridge::cmd::<Value, Resp>(name, &args).await;
    if let Err(err) = &res {
        bridge::report_error(name, err);
    }
    res
}

/// 写一组设置（TS `writeSetting`）：失败给 err toast；返回是否写成。
pub(crate) async fn write_setting(tr: Tr, patch: Value) -> bool {
    match call::<IpcApplied>("set-setting", json!({ "patch": patch })).await {
        Ok(reply) if reply.ok => true,
        Ok(_) | Err(_) => {
            toast(ToastKind::Err, save_failed(tr));
            false
        }
    }
}

fn spawn_write(tr: Tr, patch: Value) {
    spawn_local(async move {
        let _saved = write_setting(tr, patch).await;
    });
}

/// 点一个修复动作（宿主 `StatusActionKind` → TS `KvAct.run`，宿主报告 §1.3 的对照表）。
pub(crate) fn run_action(env: Env, action: &StatusActionVM) {
    let ctx = env.ctx;
    let tr = ctx.tr;
    match action.kind {
        // deepLink('settings', anchor)
        StatusActionKind::DeepLink => go_settings(ctx, action.anchor.as_deref().unwrap_or("")),
        StatusActionKind::RepickHsPath => spawn_local(repick_hs_path(tr)),
        StatusActionKind::Recheck => spawn_local(recheck(ctx)),
        StatusActionKind::CopyLogConfig => spawn_local(copy_log_config(tr)),
        StatusActionKind::EnableOverlay => spawn_write(tr, json!({ "overlayEnabled": true })),
        StatusActionKind::UnlockOverlay => spawn_write(tr, json!({ "clickThroughLocked": false })),
        StatusActionKind::RefreshCards => refresh_cards(env),
        // TS `toast('unknown', t(messageKey))`：主窗 toast 宿主只有四档，unknown 落 info（报告登记）
        StatusActionKind::Explain => {
            let key = action.message_key.as_deref().unwrap_or("");
            toast(ToastKind::Info, tr.now().text(key));
        }
        StatusActionKind::ExportDiagnostics => export_diagnostics(env),
        StatusActionKind::OpenBackups => spawn_local(open_dir(
            tr,
            "open-backups-dir",
            Value::Null,
            ("status.openBackupsFailed", "Could not open backup folder"),
            None,
        )),
        StatusActionKind::OpenDataDir => spawn_local(open_dir(
            tr,
            "open-app-dir",
            json!({ "kind": "data" }),
            ("status.openDataDirFailed", "Could not open the data folder"),
            None,
        )),
        StatusActionKind::OpenAbout => open_about(ctx),
        StatusActionKind::RetryMemoryReader => spawn_local(retry_memory_reader(tr)),
        StatusActionKind::TogglePreview => toggle_preview(env),
    }
}

/// 一颗修复动作按钮（TS `mkActButton`：`.btn` + 内层 `<span data-i18n>`）。`hero` = 结论条上的修复动作
/// （`Some(进了「更多」菜单)`：带 `data-hero-fix`，进菜单的带 `role=menuitem`）。
pub(crate) fn action_button(
    env: Env,
    action: StatusActionVM,
    class: &'static str,
    hero: Option<bool>,
) -> impl IntoView {
    let tr = env.ctx.tr;
    let key_attr = action.label_key.clone();
    let key = action.label_key.clone();
    let label = move || tr.get(&key);
    view! {
        <button
            type="button"
            class=class
            data-hero-fix=hero.map(|_| "1")
            role=hero.and_then(|in_menu| in_menu.then_some("menuitem"))
            on:click=move |_| run_action(env, &action)
        >
            <span data-i18n=key_attr>{label}</span>
        </button>
    }
}

/* ───────────────────────── 结论条常驻按钮 ───────────────────────── */

/// 「刷新卡牌数据」（TS `runRefreshCards`）：`#btn-refresh-cards` 转圈；桥拒绝时 err toast。
pub(crate) fn refresh_cards(env: Env) {
    let busy = env.refresh_busy;
    if busy.get_untracked() {
        return;
    }
    busy.set(true);
    let tr = env.ctx.tr;
    spawn_local(async move {
        let res = call::<IpcReply<()>>("refresh-cards", Value::Null).await;
        busy.set(false);
        if let Err(err) = res {
            // TS `userErr(errorText(err))`：短因由宿主判定（`hm_app::status_page::user_err`），渲染层不复刻正则；
            // 拒绝原文为空时同 TS 写空，否则写通用短因（原文已进宿主日志）
            let dict = tr.now();
            let short = if err_text(&err).trim().is_empty() {
                String::new()
            } else {
                dict.text("err.kind.other")
            };
            toast(
                ToastKind::Err,
                dict.format_or(
                    "cards.error",
                    "Card data error: {err}",
                    &[("err", short.as_str())],
                ),
            );
        }
    });
}

/// 「导出诊断包」（TS `runExportDiagnostics`）：成功给出落地目录；取消不提示。
pub(crate) fn export_diagnostics(env: Env) {
    let busy = env.diag_busy;
    if busy.get_untracked() {
        return;
    }
    busy.set(true);
    let tr = env.ctx.tr;
    spawn_local(async move {
        let res = call::<DiagnosticsExportReply>("export-diagnostics", Value::Null).await;
        busy.set(false);
        let dict = tr.now();
        let error = match res {
            Ok(reply) => match (reply.ok, reply.path) {
                (true, Some(path)) if !path.is_empty() => {
                    toast(
                        ToastKind::Ok,
                        dict.format("status.diagnosticsSaved", &[("path", path.as_str())]),
                    );
                    return;
                }
                _ if reply.error.as_deref() == Some("cancel") => return,
                _ => dict.text_or("status.diagnosticsFailed", "Could not export diagnostics"),
            },
            Err(err) => err_text(&err),
        };
        if !error.is_empty() {
            toast(ToastKind::Err, error);
        }
    });
}

/// 「打开日志目录」（结论条常驻按钮，TS `bindStatusEvents` 的 `btn-open-logs`）。
pub(crate) fn open_logs(tr: Tr, busy: RwSignal<bool>) {
    if busy.get_untracked() {
        return;
    }
    spawn_local(open_dir(
        tr,
        "open-logs-dir",
        Value::Null,
        ("status.openLogsFailed", "Could not open logs folder"),
        Some(busy),
    ));
}

/// 打开目录类命令（`open-logs-dir` / `open-backups-dir` / `open-app-dir`）：`{ok:false}` 给本地化说法，
/// 桥拒绝给原文（TS `errorText(err)`）。
async fn open_dir(
    tr: Tr,
    name: &'static str,
    args: Value,
    failed: (&'static str, &'static str),
    busy: Option<RwSignal<bool>>,
) {
    if let Some(busy) = busy {
        busy.set(true);
    }
    let res = call::<IpcOpenResult>(name, args).await;
    if let Some(busy) = busy {
        busy.set(false);
    }
    let error = match res {
        Ok(reply) if reply.ok => return,
        Ok(_) => tr.now().text_or(failed.0, failed.1),
        Err(err) => err_text(&err),
    };
    if !error.is_empty() {
        toast(ToastKind::Err, error);
    }
}

/// 预览开关（TS `previewTogglePatch` + `runTogglePreview`）：总开关关着时一次写两键（「启用并预览」，IR2-G-12）。
pub(crate) fn toggle_preview(env: Env) {
    let busy = env.preview_busy;
    if busy.get_untracked() {
        return;
    }
    let patch = env.ctx.state.with_untracked(|s| match s.as_deref() {
        Some(s) if !s.settings.overlay_enabled => {
            json!({ "overlayEnabled": true, "overlayPreview": true })
        }
        Some(s) => json!({ "overlayPreview": !s.settings.overlay_preview }),
        None => json!({ "overlayPreview": true }),
    });
    busy.set(true);
    let tr = env.ctx.tr;
    spawn_local(async move {
        let _saved = write_setting(tr, patch).await;
        busy.set(false);
    });
}

/* ───────────────────────── 修复动作 ───────────────────────── */

/// 「重新选择」安装目录（TS `repickHsPath`）：与设置页「浏览…」同一条命令，结果走 toast。
async fn repick_hs_path(tr: Tr) {
    let res = call::<PickHsInstallDirReply>("pick-hs-install-dir", Value::Null).await;
    let dict = tr.now();
    let reply = match res {
        Ok(reply) => reply,
        Err(_) => {
            toast(ToastKind::Err, save_failed(tr));
            return;
        }
    };
    let path = reply.path.unwrap_or_default();
    if reply.ok {
        toast(
            ToastKind::Ok,
            dict.format("settings.hsPath.picked", &[("path", path.as_str())]),
        );
        return;
    }
    match reply.error.as_deref() {
        Some("cancel") => {}
        Some(code @ ("shape" | "missing" | "notHs")) => {
            // TS `hsPathRejectText(code)`
            let reason = dict.text(&format!("settings.hsPath.reject.{code}"));
            toast(
                ToastKind::Err,
                dict.format(
                    "settings.hsPath.rejectWithPath",
                    &[("reason", reason.as_str()), ("path", path.as_str())],
                ),
            );
        }
        _ => toast(ToastKind::Err, save_failed(tr)),
    }
}

/// 「我已重启 / 重试」（TS `recheckStatus`）：当场重探 log.config，再取一份最新快照看结论。
///
/// err 时 toast 的文案与该行 `.v` 相同（`logConfig.error{err: userErr(..)}`，短因由宿主判定）：直接取快照里
/// `status.page` 的 `st-logconfig` 行渲染，渲染层不复刻短因正则。重新渲染整页不用手动触发：宿主重探后已广播新帧。
async fn recheck(ctx: AppCtx) {
    let tr = ctx.tr;
    // 重算失败不挡住后面的刷新（TS 同）；失败已落宿主日志
    let _rechecked =
        call::<IpcReply<RecheckLogConfigReply>>("recheck-log-config", Value::Null).await;
    let snapshot = match call::<Value>("get-state", Value::Null).await {
        Ok(v) if v.get("hs").is_some() => v,
        Ok(_) | Err(_) => {
            toast(ToastKind::Err, save_failed(tr));
            return;
        }
    };
    let hs = &snapshot["hs"];
    let error = hs["logConfigError"].as_str().is_some_and(|e| !e.is_empty());
    let changed = hs["logConfigChanged"].as_bool().unwrap_or(false);
    let dict = tr.now();
    if error {
        let lang = lang_or_default(snapshot["lang"].as_str().unwrap_or(""));
        // 快照里没有整页（旧宿主）时退回当前帧的同一行，再不行写不带原因的句子
        let row = snapshot_row(&snapshot, "st-logconfig").or_else(|| {
            ctx.state.with_untracked(|s| {
                s.as_deref()
                    .and_then(|s| s.status.as_ref())
                    .and_then(|st| st.page.as_ref())
                    .and_then(|p| p.rows.iter().find(|r| r.id == "st-logconfig").cloned())
            })
        });
        let text = row
            .filter(|row| row.tone == StatusTone::Err)
            .map(|row| ui_text::render(tr, &row.text, &lang))
            .unwrap_or_else(|| dict.format("logConfig.error", &[("err", "")]));
        toast(ToastKind::Err, text);
    } else if changed {
        toast(ToastKind::Warn, dict.text("logConfig.stillPending"));
    } else {
        toast(ToastKind::Ok, dict.text("logConfig.recheckOk"));
    }
}

/// 快照（`get-state` 回包 JSON）里 `status.page.rows` 的某一行。
fn snapshot_row(snapshot: &Value, id: &str) -> Option<StatusPageRowVM> {
    snapshot["status"]["page"]["rows"]
        .as_array()?
        .iter()
        .find(|row| row["id"].as_str() == Some(id))
        .and_then(|row| serde_json::from_value(row.clone()).ok())
}

/// log.config 的缺省位置：回包没带路径时（非 Windows 宿主）给用户看的写法（TS `LOG_CONFIG_PATH_HINT`）。
const LOG_CONFIG_PATH_HINT: &str = "%LOCALAPPDATA%\\Blizzard\\Hearthstone\\log.config";

/// 「复制配置」（TS `copyLogConfig`）：向宿主要所需配置全文与路径，放进剪贴板并告诉用户粘贴到哪。
async fn copy_log_config(tr: Tr) {
    let reply =
        match call::<IpcReply<RecheckLogConfigReply>>("recheck-log-config", Value::Null).await {
            Ok(IpcReply::Data(reply)) if !reply.config.is_empty() => Some(reply),
            Ok(_) | Err(_) => None,
        };
    let copied = match &reply {
        Some(reply) => write_clipboard(&reply.config).await,
        None => false,
    };
    let dict = tr.now();
    match reply.filter(|_| copied) {
        Some(reply) => {
            let path = reply
                .path
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| LOG_CONFIG_PATH_HINT.to_owned());
            toast(
                ToastKind::Ok,
                dict.format("logConfig.copied", &[("path", path.as_str())]),
            );
        }
        None => toast(ToastKind::Err, dict.text("settings.httpOverlay.copyFailed")),
    }
}

/// 侧车「重试」（TS `retryMemoryReader`）：关掉再打开内存侧车，触发宿主重新附加。
async fn retry_memory_reader(tr: Tr) {
    if write_setting(tr, json!({ "memoryReaderEnabled": false })).await {
        let _saved = write_setting(tr, json!({ "memoryReaderEnabled": true })).await;
    }
}

/// `navigator.clipboard.writeText(text)`（web-sys 没开 Clipboard 特性，经 Reflect）；不可用或被拒为 `false`。
async fn write_clipboard(text: &str) -> bool {
    let clipboard = web_sys::window()
        .and_then(|w| Reflect::get(&w, &JsValue::from_str("navigator")).ok())
        .filter(JsValue::is_object)
        .and_then(|n| Reflect::get(&n, &JsValue::from_str("clipboard")).ok())
        .filter(JsValue::is_object);
    let Some(clipboard) = clipboard else {
        return false;
    };
    let args = Array::new();
    args.push(&JsValue::from_str(text));
    let promise = bridge::call_js_method(&clipboard, "writeText", &args)
        .ok()
        .and_then(|p| p.dyn_into::<Promise>().ok());
    match promise {
        Some(p) => bridge::promise_future(&p).await.is_ok(),
        None => false,
    }
}

/* ───────────────────────── 首启第 5 步：set-ui-mode ───────────────────────── */

/// `set-ui-mode` 的具名参数（`IPC_ARG_NAMES['set-ui-mode'] = ['payload']`）。
#[derive(Serialize)]
struct UiModeArgs {
    payload: SetUiModeRequest,
}

/// 首启第 5 步选档（TS `applyUiMode`）：宿主在设置串行闸下拼补丁、按到达序写（报告 §1.5）。
/// `preview_done` = 本会话已发出、尚未回流的「第 4 步预览完成」（TS `markedPreview`）。
/// 计数器「待确认写入层」属设置页（批 3），状态页这里恒空。
pub(crate) async fn set_ui_mode(tr: Tr, mode: UiMode, preview_done: bool) {
    let args = UiModeArgs {
        payload: SetUiModeRequest {
            mode,
            source: UiModeSource::Onboarding,
            preview_done: Some(preview_done),
            pending_counter_modes: Vec::new(),
        },
    };
    let res = bridge::cmd::<UiModeArgs, IpcReply<SetUiModeReply>>("set-ui-mode", &args).await;
    match res {
        Ok(IpcReply::Data(reply)) => {
            // 「恢复上次设置」快照放不下：这次不可回滚，要让用户知道（TS `toast.snapshotTooLarge`）
            if reply.snapshot_skipped {
                toast(
                    ToastKind::Warn,
                    tr.now().text_or(
                        "toast.snapshotTooLarge",
                        "Too many settings changed to keep an undo snapshot this time",
                    ),
                );
            }
        }
        Ok(IpcReply::Failed(_)) => toast(ToastKind::Err, save_failed(tr)),
        Err(err) => {
            bridge::report_error("set-ui-mode", &err);
            toast(ToastKind::Err, save_failed(tr));
        }
    }
}

/// 深链到状态页的某颗按钮（「关于」的「反馈」→ `deepLink('status', 'btn-export-diagnostics')`）：切页后
/// 等壳把页签同步完（它在下一帧把 `#content` 滚回顶）再聚焦目标按钮。
pub(crate) fn go_status_button(ctx: AppCtx, id: &'static str) {
    ctx.tab.set(Tab::Status);
    request_animation_frame(move || {
        request_animation_frame(move || {
            let el = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id(id))
                .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok());
            if let Some(el) = el {
                let _focused = el.focus();
            }
        });
    });
}
