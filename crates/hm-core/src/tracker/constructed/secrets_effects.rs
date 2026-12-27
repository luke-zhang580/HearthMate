//! 奥秘区与自动排除、英雄技能、场上随从、墓地、持续物与回合计数。

use indexmap::IndexSet;

use crate::card_id::strip_set_prefix;
use crate::cards_db::{CardPoolFormat, RuneCost};
use crate::events::{PlayResolution, PlayTargetObservation, SecretAction, SecretActionState};
use hm_contract::types::{EffectKind, GraveKind, MatchSide, MatchTimelinePlay};

use crate::rules::secrets::{SecretTrigger, SecretTriggerCtx};
use crate::tracker::model::{
    grave_key, is_hs_secret_card, is_hs_secret_zone_quest, is_non_board_occupancy_type,
    UldirRuneProgress,
};
use crate::tracker::session::{
    board_entity_state, MinionInPlay, PendingSecretElim, PendingUldirPlay, TurnGraved,
    MAX_PENDING_CASTS,
};
use crate::tracker::{model::EffectEntry, model::GraveEntry, Tracker};

use super::{
    card_has_mechanic, is_play_move, DamageEv, SecretTriggerQueue, TagEv, ZoneEv, MAX_PLAY_TIMELINE,
};

impl Tracker {
    /* ═══════════ 奥秘 / 任务 ═══════════ */

    /// 是否为奥秘卡。
    pub(in crate::tracker) fn is_secret_card(&self, card_id: Option<&str>) -> bool {
        let Some(card_id) = card_id.filter(|c| !c.is_empty()) else {
            return false;
        };
        is_hs_secret_card(self.cards.get_by_alias(card_id))
    }

    /// Public SECRET-zone objectives and sigils are ongoing spells.
    /// 构筑里补充事实未知的牌分不清是不是持续法术 / 任务（OBJECTIVE、SIGIL、QUESTLINE 都是补充标签），
    /// 拿不准就不判。
    pub(super) fn secret_effect_kind(&self, card_id: Option<&str>) -> Option<EffectKind> {
        let card = self.cards.get_by_alias(card_id.filter(|c| !c.is_empty())?);
        if !self.bg.bg_mode
            && card.is_some_and(|c| {
                self.cards.mechanic_facts(&c.id) == crate::cards_db::MechanicFacts::Unknown
            })
        {
            return None;
        }
        if !self.bg.bg_mode
            && card.is_some_and(|c| c.has_mechanic("OBJECTIVE") || c.has_mechanic("SIGIL"))
        {
            Some(EffectKind::Objective)
        } else {
            is_hs_secret_zone_quest(card).then_some(EffectKind::Quest)
        }
    }

    /// 同一玩家在场奥秘不可同名：`entity_id` 这个在场未知奥秘揭示为 `card_id` 时，
    /// 与它同时在场的其余未知奥秘都不可能是它。
    pub(super) fn exclude_revealed_secret(&mut self, entity_id: i64, card_id: &str) {
        if card_id.is_empty()
            || !self.cs.active_secrets.contains_key(&entity_id)
            || !self.is_secret_card(Some(card_id))
        {
            return;
        }
        let nid = self.rules.normalize_secret_id(card_id);
        for (eid, set) in &mut self.cs.active_secrets {
            if *eid != entity_id {
                set.insert(nid.clone());
            }
        }
    }

    /// Preserve independent quest/objective entities and their reported progress.
    pub(super) fn remember_secret_effect(
        &mut self,
        entity_id: i64,
        card_id: Option<&str>,
        controller: i64,
    ) {
        let cached = self.cs.quest_tag_cache.get(&entity_id).copied();
        let existing_kind = self.cs.effects.get(&entity_id).map(|e| e.kind);
        let kind = self
            .secret_effect_kind(card_id)
            .or_else(|| card_id.is_none().then_some(existing_kind).flatten());
        let Some(kind) =
            kind.filter(|kind| matches!(kind, EffectKind::Quest | EffectKind::Objective))
        else {
            self.cs.effects.shift_remove(&entity_id);
            return;
        };
        let mut confirmed = false;
        if matches!(
            existing_kind,
            Some(EffectKind::Quest | EffectKind::Objective)
        ) {
            if let Some(existing) = self.cs.effects.get_mut(&entity_id) {
                existing.kind = kind;
                if let Some(cid) = card_id {
                    existing.card_id = cid.to_string();
                }
                if controller > 0 {
                    existing.controller = controller;
                }
                if let Some(c) = cached {
                    if c.progress.is_some() {
                        existing.progress = c.progress;
                    }
                    if c.total.is_some() {
                        existing.total = c.total;
                    }
                }
            }
            confirmed = true;
        } else if existing_kind.is_none() && controller > 0 {
            self.cs.effects.insert(
                entity_id,
                EffectEntry {
                    entity_id,
                    card_id: card_id.unwrap_or_default().to_string(),
                    controller,
                    kind,
                    progress: cached.and_then(|c| c.progress),
                    total: cached.and_then(|c| c.total),
                    ..EffectEntry::default()
                },
            );
            confirmed = true;
        }
        if !confirmed {
            return;
        }
        self.cs.my_secret_cards.shift_remove(&entity_id);
        self.cs.active_secrets.shift_remove(&entity_id);
        self.forget_secret_hand_origin(entity_id);
        self.cs.secret_creators.shift_remove(&entity_id);
        self.cs.opp_known_secrets.shift_remove(&entity_id);
    }

    pub(super) fn reveal_hidden_secret_play(&mut self, entity: i64, controller: i64, id: &str) {
        if id.is_empty() {
            return;
        }
        let Some(seq) = self.cs.hidden_secret_plays.swap_remove(&entity) else {
            return;
        };
        if controller != self.related_player_id(hm_contract::types::MatchSide::Opp)
            || !self.is_secret_card(Some(id))
        {
            return;
        }
        *self.cs.played.opp.entry(id.to_owned()).or_default() += 1;
        let last = self
            .cs
            .history
            .opp_last_play
            .entry(id.to_owned())
            .or_default();
        if last.seq.is_none_or(|latest| latest < seq) {
            *last = super::super::session::OppPlay {
                entity_id: entity,
                seq: Some(seq),
                ..Default::default()
            };
        }
    }

    /// pipeline 4：奥秘区跟踪。
    pub(super) fn apply_secrets_zone(&mut self, ev: &ZoneEv<'_>) {
        if ev.identity_changed || ev.from_controller.is_some() {
            self.cs.hidden_secret_plays.swap_remove(&ev.entity_id);
        } else if ev.from == "SECRET" && ev.to != "SECRET" {
            self.reveal_hidden_secret_play(ev.entity_id, ev.controller, ev.card_id);
            self.cs.hidden_secret_plays.swap_remove(&ev.entity_id);
        } else if ev.to == "SECRET"
            && ev.card_id.is_empty()
            && ev.block_ctx.entering_secret
            && ev.controller > 0
            && ev.controller == self.related_player_id(hm_contract::types::MatchSide::Opp)
            && !ev.synthesized_snapshot
            && !ev.block_ctx.in_game_reset
            && super::is_play_move(ev)
            && !self.rewind_replayed(ev, true)
        {
            if let Some(seq) = ev.block_ctx.first_play_zone_seq {
                self.cs.hidden_secret_plays.insert(ev.entity_id, seq);
            }
        }
        if ev.to == "SECRET" {
            self.cs
                .secret_zone_owners
                .insert(ev.entity_id, ev.controller);
        } else if !self.cs.secret_zone_owners.is_empty() {
            self.cs.secret_zone_owners.swap_remove(&ev.entity_id);
        }
        if ev.to == "SECRET"
            && ev.controller == self.cs.my_player_id
            && self.is_secret_card(Some(ev.card_id))
        {
            self.cs
                .my_secret_cards
                .insert(ev.entity_id, ev.card_id.to_owned());
        } else if ev.to == "SECRET"
            && ev.card_id.is_empty()
            && ev.controller == self.cs.my_player_id
        {
            // 我方奥秘 SHOW_ENTITY 迟到：身份等 reveal 补登记
        } else if ev.to == "SECRET"
            && ev.from != "SECRET"
            && ev.controller > 0
            && ev.controller != self.cs.my_player_id
            && self.is_secret_card(Some(ev.card_id))
        {
            // 对手奥秘以明牌入区（FULL_ENTITY 带 CardID：我方无面谜团分给对手的那张、
            // Product 9 重施的已揭示奥秘等）：照样计数，按已知奥秘展示、不参与候选推断
            if !ev.synthesized_snapshot || !self.cs.active_secrets.contains_key(&ev.entity_id) {
                self.cs.active_secrets.insert(ev.entity_id, IndexSet::new());
            }
            self.cs
                .opp_known_secrets
                .insert(ev.entity_id, ev.card_id.to_owned());
        } else if ev.to == "SECRET" && ev.card_id.is_empty() {
            // 对手侧盖下时无身份，只能先按奥秘收着；重连快照重放同一个奥秘不清掉已有排除
            if !ev.synthesized_snapshot || !self.cs.active_secrets.contains_key(&ev.entity_id) {
                self.cs.active_secrets.insert(ev.entity_id, IndexSet::new());
            }
            let creator = ev
                .creator_card_id
                .map(str::to_owned)
                .or_else(|| ev.creator_dbf_id.and_then(|d| self.card_id_of_dbf(d)));
            if let Some(creator) =
                creator.filter(|_| !self.cs.secret_hand_origins.contains_key(&ev.entity_id))
            {
                self.cs.secret_creators.insert(ev.entity_id, creator);
            }
        } else if ev.from == "SECRET" && ev.to != "SECRET" {
            if !ev.synthesized_snapshot
                && !ev.block_ctx.in_game_reset
                && self
                    .cs
                    .secret_hand_origins
                    .get(&ev.entity_id)
                    .is_some_and(|saved| {
                        ev.block_ctx
                            .origin
                            .as_deref()
                            .is_some_and(|origin| saved.matches_origin(origin))
                    })
            {
                self.note_generated_secret_reveal(
                    ev.entity_id,
                    ev.controller,
                    ev.card_id,
                    ev.creator_card_id,
                );
            }
            // 触发揭示（TRIGGER 块内离区）；我方奥秘的触发与对手奥秘的推断无关
            if ev.secret_triggered
                && ev.from_controller.unwrap_or(ev.controller) != self.cs.my_player_id
            {
                if let Some(action) = &ev.block_ctx.secret_action {
                    self.answer_opp_secret_trigger(action.seq, ev.entity_id);
                } else {
                    self.drop_responded_secret_elims();
                }
            }
            self.exclude_revealed_secret(ev.entity_id, ev.card_id);
            self.cs.active_secrets.shift_remove(&ev.entity_id);
            self.forget_secret_hand_origin(ev.entity_id);
            self.cs.secret_creators.shift_remove(&ev.entity_id);
            self.cs.opp_known_secrets.shift_remove(&ev.entity_id);
            self.cs.my_secret_cards.shift_remove(&ev.entity_id);
        }
    }

