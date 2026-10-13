//! 设置页通用行（W-1：76 行一份 view；TS `settingsRows.buildSettingRow` / `appendControl` / `labelNativeControl` /
//! `hintMoreButton` 与 `appSettings.ts` 的回显 / 依赖灰显 / 保存点 / 行内错误）。
//!
//! 一行的 DOM（与 TS 1:1）：行根 `label` 或 `div`，类 `setting-row row[ col][ dep dep-…]`，子节点依次是
//! `.lbl`、`[.badge.sample]`、`[.badge.info.new-in]`、`[.hnt]`、`.ctl`（ⓘ 打头 + 控件）、`.save-dot`，行内错误追加在末尾。
//!
//! label 关联口径照 R9-X5（r10-accept-fix2）：
//! - 行根是 `<label>` 的一律写 `for=<控件 id>`（ⓘ 排在控件前也抢不走关联）；
//! - 行根是 `div` 且有原生控件 / 分段的：`.lbl` 给 id `<id>-lbl`，控件挂 `aria-labelledby`（模式开关 `#set-ui-mode-lbl` 同此）；
//! - ⓘ `button.hnt-more` 在 `.ctl` 打头，click 只 `preventDefault`（卡片上的委托里做，不拦冒泡）。
//!
//! 值的回显全部订阅本行的两个 Memo：[`value_memo`]（生效值）与 [`meta_memo`]（灰显 / 保存点 / 行内错误），文本框不会因为
//! 别的键写回而被重设（`prop:value` 只在本行值变了时才重写）。写入都在卡片上的事件委托里（`actions`）。

use std::sync::Arc;

use hm_contract::settings_ui::{
    deps_on, detail_level_of, expert_active_anchors, SettingAside, SettingButton,
    SettingButtonVariant, SettingColorDot, SettingControl, SettingExpertActiveEntry, SettingGroup,
    SettingNormalWhen, SettingNoteTone, SettingRowMode, SettingRowSchema, SettingRowTag,
    SettingSlotText, SettingsUiSchema,
};
use hm_contract::skin::{derive_simple, resolve_color, SkinSettings};
use hm_contract::types::{AppSettings, SkinBgMode};
use leptos::prelude::*;
use serde_json::Value;

use super::actions::{self, Dot};
use super::{dom, hotkey, SettingsCtx, MANAGE_BACKUPS_BTN};
use crate::i18n::Tr;
use crate::pages::{icon, js_num, js_round, t_or};

/* ───────────────────────── 纯函数 ───────────────────────── */

/// 一行此刻落在哪（TS `NORMAL_ROWS` / `normalRowWanted` / 两条普通模式专属行的「一项都没有时整行不出」）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// 专家形态的折叠组里（普通模式下组是藏着的）
    Fold,
    /// 普通模式平铺容器里
    Normal,
    /// 哪儿都不出（普通模式专属行在专家模式 / 条件不成立时）
    Hidden,
}

pub(super) fn place(
    row: &SettingRowSchema,
    normal: bool,
    update_src: bool,
    expert_active: bool,
) -> Place {
    let wanted = match row.normal_when {
        Some(SettingNormalWhen::UpdateSourceConfigured) => update_src,
        Some(SettingNormalWhen::ExpertActive) => expert_active,
        None => true,
    };
    let flat = normal && wanted;
    match row.mode {
        SettingRowMode::ExpertOnly => Place::Fold,
        SettingRowMode::Both if flat => Place::Normal,
        SettingRowMode::Both => Place::Fold,
        SettingRowMode::NormalOnly if flat => Place::Normal,
        SettingRowMode::NormalOnly => Place::Hidden,
    }
}

/// 行根类（TS `['setting-row', 'row', meta.rowClass]`；`rowClass` = `col` + `dep dep-…`，依赖规则 id 即类名）。
pub(super) fn row_class(row: &SettingRowSchema) -> String {
    let mut class = String::from("setting-row row");
    if row.col {
        class.push_str(" col");
    }
    if !row.deps.is_empty() {
        class.push_str(" dep");
        for dep in &row.deps {
            class.push(' ');
            class.push_str(dep);
        }
    }
    class
}

/// index.html 手写的两行（模式开关 / 数据与备份）：不在 `[data-setting-rows]` 宿主里，排在宿主之后。
fn handwritten(control: &SettingControl) -> bool {
    matches!(
        control,
        SettingControl::UiMode | SettingControl::Actions { .. }
    )
}

/// 这一行跟手写行一起排在宿主之后：本身是手写行，或行表里同组更靠前已有手写行——专家折叠组按行表顺序铺，
/// 「备份占用上限」紧跟「数据与备份」（与普通模式同序；真机验收缺陷 #5：原先排进宿主、跑到备份行上面）。
fn after_host(rows: &[SettingRowSchema], idx: usize) -> bool {
    let group = rows[idx].group;
    rows[..=idx]
        .iter()
        .any(|r| r.group == group && handwritten(&r.control))
}

/// `div` 行里 `.lbl` 要不要给 id、控件挂 `aria-labelledby`（有原生控件或分段的才挂；TS `labelNativeControl` / `labelSeg`）。
fn native_labelled(control: &SettingControl) -> bool {
    !matches!(
        control,
        SettingControl::Image { .. }
            | SettingControl::Actions { .. }
            | SettingControl::ExpertActive { .. }
            | SettingControl::Hotkey { .. }
    )
}

/// 行根挂行 id 的控件（TS：底图行只有按钮、行 id 落在行根上；手写的备份行 / 「正在生效的专家设置」行同此）。
fn id_on_root(control: &SettingControl) -> bool {
    matches!(
        control,
        SettingControl::Image { .. }
            | SettingControl::Actions { .. }
            | SettingControl::ExpertActive { .. }
    )
}

/// 版本号里的 `major.minor.patch`（TS `versionCore`：`/(\d+\.\d+\.\d+)/` 取第一处；`v0.9.1-beta.2` → `0.9.1`）。
pub(super) fn version_core(version: &str) -> String {
    let b = version.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let run = digits_end(b, i);
        if let Some(end) = triple_end(b, run) {
            return version[i..end].to_owned();
        }
        i = run;
    }
    String::new()
}

fn digits_end(b: &[u8], from: usize) -> usize {
    let mut j = from;
    while b.get(j).is_some_and(u8::is_ascii_digit) {
        j += 1;
    }
    j
}

/// 第一段数字之后是否接着 `.数字.数字`；是则返回整段的结尾。
fn triple_end(b: &[u8], first_end: usize) -> Option<usize> {
    let mut at = first_end;
    for _ in 0..2 {
        if b.get(at) != Some(&b'.') {
            return None;
        }
        let end = digits_end(b, at + 1);
        if end == at + 1 {
            return None;
        }
        at = end;
    }
    Some(at)
}

/// 这一行是不是「本版本新增」（TS `syncNewInUi`：只认 `newIn` 的版本核心等于当前应用版本的行）。
pub(super) fn is_new(new_in: Option<&str>, current: &str) -> bool {
    !current.is_empty() && new_in.is_some_and(|v| version_core(v) == current)
}

