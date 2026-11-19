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
use crate::components::card_details::fetch_details;

/// 协同高亮 class。
const SYNERGY: &str = "synergy";
const SYNERGY_SRC: &str = "synergy-src";
const SYNERGY_SECONDARY: &str = "synergy-secondary";
const SYNERGY_ANY_SEL: &str = ".synergy, .synergy-src, .synergy-secondary";

/* ───────────────────────── 协同高亮 ───────────────────────── */

/// 候选池里的卡牌 id（空串不算）。
fn pool_ids(pool: &[PossibleCardVM]) -> impl Iterator<Item = &str> {
    pool.iter()
        .map(|c| c.card_id.as_str())
        .filter(|id| !id.is_empty())
}

/// 衍生物、母卡和非生成关联的卡号键。悬停来源由实体单独匹配。
fn synergy_key_set(card_id: &str, det: &CardDetailVM) -> HashSet<String> {
    if det.highlight.as_ref().is_some_and(|highlight| highlight.scoped_only) {
        return HashSet::new();
    }
    let dynamic = det
        .dynamic
        .iter()
        .filter(|_| det.dynamic_parts.is_none())
        .chain(det.dynamic_parts.iter().flatten().map(|p| &p.dynamic))
        .filter(|d| d.kind != DynamicRelatedKind::Genpool);
    det.related
        .iter()
        .map(|c| c.card_id.as_str())
        .chain(det.parents.iter().map(|c| c.card_id.as_str()))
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
    let Some(side) = det.query_side else { return Vec::new() };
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
        targets.extend(cards.iter().filter(|card| !card.card_id.is_empty()).map(|card| {
            HighlightTargetVM {
                card_id: card.card_id.clone(),
                zone,
                side: target_side,
                secondary: zone != HighlightTargetZone::Graveyard,
                ..HighlightTargetVM::default()
            }
        }));
    };
    for pool in det.dynamic.iter()
        .filter(|_| det.dynamic_parts.is_none())
        .chain(det.dynamic_parts.iter().flatten().map(|part| &part.dynamic))
        .filter(|pool| pool.kind == DynamicRelatedKind::Genpool)
    {
        if let Some(branches) = pool.branches.as_ref().filter(|branches| !branches.is_empty()) {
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

fn synergy_keys(card_id: &str, det: &CardDetailVM) -> SynergyKeys {
    let generated = generation_pool_targets(det);
    let (secondary, primary): (Vec<_>, Vec<_>) = det
        .highlight
        .iter()
        .filter(|_| det.query_side.is_some())
        .flat_map(|h| &h.targets)
        .chain(&generated)
        .filter(|target| !target.card_id.is_empty() || (target.zone == HighlightTargetZone::Hand && target.entity_id.is_some()))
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
    (gained == Some("1") || matches!(known, Some("top" | "bottom" | "other")))
        .then_some(HighlightTargetZone::Deck)
}

fn matching_highlight<'a>(
    card_id: Option<&str>,
    side: Option<&str>,
    zone: Option<HighlightTargetZone>,
    hand_position: Option<i64>,
    entity_id: Option<i64>,
    known_deck: bool,
    keys: &'a [HighlightTargetVM],
) -> Option<&'a HighlightTargetVM> {
    let zone = zone?;
    keys.iter().find(|target| {
        (if target.card_id.is_empty() {
            zone == HighlightTargetZone::Hand && target.entity_id.is_some()
        } else {
            Some(target.card_id.as_str()) == card_id
        })
            && (target.zone == zone || (target.zone == HighlightTargetZone::Deck && zone == HighlightTargetZone::StartingDeck))
            && side == Some(side_attr(target.side))
            && (!target.known_deck_only || known_deck)
            && (target.hand_position.is_none() || target.hand_position == hand_position)
            && (target.entity_id.is_none() || target.entity_id == entity_id)
    })
}

fn source_identity(hover: &MemoryHover, keys: &SynergyKeys) -> Option<(&'static str, i64)> {
    let query = hover.context.as_ref()?;
    if keys.excludes_source || keys.query_side != Some(query.side) {
        return None;
    }
    Some((side_attr(query.side), query.entity_id?))
}

fn pool_contains(pool: &[PossibleCardVM], hover_key: &str) -> bool {
    pool_ids(pool).any(|id| strip_set_prefix(id) == hover_key)
}

