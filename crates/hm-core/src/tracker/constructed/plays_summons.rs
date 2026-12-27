//! 手牌区离开、双方落区、出牌与衍生召唤记账。

use indexmap::IndexMap;

use crate::card_id::{is_the_coin, strip_set_prefix};
use hm_contract::types::{MatchSide, OppHandOrigin};

use crate::rules::secrets::{SecretTrigger, SecretTriggerCtx};
use crate::tracker::session::{
    HandEnterTurn, HandGained, OppPlay, OppSummonedRec, PlayedPoolEvidence,
};
use crate::tracker::Tracker;

use super::{is_play_move, SecretTriggerQueue, ZoneEv};

impl Tracker {
    /* ═══════════ 牌库知识模型 ═══════════ */

    /* ═══════════ ZONE_PIPELINE 各步 ═══════════ */

    /// pipeline 2：手牌侧清理。
    pub(super) fn apply_hand_zone(&mut self, ev: &ZoneEv<'_>, from_mine: bool) {
        if ev.from != "HAND" || ev.to == "HAND" {
            return;
        }
        if !from_mine && !ev.identity_changed && !ev.synthesized_snapshot {
            self.reveal_ordered_draw(ev.entity_id, ev.card_id);
        }
        // 非起始卡组牌打出计数：登记删除前采样
        // 被效果从手牌拉上场（无 PLAY 块）不是「打出」：HAND→PLAY 只认 being_played
        let played_now = is_play_move(ev);
        if played_now && !self.bg.bg_mode && !ev.card_id.is_empty() {
            if from_mine {
                if self.acquired_hand_entity(ev.entity_id, ev.card_id) {
                    self.cs.history.not_in_deck_played.mine += 1;
                    *self
                        .cs
                        .history
                        .not_in_deck_cards
                        .mine
                        .entry(ev.card_id.to_owned())
                        .or_insert(0) += 1;
                }
            } else {
                let hand_generated = self.cs.opp_hand.get(&ev.entity_id).is_some_and(|rec| {
                    rec.origin == OppHandOrigin::Created || rec.creator_card_id.is_some()
                });
                if hand_generated {
                    self.cs.history.not_in_deck_played.opp += 1;
                    *self
                        .cs
                        .history
                        .not_in_deck_cards
                        .opp
                        .entry(ev.card_id.to_owned())
                        .or_insert(0) += 1;
                }
                let is_generated = hand_generated
                    || ev.creator_card_id.is_some()
                    || ev.creator_dbf_id.is_some()
                    || ev.block_ctx.creator_entity_id.is_some()
                    || self.cs.entity_creator_id.contains_key(&ev.entity_id)
                    || self.cs.history.opp_deck_generated.contains(&ev.entity_id)
                    || self
                        .cs
                        .history
                        .opp_hidden_transformed
                        .contains(&ev.entity_id);
                if !is_generated
                    && self
                        .cards
                        .get_by_alias(ev.card_id)
                        .and_then(|c| c.rune_cost)
                        .is_some_and(|rc| rc.frost > 0 || rc.unholy > 0)
                {
                    self.cs.history.opp_starter_off_blood_played = true;
                }
            }
        }
        if from_mine {
            self.cs.my_hand_gained.shift_remove(&ev.entity_id);
            self.cs.my_hand.shift_remove(&ev.entity_id);
            self.cs.history.my_hand_creator.shift_remove(&ev.entity_id);
            if !ev.being_played {
                self.cs.held_spell_casts.shift_remove(&ev.entity_id);
            }
        } else {
            if ev.during_mulligan && ev.to == "DECK" {
                self.cs.history.mulligan_count += 1;
            }
            if !ev.card_id.is_empty() && !ev.identity_changed {
                self.propagate_card_copy_links(ev.entity_id, ev.card_id);
            }
            self.unlink_opp_hand_copy_links(ev.entity_id);
            self.cs.opp_hand.shift_remove(&ev.entity_id);
            self.cs
                .generated_hand_cost_enchants
                .retain(|_, (target, _)| *target != ev.entity_id);
            // 离开对手手牌即不再是「被偷在手」
            self.cs.history.stolen_hand.shift_remove(&ev.entity_id);
            self.clear_hand_buffs(ev.entity_id);
        }
    }

