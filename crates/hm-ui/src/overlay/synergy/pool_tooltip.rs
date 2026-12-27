//! 统一双栏关联牌浮层（`#hm-pool-tooltip`）状态与生命周期协调；
//! 分组组装、面板镜像锚定、异步拉取与命令式 DOM 渲染分别位于 `pool_tooltip/{groups,anchor,fetch,dom}.rs`。

use std::cell::{Cell, RefCell};
use std::time::Duration;

use hm_contract::types::{
    AssembleComponentVM, AssemblePoolSort, AssemblePoolVM, CardDetailVM, CardLiteVM,
    CardQueryContext, MatchSide, PossibleCardVM,
};
use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::Element;

use super::OverlayCtx;
use crate::overlay::ctx::PanelName;

mod anchor;
mod dom;
mod fetch;
mod groups;

use anchor::{
    clamp_anchor_to_viewport, hand_marker_anchor_style, native_anchor_style, panel_anchor_style,
    played_anchor_style, AnchorPlacement,
};
use dom::{
    handle_face_media_event, render_pool_dom, sync_pool_zoom, update_pool_style, PoolPageObserver,
};
pub(in crate::overlay) use fetch::{
    activate_pool_card_key, click_played, click_played_key, is_pinnable_target, pop_pool_drill,
};
use fetch::{
    counter_selector, refresh_played, sync_counter, sync_opponent, sync_row_hover, PLAYED_ROW,
};
use groups::{detail_intel_rows, groups, match_started};

/// 指针跨越 6px 面板间隙移入浮层滚轮区时的宽限时长，防止跨缝瞬间收起。
const HOVER_BRIDGE_MS: u64 = 160;

#[derive(Clone, PartialEq)]
struct MainCard {
    card_id: String,
    name: String,
    cost: Option<i64>,
    premium: Option<i64>,
    lite: Option<CardLiteVM>,
    assemble: Option<AssembleComponentVM>,
}

impl MainCard {
    fn plain(card_id: String, name: String, cost: Option<i64>) -> Self {
        Self {
            card_id,
            name,
            cost,
            premium: None,
            lite: None,
            assemble: None,
        }
    }

    fn from_lite(
        c: &CardLiteVM,
        cost_override: Option<i64>,
        premium_override: Option<i64>,
        fallback_id: &str,
    ) -> Self {
        Self {
            card_id: if c.card_id.is_empty() {
                fallback_id.to_owned()
            } else {
                c.card_id.clone()
            },
            name: c.name.clone(),
            cost: cost_override.or(Some(c.cost)),
            premium: premium_override,
            lite: Some(c.clone()),
            assemble: None,
        }
    }

    fn with_assemble(mut self, assemble: Option<AssembleComponentVM>) -> Self {
        if assemble.is_some() {
            self.assemble = assemble;
        }
        self
    }

    fn shown_key(&self, lang: &str) -> String {
        let (ct, r, atk, hp, mlen) = self.lite.as_ref().map_or(("", "", -1, -1, 0), |c| {
            (
                c.card_type.as_deref().unwrap_or(""),
                c.rarity.as_deref().unwrap_or(""),
                c.attack.unwrap_or(-1),
                c.health.unwrap_or(-1),
                c.mechanics.as_ref().map_or(0, Vec::len),
            )
        });
        let asm = self
            .assemble
            .as_ref()
            .map(|a| format!("{}/{}|{}/{}", a.en[0], a.en[1], a.zh[0], a.zh[1]))
            .unwrap_or_default();
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            lang,
            self.card_id,
            self.cost.map(|c| c.to_string()).unwrap_or_default(),
            self.premium.unwrap_or(0),
            self.name,
            ct,
            r,
            atk,
            hp,
            mlen,
            asm
        )
    }
}

#[derive(Clone, Default, PartialEq)]
struct Group {
    label: String,
    cards: Vec<CardLiteVM>,
    highlight: bool,
    unknown: usize,
    stats_display: Option<StatsDisplay>,
    checked: Option<bool>,
    uniform_odds_bp: Option<u16>,
    discover_hit_bp: Option<u16>,
    assemble_branch: bool,
    assemble_pool: Option<AssemblePoolVM>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatsDisplay {
    OnSummon,
    OnTransform,
}

#[derive(Clone, PartialEq)]
struct RowHover {
    card_id: String,
    card_name: String,
    cost: Option<i64>,
    premium: Option<i64>,
    context: Option<CardQueryContext>,
    opponent_row: bool,
}

pub(super) fn row_gem_cost(el: &Element) -> Option<i64> {
    el.query_selector(".gem")
        .ok()
        .flatten()?
        .text_content()?
        .trim()
        .parse()
        .ok()
}

fn anchor_for_row(row: &Element, pinned: bool) -> Option<AnchorPlacement> {
    if row.closest("#opp-hand-markers").ok().flatten().is_some() {
        hand_marker_anchor_style(row, 936.0)
    } else if row
        .closest("#mulligan-deck-drawer")
        .ok()
        .flatten()
        .is_some()
    {
        panel_anchor_style(row, 936.0, 200.0, 0.0, true)
    } else if row.closest("#mulligan-stage").ok().flatten().is_some() {
        let box_el = row
            .query_selector(".mulligan-card-stats")
            .ok()
            .flatten()
            .unwrap_or_else(|| row.clone());
        hand_marker_anchor_style(&box_el, 936.0)
    } else if row.closest("#discover-stage").ok().flatten().is_some() {
        let box_el = row
            .query_selector(".discover-card-stats")
            .ok()
            .flatten()
            .unwrap_or_else(|| row.clone());
        panel_anchor_style(&box_el, 936.0, 200.0, 0.0, true)
    } else if row.closest("#arena-draft-stage").ok().flatten().is_some() {
        let box_el = row
            .query_selector(".arena-draft-card-stats")
            .ok()
            .flatten()
            .unwrap_or_else(|| row.clone());
        panel_anchor_style(&box_el, 936.0, 200.0, 0.0, true)
    } else if pinned {
        played_anchor_style(row)
    } else {
        panel_anchor_style(row, 936.0, 200.0, 0.0, true)
    }
}

pub(super) fn source_stage_of(el: &Element) -> Option<&'static str> {
    let stage = el
        .closest(
            "#arena-draft-stage, #mulligan-stage, #discover-stage, #secret-cands, #opp-hand-markers, #counters-hub",
        )
        .ok()
        .flatten()?;
    match stage.id().as_str() {
        "arena-draft-stage" => Some("arena-draft-stage"),
        "mulligan-stage" => Some("mulligan-stage"),
        "discover-stage" => Some("discover-stage"),
        "secret-cands" => Some("secret-cands"),
        "opp-hand-markers" => Some("opp-hand-markers"),
        "counters-hub" => Some("counters-hub"),
        _ => None,
    }
}

fn stage_visible_in_dom(stage_id: &str) -> bool {
    crate::bridge::document()
        .and_then(|d| d.get_element_by_id(stage_id))
        .is_some_and(|el| {
            !el.class_list().contains("hidden")
                && !el.has_attribute("hidden")
                && el.get_bounding_client_rect().width() > 0.0
        })
}

pub(super) fn owner_panel_of(el: &Element) -> Option<PanelName> {
    let p = el
        .closest("#deck-panel, #opp-panel, #arena-draft-panel, #bg-panel")
        .ok()
        .flatten()?;
    match p.id().as_str() {
        "deck-panel" => Some(PanelName::Deck),
        "opp-panel" => Some(PanelName::Opp),
        "arena-draft-panel" => Some(PanelName::Arena),
        "bg-panel" => Some(PanelName::Bg),
        _ => None,
    }
}

fn hash_native_view(started: Option<i64>, card_id: &str, entity_id: Option<i64>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in started.unwrap_or_default().to_le_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    for &b in card_id.as_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    for b in entity_id.unwrap_or(-1).to_le_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    (h & !(3_u64 << 62)).max(1) | (1_u64 << 62)
}

