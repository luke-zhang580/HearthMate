//! 悬浮层卡牌大图宿主 `#card-pop`（WASM 批 4 O-07b，w4-zoom）：TS `overlay.ts` `createOverlayCardPop` 的选项
//! （1700–1730）、`findCardRow`（1590）、`fitPopToViewport` / `positionPop`（1760–1840），`shared/cardPop.ts` 里
//! 悬浮层配置走的分支（`guardPopLeave`、`possiblePool` / `showPoolOnly`、`clickToPin`、`mouseCtrlPin`、`asyncArt`、
//! `hideWhenDetailAnchorLost`、`buildMetaLine`、`onDetails` / `onPinChange` / `onHide`、`genPoolSearch`），以及
//! `shared/cardPopText.ts` 的文字模式（工具条图例使用这个弹层，外部代码不直接写 `#card-pop`）。
//!
//! 与主窗共用父模块的会话、事件委托与视图；这里的函数只经 [`OverlayHost::ops`]（静态函数指针表 [`OPS`]）被父模块
//! 调到，而 `OPS` 只在 [`OverlayCardZoomHost`] 里被引用——主窗包的调用图里没有本文件的代码。
//! 协同高亮 / meta 行 / 悬停容器表这几样要读悬浮层帧或几何常量，由 `overlay::zoom` 经 [`OverlayZoomCfg`] 注入。
//!
//! 与 TS 的差异：
//! - 文字浮窗打开时清空卡图会话（TS 只换 DOM、控制器状态照留，之后一帧 `reconcile` 会把文字浮窗挪回旧卡牌行旁）；
//!   协同高亮照 TS 留到文字浮窗收起（`hide_text_pop` → 完整 hide → `onHide`）才清。
//! - 图例让位（TS `releaseLegend`：指针落到卡牌锚点就摘 `.text-mode`）不单做：卡图 250 ms 后接管时文字浮窗整体撤掉。
//! - `data-possible-json` 里解不出的单项跳过（TS 原样塞进网格）；整组都解不出时退回创建者 `related`。

use std::cell::Cell;
use std::sync::Arc;

use hm_contract::types::{CardDetailVM, CardLiteVM};
use leptos::prelude::*;
use serde_json::Value;
use wasm_bindgen::JsCast;
use web_sys::{DomRect, Element, Event, HtmlElement, KeyboardEvent, MouseEvent, Node};

use super::{
    attr_value_safe, clear_card_session, clear_hover_timer, current_locale, document,
    dynamic_section, element_of, has_side_blocks, head, is_editable, is_pinned, listen,
    mount_store, on_pop_click, on_pop_leave, pop_art, pop_class, pop_element, pop_rel_group,
    pop_visible, position_now, ready_detail, related_section, set_if_ne, set_pinned, store,
    toggle_pin_or_hide, viewport_size, with_session, zoom_hide, zoom_reconcile, zoom_show,
    AnchorBox, Detail, ShowReq, Shown, ZoomEnv, ZoomStore, POOL_ONLY_CARD_ID, POP_REL_MAX,
};
use crate::components::js_number_text;
use crate::i18n::Tr;

/// 悬浮层弹层根（`overlay.html` 的 `<div id="card-pop" class="hidden">`，TS `popSelector: '#card-pop'`）。
pub(super) const POP_SEL: &str = "#card-pop";
/// 裁高的视口余量（TS `fitPopToViewport`：`innerHeight - 16`）。
const FIT_VIEWPORT_PAD: f64 = 16.0;
/// 裁行时行高量不到的兜底：收藏式网格 140、卡条 26；网格 gap 3（TS 同名字面量）。
const FIT_ROW_FALLBACK_GALLERY: f64 = 140.0;
const FIT_ROW_FALLBACK_STRIP: f64 = 26.0;
const FIT_GRID_GAP: f64 = 3.0;
/// 估算误差校正轮最多再删几行（TS `fitPopExtraRows` 缺省 `maxRows = 8`）。
const FIT_EXTRA_MAX_ROWS: f64 = 8.0;
/// 卡图 `max-height` 的起点 / 下限 / 步进（vh，TS `popArtMaxHeightVh` 缺省值）。
const ART_START_VH: f64 = 52.0;
const ART_MIN_VH: f64 = 16.0;
const ART_STEP_VH: f64 = 6.0;

/* ───────────────────────── 对外类型 ───────────────────────── */

/// 悬浮层配置（`overlay::zoom::OverlayZoom` 构造；TS `createOverlayCardPop` 里读悬浮层帧 / 几何表的那几项）。
#[derive(Clone, Copy)]
pub(crate) struct OverlayZoomCfg {
    /// 生成池浏览器带搜索框（TS `genPoolSearchEnabled(soloPanel)`：只在独立面板窗）
    pub gen_pool_search: bool,
    /// 节点在不在悬停容器里（TS `OVERLAY_HOVER_CONTAINERS` 逐项 `bindHoverContainer`）
    pub hover_root: fn(&Node) -> bool,
    /// 详情到达（TS `onDetails` → `popSynergy.note`）：cardId、详情、锚点 `data-possible-ids`、当前是否钉住
    pub on_details: fn(&str, &CardDetailVM, &str, bool),
    /// 详情来源变更或开始新请求：清理旧详情的协同缓存。
    pub on_details_invalidated: fn(),
    /// 钉住态变化（TS `onPinChange` → `popSynergy.setLocked`）
    pub on_pin_change: fn(bool),
    /// 收起（TS `onHide`：清协同高亮与内存悬停缓存）
    pub on_hide: fn(),
    /// 弹层底部 meta 行文案（TS `buildPopMetaLine`；无数据 `None`）
    pub meta_line: fn(&str) -> Option<String>,
}

/// 文字模式正文（TS `cardPopText.ts` 的模板）：`Rows` 由调用方在宿主 owner 下渲染（工具条图例）。
#[derive(Clone, Copy)]
pub(crate) enum TextBody {
    Rows(fn() -> AnyView),
}

/// 文字模式落位：`Custom` 由调用方按锚点矩形自己写（工具条图例：锚点下方右对齐）。
#[derive(Clone, Copy)]
pub(crate) enum TextPlace {
    Custom(fn(&HtmlElement, &DomRect)),
}

/* ───────────────────────── 会话里的悬浮层差异 ───────────────────────── */

/// 正在显示的文字浮窗。
#[derive(Clone)]
struct TextPop {
    title: String,
    body: TextBody,
    place: TextPlace,
}

/// 「可能的牌」来源（TS `buildPopSideBlocks` 的 `usePossible`）：不用 / 用创建者 `related` / 用锚点
/// `data-possible-json`。
#[derive(Clone, Debug, Default, PartialEq)]
enum PossibleSrc {
    #[default]
    Off,
    /// 系统后手赠币只显示卡面，不展示生成候选或反向关联。
    CardOnly,
    Related,
    Cards(Arc<Vec<CardLiteVM>>),
}

