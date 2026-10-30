//! 状态页 / 首启引导的动作（TS `app.ts` 1220–1330 / 2340–2410 的修复动作与结论条按钮）：宿主给的
//! [`StatusActionVM::kind`] 逐一接到现有命令或页内行为（[`run_action`]），外加结论条常驻按钮与
//! 首启第 5 步的 `set-ui-mode`。
//!
//! 反馈口径照 TS：设置写入失败 `settings.saveFailed` err toast；打开目录 / 导出诊断包失败 err toast；
//! 按钮 loading 态只切 `.is-loading` + `disabled`（不量宽写 `min-width`，同 `pages/deck.rs`）。
//! 命令失败（桥拒绝 / 回包解不开）一律先 [`bridge::report_error`] 落宿主日志，再按 TS 给反馈；写设置 / 切模式的
//! 失败信封（`ok: false`）同样落日志（[`report_refused`]，NEW-hmui-b2-01）。

use hm_contract::ipc::{
    DiagnosticsExportReply, IpcOpenResult, IpcReply, PickHsInstallDirReply, RecheckLogConfigReply,
    SetUiModeReply, SetUiModeRequest, UiModeSource,
};
use hm_contract::types::{StatusActionKind, StatusActionVM, StatusPageRowVM, StatusTone, UiText};
use js_sys::{Array, Promise, Reflect};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;
use serde_json::{json, Value};
use wasm_bindgen::{JsCast, JsValue};

use super::about::open_about;
use crate::app::AppCtx;
use crate::bridge::{self, BridgeError};
use crate::feedback::{toast, ToastKind};
use crate::i18n::{I18n, Tr};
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

/// 修复动作用到的宿主命令（[`dispatch`] 的单测按这几个名字锁「kind → 命令」）。
const SET_SETTING: &str = "set-setting";
const SET_UI_MODE: &str = "set-ui-mode";
const PICK_HS_DIR: &str = "pick-hs-install-dir";
const RECHECK_LOG_CONFIG: &str = "recheck-log-config";
const REFRESH_CARDS: &str = "refresh-cards";
const EXPORT_DIAGNOSTICS: &str = "export-diagnostics";

/// `settings.saveFailed`（TS `SAVE_FAILED`）。
fn save_failed(tr: Tr) -> String {
    tr.now()
        .text_or("settings.saveFailed", "Failed to save setting")
}

/// `set-ui-mode` 写失败 toast 的文案键，照 TS 两个入口各自的写法（LOG-r13 §6.2）：设置页模式开关（`writeUiMode` →
/// `writeSettings`）是 `toast.settingFailed`，首启第 5 步（`applyUiMode` → `writeSetting`）是 `settings.saveFailed`。
fn ui_mode_failed_key(source: UiModeSource) -> &'static str {
    match source {
        UiModeSource::Settings => "toast.settingFailed",
        UiModeSource::Onboarding => "settings.saveFailed",
    }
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

/// 同 [`call`]，回包是「数据或失败信封」：在回包树上按变体试（[`bridge::cmd_reply`]），不把 `IpcReply` 交给 [`call`]——
/// 那会经 `IpcReply` 手写的 `Deserialize`，给 `T` 连同 `IpcResult` / `UiText` 再编一份 serde_json `&Value` 后端
/// （r15-size-main，同悬浮层 r15 s3-size）。成败、变体、报错文本不变（`bridge` 单测对拍）。
async fn call_reply<T: serde::de::DeserializeOwned>(
    name: &str,
    args: Value,
) -> Result<IpcReply<T>, BridgeError> {
    let res = bridge::cmd_reply::<Value, T>(name, &args).await;
    if let Err(err) = &res {
        bridge::report_error(name, err);
    }
    res
}

/// 失败信封（`{ ok: false, error }`）也落宿主日志（NEW-hmui-b2-01）：诊断包里要看得出「写入被宿主拒了」，
/// 与桥失败同一条 `renderer_log` 通道，原因码记成拒绝文本。
pub(crate) fn report_refused(name: &str, code: Option<&str>) {
    bridge::report_error(
        name,
        &BridgeError::Rejected(code.unwrap_or_default().to_owned()),
    );
}

