//! 预设画廊 `#skin-presets`（TS `renderPresetGallery` / `cardShell` / `paintThumb` / `presetPatch` / `applyPreset`，用户预设的
//! 选 / 改名 / 删，首位「恢复上一个」）。
//!
//! - 卡片只由 [`card`] 一个函数出（W-1），列表行先 `.into_any()`（W-0）；点击挂在画廊容器上，按 `data-role` /
//!   `data-preset` / 用户槽按钮的类分派（W-2，DOM 与 TS 相同、不加额外属性）。
//! - 重建时机照 TS 签名 `lang|custom|userSig|loaded|prevSettingsSnapshot`：语言随取词订阅、用户预设表随底账订阅，帧里只看
//!   「选中的用户槽」与快照槽位两项；其余设置（缩略图里的「恢复上一个」/ 当前用户槽）在重建时不订阅地读，与 TS 同口径。
//! - 选中态与「恢复上一个」可用态是每张卡上的细粒度闭包（TS 每轮 render 现切、不重建；节点不换，键盘焦点不丢）。
//! - 缩略图纯 CSS 变量（§7.1-1）：8 个自定义属性经 CSSOM 写（`style=("--x", v)`；CSP `style-src 'self'` 不放行内联
//!   `style` 属性），几何在 main.css 的 `.skin-thumb-*`。

use std::cell::RefCell;
use std::sync::Arc;

use hm_contract::ipc::{IpcResult, SkinPresetRenameReply, UserSkinPreset};
use hm_contract::prev_settings::{
    has_snapshot, read_snapshot, restore_patch, SettingsSnapshotKind, PREV_SETTINGS_SNAPSHOT_KEY,
};
use hm_contract::skin::{
    class_color, default_skin, derive_simple, preset_skin, resolve_color, resolve_skin, SkinJson,
    SkinSettings, PRESET_IDS,
};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{Map, Value};

use super::super::counters::settled_memo;
use super::super::dom::hl_owned;
use super::super::SettingsMap;
use super::{
    apply_live, closest, event_element, id_args, patch_skin, payload_args, prompt_name,
    reload_presets, reply_data, report_skin_refusal, select_user_preset, skin_snapshot, sto,
    with_settings, LiveSig, SettingsCtx, SKIN_KEYS,
};
use crate::app::MainState;
use crate::bridge;
use crate::feedback::{confirm, toast, ConfirmSpec, ToastKind};
use crate::i18n::{I18n, Tr};
use crate::pages::{icon, wire};

thread_local! {
    /// 上次滚进画廊可视区的预设（TS `lastRevealedPreset`，IR2-E-33）
    static REVEALED: RefCell<String> = const { RefCell::new(String::new()) };
}

/// `custom:<id>` → `<id>`；不是用户槽时空串（TS `renderPresetGallery` 的 `custom`）。
fn custom_id(preset: &str) -> &str {
    preset.strip_prefix("custom:").unwrap_or("")
}

/// 皮肤快照里的键算不算现行设置键（TS `hasSnapshot` 的 `key in s`）：皮肤类快照只由 `snapshotOf(s, SKIN_KEYS, 'skin')`
/// 写过 12 个 `skin*` 键，按这张表判即可，不必为此把整份设置序列化一遍。
fn is_skin_key(key: &str) -> bool {
    SKIN_KEYS.contains(&key)
}

/// 每张卡共用的两个细粒度标记。
#[derive(Clone, Copy)]
struct Marks {
    /// 当前 `skinPreset`（`.skin-card.selected`）
    selected: Memo<String>,
    /// 皮肤快照可恢复（「恢复上一个」可用）
    restore_on: Memo<bool>,
    /// 设置页搜索词：卡片的 `.name` / `.desc` 是 TS `highlightUnit` 会画的槽（`.skin-presets` 单元，LOG-r12 §6.2 ④）
    query: RwSignal<String>,
}

