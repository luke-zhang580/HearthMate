use super::*;
use crate::card_id::{strip_set_prefix, SHATTERED_REFLECTIONS};
use crate::tracker::session::{BoardCopyZone, PendingBoardCopy};

impl Tracker {
    pub(super) fn note_board_copy_zone(&mut self, ev: &ZoneEv<'_>) {
        let zone = match ev.to {
            "HAND" => Some(BoardCopyZone::Hand),
            "DECK" => Some(BoardCopyZone::Deck),
            _ => None,
        };
        if self
            .cs
            .pending_board_copies
            .get(&ev.entity_id)
            .is_some_and(|copy| {
                zone != Some(copy.zone)
                    || ev.controller != copy.controller
                    || ev.synthesized_snapshot
                    || ev.identity_changed
                    || ev.block_ctx.in_game_reset
            })
        {
            self.cs.pending_board_copies.swap_remove(&ev.entity_id);
        }
        if ev.from != "CREATED"
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.setup_phase
            || ev.controller == self.cs.my_player_id
            || self.cs.my_player_id <= 0
        {
            return;
        }
        let (Some(zone), Some(birth)) = (zone, ev.block_ctx.board_copy.as_deref()) else {
            return;
        };
        if !ev.card_id.is_empty() && ev.card_id != birth.card_id {
            return;
        }
        let mut confirmed = false;
        if let Some(origin) = ev.block_ctx.origin.as_deref() {
            for creator in origin.creator.iter().chain(origin.displayed_creator.iter()) {
                if creator.entity_id != birth.source {
                    return;
                }
                confirmed = true;
            }
        }
        self.cs
            .pending_board_copies
            .entry(ev.entity_id)
            .or_insert_with(|| PendingBoardCopy {
                birth: birth.clone(),
                controller: ev.controller,
                zone,
                confirmed,
            });
    }

    pub(super) fn note_board_copy_creator(&mut self, entity: i64, controller: i64, source: i64) {
        let Some(copy) = self.cs.pending_board_copies.get_mut(&entity) else {
            return;
        };
        if copy.controller == controller && copy.birth.source == source {
            copy.confirmed = true;
        } else {
            self.cs.pending_board_copies.swap_remove(&entity);
        }
    }

    /// The source play is emitted after the copy effect, so all public creator
    /// updates within its resolution have arrived before this commits the result.
    pub(super) fn finish_board_copies(&mut self, ev: &ZoneEv<'_>) {
        if strip_set_prefix(ev.card_id) != SHATTERED_REFLECTIONS {
            return;
        }
        let Some(seq) = ev.block_ctx.first_play_zone_seq else {
            return;
        };
        let mut copies = Vec::new();
        self.cs.pending_board_copies.retain(|&entity, copy| {
            if copy.birth.source != ev.entity_id || copy.birth.play_seq != seq {
                return true;
            }
            if copy.confirmed && copy.controller == ev.controller {
                copies.push((entity, copy.zone, copy.birth.card_id.clone()));
            }
            false
        });
        let mut confirmed = Vec::new();
        for (entity, zone, card_id) in copies {
            match zone {
                BoardCopyZone::Hand => {
                    let Some(hand) = self.cs.opp_hand.get_mut(&entity) else {
                        continue;
                    };
                    if hand
                        .card_id
                        .as_deref()
                        .is_some_and(|id| !id.is_empty() && id != card_id)
                    {
                        continue;
                    }
                    hand.card_id = Some(card_id.clone());
                    hand.creator_card_id = Some(ev.card_id.to_owned());
                }
                BoardCopyZone::Deck => {
                    if self
                        .cs
                        .history
                        .deck_known
                        .opp
                        .get(&entity)
                        .is_some_and(|known| known.card_id != card_id)
                    {
                        continue;
                    }
                    self.note_deck_known(
                        entity,
                        ev.controller,
                        &card_id,
                        DeckKnownSource::Copied,
                        None,
                    );
                }
            }
            confirmed.push((zone, card_id));
        }
        if !confirmed.is_empty() {
            self.cs.history.opp_play_pools.insert(
                (ev.entity_id, seq),
                PlayedPoolEvidence::BoardCopies(confirmed),
            );
        }
    }
}
