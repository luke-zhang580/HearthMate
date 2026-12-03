//! 首启引导卡 #onboard-card 与窗口会话记忆。
//!
//! 四步的完成判定、文案与动作读宿主 `OnboardingVM`。
//! - 四步完成 400 ms 后折叠成「已就绪 · 重看引导」并写 `onboardingDone`。
//! - 「重新显示引导」让窗口会话重新开始。
//! - 「不再显示」先就地收起再写设置；
//! - 底部内存读取、云统计开关使用宿主 OnboardingVM.toggles，切换后先乐观显示用户值，
//!   写失败时撤销仍属于该动作的乐观值。
//!
//! 会话记忆与计时器由常驻侧栏安装一次，跨页仍跟踪；
//! 卡片本体仅在首页挂载。第 4 步选档调用 set-ui-mode，并携带计数器待确认层，
//! 和设置页共用 pages::counter_pending。

use std::cell::Cell;
use std::time::Duration;

use hm_contract::ipc::UiModeSource;
use hm_contract::types::{OnboardStepVM, OnboardToggleVM, OnboardingVM, StatusActionVM, UiMode};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;
use wasm_bindgen::JsCast;

use super::status_page::{action_button, set_ui_mode, write_setting, Env};
use super::{attr_selector, counter_pending, icon};
use crate::app::{AppCtx, MainState};
use crate::i18n::Tr;
use crate::ui_text;

/// 四步（页面顺序）：`data-step` 与标题键。
const STEPS: [(&str, &str); 4] = [
    ("hsPath", "onboard.step.hsPath"),
    ("logConfig", "onboard.step.logConfig"),
    ("cards", "onboard.step.cards"),
    ("uiMode", "onboard.step.uiMode"),
];
/// 第 4 步（选档，`.act` 里是静态分段）的下标。
const UI_MODE_STEP: usize = 3;

/// 窗口会话记忆（全是 `Copy` 的信号，挂在主窗壳的 Owner 下，随整个窗口存活）。
#[derive(Clone, Copy)]
struct Session {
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
        collapsed: RwSignal::new(false),
        dismissed: RwSignal::new(false),
    };
    SESSION.set(Some(s));
    s
}

/// 会话跟踪与折叠判定所需的宿主状态。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Track {
    done: bool,
    ready: bool,
}

impl Track {
    fn of(state: &MainState) -> Option<Self> {
        let vm = &state.status.as_ref()?.onboarding;
        Some(Self {
            done: state.settings.onboarding_done,
            ready: vm.all_done && !vm.steps.is_empty(),
        })
    }
}

/// 会话记忆此刻的值（[`plan`] 的输入）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Memory {
    /// 上一帧看到的 `onboardingDone`
    last_done: Option<bool>,
    collapsed: bool,
    /// 折叠计时器在走
    timer: bool,
}

/// 这一帧要做的事（[`install_session`] 按字段顺序执行）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Plan {
    /// `onboardingDone` 落盘为 true 之后又变回 false（设置页「重新显示引导」）：复位全部会话记忆
    reset: bool,
    /// 启动 400 ms 折叠计时器。
    start_collapse: bool,
}

/// 根据帧切片与会话记忆决定本帧动作；
/// 如需复位，后续完成与折叠判断使用复位后的记忆，
/// 避免旧会话状态渗入重新显示的引导。
fn plan(t: &Track, m: Memory) -> Plan {
    // 只认「已落盘为 true 之后又变回 false」：折叠计时器写 true 之前帧里仍是 false，那段不算
    let reset = m.last_done == Some(true) && !t.done;
    let m = if reset { Memory::default() } else { m };
    Plan {
        reset,
        start_collapse: !m.collapsed && !t.done && t.ready && !m.timer,
    }
}

/// 读当前会话记忆（全部 untracked）。
fn memory(ses: Session) -> Memory {
    Memory {
        last_done: LAST_DONE.get(),
        collapsed: ses.collapsed.get_untracked(),
        timer: COLLAPSE_TIMER.get().is_some(),
    }
}

/// 不再显示：先乐观收起，写失败再露出；引导仍未完成时
/// 藏着的卡片下次启动又会出现，不如当场露出（失败原因由 `write_setting` 提示）；写成功等宿主回流 `onboardingDone`。
fn settle_dismiss(ses: Session, saved: bool) {
    if !saved {
        ses.dismissed.set(false);
    }
}

