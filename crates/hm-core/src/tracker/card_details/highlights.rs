//! 协同高亮挂载与详情查询实体归属校验。

use std::collections::HashSet;

use hm_contract::types::{
    CardLiteVM, CardQueryContext, DynamicRelatedKind, DynamicRelatedVM, HighlightTargetVM,
    HighlightTargetZone, HighlightVM, MatchSide,
};

use super::CardRelatedContext;
use crate::tracker::rules_api::CounterTable;
use crate::tracker::Tracker;

impl Tracker {
    fn attach_multi_highlights(
        &self,
        result: &mut CardRelatedContext,
        highlight_ids: &[String],
        side: MatchSide,
        entity_id: Option<i64>,
    ) {
        let mut merged: Option<HighlightVM> = None;
        let assembled_carrier = result.assembled_carrier_id.as_deref();
        for hid in highlight_ids {
            let historical = side == MatchSide::Opp
                && entity_id.is_none()
                && self.has_opponent_row(hid)
                && self
                    .rules
                    .highlight_of(hid)
                    .is_some_and(|rule| rule.live_zones_only());
            if !historical {
                let next = if assembled_carrier.is_some() {
                    self.highlight_explicit_related(hid, side, entity_id)
                } else {
                    self.highlight_related(hid, side, entity_id)
                };
                merged = crate::tracker::highlights::merge_highlight_vms(merged, next);
            }
        }
        if let (Some(carrier_id), Some(entity)) = (assembled_carrier, entity_id) {
            let generic = self.generic_mechanic_highlight_for_assembled(carrier_id, entity, side);
            merged = crate::tracker::highlights::merge_highlight_vms(merged, generic);
        }
        result.highlight = merged;
        if let Some(entity) = entity_id {
            let reverse_id =
                match side {
                    MatchSide::Me => self.cs.my_hand.get(&entity).cloned(),
                    MatchSide::Opp => self.cs.opp_hand.get(&entity).and_then(|entry| {
                        self.projected_opp_hand_card_id(entry).map(str::to_owned)
                    }),
                }
                .or_else(|| {
                    self.deck_known_with_beatrix(side)
                        .get(&entity)
                        .map(|entry| entry.card_id.clone())
                })
                .or_else(|| result.effect_id.clone());
            if let Some(id) = reverse_id.as_deref() {
                self.add_reverse_bottom_highlights(id, entity, side, &mut result.highlight);
                if side == MatchSide::Me {
                    self.add_reverse_hand_highlights(id, entity, &mut result.highlight);
                }
            }
        }
    }

