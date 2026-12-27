//! 重连重放：断线期间的场面重放、奥秘复原、牌库对账，以及回溯（rewind）。

use super::*;

impl Tracker {
    /// 缺失动作检查点的旧输入只对明确的 GAME_RESET 区移动做有限回退。
    /// 单个标签没有结束边界，不得据此抑制整回合的正常动作。
    /// `deck_reverse.rs` 的回溯判定也走这里，不另抄一份。
    pub(in crate::tracker) fn rewinding(&self, ev: &ZoneEv<'_>) -> bool {
        ev.block_ctx.in_game_reset
    }

    /// 回溯窗口里的逆向区移动：本回合抽到的牌回库 → 撤销那次抽牌；本回合进墓地的牌离开墓地 →
    /// 撤销墓地条目（与阵亡计数）。返回是否撤销了（撤销了的这次移动不再算洗入）。
    /// 没有回溯边界时什么都不做——正常对局里墓地的牌被复活仍算死过。
    pub(super) fn rewind_undo_zone(&mut self, ev: &ZoneEv<'_>, from_mine: bool) -> bool {
        if self.bg.bg_mode || !self.rewinding(ev) {
            return false;
        }
        if ev.from == "HAND" && ev.to == "DECK" && self.cs.turn_drawn.shift_remove(&ev.entity_id) {
            let (all, turn) = if from_mine {
                (
                    &mut self.cs.history.cards_drawn.mine,
                    &mut self.cs.cards_drawn_this_turn.mine,
                )
            } else {
                (
                    &mut self.cs.history.cards_drawn.opp,
                    &mut self.cs.cards_drawn_this_turn.opp,
                )
            };
            *all = (*all - 1).max(0);
            *turn = (*turn - 1).max(0);
            return true;
        }
        if ev.from == "GRAVEYARD" && ev.to != "GRAVEYARD" {
            if let Some(rec) = self.cs.turn_graved.shift_remove(&ev.entity_id) {
                let map = if rec.mine {
                    &mut self.cs.history.grave.mine
                } else {
                    &mut self.cs.history.grave.opp
                };
                if let Some(g) = map.get_mut(&rec.key) {
                    g.count -= 1;
                    if let Some(seq) = rec.death_seq {
                        g.deaths.retain(|death| death.seq != seq);
                    }
                    if g.count <= 0 {
                        map.shift_remove(&rec.key);
                    }
                }
                if rec.minion_died {
                    let (all, turn) = if rec.mine {
                        (
                            &mut self.cs.history.minions_died.mine,
                            &mut self.cs.minions_died_this_turn.mine,
                        )
                    } else {
                        (
                            &mut self.cs.history.minions_died.opp,
                            &mut self.cs.minions_died_this_turn.opp,
                        )
                    };
                    *all = (*all - 1).max(0);
                    *turn = (*turn - 1).max(0);
                }
                return true;
            }
        }
        false
    }

    /// 回溯窗口里同一实体的第二次打出 / 抽到：重放不是新的动作。
    /// 不在窗口里时只登记，返回 false。
    pub(super) fn rewind_replayed(&mut self, ev: &ZoneEv<'_>, played: bool) -> bool {
        let seen = if played {
            &mut self.cs.turn_played
        } else {
            &mut self.cs.turn_drawn
        };
        let fresh = seen.insert(ev.entity_id);
        !fresh && self.rewinding(ev)
    }