/// 搜索命中区间（TS `highlightUnit`：小写后找第一处）；转小写改了字节长度的文本不高亮（偏移对不上）。
pub(super) fn hit_range(text: &str, q: &str) -> Option<(usize, usize)> {
    if q.is_empty() {
        return None;
    }
    let lower = text.to_lowercase();
    if lower.len() != text.len() {
        return None;
    }
    let start = lower.find(q)?;
    let end = start + q.len();
    (text.is_char_boundary(start) && text.is_char_boundary(end)).then_some((start, end))
}

/// 滑杆数值标签（TS `rangeLabelText`）：行给了单位（底图模糊 `px`）写原值取整加单位（`6px`），否则百分比。
pub(super) fn range_label(value: f64, unit: Option<&str>) -> String {
    match unit {
        Some(unit) => format!("{}{unit}", js_round(value) as i64),
        None => format!("{}%", js_round(value * 100.0) as i64),
    }
}

/// 滑杆已填段（TS `rangeFillPercent`，取整到 1%）；算不出时 `50%`（CSS 缺省同值）。
pub(super) fn fill_pct(value: f64, min: f64, max: f64) -> String {
    if !min.is_finite() || !max.is_finite() || max <= min || !value.is_finite() {
        return "50%".to_owned();
    }
    let pct = js_round((value - min) / (max - min) * 100.0).clamp(0.0, 100.0);
    format!("{}%", pct as i64)
}

/// 行内按钮的类（`SettingButtonVariant` → TS 的 `btn secondary` / `btn ghost` / `btn danger`）。
fn variant_class(variant: SettingButtonVariant) -> &'static str {
    match variant {
        SettingButtonVariant::Secondary => "btn secondary",
        SettingButtonVariant::Ghost => "btn ghost",
        SettingButtonVariant::Danger => "btn danger",
    }
}

pub(super) fn str_of(v: &Value) -> String {
    v.as_str().map(str::to_owned).unwrap_or_default()
}

/// 数值回显（TS `Number(raw)`，非有限值按 0）。
pub(super) fn num_of(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

/// 开关回显：布尔键为真，或模式开关的 `uiMode === 'expert'`。
fn checked_of(v: &Value) -> bool {
    v.as_bool().unwrap_or(false) || v.as_str() == Some("expert")
}

/// 页面现场填字的槽的文字（TS `renderSettings` 按槽 id 写的 `tOr`；文案键与回退句由宿主表的 `labelText` / `hintText` 给）。
fn slot_text(tr: Tr, slot: &SettingSlotText) -> String {
    t_or(tr, &slot.key, slot.fallback.clone())
}

/// 行标签文字（文案键，或页面现场填字的槽）。
fn label_of(tr: Tr, key: Option<&str>, slot: Option<&SettingSlotText>) -> String {
    key.map(|k| tr.get(k))
        .or_else(|| slot.map(|s| slot_text(tr, s)))
        .unwrap_or_default()
}

/// 行上的条件此刻成立否（`normalWhen` / `enabledWhen` / `hintHiddenWhen` 共用一种取值；只订阅用到的那一个信号）。
fn holds(env: SettingsCtx, when: SettingNormalWhen) -> bool {
    match when {
        SettingNormalWhen::UpdateSourceConfigured => env.update_src.get(),
        SettingNormalWhen::ExpertActive => env.expert_active.get(),
    }
}

/// 「正在生效的专家设置」里点名的行标签（TS `anchorLabel`：取那一行的标签本身，取不到退回锚点 id）。
fn anchor_label(tr: Tr, schema: &SettingsUiSchema, anchor: &str) -> String {
    let text = schema
        .rows
        .iter()
        .find(|r| r.id == anchor)
        .map(|r| label_of(tr, r.label_key.as_deref(), r.label_text.as_ref()))
        .unwrap_or_default();
    let text = text.trim();
    if text.is_empty() {
        anchor.to_owned()
    } else {
        text.to_owned()
    }
}

/// 「有 N 项专家设置正在生效：…」（TS `syncExpertActiveUi`：复数文案，`{names}` 用 `list.sep` 连接）。
fn expert_summary(
    env: SettingsCtx,
    schema: &SettingsUiSchema,
    key: &str,
    entries: &[SettingExpertActiveEntry],
) -> String {
    let tr = env.app.tr;
    let anchors: Vec<String> = env.settings.with(|m| {
        expert_active_anchors(entries, m)
            .into_iter()
            .map(str::to_owned)
            .collect()
    });
    if anchors.is_empty() {
        return String::new();
    }
    let names = anchors
        .iter()
        .map(|a| anchor_label(tr, schema, a))
        .collect::<Vec<_>>()
        .join(&tr.get("list.sep"));
    tr.fmt_plural(key, anchors.len() as i64, &[("names", names.as_str())])
}

/// 说明槽的文字。
fn hint_text(env: SettingsCtx, schema: &SettingsUiSchema, row: &SettingRowSchema) -> String {
    let tr = env.app.tr;
    if let SettingControl::ExpertActive {
        summary_key,
        entries,
        ..
    } = &row.control
    {
        return expert_summary(env, schema, summary_key, entries);
    }
    // 藏起时不填字（TS 只在没配更新源时写 `#set-updates-nosource`）
    if row.hint_hidden_when.is_some_and(|w| holds(env, w)) {
        return String::new();
    }
    if let Some(slot) = &row.hint_text {
        return slot_text(tr, slot);
    }
    row.hint_key
        .as_deref()
        .map(|k| tr.get(k))
        .unwrap_or_default()
}

/// 文字里的搜索命中词包一层 `<mark>`（TS `highlightUnit`）；槽位经 [`dom::hl_slot`] 接搜索词。
pub(super) fn hl(text: String, q: &str) -> AnyView {
    match hit_range(&text, q) {
        Some((start, end)) => {
            let pre = text[..start].to_owned();
            let mid = text[start..end].to_owned();
            let post = text[end..].to_owned();
            view! {
                {pre}
                <mark>{mid}</mark>
                {post}
            }
            .into_any()
        }
        None => text.into_any(),
    }
}

/// 「纯色」取色器回显**实际生效**的底色（TS `syncEffectiveBgColorUi`，IR-H-09）：出厂底色与基底明暗相反时让位给基底，
/// 取色器与 hex 改显示生效底色。返回（生效底色, 是否让位）。
fn bg_echo(s: &AppSettings, prefers_light: bool) -> (String, bool) {
    let skin = derive_simple(&SkinSettings::from_settings(s), prefers_light);
    let effective = resolve_color(&skin.surface.base_color, skin.base, &s.skin_bg_color);
    let yielded =
        s.skin_bg_mode == SkinBgMode::Color && !effective.eq_ignore_ascii_case(&s.skin_bg_color);
    (effective, yielded)
}

/* ───────────────────────── 行状态 ───────────────────────── */

/// 一行除了值以外的回显（一个 Memo：灰显 / 保存点 / 行内错误）。
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct RowMeta {
    /// 依赖未开（行根 `.off`，TS `syncDepDisabled`）
    off: bool,
    /// 控件禁用（依赖未开，或行的 `enabledWhen` 不成立：「检查更新」在没配更新源时）
    disabled: bool,
    dot: Option<Dot>,
    /// 这一键最近一次写回失败（TS `syncSettingErrorUi` 的 `.setting-error-msg.hint`）
    failed: bool,
    /// 行内错误（TS `setRowError`）：显式登记的优先，其次是安装目录 / 代理地址的就地校验
    err: Option<String>,
}

/// 本行的生效值：行对应键的值；「显示内容」是当前落在哪一档（都不命中为 `null`，分段全不高亮）。
fn value_memo(env: SettingsCtx, schema: Arc<SettingsUiSchema>, idx: usize) -> Memo<Value> {
    Memo::new(move |_| {
        let Some(row) = schema.rows.get(idx) else {
            return Value::Null;
        };
        env.settings.with(|m| match &row.control {
            SettingControl::DetailLevel { keys, levels } => detail_level_of(keys, levels, m)
                .map_or(Value::Null, |level| Value::String(level.to_owned())),
            _ => row
                .key
                .as_ref()
                .and_then(|k| m.get(k))
                .cloned()
                .unwrap_or(Value::Null),
        })
    })
}

/// 本行亮保存点 / 挂写回失败用的键（`data-setting`）：模式开关不挂（TS 的保存点 / 写回失败都按 `[data-setting]` 找行），
/// 「恢复上次设置」的补丁带 `uiMode` 时这一键照常记账，但这一行不亮点、不挂失败。
fn dot_key(row: &SettingRowSchema) -> Option<&String> {
    row.key
        .as_ref()
        .filter(|_| !matches!(row.control, SettingControl::UiMode))
}

fn meta_memo(env: SettingsCtx, schema: Arc<SettingsUiSchema>, idx: usize) -> Memo<RowMeta> {
    Memo::new(move |_| {
        let Some(row) = schema.rows.get(idx) else {
            return RowMeta::default();
        };
        let off = !env
            .settings
            .with(|m| deps_on(&row.deps, &schema.dep_rules, m));
        // 模式开关不挂 data-setting（TS 的保存点 / 写回失败都按 `[data-setting]` 找行）：「恢复上次设置」的补丁带 `uiMode`
        // 时这一键照常记账，但这一行不亮点、不挂失败
        let dotted = dot_key(row);
        let (dot, failed) = dotted.map_or((None, false), |k| {
            env.book
                .with(|b| (b.dots.get(k).copied(), b.failed.contains(k)))
        });
        let err = env
            .row_errors
            .with(|e| e.get(&row.id).cloned())
            .or_else(|| actions::check_error(env, row.key.as_deref()));
        RowMeta {
            off,
            disabled: off || row.enabled_when.is_some_and(|w| !holds(env, w)),
            dot,
            failed,
            err,
        }
    })
}

/* ───────────────────────── 视图 ───────────────────────── */

/// 动态键取词闭包（⑤：全页同一个闭包类型，取词文本节点 / 属性的渲染代码各只单态化一份）。
pub(super) fn tr_key(tr: Tr, key: String) -> impl Fn() -> String + Clone + Send + Sync + 'static {
    move || tr.get(&key)
}

