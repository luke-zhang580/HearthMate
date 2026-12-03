//! 构筑换区主流水线、隐藏变形追踪与换控结算。

use indexmap::{IndexMap, IndexSet};

use crate::events::PowerEvent;
use hm_contract::types::{EffectKind, MatchSide, OppHandOrigin};

use crate::tracker::session::{
    AscentCost, BoardFlags, CoinBirth, HandEnterTurn, HandGained, OppHandRec, PlayedPoolEvidence,
};
use crate::tracker::Tracker;

use super::{is_play_move, zone_event_of, ZoneEv};

impl Tracker {
    /* ═══════════ zone ═══════════ */

    /// 处理换区；raw 为字段借自的原始事件，并原样交给战棋实现。
    pub(super) fn on_zone(&mut self, raw: &PowerEvent, ev: ZoneEv<'_>) {
        // 移动前的控制者：换控+换区同块发生时与 controller 不同
        let from_ctrl = ev.from_controller.unwrap_or(ev.controller);
        let from_mine = from_ctrl == self.cs.my_player_id;
        let mine = ev.controller == self.cs.my_player_id;
        self.note_shaladrassil_zone(&ev);
        self.on_zone_clear_hand_and_opp_state(&ev, from_ctrl, from_mine);
        self.on_zone_sync_transient_state(&ev, from_ctrl, from_mine, mine);
        self.note_repackaged_zone(&ev);
        // 重连快照重放以快照为准重建在场 / 在手集合
        let replayed_card_id = self.apply_reconnect_replay(&ev, mine);
        let ev = ZoneEv {
            card_id: replayed_card_id.as_deref().unwrap_or(ev.card_id),
            ..ev
        };
        self.on_zone_record_origins(&ev);
        self.note_kazakus_trial_zone(&ev);
        // 裂魂者的敌方复制带 CREATOR/CREATOR_DBID 指向 JAIL_430
        let az_copy = self.is_azalina_copy(ev.creator_card_id, ev.creator_dbf_id);
        // 开局发牌阶段生成的牌库不计（以卡组码为准）
        if ev.setup_phase && ev.to == "DECK" && ev.from == "CREATED" && !az_copy {
            return;
        }
        self.on_zone_shuffle_and_draw_meta(&ev, from_mine);
        self.on_zone_pipeline(
            raw,
            &ev,
            replayed_card_id.is_some(),
            from_mine,
            mine,
            az_copy,
        );
    }

    /// 换区前半段：清理与手牌/对手派生追踪相关的临时态。
    pub(super) fn on_zone_clear_hand_and_opp_state(
        &mut self,
        ev: &ZoneEv<'_>,
        from_ctrl: i64,
        from_mine: bool,
    ) {
        self.cs.player_generation_effects.swap_remove(&ev.entity_id);
        if ev.to == "PLAY"
            && !ev.synthesized_snapshot
            && !ev.identity_changed
            && ev.from_controller.is_none()
        {
            let printed = crate::card_id::player_generator_sources(ev.card_id)
                .iter()
                .copied()
                .find(|&id| Some(id) == ev.creator_card_id);
            if let (Some(card_id), Some(entity), Some(seq)) = (
                printed,
                ev.block_ctx.player_effect_parent,
                ev.block_ctx.direct_created_play_seq,
            ) {
                self.cs.player_generation_effects.insert(
                    ev.entity_id,
                    crate::tracker::session::PlayerEffectPlay {
                        card_id,
                        entity,
                        seq,
                    },
                );
            }
        }
        if ev.from == "HAND"
            && ev.to != "HAND"
            && !ev.identity_changed
            && !ev.synthesized_snapshot
            && !ev.block_ctx.in_game_reset
            && ev.from_controller.is_none_or(|old| old == ev.controller)
            && !ev.card_id.is_empty()
        {
            self.reveal_icebelt_partner(ev.entity_id, ev.controller, ev.card_id);
        }
        if ev.identity_changed
            || ev.synthesized_snapshot
            || ev.from_controller.is_some_and(|from| from != ev.controller)
            || !(ev.from == "DECK" && ev.to == "HAND" || ev.from == ev.to)
        {
            self.cs.opp_dark_gifts.swap_remove(&ev.entity_id);
        }
        if ev.to != "HAND"
            || ev.identity_changed
            || ev.from_controller.is_some_and(|from| from != ev.controller)
        {
            self.reset_school_holder(ev.entity_id);
            self.cs.uluu_choices.swap_remove(&ev.entity_id);
        }
        if !matches!(ev.to, "HAND" | "DECK")
            || ev.identity_changed
            || (ev.from == "HAND" && ev.to == "DECK")
            || ev.from_controller.is_some_and(|from| from != ev.controller)
        {
            self.cs.yshaarj_remaining.shift_remove(&ev.entity_id);
        }
        self.cs.pending_hand_exits.swap_remove(&ev.entity_id);
        if let Some(action) = &ev.block_ctx.secret_action {
            self.settle_secret_elims_before(action.seq);
        }
        self.track_shuffled_hand_product(ev);
        if from_ctrl > 0
            && !from_mine
            && from_ctrl == ev.controller
            && ev.from == "HAND"
            && matches!(ev.to, "GRAVEYARD" | "PLAY")
            && !is_play_move(ev)
        {
            self.note_generated_hand_exit(ev);
        }
        // A discard or a forced summon can publicly name the transformed hand
        // entity for the first time, without a SHOW_ENTITY or a PLAY block.
        if from_ctrl > 0
            && !from_mine
            && ev.from == "HAND"
            && (is_play_move(ev)
                || (from_ctrl == ev.controller && matches!(ev.to, "PLAY" | "GRAVEYARD")))
            && !ev.identity_changed
            && !ev.synthesized_snapshot
            && !ev.block_ctx.in_game_reset
            && !ev.card_id.is_empty()
        {
            if from_ctrl == ev.controller && matches!(ev.to, "PLAY" | "GRAVEYARD") {
                self.note_footsteps_reveal(ev.entity_id, ev.card_id);
            }
            self.note_tea_set_face(ev.entity_id, ev.card_id, ev.creator_card_id);
            self.note_hand_transform_reveal(ev.entity_id, ev.card_id, ev.creator_card_id);
        }
        if from_ctrl > 0
            && !from_mine
            && is_play_move(ev)
            && !ev.identity_changed
            && !ev.card_id.is_empty()
        {
            self.note_aya_coin_reveal(ev.entity_id, ev.card_id);
            self.note_generated_card_play(ev);
            if ev.creator_card_id == Some(crate::card_id::BREAKOUT_ARCHITECT)
                && !ev.synthesized_snapshot
                && !ev.block_ctx.in_game_reset
            {
                self.note_breakout_spell_reveal(
                    ev.entity_id,
                    ev.card_id,
                    ev.block_ctx.creator_entity_id.map(|id| id.get()),
                );
            }
        }
        if ev.identity_changed {
            self.forget_changed_identity(ev.entity_id, Some(from_mine), ev.from == "DECK");
        }
        if from_ctrl != ev.controller || is_play_move(ev) {
            self.cs
                .history
                .opp_drawn_spell_copies
                .swap_remove(&ev.entity_id);
        }
    }