pub(super) fn gallery(env: SettingsCtx) -> impl IntoView {
    let tr = env.app.tr;
    let (slot, selected, restore_on) = settled_marks(env.frame, env.app.state);
    let marks = Marks {
        selected,
        restore_on,
        query: env.query,
    };
    let cards = move || {
        crate::state::track_value(&slot);
        let dict = tr.tracked();
        let users = sto(|s| s.presets.get());
        build_cards(env, &dict, &users, marks)
    };
    // IR2-E-33：选中项滚进画廊可视区（选中项变了、或画廊重建后再看一次；DOM 落定后的下一帧量）
    Effect::new(move |_| {
        marks.selected.track();
        crate::state::track_value(&slot);
        sto(|s| s.presets.track());
        request_animation_frame(reveal_selected);
    });
    view! {
        <div class="skin-presets" id="skin-presets" on:click=move |ev| on_click(env, &ev)>
            {cards}
        </div>
    }
}

/// 快照槽位：(用户槽 id, `prevSettingsSnapshot` 原文)；没有帧时 `None`。
type Slot = Option<(String, String)>;

/// 画廊的槽位 / 选中项 / 「恢复上一个」可用态。前两个经 [`settled_memo`] 只随落盘设置重算（`frame` 按值去重，热帧里设置
/// 没变就不通知；LOG-r12 §6.2 P4：此前每个热帧都克隆一遍 ≤16 KB 的快照槽位、再整段解析一次 JSON 判「恢复上一个」可用）；
/// 可用态只从槽位派生，槽位变了才解析。
fn settled_marks(
    frame: Memo<SettingsMap>,
    state: RwSignal<Option<Arc<MainState>>>,
) -> (Memo<Slot>, Memo<String>, Memo<bool>) {
    let slot = settled_memo(
        frame,
        state,
        || {},
        |s: &Option<Arc<MainState>>| {
            s.as_ref().map(|s| {
                (
                    custom_id(&s.settings.skin_preset).to_owned(),
                    s.settings.prev_settings_snapshot.clone(),
                )
            })
        },
    );
    let selected = settled_memo(
        frame,
        state,
        || {},
        |s: &Option<Arc<MainState>>| {
            s.as_ref()
                .map(|s| s.settings.skin_preset.clone())
                .unwrap_or_default()
        },
    );
    let restore_on = Memo::new(move |_| {
        slot.with(|s| {
            s.as_ref().is_some_and(|(_, snapshot)| {
                has_snapshot(snapshot, SettingsSnapshotKind::Skin, is_skin_key)
            })
        })
    });
    (slot, selected, restore_on)
}

/// 画廊的全部卡片：首位「恢复上一个」→ 九个内置预设 → 用户预设（TS `renderPresetGallery` 重建段）。
fn build_cards(env: SettingsCtx, d: &I18n, users: &[UserSkinPreset], marks: Marks) -> Vec<AnyView> {
    let light = crate::skin::prefers_light_now();
    let (restore_skin, custom, current) = with_settings(env, |s, _| {
        // 槽位缩略图画快照那一套（TS `deriveSimple(skinInput({ ...s, ...snap }))`），没有快照画出厂
        let snap = read_snapshot(&s.prev_settings_snapshot, SettingsSnapshotKind::Skin);
        let restore = if snap.is_empty() {
            default_skin()
        } else {
            let mut ss = SkinSettings::from_settings(s);
            for (key, value) in &snap {
                patch_skin(&mut ss, key, value);
            }
            derive_simple(&ss, light)
        };
        let custom = custom_id(&s.skin_preset).to_owned();
        // 选中的用户槽画当前生效的皮肤（TS `effectiveSkin(s)`），其余用户槽画出厂
        let current =
            (!custom.is_empty()).then(|| resolve_skin(&SkinSettings::from_settings(s), light));
        (restore, custom, current)
    })
    .unwrap_or_else(|| (default_skin(), String::new(), None));

    let mut out = Vec::with_capacity(PRESET_IDS.len() + users.len() + 1);
    out.push(
        card(
            Card {
                role: Some("restore"),
                key: None,
                name: d.text_or("skin.restorePrev", "Restore previous"),
                desc: String::new(),
                tip: None,
                vars: thumb_vars(&restore_skin),
            },
            marks,
        )
        .into_any(),
    );
    for id in PRESET_IDS {
        let (name, desc) = preset_label(d, id);
        let tip = if desc.is_empty() {
            name.clone()
        } else {
            desc.clone()
        };
        out.push(
            card(
                Card {
                    role: None,
                    key: Some(id.to_owned()),
                    name,
                    desc,
                    tip: Some(tip),
                    vars: thumb_vars(&preset_skin(id)),
                },
                marks,
            )
            .into_any(),
        );
    }
    for preset in users {
        let skin = match &current {
            Some(skin) if preset.id == custom => skin.clone(),
            _ => default_skin(),
        };
        out.push(user_card(d, preset, &skin, marks).into_any());
    }
    out
}

