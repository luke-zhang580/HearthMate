//! 悬浮层卡牌大图（WASM 批 4 O-07b，w4-zoom）：壳在骨架 `#card-pop` 的位置放 [`OverlayZoom`]，它从 `OverlayCtx`
//! 构造 `ZoomEnv` / `OverlayZoomCfg` 交给 `components::card_zoom::OverlayCardZoomHost`（弹层本体、事件委托、裁高、
//! 文字模式都在那边）；这里放要读悬浮层帧的几样：
//!
//! - **协同高亮**（TS `shared/synergy.ts` + `overlay.ts` 1634–1700 的 `popSynergy` / `applyMemSynergy`）：三档 class
//!   `.synergy`（受影响）/ `.synergy-src`（来源）/ `.synergy-locked`（钉住整组）；键集合只留 `HashSet`（O-21），
//!   面板重建后按缓存重涂——壳在每帧与本地重建（折叠 / 视图状态等不经宿主帧的 DOM 增删）后的 rAF 里调
//!   [`synergy_repaint`]，本地重建时先经 [`reconcile_card_pop`] 核对大图锚点；
//! - **内存读卡悬停**（TS `applyMemHover`）：`hs.memReader.hoverCardId` 变了才取详情，同一张牌按缓存键重涂；
//!   弹层显示时一概不涂；
//! - **meta 行**（TS `buildPopMetaLine`）：按卡 id 多键回查投影里的瘦身 `metaStats`（[`card_id_lookup_keys`] 取
//!   `hm_contract::card_id`，与宿主同一份，D-17），竞技场局（宿主 `game.isArena`）样本不足时写「胜率 —（竞技场样本不足）」；
//! - **文字模式入口**（TS `cardPopText.ts`）：[`show_text_pop_custom`]（工具条图例）、[`text_pop_open`]、
//!   [`hide_text_pop`]——`#card-pop` 只由卡牌大图宿主一家管 class 与子节点，外部代码不直接写。
//!
//! 宿主口径：meta 行只是查表 + 拼宿主文案（宿主没有 meta 行 VM，WASM-BRIEF-w4 §6）；协同键集合是渲染层的
//! 「哪些行该亮」判断（TS 同样在渲染层算），不涉及宿主统计口径。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use hm_contract::card_id::{card_id_lookup_keys, strip_set_prefix};
use hm_contract::types::{CardDetailVM, HighlightTargetZone, PossibleCardVM};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{DomRect, Element, HtmlElement, Node};

use super::ctx::{use_overlay, OverlayCtx, PanelName};
use super::frame::{MetaLite, OverlayState};
use super::geometry::OVERLAY_HOVER_CONTAINERS;
use crate::bridge::document;
use crate::components::card_zoom::{
    self, OverlayCardZoomHost, OverlayZoomCfg, ZoomEnv, ZoomHostKind,
};
use crate::components::js_number_text;
use crate::i18n::I18n;

/// 三档协同高亮 class（TS `SYNERGY_CLASSES`）。
const SYNERGY: &str = "synergy";
const SYNERGY_SRC: &str = "synergy-src";
const SYNERGY_LOCKED: &str = "synergy-locked";
const SYNERGY_ANY_SEL: &str = ".synergy, .synergy-src, .synergy-locked";

/* ───────────────────────── 协同高亮（TS shared/overlay synergyKeySet / synergyLinked） ───────────────────────── */

/// 候选池里的卡牌 id（空串不算）。
fn pool_ids(pool: &[PossibleCardVM]) -> impl Iterator<Item = &str> {
    pool.iter()
        .map(|c| c.card_id.as_str())
        .filter(|id| !id.is_empty())
}

/// 悬停协同键集合（TS `synergyKeySet`）：来源卡 + 衍生物 + 母卡 + 动态关联（含全部分支）+ 锚点的候选池，全部剥前缀。
fn synergy_key_set(card_id: &str, det: &CardDetailVM, pool: &[PossibleCardVM]) -> HashSet<String> {
    let dynamic = det
        .dynamic
        .iter()
        .filter(|_| det.dynamic_parts.is_none())
        .chain(det.dynamic_parts.iter().flatten().map(|p| &p.dynamic));
    std::iter::once(card_id)
        .chain(det.related.iter().map(|c| c.card_id.as_str()))
        .chain(det.parents.iter().map(|c| c.card_id.as_str()))
        .chain(dynamic.flat_map(|d| {
            d.cards
                .iter()
                .chain(d.branches.iter().flatten().flat_map(|b| &b.cards))
                .map(|c| c.card_id.as_str())
        }))
        .chain(pool_ids(pool))
        .map(|id| strip_set_prefix(id).to_owned())
        .collect()
}

/// 原有跨面板联动与精确区域高亮分别缓存；重涂和钉住不丢失资格。
#[derive(Default)]
struct SynergyKeys {
    dynamic: HashSet<String>,
    highlights: HashSet<(String, HighlightTargetZone)>,
}