    /// 客户端内重连：快照重放开始前，把「在场 / 在手」集合整体移进
    /// [`ReconnectBoardReplay`]（见该类型的文档）。
    ///
    /// 类型未知的在场实体没有可还原的内容，直接清掉：重放命中时由管线第 7 步重新登记。
    /// 手牌保留实体与已知身份作基线，重放 CREATED → HAND 时重新登记入手回合与
    /// 获得标记另有 replay 表）。
    ///
    /// 快照按当前状态重新定义实体，值为 0 的标签不打印，断线期间失去的状态不会以 0 出现：
    /// 英雄血甲与攻击、场上随从的攻击 / 血量 / 伤害、武器攻击在这里清空，由快照里定义的标签重建
    /// （它们先于区移动到达），快照没给的保持未知；
    /// 实体关键词、场上随从的关键词位与手牌攻击在各自的重放区移动处清空（`on_zone`），由区移动
    /// 之后补发的标签重建。解析器已在快照前重置，此前未封口的打出不会再封口。
    ///
    /// 战棋局不做：战棋会话原样保留、由战棋包自己维护（阶段切换时按场上 + 手牌重算随从池，
    /// 这里清掉手牌会让重放前那一拍算少），追踪器这几张在场表在战棋局也不上屏；战棋侧
    /// `bg_my_play_minions` 的同类幽灵见报告（战斗期副本语义待真实日志）。
    pub(in crate::tracker) fn begin_reconnect_board_replay(&mut self) {
        self.abandon_unsealed_plays();
        if self.bg.bg_mode {
            self.bg.bg_shop.clear();
            self.bg.bg_shop_slots.clear();
            return;
        }
        let cs = &mut self.cs;
        cs.history.clear_repackaged_live_facts();
        // R17.9-02：重连断层期间无法观测对手手内变形/偷牌/移除，清空 Kingslayers 洗入目标防误标无关暗手牌。
        cs.history.opp_known_shuffled_targets.clear();
        cs.lightbug_bottles.clear();
        cs.secret_zone_owners.clear();
        cs.followup_discover_enchants.clear();
        cs.stitched_spells.clear();
        cs.saddle_up_hosts.clear();
        cs.player_generation_effects.clear();
        cs.map_offers.clear();
        cs.godfrey_queues.clear();
        cs.two_mana_payers.clear();
        cs.two_mana_last_card.clear();
        cs.two_mana_payment_order.clear();
        cs.one_mana_payers.clear();
        cs.one_mana_payment_order.clear();
        cs.hero_vitals.clear();
        cs.hero_atk.clear();
        cs.hero_frozen.clear();
        cs.hero_windfury.clear();
        cs.hero_attacks_this_turn.clear();
        cs.hero_extra_attacks_this_turn.clear();
        cs.hero_cannot_attack_heroes.clear();
        cs.hero_power_entity.clear();
        cs.hero_power_cards.clear();
        cs.board.clear();
        cs.weapon_atk.clear();
        cs.weapon_cannot_attack_heroes.clear();
        let hand = std::mem::take(&mut cs.my_hand);
        cs.reconnect_board_replay = ReconnectBoardReplay {
            minions: std::mem::take(&mut cs.minions_in_play),
            secrets: std::mem::take(&mut cs.active_secrets),
            hidden_secret_plays: std::mem::take(&mut cs.hidden_secret_plays),
            secret_creators: std::mem::take(&mut cs.secret_creators),
            secret_hand_origins: std::mem::take(&mut cs.secret_hand_origins),
            opp_known_secrets: std::mem::take(&mut cs.opp_known_secrets),
            secret_classes: std::mem::take(&mut cs.secret_classes),
            secret_locked: std::mem::take(&mut cs.secret_locked),
            my_secret_cards: std::mem::take(&mut cs.my_secret_cards),
            effects: std::mem::take(&mut cs.effects),
            void_cards: std::mem::take(&mut cs.history.void_cards),
            hand_baseline: Some(hand),
        };
        cs.unknown_type_in_play.clear();
        cs.board_positions.clear();
    }

