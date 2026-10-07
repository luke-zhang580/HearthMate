//! 设置页热键行的控件：只读捕获框 + 「清除」按钮（M-08 ②，WASM 批 3）。
//!
//! 对照：DOM 照 `src/renderer/src/settingsRows.ts` 的 `hotkey` 分支（两件直接落在 `.ctl` 里，不包一层）；行为照
//! `src/renderer/src/appSettings.ts` 热键段（`bindOneHotkeyInput` / `hotkeyDupText` / `hotkeyClashLabel` /
//! `confirmHotkeyClear` / `syncHotkeyUi`，2236–2490）；宿主注册失败照 `ui/hostIssues.ts` 的 `hotkeyFailuresOf` /
//! `hotkeyRowErrorText`。
//!
//! [`HotkeyRow`] 由设置页通用行组件放在 `kind == hotkey` 那一行的 `.ctl` 里（行根 `label.setting-row[for]` /
//! `.lbl` / `.save-dot` / 依赖类与 `.off` 归通用行）。捕获与判重全调 `hm_contract::hotkey`：
//! - keydown（捕获态下一律 `preventDefault`）→ [`capture_keydown`]：Escape 退出并失焦；Backspace / Delete 退出，本行有值
//!   弹「清空热键」确认（`modal.hotkeyClear.*`，IR2-E-37：没值直接失焦、不弹）；录到组合先查本应用内重复
//!   （[`hotkey_clash`]，IR2-G-22：重复就地提示、不写入），否则 `set-setting { <本行键>: 组合 }`；其余键保持捕获态；
//! - 行内错误（`.setting-error-msg[data-local]` + `i-err-f`，挂在行根末尾，同 TS `setRowError`）：宿主注册失败
//!   （`hs.hotkeyRegisterFailures`，旧字段 `hotkeyRegisterError` 记在整层开关那一行）优先，`duplicate` 点名先占用的
//!   那一行；否则本页被拒的重复组合——占用它的那一行改掉后提示随之撤下、记录删掉（r8）。捕获框同时挂 `.is-invalid`。
//!
//! 行内错误挂在 `.ctl` 之外（行根的最后一个子节点），组件自己的视图够不着，照 TS 用 DOM 接口就地增删（锚点是捕获框，
//! `closest('.setting-row, .row')`）。

use std::sync::Arc;

use hm_contract::hotkey::{capture_keydown, hotkey_clash, HotkeyCapture, HotkeyKeydown};
use hm_contract::ipc::IpcApplied;
use hm_contract::settings_ui::{SettingControl, SettingRowSchema, SettingsUiSchema};
use hm_contract::types::{AppSettings, HotkeyFailureReason, HsVM};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{Map, Value};

use super::SettingsCtx;
use crate::app::{use_app, AppCtx};
use crate::bridge;
use crate::feedback::{confirm, toast, ConfirmSpec, ToastKind};
use crate::i18n::Tr;
use crate::pages::status_page::report_refused;
use crate::pages::{icon, t_or};

const SET_SETTING: &str = "set-setting";
/// 整层开关那一行（旧字段 `hotkeyRegisterError` 只说它；确认框里单给一句动作名，TS `HOTKEY_ACTION_KEYS`）
const TOGGLE_OVERLAY: &str = "hotkeyToggleOverlay";
const SVG_NS: &str = "http://www.w3.org/2000/svg";

/// 七个热键设置键（宿主 `SETTINGS_HOTKEY_KEYS` / `hotkeys::wanted_hotkeys` 的顺序）。
const HOTKEY_KEYS: [&str; 7] = [
    TOGGLE_OVERLAY,
    "hotkeyToggleLock",
    "hotkeyPanelDeck",
    "hotkeyPanelOpp",
    "hotkeyPanelBg",
    "hotkeyPanelArena",
    "hotkeyNextDeck",
];

/* ───────────────────────── 纯函数（原生单测） ───────────────────────── */

