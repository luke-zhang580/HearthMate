//! 设置页的写回事务与动作（TS `appSettings.ts` 的 `writeSetting` / `writeSettings` / `bindDataSettings` / `bindRangeInput` /
//! `bindSecretInput` / `bindPrivacyEvents` / `bindSkinSeg` / `bindColorDots` / `bindHsPathBrowse` / 引导小节 / 动作行，
//! `ui/backup.ts`，`app.ts` 的 `bindRestoreGuide`）。
//!
//! 行内控件不各挂闭包：卡片上一个 click / change / input / keydown 委托（W-2），按目标的 id / 类 / `data-*` 分派；计数器 / 皮肤
//! 两包的节点也在卡片里，认不出的目标一律不碰（不 `preventDefault`）。
//!
//! 反馈口径照 TS：写设置失败 `toast.settingFailed`（缺键退 `settings.saveFailed`）err toast；部分副作用没生效
//! `toast.settingApplyFailed` warn toast；宿主拒绝（失败信封 / 桥失败）一律先 `bridge::report_error` 落宿主日志。

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use hm_contract::ipc::{
    BackupDataReply, ClearMatchesReply, IpcApplied, IpcOpenResult, IpcReply, IpcResult,
    PickHsInstallDirReply, RestoreDataReply, UiModeSource,
};
use hm_contract::prev_settings::{
    has_snapshot, restore_patch, RestorePrevSettingsReply, SettingsSnapshotKind,
    PREV_SETTINGS_SNAPSHOT_KEY,
};
use hm_contract::settings_ui::{detail_level_patch, expert_active_anchors, SettingControl};
use hm_contract::types::{UiMode, UiText};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Map, Value};
use wasm_bindgen::{JsCast, JsValue};

use super::{dom, expert_entries, SettingsCtx};
use crate::bridge;
use crate::feedback::{self, ConfirmSpec, InfoAction, ToastKind};
use crate::i18n::{I18n, Tr};
use crate::pages::counter_pending;
use crate::pages::status_page::{report_refused, set_ui_mode};

const SET_SETTING: &str = "set-setting";
const SET_LANG: &str = "set-lang";
const RESTORE_PREV: &str = "restore-prev-settings";
const CLEAR_MATCHES: &str = "clear-matches";
const RESTORE_DATA: &str = "restore-data";
const BACKUP_DATA: &str = "backup-data";
/// 「数据与备份」行的「备份」按钮 id（行里的回放复选框挂在它前面，见 `rows::backup_replays_check`）。[`click_button`] 的分派
/// 分支照旧写字面量——hm-domain 的按钮 id 对拍用例按 `"<id>" =>` 扫分支。
pub(super) const BACKUP_BTN: &str = "btn-settings-backup";
/// 「备份包含回放片段」复选框的 id（审阅 A03 跟进）
pub(super) const BACKUP_REPLAYS_ID: &str = "set-backup-replays";
const OPEN_BACKUPS: &str = "open-backups-dir";
const ROTATE_TOKEN: &str = "rotate-http-overlay-token";
const PICK_IMAGE: &str = "skin-pick-image";
const REMOVE_IMAGE: &str = "skin-remove-image";
const PICK_HS_DIR: &str = "pick-hs-install-dir";
/// 模式开关写的键（不挂 `data-setting`、不亮保存点，走 `set-ui-mode`）
const UI_MODE: &str = "uiMode";
/// 密钥占位（`src/shared/settingsMeta.ts` 的 `SECRET_PLACEHOLDER`）：保存成功后输入框回显它
const SECRET_PLACEHOLDER: &str = "••••••";

/* ───────────────────────── 写回事务 ───────────────────────── */

/// 保存点三态（TS `SaveDotState`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dot {
    Saving,
    Ok,
    Err,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WriteOutcome {
    Saved,
    Failed,
    Stale { saved: bool },
}

/// 写回事务（TS `shared/settingWrite.ts` 的 `SettingWriteBook` + 保存点）：每键独立序号，失败只回退最新一次，乱序回包不盖新值。
///
/// 待确认值的去留（r13 ①「帧追平才撤」）：预览与在途写入一直有效；写成后帧里已是写入值就撤，否则记下此刻帧里的值，等帧里
/// 这一键动了（追上写入值，或被宿主规整 / 别处改写，[`Self::reconcile`]）再撤，最迟成功点淡出时兜底撤（[`Self::fade`]）；
/// 写失败立即撤。TS 回包即撤、靠 `setIfIdle` 不回写持焦控件挡住旧帧；`prop:value` 不看焦点，这里改为等帧。
#[derive(Debug, Default)]
pub(crate) struct Book {
    /// 待确认的值（写入在途 / 写成等帧 / 滑杆拖动中 / 文本输入中）：页面按它回显，帧里的旧值不盖上来
    pub(crate) pending: Map<String, Value>,
    seq: HashMap<String, u32>,
    /// 写成、等帧追平的键 → 写成那一刻帧里的值（与 `pending` 同一种映射，不另单态化一份 `HashMap<String, Value>`）
    held: Map<String, Value>,
    pub(crate) dots: HashMap<String, Dot>,
    /// 最近一次写回失败的键
    pub(crate) failed: HashSet<String>,
}

/// 帧里的值与本页的值相同（数按数值比：serde_json 的 `6` 与 `6.0` 不相等）。
fn same(a: &Value, b: &Value) -> bool {
    a == b || matches!((a.as_f64(), b.as_f64()), (Some(x), Some(y)) if x == y)
}

impl Book {
    /// 本键的下一个序号（同键先前的回包从此过期）。
    fn bump(&mut self, key: &str) -> u32 {
        let seq = self.seq.get(key).copied().unwrap_or(0) + 1;
        self.seq.insert(key.to_owned(), seq);
        seq
    }

    /// 发出一次写入：序号 +1、记待确认值、亮「写入中」。返回这次的序号。
    fn begin(&mut self, key: &str, value: Value) -> u32 {
        self.preview(key, value);
        self.failed.remove(key);
        self.dots.insert(key.to_owned(), Dot::Saving);
        if key.starts_with("skin") {
            self.seq[key]
        } else {
            self.bump(key)
        }
    }

    /// 本地预览值接管这一键。皮肤预览另推进序号，旧写回不能撤销同值的新预览；其余设置沿用原语义。
    fn preview(&mut self, key: &str, value: Value) {
        if key.starts_with("skin") {
            self.bump(key);
            self.dots.remove(key);
            self.failed.remove(key);
        }
        self.pending.insert(key.to_owned(), value);
        self.held.remove(key);
    }

    /// 回包落定后待确认值的去留（`now` = 此刻帧里这一键的值）；`false` = 过期（同键之后又发了新写入），什么也不改。
    /// 本地值已不是这次写的（被更新的预览盖过）就不动它。
    fn land(&mut self, key: &str, seq: u32, written: &Value, ok: bool, now: &Value) -> bool {
        if self.seq.get(key) != Some(&seq) {
            return false;
        }
        if self.pending.get(key) == Some(written) {
            if ok && !same(now, written) {
                self.held.insert(key.to_owned(), now.clone());
            } else {
                self.pending.remove(key);
            }
        }
        true
    }

    /// 回包落定（[`Self::land`] + 保存点 / 失败记账）；`false` = 过期（TS `finishSettingWrite` 的 `stale`）。
    fn finish(&mut self, key: &str, seq: u32, ok: bool, written: &Value, now: &Value) -> bool {
        if !self.land(key, seq, written, ok, now) {
            return false;
        }
        self.dots
            .insert(key.to_owned(), if ok { Dot::Ok } else { Dot::Err });
        if ok {
            self.failed.remove(key);
        } else {
            self.failed.insert(key.to_owned());
        }
        true
    }

    /// 新帧到了：等帧的键里，帧里的值已离开写成那一刻的值的，撤掉待确认值。返回是否撤了（要不要通知）。
    pub(super) fn reconcile(&mut self, frame: &Map<String, Value>) -> bool {
        let before = self.held.len();
        let pending = &mut self.pending;
        self.held.retain(|key, base| {
            let wait = same(frame.get(key).unwrap_or(&Value::Null), base);
            if !wait {
                pending.remove(key);
            }
            wait
        });
        self.held.len() != before
    }

    /// 成功后 1.2 s（期间又写过这一键就不动）：成功点淡出；还在等帧的待确认值兜底撤掉（宿主规整回原值时帧不会动）。
    fn fade(&mut self, key: &str, seq: u32) {
        if self.seq.get(key) != Some(&seq) {
            return;
        }
        if self.dots.get(key) == Some(&Dot::Ok) {
            self.dots.remove(key);
        }
        if self.held.remove(key).is_some() {
            self.pending.remove(key);
        }
    }

    /// 宿主一键没写（`restore-prev-settings` 回 `restored: false`）：撤掉这次的待确认值与「写入中」，不记成败；过期的不动。
    fn drop_write(&mut self, key: &str, seq: u32, written: &Value) {
        if self.land(key, seq, written, false, &Value::Null)
            && self.dots.get(key) == Some(&Dot::Saving)
        {
            self.dots.remove(key);
        }
    }

    /// 收回只在本地的预览（文本 / 取色改了又改回原样、没发 change 就离开，r13 ②）；在途与等帧的写入不动。返回是否撤了。
    fn drop_preview(&mut self, key: &str) -> bool {
        self.dots.get(key) != Some(&Dot::Saving)
            && !self.held.contains_key(key)
            && self.pending.remove(key).is_some()
    }
}

fn one(key: &str, value: Value) -> Map<String, Value> {
    let mut patch = Map::new();
    patch.insert(key.to_owned(), value);
    patch
}

/// `toast.settingFailed`（TS `flashSettingFailed` / `writeSettings` 的失败提示）；宿主回了短因（外审 U5：权限 / 占用 /
/// 磁盘满 / 本次会话拒写，[`IpcApplied::reason`]）时写 `toast.settingFailedWhy{err}`。
fn setting_failed(tr: Tr, reason: Option<&UiText>) -> String {
    let dict = tr.now();
    crate::ui_text::failed_why_text(
        &dict,
        "toast.settingFailedWhy",
        reason,
        |r| crate::ui_text::render(tr, r, ""),
        || {
            let fallback = dict.text_or("settings.saveFailed", "Failed to save setting");
            dict.text_or("toast.settingFailed", &fallback)
        },
    )
}

/// `settings.saveFailed`（保存点 tip / 行内写回失败 / 动作失败的 toast）。
pub(super) fn save_failed_text(tr: Tr) -> String {
    crate::pages::t_or(
        tr,
        "settings.saveFailed",
        "Failed to save setting".to_owned(),
    )
}

fn toast_saved(tr: Tr) {
    feedback::toast(ToastKind::Ok, tr.now().text_or("toast.saved", "Saved"));
}

fn toast_save_failed(tr: Tr) {
    feedback::toast(
        ToastKind::Err,
        tr.now()
            .text_or("settings.saveFailed", "Failed to save setting"),
    );
}

/// 设置已落盘、但部分副作用没生效（TS `noteApplyErrors`）。
fn note_apply_errors(tr: Tr, errors: Option<&[String]>) {
    let Some(list) = errors.filter(|l| !l.is_empty()) else {
        return;
    };
    let steps = list.join(", ");
    feedback::toast(
        ToastKind::Warn,
        tr.now().format_or(
            "toast.settingApplyFailed",
            "Saved, but some features did not apply: {steps}",
            &[("steps", steps.as_str())],
        ),
    );
}

/// 写一组设置（TS `writeSetting` / `writeSettings` 合一）：每键记账与保存点；只有 `lang` 一键时走 `set-lang`。
/// `quiet` = 失败不弹通用 toast（调用方自己说，如主播模式开启失败）。返回是否全部写成。
pub(super) async fn write(env: SettingsCtx, patch: Map<String, Value>, quiet: bool) -> bool {
    matches!(
        write_outcome(env, patch, quiet).await,
        WriteOutcome::Saved | WriteOutcome::Stale { saved: true }
    )
}

async fn write_outcome(env: SettingsCtx, patch: Map<String, Value>, quiet: bool) -> WriteOutcome {
    if patch.is_empty() {
        return WriteOutcome::Saved;
    }
    let Some(seqs) = env.book.try_update(|b| {
        patch
            .iter()
            .map(|(k, v)| (k.clone(), b.begin(k, v.clone())))
            .collect::<Vec<_>>()
    }) else {
        return WriteOutcome::Stale { saved: false };
    };
    perform_write(env, patch, seqs, quiet).await
}