/// 按当前来源实体与候选键标记联动描边。`toggle` 写同值不产生 DOM 变更，
/// 所以每帧重涂只改真变了的行。
fn apply_synergy_keys(ctx: OverlayCtx, hover: &MemoryHover, keys: &SynergyKeys) {
    let Some(list) = document().and_then(|d| {
        d.query_selector_all("[data-card-id], [data-possible-pool='1'], [data-opp-hand='1'][data-entity-id]")
            .ok()
    }) else {
        return;
    };
    let hover_key = strip_set_prefix(&hover.card_id);
    let source = source_identity(hover, keys);
    for i in 0..list.length() {
        let Some(el) = list.item(i).and_then(|n| n.dyn_into::<Element>().ok()) else {
            continue;
        };
        let anchor_id = el.get_attribute("data-card-id");
        let raw_entity = el.get_attribute("data-entity-id");
        let entity = raw_entity.as_deref().and_then(|id| id.parse::<i64>().ok());
        let opp_hand = el.has_attribute("data-opp-hand");
        let has_pool = el.get_attribute("data-possible-pool").as_deref() == Some("1");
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
        // An anonymous row can carry its creator's artwork as a tooltip anchor.
        let card_id = if opp_hand { opponent_card } else { anchor_id };
        let card_key = card_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .map(strip_set_prefix);
        let side = el
            .closest("[data-card-side]")
            .ok()
            .flatten()
            .and_then(|owner| owner.get_attribute("data-card-side"));
        let src = card_key == Some(hover_key)
            && source
                .is_some_and(|(owner, id)| side.as_deref() == Some(owner) && entity == Some(id));
        let dynamic_linked = card_key.is_some_and(|key| keys.dynamic.contains(key));
        let deck_known = el.get_attribute("data-deck-known");
        let row_zone = el.get_attribute("data-card-zone");
        let zone = if row_zone.as_deref() == Some("graveyard") {
            Some(HighlightTargetZone::Graveyard)
        } else if row_zone.as_deref() == Some("board") || el.closest(".play-order-block").ok().flatten().is_some() {
            Some(HighlightTargetZone::Board)
        } else if row_zone.as_deref() == Some("hand") || opp_hand {
            Some(HighlightTargetZone::Hand)
        } else if side.as_deref() == Some("opp") && deck_known.as_deref() == Some("opp") {
            Some(HighlightTargetZone::Deck)
        } else if side.as_deref() == Some("opp") && row_zone.as_deref() == Some("deck") && el.has_attribute("data-opp-deck") {
            Some(HighlightTargetZone::StartingDeck)
        } else {
            deck_target_zone(
                el.get_attribute("data-deck-main").as_deref(),
                el.get_attribute("data-deck-gained").as_deref(),
                deck_known.as_deref(),
                el.class_list().contains("depleted"),
            )
        };
        let hand_position = el
            .get_attribute("data-hand-position")
            .and_then(|pos| pos.parse().ok())
            .or(opponent_pos);
        let primary_hit = matching_highlight(card_id.as_deref(), side.as_deref(), zone,
            hand_position, entity, deck_known.is_some(), &keys.highlights);
        let primary = dynamic_linked || primary_hit.is_some();
        let secondary_hit = if primary || src { None } else {
            matching_highlight(card_id.as_deref(), side.as_deref(), zone, hand_position,
                entity, deck_known.is_some(), &keys.secondary_highlights)
        };
        let secondary = !primary && !src && (pool_match || secondary_hit.is_some());
        let school = primary_hit.or(secondary_hit).and_then(|hit| hit.spell_school.as_deref());
        if let Some(school) = school {
            if el.get_attribute("data-synergy-school").as_deref() != Some(school) {
                let _ = el.set_attribute("data-synergy-school", school);
            }
        } else if el.has_attribute("data-synergy-school") {
            let _ = el.remove_attribute("data-synergy-school");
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
            let _ = el.remove_attribute("data-synergy-school");
        }
    }
}

/// 本窗口的内存悬停高亮缓存。
#[derive(Default)]
struct HoverState {
    effect_row: Option<MemoryHover>,
    /// 内存读卡悬停：当前卡与键集合
    mem_hover: Option<MemoryHover>,
    mem_keys: Option<SynergyKeys>,
    /// 正在取详情的那张（同一张不重复发 IPC）
    mem_pending: bool,
    /// 内容来源失效后，旧的同卡请求也不能恢复缓存。
    mem_generation: u64,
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

fn active_hover_card(ctx: OverlayCtx) -> Option<MemoryHover> {
    let effect = HOVER.with_borrow(|state| state.effect_row.clone());
    if let Some(mut hover) = effect {
        let live_revision = ctx.state.with_untracked(|state| {
            let state = state.as_ref()?;
            let query = hover.context.as_ref()?;
            if state.game.match_started_at != Some(query.match_started_at) {
                return None;
            }
            let effects = state.effects.as_ref()?;
            let rows = match query.side {
                MatchSide::Me => &effects.mine,
                MatchSide::Opp => &effects.opp,
            };
            rows.iter().any(|row| row.entity_id == query.entity_id && row.card_id == hover.card_id)
                .then_some(state.cards_db.revision)
        });
        if let Some(revision) = live_revision {
            hover.cards_revision = revision;
            return Some(hover);
        }
        HOVER.with_borrow_mut(|state| state.effect_row = None);
    }
    mem_hover_card(ctx)
}

pub(super) fn hover_effect_row(ctx: OverlayCtx, node: Option<&Element>) {
    let effect = node.and_then(|node| {
        let row = node.closest(".effects-block [data-card-id][data-entity-id]").ok()??;
        let side = match row.closest("[data-card-side]").ok()??.get_attribute("data-card-side")?.as_str() {
            "me" => MatchSide::Me,
            "opp" => MatchSide::Opp,
            _ => return None,
        };
        let rect = row.get_bounding_client_rect();
        let root = document()?.document_element()?;
        let (width, height) = (root.client_width(), root.client_height());
        if width <= 0 || height <= 0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return None;
        }
        Some(MemoryHover {
            cards_revision: 0,
            card_id: row.get_attribute("data-card-id")?,
            context: Some(CardQueryContext {
                side,
                entity_id: Some(row.get_attribute("data-entity-id")?.parse().ok()?),
                match_started_at: ctx.frame.game.with_untracked(|g| g.as_ref()?.match_started_at)?,
            }),
            anchor: Some([(rect.x() + rect.width() / 2.0) / f64::from(width),
                          (rect.y() + rect.height() / 2.0) / f64::from(height)]),
        })
    });
    let changed = HOVER.with_borrow_mut(|state| {
        if state.effect_row == effect { return false; }
        state.effect_row = effect;
        true
    });
    if changed {
        repaint(ctx);
    }
}