    /// 换区前半段：同步实体临时区状态与快照/侧边栏/站位记录。
    pub(super) fn on_zone_sync_transient_state(
        &mut self,
        ev: &ZoneEv<'_>,
        from_ctrl: i64,
        from_mine: bool,
        mine: bool,
    ) {
        self.track_fins_copy(ev);
        self.track_generated_deck_card(ev);
        if matches!(ev.from, "CREATED" | "SETASIDE")
            && ev.to == "HAND"
            && !ev.identity_changed
            && !ev.setup_phase
            && !ev.synthesized_snapshot
        {
            if let Some(birth) = &ev.block_ctx.ectoplasm_birth {
                self.cs
                    .history
                    .ectoplasm_births
                    .insert(ev.entity_id, (**birth).clone());
            }
            if let Some(outcome) = &ev.block_ctx.informant_outcome {
                self.note_informant_outcome(ev.controller, outcome);
            }
        }
        if ev.card_id == "CATA_614" && ev.to == "HAND" {
            self.cs
                .history
                .informant_outcomes
                .swap_remove(&ev.entity_id);
        }
        if ev.synthesized_snapshot && ev.from == "CREATED" {
            self.forget_snapshot_redefined_state(ev.entity_id, ev.card_id);
            if ev.to == "HAND" && ev.controller > 0 && ev.controller == self.cs.my_player_id {
                self.cs
                    .my_hand_payment
                    .insert(ev.entity_id, crate::tracker::session::HandPayment::Unknown);
            }
        }
        if ev.to != "HAND" || ev.controller != self.cs.my_player_id {
            self.cs.my_hand_payment.shift_remove(&ev.entity_id);
        }
        if !matches!(ev.to, "HAND" | "PLAY") {
            self.cs.forget_keywords(ev.entity_id);
        }
        let controller_changed = ev.from_controller.is_some_and(|old| old != ev.controller);
        if ev.to != "HAND" {
            self.cs.hand_attack.shift_remove(&ev.entity_id);
            self.cs.hand_temporary.shift_remove(&ev.entity_id);
        }
        if ev.to != "HAND" || controller_changed {
            self.cs.hand_powered_up.shift_remove(&ev.entity_id);
        }
        if ev.to != "PLAY" || controller_changed {
            self.cs.first_corrupted_offers.swap_remove(&ev.entity_id);
        }
        if ev.to != "PLAY"
            || self
                .cs
                .board_positions
                .get(&ev.entity_id)
                .is_some_and(|(owner, _)| *owner != ev.controller)
        {
            self.cs.board_positions.shift_remove(&ev.entity_id);
        }
        if self.cs.pending_end_mana_secret.is_some()
            && ((ev.to == "PLAY" && ev.controller > 0 && !mine)
                || (ev.from == "PLAY" && from_ctrl > 0 && !from_mine))
            && matches!(
                self.zone_card_type(ev).as_deref(),
                Some("MINION" | "LOCATION") | None
            )
        {
            self.cs.pending_end_mana_secret = None;
        }
        if mine && ev.from == "SETASIDE" && matches!(ev.to, "HAND" | "GRAVEYARD") {
            if let Some(origin) = self.cs.history.sideboard_offers.shift_remove(&ev.entity_id) {
                self.cs
                    .history
                    .sideboard_taken
                    .entry(ev.entity_id)
                    .or_insert(origin);
            }
        }
        // 一次性 Held3 保护只对「权威快照仍在我方 HAND」有效
        if ev.to != "HAND" || ev.controller != self.cs.my_player_id {
            self.cs.reconnect_held_replay.shift_remove(&ev.entity_id);
        }
    }

    /// 换区中段（重连补卡号后、开局早退前）：登记实体起源、虚空/高弗雷与战棋环境字段。
    pub(super) fn on_zone_record_origins(&mut self, ev: &ZoneEv<'_>) {
        self.note_q8_history_zone(ev);
        self.note_entity_link_zone(ev);
        if ev.card_id == crate::card_id::KILJAEDEN_PORTAL
            && ev.to == "PLAY"
            && matches!(ev.from, "CREATED" | "SETASIDE")
            && self.cs.my_player_id > 0
            && ev.controller > 0
            && !self.bg.bg_mode
            && !ev.identity_changed
            && !ev.block_ctx.in_game_reset
        {
            // The active enchantment confirms the old imported list is gone,
            // even if the portal was created after that deck reached zero.
            if ev.controller == self.cs.my_player_id {
                self.cs.deck_model_tainted.mine = true;
            } else {
                self.cs.deck_model_tainted.opp = true;
            }
        }
        if ev.to != "SETASIDE" {
            self.cs.history.void_cards.shift_remove(&ev.entity_id);
        } else if ev.from == "DECK"
            && ev.block_ctx.irida_void_entry
            && !ev.block_ctx.in_game_reset
            && !ev.setup_phase
            && !ev.synthesized_snapshot
        {
            self.cs.history.void_cards.insert(
                ev.entity_id,
                crate::tracker::session::VoidCard {
                    controller: ev.controller,
                    card_id: ev.card_id.to_owned(),
                },
            );
        }
        if ev.to != "PLAY" {
            self.cs.godfrey_queues.shift_remove(&ev.entity_id);
        }
        // 对手手牌来源保护只对「权威快照仍在对手 HAND」有效
        if ev.to != "HAND" || ev.controller == self.cs.my_player_id {
            self.cs
                .reconnect_opp_hand_replay
                .shift_remove(&ev.entity_id);
        }
        // Capture initial DECK facts before the setup early return, and freeze
        // every accepted play before hand cleanup or nonempty-cardId gates.
        self.note_origin_zone(ev);
        if !self.cs.history.beatrix_batches.is_empty() {
            self.move_beatrix_copy(
                ev.entity_id,
                ev.controller,
                ev.to,
                ev.identity_changed || ev.synthesized_snapshot,
            );
        }
        self.note_scythe_consumed(ev);
        // 未来的时光流汇（TIME_436t2）：地标最近召唤的随从 → 同一地标复制进手的牌的身份
        self.note_conflux_future_zone(ev);
        // 战棋会话字段只在战棋局 / GameType 尚未知时维护
        if self.bg_env_open() {
            if ev.premium > 0 {
                self.bg.bg_premium_entities.insert(ev.entity_id);
            } else {
                self.bg.bg_premium_entities.shift_remove(&ev.entity_id);
            }
            if self.bg.bg_mode && ev.controller == self.cs.my_player_id && ev.to == "HAND" {
                if let Some(ct) = ev.card_type {
                    if ct != "INVALID" {
                        self.bg.bg_hand_types.insert(ev.entity_id, ct.to_string());
                    }
                }
            } else if ev.from == "HAND" {
                self.bg.bg_hand_types.shift_remove(&ev.entity_id);
            }
        }
    }