/// 本行控件的禁用态闭包（⑤：各控件 `disabled` 属性共用一个闭包类型）。
fn dis(meta: Memo<RowMeta>) -> impl Fn() -> bool + Copy + Send + Sync + 'static {
    move || meta.with(|m| m.disabled)
}

/// 一组的通用行（折叠组里；`handwritten` 选 index.html 手写的两行或其余），行前后夹带的小标题 / 说明跟着行。
pub(super) fn group_rows(
    env: SettingsCtx,
    schema: &Arc<SettingsUiSchema>,
    group: SettingGroup,
    handwritten_rows: bool,
) -> impl IntoView {
    let tr = env.app.tr;
    schema
        .rows
        .iter()
        .enumerate()
        .filter(|(idx, r)| {
            r.group == group
                && r.mode != SettingRowMode::NormalOnly
                && after_host(&schema.rows, *idx) == handwritten_rows
        })
        .map(|(idx, r)| {
            let before = r.before.iter().map(|a| aside_view(tr, a)).collect_view();
            let after = r.after.iter().map(|a| aside_view(tr, a)).collect_view();
            // 主播组「连接 Twitch」是手写块（宿主行表里没有这一行），排在手工粘贴令牌行之前
            let connect =
                (r.id == super::twitch::ANCHOR_ROW).then(|| super::twitch::connect_row(env));
            view! {
                {connect}
                {before}
                {fold_slot(env, schema, idx)}
                {after}
            }
            .into_any()
        })
        .collect_view()
}

/// 折叠组里一行的位置：只在专家组的行直接铺；两种模式都在的行普通模式下搬去平铺容器（这里留空）。
fn fold_slot(env: SettingsCtx, schema: &Arc<SettingsUiSchema>, idx: usize) -> AnyView {
    if schema
        .rows
        .get(idx)
        .is_some_and(|r| r.mode == SettingRowMode::ExpertOnly)
    {
        return row_view(env, schema, idx, false);
    }
    let here = {
        let schema = schema.clone();
        Memo::new(move |_| {
            schema.rows.get(idx).is_some_and(|r| {
                place(
                    r,
                    env.normal.get(),
                    env.update_src.get(),
                    env.expert_active.get(),
                ) == Place::Fold
            })
        })
    };
    let schema = schema.clone();
    (move || here.get().then(|| row_view(env, &schema, idx, false))).into_any()
}

/// 行前后夹带的节点（TS `asideNode`）。
fn aside_view(tr: Tr, aside: &SettingAside) -> AnyView {
    match aside {
        SettingAside::SectionTitle { label_key } => {
            let key = label_key.clone();
            view! { <div class="section-title" data-i18n=label_key.clone()>{tr_key(tr, key)}</div> }
                .into_any()
        }
        SettingAside::Note { tone, label_key } => {
            let (class, name) = match tone {
                SettingNoteTone::Warn => ("note warn", "i-warn-f"),
                SettingNoteTone::Info => ("note info", "i-info-f"),
            };
            let key = label_key.clone();
            view! {
                <p class=class>
                    {icon(name, "ic")}
                    <span data-i18n=label_key.clone()>{tr_key(tr, key)}</span>
                </p>
            }
            .into_any()
        }
        SettingAside::Hint { label_key } => {
            let key = label_key.clone();
            view! { <p class="hnt hint" data-i18n=label_key.clone()>{tr_key(tr, key)}</p> }
                .into_any()
        }
    }
}

/// 一颗带文案的按钮（图标是兄弟 `<svg>`、文案在内层 `<span data-i18n>`，TS `iconButton`）。行内按钮与手写块共用。
pub(super) fn button_view(
    tr: Tr,
    id: String,
    icon_name: Option<String>,
    label_key: String,
    class: &'static str,
    disabled: Signal<bool>,
) -> impl IntoView {
    let key = label_key.clone();
    view! {
        <button type="button" class=class id=id disabled=move || disabled.get()>
            {icon_name.map(|name| icon(&name, "ic"))}
            <span data-i18n=label_key>{tr_key(tr, key)}</span>
        </button>
    }
}

fn row_button(tr: Tr, b: &SettingButton, meta: Memo<RowMeta>) -> AnyView {
    button_view(
        tr,
        b.id.clone(),
        b.icon.clone(),
        b.label_key.clone(),
        variant_class(b.variant),
        Signal::derive(move || meta.with(|m| m.disabled)),
    )
    .into_any()
}

