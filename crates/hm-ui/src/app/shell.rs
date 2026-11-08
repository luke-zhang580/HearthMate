//! 主窗壳视图（M-00）：`#app`（侧栏 + 内容区：横幅栈 + 当前页）+ `#app` 之后的全局宿主节点
//! （卡牌大图 / toast / tooltip / 说明框 / 确认框）。页面组件按当前路由挂载，页内状态在各模块保留。
//!
//! 行为对照 `app.ts`：
//! - 导航：`activateTab`（切页收起悬停大图、`#content` 恢复该页位置、`.active` / `aria-current` 同步、点击后
//!   焦点落到新页 h1）、`syncNavVisibility`（普通 / 专家模式显隐；藏掉的正好是当前页时落回状态页；
//!   竞技场 / 卡组库被点名即就地露出，本会话保留）；
//! - 侧栏：版本号（`hs.appVersion`）、语言快捷切换（`set-lang`）、更新红点；
//! - 横幅栈：致命横幅（`get-state` 失败 = 初始化失败）、剪贴板卡组横幅（`clipboard-deck` →
//!   `import-deck`）、更新横幅（永久关闭写 `lastSeenVersion`）；
//! - 宿主推送：`focus-main` 深链、`overlay-notify` → toast（锁定条自带「解锁」）、
//!   `main-hidden-to-tray` → 一次性常驻提示；
//! - `<html lang>` 与 `document.title` 随语言。
//!
//! 侧栏健康胶囊 / 就绪进度、「关于」对话框、恢复通知 toast 随状态页（批 2，w2-ui-status）接上：胶囊与就绪进度由
//! `pages::status_page::sidebar_status` 渲染（读 `StatusVM.health` / `.onboarding`），版本号与更新横幅「查看」打开
//! `pages::status_page::open_about`。
//!
//! 剪贴板横幅导入同时写卡组页 `#import-msg`（`pages::deck::show_import_msg`，页外底账，回到卡组页照样看得到）。

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use hm_contract::ipc::events;
use hm_contract::types::{Lang, UiMode};
use leptos::prelude::*;
use serde_json::json;
use wasm_bindgen::prelude::*;

use super::{
    app_version_label, clipboard_preview, delegates, has_arena_context, nav_tab_shown,
    update_banner_version, AppCtx, Tab,
};
use crate::bridge;
use crate::bridge::document;
use crate::components::card_zoom::{hide_card_zoom, CardZoomHost};
use crate::feedback::{self, InfoHost, ModalHost, ToastHost, ToastKind, ToastOpts};
use crate::i18n::{I18n, Tr};
use crate::pages::arena::ArenaPage;
use crate::pages::deck::DeckPage;
use crate::pages::decklib::DeckLibPage;
use crate::pages::matches::MatchesPage;
use crate::skin;
use crate::state::{self, StateSignal};
use crate::value_de::Fields;

/// 导航显隐的输入：模式（整帧里只取这一位，Memo 挡住每帧的无关变化；首帧前为 `None`）+ 会话内只升不降的
/// 两面旗（TS `arenaTabSeen` / `decklibNamed`）。
#[derive(Clone, Copy)]
struct NavFlags {
    expert: Memo<Option<bool>>,
    arena_seen: RwSignal<bool>,
    decklib_named: RwSignal<bool>,
}

impl NavFlags {
    fn new(state: StateSignal) -> Self {
        Self {
            expert: Memo::new(move |_| {
                state.with(|s| s.as_ref().map(|s| s.settings.ui_mode == UiMode::Expert))
            }),
            arena_seen: RwSignal::new(false),
            decklib_named: RwSignal::new(false),
        }
    }

    /// 专家模式（首帧前按普通，同 TS `state ? uiMode !== 'expert' : true`）。
    fn expert(self) -> bool {
        self.expert.get() == Some(true)
    }

