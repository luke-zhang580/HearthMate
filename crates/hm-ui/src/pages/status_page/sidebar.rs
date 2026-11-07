//! 侧栏健康胶囊 / 就绪进度（TS `app.ts` 的 `syncSidebarHealth`）+ 状态页的全局钩子。
//!
//! TS 的 `renderStatus` 不论当前在哪一页每帧都跑（侧栏胶囊、首启进度落盘、恢复通知 toast 都由它带出）；
//! WASM 主窗只挂当前页，所以这些「不看页签」的部分挂在常驻的侧栏上：
//! - 胶囊读 `StatusVM.health`（档位 + `pill` 文案，宿主与整页同一份判定）；首启未完成时让位给 `.readiness`；
//! - 就绪进度读 `OnboardingVM.ready`（加上第 4 步「开过又关掉预览」的会话记忆，`pages::onboarding::session_ready`，
//!   与结论条「就绪 n / 5」同一口径）；
//! - 首启的会话记忆与折叠计时器（[`crate::pages::onboarding::install_session`]）；
//! - 「从备份恢复」结论 toast：按 `restoreToast.id` 去重（内存 + `sessionStorage`，主窗重载也不重复弹，B4-08）；
//! - 底部的悬浮层小卡：跟随状态 + 预览 / 锁定。
//!
//! 胶囊只在警告 / 出错时出现，点了回首页。

use std::cell::Cell;

use hm_contract::types::{StatusHealthKind, StatusPillVM, StatusTone};
use js_sys::{Array, Reflect};
use leptos::prelude::*;
use wasm_bindgen::JsValue;

use super::actions::{toggle_preview, Env};
use super::home::{overlay_locked, toggle_lock};
use super::model::{health_icon, health_str, readiness_width};
use crate::app::{AppCtx, MainState, Tab};
use crate::bridge;
use crate::feedback::{toast_opts, ToastKind, ToastOpts};
use crate::i18n::Tr;
use crate::pages::{lang_or_default, onboarding};
use crate::ui_text;

thread_local! {
    /// 已提示过的恢复结论（按 id；TS `restoreNoticeShownTs`）
    static RESTORE_SHOWN: Cell<Option<i64>> = const { Cell::new(None) };
}

/// `sessionStorage` 里记已提示过的恢复结论（TS `RESTORE_NOTICE_KEY`）。
const RESTORE_NOTICE_KEY: &str = "hm.restoreNoticeShown";

/// `sessionStorage.<method>(...)`（web-sys 没开 Storage 特性，经 Reflect；存储不可用时 `None`）。
fn session_storage(method: &str, args: &[&str]) -> Option<JsValue> {
    let win = web_sys::window()?;
    let storage = Reflect::get(&win, &JsValue::from_str("sessionStorage"))
        .ok()
        .filter(JsValue::is_object)?;
    let list = Array::new();
    for arg in args {
        list.push(&JsValue::from_str(arg));
    }
    bridge::call_js_method(&storage, method, &list).ok()
}

fn tone_kind(tone: StatusTone) -> ToastKind {
    match tone {
        StatusTone::Ok => ToastKind::Ok,
        StatusTone::Warn => ToastKind::Warn,
        StatusTone::Err => ToastKind::Err,
        StatusTone::Info => ToastKind::Info,
        StatusTone::Unknown => ToastKind::Unknown,
    }
}

/// 恢复结论 toast 要不要弹（TS `maybeToastRestoreNotice` 的去重）：本窗口内存里记过同一 id 不弹；否则再看会话存储
/// （主窗重载后内存清空，B4-08），记过同一 id 也不弹。`stored` 只在内存没记过时才读。
fn restore_toast_due(shown: Option<i64>, id: i64, stored: impl FnOnce() -> Option<String>) -> bool {
    shown != Some(id) && stored().as_deref() != Some(id.to_string().as_str())
}

