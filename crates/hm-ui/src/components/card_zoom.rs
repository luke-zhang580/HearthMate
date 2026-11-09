//! 卡牌大图：主窗与悬浮层共用的悬停、详情、钉住及侧栏展示。
//!
//! 主窗弹层根为 #main-card-pop：
//! 优先在锚点右侧落位，空间不足时翻到左侧，再按视口边距夹取坐标；
//! 悬停 250 ms 出图、键盘聚焦立即出图；Ctrl 切换钉住 / 关闭、按住 Ctrl 移开即钉住、点固定胶囊关闭；
//! 点关联卡把大图换成那张牌并钉住（锚点不变）；滚动时未钉住收起、已钉住跟随锚点；切页收起；
//! 帧到达后核对锚点身份并重新定位。
//!
//! 内容次序为 .pop-side（来源、衍生物、动态关联与生成池）在
//! `.pop-main`（`.pop-art > img` + 固定胶囊 `.pop-pin-hint` + 说明句 `.pop-pin-note`）之前；
//! 卡图回退链走 `super::card_art_pop_urls`，品质与普通图都由宿主协议回源。
//!
//! 悬停事件委托到 document，主窗只处理 #content 内的锚点，
//! 所以壳只需挂一次 `CardZoomHost`，各页的 `CardRow` 不用绑任何事件。
//! 程序化入口是 `show_card_zoom` / `hide_card_zoom`。
//!
//! **两个宿主**：主窗 [`CardZoomHost`]（`#main-card-pop`，签名与 DOM 不变）与悬浮层
//! OverlayCardZoomHost（#card-pop）通过 overlay_host 提供悬浮层专用行为：偏左落位、
//! 裁高分页、离开保护、可能的牌与纯池锚点、点击行钉住、穿透窗口的 Ctrl 状态处理、
//! 卡图加载后重定位、锚点丢失时收起、meta 行、高亮回调与文字模式。两窗共用会话、
//! 事件 / 视图；悬浮层的差异只经会话里的 [`overlay_host::OverlayHost`]（函数指针表 + 悬浮层自己的信号）进来，
//! 而它只由 `OverlayCardZoomHost` 装进会话——悬浮层专属代码不在主窗包的调用图里（链接期剥掉），主窗包只多出几处
//! `Option` 判断与间接调用。

mod overlay_host;

mod placement;
#[cfg(test)]
use placement::{card_pop_position, place_changes, place_step};
use placement::{position_now, viewport_size};

mod pool;
use pool::{branch_label, gen_pool_browser};
#[cfg(test)]
use pool::{
    gen_pool_cost_key, gen_pool_empty_key, gen_pool_heading_key, gen_pool_page_clamp,
    gen_pool_page_count, gen_pool_page_range, gen_pool_query_match, gen_pool_stat_match,
    key_or_raw, mech_label, pool_cost_chips, pool_filter, pool_mech_chips, pool_stat_chips,
    pool_types,
};

mod session;
use session::{
    anchor_matches_card, anchor_meta, anchor_query, anchor_side, clear_card_session,
    current_locale, detail_source, is_pinned, load_details, overlay, pop_sel, pop_visible,
    query_current, refresh_details, set_if_ne, set_pinned, store, with_session,
};
#[cfg(test)]
use session::{detail_with_tree, forget_anchor, parse_int_prefix};
pub(crate) use session::{fetch_details, refresh_gameplay_card_zoom};

mod events;
use events::{
    anchor_at_point, anchor_in_container, attr_value_safe, clear_hover_timer, element_of,
    find_anchor_any, install_listeners, is_editable, listen, on_pop_click, on_pop_leave,
    pop_element, take_pending_anchor,
};

mod view;
#[cfg(test)]
use view::{
    block_title_key, drawpool_branches, dynamic_empty_ok, dynamic_title_key, dynamic_visible,
    empty_key, listed_empty_key, oracle_pop_keys, pop_fallback_text, pop_rel_gallery_cols,
    related_hidden_count, related_split, split_pinned_hint,
};
use view::{
    dynamic_section, has_dynamic_blocks, has_side_blocks, hidden_count, main_view, pin_chrome,
    pop_art, pop_class, pop_rel_group, ready_detail, related_section, side_view,
};

