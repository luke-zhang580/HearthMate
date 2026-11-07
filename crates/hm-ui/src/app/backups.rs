//! 备份占用超限弹窗与「管理备份」（用户 10-11 裁定：备份占用上限默认 2 GB、可在设置里改；手动备份不自动删；超出上限后
//! 弹窗让用户选择删除）。
//!
//! 宿主两条命令的回包是契约类型（`hm_contract::ipc`，越权走失败信封），按字段读取器解（[`usage_reply`] / [`delete_reply`]）：
//! - `get-backup-usage` → [`BackupUsageReply`]：`{ ok, error, totalBytes, capBytes, overCap, packages: [{ name, kind, bytes,
//!   createdAt }] }`（新的在前；`capBytes` 为 0 = 不限）；
//! - `delete-backups { names }` → [`DeleteBackupsReply`]：`{ ok, error, deleted, usage }`（个别包 I/O 失败仍 `ok: true`，
//!   `deleted` 只含删掉的）；失败 `{ ok: false, error: "invalid" | "write", reason }`，`reason` 是宿主定稿的 `UiText` 短因。
//!
//! 触发点：① 设置页「备份数据」成功且回包 `overCap`（`pages::settings::actions` 的 `backup`）；② 主窗见到首帧后每个
//! 会话自动查一次（[`install`]，「稍后处理」后本会话不再自动弹）；③ 设置页「数据与备份」行的「管理备份…」，任何时候可开，
//! 不超限时是「管理备份」形态（标题 / 说明换成占用读数）。
//!
//! 弹窗是第二个 `dialog.hm-modal`（`#hm-backups`）：标题 / 说明经 `aria-labelledby` / `aria-describedby` 关联；列表行是
//! `label` 包住的原生复选框（键盘可操作，可访问名称即整行文字）；「删除所选」在框内换成一行二次确认（不叠第二个弹窗）；
//! 删成功按回包 `usage` 刷新，不再超限时只留「完成」。Esc 与焦点陷阱由 `showModal()` 原生提供。
//!
//! 体积（用户 10-11：主窗体积上限不再上调）：弹窗不走 `view!`——每个元素 / 响应式闭包在 Leptos 里都是一份泛型单态化。
//! 框在第一次打开时命令式建在 `body` 末尾（同说明框 `feedback::info` 的铺法），状态是一份 [`St`]，状态变了按需重铺：
//! 开框 / 删除回包整块重铺（[`render`]），进出二次确认 / 删除进行中只换按钮行并禁用复选框（[`relock`]），勾选只改汇总行与
//! 「删除所选」；点击 / 勾选 / 关闭由框上一个监听按 id 分派（[`on_event`]）。框开着时不随换字典重译（模态期间设置页不可操作）。

use std::cell::{Cell, RefCell};

use hm_contract::ipc::{
    BackupPackageInfo, BackupUsage, BackupUsageReply, DeleteBackupsReply, IpcReply,
};
use hm_contract::types::UiText;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{Map, Value};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlDialogElement};

use super::AppCtx;
use crate::bridge;
use crate::feedback::{self, ToastKind};
use crate::i18n::{I18n, Tr};
use crate::pages::status_page::report_refused;
use crate::pages::{fmt_time, lang_or_default};
use crate::ui_text::{self, format_byte_count};
use crate::value_de::{seq_with, Fields};

const GET_USAGE: &str = "get-backup-usage";
const DELETE: &str = "delete-backups";
const DIALOG_ID: &str = "hm-backups";
const TITLE_ID: &str = "hm-backups-title";
const BODY_ID: &str = "hm-backups-body";
const LIST_ID: &str = "hm-backups-list";
const SUM_ID: &str = "hm-backups-sum";
const ACTIONS_ID: &str = "hm-backups-actions";
const DELETE_BTN: &str = "hm-backups-delete";
const CLOSE_BTN: &str = "hm-backups-close";
const CONFIRM_BTN: &str = "hm-backups-confirm";
const BACK_BTN: &str = "hm-backups-back";
const DONE_BTN: &str = "hm-backups-done";

/* ───────────────────────── 纯函数（原生可测） ───────────────────────── */