/// 「更多说明 ⓘ」（IR2-G-20 / R9-X5）：悬停出 tip、读屏读 aria-label；click 的 `preventDefault` 在卡片委托里。
fn tip_button(tr: Tr, key: String) -> impl IntoView {
    let tip = key.clone();
    let aria = key.clone();
    view! {
        <button
            type="button"
            class="btn ghost icon xs hnt-more"
            data-i18n-tip=key.clone()
            data-i18n-aria=key
            data-tip=tr_key(tr, tip)
            aria-label=tr_key(tr, aria)
        >
            {icon("i-info", "ic")}
        </button>
    }
}

/// 通用行（TS `buildSettingRow` + 回显）。`in_normal` = 落在普通模式平铺里（换用 `normalLabelKey`，TS `NORMAL_RELABEL`）。
pub(super) fn row_view(
    env: SettingsCtx,
    schema: &Arc<SettingsUiSchema>,
    idx: usize,
    in_normal: bool,
) -> AnyView {
    let Some(row) = schema.rows.get(idx) else {
        return ().into_any();
    };
    let tr = env.app.tr;
    let val = value_memo(env, schema.clone(), idx);
    let meta = meta_memo(env, schema.clone(), idx);
    let div = row.tag == SettingRowTag::Div;
    let relabel = row.normal_label_key.as_ref().filter(|_| in_normal);
    let label_key = relabel.or(row.label_key.as_ref()).cloned();
    let expert_key = relabel.and(row.label_key.clone());
    let lbl_id = row
        .label_id
        .clone()
        .or_else(|| (div && native_labelled(&row.control)).then(|| format!("{}-lbl", row.id)));
    let aria = if div { lbl_id.clone() } else { None };

    let lbl = {
        let key = label_key.clone();
        let slot = row.label_text.clone();
        view! {
            <span class="lbl" id=lbl_id data-i18n=label_key data-expert-i18n=expert_key>
                {dom::hl_slot(env.query, move || label_of(tr, key.as_deref(), slot.as_ref()))}
            </span>
        }
    };
    let badge = row.badge_key.clone().map(|k| {
        let key = k.clone();
        view! { <span class="badge sample" data-i18n=k>{tr_key(tr, key)}</span> }
    });
    // 「新」角标（IR2-G-16）：默认藏着，只给 newIn == 当前版本的行露出
    let new_badge = row.new_in.clone().map(|v| {
        view! {
            <span
                class="badge info new-in"
                class:hidden=move || !env.hs.with(|h| is_new(Some(v.as_str()), &h.version))
                data-i18n="settings.newBadge"
            >
                {tr.t("settings.newBadge")}
            </span>
        }
    });
    let hint = hint_view(env, schema, row, idx);
    let tip = row.hint_tip_key.clone().map(|k| tip_button(tr, k));
    let ctl = control_view(env, schema, idx, val, meta, aria);
    let children = view! {
        {lbl}
        {badge}
        {new_badge}
        {hint}
        <span class="ctl">{tip}{ctl}</span>
        {save_dot(tr, meta)}
        {row_errors(tr, meta)}
    }
    // 先擦成 AnyView：行根 label / div 两个分支共用一份子树（W-3：分支汇合处）
    .into_any();

    let new_current = {
        let v = row.new_in.clone();
        move || {
            v.as_deref()
                .filter(|n| env.hs.with(|h| is_new(Some(*n), &h.version)))
                .map(|_| "")
        }
    };
    // 行根 `div` / `label` 共用一个视图类型（③：标签名运行时定，属性按 TS 的生成顺序排，用不到的为 None 不写出）——
    // div 行挂 `id`（行根挂行 id 的控件）/ `data-ui-mode-row`，label 行挂 `for`；DOM 与两个分支各写一份时逐字节相同
    let (id, ui_mode, label_for) = if div {
        (
            id_on_root(&row.control).then(|| row.id.clone()),
            matches!(row.control, SettingControl::UiMode).then_some(""),
            None,
        )
    } else {
        (None, None, Some(row.id.clone()))
    };
    leptos::html::custom(if div { "div" } else { "label" })
        .class(row_class(row))
        .class(("off", move || meta.with(|m| m.off)))
        .attr("id", id)
        .attr("data-ui-mode-row", ui_mode)
        .attr("for", label_for)
        .attr("data-new-in", row.new_in.clone())
        .attr("data-new-current", new_current)
        .attr("data-keywords-key", row.keywords_key.clone())
        .child(children)
        .into_any()
}

/// 说明槽（有说明键 / 说明槽 id，或「正在生效的专家设置」的条数说明）。
fn hint_view(
    env: SettingsCtx,
    schema: &Arc<SettingsUiSchema>,
    row: &SettingRowSchema,
    idx: usize,
) -> Option<impl IntoView> {
    let expert = matches!(row.control, SettingControl::ExpertActive { .. });
    if row.hint_key.is_none() && row.hint_id.is_none() && !expert {
        return None;
    }
    // 带 `hintHiddenWhen` 的槽（「没配更新源」说明）`.hidden` 按条件切、附加类里的 `hidden` 只是初值；其余照抄 TS 的附加类
    let hide_when = row.hint_hidden_when;
    let mut class = String::from("hnt");
    for part in row
        .hint_class
        .as_deref()
        .unwrap_or_default()
        .split_whitespace()
    {
        if part != "hidden" || hide_when.is_none() {
            class.push(' ');
            class.push_str(part);
        }
    }
    let schema = schema.clone();
    Some(view! {
        <span
            class=class
            id=row.hint_id.clone()
            data-i18n=row.hint_key.clone()
            class:hidden=move || hide_when.is_some_and(|w| holds(env, w))
        >
            {dom::hl_slot(env.query, move || {
                schema
                    .rows
                    .get(idx)
                    .map(|r| hint_text(env, &schema, r))
                    .unwrap_or_default()
            })}
        </span>
    })
}

/// 每行右侧 16px 保存点（TS `setSaveDot`）：写入中 `i-loading`、成功 `i-ok-f` 1.2 s 后淡出、失败 `i-err-f` 常驻。
fn save_dot(tr: Tr, meta: Memo<RowMeta>) -> impl IntoView {
    let class = move || match meta.with(|m| m.dot) {
        Some(Dot::Saving) => "save-dot info",
        Some(Dot::Ok) => "save-dot ok",
        Some(Dot::Err) => "save-dot err",
        None => "save-dot",
    };
    let tip = move || {
        meta.with(|m| m.dot).map(|dot| {
            if dot == Dot::Err {
                actions::save_failed_text(tr)
            } else {
                t_or(tr, "settings.saving", "Saving…".to_owned())
            }
        })
    };
    let glyph = move || {
        meta.with(|m| m.dot).map(|dot| {
            let name = match dot {
                Dot::Saving => "i-loading",
                Dot::Ok => "i-ok-f",
                Dot::Err => "i-err-f",
            };
            icon(name, "ic")
        })
    };
    view! { <span class=class data-tip=tip title=tip>{glyph}</span> }
}

/// 行末的行内错误：显式 / 就地校验的（`data-local`，带图标）与写回失败的（`.hint`）。
fn row_errors(tr: Tr, meta: Memo<RowMeta>) -> impl IntoView {
    let local = move || {
        meta.with(|m| m.err.clone()).map(|text| {
            view! {
                <span class="setting-error-msg" data-local="1">
                    {icon("i-err-f", "ic")}
                    {text}
                </span>
            }
        })
    };
    let failed = move || {
        meta.with(|m| m.failed).then(|| {
            view! { <span class="setting-error-msg hint">{actions::save_failed_text(tr)}</span> }
        })
    };
    view! {
        {local}
        {failed}
    }
}

