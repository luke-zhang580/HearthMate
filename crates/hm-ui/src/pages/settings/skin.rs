//! 设置页 · 外观组的皮肤编辑器（WASM 批 3，w3-ui-settings-skin；台账 `ir2/raw/C.md` §1.1 M-08）。
//!
//! 对照 TS：`src/renderer/src/appSettings.ts` 的「外观组 · 皮肤」段（`SKIN_KEYS` 1376 行起至 `bindColorDots` 2134 行）
//! 与 `src/renderer/index.html` `#tab-settings` 外观组（3405–3463 行）。DOM / id / 类名逐元素对应（验收靠 D2 截图对拍）。
//!
//! # 一个组件，设置行作为 children
//!
//! v2 外观组左栏：`div#skin-presets` → 设置行宿主
//! `div[data-setting-rows="appearance"]`（宿主 `get-settings-ui-schema` 驱动、core 包的通用行组件渲染）→
//! `details#skin-advanced-fold` → 底部 `.btn-row`。设置行夹在中间，所以 [`SkinEditor`] 收 core 包的行宿主作 `children`
//! （core `fold_body`：`<skin::SkinEditor>{rows_host(…)}</skin::SkinEditor>`），右栏放实时预览，左栏放预设画廊（[`gallery`]）、
//! children、高级层 JSON 折叠 +「全部重置外观 / 另存为预设」（[`advanced`]）。另挂简单层控件（core 包渲染的 `range` /
//! `color` / `select` 皮肤行）拖动 / 取色期间的即时预览（窗口级事件委托，[`install_live_preview`]），以及用户预设的首次加载。
//!
//! 与 core 包的接口（`super::SettingsCtx`，IMPL-BRIEF-r12 §3）：写设置一律走 `SettingsCtx::write`（每键序号 / 保存点 /
//! 待确认层 / 失败 toast / `skinIssues` 记账，TS `writeSettings`）；core 包写回时被宿主皮肤闸摘掉的原因落在
//! `SettingsCtx::skin_issues`，本组件据此列 `#skin-msg` 与原因行（TS `noteSkinIssues`，[`install_host_issues`]）；编辑框按
//! `SettingsCtx::settings`（落盘 ⊕ 待确认层）回填。基底分段的 D2-01 连带写底色、背景色「恢复默认」的 `presetBgColor`、底色
//! 「跟随基底」回显、底图缩略图与选图 / 移除由通用行请求本模块的宿主草稿结果；这几处不经 input / select
//! 的控件的即时换肤由 core 调本模块的 [`preview_patch`]（r13 ⑦）。
//!
//! # 皮肤只有宿主一份实现
//!
//! 令牌表由 `crate::skin` 直接应用宿主 `AppState.skin`（`SkinFrameVM`）。本页的即时预览、`skin.issue.*` 原因行、高级层
//! 校验、预设缩略图、导出 / 另存 / 生成的 JSON 均消费宿主只读 `skin-evaluate-draft` 或预设列表结果。
//! 最新完整输入与页面代次共同保护回包；单飞预览只保留最新待求值输入。主窗 `SkinVM` 经
//! `crate::skin::apply_preview` 走同一条注入路径；写回落盘后宿主回流的 VM 按值守卫照常应用。
//!
//! # 读的帧字段
//!
//! 只读 `settings`（12 个 `skin*` 键、`overlayOpacity`、`prevSettingsSnapshot`）与 `lang`；令牌表那一路读 `skin`
//! （在 `crate::skin`）。写设置走 `SettingsCtx::write`（`set-setting`），用户预设走 `skin-preset-*`，画廊「恢复上一个」走
//! `restore-prev-settings {kind: skin}`，导入 / 导出走 `skin-import` / `skin-export`。
//!
//! # 状态
//!
//! TS 的模块级变量（用户预设表、表单消息、原因行、按钮 loading、`lastSkinSig`）放 `thread_local` 底账：字段是
//! `ArcRwSignal`（不挂页面 Owner，壳切页卸掉组件后照样在、异步回包随时可写；同 `pages::matches::store`）。

mod advanced;
mod evaluation;
mod gallery;
mod preview;

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::sync::Arc;

use hm_contract::ipc::{IpcReply, SkinBuiltinPreset, SkinDraftReply, UserSkinPreset};
use hm_contract::prev_settings::{
    compose_snapshot, SettingsSnapshotKind, PREV_SETTINGS_SNAPSHOT_MAX_BYTES,
};
use hm_contract::skin::{SkinIssueParam, SkinIssueVM, SkinSettings};
use hm_contract::types::SkinBgMode;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{Map, Value};
use wasm_bindgen::{JsCast, JsValue};

use super::{use_settings, SettingsCtx};
use crate::app::{MainSettings, MainState};
use crate::bridge::{self, BridgeError};
use crate::feedback::{toast, ToastKind};
use crate::i18n::{I18n, Tr};
use crate::pages::js_num;
use crate::pages::status_page::report_refused;

/* ───────────────────────── 组件 ───────────────────────── */

/// 外观组的内容（`details.settings-fold[data-group="appearance"]` 的 `<summary>` 之后，外壳归 core）：预览框、预设画廊、
/// `children`（core 包的设置行宿主 `div[data-setting-rows="appearance"]`）、高级层折叠与底部按钮行。
#[component]
pub(crate) fn SkinEditor(children: Children) -> impl IntoView {
    let env = use_settings();
    evaluation::mount();
    install_live_preview(env);
    install_host_issues(env);
    ensure_presets(env.app.tr);
    view! {
        <div class="skin-editor-layout">
        <div class="skin-editor-controls">
            {gallery::gallery(env)}
            {children()}
            {advanced::advanced(env)}
        </div>
        <preview::SkinPreview/>
        </div>
    }
}

/* ───────────────────────── 底账 ───────────────────────── */

/// 表单消息 `#skin-msg` 与原因行 `.note` 的色档（类名后缀 + 图标同 TS `showSkinMsg` / `renderSkinNotes`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Ok,
    Warn,
    Err,
}

impl Tone {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Err => "err",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Ok => "i-ok-f",
            Self::Warn => "i-warn-f",
            Self::Err => "i-err-f",
        }
    }
}

