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

    /// 查询实体已知卡牌身份。
    pub(in crate::tracker) fn known_card_id_of_entity(&self, entity_id: i64) -> String {
        let pick = |s: Option<&String>| s.filter(|x| !x.is_empty()).cloned();
        pick(
            self.cs
                .history
                .deck_known
                .mine
                .get(&entity_id)
                .map(|e| &e.card_id),
        )
        .or_else(|| {
            pick(
                self.cs
                    .history
                    .deck_known
                    .opp
                    .get(&entity_id)
                    .map(|e| &e.card_id),
            )
        })
        .or_else(|| pick(self.cs.my_deck_origin.get(&entity_id)))
        .or_else(|| pick(self.cs.history.opp_deck_origin.get(&entity_id)))
        .or_else(|| pick(self.cs.my_hand.get(&entity_id)))
        .or_else(|| {
            self.cs
                .opp_hand
                .get(&entity_id)
                .and_then(|r| r.card_id.clone())
                .filter(|x| !x.is_empty())
        })
        .unwrap_or_default()
    }

    pub(super) fn note_deck_edge(
        &mut self,
        entity: i64,
        controller: i64,
        card_id: &str,
        edge: hm_contract::types::DeckPositionNamed,
        observed_cost: Option<i64>,
    ) {
        use hm_contract::types::DeckPositionNamed;

        if self.bg.bg_mode || entity <= 0 || controller <= 0 {
            return;
        }
        // 新的位置优先于揭示时缓存的绝对序号。
        self.cs.history.deck_positions.shift_remove(&entity);
        if edge == DeckPositionNamed::Top {
            self.cs
                .history
                .deck_positions
                .retain(|_, (owner, index)| *owner != controller || *index != 1);
        }
        self.note_deck_known(
            entity,
            controller,
            card_id,
            DeckKnownSource::Reveal,
            Some(DeckPosition::Named(edge)),
        );
        let observed_cost = observed_cost.filter(|cost| *cost >= 0);
        if let Some(cost) = observed_cost {
            self.cs.entity_cost.insert(entity, cost);
        }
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
        let known = if mine {
            &mut self.cs.history.deck_known.mine
        } else {
            &mut self.cs.history.deck_known.opp
        };
        if let Some(prev) = known.get_mut(&entity_id) {
            if prev.card_id != card_id {
                prev.observed_cost = None;
            }
            prev.card_id = card_id.to_string();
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
                position,
                source,
            },
        );
    }

    /// 删除实体的已知牌库位置。
    pub(super) fn drop_deck_known(&mut self, entity_id: i64) {
        self.cs.history.deck_positions.shift_remove(&entity_id);
        self.cs.history.deck_known.mine.shift_remove(&entity_id);
        self.cs.history.deck_known.opp.shift_remove(&entity_id);
    }

    /// 更新实体牌库位置。
    pub(super) fn note_deck_position(
        &mut self,
        entity_id: i64,
        controller: i64,
        position: i64,
        card_id: &str,
    ) {
        if self.bg.bg_mode || entity_id <= 0 || controller <= 0 {
            return;
        }
        let mine = controller == self.cs.my_player_id;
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
                    position: None,
                    source: DeckKnownSource::Reveal,
                },
            );
        }
        let Some(prev) = known.get_mut(&entity_id) else {
            return;
        };
        // 保留原始序号，输出 VM 时结合最新张数判顶 / 底，避免 counts 晚一拍导致误判。
        prev.position = Some(DeckPosition::Index(position));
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
            &mut self.cs.history.deck_known.mine
        } else {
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
        self.cs
            .history
            .deck_positions
            .retain(|_, (owner, _)| *owner != controller);
        if let Some(entity) = entity {
            self.note_deck_known(entity, controller, card_id, DeckKnownSource::Reveal, None);
        }
        let (ends, known) = if controller == self.cs.my_player_id {
            (
                &mut self.cs.history.deck_ends.mine,
                &mut self.cs.history.deck_known.mine,
            )
        } else {
            (
                &mut self.cs.history.deck_ends.opp,
                &mut self.cs.history.deck_known.opp,
            )
        };
        ends.move_top_to_bottom(entity);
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
        if let Some(origin) = block.origin.as_deref() {
            for creator in origin
                .creator
                .iter()
                .chain(origin.displayed_creator.iter())
                .filter(|c| c.entity_id > 0)
            {
                ends.check_top_creator(ev.entity_id, creator.entity_id);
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
        if previous > 0 && ev.from == "DECK" && (ev.to != "DECK" || ev.from_controller.is_some()) {
            self.deck_ends_mut(previous).leave(ev.entity_id);
        }
        if ev.controller > 0
            && ev.to == "DECK"
            && (ev.from != "DECK" || ev.from_controller.is_some())
        {
            self.deck_ends_mut(ev.controller).enter(ev.entity_id);
            self.note_top_creation(ev);
        }
        if ev.from == "DECK" && ev.to != "DECK" {
            self.drop_deck_known(ev.entity_id);
            if az_copy {
                self.deck_generated_mut(from_mine).insert(ev.entity_id);
            }
            if ev.card_id.is_empty() {
                // 身份未知（日志先移区、后揭示）：挂账
                self.deck_origins_mut(from_mine)
                    .entry(ev.entity_id)
                    .or_default();
                self.cs
                    .pending_deck_exit
                    .insert(ev.entity_id, PendingDeckExit { mine: from_mine });
            } else {
                self.settle_deck_exit(ev.entity_id, from_mine, ev.card_id);
            }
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
        // 隐藏挂账的实体又回到牌库：销账
        let pending_return = self.cs.pending_deck_exit.get(&ev.entity_id).copied();
        let to_mine = ev.controller == self.cs.my_player_id;
        let returning_to_same_deck = pending_return.is_some_and(|p| p.mine == to_mine);
        if returning_to_same_deck {
            self.cs.pending_deck_exit.shift_remove(&ev.entity_id);
            if !ev.card_id.is_empty() {
                if to_mine && self.cs.my_deck_generated.contains(&ev.entity_id) {
                    self.note_my_deck_reveal(ev.entity_id, ev.card_id, false);
                } else {
                    self.deck_origins_mut(to_mine)
                        .insert(ev.entity_id, ev.card_id.to_owned());
                }
            }
            self.deck_debited_mut(to_mine).shift_remove(&ev.entity_id);
            return;
        }
        if let Some(pending) = pending_return.filter(|p| p.mine != to_mine) {
            self.settle_deck_exit(ev.entity_id, pending.mine, ev.card_id);
        }
        if ev.from == "CREATED"
            && ev.synthesized_snapshot
            && ev.creator_card_id.is_none()
            && ev.creator_dbf_id.is_none()
            && !self.deck_origins(to_mine).contains_key(&ev.entity_id)
            && !self.deck_generated(to_mine).contains(&ev.entity_id)
        {
            // 合成快照把身份可见的原始库牌重放成 CREATED→DECK，且无 creator
            if !ev.card_id.is_empty() {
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
        let known = if from_mine {
            &self.cs.history.deck_known.mine
        } else {
            &self.cs.history.deck_known.opp
        };
        let face = if card_id.is_empty() {
            known
                .get(&entity)
                .map(|c| c.card_id.clone())
                .unwrap_or_default()
        } else {
            card_id.to_owned()
        };
        self.deck_ends_mut(from).leave(entity);
        self.deck_ends_mut(to).enter(entity);
        self.drop_deck_known(entity);
        self.settle_deck_exit(entity, from_mine, &face);
        if !self.original_deck_entity(entity, to_mine) {
            self.deck_generated_mut(to_mine).insert(entity);
        }
        self.record_deck_entry(entity, &face, false, to_mine);
        self.note_deck_known(entity, to, &face, DeckKnownSource::Reveal, None);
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
    }

    /// 明牌获得记录与并入备牌是明确例外；补证只取已有来源，不把原牌上的新 creator 当生成。
    /// 在离手采样时也读取这些事实：SHOW_ENTITY 可先移到 PLAY 才 Reveal，未必有明牌 HAND。
    pub(super) fn acquired_hand_entity(&mut self, entity_id: i64, card_id: &str) -> bool {
        self.cs.my_hand_gained.contains_key(&entity_id)
            || self.is_sideboard_joined_copy(entity_id, card_id)
            || (!self.original_deck_entity(entity_id, true)
                && (self.cs.my_deck_generated.contains(&entity_id)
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