#[derive(Clone, PartialEq)]
struct DrillEntry {
    card_id: String,
    name: String,
    cost: Option<i64>,
    side: MatchSide,
    entity_id: Option<i64>,
    is_opp_hand: bool,
    opponent_row: bool,
    premium: u8,
    fetched_revision: Option<(Option<u64>, u64)>,
    main_card: Option<MainCard>,
    content: PlayedContent,
}

/// 统一池浮层（`#hm-pool-tooltip`）的全部状态与命令式 DOM 句柄。
struct TooltipState {
    ctx: OverlayCtx,
    hover_el: Option<Element>,
    hover: Vec<Group>,
    hover_intel: Vec<(String, String)>,
    hover_side: MatchSide,
    hover_view_id: u64,
    opp: Vec<Group>,
    opp_intel: Vec<(String, String)>,
    opp_main: Option<MainCard>,
    opp_view_id: u64,
    rendered_id: Option<u64>,
    native_anchor: Option<AnchorPlacement>,
    opp_anchor: Option<AnchorPlacement>,
    hover_owner_panel: Option<PanelName>,
    hover_source_el: Option<Element>,
    hover_stage_id: Option<&'static str>,
    hold_active: bool,
    hover_match: Option<i64>,
    dismissed: bool,
    played: Option<PlayedPanel>,
    played_content: PlayedContent,
    played_anchor: Option<AnchorPlacement>,
    drill_stack: Vec<DrillEntry>,
    played_request: u64,
    opp_request: u64,
    opp_fetching: bool,
    mem_opp_hand_active: bool,
    fixed_shift_loaded: bool,
    fixed_excavate: Option<(hm_contract::types::UiText, u64)>,
    opp_revision: Option<(Option<u64>, u64)>,
    expanded_groups: Vec<usize>,
    assemble_sort_override: Option<AssemblePoolSort>,
    hover_observers: Vec<PoolPageObserver>,
    error_cb: Closure<dyn FnMut(web_sys::Event)>,
    hover_close_cb: Closure<dyn FnMut(web_sys::Event)>,
    played_close_cb: Closure<dyn FnMut(web_sys::Event)>,
}

impl TooltipState {
    fn new(ctx: OverlayCtx) -> Self {
        Self {
            ctx,
            hover_el: None,
            hover: Vec::new(),
            hover_intel: Vec::new(),
            hover_side: MatchSide::Me,
            hover_view_id: 1 | (1_u64 << 62),
            opp: Vec::new(),
            opp_intel: Vec::new(),
            opp_main: None,
            opp_view_id: 1,
            rendered_id: None,
            native_anchor: None,
            opp_anchor: None,
            hover_owner_panel: None,
            hover_source_el: None,
            hover_stage_id: None,
            hold_active: false,
            hover_match: None,
            dismissed: false,
            played: None,
            played_content: PlayedContent::Loading,
            played_anchor: None,
            drill_stack: Vec::new(),
            played_request: 0,
            opp_request: 0,
            opp_fetching: false,
            mem_opp_hand_active: false,
            fixed_shift_loaded: false,
            fixed_excavate: None,
            opp_revision: None,
            expanded_groups: Vec::new(),
            assemble_sort_override: None,
            hover_observers: Vec::new(),
            error_cb: Closure::new(handle_face_media_event),
            hover_close_cb: Closure::new(|_: web_sys::Event| close_hover()),
            played_close_cb: Closure::new(|_: web_sys::Event| close_played()),
        }
    }

    fn has_opp_content(&self) -> bool {
        !self.opp.is_empty() || !self.opp_intel.is_empty() || self.opp_main.is_some()
    }

    fn has_native_content(&self) -> bool {
        !self.hover.is_empty() || !self.hover_intel.is_empty()
    }

    fn has_hover_groups(&self) -> bool {
        self.has_native_content() || self.has_opp_content()
    }

    fn keeps_current_pool(&self) -> bool {
        self.hold_active && (self.dismissed || self.has_hover_groups())
    }

    fn hover_visible(&self) -> bool {
        self.played.is_none() && self.has_hover_groups()
    }

    fn bump_opp_view(&mut self) {
        self.opp_view_id = self.opp_view_id.wrapping_add(1).max(1) & !(3_u64 << 62);
    }

    fn active_main_card(&self) -> Option<MainCard> {
        if let Some(panel) = self.played.as_ref() {
            panel.main_card.clone().or_else(|| {
                (!panel.card_id.is_empty()).then(|| MainCard {
                    card_id: panel.card_id.clone(),
                    name: panel.name.clone(),
                    cost: row_gem_cost(&panel.row),
                    premium: (panel.premium > 0).then_some(i64::from(panel.premium)),
                    lite: None,
                    assemble: None,
                })
            })
        } else if self.has_opp_content() {
            self.opp_main.clone()
        } else {
            None
        }
    }

    fn find_pool_lite(&self, card_id: &str) -> Option<CardLiteVM> {
        let groups = if let Some(PlayedContent::Ready { groups, .. }) =
            self.played.as_ref().map(|_| &self.played_content)
        {
            groups.as_slice()
        } else if self.has_opp_content() {
            self.opp.as_slice()
        } else {
            self.hover.as_slice()
        };
        groups
            .iter()
            .flat_map(|g| {
                let extra_bodies = g
                    .assemble_pool
                    .as_ref()
                    .and_then(|a| a.body_options.as_deref())
                    .unwrap_or(&[]);
                let extra_cards = g
                    .assemble_pool
                    .as_ref()
                    .and_then(|a| a.extra_cards.as_deref())
                    .unwrap_or(&[]);
                g.cards
                    .iter()
                    .chain(extra_bodies.iter())
                    .chain(extra_cards.iter())
            })
            .find(|c| c.card_id == card_id)
            .cloned()
    }
}

#[derive(Clone)]
struct PlayedPanel {
    request: u64,
    card_id: String,
    row: Element,
    pinned_from_hover: bool,
    owner_panel: Option<PanelName>,
    source_stage: Option<&'static str>,
    side: MatchSide,
    entity_id: Option<i64>,
    is_opp_hand: bool,
    opponent_row: bool,
    started: Option<i64>,
    name: String,
    premium: u8,
    main_card: Option<MainCard>,
    fetched_revision: Option<(Option<u64>, u64)>,
    fetching: bool,
}

#[derive(Clone, PartialEq)]
enum PlayedContent {
    Loading,
    Ready {
        groups: Vec<Group>,
        intel: Vec<(String, String)>,
    },
    Unavailable,
}

const ESCAPE_DEDUP_MS: f64 = 80.0;

pub(super) fn escape_dedup_allows(last_other_ms: f64, now_ms: f64) -> bool {
    last_other_ms <= 0.0 || now_ms - last_other_ms >= ESCAPE_DEDUP_MS || now_ms < last_other_ms
}

thread_local! {
    static PENDING_FOCUS: std::cell::RefCell<Option<web_sys::HtmlElement>> =
        const { std::cell::RefCell::new(None) };
    static LAST_DOM_ESCAPE_MS: Cell<f64> = const { Cell::new(0.0) };
    static LAST_HOST_ESCAPE_MS: Cell<f64> = const { Cell::new(0.0) };
}

pub(super) fn schedule_focus_after_borrow(el: web_sys::HtmlElement) {
    PENDING_FOCUS.with_borrow_mut(|slot| *slot = Some(el));
}

fn with_state<R>(f: impl FnOnce(&mut TooltipState) -> R) -> Option<R> {
    let out = STATE.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f));
    if let Some(el) = PENDING_FOCUS.with_borrow_mut(Option::take) {
        crate::pages::focus_no_scroll(&el);
    }
    out
}

/// 处理 DOM `keydown(Escape)` 对池浮窗的逐级返回/关闭，并与宿主物理 Escape 轮询去重。
/// 返回 `true` 表示事件已消费（弹出了一级钻取，或刚刚已被宿主 Escape 弹出）。
pub(in crate::overlay) fn handle_dom_escape(repeat: bool) -> bool {
    let now = js_sys::Date::now();
    if !repeat && !escape_dedup_allows(LAST_HOST_ESCAPE_MS.get(), now) {
        return true;
    }
    LAST_DOM_ESCAPE_MS.set(now);
    if pop_pool_drill() {
        return true;
    }
    close_played();
    close_hover();
    false
}