/// 父模块在差异点调的函数（只在本文件实现）。
pub(super) struct OverlayOps {
    /// 没有卡面身份的锚点（TS `showPoolOnly`）
    pub(super) show_pool_only: fn(&OverlayHost, ShowReq),
    /// 每次 show 之前：撤文字浮窗、清 meta 行、定「可能的牌」来源
    pub(super) begin_show: fn(&OverlayHost, Option<&Element>, bool),
    /// 行数据更新后同步候选列表，保留当前卡面与钉住状态。
    pub(super) refresh_possible: fn(&OverlayHost),
    /// 详情到达（协同高亮 + meta 行）
    pub(super) after_details: fn(&OverlayHost, &str, &CardDetailVM),
    pub(super) invalidate_details: fn(&OverlayHost),
    pub(super) on_pin_change: fn(&OverlayHost, bool),
    pub(super) on_hide: fn(&OverlayHost),
    /// 落位前裁高（TS `fitPopToViewport`）
    pub(super) fit: fn(&HtmlElement),
    /// 全文档按 cardId 找回锚点（TS `findCardRow`）
    pub(super) find_anchor: fn(&str) -> Option<Element>,
    pub(super) in_hover_root: fn(&OverlayHost, &Node) -> bool,
    /// TS `guardPopLeave`：返回 true = 这次 mouseleave 不算离开
    pub(super) guard_leave: fn(&HtmlElement, &MouseEvent) -> bool,
}

static OPS: OverlayOps = OverlayOps {
    show_pool_only,
    begin_show,
    refresh_possible,
    after_details,
    invalidate_details,
    on_pin_change,
    on_hide,
    fit: fit_pop_to_viewport,
    find_anchor: find_card_row,
    in_hover_root,
    guard_leave,
};

/// 悬浮层宿主装进会话的东西（`Copy`）：函数指针表、`overlay::zoom` 的配置、文字模式 / 「可能的牌」/ meta 行信号。
#[derive(Clone, Copy)]
pub(super) struct OverlayHost {
    pub(super) ops: &'static OverlayOps,
    cfg: OverlayZoomCfg,
    text: RwSignal<Option<TextPop>>,
    possible: RwSignal<PossibleSrc>,
    meta: RwSignal<Option<String>>,
}

thread_local! {
    /// 文字浮窗的打开序号：rAF 落位时核对，期间换了内容 / 收起就不再落旧位置
    static TEXT_GEN: Cell<u64> = const { Cell::new(0) };
    /// 穿透鼠标事件上的 ctrlKey 上一值（TS `prevCtrlKey`）
    static PREV_CTRL: Cell<bool> = const { Cell::new(false) };
    /// 悬浮层专属监听器只挂一次
    static LISTENING: Cell<bool> = const { Cell::new(false) };
}

/* ───────────────────────── 纯函数（与 TS 同口径，原生单测） ───────────────────────── */

/// TS `fitPopKeepItems`：删 `need_rows` 行后保留 `keep_items` 张（全按 JS 数值算）。
fn fit_pop_keep_items(items: f64, cols: f64, overflow: f64, row_h: f64) -> (f64, f64) {
    let rows = (items / cols).ceil();
    let need_rows = rows.min((overflow / row_h).ceil());
    let keep_items = 0_f64.max(items.min((rows - need_rows) * cols));
    (need_rows, keep_items)
}

/// TS `fitPopExtraRows`：按一次测量的超出像素与行高算出还要删的行数（≤ `max_rows`）。
fn fit_pop_extra_rows(over_px: f64, row_h: f64, max_rows: f64) -> f64 {
    if over_px <= 0.0 || row_h <= 0.0 {
        return 0.0;
    }
    0_f64.max(max_rows.min((over_px / row_h).ceil()))
}

/// TS `fitMoreTotal`：「还有 N 张」累计（二次裁剪不用小数覆盖；上次值读不出 / 是负数按 0）。张数是整数（W-7：
/// `data-trimmed` 只有本文件按整数写，读写都不经浮点解析 / 格式化）。
fn fit_more_total(prev: Option<u32>, trimmed_now: u32) -> u32 {
    prev.unwrap_or(0).saturating_add(trimmed_now)
}

/// 上次累计的 `data-trimmed`（非负整数；`NaN` / 负数 / 小数 / 空串读不出，按 TS 口径记 0）。
fn trimmed_attr(raw: Option<&str>) -> Option<u32> {
    raw.and_then(|v| v.trim().parse::<u32>().ok())
}

/// TS `popArtMaxHeightVh`：生成池仍超高时一次算出卡图 `max-height`（6vh 步进向下取整，下限 16vh，不超过起点）。
fn pop_art_max_height_vh(over_px: f64, art_px: f64, inner_h: f64, start_vh: f64) -> f64 {
    if over_px <= 0.0 || inner_h <= 0.0 || art_px <= 0.0 {
        return start_vh;
    }
    let target_px = art_px - over_px;
    let raw_vh = target_px / inner_h * 100.0;
    let stepped = (raw_vh / ART_STEP_VH).floor() * ART_STEP_VH;
    ART_MIN_VH.max(start_vh.min(stepped))
}

/// JS `parseFloat`（只认十进制：前导空白、符号、整数 / 小数、指数）；没有数字时 `None`（JS 的 NaN）。
///
/// W-7（悬浮层包不链 Rust 的浮点解析）：不走 `str::parse::<f64>`，按十进制定点累加——尾数逐位 `×10 + d`，小数位与指数
/// 合成一个十的幂次，再逐次 `×10` / `÷10`。读的是卡图 `max-height`（本文件自己写的整数 vh，见 [`fit_pop_to_viewport`]），
/// 整数与一位小数精确，长小数可能差末位，不影响 6vh 步进。
fn parse_float_prefix(raw: &str) -> Option<f64> {
    let bytes = raw.trim_start().as_bytes();
    let mut i = 0;
    let negative = match bytes.first() {
        Some(b'-') => {
            i = 1;
            true
        }
        Some(b'+') => {
            i = 1;
            false
        }
        _ => false,
    };
    let mut mantissa = 0.0_f64;
    let mut digits = 0_usize;
    let mut scale = 0_i32;
    while let Some(&d) = bytes.get(i).filter(|b| b.is_ascii_digit()) {
        mantissa = mantissa * 10.0 + f64::from(d - b'0');
        digits += 1;
        i += 1;
    }
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        while let Some(&d) = bytes.get(i).filter(|b| b.is_ascii_digit()) {
            mantissa = mantissa * 10.0 + f64::from(d - b'0');
            digits += 1;
            scale -= 1;
            i += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        let exp_negative = match bytes.get(j) {
            Some(b'-') => {
                j += 1;
                true
            }
            Some(b'+') => {
                j += 1;
                false
            }
            _ => false,
        };
        let exp_start = j;
        let mut exp = 0_i32;
        while let Some(&d) = bytes.get(j).filter(|b| b.is_ascii_digit()) {
            exp = exp.saturating_mul(10).saturating_add(i32::from(d - b'0'));
            j += 1;
        }
        // `7e` / `7e+`：指数没有数字，JS 只认到 `7`
        if j > exp_start {
            scale = scale.saturating_add(if exp_negative { -exp } else { exp });
        }
    }
    // 超出 f64 范围的幂次早已是 0 / ∞，封顶免得长串指数空转
    let mut value = mantissa;
    for _ in 0..scale.unsigned_abs().min(400) {
        if scale > 0 {
            value *= 10.0;
        } else {
            value /= 10.0;
        }
    }
    Some(if negative { -value } else { value })
}