use std::cell::RefCell;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use hm_contract::ipc::IpcReply;
use hm_contract::types::{
    AffectKind, CardDetailVM, CardLiteVM, CardQueryContext, DynamicRelatedBranchVM,
    DynamicRelatedKind, DynamicRelatedVM, Lang, MatchSide, OracleKind, PoolSource,
};
use leptos::either::Either;
use leptos::prelude::*;
use serde::Serialize;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{
    DomRect, Element, Event, EventTarget, FocusEvent, HtmlElement, KeyboardEvent, MouseEvent, Node,
};

use super::{art_locale, card_art_pop_urls, card_art_render_urls, premium_tier};
use crate::bridge::document;
use crate::i18n::Tr;
use overlay_host::OverlayHost;
pub(crate) use overlay_host::{
    close_text_pop, open_text_pop, text_pop_is_open, OverlayCardZoomHost, OverlayZoomCfg,
};

/// 主窗弹层根选择器 #main-card-pop；
/// 元素本身经 `ZoomStore::pop_ref` 取，不按 id 查（壳若另留一个同 id 的静态节点也不会量错元素）。
/// 悬浮层是 `#card-pop`（[`overlay_host::POP_SEL`]），按会话里的宿主种类取（[`pop_sel`]）。
const POP_SEL: &str = "#main-card-pop";
/// 能唤出大图的锚点。
const ANCHOR_SEL: &str = "[data-card-id],[data-possible-pool]";
/// 纯池子锚点（只有「可能的牌」、没有卡面身份）在会话里的占位身份：
/// `hover_card_id` 参与可见性 / 找回判定，空串会让弹层「显示着却判定为不可见」。
const POOL_ONLY_CARD_ID: &str = "__pool_only__";
/// 主窗悬停容器 #content，不存在时回退 body。
const CONTENT_ID: &str = "content";
/// 主窗重建后找回锚点的范围，仅限当前页签。
const ACTIVE_TAB_SEL: &str = ".tab.active";
/// 鼠标悬停 250 毫秒后出图。
const HOVER_DELAY: Duration = Duration::from_millis(250);
/// 相关卡上限 / 生成池每页。
const POP_REL_MAX: usize = 16;
const GEN_PAGE: usize = 16;
/// 收藏式网格最多 4 列。
const GALLERY_MAX_COLS: usize = 4;
/// 弹层与锚点的间隔为 10 像素，视口边距为 8 像素。
const POP_GAP: f64 = 10.0;
const POP_MARGIN: f64 = 8.0;
/// 隐藏等原因导致尺寸不可测时使用的宽高兜底值。
const POP_W_FALLBACK: f64 = 270.0;
const POP_H_FALLBACK: f64 = 360.0;
/// 首帧未到达时的默认卡图语言。
const DEFAULT_LOCALE: &str = "zhCN";
/// 宿主命令（通道 `get-card-details`）。
const DETAILS_CMD: &str = "get_card_details";

/* ───────────────────────── 纯函数（原生单测） ───────────────────────── */

/// 弹层落位输入：锚点、弹层尺寸、视口与优先侧。
#[derive(Clone, Copy, Debug, PartialEq)]
struct PopPlacement {
    /// 悬浮层优先左侧，主窗优先右侧
    prefer_left: bool,
    anchor_left: f64,
    anchor_right: f64,
    anchor_top: f64,
    pop_w: f64,
    pop_h: f64,
    inner_w: f64,
    inner_h: f64,
    gap: f64,
    margin: f64,
}

/// 同上，按分支：宿主确定在这一支里的隐藏牌。
fn branch_hidden_count(branch: &DynamicRelatedBranchVM) -> Option<i64> {
    branch.unknown_count.filter(|n| *n > 0)
}

/// 预言类区块的两个键。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OracleKeys {
    title: &'static str,
    empty: &'static str,
}

