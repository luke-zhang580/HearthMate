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

/// 文档级事件名与处理函数（统一在 `document` 上接管悬停 / 聚焦 / 按键 / 滚动）。
type DocHandler = (&'static str, fn(&Event));

/// 卡牌弹窗坐标：先放优先侧，放不下翻到另一侧，再夹进视口边距。
fn card_pop_position(p: &PopPlacement) -> (f64, f64) {
    let mut x = if p.prefer_left {
        p.anchor_left - p.pop_w - p.gap
    } else {
        p.anchor_right + p.gap
    };
    if p.prefer_left {
        if x < p.margin {
            x = p.anchor_right + p.gap;
        }
        if x + p.pop_w > p.inner_w - p.margin {
            x = p.margin.max(p.inner_w - p.pop_w - p.margin);
        }
    } else {
        if x + p.pop_w > p.inner_w - p.margin {
            x = p.anchor_left - p.pop_w - p.gap;
        }
        if x < p.margin {
            x = p.margin.max(p.inner_w - p.pop_w - p.margin);
        }
    }
    let mut y = p.anchor_top;
    if y + p.pop_h > p.inner_h - p.margin {
        y = p.margin.max(p.inner_h - p.pop_h - p.margin);
    }
    if y < p.margin {
        y = p.margin;
    }
    (x, y)
}

/// 收藏式网格列数。
fn pop_rel_gallery_cols(count: usize) -> usize {
    if count == 0 {
        1
    } else {
        count.min(GALLERY_MAX_COLS)
    }
}

/// 生成池页数：至少 1 页。
fn gen_pool_page_count(shown: usize, page_size: usize) -> usize {
    shown.div_ceil(page_size.max(1)).max(1)
}

/// 页码夹到有效范围。
fn gen_pool_page_clamp(page: usize, shown: usize, page_size: usize) -> usize {
    page.min(gen_pool_page_count(shown, page_size) - 1)
}

/// 一页的下标范围。
fn gen_pool_page_range(page: usize, len: usize, page_size: usize) -> Range<usize> {
    let start = page.saturating_mul(page_size).min(len);
    start..start.saturating_add(page_size).min(len)
}

/// 名称或 cardId 包含查询词时匹配，比较不区分大小写。
fn gen_pool_query_match(name: &str, card_id: &str, query: &str) -> bool {
    let q = query.to_lowercase();
    name.to_lowercase().contains(&q) || card_id.to_lowercase().contains(&q)
}

/// 费用 chip 的键：负数夹到 0。
fn gen_pool_cost_key(cost: i64) -> String {
    cost.max(0).to_string()
}

/// 身材筛选：`6+` 档；其余按字面相等（缺值等于空串）。
fn gen_pool_stat_match(value: Option<i64>, selected: &str) -> bool {
    if selected == "6+" {
        return value.unwrap_or(-1) >= 6;
    }
    value.map(|v| v.to_string()).unwrap_or_default() == selected
}

/// 没有牌也要出区块的动态关联。
fn dynamic_empty_ok(kind: DynamicRelatedKind) -> bool {
    matches!(
        kind,
        DynamicRelatedKind::Drawpool | DynamicRelatedKind::Oracle | DynamicRelatedKind::Genpool
    )
}

/// 动态区块可见性；宿主确认属于该池的隐藏牌可单独显示为牌背。
/// 多分支时背面牌按支算：哪一支带着自己的 `unknownCount`，背面牌就画在那一支的页签里，整块照出；
/// 一支都没带、只有整块合计的旧形状，合计归不到某一支，整块不出（拿不准就不显示）。
fn dynamic_visible(dy: &DynamicRelatedVM) -> bool {
    if let Some(branches) = dy.branches.as_deref().filter(|b| b.len() > 1) {
        if branches.iter().any(|b| branch_hidden_count(b).is_some()) {
            return true;
        }
        if hidden_count(dy).is_some() {
            return false;
        }
    }
    !dy.cards.is_empty() || hidden_count(dy).is_some() || dynamic_empty_ok(dy.kind)
}

/// 游戏隐藏了身份、宿主确定在这个池里的张数（只在确定属于时才给）。
fn hidden_count(dy: &DynamicRelatedVM) -> Option<i64> {
    dy.unknown_count.filter(|n| *n > 0)
}

/// 同上，按分支：宿主确定在这一支里的隐藏牌。
fn branch_hidden_count(branch: &DynamicRelatedBranchVM) -> Option<i64> {
    branch.unknown_count.filter(|n| *n > 0)
}

/// 来源与衍生物合计最多显示 16 张，优先分配给来源。
fn related_split(parents: usize, tokens: usize) -> (usize, usize) {
    let shown_parents = parents.min(POP_REL_MAX);
    (shown_parents, tokens.min(POP_REL_MAX - shown_parents))
}

/// 收起了几张。
fn related_hidden_count(total: usize, shown_parents: usize, shown_tokens: usize) -> usize {
    total.saturating_sub(shown_parents + shown_tokens)
}

/// 侧栏是否有区块（决定 `.has-related`）。
fn has_side_blocks(det: &CardDetailVM) -> bool {
    if det.assemble.is_some() {
        return true;
    }
    !det.parents.is_empty() || !det.related.is_empty() || has_dynamic_blocks(det)
}

fn has_dynamic_blocks(det: &CardDetailVM) -> bool {
    det.highlight.as_ref().is_some_and(|h| !h.cards.is_empty())
        || det.condition.as_ref().is_some_and(dynamic_visible)
        || det.dynamic_parts.as_ref().map_or_else(
            || det.dynamic.as_ref().is_some_and(dynamic_visible),
            |parts| parts.iter().any(|p| dynamic_visible(&p.dynamic)),
        )
}

/// 生成池标题键。
fn gen_pool_heading_key(source: Option<PoolSource>) -> &'static str {
    match source {
        Some(PoolSource::Deck) => "pop.genPoolDeck",
        Some(PoolSource::Hand) => "pop.genPoolHand",
        Some(PoolSource::Died) => "pop.genPoolDied",
        Some(PoolSource::OppDied) => "pop.genPoolOppDied",
        Some(PoolSource::OppDeck) => "pop.genPoolOppDeck",
        Some(PoolSource::OppClass) => "pop.genPoolOppClass",
        Some(PoolSource::Played) => "pop.genPoolPlayed",
        Some(PoolSource::SecretsTriggered) => "pop.genPoolSecretsTriggered",
        Some(PoolSource::Cast) => "pop.genPoolCast",
        Some(PoolSource::OppPlayed) => "pop.genPoolOppPlayed",
        Some(PoolSource::OppCast) => "pop.genPoolOppCast",
        Some(PoolSource::Discarded) => "pop.genPoolDiscarded",
        Some(PoolSource::StartingHand) => "pop.genPoolStartingHand",
        Some(PoolSource::Collectible) | None => "pop.genPool",
    }
}

/// 按生成池来源选择空态词条；对局历史来源使用本局尚无记录的表述。
fn gen_pool_empty_key(source: Option<PoolSource>) -> &'static str {
    match source {
        Some(PoolSource::Deck) => "pop.genPoolDeckEmpty",
        Some(PoolSource::Hand) => "pop.genPoolHandEmpty",
        Some(PoolSource::Died) => "pop.genPoolDiedEmpty",
        Some(PoolSource::OppDied) => "pop.genPoolOppDiedEmpty",
        Some(PoolSource::OppDeck) => "pop.genPoolNeedOppDeck",
        Some(PoolSource::Played) => "pop.genPoolPlayedEmpty",
        Some(PoolSource::SecretsTriggered) => "pop.genPoolSecretsTriggeredEmpty",
        Some(PoolSource::Cast) => "pop.genPoolCastEmpty",
        Some(PoolSource::OppPlayed) => "pop.genPoolOppPlayedEmpty",
        Some(PoolSource::OppCast) => "pop.genPoolOppCastEmpty",
        Some(PoolSource::Discarded) => "pop.genPoolDiscardedEmpty",
        Some(PoolSource::StartingHand) => "pop.genPoolStartingHandEmpty",
        Some(PoolSource::Collectible | PoolSource::OppClass) | None => "pop.genPoolEmpty",
    }
}

/// 预言类区块的两个键。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OracleKeys {
    title: &'static str,
    empty: &'static str,
}

fn oracle_pop_keys(kind: Option<OracleKind>) -> OracleKeys {
    match kind {
        Some(OracleKind::Mixtape) => OracleKeys {
            title: "pop.oracleMixtape",
            empty: "pop.oracleMixtapeEmpty",
        },
        Some(OracleKind::Held3) => OracleKeys {
            title: "pop.oracleHeld",
            empty: "pop.oracleHeldEmpty",
        },
        Some(OracleKind::Fizzle) => OracleKeys {
            title: "pop.oracleFizzle",
            empty: "pop.oracleFizzleEmpty",
        },
        Some(OracleKind::Macaw) => OracleKeys {
            title: "pop.oracleMacaw",
            empty: "pop.oracleMacawEmpty",
        },
        Some(OracleKind::Tess) | None => OracleKeys {
            title: "pop.oracle",
            empty: "pop.oracleEmpty",
        },
    }
}