/// 锚点 `data-possible-json`（TS `JSON.parse` 后 `Array.isArray && length > 0` 才用）：解不出 / 不是非空数组为
/// `None`；数组里形状不对的单项跳过。
fn possible_cards(raw: &str) -> Option<Vec<CardLiteVM>> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let items = value.as_array().filter(|a| !a.is_empty())?;
    Some(
        items
            .iter()
            .filter_map(|v| crate::tree_de::card_lite(v).ok())
            .collect(),
    )
}

/// 锚点上的「可能的牌」来源（TS `usePossible = possiblePool && anchor.dataset.possiblePool === '1'`）。
fn possible_src(possible_pool: Option<&str>, possible_json: Option<&str>) -> PossibleSrc {
    if possible_pool != Some("1") {
        return PossibleSrc::Off;
    }
    match possible_json.and_then(possible_cards) {
        Some(cards) if !cards.is_empty() => PossibleSrc::Cards(Arc::new(cards)),
        _ => PossibleSrc::Related,
    }
}

fn possible_from_anchor(anchor: &Element) -> PossibleSrc {
    if anchor.get_attribute("data-opening-coin").as_deref() == Some("1") {
        PossibleSrc::CardOnly
    } else {
        possible_src(
            anchor.get_attribute("data-possible-pool").as_deref(),
            anchor.get_attribute("data-possible-json").as_deref(),
        )
    }
}

/// 侧栏有没有区块（决定 `.has-related`；TS `mountPopRelated` 只在有区块时加）。
fn side_present(pool_only: bool, possible: &PossibleSrc, det: Option<&CardDetailVM>) -> bool {
    if pool_only {
        return matches!(possible, PossibleSrc::Cards(cards) if !cards.is_empty());
    }
    let Some(det) = det else {
        return false;
    };
    let dynamic = super::has_dynamic_blocks(det);
    match possible {
        PossibleSrc::CardOnly => false,
        PossibleSrc::Off => has_side_blocks(det),
        PossibleSrc::Related => !det.related.is_empty() || dynamic,
        PossibleSrc::Cards(cards) => !cards.is_empty() || dynamic,
    }
}

/// 点击行（TS `clickToPin`）：再点已钉住、正显示的同一张 = 收起。
fn click_closes(same_card: bool, pinned: bool, visible: bool) -> bool {
    same_card && pinned && visible
}

/// 指针几何上仍在弹层矩形内（TS `pointerInsidePop`，闭区间）。
fn point_in_rect(x: f64, y: f64, left: f64, right: f64, top: f64, bottom: f64) -> bool {
    x >= left && x <= right && y >= top && y <= bottom
}

/// 网格列数（TS `colsOf`：`data-cols` 是正数就用它，否则 `.two-col` 2、其余 1）。`data-cols` 由
/// `card_zoom::pop_rel_gallery_cols` 按整数写，这里按正整数读（W-7：不链 Rust 的浮点解析）。
fn grid_cols(data_cols: Option<&str>, two_col: bool) -> f64 {
    match data_cols.and_then(|v| v.trim().parse::<u32>().ok()) {
        Some(n) if n > 0 => f64::from(n),
        _ if two_col => 2.0,
        _ => 1.0,
    }
}

/* ───────────────────────── DOM 小工具 ───────────────────────── */

fn query_all(root: &Element, selector: &str) -> Vec<HtmlElement> {
    let Ok(list) = root.query_selector_all(selector) else {
        return Vec::new();
    };
    (0..list.length())
        .filter_map(|i| list.item(i))
        .filter_map(|n| n.dyn_into::<HtmlElement>().ok())
        .collect()
}

fn clear_text(o: &OverlayHost) {
    if o.text.try_with_untracked(Option::is_some).unwrap_or(false) {
        o.text.set(None);
    }
}

fn clear_possible(o: &OverlayHost) {
    if o.possible
        .try_with_untracked(|p| !matches!(p, PossibleSrc::Off))
        .unwrap_or(false)
    {
        o.possible.set(PossibleSrc::Off);
    }
}

/* ───────────────────────── 差异点实现（OPS） ───────────────────────── */

/// TS `showPoolOnly`：内容全部现成（`data-possible-json`），不发 IPC、不建卡图区；池子为空时收起，不留空壳弹层。
fn show_pool_only(o: &OverlayHost, req: ShowReq) {
    let Some(st) = store() else {
        return;
    };
    let ShowReq {
        anchor,
        anchor_box,
        pin_after,
        ..
    } = req;
    let cards = anchor
        .as_ref()
        .and_then(|a| a.get_attribute("data-possible-json"))
        .as_deref()
        .and_then(possible_cards)
        .filter(|cards| !cards.is_empty());
    let Some(cards) = cards else {
        zoom_hide();
        return;
    };
    with_session(|s| {
        s.show_seq += 1;
        s.hover_card_id = Some(POOL_ONLY_CARD_ID.to_owned());
        s.query = super::anchor_query(anchor.as_ref(), st);
        s.anchor_side = anchor.as_ref().and_then(super::anchor_side);
        s.anchor_entity_id = anchor
            .as_ref()
            .and_then(|a| a.get_attribute("data-entity-id"));
        s.anchor = anchor;
        s.anchor_box = anchor_box;
        s.anchor_card_id = Some(POOL_ONLY_CARD_ID.to_owned());
    });
    clear_text(o);
    set_if_ne(o.meta, None);
    o.possible.set(PossibleSrc::Cards(Arc::new(cards)));
    st.detail.set(Detail::Pending);
    st.shown.set(Some(Shown {
        card_id: POOL_ONLY_CARD_ID.to_owned(),
        premium: 0,
        row_name: String::new(),
        row_cost: String::new(),
        locale: current_locale(st),
        pool_only: true,
    }));
    request_animation_frame(position_now);
    if pin_after {
        set_pinned(true);
    }
}

