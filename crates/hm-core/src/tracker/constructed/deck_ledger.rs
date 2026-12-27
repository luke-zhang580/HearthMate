//! 牌库账本：已知牌与位置、牌库区落区、来源 / 扣减 / 生成三本账、剩余张数增减与未解析抽牌对账。

use super::*;

impl Tracker {
    pub(in crate::tracker) fn deck_ends_mut(
        &mut self,
        controller: i64,
    ) -> &mut crate::tracker::session::DeckEnds {
        if controller == self.cs.my_player_id {
            &mut self.cs.history.deck_ends.mine
        } else {
            &mut self.cs.history.deck_ends.opp
        }
    }
    /// 这次进牌库的移动是否算一次「洗入」。
    ///
    /// 游戏的「洗入次数」按**次**计（Knockback / Underbrush Tracker / Lie in Wait 都写 each time；
    /// Academic Espionage 洗入 10 张算 1 次），日志里「同一次效果」就是同一个块：同一块洗进
    /// 同一副牌库的 N 张只算一次。只统计牌库主人自己发起的洗入——我方把炸弹洗进对手牌库，
    /// 不算对手「洗入过」。块发起方未知（GameEntity 发起 / 解析不出）时不排除，只做块内去重。
    /// 不在任何块里的移动逐张计。
    ///
    /// 交易（DECK_ACTION 块，牌库主人发起）与开局效果仍各计一次：游戏口径未证（⏳ 真机）。
    pub(super) fn shuffle_counts_once(&mut self, ev: &ZoneEv<'_>) -> bool {
        let Some(seq) = ev.block_ctx.block_seq else {
            return true;
        };
        let initiator = ev.block_ctx.block_controller;
        if initiator > 0 && initiator != ev.controller {
            return false;
        }
        self.cs.shuffle_blocks.insert((seq, ev.controller))
    }

    /// 我方牌库内的牌被揭示身份时的 created 记账。
    ///
    /// - 隐藏洗入的生成牌（记在「?」桶、origin 为空）：「?」转正成具体卡；
    /// - 已按这个身份计入过的生成牌（洗入时身份就可见）：不再计第二次——旧实现在这里重复
    ///   `inc_created`，两张都抽走后牌库面板还剩一张幽灵；
    /// - 生成牌被揭示成另一张（牌库内变形）：旧身份扣掉、新身份记上；
    /// - 其余（非生成实体）：卡组码里没有的卡 / 裂魂者复制按旧口径记进 created。
    pub(super) fn note_my_deck_reveal(&mut self, entity_id: i64, card_id: &str, setup_copy: bool) {
        if self.cs.my_deck_transformed.contains(&entity_id)
            && !self.cs.my_deck_generated.contains(&entity_id)
        {
            return;
        }
        let generated = self.cs.my_deck_generated.contains(&entity_id);
        let origin = self.cs.my_deck_origin.get(&entity_id).cloned();
        match origin {
            Some(o) if generated && o.is_empty() => {
                let unk = self.cs.created.get("?").copied().unwrap_or(0);
                if unk > 0 {
                    self.cs.created.insert("?".to_string(), unk - 1);
                }
                self.inc_created(card_id);
                self.cs
                    .my_deck_origin
                    .insert(entity_id, card_id.to_string());
            }
            Some(o) if generated && o == card_id => {}
            Some(o) if generated => {
                self.dec_created_only(&o);
                self.inc_created(card_id);
                self.cs
                    .my_deck_origin
                    .insert(entity_id, card_id.to_string());
            }
            _ => {
                if setup_copy {
                    self.inc_created(card_id);
                    self.cs.my_deck_origin.insert(entity_id, card_id.to_owned());
                    self.cs.my_deck_generated.insert(entity_id);
                } else if self.has_imported_deck()
                    && self.dbf_of(card_id).is_none()
                    && !self
                        .cs
                        .history
                        .deck_known
                        .mine
                        .get(&entity_id)
                        .is_some_and(|known| known.card_id == card_id)
                {
                    self.inc_created(card_id);
                }
            }
        }
    }

    /// 仅从公开区（对手已公开手牌 / 场上随从 / 对手已公开牌库实体）查询实体卡号，绝不反查我方私有手牌或隐藏牌库。
    pub(super) fn public_card_id_of_entity(&self, entity_id: i64) -> String {
        self.cs
            .opp_hand
            .get(&entity_id)
            .and_then(|r| r.card_id.clone())
            .filter(|x| !x.is_empty())
            .or_else(|| {
                self.cs
                    .minions_in_play
                    .get(&entity_id)
                    .map(|m| m.card_id.clone())
                    .filter(|x| !x.is_empty())
            })
            .or_else(|| {
                self.cs
                    .history
                    .deck_known
                    .opp
                    .get(&entity_id)
                    .filter(|e| {
                        !e.hidden_left_deck
                            && e.seen_at_hidden_exits == self.cs.history.opp_hidden_non_top_exits
                    })
                    .map(|e| e.card_id.clone())
                    .filter(|x| !x.is_empty())
            })
            .unwrap_or_default()
    }

    /// 查询指定侧公开隐藏非牌顶离库单调计数（R17.5-03 双侧对称）。
    pub(in crate::tracker) fn hidden_non_top_exits(
        &self,
        side: hm_contract::types::MatchSide,
    ) -> u64 {
        match side {
            hm_contract::types::MatchSide::Me => self.cs.history.my_hidden_non_top_exits,
            hm_contract::types::MatchSide::Opp => self.cs.history.opp_hidden_non_top_exits,
        }
    }

    /// 查询实体已知卡牌身份。
    pub(in crate::tracker) fn known_card_id_of_entity(&self, entity_id: i64) -> String {
        let pick = |s: Option<&String>| s.filter(|x| !x.is_empty()).cloned();
        let hidden_opp = self
            .cs
            .history
            .deck_known
            .opp
            .get(&entity_id)
            .is_some_and(|e| {
                e.hidden_left_deck
                    || e.seen_at_hidden_exits != self.cs.history.opp_hidden_non_top_exits
            })
            || self
                .cs
                .history
                .deck_known
                .mine
                .get(&entity_id)
                .is_some_and(|e| {
                    e.hidden_left_deck
                        || e.seen_at_hidden_exits != self.cs.history.my_hidden_non_top_exits
                })
            || self.cs.pending_deck_exit.contains_key(&entity_id)
            || self
                .cs
                .opp_hand
                .get(&entity_id)
                .is_some_and(|h| h.visible_card_id().is_none())
            || (self.cs.active_secrets.contains_key(&entity_id)
                && !self.cs.opp_known_secrets.contains_key(&entity_id));
        pick(
            self.cs
                .history
                .deck_known
                .mine
                .get(&entity_id)
                .filter(|e| {
                    !e.hidden_left_deck
                        && e.seen_at_hidden_exits == self.cs.history.my_hidden_non_top_exits
                })
                .map(|e| &e.card_id),
        )
        .or_else(|| {
            pick(
                self.cs
                    .history
                    .deck_known
                    .opp
                    .get(&entity_id)
                    .filter(|e| {
                        !e.hidden_left_deck
                            && e.seen_at_hidden_exits == self.cs.history.opp_hidden_non_top_exits
                    })
                    .map(|e| &e.card_id),
            )
        })
        .or_else(|| pick(self.cs.my_hand.get(&entity_id)))
        .or_else(|| {
            self.cs
                .opp_hand
                .get(&entity_id)
                .and_then(|r| r.card_id.clone())
                .filter(|x| !x.is_empty())
        })
        .or_else(|| {
            (!hidden_opp
                && self.cs.history.my_hidden_non_top_exits == 0
                && !self.cs.my_deck_transformed.contains(&entity_id))
            .then(|| pick(self.cs.my_deck_origin.get(&entity_id)))
            .flatten()
        })
        .or_else(|| {
            (!hidden_opp
                && self.cs.history.opp_hidden_non_top_exits == 0
                && !self.cs.history.opp_hidden_transformed.contains(&entity_id))
            .then(|| pick(self.cs.history.opp_deck_origin.get(&entity_id)))
            .flatten()
        })
        .unwrap_or_default()
    }

    fn clear_deck_top_public(&mut self, controller: i64) {
        let mine = controller == self.cs.my_player_id;
        self.cs
            .history
            .deck_positions
            .retain(|_, (owner, index)| *owner != controller || *index != 1);
        let (ends, dredged, known) = if mine {
            (
                &mut self.cs.history.deck_ends.mine,
                &mut self.cs.history.deck_dredged.mine,
                &mut self.cs.history.deck_known.mine,
            )
        } else {
            self.cs.history.opp_anonymous_dredged_top = None;
            (
                &mut self.cs.history.deck_ends.opp,
                &mut self.cs.history.deck_dredged.opp,
                &mut self.cs.history.deck_known.opp,
            )
        };
        ends.clear_top();
        ends.awaiting_count = true;
        dredged.clear();
        for entry in known.values_mut() {
            if matches!(
                entry.position,
                Some(
                    DeckPosition::Named(hm_contract::types::DeckPositionNamed::Top)
                        | DeckPosition::Index(1)
                )
            ) {
                entry.position = None;
            }
        }
    }

