//! O-07a 面板工具条（TS `overlay.ts` 1025–1588 的 §6.1 工具条：`bindPanelTools` / `onToolClick` /
//! `showToolTipOnce` / `closeToolPops` / `switchToNextDeck` / `loadDeckLib`，1903–1930 的 `flashPanelTools` /
//! `bindLockBadges`，423–430 的 `collapseFloatingPops`，1012–1023 的教练提示上报，852–871 的卡组库探测）。
//!
//! DOM 与 `overlay.html` 一致，分两处插：
//! - [`PanelTools`]：`.panel-sub-row` 末尾的 `.panel-tools`（卡组面板 5 枚：卡组 / 调整 / 区块 / 锁定 / 图例，
//!   对手 / 战棋面板 4 枚）；按钮的 `data-tip` / `title` 与 TS `setTip` 同（独立窗的锁定按钮藏起、说明换成
//!   「回到叠加层」）；点击走容器委托按 `data-tool` 分派（体积规约 W-2），按下不冒泡到标题栏（标题栏是拖拽把手）。
//! - [`PanelToolPops`]：紧跟 `.panel-header` 的两个兄弟节点 `.tools-pop#<p>-tools-pop`（内容见 `tools_pop.rs`）与
//!   `.tip-once#<p>-tool-tip`（一次性提示行）。
//!
//! 同一时刻至多一个弹层开着（`OverlayUi.tool_pop`）；弹层收起只加 `hidden`、不清内容，再开才重画（同 TS）。
//! 全局委托（[`install_tool_delegates`]）：面板外按下收起弹层与图例、`.panel .lock-badge` 点击解锁、
//! `#hm-tip` 委托、教练提示上报。
//!
//! 与 TS 的差异：一次性提示行 TS 只有一只计时器，两块面板先后出提示时前一块的提示永远不收；这里同一只计时器，
//! 出新提示时前一块随之收起（规约 §5.6「同一用途只有一个定时器」）。

use std::cell::Cell;
use std::time::Duration;

use hm_contract::types::SavedDeck;
use leptos::prelude::*;
use serde_json::{Map, Value};
use wasm_bindgen::JsCast;

use super::ctx::{use_overlay, OverlayCtx, PanelName, ToolKind};
use super::{host, legend, tip, tools_pop};
use crate::i18n::Tr;

/// 解锁后工具条亮出来的时长（TS `flashPanelTools(ms = 2600)`）。
const FLASH_MS: u64 = 2600;
/// 提示停留按字数放宽：每字 60 ms（TS `shared/format.ts` `READING_MS_PER_CHAR`）。
const READING_MS_PER_CHAR: u64 = 60;
/// 教练提示最多出现的次数（TS `coachVisible`：`< 3`）。
const COACH_HINT_MAX: i64 = 3;

/* ───────────────────────── 工具按钮表（overlay.html 2190–2245 / 2297–2339 / 2428–2470） ───────────────────────── */

/// 一枚工具按钮：`data-tool`、读屏名 / 说明键（`tools.<kind>`）、图标。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ToolDef {
    kind: &'static str,
    key: &'static str,
    href: &'static str,
}

const T_DECK: ToolDef = ToolDef {
    kind: "deck",
    key: "tools.deck",
    href: "#i-library",
};
const T_ADJUST: ToolDef = ToolDef {
    kind: "adjust",
    key: "tools.adjust",
    href: "#i-sliders",
};
const T_BLOCKS: ToolDef = ToolDef {
    kind: "blocks",
    key: "tools.blocks",
    href: "#i-layers",
};
const T_LOCK: ToolDef = ToolDef {
    kind: "lock",
    key: "tools.lock",
    href: "#i-lock",
};
const T_LEGEND: ToolDef = ToolDef {
    kind: "legend",
    key: "tools.legend",
    href: "#i-question",
};

/// 卡组面板多一枚「切换卡组」（§6.1 槽②，排第一）。
const DECK_TOOLS: [ToolDef; 5] = [T_DECK, T_ADJUST, T_BLOCKS, T_LOCK, T_LEGEND];
const PANEL_TOOLS: [ToolDef; 4] = [T_ADJUST, T_BLOCKS, T_LOCK, T_LEGEND];