async fn perform_write(
    env: SettingsCtx,
    patch: Map<String, Value>,
    seqs: Vec<(String, u32)>,
    quiet: bool,
) -> WriteOutcome {
    let lang = patch.len() == 1 && patch.contains_key("lang");
    let (name, args) = if lang {
        (SET_LANG, json!({ "lang": patch.get("lang") }))
    } else {
        (SET_SETTING, json!({ "patch": patch }))
    };
    let reply = match bridge::call(name, args)
        .await
        .and_then(|v| bridge::decode_reply_with(name, &v, crate::tree_de::ipc_applied))
    {
        Ok(reply) => {
            if !reply.ok {
                report_refused(name, reply.error.as_deref());
            }
            Some(reply)
        }
        Err(err) => {
            bridge::report_error(name, &err);
            None
        }
    };
    settle(env, &patch, seqs, reply, quiet)
}

/// 此刻帧里的落盘设置（回包落定时据此决定待确认值撤不撤）。
fn frame_now(env: SettingsCtx) -> super::SettingsMap {
    env.frame.try_get_untracked().unwrap_or_default()
}

/// 1.2 s 后淡出成功点、兜底撤掉仍在等帧的待确认值（[`Book::fade`]）。
fn arm_fade(env: SettingsCtx, seqs: Vec<(String, u32)>) {
    set_timeout(
        move || {
            env.book.try_update(|b| {
                for (key, seq) in &seqs {
                    b.fade(key, *seq);
                }
            });
        },
        Duration::from_millis(1200),
    );
}

/// 回包落定（TS `writeSettings.settle`）：宿主皮肤闸摘掉的 `skinAdvancedJson` 按失败记账、原因交给皮肤编辑器（P3-2）；
/// 写成的键等帧追平再撤待确认值（[`Book`]）。
fn settle(
    env: SettingsCtx,
    patch: &Map<String, Value>,
    seqs: Vec<(String, u32)>,
    reply: Option<IpcApplied>,
    quiet: bool,
) -> WriteOutcome {
    let tr = env.app.tr;
    let ok = reply.as_ref().is_some_and(|r| r.ok);
    let (issues, applied, reason) = reply
        .map(|r| (r.skin_issues, r.apply_errors, r.reason))
        .unwrap_or_default();
    let screened = issues.is_some();
    let (now, null) = (frame_now(env), Value::Null);
    let (current, failed, skin_failed, advanced_current) = env
        .book
        .try_update(|b| {
            let mut failed = false;
            let mut current = false;
            let mut skin_failed = false;
            let mut advanced_current = false;
            for (key, seq) in &seqs {
                let key_ok = ok && !(screened && key == "skinAdvancedJson");
                let written = patch.get(key).unwrap_or(&null);
                if b.finish(key, *seq, key_ok, written, now.get(key).unwrap_or(&null)) {
                    current = true;
                    failed |= !key_ok;
                    skin_failed |= !key_ok && key.starts_with("skin");
                    advanced_current |= key == "skinAdvancedJson";
                }
            }
            (current, failed, skin_failed, advanced_current)
        })
        .unwrap_or_default();
    if !current {
        return WriteOutcome::Stale {
            saved: ok && !screened,
        };
    }
    if advanced_current {
        if let Some(list) = issues {
            env.skin_issues.try_set(Some(list));
        }
    }
    if skin_failed {
        super::skin::revert_failed_write(env);
    }
    arm_fade(env, seqs);
    if failed && !quiet {
        feedback::toast(ToastKind::Err, setting_failed(tr, reason.as_deref()));
    }
    let saved = ok && !failed;
    if saved {
        note_apply_errors(tr, applied.as_deref());
    }
    if saved {
        WriteOutcome::Saved
    } else {
        WriteOutcome::Failed
    }
}

fn spawn_write(env: SettingsCtx, patch: Map<String, Value>) {
    spawn_local(async move {
        env.write(patch).await;
    });
}

/* ───────────────────────── 事件委托 ───────────────────────── */

fn target(ev: &web_sys::Event) -> Option<web_sys::Element> {
    ev.target()?.dyn_into().ok()
}

fn closest(el: &web_sys::Element, selector: &str) -> Option<web_sys::Element> {
    el.closest(selector).ok().flatten()
}

fn prop_of(el: &web_sys::Element, name: &str) -> JsValue {
    js_sys::Reflect::get(el, &JsValue::from_str(name)).unwrap_or(JsValue::UNDEFINED)
}

/// 输入框 / 下拉的当前值（`el.value`）。
fn value_of(el: &web_sys::Element) -> String {
    prop_of(el, "value").as_string().unwrap_or_default()
}

/// 卡片 click：ⓘ 只取消默认动作（R9-X5：不被 `<label>` 转发去切换开关）；分段 / 色点 / 各按钮按 id 分派。
pub(super) fn on_click(env: SettingsCtx, ev: &web_sys::MouseEvent) {
    let Some(t) = target(ev) else {
        return;
    };
    if closest(&t, ".hnt-more").is_some() {
        ev.prevent_default();
        return;
    }
    if let Some(item) = closest(&t, ".seg-item") {
        seg_pick(env, &item);
        return;
    }
    if let Some(dot) = closest(&t, ".color-dot") {
        if let Some(color) = dot.get_attribute("data-color") {
            pick_color(env, &dot, color);
        }
        return;
    }
    if let Some(btn) = closest(&t, "button[id]") {
        click_button(env, ev, btn);
    }
}

fn click_button(env: SettingsCtx, ev: &web_sys::MouseEvent, btn: web_sys::Element) {
    let tr = env.app.tr;
    let id = btn.id();
    match id.as_str() {
        "btn-reset-overlay" => spawn_local(reset_overlay(tr)),
        "btn-onboard-reshow" => {
            spawn_write(
                env,
                json_map(json!({ "onboardingDone": false, "onboardingStep": 0 })),
            );
            toast_saved(tr);
        }
        "btn-restore-prev" => spawn_local(restore_prev(env)),
        "btn-http-overlay-copy" => spawn_local(copy_http(env)),
        "btn-http-overlay-rotate" => spawn_local(rotate_http(env, btn)),
        "btn-clear-matches" => spawn_local(clear_matches(env, btn)),
        "btn-restore-doc" => restore_doc(tr),
        "btn-settings-backup" => {
            spawn_local(backup(tr, btn, env.backup_replays.get_untracked()));
        }
        "btn-settings-restore" => spawn_local(restore_data(tr, Some(btn), false)),
        "btn-settings-open-backups" => spawn_local(open_backups(tr)),
        "btn-settings-manage-backups" => spawn_local(crate::app::show_backups(tr, false)),
        "btn-expert-active-view" => reveal_expert_active(env),
        "btn-twitch-connect"
        | "btn-twitch-open"
        | "btn-twitch-cancel"
        | "btn-twitch-disconnect"
        | "btn-twitch-copy-code" => super::twitch::click(env, &id, btn),
        "btn-skin-bg-pick" => spawn_local(pick_image(env, btn)),
        "btn-skin-bg-remove" => spawn_local(remove_image(env, btn)),
        "btn-hspath-browse" => {
            // 按钮在 <label> 行里：别让这次点击顺带把焦点 / 激活转给输入框
            ev.prevent_default();
            spawn_local(browse_hs(env, btn));
        }
        _ if btn.class_list().contains("color-reset") => reset_color(env, &btn),
        _ if id.ends_with("-eye") => toggle_secret(&btn),
        _ => {}
    }
}

fn json_map(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// 卡片 change：按行的控件形态写回（TS `bindDataSettings`；语言 `set-lang`、模式开关 `set-ui-mode`、密钥单独保存）。
pub(super) fn on_change(env: SettingsCtx, ev: &web_sys::Event) {
    let Some(t) = target(ev) else {
        return;
    };
    let Some((schema, idx)) = env.row_of(&t.id()) else {
        return;
    };
    let Some(row) = schema.rows.get(idx) else {
        return;
    };
    let key = row.key.clone().unwrap_or_default();
    let value = value_of(&t);
    match &row.control {
        SettingControl::Switch => switch_changed(env, &key, prop_of(&t, "checked").is_truthy()),
        SettingControl::UiMode => switch_mode(env, prop_of(&t, "checked").is_truthy()),
        SettingControl::Range { .. } => {
            cancel_range_commit();
            spawn_write(env, one(&key, Value::from(parse_f64(&value))));
        }
        SettingControl::Number {
            step,
            default_value,
            ..
        } => spawn_write(env, one(&key, number_value(*step, *default_value, &value))),
        SettingControl::Text { .. } => {
            spawn_write(env, one(&key, Value::String(value.trim().to_owned())));
        }
        SettingControl::Select { .. }
        | SettingControl::Color { .. }
        | SettingControl::Lang { .. } => {
            spawn_write(env, one(&key, Value::String(value)));
        }
        SettingControl::Secret { .. } => spawn_local(save_secret(env.app.tr, t, key)),
        _ => {}
    }
}

/// 卡片 input：滑杆本地预览 + 200 ms 去抖提交（TS `bindRangeInput`）；文本 / 取色即时回显（就地校验跟着变）；密钥清提示。
pub(super) fn on_input(env: SettingsCtx, ev: &web_sys::Event) {
    let Some(t) = target(ev) else {
        return;
    };
    let Some((schema, idx)) = env.row_of(&t.id()) else {
        return;
    };
    let Some(row) = schema.rows.get(idx) else {
        return;
    };
    let Some(key) = row.key.clone() else {
        return;
    };
    let value = value_of(&t);
    match &row.control {
        SettingControl::Range { .. } => {
            let n = parse_f64(&value);
            env.book.update(|b| b.preview(&key, Value::from(n)));
            arm_range_commit(env, key, n);
        }
        SettingControl::Text { .. } | SettingControl::Color { .. } => {
            // 「浏览…」被拒的原因只对那一次选择成立：再动输入框就按就地校验说
            if env.row_errors.with_untracked(|e| e.contains_key(&row.id)) {
                env.row_errors.update(|e| {
                    e.remove(&row.id);
                });
            }
            env.book.update(|b| b.preview(&key, Value::String(value)));
        }
        SettingControl::Secret { .. } => set_validity(&t, ""),
        _ => {}
    }
}

/// 卡片 focusout：文本 / 取色离开时收回只在本地的预览（r13 ②：改了又改回原样时浏览器不发 change，预览会一直盖住帧——
/// 「浏览…」、恢复上次设置、皮肤预设对这一键的改动都被挡住）。TS 的预览只在 DOM 里、失焦后按落盘值回显与校验
/// （`syncHsPathUi` 等只跳过持焦的框）。发过 change 的已转成写入（在途 / 等帧），不动。
pub(super) fn on_focusout(env: SettingsCtx, ev: &web_sys::Event) {
    let Some(t) = target(ev) else {
        return;
    };
    // 整个窗口失焦（切到别的程序）时控件仍是文档的活动元素，回来接着编辑：不收
    let active = dom::document().and_then(|d| d.active_element());
    if active.is_some_and(|a| a.is_same_node(Some(t.as_ref()))) {
        return;
    }
    let Some((schema, idx)) = env.row_of(&t.id()) else {
        return;
    };
    let Some(row) = schema.rows.get(idx) else {
        return;
    };
    if let (SettingControl::Text { .. } | SettingControl::Color { .. }, Some(key)) =
        (&row.control, &row.key)
    {
        env.book.maybe_update(|b| b.drop_preview(key));
    }
}

/// 卡片 keydown：分段的方向键 / Home / End（焦点移到目标项的同时选中，TS `ui/seg.ts`）。
pub(super) fn on_keydown(env: SettingsCtx, ev: &web_sys::KeyboardEvent) {
    let Some(item) = target(ev).and_then(|t| closest(&t, ".seg-item")) else {
        return;
    };
    let Some(seg) = item.parent_element() else {
        return;
    };
    let items: Vec<web_sys::Element> = dom::children(&seg)
        .into_iter()
        .filter(|c| c.class_list().contains("seg-item") && !c.has_attribute("disabled"))
        .collect();
    let at = items
        .iter()
        .position(|c| c.is_same_node(Some(item.as_ref())))
        .unwrap_or(0);
    let Some(next) = seg_step(&ev.key(), at, items.len()).and_then(|i| items.get(i)) else {
        return;
    };
    ev.prevent_default();
    if let Some(el) = next.dyn_ref::<web_sys::HtmlElement>() {
        let _focused = el.focus();
    }
    seg_pick(env, next);
}

/// 分段方向键的目标项下标（左右与上下等价、两端回环；Home / End 到两端）；无关按键 `None`。
pub(super) fn seg_step(key: &str, at: usize, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match key {
        "ArrowRight" | "ArrowDown" => (at + 1) % len,
        "ArrowLeft" | "ArrowUp" => (at + len - 1) % len,
        "Home" => 0,
        "End" => len - 1,
        _ => return None,
    })
}

/* ───────────────────────── 行内控件 ───────────────────────── */

