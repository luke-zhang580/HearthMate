//! `src/shared/cardMarkers.ts` + `src/main/cardMarkers.ts` 的机械翻译：
//! 对手手牌 / 衍生物上的机制标记与「可能牌池」裁剪。
//!
//! 与规格 §3 的 `hm-core::markers` 同名同位；`TRACKED_MECHANICS` 与
//! [`crate::types::TrackedMechanic`] 已在 P0-A 落地，这里只补纯函数。

use crate::card_id::strip_set_prefix;
use crate::cards_db::CardData;
use crate::collate::{compare_card_name, compare_key};
use crate::types::{PossibleCardVM, TrackedMechanic, TRACKED_MECHANICS};

/// TS `POSSIBLE_POOL_MAX`（`src/main/firestonePack.ts:18`）。
pub const POSSIBLE_POOL_MAX: usize = 16;

/// 机制名（大写）→ 标记。
fn tracked_of(name: &str) -> Option<TrackedMechanic> {
    let upper = name.to_uppercase();
    TRACKED_MECHANICS
        .into_iter()
        .find(|m| tracked_name(*m) == upper)
}

/// 标记 → 机制名（= TS 字面量）。
#[must_use]
pub fn tracked_name(m: TrackedMechanic) -> &'static str {
    use TrackedMechanic as M;
    match m {
        M::Taunt => "TAUNT",
        M::Deathrattle => "DEATHRATTLE",
        M::DivineShield => "DIVINE_SHIELD",
        M::Poisonous => "POISONOUS",
        M::Lifesteal => "LIFESTEAL",
        M::Rush => "RUSH",
        M::Charge => "CHARGE",
        M::Stealth => "STEALTH",
        M::Secret => "SECRET",
        M::Reborn => "REBORN",
        M::Windfury => "WINDFURY",
        M::Discover => "DISCOVER",
        M::Overload => "OVERLOAD",
        M::Combo => "COMBO",
        M::Outcast => "OUTCAST",
        M::Forge => "FORGE",
        M::Tradeable => "TRADEABLE",
        M::Titan => "TITAN",
    }
}

/// TS `mechanicMarkers`（最多 3 个，按 `TRACKED_MECHANICS` 声明序）。
#[must_use]
pub fn mechanic_markers(mechanics: Option<&[String]>) -> Vec<TrackedMechanic> {
    const MAX: usize = 3;
    let Some(mechanics) = mechanics.filter(|m| !m.is_empty()) else {
        return Vec::new();
    };
    let have: Vec<TrackedMechanic> = mechanics.iter().filter_map(|m| tracked_of(m)).collect();
    let mut out = Vec::new();
    for m in TRACKED_MECHANICS {
        if !have.contains(&m) {
            continue;
        }
        out.push(m);
        if out.len() >= MAX {
            break;
        }
    }
    out
}

/// TS `mechanicMarkersFromPool`：只保留池里**每张**牌都有的关键词。
#[must_use]
pub fn mechanic_markers_from_pool(pool: &[Option<Vec<String>>]) -> Vec<TrackedMechanic> {
    const MAX: usize = 3;
    if pool.is_empty() {
        return Vec::new();
    }
    let sets: Vec<Vec<TrackedMechanic>> = pool
        .iter()
        .map(|m| {
            m.as_deref()
                .unwrap_or(&[])
                .iter()
                .filter_map(|x| tracked_of(x))
                .collect()
        })
        .collect();
    let mut out = Vec::new();
    for m in TRACKED_MECHANICS {
        if !sets.iter().all(|s| s.contains(&m)) {
            continue;
        }
        out.push(m);
        if out.len() >= MAX {
            break;
        }
    }
    out
}

/// TS `cardIdRank`：`CORE_` 最优、原样次之、`VAN_` 最次。
fn card_id_rank(id: &str) -> i64 {
    if id.len() >= 5 && id[..5].eq_ignore_ascii_case("CORE_") {
        return 0;
    }
    if id.len() >= 4 && id[..4].eq_ignore_ascii_case("VAN_") {
        return 2;
    }
    1
}

const SKIP_TYPES: [&str; 5] = ["ENCHANTMENT", "HERO", "HERO_POWER", "GAME", "PLAYER"];