/// 生成池筛选状态：费用、类型、身材、机制与查询词。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct PoolFilter {
    query: String,
    cost: Option<String>,
    kind: Option<String>,
    atk: Option<String>,
    hp: Option<String>,
    mech: Option<String>,
}

/* ───────────────────────── 宿主环境 ───────────────────────── */

/// 卡牌大图宿主的种类：主窗 `#main-card-pop` / 悬浮层 `#card-pop`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ZoomHostKind {
    Main,
    Overlay,
}

/// 宿主环境：两窗各自的取词、卡图语言与帧节拍。悬浮层由 `overlay::zoom::OverlayZoom`
/// 从 `OverlayCtx` 构造后交给 [`OverlayCardZoomHost`]；主窗 [`CardZoomHost`] 签名不变、内部直接读 `AppCtx`
/// （帧跟随照旧订阅整帧信号，不经这里）。
#[derive(Clone, Copy)]
pub(crate) struct ZoomEnv {
    pub tr: Tr,
    /// 卡图语言段（`art_locale`）的来源：本窗口帧里的 `lang`
    pub lang: Signal<String>,
    pub cards_revision: Signal<u64>,
    pub match_started_at: Signal<Option<i64>>,
    /// 帧到达（seq 变化）后找回锚点 / 重新定位
    pub frame_tick: Signal<i64>,
    /// 帧内容纪元（不订阅；只换 seq 的同内容帧不变）：跟帧核对的早退键（悬浮层传 `content_epoch`）
    pub frame_key: fn() -> u32,
    pub kind: ZoomHostKind,
}

/* ───────────────────────── 状态 ───────────────────────── */

/// 正在显示的那张牌。每次 show 都整体写入（`RwSignal::set` 不比较、必通知），`.pop-main` 随之重建，
/// 以新卡面状态触发 .pop-main 的重新构建。
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    card_id: String,
    premium: u8,
    /// 锚点行上读到的卡名 / 费用（卡图全失败时的文字兜底，详情到达前的 alt）
    row_name: String,
    row_cost: String,
    locale: &'static str,
    /// 纯池锚点不显示 .pop-main，只展示可能的牌；主窗不启用这种锚点。
    pool_only: bool,
}

/// 详情请求的三态；未返回或失败时仅保留卡面。
#[derive(Clone, Debug)]
enum Detail {
    Pending,
    Failed,
    Ready(Arc<CardDetailVM>),
}

/// 弹层的响应式状态（`Copy`，事件回调与异步任务里都能用）。
#[derive(Clone, Copy)]
struct ZoomStore {
    pop_ref: NodeRef<leptos::html::Div>,
    shown: RwSignal<Option<Shown>>,
    detail: RwSignal<Detail>,
    pinned: RwSignal<bool>,
    /// 本窗口帧里的 `lang`（只在 show 时不订阅地读一次，定卡图语言段）
    lang: Signal<String>,
    cards_revision: Signal<u64>,
    match_started_at: Signal<Option<i64>>,
    tr: Tr,
    kind: ZoomHostKind,
}

/// 锚点矩形（只留落位要用的三条边）。
#[derive(Clone, Copy, Debug, PartialEq)]
struct AnchorBox {
    left: f64,
    right: f64,
    top: f64,
}