    /// 区移动入口的重放钩子（pipeline 之前）：合成快照的 `CREATED→<区>` 命中基线即按重放给出的区
    /// 还原或补记；第一条非快照的区移动到达时收尾，未命中的整体丢弃（断线期间离场的实体不留幽灵）。
    ///
    /// 还原放在 pipeline 之前：后续步骤看到的是「已在场」——场序（`seq`）、奥秘排除集
    /// （由 apply_secrets_zone 的重连分支处理），持续物状态也沿用断线前记录。
    ///
    /// 隐藏实体按已知来源补出卡号时返回补出的卡号，这次区移动之后的步骤都按它走。
    pub(super) fn apply_reconnect_replay(&mut self, ev: &ZoneEv<'_>, mine: bool) -> Option<String> {
        if !ev.synthesized_snapshot {
            if !self.cs.reconnect_board_replay.is_idle() {
                self.finish_reconnect_board_replay();
            }
            return None;
        }
        if ev.from != "CREATED" {
            return None;
        }
        let (drawn_from_my_deck, replayed_card_id) = self.reconcile_replayed_deck(ev, mine);
        let ev = &ZoneEv {
            card_id: replayed_card_id.as_deref().unwrap_or(ev.card_id),
            ..*ev
        };
        let eid = ev.entity_id;
        let replay = &mut self.cs.reconnect_board_replay;
        let minion = replay.minions.shift_remove(&eid);
        let effect = replay.effects.shift_remove(&eid);
        if let Some(mut card) = replay
            .void_cards
            .shift_remove(&eid)
            .filter(|_| ev.to == "SETASIDE" && ev.controller > 0)
        {
            card.controller = ev.controller;
            if !ev.card_id.is_empty() {
                card.card_id = ev.card_id.to_owned();
            }
            self.cs.history.void_cards.insert(eid, card);
        }
        let in_hand_before = replay.hand_baseline.as_ref().map(|b| b.contains_key(&eid));
        // A slot previously tracked on the opponent's side cannot carry its
        // exclusions or source to our side after a disconnected transfer.
        let returned_to_same_side = (!replay.secrets.contains_key(&eid)
            && !replay.hidden_secret_plays.contains_key(&eid))
            || (ev.controller > 0 && !mine);
        if ev.to == "SECRET"
            && returned_to_same_side
            && replay
                .secret_hand_origins
                .get(&eid)
                .is_none_or(|origin| origin.controller == ev.controller)
        {
            self.restore_replayed_secret(eid);
        } else {
            self.drop_replayed_secret(eid);
        }
        // 任务与持续法术在 SECRET 区，武器 / 地标 / 玩家附魔在 PLAY 区。
        let effect_in_play = effect
            .as_ref()
            .is_some_and(|e| !matches!(e.kind, EffectKind::Quest | EffectKind::Objective));
        let effect_stays = effect.as_ref().is_some_and(|e| {
            if matches!(e.kind, EffectKind::Quest | EffectKind::Objective) {
                ev.to == "SECRET"
            } else {
                ev.to == "PLAY"
            }
        });
        let minion_stays = minion.is_some() && ev.to == "PLAY";
        let left_play = (minion.is_some() && !minion_stays) || (effect_in_play && !effect_stays);
        if !self.bg.bg_mode && ev.to == "GRAVEYARD" {
            // 断线期间阵亡：原在场的随从 / 武器（地标离场不算「阵亡」，collect_grave 也不收）
            let dead = minion.as_ref().map(|m| m.card_id.clone()).or_else(|| {
                effect
                    .as_ref()
                    .filter(|e| e.kind == EffectKind::Weapon)
                    .map(|e| e.card_id.clone())
            });
            if let Some(card_id) = dead {
                self.note_died_while_disconnected(ev, mine, &card_id);
            }
        }
        if left_play {
            self.clear_constructed_board_combat(eid);
            self.cs.weapon_atk.shift_remove(&eid);
        }
        if let Some(mut rec) = minion.filter(|_| minion_stays) {
            rec.hand_play_turn = None;
            self.cs.minions_in_play.insert(eid, rec);
        }
        if let Some(mut e) = effect.filter(|_| effect_stays) {
            if matches!(e.kind, EffectKind::Weapon | EffectKind::Location) {
                e.durability = None;
                e.damage = None;
                e.atk = None;
                e.cooldown = None;
            }
            self.cs.effects.insert(eid, e);
        }
        if mine && !self.bg.bg_mode && ev.to == "HAND" && in_hand_before == Some(false) {
            self.note_drawn_while_disconnected(ev, drawn_from_my_deck);
        }
        replayed_card_id
    }

    /// 重放命中一个断线前在场的奥秘：排除集 / 来源 / 已知身份 / 职业 / 锁定一并回填。
    pub(super) fn restore_replayed_secret(&mut self, eid: i64) {
        let replay = &mut self.cs.reconnect_board_replay;
        let elims = replay.secrets.shift_remove(&eid);
        let hidden_play = replay.hidden_secret_plays.shift_remove(&eid);
        let creator = replay.secret_creators.shift_remove(&eid);
        let known = replay.opp_known_secrets.shift_remove(&eid);
        let class = replay.secret_classes.shift_remove(&eid);
        let locked = replay.secret_locked.shift_remove(&eid);
        let mine = replay.my_secret_cards.shift_remove(&eid);
        if let Some(set) = elims {
            self.cs.active_secrets.insert(eid, set);
        }
        if let Some(seq) = hidden_play {
            self.cs.hidden_secret_plays.insert(eid, seq);
        }
        if let Some(c) = creator {
            self.cs.secret_creators.insert(eid, c);
        }
        if let Some(origin) = replay.secret_hand_origins.shift_remove(&eid) {
            self.cs.secret_hand_origins.insert(eid, origin);
        }
        if let Some(k) = known {
            self.cs.opp_known_secrets.insert(eid, k);
        }
        if let Some(c) = class {
            self.cs.secret_classes.insert(eid, c);
        }
        if locked {
            self.cs.secret_locked.insert(eid);
        }
        if let Some(c) = mine {
            self.cs.my_secret_cards.insert(eid, c);
        }
    }