/// `backup-data` 回包的 `overCap`（宿主为 `false` 时不写出，缺键 = `false`）。
pub(crate) fn over_cap(reply: &Value) -> bool {
    reply
        .get("overCap")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// 创建时刻（毫秒）：宿主给 UTC ISO 串，按 JS `Date.parse` 换算；换不出为 NaN（显示「—」）。
#[cfg(target_arch = "wasm32")]
fn created_ms(created_at: &str) -> f64 {
    js_sys::Date::parse(created_at)
}

/// 原生单测没有 JS：ISO 串一律当「换不出」。
#[cfg(not(target_arch = "wasm32"))]
fn created_ms(_: &str) -> f64 {
    f64::NAN
}

fn package(v: &Value) -> Result<BackupPackageInfo, serde_json::Error> {
    let f = Fields::of(v, "BackupPackageInfo")?;
    Ok(BackupPackageInfo {
        name: f.req("name")?,
        kind: f.req("kind")?,
        bytes: f.req("bytes")?,
        created_at: f.req("createdAt")?,
    })
}

fn usage(v: &Value) -> Result<BackupUsage, serde_json::Error> {
    let f = Fields::of(v, "BackupUsage")?;
    Ok(BackupUsage {
        total_bytes: f.req("totalBytes")?,
        cap_bytes: f.req("capBytes")?,
        over_cap: f.req("overCap")?,
        packages: f.req_with("packages", |v| seq_with(v, package))?,
    })
}

/// `get-backup-usage` 回包的数据形状（占用字段与 `ok` / `error` 平铺在同一层）。
pub(crate) fn usage_reply(v: &Value) -> Result<BackupUsageReply, serde_json::Error> {
    let f = Fields::of(v, "BackupUsageReply")?;
    Ok(BackupUsageReply {
        ok: f.req("ok")?,
        error: f.opt("error")?,
        usage: usage(v)?,
    })
}

/// `delete-backups` 回包的数据形状（成功与 `invalid` / `write` 失败同形）。
pub(crate) fn delete_reply(v: &Value) -> Result<DeleteBackupsReply, serde_json::Error> {
    let f = Fields::of(v, "DeleteBackupsReply")?;
    Ok(DeleteBackupsReply {
        ok: f.req("ok")?,
        error: f.opt("error")?,
        deleted: f.opt("deleted")?,
        usage: f.opt_with("usage", usage)?,
        reason: f.opt("reason")?,
    })
}

/// `delete-backups` 的结论（`names` = 请求名单）：成功 → （新的占用, 没删掉的个数）；失败 → 宿主的短因（没给短因时用错误码
/// 原文）。个别包 I/O 失败时宿主仍 `ok: true`、`deleted` 只含删掉的：没删掉的 = 请求名单 − `deleted`。
pub(crate) fn delete_outcome(
    names: &[String],
    reply: IpcReply<DeleteBackupsReply>,
) -> Result<(BackupUsage, usize), Box<UiText>> {
    let (error, reason) = match reply {
        IpcReply::Data(DeleteBackupsReply {
            ok: true,
            deleted,
            usage: Some(usage),
            ..
        }) => {
            let deleted = deleted.unwrap_or_default();
            let kept = names.iter().filter(|n| !deleted.contains(n)).count();
            return Ok((usage, kept));
        }
        IpcReply::Data(r) => (r.error, r.reason.map(Box::new)),
        IpcReply::Failed(r) => (r.error, r.reason),
    };
    Err(reason.unwrap_or_else(|| Box::new(UiText::raw(error.unwrap_or_default()))))
}

/// `delete-backups` 的具名参数（`{ names }`）。手拼（不经 `json!` 的 `to_value` 序列化，体积）。
pub(crate) fn delete_args(names: &[String]) -> Value {
    let mut args = Map::new();
    args.insert(
        "names".to_owned(),
        Value::Array(names.iter().cloned().map(Value::String).collect()),
    );
    Value::Object(args)
}

/// 类型标签键：手动 / 撤销清除 / 撤销恢复 / 恢复残留（恢复前留下的两种）/ 重判前；认不出的类型 `None`（显示原文）。
pub(crate) fn kind_key(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "manual" => "backups.kind.manual",
        "preClear" => "backups.kind.preClear",
        "preRestore" => "backups.kind.preRestore",
        "restorePrevious" | "restoreRollback" => "backups.kind.leftover",
        "preRejudge" => "backups.kind.preRejudge",
        _ => return None,
    })
}

/// 列表行的类型文字：认得的类型取标签，认不出的显示原文。
pub(crate) fn kind_text(dict: &I18n, kind: &str) -> String {
    kind_key(kind).map_or_else(|| kind.to_owned(), |k| dict.text(k))
}

/// 「已选 n 个，释放约 Z」：（勾选且仍在列表里的个数, 字节和）。
pub(crate) fn picked_sum(pkgs: &[BackupPackageInfo], picked: &[String]) -> (usize, u64) {
    pkgs.iter()
        .filter(|p| picked.contains(&p.name))
        .fold((0, 0), |(n, b), p| (n + 1, b + p.bytes))
}

