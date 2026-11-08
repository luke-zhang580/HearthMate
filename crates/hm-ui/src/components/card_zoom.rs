//! O-07b 卡牌大图（悬停弹层）：`src/renderer/src/shared/cardPop.ts` 的主窗配置移植（WASM 批 1，w1-cards）。
//!
//! 对照 TS `createCardPop` + `app.ts` 的 `createMainCardPop` / `positionMainPop`：弹层根是
//! `#main-card-pop`，靠右落位、右侧放不下翻到左侧、上下夹进视口（`cardPopPosition`，prefer right）；
//! 悬停 250 ms 出图、键盘聚焦立即出图；Ctrl 切换钉住 / 关闭、按住 Ctrl 移开即钉住、点固定胶囊关闭；
//! 点关联卡把大图换成那张牌并钉住（锚点不变）；滚动时未钉住收起、已钉住跟随锚点；切页收起；
//! 帧到达后找回锚点重新定位（TS 各页 render 末尾的 `reconcileMainCardPop`）。
//!
//! 内容与 TS 逐节点一致：`.pop-side`（来源 / 衍生物收藏式网格、动态关联、生成池浏览器）在
//! `.pop-main`（`.pop-art > img` + 固定胶囊 `.pop-pin-hint` + 说明句 `.pop-pin-note`）之前；
//! 卡图回退链走 `super::card_art_pop_urls`，品质与普通图都由宿主协议回源。
//!
//! 悬停委托绑在 document 上、只认 `#content` 里的锚点（TS `bindHoverContainer($('#content'))`），
//! 所以壳只需挂一次 `CardZoomHost`，各页的 `CardRow` 不用绑任何事件。
//! 程序化入口是 `show_card_zoom` / `hide_card_zoom`。
//!
//! **两个宿主**（WASM 批 4，w4-zoom）：主窗 [`CardZoomHost`]（`#main-card-pop`，签名与 DOM 不变）与悬浮层
//! [`OverlayCardZoomHost`]（`#card-pop`，子模块 `overlay_host`；TS `createOverlayCardPop` 的选项：偏左落位 +
//! 裁高分页 `fitPop*`、`guardPopLeave`、「可能的牌」池与纯池子锚点、点击行即钉住、穿透窗口 mousemove 模拟 Ctrl、
//! 卡图异步加载后重定位、详情到达时锚点已丢则收起、meta 行、协同高亮回调、文字模式）。两窗共用这里的会话 /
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

/// 弹层根的选择器（`index.html` 的 `<div id="main-card-pop" class="hidden">`，TS `mainCardPop`）；
/// 元素本身经 `ZoomStore::pop_ref` 取，不按 id 查（壳若另留一个同 id 的静态节点也不会量错元素）。
/// 悬浮层是 `#card-pop`（[`overlay_host::POP_SEL`]），按会话里的宿主种类取（[`pop_sel`]）。
const POP_SEL: &str = "#main-card-pop";
/// 能唤出大图的锚点（TS `CARD_POP_ANCHOR_SEL`）。
const ANCHOR_SEL: &str = "[data-card-id],[data-possible-pool]";
/// 纯池子锚点（只有「可能的牌」、没有卡面身份）在会话里的占位身份（TS `POOL_ONLY_CARD_ID`）：
/// `hover_card_id` 参与可见性 / 找回判定，空串会让弹层「显示着却判定为不可见」。
const POOL_ONLY_CARD_ID: &str = "__pool_only__";
/// 悬停委托的容器（TS `bindHoverContainer($('#content'))`）；缺失时退到 body。
const CONTENT_ID: &str = "content";
/// 重建后找回锚点的范围（TS `findAnchor`：限当前 tab）。
const ACTIVE_TAB_SEL: &str = ".tab.active";
/// 悬停出图延迟（TS `setTimeout(…, 250)`）。
const HOVER_DELAY: Duration = Duration::from_millis(250);
/// 相关卡上限 / 生成池每页（TS `POP_REL_MAX` / `GEN_PAGE`）。
const POP_REL_MAX: usize = 16;
const GEN_PAGE: usize = 16;
/// 收藏式网格最多 4 列（TS `POP_REL_GALLERY_MAX_COLS`）。
const GALLERY_MAX_COLS: usize = 4;
/// 落位间距 / 视口边距（TS `cardPopPosition` 缺省 gap 10、margin 8）。
const POP_GAP: f64 = 10.0;
const POP_MARGIN: f64 = 8.0;
/// 量不到尺寸（隐藏态 offsetWidth = 0）时的兜底（TS `positionMainPop`：`offsetWidth || 270`）。
const POP_W_FALLBACK: f64 = 270.0;
const POP_H_FALLBACK: f64 = 360.0;
/// 状态帧还没到时的卡图语言（TS `overlayArtLocale(undefined)`）。
const DEFAULT_LOCALE: &str = "zhCN";
/// 宿主命令（通道 `get-card-details`）。
const DETAILS_CMD: &str = "get_card_details";

/* ───────────────────────── 纯函数（与 TS 同口径，原生单测） ───────────────────────── */

/// 落位输入（TS `cardPopPosition` 的 opts）。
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

/// 卡牌弹窗坐标（TS `cardPopPosition`）：先放优先侧，放不下翻到另一侧，再夹进视口边距。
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

/// 收藏式网格列数（TS `popRelGalleryCols`）。
fn pop_rel_gallery_cols(count: usize) -> usize {
    if count == 0 {
        1
    } else {
        count.min(GALLERY_MAX_COLS)
    }
}

/// 生成池页数（TS `genPoolPageCount`）：至少 1 页。
fn gen_pool_page_count(shown: usize, page_size: usize) -> usize {
    shown.div_ceil(page_size.max(1)).max(1)
}

/// 页码夹到有效范围（TS `genPoolPageClamp`）。
fn gen_pool_page_clamp(page: usize, shown: usize, page_size: usize) -> usize {
    page.min(gen_pool_page_count(shown, page_size) - 1)
}

/// 一页的下标范围（TS `genPoolPageSlice`）。
fn gen_pool_page_range(page: usize, len: usize, page_size: usize) -> Range<usize> {
    let start = page.saturating_mul(page_size).min(len);
    start..start.saturating_add(page_size).min(len)
}

/// 名称 / cardId 包含查询词（TS `genPoolQueryMatch`，不区分大小写）。
fn gen_pool_query_match(name: &str, card_id: &str, query: &str) -> bool {
    let q = query.to_lowercase();
    name.to_lowercase().contains(&q) || card_id.to_lowercase().contains(&q)
}

/// 费用 chip 的键（TS `genPoolCostKey`）：负数夹到 0。
fn gen_pool_cost_key(cost: i64) -> String {
    cost.max(0).to_string()
}

/// 身材筛选（TS `genPoolStatMatch`）：`6+` 档；其余按字面相等（缺值等于空串）。
fn gen_pool_stat_match(value: Option<i64>, selected: &str) -> bool {
    if selected == "6+" {
        return value.unwrap_or(-1) >= 6;
    }
    value.map(|v| v.to_string()).unwrap_or_default() == selected
}