/// 会话包含悬停计时、当前卡牌、锚点、请求代次与指针状态。
/// DOM 引用不满足信号的 Send 约束，保存在窗口线程的局部会话中。
#[derive(Default)]
struct Session {
    store: Option<ZoomStore>,
    listening: bool,
    hover_timer: Option<crate::timers::Timer>,
    hover_card_id: Option<String>,
    /// 定位锚点（悬停的行）；程序化入口只给矩形时为 `None`
    anchor: Option<Element>,
    /// 锚点最近一次的矩形（锚点脱离 DOM 时按它定位；程序化入口只有它）
    anchor_box: Option<AnchorBox>,
    anchor_card_id: Option<String>,
    /// 逐张手牌的身份，避免位置复用或同名牌把浮窗接到另一张上。
    anchor_entity_id: Option<String>,
    anchor_side: Option<MatchSide>,
    query: Option<CardQueryContext>,
    /// 委托路径把行元素先放这里，再经 `show_card_zoom` 取走
    pending_anchor: Option<Element>,
    show_seq: u64,
    details_source: Option<(String, u64)>,
    details_pin_after: bool,
    /// 最近一次写进 `detail` 的回包原树：同一张牌刷新回来的内容没变就不再写（写了侧栏整块重建，生成池浏览器的分支 /
    /// 筛选 / 页码 / 搜索词随之回到初值）
    details_tree: Option<serde_json::Value>,
    pointer_focus: bool,
    /// 上次落位写进弹层的 (left, top)（数值，[`place_pop`] 同值不写用）；会话清空（收起 / 文字浮窗接管）时作废
    placed: Option<(f64, f64)>,
    /// 悬浮层差异（只有 [`OverlayCardZoomHost`] 装；主窗为 `None`）
    ovl: Option<OverlayHost>,
}

thread_local! {
    static SESSION: RefCell<Session> = RefCell::new(Session::default());
}

/* ───────────────────────── DOM 小工具 ───────────────────────── */

/// 锚点行上的卡面信息：行内 `.name` / `.gem` 优先，其次 dataset，最后 cardId。
struct AnchorMeta {
    name: String,
    cost: String,
    premium: u8,
}

/* ───────────────────────── 会话动作：显示、隐藏与跟随 ───────────────────────── */

/// 完整隐藏大图；悬浮层额外清文字模式、可能的牌与 meta，再调用隐藏回调清高亮。
fn zoom_hide() {
    if clear_card_session().is_none() {
        return;
    }
    if let Some(o) = overlay() {
        (o.ops.on_hide)(&o);
    }
}

/// 大图显示且未钉住时钉住，已钉住时关闭。
fn toggle_pin_or_hide() {
    if !pop_visible() {
        return;
    }
    if is_pinned() {
        zoom_hide();
    } else {
        set_pinned(true);
    }
}

/// 锚点身份不变就跟随；被重建或复用后按 cardId 找回，都找不到才收起。
/// 程序化入口只给矩形时没有可找回的行，保持原位。
fn zoom_reconcile() {
    if !pop_visible() {
        return;
    }
    if store().is_some_and(|st| !with_session(|s| query_current(st, s.query.as_ref()))) {
        zoom_hide();
        return;
    }
    let (anchor, key, entity_id, side, rect_only) = with_session(|s| {
        (
            s.anchor.clone(),
            s.anchor_card_id.clone().or_else(|| s.hover_card_id.clone()),
            s.anchor_entity_id.clone(),
            s.anchor_side,
            s.anchor.is_none() && s.anchor_box.is_some(),
        )
    });
    let live = anchor
        // 手牌按位置复用行节点；节点仍在不代表它仍是原来那张牌。
        .filter(|a| anchor_matches_card(a, key.as_deref(), entity_id.as_deref(), side))
        .or_else(|| {
            key.as_deref()
                .and_then(|key| find_anchor_any(key, entity_id.as_deref(), side))
        });
    match live {
        Some(row) => {
            with_session(|s| s.anchor = Some(row));
            position_now();
        }
        None if rect_only => position_now(),
        None => zoom_hide(),
    }
}

struct ShowReq {
    card_id: String,
    anchor: Option<Element>,
    anchor_box: Option<AnchorBox>,
    /// 点关联卡：换牌不换锚点
    retain_anchor: bool,
    /// 详情落定后将大图钉住。
    pin_after: bool,
}

