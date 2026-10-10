//! 侧栏健康胶囊 / 就绪进度（TS `app.ts` 的 `syncSidebarHealth`）+ 状态页的全局钩子。
//!
//! TS 的 `renderStatus` 不论当前在哪一页每帧都跑（侧栏胶囊、首启进度落盘、恢复通知 toast 都由它带出）；
//! WASM 主窗只挂当前页，所以这些「不看页签」的部分挂在常驻的侧栏上：
//! - 胶囊读 `StatusVM.health`（档位 + `pill` 文案，宿主与整页同一份判定）；首启未完成时让位给 `.readiness`；
//! - 就绪进度读 `OnboardingVM.ready`（加上第 4 步「开过又关掉预览」的会话记忆，`pages::onboarding::session_ready`，
//!   与结论条「就绪 n / 5」同一口径）；
//! - 首启的会话记忆与折叠计时器（[`crate::pages::onboarding::install_session`]）；
//! - 「从备份恢复」结论 toast：按 `restoreToast.id` 去重（内存 + `sessionStorage`，主窗重载也不重复弹，B4-08）；
//! - 旧版（Electron）加密凭据的一次性提示（外审 M7，`localStorage` 记已提示，跨启动只弹一次）。

use std::cell::Cell;
use std::rc::Rc;

use hm_contract::types::{SecretIssueKind, StatusHealthKind, StatusPillVM, StatusTone};
use js_sys::{Array, Reflect};
use leptos::prelude::*;
use wasm_bindgen::JsValue;

use super::model::{health_icon, health_str, readiness_width};
use crate::app::{AppCtx, Tab};
use crate::bridge;
use crate::components::card_zoom::hide_card_zoom;
use crate::feedback::{toast_opts, ToastKind, ToastOpts};
use crate::i18n::Tr;
use crate::pages::{go_settings, lang_or_default, onboarding};
use crate::ui_text;

thread_local! {
    /// 已提示过的恢复结论（按 id；TS `restoreNoticeShownTs`）
    static RESTORE_SHOWN: Cell<Option<i64>> = const { Cell::new(None) };
    /// 本窗口已弹过旧版凭据提示（存储不可用时按本次运行只弹一次）
    static LEGACY_SECRET_SHOWN: Cell<bool> = const { Cell::new(false) };
}

/// `localStorage` 里记「旧版加密凭据已提示过」（外审 M7）：跨启动只弹一次。
const LEGACY_SECRET_NOTICE_KEY: &str = "hm.legacySecretNoticeShown";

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

/// 旧版加密凭据提示要深链到哪一行（外审 M7）：Electron 版 safeStorage 加密的 OBS 密码 / Twitch 令牌本实现解不开，
/// 用户裁定 C12 不迁移、请用户重填。OBS 优先；两项都不是旧版密文时 `None`。`HsVM.*_secret_issue` 已按集成开关下发
/// （whenEnabled，IR-D-06）：没开的集成不打扰。
fn legacy_secret_row(
    obs: Option<SecretIssueKind>,
    twitch: Option<SecretIssueKind>,
) -> Option<&'static str> {
    let legacy = Some(SecretIssueKind::ElectronCiphertext);
    if obs == legacy {
        Some("set-obs-password")
    } else if twitch == legacy {
        Some("set-twitch-oauth")
    } else {
        None
    }
}

/// 首次检测到旧版加密凭据时主动弹一次常驻提示，带「去设置」深链到要重填的那一行（外审 M7；写法同壳的
/// `maybe_show_tray_hint`）。已提示记进 `localStorage`，之后的启动不再弹；状态页对应行仍是 Err 并带深链。
fn install_legacy_secret_notice(ctx: AppCtx) {
    let row = Memo::new(move |_| {
        ctx.state.with(|s| {
            s.as_deref()
                .and_then(|s| legacy_secret_row(s.hs.obs_secret_issue, s.hs.twitch_secret_issue))
        })
    });
    Effect::new(move |_| {
        let Some(row) = row.get() else {
            return;
        };
        if LEGACY_SECRET_SHOWN.replace(true)
            || bridge::storage_get(LEGACY_SECRET_NOTICE_KEY).as_deref() == Some("1")
        {
            return;
        }
        // 存储不可用：只按内存记一次
        let _stored = bridge::storage_set(LEGACY_SECRET_NOTICE_KEY, "1");
        let dict = ctx.tr.now();
        let go: Rc<dyn Fn()> = Rc::new(move || go_settings(ctx, row));
        toast_opts(
            ToastKind::Warn,
            dict.text("status.legacySecretNotice"),
            Some((dict.text("act.goSettings"), go)),
            ToastOpts {
                sticky: true,
                duration_ms: 0,
            },
        );
    });
}

/// 胶囊文案（`StatusPillVM`：`plural` → `fmtPlural(key, n)`；有 `n` → `fmt(key, {n})`；否则 `t(key)`）。
fn pill_text(tr: Tr, pill: &StatusPillVM) -> String {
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

/// 胶囊的类：首帧前保持 index.html 的隐藏骨架；首启未完成时让位给就绪进度（仍带档位、`.hidden`）。
fn pill_classes(f: Option<&SideFrame>) -> String {
    match f {
        None => "health-pill hidden".to_owned(),
        Some(f) if f.onboarding => format!("health-pill {} hidden", health_str(f.kind)),
        Some(f) => format!("health-pill {}", health_str(f.kind)),
    }
}

/// `#health-pill` + `.readiness`（壳在侧栏导航之后放置；DOM 同 index.html）。
pub(crate) fn sidebar_status(ctx: AppCtx) -> impl IntoView {
    let tr = ctx.tr;
    onboarding::install_session(ctx);
    install_restore_toast(ctx);
    install_legacy_secret_notice(ctx);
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
                hide_card_zoom();
                ctx.tab.set(Tab::Status);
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
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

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

    /// 外审 M7：只有旧版（Electron）密文的凭据才主动提示，OBS 优先、深链到要重填的那一行；缺失 / 后端错误
    /// 不在这条提示里（状态页各有各的行）。文案两语都要说明「无法迁移、需重填」（C12）。
    #[test]
    fn legacy_secret_notice_targets_the_row_to_refill() {
        let legacy = Some(SecretIssueKind::ElectronCiphertext);
        assert_eq!(legacy_secret_row(legacy, legacy), Some("set-obs-password"));
        assert_eq!(legacy_secret_row(None, legacy), Some("set-twitch-oauth"));
        assert_eq!(
            legacy_secret_row(Some(SecretIssueKind::Missing), legacy),
            Some("set-twitch-oauth")
        );
        assert_eq!(
            legacy_secret_row(
                Some(SecretIssueKind::BackendError),
                Some(SecretIssueKind::Missing)
            ),
            None
        );
        assert_eq!(legacy_secret_row(None, None), None);
        for (locale, words) in [
            (
                include_str!("../../../../../locales/zh-CN.json"),
                ["无法迁移", "重新填写"],
            ),
            (
                include_str!("../../../../../locales/en-US.json"),
                ["can't be migrated", "re-enter"],
            ),
        ] {
            let line = locale
                .lines()
                .find(|l| l.contains(r#""status.legacySecretNotice":"#))
                .expect("缺 status.legacySecretNotice");
            for w in words {
                assert!(line.contains(w), "提示没说「{w}」：{line}");
            }
        }
    }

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

    /// 恢复结论的色档 → toast 六态（unknown 不再落 info）。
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

    /// 首帧前保持隐藏骨架；首启未完成时胶囊让位给就绪进度（带档位 + `.hidden`）；完成后露出档位。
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
    }
}