fn synergy_keys(card_id: &str, det: &CardDetailVM, pool: &[PossibleCardVM]) -> SynergyKeys {
    SynergyKeys {
        dynamic: synergy_key_set(card_id, det, pool),
        highlights: det
            .highlight
            .iter()
            .filter(|_| det.query_side == Some(hm_contract::types::MatchSide::Me))
            .flat_map(|h| &h.targets)
            .filter(|target| !target.card_id.is_empty())
            .map(|target| (target.card_id.clone(), target.zone))
            .collect(),
    }
}

/// 仅已知拥有者的行标记提供区域事实；牌组面板还含墓地与备牌，不能整块当牌库。
fn deck_target_zone(
    main: Option<&str>,
    gained: Option<&str>,
    known: Option<&str>,
) -> Option<HighlightTargetZone> {
    (main == Some("1") || gained == Some("1") || matches!(known, Some("top" | "bottom")))
        .then_some(HighlightTargetZone::Deck)
}

fn highlight_linked(
    card_id: Option<&str>,
    side: Option<&str>,
    zone: Option<HighlightTargetZone>,
    keys: &HashSet<(String, HighlightTargetZone)>,
) -> bool {
    let (Some(id), Some("me"), Some(zone)) = (card_id.filter(|id| !id.is_empty()), side, zone)
    else {
        return false;
    };
    keys.iter()
        .any(|(key, target_zone)| key == id && *target_zone == zone)
}

/// 某个 `[data-card-id]` 元素该不该带 `.synergy`（TS `synergyLinked`）：自身键在集合里（来源自身只在
/// `include_self` 时算），或它的「可能的牌」里有来源卡。
fn synergy_linked(
    el_card_id: Option<&str>,
    el_pool: &[PossibleCardVM],
    hover_key: &str,
    keys: &HashSet<String>,
    include_self: bool,
) -> bool {
    let Some(el_card_id) = el_card_id.filter(|id| !id.is_empty()) else {
        return false;
    };
    let self_key = strip_set_prefix(el_card_id);
    if keys.contains(self_key) && (include_self || self_key != hover_key) {
        return true;
    }
    pool_ids(el_pool).any(|k| strip_set_prefix(k) == hover_key)
}

/// 一个元素的三档：`[.synergy, .synergy-src, .synergy-locked]`（TS `applySynergyKeys` 的逐元素判断）。
fn synergy_marks(
    el_card_id: Option<&str>,
    el_pool: &[PossibleCardVM],
    hover_key: &str,
    keys: &HashSet<String>,
    include_self: bool,
    locked: bool,
) -> [bool; 3] {
    let is_src = el_card_id.is_some_and(|id| !id.is_empty() && strip_set_prefix(id) == hover_key);
    let linked = synergy_linked(el_card_id, el_pool, hover_key, keys, include_self);
    [linked, is_src, locked && (linked || is_src)]
}

/// `OverlayZoomCfg::possible_of`：候选池锚点（`data-possible-pool="1"`）的候选，按行身份回查本窗口帧（不订阅，
/// `opp::anchor_pool`）；不是候选池锚点为 `None`，是而本帧没有那一行的候选时为空表。
fn anchor_pool(anchor: &Element) -> Option<Vec<PossibleCardVM>> {
    if anchor.get_attribute("data-possible-pool").as_deref() != Some("1") {
        return None;
    }
    let entity_id = anchor.get_attribute("data-entity-id");
    let card_id = anchor.get_attribute("data-card-id");
    let pool = zoom_ctx().and_then(|ctx| {
        ctx.state
            .try_with_untracked(|s| {
                let s = s.as_ref()?;
                super::opp::anchor_pool(&s.opp, entity_id.as_deref(), card_id.as_deref())
                    .map(<[PossibleCardVM]>::to_vec)
            })
            .flatten()
    });
    Some(pool.unwrap_or_default())
}

/// 按键集合给全文档 `[data-card-id]` 涂三档（TS `applySynergyKeys`）。`toggle` 写同值不产生 DOM 变更，
/// 所以每帧重涂只改真变了的行。
fn apply_synergy_keys(hover_card_id: &str, keys: &SynergyKeys, include_self: bool, locked: bool) {
    let Some(list) = document().and_then(|d| d.query_selector_all("[data-card-id]").ok()) else {
        return;
    };
    let hover_key = strip_set_prefix(hover_card_id);
    for i in 0..list.length() {
        let Some(el) = list.item(i).and_then(|n| n.dyn_into::<Element>().ok()) else {
            continue;
        };
        let [dynamic_linked, src, _] = synergy_marks(
            el.get_attribute("data-card-id").as_deref(),
            &anchor_pool(&el).unwrap_or_default(),
            hover_key,
            &keys.dynamic,
            include_self,
            locked,
        );
        let side = el
            .closest("[data-card-side]")
            .ok()
            .flatten()
            .and_then(|owner| owner.get_attribute("data-card-side"));
        let zone = if el.closest(".play-order-block").ok().flatten().is_some() {
            Some(HighlightTargetZone::Board)
        } else if el.get_attribute("data-card-zone").as_deref() == Some("hand") {
            Some(HighlightTargetZone::Hand)
        } else {
            deck_target_zone(
                el.get_attribute("data-deck-main").as_deref(),
                el.get_attribute("data-deck-gained").as_deref(),
                el.get_attribute("data-deck-known").as_deref(),
            )
        };
        let linked = dynamic_linked
            || highlight_linked(
                el.get_attribute("data-card-id").as_deref(),
                side.as_deref(),
                zone,
                &keys.highlights,
            );
        let lock = locked && (linked || src);
        let classes = el.class_list();
        for (name, on) in [
            (SYNERGY, linked),
            (SYNERGY_SRC, src),
            (SYNERGY_LOCKED, lock),
        ] {
            let _toggled = classes.toggle_with_force(name, on);
        }
    }
}