    /// 某页现在该不该出现在侧栏（订阅模式与两面旗）。首帧前六项全露（TS `syncNavVisibility` 在 `!state` 时不动
    /// DOM，index.html 静态六项全显；NEW-hmui-b1-06）。
    fn visible(self, tab: Tab) -> bool {
        nav_tab_shown(
            tab,
            self.expert.get(),
            self.arena_seen.get(),
            self.decklib_named.get(),
        )
    }
}

thread_local! {
    /// 页面组件卸载后仍保留各页滚动位置；深链在恢复位置后另行定位。
    static SCROLL_POSITIONS: RefCell<HashMap<Tab, i32>> = RefCell::new(HashMap::new());
    /// 下一次页签同步后把焦点落到新页 h1（只有导航点击要，UI-10）
    static FOCUS_ON_SYNC: Cell<bool> = const { Cell::new(false) };
    /// 下一次页签同步后要高亮的深链锚点
    static PENDING_ANCHOR: RefCell<Option<String>> = const { RefCell::new(None) };
    /// 深链高亮的收尾计时器（连点同一个深链时先清旧的，动画才会重放）
    static HIT_TIMER: RefCell<Option<(web_sys::Element, crate::timers::Timer)>> = const { RefCell::new(None) };
    /// 托盘提示本次运行只给一次
    static TRAY_HINT_SHOWN: Cell<bool> = const { Cell::new(false) };
}

/// 切页（导航点击 / 深链共用的入口）：先收起悬停大图和提示——原页卸载未必触发 mouseout，
/// 不能让浮层与提示观察器继续持有旧页面。
pub(crate) fn activate(ctx: AppCtx, tab: Tab) {
    hide_card_zoom();
    delegates::hide_tip();
    if let Some(content) = document().and_then(|d| d.get_element_by_id("content")) {
        SCROLL_POSITIONS.with_borrow_mut(|positions| {
            positions.insert(ctx.tab.get_untracked().page(), content.scroll_top());
        });
    }
    // 上一次深链在设置页临时露出的组到此为止（TS `activateTab` → `clearRevealedSettingFolds`；同页深链不重建设置页，
    // 不收回会越积越多）；本次深链要露的在 `sync_active_section` 的 rAF 里重新露
    crate::pages::settings::clear_revealed();
    ctx.tab.set(tab);
}

/// 深链（TS `ui/deepLink.ts` 的 `deepLink(tab, anchor)`）：切页（收起悬停大图），页签上屏后滚到锚点并高亮
/// 1.2 s（`sync_active_section` → `highlight_anchor`）。`anchor` 缺省时用该页的默认锚点（组卡器区块）。
///
/// 经 `crate::app::deep_link` 对页面开放（r10-gaps-b）：`pages::go_settings`（设置行深链）、「关于」的「反馈」
/// 都走这一个入口；同页再点也会重新高亮（页签信号每次 `set` 都通知）。
pub(crate) fn deep_link(ctx: AppCtx, tab: Tab, anchor: Option<String>) {
    let anchor = anchor.or_else(|| tab.anchor().map(str::to_owned));
    PENDING_ANCHOR.with_borrow_mut(|slot| *slot = anchor);
    activate(ctx, tab);
}

/// `el.scrollIntoView({ block, behavior })`（web-sys 的选项对象要额外特性，这里经 Reflect）。
fn scroll_into_view(el: &web_sys::Element, block: &str, smooth: bool) {
    let opts = js_sys::Object::new();
    let _b = js_sys::Reflect::set(
        &opts,
        &JsValue::from_str("block"),
        &JsValue::from_str(block),
    );
    if smooth {
        let _s = js_sys::Reflect::set(
            &opts,
            &JsValue::from_str("behavior"),
            &JsValue::from_str("smooth"),
        );
    }
    let opts: JsValue = opts.into();
    let args = js_sys::Array::new();
    args.push(&opts);
    let _scrolled = bridge::call_js_method(el.as_ref(), "scrollIntoView", &args);
}