    pub(super) fn note_deck_edge(
        &mut self,
        entity: i64,
        controller: i64,
        card_id: &str,
        edge: hm_contract::types::DeckPositionNamed,
        observed_cost: Option<i64>,
        dredged: bool,
    ) {
        use hm_contract::types::DeckPositionNamed;

        if self.bg.bg_mode || entity <= 0 || controller <= 0 {
            return;
        }
        let mine = controller == self.cs.my_player_id;
        let observed_cost = observed_cost.filter(|cost| *cost >= 0);
        // R17.2-01 / R17.14-03 / R17.16-01：双侧匿名探底/边位事件（`card_id == ""`）无条件对称防泄，
        // 严禁拿私有 `entity_id` 关联或改写 `deck_known` / `deck_ends` / `deck_positions` / `deck_dredged`；
        // 若置顶则对称清空该侧所有公开牌顶占位（对手侧保留独立 `opp_anonymous_dredged_top` 维持隐藏手牌 `Dredged` 徽标）。
        if card_id.is_empty() {
            if !mine {
                if let Some(cost) = observed_cost {
                    self.cs.entity_cost.insert(entity, cost);
                    self.record_old_god_cost_read(entity, controller, cost);
                }
            }
            if edge == DeckPositionNamed::Top {
                self.cs
                    .history
                    .deck_positions
                    .retain(|_, (owner, index)| *owner != controller || *index != 1);
                if mine {
                    self.cs.history.deck_ends.mine.clear_top();
                    self.cs.history.deck_dredged.mine.clear();
                    for entry in self.cs.history.deck_known.mine.values_mut() {
                        if matches!(
                            entry.position,
                            Some(
                                DeckPosition::Named(DeckPositionNamed::Top)
                                    | DeckPosition::Index(1)
                            )
                        ) {
                            entry.position = None;
                        }
                    }
                } else {
                    self.cs.history.deck_ends.opp.clear_top();
                    self.cs.history.deck_dredged.opp.clear();
                    for entry in self.cs.history.deck_known.opp.values_mut() {
                        if matches!(
                            entry.position,
                            Some(
                                DeckPosition::Named(DeckPositionNamed::Top)
                                    | DeckPosition::Index(1)
                            )
                        ) {
                            entry.position = None;
                        }
                    }
                    self.cs.history.opp_anonymous_dredged_top =
                        dredged.then_some((entity, observed_cost));
                }
            } else if !mine
                && self
                    .cs
                    .history
                    .opp_anonymous_dredged_top
                    .is_some_and(|(id, _)| id == entity)
            {
                self.cs.history.opp_anonymous_dredged_top = None;
            }
            return;
        }
        // 新的位置优先于揭示时缓存的绝对序号。
        self.cs.history.deck_positions.shift_remove(&entity);
        if edge == DeckPositionNamed::Top {
            self.cs
                .history
                .deck_positions
                .retain(|_, (owner, index)| *owner != controller || *index != 1);
            if mine {
                self.cs.history.deck_dredged.mine.retain(|&id| id == entity);
            } else {
                self.cs.history.deck_dredged.opp.retain(|&id| id == entity);
                self.cs.history.opp_anonymous_dredged_top = None;
            }
        } else if !dredged {
            if mine {
                self.cs.history.deck_dredged.mine.swap_remove(&entity);
            } else {
                self.cs.history.deck_dredged.opp.swap_remove(&entity);
            }
        }
        if dredged {
            if mine {
                self.cs.history.deck_dredged.mine.insert(entity);
            } else {
                self.cs.history.deck_dredged.opp.insert(entity);
            }
        }
        let source = if dredged {
            DeckKnownSource::Dredge
        } else {
            DeckKnownSource::Reveal
        };
        self.reconcile_revealed_deck_owner(entity, controller, card_id, false);
        self.note_deck_known(
            entity,
            controller,
            card_id,
            source,
            Some(DeckPosition::Named(edge)),
        );
        if let Some(cost) = observed_cost {
            self.cs.entity_cost.insert(entity, cost);
            self.record_old_god_cost_read(entity, controller, cost);
        }
        let side = if mine {
            hm_contract::types::MatchSide::Me
        } else {
            hm_contract::types::MatchSide::Opp
        };
        let old_god_reduction = observed_cost
            .map(|_| self.old_god_cost_reduction(side, card_id))
            .unwrap_or(0);
        let known = if controller == self.cs.my_player_id {
            &mut self.cs.history.deck_known.mine
        } else {
            &mut self.cs.history.deck_known.opp
        };
        if edge == DeckPositionNamed::Top {
            for (_, entry) in known.iter_mut().filter(|(id, _)| **id != entity) {
                if matches!(
                    entry.position,
                    Some(DeckPosition::Named(DeckPositionNamed::Top) | DeckPosition::Index(1))
                ) {
                    entry.position = None;
                }
            }
        }
        if let Some((index, _, entry)) = known.get_full_mut(&entity) {
            if observed_cost.is_some() {
                entry.observed_cost = observed_cost;
                entry.observed_old_god_reduction = old_god_reduction;
            }
            let target = match edge {
                DeckPositionNamed::Top => 0,
                DeckPositionNamed::Bottom => known.len() - 1,
            };
            known.move_index(index, target);
        }
    }

    /// 记录已知牌库位置；集成测试可调用此入口建立已知位置前提。
    pub fn note_deck_known(
        &mut self,
        entity_id: i64,
        controller: i64,
        card_id: &str,
        source: DeckKnownSource,
        position: Option<DeckPosition>,
    ) {
        if entity_id <= 0 || controller <= 0 || self.bg.bg_mode {
            return;
        }
        if let Some(DeckPosition::Named(edge)) = position {
            self.deck_ends_mut(controller).placed(entity_id, edge);
        }
        if card_id.is_empty() {
            return;
        }
        let mine = controller == self.cs.my_player_id;
        let position = position
            .or_else(|| {
                self.cs
                    .history
                    .deck_positions
                    .get(&entity_id)
                    .filter(|(pid, pos)| *pid == controller && *pos > 0)
                    .map(|(_, pos)| DeckPosition::Index(*pos))
            })
            .or_else(|| {
                let ends = if mine {
                    &self.cs.history.deck_ends.mine
                } else {
                    &self.cs.history.deck_ends.opp
                };
                ends.exact_edge(entity_id).map(DeckPosition::Named)
            });
        let hidden_exits = if mine {
            self.cs.history.my_hidden_non_top_exits
        } else {
            self.cs.history.opp_hidden_non_top_exits
        };
        let post_transform = !mine && self.cs.history.opp_hidden_transformed.contains(&entity_id);
        let known = if mine {
            &mut self.cs.history.deck_known.mine
        } else {
            &mut self.cs.history.deck_known.opp
        };
        if let Some(prev) = known.get_mut(&entity_id) {
            if prev.card_id != card_id {
                prev.observed_cost = None;
                prev.observed_old_god_reduction = 0;
            }
            prev.card_id = card_id.to_string();
            prev.hidden_left_deck = false;
            prev.seen_at_hidden_exits = hidden_exits;
            prev.post_transform = post_transform;
            if source == DeckKnownSource::Dredge {
                prev.source = DeckKnownSource::Dredge;
            }
            if position.is_some() {
                prev.position = position;
            }
            return;
        }
        known.insert(
            entity_id,
            DeckKnownEntry {
                card_id: card_id.to_string(),
                observed_cost: None,
                observed_old_god_reduction: 0,
                position,
                source,
                hidden_left_deck: false,
                seen_at_hidden_exits: hidden_exits,
                post_transform,
            },
        );
    }

    /// 删除实体的已知牌库位置（含残留的 `deck_ends` / `deck_ends.origins` / `deck_positions` 占位）。
    pub(in crate::tracker) fn drop_deck_known(&mut self, entity_id: i64) {
        self.cs.history.deck_positions.shift_remove(&entity_id);
        let dropped_mine = self
            .cs
            .history
            .deck_known
            .mine
            .shift_remove(&entity_id)
            .is_some();
        if dropped_mine
            || self
                .cs
                .history
                .deck_ends
                .mine
                .origins
                .contains_key(&entity_id)
        {
            self.cs.history.deck_ends.mine.leave(entity_id);
        }
        let dropped_opp = self
            .cs
            .history
            .deck_known
            .opp
            .shift_remove(&entity_id)
            .is_some();
        if dropped_opp
            || self
                .cs
                .history
                .deck_ends
                .opp
                .origins
                .contains_key(&entity_id)
        {
            self.cs.history.deck_ends.opp.leave(entity_id);
        }
    }

    /// 仅删除单侧的已知牌库位置（离库场景：调 `deck_ends.leave` 同步推移相邻顶底占位，R17.7-07）。
    pub(in crate::tracker) fn drop_deck_known_side(&mut self, entity_id: i64, mine: bool) {
        self.drop_deck_known_side_inner(entity_id, mine, true);
    }

    /// 仅删除单侧的原地变形牌库记录（不离库：调 `deck_ends.forget` 与 `origins.swap_remove`，
    /// 绝不调 `leave` 把第 2 张牌误晋升为牌顶，R17.9-03）。
    pub(in crate::tracker) fn drop_deck_known_side_in_place(&mut self, entity_id: i64, mine: bool) {
        self.drop_deck_known_side_inner(entity_id, mine, false);
    }