/// `#skin-msg` 的文案来源（存码不存句：切语言时随取词重渲染）。
#[derive(Clone, Debug, PartialEq)]
enum MsgText {
    /// 一条皮肤提示（`skin.issue.<code>`）
    Issue(SkinIssueVM),
    /// 校验通过的结论（`skin.msg.ok`，按覆盖的变量数取复数）
    OkCount(usize),
    /// 带警告的结论（`skin.msg.warn`，按警告条数取复数）
    WarnCount(usize),
    /// 校验不过却没有原因（引擎不会这样；TS `tOr('settings.saveFailed', 'Invalid')`）
    Invalid,
}

#[derive(Clone, Debug, PartialEq)]
struct Msg {
    tone: Tone,
    text: MsgText,
}

/// 一行原因（`#skin-warn-host > p.note.err|warn`）。
#[derive(Clone, Debug, PartialEq)]
struct Note {
    tone: Tone,
    issue: SkinIssueVM,
}

/// 整窗口一份的编辑器底账（TS 模块级变量）。
struct SkinStore {
    /// `#skin-msg`（`None` = 只有 `form-msg` 类、没有内容）
    msg: ArcRwSignal<Option<Msg>>,
    /// `#skin-warn-host` 的原因行：errors 在前、warnings 在后
    notes: ArcRwSignal<Vec<Note>>,
    /// 用户预设（`skin-preset-list`；TS `userSkinPresets`）
    presets: ArcRwSignal<Arc<Vec<UserSkinPreset>>>,
    /// loading 中的按钮 id（TS `withButtonLoading`：导入 / 导出）
    busy: ArcRwSignal<Option<&'static str>>,
    evaluation: ArcRwSignal<Option<Arc<SkinDraftReply>>>,
    builtins: ArcRwSignal<Arc<Vec<SkinBuiltinPreset>>>,
    default_thumb: ArcRwSignal<[String; 8]>,
}

impl SkinStore {
    fn new() -> Self {
        Self {
            msg: ArcRwSignal::new(None),
            notes: ArcRwSignal::new(Vec::new()),
            presets: ArcRwSignal::new(Arc::new(Vec::new())),
            busy: ArcRwSignal::new(None),
            evaluation: ArcRwSignal::new(None),
            builtins: ArcRwSignal::new(Arc::new(Vec::new())),
            default_thumb: ArcRwSignal::new(Default::default()),
        }
    }
}

thread_local! {
    static STORE: SkinStore = SkinStore::new();
    /// 用户预设已经要过一次（TS `bindAppearanceEvents` 只绑一次 → `reloadUserSkinPresets` 每窗口只自动拉一次）
    static PRESETS_REQUESTED: Cell<bool> = const { Cell::new(false) };
    /// 简单层控件正在本地预览、还没回到宿主那一套（失焦时据此决定要不要扳回）
    static PREVIEWING: Cell<bool> = const { Cell::new(false) };
}

/// 访问底账（在视图闭包里读即订阅）。
fn sto<R>(f: impl FnOnce(&SkinStore) -> R) -> R {
    STORE.with(f)
}

fn show_msg(tone: Tone, text: MsgText) {
    sto(|s| s.msg.set(Some(Msg { tone, text })));
}

fn set_notes(notes: Vec<Note>) {
    sto(|s| s.notes.set(notes));
}

/// 本地校验 / 守卫的提示 → 原因行（TS `renderSkinNotes(warnings, errors)`：errors 走 `.note.err` 在前）。
fn notes_of(errors: &[SkinIssueVM], warnings: &[SkinIssueVM]) -> Vec<Note> {
    let err = errors.iter().map(|i| Note {
        tone: Tone::Err,
        issue: i.clone(),
    });
    let warn = warnings.iter().map(|i| Note {
        tone: Tone::Warn,
        issue: i.clone(),
    });
    err.chain(warn).collect()
}

/// 宿主皮肤闸给的原因（TS `noteSkinIssues`：`set-setting` 的 `skinIssues`（经 core 包的 `SettingsCtx::skin_issues`）/
/// `restore-prev-settings` 的 `skinIssues` / `skin-import` 的 `issues`）：表单消息显示首条、逐条列 `.note.err`。没有原因返回 `false`。
fn note_host_issues(issues: &[SkinIssueVM]) -> bool {
    let Some(first) = issues.first() else {
        return false;
    };
    show_msg(Tone::Err, MsgText::Issue(first.clone()));
    set_notes(
        issues
            .iter()
            .map(|issue| Note {
                tone: Tone::Err,
                issue: issue.clone(),
            })
            .collect(),
    );
    true
}

/* ───────────────────────── 文案 ───────────────────────── */

/// 参数值按 JS `String(v)` 口径（数写 `64` 不写 `64.0`）。
fn param_text(p: &SkinIssueParam) -> String {
    match p {
        SkinIssueParam::Num(n) => js_num(*n),
        SkinIssueParam::Text(s) => s.clone(),
    }
}

/// 皮肤提示码 → 当前语言的一句话（TS `skinIssueText`，D1-09）：模板 `skin.issue.<code>`，变量即 `params`；
/// `params.n` 是数时走复数（英文 n = 1 取 `.one`；非整数在两种语言都是 `other` 档）。
fn issue_text(d: &I18n, issue: &SkinIssueVM) -> String {
    let key = format!("skin.issue.{}", issue.code.as_str());
    let vars: Vec<(&str, String)> = issue
        .params
        .iter()
        .flatten()
        .map(|(k, v)| (k.as_str(), param_text(v)))
        .collect();
    let refs: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
    match issue.params.as_ref().and_then(|p| p.get("n")) {
        Some(SkinIssueParam::Num(n)) if n.fract() == 0.0 && n.abs() < 1e15 => {
            d.format_plural(&key, *n as i64, &refs)
        }
        _ => d.format(&key, &refs),
    }
}

fn msg_text(d: &I18n, text: &MsgText) -> String {
    match text {
        MsgText::Issue(issue) => issue_text(d, issue),
        // 两种计数结论各以字面键调 format_plural：i18n 审计按调用点认 `<键>.one` 复数变体（r15b NEW-ci-03）
        MsgText::OkCount(n) => d.format_plural("skin.msg.ok", *n as i64, &[]),
        MsgText::WarnCount(n) => d.format_plural("skin.msg.warn", *n as i64, &[]),
        MsgText::Invalid => d.text_or("settings.saveFailed", "Invalid"),
    }
}

/* ───────────────────────── 设置切片 ───────────────────────── */

