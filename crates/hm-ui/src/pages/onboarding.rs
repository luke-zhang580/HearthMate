//! M-02 首启引导卡（`#onboard-card`，TS `app.ts` 895–1218 的就绪旅程 + `bindOnboardEvents`）。
//!
//! 五步的完成判定 / 文案 / 动作全读宿主 `OnboardingVM`（`StatusVM.onboarding`），渲染层不重判；只有宿主看不见
//! 的窗口会话记忆留在这里（宿主报告 §1.4 / §7.2）：
//! - 第 4 步「开过又关掉预览」（TS `previewOpenSeen`）：满足时这一步算完成，并写 `{ onboardingStep: previewStepValue }`；
//!   宿主说「正在对局、预览位还没落盘」（`previewMarkDue`）时同样写；本会话已发出未回流的写入记 `marked`（TS `markedPreview`），
//!   随 `set-ui-mode` 的 `previewDone` 带给宿主；
//! - 五步全绿 400 ms 后折叠成「已就绪 · 重看引导」一行并写 `onboardingDone`（TS `collapseOnboardCard`）；
//!   `onboardingDone` 从 true 变回 false（设置页「重新显示引导」）时复位全部会话记忆（D1-11）；
//! - 「不再显示」先就地收起再写设置；
//! - 卡片底部两行就地开关（外审 U4：内存读取 / 云统计，宿主 `OnboardingVM.toggles`）的乐观勾选：切换后先照用户的值
//!   显示，`set-setting` 写失败扳回宿主值。
//!
//! TS 的 `renderStatus` 不论当前页签每帧都跑，所以记忆与计时器由常驻侧栏装一次（[`install_session`]），
//! 卡片本体（[`onboard_card`]）只在状态页挂载时渲染。第 5 步选档走类型化命令 `set-ui-mode`（计数器待确认层随请求带上，
//! 与设置页同一份 `pages::counter_pending`）。

use std::cell::Cell;
use std::time::Duration;

use hm_contract::ipc::UiModeSource;
use hm_contract::types::{OnboardStepVM, OnboardToggleVM, OnboardingVM, StatusActionVM, UiMode};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;
use wasm_bindgen::JsCast;

use super::status_page::{action_button, report_refused, set_ui_mode, write_setting, Env};
use super::{attr_selector, counter_pending, icon};
use crate::app::{AppCtx, MainState};
use crate::bridge;
use crate::i18n::Tr;
use crate::ui_text;

/// 五步（页面顺序）：`data-step` 与标题键。
const STEPS: [(&str, &str); 5] = [
    ("hsPath", "onboard.step.hsPath"),
    ("logConfig", "onboard.step.logConfig"),
    ("cards", "onboard.step.cards"),
    ("preview", "onboard.step.preview"),
    ("uiMode", "onboard.step.uiMode"),
];
/// 第 4 步（悬浮层预览）的下标。
const PREVIEW_STEP: usize = 3;
/// 第 5 步（选档，`.act` 里是静态分段）的下标。
const UI_MODE_STEP: usize = 4;

/// 窗口会话记忆（全是 `Copy` 的信号，挂在主窗壳的 Owner 下，随整个窗口存活）。
#[derive(Clone, Copy)]
struct Session {
    /// 本会话见过预览开着（且总开关开着）
    open_seen: RwSignal<bool>,
    /// 已发出「第 4 步完成」写入、尚未回流
    marked: RwSignal<bool>,
    /// 已折叠成「已就绪」一行
    collapsed: RwSignal<bool>,
    /// 点了「不再显示」（写设置回流前先收起）
    dismissed: RwSignal<bool>,
}

thread_local! {
    static SESSION: Cell<Option<Session>> = const { Cell::new(None) };
    static COLLAPSE_TIMER: Cell<Option<crate::timers::Timer>> = const { Cell::new(None) };
    /// 上一帧看到的 `onboardingDone`：true → false 那一跳是「重新显示引导」
    static LAST_DONE: Cell<Option<bool>> = const { Cell::new(None) };
}

/// 会话记忆（首次调用时在当前 Owner 下建信号；正常由 [`install_session`] 在侧栏里先建）。
fn session() -> Session {
    if let Some(s) = SESSION.get() {
        return s;
    }
    let s = Session {
        open_seen: RwSignal::new(false),
        marked: RwSignal::new(false),
        collapsed: RwSignal::new(false),
        dismissed: RwSignal::new(false),
    };
    SESSION.set(Some(s));
    s
}

/// 宿主侧第 4 步已完成（落盘的预览位，或正在对局）。
pub(crate) fn preview_step_done(vm: &OnboardingVM) -> bool {
    vm.steps.get(PREVIEW_STEP).is_none_or(|s| s.done)
}

/// 会话记忆里第 4 步已完成：本会话开过预览、现在又关了（订阅记忆信号）。
pub(crate) fn preview_seen_closed(overlay_preview: bool) -> bool {
    session().open_seen.get() && !overlay_preview
}