/// 汇总行：没有备份时写「没有备份」（列表随之不出），否则「已选 n 个，释放约 Z」。
pub(crate) fn summary_text(dict: &I18n, u: &BackupUsage, picked: &[String]) -> String {
    if u.packages.is_empty() {
        return dict.text("backups.empty");
    }
    let (n, bytes) = picked_sum(&u.packages, picked);
    let size = format_byte_count(bytes as f64);
    dict.format(
        "backups.selected",
        &[("n", n.to_string().as_str()), ("size", size.as_str())],
    )
}

/// 勾选 / 取消一个备份名（不重复记）。
pub(crate) fn toggle(picked: &mut Vec<String>, name: &str, on: bool) {
    picked.retain(|n| n != name);
    if on {
        picked.push(name.to_owned());
    }
}

/// 弹窗形态：超限（列表 + 删除 / 稍后处理）、打开时超限而现已删到上限以下（只留「完成」）、管理（列表 + 删除 / 关闭）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Over,
    Resolved,
    Manage,
}

pub(crate) fn phase_of(opened_over: bool, over: bool) -> Phase {
    match (over, opened_over) {
        (true, _) => Phase::Over,
        (false, true) => Phase::Resolved,
        (false, false) => Phase::Manage,
    }
}

/// 说明行：三种形态各一句，都带占用与上限读数（上限 0 写「不限」）。
pub(crate) fn intro_text(dict: &I18n, phase: Phase, u: &BackupUsage) -> String {
    let total = format_byte_count(u.total_bytes as f64);
    let cap = if u.cap_bytes == 0 {
        dict.text("backups.noCap")
    } else {
        format_byte_count(u.cap_bytes as f64)
    };
    let key = match phase {
        Phase::Over => "backups.overBody",
        Phase::Resolved => "backups.underCap",
        Phase::Manage => "backups.usage",
    };
    dict.format(key, &[("total", total.as_str()), ("cap", cap.as_str())])
}

/// 会话内只自动弹一次的门闩：第一次 [`Latch::arm`] 得 `true`，此后恒 `false`。
pub(crate) struct Latch(Cell<bool>);

impl Latch {
    pub(crate) const fn new() -> Self {
        Self(Cell::new(false))
    }

    pub(crate) fn arm(&self) -> bool {
        !self.0.replace(true)
    }
}

/* ───────────────────────── 弹窗（命令式 DOM） ───────────────────────── */

/// 开着的弹窗的状态（每次开框新建，关框即丢）。
struct St {
    tr: Tr,
    /// 界面语言（开框时取一次；创建时间与失败短因按它本地化）
    lang: String,
    usage: BackupUsage,
    /// 勾选的备份名
    picked: Vec<String>,
    /// 打开时已超限（标题「超出上限」；删到上限以下转「已低于上限」形态）
    opened_over: bool,
    /// 框内二次确认那一行露着
    confirming: bool,
    busy: bool,
    /// 删除失败的原因 / 部分没删掉的提示（空 = 不显示）
    err: String,
}

thread_local! {
    /// 壳挂着时的上下文（[`host`]；开框时取界面语言）
    static CTX: Cell<Option<AppCtx>> = const { Cell::new(None) };
    static ST: RefCell<Option<St>> = const { RefCell::new(None) };
    /// 触发点 ② 的门闩（页面生命周期内一次）
    static AUTO: Latch = const { Latch::new() };
}

fn by_id(id: &str) -> Option<Element> {
    web_sys::window()?.document()?.get_element_by_id(id)
}

fn focus_id(id: &str) {
    if let Some(el) = by_id(id) {
        let _focused = feedback::focus_quietly(&el);
    }
}

fn attr(el: &Element, name: &str, value: &str) {
    let _set = el.set_attribute(name, value);
}

/// 在 `parent` 末尾建一个子元素：`id` / `class` / `text` 空串不写。
fn add(parent: &Element, tag: &str, id: &str, class: &str, text: &str) -> Option<Element> {
    let el = parent.owner_document()?.create_element(tag).ok()?;
    if !id.is_empty() {
        el.set_id(id);
    }
    if !class.is_empty() {
        el.set_class_name(class);
    }
    if !text.is_empty() {
        el.set_text_content(Some(text));
    }
    parent.append_child(&el).ok()?;
    Some(el)
}

fn button(row: &Element, id: &str, class: &str, label: &str, disabled: bool) {
    if let Some(b) = add(row, "button", id, class, label) {
        attr(&b, "type", "button");
        if disabled {
            attr(&b, "disabled", "");
        }
    }
}

