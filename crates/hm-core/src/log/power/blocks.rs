//! 块与出牌帧：BLOCK_START / BLOCK_END、出牌帧与子法术帧栈、攻击 / 奥秘触发 / 对决、出牌区的待定落区与
//! 出牌目标观察、按块缓存的构筑出牌事件、区域变化事件与 META_DATA 行。

use super::*;

impl PowerLogParser {
    pub(super) fn secret_action(&mut self) -> Option<crate::events::SecretAction> {
        if self.is_bg() {
            return None;
        }
        let root = self.play_stack.first_mut()?;
        if root.block_type == BlockType::GameReset {
            return None;
        }
        Some(
            root.obs
                .secret_action
                .get_or_insert_with(|| crate::events::SecretAction::open(root.seq))
                .clone(),
        )
    }

    /// 深度上限：损坏日志漏 BLOCK_END 时丢最老的帧，栈不得无界增长。被丢的 PLAY 再也封不了口：
    /// 它挂起的入场趁帧还在栈里发出（块上下文仍带 being_played 与目标句柄），随后句柄按未知封口。
    pub(super) fn evict_oldest_frame(&mut self) {
        let Some(oldest) = self.play_stack.first() else {
            return;
        };
        if oldest.block_type == BlockType::Play {
            let seq = oldest.seq;
            if let Some(at) = self
                .pending_play_zones
                .iter()
                .position(|p| p.block_seq == seq)
            {
                let pending = self.pending_play_zones.remove(at);
                self.emit_pending_play_zone(Some(pending));
            }
        }
        self.evict_oldest_play_frame();
    }

    /// `BLOCK_START`：入栈；顶层动作的检查点 / 回溯恢复、PLAY 目标、奥秘触发与攻击事件。
    pub(super) fn handle_block_start(&mut self, t: &str, block_type: &str, actor_ref: &str) {
        let block_type = BlockType::from_str_name(block_type);
        self.close_pending();
        if self.synthesized_snapshot_active && !self.is_bg() {
            let atlases = self
                .entities
                .iter()
                .filter(|(_, entity)| entity.card_id == crate::card_id::GODFREY_ATLAS)
                .map(|(&id, _)| id)
                .collect::<Vec<_>>();
            for atlas in atlases {
                self.emit_godfrey_queue(atlas);
            }
        }
        self.pending_damage_meta = None;
        self.damage_meta_targets.clear();
        self.synthesized_snapshot_active = false;
        if block_type == BlockType::GameReset {
            self.live_definitions = false;
            self.pending_bribe_copies.clear();
        }
        let actor = self.resolve_ref(actor_ref);
        if block_type == BlockType::Power && !self.pending_bribe_copies.is_empty() {
            self.pending_bribe_copies
                .retain(|_, copy| Some(copy.source) != actor);
        }
        if self.play_stack.len() >= MAX_PLAY_STACK {
            self.evict_oldest_frame();
        }
        self.block_seq += 1;
        if self.play_stack.is_empty() && !self.is_bg() {
            if let Some(actor) = actor.filter(|id| *id > 0) {
                match block_type {
                    BlockType::Play => self.checkpoint_action(actor, self.block_seq),
                    BlockType::GameReset => self.restore_action(actor),
                    _ => {}
                }
            }
        }
        let actor_controller = actor.map_or(0, |id| self.controller_of(id));
        // The opponent's public log can contain only the enchantment's empty
        // start-of-turn trigger. Its cleanup trigger during PLAY is a different action.
        if block_type == BlockType::Trigger
            && actor_controller == self.current_player_id
            && self.tag_of(self.game_entity_id, "STEP") == Some("MAIN_START_TRIGGERS")
            && !self
                .play_stack
                .iter()
                .any(|frame| frame.block_type == BlockType::Play)
        {
            if let Some(source) = actor.filter(|&id| {
                self.tag_of(id, "ZONE") == Some("PLAY")
                    && crate::card_id::hand_shift_enchantment(self.card_id_str(id)).is_some()
            }) {
                let hand = self.tag_int(source, "ATTACHED");
                if self.controller_of(hand) == actor_controller
                    && self.opponent_hand_can_transform(hand, actor_controller)
                {
                    let effect = crate::card_id::hand_shift_enchantment(self.card_id_str(source));
                    self.record_shifting_roll(
                        hand,
                        actor_controller,
                        source,
                        effect,
                        self.block_seq,
                    );
                }
            }
        }
        if block_type == BlockType::Power && !self.is_bg() && actor_controller > 0 {
            if let [play] = self.play_stack.as_slice() {
                if play.root_hand_play
                    && Some(play.entity_id) == actor
                    && play.actor_controller == actor_controller
                    && self.card_id_str(play.entity_id) == crate::card_id::RAITH_VAN_GEIST
                    && t.split_ascii_whitespace()
                        .any(|part| part == "EffectIndex=0")
                {
                    if let Some(play_seq) = NonZeroI64::new(play.seq) {
                        self.emit(PowerEvent::RaithBattlecry {
                            source: play.entity_id,
                            controller: actor_controller,
                            play_seq,
                        });
                    }
                }
            }
        }
        let hero_power_effect = block_type == BlockType::Power
            && !self.is_bg()
            && !self.setup_phase
            && !self.mulligan_phase
            && actor_controller > 0
            && actor_controller == self.current_player_id
            && self.play_stack.len() == 1
            && self.play_stack.first().is_some_and(|root| {
                root.block_type == BlockType::Play
                    && Some(root.entity_id) == actor
                    && root.actor_controller == actor_controller
            })
            && actor.is_some_and(|id| self.tag_of(id, "CARDTYPE") == Some("HERO_POWER"))
            && t.split_ascii_whitespace()
                .any(|part| part == "EffectIndex=0");
        let root_hand_play = block_type == BlockType::Play
            && self.play_stack.is_empty()
            && !self.is_bg()
            && !self.setup_phase
            && actor_controller > 0
            && actor_controller == self.current_player_id
            && actor.is_some_and(|id| {
                self.tag_of(id, "ZONE") == Some("HAND")
                    && self.tag_of(id, "CARDTYPE") != Some("HERO_POWER")
            });
        if block_type == BlockType::Play {
            if let Some(id) = actor {
                self.snapshot_trust_fall_play(id);
            }
        }
        let opening_mana = (block_type == BlockType::Play
            && self.play_stack.is_empty()
            && !self.is_bg()
            && actor_controller > 0
            && actor_controller == self.current_player_id)
            .then(|| self.observed_remaining_mana(actor_controller))
            .flatten();
        let play_target_id = (block_type == BlockType::Play)
            .then(|| RE_BLOCK_TARGET.captures(t))
            .flatten()
            .and_then(|m| {
                if m[1].trim() == "0" {
                    Some(0)
                } else {
                    self.resolve_ref(&m[1])
                }
            });
        let play_target = play_target_id
            .map(|id| self.observe_play_target(id))
            .unwrap_or_default();
        let secret_trigger = self.secret_trigger_card(t, &block_type, actor);
        let location_in_play = !self.is_bg()
            && actor.is_some_and(|id| {
                self.tag_of(id, "CARDTYPE") == Some("LOCATION")
                    && self.tag_of(id, "ZONE") == Some("PLAY")
            });
        let location_activation = (block_type == BlockType::Power
            && location_in_play
            && actor_controller > 0
            && !self.in_game_reset()
            && self
                .play_stack
                .iter()
                .rfind(|block| block.block_type == BlockType::Play)
                .is_none_or(|play| Some(play.entity_id) == actor && play.location_in_play))
        .then(|| NonZeroI64::new(self.block_seq).map(crate::events::LocationActivation::pending))
        .flatten();
        let target_entity_id = play_target_id.or_else(|| Self::power_block_target(t, &block_type));
        let amalgam_targets =
            self.capture_amalgam_target(&block_type, actor, actor_controller, target_entity_id);
        self.capture_zephrys_tour(&block_type, actor, actor_controller, target_entity_id);
        let choose_one_index = (block_type == BlockType::Play)
            .then(|| {
                t.split_once(" SubOption=")?
                    .1
                    .split_ascii_whitespace()
                    .next()?
                    .parse::<u8>()
                    .ok()
            })
            .flatten();
        let choose_one_face = actor.zip(choose_one_index).and_then(|(parent, index)| {
            let option = self.hand_options.get(&(parent, index))?;
            let child = option.child;
            (actor_controller > 0
                && self.controller_of(child) == actor_controller
                && self.card_id_str(parent) == option.source.as_ref()
                && self.card_id_str(child) == option.face.as_ref()
                && self.tag_int(parent, "CHOOSE_ONE") == 1
                && self.tag_int(child, "PARENT_CARD") == parent
                && self.tag_of(child, "ZONE") == Some("SETASIDE"))
            .then(|| option.face.clone())
        });
        if self.play_stack.is_empty()
            && matches!(block_type, BlockType::Play | BlockType::GameReset)
        {
            self.hand_options.clear();
            self.option_parent = None;
        }
        let card =
            self.init_card_frame_state(t, &block_type, actor, actor_controller, amalgam_targets);
        let is_power = block_type == BlockType::Power;
        let is_game_reset = block_type == BlockType::GameReset;
        let is_trigger = block_type == BlockType::Trigger;
        let is_attack = block_type == BlockType::Attack;
        self.push_play_frame(PlayFrame {
            block_type,
            entity_id: actor.unwrap_or(0),
            target_entity_id,
            obs: PlayObservations {
                play_target: crate::events::PlayTargetObservation::pending(play_target),
                attack_resolution: None,
                mana_exhaustion: None,
                counted_play: None,
                secret_action: None,
                location_activation,
            },
            play_target_conflicted: false,
            location_in_play,
            location_cooldown: false,
            seq: self.block_seq,
            actor_controller,
            payment: None,
            opening_mana,
            choose_one_index,
            choose_one_face,
            root_hand_play,
            hero_power_effect,
            hero_power_effect_finished: false,
            counted_play_countered: false,
            first_zone_payment: None,
            payment_cancelled: false,
            payment_published: false,
            payment_order: None,
            secret_trigger,
            secret_identity_changed: false,
            card,
        });
        if let Some(source) = actor.filter(|source| {
            is_power
                && actor_controller > 0
                && !self.is_bg()
                && crate::card_id::strip_set_prefix(self.card_id_str(*source))
                    == crate::card_id::AYA
                && !self.in_game_reset()
        }) {
            self.emit(PowerEvent::AyaCoinResolution {
                source_entity_id: source,
                controller: actor_controller,
                block_seq: self.block_seq,
            });
        }
        self.emit_secret_trigger(false);
        // 回溯撤销最近一个动作的块：边界事件先发，块内的逆向区移动带 in_game_reset
        if is_game_reset {
            self.emit(PowerEvent::Rewind {
                source: "GAME_RESET".to_owned(),
            });
        }
        if let Some(trigger_id) = actor.filter(|id| {
            is_trigger && self.tag_of(*id, "ZONE") == Some("SECRET") && !self.is_quest_entity(*id)
        }) {
            self.mark_plays_answered_by_secret(trigger_id);
        }
        if let Some(actor_id) = actor.filter(|_| is_attack) {
            self.emit_attack(t, actor_id);
        }
    }