/// 行的设置键收成 `'static`（闭包可 `Copy`）；不是热键键回空串（这一行不写）。
fn static_key(key: &str) -> &'static str {
    HOTKEY_KEYS
        .iter()
        .copied()
        .find(|k| *k == key)
        .unwrap_or_default()
}

/// 热键设置键 → 帧里的当前值（TS 读各行 `input.value`，那是声明式绑定按 `data-setting` 铺的值）。
fn hotkey_value<'a>(s: &'a AppSettings, key: &str) -> Option<&'a str> {
    let value = match key {
        TOGGLE_OVERLAY => &s.hotkey_toggle_overlay,
        "hotkeyToggleLock" => &s.hotkey_toggle_lock,
        "hotkeyPanelDeck" => &s.hotkey_panel_deck,
        "hotkeyPanelOpp" => &s.hotkey_panel_opp,
        "hotkeyPanelBg" => &s.hotkey_panel_bg,
        "hotkeyPanelArena" => &s.hotkey_panel_arena,
        "hotkeyNextDeck" => &s.hotkey_next_deck,
        _ => return None,
    };
    Some(value.as_str())
}

/// 其余热键行的（设置键, 当前值），页面顺序（TS 遍历 `[data-hotkey-capture]` 跳过本行；普通模式下藏起的行也算）。
fn other_values<'a>(
    rows: &'a [SettingRowSchema],
    s: &'a AppSettings,
    own: &str,
) -> Vec<(&'a str, &'a str)> {
    rows.iter()
        .filter(|r| matches!(r.control, SettingControl::Hotkey { .. }))
        .filter_map(|r| r.key.as_deref())
        .filter(|k| *k != own)
        .filter_map(|k| Some((k, hotkey_value(s, k)?)))
        .collect()
}

/// 第一个与 `accel` 同组合的其余行：（设置键, 那一行的当前值）。
fn clash_of<'a>(accel: &str, others: &[(&'a str, &'a str)]) -> Option<(&'a str, &'a str)> {
    let key = hotkey_clash(accel, others)?;
    others.iter().copied().find(|(k, _)| *k == key)
}

/// 设置键 → 那一行的标签文案键。
fn label_key_of<'a>(rows: &'a [SettingRowSchema], key: &str) -> Option<&'a str> {
    rows.iter()
        .find(|r| r.key.as_deref() == Some(key))
        .and_then(|r| r.label_key.as_deref())
}

/// 宿主报给这一行的注册失败（TS `hotkeyFailuresOf(hs).find(f => f.key === key)`）：（加速键, 重复时先占用的设置键）。
/// `hotkeyRegisterFailures` 非空时只看它；否则旧字段 `hotkeyRegisterError`（非空）记在整层开关那一行。
fn host_failure<'a>(hs: &'a HsVM, key: &str) -> Option<(&'a str, Option<&'a str>)> {
    match hs.hotkey_register_failures.as_deref() {
        Some(list) if !list.is_empty() => list.iter().find(|f| f.key == key).map(|f| {
            let dup = matches!(f.reason, Some(HotkeyFailureReason::Duplicate));
            (
                f.accel.as_str(),
                dup.then_some(f.conflicts_with.as_deref().unwrap_or_default()),
            )
        }),
        _ => hs
            .hotkey_register_error
            .as_deref()
            .filter(|accel| !accel.is_empty() && key == TOGGLE_OVERLAY)
            .map(|accel| (accel, None)),
    }
}

