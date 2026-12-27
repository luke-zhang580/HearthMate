use std::num::NonZeroI64;

use hm_contract::types::{DynamicRelatedKind, DynamicRelatedVM, MatchSide};
use indexmap::IndexMap;

use super::{constructed::ZoneEv, session::SessionHistory, Tracker};
use crate::card_id::{REPACKAGE, REPACKAGED_BOX};

#[derive(Debug, Clone)]
pub(super) struct PackedBox {
    controller: i64,
    source_play: Option<(i64, NonZeroI64)>,
    contents: Vec<(i64, String)>,
    opened: IndexMap<NonZeroI64, IndexMap<i64, String>>,
    identity: BoxIdentity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoxIdentity {
    Confirmed,
    AwaitingReconnect,
    Changed,
}

impl PackedBox {
    fn await_reconnect_confirmation(&mut self) {
        if self.identity == BoxIdentity::Confirmed {
            self.identity = BoxIdentity::AwaitingReconnect;
        }
    }
}

impl SessionHistory {
    pub(super) fn clear_repackaged_live_facts(&mut self) {
        for boxed in self.repackaged_boxes.values_mut() {
            boxed.await_reconnect_confirmation();
        }
        self.released_repackaged_minions.clear();
    }
}

impl Tracker {
    pub(super) fn record_repackaged_box(
        &mut self,
        entity: i64,
        controller: i64,
        (caster, source, play): (i64, i64, Option<NonZeroI64>),
        contents: &[(i64, String)],
    ) {
        if entity <= 0 || source <= 0 || controller <= 0 || caster <= 0 || controller == caster {
            return;
        }
        super::session::bounded_entry(&mut self.cs.history.repackaged_boxes, entity, || {
            PackedBox {
                controller,
                source_play: play.map(|seq| (source, seq)),
                contents: contents.to_vec(),
                opened: IndexMap::new(),
                identity: BoxIdentity::Confirmed,
            }
        });
    }

    pub(super) fn move_repackaged_box(&mut self, entity: i64, controller: i64, face: &str) {
        if controller <= 0 {
            return;
        }
        if let Some(boxed) = self.cs.history.repackaged_boxes.get_mut(&entity) {
            if !face.is_empty() && face != REPACKAGED_BOX {
                boxed.identity = BoxIdentity::Changed;
            } else if face == REPACKAGED_BOX && boxed.identity == BoxIdentity::AwaitingReconnect {
                boxed.identity = BoxIdentity::Confirmed;
            }
            // R17.11-04：隐藏换控 / 跨侧移区（`face == ""`）严禁改写 `boxed.controller`，
            // 防保留在对手牌库/手牌视图里的 `TOY_879t` 悬停时因 controller 失配泄露 1-bit 侧信道；
            // `SHOW_ENTITY` 公开揭示（`combat_reveal.rs:810-812`）后再刷新归属。
            if !face.is_empty() {
                boxed.controller = controller;
            }
        } else if face == REPACKAGED_BOX {
            // 隐藏复制品在公开揭示为礼盒（SHOW_ENTITY TOY_879t）后，才通过复制链继承原盒公开内容（隐藏态绝不提前投影）。
            let direct_peer = self.cs.entity_copied_from.get(&entity).copied();
            let copied_contents = direct_peer
                .into_iter()
                .chain(
                    self.cs
                        .opp_hand
                        .get(&entity)
                        .into_iter()
                        .flat_map(|rec| rec.card_copy_links.iter().copied()),
                )
                .find_map(|peer| {
                    self.cs
                        .history
                        .repackaged_boxes
                        .get(&peer)
                        .filter(|boxed| boxed.identity == BoxIdentity::Confirmed)
                        .map(|boxed| boxed.contents.clone())
                });
            if let Some(contents) = copied_contents {
                super::session::bounded_entry(
                    &mut self.cs.history.repackaged_boxes,
                    entity,
                    || PackedBox {
                        controller,
                        source_play: None,
                        contents,
                        opened: IndexMap::new(),
                        identity: BoxIdentity::Confirmed,
                    },
                );
            }
        }
    }

    pub(super) fn forget_repackaged_identity(&mut self, entity: i64) {
        self.cs
            .history
            .released_repackaged_minions
            .swap_remove(&entity);
        if let Some(boxed) = self.cs.history.repackaged_boxes.get_mut(&entity) {
            boxed.identity = BoxIdentity::Changed;
        }
    }

