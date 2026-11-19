//! Commander Beatrix joins ten copies of the same sideboard minion to her owner's deck.
use std::borrow::Cow;

use hm_contract::types::{
    DeckKnownSource, DynamicRelatedBranchVM, DynamicRelatedKind, DynamicRelatedVM,
    HighlightTargetVM, HighlightTargetZone, HighlightVM, MatchSide,
};
use indexmap::IndexMap;

use super::{session::DeckKnownEntry, Tracker};
use crate::{card_id, cards_db::CardData};

#[derive(Debug, Clone)]
pub(super) struct BeatrixBatch {
    pub(super) owner: i64,
    copies: IndexMap<i64, SideboardCopy>,
}

#[derive(Debug, Clone)]
struct SideboardCopy {
    original_face: Option<String>,
    in_deck: bool,
    unchanged: bool,
}

impl BeatrixBatch {
    pub(super) fn lose_live_positions(&mut self) {
        // Retain the selection and historical faces across a reconnect. A missing transform or
        // zone event makes the old entity's current face and position unsafe to project.
        for copy in self.copies.values_mut() {
            copy.in_deck = false;
            copy.unchanged = false;
        }
    }
}

impl Tracker {
    pub(super) fn record_beatrix_batch(
        &mut self,
        source: i64,
        owner: i64,
        entries: &[(i64, Option<String>)],
    ) {
        if source <= 0 || owner <= 0 || entries.is_empty() {
            return;
        }
        let batch = self
            .cs
            .history
            .beatrix_batches
            .entry(source)
            .or_insert_with(|| BeatrixBatch {
                owner,
                copies: IndexMap::new(),
            });
        if batch.owner != owner {
            return;
        }
        for (id, original_face) in entries {
            batch.copies.entry(*id).or_insert_with(|| SideboardCopy {
                original_face: original_face.clone(),
                in_deck: true,
                unchanged: true,
            });
        }
    }

    pub(super) fn reveal_beatrix_copy(&mut self, source: i64, owner: i64, entity: i64, face: &str) {
        if let Some(copy) = self
            .cs
            .history
            .beatrix_batches
            .get_mut(&source)
            .filter(|batch| batch.owner == owner)
            .and_then(|batch| batch.copies.get_mut(&entity))
            .filter(|copy| copy.unchanged && copy.original_face.is_none())
        {
            copy.original_face = Some(face.to_owned());
        }
    }

    pub(super) fn move_beatrix_copy(
        &mut self,
        entity: i64,
        owner: i64,
        zone: &str,
        invalidated: bool,
    ) {
        for batch in self.cs.history.beatrix_batches.values_mut() {
            if let Some(copy) = batch.copies.get_mut(&entity) {
                copy.unchanged &= !invalidated && owner == batch.owner;
                copy.in_deck = copy.unchanged && zone == "DECK";
            }
        }
    }

    pub(super) fn check_beatrix_creator(&mut self, entity: i64, creator: i64) {
        if creator <= 0 {
            return;
        }
        for (&source, batch) in &mut self.cs.history.beatrix_batches {
            if source != creator {
                if let Some(copy) = batch.copies.get_mut(&entity) {
                    copy.unchanged = false;
                    copy.in_deck = false;
                }
            }
        }
    }

    fn beatrix_batch(&self, owner: i64, source: Option<i64>) -> Option<&BeatrixBatch> {
        if let Some(entity) = source {
            return self
                .cs
                .history
                .beatrix_batches
                .get(&entity)
                .filter(|batch| batch.owner == owner);
        }
        let mut batches = self
            .cs
            .history
            .beatrix_batches
            .values()
            .filter(|batch| batch.owner == owner);
        let first = batches.next()?;
        batches.next().is_none().then_some(first)
    }

    fn beatrix_choice(&self, side: MatchSide, batch: Option<&BeatrixBatch>) -> Option<&CardData> {
        if let Some(batch) = batch {
            let mut seen = batch
                .copies
                .values()
                .filter_map(|copy| copy.original_face.as_deref());
            if let Some(first) = seen.next() {
                return seen
                    .all(|id| card_id::strip_set_prefix(id) == card_id::strip_set_prefix(first))
                    .then(|| self.cards.get_by_alias(first))
                    .flatten();
            }
        }
        if hm_contract::game_type::is_arena_type(self.cs.meta.game_type.as_deref()) {
            return self.cards.get_by_alias(card_id::CAPTURED_ARCHMAGE);
        }
        let selected = match side {
            MatchSide::Me => self
                .cards
                .get_by_alias(card_id::COMMANDER_BEATRIX)
                .and_then(|card| self.sideboards.get(&card.dbf_id))
                .filter(|entries| entries.len() == 1)
                .and_then(|entries| {
                    entries
                        .first()
                        .filter(|(_, count)| **count > 0)
                        .map(|(id, _)| *id)
                }),
            MatchSide::Opp => self.cs.history.opp_beatrix_selection,
        };
        if let Some(dbf) = selected {
            return self
                .cards
                .get_by_dbf(dbf)
                .filter(|c| c.card_type.as_deref() == Some("MINION") && c.cost == 2);
        }
        None
    }