/// `charcoal-gold` → `skin.preset.charcoalGold.*`（TS `presetLabel`：名字缺译写 id，说明缺译写空串）。
fn preset_label(d: &I18n, id: &str) -> (String, String) {
    let mut camel = String::with_capacity(id.len());
    let mut upper = false;
    for ch in id.chars() {
        if ch == '-' {
            upper = true;
        } else if upper {
            camel.push(ch.to_ascii_uppercase());
            upper = false;
        } else {
            camel.push(ch);
        }
    }
    (
        d.text_or(&format!("skin.preset.{camel}.name"), id),
        d.text_or(&format!("skin.preset.{camel}.desc"), ""),
    )
}

/// 缩略图的 8 个 CSS 变量（TS `paintThumb`，同序）：`--p-base` / `--hm-base` / `--hm-base-sidebar` /
/// `--hm-base-elevated` / `--hm-accent` / `--p-line` / `--p-overlay` / `--p-klass`。
fn thumb_vars(skin: &SkinJson) -> [String; 8] {
    let base = skin.base;
    let defaults = SkinSettings::default();
    let bg = resolve_color(&skin.surface.base_color, base, &defaults.skin_bg_color);
    let side = resolve_color(&skin.surface.sidebar_color, base, &bg);
    let elevated = resolve_color(&skin.surface.elevated_color, base, &bg);
    let line = resolve_color(&skin.surface.line, base, "rgba(255,255,255,.08)");
    let accent = resolve_color(&skin.accent.color, base, &defaults.skin_accent);
    let overlay = format!("rgb({} / .92)", skin.overlay.surface_rgb);
    let klass = class_color("MAGE", skin.semantic.class_scheme, base).to_owned();
    [bg.clone(), bg, side, elevated, accent, line, overlay, klass]
}

/// 一张卡的内容（TS `cardShell` + 各处补的 `data-*` / tip）。
struct Card {
    /// `data-role`（只有「恢复上一个」是 `restore`：可用态随快照、末尾带 `i-undo`）
    role: Option<&'static str>,
    /// `data-preset`（内置预设 id / `custom:<id>`）
    key: Option<String>,
    name: String,
    desc: String,
    /// `data-tip` + `title`（内置预设：说明，缺说明写名字）
    tip: Option<String>,
    vars: [String; 8],
}

/// `button.skin-card`（用 `<button>` 拿键盘可达性；UA 按钮外观由 main.css 的 `.skin-card` 清掉）。
fn card(c: Card, marks: Marks) -> impl IntoView {
    let Card {
        role,
        key,
        name,
        desc,
        tip,
        vars,
    } = c;
    let [p_base, hm_base, sidebar, elevated, accent, line, overlay, klass] = vars;
    let restore = role.is_some();
    let mine = key.clone();
    let selected = move || {
        mine.as_deref()
            .is_some_and(|k| marks.selected.with(|p| p == k))
    };
    let disabled = move || restore && !marks.restore_on.get();
    view! {
        <button
            type="button"
            class="skin-card"
            class:selected=selected
            data-role=role
            data-preset=key
            data-tip=tip.clone()
            title=tip
            disabled=disabled
        >
            <span
                class="thumb"
                style=("--p-base", p_base)
                style=("--hm-base", hm_base)
                style=("--hm-base-sidebar", sidebar)
                style=("--hm-base-elevated", elevated)
                style=("--hm-accent", accent)
                style=("--p-line", line)
                style=("--p-overlay", overlay)
                style=("--p-klass", klass)
            >
                <span class="skin-thumb-sidebar"></span>
                <span class="skin-thumb-card"></span>
                <span class="skin-thumb-panel"></span>
                <span class="skin-thumb-klass"></span>
                <span class="skin-thumb-dot"></span>
            </span>
            <span class="name">{hl_owned(marks.query, name)}</span>
            <span class="desc">{hl_owned(marks.query, desc)}</span>
            {restore.then(|| icon("i-undo", "ic"))}
        </button>
    }
}

