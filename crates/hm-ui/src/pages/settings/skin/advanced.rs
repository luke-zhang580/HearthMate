//! 高级层 JSON 折叠 `details#skin-advanced-fold` 与底部「全部重置外观 / 另存为预设」（TS `validateAdvanced` / `effectiveSkin` /
//! `saveCurrentAsPreset` / `resetAppearance` 与 `bindAppearanceEvents` 的高级层段；index.html 3416–3462 行）。
//!
//! - 编辑框**失焦校验，通过才落盘**（§7.2 / §7.8「应用失败不落盘」）；「校验」只校验；「格式化」走 JS 的
//!   `JSON.parse` / `JSON.stringify(…, null, 2)`（报错原文进 `skin.issue.jsonParse`，与 TS 同字）；「生成」= 简单层派生的
//!   完整皮肤；「清空」= `{}`。校验与 JSON 求值通过只读草稿 IPC，使用宿主写入闸的同一份引擎。
//! - 导入（`skin-import`）回包的读法照 r10-accept-fix4 §1 末尾：形状不对 `badData` 弹笼统提示；宿主闸不收（`issues`）时原文
//!   照填、本地校验列原因、不落盘；本地放行而宿主不收（引擎漂移）以宿主原因为准。
//! - 九个按钮由 [`button`] 一个函数出（W-1），点击挂在两个 `.btn-row` 上按 id 分派（W-2）。

use hm_contract::ipc::{IpcErrorCode, IpcReply};
use hm_contract::prev_settings::PREV_SETTINGS_SNAPSHOT_KEY;
use hm_contract::skin::{SkinIssue, SkinIssueCode, SkinIssueParam, SkinSettings};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{Map, Value};
use wasm_bindgen::JsCast;

use super::{
    closest, current_sig, document, evaluate_current, evaluation, event_element, forget_live,
    install_live_notes, issue_text, js_pretty, msg_text, note_host_issues, notes_of, payload_args,
    prompt_name, reload_presets, reply_data, report_skin_refusal, select_user_preset, set_notes,
    show_msg, skin_json_text, skin_settings_map, skin_snapshot, sto, with_busy, with_settings,
    MsgText, SettingsCtx, Tone,
};
use crate::bridge;
use crate::feedback::{confirm, toast, ConfirmSpec, ToastKind};
use crate::i18n::Tr;
use crate::pages::icon;

thread_local! { static EDITOR_REQUEST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }

const EDITOR_ID: &str = "set-skin-json";
const IMPORT: &str = "skin-import";
const EXPORT: &str = "skin-export";
const SAVE_PRESET: &str = "skin-preset-save";

pub(super) fn advanced(env: SettingsCtx) -> impl IntoView {
    let tr = env.app.tr;
    install_live_notes(env);
    install_editor_sync(env);
    let on_click = move |ev: web_sys::MouseEvent| on_button(env, &ev);
    let msg_class = move || {
        sto(|s| {
            s.msg.with(|m| match m {
                Some(m) => format!("form-msg {}", m.tone.as_str()),
                None => "form-msg".to_owned(),
            })
        })
    };
    let msg_body = move || {
        let dict = tr.tracked();
        let shown = sto(|s| {
            s.msg
                .with(|m| m.as_ref().map(|m| (m.tone, msg_text(&dict, &m.text))))
        });
        shown.map(|(tone, text)| view! { {icon(tone.icon(), "ic")} {text} })
    };
    let notes = move || {
        let dict = tr.tracked();
        let rows: Vec<(Tone, String)> = sto(|s| {
            s.notes.with(|list| {
                list.iter()
                    .map(|n| (n.tone, issue_text(&dict, &n.issue)))
                    .collect()
            })
        });
        rows.into_iter()
            .map(|(tone, text)| note(tone, text).into_any())
            .collect_view()
    };
    view! {
        <details class="fold" id="skin-advanced-fold">
            <summary id="skin-advanced-summary" data-i18n="skin.advanced">
                {tr.t("skin.advanced")}
            </summary>
            <textarea
                id=EDITOR_ID
                aria-labelledby="skin-advanced-summary"
                data-setting="skinAdvancedJson"
                rows="10"
                spellcheck="false"
                on:blur=move |_| {
                    spawn_local(async move { validate_advanced(env, true).await; });
                }
            ></textarea>
            <div class="btn-row" on:click=on_click>
                {button(tr, "btn-skin-validate", "btn secondary", "i-ok", "skin.validate")}
                {button(tr, "btn-skin-format", "btn secondary", "i-json", "skin.format")}
                {button(tr, "btn-skin-import", "btn secondary", "i-upload", "skin.import")}
                {button(tr, "btn-skin-export", "btn secondary", "i-download", "skin.export")}
                {button(tr, "btn-skin-generate", "btn secondary", "i-sparkle", "skin.generate")}
                {button(tr, "btn-skin-clear", "btn ghost", "i-trash", "skin.clear")}
            </div>
            <p id="skin-msg" class=msg_class>
                {msg_body}
            </p>
            <div id="skin-warn-host">{notes}</div>
        </details>
        <div class="btn-row" on:click=on_click>
            {button(tr, "btn-skin-reset-all", "btn ghost", "i-reset", "skin.resetAll")}
            {button(tr, "btn-skin-save-preset", "btn secondary", "i-star-f", "skin.saveAsPreset")}
        </div>
    }
}