    fn drop_deck_known_side_inner(&mut self, entity_id: i64, mine: bool, left_deck: bool) {
        if self.cs.my_player_id > 0
            && self
                .cs
                .history
                .deck_positions
                .get(&entity_id)
                .is_some_and(|&(pid, _)| (pid == self.cs.my_player_id) == mine)
        {
            self.cs.history.deck_positions.shift_remove(&entity_id);
        }
        let (known, ends) = if mine {
            (
                &mut self.cs.history.deck_known.mine,
                &mut self.cs.history.deck_ends.mine,
            )
        } else {
            (
                &mut self.cs.history.deck_known.opp,
                &mut self.cs.history.deck_ends.opp,
            )
        };
        let dropped = known.shift_remove(&entity_id).is_some();
        if dropped || ends.origins.contains_key(&entity_id) {
            if left_deck {
                ends.leave(entity_id);
            } else {
                ends.forget(entity_id);
                ends.origins.swap_remove(&entity_id);
            }
        }
    }

    /// 更新实体牌库位置。
    pub(super) fn note_deck_position(
        &mut self,
        entity_id: i64,
        controller: i64,
        position: i64,
        card_id: &str,
    ) {
        use hm_contract::types::DeckPositionNamed;
        if self.bg.bg_mode || controller <= 0 {
            return;
        }
        let mine = controller == self.cs.my_player_id;
        // R17.2-08 / R17.14-03 / R17.16-01：匿名对手 `ZONE_POSITION`，或 `entity_id <= 0`（如对手 `REV_021` 匿名化），
        // 或我方发生隐藏离库后/目标已有 `deck_known`/`deck_ends` 边位时的匿名我方 `ZONE_POSITION`，
        // 严禁以私有 `entity_id` 关联或改写 `deck_ends` / `deck_known`；仅在 `position == 1` 时对称清空该侧牌顶与探底标记。
        if card_id.is_empty()
            && (!mine
                || entity_id <= 0
                || self.cs.history.my_hidden_non_top_exits > 0
                || self.cs.history.deck_known.mine.contains_key(&entity_id)
                || self
                    .cs
                    .history
                    .deck_ends
                    .mine
                    .exact_edge(entity_id)
                    .is_some())
        {
            if position == 1 {
                self.cs
                    .history
                    .deck_positions
                    .retain(|_, (owner, index)| *owner != controller || *index != 1);
                if mine {
                    self.cs.history.deck_ends.mine.clear_top();
                    self.cs.history.deck_dredged.mine.clear();
                    for entry in self.cs.history.deck_known.mine.values_mut() {
                        if matches!(
                            entry.position,
                            Some(
                                DeckPosition::Named(DeckPositionNamed::Top)
                                    | DeckPosition::Index(1)
                            )
                        ) {
                            entry.position = None;
                        }
                    }
                } else {
                    self.cs.history.deck_ends.opp.clear_top();
                    self.cs.history.deck_dredged.opp.clear();
                    self.cs.history.opp_anonymous_dredged_top = None;
                    for entry in self.cs.history.deck_known.opp.values_mut() {
                        if matches!(
                            entry.position,
                            Some(
                                DeckPosition::Named(DeckPositionNamed::Top)
                                    | DeckPosition::Index(1)
                            )
                        ) {
                            entry.position = None;
                        }
                    }
                }
            }
            return;
        }
        if entity_id <= 0 {
            return;
        }
        if position > 0 && !card_id.is_empty() {
            // R17.13-03 / R17.14-05：带公开卡面的库内位置揭示在写新位置前先同步对账旧侧/跨侧挂账与 `created["?"]`，
            // 防 `settle_pending_deck_exit` 反向误删刚写入的新侧 `deck_ends`/`deck_positions`。
            self.reconcile_revealed_deck_owner(entity_id, controller, card_id, false);
        }
        if position == 1 {
            self.cs
                .history
                .deck_positions
                .retain(|&eid, (owner, index)| {
                    eid == entity_id || *owner != controller || *index != 1
                });
            if mine {
                self.cs
                    .history
                    .deck_dredged
                    .mine
                    .retain(|&id| id == entity_id);
            } else {
                self.cs
                    .history
                    .deck_dredged
                    .opp
                    .retain(|&id| id == entity_id);
                self.cs.history.opp_anonymous_dredged_top = None;
            }
            let known_top = if mine {
                &mut self.cs.history.deck_known.mine
            } else {
                &mut self.cs.history.deck_known.opp
            };
            for (_, entry) in known_top.iter_mut().filter(|(id, _)| **id != entity_id) {
                if matches!(
                    entry.position,
                    Some(DeckPosition::Named(DeckPositionNamed::Top) | DeckPosition::Index(1))
                ) {
                    entry.position = None;
                }
            }
        }
        let count = if mine {
            self.cs
                .counts
                .deck_known
                .mine
                .then_some(self.cs.counts.deck.mine)
        } else {
            self.cs
                .counts
                .deck_known
                .opp
                .then_some(self.cs.counts.deck.opp)
        };
        self.deck_ends_mut(controller)
            .positioned(entity_id, position, count);
        if position > 0 {
            self.cs
                .history
                .deck_positions
                .insert(entity_id, (controller, position));
        } else {
            self.cs.history.deck_positions.shift_remove(&entity_id);
        }
        let hidden_exits = if mine {
            self.cs.history.my_hidden_non_top_exits
        } else {
            self.cs.history.opp_hidden_non_top_exits
        };
        let post_transform = !mine && self.cs.history.opp_hidden_transformed.contains(&entity_id);
        let known = if mine {
            &mut self.cs.history.deck_known.mine
        } else {
            &mut self.cs.history.deck_known.opp
        };
        if position <= 0 {
            // 位置归零表示不再知道其顺序；卡牌身份仍已知，但不能继续标作牌库顶 / 底。
            if let Some(prev) = known.get_mut(&entity_id) {
                prev.position = None;
            }
            return;
        }
        if !known.contains_key(&entity_id) && !card_id.is_empty() {
            known.insert(
                entity_id,
                DeckKnownEntry {
                    card_id: card_id.to_string(),
                    observed_cost: None,
                    observed_old_god_reduction: 0,
                    position: None,
                    source: DeckKnownSource::Reveal,
                    hidden_left_deck: false,
                    seen_at_hidden_exits: hidden_exits,
                    post_transform,
                },
            );
        }
        let Some(prev) = known.get_mut(&entity_id) else {
            return;
        };
        // 保留原始序号，输出 VM 时结合最新张数判顶 / 底，避免 counts 晚一拍导致误判。
        prev.position = Some(DeckPosition::Index(position));
        prev.hidden_left_deck = false;
        prev.seen_at_hidden_exits = hidden_exits;
        prev.post_transform = post_transform;
        // 位置只说明当前顺序，不能据此认定来源是探底；保留已有的明确来源。
    }

    /// 作废 `controller` 牌库的全部位置情报，身份保留（洗牌；越时因果战吼次数拿不准时也走这里，`deck_reverse.rs`）。
    pub(in crate::tracker) fn clear_deck_order(&mut self, controller: i64) {
        *self.deck_ends_mut(controller) = Default::default();
        self.cs
            .history
            .deck_positions
            .retain(|_, (pid, _)| *pid != controller);
        let known = if controller == self.cs.my_player_id {
            self.cs.history.deck_dredged.mine.clear();
            &mut self.cs.history.deck_known.mine
        } else {
            self.cs.history.deck_dredged.opp.clear();
            self.cs.history.opp_anonymous_dredged_top = None;
            &mut self.cs.history.deck_known.opp
        };
        for entry in known.values_mut() {
            entry.position = None;
        }
    }

    pub(super) fn move_deck_top_to_bottom(
        &mut self,
        controller: i64,
        entity: Option<i64>,
        card_id: &str,
    ) {
        if self.bg.bg_mode || controller <= 0 || self.cs.my_player_id <= 0 {
            return;
        }
        let mine = controller == self.cs.my_player_id;
        // R17.16-02：隐藏智慧之球（`card_id.is_empty()`）仅当目标实体已是公开已知牌顶（`ends.top_card() == entity`）
        // 才按实体置底；否则传 `None` 对称清顶底，绝不拿私有 `entity_id` 给对手已揭示暗牌贴 `Bottom` 标。
        let ends_top = if mine {
            self.cs.history.deck_ends.mine.top_card()
        } else {
            self.cs.history.deck_ends.opp.top_card()
        };
        let public_entity = if card_id.is_empty() && ends_top != entity {
            None
        } else {
            entity
        };
        self.cs
            .history
            .deck_positions
            .retain(|_, (owner, _)| *owner != controller);
        if let (Some(entity), false) = (public_entity, card_id.is_empty()) {
            self.reconcile_revealed_deck_owner(entity, controller, card_id, false);
            self.note_deck_known(entity, controller, card_id, DeckKnownSource::Reveal, None);
        }
        let (ends, known) = if mine {
            self.cs.history.deck_dredged.mine.clear();
            (
                &mut self.cs.history.deck_ends.mine,
                &mut self.cs.history.deck_known.mine,
            )
        } else {
            self.cs.history.deck_dredged.opp.clear();
            self.cs.history.opp_anonymous_dredged_top = None;
            (
                &mut self.cs.history.deck_ends.opp,
                &mut self.cs.history.deck_known.opp,
            )
        };
        ends.move_top_to_bottom(public_entity);
        for (&id, card) in known {
            card.position = ends.exact_edge(id).map(DeckPosition::Named);
        }
    }