/// `dialog#hm-backups.hm-modal`：第一次开框时建在 `body` 末尾，框内的点击 / 勾选 / 关闭都由挂在它上面的一个监听分派。
fn dialog() -> Option<HtmlDialogElement> {
    if let Some(d) = by_id(DIALOG_ID) {
        return d.dyn_into::<HtmlDialogElement>().ok();
    }
    let doc = web_sys::window()?.document()?;
    let d = doc.create_element("dialog").ok()?;
    d.set_id(DIALOG_ID);
    d.set_class_name("hm-modal hm-backups");
    attr(&d, "aria-labelledby", TITLE_ID);
    attr(&d, "aria-describedby", BODY_ID);
    // 页面生命周期内一份（交给 JS GC，同说明框的写法）
    let cb = Closure::<dyn FnMut(web_sys::Event)>::new(on_event).into_js_value();
    for kind in ["click", "change", "close"] {
        let _listened = d.add_event_listener_with_callback(kind, cb.unchecked_ref());
    }
    doc.body()?.append_child(&d).ok()?;
    d.dyn_into::<HtmlDialogElement>().ok()
}

/// 按钮行：超限 / 管理 =「删除所选」+「稍后处理」/「关闭」；二次确认 = 问句 +「确认」+「返回」；已低于上限 = 只留「完成」。
fn fill_actions(row: &Element, st: &St, dict: &I18n) {
    row.set_class_name(if st.confirming {
        "actions bq-confirm"
    } else {
        "actions"
    });
    if phase_of(st.opened_over, st.usage.over_cap) == Phase::Resolved {
        button(
            row,
            DONE_BTN,
            "btn primary",
            &dict.text("backups.done"),
            false,
        );
    } else if st.confirming {
        let _ask = add(row, "span", "", "bq-ask", &dict.text("backups.confirmAsk"));
        let confirm = dict.text("modal.confirm");
        button(row, CONFIRM_BTN, "btn danger", &confirm, st.busy);
        button(
            row,
            BACK_BTN,
            "btn secondary",
            &dict.text("backups.back"),
            st.busy,
        );
    } else {
        let delete = dict.text("backups.deleteSelected");
        let off = st.busy || st.picked.is_empty();
        button(row, DELETE_BTN, "btn danger", &delete, off);
        let later = if st.opened_over {
            "backups.later"
        } else {
            "fatal.dismiss"
        };
        button(row, CLOSE_BTN, "btn secondary", &dict.text(later), false);
    }
}

/// 框内全部内容：标题、说明、列表（已低于上限 / 没有备份时不出）、汇总（已低于上限时不出）、提示行（有字才出）、按钮行。
fn build(d: &Element, st: &St) -> Option<()> {
    let dict = st.tr.now();
    let u = &st.usage;
    let phase = phase_of(st.opened_over, u.over_cap);
    let title = if st.opened_over {
        "backups.overTitle"
    } else {
        "backups.manageTitle"
    };
    add(d, "h2", TITLE_ID, "", &dict.text(title))?;
    add(d, "p", BODY_ID, "", &intro_text(&dict, phase, u))?;
    if phase != Phase::Resolved {
        if !u.packages.is_empty() {
            let list = add(d, "ul", LIST_ID, "bq-list", "")?;
            attr(&list, "aria-labelledby", TITLE_ID);
            for p in &u.packages {
                let row = add(
                    &add(&list, "li", "", "", "")?,
                    "label",
                    "",
                    "fb-check-row",
                    "",
                )?;
                let check = add(&row, "input", "", "", "")?;
                attr(&check, "type", "checkbox");
                attr(&check, "value", &p.name);
                if st.picked.contains(&p.name) {
                    attr(&check, "checked", "");
                }
                if st.confirming || st.busy {
                    attr(&check, "disabled", "");
                }
                let created = created_ms(&p.created_at);
                let time = if created.is_finite() {
                    fmt_time(&st.lang, created as i64)
                } else {
                    String::new()
                };
                for (class, text) in [
                    ("bq-kind", kind_text(&dict, &p.kind)),
                    ("bq-time", time),
                    ("bq-size", format_byte_count(p.bytes as f64)),
                ] {
                    add(&row, "span", "", class, &text)?;
                }
            }
        }
        add(
            d,
            "p",
            SUM_ID,
            "bq-sum",
            &summary_text(&dict, u, &st.picked),
        )?;
    }
    if !st.err.is_empty() {
        attr(&add(d, "p", "", "bq-err", &st.err)?, "role", "alert");
    }
    fill_actions(&add(d, "div", ACTIONS_ID, "", "")?, st, &dict);
    Some(())
}