/// 外观组的 12 个 `skin*` 键（TS `SKIN_KEYS`，顺序即快照 / 「全部重置外观」补丁的键序）。
const SKIN_KEYS: [&str; 12] = [
    "skinPreset",
    "skinBase",
    "skinBgMode",
    "skinBgColor",
    "skinBgImage",
    "skinBgMask",
    "skinBgBlur",
    "skinBgFit",
    "skinAccent",
    "skinClassScheme",
    "skinSemanticScheme",
    "skinAdvancedJson",
];

/// 读当前帧的设置与语言（不订阅；事件 / 异步里用）。首帧前为 `None`（TS `liveState()?.settings` 缺席即返回）。
fn with_settings<R>(env: SettingsCtx, f: impl FnOnce(&MainSettings, &str) -> R) -> Option<R> {
    env.app
        .state
        .with_untracked(|s| s.as_ref().map(|s| f(&s.settings, &s.lang)))
}

/// 12 个 `skin*` 键 → 线上补丁（键序同 [`SKIN_KEYS`]；枚举按 serde 字面量）。
fn skin_settings_map(ss: &SkinSettings) -> Map<String, Value> {
    let mut m = Map::new();
    let mut put = |key: &str, value: Value| {
        m.insert(key.to_owned(), value);
    };
    put("skinPreset", Value::from(ss.skin_preset.as_str()));
    put("skinBase", Value::from(ss.skin_base.as_str()));
    put("skinBgMode", Value::from(ss.skin_bg_mode.as_str()));
    put("skinBgColor", Value::from(ss.skin_bg_color.as_str()));
    put("skinBgImage", Value::from(ss.skin_bg_image.as_str()));
    put("skinBgMask", Value::from(ss.skin_bg_mask));
    put("skinBgBlur", Value::from(ss.skin_bg_blur));
    put("skinBgFit", Value::from(ss.skin_bg_fit.as_str()));
    put("skinAccent", Value::from(ss.skin_accent.as_str()));
    put(
        "skinClassScheme",
        Value::from(ss.skin_class_scheme.as_str()),
    );
    put(
        "skinSemanticScheme",
        Value::from(ss.skin_semantic_scheme.as_str()),
    );
    put(
        "skinAdvancedJson",
        Value::from(ss.skin_advanced_json.as_str()),
    );
    m
}

fn set_some<T>(slot: &mut T, value: Option<T>) {
    if let Some(value) = value {
        *slot = value;
    }
}

/// TS `{ ...s, [key]: raw }` 落到皮肤输入上：只认 12 个 `skin*` 键，值的类型不对就不改。
fn patch_skin(ss: &mut SkinSettings, key: &str, v: &Value) {
    use crate::tree_de as de;
    let text = || v.as_str().map(str::to_owned);
    match key {
        "skinPreset" => set_some(&mut ss.skin_preset, text()),
        "skinBase" => set_some(&mut ss.skin_base, de::skin_base(v).ok()),
        "skinBgMode" => set_some(&mut ss.skin_bg_mode, de::skin_bg_mode(v).ok()),
        "skinBgColor" => set_some(&mut ss.skin_bg_color, text()),
        "skinBgImage" => set_some(&mut ss.skin_bg_image, text()),
        "skinBgMask" => set_some(&mut ss.skin_bg_mask, v.as_f64()),
        "skinBgBlur" => set_some(&mut ss.skin_bg_blur, v.as_f64()),
        "skinBgFit" => set_some(&mut ss.skin_bg_fit, de::skin_bg_fit(v).ok()),
        "skinAccent" => set_some(&mut ss.skin_accent, text()),
        "skinClassScheme" => set_some(&mut ss.skin_class_scheme, de::skin_class_scheme(v).ok()),
        "skinSemanticScheme" => set_some(
            &mut ss.skin_semantic_scheme,
            de::skin_semantic_scheme(v).ok(),
        ),
        "skinAdvancedJson" => set_some(&mut ss.skin_advanced_json, text()),
        _ => {}
    }
}

/// 写皮肤快照（TS `snapshotOf(s, SKIN_KEYS, 'skin')`，槽位读写在 `hm_contract::prev_settings`）：另一类快照保留；
/// 这一类自己都放不下时提示 `toast.snapshotTooLarge`、槽位原样。
fn skin_snapshot(d: &I18n, s: &MainSettings) -> String {
    let body = skin_settings_map(&SkinSettings::from(s));
    if let Some(json) = compose_snapshot(
        &s.prev_settings_snapshot,
        SettingsSnapshotKind::Skin,
        body,
        PREV_SETTINGS_SNAPSHOT_MAX_BYTES,
    ) {
        return json;
    }
    toast(
        ToastKind::Warn,
        d.text_or(
            "toast.snapshotTooLarge",
            "Too many settings changed to keep an undo snapshot this time",
        ),
    );
    if s.prev_settings_snapshot.is_empty() {
        "{}".to_owned()
    } else {
        s.prev_settings_snapshot.clone()
    }
}

/* ───────────────────────── 即时预览与原因行（TS applyLiveSkin） ───────────────────────── */

/// 原因行 / 预览的签名（TS `lastSkinSig` = 语言 + 皮肤输入；`skinBase` 在入口按系统偏好落档）。
#[derive(Clone, Debug, PartialEq)]
struct LiveSig {
    ss: SkinSettings,
    prefers_light: bool,
    opacity: f64,
    lang: String,
    restore: Option<SkinSettings>,
}

impl LiveSig {
    fn new(ss: SkinSettings, s: &MainSettings, lang: &str, prefers_light: bool) -> Self {
        let previous = hm_contract::prev_settings::read_snapshot(
            &s.prev_settings_snapshot,
            SettingsSnapshotKind::Skin,
        );
        let restore = (!previous.is_empty()).then(|| {
            let mut restored = SkinSettings::from(s);
            for (key, value) in previous {
                patch_skin(&mut restored, &key, &value);
            }
            restored
        });
        Self {
            ss,
            prefers_light,
            opacity: s.overlay_opacity,
            lang: lang.to_owned(),
            restore,
        }
    }
}

fn apply_live(sig: LiveSig, inject: bool) {
    evaluation::request(sig, inject);
}

/// 签名作废（TS「全部重置外观」的 `lastSkinSig = ''`）：下一次 [`apply_live`] 一定重算 / 注入。
fn forget_live() {
    evaluation::invalidate();
}

