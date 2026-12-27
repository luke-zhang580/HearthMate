//! 记牌器的联动描边，由炉石客户端内悬停的牌驱动。

pub(super) mod pool_tooltip;

use std::cell::RefCell;
use std::collections::HashSet;

use hm_contract::card_id::strip_set_prefix;
use hm_contract::types::{
    CardDetailVM, CardQueryContext, DynamicRelatedKind, HighlightTargetVM, HighlightTargetZone,
    MatchSide, PoolSource, PossibleCardVM,
};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::Element;

use super::ctx::OverlayCtx;
use crate::bridge::document;
use crate::components::card_details::{fetch_details, peek_cached_details};

/// 协同高亮与悬浮层行 DOM 契约的共享 `data-*` 属性与选择器常量（UI-03）。
pub(super) mod attrs {
    pub(crate) const CARD_ID: &str = "data-card-id";
    pub(crate) const ENTITY_ID: &str = "data-entity-id";
    pub(crate) const OPP_HAND: &str = "data-opp-hand";
    pub(crate) const POSSIBLE_POOL: &str = "data-possible-pool";
    pub(crate) const CARD_SIDE: &str = "data-card-side";
    pub(crate) const DECK_KNOWN: &str = "data-deck-known";
    pub(crate) const CARD_ZONE: &str = "data-card-zone";
    pub(crate) const OPP_DECK: &str = "data-opp-deck";
    pub(crate) const DECK_MAIN: &str = "data-deck-main";
    pub(crate) const DECK_GAINED: &str = "data-deck-gained";
    pub(crate) const HAND_POSITION: &str = "data-hand-position";
    pub(crate) const SYNERGY_SCHOOL: &str = "data-synergy-school";
    pub(crate) const SYNERGY_CHANNEL: &str = "data-synergy-channel";

    pub(crate) const SYNERGY_ROW_SEL: &str =
        "[data-card-id], [data-possible-pool='1'], [data-opp-hand='1'][data-entity-id]";
    pub(crate) const CARD_SIDE_SEL: &str = "[data-card-side]";
}

/// 协同高亮 class。
const SYNERGY: &str = "synergy";
const SYNERGY_SRC: &str = "synergy-src";
const SYNERGY_SECONDARY: &str = "synergy-secondary";
const SYNERGY_ANY_SEL: &str = ".synergy, .synergy-src, .synergy-secondary";

/// 详情 IPC 失败时的指数退避参数（UI-02）：1s → 2s → 4s → …，上限 30s。
const HOVER_RETRY_BASE_MS: f64 = 1_000.0;
const HOVER_RETRY_MAX_MS: f64 = 30_000.0;

/* ───────────────────────── 协同高亮 ───────────────────────── */

/// 候选池里的卡牌 id（空串不算）。
fn pool_ids(pool: &[PossibleCardVM]) -> impl Iterator<Item = &str> {
    pool.iter()
        .map(|c| c.card_id.as_str())
        .filter(|id| !id.is_empty())
}

/// 衍生物、母卡和非生成关联的卡号键。悬停来源由实体单独匹配。
fn synergy_key_set(card_id: &str, det: &CardDetailVM) -> HashSet<String> {
    let scoped_only = det
        .highlight
        .as_ref()
        .is_some_and(|highlight| highlight.scoped_only);
    let suppress_drawpool = det.suppress_drawpool_synergy;
    let dynamic = det
        .dynamic
        .iter()
        .filter(|_| !scoped_only && det.dynamic_parts.is_none())
        .filter(|d| {
            d.kind != DynamicRelatedKind::Genpool
                && !(suppress_drawpool && d.kind == DynamicRelatedKind::Drawpool)
        })
        .chain(
            det.dynamic_parts
                .iter()
                .flatten()
                .filter(|p| {
                    p.dynamic.kind != DynamicRelatedKind::Genpool
                        && !(p.suppress_drawpool_synergy
                            && matches!(
                                p.dynamic.kind,
                                DynamicRelatedKind::Drawpool | DynamicRelatedKind::Affected
                            ))
                })
                .map(|p| &p.dynamic),
        );
    det.related
        .iter()
        .map(|c| c.card_id.as_str())
        .chain(det.parents.iter().map(|c| c.card_id.as_str()))
        .filter(|_| !scoped_only)
        .chain(dynamic.flat_map(|d| {
            d.cards
                .iter()
                .chain(d.branches.iter().flatten().flat_map(|b| &b.cards))
                .map(|c| c.card_id.as_str())
        }))
        .map(strip_set_prefix)
        .filter(|&id| {
            !det.highlight.as_ref().is_some_and(|h| h.excludes_source)
                || id != strip_set_prefix(card_id)
        })
        .map(str::to_owned)
        .collect()
}

/// 只有明确取自当前区域的生成候选才有对应行。阵亡目标使用实线。
fn generation_pool_targets(det: &CardDetailVM) -> Vec<HighlightTargetVM> {
    let Some(side) = det.query_side else {
        return Vec::new();
    };
    let opponent = match side {
        MatchSide::Me => MatchSide::Opp,
        MatchSide::Opp => MatchSide::Me,
    };
    let mut targets = Vec::new();
    let mut add = |source, cards: &[hm_contract::types::CardLiteVM]| {
        let (target_side, zone) = match source {
            Some(PoolSource::Hand) => (side, HighlightTargetZone::Hand),
            Some(PoolSource::Deck) => (side, HighlightTargetZone::Deck),
            Some(PoolSource::OppDeck) => (opponent, HighlightTargetZone::Deck),
            Some(PoolSource::Died) => (side, HighlightTargetZone::Graveyard),
            Some(PoolSource::OppDied) => (opponent, HighlightTargetZone::Graveyard),
            _ => return,
        };
        targets.extend(
            cards
                .iter()
                .filter(|card| !card.card_id.is_empty())
                .map(|card| HighlightTargetVM {
                    card_id: card.card_id.clone(),
                    zone,
                    side: target_side,
                    secondary: zone != HighlightTargetZone::Graveyard,
                    ..HighlightTargetVM::default()
                }),
        );
    };
    for pool in det
        .dynamic
        .iter()
        .filter(|_| det.dynamic_parts.is_none())
        .chain(det.dynamic_parts.iter().flatten().map(|part| &part.dynamic))
        .filter(|pool| pool.kind == DynamicRelatedKind::Genpool)
    {
        if let Some(branches) = pool
            .branches
            .as_ref()
            .filter(|branches| !branches.is_empty())
        {
            for branch in branches {
                add(branch.pool_source, &branch.cards);
            }
        } else {
            add(pool.pool_source, &pool.cards);
        }
    }
    targets
}

/// 原有跨面板联动与精确区域高亮分别缓存。
#[derive(Default)]
struct SynergyKeys {
    dynamic: HashSet<String>,
    highlights: Vec<HighlightTargetVM>,
    secondary_highlights: Vec<HighlightTargetVM>,
    excludes_source: bool,
    query_side: Option<MatchSide>,
}

impl SynergyKeys {
    fn is_empty(&self) -> bool {
        self.dynamic.is_empty()
            && self.highlights.is_empty()
            && self.secondary_highlights.is_empty()
    }
}

fn synergy_keys(card_id: &str, det: &CardDetailVM) -> SynergyKeys {
    let generated = generation_pool_targets(det);
    let (secondary, primary): (Vec<_>, Vec<_>) = det
        .highlight
        .iter()
        .filter(|_| det.query_side.is_some())
        .flat_map(|h| &h.targets)
        .chain(&generated)
        .filter(|target| {
            !target.card_id.is_empty()
                || (target.zone == HighlightTargetZone::Hand && target.entity_id.is_some())
        })
        .partition(|target| target.secondary);
    SynergyKeys {
        dynamic: synergy_key_set(card_id, det),
        highlights: primary.into_iter().cloned().collect(),
        secondary_highlights: secondary.into_iter().cloned().collect(),
        excludes_source: det.highlight.as_ref().is_some_and(|h| h.excludes_source),
        query_side: det.query_side,
    }
}

fn side_attr(side: MatchSide) -> &'static str {
    match side {
        MatchSide::Me => "me",
        MatchSide::Opp => "opp",
    }
}