/* ───────────────────────── 控件（TS `appendControl`，按 kind 铺进 `.ctl`） ───────────────────────── */

fn control_view(
    env: SettingsCtx,
    schema: &Arc<SettingsUiSchema>,
    idx: usize,
    val: Memo<Value>,
    meta: Memo<RowMeta>,
    aria: Option<String>,
) -> AnyView {
    let Some(row) = schema.rows.get(idx) else {
        return ().into_any();
    };
    let tr = env.app.tr;
    let id = row.id.clone();
    let key = row.key.clone();
    match &row.control {
        SettingControl::Switch => switch_view(id, key, aria, val, meta, false),
        // 模式开关不挂 data-setting（写走 set-ui-mode）
        SettingControl::UiMode => switch_view(id, None, aria, val, meta, true),
        SettingControl::Range {
            min,
            max,
            step,
            unit,
        } => range_view(id, key, aria, [*min, *max, *step], unit.clone(), val, meta),
        SettingControl::Number {
            min,
            max,
            step,
            default_value,
        } => number_view(
            id,
            key,
            aria,
            [*min, *max, *step, *default_value],
            val,
            meta,
        ),
        SettingControl::Text {
            placeholder,
            autocomplete_off,
            browse,
        } => {
            let browse = browse.as_ref().map(|b| row_button(tr, b, meta));
            let input = text_input(
                id,
                key,
                aria,
                placeholder.clone(),
                *autocomplete_off,
                val,
                meta,
            );
            view! {
                {input}
                {browse}
            }
            .into_any()
        }
        SettingControl::Secret {
            eye_id,
            eye_aria_key,
            autocomplete_off,
        } => secret_view(
            tr,
            [id, eye_id.clone(), eye_aria_key.clone()],
            key,
            aria,
            *autocomplete_off,
            val,
            meta,
        ),
        SettingControl::Select { options } => select_view(
            tr,
            [Some(id), key, aria],
            options
                .iter()
                .map(|o| (o.value.clone(), Some(o.label_key.clone()), String::new()))
                .collect(),
            val,
            meta,
        ),
        // 语言不是 set-setting 补丁键：不挂 data-setting；选项文案是各语言自称、不翻译
        SettingControl::Lang { options } => select_view(
            tr,
            [Some(id), None, aria],
            options
                .iter()
                .map(|o| (o.value.clone(), None, o.label.clone()))
                .collect(),
            val,
            meta,
        ),
        SettingControl::Seg { options } => seg_view(
            tr,
            [Some(id), key, aria],
            options
                .iter()
                .map(|o| (o.value.clone(), o.label_key.clone()))
                .collect(),
            val,
            meta,
        ),
        // 「显示内容」：一次写档位的全部键，不挂 data-setting
        SettingControl::DetailLevel { levels, .. } => seg_view(
            tr,
            [Some(id), None, aria],
            levels
                .iter()
                .map(|l| (l.value.clone(), l.label_key.clone()))
                .collect(),
            val,
            meta,
        ),
        SettingControl::Color { .. } => color_view(env, row, val, meta, aria),
        SettingControl::Image {
            pick,
            thumb_id,
            remove,
        } => image_view(env, pick, thumb_id, remove, val, meta),
        // 热键捕获框 + 清除按钮由计数器包提供（捕获 / 冲突 / 注册失败；行内错误它自己在行根末尾增删）
        SettingControl::Hotkey { .. } => {
            let row = row.clone();
            let value = Signal::derive(move || val.with(str_of));
            let disabled = Signal::derive(move || meta.with(|m| m.disabled));
            view! { <hotkey::HotkeyRow row=row value=value disabled=disabled/> }.into_any()
        }
        SettingControl::Actions { buttons } => {
            let backup_at = buttons.iter().position(|b| b.id == actions::BACKUP_BTN);
            // 「数据与备份」行：「备份」按钮前挂「备份包含回放片段」复选框（审阅 A03 跟进）
            let replays = backup_at.map(|_| backup_replays_check(env, meta));
            // 「备份」之后挂「管理备份…」（用户 10-11 裁定：随时可开备份占用弹窗；宿主表里没有这颗）：插成一颗普通行按钮，
            // 与宿主按钮同一份渲染（不另起元组 / Option 的视图类型，体积）
            let manage = SettingButton {
                id: MANAGE_BACKUPS_BTN.to_owned(),
                label_key: "backups.manage".to_owned(),
                ..SettingButton::default()
            };
            let mut list: Vec<&SettingButton> = buttons.iter().collect();
            if let Some(at) = backup_at {
                list.insert(at + 1, &manage);
            }
            let buttons = list
                .into_iter()
                .map(|b| row_button(tr, b, meta))
                .collect_view();
            (replays, buttons).into_any()
        }
        SettingControl::ExpertActive { view: button, .. } => row_button(tr, button, meta),
    }
}

/// 「备份包含回放片段（约 X）」复选框（审阅 A03 跟进）：出厂勾选、只在本次运行内记住（不写设置）；取消勾选时「备份」传
/// `includeReplays: false`。外壳同战绩页「保留真实名称」：`label.fb-check-row` 包住原生复选框，可访问名称即这段文字；
/// 随行禁用。体积取进页刷新的 `replaysBytes`，没拿到只写「备份包含回放片段」。
fn backup_replays_check(env: SettingsCtx, meta: Memo<RowMeta>) -> impl IntoView {
    let tr = env.app.tr;
    let on = env.backup_replays;
    let bytes = env.replays_bytes;
    let label = move || actions::backup_replays_label(&tr.tracked(), bytes.get());
    view! {
        <label class="fb-check-row">
            <input
                id=actions::BACKUP_REPLAYS_ID
                type="checkbox"
                prop:checked=move || on.get()
                on:change=move |ev: web_sys::Event| on.set(event_target_checked(&ev))
                disabled=dis(meta)
            />
            <span>{label}</span>
        </label>
    }
}