thread_local! {
    /// 滑杆去抖提交（同一时刻只会拖一根）
    static RANGE_TIMER: RefCell<Option<crate::timers::Timer>> = const { RefCell::new(None) };
    static RESTORE_PENDING: Cell<bool> = const { Cell::new(false) };
}

fn cancel_range_commit() {
    if let Some(handle) = RANGE_TIMER.with_borrow_mut(Option::take) {
        handle.clear();
    }
}

fn arm_range_commit(env: SettingsCtx, key: String, value: f64) {
    cancel_range_commit();
    let commit = move || {
        RANGE_TIMER.with_borrow_mut(|slot| *slot = None);
        spawn_write(env, one(&key, Value::from(value)));
    };
    match crate::timers::timeout(commit, Duration::from_millis(200)) {
        Ok(handle) => RANGE_TIMER.with_borrow_mut(|slot| *slot = Some(handle)),
        Err(err) => leptos::logging::warn!("[hm-ui] 滑杆去抖计时失败：{err:?}"),
    }
}

fn parse_f64(raw: &str) -> f64 {
    dom::parse_float_strict(raw.trim()).unwrap_or(f64::NAN)
}

/// 数字框写回值：整数步长照 TS `parseInt`（端口）；小数步长（备份占用上限 0.5 GB）按小数解析——
/// 走 `parseInt` 会把 0.5 截成 0（= 不限，真机验收缺陷 #4）。解析不出数一律回落出厂值。
fn number_value(step: f64, default_value: f64, raw: &str) -> Value {
    if step.fract() == 0.0 {
        return Value::from(parse_int_prefix(raw).unwrap_or(default_value as i64));
    }
    let n = parse_f64(raw);
    Value::from(if n.is_finite() { n } else { default_value })
}

/// JS `parseInt(raw, 10)`：去前导空白、可带正负号、取最长数字前缀；一位数字都没有为 `None`。
pub(super) fn parse_int_prefix(raw: &str) -> Option<i64> {
    let t = raw.trim_start();
    let (negative, rest) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let end = rest
        .bytes()
        .position(|c| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let n: i64 = rest[..end].parse().ok()?;
    Some(if negative { -n } else { n })
}

/// 开关写回；主播模式开启走隐私 fail-close 口径（TS `bindPrivacyEvents`）：先就地把帧里的对手名换成占位（不等宿主
/// 脱敏快照），写入失败时开关弹回、对手名还原并明说（IR-E-14）。战棋英雄名主窗没有页面画，不照搬（w3-ui-proj §1）。
fn switch_changed(env: SettingsCtx, key: &str, on: bool) {
    let patch = one(key, Value::Bool(on));
    if key != "streamerMode" || !on {
        spawn_write(env, patch);
        return;
    }
    let app = env.app;
    let source_seq = app.state.with_untracked(|s| s.as_ref().map(|s| s.seq));
    let before = app
        .state
        .with_untracked(|s| s.as_deref().and_then(|s| s.opp.name.clone()));
    let masked = app.tr.now().text("mask.opponent");
    if before.is_some() {
        set_opp_name(env, Some(masked.clone()));
    }
    spawn_local(async move {
        if write_outcome(env, patch, true).await != WriteOutcome::Failed {
            return;
        }
        // 失败只能撤回自己遮住的那一帧；新操作或宿主新对局的名字不能被旧回包覆盖。
        let same_frame = app.state.with_untracked(|s| {
            s.as_ref().is_some_and(|s| {
                Some(s.seq) == source_seq && s.opp.name.as_deref() == Some(masked.as_str())
            })
        });
        if before.is_some() && same_frame {
            set_opp_name(env, before);
        }
        feedback::toast(
            ToastKind::Err,
            app.tr.now().text("settings.streamerMode.enableFailed"),
        );
    });
}

/// 改帧里的对手名（只有主播模式乐观脱敏 / 回滚用）。
///
/// 帧的 `Arc` 平时只有状态信号自己持有（页面只临时 `get` 副本、不长期留），这里原地改，不用 `Arc::make_mut`——后者要
/// `MainState: Clone`，整帧克隆在主窗包里一份就 15 KB raw。万一此刻被共享，就只照常通知、不改值：主窗没有任何页面读
/// `opp.name`（读点见 `app/frame.rs` 模块头，只有卡组页读 `opp.deckImported`），观察不到差别。
fn set_opp_name(env: SettingsCtx, name: Option<String>) {
    env.app.state.update(|s| put_opp_name(s, name));
}

/// [`set_opp_name`] 的落值：帧的 `Arc` 独占时原地改；被共享时不改。
fn put_opp_name(frame: &mut Option<std::sync::Arc<crate::app::MainState>>, name: Option<String>) {
    if let Some(frame) = frame.as_mut().and_then(std::sync::Arc::get_mut) {
        frame.opp.name = name;
    }
}

/// 切界面模式（TS `writeUiMode`；WASM 起由宿主 `set-ui-mode` 在设置串行闸下拼补丁，计数器待确认层随请求带上）：先按目标
/// 形态重排（不等往返）；本地值与其他行同一套去留（[`Book::land`]：失败撤回、写成等帧追平再撤），所以形态只重排这一次
/// （r13 ①：此前回包即撤，旧帧把形态排回去、新帧再排过来，共重建三次）。重排会重建模式开关，原先聚焦在它上面就送回去。
pub(super) fn switch_mode(env: SettingsCtx, expert: bool) {
    let Some(state) = env.app.state.get_untracked() else {
        return;
    };
    let mode = if expert {
        UiMode::Expert
    } else {
        UiMode::Normal
    };
    let req = counter_pending::ui_mode_request(
        mode,
        UiModeSource::Settings,
        None,
        &state.settings.counter_modes,
    );
    let local = Value::String(if expert { "expert" } else { "normal" }.to_owned());
    let Some(seq) = env.book.try_update(|b| {
        b.preview(UI_MODE, local.clone());
        b.bump(UI_MODE)
    }) else {
        return;
    };
    dom::keep_focus("set-ui-mode");
    let tr = env.app.tr;
    spawn_local(async move {
        let ok = set_ui_mode(tr, req).await;
        // 写失败时形态要排回去（又一次重建）：焦点同样送回
        dom::keep_focus("set-ui-mode");
        let now = frame_now(env);
        env.book.try_update(|b| {
            b.land(
                UI_MODE,
                seq,
                &local,
                ok,
                now.get(UI_MODE).unwrap_or(&Value::Null),
            )
        });
        arm_fade(env, vec![(UI_MODE.to_owned(), seq)]);
    });
}

/// 分段选定一项：「基底」连同背景色（D2-01，TS `baseSwitchPatch`）、「显示内容」一次写档位的全部键（`detail_level_patch`）。
fn seg_pick(env: SettingsCtx, item: &web_sys::Element) {
    if item.has_attribute("disabled") {
        return;
    }
    let (Some(seg), Some(value)) = (item.parent_element(), item.get_attribute("data-value")) else {
        return;
    };
    let Some((schema, idx)) = env.row_of(&seg.id()) else {
        return;
    };
    match schema.rows.get(idx).map(|r| (&r.control, r.key.as_deref())) {
        Some((SettingControl::DetailLevel { keys, levels }, _)) => {
            if let Some(level) = levels.iter().find(|l| l.value == value) {
                spawn_write(env, detail_level_patch(keys, level));
            }
        }
        // 外观组的两个分段（基底 / 背景模式）：写回同时即时换肤（TS `bindSkinSeg`）
        Some((SettingControl::Seg { .. }, Some("skinBase"))) => {
            super::skin::change_base(env, value)
        }
        Some((SettingControl::Seg { .. }, Some(key))) => {
            write_skin(env, one(key, Value::String(value)))
        }
        _ => {}
    }
}

/// 外观组不经 input / select 的控件写回（分段 / 色点 / 「恢复默认」，r13 ⑦）：当场换肤（TS `applyLiveSkin({ ...s, ...patch })`，
/// [`super::skin::preview_patch`]），写失败扳回宿主那一套、签名与原因行按落盘值复位（同画廊预设，
/// [`super::skin::revert_failed_write`]）；写成后以宿主回推为准。
pub(super) fn write_skin(env: SettingsCtx, patch: Map<String, Value>) {
    super::skin::preview_patch(env, &patch);
    // 在同步事件中登记所有权；同一轮点击 A/B 也不能由任务调度次序倒置预览。
    let Some(seqs) = env.book.try_update(|b| {
        patch
            .iter()
            .map(|(k, v)| (k.clone(), b.begin(k, v.clone())))
            .collect()
    }) else {
        return;
    };
    spawn_local(async move {
        perform_write(env, patch, seqs, false).await;
    });
}

/// 预览也拥有逐键序号，同一值重新预览仍会使旧写回失效。
pub(super) fn preview_skin_values(env: SettingsCtx, patch: &Map<String, Value>) {
    env.book.try_update(|b| {
        for (key, value) in patch {
            if key.starts_with("skin") {
                b.preview(key, value.clone());
            }
        }
    });
}

/// 色点 / 「恢复默认」对应的设置键：同一行取色器的 `data-setting`。
fn color_key(el: &web_sys::Element) -> Option<String> {
    closest(el, ".setting-row")?
        .query_selector("input[type=color]")
        .ok()
        .flatten()?
        .get_attribute("data-setting")
}

fn pick_color(env: SettingsCtx, dot: &web_sys::Element, color: String) {
    if let Some(key) = color_key(dot) {
        write_skin(env, one(&key, Value::String(color)));
    }
}

/// 「恢复默认」：背景色取当前预设在当前基底下的底色（浅色基底下复位成出厂深色没有意义，D2-01）。
fn reset_color(env: SettingsCtx, btn: &web_sys::Element) {
    let Some(key) = color_key(btn) else {
        return;
    };
    if key == "skinBgColor" {
        super::skin::reset_background(env);
        return;
    }
    let color = btn.get_attribute("data-color");
    if let Some(color) = color.filter(|c| !c.is_empty()) {
        write_skin(env, one(&key, Value::String(color)));
    }
}

/// 眼睛：密码框明文 / 掩码切换（只改 DOM，同 TS `bindSecretEyes`）。
fn toggle_secret(btn: &web_sys::Element) {
    let Some(input) = btn
        .parent_element()
        .and_then(|p| p.query_selector("input").ok().flatten())
        .and_then(|i| i.dyn_into::<web_sys::HtmlInputElement>().ok())
    else {
        return;
    };
    let show = input.type_() == "password";
    input.set_type(if show { "text" } else { "password" });
    if let Some(glyph) = btn.query_selector("use").ok().flatten() {
        let _set = glyph.set_attribute("href", if show { "#i-eye-off" } else { "#i-eye" });
    }
    let _set = btn.set_attribute("aria-pressed", if show { "true" } else { "false" });
}

fn set_validity(el: &web_sys::Element, text: &str) {
    if let Some(input) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        input.set_custom_validity(text);
        if !text.is_empty() {
            let _shown = input.report_validity();
        }
    }
}

/// 密钥保存（TS `bindSecretInput`）：成功回显掩码；失败保留原值、控件上就地提示（再输入即清）。
async fn save_secret(tr: Tr, input: web_sys::Element, key: String) {
    let value = value_of(&input);
    set_validity(&input, "");
    let args = json!({ "patch": one(&key, Value::String(value)) });
    let ok = match bridge::call(SET_SETTING, args)
        .await
        .and_then(|v| bridge::decode_reply_with(SET_SETTING, &v, crate::tree_de::ipc_applied))
    {
        Ok(reply) if reply.ok => true,
        Ok(reply) => {
            report_refused(SET_SETTING, reply.error.as_deref());
            false
        }
        Err(err) => {
            bridge::report_error(SET_SETTING, &err);
            false
        }
    };
    if ok {
        if let Some(el) = input.dyn_ref::<web_sys::HtmlInputElement>() {
            el.set_value(SECRET_PLACEHOLDER);
        }
        return;
    }
    let text = tr.now().text_or(
        "settings.secretSaveFailed",
        "Failed to save the secret; previous value unchanged, please retry",
    );
    set_validity(&input, &text);
}

/* ───────────────────────── 就地校验（TS `showHsPathState` / `showProxyUrlState`） ───────────────────────── */

/// 炉石安装目录的形状（TS `hsPathShapeValid`）：空串 = 自动探测；只收本地盘符绝对路径，拒 UNC 与 `C:foo`。
pub(super) fn hs_path_shape_valid(value: &str) -> bool {
    let t = value.trim();
    if t.is_empty() {
        return true;
    }
    if t.contains('\0') {
        return false;
    }
    let b = t.as_bytes();
    let sep = |c: u8| c == b'\\' || c == b'/';
    if b.len() >= 2 && sep(b[0]) && sep(b[1]) {
        return false;
    }
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && sep(b[2])
}