/// 整块重铺（开框、删除回包）；焦点给 `focus`（空串 = 不动）。
fn render(focus: &str) {
    let Some(d) = dialog() else {
        return;
    };
    ST.with_borrow(|st| {
        if let Some(st) = st {
            d.set_text_content(None);
            let _built = build(&d, st);
        }
    });
    focus_id(focus);
}

/// 进出二次确认 / 删除进行中：只换按钮行、整列复选框随之禁用（列表滚动位置与提示行不动）；焦点给 `focus`（被换掉的按钮
/// 会丢焦点）。
fn relock(focus: &str) {
    let Some(row) = by_id(ACTIONS_ID) else {
        return;
    };
    ST.with_borrow(|st| {
        let Some(st) = st else {
            return;
        };
        row.set_text_content(None);
        fill_actions(&row, st, &st.tr.now());
        let inputs = by_id(LIST_ID).and_then(|l| l.query_selector_all("input").ok());
        if let Some(inputs) = inputs {
            for i in 0..inputs.length() {
                if let Some(el) = inputs.item(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                    let _toggled =
                        el.toggle_attribute_with_force("disabled", st.confirming || st.busy);
                }
            }
        }
    });
    focus_id(focus);
}

fn set_confirming(on: bool, focus: &str) {
    ST.with_borrow_mut(|st| {
        if let Some(st) = st {
            st.confirming = on;
        }
    });
    relock(focus);
}

fn close() {
    if let Some(d) = dialog() {
        d.close();
    }
}

/// 框上唯一的监听：关框丢状态；勾选只改汇总行与「删除所选」（焦点、列表滚动都留在原处）；按钮按 id 分派。
fn on_event(ev: web_sys::Event) {
    match ev.type_().as_str() {
        "close" => {
            ST.set(None);
            if let Some(d) = by_id(DIALOG_ID) {
                d.set_text_content(None);
            }
        }
        "change" => {
            let (name, on) = (event_target_value(&ev), event_target_checked(&ev));
            let synced = ST.with_borrow_mut(|st| {
                let st = st.as_mut()?;
                toggle(&mut st.picked, &name, on);
                let sum = summary_text(&st.tr.now(), &st.usage, &st.picked);
                Some((sum, st.busy || st.picked.is_empty()))
            });
            if let Some((sum, off)) = synced {
                if let Some(el) = by_id(SUM_ID) {
                    el.set_text_content(Some(&sum));
                }
                if let Some(el) = by_id(DELETE_BTN) {
                    let _toggled = el.toggle_attribute_with_force("disabled", off);
                }
            }
        }
        _ => {
            let id = ev
                .target()
                .and_then(|t| t.dyn_into::<Element>().ok())
                .map(|el| el.id());
            match id.as_deref() {
                Some(DELETE_BTN) => set_confirming(true, BACK_BTN),
                Some(BACK_BTN) => set_confirming(false, DELETE_BTN),
                Some(CONFIRM_BTN) => spawn_local(delete_picked()),
                Some(CLOSE_BTN | DONE_BTN) => close(),
                _ => {}
            }
        }
    }
}

fn open_with(tr: Tr, usage: BackupUsage) {
    let Some(ctx) = CTX.get() else {
        return;
    };
    let lang = ctx
        .state
        .with_untracked(|st| lang_or_default(st.as_ref().map_or("", |st| st.lang.as_str())));
    ST.set(Some(St {
        tr,
        lang,
        opened_over: usage.over_cap,
        usage,
        picked: Vec::new(),
        confirming: false,
        busy: false,
        err: String::new(),
    }));
    render("");
    if let Some(d) = dialog() {
        if !d.open() && d.show_modal().is_err() {
            let _opened = d.set_attribute("open", "");
        }
    }
}

/// 拉一次占用并打开弹窗。`only_over`：只在超限时打开（触发点 ① ②，读不到占用时不打扰）；`false` = 用户点了
/// 「管理备份…」，读不到报 err toast。
pub(crate) async fn show_backups(tr: Tr, only_over: bool) {
    let reply = bridge::call(GET_USAGE, Value::Null)
        .await
        .and_then(|v| bridge::decode_ipc_reply_with(GET_USAGE, &v, usage_reply));
    let usage = match reply {
        Ok(IpcReply::Data(reply)) => Some(reply.usage),
        Ok(IpcReply::Failed(refused)) => {
            report_refused(GET_USAGE, refused.error.as_deref());
            None
        }
        Err(err) => {
            bridge::report_error(GET_USAGE, &err);
            None
        }
    };
    match usage {
        Some(u) if u.over_cap || !only_over => open_with(tr, u),
        None if !only_over => {
            feedback::toast(ToastKind::Err, tr.now().text("backups.loadFailed"));
        }
        _ => {}
    }
}