/// 本行的行内错误文案（TS `syncHotkeyUi`：`failed ? hotkeyRowErrorText(failed) : dup`）；都没有为空串。
/// `clash` = （本页被拒的组合, 占用它的设置键, 那一行的当前值）。
fn error_text(
    tr: Tr,
    rows: &[SettingRowSchema],
    failure: Option<(&str, Option<&str>)>,
    clash: Option<(&str, &str, &str)>,
) -> String {
    if let Some((accel, dup_of)) = failure {
        return match dup_of {
            // IR2-J-12：宿主判为本应用内重复，点名先占用的那一行（TS `hotkeyRowLabel`：认不出的键原样）
            Some(of) => {
                let name = label_key_of(rows, of).map_or_else(|| of.to_owned(), |k| tr.get(k));
                tr.fmt(
                    "settings.hotkeyDuplicate",
                    &[("accel", accel), ("name", name.as_str())],
                )
            }
            None => tr.fmt("status.hotkeyRegisterFailed", &[("accel", accel)]),
        };
    }
    let Some((rejected, key, value)) = clash else {
        return String::new();
    };
    // TS `hotkeyClashLabel`：那一行的标签（去首尾空白），没有标签退回它的值
    let label = label_key_of(rows, key)
        .map(|k| tr.get(k))
        .unwrap_or_default();
    let name = match label.trim() {
        "" => value,
        text => text,
    };
    tr.fmt(
        "settings.hotkeyDuplicate",
        &[("accel", rejected), ("name", name)],
    )
}

/// 确认框里点名的动作的文案键（TS `hotkeyActionLabel`，IR2-G-07）：整层开关单给一句动作名；其余行的标签就是动作。
fn action_label_key<'a>(key: &str, label_key: Option<&'a str>) -> &'a str {
    match label_key {
        Some(k) if key != TOGGLE_OVERLAY => k,
        _ => "modal.hotkeyClear.actionOverlay",
    }
}

/// 「清除」不可点：依赖未开（`.dep.off`），或本行没设置（IR2-E-37）。
fn clear_disabled(dep_off: bool, value: &str) -> bool {
    dep_off || value.trim().is_empty()
}

/// 捕获框显示值（TS 录入后当场 `input.value = accel`，之后由帧回写）：乐观值只在帧里的值还是写入那一刻的值（`base`）
/// 时有效；帧里的值变了（写成回流，或被别处改写）就以帧为准，第二项 = 乐观值该撤掉了。
fn shown_value(value: String, optimistic: Option<String>, base: Option<&str>) -> (String, bool) {
    match optimistic {
        Some(accel) if base == Some(value.as_str()) => (accel, false),
        Some(_) => (value, true),
        None => (value, false),
    }
}

/* ───────────────────────── 行内错误（DOM） ───────────────────────── */

fn err_icon(doc: &web_sys::Document) -> Option<web_sys::Element> {
    let svg = doc.create_element_ns(Some(SVG_NS), "svg").ok()?;
    svg.set_attribute("class", "ic").ok()?;
    svg.set_attribute("aria-hidden", "true").ok()?;
    let use_el = doc.create_element_ns(Some(SVG_NS), "use").ok()?;
    use_el.set_attribute("href", "#i-err-f").ok()?;
    svg.append_child(&use_el).ok()?;
    Some(svg)
}

/// TS `setRowError`：行根末尾的 `span.setting-error-msg[data-local="1"]`，空串摘掉。
fn set_row_error(anchor: &web_sys::Element, text: &str) {
    let Some(row) = anchor.closest(".setting-row, .row").ok().flatten() else {
        return;
    };
    let existing = row
        .query_selector(".setting-error-msg[data-local]")
        .ok()
        .flatten();
    if text.is_empty() {
        if let Some(msg) = existing {
            msg.remove();
        }
        return;
    }
    let Some(doc) = row.owner_document() else {
        return;
    };
    let msg = match existing {
        Some(msg) => msg,
        None => {
            let Ok(msg) = doc.create_element("span") else {
                return;
            };
            msg.set_class_name("setting-error-msg");
            let _local = msg.set_attribute("data-local", "1");
            if row.append_child(&msg).is_err() {
                return;
            }
            msg
        }
    };
    msg.set_text_content(None);
    if let Some(svg) = err_icon(&doc) {
        let _icon = msg.append_child(&svg);
    }
    let _text = msg.append_child(&doc.create_text_node(text));
}

/* ───────────────────────── 写入 ───────────────────────── */