fn handle_host_dismiss(request: u64, escape: bool) {
    let matches = with_state_ref(|s| s.played.as_ref().is_some_and(|p| p.request == request))
        .unwrap_or(false);
    if !matches {
        return;
    }
    if !escape {
        close_played();
        return;
    }
    let now = js_sys::Date::now();
    if !escape_dedup_allows(LAST_DOM_ESCAPE_MS.get(), now) {
        return;
    }
    LAST_HOST_ESCAPE_MS.set(now);
    if !pop_pool_drill() {
        close_played();
    }
}

/// 以非阻塞方式只读借用 `STATE`：DOM 重绘（如销毁当前获焦按钮）同步派发 `focusout` / `blur`
/// 回调重入 `opponent`、`suppresses_tip` 等入口时直接跳过，避免 `RefCell already mutably borrowed` 崩溃。
fn with_state_ref<R>(f: impl FnOnce(&TooltipState) -> R) -> Option<R> {
    STATE.with(|cell| cell.try_borrow().ok()?.as_ref().map(f))
}

fn current_ctx() -> Option<OverlayCtx> {
    with_state_ref(|s| s.ctx)
}

fn cancel_leave_timer() {
    if let Some(timer) = LEAVE_TIMER.take() {
        timer.clear();
    }
}

fn clear_all_expanded_attrs() {
    if let Some(doc) = crate::bridge::document() {
        if let Ok(list) = doc.query_selector_all("[data-pool-pinned='1']") {
            for i in 0..list.length() {
                if let Some(el) = list.item(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                    let _ = el.remove_attribute("data-pool-pinned");
                    if el.has_attribute("aria-expanded") {
                        let _ = el.set_attribute("aria-expanded", "false");
                    }
                }
            }
        }
    }
}

pub(in crate::overlay) fn has_pinned_pool() -> bool {
    with_state_ref(|s| s.played.is_some()).unwrap_or(false)
}

pub(in crate::overlay) fn close_played() {
    if !has_pinned_pool() {
        return;
    }
    let focus_was_inside = crate::bridge::document()
        .and_then(|doc| doc.active_element())
        .and_then(|el| el.closest("#hm-pool-tooltip").ok().flatten())
        .is_some();
    cancel_leave_timer();
    sync_opp_hand_peer(None);
    let had_query = QUERY.with_borrow_mut(|active| active.take().is_some());
    let had_row = ROW_HOVER.with_borrow_mut(|active| active.take().is_some());
    let _ = EXCAVATE.with_borrow_mut(|slot| slot.take());
    let (restore, was_mem) = with_state(|s| {
        s.drill_stack.clear();
        s.expanded_groups.clear();
        let was_mem = std::mem::replace(&mut s.mem_opp_hand_active, false);
        s.opp_request = s.opp_request.wrapping_add(1);
        s.opp_fetching = false;
        s.opp.clear();
        s.opp_intel.clear();
        s.opp_main = None;
        s.fixed_excavate = None;
        s.hover_owner_panel = None;
        s.hover_source_el = None;
        s.hover_stage_id = None;
        if let Some(panel) = s.played.take() {
            let _ = panel.row.remove_attribute("data-pool-pinned");
            if panel.row.has_attribute("aria-expanded") {
                let _ = panel.row.set_attribute("aria-expanded", "false");
            }
            clear_all_expanded_attrs();
            s.played_anchor = None;
            render_pool_dom(s);
            return (Some(panel.row), was_mem);
        }
        (None, was_mem)
    })
    .unwrap_or((None, false));
    if was_mem {
        super::clear_mem_opp_hover();
    }
    if let Some(ctx) = current_ctx() {
        if had_query || had_row {
            super::apply_ui_hover(ctx, None);
        }
    }
    if focus_was_inside {
        if let Some(row) = restore.filter(|r| r.is_connected() && r.id() != "hm-pool-tooltip") {
            if let Some(html) = row.dyn_ref::<web_sys::HtmlElement>() {
                crate::pages::focus_no_scroll(html);
            }
        }
    }
}

pub(in crate::overlay) fn close_hover() {
    cancel_leave_timer();
    sync_opp_hand_peer(None);
    let had_query = QUERY.with_borrow_mut(|active| active.take().is_some());
    let had_row = ROW_HOVER.with_borrow_mut(|active| active.take().is_some());
    let had_counter = EXCAVATE.with_borrow_mut(|slot| slot.take().is_some());
    let was_mem = with_state(|s| {
        let was_mem = std::mem::replace(&mut s.mem_opp_hand_active, false);
        if !had_counter && !had_query && !had_row && !was_mem && !s.has_hover_groups() {
            return was_mem;
        }
        s.opp_request = s.opp_request.wrapping_add(1);
        s.opp_fetching = false;
        s.dismissed = s.hold_active;
        s.hover_match = None;
        s.opp.clear();
        s.opp_intel.clear();
        s.opp_main = None;
        s.hover.clear();
        s.hover_intel.clear();
        s.hover_owner_panel = None;
        s.hover_source_el = None;
        s.hover_stage_id = None;
        render_pool_dom(s);
        was_mem
    })
    .unwrap_or(false);
    // 严格先完成 STATE 清理与 DOM 渲染并释放借用，再撤销协同高亮（apply_ui_hover 会同步触发 repaint → 回读 STATE）。
    if was_mem {
        super::clear_mem_opp_hover();
    }
    if let Some(ctx) = current_ctx() {
        if had_query || had_row {
            super::apply_ui_hover(ctx, None);
        }
    }
}

#[derive(Clone, PartialEq)]
struct Query {
    side: MatchSide,
    entity: i64,
    card_id: String,
    started: i64,
}

#[derive(Default, PartialEq)]
struct CardPreview {
    main_card: Option<MainCard>,
    known_main: bool,
    intel: Vec<(String, String)>,
    anchor_card_id: Option<String>,
    source_note: Option<String>,
    source_card: Option<(String, MainCard)>,
    cards: Option<Vec<PossibleCardVM>>,
    selected_gifts: Vec<CardLiteVM>,
    unchosen: Vec<CardLiteVM>,
    choice_source: Option<String>,
    live: bool,
    /// 对手未知手牌由 X 抽到且不走活体创建者池时，静态补拉抽牌源卡 X 的卡面元数据与关联信息。
    drawer_static_only: bool,
    cost_transform: bool,
    fixed_shift: Option<(String, String, u64)>,
    transform_cost: Option<i64>,
    transform_class: Option<String>,
    transform_faction_hero: Option<String>,
    mirror_roll: Option<i64>,
    forged: bool,
}

thread_local! {
    static STATE: RefCell<Option<TooltipState>> = const { RefCell::new(None) };
    static EXCAVATE: RefCell<Option<(hm_contract::counters::SpecialCounterId, CardQueryContext)>> = const { RefCell::new(None) };
    static QUERY: RefCell<Option<(Query, std::rc::Rc<CardPreview>)>> = const { RefCell::new(None) };
    static ROW_HOVER: RefCell<Option<RowHover>> = const { RefCell::new(None) };
    static OPP_HAND_PEER: RefCell<Option<String>> = const { RefCell::new(None) };
    static LEAVE_TIMER: Cell<Option<crate::timers::Timer>> = const { Cell::new(None) };
}

#[inline(never)]
pub(in crate::overlay) fn sync_opp_hand_peer(entity: Option<&str>) {
    let changed = OPP_HAND_PEER.with_borrow_mut(|slot| {
        if slot.as_deref() == entity {
            return false;
        }
        *slot = entity.map(str::to_owned);
        true
    });
    if !changed {
        return;
    }
    let Some(doc) = crate::bridge::document() else {
        return;
    };
    if let Ok(prev) = doc.query_selector_all("[data-ohm-peer='1']") {
        for i in 0..prev.length() {
            if let Some(el) = prev.item(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                let _ = el.remove_attribute("data-ohm-peer");
            }
        }
    }
    let Some(id) =
        entity.filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
    else {
        return;
    };
    let sel = format!("[data-opp-hand='1'][data-entity-id='{id}']");
    if let Ok(list) = doc.query_selector_all(&sel) {
        for i in 0..list.length() {
            if let Some(el) = list.item(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                let _ = el.set_attribute("data-ohm-peer", "1");
            }
        }
    }
}

