//! Per-occurrence provenance for non-initial-deck history. This ledger is
//! independent of the selected deck and of the mutable hand/deck debit model.

use std::collections::VecDeque;

use indexmap::{IndexMap, IndexSet};

use crate::card_id::{is_the_coin, strip_set_prefix};
use crate::cards_db::pool_filter::{GenPoolFilter, GenPoolSource};
use crate::cards_db::CardData;
use crate::events::{
    EntityOriginObservation, OriginCreator, OriginDefinition, PlayResolution, PlayTargetObservation,
};
use hm_contract::types::MatchSide;

use super::constructed::{is_play_move, ZoneEv, MAX_PLAY_TIMELINE};
use super::related::sort_gen_pool;
use super::Tracker;

const MAX_ORIGIN_ENTITIES: usize = 3000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BirthOrigin {
    #[default]
    Unknown,
    Initial(i64),
    Created,
    /// Dealt straight into a hand by the game while the match was set up. The
    /// identity may stay hidden until it is played; only the coin has a
    /// settled eligibility rule.
    OpeningHand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlayOrigin {
    Initial,
    NonInitial,
    Unknown,
}

#[derive(Debug, Clone, Default)]
struct EntityOriginFact {
    birth: BirthOrigin,
    copied_for: Option<i64>,
    identity_uncertain: bool,
    conflicted: bool,
    foreign_control: bool,
    in_hand: bool,
}

#[derive(Debug, Clone)]
struct SetupDeckCopy {
    owner: i64,
    source: i64,
    card_id: Option<String>,
}

impl EntityOriginFact {
    /// `unreliable`: creators whose CREATOR reference cannot prove a live
    /// creation (`deckModel.json` `unreliableCreators`).
    fn observe(
        &mut self,
        entity_id: i64,
        observed: &EntityOriginObservation,
        opening_hand: bool,
        unreliable: &dyn Fn(&str) -> bool,
    ) {
        // FORGED=true cannot prove that every earlier identity change was
        // forging. Preserve the ambiguity of a cumulative transform chain.
        self.identity_uncertain |=
            observed.identity_changed || observed.transformed_from_card.is_some_and(|id| id > 0);
        let by_game = created_by_game(observed);
        if observed.copied_from_opponent_at_birth {
            self.copied_for = observed.initial_controller;
        }
        let candidate = match observed.definition {
            // The parser leaves opening creations unclassified; the zone move is
            // the evidence, and nothing but the game may have created the card.
            _ if opening_hand => {
                if by_game {
                    BirthOrigin::OpeningHand
                } else {
                    BirthOrigin::Unknown
                }
            }
            OriginDefinition::InitialDeckObserved
                if !has_creator(&observed.creator) && !has_creator(&observed.displayed_creator) =>
            {
                observed
                    .initial_controller
                    .filter(|pid| *pid > 0)
                    .map_or(BirthOrigin::Unknown, BirthOrigin::Initial)
            }
            OriginDefinition::LiveCreationObserved
                if observed
                    .creator
                    .as_ref()
                    .is_some_and(|source| reliable_creator(entity_id, source, unreliable))
                    && observed.displayed_creator.as_ref().is_none_or(|source| {
                        source.entity_id == 0 || reliable_creator(entity_id, source, unreliable)
                    }) =>
            {
                BirthOrigin::Created
            }
            _ => BirthOrigin::Unknown,
        };
        if candidate != BirthOrigin::Unknown {
            if self.birth == BirthOrigin::Unknown {
                self.birth = candidate;
            } else if self.birth != candidate {
                self.conflicted = true;
            }
        }
        // A hidden opening card reveals its creator only later.
        if self.birth == BirthOrigin::OpeningHand && !by_game {
            self.conflicted = true;
        }
        // A cleared creator or a reconnect snapshot with Unknown birth does
        // not erase an earlier positive observation of this physical entity.
    }

    fn note_controller(&mut self, controller: i64) {
        if let BirthOrigin::Initial(owner) = self.birth {
            self.foreign_control |= controller > 0 && controller != owner;
        }
    }

    fn relative_to(&self, actor: i64, card_id: &str) -> PlayOrigin {
        if actor <= 0 || self.identity_uncertain || self.conflicted {
            return PlayOrigin::Unknown;
        }
        match self.birth {
            BirthOrigin::Initial(owner) if owner == actor && !self.foreign_control => {
                PlayOrigin::Initial
            }
            BirthOrigin::Created => PlayOrigin::NonInitial,
            BirthOrigin::OpeningHand if is_the_coin(card_id) => PlayOrigin::NonInitial,
            // Stolen or returned starting cards and other opening cards have no
            // common proven eligibility rule in the reviewed consumers
            // (`card-support-questions.md` Q13.1).
            BirthOrigin::Initial(_) | BirthOrigin::OpeningHand | BirthOrigin::Unknown => {
                PlayOrigin::Unknown
            }
        }
    }
}

fn has_creator(source: &Option<OriginCreator>) -> bool {
    source.as_ref().is_some_and(|source| source.entity_id != 0)
}

/// An unresolved creator reference cannot be told apart from a card.
fn created_by_game(observed: &EntityOriginObservation) -> bool {
    [&observed.creator, &observed.displayed_creator]
        .into_iter()
        .all(|source| {
            source.as_ref().is_none_or(|source| {
                source.entity_id == 0 || source.card_type.as_deref() == Some("GAME")
            })
        })
}

fn reliable_creator(
    entity_id: i64,
    source: &OriginCreator,
    unreliable: &dyn Fn(&str) -> bool,
) -> bool {
    // HDT CreatorChanged and Firestone's original-card reinsertion exceptions.
    // Requiring a live physical birth in addition to this predicate is essential.
    // The excepted creators live in `deckModel.json` `unreliableCreators`.
    source.entity_id > 0
        && source.entity_id != entity_id
        && source.controller > 0
        && !source.card_id.is_empty()
        && !source.zone.is_empty()
        && source.zone != "SETASIDE"
        && matches!(
            source.card_type.as_deref(),
            Some(
                "MINION" | "SPELL" | "WEAPON" | "HERO" | "HERO_POWER" | "LOCATION" | "ENCHANTMENT"
            )
        )
        && !unreliable(&source.card_id)
}

/// Entities that are never held in a hand cannot become a recorded play. An
/// unknown type (hidden card) may still be one.
fn may_be_hand_card(card_type: Option<&str>) -> bool {
    !matches!(
        card_type,
        Some("ENCHANTMENT" | "HERO_POWER" | "PLAYER" | "GAME")
    )
}

/// Snapshots and rewinds re-create entities without dealing new cards.
fn opening_hand_creation(ev: &ZoneEv<'_>) -> bool {
    ev.from == "CREATED"
        && ev.to == "HAND"
        && (ev.setup_phase || ev.during_mulligan)
        && !ev.synthesized_snapshot
        && !ev.identity_changed
}

#[derive(Debug)]
struct OriginPlay {
    entity_id: i64,
    actor: i64,
    card_id: String,
    card_type: Option<String>,
    demon: Option<bool>,
    origin: PlayOrigin,
    completion: PlayTargetObservation,
}

impl Clone for OriginPlay {
    fn clone(&self) -> Self {
        Self {
            entity_id: self.entity_id,
            actor: self.actor,
            card_id: self.card_id.clone(),
            card_type: self.card_type.clone(),
            demon: self.demon,
            origin: self.origin,
            completion: self.completion.detached(),
        }
    }
}

/// One bounded ledger is cloned by action checkpoints and reconnect history.
/// A default/mid-game tracker cannot establish complete match history.
#[derive(Debug, Clone, Default)]
pub(crate) struct OriginHistory {
    entities: IndexMap<i64, EntityOriginFact>,
    setup_deck_copies: IndexMap<i64, SetupDeckCopy>,
    /// Starting-deck C'Thun proved by a conditional skill source, keyed by its controller.
    pub(super) starting_cthun_owners: IndexSet<i64>,
    plays: VecDeque<OriginPlay>,
    complete: bool,
    observed_raw: bool,
    /// Hand card of the current root PLAY whose play Zone has not arrived yet.
    open_play: Option<i64>,
    rolled_back: bool,
}

impl OriginHistory {
    pub(super) fn begin_game(&mut self) {
        *self = Self {
            complete: true,
            ..Self::default()
        };
    }

    pub(super) fn mark_incomplete(&mut self) {
        self.complete = false;
        self.setup_deck_copies
            .retain(|_, copy| copy.card_id.is_some());
    }

    /// An entity already in the ledger keeps being observed whatever its type
    /// becomes; `hand_card` only decides whether a new entity takes a slot.
    fn observe(
        &mut self,
        entity_id: i64,
        observed: &EntityOriginObservation,
        opening_hand: bool,
        hand_card: bool,
        unreliable: &dyn Fn(&str) -> bool,
    ) {
        self.observed_raw = true;
        if entity_id <= 0 {
            self.mark_incomplete();
            return;
        }
        if !self.entities.contains_key(&entity_id) {
            if !hand_card {
                return;
            }
            if self.entities.len() >= MAX_ORIGIN_ENTITIES {
                self.mark_incomplete();
                return;
            }
        }
        self.entities.entry(entity_id).or_default().observe(
            entity_id,
            observed,
            opening_hand,
            unreliable,
        );
    }

    fn note_zone(&mut self, entity_id: i64, zone: &str) {
        if let Some(fact) = self.entities.get_mut(&entity_id) {
            fact.in_hand = zone == "HAND";
        }
    }

    fn note_setup_deck_copy(
        &mut self,
        ev: &ZoneEv<'_>,
        observed: &EntityOriginObservation,
        birth_source: Option<i64>,
    ) {
        if let Some(source) = birth_source.filter(|_| self.entities.contains_key(&ev.entity_id)) {
            self.setup_deck_copies
                .entry(ev.entity_id)
                .or_insert(SetupDeckCopy {
                    owner: ev.controller,
                    source,
                    card_id: None,
                });
        }
        let Some(copy) = self.setup_deck_copies.get_mut(&ev.entity_id) else {
            return;
        };
        if copy.card_id.is_some()
            || ev.identity_changed
            || ev.synthesized_snapshot
            || ev.card_id.is_empty()
            || (ev.controller != copy.owner && ev.from_controller != Some(copy.owner))
            || self
                .entities
                .get(&ev.entity_id)
                .is_none_or(|fact| fact.identity_uncertain)
        {
            return;
        }
        let creators = [
            observed.creator.as_ref(),
            observed.displayed_creator.as_ref(),
        ];
        if creators
            .into_iter()
            .flatten()
            .any(|c| c.entity_id == copy.source)
            && creators
                .into_iter()
                .flatten()
                .all(|c| c.entity_id == 0 || c.entity_id == copy.source)
        {
            copy.card_id = Some(ev.card_id.to_owned());
        }
    }

    fn open_play(&mut self, entity_id: i64) {
        // A new root action starts only after the previous PLAY block ended,
        // so a play Zone still missing now was lost (D4).
        if self.open_play.take().is_some() {
            self.mark_incomplete();
        }
        if self
            .entities
            .get(&entity_id)
            .is_some_and(|fact| fact.in_hand)
        {
            self.open_play = Some(entity_id);
        }
    }

    fn note_controller(&mut self, entity_id: i64, controller: i64) {
        if let Some(fact) = self.entities.get_mut(&entity_id) {
            fact.note_controller(controller);
        }
    }

    fn record(&mut self, play: OriginPlay) {
        if self.open_play == Some(play.entity_id) {
            self.open_play = None;
        }
        if self.plays.len() >= MAX_PLAY_TIMELINE {
            self.plays.pop_front();
            self.mark_incomplete();
        }
        self.plays.push_back(play);
    }
}

impl Tracker {
    pub(super) fn note_hogger_copy_face(
        &mut self,
        controller: i64,
        source: i64,
        entity: i64,
        id: &str,
    ) {
        if let Some(face @ super::session::OpeningCopyFace::Hidden) = self
            .cs
            .history
            .hogger_copies
            .get_mut(&(controller, source))
            .and_then(|copies| copies.get_mut(&entity))
        {
            *face = super::session::OpeningCopyFace::Known(id.to_owned());
        }
    }

    pub(super) fn observed_start_deck_cards(&self, side: MatchSide) -> impl Iterator<Item = &str> {
        let actor = self.related_player_id(side);
        let history = &self.cs.history.origin_history;
        let observed_cthun = history
            .starting_cthun_owners
            .contains(&actor)
            .then_some(crate::card_id::CTHUN_EYE_OF_THE_EMPIRE);
        history
            .plays
            .iter()
            .filter_map(move |play| {
                (actor > 0
                    && play.actor == actor
                    && play.origin == PlayOrigin::Initial
                    && !play.card_id.is_empty())
                .then_some(play.card_id.as_str())
            })
            .chain(observed_cthun)
    }

    pub(super) fn observed_setup_deck_copies(&self, side: MatchSide) -> impl Iterator<Item = &str> {
        let actor = self.related_player_id(side);
        self.cs
            .history
            .origin_history
            .setup_deck_copies
            .values()
            .filter(move |copy| copy.owner == actor)
            .filter_map(|copy| copy.card_id.as_deref())
    }

    pub(super) fn confirmed_opponent_copy(&self, entity: i64, actor: i64, id: &str) -> bool {
        let history = &self.cs.history.origin_history;
        let Some(fact) = history.entities.get(&entity) else {
            return false;
        };
        if actor <= 0 || fact.identity_uncertain || fact.conflicted || fact.foreign_control {
            return false;
        }
        fact.copied_for == Some(actor)
            || history
                .setup_deck_copies
                .get(&entity)
                .is_some_and(|copy| copy.owner == actor && copy.card_id.as_deref() == Some(id))
    }

    pub(super) fn forget_unrevealed_setup_copy(&mut self, entity_id: i64) {
        let copies = &mut self.cs.history.origin_history.setup_deck_copies;
        if copies
            .get(&entity_id)
            .is_some_and(|copy| copy.card_id.is_none())
        {
            copies.swap_remove(&entity_id);
        }
    }

    /// A currently tracked card can use its own positive evidence even if
    /// the full historical timeline was not observed.
    pub(super) fn proven_noninitial(&self, entity: i64, owner: i64, id: &str) -> bool {
        self.cs
            .history
            .origin_history
            .entities
            .get(&entity)
            .is_some_and(|fact| fact.relative_to(owner, id) == PlayOrigin::NonInitial)
    }

    /// Called once before hand cleanup and before the nonempty-cardId gates in
    /// note_my_play/note_opp_play. An unnamed accepted PLAY is still evidence.
    pub(super) fn note_origin_zone(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode || ev.block_ctx.in_game_reset {
            return;
        }
        if let Some(observed) = &ev.block_ctx.origin {
            let hand_card = may_be_hand_card(self.origin_card_type(ev).as_deref());
            let setup_source = if ev.setup_phase
                && ev.from == "CREATED"
                && ev.to == "DECK"
                && !ev.synthesized_snapshot
                && ev.controller > 0
                && ev.block_ctx.block_controller == ev.controller
                && ev
                    .block_ctx
                    .draw_source_card_id
                    .as_deref()
                    .is_some_and(|id| self.rules.copies_deck_at_setup(id))
            {
                ev.block_ctx
                    .block_source_entity
                    .filter(|&id| id > 0 && id != ev.entity_id)
            } else {
                None
            };
            let history = &mut self.cs.history.origin_history;
            history.observe(
                ev.entity_id,
                observed,
                opening_hand_creation(ev),
                hand_card,
                &|id| self.rules.unreliable_creator(id),
            );
            // These effects create only copies of an opponent's card. The
            // original deck/hand entity can stay hidden throughout resolution.
            if ev.from == "CREATED"
                && !ev.synthesized_snapshot
                && observed.definition == OriginDefinition::LiveCreationObserved
                && observed.initial_controller == Some(ev.controller)
                && ev.block_ctx.block_controller == ev.controller
                && observed.creator.as_ref().is_some_and(|c| {
                    c.controller == ev.controller
                        && Some(c.entity_id) == ev.block_ctx.block_source_entity
                        && observed
                            .displayed_creator
                            .as_ref()
                            .is_none_or(|d| d.entity_id == 0 || d.entity_id == c.entity_id)
                        && matches!(
                            crate::card_id::strip_set_prefix(&c.card_id),
                            "UNG_032" | "EX1_193" | "EX1_339" | "CS2_003"
                        )
                })
            {
                if let Some(fact) = history.entities.get_mut(&ev.entity_id) {
                    fact.copied_for = Some(ev.controller);
                }
            }
            history.note_setup_deck_copy(ev, observed, setup_source);
            // An initially hidden duplicate can reveal itself on a later draw or play.
            // Bind its face to both physical entities before amending the opening result.
            if !self.cs.history.hogger_copies.is_empty()
                && !ev.synthesized_snapshot
                && !ev.identity_changed
                && !ev.card_id.is_empty()
                && (ev.from == "DECK" || is_play_move(ev))
                && ev
                    .from_controller
                    .is_none_or(|owner| owner == ev.controller)
                && history
                    .entities
                    .get(&ev.entity_id)
                    .is_some_and(|fact| !fact.identity_uncertain && !fact.conflicted)
            {
                if let Some(source) = observed.creator.as_ref().filter(|c| {
                    c.card_id == crate::card_id::CHAINBREAKER_HOGGER
                        && c.controller == ev.controller
                        && observed
                            .displayed_creator
                            .as_ref()
                            .is_none_or(|d| d.entity_id == 0 || d.entity_id == c.entity_id)
                }) {
                    self.note_hogger_copy_face(
                        ev.controller,
                        source.entity_id,
                        ev.entity_id,
                        ev.card_id,
                    );
                }
            }
        }
        self.cs
            .history
            .origin_history
            .note_zone(ev.entity_id, ev.to);
        if is_play_move(ev) {
            self.record_origin_play(ev);
        }
        // A play landing on the other side is judged for its actor above.
        for controller in [Some(ev.controller), ev.from_controller]
            .into_iter()
            .flatten()
        {
            self.note_origin_controller(ev.entity_id, controller);
        }
    }

    /// Also the entry for a standalone ControlChange: a starting card held by
    /// anyone but its owner stays unproven after it is returned
    /// (`card-support-questions.md` Q13.1).
    pub(super) fn note_origin_controller(&mut self, entity_id: i64, controller: i64) {
        if !self.bg.bg_mode {
            self.cs
                .history
                .origin_history
                .note_controller(entity_id, controller);
        }
    }

    /// Entry for the parser's root PLAY checkpoint, after the action snapshot
    /// is taken. A played minion's Zone is deferred to BLOCK_END; until it
    /// arrives the history lacks this action.
    pub(super) fn note_origin_play_opened(&mut self, entity_id: i64) {
        if !self.bg.bg_mode {
            self.cs.history.origin_history.open_play(entity_id);
        }
    }

    /// Entry for ActionRollback, after the action snapshot is restored. The
    /// parser emits it right before the Rewind of the same GAME_RESET block.
    pub(super) fn note_origin_rollback(&mut self) {
        self.cs.history.origin_history.rolled_back = true;
    }

    /// A GAME_RESET the parser could not match to the last action undoes a
    /// branch whose plays stay recorded, while its inverse Zone moves are
    /// skipped above.
    pub(super) fn note_origin_rewind(&mut self, source: &str) {
        let rolled_back = std::mem::take(&mut self.cs.history.origin_history.rolled_back);
        if source == "GAME_RESET" && !rolled_back {
            self.cs.held_school_spells.clear();
            self.cs.school_holders_at_play = None;
            self.cs.history.origin_history.mark_incomplete();
        }
    }

    fn origin_card_type(&self, ev: &ZoneEv<'_>) -> Option<String> {
        ev.card_type
            .filter(|ty| !ty.is_empty() && *ty != "INVALID")
            .map(str::to_owned)
            .or_else(|| {
                self.cards
                    .get_by_alias(ev.card_id)
                    .and_then(|card| card.card_type.clone())
            })
    }

    fn record_origin_play(&mut self, ev: &ZoneEv<'_>) {
        let actor = ev.from_controller.unwrap_or(ev.controller);
        let origin = self
            .cs
            .history
            .origin_history
            .entities
            .get(&ev.entity_id)
            .map_or(PlayOrigin::Unknown, |fact| {
                fact.relative_to(actor, ev.card_id)
            });
        let card = self.cards.get_by_alias(ev.card_id);
        let card_type = self.origin_card_type(ev);
        let demon = card
            .filter(|card| card.card_type.as_deref() == Some("MINION"))
            .map(|card| card.has_race("DEMON"));
        self.cs.history.origin_history.record(OriginPlay {
            entity_id: ev.entity_id,
            actor,
            card_id: ev.card_id.to_owned(),
            card_type,
            demon,
            origin,
            completion: ev.block_ctx.play_target.clone(),
        });
    }

    /// Exact historical candidate identities, independent of whether the query
    /// card can trigger again: `dynamic_related_for` already hides the pool once
    /// `once_per_game_used` confirms that side used it.
    pub(super) fn origin_history_cards(
        &self,
        side: MatchSide,
        query_card: &str,
        filter: &GenPoolFilter,
    ) -> Option<Vec<CardData>> {
        self.origin_history_cards_until(side, query_card, filter, None)
    }

    pub(super) fn archimonde_demons_before_play(&self, ev: &ZoneEv<'_>) -> Option<Box<[String]>> {
        if ev.block_ctx.in_game_reset {
            return None;
        }
        let filter = self.rules.gen_pool_of(ev.card_id)?;
        self.origin_history_cards_until(MatchSide::Opp, ev.card_id, filter, Some(ev.entity_id))
            .map(|cards| cards.into_iter().map(|card| card.id).collect())
    }

    fn origin_history_cards_until(
        &self,
        side: MatchSide,
        query_card: &str,
        filter: &GenPoolFilter,
        before_play: Option<i64>,
    ) -> Option<Vec<CardData>> {
        let history = &self.cs.history.origin_history;
        if self.bg.bg_mode
            || !history.complete
            || !history.observed_raw
            || history.open_play.is_some()
        {
            return None;
        }
        let casts = match filter.source? {
            GenPoolSource::Cast | GenPoolSource::OppCast => true,
            GenPoolSource::Played | GenPoolSource::OppPlayed => false,
            _ => return None,
        };
        // Only the reviewed three-family shape is supported. Do not silently
        // apply an unfamiliar predicate using today's mutable entity state.
        let mut rest = filter.clone();
        rest.not_in_initial_deck = None;
        rest.source = None;
        rest.card_type = None;
        rest.race = None;
        rest.exclude_self = None;
        rest.any_class = None;
        if rest != GenPoolFilter::default()
            || filter.race.as_deref().is_some_and(|race| race != "DEMON")
        {
            return None;
        }
        let actor = self.related_player_id(side);
        if actor <= 0 {
            return None;
        }
        let prior_plays = if let Some(entity) = before_play {
            // The play was just recorded by note_origin_zone. Skip this
            // occurrence while keeping earlier plays of the same entity.
            let play = history.plays.back()?;
            if play.entity_id != entity || play.actor != actor || play.card_id != query_card {
                return None;
            }
            history.plays.len() - 1
        } else {
            history.plays.len()
        };
        let wanted_type = if casts {
            Some("SPELL")
        } else {
            filter.card_type.as_deref()
        };
        if casts && filter.card_type.as_deref().is_some_and(|ty| ty != "SPELL") {
            return Some(Vec::new());
        }
        let mut seen = IndexMap::new();
        for play in history.plays.iter().take(prior_plays) {
            if play.actor > 0 && play.actor != actor {
                continue;
            }
            let resolution = play.completion.resolution();
            if play.origin == PlayOrigin::Initial
                || matches!(
                    resolution,
                    PlayResolution::Sealed {
                        countered: true,
                        ..
                    }
                )
            {
                continue;
            }
            if wanted_type
                .zip(play.card_type.as_deref())
                .is_some_and(|(wanted, actual)| wanted != actual)
                || (filter.race.is_some() && play.demon == Some(false))
                || (filter.exclude_self != Some(false)
                    && !play.card_id.is_empty()
                    && strip_set_prefix(&play.card_id) == strip_set_prefix(query_card))
            {
                continue;
            }
            if play.entity_id <= 0
                || play.actor <= 0
                || play.origin != PlayOrigin::NonInitial
                || (wanted_type.is_some() && play.card_type.is_none())
                || (filter.race.is_some() && play.demon.is_none())
                // Pending may still be countered; Abandoned never resolves.
                || !matches!(resolution, PlayResolution::Sealed { .. })
                || play.card_id.is_empty()
            {
                return None;
            }
            let card = self.cards.get_by_alias(&play.card_id)?;
            seen.insert(card.id.clone(), card.clone());
        }
        Some(sort_gen_pool(seen.into_values().collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{PlayTarget, PowerEvent};
    use crate::log::power::PowerLogParser;
    use crate::test_support::scenario;

    fn source(entity_id: i64, card_id: &str, card_type: &str, zone: &str) -> Option<OriginCreator> {
        Some(OriginCreator {
            entity_id,
            card_id: card_id.into(),
            card_type: Some(card_type.into()),
            zone: zone.into(),
            controller: 1,
        })
    }

    fn deck(owner: i64) -> EntityOriginObservation {
        EntityOriginObservation {
            definition: OriginDefinition::InitialDeckObserved,
            initial_controller: Some(owner),
            ..EntityOriginObservation::default()
        }
    }

    fn live(creator: Option<OriginCreator>) -> EntityOriginObservation {
        EntityOriginObservation {
            definition: OriginDefinition::LiveCreationObserved,
            initial_controller: Some(1),
            creator,
            ..EntityOriginObservation::default()
        }
    }

    fn unclassified(creator: Option<OriginCreator>) -> EntityOriginObservation {
        EntityOriginObservation {
            creator,
            ..EntityOriginObservation::default()
        }
    }

    /// 仓库规则表：不可信创建者的例外（视界术 / 威兹班 / 规划狂人 / 进化融合怪）从
    /// `deckModel.json` 的 `unreliableCreators` 读，这里就按真表判。
    fn repo_rules() -> crate::rules::RuleSet {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules");
        let rules = crate::rules::RuleSet::load(&dir);
        assert!(
            rules.rule_data_issues().is_empty(),
            "{:?}",
            rules.rule_data_issues()
        );
        rules
    }

    fn fact(steps: &[(EntityOriginObservation, bool)]) -> EntityOriginFact {
        use crate::tracker::rules_api::RulesProvider as _;
        let rules = repo_rules();
        let unreliable = |id: &str| rules.unreliable_creator(id);
        let mut fact = EntityOriginFact::default();
        for (observed, opening_hand) in steps {
            fact.observe(10, observed, *opening_hand, &unreliable);
        }
        fact
    }

    fn play(entity_id: i64, completion: PlayTargetObservation) -> OriginPlay {
        OriginPlay {
            entity_id,
            actor: 1,
            card_id: "M_GEN".into(),
            card_type: Some("MINION".into()),
            demon: Some(false),
            origin: PlayOrigin::NonInitial,
            completion,
        }
    }

    #[test]
    fn starting_cards_are_initial_only_while_the_owner_keeps_them() {
        let mut owned = fact(&[(deck(1), false)]);
        assert_eq!(owned.relative_to(1, "X"), PlayOrigin::Initial);
        assert_eq!(owned.relative_to(2, "X"), PlayOrigin::Unknown, "stolen");
        owned.note_controller(1);
        owned.note_controller(0);
        assert_eq!(owned.relative_to(1, "X"), PlayOrigin::Initial);
        owned.note_controller(2);
        assert_eq!(owned.relative_to(1, "X"), PlayOrigin::Unknown, "returned");
        let with_creator = EntityOriginObservation {
            creator: source(30, "C", "MINION", "PLAY"),
            ..deck(1)
        };
        let ownerless = EntityOriginObservation {
            initial_controller: None,
            ..deck(1)
        };
        for observed in [with_creator, ownerless] {
            assert_eq!(
                fact(&[(observed, false)]).relative_to(1, "X"),
                PlayOrigin::Unknown
            );
        }
    }

    #[test]
    fn creation_needs_a_reliable_live_creator() {
        let minion = source(30, "C", "MINION", "PLAY");
        let created = fact(&[(live(minion.clone()), false)]);
        assert_eq!(created.relative_to(1, "X"), PlayOrigin::NonInitial);
        assert_eq!(created.relative_to(2, "X"), PlayOrigin::NonInitial);
        assert_eq!(created.relative_to(0, "X"), PlayOrigin::Unknown);
        let mut moved = created.clone();
        moved.note_controller(2);
        assert_eq!(moved.relative_to(1, "X"), PlayOrigin::NonInitial);
        for creator in [
            None,
            source(0, "", "", ""),
            source(1, "", "GAME", "PLAY"),
            source(10, "C", "MINION", "PLAY"),
            source(30, "C", "MINION", "SETASIDE"),
            source(30, "C", "PLAYER", "PLAY"),
            source(30, "", "MINION", "PLAY"),
            // `deckModel.json` `unreliableCreators`：六张都不能证明本局生成
            source(30, "CORE_CS2_053", "SPELL", "PLAY"),
            source(30, "BOT_914", "MINION", "PLAY"),
            source(30, "BOT_914h", "HERO", "PLAY"),
            source(30, "TOY_700", "MINION", "PLAY"),
            source(30, "VAC_444", "MINION", "PLAY"),
            source(30, "VAC_958", "MINION", "PLAY"),
        ] {
            let birth = fact(&[(live(creator.clone()), false)]);
            assert_eq!(
                birth.relative_to(1, "X"),
                PlayOrigin::Unknown,
                "{creator:?}"
            );
        }
        let far_sight = EntityOriginObservation {
            displayed_creator: source(31, "CS2_053", "SPELL", "PLAY"),
            ..live(minion.clone())
        };
        let cleared = EntityOriginObservation {
            displayed_creator: source(0, "", "", ""),
            ..live(minion)
        };
        assert_eq!(
            fact(&[(far_sight, false)]).relative_to(1, "X"),
            PlayOrigin::Unknown
        );
        assert_eq!(
            fact(&[(cleared, false)]).relative_to(1, "X"),
            PlayOrigin::NonInitial
        );
    }

    #[test]
    fn the_opening_deal_proves_only_the_coin() {
        let game = source(1, "", "GAME", "PLAY");
        for dealt in [None, game.clone(), source(0, "", "", "")] {
            let coin = fact(&[(unclassified(dealt), true)]);
            for id in ["GAME_005", "CORE_GAME_005", "TLC_COIN2", "JAIL_EVENT_COIN"] {
                assert_eq!(coin.relative_to(1, id), PlayOrigin::NonInitial, "{id}");
                assert_eq!(coin.relative_to(2, id), PlayOrigin::NonInitial, "{id}");
            }
            for id in ["", "GAME_005e", "CS2_029"] {
                assert_eq!(coin.relative_to(1, id), PlayOrigin::Unknown, "{id}");
            }
        }
        // A hidden coin shows its creator only when it is played.
        let revealed = fact(&[
            (unclassified(None), true),
            (unclassified(game.clone()), false),
        ]);
        assert_eq!(revealed.relative_to(2, "TLC_COIN2"), PlayOrigin::NonInitial);
        let card = source(30, "C", "MINION", "PLAY");
        let unresolved = Some(OriginCreator {
            entity_id: 99,
            ..OriginCreator::default()
        });
        for steps in [
            vec![(unclassified(card.clone()), true)],
            vec![(unclassified(unresolved), true)],
            vec![(unclassified(None), true), (unclassified(card), false)],
            vec![(live(game.clone()), false)],
            vec![(unclassified(game.clone()), false)],
            vec![(unclassified(game), true), (deck(1), false)],
        ] {
            assert_eq!(
                fact(&steps).relative_to(1, "GAME_005"),
                PlayOrigin::Unknown,
                "{steps:?}"
            );
        }
    }

    #[test]
    fn identity_changes_and_conflicting_births_stay_unknown() {
        let minion = source(30, "C", "MINION", "PLAY");
        let changed = EntityOriginObservation {
            identity_changed: true,
            ..EntityOriginObservation::default()
        };
        let forged = EntityOriginObservation {
            transformed_from_card: Some(7),
            forged: Some(true),
            ..deck(1)
        };
        let reverted = EntityOriginObservation {
            transformed_from_card: None,
            forged: Some(false),
            ..deck(1)
        };
        for steps in [
            vec![(deck(1), false), (changed.clone(), false)],
            vec![(live(minion.clone()), false), (changed, false)],
            vec![(forged, false), (reverted, false)],
            vec![(deck(1), false), (live(minion.clone()), false)],
            vec![(deck(1), false), (deck(2), false)],
        ] {
            assert_eq!(
                fact(&steps).relative_to(1, "X"),
                PlayOrigin::Unknown,
                "{steps:?}"
            );
        }
        // Later evidence-free observations keep the first positive birth.
        let kept = fact(&[(live(minion), false), (unclassified(None), false)]);
        assert_eq!(kept.relative_to(1, "X"), PlayOrigin::NonInitial);
    }

    #[test]
    fn ledger_bounds_mark_the_history_incomplete() {
        let mut history = OriginHistory::default();
        assert!(
            !history.complete,
            "a default ledger never covers a whole match"
        );
        history.begin_game();
        history.observe(0, &deck(1), false, true, &|_| false);
        assert!(!history.complete && history.observed_raw);

        history.begin_game();
        let cap = i64::try_from(MAX_ORIGIN_ENTITIES).unwrap();
        for id in 1..=cap {
            history.observe(id, &deck(1), false, true, &|_| false);
        }
        history.observe(cap, &deck(1), false, true, &|_| false);
        history.observe(cap + 1, &deck(1), false, false, &|_| false);
        assert!(history.complete);
        history.observe(cap + 1, &deck(1), false, true, &|_| false);
        assert!(!history.complete);
        assert_eq!(history.entities.len(), MAX_ORIGIN_ENTITIES);

        history.begin_game();
        let last = i64::try_from(MAX_PLAY_TIMELINE).unwrap();
        let sealed = || PlayTargetObservation::completed(false);
        for id in 1..=last {
            history.record(play(id, sealed()));
        }
        assert!(history.complete);
        history.record(play(last + 1, sealed()));
        assert!(!history.complete);
        assert_eq!(history.plays.len(), MAX_PLAY_TIMELINE);
        assert_eq!(history.plays.front().map(|p| p.entity_id), Some(2));
        assert_eq!(history.plays.back().map(|p| p.entity_id), Some(last + 1));
    }

    #[test]
    fn snapshots_detach_play_completion() {
        let mut history = OriginHistory::default();
        history.begin_game();
        let completion = PlayTargetObservation::pending(PlayTarget::Unknown);
        history.record(play(5, completion.clone()));
        let snapshot = history.clone();
        completion.seal(true);
        let state =
            |history: &OriginHistory| history.plays.front().map(|p| p.completion.resolution());
        assert_eq!(
            state(&history),
            Some(PlayResolution::Sealed {
                target: PlayTarget::Unknown,
                countered: true
            })
        );
        assert_eq!(state(&snapshot), Some(PlayResolution::Abandoned));
    }

    #[test]
    fn only_entities_a_hand_can_hold_take_a_ledger_slot() {
        let mut history = OriginHistory::default();
        history.begin_game();
        history.observe(5, &deck(1), false, false, &|_| false);
        assert!(history.entities.is_empty() && history.observed_raw);
        history.observe(5, &deck(1), false, true, &|_| false);
        // A later non-hand type keeps the facts already proven for the entity.
        history.observe(
            5,
            &live(source(30, "C", "MINION", "PLAY")),
            false,
            false,
            &|_| false,
        );
        let fact = history
            .entities
            .get(&5)
            .map(|fact| fact.relative_to(1, "X"));
        assert_eq!(fact, Some(PlayOrigin::Unknown), "conflicting births");
        assert!(history.complete);
        for (card_type, kept) in [
            (Some("ENCHANTMENT"), false),
            (Some("HERO_POWER"), false),
            (Some("PLAYER"), false),
            (Some("GAME"), false),
            (None, true),
            (Some("MINION"), true),
            (Some("HERO"), true),
            (Some("LOCATION"), true),
        ] {
            assert_eq!(may_be_hand_card(card_type), kept, "{card_type:?}");
        }
    }

    fn ra_den() -> GenPoolFilter {
        GenPoolFilter {
            source: Some(GenPoolSource::Played),
            card_type: Some("MINION".into()),
            not_in_initial_deck: Some(true),
            any_class: Some(true),
            exclude_self: Some(true),
            ..GenPoolFilter::default()
        }
    }

    /// Opening deal of starting minion 4, then generated minion 81 played.
    fn game() -> (Tracker, PowerLogParser) {
        let cards = [("M_INIT", 1), ("M_GEN", 2), ("GEN_SRC", 3)]
            .map(|(id, dbf)| scenario::card(id, dbf, "MINION"));
        // 挂仓库规则表：没有 `deckModel.json` 时所有创建者都按不可信，这里验的是账本本身
        let mut t =
            scenario::ready(scenario::empty(cards.into())).with_rules(Box::new(repo_rules()));
        let mut p = PowerLogParser::new();
        let head = scenario::header(&mut p);
        t.feed_power_events(&head, false, true);
        let local = PowerEvent::LocalPlayer {
            player_id: 1,
            name: None,
        };
        t.feed_power_events(&[local], false, true);
        scenario::power(
            &mut p,
            &mut t,
            "+4\n:z=DECK\n:p=1\n~4 M_INIT\n:t=M\n:z=HAND\n@1 STEP=BEGIN_MULLIGAN\n\
             @1 STEP=MAIN_READY\n+80 GEN_SRC\n:t=M\n:p=1\n:z=PLAY\n>POWER 80 0\n\
             +81 M_GEN\n:t=M\n:p=1\n:z=HAND\n:CREATOR=80\n.\n>PLAY 81 0\n@81 z=PLAY\n.",
            usize::MAX,
        );
        (t, p)
    }

    #[test]
    fn standalone_control_changes_hide_a_returned_starting_card() {
        for round_trip in [false, true] {
            let (mut t, mut p) = game();
            if round_trip {
                t.note_origin_controller(4, 2);
                t.note_origin_controller(4, 1);
            }
            scenario::power(&mut p, &mut t, ">PLAY 4 0\n@4 z=PLAY\n.", usize::MAX);
            let got = t.origin_history_cards(MatchSide::Me, "TTN_481", &ra_den());
            let want = (!round_trip).then(|| vec!["M_GEN".to_owned()]);
            assert_eq!(
                got.map(|cards| cards.into_iter().map(|c| c.id).collect()),
                want
            );
        }
    }

    #[test]
    fn only_the_reviewed_filter_shape_is_answered() {
        let (t, _) = game();
        let ask = |filter: GenPoolFilter| {
            t.origin_history_cards(MatchSide::Me, "TTN_481", &filter)
                .map(|cards| cards.len())
        };
        assert_eq!(ask(ra_den()), Some(1));
        let demons = GenPoolFilter {
            race: Some("DEMON".into()),
            ..ra_den()
        };
        assert_eq!(ask(demons), Some(0));
        let mismatched_cast = GenPoolFilter {
            source: Some(GenPoolSource::Cast),
            ..ra_den()
        };
        assert_eq!(ask(mismatched_cast), Some(0));
        for filter in [
            GenPoolFilter {
                race: Some("BEAST".into()),
                ..ra_den()
            },
            GenPoolFilter {
                cost: Some(3),
                ..ra_den()
            },
            GenPoolFilter {
                source: Some(GenPoolSource::Collectible),
                ..ra_den()
            },
            GenPoolFilter {
                source: None,
                ..ra_den()
            },
        ] {
            assert_eq!(ask(filter.clone()), None, "{filter:?}");
        }
    }

    #[test]
    fn open_plays_keep_the_pool_unknown_until_their_zone_arrives() {
        let (mut t, mut p) = game();
        let ask = |t: &Tracker| {
            t.origin_history_cards(MatchSide::Me, "TTN_481", &ra_den())
                .map(|cards| cards.len())
        };
        scenario::power(
            &mut p,
            &mut t,
            ">POWER 80 0\n+82 M_GEN\n:t=M\n:p=1\n:z=HAND\n:CREATOR=80\n.",
            usize::MAX,
        );
        // Hero powers and locations act from PLAY: no play Zone is awaited.
        scenario::power(&mut p, &mut t, ">PLAY 80 0\n.", usize::MAX);
        assert_eq!(ask(&t), Some(1));
        scenario::power(&mut p, &mut t, ">PLAY 82 0\n@82 z=PLAY", usize::MAX);
        assert_eq!(ask(&t), None, "the minion Zone waits for BLOCK_END");
        scenario::power(&mut p, &mut t, ".", usize::MAX);
        assert_eq!(ask(&t), Some(1));
        assert!(t.cs.history.origin_history.complete);
        // The next root action proves that the open play's Zone was lost.
        t.note_origin_play_opened(4);
        assert_eq!(ask(&t), None);
        t.note_origin_play_opened(80);
        assert_eq!(ask(&t), None);
        assert!(!t.cs.history.origin_history.complete);
    }

    #[test]
    fn only_a_game_reset_matched_to_the_last_action_keeps_the_history() {
        let played = ">POWER 80 0\n+82 M_GEN\n:t=M\n:p=1\n:z=HAND\n:CREATOR=80\n.\n\
                      >PLAY 82 0\n@82 z=PLAY\n.\n";
        for chunk in [1, usize::MAX] {
            for (actor, kept) in [(82, true), (99, false)] {
                let (mut t, mut p) = game();
                scenario::power(&mut p, &mut t, played, chunk);
                scenario::power(
                    &mut p,
                    &mut t,
                    &format!(">GAME_RESET {actor} 0\n.\n"),
                    chunk,
                );
                let got = t
                    .origin_history_cards(MatchSide::Me, "TTN_481", &ra_den())
                    .map(|cards| cards.len());
                assert_eq!(
                    (t.cs.history.origin_history.complete, got.is_some()),
                    (kept, kept),
                    "actor {actor}, chunk {chunk}"
                );
            }
        }
    }

    #[test]
    fn unresolved_plays_keep_the_pool_unknown() {
        let pending = PlayTargetObservation::pending(PlayTarget::NoTarget);
        let abandoned = PlayTargetObservation::pending(PlayTarget::NoTarget);
        abandoned.abandon();
        let countered = PlayTargetObservation::completed(true);
        for (completion, want) in [(pending, None), (abandoned, None), (countered, Some(1))] {
            let (mut t, _) = game();
            t.cs.history.origin_history.record(play(82, completion));
            assert_eq!(
                t.origin_history_cards(MatchSide::Me, "TTN_481", &ra_den())
                    .map(|cards| cards.len()),
                want
            );
        }
    }
}