/// 就绪步数（侧栏进度条与结论条「就绪 n / 5」同一口径，NEW-w2-status-03）：宿主算的完成步数（只看落盘位与
/// 「正在对局」），第 4 步宿主侧未完成而本会话「开过又关掉预览」时另加 1（TS `previewStepDone()` 含会话记忆）。
/// 只在第 4 步宿主侧未完成时才订阅会话记忆。
pub(crate) fn session_ready(ready: i64, preview_done: bool, overlay_preview: bool) -> i64 {
    ready + i64::from(!preview_done && preview_seen_closed(overlay_preview))
}

/// 全局钩子的帧切片（TS `trackPreviewProgress` + `renderOnboard` 的折叠判定要看的字段）。
#[derive(Clone, Debug, Default, PartialEq)]
struct Track {
    done: bool,
    overlay_preview: bool,
    overlay_enabled: bool,
    active: bool,
    preview_done: bool,
    /// 除第 4 步外全部完成
    others_done: bool,
    has_steps: bool,
    preview_mark_due: bool,
    preview_step_value: i64,
}

impl Track {
    fn of(state: &MainState) -> Option<Self> {
        let vm = state.status.as_ref()?.onboarding.as_ref()?;
        Some(Self {
            done: state.settings.onboarding_done,
            overlay_preview: state.settings.overlay_preview,
            overlay_enabled: state.settings.overlay_enabled,
            active: vm.active,
            preview_done: preview_step_done(vm),
            others_done: vm
                .steps
                .iter()
                .enumerate()
                .all(|(i, s)| i == PREVIEW_STEP || s.done),
            has_steps: !vm.steps.is_empty(),
            preview_mark_due: vm.preview_mark_due,
            preview_step_value: vm.preview_step_value,
        })
    }
}

/// 会话记忆此刻的值（[`plan`] 的输入）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Memory {
    /// 上一帧看到的 `onboardingDone`（TS `lastOnboardingDone`）
    last_done: Option<bool>,
    open_seen: bool,
    marked: bool,
    collapsed: bool,
    /// 折叠计时器在走（TS `onboardCollapseTimer`）
    timer: bool,
}

/// 这一帧要做的事（[`install_session`] 按字段顺序执行）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Plan {
    /// `onboardingDone` 落盘为 true 之后又变回 false（设置页「重新显示引导」）：复位全部会话记忆（D1-11）
    reset: bool,
    /// 记下「本会话见过预览开着」（TS `previewOpenSeen = true`）
    open_seen: bool,
    /// 写第 4 步落盘 `{ onboardingStep: previewStepValue }`（TS `markPreviewDone`）
    mark_preview: bool,
    /// 起 400 ms 折叠计时器（TS `renderOnboard` 末段）
    start_collapse: bool,
}

/// 首启会话记忆的决策（纯函数；TS `trackPreviewProgress` + `markPreviewDone` 的去重 + `renderOnboard` 的复位 /
/// 折叠判定）：输入帧切片与会话记忆，输出这一帧要做的事。复位之后的判定按复位后的记忆算（TS 先 `resetOnboardCard`
/// 再往下走）。
fn plan(t: &Track, m: Memory) -> Plan {
    // 只认「已落盘为 true 之后又变回 false」：折叠计时器写 true 之前帧里仍是 false，那段不算
    let reset = m.last_done == Some(true) && !t.done;
    let m = if reset { Memory::default() } else { m };
    // 总开关关着时预览什么也不出现，开过也不算看过（IR2-G-12）
    let open_seen = t.overlay_preview && t.overlay_enabled && !m.open_seen;
    // 开过又关掉、宿主侧还没落盘，或宿主说「正在对局、预览位还没落盘」；本会话已发出未回流的不重复写
    let wants_mark = (m.open_seen && !t.overlay_preview && !t.preview_done) || t.preview_mark_due;
    let preview_ok = t.preview_done || (m.open_seen && !t.overlay_preview);
    Plan {
        reset,
        open_seen,
        mark_preview: wants_mark && t.active && !m.marked,
        start_collapse: !m.collapsed
            && !t.done
            && t.has_steps
            && t.others_done
            && preview_ok
            && !m.timer,
    }
}

/// 读当前会话记忆（全部 untracked）。
fn memory(ses: Session) -> Memory {
    Memory {
        last_done: LAST_DONE.get(),
        open_seen: ses.open_seen.get_untracked(),
        marked: ses.marked.get_untracked(),
        collapsed: ses.collapsed.get_untracked(),
        timer: COLLAPSE_TIMER.get().is_some(),
    }
}

/// 「不再显示」写入落定（b2-41 #2）：点击时先收起（同 TS `classList.add('hidden')`），写失败再露出——引导仍未完成，
/// 藏着的卡片下次启动又会出现，不如当场露出（失败原因由 `write_setting` 提示）；写成功等宿主回流 `onboardingDone`。
fn settle_dismiss(ses: Session, saved: bool) {
    if !saved {
        ses.dismissed.set(false);
    }
}