    fn init_card_frame_state(
        &self,
        t: &str,
        block_type: &BlockType,
        actor: Option<i64>,
        actor_controller: i64,
        amalgam_targets: Vec<String>,
    ) -> Option<Box<CardFrameState>> {
        let drawn_spell = actor
            .filter(|&id| {
                *block_type == BlockType::Trigger
                    && !self.is_bg()
                    && actor_controller > 0
                    && matches!(self.tag_of(id, "ZONE"), Some("DECK" | "HAND"))
                    && self.tag_of(id, "CARDTYPE") == Some("SPELL")
                    && !self.card_id_str(id).is_empty()
                    && t.split_ascii_whitespace().any(|part| {
                        matches!(
                            part,
                            "TriggerKeyword=CASTS_WHEN_DRAWN" | "TriggerKeyword=1077"
                        )
                    })
                    && !self.in_game_reset()
            })
            .map(|id| self.card_id_of(id));
        let yogg_ascent = *block_type == BlockType::Power
            && actor.is_some_and(|id| {
                match crate::card_id::strip_set_prefix(self.card_id_str(id)) {
                    crate::card_id::YOGG_ASCENT => true,
                    "BE_009" => t.split_ascii_whitespace().any(|part| part == "SubOption=2"),
                    _ => false,
                }
            });
        let opening_trigger = *block_type == BlockType::Trigger
            && !self.is_bg()
            && t.split_ascii_whitespace()
                .any(|part| part == "TriggerKeyword=START_OF_GAME_KEYWORD")
            && !self.in_game_reset();
        let hogger_start = opening_trigger
            && actor_controller > 0
            && actor.is_some_and(|id| self.card_id_str(id) == crate::card_id::CHAINBREAKER_HOGGER);
        let transmogrifier_target = if *block_type == BlockType::Trigger
            && !self.is_bg()
            && !self.setup_phase
            && !self.mulligan_phase
            && actor_controller > 0
            && actor.is_some_and(|id| {
                self.card_id_str(id) == crate::card_id::TRANSMOGRIFIER
                    && self.tag_of(id, "ZONE") == Some("PLAY")
                    && self.tag_int(id, "SILENCED") == 0
            })
            && !self.in_game_reset()
        {
            RE_BLOCK_TARGET
                .captures(t)
                .and_then(|caps| {
                    let field = &caps[1];
                    Self::ref_entity_id(
                        field
                            .split_once(" TriggerKeyword=")
                            .map_or(field, |(id, _)| id),
                    )
                })
                .filter(|&target| {
                    self.controller_of(target) == actor_controller
                        && self.tag_of(target, "ZONE") == Some("HAND")
                })
                .map(|entity| TransmogrifierTarget {
                    entity,
                    changed: false,
                    displayed: false,
                })
        } else {
            None
        };
        let hand_shift = actor
            .filter(|_| *block_type == BlockType::Trigger)
            .and_then(|id| {
                let face = self.card_id_str(id);
                match self.tag_of(id, "ZONE") {
                    Some("HAND") => crate::card_id::HAND_SHIFTS
                        .iter()
                        .find(|(_, card)| face == *card)
                        .map(|(_, card)| (id, *card)),
                    Some("PLAY") => {
                        let effect = crate::card_id::hand_shift_enchantment(face)?;
                        let target = self.tag_int(id, "ATTACHED");
                        (self.tag_of(target, "ZONE") == Some("HAND")
                            && self.controller_of(target) == actor_controller)
                            .then_some((target, effect))
                    }
                    _ => None,
                }
            });
        let trust_fall_hands = (*block_type == BlockType::Power
            && !self.is_bg()
            && actor_controller > 0
            && actor.is_some_and(|id| self.card_id_str(id) == "WORK_001")
            && self.play_stack.last().is_some_and(|play| {
                play.block_type == BlockType::Play
                    && Some(play.entity_id) == actor
                    && play.actor_controller == actor_controller
            })
            && !self.in_game_reset())
        .then(TrustFallHands::default);
        let titan_spawn = (*block_type == BlockType::Power
            && !self.is_bg()
            && !self.synthesized_snapshot_active
            && actor_controller > 0
            && actor.is_some_and(|id| self.card_id_str(id) == crate::card_id::YSHAARJ_TITAN_BANE)
            && !self.in_game_reset())
        .then(Box::default);
        let ivory_discovery = (*block_type == BlockType::Power
            && !self.is_bg()
            && !self.synthesized_snapshot_active
            && actor_controller > 0
            && actor.is_some_and(|id| {
                let face = self.card_id_str(id);
                crate::card_id::is_ivory_knight(face) || face == "WON_116"
            })
            && self.play_stack.last().is_some_and(|play| {
                play.block_type == BlockType::Play
                    && Some(play.entity_id) == actor
                    && play.actor_controller == actor_controller
            })
            && !self.in_game_reset())
        .then(Box::default);
        let icebelt = (*block_type == BlockType::Power
            && !self.is_bg()
            && !self.synthesized_snapshot_active
            && actor_controller > 0
            && actor.is_some_and(|id| self.printed_icebelt(id))
            && matches!(self.play_stack.as_slice(), [play] if play.root_hand_play
                && Some(play.entity_id) == actor && play.actor_controller == actor_controller))
        .then(Box::default);
        let dark_gift = (*block_type == BlockType::Power
            && !self.is_bg()
            && self.card_id_str(actor.unwrap_or(0)) == crate::card_id::DARK_GIFT_PROXY)
            .then(|| {
                Box::new(DarkGiftResolution {
                    effects: Vec::new(),
                    linked_target: None,
                })
            });
        let deck_transform_reveals = (*block_type == BlockType::Power
            && actor.is_some_and(|id| {
                crate::card_id::transforms_cards_in_own_deck(self.card_id_str(id))
            }))
        .then(Vec::new);
        let drawn_spell_shuffle = (*block_type == BlockType::Power
            && !self.is_bg()
            && actor.is_some_and(|id| {
                let source = self.card_id_str(id);
                source == crate::card_id::RUNIC_ADORNMENT
                    || crate::card_id::tripwire_product(source).is_some()
            }))
        .then(DrawnSpellShuffle::default);
        let opening_deck_entries = hogger_start.then(Vec::new);
        let any_active = hand_shift.is_some()
            || trust_fall_hands.is_some()
            || titan_spawn.is_some()
            || ivory_discovery.is_some()
            || transmogrifier_target.is_some()
            || icebelt.is_some()
            || opening_trigger
            || opening_deck_entries.is_some()
            || dark_gift.is_some()
            || yogg_ascent
            || deck_transform_reveals.is_some()
            || drawn_spell_shuffle.is_some()
            || drawn_spell.is_some()
            || !amalgam_targets.is_empty();
        if !any_active {
            return None;
        }
        Some(Box::new(CardFrameState {
            hand_shift,
            trust_fall_hands,
            titan_spawn,
            ivory_discovery,
            transmogrifier_target,
            icebelt,
            opening_trigger,
            opening_deck_entries,
            dark_gift,
            yogg_ascent,
            deck_transform_reveals,
            drawn_spell_shuffle,
            drawn_spell,
            amalgam_targets,
            ..CardFrameState::default()
        }))
    }

    /// POWER 块 `BLOCK_START` 的 `Target=` 实体 id。只读引用里的 id，
    /// 不像 PLAY 那样经 `resolve_ref` 回写实体表：每局几百个 POWER 块，回写引用里的区 / 控制者会
    /// 多发 counts。`Target=0` / 缺省 / 不是 POWER 块 → `None`。
    pub(super) fn power_block_target(t: &str, block_type: &BlockType) -> Option<i64> {
        if *block_type != BlockType::Power {
            return None;
        }
        RE_BLOCK_TARGET
            .captures(t)
            .and_then(|m| Self::ref_entity_id(&m[1]))
            .filter(|id| *id > 0)
    }

    fn capture_amalgam_target(
        &mut self,
        block_type: &BlockType,
        source: Option<i64>,
        controller: i64,
        target: Option<i64>,
    ) -> Vec<String> {
        let (Some(source), Some(target)) = (source, target) else {
            return Vec::new();
        };
        if *block_type != BlockType::Power
            || self.is_bg()
            || controller <= 0
            || crate::card_id::strip_set_prefix(self.card_id_str(source))
                != crate::card_id::AMALGAM_OF_THE_DEEP
            || self.controller_of(target) != controller
            || self.tag_of(target, "ZONE") != Some("PLAY")
            || self.tag_of(target, "CARDTYPE") != Some("MINION")
            || self.in_game_reset()
        {
            return Vec::new();
        }
        let card_id = self.card_id_str(target).to_owned();
        if card_id.is_empty() {
            return Vec::new();
        }
        let Some(play) = self
            .play_stack
            .iter_mut()
            .rfind(|frame| frame.block_type == BlockType::Play)
            .filter(|frame| frame.entity_id == source && frame.actor_controller == controller)
        else {
            return Vec::new();
        };
        let play_amalgam = &mut play.card_mut().amalgam_targets;
        if !play_amalgam.contains(&card_id) {
            play_amalgam.push(card_id.clone());
        }
        vec![card_id]
    }

    fn capture_zephrys_tour(
        &mut self,
        block_type: &BlockType,
        source: Option<i64>,
        controller: i64,
        target: Option<i64>,
    ) {
        use crate::card_id::{strip_set_prefix, zephrys_tour_id, DREAMPLANNER_ZEPHRYS};

        if *block_type != BlockType::Power || self.is_bg() || controller <= 0 {
            return;
        }
        let (Some(source), Some(target)) = (source, target) else {
            return;
        };
        let Some(tour) = zephrys_tour_id(self.card_id_str(source)) else {
            return;
        };
        if self.tag_of(source, "ZONE") != Some("PLAY")
            || self.tag_int(source, "CREATOR") != target
            || self.controller_of(target) != controller
            || self.tag_of(target, "ZONE") != Some("PLAY")
            || strip_set_prefix(self.card_id_str(target)) != DREAMPLANNER_ZEPHRYS
            || self.in_game_reset()
        {
            return;
        }
        let Some(play) = self
            .play_stack
            .iter_mut()
            .rfind(|frame| frame.block_type == BlockType::Play)
            .filter(|frame| frame.entity_id == target && frame.actor_controller == controller)
        else {
            return;
        };
        let play_tours = &mut play.card_mut().zephrys_tours;
        if !play_tours.contains(&tour) {
            play_tours.push(tour);
        }
    }

    /// 明确的奥秘 TRIGGER（`TriggerKeyword=SECRET`，构筑、非回溯块）的奥秘卡号；身份未公开时为空串。
    pub(super) fn secret_trigger_card(
        &self,
        t: &str,
        block_type: &BlockType,
        actor: Option<i64>,
    ) -> Option<String> {
        let actor = actor.filter(|id| {
            *id > 0
                && !self.is_quest_entity(*id)
                && self.tag_of(*id, "CARDTYPE") != Some("ENCHANTMENT")
        })?;
        (*block_type == BlockType::Trigger
            && t.split_ascii_whitespace()
                .any(|s| s == "TriggerKeyword=SECRET")
            && !self.is_bg()
            && !self.in_game_reset())
        .then(|| self.card_id_of(actor))
    }

    /// 挂起到 BLOCK_END 的打出区移动遇到块内嵌套的奥秘 TRIGGER（法术反制等）：给挂起的打出打标记，
    /// tracker 据此不按「已施放」排除其它奥秘。只认「打出方的对手」的奥秘：
    /// 任务 / 支线任务 / 任务线也住在 SECRET 区，打出方自己的任务在自己的 PLAY 块里推进不是「奥秘响应了这次打出」。
    pub(super) fn mark_plays_answered_by_secret(&mut self, trigger_id: i64) {
        let trigger_ctrl = self.tag_int(trigger_id, "CONTROLLER");
        let play_ctrls: Vec<i64> = self
            .pending_play_zones
            .iter()
            .map(|pz| {
                pz.from_controller
                    .unwrap_or_else(|| self.tag_int(pz.entity_id, "CONTROLLER"))
            })
            .collect();
        for (pz, play_ctrl) in self.pending_play_zones.iter_mut().zip(play_ctrls) {
            // 控制者未知（0）时按旧口径保守打标记：少排除不会错排
            if trigger_ctrl == 0 || play_ctrl == 0 || trigger_ctrl != play_ctrl {
                pz.secret_triggered_in_play = true;
            }
        }
    }

