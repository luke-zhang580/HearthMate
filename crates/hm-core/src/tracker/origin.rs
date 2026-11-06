//! Per-occurrence provenance for non-initial-deck history. This ledger is
//! independent of the selected deck and of the mutable hand/deck debit model.

use indexmap::IndexMap;

use crate::card_id::strip_set_prefix;
use crate::cards_db::pool_filter::{GenPoolFilter, GenPoolSource};
use crate::cards_db::CardData;
use crate::events::{EntityOriginObservation, OriginCreator, OriginDefinition, PlayTargetObservation};
use crate::types::MatchSide;

use super::constructed::{ZoneEv, MAX_PLAY_TIMELINE};
use super::related::sort_gen_pool;
use super::Tracker;

const MAX_ORIGIN_ENTITIES: usize = 3000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BirthOrigin {
    #[default]
    Unknown,
    Initial(i64),
    Created,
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
    identity_uncertain: bool,
    conflicted: bool,
}

impl EntityOriginFact {
    fn observe(&mut self, entity_id: i64, observed: &EntityOriginObservation) {
        // FORGED=true cannot prove that every earlier identity change was
        // forging. Preserve the ambiguity of a cumulative transform chain.
        self.identity_uncertain |= observed.identity_changed
            || observed.transformed_from_card.is_some_and(|id| id > 0);
        let candidate = match observed.definition {
            OriginDefinition::InitialDeckObserved
                if !has_creator(&observed.creator)
                    && !has_creator(&observed.displayed_creator) =>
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
                    .is_some_and(|source| reliable_creator(entity_id, source))
                    && observed.displayed_creator.as_ref().is_none_or(|source| {
                        source.entity_id == 0 || reliable_creator(entity_id, source)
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
        // A cleared creator or a reconnect snapshot with Unknown birth does
        // not erase an earlier positive observation of this physical entity.
    }

    fn relative_to(&self, actor: i64) -> PlayOrigin {
        if actor <= 0 || self.identity_uncertain || self.conflicted {
            return PlayOrigin::Unknown;
        }
        match self.birth {
            BirthOrigin::Initial(owner) if owner == actor => PlayOrigin::Initial,
            BirthOrigin::Created => PlayOrigin::NonInitial,
            // Stolen starting cards have no common proven eligibility rule in
            // the reviewed consumers. Keep the ownership fact without guessing.
            BirthOrigin::Initial(_) | BirthOrigin::Unknown => PlayOrigin::Unknown,
        }
    }
}

fn has_creator(source: &Option<OriginCreator>) -> bool {
    source.as_ref().is_some_and(|source| source.entity_id != 0)
}

fn reliable_creator(entity_id: i64, source: &OriginCreator) -> bool {
    // HDT CreatorChanged and Firestone's original-card reinsertion exceptions,
    // pinned in origin-history-source-review/review.json (H1/F5). Requiring a
    // live physical birth in addition to this predicate is essential.
    source.entity_id > 0
        && source.entity_id != entity_id
        && source.controller > 0
        && !source.card_id.is_empty()
        && !source.zone.is_empty()
        && source.zone != "SETASIDE"
        && matches!(
            source.card_type.as_deref(),
            Some("MINION" | "SPELL" | "WEAPON" | "HERO" | "HERO_POWER" | "LOCATION" | "ENCHANTMENT")
        )
        && !matches!(
            strip_set_prefix(&source.card_id),
            "CS2_053" | "BOT_914" | "BOT_914h" | "TOY_700" | "VAC_444" | "VAC_958"
        )
}

#[derive(Debug)]
struct OriginPlay {
    entity_id: i64,
    actor: i64,
    card_id: String,
    card_type: Option<String>,
    demon: Option<bool>,
    origin: PlayOrigin,
    completion: Option<PlayTargetObservation>,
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
            completion: self.completion.as_ref().map(PlayTargetObservation::detached),
        }
    }
}

/// One bounded ledger is cloned by action checkpoints and reconnect history.
/// A default/mid-game tracker cannot establish complete match history.
#[derive(Debug, Clone, Default)]
pub(crate) struct OriginHistory {
    entities: IndexMap<i64, EntityOriginFact>,
    plays: Vec<OriginPlay>,
    complete: bool,
    observed_raw: bool,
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
    }