/// 没有牌也要出区块的动态关联（TS `dynamicEmptyOk`）。
fn dynamic_empty_ok(kind: DynamicRelatedKind) -> bool {
    matches!(
        kind,
        DynamicRelatedKind::Drawpool | DynamicRelatedKind::Oracle | DynamicRelatedKind::Genpool
    )
}

/// 动态关联区块是否出现（TS `dynamicSection` 的早退条件）。宿主确定在池里的隐藏牌单独也出（背面朝上）。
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

/// 来源 / 衍生物各显示几张（TS `relatedSection`：合计不超过 16，来源优先）。
fn related_split(parents: usize, tokens: usize) -> (usize, usize) {
    let shown_parents = parents.min(POP_REL_MAX);
    (shown_parents, tokens.min(POP_REL_MAX - shown_parents))
}

/// 收起了几张（TS `relatedHiddenCount`）。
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

/// 生成池标题键（TS `genPoolHeadingKey`）。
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

/// 生成池空态键（TS `genPoolEmptyKey`，IR-A2-07：对局内来源说「本局还没有」）。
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

/// 预言类区块的两个键（TS `oraclePopKeys`）。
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

/// 动态关联区块标题键（TS `dynamicSection` 的 title 三目链；生成池的标题由浏览器自己拼）。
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

/// 区块标题键：宿主给了 `titleKey`（Q16）且字典里有这个键就用它，否则按种类推（字典没有时取词会把键名原样写出）。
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

/// 列表为空时区块标题下面写的空态行。条件区块（`CardDetailVM.condition`，Q16 / R12）不写（`None`）：它的空列表要么是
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

/// 固定胶囊文案拆两段（TS `applyPinChrome`：`pop.pinnedHint` 按 ` · ` 拆，首段进胶囊，其余进说明句）。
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

/// `i18nKeyOrRaw`：缺译（取回键名本身）时显示原文。
fn key_or_raw(translated: String, key: &str, raw: &str) -> String {
    if translated == key {
        raw.to_owned()
    } else {
        translated
    }
}

/// 属性选择器里可以安全内插的 cardId（TS 用 `CSS.escape`；这里只放行字母数字 `_` `-`）。
fn attr_value_safe(card_id: &str) -> bool {
    !card_id.is_empty()
        && card_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// 生成池筛选条件（TS `appendGenPoolSection` 闭包里的 `selected*` 与 `query`）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct PoolFilter {
    query: String,
    cost: Option<String>,
    kind: Option<String>,
    atk: Option<String>,
    hp: Option<String>,
    mech: Option<String>,
}

/// 按条件筛（TS `paint()` 里那串 filter，顺序无关）。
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

/// 费用 chip：去重后按数值升序，附张数（TS `costs` + `${cost}×${n}`）。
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

/// 类型 chip：去重、字典序（TS `[...new Set(types)].sort()`）。
///
/// 二分有序插入，不经 `BTreeSet` 收集（r15 s3-size）：结果逐项相同（`String` 的 `Ord` 就是 `str::cmp` 的字节字典序，
/// 已有的不再插入即去重），但不为它单态化 `String` 的稳定排序与 B 树批量建树（twiggy @30915638 约 5.6 K raw）。
/// 类型只有几种，逐张二分的开销可忽略，还省了每张牌一次 `clone`。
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

/// 身材 chip（攻 / 血）：去重值多于 1 个才出；`< 6` 的逐个升序，另有 `6+` 一档（TS atks / hps 段）。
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

/// 机制 chip 的候选：按出现次数降序（同数保持首次出现顺序）（TS `mechCount` 段；出几个由 [`filter_chips`] 按有无文案定）。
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
    // `(String, usize)` 的稳定排序（r15 s3-size，twiggy @30915638 约 4.2 K raw）。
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

/// 宿主环境（WASM-BRIEF-w4 §4.5）：两窗各自的取词、卡图语言与帧节拍。悬浮层由 `overlay::zoom::OverlayZoom`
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
    /// 帧内容纪元（不订阅；只换 seq 的同内容帧不变）：跟帧核对的早退键（ovl-early，悬浮层传 `content_epoch`）
    pub frame_key: fn() -> u32,
    pub kind: ZoomHostKind,
}

/* ───────────────────────── 状态 ───────────────────────── */

/// 正在显示的那张牌。每次 show 都整体写入（`RwSignal::set` 不比较、必通知），`.pop-main` 随之重建，
/// 与 TS 每次 show 都 `innerHTML = ''` 重建卡图区一致。
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    card_id: String,
    premium: u8,
    /// 锚点行上读到的卡名 / 费用（卡图全失败时的文字兜底，详情到达前的 alt）
    row_name: String,
    row_cost: String,
    locale: &'static str,
    /// 纯池子锚点（悬浮层 TS `showPoolOnly`）：没有 `.pop-main`，只铺「可能的牌」；主窗恒为 false
    pool_only: bool,
}

/// 详情请求的三态（TS：详情到达前只有卡图；失败保持「仅卡图」）。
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

/// 会话状态（TS `createCardPop` 闭包里的 hoverTimer / hoverCardId / hoverAnchor / anchorCardId /
/// showSeq / pointerFocus）。DOM 引用不能进信号（非 `Send`），放线程局部。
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

/// 弹层根选择器：主窗 `#main-card-pop`，悬浮层 `#card-pop`（TS `cfg.popSelector`）。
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

/// TS `popVisible`：有悬停中的牌且弹层没隐藏。
fn pop_visible() -> bool {
    with_session(|s| s.hover_card_id.is_some())
        && store().is_some_and(|st| {
            st.shown
                .try_with_untracked(Option::is_some)
                .unwrap_or(false)
        })
}

/// TS `setPinned`：值变了才写；悬浮层另把变化告诉协同高亮（`onPinChange`，收起走 `onHide` 不再发 false）。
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

/// 事件目标是否落在悬停容器里（TS 的监听器挂在容器上，天然只收容器内的事件）。
fn in_container(target: Option<EventTarget>) -> bool {
    node_of(target).is_some_and(|node| hover_root_contains(&node))
}

/// 容器里、弹层外的锚点（TS `closest(CARD_POP_ANCHOR_SEL)` + `container.contains(row)`）。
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

/// 可编辑目标上按 Ctrl 不切换钉住（TS `isEditableTarget`）。
fn is_editable(target: Option<EventTarget>) -> bool {
    let Some(el) = element_of(target) else {
        return false;
    };
    matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")
        || el
            .dyn_ref::<HtmlElement>()
            .is_some_and(HtmlElement::is_content_editable)
}

/// 重建后按 cardId 找回锚点（TS `findAnchor`：限当前 tab）。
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

/// 找回锚点：主窗限当前 tab（[`find_anchor`]），悬浮层全文档（TS `findCardRow`）。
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

/// 锚点行上的卡面信息（TS `anchorCardMeta`）：行内 `.name` / `.gem` 优先，其次 dataset，最后 cardId。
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

/* ───────────────────────── 会话动作（TS createCardPop 的 show / hide / reconcile） ───────────────────────── */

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

/// TS `positionMainPop` / 悬浮层 `positionPop`：悬浮层先裁高（`fitPopToViewport`），再量弹层尺寸（量不到用
/// 270×360）落位——主窗靠右、悬浮层偏左，CSSOM 写 left / top。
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