/// `set-setting { patch: { <键>: <值> } }`（TS `writeSetting`）：失败落宿主日志并 toast `toast.settingFailed`（TS
/// `flashSettingFailed`）；写成但副作用没生效（`applyErrors`，如热键重新注册失败）时 warn toast（TS `noteApplyErrors`）。
async fn write_hotkey(tr: Tr, key: &'static str, value: String) -> bool {
    let mut patch = Map::new();
    patch.insert(key.to_owned(), Value::String(value));
    let mut args = Map::new();
    args.insert("patch".to_owned(), Value::Object(patch));
    match bridge::cmd::<Value, IpcApplied>(SET_SETTING, &Value::Object(args)).await {
        Ok(reply) if reply.ok => {
            let steps = reply.apply_errors.unwrap_or_default();
            if !steps.is_empty() {
                let text = tr.now().format_or(
                    "toast.settingApplyFailed",
                    "Saved, but some features did not apply: {steps}",
                    &[("steps", steps.join(", ").as_str())],
                );
                toast(ToastKind::Warn, text);
            }
            return true;
        }
        Ok(reply) => report_refused(SET_SETTING, reply.error.as_deref()),
        Err(err) => bridge::report_error(SET_SETTING, &err),
    }
    let dict = tr.now();
    let fallback = dict.text_or("settings.saveFailed", "Failed to save setting");
    toast(
        ToastKind::Err,
        dict.text_or("toast.settingFailed", &fallback),
    );
    false
}

/* ───────────────────────── 组件 ───────────────────────── */

/// 一行捕获框的句柄（全是 `Copy`，事件回调 / 异步任务共用）。
#[derive(Clone, Copy)]
struct Cap {
    ctx: AppCtx,
    schema: RwSignal<Option<Arc<SettingsUiSchema>>>,
    key: &'static str,
    value: Signal<String>,
    shown: Memo<String>,
    capturing: RwSignal<bool>,
    /// 本页被拒的重复组合（TS `hotkeyDupErrors` 的这一格）
    dup: RwSignal<Option<String>>,
    /// 乐观值与写入那一刻帧里的值（见 [`shown_value`]）
    opt: RwSignal<Option<String>>,
    opt_base: RwSignal<Option<String>>,
    input: NodeRef<leptos::html::Input>,
}

impl Cap {
    /// 聚焦 / 点击进入捕获态（TS `start`：占位换成「按下组合键…」，挂 `.is-capturing`）。
    fn start(self) {
        if !self.capturing.get_untracked() {
            self.capturing.set(true);
        }
    }

    fn stop(self) {
        self.capturing.set(false);
    }

    fn blur(self) {
        if let Some(el) = self.input.try_get_untracked().flatten() {
            let _blurred = el.blur();
        }
    }

    /// `accel` 是否已被本应用另一行占用（宿主 `hotkey_plan` 的去重口径）。行表还没到时不判，交给宿主去重。
    fn clashes(self, accel: &str) -> bool {
        self.ctx.state.with_untracked(|st| {
            self.schema
                .with_untracked(|sc| match (st.as_deref(), sc.as_deref()) {
                    (Some(st), Some(sc)) => {
                        let others = other_values(&sc.rows, &st.settings, self.key);
                        clash_of(accel, &others).is_some()
                    }
                    _ => false,
                })
        })
    }

    /// 捕获态下的 keydown（TS `bindOneHotkeyInput`）。
    fn on_key(self, ev: &web_sys::KeyboardEvent) {
        if !self.capturing.get_untracked() {
            return;
        }
        ev.prevent_default();
        let (key, code) = (ev.key(), ev.code());
        let verdict = capture_keydown(&HotkeyKeydown {
            key: &key,
            code: &code,
            ctrl_key: ev.ctrl_key(),
            alt_key: ev.alt_key(),
            shift_key: ev.shift_key(),
            meta_key: ev.meta_key(),
        });
        match verdict {
            HotkeyCapture::Ignore => {}
            HotkeyCapture::Cancel => {
                self.stop();
                self.blur();
            }
            HotkeyCapture::Clear => {
                self.stop();
                // IR2-E-37：本来就没设置，没有什么可清，不弹确认
                if self.shown.get_untracked().trim().is_empty() {
                    self.blur();
                } else {
                    self.ask_clear();
                }
            }
            HotkeyCapture::Accel(accel) => {
                if self.clashes(&accel) {
                    // IR2-G-22：与本应用另一行重复——就地说「已被『X』使用」且不写入
                    self.dup.set(Some(accel));
                } else {
                    self.dup.set(None);
                    self.write(accel);
                }
                self.stop();
                self.blur();
            }
        }
    }