fn begin_show(o: &OverlayHost, anchor: Option<&Element>, retain_anchor: bool) {
    clear_text(o);
    invalidate_details(o);
    // 点关联卡（retainAnchor）不用「可能的牌」：那是另一张牌的详情
    let possible = anchor
        .filter(|_| !retain_anchor)
        .map_or(PossibleSrc::Off, possible_from_anchor);
    o.possible.set(possible);
}

fn refresh_possible(o: &OverlayHost) {
    // 点击关联卡后锚点仍是来源行；来源行的候选不属于当前查看的关联卡。
    let anchor = with_session(|s| {
        (s.hover_card_id == s.anchor_card_id)
            .then(|| s.anchor.clone())
            .flatten()
    });
    let Some(anchor) = anchor else { return };
    let possible = possible_from_anchor(&anchor);
    let pool_only = store().is_some_and(|st| {
        st.shown
            .with_untracked(|s| s.as_ref().is_some_and(|s| s.pool_only))
    });
    if pool_only && !matches!(&possible, PossibleSrc::Cards(_)) {
        zoom_hide();
    } else if o.possible.with_untracked(|old| *old != possible) {
        o.possible.set(possible);
        request_animation_frame(position_now);
    }
}

fn invalidate_details(o: &OverlayHost) {
    set_if_ne(o.meta, None);
    (o.cfg.on_details_invalidated)();
}

fn after_details(o: &OverlayHost, card_id: &str, det: &CardDetailVM) {
    // TS `anchor.dataset.possibleIds`：锚点取会话里最新的那个（列表重建后 reconcile 已换新锚点）
    let possible_ids = with_session(|s| {
        s.anchor
            .as_ref()
            .and_then(|a| a.get_attribute("data-possible-ids"))
    })
    .unwrap_or_default();
    (o.cfg.on_details)(card_id, det, &possible_ids, is_pinned());
    o.meta.set((o.cfg.meta_line)(card_id));
}

fn on_pin_change(o: &OverlayHost, pinned: bool) {
    (o.cfg.on_pin_change)(pinned);
}

fn on_hide(o: &OverlayHost) {
    clear_text(o);
    set_if_ne(o.meta, None);
    clear_possible(o);
    PREV_CTRL.set(false);
    (o.cfg.on_hide)();
}

fn in_hover_root(o: &OverlayHost, node: &Node) -> bool {
    (o.cfg.hover_root)(node)
}

/// TS `findCardRow`：全文档按 `data-card-id` 精确找；不能安全内插进选择器的 id 改为遍历 + 全等比较。
fn find_card_row(card_id: &str) -> Option<Element> {
    let doc = document()?;
    if attr_value_safe(card_id) {
        return doc
            .query_selector(&format!("[data-card-id=\"{card_id}\"]"))
            .ok()
            .flatten();
    }
    let list = doc.query_selector_all("[data-card-id]").ok()?;
    (0..list.length())
        .filter_map(|i| list.item(i))
        .filter_map(|n| n.dyn_into::<Element>().ok())
        .find(|el| el.get_attribute("data-card-id").as_deref() == Some(card_id))
}

fn guard_leave(pop: &HtmlElement, ev: &MouseEvent) -> bool {
    if element_of(ev.related_target())
        .and_then(|to| to.closest(POP_SEL).ok().flatten())
        .is_some()
    {
        return true;
    }
    let r = pop.get_bounding_client_rect();
    point_in_rect(
        f64::from(ev.client_x()),
        f64::from(ev.client_y()),
        r.left(),
        r.right(),
        r.top(),
        r.bottom(),
    )
}

/* ───────────────────────── 裁高（TS fitPopToViewport） ───────────────────────── */

/// 删网格尾部若干行（TS `trimRows`），返回按行数算的删除量；`trimmed` 累加删掉的张数。
fn trim_rows(grid: &HtmlElement, rows_to_drop: f64, trimmed: &mut u32) -> f64 {
    let cols = grid_cols(
        grid.get_attribute("data-cols").as_deref(),
        grid.class_list().contains("two-col"),
    );
    let items = grid.children().length();
    let (need_rows, keep_items) = fit_pop_keep_items(f64::from(items), cols, rows_to_drop, 1.0);
    let mut left = items;
    while f64::from(left) > keep_items {
        let Some(last) = grid.last_element_child() else {
            break;
        };
        if grid.remove_child(&last).is_err() {
            break;
        }
        *trimmed += 1;
        left -= 1;
    }
    need_rows
}

/// 「还有 N 张」（TS：落在第一个 `.pop-related-wrap` 末尾，二次裁剪累计）。
fn note_trimmed(pop: &HtmlElement, trimmed: u32, tr: Tr) {
    let wrap: Element = pop
        .query_selector(".pop-related-wrap")
        .ok()
        .flatten()
        .unwrap_or_else(|| pop.clone().into());
    let more = match wrap.query_selector(".pop-rel-more.fit-more").ok().flatten() {
        Some(more) => more,
        None => {
            let Some(more) = document().and_then(|d| d.create_element("div").ok()) else {
                return;
            };
            more.set_class_name("pop-rel-more fit-more");
            if wrap.append_child(&more).is_err() {
                return;
            }
            more
        }
    };
    let prev = trimmed_attr(more.get_attribute("data-trimmed").as_deref());
    let total = fit_more_total(prev, trimmed).to_string();
    let _attr = more.set_attribute("data-trimmed", &total);
    let text = tr.fmt("pop.more", &[("n", total.as_str())]);
    more.set_text_content(Some(text.as_str()));
}