    fn note_top_creation(&mut self, ev: &ZoneEv<'_>) {
        use crate::tracker::session::DeckTopEffect;
        if self.bg.bg_mode
            || self.cs.my_player_id <= 0
            || ev.setup_phase
            || ev.identity_changed
            || ev.synthesized_snapshot
            || ev.block_ctx.in_game_reset
            || !matches!(ev.from, "CREATED" | "SETASIDE")
        {
            return;
        }
        let block = ev.block_ctx;
        let (Some(source), Some(source_id)) = (
            block.block_source_entity,
            block.draw_source_card_id.as_deref(),
        ) else {
            return;
        };
        let Some(effect) = DeckTopEffect::from_card(source_id) else {
            return;
        };
        let valid = match effect {
            DeckTopEffect::MerchSeller => {
                ev.from == "CREATED"
                    && block.related_pool_trigger_seq.is_some()
                    && block.block_controller > 0
                    && block.block_controller != ev.controller
            }
            DeckTopEffect::SweetDreams => false, // The gift moves an existing target, whose creator is the proxy.
            _ => {
                block.deck_generation_play_seq.is_some() && block.block_controller == ev.controller
            }
        };
        if !valid || source <= 0 {
            return;
        }
        let ends = self.deck_ends_mut(ev.controller);
        ends.begin_top_creation(ev.entity_id, source, effect);
        // R17.15-06：先汇总所有正值创建者并检查冲突，任一不等于 `source` 则先删除而不抢先确认。
        if let Some(origin) = block.origin.as_deref() {
            let mut creators = origin
                .creator
                .iter()
                .chain(origin.displayed_creator.iter())
                .map(|c| c.entity_id)
                .filter(|&id| id > 0);
            if let Some(first) = creators.next() {
                if let Some(mismatch) = std::iter::once(first)
                    .chain(creators)
                    .find(|&id| id != source)
                {
                    ends.check_top_creator(ev.entity_id, mismatch);
                } else {
                    ends.check_top_creator(ev.entity_id, source);
                }
            }
        }
    }

    /// R17.17-03（统一入口 I）：实体停留在或回归我方牌库并在公开揭示（`card_id != ""`）时，
    /// 按 `PendingDeckExit` 的占位计数与首次我方原态精准撤销多余 `"?"` 并恢复我方生成态与账本。
    fn reconcile_my_deck_return(&mut self, entity_id: i64, card_id: &str, setup_copy: bool) {
        use crate::tracker::session::PreStealMineOrigin;

        let pending = self
            .cs
            .pending_deck_exit
            .get(&entity_id)
            .copied()
            .unwrap_or_default();
        if let Some(entry) = self.cs.pending_deck_exit.get_mut(&entity_id) {
            entry.clear(true);
            entry.clear_mine_accounting();
            if entry.is_empty() {
                self.cs.pending_deck_exit.shift_remove(&entity_id);
            }
        }
        self.deck_debited_mut(true).swap_remove(&entity_id);
        if pending.started_on_opp {
            for _ in 0..pending.opp_to_me_placeholders.saturating_sub(1) {
                self.dec_created_only("");
            }
            self.cs.my_deck_generated.insert(entity_id);
            self.note_my_deck_reveal(entity_id, card_id, false);
            return;
        }
        for _ in 0..pending.opp_to_me_placeholders {
            self.dec_created_only("");
        }
        if pending.mine_origin_saved {
            match pending.mine_origin {
                PreStealMineOrigin::StartingDeck => {
                    self.cs.my_deck_generated.swap_remove(&entity_id);
                    if setup_copy {
                        self.note_my_deck_reveal(entity_id, card_id, true);
                    } else if !self.cs.my_deck_transformed.contains(&entity_id) {
                        self.cs
                            .my_deck_origin
                            .insert(entity_id, card_id.to_string());
                    }
                }
                PreStealMineOrigin::GeneratedUnknown => {
                    self.cs.my_deck_generated.insert(entity_id);
                    self.note_my_deck_reveal(entity_id, card_id, setup_copy);
                }
                PreStealMineOrigin::GeneratedKnown => {
                    self.cs.my_deck_generated.insert(entity_id);
                    if !self.cs.my_deck_transformed.contains(&entity_id) {
                        self.cs
                            .my_deck_origin
                            .insert(entity_id, card_id.to_string());
                    }
                }
            }
        } else if self.cs.my_deck_generated.contains(&entity_id) || setup_copy {
            self.note_my_deck_reveal(entity_id, card_id, setup_copy);
        } else if !self.cs.my_deck_transformed.contains(&entity_id) {
            self.cs
                .my_deck_origin
                .insert(entity_id, card_id.to_string());
        }
    }

    /// R17.12-05 / R17.13-03 / R17.14-05 / R17.15-03 / R17.16-03 / R17.17-03：任一侧牌库内公开揭示实体身份
    /// （`Reveal` / `LiveDeckReveal::Confirmed` / `DeckEdge` / `DeckTopToBottom` / `Joust` / `ZONE_POSITION` / `COST`）时，
    /// 同步刷新礼盒归属、清理对侧幽灵 `deck_known` / Beatrix 跨侧占位 / 我方牌库揭示的 Kingslayers 目标，
    /// 仅结算对侧 `pending_deck_exit`，同侧回归统一走 `reconcile_my_deck_return` 精准对账而不误扣剩余张数。
    pub(super) fn reconcile_revealed_deck_owner(
        &mut self,
        entity_id: i64,
        controller: i64,
        card_id: &str,
        setup_copy: bool,
    ) {
        if card_id.is_empty() || self.cs.my_player_id <= 0 || controller <= 0 {
            return;
        }
        let to_mine = controller == self.cs.my_player_id;
        self.move_repackaged_box(entity_id, controller, card_id);
        self.drop_deck_known_side(entity_id, !to_mine);
        if !self.cs.history.beatrix_batches.is_empty() {
            self.move_beatrix_copy(entity_id, controller, "DECK", card_id, false);
        }
        if to_mine {
            self.cs
                .history
                .opp_known_shuffled_targets
                .shift_remove(&entity_id);
        }
        let pending = self.cs.pending_deck_exit.get(&entity_id).copied();
        let returning_home = pending.is_some_and(|p| {
            if to_mine {
                p.has_mine_accounting()
            } else {
                p.opp
            }
        });
        let cross_side = pending.is_some_and(|p| {
            if !to_mine {
                p.has_mine_accounting()
            } else {
                p.opp
            }
        });
        if to_mine && returning_home {
            self.reconcile_my_deck_return(entity_id, card_id, setup_copy);
        } else if returning_home {
            if let Some(entry) = self.cs.pending_deck_exit.get_mut(&entity_id) {
                entry.clear(to_mine);
                if entry.is_empty() {
                    self.cs.pending_deck_exit.shift_remove(&entity_id);
                }
            }
            self.deck_debited_mut(to_mine).swap_remove(&entity_id);
            if !self.cs.history.opp_hidden_transformed.contains(&entity_id) {
                self.deck_origins_mut(false)
                    .insert(entity_id, card_id.to_string());
            }
        } else if to_mine
            && self.cs.my_deck_generated.contains(&entity_id)
            && self
                .cs
                .my_deck_origin
                .get(&entity_id)
                .is_some_and(String::is_empty)
        {
            self.note_my_deck_reveal(entity_id, card_id, setup_copy);
        }
        if cross_side {
            self.settle_deck_exit(entity_id, !to_mine, card_id, !to_mine && setup_copy);
        }
    }

