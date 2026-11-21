//! 区域变更事件、缓存字段补发与 `ZoneBlockCtx` 组装。

use super::*;

impl PowerLogParser {
    /// 构筑实体入场或在场换身份后，用缓存值初始化场上状态：先补发费用与站位，再按卡牌类型补发
    /// 随从攻 / 血 / 伤害（`skip` 为本块已发出的随从标签）或武器 / 地标的耐久与冷却（不看 `skip`），
    /// 最后补发关键词。手牌只转发攻击力与关键词，血量 / 伤害等在入场前 tracker 拿不到。
    pub(super) fn emit_cached_constructed_play_combat(&mut self, id: i64, skip: &[String]) {
        if self.is_bg() {
            return;
        }
        // Identity publication clears the old cost. Republish the actual cached tag
        // afterwards, including hand-to-board cost changes; printed cost is no substitute.
        self.emit_cached_cost(id);
        if let Some(value) = self.tag_of(id, "ZONE_POSITION").map(str::to_owned) {
            self.emit_entity_tag(id, "ZONE_POSITION", &value);
        }
        let card_type = self.tag_of(id, "CARDTYPE");
        let tags = constructed_play_tags(card_type);
        let effect = matches!(card_type, Some("WEAPON" | "LOCATION"));
        for tag in tags {
            if !effect && skip.iter().any(|s| s == tag) {
                continue;
            }
            if let Some(value) = self.tag_of(id, tag).map(str::to_owned) {
                if effect {
                    self.emit_entity_tag(id, tag, &value);
                } else {
                    self.emit_combat_tag(id, tag, &value);
                }
            }
        }
        self.emit_cached_keywords(id);
    }

    pub(super) fn emit_cached_keywords(&mut self, id: i64) {
        if self.is_bg() {
            return;
        }
        // Publish after zone/reveal. Silence first, then actual current grants, regardless
        // of definition tag order (a silenced entity can subsequently gain new keywords).
        for tag in ["SILENCED", "FROZEN", "VENOMOUS"]
            .into_iter()
            .chain(crate::markers::TARGETING_RESTRICTIONS)
            .chain(
                hm_contract::types::TRACKED_MECHANICS
                    .iter()
                    .map(|m| m.as_str()),
            )
        {
            if let Some(value) = self.tag_of(id, tag).map(str::to_owned) {
                self.emit_combat_tag(id, tag, &value);
            }
        }
    }

    pub(super) fn emit_cached_cost(&mut self, id: i64) {
        if let Some(value) = self.tag_of(id, "COST").map(str::to_owned) {
            self.emit_entity_tag(id, "COST", &value);
        }
    }

    pub(super) fn emit_cached_hand_state(&mut self, id: i64) {
        if self.tag_of(id, "ZONE") != Some("HAND") {
            return;
        }
        self.emit_cached_cost(id);
        if !self.is_bg() {
            if let Some(cost) = self.tag_of(id, "CARD_ALTERNATE_COST").and_then(strict_int) {
                self.forward_constructed_entity_tag(id, "CARD_ALTERNATE_COST", cost);
            }
            if let Some(value) = self.tag_of(id, "ATK").map(str::to_owned) {
                self.emit_combat_tag(id, "ATK", &value);
            }
            let temporary = crate::card_id::TEMPORARY_TAG;
            if let Some(value) = self
                .tag_of(id, temporary)
                .filter(|v| matches!(*v, "0" | "1"))
                .map(str::to_owned)
            {
                self.emit_named_entity_tag(id, temporary, &value);
            }
        }
        self.emit_cached_keywords(id);
    }