/// TS `fitPopToViewport`：弹层大体鼠标穿透、无法滚动，超高时先把卡条网格切双列（收藏式完整卡面已是多列，跳过），
/// 再从尾部逐行裁掉并累加到「还有 N 张」；生成池网格已分页，不裁行；仍超高时一次算出卡图 `max-height`。
/// 布局读取有上限（切列后 1 次、批量删行后 1 次、校正后 1 次、卡图压缩后 1 次，O-15）。
///
/// 裁掉的是 Leptos 建的网格子节点（与 TS 一样直接摘 DOM）：这些格子之后只会随整块侧栏重建一起换掉，
/// 摘掉的节点上残留的回退链更新只落在游离节点上，不影响文档。
fn fit_pop_to_viewport(pop: &HtmlElement) {
    let (_, inner_h) = viewport_size();
    let limit = inner_h - FIT_VIEWPORT_PAD;
    let mut h = f64::from(pop.offset_height());
    if h <= limit {
        return;
    }
    for grid in query_all(pop, ".pop-rel-grid:not(.two-col):not(.gallery)") {
        let _added = grid.class_list().add_1("two-col");
    }
    h = f64::from(pop.offset_height());
    if h <= limit {
        return;
    }
    let grids: Vec<HtmlElement> = query_all(pop, ".pop-rel-grid")
        .into_iter()
        .filter(|g| g.closest(".pop-genpool").ok().flatten().is_none())
        .collect();
    let mut trimmed = 0_u32;
    let mut last_row_h = FIT_ROW_FALLBACK_STRIP + FIT_GRID_GAP;
    for grid in grids.iter().rev() {
        if h <= limit {
            break;
        }
        if grid.children().length() == 0 {
            continue;
        }
        let measured = grid
            .first_element_child()
            .and_then(|e| e.dyn_into::<HtmlElement>().ok())
            .map_or(0.0, |e| f64::from(e.offset_height()));
        let fallback = if grid.class_list().contains("gallery") {
            FIT_ROW_FALLBACK_GALLERY
        } else {
            FIT_ROW_FALLBACK_STRIP
        };
        let row_h = (if measured > 8.0 { measured } else { fallback }) + FIT_GRID_GAP;
        last_row_h = row_h;
        let dropped = trim_rows(grid, ((h - limit) / row_h).ceil(), &mut trimmed);
        h -= dropped * row_h;
    }
    // 估算误差校正：只读一次布局，按超出像素一次算出还要删的行数（最多 8 行）
    let over = f64::from(pop.offset_height()) - limit;
    let mut extra = fit_pop_extra_rows(over, last_row_h, FIT_EXTRA_MAX_ROWS);
    while extra > 0.0 {
        let Some(grid) = grids.iter().rev().find(|g| g.children().length() > 0) else {
            break;
        };
        extra -= trim_rows(grid, extra, &mut trimmed);
    }
    if trimmed > 0 {
        if let Some(st) = store() {
            note_trimmed(pop, trimmed, st.tr);
        }
    }
    // 生成池仍超高：一次算出卡图 max-height，不裁池
    let Some(art) = pop
        .query_selector(".pop-art img")
        .ok()
        .flatten()
        .and_then(|e| e.dyn_into::<HtmlElement>().ok())
    else {
        return;
    };
    let over_px = f64::from(pop.offset_height()) - limit;
    if over_px <= 0.0 {
        return;
    }
    let style = art.style();
    let start = style
        .get_property_value("max-height")
        .ok()
        .as_deref()
        .and_then(parse_float_prefix)
        .filter(|cur| cur.is_finite() && *cur > 0.0)
        .unwrap_or(ART_START_VH);
    let vh = pop_art_max_height_vh(over_px, f64::from(art.offset_height()), inner_h, start);
    let value = format!("{}vh", js_number_text(vh));
    // 到下限后每帧算出的值不再变：同值不写（写同值也算一条 style 变更）
    if style.get_property_value("max-height").ok().as_deref() != Some(value.as_str()) {
        let _set = style.set_property("max-height", &value);
    }
}

/* ───────────────────────── 文字模式（TS cardPopText.ts） ───────────────────────── */

/// 打开文字浮窗（TS `openTextPop`）：撤掉卡图（互斥）、`#card-pop` 只留 `.text-mode`，内容换成
/// `.pop-text > .t + 正文`，上屏后按 `place` 落位。悬浮层宿主没挂时什么也不做。
pub(crate) fn open_text_pop(title: &str, body: TextBody, anchor: &HtmlElement, place: TextPlace) {
    let Some(o) = super::overlay() else {
        return;
    };
    // 卡图会话清空（不发 onHide：协同高亮留到文字浮窗收起时才清，同 TS 文字模式不动控制器）
    let _store = clear_card_session();
    set_if_ne(o.meta, None);
    clear_possible(&o);
    o.text.set(Some(TextPop {
        title: title.to_owned(),
        body,
        place,
    }));
    let gen = TEXT_GEN.get() + 1;
    TEXT_GEN.set(gen);
    let anchor: Element = anchor.clone().into();
    // 渲染在微任务里落 DOM，rAF 回调时内容已上屏（TS 同步建完 DOM 后立刻定位）
    request_animation_frame(move || place_text_pop(gen, &anchor));
}

/// 文字浮窗落位（TS `if (anchor && document.contains(anchor)) host.position(anchor)`）。
fn place_text_pop(gen: u64, anchor: &Element) {
    if TEXT_GEN.get() != gen || !anchor.is_connected() {
        return;
    }
    let Some(o) = super::overlay() else {
        return;
    };
    let Some(place) = o
        .text
        .try_with_untracked(|t| t.as_ref().map(|t| t.place))
        .flatten()
    else {
        return;
    };
    let Some(pop) = pop_element() else {
        return;
    };
    let rect = anchor.get_bounding_client_rect();
    match place {
        TextPlace::Custom(place) => place(&pop, &rect),
    }
}

/// 文字浮窗开着没有（不订阅）。
pub(crate) fn text_pop_is_open() -> bool {
    super::overlay().is_some_and(|o| o.text.try_with_untracked(Option::is_some).unwrap_or(false))
}

/// 收起文字浮窗（TS `hideTextPop` → 控制器 `hide`）；没开着时不动卡图。
pub(crate) fn close_text_pop() {
    if text_pop_is_open() {
        zoom_hide();
    }
}

/* ───────────────────────── 悬浮层专属监听（clickToPin / mouseCtrlPin / asyncArt） ───────────────────────── */

/// 点击记牌器行：立即展示并钉住，再点同一张关闭（TS `clickToPin`，冒泡阶段，`stopPropagation`）。
fn on_click(ev: &Event) {
    if super::overlay().is_none() {
        return;
    }
    let Some(row) = super::anchor_in_container(ev.target()) else {
        return;
    };
    ev.stop_propagation();
    let card_id = row
        .get_attribute("data-card-id")
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| POOL_ONLY_CARD_ID.to_owned());
    clear_hover_timer();
    let same = with_session(|s| {
        s.hover_card_id.as_deref() == Some(card_id.as_str())
            && s.anchor_entity_id == row.get_attribute("data-entity-id")
            && s.anchor_side == super::anchor_side(&row)
    });
    if click_closes(same, is_pinned(), pop_visible()) {
        zoom_hide();
        return;
    }
    let rect = row.get_bounding_client_rect();
    zoom_show(ShowReq {
        card_id,
        anchor: Some(row),
        anchor_box: Some(AnchorBox::of(&rect)),
        retain_anchor: false,
        pin_after: true,
    });
}

/// 悬浮层 focusable:false：用穿透鼠标事件上的 ctrlKey 上升沿模拟按 Ctrl（TS `mouseCtrlPin`）。
fn on_mousemove(ev: &Event) {
    let Some(me) = ev.dyn_ref::<MouseEvent>() else {
        return;
    };
    if super::overlay().is_none() {
        return;
    }
    let ctrl = me.ctrl_key();
    if ctrl && !PREV_CTRL.get() {
        toggle_pin_or_hide();
    }
    PREV_CTRL.set(ctrl);
}