    fn handle_deck_exit(
        &mut self,
        ev: &ZoneEv<'_>,
        from_mine: bool,
        az_copy: bool,
        opp_hidden_non_top_exit: bool,
        my_hidden_non_top_exit: bool,
        hidden_my_deck_stolen_to_opp: bool,
    ) {
        let anon_dredged_cost = self
            .cs
            .history
            .opp_anonymous_dredged_top
            .filter(|(id, _)| *id == ev.entity_id)
            .and_then(|(_, cost)| cost);
        if self
            .cs
            .history
            .opp_anonymous_dredged_top
            .is_some_and(|(id, _)| id == ev.entity_id)
        {
            self.cs.history.opp_anonymous_dredged_top = None;
        }
        let my_hidden_exit = my_hidden_non_top_exit || hidden_my_deck_stolen_to_opp;
        if opp_hidden_non_top_exit || my_hidden_exit {
            if opp_hidden_non_top_exit {
                self.cs.history.opp_hidden_non_top_exits =
                    self.cs.history.opp_hidden_non_top_exits.saturating_add(1);
                self.cs.history.deck_ends.opp.on_hidden_non_top_exit();
            }
            if my_hidden_exit {
                self.cs.history.my_hidden_non_top_exits =
                    self.cs.history.my_hidden_non_top_exits.saturating_add(1);
                self.cs.history.deck_ends.mine.on_hidden_non_top_exit();
            }
            // R17.3-03 [P0] / R17.4-06 / R17.12-04：非牌顶隐藏离库（含跨侧死亡之握与我方同侧匿名非牌顶离库）
            // 严禁将牌库阶段缓存的 `entity_cost` / `entity_alternate_cost` / `old_god_cost_reads` 带出泄露精确费用；
            // 仅当本次是匿名探底置顶且带有公开费用观测（如熔岩吞食者护甲增量）时，抽入手牌后恢复该公开费用。
            self.cs.entity_cost.shift_remove(&ev.entity_id);
            self.cs.entity_alternate_cost.shift_remove(&ev.entity_id);
            self.cs
                .history
                .old_god_cost_reads
                .shift_remove(&ev.entity_id);
            if opp_hidden_non_top_exit && ev.to == "HAND" {
                if let Some(cost) = anon_dredged_cost {
                    self.cs.entity_cost.insert(ev.entity_id, cost);
                    self.record_old_god_cost_read(ev.entity_id, ev.controller, cost);
                }
            }
        }
        let keep_hidden = opp_hidden_non_top_exit || my_hidden_exit;
        if keep_hidden {
            if let Some(entry) = self.cs.history.deck_known.opp.get_mut(&ev.entity_id) {
                entry.hidden_left_deck = true;
            }
            if let Some(entry) = self.cs.history.deck_known.mine.get_mut(&ev.entity_id) {
                entry.hidden_left_deck = true;
            }
        } else if from_mine
            && ev.card_id.is_empty()
            && matches!(ev.to, "SETASIDE" | "SECRET" | "REMOVEDFROMGAME")
        {
            // R17.11-01：我方牌库匿名离库到 SETASIDE/SECRET/REMOVEDFROMGAME（可能命中此前 opp->me 暗偷牌）
            // 严禁按私有实体删 `deck_known.opp` 或已隐藏离库的 `deck_known.mine`。
            if self
                .cs
                .history
                .deck_known
                .mine
                .get(&ev.entity_id)
                .is_some_and(|e| !e.hidden_left_deck)
            {
                self.drop_deck_known_side(ev.entity_id, true);
            }
        } else {
            self.drop_deck_known(ev.entity_id);
        }
        self.cs.history.deck_dredged.mine.swap_remove(&ev.entity_id);
        self.cs.history.deck_dredged.opp.swap_remove(&ev.entity_id);
        if az_copy && !from_mine && !ev.card_id.is_empty() {
            self.deck_generated_mut(false).insert(ev.entity_id);
        }
        if ev.card_id.is_empty() {
            if hidden_my_deck_stolen_to_opp {
                // R17.5-02 / R17.6-04：纯公开门控——只要公开存在对手挂账离库，跨侧死亡之握可能偷回对手原牌，
                // 无条件对称置双侧 `deck_model_tainted`，且不在隐藏跨侧离库时选择性结算 `created`。
                if self.cs.pending_deck_exit.values().any(|p| p.opp) {
                    self.cs.deck_model_tainted.mine = true;
                    self.cs.deck_model_tainted.opp = true;
                }
                if !self.deck_debited(true).contains(&ev.entity_id) {
                    self.deck_origins_mut(true).entry(ev.entity_id).or_default();
                    self.cs
                        .pending_deck_exit
                        .entry(ev.entity_id)
                        .or_default()
                        .mine = true;
                }
            } else if !self.deck_debited(from_mine).contains(&ev.entity_id) {
                // R17.6-04：空卡面隐藏离库一律独立置位 `from_mine`，既不提前结算也不覆盖对侧标记。
                self.deck_origins_mut(from_mine)
                    .entry(ev.entity_id)
                    .or_default();
                self.cs
                    .pending_deck_exit
                    .entry(ev.entity_id)
                    .or_default()
                    .set(from_mine);
            }
        } else {
            self.settle_deck_exit(ev.entity_id, from_mine, ev.card_id, from_mine && az_copy);
            if let Some(pending) = self.cs.pending_deck_exit.get(&ev.entity_id).copied() {
                let other_pending = if !from_mine {
                    pending.has_mine_accounting()
                } else {
                    pending.opp
                };
                if other_pending {
                    self.settle_deck_exit(
                        ev.entity_id,
                        !from_mine,
                        ev.card_id,
                        !from_mine && az_copy,
                    );
                }
            }
        }
    }