/// 按动态关联类型选择标题；生成池浏览器另组标题。
/// 加成类按取材区分手牌与牌库：宿主给了 `poolSource: hand` 的写「会加成的手牌」，其余仍是牌库口径。
fn dynamic_title_key(
    kind: DynamicRelatedKind,
    affect: Option<AffectKind>,
    oracle: Option<OracleKind>,
    source: Option<PoolSource>,
) -> &'static str {
    if kind == DynamicRelatedKind::Sideboard {
        return "pop.sideboard";
    }
    match (affect, kind) {
        (Some(AffectKind::CostReduce), _) => "pop.costReduce",
        (Some(AffectKind::Buff), _) if source == Some(PoolSource::Hand) => "pop.handBuff",
        (Some(AffectKind::Buff), _) => "pop.deckBuff",
        (None, DynamicRelatedKind::Drawpool) => "pop.drawPool",
        (None, DynamicRelatedKind::Genpool) => "pop.genPool",
        (None, DynamicRelatedKind::Oracle) => oracle_pop_keys(oracle).title,
        (None, _) => "pop.affected",
    }
}

/// 优先使用字典中存在的宿主 titleKey，否则按种类选择标题词条。
fn block_title_key(tr: Tr, dy: &DynamicRelatedVM) -> &str {
    dy.title_key
        .as_deref()
        .filter(|k| tr.has(k))
        .unwrap_or_else(|| {
            dynamic_title_key(dy.kind, dy.affect_kind, dy.oracle_kind, dy.pool_source)
        })
}

/// 非生成池区块的空态键。
fn empty_key(dy: &DynamicRelatedVM) -> &'static str {
    if dy.kind == DynamicRelatedKind::Oracle {
        oracle_pop_keys(dy.oracle_kind).empty
    } else {
        "pop.drawPoolEmpty"
    }
}

/// 非生成池的空态文案；条件区块不添加空态行，
/// 「条件已满足」，要么是本局 / 本回合 / 上回合 / 牌库张数 / 起始卡组类条件此刻没有可列的牌，「牌库中已无符合条件的牌」
/// 对这些都是错话，只留标题。
fn listed_empty_key(dy: &DynamicRelatedVM, condition: bool) -> Option<&'static str> {
    (!condition).then(|| empty_key(dy))
}

/// 抽牌池分支（如克洛诺戈尔的「你抽到的 / 对手抽走的」）：各支分组列出。
fn drawpool_branches(dy: &DynamicRelatedVM) -> Option<&[DynamicRelatedBranchVM]> {
    if dy.kind != DynamicRelatedKind::Drawpool {
        return None;
    }
    dy.branches.as_deref().filter(|b| !b.is_empty())
}

/// 固定提示按「 · 」分段，首段进胶囊，其余作为说明句。
fn split_pinned_hint(full: &str) -> (String, Option<String>) {
    let mut parts = full.split(" · ");
    let badge = parts.next().unwrap_or_default().to_owned();
    let rest: Vec<&str> = parts.collect();
    (badge, (!rest.is_empty()).then(|| rest.join(" · ")))
}

/// `parseInt(raw ?? '0', 10) || 0`（锚点 `data-premium` 回读）。
fn parse_int_prefix(raw: Option<&str>) -> i64 {
    let s = raw.unwrap_or("0").trim_start();
    let (negative, digits) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    let value = digits
        .get(..end)
        .and_then(|d| d.parse::<i64>().ok())
        .unwrap_or(0);
    if negative {
        -value
    } else {
        value
    }
}

/// 弹层根 class：隐藏态只有 `hidden`；显示态按需 `is-pinned` / `has-related`。
fn pop_class(visible: bool, pinned: bool, related: bool) -> String {
    if !visible {
        return "hidden".to_owned();
    }
    let mut parts: Vec<&str> = Vec::with_capacity(2);
    if pinned {
        parts.push("is-pinned");
    }
    if related {
        parts.push("has-related");
    }
    parts.join(" ")
}

/// 译文等于键名时使用原文，否则使用译文。
fn key_or_raw(translated: String, key: &str, raw: &str) -> String {
    if translated == key {
        raw.to_owned()
    } else {
        translated
    }
}

/// cardId 插入属性选择器前仅允许字母、数字、下划线与连字符。
fn attr_value_safe(card_id: &str) -> bool {
    !card_id.is_empty()
        && card_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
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

/// 同时应用生成池的全部筛选条件，保留原牌表顺序。
fn pool_filter<'a>(cards: &'a [CardLiteVM], f: &PoolFilter) -> Vec<&'a CardLiteVM> {
    cards
        .iter()
        .filter(|c| {
            (f.query.is_empty() || gen_pool_query_match(&c.name, &c.card_id, &f.query))
                && f.cost
                    .as_deref()
                    .is_none_or(|k| gen_pool_cost_key(c.cost) == k)
                && f.kind
                    .as_deref()
                    .is_none_or(|k| c.card_type.as_deref().unwrap_or_default() == k)
                && f.atk
                    .as_deref()
                    .is_none_or(|k| gen_pool_stat_match(c.attack, k))
                && f.hp
                    .as_deref()
                    .is_none_or(|k| gen_pool_stat_match(c.health, k))
                && f.mech.as_deref().is_none_or(|k| {
                    c.mechanics
                        .as_ref()
                        .is_some_and(|m| m.iter().map(String::as_str).any(|x| x == k))
                })
        })
        .collect()
}

/// 费用 chip 按数值升序去重，并附每档张数。
fn pool_cost_chips(cards: &[CardLiteVM]) -> Vec<(String, usize)> {
    let mut costs: Vec<i64> = cards.iter().map(|c| c.cost.max(0)).collect();
    costs.sort_unstable();
    costs.dedup();
    costs
        .into_iter()
        .map(|k| {
            let n = cards.iter().filter(|c| c.cost.max(0) == k).count();
            (k.to_string(), n)
        })
        .collect()
}

/// 类型 chip 去重并按字符串字节字典序排列。
///
/// 二分有序插入与 String 的 Ord 字节字典序一致，
/// 已存在的类型不重复插入，避免额外单态化 String 稳定排序与 B 树批量构造。
/// 二分查到新类型后才克隆，不为已有类型分配新字符串。
fn pool_types(cards: &[CardLiteVM]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in cards.iter().filter_map(|c| c.card_type.as_deref()) {
        if t.is_empty() {
            continue;
        }
        if let Err(at) = out.binary_search_by(|x| x.as_str().cmp(t)) {
            out.insert(at, t.to_owned());
        }
    }
    out
}

/// 攻击或生命的有效档位多于一个时才生成 chip；小于6的逐值升序，其他归入6+。
/// 两种属性共用同一个循环，避免为两个迭代器闭包分别生成筛选与排序代码。
#[inline(never)]
fn pool_stat_chips(
    cards: &[CardLiteVM],
    stat: fn(&CardLiteVM) -> Option<i64>,
) -> Option<(Vec<i64>, bool)> {
    let mut distinct: Vec<i64> = Vec::new();
    for v in cards.iter().filter_map(stat) {
        if !distinct.contains(&v) {
            distinct.push(v);
        }
    }
    if distinct.len() <= 1 {
        return None;
    }
    let mut compact: Vec<i64> = distinct.iter().copied().filter(|n| *n < 6).collect();
    compact.sort_unstable();
    Some((compact, distinct.iter().any(|n| *n >= 6)))
}

/// 机制 chip 按次数降序，同次数保留首次出现顺序；filter_chips 再按译文和上限选择实际显示项。
fn pool_mech_chips(cards: &[CardLiteVM]) -> Vec<(String, usize)> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for mech in cards.iter().filter_map(|c| c.mechanics.as_ref()).flatten() {
        match counts.iter_mut().find(|(k, _)| k == mech) {
            Some((_, n)) => *n += 1,
            None => counts.push((mech.clone(), 1)),
        }
    }
    // 次数降序、同数保持首次出现顺序 = `sort_by_key(|a| Reverse(a.1))`。手写插入排序：只在前一项次数严格更少时前移，
    // 同数永不互换（稳定），排出的次序与稳定排序逐项相同；机制只有十几种，不值得为它单态化一份
    // (String, usize) 稳定排序的单态化。
    for i in 1..counts.len() {
        let mut j = i;
        while j > 0 && counts[j - 1].1 < counts[j].1 {
            counts.swap(j - 1, j);
            j -= 1;
        }
    }
    counts
}

/// 机制 chip 的文案：关键词取 `marker.*`，三种生成池专用机制取各自的键；字典里没有的机制不出 chip（不把内部键给用户看）。
fn mech_label(tr: Tr, mech: &str) -> Option<String> {
    let key = match mech {
        "OBJECTIVE" => "overlay.ongoingSpell".to_owned(),
        "PALADIN_AURA" => "pop.paladinAura".to_owned(),
        "OLD_GOD" => "pop.oldGod".to_owned(),
        _ => format!("marker.{mech}"),
    };
    Some(tr.get_or(&key, String::new())).filter(|label| !label.is_empty())
}

/// 前 `n` 张。
fn head(cards: &[CardLiteVM], n: usize) -> &[CardLiteVM] {
    cards.get(..n).unwrap_or(cards)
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

impl AnchorBox {
    fn of(rect: &DomRect) -> Self {
        Self {
            left: rect.left(),
            right: rect.right(),
            top: rect.top(),
        }
    }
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

fn with_session<R>(f: impl FnOnce(&mut Session) -> R) -> R {
    SESSION.with(|cell| f(&mut cell.borrow_mut()))
}

fn store() -> Option<ZoomStore> {
    with_session(|s| s.store)
}

/// 会话里的悬浮层差异（先拷出来再调里面的函数指针：回调会再进会话，不能在借用里调）。
fn overlay() -> Option<OverlayHost> {
    with_session(|s| s.ovl)
}

/// 弹层根选择器：主窗 `#main-card-pop`，悬浮层 `#card-pop`。
fn pop_sel() -> &'static str {
    match store().map(|st| st.kind) {
        Some(ZoomHostKind::Overlay) => overlay_host::POP_SEL,
        Some(ZoomHostKind::Main) | None => POP_SEL,
    }
}

/// 值没变就不写（`RwSignal::set` 不比较、写了就通知）；信号已销毁时什么也不做。
fn set_if_ne<T: PartialEq + Send + Sync + 'static>(sig: RwSignal<T>, value: T) {
    if sig.try_with_untracked(|cur| *cur != value).unwrap_or(false) {
        sig.set(value);
    }
}

