//! `src/main/trackerRelated.ts` 的机械翻译：`dynamicRelated` 的纯函数。
//!
//! 本波只落地**不依赖规则层入参形状**的那些（见 [`super::rules_api`] 的
//! 「未进 trait」一节）：费用分桶、生成池排序、Fizzle 手牌预览、按 id 取卡。
//! `resolveDeckAffectRelated` / `remainingDrawPoolCards` /
//! `collectGraveGenPoolCards` / `zoneMatchesGenPool` / `refineDiedGenPool` /
//! `excludeGenPoolSelf` 都以 `GenPoolFilter` / `DrawPoolFilter` / `DeckAffectRule`
//! 为入参，波次 2 随 W1-rules 一起落。

use indexmap::IndexMap;

use crate::cards_db::CardData;
use crate::collate::compare_card_name;
use crate::types::{CardLiteVM, DynamicRelatedVM, OracleKind};

/// TS `genPoolCostBuckets`：费用 → 张数（键是费用的字符串形式，按数值升序）。
#[must_use]
pub fn gen_pool_cost_buckets(cards: &[CardData]) -> IndexMap<String, i64> {
    let mut by_cost: Vec<(i64, i64)> = Vec::new();
    for c in cards {
        match by_cost.iter_mut().find(|(k, _)| *k == c.cost) {
            Some((_, n)) => *n += 1,
            None => by_cost.push((c.cost, 1)),
        }
    }
    by_cost.sort_by_key(|(k, _)| *k);
    by_cost
        .into_iter()
        .map(|(k, n)| (k.to_string(), n))
        .collect()
}

/// TS `sortGenPool`：按费用 → 卡名。
#[must_use]
pub fn sort_gen_pool(mut cards: Vec<CardData>) -> Vec<CardData> {
    cards.sort_by(|a, b| {
        a.cost
            .cmp(&b.cost)
            .then_with(|| compare_card_name(&a.name, &b.name))
    });
    cards
}

/// TS `lastPlayedTurnOf`：该侧上一完整回合号。
///
/// TURN 每名玩家各加 1：我方回合看 `turn-2`，对方回合看 `turn-1`。
#[must_use]
pub fn last_played_turn_of(side_is_me: bool, game_turn: i64, my_turn: bool) -> Option<i64> {
    let back = if side_is_me == my_turn { 2 } else { 1 };
    let t = game_turn - back;
    (t >= 1).then_some(t)
}

/// TS `fizzleHandPreview`：打出前快照口径，只去掉一张 Fizzle（`ETC_113`）。
#[must_use]
pub fn fizzle_hand_preview(
    hand: impl Iterator<Item = String>,
    oracle_base_id: &dyn Fn(&str) -> String,
) -> Vec<String> {
    let mut skipped = false;
    let mut out = Vec::new();
    for id in hand {
        if id.is_empty() {
            continue;
        }
        if !skipped && oracle_base_id(&id) == "ETC_113" {
            skipped = true;
            continue;
        }
        out.push(id);
    }
    out
}

/// TS `oracleCardsFromIds`：按 id 取卡，查不到的只计入 `unknownCount`。
#[must_use]
pub fn oracle_cards_from_ids(
    oracle_kind: OracleKind,
    ids: &[String],
    lookup: &dyn Fn(&str) -> Option<CardLiteVM>,
) -> DynamicRelatedVM {
    let mut cards: Vec<CardLiteVM> = Vec::new();
    let mut unknown = 0;
    for id in ids {
        match lookup(id) {
            Some(c) => cards.push(c),
            None => unknown += 1,
        }
    }
    DynamicRelatedVM {
        kind: crate::types::DynamicRelatedKind::Oracle,
        oracle_kind: Some(oracle_kind),
        cards,
        unknown_count: (unknown > 0).then_some(unknown),
        ..DynamicRelatedVM::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{fizzle_hand_preview, gen_pool_cost_buckets, last_played_turn_of, sort_gen_pool};
    use crate::cards_db::CardData;

    fn card(name: &str, cost: i64) -> CardData {
        CardData {
            id: name.into(),
            name: name.into(),
            cost,
            ..CardData::default()
        }
    }

    #[test]
    fn cost_buckets_are_numeric_ascending() {
        let b = gen_pool_cost_buckets(&[card("a", 3), card("b", 1), card("c", 3)]);
        assert_eq!(
            b.keys().cloned().collect::<Vec<_>>(),
            vec!["1".to_string(), "3".to_string()]
        );
        assert_eq!(b["3"], 2);
    }

    #[test]
    fn gen_pool_sorts_by_cost_then_name() {
        let out = sort_gen_pool(vec![card("b", 2), card("a", 2), card("z", 1)]);
        assert_eq!(
            out.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            vec!["z", "a", "b"]
        );
    }

    #[test]
    fn last_played_turn_looks_back_two_on_my_turn() {
        // 我方回合、turn=5：我上一回合是 3
        assert_eq!(last_played_turn_of(true, 5, true), Some(3));
        // 我方回合、turn=5：对方上一回合是 4
        assert_eq!(last_played_turn_of(false, 5, true), Some(4));
        assert_eq!(last_played_turn_of(true, 2, true), None);
    }

    #[test]
    fn fizzle_preview_drops_exactly_one_self() {
        let hand = ["ETC_113", "X", "CORE_ETC_113"].map(String::from);
        let base = |id: &str| crate::card_id::strip_set_prefix(id).to_string();
        assert_eq!(
            fizzle_hand_preview(hand.into_iter(), &base),
            vec!["X".to_string(), "CORE_ETC_113".to_string()]
        );
    }
}