    /// 写本行：先乐观回显，失败撤回（帧里的值随后照旧回写）。
    fn write(self, accel: String) {
        if self.key.is_empty() {
            return;
        }
        self.opt_base
            .set(Some(self.value.try_get_untracked().unwrap_or_default()));
        self.opt.set(Some(accel.clone()));
        let (tr, key, opt) = (self.ctx.tr, self.key, self.opt);
        spawn_local(async move {
            if !write_hotkey(tr, key, accel).await {
                opt.set(None);
            }
        });
    }

    /// 清空前先确认（TS `confirmHotkeyClear`：清掉唯一的键盘通道前先问一句；取消则回到捕获框）。
    fn ask_clear(self) {
        if self.shown.get_untracked().trim().is_empty() {
            return;
        }
        let dict = self.ctx.tr.now();
        let label_key = self.schema.with_untracked(|sc| {
            sc.as_deref()
                .and_then(|sc| label_key_of(&sc.rows, self.key))
                .map(str::to_owned)
        });
        let action = match dict.text(action_label_key(self.key, label_key.as_deref())) {
            text if text.trim().is_empty() => dict.text("modal.hotkeyClear.actionOverlay"),
            text => text.trim().to_owned(),
        };
        let spec = ConfirmSpec {
            title: dict.text("modal.hotkeyClear.title"),
            body: dict.format("modal.hotkeyClear.bodyFor", &[("action", action.as_str())]),
            confirm_label: dict.text_or("modal.hotkeyClear.confirm", &dict.text("modal.confirm")),
            danger: true,
        };
        spawn_local(async move {
            if !confirm(spec).await {
                if let Some(el) = self.input.try_get_untracked().flatten() {
                    let _focused = el.focus();
                }
                return;
            }
            self.dup.set(None);
            self.write(String::new());
        });
    }
}