    /// 在场英雄技能登记：进 PLAY 的 HERO_POWER 按
    /// 控制者记下（同实体换身份照样重记），离开 PLAY 时注销。换英雄技能 / 换英雄的新旧两条区移动不论先后，
    /// 旧实体离场只注销仍指向它的那条。月亮的祝福 `EDR_449p` 的费用上限读这个实体的 `entity_cost`。
    pub(super) fn track_hero_power_zone(&mut self, ev: &ZoneEv<'_>) {
        if ev.to == "PLAY"
            && ev.controller > 0
            && self.zone_card_type(ev).as_deref() == Some("HERO_POWER")
        {
            self.register_hero_power(ev.controller, ev.entity_id, ev.card_id);
        } else if ev.from == "PLAY" {
            self.cs
                .hero_power_entity
                .retain(|_, eid| *eid != ev.entity_id);
            self.cs.hero_power_cards.shift_remove(&ev.entity_id);
        }
    }

    pub(super) fn register_hero_power(&mut self, controller: i64, entity: i64, card_id: &str) {
        self.cs.hero_power_entity.retain(|_, id| *id != entity);
        if let Some(old) = self.cs.hero_power_entity.insert(controller, entity) {
            self.cs.hero_power_cards.shift_remove(&old);
        }
        if card_id.is_empty() {
            self.cs.hero_power_cards.shift_remove(&entity);
        } else {
            self.cs.hero_power_cards.insert(entity, card_id.to_owned());
        }
    }