/// 开关（`span.switch > input[type=checkbox] + .switch-knob`）；模式开关是 index.html 手写的 `label.switch`。
fn switch_view(
    id: String,
    key: Option<String>,
    aria: Option<String>,
    val: Memo<Value>,
    meta: Memo<RowMeta>,
    ui_mode: bool,
) -> AnyView {
    let input = view! {
        <input
            type="checkbox"
            id=id
            data-setting=key
            aria-labelledby=aria
            prop:checked=move || val.with(checked_of)
            disabled=dis(meta)
        />
    };
    // 两种外壳共用一个视图类型（③：标签名运行时定）
    leptos::html::custom(if ui_mode { "label" } else { "span" })
        .class("switch")
        // 旋钮照 `view!` 对静态子元素的编法用 inert HTML（构建器 `span()` 的空子节点 `()` 会多一个注释占位）
        .child((
            input,
            leptos::tachys::html::InertElement::new(r#"<span class="switch-knob"></span>"#),
        ))
        .into_any()
}

/// 滑杆 + 数值回显槽 `#<id>-v`（`--fill` 已填段经 CSSOM 写，CSP 不许 style 字面属性）。`range` = [min, max, step]；
/// `unit` = 回显单位（宿主表给，缺省百分比）。
fn range_view(
    id: String,
    key: Option<String>,
    aria: Option<String>,
    range: [f64; 3],
    unit: Option<String>,
    val: Memo<Value>,
    meta: Memo<RowMeta>,
) -> AnyView {
    let [min, max, step] = range;
    let num = move || val.with(num_of);
    let label_id = format!("{id}-v");
    view! {
        <span class="range-wrap">
            <input
                type="range"
                id=id
                data-setting=key
                aria-labelledby=aria
                min=js_num(min)
                max=js_num(max)
                step=js_num(step)
                prop:value=move || js_num(num())
                style=("--fill", move || fill_pct(num(), min, max))
                disabled=dis(meta)
            />
            <em class="val" id=label_id>{move || range_label(num(), unit.as_deref())}</em>
        </span>
    }
    .into_any()
}

/// 文本类原生输入框（数字 / 文本 / 密码 / 取色）的属性：四种控件共用 [`field_input`] 一份 `<input>` 视图类型（③）。
struct Field {
    /// `type` 属性
    ty: &'static str,
    id: String,
    /// `data-setting`
    key: Option<String>,
    /// `aria-labelledby`（div 行）
    aria: Option<String>,
    /// `spellcheck="false"`（文本 / 密码）
    no_spell: bool,
    placeholder: Option<String>,
    autocomplete_off: bool,
    /// 数字框的 `min` / `max` / `step` / `data-setting-default`（已按 JS 口径成串）
    num: Option<[String; 4]>,
}

/// 文本类原生输入框（属性顺序同各控件原先单写时：`type` `id` `data-setting` `aria-labelledby` `[spellcheck]`
/// `[placeholder]` `[autocomplete]` `[min max step data-setting-default]`，再 `prop:value` / `.is-invalid` / `disabled`；
/// 用不到的为 None 不写出，DOM 与四份各写时逐字节相同）。
fn field_input(
    f: Field,
    value: Signal<String>,
    invalid: Signal<bool>,
    disabled: Signal<bool>,
) -> impl IntoView {
    let [min, max, step, default] = match f.num {
        Some([a, b, c, d]) => [Some(a), Some(b), Some(c), Some(d)],
        None => [None, None, None, None],
    };
    view! {
        <input
            type=f.ty
            id=f.id
            data-setting=f.key
            aria-labelledby=f.aria
            spellcheck=f.no_spell.then_some("false")
            placeholder=f.placeholder
            autocomplete=f.autocomplete_off.then_some("off")
            min=min
            max=max
            step=step
            data-setting-default=default
            prop:value=move || value.get()
            class:is-invalid=move || invalid.get()
            disabled=move || disabled.get()
        />
    }
}

/// 本行控件是否禁用（依赖未开等；各控件共用的派生信号）。
fn disabled_of(meta: Memo<RowMeta>) -> Signal<bool> {
    Signal::derive(move || meta.with(|m| m.disabled))
}

/// 本行生效值按字符串回显（非字符串为空串）。
fn text_of(val: Memo<Value>) -> Signal<String> {
    Signal::derive(move || val.with(str_of))
}

/// 数字框（`data-setting-default` = 出厂值；值缺省时回显它）。`spec` = [min, max, step, 出厂值]。
fn number_view(
    id: String,
    key: Option<String>,
    aria: Option<String>,
    spec: [f64; 4],
    val: Memo<Value>,
    meta: Memo<RowMeta>,
) -> AnyView {
    let [min, max, step, default] = spec;
    let default = js_num(default);
    let fallback = default.clone();
    let shown = Signal::derive(move || {
        val.with(|v| match v {
            Value::Number(n) => js_num(n.as_f64().unwrap_or(0.0)),
            Value::String(s) if !s.is_empty() => s.clone(),
            _ => fallback.clone(),
        })
    });
    field_input(
        Field {
            ty: "number",
            id,
            key,
            aria,
            no_spell: false,
            placeholder: None,
            autocomplete_off: false,
            num: Some([js_num(min), js_num(max), js_num(step), default]),
        },
        shown,
        Signal::stored(false),
        disabled_of(meta),
    )
    .into_any()
}

/// 文本框（只读捕获框除外）；就地校验不过时 `.is-invalid`（安装目录 / 代理地址）。
fn text_input(
    id: String,
    key: Option<String>,
    aria: Option<String>,
    placeholder: Option<String>,
    autocomplete_off: bool,
    val: Memo<Value>,
    meta: Memo<RowMeta>,
) -> impl IntoView {
    field_input(
        Field {
            ty: "text",
            id,
            key,
            aria,
            no_spell: true,
            placeholder,
            autocomplete_off,
            num: None,
        },
        text_of(val),
        Signal::derive(move || meta.with(|m| m.err.is_some())),
        disabled_of(meta),
    )
}

/// 密钥：`span.input-wrap > input[type=password] + 眼睛`，已设置时 `.ctl` 末尾挂「已设置」（TS `syncSecretUi`）。
/// `ids` = [控件 id, 眼睛 id, 眼睛 aria 文案键]；眼睛的显隐切换在卡片委托里（只改 DOM，同 TS `bindSecretEyes`）。
fn secret_view(
    tr: Tr,
    ids: [String; 3],
    key: Option<String>,
    aria: Option<String>,
    autocomplete_off: bool,
    val: Memo<Value>,
    meta: Memo<RowMeta>,
) -> AnyView {
    let [id, eye_id, eye_key] = ids;
    let eye_label = eye_key.clone();
    let disabled = dis(meta);
    // 「已设置」也是 TS `highlightUnit` 会画的 `.hnt` 槽（在 `.setting-row` 单元里）
    let query = super::use_settings().query;
    let set = move || {
        val.with(|v| v.as_str().is_some_and(|s| !s.is_empty()))
            .then(|| {
                let text = move || t_or(tr, "settings.secretSet", "Set".to_owned());
                view! { <span class="hnt secret-set">{dom::hl_slot(query, text)}</span> }
            })
    };
    let input = field_input(
        Field {
            ty: "password",
            id,
            key,
            aria,
            no_spell: true,
            placeholder: None,
            autocomplete_off,
            num: None,
        },
        text_of(val),
        Signal::stored(false),
        disabled_of(meta),
    );
    view! {
        <span class="input-wrap">
            {input}
            <button
                type="button"
                class="btn icon suffix"
                id=eye_id
                data-i18n-aria=eye_key
                aria-label=tr_key(tr, eye_label)
                disabled=disabled
            >
                {icon("i-eye", "ic")}
            </button>
        </span>
        {set}
    }
    .into_any()
}

/// 下拉（也用于语言）。`attrs` = [id, data-setting, aria-labelledby]；选项 = (值, 文案键, 不翻译的文案)。
fn select_view(
    tr: Tr,
    attrs: [Option<String>; 3],
    options: Vec<(String, Option<String>, String)>,
    val: Memo<Value>,
    meta: Memo<RowMeta>,
) -> AnyView {
    let [id, key, aria] = attrs;
    let opts = options
        .into_iter()
        .map(|(value, label_key, label)| {
            let picked = value.clone();
            let text_key = label_key.clone();
            view! {
                <option
                    value=value
                    data-i18n=label_key
                    prop:selected=move || val.with(|v| v.as_str() == Some(picked.as_str()))
                >
                    {move || text_key.as_deref().map_or_else(|| label.clone(), |k| tr.get(k))}
                </option>
            }
            .into_any()
        })
        .collect_view();
    view! {
        <select
            id=id
            data-setting=key
            aria-labelledby=aria
            disabled=dis(meta)
        >
            {opts}
        </select>
    }
    .into_any()
}

/// 分段单选（`.seg[role=radiogroup]`，TS `ui/seg.ts`：每项 `tabindex=0`、选中 `aria-checked` + `.on`）。点击 / 方向键在卡片委托里。
fn seg_view(
    tr: Tr,
    attrs: [Option<String>; 3],
    items: Vec<(String, String)>,
    val: Memo<Value>,
    meta: Memo<RowMeta>,
) -> AnyView {
    let [id, key, aria] = attrs;
    let items = items
        .into_iter()
        .map(|(value, label_key)| {
            let picked = value.clone();
            let on = move || val.with(|v| v.as_str() == Some(picked.as_str()));
            let checked = on.clone();
            let text_key = label_key.clone();
            view! {
                <button
                    type="button"
                    class="seg-item"
                    class:on=on
                    role="radio"
                    data-value=value
                    aria-checked=move || if checked() { "true" } else { "false" }
                    tabindex="0"
                    disabled=dis(meta)
                >
                    <span data-i18n=label_key>{tr_key(tr, text_key)}</span>
                </button>
            }
            .into_any()
        })
        .collect_view();
    view! {
        <span class="seg" id=id data-setting=key role="radiogroup" aria-labelledby=aria>
            {items}
        </span>
    }
    .into_any()
}

/// 取色器 + `[.hex]` + 预设色点 / 「恢复默认」（TS：有色点时它们连同复位进 `.color-dots`，否则复位直接挂 `.ctl`）。
fn color_view(
    env: SettingsCtx,
    row: &SettingRowSchema,
    val: Memo<Value>,
    meta: Memo<RowMeta>,
    aria: Option<String>,
) -> AnyView {
    let SettingControl::Color {
        reset_id,
        reset_color,
        reset_aria_key,
        hex_id,
        dots,
    } = &row.control
    else {
        return ().into_any();
    };
    let tr = env.app.tr;
    // 只有背景色行带 hex 回显槽，也只有它要算「让位给基底」
    let echo = hex_id.is_some().then(|| {
        Memo::new(move |_| {
            crate::state::track_value(&env.frame);
            env.app.state.with_untracked(|s| {
                s.as_deref()
                    .map(|s| bg_echo(&s.settings, crate::skin::prefers_light()))
                    .unwrap_or_default()
            })
        })
    });
    let key = row.key.clone().unwrap_or_default();
    // 本页刚改过（待确认）就显示刚选的色，不再按旧帧算让位
    let yielded = move || {
        let pending = env.book.with(|b| b.pending.contains_key(&key));
        echo.filter(|_| !pending)
            .and_then(|e| e.with(|(color, y)| y.then(|| color.clone())))
    };
    let shown = {
        let yielded = yielded.clone();
        move || yielded().unwrap_or_else(|| val.with(str_of))
    };
    let hex = hex_id.clone().map(|hid| {
        let text = move || {
            yielded().map_or_else(
                || val.with(str_of),
                |color| tr.fmt("skin.bgFollowsBase", &[("color", color.as_str())]),
            )
        };
        view! { <span class="hex" id=hid>{text}</span> }
    });
    let reset_key = reset_aria_key.clone();
    let reset_label = reset_key.clone();
    let reset_tip = reset_key.clone();
    let disabled = dis(meta);
    let reset_btn = view! {
        <button
            type="button"
            class="btn ghost icon sm color-reset"
            id=reset_id.clone()
            data-color=reset_color.clone()
            data-i18n-aria=reset_key.clone()
            data-i18n-tip=reset_key
            aria-label=tr_key(tr, reset_label)
            data-tip=tr_key(tr, reset_tip)
            disabled=disabled
        >
            {icon("i-reset", "ic")}
        </button>
    };
    let tail = if dots.is_empty() {
        reset_btn.into_any()
    } else {
        let dots = dots
            .iter()
            .map(|d| color_dot(tr, d, val, meta))
            .collect_view();
        view! { <span class="color-dots">{dots}{reset_btn}</span> }.into_any()
    };
    let input = field_input(
        Field {
            ty: "color",
            id: row.id.clone(),
            key: row.key.clone(),
            aria,
            no_spell: false,
            placeholder: None,
            autocomplete_off: false,
            num: None,
        },
        Signal::derive(shown),
        Signal::stored(false),
        disabled_of(meta),
    );
    view! {
        {input}
        {hex}
        {tail}
    }
    .into_any()
}

/// 预置色点（底色经 CSSOM 写；`aria-pressed` = 当前强调色）。
fn color_dot(tr: Tr, dot: &SettingColorDot, val: Memo<Value>, meta: Memo<RowMeta>) -> AnyView {
    let color = dot.color.clone();
    let aria = dot.aria_key.clone();
    let pressed = move || val.with(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(&color)));
    view! {
        <button
            type="button"
            class="color-dot"
            data-color=dot.color.clone()
            data-i18n-aria=dot.aria_key.clone()
            aria-label=tr_key(tr, aria)
            aria-pressed=move || if pressed() { "true" } else { "false" }
            style=("background", dot.color.clone())
            disabled=dis(meta)
        ></button>
    }
    .into_any()
}

