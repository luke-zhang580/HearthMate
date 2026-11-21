//! 对手出牌行的历史发现、生成池证据与揭示结果装配。

use hm_contract::types::MatchSide;

use super::CardRelatedContext;
use crate::tracker::Tracker;

impl Tracker {
    pub(super) fn populate_opp_played_history<'a>(
        &'a self,
        card_id: &str,
        played_row: bool,
        last_play: Option<&'a crate::tracker::session::OppPlay>,
        choice_rule: Option<([&'static str; 2], &'static str)>,
        result: &mut CardRelatedContext,
    ) -> (
        Option<&'a crate::tracker::session::PlayedPoolEvidence>,
        Option<&'a str>,
    ) {
        if let Some(ready) = last_play.and_then(|play| play.excavated_twice) {
            result.condition_note = Some(hm_contract::presentation::UiText::key(if ready {
                "pop.excavatedTwiceAtPlay"
            } else {
                "pop.excavationShortAtPlay"
            }));
        }
        let mut played_pool = last_play.and_then(|play| {
            self.cs
                .history
                .opp_play_pools
                .get(&(play.entity_id, play.seq?))
        });
        let chosen = last_play.and_then(|play| {
            play.choose_one_face.as_deref().or_else(|| {
                let (options, _) = choice_rule?;
                options.get(usize::from(play.choose_one_index?)).copied()
            })
        });
        // A combined effect can create a card even with the other option selected.
        // In that case the product is confirmed, but a single selected face would mislead.
        let conflicting_choice = played_pool.is_some()
            && choice_rule
                .zip(chosen)
                .is_some_and(|((_, generates), face)| face != generates);
        if !conflicting_choice {
            result.played_choice = chosen
                .and_then(|id| self.cards.get_by_alias(id))
                .map(|face| face.to_lite());
        }
        let last = last_play.and_then(|play| Some((play.entity_id, play.seq?)));
        if let Some((latest_entity, latest_seq)) = last {
            self.populate_opp_play_outcomes(card_id, latest_entity, latest_seq, result);
        }
        if played_row {
            self.populate_opp_played_row_pools(card_id, last, &mut played_pool, result);
        }
        (played_pool, chosen)
    }

    pub(super) fn populate_opp_play_outcomes(
        &self,
        card_id: &str,
        latest_entity: i64,
        latest_seq: std::num::NonZeroI64,
        result: &mut CardRelatedContext,
    ) {
        if matches!(card_id, "TLC_514" | "EDR_882") {
            for (&(entity, seq), outcomes) in &self.cs.history.opp_shuffle_choices {
                let (selected, shuffled) = if (entity, seq) == (latest_entity, latest_seq) {
                    (&mut result.discover_selected, &mut result.discover_shuffled)
                } else if seq < latest_seq {
                    (
                        &mut result.earlier_discover_selected,
                        &mut result.earlier_discover_shuffled,
                    )
                } else {
                    continue;
                };
                for outcome in outcomes
                    .values()
                    .filter(|outcome| outcome.source == card_id)
                {
                    selected.extend(
                        self.cards
                            .get_by_alias(&outcome.selected)
                            .map(|c| c.to_lite()),
                    );
                    shuffled.extend(
                        outcome
                            .shuffled
                            .iter()
                            .filter_map(|id| self.cards.get_by_alias(id))
                            .map(|c| c.to_lite()),
                    );
                }
            }
        }
        if card_id == "DEEP_999t3" {
            for (&key, batches) in &self.cs.history.pillar_hands {
                let destination = if key == (latest_entity, latest_seq) {
                    &mut result.played_reveals
                } else if key.1 < latest_seq {
                    &mut result.earlier_play_reveals
                } else {
                    continue;
                };
                destination.extend(
                    batches
                        .values()
                        .flatten()
                        .filter_map(|id| self.cards.get_by_alias(id))
                        .map(|card| card.to_lite()),
                );
            }
        }
        for ((entity, seq), record) in &self.cs.history.opp_play_products {
            if record.source != card_id {
                continue;
            }
            let (summons, equips, received, our_equips) =
                if (*entity, *seq) == (latest_entity, latest_seq) {
                    (
                        &mut result.played_summons,
                        &mut result.played_equips,
                        &mut result.given_to_us,
                        &mut result.equipped_for_us,
                    )
                } else if *seq < latest_seq {
                    (
                        &mut result.earlier_play_summons,
                        &mut result.earlier_play_equips,
                        &mut result.earlier_given_to_us,
                        &mut result.earlier_equipped_for_us,
                    )
                } else {
                    continue;
                };
            summons.extend(record.minions.values().filter_map(|minion| {
                let mut card = self.cards.get_by_alias(&minion.card_id)?.to_lite();
                card.attack = minion.attack;
                card.health = minion.health;
                Some(card)
            }));
            equips.extend(
                record
                    .weapons
                    .values()
                    .filter_map(|id| self.cards.get_by_alias(id))
                    .map(|card| card.to_lite()),
            );
            our_equips.extend(
                record
                    .equipped_for_us
                    .values()
                    .filter_map(|id| self.cards.get_by_alias(id))
                    .map(|card| card.to_lite()),
            );
            received.extend(
                record
                    .given_to_us
                    .values()
                    .filter_map(|id| self.cards.get_by_alias(id))
                    .map(|card| card.to_lite()),
            );
        }
    }