/// 外观组写回失败（分段 / 色点 / 「恢复默认」、画廊预设、「全部重置外观」；NEW-r13-settings-03）：令牌表扳回宿主那一套，
/// 签名与原因行按落盘值重算。对齐 TS：`writeSettings` 失败 → `settle` 清 `lastSettingsFp` 并 `scheduleRender` →
/// `renderSettings` 的 `applyLiveSkin(落盘值)`，`lastSkinSig` 随之换成落盘值的签名。此前只扳令牌表：`LIVE_SIG` 停在
/// 失败那次预览上，紧接着重点同一项时 [`apply_live`] 按签名相同短路、没有当场换肤，原因行也停在失败预览的结果上。
pub(super) fn revert_failed_write(env: SettingsCtx) {
    forget_live();
    // settle 已按键撤掉本次失败值；剩余 pending 属于更新的预览/成功但等帧的写入。
    // 从落盘值叠加剩余值，只回退仍属于本次失败的字段。
    let pending = env
        .book
        .try_with_untracked(|b| b.pending.clone())
        .unwrap_or_default();
    if pending.keys().any(|k| k.starts_with("skin")) {
        forget_live();
        preview_with(env, |_| {});
    } else {
        sto(|s| s.evaluation.set(None));
        crate::skin::reapply();
        resync_saved(with_settings(env, |s, lang| {
            saved_sig(s, lang, crate::skin::prefers_light_now())
        }));
    }
}

/// 落盘值的签名：皮肤输入取落盘设置（不是失败那次预览）。
fn saved_sig(s: &MainSettings, lang: &str, prefers_light: bool) -> LiveSig {
    LiveSig::new(SkinSettings::from(s), s, lang, prefers_light)
}

/// 写失败后按落盘值重算签名与原因行（不注入：令牌表已由 `crate::skin::reapply` 扳回宿主那一套）；
/// 拿不到落盘设置时签名作废，下一次预览一定重算。
fn resync_saved(saved: Option<LiveSig>) {
    match saved {
        Some(saved) => apply_live(saved, false),
        None => forget_live(),
    }
}

/// 按当前设置改几个皮肤键后预览（TS `applyLiveSkin({ ...s, ...patch })`）。
fn preview_with(env: SettingsCtx, edit: impl FnOnce(&mut SkinSettings)) {
    if let Some(mut sig) = current_sig(env) {
        edit(&mut sig.ss);
        apply_live(sig, true);
    }
}

fn current_sig(env: SettingsCtx) -> Option<LiveSig> {
    let pending = env
        .book
        .try_with_untracked(|b| b.pending.clone())
        .unwrap_or_default();
    with_settings(env, |s, lang| {
        let mut ss = SkinSettings::from(s);
        for (key, value) in &pending {
            patch_skin(&mut ss, key, value);
        }
        let mut sig = LiveSig::new(ss, s, lang, crate::skin::prefers_light_now());
        if let Some(opacity) = pending.get("overlayOpacity").and_then(Value::as_f64) {
            sig.opacity = opacity;
        }
        sig
    })
}

pub(super) fn draft_result() -> Option<Arc<SkinDraftReply>> {
    sto(|s| s.evaluation.get())
}

async fn evaluate_current(env: SettingsCtx) -> Option<((u64, u64), LiveSig, Arc<SkinDraftReply>)> {
    let sig = current_sig(env)?;
    let generation = evaluation::begin_action();
    let reply = evaluation::evaluate(&sig).await?;
    (evaluation::action_current(generation) && current_sig(env).as_ref() == Some(&sig))
        .then_some((generation, sig, reply))
}

pub(super) fn change_base(env: SettingsCtx, value: String) {
    spawn_local(async move {
        let Some((_, _, reply)) = evaluate_current(env).await else {
            return;
        };
        let index = match value.as_str() {
            "light" => 1,
            "auto" => 2,
            _ => 0,
        };
        let mut patch = Map::new();
        patch.insert("skinBase".into(), Value::String(value));
        if let Some(color) = &reply.base_bg_colors[index] {
            patch.insert("skinBgColor".into(), Value::String(color.clone()));
        }
        super::actions::write_skin(env, patch);
    });
}

pub(super) fn reset_background(env: SettingsCtx) {
    spawn_local(async move {
        let Some((_, _, reply)) = evaluate_current(env).await else {
            return;
        };
        super::actions::write_skin(
            env,
            [(
                "skinBgColor".into(),
                Value::String(reply.reset_bg_color.clone()),
            )]
            .into_iter()
            .collect(),
        );
    });
}

pub(super) fn background_echo(env: SettingsCtx) -> (String, bool) {
    sto(|s| s.evaluation.track());
    current_sig(env)
        .and_then(|sig| evaluation::cached(&sig))
        .map_or_else(
            || with_settings(env, |s, _| (s.skin_bg_color.clone(), false)).unwrap_or_default(),
            |r| (r.bg_color.clone(), r.bg_yielded),
        )
}

/// 外观组里不经 input / select 的控件（基底 / 背景模式分段、色点、颜色「恢复默认」、选图 / 移除底图）当场换肤（TS 各处
/// `applyLiveSkin({ ...s, ...patch })`，r13 ⑦）：按当前帧改补丁里的皮肤键后预览（非皮肤键不认）。宿主回推的那一套照常
/// 按值守卫应用（以宿主为准）；写回失败由调用方 `crate::skin::reapply` 扳回。
pub(super) fn preview_patch(env: SettingsCtx, patch: &Map<String, Value>) {
    evaluation::begin_action();
    super::actions::preview_skin_values(env, patch);
    preview_with(env, |ss| {
        for (key, value) in patch {
            patch_skin(ss, key, value);
        }
    });
}

/// 帧回流时重算原因行（TS `renderSettings` 每轮的 `applyLiveSkin(s)`；签名没变即跳过）。
///
/// 签名只随它的输入重算：落盘设置（`env.frame` 按值去重，12 个皮肤键与 `overlayOpacity`）、语言（换语言时 `Tr` 先换）、系统
/// 深浅色。LOG-r12 §6.2 P4：此前订阅整帧，每个热帧都克隆 12 个皮肤键（高级层最大 64 KB）再比一遍。
fn install_live_notes(env: SettingsCtx) {
    let sig = live_sig_memo(env.frame, env.app.state, env.app.tr);
    Effect::new(move |_| {
        sig.track();
        env.settings.track();
        if let Some(sig) = current_sig(env) {
            let inject = env
                .book
                .with_untracked(|b| b.pending.keys().any(|k| k.starts_with("skin")));
            apply_live(sig, inject);
        }
    });
}

