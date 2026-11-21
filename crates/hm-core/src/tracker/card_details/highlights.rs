//! 协同高亮挂载与详情查询实体归属校验。

use hm_contract::types::{
    CardLiteVM, CardQueryContext, DynamicRelatedKind, DynamicRelatedVM, HighlightTargetVM,
    HighlightTargetZone, MatchSide,
};

use super::CardRelatedContext;
use crate::tracker::Tracker;

impl Tracker {
    pub(super) fn attach_highlight(&self, result: &mut CardRelatedContext, entity_id: Option<i64>) {
        let Some(side) = result.query_side else {
            return;
        };
        if result.suppress_creator_relations {
            return;
        }
        let Some(id) = result.effect_id.as_deref() else {
            return;
        };
        // Current deck order and hand contents cannot reconstruct a past effect.
        let historical_row = side == MatchSide::Opp
            && entity_id.is_none()
            && self.has_opponent_row(id)
            && self
                .rules
                .highlight_of(id)
                .is_some_and(|rule| rule.live_zones_only());
        if id == crate::card_id::YSHAARJ_TITAN_BANE {
            use hm_contract::presentation::UiText;
            if let Some((_, left)) = entity_id
                .filter(|entity| {
                    self.identified_hand_cards(side)
                        .iter()
                        .any(|(e, face)| e == entity && *face == id)
                })
                .and_then(|entity| self.cs.yshaarj_remaining.get(&entity))
                .filter(|(owner, _)| *owner == self.related_player_id(side))
            {
                result.condition_note = Some(if *left == 0 {
                    UiText::key("pop.yshaarjReady")
                } else {
                    UiText::with_vars(
                        "pop.yshaarjRemaining",
                        [("n", UiText::raw(left.to_string()))],
                    )
                });
            }
        }
        if !historical_row {
            if matches!(id, "CAP_406" | "CAP_406e") {
                let owner = self.related_player_id(side);
                let active =
                    owner > 0
                        && self.cs.effects.values().any(|effect| {
                            effect.controller == owner && effect.card_id == "CAP_406e"
                        });
                result.condition_note = Some(hm_contract::presentation::UiText::key(if active {
                    "pop.impFormantsActive"
                } else {
                    "pop.impFormantsBattlecry"
                }));
            }
            if id == crate::card_id::BROODQUEEN_SHAKAR {
                use hm_contract::presentation::UiText;
                let owner = self.related_player_id(side);
                if owner > 0
                    && self.cs.effects.values().any(|effect| {
                        effect.controller == owner
                            && effect.card_id == crate::card_id::BROODQUEEN_SHAKAR_EFFECT
                    })
                {
                    result.condition_note = Some(UiText::key("pop.shakarActive"));
                } else if entity_id.is_some_and(|entity| {
                    self.identified_hand_cards(side)
                        .iter()
                        .any(|(held, face)| *held == entity && *face == id)
                }) {
                    let reported = self.cs.reported_turn_deaths.get(&owner).copied();
                    let deaths = reported.unwrap_or(match side {
                        MatchSide::Me => self.cs.minions_died_this_turn.mine,
                        MatchSide::Opp => self.cs.minions_died_this_turn.opp,
                    });
                    result.condition_note = if deaths >= 5 {
                        Some(UiText::key("pop.shakarReady"))
                    } else if reported.is_some()
                        || (self.cs.unobserved_turn.is_none()
                            && self
                                .cs
                                .play_timeline
                                .turn_complete(false, self.cs.game.turn.max(1)))
                    {
                        Some(UiText::with_vars(
                            "pop.shakarRemaining",
                            [("n", UiText::raw((5 - deaths).to_string()))],
                        ))
                    } else {
                        None
                    };
                }
            }
            result.highlight = self.highlight_related(id, side, entity_id);
        }
        if let Some(entity) = entity_id {
            self.add_reverse_bottom_highlights(id, entity, side, &mut result.highlight);
        }
        if let Some(entity) = entity_id.filter(|_| side == MatchSide::Me) {
            self.add_reverse_hand_highlights(id, entity, &mut result.highlight);
            if self.rules.highlight_of(id).is_some_and(|rule| {
                rule.context == Some(crate::rules::highlights::HighlightContext::BeforePlay)
            }) && !self.awaiting_play(side, entity, id)
            {
                return;
            }
        }
        use crate::rules::pools::HandCondition;
        use hm_contract::presentation::UiText;
        if let Some(
            rule @ (HandCondition::ExcavatedTwice
            | HandCondition::FiveCorpses
            | HandCondition::TenManaCrystals),
        ) = self.rules.hand_condition_of(id)
        {
            if !historical_row
                && entity_id.is_some_and(|entity| self.awaiting_play(side, entity, id))
            {
                if rule == &HandCondition::ExcavatedTwice {
                    result.condition = self.played_excavation_cards(id, side);
                }
                result.condition_note =
                    self.missing_for_resource_condition(rule, side)
                        .map(|remaining| match (rule, remaining) {
                            (HandCondition::ExcavatedTwice, 0) => UiText::key("pop.excavatedTwice"),
                            (HandCondition::FiveCorpses, 0) => UiText::key("pop.keepThreeUndead"),
                            (HandCondition::TenManaCrystals, 0) if id == "BOT_299" => {
                                UiText::key("pop.omegaAssemblyReady")
                            }
                            (HandCondition::TenManaCrystals, 0) => {
                                UiText::key("pop.hasTenManaCrystals")
                            }
                            (HandCondition::TenManaCrystals, _) => {
                                UiText::plural("pop.manaCrystalsLeft", remaining, [])
                            }
                            (HandCondition::ExcavatedTwice, _) => UiText::with_vars(
                                "pop.excavationsLeft",
                                [("n", UiText::raw(remaining.to_string()))],
                            ),
                            _ => UiText::plural("pop.corpsesLeft", remaining, []),
                        });
            } else if entity_id.is_none() && side == MatchSide::Me {
                result.condition = self.deck_condition_for(id, side);
            }
            return;
        }
        if side != MatchSide::Me {
            return;
        }
        if let Some(rule @ crate::rules::pools::HandCondition::FriendlyMinion(ally)) =
            self.rules.hand_condition_of(id)
        {
            // Its battlecry can be previewed from hand or a deck row. An entity already on the
            // battlefield has completed that play and must not light up its own condition.
            if entity_id.is_some_and(|entity| !self.awaiting_play(side, entity, id)) {
                return;
            }
            let Some(allies) = self.board_allies(*ally) else {
                return;
            };
            let mut cards = Vec::new();
            for (entity, face) in allies {
                let target = HighlightTargetVM {
                    card_id: face.to_owned(),
                    zone: HighlightTargetZone::Board,
                    side: MatchSide::Me,
                    entity_id: Some(entity),
                    ..Default::default()
                };
                let targets = &mut result
                    .highlight
                    .get_or_insert_with(Default::default)
                    .targets;
                if !targets.contains(&target) {
                    targets.push(target);
                }
                if let Some(card) = self.cards.get_by_alias(face) {
                    if !cards.iter().any(|old: &CardLiteVM| old.card_id == card.id) {
                        cards.push(card.to_lite());
                    }
                }
            }
            result.condition = Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Drawpool,
                title_key: Some(
                    if cards.is_empty() {
                        rule.title_key()
                    } else {
                        "pop.conditionMet"
                    }
                    .to_owned(),
                ),
                cards,
                ..Default::default()
            });
            return;
        }
        result.condition = self.deck_condition_for(id, MatchSide::Me);
        let Some(blockers) = result
            .condition
            .as_ref()
            .filter(|condition| condition.title_key.as_deref() == Some("pop.conditionBlockers"))
            .map(|condition| &condition.cards)
            .filter(|cards| !cards.is_empty())
        else {
            return;
        };
        let highlight = result.highlight.get_or_insert_with(Default::default);
        for card in blockers {
            if highlight.targets.iter().any(|target| {
                target.zone == HighlightTargetZone::Deck
                    && target.side == MatchSide::Me
                    && target.card_id == card.card_id
                    && !target.secondary
            }) {
                continue;
            }
            let target = HighlightTargetVM {
                card_id: card.card_id.clone(),
                zone: HighlightTargetZone::Deck,
                side: MatchSide::Me,
                ..HighlightTargetVM::default()
            };
            highlight.targets.push(target);
        }
    }

    /// Only the current hidden hand record can bind a displayed creator to this request.
    pub(super) fn hidden_creator_pool_context(&self, id: &str, query: &CardQueryContext) -> bool {
        if query.side != MatchSide::Opp || self.cs.my_player_id <= 0 {
            return false;
        }
        let Some(entity) = query.entity_id.filter(|entity| *entity > 0) else {
            return false;
        };
        let Some(card) = self.cs.opp_hand.get(&entity) else {
            return false;
        };
        if card.card_id.as_deref().is_some_and(|id| !id.is_empty()) {
            return false;
        }
        let Some(creator) = card.creator_card_id.as_deref().filter(|id| !id.is_empty()) else {
            return false;
        };
        self.display_creator(Some(creator)).as_deref() == Some(id)
            && self.creator_pool_suppressed(creator)
    }

    pub(super) fn detail_entity_matches(&self, entity: i64, id: &str, side: MatchSide) -> bool {
        if self.assembly_choice_hidden()
            && self
                .cs
                .discover
                .as_ref()
                .is_some_and(|d| d.cards.iter().any(|c| c.entity_id == entity))
        {
            return false;
        }
        let known = match side {
            MatchSide::Me => &self.cs.history.deck_known.mine,
            MatchSide::Opp => &self.cs.history.deck_known.opp,
        };
        self.detail_zone_entity_matches(entity, id, side)
            || (entity > 0
                && self.cs.my_player_id > 0
                && self.cs.hero_power_entity.get(&self.related_player_id(side)) == Some(&entity)
                && self
                    .cs
                    .hero_power_cards
                    .get(&entity)
                    .is_some_and(|face| face == id))
            || (entity > 0
                && self.cs.my_player_id > 0
                && known.get(&entity).is_some_and(|c| c.card_id == id))
            || self
                .beatrix_deck_faces(side)
                .any(|(copy, face)| copy == entity && face.id == id)
            || (side == MatchSide::Me
                && self
                    .live_assemble_choice(entity)
                    .is_some_and(|c| c.card_id == id))
    }

    pub(in crate::tracker) fn detail_zone_entity_matches(
        &self,
        entity: i64,
        id: &str,
        side: MatchSide,
    ) -> bool {
        if entity <= 0 {
            return false;
        }
        if self.cs.my_player_id <= 0 {
            return false;
        }
        let owns = |controller| {
            controller > 0 && ((controller == self.cs.my_player_id) == (side == MatchSide::Me))
        };
        if side == MatchSide::Me && self.cs.my_hand.get(&entity).is_some_and(|c| c == id) {
            return true;
        }
        if side == MatchSide::Opp
            && self
                .cs
                .opp_hand
                .get(&entity)
                .and_then(|c| self.projected_opp_hand_card_id(c))
                == Some(id)
        {
            return true;
        }
        if self
            .cs
            .minions_in_play
            .get(&entity)
            .is_some_and(|c| c.card_id == id && owns(c.controller))
        {
            return true;
        }
        if self.cs.effects.get(&entity).is_some_and(|effect| {
            owns(effect.controller)
                && (effect.card_id == id
                    || self
                        .rules
                        .player_effect_of(&effect.card_id)
                        .is_some_and(|rule| {
                            rule.target == crate::rules::deck_affect::PlayerEffectTarget::Controller
                                && rule.card_id == id
                                && self.rules.highlight_of(&effect.card_id).is_some()
                        }))
        }) {
            return true;
        }
        self.cs.discover.as_ref().is_some_and(|d| {
            owns(d.player_id.unwrap_or(self.cs.my_player_id))
                && d.cards
                    .iter()
                    .any(|c| c.entity_id == entity && c.card_id == id)
        })
    }
}