/// 摘掉全文档的三档高亮（TS `clearSynergy`）。
fn clear_synergy() {
    let Some(list) = document().and_then(|d| d.query_selector_all(SYNERGY_ANY_SEL).ok()) else {
        return;
    };
    for i in 0..list.length() {
        if let Some(el) = list.item(i).and_then(|n| n.dyn_into::<Element>().ok()) {
            let _removed = el
                .class_list()
                .remove_3(SYNERGY, SYNERGY_SRC, SYNERGY_LOCKED);
        }
    }
}

/// 本窗口的协同高亮缓存（TS `popSynergy` 会话 + `lastMemHover` / `lastMemHoverKeys`）与帧上下文。
#[derive(Default)]
struct ZoomState {
    /// 悬浮层上下文（`OverlayZoom` 挂载时登记；卡牌大图的回调与异步任务里没有 owner，取不到 context）
    ctx: Option<OverlayCtx>,
    /// 弹层路径：来源卡 + 键集合（TS `createPopSynergy` 的 cardId / keys）
    pop: Option<(String, SynergyKeys)>,
    /// 内存读卡悬停：当前卡与键集合
    mem_hover: String,
    mem_keys: Option<SynergyKeys>,
    /// 正在取详情的那张（同一张不重复发 IPC）
    mem_pending: Option<String>,
    /// 内容来源失效后，旧的同卡请求也不能恢复缓存。
    mem_generation: u64,
}

thread_local! {
    static ZOOM: RefCell<ZoomState> = RefCell::new(ZoomState::default());
    /// 悬停容器选择器（`OVERLAY_HOVER_CONTAINERS` 的容器列拼成一条，`closest` 一次判完）
    static HOVER_SEL: String = OVERLAY_HOVER_CONTAINERS
        .iter()
        .map(|(container, _)| *container)
        .collect::<Vec<&str>>()
        .join(", ");
}

fn zoom_ctx() -> Option<OverlayCtx> {
    ZOOM.with_borrow(|z| z.ctx)
}

/// 弹层详情到达（TS `onDetails` → `popSynergy.note`）：算键集合、涂一遍并记下。
fn note_pop_synergy(card_id: &str, det: &CardDetailVM, pool: &[PossibleCardVM], locked: bool) {
    let keys = synergy_keys(card_id, det, pool);
    apply_synergy_keys(card_id, &keys, false, locked);
    ZOOM.with_borrow_mut(|z| z.pop = Some((card_id.to_owned(), keys)));
}

/// 钉住 / 取消钉住（TS `onPinChange` → `popSynergy.setLocked`）：只换 `.synergy-locked`，不重新取详情。
fn lock_pop_synergy(locked: bool) {
    ZOOM.with_borrow(|z| {
        if let Some((card_id, keys)) = &z.pop {
            apply_synergy_keys(card_id, keys, false, locked);
        }
    });
}

/// 详情换代或收起时摘高亮、丢缓存，旧同卡回包也不能恢复已作废的键集合。
///
/// 排重涂（work-fe ovl-early 预审 P3）：TS 与 06267e39 靠「下一帧」补涂内存读卡悬停；ovl-early 后只换 seq 的同内容帧
/// 不再重涂，钉住大图 → 悬停手牌 → Ctrl / Esc 收起后面板会一直没有悬停高亮，直到下次内容变化。
fn invalidate_details() {
    ZOOM.with_borrow_mut(|z| {
        z.pop = None;
        z.mem_keys = None;
        z.mem_pending = None;
        z.mem_generation += 1;
    });
    clear_synergy();
    super::request_repaint(false);
}

fn on_pop_hide() {
    invalidate_details();
    ZOOM.with_borrow_mut(|z| z.mem_hover.clear());
}

/// 帧里的内存读卡悬停卡：`None` = 还没有帧；`Some(None)` = 帧里没有悬停卡。
fn mem_hover_card(ctx: OverlayCtx) -> Option<Option<String>> {
    ctx.state
        .try_with_untracked(|s| {
            s.as_ref().map(|s| {
                s.hs.mem_reader
                    .as_ref()
                    .and_then(|m| m.hover_card_id.clone())
                    .filter(|id| !id.is_empty())
            })
        })
        .flatten()
}