    /// pipeline 3a：去向方为我。
    pub(super) fn apply_my_dest_zone(&mut self, ev: &ZoneEv<'_>, from_mine: bool, az_copy: bool) {
        let pending_exit = self.cs.pending_deck_exit.get(&ev.entity_id).copied();
        if let Some(pending) = pending_exit.filter(|_| !ev.card_id.is_empty()) {
            let az = pending.has_mine_accounting() && az_copy;
            self.settle_pending_deck_exit(ev.entity_id, ev.card_id, az);
        }
        // 调度阶段抽牌不计；从对手牌库拉来的不算「抽牌」
        if ev.from == "DECK"
            && ev.to == "HAND"
            && from_mine
            && !ev.during_mulligan
            && !ev.setup_phase
            && !self.rewind_replayed(ev, false)
        {
            self.cs.history.cards_drawn.mine += 1;
            self.cs.cards_drawn_this_turn.mine += 1;
            // Older or synthetic streams can supply only the moves, without
            // a root action or the game's separate draw count.
            if ev.block_ctx.secret_action.is_none()
                && !ev.synthesized_snapshot
                && !ev.block_ctx.in_game_reset
                && self.cs.unobserved_turn.is_none()
                && self.cs.cards_drawn_this_turn.mine == 2
            {
                self.begin_secret_action();
                self.fire_secret_trigger(SecretTrigger::CardDrawn, None, None);
            }
        }
        // 我方手牌实体登记
        if ev.to == "HAND" {
            self.cs.my_hand.insert(ev.entity_id, ev.card_id.to_owned());
            // 重连快照重放的是已在手的牌：已有入手回合就保留
            let keep_enter_turn = ev.synthesized_snapshot
                && self
                    .cs
                    .history
                    .my_hand_enter_turn
                    .contains_key(&ev.entity_id);
            if !keep_enter_turn {
                self.cs.history.my_hand_enter_turn.insert(
                    ev.entity_id,
                    HandEnterTurn {
                        turn: self.cs.game.turn,
                        from_mulligan: ev.during_mulligan || ev.setup_phase,
                    },
                );
            }
            self.note_my_hand_creator(ev.entity_id, ev.creator_card_id, ev.creator_dbf_id);
            self.touch_held_oracle(ev.entity_id, ev.card_id, ev.from != "HAND");
        }
        // 我方手牌「获得」跟踪
        if ev.to == "HAND" && !ev.card_id.is_empty() && ev.synthesized_snapshot && !az_copy {
            let replayed = self
                .cs
                .reconnect_my_hand_gained_replay
                .shift_remove(&ev.entity_id);
            let acquired = self.acquired_hand_entity(ev.entity_id, ev.card_id)
                || (!self.original_deck_entity(ev.entity_id, true)
                    && (ev.creator_card_id.is_some()
                        || ev.creator_dbf_id.is_some()
                        || is_the_coin(ev.card_id)));
            if replayed.is_some() || acquired {
                self.cs.my_hand_gained.insert(
                    ev.entity_id,
                    HandGained {
                        card_id: ev.card_id.to_owned(),
                        foreign: replayed.is_some_and(|r| r.foreign),
                    },
                );
            }
        } else if ev.to == "HAND"
            && !ev.card_id.is_empty()
            && (az_copy
                || (!ev.setup_phase && !ev.during_mulligan)
                || (ev.from == "CREATED" && is_the_coin(ev.card_id)))
        {
            // 幸运币开局（setup / 调度期）CREATED→HAND 也登记「获得」：与对手侧（setup 阶段
            // CREATED→HAND 记「生成」）同一口径计「非起始卡组牌」（见 counters.rs）
            let own_draw = ev.from == "DECK" && from_mine;
            let foreign =
                az_copy || (own_draw && self.drawn_face_outside_list(ev.entity_id, ev.card_id));
            let original_deck_entity = self.original_deck_entity(ev.entity_id, true);
            // 并入牌库的备牌区复制（Beatrix）在卡组模型里，但按游戏口径不算初始卡组
            let joined_copy = self.is_sideboard_joined_copy(ev.entity_id, ev.card_id);
            // 本局洗入 / 偷来 / 原地变形进我方牌库的实体被抽到：不在初始卡组（Techysaurus 口径）
            let generated_draw = own_draw
                && (self.cs.my_deck_generated.contains(&ev.entity_id)
                    || self.cs.my_deck_transformed.contains(&ev.entity_id));
            if (!own_draw && !original_deck_entity) || foreign || joined_copy || generated_draw {
                self.cs.my_hand_gained.insert(
                    ev.entity_id,
                    HandGained {
                        card_id: ev.card_id.to_owned(),
                        foreign,
                    },
                );
            }
        }
        // 品质学习（对手打到我方一侧的伪装随从是对手的牌）
        if !ev.card_id.is_empty() && ev.premium > 0 && (from_mine || !is_play_move(ev)) {
            self.learn_premium(ev.card_id, ev.premium);
        }
        // 打出按发起方归属（伪装随从可打到任意一侧，落点不等于打出方）
        if is_play_move(ev) && !ev.card_id.is_empty() {
            if from_mine {
                self.note_my_play(ev);
            } else {
                self.note_opp_play(ev);
            }
        }
        if ev.from == "PLAY"
            && ev.to == "GRAVEYARD"
            && self.zone_card_type(ev).as_deref() == Some("MINION")
        {
            self.cs.history.minions_died.mine += 1;
            self.cs.minions_died_this_turn.mine += 1;
        }
    }