/// 复位会话记忆（TS `resetOnboardCard`）。
fn reset(ses: Session) {
    if let Some(handle) = COLLAPSE_TIMER.take() {
        handle.clear();
    }
    ses.collapsed.set(false);
    ses.marked.set(false);
    ses.open_seen.set(false);
    ses.dismissed.set(false);
}

/// 第 4 步落盘（TS `markPreviewDone`）：保留已选档那一位的编码由宿主算好（`previewStepValue`）。
/// 去重（引导已完成 / 已发出未回流不再写）在 [`plan`]。进度记录失败不打扰用户：清掉 `marked`，下次满足条件再写。
fn mark_preview(t: &Track, ses: Session) {
    ses.marked.set(true);
    let patch = json!({ "patch": { "onboardingStep": t.preview_step_value } });
    spawn_local(async move {
        let ok = match bridge::call("set-setting", patch)
            .await
            .and_then(|v| bridge::decode_reply_with("set-setting", &v, crate::tree_de::ipc_applied))
        {
            Ok(reply) if reply.ok => true,
            // 失败信封不打扰用户，但落日志（NEW-hmui-b2-01）
            Ok(reply) => {
                report_refused("set-setting", reply.error.as_deref());
                false
            }
            Err(err) => {
                bridge::report_error("set-setting", &err);
                false
            }
        };
        if !ok {
            ses.marked.set(false);
        }
    });
}

/// 全绿 400 ms 后折叠并落 `onboardingDone`（TS `renderOnboard` 末段）。
fn start_collapse(tr: Tr, ses: Session) {
    let fire = move || {
        COLLAPSE_TIMER.set(None);
        ses.collapsed.set(true);
        spawn_local(async move {
            let _saved = write_setting(tr, json!({ "onboardingDone": true })).await;
        });
    };
    match crate::timers::timeout(fire, Duration::from_millis(400)) {
        Ok(handle) => COLLAPSE_TIMER.set(Some(handle)),
        Err(err) => leptos::logging::warn!("[hm-ui] 首启折叠计时失败：{err:?}"),
    }
}

/// 装首启的窗口会话记忆与折叠计时器（侧栏调一次；TS `trackPreviewProgress` + `renderOnboard` 的非 DOM 部分）。
pub(crate) fn install_session(ctx: AppCtx) {
    let ses = session();
    let track = Memo::new(move |_| ctx.state.with(|s| s.as_deref().and_then(Track::of)));
    Effect::new(move |_| {
        let Some(t) = track.get() else {
            return;
        };
        let todo = plan(&t, memory(ses));
        LAST_DONE.set(Some(t.done));
        if todo.reset {
            reset(ses);
        }
        if todo.open_seen {
            ses.open_seen.set(true);
        }
        if todo.mark_preview {
            mark_preview(&t, ses);
        }
        if todo.start_collapse {
            start_collapse(ctx.tr, ses);
        }
    });
}

/* ───────────────────────── 卡片 ───────────────────────── */

/// 卡片读的帧切片：引导 VM + 预览开关（第 4 步会话记忆要看）。
type CardMemo = Memo<Option<(OnboardingVM, bool)>>;

/// 一步渲染时要的值（第 4 步已叠上会话记忆）。
#[derive(Clone, Debug, Default, PartialEq)]
struct StepModel {
    done: bool,
    err: bool,
    loading: bool,
    text: String,
    action: Option<StatusActionVM>,
}

/// 一步的渲染值：宿主那一步 + 会话记忆（`by_session` = 第 4 步宿主侧未完成、本会话开过又关掉预览）。
fn step_model(tr: Tr, st: &OnboardStepVM, by_session: bool, lang: &str) -> StepModel {
    StepModel {
        done: st.done || by_session,
        err: st.err,
        loading: st.loading,
        text: ui_text::render(tr, &st.text, lang),
        // 本步已完成就不再给动作（TS `act: previewStepDone() ? null : …`）
        action: if by_session { None } else { st.action.clone() },
    }
}

fn step_view(env: Env, i: usize, vm: CardMemo, lang: Memo<String>) -> impl IntoView {
    let tr = env.ctx.tr;
    let ses = session();
    let model = Memo::new(move |_| {
        let lang = lang.get();
        vm.with(|v| {
            let (ob, preview_on) = v.as_ref()?;
            let st = ob.steps.get(i)?;
            let by_session = i == PREVIEW_STEP && !st.done && preview_seen_closed(*preview_on);
            Some(step_model(tr, st, by_session, &lang))
        })
    });
    let (step_key, title_key) = STEPS[i];
    let num = move || {
        model.with(|m| match m {
            Some(m) if m.done => icon("i-ok-f", "ic").into_any(),
            Some(m) if m.loading => icon("i-loading", "ic").into_any(),
            Some(_) => (i + 1).to_string().into_any(),
            None => ().into_any(),
        })
    };
    let text = move || model.with(|m| m.as_ref().map(|m| m.text.clone()).unwrap_or_default());
    let act = if i == UI_MODE_STEP {
        ui_mode_seg(env, vm).into_any()
    } else {
        let button = move || {
            model
                .with(|m| m.as_ref().and_then(|m| m.action.clone()))
                .map(|a| action_button(env, a, "btn ghost", None))
        };
        view! { <span class="act">{button}</span> }.into_any()
    };
    // 第 5 步的分段以标题为组名（TS `labelSeg(seg, '.title')`：标题 id = `${seg.id}-lbl`）
    let title_id = (i == UI_MODE_STEP).then_some("onboard-ui-mode-lbl");
    view! {
        <div
            class="step"
            class:done=move || model.with(|m| m.as_ref().is_some_and(|m| m.done))
            class:err=move || model.with(|m| m.as_ref().is_some_and(|m| m.err))
            class:hidden=move || ses.collapsed.get()
            data-step=step_key
        >
            <span class="num">{num}</span>
            <span class="title" id=title_id data-i18n=title_key>
                {tr.t(title_key)}
            </span>
            <span class="state">{text}</span>
            {act}
        </div>
    }
}