/// 复位会话记忆。
fn reset(ses: Session) {
    if let Some(handle) = COLLAPSE_TIMER.take() {
        handle.clear();
    }
    ses.collapsed.set(false);
    ses.dismissed.set(false);
}

/// 四步完成后等 400 ms，再折叠并写 onboardingDone。
fn start_collapse(tr: Tr, ses: Session) {
    let fire = move || {
        COLLAPSE_TIMER.set(None);
        ses.collapsed.set(true);
        spawn_local(async move {
            let _saved = write_setting(tr, json!({ "onboardingDone": true })).await;
        });
    };
    if let Some(handle) = crate::timers::timeout(fire, Duration::from_millis(400)) {
        COLLAPSE_TIMER.set(Some(handle));
    }
}

/// 常驻侧栏安装窗口会话记忆与折叠计时器。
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
        if todo.start_collapse {
            start_collapse(ctx.tr, ses);
        }
    });
}

/* ───────────────────────── 卡片 ───────────────────────── */

type CardMemo = Memo<Option<OnboardingVM>>;

/// 一步渲染时要的值。
#[derive(Clone, Debug, Default, PartialEq)]
struct StepModel {
    done: bool,
    err: bool,
    loading: bool,
    text: String,
    action: Option<StatusActionVM>,
}

/// 一步的渲染值直接取自宿主。
fn step_model(tr: Tr, st: &OnboardStepVM, lang: &str) -> StepModel {
    StepModel {
        done: st.done,
        err: st.err,
        loading: st.loading,
        text: ui_text::render(tr, &st.text, lang),
        action: st.action.clone(),
    }
}