/// 滚到锚点并高亮（TS `highlightAnchor`）：命中宿主取最近的 `.setting-row / .kv / .fold / .card`。
fn highlight_anchor(anchor: &str) {
    let Some(el) = document().and_then(|d| d.get_element_by_id(anchor)) else {
        return;
    };
    let hit = el
        .closest(".setting-row, .kv, .fold, .card")
        .ok()
        .flatten()
        .unwrap_or_else(|| el.clone());
    scroll_into_view(&el, "center", false);
    if let Some((_, handle)) = HIT_TIMER.with_borrow_mut(Option::take) {
        handle.clear();
    }
    let classes = hit.class_list();
    let _removed = classes.remove_1("deeplink-hit");
    // 读一次布局强制回流：连点同一个深链时动画能重放
    let _rect = hit.get_bounding_client_rect();
    let _added = classes.add_1("deeplink-hit");
    let target = hit.clone();
    if let Some(handle) = crate::timers::timeout(
        move || {
            HIT_TIMER.with_borrow_mut(|slot| *slot = None);
            let _removed = target.class_list().remove_1("deeplink-hit");
        },
        Duration::from_millis(1200),
    ) {
        HIT_TIMER.with_borrow_mut(|slot| *slot = Some((hit, handle)));
    }
}

/// 页签上屏后的同步（rAF 里跑：Leptos 的渲染副作用都在微任务里，rAF 时新页 DOM 已就位、尚未绘制）：
/// `.tab.active` 按 id 同步、恢复各页滚动位置、导航点击后焦点落到新页 h1、深链锚点高亮。
fn sync_active_section(tab: Tab) {
    let Some(doc) = document() else {
        return;
    };
    let want = tab.section_id();
    for nav in Tab::NAV {
        let id = nav.section_id();
        if let Some(section) = doc.get_element_by_id(id) {
            let _toggled = section.class_list().toggle_with_force("active", id == want);
        }
    }
    if let Some(content) = doc.get_element_by_id("content") {
        let top = SCROLL_POSITIONS
            .with_borrow(|positions| positions.get(&tab.page()).copied().unwrap_or(0));
        content.set_scroll_top(top);
    }
    if FOCUS_ON_SYNC.replace(false) {
        feedback::focus_active_heading();
    }
    if let Some(anchor) = PENDING_ANCHOR.with_borrow_mut(Option::take) {
        // 折在 <details> 里 / 普通模式整组收起的设置行先就地露出（TS `revealSettingAnchor`，批 3 设置页）
        crate::pages::settings::reveal_anchor(&anchor);
        highlight_anchor(&anchor);
    }
}

fn save_failed(dict: &I18n) -> String {
    dict.text_or("settings.saveFailed", "Failed to save setting")
}

/// 写一个设置键（TS `writeSetting`）：失败给 err toast（日志由 [`crate::pages::send_settings`] 落）。
fn write_setting(tr: Tr, key: &str, value: serde_json::Value) {
    let mut patch = serde_json::Map::new();
    patch.insert(key.to_owned(), value);
    let patch = serde_json::Value::Object(patch);
    leptos::task::spawn_local(async move {
        if !crate::pages::send_settings(&patch)
            .await
            .is_some_and(|r| r.ok)
        {
            feedback::toast(ToastKind::Err, save_failed(&tr.now()));
        }
    });
}

/// 悬浮层 notify 的 kind 收窄（IPC 来的是裸字符串；五态之外按 info）。
fn toast_kind(kind: &str) -> ToastKind {
    match kind {
        "ok" => ToastKind::Ok,
        "warn" => ToastKind::Warn,
        "err" => ToastKind::Err,
        "unknown" => ToastKind::Unknown,
        _ => ToastKind::Info,
    }
}