fn mode_level(mode: UiMode) -> &'static str {
    match mode {
        UiMode::Normal => "normal",
        UiMode::Expert => "expert",
    }
}

/// 选档（TS `applyUiMode`）：引导档位分段的点击 / 方向键都走这里；在途时该项转圈。计数器待确认层随请求带上
/// （与设置页同一份，IR-E-22），另带本会话已发出、未回流的第 4 步落盘。
fn select_mode(env: Env, mode: UiMode, pending: RwSignal<Option<UiMode>>) {
    let Some(state) = env.ctx.state.get_untracked() else {
        return;
    };
    if pending.get_untracked().is_some() {
        return;
    }
    pending.set(Some(mode));
    let marked = session().marked.get_untracked();
    let req = counter_pending::ui_mode_request(
        mode,
        UiModeSource::Onboarding,
        Some(marked),
        &state.settings.counter_modes,
    );
    let tr = env.ctx.tr;
    spawn_local(async move {
        set_ui_mode(tr, req).await;
        pending.set(None);
    });
}

/// 分段按键的目标档（TS `ui/seg.ts` 的 `bindSeg`）：方向键在两档间回环（上下与左右等价）、Home / End 到两端；
/// 无关按键 `None`（不拦截）。
fn seg_target(key: &str, current: UiMode) -> Option<UiMode> {
    match key {
        "ArrowRight" | "ArrowDown" | "ArrowLeft" | "ArrowUp" => Some(match current {
            UiMode::Normal => UiMode::Expert,
            UiMode::Expert => UiMode::Normal,
        }),
        "Home" => Some(UiMode::Normal),
        "End" => Some(UiMode::Expert),
        _ => None,
    }
}

/// 分段的键盘：焦点移到目标档的同时选中。
fn seg_keydown(
    env: Env,
    ev: &web_sys::KeyboardEvent,
    current: UiMode,
    pending: RwSignal<Option<UiMode>>,
) {
    let Some(target) = seg_target(&ev.key(), current) else {
        return;
    };
    ev.prevent_default();
    let item = ev
        .current_target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .and_then(|el| el.parent_element())
        .and_then(|seg| {
            seg.query_selector(&attr_selector("data-level", mode_level(target)))
                .ok()
                .flatten()
        })
        .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok());
    if let Some(item) = item {
        let _focused = item.focus();
    }
    select_mode(env, target, pending);
}

/// 第 5 步的 `.act`：静态 `.seg[role=radiogroup]`，选中态读 `uiModePick`（没选过档两项都不选中，IR2-G-11）。
fn ui_mode_seg(env: Env, vm: CardMemo) -> impl IntoView {
    let tr = env.ctx.tr;
    let pending = RwSignal::new(None::<UiMode>);
    let pick = move || vm.with(|v| v.as_ref().and_then(|(ob, _)| ob.ui_mode_pick));
    let item = move |mode: UiMode, key: &'static str| {
        let on = move || pick() == Some(mode);
        let busy = move || pending.get() == Some(mode);
        view! {
            <button
                type="button"
                class="seg-item"
                class:on=on
                class:is-loading=busy
                disabled=busy
                data-level=mode_level(mode)
                role="radio"
                aria-checked=move || if on() { "true" } else { "false" }
                tabindex="0"
                on:click=move |_| select_mode(env, mode, pending)
                on:keydown=move |ev| seg_keydown(env, &ev, mode, pending)
            >
                <span data-i18n=key>{tr.t(key)}</span>
            </button>
        }
    };
    view! {
        <div class="act">
            <div
                class="seg"
                id="onboard-ui-mode"
                role="radiogroup"
                aria-labelledby="onboard-ui-mode-lbl"
            >
                {item(UiMode::Normal, "onboard.uiMode.normal")}
                {item(UiMode::Expert, "onboard.uiMode.expert")}
            </div>
        </div>
    }
}

/// 就地开关的宿主当前值（按设置键找；帧里没有这一项为 `None`）。
fn toggle_on(toggles: &[OnboardToggleVM], key: &str) -> Option<bool> {
    toggles.iter().find(|t| t.key == key).map(|t| t.on)
}