    /// 我方打出一张牌（HAND→PLAY/SECRET 经 PLAY 块，或直接进奥秘区）的全部记账。
    pub(super) fn note_my_play(&mut self, ev: &ZoneEv<'_>) {
        // 回溯重放同一张牌不是第二次打出
        if self.rewind_replayed(ev, true) {
            self.begin_secret_action();
            return;
        }
        if crate::card_id::strip_set_prefix(ev.card_id) == crate::card_id::AMALGAM_OF_THE_DEEP {
            self.cs.history.my_amalgam_plays.swap_remove(&ev.entity_id);
            if let Some(play) = self.amalgam_play(ev) {
                self.cs.history.my_amalgam_plays.insert(ev.entity_id, play);
            }
        }
        {
            let cur = self.cs.played.mine.get(ev.card_id).copied().unwrap_or(0);
            self.cs.played.mine.insert(ev.card_id.to_owned(), cur + 1);
            let card = self.cards.get_by_alias(ev.card_id).cloned();
            let card_type = self.zone_card_type(ev);
            if let Some(card_type) = &card_type {
                self.played_card_types
                    .insert(ev.card_id.to_owned(), card_type.clone());
            }
            // 被反制（COUNTER）：打出照记，法术类计数（本回合法术 / 学派 / 法术法力 / 持有期 oracle）
            // 不计（HDT v1.44.6 同口径）
            let spell = card_type.as_deref() == Some("SPELL");
            let observation = self.spell_observation(ev);
            self.note_match_play(MatchSide::Me, ev, spell, observation.clone());
            if spell {
                self.record_spell_cast(ev, true, card.as_ref(), observation.clone());
            } else {
                self.record_non_spell_play(ev, true, card_type.as_deref(), observation.clone());
            }
            if ev.being_played {
                self.cs.cards_played_this_turn.mine += 1;
                self.note_dragon_played(ev.card_id, true);
                self.note_class_played(ev.card_id, true);
                self.begin_secret_action();
                let entered = self
                    .cs
                    .history
                    .my_hand_enter_turn
                    .get(&ev.entity_id)
                    .copied();
                let played_entered_hand_this_turn = entered
                    .filter(|e| !e.from_mulligan)
                    .map(|e| e.turn == self.cs.game.turn);
                let extra = SecretTriggerCtx {
                    played_entered_hand_this_turn,
                    ..SecretTriggerCtx::default()
                };
                // PLAY 块内已有奥秘 TRIGGER（法术反制等）：这次打出被奥秘响应了，
                // 不再按「已打出 / 已施放」排除其它奥秘。
                // 奥秘在其控制者（对手）回合不触发：打出类排除只在「我方发起且我方回合」生效
                if !ev.secret_triggered_in_play && self.cs.game.my_turn {
                    let play = (observation.clone(), ev.block_ctx.block_seq);
                    let action = ev.block_ctx.secret_action.as_ref();
                    self.fire_secret_trigger_for_play(
                        SecretTrigger::CardPlayed,
                        Some(&extra),
                        None,
                        (spell || action.is_some()).then(|| play.clone()),
                        action,
                    );
                    // 休眠入场与磁力合体不触发点名系随从奥秘
                    if card_type.as_deref() == Some("MINION")
                        && !ev.dormant
                        && !ev.block_ctx.magnetized
                    {
                        let minion_extra = SecretTriggerCtx {
                            played_minion_immune: Some(
                                ev.block_ctx.played_minion_immune
                                    || self
                                        .cs
                                        .board
                                        .get(&ev.entity_id)
                                        .is_some_and(|b| b.flags.immune),
                            ),
                            ..SecretTriggerCtx::default()
                        };
                        let played_minion_entity_id =
                            (action.is_some() || ev.to != "PLAY").then_some(ev.entity_id);
                        self.queue_secret_trigger(SecretTriggerQueue {
                            trigger: SecretTrigger::MinionPlayed,
                            extra: Some(&minion_extra),
                            require_in_play_entity_id: None,
                            played_minion_entity_id,
                            play: action.map(|_| play.clone()),
                            require_minion_target: false,
                            action,
                            attack_resolution: None,
                        });
                    } else if card_type.as_deref() == Some("SPELL") {
                        // SPELL_PLAYED describes the attempted play (it includes
                        // Counterspell). Non-trigger inference must still wait
                        // for the whole PLAY's response window to close.
                        self.fire_secret_trigger_for_play(
                            SecretTrigger::SpellPlayed,
                            None,
                            None,
                            Some(play.clone()),
                            action,
                        );
                        // 目标要等 PLAY 封口才知道是不是随从
                        self.queue_secret_trigger(SecretTriggerQueue {
                            trigger: SecretTrigger::SpellTargetsMinion,
                            extra: None,
                            require_in_play_entity_id: None,
                            played_minion_entity_id: None,
                            play: Some(play),
                            require_minion_target: true,
                            action,
                            attack_resolution: None,
                        });
                    } else if card_type.as_deref() == Some("WEAPON")
                        && !self.cs.countered.contains(&ev.entity_id)
                    {
                        self.fire_secret_trigger_for_play(
                            SecretTrigger::WeaponPlayed,
                            None,
                            None,
                            Some(play),
                            action,
                        );
                    }
                }
            }
        }
    }