/// 按锚点矩形把弹层落位（TS `cardPopPosition` + 写 `style.left / top`）。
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
    // 矩形重采）。按上次写入的数值比、不回读 CSSOM（审计 a #127）：锚点在 transform: scale 的面板里，坐标多是小数，
    // 回读按 6 位有效数字序列化，与写入串比较恒不等
    let writes = with_session(|s| place_step(&mut s.placed, (x, y)));
    let style = pop.style();
    for (prop, value) in writes.into_iter().flatten() {
        // JS `${n}px` 同口径（W-7：不链 Rust 浮点格式化）
        let mut value = super::js_number_text(value);
        value.push_str("px");
        if let Err(err) = style.set_property(prop, &value) {
            leptos::logging::warn!("[hm-ui] 卡牌大图定位 {prop} 失败：{err:?}");
        }
    }
}

/// 落位两条（left, top）各要不要写（审计 a #127）：与上次写入的数值逐轴比，变了才写；没有上次（新会话 / 收起后 /
/// 文字浮窗接管后）两条都写。
fn place_changes(prev: Option<(f64, f64)>, next: (f64, f64)) -> [bool; 2] {
    match prev {
        Some((px, py)) => [px != next.0, py != next.1],
        None => [true, true],
    }
}

/// 本次落位要写哪几条（`left` / `top` 与数值，审计 a #127）：按 [`place_changes`] 与上次写入的数值逐轴比，并把本次记成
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

/// 会话与卡牌态清空（TS `hide` 去掉 `onHide` 的那部分）：清定时器与会话、摘固定态、收起卡图内容。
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

/// TS `hide`：清定时器与会话、摘固定态、收起；悬浮层另清文字模式 / 「可能的牌」/ meta 行并发 `onHide`（协同高亮）。
fn zoom_hide() {
    if clear_card_session().is_none() {
        return;
    }
    if let Some(o) = overlay() {
        (o.ops.on_hide)(&o);
    }
}

/// TS `togglePinOrHide`：显示中未钉住则钉住，已钉住则关闭。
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

/// TS `shouldKeepOnLeave`：钉住 / 按住 Ctrl（顺手钉住）/ 移到另一个锚点 / 移进弹层时保持。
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
    /// 点关联卡：换牌不换锚点（TS `retainAnchor`）
    retain_anchor: bool,
    /// 详情落定后钉住（TS 点关联卡 / 悬浮层点击行的 `.then(() => setPinned(true))`）
    pin_after: bool,
}

/// TS `show`：先出卡图（同步），再取详情补侧栏；迟到的旧请求按 `seq` 丢弃（R-04）。
fn zoom_show(req: ShowReq) {
    let Some(st) = store() else {
        return;
    };
    let ovl = overlay();
    // 没有卡面身份的锚点：悬浮层铺「可能的牌」（TS showPoolOnly）；主窗没有这个池，收起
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

/// `get-card-details` 的入参（`IPC_ARG_NAMES['get-card-details'] = ['cardId', 'premium', 'context']`）。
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
    // 一并按失败处理（大图只留卡图）；真正的形状不符由桥按命令名落宿主日志（NEW-hmui-b1-05）。
    // `cmd_reply` 而不是把 `IpcReply` 当 `cmd` 的回包类型（r15 s3-size）：后者经 `IpcReply` 手写的 `Deserialize`，卡面详情整棵
    // 类型多编一份 `serde_json` `&Value` 后端；两路成败 / 变体 / 报错文本相同（`bridge::ipc_reply_from_tree` 单测）
    match crate::bridge::cmd_reply_with(DETAILS_CMD, &args, detail_with_tree).await {
        Ok(IpcReply::Data(det)) => det,
        Ok(IpcReply::Failed(_)) | Err(_) => None,
    }
}

/// 锚点丢了（TS `!document.contains(hoverAnchor)`）：行脱离了 DOM；程序化入口只给矩形时不算丢。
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
        // 悬浮层：协同高亮记键集合、meta 行（TS onDetails / buildMetaLine）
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

/// 有没有正在显示 / 悬停中的牌（TS `cardPopCtl.activeCardId()` 的真假）：悬浮层的内存读卡悬停在它为真时不涂，
/// 壳在 Alt 窥视退出 / 面板分离翻转时据此决定要不要收起。
pub(crate) fn card_zoom_active() -> bool {
    with_session(|s| s.hover_card_id.is_some())
}

/// 是否已钉住（TS `cardPopCtl.isPinned()`）：协同高亮重涂时决定要不要 `.synergy-locked`。
pub(crate) fn card_zoom_pinned() -> bool {
    is_pinned()
}

/// 找回锚点并重新落位（TS `reconcile`）：悬浮层壳在本地重建（不经宿主帧的面板 DOM 增删）后经
/// `overlay::zoom::reconcile_card_pop` 调；宿主帧路径各宿主按帧节拍自己调。
pub(crate) fn reconcile_card_zoom() {
    zoom_reconcile();
}

/* ───────────────────────── 事件委托（TS bindHoverContainer + window 键盘） ───────────────────────── */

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

/// 键盘聚焦（UI-17）立即出图；紧跟在鼠标按下之后的那次 focusin 不接管。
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

/// 容器及其内层滚动（捕获阶段）：未钉住收起，已钉住跟随锚点（R-17）。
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
    // 悬浮层 guardPopLeave：落点仍在弹层里 / 指针几何上没离开弹层（穿透区的假 mouseleave，O-10）时保持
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

/// 点网格里的关联卡：大图换成那张牌、锚点不变，详情落定后钉住（TS pop 的 click 监听）。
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

/// 相关卡完整卡面（TS `popRelCard`）：可再点进这张牌；卡图全失败换成「费用 卡名」。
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

/// 一组相关卡（TS `popRelGroup`）：组标题（`head_class`，通常是 `pop-title`）+ `.pop-rel-grid.gallery`（列数经 `--pop-rel-cols`）。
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

/// 来源 / 衍生物区块（TS `relatedSection`）。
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

/// 对局动态关联区块（TS `dynamicSection`）：备牌区 / 受影响的牌 / 抽牌池 / 预言 / 生成池。拼装牌（`dynamicParts`）
/// 按半段各出一块（半段文案在前），「对手视角」说明只在最前面出一次。只有带对局上下文的请求宿主才给动态关联
/// （主窗的请求目前不带上下文）。`search`：生成池浏览器带不带搜索框（TS `genPoolSearch`：主窗恒带；全屏悬浮层
/// focusable:false 拿不到键盘，只在独立面板窗带，P2-24）。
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

/// `card-support-questions.md` Q16 的条件区块：抽牌池形态，排在动态区块后面，两块并存。列表为空只留标题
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
        // 多支带背面牌时整块已不出，这里的背面牌只会属于唯一的一支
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

/// 分支 / 类型标签（TS `genPoolBranchLabel`）：`pop.pool_<label>`，缺译显示原文。
fn branch_label(tr: Tr, label: &str) -> String {
    let key = format!("pop.pool_{label}");
    key_or_raw(tr.fmt(&key, &[]), &key, label)
}

/// 一枚筛选 chip（TS `appendChip`）：再点一次取消。
///
/// 回调装箱后交给非泛型的 [`pool_chip_view`]（r15 s3-size）：六个调用点的按钮视图（含 `on:click` 闭包类型）只单态化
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