/// 本次启动「从备份恢复」的换入结论 toast（TS `maybeToastRestoreNotice`）：成功 / 延期 / 丢弃 / 失败各一次。
fn install_restore_toast(ctx: AppCtx) {
    let notice = Memo::new(move |_| {
        ctx.state.with(|s| {
            s.as_deref()
                .and_then(|s| s.status.as_ref())
                .and_then(|st| st.page.as_ref())
                .and_then(|page| page.restore_toast.clone())
        })
    });
    Effect::new(move |_| {
        let Some(notice) = notice.get() else {
            return;
        };
        let due = restore_toast_due(RESTORE_SHOWN.get(), notice.id, || {
            session_storage("getItem", &[RESTORE_NOTICE_KEY]).and_then(|v| v.as_string())
        });
        RESTORE_SHOWN.set(Some(notice.id));
        if !due {
            return;
        }
        let id = notice.id.to_string();
        // 存储不可用：只按内存记一次
        let _stored = session_storage("setItem", &[RESTORE_NOTICE_KEY, id.as_str()]);
        let lang = ctx
            .state
            .with_untracked(|s| lang_or_default(s.as_deref().map_or("", |s| s.lang.as_str())));
        let text = untrack(|| ui_text::render(ctx.tr, &notice.text, &lang));
        toast_opts(
            tone_kind(notice.tone),
            text,
            None,
            ToastOpts {
                sticky: notice.sticky,
                duration_ms: 0,
            },
        );
    });
}

/// 胶囊文案（`StatusPillVM`：`plural` → `fmtPlural(key, n)`；有 `n` → `fmt(key, {n})`；否则 `t(key)`）。
/// 首页「系统状态」抬头复述同一句。
pub(super) fn pill_text(tr: Tr, pill: &StatusPillVM) -> String {
    match (pill.plural, pill.n) {
        (true, n) => tr.fmt_plural(&pill.key, n.unwrap_or(0), &[]),
        (false, Some(n)) => tr.fmt(&pill.key, &[("n", n.to_string().as_str())]),
        (false, None) => tr.get(&pill.key),
    }
}

/// 侧栏帧切片：首帧前为 `None`（胶囊与就绪进度保持 index.html 的隐藏骨架）。
#[derive(Clone, Debug, PartialEq)]
struct SideFrame {
    kind: StatusHealthKind,
    pill: StatusPillVM,
    /// 首启未完成（`!settings.onboardingDone`）：胶囊让位给就绪进度
    onboarding: bool,
    /// 宿主算的完成步数（会话记忆的那一步另加）
    ready: i64,
    /// 第 4 步宿主侧已完成
    preview_done: bool,
    overlay_preview: bool,
}

/// 胶囊的类：首帧前保持 index.html 的隐藏骨架；首启未完成时让位给就绪进度、正常时不出（都仍带档位、`.hidden`）。
fn pill_classes(f: Option<&SideFrame>) -> String {
    match f {
        None => "health-pill hidden".to_owned(),
        Some(f) if f.onboarding || f.kind == StatusHealthKind::Ok => {
            format!("health-pill {} hidden", health_str(f.kind))
        }
        Some(f) => format!("health-pill {}", health_str(f.kind)),
    }
}

/// 悬浮层小卡读的帧切片。
#[derive(Clone, Copy, Debug, PartialEq)]
struct OverlayFrame {
    enabled: bool,
    preview: bool,
    locked: bool,
    /// 悬浮层正跟着炉石窗口（宿主的游戏窗口行是 ok 档）
    following: bool,
}

impl OverlayFrame {
    fn of(s: &MainState) -> Self {
        let following = s
            .status
            .as_ref()
            .and_then(|st| st.page.as_ref())
            .and_then(|p| p.rows.iter().find(|r| r.id == "st-hswindow"))
            .is_some_and(|r| r.tone == StatusTone::Ok);
        Self {
            enabled: s.settings.overlay_enabled,
            preview: s.settings.overlay_preview,
            locked: overlay_locked(s),
            following,
        }
    }

    /// 状态那一句：关着 / 跟着炉石 / 等炉石。
    fn state_key(self) -> &'static str {
        if !self.enabled {
            "side.overlay.off"
        } else if self.following {
            "side.overlay.following"
        } else {
            "side.overlay.waiting"
        }
    }
}