/// 用户预设：卡片 + 改名 / 删除（`span.skin-user-preset > button.skin-card + span.skin-user-actions`）。
fn user_card(d: &I18n, preset: &UserSkinPreset, skin: &SkinJson, marks: Marks) -> impl IntoView {
    let inner = card(
        Card {
            role: None,
            key: Some(format!("custom:{}", preset.id)),
            name: preset.name.clone(),
            desc: d.text_or("skin.userPreset", "User preset"),
            tip: None,
            vars: thumb_vars(skin),
        },
        marks,
    );
    view! {
        <span class="skin-user-preset">
            {inner}
            <span class="skin-user-actions">
                <button type="button" class="btn ghost">
                    {d.text_or("skin.renamePreset", "Rename")}
                </button>
                <button type="button" class="btn ghost danger">
                    {d.text_or("skin.deletePreset", "Delete")}
                </button>
            </span>
        </span>
    }
}

/// 画廊点击（W-2）：用户槽的改名 / 删除按钮 → 「恢复上一个」→ 用户预设 → 内置预设。
fn on_click(env: SettingsCtx, ev: &web_sys::MouseEvent) {
    let Some(target) = event_element(ev) else {
        return;
    };
    if let Some(button) = closest(&target, ".skin-user-actions > .btn") {
        let preset = closest(&button, ".skin-user-preset")
            .and_then(|wrap| wrap.query_selector(".skin-card").ok().flatten())
            .and_then(|card| card.get_attribute("data-preset"))
            .and_then(|key| key.strip_prefix("custom:").map(str::to_owned))
            .and_then(|id| {
                sto(|s| {
                    s.presets
                        .with_untracked(|list| list.iter().find(|p| p.id == id).cloned())
                })
            });
        let Some(preset) = preset else {
            return;
        };
        if button.class_list().contains("danger") {
            spawn_local(remove_user_skin(env.app.tr, preset));
        } else {
            spawn_local(rename_user_skin(env.app.tr, preset));
        }
        return;
    }
    let Some(card) = closest(&target, ".skin-card") else {
        return;
    };
    if card.get_attribute("data-role").as_deref() == Some("restore") {
        spawn_local(restore_prev(env));
        return;
    }
    let Some(key) = card.get_attribute("data-preset") else {
        return;
    };
    match key.strip_prefix("custom:") {
        Some(id) => spawn_local(select_user_preset(env, id.to_owned())),
        None => apply_preset(env, &key),
    }
}

/// 预设 → 简单层键（TS `presetPatch`：画廊点一下就要真的换色，连同基底 / 强调色 / 底图一起写；高级层不动）。
fn preset_patch(id: &str) -> Map<String, Value> {
    let skin = preset_skin(id);
    let base = skin.base;
    let img = &skin.surface.image;
    let defaults = SkinSettings::default();
    let mut m = Map::new();
    let mut put = |key: &str, value: Value| {
        m.insert(key.to_owned(), value);
    };
    put("skinPreset", Value::from(id));
    put("skinBase", wire(&base));
    put(
        "skinAccent",
        Value::from(resolve_color(
            &skin.accent.color,
            base,
            &defaults.skin_accent,
        )),
    );
    put(
        "skinBgColor",
        Value::from(resolve_color(
            &skin.surface.base_color,
            base,
            &defaults.skin_bg_color,
        )),
    );
    put("skinClassScheme", wire(&skin.semantic.class_scheme));
    put("skinSemanticScheme", wire(&skin.semantic.semantic_scheme));
    put(
        "skinBgMode",
        Value::from(if img.src.is_empty() { "color" } else { "image" }),
    );
    put("skinBgImage", Value::from(img.src.as_str()));
    put("skinBgMask", Value::from(img.mask));
    put("skinBgBlur", Value::from(img.blur));
    put("skinBgFit", wire(&img.fit));
    m
}