fn tool_defs(panel: PanelName) -> &'static [ToolDef] {
    if panel == PanelName::Deck {
        &DECK_TOOLS
    } else {
        &PANEL_TOOLS
    }
}

/// 工具弹层宿主 id（`overlay.html` 的 `#deck-tools-pop` 等）。
const fn pop_id(panel: PanelName) -> &'static str {
    match panel {
        PanelName::Deck => "deck-tools-pop",
        PanelName::Opp => "opp-tools-pop",
        PanelName::Bg => "bg-tools-pop",
        PanelName::Arena => "arena-tools-pop",
    }
}

/// 一次性提示行 id（`#deck-tool-tip` 等）。
const fn tip_once_id(panel: PanelName) -> &'static str {
    match panel {
        PanelName::Deck => "deck-tool-tip",
        PanelName::Opp => "opp-tool-tip",
        PanelName::Bg => "bg-tool-tip",
        PanelName::Arena => "arena-tool-tip",
    }
}

/// 停留时长按字数放宽（TS `readingMs`）：≥ 字数（码点）× 60 ms，且不短于 `min_ms`。
fn reading_ms(text: &str, min_ms: u64) -> u64 {
    let chars = u64::try_from(text.chars().count()).unwrap_or(u64::MAX);
    min_ms.max(chars.saturating_mul(READING_MS_PER_CHAR))
}

/// 「下一套」的失败回包 → 一次性提示键（TS `switchToNextDeck`，NEW-ui-css-05）：只认 `empty` / `noOther`，
/// 引擎错误码 / `forbidden` 各有自己的报错口径，这里不重复报。
fn next_deck_error_key(error: Option<&str>) -> Option<&'static str> {
    match error {
        Some("empty") => Some("tools.deckLibEmpty"),
        Some("noOther") => Some("tools.deckNextNoOther"),
        _ => None,
    }
}

/* ───────────────────────── 模块状态 ───────────────────────── */

/// 一次性提示行（TS `showToolTipOnce`）：各面板最后一次的文案（收起后保留，同 TS 只改显隐）+ 当前亮着哪块。
#[derive(Clone, Debug, Default, PartialEq)]
struct TipOnce {
    text: [String; 4],
    shown: Option<PanelName>,
}

thread_local! {
    /// 窗口上下文（壳 `provide_context` 的同一份，`Copy`）：给宿主事件回调（热键 / 锁定翻转）里调用的
    /// [`collapse_floating_pops`] 等用——那些回调没有响应式 Owner，取不到 context
    static CTX: Cell<Option<OverlayCtx>> = const { Cell::new(None) };
    /// 解锁热键后工具条亮几秒（`.panel-tools.show`）
    static FLASH: ArcRwSignal<bool> = ArcRwSignal::new(false);
    static FLASH_TIMER: Cell<Option<crate::timers::Timer>> = const { Cell::new(None) };
    static TIP_ONCE: ArcRwSignal<TipOnce> = ArcRwSignal::new(TipOnce::default());
    static TIP_ONCE_TIMER: Cell<Option<crate::timers::Timer>> = const { Cell::new(None) };
    /// 「锁定前提示一次」：本会话第一次点锁只出提示行（§6.1 ③）
    static LOCK_HINT_SHOWN: Cell<bool> = const { Cell::new(false) };
    /// 卡组库缓存（TS `deckLibCache`）：切换卡组弹层与无卡组卡的教练行共用；`None` = 还没拉过
    static DECK_LIB: ArcRwSignal<Option<Vec<SavedDeck>>> = ArcRwSignal::new(None);
    /// 后台探测在途（TS `deckLibProbe`）
    static DECK_LIB_PROBE: Cell<bool> = const { Cell::new(false) };
    /// 教练提示的会话内计数（TS `sessionHintsSeen`），见 [`report_coach_hint_if_shown`]
    static SESSION_HINTS: ArcRwSignal<i64> = ArcRwSignal::new(0);
    /// 本轮等待态已上报过（TS `hintReportedThisEpisode`）
    static COACH_REPORTED: Cell<bool> = const { Cell::new(false) };
    /// 全局委托已装（[`install_tool_delegates`] 幂等）
    static DELEGATES: Cell<bool> = const { Cell::new(false) };
}