fn is_pinned() -> bool {
    store().is_some_and(|st| st.pinned.try_get_untracked().unwrap_or(false))
}

/// 有当前悬停卡且弹层未隐藏时，判为可见。
fn pop_visible() -> bool {
    with_session(|s| s.hover_card_id.is_some())
        && store().is_some_and(|st| {
            st.shown
                .try_with_untracked(Option::is_some)
                .unwrap_or(false)
        })
}

/// 钉住状态变化时才写信号，并通知悬浮层高亮回调；完整隐藏由 on_hide 另行处理。
fn set_pinned(next: bool) {
    let Some(st) = store() else {
        return;
    };
    if !st
        .pinned
        .try_with_untracked(|cur| *cur != next)
        .unwrap_or(false)
    {
        return;
    }
    st.pinned.set(next);
    if let Some(o) = overlay() {
        (o.ops.on_pin_change)(&o, next);
    }
}

fn current_locale(st: ZoomStore) -> &'static str {
    st.lang
        .try_with_untracked(|lang| art_locale(lang))
        .unwrap_or(DEFAULT_LOCALE)
}

fn detail_source(st: ZoomStore) -> Option<(String, u64)> {
    st.lang
        .try_get_untracked()
        .zip(st.cards_revision.try_get_untracked())
}

/// 只跟随卡库内容与语言；热帧不重复取数，旧来源回包不能覆盖新详情。
fn refresh_details(st: ZoomStore, source: (String, u64)) {
    let Some(mut shown) = st.shown.try_get_untracked().flatten() else {
        return;
    };
    if !pop_visible() {
        return;
    }
    if shown.pool_only {
        shown.locale = current_locale(st);
        set_if_ne(st.shown, Some(shown.clone()));
    }
    if let Some(o) = overlay() {
        (o.ops.refresh_possible)(&o);
    }
    if shown.pool_only {
        return;
    }
    let request = with_session(|s| {
        if s.details_source.as_ref() == Some(&source) {
            return None;
        }
        s.details_source = Some(source);
        s.show_seq += 1;
        Some((s.show_seq, s.details_pin_after))
    });
    let Some((seq, pin_after)) = request else {
        return;
    };
    shown.locale = current_locale(st);
    let card_id = shown.card_id.clone();
    let premium = shown.premium;
    set_if_ne(st.shown, Some(shown));
    st.detail.set(Detail::Pending);
    leptos::task::spawn_local(load_details(st, card_id, premium, seq, pin_after));
}

/// 对局变化后刷新正在查看的目标池，保留现有卡面与钉住状态。
pub(crate) fn refresh_gameplay_card_zoom() {
    let Some(st) = store().filter(|_| pop_visible()) else {
        return;
    };
    let Some(shown) = st.shown.get_untracked() else {
        return;
    };
    if let Some(o) = overlay() {
        (o.ops.refresh_possible)(&o);
    }
    if shown.pool_only {
        return;
    }
    let (seq, pin_after) = with_session(|s| {
        s.show_seq += 1;
        (s.show_seq, s.details_pin_after)
    });
    leptos::task::spawn_local(load_details(
        st,
        shown.card_id,
        shown.premium,
        seq,
        pin_after,
    ));
}

/* ───────────────────────── DOM 小工具 ───────────────────────── */

fn pop_element() -> Option<HtmlElement> {
    store()?
        .pop_ref
        .try_get_untracked()
        .flatten()
        .map(HtmlElement::from)
}

fn content_root() -> Option<Element> {
    let doc = document()?;
    doc.get_element_by_id(CONTENT_ID)
        .or_else(|| doc.body().map(Element::from))
}

fn element_of(target: Option<EventTarget>) -> Option<Element> {
    target?.dyn_into::<Element>().ok()
}

fn node_of(target: Option<EventTarget>) -> Option<Node> {
    target?.dyn_into::<Node>().ok()
}

fn node_contains(parent: &Element, child: &Node) -> bool {
    parent.contains(Some(child))
}

fn matches_closest(el: &Element, selector: &str) -> bool {
    el.closest(selector).ok().flatten().is_some()
}

/// 节点在不在悬停容器里：主窗是 `#content`（缺失时 body），悬浮层是 `OVERLAY_HOVER_CONTAINERS` 那几块。
fn hover_root_contains(node: &Node) -> bool {
    match overlay() {
        Some(o) => (o.ops.in_hover_root)(&o, node),
        None => content_root().is_some_and(|root| root.contains(Some(node))),
    }
}

/// 事件目标是否位于当前宿主的悬停容器内。
fn in_container(target: Option<EventTarget>) -> bool {
    node_of(target).is_some_and(|node| hover_root_contains(&node))
}

/// 找出容器内且不属于弹层本身的卡牌锚点。
fn anchor_in_container(target: Option<EventTarget>) -> Option<Element> {
    let row = element_of(target)?.closest(ANCHOR_SEL).ok().flatten()?;
    let row_node: &Node = row.as_ref();
    if !hover_root_contains(row_node) {
        return None;
    }
    if pop_element().is_some_and(|pop| pop.contains(Some(row_node))) {
        return None;
    }
    Some(row)
}

/// 可编辑目标上按 Ctrl 不切换钉住。
fn is_editable(target: Option<EventTarget>) -> bool {
    let Some(el) = element_of(target) else {
        return false;
    };
    matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")
        || el
            .dyn_ref::<HtmlElement>()
            .is_some_and(HtmlElement::is_content_editable)
}

/// 主窗在当前页签范围内按 cardId 查找锚点。
fn find_anchor(card_id: &str) -> Option<Element> {
    if !attr_value_safe(card_id) {
        return None;
    }
    let doc = document()?;
    let selector = format!("[data-card-id=\"{card_id}\"]");
    match doc.query_selector(ACTIVE_TAB_SEL).ok().flatten() {
        Some(tab) => tab.query_selector(&selector).ok().flatten(),
        None => doc.query_selector(&selector).ok().flatten(),
    }
}

/// 找回锚点：主窗限当前 tab（[`find_anchor`]），悬浮层全文档。
fn find_anchor_any(
    card_id: &str,
    entity_id: Option<&str>,
    side: Option<MatchSide>,
) -> Option<Element> {
    if entity_id.is_some() || side.is_some() {
        let list = document()?.query_selector_all(ANCHOR_SEL).ok()?;
        return (0..list.length())
            .filter_map(|i| list.item(i)?.dyn_into::<Element>().ok())
            .find(|el| anchor_matches_card(el, Some(card_id), entity_id, side));
    }
    match overlay() {
        Some(o) => (o.ops.find_anchor)(card_id),
        None => find_anchor(card_id),
    }
}

/// 程序化入口只给了矩形：按矩形中心找行（找到且 cardId 相符才认，用于读卡名 / 品质与后续跟随）。
fn anchor_at_point(rect: &DomRect, card_id: &str) -> Option<Element> {
    let x = rect.left() + rect.width() / 2.0;
    let y = rect.top() + rect.height() / 2.0;
    let hit = document()?.element_from_point(x as f32, y as f32)?;
    let row = hit.closest(ANCHOR_SEL).ok().flatten()?;
    let inside_pop = pop_element().is_some_and(|pop| {
        let row_node: &Node = row.as_ref();
        pop.contains(Some(row_node))
    });
    (!inside_pop && row.get_attribute("data-card-id").unwrap_or_default() == card_id).then_some(row)
}

fn take_pending_anchor(card_id: &str) -> Option<Element> {
    let el = with_session(|s| s.pending_anchor.take())?;
    (el.get_attribute("data-card-id").unwrap_or_default() == card_id).then_some(el)
}

/// 锚点行上的卡面信息：行内 `.name` / `.gem` 优先，其次 dataset，最后 cardId。
struct AnchorMeta {
    name: String,
    cost: String,
    premium: u8,
}

impl AnchorMeta {
    /// 没有锚点行（或 retainAnchor：点关联卡）时的口径：名 = cardId、费 = `?`、普通品质。
    fn bare(card_id: &str) -> Self {
        Self {
            name: card_id.to_owned(),
            cost: "?".to_owned(),
            premium: 0,
        }
    }
}

fn anchor_meta(anchor: Option<&Element>, card_id: &str) -> AnchorMeta {
    let Some(el) = anchor else {
        return AnchorMeta::bare(card_id);
    };
    let text_of = |selector: &str| {
        el.query_selector(selector)
            .ok()
            .flatten()
            .and_then(|n| n.text_content())
            .filter(|t| !t.is_empty())
    };
    let attr_of = |name: &str| el.get_attribute(name).filter(|v| !v.is_empty());
    AnchorMeta {
        name: text_of(".name")
            .or_else(|| attr_of("data-card-name"))
            .unwrap_or_else(|| card_id.to_owned()),
        cost: text_of(".gem")
            .or_else(|| attr_of("data-card-cost"))
            .unwrap_or_else(|| "?".to_owned()),
        premium: premium_tier(parse_int_prefix(
            el.get_attribute("data-premium").as_deref(),
        )),
    }
}