/// 应用内置预设（TS `applyPreset`）：先把当前皮肤存进「上一个」槽（§7.4 回滚入口），写回与预览同时发出。写回失败扳回
/// 宿主那一套，签名与原因行按落盘值复位（[`super::revert_failed_write`]，同 TS 失败后 `renderSettings` 的
/// `applyLiveSkin(落盘值)`；NEW-r13-settings-03）。
fn apply_preset(env: SettingsCtx, id: &str) {
    if !PRESET_IDS.contains(&id) {
        return;
    }
    let tr = env.app.tr;
    let Some((patch, sig)) = with_settings(env, |s, lang| {
        let mut patch = preset_patch(id);
        patch.insert(
            PREV_SETTINGS_SNAPSHOT_KEY.to_owned(),
            Value::from(skin_snapshot(&tr.now(), s)),
        );
        let mut ss = SkinSettings::from_settings(s);
        for (key, value) in &patch {
            patch_skin(&mut ss, key, value);
        }
        (
            patch,
            LiveSig::new(ss, s, lang, crate::skin::prefers_light_now()),
        )
    }) else {
        return;
    };
    spawn_local(async move {
        if !env.write(patch).await {
            super::revert_failed_write(env);
        }
    });
    apply_live(sig, true);
}

const RENAME_PRESET: &str = "skin-preset-rename";
const DELETE_PRESET: &str = "skin-preset-delete";

/// `skin-preset-rename` 的具名参数 `{ payload: { id, name } }`。
fn rename_args(id: &str, name: String) -> Value {
    let mut body = Map::new();
    body.insert("id".to_owned(), Value::from(id));
    body.insert("name".to_owned(), Value::String(name));
    payload_args(body)
}

/// 用户预设改名（TS `renameUserSkin`）：名字没变 / 取消不发；失败提示「改名失败」。
async fn rename_user_skin(tr: Tr, preset: UserSkinPreset) {
    let d = tr.now();
    let Some(name) = prompt_name(&d.text_or("skin.presetName", "Preset name"), &preset.name).await
    else {
        return;
    };
    if name.is_empty() || name == preset.name {
        return;
    }
    let res = bridge::call(RENAME_PRESET, rename_args(&preset.id, name))
        .await
        .and_then(|v| bridge::decode_ipc_reply::<SkinPresetRenameReply>(RENAME_PRESET, &v));
    if reply_data(RENAME_PRESET, res).is_none() {
        toast(ToastKind::Err, d.text("skin.err.presetRename"));
        return;
    }
    reload_presets(tr).await;
}

/// 删除用户预设（TS `removeUserSkin`）：破坏性 → 确认框（danger）；成功重拉列表并提示「已清除」。
async fn remove_user_skin(tr: Tr, preset: UserSkinPreset) {
    let d = tr.now();
    let confirmed = confirm(ConfirmSpec {
        title: d.text_or("skin.deletePreset", "Delete preset"),
        body: preset.name.clone(),
        confirm_label: String::new(),
        danger: true,
    })
    .await;
    if !confirmed {
        return;
    }
    let res = bridge::call(DELETE_PRESET, id_args(&preset.id))
        .await
        .and_then(|v| bridge::decode_reply::<IpcResult>(DELETE_PRESET, &v));
    let deleted = match res {
        Ok(reply) => {
            if !reply.ok {
                report_skin_refusal(DELETE_PRESET, reply.error.as_deref());
            }
            reply.ok
        }
        Err(err) => {
            bridge::report_error(DELETE_PRESET, &err);
            false
        }
    };
    if !deleted {
        toast(ToastKind::Err, d.text("skin.err.presetDelete"));
        return;
    }
    reload_presets(tr).await;
    toast(ToastKind::Ok, d.text_or("toast.cleared", "Cleared"));
}