/// 手动代理地址的形状（TS `proxyUrlShapeValid`，与宿主 `sanitize_proxy_url` 同口径）。
pub(super) fn proxy_url_shape_valid(value: &str) -> bool {
    let t = value.trim();
    if t.is_empty() || t.encode_utf16().count() > 512 {
        return false;
    }
    let explicit = t.find("://").filter(|&i| {
        i > 0
            && t[..i]
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'.' | b'-'))
    });
    let (scheme, rest) = match explicit {
        Some(i) => (t[..i].to_ascii_lowercase(), &t[i + 3..]),
        None => ("http".to_owned(), t),
    };
    if !matches!(scheme.as_str(), "http" | "https" | "socks4" | "socks5") {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let (host_ok, port) = match host_port.strip_prefix('[') {
        Some(inner) => match inner.find(']') {
            Some(j) => (
                j > 0
                    && inner[..j]
                        .bytes()
                        .all(|c| c.is_ascii_hexdigit() || c == b':' || c == b'.'),
                &inner[j + 1..],
            ),
            None => return false,
        },
        None => {
            let (host, port) = host_port
                .find(':')
                .map_or((host_port, ""), |j| host_port.split_at(j));
            (
                !host.is_empty()
                    && !host
                        .chars()
                        .any(|c| c.is_whitespace() || matches!(c, ':' | '[' | ']' | '@')),
                port,
            )
        }
    };
    if !host_ok {
        return false;
    }
    if port.is_empty() {
        return true;
    }
    let Some(digits) = port.strip_prefix(':') else {
        return false;
    };
    (1..=5).contains(&digits.len())
        && digits.bytes().all(|c| c.is_ascii_digit())
        && digits.parse::<u32>().is_ok_and(|p| p <= 65_535)
}

/// 安装目录不被采用的原因码 → 文案键（TS `hsPathRejectText`：未知码按「不是炉石目录」说）。
fn hs_reject_key(code: &str) -> String {
    let known = matches!(code, "shape" | "missing" | "notHs");
    format!(
        "settings.hsPath.reject.{}",
        if known { code } else { "notHs" }
    )
}