    fn observe(&mut self, entity_id: i64, observed: &EntityOriginObservation) {
        self.observed_raw = true;
        if entity_id <= 0 {
            self.mark_incomplete();
            return;
        }
        if self.entities.len() >= MAX_ORIGIN_ENTITIES && !self.entities.contains_key(&entity_id) {
            self.mark_incomplete();
            return;
        }
        self.entities.entry(entity_id).or_default().observe(entity_id, observed);
    }

    fn record(&mut self, play: OriginPlay) {
        if self.plays.len() >= MAX_PLAY_TIMELINE {
            self.plays.remove(0);
            self.mark_incomplete();
        }
        self.plays.push(play);
    }
}

impl Tracker {
    /// Called once before hand cleanup and before the nonempty-cardId gates in
    /// note_my_play/note_opp_play. An unnamed accepted PLAY is still evidence.
    pub(super) fn note_origin_zone(&mut self, ev: &ZoneEv) {
        if self.bg.bg_mode || ev.block_ctx.as_ref().is_some_and(|ctx| ctx.in_game_reset) {
            return;
        }
        let observed = ev.block_ctx.as_ref().and_then(|ctx| ctx.origin.as_ref());
        if let Some(observed) = observed {
            self.cs.origin_history.observe(ev.entity_id, observed);
        }
        // Legacy HAND->SECRET is still accepted by existing counters, but its
        // provenance and PLAY completion must remain unknown in this ledger.
        if ev.from != "HAND"
            || !(ev.being_played || (ev.to == "SECRET" && ev.block_ctx.is_none()))
        {
            return;
        }
        let actor = ev.from_controller.unwrap_or(ev.controller);
        let origin = self.cs.origin_history.entities.get(&ev.entity_id).map_or(
            PlayOrigin::Unknown,
            |fact| fact.relative_to(actor),
        );
        let card = self.cards.get_by_alias(&ev.card_id);
        let card_type = ev.card_type.clone().filter(|ty| !ty.is_empty() && ty != "INVALID")
            .or_else(|| card.and_then(|card| card.card_type.clone()));
        let demon = card.filter(|card| card.card_type.as_deref() == Some("MINION"))
            .map(|card| card.has_race("DEMON"));
        let completion = ev.block_ctx.as_ref().filter(|_| ev.being_played)
            .map(|ctx| ctx.play_target.clone());
        self.cs.origin_history.record(OriginPlay {
            entity_id: ev.entity_id,
            actor,
            card_id: ev.card_id.clone(),
            card_type,
            demon,
            origin,
            completion,
        });
    }

    /// Exact historical candidate identities, independent of whether the query
    /// card can trigger again (Rommath's once-per-game state remains unknown).
    pub(super) fn origin_history_cards(
        &self,
        side: MatchSide,
        query_card: &str,
        filter: &GenPoolFilter,
    ) -> Option<Vec<CardData>> {
        let history = &self.cs.origin_history;
        if self.bg.bg_mode || !history.complete || !history.observed_raw {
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
        let wanted_type = if casts { Some("SPELL") } else { filter.card_type.as_deref() };
        if casts && filter.card_type.as_deref().is_some_and(|ty| ty != "SPELL") {
            return Some(Vec::new());
        }
        let mut seen = IndexMap::new();
        for play in &history.plays {
            if play.actor > 0 && play.actor != actor {
                continue;
            }
            if play.origin == PlayOrigin::Initial
                || play.completion.as_ref().is_some_and(PlayTargetObservation::countered)
            {
                continue;
            }
            if wanted_type.zip(play.card_type.as_deref()).is_some_and(|(wanted, actual)| wanted != actual)
                || (filter.race.is_some() && play.demon == Some(false))
                || (filter.exclude_self != Some(false) && !play.card_id.is_empty()
                    && strip_set_prefix(&play.card_id) == strip_set_prefix(query_card))
            {
                continue;
            }
            if play.entity_id <= 0 || play.actor <= 0 || play.origin != PlayOrigin::NonInitial
                || (wanted_type.is_some() && play.card_type.is_none())
                || (filter.race.is_some() && play.demon.is_none())
                || play.completion.as_ref().and_then(PlayTargetObservation::get).is_none()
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