    pub(super) fn emit_zone_change(
        &mut self,
        id: i64,
        from: &str,
        to: &str,
        from_controller: Option<i64>,
        identity_changed: bool,
        synthesized_snapshot: bool,
    ) {
        let controller = self.tag_int(id, "CONTROLLER");
        self.observe_icebelt_zone(
            id,
            controller,
            from,
            to,
            synthesized_snapshot
                || identity_changed
                || from_controller.is_some_and(|c| c != 0 && c != controller),
        );
        if from != to || from_controller.is_some_and(|c| c > 0 && c != controller) {
            for frame in &mut self.play_stack {
                let frame_entity = frame.entity_id;
                if let Some(card) = frame.card_opt_mut() {
                    if card
                        .transmogrifier_target
                        .as_ref()
                        .is_some_and(|target| id == frame_entity || id == target.entity)
                    {
                        card.transmogrifier_target = None;
                    }
                }
            }
        }
        let fresh_hand_entry = to == "HAND"
            && matches!(from, "CREATED" | "SETASIDE")
            && !synthesized_snapshot
            && !identity_changed
            && !self.setup_phase
            && !self.is_bg()
            && from_controller.is_none_or(|old| old == 0 || old == controller);
        if !synthesized_snapshot
            && !identity_changed
            && from_controller.is_none_or(|old| old == 0 || old == controller)
        {
            if from == "CREATED" && to == "DECK" && id > 0 {
                // The opening entity may first show its face inside its own trigger.
                let beatrix = self.setup_phase
                    && controller > 0
                    && !self.synthesized_snapshot_active
                    && self.play_stack.last().is_some_and(|frame| {
                        frame.block_type == BlockType::Trigger
                            && self.card_id_str(frame.entity_id)
                                == crate::card_id::COMMANDER_BEATRIX
                            && self.controller_of(frame.entity_id) == controller
                    })
                    && !self.in_game_reset();
                if let Some(frame) = self
                    .play_stack
                    .last_mut()
                    .filter(|frame| frame.entity_id != id)
                {
                    let allowed = beatrix || frame.actor_controller == controller;
                    if beatrix {
                        frame
                            .card_mut()
                            .opening_deck_entries
                            .get_or_insert_with(Vec::new);
                    }
                    if let Some(entries) = frame
                        .card_opt_mut()
                        .and_then(|c| c.opening_deck_entries.as_mut())
                        .filter(|_| allowed)
                    {
                        if !entries.contains(&id) {
                            entries.push(id);
                        }
                    }
                }
            }
            self.observe_drawn_spell_shuffle(id, controller, from, to);
        }
        if from == "SECRET"
            && to == "SETASIDE"
            && !synthesized_snapshot
            && !identity_changed
            && from_controller.is_none_or(|old| old == controller)
            && self.tag_of(id, "SECRET") == Some("1")
        {
            let secret = self.card_id_of(id);
            if let Some(trigger) = self
                .orion_trigger(controller)
                .filter(|_| !secret.is_empty())
            {
                let seq = trigger.seq;
                if let Some(frame) = self.play_stack.last_mut().filter(|frame| frame.seq == seq) {
                    frame.card_mut().orion_replaced_secret = Some(secret);
                }
            }
        }
        let being_played = self
            .play_stack
            .iter()
            .any(|b| b.block_type == BlockType::Play && b.entity_id == id);
        let ZoneObservation {
            creator_card_id,
            creator_dbf_id,
            mut block_ctx,
        } = self
            .emit_observed
            .take()
            .unwrap_or_else(|| self.zone_observation(id));
        let fresh_hand_entry = fresh_hand_entry && !block_ctx.in_game_reset;
        if fresh_hand_entry && block_ctx.assembly_donor.is_none() {
            if let (Some(option), Some((source, owner))) =
                (block_ctx.assembly_option, block_ctx.hidden_hand_pool_source)
            {
                let pending = PendingAssembly {
                    target: id,
                    source,
                    controller: owner,
                };
                if self.assembly_option_compatible(option.get(), pending) {
                    if let Some(entity) = self.entity_mut(option.get()) {
                        entity.pending_assembly = Some(Box::new(pending));
                    }
                }
            }
        }
        if !synthesized_snapshot
            && !identity_changed
            && from_controller.is_none_or(|old| old == 0 || old == controller)
        {
            if fresh_hand_entry {
                self.note_noxious_bribe_hand_entry(id);
            }
            block_ctx.deck_cast_action = self.observe_deck_cast(id, controller, from, to);
            if from == "DECK"
                && to == "HAND"
                && !self.setup_phase
                && !block_ctx.in_game_reset
                && !self.is_bg()
                && block_ctx
                    .draw_source_card_id
                    .as_deref()
                    .is_none_or(|source| source == crate::card_id::DARK_GIFT_PROXY)
            {
                if let Some(source) =
                    self.dark_gift_deck_drawer(id, controller, block_ctx.block_source_entity)
                {
                    block_ctx.draw_source_card_id = Some(source.to_owned());
                }
            }
        } else if let Some(card) = self.play_stack.last_mut().and_then(PlayFrame::card_opt_mut) {
            card.deck_cast_entities.retain(|entity| *entity != id);
        }
        // 触发揭示 vs 被摧毁：离开 SECRET 区且处于该奥秘自己的 TRIGGER 块内才算触发
        // （照明弹 / 秘法吞噬者的摧毁走 POWER 块，不应作废其他奥秘的排除）
        let secret_triggered = from == "SECRET"
            && to != "SECRET"
            && self
                .play_stack
                .iter()
                .any(|b| b.block_type == BlockType::Trigger && b.entity_id == id);
        if let Some(seq) = block_ctx.first_play_zone_seq.map(NonZeroI64::get) {
            if let Some(frame) = self.play_stack.iter_mut().find(|b| b.seq == seq) {
                let card = frame.card();
                block_ctx.cheese_play_cost = card.cheese_play_cost;
                if !card.amalgam_targets.is_empty() {
                    block_ctx.amalgam_play_targets =
                        Some(card.amalgam_targets.clone().into_boxed_slice());
                }
                if !card.zephrys_tours.is_empty() {
                    block_ctx.zephrys_play_tours =
                        Some(card.zephrys_tours.clone().into_boxed_slice());
                }
                frame.payment_published = true;
                if let (Some(payer), Some(order)) = (
                    block_ctx.play_payer_entity.map(NonZeroI64::get),
                    block_ctx.play_payment_order.map(NonZeroU64::get),
                ) {
                    if from != "PLAY"
                        && block_ctx.play_payment == Some(2)
                        && self
                            .last_two_mana_payment
                            .get(&payer)
                            .is_none_or(|last| order >= last.0)
                    {
                        self.last_two_mana_payment
                            .insert(payer, (order, frame.seq, block_ctx.play_payer_cancelled));
                    }
                }
            }
        }
        let ev = PowerEvent::Zone {
            entity_id: id,
            card_id: self.card_id_of(id),
            controller,
            from: from.to_owned(),
            to: to.to_owned(),
            during_mulligan: self.mulligan_phase,
            being_played,
            setup_phase: self.setup_phase,
            premium: self.tag_of(id, "PREMIUM").map_or(0, int_or_zero),
            creator_card_id,
            creator_dbf_id,
            from_controller: from_controller.filter(|fc| *fc != 0 && *fc != controller),
            secret_triggered,
            dormant: self.tag_of(id, "DORMANT") == Some("1"),
            deathrattle: self.tag_of(id, "DEATHRATTLE") == Some("1"),
            reborn: self.tag_of(id, "REBORN") == Some("1"),
            card_type: self.tag_opt(id, "CARDTYPE"),
            identity_changed,
            synthesized_snapshot,
            secret_triggered_in_play: std::mem::take(&mut self.emit_secret_triggered_in_play),
            block_ctx: Box::new(block_ctx),
        };
        self.emit(ev);
        if !matches!(to, "" | "SETASIDE") {
            if let Some(copy) = self
                .pending_bribe_copies
                .shift_remove(&id)
                .filter(|_| fresh_hand_entry)
            {
                self.finish_linked_noxious_bribe_copy(id, copy);
            }
        }
        self.emit_counts();
        if to == "SECRET" {
            self.emit_secret_entry_tags(id);
        }
    }