/// [`install_live_notes`] 的签名记忆：经 [`settled_memo`](super::counters::settled_memo) 订阅落盘设置（`frame`），另订阅
/// 语言（`tr`）与系统深浅色；整帧只 `with_untracked` 读，热帧（设置没变）不重算。
fn live_sig_memo(
    frame: Memo<super::SettingsMap>,
    state: RwSignal<Option<Arc<MainState>>>,
    tr: Tr,
) -> Memo<Option<LiveSig>> {
    super::counters::settled_memo(
        frame,
        state,
        move || {
            let _lang = tr.tracked();
            let _light = crate::skin::prefers_light();
        },
        |s: &Option<Arc<MainState>>| {
            let light = crate::skin::prefers_light_now();
            s.as_ref().map(|s| saved_sig(&s.settings, &s.lang, light))
        },
    )
}

/// 事件目标若是简单层的皮肤控件，回 (设置键, 原始值)（TS `bindSkinLivePreview` 的筛法：`[data-setting]` 以 `skin` 开头、
/// 不是高级层，且是 `input` / `select`；`range` 按 `parseFloat`，其余原样字符串）。
fn skin_control(ev: &web_sys::Event) -> Option<(String, Value)> {
    let el = ev.target()?.dyn_into::<web_sys::Element>().ok()?;
    if !matches!(el.tag_name().as_str(), "INPUT" | "SELECT") {
        return None;
    }
    let key = el.get_attribute("data-setting")?;
    if !key.starts_with("skin") || key == "skinAdvancedJson" {
        return None;
    }
    let raw = js_sys::Reflect::get(&el, &JsValue::from_str("value"))
        .ok()?
        .as_string()?;
    let value = if el.get_attribute("type").as_deref() == Some("range") {
        super::dom::parse_float_strict(raw.trim()).map_or(Value::Null, Value::from)
    } else {
        Value::String(raw)
    };
    Some((key, value))
}

/// 拖动 / 取色期间即时换肤（TS `bindSkinLivePreview` 的 `input` / `change`；落盘仍由 core 包的通用行负责）。
fn live_input(env: SettingsCtx, ev: &web_sys::Event) {
    let Some((key, value)) = skin_control(ev) else {
        return;
    };
    PREVIEWING.set(true);
    preview_patch(env, &[(key, value)].into_iter().collect());
}

/// 离开控件（TS 的 `blur`）：控件值与落盘值相同 = 预览没落盘（取色框按了取消），扳回宿主那一套并按落盘值重算原因行；
/// 不同 = 写回还在途，等宿主回流（TS「`settingWrites.pending.has(key)` 时不动」）。
fn live_blur(env: SettingsCtx, ev: &web_sys::Event) {
    if !PREVIEWING.get() {
        return;
    }
    let Some((key, value)) = skin_control(ev) else {
        return;
    };
    let Some((saved, settled)) = with_settings(env, |s, lang| {
        let saved = SkinSettings::from(s);
        let mut shown = saved.clone();
        patch_skin(&mut shown, &key, &value);
        let settled = shown == saved;
        (
            LiveSig::new(saved, s, lang, crate::skin::prefers_light_now()),
            settled,
        )
    }) else {
        return;
    };
    if !settled {
        return;
    }
    PREVIEWING.set(false);
    crate::skin::reapply();
    apply_live(saved, false);
}

/// 简单层控件的即时预览挂在窗口上（W-2 事件委托：core 包的通用行不必为皮肤行开口子；`focusout` 冒泡，`blur` 不冒泡）。
/// 组件卸载时摘掉。
fn install_live_preview(env: SettingsCtx) {
    let input = window_event_listener_untyped("input", move |ev| live_input(env, &ev));
    let change = window_event_listener_untyped("change", move |ev| live_input(env, &ev));
    let blur = window_event_listener_untyped("focusout", move |ev| live_blur(env, &ev));
    on_cleanup(move || {
        input.remove();
        change.remove();
        blur.remove();
    });
}

/* ───────────────────────── IPC ───────────────────────── */

// 皮肤 IPC 的具名参数直接拼成 JSON 树交给非泛型的 `bridge::call`（r13 w3-size-r13；形状与此前的 `Payload` / `IdArgs` /
// `NoArgs` 结构体序列化结果逐字节相同，键序同字段序）。
const LIST_PRESETS: &str = "skin-preset-list";
const SELECT_PRESET: &str = "skin-preset-select";

/// `{ payload }`（TS `IPC_ARG_NAMES`：`skin-preset-save` / `-rename` / `skin-export` / `restore-prev-settings`）。
fn payload_args(payload: Map<String, Value>) -> Value {
    let mut args = Map::new();
    args.insert("payload".to_owned(), Value::Object(payload));
    Value::Object(args)
}

/// `{ id }`（`skin-preset-select` / `skin-preset-delete`）。
fn id_args(id: &str) -> Value {
    let mut args = Map::new();
    args.insert("id".to_owned(), Value::from(id));
    Value::Object(args)
}

/// 皮肤 IPC 的回包：失败信封与 IPC 本身失败都按失败（TS `skinCall` 回 `null` / `!res.ok`），两者都落宿主日志。
fn reply_data<T>(name: &str, res: Result<IpcReply<T>, BridgeError>) -> Option<T> {
    match res {
        Ok(IpcReply::Data(data)) => Some(data),
        Ok(IpcReply::Failed(refused)) => {
            report_skin_refusal(name, refused.error.as_deref());
            None
        }
        Err(err) => {
            bridge::report_error(name, &err);
            None
        }
    }
}

/// 失败信封算不算要落日志的失败：用户取消（`cancel`）不算。
fn is_refusal(code: Option<&str>) -> bool {
    code != Some("cancel")
}

/// 皮肤 IPC 的失败信封（`{ ok: false, error }`）落宿主日志（NEW-hmui-b2-01 口径，与热键 / 计数器写入同一条 `renderer_log`；
/// LOG-r12 §6.2 P4 counters-skin NEW-04：此前只回 `None` / 只弹 toast，诊断包里看不出宿主拒了什么）。用户取消不落。
pub(super) fn report_skin_refusal(name: &str, code: Option<&str>) {
    if is_refusal(code) {
        report_refused(name, code);
    }
}

/// 包一段异步动作：期间按钮 `.is-loading` + `disabled`（TS `withButtonLoading`；hm-ui 口径不量宽写 min-width）。
async fn with_busy<T>(id: &'static str, run: impl Future<Output = T>) -> T {
    sto(|s| s.busy.set(Some(id)));
    let out = run.await;
    sto(|s| s.busy.set(None));
    out
}