/// 关窗被拦成「藏进托盘」（IR2-G-13）：第一次给一条常驻提示（TS `maybeShowTrayHint`）。
fn maybe_show_tray_hint(ctx: AppCtx) {
    if TRAY_HINT_SHOWN.replace(true) {
        return;
    }
    const KEY: &str = "hm.trayHintShown";
    if bridge::storage_get(KEY).as_deref() == Some("1") {
        return;
    }
    // 存储不可用时按本次运行只提示一次
    let _stored = bridge::storage_set(KEY, "1");
    let dict = ctx.tr.now();
    let text = dict.format(
        "tray.hint.stillRunning",
        &[
            ("quit", dict.text("tray.quit").as_str()),
            ("setting", dict.text("settings.tray").as_str()),
        ],
    );
    let go: Rc<dyn Fn()> =
        Rc::new(move || deep_link(ctx, Tab::Settings, Some("set-tray".to_owned())));
    feedback::toast_opts(
        ToastKind::Info,
        text,
        Some((dict.text("act.goSettings"), go)),
        ToastOpts {
            sticky: true,
            duration_ms: 0,
        },
    );
}

/// 剪贴板卡组横幅的状态（TS `pendingClipboardCode` + 横幅文案）。
#[derive(Clone, Debug, PartialEq)]
struct ClipBanner {
    code: String,
    /// 导入失败时横幅就地改成失败原因
    error: Option<String>,
}

#[cfg_attr(test, derive(Debug, PartialEq, serde::Deserialize))]
struct FocusMainPayload {
    tab: String,
    #[cfg_attr(test, serde(default))]
    anchor: Option<String>,
}

fn focus_main_payload(v: &serde_json::Value) -> Result<FocusMainPayload, serde_json::Error> {
    let f = Fields::of(v, "FocusMainPayload")?;
    Ok(FocusMainPayload {
        tab: f.req("tab")?,
        anchor: f.opt("anchor")?,
    })
}

#[cfg_attr(test, derive(Debug, PartialEq, serde::Deserialize))]
struct OverlayNotifyPayload {
    kind: String,
    key: String,
}

fn overlay_notify_payload(
    v: &serde_json::Value,
) -> Result<OverlayNotifyPayload, serde_json::Error> {
    let f = Fields::of(v, "OverlayNotifyPayload")?;
    Ok(OverlayNotifyPayload {
        kind: f.req("kind")?,
        key: f.req("key")?,
    })
}

/// 主窗专属的宿主推送（只收发给本窗口的）。
fn bind_host_events(ctx: AppCtx, clip: RwSignal<Option<ClipBanner>>) {
    let results = [
        bridge::listen_event::<String>(events::CLIPBOARD_DECK, move |code| {
            clip.set(Some(ClipBanner { code, error: None }));
        }),
        // 悬浮层「更多设置…」深链（§6.1 工具 1 / §4.3）
        bridge::listen_event_with(events::FOCUS_MAIN, focus_main_payload, move |p| {
            let tab = Tab::from_key(&p.tab).unwrap_or(Tab::Status);
            deep_link(ctx, tab, p.anchor);
        }),
        // 悬浮层的次要提示统一落到主窗 toast（§6.1 工具 3）；锁定后工具条整体隐藏，锁定 toast 必须自带
        // 「解锁」（F2-02）
        bridge::listen_event_with(events::OVERLAY_NOTIFY, overlay_notify_payload, move |n| {
            let dict = ctx.tr.now();
            let kind = toast_kind(&n.kind);
            let text = dict.text(&n.key);
            if n.key == "tools.lockedToast" {
                let tr = ctx.tr;
                feedback::toast_with_action(
                    kind,
                    text,
                    dict.text("act.unlock"),
                    move || write_setting(tr, "clickThroughLocked", json!(false)),
                    0,
                );
            } else {
                feedback::toast(kind, text);
            }
        }),
        bridge::listen_raw(events::MAIN_HIDDEN_TO_TRAY, move |_| {
            maybe_show_tray_hint(ctx)
        }),
    ];
    for res in results {
        if let Err(err) = res {
            leptos::logging::warn!("[hm-ui] 订阅主窗事件失败：{err}");
        }
    }
}

/* ───────────────────────── 侧栏 ───────────────────────── */