    /// 亚煞极取实际资源增量，减费/血量代付/触发施放都不能用印刷 COST 估算。
    /// 主源：HDT CounterSystem/Counters/ManaSpentOnMinionsThisGameCounter.cs @ 555499e。
    pub(super) fn note_play_payment(&mut self, id: i64, value: i64, old: Option<&str>) {
        let player_id = self.player_id_of_entity(id);
        let spent = value.saturating_sub(old.map_or(0, int_or_zero));
        let known_baseline = match old {
            Some(raw) => strict_int(raw).is_some_and(|previous| previous >= 0),
            None => !self.synthesized_start && !self.resumed_from_snapshot,
        };
        let exhausted = self
            .play_stack
            .last()
            .is_some_and(|b| b.opening_mana.is_some())
            && self.observed_remaining_mana(player_id) == Some(0);
        let counted_card = !self.is_bg()
            && self
                .play_stack
                .last()
                .is_some_and(|b| self.tag_of(b.entity_id, "CARDTYPE") != Some("HERO_POWER"));
        if let Some(frame) = self.play_stack.last_mut().filter(|b| {
            b.block_type == BlockType::Play
                && b.actor_controller == player_id
                && player_id != 0
                && spent > 0
        }) {
            if !known_baseline {
                frame.opening_mana = None;
            }
            let total = frame.payment.map_or(0, |(_, _, n)| n).saturating_add(spent);
            frame.payment = Some((player_id, id, total));
            if counted_card && total == 2 && frame.payment_order.is_none() {
                self.two_mana_payment_order = self.two_mana_payment_order.saturating_add(1);
                let order = self.two_mana_payment_order;
                frame.payment_order = Some(order);
            }
            if exhausted && frame.opening_mana == Some(total) && frame.obs.mana_exhaustion.is_none()
            {
                let resolution = crate::events::PlayTargetObservation::pending(
                    crate::events::PlayTarget::Unknown,
                );
                frame.obs.mana_exhaustion = Some(resolution.clone());
                let block_seq = frame.seq;
                let secret_action = self.secret_action();
                self.emit(PowerEvent::ManaExhausted {
                    player_id,
                    block_seq,
                    resolution: Some(resolution),
                    secret_action,
                });
            }
        }
    }

    /// CREATOR 标签值为创建者实体 id，解析其 cardId；CREATOR_DBID 直接透传 dbfId。
    pub(super) fn zone_observation(&mut self, id: i64) -> ZoneObservation {
        let mut block_ctx = self.zone_block_ctx(id);
        block_ctx.secret_action = self.secret_action();
        let observed = ZoneObservation {
            creator_card_id: self.creator_card_id_of(id),
            creator_dbf_id: self.tag_of(id, "CREATOR_DBID").and_then(int_or_none),
            block_ctx,
        };
        if let Some(seq) = observed.block_ctx.first_play_zone_seq.map(NonZeroI64::get) {
            if let Some(frame) = self.play_stack.iter_mut().find(|b| b.seq == seq) {
                frame.first_zone_payment = Some(observed.block_ctx.play_payment);
            }
        }
        observed
    }

    pub(super) fn dark_gift_creator(
        &self,
        result: i64,
        raw_creator: i64,
    ) -> Option<crate::events::OriginCreator> {
        use crate::card_id::DARK_GIFT_PROXY;
        let shown = self.tag_int(result, "DISPLAYED_CREATOR");
        let proxy = if self.card_id_str(raw_creator) == DARK_GIFT_PROXY {
            raw_creator
        } else if raw_creator <= 0 && self.card_id_str(shown) == DARK_GIFT_PROXY {
            shown
        } else {
            return None;
        };
        self.dark_gift_parent(result, proxy)
    }

    pub(super) fn dark_gift_parent(
        &self,
        result: i64,
        proxy: i64,
    ) -> Option<crate::events::OriginCreator> {
        let parent = self.dark_gift_proxy_parent(proxy, self.controller_of(result))?;
        let shown = self.tag_int(result, "DISPLAYED_CREATOR");
        if result == proxy || result == parent || (shown > 0 && shown != proxy && shown != parent) {
            return None;
        }
        Some(self.origin_creator(parent))
    }

    pub(super) fn dark_gift_proxy_parent(&self, proxy: i64, controller: i64) -> Option<i64> {
        use crate::card_id::DARK_GIFT_PROXY;
        if controller <= 0
            || self.card_id_str(proxy) != DARK_GIFT_PROXY
            || self.controller_of(proxy) != controller
        {
            return None;
        }
        let shown_parent = self.tag_int(proxy, "DISPLAYED_CREATOR");
        let raw_parent = self.tag_int(proxy, "CREATOR");
        if shown_parent > 0 && raw_parent > 0 && shown_parent != raw_parent {
            return None;
        }
        let parent = shown_parent.max(raw_parent);
        if parent == proxy
            || self.controller_of(parent) != controller
            || matches!(self.card_id_str(parent), "" | DARK_GIFT_PROXY)
        {
            return None;
        }
        Some(parent)
    }

    /// Xavius draws a real deck entity after the offer proxies leave SETASIDE.
    /// Slots 1–3 are card DBF IDs. Slots 4–6 identify the original deck entities.
    pub(super) fn dark_gift_deck_drawer(
        &self,
        result: i64,
        controller: i64,
        effect: Option<i64>,
    ) -> Option<&str> {
        use crate::card_id::{strip_set_prefix, DARK_GIFT_PROXY, NIGHTMARE_LORD_XAVIUS};
        let effect_proxy = effect.filter(|id| self.card_id_str(*id) == DARK_GIFT_PROXY);
        let mut drawers = self.entities.iter().filter_map(|(&proxy, entity)| {
            if entity.card_id != DARK_GIFT_PROXY
                || effect_proxy.is_some_and(|id| id != proxy)
                || !matches!(self.tag_of(proxy, "ZONE"), Some("PLAY" | "SETASIDE"))
                || ![
                    "TAG_SCRIPT_DATA_NUM_4",
                    "TAG_SCRIPT_DATA_NUM_5",
                    "TAG_SCRIPT_DATA_NUM_6",
                ]
                .into_iter()
                .any(|tag| self.tag_int(proxy, tag) == result)
            {
                return None;
            }
            let parent = self.dark_gift_proxy_parent(proxy, controller)?;
            let card = self.card_id_str(parent);
            (parent != result && strip_set_prefix(card) == NIGHTMARE_LORD_XAVIUS).then_some(card)
        });
        let drawer = drawers.next()?;
        drawers.next().is_none().then_some(drawer)
    }

    pub(super) fn dark_gift_hand_play(
        &self,
        result: i64,
        source: i64,
        controller: i64,
        effect: &PlayFrame,
    ) -> Option<(crate::events::OriginCreator, NonZeroI64)> {
        if effect.block_type != BlockType::Power
            || effect.actor_controller != controller
            || self.tag_int(result, "DISPLAYED_CREATOR") != source
            || self.controller_of(result) != controller
        {
            return None;
        }
        let proxy = effect.entity_id;
        let parent = self.dark_gift_parent(result, proxy)?;
        let raw_creator = self.tag_int(result, "CREATOR");
        if parent.entity_id != source
            || (raw_creator > 0 && raw_creator != proxy && raw_creator != source)
        {
            return None;
        }
        let source_power = self.play_stack.iter().rev().find(|block| {
            block.seq < effect.seq
                && matches!(block.block_type, BlockType::Power | BlockType::Trigger)
        })?;
        let play = self
            .play_stack
            .iter()
            .rfind(|block| block.block_type == BlockType::Play)?;
        if source_power.block_type != BlockType::Power
            || source_power.entity_id != source
            || source_power.actor_controller != controller
            || play.entity_id != source
            || play.actor_controller != controller
            || play.seq >= source_power.seq
        {
            return None;
        }
        Some((parent, NonZeroI64::new(play.seq)?))
    }

