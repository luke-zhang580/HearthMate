//! Candidate identities for a Shatter spell's public split and recombination.

use hm_contract::types::{MatchSide, PossibleCardVM};

use crate::card_id::strip_set_prefix;
use crate::cards_db::{card_class_code, card_class_name};
use crate::events::ShatterMove;

use super::related::sort_gen_pool;
use super::session::OppHandRec;
use super::Tracker;

const DUAL_CLASS_ARENA_SCENARIO: i64 = 5505;

// Main spell and its two spell halves in reference build 256589.
// The static related lists also contain minion tokens, which cannot be halves.
const FAMILIES: [[&str; 3]; 5] = [
    ["CATA_134", "CATA_134t", "CATA_134t2"],
    ["CATA_306", "CATA_306t1", "CATA_306t2"],
    ["CATA_479", "CATA_479t", "CATA_479t2"],
    ["CATA_489", "CATA_489t", "CATA_489t2"],
    ["CATA_820", "CATA_820t", "CATA_820t2"],
];

impl Tracker {
    pub(super) fn is_shatter_hand_card(&self, hand: &OppHandRec, visible_id: Option<&str>) -> bool {
        if let Some(id) = visible_id {
            return FAMILIES
                .iter()
                .any(|family| family.contains(&strip_set_prefix(id)));
        }
        hand.shatter.is_some() || self.shattered_gate(hand.entity_id)
    }

    pub(super) fn shatter_candidates(
        &self,
        hand: &OppHandRec,
        displayed_creator: Option<&str>,
    ) -> Option<Vec<PossibleCardVM>> {
        let recombined = matches!(hand.shatter, Some(ShatterMove::Recombined { .. }));
        let creator = match hand.shatter.as_ref() {
            Some(ShatterMove::Split {
                parent_creator_card_id,
                ..
            }) => parent_creator_card_id.as_deref().or(displayed_creator),
            _ => displayed_creator,
        };
        let family = match hand.shatter.as_ref() {
            Some(ShatterMove::Split { parent_card_id, .. }) => parent_card_id
                .as_deref()
                .or(displayed_creator)
                .and_then(|id| {
                    FAMILIES
                        .iter()
                        .find(|family| family[0] == strip_set_prefix(id))
                }),
            Some(ShatterMove::Recombined {
                pieces: Some(pieces),
            }) => self.recombined_family(*pieces),
            _ => None,
        };
        let families = if let Some(family) = family {
            std::slice::from_ref(family)
        } else {
            FAMILIES.as_slice()
        };
        let classes = family
            .is_none()
            .then(|| self.shatter_classes(creator))
            .flatten();
        let cards_for = |filtered: bool| {
            families
                .iter()
                .filter(|family| {
                    !filtered
                        || classes.as_ref().is_none_or(|classes| {
                            self.cards.get_by_alias(family[0]).is_some_and(|card| {
                                classes
                                    .iter()
                                    .any(|class| card.card_class.as_ref() == Some(class))
                            })
                        })
                })
                .flat_map(|family| {
                    if recombined {
                        &family[..1]
                    } else {
                        &family[1..]
                    }
                })
                .filter_map(|id| self.cards.get_by_alias(id).cloned())
                .collect::<Vec<_>>()
        };
        let mut cards = cards_for(true);
        if cards.is_empty() && classes.is_some() {
            cards = cards_for(false);
        }
        (!cards.is_empty()).then(|| {
            sort_gen_pool(cards)
                .into_iter()
                .map(|card| PossibleCardVM {
                    card_id: card.id,
                    name: card.name,
                    cost: card.cost,
                })
                .collect()
        })
    }

    fn recombined_family(&self, pieces: [i64; 2]) -> Option<&'static [&'static str; 3]> {
        let known = pieces.map(|entity| {
            self.cs
                .grave_entity_cards
                .get(&entity)
                .or_else(|| self.cs.setaside_identity.get(&entity))
                .map(|id| strip_set_prefix(id))
        });
        let first = known.into_iter().flatten().next()?;
        if known[0].is_some() && known[0] == known[1] {
            return None;
        }
        FAMILIES.iter().find(|family| {
            family[1..].contains(&first)
                && known
                    .into_iter()
                    .flatten()
                    .all(|id| family[1..].contains(&id))
        })
    }

    fn shatter_classes(&self, creator: Option<&str>) -> Option<Vec<String>> {
        match creator.map(strip_set_prefix) {
            Some("EDR_872") => return Some(vec!["MAGE".into(), "DRUID".into()]),
            // Sands of Time explicitly uses the recipient's class.
            Some("TIME_EVENT_999t") => {
                return self
                    .current_pool_hero_class(self.related_player_id(MatchSide::Opp))
                    .map(|class| vec![class])
            }
            // Another known generator may have a cross-class pool.
            Some(id) if !FAMILIES.iter().any(|family| family.contains(&id)) => return None,
            _ => {}
        }
        let opp = self.related_player_id(MatchSide::Opp);
        let mut players = vec![opp];
        if self.cs.played.opp.contains_key("JAIL_430") {
            players.push(self.cs.my_player_id);
        }
        let mut classes = Vec::new();
        for player in players {
            classes.push(self.current_pool_hero_class(player)?);
            if self.cs.meta.scenario_id == Some(DUAL_CLASS_ARENA_SCENARIO) {
                let power = self.cs.hero_power_entity.get(&player)?;
                let card_id = self.cs.hero_power_cards.get(power)?;
                let power_card = self.cards.get_by_alias(card_id)?;
                let power_classes = power_card.classes.as_deref().filter(|classes| !classes.is_empty())
                    .unwrap_or_else(|| power_card.card_class.as_slice());
                classes.extend(power_classes.iter()
                    .filter_map(|class| card_class_code(class).and_then(card_class_name))
                    .filter(|class| *class != "NEUTRAL")
                    .map(str::to_owned));
            }
        }
        classes.sort_unstable();
        classes.dedup();
        Some(classes)
    }
}