    /// 重放给出的区不是 SECRET：这个奥秘断线期间已离场（触发 / 被摧毁），基线里的一切都作废。
    pub(super) fn drop_replayed_secret(&mut self, eid: i64) {
        let replay = &mut self.cs.reconnect_board_replay;
        replay.secrets.shift_remove(&eid);
        replay.hidden_secret_plays.shift_remove(&eid);
        replay.secret_creators.shift_remove(&eid);
        replay.secret_hand_origins.shift_remove(&eid);
        replay.opp_known_secrets.shift_remove(&eid);
        replay.secret_classes.shift_remove(&eid);
        replay.secret_locked.shift_remove(&eid);
        replay.my_secret_cards.shift_remove(&eid);
    }

    /// 快照重放结束：没被命中的基线就是断线期间离场的实体，整体丢弃（随从 / 武器的战斗状态一并清）。
    ///
    /// 快照里根本没重放的随从（墓地实体若不在快照里，⏳ 真实客户端内重连日志待证）无从判断是阵亡、
    /// 回手还是被移出游戏，只丢不补记墓地。
    pub(super) fn finish_reconnect_board_replay(&mut self) {
        let replay = std::mem::take(&mut self.cs.reconnect_board_replay);
        for eid in replay.minions.keys().chain(replay.effects.keys()) {
            self.clear_constructed_board_combat(*eid);
            self.cs.weapon_atk.shift_remove(eid);
        }
    }

    /// 断线期间阵亡：原在场、快照重放成 `CREATED→GRAVEYARD` 的随从 / 武器，按
    /// `PLAY→GRAVEYARD` 补记墓地（`died`）与全局阵亡数。
    ///
    /// 回合不可考：墓地的死亡回合记成重连所在回合，「本回合阵亡」不补；也不触发奥秘——断线期间的
    /// 动作不是本方能观察到的动作边界。管线第 5 步看到的仍是 `from = CREATED`，不会重复记。
    pub(super) fn note_died_while_disconnected(
        &mut self,
        ev: &ZoneEv<'_>,
        mine: bool,
        card_id: &str,
    ) {
        let dead = ZoneEv {
            from: "PLAY",
            card_id: if ev.card_id.is_empty() {
                card_id
            } else {
                ev.card_id
            },
            ..*ev
        };
        if dead.card_id.is_empty() {
            return;
        }
        self.collect_grave(mine, &dead);
        if self.card_type_alias(dead.card_id).as_deref() == Some("MINION") {
            if mine {
                self.cs.history.minions_died.mine += 1;
            } else {
                self.cs.history.minions_died.opp += 1;
            }
        }
    }

