//! Commander Beatrix joins ten copies of the same sideboard minion to her owner's deck.
use std::borrow::Cow;

use hm_contract::types::{
    DeckKnownSource, DeckPosition, DeckPositionNamed, DynamicRelatedBranchVM, DynamicRelatedKind,
    DynamicRelatedVM, HighlightTargetVM, HighlightTargetZone, HighlightVM, MatchSide,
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
    hidden_left_deck: bool,
    seen_at_hidden_exits: u64,
}

impl BeatrixBatch {
    pub(super) fn lose_live_positions(&mut self) {
        // Retain the selection and historical faces across a reconnect. A missing transform or
        // zone event makes the old entity's current face and position unsafe to project.
        for copy in self.copies.values_mut() {
            copy.in_deck = false;
            copy.unchanged = false;
            copy.hidden_left_deck = false;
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
        let hidden_exits = if owner == self.cs.my_player_id {
            self.cs.history.my_hidden_non_top_exits
        } else {
            self.cs.history.opp_hidden_non_top_exits
        };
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
                hidden_left_deck: false,
                seen_at_hidden_exits: hidden_exits,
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

    fn is_known_deck_top(&self, entity: i64, mine: bool) -> bool {
        let (ends, known) = if mine {
            (
                &self.cs.history.deck_ends.mine,
                &self.cs.history.deck_known.mine,
            )
        } else {
            (
                &self.cs.history.deck_ends.opp,
                &self.cs.history.deck_known.opp,
            )
        };
        ends.top_card() == Some(entity)
            || known.get(&entity).is_some_and(|e| {
                !e.hidden_left_deck
                    && matches!(
                        e.position,
                        Some(DeckPosition::Named(DeckPositionNamed::Top) | DeckPosition::Index(1))
                    )
            })
    }

    pub(super) fn move_beatrix_copy(
        &mut self,
        entity: i64,
        owner: i64,
        zone: &str,
        card_id: &str,
        invalidated: bool,
    ) {
        let is_opp = self.cs.my_player_id > 0 && owner > 0 && owner != self.cs.my_player_id;
        let is_mine = self.cs.my_player_id > 0 && owner == self.cs.my_player_id;
        let my_hidden_exits = self.cs.history.my_hidden_non_top_exits;
        let opp_hidden_exits = self.cs.history.opp_hidden_non_top_exits;
        // R17.2-03：若对手该副本正处于公开牌顶并被暗抽离库，`deck_ledger` 会按 `was_known_top` 移出，
        // 同步置 `copy.in_deck = false` 杜绝已知牌顶碧阿崔克丝副本在 `beatrix_deck_faces` 中复活。
        let was_known_opp_top = is_opp && self.is_known_deck_top(entity, false);
        let was_known_my_top = is_mine && self.is_known_deck_top(entity, true);
        let my_id = self.cs.my_player_id;
        for batch in self.cs.history.beatrix_batches.values_mut() {
            if let Some(copy) = batch.copies.get_mut(&entity) {
                // R17.3-05 / R17.4-04 / R17.10-01 / R17.11-03：双侧碧阿崔克丝副本在隐藏换控
                // （含我方被偷回流与对手直跨侧 `REMOVEDFROMGAME`）或隐藏离库后匿名移区期间，
                // 严禁以私有 `entity` 置 `unchanged = false` / `in_deck = false`；
                // 保持 `in_deck = true` 并置 `hidden_left_deck = true`，待公开抽到/揭示/打出/弃置/空库时扣减。
                let hidden_transfer = !invalidated
                    && my_id > 0
                    && card_id.is_empty()
                    && matches!(
                        zone,
                        "DECK" | "HAND" | "SETASIDE" | "SECRET" | "REMOVEDFROMGAME"
                    )
                    && (owner != batch.owner || copy.hidden_left_deck);
                if hidden_transfer {
                    if copy.in_deck {
                        copy.hidden_left_deck = true;
                    }
                    continue;
                }
                // R17.4-04 / R17.4-06 / R17.5-02 / R17.10-01：对手原副本（非牌顶）或我方被暗偷副本
                // 进入隐藏区或匿名移出对局（`HAND | SETASIDE | SECRET | REMOVEDFROMGAME` 且 `card_id == ""`），
                // 保留 `in_deck = true` 并置 `hidden_left_deck = true`。
                let hidden_opp_zone_exit = !invalidated
                    && is_opp
                    && matches!(zone, "HAND" | "SETASIDE" | "SECRET" | "REMOVEDFROMGAME")
                    && card_id.is_empty()
                    && copy.in_deck
                    && (batch.owner == my_id || !was_known_opp_top);
                if hidden_opp_zone_exit {
                    copy.hidden_left_deck = true;
                    continue;
                }
                // R17.12-04：同侧我方匿名非牌顶离库到非手牌隐藏区（SETASIDE / SECRET / REMOVEDFROMGAME），
                // 对称保留我方碧阿崔克丝副本并置 `hidden_left_deck = true`（不涵盖我方正常抽牌 `HAND`）。
                let hidden_my_zone_exit = !invalidated
                    && is_mine
                    && matches!(zone, "SETASIDE" | "SECRET" | "REMOVEDFROMGAME")
                    && card_id.is_empty()
                    && copy.in_deck
                    && !was_known_my_top;
                if hidden_my_zone_exit {
                    copy.hidden_left_deck = true;
                    continue;
                }
                copy.unchanged &= !invalidated && owner == batch.owner;
                if !copy.unchanged {
                    copy.in_deck = false;
                    copy.hidden_left_deck = false;
                } else {
                    copy.in_deck = zone == "DECK";
                    copy.hidden_left_deck = false;
                    if zone == "DECK" && !card_id.is_empty() {
                        copy.seen_at_hidden_exits = if owner == my_id {
                            my_hidden_exits
                        } else {
                            opp_hidden_exits
                        };
                    }
                }
            }
        }
    }

    pub(in crate::tracker) fn has_retained_beatrix_copy(&self, entity: i64) -> bool {
        self.cs.my_player_id > 0
            && self.cs.history.beatrix_batches.values().any(|batch| {
                batch
                    .copies
                    .get(&entity)
                    .is_some_and(|c| c.in_deck && c.unchanged && c.hidden_left_deck)
            })
    }

    pub(in crate::tracker) fn clear_beatrix_deck_copies(&mut self, owner_id: i64) {
        for batch in self
            .cs
            .history
            .beatrix_batches
            .values_mut()
            .filter(|b| b.owner == owner_id)
        {
            for copy in batch.copies.values_mut() {
                copy.in_deck = false;
                copy.hidden_left_deck = false;
            }
        }
    }

    /// R17.4-05 / R17.8-05：双侧牌库隐藏变形（`DeckTransformTarget` 且 `!face_revealed`）时，
    /// 按公开 `deck_replacement_exempt` 规则对称清理该侧所有非豁免碧阿崔克丝在库副本，严禁按私有实体删减。
    pub(in crate::tracker) fn clear_non_exempt_beatrix_copies(
        &mut self,
        owner_id: i64,
        side: MatchSide,
        source_card_id: &str,
    ) {
        let batch_exempt: Vec<(i64, bool)> = self
            .cs
            .history
            .beatrix_batches
            .iter()
            .filter(|(_, batch)| batch.owner == owner_id)
            .map(|(&source, batch)| {
                let exempt = self
                    .beatrix_choice(side, Some(batch))
                    .is_some_and(|card| Self::deck_replacement_exempt(source_card_id, card));
                (source, exempt)
            })
            .collect();
        for (source, fallback_exempt) in batch_exempt {
            if let Some(batch) = self.cs.history.beatrix_batches.get_mut(&source) {
                for copy in batch.copies.values_mut() {
                    if !copy.in_deck {
                        continue;
                    }
                    let exempt = copy
                        .original_face
                        .as_deref()
                        .and_then(|id| self.cards.get_by_alias(id))
                        .map_or(fallback_exempt, |card| {
                            Self::deck_replacement_exempt(source_card_id, card)
                        });
                    if !exempt {
                        copy.unchanged = false;
                        copy.in_deck = false;
                        copy.hidden_left_deck = false;
                    }
                }
            }
        }
    }

    /// R17.14-02 / R17.15-01：仅对留在原主牌库内、未 `hidden_left_deck` 且经公开 `seen_at_hidden_exits == hidden_exits`
    /// 门控确认仍在库的 Beatrix 副本校验创建者冲突；抽后/隐藏抽入手牌/跨侧偷入/非牌库区更新一律跳过，防私有 `CREATOR` 1-bit 泄漏。
    pub(super) fn check_beatrix_creator(
        &mut self,
        entity: i64,
        controller: i64,
        zone: &str,
        creator: i64,
    ) {
        if creator <= 0 || zone != "DECK" || controller <= 0 {
            return;
        }
        let hidden_exits = if controller == self.cs.my_player_id {
            self.cs.history.my_hidden_non_top_exits
        } else {
            self.cs.history.opp_hidden_non_top_exits
        };
        for (&source, batch) in &mut self.cs.history.beatrix_batches {
            if source != creator && batch.owner == controller {
                if let Some(copy) = batch.copies.get_mut(&entity) {
                    if !copy.hidden_left_deck && copy.seen_at_hidden_exits == hidden_exits {
                        copy.unchanged = false;
                        copy.in_deck = false;
                    }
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

    pub(super) fn beatrix_guaranteed_deck_faces(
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
        let hidden_exits = self.hidden_non_top_exits(side);
        self.cs
            .history
            .beatrix_batches
            .values()
            .filter(move |batch| batch.owner == owner)
            .flat_map(move |batch| {
                let selected = self.beatrix_choice(side, Some(batch));
                batch.copies.iter().filter_map(move |(&entity, copy)| {
                    selected
                        .filter(|_| {
                            copy.in_deck
                                && copy.unchanged
                                && !known.contains_key(&entity)
                                && copy.seen_at_hidden_exits == hidden_exits
                        })
                        .map(|card| (entity, card))
                })
            })
    }

    pub(super) fn deck_known_with_beatrix(
        &self,
        side: MatchSide,
    ) -> Cow<'_, IndexMap<i64, DeckKnownEntry>> {
        let owner = if self.cs.history.beatrix_batches.is_empty() {
            0
        } else {
            self.related_player_id(side)
        };
        let known = match side {
            MatchSide::Me => &self.cs.history.deck_known.mine,
            MatchSide::Opp => &self.cs.history.deck_known.opp,
        };
        let mut out = Cow::Borrowed(known);
        for batch in self
            .cs
            .history
            .beatrix_batches
            .values()
            .filter(|batch| batch.owner == owner)
        {
            let Some(card) = self.beatrix_choice(side, Some(batch)) else {
                continue;
            };
            for (&entity, copy) in &batch.copies {
                if !copy.in_deck || !copy.unchanged || known.contains_key(&entity) {
                    continue;
                }
                out.to_mut().insert(
                    entity,
                    DeckKnownEntry {
                        card_id: card.id.clone(),
                        observed_cost: None,
                        observed_old_god_reduction: 0,
                        position: None,
                        source: DeckKnownSource::Copied,
                        hidden_left_deck: copy.hidden_left_deck,
                        seen_at_hidden_exits: copy.seen_at_hidden_exits,
                        post_transform: false,
                    },
                );
            }
        }
        out
    }

    /// 统一判断本次对手实体查询是否命中了因隐藏离库而保留的已知牌库行（涵盖 `deck_known.opp` 与碧阿崔克丝副本，R17.2-03）。
    pub(in crate::tracker) fn is_retained_opp_deck_query(
        &self,
        entity: i64,
        card_id: &str,
    ) -> bool {
        if self
            .cs
            .history
            .deck_known
            .opp
            .get(&entity)
            .is_some_and(|entry| entry.hidden_left_deck && entry.card_id == card_id)
        {
            return true;
        }
        if self.cs.history.beatrix_batches.is_empty() {
            return false;
        }
        let opp = self.related_player_id(MatchSide::Opp);
        opp > 0
            && self.cs.history.beatrix_batches.values().any(|batch| {
                batch.owner == opp
                    && batch
                        .copies
                        .get(&entity)
                        .is_some_and(|copy| copy.in_deck && copy.unchanged && copy.hidden_left_deck)
                    && self
                        .beatrix_choice(MatchSide::Opp, Some(batch))
                        .is_some_and(|face| face.id == card_id)
            })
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