/// 先同步设置卡面，再异步补详情；迟到的旧请求按代次丢弃。
fn zoom_show(req: ShowReq) {
    let Some(st) = store() else {
        return;
    };
    let ovl = overlay();
    // 没有卡面身份的锚点：悬浮层铺「可能的牌」；主窗没有这个池，收起
    if req.card_id.is_empty() || req.card_id == POOL_ONLY_CARD_ID {
        match ovl {
            Some(o) => (o.ops.show_pool_only)(&o, req),
            None => zoom_hide(),
        }
        return;
    }
    let ShowReq {
        card_id,
        anchor,
        anchor_box,
        retain_anchor,
        pin_after,
    } = req;
    if let Some(o) = ovl {
        (o.ops.begin_show)(&o, anchor.as_ref(), retain_anchor);
    }
    let meta = if retain_anchor {
        AnchorMeta::bare(&card_id)
    } else {
        anchor_meta(anchor.as_ref(), &card_id)
    };
    let query = if retain_anchor {
        with_session(|s| s.query.clone()).map(|mut q| {
            q.entity_id = None;
            q
        })
    } else {
        anchor_query(anchor.as_ref(), st)
    };
    let seq = with_session(|s| {
        s.query = query;
        s.show_seq += 1;
        s.details_source = detail_source(st);
        s.details_pin_after = pin_after;
        s.hover_card_id = Some(card_id.clone());
        if !retain_anchor {
            s.anchor_side = anchor.as_ref().and_then(anchor_side);
            s.anchor_entity_id = anchor
                .as_ref()
                .and_then(|a| a.get_attribute("data-entity-id"));
            s.anchor = anchor;
            s.anchor_box = anchor_box;
            s.anchor_card_id = Some(card_id.clone());
        }
        s.show_seq
    });
    st.detail.set(Detail::Pending);
    st.shown.set(Some(Shown {
        card_id: card_id.clone(),
        premium: meta.premium,
        row_name: meta.name,
        row_cost: meta.cost,
        locale: current_locale(st),
        pool_only: false,
    }));
    // 渲染在微任务里落 DOM，rAF 回调早于绘制：量到的是新内容、首帧就在正确位置
    request_animation_frame(position_now);
    leptos::task::spawn_local(load_details(st, card_id, meta.premium, seq, pin_after));
}

/// get-card-details 的具名请求：cardId、premium 与可选对局 context。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CardDetailsArgs {
    card_id: String,
    premium: u8,
    context: Option<CardQueryContext>,
}

/* ───────────────────────── 公开入口 ───────────────────────── */

/// 在 `anchor` 旁显示 `card_id` 的大图（主窗靠右、悬浮层偏左，放不下翻边）。
///
/// 悬停委托也走这里；程序化调用时按矩形中心找对应的行（找到就读它的卡名 / 费用 / 品质并在帧到达后
/// 跟随它），找不到就按矩形定位、帧到达时保持原位。宿主未挂载时什么也不做。
pub fn show_card_zoom(card_id: &str, anchor: DomRect) {
    let row = take_pending_anchor(card_id).or_else(|| anchor_at_point(&anchor, card_id));
    zoom_show(ShowReq {
        card_id: card_id.to_owned(),
        anchor: row,
        anchor_box: Some(AnchorBox::of(&anchor)),
        retain_anchor: false,
        pin_after: false,
    });
}

/// 收起大图（含钉住态；悬浮层连文字模式一起收）。
pub fn hide_card_zoom() {
    zoom_hide();
}

/// 当前是否有卡牌会话；悬浮层内存读卡在已有卡牌会话时不接管，
/// 壳在 Alt 窥视退出 / 面板分离翻转时据此决定要不要收起。
pub(crate) fn card_zoom_active() -> bool {
    with_session(|s| s.hover_card_id.is_some())
}

/// 是否已钉住：协同高亮重涂时决定要不要 `.synergy-locked`。
pub(crate) fn card_zoom_pinned() -> bool {
    is_pinned()
}

/// 找回锚点并重新落位：悬浮层壳在本地重建（不经宿主帧的面板 DOM 增删）后经
/// `overlay::zoom::reconcile_card_pop` 调；宿主帧路径各宿主按帧节拍自己调。
pub(crate) fn reconcile_card_zoom() {
    zoom_reconcile();
}

/* ───────────────────────── 文档事件委托与窗口按键 ───────────────────────── */

/* ───────────────────────── 视图 ───────────────────────── */