/// 热键行的控件（见模块头）。
///
/// - `row`：这一行的 schema（`control` 应是 `SettingControl::Hotkey`；`key` 是七个热键键之一）；
/// - `value`：本行当前值（帧里的设置，`row.key` 那一键）；
/// - `disabled`：依赖未开（通用行判出 `.dep.off` 的同一个结论）——捕获框与「清除」一起置灰（TS `syncDepDisabled`）。
///
/// 行表（其余热键行的键 / 标签）读 `SettingsCtx.schema`；宿主注册失败读帧里的 `hs`。
#[component]
pub(crate) fn HotkeyRow(
    row: SettingRowSchema,
    #[prop(into)] value: Signal<String>,
    #[prop(into)] disabled: Signal<bool>,
) -> impl IntoView {
    let ctx = use_app();
    let tr = ctx.tr;
    let schema = expect_context::<SettingsCtx>().schema;
    let key = static_key(row.key.as_deref().unwrap_or_default());
    let SettingRowSchema { id, control, .. } = row;
    let (clear_id, clear_label_key, placeholder_key) = match control {
        SettingControl::Hotkey {
            clear_id,
            clear_label_key,
            placeholder_key,
        } => (clear_id, clear_label_key, placeholder_key),
        _ => Default::default(),
    };

    let capturing = RwSignal::new(false);
    let dup = RwSignal::new(None::<String>);
    let opt = RwSignal::new(None::<String>);
    let opt_base = RwSignal::new(None::<String>);
    let input = NodeRef::<leptos::html::Input>::new();
    let shown = Memo::new(move |_| {
        let (text, stale) =
            opt_base.with(|base| shown_value(value.get(), opt.get(), base.as_deref()));
        if stale {
            // 不通知：本 Memo 刚以帧为准算完，撤掉的乐观值不会再被读到
            opt.try_update_untracked(|o| *o = None);
            opt_base.try_update_untracked(|b| *b = None);
        }
        text
    });
    let cap = Cap {
        ctx,
        schema,
        key,
        value,
        shown,
        capturing,
        dup,
        opt,
        opt_base,
        input,
    };

    // 行内错误（TS `syncHotkeyUi` 每轮渲染重判）：宿主失败优先；本页被拒的组合按各行当前值重判，冲突已不在就删记录
    let err = Memo::new(move |_| {
        let rejected = dup.get();
        ctx.state.with(|st| {
            let Some(st) = st.as_deref() else {
                return String::new();
            };
            schema.with(|sc| {
                let rows = sc.as_deref().map_or(&[][..], |sc| sc.rows.as_slice());
                let clash = rejected.as_deref().and_then(|r| {
                    clash_of(r, &other_values(rows, &st.settings, key)).map(|(k, v)| (r, k, v))
                });
                if rejected.is_some() && clash.is_none() {
                    // 不通知：这条记录只供下一轮重判，删掉不改变本轮结论
                    dup.try_update_untracked(|d| *d = None);
                }
                error_text(tr, rows, host_failure(&st.hs, key), clash)
            })
        })
    });
    Effect::new(move |_| {
        let text = err.get();
        if let Some(el) = input.get() {
            set_row_error(&el, &text);
        }
    });

    let ph_key = placeholder_key.clone();
    let placeholder = move || {
        if capturing.get() {
            t_or(
                tr,
                "settings.hotkeyCapture",
                "Press a key combination…".to_owned(),
            )
        } else {
            tr.get(&ph_key)
        }
    };
    let clear_key = clear_label_key.clone();
    let clear_text = move || tr.get(&clear_key);
    let clear_off = move || shown.with(|v| clear_disabled(disabled.get(), v));
    let input_id = id.clone();

    view! {
        <input
            type="text"
            id=input_id
            data-setting=key
            spellcheck="false"
            readonly=true
            data-i18n-placeholder=placeholder_key
            placeholder=placeholder
            data-hotkey-capture=""
            class:is-capturing=move || capturing.get()
            class:is-invalid=move || err.with(|e| !e.is_empty())
            disabled=move || disabled.get()
            prop:value=move || shown.get()
            node_ref=input
            on:focus=move |_| cap.start()
            on:click=move |_| cap.start()
            on:blur=move |_| cap.stop()
            on:keydown=move |ev: web_sys::KeyboardEvent| cap.on_key(&ev)
        />
        <button
            type="button"
            class="btn ghost"
            id=clear_id
            data-hotkey-clear=id
            disabled=clear_off
            on:click=move |_| cap.ask_clear()
        >
            {icon("i-close", "ic")}
            <span data-i18n=clear_label_key>{clear_text}</span>
        </button>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::types::HotkeyRegisterFailure;

    use super::*;
    use crate::i18n::I18n;

    fn tr_with(pairs: &[(&str, &str)]) -> Tr {
        let tr = Tr::default();
        let dict: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    fn hotkey_row(id: &str, key: &str, label_key: &str) -> SettingRowSchema {
        SettingRowSchema {
            id: id.to_owned(),
            key: Some(key.to_owned()),
            label_key: Some(label_key.to_owned()),
            control: SettingControl::Hotkey {
                clear_id: format!("btn-{id}-clear"),
                clear_label_key: "settings.hotkeyClear".to_owned(),
                placeholder_key: "settings.hotkeyUnset".to_owned(),
            },
            ..SettingRowSchema::default()
        }
    }

    /// 宿主表的三行热键 + 一行开关（开关行不参与判重）。
    fn rows() -> Vec<SettingRowSchema> {
        vec![
            SettingRowSchema {
                id: "set-clickthrough".to_owned(),
                key: Some("clickThrough".to_owned()),
                label_key: Some("settings.clickThrough".to_owned()),
                ..SettingRowSchema::default()
            },
            hotkey_row("set-hotkey", TOGGLE_OVERLAY, "settings.hotkey"),
            hotkey_row("set-hotkey-lock", "hotkeyToggleLock", "settings.hotkeyLock"),
            hotkey_row(
                "set-hotkey-next-deck",
                "hotkeyNextDeck",
                "settings.hotkeyNextDeck",
            ),
        ]
    }

    /// 七个键逐个对上 `AppSettings` 的线上字段名（`hotkey_value` 手写的 match 不许漂）；别的键不认。
    #[test]
    fn hotkey_keys_read_the_settings_fields_by_wire_name() {
        let s = AppSettings {
            hotkey_panel_bg: "Ctrl+B".to_owned(),
            ..AppSettings::default()
        };
        let wire = serde_json::to_value(&s).unwrap();
        for key in HOTKEY_KEYS {
            assert_eq!(hotkey_value(&s, key), wire[key].as_str(), "{key}");
            assert_eq!(static_key(key), key);
        }
        assert_eq!(hotkey_value(&s, "hotkeyPanelBg"), Some("Ctrl+B"));
        assert_eq!(hotkey_value(&s, "clickThrough"), None);
        assert_eq!(static_key("clickThrough"), "");
    }

    /// 判重的「其余各行」：只取热键行、跳过本行、页面顺序；判重按 global-hotkey 解析口径（`Ctrl+Return` ≡ `Ctrl+Enter`，
    /// IR2-J-12），点名的是第一行。
    #[test]
    fn clash_names_the_first_other_row_with_the_same_combo() {
        let rows = rows();
        let s = AppSettings {
            hotkey_toggle_lock: "Ctrl+Enter".to_owned(),
            hotkey_next_deck: "Ctrl+Return".to_owned(),
            ..AppSettings::default()
        };
        let others = other_values(&rows, &s, "hotkeyNextDeck");
        assert_eq!(
            others,
            [
                (TOGGLE_OVERLAY, "Alt+H"),
                ("hotkeyToggleLock", "Ctrl+Enter")
            ]
        );
        assert_eq!(
            clash_of("Ctrl+Return", &others),
            Some(("hotkeyToggleLock", "Ctrl+Enter"))
        );
        assert_eq!(clash_of("alt+h", &others), Some((TOGGLE_OVERLAY, "Alt+H")));
        assert_eq!(clash_of("Ctrl+Alt+H", &others), None);
        // 空值的行不算占用
        let others = other_values(&rows, &s, TOGGLE_OVERLAY);
        assert_eq!(clash_of("", &others), None);
    }

    /// TS `hotkeyFailuresOf`：新列表非空时只看列表；否则旧字段只记在整层开关那一行；`duplicate` 带上先占用的键。
    #[test]
    fn host_failure_reads_the_list_then_the_legacy_field() {
        let hs = HsVM {
            hotkey_register_error: Some("Alt+H".to_owned()),
            ..HsVM::default()
        };
        assert_eq!(host_failure(&hs, TOGGLE_OVERLAY), Some(("Alt+H", None)));
        assert_eq!(host_failure(&hs, "hotkeyToggleLock"), None);
        let hs = HsVM {
            hotkey_register_error: Some("Alt+H".to_owned()),
            hotkey_register_failures: Some(vec![
                HotkeyRegisterFailure {
                    key: "hotkeyToggleLock".to_owned(),
                    accel: "Ctrl+L".to_owned(),
                    ..HotkeyRegisterFailure::default()
                },
                HotkeyRegisterFailure {
                    key: "hotkeyNextDeck".to_owned(),
                    accel: "Ctrl+L".to_owned(),
                    reason: Some(HotkeyFailureReason::Duplicate),
                    conflicts_with: Some("hotkeyToggleLock".to_owned()),
                },
            ]),
            ..HsVM::default()
        };
        assert_eq!(
            host_failure(&hs, TOGGLE_OVERLAY),
            None,
            "列表非空时旧字段不算"
        );
        assert_eq!(
            host_failure(&hs, "hotkeyToggleLock"),
            Some(("Ctrl+L", None))
        );
        assert_eq!(
            host_failure(&hs, "hotkeyNextDeck"),
            Some(("Ctrl+L", Some("hotkeyToggleLock")))
        );
        let empty = HsVM {
            hotkey_register_error: Some(String::new()),
            hotkey_register_failures: Some(Vec::new()),
            ..HsVM::default()
        };
        assert_eq!(host_failure(&empty, TOGGLE_OVERLAY), None);
    }

    /// statusHostIssuesDom「IR-E-08 / IR2-J-12」+ r8 的判重提示：宿主失败优先；重复点名那一行的标签（没有标签退回
    /// 它的值 / 认不出的键原样）；都没有为空串。
    #[test]
    fn row_error_text_prefers_the_host_then_the_local_duplicate() {
        let tr = tr_with(&[
            ("settings.hotkeyLock", "锁定 / 解锁鼠标穿透"),
            (
                "settings.hotkeyDuplicate",
                "{accel} 已被「{name}」使用，请换一个组合",
            ),
            ("status.hotkeyRegisterFailed", "热键 {accel} 注册失败"),
        ]);
        let rows = rows();
        assert_eq!(error_text(tr, &rows, None, None), "");
        assert_eq!(
            error_text(
                tr,
                &rows,
                Some(("Alt+H", None)),
                Some(("Ctrl+L", "hotkeyToggleLock", "Ctrl+L"))
            ),
            "热键 Alt+H 注册失败"
        );
        assert_eq!(
            error_text(tr, &rows, Some(("Ctrl+L", Some("hotkeyToggleLock"))), None),
            "Ctrl+L 已被「锁定 / 解锁鼠标穿透」使用，请换一个组合"
        );
        assert_eq!(
            error_text(tr, &rows, Some(("Ctrl+L", Some("hotkeyMystery"))), None),
            "Ctrl+L 已被「hotkeyMystery」使用，请换一个组合"
        );
        assert_eq!(
            error_text(
                tr,
                &rows,
                None,
                Some(("Ctrl+L", "hotkeyToggleLock", "Ctrl+L"))
            ),
            "Ctrl+L 已被「锁定 / 解锁鼠标穿透」使用，请换一个组合"
        );
        assert_eq!(
            error_text(tr, &rows, None, Some(("F9", "hotkeyMystery", "F9"))),
            "F9 已被「F9」使用，请换一个组合"
        );
    }

    /// 乐观回显：帧里的值还是写入那一刻的值时显示刚录的组合；帧变了（回流 / 别处改写）以帧为准并撤掉乐观值。
    #[test]
    fn optimistic_value_holds_until_the_frame_moves() {
        assert_eq!(
            shown_value("Alt+H".into(), None, None),
            ("Alt+H".to_owned(), false)
        );
        assert_eq!(
            shown_value("Alt+H".into(), Some("Ctrl+K".into()), Some("Alt+H")),
            ("Ctrl+K".to_owned(), false)
        );
        assert_eq!(
            shown_value("Ctrl+K".into(), Some("Ctrl+K".into()), Some("Alt+H")),
            ("Ctrl+K".to_owned(), true)
        );
        assert_eq!(
            shown_value("F2".into(), Some("Ctrl+K".into()), Some("Alt+H")),
            ("F2".to_owned(), true)
        );
    }

    /// IR2-E-37：没设置的行「清除」不可点；依赖未开时也不可点。IR2-G-07：确认框里整层开关单给一句动作名，其余用行标签。
    #[test]
    fn clear_button_and_confirm_wording() {
        assert!(clear_disabled(false, "  "));
        assert!(clear_disabled(true, "Alt+H"));
        assert!(!clear_disabled(false, "Alt+H"));
        assert_eq!(
            action_label_key(TOGGLE_OVERLAY, Some("settings.hotkey")),
            "modal.hotkeyClear.actionOverlay"
        );
        assert_eq!(
            action_label_key("hotkeyNextDeck", Some("settings.hotkeyNextDeck")),
            "settings.hotkeyNextDeck"
        );
        assert_eq!(
            action_label_key("hotkeyNextDeck", None),
            "modal.hotkeyClear.actionOverlay"
        );
    }
}