    /// ATTACK 块：记下伤害目标并发出攻击事件。
    pub(super) fn emit_attack(&mut self, t: &str, actor_id: i64) {
        let target = RE_BLOCK_TARGET
            .captures(t)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str())
            .filter(|s| *s != "0")
            .and_then(|r| self.resolve_ref(r));
        let attacker_controller = self.tag_int(actor_id, "CONTROLLER");
        let attacker_is_hero = self
            .entities
            .get(&actor_id)
            .is_some_and(|e| entity_is_hero(&e.card_id, &e.tags));
        let Some(target_id) = target else {
            // 战棋的攻击块恒 `Target=0`（真实日志 2019 / 2022 / 2024 全部如此）：
            // 只发攻击者，供战斗阶段首攻冻结阵容
            if self.is_bg() {
                self.emit(PowerEvent::Attack {
                    attacker_controller,
                    attacker_is_hero,
                    target_controller: 0,
                    target_is_hero: false,
                    target_has_divine_shield: None,
                    has_redirect_target: None,
                    attack_resolution: None,
                    secret_action: None,
                });
            }
            return;
        };
        let attack_resolution =
            (!self.is_bg()).then(|| crate::events::SecretAction::open(self.block_seq));
        if let Some(frame) = self.play_stack.last_mut() {
            frame.target_entity_id = Some(target_id);
            frame.obs.attack_resolution = attack_resolution.clone();
        }
        let (target_is_hero, target_has_divine_shield) =
            self.entities.get(&target_id).map_or((false, None), |e| {
                (
                    entity_is_hero(&e.card_id, &e.tags),
                    // 仅当目标经过完整定义（有 CARDTYPE 标签）才下结论：
                    // bracket 引用会补写 CONTROLLER/ZONE，tags 非空不能证明信息完整
                    e.tags
                        .contains_key("CARDTYPE")
                        .then(|| e.tags.get("DIVINE_SHIELD").map(String::as_str) == Some("1")),
                )
            });
        let has_redirect_target = if !self.is_bg() && target_is_hero {
            let defender = self.controller_of(target_id);
            (attacker_controller > 0 && defender > 0 && attacker_controller != defender).then(
                || {
                    self.entities.keys().copied().any(|id| {
                        self.is_redirect_target(
                            id,
                            actor_id,
                            target_id,
                            [attacker_controller, defender],
                        )
                    })
                },
            )
        } else {
            None
        };
        let secret_action = self.secret_action();
        self.emit(PowerEvent::Attack {
            attacker_controller,
            attacker_is_hero,
            target_controller: self.tag_int(target_id, "CONTROLLER"),
            target_is_hero,
            target_has_divine_shield,
            has_redirect_target,
            attack_resolution,
            secret_action,
        });
    }

    pub(super) fn update_attack_defender(&mut self, target: i64) {
        let Some(frame) = self
            .play_stack
            .iter_mut()
            .rev()
            .find(|frame| frame.block_type == BlockType::Attack)
        else {
            return;
        };
        // A changed defender invalidates inferences based on the declaration.
        // Keep the resolved entity for damage attribution.
        if frame
            .target_entity_id
            .is_some_and(|original| original != target)
        {
            if let Some(attack) = &frame.obs.attack_resolution {
                attack.finish(crate::events::SecretActionState::Abandoned);
            }
        }
        frame.target_entity_id = Some(target);
    }

    fn is_redirect_target(&self, id: i64, attacker: i64, defender: i64, players: [i64; 2]) -> bool {
        if id == attacker
            || id == defender
            || self.tag_of(id, "ZONE") != Some("PLAY")
            || !players.contains(&self.controller_of(id))
            || self.card_id_str(id).is_empty()
            || [
                "DORMANT",
                "UNTOUCHABLE",
                "CANT_BE_ATTACKED",
                "IMMUNE",
                "TO_BE_DESTROYED",
            ]
            .iter()
            .any(|tag| self.tag_int(id, tag) > 0)
        {
            return false;
        }
        let health = self.tag_int(id, "HEALTH");
        if health <= self.tag_int(id, "DAMAGE") {
            return false;
        }
        match self.tag_of(id, "CARDTYPE") {
            Some("MINION") => true,
            Some("HERO") => self.is_constructed_current_hero(id),
            _ => false,
        }
    }

    /// `BLOCK_END`：PLAY 封口目标观测（含是否被反制）、发出本块挂起的打出区移动，再出栈。
    pub(super) fn handle_block_end(&mut self) {
        self.close_pending();
        self.emit_secret_trigger(true);
        self.pending_damage_meta = None;
        self.damage_meta_targets.clear();
        let ending_is_play = self
            .play_stack
            .last()
            .is_some_and(|f| f.block_type == BlockType::Play);
        if ending_is_play {
            if let Some(frame) = self.play_stack.last() {
                let countered = self.tag_int(frame.entity_id, "COUNTER") != 0;
                frame.obs.play_target.seal(countered);
                if let Some(observation) = &frame.obs.mana_exhaustion {
                    observation.seal(countered || frame.payment_cancelled);
                }
                if let Some(observation) = &frame.obs.counted_play {
                    observation.seal(countered || frame.counted_play_countered);
                }
            }
            self.flush_pending_play_zone();
            self.release_suppressed_play_ctrl();
        }
        if let Some(frame) = self.pop_play_frame() {
            if let Some(target) = frame
                .card()
                .transmogrifier_target
                .as_ref()
                .filter(|target| target.changed)
            {
                let controller = frame.actor_controller;
                if self.controller_of(target.entity) == controller
                    && self.controller_of(frame.entity_id) == controller
                    && self.card_id_str(frame.entity_id) == crate::card_id::TRANSMOGRIFIER
                    && self.tag_of(frame.entity_id, "ZONE") == Some("PLAY")
                    && self.tag_of(target.entity, "ZONE") == Some("HAND")
                {
                    if let Some(block_seq) = NonZeroI64::new(frame.seq) {
                        self.emit(PowerEvent::TransmogrifierResult {
                            entity_id: target.entity,
                            controller,
                            source: frame.entity_id,
                            block_seq,
                            displayed_in_trigger: target.displayed
                                && self.tag_int(target.entity, "DISPLAYED_CREATOR")
                                    == frame.entity_id,
                        });
                    }
                }
            }
            if let Some(cry) = &frame.card().icebelt {
                self.finish_icebelt(&frame, cry);
            }
            self.emit_unchosen_hand_options(&frame);
            self.bind_trust_fall_hands(&frame);
            if ending_is_play
                && self
                    .entities
                    .get(&frame.entity_id)
                    .is_some_and(|e| e.trust_fall.is_some())
            {
                self.detach_trust_fall(frame.entity_id);
            }
            self.emit_titan_spawn_copy(&frame);
            self.emit_ivory_discovery_cost(&frame);
            if let Some(entries) = &frame.card().opening_deck_entries {
                let beatrix =
                    self.card_id_str(frame.entity_id) == crate::card_id::COMMANDER_BEATRIX;
                let owner = if beatrix {
                    self.controller_of(frame.entity_id)
                } else {
                    frame.actor_controller
                };
                let copies = entries
                    .iter()
                    .copied()
                    .filter(|&entity| {
                        if !beatrix {
                            return true;
                        }
                        let creator = self.tag_int(entity, "CREATOR");
                        let displayed = self.tag_int(entity, "DISPLAYED_CREATOR");
                        owner > 0
                            && self.controller_of(entity) == owner
                            && (creator == frame.entity_id || displayed == frame.entity_id)
                            && (creator == 0 || creator == frame.entity_id)
                            && (displayed == 0 || displayed == frame.entity_id)
                    })
                    .map(|entity| {
                        let id = self.card_id_str(entity);
                        let known = self.tag_int(entity, "CREATOR") == frame.entity_id
                            && self.controller_of(entity) == owner
                            && self.tag_of(entity, "ZONE") == Some("DECK")
                            && self.tag_int(entity, "TRANSFORMED_FROM_CARD") == 0
                            && !id.is_empty();
                        (entity, known.then(|| id.to_owned()))
                    })
                    .collect();
                let event = if beatrix {
                    PowerEvent::BeatrixDeckCopies {
                        source: frame.entity_id,
                        controller: owner,
                        copies,
                    }
                } else {
                    PowerEvent::HoggerDeckCopies {
                        source: frame.entity_id,
                        controller: owner,
                        copies,
                    }
                };
                self.emit(event);
            }
            if let Some(attack) = &frame.obs.attack_resolution {
                attack.finish(crate::events::SecretActionState::Closed);
            }
            if frame.hero_power_effect {
                if let Some(parent) = self.play_stack.last_mut() {
                    parent.hero_power_effect_finished = true;
                }
            }
            self.emit_drawn_spell_copies(&frame);
            self.emit_discover_products(&frame);
            self.emit_drawn_spell_cast(&frame);
            self.emit_noxious_bribe_copy(&frame);
            if let Some(activation) = frame
                .obs
                .location_activation
                .as_ref()
                .filter(|_| frame.location_cooldown)
            {
                activation.confirm();
            }
            if frame.card().godfrey_queue_dirty {
                self.emit_godfrey_queue(frame.entity_id);
            }
            if let Some((player_id, _, spent)) = frame.payment {
                let card_type = self.tag_of(frame.entity_id, "CARDTYPE");
                let minion = card_type == Some("MINION");
                let played_card = !self.is_bg() && card_type.is_some_and(|ct| ct != "HERO_POWER");
                if minion {
                    self.emit(PowerEvent::PlayerTag {
                        player_id,
                        tag: crate::events::MINION_MANA_SPENT_TAG.to_owned(),
                        value: spent,
                    });
                }
                if played_card {
                    self.emit(PowerEvent::PlayerTag {
                        player_id,
                        tag: crate::events::PLAY_MANA_SPENT_TAG.to_owned(),
                        value: spent,
                    });
                }
            }
            self.emit_power_block_end(&frame);
            if let Some(action) = frame.obs.secret_action {
                action.finish(crate::events::SecretActionState::Closed);
            }
        }
        // 所在块先于 `SUB_SPELL_END` 结束（损坏日志）：特效随块丢弃，不留给下一段 `SUB_SPELL_END`
        let depth = self.play_stack.len();
        self.sub_spells.retain(|s| s.depth <= depth);
        if self.play_stack.is_empty() {
            self.recycle_terminal_entities();
        }
    }

    pub(super) fn note_card_play_count(&mut self, id: i64, value: &str, old: Option<&str>) {
        if old == Some(value) {
            return;
        }
        let player_id = self.player_id_of_entity(id);
        let Some(frame) = self.play_stack.last_mut().filter(|frame| {
            frame.root_hand_play && frame.actor_controller == player_id && self.last_turn > 0
        }) else {
            return;
        };
        // One increment per play. A later rewrite inside the same block invalidates
        // the observation before the tracker can use it as a completed play.
        if let Some(observation) = &frame.obs.counted_play {
            observation.abandon();
            return;
        }
        let Some(count) = strict_int(value).filter(|count| *count > 0) else {
            return;
        };
        let resolution =
            crate::events::PlayTargetObservation::pending(crate::events::PlayTarget::Unknown);
        frame.obs.counted_play = Some(resolution.clone());
        let block_seq = frame.seq;
        let secret_action = self.secret_action();
        self.emit(PowerEvent::CardPlayCount {
            player_id,
            turn: self.last_turn,
            count,
            block_seq,
            resolution: Some(resolution),
            secret_action,
        });
    }

    pub(super) fn note_second_card_drawn(&mut self, id: i64, value: &str, old: Option<&str>) {
        let player_id = self.player_id_of_entity(id);
        if value != "2"
            || old != Some("1")
            || player_id <= 0
            || player_id != self.current_player_id
            || self.setup_phase
            || self.mulligan_phase
            || self.last_turn <= 0
            || self.is_bg()
            || self.in_game_reset()
        {
            return;
        }
        let Some(secret_action) = self.secret_action() else {
            return;
        };
        self.emit(PowerEvent::SecondCardDrawn {
            player_id,
            turn: self.last_turn,
            secret_action: Some(secret_action),
        });
    }

    pub(super) fn note_hero_power_use(&mut self, player_id: i64, value: &str, old: Option<&str>) {
        let Some(count) = strict_int(value) else {
            return;
        };
        let before = old.and_then(strict_int).unwrap_or(0);
        if player_id != self.current_player_id
            || self.game_over_emitted
            || before < 0
            || before.checked_add(1) != Some(count)
            || self.play_stack.len() != 1
        {
            return;
        }
        let Some(root) = self
            .play_stack
            .first_mut()
            .filter(|root| root.actor_controller == player_id && root.hero_power_effect_finished)
        else {
            return;
        };
        root.hero_power_effect_finished = false;
        let Some(secret_action) = self.secret_action() else {
            return;
        };
        self.emit(PowerEvent::HeroPowerUsed {
            player_id,
            secret_action: Some(secret_action),
        });
    }

    /// 白名单卡牌（[`POWER_BLOCK_END_CARD_IDS`]）的 POWER 块结束：
    /// 带块开始时发起者的控制者、`BLOCK_START` 的 `Target=` 实体与该控制者手牌此刻的站位快照。
    /// 卡号按块结束时的实体表取（块内揭示的身份也算）。战棋不发。
    pub(super) fn emit_power_block_end(&mut self, frame: &PlayFrame) {
        if frame.block_type != BlockType::Power || self.is_bg() {
            return;
        }
        let card_id = self.card_id_of(frame.entity_id);
        self.finish_dark_gift_power(frame, &card_id);
        if !POWER_BLOCK_END_CARD_IDS.contains(&card_id.as_str()) {
            return;
        }
        let hand_positions = self.hand_positions_of(frame.actor_controller);
        self.emit(PowerEvent::PowerBlockEnd {
            entity_id: frame.entity_id,
            card_id,
            controller: frame.actor_controller,
            target_entity_id: frame.target_entity_id.filter(|id| *id > 0),
            hand_positions,
        });
    }

    fn finish_dark_gift_power(&mut self, frame: &PlayFrame, face: &str) {
        if let Some(proxy) = &frame.card().dark_gift {
            let Some(target) = proxy.linked_target else {
                return;
            };
            let mut matching = proxy.effects.iter().filter(|(_, host, _)| *host == target);
            if let (Some((effect, _, card_id)), None) = (matching.next(), matching.next()) {
                if matches!(self.tag_of(target, "ZONE"), Some("HAND" | "DECK"))
                    && self.controller_of(target) == frame.actor_controller
                {
                    self.emit(PowerEvent::DarkGiftGranted {
                        target,
                        effect: *effect,
                        card_id: card_id.clone(),
                        controller: frame.actor_controller,
                    });
                }
            }
            return;
        }
        let Some(parent) = self.play_stack.last() else {
            return;
        };
        if parent.card().dark_gift.is_none()
            || frame.actor_controller <= 0
            || parent.actor_controller != frame.actor_controller
            || self.tag_int(frame.entity_id, "CREATOR") != parent.entity_id
            || self.tag_int(frame.entity_id, "IS_NIGHTMARE_BONUS") != 1
            || self.tag_of(frame.entity_id, "CARDTYPE") != Some("SPELL")
            || face.is_empty()
        {
            return;
        }
        let target = self.tag_int(frame.entity_id, "TAG_SCRIPT_DATA_NUM_1");
        if let Some(proxy) = self
            .play_stack
            .last_mut()
            .and_then(PlayFrame::card_opt_mut)
            .and_then(|c| c.dark_gift.as_mut())
        {
            if target > 0
                && !proxy
                    .effects
                    .iter()
                    .any(|(id, _, _)| *id == frame.entity_id)
            {
                proxy
                    .effects
                    .push((frame.entity_id, target, face.to_owned()));
            }
        }
    }

    /// 某控制者手牌各实体当前的 `(实体 id, ZONE_POSITION)`（取解析器实体表，不取 tracker），
    /// 按站位、实体 id 排序；站位缺失或畸形记 0。塔雅类「先打出再算位置」的坑：这里的站位是
    /// 块结束时的，不是打出前的。
    pub(super) fn hand_positions_of(&self, controller: i64) -> Vec<(i64, i64)> {
        let mut out: Vec<(i64, i64)> = self
            .entities
            .iter()
            .filter(|(_, e)| {
                e.tags.get("ZONE").is_some_and(|z| z == "HAND")
                    && e.tags
                        .get("CONTROLLER")
                        .is_some_and(|c| int_or_zero(c) == controller)
            })
            .map(|(id, e)| {
                let position = e
                    .tags
                    .get("ZONE_POSITION")
                    .and_then(|v| strict_int(v))
                    .unwrap_or(0);
                (*id, position)
            })
            .collect();
        out.sort_unstable_by_key(|&(id, position)| (position, id));
        out
    }

    /// `SUB_SPELL_START` / `Targets[i] = …` / `SUB_SPELL_END`。这些行
    /// 一直只用来关闭当前实体定义块（照旧）；现在另记特效栈，`SUB_SPELL_END` 时按白名单 prefab 发
    /// [`PowerEvent::SubSpellEnd`]。认领了这一行返回 `true`；`Source = …` 行不认领（`SUB_SPELL_START`
    /// 已带 `Source=`），照旧走「其他行」。
    pub(super) fn handle_sub_spell_line(&mut self, t: &str) -> bool {
        if let Some(m) = RE_SUB_SPELL_START.captures(t) {
            self.close_pending();
            self.open_sub_spell(&m[1], &m[2], m[3].parse().ok());
            return true;
        }
        if t == "SUB_SPELL_END" {
            self.close_pending();
            self.close_sub_spell();
            return true;
        }
        if let Some(reference) = t.strip_prefix("Source = ") {
            if let Some(frame) = self.sub_spells.last_mut() {
                if Self::ref_entity_id(reference) != Some(frame.source_entity_id) {
                    frame.expected_targets = None;
                }
            }
        }
        if let Some(m) = RE_SUB_SPELL_TARGET.captures(t) {
            self.close_pending();
            let target = Self::ref_entity_id(&m[2]).filter(|id| *id > 0);
            if let Some(frame) = self.sub_spells.last_mut() {
                if target.is_none() || m[1].parse::<usize>().ok() != Some(frame.targets.len()) {
                    frame.expected_targets = None;
                }
                if let Some(id) = target {
                    frame.targets.push(id);
                }
            }
            return true;
        }
        false
    }

    /// 入栈一段特效：prefab 取 `SpellPrefabGUID=` 冒号前；`Source=0` 时用所在块的发起实体
    /// （不在块内则为 0）。只读引用里的 id，不回写实体表。
    pub(super) fn open_sub_spell(
        &mut self,
        prefab_guid: &str,
        source: &str,
        expected_targets: Option<usize>,
    ) {
        let prefab = prefab_guid
            .split_once(':')
            .map_or(prefab_guid, |(prefab, _)| prefab);
        let source_entity_id = Self::ref_entity_id(source)
            .filter(|id| *id > 0)
            .or_else(|| self.play_stack.last().map(|b| b.entity_id))
            .filter(|id| *id > 0)
            .unwrap_or(0);
        if self.sub_spells.len() >= MAX_SUB_SPELL_STACK {
            self.sub_spells.remove(0);
        }
        let scion_pick = SCION_RUNE_PREFABS
            .contains(&prefab)
            .then(|| {
                let block = self.play_stack.iter().rfind(|block| {
                    matches!(block.block_type, BlockType::Power | BlockType::Trigger)
                })?;
                (block.entity_id == source_entity_id)
                    .then_some(block.card().scion_pick)
                    .flatten()
            })
            .flatten();
        let shatter_pair = if prefab == SHATTER_RECOMBINE && source_entity_id > 0 {
            self.play_stack
                .last_mut()
                .and_then(PlayFrame::card_opt_mut)
                .and_then(|c| c.shatter_pair.take())
        } else {
            None
        };
        self.sub_spells.push(SubSpellFrame {
            prefab: prefab.to_owned(),
            source_entity_id,
            depth: self.play_stack.len(),
            expected_targets,
            scion_pick,
            excavate_tier: None,
            shatter_pair,
            targets: Vec::new(),
            history_targets: None,
        });
    }

    /// `SUB_SPELL_END`：出栈；白名单 prefab（[`SUB_SPELL_PREFABS`]）发事件，来源卡号与控制者按此刻
    /// 的实体表取（来源为 0 时卡号空、控制者 0，仍然发出，由消费侧决定）。战棋不发。
    pub(super) fn close_sub_spell(&mut self) {
        let Some(frame) = self.sub_spells.pop() else {
            return;
        };
        if frame.prefab == IRIDA_SEND && !self.is_bg() && frame.depth == self.play_stack.len() {
            if let Some(block) = self.play_stack.last_mut().filter(|block| {
                block.block_type == BlockType::Power
                    && block.entity_id == frame.source_entity_id
                    && block.actor_controller > 0
            }) {
                block.card_mut().irida_void = true;
            }
        }
        if frame.prefab == SHATTER_HIDE_PAIR
            && !self.is_bg()
            && frame.depth == self.play_stack.len()
        {
            if let [first, second] = frame.targets.as_slice() {
                let controller = self.controller_of(*first);
                let pair = *first != *second
                    && controller > 0
                    && [*first, *second].into_iter().all(|id| {
                        self.controller_of(id) == controller
                            && self.tag_int(id, "SHATTERED") == 1
                            && self.tag_of(id, "ZONE") == Some("SETASIDE")
                    });
                if let Some(block) = self.play_stack.last_mut().filter(|block| {
                    block.block_type == BlockType::Trigger
                        && block.entity_id == frame.source_entity_id
                        && [*first, *second].contains(&block.entity_id)
                }) {
                    if let Some(shatter) = pair.then_some([*first, *second]) {
                        block.card_mut().shatter_pair = Some(shatter);
                    } else if let Some(card) = block.card_opt_mut() {
                        card.shatter_pair = None;
                    }
                }
            }
        }
        if self.is_bg() {
            return;
        }
        let source = frame.source_entity_id;
        // Both cards grant a boon to friendly Bwonsamdi. Zandalar's damage
        // targets enemies, and neither card identifies its own source as the recipient.
        let boon_target = match frame.targets.as_slice() {
            &[target]
                if frame.expected_targets == Some(1)
                    && target != source
                    && crate::card_id::grants_bwonsamdi_boon(self.card_id_str(source))
                    && frame.depth == self.play_stack.len()
                    && self.play_stack.last().is_some_and(|b| {
                        b.block_type == BlockType::Power && b.entity_id == source
                    })
                    && !self.in_game_reset()
                    && self.controller_of(source) > 0
                    && self.controller_of(target) == self.controller_of(source)
                    && (self.tag_of(target, "ZONE") == Some("HAND")
                        || (self.tag_of(target, "ZONE") == Some("PLAY")
                            && self.tag_of(target, "CARDTYPE") == Some("MINION")))
                    && matches!(self.card_id_str(target), "" | crate::card_id::BWONSAMDI) =>
            {
                Some(target)
            }
            _ => None,
        };
        if boon_target.is_none() && !SUB_SPELL_PREFABS.contains(&frame.prefab.as_str()) {
            return;
        }
        let source_card_id = self.card_id_of(source);
        let controller = self.controller_of(source);
        if frame.prefab == CHEESE_UPGRADE
            && (source_card_id != crate::card_id::DELICIOUS_CHEESE
                || controller <= 0
                || controller != self.current_player_id
                || self.last_turn <= 0
                || self.tag_of(source, "ZONE") != Some("HAND")
                || frame.targets.as_slice() != [source]
                || frame.depth != self.play_stack.len()
                || !self.play_stack.last().is_some_and(|block| {
                    block.block_type == BlockType::Trigger && block.entity_id == source
                })
                || self.in_game_reset())
        {
            return;
        }
        let targets = if frame.prefab == ARCANOMICON_SPAWN {
            let Some(targets) = frame.history_targets else {
                return;
            };
            if source_card_id != crate::card_id::ARCANOMICON
                || controller <= 0
                || frame.depth != self.play_stack.len()
                || !self.play_stack.last().is_some_and(|block| {
                    block.block_type == BlockType::Power && block.entity_id == source
                })
                || self.in_game_reset()
                || targets.len() != 3
                || targets.iter().all(|&id| id == 0)
                || targets.iter().enumerate().any(|(index, &id)| {
                    let card = self.card_id_str(id);
                    id > 0
                        && (targets[..index].contains(&id)
                            || self.tag_of(id, "ZONE") != Some("HAND")
                            || self.controller_of(id) != controller
                            || self.tag_int(id, "DISPLAYED_CREATOR") != source
                            || (!card.is_empty()
                                && card != crate::card_id::ARCANOMICON_LEYLINES[index]))
                })
            {
                return;
            }
            targets
        } else {
            frame.targets
        };
        let aya_coin_batch = if frame.prefab == AYA_COIN_TRANSFORM_PREFAB
            && crate::card_id::strip_set_prefix(&source_card_id) == crate::card_id::AYA
            && !self.in_game_reset()
        {
            self.play_stack
                .iter()
                .take(frame.depth)
                .rfind(|block| {
                    block.entity_id == source
                        && matches!(block.block_type, BlockType::Power | BlockType::Trigger)
                })
                .map(|block| block.seq)
        } else {
            None
        };
        let result_entity_id = boon_target.or_else(|| {
            frame.scion_pick.filter(|&pick| {
                self.tag_of(pick, "ZONE") == Some("HAND")
                    && self.tag_int(pick, "DISPLAYED_CREATOR") == source
                    && self.controller_of(pick) == self.controller_of(source)
            })
        });
        self.emit(PowerEvent::SubSpellEnd {
            prefab: frame.prefab,
            source_entity_id: source,
            source_card_id,
            controller,
            targets,
            result_entity_id,
            aya_coin_batch,
        });
    }

    fn shatter_move(&self, id: i64) -> Option<crate::events::ShatterMove> {
        use crate::events::ShatterMove;
        if self.is_bg() || self.tag_of(id, "ZONE") != Some("HAND") {
            return None;
        }
        let frame = self.sub_spells.last()?;
        if frame.depth != self.play_stack.len() {
            return None;
        }
        let source = frame.source_entity_id;
        match frame.prefab.as_str() {
            SHATTER_SPLIT
                if source != id
                    && self.tag_int(id, "SHATTERED") == 1
                    && self.controller_of(id) > 0
                    && self.controller_of(id) == self.controller_of(source) =>
            {
                let card = self.card_id_of(source);
                let displayed = self.card_id_of(self.tag_int(source, "DISPLAYED_CREATOR"));
                Some(ShatterMove::Split {
                    parent_card_id: (!card.is_empty()).then_some(card),
                    parent_creator_card_id: (!displayed.is_empty())
                        .then_some(displayed)
                        .or_else(|| self.creator_card_id_of(source)),
                })
            }
            SHATTER_RECOMBINE if source == id && frame.targets.as_slice() == [id] => {
                Some(ShatterMove::Recombined {
                    pieces: frame.shatter_pair,
                })
            }
            _ => None,
        }
    }

    fn healing_is_modified(&self, controller: i64, player: i64, hero: i64) -> bool {
        let has_modifier = |id| {
            [
                "ALL_HEALING_DOUBLE",
                "1058",
                "CURRENT_HEALING_POWER",
                "2333",
                "HEALING_DOES_DAMAGE",
                "326",
            ]
            .iter()
            .any(|tag| self.tag_int(id, tag) != 0)
        };
        has_modifier(player)
            || has_modifier(hero)
            || self.entities.iter().any(|(&id, entity)| {
                entity.tags.get("ZONE").is_some_and(|zone| zone == "PLAY")
                    && self.controller_of(id) == controller
                    && self.tag_int(id, "SILENCED") == 0
                    && self.tag_int(id, "DORMANT") == 0
                    && (crate::card_id::strip_set_prefix(&entity.card_id) == "BOT_236"
                        || has_modifier(id))
            })
    }

    /// `META_DATA` 头行与随后的 `Info[i]` 行（头行给出 InfoCount，用有界计数器接住）：
    /// 构筑 DAMAGE 的实际伤害量（已含护甲吸收）与受击目标；JOUST 双方各亮一张牌库牌（牌库身份的一条来源）。
    /// 认领了这一行返回 `true`。
    pub(super) fn handle_meta_line(&mut self, t: &str) -> bool {
        if let Some(meta) = RE_META_DATA.captures(t) {
            self.close_pending();
            self.damage_meta_targets.clear();
            let count = js_parse_int(&meta[3]).unwrap_or(0).clamp(0, 16);
            if let Some(frame) = self.sub_spells.last_mut().filter(|frame| {
                frame.prefab == ARCANOMICON_SPAWN && frame.depth == self.play_stack.len()
            }) {
                if &meta[1] == "HISTORY_TARGET" {
                    frame.history_targets = (count == 3).then(Vec::new);
                } else if frame
                    .history_targets
                    .as_ref()
                    .is_some_and(|targets| targets.len() < 3)
                {
                    frame.history_targets = None;
                }
            }
            // 伤害量畸形时不当 0，这次伤害不计
            self.pending_damage_meta = (&meta[1] == "DAMAGE" && count > 0 && !self.is_bg())
                .then(|| strict_int(&meta[2]))
                .flatten()
                .map(|amount| (amount, count, count == 1));
            if let Some(ivory) = self
                .play_stack
                .last_mut()
                .and_then(PlayFrame::card_opt_mut)
                .and_then(|c| c.ivory_discovery.as_mut())
            {
                if ivory.pending_amount.take().is_some() {
                    ivory.ambiguous = true;
                }
                if matches!(&meta[1], "HEALING" | "2") {
                    ivory.pending_amount =
                        strict_int(&meta[2]).filter(|&amount| amount > 0 && count == 1);
                    ivory.ambiguous |= ivory.heal.is_some() || ivory.pending_amount.is_none();
                }
            }
            self.pending_joust_infos = if &meta[1] == "JOUST" { count } else { 0 };
            return true;
        }
        if let Some((controller, amount)) = self.play_stack.last_mut().and_then(|frame| {
            let controller = frame.actor_controller;
            Some((
                controller,
                frame
                    .card_opt_mut()?
                    .ivory_discovery
                    .as_mut()?
                    .pending_amount
                    .take()?,
            ))
        }) {
            let target = RE_META_INFO
                .captures(t)
                .filter(|info| &info[1] == "0")
                .and_then(|info| self.resolve_ref(&info[2]));
            let heal = target.and_then(|hero| {
                let player = self.players.get(&controller)?.entity_id;
                if self.tag_int(player, "HERO_ENTITY") != hero
                    || self.controller_of(hero) != controller
                    || self.tag_of(hero, "CARDTYPE") != Some("HERO")
                {
                    return None;
                }
                if self.healing_is_modified(controller, player, hero) {
                    return None;
                }
                Some((hero, amount, strict_int(self.tag_of(hero, "DAMAGE")?)?))
            });
            if let Some(ivory) = self
                .play_stack
                .last_mut()
                .and_then(PlayFrame::card_opt_mut)
                .and_then(|c| c.ivory_discovery.as_mut())
            {
                ivory.heal = heal;
                ivory.ambiguous |= heal.is_none();
            }
            if target.is_some() {
                return true;
            }
        }
        if let Some(frame) = self
            .sub_spells
            .last_mut()
            .filter(|frame| frame.depth == self.play_stack.len())
        {
            if let Some(targets) = frame
                .history_targets
                .as_mut()
                .filter(|targets| targets.len() < 3)
            {
                if let Some(info) = RE_META_INFO.captures(t) {
                    let id = strict_int(&info[2]).filter(|&id| id >= 0);
                    if let Some(id) =
                        id.filter(|_| strict_int(&info[1]) == Some(targets.len() as i64))
                    {
                        targets.push(id);
                        return true;
                    }
                }
                frame.history_targets = None;
            }
        }
        if let Some((amount, remaining, single)) = self.pending_damage_meta {
            if let Some(info) = RE_META_INFO.captures(t) {
                self.pending_damage_meta =
                    (remaining > 1).then_some((amount, remaining - 1, single));
                if let Some(id) = self.resolve_ref(&info[2]) {
                    if self.damage_meta_targets.insert(id) {
                        self.emit_damage_taken(id, amount, single);
                    }
                }
                return true;
            }
            self.pending_damage_meta = None;
        }
        if self.pending_joust_infos > 0 {
            if let Some(info) = RE_META_INFO.captures(t) {
                self.pending_joust_infos -= 1;
                self.emit_joust(&info[2]);
                return true;
            }
            self.pending_joust_infos = 0;
        }
        false
    }

    pub(super) fn emit_joust(&mut self, raw_ref: &str) {
        let entity = self.resolve_ref(raw_ref);
        let card_id = RE_REF_BRACKET_CARD
            .captures(raw_ref)
            .map(|c| c[1].to_owned())
            .filter(|c| !c.is_empty())
            .or_else(|| {
                entity
                    .map(|id| self.card_id_of(id))
                    .filter(|c| !c.is_empty())
            });
        if let (Some(id), Some(card_id)) = (entity, card_id) {
            let ev = PowerEvent::Joust {
                entity_id: id,
                card_id,
                controller: self.tag_int(id, "CONTROLLER"),
                zone: self.tag_str(id, "ZONE"),
            };
            self.emit(ev);
        }
    }
}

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

    fn dark_gift_creator(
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

    fn dark_gift_parent(&self, result: i64, proxy: i64) -> Option<crate::events::OriginCreator> {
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
    fn dark_gift_deck_drawer(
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

    fn dark_gift_hand_play(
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

    fn ectoplasm_birth(&self, entity: i64) -> Option<Box<crate::events::EctoplasmBirth>> {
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

    fn informant_outcome(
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

    fn gallywix_result(&self, entity: i64) -> Option<crate::events::GallywixBirth> {
        use crate::card_id::{strip_set_prefix, GALLYWIX, GALLYWIX_COIN};
        use crate::events::GallywixBirth;

        let (trigger, parents) = self.play_stack.split_last()?;
        let source = trigger.entity_id;
        let owner = trigger.actor_controller;
        if trigger.block_type != BlockType::Trigger
            || owner <= 0
            || source == entity
            || self.controller_of(source) != owner
            || self.tag_of(source, "ZONE") != Some("PLAY")
            || strip_set_prefix(self.card_id_str(source)) != GALLYWIX
        {
            return None;
        }
        let index = parents
            .iter()
            .rposition(|block| block.block_type == BlockType::Play)?;
        let cast = &parents[index];
        let caster = cast.actor_controller;
        let spell = self.card_id_str(cast.entity_id);
        if caster <= 0
            || caster == owner
            || !cast.root_hand_play
            || cast.counted_play_countered
            || self.tag_int(cast.entity_id, "COUNTERED") != 0
            || spell.is_empty()
            || strip_set_prefix(spell) == GALLYWIX_COIN
            || self.tag_of(cast.entity_id, "CARDTYPE") != Some("SPELL")
            || !matches!(
                self.tag_of(cast.entity_id, "ZONE"),
                Some("PLAY" | "GRAVEYARD")
            )
            || parents[index + 1..].iter().any(|block| {
                block.block_type != BlockType::Power
                    || block.entity_id != cast.entity_id
                    || block.actor_controller != caster
            })
        {
            return None;
        }
        let copied_from = self.tag_int(entity, "COPIED_FROM_ENTITY_ID");
        let recipient = self.controller_of(entity);
        if recipient == owner && (copied_from == 0 || copied_from == cast.entity_id) {
            Some(GallywixBirth {
                card_id: spell.to_owned(),
                copied_from: Some(NonZeroI64::new(cast.entity_id)?),
            })
        } else if recipient == caster && copied_from == 0 {
            Some(GallywixBirth {
                card_id: GALLYWIX_COIN.to_owned(),
                copied_from: None,
            })
        } else {
            None
        }
    }

    fn orion_trigger(&self, controller: i64) -> Option<&PlayFrame> {
        self.play_stack.last().filter(|frame| {
            frame.block_type == BlockType::Trigger
                && controller > 0
                && frame.actor_controller == controller
                && crate::card_id::strip_set_prefix(self.card_id_str(frame.entity_id))
                    == crate::card_id::ORION_MANSION_MANAGER
        })
    }

    fn observe_deck_cast(
        &mut self,
        id: i64,
        controller: i64,
        from: &str,
        to: &str,
    ) -> Option<crate::events::DeckCastAction> {
        use crate::card_id::{
            casts_from_deck_on_trigger, casts_secret_from_deck, strip_set_prefix,
        };
        use crate::events::DeckCastAction;

        if self.is_bg() || controller <= 0 || self.in_game_reset() {
            return None;
        }
        let effect = self.play_stack.last().filter(|frame| {
            matches!(frame.block_type, BlockType::Power | BlockType::Trigger)
                && frame.actor_controller == controller
                && frame.entity_id != id
        })?;
        let source = effect.entity_id;
        let source_id = strip_set_prefix(self.card_id_str(source));
        let shred = crate::card_id::casts_shred_of_time_from_deck(source_id);
        let secret_only = casts_secret_from_deck(source_id);
        let action = if casts_from_deck_on_trigger(source_id) {
            let trigger = self
                .play_stack
                .iter()
                .rfind(|frame| frame.block_type == BlockType::Trigger)?;
            if trigger.entity_id != source || trigger.actor_controller != controller {
                return None;
            }
            DeckCastAction::Trigger(NonZeroI64::new(trigger.seq)?)
        } else {
            if !shred && !secret_only && source_id != crate::card_id::VIOLET_TREASUREGILL {
                return None;
            }
            let play = self
                .play_stack
                .iter()
                .rfind(|frame| frame.block_type == BlockType::Play)?;
            if effect.block_type != BlockType::Power
                || play.entity_id != source
                || play.actor_controller != controller
            {
                return None;
            }
            DeckCastAction::Play(NonZeroI64::new(play.seq)?)
        };
        let card_id = self.card_id_str(id);
        let is_shred = card_id == crate::card_id::SHRED_OF_TIME;
        let displayed = self.tag_int(id, "DISPLAYED_CREATOR");
        // The dragons consume a deck entity and cast a newly revealed spell
        // in the same battlecry. Treasuregill casts the original deck entity.
        let shred_proxy = shred
            && is_shred
            && matches!(from, "SETASIDE" | "CREATED")
            && to == "PLAY"
            && self.tag_int(id, "CREATOR") == source
            && (displayed == 0 || displayed == source);
        let track_extraction = !shred || card_id.is_empty() || is_shred;
        let frame = self.play_stack.last_mut()?;
        if from == "DECK" && to == "SETASIDE" {
            if track_extraction {
                let entities = &mut frame.card_mut().deck_cast_entities;
                if !entities.contains(&id) {
                    entities.push(id);
                }
            }
            return None;
        }
        let extracted = from == "SETASIDE" && frame.card().deck_cast_entities.contains(&id);
        if let Some(card) = frame.card_opt_mut() {
            card.deck_cast_entities.retain(|entity| *entity != id);
        }
        if shred {
            let proxy = shred_proxy && frame.card().deck_cast_entities.len() == 1;
            if proxy {
                if let Some(card) = frame.card_opt_mut() {
                    card.deck_cast_entities.clear();
                }
            }
            return (proxy || (is_shred && to == "PLAY" && (from == "DECK" || extracted)))
                .then_some(action);
        }
        let cast_zone = to == "SECRET" || (to == "PLAY" && !secret_only);
        (cast_zone && (from == "DECK" || extracted)).then_some(action)
    }

    fn observe_drawn_spell_shuffle(&mut self, id: i64, controller: i64, from: &str, to: &str) {
        if !self.play_stack.last().is_some_and(|frame| {
            frame.card().drawn_spell_shuffle.is_some()
                && frame.actor_controller == controller
                && controller > 0
                && frame.entity_id != id
        }) {
            return;
        }
        let selected = from == "SETASIDE" && to == "HAND";
        let copy = matches!(from, "CREATED" | "SETASIDE") && to == "DECK";
        if !selected && !copy {
            return;
        }
        let Some(batch) = self
            .play_stack
            .last_mut()
            .and_then(PlayFrame::card_opt_mut)
            .and_then(|c| c.drawn_spell_shuffle.as_mut())
        else {
            return;
        };
        if selected {
            batch.ambiguous |= batch.selected.replace(id).is_some_and(|old| old != id);
        }
        if copy && !batch.copies.contains(&id) {
            if batch.copies.len() == 2 {
                batch.ambiguous = true;
            } else {
                batch.copies.push(id);
            }
        }
    }

    fn emit_drawn_spell_copies(&mut self, frame: &PlayFrame) {
        let Some(batch) = frame
            .card()
            .drawn_spell_shuffle
            .as_ref()
            .filter(|batch| !batch.ambiguous)
        else {
            return;
        };
        let source_card = self.card_id_str(frame.entity_id);
        let Some(play) = self
            .play_stack
            .iter()
            .rfind(|play| play.block_type == BlockType::Play)
        else {
            return;
        };
        if play.entity_id != frame.entity_id
            || play.actor_controller != frame.actor_controller
            || self.in_game_reset()
        {
            return;
        }
        let fixed = crate::card_id::tripwire_product(source_card);
        let card_id = if let Some(fixed) = fixed {
            fixed
        } else {
            let Some(selected) = batch.selected else {
                return;
            };
            if source_card != crate::card_id::RUNIC_ADORNMENT
                || self.tag_of(selected, "ZONE") != Some("HAND")
                || self.tag_of(selected, "CARDTYPE") != Some("SPELL")
                || self.controller_of(selected) != frame.actor_controller
                || !self.is_drawn_spell_product(selected, frame.entity_id)
            {
                return;
            }
            self.card_id_str(selected)
        };
        if card_id.is_empty() {
            return;
        }
        let Some(play_seq) = NonZeroI64::new(play.seq) else {
            return;
        };
        let entities: Vec<_> = batch
            .copies
            .iter()
            .copied()
            .filter(|&id| {
                self.tag_of(id, "ZONE") == Some("DECK")
                    && self.controller_of(id) == frame.actor_controller
                    && (self.tag_of(id, "CASTS_WHEN_DRAWN") == Some("1")
                        || self.tag_of(id, "1077") == Some("1"))
                    && (self.card_id_str(id) == card_id
                        || fixed.is_none() && self.card_id_str(id).is_empty())
                    && self.is_drawn_spell_product(id, frame.entity_id)
            })
            .collect();
        if !entities.is_empty() {
            self.emit(PowerEvent::DrawnSpellCopies {
                controller: frame.actor_controller,
                source_entity_id: frame.entity_id,
                source_card_id: source_card.to_owned(),
                play_seq,
                card_id: card_id.to_owned(),
                entities,
            });
        }
    }

    fn is_drawn_spell_product(&self, entity: i64, source: i64) -> bool {
        self.origin_observation(entity).is_some_and(|origin| {
            let refs = origin.creator.iter().chain(origin.displayed_creator.iter());
            !origin.identity_changed
                && refs.clone().any(|c| c.entity_id == source)
                && refs
                    .filter(|c| c.entity_id > 0)
                    .all(|c| c.entity_id == source)
        })
    }

    fn note_noxious_bribe_hand_entry(&mut self, id: i64) {
        let Some(frame) = self.play_stack.last() else {
            return;
        };
        if frame.block_type != BlockType::Power
            || self.card_id_str(frame.entity_id) != crate::card_id::NOXIOUS_BRIBE
        {
            return;
        }
        if let Some(frame) = self.play_stack.last_mut() {
            let entries = &mut frame.card_mut().bribe_hand_entries;
            if !entries.contains(&id) {
                entries.push(id);
            }
        }
    }

    fn emit_noxious_bribe_copy(&mut self, frame: &PlayFrame) {
        let local = self.local_player_id;
        let bribe_entries = &frame.card().bribe_hand_entries;
        if bribe_entries.is_empty()
            || local <= 0
            || frame.actor_controller <= 0
            || self.card_id_str(frame.entity_id) != crate::card_id::NOXIOUS_BRIBE
        {
            return;
        }
        let source = frame.entity_id;
        let mut products = bribe_entries.iter().copied().filter(|&id| {
            self.tag_of(id, "ZONE") == Some("HAND") && self.is_noxious_bribe_product(id, source)
        });
        let Some(first) = products.next() else { return };
        let second = products.next();
        if products.next().is_some() {
            return;
        }
        let Some(second) = second else {
            if frame.actor_controller != local && self.controller_of(first) == local {
                self.defer_linked_noxious_bribe_copy(first, source, frame.actor_controller);
            }
            return;
        };
        let (visible, hidden) = if self.controller_of(first) == local {
            (first, second)
        } else {
            (second, first)
        };
        let controller = self.controller_of(hidden);
        let card_id = self.card_id_str(visible);
        if self.controller_of(visible) != local
            || controller <= 0
            || controller == local
            || card_id.is_empty()
            || !self.card_id_str(hidden).is_empty()
        {
            return;
        }
        // The local pick and its plain gift can lack a copy tag. The enemy's
        // hidden pick requires the explicit link from the visible gift.
        let linked = if frame.actor_controller == local {
            let copied_from = self.tag_int(hidden, "COPIED_FROM_ENTITY_ID");
            copied_from == 0 || copied_from == visible
        } else {
            frame.actor_controller == controller
                && self.tag_int(visible, "COPIED_FROM_ENTITY_ID") == hidden
        };
        if linked {
            self.emit(PowerEvent::NoxiousBribeCopy {
                entity_id: hidden,
                controller,
                source_entity_id: frame.entity_id,
                card_id: card_id.to_owned(),
            });
        }
    }

    fn is_noxious_bribe_product(&self, id: i64, source: i64) -> bool {
        let Some(entity) = self.entities.get(&id) else {
            return false;
        };
        let origin = &entity.origin;
        let refs = origin.creator.iter().chain(origin.displayed_creator.iter());
        self.tag_of(id, "CARDTYPE") != Some("ENCHANTMENT")
            && self.card_id_str(id) != "JAIL_861e"
            && origin.definition == crate::events::OriginDefinition::LiveCreationObserved
            && origin.initial_controller == Some(self.controller_of(id))
            && !origin.identity_changed
            && origin.forged != Some(true)
            && refs.clone().any(|creator| creator.entity_id == source)
            && refs
                .filter(|creator| creator.entity_id > 0)
                .all(|creator| creator.entity_id == source)
    }

    fn defer_linked_noxious_bribe_copy(&mut self, gift: i64, source: i64, controller: i64) {
        let hidden = self.tag_int(gift, "COPIED_FROM_ENTITY_ID");
        let card_id = self.card_id_str(gift);
        let current_owner = self.controller_of(hidden);
        if hidden <= 0
            || hidden == gift
            || hidden == source
            || card_id.is_empty()
            || !self.card_id_str(hidden).is_empty()
            || self
                .tag_of(hidden, "ZONE")
                .is_some_and(|zone| zone != "SETASIDE")
            || current_owner != 0 && current_owner != controller
        {
            return;
        }
        self.pending_bribe_copies.insert(
            hidden,
            PendingNoxiousBribeCopy {
                source,
                controller,
                gift,
                card_id: card_id.to_owned(),
            },
        );
    }

    fn finish_linked_noxious_bribe_copy(&mut self, hidden: i64, copy: PendingNoxiousBribeCopy) {
        if self.controller_of(hidden) != copy.controller
            || copy.controller == self.local_player_id
            || !self.card_id_str(hidden).is_empty()
            || !self.is_noxious_bribe_product(hidden, copy.source)
            || self.controller_of(copy.gift) != self.local_player_id
            || self.tag_of(copy.gift, "ZONE") != Some("HAND")
            || self.tag_int(copy.gift, "COPIED_FROM_ENTITY_ID") != hidden
            || self.card_id_str(copy.gift) != copy.card_id
            || !self.is_noxious_bribe_product(copy.gift, copy.source)
        {
            return;
        }
        self.emit(PowerEvent::NoxiousBribeCopy {
            entity_id: hidden,
            controller: copy.controller,
            source_entity_id: copy.source,
            card_id: copy.card_id,
        });
    }

    fn emit_drawn_spell_cast(&mut self, frame: &PlayFrame) {
        let Some(card_id) = frame.card().drawn_spell.as_ref() else {
            return;
        };
        let id = frame.entity_id;
        if self.controller_of(id) != frame.actor_controller
            || (!self.card_id_str(id).is_empty() && self.card_id_str(id) != card_id)
            || self.tag_int(id, "COUNTER") != 0
        {
            return;
        }
        let Some(origin) = self.origin_observation(id) else {
            return;
        };
        let mut creators = origin
            .creator
            .iter()
            .chain(origin.displayed_creator.iter())
            .map(|creator| creator.entity_id)
            .filter(|&creator| creator > 0);
        let creator_entity_id = creators.next().filter(|source| {
            !origin.identity_changed && creators.all(|creator| creator == *source)
        });
        self.emit(PowerEvent::DrawnSpellCast {
            entity_id: id,
            controller: frame.actor_controller,
            card_id: card_id.clone(),
            creator_entity_id,
        });
    }

    fn observe_icebelt_zone(
        &mut self,
        id: i64,
        controller: i64,
        from: &str,
        to: &str,
        uncertain: bool,
    ) {
        let direct = self.play_stack.len() == 2;
        let Some(frame) = self.play_stack.get_mut(1) else {
            return;
        };
        let frame_actor_controller = frame.actor_controller;
        let frame_entity_id = frame.entity_id;
        let Some(cry) = frame.card_opt_mut().and_then(|c| c.icebelt.as_mut()) else {
            return;
        };
        if cry.draws.contains(&id) && (uncertain || (from == "HAND" && to != "HAND")) {
            cry.incomplete = true;
        }
        if !direct || frame_actor_controller != controller {
            return;
        }
        if uncertain {
            cry.incomplete = true;
        } else if from == "DECK" && to != "DECK" {
            if to == "HAND" && cry.draws.len() < 2 && !cry.draws.contains(&id) {
                cry.draws.push(id);
            } else {
                cry.incomplete = true;
            }
        } else if to == "PLAY"
            && matches!(from, "CREATED" | "SETASIDE")
            && self.entities.get(&id).is_some_and(|e| {
                matches!(e.card_id.as_str(), "CORE_CS2_033" | "CS2_033")
                    && !e.origin.identity_changed
                    && e.origin
                        .creator
                        .as_ref()
                        .is_some_and(|c| c.entity_id == frame_entity_id)
                    && e.origin
                        .displayed_creator
                        .as_ref()
                        .is_none_or(|c| c.entity_id == 0 || c.entity_id == frame_entity_id)
            })
        {
            if cry.draws.is_empty() {
                cry.incomplete = true;
            } else {
                cry.water_summoned = true;
            }
        }
    }

    fn printed_icebelt(&self, id: i64) -> bool {
        self.card_id_str(id) == "BE_270"
            && self.tag_of(id, "ZONE") == Some("PLAY")
            && [
                "CRAFTABLE_FIRST_HALF_DBID",
                "CRAFTABLE_SECOND_HALF_DBID",
                "ASSEMBLED_MINION",
            ]
            .iter()
            .all(|tag| self.tag_of(id, tag).is_none_or(|v| v == "0"))
    }

    fn finish_icebelt(&mut self, frame: &PlayFrame, cry: &IcebeltBattlecry) {
        let [a, b] = cry.draws.as_slice() else { return };
        let cards = [*a, *b];
        if cry.incomplete
            || !cry.water_summoned
            || !self.printed_icebelt(frame.entity_id)
            || self.controller_of(frame.entity_id) != frame.actor_controller
            || cards.iter().any(|&id| {
                self.controller_of(id) != frame.actor_controller
                    || self.tag_of(id, "ZONE") != Some("HAND")
                    || self
                        .entities
                        .get(&id)
                        .is_none_or(|e| e.origin.identity_changed)
            })
        {
            return;
        }
        let card_types = cards.map(|id| self.tag_of(id, "CARDTYPE").map(str::to_owned));
        self.emit(PowerEvent::IcebeltDrawPair {
            source: frame.entity_id,
            controller: frame.actor_controller,
            cards,
            card_types,
        });
    }

    fn is_assembled_hand_entry(
        &self,
        result: i64,
        source: i64,
        controller: i64,
        effect: &PlayFrame,
    ) -> bool {
        effect.block_type == BlockType::Power
            && effect.entity_id == source
            && effect.actor_controller == controller
            && controller > 0
            && self.controller_of(result) == controller
            && self.tag_of(result, "ZONE") == Some("HAND")
            && self
                .tag_by_alias(source, &["ASSEMBLE_TARGET", "4694"])
                .and_then(strict_int)
                == Some(result)
            && self.tag_int(result, "DISPLAYED_CREATOR") == source
            && !self.in_game_reset()
    }

    fn assembly_option_compatible(&self, option: i64, pending: PendingAssembly) -> bool {
        self.entities.get(&option).is_some_and(|entity| {
            let owner = self.controller_of(option);
            !entity.origin.identity_changed
                && (owner == 0 || owner == pending.controller)
                && !matches!(
                    self.tag_of(option, "ZONE"),
                    Some("HAND" | "PLAY" | "DECK" | "SECRET")
                )
                && [&entity.origin.creator, &entity.origin.displayed_creator]
                    .into_iter()
                    .flatten()
                    .all(|creator| creator.entity_id == 0 || creator.entity_id == pending.source)
        })
    }

    fn assembly_donor(
        &self,
        selected: i64,
        source: i64,
        controller: i64,
    ) -> Option<crate::events::AssemblyDonor> {
        let origin = &self.entities.get(&selected)?.origin;
        if self.controller_of(selected) != controller
            || origin.creator.as_ref()?.entity_id != source
            || !matches!(
                self.tag_of(selected, "ZONE"),
                Some("SETASIDE" | "GRAVEYARD" | "REMOVEDFROMGAME")
            )
            || origin.identity_changed
            || origin
                .displayed_creator
                .as_ref()
                .is_some_and(|c| c.entity_id != 0 && c.entity_id != source)
        {
            return None;
        }
        let half_value = |tag: &str| self.tag_of(selected, tag).map_or(Some(0), strict_int);
        let (half, value) = match (
            half_value("CRAFTABLE_FIRST_HALF_DBID")?,
            half_value("CRAFTABLE_SECOND_HALF_DBID")?,
        ) {
            (first, 1) if first == 0 || first > 1 => (1, first),
            (1, second) if second == 0 || second > 1 => (2, second),
            _ => return None,
        };
        if value == 0 && self.card_id_str(selected).is_empty() {
            return None;
        }
        Some(crate::events::AssemblyDonor {
            half,
            card_id: self.card_id_of(selected),
            override_dbf: NonZeroI64::new(value),
        })
    }

    /// 清除实体的待发布拼装选项（先只读判空，避免无待发布项时触发 `Arc::make_mut`）。
    pub(super) fn clear_pending_assembly(&mut self, id: i64) {
        if self
            .entities
            .get(&id)
            .is_some_and(|e| e.pending_assembly.is_some())
        {
            if let Some(entity) = self.entity_mut(id) {
                entity.pending_assembly = None;
            }
        }
    }

    pub(super) fn publish_pending_assembly(&mut self, option: i64) {
        let Some(&pending) = self
            .entities
            .get(&option)
            .and_then(|e| e.pending_assembly.as_deref())
        else {
            return;
        };
        if !self.assembly_option_compatible(option, pending)
            || self.synthesized_snapshot_active
            || self.is_bg()
            || self.in_game_reset()
            || self.tag_of(pending.target, "ZONE") != Some("HAND")
            || self.controller_of(pending.target) != pending.controller
            || self.tag_int(pending.target, "DISPLAYED_CREATOR") != pending.source
            || self
                .entities
                .get(&pending.target)
                .is_none_or(|e| e.origin.identity_changed)
        {
            self.clear_pending_assembly(option);
            return;
        }
        // 供体信息尚未齐全时必须保留 pending_assembly，等待后续标签或揭示再次触发发布。
        let Some(donor) = self.assembly_donor(option, pending.source, pending.controller) else {
            return;
        };
        self.clear_pending_assembly(option);
        self.emit(PowerEvent::AssemblyOptionRevealed {
            target: pending.target,
            source: pending.source,
            controller: pending.controller,
            option,
            donor,
        });
    }

    /// Bind effects that require more than the creator's printed card ID.
    fn public_hand_effect_at_birth(
        &self,
        result: i64,
        source: i64,
        controller: i64,
        effect: &PlayFrame,
    ) -> Option<crate::card_id::PublicHandEffect> {
        use crate::card_id::{
            fixed_play_hand_card, PublicHandEffect, BREAKOUT_ARCHITECT, FLAMESPITTER,
            MERITHRA_OF_THE_DREAM, TINKER,
        };

        if effect.entity_id != source
            || effect.actor_controller != controller
            || self.controller_of(result) != controller
            || self.in_game_reset()
        {
            return None;
        }
        let card = self.card_id_str(source);
        if card == crate::card_id::MUROZOND
            && effect.block_type == BlockType::Power
            && self.entities.get(&result).is_some_and(|entity| {
                entity.origin.definition == crate::events::OriginDefinition::LiveCreationObserved
                    && !entity.origin.identity_changed
            })
        {
            return Some(PublicHandEffect::FabledBundle(NonZeroI64::new(effect.seq)));
        }
        if card == crate::card_id::SUNDANCER
            && effect.block_type == BlockType::Trigger
            && controller == self.current_player_id
            && self.tag_of(self.game_entity_id, "STEP") == Some("MAIN_END")
            && self.tag_of(source, "ZONE") == Some("PLAY")
            && [
                "CRAFTABLE_FIRST_HALF_DBID",
                "CRAFTABLE_SECOND_HALF_DBID",
                "ASSEMBLED_MINION",
            ]
            .iter()
            .all(|tag| self.tag_of(source, tag).is_none_or(|value| value == "0"))
            && self
                .tag_of(result, "CARDTYPE")
                .is_none_or(|kind| matches!(kind, "INVALID" | "SPELL"))
            && self.entities.get(&result).is_some_and(|entity| {
                entity.origin.definition == crate::events::OriginDefinition::LiveCreationObserved
                    && !entity.origin.identity_changed
            })
        {
            return Some(PublicHandEffect::Fixed);
        }
        if fixed_play_hand_card(card).is_some()
            && effect.block_type == BlockType::Power
            && self.source_payment_play(source, controller).is_some()
            && self.entities.get(&result).is_some_and(|entity| {
                entity.origin.definition == crate::events::OriginDefinition::LiveCreationObserved
                    && !entity.origin.identity_changed
            })
        {
            return Some(PublicHandEffect::Fixed);
        }
        let product = match (
            crate::card_id::strip_set_prefix(card),
            self.tag_of(result, "CARDTYPE"),
        ) {
            ("ETC_206", None | Some("INVALID" | "SPELL")) => {
                Some(PublicHandEffect::FixedDiscount(1))
            }
            ("GDB_123", Some("MINION")) => Some(PublicHandEffect::FixedDiscount(2)),
            ("GDB_123", Some("SPELL")) => Some(PublicHandEffect::RepeatableSpell),
            (crate::card_id::JADE_GUARDIANS, None | Some("INVALID" | "MINION")) => {
                let pending = self
                    .pending_play_zones
                    .iter()
                    .filter(|play| {
                        let payment = &play.observed.block_ctx;
                        play.from_controller == Some(controller)
                            && play.from != "PLAY"
                            && payment.first_play_zone_seq.is_some()
                            && payment.play_payment_order.is_some()
                            && payment.play_payment == Some(2)
                            && !payment.play_payer_cancelled
                            && self.tag_of(play.entity_id, "CARDTYPE") != Some("HERO_POWER")
                    })
                    .count();
                Some(PublicHandEffect::JadeGuardians {
                    unpublished_payments: pending.min(8) as u8,
                })
            }
            _ => None,
        };
        if let Some(product) = product.filter(|product| {
            effect.block_type == BlockType::Power
                && (matches!(product, PublicHandEffect::JadeGuardians { .. })
                    || self.source_payment_play(source, controller).is_some())
                && self.entities.get(&result).is_some_and(|entity| {
                    entity.origin.definition
                        == crate::events::OriginDefinition::LiveCreationObserved
                        && !entity.origin.identity_changed
                })
        }) {
            return Some(product);
        }
        if card == MERITHRA_OF_THE_DREAM
            && effect.block_type == BlockType::Power
            // An explicit zero is required. Missing or invalid counters cannot confirm readiness.
            && self.tag_of(source, "TAG_SCRIPT_DATA_NUM_1").and_then(strict_int) == Some(0)
            && self.play_stack.iter().rfind(|block| block.block_type == BlockType::Play)
                .is_some_and(|block| block.entity_id == source && block.actor_controller == controller)
            && self.sub_spells.last().is_some_and(|frame| {
                frame.depth == self.play_stack.len()
                    && frame.prefab == MERITHRA_SPAWN_TO_HAND
                    && frame.source_entity_id == source
            })
        {
            return Some(PublicHandEffect::MerithraDiscount);
        }
        if card == BREAKOUT_ARCHITECT
            && effect.block_type == BlockType::Power
            && self.tag_int(source, "ASSEMBLED_MINION") == 0
            && self
                .play_stack
                .iter()
                .rfind(|block| block.block_type == BlockType::Play)
                .is_some_and(|block| {
                    block.entity_id == source && block.actor_controller == controller
                })
        {
            return Some(PublicHandEffect::BreakoutSpell);
        }
        // Tinker's two products use different public signals within the same POWER block.
        let tinker = card == TINKER && effect.block_type == BlockType::Power;
        if self.is_assembled_hand_entry(result, source, controller, effect) {
            return Some(PublicHandEffect::Assembly {
                selected_half: None,
            });
        }
        let animation = self.sub_spells.last().filter(|frame| {
            frame.depth == self.play_stack.len() && frame.prefab == MECH_SPAWN_TO_HAND
        })?;
        let actor = animation.source_entity_id;
        let flamespitter =
            card == FLAMESPITTER && effect.block_type == BlockType::Trigger && actor == source;
        let hero = tinker
            && self.controller_of(actor) == controller
            && self.tag_of(actor, "ZONE") == Some("PLAY")
            && self.tag_of(actor, "CARDTYPE") == Some("HERO");
        (flamespitter || hero).then_some(PublicHandEffect::Overdrive)
    }

    fn attack_pool_pick_at_birth(
        &self,
        id: i64,
        raw_creator: i64,
        effect: Option<&PlayFrame>,
    ) -> Option<crate::events::AttackPoolPick> {
        let shown = self.tag_int(id, "DISPLAYED_CREATOR");
        let exact_creator = if shown > 0 { shown } else { raw_creator };
        let alakir = self
            .sub_spells
            .last()
            .filter(|frame| {
                frame.prefab == ALAKIR_SPAWN_TO_HAND
                    && frame.depth == self.play_stack.len()
                    && effect.is_some_and(|block| {
                        block.block_type == BlockType::Power
                            && block.entity_id == frame.source_entity_id
                    })
                    && !self.in_game_reset()
            })
            .map(|frame| frame.source_entity_id);
        let source = if exact_creator > 0 {
            exact_creator
        } else {
            alakir?
        };
        let controller = self.controller_of(source);
        if source <= 0 || source == id || controller <= 0 || controller != self.controller_of(id) {
            return None;
        }
        let creator = if alakir == Some(source) {
            let source_id = self.card_id_str(source);
            let alakir_id = crate::card_id::ALAKIR_LORD_OF_STORMS;
            if !source_id.is_empty() && crate::card_id::strip_set_prefix(source_id) != alakir_id {
                return None;
            }
            alakir_id
        } else {
            if self.tag_of(source, "ZONE") != Some("PLAY") {
                return None;
            }
            crate::card_id::attack_pool_creator(self.card_id_str(source))?
        };
        Some(crate::events::AttackPoolPick {
            creator,
            source_entity: source,
            attack: self
                .tag_of(source, "ATK")
                .and_then(strict_int)
                .filter(|atk| *atk >= 0),
            needs_displayed_creator: exact_creator <= 0,
        })
    }

    fn hand_recovery_at_entry(
        &self,
        id: i64,
        effect: &PlayFrame,
    ) -> Option<crate::events::HandRecovery> {
        use crate::card_id::{GODFREY_ATLAS, IRIDA_VOID};
        use crate::events::HandRecovery;

        if self.is_bg()
            || self.tag_of(id, "ZONE") != Some("HAND")
            || effect.block_type != BlockType::Trigger
            || effect.actor_controller <= 0
            || self.controller_of(id) != effect.actor_controller
            || self.in_game_reset()
        {
            return None;
        }
        let frame = self
            .sub_spells
            .last()
            .filter(|frame| frame.depth == self.play_stack.len())?;
        match (self.card_id_str(effect.entity_id), frame.prefab.as_str()) {
            (GODFREY_ATLAS, GODFREY_RETURN)
                if frame.source_entity_id == id && frame.targets.as_slice() == [id] =>
            {
                let mirrored_id = self
                    .godfrey_linked_cards(effect.entity_id, effect.actor_controller, "HAND")
                    .get(&id)
                    .and_then(|card| card.map(str::to_owned));
                Some(HandRecovery::Godfrey { mirrored_id })
            }
            (IRIDA_VOID, IRIDA_RETURN) => Some(HandRecovery::Irida),
            _ => None,
        }
    }

    /// Count tags inside an Atlas trigger precede the public copy. Publish the
    /// completed block so both observations can reach the tracker together.
    pub(super) fn note_godfrey_queue_count(&mut self, atlas: i64) {
        if self.is_bg()
            || self.card_id_str(atlas) != crate::card_id::GODFREY_ATLAS
            || self.is_entity_definition(atlas)
        {
            return;
        }
        if let Some(frame) = self
            .play_stack
            .last_mut()
            .filter(|frame| frame.block_type == BlockType::Trigger && frame.entity_id == atlas)
        {
            frame.card_mut().godfrey_queue_dirty = true;
        } else {
            self.emit_godfrey_queue(atlas);
        }
    }

    pub(super) fn emit_godfrey_queue(&mut self, atlas: i64) {
        if self.is_bg()
            || self.card_id_str(atlas) != crate::card_id::GODFREY_ATLAS
            || self.tag_of(atlas, "ZONE") != Some("PLAY")
            || self.in_game_reset()
        {
            return;
        }
        let controller = self.controller_of(atlas);
        let Some(count) = self
            .tag_by_alias(atlas, &["TAG_SCRIPT_DATA_NUM_2", "3"])
            .and_then(strict_int)
            .filter(|count| controller > 0 && *count >= 0)
        else {
            return;
        };
        let known_cards = if count > 0 {
            self.godfrey_linked_cards(atlas, controller, "SETASIDE")
                .into_iter()
                .filter_map(|(id, card)| card.map(|card| (id, card.to_owned())))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        self.emit(PowerEvent::GodfreyQueue {
            atlas_entity_id: atlas,
            controller,
            count,
            known_cards,
        });
    }

    fn godfrey_linked_cards(
        &self,
        atlas: i64,
        controller: i64,
        token_zone: &str,
    ) -> IndexMap<i64, Option<&str>> {
        let mut cards = IndexMap::new();
        for (&id, entity) in &self.entities {
            if self.tag_int(id, "CREATOR") != atlas || self.controller_of(id) != controller {
                continue;
            }
            let copied = self.tag_int(id, "COPIED_FROM_ENTITY_ID");
            if copied <= 0 || copied == id {
                continue;
            }
            let (token, card) = if self.tag_of(id, "ZONE") == Some("SETASIDE")
                && self.tag_of(copied, "ZONE") == Some(token_zone)
                && self.controller_of(copied) == controller
                && self.tag_by_alias(id, &["REVEALED", "410"]) == Some("1")
            {
                // Public history tile pointing at the real pending token.
                (copied, entity.card_id.as_str())
            } else if self.tag_of(id, "ZONE") == Some(token_zone)
                && self.tag_of(copied, "ZONE") == Some("GRAVEYARD")
            {
                // The pending token itself can explicitly copy the burned original.
                let original = self.card_id_str(copied);
                if !entity.card_id.is_empty() && !original.is_empty() && entity.card_id != original
                {
                    continue;
                }
                let card = if original.is_empty() {
                    entity.card_id.as_str()
                } else {
                    original
                };
                (id, card)
            } else {
                continue;
            };
            if !card.is_empty() {
                let known = cards.entry(token).or_insert(Some(card));
                if *known != Some(card) {
                    *known = None;
                }
            }
        }
        cards
    }

    /// The original may only be revealed after the Atlas's copy trigger ends.
    pub(super) fn refresh_godfrey_queue_for_burn(&mut self, original: i64) {
        if self.is_bg() {
            return;
        }
        let atlases = self
            .entities
            .keys()
            .filter_map(|&id| {
                if self.tag_of(id, "ZONE") != Some("SETASIDE")
                    || self.tag_int(id, "COPIED_FROM_ENTITY_ID") != original
                {
                    return None;
                }
                let creator = self.tag_int(id, "CREATOR");
                (self.card_id_str(creator) == crate::card_id::GODFREY_ATLAS).then_some(creator)
            })
            .collect::<IndexSet<_>>();
        for atlas in atlases {
            self.emit_godfrey_queue(atlas);
        }
    }

    fn moon_blessing_pick(
        &self,
        effect: &PlayFrame,
        source: i64,
        controller: i64,
    ) -> Option<crate::events::MoonBlessingPick> {
        if effect.block_type != BlockType::Power
            || effect.entity_id != source
            || effect.actor_controller != controller
            || self.card_id_str(source) != crate::card_id::MOON_BLESSING
            || self.in_game_reset()
        {
            return None;
        }
        let play = self.source_payment_play(source, controller)?;
        Some(crate::events::MoonBlessingPick {
            source_entity: source,
            remaining_mana: self.mana_after_source_payment(play),
        })
    }

    fn source_payment_play(&self, source: i64, controller: i64) -> Option<&PlayFrame> {
        let play = self
            .play_stack
            .iter()
            .rfind(|block| block.block_type == BlockType::Play)?;
        (play.entity_id == source && play.actor_controller == controller && !play.payment_cancelled)
            .then_some(play)
    }

    fn mana_after_source_payment(&self, play: &PlayFrame) -> Option<i64> {
        let player = self.players.get(&play.actor_controller)?.entity_id;
        if !play
            .payment
            .is_some_and(|(_, payer, amount)| payer == player && amount > 0)
            && self.tag_of(play.entity_id, "COST").and_then(strict_int) != Some(0)
        {
            return None;
        }
        self.observed_remaining_mana(play.actor_controller)
    }

    pub(super) fn observed_remaining_mana(&self, player_id: i64) -> Option<i64> {
        let player = self.players.get(&player_id)?.entity_id;
        let fresh = !self.synthesized_start && !self.resumed_from_snapshot;
        let resource = |tag, zero_at_start| match self.tag_of(player, tag) {
            Some(raw) => strict_int(raw).filter(|value| *value >= 0),
            None if fresh && zero_at_start => Some(0),
            None => None,
        };
        resource("RESOURCES", false)?
            .checked_add(resource("TEMP_RESOURCES", true)?)?
            .checked_sub(resource("RESOURCES_USED", true)?)
            .filter(|remaining| *remaining >= 0)
    }

    pub(super) fn observe_play_target(&self, id: i64) -> crate::events::PlayTarget {
        use crate::events::PlayTarget;
        if id == 0 {
            return PlayTarget::NoTarget;
        }
        match self.tag_of(id, "CARDTYPE") {
            Some(card_type @ ("HERO" | "MINION")) if self.controller_of(id) > 0 => {
                PlayTarget::Character {
                    controller: self.controller_of(id),
                    minion: card_type == "MINION",
                }
            }
            Some(
                "SPELL" | "WEAPON" | "LOCATION" | "HERO_POWER" | "ENCHANTMENT" | "GAME" | "PLAYER",
            ) => PlayTarget::NonCharacter {
                controller: self.controller_of(id),
            },
            _ => PlayTarget::Unknown,
        }
    }

    pub(super) fn note_play_target(&mut self, source: i64, value: &str) {
        let target = strict_int(value).filter(|id| *id >= 0);
        let observed = target
            .map(|id| self.observe_play_target(id))
            .unwrap_or_default();
        let Some(frame) = self
            .play_stack
            .iter_mut()
            .rfind(|b| b.block_type == BlockType::Play && b.entity_id == source)
        else {
            return;
        };
        // B001 keep_fill：只认 PLAY 首次正目标，之后的 CARD_TARGET 改写与清零一律忽略，
        // 这一点与 Firestone 19.3.2 一致。块头 `Target=0` 或缺省时允许第一次正 CARD_TARGET
        // 补全，是本仓库保留的口径（Firestone 只读 `parentAction.Target`）。
        // 块头 `Target=0` 且尚未补到正目标时，畸形值会把本次目标定为未知并停止补全。
        // 块头缺省时，畸形值与已有 `None` 同值早退，之后的正目标仍可补全。
        if frame.play_target_conflicted || frame.target_entity_id == target {
            return;
        }
        if frame.target_entity_id.is_some_and(|id| id > 0) {
            return;
        }
        if target.is_none() {
            frame
                .obs
                .play_target
                .set(crate::events::PlayTarget::Unknown);
            frame.play_target_conflicted = true;
            return;
        }
        if target.is_some_and(|id| id > 0) {
            frame.target_entity_id = target;
            frame.obs.play_target.set(observed);
        }
    }

    /// 实体若是某个进行中 PLAY 块的发起者，返回该块开始时的控制者（最内层那个；0 视为未知）。
    pub(super) fn play_actor_controller(&self, id: i64) -> Option<i64> {
        self.play_stack
            .iter()
            .rev()
            .find(|b| b.block_type == BlockType::Play && b.entity_id == id)
            .map(|b| b.actor_controller)
            .filter(|c| *c != 0)
    }

    /// PLAY 块结束：被压住的手牌换控若到块尾都没有移区，按原样补发。
    pub(super) fn release_suppressed_play_ctrl(&mut self) {
        let Some(actor) = self.play_stack.last().map(|b| b.entity_id) else {
            return;
        };
        let Some(c) = self.suppressed_play_ctrl.shift_remove(&actor) else {
            return;
        };
        if !self.entities.contains_key(&actor) {
            return;
        }
        let ev = PowerEvent::ControlChange {
            entity_id: actor,
            card_id: self.card_id_of(actor),
            from_controller: c.from,
            to_controller: c.to,
            zone: self.tag_str(actor, "ZONE"),
        };
        self.emit(ev);
        self.emit_counts();
    }

    /// `BLOCK_END`：构筑只发出属于当前结束块的区移动。没有挂起移动的嵌套 PLAY
    /// （或已因再次移区提前发出的内层）不能消费外层尚待奥秘结算的移动。
    /// 战棋保持按栈弹出最近一条：真实战棋日志会漏掉外层 PLAY 的 `BLOCK_END`（139963）。
    pub(super) fn flush_pending_play_zone(&mut self) {
        let at = if self.is_bg() {
            self.pending_play_zones.len().checked_sub(1)
        } else {
            let Some(seq) = self.play_stack.last().map(|b| b.seq) else {
                return;
            };
            self.pending_play_zones
                .iter()
                .position(|p| p.block_seq == seq)
        };
        if let Some(at) = at {
            let pending = self.pending_play_zones.remove(at);
            self.emit_pending_play_zone(Some(pending));
        }
    }

    /// 同一实体再次移区前先把它自己的挂起发掉，不动栈里别人的。
    pub(super) fn flush_pending_play_zone_for(&mut self, entity_id: i64) {
        let Some(at) = self
            .pending_play_zones
            .iter()
            .position(|item| item.entity_id == entity_id)
        else {
            return;
        };
        let pending = self.pending_play_zones.remove(at);
        self.emit_pending_play_zone(Some(pending));
    }

    pub(super) fn emit_pending_play_zone(&mut self, pending: Option<PendingPlayZone>) {
        let Some(pending) = pending else { return };
        if !self.entities.contains_key(&pending.entity_id) {
            return;
        }
        self.emit_secret_triggered_in_play = pending.secret_triggered_in_play;
        if let Some(cost) = pending.cost {
            self.emit_entity_tag(pending.entity_id, "COST", &cost.to_string());
        }
        self.emit_observed = Some(pending.observed);
        self.emit_zone_change(
            pending.entity_id,
            &pending.from,
            &pending.to,
            pending.from_controller,
            false,
            false,
        );
        if pending.reveal {
            self.emit_reveal(
                pending.entity_id,
                &pending.to,
                false,
                crate::events::LiveDeckReveal::None,
            );
        }
        if pending.to == "PLAY" {
            self.emit_cached_constructed_play_combat(pending.entity_id, &[]);
        }
        if pending.to == "HAND" {
            self.emit_cached_hand_state(pending.entity_id);
        }
    }

    /// 顶层触发只发一次；公开身份迟到时等待，块尾仍未知则保留空身份计数。
    pub(super) fn emit_secret_trigger(&mut self, ending: bool) {
        let Some(root_block_seq) = self.play_stack.first().map(|b| b.seq) else {
            return;
        };
        let Some(frame) = self.play_stack.last_mut() else {
            return;
        };
        let Some(card_id) = frame.secret_trigger.as_ref() else {
            return;
        };
        if card_id.is_empty() && !ending {
            return;
        }
        let event = PowerEvent::SecretTriggered {
            entity_id: frame.entity_id,
            card_id: frame.secret_trigger.take().unwrap_or_default(),
            controller: frame.actor_controller,
            block_seq: frame.seq,
            root_block_seq,
        };
        self.emit(event);
    }
}