/// `button.btn > svg.ic + span[data-i18n]`（index.html 同款）；loading 态只有导入 / 导出会进（[`super::with_busy`]）。
fn button(
    tr: Tr,
    id: &'static str,
    class: &'static str,
    icon_name: &'static str,
    key: &'static str,
) -> impl IntoView {
    let busy = move || sto(|s| s.busy.with(|b| *b == Some(id)));
    view! {
        <button type="button" id=id class=class class:is-loading=busy disabled=busy>
            {icon(icon_name, "ic")}
            <span data-i18n=key>{tr.t(key)}</span>
        </button>
    }
}

/// 一行原因（TS `renderSkinNotes`：`p.note.err|warn` + 实心图标 + 文本）。
fn note(tone: Tone, text: String) -> impl IntoView {
    let class = if tone == Tone::Err {
        "note err"
    } else {
        "note warn"
    };
    view! { <p class=class>{icon(tone.icon(), "ic")} {text}</p> }
}

/// 两个 `.btn-row` 的点击（W-2，按按钮 id 分派；disabled 的按钮不派发 click）。
fn on_button(env: SettingsCtx, ev: &web_sys::MouseEvent) {
    let Some(button) = event_element(ev).and_then(|el| closest(&el, "button")) else {
        return;
    };
    match button.id().as_str() {
        "btn-skin-validate" => {
            spawn_local(async move {
                validate_advanced(env, false).await;
            });
        }
        "btn-skin-format" => format_editor(env),
        "btn-skin-import" => spawn_local(import(env)),
        "btn-skin-export" => spawn_local(export(env)),
        "btn-skin-generate" => spawn_local(generate(env)),
        "btn-skin-clear" => {
            if let Some(ta) = editor() {
                ta.set_value("{}");
            }
            spawn_local(async move {
                validate_advanced(env, true).await;
            });
        }
        "btn-skin-reset-all" => spawn_local(reset_appearance(env)),
        "btn-skin-save-preset" => spawn_local(save_as_preset(env)),
        _ => {}
    }
}

/* ───────────────────────── 编辑框 ───────────────────────── */

fn editor() -> Option<web_sys::HtmlTextAreaElement> {
    document()?.get_element_by_id(EDITOR_ID)?.dyn_into().ok()
}

/// TS `advancedText`：编辑框的当前文本；编辑框不在时取落盘值。
fn advanced_text(env: SettingsCtx) -> String {
    editor()
        .map(|ta| ta.value())
        .or_else(|| with_settings(env, |s, _| s.skin_advanced_json.clone()))
        .unwrap_or_else(|| "{}".to_owned())
}