fn remember(ctx: OverlayCtx) {
    CTX.set(Some(ctx));
}

fn flash_signal() -> ArcRwSignal<bool> {
    FLASH.with(Clone::clone)
}

fn tip_once_signal() -> ArcRwSignal<TipOnce> {
    TIP_ONCE.with(Clone::clone)
}

fn deck_lib() -> ArcRwSignal<Option<Vec<SavedDeck>>> {
    DECK_LIB.with(Clone::clone)
}

fn session_hints() -> ArcRwSignal<i64> {
    SESSION_HINTS.with(Clone::clone)
}

fn document() -> Option<web_sys::Document> {
    web_sys::window().and_then(|w| w.document())
}

/// 事件目标里的 `Element`（TS `e.target instanceof Element ? e.target : null`）。
fn target_element(target: Option<web_sys::EventTarget>) -> Option<web_sys::Element> {
    target?.dyn_into::<web_sys::Element>().ok()
}

fn closest(el: &web_sys::Element, selector: &str) -> Option<web_sys::Element> {
    el.closest(selector).ok().flatten()
}

/* ───────────────────────── 共用小件（tools_pop / legend 也用） ───────────────────────── */

/// 写一项设置、不等回包（TS `void api.setSetting({ key: value })`；悬浮层写白名单由 `host` 过滤）。
pub(super) fn set_setting_one(key: &str, value: Value) {
    let mut patch = Map::new();
    patch.insert(key.to_owned(), value);
    host::set_setting_detached(patch);
}

/// 收起全部工具弹层（TS `closeToolPops()`）。
pub(super) fn close_tool_pops(ctx: OverlayCtx) {
    if ctx.ui.tool_pop.get_untracked().is_some() {
        ctx.ui.tool_pop.set(None);
    }
}

/// 拉卡组库并刷新缓存（TS `loadDeckLib`）：通道失败当空库（按钮给「卡组库为空」而不是静默什么都不做）。
pub(super) async fn load_deck_lib() -> Vec<SavedDeck> {
    let decks = match host::deck_lib_list().await {
        Ok(decks) => decks,
        Err(err) => {
            crate::bridge::report_error("deck-lib-list", &err);
            Vec::new()
        }
    };
    deck_lib().set(Some(decks.clone()));
    decks
}

/// 出一行一次性提示（TS `showToolTipOnce`），`ms` 后收起。
pub(super) fn show_tip_once(panel: PanelName, text: String, ms: u64) {
    tip_once_signal().update(|t| {
        t.text[panel as usize] = text;
        t.shown = Some(panel);
    });
    if let Some(handle) = TIP_ONCE_TIMER.take() {
        handle.clear();
    }
    let armed = crate::timers::timeout(
        || {
            TIP_ONCE_TIMER.set(None);
            tip_once_signal().update(|t| t.shown = None);
        },
        Duration::from_millis(ms),
    );
    match armed {
        Ok(handle) => TIP_ONCE_TIMER.set(Some(handle)),
        Err(err) => leptos::logging::warn!("[hm-ui] overlay 提示计时失败：{err:?}"),
    }
}

/// 切到卡组库的下一套（TS `switchToNextDeck`）：定位与导入都在宿主 `deck-lib-next`（与「下一套卡组」热键同一个
/// 函数，IR2-C-06）；`empty` / `noOther` 两种失败各给一行一次性提示（NEW-ui-css-05）。失败不做局部回滚：
/// state 回推是唯一事实来源。
pub(super) fn switch_to_next_deck(tr: Tr, panel: PanelName) {
    leptos::task::spawn_local(async move {
        match host::deck_lib_next().await {
            Ok(res) if !res.ok => {
                if let Some(key) = next_deck_error_key(res.error.as_deref()) {
                    let msg = tr.now().text(key);
                    let ms = reading_ms(&msg, 1600);
                    show_tip_once(panel, msg, ms);
                }
            }
            Ok(_) => {}
            // 通道失败没有 state 回推：界面静默（面板仍显示原卡组），只落日志
            Err(err) => crate::bridge::report_error("deck-lib-next", &err),
        }
    });
}