/// 分支页签（TS：点当前页签回到第 0 个分支；换分支清掉费用 / 类型 / 身材 / 机制筛选与页码，保留搜索词）。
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

/// 筛选 chip（TS `paint()` 的 chips 段）：费用（含「全部」）→ 类型 → 攻 → 血 → 机制。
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
    // 有文案的机制按次数取前 8 个（TS 上限）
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

/// 当前页的网格（TS `paint()` 的 listHost 段）：标题 `来源 ×筛后张数`，空页给按来源分的空态。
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

/// 翻页（TS `paint()` 的 pager 段）：筛后超过一页才出。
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

/// 生成池浏览器（TS `appendGenPoolSection`）：[分支页签] [搜索] 筛选 chip、网格、翻页；`search=false` 时不造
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

/// 侧栏（TS `buildPopSideBlocks` → `mountPopRelated`）：详情到达且有区块时插在 `.pop-main` 前。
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
/// （真机缺陷 #15：旧口径写成「? 阿塔尼斯」）。
fn pop_fallback_text(cost: &str, name: &str) -> String {
    if cost.is_empty() || cost == "?" {
        name.to_owned()
    } else {
        format!("{cost} {name}")
    }
}

/// 卡图区：普通图立即展示，品质图并行预加载、到达即替换；官网品质兜底在宿主回源内完成。
/// `async_art`：悬浮层的 `img.decoding = 'async'`（TS `asyncArt`；加载完后的重定位由悬浮层宿主的捕获监听做）。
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

/// 固定态胶囊与说明句（TS `applyPinChrome`，§6.10）：胶囊 `i-pin` + 首段文案，说明句进 `.pop-meta`。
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

/// `.pop-main`：每次 show 整块重建（TS `pop.innerHTML = ''` 后重建卡图区）。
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