/// 壳挂一次（不出视图）：记下上下文；壳卸载时连同建过的 `dialog#hm-backups` 一起拆掉。
pub(super) fn host(ctx: AppCtx) {
    CTX.set(Some(ctx));
    on_cleanup(|| {
        CTX.set(None);
        ST.set(None);
        if let Some(d) = by_id(DIALOG_ID) {
            d.remove();
        }
    });
}

/// 触发点 ②（壳在有宿主时装）：见到首帧后查一次，超限就弹。
pub(super) fn install(ctx: AppCtx) {
    let ready = Memo::new(move |_| ctx.state.with(Option::is_some));
    Effect::new(move |_| {
        if ready.get() && AUTO.with(Latch::arm) {
            spawn_local(show_backups(ctx.tr, true));
        }
    });
}

async fn delete_picked() {
    let names = ST.with_borrow_mut(|st| {
        let st = st.as_mut().filter(|st| !st.busy && !st.picked.is_empty())?;
        st.busy = true;
        Some(st.picked.clone())
    });
    let Some(names) = names else {
        return;
    };
    relock("");
    let reply = bridge::call(DELETE, delete_args(&names))
        .await
        .and_then(|v| bridge::decode_ipc_reply_with(DELETE, &v, delete_reply));
    let outcome = match reply {
        Ok(reply) => delete_outcome(&names, reply),
        Err(err) => {
            bridge::report_error(DELETE, &err);
            Err(Box::new(UiText::raw(err.to_string())))
        }
    };
    // 框可能已关（状态已丢）：不再动
    let next = ST.with_borrow_mut(|st| {
        let st = st.as_mut()?;
        let dict = st.tr.now();
        st.busy = false;
        st.confirming = false;
        Some(match outcome {
            Ok((usage, kept)) => {
                // 个别包没删掉（多半被占用）：宿主已保留，框内说一句
                st.err = if kept > 0 {
                    dict.format("backups.keptSome", &[("n", kept.to_string().as_str())])
                } else {
                    String::new()
                };
                st.picked.clear();
                let done = phase_of(st.opened_over, usage.over_cap) == Phase::Resolved;
                st.usage = usage;
                if done {
                    DONE_BTN
                } else {
                    CLOSE_BTN
                }
            }
            Err(reason) => {
                let reason = ui_text::render(st.tr, &reason, &st.lang);
                st.err = dict.format("backups.deleteFailed", &[("reason", reason.as_str())]);
                DELETE_BTN
            }
        })
    });
    if let Some(next) = next {
        render(next);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::ipc::IpcResult;
    use serde_json::json;

    use super::*;
    use crate::bridge::ipc_reply_from_tree_with;
    use crate::value_de::parity::check_tree_with;

    fn pkg(name: &str, kind: &str, bytes: u64) -> BackupPackageInfo {
        BackupPackageInfo {
            name: name.to_owned(),
            kind: kind.to_owned(),
            bytes,
            created_at: "2026-10-11T08:00:00.000Z".to_owned(),
        }
    }

    fn usage_of(total: u64, cap: u64, over: bool, packages: Vec<BackupPackageInfo>) -> BackupUsage {
        BackupUsage {
            total_bytes: total,
            cap_bytes: cap,
            over_cap: over,
            packages,
        }
    }

    /// 宿主序列化出的线上形状 → `delete-backups` 回包（与 `bridge::cmd_reply_with` 同一条解码路径）。
    fn delete_wire(reply: &impl serde::Serialize) -> IpcReply<DeleteBackupsReply> {
        let wire = serde_json::to_value(reply).expect("序列化");
        ipc_reply_from_tree_with(&wire, delete_reply).expect("回包形状")
    }

    #[test]
    fn kind_labels_map_six_host_kinds_to_five_labels() {
        assert_eq!(kind_key("manual"), Some("backups.kind.manual"));
        assert_eq!(kind_key("preClear"), Some("backups.kind.preClear"));
        assert_eq!(kind_key("preRestore"), Some("backups.kind.preRestore"));
        assert_eq!(kind_key("restorePrevious"), Some("backups.kind.leftover"));
        assert_eq!(kind_key("restoreRollback"), Some("backups.kind.leftover"));
        assert_eq!(kind_key("preRejudge"), Some("backups.kind.preRejudge"));
        assert_eq!(kind_key("weird"), None);
        assert_eq!(kind_key(""), None);
    }

    #[test]
    fn picked_sum_counts_only_listed_names() {
        let pkgs = [
            pkg("a", "manual", 100),
            pkg("b", "preClear", 50),
            pkg("c", "manual", 7),
        ];
        assert_eq!(picked_sum(&pkgs, &[]), (0, 0));
        let picked = ["a".to_owned(), "c".to_owned(), "gone".to_owned()];
        assert_eq!(picked_sum(&pkgs, &picked), (2, 107));
    }

    #[test]
    fn toggle_adds_once_and_removes() {
        let mut picked = Vec::new();
        toggle(&mut picked, "a", true);
        toggle(&mut picked, "b", true);
        toggle(&mut picked, "a", true);
        assert_eq!(picked, ["b", "a"], "重复勾选不重复记");
        toggle(&mut picked, "b", false);
        toggle(&mut picked, "gone", false);
        assert_eq!(picked, ["a"]);
    }

    #[test]
    fn row_kind_and_summary_texts() {
        let dict = I18n::new(
            "en-US".to_owned(),
            HashMap::from([
                ("backups.kind.manual".to_owned(), "Manual".to_owned()),
                ("backups.empty".to_owned(), "none".to_owned()),
                (
                    "backups.selected".to_owned(),
                    "{n} picked, {size}".to_owned(),
                ),
            ]),
        );
        assert_eq!(kind_text(&dict, "manual"), "Manual");
        assert_eq!(kind_text(&dict, "weird"), "weird", "认不出的类型显示原文");
        assert_eq!(
            summary_text(&dict, &BackupUsage::default(), &["a".to_owned()]),
            "none",
            "没有备份"
        );
        let u = usage_of(
            0,
            0,
            false,
            vec![pkg("a", "manual", 100), pkg("b", "preClear", 7)],
        );
        assert_eq!(summary_text(&dict, &u, &[]), "0 picked, 0 B");
        let picked = ["a".to_owned(), "b".to_owned(), "gone".to_owned()];
        assert_eq!(summary_text(&dict, &u, &picked), "2 picked, 107 B");
    }

    #[test]
    fn over_cap_defaults_to_false() {
        assert!(!over_cap(&json!({ "ok": true, "copied": [] })));
        assert!(!over_cap(&json!({ "ok": true, "overCap": null })));
        assert!(!over_cap(&json!({ "ok": true, "overCap": "yes" })));
        assert!(!over_cap(
            &json!({ "ok": true, "overCap": false, "pruned": 2 })
        ));
        assert!(over_cap(
            &json!({ "ok": true, "overCap": true, "pruned": 0 })
        ));
        assert!(!over_cap(&Value::Null));
    }

    /// 两条回包按宿主序列化出的形状解，与契约类型 derive 的解码逐字段一致；越权的失败信封走 `Failed`。
    #[test]
    fn replies_decode_the_contract_shapes() {
        let usage = usage_of(
            3_000_000_000,
            2_147_483_648,
            true,
            vec![pkg("b2", "manual", 10), pkg("b1", "preClear", 3)],
        );
        let wire = serde_json::to_value(BackupUsageReply::ok(usage.clone())).expect("序列化");
        assert_eq!(
            ipc_reply_from_tree_with(&wire, usage_reply),
            Ok(IpcReply::Data(BackupUsageReply::ok(usage.clone())))
        );
        let forbidden = serde_json::to_value(IpcResult::failure("forbidden")).expect("序列化");
        assert_eq!(
            ipc_reply_from_tree_with(&forbidden, usage_reply),
            Ok(IpcReply::Failed(IpcResult::failure("forbidden")))
        );
        let reason = UiText::key("err.kind.busy");
        for reply in [
            DeleteBackupsReply::deleted(vec!["b2".to_owned()], usage),
            DeleteBackupsReply::failed("write").with_reason(reason),
            DeleteBackupsReply::failed("invalid"),
        ] {
            assert_eq!(delete_wire(&reply), IpcReply::Data(reply.clone()));
        }
    }

    /// 字段读取器与契约 derive 逐路径同成败（删键、换类型、加未知键）。
    #[test]
    fn readers_match_the_contract_derive() {
        let usage = usage_of(5, 10, true, vec![pkg("a", "manual", 5)]);
        let listed = BackupUsageReply::ok(usage.clone());
        check_tree_with(serde_json::to_value(listed).expect("序列化"), usage_reply);
        let busy = UiText::key("err.kind.busy");
        for reply in [
            DeleteBackupsReply::deleted(vec!["a".to_owned()], usage),
            DeleteBackupsReply::failed("write").with_reason(busy),
        ] {
            check_tree_with(serde_json::to_value(reply).expect("序列化"), delete_reply);
        }
    }

    #[test]
    fn delete_outcome_takes_usage_kept_count_or_reason() {
        let names = ["a".to_owned(), "b".to_owned()];
        let empty = usage_of(5, 10, false, Vec::new());
        let all = DeleteBackupsReply::deleted(names.to_vec(), empty.clone());
        assert_eq!(delete_outcome(&names, delete_wire(&all)), Ok((empty, 0)));
        // 个别包 I/O 失败：仍 ok:true，没删掉的 = 请求名单 − deleted
        let left = usage_of(5, 10, false, vec![pkg("b", "manual", 5)]);
        let partial = DeleteBackupsReply::deleted(vec!["a".to_owned()], left.clone());
        assert_eq!(delete_outcome(&names, delete_wire(&partial)), Ok((left, 1)));
        // 没给短因：写错误码原文
        let bare = DeleteBackupsReply::failed("write");
        assert_eq!(
            delete_outcome(&names, delete_wire(&bare)),
            Err(Box::new(UiText::raw("write")))
        );
        let forbidden = IpcResult::failure("forbidden");
        assert_eq!(
            delete_outcome(&names, delete_wire(&forbidden)),
            Err(Box::new(UiText::raw("forbidden")))
        );
    }

    /// 宿主的失败短因是 `UiText` 对象（`DeleteBackupsReply::with_reason`），弹窗写渲染后的原因，不写裸错误码。
    #[test]
    fn delete_failure_shows_the_rendered_reason() {
        let names = ["a".to_owned()];
        let failed = DeleteBackupsReply::failed("write").with_reason(UiText::raw("disk full"));
        let shown = delete_outcome(&names, delete_wire(&failed))
            .map_err(|reason| ui_text::render(Tr::default(), &reason, "en-US"));
        assert_eq!(shown, Err("disk full".to_owned()));
    }

    #[test]
    fn delete_args_carry_names() {
        let names = ["a".to_owned(), "b".to_owned()];
        assert_eq!(delete_args(&names), json!({ "names": ["a", "b"] }));
    }

    #[test]
    fn phase_follows_open_state_and_current_usage() {
        assert_eq!(phase_of(true, true), Phase::Over);
        assert_eq!(phase_of(false, true), Phase::Over);
        assert_eq!(phase_of(true, false), Phase::Resolved);
        assert_eq!(phase_of(false, false), Phase::Manage);
    }

    #[test]
    fn intro_reads_usage_and_cap() {
        let dict = I18n::new(
            "en-US".to_owned(),
            HashMap::from([
                ("backups.overBody".to_owned(), "O {total}/{cap}".to_owned()),
                ("backups.underCap".to_owned(), "U {total}/{cap}".to_owned()),
                ("backups.usage".to_owned(), "M {total}/{cap}".to_owned()),
                ("backups.noCap".to_owned(), "none".to_owned()),
            ]),
        );
        let u = usage_of(512, 2048, false, Vec::new());
        assert_eq!(intro_text(&dict, Phase::Over, &u), "O 512 B/2.0 KB");
        assert_eq!(intro_text(&dict, Phase::Resolved, &u), "U 512 B/2.0 KB");
        let unlimited = BackupUsage { cap_bytes: 0, ..u };
        assert_eq!(intro_text(&dict, Phase::Manage, &unlimited), "M 512 B/none");
    }

    #[test]
    fn auto_latch_opens_once_per_session() {
        let latch = Latch::new();
        assert!(latch.arm());
        assert!(!latch.arm());
        assert!(!latch.arm());
    }

    /// 弹窗用到的文案键两份 locale 都有（i18n 审计另扫字面量，这里锁住类型标签与形态句）。
    #[test]
    fn locale_keys_present() {
        let zh: serde_json::Map<String, Value> =
            serde_json::from_str(include_str!("../../../../locales/zh-CN.json")).expect("zh");
        let en: serde_json::Map<String, Value> =
            serde_json::from_str(include_str!("../../../../locales/en-US.json")).expect("en");
        for key in [
            "backups.kind.manual",
            "backups.kind.preClear",
            "backups.kind.preRestore",
            "backups.kind.leftover",
            "backups.kind.preRejudge",
            "backups.overBody",
            "backups.underCap",
            "backups.usage",
            "backups.selected",
        ] {
            assert!(zh.contains_key(key) && en.contains_key(key), "缺 {key}");
        }
    }
}
