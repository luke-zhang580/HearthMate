//! 备份占用超限弹窗与「管理备份」（用户 10-11 裁定：备份占用上限默认 2 GB、可在设置里改；手动备份不自动删；超出上限后
//! 弹窗让用户选择删除）。
//!
//! 宿主两条命令按 JSON 字段名读（不依赖契约类型）：
//! - `get-backup-usage` → `{ ok, totalBytes, capBytes, overCap, packages: [{ name, kind, bytes, createdAt }] }`（新的在前；
//!   `capBytes` 为 0 = 不限）；
//! - `delete-backups { names }` → `{ ok, deleted, usage }`（个别包 I/O 失败仍 `ok: true`，`deleted` 只含删掉的）；失败
//!   `{ ok: false, error: "invalid" | "write", reason }`。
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
use crate::pages::{fmt_time, lang_or_default};
use crate::ui_text::format_byte_count;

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

/// 一个备份包（`packages[]` 的一项）。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Pkg {
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) bytes: u64,
    /// 创建时刻（毫秒）；宿主给 ISO 串时按 JS `Date.parse` 换算，缺失 / 换不出为 NaN（显示「—」）
    pub(crate) created_ms: f64,
}

/// 备份占用（`get-backup-usage` 回包，或 `delete-backups` 回包的 `usage`）。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Usage {
    pub(crate) total: u64,
    /// 上限字节数；0 = 不限
    pub(crate) cap: u64,
    pub(crate) over: bool,
    pub(crate) pkgs: Vec<Pkg>,
}

/// 布尔字段：缺失 / 不是布尔一律 `false`。
fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// `backup-data` 回包的 `overCap`（宿主为 `false` 时不写出，缺键 = `false`）。
pub(crate) fn over_cap(reply: &Value) -> bool {
    flag(reply, "overCap")
}

fn bytes_at(v: &Value, key: &str) -> u64 {
    v.get(key)
        .and_then(Value::as_f64)
        .map_or(0, |n| n.max(0.0) as u64)
}

fn str_at(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

#[cfg(target_arch = "wasm32")]
fn parse_iso(s: &str) -> f64 {
    js_sys::Date::parse(s)
}

/// 原生单测没有 JS：ISO 串一律当「换不出」。
#[cfg(not(target_arch = "wasm32"))]
fn parse_iso(_: &str) -> f64 {
    f64::NAN
}

fn created_ms(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::String(s)) => parse_iso(s),
        Some(v) => v.as_f64().unwrap_or(f64::NAN),
        None => f64::NAN,
    }
}

/// 占用回包 → [`Usage`]；不是对象或 `ok: false`（失败信封）时 `None`。没有名字的包丢掉（删不了）。
pub(crate) fn parse_usage(v: &Value) -> Option<Usage> {
    if !v.is_object() || v.get("ok").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    // 平铺循环（不经迭代器适配器链的 collect，体积）
    let mut pkgs = Vec::new();
    if let Some(list) = v.get("packages").and_then(Value::as_array) {
        for p in list {
            let name = str_at(p, "name");
            if !name.is_empty() {
                pkgs.push(Pkg {
                    name,
                    kind: str_at(p, "kind"),
                    bytes: bytes_at(p, "bytes"),
                    created_ms: created_ms(p.get("createdAt")),
                });
            }
        }
    }
    Some(Usage {
        total: bytes_at(v, "totalBytes"),
        cap: bytes_at(v, "capBytes"),
        over: flag(v, "overCap"),
        pkgs,
    })
}

/// `delete-backups` 回包（`names` = 请求名单）：成功 → （新的占用, 没删掉的个数）；失败（`invalid` 名字被拒 / `write`）→
/// 原因（`reason`，缺失退到 `error` 码）。个别包 I/O 失败时宿主仍 `ok: true`、`deleted` 只含删掉的：没删掉的 =
/// 请求名单 − `deleted`（回包缺 `deleted` 时按新列表里还在的算）。
pub(crate) fn delete_outcome(names: &[String], v: &Value) -> Result<(Usage, usize), String> {
    match v.get("usage").and_then(parse_usage) {
        Some(usage) if flag(v, "ok") => {
            let deleted = v.get("deleted").and_then(Value::as_array);
            let kept = names
                .iter()
                .filter(|n| match deleted {
                    Some(list) => !list.iter().any(|d| d.as_str() == Some(n.as_str())),
                    None => usage.pkgs.iter().any(|p| p.name == **n),
                })
                .count();
            Ok((usage, kept))
        }
        _ => Err(v
            .get("reason")
            .and_then(Value::as_str)
            .map_or_else(|| str_at(v, "error"), str::to_owned)),
    }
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

/// 类型标签键：手动 / 撤销清除 / 撤销恢复 / 恢复残留（恢复前留下的两种）；认不出的类型 `None`（显示原文）。
pub(crate) fn kind_key(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "manual" => "backups.kind.manual",
        "preClear" => "backups.kind.preClear",
        "preRestore" => "backups.kind.preRestore",
        "restorePrevious" | "restoreRollback" => "backups.kind.leftover",
        _ => return None,
    })
}