/// 匹配仍在牌库的原始牌、洗入牌和已知顶底牌。已抽空的原始牌行只供回看。
fn deck_target_zone(
    main: Option<&str>,
    gained: Option<&str>,
    known: Option<&str>,
    depleted: bool,
) -> Option<HighlightTargetZone> {
    if main == Some("1") && !depleted {
        return Some(HighlightTargetZone::StartingDeck);
    }
    if gained == Some("1") {
        return Some(HighlightTargetZone::AddedDeck);
    }
    matches!(known, Some("top" | "bottom")).then_some(HighlightTargetZone::Deck)
}

#[derive(Clone, Copy, Default)]
struct HighlightCandidate<'a> {
    card_id: Option<&'a str>,
    side: Option<&'a str>,
    zone: Option<HighlightTargetZone>,
    hand_position: Option<i64>,
    entity_id: Option<i64>,
    known_deck: bool,
    mulligan_hand: bool,
}

fn matching_highlight<'a>(
    candidate: &HighlightCandidate<'_>,
    keys: &'a [HighlightTargetVM],
) -> Option<&'a HighlightTargetVM> {
    let zone = candidate.zone?;
    keys.iter().find(|target| {
        (if target.card_id.is_empty() {
            zone == HighlightTargetZone::Hand && target.entity_id.is_some()
        } else {
            Some(target.card_id.as_str()) == candidate.card_id
        }) && (target.zone == zone
            || (target.zone == HighlightTargetZone::Deck
                && matches!(
                    zone,
                    HighlightTargetZone::StartingDeck | HighlightTargetZone::AddedDeck
                )))
            && candidate.side == Some(side_attr(target.side))
            && (!target.known_deck_only || candidate.known_deck)
            && (target.hand_position.is_none() || target.hand_position == candidate.hand_position)
            && (target.entity_id.is_none()
                || target.entity_id == candidate.entity_id
                || (candidate.mulligan_hand
                    && !target.card_id.is_empty()
                    && candidate.entity_id.is_none()))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceMatch {
    None,
    AnyCard,
    Entity(&'static str, i64),
}

fn source_identity(hover: &MemoryHover, keys: &SynergyKeys) -> SourceMatch {
    if keys.excludes_source {
        return SourceMatch::None;
    }
    match hover.context.as_ref() {
        // 无上下文的纯 hoverCardId 路径（如内存读卡无实体上下文回退）按同卡号标来源。
        None => SourceMatch::AnyCard,
        Some(query) => {
            if keys.query_side != Some(query.side) {
                return SourceMatch::None;
            }
            match query.entity_id {
                Some(id) => SourceMatch::Entity(side_attr(query.side), id),
                None => SourceMatch::None,
            }
        }
    }
}

fn pool_contains(pool: &[PossibleCardVM], hover_key: &str) -> bool {
    pool_ids(pool).any(|id| strip_set_prefix(id) == hover_key)
}

/// 检查当前对手候选池行是否包含被悬停卡，避免无协同关系时清掉外部或已钉住的协同描边。
fn has_pool_match(ctx: OverlayCtx, card_id: &str) -> bool {
    let hover_key = strip_set_prefix(card_id);
    if hover_key.is_empty() {
        return false;
    }
    let Some(list) = document().and_then(|d| d.query_selector_all(attrs::SYNERGY_ROW_SEL).ok())
    else {
        return false;
    };
    ctx.state
        .try_with_untracked(|state| {
            let state = state.as_ref()?;
            Some((0..list.length()).any(|i| {
                let Some(el) = list.item(i).and_then(|n| n.dyn_into::<Element>().ok()) else {
                    return false;
                };
                el.get_attribute(attrs::POSSIBLE_POOL).as_deref() == Some("1")
                    && super::opp::anchor_pool(
                        &state.opp,
                        el.get_attribute(attrs::ENTITY_ID).as_deref(),
                        el.get_attribute(attrs::CARD_ID).as_deref(),
                    )
                    .is_some_and(|pool| pool_contains(pool, hover_key))
            }))
        })
        .flatten()
        .unwrap_or(false)
}

/// 按当前来源实体与候选键标记联动描边。`toggle` 写同值不产生 DOM 变更，
/// 所以每帧重涂只改真变了的行。
fn apply_synergy_keys(ctx: OverlayCtx, hover: &MemoryHover, keys: &SynergyKeys) {
    let Some(list) = document().and_then(|d| d.query_selector_all(attrs::SYNERGY_ROW_SEL).ok())
    else {
        return;
    };
    let hover_key = strip_set_prefix(&hover.card_id);
    let source = source_identity(hover, keys);
    for i in 0..list.length() {
        let Some(el) = list.item(i).and_then(|n| n.dyn_into::<Element>().ok()) else {
            continue;
        };
        let anchor_id = el.get_attribute(attrs::CARD_ID);
        let raw_entity = el.get_attribute(attrs::ENTITY_ID);
        let entity = raw_entity.as_deref().and_then(|id| id.parse::<i64>().ok());
        let opp_hand = el.has_attribute(attrs::OPP_HAND);
        let has_pool = el.get_attribute(attrs::POSSIBLE_POOL).as_deref() == Some("1");
        let (opponent_card, opponent_pos, pool_match) = if opp_hand || has_pool {
            ctx.state
                .try_with_untracked(|state| {
                    let Some(state) = state.as_ref() else {
                        return (None, None, false);
                    };
                    let hand = entity.filter(|_| opp_hand).and_then(|entity| {
                        state.opp.hand.iter().find(|card| card.entity_id == entity)
                    });
                    let card = hand
                        .filter(|card| card.known == Some(true))
                        .and_then(|card| card.card_id.clone());
                    let pool_match = has_pool
                        && super::opp::anchor_pool(
                            &state.opp,
                            raw_entity.as_deref(),
                            anchor_id.as_deref(),
                        )
                        .is_some_and(|pool| pool_contains(pool, hover_key));
                    (card, hand.and_then(|card| card.pos), pool_match)
                })
                .unwrap_or_default()
        } else {
            (None, None, false)
        };
        // 匿名行可将创建者卡图作为悬停锚点，不能视作该行自身的已知卡号。
        let card_id = if opp_hand { opponent_card } else { anchor_id };
        let card_key = card_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .map(strip_set_prefix);
        let side = el
            .closest(attrs::CARD_SIDE_SEL)
            .ok()
            .flatten()
            .and_then(|owner| owner.get_attribute(attrs::CARD_SIDE));
        let src = card_key == Some(hover_key)
            && match source {
                SourceMatch::None => false,
                SourceMatch::AnyCard => true,
                SourceMatch::Entity(owner, id) => {
                    side.as_deref() == Some(owner) && entity == Some(id)
                }
            };
        let dynamic_linked = card_key.is_some_and(|key| keys.dynamic.contains(key));
        let deck_known = el.get_attribute(attrs::DECK_KNOWN);
        let row_zone = el.get_attribute(attrs::CARD_ZONE);
        let zone = if row_zone.as_deref() == Some("graveyard") {
            Some(HighlightTargetZone::Graveyard)
        } else if row_zone.as_deref() == Some("board")
            || el.closest(".play-order-block").ok().flatten().is_some()
        {
            Some(HighlightTargetZone::Board)
        } else if row_zone.as_deref() == Some("hand") || opp_hand {
            Some(HighlightTargetZone::Hand)
        } else if side.as_deref() == Some("opp") && deck_known.as_deref() == Some("opp") {
            Some(HighlightTargetZone::Deck)
        } else if side.as_deref() == Some("opp")
            && row_zone.as_deref() == Some("deck")
            && el.has_attribute(attrs::OPP_DECK)
        {
            Some(HighlightTargetZone::StartingDeck)
        } else {
            deck_target_zone(
                el.get_attribute(attrs::DECK_MAIN).as_deref(),
                el.get_attribute(attrs::DECK_GAINED).as_deref(),
                deck_known.as_deref(),
                el.class_list().contains("depleted"),
            )
        };
        let mulligan_hand = zone == Some(HighlightTargetZone::Hand)
            && el.class_list().contains("mulligan-card-widget");
        let hand_position = el
            .get_attribute(attrs::HAND_POSITION)
            .and_then(|pos| pos.parse().ok())
            .or(opponent_pos);
        let candidate = HighlightCandidate {
            card_id: card_id.as_deref(),
            side: side.as_deref(),
            zone,
            hand_position,
            entity_id: entity,
            known_deck: deck_known.is_some(),
            mulligan_hand,
        };
        let primary_hit = matching_highlight(&candidate, &keys.highlights);
        let primary = dynamic_linked || primary_hit.is_some();
        let secondary_hit = if primary || src {
            None
        } else {
            matching_highlight(&candidate, &keys.secondary_highlights)
        };
        let secondary = !primary && !src && (pool_match || secondary_hit.is_some());
        let hit = primary_hit.or(secondary_hit);
        let school = hit.and_then(|h| h.spell_school.as_deref());
        if let Some(school) = school {
            if el.get_attribute(attrs::SYNERGY_SCHOOL).as_deref() != Some(school) {
                let _ = el.set_attribute(attrs::SYNERGY_SCHOOL, school);
            }
        } else if el.has_attribute(attrs::SYNERGY_SCHOOL) {
            let _ = el.remove_attribute(attrs::SYNERGY_SCHOOL);
        }
        let channel = hit
            .filter(|_| school.is_none())
            .and_then(|h| h.channel)
            .filter(|c| (1..=5).contains(c));
        if let Some(ch) = channel {
            let ch_s = ch.to_string();
            if el.get_attribute(attrs::SYNERGY_CHANNEL).as_deref() != Some(ch_s.as_str()) {
                let _ = el.set_attribute(attrs::SYNERGY_CHANNEL, &ch_s);
            }
        } else if el.has_attribute(attrs::SYNERGY_CHANNEL) {
            let _ = el.remove_attribute(attrs::SYNERGY_CHANNEL);
        }
        let linked = primary || secondary;
        let classes = el.class_list();
        for (name, on) in [
            (SYNERGY, linked),
            (SYNERGY_SRC, src),
            (SYNERGY_SECONDARY, secondary),
        ] {
            let _toggled = classes.toggle_with_force(name, on);
        }
    }
}

/// 摘掉全文档的高亮。
fn clear_synergy() {
    let Some(list) = document().and_then(|d| d.query_selector_all(SYNERGY_ANY_SEL).ok()) else {
        return;
    };
    for i in 0..list.length() {
        if let Some(el) = list.item(i).and_then(|n| n.dyn_into::<Element>().ok()) {
            let classes = el.class_list();
            let _removed = classes.remove_2(SYNERGY, SYNERGY_SRC);
            let _removed_secondary = classes.remove_1(SYNERGY_SECONDARY);
            let _ = el.remove_attribute(attrs::SYNERGY_SCHOOL);
            let _ = el.remove_attribute(attrs::SYNERGY_CHANNEL);
        }
    }
}

/// 本窗口的内存悬停高亮缓存（单飞合并 + 失败指数退避，见 UI-01 / UI-02 / RV-11）。
#[derive(Default)]
struct HoverState {
    ui_hover: Option<(MemoryHover, SynergyKeys)>,
    /// 局内内存悬停对手已知手牌的协同键（独立于 `ui_hover`，绝不阻塞 `repaint()` 轮询内存悬停状态）。
    mem_opp_hover: Option<(MemoryHover, SynergyKeys)>,
    /// 内存读卡悬停：当前卡与键集合
    mem_hover: Option<MemoryHover>,
    mem_keys: Option<SynergyKeys>,
    /// 是否真有一条 `fetch_details` IPC 在途（只在 `.await` 返回后复位，绝不提前清空）
    mem_pending: bool,
    /// 在途请求发起时的悬停目标与纪元，用于区分「同目标无关重绘」和「内容失效需补发」。
    pending_hover: Option<MemoryHover>,
    pending_generation: u64,
    /// 在途期间悬停目标或实时状态发生过变化：在途结束时合并补发 1 次
    mem_dirty: bool,
    /// 内容来源失效后，旧的同卡请求也不能恢复缓存。
    mem_generation: u64,
    /// 最近一次失败的悬停键（含 `cards_revision`）与指数退避计数 / 下次允许重试时刻（ms）
    failed_hover: Option<MemoryHover>,
    fail_count: u32,
    retry_after_ms: f64,
}

impl HoverState {
    fn set_ui_hover(&mut self, next: Option<(MemoryHover, SynergyKeys)>) -> bool {
        if next.is_some() {
            self.mem_opp_hover = None;
        }
        let had = self.ui_hover.is_some();
        self.ui_hover = next;
        had
    }

    fn set_mem_opp_hover(&mut self, next: Option<(MemoryHover, SynergyKeys)>) -> bool {
        let had = self.mem_opp_hover.is_some();
        self.mem_opp_hover = next;
        had
    }

    fn promote_mem_opp_to_ui(&mut self) -> bool {
        if let Some(entry) = self.mem_opp_hover.take() {
            self.ui_hover = Some(entry);
            true
        } else {
            false
        }
    }

    #[cfg(test)]
    fn blocks_memory_repaint(&self) -> bool {
        self.ui_hover.is_some()
    }

    /// 记录悬停目标变更（含 `cards_revision` 变更）：清空旧缓存与负缓存；在途请求保持单飞并记脏。
    fn set_hover(&mut self, hover: Option<MemoryHover>) -> bool {
        if self.mem_hover == hover {
            return false;
        }
        self.mem_hover = hover;
        self.mem_keys = None;
        self.mem_generation += 1;
        self.failed_hover = None;
        self.fail_count = 0;
        self.retry_after_ms = 0.0;
        if self.mem_pending {
            self.mem_dirty = true;
        }
        true
    }

    /// 局内状态变动使当前悬停的动态结果失效：保持在途单飞与当前同键负缓存退避，只标记补发。
    fn invalidate_live(&mut self) {
        self.mem_keys = None;
        self.mem_generation += 1;
        if self.mem_pending {
            self.mem_dirty = true;
        }
    }

    /// 决定是否启动一次新的 `fetch_details` IPC；单飞中仅在需求偏离在途请求时置脏，退避期内静默跳过。
    fn begin_fetch(&mut self, hover: &MemoryHover, now_ms: f64) -> Option<u64> {
        if self.mem_pending {
            if self.pending_generation != self.mem_generation
                || self.pending_hover.as_ref() != Some(hover)
            {
                self.mem_dirty = true;
            }
            return None;
        }
        if self.failed_hover.as_ref() == Some(hover) && now_ms < self.retry_after_ms {
            return None;
        }
        self.mem_pending = true;
        self.mem_dirty = false;
        self.pending_generation = self.mem_generation;
        self.pending_hover = Some(hover.clone());
        Some(self.mem_generation)
    }

    /// 一次 `fetch_details` IPC 结束：复位在途标记，返回 `(是否可应用本次结果, 是否需要补发一次)`。
    fn finish_fetch(
        &mut self,
        generation: u64,
        hover: &MemoryHover,
        succeeded: bool,
        now_ms: f64,
    ) -> (bool, bool) {
        self.mem_pending = false;
        self.pending_hover = None;
        let dirty = std::mem::take(&mut self.mem_dirty);
        let same_hover = self.mem_hover.as_ref() == Some(hover);
        if !succeeded {
            if same_hover {
                // 即便在途期间触发过 invalidate_live()，同一悬停目标的真实失败仍须进入指数退避（RV-11）。
                self.mem_keys = None;
                if self.failed_hover.as_ref() == Some(hover) {
                    self.fail_count = self.fail_count.saturating_add(1);
                } else {
                    self.failed_hover = Some(hover.clone());
                    self.fail_count = 1;
                }
                let shift = self.fail_count.saturating_sub(1).min(5);
                let delay = (HOVER_RETRY_BASE_MS * (1u64 << shift) as f64).min(HOVER_RETRY_MAX_MS);
                self.retry_after_ms = now_ms + delay;
                return (false, false);
            }
            let followup = self.mem_hover.is_some()
                && self.mem_keys.is_none()
                && (dirty || self.failed_hover.as_ref() != self.mem_hover.as_ref());
            return (false, followup);
        }
        if self.mem_generation != generation || !same_hover {
            let followup = self.mem_hover.is_some()
                && self.mem_keys.is_none()
                && (dirty || self.failed_hover.as_ref() != self.mem_hover.as_ref());
            return (false, followup);
        }
        self.failed_hover = None;
        self.fail_count = 0;
        self.retry_after_ms = 0.0;
        (true, dirty)
    }
}

#[derive(Clone, PartialEq)]
struct MemoryHover {
    cards_revision: u64,
    card_id: String,
    context: Option<CardQueryContext>,
    anchor: Option<[f64; 2]>,
}

thread_local! {
    static HOVER: RefCell<HoverState> = RefCell::new(HoverState::default());
}

/// 帧里的内存读卡悬停卡：`None` = 还没有帧；`Some(None)` = 帧里没有悬停卡。
fn mem_hover_card(ctx: OverlayCtx) -> Option<MemoryHover> {
    ctx.state
        .try_with_untracked(|s| {
            let s = s.as_ref()?;
            let mem = s.hs.mem_reader.as_ref()?;
            let card_id = mem.hover_card_id.as_ref().filter(|id| !id.is_empty())?;
            Some(MemoryHover {
                cards_revision: s.cards_db.revision,
                card_id: card_id.clone(),
                context: mem.hover_context.clone(),
                anchor: mem.hover_anchor,
            })
        })
        .flatten()
}

pub(super) fn apply_ui_hover(
    ctx: OverlayCtx,
    active: Option<(&str, Option<CardQueryContext>, &CardDetailVM)>,
) {
    if let Some((card_id, context, det)) = active {
        let keys = synergy_keys(card_id, det);
        if !keys.is_empty() || has_pool_match(ctx, card_id) {
            let hover = MemoryHover {
                cards_revision: 0,
                card_id: card_id.to_owned(),
                context,
                anchor: None,
            };
            clear_synergy();
            apply_synergy_keys(ctx, &hover, &keys);
            HOVER.with_borrow_mut(|z| {
                let _ = z.set_ui_hover(Some((hover, keys)));
            });
            return;
        }
    }
    let had = HOVER.with_borrow_mut(|z| z.set_ui_hover(None));
    if had {
        clear_synergy();
        repaint(ctx);
    }
}

/// 局内内存悬停对手已知手牌时绘制协同高亮：绝不写入 `ui_hover`，避免锁死 `repaint()` 对内存悬停离开的轮询。
pub(super) fn apply_mem_opp_hover(
    ctx: OverlayCtx,
    active: Option<(&str, Option<CardQueryContext>, &CardDetailVM)>,
) {
    if let Some((card_id, context, det)) = active {
        let keys = synergy_keys(card_id, det);
        if !keys.is_empty() || has_pool_match(ctx, card_id) {
            let hover = MemoryHover {
                cards_revision: 0,
                card_id: card_id.to_owned(),
                context,
                anchor: None,
            };
            clear_synergy();
            apply_synergy_keys(ctx, &hover, &keys);
            HOVER.with_borrow_mut(|z| {
                let _ = z.set_mem_opp_hover(Some((hover, keys)));
            });
            return;
        }
    }
    clear_mem_opp_hover();
}

pub(super) fn clear_mem_opp_hover() {
    let had = HOVER.with_borrow_mut(|z| z.set_mem_opp_hover(None));
    if had {
        clear_synergy();
    }
}

/// 从局内内存悬停对手手牌无缝滑入同一实体的悬浮层 UI（`.ohm-chip` / `#opp-panel`）时，将内存协同键平滑交接给 `ui_hover`。
pub(super) fn promote_mem_opp_hover_to_ui() {
    HOVER.with_borrow_mut(|z| {
        let _ = z.promote_mem_opp_to_ui();
    });
}

/// 局内内存读卡悬停对手手牌实体（含暗牌与明牌，通过 `opp.hand` 的 `entity_id` 精确识别）。
fn mem_hover_opp_hand(ctx: OverlayCtx) -> Option<(i64, String, i64, Option<[f64; 2]>)> {
    ctx.state
        .try_with_untracked(|s| {
            let s = s.as_ref()?;
            let mem = s.hs.mem_reader.as_ref()?;
            let q = mem.hover_context.as_ref()?;
            if q.side != hm_contract::types::MatchSide::Opp {
                return None;
            }
            let eid = q.entity_id?;
            let in_hand = s.opp.hand.iter().any(|c| c.entity_id == eid);
            if !in_hand {
                return None;
            }
            let cid = mem.hover_card_id.clone().unwrap_or_default();
            Some((eid, cid, q.match_started_at, mem.hover_anchor))
        })
        .flatten()
}

/// 同一张牌按缓存键重涂；换了牌先摘旧高亮、
/// 取详情后再涂，来源描边只匹配当前实体。
pub(super) fn repaint(ctx: OverlayCtx) {
    let has_ui = HOVER.with_borrow(|z| {
        if let Some((hover, keys)) = &z.ui_hover {
            apply_synergy_keys(ctx, hover, keys);
            return true;
        }
        false
    });
    if has_ui {
        return;
    }
    let opp_hand_hover = mem_hover_opp_hand(ctx);
    pool_tooltip::hover_opp_hand_from_memory(opp_hand_hover.clone());
    if opp_hand_hover.is_some() {
        let changed = HOVER.with_borrow_mut(|z| z.set_hover(None));
        if changed {
            clear_synergy();
            pool_tooltip::native(None, None, None);
        }
        HOVER.with_borrow(|z| {
            if let Some((hover, keys)) = &z.mem_opp_hover {
                apply_synergy_keys(ctx, hover, keys);
            }
        });
        return;
    }
    clear_mem_opp_hover();
    let hover = mem_hover_card(ctx);
    let changed = HOVER.with_borrow_mut(|z| z.set_hover(hover.clone()));
    if changed {
        clear_synergy();
        pool_tooltip::native(None, None, None);
    }
    let Some(hover) = hover else { return };
    let cached = HOVER.with_borrow(|z| z.mem_keys.is_some());
    if cached {
        HOVER.with_borrow(|z| {
            if let Some(keys) = &z.mem_keys {
                apply_synergy_keys(ctx, &hover, keys);
            }
        });
        return;
    }
    let revision = ctx
        .state
        .try_with_untracked(|s| {
            s.as_ref().map_or((None, 0), |s| {
                (
                    s.overlay.as_ref().and_then(|vm| vm.power_revision),
                    s.cards_db.revision,
                )
            })
        })
        .unwrap_or((None, 0));
    if let Some(det) =
        peek_cached_details(revision, &hover.card_id, 0, hover.context.as_ref(), false)
    {
        let keys = synergy_keys(&hover.card_id, &det);
        if HOVER.with_borrow(|z| z.ui_hover.is_none()) {
            apply_synergy_keys(ctx, &hover, &keys);
            let eid = hover.context.as_ref().and_then(|c| c.entity_id);
            pool_tooltip::native(Some(&det), hover.anchor, Some((&hover.card_id, eid)));
        }
        HOVER.with_borrow_mut(|z| {
            z.failed_hover = None;
            z.fail_count = 0;
            z.retry_after_ms = 0.0;
            z.mem_keys = Some(keys);
        });
        return;
    }
    let now_ms = js_sys::Date::now();
    let Some(generation) = HOVER.with_borrow_mut(|z| z.begin_fetch(&hover, now_ms)) else {
        return;
    };
    leptos::task::spawn_local(async move {
        let det = fetch_details(
            revision,
            hover.card_id.clone(),
            0,
            hover.context.clone(),
            false,
        )
        .await;
        let done_ms = js_sys::Date::now();
        let (apply, followup) =
            HOVER.with_borrow_mut(|z| z.finish_fetch(generation, &hover, det.is_some(), done_ms));
        if apply && mem_hover_card(ctx).as_ref() == Some(&hover) {
            if let Some(det) = det {
                let keys = synergy_keys(&hover.card_id, &det);
                if HOVER.with_borrow(|z| z.ui_hover.is_none()) {
                    apply_synergy_keys(ctx, &hover, &keys);
                    let eid = hover.context.as_ref().and_then(|c| c.entity_id);
                    pool_tooltip::native(Some(&det), hover.anchor, Some((&hover.card_id, eid)));
                }
                HOVER.with_borrow_mut(|z| z.mem_keys = Some(keys));
            }
        }
        if followup {
            super::request_repaint(ctx);
        }
    });
}

pub(super) fn invalidate_live_hover(ctx: OverlayCtx) {
    HOVER.with_borrow_mut(HoverState::invalidate_live);
    super::request_repaint(ctx);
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

    // 动态池键归一 CORE_/VAN_，缓存集合用于重涂。
    #[test]
    fn related_keys_and_hidden_candidate_pool_use_normalized_ids() {
        let det = CardDetailVM {
            related: vec![lite("VAN_EX1_002")],
            parents: vec![lite("EX1_003")],
            dynamic: Some(DynamicRelatedVM {
                cards: vec![lite("CORE_EX1_004")],
                ..DynamicRelatedVM::default()
            }),
            ..CardDetailVM::default()
        };
        let set = synergy_key_set("CORE_EX1_001", &det);
        assert_eq!(set, keys(&["EX1_002", "EX1_003", "EX1_004"]));
        assert!(pool_contains(
            &pool(&["EX1_888", "CORE_EX1_001"]),
            "EX1_001"
        ));
        assert!(!pool_contains(&pool(&["EX1_888", ""]), "EX1_001"));
    }

    #[test]
    fn source_highlight_needs_a_confirmed_side_and_entity() {
        let mut hover = MemoryHover {
            cards_revision: 1,
            card_id: "CORE_UNG_809".into(),
            context: Some(CardQueryContext {
                side: MatchSide::Me,
                entity_id: Some(27),
                match_started_at: 1,
            }),
            anchor: None,
        };
        let keys = SynergyKeys {
            query_side: Some(MatchSide::Me),
            ..SynergyKeys::default()
        };
        assert_eq!(
            source_identity(&hover, &keys),
            SourceMatch::Entity("me", 27)
        );
        assert_eq!(
            source_identity(&hover, &SynergyKeys::default()),
            SourceMatch::None
        );
        let excluded = SynergyKeys {
            excludes_source: true,
            ..keys
        };
        assert_eq!(source_identity(&hover, &excluded), SourceMatch::None);
        hover.context = Some(CardQueryContext {
            entity_id: None,
            ..hover.context.unwrap_or_default()
        });
        assert_eq!(
            source_identity(
                &hover,
                &SynergyKeys {
                    excludes_source: false,
                    ..excluded
                }
            ),
            SourceMatch::None
        );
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
        let set = synergy_key_set("SRC", &det);
        assert_eq!(set, keys(&["SELF_1", "OPP_1"]));
    }

    #[test]
    fn generation_candidates_only_mark_rows_in_their_observed_zone() {
        use hm_contract::types::{CardDynamicPartVM, DynamicRelatedBranchVM};
        let pool = |source, id| DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            pool_source: source,
            cards: vec![lite(id)],
            ..DynamicRelatedVM::default()
        };
        // 女巫的学徒能生成图腾物证，但同名牌库行没有参与这次随机生成。
        for source in [
            None,
            Some(PoolSource::Collectible),
            Some(PoolSource::OppClass),
        ] {
            let detail = CardDetailVM {
                query_side: Some(MatchSide::Me),
                dynamic: Some(pool(source, "MAW_003")),
                related: vec![lite("UNG_809t1")],
                ..CardDetailVM::default()
            };
            let set = synergy_keys("CORE_GIL_531", &detail);
            assert_eq!(set.dynamic, keys(&["UNG_809t1"]));
            assert!(set.secondary_highlights.is_empty());
        }
        let branch = |label: &str, source, id| DynamicRelatedBranchVM {
            label: label.to_owned(),
            pool_source: Some(source),
            cards: vec![lite(id)],
            unknown_count: None,
        };
        let detail = CardDetailVM {
            query_side: Some(MatchSide::Me),
            dynamic: Some(pool(Some(PoolSource::Hand), "STALE")),
            dynamic_parts: Some(vec![
                CardDynamicPartVM {
                    dynamic: DynamicRelatedVM {
                        branches: Some(vec![
                            branch("mine", PoolSource::Deck, "CORE_EX1_001"),
                            branch("opp", PoolSource::OppDeck, "EX1_002"),
                            branch("history", PoolSource::Died, "HISTORY"),
                        ]),
                        ..pool(Some(PoolSource::Deck), "CORE_EX1_001")
                    },
                    ..CardDynamicPartVM::default()
                },
                CardDynamicPartVM {
                    dynamic: pool(Some(PoolSource::Hand), "EX1_003"),
                    ..CardDynamicPartVM::default()
                },
            ]),
            ..CardDetailVM::default()
        };
        let set = synergy_keys("TIME_432", &detail);
        assert!(set.dynamic.is_empty());
        assert_eq!(set.highlights.len(), 1);
        let graveyard = HighlightTargetZone::Graveyard;
        let in_grave = |side, zone| {
            matching_highlight(
                &HighlightCandidate {
                    card_id: Some("HISTORY"),
                    side: Some(side),
                    zone: Some(zone),
                    ..HighlightCandidate::default()
                },
                &set.highlights,
            )
            .is_some()
        };
        assert!(in_grave("me", graveyard));
        assert!(!in_grave("opp", graveyard));
        assert!(!in_grave("me", HighlightTargetZone::Hand));
        assert_eq!(set.secondary_highlights.len(), 3);
        let linked = |id, side, zone, known_deck| {
            matching_highlight(
                &HighlightCandidate {
                    card_id: Some(id),
                    side: Some(side),
                    zone: Some(zone),
                    known_deck,
                    ..HighlightCandidate::default()
                },
                &set.secondary_highlights,
            )
            .is_some()
        };
        let deck = HighlightTargetZone::Deck;
        let hand = HighlightTargetZone::Hand;
        assert!(linked("CORE_EX1_001", "me", deck, false));
        assert!(!linked("CORE_EX1_001", "me", hand, false));
        assert!(!linked("EX1_001", "me", deck, false));
        assert!(linked("EX1_002", "opp", deck, true));
        // A reliable imported row also belongs to the deck. An archetype
        // guess or a contradicted import has no observed zone.
        assert!(linked("EX1_002", "opp", deck, false));
        assert!(!matching_highlight(
            &HighlightCandidate {
                card_id: Some("EX1_002"),
                side: Some("opp"),
                ..HighlightCandidate::default()
            },
            &set.secondary_highlights,
        )
        .is_some());
        assert!(!linked("EX1_002", "me", deck, true));
        assert!(linked("EX1_003", "me", hand, false));
        assert!(!linked("EX1_003", "opp", hand, false));
    }

    #[test]
    fn highlight_scope_preserves_side_region_and_exact_version() {
        use hm_contract::types::{HighlightTargetVM, HighlightVM};
        let det = CardDetailVM {
            query_side: Some(hm_contract::types::MatchSide::Me),
            highlight: Some(HighlightVM {
                excludes_source: false,
                scoped_only: false,
                cards: vec![lite("EX1_259")],
                targets: vec![HighlightTargetVM {
                    spell_school: None,
                    channel: None,
                    known_deck_only: false,
                    side: hm_contract::types::MatchSide::Me,
                    hand_position: None,
                    entity_id: None,
                    card_id: "EX1_259".into(),
                    zone: HighlightTargetZone::Hand,
                    secondary: false,
                }],
            }),
            ..CardDetailVM::default()
        };
        let set = synergy_keys("SRC", &det);
        assert!(set.dynamic.is_empty());
        for (card_id, side, zone, expected) in [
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
            assert_eq!(
                matching_highlight(
                    &HighlightCandidate {
                        card_id,
                        side,
                        zone,
                        ..HighlightCandidate::default()
                    },
                    &set.highlights,
                )
                .is_some(),
                expected
            );
        }
        let without = synergy_keys("SRC", &CardDetailVM::default());
        assert!(without.highlights.is_empty());

        let onyxia = CardDetailVM {
            query_side: Some(MatchSide::Opp),
            related: vec![lite("ONY_001t")],
            highlight: Some(HighlightVM {
                scoped_only: true,
                targets: vec![HighlightTargetVM {
                    side: MatchSide::Opp,
                    card_id: "ONY_001t".into(),
                    zone: HighlightTargetZone::Board,
                    entity_id: Some(642),
                    ..HighlightTargetVM::default()
                }],
                ..HighlightVM::default()
            }),
            ..CardDetailVM::default()
        };
        let set = synergy_keys("ONY_004", &onyxia);
        assert!(set.dynamic.is_empty());
        let linked = |side, entity_id| {
            matching_highlight(
                &HighlightCandidate {
                    card_id: Some("ONY_001t"),
                    side: Some(side),
                    zone: Some(HighlightTargetZone::Board),
                    entity_id,
                    ..HighlightCandidate::default()
                },
                &set.highlights,
            )
            .is_some()
        };
        assert!(linked("opp", Some(642)));
        assert!(!linked("opp", Some(643)));
        assert!(!linked("me", Some(642)));
        assert!(!linked("opp", None));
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
                excludes_source: false,
                scoped_only: false,
                cards: vec![lite("EX1_259")],
                targets: [HighlightTargetZone::Hand, HighlightTargetZone::Deck]
                    .into_iter()
                    .map(|zone| HighlightTargetVM {
                        spell_school: None,
                        channel: None,
                        known_deck_only: false,
                        side: hm_contract::types::MatchSide::Me,
                        hand_position: None,
                        entity_id: None,
                        card_id: "EX1_259".into(),
                        zone,
                        secondary: false,
                    })
                    .collect(),
            }),
            ..CardDetailVM::default()
        };
        let set = synergy_keys("SRC", &detail);
        assert_eq!(set.dynamic, keys(&["ASSEMBLED"]));
        for zone in [HighlightTargetZone::Hand, HighlightTargetZone::Deck] {
            assert!(matching_highlight(
                &HighlightCandidate {
                    card_id: Some("EX1_259"),
                    side: Some("me"),
                    zone: Some(zone),
                    ..HighlightCandidate::default()
                },
                &set.highlights,
            )
            .is_some());
        }
        assert!(!matching_highlight(
            &HighlightCandidate {
                card_id: Some("EX1_259"),
                side: Some("me"),
                zone: Some(HighlightTargetZone::Board),
                ..HighlightCandidate::default()
            },
            &set.highlights,
        )
        .is_some());
        assert_eq!(
            deck_target_zone(Some("1"), None, None, false),
            Some(HighlightTargetZone::StartingDeck)
        );
        assert_eq!(
            deck_target_zone(None, Some("1"), None, false),
            Some(HighlightTargetZone::AddedDeck)
        );
        for known in ["top", "bottom"] {
            assert_eq!(
                deck_target_zone(None, None, Some(known), false),
                Some(HighlightTargetZone::Deck)
            );
        }
        assert_eq!(deck_target_zone(Some("1"), None, None, true), None);
        assert_eq!(deck_target_zone(None, None, None, false), None);
        assert_eq!(
            deck_target_zone(Some("0"), None, Some("unknown"), false),
            None
        );
    }

    #[test]
    fn added_deck_target_matches_only_the_local_added_row() {
        use hm_contract::types::MatchSide;
        use HighlightTargetZone::{AddedDeck, Deck, Hand, StartingDeck};

        let mut target = HighlightTargetVM {
            card_id: "CORE_EX1_066".into(),
            side: MatchSide::Me,
            zone: AddedDeck,
            ..Default::default()
        };
        let mut candidate = HighlightCandidate {
            card_id: Some("CORE_EX1_066"),
            side: Some("me"),
            ..Default::default()
        };
        for zone in [AddedDeck, Deck, Hand, StartingDeck] {
            candidate.zone = Some(zone);
            assert_eq!(
                matching_highlight(&candidate, std::slice::from_ref(&target)).is_some(),
                zone == AddedDeck
            );
        }
        candidate.zone = Some(AddedDeck);
        candidate.side = Some("opp");
        assert!(matching_highlight(&candidate, std::slice::from_ref(&target)).is_none());
        candidate.side = Some("me");
        target.zone = Deck;
        assert!(matching_highlight(&candidate, &[target]).is_some());
    }

    fn hover_item(id: &str, rev: u64) -> MemoryHover {
        MemoryHover {
            cards_revision: rev,
            card_id: id.to_owned(),
            context: None,
            anchor: None,
        }
    }

    /// UI-01：悬停快速切换或 `invalidate_live` 期间只允许单飞 IPC，结束时合并补发 1 次。
    #[test]
    fn hover_fetch_is_single_flight_and_coalesces_changes() {
        let mut st = HoverState::default();
        let a = hover_item("A", 1);
        let b = hover_item("B", 1);
        let c = hover_item("C", 1);

        assert!(st.set_hover(Some(a.clone())));
        let gen_a = st.begin_fetch(&a, 100.0).expect("first fetch starts");
        assert!(st.mem_pending);

        // 在途期间反复切卡或触发 live 失效，不能并发启动新 IPC
        assert!(st.set_hover(Some(b.clone())));
        assert!(st.begin_fetch(&b, 110.0).is_none());
        st.invalidate_live();
        assert!(st.set_hover(Some(c.clone())));
        assert!(st.begin_fetch(&c, 120.0).is_none());

        // 旧请求返回：不应用旧结果，且要求补发 1 次取最新悬停 C
        assert_eq!(st.finish_fetch(gen_a, &a, true, 150.0), (false, true));
        assert!(!st.mem_pending);
        let gen_c = st
            .begin_fetch(&c, 150.0)
            .expect("coalesced followup starts");
        assert_eq!(st.finish_fetch(gen_c, &c, true, 180.0), (true, false));
    }

    /// UI-02：详情 IPC 返回 `None` 后进入 1s → 2s → … → 30s 指数退避，换卡或卡库版本变化立即清退避。
    #[test]
    fn hover_fetch_failure_uses_exponential_backoff_and_clears_on_change() {
        let mut st = HoverState::default();
        let a1 = hover_item("A", 1);
        let a2 = hover_item("A", 2);

        st.set_hover(Some(a1.clone()));
        let g1 = st.begin_fetch(&a1, 1_000.0).expect("try 1");
        assert_eq!(st.finish_fetch(g1, &a1, false, 1_000.0), (false, false));
        // 1s 内不重试（即使 live invalidate）
        st.invalidate_live();
        assert!(st.begin_fetch(&a1, 1_999.0).is_none());

        // 1s 后重试并再次失败 → 退避翻倍到 2s
        let g2 = st.begin_fetch(&a1, 2_000.0).expect("try 2");
        assert_eq!(st.finish_fetch(g2, &a1, false, 2_000.0), (false, false));
        assert!(st.begin_fetch(&a1, 3_999.0).is_none());
        let g3 = st.begin_fetch(&a1, 4_000.0).expect("try 3");
        assert_eq!(st.finish_fetch(g3, &a1, false, 4_000.0), (false, false));
        // 第 3 次失败后退避 4s
        assert!(st.begin_fetch(&a1, 7_999.0).is_none());

        // cards_revision 变化立刻清除负缓存，允许立即请求
        assert!(st.set_hover(Some(a2.clone())));
        let g4 = st
            .begin_fetch(&a2, 4_050.0)
            .expect("revision change clears backoff");
        assert_eq!(st.finish_fetch(g4, &a2, true, 4_100.0), (true, false));
    }

    /// RV-11：在途失败叠加 live 失效仍须记退避，且无关重绘调用 begin_fetch 不得误置 mem_dirty。
    #[test]
    fn hover_fetch_backoff_survives_in_flight_invalidation_and_unrelated_repaints_stay_clean() {
        let mut st = HoverState::default();
        let a = hover_item("A", 1);

        st.set_hover(Some(a.clone()));
        let g1 = st.begin_fetch(&a, 1_000.0).expect("try 1");
        // 同目标无关重绘不应误置 dirty，成功返回后无需多余补发
        assert!(st.begin_fetch(&a, 1_010.0).is_none());
        assert_eq!(st.finish_fetch(g1, &a, true, 1_050.0), (true, false));

        // 失效后重新拉取，期间再叠加一次 invalidate_live 且在途失败 → 必须进入 1s 退避且不立刻补发
        st.invalidate_live();
        let g2 = st.begin_fetch(&a, 2_000.0).expect("try 2");
        st.invalidate_live();
        assert_eq!(st.finish_fetch(g2, &a, false, 2_100.0), (false, false));
        assert!(st.begin_fetch(&a, 3_099.0).is_none());
        assert!(st.begin_fetch(&a, 3_100.0).is_some());
    }

    /// D63-HIGHLIGHT-ZONES / A10-W-32：留牌舞台按卡号匹配带 entity_id 的手牌目标；无上下文悬停按卡号标来源。
    #[test]
    fn mulligan_hand_fallback_and_contextless_source_match() {
        use hm_contract::types::{HighlightTargetVM, HighlightVM};
        let target = HighlightTargetVM {
            side: MatchSide::Me,
            card_id: "EX1_572".into(),
            zone: HighlightTargetZone::Hand,
            entity_id: Some(20),
            ..HighlightTargetVM::default()
        };
        assert!(matching_highlight(
            &HighlightCandidate {
                card_id: Some("EX1_572"),
                side: Some("me"),
                zone: Some(HighlightTargetZone::Hand),
                hand_position: Some(1),
                mulligan_hand: true,
                ..HighlightCandidate::default()
            },
            std::slice::from_ref(&target),
        )
        .is_some());
        assert!(matching_highlight(
            &HighlightCandidate {
                card_id: Some("EX1_572"),
                side: Some("me"),
                zone: Some(HighlightTargetZone::Hand),
                hand_position: Some(1),
                ..HighlightCandidate::default()
            },
            std::slice::from_ref(&target),
        )
        .is_none());

        let det = CardDetailVM {
            query_side: Some(MatchSide::Me),
            highlight: Some(HighlightVM::default()),
            ..CardDetailVM::default()
        };
        let keys = synergy_keys("CAP_107t", &det);
        assert_eq!(
            source_identity(&hover_item("CAP_107t", 1), &keys),
            SourceMatch::AnyCard
        );
        let with_ctx = MemoryHover {
            context: Some(CardQueryContext {
                side: MatchSide::Me,
                entity_id: Some(42),
                match_started_at: 1,
            }),
            ..hover_item("CAP_107t", 1)
        };
        assert_eq!(
            source_identity(&with_ctx, &keys),
            SourceMatch::Entity("me", 42)
        );
    }

    #[test]
    fn explicit_highlight_prevents_unscoped_drawpool_leak_into_dynamic_keys() {
        use hm_contract::types::{
            CardLiteVM, DynamicRelatedBranchVM, DynamicRelatedVM, HighlightTargetVM, HighlightVM,
        };
        let card = |id: &str| CardLiteVM {
            card_id: id.into(),
            name: id.into(),
            cost: 1,
            ..CardLiteVM::default()
        };
        let det = CardDetailVM {
            query_side: Some(MatchSide::Me),
            suppress_drawpool_synergy: true,
            highlight: Some(HighlightVM {
                scoped_only: false,
                targets: vec![
                    HighlightTargetVM {
                        side: MatchSide::Me,
                        card_id: "SPELL_OK".into(),
                        zone: HighlightTargetZone::Deck,
                        secondary: false,
                        ..HighlightTargetVM::default()
                    },
                    HighlightTargetVM {
                        side: MatchSide::Me,
                        card_id: "BRANCH_SEC".into(),
                        zone: HighlightTargetZone::Deck,
                        secondary: true,
                        ..HighlightTargetVM::default()
                    },
                ],
                ..HighlightVM::default()
            }),
            dynamic: Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Drawpool,
                cards: vec![card("SPELL_OK"), card("EXCLUDED_MINION")],
                branches: Some(vec![DynamicRelatedBranchVM {
                    label: "pop.related".into(),
                    cards: vec![card("BRANCH_SEC")],
                    ..DynamicRelatedBranchVM::default()
                }]),
                ..DynamicRelatedVM::default()
            }),
            ..CardDetailVM::default()
        };
        let keys = synergy_keys("TUTOR_SRC", &det);
        assert!(
            !keys.dynamic.contains("EXCLUDED_MINION"),
            "带显式高亮规则时 Drawpool 绝不得灌入无区域限定的 keys.dynamic 误亮被排除随从"
        );
        assert!(
            !keys.dynamic.contains("BRANCH_SEC"),
            "多分支次要高亮不得被 Drawpool 提升为主亮"
        );
        assert_eq!(keys.highlights.len(), 1);
        assert_eq!(keys.highlights[0].card_id, "SPELL_OK");
        assert_eq!(keys.secondary_highlights.len(), 1);
        assert_eq!(keys.secondary_highlights[0].card_id, "BRANCH_SEC");
    }

    #[test]
    fn zero_match_explicit_forward_rule_still_suppresses_drawpool_and_pure_drawpool_keeps_synergy_under_reverse_hand(
    ) {
        use hm_contract::types::{CardLiteVM, DynamicRelatedVM, HighlightTargetVM, HighlightVM};
        let card = |id: &str| CardLiteVM {
            card_id: id.into(),
            name: id.into(),
            cost: 2,
            ..CardLiteVM::default()
        };
        // A: BE_270 牌库 0 命中（highlight == None），但后端置 suppress_drawpool_synergy = true，绝不把排除随从灌进 keys.dynamic
        let be270_zero = CardDetailVM {
            query_side: Some(MatchSide::Me),
            highlight: None,
            suppress_drawpool_synergy: true,
            dynamic: Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Drawpool,
                cards: vec![card("CS2_182")],
                ..DynamicRelatedVM::default()
            }),
            ..CardDetailVM::default()
        };
        let keys_zero = synergy_keys("BE_270", &be270_zero);
        assert!(
            !keys_zero.dynamic.contains("CS2_182"),
            "0 命中显式正向规则绝不得把 Drawpool 排除随从灌入无区域 keys.dynamic"
        );

        // B: 纯 drawPool 抽牌器（无 highlights.json 正向规则，suppress_drawpool_synergy == false），
        // 即便命中 reverseHand 使 highlight == Some(...)，仍保留自身 Drawpool 协同高亮。
        let pure_tutor = CardDetailVM {
            query_side: Some(MatchSide::Me),
            suppress_drawpool_synergy: false,
            highlight: Some(HighlightVM {
                scoped_only: false,
                targets: vec![HighlightTargetVM {
                    side: MatchSide::Me,
                    card_id: "REVERSE_HAND_CARD".into(),
                    zone: HighlightTargetZone::Hand,
                    ..HighlightTargetVM::default()
                }],
                ..HighlightVM::default()
            }),
            dynamic: Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Drawpool,
                cards: vec![card("TUTOR_TARGET_1"), card("TUTOR_TARGET_2")],
                ..DynamicRelatedVM::default()
            }),
            ..CardDetailVM::default()
        };
        let keys_tutor = synergy_keys("BE_208", &pure_tutor);
        assert!(
            keys_tutor.dynamic.contains("TUTOR_TARGET_1")
                && keys_tutor.dynamic.contains("TUTOR_TARGET_2"),
            "纯 drawPool 抽牌器叠加 reverseHand 仍必须高亮全部目标牌：{:?}",
            keys_tutor.dynamic
        );
        assert_eq!(keys_tutor.highlights.len(), 1);
        assert_eq!(keys_tutor.highlights[0].card_id, "REVERSE_HAND_CARD");
    }

    #[test]
    fn mixed_assembled_dynamic_parts_gate_drawpool_synergy_per_part() {
        use hm_contract::types::{CardDynamicPartVM, CardLiteVM, DynamicRelatedVM};
        let card = |id: &str| CardLiteVM {
            card_id: id.into(),
            name: id.into(),
            cost: 2,
            ..CardLiteVM::default()
        };
        // 混合拼装牌：半边 1（如 BE_270）有显式高亮规则 -> suppress_drawpool_synergy=true；
        // 半边 2（如 BT_014）为纯 drawPool 抽牌器 -> suppress_drawpool_synergy=false。
        // 即使顶层 det.suppress_drawpool_synergy = true，也只能抑制半边 1，绝不得抹掉半边 2 的 Drawpool 协同高亮。
        let det = CardDetailVM {
            query_side: Some(MatchSide::Me),
            suppress_drawpool_synergy: true,
            dynamic_parts: Some(vec![
                CardDynamicPartVM {
                    source: card("BE_270"),
                    half: 1,
                    label: ["First".into(), "上半".into()],
                    suppress_drawpool_synergy: true,
                    dynamic: DynamicRelatedVM {
                        kind: DynamicRelatedKind::Drawpool,
                        cards: vec![card("EXCLUDED_MINION")],
                        ..DynamicRelatedVM::default()
                    },
                },
                CardDynamicPartVM {
                    source: card("BT_014"),
                    half: 2,
                    label: ["Second".into(), "下半".into()],
                    suppress_drawpool_synergy: false,
                    dynamic: DynamicRelatedVM {
                        kind: DynamicRelatedKind::Drawpool,
                        cards: vec![card("TUTOR_SPELL")],
                        ..DynamicRelatedVM::default()
                    },
                },
            ]),
            ..CardDetailVM::default()
        };
        let keys = synergy_keys("ASSEMBLED_CARRIER", &det);
        assert!(
            !keys.dynamic.contains("EXCLUDED_MINION"),
            "半边 1 标记 suppress_drawpool_synergy=true 时其 Drawpool 排除牌不得灌入 keys.dynamic"
        );
        assert!(
            keys.dynamic.contains("TUTOR_SPELL"),
            "半边 2 为纯 drawPool（suppress_drawpool_synergy=false）时必须保留协同高亮：{:?}",
            keys.dynamic
        );
    }

    #[test]
    fn mem_opp_hover_never_blocks_memory_repaint_and_promotes_cleanly_to_ui() {
        let mut st = HoverState::default();
        let opp_known = hover_item("CS2_029", 1);
        let make_keys = || SynergyKeys {
            dynamic: ["TARGET_A".to_owned()].into_iter().collect(),
            ..SynergyKeys::default()
        };

        // R16-D25-01：局内内存悬停对手已知手牌不得写入 ui_hover，绝不能阻塞 repaint() 轮询离开事件。
        assert!(!st.set_mem_opp_hover(Some((opp_known.clone(), make_keys()))));
        assert!(
            !st.blocks_memory_repaint(),
            "mem_opp_hover 绝不得阻塞 repaint() 轮询 mem_hover_opp_hand / mem_hover_card"
        );
        assert!(st.ui_hover.is_none());
        assert!(st.mem_opp_hover.is_some());

        // 鼠标离开对手手牌：清空 mem_opp_hover 后无任何残留阻塞。
        assert!(st.set_mem_opp_hover(None));
        assert!(!st.blocks_memory_repaint());
        assert!(st.mem_opp_hover.is_none());

        // 若从局内悬停无缝滑入同实体的 .ohm-chip：平滑交接给 ui_hover，离开 UI 后解除阻塞。
        let _ = st.set_mem_opp_hover(Some((opp_known, make_keys())));
        assert!(st.promote_mem_opp_to_ui());
        assert!(st.blocks_memory_repaint());
        assert!(st.mem_opp_hover.is_none());
        assert!(st.set_ui_hover(None));
        assert!(!st.blocks_memory_repaint());
    }

    #[test]
    fn scoped_only_assembled_half1_still_preserves_unsuppressed_half2_drawpool_and_affected() {
        use hm_contract::types::{
            CardDynamicPartVM, CardLiteVM, DynamicRelatedVM, HighlightTargetVM, HighlightVM,
        };
        let card = |id: &str| CardLiteVM {
            card_id: id.into(),
            name: id.into(),
            cost: 2,
            ..CardLiteVM::default()
        };
        // R16-D2-01：前半段为 scoped_only（如 FIR_955 / EDR_457）而活跃后半段为纯 Drawpool（BT_014）或 Affected 时，
        // synergy_key_set 跳过静态 related/parents 与顶层 dynamic，但仍保留未抑制的 dynamic_parts 协同高亮。
        let det = CardDetailVM {
            query_side: Some(MatchSide::Me),
            related: vec![card("STATIC_RELATED")],
            parents: vec![card("STATIC_PARENT")],
            highlight: Some(HighlightVM {
                scoped_only: true,
                targets: vec![HighlightTargetVM {
                    side: MatchSide::Me,
                    card_id: "DRAGON_IN_HAND".into(),
                    zone: HighlightTargetZone::Hand,
                    ..HighlightTargetVM::default()
                }],
                ..HighlightVM::default()
            }),
            dynamic: Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Affected,
                cards: vec![card("TOP_LEVEL_SKIPPED")],
                ..DynamicRelatedVM::default()
            }),
            dynamic_parts: Some(vec![
                CardDynamicPartVM {
                    source: card("BT_014"),
                    half: 2,
                    label: ["Second".into(), "下半".into()],
                    suppress_drawpool_synergy: false,
                    dynamic: DynamicRelatedVM {
                        kind: DynamicRelatedKind::Drawpool,
                        cards: vec![card("DECK_SPELL_HIT")],
                        ..DynamicRelatedVM::default()
                    },
                },
                CardDynamicPartVM {
                    source: card("BE_008"),
                    half: 2,
                    label: ["Second".into(), "下半".into()],
                    suppress_drawpool_synergy: false,
                    dynamic: DynamicRelatedVM {
                        kind: DynamicRelatedKind::Affected,
                        cards: vec![card("AFFECTED_MINION_HIT")],
                        ..DynamicRelatedVM::default()
                    },
                },
                CardDynamicPartVM {
                    source: card("TIME_037"),
                    half: 2,
                    label: ["Second".into(), "下半".into()],
                    suppress_drawpool_synergy: true,
                    dynamic: DynamicRelatedVM {
                        kind: DynamicRelatedKind::Affected,
                        cards: vec![card("SUPPRESSED_TIME_037_HAND_MINION")],
                        ..DynamicRelatedVM::default()
                    },
                },
                CardDynamicPartVM {
                    source: card("BE_270"),
                    half: 1,
                    label: ["First".into(), "上半".into()],
                    suppress_drawpool_synergy: true,
                    dynamic: DynamicRelatedVM {
                        kind: DynamicRelatedKind::Drawpool,
                        cards: vec![card("SUPPRESSED_DRAWPOOL")],
                        ..DynamicRelatedVM::default()
                    },
                },
                CardDynamicPartVM {
                    source: card("GEN_HALF"),
                    half: 2,
                    label: ["Second".into(), "下半".into()],
                    suppress_drawpool_synergy: false,
                    dynamic: DynamicRelatedVM {
                        kind: DynamicRelatedKind::Genpool,
                        cards: vec![card("GENPOOL_NEVER_SYNERGY")],
                        ..DynamicRelatedVM::default()
                    },
                },
            ]),
            ..CardDetailVM::default()
        };
        let keys = synergy_keys("FIR_955", &det);
        assert!(keys.dynamic.contains("DECK_SPELL_HIT"));
        assert!(keys.dynamic.contains("AFFECTED_MINION_HIT"));
        assert!(
            !keys.dynamic.contains("SUPPRESSED_TIME_037_HAND_MINION"),
            "TIME_037/FIR_952 标记 suppress_drawpool_synergy=true 时其 Affected 不得绕过 scoped_only/beforePlay 透出手牌随从"
        );
        assert!(!keys.dynamic.contains("STATIC_RELATED"));
        assert!(!keys.dynamic.contains("STATIC_PARENT"));
        assert!(!keys.dynamic.contains("TOP_LEVEL_SKIPPED"));
        assert!(!keys.dynamic.contains("SUPPRESSED_DRAWPOOL"));
        assert!(!keys.dynamic.contains("GENPOOL_NEVER_SYNERGY"));
        assert_eq!(keys.highlights.len(), 1);
        assert_eq!(keys.highlights[0].card_id, "DRAGON_IN_HAND");
    }

    #[test]
    fn time_037_in_play_suppressed_affected_part_never_lights_hand_minions() {
        use hm_contract::types::{CardDynamicPartVM, CardLiteVM, DynamicRelatedVM, HighlightVM};
        let card = |id: &str| CardLiteVM {
            card_id: id.into(),
            name: id.into(),
            cost: 3,
            ..CardLiteVM::default()
        };
        // TIME_037 落场后 beforePlay 高亮不再命中（highlight.targets 为空且 scoped_only = true），
        // 其半段 2 的 Affected 手牌随从池带 suppress_drawpool_synergy = true，绝不能把所有手牌随从误亮。
        let det = CardDetailVM {
            query_side: Some(MatchSide::Me),
            suppress_drawpool_synergy: true,
            highlight: Some(HighlightVM {
                scoped_only: true,
                targets: Vec::new(),
                ..HighlightVM::default()
            }),
            dynamic_parts: Some(vec![CardDynamicPartVM {
                source: card("TIME_037"),
                half: 2,
                label: ["Second".into(), "下半".into()],
                suppress_drawpool_synergy: true,
                dynamic: DynamicRelatedVM {
                    kind: DynamicRelatedKind::Affected,
                    cards: vec![card("HAND_MINION_IN_PLAY")],
                    ..DynamicRelatedVM::default()
                },
            }]),
            ..CardDetailVM::default()
        };
        let keys = synergy_keys("TIME_037", &det);
        assert!(
            keys.dynamic.is_empty() && keys.highlights.is_empty(),
            "TIME_037 落场后不得透亮手牌随从：{:?}",
            keys.dynamic
        );
    }
}