    /// pipeline 3b：去向方为对手。
    pub(super) fn apply_opp_dest_zone(&mut self, ev: &ZoneEv<'_>, from_mine: bool) {
        if ev.from == "DECK"
            && ev.to == "HAND"
            && !from_mine
            && !ev.during_mulligan
            && !ev.setup_phase
            && !self.rewind_replayed(ev, false)
        {
            self.cs.history.cards_drawn.opp += 1;
            self.cs.cards_drawn_this_turn.opp += 1;
        }
        // 打出按发起方归属：我方把伪装随从打到对手一侧也是「我方打出」
        if is_play_move(ev) && !ev.card_id.is_empty() {
            if from_mine {
                self.note_my_play(ev);
            } else {
                self.note_opp_play(ev);
            }
        }
        // 衍生/召唤进场提醒（重连快照重放在场随从不是召唤）
        self.note_opp_summoned(ev);
        if ev.from == "PLAY"
            && ev.to == "GRAVEYARD"
            && self.zone_card_type(ev).as_deref() == Some("MINION")
        {
            self.cs.history.minions_died.opp += 1;
            self.cs.minions_died_this_turn.opp += 1;
            // 奥秘在其控制者（对手）回合不触发
            if self.cs.game.my_turn {
                let died = self.cards.get_by_alias(ev.card_id);
                let db_occupies = died.map(|d| {
                    d.mechanics
                        .as_ref()
                        .is_some_and(|m| m.iter().any(|x| x == "DEATHRATTLE" || x == "REBORN"))
                });
                let dr = if ev.deathrattle || ev.reborn {
                    Some(true)
                } else {
                    db_occupies
                };
                let extra = SecretTriggerCtx {
                    died_has_deathrattle: dr,
                    owner_death_survivor: self.avenge_survivor(ev),
                    died_turn_after_hand_play: self.died_turn_after_hand_play(ev).then_some(true),
                    ..SecretTriggerCtx::default()
                };
                self.fire_secret_trigger_for_play(
                    SecretTrigger::OppMinionDied,
                    Some(&extra),
                    None,
                    None,
                    ev.block_ctx.secret_action.as_ref(),
                );
            }
        }
        self.track_opp_hand_enter(ev, from_mine);
    }