/// core 包写回时被宿主皮肤闸摘掉的原因（`SettingsCtx::skin_issues`：`set-setting` 回包的 `skinIssues`，P3-2）→ 表单消息与
/// 原因行（TS `writeSettings` 里的 `noteSkinIssues`）。core 包每次都是 `set(Some(…))`，同样的原因再来一次也照列。
fn install_host_issues(env: SettingsCtx) {
    Effect::new(move |_| {
        if let Some(issues) = env.skin_issues.get() {
            note_host_issues(&issues);
        }
    });
}

/// 首次挂载时拉一次用户预设（TS `if (!userSkinPresetsLoaded) void reloadUserSkinPresets()`）。
fn ensure_presets(tr: Tr) {
    if PRESETS_REQUESTED.replace(true) {
        return;
    }
    spawn_local(async move {
        reload_presets(tr).await;
    });
}

/// TS `reloadUserSkinPresets`：失败提示「读取预设失败」（IR-E-15：按动作各一句）；没有宿主（D2 静态预览 / 单测）时
/// 静默保留内置预设（TS「假 api 没有这条通道」）。
async fn reload_presets(tr: Tr) -> bool {
    let res = bridge::call(LIST_PRESETS, Value::Object(Map::new()))
        .await
        .and_then(|v| {
            bridge::decode_ipc_reply_with(LIST_PRESETS, &v, crate::tree_de::skin_presets)
        });
    if matches!(res, Err(BridgeError::NoHost)) {
        return false;
    }
    let Some(reply) = reply_data(LIST_PRESETS, res) else {
        toast(ToastKind::Err, tr.now().text("skin.err.presetLoad"));
        return false;
    };
    sto(|s| {
        s.presets.set(Arc::new(reply.presets));
        s.builtins.set(Arc::new(reply.builtins));
        s.default_thumb.set(reply.default_thumb);
    });
    true
}

/// 选用户预设（TS `selectUserSkinPreset`）：宿主写 `skinPreset = custom:<id>` + 槽内高级层 / 底图，本页按回包即时预览。
async fn select_user_preset(env: SettingsCtx, id: String) {
    let action = evaluation::begin_action();
    let tr = env.app.tr;
    let res = bridge::call(SELECT_PRESET, id_args(&id))
        .await
        .and_then(|v| {
            bridge::decode_ipc_reply_with(SELECT_PRESET, &v, crate::tree_de::skin_selection)
        });
    if !evaluation::action_current(action) {
        return;
    }
    let Some(reply) = reply_data(SELECT_PRESET, res) else {
        toast(ToastKind::Err, tr.now().text("skin.err.presetSelect"));
        return;
    };
    preview_with(env, |ss| {
        ss.skin_preset = format!("custom:{id}");
        ss.skin_bg_mode = if reply.image.is_empty() {
            SkinBgMode::Color
        } else {
            SkinBgMode::Image
        };
        ss.skin_advanced_json = reply.json;
        ss.skin_bg_image = reply.image;
    });
    toast(ToastKind::Ok, tr.now().text_or("toast.saved", "Saved"));
}

/* ───────────────────────── DOM 小件 ───────────────────────── */

fn document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

fn event_element(ev: &web_sys::Event) -> Option<web_sys::Element> {
    ev.target()?.dyn_into::<web_sys::Element>().ok()
}

fn closest(el: &web_sys::Element, selector: &str) -> Option<web_sys::Element> {
    el.closest(selector).ok().flatten()
}

/// 一份皮肤的导出 / 另存 / 「从当前设置生成」文本：经 JS 的 `JSON.stringify(…, null, 2)`，与 TS 同字节（整数不带 `.0`、
/// 键序同结构体声明序 = TS 对象序）。
fn skin_json_text(compact: &str) -> String {
    js_pretty(compact).unwrap_or_else(|_| compact.to_owned())
}

/// `JSON.stringify(JSON.parse(text), null, 2)`；解析失败回 JS 的报错原文（「格式化」按钮的 `jsonParse.why`）。
fn js_pretty(text: &str) -> Result<String, String> {
    let value = js_sys::JSON::parse(text).map_err(|e| bridge::js_error_text(&e))?;
    js_sys::JSON::stringify_with_replacer_and_space(&value, &JsValue::NULL, &JsValue::from_f64(2.0))
        .map(String::from)
        .map_err(|e| bridge::js_error_text(&e))
}

/// 预设名的输入上限（TS `maxLength: 64`；宿主 `skin_presets::clean_name` 同样截 64）。
const PRESET_NAME_MAX: u32 = 64;

/// 预设命名（TS `promptModal({ title, value, maxLength: 64 })`）：走 `feedback::prompt` 的取名框（不再用 `window.prompt`）；
/// 交出的值已截到上限、去掉首尾空白（可能是空串，调用方判空）。取消回 `None`。
async fn prompt_name(title: &str, value: &str) -> Option<String> {
    crate::feedback::prompt(crate::feedback::PromptSpec {
        title: title.to_owned(),
        value: value.to_owned(),
        max_len: PRESET_NAME_MAX,
        ..Default::default()
    })
    .await
}

#[cfg(test)]
mod tests {
    use hm_contract::skin::{SkinIssue, SkinIssueCode};
    use hm_contract::types::{SkinBase, SkinBgFit, SkinClassScheme, SkinSemanticScheme};
    use serde_json::json;

    use super::*;

    fn dict(lang: &str, pairs: &[(&str, &str)]) -> I18n {
        I18n::new(
            lang.to_owned(),
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        )
    }

    fn issue(code: SkinIssueCode, params: Vec<(&'static str, SkinIssueParam)>) -> SkinIssueVM {
        SkinIssue { code, params }.to_vm()
    }

    /// 皮肤 IPC 的具名参数改为直接拼 JSON 树（r13 w3-size-r13）：与此前 `IdArgs` / `Payload<…>` / `NoArgs` 结构体的序列化
    /// 逐字节相同（含键序）。
    #[test]
    fn ipc_args_match_the_former_structs() {
        #[derive(serde::Serialize)]
        struct IdArgs<'a> {
            id: &'a str,
        }
        #[derive(serde::Serialize)]
        struct Payload<T> {
            payload: T,
        }
        let text = |v: &Value| serde_json::to_string(v).expect("序列化");
        assert_eq!(
            text(&id_args("custom:a\"b")),
            serde_json::to_string(&IdArgs { id: "custom:a\"b" }).expect("序列化")
        );
        let mut body = Map::new();
        body.insert("kind".to_owned(), json!("skin"));
        assert_eq!(
            text(&payload_args(body)),
            serde_json::to_string(&Payload {
                payload: hm_contract::prev_settings::RestorePrevSettingsRequest {
                    kind: SettingsSnapshotKind::Skin,
                },
            })
            .expect("序列化")
        );
        assert_eq!(
            text(&Value::Object(Map::new())),
            serde_json::to_string(&crate::pages::NoArgs {}).expect("序列化"),
            "无参皮肤命令（skin-preset-list / skin-import）照旧发 {{}}"
        );
    }