/// 内存读卡悬停协同高亮（TS `applyMemHover`）：弹层显示时一概不涂；同一张牌按缓存键重涂；换了牌先摘旧高亮、
/// 取详情后再涂（游戏里悬停的那张自己也亮，`include_self`）。
fn apply_mem_hover() {
    let Some(ctx) = zoom_ctx() else {
        return;
    };
    if card_zoom::card_zoom_active() {
        return;
    }
    let Some(hover) = mem_hover_card(ctx) else {
        return;
    };
    let Some(id) = hover else {
        let had = ZOOM.with_borrow_mut(|z| {
            z.mem_keys = None;
            !std::mem::take(&mut z.mem_hover).is_empty()
        });
        if had {
            clear_synergy();
        }
        return;
    };
    let (same, cached) = ZOOM.with_borrow(|z| (z.mem_hover == id, z.mem_keys.is_some()));
    if same && cached {
        ZOOM.with_borrow(|z| {
            if let Some(keys) = &z.mem_keys {
                apply_synergy_keys(&id, keys, true, false);
            }
        });
        return;
    }
    if !same {
        clear_synergy();
        ZOOM.with_borrow_mut(|z| {
            z.mem_keys = None;
            z.mem_hover.clone_from(&id);
        });
    }
    let in_flight = ZOOM.with_borrow_mut(|z| {
        let busy = z.mem_pending.as_deref() == Some(id.as_str());
        if !busy {
            z.mem_pending = Some(id.clone());
        }
        busy
    });
    if in_flight {
        return;
    }
    let generation = ZOOM.with_borrow(|z| z.mem_generation);
    leptos::task::spawn_local(async move {
        let det = card_zoom::fetch_details(id.clone(), 0).await;
        let current = ZOOM.with_borrow_mut(|z| {
            if z.mem_generation != generation {
                return false;
            }
            if z.mem_pending.as_deref() == Some(id.as_str()) {
                z.mem_pending = None;
            }
            z.mem_hover == id
        });
        if !current || card_zoom::card_zoom_active() {
            return;
        }
        match det {
            Some(det) => {
                let keys = synergy_keys(&id, &det, &[]);
                apply_synergy_keys(&id, &keys, true, false);
                ZOOM.with_borrow_mut(|z| z.mem_keys = Some(keys));
            }
            None => ZOOM.with_borrow_mut(|z| z.mem_keys = None),
        }
    });
}

/// 面板重建后重涂协同高亮（壳在每帧 rAF 末尾调；TS `renderOverlayFrame` 末尾的 `popSynergy.repaint` +
/// `applyMemHover`）：弹层路径按缓存键集合重涂（钉住态照旧），再走一遍内存读卡悬停。没有会话时不扫文档。
pub(crate) fn synergy_repaint() {
    let locked = card_zoom::card_zoom_pinned();
    ZOOM.with_borrow(|z| {
        if let Some((card_id, keys)) = &z.pop {
            apply_synergy_keys(card_id, keys, false, locked);
        }
    });
    apply_mem_hover();
}

/// 本地重建后核对卡牌大图锚点（TS `reconcileCardPop`：跟随 / 按 cardId 找回 / 锚点丢了收起）。壳在不经宿主帧的面板
/// DOM 增删后调（`overlay::observe_local_rebuilds`，审计 a #136、c C-75）；宿主帧路径由卡牌大图宿主按帧 seq 自己做。
pub(crate) fn reconcile_card_pop() {
    card_zoom::reconcile_card_zoom();
}

/* ───────────────────────── meta 行（TS buildPopMetaLine） ───────────────────────── */

/// 按卡 id 多键回查（TS `metaOf`：`cardIdLookupKeys` 依次试）。
fn meta_of<'a>(map: &'a HashMap<String, MetaLite>, card_id: &str) -> Option<&'a MetaLite> {
    card_id_lookup_keys(card_id)
        .iter()
        .find_map(|key| map.get(key))
}

/// TS `overlayMetaNum` 的数值部分：整数原样，否则 `Math.round(n * 10) / 10`。
fn meta_num_value(n: f64) -> f64 {
    if n.fract() == 0.0 {
        n
    } else {
        hm_contract::jsfmt::js_round(n * 10.0) / 10.0
    }
}

/// TS `overlayMetaNum`（`String(n)` 走 JS，W-7）。
fn meta_num(n: f64) -> String {
    js_number_text(meta_num_value(n))
}

/// meta 行文案（TS `buildPopMetaLine`）：只写有值的胜率 / 留牌率（缺的那项不写，都缺不出这一行）；有数值就照常
/// 显示（R4，不按样本量加标记）；`sample` 时补「示例数据」后缀。`num` 是数字格式（产品 [`meta_num`]）。
fn meta_line_text(
    meta: &MetaLite,
    sample: bool,
    i18n: &I18n,
    num: &dyn Fn(f64) -> String,
) -> Option<String> {
    let mut bits = Vec::new();
    if let Some(wr) = meta.wr {
        bits.push(i18n.format("meta.wr", &[("wr", num(wr).as_str())]));
    }
    if let Some(keep) = meta.mull_keep {
        bits.push(format!(
            "{} {}%",
            i18n.text("overlay.mullKeepLabel"),
            num(keep)
        ));
    }
    if bits.is_empty() {
        return None;
    }
    if sample {
        bits.push(i18n.text("meta.sampleTag"));
    }
    Some(i18n.format("meta.line", &[("text", bits.join(" · ").as_str())]))
}

