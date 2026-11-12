//! 从独立静态规则与事实表生成我方协同高亮，不以当前费用替代卡面费用。

use indexmap::{IndexMap, IndexSet};

use crate::cards_db::CardData;
use crate::events::PlayTarget;
use crate::rules::highlights::{
    highlight_filter_matches, HighlightContext, HighlightRule, HighlightZone,
};
use hm_contract::types::{HighlightTargetVM, HighlightTargetZone, HighlightVM, MatchSide};

use super::related::sort_gen_pool;
use super::Tracker;

impl Tracker {
    /// 查询卡的我方高亮区块。任何可能影响成员资格的未知事实都不冒充确定结果。
    #[must_use]
    pub fn highlight_related(&self, card_id: &str, side: MatchSide) -> Option<HighlightVM> {
        if side != MatchSide::Me {
            return None;
        }
        let rule = self.rules.highlight_of(card_id)?;
        let my_class = (rule.context == Some(HighlightContext::OtherClass))
            .then(|| self.class_of_player(self.cs.my_player_id))
            .flatten();
        let schools = if rule.context == Some(HighlightContext::RemainingSpellSchools) {
            Some(self.remaining_spell_schools(self.cs.my_player_id, "BE_337")?)
        } else {
            None
        };
        let mut candidates = Vec::new();
        if rule.scans(HighlightZone::Hand) {
            candidates.push((
                HighlightZone::Hand,
                self.cs
                    .my_hand
                    .values()
                    .filter(|id| !id.is_empty())
                    .filter_map(|id| self.cards.get(id).cloned())
                    .collect(),
            ));
        }
        if rule.scans(HighlightZone::Deck) {
            if let Some(cards) = self.related_deck_cards(MatchSide::Me) {
                candidates.push((HighlightZone::Deck, cards));
            }
        }
        for zone in [HighlightZone::Play, HighlightZone::Other] {
            if rule.scans(zone) && self.cs.my_player_id > 0 {
                // 上游 board 归入 other；这里只覆盖已知的我方场上随从，不猜其他区域。
                candidates.push((
                    zone,
                    self.cs
                        .minions_in_play
                        .values()
                        .filter(|m| m.controller == self.cs.my_player_id)
                        .filter_map(|m| self.cards.get(&m.card_id).cloned())
                        .collect(),
                ));
            }
        }
        let mut out = IndexMap::new();
        let mut targets = IndexSet::new();
        for (zone, cards) in candidates {
            for card in cards {
                let printed_match = self.highlight_in_zone(rule, zone, &card);
                let matched = match rule.context {
                    Some(HighlightContext::OtherClass) => {
                        if my_class
                            .as_deref()
                            .is_some_and(|klass| is_foreign(&card, klass))
                        {
                            Some(false)
                        } else {
                            printed_match
                        }
                    }
                    Some(HighlightContext::RemainingSpellSchools) => printed_match.filter(|_| {
                        card.spell_school.as_deref().is_some_and(|school| {
                            school != "NONE"
                                && schools
                                    .as_ref()
                                    .is_some_and(|s| s.is_empty() || s.contains(&school))
                        })
                    }),
                    _ => printed_match,
                };
                if let Some(secondary) = matched {
                    let actual_zone = match zone {
                        HighlightZone::Hand => HighlightTargetZone::Hand,
                        HighlightZone::Deck => HighlightTargetZone::Deck,
                        HighlightZone::Play | HighlightZone::Other => HighlightTargetZone::Board,
                    };
                    targets.insert((card.id.clone(), actual_zone, secondary));
                    out.entry(card.id.clone()).or_insert(card);
                }
            }
        }
        // 鹦鹉重复的已施放法术放在提示框第一张。同名牌只有独立符合牌库分支时才涂亮。
        let last_spell = (rule.context == Some(HighlightContext::LastFriendlyMinionSpell))
            .then(|| self.last_spell_on_friendly_minion())
            .flatten();
        if let Some(card) = &last_spell {
            out.shift_remove(&card.id);
        }
        if out.is_empty() && last_spell.is_none() {
            return None;
        }
        Some(HighlightVM {
            cards: last_spell
                .iter()
                .chain(sort_gen_pool(out.into_values().collect()).iter())
                .map(CardData::to_lite)
                .collect(),
            targets: targets
                .into_iter()
                .map(|(card_id, zone, secondary)| HighlightTargetVM {
                    card_id,
                    zone,
                    secondary,
                })
                .collect(),
        })
    }

    fn last_spell_on_friendly_minion(&self) -> Option<CardData> {
        let owner = self.cs.my_player_id;
        if owner <= 0 {
            return None;
        }
        let mut last = None;
        for (play, target) in self.cs.play_timeline.records(true) {
            if play.side != MatchSide::Me {
                continue;
            }
            match target {
                Some(PlayTarget::Character {
                    controller,
                    minion: true,
                }) if controller == owner => {
                    last = self.cards.get_by_alias(&play.card_id).cloned();
                }
                None
                | Some(
                    PlayTarget::Unknown
                    | PlayTarget::Character {
                        controller: 0,
                        minion: true,
                    },
                ) => {
                    last = None;
                }
                _ => {}
            }
        }
        last
    }

    fn highlight_in_zone(
        &self,
        rule: &HighlightRule,
        zone: HighlightZone,
        card: &CardData,
    ) -> Option<bool> {
        let mut secondary_match = false;
        for (filter, secondary) in rule.filters_in(zone) {
            if highlight_filter_matches(&*self.cards, card, filter) == Some(true) {
                if !secondary {
                    return Some(false);
                }
                secondary_match = true;
            }
        }
        secondary_match.then_some(true)
    }
}

fn is_foreign(card: &CardData, klass: &str) -> bool {
    let classes = card
        .classes
        .as_deref()
        .filter(|classes| !classes.is_empty())
        .unwrap_or_else(|| card.card_class.as_ref().map_or(&[], std::slice::from_ref));
    !classes.is_empty()
        && classes.iter().all(|class| {
            !class.is_empty()
                && ![klass, "NEUTRAL", "DREAM"]
                    .iter()
                    .any(|value| class.eq_ignore_ascii_case(value))
        })
}