    /// pipeline 1：牌库侧结算。
    pub(super) fn apply_deck_zone(&mut self, ev: &ZoneEv<'_>, from_mine: bool, az_copy: bool) {
        let previous = ev.from_controller.unwrap_or(ev.controller);
        if ev.from == "DECK" && ev.to == "DECK" && previous != ev.controller {
            self.transfer_deck_entity(ev.entity_id, previous, ev.controller, ev.card_id);
            self.note_my_deck_creator(
                ev.entity_id,
                ev.controller,
                ev.creator_card_id,
                ev.creator_dbf_id,
            );
            return;
        }
        // R17.1-05 / R17.2-01 / R17.2-02：仅认公开牌顶（绝不认 opp_anonymous_dredged_top），
        // 且对手非牌顶隐藏离库时严禁调用 `deck_ends.opp.leave` / 清 `deck_positions` / 清 `entry.position`（保留 Bottom/Index 徽标，0-bit 泄漏）。
        let was_ends_top = previous > 0
            && ev.from == "DECK"
            && self.deck_ends_mut(previous).top_card() == Some(ev.entity_id);
        let same_controller = ev.from_controller.is_none_or(|old| old == ev.controller);
        let is_known_entry_top =
            |known: &IndexMap<i64, crate::tracker::session::DeckKnownEntry>| {
                known.get(&ev.entity_id).is_some_and(|entry| {
                    !entry.hidden_left_deck
                        && matches!(
                            entry.position,
                            Some(
                                DeckPosition::Named(hm_contract::types::DeckPositionNamed::Top)
                                    | DeckPosition::Index(1),
                            )
                        )
                })
            };
        let was_known_opp_top = was_ends_top || is_known_entry_top(&self.cs.history.deck_known.opp);
        let was_known_my_top = was_ends_top || is_known_entry_top(&self.cs.history.deck_known.mine);
        // 纯公开条件：对手任意一次非牌顶隐藏离库都推进公开计数（无论离库实体是否已知，对称零泄漏）。
        let opp_hidden_non_top_exit = ev.from == "DECK"
            && ev.to != "DECK"
            && !from_mine
            && same_controller
            && !ev.identity_changed
            && matches!(ev.to, "HAND" | "SETASIDE" | "SECRET" | "REMOVEDFROMGAME")
            && ev.card_id.is_empty()
            && !was_known_opp_top;
        // R17.12-04：同侧我方匿名非牌顶离库到非手牌隐藏区（SETASIDE / SECRET / REMOVEDFROMGAME），
        // 镜像对手非牌顶隐藏离库：不调 `leave` 防泄 Bottom/`origins`，置 `awaiting_count = true`，
        // 推进 `my_hidden_non_top_exits`，并保留双侧 `deck_known` 置 `hidden_left_deck = true`。
        let my_hidden_non_top_exit = ev.from == "DECK"
            && ev.to != "DECK"
            && from_mine
            && same_controller
            && !ev.identity_changed
            && matches!(ev.to, "SETASIDE" | "SECRET" | "REMOVEDFROMGAME")
            && ev.card_id.is_empty()
            && !was_known_my_top;
        // R17.4-06 / R17.5-02：跨侧隐藏从我方牌库直接偷入对手隐藏区（如死亡之握 `ICC_314t4`）：
        // 跨侧暗偷绝非公开抽牌顶（移除 `was_known_my_top` 分支），一律推进我方公开隐藏离库计数、
        // 清除牌库阶段缓存费用、对称清我方牌顶与探底，并保留双侧 `deck_known` 占位。
        let to_opp =
            self.cs.my_player_id > 0 && ev.controller > 0 && ev.controller != self.cs.my_player_id;
        let hidden_my_deck_stolen_to_opp = ev.from == "DECK"
            && ev.to != "DECK"
            && from_mine
            && to_opp
            && !ev.identity_changed
            && matches!(ev.to, "HAND" | "SETASIDE" | "SECRET" | "REMOVEDFROMGAME")
            && ev.card_id.is_empty();
        // R17.11-01：直跨侧匿名从对手牌库移入我方非手牌隐藏区（SETASIDE / SECRET / REMOVEDFROMGAME）：
        // 严禁调用 `leave` 泄露牌底，对称清对手公开牌顶、推进对手隐藏离库计数、清牌库费用并保留 `deck_known`。
        let hidden_opp_deck_stolen_to_me_non_hand = ev.from == "DECK"
            && !from_mine
            && !same_controller
            && !ev.identity_changed
            && matches!(ev.to, "SETASIDE" | "SECRET" | "REMOVEDFROMGAME")
            && ev.card_id.is_empty();
        if previous > 0 && ev.from == "DECK" && (ev.to != "DECK" || ev.from_controller.is_some()) {
            if opp_hidden_non_top_exit || my_hidden_non_top_exit {
                self.deck_ends_mut(previous).awaiting_count = true;
            } else if hidden_my_deck_stolen_to_opp || hidden_opp_deck_stolen_to_me_non_hand {
                self.clear_deck_top_public(previous);
            } else {
                self.deck_ends_mut(previous).leave(ev.entity_id);
            }
        }
        if ev.controller > 0
            && ev.to == "DECK"
            && (ev.from != "DECK" || ev.from_controller.is_some())
        {
            if ev.card_id.is_empty() && ev.from != "CREATED" {
                self.deck_ends_mut(ev.controller)
                    .enter_preserving_origin(ev.entity_id);
            } else {
                self.deck_ends_mut(ev.controller).enter(ev.entity_id);
            }
            self.note_top_creation(ev);
        }
        if ev.from == "DECK" && ev.to != "DECK" {
            self.handle_deck_exit(
                ev,
                from_mine,
                az_copy,
                opp_hidden_non_top_exit || hidden_opp_deck_stolen_to_me_non_hand,
                my_hidden_non_top_exit,
                hidden_my_deck_stolen_to_opp,
            );
        }
        // R17.10-01：匿名 `REMOVEDFROMGAME` 或匿名跨侧 `SETASIDE`/`SECRET` 不得按私有 `entity_id` 删 `deck_known`；
        // 保持 `r17_1_06` 合并跨侧偷入我方手牌（`to == "HAND" && controller == my_player_id`）及明牌离库语义不变。
        let cross_side_opp_exit = ev.to != "DECK"
            && ev.from_controller.is_some_and(|old| {
                old != ev.controller && self.cs.my_player_id > 0 && old != self.cs.my_player_id
            })
            && (!ev.card_id.is_empty()
                || (ev.to == "HAND" && ev.controller == self.cs.my_player_id));
        if matches!(ev.to, "PLAY" | "GRAVEYARD")
            || (ev.to == "REMOVEDFROMGAME" && !ev.card_id.is_empty())
            || cross_side_opp_exit
        {
            self.drop_deck_known(ev.entity_id);
        }
        if ev.to != "DECK" {
            return;
        }
        // 进我方牌库的实体记下创建者：`created` 只按 cardId 计张数，「从对手复制」的证据按实体记
        // （只收我方牌库，控制者判定在函数里）
        self.note_my_deck_creator(
            ev.entity_id,
            ev.controller,
            ev.creator_card_id,
            ev.creator_dbf_id,
        );
        // A face shown entering either deck is usable by later pool queries.
        if !ev.card_id.is_empty()
            && (!ev.setup_phase || (ev.from == "HAND" && ev.controller == self.cs.my_player_id))
            && !ev.synthesized_snapshot
            && self.cs.my_player_id > 0
            && ev.controller > 0
        {
            // R17.11-05 / R17.12-05：公开明牌入库无条件清对侧残留 `deck_known` 幽灵条目（含两步暗换控+明牌回库）。
            self.drop_deck_known_side(ev.entity_id, ev.controller != self.cs.my_player_id);
            let shuffled_by_me =
                ev.controller != self.cs.my_player_id && self.moved_into_deck_by_me(ev);
            self.note_deck_known(
                ev.entity_id,
                ev.controller,
                ev.card_id,
                if shuffled_by_me {
                    DeckKnownSource::ShuffledByMe
                } else {
                    DeckKnownSource::Reveal
                },
                None,
            );
        }
        // 隐藏挂账的实体又回到牌库：匿名入库仅按 `p.has(to_mine)` 零泄漏清除返回侧位（保留跨侧占位账本）；
        // 公开明牌入库按 `has_mine_accounting()` 统一对账并结算对侧挂账（R17.6-04 / R17.18-02）。
        let pending_return = self.cs.pending_deck_exit.get(&ev.entity_id).copied();
        let to_mine = ev.controller == self.cs.my_player_id;
        let returning_to_same_deck = pending_return.is_some_and(|p| {
            if !ev.card_id.is_empty() && to_mine {
                p.has_mine_accounting()
            } else {
                p.has(to_mine)
            }
        });
        if ev.synthesized_snapshot && ev.card_id.is_empty() && returning_to_same_deck {
            // R17.7-04：重连合成快照匿名 `CREATED -> DECK` 不得清除 `pending_deck_exit` / `hidden_left_deck` 或改写 `created`。
            return;
        }
        if returning_to_same_deck {
            let cross_side = !ev.card_id.is_empty()
                && pending_return.is_some_and(|p| {
                    if !to_mine {
                        p.has_mine_accounting()
                    } else {
                        p.opp
                    }
                });
            let known = if to_mine {
                &mut self.cs.history.deck_known.mine
            } else {
                &mut self.cs.history.deck_known.opp
            };
            if let Some(entry) = known.get_mut(&ev.entity_id) {
                entry.hidden_left_deck = false;
            }
            if !ev.card_id.is_empty() && to_mine {
                self.reconcile_my_deck_return(ev.entity_id, ev.card_id, az_copy);
            } else {
                if let Some(pending) = self.cs.pending_deck_exit.get_mut(&ev.entity_id) {
                    pending.clear(to_mine);
                    if pending.is_empty() {
                        self.cs.pending_deck_exit.shift_remove(&ev.entity_id);
                    }
                }
                if !ev.card_id.is_empty()
                    && !self
                        .cs
                        .history
                        .opp_hidden_transformed
                        .contains(&ev.entity_id)
                {
                    self.deck_origins_mut(false)
                        .insert(ev.entity_id, ev.card_id.to_owned());
                }
                self.deck_debited_mut(to_mine).shift_remove(&ev.entity_id);
            }
            if cross_side {
                self.settle_deck_exit(ev.entity_id, !to_mine, ev.card_id, !to_mine && az_copy);
            }
            return;
        }
        if !ev.card_id.is_empty()
            && pending_return.is_some_and(|p| {
                if !to_mine {
                    p.has_mine_accounting()
                } else {
                    p.opp
                }
            })
        {
            self.settle_deck_exit(ev.entity_id, !to_mine, ev.card_id, !to_mine && az_copy);
        }
        if ev.from == "CREATED"
            && ev.synthesized_snapshot
            && ev.creator_card_id.is_none()
            && ev.creator_dbf_id.is_none()
            && !self.deck_origins(to_mine).contains_key(&ev.entity_id)
            && !self.deck_generated(to_mine).contains(&ev.entity_id)
        {
            // 合成快照把身份可见的原始库牌重放成 CREATED→DECK，且无 creator（R17.7-06：守卫变形实体）
            if !ev.card_id.is_empty()
                && if to_mine {
                    !self.cs.my_deck_transformed.contains(&ev.entity_id)
                } else {
                    !self
                        .cs
                        .history
                        .opp_hidden_transformed
                        .contains(&ev.entity_id)
                }
            {
                self.deck_origins_mut(to_mine)
                    .insert(ev.entity_id, ev.card_id.to_owned());
            }
            self.deck_debited_mut(to_mine).shift_remove(&ev.entity_id);
            return;
        }
        // synthesized 初始快照可能先声明 STEP=MAIN_ACTION、再枚举整副牌库；
        // 这类 FULL_ENTITY 不是本局刚生成。仅有 creator 证据时按生成牌处理。
        let portal_birth = ev.from == "SETASIDE"
            && ev.creator_card_id.map_or_else(
                || ev.creator_dbf_id == Some(crate::card_id::KILJAEDEN_PORTAL_DBF),
                |creator| creator == crate::card_id::KILJAEDEN_PORTAL,
            );
        if (ev.from == "CREATED" || portal_birth)
            && !ev.setup_phase
            && !ev.during_mulligan
            && !self.deck_origins(to_mine).contains_key(&ev.entity_id)
            && (!ev.synthesized_snapshot
                || ev.creator_card_id.is_some()
                || ev.creator_dbf_id.is_some())
        {
            self.deck_generated_mut(to_mine).insert(ev.entity_id);
        }
        if az_copy {
            self.deck_generated_mut(to_mine).insert(ev.entity_id);
        }
        let snapshot_create = ev.from == "CREATED" && ev.synthesized_snapshot;
        self.record_deck_entry(ev.entity_id, ev.card_id, snapshot_create, to_mine);
    }