    /// 对手打出一张牌的全部记账（含对手牌库挂账的「二选一」销账）。
    pub(super) fn note_opp_play(&mut self, ev: &ZoneEv<'_>) {
        if self.rewind_replayed(ev, true) {
            self.begin_secret_action();
            return;
        }
        self.finish_board_copies(ev);
        self.note_cheese_play(ev);
        if let Some(seq) = ev
            .block_ctx
            .first_play_zone_seq
            .filter(|_| ev.card_id == crate::card_id::CHRONO_LORD_EPOCH)
        {
            let pool = self.dynamic_related_for(ev.card_id, MatchSide::Opp, None);
            if let Some(pool) = pool {
                let record = self
                    .cs
                    .history
                    .opp_play_pools
                    .entry((ev.entity_id, seq))
                    .or_insert_with(|| PlayedPoolEvidence::EnemyDeckEffect {
                        source: ev.card_id.to_owned(),
                        prior_minions: Vec::new(),
                        destroy_targets: IndexMap::new(),
                        top_cards: IndexMap::new(),
                    });
                if let PlayedPoolEvidence::EnemyDeckEffect { prior_minions, .. } = record {
                    *prior_minions = pool.cards.into_iter().map(|c| c.card_id).collect();
                }
            }
        }
        if strip_set_prefix(ev.card_id) == crate::card_id::DREAMPLANNER_ZEPHRYS {
            if let Some((seq, tours)) = ev
                .block_ctx
                .first_play_zone_seq
                .zip(ev.block_ctx.zephrys_play_tours.as_ref())
            {
                self.cs.history.opp_play_pools.insert(
                    (ev.entity_id, seq),
                    PlayedPoolEvidence::ZephrysTours(tours.clone()),
                );
            }
        }
        if let Some((seq, play)) = ev.block_ctx.first_play_zone_seq.zip(self.amalgam_play(ev)) {
            self.cs.history.opp_play_pools.insert(
                (ev.entity_id, seq),
                PlayedPoolEvidence::Amalgam {
                    play,
                    revealed: IndexMap::new(),
                },
            );
        }
        let informant_class = (ev.card_id == "CATA_614")
            .then(|| self.informant_class(ev.entity_id))
            .flatten();
        {
            if let Some(card) = self.cards.get_by_alias(ev.card_id) {
                if card.has_mechanic("BATTLECRY")
                    && self.rules.oracle_of(ev.card_id)
                        != Some(hm_contract::types::OracleKind::Macaw)
                {
                    self.cs.opp_last_battlecry_card_id = Some(ev.card_id.to_owned());
                }
            }
            let cur = self.cs.played.opp.get(ev.card_id).copied().unwrap_or(0);
            self.cs.played.opp.insert(ev.card_id.to_owned(), cur + 1);
            let play_seq = ev.block_ctx.first_play_zone_seq;
            let play = OppPlay {
                entity_id: ev.entity_id,
                seq: play_seq,
                choose_one_index: ev.block_ctx.play_choose_one_index,
                choose_one_face: ev.block_ctx.play_choose_one_face.clone(),
                cthun_abilities: Vec::new(),
                excavation_legendaries: play_seq.and_then(|_| {
                    self.excavator_legendaries(ev.card_id, self.related_player_id(MatchSide::Opp))
                        .map(Vec::into_boxed_slice)
                }),
                discovery_hero_at_play: play_seq
                    .filter(|_| {
                        self.rules
                            .card_families()
                            .is_some_and(|f| f.uses_discovery_hero_at_play(ev.card_id))
                    })
                    .map(|_| Box::new(self.generation_hero(ev.controller))),
                secret_slots_at_play: play_seq
                    .filter(|_| matches!(strip_set_prefix(ev.card_id), "WW_432" | "GIL_116"))
                    .and_then(|seq| self.opp_secret_cast_slots_before_play(seq, ev.controller)),
                soot_spewer_active: crate::card_id::is_soot_spewer(ev.card_id)
                    && play_seq.is_some_and(|seq| {
                        self.active_soot_spewer_play(ev.card_id, ev.entity_id, ev.controller, seq)
                    }),
                archimonde_prior_demons: play_seq
                    .filter(|_| strip_set_prefix(ev.card_id) == crate::card_id::ARCHIMONDE)
                    .and_then(|_| self.archimonde_demons_before_play(ev)),
                lynessa_casts: play_seq
                    .filter(|_| strip_set_prefix(ev.card_id) == crate::card_id::LYNESSA_SUNSORROW)
                    .and_then(|_| self.dynamic_related_for(ev.card_id, MatchSide::Opp, None))
                    .map(|pool| pool.cards.into_iter().map(|card| card.card_id).collect()),
                deck_had_minion: play_seq
                    .filter(|_| crate::card_id::uses_deck_minion_status(ev.card_id))
                    .and_then(|_| self.current_deck_has_minion(MatchSide::Opp)),
                deck_had_duplicates: play_seq.is_some()
                    && strip_set_prefix(ev.card_id) == crate::card_id::DRAGONQUEEN_ALEXSTRASZA
                    && self.known_current_deck_duplicates(ev.card_id, MatchSide::Opp),
                excavated_twice: self
                    .rules
                    .hand_condition_of(ev.card_id)
                    .filter(|rule| **rule == crate::rules::pools::HandCondition::ExcavatedTwice)
                    .and_then(|rule| self.missing_for_resource_condition(rule, MatchSide::Opp))
                    .map(|left| left == 0),
            };
            let history = &mut self.cs.history;
            if let Some(prior) = history.opp_last_play.insert(ev.card_id.to_owned(), play) {
                if let Some(seq) = prior.seq.filter(|seq| Some(*seq) != play_seq) {
                    let key = (prior.entity_id, seq);
                    if let Some(list) = history.opp_footsteps_choices.get_mut(&key) {
                        for choice in list {
                            choice.earlier_source = Some(ev.card_id.into());
                        }
                    }
                    // An earlier play can still have generated cards in hand.
                    if !matches!(
                        history.opp_play_pools.get(&key),
                        Some(
                            PlayedPoolEvidence::OrderedDraws { .. }
                                | PlayedPoolEvidence::Creator { .. }
                                | PlayedPoolEvidence::Breakout { .. }
                                | PlayedPoolEvidence::DeckCast { .. }
                                | PlayedPoolEvidence::BoardCopies(_)
                                | PlayedPoolEvidence::FinsCopies(_)
                                | PlayedPoolEvidence::Amalgam { .. }
                                | PlayedPoolEvidence::HandTransforms { .. }
                                | PlayedPoolEvidence::Alarashi { .. }
                                | PlayedPoolEvidence::Attacks { .. }
                                | PlayedPoolEvidence::Scion { .. }
                                | PlayedPoolEvidence::HandCopy { .. }
                        )
                    ) {
                        history.opp_play_pools.swap_remove(&key);
                    }
                }
            }
            if let (Some(seq), Some(class)) = (play_seq, informant_class) {
                history
                    .opp_play_pools
                    .entry((ev.entity_id, seq))
                    .or_insert_with(|| PlayedPoolEvidence::InformantClass(class.to_owned()));
            }
            if let Some(seq) = play_seq.filter(|_| ev.card_id == crate::card_id::ECTOPLASM) {
                if let Some(birth) = history.ectoplasm_births.get(&ev.entity_id) {
                    history.opp_play_pools.insert(
                        (ev.entity_id, seq),
                        PlayedPoolEvidence::Ectoplasm(birth.cards.clone()),
                    );
                }
            }
            if ev.premium > 0 {
                let prev = self
                    .cs
                    .history
                    .opp_premium
                    .get(ev.card_id)
                    .copied()
                    .unwrap_or(0);
                self.cs
                    .history
                    .opp_premium
                    .insert(ev.card_id.to_owned(), prev.max(ev.premium));
            }
            // 对手牌库扣减「二选一」。挂账按双侧位（mine / opp）分别结算：我方牌库隐藏离开、
            // 进了对手牌库又被暗抽打出的，双侧各结各账（R17.6-04 / R17.17-03）
            let az = self.is_azalina_copy(ev.creator_card_id, ev.creator_dbf_id);
            self.settle_pending_deck_exit(ev.entity_id, ev.card_id, az);
            let card = self.cards.get_by_alias(ev.card_id).cloned();
            let card_type = self.zone_card_type(ev);
            if let Some(card_type) = &card_type {
                self.played_card_types
                    .insert(ev.card_id.to_owned(), card_type.clone());
            }
            // 被我方反制的对手法术：同我方口径不计法术类计数
            let spell = card_type.as_deref() == Some("SPELL");
            let observation = self.spell_observation(ev);
            self.note_match_play(MatchSide::Opp, ev, spell, observation.clone());
            if spell {
                self.record_spell_cast(ev, false, card.as_ref(), observation);
            } else {
                self.record_non_spell_play(ev, false, card_type.as_deref(), observation);
            }
            if ev.being_played {
                self.begin_secret_action();
                self.cs.cards_played_this_turn.opp += 1;
                self.note_dragon_played(ev.card_id, false);
                self.note_class_played(ev.card_id, false);
            }
        }
    }