/// 写一组设置（TS `writeSetting`）：失败给 err toast；返回是否写成。
pub(crate) async fn write_setting(tr: Tr, patch: Value) -> bool {
    let reply = bridge::call(SET_SETTING, json!({ "patch": patch }))
        .await
        .and_then(|v| bridge::decode_reply_with(SET_SETTING, &v, crate::tree_de::ipc_applied));
    match reply {
        Ok(reply) if reply.ok => return true,
        Ok(reply) => report_refused(SET_SETTING, reply.error.as_deref()),
        Err(err) => bridge::report_error(SET_SETTING, &err),
    }
    toast(ToastKind::Err, save_failed(tr));
    false
}

/// 依次写几组设置（TS `retryMemoryReader` 一类「关掉再打开」）：前一组写成才写下一组。
async fn write_chain(tr: Tr, patches: Vec<Value>) {
    for patch in patches {
        if !write_setting(tr, patch).await {
            return;
        }
    }
}

/// 打开目录类命令的入参与 `{ok:false}` 时的说法（文案键 + 缺键回退）。
#[derive(Clone, Debug, PartialEq)]
struct OpenDir {
    name: &'static str,
    args: Value,
    failed: (&'static str, &'static str),
}

/// 一个修复动作落到哪条命令 / 页内行为（宿主 `StatusActionKind` → TS `KvAct.run`，宿主报告 §1.3 的对照表）。
/// 纯数据：[`run_action`] 照它执行，原生单测锁「kind → 命令 + 入参」。
#[derive(Clone, Debug, PartialEq)]
enum Dispatch {
    /// `deepLink('settings', anchor)`（空串 = 只切页签）
    GoSettings(String),
    /// 依次写几组设置（`set-setting { patch }`，前一组写成才写下一组）
    Write(Vec<Value>),
    OpenDir(OpenDir),
    /// `toast('unknown', t(messageKey))`
    Explain(String),
    RepickHsPath,
    Recheck,
    CopyLogConfig,
    RefreshCards,
    ExportDiagnostics,
    OpenAbout,
    OpenArchetypes,
    /// 写的补丁看当前帧（[`preview_patch`]）
    TogglePreview,
}

fn dispatch(action: &StatusActionVM) -> Dispatch {
    match action.kind {
        StatusActionKind::DeepLink => {
            Dispatch::GoSettings(action.anchor.clone().unwrap_or_default())
        }
        StatusActionKind::RepickHsPath => Dispatch::RepickHsPath,
        StatusActionKind::Recheck => Dispatch::Recheck,
        StatusActionKind::CopyLogConfig => Dispatch::CopyLogConfig,
        StatusActionKind::EnableOverlay => Dispatch::Write(vec![json!({ "overlayEnabled": true })]),
        StatusActionKind::UnlockOverlay => {
            Dispatch::Write(vec![json!({ "clickThroughLocked": false })])
        }
        StatusActionKind::RefreshCards => Dispatch::RefreshCards,
        StatusActionKind::Explain => {
            Dispatch::Explain(action.message_key.clone().unwrap_or_default())
        }
        StatusActionKind::ExportDiagnostics => Dispatch::ExportDiagnostics,
        StatusActionKind::OpenBackups => Dispatch::OpenDir(OpenDir {
            name: "open-backups-dir",
            args: Value::Null,
            failed: ("status.openBackupsFailed", "Could not open backup folder"),
        }),
        StatusActionKind::OpenDataDir => Dispatch::OpenDir(OpenDir {
            name: "open-app-dir",
            args: json!({ "kind": "data" }),
            failed: ("status.openDataDirFailed", "Could not open the data folder"),
        }),
        StatusActionKind::OpenAbout => Dispatch::OpenAbout,
        StatusActionKind::OpenArchetypes => Dispatch::OpenArchetypes,
        // 侧车「重试」：关掉再打开，触发宿主重新附加（TS `retryMemoryReader`）
        StatusActionKind::RetryMemoryReader => Dispatch::Write(vec![
            json!({ "memoryReaderEnabled": false }),
            json!({ "memoryReaderEnabled": true }),
        ]),
        StatusActionKind::TogglePreview => Dispatch::TogglePreview,
    }
}

