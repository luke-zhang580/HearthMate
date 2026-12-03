//! 手牌条件提示：卡文“如果你本局打出过另一张 / 本回合施放过火焰法术 / 上回合没有打出随从 /
//! 牌库有 25 张或以上 / 起始随从的总消耗为 100”这类看对局状态的条件，与“如果你的牌库里没有 X”共用
//! 卡牌详情的条件区块（[`Tracker::deck_condition_for`]）。规则登在 `poolRules.json` 的 `deckCondition`
//! 段（[`HandCondition`]），这里只做判定与拼 VM。
//!
//! 上回合施法条件可列出已结算法术的卡图；其他已满足的条件显示 `pop.conditionMet`。未满足时按条件类别给标题
//! （[`HandCondition::title_key`]），能列的相关牌列出来（上回合打出的随从 / 起始卡组里的随从），
//! 列不出的只给标题、空列表。
//!
//! 只看我方——这些条件都是“你”，对手侧一律 `None`。拿不准一律 `None`：不在对局中、打出记录有缺口
//! （重连）、本回合 / 上回合的记录不完整、牌库张数未观测、卡组未导入或不可靠、本回合 / 上回合 / 起始卡组里
//! 有卡库查不到的牌、卡组带并入牌库的备牌区（Beatrix，见 [`Tracker::my_start_deck_copies`]）。
//!
//! [`Tracker::condition_met_reason`] 给卡组行 / 手牌行的「条件已满足」标记用：满足时返回原因文案
//! （`cond.*` 键，数值走变量），否则 `None`；接线点是 `CardVM.conditionMet`。
//!
//! Firestone 对照（19.3.2 `cards/sylvanass-triumph.ts` / `baleful-blazer.ts` / `wizened-wildspeaker.ts` /
//! `heartroot-stones.ts` / `scrappy-defender.ts` / `p1ck-p0k3t.ts` / `vyranoth.ts`）：
//! 本局 / 本回合的打出记录含被反制的；“上回合”是本方上一个完整回合；起始随从看卡组码的清单，不随抽牌变化。

use crate::card_id::{strip_set_prefix, uses_entity_battlecry_flag};
use crate::cards_db::CardData;
use crate::rules::pools::{BoardAlly, HandCondition};
use hm_contract::presentation::UiText;
use hm_contract::types::{DynamicRelatedKind, DynamicRelatedVM, GraveKind, MatchSide};

use super::related::{last_played_turn_of, sort_gen_pool};
use super::Tracker;

/// 一张手牌条件卡此刻的判定。
struct ConditionVerdict {
    /// 条件已满足。
    met: bool,
    /// 有公开记录的条件牌，例如上回合施放的法术或阻止条件达成的随从。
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
        HandCondition::ExcavatedTwice => UiText::key("pop.excavatedTwice"),
        HandCondition::FiveCorpses => UiText::key("pop.keepThreeUndead"),
        HandCondition::TenManaCrystals => UiText::key("pop.hasTenManaCrystals"),
        HandCondition::EquippedWeapon => UiText::key("cond.weaponEquipped"),
        HandCondition::FriendlyMinion(BoardAlly::Murloc) => UiText::key("cond.friendlyMurloc"),
        HandCondition::FriendlyMinion(BoardAlly::Mech) => UiText::key("cond.friendlyMech"),
        HandCondition::FriendlyMinion(BoardAlly::Treant) => UiText::key("cond.friendlyTreant"),
        HandCondition::PlayedThisGame => UiText::key("cond.playedThisGame"),
        HandCondition::SchoolThisTurn { school } => UiText::with_vars(
            "cond.schoolThisTurn",
            [("school", UiText::key(format!("school.{school}")))],
        ),
        HandCondition::LastTurnSpell => UiText::key("cond.lastTurnSpell"),
        HandCondition::LastTurnNoMinion => UiText::key("cond.lastTurnNoMinion"),
        HandCondition::DeckAtLeast { min } => {
            UiText::with_vars("cond.deckAtLeast", [("n", UiText::raw(min.to_string()))])
        }
        HandCondition::StartMinionCost { total } => UiText::with_vars(
            "cond.startMinionCost",
            [("n", UiText::raw(total.to_string()))],
        ),
        HandCondition::StartDistinctCosts { min } => UiText::with_vars(
            "cond.startDistinctCosts",
            [("n", UiText::raw(min.to_string()))],
        ),
    }
}