/// 换上卡组库里点名的那一套（TS `applyDeck`）：失败静默（面板仍显示原卡组，不会「显示换了实际没换」）。
pub(super) fn apply_deck(code: String) {
    leptos::task::spawn_local(async move {
        if let Err(err) = host::import_deck(code).await {
            crate::bridge::report_error("import-deck", &err);
        }
    });
}

/* ───────────────────────── 对外接口（别的包调用） ───────────────────────── */

/// 锁定 / 锁定热键 / Alt 窥视外的统一收起（TS `collapseFloatingPops`，IR-F-06）：工具弹层、图例、卡牌大图
/// （含钉住的）、自绘说明。壳在「锁上」那一帧与 toggle-lock 热键（锁定方向）时调；解锁不收。
pub(crate) fn collapse_floating_pops() {
    if let Some(ctx) = CTX.get() {
        close_tool_pops(ctx);
    }
    legend::hide_legend();
    crate::components::card_zoom::hide_card_zoom();
    tip::hide_tip();
}

/// 解锁后把工具条亮出来几秒（TS `flashPanelTools`，O5）：工具条平时靠 `.panel:hover` 现形，用户手在键盘上时
/// 指针可能根本不在面板上。壳在 toggle-lock 热键（解锁方向）时调。
pub(crate) fn flash_panel_tools() {
    flash_signal().set(true);
    if let Some(handle) = FLASH_TIMER.take() {
        handle.clear();
    }
    let armed = crate::timers::timeout(
        || {
            FLASH_TIMER.set(None);
            flash_signal().set(false);
        },
        Duration::from_millis(FLASH_MS),
    );
    match armed {
        Ok(handle) => FLASH_TIMER.set(Some(handle)),
        Err(err) => leptos::logging::warn!("[hm-ui] overlay 工具条计时失败：{err:?}"),
    }
}

/// 卡组库里有没有存货（TS `deckLibHasDecks`，IR2-G-26）：订阅缓存；还没拉过时后台拉一次，回来后订阅方重画
/// （w4-deck 无卡组卡的教练行：有存货就指向工具条「卡组」）。工具条「卡组」弹层重新拉库也会刷新它。
pub(crate) fn deck_lib_has_decks() -> bool {
    let has = deck_lib().with(|lib| lib.as_ref().map(|decks| !decks.is_empty()));
    if has.is_none() && !DECK_LIB_PROBE.replace(true) {
        leptos::task::spawn_local(async {
            load_deck_lib().await;
            DECK_LIB_PROBE.set(false);
        });
    }
    has.unwrap_or(false)
}

/// 教练提示还该不该出（TS `coachVisible`）：`max(宿主落盘计数, 会话内计数) < 3`；订阅会话内计数。
/// `hints_seen` = `settings.overlayHintsSeen`。
pub(crate) fn coach_visible(hints_seen: i64) -> bool {
    hints_seen.max(session_hints().get()) < COACH_HINT_MAX
}

/* ───────────────────────── 点击分派（TS onToolClick） ───────────────────────── */

fn on_tool_click(ctx: OverlayCtx, panel: PanelName, kind: &str, btn: &web_sys::Element) {
    if kind == "legend" {
        close_tool_pops(ctx);
        // 再点一次收起（IR2-F-07：图例按钮是开关）
        if let Some(anchor) = btn.dyn_ref::<web_sys::HtmlElement>() {
            legend::toggle_legend(ctx.tr, anchor);
        }
        return;
    }
    legend::hide_legend();
    match kind {
        "lock" => {
            close_tool_pops(ctx);
            lock_click(ctx, panel);
        }
        "deck" => toggle_pop(ctx, panel, ToolKind::Deck),
        "adjust" => toggle_pop(ctx, panel, ToolKind::Adjust),
        "blocks" => toggle_pop(ctx, panel, ToolKind::Blocks),
        _ => {}
    }
}