/// 侧栏底部的悬浮层小卡（首帧前不出）。锁定按钮写的是动作：锁着时写「解锁」。
fn overlay_card(ctx: AppCtx) -> impl IntoView {
    let tr = ctx.tr;
    let env = Env::new(ctx);
    let frame = Memo::new(move |_| ctx.state.with(|s| s.as_deref().map(OverlayFrame::of)));
    let state_key = move || frame.get().map_or("", OverlayFrame::state_key);
    let following = move || frame.get().is_some_and(|f| f.enabled && f.following);
    let preview = move || frame.get().is_some_and(|f| f.preview);
    let locked = move || frame.get().is_some_and(|f| f.locked);
    let lock_key = move || if locked() { "act.unlock" } else { "tools.lock" };
    let busy = env.preview_busy;
    view! {
        <div class="side-ovl" id="side-overlay" class:hidden=move || frame.with(Option::is_none)>
            <div class="side-ovl-head">
                <span class="t" data-i18n="settings.group.overlay">
                    {tr.t("settings.group.overlay")}
                </span>
                <span class="st" class:ok=following>
                    {move || {
                        let key = state_key();
                        if key.is_empty() { String::new() } else { tr.get(key) }
                    }}
                </span>
            </div>
            <div class="side-ovl-acts">
                <button
                    type="button"
                    class="btn xs"
                    class:is-loading=move || busy.get()
                    disabled=move || busy.get()
                    aria-pressed=move || if preview() { "true" } else { "false" }
                    on:click=move |_| toggle_preview(env)
                >
                    <svg class="ic sm" aria-hidden="true">
                        <use href="#i-eye"></use>
                    </svg>
                    <span data-i18n="side.overlay.preview">{tr.t("side.overlay.preview")}</span>
                </button>
                <button
                    type="button"
                    class="btn xs"
                    on:click=move |_| toggle_lock(tr, frame.get_untracked().is_some_and(|f| f.locked))
                >
                    <svg class="ic sm" aria-hidden="true">
                        <use href=move || if locked() { "#i-unlock" } else { "#i-lock" }></use>
                    </svg>
                    <span data-i18n=lock_key>{move || tr.get(lock_key())}</span>
                </button>
            </div>
        </div>
    }
}