/// 点一个修复动作（[`dispatch`] 的执行）。
pub(crate) fn run_action(env: Env, action: &StatusActionVM) {
    let ctx = env.ctx;
    let tr = ctx.tr;
    match dispatch(action) {
        Dispatch::GoSettings(anchor) => go_settings(ctx, &anchor),
        Dispatch::Write(patches) => spawn_local(write_chain(tr, patches)),
        Dispatch::OpenDir(dir) => spawn_local(open_dir(tr, dir.name, dir.args, dir.failed, None)),
        Dispatch::Explain(key) => toast(ToastKind::Unknown, tr.now().text(&key)),
        Dispatch::RepickHsPath => spawn_local(repick_hs_path(tr)),
        Dispatch::Recheck => spawn_local(recheck(ctx)),
        Dispatch::CopyLogConfig => spawn_local(copy_log_config(tr)),
        Dispatch::RefreshCards => refresh_cards(env),
        Dispatch::ExportDiagnostics => export_diagnostics(env),
        Dispatch::OpenAbout => open_about(ctx),
        Dispatch::OpenArchetypes => crate::pages::matches::open_archetypes(ctx),
        Dispatch::TogglePreview => toggle_preview(env),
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

/// 「刷新卡牌数据」（TS `runRefreshCards`）：`#btn-refresh-cards` 转圈；本次下载失败 / 桥拒绝时 err toast。
pub(crate) fn refresh_cards(env: Env) {
    let busy = env.refresh_busy;
    if busy.get_untracked() {
        return;
    }
    busy.set(true);
    let tr = env.ctx.tr;
    spawn_local(async move {
        let res = call_reply::<()>(REFRESH_CARDS, Value::Null).await;
        busy.set(false);
        let short = match res {
            Ok(IpcReply::Data(())) => return,
            // r13 b2-09：本次强制下载失败时宿主回失败信封（带短因 `IpcResult.reason`）。r13 曾同 TS 只落日志不 toast；
            // 真机验收 M26（用户 10-08 裁定：显示宿主给的短因）起弹「卡牌数据加载失败：短因」，通用短因换 toast 措辞
            // （不带「悬停查看详情」，见 [`ui_text::failed_why_text`]）
            Ok(IpcReply::Failed(failed)) => {
                report_refused(REFRESH_CARDS, failed.error.as_deref());
                let text = refresh_failed_text(&tr.now(), failed.reason.as_deref(), |reason| {
                    ui_text::render(tr, reason, "")
                });
                if let Some(text) = text {
                    toast(ToastKind::Err, text);
                }
                return;
            }
            // 桥拒绝（TS `userErr(errorText(err))`）：拒绝原文不经宿主，渲染层不复刻正则——原文为空时同 TS 写空，
            // 否则写通用短因（原文已进宿主日志）
            Err(err) if err_text(&err).trim().is_empty() => String::new(),
            Err(_) => tr.now().text("err.kind.other"),
        };
        toast(
            ToastKind::Err,
            tr.now().format_or(
                "cards.error",
                "Card data error: {err}",
                &[("err", short.as_str())],
            ),
        );
    });
}

/// 「刷新卡牌数据」本次下载失败的 toast 正文（真机验收 M26）：宿主短因拼进 `cards.error{err}`，通用短因换 toast 措辞；
/// 没带短因的失败信封（窗口无权调用等）不弹，回 `None`。
fn refresh_failed_text(
    dict: &I18n,
    reason: Option<&UiText>,
    render: impl FnOnce(&UiText) -> String,
) -> Option<String> {
    let reason = reason?;
    Some(ui_text::failed_why_text(
        dict,
        "cards.error",
        Some(reason),
        render,
        String::new,
    ))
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
        let res = call::<DiagnosticsExportReply>(EXPORT_DIAGNOSTICS, Value::Null).await;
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

/// 「打开日志目录」，不挂按钮 loading 态（C8：壳的「刚才那局战绩没能保存」toast 动作）；失败同 [`open_logs`] 弹 err toast。
pub(crate) fn open_logs_dir(tr: Tr) {
    spawn_local(open_dir(
        tr,
        "open-logs-dir",
        Value::Null,
        ("status.openLogsFailed", "Could not open logs folder"),
        None,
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

/// 预览开关的补丁（TS `previewTogglePatch`）：`settings` = 当前帧的（总开关, 预览）；总开关关着时一次写两键
/// （「启用并预览」，IR2-G-12），否则翻转预览；首帧前当作打开。
fn preview_patch(settings: Option<(bool, bool)>) -> Value {
    match settings {
        Some((false, _)) => json!({ "overlayEnabled": true, "overlayPreview": true }),
        Some((true, preview)) => json!({ "overlayPreview": !preview }),
        None => json!({ "overlayPreview": true }),
    }
}

/// 预览开关（TS `runTogglePreview`）。
pub(crate) fn toggle_preview(env: Env) {
    let busy = env.preview_busy;
    if busy.get_untracked() {
        return;
    }
    let patch = preview_patch(env.ctx.state.with_untracked(|s| {
        s.as_deref()
            .map(|s| (s.settings.overlay_enabled, s.settings.overlay_preview))
    }));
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
    let res = call::<PickHsInstallDirReply>(PICK_HS_DIR, Value::Null).await;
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
    let _rechecked = call_reply::<RecheckLogConfigReply>(RECHECK_LOG_CONFIG, Value::Null).await;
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
///
/// 与整帧共用 [`crate::tree_de::status_row`]，直接读取找到的行，不复制快照子树；
/// 必填、可选字段与嵌套文案的解码语义由契约对拍覆盖。
fn snapshot_row(snapshot: &Value, id: &str) -> Option<StatusPageRowVM> {
    snapshot["status"]["page"]["rows"]
        .as_array()?
        .iter()
        .find(|row| row["id"].as_str() == Some(id))
        .and_then(|row| crate::tree_de::status_row(row).ok())
}

/// log.config 的缺省位置：回包没带路径时（非 Windows 宿主）给用户看的写法（TS `LOG_CONFIG_PATH_HINT`）。
const LOG_CONFIG_PATH_HINT: &str = "%LOCALAPPDATA%\\Blizzard\\Hearthstone\\log.config";

/// 「复制配置」（TS `copyLogConfig`）：向宿主要所需配置全文与路径，放进剪贴板并告诉用户粘贴到哪。
async fn copy_log_config(tr: Tr) {
    let reply = match call_reply::<RecheckLogConfigReply>(RECHECK_LOG_CONFIG, Value::Null).await {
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

/* ───────────────────────── 切界面模式：set-ui-mode ───────────────────────── */

/// `set-ui-mode` 的具名参数（`IPC_ARG_NAMES['set-ui-mode'] = ['payload']`）。
#[derive(Serialize)]
struct UiModeArgs {
    payload: SetUiModeRequest,
}

/// 切界面模式（首启第 5 步 TS `applyUiMode`；批 3 设置页模式开关 `writeUiMode` 也走这里）：宿主在设置串行闸下拼补丁、
/// 按到达序写（宿主报告 §1.5）。入参由 `pages::counter_pending::ui_mode_request` 拼——计数器待确认层随请求带上
/// （IR-E-22），首启另带本会话已发出、未回流的第 4 步落盘（TS `markedPreview`）。返回是否写成（设置页据此决定模式预览撤不撤，
/// r13 w3-settings-write ①）。
pub(crate) async fn set_ui_mode(tr: Tr, payload: SetUiModeRequest) -> bool {
    let failed_key = ui_mode_failed_key(payload.source);
    let args = UiModeArgs { payload };
    let res = bridge::cmd_reply::<UiModeArgs, SetUiModeReply>(SET_UI_MODE, &args).await;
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
            return true;
        }
        Ok(IpcReply::Failed(refused)) => report_refused(SET_UI_MODE, refused.error.as_deref()),
        Err(err) => bridge::report_error(SET_UI_MODE, &err),
    }
    // 缺键时退 `settings.saveFailed`（同设置页 `actions::setting_failed`）
    toast(
        ToastKind::Err,
        tr.now().text_or(failed_key, &save_failed(tr)),
    );
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(kind: StatusActionKind, label_key: &str, anchor: Option<&str>) -> StatusActionVM {
        StatusActionVM {
            kind,
            label_key: label_key.to_owned(),
            anchor: anchor.map(str::to_owned),
            message_key: None,
        }
    }

    /// 一个动作发出的第一条宿主命令（命令名 + 入参 JSON）；页内行为（切页签 / toast / 对话框 / 看帧的预览补丁）为 `None`。
    fn first_call(d: &Dispatch) -> Option<(&'static str, Value)> {
        match d {
            Dispatch::Write(patches) => patches
                .first()
                .map(|p| (SET_SETTING, json!({ "patch": p }))),
            Dispatch::OpenDir(dir) => Some((dir.name, dir.args.clone())),
            Dispatch::RepickHsPath => Some((PICK_HS_DIR, Value::Null)),
            Dispatch::Recheck | Dispatch::CopyLogConfig => Some((RECHECK_LOG_CONFIG, Value::Null)),
            Dispatch::RefreshCards => Some((REFRESH_CARDS, Value::Null)),
            Dispatch::ExportDiagnostics => Some((EXPORT_DIAGNOSTICS, Value::Null)),
            Dispatch::GoSettings(_)
            | Dispatch::Explain(_)
            | Dispatch::OpenAbout
            | Dispatch::OpenArchetypes
            | Dispatch::TogglePreview => None,
        }
    }

    /// 真机验收 M26：「刷新卡牌数据」本次下载失败弹「卡牌数据加载失败：短因」——短因照宿主给的渲染，通用短因换 toast
    /// 措辞（不带「悬停查看详情」）；没带短因的失败信封不弹。
    #[test]
    fn refresh_failure_toast_carries_the_host_reason() {
        let dict = I18n::new(
            "en-US".to_owned(),
            [
                ("err.kind.otherToast", "details in log"),
                ("cards.error", "Failed to load card data: {err}"),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        );
        assert_eq!(
            refresh_failed_text(&dict, Some(&UiText::key("err.kind.net")), |_| {
                "network unreachable".to_owned()
            })
            .as_deref(),
            Some("Failed to load card data: network unreachable")
        );
        assert_eq!(
            refresh_failed_text(&dict, Some(&UiText::key("err.kind.other")), |_| {
                unreachable!("通用短因不走渲染")
            })
            .as_deref(),
            Some("Failed to load card data: details in log")
        );
        assert_eq!(
            refresh_failed_text(&dict, None, |_| unreachable!("没有短因不渲染")),
            None
        );
    }

    /// `StatusActionKind` 逐一落到对应命令或页内行为（命令名是通道名，
    /// 期望值按 TS 桥 `api.*` → 通道名逐字写死）。
    #[test]
    fn every_action_kind_maps_to_its_command() {
        use hm_contract::types::StatusActionKind as K;
        let cases: [(K, Option<(&str, Value)>); 15] = [
            (K::DeepLink, None),
            (K::RepickHsPath, Some(("pick-hs-install-dir", Value::Null))),
            (K::Recheck, Some(("recheck-log-config", Value::Null))),
            (K::CopyLogConfig, Some(("recheck-log-config", Value::Null))),
            (
                K::EnableOverlay,
                Some((
                    "set-setting",
                    json!({ "patch": { "overlayEnabled": true } }),
                )),
            ),
            (
                K::UnlockOverlay,
                Some((
                    "set-setting",
                    json!({ "patch": { "clickThroughLocked": false } }),
                )),
            ),
            (K::RefreshCards, Some(("refresh-cards", Value::Null))),
            (K::Explain, None),
            (
                K::ExportDiagnostics,
                Some(("export-diagnostics", Value::Null)),
            ),
            (K::OpenBackups, Some(("open-backups-dir", Value::Null))),
            (
                K::OpenDataDir,
                Some(("open-app-dir", json!({ "kind": "data" }))),
            ),
            (K::OpenAbout, None),
            (K::OpenArchetypes, None),
            (
                K::RetryMemoryReader,
                Some((
                    "set-setting",
                    json!({ "patch": { "memoryReaderEnabled": false } }),
                )),
            ),
            (K::TogglePreview, None),
        ];
        for (kind, want) in cases {
            let got = first_call(&dispatch(&act(kind, "act.retry", None)));
            assert_eq!(got, want, "{kind:?}");
        }
    }

    /// statusR5Dom「安装目录未找到：行上『手动指定』…点了切到设置页」与 statusHostIssuesDom「IR-E-08：状态页
    /// 『去设置』深链到第一个失败的那一行」：深链带宿主给的锚点；没给锚点只切页签。
    #[test]
    fn deep_links_carry_the_host_anchor() {
        let manual = act(
            StatusActionKind::DeepLink,
            "act.manualPath",
            Some("set-hspath"),
        );
        assert_eq!(
            dispatch(&manual),
            Dispatch::GoSettings("set-hspath".to_owned())
        );
        let hotkey = act(
            StatusActionKind::DeepLink,
            "act.goSettings",
            Some("set-hotkey-lock"),
        );
        assert_eq!(
            dispatch(&hotkey),
            Dispatch::GoSettings("set-hotkey-lock".to_owned())
        );
        let bare = act(StatusActionKind::DeepLink, "act.goSettings", None);
        assert_eq!(dispatch(&bare), Dispatch::GoSettings(String::new()));
    }

    /// 「了解原因」弹宿主给的文案键；侧车「重试」先关后开（前一组写成才写下一组）。
    #[test]
    fn explain_and_retry_memory_reader() {
        let explain = StatusActionVM {
            message_key: Some("status.memReader.explain".to_owned()),
            ..act(StatusActionKind::Explain, "act.explain", None)
        };
        assert_eq!(
            dispatch(&explain),
            Dispatch::Explain("status.memReader.explain".to_owned())
        );
        assert_eq!(
            dispatch(&act(StatusActionKind::RetryMemoryReader, "act.retry", None)),
            Dispatch::Write(vec![
                json!({ "memoryReaderEnabled": false }),
                json!({ "memoryReaderEnabled": true }),
            ])
        );
    }

    /// statusR5Dom「IR2-G-01」：预览关着点「打开预览」写 `overlayPreview: true`、开着点「关闭预览」写 `false`；
    /// IR2-G-12：总开关关着时一次写两键（「启用并预览」）；首帧前当作打开。
    #[test]
    fn preview_patch_follows_the_frame() {
        assert_eq!(
            preview_patch(Some((true, false))),
            json!({ "overlayPreview": true })
        );
        assert_eq!(
            preview_patch(Some((true, true))),
            json!({ "overlayPreview": false })
        );
        assert_eq!(
            preview_patch(Some((false, true))),
            json!({ "overlayEnabled": true, "overlayPreview": true })
        );
        assert_eq!(preview_patch(None), json!({ "overlayPreview": true }));
    }

    /// `set-ui-mode` 的具名参数包一层 `payload`（`IPC_ARG_NAMES['set-ui-mode'] = ['payload']`，宿主
    /// `parse_set_ui_mode` 读的就是这一层），计数器待确认层原样在里面（IR-E-22）。
    #[test]
    fn ui_mode_args_wrap_the_request_in_payload() {
        use hm_contract::ipc::{CounterModeOverride, CounterSide, UiModeSource};
        use hm_contract::types::{CounterVis, SpecialCounterId, UiMode};
        let args = UiModeArgs {
            payload: SetUiModeRequest {
                mode: UiMode::Expert,
                source: UiModeSource::Settings,
                preview_done: None,
                pending_counter_modes: vec![CounterModeOverride {
                    id: SpecialCounterId::Fatigue,
                    side: CounterSide::Opp,
                    vis: CounterVis::Never,
                }],
            },
        };
        assert_eq!(
            serde_json::to_value(&args).unwrap(),
            json!({
                "payload": {
                    "mode": "expert",
                    "source": "settings",
                    "pendingCounterModes": [{ "id": "fatigue", "side": "opp", "vis": "never" }]
                }
            })
        );
    }

    /// TS `errorText`：reject 原文超 200 字截断加省略号；非拒绝类给桥的说明。
    #[test]
    fn err_text_truncates_long_rejections() {
        let long = "x".repeat(205);
        let text = err_text(&BridgeError::Rejected(long));
        assert_eq!(text.chars().count(), 201);
        assert!(text.ends_with('…'));
        assert_eq!(
            err_text(&BridgeError::Rejected("EBUSY".to_owned())),
            "EBUSY"
        );
        assert!(!err_text(&BridgeError::NoHost).is_empty());
    }

    /// LOG-r13 §6.2：`set-ui-mode` 写失败 toast 照 TS 分入口——设置页模式开关 `toast.settingFailed`（`writeSettings`），
    /// 首启第 5 步 `settings.saveFailed`（`writeSetting`）。
    #[test]
    fn ui_mode_write_failure_toast_key_follows_ts() {
        assert_eq!(
            ui_mode_failed_key(UiModeSource::Settings),
            "toast.settingFailed"
        );
        assert_eq!(
            ui_mode_failed_key(UiModeSource::Onboarding),
            "settings.saveFailed"
        );
    }
}