fn nav_button(ctx: AppCtx, flags: NavFlags, tab: Tab) -> impl IntoView {
    let tr = ctx.tr;
    let active = move || ctx.tab.get().page() == tab;
    let hidden = move || !flags.visible(tab);
    let key = tab.nav_key();
    view! {
        <button
            type="button"
            class="nav-btn"
            class:active=active
            class:hidden=hidden
            data-tab=tab.key()
            aria-current=move || active().then_some("page")
            // 审阅 A09：主窗视口 <760 时侧栏收成图标轨（main.css），文案 span 视觉隐藏、仍是可访问名称；
            // 这时才出 tip（`data-tip-when-iconic`：文案可见时不出，同页头导出按钮 D2-22 / IR2-E-11）
            data-i18n-tip=key
            data-tip=tr.t(key)
            data-tip-when-iconic=""
            on:click=move |_| {
                FOCUS_ON_SYNC.set(true);
                activate(ctx, tab);
            }
        >
            <svg class="ic" aria-hidden="true">
                <use href=tab.icon()></use>
            </svg>
            <span data-i18n=key>{tr.t(key)}</span>
        </button>
    }
}

fn sidebar(
    ctx: AppCtx,
    flags: NavFlags,
    update_version: Memo<Option<String>>,
    banner_dismissed: RwSignal<bool>,
) -> impl IntoView {
    let tr = ctx.tr;
    // 首帧前 / 宿主没给版本号时保持 index.html 的静态文案
    let version = Memo::new(move |_| {
        ctx.state
            .with(|s| {
                s.as_ref()
                    .and_then(|s| s.hs.app_version.as_deref().map(app_version_label))
            })
            .unwrap_or_else(|| "v0.9.0".to_owned())
    });
    let update_label = move || {
        update_version
            .get()
            .map(|v| tr.fmt("status.updateAvailable", &[("v", v.as_str())]))
    };
    let on_dot = move |_| {
        if update_version.get_untracked().is_none() {
            return;
        }
        banner_dismissed.set(false);
        request_animation_frame(|| {
            let banner = document().and_then(|d| d.get_element_by_id("update-banner"));
            if let Some(banner) = banner {
                // TS `banner.focus({ preventScroll: true })`：聚焦不跳滚，滚动只交给下面那次平滑的 nearest
                // （LOG-r13 §6.3 P3；此前裸 `focus()` 先瞬跳一次再平滑滚）
                let _focused = feedback::focus_quietly(&banner);
                scroll_into_view(&banner, "nearest", true);
            }
        });
    };
    let on_lang = move |_| {
        let next = ctx
            .state
            .with_untracked(|s| toggled_lang(s.as_ref().map(|s| s.lang.as_str())));
        write_setting(tr, "lang", json!(next));
    };
    let nav = Tab::NAV
        .into_iter()
        .map(|tab| nav_button(ctx, flags, tab))
        .map(IntoAny::into_any)
        .collect_view();
    view! {
        <aside id="sidebar">
            <div id="logo">
                <div class="logo-gem">
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-deck"></use>
                    </svg>
                </div>
                <span data-i18n="app.title">{tr.t("app.title")}</span>
            </div>
            <nav>{nav}</nav>
            // 健康胶囊 / 就绪进度（批 2：读 StatusVM.health / .onboarding；首帧前保持隐藏骨架）
            {crate::pages::status_page::sidebar_status(ctx)}
            <div id="sidebar-footer">
                <span class="version-wrap">
                    // 点版本号打开「关于」（F2-14）
                    <button
                        type="button"
                        id="version"
                        data-i18n-tip="about.versionTip"
                        data-tip=tr.t("about.versionTip")
                        on:click=move |_| crate::pages::status_page::open_about(ctx)
                    >
                        {move || version.get()}
                    </button>
                    <button
                        type="button"
                        id="btn-update-dot"
                        class="update-dot"
                        class:hidden=move || update_version.with(Option::is_none)
                        aria-label=update_label
                        data-tip=update_label
                        title=update_label
                        on:click=on_dot
                    ></button>
                </span>
                <button
                    type="button"
                    id="btn-lang-quick"
                    class="btn icon xs"
                    data-i18n-aria="a11y.langSwitch"
                    data-i18n-tip="a11y.langSwitch"
                    aria-label=tr.t("a11y.langSwitch")
                    data-tip=tr.t("a11y.langSwitch")
                    on:click=on_lang
                >
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-globe"></use>
                    </svg>
                </button>
            </div>
        </aside>
    }
}