    pub(super) fn populate_opp_played_row_pools<'a>(
        &'a self,
        card_id: &str,
        last: Option<(i64, std::num::NonZeroI64)>,
        played_pool: &mut Option<&'a crate::tracker::session::PlayedPoolEvidence>,
        result: &mut CardRelatedContext,
    ) {
        if let Some((_, latest_seq)) = last {
            if card_id == crate::card_id::RUNIC_ADORNMENT
                || crate::card_id::tripwire_product(card_id).is_some()
            {
                for (key, casts) in &self.cs.history.opp_shuffled_spell_casts {
                    let destination = if last == Some(*key) {
                        &mut result.deck_casts
                    } else if key.1 < latest_seq {
                        &mut result.earlier_deck_casts
                    } else {
                        continue;
                    };
                    destination.extend(
                        casts
                            .values()
                            .filter(|cast| cast.source_card_id == card_id)
                            .filter_map(|cast| self.cards.get_by_alias(&cast.card_id))
                            .map(|card| card.to_lite()),
                    );
                }
            }
        }
        result.later_summons = self
            .cs
            .history
            .opp_later_summons
            .values()
            .filter(|summons| {
                summons.source == card_id
                    && summons
                        .effect
                        .location
                        .as_ref()
                        .is_none_or(crate::events::LocationActivation::is_confirmed)
            })
            .flat_map(|summons| summons.cards.values())
            .filter_map(|id| self.cards.get_by_alias(id))
            .map(|card| card.to_lite())
            .collect();
        let mut latest_effect = None;
        for (&key, evidence) in &self.cs.history.opp_play_pools {
            self.collect_opp_play_pool_evidence(
                card_id,
                key,
                evidence,
                last,
                &mut latest_effect,
                result,
            );
        }
        *played_pool = played_pool.or_else(|| latest_effect.map(|(_, evidence)| evidence));
    }

    pub(super) fn collect_opp_play_pool_evidence<'a>(
        &'a self,
        card_id: &str,
        (entity, seq): (i64, std::num::NonZeroI64),
        evidence: &'a crate::tracker::session::PlayedPoolEvidence,
        last: Option<(i64, std::num::NonZeroI64)>,
        latest_effect: &mut Option<(
            std::num::NonZeroI64,
            &'a crate::tracker::session::PlayedPoolEvidence,
        )>,
        result: &mut CardRelatedContext,
    ) {
        use crate::tracker::session::{CreatorPoolAction, PlayedPoolEvidence};
        let is_latest = last == Some((entity, seq));
        let is_earlier = last.is_some_and(|(_, latest)| seq < latest);
        match evidence {
            PlayedPoolEvidence::Alarashi { forms, .. } => {
                if crate::card_id::strip_set_prefix(card_id) == crate::card_id::ALARASHI {
                    let target = if is_latest {
                        &mut result.played_reveals
                    } else if is_earlier {
                        &mut result.earlier_play_reveals
                    } else {
                        return;
                    };
                    target.extend(forms.values().filter_map(|form| {
                        let mut face = self
                            .cards
                            .get_by_alias(form.revealed.as_deref()?)?
                            .to_lite();
                        face.retained_cost = form.cost;
                        Some(face)
                    }));
                }
            }
            PlayedPoolEvidence::HandTransforms {
                effect, revealed, ..
            } => {
                if effect.card_id() == crate::card_id::strip_set_prefix(card_id) && is_earlier {
                    result.earlier_play_reveals.extend(
                        revealed
                            .values()
                            .filter_map(|id| self.cards.get_by_alias(id))
                            .map(|card| card.to_lite()),
                    );
                }
            }
            PlayedPoolEvidence::Scion { revealed, .. }
                if card_id == crate::card_id::SCION_OF_INSIGHT =>
            {
                self.push_play_reveals(revealed.values(), is_latest, is_earlier, result);
            }
            PlayedPoolEvidence::Attacks {
                source, revealed, ..
            } if crate::card_id::attack_pool_creator(card_id) == Some(*source) => {
                self.push_play_reveals(revealed.values(), is_latest, is_earlier, result);
            }
            PlayedPoolEvidence::HandCopy { revealed, .. }
                if crate::card_id::strip_set_prefix(card_id) == crate::card_id::DEJA_VU =>
            {
                self.push_play_reveals(revealed.values(), is_latest, is_earlier, result);
            }
            PlayedPoolEvidence::Amalgam { revealed, .. }
                if crate::card_id::strip_set_prefix(card_id)
                    == crate::card_id::AMALGAM_OF_THE_DEEP =>
            {
                self.push_play_reveals(revealed.values(), is_latest, is_earlier, result);
            }
            PlayedPoolEvidence::FinsCopies(copies)
                if card_id == crate::card_id::FINS_BEYOND_TIME =>
            {
                self.push_play_reveals(copies.values(), is_latest, is_earlier, result);
            }
            PlayedPoolEvidence::BoardCopies(copies) => {
                if crate::card_id::strip_set_prefix(card_id)
                    == crate::card_id::SHATTERED_REFLECTIONS
                    && is_earlier
                {
                    result.earlier_play_reveals.extend(
                        copies
                            .iter()
                            .filter_map(|(_, id)| self.cards.get_by_alias(id))
                            .map(|card| card.to_lite()),
                    );
                }
            }
            PlayedPoolEvidence::DeckCast {
                source,
                action,
                revealed,
            } if source == card_id => {
                let destination = if matches!(action, crate::events::DeckCastAction::Trigger(_)) {
                    Some(&mut result.triggered_deck_casts)
                } else if is_latest {
                    Some(&mut result.deck_casts)
                } else if is_earlier {
                    Some(&mut result.earlier_deck_casts)
                } else {
                    None
                };
                if let Some(destination) = destination {
                    destination.extend(
                        revealed
                            .values()
                            .filter_map(|id| self.cards.get_by_alias(id))
                            .map(|card| card.to_lite()),
                    );
                }
            }
            PlayedPoolEvidence::Creator { actor, revealed }
            | PlayedPoolEvidence::Breakout { actor, revealed }
                if matches!(evidence, PlayedPoolEvidence::Creator { .. }) || is_earlier =>
            {
                if card_id == crate::card_id::ASTROBIOLOGIST {
                    if let Some(parent_play) = actor.astrobiologist_play {
                        let destination = if last == Some(parent_play) {
                            &mut result.played_reveals
                        } else if last.is_some_and(|(_, latest)| parent_play.1 < latest) {
                            &mut result.earlier_play_reveals
                        } else {
                            return;
                        };
                        destination.extend(
                            revealed
                                .values()
                                .filter_map(|id| self.cards.get_by_alias(id))
                                .filter(|card| card.card_type.as_deref() == Some("SPELL"))
                                .map(|card| card.to_lite()),
                        );
                        return;
                    }
                }
                if actor.displayed_source_card_id.as_deref() != Some(card_id) {
                    return;
                }
                let selections = self.cs.history.opp_shuffle_choices.get(&(entity, seq));
                let cards = revealed
                    .iter()
                    .filter(|(child, id)| {
                        let in_public_pair = card_id == "DEEP_999t3"
                            && self
                                .cs
                                .history
                                .pillar_hands
                                .get(&(entity, seq))
                                .is_some_and(|batches| {
                                    batches.keys().any(|hand| hand.contains(child))
                                });
                        !in_public_pair
                            && !selections.and_then(|batch| batch.get(*child)).is_some_and(
                                |outcome| {
                                    outcome.source == card_id
                                        && outcome.selected.as_str() == id.as_str()
                                },
                            )
                    })
                    .filter_map(|(_, id)| self.cards.get_by_alias(id))
                    .map(|card| {
                        let mut face = card.to_lite();
                        face.generation_cost =
                            crate::card_id::generates_one_mana_cards(card_id).then_some(1);
                        if actor.side == MatchSide::Opp {
                            face.generation_discount =
                                crate::card_id::permanent_generation_discount(card_id).or_else(
                                    || {
                                        (crate::card_id::discounts_only_casters_gift(card_id)
                                            && matches!(
                                                actor.action,
                                                Some(CreatorPoolAction::Play(_))
                                            ))
                                        .then_some(2)
                                    },
                                );
                        }
                        face
                    });
                match actor.action.as_ref() {
                    Some(CreatorPoolAction::Location(activation)) if activation.is_confirmed() => {
                        result.location_reveals.extend(cards);
                    }
                    Some(
                        CreatorPoolAction::Trigger(_) | CreatorPoolAction::SecretTrigger { .. },
                    ) => {
                        result.trigger_reveals.extend(cards);
                    }
                    Some(CreatorPoolAction::Play(_)) if is_latest => {
                        result.played_reveals.extend(cards);
                        return;
                    }
                    Some(CreatorPoolAction::Play(_)) if is_earlier => {
                        result.earlier_play_reveals.extend(cards);
                        return;
                    }
                    _ => return,
                }
                if latest_effect.is_none_or(|(latest, _)| seq > latest) {
                    *latest_effect = Some((seq, evidence));
                }
            }
            _ => {}
        }
    }

    pub(super) fn push_play_reveals<'a>(
        &self,
        ids: impl Iterator<Item = &'a String>,
        is_latest: bool,
        is_earlier: bool,
        result: &mut CardRelatedContext,
    ) {
        let target = if is_latest {
            &mut result.played_reveals
        } else if is_earlier {
            &mut result.earlier_play_reveals
        } else {
            return;
        };
        target.extend(
            ids.filter_map(|id| self.cards.get_by_alias(id))
                .map(|card| card.to_lite()),
        );
    }
}