pub(in crate::overlay) fn find_pool_card_lite(card_id: &str) -> Option<CardLiteVM> {
    with_state_ref(|s| s.find_pool_lite(card_id)).flatten()
}

/// 局内鼠标悬停对手手牌（`ZONE_HAND`，含暗牌与明牌）时同步高亮手牌胶囊/行并弹出手牌详情与候选池浮层。
pub(in crate::overlay) fn hover_opp_hand_from_memory(
    target: Option<(i64, String, i64, Option<[f64; 2]>)>,
) {
    let Some((ctx, keeps, ui_busy)) = with_state_ref(|s| {
        let ui_busy = !s.mem_opp_hand_active
            && (EXCAVATE.with_borrow(Option::is_some)
                || ROW_HOVER.with_borrow(Option::is_some)
                || QUERY.with_borrow(Option::is_some));
        (s.ctx, s.keeps_current_pool() || s.played.is_some(), ui_busy)
    }) else {
        return;
    };
    if keeps || ui_busy || ctx.solo.is_some() {
        return;
    }
    let Some((eid, card_id, started, point)) = target else {
        let was_mem = with_state_ref(|s| s.mem_opp_hand_active).unwrap_or(false);
        if was_mem {
            close_hover();
        }
        return;
    };
    let eid_str = eid.to_string();
    sync_opp_hand_peer(Some(&eid_str));
    let (placement, owner_panel, stage_id, source_el) = crate::bridge::document()
        .and_then(|doc| {
            let chip_sel = format!(
                "#opp-hand-markers .ohm-chip[data-opp-hand='1'][data-entity-id='{eid_str}']"
            );
            if let Some(chip) = doc.query_selector(&chip_sel).ok().flatten() {
                if let Some(style) = hand_marker_anchor_style(&chip, 936.0) {
                    return Some((Some(style), None, Some("opp-hand-markers"), Some(chip)));
                }
            }
            let row_sel = format!("#opp-panel [data-opp-hand='1'][data-entity-id='{eid_str}']");
            if let Some(row) = doc.query_selector(&row_sel).ok().flatten() {
                if let Some(style) = panel_anchor_style(&row, 936.0, 200.0, 0.0, true) {
                    return Some((Some(style), Some(PanelName::Opp), None, Some(row)));
                }
            }
            None
        })
        .unwrap_or_else(|| (native_anchor_style(point), None, None, None));
    let _ = with_state(|s| {
        s.mem_opp_hand_active = true;
        s.hover_owner_panel = owner_panel;
        s.hover_source_el = source_el;
        s.hover_stage_id = stage_id;
        if s.opp_anchor != placement {
            s.opp_anchor = placement;
            update_pool_style(s);
        }
    });
    sync_opponent(Some(Query {
        side: MatchSide::Opp,
        entity: eid,
        card_id,
        started,
    }));
}

pub(in crate::overlay) fn native(
    detail: Option<&CardDetailVM>,
    point: Option<[f64; 2]>,
    hover_identity: Option<(&str, Option<i64>)>,
) {
    let Some((ctx, keeps)) = with_state_ref(|s| (s.ctx, s.keeps_current_pool())) else {
        return;
    };
    if keeps {
        return;
    }
    let filtered = detail.filter(|d| d.query_side.is_some() && ctx.solo.is_none());
    let panels = filtered.map_or_else(Vec::new, |d| groups(ctx, d));
    let intel = filtered.map_or_else(Vec::new, |d| detail_intel_rows(ctx, d));
    let has_any = !panels.is_empty() || !intel.is_empty();
    let anchor = has_any.then(|| native_anchor_style(point)).flatten();
    let started = has_any.then(|| match_started(ctx)).flatten();
    let next_view_id = hover_identity
        .map(|(cid, eid)| hash_native_view(started, cid, eid))
        .unwrap_or(1 | (1_u64 << 62));
    let next_side = filtered.and_then(|d| d.query_side).unwrap_or(MatchSide::Me);
    let _ = with_state(|s| {
        let anchor_changed = s.native_anchor != anchor;
        let view_changed = has_any && s.hover_view_id != next_view_id;
        s.native_anchor = anchor;
        s.hover_view_id = next_view_id;
        s.hover_side = next_side;
        if s.hover != panels || s.hover_intel != intel || view_changed {
            s.hover_match = started;
            s.hover = panels;
            s.hover_intel = intel;
            render_pool_dom(s);
        } else if anchor_changed {
            update_pool_style(s);
        }
    });
}

pub(in crate::overlay) fn reconcile() {
    let Some(ctx) = current_ctx() else {
        return;
    };
    let current_match = match_started(ctx);
    let _ = with_state(|s| {
        if s.hover_match
            .is_some_and(|started| current_match != Some(started))
        {
            s.hover.clear();
            s.hover_intel.clear();
            s.hover_match = None;
            s.dismissed = false;
            render_pool_dom(s);
        }
    });
    sync_played_anchor();
    let counter = EXCAVATE.with_borrow(Clone::clone);
    if let Some((counter_id, query)) = counter {
        let sel = counter_selector(query.side, counter_id);
        let has_badge = crate::bridge::document()
            .and_then(|doc| doc.query_selector_all(&sel).ok())
            .is_some_and(|list| {
                (0..list.length()).any(|i| {
                    list.item(i)
                        .and_then(|n| n.dyn_into::<Element>().ok())
                        .is_some_and(|b| b.get_bounding_client_rect().width() > 0.0)
                })
            });
        if current_match == Some(query.match_started_at) && has_badge {
            sync_counter(counter_id, query);
        } else {
            close_hover();
        }
        return;
    }
    let row = ROW_HOVER.with_borrow(Clone::clone);
    if let Some(row) = row {
        if row
            .context
            .as_ref()
            .is_some_and(|c| current_match != Some(c.match_started_at))
        {
            close_hover();
        } else {
            sync_row_hover(Some(row));
        }
        return;
    }
    let query = QUERY.with_borrow(|active| active.as_ref().map(|(query, _)| query.clone()));
    if query.is_some() {
        sync_opponent(query);
    }
}