/// 底图：选择 / 缩略图 / 移除（行 id 在行根上）。移除在没有底图时不可点。
fn image_view(
    env: SettingsCtx,
    pick: &SettingButton,
    thumb_id: &str,
    remove: &SettingButton,
    val: Memo<Value>,
    meta: Memo<RowMeta>,
) -> AnyView {
    let tr = env.app.tr;
    let has_image = move || val.with(|v| v.as_str().is_some_and(|s| !s.is_empty()));
    let no_image = Signal::derive(move || meta.with(|m| m.disabled) || !has_image());
    view! {
        {row_button(tr, pick, meta)}
        <span
            class="skin-bg-thumb"
            id=thumb_id.to_owned()
            class:has-image=has_image
            style=("background-image", move || dom::thumb_css(&val.with(str_of)))
        ></span>
        {button_view(
            tr,
            remove.id.clone(),
            remove.icon.clone(),
            remove.label_key.clone(),
            variant_class(remove.variant),
            no_image,
        )}
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(mode: SettingRowMode, when: Option<SettingNormalWhen>) -> SettingRowSchema {
        SettingRowSchema {
            id: "set-x".to_owned(),
            mode,
            normal_when: when,
            ..SettingRowSchema::default()
        }
    }

    /// TS `applyUiModeLayout`：专家组的行恒在组里；两种模式都在的行普通模式搬去平铺；普通模式专属行只在普通模式出现；
    /// `set-updates` 在没配更新源时普通模式不出（留在组里），「正在生效的专家设置」一项都没有时整行不出。
    #[test]
    fn rows_land_where_the_ts_layout_puts_them() {
        let expert = row(SettingRowMode::ExpertOnly, None);
        assert_eq!(place(&expert, true, true, true), Place::Fold);
        assert_eq!(place(&expert, false, true, true), Place::Fold);
        let both = row(SettingRowMode::Both, None);
        assert_eq!(place(&both, true, false, false), Place::Normal);
        assert_eq!(place(&both, false, false, false), Place::Fold);
        let updates = row(
            SettingRowMode::Both,
            Some(SettingNormalWhen::UpdateSourceConfigured),
        );
        assert_eq!(place(&updates, true, false, false), Place::Fold);
        assert_eq!(place(&updates, true, true, false), Place::Normal);
        let detail = row(SettingRowMode::NormalOnly, None);
        assert_eq!(place(&detail, true, false, false), Place::Normal);
        assert_eq!(place(&detail, false, false, false), Place::Hidden);
        let active = row(
            SettingRowMode::NormalOnly,
            Some(SettingNormalWhen::ExpertActive),
        );
        assert_eq!(place(&active, true, false, false), Place::Hidden);
        assert_eq!(place(&active, true, false, true), Place::Normal);
    }

    /// TS `rowClass`：`col` 在前，依赖类按表序；多依赖（回合音量）两条都挂。
    #[test]
    fn row_class_matches_settings_meta_row_class() {
        let mut r = row(SettingRowMode::ExpertOnly, None);
        assert_eq!(row_class(&r), "setting-row row");
        r.deps = vec!["dep-turn-sound".to_owned(), "dep-overlay".to_owned()];
        assert_eq!(
            row_class(&r),
            "setting-row row dep dep-turn-sound dep-overlay"
        );
        r.col = true;
        r.deps = vec!["dep-proxy-manual".to_owned()];
        assert_eq!(row_class(&r), "setting-row row col dep dep-proxy-manual");
    }

    #[test]
    fn version_core_takes_the_first_triple() {
        assert_eq!(version_core("0.9.1"), "0.9.1");
        assert_eq!(version_core("v0.9.1-beta.2"), "0.9.1");
        assert_eq!(version_core("v10.20.30.4"), "10.20.30");
        assert_eq!(version_core("1.2.x3.4.5"), "3.4.5");
        assert_eq!(version_core("1.2"), "");
        assert_eq!(version_core(""), "");
        assert!(is_new(Some("0.9.1"), "0.9.1"));
        assert!(!is_new(Some("0.9.1"), "0.9.2"));
        assert!(!is_new(Some("0.9.1"), ""), "取不到应用版本时一行都不算新");
        assert!(!is_new(None, "0.9.1"));
    }

    #[test]
    fn highlight_range_is_case_insensitive_and_byte_safe() {
        assert_eq!(hit_range("Overlay Opacity", "opa"), Some((8, 11)));
        assert_eq!(hit_range("悬浮层不透明度", "透明"), Some((12, 18)));
        assert_eq!(hit_range("Overlay", ""), None);
        assert_eq!(hit_range("Overlay", "zz"), None);
    }

    /// TS `rangeLabelText` / `rangeFillPercent`。
    #[test]
    fn range_echo_matches_ts() {
        assert_eq!(range_label(0.94, None), "94%");
        assert_eq!(range_label(0.555, None), "56%");
        assert_eq!(range_label(6.0, Some("px")), "6px");
        assert_eq!(range_label(6.4, Some("px")), "6px");
        assert_eq!(fill_pct(0.6, 0.3, 0.9), "50%");
        assert_eq!(fill_pct(1.0, 0.3, 0.9), "100%");
        assert_eq!(fill_pct(0.1, 0.3, 0.9), "0%");
        assert_eq!(fill_pct(0.5, 1.0, 1.0), "50%", "min == max 算不出");
        assert_eq!(fill_pct(f64::NAN, 0.0, 1.0), "50%");
    }

    fn tr_with(pairs: &[(&str, &str)]) -> Tr {
        let tr = Tr::default();
        let dict = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        tr.set(crate::i18n::I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    /// r14：页面现场填字的槽（宿主表的 `labelText` / `hintText`）照 TS `tOr`：字典有键取译文、缺键写表给的回退句；
    /// 有固定文案键的行仍按键取词。
    #[test]
    fn slot_text_follows_ts_t_or() {
        let slot = SettingSlotText {
            key: "settings.recordFriendly".to_owned(),
            fallback: "Count friendly matches in stats".to_owned(),
        };
        let zh = tr_with(&[
            ("settings.recordFriendly", "好友对战计入战绩"),
            ("settings.checkUpdates", "检查更新"),
        ]);
        assert_eq!(label_of(zh, None, Some(&slot)), "好友对战计入战绩");
        assert_eq!(
            label_of(tr_with(&[]), None, Some(&slot)),
            "Count friendly matches in stats",
            "缺键写回退句"
        );
        assert_eq!(label_of(zh, None, None), "");
        assert_eq!(
            label_of(zh, Some("settings.checkUpdates"), Some(&slot)),
            "检查更新"
        );
    }

    /// 真机验收缺陷 #5：专家折叠组按行表顺序铺——同组手写行之后的通用行跟着手写行排在宿主之后
    /// （「备份占用上限」紧跟「数据与备份」，与普通模式同序）；别组、手写行之前的通用行仍在宿主里。
    #[test]
    fn rows_after_a_handwritten_row_follow_it() {
        let at = |group, control| SettingRowSchema {
            group,
            control,
            ..row(SettingRowMode::Both, None)
        };
        let quota = SettingControl::Number {
            min: 0.0,
            max: 200.0,
            step: 0.5,
            default_value: 2.0,
        };
        let rows = [
            at(SettingGroup::System, SettingControl::Switch),
            at(SettingGroup::System, SettingControl::UiMode),
            at(SettingGroup::Data, SettingControl::Switch),
            at(
                SettingGroup::Data,
                SettingControl::Actions { buttons: vec![] },
            ),
            at(SettingGroup::Data, quota),
            at(SettingGroup::Streamer, SettingControl::Switch),
        ];
        let pass: Vec<bool> = (0..rows.len()).map(|i| after_host(&rows, i)).collect();
        assert_eq!(pass, [false, true, false, true, true, false]);
    }

    #[test]
    fn label_wiring_follows_r9_x5() {
        assert!(native_labelled(&SettingControl::Seg { options: vec![] }));
        assert!(native_labelled(&SettingControl::UiMode));
        assert!(!native_labelled(&SettingControl::Actions {
            buttons: vec![]
        }));
        assert!(handwritten(&SettingControl::UiMode));
        assert!(!handwritten(&SettingControl::Switch));
        assert!(id_on_root(&SettingControl::Actions { buttons: vec![] }));
        assert!(!id_on_root(&SettingControl::Switch));
        // A10：原 `meta_memo` 函数体源码锁改为驱动抽出的 `dot_key`
        let keyed = |control| SettingRowSchema {
            key: Some("uiMode".to_owned()),
            control,
            ..row(SettingRowMode::Both, None)
        };
        assert_eq!(
            dot_key(&keyed(SettingControl::UiMode)),
            None,
            "模式开关行不亮保存点（TS 的模式开关不挂 data-setting）"
        );
        assert_eq!(
            dot_key(&keyed(SettingControl::Switch)).map(String::as_str),
            Some("uiMode"),
            "其余有键的行照常亮点"
        );
        assert_eq!(
            dot_key(&row(SettingRowMode::Both, None)),
            None,
            "无键行不亮点"
        );
        assert!(checked_of(&Value::Bool(true)));
        assert!(checked_of(&Value::String("expert".to_owned())));
        assert!(!checked_of(&Value::String("normal".to_owned())));
        assert!(!checked_of(&Value::Null));
    }
}