/// TS window keydown 里的 `prevCtrlKey = true`（切换本身由父模块的 keydown 监听做）。
///
/// Esc 收起大图（含钉住的，O37）：只有可获焦的独立面板窗收得到——全屏层 `WS_EX_NOACTIVATE`，键盘到不了，
/// 那边只能用 Ctrl（穿透鼠标事件上的 ctrlKey，见 [`on_mousemove`]）。
fn on_keydown(ev: &Event) {
    let Some(ke) = ev.dyn_ref::<KeyboardEvent>() else {
        return;
    };
    if is_editable(ev.target()) {
        return;
    }
    match ke.key().as_str() {
        "Control" if !ke.repeat() => PREV_CTRL.set(true),
        "Escape" => zoom_hide(),
        _ => {}
    }
}

fn on_keyup(ev: &Event) {
    if ev
        .dyn_ref::<KeyboardEvent>()
        .is_some_and(|ke| ke.key() == "Control")
    {
        PREV_CTRL.set(false);
    }
}

/// 卡图 / 关联卡图异步加载完（TS `asyncArt`：`img.onload` 与弹层捕获阶段的 `load`）：尺寸定了，重新裁高 + 定位。
fn on_load(ev: &Event) {
    let Some(img) = element_of(ev.target()) else {
        return;
    };
    if img
        .closest(".pop-art, .pop-rel-card")
        .ok()
        .flatten()
        .is_none()
    {
        return;
    }
    let Some(pop) = pop_element() else {
        return;
    };
    let img_node: &Node = img.as_ref();
    if !pop.contains(Some(img_node)) {
        return;
    }
    let anchored = with_session(|s| {
        s.hover_card_id.is_some() && s.anchor.as_ref().is_some_and(|a| a.is_connected())
    });
    if anchored {
        position_now();
    }
}

fn install_overlay_listeners() {
    if LISTENING.replace(true) {
        return;
    }
    let Some(win) = web_sys::window() else {
        return;
    };
    let Some(doc) = win.document() else {
        return;
    };
    listen(&doc, "click", false, on_click);
    listen(&doc, "mousemove", false, on_mousemove);
    // load 不冒泡：捕获阶段接（TS 挂在弹层上的捕获监听）
    listen(&doc, "load", true, on_load);
    listen(&win, "keydown", false, on_keydown);
    listen(&win, "keyup", false, on_keyup);
}

/* ───────────────────────── 视图 ───────────────────────── */

/// 「可能的牌」区块（TS `buildPopSideBlocks` 的 usePossible 分支）：`.pop-related-wrap.pop-possible`。
fn possible_section(cards: &[CardLiteVM], tr: Tr, locale: &'static str) -> Option<AnyView> {
    if cards.is_empty() {
        return None;
    }
    let shown: Vec<_> = head(cards, POP_REL_MAX).iter().collect();
    let hidden = cards.len() - shown.len();
    let more = (hidden > 0).then(|| {
        let n = hidden.to_string();
        view! { <div class="pop-rel-more">{tr.fmt("pop.more", &[("n", n.as_str())])}</div> }
    });
    let group = pop_rel_group(tr.t("pop.possiblePool")(), shown, locale);
    Some(view! { <div class="pop-related-wrap pop-possible">{group}{more}</div> }.into_any())
}

/// 侧栏（TS `buildPopSideBlocks` → `mountPopRelated`）：纯池子锚点立即铺池；其余详情到达后铺
/// [可能的牌 | 来源 / 衍生物] + 动态关联。
fn side_view(st: ZoomStore, host: OverlayHost) -> impl IntoView {
    move || {
        let (pool_only, locale) = st
            .shown
            .with(|s| s.as_ref().map(|s| (s.pool_only, s.locale)))?;
        let possible = host.possible.get();
        let mut blocks: Vec<AnyView> = Vec::with_capacity(2);
        if pool_only {
            if let PossibleSrc::Cards(cards) = &possible {
                blocks.extend(possible_section(cards, st.tr, locale));
            }
        } else {
            let det = ready_detail(st)?;
            blocks.extend(match &possible {
                PossibleSrc::CardOnly => return None,
                PossibleSrc::Off => related_section(&det, st.tr, locale),
                PossibleSrc::Related => possible_section(&det.related, st.tr, locale),
                PossibleSrc::Cards(cards) => possible_section(cards, st.tr, locale),
            });
            blocks.extend(dynamic_section(
                &det,
                st.tr,
                locale,
                host.cfg.gen_pool_search,
            ));
        }
        (!blocks.is_empty()).then(|| view! { <div class="pop-side">{blocks}</div> })
    }
}

/// `.pop-main`：卡图 + meta 行 + 固定胶囊 / 说明句（TS 的最终顺序：show 建卡图，详情到达追加 meta 行，
/// `syncPinChrome` 每次把胶囊与说明句摘下重挂到末尾）。纯池子锚点没有 `.pop-main`，胶囊直接挂在弹层上。
fn main_view(st: ZoomStore, host: OverlayHost) -> impl IntoView {
    move || {
        st.shown.get().map(|shown| {
            if shown.pool_only {
                super::pin_chrome(st).into_any()
            } else {
                let meta = move || {
                    host.meta
                        .get()
                        .map(|line| view! { <div class="pop-meta">{line}</div> })
                };
                view! {
                    <div class="pop-main">
                        {pop_art(&shown, st, true)}
                        {meta}
                        {super::pin_chrome(st)}
                    </div>
                }
                .into_any()
            }
        })
    }
}

/// 文字模式内容（TS `openTextPop` 的骨架 + 三个模板里用到的两个）：`.pop-text > .t（标题非空） + .b | rows()`。
fn text_view(host: OverlayHost) -> impl IntoView {
    move || {
        let (title, body) = host
            .text
            .with(|t| t.as_ref().map(|t| (t.title.clone(), t.body)))?;
        let head = (!title.is_empty()).then(|| view! { <div class="t">{title}</div> });
        let body = match body {
            // 在本宿主的 owner 下执行：rows 里 `use_context::<Tr>()` 取得到壳提供的取词句柄
            TextBody::Rows(rows) => Some(rows()),
        };
        Some(view! { <div class="pop-text">{head}{body}</div> })
    }
}

/// 侧栏有没有区块（响应式读）。
fn side_present_now(st: ZoomStore, host: OverlayHost) -> bool {
    let pool_only = st.shown.with(|s| s.as_ref().is_some_and(|s| s.pool_only));
    host.possible.with(|possible| {
        st.detail.with(|d| {
            let det = match d {
                Detail::Ready(det) => Some(det.as_ref()),
                Detail::Pending | Detail::Failed => None,
            };
            side_present(pool_only, possible, det)
        })
    })
}

