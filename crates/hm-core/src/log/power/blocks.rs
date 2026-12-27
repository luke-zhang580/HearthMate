//! 块与出牌帧：BLOCK_START / BLOCK_END、攻击、奥秘触发与块结束事件；
//! 子法术 / META_DATA、区域变更与逐卡块结算分别拆在 `blocks_subspell`、`blocks_zone`、`blocks_effects`。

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
            self.completed_attack_copy = None;
        }
        if block_type == BlockType::Trigger
            && !self.is_bg()
            && !self.in_game_reset()
            && t.split_ascii_whitespace().any(|part| {
                matches!(
                    part,
                    "TriggerKeyword=START_OF_GAME_KEYWORD" | "TriggerKeyword=968"
                )
            })
        {
            self.conceal_opening_opp_hand_trigger_ref(actor_ref);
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
                    BlockType::Play => self.checkpoint_action(actor, self.block_seq, true),
                    BlockType::Power | BlockType::Trigger | BlockType::Attack
                        if actor != self.game_entity_id =>
                    {
                        self.checkpoint_action(actor, self.block_seq, false)
                    }
                    BlockType::GameReset => self.restore_action(actor),
                    _ => {}
                }
            }
        }
        let actor_controller = actor.map_or(0, |id| self.controller_of(id));
        if block_type == BlockType::Power {
            if let Some(movement) = actor {
                self.note_symphony_movement(movement, actor_controller);
            }
        }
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
                {
                    if let Some(play_seq) = NonZeroI64::new(play.seq) {
                        let source = play.entity_id;
                        match self.card_id_str(source) {
                            crate::card_id::RAITH_VAN_GEIST
                                if t.split_ascii_whitespace()
                                    .any(|part| part == "EffectIndex=0") =>
                            {
                                self.emit(PowerEvent::RaithBattlecry {
                                    source,
                                    controller: actor_controller,
                                    play_seq,
                                });
                            }
                            crate::card_id::AZURE_OATHSTONE
                                if !play.counted_play_countered
                                    && !self.is_entity_countered(source) =>
                            {
                                self.emit(PowerEvent::AzureOathstoneCast {
                                    source,
                                    controller: actor_controller,
                                    play_seq,
                                });
                            }
                            crate::card_id::VISIONS_OF_DARKNESS => {
                                self.play_stack[0].card_mut().visions_discover_started = true;
                            }
                            _ => {}
                        }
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
        let target_entity_id = play_target_id
            .or_else(|| Self::power_block_target(t, &block_type))
            .or_else(|| self.sabretooth_trigger_target(t, &block_type, actor));
        let amalgam_targets =
            self.capture_amalgam_target(&block_type, actor, actor_controller, target_entity_id);
        self.capture_zephrys_tour(&block_type, actor, actor_controller, target_entity_id);
        let sub_option = matches!(block_type, BlockType::Play | BlockType::Power)
            .then(|| {
                t.split_once(" SubOption=")?
                    .1
                    .split_ascii_whitespace()
                    .next()?
                    .parse::<u8>()
                    .ok()
            })
            .flatten();
        let choose_one_index = sub_option.filter(|_| block_type == BlockType::Play);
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
        let is_power = block_type == BlockType::Power;
        let is_game_reset = block_type == BlockType::GameReset;
        let is_trigger = block_type == BlockType::Trigger;
        let is_attack = block_type == BlockType::Attack;
        let casts_when_drawn = is_trigger
            && t.split_ascii_whitespace().any(|part| {
                matches!(
                    part,
                    "TriggerKeyword=CASTS_WHEN_DRAWN" | "TriggerKeyword=1077"
                )
            });
        let card = self.init_card_frame_state(
            t,
            &block_type,
            actor,
            actor_controller,
            amalgam_targets,
            casts_when_drawn,
        );
        let resolving_relic = is_power
            && actor.is_some_and(|id| {
                self.entities
                    .get(&id)
                    .is_some_and(|e| e.relic_play_entry.is_some())
                    && self.tag_of(id, "ZONE") == Some("PLAY")
            });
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
            sub_option,
            choose_one_index,
            choose_one_face,
            root_hand_play,
            imp_formant_draw: is_trigger
                && actor.is_some_and(|id| {
                    self.card_id_str(id) == crate::card_id::IMP_FORMANT
                        && matches!(self.tag_of(id, "ZONE"), Some("HAND" | "DECK"))
                })
                && t.split_ascii_whitespace().any(|part| {
                    matches!(
                        part,
                        "TriggerKeyword=SUMMONED_WHEN_DRAWN" | "TriggerKeyword=3128"
                    )
                }),
            casts_when_drawn,
            resolving_relic,
            relic_progress: RelicProgress::Unobserved,
            hero_power_effect,
            hero_power_effect_finished: false,
            counted_play_countered: false,
            first_zone_payment: None,
            payment_cancelled: false,
            payment_published: false,
            payment_order: None,
            one_mana_payment_order: None,
            secret_trigger,
            secret_identity_changed: false,
            card,
        });
        if is_power
            && actor.is_some_and(|source| {
                matches!(
                    self.card_id_str(source),
                    crate::card_id::ARCH_VILLAIN_RAFAAM | crate::card_id::ARCH_VILLAIN_RAFAAM_CORE
                )
            })
        {
            self.note_rafaam_replacements();
        }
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

    pub(super) fn init_card_frame_state(
        &self,
        t: &str,
        block_type: &BlockType,
        actor: Option<i64>,
        actor_controller: i64,
        amalgam_targets: Vec<String>,
        casts_when_drawn: bool,
    ) -> Option<Box<CardFrameState>> {
        let drawn_spell = actor
            .filter(|&id| {
                casts_when_drawn
                    && !self.is_bg()
                    && actor_controller > 0
                    && matches!(self.tag_of(id, "ZONE"), Some("DECK" | "HAND"))
                    && self.tag_of(id, "CARDTYPE") == Some("SPELL")
                    && !self.card_id_str(id).is_empty()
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
            && t.split_ascii_whitespace().any(|part| {
                matches!(
                    part,
                    "TriggerKeyword=START_OF_GAME_KEYWORD" | "TriggerKeyword=968"
                )
            })
            && !self.in_game_reset();
        let hogger_start = opening_trigger
            && actor_controller > 0
            && actor.is_some_and(|id| self.card_id_str(id) == crate::card_id::CHAINBREAKER_HOGGER);
        let nellie_crew = *block_type == BlockType::Trigger
            && actor.is_some_and(|id| self.card_id_str(id) == crate::card_id::NELLIES_PIRATE_SHIP)
            && t.split_ascii_whitespace()
                .any(|part| matches!(part, "TriggerKeyword=DEATHRATTLE" | "TriggerKeyword=217"));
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
                    Some("HAND") => crate::card_id::hand_shift_source(face).map(|card| (id, card)),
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
        let specimen_jars = self.start_specimen_jars(block_type, actor, actor_controller);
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
        let highfather_heal = self.highfather_heal_at_start(t, block_type, actor, actor_controller);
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
                    || crate::card_id::fixed_drawn_spell_product(source).is_some()
            }))
        .then(DrawnSpellShuffle::default);
        let opening_deck_entries = hogger_start.then(Vec::new);
        let symphony = (*block_type == BlockType::Power
            && !self.is_bg()
            && !self.synthesized_snapshot_active
            && actor_controller > 0)
            .then(|| {
                let source = actor?;
                if crate::card_id::strip_set_prefix(self.card_id_str(source)) != "ETC_085" {
                    return None;
                }
                let play_seq = self.direct_deck_effect_play(source, "ETC_085")?;
                Some(Box::new(super::SymphonyResolution {
                    play_seq,
                    movement: 0,
                    deck_entities: Vec::new(),
                }))
            })
            .flatten();
        let lightbug_swarm = self.start_lightbug_swarm(block_type, actor, actor_controller);
        let replicating_spore = (*block_type == BlockType::Power
            && actor_controller > 0
            && actor.is_some_and(|id| self.card_id_str(id) == crate::card_id::REPLICATING_SPORE)
            && !self.setup_phase
            && !self.synthesized_snapshot_active
            && !self.is_bg()
            && !self.in_game_reset())
        .then(Box::default);
        let any_active = hand_shift.is_some()
            || trust_fall_hands.is_some()
            || specimen_jars.is_some()
            || lightbug_swarm.is_some()
            || replicating_spore.is_some()
            || titan_spawn.is_some()
            || ivory_discovery.is_some()
            || highfather_heal.is_some()
            || transmogrifier_target.is_some()
            || nellie_crew
            || icebelt.is_some()
            || opening_trigger
            || opening_deck_entries.is_some()
            || dark_gift.is_some()
            || yogg_ascent
            || deck_transform_reveals.is_some()
            || drawn_spell_shuffle.is_some()
            || drawn_spell.is_some()
            || symphony.is_some()
            || !amalgam_targets.is_empty();
        if !any_active {
            return None;
        }
        Some(Box::new(CardFrameState {
            hand_shift,
            trust_fall_hands,
            specimen_jars,
            lightbug_swarm,
            replicating_spore,
            titan_spawn,
            ivory_discovery,
            highfather_heal,
            transmogrifier_target,
            nellie_crew,
            icebelt,
            opening_trigger,
            opening_deck_entries,
            dark_gift,
            yogg_ascent,
            deck_transform_reveals,
            drawn_spell_shuffle,
            drawn_spell,
            symphony,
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
        Self::explicit_block_target(t)
    }

    pub(super) fn explicit_block_target(t: &str) -> Option<i64> {
        RE_BLOCK_TARGET
            .captures(t)
            .and_then(|m| Self::ref_entity_id(&m[1]))
            .filter(|id| *id > 0)
    }

    pub(super) fn capture_amalgam_target(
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

    pub(super) fn capture_zephrys_tour(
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
            if let Some(card) = frame.card_opt_mut() {
                card.sabretooth_damage = None;
            }
        }
        frame.target_entity_id = Some(target);
    }

    pub(super) fn is_redirect_target(
        &self,
        id: i64,
        attacker: i64,
        defender: i64,
        players: [i64; 2],
    ) -> bool {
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
                if let Some((_, _, spent)) = frame.payment {
                    frame.obs.play_target.set_mana_spent(spent);
                }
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
            if frame.block_type == BlockType::Trigger
                && self
                    .sphere_choice
                    .is_some_and(|choice| choice.weapon == frame.entity_id)
            {
                self.sphere_choice = None;
            }
            self.finish_relic_cast(&frame);
            if self.play_stack.is_empty() {
                self.note_completed_attack_copy(&frame);
            }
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
            self.bind_suspicious_hand(&frame);
            self.emit_unchosen_hand_options(&frame);
            self.emit_uluu_choices(&frame);
            self.bind_trust_fall_hands(&frame);
            self.emit_specimen_jar_contents(&frame);
            self.emit_lavagorger_dredge(&frame);
            self.emit_lightbug_bottle(&frame);
            self.emit_spore_summons(&frame);
            if !self.is_bg()
                && frame.block_type == BlockType::Trigger
                && self.card_id_str(frame.entity_id) == "VAC_422e"
            {
                let candidate = frame.card().tourist_entities.first().copied().or_else(|| {
                    self.play_stack
                        .last()
                        .map(|p| p.entity_id)
                        .filter(|&eid| self.tag_int(eid, "TOURIST") > 0)
                });
                if let Some(eid) = candidate {
                    let tourist_for = self.tag_int(eid, "TOURIST");
                    let card_id = self.card_id_of(eid);
                    let controller = self.controller_of(eid);
                    if tourist_for > 0 && controller > 0 && !card_id.is_empty() {
                        self.emit(PowerEvent::TouristRevealed {
                            controller,
                            entity_id: eid,
                            card_id,
                            tourist_for,
                        });
                    }
                }
            }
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
            self.finish_hand_discovery(&frame);
            self.emit_repackaged_box(&frame);
            self.emit_symphony_result(&frame);
            self.emit_drawn_spell_cast(&frame);
            self.finish_archaedas_hammer_spell(&frame);
            self.emit_noxious_bribe_copy(&frame);
            self.emit_tea_set_pair(&frame);
            self.emit_fools_gold_pair(&frame);
            self.emit_emergency_meeting_group(&frame);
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
            self.finish_cthun_abilities(&frame);
            self.finish_kazakus_trial_component(&frame);
            self.emit_power_block_end(&frame);
            self.finish_deferred_whispers_play(&frame);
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

    pub(super) fn note_whispers_cost_read(&mut self, entity: i64) {
        let controller = self.controller_of(entity);
        for index in 0..self.play_stack.len() {
            let frame = &self.play_stack[index];
            if (controller <= 0 || frame.actor_controller == controller)
                && self.card_id_str(frame.entity_id) == crate::card_id::WHISPERS_OF_THE_OLD_GODS
            {
                if frame.block_type == BlockType::Power {
                    let reads = &mut self.play_stack[index].card_mut().whispers_cost_reads;
                    if !reads.contains(&entity) {
                        reads.push(entity);
                    }
                } else if frame.block_type == BlockType::Play {
                    if let Some((_, reads)) = self.play_stack[index]
                        .card_opt_mut()
                        .and_then(|card| card.deferred_whispers_end.as_mut())
                    {
                        if !reads.contains(&entity) {
                            reads.push(entity);
                        }
                    }
                }
            }
        }
    }

    /// 当前该实体控制者全部活跃且未反制/未重置的上古之神的低语（`BE_EVENT_108`）结算块实体列表（R17.8-01 / R17.8-02）。
    pub(super) fn active_whispers_cost_blocks(&self, entity: i64) -> Vec<i64> {
        if self.in_game_reset() {
            return Vec::new();
        }
        let controller = self.controller_of(entity);
        let mut blocks = Vec::new();
        for frame in &self.play_stack {
            if (controller <= 0 || frame.actor_controller == controller)
                && self.card_id_str(frame.entity_id) == crate::card_id::WHISPERS_OF_THE_OLD_GODS
                && !self.is_entity_countered(frame.entity_id)
                && !frame.counted_play_countered
                && (frame.block_type == BlockType::Power
                    || (frame.block_type == BlockType::Play
                        && frame.card().deferred_whispers_end.is_some()))
                && !blocks.contains(&frame.entity_id)
            {
                blocks.push(frame.entity_id);
            }
        }
        blocks
    }

    pub(super) fn nearest_play(&self) -> Option<&PlayFrame> {
        self.play_stack
            .iter()
            .rfind(|frame| frame.block_type == BlockType::Play)
    }

    pub(super) fn is_entity_countered(&self, id: i64) -> bool {
        self.tag_int(id, "COUNTER") != 0 || self.tag_int(id, "COUNTERED") != 0
    }

    pub(super) fn mark_relic_progress(&mut self, controller: i64, progress: RelicProgress) {
        let Some(frame) = self.play_stack.last() else {
            return;
        };
        let entity = frame.entity_id;
        if controller <= 0
            || controller != frame.actor_controller
            || !matches!(frame.block_type, BlockType::Power | BlockType::Play)
            || !crate::card_id::is_relic(self.card_id_str(entity))
            || self.tag_of(entity, "ZONE") != Some("PLAY")
            || self.in_game_reset()
        {
            return;
        }
        if let Some(frame) = self.play_stack.last_mut() {
            if frame.relic_progress == RelicProgress::Unobserved
                || progress == RelicProgress::ReportedTotal
            {
                frame.relic_progress = progress;
            }
        }
    }

    fn finish_relic_cast(&mut self, frame: &PlayFrame) {
        let entity_id = frame.entity_id;
        let observed_progress = frame.relic_progress != RelicProgress::Unobserved;
        let confirmed_power = frame.block_type == BlockType::Power && observed_progress;
        if confirmed_power {
            if let Some(cast_seq) = NonZeroI64::new(frame.seq) {
                let total_observed = frame.relic_progress == RelicProgress::ReportedTotal;
                if let Some(play) = self
                    .play_stack
                    .iter_mut()
                    .rfind(|play| play.block_type == BlockType::Play && play.entity_id == entity_id)
                {
                    play.relic_progress = frame.relic_progress;
                    play.card_mut()
                        .deferred_relic_casts
                        .push((cast_seq, total_observed));
                    return;
                }
            }
        }
        if frame.block_type == BlockType::Play && !frame.card().deferred_relic_casts.is_empty() {
            let _ = self
                .entity_mut(entity_id)
                .and_then(|entity| entity.relic_play_entry.take());
            let controller = self.controller_of(entity_id);
            let card_id = self.card_id_str(entity_id).to_owned();
            if controller <= 0
                || (frame.actor_controller > 0 && controller != frame.actor_controller)
                || self.is_bg()
                || self.in_game_reset()
                || self.is_entity_countered(entity_id)
                || self.tag_of(entity_id, "ZONE") == Some("HAND")
                || !crate::card_id::is_relic(&card_id)
            {
                return;
            }
            for &(cast_seq, total_observed) in &frame.card().deferred_relic_casts {
                self.emit(PowerEvent::RelicCast {
                    controller,
                    entity_id,
                    card_id: card_id.clone(),
                    cast_seq,
                    total_observed,
                    xymox: None,
                });
            }
            return;
        }
        if !confirmed_power
            && ((frame.block_type != BlockType::Play && !frame.resolving_relic)
                || !self
                    .entities
                    .get(&entity_id)
                    .is_some_and(|e| e.relic_play_entry.is_some())
                || self.play_stack.iter().any(|outer| {
                    outer.entity_id == entity_id
                        && matches!(outer.block_type, BlockType::Play | BlockType::Power)
                }))
        {
            return;
        }
        let entry = self
            .entity_mut(entity_id)
            .and_then(|entity| entity.relic_play_entry.take());
        // 手动 `PLAY` 在自身 `POWER` 闭合后才发布入场区域事件。
        if frame.block_type == BlockType::Play && observed_progress {
            return;
        }
        let cast_seq = if confirmed_power {
            NonZeroI64::new(frame.seq)
        } else {
            entry
        };
        let Some(cast_seq) = cast_seq else { return };
        let controller = self.controller_of(entity_id);
        let card_id = self.card_id_str(entity_id);
        if controller <= 0
            || (frame.actor_controller > 0 && controller != frame.actor_controller)
            || self.is_bg()
            || self.in_game_reset()
            || self.is_entity_countered(entity_id)
            || self.tag_of(entity_id, "ZONE") == Some("HAND")
            || !crate::card_id::is_relic(card_id)
        {
            return;
        }
        // 只有赛墨克斯本体效果直接归属圣物；圣物内部触发再施放的其他法术各自独立归属。
        let xymox = self.play_stack.last().and_then(|parent| {
            let source = parent.entity_id;
            let source_card = self.card_id_str(source);
            if parent.block_type != BlockType::Power
                || parent.actor_controller != controller
                || !matches!(
                    crate::card_id::strip_set_prefix(source_card),
                    crate::card_id::XYMOX | crate::card_id::XYMOX_INFUSED
                )
                || self.is_entity_countered(source)
                || ![0, source].contains(&self.tag_int(entity_id, "CREATOR"))
                || ![0, source].contains(&self.tag_int(entity_id, "DISPLAYED_CREATOR"))
            {
                return None;
            }
            Some(crate::events::XymoxRelicSource {
                entity_id: source,
                card_id: source_card.to_owned(),
                play_seq: self.direct_deck_effect_play(source, source_card)?,
            })
        });
        let card_id = card_id.to_owned();
        if confirmed_power {
            if let Some(play) = self
                .play_stack
                .iter_mut()
                .rfind(|play| play.block_type == BlockType::Play && play.entity_id == entity_id)
            {
                play.relic_progress = frame.relic_progress;
            }
        }
        self.emit(PowerEvent::RelicCast {
            controller,
            entity_id,
            card_id,
            cast_seq,
            total_observed: frame.relic_progress == RelicProgress::ReportedTotal,
            xymox,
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
        if !POWER_BLOCK_END_CARD_IDS.contains(&card_id.as_str())
            || self.in_game_reset()
            || self.is_entity_countered(frame.entity_id)
        {
            return;
        }
        // 同一法术与控制者的嵌套 `POWER`（含经 `TRIGGER` 间接嵌套）归入外层结算；若处于外层 `PLAY` 内则一并延后，以便外层被反制时取消减费。
        if card_id == crate::card_id::WHISPERS_OF_THE_OLD_GODS {
            if frame.actor_controller <= 0
                || self.in_game_reset()
                || self.is_entity_countered(frame.entity_id)
                || self.play_stack.iter().any(|parent| {
                    parent.block_type == BlockType::Power
                        && parent.entity_id == frame.entity_id
                        && parent.actor_controller == frame.actor_controller
                })
            {
                return;
            }
            if let Some(play_idx) = self.play_stack.iter().rposition(|parent| {
                parent.block_type == BlockType::Play
                    && parent.entity_id == frame.entity_id
                    && parent.actor_controller == frame.actor_controller
            }) {
                let target = frame.target_entity_id.filter(|id| *id > 0);
                let reads = &frame.card().whispers_cost_reads;
                let slot = &mut self.play_stack[play_idx].card_mut().deferred_whispers_end;
                match slot {
                    Some((_, existing)) => {
                        for &eid in reads {
                            if !existing.contains(&eid) {
                                existing.push(eid);
                            }
                        }
                    }
                    None => {
                        *slot = Some((target, reads.clone()));
                    }
                }
                return;
            }
        }
        let hand_positions = self.hand_positions_of(frame.actor_controller);
        self.emit(PowerEvent::PowerBlockEnd {
            entity_id: frame.entity_id,
            card_id,
            controller: frame.actor_controller,
            target_entity_id: frame.target_entity_id.filter(|id| *id > 0),
            hand_positions,
            refreshed_costs: frame.card().whispers_cost_reads.clone(),
        });
    }

    pub(super) fn finish_deferred_whispers_play(&mut self, frame: &PlayFrame) {
        if frame.block_type != BlockType::Play || self.is_bg() {
            return;
        }
        let Some((target_entity_id, refreshed_costs)) = &frame.card().deferred_whispers_end else {
            return;
        };
        if frame.actor_controller <= 0
            || self.in_game_reset()
            || frame.counted_play_countered
            || self.is_entity_countered(frame.entity_id)
        {
            return;
        }
        let hand_positions = self.hand_positions_of(frame.actor_controller);
        self.emit(PowerEvent::PowerBlockEnd {
            entity_id: frame.entity_id,
            card_id: crate::card_id::WHISPERS_OF_THE_OLD_GODS.to_owned(),
            controller: frame.actor_controller,
            target_entity_id: *target_entity_id,
            hand_positions,
            refreshed_costs: refreshed_costs.clone(),
        });
    }

    pub(super) fn finish_dark_gift_power(&mut self, frame: &PlayFrame, face: &str) {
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
}