    /// TS `skinIssueText`：数参按 `String(n)`（不带 `.0`）、`n` 是数时走复数（英文 1 取 `.one`）。
    #[test]
    fn issue_text_formats_params_like_js() {
        let en = dict(
            "en-US",
            &[
                ("skin.issue.tooLarge", "Skin JSON exceeds {kb} KB"),
                ("skin.issue.unknownKeys", "Ignored {n} unknown keys"),
                ("skin.issue.unknownKeys.one", "Ignored {n} unknown key"),
                ("skin.issue.badColor", "{path} is not a valid color"),
            ],
        );
        let kb = issue(
            SkinIssueCode::TooLarge,
            vec![("kb", SkinIssueParam::Num(64.0))],
        );
        assert_eq!(issue_text(&en, &kb), "Skin JSON exceeds 64 KB");
        let one = issue(
            SkinIssueCode::UnknownKeys,
            vec![("n", SkinIssueParam::Num(1.0))],
        );
        assert_eq!(issue_text(&en, &one), "Ignored 1 unknown key");
        let three = issue(
            SkinIssueCode::UnknownKeys,
            vec![("n", SkinIssueParam::Num(3.0))],
        );
        assert_eq!(issue_text(&en, &three), "Ignored 3 unknown keys");
        let path = issue(
            SkinIssueCode::BadColor,
            vec![("path", SkinIssueParam::Text("accent.color".to_owned()))],
        );
        assert_eq!(issue_text(&en, &path), "accent.color is not a valid color");
    }

    #[test]
    fn msg_count_is_plural() {
        let en = dict(
            "en-US",
            &[
                ("skin.msg.warn", "Applied · {n} warnings"),
                ("skin.msg.warn.one", "Applied · {n} warning"),
            ],
        );
        assert_eq!(msg_text(&en, &MsgText::WarnCount(1)), "Applied · 1 warning");
        assert_eq!(
            msg_text(&en, &MsgText::WarnCount(2)),
            "Applied · 2 warnings"
        );
    }

    /// 补丁键序 = TS `SKIN_KEYS`；枚举写 serde 字面量；出厂值与 `SkinSettings::default()` 同。
    #[test]
    fn skin_settings_map_follows_skin_keys() {
        let map = skin_settings_map(&SkinSettings::default());
        let keys: Vec<&str> = map.keys().map(String::as_str).collect();
        assert_eq!(keys, SKIN_KEYS);
        assert_eq!(map["skinBase"], json!("light"));
        assert_eq!(map["skinBgFit"], json!("cover"));
        assert_eq!(map["skinSemanticScheme"], json!("default"));
        assert_eq!(map["skinAdvancedJson"], json!("{}"));
    }

    /// TS `{ ...s, [key]: raw }`：认得的键按类型落值，类型不对 / 不认识的键不动。
    #[test]
    fn patch_skin_applies_known_keys_only() {
        let mut ss = SkinSettings::default();
        patch_skin(&mut ss, "skinBgBlur", &json!(12));
        patch_skin(&mut ss, "skinBase", &json!("auto"));
        patch_skin(&mut ss, "skinBgFit", &json!("tile"));
        patch_skin(&mut ss, "skinAccent", &json!("#ff0000"));
        assert!((ss.skin_bg_blur - 12.0).abs() < f64::EPSILON);
        assert_eq!(ss.skin_base, SkinBase::Auto);
        assert_eq!(ss.skin_bg_fit, SkinBgFit::Tile);
        assert_eq!(ss.skin_accent, "#ff0000");
        let before = ss.clone();
        patch_skin(&mut ss, "skinBgFit", &json!("bogus"));
        patch_skin(&mut ss, "skinBgMask", &json!("0.5"));
        patch_skin(&mut ss, "overlayOpacity", &json!(0.3));
        assert_eq!(ss, before);
    }

    /// 五个枚举键：与 `serde_json` 的 `&Value` 后端（`T::deserialize(v).ok()`）逐例同落值、同不落。
    #[test]
    fn patch_skin_enum_keys_match_the_serde_json_backend() {
        use serde::Deserialize;
        let start = SkinSettings {
            skin_base: SkinBase::Light,
            skin_bg_mode: SkinBgMode::Image,
            skin_bg_fit: SkinBgFit::Tile,
            skin_class_scheme: SkinClassScheme::Frame,
            skin_semantic_scheme: SkinSemanticScheme::Tritanopia,
            ..SkinSettings::default()
        };
        for v in [
            json!("dark"),
            json!("light"),
            json!("auto"),
            json!("color"),
            json!("image"),
            json!("cover"),
            json!("contain"),
            json!("tile"),
            json!("wow"),
            json!("frame"),
            json!("default"),
            json!("deuteranopia"),
            json!("high-contrast"),
            json!({"auto": null}),
            json!({"contain": 1}),
            json!({"wow": null, "frame": null}),
            json!("Dark"),
            json!(""),
            json!(null),
            json!(1),
            json!(["dark"]),
            json!({}),
        ] {
            let mut ours = start.clone();
            for key in [
                "skinBase",
                "skinBgMode",
                "skinBgFit",
                "skinClassScheme",
                "skinSemanticScheme",
            ] {
                patch_skin(&mut ours, key, &v);
            }
            let mut theirs = start.clone();
            set_some(&mut theirs.skin_base, SkinBase::deserialize(&v).ok());
            set_some(&mut theirs.skin_bg_mode, SkinBgMode::deserialize(&v).ok());
            set_some(&mut theirs.skin_bg_fit, SkinBgFit::deserialize(&v).ok());
            set_some(
                &mut theirs.skin_class_scheme,
                SkinClassScheme::deserialize(&v).ok(),
            );
            set_some(
                &mut theirs.skin_semantic_scheme,
                SkinSemanticScheme::deserialize(&v).ok(),
            );
            assert_eq!(ours, theirs, "{v}");
        }
    }