fn step_view(env: Env, i: usize, vm: CardMemo, lang: Memo<String>) -> impl IntoView {
    let tr = env.ctx.tr;
    let ses = session();
    let model = Memo::new(move |_| {
        let lang = lang.get();
        vm.with(|v| {
            let st = v.as_ref()?.steps.get(i)?;
            Some(step_model(tr, st, &lang))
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
    // 第 4 步分段用标题作为组名，标题 id 为分段 id 加 -lbl。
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

/// 选档：引导档位分段的点击 / 方向键都走这里；在途时该项转圈。计数器待确认层随请求带上
/// （与设置页同一份）。
fn select_mode(env: Env, mode: UiMode, pending: RwSignal<Option<UiMode>>) {
    let Some(state) = env.ctx.state.get_untracked() else {
        return;
    };
    if pending.get_untracked().is_some() {
        return;
    }
    pending.set(Some(mode));
    let req = counter_pending::ui_mode_request(
        mode,
        UiModeSource::Onboarding,
        &state.settings.counter_modes,
    );
    let tr = env.ctx.tr;
    spawn_local(async move {
        set_ui_mode(tr, req).await;
        pending.set(None);
    });
}

/// 分段按键的目标档：方向键在两档间回环（上下与左右等价）、Home / End 到两端；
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

/// 第 4 步的 `.act`：静态 `.seg[role=radiogroup]`，选中态读 `uiModePick`（没选过档两项都不选中）。
fn ui_mode_seg(env: Env, vm: CardMemo) -> impl IntoView {
    let tr = env.ctx.tr;
    let pending = RwSignal::new(None::<UiMode>);
    let pick = move || vm.with(|v| v.as_ref().and_then(|ob| ob.ui_mode_pick));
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

/// 底部就地开关：privacy-row 包含标题、说明与复选框，
/// 标题和说明分别提供 id，输入框置于 switch 内；不写 data-setting，避免被通用设置行重复处理。
/// 写入走设置页同一个 `set-setting`（[`write_setting`]，失败自带 err toast）。
fn privacy_row(tr: Tr, vm: CardMemo, t: OnboardToggleVM) -> impl IntoView {
    let local = RwSignal::new(None::<bool>);
    let host = {
        let (key, init) = (t.key.clone(), t.on);
        Memo::new(move |_| {
            vm.with(|v| v.as_ref().and_then(|ob| toggle_on(&ob.toggles, &key)))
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
            local.try_update(|l| *l = settle_toggle(*l, v, saved));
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
/// 主窗提供说明与去设置动作；跳过引导不另弹窗，设置页仍可修改。
fn privacy_toggles(tr: Tr, vm: CardMemo, collapsed: RwSignal<bool>) -> impl IntoView {
    let toggles = Memo::new(move |_| {
        vm.with(|v| v.as_ref().map(|ob| ob.toggles.clone()).unwrap_or_default())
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
/// 本会话已就绪与重看引导一行。
pub(crate) fn onboard_card(env: Env, lang: Memo<String>) -> impl IntoView {
    let ctx = env.ctx;
    let tr = ctx.tr;
    let ses = session();
    let vm: CardMemo = Memo::new(move |_| {
        ctx.state.with(|s| {
            let s = s.as_deref()?;
            Some(s.status.as_ref()?.onboarding.clone())
        })
    });
    let collapsed = ses.collapsed;
    let hidden = move || {
        if collapsed.get() {
            return false;
        }
        let open = vm.with(|v| {
            v.as_ref()
                .is_some_and(|ob| ob.active && !ob.steps.is_empty())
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
    // 折叠行本身就是「重看引导」按钮：与设置页那颗按钮同一个写入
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
                                    json!({ "onboardingDone": false, "onboardingModeSelected": false }),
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
            // 内存读取与云统计就地开关，读取宿主当前值。
            {privacy_toggles(tr, vm, collapsed)}
            {collapsed_row}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use hm_contract::types::{StatusActionKind, UiText};

    use super::*;

    #[test]
    fn reshow_resets_the_session_memory() {
        let old = Memory {
            last_done: Some(true),
            collapsed: true,
            timer: true,
        };
        let reshown = Track::default();
        let result = plan(&reshown, old);
        assert!(result.reset && !result.start_collapse);
        assert!(!plan(&reshown, Memory::default()).reset);
        let ready = Track {
            done: false,
            ready: true,
        };
        let result = plan(&ready, old);
        assert!(result.reset && result.start_collapse);
    }

    #[test]
    fn all_green_starts_the_collapse_once() {
        let ready = Track {
            done: false,
            ready: true,
        };
        assert!(plan(&ready, Memory::default()).start_collapse);
        assert!(!plan(&Track::default(), Memory::default()).start_collapse);
        assert!(
            !plan(
                &Track {
                    done: true,
                    ..ready
                },
                Memory::default()
            )
            .start_collapse
        );
        assert!(
            !plan(
                &ready,
                Memory {
                    timer: true,
                    ..Memory::default()
                }
            )
            .start_collapse
        );
        assert!(
            !plan(
                &ready,
                Memory {
                    collapsed: true,
                    ..Memory::default()
                }
            )
            .start_collapse
        );
    }

    fn step_vm(done: bool, text: UiText, action: Option<StatusActionVM>) -> OnboardStepVM {
        OnboardStepVM {
            done,
            text,
            action,
            ..OnboardStepVM::default()
        }
    }

    /// 第 1 步手填路径被拒时，文案和重新选择动作直接来自宿主。
    #[test]
    fn rejected_hs_path_step_says_reason_and_repicks() {
        let tr = crate::test_support::tr_locale("zh-CN");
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
        let m = step_model(tr, &st, "zh-CN");
        assert_eq!(m.text, "已指定的目录不是炉石目录：D:\\Games\\Battle.net");
        assert!(m.err && !m.done);
        assert_eq!(m.action, Some(act));
    }

    /// 不再显示先收起，失败时回滚，成功则等待宿主帧确认。
    #[test]
    fn dismiss_rolls_back_when_the_write_fails() {
        let ses = Session {
            collapsed: RwSignal::new(false),
            dismissed: RwSignal::new(true),
        };
        settle_dismiss(ses, false);
        assert!(!ses.dismissed.get_untracked(), "写失败：卡片重新露出");
        ses.dismissed.set(true);
        settle_dismiss(ses, true);
        assert!(ses.dismissed.get_untracked(), "写成功：保持收起");
    }

    /// 方向键移动焦点并选中、两端回环；Home / End 定位两端，无关按键不拦截。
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

    /// 按设置键读取宿主当前值，补丁只写被切换项。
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

    /// 乐观勾选：失败时回退宿主值；成功或已被后一次切换覆盖时不回滚。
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