    pub(super) fn note_repackaged_zone(&mut self, ev: &ZoneEv<'_>) {
        let block = ev.block_ctx;
        if ev.identity_changed || block.in_game_reset || ev.controller <= 0 {
            return;
        }
        self.move_repackaged_box(ev.entity_id, ev.controller, ev.card_id);
        if ev.synthesized_snapshot {
            return;
        }
        let copy = block.repackaged_copy_source.map(NonZeroI64::get);
        let identifies_box = ev.card_id == REPACKAGED_BOX
            || (ev.card_id.is_empty()
                && ev
                    .card_type
                    .is_none_or(|kind| matches!(kind, "SPELL" | "" | "INVALID")));
        if identifies_box
            && matches!(ev.from, "CREATED" | "SETASIDE")
            && matches!(ev.to, "HAND" | "DECK")
        {
            if let Some(original) = copy
                .and_then(|id| self.cs.history.repackaged_boxes.get(&id))
                .filter(|boxed| boxed.identity == BoxIdentity::Confirmed)
            {
                let contents = original.contents.clone();
                super::session::bounded_entry(
                    &mut self.cs.history.repackaged_boxes,
                    ev.entity_id,
                    || PackedBox {
                        controller: ev.controller,
                        source_play: None,
                        contents,
                        opened: IndexMap::new(),
                        identity: BoxIdentity::Confirmed,
                    },
                );
            }
        }
        if matches!(ev.to, "GRAVEYARD" | "REMOVEDFROMGAME")
            || (ev.from == "HAND" && ev.to != "HAND")
        {
            self.cs
                .history
                .released_repackaged_minions
                .swap_remove(&ev.entity_id);
        }
        if !matches!(ev.from, "CREATED" | "SETASIDE")
            || ev.to != "HAND"
            || ev.card_type.is_some_and(|kind| kind != "MINION")
        {
            return;
        }
        let Some((box_entity, play)) = block.repackaged_open else {
            return;
        };
        let box_entity = box_entity.get();
        let Some(boxed) = self
            .cs
            .history
            .repackaged_boxes
            .get_mut(&box_entity)
            .filter(|b| b.identity == BoxIdentity::Confirmed && b.controller == ev.controller)
        else {
            return;
        };
        let direct = ev.from == "SETASIDE";
        let creators = block
            .origin
            .as_deref()
            .into_iter()
            .flat_map(|origin| origin.creator.iter().chain(&origin.displayed_creator));
        let copied = copy.filter(|_| {
            let mut creators = creators
                .map(|creator| creator.entity_id)
                .filter(|&id| id > 0)
                .peekable();
            creators.peek().is_some() && creators.all(|id| id == box_entity)
        });
        let Some((_, face)) = boxed
            .contents
            .iter()
            .find(|(stored, _)| (direct && *stored == ev.entity_id) || copied == Some(*stored))
        else {
            return;
        };
        if face.is_empty() || (!ev.card_id.is_empty() && ev.card_id != face) {
            return;
        }
        if let Some(play) = play {
            boxed
                .opened
                .entry(play)
                .or_default()
                .insert(ev.entity_id, face.clone());
        }
        self.cs
            .history
            .released_repackaged_minions
            .insert(ev.entity_id, face.clone());
    }

    pub(in crate::tracker) fn repackaged_hand_face(&self, entity: i64) -> Option<&str> {
        // 对齐 Firestone RepackagedBox.guessCardId：绝不向对手隐藏手牌透视未公开的礼盒本身，仅返回开盒释放的已知随从。
        self.cs
            .history
            .released_repackaged_minions
            .get(&entity)
            .map(String::as_str)
    }

    pub(super) fn repackaged_box_details(
        &self,
        side: MatchSide,
        entity: i64,
    ) -> Option<DynamicRelatedVM> {
        let boxed = self.cs.history.repackaged_boxes.get(&entity)?;
        (boxed.identity == BoxIdentity::Confirmed
            && self.cs.my_player_id > 0
            && ((boxed.controller == self.cs.my_player_id) == (side == MatchSide::Me)))
            .then(|| self.repackage_pool(boxed.contents.iter().map(|(_, face)| face.as_str())))
            .flatten()
    }

    pub(in crate::tracker) fn repackage_play_details(
        &self,
        card: &str,
        source: i64,
        play: NonZeroI64,
    ) -> Option<DynamicRelatedVM> {
        let boxes = &self.cs.history.repackaged_boxes;
        if card == REPACKAGE {
            return self.repackage_pool(
                boxes
                    .values()
                    .filter(|boxed| boxed.source_play == Some((source, play)))
                    .flat_map(|boxed| boxed.contents.iter().map(|(_, face)| face.as_str())),
            );
        }
        let released = boxes.get(&source)?.opened.get(&play)?;
        self.repackage_pool(released.values().map(String::as_str))
    }

    fn repackage_pool<'a>(&self, faces: impl Iterator<Item = &'a str>) -> Option<DynamicRelatedVM> {
        let mut cards = Vec::new();
        let mut unknown = 0;
        for face in faces {
            match self.cards.get_by_alias(face) {
                Some(card) => cards.push(card.to_lite()),
                None => unknown += 1,
            }
        }
        (!cards.is_empty() || unknown > 0).then_some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            cards,
            unknown_count: (unknown > 0).then_some(unknown),
            ..Default::default()
        })
    }
}