    /// Remember only the minions marked for destruction by the spell itself.
    pub(super) fn direct_deck_effect_play(
        &self,
        source: i64,
        expected: &str,
    ) -> Option<NonZeroI64> {
        if self.is_bg() || self.card_id_str(source) != expected || self.in_game_reset() {
            return None;
        }
        let mut stack = self.play_stack.iter().rev();
        let effect = stack.next()?;
        let play = match effect.block_type {
            BlockType::Play => effect,
            BlockType::Power | BlockType::Trigger if effect.entity_id == source => stack.next()?,
            _ => return None,
        };
        (play.block_type == BlockType::Play
            && play.entity_id == source
            && play.actor_controller > 0
            && play.actor_controller == effect.actor_controller)
            .then(|| NonZeroI64::new(play.seq))
            .flatten()
    }

    pub(super) fn note_destroy_mark(&mut self, entity: i64) {
        if let Some(effect) = self
            .play_stack
            .last()
            .filter(|f| f.block_type == BlockType::Power)
        {
            let source = self.card_id_str(effect.entity_id);
            if let Some(play_seq) = matches!(source, "CAP_403" | crate::card_id::CHRONO_LORD_EPOCH)
                .then(|| self.direct_deck_effect_play(effect.entity_id, source))
                .flatten()
            {
                let owner = self.controller_of(entity);
                let id = self.card_id_str(entity);
                if owner > 0
                    && (source == crate::card_id::CHRONO_LORD_EPOCH
                        || owner != effect.actor_controller)
                    && !id.is_empty()
                    && self.tag_of(entity, "ZONE") == Some("PLAY")
                    && self.tag_of(entity, "CARDTYPE") == Some("MINION")
                {
                    self.emit(PowerEvent::EnemyDeckEffectResult {
                        source_card_id: source.into(),
                        controller: effect.actor_controller,
                        source_entity_id: effect.entity_id,
                        play_seq,
                        entity_id: entity,
                        card_id: id.to_owned(),
                        moved_to_top: false,
                    });
                }
                return;
            }
        }
        let Some(frame) = self.play_stack.last().filter(|frame| {
            frame.block_type == BlockType::Power
                && frame.actor_controller > 0
                && self.card_id_str(frame.entity_id) == crate::card_id::SLIME_EM
        }) else {
            return;
        };
        if self.is_bg()
            || self.in_game_reset()
            || frame.card().slimed.iter().any(|(id, _, _)| *id == entity)
            || self.tag_of(entity, "ZONE") != Some("PLAY")
            || self.tag_of(entity, "CARDTYPE") != Some("MINION")
        {
            return;
        }
        let controller = self.controller_of(entity);
        let card = self.card_id_of(entity);
        if controller > 0 && !card.is_empty() {
            if let Some(frame) = self.play_stack.last_mut() {
                frame.card_mut().slimed.push((entity, controller, card));
            }
        }
    }

    pub(super) fn ectoplasm_birth(
        &self,
        entity: i64,
    ) -> Option<Box<crate::events::EctoplasmBirth>> {
        if self.tag_of(entity, "ZONE") != Some("HAND") || self.is_bg() {
            return None;
        }
        let source = self.tag_int(entity, "DISPLAYED_CREATOR");
        let controller = self.controller_of(entity);
        let creator = self.tag_int(entity, "CREATOR");
        let card = self.card_id_str(entity);
        let frame = self.play_stack.last()?;
        if source <= 0
            || controller <= 0
            || source != frame.entity_id
            || frame.block_type != BlockType::Power
            || frame.actor_controller <= 0
            || self.card_id_str(source) != crate::card_id::SLIME_EM
            || (creator > 0 && creator != source)
            || (!card.is_empty() && card != crate::card_id::ECTOPLASM)
            || self.in_game_reset()
        {
            return None;
        }
        let cards = frame
            .card()
            .slimed
            .iter()
            .filter(|(id, owner, _)| {
                *owner == controller && self.tag_of(*id, "ZONE") == Some("GRAVEYARD")
            })
            .map(|(_, _, card)| card.clone())
            .collect();
        Some(Box::new(crate::events::EctoplasmBirth {
            source_entity: source,
            cards,
        }))
    }

    pub(super) fn informant_outcome(
        &self,
        id: i64,
        effect: &PlayFrame,
    ) -> Option<Box<crate::events::InformantOutcome>> {
        let source = effect.entity_id;
        let creator = self.tag_int(id, "CREATOR");
        let offers = &effect.card().informant_offers;
        if offers.len() < 2
            || self.tag_of(id, "ZONE") != Some("HAND")
            || self.controller_of(id) != effect.actor_controller
            || (creator > 0 && creator != source)
            || !offers
                .iter()
                .any(|card| card.entity_id == id && card.card_id == self.card_id_str(id))
        {
            return None;
        }
        let play_seq = self
            .play_stack
            .iter()
            .rfind(|frame| frame.block_type == BlockType::Play)
            .filter(|frame| frame.entity_id == source)
            .and_then(|frame| NonZeroI64::new(frame.seq));
        Some(Box::new(crate::events::InformantOutcome {
            source_entity: source,
            play_seq,
            offered: offers.iter().map(|card| card.card_id.clone()).collect(),
        }))
    }

