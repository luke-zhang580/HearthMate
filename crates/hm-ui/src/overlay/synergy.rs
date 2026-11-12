//! 记牌器的联动描边，由炉石客户端内悬停的牌驱动。

use std::cell::RefCell;
use std::collections::HashSet;

use hm_contract::card_id::strip_set_prefix;
use hm_contract::types::{CardDetailVM, CardQueryContext, HighlightTargetZone, PossibleCardVM};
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

/// 悬停协同键集合：来源卡 + 衍生物 + 母卡 + 动态关联（含全部分支）+ 锚点的候选池，全部剥前缀。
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

/// 原有跨面板联动与精确区域高亮分别缓存。
#[derive(Default)]
struct SynergyKeys {
    dynamic: HashSet<String>,
    highlights: HashSet<(String, HighlightTargetZone)>,
    secondary_highlights: HashSet<(String, HighlightTargetZone)>,
}

fn synergy_keys(card_id: &str, det: &CardDetailVM, pool: &[PossibleCardVM]) -> SynergyKeys {
    let (secondary, primary): (Vec<_>, Vec<_>) = det
        .highlight
        .iter()
        .filter(|_| det.query_side == Some(hm_contract::types::MatchSide::Me))
        .flat_map(|h| &h.targets)
        .filter(|target| !target.card_id.is_empty())
        .partition(|target| target.secondary);
    let keys = |targets: Vec<&hm_contract::types::HighlightTargetVM>| {
        targets
            .into_iter()
            .map(|target| (target.card_id.clone(), target.zone))
            .collect()
    };
    SynergyKeys {
        dynamic: synergy_key_set(card_id, det, pool),
        highlights: keys(primary),
        secondary_highlights: keys(secondary),
    }
}

/// 匹配仍在牌库的原始牌、洗入牌和已知顶底牌。已抽空的原始牌行只供回看。
fn deck_target_zone(
    main: Option<&str>,
    gained: Option<&str>,
    known: Option<&str>,
    depleted: bool,
) -> Option<HighlightTargetZone> {
    ((main == Some("1") && !depleted)
        || gained == Some("1")
        || matches!(known, Some("top" | "bottom")))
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

/// 某个 `[data-card-id]` 元素该不该带 `.synergy`：自身键在集合里（来源自身只在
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

fn row_pool(ctx: OverlayCtx, anchor: &Element) -> Option<Vec<PossibleCardVM>> {
    if anchor.get_attribute("data-possible-pool").as_deref() != Some("1") {
        return None;
    }
    let entity_id = anchor.get_attribute("data-entity-id");
    let card_id = anchor.get_attribute("data-card-id");
    let pool = ctx
        .state
        .try_with_untracked(|s| {
            let s = s.as_ref()?;
            super::opp::anchor_pool(&s.opp, entity_id.as_deref(), card_id.as_deref())
                .map(<[PossibleCardVM]>::to_vec)
        })
        .flatten();
    Some(pool.unwrap_or_default())
}

/// 按键集合给全文档 `[data-card-id]` 标记联动描边。`toggle` 写同值不产生 DOM 变更，
/// 所以每帧重涂只改真变了的行。
fn apply_synergy_keys(ctx: OverlayCtx, hover_card_id: &str, keys: &SynergyKeys) {
    let Some(list) = document().and_then(|d| d.query_selector_all("[data-card-id]").ok()) else {
        return;
    };
    let hover_key = strip_set_prefix(hover_card_id);
    for i in 0..list.length() {
        let Some(el) = list.item(i).and_then(|n| n.dyn_into::<Element>().ok()) else {
            continue;
        };
        let card_id = el.get_attribute("data-card-id");
        let src = card_id
            .as_deref()
            .is_some_and(|id| !id.is_empty() && strip_set_prefix(id) == hover_key);
        let dynamic_linked = synergy_linked(
            card_id.as_deref(),
            &row_pool(ctx, &el).unwrap_or_default(),
            hover_key,
            &keys.dynamic,
            true,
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
                el.class_list().contains("depleted"),
            )
        };
        let primary = dynamic_linked
            || highlight_linked(card_id.as_deref(), side.as_deref(), zone, &keys.highlights);
        let secondary = !primary
            && !src
            && highlight_linked(
                card_id.as_deref(),
                side.as_deref(),
                zone,
                &keys.secondary_highlights,
            );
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
        }
    }
}

/// 本窗口的内存悬停高亮缓存。
#[derive(Default)]
struct HoverState {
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
            })
        })
        .flatten()
}

/// 同一张牌按缓存键重涂；换了牌先摘旧高亮、
/// 取详情后再涂（游戏里悬停的那张自己也亮，`include_self`）。
pub(super) fn repaint(ctx: OverlayCtx) {
    let hover = mem_hover_card(ctx);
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
    }
    let Some(hover) = hover else { return };
    let id = &hover.card_id;
    let cached = HOVER.with_borrow(|z| z.mem_keys.is_some());
    if cached {
        HOVER.with_borrow(|z| {
            if let Some(keys) = &z.mem_keys {
                apply_synergy_keys(ctx, id, keys);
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
        let det = fetch_details(hover.card_id.clone(), 0, hover.context.clone()).await;
        let current = HOVER.with_borrow_mut(|z| {
            if z.mem_generation != generation {
                return false;
            }
            z.mem_pending = false;
            true
        });
        if !current || mem_hover_card(ctx).as_ref() != Some(&hover) {
            return;
        }
        match det {
            Some(det) => {
                let keys = synergy_keys(&hover.card_id, &det, &[]);
                apply_synergy_keys(ctx, &hover.card_id, &keys);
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
                    secondary: false,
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
                        secondary: false,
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
                deck_target_zone(main, gained, known, false),
                Some(HighlightTargetZone::Deck)
            );
        }
        assert_eq!(deck_target_zone(Some("1"), None, None, true), None);
        assert_eq!(deck_target_zone(None, None, None, false), None);
        assert_eq!(
            deck_target_zone(Some("0"), None, Some("other"), false),
            None
        );
    }
}