fn viewport_size() -> (f64, f64) {
    let Some(win) = web_sys::window() else {
        return (0.0, 0.0);
    };
    let read = |v: Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue>| {
        v.ok().and_then(|v| v.as_f64()).unwrap_or(0.0)
    };
    (read(win.inner_width()), read(win.inner_height()))
}

fn positive_or(value: f64, fallback: f64) -> f64 {
    if value > 0.0 {
        value
    } else {
        fallback
    }
}

/* ───────────────────────── 会话动作：显示、隐藏与跟随 ───────────────────────── */

fn clear_hover_timer() {
    if let Some(handle) = with_session(|s| s.hover_timer.take()) {
        handle.clear();
    }
}

/// 锚点当前矩形：锚点还在 DOM 里就现量（并记下），否则用最近一次的矩形。
fn current_anchor_box() -> Option<AnchorBox> {
    let (anchor, fallback) = with_session(|s| (s.anchor.clone(), s.anchor_box));
    match anchor.filter(|a| a.is_connected()) {
        Some(el) => {
            let rect = AnchorBox::of(&el.get_bounding_client_rect());
            with_session(|s| s.anchor_box = Some(rect));
            Some(rect)
        }
        None => fallback,
    }
}

/// 悬浮层先裁高，再测量弹层尺寸，量不到时使用
/// 270×360 回退尺寸；主窗靠右、悬浮层偏左，通过 CSSOM 写 left / top。
fn position_now() {
    if !pop_visible() {
        return;
    }
    let (Some(pop), Some(anchor)) = (pop_element(), current_anchor_box()) else {
        return;
    };
    let ovl = overlay();
    if let Some(o) = ovl {
        (o.ops.fit)(&pop);
    }
    place_pop(&pop, anchor, ovl.is_some());
}

/// 按锚点矩形计算弹层坐标，通过 CSSOM 写入 left / top。
fn place_pop(pop: &HtmlElement, anchor: AnchorBox, prefer_left: bool) {
    let (inner_w, inner_h) = viewport_size();
    let (x, y) = card_pop_position(&PopPlacement {
        prefer_left,
        anchor_left: anchor.left,
        anchor_right: anchor.right,
        anchor_top: anchor.top,
        pop_w: positive_or(f64::from(pop.offset_width()), POP_W_FALLBACK),
        pop_h: positive_or(f64::from(pop.offset_height()), POP_H_FALLBACK),
        inner_w,
        inner_h,
        gap: POP_GAP,
        margin: POP_MARGIN,
    });
    // 位置没变就不写（悬浮层每帧 reconcile 都会走到这里；写同值也算一条 style 变更，`#card-pop` 的 style 变更又让命中
    // 矩形重采）。按上次写入的数值比较，不回读 CSSOM 序列化文本；缩放后的小数坐标
    // 可能被浏览器格式化为不同文本，不能据文本相等判断坐标是否改变。
    let writes = with_session(|s| place_step(&mut s.placed, (x, y)));
    let style = pop.style();
    for (prop, value) in writes.into_iter().flatten() {
        // JS `${n}px` 同口径（不链 Rust 浮点格式化）
        let mut value = super::js_number_text(value);
        value.push_str("px");
        if let Err(err) = style.set_property(prop, &value) {
            leptos::logging::warn!("[hm-ui] 卡牌大图定位 {prop} 失败：{err:?}");
        }
    }
}

/// left/top 分别与上次写入数值比较，变化才写；无上次记录（新会话、收起或
/// 文字浮窗接管后）两条都写。
fn place_changes(prev: Option<(f64, f64)>, next: (f64, f64)) -> [bool; 2] {
    match prev {
        Some((px, py)) => [px != next.0, py != next.1],
        None => [true, true],
    }
}