/// 锁定按钮（§6.1 ③）：本会话第一次只出提示行，再点才锁并通知主窗。停留按字数放宽（IR2-G-20 / NEW-overlay-01）。
fn lock_click(ctx: OverlayCtx, panel: PanelName) {
    let i18n = ctx.tr.now();
    if !LOCK_HINT_SHOWN.replace(true) {
        let hint = i18n.text("tools.lockHint");
        let ms = reading_ms(&hint, 2600);
        show_tip_once(panel, hint, ms);
        return;
    }
    set_setting_one("clickThroughLocked", Value::Bool(true));
    let locked = i18n.text("tools.lockedToast");
    let ms = reading_ms(&locked, 1600);
    show_tip_once(panel, locked, ms);
    // 用户此刻在游戏里，主窗在后台：主窗 toast 作次要反馈（主窗不在时宿主静默）
    host::notify_main("warn", "tools.lockedToast");
}

/// 开 / 关本面板的弹层（TS onToolClick 的弹层分支）：本面板已有弹层开着就收起（不论是哪一种），否则重画再开。
fn toggle_pop(ctx: OverlayCtx, panel: PanelName, kind: ToolKind) {
    let open_here = ctx
        .ui
        .tool_pop
        .get_untracked()
        .is_some_and(|(p, _)| p == panel);
    if open_here {
        ctx.ui.tool_pop.set(None);
        return;
    }
    tools_pop::render_pop(ctx, panel, kind);
    ctx.ui.tool_pop.set(Some((panel, kind)));
}

/* ───────────────────────── 视图 ───────────────────────── */

fn tool_button(tr: Tr, panel: PanelName, def: ToolDef, solo: bool) -> impl IntoView {
    // 独立面板窗没有全屏穿透层：锁定按钮藏起，说明改成「回到叠加层」（§6.14）
    let solo_lock = solo && def.kind == T_LOCK.kind;
    let tip = tr.t(if solo_lock {
        "tools.backToOverlay"
    } else {
        def.key
    });
    view! {
        <button
            type="button"
            class={if solo_lock { "btn icon xs hidden" } else { "btn icon xs" }}
            id=format!("{}-tool-{}", panel.as_str(), def.kind)
            data-tool=def.kind
            data-i18n-aria=def.key
            aria-label=tr.t(def.key)
            tabindex="-1"
            data-tip=tip
            title=tip
        >
            <svg class="ic" aria-hidden="true">
                <use href=def.href></use>
            </svg>
        </button>
    }
}

/// 面板副标题行右端的工具条 `.panel-tools`（放在 `.panel-sub-row` 末尾；战棋 / 对手 / 卡组三块面板各一条）。
#[component]
pub(crate) fn PanelTools(panel: PanelName) -> impl IntoView {
    let ctx = use_overlay();
    remember(ctx);
    let solo = ctx.solo.is_some();
    let flash = flash_signal();
    let on_click = move |ev: web_sys::MouseEvent| {
        let Some(btn) = target_element(ev.target()).and_then(|el| closest(&el, "[data-tool]"))
        else {
            return;
        };
        let kind = btn.get_attribute("data-tool").unwrap_or_default();
        // 独立窗的锁定按钮不绑点击（TS bindPanelTools 直接 continue）
        if kind.is_empty() || (solo && kind == T_LOCK.kind) {
            return;
        }
        ev.stop_propagation();
        on_tool_click(ctx, panel, &kind, &btn);
    };
    view! {
        <div
            class=move || if flash.get() { "panel-tools show" } else { "panel-tools" }
            tabindex="-1"
            on:click=on_click
            // 工具条落在 .panel-header 内，而 header 是拖拽把手：按下按钮不能顺带开始拖面板
            on:pointerdown=|ev: web_sys::PointerEvent| ev.stop_propagation()
        >
            {tool_defs(panel)
                .iter()
                .map(|def| tool_button(ctx.tr, panel, *def, solo).into_any())
                .collect_view()}
        </div>
    }
}

