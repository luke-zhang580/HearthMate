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
//! 弹窗是第二个 `dialog.hm-modal`（`#hm-backups`，壳挂一次，[`host`]）：标题 / 说明经 `aria-labelledby` /
//! `aria-describedby` 关联；列表行是 `label` 包住的原生复选框（键盘可操作，可访问名称即整行文字）；「删除所选」在框内换成
//! 一行二次确认（不叠第二个弹窗）；删成功按回包 `usage` 刷新，不再超限时只留「完成」。Esc 与焦点陷阱由 `showModal()` 原生提供。

use std::cell::Cell;

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use wasm_bindgen::JsCast;

use super::AppCtx;
use crate::bridge;
use crate::feedback::{self, ToastKind};
use crate::i18n::{I18n, Tr};
use crate::pages::{fmt_time, lang_or_default};
use crate::ui_text::format_byte_count;

const GET_USAGE: &str = "get-backup-usage";
const DELETE: &str = "delete-backups";
const DIALOG_ID: &str = "hm-backups";
const DELETE_BTN: &str = "hm-backups-delete";
const CLOSE_BTN: &str = "hm-backups-close";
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

/// `backup-data` 回包的 `overCap`（宿主新增字段，旧宿主没有 = `false`）。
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
    let pkgs = v
        .get("packages")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|p| Pkg {
                    name: str_at(p, "name"),
                    kind: str_at(p, "kind"),
                    bytes: bytes_at(p, "bytes"),
                    created_ms: created_ms(p.get("createdAt")),
                })
                .filter(|p| !p.name.is_empty())
                .collect()
        })
        .unwrap_or_default();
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

