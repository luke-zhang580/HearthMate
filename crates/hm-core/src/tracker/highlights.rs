//! 从独立静态规则与事实表生成我方协同高亮，不以当前费用替代卡面费用。

use indexmap::{IndexMap, IndexSet};

use crate::cards_db::CardData;
use crate::rules::highlights::{highlight_filter_matches, HighlightRule, HighlightZone};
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
                if self.highlight_in_zone(rule, zone, &card) == Some(true) {
                    let actual_zone = match zone {
                        HighlightZone::Hand => HighlightTargetZone::Hand,
                        HighlightZone::Deck => HighlightTargetZone::Deck,
                        HighlightZone::Play | HighlightZone::Other => HighlightTargetZone::Board,
                    };
                    targets.insert((card.id.clone(), actual_zone));
                    out.entry(card.id.clone()).or_insert(card);
                }
            }
        }
        if out.is_empty() {
            return None;
        }
        Some(HighlightVM {
            cards: sort_gen_pool(out.into_values().collect())
                .iter()
                .map(CardData::to_lite)
                .collect(),
            targets: targets
                .into_iter()
                .map(|(card_id, zone)| HighlightTargetVM { card_id, zone })
                .collect(),
        })
    }

    fn highlight_in_zone(
        &self,
        rule: &HighlightRule,
        zone: HighlightZone,
        card: &CardData,
    ) -> Option<bool> {
        let mut unknown = false;
        for filter in rule.filters_in(zone) {
            match highlight_filter_matches(&*self.cards, card, filter) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => unknown = true,
            }
        }
        (!unknown).then_some(false)
    }
}