    pub(super) fn beatrix_hand_face(&self, entity: i64) -> Option<&str> {
        if self.cs.history.beatrix_batches.is_empty() {
            return None;
        }
        let owner = self.related_player_id(MatchSide::Opp);
        let batch = self.cs.history.beatrix_batches.values().find(|batch| {
            batch.owner == owner
                && batch
                    .copies
                    .get(&entity)
                    .is_some_and(|copy| copy.unchanged && !copy.in_deck)
        })?;
        self.beatrix_choice(MatchSide::Opp, Some(batch))
            .map(|card| card.id.as_str())
    }

    pub(super) fn beatrix_deck_faces(
        &self,
        side: MatchSide,
    ) -> impl Iterator<Item = (i64, &CardData)> {
        let owner = if self.cs.history.beatrix_batches.is_empty() {
            0
        } else {
            self.related_player_id(side)
        };
        let known = match side {
            MatchSide::Me => &self.cs.history.deck_known.mine,
            MatchSide::Opp => &self.cs.history.deck_known.opp,
        };
        self.cs
            .history
            .beatrix_batches
            .values()
            .filter(move |batch| batch.owner == owner)
            .flat_map(move |batch| {
                let selected = self.beatrix_choice(side, Some(batch));
                batch.copies.iter().filter_map(move |(&entity, copy)| {
                    selected
                        .filter(|_| copy.in_deck && copy.unchanged && !known.contains_key(&entity))
                        .map(|card| (entity, card))
                })
            })
    }

    pub(super) fn deck_known_with_beatrix(
        &self,
        side: MatchSide,
    ) -> Cow<'_, IndexMap<i64, DeckKnownEntry>> {
        let known = match side {
            MatchSide::Me => &self.cs.history.deck_known.mine,
            MatchSide::Opp => &self.cs.history.deck_known.opp,
        };
        let mut out = Cow::Borrowed(known);
        for (entity, card) in self.beatrix_deck_faces(side) {
            out.to_mut().insert(
                entity,
                DeckKnownEntry {
                    card_id: card.id.clone(),
                    observed_cost: None,
                    position: None,
                    source: DeckKnownSource::Copied,
                },
            );
        }
        out
    }

    pub(super) fn beatrix_details(
        &self,
        side: MatchSide,
        source: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        let owner = self.related_player_id(side);
        let batch = self.beatrix_batch(owner, source);
        if batch.is_none()
            && self
                .cs
                .history
                .beatrix_batches
                .values()
                .any(|b| b.owner == owner)
        {
            return None;
        }
        let choice = self.beatrix_choice(side, batch);
        let mut branches = Vec::new();
        if let Some(card) = choice {
            branches.push(DynamicRelatedBranchVM {
                label: "beatrixChoice".into(),
                cards: vec![card.to_lite()],
                ..Default::default()
            });
        }
        if let Some(batch) = batch {
            let cards: Vec<_> = batch
                .copies
                .values()
                .filter_map(|copy| copy.original_face.as_deref())
                .filter_map(|face| self.cards.get_by_alias(face))
                .map(CardData::to_lite)
                .collect();
            let unknown = batch.copies.len() - cards.len();
            branches.push(DynamicRelatedBranchVM {
                label: "beatrixObserved".into(),
                cards,
                unknown_count: (unknown > 0).then_some(unknown as i64),
                ..Default::default()
            });
        }
        (!branches.is_empty()).then(|| DynamicRelatedVM {
            kind: DynamicRelatedKind::Sideboard,
            cards: choice.map(CardData::to_lite).into_iter().collect(),
            branches: Some(branches),
            ..Default::default()
        })
    }

    pub(super) fn beatrix_highlight(&self, side: MatchSide, source: Option<i64>) -> HighlightVM {
        let mut result = HighlightVM {
            scoped_only: true,
            ..Default::default()
        };
        let owner = self.related_player_id(side);
        let batch = self.beatrix_batch(owner, source);
        if batch.is_none()
            && self
                .cs
                .history
                .beatrix_batches
                .values()
                .any(|b| b.owner == owner)
        {
            return result;
        }
        let Some(card) = self.beatrix_choice(side, batch) else {
            return result;
        };
        if let Some(batch) = batch {
            let known = match side {
                MatchSide::Me => &self.cs.history.deck_known.mine,
                MatchSide::Opp => &self.cs.history.deck_known.opp,
            };
            for (&entity, copy) in &batch.copies {
                if copy.in_deck
                    && copy.unchanged
                    && known.get(&entity).is_none_or(|k| {
                        card_id::strip_set_prefix(&k.card_id) == card_id::strip_set_prefix(&card.id)
                    })
                {
                    result.targets.push(HighlightTargetVM {
                        side,
                        zone: HighlightTargetZone::Deck,
                        card_id: card.id.clone(),
                        entity_id: Some(entity),
                        known_deck_only: true,
                        ..Default::default()
                    });
                }
            }
        }
        let entry = match side {
            MatchSide::Me if self.my_related_deck_reliable() => self.deck.get(card.dbf_id),
            MatchSide::Opp if self.opp_deck_model_reliable() => {
                self.cs.history.opp_deck.get(card.dbf_id)
            }
            _ => None,
        };
        if entry.is_some_and(|e| e.initial > 0 && e.remaining > 0)
            && batch.is_none_or(|b| b.copies.values().any(|copy| copy.in_deck))
        {
            result.targets.push(HighlightTargetVM {
                side,
                zone: HighlightTargetZone::StartingDeck,
                card_id: card.id.clone(),
                ..Default::default()
            });
        }
        if !result.targets.is_empty() {
            result.cards.push(card.to_lite());
        }
        result
    }
}