/* ───────────────────────── 横幅栈 ───────────────────────── */

/// 致命错误横幅（R-02）：静态节点，同 `index.html`。显隐、文案与「关闭」都由 [`crate::fatal`] 直接写 DOM
/// （同 TS `shared/fatal.ts` 管 `index.html` 的静态横幅）——panic 之后响应式系统已停，横幅不能靠信号驱动。
fn fatal_banner(tr: Tr) -> impl IntoView {
    view! {
        <div id="fatal-banner" class="fatal-banner hidden" role="alert">
            <span id="fatal-banner-text"></span>
            <button type="button" id="fatal-banner-dismiss" class="btn ghost">
                <svg class="ic" aria-hidden="true">
                    <use href="#i-close"></use>
                </svg>
                <span data-i18n="fatal.dismiss">{tr.t("fatal.dismiss")}</span>
            </button>
        </div>
    }
}

fn clipboard_banner(
    tr: Tr,
    clip: RwSignal<Option<ClipBanner>>,
    busy: RwSignal<bool>,
) -> impl IntoView {
    let text = move || {
        clip.with(|c| {
            c.as_ref().map(|c| match &c.error {
                Some(err) => err.clone(),
                None => tr.fmt(
                    "clipboard.banner",
                    &[("code", clipboard_preview(&c.code).as_str())],
                ),
            })
        })
        .unwrap_or_default()
    };
    let on_import = move |_| {
        let Some(code) = clip.with_untracked(|c| c.as_ref().map(|c| c.code.clone())) else {
            return;
        };
        busy.set(true);
        leptos::task::spawn_local(async move {
            // 与卡组页导入框同一套反馈（toast + 卡组页行内提示 `#import-msg`）；成功收横幅，失败横幅就地改成原因
            // （TS `#clipboard-import`）
            let res = crate::pages::deck::import_as_current(tr, code).await;
            busy.set(false);
            match res {
                Ok(()) => clip.set(None),
                Err(failure) => clip.update(|c| {
                    if let Some(c) = c {
                        c.error = Some(failure);
                    }
                }),
            }
        });
    };
    view! {
        <div
            id="clipboard-banner"
            class="clipboard-banner"
            class:hidden=move || clip.with(Option::is_none)
            role="status"
        >
            <span id="clipboard-banner-text">{text}</span>
            <div class="clipboard-banner-actions">
                <button
                    type="button"
                    id="clipboard-import"
                    class="btn primary"
                    disabled=move || busy.get()
                    on:click=on_import
                >
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-download"></use>
                    </svg>
                    <span data-i18n="clipboard.import">{tr.t("clipboard.import")}</span>
                </button>
                <button
                    type="button"
                    id="clipboard-dismiss"
                    class="btn ghost"
                    on:click=move |_| clip.set(None)
                >
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-close"></use>
                    </svg>
                    <span data-i18n="clipboard.dismiss">{tr.t("clipboard.dismiss")}</span>
                </button>
            </div>
        </div>
    }
}

