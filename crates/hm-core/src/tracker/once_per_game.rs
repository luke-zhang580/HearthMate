//! 每局一次账本：只在确定用掉时置位；没有证据一律当作没用掉，界面照常显示候选。
//!
//! 按（打出 / 施放的那一方，族）记，族是剥 `CORE_` / `VAN_` 后的卡号，所以同名牌（复制、生成、
//! 偷来后由该方打出）共用一次。账本挂在对局状态里：新局清空，回溯随动作检查点回滚。

use crate::card_id::strip_set_prefix;
use crate::rules::once_per_game::{OnceCertain, OnceCondition, OnceTrigger};
use hm_contract::types::MatchSide;

use super::Tracker;

/// 已确定用掉的（方，族）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct OncePerGameLedger {
    used: Vec<(MatchSide, String)>,
}

impl OncePerGameLedger {
    pub(crate) fn mark_used(&mut self, side: MatchSide, card_id: &str) {
        if !self.is_used(side, card_id) {
            self.used.push((side, strip_set_prefix(card_id).to_owned()));
        }
    }

    pub(crate) fn is_used(&self, side: MatchSide, card_id: &str) -> bool {
        let family = strip_set_prefix(card_id);
        self.used.iter().any(|(s, f)| *s == side && f == family)
    }
}

impl Tracker {
    /// 该方从手牌打出一张牌、且确认未被反制之后调用。被拉上场、召唤、复活不走这里。
    pub(super) fn note_once_per_game_play(&mut self, side: MatchSide, card_id: &str) {
        self.note_once_per_game(side, card_id, OnceTrigger::Battlecry);
    }

    /// 该方施放一张法术、且确认未被反制之后调用。
    pub(super) fn note_once_per_game_cast(&mut self, side: MatchSide, card_id: &str) {
        self.note_once_per_game(side, card_id, OnceTrigger::Cast);
    }

    fn note_once_per_game(&mut self, side: MatchSide, card_id: &str, trigger: OnceTrigger) {
        let Some(rule) = self.rules.once_per_game_of(card_id) else {
            return;
        };
        if rule.trigger == trigger && self.once_per_game_evidence(rule.certain, side) {
            self.cs.history.once_per_game.mark_used(side, card_id);
        }
    }

    /// 触发时证据是否确定；拿不准一律返回假（只漏不错）。
    fn once_per_game_evidence(&self, certain: OnceCertain, side: MatchSide) -> bool {
        match certain {
            OnceCertain::OnTrigger => true,
            OnceCertain::OnCondition(OnceCondition::OtherDragonsSummoned(n)) => {
                let summoned = match side {
                    MatchSide::Me => self.cs.history.dragons_summoned.mine,
                    MatchSide::Opp => self.cs.history.dragons_summoned.opp,
                };
                // 首次进场（打出或召唤）都算，被反制的没进场不算；离手时这张自己的入场还没计入
                !self.cs.play_timeline.has_gap() && summoned >= n
            }
        }
    }

    /// 该方的这张“每局一次”卡是否确定已用掉。只有确定用掉才返回真。
    #[must_use]
    pub fn once_per_game_used(&self, side: MatchSide, card_id: &str) -> bool {
        self.cs.history.once_per_game.is_used(side, card_id)
    }
}

#[cfg(test)]
mod tests {
    use super::OncePerGameLedger;
    use hm_contract::types::MatchSide;

    #[test]
    fn ledger_is_per_side_and_shared_by_name() {
        let mut ledger = OncePerGameLedger::default();
        ledger.mark_used(MatchSide::Me, "CORE_GIFT_01");
        assert!(ledger.is_used(MatchSide::Me, "GIFT_01"));
        assert!(ledger.is_used(MatchSide::Me, "CORE_GIFT_01"));
        assert!(!ledger.is_used(MatchSide::Opp, "GIFT_01"));
        ledger.mark_used(MatchSide::Me, "GIFT_01");
        assert_eq!(ledger, {
            let mut once = OncePerGameLedger::default();
            once.mark_used(MatchSide::Me, "GIFT_01");
            once
        });
    }
}