/// 工具弹层与一次性提示行：`.panel` 的直接子节点，紧跟 `.panel-header`（`overlay.html` 2246–2247）。
#[component]
pub(crate) fn PanelToolPops(panel: PanelName) -> impl IntoView {
    let ctx = use_overlay();
    remember(ctx);
    let open = Memo::new(move |_| ctx.ui.tool_pop.with(|t| t.is_some_and(|(p, _)| p == panel)));
    let tip_state = tip_once_signal();
    let tip_shown = {
        let tip_state = tip_state.clone();
        Memo::new(move |_| tip_state.with(|t| t.shown == Some(panel)))
    };
    let tip_text = Memo::new(move |_| tip_state.with(|t| t.text[panel as usize].clone()));
    view! {
        <div class=move || if open.get() { "tools-pop" } else { "tools-pop hidden" } id=pop_id(panel)>
            {tools_pop::pop_body(ctx, panel)}
        </div>
        <div
            class=move || if tip_shown.get() { "tip-once" } else { "tip-once hidden" }
            id=tip_once_id(panel)
        >
            {move || tip_text.get()}
        </div>
    }
}

/* ───────────────────────── 全局委托 ───────────────────────── */

/// 面板外任意按下即收起弹层与图例（弹层自身与工具条按钮除外；TS bindPanelTools 末段，捕获阶段）。
fn on_outside_pointerdown(ev: web_sys::Event) {
    let inside = target_element(ev.target())
        .is_some_and(|el| closest(&el, ".tools-pop, .panel-tools").is_some());
    if inside {
        return;
    }
    if let Some(ctx) = CTX.get() {
        close_tool_pops(ctx);
    }
    legend::hide_legend();
}

/// 锁定角标即解锁键（TS `bindLockBadges`，IR2-G-04）：按住 Alt 时宿主临时取消穿透，点标题行这枚锁即写
/// `clickThroughLocked: false`；没锁时什么也不做（角标本就不显示，防误触）。
fn on_lock_badge_click(ev: web_sys::Event) {
    let on_badge =
        target_element(ev.target()).is_some_and(|el| closest(&el, ".panel .lock-badge").is_some());
    if !on_badge {
        return;
    }
    ev.stop_propagation();
    let locked = CTX
        .get()
        .is_some_and(|ctx| ctx.frame.locked.try_get_untracked().unwrap_or(false));
    if !locked {
        return;
    }
    tip::hide_tip();
    set_setting_one("clickThroughLocked", Value::Bool(false));
}

/// 帧末上报教练提示（TS `reportCoachHintIfShown`，§6.13 / D2-03）：等待卡真的在屏上（卡片没收起、卡组面板也没被
/// 藏、教练行有内容）才算用户看见，每轮等待态（`body[data-phase]` 出现到消失）只报一次。
///
/// 会话内计数（TS `sessionHintsSeen`）照 TS 只在通道失败时 +1（`host::overlay_hint_shown` 的失败回调，审计 a #105）：
/// 此前每报一次就 +1，会话中途宿主把 `overlayHintsSeen` 清零（恢复默认）后本会话不再出教练行。
fn report_coach_hint_if_shown() {
    let Some(doc) = document() else {
        return;
    };
    let in_phase = doc.body().is_some_and(|b| b.has_attribute("data-phase"));
    if !in_phase {
        COACH_REPORTED.set(false);
        return;
    }
    if COACH_REPORTED.get() {
        return;
    }
    let hidden = |el: &web_sys::Element| el.class_list().contains("hidden");
    let Some(card) = doc.get_element_by_id("deck-waiting") else {
        return;
    };
    if hidden(&card) {
        return;
    }
    if doc
        .get_element_by_id("deck-panel")
        .is_none_or(|p| hidden(&p))
    {
        return;
    }
    let coach_lines = card
        .query_selector(".coach")
        .ok()
        .flatten()
        .map_or(0, |coach| coach.child_element_count());
    if coach_lines == 0 {
        return;
    }
    COACH_REPORTED.set(true);
    host::overlay_hint_shown(|| session_hints().update(|n| *n += 1));
}

fn add_doc_listener(doc: &web_sys::Document, event: &str, handler: fn(web_sys::Event)) {
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::JsValue;
    let cb = Closure::<dyn FnMut(JsValue)>::new(move |ev: JsValue| {
        handler(ev.unchecked_into::<web_sys::Event>());
    });
    let target: &web_sys::EventTarget = doc.as_ref();
    // 全部在捕获阶段：先于面板内的处理看到事件
    let res =
        target.add_event_listener_with_callback_and_bool(event, cb.as_ref().unchecked_ref(), true);
    match res {
        // 委托伴随窗口整个生命周期，回调交给 JS GC
        Ok(()) => cb.forget(),
        Err(err) => leptos::logging::warn!("[hm-ui] overlay 绑定 {event} 失败：{err:?}"),
    }
}