    /// 换区中段（开局早退后）：洗入计数与定向抽牌来源。
    pub(super) fn on_zone_shuffle_and_draw_meta(&mut self, ev: &ZoneEv<'_>, from_mine: bool) {
        // 回溯的逆向区移动：撤销第一次结算记下的抽牌 / 阵亡，不当成洗入
        let rewind_undo = self.rewind_undo_zone(ev, from_mine);
        // 按目标牌库控制者归边；同一块与牌库主人组合只计一次洗入。
        if !self.bg.bg_mode
            && !rewind_undo
            && ev.to == "DECK"
            && ev.from != "DECK"
            && !ev.setup_phase
            && !ev.during_mulligan
            && !ev.synthesized_snapshot
            && ev.controller > 0
            && self.shuffle_counts_once(ev)
        {
            if ev.controller == self.cs.my_player_id {
                self.cs.history.shuffled.mine += 1;
            } else {
                self.cs.history.shuffled.opp += 1;
            }
        }
        // 抽牌来源独立于 CREATOR；生成后洗入的牌也可能被定向抽到。
        // HDT: commit 98de5ceaab1f57ac181d0f1e8dbe6810909965bf (SecretsManager).
        if !matches!(ev.to, "HAND" | "SECRET") {
            self.cs.history.entity_drawers.shift_remove(&ev.entity_id);
        }
        if ev.from == "DECK" && ev.to == "HAND" && !self.bg.bg_mode {
            self.cs.history.entity_drawers.shift_remove(&ev.entity_id);
            if !ev.setup_phase && !ev.during_mulligan && !ev.synthesized_snapshot {
                if let Some(source) = &ev.block_ctx.draw_source_card_id {
                    self.cs
                        .history
                        .entity_drawers
                        .insert(ev.entity_id, source.clone());
                }
            }
        }
        if let Some(recovery) = ev.hand_recovery() {
            self.cs
                .history
                .entity_drawers
                .insert(ev.entity_id, recovery.source_card_id().into());
        }
    }