impl Tracker {
    pub(super) fn missing_for_resource_condition(
        &self,
        rule: &HandCondition,
        side: MatchSide,
    ) -> Option<i64> {
        let owner = self.related_player_id(side);
        if owner <= 0 || !self.cs.game.in_game || self.bg.bg_mode {
            return None;
        }
        match rule {
            HandCondition::TenManaCrystals => self
                .cs
                .mana
                .get(&owner)
                .map(|crystals| (10 - crystals).max(0)),
            HandCondition::FiveCorpses => self
                .cs
                .corpses
                .get(&owner)
                .filter(|count| **count >= 0)
                .map(|count| (5 - count).max(0)),
            HandCondition::ExcavatedTwice if self.cs.history.excavated_twice.contains(&owner) => {
                Some(0)
            }
            HandCondition::ExcavatedTwice
                if !self.cs.play_timeline.has_gap()
                    && !self.cs.pending_overflowed
                    && self.cs.unobserved_turn.is_none()
                    && self.cs.reconnect_board_replay.is_idle() =>
            {
                match self.cs.excavate_tier.get(&owner) {
                    None | Some(0) => Some(2),
                    Some(1) => Some(1),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub(super) fn played_excavation_cards(
        &self,
        source: &str,
        side: MatchSide,
    ) -> Option<DynamicRelatedVM> {
        use crate::rules::highlights::HighlightZone;
        let rule = self.rules.highlight_of(source)?;
        let played = match side {
            MatchSide::Me => &self.cs.played.mine,
            MatchSide::Opp => &self.cs.played.opp,
        };
        let cards = sort_gen_pool(
            played
                .iter()
                .filter(|(_, n)| **n > 0)
                .filter_map(|(id, _)| self.cards.get_by_alias(id))
                .filter(|card| {
                    rule.filters_in(HighlightZone::Hand).any(|(filter, _)| {
                        self.rules
                            .highlight_filter_matches(&*self.cards, card, filter)
                            == Some(true)
                    })
                })
                .cloned()
                .collect(),
        );
        (!cards.is_empty()).then(|| DynamicRelatedVM {
            kind: DynamicRelatedKind::Drawpool,
            title_key: Some("pop.playedExcavationCards".to_owned()),
            cards: cards.iter().map(CardData::to_lite).collect(),
            ..Default::default()
        })
    }

    /// 手牌条件卡的条件区块（[`Tracker::deck_condition_for`] 的手牌条件分支）。只看我方；拿不准不出。
    pub(super) fn condition_hint_for(
        &self,
        card_id: &str,
        rule: &HandCondition,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        if side == MatchSide::Opp {
            return None;
        }
        let verdict = self.condition_verdict(card_id, rule, entity_id, true)?;
        let (title_key, cards) =
            if verdict.met && rule == &HandCondition::LastTurnSpell && !verdict.cards.is_empty() {
                ("pop.spellsCastLastTurn", verdict.cards)
            } else if verdict.met {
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
        self.condition_met_reason_at(card_id, None)
    }

    pub(super) fn condition_met_reason_at(
        &self,
        card_id: &str,
        entity_id: Option<i64>,
    ) -> Option<UiText> {
        if card_id == crate::card_id::UNSTABLE_SPELLCASTER {
            return (self.cs.game.in_game
                && !self.bg.bg_mode
                && self.cs.game.turn > 0
                && entity_id.is_some_and(|id| self.awaiting_play(MatchSide::Me, id, card_id))
                && self.cs.last_spell_damage_turn.get(&self.cs.my_player_id)
                    == Some(&self.cs.game.turn))
            .then(|| UiText::key("pop.conditionMet"));
        }
        if uses_entity_battlecry_flag(card_id) {
            let entity = entity_id?;
            return (self.cs.game.in_game
                && !self.bg.bg_mode
                && self.awaiting_play(MatchSide::Me, entity, card_id)
                && self.cs.hand_powered_up.get(&entity) == Some(&true))
            .then(|| UiText::key("pop.conditionMet"));
        }
        if self
            .rules
            .card_families()
            .is_some_and(|f| f.uses_recent_friendly_undead_death(card_id))
        {
            return self
                .has_recent_friendly_undead_death()
                .then(|| UiText::key("pop.conditionMet"));
        }
        let rule = self.rules.hand_condition_of(card_id)?;
        self.condition_verdict(card_id, rule, entity_id, false)?
            .met
            .then(|| condition_reason(rule))
    }

    fn has_recent_friendly_undead_death(&self) -> bool {
        if !self.cs.game.in_game || self.bg.bg_mode {
            return false;
        }
        let last_turn = self.last_completed_turn(MatchSide::Me).unwrap_or(0);
        let current_turn = self.cs.game.turn;
        self.related_grave(MatchSide::Me).values().any(|entry| {
            entry.kind == GraveKind::Died
                && entry
                    .deaths
                    .iter()
                    .any(|death| death.turn > last_turn && death.turn <= current_turn)
                && self
                    .cards
                    .get_by_alias(&entry.card_id)
                    .is_some_and(|card| card.has_race("UNDEAD"))
        })
    }

    /// 按条件类型分派；不在对局中时这些条件没有意义，一律拿不准。
    fn condition_verdict(
        &self,
        card_id: &str,
        rule: &HandCondition,
        entity_id: Option<i64>,
        include_cards: bool,
    ) -> Option<ConditionVerdict> {
        if !self.cs.game.in_game
            || crate::card_id::soot_spewer_had_no_battlecry(card_id, self.cs.meta.build_number)
        {
            return None;
        }
        match rule {
            HandCondition::ExcavatedTwice
            | HandCondition::FiveCorpses
            | HandCondition::TenManaCrystals => self
                .missing_for_resource_condition(rule, MatchSide::Me)
                .map(|missing| ConditionVerdict::of(missing == 0)),
            HandCondition::EquippedWeapon => Some(ConditionVerdict::of(
                self.weapon_slot(self.cs.my_player_id)?.is_some(),
            )),
            HandCondition::PlayedThisGame => self.played_copy_this_game(card_id),
            HandCondition::FriendlyMinion(ally) => self
                .board_allies(*ally)
                .map(|cards| ConditionVerdict::of(!cards.is_empty())),
            HandCondition::SchoolThisTurn { school } => self
                .played_spell_school_this_turn(
                    school,
                    MatchSide::Me,
                    strip_set_prefix(card_id) == crate::card_id::ERUPTING_VOLCANO,
                )
                .map(ConditionVerdict::of),
            HandCondition::LastTurnSpell => {
                self.spell_cast_last_turn(card_id, entity_id, include_cards)
            }
            HandCondition::LastTurnNoMinion => self.no_minion_last_turn(),
            HandCondition::DeckAtLeast { min } => self.deck_at_least(*min),
            HandCondition::StartMinionCost { total } => self.start_minion_cost_is(*total),
            HandCondition::StartDistinctCosts { min } => self.start_distinct_costs(*min),
        }
    }

    /// Return the living friendly entities that enable this battlecry. An unidentified slot
    /// can hide an enabler, but cannot invalidate one already observed.
    pub(super) fn board_allies(&self, ally: BoardAlly) -> Option<Vec<(i64, &str)>> {
        let player = self.cs.my_player_id;
        if player <= 0 || !self.cs.game.in_game || self.bg.bg_mode {
            return None;
        }
        let mut found = Vec::new();
        let mut uncertain = self
            .cs
            .unknown_type_in_play
            .values()
            .any(|&owner| owner <= 0 || owner == player)
            || !self.cs.reconnect_board_replay.is_idle()
            || self.cs.play_timeline.has_gap();
        for (&id, minion) in &self.cs.minions_in_play {
            if minion.controller > 0 && minion.controller != player {
                continue;
            }
            let Some(card) = self.cards.get_by_alias(&minion.card_id) else {
                uncertain = true;
                continue;
            };
            let matches = match ally {
                BoardAlly::Murloc => card.has_race("MURLOC"),
                BoardAlly::Mech => card.has_race("MECHANICAL"),
                BoardAlly::Treant => self.rules.counter_table_contains(
                    super::rules_api::CounterTable::TreantTokenIds,
                    strip_set_prefix(&minion.card_id),
                ),
            };
            if matches {
                match self.board_minion_is_dying_or_dormant(id) {
                    Some(false) if minion.controller == player => {
                        found.push((id, minion.card_id.as_str()))
                    }
                    Some(true) => {}
                    _ => uncertain = true,
                }
            }
        }
        (!found.is_empty() || !uncertain).then_some(found)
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

    /// 查询指定一方本回合从手牌打出的学派。要求成功施放的条件等待 PLAY 封口并排除反制。
    /// 已有符合的记录即可确认。相关身份或结算未知、回合历史有缺口时，不能断定条件未满足。
    ///
    /// 不读延系的 `KindredLog`：那边卡库查不到的牌直接不记学派，会把“不知道”当成“没施放”。
    pub(super) fn played_spell_school_this_turn(
        &self,
        school: &str,
        side: MatchSide,
        completed_casts: bool,
    ) -> Option<bool> {
        let timeline = &self.cs.play_timeline;
        let turn = self.cs.game.turn.max(1);
        let mut unknown = false;
        for (play, resolution) in timeline.records(completed_casts) {
            if play.side != side || play.turn != turn {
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
                if resolution.is_some() {
                    return Some(true);
                }
                unknown = true;
            }
        }
        (!unknown && timeline.turn_complete(completed_casts, turn)).then_some(false)
    }

    fn spell_cast_last_turn(
        &self,
        card_id: &str,
        entity_id: Option<i64>,
        include_cards: bool,
    ) -> Option<ConditionVerdict> {
        // The game can update each Marshspawn before it announces the next TURN.
        let marshspawn_flag = if strip_set_prefix(card_id) == "BT_115" {
            let mut observed = self
                .cs
                .hand_powered_up
                .iter()
                .filter_map(|(&entity, &active)| {
                    (entity_id.is_none_or(|selected| selected == entity)
                        && !self.cs.pending_hand_exits.contains(&entity)
                        && self
                            .cs
                            .my_hand
                            .get(&entity)
                            .is_some_and(|id| strip_set_prefix(id) == "BT_115"))
                    .then_some(active)
                });
            observed
                .next()
                .filter(|&active| observed.all(|other| other == active))
        } else {
            None
        };
        if marshspawn_flag == Some(false) {
            return Some(ConditionVerdict::of(false));
        }
        if marshspawn_flag == Some(true) && !include_cards {
            return Some(ConditionVerdict::of(true));
        }
        let timeline = &self.cs.play_timeline;
        let last = self
            .turn_history
            .my_completed
            .or_else(|| last_played_turn_of(true, self.cs.game.turn, self.cs.game.my_turn));
        let Some(last) = last else {
            if marshspawn_flag == Some(true) {
                return Some(ConditionVerdict::of(true));
            }
            return timeline.complete(true).then(|| ConditionVerdict::of(false));
        };
        let mine = |play: &hm_contract::types::MatchTimelinePlay| {
            play.side == MatchSide::Me && play.turn == last
        };
        let mut uncertain = false;
        let mut confirmed = ConditionVerdict::of(false);
        for (play, result) in timeline.records(true).filter(|(play, _)| mine(play)) {
            if result.is_none() {
                uncertain = true;
                continue;
            }
            confirmed.met = true;
            if !include_cards {
                break;
            }
            if let Some(card) = self.cards.get_by_alias(&play.card_id) {
                if !confirmed.cards.iter().any(|known| known.id == card.id) {
                    confirmed.cards.push(card.clone());
                }
            }
        }
        if confirmed.met {
            return Some(confirmed);
        }
        if marshspawn_flag == Some(true) {
            return Some(ConditionVerdict::of(true));
        }
        let unknown_type = timeline.records(false).any(|(play, _)| {
            mine(play)
                && self
                    .cards
                    .get_by_alias(&play.card_id)
                    .and_then(|c| c.card_type.as_ref())
                    .is_none()
        });
        (!uncertain
            && !unknown_type
            && timeline.turn_complete(true, last)
            && timeline.turn_complete(false, last))
        .then(|| ConditionVerdict::of(false))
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

    /// Firestone's Elise check reads the printed costs in the original deck list.
    fn start_distinct_costs(&self, min: i64) -> Option<ConditionVerdict> {
        let mut by_cost = std::collections::BTreeMap::new();
        for (card, _) in self.my_start_deck_copies()? {
            if card.cost < 0 {
                return None;
            }
            by_cost.entry(card.cost).or_insert(card);
        }
        Some(ConditionVerdict {
            met: by_cost.len() as i64 >= min,
            cards: by_cost.into_values().collect(),
        })
    }
}
