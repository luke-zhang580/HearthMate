//! M-02 首启引导卡（`#onboard-card`，TS `app.ts` 895–1218 的就绪旅程 + `bindOnboardEvents`）。
//!
//! 五步的完成判定 / 文案 / 动作全读宿主 `OnboardingVM`（`StatusVM.onboarding`），渲染层不重判；只有宿主看不见
//! 的窗口会话记忆留在这里（宿主报告 §1.4 / §7.2）：
//! - 第 4 步「开过又关掉预览」（TS `previewOpenSeen`）：满足时这一步算完成，并写 `{ onboardingStep: previewStepValue }`；
//!   宿主说「正在对局、预览位还没落盘」（`previewMarkDue`）时同样写；本会话已发出未回流的写入记 `marked`（TS `markedPreview`），
//!   随 `set-ui-mode` 的 `previewDone` 带给宿主；
//! - 五步全绿 400 ms 后折叠成「已就绪 · 重看引导」一行并写 `onboardingDone`（TS `collapseOnboardCard`）；
//!   `onboardingDone` 从 true 变回 false（设置页「重新显示引导」）时复位全部会话记忆（D1-11）；
//! - 「不再显示」先就地收起再写设置。
//!
//! TS 的 `renderStatus` 不论当前页签每帧都跑，所以记忆与计时器由常驻侧栏装一次（[`install_session`]），
//! 卡片本体（[`onboard_card`]）只在状态页挂载时渲染。第 5 步选档走类型化命令 `set-ui-mode`。

use std::cell::Cell;
use std::time::Duration;

use hm_contract::ipc::IpcApplied;
use hm_contract::types::{OnboardingVM, StatusActionVM, UiMode};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use wasm_bindgen::JsCast;

use super::status_page::{action_button, set_ui_mode, write_setting, Env};
use super::{attr_selector, icon};
use crate::app::AppCtx;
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
    static COLLAPSE_TIMER: Cell<Option<TimeoutHandle>> = const { Cell::new(None) };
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

/// 全局钩子的帧切片（TS `trackPreviewProgress` + `renderOnboard` 的折叠判定要看的字段）。
#[derive(Clone, Debug, PartialEq)]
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
    fn of(state: &hm_contract::types::AppState) -> Option<Self> {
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
/// 进度记录失败不打扰用户：清掉 `marked`，下次满足条件再写。
fn mark_preview(t: &Track, ses: Session) {
    if !t.active || ses.marked.get_untracked() {
        return;
    }
    ses.marked.set(true);
    let patch = json!({ "patch": { "onboardingStep": t.preview_step_value } });
    spawn_local(async move {
        let ok = match bridge::cmd::<Value, IpcApplied>("set-setting", &patch).await {
            Ok(reply) => reply.ok,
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
    match set_timeout_with_handle(fire, Duration::from_millis(400)) {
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
        // 只认「已落盘为 true 之后又变回 false」：折叠计时器写 true 之前帧里仍是 false，那段不算
        if LAST_DONE.get() == Some(true) && !t.done {
            reset(ses);
        }
        LAST_DONE.set(Some(t.done));
        // 总开关关着时预览什么也不出现，开过也不算看过（IR2-G-12）
        let seen = ses.open_seen.get_untracked();
        if t.overlay_preview && t.overlay_enabled {
            if !seen {
                ses.open_seen.set(true);
            }
        } else if seen && !t.overlay_preview && !t.preview_done {
            mark_preview(&t, ses);
        }
        if t.preview_mark_due {
            mark_preview(&t, ses);
        }
        if ses.collapsed.get_untracked() || t.done || !t.has_steps {
            return;
        }
        let preview_ok = t.preview_done || (ses.open_seen.get_untracked() && !t.overlay_preview);
        if t.others_done && preview_ok && COLLAPSE_TIMER.get().is_none() {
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

fn step_view(env: Env, i: usize, vm: CardMemo, lang: Memo<String>) -> impl IntoView {
    let tr = env.ctx.tr;
    let ses = session();
    let model = Memo::new(move |_| {
        let lang = lang.get();
        vm.with(|v| {
            let (ob, preview_on) = v.as_ref()?;
            let st = ob.steps.get(i)?;
            let by_session = i == PREVIEW_STEP && !st.done && preview_seen_closed(*preview_on);
            Some(StepModel {
                done: st.done || by_session,
                err: st.err,
                loading: st.loading,
                text: ui_text::render(tr, &st.text, &lang),
                // 本步已完成就不再给动作（TS `act: previewStepDone() ? null : …`）
                action: if by_session { None } else { st.action.clone() },
            })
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

/// 选档（TS `applyUiMode`）：引导档位分段的点击 / 方向键都走这里；在途时该项转圈。
fn select_mode(env: Env, mode: UiMode, pending: RwSignal<Option<UiMode>>) {
    if env.ctx.state.with_untracked(Option::is_none) || pending.get_untracked().is_some() {
        return;
    }
    pending.set(Some(mode));
    let marked = session().marked.get_untracked();
    let tr = env.ctx.tr;
    spawn_local(async move {
        set_ui_mode(tr, mode, marked).await;
        pending.set(None);
    });
}

/// 分段的键盘（TS `ui/seg.ts` 的 `bindSeg`）：方向键在两档间回环、Home / End 到两端；焦点移动的同时选中。
fn seg_keydown(
    env: Env,
    ev: &web_sys::KeyboardEvent,
    current: UiMode,
    pending: RwSignal<Option<UiMode>>,
) {
    let other = match current {
        UiMode::Normal => UiMode::Expert,
        UiMode::Expert => UiMode::Normal,
    };
    let target = match ev.key().as_str() {
        "ArrowRight" | "ArrowDown" | "ArrowLeft" | "ArrowUp" => other,
        "Home" => UiMode::Normal,
        "End" => UiMode::Expert,
        _ => return,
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
            if !write_setting(tr, json!({ "onboardingDone": true })).await {
                ses.dismissed.set(false);
            }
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
            // 首启告知内存读取的作用与 EULA 风险（D-19：默认仍开，可关）
            <p class="note info" id="onboard-memory-note" class:hidden=move || collapsed.get()>
                {icon("i-info-f", "ic")}
                <span data-i18n="onboard.memoryNote">{tr.t("onboard.memoryNote")}</span>
                <button
                    type="button"
                    id="btn-onboard-memory"
                    class="btn ghost xs"
                    on:click=move |_| super::go_settings(ctx, "set-memory-reader")
                >
                    <span data-i18n="act.goSettings">{tr.t("act.goSettings")}</span>
                </button>
            </p>
            {collapsed_row}
        </section>
    }
}