    pub(super) fn transfer_deck_entity(&mut self, entity: i64, from: i64, to: i64, card_id: &str) {
        let from_mine = from == self.cs.my_player_id;
        let to_mine = to == self.cs.my_player_id;
        if from <= 0 || to <= 0 || from_mine == to_mine {
            return;
        }
        // R17.4-07：DECK -> DECK 换控离库同样置 `deck_exit_pending`，防偷空牌库后残留幽灵行。
        if from_mine {
            self.cs.deck_exit_pending.mine = true;
        } else {
            self.cs.deck_exit_pending.opp = true;
        }
        // R17.3-04 / R17.4-02 / R17.4-04：任何 `card_id.is_empty()` 的隐藏库间移牌（无论 `opp -> me` 或 `me -> opp`，
        // 无论是否 `returning_home`）均严禁依据私有 `entity` 身份读取 `deck_known` / 撤单 `pending_deck_exit` /
        // 跳过 `"?"` / 条件清牌顶 / 条件标污，确保 World A vs B 100% 对称零泄漏。
        if card_id.is_empty() {
            if !from_mine && to_mine {
                self.cs.history.opp_hidden_non_top_exits =
                    self.cs.history.opp_hidden_non_top_exits.saturating_add(1);
                self.cs.history.deck_ends.opp.on_hidden_non_top_exit();
                // 公开暗偷对手牌库后，Kingslayers 空发不再能反推目标必在对手手牌。
                self.cs.history.opp_known_shuffled_targets.clear();
                self.clear_deck_top_public(from);
                if let Some(entry) = self.cs.history.deck_known.opp.get_mut(&entity) {
                    entry.hidden_left_deck = true;
                }
                if self.cs.pending_deck_exit.values().any(|p| p.mine) {
                    // R17.4-02：纯公开门控——只要公开存在我方挂账离库，隐藏 opp->me 可能抽回我方原牌，
                    // 无条件对称置双侧 deck_model_tainted。
                    self.cs.deck_model_tainted.opp = true;
                    self.cs.deck_model_tainted.mine = true;
                }
                let mine_origin = if !self.cs.my_deck_generated.contains(&entity) {
                    crate::tracker::session::PreStealMineOrigin::StartingDeck
                } else if self
                    .cs
                    .my_deck_origin
                    .get(&entity)
                    .is_some_and(|s| !s.is_empty())
                {
                    crate::tracker::session::PreStealMineOrigin::GeneratedKnown
                } else {
                    crate::tracker::session::PreStealMineOrigin::GeneratedUnknown
                };
                let opp_undebited = !self.deck_debited(false).contains(&entity);
                if opp_undebited {
                    self.deck_origins_mut(false).entry(entity).or_default();
                }
                let pending = self.cs.pending_deck_exit.entry(entity).or_default();
                if !pending.mine_origin_saved {
                    pending.mine_origin_saved = true;
                    if !pending.mine {
                        pending.started_on_opp = true;
                    }
                    pending.mine_origin = mine_origin;
                }
                if opp_undebited {
                    pending.opp = true;
                }
                pending.opp_to_me_placeholders = pending.opp_to_me_placeholders.saturating_add(1);
                self.deck_ends_mut(to).enter_anonymous();
                self.deck_generated_mut(true).insert(entity);
                self.deck_origins_mut(true).insert(entity, String::new());
                self.deck_debited_mut(true).shift_remove(&entity);
                self.inc_created("");
            } else {
                // `from_mine && !to_mine && card_id.is_empty()`（我方牌库隐藏移入对手牌库）
                self.cs.history.my_hidden_non_top_exits =
                    self.cs.history.my_hidden_non_top_exits.saturating_add(1);
                self.cs.history.deck_ends.mine.on_hidden_non_top_exit();
                self.clear_deck_top_public(from);
                if let Some(entry) = self.cs.history.deck_known.mine.get_mut(&entity) {
                    entry.hidden_left_deck = true;
                }
                self.cs.entity_cost.shift_remove(&entity);
                self.cs.entity_alternate_cost.shift_remove(&entity);
                self.cs.history.old_god_cost_reads.shift_remove(&entity);
                if self.cs.pending_deck_exit.values().any(|p| p.opp) {
                    // R17.4-02 / R17.6-04：纯公开门控——只要公开存在对手挂账离库，隐藏 me->opp 可能偷回对手原牌，
                    // 无条件对称置双侧 deck_model_tainted；单向偷牌仍靠 pending_deck_exit 并在公开打出时解污。
                    self.cs.deck_model_tainted.mine = true;
                    self.cs.deck_model_tainted.opp = true;
                }
                if !self.deck_debited(true).contains(&entity) {
                    self.deck_origins_mut(true).entry(entity).or_default();
                    self.cs.pending_deck_exit.entry(entity).or_default().mine = true;
                }
                self.deck_ends_mut(to).enter_anonymous();
                if !self.original_deck_entity(entity, false)
                    && !self.cs.history.deck_known.opp.contains_key(&entity)
                {
                    self.deck_generated_mut(false).insert(entity);
                }
            }
            return;
        }
        let returning_home = self.cs.pending_deck_exit.get(&entity).is_some_and(|p| {
            if to_mine {
                p.has_mine_accounting()
            } else {
                p.opp
            }
        });
        let face = card_id.to_owned();
        self.deck_ends_mut(from).leave(entity);
        self.deck_ends_mut(to).enter(entity);
        self.drop_deck_known(entity);
        if !from_mine {
            // R17.10-02：明牌 `opp -> me` `DECK -> DECK` 转移同步清理 `opp_known_shuffled_targets`。
            self.cs
                .history
                .opp_known_shuffled_targets
                .shift_remove(&entity);
        }
        self.cs.history.deck_dredged.mine.swap_remove(&entity);
        self.cs.history.deck_dredged.opp.swap_remove(&entity);
        if self
            .cs
            .history
            .opp_anonymous_dredged_top
            .is_some_and(|(id, _)| id == entity)
        {
            self.cs.history.opp_anonymous_dredged_top = None;
        }
        if returning_home {
            // 明牌状态下被换控回原主牌库：若回我方则统一消费占位并恢复原态，再结算临时占领方（R17.17-03）。
            if to_mine {
                self.reconcile_my_deck_return(entity, &face, false);
                self.settle_deck_exit(entity, from_mine, &face, false);
            } else {
                self.settle_deck_exit(entity, from_mine, &face, false);
                if let Some(pending) = self.cs.pending_deck_exit.get_mut(&entity) {
                    pending.clear(false);
                    if pending.is_empty() {
                        self.cs.pending_deck_exit.shift_remove(&entity);
                    }
                }
                if !self.cs.history.opp_hidden_transformed.contains(&entity) {
                    self.deck_origins_mut(false).insert(entity, face);
                }
                self.deck_debited_mut(false).swap_remove(&entity);
            }
            self.note_deck_known(entity, to, card_id, DeckKnownSource::Reveal, None);
            return;
        }
        self.settle_deck_exit(entity, from_mine, &face, false);
        if !self.deck_debited(from_mine).contains(&entity) {
            self.deck_origins_mut(from_mine).entry(entity).or_default();
            self.cs
                .pending_deck_exit
                .entry(entity)
                .or_default()
                .set(from_mine);
        }
        if !self.original_deck_entity(entity, to_mine) {
            self.deck_generated_mut(to_mine).insert(entity);
        }
        self.record_deck_entry(entity, &face, false, to_mine);
        self.note_deck_known(entity, to, card_id, DeckKnownSource::Reveal, None);
    }

    /// 同实体回到牌库恢复自己的原始条目；新来源只计生成桶。隐藏快照保留已有身份。
    /// `snapshot_create`：合成快照把实体重放成 `CREATED→DECK`（换控入库恒为 false）。
    pub(super) fn record_deck_entry(
        &mut self,
        entity_id: i64,
        card_id: &str,
        snapshot_create: bool,
        mine: bool,
    ) {
        let origin = self.deck_origins(mine).get(&entity_id).cloned();
        let card_id = if card_id.is_empty() {
            origin.as_deref().unwrap_or("")
        } else {
            card_id
        };
        if snapshot_create
            && origin.as_deref() == Some(card_id)
            && !self.deck_debited(mine).contains(&entity_id)
        {
            return;
        }
        let same_card = !card_id.is_empty() && origin.as_deref() == Some(card_id);
        if same_card
            && self.original_deck_entity(entity_id, mine)
            && self.deck_debited_mut(mine).shift_remove(&entity_id)
        {
            if mine {
                self.inc_remaining(card_id);
            } else {
                self.opp_inc_remaining(card_id);
            }
        } else if !card_id.is_empty() {
            if mine {
                self.inc_created(card_id);
            }
            self.deck_origins_mut(mine)
                .insert(entity_id, card_id.to_string());
            self.deck_generated_mut(mine).insert(entity_id);
            self.deck_debited_mut(mine).shift_remove(&entity_id);
        } else if self.deck_generated(mine).contains(&entity_id)
            && (origin.is_none() || self.deck_debited(mine).contains(&entity_id))
        {
            if mine {
                self.inc_created("");
            }
            self.deck_origins_mut(mine).insert(entity_id, String::new());
            self.deck_debited_mut(mine).shift_remove(&entity_id);
        }
    }

    /// 从我方牌库抽到的这张是不是「并入牌库的备牌区复制」（Beatrix 的 10 张）。
    /// 本局生成 / 洗入的实体另算（它们本来就不在卡组条目里）。
    pub(super) fn is_sideboard_joined_copy(&mut self, entity_id: i64, card_id: &str) -> bool {
        if self.sideboard_joined.is_empty() || self.cs.my_deck_generated.contains(&entity_id) {
            return false;
        }
        self.dbf_of(card_id)
            .is_some_and(|dbf| self.sideboard_joined.contains(&dbf))
    }

    /// 进对手牌库的这张牌是不是我方效果放进去的。
    ///
    /// 我方的牌换控 + 换区同块（`from_controller` = 我）最直接；生成牌没有 `from_controller`，
    /// 旧实现按目标牌库的控制者判成「揭示」。改为依次看 CREATOR 的控制者、块发起方的控制者。
    pub(super) fn moved_into_deck_by_me(&self, ev: &ZoneEv<'_>) -> bool {
        let me = self.cs.my_player_id;
        if ev.from_controller.unwrap_or(ev.controller) == me {
            return true;
        }
        let ctx = ev.block_ctx;
        if ctx.creator_controller > 0 {
            return ctx.creator_controller == me;
        }
        ctx.block_controller == me
    }

    pub(in crate::tracker) fn original_deck_entity(&self, entity_id: i64, mine: bool) -> bool {
        self.deck_origins(mine).contains_key(&entity_id)
            && !self.deck_generated(mine).contains(&entity_id)
            && if mine {
                !self.cs.my_deck_transformed.contains(&entity_id)
            } else {
                !self.cs.history.opp_hidden_transformed.contains(&entity_id)
            }
    }