/// 一帧里某张牌的 meta 行：查 `metaStats`、带 `metaStatsSample`。
fn meta_line_of_frame(
    s: &OverlayState,
    card_id: &str,
    i18n: &I18n,
    num: &dyn Fn(f64) -> String,
) -> Option<String> {
    let meta = meta_of(s.meta_stats.as_ref()?, card_id)?;
    meta_line_text(meta, s.meta_stats_sample, i18n, num)
}

/// `OverlayZoomCfg::meta_line`：读本窗口帧（不订阅），交 [`meta_line_of_frame`]。
fn meta_line_for(card_id: &str) -> Option<String> {
    let ctx = zoom_ctx()?;
    let i18n = ctx.tr.now();
    ctx.state
        .try_with_untracked(|s| meta_line_of_frame(s.as_ref()?, card_id, &i18n, &meta_num))
        .flatten()
}

/* ───────────────────────── 宿主配置 ───────────────────────── */

/// 生成池浏览器带不带搜索框（TS `genPoolSearchEnabled`，P2-24）：全屏悬浮层 focusable:false 拿不到键盘，只在独立面板窗带。
fn gen_pool_search_enabled(solo: Option<PanelName>) -> bool {
    solo.is_some()
}

/// 节点在不在悬停容器里（TS 按 `OVERLAY_HOVER_CONTAINERS` 逐个 `bindHoverContainer`；这里文档级委托，`closest` 判）。
fn in_hover_containers(node: &Node) -> bool {
    let el = match node.dyn_ref::<Element>() {
        Some(el) => el.clone(),
        None => match node.parent_element() {
            Some(parent) => parent,
            None => return false,
        },
    };
    HOVER_SEL.with(|sel| el.closest(sel).ok().flatten().is_some())
}

/* ───────────────────────── 文字模式入口（TS cardPopText.ts） ───────────────────────── */

/// 卡牌大图会话已完整收起（含钉住的、含 `onHide` 清协同高亮）的凭据：只能经 [`hide_card_zoom_session`] 拿到，
/// [`show_text_pop_custom`] 要它——文字模式本身只清卡图会话、不发 `onHide`，图例「先收卡图再进文字模式」
/// （TS `showLegend` 的 `cardPopCtl.hide()` 在前，审计 a #110）由类型保证。
#[must_use]
pub(crate) struct CardZoomHidden(());

/// 完整收起卡牌大图会话（`card_zoom::hide_card_zoom`），交回 [`CardZoomHidden`] 凭据。
pub(crate) fn hide_card_zoom_session() -> CardZoomHidden {
    card_zoom::hide_card_zoom();
    CardZoomHidden(())
}

/// 文字浮窗（自定义正文与落位，工具条图例用）：渲染 `.pop-text > (.t，仅 title 非空) + rows()`；`rows` 在卡牌大图
/// 宿主的 owner 下执行（可 `use_context::<Tr>()`）；内容上屏后调 `place(pop, &anchor.getBoundingClientRect())` 落位。
/// 第一个参数是先收起卡牌大图的凭据（[`hide_card_zoom_session`]）。
pub(crate) fn show_text_pop_custom(
    _zoom_hidden: CardZoomHidden,
    title: &str,
    rows: fn() -> AnyView,
    anchor: &HtmlElement,
    place: fn(pop: &HtmlElement, anchor: &DomRect),
) {
    card_zoom::open_text_pop(title, rows, anchor, place);
}

/// 文字浮窗开着没有（不订阅；「再点一次收起」用）。
pub(crate) fn text_pop_open() -> bool {
    card_zoom::text_pop_is_open()
}

/// 收起文字浮窗（TS `hideTextPop`）；没开着时不动卡图。
pub(crate) fn hide_text_pop() {
    card_zoom::close_text_pop();
}

/* ───────────────────────── 组件 ───────────────────────── */