/// 开关显示的勾选态：有乐观值照乐观值，否则照宿主。
fn shown_checked(local: Option<bool>, host: bool) -> bool {
    local.unwrap_or(host)
}

/// 写完 `wrote` 后的乐观值：写失败且乐观值仍是这次写的值 → 扳回宿主值（`None`）；写成、或已被后一次切换覆盖 → 不动
/// （写成后等宿主回流的 `on` 变化再清，免得回流前先闪回旧值）。
fn settle_toggle(local: Option<bool>, wrote: bool, saved: bool) -> Option<bool> {
    if !saved && local == Some(wrote) {
        None
    } else {
        local
    }
}

/// 卡片底部一行就地开关（外审 U4）：`div.privacy-row[data-toggle=<key>]` > `span.txt`（`.title#<id>-lbl` +
/// `.hint#<id>-hint`）+ `span.switch > input#<id> + .switch-knob`。不写 `data-setting`：设置页的委托监听按它认行。
/// 写入走设置页同一个 `set-setting`（[`write_setting`]，失败自带 err toast）。
fn privacy_row(tr: Tr, vm: CardMemo, t: OnboardToggleVM) -> impl IntoView {
    let local = RwSignal::new(None::<bool>);
    let host = {
        let (key, init) = (t.key.clone(), t.on);
        Memo::new(move |_| {
            vm.with(|v| v.as_ref().and_then(|(ob, _)| toggle_on(&ob.toggles, &key)))
                .unwrap_or(init)
        })
    };
    // 宿主回流的值变了（本次写成、或设置页改了）：乐观值作废，照宿主
    Effect::new(move |prev: Option<bool>| {
        let now = host.get();
        if prev.is_some_and(|p| p != now) {
            local.set(None);
        }
        now
    });
    let (key, id) = (t.key.clone(), t.id.clone());
    let (lbl_id, hint_id) = (format!("{id}-lbl"), format!("{id}-hint"));
    let (labelled_by, described_by) = (lbl_id.clone(), hint_id.clone());
    let (label_key, hint_key) = (t.label_key.clone(), t.hint_key.clone());
    let label = {
        let k = label_key.clone();
        move || tr.get(&k)
    };
    let hint = {
        let k = hint_key.clone();
        move || tr.get(&k)
    };
    let on_change = move |ev: web_sys::Event| {
        let v = event_target_checked(&ev);
        local.set(Some(v));
        let patch = t.patch(v);
        spawn_local(async move {
            let saved = write_setting(tr, patch).await;
            // 卡片已卸载时信号已释放：try_update 返回 None，不 panic
            let _ = local.try_update(|l| *l = settle_toggle(*l, v, saved));
        });
    };
    view! {
        <div class="privacy-row" data-toggle=key>
            <span class="txt">
                <span class="title" id=lbl_id data-i18n=label_key>
                    {label}
                </span>
                <span class="hint" id=hint_id data-i18n=hint_key>
                    {hint}
                </span>
            </span>
            <span class="switch">
                <input
                    type="checkbox"
                    id=id
                    aria-labelledby=labelled_by
                    aria-describedby=described_by
                    prop:checked=move || shown_checked(local.get(), host.get())
                    on:change=on_change
                />
                <span class="switch-knob"></span>
            </span>
        </div>
    }
}

/// `#onboard-privacy`：卡片底部的就地开关（宿主恒给两项、页面顺序：内存读取、云统计）。替换原 `#onboard-memory-note`
///（TS 回退主窗仍是那条说明 + 「去设置」）；跳过引导不另弹窗，设置页照旧可改。
fn privacy_toggles(tr: Tr, vm: CardMemo, collapsed: RwSignal<bool>) -> impl IntoView {
    let toggles = Memo::new(move |_| {
        vm.with(|v| {
            v.as_ref()
                .map(|(ob, _)| ob.toggles.clone())
                .unwrap_or_default()
        })
    });
    view! {
        <div
            class="onboard-privacy"
            id="onboard-privacy"
            class:hidden=move || collapsed.get() || toggles.with(Vec::is_empty)
        >
            <For
                each=move || toggles.get()
                key=|t: &OnboardToggleVM| t.key.clone()
                children=move |t: OnboardToggleVM| privacy_row(tr, vm, t)
            />
        </div>
    }
}

