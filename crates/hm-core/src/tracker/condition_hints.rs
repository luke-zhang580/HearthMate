//! 手牌条件提示（第十二轮 L3b）：卡文“如果你本局打出过另一张 / 本回合施放过火焰法术 / 上回合没有打出随从 /
//! 牌库有 25 张或以上 / 起始随从的总消耗为 100”这类看对局状态的条件，与“如果你的牌库里没有 X”共用
//! 卡牌详情的条件区块（[`Tracker::deck_condition_for`]）。规则登在 `poolRules.json` 的 `deckCondition`
//! 段（[`HandCondition`]），这里只做判定与拼 VM。
//!
//! 区块形状：条件满足 → 标题 `pop.conditionMet`、空列表；不满足 → 按条件类别给标题
//! （[`HandCondition::title_key`]），能列的相关牌列出来（上回合打出的随从 / 起始卡组里的随从），
//! 列不出的只给标题、空列表。
//!
//! 只看我方——这些条件都是“你”，对手侧一律 `None`。拿不准一律 `None`（U-7）：不在对局中、打出记录有缺口
//! （重连）、本回合 / 上回合的记录不完整、牌库张数未观测、卡组未导入或不可靠、本回合 / 上回合 / 起始卡组里
//! 有卡库查不到的牌、卡组带并入牌库的备牌区（Beatrix，见 [`Tracker::my_start_deck_copies`]）。
//!
//! [`Tracker::condition_met_reason`] 给卡组行 / 手牌行的「条件已满足」标记用：满足时返回原因文案
//! （`cond.*` 键，数值走变量），否则 `None`；接线点是 `CardVM.conditionMet`（契约字段由 D 落）。
//!
//! Firestone 对照（19.3.2 `cards/sylvanass-triumph.ts` / `baleful-blazer.ts` / `wizened-wildspeaker.ts` /
//! `heartroot-stones.ts` / `scrappy-defender.ts` / `p1ck-p0k3t.ts` / `vyranoth.ts`）：
//! 本局 / 本回合的打出记录含被反制的；“上回合”是本方上一个完整回合；起始随从看卡组码的清单，不随抽牌变化。

use crate::card_id::strip_set_prefix;
use crate::cards_db::CardData;
use crate::rules::pools::HandCondition;
use crate::types::{DynamicRelatedKind, DynamicRelatedVM, MatchSide, UiText};

use super::related::{last_played_turn_of, sort_gen_pool};
use super::Tracker;

/// 一张手牌条件卡此刻的判定。
struct ConditionVerdict {
    /// 条件已满足。
    met: bool,
    /// 不满足时能列出的相关牌（上回合打出的随从 / 起始卡组里的随从）；其它类别为空。
    cards: Vec<CardData>,
}

impl ConditionVerdict {
    fn of(met: bool) -> Self {
        Self {
            met,
            cards: Vec::new(),
        }
    }
}

/// 条件已满足的原因文案：`cond.*` 键，学派与数值走变量，不拼串。
fn condition_reason(rule: &HandCondition) -> UiText {
    match rule {
        HandCondition::PlayedThisGame => UiText::key("cond.playedThisGame"),
        HandCondition::SchoolThisTurn { school } => UiText::with_vars(
            "cond.schoolThisTurn",
            [("school", UiText::key(format!("school.{school}")))],
        ),
        HandCondition::LastTurnNoMinion => UiText::key("cond.lastTurnNoMinion"),
        HandCondition::DeckAtLeast { min } => {
            UiText::with_vars("cond.deckAtLeast", [("n", UiText::raw(min.to_string()))])
        }
        HandCondition::StartMinionCost { total } => UiText::with_vars(
            "cond.startMinionCost",
            [("n", UiText::raw(total.to_string()))],
        ),
    }
}