/// 卡牌大图跟帧核对 Effect 的一步（ovl-early）：订阅帧节拍；首跑只记键，之后帧内容纪元变了才 `act`（排核对），只换
/// seq 的同内容帧不排（本地重建由壳另排，同一帧时让给这里——两边同键，见 `overlay::install_synergy_repaint`）。
fn reconcile_step(
    prev: Option<u32>,
    tick: Signal<i64>,
    key: fn() -> u32,
    act: impl FnOnce(),
) -> u32 {
    crate::state::track_value(&tick);
    let now = key();
    if prev.is_some_and(|p| p != now) {
        act();
    }
    now
}

/// 悬浮层卡牌大图宿主：壳在骨架 `#card-pop` 的位置放 `overlay::zoom::OverlayZoom`，由它构造 `env` / `cfg` 后挂这里。
/// 弹层根 class：文字模式只有 `text-mode`；卡牌模式同主窗（`hidden` / `is-pinned` / `has-related`）。
#[component]
pub(crate) fn OverlayCardZoomHost(env: ZoomEnv, cfg: OverlayZoomCfg) -> impl IntoView {
    let host = OverlayHost {
        ops: &OPS,
        cfg,
        text: RwSignal::new(None),
        possible: RwSignal::new(PossibleSrc::Off),
        meta: RwSignal::new(None),
    };
    let st = mount_store(
        env.tr,
        env.lang,
        env.cards_revision,
        env.match_started_at,
        env.kind,
        Some(host),
    );
    install_overlay_listeners();
    // 帧到达、面板更新之后跟随 / 找回锚点（TS renderOverlayFrame 末尾的 reconcileCardPop；这里按帧 seq 节拍）。
    // 不经宿主帧的本地重建由壳另排（`overlay::observe_local_rebuilds` → `reconcile_card_zoom`），同一帧时让给这里
    let (tick, key) = (env.frame_tick, env.frame_key);
    Effect::new(move |prev| {
        reconcile_step(prev, tick, key, || request_animation_frame(zoom_reconcile))
    });
    let text_mode = Memo::new(move |_| host.text.with(Option::is_some));
    let pop_cls = move || {
        if text_mode.get() {
            return "text-mode".to_owned();
        }
        let visible = st.shown.with(Option::is_some);
        let pinned = st.pinned.get();
        pop_class(visible, pinned, side_present_now(st, host))
    };
    let body = move || {
        if text_mode.get() {
            text_view(host).into_any()
        } else {
            view! { {side_view(st, host)} {main_view(st, host)} }.into_any()
        }
    };
    view! {
        <div
            id="card-pop"
            node_ref=st.pop_ref
            class=pop_cls
            on:mouseleave=move |ev| on_pop_leave(&ev)
            on:click=move |ev| on_pop_click(&ev)
        >
            {body}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lite(id: &str) -> CardLiteVM {
        CardLiteVM {
            card_id: id.to_owned(),
            name: id.to_owned(),
            cost: 1,
            ..CardLiteVM::default()
        }
    }

    // overlayCounters.test.ts：fitPopKeepItems({ items: 8, cols: 2, overflow: 40, rowH: 29 })
    #[test]
    fn fit_pop_keep_items_matches_ts() {
        assert_eq!(fit_pop_keep_items(8.0, 2.0, 40.0, 29.0), (2.0, 4.0));
        // trimRows 的口径（rowH = 1：overflow 即行数）：只剩 1 行时全删
        assert_eq!(fit_pop_keep_items(3.0, 4.0, 5.0, 1.0), (1.0, 0.0));
        assert_eq!(fit_pop_keep_items(9.0, 4.0, 1.0, 1.0), (1.0, 8.0));
    }

    // overlayFp.test.ts「fitPopExtraRows：按一次测量算出还要删的行数，封顶 8」
    #[test]
    fn fit_pop_extra_rows_matches_ts() {
        assert_eq!(fit_pop_extra_rows(0.0, 29.0, 8.0), 0.0);
        assert_eq!(fit_pop_extra_rows(-10.0, 29.0, 8.0), 0.0);
        assert_eq!(fit_pop_extra_rows(1.0, 29.0, 8.0), 1.0);
        assert_eq!(fit_pop_extra_rows(58.0, 29.0, 8.0), 2.0);
        assert_eq!(fit_pop_extra_rows(59.0, 29.0, 8.0), 3.0);
        assert_eq!(fit_pop_extra_rows(10_000.0, 29.0, 8.0), 8.0);
        assert_eq!(fit_pop_extra_rows(10.0, 0.0, 8.0), 0.0);
    }

    // overlayFp.test.ts「fitMoreTotal：二次裁剪累计，不用小数覆盖」
    #[test]
    fn fit_more_total_matches_ts() {
        assert_eq!(fit_more_total(None, 5), 5);
        assert_eq!(fit_more_total(Some(5), 2), 7);
        assert_eq!(fit_more_total(Some(4), 0), 4);
        // 上次值读不出（TS 的 NaN）/ 负数按 0
        for bad in ["NaN", "-3", "", "x", "2.5"] {
            assert_eq!(fit_more_total(trimmed_attr(Some(bad)), 2), 2, "{bad:?}");
        }
        assert_eq!(trimmed_attr(None), None);
        assert_eq!(trimmed_attr(Some(" 7 ")), Some(7));
        assert_eq!(fit_more_total(trimmed_attr(Some("7")), 3), 10);
    }

    // overlayFp.test.ts「popArtMaxHeightVh：按超出像素一次算出 6vh 步进的 max-height，下限 16、上限起点」
    #[test]
    fn pop_art_max_height_vh_matches_ts() {
        assert_eq!(
            pop_art_max_height_vh(0.0, 500.0, 1000.0, ART_START_VH),
            52.0
        );
        assert_eq!(
            pop_art_max_height_vh(100.0, 520.0, 1000.0, ART_START_VH),
            42.0
        );
        assert_eq!(
            pop_art_max_height_vh(185.0, 520.0, 1000.0, ART_START_VH),
            30.0
        );
        assert_eq!(
            pop_art_max_height_vh(900.0, 520.0, 1000.0, ART_START_VH),
            16.0
        );
        assert_eq!(pop_art_max_height_vh(1.0, 300.0, 1000.0, 30.0), 24.0);
        assert_eq!(pop_art_max_height_vh(50.0, 0.0, 1000.0, ART_START_VH), 52.0);
    }

    #[test]
    fn parse_float_prefix_like_js() {
        assert_eq!(parse_float_prefix("42vh"), Some(42.0));
        assert_eq!(parse_float_prefix(" 52.5vh"), Some(52.5));
        assert_eq!(parse_float_prefix("-3"), Some(-3.0));
        assert_eq!(parse_float_prefix(".5px"), Some(0.5));
        assert_eq!(parse_float_prefix("1e2x"), Some(100.0));
        assert_eq!(parse_float_prefix("7e"), Some(7.0));
        assert_eq!(parse_float_prefix(""), None);
        assert_eq!(parse_float_prefix("vh"), None);
        assert_eq!(parse_float_prefix("-."), None);
        // W-7 定点累加：整数 vh 与常见小数精确，指数两向、带符号指数
        assert_eq!(parse_float_prefix("+16vh"), Some(16.0));
        assert_eq!(parse_float_prefix("46."), Some(46.0));
        assert_eq!(parse_float_prefix("25e-1"), Some(2.5));
        assert_eq!(parse_float_prefix("3E+1vh"), Some(30.0));
        assert_eq!(parse_float_prefix("1e999"), Some(f64::INFINITY));
        assert_eq!(parse_float_prefix("e5"), None);
    }

    #[test]
    fn grid_cols_follow_ts_cols_of() {
        assert_eq!(grid_cols(Some("3"), false), 3.0);
        assert_eq!(grid_cols(Some("0"), true), 2.0);
        assert_eq!(grid_cols(Some(""), false), 1.0);
        assert_eq!(grid_cols(None, true), 2.0);
        assert_eq!(grid_cols(Some("x"), false), 1.0);
        assert_eq!(grid_cols(Some(" 4 "), false), 4.0);
        assert_eq!(grid_cols(Some("-2"), true), 2.0);
    }

    // overlayCardPopPoolDom.test.ts 的池子：两张候选都铺出来；损坏 / 空数组不算池子
    #[test]
    fn possible_cards_parse_like_ts() {
        let raw = r#"[{"cardId":"P1","name":"爪牙甲","cost":1},{"cardId":"P2","name":"爪牙乙","cost":1}]"#;
        let cards = possible_cards(raw).unwrap_or_default();
        assert_eq!(
            cards.iter().map(|c| c.card_id.as_str()).collect::<Vec<_>>(),
            ["P1", "P2"]
        );
        assert!(possible_cards("[]").is_none());
        assert!(possible_cards("{oops").is_none());
        assert!(possible_cards(r#"{"cardId":"P1"}"#).is_none());
        // 形状不对的单项跳过
        let mixed = possible_cards(r#"[{"cardId":"P1","name":"a","cost":1},{"name":"b"}]"#)
            .unwrap_or_default();
        assert_eq!(mixed.len(), 1);
    }

    #[test]
    fn possible_src_needs_flag_and_prefers_json() {
        assert!(matches!(possible_src(None, None), PossibleSrc::Off));
        assert!(matches!(
            possible_src(Some("0"), Some(r#"[{"cardId":"P1","name":"a","cost":1}]"#)),
            PossibleSrc::Off
        ));
        assert!(matches!(
            possible_src(Some("1"), None),
            PossibleSrc::Related
        ));
        assert!(matches!(
            possible_src(Some("1"), Some("[]")),
            PossibleSrc::Related
        ));
        match possible_src(Some("1"), Some(r#"[{"cardId":"P1","name":"a","cost":1}]"#)) {
            PossibleSrc::Cards(cards) => assert_eq!(cards.len(), 1),
            other => panic!("应取 data-possible-json：{other:?}"),
        }
    }

    // overlayCardPopPoolDom.test.ts「池子为空时不留一个空壳弹层」+ has-related 的口径
    #[test]
    fn side_present_rules() {
        let cards = PossibleSrc::Cards(Arc::new(vec![lite("P1")]));
        assert!(side_present(true, &cards, None), "纯池子：有池就有侧栏");
        assert!(!side_present(true, &PossibleSrc::Off, None));
        assert!(!side_present(
            true,
            &PossibleSrc::Cards(Arc::new(Vec::new())),
            None
        ));
        assert!(!side_present(false, &cards, None), "详情没到不出侧栏");
        let det = CardDetailVM {
            related: vec![lite("T1")],
            ..CardDetailVM::default()
        };
        assert!(side_present(false, &PossibleSrc::Off, Some(&det)));
        assert!(side_present(false, &PossibleSrc::Related, Some(&det)));
        assert!(!side_present(
            false,
            &PossibleSrc::Related,
            Some(&CardDetailVM::default())
        ));
        assert!(side_present(false, &cards, Some(&CardDetailVM::default())));
    }

    // overlayCardPopPoolDom.test.ts ③：再点一次同一行 = 收起
    #[test]
    fn click_closes_only_same_pinned_visible() {
        assert!(click_closes(true, true, true));
        assert!(!click_closes(false, true, true));
        assert!(!click_closes(true, false, true));
        assert!(!click_closes(true, true, false));
        assert_eq!(POOL_ONLY_CARD_ID, "__pool_only__");
        assert_eq!(
            super::super::ANCHOR_SEL,
            "[data-card-id],[data-possible-pool]"
        );
    }

    #[test]
    fn point_in_rect_is_inclusive() {
        assert!(point_in_rect(10.0, 10.0, 10.0, 20.0, 10.0, 20.0));
        assert!(point_in_rect(20.0, 20.0, 10.0, 20.0, 10.0, 20.0));
        assert!(!point_in_rect(20.5, 15.0, 10.0, 20.0, 10.0, 20.0));
        assert!(!point_in_rect(15.0, 9.0, 10.0, 20.0, 10.0, 20.0));
    }

    /// ovl-early：卡牌大图跟帧核对首跑不排；之后只换 seq（帧内容纪元没变）不排，纪元变了才排一次。
    #[test]
    fn frame_reconcile_skips_frames_with_unchanged_content() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static EPOCH: AtomicU32 = AtomicU32::new(0);
        static RUNS: AtomicU32 = AtomicU32::new(0);
        fn epoch() -> u32 {
            EPOCH.load(Ordering::Relaxed)
        }
        let owner = Owner::new();
        owner.with(|| {
            let seq = RwSignal::new(0_i64);
            let tick: Signal<i64> = seq.into();
            let probe = Memo::new(move |prev: Option<&u32>| {
                reconcile_step(prev.copied(), tick, epoch, || {
                    RUNS.fetch_add(1, Ordering::Relaxed);
                })
            });
            let runs = || {
                probe.get();
                RUNS.load(Ordering::Relaxed)
            };
            assert_eq!(runs(), 0, "首跑只记键");
            seq.set(1);
            assert_eq!(runs(), 0, "只换 seq：不核对");
            EPOCH.store(1, Ordering::Relaxed);
            seq.set(2);
            assert_eq!(runs(), 1, "帧内容变了：核对");
            seq.set(3);
            assert_eq!(runs(), 1, "又一帧同内容：不核对");
        });
    }
}