/// 生成池借用当前详情；每个半段只记录索引，避免复制候选、分支和完整组件表。
#[derive(Clone)]
struct PoolData {
    detail: Arc<CardDetailVM>,
    part: Option<usize>,
}

/// 生成池浏览器的三个信号。
#[derive(Clone, Copy)]
struct PoolCtl {
    branch: RwSignal<usize>,
    filter: RwSignal<PoolFilter>,
    page: RwSignal<usize>,
}

/// 建弹层状态并登记进会话（两个宿主共用）：`ovl` 是悬浮层差异，主窗传 `None`。组件卸载时清会话，
/// 文档级监听器常驻（闸门保留），之后的事件因 store 为空而空转。
fn mount_store(
    tr: Tr,
    lang: Signal<String>,
    cards_revision: Signal<u64>,
    match_started_at: Signal<Option<i64>>,
    kind: ZoomHostKind,
    ovl: Option<OverlayHost>,
) -> ZoomStore {
    let st = ZoomStore {
        pop_ref: NodeRef::new(),
        shown: RwSignal::new(None),
        detail: RwSignal::new(Detail::Pending),
        pinned: RwSignal::new(false),
        lang,
        cards_revision,
        match_started_at,
        tr,
        kind,
    };
    with_session(|s| {
        s.store = Some(st);
        s.ovl = ovl;
    });
    on_cleanup(|| {
        // 组件已卸载，线程局部状态不可用时无须继续清理。
        let _ = SESSION.try_with(|cell| {
            if let Ok(mut s) = cell.try_borrow_mut() {
                // 监听器常驻（闸门保留），其余会话清空；之后的事件因 store 为空而空转
                let listening = s.listening;
                *s = Session {
                    listening,
                    ..Session::default()
                };
            }
        });
    });
    install_listeners();
    Effect::new(move |prev: Option<(String, u64)>| {
        let source = (lang.get(), cards_revision.get());
        if prev.as_ref() != Some(&source) {
            if prev.is_some() {
                if let Some(o) = overlay() {
                    (o.ops.invalidate_details)(&o);
                }
            }
            refresh_details(st, source.clone());
        }
        source
    });
    st
}

/// 主窗壳挂载一次的卡牌大图宿主，位于 #content 之外。
#[component]
pub fn CardZoomHost() -> impl IntoView {
    let app = crate::app::use_app();
    let state = app.state;
    // 显示卡图时读取语言；首帧前为空，art_locale 回退 zhCN。
    let lang = Signal::derive(move || {
        state.with(|s| s.as_ref().map(|s| s.lang.clone()).unwrap_or_default())
    });
    let cards_revision =
        Memo::new(move |_| state.with(|s| s.as_ref().map_or(0, |s| s.cards_db.revision)));
    let st = mount_store(
        app.tr,
        lang,
        cards_revision.into(),
        Signal::derive(|| None),
        ZoomHostKind::Main,
        None,
    );
    // 切页主动收起，避免原页面卸载未触发 mouseout 而残留大图。
    let tab = app.tab;
    Effect::new(move |prev: Option<()>| {
        tab.track();
        if prev.is_some() {
            hide_card_zoom();
        }
    });
    // 帧到达、页面更新后核对并跟随锚点。
    Effect::new(move |prev: Option<()>| {
        state.track();
        if prev.is_some() {
            request_animation_frame(zoom_reconcile);
        }
    });
    let pop_cls = move || {
        let visible = st.shown.with(Option::is_some);
        let pinned = st.pinned.get();
        let related = st.detail.with(|d| match d {
            Detail::Ready(det) => has_side_blocks(det),
            Detail::Pending | Detail::Failed => false,
        });
        pop_class(visible, pinned, related)
    };
    view! {
        <div
            id="main-card-pop"
            node_ref=st.pop_ref
            class=pop_cls
            on:mouseleave=move |ev| on_pop_leave(&ev)
            on:click=move |ev| on_pop_click(&ev)
        >
            {side_view(st)}
            {main_view(st)}
        </div>
    }
}

#[cfg(test)]
#[path = "card_zoom_tests.rs"]
mod tests;