fn update_banner(
    tr: Tr,
    update_version: Memo<Option<String>>,
    dismissed: RwSignal<bool>,
) -> impl IntoView {
    let ctx = super::use_app();
    let hidden = move || update_version.with(Option::is_none) || dismissed.get();
    let text = move || {
        update_version
            .get()
            .map(|v| tr.fmt("status.updateAvailable", &[("v", v.as_str())]))
            .unwrap_or_default()
    };
    // 永久关闭：写 lastSeenVersion；先就地收起，不等设置回推
    let on_dismiss = move |_| {
        dismissed.set(true);
        if let Some(version) = update_version.get_untracked() {
            write_setting(tr, "lastSeenVersion", json!(version));
        }
    };
    view! {
        <div
            id="update-banner"
            class="banner info"
            class:hidden=hidden
            role="status"
            tabindex="-1"
        >
            <svg class="ic" aria-hidden="true">
                <use href="#i-info-f"></use>
            </svg>
            <span class="txt" id="update-banner-text">{text}</span>
            // 打开的是应用内「关于」（IR-E-19）
            <button
                type="button"
                id="btn-update-view"
                class="btn secondary"
                on:click=move |_| crate::pages::status_page::open_about(ctx)
            >
                <svg class="ic" aria-hidden="true">
                    <use href="#i-info"></use>
                </svg>
                <span data-i18n="banner.updateView">{tr.t("banner.updateView")}</span>
            </button>
            <button
                type="button"
                id="btn-update-dismiss"
                class="btn ghost icon"
                data-i18n-aria="a11y.updateDismiss"
                data-i18n-tip="a11y.updateDismiss"
                aria-label=tr.t("a11y.updateDismiss")
                data-tip=tr.t("a11y.updateDismiss")
                on:click=on_dismiss
            >
                <svg class="ic" aria-hidden="true">
                    <use href="#i-close"></use>
                </svg>
            </button>
        </div>
    }
}

/* ───────────────────────── 根组件 ───────────────────────── */

/// 主窗根组件（`?page=main` / Tauri 窗口 label `main`）。`has_host` = 有 `window.__TAURI__`；
/// `sample_lang` = 无宿主时读哪份字典。
#[component]
pub fn MainApp(has_host: bool, sample_lang: String) -> impl IntoView {
    // 首帧前用启动字典：壳上常驻几处写 index.html 的静态英文，其余空着，不闪原始键名（NEW-hmui-b1-06）
    let tr = Tr::boot();
    let state: StateSignal = RwSignal::new(None);
    let tab = RwSignal::new(Tab::Status);
    let ctx = AppCtx { state, tr, tab };
    provide_context(ctx);
    let flags = NavFlags::new(state);
    let clip = RwSignal::new(None::<ClipBanner>);
    let clip_busy = RwSignal::new(false);
    let banner_dismissed = RwSignal::new(false);

    // 读 state 之前先铺上次生效的 token，避免换肤后重启闪一帧旧色（§11-15）
    skin::prime_from_cache();
    skin::install(state, tr);
    delegates::install();
    // 致命兜底的文案随字典（panic 路径不读信号，只读这份抄本）
    Effect::new(move |_| crate::fatal::remember_dict(tr.tracked()));
    state::start_frames(state, tr, has_host, &sample_lang, move |err| {
        crate::fatal::remember_dict(tr.now());
        crate::fatal::show_fatal(crate::fatal::FatalKind::Init, &err);
    });
    if has_host {
        bind_host_events(ctx, clip);
        // 备份占用超限：见到首帧后每个会话自动查一次（用户 10-11 裁定）
        super::backups::install(ctx);
    }
    // C8：宿主报本次运行又有对局没存上（`hs.lostMatches` 涨了）：弹 warn toast，页面首帧只记基线
    super::lost_matches::install(ctx);
    // 备份占用弹窗记下上下文（框在第一次打开时命令式建，不进壳的视图，体积）
    super::backups::host(ctx);

    let update_version = Memo::new(move |_| {
        state.with(|s| {
            s.as_ref().and_then(|s| {
                update_banner_version(
                    s.hs.update_available.as_deref(),
                    &s.settings.last_seen_version,
                )
                .map(str::to_owned)
            })
        })
    });

    // 竞技场上下文一经出现就留到本次会话结束（只在普通模式下看，同 TS navTabVisible）
    Effect::new(move |_| {
        if flags.arena_seen.get_untracked() || flags.expert() {
            return;
        }
        if state.with(|s| s.as_ref().is_some_and(|s| has_arena_context(s))) {
            flags.arena_seen.set(true);
        }
    });

    // 页签落在不可见的页上：刚切过去的（深链 / 页面点名）就地露出；模式变了把当前页藏掉的落回状态页
    Effect::new(move |prev: Option<Tab>| {
        let current = tab.get();
        if flags.visible(current) {
            return current;
        }
        let just_switched = prev != Some(current);
        match current.page() {
            Tab::Arena if just_switched => flags.arena_seen.set(true),
            Tab::DeckLib if just_switched => flags.decklib_named.set(true),
            _ => activate(ctx, Tab::Status),
        }
        current
    });

    // 页签变了（含同页再点）：上屏后同步 `.active`、滚动、焦点、深链锚点
    Effect::new(move |_| {
        let current = tab.get();
        request_animation_frame(move || sync_active_section(current));
    });

    // `<html lang>` 与窗口标题随语言（TS applyI18n）
    let lang = Memo::new(move |_| state.with(|s| s.as_ref().map(|s| s.lang.clone())));
    Effect::new(move |_| {
        let Some(lang) = lang.get() else {
            return;
        };
        let title = tr.get("app.title");
        if let Some(doc) = document() {
            if let Some(root) = doc.document_element() {
                let _set = root.set_attribute("lang", &lang);
            }
            doc.set_title(&title);
        }
    });

    // 只在页本体变了时重建（同页再点 / 组卡器 ↔ 卡组库不重建）。
    // 各页在组件体内擦除视图类型，路由不再展开整页的泛型构造与清理代码。
    let page = Memo::new(move |_| tab.get().page());
    let route = move || match page.get() {
        Tab::Status => view! { <crate::pages::status_page::StatusPage/> }.into_any(),
        Tab::Deck => view! { <DeckPage/> }.into_any(),
        Tab::Arena => view! { <ArenaPage/> }.into_any(),
        // `page()` 已把组卡器映射成卡组库，这里写全只为不留 `_ =>` 兜底（新增页签忘了接页面会编不过）
        Tab::DeckLib | Tab::Builder => view! { <DeckLibPage/> }.into_any(),
        Tab::Matches => view! { <MatchesPage/> }.into_any(),
        Tab::Settings => view! { <crate::pages::settings::SettingsPage/> }.into_any(),
    };

    view! {
        <div id="app">
            {sidebar(ctx, flags, update_version, banner_dismissed)}
            <main id="content">
                <div id="banner-stack">
                    {fatal_banner(tr)}
                    {clipboard_banner(tr, clip, clip_busy)}
                    {update_banner(tr, update_version, banner_dismissed)}
                </div>
                {route}
            </main>
        </div>
        <CardZoomHost/>
        <ToastHost tr=tr/>
        <div id="hm-tip" class="tip" role="tooltip" hidden></div>
        <InfoHost tr=tr/>
        <ModalHost tr=tr/>
    }
}