    /// 先按旧牌库记录扣减，再补充新揭示的身份；身份未知的原始牌继续挂账。
    /// 生成牌的空来源代表「?」桶，即使刚揭示的卡号已有一张明牌，也从未知数扣减。
    /// R17.17-03（统一入口 II）：结算我方离库时消费 `opp_to_me_placeholders` 并按 `started_on_opp` /
    /// `setup_copy` / `mine_origin` 精准扣账，杜绝多轮双偷直出或阿扎莉娜跨侧复刻误扣无关 `"?"` / 剩余张数。
    pub(in crate::tracker) fn settle_deck_exit(
        &mut self,
        entity_id: i64,
        mine: bool,
        revealed_id: &str,
        setup_copy: bool,
    ) -> bool {
        use crate::tracker::session::PreStealMineOrigin;

        let pending = self.cs.pending_deck_exit.get(&entity_id).copied();
        let has_mine_accounting = mine
            && pending.is_some_and(|p| {
                p.opp_to_me_placeholders > 0 || p.mine_origin_saved || p.started_on_opp
            });
        // 跨侧偷牌挂账严禁在 `revealed_id` 为空时消费占位或读取原态（零泄漏）。
        if has_mine_accounting && revealed_id.is_empty() {
            return false;
        }
        let placeholders = if mine && !revealed_id.is_empty() {
            pending.map_or(0, |p| p.opp_to_me_placeholders)
        } else {
            0
        };
        let newly_debited = !self.deck_debited(mine).contains(&entity_id);
        let origin = self.deck_origins(mine).get(&entity_id).cloned();
        let generated = self.deck_generated(mine).contains(&entity_id)
            || (!mine && self.cs.history.opp_hidden_transformed.contains(&entity_id));
        let card_id = origin
            .as_deref()
            .filter(|id| !id.is_empty())
            .unwrap_or(revealed_id);
        if newly_debited {
            if card_id.is_empty() && !generated && !has_mine_accounting {
                return false;
            }
            for _ in 0..placeholders {
                self.dec_created_only("");
            }
            if mine {
                let p = pending.unwrap_or_default();
                let uncounted_setup_copy = setup_copy
                    && !revealed_id.is_empty()
                    && ((p.mine_origin_saved && p.mine_origin == PreStealMineOrigin::StartingDeck)
                        || (!p.mine_origin_saved
                            && !self.cs.my_deck_generated.contains(&entity_id)));
                if (!revealed_id.is_empty() && p.started_on_opp) || uncounted_setup_copy {
                    self.cs.my_deck_generated.insert(entity_id);
                } else if !revealed_id.is_empty() && p.mine_origin_saved {
                    match p.mine_origin {
                        PreStealMineOrigin::StartingDeck => {
                            self.cs.my_deck_generated.swap_remove(&entity_id);
                            self.debit_my_deck_card(entity_id, card_id);
                        }
                        PreStealMineOrigin::GeneratedUnknown => {
                            self.cs.my_deck_generated.insert(entity_id);
                            self.debit_my_deck_card(entity_id, "");
                        }
                        PreStealMineOrigin::GeneratedKnown => {
                            self.cs.my_deck_generated.insert(entity_id);
                            self.debit_my_deck_card(entity_id, card_id);
                        }
                    }
                } else {
                    let debit_id = if generated && origin.as_deref() == Some("") {
                        ""
                    } else {
                        card_id
                    };
                    self.debit_my_deck_card(entity_id, debit_id);
                }
            } else if !generated {
                self.opp_dec_remaining(card_id);
            }
            self.deck_debited_mut(mine).insert(entity_id);
            let keep_hidden = revealed_id.is_empty()
                && if mine {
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
            if !keep_hidden {
                self.drop_deck_known_side(entity_id, mine);
            }
        } else if placeholders > 0 {
            for _ in 0..placeholders {
                self.dec_created_only("");
            }
        }
        if origin.as_ref().is_none_or(String::is_empty)
            && !revealed_id.is_empty()
            && if mine {
                !self.cs.my_deck_transformed.contains(&entity_id)
            } else {
                !self.cs.history.opp_hidden_transformed.contains(&entity_id)
            }
        {
            self.deck_origins_mut(mine)
                .insert(entity_id, revealed_id.to_string());
        }
        if let Some(entry) = self.cs.pending_deck_exit.get_mut(&entity_id) {
            entry.clear(mine);
            if mine && !revealed_id.is_empty() {
                entry.clear_mine_accounting();
            }
            if entry.is_empty() {
                self.cs.pending_deck_exit.shift_remove(&entity_id);
            }
        }
        newly_debited
    }

    /// 按双侧挂账位结算实体已揭示的离库（先结我方再结对手，各清各侧位，R17.6-04 / R17.17-03）。
    pub(in crate::tracker) fn settle_pending_deck_exit(
        &mut self,
        entity_id: i64,
        card_id: &str,
        setup_copy: bool,
    ) {
        let Some(pending) = self.cs.pending_deck_exit.get(&entity_id).copied() else {
            return;
        };
        if pending.has_mine_accounting() {
            self.settle_deck_exit(entity_id, true, card_id, setup_copy);
        }
        if pending.opp {
            self.settle_deck_exit(entity_id, false, card_id, false);
        }
    }

    /// FULL_ENTITY 的当前区域没有旧区域：只用既有来源对齐牌库，不推测未观察的打出 / 阵亡。
    /// 返回是否确认从我方牌库离开，用于既有「断线期间入手」抽牌口径；隐藏实体按已知来源补出卡号时
    /// 一并返回补出的卡号。
    pub(super) fn reconcile_replayed_deck(
        &mut self,
        ev: &ZoneEv<'_>,
        mine: bool,
    ) -> (bool, Option<String>) {
        if self.bg.bg_mode {
            return (false, None);
        }
        let eid = ev.entity_id;
        let hidden_opp_dest =
            !mine && ev.card_id.is_empty() && matches!(ev.to, "HAND" | "SECRET" | "SETASIDE");
        let hidden_opp_deck = !mine && ev.card_id.is_empty() && ev.to == "DECK";
        for side in [true, false] {
            // R17.2-05 / R17.5-01：对手侧 `ev.card_id.is_empty()`（无论目标区）或对手侧回填时，
            // 均禁止将 `deck_known` 回填到 `deck_origins`；我方 `deck_known.mine` 同样排除 `hidden_left_deck`。
            if (!mine && ev.card_id.is_empty()) || (!side && ev.card_id.is_empty()) {
                continue;
            }
            let known = if side {
                self.cs
                    .history
                    .deck_known
                    .mine
                    .get(&eid)
                    .filter(|r| !r.hidden_left_deck && !r.post_transform)
            } else {
                self.cs
                    .history
                    .deck_known
                    .opp
                    .get(&eid)
                    .filter(|r| !r.hidden_left_deck && !r.post_transform)
            };
            let transformed = if side {
                self.cs.my_deck_transformed.contains(&eid)
            } else {
                self.cs.history.opp_hidden_transformed.contains(&eid)
            };
            if (!side || self.cs.reconnect_board_replay.hand_baseline.is_some())
                && !transformed
                && !self.deck_origins(side).contains_key(&eid)
            {
                if let Some(card_id) = known.map(|r| r.card_id.clone()) {
                    self.deck_origins_mut(side).insert(eid, card_id);
                }
            }
        }
        let mut replayed_card_id = None;
        if ev.card_id.is_empty() {
            if hidden_opp_dest {
                // 对手隐藏目标区（HAND / SECRET / SETASIDE）重连快照绝不回退到牌库来源，
                // 仅允许沿用断线前已经公开的对手手牌或公开已知奥秘身份（R17.1-01 零泄漏）。
                let public_known = self
                    .cs
                    .reconnect_opp_hand_replay
                    .get(&eid)
                    .and_then(|r| r.card_id.as_ref())
                    .filter(|id| !id.is_empty())
                    .or_else(|| {
                        (ev.to == "SECRET")
                            .then(|| {
                                self.cs
                                    .reconnect_board_replay
                                    .opp_known_secrets
                                    .get(&eid)
                                    .or_else(|| self.cs.opp_known_secrets.get(&eid))
                            })
                            .flatten()
                            .filter(|id| !id.is_empty())
                    });
                replayed_card_id = public_known.cloned();
            } else if hidden_opp_deck {
                // R17.5-01：对手隐藏牌库重连快照绝不从 `deck_origins` 恢复 `replayed_card_id`，
                // 杜绝被暗偷到对手牌库的我方实体（带有 `my_deck_origin`）在重连时明牌写入 `opp_vm().deck_known`。
            } else {
                // R17.6-03 / R17.7-04 / R17.8-06：我方隐藏牌库（`mine && ev.to == "DECK"`）绝不跨侧扫描
                // `opp_deck_origin`、`reconnect_opp_hand_replay` 或对手在场随从/持续物，
                // 且对已挂账或标记 `hidden_left_deck` 的我方实体禁止从 `my_deck_origin` 恢复 `replayed_card_id`。
                let hidden_mine_deck = mine && ev.to == "DECK";
                let hidden_mine_return = hidden_mine_deck
                    && (self.cs.pending_deck_exit.get(&eid).is_some_and(|p| p.mine)
                        || self
                            .cs
                            .history
                            .deck_known
                            .mine
                            .get(&eid)
                            .is_some_and(|e| e.hidden_left_deck));
                let prior_owner = if hidden_mine_deck {
                    (!hidden_mine_return
                        && self.deck_origins(mine).contains_key(&eid)
                        && !self.deck_debited(mine).contains(&eid))
                    .then_some(mine)
                } else {
                    [mine, !mine].into_iter().find(|side| {
                        self.deck_origins(*side).contains_key(&eid)
                            && !self.deck_debited(*side).contains(&eid)
                    })
                };
                let known_hand = self
                    .cs
                    .reconnect_board_replay
                    .hand_baseline
                    .as_ref()
                    .and_then(|hand| hand.get(&eid))
                    .or_else(|| {
                        self.cs
                            .reconnect_my_hand_gained_replay
                            .get(&eid)
                            .map(|r| &r.card_id)
                    })
                    .or_else(|| {
                        (!hidden_mine_deck)
                            .then(|| {
                                self.cs
                                    .reconnect_opp_hand_replay
                                    .get(&eid)
                                    .and_then(|r| r.card_id.as_ref())
                            })
                            .flatten()
                    });
                let known = known_hand
                    .filter(|id| !id.is_empty())
                    .or_else(|| {
                        self.cs
                            .reconnect_board_replay
                            .minions
                            .get(&eid)
                            .filter(|r| !hidden_mine_deck || r.controller == self.cs.my_player_id)
                            .map(|r| &r.card_id)
                            .filter(|id| !id.is_empty())
                    })
                    .or_else(|| {
                        self.cs
                            .reconnect_board_replay
                            .effects
                            .get(&eid)
                            .filter(|r| !hidden_mine_deck || r.controller == self.cs.my_player_id)
                            .map(|r| &r.card_id)
                            .filter(|id| !id.is_empty())
                    })
                    .or_else(|| {
                        prior_owner
                            .and_then(|side| self.deck_origins(side).get(&eid))
                            .filter(|id| !id.is_empty())
                    })
                    .or_else(|| {
                        (!hidden_mine_return)
                            .then(|| self.deck_origins(mine).get(&eid))
                            .flatten()
                            .filter(|id| !id.is_empty())
                    });
                replayed_card_id = known.cloned();
            }
        }
        let card_id = replayed_card_id.as_deref().unwrap_or(ev.card_id);
        let keep_hidden_opp_reconnect = hidden_opp_dest && replayed_card_id.is_none();
        let keep_hidden_opp_any =
            (hidden_opp_dest || hidden_opp_deck) && replayed_card_id.is_none();
        let keep_hidden_cross_deck =
            ev.card_id.is_empty() && ev.to == "DECK" && replayed_card_id.is_none();
        if keep_hidden_opp_reconnect {
            // 纯公开条件：断线期间新现的对手隐藏手牌 / 奥秘 / 置外实体同步推进双侧公开计数，
            // 并无论实体已知与否对称置位 `pending_deck_exit[eid].opp = true`（R17.2-05 / R17.6-01 / R17.6-04）。
            let newly_hidden_in_zone = match ev.to {
                "HAND" => !self.cs.reconnect_opp_hand_replay.contains_key(&eid),
                "SECRET" => !self.cs.reconnect_board_replay.secrets.contains_key(&eid),
                "SETASIDE" => !self.cs.reconnect_board_replay.void_cards.contains_key(&eid),
                _ => false,
            };
            if newly_hidden_in_zone {
                self.cs.history.opp_hidden_non_top_exits =
                    self.cs.history.opp_hidden_non_top_exits.saturating_add(1);
                self.cs.history.deck_ends.opp.on_hidden_non_top_exit();
                self.cs.history.my_hidden_non_top_exits =
                    self.cs.history.my_hidden_non_top_exits.saturating_add(1);
                self.cs.history.deck_ends.mine.on_hidden_non_top_exit();
                if !self.deck_debited(false).contains(&eid) {
                    self.cs.pending_deck_exit.entry(eid).or_default().opp = true;
                }
            }
            // R17.8-04：移除按私有 `deck_known.opp` 补挂 `pending_deck_exit[eid].opp` 的分支，
            // 仅保留 `hidden_left_deck = true`；断线前对手挂账已由 `ReconnectHistory::opp_pending_deck_exit` 无条件持久化。
            if let Some(entry) = self.cs.history.deck_known.opp.get_mut(&eid) {
                entry.hidden_left_deck = true;
            }
        }
        if keep_hidden_opp_any {
            // R17.3-03 / R17.7-01：对手隐藏目标区及隐藏牌库（含断线期 `DECK -> DECK` 暗偷）
            // 均不得残留牌库阶段 `entity_cost` / `entity_alternate_cost` / `old_god_cost_reads`。
            self.cs.entity_cost.shift_remove(&eid);
            self.cs.entity_alternate_cost.shift_remove(&eid);
            self.cs.history.old_god_cost_reads.shift_remove(&eid);
            if let Some(entry) = self.cs.history.deck_known.mine.get_mut(&eid) {
                entry.hidden_left_deck = true;
            }
            if let Some(entry) = self.cs.history.deck_known.opp.get_mut(&eid) {
                entry.hidden_left_deck = true;
            }
        }
        if keep_hidden_cross_deck && mine {
            if let Some(entry) = self.cs.history.deck_known.opp.get_mut(&eid) {
                entry.hidden_left_deck = true;
            }
        }
        if mine
            && ev.to == "HAND"
            && !card_id.is_empty()
            && !self.original_deck_entity(eid, true)
            && self.cs.reconnect_opp_hand_replay.contains_key(&eid)
        {
            self.cs.my_hand_gained.insert(
                eid,
                HandGained {
                    card_id: card_id.to_owned(),
                    foreign: false,
                },
            );
        }
        let mut from_my_deck = false;
        for side in [true, false] {
            let has_origin = self.deck_origins(side).contains_key(&eid);
            let has_pending = self
                .cs
                .pending_deck_exit
                .get(&eid)
                .is_some_and(|p| p.has(side));
            if !has_origin && !has_pending {
                continue;
            }
            if self.deck_debited(side).contains(&eid) {
                continue;
            }
            let origin = self
                .deck_origins(side)
                .get(&eid)
                .cloned()
                .unwrap_or_default();
            let stays_in_deck = side == mine && ev.to == "DECK";
            let changed_in_deck = stays_in_deck
                && !card_id.is_empty()
                && origin != card_id
                && (!origin.is_empty() || self.deck_generated(side).contains(&eid));
            if stays_in_deck && !changed_in_deck {
                continue;
            }
            if keep_hidden_opp_any || (keep_hidden_cross_deck && side != mine) {
                if keep_hidden_opp_reconnect && !side {
                    self.cs.pending_deck_exit.entry(eid).or_default().opp = true;
                }
                continue;
            }
            let original = self.original_deck_entity(eid, side);
            let settled = self.settle_deck_exit(eid, side, card_id, false);
            from_my_deck |= side && settled;
            if changed_in_deck && original {
                if side {
                    self.cs.deck_model_tainted.mine = true;
                } else {
                    self.cs.deck_model_tainted.opp = true;
                }
                self.deck_generated_mut(side).insert(eid);
            }
        }
        // 已在手 / 场上的他方来源也可能回到本方库；仅公开可见卡面才写入生成集合，避免断线期隐藏偷牌分叉（R17.6-03）。
        if ev.to == "DECK"
            && !card_id.is_empty()
            && self.deck_origins(!mine).contains_key(&eid)
            && !self.original_deck_entity(eid, mine)
        {
            self.deck_generated_mut(mine).insert(eid);
        }
        (from_my_deck, replayed_card_id)
    }

    /// 重连的新入手牌：确认旧我方库来源时保留其抽牌口径；无来源时沿用无 creator 的推断。
    /// 对手来源不能扣我方同名牌。只补全局抽牌，不补未知回合或触发奥秘。
    pub(super) fn note_drawn_while_disconnected(&mut self, ev: &ZoneEv<'_>, from_my_deck: bool) {
        let eid = ev.entity_id;
        if from_my_deck {
            self.cs.history.cards_drawn.mine += 1;
            return;
        }
        if ev.card_id.is_empty()
            || ev.creator_card_id.is_some()
            || ev.creator_dbf_id.is_some()
            || self.cs.my_deck_debited.contains(&eid)
            || self.cs.history.opp_deck_origin.contains_key(&eid)
            || self.cs.reconnect_opp_hand_replay.contains_key(&eid)
        {
            return;
        }
        if self.settle_deck_exit(eid, true, ev.card_id, false) {
            self.cs.history.cards_drawn.mine += 1;
        }
    }
}