/// 画廊首位「恢复上一个」（TS `restorePrev('skin')`）：补丁由宿主 `restore-prev-settings {kind: skin}` 在设置串行闸下按
/// 落盘槽位拼、净化后写（只清皮肤这一类快照，IR2-G-25）；写回事务、保存点与失败提示同系统组「恢复上次设置」
/// （`actions::restore_snapshot`：高级层被宿主皮肤闸摘掉时列原因、提示保存失败）。本页用同一份纯函数（`restore_patch`）
/// 拼预览，写成才当场换肤并提示「已保存」；没有可恢复的键什么都不做。
async fn restore_prev(env: SettingsCtx) {
    let next = with_settings(env, |s, lang| {
        let patch = restore_patch(
            &s.prev_settings_snapshot,
            SettingsSnapshotKind::Skin,
            is_skin_key,
        )?;
        let mut ss = SkinSettings::from_settings(s);
        for (key, value) in &patch {
            patch_skin(&mut ss, key, value);
        }
        Some(LiveSig::new(ss, s, lang, crate::skin::prefers_light_now()))
    })
    .flatten();
    let Some(next) = next else {
        return;
    };
    if !super::super::actions::restore_snapshot(env, SettingsSnapshotKind::Skin).await {
        return;
    }
    apply_live(next, true);
    let d = env.app.tr.now();
    toast(ToastKind::Ok, d.text_or("toast.saved", "Saved"));
}

/// IR2-E-33：选中项滚进画廊可视区——只在选中项变了时滚一次（每轮都滚会跟用户手动横拖打架）；画廊还没有布局（设置页
/// 没露出来）时下一轮再试。
fn reveal_selected() {
    let Some(host) = super::document().and_then(|d| d.get_element_by_id("skin-presets")) else {
        return;
    };
    let Some(item) = host.query_selector(".skin-card.selected").ok().flatten() else {
        return;
    };
    let key = item.get_attribute("data-preset").unwrap_or_default();
    if REVEALED.with_borrow(|last| *last == key) {
        return;
    }
    if reveal_in_scroller(&host, &item) {
        REVEALED.with_borrow_mut(|last| *last = key);
    }
}

/// 把横向滚动容器里的一项滚进可视区（TS `revealInScroller`：只动容器自己的 `scrollLeft`，不牵动页面竖向滚动）。
/// 容器没有布局时返回 `false`。
fn reveal_in_scroller(host: &web_sys::Element, item: &web_sys::Element) -> bool {
    let frame = host.get_bounding_client_rect();
    if frame.width() <= 0.0 {
        return false;
    }
    let rect = item.get_bounding_client_rect();
    let (left, right) = (frame.x(), frame.x() + frame.width());
    let (item_left, item_right) = (rect.x(), rect.x() + rect.width());
    if item_left < left {
        host.set_scroll_left(host.scroll_left() - (left - item_left).round() as i32);
    } else if item_right > right {
        host.set_scroll_left(host.scroll_left() + (item_right - right).round() as i32);
    }
    true
}

#[cfg(test)]
mod tests {
    use hm_contract::types::SkinBase;
    use serde_json::json;

    use super::*;

    /// LOG-r12 §6.2 P4（A10：源码锁改行为）：槽位 / 选中项只随落盘设置重算，热帧（整帧换了、落盘设置没变）不重算，重算时
    /// 读最新一帧；「恢复上一个」可用态跟着槽位走（槽位里有皮肤快照才可用）。
    #[test]
    fn gallery_marks_follow_only_settled_settings() {
        let owner = Owner::new();
        owner.with(|| {
            let saved = RwSignal::new(SettingsMap::default());
            let frame = Memo::new(move |_| saved.get());
            let frame_of = |preset: &str, snapshot: &str| {
                let mut s = MainState::default();
                s.settings.skin_preset = preset.to_owned();
                s.settings.prev_settings_snapshot = snapshot.to_owned();
                Some(Arc::new(s))
            };
            let snap = r#"{"__v":2,"skin":{"skinPreset":"dusk"}}"#;
            let state = RwSignal::new(frame_of("custom:u1", "{}"));
            let (slot, selected, restore_on) = settled_marks(frame, state);
            let read = move || (slot.get(), selected.get(), restore_on.get());
            let first = (
                Some(("u1".to_owned(), "{}".to_owned())),
                "custom:u1".to_owned(),
                false,
            );

            assert_eq!(read(), first);
            state.set(frame_of("dusk", snap));
            assert_eq!(read(), first, "热帧：落盘设置没变不重算");
            let mut changed = Map::new();
            changed.insert("skinPreset".to_owned(), json!("dusk"));
            saved.set(Arc::new(changed.clone()));
            let second = (
                Some((String::new(), snap.to_owned())),
                "dusk".to_owned(),
                true,
            );
            assert_eq!(read(), second, "落盘设置变：重算、读最新帧");
            state.set(frame_of("custom:u1", "{}"));
            saved.set(Arc::new(changed));
            assert_eq!(read(), second, "同内容的落盘设置（按值去重）不重算");
            state.set(None);
            saved.set(SettingsMap::default());
            assert_eq!(
                read(),
                (None, String::new(), false),
                "没有帧：无槽位、无选中、不可恢复"
            );
        });
    }