    /// 对手侧衍生 / 召唤进场提醒（HAND / PLAY 以外进场）。
    pub(super) fn note_opp_summoned(&mut self, ev: &ZoneEv<'_>) {
        if ev.to == "PLAY"
            && ev.from != "HAND"
            && ev.from != "PLAY"
            && !ev.card_id.is_empty()
            && !ev.setup_phase
            && !ev.synthesized_snapshot
            && !self.bg.bg_mode
        {
            let t = self.zone_card_type(ev);
            if matches!(t.as_deref(), Some("MINION" | "WEAPON")) && !ev.identity_changed {
                let (actor, seq, source) = match ev.from {
                    "CREATED" if ev.block_ctx.direct_created_play_seq.is_none() => {
                        // A second copy can name the first summoned minion as its creator.
                        // Require both physical entities to belong to the source's own play.
                        let block = ev.block_ctx;
                        let source = block
                            .block_source_entity
                            .zip(block.direct_minion_effect_play_seq)
                            .filter(|key| {
                                self.cs
                                    .history
                                    .opp_play_products
                                    .get(key)
                                    .is_some_and(|record| {
                                        block.draw_source_card_id.as_deref()
                                            == Some(record.source.as_str())
                                            && block
                                                .creator_entity_id
                                                .and_then(|id| record.minions.get(&id.get()))
                                                .is_some_and(|parent| parent.card_id == ev.card_id)
                                    })
                            });
                        (
                            source.map(|key| key.0),
                            source.map(|key| key.1),
                            block.draw_source_card_id.as_deref(),
                        )
                    }
                    "CREATED" | "SETASIDE" => (
                        ev.block_ctx.creator_entity_id.map(|id| id.get()),
                        ev.block_ctx.direct_created_play_seq,
                        ev.creator_card_id,
                    ),
                    "DECK"
                        if t.as_deref() == Some("MINION")
                            && ev.from_controller.is_none_or(|p| p == ev.controller) =>
                    {
                        (
                            ev.block_ctx.block_source_entity,
                            ev.block_ctx.direct_minion_effect_play_seq,
                            ev.block_ctx.draw_source_card_id.as_deref(),
                        )
                    }
                    _ => (None, None, None),
                };
                if let (Some(actor), Some(seq), Some(source_id)) = (actor, seq, source) {
                    let record = self
                        .cs
                        .history
                        .opp_play_products
                        .entry((actor, seq))
                        .or_insert_with(|| crate::tracker::session::PlayProducts {
                            source: source_id.to_owned(),
                            ..Default::default()
                        });
                    if record.source == source_id {
                        if t.as_deref() == Some("WEAPON") {
                            record
                                .weapons
                                .entry(ev.entity_id)
                                .or_insert_with(|| ev.card_id.to_owned());
                        } else {
                            let (attack, health) = ev.block_ctx.summon_stats;
                            record.minions.entry(ev.entity_id).or_insert_with(|| {
                                crate::tracker::session::SummonedMinion {
                                    card_id: ev.card_id.to_owned(),
                                    attack,
                                    health,
                                }
                            });
                        }
                    }
                }
                let later = match ev.from {
                    "DECK"
                        if ev
                            .from_controller
                            .is_none_or(|owner| owner == ev.controller) =>
                    {
                        ev.block_ctx.aura_recruit.map(|(source, seq)| {
                            (
                                source,
                                "JAIL_327",
                                crate::events::SummonEffect {
                                    saddle_up_spell: None,
                                    seq,
                                    location: None,
                                },
                            )
                        })
                    }
                    "CREATED" | "SETASIDE" => ev
                        .block_ctx
                        .creator_entity_id
                        .zip(ev.creator_card_id)
                        .zip(ev.block_ctx.later_summon.as_ref())
                        .map(|((entity, source), effect)| {
                            let (entity, source) =
                                effect.saddle_up_spell.map_or((entity, source), |spell| {
                                    (spell, crate::card_id::SADDLE_UP)
                                });
                            (entity.get(), source, effect.clone())
                        }),
                    _ => None,
                };
                if let (Some("MINION"), Some((source, source_card, effect))) = (t.as_deref(), later)
                {
                    let record = self
                        .cs
                        .history
                        .opp_later_summons
                        .entry((source, effect.seq))
                        .or_insert_with(|| crate::tracker::session::LaterSummons {
                            source: source_card.to_owned(),
                            effect,
                            cards: IndexMap::new(),
                        });
                    if record.source == source_card {
                        let (attack, health) = ev.block_ctx.summon_stats;
                        record.cards.entry(ev.entity_id).or_insert_with(|| {
                            crate::tracker::session::SummonedMinion {
                                card_id: ev.card_id.to_owned(),
                                attack,
                                health,
                            }
                        });
                    }
                }
            }
            let counts = matches!(
                t.as_deref(),
                Some("MINION") | Some("WEAPON") | Some("LOCATION")
            ) || t.is_none();
            if counts {
                match self.cs.history.opp_summoned.get_mut(ev.card_id) {
                    Some(cur) => {
                        cur.count += 1;
                        if cur.creator_card_id.is_none() && ev.creator_card_id.is_some() {
                            cur.creator_card_id = ev.creator_card_id.map(str::to_owned);
                        }
                    }
                    None => {
                        self.cs.history.opp_summoned.insert(
                            ev.card_id.to_owned(),
                            OppSummonedRec {
                                count: 1,
                                transformed_count: 0,
                                creator_card_id: ev.creator_card_id.map(str::to_owned),
                            },
                        );
                    }
                }
            }
        }
    }
}