/// `#health-pill` + `.readiness`（壳在侧栏导航之后放置；DOM 同 index.html）。
pub(crate) fn sidebar_status(ctx: AppCtx) -> impl IntoView {
    let tr = ctx.tr;
    onboarding::install_session(ctx);
    install_restore_toast(ctx);
    let frame = Memo::new(move |_| {
        ctx.state.with(|s| {
            let s = s.as_deref()?;
            let status = s.status.as_ref()?;
            let ob = status.onboarding.as_ref();
            Some(SideFrame {
                kind: status.health.kind,
                pill: status.health.pill.clone(),
                onboarding: ob.map_or(!s.settings.onboarding_done, |o| o.active),
                ready: ob.map_or(0, |o| o.ready),
                preview_done: ob.is_none_or(onboarding::preview_step_done),
                overlay_preview: s.settings.overlay_preview,
            })
        })
    });
    let pill_class = move || frame.with(|f| pill_classes(f.as_ref()));
    let pill_icon = move || health_icon(frame.with(|f| f.as_ref().map(|f| f.kind)));
    let pill_label = Memo::new(move |_| {
        frame.with(|f| {
            f.as_ref()
                .map(|f| pill_text(tr, &f.pill))
                .unwrap_or_default()
        })
    });
    let pill_tip = move || pill_label.with(|t| (!t.is_empty()).then(|| t.clone()));
    let ready = Memo::new(move |_| {
        frame.with(|f| {
            f.as_ref()
                .map(|f| onboarding::session_ready(f.ready, f.preview_done, f.overlay_preview))
        })
    });
    let readiness_hidden = move || !frame.with(|f| f.as_ref().is_some_and(|f| f.onboarding));
    let readiness_text = move || {
        ready
            .get()
            .map(|n| tr.fmt("status.readiness", &[("n", n.to_string().as_str())]))
            .unwrap_or_default()
    };
    let bar_width = move || ready.get().map(readiness_width);
    view! {
        <button
            type="button"
            id="health-pill"
            class=pill_class
            data-tip=pill_tip
            title=pill_tip
            on:click=move |_| {
                crate::app::activate(ctx, Tab::Status);
            }
        >
            <svg class="ic" aria-hidden="true">
                <use href=pill_icon></use>
            </svg>
            <span class="txt">{move || pill_label.get()}</span>
        </button>
        <div class="readiness" class:hidden=readiness_hidden>
            <span class="txt">{readiness_text}</span>
            <div class="readiness-bar">
                <i style:width=bar_width></i>
            </div>
        </div>
        {overlay_card(ctx)}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::tr_with;

    /// B4-08：同一条恢复结论本窗口只弹一次（内存记过不读存储）；主窗重载后内存清空，会话存储里记过同一 id 也不弹；
    /// 新 id 照弹；存储不可用（读不到）时只按内存。
    #[test]
    fn restore_toast_is_shown_once_per_id() {
        let read = Cell::new(0);
        let storage = |value: Option<&'static str>| {
            read.set(read.get() + 1);
            value.map(str::to_owned)
        };
        assert!(!restore_toast_due(Some(7), 7, || storage(None)), "内存记过");
        assert_eq!(read.get(), 0, "内存记过时不读会话存储");
        assert!(
            !restore_toast_due(None, 7, || storage(Some("7"))),
            "重载后存储里记过"
        );
        assert!(
            restore_toast_due(Some(7), 8, || storage(Some("7"))),
            "新的一条照弹"
        );
        assert!(
            restore_toast_due(None, 7, || storage(None)),
            "存储不可用：按内存"
        );
        assert_eq!(read.get(), 3);
    }

    /// 恢复结论的色档 → toast 五态（unknown 不再落 info）。
    #[test]
    fn restore_tone_maps_to_toast_kind() {
        assert_eq!(tone_kind(StatusTone::Ok), ToastKind::Ok);
        assert_eq!(tone_kind(StatusTone::Warn), ToastKind::Warn);
        assert_eq!(tone_kind(StatusTone::Err), ToastKind::Err);
        assert_eq!(tone_kind(StatusTone::Info), ToastKind::Info);
        assert_eq!(tone_kind(StatusTone::Unknown), ToastKind::Unknown);
    }

    /// statusR5Dom「IR-E-12：本地玩家未识别时…侧栏胶囊不再『运行正常』」：胶囊文案 `fmt('status.health.pending', {n: 1})`；
    /// 复数 `fmtPlural`、无 n 的 `t(key)` 两种写法。
    #[test]
    fn pill_text_follows_the_host_pill() {
        let tr = tr_with(&[
            ("status.health.pending", "{n} 项待处理"),
            ("status.health.errors", "{n} 项错误"),
            ("status.health.ok", "运行正常"),
        ]);
        let pill = |key: &str, n: Option<i64>, plural: bool| StatusPillVM {
            key: key.to_owned(),
            n,
            plural,
        };
        assert_eq!(
            pill_text(tr, &pill("status.health.pending", Some(1), false)),
            "1 项待处理"
        );
        assert_eq!(
            pill_text(tr, &pill("status.health.errors", Some(2), true)),
            "2 项错误"
        );
        assert_eq!(
            pill_text(tr, &pill("status.health.ok", None, false)),
            "运行正常"
        );
    }

    /// 首帧前保持隐藏骨架；首启未完成时胶囊让位给就绪进度（带档位 + `.hidden`）；完成后只在异常时露出档位。
    #[test]
    fn pill_yields_to_readiness_while_onboarding() {
        let frame = |onboarding: bool| SideFrame {
            kind: StatusHealthKind::Warn,
            pill: StatusPillVM::default(),
            onboarding,
            ready: 3,
            preview_done: false,
            overlay_preview: false,
        };
        assert_eq!(pill_classes(None), "health-pill hidden");
        assert_eq!(pill_classes(Some(&frame(true))), "health-pill warn hidden");
        assert_eq!(pill_classes(Some(&frame(false))), "health-pill warn");
        let ok = SideFrame {
            kind: StatusHealthKind::Ok,
            ..frame(false)
        };
        assert_eq!(
            pill_classes(Some(&ok)),
            "health-pill ok hidden",
            "正常时不出"
        );
    }

    /// 悬浮层小卡的状态句：关着优先，其次看是否跟着炉石窗口。
    #[test]
    fn overlay_state_follows_switch_then_window() {
        let f = |enabled: bool, following: bool| OverlayFrame {
            enabled,
            preview: false,
            locked: false,
            following,
        };
        assert_eq!(f(false, true).state_key(), "side.overlay.off");
        assert_eq!(f(true, true).state_key(), "side.overlay.following");
        assert_eq!(f(true, false).state_key(), "side.overlay.waiting");
    }
}