/// 根据 place_changes 得到本次需写入的轴，并将当前坐标保存为
/// 「上次」（会话里的 `placed`）。
fn place_step(placed: &mut Option<(f64, f64)>, at: (f64, f64)) -> [Option<(&'static str, f64)>; 2] {
    let [left, top] = place_changes(placed.replace(at), at);
    [left.then_some(("left", at.0)), top.then_some(("top", at.1))]
}

/// 会话里与锚点有关的几项清空（[`clear_card_session`]）：之后可能有别人写 left / top（图例的自定义落位），落位记忆
/// `placed` 一并作废，下次落位两条都写。
fn forget_anchor(s: &mut Session) {
    s.hover_card_id = None;
    s.anchor = None;
    s.anchor_box = None;
    s.anchor_card_id = None;
    s.anchor_entity_id = None;
    s.anchor_side = None;
    s.query = None;
    s.placed = None;
}

/// 清理卡牌会话、悬停计时与钉住状态，并收起卡图内容。
/// 悬浮层打开文字浮窗时也走它（卡图与文字模式互斥，文字浮窗收起时才走完整的 [`zoom_hide`]）。
fn clear_card_session() -> Option<ZoomStore> {
    clear_hover_timer();
    with_session(forget_anchor);
    let st = store()?;
    set_if_ne(st.pinned, false);
    set_if_ne(st.shown, None);
    if st
        .detail
        .try_with_untracked(|d| !matches!(d, Detail::Pending))
        .unwrap_or(false)
    {
        st.detail.set(Detail::Pending);
    }
    Some(st)
}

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

/// 已钉住、按住 Ctrl、移到另一锚点或移入弹层时保持显示。
fn should_keep_on_leave(to: Option<&Element>, ctrl: bool) -> bool {
    if is_pinned() {
        return true;
    }
    if ctrl && pop_visible() {
        set_pinned(true);
        return true;
    }
    to.is_some_and(|el| matches_closest(el, ANCHOR_SEL) || matches_closest(el, pop_sel()))
}

fn anchor_side(anchor: &Element) -> Option<MatchSide> {
    match anchor
        .closest("[data-card-side]")
        .ok()??
        .get_attribute("data-card-side")?
        .as_str()
    {
        "me" => Some(MatchSide::Me),
        "opp" => Some(MatchSide::Opp),
        _ => None,
    }
}

fn anchor_query(anchor: Option<&Element>, st: ZoomStore) -> Option<CardQueryContext> {
    let anchor = anchor?;
    let entity_id = match anchor.get_attribute("data-entity-id") {
        Some(id) => Some(id.parse::<i64>().ok().filter(|n| *n > 0)?),
        None => None,
    };
    Some(CardQueryContext {
        side: anchor_side(anchor)?,
        entity_id,
        match_started_at: st.match_started_at.get_untracked().filter(|n| *n > 0)?,
    })
}

fn query_current(st: ZoomStore, query: Option<&CardQueryContext>) -> bool {
    query.is_none_or(|q| st.match_started_at.get_untracked() == Some(q.match_started_at))
}

/// 手牌行按位置复用后，必须核对当前身份，不能仅凭节点仍在就认作原来的牌。
fn anchor_matches_card(
    anchor: &Element,
    card_id: Option<&str>,
    entity_id: Option<&str>,
    side: Option<MatchSide>,
) -> bool {
    if !anchor.is_connected() || side.is_some_and(|s| anchor_side(anchor) != Some(s)) {
        return false;
    }
    if entity_id.is_some_and(|id| anchor.get_attribute("data-entity-id").as_deref() != Some(id)) {
        return false;
    }
    let current = anchor.get_attribute("data-card-id");
    match card_id {
        Some(POOL_ONLY_CARD_ID) => {
            current.as_deref().is_none_or(str::is_empty)
                && anchor.get_attribute("data-possible-pool").as_deref() == Some("1")
        }
        Some(id) => current.as_deref() == Some(id),
        None => false,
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

/// `get-card-details`（悬浮层的内存读卡悬停也经它取详情，`overlay::zoom`）。
pub(crate) async fn fetch_details(card_id: String, premium: u8) -> Option<CardDetailVM> {
    fetch_details_context(card_id, premium, None)
        .await
        .map(|(det, _)| det)
}

/// 详情连同回包原树（[`Session::details_tree`] 按原树比较内容）。
fn detail_with_tree(
    v: &serde_json::Value,
) -> Result<Option<(CardDetailVM, serde_json::Value)>, serde_json::Error> {
    Ok(crate::tree_de::card_detail(v)?.map(|det| (det, v.clone())))
}

async fn fetch_details_context(
    card_id: String,
    premium: u8,
    context: Option<CardQueryContext>,
) -> Option<(CardDetailVM, serde_json::Value)> {
    let args = CardDetailsArgs {
        card_id,
        premium,
        context,
    };
    // 回包是 CardDetailVM 或 null（空 id）；越权 / 非法入参回失败信封（按信封收，不算形状不符）。三者与桥拒绝
    // 一并按失败处理（大图只留卡图）；真正的形状不符由桥按命令名落宿主日志。
    // `cmd_reply` 而不是把 `IpcReply` 当 `cmd` 的回包类型：后者经 `IpcReply` 手写的 `Deserialize`，卡面详情整棵
    // 类型多编一份 `serde_json` `&Value` 后端；两路成败 / 变体 / 报错文本相同（`bridge::ipc_reply_from_tree` 单测）
    match crate::bridge::cmd_reply_with(DETAILS_CMD, &args, detail_with_tree).await {
        Ok(IpcReply::Data(det)) => det,
        Ok(IpcReply::Failed(_)) | Err(_) => None,
    }
}

/// 有锚点但已脱离 DOM 时算丢失；仅给矩形的程序化入口不算锚点丢失。
fn anchor_lost() -> bool {
    with_session(|s| match &s.anchor {
        Some(a) => !anchor_matches_card(
            a,
            s.anchor_card_id.as_deref(),
            s.anchor_entity_id.as_deref(),
            s.anchor_side,
        ),
        None => s.anchor_box.is_none(),
    })
}

async fn load_details(st: ZoomStore, card_id: String, premium: u8, seq: u64, pin_after: bool) {
    let query = with_session(|s| s.query.clone());
    if !query_current(st, query.as_ref()) {
        zoom_hide();
        return;
    }
    let fetched = fetch_details_context(card_id.clone(), premium, query.clone()).await;
    let source = detail_source(st);
    let current = with_session(|s| {
        query_current(st, query.as_ref())
            && s.query == query
            && s.show_seq == seq
            && s.hover_card_id.as_deref() == Some(card_id.as_str())
            && source.is_some()
            && s.details_source == source
    });
    if current {
        let (details, tree) = match fetched {
            Some((det, tree)) => (Some(Arc::new(det)), Some(tree)),
            None => (None, None),
        };
        let ovl = overlay();
        // 悬浮层：协同高亮记键集合、meta 行
        if let (Some(o), Some(det)) = (ovl, details.as_deref()) {
            (o.ops.after_details)(&o, &card_id, det);
        }
        let ready = details.is_some();
        // 对局帧触发的同卡刷新：内容与在显示的相同就不写，侧栏不重建
        let unchanged = ready
            && st
                .detail
                .try_with_untracked(|d| matches!(d, Detail::Ready(_)))
                .unwrap_or(false)
            && with_session(|s| s.details_tree == tree);
        if !unchanged {
            with_session(|s| s.details_tree = tree);
            st.detail.set(match details {
                Some(det) => Detail::Ready(det),
                None => Detail::Failed,
            });
        }
        // 主窗 hideWhenDetailAnchorLost=false：锚点丢了也按旧矩形定位，不收起；
        // 悬浮层为 true：等详情期间列表重建、锚点已脱离 DOM 时收起，免得大图按旧矩形跳位
        if ready && ovl.is_some() && anchor_lost() {
            zoom_hide();
        } else {
            request_animation_frame(position_now);
        }
        if pin_after && pop_visible() {
            set_pinned(true);
        }
    }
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

fn show_from_anchor(row: Element) {
    if !row.is_connected() {
        return;
    }
    // 延迟悬停期间行可能已被复用，身份必须在真正打开时读取。
    let card_id = row.get_attribute("data-card-id").unwrap_or_default();
    let rect = row.get_bounding_client_rect();
    with_session(|s| s.pending_anchor = Some(row));
    show_card_zoom(&card_id, rect);
}

fn on_mouseover(ev: &Event) {
    let Some(me) = ev.dyn_ref::<MouseEvent>() else {
        return;
    };
    let Some(row) = anchor_in_container(ev.target()) else {
        return;
    };
    if node_of(me.related_target()).is_some_and(|from| node_contains(&row, &from)) {
        return;
    }
    clear_hover_timer();
    if let Some(handle) = crate::timers::timeout(move || show_from_anchor(row), HOVER_DELAY) {
        with_session(|s| s.hover_timer = Some(handle));
    }
}

fn on_mouseout(ev: &Event) {
    let Some(me) = ev.dyn_ref::<MouseEvent>() else {
        return;
    };
    let Some(row) = anchor_in_container(ev.target()) else {
        return;
    };
    let to = me.related_target();
    if node_of(to.clone()).is_some_and(|n| node_contains(&row, &n)) {
        return;
    }
    clear_hover_timer();
    if should_keep_on_leave(element_of(to).as_ref(), me.ctrl_key()) {
        return;
    }
    zoom_hide();
}

/// 键盘聚焦立即出图；紧跟在鼠标按下之后的那次 focusin 不接管。
fn on_focusin(ev: &Event) {
    let target = ev.target();
    if !in_container(target.clone()) {
        return;
    }
    if with_session(|s| std::mem::take(&mut s.pointer_focus)) {
        return;
    }
    let Some(row) = anchor_in_container(target) else {
        return;
    };
    clear_hover_timer();
    show_from_anchor(row);
}

fn on_focusout(ev: &Event) {
    let Some(fe) = ev.dyn_ref::<FocusEvent>() else {
        return;
    };
    let Some(row) = anchor_in_container(ev.target()) else {
        return;
    };
    let to = fe.related_target();
    if node_of(to.clone()).is_some_and(|n| node_contains(&row, &n)) {
        return;
    }
    if element_of(to).is_some_and(|el| matches_closest(&el, pop_sel())) {
        return;
    }
    if is_pinned() {
        return;
    }
    zoom_hide();
}

fn on_pointerdown(ev: &Event) {
    if in_container(ev.target()) {
        with_session(|s| s.pointer_focus = true);
    }
}

/// 按键把「鼠标按下」标记作废，免得键盘聚焦被一次无关的点击吞掉。
fn on_document_keydown(_ev: &Event) {
    with_session(|s| s.pointer_focus = false);
}

/// 容器及其内层滚动（捕获阶段）：未钉住收起，已钉住跟随锚点。
fn on_scroll(ev: &Event) {
    if !in_container(ev.target()) {
        return;
    }
    if is_pinned() {
        zoom_reconcile();
    } else {
        zoom_hide();
    }
}

/// 主窗可聚焦：Ctrl 直接切换钉住 / 关闭（输入框里不接管）。
fn on_window_keydown(ev: &Event) {
    let Some(ke) = ev.dyn_ref::<KeyboardEvent>() else {
        return;
    };
    if ke.key() != "Control" || ke.repeat() || is_editable(ev.target()) {
        return;
    }
    toggle_pin_or_hide();
}

fn listen(target: &EventTarget, name: &str, capture: bool, handler: fn(&Event)) {
    let callback = Closure::<dyn FnMut(Event)>::new(move |ev: Event| handler(&ev));
    if let Err(err) = target.add_event_listener_with_callback_and_bool(
        name,
        callback.as_ref().unchecked_ref(),
        capture,
    ) {
        leptos::logging::warn!("[hm-ui] 卡牌大图监听 {name} 失败：{err:?}");
    }
    // 页面生命周期内只挂一次（`listening` 闸门），回调常驻
    callback.forget();
}

fn install_listeners() {
    if with_session(|s| std::mem::replace(&mut s.listening, true)) {
        return;
    }
    let Some(win) = web_sys::window() else {
        return;
    };
    let Some(doc) = win.document() else {
        return;
    };
    let document_handlers: [DocHandler; 7] = [
        ("mouseover", on_mouseover),
        ("mouseout", on_mouseout),
        ("focusin", on_focusin),
        ("focusout", on_focusout),
        ("pointerdown", on_pointerdown),
        ("keydown", on_document_keydown),
        ("scroll", on_scroll),
    ];
    for (name, handler) in document_handlers {
        listen(&doc, name, true, handler);
    }
    listen(&win, "keydown", false, on_window_keydown);
}

fn on_pop_leave(ev: &MouseEvent) {
    // 悬浮层 guardPopLeave：落点仍在弹层里 / 指针几何上没离开弹层（穿透区的假 mouseleave）时保持
    if let (Some(o), Some(pop)) = (overlay(), pop_element()) {
        if (o.ops.guard_leave)(&pop, ev) {
            return;
        }
    }
    let to = element_of(ev.related_target());
    if should_keep_on_leave(to.as_ref(), ev.ctrl_key()) {
        return;
    }
    zoom_hide();
}

/// 点击关联卡时换卡不换锚点，并在详情落定后钉住。
fn on_pop_click(ev: &MouseEvent) {
    let Some(cell) =
        element_of(ev.target()).and_then(|el| el.closest(".pop-rel-card").ok().flatten())
    else {
        return;
    };
    ev.prevent_default();
    ev.stop_propagation();
    let next = cell.get_attribute("data-card-id").unwrap_or_default();
    let (current, has_anchor) = with_session(|s| {
        let live = s.anchor.as_ref().is_some_and(|a| a.is_connected());
        (s.hover_card_id.clone(), live || s.anchor_box.is_some())
    });
    if next.is_empty() || current.as_deref() == Some(next.as_str()) || !has_anchor {
        return;
    }
    zoom_show(ShowReq {
        card_id: next,
        anchor: None,
        anchor_box: None,
        retain_anchor: true,
        pin_after: true,
    });
}

/* ───────────────────────── 视图 ───────────────────────── */

/// 详情（已到达时；读信号，响应式）。
fn ready_detail(st: ZoomStore) -> Option<Arc<CardDetailVM>> {
    st.detail.with(|d| match d {
        Detail::Ready(det) => Some(Arc::clone(det)),
        Detail::Pending | Detail::Failed => None,
    })
}

/// 相关卡完整卡面：可再点进这张牌；卡图全失败换成「费用 卡名」。
fn pop_rel_card(card: &CardLiteVM, locale: &'static str) -> impl IntoView {
    let card_id = card.card_id.clone();
    let name = card.name.clone();
    let cost = card.cost;
    let urls = card_art_render_urls(locale, &card_id, 0, 512);
    let count = urls.len();
    let idx = RwSignal::new(0_usize);
    let failed = Memo::new(move |_| idx.get() >= count);
    let fallback = format!("{cost} {name}");
    let alt = name.clone();
    let label = name.clone();
    let face = move || {
        if failed.get() {
            Either::Left(view! { <div class="pop-fallback">{fallback.clone()}</div> })
        } else {
            let urls = urls.clone();
            Either::Right(view! {
                <img
                    alt=alt.clone()
                    decoding="async"
                    src=move || urls.get(idx.get()).cloned()
                    on:error=move |_| idx.update(|i| *i += 1)
                />
            })
        }
    };
    view! {
        <button
            type="button"
            class="pop-rel-card"
            data-card-id=card_id
            data-card-name=name
            data-card-cost=cost.to_string()
            aria-label=label
        >
            {face}
        </button>
    }
}

/// 一组相关卡：组标题（`head_class`，通常是 `pop-title`）+ `.pop-rel-grid.gallery`（列数经 `--pop-rel-cols`）。
/// `backs`：游戏隐藏身份、确定在池里的张数，排在末尾画成一张背面朝上的牌并写「×n」。
/// 多个静态 / 动态池共用同一份视图构建代码，避免在每个父视图内重复展开完整卡牌网格。
#[inline(never)]
fn pop_rel_group(
    head_class: &'static str,
    title: String,
    cards: Vec<&CardLiteVM>,
    backs: Option<i64>,
    locale: &'static str,
) -> Option<AnyView> {
    if cards.is_empty() && backs.is_none() {
        return None;
    }
    let cols = pop_rel_gallery_cols(cards.len() + usize::from(backs.is_some())).to_string();
    let cols_var = cols.clone();
    let cells = cards
        .into_iter()
        .map(|c| pop_rel_card(c, locale))
        .map(IntoAny::into_any)
        .collect_view();
    let back = backs.map(|n| {
        view! { <div class="pop-rel-card pop-back">{format!("×{n}")}</div> }
    });
    Some(
        view! {
            <div class=head_class>{title}</div>
            <div class="pop-rel-grid gallery" data-cols=cols style=("--pop-rel-cols", cols_var)>
                {cells}
                {back}
            </div>
        }
        .into_any(),
    )
}

#[inline(never)]
fn detail_note(text: String) -> AnyView {
    view! { <div class="pop-meta">{text}</div> }.into_any()
}

/// 来源 / 衍生物区块。
#[inline(never)]
fn related_section(det: &CardDetailVM, tr: Tr, locale: &'static str) -> Option<AnyView> {
    let total = det.parents.len() + det.related.len();
    if total == 0 && det.assemble.is_none() {
        return None;
    }
    let assembled = det
        .assemble
        .as_ref()
        .map(|text| detail_note(tr.assemble_text(text)));
    let (shown_parents, shown_tokens) = related_split(det.parents.len(), det.related.len());
    let related_label = tr.t("pop.related")();
    let token_title = if det.related.len() > 1 {
        format!("{related_label} ×{}", det.related.len())
    } else {
        related_label
    };
    let hidden = related_hidden_count(total, shown_parents, shown_tokens);
    let more = (hidden > 0).then(|| {
        let n = hidden.to_string();
        view! { <div class="pop-rel-more">{tr.fmt("pop.more", &[("n", n.as_str())])}</div> }
    });
    let parents = pop_rel_group(
        "pop-title",
        tr.t("pop.sources")(),
        head(&det.parents, shown_parents).iter().collect(),
        None,
        locale,
    );
    let tokens = pop_rel_group(
        "pop-title",
        token_title,
        head(&det.related, shown_tokens).iter().collect(),
        None,
        locale,
    );
    Some(
        view! { <div class="pop-related-wrap pop-related">{assembled}{parents}{tokens}{more}</div> }
            .into_any(),
    )
}

/// 对局动态关联区块：备牌区 / 受影响的牌 / 抽牌池 / 预言 / 生成池。拼装牌（`dynamicParts`）
/// 拼装牌按半段展示，半段文案在前；对手视角说明放在最前。对局上下文由详情请求携带，
/// 此处仅按宿主返回的动态、条件与独立高亮区块渲染。search 决定生成池是否允许搜索框，
/// 全屏穿透层不启用键盘搜索，主窗与可聚焦的独立面板窗可以启用。
#[inline(never)]
fn dynamic_section(
    det: &Arc<CardDetailVM>,
    tr: Tr,
    locale: &'static str,
    search: bool,
) -> Option<AnyView> {
    if let Some(parts) = &det.dynamic_parts {
        let mut blocks: Vec<AnyView> = Vec::new();
        if let Some(note) = perspective_note(det.query_side, tr) {
            blocks.push(note);
        }
        let lead = blocks.len();
        for (index, part) in parts.iter().enumerate() {
            let data = PoolData {
                detail: Arc::clone(det),
                part: Some(index),
            };
            let Some(body) = dynamic_pool_section(&data, None, tr, locale, search) else {
                continue;
            };
            let label =
                detail_note(part.label[usize::from(Lang::from_tag(locale) == Lang::ZhCn)].clone());
            let source = part.source.card_id.clone();
            let half = part.half;
            blocks.push(view! { <div data-assemble-half=half data-pool-source-card=source>{label}{body}</div> }.into_any());
        }
        blocks.extend(condition_section(det, tr, locale));
        blocks.extend(highlight_section(det, tr, locale));
        return (blocks.len() > lead).then(|| blocks.into_any());
    }
    let data = PoolData {
        detail: Arc::clone(det),
        part: None,
    };
    let main = dynamic_pool_section(&data, det.query_side, tr, locale, search);
    let condition = condition_section(det, tr, locale);
    let highlight = highlight_section(det, tr, locale);
    (main.is_some() || condition.is_some() || highlight.is_some())
        .then(|| view! { {main}{condition}{highlight} }.into_any())
}

/// 「对手视角」说明（查询方是对手时出）。
fn perspective_note(side: Option<MatchSide>, tr: Tr) -> Option<AnyView> {
    (side == Some(MatchSide::Opp)).then(|| detail_note(tr.get("pop.opponentPerspective")))
}

#[inline(never)]
fn dynamic_pool_section(
    data: &PoolData,
    side: Option<MatchSide>,
    tr: Tr,
    locale: &'static str,
    search: bool,
) -> Option<AnyView> {
    let dy = data.dynamic()?;
    if !dynamic_visible(dy) {
        return None;
    }
    let perspective = perspective_note(side, tr);
    let genpool = dy.kind == DynamicRelatedKind::Genpool;
    let body = if genpool {
        gen_pool_browser(data, tr, locale, search).into_any()
    } else {
        listed_body(dy, tr, locale, false)
    };
    // 生成池打 .pop-genpool：悬浮层裁高时据此认出「已分页、禁止再裁行」的网格
    let class = if genpool {
        "pop-related-wrap pop-dynamic pop-genpool"
    } else {
        "pop-related-wrap pop-dynamic"
    };
    Some(view! { <div class=class>{perspective}{body}</div> }.into_any())
}

/// 独立协同清单与生成池、拼装区块及抽牌条件并存。
fn highlight_section(det: &CardDetailVM, tr: Tr, locale: &'static str) -> Option<AnyView> {
    let highlight = det.highlight.as_ref().filter(|h| !h.cards.is_empty())?;
    let body = pop_rel_group(
        "pop-title",
        tr.get("pop.synergy"),
        highlight.cards.iter().collect(),
        None,
        locale,
    );
    Some(view! { <div class="pop-related-wrap pop-dynamic pop-highlight">{body}</div> }.into_any())
}

/// 条件区块使用抽牌池式布局，与动态和独立高亮区块并存；空列表仅留标题
/// （[`listed_empty_key`]）。
fn condition_section(det: &CardDetailVM, tr: Tr, locale: &'static str) -> Option<AnyView> {
    let dy = det.condition.as_ref().filter(|dy| dynamic_visible(dy))?;
    let body = listed_body(dy, tr, locale, true);
    Some(view! { <div class="pop-related-wrap pop-dynamic">{body}</div> }.into_any())
}

/// 非生成池区块的正文：抽牌池分支各成一组，其余一张列表；背面牌计进张数。`condition` 是条件区块
/// （空列表不写空态行，见 [`listed_empty_key`]）。
fn listed_body(dy: &DynamicRelatedVM, tr: Tr, locale: &'static str, condition: bool) -> AnyView {
    let backs = hidden_count(dy);
    let empty_row = || {
        listed_empty_key(dy, condition)
            .map(|key| view! { <div class="pop-rel-more">{tr.fmt(key, &[])}</div> })
    };
    if let Some(branches) = drawpool_branches(dy) {
        let title = tr.fmt(block_title_key(tr, dy), &[]);
        // 每个抽牌分支独立成组；这里的牌背参数读取整块 hidden_count。
        let groups: Vec<AnyView> = branches
            .iter()
            .filter_map(|b| {
                let n = (b.cards.len() as i64).saturating_add(backs.unwrap_or(0));
                let label = format!("{} ×{n}", branch_label(tr, &b.label));
                let cards = head(&b.cards, POP_REL_MAX).iter().collect();
                pop_rel_group("pop-meta", label, cards, backs, locale)
            })
            .collect();
        let empty = groups.is_empty().then(empty_row).flatten();
        view! {
            <div class="pop-title">{title}</div>
            {groups}
            {empty}
        }
        .into_any()
    } else {
        let mut title = tr.fmt(block_title_key(tr, dy), &[]);
        // 有背面牌时标题写总数（已知 + 背面）
        if let Some(n) = backs {
            title = format!("{title} ×{}", n.saturating_add(dy.cards.len() as i64));
        }
        if dy.cards.is_empty() && backs.is_none() {
            view! {
                <div class="pop-title">{title}</div>
                {empty_row()}
            }
            .into_any()
        } else {
            let cards = head(&dy.cards, POP_REL_MAX).iter().collect();
            pop_rel_group("pop-title", title, cards, backs, locale).into_any()
        }
    }
}

/// 生成池借用当前详情；每个半段只记录索引，避免复制候选、分支和完整组件表。
#[derive(Clone)]
struct PoolData {
    detail: Arc<CardDetailVM>,
    part: Option<usize>,
}

impl PoolData {
    fn dynamic(&self) -> Option<&DynamicRelatedVM> {
        match self.part {
            Some(index) => self
                .detail
                .dynamic_parts
                .as_ref()?
                .get(index)
                .map(|p| &p.dynamic),
            None => self.detail.dynamic.as_ref(),
        }
    }

    fn branches(&self) -> &[DynamicRelatedBranchVM] {
        self.dynamic()
            .and_then(|d| d.branches.as_deref())
            .unwrap_or_default()
    }

    fn active(&self, branch: usize) -> (&[CardLiteVM], Option<PoolSource>) {
        let Some(dy) = self.dynamic() else {
            return (&[], None);
        };
        if self.branches().is_empty() {
            return (dy.cards.as_slice(), dy.pool_source);
        }
        match self.branches().get(branch) {
            Some(b) => (b.cards.as_slice(), b.pool_source),
            None => (&[], None),
        }
    }

    /// 当前页签的背面牌张数：有分支时取这一支自己的 `unknownCount`，无分支取整块的。
    /// 只给了整块合计的单支旧形状照整块判（宿主给单支池时两处写的是同一个数）。
    fn backs(&self, branch: usize) -> Option<i64> {
        let dy = self.dynamic()?;
        let branches = self.branches();
        if branches.is_empty() {
            return hidden_count(dy);
        }
        let own = branch_hidden_count(branches.get(branch)?);
        own.or_else(|| (branches.len() == 1).then(|| hidden_count(dy)).flatten())
    }

    /// 任一页签有背面牌。它们费用、类型都不明，搜索词跨页签保留，所以有一支带背面牌时整个浏览器都不出搜索框。
    fn has_backs(&self) -> bool {
        let tabs = self.branches().len().max(1);
        (0..tabs).any(|branch| self.backs(branch).is_some())
    }
}

/// 生成池浏览器的三个信号。
#[derive(Clone, Copy)]
struct PoolCtl {
    branch: RwSignal<usize>,
    filter: RwSignal<PoolFilter>,
    page: RwSignal<usize>,
}

/// 分支 / 类型标签：`pop.pool_<label>`，缺译显示原文。
fn branch_label(tr: Tr, label: &str) -> String {
    let key = format!("pop.pool_{label}");
    key_or_raw(tr.fmt(&key, &[]), &key, label)
}

/// 一枚筛选 chip：再点一次取消。
///
/// 回调装箱后交给非泛型的 [`pool_chip_view`]：六个调用点的按钮视图（含 `on:click` 闭包类型）只单态化
/// 一份；调用方本来就 `.into_any()`，这里直接给 `AnyView`（`AnyView::into_any` 原样返回），DOM 与事件逐项不变。
fn pool_chip(
    label: String,
    key: String,
    selected: Option<String>,
    on_pick: impl Fn(Option<String>) + 'static,
) -> AnyView {
    pool_chip_view(label, key, selected, false, Box::new(on_pick))
}

/// [`pool_chip`] 与翻页按钮共用的非泛型本体。
#[inline(never)]
fn pool_chip_view(
    label: String,
    key: String,
    selected: Option<String>,
    disabled: bool,
    on_pick: Box<dyn Fn(Option<String>)>,
) -> AnyView {
    let active = selected.as_deref() == Some(key.as_str());
    let class = if active {
        "pop-cost-chip active"
    } else {
        "pop-cost-chip"
    };
    view! {
        <button
            type="button"
            class=class
            disabled=disabled
            on:click=move |ev| {
                ev.prevent_default();
                ev.stop_propagation();
                on_pick((!active).then(|| key.clone()));
            }
        >
            {label}
        </button>
    }
    .into_any()
}

/// 点击当前分支回到第0支；切换时清除筛选与页码，保留搜索词。
/// 页签上的张数 = 这一支的已知牌 + 它自己的背面牌。
fn branch_chips(data: &PoolData, ctl: PoolCtl, tr: Tr) -> Vec<AnyView> {
    let current = ctl.branch.get().to_string();
    data.branches()
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let total = (b.cards.len() as i64).saturating_add(data.backs(i).unwrap_or(0));
            let label = format!("{} ×{total}", branch_label(tr, &b.label));
            pool_chip(label, i.to_string(), Some(current.clone()), move |next| {
                ctl.branch
                    .set(next.and_then(|n| n.parse().ok()).unwrap_or(0));
                ctl.filter.update(|f| {
                    *f = PoolFilter {
                        query: std::mem::take(&mut f.query),
                        ..PoolFilter::default()
                    };
                });
                ctl.page.set(0);
            })
            .into_any()
        })
        .collect()
}

/// 身材 chip 一组（攻或血）。
fn stat_chips(
    out: &mut Vec<AnyView>,
    values: Option<(Vec<i64>, bool)>,
    labels: (&'static str, &'static str),
    selected: Option<String>,
    ctl: PoolCtl,
    tr: Tr,
    set: fn(&mut PoolFilter, Option<String>),
) {
    let Some((compact, six_plus)) = values else {
        return;
    };
    let pick = move |next: Option<String>| {
        ctl.filter.update(|f| set(f, next));
        ctl.page.set(0);
    };
    for n in compact {
        let n_text = n.to_string();
        let label = tr.fmt(labels.0, &[("n", n_text.as_str())]);
        out.push(pool_chip(label, n_text, selected.clone(), pick).into_any());
    }
    if six_plus {
        let label = tr.fmt(labels.1, &[]);
        out.push(pool_chip(label, "6+".to_owned(), selected, pick).into_any());
    }
}

/// 筛选 chip 顺序：费用（含全部）、类型、攻击、生命、机制。
fn filter_chips(data: &PoolData, ctl: PoolCtl, tr: Tr) -> Vec<AnyView> {
    let f = ctl.filter.get();
    let (cards, _) = data.active(ctl.branch.get());
    let mut out: Vec<AnyView> = Vec::new();
    let costs = pool_cost_chips(cards);
    if costs.len() > 1 {
        let all_selected = Some(f.cost.clone().unwrap_or_default());
        out.push(
            pool_chip(
                tr.t("pop.genPoolAll")(),
                String::new(),
                all_selected,
                move |_| {
                    ctl.filter.update(|f| f.cost = None);
                    ctl.page.set(0);
                },
            )
            .into_any(),
        );
        for (key, n) in costs {
            let label = format!("{key}×{n}");
            out.push(
                pool_chip(label, key, f.cost.clone(), move |next| {
                    ctl.filter.update(|f| f.cost = next);
                    ctl.page.set(0);
                })
                .into_any(),
            );
        }
    }
    let kinds = pool_types(cards);
    if kinds.len() > 1 {
        for kind in kinds {
            let label = branch_label(tr, &kind.to_lowercase());
            out.push(
                pool_chip(label, kind, f.kind.clone(), move |next| {
                    ctl.filter.update(|f| f.kind = next);
                    ctl.page.set(0);
                })
                .into_any(),
            );
        }
    }
    stat_chips(
        &mut out,
        pool_stat_chips(cards, |c| c.attack),
        ("pop.atkN", "pop.atk6plus"),
        f.atk.clone(),
        ctl,
        tr,
        |f, v| f.atk = v,
    );
    stat_chips(
        &mut out,
        pool_stat_chips(cards, |c| c.health),
        ("pop.hpN", "pop.hp6plus"),
        f.hp.clone(),
        ctl,
        tr,
        |f, v| f.hp = v,
    );
    // 有译文的机制按次数排序后最多显示8个。
    let mut mech_shown = 0;
    for (mech, n) in pool_mech_chips(cards) {
        if mech_shown == 8 {
            break;
        }
        let Some(name) = mech_label(tr, &mech) else {
            continue;
        };
        mech_shown += 1;
        let label = format!("{name}×{n}");
        out.push(
            pool_chip(label, mech, f.mech.clone(), move |next| {
                ctl.filter.update(|f| f.mech = next);
                ctl.page.set(0);
            })
            .into_any(),
        );
    }
    out
}

/// 当前页网格标题显示来源与筛后张数，空页使用对应来源的空态词条。
fn pool_list(data: &PoolData, ctl: PoolCtl, tr: Tr, locale: &'static str) -> AnyView {
    let f = ctl.filter.get();
    let branch = ctl.branch.get();
    let (cards, source) = data.active(branch);
    let shown = pool_filter(cards, &f);
    let page = gen_pool_page_clamp(ctl.page.get(), shown.len(), GEN_PAGE);
    // 当前页签的背面牌（有它时这一支不出筛选，`shown` 即全部已知牌）排在最后一页末尾；标题写总数
    let backs = data.backs(branch);
    let heading = format!(
        "{} ×{}",
        tr.fmt(gen_pool_heading_key(source), &[]),
        (shown.len() as i64).saturating_add(backs.unwrap_or(0))
    );
    let backs = backs.filter(|_| page + 1 == gen_pool_page_count(shown.len(), GEN_PAGE));
    let slice = shown
        .get(gen_pool_page_range(page, shown.len(), GEN_PAGE))
        .unwrap_or_default()
        .to_vec();
    if slice.is_empty() && backs.is_none() {
        let empty = tr.fmt(gen_pool_empty_key(source), &[]);
        view! {
            <div class="pop-title">{heading}</div>
            <div class="pop-rel-more">{empty}</div>
        }
        .into_any()
    } else if let Some(assemble) = data.dynamic().and_then(|d| d.assemble.as_ref()) {
        let rows = slice
            .into_iter()
            .filter_map(|card| {
                let text = assemble.components.get(&card.card_id)?;
                let halves = if Lang::from_tag(locale) == Lang::ZhCn {
                    &text.zh
                } else {
                    &text.en
                };
                let top = halves[0].clone();
                let bottom = halves[1].clone();
                let name = format!("{} · {}", card.cost, card.name);
                Some(
                    view! {
                        <details class="pop-assemble-component">
                            <summary>{name}</summary>
                            <p><strong>{tr.t("pop.assembleTop")}</strong>{" · "}{top}</p>
                            <p><strong>{tr.t("pop.assembleBottom")}</strong>{" · "}{bottom}</p>
                        </details>
                    }
                    .into_any(),
                )
            })
            .collect::<Vec<_>>();
        view! { <div class="pop-title">{heading}</div>{rows} }.into_any()
    } else {
        pop_rel_group("pop-title", heading, slice, backs, locale).into_any()
    }
}

/// 筛后结果超过一页时才显示分页控件。
fn pool_pager(data: &PoolData, ctl: PoolCtl, tr: Tr) -> Option<AnyView> {
    let f = ctl.filter.get();
    let (cards, _) = data.active(ctl.branch.get());
    let total = pool_filter(cards, &f).len();
    if total <= GEN_PAGE {
        return None;
    }
    let pages = gen_pool_page_count(total, GEN_PAGE);
    let page = gen_pool_page_clamp(ctl.page.get(), total, GEN_PAGE);
    let (page_text, pages_text) = ((page + 1).to_string(), pages.to_string());
    let info = tr.fmt(
        "pop.genPoolPage",
        &[("page", page_text.as_str()), ("pages", pages_text.as_str())],
    );
    let at_first = page == 0;
    let at_last = page + 1 >= pages;
    let button = |label, disabled, target| {
        pool_chip_view(
            tr.get(label),
            String::new(),
            None,
            disabled,
            Box::new(move |_| ctl.page.set(target)),
        )
    };
    let prev = button("pop.genPoolPrev", at_first, page.saturating_sub(1));
    let next = button("pop.genPoolNext", at_last, page + 1);
    Some(
        view! {
            {prev}
            <span class="pop-rel-more">{info}</span>
            {next}
        }
        .into_any(),
    )
}

/// 生成池浏览器：[分支页签] [搜索] 筛选 chip、网格、翻页；`search=false` 时不造
/// 搜索框（费用 / 属性 chip 与翻页照常）。
fn gen_pool_browser(data: &PoolData, tr: Tr, locale: &'static str, search: bool) -> AnyView {
    let notice = data
        .dynamic()
        .and_then(|d| d.assemble.as_ref())
        .map(|info| {
            let text = tr.fmt("pop.assembleRange", &[]);
            let build = tr.fmt("pop.assembleBuild", &[("build", &info.game_build)]);
            view! { <div class="pop-meta">{text}</div><div class="pop-rel-more">{build}</div> }
                .into_any()
        });
    // 隐藏身份的牌费用、类型都不明，按条件筛不出它们：有背面牌的页签不出筛选 chip；搜索词跨页签保留，
    // 所以任一页签有背面牌时整个浏览器都不出搜索框
    let searchable = search && !data.has_backs();
    let data = data.clone();
    let ctl = PoolCtl {
        branch: RwSignal::new(0),
        filter: RwSignal::new(PoolFilter::default()),
        page: RwSignal::new(0),
    };
    let tabs = (data.branches().len() > 1).then(|| {
        let data = data.clone();
        view! { <div class="pop-cost-chips">{move || branch_chips(&data, ctl, tr)}</div> }
            .into_any()
    });
    let summary = (data.branches().len() == 1).then(|| {
        let label = branch_label(tr, &data.branches()[0].label);
        view! { <div class="pop-meta">{label}</div> }.into_any()
    });
    let chips = {
        let data = data.clone();
        move || {
            data.backs(ctl.branch.get()).is_none().then(|| {
                view! { <div class="pop-cost-chips">{filter_chips(&data, ctl, tr)}</div> }
            })
        }
    };
    let list = {
        let data = data.clone();
        move || pool_list(&data, ctl, tr, locale)
    };
    let pager = move || pool_pager(&data, ctl, tr);
    let search_box = searchable.then(|| {
        view! {
            <input
                type="search"
                class="pop-gen-search"
                placeholder=tr.t("pop.genPoolSearch")
                on:input=move |ev| {
                    let query = event_target_value(&ev).trim().to_owned();
                    ctl.filter.update(|f| f.query = query);
                    ctl.page.set(0);
                }
                on:click=move |ev| ev.stop_propagation()
            />
        }
        .into_any()
    });
    view! {
        {notice}
        {tabs}
        {summary}
        {search_box}
        {chips}
        <div>{list}</div>
        <div class="pop-gen-pager">{pager}</div>
    }
    .into_any()
}

/// 侧栏：详情到达且有区块时插在 `.pop-main` 前。
fn side_view(st: ZoomStore) -> impl IntoView {
    move || {
        let det = ready_detail(st)?;
        let locale = st
            .shown
            .with(|s| s.as_ref().map(|s| s.locale))
            .unwrap_or(DEFAULT_LOCALE);
        let mut blocks: Vec<AnyView> = Vec::with_capacity(2);
        blocks.extend(related_section(&det, st.tr, locale));
        blocks.extend(dynamic_section(&det, st.tr, locale, true));
        (!blocks.is_empty()).then(|| view! { <div class="pop-side">{blocks}</div> })
    }
}

/// 卡图全失败时的文字兜底「费用 卡名」；费用未知（锚点行没有费用：`?` / 空，如战棋排行榜行）只写卡名
/// 避免显示问号费用作为卡名的一部分。
fn pop_fallback_text(cost: &str, name: &str) -> String {
    if cost.is_empty() || cost == "?" {
        name.to_owned()
    } else {
        format!("{cost} {name}")
    }
}

/// 卡图区：普通图立即展示，品质图并行预加载、到达即替换；官网品质兜底在宿主回源内完成。
/// async_art 控制悬浮层 img.decoding=async；加载后的重定位由悬浮层宿主监听处理。
fn pop_art(shown: &Shown, st: ZoomStore, async_art: bool) -> impl IntoView {
    let premium = shown.premium;
    let chain = StoredValue::new(card_art_render_urls(shown.locale, &shown.card_id, 0, 512));
    let premium_url = (premium > 0)
        .then(|| {
            card_art_pop_urls(shown.locale, &shown.card_id, premium)
                .into_iter()
                .next()
        })
        .flatten();
    let quality_loaded = RwSignal::new(false);
    let idx = RwSignal::new(0_usize);
    let exhausted = Memo::new(move |_| chain.with_value(|urls| idx.get() >= urls.len()));
    let (row_name, row_cost) = (shown.row_name.clone(), shown.row_cost.clone());
    let fallback = move || {
        ready_detail(st)
            .and_then(|det| {
                det.card
                    .as_ref()
                    .map(|c| pop_fallback_text(&c.cost.to_string(), &c.name))
            })
            .unwrap_or_else(|| pop_fallback_text(&row_cost, &row_name))
    };
    let alt_name = shown.row_name.clone();
    let alt = move || {
        st.detail
            .with(|d| match d {
                Detail::Ready(det) => det.card.as_ref().map(|c| c.name.clone()),
                Detail::Pending | Detail::Failed => None,
            })
            .unwrap_or_else(|| alt_name.clone())
    };
    let art_class = if premium > 0 {
        format!("pop-art pq-{premium}")
    } else {
        "pop-art".to_owned()
    };
    let quality_image = premium_url.map(|url| {
        let alt = alt.clone();
        view! {
            <img
                class:hidden=move || !quality_loaded.get()
                alt=alt
                decoding=async_art.then_some("async")
                src=url
                on:load=move |_| quality_loaded.set(true)
            />
        }
    });
    let face = move || {
        if exhausted.get() {
            Either::Left(
                view! { <div class="pop-fallback" class:hidden=move || quality_loaded.get()>{fallback.clone()}</div> },
            )
        } else {
            Either::Right(view! {
                <img
                    class:hidden=move || quality_loaded.get()
                    alt=alt.clone()
                    decoding=async_art.then_some("async")
                    src=move || chain.with_value(|urls| urls.get(idx.get()).cloned())
                    on:error=move |_| idx.update(|i| *i += 1)
                />
            })
        }
    };
    view! { <div class=art_class>{face}{quality_image}</div> }
}

/// 固定提示胶囊包含 i-pin 与首段文案，其余说明放入 .pop-meta。
fn pin_chrome(st: ZoomStore) -> impl IntoView {
    move || {
        st.pinned.get().then(|| {
            let full = st.tr.t("pop.pinnedHint")();
            let (badge, rest) = split_pinned_hint(&full);
            view! {
                <button
                    type="button"
                    class="pop-pin-hint"
                    data-tip=full.clone()
                    title=full
                    on:click=move |ev| {
                        ev.prevent_default();
                        ev.stop_propagation();
                        hide_card_zoom();
                    }
                >
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-pin"></use>
                    </svg>
                    <span>{badge}</span>
                </button>
                {rest.map(|note| view! { <div class="pop-meta pop-pin-note">{note}</div> })}
            }
        })
    }
}

/// 每次写入新的 show 状态时重建 .pop-main 卡图区。
fn main_view(st: ZoomStore) -> impl IntoView {
    move || {
        st.shown.get().map(|shown| {
            view! {
                <div class="pop-main">
                    {pop_art(&shown, st, false)}
                    {pin_chrome(st)}
                </div>
            }
        })
    }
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
