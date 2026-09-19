//! 直播选秀态：哪一轮在「进行中」、已入组的牌有哪些、三选一取哪一份
//! （TS：`src/main/arenaLive.ts` + `arenaPickScore.ts` 里与存储相邻的那几个纯函数）。
//!
//! # 本波次的边界
//!
//! `arenaLive.ts` 的主体（`buildArenaOfferFrom` / `scoreArenaRunPicks`）要
//! Firestone 云统计表、卡库与每抓评分，属 **W1-cards-cloud**（`hm_data::cloud`
//! 与 `arenaPickScore`）。这里只收本包自己就能定的三件事：
//!
//! 1. 哪一轮算「进行中的选秀」（[`arena_active_draft_run`]）；
//! 2. 评分要用的「已入组牌」序列——有权威牌集就按牌集展开，否则退回选牌流水
//!    （[`arena_live_deck_card_ids`]）；
//! 3. 三选一 VM 的取用优先级（[`arena_offer_prefer_live`] / [`arena_current_offer`]）。
//!
//! 直播三选一本身（`ArenaOfferVM`）存在 [`super::store::ArenaStore::live_offer`] 里，
//! **仅进程内、不落盘**——选秀中途短暂读空时回放，避免 UI 闪烁。

use hm_core::types::{ArenaDeckEntry, ArenaPick, ArenaRun};

/// 进行中的选秀轮次（TS `arenaActiveDraftRun`）：已结束的一律不算。
#[must_use]
pub fn arena_active_draft_run(run: Option<&ArenaRun>) -> Option<&ArenaRun> {
    run.filter(|r| r.done != Some(true))
}

/// 已选牌的 cardId 流水（TS `arenaPickedCardIds`）。
#[must_use]
pub fn arena_picked_card_ids(picks: &[ArenaPick]) -> Vec<String> {
    picks
        .iter()
        .map(|p| p.card_id.clone())
        .filter(|id| !id.is_empty())
        .collect()
}

/// 评分用的「已入组牌」（TS `arenaLiveDeckCardIds`）。
///
/// 有权威牌集就按张数展开（每张牌 clamp 到 0–30）；没有才退回 `Client chooses` 流水。
#[must_use]
pub fn arena_live_deck_card_ids(
    picks: &[ArenaPick],
    deck: Option<&[ArenaDeckEntry]>,
) -> Vec<String> {
    if let Some(deck) = deck.filter(|d| !d.is_empty()) {
        let mut ids = Vec::new();
        for card in deck {
            let n = card.count.clamp(0, 30);
            for _ in 0..n {
                ids.push(card.card_id.clone());
            }
        }
        return ids;
    }
    arena_picked_card_ids(picks)
}

/// 主窗竞技场页：直播三选一优先于 run 快照（TS `arenaOfferPreferLive`）。
#[must_use]
pub fn arena_offer_prefer_live<T: Clone>(live: Option<&T>, run_offer: Option<&T>) -> Option<T> {
    live.or(run_offer).cloned()
}

/// 只有「进行中且正是当前轮」才给三选一（TS `arenaCurrentOffer`）。
#[must_use]
pub fn arena_current_offer<T>(
    run_done: bool,
    run_id: &str,
    current_id: Option<&str>,
    make: impl FnOnce() -> T,
) -> Option<T> {
    if run_done || current_id != Some(run_id) {
        return None;
    }
    Some(make())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(id: &str) -> ArenaPick {
        ArenaPick {
            card_id: id.to_string(),
            name: String::new(),
        }
    }

    #[test]
    fn finished_runs_are_not_active_drafts() {
        let live = ArenaRun {
            id: "a".into(),
            ..ArenaRun::default()
        };
        let done = ArenaRun {
            id: "b".into(),
            done: Some(true),
            ..ArenaRun::default()
        };
        assert!(arena_active_draft_run(Some(&live)).is_some());
        assert!(arena_active_draft_run(Some(&done)).is_none());
        assert!(arena_active_draft_run(None).is_none());
    }

    #[test]
    fn authoritative_deck_wins_over_pick_stream() {
        let picks = vec![pick("A"), pick("B")];
        let deck = vec![ArenaDeckEntry {
            card_id: "C".into(),
            count: 2,
        }];
        assert_eq!(
            arena_live_deck_card_ids(&picks, Some(&deck)),
            vec!["C".to_string(), "C".to_string()]
        );
        assert_eq!(
            arena_live_deck_card_ids(&picks, None),
            vec!["A".to_string(), "B".to_string()]
        );
        assert_eq!(
            arena_live_deck_card_ids(&picks, Some(&[])),
            vec!["A".to_string(), "B".to_string()],
            "空牌集不算权威"
        );
    }

    #[test]
    fn deck_counts_are_clamped() {
        let deck = vec![
            ArenaDeckEntry {
                card_id: "A".into(),
                count: 99,
            },
            ArenaDeckEntry {
                card_id: "B".into(),
                count: -3,
            },
        ];
        assert_eq!(arena_live_deck_card_ids(&[], Some(&deck)).len(), 30);
    }

    #[test]
    fn offer_is_only_for_the_current_unfinished_run() {
        assert_eq!(arena_current_offer(false, "a", Some("a"), || 1), Some(1));
        assert_eq!(arena_current_offer(true, "a", Some("a"), || 1), None);
        assert_eq!(arena_current_offer(false, "a", Some("b"), || 1), None);
        assert_eq!(arena_current_offer(false, "a", None, || 1), None);
    }

    #[test]
    fn live_offer_wins() {
        assert_eq!(arena_offer_prefer_live(Some(&1), Some(&2)), Some(1));
        assert_eq!(arena_offer_prefer_live(None, Some(&2)), Some(2));
        assert_eq!(arena_offer_prefer_live::<i32>(None, None), None);
    }
}