/// `delete-backups` 的具名参数（`{ names }`）。
pub(crate) fn delete_args(names: &[String]) -> Value {
    json!({ "names": names })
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

/// 「已选 n 个，释放约 Z」：（勾选且仍在列表里的个数, 字节和）。
pub(crate) fn picked_sum(pkgs: &[Pkg], picked: &[String]) -> (usize, u64) {
    pkgs.iter()
        .filter(|p| picked.contains(&p.name))
        .fold((0, 0), |(n, b), p| (n + 1, b + p.bytes))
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

/* ───────────────────────── 弹窗 ───────────────────────── */

#[derive(Clone, Copy)]
struct Store {
    usage: RwSignal<Usage>,
    /// 勾选的备份名
    picked: RwSignal<Vec<String>>,
    /// 打开时已超限（标题「超出上限」；删到上限以下转「已低于上限」形态）
    opened_over: RwSignal<bool>,
    /// 框内二次确认那一行露着
    confirming: RwSignal<bool>,
    busy: RwSignal<bool>,
    /// 删除失败的原因 / 部分没删掉的提示（空 = 不显示）
    err: RwSignal<String>,
}

thread_local! {
    static STORE: Cell<Option<Store>> = const { Cell::new(None) };
    /// 触发点 ② 的门闩（页面生命周期内一次）
    static AUTO: Latch = const { Latch::new() };
}

fn dialog() -> Option<web_sys::HtmlDialogElement> {
    web_sys::window()?
        .document()?
        .get_element_by_id(DIALOG_ID)?
        .dyn_into()
        .ok()
}

fn close() {
    if let Some(d) = dialog() {
        d.close();
    }
}

fn reset(s: Store) {
    s.picked.set(Vec::new());
    s.confirming.set(false);
    s.err.set(String::new());
}

/// 框内换行后焦点跟过去（被隐藏的按钮会丢焦点）。
fn focus_later(id: &'static str) {
    request_animation_frame(move || {
        let el = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id(id));
        if let Some(el) = el {
            let _focused = feedback::focus_quietly(&el);
        }
    });
}

fn open_with(usage: Usage) {
    let Some(s) = STORE.get() else {
        return;
    };
    s.opened_over.set(usage.over);
    s.usage.set(usage);
    reset(s);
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
        Some(u) if u.over || !only_over => open_with(u),
        None if !only_over => {
            feedback::toast(ToastKind::Err, tr.now().text("backups.loadFailed"));
        }
        _ => {}
    }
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

async fn delete_picked(s: Store, tr: Tr) {
    let names = s.picked.get_untracked();
    if names.is_empty() || s.busy.get_untracked() {
        return;
    }
    s.busy.set(true);
    let outcome = match bridge::call(DELETE, delete_args(&names)).await {
        Ok(v) => delete_outcome(&names, &v),
        Err(err) => {
            bridge::report_error(DELETE, &err);
            Err(err.to_string())
        }
    };
    // 壳可能已卸（try_*）
    s.busy.try_set(false);
    s.confirming.try_set(false);
    let next = match outcome {
        Ok((usage, kept)) => {
            let done = phase_of(s.opened_over.get_untracked(), usage.over) == Phase::Resolved;
            // 个别包没删掉（多半被占用）：宿主已保留，框内说一句
            let note = if kept > 0 {
                let n = kept.to_string();
                tr.now().format("backups.keptSome", &[("n", n.as_str())])
            } else {
                String::new()
            };
            s.picked.try_set(Vec::new());
            s.err.try_set(note);
            s.usage.try_set(usage);
            if done {
                DONE_BTN
            } else {
                CLOSE_BTN
            }
        }
        Err(reason) => {
            let text = tr
                .now()
                .format("backups.deleteFailed", &[("reason", reason.as_str())]);
            s.err.try_set(text);
            DELETE_BTN
        }
    };
    focus_later(next);
}

fn toggle(s: Store, name: &str, on: bool) {
    s.picked.update(|v| {
        v.retain(|n| n != name);
        if on {
            v.push(name.to_owned());
        }
    });
}

fn pkg_row(s: Store, dict: &I18n, lang: &str, p: &Pkg) -> impl IntoView {
    let name = p.name.clone();
    let key = name.clone();
    let kind = kind_key(&p.kind).map_or_else(|| p.kind.clone(), |k| dict.text(k));
    let time = if p.created_ms.is_finite() {
        fmt_time(lang, p.created_ms as i64)
    } else {
        "—".to_owned()
    };
    view! {
        <li>
            <label class="fb-check-row">
                <input
                    type="checkbox"
                    prop:checked=move || s.picked.with(|v| v.contains(&key))
                    disabled=move || s.confirming.get() || s.busy.get()
                    on:change=move |ev: web_sys::Event| toggle(s, &name, event_target_checked(&ev))
                />
                <span class="bq-kind">{kind}</span>
                <span class="bq-time">{time}</span>
                <span class="bq-size">{format_byte_count(p.bytes as f64)}</span>
            </label>
        </li>
    }
}

/// `dialog#hm-backups.hm-modal`：壳挂一次，此后 [`show_backups`] 都用它。
pub(super) fn host(ctx: AppCtx) -> impl IntoView {
    let tr = ctx.tr;
    let s = Store {
        usage: RwSignal::new(Usage::default()),
        picked: RwSignal::new(Vec::new()),
        opened_over: RwSignal::new(false),
        confirming: RwSignal::new(false),
        busy: RwSignal::new(false),
        err: RwSignal::new(String::new()),
    };
    STORE.set(Some(s));
    on_cleanup(|| STORE.set(None));
    let phase = move || phase_of(s.opened_over.get(), s.usage.with(|u| u.over));
    let resolved = move || phase() == Phase::Resolved;
    let title = move || {
        tr.get(if s.opened_over.get() {
            "backups.overTitle"
        } else {
            "backups.manageTitle"
        })
    };
    let intro = move || {
        let phase = phase();
        s.usage.with(|u| intro_text(&tr.tracked(), phase, u))
    };
    let rows = move || {
        let dict = tr.tracked();
        // 语言只在开框 / 换字典时取（换语言必换字典）；不订阅整帧
        let lang = ctx
            .state
            .with_untracked(|st| lang_or_default(st.as_ref().map_or("", |st| st.lang.as_str())));
        s.usage.with(|u| {
            u.pkgs
                .iter()
                .map(|p| pkg_row(s, &dict, &lang, p))
                .collect_view()
        })
    };
    // 汇总行：没有备份时就写「没有备份」（列表随之收起）
    let empty = move || s.usage.with(|u| u.pkgs.is_empty());
    let summary = move || {
        if empty() {
            return tr.get("backups.empty");
        }
        let (n, bytes) = s.usage.with(|u| s.picked.with(|p| picked_sum(&u.pkgs, p)));
        let size = format_byte_count(bytes as f64);
        tr.fmt(
            "backups.selected",
            &[("n", n.to_string().as_str()), ("size", size.as_str())],
        )
    };
    let later = move || {
        tr.get(if s.opened_over.get() {
            "backups.later"
        } else {
            "fatal.dismiss"
        })
    };
    view! {
        <dialog
            id=DIALOG_ID
            class="hm-modal hm-backups"
            aria-labelledby="hm-backups-title"
            aria-describedby="hm-backups-body"
            on:close=move |_| reset(s)
        >
            <h2 id="hm-backups-title">{title}</h2>
            <p id="hm-backups-body">{intro}</p>
            <ul
                class="bq-list"
                class:hidden=move || resolved() || empty()
                aria-labelledby="hm-backups-title"
            >
                {rows}
            </ul>
            <p class="bq-sum" class:hidden=resolved>
                {summary}
            </p>
            <p class="bq-err" role="alert" class:hidden=move || s.err.with(String::is_empty)>
                {move || s.err.get()}
            </p>
            <div class="actions" class:hidden=move || resolved() || s.confirming.get()>
                <button
                    type="button"
                    id=DELETE_BTN
                    class="btn danger"
                    disabled=move || s.busy.get() || s.picked.with(Vec::is_empty)
                    on:click=move |_| {
                        s.confirming.set(true);
                        focus_later(BACK_BTN);
                    }
                >
                    {tr.t("backups.deleteSelected")}
                </button>
                <button type="button" id=CLOSE_BTN class="btn secondary" on:click=move |_| close()>
                    {later}
                </button>
            </div>
            <div class="actions bq-confirm" class:hidden=move || !s.confirming.get()>
                <span class="bq-ask">{tr.t("backups.confirmAsk")}</span>
                <button
                    type="button"
                    class="btn danger"
                    disabled=move || s.busy.get()
                    on:click=move |_| spawn_local(delete_picked(s, tr))
                >
                    {tr.t("modal.confirm")}
                </button>
                <button
                    type="button"
                    id=BACK_BTN
                    class="btn secondary"
                    disabled=move || s.busy.get()
                    on:click=move |_| {
                        s.confirming.set(false);
                        focus_later(DELETE_BTN);
                    }
                >
                    {tr.t("backups.back")}
                </button>
            </div>
            <div class="actions" class:hidden=move || !resolved()>
                <button type="button" id=DONE_BTN class="btn primary" on:click=move |_| close()>
                    {tr.t("backups.done")}
                </button>
            </div>
        </dialog>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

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