/// 编辑框回填（TS `syncAppearanceUi`：编辑框持焦时不动；空串显示 `{}`）。按 core 包的 `SettingsCtx::settings`（落盘 ⊕ 待确认层）
/// 取值：这一键写回在途时它就是刚提交的文本（TS「`settingWrites.pending.has('skinAdvancedJson')` 时不动」的等价物），写回落定后
/// 回到落盘值——宿主闸摘掉了这一键时编辑框回到旧值、原因行留着（同 TS 写完后的那轮 render）。
fn install_editor_sync(env: SettingsCtx) {
    let shown = Memo::new(move |_| {
        env.settings.with(|m| {
            m.get("skinAdvancedJson")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
    });
    Effect::new(move |_| {
        let Some(text) = shown.get() else {
            return;
        };
        let Some(ta) = editor() else {
            return;
        };
        let focused = document()
            .and_then(|d| d.active_element())
            .is_some_and(|el| el.id() == EDITOR_ID);
        if !focused {
            ta.set_value(if text.is_empty() { "{}" } else { text.as_str() });
        }
    });
}

/// 校验高级层文本（TS `validateAdvanced`）；`save` 时只有通过才落盘并即时预览（§7.8「应用失败不落盘」）。
/// fallback 是当前简单层（`auto` 基底按系统偏好落档）。返回是否通过。
async fn validate_advanced(env: SettingsCtx, save: bool) -> bool {
    let text = advanced_text(env);
    let source = editor();
    let Some(before) = current_sig(env) else {
        return false;
    };
    let mut sig = before.clone();
    sig.ss.skin_advanced_json.clone_from(&text);
    let page = evaluation::page();
    let generation = EDITOR_REQUEST.get() + 1;
    EDITOR_REQUEST.set(generation);
    let Some(res) = evaluation::evaluate(&sig).await else {
        if evaluation::page_current(page) && EDITOR_REQUEST.get() == generation {
            show_msg(Tone::Err, MsgText::Invalid);
        }
        return false;
    };
    if !evaluation::page_current(page)
        || EDITOR_REQUEST.get() != generation
        || current_sig(env).as_ref() != Some(&before)
        || editor() != source
        || advanced_text(env) != text
    {
        return false;
    }
    if !res.valid {
        let first = res
            .errors
            .first()
            .map_or(MsgText::Invalid, |e| MsgText::Issue(e.clone()));
        show_msg(Tone::Err, first);
        set_notes(notes_of(&res.errors, &[]));
        return false;
    }
    if res.warnings.is_empty() {
        // 带计数的键走复数（IR-H2-10：英文「Valid · 1 tokens overridden」）
        show_msg(Tone::Ok, MsgText::OkCount(res.token_count));
    } else {
        show_msg(Tone::Warn, MsgText::WarnCount(res.warnings.len()));
    }
    set_notes(notes_of(&[], &res.warnings));
    if save {
        let mut patch = Map::new();
        patch.insert("skinAdvancedJson".to_owned(), Value::from(text));
        super::super::actions::write_skin(env, patch);
    }
    true
}

/// 「格式化」（TS `btn-skin-format`）：`JSON.stringify(JSON.parse(text.trim() || '{}'), null, 2)` 后只校验；解析失败列
/// `skin.issue.jsonParse`（`why` 是 JS 报错原文）。
fn format_editor(env: SettingsCtx) {
    let Some(ta) = editor() else {
        return;
    };
    let trimmed = String::from(js_sys::JsString::from(ta.value()).trim());
    let text = if trimmed.is_empty() {
        "{}"
    } else {
        trimmed.as_str()
    };
    match js_pretty(text) {
        Ok(pretty) => {
            ta.set_value(&pretty);
            spawn_local(async move {
                validate_advanced(env, false).await;
            });
        }
        Err(why) => {
            let issue = SkinIssue {
                code: SkinIssueCode::JsonParse,
                params: vec![("why", SkinIssueParam::Text(why))],
            };
            show_msg(Tone::Err, MsgText::Issue(issue.to_vm()));
        }
    }
}

/// 「从当前设置生成」（TS `btn-skin-generate`）：简单层派生的完整皮肤填进编辑框并落盘。
async fn generate(env: SettingsCtx) {
    let Some(ta) = editor() else {
        return;
    };
    let before = ta.value();
    let Some((_, _, reply)) = evaluate_current(env).await else {
        return;
    };
    if editor().as_ref() != Some(&ta) || ta.value() != before {
        return;
    }
    ta.set_value(&skin_json_text(&reply.simple_json));
    validate_advanced(env, true).await;
}

/* ───────────────────────── 导入 / 导出 ───────────────────────── */

/// 「导入文件…」（TS `btn-skin-import` + R10-X1）。
async fn import(env: SettingsCtx) {
    let source = editor();
    let before = advanced_text(env);
    let generation = evaluation::begin_action();
    let res = with_busy("btn-skin-import", async {
        bridge::call(IMPORT, Value::Object(Map::new()))
            .await
            .and_then(|v| bridge::decode_ipc_reply_with(IMPORT, &v, crate::tree_de::skin_import))
    })
    .await;
    if !evaluation::action_current(generation) || editor() != source || advanced_text(env) != before
    {
        return;
    }
    let d = env.app.tr.now();
    let reply = match res {
        Ok(IpcReply::Data(reply)) => reply,
        Ok(IpcReply::Failed(failed)) => {
            report_skin_refusal(IMPORT, failed.error.as_deref());
            // `badData` 是文件形状不对（扩展名 / 超长 / 不是 JSON / 顶层不是对象），`cancel` 静默，其余是读文件失败
            const BAD_DATA: &str = IpcErrorCode::BadData.as_str();
            match failed.error.as_deref() {
                Some("cancel") => {}
                Some(BAD_DATA) => toast(ToastKind::Err, d.text("skin.err.importBadData")),
                _ => toast(ToastKind::Err, d.text("skin.err.import")),
            }
            return;
        }
        Err(err) => {
            bridge::report_error(IMPORT, &err);
            toast(ToastKind::Err, d.text("skin.err.import"));
            return;
        }
    };
    if let Some(ta) = editor() {
        ta.set_value(&reply.json);
    }
    // 宿主闸不收（`issues` 非空）：原文照填、不落盘、不弹「已导入」；原因行由本地校验给（按当前简单层的基底），本地放行
    // 而宿主不收（两侧引擎漂移）时以宿主为准——落盘了也会被宿主闸摘掉
    let host_issues = reply.issues.unwrap_or_default();
    if !host_issues.is_empty() {
        if validate_advanced(env, false).await {
            note_host_issues(&host_issues);
        }
        return;
    }
    if validate_advanced(env, true).await {
        toast(ToastKind::Ok, d.text_or("toast.imported", "Imported"));
    }
}

/// `skin-export` 的载荷（`{ name, json }`）。
struct ExportBody {
    name: String,
    json: String,
}

/// `skin-export` 的具名参数 `{ payload: { name, json } }`。
fn export_args(body: ExportBody) -> Value {
    let mut payload = Map::new();
    payload.insert("name".to_owned(), Value::String(body.name));
    payload.insert("json".to_owned(), Value::String(body.json));
    payload_args(payload)
}

/// 高级文本的 blur 校验可以仍在等待宿主；导出/另存直接求值这份文本，不读取上一次落盘 JSON。
async fn effective_draft(
    env: SettingsCtx,
) -> Option<(
    (u64, u64),
    super::LiveSig,
    std::sync::Arc<hm_contract::ipc::SkinDraftReply>,
)> {
    let source = editor();
    let text = advanced_text(env);
    let mut sig = current_sig(env)?;
    sig.ss.skin_advanced_json.clone_from(&text);
    let action = evaluation::begin_action();
    let reply = evaluation::evaluate(&sig).await?;
    let mut latest = current_sig(env)?;
    latest.ss.skin_advanced_json.clone_from(&text);
    (evaluation::action_current(action)
        && latest == sig
        && editor() == source
        && advanced_text(env) == text)
        .then_some((action, sig, reply))
}

/// 「导出 JSON」（TS `btn-skin-export`）：导出当前生效的完整皮肤（简单层 + 通过校验的高级层，TS `effectiveSkin`）。
async fn export(env: SettingsCtx) {
    let Some((_, sig, reply)) = effective_draft(env).await else {
        return;
    };
    let body = ExportBody {
        name: if reply.name.is_empty() {
            sig.ss.skin_preset
        } else {
            reply.name.clone()
        },
        json: skin_json_text(&reply.json),
    };
    let res = with_busy("btn-skin-export", async {
        bridge::call(EXPORT, export_args(body))
            .await
            .and_then(|v| bridge::decode_reply_with(EXPORT, &v, crate::tree_de::saved_path))
    })
    .await;
    let d = env.app.tr.now();
    match res {
        Ok(reply) if reply.ok => toast(ToastKind::Ok, d.text_or("toast.exported", "Exported")),
        Ok(reply) if reply.error.as_deref() == Some("cancel") => {}
        Ok(reply) => {
            report_skin_refusal(EXPORT, reply.error.as_deref());
            toast(ToastKind::Err, d.text("skin.err.export"));
        }
        Err(err) => {
            bridge::report_error(EXPORT, &err);
            toast(ToastKind::Err, d.text("skin.err.export"));
        }
    }
}

/* ───────────────────────── 底部两个动作 ───────────────────────── */

/// 「全部重置外观」（TS `resetAppearance`）：破坏性 → 确认框（danger，正文说明可从画廊撤回）；12 个 `skin*` 键回出厂值，
/// 重置前写皮肤快照（画廊「恢复上一个」能撤回）；清掉注入痕迹后按出厂值即时预览。写回失败扳回宿主那一套。
async fn reset_appearance(env: SettingsCtx) {
    let tr = env.app.tr;
    let d = tr.now();
    let confirmed = confirm(ConfirmSpec {
        title: d.text_or("skin.resetAll", "Reset appearance"),
        body: d.text_or(
            "modal.resetAppearance.body",
            "Appearance goes back to defaults. You can undo it from the gallery below.",
        ),
        confirm_label: d.text_or("modal.resetAppearance.confirm", "Reset"),
        danger: true,
    })
    .await;
    if !confirmed {
        return;
    }
    let defaults = SkinSettings::default();
    let mut patch = skin_settings_map(&defaults);
    with_settings(env, |s, _| {
        patch.insert(
            PREV_SETTINGS_SNAPSHOT_KEY.to_owned(),
            Value::from(skin_snapshot(&d, s)),
        );
    });
    crate::skin::clear();
    forget_live();
    super::super::actions::write_skin(env, patch);
}

/// `skin-preset-save` 的载荷 `{ id?, name, json, image }`（选中的是用户槽时带 `id` 覆盖该槽，否则不带、新建）。
fn save_body(id: Option<&str>, name: &str, json: &str, image: &str) -> Map<String, Value> {
    let mut body = Map::new();
    if let Some(id) = id {
        body.insert("id".to_owned(), Value::from(id));
    }
    body.insert("name".to_owned(), Value::from(name));
    body.insert("json".to_owned(), Value::from(json));
    body.insert("image".to_owned(), Value::from(image));
    body
}

/// 「另存为预设」（TS `saveCurrentAsPreset`）：当前选中用户槽时覆盖该槽，否则新建；存前用同一份引擎再校验一遍；存成后重拉
/// 列表并选中它。
async fn save_as_preset(env: SettingsCtx) {
    let tr = env.app.tr;
    let d = tr.now();
    let Some((generation, sig, reply)) = effective_draft(env).await else {
        return;
    };
    let selected_id = sig
        .ss
        .skin_preset
        .strip_prefix("custom:")
        .map(str::to_owned);
    let selected = selected_id.and_then(|id| {
        sto(|s| {
            s.presets
                .with_untracked(|list| list.iter().find(|p| p.id == id).cloned())
        })
    });
    let suggested = selected
        .as_ref()
        .map_or_else(|| reply.name.clone(), |p| p.name.clone());
    let Some(name) = prompt_name(&d.text_or("skin.presetName", "Preset name"), &suggested).await
    else {
        return;
    };
    let mut latest = current_sig(env);
    if let Some(latest) = &mut latest {
        latest.ss.skin_advanced_json = advanced_text(env);
    }
    if name.is_empty() || !evaluation::action_current(generation) || latest.as_ref() != Some(&sig) {
        return;
    }
    let json = skin_json_text(&reply.json);
    let body = save_body(
        selected.as_ref().map(|p| p.id.as_str()),
        &name,
        &json,
        &sig.ss.skin_bg_image,
    );
    let res = bridge::call(SAVE_PRESET, payload_args(body))
        .await
        .and_then(|v| {
            bridge::decode_ipc_reply_with(SAVE_PRESET, &v, crate::tree_de::skin_selection)
        });
    if !evaluation::action_current(generation) {
        return;
    }
    let Some(reply) = reply_data(SAVE_PRESET, res) else {
        toast(ToastKind::Err, d.text("skin.err.presetSave"));
        return;
    };
    reload_presets(tr).await;
    if evaluation::action_current(generation) {
        select_user_preset(env, reply.preset.id).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Serialize)]
    struct Payload<T> {
        payload: T,
    }

    /// 导出 / 另存为预设的具名参数与此前 `Payload<ExportBody>` / `Payload<SaveBody>`（`id` 缺省不写）的序列化逐字节相同。
    #[test]
    fn export_and_save_args_match_the_former_structs() {
        #[derive(serde::Serialize)]
        struct ExportBody<'a> {
            name: &'a str,
            json: &'a str,
        }
        #[derive(serde::Serialize)]
        struct SaveBody<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            id: Option<&'a str>,
            name: &'a str,
            json: &'a str,
            image: &'a str,
        }
        let text = |v: &Value| serde_json::to_string(v).expect("序列化");
        let exported = export_args(super::ExportBody {
            name: "炭金".to_owned(),
            json: "{\"v\":1}".to_owned(),
        });
        assert_eq!(
            text(&exported),
            serde_json::to_string(&Payload {
                payload: ExportBody {
                    name: "炭金",
                    json: "{\"v\":1}",
                },
            })
            .expect("序列化")
        );
        for id in [None, Some("custom-1")] {
            let saved = payload_args(save_body(id, "n", "{}", "asset:bg.png"));
            let former = Payload {
                payload: SaveBody {
                    id,
                    name: "n",
                    json: "{}",
                    image: "asset:bg.png",
                },
            };
            assert_eq!(
                text(&saved),
                serde_json::to_string(&former).expect("序列化"),
                "{id:?}"
            );
        }
    }
}