pub(in crate::overlay) fn sync_played_anchor() {
    let Some((
        ctx,
        mut row,
        pinned_from_hover,
        owner_panel,
        source_stage,
        side,
        entity_id,
        is_opp_hand,
        started,
        card_id,
    )) = with_state_ref(|s| {
        let p = s.played.as_ref()?;
        Some((
            s.ctx,
            p.row.clone(),
            p.pinned_from_hover,
            p.owner_panel,
            p.source_stage,
            p.side,
            p.entity_id,
            p.is_opp_hand,
            p.started,
            p.card_id.clone(),
        ))
    })
    .flatten()
    else {
        return;
    };
    if owner_panel.is_some_and(|p| !ctx.panel_shown(p))
        || source_stage.is_some_and(|id| !stage_visible_in_dom(id))
    {
        close_played();
        return;
    }
    if pinned_from_hover {
        if match_started(ctx) != started {
            close_played();
            return;
        }
        if row.id() != "hm-pool-tooltip" && row.is_connected() {
            let Some(next) = anchor_for_row(&row, true) else {
                close_played();
                return;
            };
            let _ = with_state(|s| {
                if s.played_anchor.as_ref() != Some(&next) {
                    s.played_anchor = Some(next);
                    update_pool_style(s);
                }
            });
        } else {
            let _ = with_state(|s| {
                if s.played_anchor
                    .as_mut()
                    .is_some_and(clamp_anchor_to_viewport)
                {
                    update_pool_style(s);
                }
            });
        }
        return;
    }
    if match_started(ctx) == started && !row.is_connected() {
        let summoned = row.has_attribute("data-opp-summoned");
        let want_eid = entity_id.map(|id| id.to_string());
        let replacement = crate::bridge::document()
            .and_then(|doc| doc.query_selector_all(PLAYED_ROW).ok())
            .and_then(|rows| {
                (0..rows.length()).find_map(|i| {
                    let element = rows.item(i)?.dyn_into::<Element>().ok()?;
                    if owner_panel_of(&element) != owner_panel {
                        return None;
                    }
                    let el_side = element
                        .closest(super::attrs::CARD_SIDE_SEL)
                        .ok()
                        .flatten()
                        .and_then(|el| el.get_attribute(super::attrs::CARD_SIDE))
                        .map_or(MatchSide::Me, |s| {
                            if s == "opp" {
                                MatchSide::Opp
                            } else {
                                MatchSide::Me
                            }
                        });
                    if el_side != side || element.has_attribute("data-opp-hand") != is_opp_hand {
                        return None;
                    }
                    if let Some(eid) = want_eid.as_deref() {
                        (element.get_attribute(super::attrs::ENTITY_ID).as_deref() == Some(eid))
                            .then_some(element)
                    } else {
                        (element.has_attribute("data-opp-summoned") == summoned
                            && element.get_attribute(super::attrs::CARD_ID).as_deref()
                                == Some(card_id.as_str()))
                        .then_some(element)
                    }
                })
            });
        if let Some(replacement) = replacement {
            let _ = replacement.set_attribute("data-pool-pinned", "1");
            if replacement.has_attribute("aria-expanded") {
                let _ = replacement.set_attribute("aria-expanded", "true");
            }
            row = replacement;
            let _ = with_state(|s| {
                if let Some(panel) = s.played.as_mut() {
                    panel.row = row.clone();
                }
            });
        }
    }
    let anchor = (match_started(ctx) == started)
        .then(|| anchor_for_row(&row, true))
        .flatten();
    if anchor.is_none() {
        close_played();
    } else {
        let _ = with_state(|s| {
            if s.played_anchor != anchor {
                s.played_anchor = anchor;
                update_pool_style(s);
            }
        });
    }
}

fn arm_leave_bridge() {
    let has_active_ui = with_state_ref(|s| !s.mem_opp_hand_active).unwrap_or(false)
        && (EXCAVATE.with_borrow(|s| s.is_some())
            || QUERY.with_borrow(|s| s.is_some())
            || ROW_HOVER.with_borrow(|s| s.is_some()));
    if !has_active_ui {
        return;
    }
    if LEAVE_TIMER
        .with(|c| {
            c.take().map(|t| {
                c.set(Some(t));
            })
        })
        .is_some()
    {
        return;
    }
    let armed = crate::timers::timeout(
        || {
            LEAVE_TIMER.set(None);
            close_hover();
        },
        Duration::from_millis(HOVER_BRIDGE_MS),
    );
    if let Some(timer) = armed {
        LEAVE_TIMER.set(Some(timer));
    } else {
        close_hover();
    }
}