impl Tracker {
    /// 手牌条件卡的条件区块（[`Tracker::deck_condition_for`] 的手牌条件分支）。只看我方；拿不准不出。
    pub(super) fn condition_hint_for(
        &self,
        card_id: &str,
        rule: &HandCondition,
        side: MatchSide,
    ) -> Option<DynamicRelatedVM> {
        if side == MatchSide::Opp {
            return None;
        }
        let verdict = self.condition_verdict(card_id, rule)?;
        let (title_key, cards) = if verdict.met {
            ("pop.conditionMet", Vec::new())
        } else {
            (rule.title_key(), verdict.cards)
        };
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Drawpool,
            title_key: Some(title_key.to_owned()),
            cards: sort_gen_pool(cards).iter().map(CardData::to_lite).collect(),
            ..DynamicRelatedVM::default()
        })
    }

    /// 这张牌（我方）的手牌条件已满足的原因（`cond.*` 文案）；不是手牌条件卡、条件不满足或拿不准时 `None`。
    /// 卡组行 / 手牌行的「条件已满足」标记（`CardVM.conditionMet`）从这里取。
    #[must_use]
    pub fn condition_met_reason(&self, card_id: &str) -> Option<UiText> {
        let rule = self.rules.hand_condition_of(card_id)?;
        self.condition_verdict(card_id, rule)?
            .met
            .then(|| condition_reason(rule))
    }

    /// 按条件类型分派；不在对局中时这些条件没有意义，一律拿不准。
    fn condition_verdict(&self, card_id: &str, rule: &HandCondition) -> Option<ConditionVerdict> {
        if !self.cs.game.in_game {
            return None;
        }
        match rule {
            HandCondition::PlayedThisGame => self.played_copy_this_game(card_id),
            HandCondition::SchoolThisTurn { school } => self.school_cast_this_turn(school),
            HandCondition::LastTurnNoMinion => self.no_minion_last_turn(),
            HandCondition::DeckAtLeast { min } => self.deck_at_least(*min),
            HandCondition::StartMinionCost { total } => self.start_minion_cost_is(*total),
        }
    }

    /// 本局打出过另一张同名（剥前缀后同一身份；被反制的也算打出过，Firestone `cardsPlayedThisMatch` 同口径）。
    /// 打出记录有缺口时不知道。
    fn played_copy_this_game(&self, card_id: &str) -> Option<ConditionVerdict> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let family = strip_set_prefix(card_id);
        let met = self
            .cs
            .played
            .mine
            .iter()
            .any(|(id, n)| *n > 0 && strip_set_prefix(id) == family);
        Some(ConditionVerdict::of(met))
    }

    /// 本回合从手牌打出过该学派的法术（含被反制的，Firestone `cardsPlayedThisTurn` 同口径；回合号换了就是
    /// 新回合，对手回合里按没打出算）。逐张查本回合的打出记录：见到一张该学派的法术就是满足；有一张卡库查不到
    /// （类型 / 学派未知）、或本回合的记录不完整（重连 / 缓冲溢出）而又没见到时，不知道。
    ///
    /// 不读延系的 `KindredLog`：那边卡库查不到的牌直接不记学派，会把“不知道”当成“没施放”（R12 预审 G3-B2）。
    fn school_cast_this_turn(&self, school: &str) -> Option<ConditionVerdict> {
        let timeline = &self.cs.play_timeline;
        let turn = self.cs.game.turn.max(1);
        let mut unknown = false;
        for (play, _) in timeline.records(false) {
            if play.side != MatchSide::Me || play.turn != turn {
                continue;
            }
            let Some(card) = self.cards.get_by_alias(&play.card_id) else {
                unknown = true;
                continue;
            };
            if card.card_type.as_deref() == Some("SPELL")
                && card
                    .spell_school
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(school))
            {
                return Some(ConditionVerdict::of(true));
            }
        }
        (!unknown && timeline.turn_complete(false, turn)).then(|| ConditionVerdict::of(false))
    }

    /// 上回合（我方上一个完整回合）没有打出随从；不满足时列出那回合打出的随从（同名只列一次）。
    /// 那回合的打出记录不完整、或打出的牌卡库查不到（类型未知）时不知道；本方还没有上一个回合时按没打出算。
    fn no_minion_last_turn(&self) -> Option<ConditionVerdict> {
        let timeline = &self.cs.play_timeline;
        let last = self
            .turn_history
            .my_completed
            .or_else(|| last_played_turn_of(true, self.cs.game.turn, self.cs.game.my_turn));
        let Some(last) = last else {
            return timeline.complete(false).then(|| ConditionVerdict::of(true));
        };
        if !timeline.turn_complete(false, last) {
            return None;
        }
        let mut minions: Vec<CardData> = Vec::new();
        for (play, _) in timeline.records(false) {
            if play.side != MatchSide::Me || play.turn != last {
                continue;
            }
            let card = self.cards.get_by_alias(&play.card_id)?;
            if card.card_type.as_deref() == Some("MINION")
                && !minions.iter().any(|c| c.id == card.id)
            {
                minions.push(card.clone());
            }
        }
        Some(ConditionVerdict {
            met: minions.is_empty(),
            cards: minions,
        })
    }

    /// 牌库有 `min` 张或以上；张数还没观测到时不知道。
    fn deck_at_least(&self, min: i64) -> Option<ConditionVerdict> {
        self.cs
            .counts
            .deck_known
            .mine
            .then(|| ConditionVerdict::of(self.cs.counts.deck.mine >= min))
    }

    /// 起始卡组（卡组码清单，不是当前牌库）里随从的费用之和恰为 `total`；不满足时列出起始卡组里的随从。
    /// 清单与“套牌里没有相同的牌”共用 [`Tracker::my_start_deck_copies`]：卡组未导入 / 不可靠、有卡库查不到的
    /// 条目、或带 Beatrix 的 merge 备牌区时不知道。千变机甲一类“模块是主人一部分”的牌按模块费用之和计。
    fn start_minion_cost_is(&self, total: i64) -> Option<ConditionVerdict> {
        let mut sum: i64 = 0;
        let mut minions: Vec<CardData> = Vec::new();
        for (card, n) in self.my_start_deck_copies()? {
            if card.card_type.as_deref() != Some("MINION") {
                continue;
            }
            let cost = self
                .attached_owner_cost(card.dbf_id)
                .unwrap_or(card.cost)
                .max(0);
            sum = sum.saturating_add(cost.saturating_mul(n));
            minions.push(card);
        }
        Some(ConditionVerdict {
            met: sum == total,
            cards: minions,
        })
    }
}