/// 悬浮层卡牌大图：壳在骨架 `#card-pop` 位置放它（body 直接子节点顺序见 WASM-BRIEF-w4 §5.2）。
#[component]
pub(crate) fn OverlayZoom() -> impl IntoView {
    let ctx = use_overlay();
    ZOOM.with_borrow_mut(|z| z.ctx = Some(ctx));
    Effect::new(move |prev: Option<()>| {
        // 只订阅对局内容；秒表、鼠标位置和重复帧不重新查询卡牌详情。
        ctx.frame.deck.with(|_| ());
        ctx.frame.opp.with(|_| ());
        ctx.frame.grave.with(|_| ());
        ctx.frame.board.with(|_| ());
        ctx.frame.effects.with(|_| ());
        ctx.frame.discover.with(|_| ());
        ctx.frame.counters.with(|_| ());
        ctx.frame.game.with(|_| ());
        if prev.is_some() {
            request_animation_frame(|| {
                ZOOM.with_borrow_mut(|z| {
                    z.mem_keys = None;
                    z.mem_pending = None;
                    z.mem_generation += 1;
                });
                card_zoom::reconcile_card_zoom();
                card_zoom::refresh_gameplay_card_zoom();
                apply_mem_hover();
            });
        }
    });
    on_cleanup(|| {
        // 线程局部只在线程退出、已经析构后才取不到，那时也无须复位
        let _reset = ZOOM.try_with(|cell| {
            if let Ok(mut z) = cell.try_borrow_mut() {
                *z = ZoomState::default();
            }
        });
    });
    let env = ZoomEnv {
        tr: ctx.tr,
        lang: ctx.frame.lang.into(),
        cards_revision: Memo::new(move |_| {
            ctx.state
                .with(|s| s.as_ref().map_or(0, |s| s.cards_db.revision))
        })
        .into(),
        match_started_at: Signal::derive(move || {
            ctx.frame
                .game
                .with(|g| g.as_ref().and_then(|g| g.match_started_at))
        }),
        frame_tick: ctx.frame.seq.into(),
        frame_key: super::ctx::content_epoch,
        kind: ZoomHostKind::Overlay,
    };
    let cfg = OverlayZoomCfg {
        gen_pool_search: gen_pool_search_enabled(ctx.solo),
        hover_root: in_hover_containers,
        possible_of: anchor_pool,
        on_details: note_pop_synergy,
        on_details_invalidated: invalidate_details,
        on_pin_change: lock_pop_synergy,
        on_hide: on_pop_hide,
        meta_line: meta_line_for,
    };
    view! { <OverlayCardZoomHost env=env cfg=cfg/> }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::types::{CardLiteVM, DynamicRelatedVM};

    fn lite(id: &str) -> CardLiteVM {
        CardLiteVM {
            card_id: id.to_owned(),
            name: id.to_owned(),
            ..CardLiteVM::default()
        }
    }

    fn keys(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|s| (*s).to_owned()).collect()
    }

    fn pool(ids: &[&str]) -> Vec<PossibleCardVM> {
        ids.iter()
            .map(|id| PossibleCardVM {
                card_id: (*id).to_owned(),
                ..PossibleCardVM::default()
            })
            .collect()
    }

    // overlayFp.test.ts「synergyKeySet / synergyLinked：CORE_/VAN_ 归一；缓存键集合足以重涂」
    #[test]
    fn synergy_key_set_and_linked_match_ts() {
        let det = CardDetailVM {
            related: vec![lite("VAN_EX1_002")],
            parents: vec![lite("EX1_003")],
            dynamic: Some(DynamicRelatedVM {
                cards: vec![lite("CORE_EX1_004")],
                ..DynamicRelatedVM::default()
            }),
            ..CardDetailVM::default()
        };
        let set = synergy_key_set(
            "CORE_EX1_001",
            &det,
            &pool(&["EX1_005", "", "CORE_EX1_006"]),
        );
        let mut sorted: Vec<&str> = set.iter().map(String::as_str).collect();
        sorted.sort_unstable();
        assert_eq!(
            sorted,
            ["EX1_001", "EX1_002", "EX1_003", "EX1_004", "EX1_005", "EX1_006"]
        );
        let hover = "EX1_001";
        let linked = |id: Option<&str>, el_pool: &[&str], include_self: bool| {
            synergy_linked(id, &pool(el_pool), hover, &set, include_self)
        };
        assert!(linked(Some("CORE_EX1_002"), &[], false));
        assert!(!linked(Some("EX1_999"), &[], false));
        assert!(!linked(None, &[], false));
        // 自身：默认不高亮；内存读卡悬停 includeSelf 时高亮
        assert!(!linked(Some("EX1_001"), &[], false));
        assert!(linked(Some("VAN_EX1_001"), &[], true));
        // 未知生成牌的可能池含悬停卡 → 高亮
        assert!(linked(Some("EX1_777"), &["EX1_888", "CORE_EX1_001"], false));
        assert!(!linked(Some("EX1_777"), &["EX1_888"], false));
    }

    /// 抽牌池分两支（克洛诺戈尔：你抽到的 / 对手抽走的，`cards` 只填第一支）：两支的牌都进协同键集合。
    #[test]
    fn synergy_key_set_covers_every_drawpool_branch() {
        use hm_contract::types::{DynamicRelatedBranchVM, DynamicRelatedKind};
        let branch = |label: &str, id: &str| DynamicRelatedBranchVM {
            label: label.to_owned(),
            cards: vec![lite(id)],
            pool_source: None,
            unknown_count: None,
        };
        let det = CardDetailVM {
            dynamic: Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Drawpool,
                cards: vec![lite("SELF_1")],
                branches: Some(vec![
                    branch("selfDraws", "SELF_1"),
                    branch("oppDraws", "OPP_1"),
                ]),
                ..DynamicRelatedVM::default()
            }),
            ..CardDetailVM::default()
        };
        let set = synergy_key_set("SRC", &det, &[]);
        assert_eq!(set, keys(&["SRC", "SELF_1", "OPP_1"]));
        assert!(synergy_linked(Some("OPP_1"), &[], "SRC", &set, false));
    }

    // overlayHandHighlightDom.test.ts ②④⑥：受影响行 .synergy、来源行 .synergy-src、钉住整组 .synergy-locked、
    // 内存悬停 includeSelf 时来源行自己也算受影响
    #[test]
    fn synergy_marks_follow_three_tiers() {
        let det = CardDetailVM {
            dynamic: Some(DynamicRelatedVM {
                cards: vec![lite("H1"), lite("H2")],
                ..DynamicRelatedVM::default()
            }),
            ..CardDetailVM::default()
        };
        let set = synergy_key_set("D1", &det, &[]);
        let marks =
            |id: &str, locked: bool| synergy_marks(Some(id), &[], "D1", &set, false, locked);
        assert_eq!(marks("H1", false), [true, false, false]);
        assert_eq!(marks("H2", false), [true, false, false]);
        assert_eq!(
            marks("D1", false),
            [false, true, false],
            "来源行只是 .synergy-src"
        );
        assert_eq!(marks("D2", false), [false, false, false]);
        // ④ 钉住
        assert_eq!(marks("H1", true), [true, false, true]);
        assert_eq!(marks("D1", true), [false, true, true]);
        assert_eq!(marks("D2", true), [false, false, false]);
        // ⑥ 内存悬停命中手牌：includeSelf
        let mem = keys(&["H1", "D1"]);
        assert_eq!(
            synergy_marks(Some("H1"), &[], "H1", &mem, true, false),
            [true, true, false]
        );
        assert_eq!(
            synergy_marks(Some("D1"), &[], "H1", &mem, true, false),
            [true, false, false]
        );
        // 没有 data-card-id 的元素什么也不涂
        assert_eq!(
            synergy_marks(Some(""), &[], "H1", &mem, true, true),
            [false, false, false]
        );
    }

    #[test]
    fn highlight_scope_preserves_side_region_and_exact_version() {
        use hm_contract::types::{HighlightTargetVM, HighlightVM};
        let det = CardDetailVM {
            query_side: Some(hm_contract::types::MatchSide::Me),
            highlight: Some(HighlightVM {
                cards: vec![lite("EX1_259")],
                targets: vec![HighlightTargetVM {
                    card_id: "EX1_259".into(),
                    zone: HighlightTargetZone::Hand,
                }],
            }),
            ..CardDetailVM::default()
        };
        let set = synergy_keys("SRC", &det, &[]);
        assert_eq!(set.dynamic, keys(&["SRC"]));
        for (id, side, zone, expected) in [
            (
                Some("EX1_259"),
                Some("me"),
                Some(HighlightTargetZone::Hand),
                true,
            ),
            (
                Some("EX1_259"),
                Some("opp"),
                Some(HighlightTargetZone::Hand),
                false,
            ),
            (
                Some("EX1_259"),
                Some("me"),
                Some(HighlightTargetZone::Deck),
                false,
            ),
            (
                Some("VAN_EX1_259"),
                Some("me"),
                Some(HighlightTargetZone::Hand),
                false,
            ),
            (
                Some("EX1_259"),
                None,
                Some(HighlightTargetZone::Hand),
                false,
            ),
            (Some("EX1_259"), Some("me"), None, false),
            (None, Some("me"), Some(HighlightTargetZone::Hand), false),
        ] {
            assert_eq!(highlight_linked(id, side, zone, &set.highlights), expected);
        }
        let without = synergy_keys("SRC", &CardDetailVM::default(), &[]);
        assert!(without.highlights.is_empty());
    }

    #[test]
    fn scoped_targets_keep_multiple_regions_and_do_not_restrict_old_dynamic() {
        use hm_contract::types::{CardDynamicPartVM, HighlightTargetVM, HighlightVM};
        let dynamic = |id: &str| DynamicRelatedVM {
            cards: vec![lite(id)],
            ..DynamicRelatedVM::default()
        };
        let detail = CardDetailVM {
            query_side: Some(hm_contract::types::MatchSide::Me),
            dynamic: Some(dynamic("SHADOWED_ROOT")),
            dynamic_parts: Some(vec![CardDynamicPartVM {
                dynamic: dynamic("ASSEMBLED"),
                ..CardDynamicPartVM::default()
            }]),
            highlight: Some(HighlightVM {
                cards: vec![lite("EX1_259")],
                targets: [HighlightTargetZone::Hand, HighlightTargetZone::Deck]
                    .into_iter()
                    .map(|zone| HighlightTargetVM {
                        card_id: "EX1_259".into(),
                        zone,
                    })
                    .collect(),
            }),
            ..CardDetailVM::default()
        };
        let set = synergy_keys("SRC", &detail, &[]);
        assert_eq!(set.dynamic, keys(&["SRC", "ASSEMBLED"]));
        assert!(synergy_linked(
            Some("CORE_ASSEMBLED"),
            &[],
            "SRC",
            &set.dynamic,
            false
        ));
        for zone in [HighlightTargetZone::Hand, HighlightTargetZone::Deck] {
            assert!(highlight_linked(
                Some("EX1_259"),
                Some("me"),
                Some(zone),
                &set.highlights
            ));
        }
        assert!(!highlight_linked(
            Some("EX1_259"),
            Some("me"),
            Some(HighlightTargetZone::Board),
            &set.highlights
        ));
        for (main, gained, known) in [
            (Some("1"), None, None),
            (None, Some("1"), None),
            (None, None, Some("top")),
            (None, None, Some("bottom")),
        ] {
            assert_eq!(
                deck_target_zone(main, gained, known),
                Some(HighlightTargetZone::Deck)
            );
        }
        assert_eq!(deck_target_zone(None, None, None), None);
        assert_eq!(deck_target_zone(Some("0"), None, Some("other")), None);
    }

    #[test]
    fn meta_of_tries_lookup_keys_in_order() {
        let mut map = HashMap::new();
        map.insert(
            "EX1_609".to_owned(),
            MetaLite {
                wr: Some(51.0),
                ..MetaLite::default()
            },
        );
        assert_eq!(meta_of(&map, "CORE_EX1_609").and_then(|m| m.wr), Some(51.0));
        assert_eq!(meta_of(&map, "EX1_609").and_then(|m| m.wr), Some(51.0));
        assert!(meta_of(&map, "EX1_610").is_none());
        assert!(meta_of(&map, "").is_none());
    }

    // overlayCounters.test.ts：overlayMetaNum(12) === '12'、overlayMetaNum(12.34) === '12.3'
    #[test]
    fn meta_num_matches_ts() {
        let text = |n: f64| crate::pages::js_num(meta_num_value(n));
        assert_eq!(text(12.0), "12");
        assert_eq!(text(12.34), "12.3");
        // Math.round 恰好一半朝 +∞（40.25 × 10 = 402.5 精确）
        assert_eq!(text(40.25), "40.3");
    }

    fn zh() -> I18n {
        crate::test_support::i18n_with(
            "zh-CN",
            &[
                ("meta.sampleTag", "示例数据（非实时统计）"),
                ("meta.wr", "胜率 {wr}%"),
                ("overlay.mullKeepLabel", "留牌率"),
                ("meta.line", "数据：{text}"),
            ],
        )
    }

    // overlay.ts buildPopMetaLine；U-7：缺的那项不写、都缺不出这一行，R4：有数值照常显示
    #[test]
    fn meta_line_writes_only_known_values() {
        let d = zh();
        let num = |n: f64| crate::pages::js_num(meta_num_value(n));
        let line = |m: &MetaLite, sample: bool| meta_line_text(m, sample, &d, &num);
        let both = MetaLite {
            wr: Some(55.5),
            mull_keep: Some(60.0),
        };
        assert_eq!(
            line(&both, false).as_deref(),
            Some("数据：胜率 55.5% · 留牌率 60%")
        );
        assert_eq!(
            line(&both, true).as_deref(),
            Some("数据：胜率 55.5% · 留牌率 60% · 示例数据（非实时统计）")
        );
        let keep_only = MetaLite {
            mull_keep: Some(40.25),
            ..MetaLite::default()
        };
        assert_eq!(
            line(&keep_only, false).as_deref(),
            Some("数据：留牌率 40.3%"),
            "没有胜率不写「胜率 —%」"
        );
        let wr_only = MetaLite {
            wr: Some(48.0),
            ..MetaLite::default()
        };
        assert_eq!(line(&wr_only, false).as_deref(), Some("数据：胜率 48%"));
        assert_eq!(line(&MetaLite::default(), false), None);
        assert_eq!(line(&MetaLite::default(), true), None, "只有示例标签也不出");
    }

    /// 卡 id 多键回查（`CORE_` 前缀归一取 `hm_contract::card_id`，逐值用例在 hm-contract `card_id::tests`）。
    #[test]
    fn meta_line_of_frame_reads_meta_stats() {
        let d = zh();
        let num = |n: f64| crate::pages::js_num(meta_num_value(n));
        let mut s = OverlayState::default();
        let keep = MetaLite {
            mull_keep: Some(50.0),
            ..MetaLite::default()
        };
        s.meta_stats = Some(HashMap::from([("EX1_609".to_owned(), keep)]));
        s.game.is_arena = Some(true);
        assert_eq!(
            meta_line_of_frame(&s, "CORE_EX1_609", &d, &num).as_deref(),
            Some("数据：留牌率 50%")
        );
        s.meta_stats_sample = true;
        assert_eq!(
            meta_line_of_frame(&s, "EX1_609", &d, &num).as_deref(),
            Some("数据：留牌率 50% · 示例数据（非实时统计）")
        );
        assert_eq!(
            meta_line_of_frame(&s, "EX1_610", &d, &num),
            None,
            "表里没有"
        );
        s.meta_stats = None;
        assert_eq!(
            meta_line_of_frame(&s, "EX1_609", &d, &num),
            None,
            "没有 metaStats"
        );
    }

    // renderShellFixes.test.ts：genPoolSearchEnabled(null / undefined / '') 为 false，SOLO_PANEL_NAMES 逐个为 true
    #[test]
    fn gen_pool_search_only_in_solo_panels() {
        assert!(!gen_pool_search_enabled(None));
        for panel in [
            PanelName::Deck,
            PanelName::Opp,
            PanelName::Bg,
            PanelName::Arena,
        ] {
            assert!(gen_pool_search_enabled(Some(panel)), "{panel:?}");
        }
    }
}