/// 列表行的类型文字：认得的类型取标签，认不出的显示原文。
pub(crate) fn kind_text(dict: &I18n, kind: &str) -> String {
    kind_key(kind).map_or_else(|| kind.to_owned(), |k| dict.text(k))
}

/// 「已选 n 个，释放约 Z」：（勾选且仍在列表里的个数, 字节和）。
pub(crate) fn picked_sum(pkgs: &[Pkg], picked: &[String]) -> (usize, u64) {
    pkgs.iter()
        .filter(|p| picked.contains(&p.name))
        .fold((0, 0), |(n, b), p| (n + 1, b + p.bytes))
}

/// 汇总行：没有备份时写「没有备份」（列表随之不出），否则「已选 n 个，释放约 Z」。
pub(crate) fn summary_text(dict: &I18n, u: &Usage, picked: &[String]) -> String {
    if u.pkgs.is_empty() {
        return dict.text("backups.empty");
    }
    let (n, bytes) = picked_sum(&u.pkgs, picked);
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
pub(crate) fn intro_text(dict: &I18n, phase: Phase, u: &Usage) -> String {
    let total = format_byte_count(u.total as f64);
    let cap = if u.cap == 0 {
        dict.text("backups.noCap")
    } else {
        format_byte_count(u.cap as f64)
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
    /// 界面语言（开框时取一次；创建时间按它本地化）
    lang: String,
    usage: Usage,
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
    if phase_of(st.opened_over, st.usage.over) == Phase::Resolved {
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
    let phase = phase_of(st.opened_over, u.over);
    let title = if st.opened_over {
        "backups.overTitle"
    } else {
        "backups.manageTitle"
    };
    add(d, "h2", TITLE_ID, "", &dict.text(title))?;
    add(d, "p", BODY_ID, "", &intro_text(&dict, phase, u))?;
    if phase != Phase::Resolved {
        if !u.pkgs.is_empty() {
            let list = add(d, "ul", LIST_ID, "bq-list", "")?;
            attr(&list, "aria-labelledby", TITLE_ID);
            for p in &u.pkgs {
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
                let time = if p.created_ms.is_finite() {
                    fmt_time(&st.lang, p.created_ms as i64)
                } else {
                    "—".to_owned()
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

fn open_with(tr: Tr, usage: Usage) {
    let Some(ctx) = CTX.get() else {
        return;
    };
    let lang = ctx
        .state
        .with_untracked(|st| lang_or_default(st.as_ref().map_or("", |st| st.lang.as_str())));
    ST.set(Some(St {
        tr,
        lang,
        opened_over: usage.over,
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
    let usage = match bridge::call(GET_USAGE, Value::Null).await {
        Ok(v) => parse_usage(&v),
        Err(err) => {
            bridge::report_error(GET_USAGE, &err);
            None
        }
    };
    match usage {
        Some(u) if u.over || !only_over => open_with(tr, u),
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
    let outcome = match bridge::call(DELETE, delete_args(&names)).await {
        Ok(v) => delete_outcome(&names, &v),
        Err(err) => {
            bridge::report_error(DELETE, &err);
            Err(err.to_string())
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
                let done = phase_of(st.opened_over, usage.over) == Phase::Resolved;
                st.usage = usage;
                if done {
                    DONE_BTN
                } else {
                    CLOSE_BTN
                }
            }
            Err(reason) => {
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

    use serde_json::json;

    use super::*;

    fn pkg(name: &str, kind: &str, bytes: u64) -> Pkg {
        Pkg {
            name: name.to_owned(),
            kind: kind.to_owned(),
            bytes,
            created_ms: f64::NAN,
        }
    }

    #[test]
    fn kind_labels_map_five_host_kinds_to_four_labels() {
        assert_eq!(kind_key("manual"), Some("backups.kind.manual"));
        assert_eq!(kind_key("preClear"), Some("backups.kind.preClear"));
        assert_eq!(kind_key("preRestore"), Some("backups.kind.preRestore"));
        assert_eq!(kind_key("restorePrevious"), Some("backups.kind.leftover"));
        assert_eq!(kind_key("restoreRollback"), Some("backups.kind.leftover"));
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
            summary_text(&dict, &Usage::default(), &["a".to_owned()]),
            "none",
            "没有备份"
        );
        let u = Usage {
            pkgs: vec![pkg("a", "manual", 100), pkg("b", "preClear", 7)],
            ..Usage::default()
        };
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

    #[test]
    fn parse_usage_reads_fields_and_rejects_failure_envelope() {
        let v = json!({
            "ok": true, "error": null, "totalBytes": 3_000_000_000_u64, "capBytes": 2_147_483_648_u64,
            "overCap": true,
            "packages": [
                { "name": "b2", "kind": "manual", "bytes": 10, "createdAt": 1_700_000_000_000_i64 },
                { "name": "", "kind": "manual", "bytes": 5 },
                { "name": "b1", "kind": "preClear", "bytes": -3 }
            ]
        });
        let u = parse_usage(&v).expect("成功回包");
        assert_eq!(
            (u.total, u.cap, u.over),
            (3_000_000_000, 2_147_483_648, true)
        );
        assert_eq!(u.pkgs.len(), 2, "无名包丢掉");
        assert_eq!(u.pkgs[0].name, "b2");
        assert_eq!(u.pkgs[0].created_ms, 1_700_000_000_000.0);
        assert_eq!(u.pkgs[1].bytes, 0, "负数按 0");
        assert!(u.pkgs[1].created_ms.is_nan(), "缺 createdAt");
        // overCap 缺省 false、packages 缺省空
        let bare = parse_usage(&json!({ "totalBytes": 1 })).expect("没有 ok 字段也收");
        assert!(!bare.over && bare.pkgs.is_empty() && bare.cap == 0);
        assert_eq!(parse_usage(&json!({ "ok": false, "error": "io" })), None);
        assert_eq!(parse_usage(&Value::Null), None);
        assert_eq!(parse_usage(&json!([1])), None);
    }

    #[test]
    fn delete_outcome_takes_usage_kept_count_or_reason() {
        let names = ["a".to_owned(), "b".to_owned()];
        let ok = json!({
            "ok": true, "error": null, "deleted": ["a", "b"],
            "usage": { "totalBytes": 5, "capBytes": 10, "overCap": false, "packages": [] }
        });
        let usage = Usage {
            total: 5,
            cap: 10,
            over: false,
            pkgs: Vec::new(),
        };
        assert_eq!(delete_outcome(&names, &ok), Ok((usage.clone(), 0)));
        // 个别包 I/O 失败：仍 ok:true，没删掉的 = 请求名单 − deleted
        let partial = json!({
            "ok": true, "deleted": ["a"],
            "usage": { "totalBytes": 5, "capBytes": 10, "packages": [{ "name": "b", "kind": "manual", "bytes": 5 }] }
        });
        let (left, kept) = delete_outcome(&names, &partial).expect("部分成功仍是成功");
        assert_eq!((left.pkgs.len(), kept), (1, 1));
        // 缺 deleted：按新列表里还在的算
        let no_list = json!({ "ok": true, "usage": partial["usage"].clone() });
        assert_eq!(delete_outcome(&names, &no_list).map(|(_, k)| k), Ok(1));
        let invalid = json!({ "ok": false, "error": "invalid", "reason": "bad name" });
        assert_eq!(delete_outcome(&names, &invalid), Err("bad name".to_owned()));
        let failed = json!({ "ok": false, "error": "write", "reason": "busy" });
        assert_eq!(delete_outcome(&names, &failed), Err("busy".to_owned()));
        let bare = json!({ "ok": false, "error": "write" });
        assert_eq!(delete_outcome(&names, &bare), Err("write".to_owned()));
        let no_usage = json!({ "ok": true, "deleted": [] });
        assert_eq!(delete_outcome(&names, &no_usage), Err(String::new()));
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
        let u = Usage {
            total: 512,
            cap: 2048,
            ..Usage::default()
        };
        assert_eq!(intro_text(&dict, Phase::Over, &u), "O 512 B/2.0 KB");
        assert_eq!(intro_text(&dict, Phase::Resolved, &u), "U 512 B/2.0 KB");
        let unlimited = Usage { cap: 0, ..u };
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
            "backups.overBody",
            "backups.underCap",
            "backups.usage",
            "backups.selected",
        ] {
            assert!(zh.contains_key(key) && en.contains_key(key), "缺 {key}");
        }
    }
}