pub(in crate::overlay) fn opponent(node: Option<Element>) {
    let Some((ctx, keeps, has_played, hover_el, base_main)) = with_state_ref(|s| {
        (
            s.ctx,
            s.keeps_current_pool(),
            s.played.is_some(),
            s.hover_el.clone(),
            s.active_main_card(),
        )
    }) else {
        return;
    };
    if let Some(root) = hover_el.as_ref().filter(|_| {
        node.as_ref()
            .is_some_and(|n| n.closest("#hm-pool-tooltip").ok().flatten().is_some())
    }) {
        cancel_leave_timer();
        let lang = ctx.frame.lang.get_untracked();
        sync_pool_zoom(root, ctx.tr, node.as_ref(), base_main.as_ref(), &lang);
        return;
    }
    if let Some(root) = hover_el.as_ref() {
        let lang = ctx.frame.lang.get_untracked();
        sync_pool_zoom(root, ctx.tr, None, base_main.as_ref(), &lang);
    }
    // 钉住态下严禁背景行悬停改写 ROW_HOVER / QUERY / EXCAVATE / s.opp 或抢夺协同描边。
    if has_played {
        return;
    }
    let opp_peer = node.as_ref().and_then(|n| {
        n.closest("[data-opp-hand='1'][data-entity-id]")
            .ok()??
            .get_attribute(super::attrs::ENTITY_ID)
    });
    if opp_peer.is_some() || with_state_ref(|s| !s.mem_opp_hand_active).unwrap_or(true) {
        sync_opp_hand_peer(opp_peer.as_deref());
    }
    if keeps {
        return;
    }

    if let Some((badge, counter_id, side, started)) = node.as_ref().and_then(|node| {
        let badge = node
            .closest(
                "#deck-counters [data-counter-pool='1'], #opp-counters [data-counter-pool='1'], #counters-hub [data-counter-pool='1']",
            )
            .ok()??;
        let key = badge.get_attribute("data-counter")?;
        let counter_id = hm_contract::counters::SpecialCounterId::from_key(&key)?;
        let side = match badge.get_attribute("data-counter-side").as_deref() {
            Some("opp") => MatchSide::Opp,
            Some("mine") => MatchSide::Me,
            _ if badge.closest("#opp-counters").ok().flatten().is_some() => MatchSide::Opp,
            _ => MatchSide::Me,
        };
        Some((badge, counter_id, side, match_started(ctx)?))
    }) {
        cancel_leave_timer();
        let placement = panel_anchor_style(&badge, 936.0, 160.0, 0.0, true);
        let was_mem = with_state(|s| {
            s.hover_owner_panel = owner_panel_of(&badge);
            s.hover_stage_id = source_stage_of(&badge);
            s.hover_source_el = Some(badge.clone());
            clear_mem_opp_hand_and_update_anchor(s, placement)
        })
        .unwrap_or(false);
        if was_mem {
            super::clear_mem_opp_hover();
        }
        sync_counter(
            counter_id,
            CardQueryContext {
                side,
                entity_id: None,
                match_started_at: started,
            },
        );
        return;
    }

    if let Some((query, anchor)) = node.as_ref().and_then(|node| {
        let anchor = node
            .closest(
                ".discover-block .row[data-card-id][data-entity-id], [data-opp-hand='1'][data-entity-id], [data-possible-pool='1'][data-entity-id]",
            )
            .ok()??;
        let side = anchor
            .closest(super::attrs::CARD_SIDE_SEL)
            .ok()??
            .get_attribute(super::attrs::CARD_SIDE)?;
        let side = match side.as_str() {
            "me" if anchor.closest(".discover-block").ok().flatten().is_some() => MatchSide::Me,
            "opp" => MatchSide::Opp,
            _ => return None,
        };
        let query = Query {
            side,
            entity: anchor.get_attribute(super::attrs::ENTITY_ID)?.parse().ok()?,
            card_id: anchor
                .get_attribute(super::attrs::CARD_ID)
                .unwrap_or_default(),
            started: match_started(ctx)?,
        };
        Some((query, anchor))
    }) {
        cancel_leave_timer();
        if EXCAVATE.with_borrow_mut(|slot| slot.take().is_some()) {
            let _ = with_state(|s| s.fixed_excavate = None);
        }
        ROW_HOVER.with_borrow_mut(|slot| {
            slot.take();
        });
        let placement = anchor_for_row(&anchor, false);
        let was_mem = with_state(|s| {
            s.hover_owner_panel = owner_panel_of(&anchor);
            s.hover_stage_id = source_stage_of(&anchor);
            s.hover_source_el = Some(anchor.clone());
            clear_mem_opp_hand_and_update_anchor(s, placement)
        })
        .unwrap_or(false);
        if was_mem {
            let same_query =
                QUERY.with_borrow(|slot| slot.as_ref().is_some_and(|(q, _)| q == &query));
            if same_query {
                super::promote_mem_opp_hover_to_ui();
            } else {
                super::clear_mem_opp_hover();
            }
        }
        sync_opponent(Some(query));
        return;
    }

    if let Some((row_hover, anchor)) = node.as_ref().and_then(|node| {
        let anchor = node
            .closest(
                ":is(#deck-panel, #opp-panel, #secret-cands, #arena-draft-panel, #arena-draft-stage, #bg-panel, #mulligan-stage, #discover-stage) [data-card-id]",
            )
            .ok()??;
        if anchor.has_attribute(super::attrs::OPP_HAND)
            || anchor.class_list().contains("bg-hero-row")
        {
            return None;
        }
        let card_id = anchor
            .get_attribute(super::attrs::CARD_ID)
            .filter(|id| !id.is_empty())?;
        let side = anchor
            .closest(super::attrs::CARD_SIDE_SEL)
            .ok()
            .flatten()
            .and_then(|el| el.get_attribute(super::attrs::CARD_SIDE))
            .and_then(|s| match s.as_str() {
                "me" => Some(MatchSide::Me),
                "opp" => Some(MatchSide::Opp),
                _ => None,
            })
            .or_else(|| {
                if anchor.closest("#secret-cands").ok().flatten().is_some() {
                    Some(MatchSide::Opp)
                } else {
                    Some(MatchSide::Me)
                }
            });
        let entity_id = anchor
            .get_attribute(super::attrs::ENTITY_ID)
            .and_then(|v| v.parse().ok());
        let context = match (side, match_started(ctx)) {
            (Some(side), Some(match_started_at)) => Some(CardQueryContext {
                side,
                entity_id,
                match_started_at,
            }),
            _ => None,
        };
        let opponent_row =
            anchor.has_attribute("data-opp-played") || anchor.has_attribute("data-opp-summoned");
        let card_name = anchor
            .get_attribute("data-card-name")
            .filter(|s| !s.is_empty())
            .or_else(|| {
                anchor
                    .query_selector(".name, .bg-offer-name, .bg-env-label")
                    .ok()
                    .flatten()
                    .and_then(|el| el.text_content())
            })
            .or_else(|| {
                anchor
                    .class_list()
                    .contains("bg-recent-card")
                    .then(|| anchor.text_content())
                    .flatten()
            })
            .map(|s| s.trim().to_owned())
            .unwrap_or_default();
        let cost = row_gem_cost(&anchor).or_else(|| {
            ctx.frame.deck.with_untracked(|d| {
                d.as_ref()?
                    .cards
                    .iter()
                    .find(|c| c.card_id == card_id)
                    .map(|c| c.cost)
            })
        });
        let premium = lookup_row_premium(ctx, side, &card_id, &anchor);
        Some((
            RowHover {
                card_id,
                card_name,
                cost,
                premium,
                context,
                opponent_row,
            },
            anchor,
        ))
    }) {
        cancel_leave_timer();
        if EXCAVATE.with_borrow_mut(|slot| slot.take().is_some()) {
            let _ = with_state(|s| s.fixed_excavate = None);
        }
        QUERY.with_borrow_mut(|slot| {
            slot.take();
        });
        let placement = anchor_for_row(&anchor, false);
        let was_mem = with_state(|s| {
            s.hover_owner_panel = owner_panel_of(&anchor);
            s.hover_stage_id = source_stage_of(&anchor);
            s.hover_source_el = Some(anchor.clone());
            clear_mem_opp_hand_and_update_anchor(s, placement)
        })
        .unwrap_or(false);
        if was_mem {
            super::clear_mem_opp_hover();
        }
        sync_row_hover(Some(row_hover));
        return;
    }

    arm_leave_bridge();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MemOppExitAction {
    RerenderDom,
    StyleOnly,
    None,
}

fn mem_opp_exit_action(
    was_mem: bool,
    has_opp_content: bool,
    anchor_changed: bool,
) -> MemOppExitAction {
    if was_mem && has_opp_content {
        MemOppExitAction::RerenderDom
    } else if anchor_changed {
        MemOppExitAction::StyleOnly
    } else {
        MemOppExitAction::None
    }
}

/// 离开炉石内对手手牌悬停并滑入悬浮层 UI 控件（`.ohm-chip` / `#opp-panel` / 计数器 / 行）时：
/// 即使 `Query` 与上一帧相同导致 `sync_opponent` 短路，也须立刻重绘 DOM 刷新 `data-scroll` / `data-bridged`。
fn clear_mem_opp_hand_and_update_anchor(
    s: &mut TooltipState,
    placement: Option<AnchorPlacement>,
) -> bool {
    let was_mem = std::mem::replace(&mut s.mem_opp_hand_active, false);
    let anchor_changed = s.opp_anchor != placement;
    if anchor_changed {
        s.opp_anchor = placement;
    }
    match mem_opp_exit_action(was_mem, s.has_opp_content(), anchor_changed) {
        MemOppExitAction::RerenderDom => render_pool_dom(s),
        MemOppExitAction::StyleOnly => update_pool_style(s),
        MemOppExitAction::None => {}
    }
    was_mem
}

pub(super) fn lookup_row_premium(
    ctx: OverlayCtx,
    side: Option<MatchSide>,
    card_id: &str,
    anchor: &Element,
) -> Option<i64> {
    if side == Some(MatchSide::Opp) && anchor.has_attribute("data-opp-played") {
        return ctx.frame.opp.with_untracked(|opp| {
            opp.as_ref()?
                .played
                .iter()
                .find(|c| c.card_id == card_id)
                .and_then(|c| c.premium)
                .filter(|&p| p > 0)
        });
    }
    if side == Some(MatchSide::Me) {
        return ctx.frame.deck.with_untracked(|deck| {
            deck.as_ref()?
                .cards
                .iter()
                .find(|c| c.card_id == card_id)
                .and_then(|c| c.premium)
                .filter(|&p| p > 0)
        });
    }
    None
}

fn matches_pinned_panel(panel: &PlayedPanel, target: &Element) -> bool {
    if panel.row == *target {
        return true;
    }
    let anchor = target
        .closest("[data-card-id], [data-opp-hand='1'][data-entity-id], [data-counter-pool='1']")
        .ok()
        .flatten();
    let Some(anchor) = anchor else {
        return false;
    };
    if anchor == panel.row {
        return true;
    }
    let eid = anchor
        .get_attribute(super::attrs::ENTITY_ID)
        .and_then(|v| v.parse::<i64>().ok());
    if let (Some(peid), Some(teid)) = (panel.entity_id, eid) {
        return peid == teid;
    }
    let cid = anchor
        .get_attribute(super::attrs::CARD_ID)
        .unwrap_or_default();
    !cid.is_empty() && !panel.card_id.is_empty() && cid == panel.card_id
}

fn matches_active_hover_card(s: &TooltipState, anchor: &Element) -> bool {
    if !s.has_opp_content() {
        return false;
    }
    let eid = anchor
        .get_attribute(super::attrs::ENTITY_ID)
        .and_then(|v| v.parse::<i64>().ok());
    if let Some(teid) = eid {
        if QUERY.with_borrow(|q| q.as_ref().is_some_and(|(q, _)| q.entity == teid)) {
            return true;
        }
    }
    let cid = anchor
        .get_attribute(super::attrs::CARD_ID)
        .unwrap_or_default();
    !cid.is_empty() && ROW_HOVER.with_borrow(|r| r.as_ref().is_some_and(|h| h.card_id == cid))
}

/// 在已持有 `TooltipState` 引用时判定是否抑制同一锚点上的 `#hm-tip` 气泡（避免 DOM 重绘期间重入借用 `STATE`）。
fn suppresses_tip_with(s: &TooltipState, target: &Element) -> bool {
    // 非卡牌子提示锚点（如发现条件「已满足」/「推荐」胶囊）始终允许显示独立 `#hm-tip`。
    if target.class_list().contains("discover-pill")
        || target.closest(".discover-pill").ok().flatten().is_some()
    {
        return false;
    }
    if target.has_attribute("data-counter-pool") {
        if let Some(panel) = s.played.as_ref() {
            return matches_pinned_panel(panel, target);
        }
        let key = target.get_attribute("data-counter").unwrap_or_default();
        return (s.opp_fetching || s.has_opp_content())
            && EXCAVATE.with_borrow(|slot| {
                slot.as_ref()
                    .and_then(|(id, _)| {
                        hm_contract::counters::SpecialCounterId::from_key(&key).map(|k| *id == k)
                    })
                    .unwrap_or(false)
            });
    }
    if target.has_attribute("data-opp-played") {
        if let Some(panel) = s.played.as_ref() {
            return matches_pinned_panel(panel, target);
        }
        let cid = target
            .get_attribute(super::attrs::CARD_ID)
            .unwrap_or_default();
        return !cid.is_empty()
            && ROW_HOVER.with_borrow(|r| r.as_ref().is_some_and(|h| h.card_id == cid));
    }
    if target.has_attribute(super::attrs::CARD_ID)
        && !target.class_list().contains("bg-hero-row")
        && target
            .closest("#bg-panel, #arena-draft-stage, #mulligan-stage, #discover-stage")
            .ok()
            .flatten()
            .is_some()
    {
        return s.played.as_ref().map_or_else(
            || matches_active_hover_card(s, target),
            |p| matches_pinned_panel(p, target),
        );
    }
    if target.class_list().contains("name") && target.has_attribute("data-tip-overflow") {
        if let Some(row) = target.closest(".row[data-card-id]").ok().flatten() {
            return s.played.as_ref().map_or_else(
                || matches_active_hover_card(s, &row),
                |p| matches_pinned_panel(p, &row),
            );
        }
    }
    let is_opp_hand_anchor =
        target.class_list().contains("ohm-chip") || target.has_attribute(super::attrs::OPP_HAND);
    if is_opp_hand_anchor {
        return s.played.as_ref().map_or_else(
            || matches_active_hover_card(s, target),
            |p| matches_pinned_panel(p, target),
        );
    }
    false
}

/// 当 `#hm-pool-tooltip` 已针对同一锚点（如计数徽章、对手已使用行、对手手牌胶囊或行、竞技场选牌框等）展示或在途请求中时，
/// 抑制同一元素上的重复 `#hm-tip` 气泡；无关卡牌与行内独立子锚点（`.discover-pill`、`.pct`、`.mark` 等）照常显示。
pub(in crate::overlay) fn suppresses_tip(target: &Element) -> bool {
    with_state_ref(|s| suppresses_tip_with(s, target)).unwrap_or(false)
}

#[component]
pub(in crate::overlay) fn PoolTooltip() -> AnyView {
    let ctx = crate::overlay::ctx::use_overlay();
    STATE.with_borrow_mut(|slot| *slot = Some(TooltipState::new(ctx)));
    let hover_ref = NodeRef::<leptos::html::Div>::new();
    hover_ref.on_load(move |el| {
        let el: Element = el.into();
        let _ = with_state(|s| {
            for ev_name in ["load", "error"] {
                let _ = el.add_event_listener_with_callback_and_bool(
                    ev_name,
                    s.error_cb.as_ref().unchecked_ref(),
                    true,
                );
            }
            s.hover_el = Some(el);
            render_pool_dom(s);
        });
    });
    crate::state::fx(move |previous: Option<Option<PoolEffectKey>>| {
        let key = ctx.state.with(|state| {
            state.as_ref().map(|state| PoolEffectKey {
                match_started_at: state.game.match_started_at,
                power_revision: state.overlay.as_ref().and_then(|vm| vm.power_revision),
                cards_revision: state.cards_db.revision,
                game_type: state.game.game_type.clone(),
                format_type: state.game.format_type.clone(),
                lang: state.lang.clone(),
                pool_scroll_binding: state.settings.pool_scroll_binding.clone(),
                assemble_pool_sort: state.settings.assemble_pool_sort,
            })
        });
        let lang_or_binding_changed = pool_effect_lang_or_binding_changed(previous.as_ref(), &key);
        let sort_changed = pool_effect_assemble_sort_changed(previous.as_ref(), &key);
        let echoed_sort = key.as_ref().map(|k| k.assemble_pool_sort);
        crate::state::on_key_change(previous, key, || {
            reconcile();
            refresh_played();
            if lang_or_binding_changed {
                let _ = with_state(|s| {
                    s.assemble_sort_override = None;
                    if s.hover_visible() || s.played.is_some() {
                        s.rendered_id = None;
                        render_pool_dom(s);
                    }
                });
            } else if sort_changed {
                let _ = with_state(|s| {
                    let was_echo = s.assemble_sort_override == echoed_sort;
                    s.assemble_sort_override = None;
                    if !was_echo && (s.hover_visible() || s.played.is_some()) {
                        render_pool_dom(s);
                    }
                });
            }
        })
    });
    crate::state::fx(move |_| {
        let _locked = ctx.frame.locked.get();
        let _peek = ctx.ui.peek.get();
        let _ = with_state(|s| {
            if s.hover_visible() || s.played.is_some() {
                render_pool_dom(s);
            }
        });
    });
    if ctx.solo.is_some() {
        let viewport = super::super::layout::use_viewport();
        crate::state::fx(move |_| {
            viewport.track();
            super::super::layout::on_frame(sync_played_anchor);
        });
    }
    let event = hm_contract::ipc::events::OVERLAY_POOL_HOLD;
    if let Err(err) =
        crate::bridge::listen_event_with(event, crate::value_de::val_bool, move |active| {
            let action = with_state(|s| {
                let transition = pool_hold_transition(s.hold_active, active);
                s.hold_active = active;
                match transition {
                    PoolHoldTransition::Unchanged => PoolHoldTransition::Unchanged,
                    PoolHoldTransition::Released => {
                        // 保留 `s.hover`/`s.hover_intel` 交给随后的 `close_hover()` 统一清空并 `render_pool_dom(s)`，
                        // 否则原生悬停松开按住键时 `close_hover()` 会误判 `!s.has_hover_groups()` 早退导致浮层卡死在 DOM 中。
                        s.hover_match = None;
                        s.dismissed = false;
                        PoolHoldTransition::Released
                    }
                    PoolHoldTransition::Engaged => {
                        render_pool_dom(s);
                        PoolHoldTransition::Engaged
                    }
                }
            })
            .unwrap_or(PoolHoldTransition::Unchanged);
            if action == PoolHoldTransition::Released {
                close_hover();
                super::invalidate_live_hover(ctx);
            }
        })
    {
        if err != crate::bridge::BridgeError::NoHost {
            leptos::logging::warn!("[hm-ui] {event}: {err}");
        }
    }
    if ctx.solo.is_none() {
        let event = hm_contract::ipc::events::OVERLAY_PLAYED_POOL_DISMISS;
        if let Err(err) = crate::bridge::listen_event_with(
            event,
            crate::value_de::val_played_pool_dismiss,
            move |(request, escape)| {
                handle_host_dismiss(request, escape);
            },
        ) {
            if err != crate::bridge::BridgeError::NoHost {
                leptos::logging::warn!("[hm-ui] {event}: {err}");
            }
        }
    }
    crate::state::fx(move |_| {
        let _ = (
            ctx.panel_shown(PanelName::Deck),
            ctx.panel_shown(PanelName::Opp),
            ctx.panel_shown(PanelName::Arena),
            ctx.panel_shown(PanelName::Bg),
            ctx.ui.hotkey_hidden.get(),
            ctx.frame.overlay.with(|o| {
                o.as_ref().map(|o| {
                    (
                        o.panels.arena_stage,
                        o.panels.mulligan_stage,
                        o.panels.secret_cands,
                        o.panels.opp_hand_markers,
                        o.trackers_in_background,
                    )
                })
            }),
        );
        let should_close = with_state_ref(|s| {
            let p = s.played.as_ref()?;
            let panel_gone = p.owner_panel.is_some_and(|owner| !ctx.panel_shown(owner));
            let stage_gone = p
                .source_stage
                .is_some_and(|stage_id| !stage_visible_in_dom(stage_id));
            Some(panel_gone || stage_gone)
        })
        .flatten()
        .unwrap_or(false);
        if should_close {
            close_played();
        }
    });
    on_cleanup(|| {
        cancel_leave_timer();
        let _ = STATE.try_with(|slot| {
            if let Some(mut s) = slot.borrow_mut().take() {
                if let Some(el) = s.hover_el.take() {
                    for ev_name in ["load", "error"] {
                        let _ = el.remove_event_listener_with_callback_and_bool(
                            ev_name,
                            s.error_cb.as_ref().unchecked_ref(),
                            true,
                        );
                    }
                }
            }
        });
        let _ = EXCAVATE.try_with(|slot| slot.replace(None));
        let _ = QUERY.try_with(|slot| slot.replace(None));
        let _ = ROW_HOVER.try_with(|slot| slot.replace(None));
    });
    view! { <div id="hm-pool-tooltip" hidden node_ref=hover_ref></div> }.into_any()
}

#[derive(Clone, PartialEq, Eq)]
struct PoolEffectKey {
    match_started_at: Option<i64>,
    power_revision: Option<u64>,
    cards_revision: u64,
    game_type: Option<String>,
    format_type: Option<String>,
    lang: String,
    pool_scroll_binding: String,
    assemble_pool_sort: AssemblePoolSort,
}

fn pool_effect_lang_or_binding_changed(
    previous: Option<&Option<PoolEffectKey>>,
    current: &Option<PoolEffectKey>,
) -> bool {
    match (previous.and_then(Option::as_ref), current.as_ref()) {
        (Some(prev), Some(curr)) => {
            prev.lang != curr.lang || prev.pool_scroll_binding != curr.pool_scroll_binding
        }
        _ => false,
    }
}

fn pool_effect_assemble_sort_changed(
    previous: Option<&Option<PoolEffectKey>>,
    current: &Option<PoolEffectKey>,
) -> bool {
    match (previous.and_then(Option::as_ref), current.as_ref()) {
        (Some(prev), Some(curr)) => prev.assemble_pool_sort != curr.assemble_pool_sort,
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PoolHoldTransition {
    Unchanged,
    Engaged,
    Released,
}

fn pool_hold_transition(prior: bool, active: bool) -> PoolHoldTransition {
    match (prior, active) {
        (true, true) | (false, false) => PoolHoldTransition::Unchanged,
        (false, true) => PoolHoldTransition::Engaged,
        (true, false) => PoolHoldTransition::Released,
    }
}

#[cfg(test)]
mod effect_guard_tests {
    use super::*;

    fn key(power_revision: Option<u64>, lang: &str, binding: &str) -> Option<PoolEffectKey> {
        Some(PoolEffectKey {
            match_started_at: Some(100),
            power_revision,
            cards_revision: 1,
            game_type: Some("GT_RANKED".to_owned()),
            format_type: Some("FT_STANDARD".to_owned()),
            lang: lang.to_owned(),
            pool_scroll_binding: binding.to_owned(),
            assemble_pool_sort: AssemblePoolSort::Appearance,
        })
    }

    #[test]
    fn power_revision_ticks_do_not_force_static_dom_rebuild() {
        let prev = key(Some(1), "zh-CN", "Alt");
        let next = key(Some(2), "zh-CN", "Alt");
        assert!(!pool_effect_lang_or_binding_changed(Some(&prev), &next));
        assert!(!pool_effect_lang_or_binding_changed(None, &prev));
        assert!(pool_effect_lang_or_binding_changed(
            Some(&prev),
            &key(Some(2), "en-US", "Alt")
        ));
        assert!(pool_effect_lang_or_binding_changed(
            Some(&prev),
            &key(Some(1), "zh-CN", "Mouse4")
        ));
        let mut sorted = prev.clone();
        if let Some(ref mut k) = sorted {
            k.assemble_pool_sort = AssemblePoolSort::PickRate;
        }
        assert!(!pool_effect_lang_or_binding_changed(Some(&prev), &sorted));
        assert!(pool_effect_assemble_sort_changed(Some(&prev), &sorted));
    }

    #[test]
    fn duplicate_hold_events_are_no_ops() {
        assert_eq!(
            pool_hold_transition(false, false),
            PoolHoldTransition::Unchanged
        );
        assert_eq!(
            pool_hold_transition(true, true),
            PoolHoldTransition::Unchanged
        );
        assert_eq!(
            pool_hold_transition(false, true),
            PoolHoldTransition::Engaged
        );
        assert_eq!(
            pool_hold_transition(true, false),
            PoolHoldTransition::Released
        );
    }

    #[test]
    fn native_view_id_distinguishes_cards_and_entities_within_same_match() {
        let a = hash_native_view(Some(1700), "CS2_029", Some(11));
        let b = hash_native_view(Some(1700), "CS2_032", Some(12));
        let a_copy = hash_native_view(Some(1700), "CS2_029", Some(15));
        assert_ne!(a, b);
        assert_ne!(a, a_copy);
        assert_eq!(a & (3_u64 << 62), 1_u64 << 62);
    }

    #[test]
    fn native_view_id_distinguishes_matches_and_none_entity() {
        let m1 = hash_native_view(Some(1700), "CS2_029", None);
        let m2 = hash_native_view(Some(1701), "CS2_029", None);
        let with_ent = hash_native_view(Some(1700), "CS2_029", Some(0));
        assert_ne!(m1, m2);
        assert_ne!(m1, with_ent);
        assert_eq!(m1 & (3_u64 << 62), 1_u64 << 62);
    }

    #[test]
    fn with_state_ref_skips_cleanly_while_state_mutably_borrowed() {
        STATE.with(|cell| {
            let _guard = cell.borrow_mut();
            assert!(with_state_ref(|_| true).is_none());
            assert!(!has_pinned_pool());
            assert!(current_ctx().is_none());
            assert!(find_pool_card_lite("BE_500").is_none());
        });
    }

    #[test]
    fn mem_opp_hand_exit_forces_dom_rerender_even_when_anchor_is_unchanged() {
        assert_eq!(
            mem_opp_exit_action(true, true, false),
            MemOppExitAction::RerenderDom
        );
        assert_eq!(
            mem_opp_exit_action(true, true, true),
            MemOppExitAction::RerenderDom
        );
        assert_eq!(
            mem_opp_exit_action(true, false, true),
            MemOppExitAction::StyleOnly
        );
        assert_eq!(
            mem_opp_exit_action(true, false, false),
            MemOppExitAction::None
        );
        assert_eq!(
            mem_opp_exit_action(false, true, true),
            MemOppExitAction::StyleOnly
        );
        assert_eq!(
            mem_opp_exit_action(false, true, false),
            MemOppExitAction::None
        );
    }

    #[test]
    fn close_hover_clears_state_before_reentrant_synergy_cleanup_no_ui_busy_deadlock() {
        // R16-D5-01：验证关闭悬停时必须先清空 QUERY/ROW_HOVER/EXCAVATE 并释放 STATE 清理，
        // 再撤销协同高亮，防止重入 hover_opp_hand_from_memory 写入 QUERY 后被滞后的 STATE 清理抹掉 mem_opp_hand_active。
        QUERY.with_borrow_mut(|slot| {
            *slot = Some((
                Query {
                    side: MatchSide::Opp,
                    entity: 77,
                    card_id: "CS2_029".into(),
                    started: 1,
                },
                std::rc::Rc::new(CardPreview::default()),
            ));
        });
        ROW_HOVER.with_borrow_mut(|slot| {
            *slot = Some(RowHover {
                card_id: "CS2_029".into(),
                card_name: "Fireball".into(),
                cost: Some(4),
                premium: None,
                context: None,
                opponent_row: false,
            });
        });
        close_hover();
        assert!(QUERY.with_borrow(Option::is_none));
        assert!(ROW_HOVER.with_borrow(Option::is_none));
        assert!(EXCAVATE.with_borrow(Option::is_none));
    }

    #[test]
    fn escape_dedup_suppresses_double_pop_within_window_only() {
        assert!(escape_dedup_allows(0.0, 1000.0));
        assert!(!escape_dedup_allows(1000.0, 1000.0));
        assert!(!escape_dedup_allows(1000.0, 1079.9));
        assert!(escape_dedup_allows(1000.0, 1080.0));
        assert!(escape_dedup_allows(1000.0, 1200.0));
        // 时钟回拨不应永久吞掉 Escape
        assert!(escape_dedup_allows(2000.0, 1500.0));
    }
}