/// 装工具条相关的全局委托（壳根组件里、`provide_context` 之后调用一次；幂等）：`#hm-tip` 委托
/// （[`tip::install_tips`]）、面板外按下收起弹层与图例、锁定角标解锁、教练提示上报。
pub(crate) fn install_tool_delegates() {
    let ctx = use_overlay();
    remember(ctx);
    tip::install_tips();
    if DELEGATES.replace(true) {
        return;
    }
    if let Some(doc) = document() {
        add_doc_listener(&doc, "pointerdown", on_outside_pointerdown);
        add_doc_listener(&doc, "click", on_lock_badge_click);
    }
    // 每帧（与热键收起变化）在面板渲染之后判一次：rAF 晚于本帧全部 render effect（微任务）
    Effect::new(move |_| {
        ctx.frame.seq.track();
        ctx.ui.hotkey_hidden.track();
        request_animation_frame(report_coach_hint_if_shown);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// overlay.html：卡组面板 5 枚、其余 4 枚，顺序与图标逐个对上（overlayR7Units 数 `.panel-tools [data-tool]`）。
    #[test]
    fn tool_buttons_match_overlay_html() {
        let kinds = |p| {
            tool_defs(p)
                .iter()
                .map(|d| (d.kind, d.key, d.href))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            kinds(PanelName::Deck),
            vec![
                ("deck", "tools.deck", "#i-library"),
                ("adjust", "tools.adjust", "#i-sliders"),
                ("blocks", "tools.blocks", "#i-layers"),
                ("lock", "tools.lock", "#i-lock"),
                ("legend", "tools.legend", "#i-question"),
            ]
        );
        for p in [PanelName::Opp, PanelName::Bg] {
            assert_eq!(
                kinds(p).iter().map(|k| k.0).collect::<Vec<_>>(),
                ["adjust", "blocks", "lock", "legend"]
            );
        }
        for def in DECK_TOOLS {
            assert_eq!(
                def.key,
                format!("tools.{}", def.kind),
                "说明键 = tools.<kind>"
            );
        }
    }

    #[test]
    fn host_ids_follow_panel_prefix() {
        for p in [PanelName::Deck, PanelName::Opp, PanelName::Bg] {
            assert_eq!(pop_id(p), format!("{}-tools-pop", p.as_str()));
            assert_eq!(tip_once_id(p), format!("{}-tool-tip", p.as_str()));
        }
    }

    /// TS `readingMs`：按码点计字（`[...text].length`），每字 60 ms，不短于下限（r7UiBUnits 的锁定提示断言）。
    #[test]
    fn reading_ms_scales_with_characters() {
        assert_eq!(reading_ms("短", 2600), 2600);
        let long = "字".repeat(89);
        assert_eq!(reading_ms(&long, 2600), 89 * 60);
        assert!(
            reading_ms(&long, 2600) > 2600,
            "89 字的说明不该只停 2.6 s（IR2-G-20）"
        );
        // 码点而非字节：中文 3 字节一个字
        assert_eq!(reading_ms(&"字".repeat(30), 0), 30 * 60);
        assert_eq!(reading_ms("", 1600), 1600);
    }

    /// overlayNextDeckTipDom：noOther / empty 各取一句提示，其余错误码不在这里报。
    #[test]
    fn next_deck_failures_map_to_tip_keys() {
        assert_eq!(
            next_deck_error_key(Some("noOther")),
            Some("tools.deckNextNoOther")
        );
        assert_eq!(
            next_deck_error_key(Some("empty")),
            Some("tools.deckLibEmpty")
        );
        assert_eq!(next_deck_error_key(Some("forbidden")), None);
        assert_eq!(next_deck_error_key(Some("E_DECK_CODE")), None);
        assert_eq!(next_deck_error_key(None), None);
    }

    /// 源码锁（overlayPanelsIrDom「UX-3：锁定角标带本地化说明，窗壳按锁定态打 data-locked」，r15-test-ledger G26）：
    /// - 卡组 / 对手 / 战棋三块面板的标题行各有一枚 `button.lock-badge`，开标签上挂 `data-tip` 与 `aria-label`，取词键
    ///   是 `overlay.lockBadge.tip` / `.aria`（两份字典都有、非空）；点击解锁由本模块的全局委托接管；
    /// - 全屏层 `html[data-locked]` 跟 `settings.clickThroughLocked` 写 `true` / `false`，独立面板窗摘掉属性。
    #[test]
    fn lock_badges_and_data_locked_follow_ux3() {
        for (file, src) in [
            ("deck/header.rs", include_str!("deck/header.rs")),
            ("opp/header.rs", include_str!("opp/header.rs")),
            ("bg/mod.rs", include_str!("bg/mod.rs")),
        ] {
            let prod = src.split("#[cfg(test)]").next().unwrap_or_default();
            assert_eq!(
                prod.matches("class=\"lock-badge\"").count(),
                1,
                "{file}：锁定角标应恰好一枚"
            );
            let at = prod.find("class=\"lock-badge\"").unwrap_or_default();
            let start = prod[..at].rfind("<button").expect("锁定角标是按钮");
            let end = prod[at..].find('>').map_or(prod.len(), |i| at + i);
            let tag = &prod[start..end];
            // `data-bound="1"`：TS `bindLockBadges` 绑过点击就打的标记（审计 a #101）；hm-ui 由全局委托接点击，静态照写
            for attr in [
                "data-i18n-tip=\"overlay.lockBadge.tip\"",
                "data-i18n-aria=\"overlay.lockBadge.aria\"",
                "data-tip=",
                "aria-label=",
                "data-bound=\"1\"",
            ] {
                assert!(tag.contains(attr), "{file} 的锁定角标缺 {attr}：{tag}");
            }
            for key in ["overlay.lockBadge.tip", "overlay.lockBadge.aria"] {
                assert!(
                    prod.contains(&format!("tr.t(\"{key}\")")),
                    "{file} 没按 {key} 取词"
                );
            }
        }
        for raw in [
            include_str!("../../../../locales/zh-CN.json"),
            include_str!("../../../../locales/en-US.json"),
        ] {
            let dict: std::collections::HashMap<String, String> =
                serde_json::from_str(raw).expect("字典");
            for key in ["overlay.lockBadge.tip", "overlay.lockBadge.aria"] {
                assert!(dict.get(key).is_some_and(|v| !v.is_empty()), "缺 {key}");
            }
        }
        let phase = include_str!("phase.rs");
        let locked = phase
            .split("\"data-locked\",")
            .nth(1)
            .and_then(|b| b.split("root_attr(").next())
            .unwrap_or_default();
        assert!(
            locked.contains("RootWrite::Set(s.click_through_locked.to_string())"),
            "{locked}"
        );
        assert!(locked.contains("RootWrite::Remove"), "独立窗摘掉：{locked}");
    }

    /// 审计 a #105：会话内教练计数只在 `overlay-hint-shown` 失败时 +1（TS `.catch(() => sessionHintsSeen++)`），
    /// 不再每报一次就 +1。
    #[test]
    fn coach_session_count_grows_only_on_failure() {
        let report = include_str!("tools.rs")
            .split("fn report_coach_hint_if_shown() {")
            .nth(1)
            .and_then(|b| b.split("\n}\n").next())
            .unwrap_or_default();
        assert!(
            report.contains("host::overlay_hint_shown(|| session_hints().update(|n| *n += 1))"),
            "{report}"
        );
        assert_eq!(
            report.matches("session_hints()").count(),
            1,
            "不再无条件 +1"
        );
        let send = include_str!("host.rs")
            .split("pub(crate) fn overlay_hint_shown(on_fail: fn()) {")
            .nth(1)
            .and_then(|b| b.split("\n}\n").next())
            .unwrap_or_default();
        let failed = send
            .split_once("if let Err(err)")
            .map(|(_, f)| f)
            .unwrap_or_default();
        assert!(failed.contains("on_fail()"), "{send}");
    }
}