/// 侧栏语言按钮切到的语言（`current` 是帧里的界面语言，首帧前没有）：英文切中文，其余切英文。
fn toggled_lang(current: Option<&str>) -> &'static str {
    match current.map_or(Lang::ZhCn, Lang::from_tag) {
        Lang::EnUs => Lang::ZhCn,
        Lang::ZhCn => Lang::EnUs,
    }
    .tag()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::check_tree_with;

    #[test]
    fn lang_button_toggles_between_the_two_languages() {
        assert_eq!(toggled_lang(Some("en-US")), "zh-CN");
        assert_eq!(toggled_lang(Some("zh-CN")), "en-US");
        assert_eq!(toggled_lang(None), "en-US", "首帧前");
        assert_eq!(toggled_lang(Some("")), "en-US");
        assert_eq!(toggled_lang(Some("EN-US")), "zh-CN");
    }

    /// 两种主窗推送的载荷：逐键删、换类型、加未知键与 derive（`listen_event` 原来的解码路径）同成败、同值。
    #[test]
    fn host_event_payloads_decode_like_the_derive() {
        check_tree_with(
            json!({"tab":"settings","anchor":"set-hspath"}),
            focus_main_payload,
        );
        check_tree_with(json!({"tab":"status","anchor":null}), focus_main_payload);
        check_tree_with(json!({"tab":"status"}), focus_main_payload);
        check_tree_with(
            json!({"kind":"warn","key":"tools.lockedToast"}),
            overlay_notify_payload,
        );
    }
}
