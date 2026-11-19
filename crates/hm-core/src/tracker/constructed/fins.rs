use super::*;
use crate::tracker::session::FinsCopy;

impl Tracker {
    pub(super) fn track_fins_copy(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode {
            return;
        }
        if ev.synthesized_snapshot
            || ev.identity_changed
            || ev.block_ctx.in_game_reset
            || ev
                .from_controller
                .is_some_and(|owner| owner != ev.controller)
        {
            self.cs.fins_copies.swap_remove(&ev.entity_id);
            return;
        }
        if ev.from == "CREATED"
            && ev.to == "HAND"
            && !ev.setup_phase
            && self.cs.my_player_id > 0
            && ev.controller != self.cs.my_player_id
        {
            if let (Some(seq), Some(source)) =
                (ev.block_ctx.fins_copy_seq, ev.block_ctx.block_source_entity)
            {
                self.cs.fins_copies.insert(
                    ev.entity_id,
                    FinsCopy {
                        source,
                        seq,
                        controller: ev.controller,
                        cleanup: None,
                    },
                );
            }
            return;
        }
        let Some(copy) = self.cs.fins_copies.get_mut(&ev.entity_id) else {
            return;
        };
        if copy.controller != ev.controller || ev.to == "HAND" {
            self.cs.fins_copies.swap_remove(&ev.entity_id);
            return;
        }
        let cleanup_trigger = ev.block_ctx.block_source_entity.filter(|_| {
            ev.block_ctx
                .fins_cleanup_creator
                .is_some_and(|source| source.get() == copy.source)
        });
        if ev.from == "HAND" && ev.to == "SETASIDE" && cleanup_trigger.is_some() {
            copy.cleanup = cleanup_trigger;
            return;
        }
        let discarded_on_restore = ev.from == "SETASIDE"
            && ev.to == "GRAVEYARD"
            && copy.cleanup.is_some()
            && copy.cleanup == cleanup_trigger;
        let played = is_play_move(ev);
        let (source, seq) = (copy.source, copy.seq);
        self.cs.fins_copies.swap_remove(&ev.entity_id);
        if !(discarded_on_restore || played) || ev.card_id.is_empty() {
            return;
        }
        let Some(origin) = ev.block_ctx.origin.as_deref() else {
            return;
        };
        let mut creators = origin
            .creator
            .iter()
            .chain(origin.displayed_creator.iter())
            .filter(|creator| creator.entity_id > 0)
            .peekable();
        if origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
            || creators.peek().is_none()
            || !creators.all(|creator| creator.entity_id == source)
        {
            return;
        }
        if let PlayedPoolEvidence::FinsCopies(copies) = self
            .cs
            .history
            .opp_play_pools
            .entry((source, seq))
            .or_insert_with(|| PlayedPoolEvidence::FinsCopies(IndexMap::new()))
        {
            copies
                .entry(ev.entity_id)
                .or_insert_with(|| ev.card_id.to_owned());
        }
    }
}