    /// 双侧仅认已有非空公开来源的原始牌库实体，绝不把匿名隐藏离库写入的 `""` 占位当作公开起始牌库证据（R17.2-05 / R17.5-03）；
    /// 隐藏离库占位期间也不按私有变形集合提前改变公开判定。
    pub(in crate::tracker) fn public_original_deck_entity(
        &self,
        entity_id: i64,
        mine: bool,
    ) -> bool {
        let hidden_retained = if mine {
            self.cs
                .history
                .deck_known
                .mine
                .get(&entity_id)
                .is_some_and(|e| e.hidden_left_deck)
        } else {
            self.cs
                .history
                .deck_known
                .opp
                .get(&entity_id)
                .is_some_and(|e| e.hidden_left_deck)
        };
        self.deck_origins(mine)
            .get(&entity_id)
            .is_some_and(|origin| !origin.is_empty())
            && !self.deck_generated(mine).contains(&entity_id)
            && (hidden_retained
                || if mine {
                    !self.cs.my_deck_transformed.contains(&entity_id)
                } else {
                    !self.cs.history.opp_hidden_transformed.contains(&entity_id)
                })
    }

    /// 明牌获得记录与并入备牌是明确例外；补证只取已有来源，不把原牌上的新 creator 当生成。
    /// 在离手采样时也读取这些事实：SHOW_ENTITY 可先移到 PLAY 才 Reveal，未必有明牌 HAND。
    pub(super) fn acquired_hand_entity(&mut self, entity_id: i64, card_id: &str) -> bool {
        self.cs.my_hand_gained.contains_key(&entity_id)
            || self.is_sideboard_joined_copy(entity_id, card_id)
            || (!self.original_deck_entity(entity_id, true)
                && (self.cs.my_deck_generated.contains(&entity_id)
                    || self.cs.my_deck_transformed.contains(&entity_id)
                    || self.cs.history.opp_deck_origin.contains_key(&entity_id)
                    || self.cs.history.my_hand_creator.contains_key(&entity_id)))
    }

    pub(super) fn deck_origins(&self, mine: bool) -> &IndexMap<i64, String> {
        if mine {
            &self.cs.my_deck_origin
        } else {
            &self.cs.history.opp_deck_origin
        }
    }

    pub(super) fn deck_origins_mut(&mut self, mine: bool) -> &mut IndexMap<i64, String> {
        if mine {
            &mut self.cs.my_deck_origin
        } else {
            &mut self.cs.history.opp_deck_origin
        }
    }

    pub(super) fn deck_debited(&self, mine: bool) -> &IndexSet<i64> {
        if mine {
            &self.cs.my_deck_debited
        } else {
            &self.cs.history.opp_deck_debited
        }
    }

    pub(super) fn deck_debited_mut(&mut self, mine: bool) -> &mut IndexSet<i64> {
        if mine {
            &mut self.cs.my_deck_debited
        } else {
            &mut self.cs.history.opp_deck_debited
        }
    }

    pub(super) fn deck_generated(&self, mine: bool) -> &IndexSet<i64> {
        if mine {
            &self.cs.my_deck_generated
        } else {
            &self.cs.history.opp_deck_generated
        }
    }

    pub(super) fn deck_generated_mut(&mut self, mine: bool) -> &mut IndexSet<i64> {
        if mine {
            &mut self.cs.my_deck_generated
        } else {
            &mut self.cs.history.opp_deck_generated
        }
    }

    /// 扣减对手卡组剩余张数。
    pub(in crate::tracker) fn opp_dec_remaining(&mut self, card_id: &str) {
        let Some(dbf) = self.opp_dbf_of(card_id) else {
            return;
        };
        if let Some(e) = self.cs.history.opp_deck.get_mut(dbf) {
            if e.remaining > 0 {
                e.remaining -= 1;
            }
        }
    }

    /// 增加对手卡组剩余张数。
    pub(super) fn opp_inc_remaining(&mut self, card_id: &str) {
        let Some(dbf) = self.opp_dbf_of(card_id) else {
            return;
        };
        if let Some(e) = self.cs.history.opp_deck.get_mut(dbf) {
            if e.remaining < e.initial {
                e.remaining += 1;
            }
        }
    }

    /// 我方牌库一张牌（身份已知）离库的扣账：生成牌只扣 created；卡组里还有卡库解析不出的新卡、
    /// 而这张卡库也查不到时（补丁日）先记进 `my_unresolved_draws` 不扣——不知道它是不是
    /// 那一行，等卡库更新后由 [`Tracker::refresh_names`] 重算；其余按卡组条目扣。
    pub(super) fn debit_my_deck_card(&mut self, entity_id: i64, card_id: &str) {
        if self.cs.my_deck_generated.contains(&entity_id) {
            self.dec_created_only(card_id);
        } else if self.cs.my_deck_transformed.contains(&entity_id) {
            // 原牌库槽位原地变形：已使牌库模型失真，不从 created 衍生账里误扣同名瘟疫/炸弹
        } else if self.has_imported_deck() {
            if self.cards.get_by_alias(card_id).is_none() && self.deck_has_unresolved_entries() {
                self.cs
                    .history
                    .my_unresolved_draws
                    .insert(entity_id, card_id.to_string());
            } else {
                self.dec_remaining(card_id);
            }
        }
    }

    /// Without a starting list, an ordinary draw supplies no evidence of an outside card.
    pub(super) fn drawn_face_outside_list(&mut self, entity_id: i64, card_id: &str) -> bool {
        self.has_imported_deck()
            && !self.cs.history.my_unresolved_draws.contains_key(&entity_id)
            && self.dbf_of(card_id).is_none()
    }

    /// 卡组条目里有卡库解析不出的 dbf（补丁日卡库落后）。
    pub(super) fn deck_has_unresolved_entries(&self) -> bool {
        self.deck
            .values()
            .any(|e| e.remaining > 0 && self.cards.get_by_dbf(e.dbf_id).is_none())
    }

    /// 卡库换了一份之后重算 `my_unresolved_draws`：现在解析得出、且在卡组里的补扣那一行；
    /// 解析得出却不在卡组里（或卡组已全部解析、这张仍查不到）的是卡组外的牌，还在手里就补记
    /// 「获得·异职业」；仍无从判断的留待下次。
    pub(in crate::tracker) fn reconcile_unresolved_draws(&mut self) {
        let pending = std::mem::take(&mut self.cs.history.my_unresolved_draws);
        for (entity_id, card_id) in pending {
            let known = self.cards.get_by_alias(&card_id).is_some();
            if !known && self.deck_has_unresolved_entries() {
                self.cs
                    .history
                    .my_unresolved_draws
                    .insert(entity_id, card_id);
                continue;
            }
            if known && self.dbf_of(&card_id).is_some() {
                self.dec_remaining(&card_id);
            } else if self.has_imported_deck() && self.cs.my_hand.contains_key(&entity_id) {
                self.cs.my_hand_gained.insert(
                    entity_id,
                    HandGained {
                        card_id,
                        foreign: true,
                    },
                );
            }
        }
    }

    /// 扣减我方卡组剩余张数。
    pub(super) fn dec_remaining(&mut self, card_id: &str) {
        if let Some(e) = self.deck.entry_of_mut(&*self.cards, card_id) {
            if e.remaining > 0 {
                e.remaining -= 1;
                return;
            }
        }
        self.dec_created_only(card_id);
    }

    /// 只扣减已知洗入牌，不修改原始卡组条目。
    pub(super) fn dec_created_only(&mut self, card_id: &str) {
        let cur = self.cs.created.get(card_id).copied().unwrap_or(0);
        if cur > 0 {
            self.cs.created.insert(card_id.to_string(), cur - 1);
            return;
        }
        // 隐藏洗入的牌离开牌库时才揭示身份：从未知桶扣
        let unk = self.cs.created.get("?").copied().unwrap_or(0);
        if unk > 0 {
            self.cs.created.insert("?".to_string(), unk - 1);
        }
    }

    /// 开局牌库复制：创建者在 deckModel.json 的 setupDeckCopyCreators
    /// 里（此前写死 `JAIL_430`）。规则表的集成测试直接读它，所以留 `pub`。
    pub fn is_azalina_copy(
        &self,
        creator_card_id: Option<&str>,
        creator_dbf_id: Option<i64>,
    ) -> bool {
        let by_dbf = creator_dbf_id.and_then(|d| self.card_id_of_dbf(d));
        let id = by_dbf.or_else(|| creator_card_id.map(str::to_string));
        id.is_some_and(|id| self.rules.copies_deck_at_setup(&id))
    }

    /// 增加我方卡组剩余张数。
    pub(super) fn inc_remaining(&mut self, card_id: &str) {
        if !self.has_imported_deck() {
            return;
        }
        if let Some(e) = self.deck.entry_of_mut(&*self.cards, card_id) {
            if e.remaining < e.initial {
                e.remaining += 1;
                return;
            }
        }
        self.inc_created(card_id);
    }

    /// 记录已知洗入牌。
    pub(super) fn inc_created(&mut self, card_id: &str) {
        let key = if card_id.is_empty() { "?" } else { card_id };
        let cur = self.cs.created.get(key).copied().unwrap_or(0);
        self.cs.created.insert(key.to_string(), cur + 1);
    }
}