/// TS `clipPossibleCards`：按卡名去重（同名取 id 排名最优的），排序后截断。
#[must_use]
pub fn clip_possible_cards(cards: &[CardData]) -> Vec<PossibleCardVM> {
    let mut by_name: Vec<(String, PossibleCardVM)> = Vec::new();
    for c in cards {
        if c.id.is_empty() || c.name.is_empty() {
            continue;
        }
        if c.card_type
            .as_deref()
            .is_some_and(|t| SKIP_TYPES.contains(&t))
        {
            continue;
        }
        let vm = PossibleCardVM {
            card_id: c.id.clone(),
            name: c.name.clone(),
            cost: c.cost,
        };
        match by_name.iter_mut().find(|(n, _)| *n == c.name) {
            Some((_, prev)) => {
                if card_id_rank(&c.id) < card_id_rank(&prev.card_id) {
                    *prev = vm;
                }
            }
            None => by_name.push((c.name.clone(), vm)),
        }
    }
    let mut out: Vec<PossibleCardVM> = by_name.into_iter().map(|(_, v)| v).collect();
    out.sort_by(|a, b| {
        a.cost
            .cmp(&b.cost)
            .then_with(|| compare_card_name(&a.name, &b.name))
            .then_with(|| compare_key(&a.card_id, &b.card_id))
    });
    out.truncate(POSSIBLE_POOL_MAX);
    out
}

/// TS `possiblePoolWorthShowing`：只有一张且就是已知身份时不算「可能牌池」。
#[must_use]
pub fn possible_pool_worth_showing(pool: &[PossibleCardVM], known_card_id: Option<&str>) -> bool {
    if pool.is_empty() {
        return false;
    }
    if pool.len() == 1 {
        if let Some(known) = known_card_id.filter(|k| !k.is_empty()) {
            return strip_set_prefix(&pool[0].card_id) != strip_set_prefix(known);
        }
    }
    true
}

/// TS `hs/handPools.ts:124 handBuffVMs`（按名 → id 排序，最多 8 条）。
#[must_use]
pub fn hand_buff_vms(
    buffs: Option<&indexmap::IndexMap<i64, String>>,
    name_of: &dyn Fn(&str) -> String,
) -> Vec<crate::types::CardBuffVM> {
    let Some(buffs) = buffs.filter(|b| !b.is_empty()) else {
        return Vec::new();
    };
    let mut out: Vec<crate::types::CardBuffVM> = buffs
        .values()
        .filter(|c| !c.is_empty())
        .map(|card_id| crate::types::CardBuffVM {
            card_id: card_id.clone(),
            name: name_of(card_id),
        })
        .collect();
    out.sort_by(|a, b| {
        compare_card_name(&a.name, &b.name).then_with(|| compare_key(&a.card_id, &b.card_id))
    });
    out.truncate(8);
    out
}

#[cfg(test)]
mod tests {
    use super::{
        clip_possible_cards, mechanic_markers, mechanic_markers_from_pool,
        possible_pool_worth_showing,
    };
    use crate::cards_db::CardData;
    use crate::types::TrackedMechanic as M;

    fn card(id: &str, name: &str, cost: i64) -> CardData {
        CardData {
            id: id.into(),
            name: name.into(),
            cost,
            ..CardData::default()
        }
    }

    #[test]
    fn markers_follow_declaration_order_and_cap_at_three() {
        let mechanics = vec![
            "TITAN".to_string(),
            "TAUNT".to_string(),
            "DEATHRATTLE".to_string(),
            "RUSH".to_string(),
        ];
        assert_eq!(
            mechanic_markers(Some(&mechanics)),
            vec![M::Taunt, M::Deathrattle, M::Rush]
        );
        assert!(mechanic_markers(None).is_empty());
        assert!(mechanic_markers(Some(&[])).is_empty());
    }

    #[test]
    fn pool_markers_keep_only_the_intersection() {
        let pool = vec![
            Some(vec!["TAUNT".to_string(), "RUSH".to_string()]),
            Some(vec!["TAUNT".to_string()]),
        ];
        assert_eq!(mechanic_markers_from_pool(&pool), vec![M::Taunt]);
        assert!(mechanic_markers_from_pool(&[None]).is_empty());
        assert!(mechanic_markers_from_pool(&[]).is_empty());
    }

    #[test]
    fn clip_dedupes_by_name_preferring_core_ids() {
        let cards = vec![
            card("VAN_A", "同名", 3),
            card("CORE_A", "同名", 3),
            card("B", "乙", 1),
        ];
        let out = clip_possible_cards(&cards);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].card_id, "B", "低费在前");
        assert_eq!(out[1].card_id, "CORE_A", "同名取 CORE_");
    }

    #[test]
    fn single_known_card_is_not_a_pool() {
        let pool = clip_possible_cards(&[card("CORE_A", "甲", 1)]);
        assert!(!possible_pool_worth_showing(&pool, Some("A")));
        assert!(possible_pool_worth_showing(&pool, Some("B")));
        assert!(possible_pool_worth_showing(&pool, None));
        assert!(!possible_pool_worth_showing(&[], Some("A")));
    }
}