    /// r13 ⑦：外观组非 input 控件（基底 / 背景模式分段、色点、「恢复默认」、选图 / 移除）写的键都能落到皮肤输入上——
    /// `preview_patch` 按同一份 `patch_skin` 预览，键名对不上就会漏预览。
    #[test]
    fn non_input_control_keys_patch_the_skin_input() {
        let mut ss = SkinSettings::default();
        for (key, value) in [
            ("skinBase", json!("light")),
            ("skinBgColor", json!("#f4f1ea")),
            ("skinBgMode", json!("image")),
            ("skinBgImage", json!("file:///C:/u/skins/current/bg.png")),
            ("skinAccent", json!("#ff7a00")),
        ] {
            patch_skin(&mut ss, key, &value);
        }
        assert_eq!(ss.skin_base, SkinBase::Light);
        assert_eq!(ss.skin_bg_color, "#f4f1ea");
        assert_eq!(ss.skin_bg_mode, SkinBgMode::Image);
        assert_eq!(ss.skin_bg_image, "file:///C:/u/skins/current/bg.png");
        assert_eq!(ss.skin_accent, "#ff7a00");
    }

    /// 补丁再落回皮肤输入是恒等的（预设 / 重置 / 恢复的预览都靠这一步）。
    #[test]
    fn map_then_patch_round_trips() {
        let ss = SkinSettings {
            skin_preset: "custom:a1".to_owned(),
            skin_base: SkinBase::Light,
            skin_bg_mode: SkinBgMode::Image,
            skin_bg_image: "asset:paper.jpg".to_owned(),
            skin_bg_mask: 0.7,
            skin_advanced_json: r#"{"name":"x"}"#.to_owned(),
            ..SkinSettings::default()
        };
        let mut back = SkinSettings::default();
        for (key, value) in &skin_settings_map(&ss) {
            patch_skin(&mut back, key, value);
        }
        assert_eq!(back, ss);
    }

    /// 原因行：errors 在前（`.note.err`）、warnings 在后。
    #[test]
    fn notes_put_errors_first() {
        let err = SkinIssue {
            code: SkinIssueCode::BadColor,
            params: Vec::new(),
        };
        let warn = SkinIssue {
            code: SkinIssueCode::HueGuard,
            params: Vec::new(),
        };
        let notes = notes_of(&[err.to_vm()], &[warn.to_vm()]);
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].tone, Tone::Err);
        assert_eq!(notes[0].issue.code, SkinIssueCode::BadColor);
        assert_eq!(notes[1].tone, Tone::Warn);
    }

    /// 回滚、下一次输入、卸载均作废在途结果；回到同一个输入也不能接收旧响应。
    #[test]
    fn failed_write_resets_live_sig_to_the_saved_settings() {
        let s = MainSettings::default();
        let saved = saved_sig(&s, "zh-CN", false);
        let mut shown = SkinSettings::from(&s);
        patch_skin(&mut shown, "skinAdvancedJson", &json!("{not json"));
        let preview = LiveSig::new(shown, &s, "zh-CN", false);
        assert_ne!(preview, saved);
        let mut queue = evaluation::LiveQueue {
            mounted: true,
            ..Default::default()
        };
        let old = queue.invalidate();
        queue.wanted = Some((preview.clone(), true));
        assert!(queue.accepts(old));
        let restored = queue.invalidate();
        queue.wanted = Some((saved, false));
        assert!(!queue.accepts(old), "失败后旧预览不能重新覆盖保存值");
        assert!(queue.accepts(restored));
        let retry = queue.invalidate();
        queue.wanted = Some((preview, true));
        assert!(!queue.accepts(old), "同一输入重新编辑也不接受上一次结果");
        assert!(!queue.accepts(restored));
        assert!(queue.accepts(retry));
        queue.mounted = false;
        queue.invalidate();
        assert!(!queue.accepts(retry), "离开外观页后不注入");
    }

    /// LOG-r12 §6.2 P4（counters-skin NEW-04）：皮肤 IPC 的失败信封落宿主日志，与热键 / 计数器写入同口径（用户取消不算失败）。
    #[test]
    fn skin_ipc_refusals_reach_the_host_log() {
        assert!(is_refusal(Some("write")));
        assert!(is_refusal(Some("baddata")));
        assert!(is_refusal(None));
        assert!(!is_refusal(Some("cancel")), "用户取消不落日志");
    }

    /// LOG-r12 §6.2 P4（A10：源码锁改行为）：原因行签名只随落盘设置与语言重算；热帧（整帧换了、落盘设置没变）不重算，
    /// 重算时读最新一帧。
    #[test]
    fn live_notes_follow_only_settled_settings() {
        let owner = Owner::new();
        owner.with(|| {
            let saved = RwSignal::new(Arc::new(Map::new()));
            let frame = Memo::new(move |_| saved.get());
            let frame_of = |opacity: f64, lang: &str| {
                let mut s = MainState {
                    lang: lang.to_owned(),
                    ..MainState::default()
                };
                s.settings.overlay_opacity = opacity;
                Some(Arc::new(s))
            };
            let state = RwSignal::new(frame_of(0.5, "zh-CN"));
            let tr = Tr::default();
            let sig = live_sig_memo(frame, state, tr);
            let read = move || sig.with(|s| s.as_ref().map(|s| (s.opacity, s.lang.clone())));
            let first = Some((0.5, "zh-CN".to_owned()));

            assert_eq!(read(), first);
            state.set(frame_of(0.75, "en-US"));
            assert_eq!(read(), first, "热帧：落盘设置没变不重算");
            let mut changed = Map::new();
            changed.insert("overlayOpacity".to_owned(), json!(0.75));
            saved.set(Arc::new(changed.clone()));
            let second = Some((0.75, "en-US".to_owned()));
            assert_eq!(read(), second, "落盘设置变：重算、读最新帧");
            state.set(frame_of(0.25, "zh-CN"));
            saved.set(Arc::new(changed));
            assert_eq!(read(), second, "同内容的落盘设置（按值去重）不重算");
            tr.set(dict("zh-CN", &[]));
            assert_eq!(read(), Some((0.25, "zh-CN".to_owned())), "换语言：重算");
            state.set(None);
            saved.set(Arc::new(Map::new()));
            assert_eq!(read(), None, "没有帧：签名作废");
        });
    }
}