    /// pipeline 7：场上随从登记。
    pub(super) fn track_minions_in_play(&mut self, ev: &ZoneEv<'_>) {
        if ev.to == "PLAY" {
            // 值为 0 的 DAMAGE 不打印：实时入场没给就是没受伤；快照重新定义时没给是未知
            if !self.bg.bg_mode && ev.from != "PLAY" && !ev.synthesized_snapshot {
                board_entity_state(&mut self.cs.board, ev.entity_id)
                    .damage
                    .get_or_insert(0);
            }
            let t = self.zone_card_type(ev);
            match t.as_deref() {
                Some("MINION") => {
                    let previous = self.cs.minions_in_play.get(&ev.entity_id);
                    let prev_seq = previous.map(|m| m.seq);
                    let prev_entered_turn = previous.and_then(|m| m.entered_turn);
                    let hand_play_turn = if !ev.identity_changed
                        && !ev.synthesized_snapshot
                        && !ev.block_ctx.in_game_reset
                        && !ev.setup_phase
                        && ev.controller > 0
                        && ev.from_controller.is_none()
                        && !ev.card_id.is_empty()
                    {
                        if is_play_move(ev) && ev.block_ctx.first_play_zone_seq.is_some() {
                            (self.cs.game.turn > 0).then_some(self.cs.game.turn)
                        } else if ev.from == "PLAY" {
                            previous
                                .filter(|m| {
                                    m.card_id == ev.card_id && m.controller == ev.controller
                                })
                                .and_then(|m| m.hand_play_turn)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    // 首次进场（打出或召唤）才计入种族/衍生物入场计数
                    if prev_seq.is_none()
                        && !self.bg.bg_mode
                        && !ev.setup_phase
                        && !ev.synthesized_snapshot
                    {
                        self.note_summoned(ev.controller, ev.card_id);
                        // HDT DeathrattleMinionsSummonedThisGameCounter @ 555499e：
                        // 活体 DEATHRATTLE 或卡库亡语均算；重连快照/重复进场由外层排除。
                        let deathrattle = ev.deathrattle
                            || self.cards.get_by_alias(ev.card_id).is_some_and(|c| {
                                c.mechanics
                                    .as_ref()
                                    .is_some_and(|m| m.iter().any(|x| x == "DEATHRATTLE"))
                            });
                        if deathrattle && ev.controller > 0 {
                            let is_me = ev.controller == self.cs.my_player_id;
                            let count = if is_me {
                                &mut self.cs.history.deathrattle_summons.mine
                            } else {
                                &mut self.cs.history.deathrattle_summons.opp
                            };
                            *count = count.saturating_add(1);
                            if !ev.card_id.is_empty() {
                                let map = if is_me {
                                    &mut self.cs.history.deathrattle_summon_cards.mine
                                } else {
                                    &mut self.cs.history.deathrattle_summon_cards.opp
                                };
                                *map.entry(ev.card_id.to_owned()).or_insert(0) += 1;
                            }
                        }
                    }
                    let entered_turn = if prev_seq.is_none()
                        && !self.bg.bg_mode
                        && !ev.setup_phase
                        && !ev.synthesized_snapshot
                        && self.cs.game.turn > 0
                    {
                        Some(self.cs.game.turn)
                    } else {
                        prev_entered_turn
                    };
                    let seq = prev_seq.unwrap_or_else(|| {
                        self.cs.play_seq += 1;
                        self.cs.play_seq
                    });
                    self.cs.minions_in_play.insert(
                        ev.entity_id,
                        MinionInPlay {
                            controller: ev.controller,
                            card_id: ev.card_id.to_owned(),
                            seq,
                            hand_play_turn,
                            entered_turn,
                        },
                    );
                    self.cs.unknown_type_in_play.shift_remove(&ev.entity_id);
                }
                Some("LOCATION") if !self.cs.effects.contains_key(&ev.entity_id) => {
                    // A location whose identity is still hidden nevertheless occupies a slot.
                    self.cs.minions_in_play.shift_remove(&ev.entity_id);
                    self.cs
                        .unknown_type_in_play
                        .insert(ev.entity_id, ev.controller);
                    self.clear_constructed_board_combat(ev.entity_id);
                }
                Some(t) if is_non_board_occupancy_type(t) => {
                    self.cs.minions_in_play.shift_remove(&ev.entity_id);
                    self.clear_constructed_board_combat(ev.entity_id);
                    self.cs.unknown_type_in_play.shift_remove(&ev.entity_id);
                }
                _ => {
                    // 卡库未知 / CARDTYPE 未揭示：可能占格
                    self.cs
                        .unknown_type_in_play
                        .insert(ev.entity_id, ev.controller);
                }
            }
        } else if ev.from == "PLAY" {
            self.cs.minions_in_play.shift_remove(&ev.entity_id);
            self.cs.unknown_type_in_play.shift_remove(&ev.entity_id);
            self.clear_constructed_board_combat(ev.entity_id);
            self.cs.weapon_atk.shift_remove(&ev.entity_id);
            self.cs
                .weapon_cannot_attack_heroes
                .shift_remove(&ev.entity_id);
        }
    }

    /// 触发时刻的奥秘条件上下文。
    #[must_use]
    pub(super) fn secret_ctx(&self) -> SecretTriggerCtx {
        let mut owner = 0;
        let mut owner_occupancy = 0;
        let mut actor = Some(0);
        for (eid, m) in &self.cs.minions_in_play {
            if m.controller == self.cs.my_player_id {
                // 动作方随从里剔除濒死（DAMAGE ≥ HEALTH，DEATHS 块在 PLAY 块之后才结算）与休眠的：
                // 它们都不是奥秘的合法目标，算进去会把「需要我方有随从」的奥秘误排除
                match self.board_minion_is_dying_or_dormant(*eid) {
                    Some(false) => actor = actor.map(|n| n + 1),
                    Some(true) => {}
                    None => actor = None,
                }
            } else {
                // 休眠随从仍占场位（boardFree 须计入），但不计入可用随从数（如 Open the Cages）
                owner_occupancy += 1;
                if !self.cs.board.get(eid).is_some_and(|b| b.flags.dormant) {
                    owner += 1;
                }
            }
        }
        for e in self.cs.effects.values() {
            if e.kind == EffectKind::Location && e.controller != self.cs.my_player_id {
                owner_occupancy += 1;
            }
        }
        let mut owner_unknown = 0;
        for c in self.cs.unknown_type_in_play.values() {
            if *c != self.cs.my_player_id {
                owner_occupancy += 1;
                owner_unknown += 1;
            }
        }
        SecretTriggerCtx {
            owner_minions_in_play: Some(owner),
            owner_board_occupancy: Some(owner_occupancy),
            actor_minions_in_play: actor,
            owner_hand_size: self
                .cs
                .counts
                .hand_known
                .opp
                .then_some(self.cs.counts.hand.opp),
            owner_hand_limit: self
                .cs
                .hand_limits
                .get(&self.resolve_opp_pid(None))
                .copied(),
            actor_cards_played_this_turn: Some(self.cs.cards_played_this_turn.mine),
            actor_cards_drawn_this_turn: Some(self.cs.cards_drawn_this_turn.mine),
            is_actor_turn: Some(self.cs.game.my_turn),
            owner_has_unknown_in_play: Some(owner_unknown > 0),
            owner_hero_damaged_this_turn: self.cs.opp_hero_damaged_on_my_turn,
            ..SecretTriggerCtx::default()
        }
    }

    /// 场上随从已濒死（DAMAGE ≥ HEALTH）或休眠。血量未知时不下结论（按存活算）；
    /// 重连快照没列出 DORMANT 的随从是否休眠未知（`None`）。
    pub(in crate::tracker) fn board_minion_is_dying_or_dormant(
        &self,
        entity_id: i64,
    ) -> Option<bool> {
        let b = self.cs.board.get(&entity_id);
        let dying = b
            .is_some_and(|b| matches!((b.health, b.damage), (Some(h), Some(d)) if h > 0 && d >= h));
        if dying || b.is_some_and(|b| b.flags.dormant) {
            return Some(true);
        }
        (!self.cs.keywords_unlisted(entity_id)).then_some(false)
    }

    pub(super) fn observed_secret_death(ev: &ZoneEv<'_>) -> bool {
        ev.block_ctx.in_death_resolution
            && ev.block_ctx.secret_action.is_some()
            && !ev.synthesized_snapshot
            && !ev.setup_phase
            && !ev.identity_changed
            && ev.from_controller.is_none()
            && !ev.block_ctx.in_game_reset
            && ev.controller > 0
    }

    pub(super) fn died_turn_after_hand_play(&self, ev: &ZoneEv<'_>) -> bool {
        Self::observed_secret_death(ev)
            && ev.block_ctx.died_in_first_turn_in_play
            && self
                .cs
                .minions_in_play
                .get(&ev.entity_id)
                .is_some_and(|minion| {
                    minion.controller == ev.controller
                        && minion.card_id == ev.card_id
                        && minion.hand_play_turn.and_then(|turn| turn.checked_add(1))
                            == Some(self.cs.game.turn)
                })
    }

    pub(super) fn avenge_survivor(&self, ev: &ZoneEv<'_>) -> Option<i64> {
        if !Self::observed_secret_death(ev) {
            return None;
        }
        self.cs.minions_in_play.iter().find_map(|(&id, minion)| {
            (id != ev.entity_id
                && minion.controller == ev.controller
                && self.confirmed_active_minion(id))
            .then_some(id)
        })
    }

    pub(super) fn confirmed_active_minion(&self, id: i64) -> bool {
        !self.cs.keywords_unlisted(id)
            && self.cs.board.get(&id).is_some_and(|board| {
                !board.flags.dormant
                    && matches!((board.health, board.damage),
                (Some(health), Some(damage)) if health > damage && damage >= 0)
            })
    }

    /// 没有解析器结算块的事件沿用旧的动作边界。已知根块的候选等待该块封口。
    pub(in crate::tracker) fn begin_secret_action(&mut self) {
        self.finish_owner_turn_start_secret();
        if self.cs.pending_secret_elims.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.cs.pending_secret_elims);
        for p in pending {
            if p.action.is_some() {
                self.cs.pending_secret_elims.push(p);
                continue;
            }
            match p.play.as_ref().map(PlayTargetObservation::resolution) {
                None => self.apply_secret_elimination(p),
                Some(PlayResolution::Abandoned) => {}
                // Nested actions are not the end of the owning spell's response
                // window, even if an entire input batch already sealed it.
                Some(_) => self.cs.pending_secret_elims.push(p),
            }
        }
    }

    /// Settle completed observations at a turn or scene boundary.
    pub(in crate::tracker) fn settle_play_secret_elims(&mut self) {
        self.settle_play_secret_elims_if(|_| true);
    }

    pub(super) fn settle_secret_elims_before(&mut self, next_root: i64) {
        self.settle_play_secret_elims_if(|p| p.root_seq().is_some_and(|seq| seq < next_root));
    }

    /// At the end of the input batch all responses in any completed root have
    /// reached the tracker. A nested PLAY can seal before its root closes.
    pub(in crate::tracker) fn settle_root_play_secret_elims(&mut self) {
        let root = self.root_play_seq;
        self.settle_play_secret_elims_if(|p| {
            p.action.is_some() || p.play_block_seq.is_none() || p.play_block_seq == root
        });
    }

    pub(super) fn settle_play_secret_elims_if(
        &mut self,
        can_settle: impl Fn(&PendingSecretElim) -> bool,
    ) {
        let window_lost = !self.cs.game.my_turn;
        for p in std::mem::take(&mut self.cs.pending_secret_elims) {
            let action = p.action.as_ref().map(SecretAction::state);
            let attack = p.attack_resolution.as_ref().map(SecretAction::state);
            let play = p.play.as_ref().map(PlayTargetObservation::resolution);
            if action == Some(SecretActionState::Abandoned)
                || attack == Some(SecretActionState::Abandoned)
                || matches!(
                    play,
                    Some(
                        PlayResolution::Abandoned
                            | PlayResolution::Sealed {
                                countered: true,
                                ..
                            }
                    )
                )
            {
                continue;
            }
            let waiting = action == Some(SecretActionState::Open)
                || attack == Some(SecretActionState::Open)
                || play == Some(PlayResolution::Pending);
            if waiting && window_lost {
                continue;
            }
            if !waiting && can_settle(&p) {
                self.apply_secret_elimination(p);
            } else {
                self.cs.pending_secret_elims.push(p);
            }
        }
    }

    /// An opponent secret left play without a SecretTriggered event to place it.
    pub(super) fn drop_responded_secret_elims(&mut self) {
        self.cs.pending_secret_elims.clear();
        self.cs.pending_end_mana_secret = None;
        self.cs.pending_owner_turn_start = None;
    }

    pub(super) fn answer_opp_secret_trigger(&mut self, root_block_seq: i64, entity_id: i64) {
        self.settle_secret_elims_before(root_block_seq);
        self.cs.last_opp_secret_response = Some((root_block_seq, entity_id));
        self.cs.pending_end_mana_secret = None;
        self.cs.pending_owner_turn_start = None;
        self.cs
            .pending_secret_elims
            .retain(|p| p.root_seq().is_some_and(|seq| seq > root_block_seq));
    }

    /// The parser restarts at a reconnect snapshot: a PLAY it had not sealed
    /// never will be. Such a cast stays in the unconfirmed aggregate as an
    /// unknown outcome; inferences of sealed PLAYs land, the rest are dropped.
    pub(in crate::tracker) fn abandon_unsealed_plays(&mut self) {
        self.settle_spell_casts();
        for play in std::mem::take(&mut self.cs.pending_uldir_plays) {
            self.apply_uldir_play(&play.targets, play.actor, None);
        }
        if !self.cs.pending_non_spell_plays.is_empty() {
            self.cs.pending_non_spell_plays.clear();
            self.cs.play_timeline.mark_history_gap();
        }
        if !self.cs.history.pending_spell_casts.is_empty() {
            self.cs.history.pending_spell_casts.clear();
            self.cs.play_timeline.mark_history_gap();
        }
        self.settle_play_secret_elims();
        self.drop_responded_secret_elims();
    }

    pub(in crate::tracker) fn finish_end_mana_secret(&mut self, turn: i64) {
        if let Some((observed_turn, pending)) = self.cs.pending_end_mana_secret.take() {
            if (observed_turn..=observed_turn.saturating_add(1)).contains(&turn) {
                self.apply_secret_elimination(pending);
            }
        }
    }

    pub(in crate::tracker) fn finish_owner_turn_start_secret(&mut self) {
        if let Some((_, pending)) = self.cs.pending_owner_turn_start.take() {
            self.apply_secret_elimination(pending);
        }
    }

    pub(in crate::tracker) fn apply_secret_trigger_now(&mut self, trigger: SecretTrigger) {
        if let Some(pending) = self.secret_elimination_candidates(trigger, None) {
            self.apply_secret_elimination(pending);
        }
    }

    pub(super) fn apply_secret_elimination(&mut self, mut p: PendingSecretElim) {
        if p.require_minion_target
            && !matches!(
                p.play.as_ref().map(PlayTargetObservation::resolution),
                Some(PlayResolution::Sealed {
                    target: crate::events::PlayTarget::Character { minion: true, .. },
                    countered: false,
                })
            )
        {
            return;
        }
        if let Some(ordinal) = p.card_play_ordinal {
            // The played card can fill the opposing board or hand before the
            // secret checks. A condition has to hold both at the count and now.
            let ctx = SecretTriggerCtx {
                actor_cards_played_this_turn: Some(ordinal),
                ..self.secret_ctx()
            };
            let eligible = self
                .rules
                .secrets_eliminated_by(SecretTrigger::CardPlayCount, &ctx);
            p.ids.retain(|id| eligible.contains(id));
        }
        if let Some((id, seq)) = p.avenge_survivor {
            let still_eligible = self.cs.minions_in_play.get(&id).is_some_and(|minion| {
                minion.seq == seq && minion.controller == self.resolve_opp_pid(None)
            }) && self.confirmed_active_minion(id);
            if !still_eligible {
                p.ids.retain(|id| id != "FP1_020");
            }
        }
        if p.ids.iter().any(|id| id == "TIME_620")
            && self
                .secret_ctx()
                .owner_board_occupancy
                .is_none_or(|count| count >= 7)
        {
            p.ids.retain(|id| id != "TIME_620");
        }
        if p.ids.iter().any(|id| id == "ULD_152")
            && !p.pressure_plate_targets.iter().any(|&(id, seq)| {
                self.cs.minions_in_play.get(&id).is_some_and(|minion| {
                    minion.seq == seq && minion.controller == self.cs.my_player_id
                }) && self.confirmed_active_minion(id)
            })
        {
            p.ids.retain(|id| id != "ULD_152");
        }
        // 存活门：清算要摧毁造成伤害的随从。
        if p.require_in_play_entity_id
            .is_some_and(|eid| !self.cs.minions_in_play.contains_key(&eid))
        {
            return;
        }
        // 随从战吼内自亡门：镜像实体等仅在打出随从仍存活在场时触发。
        if let Some(eid) = p.played_minion_entity_id {
            if !self.cs.minions_in_play.contains_key(&eid)
                || self.board_minion_is_dying_or_dormant(eid) == Some(true)
            {
                p.ids
                    .retain(|id| !self.rules.secret_requires_played_minion_alive(id));
            }
        }
        if p.ids.is_empty() {
            return;
        }
        for eid in &p.targets {
            if self.cs.secret_locked.contains(eid) {
                continue;
            }
            let Some(set) = self.cs.active_secrets.get_mut(eid) else {
                continue;
            };
            for id in &p.ids {
                set.insert(id.clone());
            }
        }
    }

    /// 按触发动作和上下文计算奥秘排除。
    pub(in crate::tracker) fn fire_secret_trigger(
        &mut self,
        trigger: SecretTrigger,
        extra: Option<&SecretTriggerCtx>,
        require_in_play_entity_id: Option<i64>,
    ) {
        self.fire_secret_trigger_for_play(trigger, extra, require_in_play_entity_id, None, None);
    }

    pub(super) fn fire_secret_trigger_for_play(
        &mut self,
        trigger: SecretTrigger,
        extra: Option<&SecretTriggerCtx>,
        require_in_play_entity_id: Option<i64>,
        play: Option<(PlayTargetObservation, Option<i64>)>,
        action: Option<&SecretAction>,
    ) {
        self.queue_secret_trigger(SecretTriggerQueue {
            trigger,
            extra,
            require_in_play_entity_id,
            played_minion_entity_id: None,
            play,
            require_minion_target: false,
            action,
            attack_resolution: None,
        });
    }

    pub(super) fn queue_secret_trigger(&mut self, req: SecretTriggerQueue<'_>) {
        let SecretTriggerQueue {
            trigger,
            extra,
            require_in_play_entity_id,
            played_minion_entity_id,
            play,
            require_minion_target,
            action,
            attack_resolution,
        } = req;
        if attack_resolution.is_some_and(|attack| attack.state() == SecretActionState::Abandoned) {
            return;
        }
        if let Some(action) = action {
            if self
                .cs
                .last_opp_secret_response
                .is_some_and(|(seq, _)| seq == action.seq)
            {
                return;
            }
        }
        let Some(mut pending) = self.secret_elimination_candidates(trigger, extra) else {
            return;
        };
        pending.played_minion_entity_id = played_minion_entity_id;
        if action.is_none()
            && play.is_none()
            && require_in_play_entity_id.is_none()
            && self.cs.active_secrets.len() <= 1
        {
            self.apply_secret_elimination(pending);
            return;
        }
        // An unfinished/corrupt PLAY may never release its inference.
        if self.cs.pending_secret_elims.len() >= MAX_PENDING_CASTS {
            return;
        }
        let (play, play_block_seq) = play.unzip();
        pending.require_in_play_entity_id = require_in_play_entity_id;
        pending.play = play;
        pending.play_block_seq = play_block_seq.flatten();
        pending.require_minion_target = require_minion_target;
        pending.action = action.cloned();
        pending.attack_resolution = attack_resolution.cloned();
        pending.avenge_survivor = extra
            .and_then(|ctx| ctx.owner_death_survivor)
            .and_then(|id| {
                self.cs
                    .minions_in_play
                    .get(&id)
                    .map(|minion| (id, minion.seq))
            });
        if trigger == SecretTrigger::CardPlayCount {
            pending.card_play_ordinal = extra.and_then(|ctx| ctx.actor_cards_played_this_turn);
        }
        self.cs.pending_secret_elims.push(pending);
    }

    pub(in crate::tracker) fn secret_elimination_candidates(
        &self,
        trigger: SecretTrigger,
        extra: Option<&SecretTriggerCtx>,
    ) -> Option<PendingSecretElim> {
        if self.cs.active_secrets.is_empty() {
            return None;
        }
        let base = self.secret_ctx();
        let ctx = match extra {
            Some(extra) => base.overlay(extra),
            None => base,
        };
        let eliminated = self.rules.secrets_eliminated_by(trigger, &ctx);
        if eliminated.is_empty() {
            return None;
        }
        // 锁定的奥秘（Tight-Lipped Witness 在场）不落排除，挂起时也不收进目标
        let targets: Vec<i64> = self
            .cs
            .active_secrets
            .keys()
            .copied()
            .filter(|eid| !self.secret_is_locked(*eid))
            .collect();
        // A deferred PLAY can arrive before its final damage or death tags.
        // Only a confirmed target in the same board stay supports exclusion.
        let pressure_plate_targets = if eliminated.iter().any(|id| id == "ULD_152") {
            self.cs
                .minions_in_play
                .iter()
                .filter_map(|(&id, minion)| {
                    (minion.controller == self.cs.my_player_id && self.confirmed_active_minion(id))
                        .then_some((id, minion.seq))
                })
                .collect()
        } else {
            Vec::new()
        };
        (!targets.is_empty()).then_some(PendingSecretElim {
            ids: eliminated,
            targets,
            pressure_plate_targets,
            ..Default::default()
        })
    }

    /* ═══════════ 墓地 / 持续物 ═══════════ */

    /// pipeline 5：墓地收集。
    pub(super) fn collect_grave(&mut self, mine: bool, ev: &ZoneEv<'_>) {
        let from_play_type = if ev.from == "PLAY" {
            self.zone_card_type(ev)
        } else {
            None
        };
        let kind = if matches!(from_play_type.as_deref(), Some("MINION") | Some("WEAPON")) {
            Some(GraveKind::Died)
        } else if ev.from == "HAND" && !ev.being_played {
            Some(GraveKind::Discarded)
        } else if ev.from == "DECK" {
            self.cs
                .history
                .deck_removed_to_setaside
                .swap_remove(&ev.entity_id);
            let silent = ev
                .block_ctx
                .draw_source_card_id
                .as_deref()
                .or(ev.creator_card_id)
                .is_some_and(|src| self.rules.is_silent_deck_removal(src))
                || (!ev.card_id.is_empty() && self.rules.is_silent_deck_removal(ev.card_id));
            (!silent).then_some(GraveKind::Milled)
        } else if ev.from == "SETASIDE"
            && self
                .cs
                .history
                .deck_removed_to_setaside
                .swap_remove(&ev.entity_id)
        {
            Some(GraveKind::Milled)
        } else {
            None
        };
        let Some(kind) = kind else { return };
        if kind == GraveKind::Discarded && !ev.card_id.is_empty() {
            let affected_by = ev
                .block_ctx
                .last_affected_by
                .or_else(|| self.cs.last_affected_by.get(&ev.entity_id).copied());
            self.cs
                .discarded_entities
                .push((ev.entity_id, ev.card_id.to_owned(), affected_by));
        }
        let turn = self.cs.game.turn;
        let key = grave_key(ev.card_id, kind);
        let death = if kind == GraveKind::Died {
            self.cs.history.death_seq += 1;
            Some(crate::tracker::model::GraveDeath {
                entity_id: ev.entity_id,
                turn,
                seq: self.cs.history.death_seq,
            })
        } else {
            None
        };
        // 本回合进墓地的登记：回溯回滚时据此撤销
        let minion_died = from_play_type.as_deref() == Some("MINION");
        self.cs.turn_graved.insert(
            ev.entity_id,
            TurnGraved {
                mine,
                key: key.clone(),
                death_seq: death.as_ref().map(|death| death.seq),
                minion_died,
            },
        );
        let map = if mine {
            &mut self.cs.history.grave.mine
        } else {
            &mut self.cs.history.grave.opp
        };
        match map.get_mut(&key) {
            Some(cur) => {
                cur.count += 1;
                cur.deaths.extend(death);
            }
            None => {
                map.insert(
                    key,
                    GraveEntry {
                        card_id: ev.card_id.to_owned(),
                        count: 1,
                        kind,
                        deaths: death.into_iter().collect(),
                    },
                );
            }
        }
    }

    /// 实体进墓地时记下它的卡号（`SessionHistory::grave_entity_cards`）。
    /// 饥饿古树 / 霜之哀伤附魔的 `TAG_SCRIPT_DATA_NUM_1` 要反查的随从都在墓地；只记这条区移动带的卡号，
    /// 不按同名猜。重连全量重放的 `CREATED → GRAVEYARD` 也走这里，账随之重建。
    pub(super) fn note_grave_entity_card(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode {
            return;
        }
        crate::tracker::session::bounded_insert(
            &mut self.cs.grave_entity_cards,
            ev.entity_id,
            ev.card_id.to_owned(),
        );
    }

    pub(super) fn play_effect_kind(&self, card_id: &str) -> Option<EffectKind> {
        if !self.bg.bg_mode {
            if let Some(rule) = self.rules.player_effect_of(card_id) {
                return Some(match rule.mode {
                    crate::rules::deck_affect::PlayerEffectMode::Permanent => EffectKind::Permanent,
                    crate::rules::deck_affect::PlayerEffectMode::SpellSchools
                    | crate::rules::deck_affect::PlayerEffectMode::Conditional => {
                        EffectKind::Conditional
                    }
                    crate::rules::deck_affect::PlayerEffectMode::Temporary => EffectKind::Temporary,
                });
            }
        }
        match self.card_type_exact(card_id).as_deref() {
            Some("WEAPON") => Some(EffectKind::Weapon),
            Some("LOCATION") => Some(EffectKind::Location),
            // 拉吉的被动英雄技能（`deckAffect.json` 的 `passiveHeroPowers`）
            Some("HERO_POWER") if self.rules.passive_hero_power(card_id) => {
                Some(EffectKind::Permanent)
            }
            _ => None,
        }
    }

    /// pipeline 6：武器 / 任务 / 地标 / 已识别的玩家附魔。
    pub(super) fn track_effects_zone(&mut self, ev: &ZoneEv<'_>) {
        self.note_uldir_play(ev);
        if !ev.synthesized_snapshot {
            self.cs.effect_damage_unlisted.shift_remove(&ev.entity_id);
        }
        // 离场：武器 / 地标离开 PLAY
        if ev.from == "PLAY" && ev.to != "PLAY" {
            if self
                .cs
                .effects
                .get(&ev.entity_id)
                .is_some_and(|effect| effect.uldir_runes.is_some())
            {
                self.cs.pending_uldir_plays.retain_mut(|play| {
                    play.targets.retain(|&target| target != ev.entity_id);
                    !play.targets.is_empty()
                });
            }
            let removed_ctrl = self.cs.effects.get(&ev.entity_id).map(|e| e.controller);
            let kind = self.cs.effects.get(&ev.entity_id).map(|e| e.kind);
            if kind.is_some_and(|kind| !matches!(kind, EffectKind::Quest | EffectKind::Objective)) {
                self.cs.effects.shift_remove(&ev.entity_id);
                self.cs
                    .script_data_invalid
                    .retain(|(eid, _)| *eid != ev.entity_id);
            }
            self.cs.hodir_enchants.shift_remove(&ev.entity_id);
            self.cs.spawn_time_count.shift_remove(&ev.entity_id);
            if let Some(ctrl) = removed_ctrl {
                let has_anach = self.cs.effects.values().any(|e| {
                    e.controller == ctrl
                        && self.rules.counter_table_contains(
                            crate::tracker::rules_api::CounterTable::AnachronosEnchantmentIds,
                            &e.card_id,
                        )
                });
                if !has_anach {
                    self.cs
                        .anachronos_banished
                        .retain(|b| b.effect_controller != ctrl);
                }
                let has_runi = self.cs.effects.values().any(|e| {
                    e.controller == ctrl
                        && self.rules.counter_table_contains(
                            crate::tracker::rules_api::CounterTable::RuniGuardianEnchantmentIds,
                            &e.card_id,
                        )
                });
                if !has_runi {
                    self.cs.runi_stored_cards.shift_remove(&ctrl);
                }
            }
        }
        if ev.to != "PLAY" {
            self.cs.protoss_temp_discounts.shift_remove(&ev.entity_id);
        }
        // 离场：任务 / 持续法术离开 SECRET
        if ev.from == "SECRET"
            && ev.to != "SECRET"
            && self
                .cs
                .effects
                .get(&ev.entity_id)
                .is_some_and(|e| matches!(e.kind, EffectKind::Quest | EffectKind::Objective))
        {
            self.cs.effects.shift_remove(&ev.entity_id);
            self.cs.quest_tag_cache.shift_remove(&ev.entity_id);
            self.cs
                .script_data_invalid
                .retain(|(eid, _)| *eid != ev.entity_id);
        }
        if ev.card_id.is_empty() {
            return;
        }
        // 入场：按附魔实体确认玩家效果；打出来源卡本身并不代表条件已满足。
        if ev.to == "PLAY" {
            self.note_protoss_discount(
                ev.entity_id,
                ev.card_id,
                ev.controller,
                ev.creator_card_id,
                ev.creator_dbf_id,
            );
            if !self.bg.bg_mode
                && ev.from != "PLAY"
                && !ev.setup_phase
                && !self.rewinding(ev)
                && ev.controller > 0
            {
                if self.rules.counter_table_contains(
                    crate::tracker::rules_api::CounterTable::HodirEnchantmentIds,
                    ev.card_id,
                ) {
                    self.cs
                        .hodir_enchants
                        .entry(ev.entity_id)
                        .or_insert((ev.controller, 3));
                }
                if !ev.synthesized_snapshot
                    && self.rules.counter_table_contains(
                        crate::tracker::rules_api::CounterTable::BonelordEnchantmentIds,
                        ev.card_id,
                    )
                {
                    self.cs
                        .history
                        .bonelord_trigger_turn
                        .entry(ev.controller)
                        .or_insert(self.cs.game.turn);
                }
            }
            if let Some(kind) = self.play_effect_kind(ev.card_id) {
                if kind == EffectKind::Location
                    && ev.card_id == crate::card_id::AMIRDRASSIL
                    && is_play_move(ev)
                    && ev.block_ctx.first_play_zone_seq.is_some()
                    && !ev.synthesized_snapshot
                    && !ev.identity_changed
                    && !self.bg.bg_mode
                    && !self.rewinding(ev)
                    && !self.cs.script_data_invalid.contains(&(ev.entity_id, 1))
                {
                    self.cs.script_data_num1.entry(ev.entity_id).or_insert(1);
                }
                let uldir_runes = (kind == EffectKind::Location
                    && !self.bg.bg_mode
                    && strip_set_prefix(ev.card_id) == crate::card_id::ULDIR_QUARANTINE)
                    .then(|| self.uldir_runes_on_entry(ev));
                if !self.bg.bg_mode
                    && ev.from != "PLAY"
                    && !ev.setup_phase
                    && !ev.synthesized_snapshot
                    && !self.rewinding(ev)
                    && ev.controller > 0
                    && kind == EffectKind::Weapon
                {
                    if ev.controller == self.cs.my_player_id {
                        self.cs.history.weapons_equipped.mine += 1;
                        *self
                            .cs
                            .history
                            .weapon_cards
                            .mine
                            .entry(ev.card_id.to_owned())
                            .or_insert(0) += 1;
                    } else {
                        self.cs.history.weapons_equipped.opp += 1;
                        *self
                            .cs
                            .history
                            .weapon_cards
                            .opp
                            .entry(ev.card_id.to_owned())
                            .or_insert(0) += 1;
                    }
                }
                self.cs.effects.insert(
                    ev.entity_id,
                    EffectEntry {
                        entity_id: ev.entity_id,
                        card_id: ev.card_id.to_owned(),
                        controller: ev.controller,
                        kind,
                        cooldown: (kind == EffectKind::Location && !ev.synthesized_snapshot)
                            .then_some(0),
                        entered_turn: (!ev.synthesized_snapshot).then_some(self.cs.game.turn),
                        uldir_runes,
                        ..EffectEntry::default()
                    },
                );
            }
            // 值为 0 的 DAMAGE 不打印：快照重新定义的武器 / 地标没给 DAMAGE，已消耗的耐久是未知
            if ev.synthesized_snapshot
                && self
                    .cs
                    .effects
                    .get(&ev.entity_id)
                    .is_some_and(|e| matches!(e.kind, EffectKind::Weapon | EffectKind::Location))
            {
                self.cs.effect_damage_unlisted.insert(ev.entity_id);
            }
        }
        // 入场：已知身份的任务 / 持续法术进入 SECRET。
        if ev.to == "SECRET" {
            self.remember_secret_effect(ev.entity_id, Some(ev.card_id), ev.controller);
        }
    }

    fn uldir_runes_on_entry(&self, ev: &ZoneEv<'_>) -> UldirRuneProgress {
        if ev.synthesized_snapshot || self.rewinding(ev) {
            return UldirRuneProgress::default();
        }
        if let Some(progress) = self
            .cs
            .effects
            .get(&ev.entity_id)
            .filter(|effect| {
                ev.from == "PLAY"
                    && !ev.identity_changed
                    && effect.card_id == ev.card_id
                    && effect.controller == ev.controller
            })
            .and_then(|effect| effect.uldir_runes)
        {
            return progress;
        }
        UldirRuneProgress {
            known_since_entry: is_play_move(ev) && !ev.setup_phase && !ev.identity_changed,
            entered_in_block: ev.block_ctx.block_seq,
            ..UldirRuneProgress::default()
        }
    }

    // 仅对本次出牌开始前就已在场的地标累计符文。
    fn note_uldir_play(&mut self, ev: &ZoneEv<'_>) {
        let actor = ev.from_controller.unwrap_or(ev.controller);
        if actor <= 0
            || !is_play_move(ev)
            || ev.setup_phase
            || ev.synthesized_snapshot
            || self.rewinding(ev)
            || self.bg.bg_mode
            || (ev.card_id.is_empty() && (ev.to == "SECRET" || ev.block_ctx.entering_secret))
        {
            return;
        }
        // 解析器可能将手牌离场扣留到 `BLOCK_END`；本次 `PLAY` 期间才入场的地标并未见证这张牌被打出。
        let play_block = ev.block_ctx.first_play_zone_seq.map(|seq| seq.get());
        let targets: Vec<i64> = self
            .cs
            .effects
            .values()
            .filter(|effect| {
                effect.controller == actor
                    && effect.entity_id != ev.entity_id
                    && effect.uldir_runes.is_some_and(|progress| {
                        progress
                            .entered_in_block
                            .zip(play_block)
                            .is_none_or(|(entry, played)| entry < played)
                    })
            })
            .map(|effect| effect.entity_id)
            .collect();
        if targets.is_empty() {
            return;
        }
        let runes = self
            .cards
            .get_by_alias(ev.card_id)
            .map(|card| card.rune_cost.unwrap_or_default());
        match ev.block_ctx.play_target.resolution() {
            PlayResolution::Sealed {
                countered: true, ..
            } => {}
            PlayResolution::Sealed {
                countered: false, ..
            } => self.apply_uldir_play(&targets, actor, runes),
            PlayResolution::Pending => {
                self.cs.pending_uldir_plays.push(PendingUldirPlay {
                    actor,
                    targets,
                    runes,
                    turn: self.cs.game.turn,
                    observation: ev.block_ctx.play_target.clone(),
                });
            }
            PlayResolution::Abandoned => self.apply_uldir_play(&targets, actor, None),
        }
    }

    pub(super) fn settle_uldir_plays(&mut self) {
        for play in std::mem::take(&mut self.cs.pending_uldir_plays) {
            match play.observation.resolution() {
                PlayResolution::Sealed {
                    countered: true, ..
                } => {}
                PlayResolution::Sealed {
                    countered: false, ..
                } => self.apply_uldir_play(&play.targets, play.actor, play.runes),
                PlayResolution::Pending if play.turn == self.cs.game.turn => {
                    self.cs.pending_uldir_plays.push(play);
                }
                PlayResolution::Pending | PlayResolution::Abandoned => {
                    self.apply_uldir_play(&play.targets, play.actor, None);
                }
            }
        }
    }

    fn apply_uldir_play(&mut self, targets: &[i64], actor: i64, runes: Option<RuneCost>) {
        for &entity_id in targets {
            if let Some(progress) = self
                .cs
                .effects
                .get_mut(&entity_id)
                .filter(|effect| effect.controller == actor)
                .and_then(|effect| effect.uldir_runes.as_mut())
            {
                progress.observe_play(runes);
            }
        }
    }

    /* ═══════════ 计数 / 记账小工具 ═══════════ */

    /// 记录召唤观测。
    pub(super) fn note_summoned(&mut self, controller: i64, card_id: &str) {
        if controller == 0 {
            return;
        }
        let mine = controller == self.cs.my_player_id;
        if self.rules.counter_table_contains(
            crate::tracker::rules_api::CounterTable::WatchPostCards,
            card_id,
        ) {
            if mine {
                self.cs.history.watch_posts_summoned.mine += 1;
                *self
                    .cs
                    .history
                    .watch_post_cards
                    .mine
                    .entry(card_id.to_owned())
                    .or_insert(0) += 1;
            } else {
                self.cs.history.watch_posts_summoned.opp += 1;
                *self
                    .cs
                    .history
                    .watch_post_cards
                    .opp
                    .entry(card_id.to_owned())
                    .or_insert(0) += 1;
            }
        }
        let card = self.cards.get_by_alias(card_id);
        if card.is_some_and(|c| c.has_race("DRAGON")) {
            if mine {
                self.cs.history.dragons_summoned.mine += 1;
                *self
                    .cs
                    .history
                    .dragons_summoned_cards
                    .mine
                    .entry(card_id.to_owned())
                    .or_insert(0) += 1;
            } else {
                self.cs.history.dragons_summoned.opp += 1;
                *self
                    .cs
                    .history
                    .dragons_summoned_cards
                    .opp
                    .entry(card_id.to_owned())
                    .or_insert(0) += 1;
            }
        }
        if card.is_some_and(|c| c.has_race("PIRATE")) {
            if mine {
                self.cs.history.pirates_summoned.mine += 1;
                *self
                    .cs
                    .history
                    .pirates_summoned_cards
                    .mine
                    .entry(card_id.to_owned())
                    .or_insert(0) += 1;
            } else {
                self.cs.history.pirates_summoned.opp += 1;
                *self
                    .cs
                    .history
                    .pirates_summoned_cards
                    .opp
                    .entry(card_id.to_owned())
                    .or_insert(0) += 1;
            }
        }
        if card.is_some_and(|c| c.has_race("BEAST")) {
            if mine {
                self.cs.history.beasts_summoned.mine += 1;
                *self
                    .cs
                    .history
                    .beasts_summoned_cards
                    .mine
                    .entry(card_id.to_owned())
                    .or_insert(0) += 1;
            } else {
                self.cs.history.beasts_summoned.opp += 1;
                *self
                    .cs
                    .history
                    .beasts_summoned_cards
                    .opp
                    .entry(card_id.to_owned())
                    .or_insert(0) += 1;
            }
        }
        if card.is_some_and(|c| c.has_race("TOTEM")) {
            if mine {
                self.cs.history.totems_summoned.mine += 1;
                *self
                    .cs
                    .history
                    .totem_cards
                    .mine
                    .entry(card_id.to_owned())
                    .or_insert(0) += 1;
            } else {
                self.cs.history.totems_summoned.opp += 1;
                *self
                    .cs
                    .history
                    .totem_cards
                    .opp
                    .entry(card_id.to_owned())
                    .or_insert(0) += 1;
            }
        }
        let base = strip_set_prefix(card_id);
        if self.rules.counter_table_contains(
            crate::tracker::rules_api::CounterTable::TreantTokenIds,
            base,
        ) && card.is_none_or(crate::tracker::counter_preview::is_valid_treant_card)
        {
            if mine {
                self.cs.history.treants.mine += 1;
                *self
                    .cs
                    .history
                    .treant_cards
                    .mine
                    .entry(card_id.to_owned())
                    .or_insert(0) += 1;
            } else {
                self.cs.history.treants.opp += 1;
                *self
                    .cs
                    .history
                    .treant_cards
                    .opp
                    .entry(card_id.to_owned())
                    .or_insert(0) += 1;
            }
        }
        if self.rules.counter_table_contains(
            crate::tracker::rules_api::CounterTable::EarthenGolemIds,
            base,
        ) {
            if mine {
                self.cs.history.earthen_golems.mine += 1;
            } else {
                self.cs.history.earthen_golems.opp += 1;
            }
        }
    }

    /// 记录我方手牌创建者。
    pub(super) fn note_my_hand_creator(
        &mut self,
        entity_id: i64,
        creator_card_id: Option<&str>,
        creator_dbf_id: Option<i64>,
    ) {
        if self.cs.history.my_hand_creator.contains_key(&entity_id) {
            return;
        }
        let cc = creator_card_id
            .map(str::to_string)
            .or_else(|| creator_dbf_id.and_then(|d| self.card_id_of_dbf(d)));
        if let Some(cc) = cc {
            self.cs.history.my_hand_creator.insert(entity_id, cc);
        }
    }

    /// 我方牌库实体的创建者（Rust 新增）：同 [`Self::note_my_hand_creator`]，
    /// 首次写入为准；`controller` 不是我方（进的是对手牌库）或战棋局时什么都不做。
    pub(super) fn note_my_deck_creator(
        &mut self,
        entity_id: i64,
        controller: i64,
        creator_card_id: Option<&str>,
        creator_dbf_id: Option<i64>,
    ) {
        if self.bg.bg_mode
            || controller != self.cs.my_player_id
            || self.cs.my_deck_creator.contains_key(&entity_id)
        {
            return;
        }
        let cc = creator_card_id
            .filter(|c| !c.is_empty())
            .map(str::to_string)
            .or_else(|| creator_dbf_id.and_then(|d| self.card_id_of_dbf(d)));
        if let Some(cc) = cc {
            self.cs.my_deck_creator.insert(entity_id, cc);
        }
    }

    /// 将出牌记入有界对局时间线。
    pub(super) fn note_match_play(
        &mut self,
        side: MatchSide,
        ev: &ZoneEv<'_>,
        cast: bool,
        target: PlayTargetObservation,
    ) {
        if self.bg.bg_mode {
            return;
        }
        let card_id = ev.card_id;
        let name = self
            .cards
            .get(card_id)
            .map_or_else(|| card_id.to_string(), |c| c.name.clone());
        let play = MatchTimelinePlay {
            turn: self.cs.game.turn.max(1),
            side,
            card_id: card_id.to_string(),
            name,
        };
        self.cs.history.play_timeline_truncated |=
            self.cs
                .play_timeline
                .record(play, cast, target, MAX_PLAY_TIMELINE);
    }

    /* ═══════════ 卡组条目增减 ═══════════ */

    /// 查询我方卡组中的 dbfId。
    pub(in crate::tracker) fn dbf_of(&mut self, card_id: &str) -> Option<i64> {
        self.deck.dbf_of(&*self.cards, card_id)
    }

    /// 查询对手卡组中的 dbfId；未导入对手卡组时为 None。
    pub(in crate::tracker) fn opp_dbf_of(&mut self, card_id: &str) -> Option<i64> {
        if !self.cs.history.opp_deck_imported {
            return None;
        }
        self.cs.history.opp_deck.dbf_of(&*self.cards, card_id)
    }

    /// 更新收藏品质。
    pub(super) fn learn_premium(&mut self, card_id: &str, premium: i64) {
        let Some(e) = self.deck.entry_of_mut(&*self.cards, card_id) else {
            return;
        };
        if e.premium.unwrap_or(0) < premium {
            e.premium = Some(premium);
        }
        let dbf_id = e.dbf_id;
        self.quality.set(dbf_id, premium);
    }

    /// 生成与发现收藏池的赛制档。
    ///
    /// 与奥秘池共用 `Tracker::card_pool_format`，按本局生成牌的分支选择。
    /// 经典格式只取经典池。收藏来源的生成池通过当季竞技场名单选格式。
    /// 集成测试直接核对格式判定，因此保留公开入口。
    #[must_use]
    pub fn constructed_format(&self) -> CardPoolFormat {
        self.card_pool_format(true)
    }

    /* ═══════════ Oracle 持有期 ═══════════ */

    /* ═══════════ 手牌附魔状态迁移 ═══════════ */

    /// 将附魔关联到手牌实体。
    pub(super) fn apply_hand_attach(
        &mut self,
        ench_id: i64,
        parent_id: i64,
        card_id: Option<String>,
        parent_in_opp_hand: bool,
    ) {
        if self
            .cs
            .generated_hand_cost_enchants
            .get(&ench_id)
            .is_some_and(|(target, _)| *target != parent_id)
        {
            self.cs.generated_hand_cost_enchants.shift_remove(&ench_id);
        }
        if self
            .cs
            .stitched_spells
            .get(&ench_id)
            .is_some_and(|(host, _)| *host != parent_id || card_id.as_deref() != Some("TOY_822e"))
        {
            self.cs.stitched_spells.swap_remove(&ench_id);
        }
        if parent_id > 0 && card_id.as_deref() == Some(crate::card_id::SADDLE_UP_ENCHANTMENT) {
            self.cs.saddle_up_hosts.insert(ench_id, parent_id);
        } else {
            self.cs.saddle_up_hosts.swap_remove(&ench_id);
        }
        let prev = self.cs.ench_parent.get(&ench_id).copied();
        if let Some(prev) = prev {
            if prev != parent_id {
                if let Some(m) = self.cs.history.opp_hand_buffs.get_mut(&prev) {
                    m.shift_remove(&ench_id);
                }
            }
        }
        if parent_id <= 0 {
            self.cs.ench_parent.shift_remove(&ench_id);
            self.cs.ench_cards.shift_remove(&ench_id);
            if let Some(prev) = prev {
                if let Some(m) = self.cs.history.opp_hand_buffs.get_mut(&prev) {
                    m.shift_remove(&ench_id);
                }
            }
            return;
        }
        self.cs.ench_parent.insert(ench_id, parent_id);
        match &card_id {
            Some(cid) => {
                self.cs.ench_cards.insert(ench_id, cid.clone());
            }
            None => {
                self.cs.ench_cards.shift_remove(&ench_id);
                if let Some(buffs) = self.cs.history.opp_hand_buffs.get_mut(&parent_id) {
                    buffs.shift_remove(&ench_id);
                }
            }
        }
        // 父卡尚未进手时只记附魔关系
        let Some(cid) = card_id else { return };
        if !parent_in_opp_hand {
            return;
        }
        self.cs
            .history
            .opp_hand_buffs
            .entry(parent_id)
            .or_default()
            .insert(ench_id, cid);
    }

    /// 将已观测的附魔接回手牌实体。
    pub(super) fn adopt_hand_buffs(&mut self, parent_id: i64) {
        let pairs: Vec<(i64, String)> = self
            .cs
            .ench_parent
            .iter()
            .filter(|(_, p)| **p == parent_id)
            .filter_map(|(ench_id, _)| {
                self.cs
                    .ench_cards
                    .get(ench_id)
                    .filter(|c| !c.is_empty())
                    .map(|c| (*ench_id, c.clone()))
            })
            .collect();
        if pairs.is_empty() {
            return;
        }
        let slot = self.cs.history.opp_hand_buffs.entry(parent_id).or_default();
        for (ench_id, card_id) in pairs {
            slot.insert(ench_id, card_id);
        }
    }

    /// 移除附魔关联。
    pub(super) fn detach_enchant(&mut self, ench_id: i64) {
        self.cs.saddle_up_hosts.swap_remove(&ench_id);
        self.cs.generated_hand_cost_enchants.shift_remove(&ench_id);
        self.cs.protoss_temp_discounts.shift_remove(&ench_id);
        let parent = self.cs.ench_parent.shift_remove(&ench_id);
        self.cs.ench_cards.shift_remove(&ench_id);
        if let Some(parent) = parent {
            if let Some(m) = self.cs.history.opp_hand_buffs.get_mut(&parent) {
                m.shift_remove(&ench_id);
            }
        }
    }

    /// 清空指定手牌实体的附魔记录。
    pub(super) fn clear_hand_buffs(&mut self, parent_id: i64) {
        self.cs.history.opp_hand_buffs.shift_remove(&parent_id);
        self.cs
            .history
            .opp_hand_buff_sources
            .shift_remove(&parent_id);
    }

    /* ═══════════ 本回合窗口量（亚基巨怪 / 狡诈的郊狼） ═══════════ */

    /// 亚基巨怪（`BE_721`）：本回合打出的连击牌按打出方记一张。口径同 `cards_played_this_turn.mine`——
    /// 从手牌经 PLAY 块打出，被反制的也算（Firestone 用打出记录）；连击看卡库 `COMBO`。卡库查不到的牌、补充事实未知
    ///（`MechanicFacts::Unknown`）且卡面没写连击的牌可能另带连击，不能当「不是连击」给确定值：记进
    /// `combo_unknown_this_turn`，这一侧本回合的数整个不出（口径同本局的 `count_played_combo`）。
    /// 回溯重放的同一张不是第二次打出：要在 `note_my_play` / `note_opp_play` 把它登进 `turn_played`
    /// 之前判，所以在区移动流水线之前调用。
    pub(super) fn note_combo_play_this_turn(&mut self, ev: &ZoneEv<'_>) {
        let player = ev.from_controller.unwrap_or(ev.controller);
        if self.bg.bg_mode
            || player <= 0
            || !is_play_move(ev)
            || ev.card_id.is_empty()
            || ev.setup_phase
            || ev.during_mulligan
            || (self.cs.turn_played.contains(&ev.entity_id) && self.rewinding(ev))
        {
            return;
        }
        let card = self.cards.get_by_alias(ev.card_id);
        if !card_has_mechanic(card, "COMBO") {
            let unknown = card.is_none_or(|c| {
                self.cards.mechanic_facts(&c.id) == crate::cards_db::MechanicFacts::Unknown
            });
            if unknown {
                self.cs.combo_unknown_this_turn.insert(player);
            }
            return;
        }
        let n = self.cs.combo_this_turn.entry(player).or_insert(0);
        *n = n.saturating_add(1);
    }

    /// Count an observed two-mana payment once; an ordinary countered card still counts.
    /// A payer cancellation before publication is carried by the parser on the delayed zone.
    pub(super) fn note_two_mana_play(&mut self, ev: &ZoneEv<'_>) {
        self.note_one_mana_play(ev);
        if self.bg.bg_mode || ev.block_ctx.play_payment != Some(2) || ev.from == "PLAY" {
            return;
        }
        let player = ev.from_controller.unwrap_or(ev.controller);
        let (Some(seq), Some(payer)) = (
            ev.block_ctx
                .first_play_zone_seq
                .map(std::num::NonZeroI64::get),
            ev.block_ctx
                .play_payer_entity
                .map(std::num::NonZeroI64::get),
        ) else {
            return;
        };
        if player <= 0 || !self.cs.two_mana_blocks.insert((seq, ev.entity_id)) {
            return;
        }
        let Some(order) = ev
            .block_ctx
            .play_payment_order
            .map(std::num::NonZeroU64::get)
        else {
            return;
        };
        let latest = self
            .cs
            .two_mana_payment_order
            .get(&player)
            .is_none_or(|old| order >= *old);
        if latest {
            self.cs.two_mana_payment_order.insert(player, order);
        }
        if ev.block_ctx.play_payer_cancelled {
            if latest {
                self.cs.two_mana_payers.shift_remove(&player);
                self.cs.two_mana_last_card.shift_remove(&player);
            }
            return;
        }
        if latest {
            self.cs.two_mana_payers.insert(player, (payer, order));
            if ev.card_id.is_empty() {
                self.cs.two_mana_last_card.shift_remove(&player);
            } else {
                self.cs
                    .two_mana_last_card
                    .insert(player, ev.card_id.to_owned());
            }
        }
        let is_me = player == self.cs.my_player_id;
        let n = if is_me {
            &mut self.cs.history.two_mana.mine
        } else {
            &mut self.cs.history.two_mana.opp
        };
        *n = n.saturating_add(1);
        if !ev.card_id.is_empty() {
            let map = if is_me {
                &mut self.cs.history.two_mana_cards.mine
            } else {
                &mut self.cs.history.two_mana_cards.opp
            };
            *map.entry(ev.card_id.to_owned()).or_insert(0) += 1;
        }
    }

    /// Match the real payer entity across the 1-mana and 2-mana buckets independently.
    /// Pending cancellations only consume their own bucket without decrementing; published
    /// cancellations compare the unified monotonic payment order so at most one bucket rolls back.
    pub(super) fn note_mana_cancel(
        &mut self,
        ev: &TagEv<'_>,
        pending_one: bool,
        pending_two: bool,
    ) {
        if self.bg.bg_mode || ev.tag != "COUNTER" || ev.value <= 0 {
            return;
        }
        let clear_both = |cs: &mut super::super::session::ConstructedSession, payer_entity: i64| {
            if let Some(p) = cs
                .one_mana_payers
                .iter()
                .find_map(|(&player, (payer, _, _))| (*payer == payer_entity).then_some(player))
            {
                cs.one_mana_payers.shift_remove(&p);
            }
            if let Some(p) = cs
                .two_mana_payers
                .iter()
                .find_map(|(&player, &(payer, _))| (payer == payer_entity).then_some(player))
            {
                cs.two_mana_payers.shift_remove(&p);
                cs.two_mana_last_card.shift_remove(&p);
            }
        };
        if pending_one || pending_two {
            // The pending cancellation belongs to the latest payment on this payer; clear any
            // older published payer bindings without decrementing so repeated CANT_PLAY stays inert.
            clear_both(&mut self.cs, ev.entity_id);
            return;
        }
        let hit_one = self
            .cs
            .one_mana_payers
            .iter()
            .find_map(|(&player, (payer, order, cid))| {
                (*payer == ev.entity_id).then(|| (player, *order, cid.clone()))
            });
        let hit_two = self
            .cs
            .two_mana_payers
            .iter()
            .find_map(|(&player, &(payer, order))| {
                (payer == ev.entity_id).then_some((player, order))
            });
        match (hit_one, hit_two) {
            (Some((player, o1, cid)), Some((_, o2))) if o1 > o2 => {
                self.rollback_one_mana_cancel(player, cid);
                clear_both(&mut self.cs, ev.entity_id);
            }
            (Some(_), Some((player, _))) | (None, Some((player, _))) => {
                self.rollback_two_mana_cancel(player);
                clear_both(&mut self.cs, ev.entity_id);
            }
            (Some((player, _, cid)), None) => {
                self.rollback_one_mana_cancel(player, cid);
                clear_both(&mut self.cs, ev.entity_id);
            }
            (None, None) => {}
        }
    }

    fn rollback_two_mana_cancel(&mut self, player: i64) {
        self.cs.two_mana_payers.shift_remove(&player);
        let cid = self.cs.two_mana_last_card.shift_remove(&player);
        let is_me = player == self.cs.my_player_id;
        let n = if is_me {
            &mut self.cs.history.two_mana.mine
        } else {
            &mut self.cs.history.two_mana.opp
        };
        *n = n.saturating_sub(1).max(0);
        if let Some(cid) = cid {
            let map = if is_me {
                &mut self.cs.history.two_mana_cards.mine
            } else {
                &mut self.cs.history.two_mana_cards.opp
            };
            if let Some(c) = map.get_mut(&cid) {
                *c = c.saturating_sub(1).max(0);
                if *c == 0 {
                    map.shift_remove(&cid);
                }
            }
        }
    }

    fn rollback_one_mana_cancel(&mut self, player: i64, cid: String) {
        self.cs.one_mana_payers.shift_remove(&player);
        if player == self.cs.my_player_id {
            self.cs.history.one_mana.mine = self.cs.history.one_mana.mine.saturating_sub(1).max(0);
            if let Some(c) = self.cs.history.one_mana_cards.mine.get_mut(&cid) {
                *c = c.saturating_sub(1).max(0);
                if *c == 0 {
                    self.cs.history.one_mana_cards.mine.shift_remove(&cid);
                }
            }
        } else {
            self.cs.history.one_mana.opp = self.cs.history.one_mana.opp.saturating_sub(1).max(0);
            if let Some(c) = self.cs.history.one_mana_cards.opp.get_mut(&cid) {
                *c = c.saturating_sub(1).max(0);
                if *c == 0 {
                    self.cs.history.one_mana_cards.opp.shift_remove(&cid);
                }
            }
        }
    }

    /// 狡诈的郊狼（`TIME_047`）：英雄每受到一次伤害按英雄的控制者记一次。每条 `Meta=DAMAGE` 的受击者各算
    /// 一次（一次多目标各记各的），量含被护甲吸收的部分；0 伤害与非当前英雄解析器已滤掉，这里再守一道。
    pub(super) fn note_hero_hit_this_turn(&mut self, ev: DamageEv<'_>) {
        if self.bg.bg_mode || !ev.is_hero || ev.controller <= 0 || ev.amount <= 0 {
            return;
        }
        let n = self
            .cs
            .hero_hits_this_turn
            .entry(ev.controller)
            .or_insert(0);
        *n = n.saturating_add(1);
    }

    /// 干渴的流浪者（`WW_387`）：以恰好 1 费打出的卡牌张数及明细。
    fn note_one_mana_play(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode || ev.block_ctx.play_payment != Some(1) || ev.from == "PLAY" {
            return;
        }
        let player = ev.from_controller.unwrap_or(ev.controller);
        let (Some(seq), Some(payer)) = (
            ev.block_ctx
                .first_play_zone_seq
                .map(std::num::NonZeroI64::get),
            ev.block_ctx
                .play_payer_entity
                .map(std::num::NonZeroI64::get),
        ) else {
            return;
        };
        if player <= 0 || !self.cs.one_mana_blocks.insert((seq, ev.entity_id)) {
            return;
        }
        let Some(order) = ev
            .block_ctx
            .play_payment_order
            .map(std::num::NonZeroU64::get)
        else {
            return;
        };
        let latest = self
            .cs
            .one_mana_payment_order
            .get(&player)
            .is_none_or(|old| order >= *old);
        if latest {
            self.cs.one_mana_payment_order.insert(player, order);
        }
        if ev.block_ctx.play_payer_cancelled {
            if latest {
                self.cs.one_mana_payers.shift_remove(&player);
            }
            return;
        }
        if latest {
            self.cs
                .one_mana_payers
                .insert(player, (payer, order, ev.card_id.to_owned()));
        }
        if player == self.cs.my_player_id {
            self.cs.history.one_mana.mine = self.cs.history.one_mana.mine.saturating_add(1);
            if !ev.card_id.is_empty() {
                *self
                    .cs
                    .history
                    .one_mana_cards
                    .mine
                    .entry(ev.card_id.to_owned())
                    .or_insert(0) += 1;
            }
        } else {
            self.cs.history.one_mana.opp = self.cs.history.one_mana.opp.saturating_add(1);
            if !ev.card_id.is_empty() {
                *self
                    .cs
                    .history
                    .one_mana_cards
                    .opp
                    .entry(ev.card_id.to_owned())
                    .or_insert(0) += 1;
            }
        }
    }
}