/// `#onboard-card`（index.html「① 就绪旅程」1:1）。展开 = 引导未完成且没点「不再显示」；折叠后整卡保留为
/// 「已就绪 · 重看引导」一行（本会话内，TS 同）。
pub(crate) fn onboard_card(env: Env, lang: Memo<String>) -> impl IntoView {
    let ctx = env.ctx;
    let tr = ctx.tr;
    let ses = session();
    let vm: CardMemo = Memo::new(move |_| {
        ctx.state.with(|s| {
            let s = s.as_deref()?;
            let ob = s.status.as_ref()?.onboarding.clone()?;
            Some((ob, s.settings.overlay_preview))
        })
    });
    let collapsed = ses.collapsed;
    let hidden = move || {
        if collapsed.get() {
            return false;
        }
        let open = vm.with(|v| {
            v.as_ref()
                .is_some_and(|(ob, _)| ob.active && !ob.steps.is_empty())
        });
        !open || ses.dismissed.get()
    };
    let steps = (0..STEPS.len())
        .map(|i| step_view(env, i, vm, lang))
        .map(IntoAny::into_any)
        .collect_view();
    let dismiss = move |_| {
        ses.dismissed.set(true);
        spawn_local(async move {
            let saved = write_setting(tr, json!({ "onboardingDone": true })).await;
            settle_dismiss(ses, saved);
        });
    };
    // 折叠行本身就是「重看引导」按钮（D1-11）：与设置页那颗按钮同一个写入
    let collapsed_row = move || {
        collapsed.get().then(|| {
            view! {
                <button
                    type="button"
                    class="btn ghost"
                    data-onboard-collapsed="1"
                    data-i18n="onboard.done"
                    on:click=move |_| {
                        spawn_local(async move {
                            let _saved = write_setting(
                                    tr,
                                    json!({ "onboardingDone": false, "onboardingStep": 0 }),
                                )
                                .await;
                        });
                    }
                >
                    {tr.t("onboard.done")}
                </button>
            }
        })
    };
    view! {
        <section
            id="onboard-card"
            class="card col-12"
            class:hidden=hidden
            class:collapsed=move || collapsed.get()
        >
            <h2 class:hidden=move || collapsed.get()>
                <span data-i18n="onboard.title">{tr.t("onboard.title")}</span>
                <span class="card-tools">
                    <button
                        type="button"
                        id="btn-onboard-dismiss"
                        class="btn ghost"
                        on:click=dismiss
                    >
                        <span data-i18n="onboard.dismiss">{tr.t("onboard.dismiss")}</span>
                    </button>
                </span>
            </h2>
            {steps}
            <div class="seg-help" class:hidden=move || collapsed.get()>
                <p class="hint" data-i18n="onboard.uiMode.normalDesc">
                    {tr.t("onboard.uiMode.normalDesc")}
                </p>
                <p class="hint" data-i18n="onboard.uiMode.expertDesc">
                    {tr.t("onboard.uiMode.expertDesc")}
                </p>
            </div>
            // 内存读取 / 云统计就地开关（外审 U4；D-19：默认仍开，可关）
            {privacy_toggles(tr, vm, collapsed)}
            {collapsed_row}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::types::{StatusActionKind, UiText};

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

    /// 引导未完成、总开关开着、预览关着、第 4 步宿主侧未完成、其余四步也没齐（不触发折叠）。
    fn pending_track() -> Track {
        Track {
            active: true,
            overlay_enabled: true,
            has_steps: true,
            preview_step_value: 4,
            ..Track::default()
        }
    }

    /// statusR5Dom「IR2-G-01：第 4 步按钮文案随预览开关切换」的会话记忆：预览关着什么都不做 → 打开（宿主回流）记下
    /// 「见过」→ 关掉（宿主回流）写第 4 步落盘一次；回流前同样的帧不重复写（TS `markedPreview`）。
    #[test]
    fn preview_opened_then_closed_marks_step_four_once() {
        let closed = pending_track();
        assert_eq!(plan(&closed, Memory::default()), Plan::default());
        let opened = Track {
            overlay_preview: true,
            ..pending_track()
        };
        let p = plan(&opened, Memory::default());
        assert!(p.open_seen, "预览开着应记下见过");
        assert!(!p.mark_preview && !p.start_collapse);
        let seen = Memory {
            open_seen: true,
            ..Memory::default()
        };
        assert!(!plan(&opened, seen).open_seen, "已记过不重复记");
        let p = plan(&closed, seen);
        assert!(p.mark_preview, "开过又关掉应写第 4 步落盘");
        let marked = Memory {
            marked: true,
            ..seen
        };
        assert!(
            !plan(&closed, marked).mark_preview,
            "已发出、未回流时不重复写"
        );
        // 宿主回流（落盘位已在）：不再写
        let persisted = Track {
            preview_done: true,
            ..pending_track()
        };
        assert!(!plan(&persisted, seen).mark_preview);
    }

    /// IR2-G-12：总开关关着时预览什么也不出现，开过也不算看过——关掉后不落盘。
    #[test]
    fn preview_with_overlay_disabled_does_not_count() {
        let opened = Track {
            overlay_enabled: false,
            overlay_preview: true,
            ..pending_track()
        };
        assert!(!plan(&opened, Memory::default()).open_seen);
        let closed = Track {
            overlay_enabled: false,
            ..pending_track()
        };
        assert!(!plan(&closed, Memory::default()).mark_preview);
    }

    /// TS `trackPreviewProgress` 的 `inGame` 分支（宿主 `previewMarkDue`）：没开过预览也写；引导已完成 / 已发出不写。
    #[test]
    fn in_game_marks_step_four_without_preview() {
        let due = Track {
            preview_mark_due: true,
            ..pending_track()
        };
        assert!(plan(&due, Memory::default()).mark_preview);
        let done = Track {
            active: false,
            ..due.clone()
        };
        assert!(!plan(&done, Memory::default()).mark_preview, "引导已完成");
        let marked = Memory {
            marked: true,
            ..Memory::default()
        };
        assert!(!plan(&due, marked).mark_preview);
    }

    /// D1-11：`onboardingDone` 从 true 变回 false（「重新显示引导」）复位全部会话记忆，之后按复位后的记忆判定；
    /// 折叠计时器写 true 之前帧里仍是 false（上一帧 false / 首帧）不算。
    #[test]
    fn reshow_resets_the_session_memory() {
        let all = Memory {
            last_done: Some(true),
            open_seen: true,
            marked: true,
            collapsed: true,
            timer: true,
        };
        let reshown = Track {
            others_done: true,
            ..pending_track()
        };
        let p = plan(&reshown, all);
        assert!(p.reset);
        assert!(!p.mark_preview, "复位后没见过预览");
        assert!(!p.start_collapse, "复位后第 4 步未完成，不折叠");
        for last_done in [None, Some(false)] {
            let m = Memory { last_done, ..all };
            assert!(!plan(&reshown, m).reset, "{last_done:?}");
        }
        // 复位后五步已全绿：同一帧照常起折叠计时器
        let green = Track {
            preview_done: true,
            ..reshown
        };
        let p = plan(&green, all);
        assert!(p.reset && p.start_collapse);
    }

    /// TS `renderOnboard` 末段：五步全绿起一次 400 ms 折叠；计时器在走 / 已折叠 / 已完成 / 没有步骤都不起。
    /// 第 4 步可由会话记忆补齐（开过又关掉，同一帧也写落盘）。
    #[test]
    fn all_green_starts_the_collapse_once() {
        let green = Track {
            others_done: true,
            preview_done: true,
            ..pending_track()
        };
        assert!(plan(&green, Memory::default()).start_collapse);
        let timer = Memory {
            timer: true,
            ..Memory::default()
        };
        assert!(!plan(&green, timer).start_collapse, "计时器在走");
        let collapsed = Memory {
            collapsed: true,
            ..Memory::default()
        };
        assert!(!plan(&green, collapsed).start_collapse, "已折叠");
        let done = Track {
            done: true,
            ..green.clone()
        };
        assert!(!plan(&done, Memory::default()).start_collapse, "已完成");
        let empty = Track {
            has_steps: false,
            ..green
        };
        assert!(!plan(&empty, Memory::default()).start_collapse, "没有步骤");
        let by_session = Track {
            others_done: true,
            ..pending_track()
        };
        let seen = Memory {
            open_seen: true,
            ..Memory::default()
        };
        let p = plan(&by_session, seen);
        assert!(p.start_collapse && p.mark_preview);
        let still_open = Track {
            overlay_preview: true,
            ..by_session
        };
        assert!(!plan(&still_open, seen).start_collapse, "预览还开着");
    }

    fn step_vm(done: bool, text: UiText, action: Option<StatusActionVM>) -> OnboardStepVM {
        OnboardStepVM {
            done,
            text,
            action,
            ..OnboardStepVM::default()
        }
    }

    /// IR2-G-01 末段「开过又关掉应算完成、完成后不再给按钮」；会话记忆没满足时照宿主给「打开预览」。
    #[test]
    fn step_four_done_by_session_drops_its_action() {
        let tr = tr_with(&[("onboard.hint.preview", "打开预览，确认悬浮层的位置与大小。")]);
        let act = StatusActionVM {
            kind: StatusActionKind::TogglePreview,
            label_key: "onboard.act.preview".to_owned(),
            ..StatusActionVM::default()
        };
        let st = step_vm(
            false,
            UiText::key("onboard.hint.preview"),
            Some(act.clone()),
        );
        let m = step_model(tr, &st, false, "zh-CN");
        assert!(!m.done);
        assert_eq!(m.text, "打开预览，确认悬浮层的位置与大小。");
        assert_eq!(m.action, Some(act));
        let m = step_model(tr, &st, true, "zh-CN");
        assert!(m.done, "开过又关掉应算完成");
        assert_eq!(m.action, None, "完成后不再给按钮");
    }

    /// statusR5Dom「IR-H2-08」首启第 1 步同口径：手填目录被拒说出原因、按钮「重新选择」（文案与动作取宿主）。
    #[test]
    fn rejected_hs_path_step_says_reason_and_repicks() {
        let tr = tr_with(&[
            (
                "status.hsPathRejected.notHs",
                "已指定的目录不是炉石目录：{path}",
            ),
            ("act.repick", "重新选择"),
        ]);
        let act = StatusActionVM {
            kind: StatusActionKind::RepickHsPath,
            label_key: "act.repick".to_owned(),
            ..StatusActionVM::default()
        };
        let st = OnboardStepVM {
            err: true,
            ..step_vm(
                false,
                UiText::with_vars(
                    "status.hsPathRejected.notHs",
                    [("path", UiText::raw("D:\\Games\\Battle.net"))],
                ),
                Some(act.clone()),
            )
        };
        let m = step_model(tr, &st, false, "zh-CN");
        assert_eq!(m.text, "已指定的目录不是炉石目录：D:\\Games\\Battle.net");
        assert!(m.err && !m.done);
        assert_eq!(m.action, Some(act));
    }

    /// NEW-w2-status-03：侧栏进度与结论条「就绪 n / 5」同一口径——第 4 步宿主侧未完成、本会话开过又关掉预览时加 1；
    /// 预览还开着 / 宿主已算进去不加（复现：只有旅程行出错时开关一次预览，两处数字此前差 1）。
    #[test]
    fn session_ready_counts_the_preview_closed_this_session() {
        let ses = session();
        ses.open_seen.set(false);
        assert_eq!(session_ready(3, false, false), 3, "没开过预览");
        ses.open_seen.set(true);
        assert_eq!(session_ready(3, false, false), 4, "开过又关掉");
        assert_eq!(session_ready(3, false, true), 3, "预览还开着");
        assert_eq!(session_ready(4, true, false), 4, "宿主已算进去");
        ses.open_seen.set(false);
    }

    /// NEW-r11-hmui-05（b2-41 #2）：「不再显示」先收起，写设置失败回滚露出；写成功保持收起（等宿主回流）。
    #[test]
    fn dismiss_rolls_back_when_the_write_fails() {
        let ses = Session {
            open_seen: RwSignal::new(false),
            marked: RwSignal::new(false),
            collapsed: RwSignal::new(false),
            dismissed: RwSignal::new(true),
        };
        settle_dismiss(ses, false);
        assert!(!ses.dismissed.get_untracked(), "写失败：卡片重新露出");
        ses.dismissed.set(true);
        settle_dismiss(ses, true);
        assert!(ses.dismissed.get_untracked(), "写成功：保持收起");
    }

    /// rendererSeg「方向键移焦并选中，两端回环；上下与左右等价」「Home / End 直接定位两端」「无关按键不拦截」。
    #[test]
    fn seg_keys_loop_and_jump_to_the_ends() {
        for key in ["ArrowRight", "ArrowDown", "ArrowLeft", "ArrowUp"] {
            assert_eq!(
                seg_target(key, UiMode::Normal),
                Some(UiMode::Expert),
                "{key}"
            );
            assert_eq!(
                seg_target(key, UiMode::Expert),
                Some(UiMode::Normal),
                "{key}"
            );
        }
        assert_eq!(seg_target("Home", UiMode::Expert), Some(UiMode::Normal));
        assert_eq!(seg_target("End", UiMode::Normal), Some(UiMode::Expert));
        for key in ["a", "Enter", " ", "Tab", "Escape"] {
            assert_eq!(seg_target(key, UiMode::Normal), None, "{key}");
        }
    }

    fn toggle(key: &str, on: bool) -> OnboardToggleVM {
        OnboardToggleVM {
            key: key.to_owned(),
            id: format!("onboard-{key}"),
            // 用例只按设置键找值，文案键给字面量（拼前缀会被 i18n 审计当成未登记的动态键族）
            label_key: "onboard.privacy.memory".to_owned(),
            hint_key: "onboard.privacy.memoryHint".to_owned(),
            on,
        }
    }

    /// 外审 U4：按设置键找宿主当前值，补丁只动被切换的那一项。
    #[test]
    fn privacy_toggle_reads_host_value_by_key() {
        let toggles = [
            toggle("memoryReaderEnabled", true),
            toggle("cloudStatsEnabled", false),
        ];
        assert_eq!(toggle_on(&toggles, "memoryReaderEnabled"), Some(true));
        assert_eq!(toggle_on(&toggles, "cloudStatsEnabled"), Some(false));
        assert_eq!(toggle_on(&toggles, "overlayEnabled"), None, "帧里没有的键");
        assert_eq!(toggle_on(&[], "cloudStatsEnabled"), None);
        assert_eq!(toggles[1].patch(true), json!({ "cloudStatsEnabled": true }));
    }

    /// 外审 U4：勾选乐观——切换后照用户的值显示；写失败扳回宿主值；写成或已被后一次切换覆盖都不动。
    #[test]
    fn privacy_toggle_is_optimistic_and_reverts_on_failure() {
        assert!(shown_checked(None, true), "没切过：照宿主");
        assert!(!shown_checked(Some(false), true), "切过：照乐观值");
        // 关掉（宿主仍是开）：写失败 → 扳回宿主
        assert_eq!(settle_toggle(Some(false), false, false), None);
        assert!(shown_checked(
            settle_toggle(Some(false), false, false),
            true
        ));
        // 写成：保留乐观值，等宿主回流再清（不闪回旧值）
        assert_eq!(settle_toggle(Some(false), false, true), Some(false));
        // 连点两下：先发的那次失败时乐观值已是后一次的值，不动
        assert_eq!(settle_toggle(Some(true), false, false), Some(true));
        // 宿主回流已清掉乐观值后才失败：保持照宿主
        assert_eq!(settle_toggle(None, false, false), None);
    }
}
