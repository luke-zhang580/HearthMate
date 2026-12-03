//! 对手出牌行的历史发现、生成池证据与揭示结果装配。

use hm_contract::types::{CardLiteVM, DynamicRelatedKind, DynamicRelatedVM, MatchSide, PoolSource};

use super::CardRelatedContext;
use crate::tracker::session::SummonedMinion;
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
        if played_row {
            if let Some(crate::tracker::session::PlayedPoolEvidence::TomeDecoded(form)) =
                played_pool
            {
                result.suppress_static_tokens = self.cards.get_by_alias(form).is_some();
            }
        }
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
            self.append_triggered_cthun_cards(card_id, last, &mut result.trigger_reveals);
        }
        (played_pool, chosen)
    }

    fn append_triggered_cthun_cards(
        &self,
        card_id: &str,
        last: Option<(i64, std::num::NonZeroI64)>,
        cards: &mut Vec<CardLiteVM>,
    ) {
        let Some((entity, play_seq)) =
            last.filter(|_| crate::card_id::delayed_cthun_source(card_id).is_some())
        else {
            return;
        };
        cards.extend(
            self.cs
                .history
                .cthun_triggers
                .iter()
                .filter(|&(&(source, trigger_seq), receipt)| {
                    source == entity
                        && trigger_seq > play_seq
                        && receipt.source == card_id
                        && self.is_opponent_controller(receipt.controller)
                })
                .flat_map(|(_, receipt)| &receipt.abilities)
                .filter_map(|id| self.cards.get_by_alias(id))
                .map(|card| card.to_lite()),
        );
    }

    pub(super) fn populate_opp_play_outcomes(
        &self,
        card_id: &str,
        latest_entity: i64,
        latest_seq: std::num::NonZeroI64,
        result: &mut CardRelatedContext,
    ) {
        if card_id == crate::card_id::GODFATHER_KAZAKUS {
            self.populate_kazakus_battlecry(latest_entity, latest_seq, result);
        }
        self.populate_hand_discoveries(card_id, (latest_entity, latest_seq), result);
        if matches!(
            crate::card_id::strip_set_prefix(card_id),
            crate::card_id::XYMOX | crate::card_id::XYMOX_INFUSED
        ) {
            for cast in self.cs.history.relic_casts.values() {
                let Some(source) = cast
                    .xymox
                    .as_ref()
                    .filter(|source| source.card_id == card_id)
                else {
                    continue;
                };
                let destination =
                    if (source.entity_id, source.play_seq) == (latest_entity, latest_seq) {
                        &mut result.played_reveals
                    } else if source.play_seq < latest_seq {
                        &mut result.earlier_play_reveals
                    } else {
                        continue;
                    };
                destination.extend(
                    self.cards
                        .get_by_alias(&cast.card_id)
                        .map(|card| card.to_lite()),
                );
            }
        }
        if matches!(card_id, "TLC_514" | "EDR_882" | "ETC_085") {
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
            let (summons, our_summons, equips, received, our_equips) =
                if (*entity, *seq) == (latest_entity, latest_seq) {
                    (
                        &mut result.played_summons,
                        &mut result.summoned_for_us,
                        &mut result.played_equips,
                        &mut result.given_to_us,
                        &mut result.equipped_for_us,
                    )
                } else if *seq < latest_seq {
                    (
                        &mut result.earlier_play_summons,
                        &mut result.earlier_summoned_for_us,
                        &mut result.earlier_play_equips,
                        &mut result.earlier_given_to_us,
                        &mut result.earlier_equipped_for_us,
                    )
                } else {
                    continue;
                };
            for (cards, destination) in [
                (&record.minions, summons),
                (&record.summoned_for_us, our_summons),
            ] {
                destination.extend(
                    cards
                        .values()
                        .filter_map(|minion| self.summoned_card(minion)),
                );
            }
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

    fn populate_hand_discoveries(
        &self,
        card_id: &str,
        latest: (i64, std::num::NonZeroI64),
        detail: &mut CardRelatedContext,
    ) {
        use crate::card_id::{
            deck_discover_copy_limit, discovers_into_hand_from_deck, strip_set_prefix,
            GRIFTAH_TRUSTED_VENDOR, POTION_BELT,
        };
        use crate::events::HandDiscoveryKind as Kind;
        if !discovers_into_hand_from_deck(card_id)
            && deck_discover_copy_limit(card_id).is_none()
            && !matches!(
                strip_set_prefix(card_id),
                GRIFTAH_TRUSTED_VENDOR | POTION_BELT
            )
        {
            return;
        }
        for (&key, record) in &self.cs.history.hand_discoveries {
            if record.source != card_id
                || !self.is_opponent_controller(record.controller)
                || (key != latest && key.1 >= latest.1)
            {
                continue;
            }
            for entry in record.cards.values() {
                if entry.kind == Kind::Counterfeit && entry.recipient != self.cs.my_player_id {
                    continue;
                }
                let card = entry
                    .card_id
                    .as_deref()
                    .and_then(|id| self.cards.get_by_alias(id))
                    .map(|card| card.to_lite());
                if entry.kind == Kind::DrawnOriginal && key == latest {
                    detail.followup_discovers.push(DynamicRelatedVM {
                        kind: DynamicRelatedKind::Drawpool,
                        title_key: Some("pop.pool_oppDraws".into()),
                        pool_source: Some(PoolSource::Deck),
                        unknown_count: card.is_none().then_some(1),
                        cards: card.into_iter().collect(),
                        ..Default::default()
                    });
                    continue;
                }
                let Some(card) = card else {
                    continue;
                };
                let destination = match (entry.kind, key == latest) {
                    (Kind::Selected, true) => &mut detail.discover_selected,
                    (Kind::Selected, false) => &mut detail.earlier_discover_selected,
                    (Kind::Counterfeit, true) => &mut detail.given_to_us,
                    (Kind::Counterfeit, false) => &mut detail.earlier_given_to_us,
                    (Kind::MixedConcoction, true) => &mut detail.played_reveals,
                    (Kind::MixedConcoction, false) => &mut detail.earlier_play_reveals,
                    (Kind::DrawnOriginal, _) => continue,
                };
                destination.push(card);
            }
        }
    }

    fn summoned_card(&self, minion: &SummonedMinion) -> Option<CardLiteVM> {
        let mut card = self.cards.get_by_alias(&minion.card_id)?.to_lite();
        card.attack = minion.attack;
        card.health = minion.health;
        Some(card)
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
                || crate::card_id::fixed_drawn_spell_product(card_id).is_some()
            {
                for (key, casts) in &self.cs.history.opp_shuffled_spell_casts {
                    let (spells, minions) = if last == Some(*key) {
                        (&mut result.deck_casts, &mut result.deck_cast_summons)
                    } else if key.1 < latest_seq {
                        (
                            &mut result.earlier_deck_casts,
                            &mut result.earlier_deck_cast_summons,
                        )
                    } else {
                        continue;
                    };
                    for (&entity, cast) in casts
                        .iter()
                        .filter(|(_, cast)| cast.source_card_id == card_id)
                    {
                        if let Some(card) = self.cards.get_by_alias(&cast.card_id) {
                            spells.push(card.to_lite());
                        }
                        let summons = cast
                            .cast_seq
                            .and_then(|seq| self.cs.history.opp_later_summons.get(&(entity, seq)));
                        if let Some(summons) = summons.filter(|s| s.source == cast.card_id) {
                            minions.extend(
                                summons
                                    .cards
                                    .values()
                                    .filter_map(|summon| self.summoned_card(summon)),
                            );
                        }
                    }
                }
            }
        }
        result.trigger_gifts = self
            .cs
            .history
            .received_trigger_gifts
            .values()
            .filter(|gift| gift.source_card == card_id)
            .filter_map(|gift| self.cards.get_by_alias(&gift.card_id))
            .map(|card| card.to_lite())
            .collect();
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
            .filter_map(|summon| self.summoned_card(summon))
            .collect();
        self.append_imp_formant_outcomes(card_id, last, result);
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

    fn append_imp_formant_outcomes(
        &self,
        card_id: &str,
        last: Option<(i64, std::num::NonZeroI64)>,
        result: &mut CardRelatedContext,
    ) {
        if !matches!(card_id, "CAP_400" | "CAP_402" | "CAP_404") {
            return;
        }
        let Some(token) = self.cards.get_by_alias(crate::card_id::IMP_FORMANT) else {
            return;
        };
        for entry in self.cs.history.imp_formants.values().filter(|entry| {
            entry.source_card_id == card_id && self.is_opponent_controller(entry.source_controller)
        }) {
            match entry.play_seq {
                Some(seq) if last == Some((entry.source, seq)) => {
                    result.discover_shuffled.push(token.to_lite());
                }
                Some(seq) if last.is_some_and(|(_, latest)| seq < latest) => {
                    result.earlier_discover_shuffled.push(token.to_lite());
                }
                None => result.trigger_reveals.push(token.to_lite()),
                Some(_) => {}
            }
            result.later_summons.extend(
                entry
                    .summoned
                    .values()
                    .filter_map(|summon| self.summoned_card(summon)),
            );
        }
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
            PlayedPoolEvidence::OrderedDraws {
                effect: crate::events::OrderedDraw::GuitarSoloist,
                batches,
            } if is_earlier && card_id == crate::card_id::GUITAR_SOLOIST => {
                result.earlier_play_reveals.extend(
                    batches
                        .values()
                        .flatten()
                        .filter_map(|slot| self.cards.get_by_alias(slot.face.as_deref()?))
                        .map(|card| card.to_lite()),
                );
            }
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
                        face.attack = form.attack;
                        face.health = form.health;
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
                if let Some((effect, parent_play)) = actor
                    .displayed_source_card_id
                    .as_deref()
                    .zip(actor.player_effect_play)
                    .filter(|(_, play)| play.card_id == card_id)
                {
                    let destination = if last == Some((parent_play.entity, parent_play.seq)) {
                        &mut result.played_reveals
                    } else if last.is_some_and(|(_, latest)| parent_play.seq < latest) {
                        &mut result.earlier_play_reveals
                    } else {
                        return;
                    };
                    destination.extend(
                        revealed
                            .values()
                            .filter_map(|id| self.player_effect_product(effect, id))
                            .map(|card| card.to_lite()),
                    );
                    return;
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
                    .filter_map(|(child, id)| {
                        let mut face = self.cards.get_by_alias(id)?.to_lite();
                        if matches!(actor.action, Some(CreatorPoolAction::Play(_)))
                            && face.card_type.as_deref() == Some("MINION")
                        {
                            face.generation_stat_bonus = crate::card_id::discover_stat_bonus(
                                card_id,
                                self.cs.meta.build_number,
                            );
                        }
                        if card_id == "ETC_083"
                            && self
                                .cs
                                .history
                                .demonic_finale_targets
                                .contains(&(entity, *child))
                        {
                            face.finale_bonus = Some([1, 2]);
                        }
                        face.generation_cost = self
                            .rules
                            .card_families()
                            .is_some_and(|f| f.generates_one_mana_cards(card_id))
                            .then_some(1);
                        if actor.side == MatchSide::Opp {
                            face.generation_discount =
                                self.permanent_generation_discount(card_id).or_else(|| {
                                    (crate::card_id::discounts_only_casters_gift(
                                        card_id,
                                        self.cs.meta.build_number,
                                    ) && matches!(actor.action, Some(CreatorPoolAction::Play(_))))
                                    .then_some(2)
                                });
                        }
                        Some(face)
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