/// 同一张牌按缓存键重涂；换了牌先摘旧高亮、
/// 取详情后再涂，来源描边只匹配当前实体。
pub(super) fn repaint(ctx: OverlayCtx) {
    let hover = active_hover_card(ctx);
    let changed = HOVER.with_borrow_mut(|z| {
        if z.mem_hover == hover {
            return false;
        }
        z.mem_hover.clone_from(&hover);
        z.mem_keys = None;
        z.mem_pending = false;
        z.mem_generation += 1;
        true
    });
    if changed {
        clear_synergy();
        pool_tooltip::native(None, None);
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
    let in_flight = HOVER.with_borrow_mut(|z| std::mem::replace(&mut z.mem_pending, true));
    if in_flight {
        return;
    }
    let generation = HOVER.with_borrow(|z| z.mem_generation);
    leptos::task::spawn_local(async move {
        let det = fetch_details(hover.card_id.clone(), 0, hover.context.clone(), false).await;
        let current = HOVER.with_borrow_mut(|z| {
            if z.mem_generation != generation {
                return false;
            }
            z.mem_pending = false;
            true
        });
        if !current || active_hover_card(ctx).as_ref() != Some(&hover) {
            return;
        }
        match det {
            Some(det) => {
                let keys = synergy_keys(&hover.card_id, &det);
                apply_synergy_keys(ctx, &hover, &keys);
                pool_tooltip::native(Some(&det), hover.anchor);
                HOVER.with_borrow_mut(|z| z.mem_keys = Some(keys));
            }
            None => HOVER.with_borrow_mut(|z| z.mem_keys = None),
        }
    });
}

pub(super) fn invalidate_live_hover(ctx: OverlayCtx) {
    HOVER.with_borrow_mut(|state| {
        state.mem_keys = None;
        state.mem_pending = false;
        state.mem_generation += 1;
    });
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
        assert_eq!(source_identity(&hover, &keys), Some(("me", 27)));
        assert_eq!(source_identity(&hover, &SynergyKeys::default()), None);
        let excluded = SynergyKeys {
            excludes_source: true,
            ..keys
        };
        assert_eq!(source_identity(&hover, &excluded), None);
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
            None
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
        for source in [None, Some(PoolSource::Collectible), Some(PoolSource::OppClass)] {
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
            matching_highlight(Some("HISTORY"), Some(side), Some(zone), None, None, false, &set.highlights).is_some()
        };
        assert!(in_grave("me", graveyard));
        assert!(!in_grave("opp", graveyard));
        assert!(!in_grave("me", HighlightTargetZone::Hand));
        assert_eq!(set.secondary_highlights.len(), 3);
        let linked = |id, side, zone, known| {
            matching_highlight(Some(id), Some(side), Some(zone), None, None, known, &set.secondary_highlights).is_some()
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
        assert!(!matching_highlight(Some("EX1_002"), Some("opp"), None, None, None, false,
            &set.secondary_highlights).is_some());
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
            assert_eq!(
                matching_highlight(id, side, zone, None, None, false, &set.highlights).is_some(),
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
        let linked = |side, entity_id| matching_highlight(
            Some("ONY_001t"), Some(side), Some(HighlightTargetZone::Board),
            None, entity_id, false, &set.highlights,
        ).is_some();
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
                Some("EX1_259"),
                Some("me"),
                Some(zone),
                None,
                None,
                false,
                &set.highlights
            ).is_some());
        }
        assert!(!matching_highlight(
            Some("EX1_259"),
            Some("me"),
            Some(HighlightTargetZone::Board),
            None,
            None,
            false,
            &set.highlights
        ).is_some());
        assert_eq!(deck_target_zone(Some("1"), None, None, false), Some(HighlightTargetZone::StartingDeck));
        for (main, gained, known) in [
            (None, Some("1"), None),
            (None, None, Some("top")),
            (None, None, Some("bottom")),
            (None, None, Some("other")),
        ] {
            assert_eq!(
                deck_target_zone(main, gained, known, false),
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
}