    /// 这次区移动所在的块上下文：最内层块的序号与发起方、
    /// CREATOR 的控制者、是否在 GAME_RESET 块内、抽牌来源、最内层 POWER / TRIGGER 块的发起实体；
    /// 构筑另带本实体 PLAY 的目标观测、目标实体、到此刻为止的实付法力与来源事实。
    pub(super) fn zone_block_ctx(&self, id: i64) -> ZoneBlockCtx {
        let top = self.play_stack.last();
        let creator_eid = self.tag_int(id, "CREATOR");
        let own_play = self
            .play_stack
            .iter()
            .rfind(|b| b.block_type == BlockType::Play && b.entity_id == id);
        let (play_target, play_target_entity, play_payment, origin) = if self.is_bg() {
            (
                crate::events::PlayTargetObservation::default(),
                None,
                None,
                None,
            )
        } else {
            (
                own_play
                    .map(|b| b.obs.play_target.clone())
                    .unwrap_or_default(),
                own_play
                    .and_then(|b| b.target_entity_id)
                    .filter(|target| *target > 0),
                own_play.and_then(|b| b.payment).map(|(_, _, spent)| spent),
                self.origin_observation(id).map(Box::new),
            )
        };
        let effect_block = self
            .play_stack
            .iter()
            .rev()
            .find(|b| matches!(b.block_type, BlockType::Power | BlockType::Trigger));
        let astrobiologist_parent = if self.card_id_str(id) == crate::card_id::ASTROBIOLOGIST_EFFECT
        {
            self.player_attachment_creator(id, self.controller_of(id))
        } else if self.tag_of(id, "ZONE") == Some("HAND")
            && creator_eid > 0
            && self.card_id_str(creator_eid) == crate::card_id::ASTROBIOLOGIST_EFFECT
            && effect_block.is_some_and(|block| {
                block.block_type == BlockType::Trigger
                    && block.entity_id == creator_eid
                    && block.actor_controller == self.controller_of(id)
            })
        {
            self.player_attachment_creator(creator_eid, self.controller_of(id))
        } else {
            None
        };
        let hidden_hand_pool_source = if !self.is_bg()
            && self.local_player_id > 0
            && self.controller_of(id) > 0
            && self.controller_of(id) != self.local_player_id
            && self.tag_of(id, "ZONE") == Some("HAND")
            && (self.card_id_str(id).is_empty() || astrobiologist_parent.is_some())
        {
            let shown = self.tag_int(id, "DISPLAYED_CREATOR");
            if shown > 0 && shown != id {
                let controller = self.controller_of(shown);
                (controller > 0).then_some((shown, controller))
            } else {
                let source = self.play_stack.iter().rfind(|block| {
                    matches!(
                        block.block_type,
                        BlockType::Play | BlockType::Power | BlockType::Trigger
                    )
                });
                source
                    .filter(|b| b.entity_id > 0 && b.entity_id != id && b.actor_controller > 0)
                    .map(|b| (b.entity_id, b.actor_controller))
            }
        } else {
            None
        };
        let assembly_option = hidden_hand_pool_source.and_then(|(source, controller)| {
            let effect = effect_block?;
            if !self.is_assembled_hand_entry(id, source, controller, effect) {
                return None;
            }
            let mut choices = effect
                .card()
                .hand_choices
                .iter()
                .filter(|c| c.assembly_target == Some(id));
            let option = choices.next()?.selected?;
            (choices.next().is_none() && option != id && option != source)
                .then(|| NonZeroI64::new(option))
                .flatten()
        });
        let mana_discover = effect_block.and_then(|effect| {
            let source = effect.entity_id;
            let controller = effect.actor_controller;
            if !crate::card_id::discovers_at_remaining_mana(self.card_id_str(source))
                || effect.block_type != BlockType::Power
                || self.is_bg()
                || self.local_player_id <= 0
                || controller <= 0
                || controller == self.local_player_id
                || self.controller_of(id) != controller
                || self.tag_of(id, "ZONE") != Some("HAND")
                || (hidden_hand_pool_source != Some((source, controller))
                    && (self.card_id_str(id).is_empty() || creator_eid != source))
                || self.tag_int(source, "ASSEMBLED_MINION") != 0
                || self.in_game_reset()
            {
                return None;
            }
            let play = self.source_payment_play(source, controller)?;
            Some(crate::events::RemainingManaDiscover {
                mana_after_payment: self.mana_after_source_payment(play),
            })
        });
        let hidden_hand_pool_source_card_id = hidden_hand_pool_source
            .filter(|(source, _)| {
                let zone = self.tag_of(*source, "ZONE");
                matches!(zone, Some("PLAY" | "GRAVEYARD"))
                    // The public objective can create its copies before leaving SECRET.
                    || (zone == Some("SECRET") && self.card_id_str(*source) == "BE_090t2")
                    || mana_discover.is_some()
                    || effect_block.is_some_and(|effect| {
                        effect.entity_id == *source && !effect.card().amalgam_targets.is_empty()
                    })
            })
            .map(|(source, _)| self.card_id_str(source))
            .filter(|card_id| !card_id.is_empty())
            .map(str::to_owned);
        let attack_pool_pick = (!self.is_bg())
            .then(|| self.attack_pool_pick_at_birth(id, creator_eid, effect_block))
            .flatten();
        let in_game_reset = self.in_game_reset();
        let entering_secret =
            self.tag_of(id, "ZONE") == Some("SECRET") && self.tag_of(id, "SECRET") == Some("1");
        let dark_gift_hand_play = hidden_hand_pool_source
            .filter(|_| hidden_hand_pool_source_card_id.is_some())
            .or_else(|| {
                let effect = effect_block?;
                (self.tag_of(id, "ZONE") == Some("HAND")
                    && !self.card_id_str(id).is_empty()
                    && creator_eid == effect.entity_id
                    && self.card_id_str(creator_eid) == crate::card_id::DARK_GIFT_PROXY)
                    .then(|| {
                        (
                            self.tag_int(id, "DISPLAYED_CREATOR"),
                            self.controller_of(id),
                        )
                    })
            })
            .filter(|_| !self.is_bg() && !in_game_reset)
            .and_then(|(source, controller)| {
                self.dark_gift_hand_play(id, source, controller, effect_block?)
            });
        let direct_pool_play_seq = attack_pool_pick
            .map(|pick| pick.source_entity)
            .or_else(|| {
                let (source, _) = hidden_hand_pool_source?;
                (effect_block.is_some_and(|block| block.entity_id == source)
                    && (hidden_hand_pool_source_card_id.is_some()
                        || crate::card_id::strip_set_prefix(self.card_id_str(source))
                            == crate::card_id::DEJA_VU))
                    .then_some(source)
            })
            .and_then(|source| {
                self.play_stack
                    .iter()
                    .rfind(|block| block.block_type == BlockType::Play)
                    .filter(|block| block.entity_id == source)
                    .and_then(|block| NonZeroI64::new(block.seq))
            });
        let direct_secret_play_seq = (entering_secret && !self.is_bg() && !in_game_reset)
            .then(|| {
                let effect = effect_block.filter(|block| {
                    block.block_type == BlockType::Power
                        && block.entity_id != id
                        && block.actor_controller > 0
                        && self.controller_of(id) == block.actor_controller
                })?;
                self.play_stack
                    .iter()
                    .rfind(|block| block.block_type == BlockType::Play)
                    .filter(|block| {
                        block.entity_id == effect.entity_id
                            && block.actor_controller == effect.actor_controller
                    })
                    .and_then(|block| NonZeroI64::new(block.seq))
            })
            .flatten();
        let related_pool_play_seq = dark_gift_hand_play
            .as_ref()
            .map(|(_, seq)| *seq)
            .or(direct_pool_play_seq)
            .or(direct_secret_play_seq);
        let fins_copy_seq = effect_block
            .filter(|effect| {
                !self.is_bg()
                    && !in_game_reset
                    && self.tag_of(id, "ZONE") == Some("HAND")
                    && effect.block_type == BlockType::Power
                    && effect.actor_controller > 0
                    && effect.actor_controller == self.controller_of(id)
                    && self.card_id_str(effect.entity_id) == crate::card_id::FINS_BEYOND_TIME
                    && self.sub_spells.last().is_some_and(|spell| {
                        spell.depth == self.play_stack.len()
                            && spell.prefab == FINS_BEYOND_TIME_SPAWN
                    })
            })
            .and_then(|effect| {
                self.play_stack
                    .iter()
                    .rfind(|block| block.block_type == BlockType::Play)
                    .filter(|play| {
                        play.entity_id == effect.entity_id
                            && play.actor_controller == effect.actor_controller
                    })
                    .and_then(|play| NonZeroI64::new(play.seq))
            });
        let fins_cleanup_creator = effect_block
            .filter(|effect| {
                !self.is_bg()
                    && !in_game_reset
                    && effect.block_type == BlockType::Trigger
                    && effect.actor_controller > 0
                    && effect.actor_controller == self.controller_of(id)
                    && self.card_id_str(effect.entity_id) == crate::card_id::FINS_HAND_SWAP
            })
            .and_then(|effect| NonZeroI64::new(self.tag_int(effect.entity_id, "CREATOR")));
        let deck_generation_play_seq = top
            .filter(|effect| {
                !self.is_bg()
                    && !in_game_reset
                    && self.tag_of(id, "ZONE") == Some("DECK")
                    && effect.block_type == BlockType::Power
                    && effect.actor_controller > 0
                    && self.controller_of(id) == effect.actor_controller
                    && (crate::card_id::is_deck_generation_source(
                        self.card_id_str(effect.entity_id),
                    ) || self.card_id_str(effect.entity_id)
                        == crate::card_id::KALDOREI_CULTIVATOR)
            })
            .and_then(|effect| {
                self.play_stack
                    .iter()
                    .rfind(|block| block.block_type == BlockType::Play)
                    .filter(|block| {
                        block.entity_id == effect.entity_id
                            && block.actor_controller == effect.actor_controller
                    })
                    .and_then(|block| NonZeroI64::new(block.seq))
            });
        let board_copy = effect_block
            .filter(|effect| {
                !self.is_bg()
                    && !in_game_reset
                    && matches!(self.tag_of(id, "ZONE"), Some("HAND" | "DECK"))
                    && effect.block_type == BlockType::Power
                    && effect.actor_controller > 0
                    && effect.actor_controller != self.local_player_id
                    && self.controller_of(id) == effect.actor_controller
                    && crate::card_id::strip_set_prefix(self.card_id_str(effect.entity_id))
                        == crate::card_id::SHATTERED_REFLECTIONS
            })
            .and_then(|effect| {
                let target = effect.target_entity_id?;
                let card_id = self.card_id_str(target);
                if self.tag_of(target, "ZONE") != Some("PLAY")
                    || self.tag_of(target, "CARDTYPE") != Some("MINION")
                    || card_id.is_empty()
                {
                    return None;
                }
                let play = self
                    .play_stack
                    .iter()
                    .rfind(|block| block.block_type == BlockType::Play)?;
                if play.entity_id != effect.entity_id
                    || play.actor_controller != effect.actor_controller
                {
                    return None;
                }
                Some(Box::new(crate::events::BoardCopyBirth {
                    source: play.entity_id,
                    play_seq: NonZeroI64::new(play.seq)?,
                    card_id: card_id.to_owned(),
                }))
            });
        let destination = self.tag_of(id, "ZONE");
        let direct_created_play_seq = (!self.is_bg()
            && !in_game_reset
            && creator_eid > 0
            && creator_eid != id
            && matches!(destination, Some("PLAY" | "HAND")))
        .then(|| {
            let source = self
                .play_stack
                .iter()
                .rfind(|block| block.block_type == BlockType::Play)?;
            (source.entity_id == creator_eid
                && source.actor_controller > 0
                && self.controller_of(id) == source.actor_controller
                && if destination == Some("HAND") {
                    effect_block.is_some_and(|effect| {
                        effect.block_type == BlockType::Power
                            && effect.entity_id == creator_eid
                            && effect.actor_controller == source.actor_controller
                    })
                } else {
                    effect_block.is_none_or(|effect| {
                        effect.entity_id == creator_eid
                            && effect.actor_controller == source.actor_controller
                    })
                })
            .then(|| NonZeroI64::new(source.seq))
            .flatten()
        })
        .flatten();
        let direct_minion_effect_play_seq = if !self.is_bg()
            && !in_game_reset
            && destination == Some("PLAY")
            && self.tag_of(id, "CARDTYPE") == Some("MINION")
        {
            match self.play_stack.as_slice() {
                [.., play, power]
                    if play.block_type == BlockType::Play
                        && power.block_type == BlockType::Power
                        && play.entity_id == power.entity_id
                        && power.entity_id != id
                        && power.actor_controller > 0
                        && play.actor_controller == power.actor_controller
                        && power.actor_controller == self.controller_of(id) =>
                {
                    NonZeroI64::new(play.seq)
                }
                _ => None,
            }
        } else {
            None
        };
        let direct_summon_stats = if (direct_created_play_seq.is_some()
            || direct_minion_effect_play_seq.is_some())
            && destination == Some("PLAY")
            && self.tag_of(id, "CARDTYPE") == Some("MINION")
        {
            let observed = |tag| {
                self.tag_of(id, tag)
                    .and_then(|value| value.parse::<i64>().ok())
                    .filter(|value| *value >= 0)
            };
            (observed("ATK"), observed("HEALTH"))
        } else {
            (None, None)
        };
        let later_summon = (!self.is_bg()
            && !in_game_reset
            && direct_created_play_seq.is_none()
            && creator_eid > 0
            && creator_eid != id
            && self.tag_of(id, "ZONE") == Some("PLAY")
            && self.tag_of(id, "HAS_BEEN_REBORN") != Some("1"))
        .then(|| {
            let effect = effect_block.filter(|block| {
                block.entity_id == creator_eid
                    && block.actor_controller > 0
                    && self.controller_of(id) == block.actor_controller
            })?;
            let location = if effect.block_type == BlockType::Power && effect.location_in_play {
                Some(effect.obs.location_activation.clone()?)
            } else {
                None
            };
            Some(crate::events::SummonEffect {
                seq: NonZeroI64::new(effect.seq)?,
                location,
            })
        })
        .flatten();
        let scythe_consumed = matches!(
            self.tag_of(id, "ZONE"),
            Some("GRAVEYARD" | "REMOVEDFROMGAME")
        ) && !self.is_bg()
            && {
                let actor = self.tag_int(id, "LAST_AFFECTED_BY");
                actor > 0 && crate::card_id::strip_set_prefix(&self.card_id_of(actor)) == "RLK_214"
            };
        let generated_hand_cost_enchant = effect_block.and_then(|effect| {
            let target = self.tag_int(id, "ATTACHED");
            if in_game_reset
                || self.is_bg()
                || destination != Some("PLAY")
                || creator_eid <= 0
                || creator_eid != effect.entity_id
                || effect.actor_controller <= 0
                || self.controller_of(id) != effect.actor_controller
                || self.controller_of(target) != effect.actor_controller
                || self.tag_of(target, "ZONE") != Some("HAND")
            {
                return None;
            }
            match (
                &effect.block_type,
                self.card_id_str(creator_eid),
                self.card_id_str(id),
            ) {
                (BlockType::Power, "JAIL_806", "GBL_011e")
                    if self.tag_int(target, "CREATOR") == creator_eid =>
                {
                    Some((target, -5))
                }
                (BlockType::Trigger, "TIME_102e", "GBL_003e")
                    if self.tag_int(creator_eid, "ATTACHED") == target
                        && self.tag_of(creator_eid, "ZONE") == Some("PLAY") =>
                {
                    Some((target, -1))
                }
                _ => None,
            }
        });
        let excavate_hand_birth = self.sub_spells.last().and_then(|spell| {
            let tier = spell.excavate_tier?;
            let actor = top
                .filter(|b| matches!(b.block_type, BlockType::Power | BlockType::Trigger))?
                .entity_id;
            let owner = self.player_id_of_entity(spell.source_entity_id);
            (spell.depth == self.play_stack.len()
                && actor > 0
                && owner > 0
                && self.tag_int(id, "CONTROLLER") == owner
                && self.tag_of(id, "ZONE") == Some("HAND"))
            .then_some((actor, owner, tier))
        });
        ZoneBlockCtx {
            excavate_hand_birth,
            bg_play_position: (self.is_bg() && self.tag_of(id, "ZONE") == Some("PLAY"))
                .then(|| self.tag_int(id, "ZONE_POSITION"))
                .filter(|position| *position > 0)
                .and_then(NonZeroI64::new),
            attack_pool_pick,
            moon_blessing: hidden_hand_pool_source.and_then(|(source, controller)| {
                self.moon_blessing_pick(effect_block?, source, controller)
            }),
            mana_discover,
            hand_recovery: effect_block
                .and_then(|effect| self.hand_recovery_at_entry(id, effect))
                .map(Box::new),
            irida_void_entry: self.tag_of(id, "ZONE") == Some("SETASIDE")
                && top.is_some_and(|block| {
                    block.card().irida_void && block.actor_controller == self.controller_of(id)
                }),
            related_pool_play_seq,
            deck_generation_play_seq,
            board_copy,
            fins_copy_seq,
            fins_cleanup_creator,
            cheese_play_cost: None,
            amalgam_target: effect_block
                .filter(|effect| {
                    effect.block_type == BlockType::Power
                        && effect.actor_controller == self.controller_of(id)
                        && self.tag_of(id, "ZONE") == Some("HAND")
                })
                .and_then(|effect| effect.card().amalgam_targets.first())
                .map(|id| id.as_str().into()),
            amalgam_play_targets: None,
            assembly_option,
            assembly_donor: assembly_option.and_then(|option| {
                let (source, controller) = hidden_hand_pool_source?;
                self.assembly_donor(option.get(), source, controller)
                    .map(Box::new)
            }),
            zephrys_play_tours: None,
            gallywix_result: (!in_game_reset
                && !self.is_bg()
                && self.tag_of(id, "ZONE") == Some("HAND"))
            .then(|| self.gallywix_result(id))
            .flatten()
            .map(Box::new),
            related_pool_trigger_seq: effect_block.and_then(|effect| {
                let controller = self.controller_of(id);
                let actor = effect.actor_controller;
                if destination == Some("DECK")
                    && effect.block_type == BlockType::Trigger
                    && top.is_some_and(|frame| frame.seq == effect.seq)
                    && !self.is_bg()
                    && !in_game_reset
                    && actor > 0
                    && controller > 0
                    && actor != controller
                    && self.tag_of(effect.entity_id, "ZONE") == Some("PLAY")
                    && crate::card_id::strip_set_prefix(self.card_id_str(effect.entity_id))
                        == crate::card_id::MERCH_SELLER
                {
                    return NonZeroI64::new(effect.seq);
                }
                let hidden_source = hidden_hand_pool_source == Some((effect.entity_id, actor))
                    && hidden_hand_pool_source_card_id.is_some();
                let public_source = creator_eid > 0
                    && creator_eid != id
                    && creator_eid == effect.entity_id
                    && !self.card_id_str(id).is_empty();
                let cross_hand = hidden_source
                    && crate::card_id::trigger_generates_for_opponent(
                        self.card_id_str(effect.entity_id),
                    );
                (related_pool_play_seq.is_none()
                    && !self.is_bg()
                    && !in_game_reset
                    && destination == Some("HAND")
                    && actor > 0
                    && controller > 0
                    && effect.block_type == BlockType::Trigger
                    && (actor == controller || cross_hand)
                    && (hidden_source || public_source))
                    .then(|| NonZeroI64::new(effect.seq))
                    .flatten()
            }),
            orion_secret_trigger: (!in_game_reset && self.tag_of(id, "ZONE") == Some("SECRET"))
                .then(|| {
                    let frame = self.orion_trigger(self.controller_of(id))?;
                    Some((
                        NonZeroI64::new(frame.seq)?,
                        frame.card().orion_replaced_secret.clone()?,
                    ))
                })
                .flatten(),
            location_activation: hidden_hand_pool_source.and_then(|(source, controller)| {
                let effect = effect_block?;
                (effect.entity_id == source
                    && effect.actor_controller == controller
                    && self.controller_of(id) == controller
                    && !in_game_reset)
                    .then(|| effect.obs.location_activation.clone())
                    .flatten()
            }),
            direct_created_play_seq,
            received_from_opponent_play: match self.play_stack.as_slice() {
                [.., play, power]
                    if matches!(destination, Some("HAND" | "PLAY"))
                        && !in_game_reset
                        && play.block_type == BlockType::Play
                        && power.block_type == BlockType::Power
                        && play.entity_id == creator_eid
                        && power.entity_id == creator_eid
                        && play.actor_controller == power.actor_controller
                        && self.controller_of(id) == self.local_player_id
                        && self.local_player_id > 0
                        && power.actor_controller > 0
                        && power.actor_controller != self.local_player_id
                        && power.card().received_entities.contains(&id) =>
                {
                    NonZeroI64::new(play.seq)
                }
                _ => None,
            },
            direct_minion_effect_play_seq,
            direct_summon_stats,
            generated_hand_cost_enchant,
            deck_cast_action: None,
            later_summon,
            aura_recruit: self
                .play_stack
                .last()
                .filter(|effect| {
                    !in_game_reset
                        && !self.is_bg()
                        && destination == Some("PLAY")
                        && self.tag_of(id, "CARDTYPE") == Some("MINION")
                        && effect.block_type == BlockType::Trigger
                        && effect.actor_controller > 0
                        && effect.actor_controller == self.controller_of(id)
                        && self.card_id_str(effect.entity_id) == "JAIL_327"
                        && self.tag_of(effect.entity_id, "ZONE") == Some("SECRET")
                })
                .and_then(|effect| Some((effect.entity_id, NonZeroI64::new(effect.seq)?))),
            ectoplasm_birth: self.ectoplasm_birth(id),
            informant_outcome: effect_block
                .filter(|_| !in_game_reset && !self.is_bg())
                .and_then(|effect| self.informant_outcome(id, effect)),
            entering_secret,
            scythe_consumed,
            shatter: self.shatter_move(id),
            block_seq: top.map(|b| b.seq),
            secret_action: None,
            in_death_resolution: self.tag_of(id, "ZONE") == Some("GRAVEYARD")
                && self
                    .play_stack
                    .iter()
                    .any(|frame| frame.block_type == BlockType::Deaths),
            died_in_first_turn_in_play: self.tag_of(id, "ZONE") == Some("GRAVEYARD")
                && self.tag_int(id, "NUM_TURNS_IN_PLAY") == 1,
            block_controller: top.map_or(0, |b| b.actor_controller),
            creator_controller: if creator_eid > 0 && self.entities.contains_key(&creator_eid) {
                self.controller_of(creator_eid)
            } else {
                0
            },
            creator_entity_id: NonZeroI64::new(creator_eid).filter(|id| id.get() > 0),
            hidden_hand_pool_source,
            hidden_hand_pool_source_card_id,
            astrobiologist_parent,
            sands_of_time_rewound: hidden_hand_pool_source.and_then(|(source, controller)| {
                let effect = effect_block?;
                (!in_game_reset
                    && self.card_id_str(source) == crate::card_id::SANDS_OF_TIME
                    && effect.block_type == BlockType::Power
                    && effect.entity_id == source
                    && effect.actor_controller == controller
                    && self.controller_of(id) == controller)
                    .then(|| self.tag_int(source, "USED_REWIND") > 0)
            }),
            public_hand_effect: hidden_hand_pool_source
                .or_else(|| {
                    // A member of the bundle can already be face up when created.
                    (!self.is_bg()
                        && destination == Some("HAND")
                        && creator_eid > 0
                        && self.card_id_str(creator_eid) == crate::card_id::MUROZOND
                        && !self.card_id_str(id).is_empty())
                    .then(|| (creator_eid, self.controller_of(creator_eid)))
                })
                .and_then(|(source, controller)| {
                    self.public_hand_effect_at_birth(id, source, controller, effect_block?)
                }),
            dark_gift_hand_proxy: dark_gift_hand_play
                .as_ref()
                .and_then(|_| effect_block.and_then(|effect| NonZeroI64::new(effect.entity_id))),
            dark_gift_creator: dark_gift_hand_play.map(|(creator, _)| creator).or_else(|| {
                (!self.is_bg() && matches!(self.tag_of(id, "ZONE"), Some("HAND" | "DECK")))
                    .then(|| self.dark_gift_creator(id, creator_eid))
                    .flatten()
            }),
            in_game_reset,
            play_target,
            play_target_entity,
            play_payment,
            play_choose_one_index: own_play.and_then(|play| play.choose_one_index),
            play_choose_one_face: own_play.and_then(|play| play.choose_one_face.clone()),
            first_play_zone_seq: if self.is_bg() {
                None
            } else {
                own_play
                    .filter(|b| b.first_zone_payment.is_none())
                    .and_then(|b| NonZeroI64::new(b.seq))
            },
            play_payer_entity: if self.is_bg() {
                None
            } else {
                own_play
                    .and_then(|b| b.payment)
                    .map(|(_, payer, _)| payer)
                    .filter(|payer| *payer > 0)
                    .and_then(NonZeroI64::new)
            },
            play_payment_order: if self.is_bg() {
                None
            } else {
                own_play
                    .and_then(|b| b.payment_order)
                    .and_then(NonZeroU64::new)
            },
            play_payer_cancelled: !self.is_bg() && own_play.is_some_and(|b| b.payment_cancelled),
            origin,
            draw_source_card_id: effect_block.filter(|b| b.entity_id != id).and_then(|b| {
                let card_id = self.card_id_of(b.entity_id);
                let card_type = self.tag_of(b.entity_id, "CARDTYPE");
                (!card_id.is_empty() && !matches!(card_type, Some("HERO" | "PLAYER" | "GAME")))
                    .then_some(card_id)
            }),
            block_source_entity: effect_block.map(|b| b.entity_id).filter(|actor| *actor > 0),
        }
    }
}