/// 行的就地校验错误（行状态 Memo 里调，订阅生效设置 / 帧 / 字典）：安装目录形状不对优先，形状对但宿主说这条路径
/// 没被采用就说原因（只对已保存的值）；代理地址只在「手动指定」下判。
pub(super) fn check_error(env: SettingsCtx, key: Option<&str>) -> Option<String> {
    let tr = env.app.tr;
    let text_at = |m: &Map<String, Value>, k: &str| {
        m.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    match key? {
        "hsPath" => {
            let value = env.settings.with(|m| text_at(m, "hsPath"));
            if !hs_path_shape_valid(&value) {
                return Some(crate::pages::t_or(
                    tr,
                    "settings.hsPathInvalid",
                    "Invalid install path".to_owned(),
                ));
            }
            let rejected = env.hs.with(|h| h.rejected.clone())?;
            let saved = env.frame.with(|m| text_at(m, "hsPath"));
            let value = value.trim();
            (!value.is_empty() && value == saved.trim()).then(|| tr.get(&hs_reject_key(&rejected)))
        }
        "proxyUrl" => {
            let (value, manual) = env
                .settings
                .with(|m| (text_at(m, "proxyUrl"), text_at(m, "proxyMode") == "manual"));
            (manual && !proxy_url_shape_valid(&value)).then(|| {
                tr.get(if value.trim().is_empty() {
                    "settings.proxyUrlEmpty"
                } else {
                    "settings.proxyUrlInvalid"
                })
            })
        }
        _ => None,
    }
}

/* ───────────────────────── 动作 ───────────────────────── */

/// 系统组「恢复上次设置」可不可点（`mode` 快照里有现行设置键，TS `hasSnapshot`）。
pub(super) fn has_mode_snapshot(settings: &Map<String, Value>) -> bool {
    let raw = settings
        .get("prevSettingsSnapshot")
        .and_then(Value::as_str)
        .unwrap_or_default();
    has_snapshot(raw, SettingsSnapshotKind::Mode, |k| {
        settings.contains_key(k)
    })
}

/// 破坏性 / 需确认动作的确认框（TS `confirmByKey(id, danger)`：确认键 danger 时取 `modal.<id>.confirm`，否则通用「确定」）。
pub(super) fn confirm_spec(tr: Tr, id: &str, danger: bool) -> ConfirmSpec {
    let dict = tr.now();
    ConfirmSpec {
        title: dict.text(&format!("modal.{id}.title")),
        body: dict.text(&format!("modal.{id}.body")),
        confirm_label: if danger {
            dict.text_or(&format!("modal.{id}.confirm"), "")
        } else {
            String::new()
        },
        danger,
    }
}

/// 「复位悬浮层布局」一次写回的补丁（TS `OVERLAY_LAYOUT_RESET_PATCH`，D1-03：全部位置键回 `{-1,-1}`、两个面板尺寸回出厂值）。
/// 对手面板的出厂宽是「自动」（`w = -1`，悬浮层按客户区宽高比取缺省宽）。
fn layout_reset_patch() -> Value {
    let anchor = json!({ "x": -1, "y": -1 });
    let size = json!({ "w": 280, "h": -1 });
    let auto_size = json!({ "w": -1, "h": -1 });
    let mut patch = Map::new();
    for key in [
        "overlayPosDeck",
        "overlayPosOpp",
        "overlayPosBg",
        "overlayPosArena",
        "overlayPosMulligan",
        "overlayPosOppHandMarkers",
        "overlayPosStreamerMask",
        "overlayPosStreamerMaskBg",
    ] {
        patch.insert(key.to_owned(), anchor.clone());
    }
    patch.insert("overlaySizeDeck".to_owned(), size);
    patch.insert("overlaySizeOpp".to_owned(), auto_size);
    Value::Object(patch)
}

async fn reset_overlay(tr: Tr) {
    if !feedback::confirm(confirm_spec(tr, "resetLayout", false)).await {
        return;
    }
    let args = json!({ "patch": layout_reset_patch() });
    match bridge::call(SET_SETTING, args)
        .await
        .and_then(|v| bridge::decode_reply_with(SET_SETTING, &v, crate::tree_de::ipc_applied))
    {
        Ok(reply) if reply.ok => toast_saved(tr),
        Ok(reply) => {
            report_refused(SET_SETTING, reply.error.as_deref());
            toast_save_failed(tr);
        }
        Err(err) => {
            bridge::report_error(SET_SETTING, &err);
            toast_save_failed(tr);
        }
    }
}

/// 「恢复上次设置」（`mode` 快照）：写成才提示「已保存」（保存点 / 失败提示 / 皮肤闸原因见 [`restore_snapshot`]）。
async fn restore_prev(env: SettingsCtx) {
    if restore_snapshot(env, SettingsSnapshotKind::Mode).await {
        toast_saved(env.app.tr);
    }
}

/// `restore-prev-settings` 的具名参数：`{ payload: RestorePrevSettingsRequest { kind } }` 的线上形状。
fn restore_args(kind: SettingsSnapshotKind) -> Value {
    json!({ "payload": { "kind": kind.as_str() } })
}

/// `restore-prev-settings` 的回包 → 写回事务怎么落定：`Some(回包)` 交 [`settle`]（`Some(None)` = 失败信封 / 桥失败，各键记失败）；
/// `None` = 宿主一键没写、也没摘高级层（`restored: false`：这一类已无可恢复的键，或整份补丁被更晚到达的写覆盖）——撤掉不记成败。
fn restore_settlement(reply: Option<RestorePrevSettingsReply>) -> Option<Option<IpcApplied>> {
    match reply {
        None => Some(None),
        Some(r) if !r.restored && r.skin_issues.is_none() => None,
        Some(r) => Some(Some(IpcApplied {
            ok: true,
            apply_errors: r.apply_errors,
            skin_issues: r.skin_issues,
            ..IpcApplied::default()
        })),
    }
}

/// 两个「恢复」入口（系统组「恢复上次设置」= `mode`、皮肤画廊「恢复上一个」= `skin`）的写回事务，与其他行同一套保存点（TS
/// `restorePrev` → `writeSettings`；LOG-r12 §6.2 P4「恢复上一个不亮保存点」）。补丁照旧由宿主 `restore-prev-settings` 在设置
/// 串行闸下按落盘槽位拼、净化、按到达序写（r10 既定）；本页按帧里的槽位用同一个 `restore_patch` 拼出同一份补丁，逐键记账、亮
/// 「写入中」、待确认值先回显，回包后照 [`settle`] 落定：写成亮「已保存」并等帧追平再撤，皮肤闸摘掉的 `skinAdvancedJson` 记失败、
/// 原因交皮肤编辑器（`SettingsCtx::skin_issues`），有失败 toast `toast.settingFailed`（同 TS `writeSettings`），副作用没生效 warn。
/// 这一类没有可恢复的键时不发命令（TS `if (!keys.length) return`）。返回是否写成（调用方据此提示「已保存」）。
pub(super) async fn restore_snapshot(env: SettingsCtx, kind: SettingsSnapshotKind) -> bool {
    let frame = frame_now(env);
    let raw = frame
        .get(PREV_SETTINGS_SNAPSHOT_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    let Some(patch) = restore_patch(raw, kind, |k| frame.contains_key(k)) else {
        return false;
    };
    let Some(seqs) = env.book.try_update(|b| {
        patch
            .iter()
            .map(|(k, v)| (k.clone(), b.begin(k, v.clone())))
            .collect::<Vec<_>>()
    }) else {
        return false;
    };
    let reply = match bridge::call(RESTORE_PREV, restore_args(kind))
        .await
        .and_then(|v| {
            bridge::decode_ipc_reply_with(RESTORE_PREV, &v, crate::tree_de::restore_settings)
        }) {
        Ok(IpcReply::Data(reply)) => Some(reply),
        Ok(IpcReply::Failed(refused)) => {
            report_refused(RESTORE_PREV, refused.error.as_deref());
            None
        }
        Err(err) => {
            bridge::report_error(RESTORE_PREV, &err);
            None
        }
    };
    let restored = reply.as_ref().is_some_and(|r| r.restored);
    match restore_settlement(reply) {
        Some(applied) => {
            settle(env, &patch, seqs, applied, false) == WriteOutcome::Saved && restored
        }
        None => {
            env.book.try_update(|b| {
                for (key, seq) in &seqs {
                    b.drop_write(key, *seq, patch.get(key).unwrap_or(&Value::Null));
                }
            });
            false
        }
    }
}

async fn copy_http(env: SettingsCtx) {
    let Some(url) = env.http_url.try_get_untracked().flatten() else {
        return;
    };
    let dict = env.app.tr.now();
    if dom::write_clipboard(&url).await {
        feedback::toast(
            ToastKind::Ok,
            dict.text_or("settings.httpOverlay.copied", "Copied"),
        );
    } else {
        // 剪贴板失败时不把 token 写进页面，只给 toast
        feedback::toast(
            ToastKind::Err,
            dict.text_or("settings.httpOverlay.copyFailed", "Copy failed"),
        );
    }
}

/// 「换新地址」：danger 二次确认 → 宿主换 token → 新地址直接回显（TS `rotateHttpOverlayToken`）。
async fn rotate_http(env: SettingsCtx, btn: web_sys::Element) {
    let tr = env.app.tr;
    if env.http_url.try_get_untracked().flatten().is_none() {
        return;
    }
    if !feedback::confirm(confirm_spec(tr, "rotateToken", true)).await {
        return;
    }
    let was = dom::loading(&btn, true, false);
    let res = bridge::call(ROTATE_TOKEN, Value::Null).await.and_then(|v| {
        bridge::decode_ipc_reply_with(ROTATE_TOKEN, &v, crate::tree_de::rotate_token)
    });
    dom::loading(&btn, false, was);
    let refused = match res {
        Ok(IpcReply::Data(reply)) if reply.ok => {
            env.http_url.try_set(reply.url);
            toast_saved(tr);
            return;
        }
        Ok(IpcReply::Data(reply)) => reply.error,
        Ok(IpcReply::Failed(reply)) => reply.error,
        Err(err) => {
            bridge::report_error(ROTATE_TOKEN, &err);
            toast_save_failed(tr);
            return;
        }
    };
    report_refused(ROTATE_TOKEN, refused.as_deref());
    toast_save_failed(tr);
}

/// 清除战绩的结果文案（TS `clearMatchesResultText`，M-01）：成功带备份路径，各失败原因各自成句。
pub(super) fn clear_matches_text(dict: &I18n, r: &ClearMatchesReply) -> String {
    let backup_path = r.backup_path.as_deref().filter(|p| !p.is_empty());
    if r.ok {
        return match backup_path {
            Some(path) => {
                dict.format_plural("settings.clearMatches.ok", r.cleared, &[("path", path)])
            }
            None => dict.format_plural("settings.clearMatches.okNoBackup", r.cleared, &[]),
        };
    }
    match r.error.as_deref() {
        Some("backup") => return dict.text("settings.clearMatches.backupFailed"),
        Some("flush") => return dict.text("settings.clearMatches.flushFailed"),
        _ => {}
    }
    let base = match backup_path {
        Some(path) => dict.format("settings.clearMatches.writeFailed", &[("path", path)]),
        None => dict.text("settings.clearMatches.err"),
    };
    let steps = r.steps.as_deref().unwrap_or_default();
    let backups = r.backups.as_deref().unwrap_or_default();
    if steps.is_empty() && backups.is_empty() {
        return base;
    }
    let steps = if steps.is_empty() {
        "—".to_owned()
    } else {
        steps.join(", ")
    };
    let paths = if backups.is_empty() {
        backup_path.unwrap_or("—").to_owned()
    } else {
        backups.join("; ")
    };
    let detail = dict.format(
        "settings.clearMatches.steps",
        &[("steps", steps.as_str()), ("paths", paths.as_str())],
    );
    format!("{base} {detail}")
}

/// 「清除全部战绩」：danger 二次确认 → loading → 结果只写一处（成功 toast 带「撤销」、失败写行内，IR2-E-41 / F2-13）。
async fn clear_matches(env: SettingsCtx, btn: web_sys::Element) {
    let tr = env.app.tr;
    if !feedback::confirm(confirm_spec(tr, "clearMatches", true)).await {
        return;
    }
    let was = dom::loading(&btn, true, false);
    let res = bridge::call(CLEAR_MATCHES, Value::Null)
        .await
        .and_then(|v| {
            bridge::decode_ipc_reply_with(CLEAR_MATCHES, &v, crate::tree_de::clear_matches)
        });
    dom::loading(&btn, false, was);
    let dict = tr.now();
    let reply = match res {
        Ok(IpcReply::Data(reply)) => reply,
        Ok(IpcReply::Failed(refused)) => {
            report_refused(CLEAR_MATCHES, refused.error.as_deref());
            env.clear_msg
                .try_set(dict.text("settings.clearMatches.err"));
            return;
        }
        Err(err) => {
            bridge::report_error(CLEAR_MATCHES, &err);
            env.clear_msg
                .try_set(dict.text("settings.clearMatches.err"));
            return;
        }
    };
    let text = clear_matches_text(&dict, &reply);
    env.clear_msg.try_set(if reply.ok {
        String::new()
    } else {
        text.clone()
    });
    if reply.ok && reply.undo_backup.is_some() {
        feedback::toast_with_action(
            ToastKind::Ok,
            text,
            dict.text("settings.clearMatches.undo"),
            move || spawn_local(undo_clear(env)),
            15_000,
        );
    } else if reply.ok {
        feedback::toast(ToastKind::Ok, text);
    }
}

/// 清除战绩的「撤销」：恢复最新一份清除前备份包（宿主暂存后自动重启换入）。
async fn undo_clear(env: SettingsCtx) {
    env.clear_msg.try_set(String::new());
    restore_data(env.app.tr, None, true).await;
}

/// restore-data 失败 toast 的正文（`error` 不是 `cancel` / `empty`）：有短因写 `status.restoreFailedWhy{err}`（通用短因换
/// toast 措辞，见 [`crate::ui_text::failed_why_text`]）；没有短因照旧 `status.restoreFailed`。显示宿主短因本身是 r13 §6.2
/// 用户裁定的有意差异（TS 只写「恢复失败」）。
fn restore_failed_text(
    dict: &I18n,
    reason: Option<&UiText>,
    render: impl FnOnce(&UiText) -> String,
) -> String {
    crate::ui_text::failed_why_text(dict, "status.restoreFailedWhy", reason, render, || {
        dict.text("status.restoreFailed")
    })
}

/// restore-data 回 `invalid`（审阅 A01：备份没通过恢复前校验，当前数据一概没动）的 toast 正文：有短因（缺陷类别
/// `restore.defect.*`，带问题文件名）写 `status.restoreInvalidWhy{err}`；没有短因写 `status.restoreInvalid`。
fn restore_invalid_text(
    dict: &I18n,
    reason: Option<&UiText>,
    render: impl FnOnce(&UiText) -> String,
) -> String {
    crate::ui_text::failed_why_text(dict, "status.restoreInvalidWhy", reason, render, || {
        dict.text("status.restoreInvalid")
    })
}

/// 整条恢复流程单飞，预览、取消和最终确认都由同一次操作接续。
async fn restore_data(tr: Tr, btn: Option<web_sys::Element>, pre_clear: bool) {
    if RESTORE_PENDING.replace(true) {
        return;
    }
    let was = btn.as_ref().map(|b| dom::loading(b, true, false));
    let res = bridge::call(
        RESTORE_DATA,
        json!({ "opts": { "action": "preview", "preClear": pre_clear } }),
    )
    .await
    .and_then(|v| bridge::decode_reply_with(RESTORE_DATA, &v, crate::tree_de::restore_data));
    // disabled 会把焦点移到 body，重新启用不会自动归还；开框前补回触发点，
    // 文件夹选择取消 / 失败也走此处。等待期间已转移到别的控件时不抢焦点。
    if let (Some(b), Some(was)) = (&btn, was) {
        dom::loading(b, false, was);
        if b.is_connected()
            && dom::document()
                .and_then(|d| d.active_element())
                .is_some_and(|active| active.tag_name() == "BODY")
        {
            feedback::focus_quietly(b);
        }
    }
    restore_flow(tr, res).await;
    RESTORE_PENDING.set(false);
}

async fn restore_flow(tr: Tr, mut res: Result<RestoreDataReply, bridge::BridgeError>) {
    if let Ok(reply) = &res {
        if let Some(preview) = reply.preview.as_ref().filter(|_| reply.ok) {
            let confirmed = super::restore::confirm(tr, preview).await;
            let action = if confirmed { "confirm" } else { "cancel" };
            res = bridge::call(RESTORE_DATA, json!({ "opts": { "action": action } }))
                .await
                .and_then(|v| {
                    bridge::decode_reply_with(RESTORE_DATA, &v, crate::tree_de::restore_data)
                });
        }
    }
    let dict = tr.now();
    match res {
        Ok(reply) if reply.ok && reply.restarting == Some(true) => {
            let n = reply.restored.as_ref().map_or(0, Vec::len) as i64;
            feedback::toast(
                ToastKind::Ok,
                dict.format_plural("status.restoreDone", n, &[]),
            );
        }
        Ok(reply) if reply.ok => {}
        Ok(reply) => match reply.error.as_deref() {
            Some("cancel") => {}
            Some("empty") => feedback::toast(ToastKind::Err, dict.text("status.restoreEmpty")),
            Some("busy") => feedback::toast(ToastKind::Info, dict.text("restore.preview.busy")),
            Some("notprepared") => {
                feedback::toast(ToastKind::Err, dict.text("restore.preview.notPrepared"))
            }
            // 审阅 A01：备份损坏 / 不完整 / 不配套 / 来自更新版本——宿主已把细节记进日志，这里说清「没改任何数据」+ 哪类问题
            Some("invalid") => {
                let text = restore_invalid_text(&dict, reply.reason.as_ref(), |reason| {
                    crate::ui_text::render(tr, reason, "")
                });
                feedback::toast(ToastKind::Err, text);
            }
            code => {
                report_refused(RESTORE_DATA, code);
                // r13 b2-09：`write` 失败时宿主给 IO 原文的短因（`RestoreDataReply.reason`，TS `userErrText` 口径），
                // 写 `status.restoreFailedWhy{err}`（TS `runRestoreData` 有短因时的句子）；没有短因照旧 `restoreFailed`。
                // 短因只有「键 / 原文」两种形状、不含本地化数值，`lang` 用不上。通用短因换 toast 措辞（见 [`restore_failed_text`]）
                let text = restore_failed_text(&dict, reply.reason.as_ref(), |reason| {
                    crate::ui_text::render(tr, reason, "")
                });
                feedback::toast(ToastKind::Err, text);
            }
        },
        Err(err) => {
            bridge::report_error(RESTORE_DATA, &err);
            feedback::toast(ToastKind::Err, dict.text("status.restoreFailed"));
        }
    }
}

/// 「备份包含回放片段」复选框的文字（审阅 A03 跟进）：拿到回放目录体积写 `settings.backupReplaysSize{size}`（`size` 按
/// `formatByteCount` 口径，如「12.3 MB」），没拿到写 `settings.backupReplays`。
pub(super) fn backup_replays_label(dict: &I18n, bytes: Option<u64>) -> String {
    match bytes {
        Some(n) => {
            let size = crate::ui_text::format_byte_count(n as f64);
            dict.format("settings.backupReplaysSize", &[("size", size.as_str())])
        }
        None => dict.text("settings.backupReplays"),
    }
}

/// 立即备份（TS `runBackupData`）：成功说出落在哪个目录、toast 带「打开备份目录」。`include_replays` 即「备份包含回放
/// 片段」复选框（审阅 A03 跟进），取消勾选时宿主只带白名单文件与皮肤树。
async fn backup(tr: Tr, btn: web_sys::Element, include_replays: bool) {
    let was = dom::loading(&btn, true, false);
    let res = bridge::call(BACKUP_DATA, json!({ "includeReplays": include_replays })).await;
    // 宿主新增的 `overCap`（缺省 false）按字段名读（用户 10-11 裁定：超出备份上限后弹窗让用户选择删除）
    let over = res.as_ref().is_ok_and(crate::app::over_cap);
    let res = res
        .and_then(|v| bridge::decode_ipc_reply_with(BACKUP_DATA, &v, crate::tree_de::backup_data));
    dom::loading(&btn, false, was);
    let dict = tr.now();
    let reply = match res {
        Ok(IpcReply::Data(reply)) => reply,
        Ok(IpcReply::Failed(refused)) => BackupDataReply {
            error: refused.error,
            ..BackupDataReply::default()
        },
        Err(err) => {
            bridge::report_error(BACKUP_DATA, &err);
            BackupDataReply::default()
        }
    };
    if reply.ok && over {
        spawn_local(crate::app::show_backups(tr, true));
    }
    if reply.ok && !reply.copied.is_empty() {
        feedback::toast_with_action(
            ToastKind::Ok,
            backup_ok_text(&dict, &reply),
            dict.text("btn.openBackups"),
            move || spawn_local(open_backups(tr)),
            0,
        );
    } else if reply.ok {
        feedback::toast(ToastKind::Info, dict.text("matches.backup.empty"));
    } else if reply.error.as_deref() == Some("cancel") {
        feedback::toast(ToastKind::Info, dict.text("matches.backup.cancel"));
    } else {
        feedback::toast(ToastKind::Err, dict.text("matches.backup.err"));
    }
}

/// 「备份完成」里最多列出几个没跟随的链接。
const BACKUP_LINKS_SHOWN: usize = 3;

/// 「备份完成」toast 的正文：`matches.backup.ok`（文件数 + 落在哪个目录）；整树里有没跟随的链接时再接一句
/// `matches.backup.skippedLinks`（总数 + 前 [`BACKUP_LINKS_SHOWN`] 个相对路径，多出的写省略号）。
pub(super) fn backup_ok_text(dict: &I18n, reply: &BackupDataReply) -> String {
    let path = reply
        .path
        .as_deref()
        .filter(|p| !p.is_empty())
        .unwrap_or("—");
    let text = dict.format_plural(
        "matches.backup.ok",
        reply.copied.len() as i64,
        &[("path", path)],
    );
    let links = &reply.skipped_links;
    if links.is_empty() {
        return text;
    }
    let mut paths = links[..links.len().min(BACKUP_LINKS_SHOWN)].join(", ");
    if links.len() > BACKUP_LINKS_SHOWN {
        paths.push('…');
    }
    let skipped = dict.format_plural(
        "matches.backup.skippedLinks",
        links.len() as i64,
        &[("paths", paths.as_str())],
    );
    format!("{text} {skipped}")
}

/// 打开 `userData/backups`（TS `openBackupsFolder`）。
async fn open_backups(tr: Tr) {
    let ok = match bridge::call(OPEN_BACKUPS, Value::Null)
        .await
        .and_then(|v| bridge::decode_reply::<IpcOpenResult>(OPEN_BACKUPS, &v))
    {
        Ok(reply) => reply.ok,
        Err(err) => {
            bridge::report_error(OPEN_BACKUPS, &err);
            false
        }
    };
    if !ok {
        feedback::toast(
            ToastKind::Err,
            tr.now()
                .text_or("status.openBackupsFailed", "Could not open backup folder"),
        );
    }
}

/// 「查看恢复说明」（TS `bindRestoreGuide`，F2-12）：说明框里的「从备份恢复」点同页「数据与备份」一行的同一颗按钮。
fn restore_doc(tr: Tr) {
    let dict = tr.now();
    let shown = feedback::show_info(
        &dict.text("settings.restoreGuide.title"),
        |body| {
            for key in [
                "settings.restoreGuide.body1",
                "settings.restoreGuide.body2",
                "settings.restoreGuide.body3",
            ] {
                body.paragraph(&dict.text(key), "");
            }
        },
        vec![
            InfoAction::new("btn.openBackups", false, move || {
                spawn_local(open_backups(tr));
            }),
            InfoAction::new("btn.restoreData", true, || {
                dom::click_id("btn-settings-restore")
            }),
        ],
    );
    if !shown {
        leptos::logging::warn!("[hm-ui] 说明框宿主缺失，恢复说明没有打开");
    }
}

/// 「查看」：就地露出正在生效的那些专家设置行（普通模式深链逃生口，TS `revealExpertActive`），滚到第一行。
fn reveal_expert_active(env: SettingsCtx) {
    let Some(schema) = env.schema.try_get_untracked().flatten() else {
        return;
    };
    let anchors: Vec<String> = env.settings.with_untracked(|m| {
        expert_active_anchors(expert_entries(&schema), m)
            .into_iter()
            .map(str::to_owned)
            .collect()
    });
    let mut first = None;
    for anchor in &anchors {
        if dom::reveal_anchor(anchor) && first.is_none() {
            first = Some(anchor);
        }
    }
    if let Some(anchor) = first {
        dom::scroll_row_into_view(anchor);
    }
}

/// 底图选择失败原因 → 文案（TS `skinImageErrText`：没有对应键退回 `toast.imageFailed`）。
fn image_err(dict: &I18n, code: &str) -> String {
    let fallback = dict.text_or("toast.imageFailed", "Image failed");
    dict.text_or(&format!("skin.{code}"), &fallback)
}

/// 选底图（`url` = 宿主回的底图地址）/ 移除底图（空串）后宿主写下的两个皮肤键（TS `{ skinBgImage, skinBgMode }`）。
fn image_patch(url: &str) -> Map<String, Value> {
    let mode = if url.is_empty() { "color" } else { "image" };
    json_map(json!({ "skinBgImage": url, "skinBgMode": mode }))
}

/// 选底图 / 移除底图成功后当场换肤（TS 回包后 `applyLiveSkin`，r13 ⑦）；底图缩略图照旧等帧。
fn preview_image(env: SettingsCtx, url: &str) {
    super::skin::preview_patch(env, &image_patch(url));
}

async fn pick_image(env: SettingsCtx, btn: web_sys::Element) {
    let tr = env.app.tr;
    let was = dom::loading(&btn, true, false);
    let res = bridge::call(PICK_IMAGE, Value::Null).await.and_then(|v| {
        bridge::decode_ipc_reply_with(PICK_IMAGE, &v, crate::tree_de::skin_pick_image)
    });
    dom::loading(&btn, false, was);
    let dict = tr.now();
    match res {
        Ok(IpcReply::Data(reply)) => {
            preview_image(env, &reply.url);
            toast_saved(tr);
        }
        Ok(IpcReply::Failed(refused)) => {
            super::skin::report_skin_refusal(PICK_IMAGE, refused.error.as_deref());
            let code = refused.error.unwrap_or_default();
            if code != "cancel" {
                feedback::toast(ToastKind::Err, image_err(&dict, &code));
            }
        }
        Err(err) => {
            bridge::report_error(PICK_IMAGE, &err);
            feedback::toast(ToastKind::Err, image_err(&dict, "imageFailed"));
        }
    }
}

async fn remove_image(env: SettingsCtx, btn: web_sys::Element) {
    let tr = env.app.tr;
    let was = dom::loading(&btn, true, false);
    let res = bridge::call(REMOVE_IMAGE, Value::Null)
        .await
        .and_then(|v| bridge::decode_reply::<IpcResult>(REMOVE_IMAGE, &v));
    dom::loading(&btn, false, was);
    let dict = tr.now();
    let code = match res {
        Ok(reply) if reply.ok => {
            preview_image(env, "");
            feedback::toast(ToastKind::Ok, dict.text_or("toast.cleared", "Cleared"));
            return;
        }
        Ok(reply) => {
            super::skin::report_skin_refusal(REMOVE_IMAGE, reply.error.as_deref());
            reply.error.unwrap_or_else(|| "imageFailed".to_owned())
        }
        Err(err) => {
            bridge::report_error(REMOVE_IMAGE, &err);
            "imageFailed".to_owned()
        }
    };
    feedback::toast(ToastKind::Err, image_err(&dict, &code));
}

/// 「浏览…」：宿主弹目录选择并校验；不合格就地说原因、不写设置（F2-05）。
async fn browse_hs(env: SettingsCtx, btn: web_sys::Element) {
    const ROW: &str = "set-hspath";
    let tr = env.app.tr;
    let was = dom::loading(&btn, true, false);
    let res = bridge::call(PICK_HS_DIR, Value::Null)
        .await
        .and_then(|v| bridge::decode_reply::<PickHsInstallDirReply>(PICK_HS_DIR, &v));
    dom::loading(&btn, false, was);
    let reply = match res {
        Ok(reply) => reply,
        Err(err) => {
            bridge::report_error(PICK_HS_DIR, &err);
            toast_save_failed(tr);
            return;
        }
    };
    let dict = tr.now();
    let path = reply.path.unwrap_or_default();
    if reply.ok {
        dom::set_input_value(ROW, &path);
        env.row_errors.try_update(|e| e.remove(ROW));
        feedback::toast(
            ToastKind::Ok,
            dict.format("settings.hsPath.picked", &[("path", path.as_str())]),
        );
        return;
    }
    match reply.error.as_deref() {
        Some("cancel") => {}
        Some(code @ ("shape" | "missing" | "notHs")) => {
            let reason = dict.text(&hs_reject_key(code));
            let text = dict.format(
                "settings.hsPath.rejectWithPath",
                &[("reason", reason.as_str()), ("path", path.as_str())],
            );
            env.row_errors
                .try_update(|e| e.insert(ROW.to_owned(), text));
        }
        _ => toast_save_failed(tr),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "overlayOpacity";

    /// 帧里这一键的值（单键帧）。
    fn frame(v: Value) -> Map<String, Value> {
        one(KEY, v)
    }

    /// TS `settingWrite`：每键独立序号，过期回包不改账；失败记错、成功清错；成功点只在没再写过时淡出。
    #[test]
    fn write_book_drops_stale_replies() {
        let mut book = Book::default();
        let first = book.begin(KEY, json!(0.5));
        let second = book.begin(KEY, json!(0.6));
        assert_eq!(book.dots.get(KEY), Some(&Dot::Saving));
        assert!(
            !book.finish(KEY, first, false, &json!(0.5), &json!(0.4)),
            "旧回包过期"
        );
        assert_eq!(book.pending.get(KEY), Some(&json!(0.6)));
        assert!(book.finish(KEY, second, false, &json!(0.6), &json!(0.4)));
        assert!(book.pending.is_empty(), "失败立即撤回");
        assert!(book.failed.contains(KEY));
        assert_eq!(book.dots.get(KEY), Some(&Dot::Err));
        let third = book.begin(KEY, json!(0.7));
        assert!(!book.failed.contains(KEY), "再写一次先清错");
        assert!(book.finish(KEY, third, true, &json!(0.7), &json!(0.7)));
        assert!(book.pending.is_empty(), "回包时帧已追上：当场撤");
        book.fade(KEY, second);
        assert_eq!(book.dots.get(KEY), Some(&Dot::Ok), "旧序号不淡出新点");
        book.fade(KEY, third);
        assert!(book.dots.is_empty());
    }

    /// r13 ①「帧追平才撤」：回包早于帧（宿主广播 80 ms 去抖）时写成的值留着，旧帧不盖上来；帧里这一键动了才撤——
    /// 追上写入值（数按数值比），或被宿主规整成别的值。
    #[test]
    fn written_value_holds_until_the_frame_moves() {
        let mut book = Book::default();
        let seq = book.begin(KEY, json!(0.6));
        assert!(book.finish(KEY, seq, true, &json!(0.6), &json!(0.4)));
        assert_eq!(book.pending.get(KEY), Some(&json!(0.6)), "回包先到：不撤");
        assert!(
            !book.reconcile(&frame(json!(0.4))),
            "帧没动（旧帧 / 无关热帧）"
        );
        assert_eq!(book.pending.get(KEY), Some(&json!(0.6)));
        assert!(book.reconcile(&frame(json!(0.6))), "帧追上");
        assert!(book.pending.is_empty());
        assert!(!book.reconcile(&frame(json!(0.4))), "撤过就不再管这一键");

        let seq = book.begin(KEY, json!(0.95));
        book.finish(KEY, seq, true, &json!(0.95), &json!(0.4));
        assert!(
            book.reconcile(&frame(json!(0.9))),
            "宿主规整成别的值：以帧为准"
        );
        assert!(book.pending.is_empty());

        let seq = book.begin("skinBgBlur", json!(6.0));
        book.finish("skinBgBlur", seq, true, &json!(6.0), &json!(6));
        assert!(book.pending.is_empty(), "整数帧值与浮点写入值同值");
    }

    /// 帧一直不动（宿主把值规整回原值、或帧迟迟不来）：成功点淡出时兜底撤；之后同键又写过就不动新的。
    #[test]
    fn fade_releases_what_the_frame_never_confirmed() {
        let mut book = Book::default();
        let first = book.begin(KEY, json!(2.0));
        book.finish(KEY, first, true, &json!(2.0), &json!(1.0));
        book.fade(KEY, first);
        assert!(book.pending.is_empty() && book.dots.is_empty());

        let first = book.begin(KEY, json!(0.5));
        book.finish(KEY, first, true, &json!(0.5), &json!(1.0));
        let second = book.begin(KEY, json!(0.6));
        book.fade(KEY, first);
        assert_eq!(book.pending.get(KEY), Some(&json!(0.6)), "新写入在途");
        assert_eq!(book.dots.get(KEY), Some(&Dot::Saving));
        book.finish(KEY, second, true, &json!(0.6), &json!(1.0));
        assert!(!book.reconcile(&frame(json!(1.0))));
        assert!(book.reconcile(&frame(json!(0.6))));
    }

    #[test]
    fn skin_preview_owns_same_value_and_does_not_leave_an_old_saving_dot() {
        let mut book = Book::default();
        let a = book.begin("skinAccent", json!("#112233"));
        book.preview("skinAccent", json!("#112233"));
        assert!(!book.finish("skinAccent", a, false, &json!("#112233"), &json!("#ffffff")));
        assert_eq!(book.pending["skinAccent"], json!("#112233"));
        assert!(!book.failed.contains("skinAccent"));
        assert!(!book.dots.contains_key("skinAccent"));
        assert!(book.drop_preview("skinAccent"));
    }

    /// 滑杆拖动没停：在途写入回包时本地值已被更新的预览盖过——成败都不动预览（失败照旧记错、亮错点）；预览接管等帧的键。
    #[test]
    fn replies_leave_newer_previews_alone() {
        let mut book = Book::default();
        let seq = book.begin(KEY, json!(0.5));
        book.preview(KEY, json!(0.55));
        assert!(book.finish(KEY, seq, true, &json!(0.5), &json!(0.4)));
        assert_eq!(book.pending.get(KEY), Some(&json!(0.55)));
        assert!(!book.reconcile(&frame(json!(0.5))), "预览不等帧");
        assert_eq!(book.pending.get(KEY), Some(&json!(0.55)));

        let seq = book.begin(KEY, json!(0.7));
        book.preview(KEY, json!(0.72));
        assert!(book.finish(KEY, seq, false, &json!(0.7), &json!(0.5)));
        assert_eq!(book.pending.get(KEY), Some(&json!(0.72)));
        assert!(book.failed.contains(KEY));

        let seq = book.begin(KEY, json!(0.8));
        book.finish(KEY, seq, true, &json!(0.8), &json!(0.5));
        book.preview(KEY, json!(0.85));
        book.fade(KEY, seq);
        assert_eq!(book.pending.get(KEY), Some(&json!(0.85)), "淡出也不撤预览");
    }

    /// 模式开关（不亮保存点、只有序号）：失败撤回；写成等帧；连切两次时前一次的回包过期。
    #[test]
    fn mode_preview_follows_the_same_book() {
        let mut book = Book::default();
        book.preview(UI_MODE, json!("normal"));
        let seq = book.bump(UI_MODE);
        assert!(book.land(UI_MODE, seq, &json!("normal"), false, &json!("expert")));
        assert!(book.pending.is_empty(), "写失败：形态排回去");

        book.preview(UI_MODE, json!("normal"));
        let seq = book.bump(UI_MODE);
        book.land(UI_MODE, seq, &json!("normal"), true, &json!("expert"));
        assert_eq!(
            book.pending.get(UI_MODE),
            Some(&json!("normal")),
            "回包先到：形态不回跳"
        );
        assert!(book.dots.is_empty());
        let mut f = Map::new();
        f.insert(UI_MODE.to_owned(), json!("normal"));
        assert!(book.reconcile(&f));
        assert!(book.pending.is_empty());

        book.preview(UI_MODE, json!("expert"));
        let first = book.bump(UI_MODE);
        book.preview(UI_MODE, json!("normal"));
        let second = book.bump(UI_MODE);
        assert!(!book.land(UI_MODE, first, &json!("expert"), true, &json!("normal")));
        assert!(book.land(UI_MODE, second, &json!("normal"), true, &json!("normal")));
        assert!(book.pending.is_empty());
    }

    /// r13 ②：文本 / 取色离开时只收回纯本地预览（打一个字又删掉、没发 change）；发过 change 的写入在途 / 等帧时不动；
    /// 写成等帧后又改（预览接管）再改回原样离开，照样收回。
    #[test]
    fn leaving_a_field_drops_only_local_previews() {
        let mut book = Book::default();
        book.preview("hsPath", json!(r"C:\HS"));
        assert!(book.drop_preview("hsPath"));
        assert!(book.pending.is_empty());
        assert!(!book.drop_preview("hsPath"), "没有预览可收");

        let seq = book.begin("hsPath", json!(r"D:\HS"));
        assert!(!book.drop_preview("hsPath"), "change 已发、写入在途");
        book.finish("hsPath", seq, true, &json!(r"D:\HS"), &json!(""));
        assert!(!book.drop_preview("hsPath"), "写成、等帧");
        assert_eq!(book.pending.get("hsPath"), Some(&json!(r"D:\HS")));
        book.preview("hsPath", json!(r"D:\HS"));
        assert!(book.drop_preview("hsPath"));

        let seq = book.begin("skinAccent", json!("#ff0000"));
        book.finish(
            "skinAccent",
            seq,
            false,
            &json!("#ff0000"),
            &json!("#3b8de0"),
        );
        book.preview("skinAccent", json!("#00ff00"));
        assert!(book.drop_preview("skinAccent"), "写失败之后的预览照样收回");
    }

    /// r13 ⑦：选图 / 移除底图成功后预览用的补丁与宿主写下的两键一致（TS `{ ...s, skinBgImage: res.url, skinBgMode: 'image' }`
    /// / `{ skinBgImage: '', skinBgMode: 'color' }`）。
    #[test]
    fn image_preview_patch_matches_what_the_host_writes() {
        assert_eq!(
            Value::Object(image_patch("file:///C:/u/skins/current/bg.png")),
            json!({ "skinBgImage": "file:///C:/u/skins/current/bg.png", "skinBgMode": "image" })
        );
        assert_eq!(
            Value::Object(image_patch("")),
            json!({ "skinBgImage": "", "skinBgMode": "color" })
        );
    }

    #[test]
    fn seg_keys_wrap_and_jump() {
        assert_eq!(seg_step("ArrowRight", 1, 2), Some(0));
        assert_eq!(seg_step("ArrowLeft", 0, 3), Some(2));
        assert_eq!(seg_step("ArrowDown", 0, 3), Some(1));
        assert_eq!(seg_step("Home", 2, 3), Some(0));
        assert_eq!(seg_step("End", 0, 3), Some(2));
        assert_eq!(seg_step("Enter", 0, 3), None);
        assert_eq!(seg_step("Home", 0, 0), None);
    }

    /// JS `parseInt(raw, 10)`。
    #[test]
    fn parse_int_matches_js() {
        assert_eq!(parse_int_prefix("9666"), Some(9666));
        assert_eq!(parse_int_prefix("  12abc"), Some(12));
        assert_eq!(parse_int_prefix("-3"), Some(-3));
        assert_eq!(parse_int_prefix("+7.9"), Some(7));
        assert_eq!(parse_int_prefix(""), None);
        assert_eq!(parse_int_prefix("abc"), None);
    }

    /// 真机验收缺陷 #4：小数步长的数字框不按整数截断（0.5 GB 不能变成 0 = 不限）；整数步长仍照 `parseInt`。
    #[test]
    fn number_value_keeps_fraction_for_fractional_step() {
        assert_eq!(number_value(0.5, 2.0, "0.5"), Value::from(0.5));
        assert_eq!(number_value(0.5, 2.0, "1.5"), Value::from(1.5));
        assert_eq!(number_value(0.5, 2.0, "0"), Value::from(0.0));
        assert_eq!(
            number_value(0.5, 2.0, ""),
            Value::from(2.0),
            "清空回落出厂值"
        );
        assert_eq!(number_value(1.0, 9666.0, "4455"), Value::from(4455_i64));
        assert_eq!(number_value(1.0, 9666.0, "4455.7"), Value::from(4455_i64));
        assert_eq!(number_value(1.0, 9666.0, ""), Value::from(9666_i64));
    }

    /// TS `hsPathShapeValid`（sharedModules / rendererSettings 用例同组输入）。
    #[test]
    fn hs_path_shape() {
        assert!(hs_path_shape_valid(""));
        assert!(hs_path_shape_valid("   "));
        assert!(hs_path_shape_valid(r"C:\Program Files (x86)\Hearthstone"));
        assert!(hs_path_shape_valid("D:/Games/Hearthstone"));
        assert!(!hs_path_shape_valid(r"\\server\share\hs"));
        assert!(!hs_path_shape_valid("C:foo"));
        assert!(!hs_path_shape_valid("relative/path"));
        assert!(!hs_path_shape_valid("C:\\a\0b"));
    }

    /// TS `proxyUrlShapeValid`（IR2-G-17）。
    #[test]
    fn proxy_url_shape() {
        assert!(proxy_url_shape_valid("http://127.0.0.1:7890"));
        assert!(proxy_url_shape_valid("127.0.0.1:7890"));
        assert!(proxy_url_shape_valid("socks5://user:pass@proxy.local:1080"));
        assert!(proxy_url_shape_valid("https://[::1]:8443/path"));
        assert!(proxy_url_shape_valid("HTTP://Proxy"));
        assert!(!proxy_url_shape_valid(""));
        assert!(!proxy_url_shape_valid("ftp://proxy:21"));
        assert!(!proxy_url_shape_valid("socks6://proxy:1080"));
        assert!(!proxy_url_shape_valid("http://proxy:65536"));
        assert!(!proxy_url_shape_valid("http://proxy:123456"));
        assert!(!proxy_url_shape_valid("http://:8080"));
        assert!(!proxy_url_shape_valid("http://pro xy:80"));
        assert!(!proxy_url_shape_valid(&format!(
            "http://{}",
            "a".repeat(520)
        )));
    }

    fn dict() -> I18n {
        I18n::new(
            "en-US".to_owned(),
            [
                (
                    "settings.clearMatches.ok",
                    "Cleared {n} matches; backup at {path}",
                ),
                (
                    "settings.clearMatches.ok.one",
                    "Cleared 1 match; backup at {path}",
                ),
                ("settings.clearMatches.okNoBackup", "Cleared {n} matches"),
                ("settings.clearMatches.backupFailed", "Backup failed"),
                ("settings.clearMatches.flushFailed", "Flush failed"),
                (
                    "settings.clearMatches.writeFailed",
                    "Write failed; backup at {path}",
                ),
                ("settings.clearMatches.err", "Clear failed"),
                (
                    "settings.clearMatches.steps",
                    "(steps: {steps}; backups: {paths})",
                ),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        )
    }

    /// TS `clearMatchesResultText`（M-01）：成功带路径 / 无备份；backup / flush 各自成句；其余失败带步骤与备份路径。
    #[test]
    fn clear_matches_text_follows_ts() {
        let d = dict();
        let ok = ClearMatchesReply {
            ok: true,
            cleared: 30,
            backup_path: Some("/b/a".to_owned()),
            ..ClearMatchesReply::default()
        };
        assert_eq!(
            clear_matches_text(&d, &ok),
            "Cleared 30 matches; backup at /b/a"
        );
        let one = ClearMatchesReply {
            cleared: 1,
            ..ok.clone()
        };
        assert_eq!(
            clear_matches_text(&d, &one),
            "Cleared 1 match; backup at /b/a"
        );
        let no_backup = ClearMatchesReply {
            backup_path: Some(String::new()),
            ..ok
        };
        assert_eq!(clear_matches_text(&d, &no_backup), "Cleared 30 matches");
        let failed = |error: &str| ClearMatchesReply {
            error: Some(error.to_owned()),
            ..ClearMatchesReply::default()
        };
        assert_eq!(clear_matches_text(&d, &failed("backup")), "Backup failed");
        assert_eq!(clear_matches_text(&d, &failed("flush")), "Flush failed");
        assert_eq!(clear_matches_text(&d, &failed("write")), "Clear failed");
        let detailed = ClearMatchesReply {
            backup_path: Some("/b/a".to_owned()),
            steps: Some(vec!["backup".to_owned(), "truncate".to_owned()]),
            ..failed("write")
        };
        assert_eq!(
            clear_matches_text(&d, &detailed),
            "Write failed; backup at /b/a (steps: backup, truncate; backups: /b/a)"
        );
    }

    /// TS `OVERLAY_LAYOUT_RESET_PATCH`（D1-03）：补丁整份等于 TS 冻结夹具（`hm-app/tests/fixtures/ts-default-settings.json`）
    /// 里的全部 `overlayPos*` / `overlaySize*` 键与出厂值——漏键（误拖后只能手改 settings.json）、多键、复位值不是出厂值都红。
    /// 夹具布局键与宿主 `SETTING_SCHEMA` 逐一相同、宿主出厂值一致，由 hm-app `tests/port_settings_schema.rs` 的
    /// `overlay_layout_keys_match_the_ts_fixture_with_factory_values` 钉住（A10：取代那边按原文读本函数源码的对拍）。
    #[test]
    fn layout_reset_patch_covers_every_layout_key() {
        let fixture: Map<String, Value> = serde_json::from_str(include_str!(
            "../../../../hm-app/tests/fixtures/ts-default-settings.json"
        ))
        .expect("夹具是 JSON 对象");
        let want: Map<String, Value> = fixture
            .into_iter()
            .filter(|(key, _)| key.starts_with("overlayPos") || key.starts_with("overlaySize"))
            .collect();
        assert!(want.len() >= 10, "夹具里只有 {} 个布局键", want.len());
        assert_eq!(layout_reset_patch(), Value::Object(want));
    }

    #[test]
    fn mode_snapshot_needs_a_current_key() {
        let mut settings = json_map(json!({ "uiMode": "expert", "showEffects": true }));
        assert!(!has_mode_snapshot(&settings), "槽位缺省");
        settings.insert(
            "prevSettingsSnapshot".to_owned(),
            json!(r#"{"__v":2,"mode":{"uiMode":"normal"}}"#),
        );
        assert!(has_mode_snapshot(&settings));
        settings.insert(
            "prevSettingsSnapshot".to_owned(),
            json!(r#"{"__v":2,"skin":{"skinBase":"light"}}"#),
        );
        assert!(!has_mode_snapshot(&settings), "只有皮肤类不算");
    }

    /// 主播模式乐观脱敏：帧独占时原地换对手名（不克隆整帧）；有别处持有副本时不动它；无帧时什么也不做。
    #[test]
    fn opp_name_is_replaced_in_place() {
        use std::sync::Arc;
        let mut frame = crate::app::MainState::default();
        frame.opp.name = Some("Rival".to_owned());
        let mut slot = Some(Arc::new(frame));
        put_opp_name(&mut slot, Some("对手".to_owned()));
        let masked = slot.as_ref().and_then(|f| f.opp.name.clone());
        assert_eq!(masked.as_deref(), Some("对手"));
        let held = slot.clone();
        put_opp_name(&mut slot, None);
        assert_eq!(
            slot.as_ref().and_then(|f| f.opp.name.clone()).as_deref(),
            Some("对手"),
            "共享时不改"
        );
        drop(held);
        put_opp_name(&mut slot, None);
        assert_eq!(slot.as_ref().and_then(|f| f.opp.name.clone()), None);
        let mut empty = None;
        put_opp_name(&mut empty, Some("x".to_owned()));
        assert!(empty.is_none());
    }

    /// LOG-r12 §6.2 P4「恢复上一个不亮保存点」：两个「恢复」入口与其他行同一套写回事务（TS `restorePrev` → `writeSettings`）。
    /// 补丁按帧里的槽位用宿主同一个 `restore_patch` 拼（快照里仍是现行设置的键 + 清掉这一类后的槽位），逐键亮「写入中」、先回显；
    /// 写成照 `settle` 逐键落「已保存」；宿主一键没写时撤掉待确认值与「写入中」、不记成败，过期的不动。
    #[test]
    fn restore_writes_light_save_dots_like_other_rows() {
        let frame = json_map(json!({
            "showEffects": true,
            "uiMode": "expert",
            "prevSettingsSnapshot":
                r##"{"__v":2,"mode":{"showEffects":false,"uiMode":"normal","gone":1},"skin":{"skinAccent":"#112233"}}"##,
        }));
        let raw = frame[PREV_SETTINGS_SNAPSHOT_KEY]
            .as_str()
            .unwrap_or_default();
        let patch = restore_patch(raw, SettingsSnapshotKind::Mode, |k| frame.contains_key(k))
            .expect("有可恢复的键");
        let mut keys: Vec<&str> = patch.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [PREV_SETTINGS_SNAPSHOT_KEY, "showEffects", "uiMode"],
            "现行键 + 槽位；已不是设置键的不写"
        );
        assert_eq!(
            patch[PREV_SETTINGS_SNAPSHOT_KEY],
            json!(r##"{"__v":2,"skin":{"skinAccent":"#112233"}}"##),
            "只清这一类"
        );
        let begin = |book: &mut Book| -> Vec<(String, u32)> {
            patch
                .iter()
                .map(|(k, v)| (k.clone(), book.begin(k, v.clone())))
                .collect()
        };

        let mut book = Book::default();
        let seqs = begin(&mut book);
        assert!(
            seqs.iter()
                .all(|(k, _)| book.dots.get(k) == Some(&Dot::Saving)),
            "逐键亮「写入中」"
        );
        assert_eq!(book.pending.get("uiMode"), Some(&json!("normal")), "先回显");
        for (k, seq) in &seqs {
            let now = frame.get(k).unwrap_or(&Value::Null);
            assert!(book.finish(k, *seq, true, &patch[k.as_str()], now));
        }
        assert!(
            seqs.iter().all(|(k, _)| book.dots.get(k) == Some(&Dot::Ok)),
            "写成：逐键「已保存」"
        );

        let mut book = Book::default();
        for (k, seq) in begin(&mut book) {
            book.drop_write(&k, seq, &patch[k.as_str()]);
        }
        assert!(book.pending.is_empty() && book.dots.is_empty() && book.failed.is_empty());

        let mut book = Book::default();
        let first = book.begin(UI_MODE, json!("normal"));
        book.begin(UI_MODE, json!("expert"));
        book.drop_write(UI_MODE, first, &json!("normal"));
        assert_eq!(
            book.pending.get(UI_MODE),
            Some(&json!("expert")),
            "过期的不动"
        );
        assert_eq!(book.dots.get(UI_MODE), Some(&Dot::Saving));
    }

    /// 回包落定口径：写成 / 皮肤闸摘了高级层（哪怕 `restored: false`）→ 交 `settle`（`ok: true`，摘掉的那一键由 settle 记失败、
    /// 副作用没生效照 warn）；失败信封 / 桥失败 → 交 `settle` 全记失败（`toast.settingFailed`）；宿主一键没写 → 撤掉。
    #[test]
    fn restore_reply_settles_like_write_settings() {
        let reply = |restored: bool, screened: bool| RestorePrevSettingsReply {
            ok: true,
            restored,
            skin_issues: screened.then(Vec::new),
            ..RestorePrevSettingsReply::default()
        };
        let applied = restore_settlement(Some(RestorePrevSettingsReply {
            apply_errors: Some(vec!["hotkey".to_owned()]),
            ..reply(true, false)
        }))
        .flatten()
        .expect("写成交 settle");
        assert!(applied.ok && applied.skin_issues.is_none());
        assert_eq!(applied.apply_errors, Some(vec!["hotkey".to_owned()]));
        let screened = restore_settlement(Some(reply(false, true)))
            .flatten()
            .expect("摘了高级层交 settle");
        assert!(screened.ok && screened.skin_issues.is_some());
        assert!(restore_settlement(Some(reply(true, true)))
            .flatten()
            .is_some());
        assert_eq!(
            restore_settlement(None),
            Some(None),
            "失败：交 settle 全记失败"
        );
        assert_eq!(
            restore_settlement(Some(reply(false, false))),
            None,
            "一键没写：撤掉"
        );
    }

    /// 入参与 `RestorePrevSettingsRequest` 的序列化相同；两个入口都走同一个事务，画廊不再自发命令。
    #[test]
    fn both_restore_entries_share_one_write_path() {
        for kind in SettingsSnapshotKind::ALL {
            let req = hm_contract::prev_settings::RestorePrevSettingsRequest { kind };
            assert_eq!(
                restore_args(kind),
                json!({ "payload": serde_json::to_value(req).expect("序列化") })
            );
        }
    }

    #[test]
    fn hs_reject_keys_fall_back_to_not_hs() {
        assert_eq!(hs_reject_key("missing"), "settings.hsPath.reject.missing");
        assert_eq!(hs_reject_key("weird"), "settings.hsPath.reject.notHs");
    }

    /// r13 §6.2 用户裁定：restore-data / 撤销清除失败的 toast 照旧显示宿主短因（有意差异），只是通用短因
    /// `err.kind.other` 的「（悬停查看详情）」在 toast 里没法悬停——换 toast 专用的 `err.kind.otherToast`；状态行等能悬停的
    /// 地方仍用原键。
    #[test]
    fn generic_restore_reason_uses_toast_wording() {
        // A10：原「restore_data 函数体含 is_generic_reason / otherToast」的源码锁改为驱动抽出的 `restore_failed_text`
        let dict = I18n::new(
            "en-US".to_owned(),
            [
                ("err.kind.otherToast", "details in log"),
                ("status.restoreFailedWhy", "Restore failed: {err}"),
                ("status.restoreFailed", "Restore failed"),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        );
        assert_eq!(
            restore_failed_text(&dict, Some(&UiText::key("err.kind.other")), |_| {
                unreachable!("通用短因不走渲染")
            }),
            "Restore failed: details in log",
            "失败 toast 的通用短因换 toast 措辞"
        );
        assert_eq!(
            restore_failed_text(&dict, Some(&UiText::key("err.kind.perm")), |_| {
                "no access".to_owned()
            }),
            "Restore failed: no access",
            "其余短因照旧渲染"
        );
        assert_eq!(
            restore_failed_text(&dict, None, |_| unreachable!("没有短因不渲染")),
            "Restore failed",
            "没有短因照旧 restoreFailed"
        );

        for (locale, hover) in [
            (include_str!("../../../../../locales/zh-CN.json"), "悬停"),
            (include_str!("../../../../../locales/en-US.json"), "hover"),
        ] {
            let dict: Map<String, Value> = serde_json::from_str(locale).expect("字典是合法 JSON");
            let text = |key: &str| {
                dict.get(key)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            let toast = text("err.kind.otherToast");
            assert!(!toast.is_empty(), "两种语言都有 toast 措辞");
            assert!(!toast.contains(hover), "toast 里不叫人悬停：{toast}");
            assert!(text("err.kind.other").contains(hover), "能悬停处的原键不动");
        }
    }

    /// 审阅 A03 跟进：「备份包含回放片段」复选框的文字——有体积按 `formatByteCount` 口径写约数，没有只写开关名；
    /// 两种语言都有这两个键、带体积的那句留了 `{size}` 槽。
    #[test]
    fn backup_replays_label_shows_the_size_when_known() {
        let dict = I18n::new(
            "en-US".to_owned(),
            [
                ("settings.backupReplays", "Include replays"),
                (
                    "settings.backupReplaysSize",
                    "Include replays (about {size})",
                ),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        );
        assert_eq!(backup_replays_label(&dict, None), "Include replays");
        assert_eq!(
            backup_replays_label(&dict, Some(0)),
            "Include replays (about 0 B)"
        );
        assert_eq!(
            backup_replays_label(&dict, Some(12_900_000)),
            "Include replays (about 12.3 MB)"
        );
        assert_eq!(
            backup_replays_label(&dict, Some(256 * 1024 * 1024)),
            "Include replays (about 256.0 MB)"
        );
        for locale in [
            include_str!("../../../../../locales/zh-CN.json"),
            include_str!("../../../../../locales/en-US.json"),
        ] {
            let dict: Map<String, Value> = serde_json::from_str(locale).expect("字典是合法 JSON");
            let text = |key: &str| dict.get(key).and_then(Value::as_str).unwrap_or_default();
            assert!(!text("settings.backupReplays").is_empty());
            assert!(text("settings.backupReplaysSize").contains("{size}"));
        }
    }

    /// 「备份完成」toast：文件数 + 目录；整树里有没跟随的链接时再接一句，说总数与前三个相对路径（多出的写省略号）。
    /// 两种语言都有这组键、留了 `{n}` / `{paths}` 槽。
    #[test]
    fn backup_ok_text_mentions_links_left_out() {
        let dict = I18n::new(
            "en-US".to_owned(),
            [
                ("matches.backup.ok", "Backed up {n} files to {path}"),
                ("matches.backup.ok.one", "Backed up {n} file to {path}"),
                (
                    "matches.backup.skippedLinks",
                    "{n} links were not backed up: {paths}",
                ),
                (
                    "matches.backup.skippedLinks.one",
                    "{n} link was not backed up: {paths}",
                ),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        );
        let reply = |links: &[&str]| -> BackupDataReply {
            serde_json::from_value(json!({
                "ok": true, "copied": ["matches.json", "arena.json"], "path": "/b", "skippedLinks": links
            }))
            .expect("回包")
        };
        assert_eq!(
            backup_ok_text(&dict, &reply(&[])),
            "Backed up 2 files to /b"
        );
        assert_eq!(
            backup_ok_text(&dict, &reply(&["skins/a"])),
            "Backed up 2 files to /b 1 link was not backed up: skins/a"
        );
        assert_eq!(
            backup_ok_text(
                &dict,
                &reply(&["skins/a", "skins/b", "replays/c", "replays/d"])
            ),
            "Backed up 2 files to /b 4 links were not backed up: skins/a, skins/b, replays/c…"
        );
        for locale in [
            include_str!("../../../../../locales/zh-CN.json"),
            include_str!("../../../../../locales/en-US.json"),
        ] {
            let dict: Map<String, Value> = serde_json::from_str(locale).expect("字典是合法 JSON");
            for key in [
                "matches.backup.skippedLinks",
                "matches.backup.skippedLinks.one",
            ] {
                let text = dict.get(key).and_then(Value::as_str).unwrap_or_default();
                assert!(text.contains("{n}") && text.contains("{paths}"), "{key}");
            }
        }
    }

    /// 审阅 A01：恢复校验失败（`invalid`）的 toast 说清「没改任何数据」+ 宿主给的缺陷类别；没有短因落笼统那一句。
    #[test]
    fn invalid_restore_toast_names_the_defect() {
        let dict = I18n::new(
            "en-US".to_owned(),
            [
                (
                    "status.restoreInvalidWhy",
                    "Backup unusable, nothing changed: {err}",
                ),
                ("status.restoreInvalid", "Backup unusable, nothing changed"),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        );
        let reason = UiText::key("restore.defect.body");
        assert_eq!(
            restore_invalid_text(&dict, Some(&reason), |r| {
                assert_eq!(r, &reason, "短因原样交给渲染");
                "matches.json is corrupted".to_owned()
            }),
            "Backup unusable, nothing changed: matches.json is corrupted"
        );
        assert_eq!(
            restore_invalid_text(&dict, None, |_| unreachable!("没有短因不渲染")),
            "Backup unusable, nothing changed"
        );

        // 两种语言都有这组键；带文件名的三类都留了 `{file}` 槽
        for locale in [
            include_str!("../../../../../locales/zh-CN.json"),
            include_str!("../../../../../locales/en-US.json"),
        ] {
            let dict: Map<String, Value> = serde_json::from_str(locale).expect("字典是合法 JSON");
            let text = |key: &str| {
                dict.get(key)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            assert!(!text("status.restoreInvalid").is_empty());
            assert!(text("status.restoreInvalidWhy").contains("{err}"));
            for key in [
                "restore.defect.missing",
                "restore.defect.mismatch",
                "restore.defect.body",
            ] {
                assert!(text(key).contains("{file}"), "{key}");
            }
            assert!(!text("restore.defect.manifest").is_empty());
        }
    }
}