    /// 换区后半段：主 `ZONE_PIPELINE` 与收尾清理。
    pub(super) fn on_zone_pipeline(
        &mut self,
        raw: &PowerEvent,
        ev: &ZoneEv<'_>,
        replayed: bool,
        from_mine: bool,
        mine: bool,
        az_copy: bool,
    ) {
        // 越时因果打出：反转打出方牌库的位置情报（须先于 note_my_play 登记 turn_played）
        self.note_deck_reverse_play(ev);
        // 本回合连击牌：在流水线把这张登进 `turn_played` 之前判回溯重放
        self.note_combo_play_this_turn(ev);
        // 以恰好 2 费打出的牌：打出者自己 PLAY 块里第一条区移动带的实付
        self.note_two_mana_play(ev);

        let played_draw_candidates = if !self.bg.bg_mode
            && ev.from == "DECK"
            && ev.to == "HAND"
            && ev.card_id.is_empty()
            && self.is_opponent_controller(ev.controller)
            && ev.from_controller.is_none()
            && !ev.setup_phase
            && !ev.during_mulligan
            && !ev.synthesized_snapshot
            && !ev.identity_changed
            && !ev.block_ctx.in_game_reset
            && ev.block_ctx.block_controller == ev.controller
            && ev
                .block_ctx
                .draw_source_card_id
                .as_deref()
                .is_some_and(|source| {
                    self.rules
                        .draw_pool_of(source)
                        .is_some_and(|filter| filter.played_this_game == Some(true))
                }) {
            // Freeze the possible faces before this draw changes the deck ledger.
            self.opponent_played_draw_candidates()
        } else {
            None
        };
        // ---- ZONE_PIPELINE ----
        self.apply_deck_zone(ev, from_mine, az_copy);
        self.note_secret_from_hand(ev);
        self.apply_hand_zone(ev, from_mine);
        if ev.identity_changed || (ev.from == "HAND" && ev.to != "HAND") {
            self.cs.forget_following_ghosts(Some(ev.entity_id));
        }
        if !mine
            && !ev.synthesized_snapshot
            && !ev.identity_changed
            && matches!(ev.from, "CREATED" | "SETASIDE")
        {
            if let Some((target, delta)) = ev.block_ctx.generated_hand_cost_enchant {
                if self.cs.opp_hand.contains_key(&target) {
                    self.cs
                        .generated_hand_cost_enchants
                        .entry(ev.entity_id)
                        .or_insert((target, delta));
                }
            }
        }
        if ev.to == "PLAY"
            && ev.controller > 0
            && self
                .rules
                .card_families()
                .is_some_and(|f| f.is_followup_enchant(ev.card_id))
        {
            self.cs
                .followup_discover_enchants
                .insert(ev.entity_id, (ev.controller, None));
        } else if ev.from == "PLAY" || ev.to != "PLAY" || ev.identity_changed {
            self.cs
                .followup_discover_enchants
                .swap_remove(&ev.entity_id);
        }
        if ev.identity_changed || ev.to != "PLAY" {
            self.cs.forget_board_grants(ev.entity_id);
        }
        if let Some(binding) = ev.block_ctx.stitched_spell.as_deref() {
            if !ev.synthesized_snapshot && ev.to == "PLAY" {
                self.cs
                    .stitched_spells
                    .insert(ev.entity_id, binding.clone());
            }
        }
        self.note_board_copy_zone(ev);
        if ev.card_type == Some("ENCHANTMENT") && matches!(ev.to, "GRAVEYARD" | "REMOVEDFROMGAME") {
            self.detach_enchant(ev.entity_id);
        }
        // FULL_ENTITY 可能先发 ZONE_POSITION 再发 zone；离手/进场则丢掉站位
        if ev.to != "HAND" {
            self.cs.entity_pos.shift_remove(&ev.entity_id);
        }
        self.apply_dest_zone(ev, mine, from_mine, az_copy);
        if let (Some(candidates), Some(hand)) = (
            played_draw_candidates,
            self.cs.opp_hand.get_mut(&ev.entity_id),
        ) {
            hand.played_draw_candidates = Some(candidates);
        }
        if ev.to != "HAND" {
            self.cs.cheese_upgrades.swap_remove(&ev.entity_id);
        }
        self.note_ordered_draw(ev);
        self.apply_secrets_zone(ev);
        self.note_direct_secret_birth(ev);
        self.note_visible_temporary_hand_birth(ev);
        self.note_public_generated_hand_result(ev);
        self.note_received_effect_result(ev);
        self.note_direct_spell_result(ev);
        self.note_deck_cast_result(ev);
        // 墓地收集（双方）
        if ev.to == "GRAVEYARD" && !ev.card_id.is_empty() {
            self.collect_grave(mine, ev);
            self.note_grave_entity_card(ev);
        }
        // 场上持续物：武器 / 任务 / 地标（双方）
        self.track_effects_zone(ev);
        // 重连重放补过卡号时，按补后的卡号重建一份交给战棋实现
        let rebuilt = replayed.then(|| zone_event_of(ev));
        let raw = rebuilt.as_ref().unwrap_or(raw);
        // 酒馆战棋：英雄注册 + 对手阵容快照
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.track_bg_zone(ctx, raw));
        }
        // 环境信息：异常可能出现在 GameType 之前
        if self.bg_env_open() {
            self.with_bg_ctx(|ops, ctx| ops.track_bg_env_zone(ctx, raw));
        }
        // 场上随从登记最后更新
        self.track_minions_in_play(ev);
        // 在场英雄技能实体（月亮的祝福读它的 COST）
        self.track_hero_power_zone(ev);
        // ---- pipeline 结束 ----
        // 块发起实体与 PLAY 目标实体的消费（囤积者 / 挖掘工 / 变异体，`block_source.rs`）
        self.note_block_source_zone(ev);
        // 奥秘职业 / 锁定清理、无面谜团记录、预备标记清理；Kindred 种族 / 学派
        self.note_secret_zone(ev);
        self.note_kindred_play(ev, from_mine);
        self.note_mother_zone(ev);
        if ev.from == "HAND" {
            self.cs
                .history
                .my_hand_enter_turn
                .shift_remove(&ev.entity_id);
            self.cs.entity_cost.shift_remove(&ev.entity_id);
        }
        // 任务进度缓存只对仍在局内的实体有意义
        if ev.to == "GRAVEYARD" || ev.to == "REMOVEDFROMGAME" {
            self.cs.quest_tag_cache.shift_remove(&ev.entity_id);
        }
        if mine && ev.to == "HAND" {
            self.note_opening_coin_play_if_due();
        }
    }

    /// 实体换了身份：按实体记的派生状态一律作废。`owner_mine` 是变形前的归属，未知时不判污染；
    /// 牌库里（或隐藏离库尚未销账）的牌被变形，该侧逐张剩余不再可信。
    pub(super) fn forget_transformed_entity(
        &mut self,
        entity_id: i64,
        owner_mine: Option<bool>,
        in_deck: bool,
    ) {
        self.cs.history.entity_drawers.shift_remove(&entity_id);
        self.cs.held_spell_casts.shift_remove(&entity_id);
        self.cs.aya_choices.shift_remove(&entity_id);
        self.cs.nagaling_spells.shift_remove(&entity_id);
        self.cs.first_corrupted_offers.swap_remove(&entity_id);
        self.cs.hand_temporary.shift_remove(&entity_id);
        self.cs.hand_powered_up.shift_remove(&entity_id);
        self.cs.forget_keywords(entity_id);
        if let Some(state) = self.cs.board.get_mut(&entity_id) {
            state.colossus_thaw_mana = None;
        }
        self.cs.my_hand_payment.shift_remove(&entity_id);
        self.cs.entity_cost.shift_remove(&entity_id);
        self.cs.history.old_god_cost_reads.shift_remove(&entity_id);
        self.cs.opp_hand_cost_delta.shift_remove(&entity_id);
        self.cs
            .history
            .deck_ends
            .mine
            .origins
            .swap_remove(&entity_id);
        self.cs
            .history
            .deck_ends
            .opp
            .origins
            .swap_remove(&entity_id);
        self.cs.opp_dark_gifts.swap_remove(&entity_id);
        self.cs.opp_hand_cost_unknown.shift_remove(&entity_id);
        self.cs
            .generated_hand_cost_enchants
            .retain(|_, (target, _)| *target != entity_id);
        self.cs.history.opp_prepared.shift_remove(&entity_id);
        if let Some(hand) = self.cs.opp_hand.get_mut(&entity_id) {
            hand.reset_for_identity_change();
        }
        self.cs.hand_attack.shift_remove(&entity_id);
        self.cs.assembled.shift_remove(&entity_id);
        self.cs.elise_location_parts.shift_remove(&entity_id);
        let Some(mine) = owner_mine else { return };
        let pending_exit = self
            .cs
            .pending_deck_exit
            .get(&entity_id)
            .is_some_and(|p| p.mine == mine);
        if !in_deck && !pending_exit {
            return;
        }
        if mine {
            if !self.bg.bg_mode && self.cs.my_deck_generated.insert(entity_id) {
                self.cs.deck_model_tainted.mine = true;
            }
        } else if self.cs.history.opp_deck_generated.insert(entity_id) {
            self.cs.deck_model_tainted.opp = true;
        }
    }

    /// 实体换了身份的统一入口：换区变形（`on_zone`）与原地变形（`on_reveal`，`CHANGE_ENTITY` 只发揭示）
    /// 都从这里清同一套东西——按实体记的派生状态，以及 Q8 的复生 / 发射台 / 黑暗之赐历史
    /// （`session.rs` 约定「变形时清掉」）。参数同 [`Self::forget_transformed_entity`]。
    pub(super) fn forget_changed_identity(
        &mut self,
        entity_id: i64,
        owner_mine: Option<bool>,
        in_deck: bool,
    ) {
        self.retire_unplayed_shaladrassil_dream(entity_id);
        self.retire_kazakus_trial(entity_id);
        self.forget_repackaged_identity(entity_id);
        self.cs.shuffled_hand_products.swap_remove(&entity_id);
        self.cs.player_generation_effects.swap_remove(&entity_id);
        self.reset_school_holder(entity_id);
        self.cs.history.my_amalgam_plays.swap_remove(&entity_id);
        self.cs.pending_board_copies.swap_remove(&entity_id);
        self.cs.fins_copies.swap_remove(&entity_id);
        self.cs.cheese_upgrades.swap_remove(&entity_id);
        self.forget_unrevealed_setup_copy(entity_id);
        self.move_beatrix_copy(entity_id, 0, "", true);
        for copies in self.cs.history.hogger_copies.values_mut() {
            if let Some(face @ crate::tracker::session::OpeningCopyFace::Hidden) =
                copies.get_mut(&entity_id)
            {
                *face = crate::tracker::session::OpeningCopyFace::ChangedBeforeReveal;
            }
        }
        self.forget_secret_hand_origin(entity_id);
        self.cs.history.opp_dark_gift_births.swap_remove(&entity_id);
        self.cs
            .history
            .opp_deck_generation_births
            .swap_remove(&entity_id);
        self.cs
            .history
            .opp_drawn_spell_copies
            .swap_remove(&entity_id);
        self.cs.history.ectoplasm_births.swap_remove(&entity_id);
        self.cs.lightbug_bottles.swap_remove(&entity_id);
        self.cs.history.informant_outcomes.swap_remove(&entity_id);
        self.forget_transformed_entity(entity_id, owner_mine, in_deck);
        self.forget_q8_entity(entity_id, true);
    }

    pub(super) fn note_hidden_hand_transform(
        &mut self,
        entity: i64,
        controller: i64,
        cause: Option<crate::events::HandTransformCause>,
    ) {
        use crate::events::HandTransformCause;
        let legendary_replacement = match cause {
            Some(HandTransformCause::Rafaam {
                source,
                play_seq,
                core_reprint,
            }) => Some((
                source,
                play_seq,
                if core_reprint {
                    crate::card_id::ARCH_VILLAIN_RAFAAM_CORE
                } else {
                    crate::card_id::ARCH_VILLAIN_RAFAAM
                },
            )),
            Some(HandTransformCause::GoldenKobold {
                source,
                play_seq,
                manager_token,
            }) => Some((
                source,
                play_seq,
                if manager_token {
                    crate::card_id::GOLDEN_KOBOLD_MANAGER
                } else {
                    crate::card_id::GOLDEN_KOBOLD
                },
            )),
            _ => None,
        };
        if self.bg.bg_mode || self.cs.my_player_id <= 0 || controller <= 0 {
            return;
        }
        self.forget_unrevealed_hand_discovery(entity);
        if controller == self.cs.my_player_id {
            if let Some(face) = self
                .cs
                .my_hand
                .get_mut(&entity)
                .filter(|_| legendary_replacement.is_some())
            {
                face.clear();
                self.cs.my_hand_gained.shift_remove(&entity);
                self.cs.history.my_hand_creator.shift_remove(&entity);
                self.cs.held_spell_casts.shift_remove(&entity);
                self.cs.reconnect_held_replay.shift_remove(&entity);
                self.cs.my_deck_generated.insert(entity);
                self.forget_changed_identity(entity, Some(true), false);
                self.cs.coin_entities.shift_remove(&entity);
                self.cs.forged_entities.shift_remove(&entity);
            }
            return;
        }
        let opponent = self.related_player_id(MatchSide::Opp);
        if opponent > 0 && controller != opponent {
            return;
        }
        // A hand slot and its non-local controller are known even before the opponent's hero.
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        if let Some(HandTransformCause::HandTrigger {
            mirror: Some(roll), ..
        }) = cause
        {
            // A trigger, CHANGE_ENTITY and the following enchantment can all describe the same roll.
            if hand
                .mirror_form
                .as_ref()
                .is_some_and(|form| form.roll == roll)
            {
                return;
            }
        }
        let (turn, origin) = (hand.turn, hand.origin);
        let hero = self.generation_hero(controller);
        let alarashi = match cause {
            Some(HandTransformCause::Alarashi {
                source, play_seq, ..
            }) => Some((source, play_seq)),
            _ => None,
        };
        let retained_cost = self.cs.entity_cost.get(&entity).copied().filter(|cost| {
            alarashi.is_some() && *cost >= 0 && !self.cs.opp_hand_cost_unknown.contains(&entity)
        });
        let retained_attack = self
            .cs
            .hand_attack
            .get(&entity)
            .copied()
            .filter(|_| alarashi.is_some());
        let cost_transform = match cause {
            Some(HandTransformCause::RelativeCost(change)) => {
                // TRANSFORMING_ENTITY and CHANGE_ENTITY can describe one change.
                // Keep the cost before its first definition, including an unknown cost.
                Some(
                    hand.cost_transform
                        .filter(|first| {
                            first.source == change.source
                                && first.play_seq == change.play_seq
                                && first.effect == change.effect
                        })
                        .unwrap_or(change),
                )
            }
            _ => None,
        };
        self.forget_changed_identity(entity, Some(false), false);
        self.cs.coin_entities.shift_remove(&entity);
        self.cs.forged_entities.shift_remove(&entity);
        self.cs.displayed_hand_creators.shift_remove(&entity);
        if let Some(HandTransformCause::HandTrigger { source, .. }) = cause {
            if let Some(buffs) = self.cs.history.opp_hand_buffs.get_mut(&entity) {
                buffs.retain(|enchantment, card| {
                    (source == entity || source == *enchantment)
                        && crate::tracker::opp::HandShift::enchantment_source(card).is_some()
                });
            }
        } else {
            self.cs.history.opp_hand_buffs.shift_remove(&entity);
        }
        if let Some(HandTransformCause::Alarashi {
            source,
            play_seq: seq,
            attack,
            health,
        }) = cause
        {
            let actor = self.direct_pool_actor(
                controller,
                source,
                crate::card_id::ALARASHI,
                Some(crate::tracker::session::CreatorPoolAction::Play(seq)),
            );
            let record = self
                .cs
                .history
                .opp_play_pools
                .entry((source, seq))
                .or_insert_with(|| PlayedPoolEvidence::Alarashi {
                    actor: Box::new(actor),
                    forms: IndexMap::new(),
                });
            if let PlayedPoolEvidence::Alarashi { forms, .. } = record {
                let form = forms
                    .entry(entity)
                    .or_insert(crate::tracker::session::AlarashiForm {
                        cost: retained_cost,
                        attack: None,
                        health: None,
                        revealed: None,
                    });
                form.attack = attack.or(form.attack);
                form.health = health.or(form.health);
            }
            if let Some(cost) = retained_cost {
                self.cs.entity_cost.insert(entity, cost);
            }
            if let Some(attack) = retained_attack {
                self.cs.hand_attack.insert(entity, attack);
            }
        }
        if let Some(change) = cost_transform {
            let record = self
                .cs
                .history
                .opp_play_pools
                .entry((change.source, change.play_seq))
                .or_insert_with(|| PlayedPoolEvidence::HandTransforms {
                    effect: change.effect,
                    hero: hero.clone(),
                    targets: IndexMap::new(),
                    revealed: IndexMap::new(),
                });
            if let PlayedPoolEvidence::HandTransforms {
                effect, targets, ..
            } = record
            {
                if *effect == change.effect {
                    targets.entry(entity).or_insert(change);
                }
            }
        }
        let replacement_actor = legendary_replacement.map(|(source, seq, card)| {
            let mut actor = self.direct_pool_actor(
                controller,
                source,
                card,
                Some(crate::tracker::session::CreatorPoolAction::Play(seq)),
            );
            actor.confirmed_by_creator = true;
            self.cs
                .history
                .opp_play_pools
                .entry((source, seq))
                .or_insert_with(|| PlayedPoolEvidence::Creator {
                    actor: Box::new(actor.clone()),
                    revealed: IndexMap::new(),
                });
            actor
        });
        let chalk_actor = match cause {
            Some(HandTransformCause::ChalkArtist { source, play_seq })
                if origin == OppHandOrigin::Drawn =>
            {
                Some(self.direct_pool_actor(
                    controller,
                    source,
                    crate::card_id::CHALK_ARTIST,
                    Some(crate::tracker::session::CreatorPoolAction::Play(play_seq)),
                ))
            }
            _ => None,
        };
        let mirror_form = match cause {
            Some(HandTransformCause::HandTrigger {
                mirror: Some(roll), ..
            }) => Some(Box::new(crate::tracker::session::MirrorForm {
                roll,
                candidates: self.mirror_candidates(roll.effect, MatchSide::Me),
            })),
            _ => None,
        };
        self.cs.opp_hand.insert(
            entity,
            OppHandRec {
                entity_id: entity,
                turn,
                origin,
                alarashi_transform: alarashi,
                cost_transform,
                creator_card_id: legendary_replacement.map(|(_, _, card)| card.to_owned()),
                creator_pool_actor: replacement_actor.or(chalk_actor),
                generation_action: legendary_replacement.map(|(source, seq, _)| (source, seq)),
                transform_hero: cause.map(|_| Box::new(hero)),
                imposter_form: match cause {
                    Some(HandTransformCause::HandTrigger { imposter, .. }) => imposter,
                    _ => None,
                },
                mirror_form,
                ..OppHandRec::default()
            },
        );
    }

    pub(super) fn note_hand_transform_reveal(
        &mut self,
        entity: i64,
        card: &str,
        raw_creator: Option<&str>,
    ) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        if let Some(creator) = hand
            .creator_card_id
            .as_deref()
            .filter(|creator| crate::card_id::is_legendary_hand_replacement(creator))
        {
            let Some(actor) = self
                .confirmed_creator_pool_actor(hand, creator)
                .filter(|actor| {
                    actor.side == MatchSide::Opp
                        && raw_creator.is_none_or(|id| id == creator)
                        && self.cards.get_by_alias(card).is_some_and(|face| {
                            face.card_type.as_deref() == Some("MINION")
                                && face.rarity.as_deref() == Some("LEGENDARY")
                        })
                })
            else {
                return;
            };
            let (Some(source), Some(crate::tracker::session::CreatorPoolAction::Play(seq))) =
                (actor.displayed_source, actor.action.as_ref())
            else {
                return;
            };
            let seq = *seq;
            let actor = actor.clone();
            let record = self
                .cs
                .history
                .opp_play_pools
                .entry((source, seq))
                .or_insert_with(|| PlayedPoolEvidence::Creator {
                    actor: Box::new(actor),
                    revealed: IndexMap::new(),
                });
            if let PlayedPoolEvidence::Creator { revealed, .. } = record {
                revealed.entry(entity).or_insert_with(|| card.to_owned());
            }
            return;
        }
        if let Some(key) = hand.alarashi_transform {
            if let Some(PlayedPoolEvidence::Alarashi { forms, .. }) =
                self.cs.history.opp_play_pools.get_mut(&key)
            {
                if let Some(form) = forms.get_mut(&entity) {
                    form.revealed.get_or_insert_with(|| card.to_owned());
                }
            }
            return;
        }
        let Some(change) = hand.cost_transform else {
            return;
        };
        if let Some(PlayedPoolEvidence::HandTransforms { revealed, .. }) = self
            .cs
            .history
            .opp_play_pools
            .get_mut(&(change.source, change.play_seq))
        {
            revealed.entry(entity).or_insert_with(|| card.to_owned());
        }
    }

    pub(super) fn note_transmogrifier_result(
        &mut self,
        entity: i64,
        controller: i64,
        source: i64,
        seq: std::num::NonZeroI64,
        displayed: bool,
    ) {
        if controller <= 0
            || controller != self.related_player_id(MatchSide::Opp)
            || self
                .cs
                .opp_hand
                .get(&entity)
                .is_none_or(|hand| hand.origin != OppHandOrigin::Drawn)
        {
            return;
        }
        if displayed {
            self.cs.displayed_hand_creators.insert(entity, source);
        } else if self.cs.displayed_hand_creators.get(&entity) == Some(&source) {
            // An earlier identity's displayed creator cannot confirm this transformation.
            self.cs.displayed_hand_creators.shift_remove(&entity);
        }
        let actor = self.direct_pool_actor(
            controller,
            source,
            crate::card_id::TRANSMOGRIFIER,
            Some(crate::tracker::session::CreatorPoolAction::Trigger(seq)),
        );
        if let Some(hand) = self.cs.opp_hand.get_mut(&entity) {
            hand.creator_card_id = None;
            hand.creator_pool_actor = Some(actor);
        }
    }

    pub(super) fn note_hidden_spell_replacement(
        &mut self,
        entity: i64,
        controller: i64,
        effect: &str,
        source: Option<i64>,
    ) {
        if controller <= 0
            || controller == self.cs.my_player_id
            || !self.cs.opp_hand.contains_key(&entity)
        {
            return;
        }
        let coin_source = source.filter(|_| effect == crate::card_id::AGENT_OF_THE_OLD_ONES);
        let cost = self.cs.entity_cost.get(&entity).copied();
        let ascent = source
            .filter(|_| effect == crate::card_id::YOGG_ASCENT)
            .and_then(|source| {
                let hand = self.cs.opp_hand.get(&entity)?;
                let printed = self
                    .projected_opp_hand_card_id(hand)
                    .and_then(|id| self.cards.get_by_alias(id))
                    .filter(|card| card.card_type.as_deref() == Some("SPELL") && card.cost >= 0)
                    .map(|card| card.cost);
                let observed = cost.filter(|n| *n >= 0);
                let preview_cost = printed.filter(|printed| match observed {
                    Some(actual) => actual == *printed,
                    None => {
                        !self.cs.opp_hand_cost_unknown.contains(&entity)
                            && self.opp_hand_cost_delta(entity).is_none()
                            && hand.creation_cost_delta.is_none()
                            && hand.pending_discount_source.is_none()
                    }
                });
                Some(AscentCost {
                    source,
                    printed,
                    observed,
                    preview_cost,
                })
            });
        self.forget_changed_identity(entity, Some(false), false);
        if let Some(cost) = cost.filter(|_| coin_source.is_none()) {
            self.cs.entity_cost.insert(entity, cost);
        }
        self.cs.coin_entities.shift_remove(&entity);
        self.cs.forged_entities.shift_remove(&entity);
        self.cs.history.opp_hand_buffs.shift_remove(&entity);
        let aya_coin = coin_source.and(self.cs.opp_aya_replacement);
        if let Some(hand) = self.cs.opp_hand.get_mut(&entity) {
            hand.card_id = None;
            hand.opening_coin = false;
            hand.ascent = ascent;
            hand.creator_card_id = Some(effect.to_owned());
            hand.coin_birth = coin_source.map(|source_entity| CoinBirth {
                source_entity,
                source_card_id: effect.to_owned(),
                confirmed: true,
            });
            hand.aya_coin = aya_coin;
            hand.hand_copy_pool = None;
            hand.excavated_treasure = None;
            hand.informant_class = None;
            hand.scion_runes = 0;
        }
    }

    /// 重连快照重新定义实体时不打印值为 0 的标签：断线期间失去的关键词与手牌攻击只能整体作废，
    /// 由区移动之后补发的标签重建。公开实体没给的关键词是未知的，也不回落到牌面；
    /// 未公开实体（无 cardId）的标签本就不可见，缺席不说明什么。
    pub(super) fn forget_snapshot_redefined_state(&mut self, entity_id: i64, card_id: &str) {
        self.cs.player_generation_effects.swap_remove(&entity_id);
        self.cs.hand_attack.shift_remove(&entity_id);
        self.cs.hand_temporary.shift_remove(&entity_id);
        self.cs.hand_powered_up.shift_remove(&entity_id);
        self.cs.first_corrupted_offers.swap_remove(&entity_id);
        if let Some(board) = self.cs.board.get_mut(&entity_id) {
            board.flags = BoardFlags::default();
            board.colossus_thaw_mana = None;
        }
        if self.bg.bg_mode || card_id.is_empty() {
            self.cs.forget_keywords(entity_id);
            return;
        }
        let unlisted = crate::markers::TRACKED_MECHANICS
            .iter()
            .map(|m| m.as_str())
            .chain(["FROZEN", "SILENCED"])
            .map(|tag| (tag.to_owned(), false))
            .collect();
        self.cs.entity_keywords.insert(entity_id, unlisted);
        self.cs.partial_keywords.insert(entity_id);
    }

    /// 换区主流程中的去向方结算。
    pub(super) fn apply_dest_zone(
        &mut self,
        ev: &ZoneEv<'_>,
        mine: bool,
        from_mine: bool,
        az_copy: bool,
    ) {
        if mine {
            self.apply_my_dest_zone(ev, from_mine, az_copy);
        } else {
            self.apply_opp_dest_zone(ev, from_mine);
        }
    }

    /// 在起手阶段满足条件时记录幸运币打出。
    pub(super) fn note_opening_coin_play_if_due(&mut self) {
        if self.bg.bg_mode || !self.cs.game.in_game || self.cs.game.turn > 1 {
            return;
        }
        self.note_opening_coin_play();
    }

    /* ═══════════ 重连快照重放 ═══════════ */

    /* ═══════════ controlChange ═══════════ */

    /// 处理实体控制者变化。
    pub(super) fn on_control_change(
        &mut self,
        entity_id: i64,
        card_id: &str,
        from_controller: i64,
        to_controller: i64,
        zone: &str,
    ) {
        if self.bg.bg_mode && zone == "PLAY" && from_controller != to_controller {
            self.bg.bg_shop.shift_remove(&entity_id);
            self.bg.bg_shop_slots.shift_remove(&entity_id);
            if from_controller == self.cs.my_player_id {
                self.bg.bg_my_play_minions.shift_remove(&entity_id);
            }
        }
        if from_controller != to_controller {
            self.retire_kazakus_trial(entity_id);
            self.move_repackaged_box(entity_id, to_controller, card_id);
            if matches!(
                self.cs.hand_temporary.get(&entity_id),
                Some(
                    crate::tracker::session::HandTemporary::Generated { .. }
                        | crate::tracker::session::HandTemporary::FromDeckDiscover
                )
            ) {
                self.cs.hand_temporary.swap_remove(&entity_id);
            }
            self.cs.player_generation_effects.swap_remove(&entity_id);
            self.cs.hand_powered_up.shift_remove(&entity_id);
            self.cs.first_corrupted_offers.swap_remove(&entity_id);
            self.cs.opp_dark_gifts.swap_remove(&entity_id);
            self.reset_school_holder(entity_id);
            self.cs.uluu_choices.swap_remove(&entity_id);
            self.cs.yshaarj_remaining.shift_remove(&entity_id);
            self.move_beatrix_copy(entity_id, to_controller, zone, true);
        }
        for controller in [from_controller, to_controller] {
            self.note_origin_controller(entity_id, controller);
        }
        let to_me = to_controller == self.cs.my_player_id;
        let from_me = from_controller == self.cs.my_player_id;
        if zone == "SETASIDE" {
            if let Some(card) = self.cs.history.void_cards.get_mut(&entity_id) {
                card.controller = to_controller;
            }
        }
        if from_controller != to_controller {
            self.cs.hidden_secret_plays.swap_remove(&entity_id);
            self.cs
                .generated_hand_cost_enchants
                .retain(|enchant, (target, _)| *enchant != entity_id && *target != entity_id);
            self.cs.history.my_amalgam_plays.swap_remove(&entity_id);
            self.cs
                .history
                .opp_drawn_spell_copies
                .swap_remove(&entity_id);
            self.cs.pending_board_copies.swap_remove(&entity_id);
            self.cs.fins_copies.swap_remove(&entity_id);
            self.cs.cheese_upgrades.swap_remove(&entity_id);
            self.forget_secret_hand_origin(entity_id);
            self.cs.godfrey_queues.shift_remove(&entity_id);
            self.cs.history.opp_dark_gift_births.swap_remove(&entity_id);
        }
        match zone {
            "HAND" => {
                if from_controller != to_controller {
                    self.cs.entity_cost.shift_remove(&entity_id);
                    self.cs.history.old_god_cost_reads.shift_remove(&entity_id);
                    self.cs.opp_hand_cost_delta.shift_remove(&entity_id);
                    self.cs.opp_hand_cost_unknown.shift_remove(&entity_id);
                    self.cs.my_hand_payment.shift_remove(&entity_id);
                }
                if to_me {
                    // 对手手牌被偷/换到我手
                    self.cs.opp_hand.shift_remove(&entity_id);
                    self.cs.history.opp_prepared.shift_remove(&entity_id);
                    self.cs.history.stolen_hand.shift_remove(&entity_id);
                    let original_deck_entity = self.original_deck_entity(entity_id, true);
                    let joined_copy = self.is_sideboard_joined_copy(entity_id, card_id);
                    if !card_id.is_empty() && (!original_deck_entity || joined_copy) {
                        self.cs.my_hand_gained.insert(
                            entity_id,
                            HandGained {
                                card_id: card_id.to_owned(),
                                foreign: false,
                            },
                        );
                    }
                    self.cs.my_hand.insert(entity_id, card_id.to_owned());
                    self.cs.history.my_hand_enter_turn.insert(
                        entity_id,
                        HandEnterTurn {
                            turn: self.cs.game.turn,
                            from_mulligan: false,
                        },
                    );
                    if from_controller > 0 && from_controller != self.cs.my_player_id {
                        self.cs.reconnect_held_replay.shift_remove(&entity_id);
                    }
                    self.cs.reconnect_opp_hand_replay.shift_remove(&entity_id);
                    self.touch_held_oracle(entity_id, card_id, true);
                } else if from_me {
                    // 我的手牌被偷/换到对手手
                    self.cs.my_hand_gained.shift_remove(&entity_id);
                    self.cs.my_hand.shift_remove(&entity_id);
                    self.cs.history.my_hand_creator.shift_remove(&entity_id);
                    self.cs.history.my_hand_enter_turn.shift_remove(&entity_id);
                    self.cs.reconnect_held_replay.shift_remove(&entity_id);
                    self.cs.reconnect_opp_hand_replay.shift_remove(&entity_id);
                    self.cs.held_spell_casts.shift_remove(&entity_id);
                    self.cs.opp_hand.insert(
                        entity_id,
                        OppHandRec::stolen(entity_id, self.cs.game.turn, card_id),
                    );
                    self.cs.history.stolen_hand.insert(entity_id);
                }
            }
            "DECK" => {
                self.transfer_deck_entity(entity_id, from_controller, to_controller, card_id);
            }
            "PLAY" => {
                // 精神控制类：场上持续物换边；随从计数跟随新控制者
                if from_controller != to_controller {
                    self.cs.pending_end_mana_secret = None;
                }
                if let Some(eff) = self.cs.effects.get_mut(&entity_id) {
                    eff.controller = to_controller;
                    if from_controller != to_controller {
                        eff.uldir_runes = eff.uldir_runes.map(|_| Default::default());
                    }
                }
                if let Some(minion) = self.cs.minions_in_play.get_mut(&entity_id) {
                    minion.controller = to_controller;
                    if from_controller != to_controller {
                        minion.hand_play_turn = None;
                    }
                }
                if self.cs.unknown_type_in_play.contains_key(&entity_id) {
                    self.cs
                        .unknown_type_in_play
                        .insert(entity_id, to_controller);
                }
                if let Some(board) = self.cs.board.get_mut(&entity_id) {
                    board.controller = Some(to_controller);
                }
                if self.bg.bg_mode {
                    self.bg_control_change_play(entity_id, card_id, from_me, to_me, to_controller);
                }
            }
            "SECRET" => {
                self.cs.secret_zone_owners.insert(entity_id, to_controller);
                if self.cs.effects.get(&entity_id).is_some_and(|effect| {
                    matches!(effect.kind, EffectKind::Quest | EffectKind::Objective)
                }) || self.secret_effect_kind(Some(card_id)).is_some()
                {
                    self.remember_secret_effect(
                        entity_id,
                        (!card_id.is_empty()).then_some(card_id),
                        to_controller,
                    );
                } else if to_me {
                    // 奥秘被偷到我方
                    self.cs.active_secrets.shift_remove(&entity_id);
                    self.cs.secret_creators.shift_remove(&entity_id);
                    self.cs.opp_known_secrets.shift_remove(&entity_id);
                    if self.is_secret_card(Some(card_id)) {
                        self.cs
                            .my_secret_cards
                            .insert(entity_id, card_id.to_owned());
                    }
                } else if from_me {
                    // 我方奥秘被偷
                    self.cs.my_secret_cards.shift_remove(&entity_id);
                    self.cs.active_secrets.insert(entity_id, IndexSet::new());
                    if self.is_secret_card(Some(card_id)) {
                        self.cs
                            .opp_known_secrets
                            .insert(entity_id, card_id.to_owned());
                    }
                }
            }
            _ => {}
        }
        if self.bg.bg_mode && matches!(zone, "HAND" | "PLAY") {
            self.with_bg_ctx(|ops, ctx| ops.refresh_bg_pool_holding(ctx));
        }
    }
}
