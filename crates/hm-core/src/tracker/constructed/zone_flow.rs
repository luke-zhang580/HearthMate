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
        if !ev.synthesized_snapshot && ev.from == "DECK" && ev.to != "DECK" {
            if from_mine {
                self.cs.deck_exit_pending.mine = true;
            } else if from_ctrl > 0 {
                self.cs.deck_exit_pending.opp = true;
            }
        }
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
        // 裂魂者的敌方复制带 CREATOR/CREATOR_DBID 或 DISPLAYED_CREATOR 指向 JAIL_430
        let displayed_az = ev
            .block_ctx
            .origin
            .as_deref()
            .and_then(|o| o.displayed_creator.as_ref())
            .is_some_and(|dc| {
                !dc.card_id.is_empty() && self.is_azalina_copy(Some(dc.card_id.as_str()), None)
            });
        let az_copy = self.is_azalina_copy(ev.creator_card_id, ev.creator_dbf_id) || displayed_az;
        // 开局发牌阶段生成的牌库不计（以卡组码为准）；但 Start-of-Game 洗入对手牌库的
        // 特定目标（如莱恩国王 `TIME_875t`）仍需登记，供后续 `TheKingslayers` 空发反推。
        if ev.setup_phase && ev.to == "DECK" && ev.from == "CREATED" && !az_copy {
            if !self.bg.bg_mode
                && !mine
                && !ev.card_id.is_empty()
                && self
                    .rules
                    .card_families()
                    .is_some_and(|f| f.is_kingslayer_whiff_target(ev.card_id))
            {
                self.cs
                    .history
                    .opp_known_shuffled_targets
                    .insert(ev.entity_id, (ev.card_id.to_owned(), 0));
            }
            return;
        }
        // 离开手牌时先按公开身份扣除地图集候选。洗牌和抽牌处理会清空
        // entity_drawers，有些返还牌只有这里记录了来源。
        if !self.bg.bg_mode
            && !ev.card_id.is_empty()
            && ev.from != "CREATED"
            && ev.to != "SETASIDE"
            && !ev.synthesized_snapshot
        {
            self.note_godfrey_card_resolved(
                ev.entity_id,
                ev.controller,
                ev.card_id,
                ev.creator_card_id,
            );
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
            self.cs.hand_health.shift_remove(&ev.entity_id);
            self.cs.hand_durability.shift_remove(&ev.entity_id);
            self.cs.hand_immolate.shift_remove(&ev.entity_id);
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
            // 生效中的传送门附魔足以确认导入的旧套牌已被替换，即使传送门是在原牌库抽空后才创建的。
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
            let hidden_opp_hand_transform = self.cs.my_player_id > 0
                && ev.controller > 0
                && ev.controller != self.cs.my_player_id
                && ev.from == "HAND"
                && ev.to == "HAND"
                && ev.card_id.is_empty()
                && self
                    .cs
                    .opp_hand
                    .get(&ev.entity_id)
                    .is_some_and(|h| self.projected_opp_hand_card_id(h).is_none());
            self.move_beatrix_copy(
                ev.entity_id,
                ev.controller,
                ev.to,
                ev.card_id,
                (ev.identity_changed && !hidden_opp_hand_transform) || ev.synthesized_snapshot,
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
                if !ev.card_id.is_empty() {
                    *self
                        .cs
                        .history
                        .shuffled_cards
                        .mine
                        .entry(ev.card_id.to_owned())
                        .or_insert(0) += 1;
                }
            } else {
                self.cs.history.shuffled.opp += 1;
                if !ev.card_id.is_empty() {
                    *self
                        .cs
                        .history
                        .shuffled_cards
                        .opp
                        .entry(ev.card_id.to_owned())
                        .or_insert(0) += 1;
                }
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

    fn track_shuffled_targets_and_setaside(
        &mut self,
        ev: &ZoneEv<'_>,
        from_mine: bool,
        mine: bool,
    ) {
        if !self.bg.bg_mode {
            if ev.to == "DECK"
                && !mine
                && !ev.card_id.is_empty()
                && self
                    .rules
                    .card_families()
                    .is_some_and(|f| f.is_kingslayer_whiff_target(ev.card_id))
            {
                let shuffled_turn = if ev.setup_phase {
                    0
                } else {
                    self.cs.game.turn.max(0)
                };
                self.cs
                    .history
                    .opp_known_shuffled_targets
                    .insert(ev.entity_id, (ev.card_id.to_owned(), shuffled_turn));
            } else if (!from_mine || !mine)
                && ev.card_id.is_empty()
                && matches!(ev.from, "DECK" | "HAND")
                && (matches!(ev.to, "PLAY" | "GRAVEYARD" | "REMOVEDFROMGAME" | "SETASIDE")
                    || (!from_mine && mine && matches!(ev.to, "HAND" | "DECK")))
            {
                // R17.9-01 [P0] / R17.10-02 [P1]：对手牌库/手牌匿名离区（含置外/移除及合并匿名跨侧偷牌）
                // 严禁按私有 `entity_id` 删表，对称清空。
                self.cs.history.opp_known_shuffled_targets.clear();
            } else if !ev.card_id.is_empty()
                && (matches!(ev.to, "PLAY" | "GRAVEYARD" | "REMOVEDFROMGAME" | "SETASIDE")
                    || ev.to == "HAND"
                    || (mine && ev.to == "DECK"))
            {
                self.cs
                    .history
                    .opp_known_shuffled_targets
                    .shift_remove(&ev.entity_id);
            }
        }
        let silent_deck_removal = ev
            .block_ctx
            .draw_source_card_id
            .as_deref()
            .or(ev.creator_card_id)
            .is_some_and(|src| self.rules.is_silent_deck_removal(src))
            || (!ev.card_id.is_empty() && self.rules.is_silent_deck_removal(ev.card_id));
        if ev.from == "DECK" && ev.to == "SETASIDE" && !self.bg.bg_mode && !silent_deck_removal {
            self.cs
                .history
                .deck_removed_to_setaside
                .insert(ev.entity_id);
        } else if ev.to != "GRAVEYARD" {
            self.cs
                .history
                .deck_removed_to_setaside
                .swap_remove(&ev.entity_id);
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
            // 在本次抽牌改动牌库账本之前，先冻结可能抽到的卡面集合。
            self.opponent_played_draw_candidates()
        } else {
            None
        };
        if let Some(actor) = ev.block_ctx.last_affected_by {
            self.cs.last_affected_by.insert(ev.entity_id, actor);
        }
        if let Some(creator_eid) = ev.block_ctx.creator_entity_id.map(|id| id.get()) {
            self.cs.entity_creator_id.insert(ev.entity_id, creator_eid);
            if matches!(ev.from, "CREATED" | "SETASIDE") && !ev.card_id.is_empty() {
                self.cs
                    .created_by_entity
                    .entry(creator_eid)
                    .or_default()
                    .push(ev.card_id.to_owned());
            }
        }
        self.track_shuffled_targets_and_setaside(ev, from_mine, mine);
        // 必须在 `apply_deck_zone` 清除 `deck_known` / `deck_dredged` / `opp_anonymous_dredged_top` 之前快照探底标记：
        // 公开牌顶探底（未洗牌、未被后置顶替且未隐藏离库）或对手匿名探底置顶均可授予隐藏手牌 `Dredged` 徽标（R17.2-01）。
        let was_anon_dredged = self
            .cs
            .history
            .opp_anonymous_dredged_top
            .is_some_and(|(id, _)| id == ev.entity_id);
        let opp_is_top = self.cs.history.deck_ends.opp.top_card() == Some(ev.entity_id)
            || self
                .cs
                .history
                .deck_known
                .opp
                .get(&ev.entity_id)
                .is_some_and(|e| {
                    !e.hidden_left_deck
                        && matches!(
                            e.position,
                            Some(
                                hm_contract::types::DeckPosition::Named(
                                    hm_contract::types::DeckPositionNamed::Top
                                ) | hm_contract::types::DeckPosition::Index(1)
                            )
                        )
                });
        let was_dredged = ev.from == "DECK"
            && ev.to == "HAND"
            && !from_mine
            && (was_anon_dredged
                || (opp_is_top
                    && (self
                        .cs
                        .history
                        .deck_known
                        .opp
                        .get(&ev.entity_id)
                        .is_some_and(|e| {
                            !e.hidden_left_deck
                                && e.source == hm_contract::types::DeckKnownSource::Dredge
                        })
                        || self.cs.history.deck_dredged.opp.contains(&ev.entity_id))));
        if !self.bg.bg_mode
            && ev.from == "DECK"
            && ev.to == "HAND"
            && !mine
            && !self.cs.game.my_turn
        {
            self.finish_owner_turn_start_secret();
        }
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
                if let Some(rec) = self.cs.opp_hand.get_mut(&target) {
                    rec.turn_end_discount_turn = Some(self.cs.game.turn);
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
        if was_dredged {
            if let Some(hand) = self.cs.opp_hand.get_mut(&ev.entity_id) {
                hand.dredged = true;
            }
        }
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
        self.note_round2_zone_counters(ev, mine);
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
            self.cs.entity_alternate_cost.shift_remove(&ev.entity_id);
            if ev.to != "HAND" {
                if let Some(&bid) = self.cs.history.bashana_treant_parent.get(&ev.entity_id) {
                    if let Some(batch) = self.cs.history.bashana_batches.get_mut(&bid) {
                        batch.live_treants.swap_remove(&ev.entity_id);
                    }
                }
            }
        }
        if ev.to == "DECK" && ev.from != "CREATED" {
            // 随从/手牌被洗回牌库（如心灵尖啸 / 埋葬 / 台风 EDR_232）后清除缓存费用，防后续对手抽牌泄露精确费用。
            self.cs.entity_cost.shift_remove(&ev.entity_id);
            self.cs.entity_alternate_cost.shift_remove(&ev.entity_id);
        }
        self.note_bashana_zone(ev, mine);
        // 任务进度缓存只对仍在局内的实体有意义
        if ev.to == "GRAVEYARD" || ev.to == "REMOVEDFROMGAME" {
            self.cs.quest_tag_cache.shift_remove(&ev.entity_id);
        }
        if mine && ev.to == "HAND" {
            self.note_opening_coin_play_if_due();
        }
    }

    fn note_bashana_zone(&mut self, ev: &ZoneEv<'_>, mine: bool) {
        if ev.from == "PLAY" && ev.to != "PLAY" {
            if let Some(batch) = self.cs.history.bashana_batches.get_mut(&ev.entity_id) {
                batch.left_play = true;
            }
        }
        if ev.being_played
            && ev.to == "PLAY"
            && !ev.card_id.is_empty()
            && self.rules.counter_table_contains(
                crate::tracker::rules_api::CounterTable::BashanaIds,
                ev.card_id,
            )
            && self
                .cs
                .history
                .bashana_batches
                .get(&ev.entity_id)
                .is_none_or(|b| b.left_play)
        {
            // 同张巴珊娜被回手再打（或首次打出且满手烧光无树人先入场）时，移除旧批次并解除旧树人归属，在队尾新建全新批次（mana_used = 0）。
            // 若树人已在当前 PLAY 块内先于延后 HAND->PLAY 入场（left_play == false），则保留刚建好的新批次。
            self.cs
                .history
                .bashana_treant_parent
                .retain(|_, parent| *parent != ev.entity_id);
            self.cs.history.bashana_batches.shift_remove(&ev.entity_id);
            self.cs.history.bashana_batches.insert(
                ev.entity_id,
                crate::tracker::session::BashanaBatch {
                    mine,
                    mana_used: 0,
                    live_treants: Default::default(),
                    left_play: false,
                },
            );
        }
        let is_bashana_treant_entry = ev.to == "HAND"
            && matches!(ev.from, "CREATED" | "SETASIDE")
            && ((!ev.card_id.is_empty()
                && self.rules.counter_table_contains(
                    crate::tracker::rules_api::CounterTable::BashanaTreantIds,
                    ev.card_id,
                )
                && ev.creator_card_id.is_none_or(|creator| {
                    self.rules.counter_table_contains(
                        crate::tracker::rules_api::CounterTable::BashanaIds,
                        creator,
                    )
                }))
                || (ev.card_id.is_empty()
                    && ev
                        .creator_card_id
                        .or(ev.block_ctx.draw_source_card_id.as_deref())
                        .is_some_and(|creator| {
                            self.rules.counter_table_contains(
                                crate::tracker::rules_api::CounterTable::BashanaIds,
                                creator,
                            )
                        })));
        if is_bashana_treant_entry {
            if let Some(bid) = ev
                .block_ctx
                .creator_entity_id
                .map(|id| id.get())
                .or_else(|| self.cs.entity_creator_id.get(&ev.entity_id).copied())
                .or(ev.block_ctx.block_source_entity)
            {
                let live_treant_birth = !ev.synthesized_snapshot && !ev.block_ctx.in_game_reset;
                if live_treant_birth
                    && self
                        .cs
                        .history
                        .bashana_batches
                        .get(&bid)
                        .is_some_and(|b| b.left_play)
                {
                    // 回手重打时树人可能在延后的 HAND->PLAY 前先入场：此时立刻翻篇为全新批次并移至队尾。
                    self.cs
                        .history
                        .bashana_treant_parent
                        .retain(|_, parent| *parent != bid);
                    self.cs.history.bashana_batches.shift_remove(&bid);
                }
                self.cs
                    .history
                    .bashana_treant_parent
                    .insert(ev.entity_id, bid);
                let batch = self.cs.history.bashana_batches.entry(bid).or_default();
                batch.mine = mine;
                if live_treant_birth {
                    batch.left_play = false;
                }
                batch.live_treants.insert(ev.entity_id);
            }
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
        self.cs.entity_alternate_cost.shift_remove(&entity_id);
        if let Some(&bid) = self.cs.history.bashana_treant_parent.get(&entity_id) {
            if let Some(batch) = self.cs.history.bashana_batches.get_mut(&bid) {
                batch.live_treants.swap_remove(&entity_id);
            }
        }
        self.cs.hand_powered_up.shift_remove(&entity_id);
        self.cs.forget_keywords(entity_id);
        if let Some(state) = self.cs.board.get_mut(&entity_id) {
            state.colossus_thaw_mana = None;
        }
        self.cs.my_hand_payment.shift_remove(&entity_id);
        self.cs.entity_cost.shift_remove(&entity_id);
        self.cs.history.old_god_cost_reads.shift_remove(&entity_id);
        self.cs.opp_hand_cost_delta.shift_remove(&entity_id);
        self.cs.opp_dark_gifts.swap_remove(&entity_id);
        self.cs.opp_hand_cost_unknown.shift_remove(&entity_id);
        self.cs
            .generated_hand_cost_enchants
            .retain(|_, (target, _)| *target != entity_id);
        self.cs.history.opp_prepared.shift_remove(&entity_id);
        self.unlink_opp_hand_copy_links(entity_id);
        if let Some(hand) = self.cs.opp_hand.get_mut(&entity_id) {
            hand.reset_for_identity_change();
        }
        self.cs.hand_attack.shift_remove(&entity_id);
        self.cs.hand_health.shift_remove(&entity_id);
        self.cs.hand_durability.shift_remove(&entity_id);
        self.cs.hand_immolate.shift_remove(&entity_id);
        self.cs
            .history
            .opp_hand_buff_sources
            .shift_remove(&entity_id);
        self.cs.assembled.shift_remove(&entity_id);
        self.cs.elise_location_parts.shift_remove(&entity_id);
        let Some(mine) = owner_mine else { return };
        let pending_mine = self
            .cs
            .pending_deck_exit
            .get(&entity_id)
            .is_some_and(|p| p.mine);
        let pending_opp = self
            .cs
            .pending_deck_exit
            .get(&entity_id)
            .is_some_and(|p| p.opp);
        if mine {
            if !in_deck && !pending_mine && !pending_opp {
                return;
            }
            if !self.bg.bg_mode {
                // R17.7-05：我方牌库隐藏变形若命中被暗偷的对手牌，记入 `opp_hidden_transformed`
                // 并对称置 `deck_model_tainted.opp = true`；凡在库且公开存在对手挂账离库时同步置污双侧防分叉
                // （暗偷进我方库的对手牌在 `my_deck_generated` 里，不置 `deck_model_tainted.mine` 会导致 World A vs B 分叉）。
                if pending_opp {
                    self.cs.history.opp_hidden_transformed.insert(entity_id);
                    self.cs.deck_model_tainted.opp = true;
                }
                if in_deck && self.cs.pending_deck_exit.values().any(|p| p.opp) {
                    self.cs.deck_model_tainted.opp = true;
                    self.cs.deck_model_tainted.mine = true;
                }
                if in_deck || pending_mine {
                    let newly_tainted = if self.cs.my_deck_generated.contains(&entity_id) {
                        false
                    } else {
                        self.cs.my_deck_transformed.insert(entity_id)
                    };
                    if newly_tainted {
                        self.cs.deck_model_tainted.mine = true;
                    }
                }
            }
        } else {
            let opp_drawn_hand = !in_deck
                && self.cs.opp_hand.get(&entity_id).is_some_and(|h| {
                    matches!(
                        h.origin,
                        hm_contract::types::OppHandOrigin::Drawn
                            | hm_contract::types::OppHandOrigin::Start
                    )
                });
            let hidden_opp_drawn_hand = opp_drawn_hand
                && self
                    .cs
                    .opp_hand
                    .get(&entity_id)
                    .is_some_and(|h| self.projected_opp_hand_card_id(h).is_none());
            if !in_deck && !pending_opp && !pending_mine && !opp_drawn_hand {
                return;
            }
            if pending_mine && !self.bg.bg_mode {
                self.cs.my_deck_transformed.insert(entity_id);
                self.cs.deck_model_tainted.mine = true;
            }
            // R17.4-03 / R17.5-04 / R17.5-05 / R17.7-05：
            // 1. 对手在库、挂账或隐藏 `Drawn` 手牌变形时无条件置 `deck_model_tainted.opp = true`；
            // 2. 当在库、挂账或隐藏 `Drawn` 手牌变形且公开存在我方挂账离库（`pending_deck_exit.values().any(|p| p.mine)`）时，
            //    对称置 `deck_model_tainted.mine = true`（与 `constructed.rs:2228` 对齐，不因变形的是被偷的我方牌还是对手原牌而分叉）；
            // 3. 变形只写入 `opp_hidden_transformed`、绝不写入 `opp_deck_generated`。
            if in_deck || pending_opp || hidden_opp_drawn_hand {
                self.cs.deck_model_tainted.opp = true;
            }
            if !self.bg.bg_mode
                && (in_deck || hidden_opp_drawn_hand || pending_opp)
                && self.cs.pending_deck_exit.values().any(|p| p.mine)
            {
                self.cs.deck_model_tainted.mine = true;
            }
            self.cs.history.opp_hidden_transformed.insert(entity_id);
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
        // R17.3-06 / R17.4-04 / R17.13-02：对手隐藏手牌原地变形时，严禁顺带清掉其保留的
        // `deck_known` / 双侧碧阿崔克丝保留副本 / `deck_ends.origins`（`MerchSeller` / `SweetDreams`）。
        let retained_hidden_opp_hand = owner_mine == Some(false)
            && self
                .cs
                .opp_hand
                .get(&entity_id)
                .is_some_and(|h| self.projected_opp_hand_card_id(h).is_none())
            && (self
                .cs
                .history
                .deck_known
                .opp
                .get(&entity_id)
                .is_some_and(|e| e.hidden_left_deck)
                || self
                    .cs
                    .history
                    .deck_known
                    .mine
                    .get(&entity_id)
                    .is_some_and(|e| e.hidden_left_deck)
                || self.has_retained_beatrix_copy(entity_id)
                || self
                    .cs
                    .history
                    .deck_ends
                    .opp
                    .origins
                    .contains_key(&entity_id)
                || self
                    .cs
                    .history
                    .deck_ends
                    .mine
                    .origins
                    .contains_key(&entity_id));
        if !in_deck && !retained_hidden_opp_hand {
            self.drop_deck_known(entity_id);
        }
        // R17.11-04：保留隐藏对手手牌原地暗变形不得作废旧礼盒身份，防悬停保留 `TOY_879t` 泄露 1-bit 侧信道。
        if !retained_hidden_opp_hand {
            self.forget_repackaged_identity(entity_id);
        }
        self.cs.entity_copied_from.shift_remove(&entity_id);
        self.cs.shuffled_hand_products.swap_remove(&entity_id);
        self.cs.player_generation_effects.swap_remove(&entity_id);
        self.reset_school_holder(entity_id);
        self.cs.history.my_amalgam_plays.swap_remove(&entity_id);
        self.cs.pending_board_copies.swap_remove(&entity_id);
        self.cs.fins_copies.swap_remove(&entity_id);
        self.cs.cheese_upgrades.swap_remove(&entity_id);
        self.forget_unrevealed_setup_copy(entity_id);
        if !retained_hidden_opp_hand {
            self.move_beatrix_copy(entity_id, 0, "", "", true);
        }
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
        self.cs.coin_entities.shift_remove(&entity_id);
        self.cs.forged_entities.shift_remove(&entity_id);
        self.cs.history.my_hand_creator.shift_remove(&entity_id);
        // R17.9-01 [P0]：对手隐藏态原地变形严禁按私有 `entity_id` 删 `opp_known_shuffled_targets`，
        // 仅按公开区域与手牌槽资格对称失效；已公开身份才按实体移除。
        if owner_mine == Some(false) {
            if in_deck {
                self.cs.history.opp_known_shuffled_targets.clear();
            } else if let Some((origin, turn, is_hidden)) =
                self.cs.opp_hand.get(&entity_id).map(|h| {
                    (
                        h.origin,
                        h.turn,
                        self.projected_opp_hand_card_id(h).is_none(),
                    )
                })
            {
                if is_hidden {
                    self.invalidate_opp_shuffled_targets_on_hidden_hand_slot(origin, turn);
                } else {
                    self.cs
                        .history
                        .opp_known_shuffled_targets
                        .shift_remove(&entity_id);
                }
            } else {
                self.cs
                    .history
                    .opp_known_shuffled_targets
                    .shift_remove(&entity_id);
            }
        } else {
            self.cs
                .history
                .opp_known_shuffled_targets
                .shift_remove(&entity_id);
        }
        self.forget_transformed_entity(entity_id, owner_mine, in_deck);
        self.forget_q8_entity(entity_id, true);
    }

    /// 对手隐藏手牌槽原地变形时按公开来源/回合资格对称失效 `opp_known_shuffled_targets`（R17.9-01）。
    pub(in crate::tracker) fn invalidate_opp_shuffled_targets_on_hidden_hand_slot(
        &mut self,
        origin: hm_contract::types::OppHandOrigin,
        turn: i64,
    ) {
        if matches!(
            origin,
            hm_contract::types::OppHandOrigin::Drawn | hm_contract::types::OppHandOrigin::Start
        ) {
            self.cs
                .history
                .opp_known_shuffled_targets
                .retain(|_, (_, shuffled_turn)| {
                    *shuffled_turn > 0
                        && (origin != hm_contract::types::OppHandOrigin::Drawn
                            || (turn > 0 && turn < *shuffled_turn))
                });
        }
    }

    /// 隐藏牌库变形（`DeckTransformTarget` 且 `!face_revealed`）的逐实体瞬态清理：
    /// 牌库已知行、碧阿崔克丝副本、`opp_known_shuffled_targets` 与礼盒身份均严禁在此按私有 `entity_id` 删改
    /// （R17.4-05 / R17.8-05 / R17.9-01 / R17.12-01；礼盒待明牌抽出/打出新卡面时由 `move_repackaged_box` 置 `Changed`）。
    pub(super) fn forget_hidden_deck_transform_entity(&mut self, entity_id: i64, mine: bool) {
        self.cs.entity_cost.shift_remove(&entity_id);
        self.cs.entity_alternate_cost.shift_remove(&entity_id);
        self.cs.history.old_god_cost_reads.shift_remove(&entity_id);
        self.cs.entity_copied_from.shift_remove(&entity_id);
        self.cs.shuffled_hand_products.swap_remove(&entity_id);
        self.forget_unrevealed_setup_copy(entity_id);
        for copies in self.cs.history.hogger_copies.values_mut() {
            if let Some(face @ crate::tracker::session::OpeningCopyFace::Hidden) =
                copies.get_mut(&entity_id)
            {
                *face = crate::tracker::session::OpeningCopyFace::ChangedBeforeReveal;
            }
        }
        self.cs.history.opp_dark_gift_births.swap_remove(&entity_id);
        self.cs
            .history
            .opp_drawn_spell_copies
            .swap_remove(&entity_id);
        self.cs.history.ectoplasm_births.swap_remove(&entity_id);
        if mine {
            self.retire_unplayed_shaladrassil_dream(entity_id);
            self.retire_kazakus_trial(entity_id);
            self.cs.player_generation_effects.swap_remove(&entity_id);
            self.reset_school_holder(entity_id);
            self.cs.history.my_amalgam_plays.swap_remove(&entity_id);
            self.cs.pending_board_copies.swap_remove(&entity_id);
            self.cs.fins_copies.swap_remove(&entity_id);
            self.cs.cheese_upgrades.swap_remove(&entity_id);
            self.forget_secret_hand_origin(entity_id);
            self.cs
                .history
                .opp_deck_generation_births
                .swap_remove(&entity_id);
            self.cs.lightbug_bottles.swap_remove(&entity_id);
            self.cs.history.informant_outcomes.swap_remove(&entity_id);
            self.cs.coin_entities.shift_remove(&entity_id);
            self.cs.forged_entities.shift_remove(&entity_id);
            self.cs.history.my_hand_creator.shift_remove(&entity_id);
            self.forget_transformed_entity(entity_id, Some(true), true);
            self.forget_q8_entity(entity_id, true);
        }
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
                self.cs.held_spell_casts.shift_remove(&entity);
                self.cs.reconnect_held_replay.shift_remove(&entity);
                self.forget_changed_identity(entity, Some(true), false);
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
        self.cs.hand_health.shift_remove(&entity_id);
        self.cs.hand_durability.shift_remove(&entity_id);
        self.cs.hand_immolate.shift_remove(&entity_id);
        self.cs.hand_temporary.shift_remove(&entity_id);
        self.cs.entity_alternate_cost.shift_remove(&entity_id);
        if let Some(&bid) = self.cs.history.bashana_treant_parent.get(&entity_id) {
            if let Some(batch) = self.cs.history.bashana_batches.get_mut(&bid) {
                batch.live_treants.swap_remove(&entity_id);
            }
        }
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
        self.note_hand_stored_value_zone(ev, mine);
        if mine {
            self.apply_my_dest_zone(ev, from_mine, az_copy);
        } else {
            self.apply_opp_dest_zone(ev, from_mine);
        }
    }

    /// 捕获手牌存储值：`VAC_525t2`（随从三明治）、`CATA_464t`（龙息）、`CATA_585`（火炬）、
    /// `TLC_252 -> TLC_829t`（溶解软泥怪→骨头），以及我方 `VAC_423` 未知牌库顶 0 费消耗。
    fn note_hand_stored_value_zone(&mut self, ev: &ZoneEv<'_>, mine: bool) {
        if self.bg.bg_mode || ev.synthesized_snapshot || ev.setup_phase {
            return;
        }
        if mine
            && ev.from == "DECK"
            && ev.to == "HAND"
            && ev.from_controller.is_none()
            && !ev.during_mulligan
            && self.cs.top_deck_zero_cost.mine > 0
        {
            self.cs.top_deck_zero_cost.mine -= 1;
        }
        // 1) 同块移入 SETASIDE 的随从（供 VAC_525t2 随从三明治记录内容）
        if ev.to == "SETASIDE" && !ev.card_id.is_empty() {
            let is_minion = ev.card_type == Some("MINION")
                || self
                    .cards
                    .get_by_alias(ev.card_id)
                    .is_some_and(|c| c.card_type.as_deref() == Some("MINION"));
            if is_minion {
                if let Some(seq) = ev.block_ctx.block_seq {
                    if self.cs.recent_setaside_minions.len() >= 8
                        && !self.cs.recent_setaside_minions.contains_key(&seq)
                    {
                        self.cs.recent_setaside_minions.shift_remove_index(0);
                    }
                    self.cs
                        .recent_setaside_minions
                        .entry(seq)
                        .or_default()
                        .push(ev.card_id.to_owned());
                }
            }
        }
        // 2) 同块阵亡随从的攻血快照（供 CATA_464 -> CATA_464t、TLC_252 -> TLC_829t）
        if ev.from == "PLAY" && ev.to == "GRAVEYARD" {
            let board_stats = self.cs.board.get(&ev.entity_id).and_then(|b| {
                let atk = b.atk?;
                let hp = b.health?;
                Some((atk, hp))
            });
            let printed_stats = self
                .cards
                .get_by_alias(ev.card_id)
                .and_then(|c| c.attack.zip(c.health));
            if let Some((atk, hp)) = board_stats.or(printed_stats) {
                if let Some(seq) = ev.block_ctx.block_seq {
                    if self.cs.recent_block_death_stats.len() >= 12 {
                        self.cs.recent_block_death_stats.shift_remove_index(0);
                    }
                    self.cs
                        .recent_block_death_stats
                        .insert(seq, (ev.card_id.to_owned(), atk, hp));
                }
                if crate::card_id::strip_set_prefix(ev.card_id) == "CATA_464" {
                    if self.cs.recent_block_death_stats.len() >= 12 {
                        self.cs.recent_block_death_stats.shift_remove_index(0);
                    }
                    self.cs
                        .recent_block_death_stats
                        .insert(ev.entity_id, (ev.card_id.to_owned(), atk, hp));
                }
            }
        }
        // 3) 进手时绑定存储内容 / 伤害 / 属性增益
        if ev.to == "HAND" {
            let base = crate::card_id::strip_set_prefix(ev.card_id);
            let creator_base = ev.creator_card_id.map(crate::card_id::strip_set_prefix);
            let draw_src_base = ev
                .block_ctx
                .draw_source_card_id
                .as_deref()
                .map(crate::card_id::strip_set_prefix);
            if base == "VAC_525t2" {
                if let Some(minions) = ev
                    .block_ctx
                    .block_seq
                    .and_then(|seq| self.cs.recent_setaside_minions.get(&seq))
                    .filter(|list| !list.is_empty())
                    .cloned()
                {
                    self.cs.sandwich_minions.insert(ev.entity_id, minions);
                }
            } else if base == "CATA_464t" || creator_base == Some("CATA_464") {
                let atk = ev
                    .block_ctx
                    .creator_entity_id
                    .and_then(|cid| self.cs.recent_block_death_stats.get(&cid.get()))
                    .filter(|(dead, _, _)| crate::card_id::strip_set_prefix(dead) == "CATA_464")
                    .map(|(_, atk, _)| *atk)
                    .or_else(|| {
                        ev.block_ctx
                            .block_seq
                            .and_then(|seq| self.cs.recent_block_death_stats.get(&seq))
                            .filter(|(dead, _, _)| {
                                crate::card_id::strip_set_prefix(dead) == "CATA_464"
                            })
                            .map(|(_, atk, _)| *atk)
                    })
                    .or_else(|| {
                        ev.block_ctx
                            .creator_entity_id
                            .and_then(|cid| self.cs.board.get(&cid.get()))
                            .and_then(|b| b.atk)
                    });
                if let Some(atk) = atk.filter(|&a| a > 0) {
                    self.cs.stored_hand_damage.insert(ev.entity_id, atk);
                }
            } else if base == "CATA_585" || creator_base == Some("CATA_585") {
                if let Some(excess) = ev
                    .block_ctx
                    .creator_entity_id
                    .and_then(|cid| self.cs.torch_pending_excess.get(&cid.get()).copied())
                    .filter(|&n| n > 0)
                {
                    self.cs.stored_hand_damage.insert(ev.entity_id, excess);
                }
            } else if base == "TLC_829t"
                || creator_base == Some("TLC_252")
                || draw_src_base == Some("TLC_252")
            {
                if let Some(&(_, atk, hp)) = ev
                    .block_ctx
                    .block_seq
                    .and_then(|seq| self.cs.recent_block_death_stats.get(&seq))
                {
                    if atk > 0 || hp > 0 {
                        self.cs.stored_hand_stats.insert(ev.entity_id, [atk, hp]);
                    }
                }
            }
        } else if ev.to == "DECK" {
            self.cs.stored_hand_damage.shift_remove(&ev.entity_id);
            self.cs.stored_hand_stats.shift_remove(&ev.entity_id);
        } else if matches!(ev.to, "SETASIDE" | "REMOVEDFROMGAME") {
            self.cs.sandwich_minions.shift_remove(&ev.entity_id);
            self.cs.stored_hand_damage.shift_remove(&ev.entity_id);
            self.cs.stored_hand_stats.shift_remove(&ev.entity_id);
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
            if zone != "DECK" && !card_id.is_empty() {
                self.drop_deck_known(entity_id);
            }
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
            // R17.10-01 / R17.12-02：凡隐藏区（含 REMOVEDFROMGAME，与 beatrix.rs 对齐）且空卡面的换控
            // 一律视为隐藏转移，不作废碧阿崔克丝副本，留待明牌 SHOW_ENTITY / 打出 / 空库时干净扣减。
            let hidden_transfer = card_id.is_empty()
                && matches!(
                    zone,
                    "DECK" | "HAND" | "SETASIDE" | "SECRET" | "REMOVEDFROMGAME"
                )
                && self.cs.my_player_id > 0
                && (from_controller != self.cs.my_player_id
                    || to_controller != self.cs.my_player_id);
            self.move_beatrix_copy(entity_id, to_controller, zone, card_id, !hidden_transfer);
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
            if zone != "DECK" && !self.bg.bg_mode {
                // R17.9-02：非牌库换控时，公开卡面按实体清理 `opp_known_shuffled_targets`，
                // 从对手侧隐藏换控（偷牌）对称清空以防后续 Kingslayers 空发误标无关暗手牌。
                if !card_id.is_empty() {
                    self.cs
                        .history
                        .opp_known_shuffled_targets
                        .shift_remove(&entity_id);
                } else if from_controller > 0 && !from_me {
                    self.cs.history.opp_known_shuffled_targets.clear();
                }
            }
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
                    if !from_me {
                        let prev_opp_id = self
                            .cs
                            .opp_hand
                            .get(&entity_id)
                            .and_then(|r| r.visible_card_id())
                            .map(str::to_owned);
                        let stolen_face = (!card_id.is_empty())
                            .then_some(card_id)
                            .or_else(|| prev_opp_id.as_deref().filter(|s| !s.is_empty()));
                        if let Some(fid) = stolen_face {
                            *self.cs.opp_stolen.entry(fid.to_owned()).or_insert(0) += 1;
                        }
                    }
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
                    let prev_hand_id = self.cs.my_hand.get(&entity_id).cloned();
                    let stolen_face = (!card_id.is_empty())
                        .then_some(card_id)
                        .or_else(|| prev_hand_id.as_deref().filter(|s| !s.is_empty()));
                    if let Some(fid) = stolen_face {
                        *self.cs.my_stolen.entry(fid.to_owned()).or_insert(0) += 1;
                    }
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
                }
                if let Some(minion) = self.cs.minions_in_play.get_mut(&entity_id) {
                    if from_me && !to_me && !minion.card_id.is_empty() {
                        *self.cs.my_stolen.entry(minion.card_id.clone()).or_insert(0) += 1;
                    } else if !from_me && to_me && !minion.card_id.is_empty() {
                        *self
                            .cs
                            .opp_stolen
                            .entry(minion.card_id.clone())
                            .or_insert(0) += 1;
                    }
                    minion.controller = to_controller;
                    if from_controller != to_controller {
                        minion.hand_play_turn = None;
                        minion.entered_turn = (self.cs.game.turn > 0).then_some(self.cs.game.turn);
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

    /// 统计疫病洗入、异职牌入手、巴莎娜树人自动施法与白骨领主亡语回合。
    fn note_round2_zone_counters(&mut self, ev: &ZoneEv<'_>, mine: bool) {
        use crate::tracker::rules_api::CounterTable as T;
        if self.bg.bg_mode
            || ev.setup_phase
            || ev.during_mulligan
            || ev.synthesized_snapshot
            || self.rewinding(ev)
        {
            return;
        }
        if ev.to == "DECK"
            && ev.from != "DECK"
            && !ev.card_id.is_empty()
            && ev.controller > 0
            && self
                .rules
                .counter_table_contains(T::PlagueTokenIds, ev.card_id)
        {
            // 洗入我方牌库的疫病来自对手，洗入对手牌库的疫病来自我方
            if mine {
                self.cs.history.plagues_shuffled.opp =
                    self.cs.history.plagues_shuffled.opp.saturating_add(1);
                *self
                    .cs
                    .history
                    .plague_cards
                    .opp
                    .entry(ev.card_id.to_owned())
                    .or_insert(0) += 1;
            } else {
                self.cs.history.plagues_shuffled.mine =
                    self.cs.history.plagues_shuffled.mine.saturating_add(1);
                *self
                    .cs
                    .history
                    .plague_cards
                    .mine
                    .entry(ev.card_id.to_owned())
                    .or_insert(0) += 1;
            }
        }
        if mine && ev.to == "HAND" && ev.from != "HAND" && !ev.card_id.is_empty() {
            if let (Some(my_cls), Some(card)) = (
                self.class_of_player(self.cs.my_player_id),
                self.cards.get_by_alias(ev.card_id),
            ) {
                let want = my_cls.to_uppercase();
                let mut classes = Vec::new();
                if let Some(c) = &card.card_class {
                    classes.push(c.to_uppercase());
                }
                if let Some(cs) = &card.classes {
                    classes.extend(cs.iter().map(|c| c.to_uppercase()));
                }
                classes.retain(|c| !c.is_empty() && c != "NEUTRAL");
                if !classes.is_empty() && !classes.contains(&want) {
                    self.cs.history.non_class_added_to_hand =
                        self.cs.history.non_class_added_to_hand.saturating_add(1);
                }
            }
        }
        // 无界空宇：牌库被摧毁 / 爆牌（DECK→GRAVEYARD）及场上非随从实体（武器 / 地标）被摧毁也减 1 费
        if ev.to == "GRAVEYARD" {
            let is_deck_burned = ev.from == "DECK"
                && !matches!(ev.card_type, Some("ENCHANTMENT" | "PLAYER" | "HERO"));
            let is_non_minion_play_destroyed = ev.from == "PLAY"
                && matches!(
                    self.zone_card_type(ev).as_deref(),
                    Some("WEAPON" | "LOCATION")
                );
            if is_deck_burned || is_non_minion_play_destroyed {
                self.cs.history.ceaseless_extra_destroyed =
                    self.cs.history.ceaseless_extra_destroyed.saturating_add(1);
            }
        }
        if !ev.being_played
            && ev.to == "PLAY"
            && ev.from != "PLAY"
            && !ev.card_id.is_empty()
            && ev.controller > 0
        {
            let creator = ev
                .creator_card_id
                .or(ev.block_ctx.draw_source_card_id.as_deref())
                .unwrap_or_default();
            let creator_eid = ev
                .block_ctx
                .creator_entity_id
                .map(|id| id.get())
                .or_else(|| self.cs.entity_creator_id.get(&ev.entity_id).copied());
            let bashana_bid = creator_eid.and_then(|cid| {
                self.cs
                    .history
                    .bashana_treant_parent
                    .get(&cid)
                    .copied()
                    .or_else(|| {
                        self.cs
                            .history
                            .bashana_batches
                            .contains_key(&cid)
                            .then_some(cid)
                    })
            });
            if bashana_bid.is_some()
                || (!creator.is_empty()
                    && (self
                        .rules
                        .counter_table_contains(T::BashanaTreantIds, creator)
                        || self.rules.counter_table_contains(T::BashanaIds, creator)))
            {
                if let Some(card) = self
                    .cards
                    .get_by_alias(ev.card_id)
                    .filter(|c| c.card_type.as_deref() == Some("SPELL"))
                {
                    let spent = card.cost.max(0);
                    if mine {
                        self.cs.history.bashana_mana_used.mine =
                            self.cs.history.bashana_mana_used.mine.saturating_add(spent);
                        self.cs.history.bashana_treants_cast.mine =
                            self.cs.history.bashana_treants_cast.mine.saturating_add(1);
                    } else {
                        self.cs.history.bashana_mana_used.opp =
                            self.cs.history.bashana_mana_used.opp.saturating_add(spent);
                        self.cs.history.bashana_treants_cast.opp =
                            self.cs.history.bashana_treants_cast.opp.saturating_add(1);
                    }
                    if let Some(bid) = bashana_bid {
                        if let Some(batch) = self.cs.history.bashana_batches.get_mut(&bid) {
                            batch.mana_used = batch.mana_used.saturating_add(spent);
                        }
                    }
                }
            }
        }
        if ev.from == "PLAY"
            && ev.to == "GRAVEYARD"
            && !ev.card_id.is_empty()
            && self
                .rules
                .counter_table_contains(T::BonelordFrostwhisperIds, ev.card_id)
            && !self
                .cs
                .board
                .get(&ev.entity_id)
                .is_some_and(|b| b.flags.silenced)
        {
            let death_ctrl = ev.from_controller.unwrap_or(ev.controller);
            if death_ctrl > 0 {
                self.cs
                    .history
                    .bonelord_trigger_turn
                    .entry(death_ctrl)
                    .or_insert(self.cs.game.turn);
            }
        }
    }
}