    /// 改名的具名参数与此前 `Payload<RenameBody>` 的序列化逐字节相同（「恢复上一个」的入参见 `actions` 的同类用例）。
    #[test]
    fn rename_args_match_the_former_struct() {
        #[derive(serde::Serialize)]
        struct Payload<T> {
            payload: T,
        }
        #[derive(serde::Serialize)]
        struct RenameBody<'a> {
            id: &'a str,
            name: &'a str,
        }
        let text = |v: &Value| serde_json::to_string(v).expect("序列化");
        assert_eq!(
            text(&rename_args("custom-1", "新名字".to_owned())),
            serde_json::to_string(&Payload {
                payload: RenameBody {
                    id: "custom-1",
                    name: "新名字",
                },
            })
            .expect("序列化")
        );
    }

    #[test]
    fn preset_label_camel_cases_ids() {
        let d = I18n::new(
            "en-US".to_owned(),
            [
                ("skin.preset.charcoalGold.name", "Charcoal gold"),
                ("skin.preset.charcoalGold.desc", "Warm"),
            ]
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        );
        assert_eq!(
            preset_label(&d, "charcoal-gold"),
            ("Charcoal gold".to_owned(), "Warm".to_owned())
        );
        assert_eq!(
            preset_label(&d, "high-contrast"),
            ("high-contrast".to_owned(), String::new()),
            "缺译：名字写 id、说明空串"
        );
    }

    /// TS `presetPatch`：象牙是浅色基底、键序同 TS 对象字面量。
    #[test]
    fn preset_patch_writes_simple_layer_keys() {
        let patch = preset_patch("ivory");
        let keys: Vec<&str> = patch.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            [
                "skinPreset",
                "skinBase",
                "skinAccent",
                "skinBgColor",
                "skinClassScheme",
                "skinSemanticScheme",
                "skinBgMode",
                "skinBgImage",
                "skinBgMask",
                "skinBgBlur",
                "skinBgFit",
            ]
        );
        assert_eq!(patch["skinPreset"], json!("ivory"));
        assert_eq!(patch["skinBase"], json!("light"));
        assert!(!patch.contains_key("skinAdvancedJson"), "预设不动高级层");
        let mut ss = SkinSettings::default();
        for (key, value) in &patch {
            patch_skin(&mut ss, key, value);
        }
        assert_eq!(ss.skin_base, SkinBase::Light);
    }

    #[test]
    fn custom_id_only_for_user_slots() {
        assert_eq!(custom_id("custom:abc"), "abc");
        assert_eq!(custom_id("slate"), "");
        assert!(is_skin_key("skinAccent"));
        assert!(!is_skin_key("uiMode"));
    }

    /// 缩略图 8 个变量：`--p-base` 与 `--hm-base` 同为底色，职业色条取法师。
    #[test]
    fn thumb_vars_follow_paint_thumb() {
        let skin = default_skin();
        let vars = thumb_vars(&skin);
        assert_eq!(vars[0], vars[1]);
        assert!(vars[6].starts_with("rgb(") && vars[6].ends_with(" / .92)"));
        assert_eq!(
            vars[7],
            class_color("MAGE", skin.semantic.class_scheme, skin.base)
        );
    }
}