    pub(super) fn attach_highlight(&self, result: &mut CardRelatedContext, entity_id: Option<i64>) {
        let Some(side) = result.query_side else {
            return;
        };
        if result.suppress_creator_relations {
            return;
        }
        if let Some(highlight_ids) = result.highlight_ids.clone() {
            self.attach_multi_highlights(result, &highlight_ids, side, entity_id);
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
        if id == "GDB_227" && entity_id.is_some_and(|entity| self.awaiting_play(side, entity, id)) {
            let owner = self.related_player_id(side);
            if let Some(vitals) = self.cs.hero_vitals.get(&owner).filter(|v| v.armor_known) {
                let key = if vitals.armor >= 2 {
                    "pop.jettisonSecondDiscover"
                } else {
                    "pop.jettisonOneDiscover"
                };
                result.condition_note = Some(hm_contract::presentation::UiText::key(key));
            }
        }
        if crate::card_id::strip_set_prefix(id) == crate::card_id::ULDIR_QUARANTINE {
            result.condition_note = self.uldir_rune_note(entity_id, side);
        }
        if let Some(key) = self.medivh_cost_condition(side, id) {
            if entity_id
                .is_some_and(|entity| self.identified_hand_cards(side).contains(&(entity, id)))
            {
                result.condition_note = Some(hm_contract::presentation::UiText::key(key));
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
            // 效果行显示父卡名称，但结算后由附魔自身的规则决定哪些牌能触发协同高亮。
            let source = entity_id
                .and_then(|entity| self.cs.effects.get(&entity))
                .filter(|effect| {
                    effect.controller == self.related_player_id(side)
                        && self
                            .rules
                            .player_effect_of(&effect.card_id)
                            .is_some_and(|rule| {
                                rule.card_id == id
                                    && rule.target
                                        == crate::rules::deck_affect::PlayerEffectTarget::Controller
                            })
                        && self.rules.highlight_of(&effect.card_id).is_some()
                })
                .map_or(id, |effect| effect.card_id.as_str());
            result.highlight = self
                .steamcleaner_highlight(source, side, result.dynamic.as_ref())
                .or_else(|| self.highlight_related(source, side, entity_id));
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
        match id {
            crate::card_id::ERUPTING_VOLCANO => {
                self.attach_erupting_volcano_condition(result, entity_id, side, historical_row);
                return;
            }
            crate::card_id::ARCANE_SEAL => {
                let cthun = crate::card_id::CTHUN_EYE_OF_THE_EMPIRE;
                if self.start_deck(side).is_some_and(|d| d.ids.contains(cthun))
                    || self.observed_start_deck_cards(side).any(|id| id == cthun)
                    || self.observed_setup_deck_copies(side).any(|id| id == cthun)
                {
                    result.condition = Some(DynamicRelatedVM {
                        kind: DynamicRelatedKind::Drawpool,
                        title_key: Some("pop.conditionMet".into()),
                        cards: self
                            .cards
                            .get(cthun)
                            .into_iter()
                            .map(|card| card.to_lite())
                            .collect(),
                        ..Default::default()
                    });
                }
                return;
            }
            crate::card_id::REMNANT_OF_THE_EMPIRE => {
                if !historical_row
                    && entity_id.map_or(side == MatchSide::Me, |entity| {
                        self.awaiting_play(side, entity, id)
                    })
                    && self
                        .cs
                        .hero_vitals
                        .get(&self.related_player_id(side))
                        .is_some_and(|vitals| vitals.armor_known && vitals.armor >= 3)
                {
                    result.condition_note = Some(UiText::key("pop.conditionMet"));
                }
                return;
            }
            crate::card_id::FALLEN_HORUSATH => {
                if !historical_row
                    && entity_id.map_or(side == MatchSide::Me, |entity| {
                        self.awaiting_play(side, entity, id)
                    })
                {
                    result.condition = self.horusath_ready_condition(side);
                }
                return;
            }
            _ => {}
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
        if side != MatchSide::Me
            || crate::card_id::soot_spewer_had_no_battlecry(id, self.cs.meta.build_number)
        {
            return;
        }
        if (self
            .rules
            .card_families()
            .is_some_and(|f| f.uses_recent_friendly_undead_death(id))
            || crate::card_id::uses_entity_battlecry_flag(id))
            && entity_id.is_none_or(|entity| self.awaiting_play(side, entity, id))
        {
            result.condition_note = self.condition_met_reason_at(id, entity_id);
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
                if !targets
                    .iter()
                    .any(|t| crate::tracker::highlights::same_highlight_target(t, &target))
                {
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
        if self.rules.hand_condition_of(id) == Some(&HandCondition::LastTurnSpell)
            && entity_id.is_some_and(|entity| !self.awaiting_play(side, entity, id))
        {
            return;
        }
        result.condition = self.deck_condition_at(id, MatchSide::Me, entity_id);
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

    fn steamcleaner_highlight(
        &self,
        source: &str,
        side: MatchSide,
        dynamic: Option<&DynamicRelatedVM>,
    ) -> Option<HighlightVM> {
        if side != MatchSide::Me || crate::card_id::strip_set_prefix(source) != "REV_946" {
            return None;
        }
        let affected: HashSet<_> = dynamic
            .filter(|pool| pool.kind == DynamicRelatedKind::Affected)
            .into_iter()
            .flat_map(|pool| &pool.cards)
            .map(|card| card.card_id.as_str())
            .collect();
        let matches_affected = |id: &str| {
            self.cards
                .get_by_alias(id)
                .is_some_and(|card| affected.contains(card.id.as_str()))
        };
        // 聚合行使用账本原始卡号匹配，已知实体行还要求实体编号一致。
        let added = self
            .cs
            .created
            .iter()
            .filter(|(id, count)| **count > 0 && matches_affected(id))
            .map(|(id, _)| HighlightTargetVM {
                card_id: id.clone(),
                zone: HighlightTargetZone::AddedDeck,
                ..Default::default()
            });
        let known = self
            .cs
            .history
            .deck_known
            .mine
            .iter()
            .filter(|(entity, entry)| {
                self.cs.my_deck_generated.contains(*entity) && matches_affected(&entry.card_id)
            })
            .map(|(&entity, entry)| HighlightTargetVM {
                card_id: entry.card_id.clone(),
                zone: HighlightTargetZone::Deck,
                entity_id: Some(entity),
                known_deck_only: true,
                ..Default::default()
            });
        Some(HighlightVM {
            scoped_only: true,
            targets: added.chain(known).collect(),
            ..Default::default()
        })
    }

    fn attach_erupting_volcano_condition(
        &self,
        result: &mut CardRelatedContext,
        entity_id: Option<i64>,
        side: MatchSide,
        historical_row: bool,
    ) {
        let id = crate::card_id::ERUPTING_VOLCANO;
        if let Some(entity) = entity_id.filter(|entity| self.cs.effects.contains_key(entity)) {
            result.condition_note = self
                .erupting_volcano_bonus_ready(entity, side)
                .then(|| hm_contract::presentation::UiText::key("pop.conditionMet"));
        } else if !historical_row
            && entity_id.is_none_or(|entity| self.awaiting_play(side, entity, id))
        {
            result.condition = self.deck_condition_for(id, side);
        }
    }

    fn horusath_ready_condition(&self, side: MatchSide) -> Option<DynamicRelatedVM> {
        let (played, countered) = match side {
            MatchSide::Me => (&self.cs.played.mine, &self.cs.history.countered_played.mine),
            MatchSide::Opp => (&self.cs.played.opp, &self.cs.history.countered_played.opp),
        };
        let mut old_gods = played
            .iter()
            .filter(|(id, count)| {
                **count > countered.get(*id).copied().unwrap_or(0)
                    && self
                        .rules
                        .counter_table_contains(CounterTable::OldGodIds, id)
            })
            .map(|(id, _)| id)
            .peekable();
        // 即便对局有一部分未被观测到，已确认的打出记录仍足以证明条件就绪。
        old_gods.peek()?;
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Drawpool,
            title_key: Some("pop.conditionMet".into()),
            cards: old_gods
                .filter_map(|id| self.cards.get_by_alias(id))
                .map(|card| card.to_lite())
                .collect(),
            ..Default::default()
        })
    }

    fn uldir_rune_note(
        &self,
        entity_id: Option<i64>,
        side: MatchSide,
    ) -> Option<hm_contract::presentation::UiText> {
        use hm_contract::presentation::UiText;

        let effect = self.cs.effects.get(&entity_id?)?;
        if effect.controller <= 0 || effect.controller != self.related_player_id(side) {
            return None;
        }
        let progress = effect.uldir_runes?;
        let seen = progress.runes_played;
        let missing: Vec<_> = [
            ("rune.blood", seen.blood),
            ("rune.frost", seen.frost),
            ("rune.unholy", seen.unholy),
        ]
        .into_iter()
        .filter(|&(_, count)| count <= 0)
        .map(|(key, _)| UiText::key(key))
        .collect();
        if missing.is_empty() {
            return Some(UiText::key("pop.uldirRunesMet"));
        }
        progress.known_since_entry.then(|| {
            UiText::with_vars(
                "pop.uldirMissingRunes",
                [("runes", UiText::join_key(missing, "list.sep"))],
            )
        })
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
        let Some(creator) = card
            .creator_card_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .or_else(|| self.public_hand_creator(entity))
        else {
            return false;
        };
        self.display_creator(Some(creator)).as_deref() == Some(id)
            && (self.creator_pool_suppressed(creator)
                || self.excludes_hand_product_pool(creator, entity))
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
            || self.active_hero_power_matches(entity, id, side)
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

    pub(in crate::tracker) fn active_hero_power_matches(
        &self,
        entity: i64,
        id: &str,
        side: MatchSide,
    ) -> bool {
        entity > 0
            && self.cs.my_player_id > 0
            && self.cs.hero_power_entity.get(&self.related_player_id(side)) == Some(&entity)
            && self
                .cs
                .hero_power_cards
                .get(&entity)
                .is_some_and(|face| face == id)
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