/// 卡牌大图宿主：由主窗壳挂一次（`index.html` 里 `#main-card-pop` 的位置，`#content` 之外）。
#[component]
pub fn CardZoomHost() -> impl IntoView {
    let app = crate::app::use_app();
    let state = app.state;
    // 卡图语言段只在 show 时不订阅地读一次；首帧前为空串，`art_locale` 落到 zhCN（同此前的 DEFAULT_LOCALE）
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
    // 切页先收起（TS activateTab → hideCardPop：原 tab 隐藏后不会触发 mouseout，大图会残留）
    let tab = app.tab;
    Effect::new(move |prev: Option<()>| {
        tab.track();
        if prev.is_some() {
            hide_card_zoom();
        }
    });
    // 帧到达、各页重渲染之后跟随 / 找回锚点（TS 各页 render 末尾的 reconcileMainCardPop）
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
mod tests {
    use super::*;

    #[test]
    fn highlight_is_visible_alongside_every_dynamic_shape() {
        use hm_contract::types::CardDynamicPartVM;
        let highlight = DynamicRelatedVM {
            kind: DynamicRelatedKind::Affected,
            cards: vec![card("MATCH", 1)],
            ..DynamicRelatedVM::default()
        };
        for parts in [
            None,
            Some(Vec::new()),
            Some(vec![CardDynamicPartVM::default()]),
        ] {
            let mut detail = CardDetailVM {
                dynamic_parts: parts,
                highlight: Some(hm_contract::types::HighlightVM {
                    cards: highlight.cards.clone(),
                    targets: Vec::new(),
                }),
                ..CardDetailVM::default()
            };
            assert!(has_dynamic_blocks(&detail));
            detail.condition = Some(highlight.clone());
            detail.dynamic = Some(highlight.clone());
            assert!(has_dynamic_blocks(&detail));
        }
    }

    fn place(
        prefer_left: bool,
        anchor: (f64, f64, f64),
        pop: (f64, f64),
        inner: (f64, f64),
    ) -> (f64, f64) {
        card_pop_position(&PopPlacement {
            prefer_left,
            anchor_left: anchor.0,
            anchor_right: anchor.1,
            anchor_top: anchor.2,
            pop_w: pop.0,
            pop_h: pop.1,
            inner_w: inner.0,
            inner_h: inner.1,
            gap: POP_GAP,
            margin: POP_MARGIN,
        })
    }

    fn card(id: &str, cost: i64) -> CardLiteVM {
        CardLiteVM {
            card_id: id.to_owned(),
            name: id.to_owned(),
            cost,
            ..CardLiteVM::default()
        }
    }

    // overlayCounters.test.ts 的 cardPopPosition 两例
    #[test]
    fn card_pop_position_matches_ts_cases() {
        assert_eq!(
            place(true, (400.0, 480.0, 40.0), (270.0, 200.0), (800.0, 600.0)),
            (120.0, 40.0)
        );
        assert_eq!(
            place(false, (400.0, 480.0, 40.0), (270.0, 200.0), (800.0, 600.0)),
            (490.0, 40.0)
        );
    }

    #[test]
    fn card_pop_position_flips_and_clamps() {
        // 右侧放不下 → 翻到锚点左侧；底部放不下 → 上移贴边距
        assert_eq!(
            place(false, (620.0, 700.0, 500.0), (270.0, 200.0), (800.0, 600.0)),
            (340.0, 392.0)
        );
        // 左侧优先但放不下 → 翻到右侧
        assert_eq!(
            place(true, (100.0, 180.0, 40.0), (270.0, 200.0), (800.0, 600.0)),
            (190.0, 40.0)
        );
        // 两侧都放不下（窄视口）→ 夹到 max(边距, 视口宽 − 弹层宽 − 边距)
        assert_eq!(
            place(false, (10.0, 290.0, 40.0), (270.0, 200.0), (300.0, 600.0)),
            (22.0, 40.0)
        );
        // 锚点在视口上沿之外 → y 夹到边距
        assert_eq!(
            place(false, (400.0, 480.0, -50.0), (270.0, 200.0), (800.0, 600.0)),
            (490.0, 8.0)
        );
        // 弹层比视口还高 → y 取边距
        assert_eq!(
            place(false, (400.0, 480.0, 40.0), (270.0, 900.0), (800.0, 600.0)),
            (490.0, 8.0)
        );
    }

    /// 审计 a #127：落位「同值不写」按上次写入的数值逐轴比（不回读 CSSOM）——小数坐标（transform: scale 面板里的锚点）
    /// 同值时两条都不写；只变一轴只写那一轴；会话清空后（没有上次）两条都写。
    #[test]
    fn place_changes_compare_numbers_not_cssom_text() {
        let at = (123.456, 40.25);
        assert_eq!(place_changes(Some(at), at), [false, false]);
        assert_eq!(place_changes(Some(at), (at.0, 41.5)), [false, true]);
        assert_eq!(place_changes(Some(at), (120.0, at.1)), [true, false]);
        assert_eq!(place_changes(None, at), [true, true]);
    }

    /// 审计 a #127：落位记忆（A10 由源码锁改为行为）——首次两条都写、同值不写、只变一轴只写那一轴；会话清空
    /// （[`forget_anchor`]）后记忆作废、两条都写。
    #[test]
    fn place_step_writes_changed_axes_and_session_clear_forgets() {
        let mut placed = None;
        let at = (123.456, 40.25);
        assert_eq!(
            place_step(&mut placed, at),
            [Some(("left", at.0)), Some(("top", at.1))],
            "首次两条都写"
        );
        assert_eq!(place_step(&mut placed, at), [None, None], "同值不写");
        assert_eq!(
            place_step(&mut placed, (at.0, 41.5)),
            [None, Some(("top", 41.5))],
            "只变一轴只写那一轴"
        );
        let mut s = Session {
            placed,
            ..Session::default()
        };
        forget_anchor(&mut s);
        assert_eq!(s.placed, None, "会话清空作废落位记忆");
        assert_eq!(
            place_step(&mut s.placed, (at.0, 41.5)),
            [Some(("left", at.0)), Some(("top", 41.5))],
            "清空后两条都写"
        );
    }

    #[test]
    fn gallery_and_paging_match_ts() {
        assert_eq!(pop_rel_gallery_cols(0), 1);
        assert_eq!(pop_rel_gallery_cols(1), 1);
        assert_eq!(pop_rel_gallery_cols(3), 3);
        assert_eq!(pop_rel_gallery_cols(4), 4);
        assert_eq!(pop_rel_gallery_cols(9), 4);
        assert_eq!(gen_pool_page_count(0, GEN_PAGE), 1);
        assert_eq!(gen_pool_page_count(17, GEN_PAGE), 2);
        assert_eq!(gen_pool_page_count(16, GEN_PAGE), 1);
        // genPoolPageSlice(['a','b','c'], 1, 2) → ['c']
        assert_eq!(gen_pool_page_range(1, 3, 2), 2..3);
        assert_eq!(gen_pool_page_range(5, 3, 2), 3..3);
        assert_eq!(gen_pool_page_clamp(9, 16, GEN_PAGE), 0);
        assert_eq!(gen_pool_page_clamp(2, 17, GEN_PAGE), 1);
        assert_eq!(gen_pool_page_clamp(0, 0, GEN_PAGE), 0);
    }

    #[test]
    fn pool_matchers_match_ts() {
        assert!(gen_pool_query_match("Fireball", "CS2_029", "fire"));
        assert!(gen_pool_query_match("Fireball", "CS2_029", "cs2"));
        assert!(!gen_pool_query_match("Fireball", "CS2_029", "zzz"));
        assert_eq!(gen_pool_cost_key(-1), "0");
        assert_eq!(gen_pool_cost_key(7), "7");
        assert!(gen_pool_stat_match(Some(7), "6+"));
        assert!(!gen_pool_stat_match(Some(5), "6+"));
        assert!(!gen_pool_stat_match(None, "6+"));
        assert!(gen_pool_stat_match(Some(3), "3"));
        assert!(gen_pool_stat_match(None, ""));
    }

    #[test]
    fn dynamic_and_related_counts_match_ts() {
        assert!(dynamic_empty_ok(DynamicRelatedKind::Drawpool));
        assert!(!dynamic_empty_ok(DynamicRelatedKind::Affected));
        assert!(dynamic_empty_ok(DynamicRelatedKind::Genpool));
        assert!(!dynamic_empty_ok(DynamicRelatedKind::Sideboard));
        let affected = DynamicRelatedVM {
            kind: DynamicRelatedKind::Affected,
            unknown_count: Some(2),
            ..DynamicRelatedVM::default()
        };
        assert!(
            dynamic_visible(&affected),
            "宿主确定在池里的隐藏牌按背面朝上照显，只有它们也出（复审 H-9）"
        );
        let branch = |label: &str| DynamicRelatedBranchVM {
            label: label.to_owned(),
            cards: vec![card("A", 1)],
            pool_source: None,
            unknown_count: None,
        };
        let mut genpool = DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            branches: Some(vec![branch("mine")]),
            unknown_count: Some(3),
            ..DynamicRelatedVM::default()
        };
        assert!(dynamic_visible(&genpool), "单支：背面牌归这一支");
        genpool.branches = Some(vec![branch("mine"), branch("opp")]);
        assert!(
            !dynamic_visible(&genpool),
            "旧形状：多分支只有合计未知数，归不到某一支"
        );
        genpool.unknown_count = None;
        assert!(dynamic_visible(&genpool));
        // 逐支未知数：各支的背面牌归各支，有牌或有背面牌的支在就出
        let hidden = |label: &str, cards: Vec<CardLiteVM>, n: i64| DynamicRelatedBranchVM {
            label: label.to_owned(),
            cards,
            pool_source: None,
            unknown_count: Some(n),
        };
        genpool.branches = Some(vec![
            hidden("mine", vec![card("A", 1)], 2),
            hidden("opp", Vec::new(), 25),
        ]);
        assert!(dynamic_visible(&genpool), "两支各带自己的未知数");
        genpool.branches = Some(vec![
            hidden("mine", Vec::new(), 0),
            hidden("opp", Vec::new(), 25),
        ]);
        assert!(dynamic_visible(&genpool), "只有对手支有背面牌也出");
        genpool.unknown_count = Some(3);
        assert!(
            dynamic_visible(&genpool),
            "有逐支未知数时整块合计不再决定可见性"
        );
        genpool.branches = Some(vec![
            hidden("mine", Vec::new(), 0),
            hidden("opp", Vec::new(), 0),
        ]);
        assert!(
            !dynamic_visible(&genpool),
            "逐支都是 0 等于没给：仍是只有合计的旧形状"
        );
        assert_eq!(related_hidden_count(20, 16, 0), 4);
        assert_eq!(related_split(20, 3), (16, 0));
        assert_eq!(related_split(2, 30), (2, 14));
        assert_eq!(related_split(0, 5), (0, 5));
    }

    #[test]
    fn has_side_blocks_follows_sections() {
        assert!(!has_side_blocks(&CardDetailVM::default()));
        let with_dynamic = |kind| CardDetailVM {
            dynamic: Some(DynamicRelatedVM {
                kind,
                ..DynamicRelatedVM::default()
            }),
            ..CardDetailVM::default()
        };
        assert!(
            !has_side_blocks(&with_dynamic(DynamicRelatedKind::Affected)),
            "无牌无未知的受影响区块不出"
        );
        assert!(
            has_side_blocks(&with_dynamic(DynamicRelatedKind::Drawpool)),
            "抽牌池空态也出"
        );
        let det = CardDetailVM {
            related: vec![card("TOKEN", 1)],
            ..CardDetailVM::default()
        };
        assert!(has_side_blocks(&det));
        let met = CardDetailVM {
            condition: Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Drawpool,
                title_key: Some("pop.conditionMet".to_owned()),
                ..DynamicRelatedVM::default()
            }),
            ..CardDetailVM::default()
        };
        assert!(
            has_side_blocks(&met),
            "Q16 条件区块单独也出，空列表 = 条件已满足"
        );
    }

    // overlayCounters.test.ts 的 genPoolHeadingKey / genPoolEmptyKey / oraclePopKeys
    #[test]
    fn i18n_keys_match_ts() {
        assert_eq!(
            gen_pool_heading_key(Some(PoolSource::Deck)),
            "pop.genPoolDeck"
        );
        assert_eq!(
            gen_pool_heading_key(Some(PoolSource::Discarded)),
            "pop.genPoolDiscarded"
        );
        assert_eq!(
            gen_pool_heading_key(Some(PoolSource::StartingHand)),
            "pop.genPoolStartingHand"
        );
        assert_eq!(gen_pool_heading_key(None), "pop.genPool");
        assert_eq!(
            gen_pool_empty_key(Some(PoolSource::OppDeck)),
            "pop.genPoolNeedOppDeck"
        );
        assert_eq!(
            gen_pool_empty_key(Some(PoolSource::Died)),
            "pop.genPoolDiedEmpty"
        );
        assert_eq!(
            gen_pool_empty_key(Some(PoolSource::OppDied)),
            "pop.genPoolOppDiedEmpty"
        );
        assert_eq!(
            gen_pool_empty_key(Some(PoolSource::Deck)),
            "pop.genPoolDeckEmpty"
        );
        assert_eq!(
            gen_pool_empty_key(Some(PoolSource::Hand)),
            "pop.genPoolHandEmpty"
        );
        assert_eq!(
            gen_pool_empty_key(Some(PoolSource::OppClass)),
            "pop.genPoolEmpty"
        );
        assert_eq!(
            gen_pool_empty_key(Some(PoolSource::Collectible)),
            "pop.genPoolEmpty"
        );
        assert_eq!(gen_pool_empty_key(None), "pop.genPoolEmpty");
        assert_eq!(
            oracle_pop_keys(Some(OracleKind::Mixtape)),
            OracleKeys {
                title: "pop.oracleMixtape",
                empty: "pop.oracleMixtapeEmpty",
            }
        );
        assert_eq!(
            oracle_pop_keys(Some(OracleKind::Held3)).title,
            "pop.oracleHeld"
        );
        assert_eq!(
            oracle_pop_keys(Some(OracleKind::Tess)),
            OracleKeys {
                title: "pop.oracle",
                empty: "pop.oracleEmpty",
            }
        );
        assert_eq!(oracle_pop_keys(None).empty, "pop.oracleEmpty");
    }

    #[test]
    fn dynamic_title_key_follows_ts_chain() {
        use DynamicRelatedKind as K;
        assert_eq!(
            dynamic_title_key(K::Sideboard, Some(AffectKind::Buff), None, None),
            "pop.sideboard"
        );
        assert_eq!(
            dynamic_title_key(K::Affected, Some(AffectKind::CostReduce), None, None),
            "pop.costReduce"
        );
        assert_eq!(
            dynamic_title_key(
                K::Affected,
                Some(AffectKind::CostReduce),
                None,
                Some(PoolSource::Hand)
            ),
            "pop.costReduce",
            "减费标题本来就不分手牌 / 牌库"
        );
        assert_eq!(
            dynamic_title_key(K::Affected, Some(AffectKind::Buff), None, None),
            "pop.deckBuff"
        );
        assert_eq!(
            dynamic_title_key(
                K::Affected,
                Some(AffectKind::Buff),
                None,
                Some(PoolSource::Hand)
            ),
            "pop.handBuff",
            "手牌加成（如拼装半段的手牌池）不写成牌库牌"
        );
        assert_eq!(
            dynamic_title_key(
                K::Affected,
                Some(AffectKind::Buff),
                None,
                Some(PoolSource::Deck)
            ),
            "pop.deckBuff"
        );
        assert_eq!(
            dynamic_title_key(K::Drawpool, None, None, None),
            "pop.drawPool"
        );
        assert_eq!(
            dynamic_title_key(K::Oracle, None, Some(OracleKind::Macaw), None),
            "pop.oracleMacaw"
        );
        assert_eq!(
            dynamic_title_key(K::Affected, None, None, None),
            "pop.affected"
        );
    }

    /// Q16：宿主的 `titleKey` 在字典里有时优先于按种类推的标题（没有就退回按种类推，不把键名写出来）；
    /// 空态键不随标题键变，但条件区块的空列表不写空态行（「条件已满足」/ 本回合、上回合、起始卡组类条件没有可列的牌，
    /// 「牌库中已无符合条件的牌」对它们是错话，R12 预审 G3-B3）；抽牌池分支各自成组。
    #[test]
    fn host_title_key_and_drawpool_branches() {
        use DynamicRelatedKind as K;
        let tr = crate::test_support::tr_locale("zh-CN");
        let mut dy = DynamicRelatedVM {
            kind: K::Drawpool,
            ..DynamicRelatedVM::default()
        };
        assert_eq!(block_title_key(tr, &dy), "pop.drawPool");
        assert_eq!(empty_key(&dy), "pop.drawPoolEmpty");
        assert_eq!(drawpool_branches(&dy), None);
        dy.title_key = Some("pop.conditionBlockers".to_owned());
        assert_eq!(block_title_key(tr, &dy), "pop.conditionBlockers");
        dy.title_key = Some("pop.notInDictionary".to_owned());
        assert_eq!(
            block_title_key(tr, &dy),
            "pop.drawPool",
            "字典里没有的键不用"
        );
        dy.title_key = Some("pop.conditionBlockers".to_owned());
        assert_eq!(empty_key(&dy), "pop.drawPoolEmpty", "空态键不随标题键变");
        assert_eq!(
            listed_empty_key(&dy, false),
            Some("pop.drawPoolEmpty"),
            "动态区块的抽牌池空了照写空态"
        );
        assert_eq!(
            listed_empty_key(&dy, true),
            None,
            "条件区块空列表不写「牌库中已无符合条件的牌」"
        );
        for key in [
            "pop.conditionMet",
            "pop.conditionSchoolThisTurn",
            "pop.conditionLastTurnMinions",
            "pop.conditionDeckSize",
            "pop.conditionStartDupes",
        ] {
            dy.title_key = Some(key.to_owned());
            assert_eq!(listed_empty_key(&dy, true), None, "{key}：只留标题");
        }
        dy.title_key = Some("pop.conditionBlockers".to_owned());
        let branch = |label: &str| DynamicRelatedBranchVM {
            label: label.to_owned(),
            cards: vec![card("A", 1)],
            pool_source: None,
            unknown_count: None,
        };
        dy.branches = Some(vec![branch("selfDraws"), branch("oppDraws")]);
        let labels: Vec<&str> = drawpool_branches(&dy)
            .unwrap_or_default()
            .iter()
            .map(|b| b.label.as_str())
            .collect();
        assert_eq!(labels, ["selfDraws", "oppDraws"]);
        dy.branches = Some(Vec::new());
        assert_eq!(drawpool_branches(&dy), None, "空分支表按无分支画");
        let genpool = DynamicRelatedVM {
            kind: K::Genpool,
            branches: Some(vec![branch("mine")]),
            ..DynamicRelatedVM::default()
        };
        assert_eq!(drawpool_branches(&genpool), None, "生成池分支走浏览器页签");
        let oracle = DynamicRelatedVM {
            kind: K::Oracle,
            title_key: Some("pop.conditionBlockers".to_owned()),
            ..DynamicRelatedVM::default()
        };
        assert_eq!(empty_key(&oracle), "pop.oracleEmpty");
    }

    /// 机制筛选 chip：有 `marker.*` 文案的显示文案，三种生成池专用机制走各自的键，字典里没有的机制不出 chip。
    #[test]
    fn mech_chip_labels_never_show_raw_keys() {
        let tr = crate::test_support::tr_locale("zh-CN");
        assert_eq!(mech_label(tr, "TAUNT").as_deref(), Some("嘲讽"));
        assert_eq!(mech_label(tr, "OBJECTIVE").as_deref(), Some("持续法术"));
        assert_eq!(
            mech_label(tr, "PALADIN_AURA").as_deref(),
            Some("圣骑士光环")
        );
        assert_eq!(mech_label(tr, "OLD_GOD").as_deref(), Some("古神"));
        assert_eq!(mech_label(tr, "AURA"), None, "未映射的机制不出");
        assert_eq!(mech_label(tr, ""), None);
    }

    /// 详情回包连同原树一起交回（同卡刷新按原树判断内容有没有变）；`null` 回包没有详情也没有树。
    #[test]
    fn detail_reply_keeps_the_wire_tree() {
        let wire = serde_json::json!({
            "card": {"cardId": "A", "name": "A", "cost": 1}, "parents": [], "related": [],
            "dynamic": {"kind": "genpool", "cards": [], "unknownCount": 2}
        });
        let (det, tree) = detail_with_tree(&wire).expect("合法详情").expect("有详情");
        assert_eq!(tree, wire);
        assert_eq!(det.dynamic.and_then(|d| d.unknown_count), Some(2));
        assert!(detail_with_tree(&serde_json::Value::Null)
            .expect("null 合法")
            .is_none());
        assert!(detail_with_tree(&serde_json::json!({"ok": false})).is_err());
    }

    #[test]
    fn pinned_hint_splits_on_middle_dot() {
        assert_eq!(
            split_pinned_hint("已固定 · Ctrl 或点击取消"),
            ("已固定".to_owned(), Some("Ctrl 或点击取消".to_owned()))
        );
        assert_eq!(split_pinned_hint("Pinned"), ("Pinned".to_owned(), None));
        assert_eq!(
            split_pinned_hint("a · b · c"),
            ("a".to_owned(), Some("b · c".to_owned()))
        );
    }

    #[test]
    fn parse_int_prefix_like_js_parse_int() {
        assert_eq!(parse_int_prefix(None), 0);
        assert_eq!(parse_int_prefix(Some("2")), 2);
        assert_eq!(parse_int_prefix(Some(" 3x")), 3);
        assert_eq!(parse_int_prefix(Some("abc")), 0);
        assert_eq!(parse_int_prefix(Some("-1")), -1);
        assert_eq!(parse_int_prefix(Some("")), 0);
    }

    /// 真机缺陷 #15：卡图全失败的文字兜底——费用未知（`?` / 空）只写卡名，已知费用照旧「费用 卡名」。
    #[test]
    fn pop_fallback_text_omits_unknown_cost() {
        assert_eq!(pop_fallback_text("?", "阿塔尼斯"), "阿塔尼斯");
        assert_eq!(pop_fallback_text("", "阿塔尼斯"), "阿塔尼斯");
        assert_eq!(pop_fallback_text("3", "火球术"), "3 火球术");
        assert_eq!(pop_fallback_text("0", "幸运币"), "0 幸运币");
    }

    #[test]
    fn pop_class_states() {
        assert_eq!(pop_class(false, true, true), "hidden");
        assert_eq!(pop_class(true, false, false), "");
        assert_eq!(pop_class(true, true, false), "is-pinned");
        assert_eq!(pop_class(true, true, true), "is-pinned has-related");
    }

    // overlayCounters.test.ts：i18nKeyOrRaw
    #[test]
    fn key_or_raw_falls_back_to_raw() {
        assert_eq!(
            key_or_raw("pop.pool_foo".to_owned(), "pop.pool_foo", "foo"),
            "foo"
        );
        assert_eq!(
            key_or_raw("法术".to_owned(), "pop.pool_SPELL", "SPELL"),
            "法术"
        );
    }

    #[test]
    fn attr_value_safe_rejects_selector_breakers() {
        assert!(attr_value_safe("CS2_029"));
        assert!(attr_value_safe("BG-001"));
        assert!(!attr_value_safe(""));
        assert!(!attr_value_safe("a\"]"));
        assert!(!attr_value_safe("a b"));
    }

    /// r15 s3-size：`pool_types`（二分有序插入）与 `pool_mech_chips`（手写稳定插入排序）同改前的
    /// `BTreeSet` 收集 / `sort_by_key(Reverse)` 逐项相同（含空串、重复、非 ASCII、同数并列、超过 8 种不截断）。
    #[test]
    fn pool_types_and_mech_chips_match_btreeset_and_stable_sort() {
        fn old_types(cards: &[CardLiteVM]) -> Vec<String> {
            cards
                .iter()
                .filter_map(|c| c.card_type.clone().filter(|t| !t.is_empty()))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect()
        }
        fn old_mech(cards: &[CardLiteVM]) -> Vec<(String, usize)> {
            let mut counts: Vec<(String, usize)> = Vec::new();
            for mech in cards.iter().filter_map(|c| c.mechanics.as_ref()).flatten() {
                match counts.iter_mut().find(|(k, _)| k == mech) {
                    Some((_, n)) => *n += 1,
                    None => counts.push((mech.clone(), 1)),
                }
            }
            counts.sort_by_key(|a| std::cmp::Reverse(a.1));
            counts
        }
        let types = [
            "SPELL", "MINION", "", "WEAPON", "MINION", "HERO", "LOCATION", "Spell", "随从",
            "SPELL", "A", "",
        ];
        let mechs: [&[&str]; 9] = [
            &["TAUNT", "DAMAGE"],
            &["BATTLECRY"],
            &["DEATHRATTLE", "TAUNT", "RUSH"],
            &[],
            &["A", "B", "C", "D", "E", "F", "G", "H", "I", "J"],
            &["RUSH", "BATTLECRY", "RUSH"],
            &["J", "I"],
            &["DAMAGE"],
            &["战吼"],
        ];
        for n in 0..=types.len() {
            let cards: Vec<CardLiteVM> = (0..n)
                .map(|i| {
                    let mut c = card(&format!("C{i}"), 0);
                    c.card_type = (i % 5 != 4).then(|| types[i].to_owned());
                    c.mechanics = (i % 4 != 3).then(|| {
                        mechs[i % mechs.len()]
                            .iter()
                            .map(|m| (*m).to_owned())
                            .collect()
                    });
                    c
                })
                .collect();
            assert_eq!(pool_types(&cards), old_types(&cards), "前 {n} 张");
            assert_eq!(pool_mech_chips(&cards), old_mech(&cards), "前 {n} 张");
        }
    }

    #[test]
    fn pool_filter_and_chips() {
        let mut fireball = card("CS2_029", 4);
        fireball.name = "Fireball".to_owned();
        fireball.card_type = Some("SPELL".to_owned());
        fireball.mechanics = Some(vec!["DAMAGE".to_owned()]);
        let mut yeti = card("CS2_182", 4);
        yeti.card_type = Some("MINION".to_owned());
        yeti.attack = Some(4);
        yeti.health = Some(5);
        let mut giant = card("EX1_620", 20);
        giant.card_type = Some("MINION".to_owned());
        giant.attack = Some(8);
        giant.health = Some(8);
        giant.mechanics = Some(vec!["TAUNT".to_owned(), "DAMAGE".to_owned()]);
        let mut wisp = card("CS2_231", -1);
        wisp.card_type = Some("MINION".to_owned());
        wisp.attack = Some(1);
        wisp.health = Some(1);
        wisp.mechanics = Some(vec!["TAUNT".to_owned()]);
        let cards = vec![fireball, yeti, giant, wisp];

        assert_eq!(
            pool_cost_chips(&cards),
            vec![
                ("0".to_owned(), 1),
                ("4".to_owned(), 2),
                ("20".to_owned(), 1)
            ]
        );
        assert_eq!(
            pool_types(&cards),
            vec!["MINION".to_owned(), "SPELL".to_owned()]
        );
        assert_eq!(
            pool_stat_chips(&cards, |c| c.attack),
            Some((vec![1, 4], true))
        );
        let repeated = [Some(3), Some(3), None].map(|attack| CardLiteVM {
            attack,
            ..CardLiteVM::default()
        });
        assert_eq!(pool_stat_chips(&repeated, |c| c.attack), None);
        // 同数（2 次）保持首次出现顺序：DAMAGE 先于 TAUNT
        assert_eq!(
            pool_mech_chips(&cards),
            vec![("DAMAGE".to_owned(), 2), ("TAUNT".to_owned(), 2)]
        );

        let ids = |f: &PoolFilter| -> Vec<String> {
            pool_filter(&cards, f)
                .into_iter()
                .map(|c| c.card_id.clone())
                .collect()
        };
        assert_eq!(ids(&PoolFilter::default()).len(), 4);
        let by_cost = PoolFilter {
            cost: Some("4".to_owned()),
            ..PoolFilter::default()
        };
        assert_eq!(
            ids(&by_cost),
            vec!["CS2_029".to_owned(), "CS2_182".to_owned()]
        );
        let by_cost_zero = PoolFilter {
            cost: Some("0".to_owned()),
            ..PoolFilter::default()
        };
        assert_eq!(ids(&by_cost_zero), vec!["CS2_231".to_owned()]);
        let big = PoolFilter {
            atk: Some("6+".to_owned()),
            mech: Some("TAUNT".to_owned()),
            ..PoolFilter::default()
        };
        assert_eq!(ids(&big), vec!["EX1_620".to_owned()]);
        let spell_query = PoolFilter {
            query: "fire".to_owned(),
            kind: Some("SPELL".to_owned()),
            ..PoolFilter::default()
        };
        assert_eq!(ids(&spell_query), vec!["CS2_029".to_owned()]);
    }

    #[test]
    fn pool_data_prefers_branches() {
        let root = PoolData {
            detail: Arc::new(CardDetailVM {
                dynamic: Some(DynamicRelatedVM {
                    cards: vec![card("A", 1)],
                    pool_source: Some(PoolSource::Hand),
                    unknown_count: Some(2),
                    ..DynamicRelatedVM::default()
                }),
                ..CardDetailVM::default()
            }),
            part: None,
        };
        assert_eq!(root.active(3).0.len(), 1);
        assert_eq!(root.active(3).1, Some(PoolSource::Hand));
        assert_eq!(root.backs(0), Some(2));
        assert_eq!(root.backs(3), Some(2), "无分支：取整块，页签下标无关");
        assert!(root.has_backs());
        let branched = PoolData {
            detail: Arc::new(CardDetailVM {
                dynamic: Some(DynamicRelatedVM {
                    branches: Some(vec![DynamicRelatedBranchVM {
                        label: "mine".to_owned(),
                        cards: vec![card("B", 2), card("C", 3)],
                        pool_source: Some(PoolSource::Died),
                        unknown_count: None,
                    }]),
                    cards: vec![card("A", 1)],
                    pool_source: Some(PoolSource::Hand),
                    ..DynamicRelatedVM::default()
                }),
                ..CardDetailVM::default()
            }),
            part: None,
        };
        assert_eq!(branched.active(0).0.len(), 2);
        assert_eq!(branched.active(0).1, Some(PoolSource::Died));
        assert!(branched.active(1).0.is_empty());
        assert_eq!(branched.active(1).1, None);
        assert_eq!(branched.backs(0), None, "宿主没给未知数就没有背面牌");
        assert!(!branched.has_backs());
        let mut marked = branched.clone();
        let dy = Arc::make_mut(&mut marked.detail).dynamic.as_mut().unwrap();
        dy.unknown_count = Some(3);
        assert_eq!(
            marked.backs(0),
            Some(3),
            "单支只给了整块合计的旧形状照整块判"
        );
        let dy = Arc::make_mut(&mut marked.detail).dynamic.as_mut().unwrap();
        dy.unknown_count = Some(0);
        assert_eq!(marked.backs(0), None, "0 张不画背面牌");
        // 多分支：背面牌各归各的页签；页签越界没有
        let two = PoolData {
            detail: Arc::new(CardDetailVM {
                dynamic: Some(DynamicRelatedVM {
                    branches: Some(vec![
                        DynamicRelatedBranchVM {
                            label: "mine".to_owned(),
                            cards: vec![card("B", 2)],
                            pool_source: Some(PoolSource::Deck),
                            unknown_count: Some(2),
                        },
                        DynamicRelatedBranchVM {
                            label: "opp".to_owned(),
                            cards: Vec::new(),
                            pool_source: Some(PoolSource::OppDeck),
                            unknown_count: Some(25),
                        },
                    ]),
                    cards: vec![card("B", 2)],
                    pool_source: Some(PoolSource::Deck),
                    ..DynamicRelatedVM::default()
                }),
                ..CardDetailVM::default()
            }),
            part: None,
        };
        assert_eq!(two.backs(0), Some(2), "我方页签只画我方牌库的背面牌");
        assert_eq!(two.backs(1), Some(25), "对手页签画对手牌库的");
        assert_eq!(two.backs(2), None);
        assert!(two.has_backs());
        let encoded = serde_json::to_value(&*two.detail).unwrap();
        assert_eq!(
            encoded["dynamic"]["branches"][1]["unknownCount"],
            serde_json::json!(25),
            "分支的未知数以 unknownCount 上线"
        );
        assert_eq!(
            Some(&*two.detail),
            crate::tree_de::card_detail(&encoded).unwrap().as_ref(),
            "分支的 unknownCount 经树解码不丢"
        );
        Arc::make_mut(&mut marked.detail).dynamic_parts = Some(
            [root.dynamic().unwrap(), marked.dynamic().unwrap()]
                .into_iter()
                .enumerate()
                .map(|(index, dynamic)| hm_contract::types::CardDynamicPartVM {
                    source: card("half", 1),
                    half: (index + 1) as u8,
                    label: ["part".into(), "半段".into()],
                    dynamic: dynamic.clone(),
                })
                .collect(),
        );
        let encoded = serde_json::to_value(&*marked.detail).unwrap();
        let decoded = crate::tree_de::card_detail(&encoded).unwrap();
        assert_eq!(
            Some(&*marked.detail),
            decoded.as_ref(),
            "dynamic parts must survive the Value decoder"
        );
        for (part, expected) in [(0, Some(2)), (1, None)] {
            marked.part = Some(part);
            assert_eq!(marked.backs(0), expected, "半段各读自己的未知数");
        }
        marked.part = Some(2);
        assert!(marked.backs(0).is_none());
    }
}
