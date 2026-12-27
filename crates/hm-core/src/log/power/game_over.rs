//! 收局：关闭待定状态、终局事件、未记录 / 诊断备注的收集与取走、对局重置。

use super::*;

impl PowerLogParser {
    /// 记一条一次性诊断（有界，见 `diag_notes`）。
    pub(super) fn push_diag_note(&mut self, note: String) {
        if self.diag_notes.len() >= UNRECORDED_NOTES_MAX {
            self.diag_notes.remove(0);
        }
        self.diag_notes.push(note);
    }

    pub(super) fn close_pending(&mut self) {
        self.fill_omitted_zero_tags();
        let Some(mut def) = self.pending_entity.take() else {
            return;
        };
        let id = def.id;
        if !self.entities.contains_key(&id) {
            return;
        }
        self.conceal_kiljaeden_deck_birth(&mut def);
        self.conceal_opening_opp_hand_definition(&mut def);
        self.emit_pending_alarashi_transform(&def);
        self.record_pending_births(&def);
        if !def.synthesized_snapshot && !def.identity_changed {
            self.observe_demonic_finale(id);
        }
        for (tag, value) in std::mem::take(&mut def.controller_counters) {
            self.forward_controller_counter(id, &tag, value);
        }
        let mut new_jar_contents = None;
        let mut new_lightbug_count = None;
        for (tag, value) in std::mem::take(&mut def.entity_tags) {
            if tag == "TAG_SCRIPT_DATA_NUM_6"
                && def.identity_changed
                && self.card_id_str(id) == crate::card_id::SPECIMEN_JAR
            {
                new_jar_contents = Some(value);
            } else if tag == crate::card_id::LIGHTBUG_BOTTLE_TAG {
                new_lightbug_count = Some(value);
            } else {
                self.forward_constructed_entity_tag(id, &tag, value);
            }
        }
        self.emit_pending_opening_and_secrets(&def);
        let combat_tags: Vec<String> = std::mem::take(&mut def.combat_tags).into_iter().collect();
        let deferred_play = !self.is_bg()
            && !def.identity_changed
            && !self.in_game_reset()
            && def.zone.as_ref().is_some_and(|z| {
                z.from == "HAND" && self.defer_play_zone(id, &z.from, &z.to, def.revealed)
            });
        self.emit_pending_combat_and_attach(&def, deferred_play, &combat_tags);
        let (entered_play, counts_published, burned) =
            self.emit_pending_zone_and_reveal(&mut def, deferred_play);
        // 揭示事件会先清掉旧卡面的脚本数据，随后新标签才生效。
        if let Some(value) = new_jar_contents {
            self.forward_constructed_entity_tag(id, "TAG_SCRIPT_DATA_NUM_6", value);
        }
        if let Some(value) = new_lightbug_count {
            self.emit_lightbug_count(id, self.controller_of(id), Some(value));
        }
        self.finalize_pending_entity(
            &def,
            deferred_play,
            entered_play,
            &combat_tags,
            counts_published,
            burned,
        );
    }

    fn conceal_opening_opp_hand_definition(&mut self, def: &mut PendingEntityDefinition) {
        let id = def.id;
        if self.is_bg() || self.local_player_id <= 0 {
            return;
        }
        let controller = self.tag_int(id, "CONTROLLER");
        if controller <= 0 || controller == self.local_player_id {
            return;
        }
        if self.tag_of(id, "ZONE") != Some("HAND") {
            return;
        }
        let is_opening_trigger = self.play_stack.last().is_some_and(|f| {
            f.block_type == BlockType::Trigger
                && f.entity_id == id
                && (f.card().opening_trigger
                    || self.tag_by_alias(id, &["START_OF_GAME_KEYWORD", "968"]) == Some("1"))
        });
        if !is_opening_trigger {
            return;
        }
        let aura_card_id = self.card_id_of(id);
        if !aura_card_id.is_empty() {
            self.emit(PowerEvent::StartOfGameAura {
                controller,
                card_id: aura_card_id,
            });
        }
        if self.tag_by_alias(id, &["REVEALED", "410"]) == Some("1") {
            return;
        }
        if let Some(entity) = self.entity_mut(id) {
            Self::scrub_concealed_opp_hand_tags(entity, true);
        }
        def.revealed = false;
        def.explicit_face = false;
        def.live_deck_reveal = false;
        def.entity_tags.clear();
        def.combat_tags.clear();
        self.pending_cost_reads.shift_remove(&id);
    }

    fn emit_pending_alarashi_transform(&mut self, def: &PendingEntityDefinition) {
        let Some(PendingAlarashiTransform {
            controller,
            source,
            play_seq,
        }) = def.alarashi_transform
        else {
            return;
        };
        let id = def.id;
        let same_hand =
            self.controller_of(id) == controller && self.tag_of(id, "ZONE") == Some("HAND");
        // 其他定义或旧卡面可能在实体上残留缓存的战斗标签。
        let observed = |tag: &str| {
            def.combat_tags
                .get(tag)
                .filter(|_| same_hand)
                .and_then(|tag| self.tag_of(id, tag))
                .and_then(strict_int)
                .filter(|&value| value >= 0)
        };
        self.emit(PowerEvent::HiddenHandTransform {
            entity_id: id,
            controller,
            cause: Some(crate::events::HandTransformCause::Alarashi {
                source,
                play_seq,
                attack: observed("ATK"),
                health: observed("HEALTH"),
            }),
        });
    }

    fn record_pending_births(&mut self, def: &PendingEntityDefinition) {
        let id = def.id;
        if def.is_create
            && def.origin_fresh
            && !def.synthesized_snapshot
            && self
                .play_stack
                .last()
                .is_some_and(|f| f.card().trust_fall_hands.is_some())
            && self.tag_of(id, "ZONE") == Some("HAND")
        {
            self.note_trust_fall_hand(id);
        }
        let hand_stats = def.combat_tags.contains("ATK") && def.combat_tags.contains("HEALTH");
        if hand_stats && !def.identity_changed && !def.synthesized_snapshot {
            self.note_trust_fall_resolution_stats(id);
        }
        if self
            .entities
            .get(&id)
            .is_some_and(|e| e.trust_fall.is_some())
        {
            if def.identity_changed || def.synthesized_snapshot {
                self.detach_trust_fall(id);
            } else if def.revealed {
                self.observe_trust_fall_face(id, hand_stats);
            }
        }
        if def.is_create
            && def.origin_fresh
            && !def.synthesized_snapshot
            && self
                .play_stack
                .last()
                .is_some_and(|f| f.card().titan_spawn.is_some())
        {
            self.note_titan_spawn_birth(id);
        }
        if def.is_create
            && def.origin_fresh
            && !def.synthesized_snapshot
            && self.tag_of(id, "ZONE") == Some("HAND")
        {
            if let Some(pick) = self
                .play_stack
                .last_mut()
                .and_then(PlayFrame::card_opt_mut)
                .and_then(|c| c.ivory_discovery.as_mut())
            {
                pick.ambiguous |= pick.hand.replace(id).is_some_and(|other| other != id);
            }
        }
        // Rewind can reuse an option entity whose bracket still names a card
        // from the discarded branch. Its new SETASIDE definition is hidden.
        if def.rewind_hidden_option && self.tag_of(id, "ZONE") == Some("SETASIDE") {
            if let Some(entity) = self
                .entity_mut(id)
                .filter(|entity| !entity.card_id.is_empty())
            {
                entity.rewind_discarded_card_id =
                    Some(std::mem::take(&mut entity.card_id).into_boxed_str());
            }
        }
        if def.origin_fresh
            && !def.synthesized_snapshot
            && !self.synthesized_start
            && !self.resumed_from_snapshot
            && !self.in_game_reset()
        {
            self.record_fresh_origin(id, def.is_create);
        }
    }

    fn record_fresh_origin(&mut self, id: i64, is_create: bool) {
        use crate::events::OriginDefinition;
        let definition = if self.setup_phase
            && self.tag_of(id, "ZONE") == Some("DECK")
            && self.play_stack.is_empty()
        {
            OriginDefinition::InitialDeckObserved
        } else if !self.setup_phase && !self.mulligan_phase {
            OriginDefinition::LiveCreationObserved
        } else {
            OriginDefinition::Unknown
        };
        let controller = self.controller_of(id);
        if is_create && definition == OriginDefinition::LiveCreationObserved {
            self.note_repackage_entity(id);
            self.note_specimen_jar_creation(id);
            self.note_lightbug_creation(id);
            self.note_spore_creation(id);
            if self.tag_int(id, "TOURIST") > 0 {
                let is_tourist_trigger = self.play_stack.last().is_some_and(|frame| {
                    frame.block_type == BlockType::Trigger
                        && self.card_id_str(frame.entity_id) == "VAC_422e"
                });
                if is_tourist_trigger {
                    if let Some(frame) = self.play_stack.last_mut() {
                        frame.card_mut().tourist_entities.push(id);
                    }
                }
            }
        }
        if is_create
            && definition == OriginDefinition::LiveCreationObserved
            && !self.is_bg()
            && controller == self.local_player_id
            && controller > 0
            && matches!(self.tag_of(id, "ZONE"), Some("HAND" | "SETASIDE" | "PLAY"))
        {
            if let [.., play, effect] = self.play_stack.as_mut_slice() {
                if effect.block_type == BlockType::Power
                    && play.block_type == BlockType::Play
                    && effect.entity_id == play.entity_id
                    && effect.actor_controller == play.actor_controller
                    && effect.actor_controller > 0
                    && effect.actor_controller != controller
                {
                    effect.card_mut().received_entities.push(id);
                }
            }
        }
        if is_create
            && definition == OriginDefinition::LiveCreationObserved
            && !self.is_bg()
            && !self.spectating
            && !self.catchup_guard
            && self.local_player_id > 0
            && controller > 0
            && controller != self.local_player_id
        {
            let suspicious = self.play_stack.last().is_some_and(|effect| {
                crate::card_id::suspicious_discoverer(self.card_id_str(effect.entity_id)).is_some()
            });
            if let [.., play, effect] = self.play_stack.as_mut_slice() {
                if suspicious
                    && play.block_type == BlockType::Play
                    && effect.block_type == BlockType::Power
                    && effect.entity_id == play.entity_id
                    && effect.actor_controller == controller
                    && play.actor_controller == controller
                {
                    effect.card_mut().suspicious_births.push(id);
                }
            }
        }
        let original = self.tag_int(id, "COPIED_FROM_ENTITY_ID");
        let copied_from_opponent = definition == OriginDefinition::LiveCreationObserved
            && controller > 0
            && original > 0
            && original != id
            && self.controller_of(original) > 0
            && self.controller_of(original) != controller
            && !self.card_id_str(id).is_empty()
            && self.card_id_str(id) == self.card_id_str(original)
            && matches!(
                self.tag_of(original, "CARDTYPE"),
                Some("MINION" | "SPELL" | "WEAPON" | "LOCATION" | "HERO")
            );
        if let Some(entity) = self.entity_mut(id) {
            entity.origin.definition = definition;
            entity.origin.copied_from_opponent_at_birth = copied_from_opponent;
            entity.origin.initial_controller =
                (definition != OriginDefinition::Unknown && controller > 0).then_some(controller);
        }
    }

    fn emit_pending_opening_and_secrets(&mut self, def: &PendingEntityDefinition) {
        let id = def.id;
        let not_secret =
            self.tag_of(id, "CARDTYPE") == Some("ENCHANTMENT") || self.is_quest_entity(id);
        let card_id = self.card_id_of(id);
        // Mug'Zee can grant its power after BEGIN_MULLIGAN. The marked opening
        // trigger, fresh power and its physical creator establish the grant.
        if def.is_create
            && def.origin_fresh
            && !def.synthesized_snapshot
            && !def.identity_changed
            && matches!(card_id.as_str(), "JAIL_800hp1" | "JAIL_800hp2")
            && self.tag_of(id, "ZONE") == Some("PLAY")
            && self.tag_of(id, "CARDTYPE") == Some("HERO_POWER")
        {
            let source = self.tag_int(id, "CREATOR");
            let displayed = self.tag_int(id, "DISPLAYED_CREATOR");
            let controller = self.controller_of(id);
            if source > 0
                && controller > 0
                && self.controller_of(source) == controller
                && (displayed == 0 || displayed == source)
                && self.card_id_str(source) == crate::card_id::MUG_ZEE
                && self
                    .play_stack
                    .last()
                    .is_some_and(|frame| frame.card().opening_trigger && frame.entity_id == source)
            {
                self.emit(PowerEvent::MugZeeOpeningPower {
                    source,
                    controller,
                    entity: id,
                    card_id: card_id.clone(),
                });
            }
        }
        for frame in self.play_stack.iter_mut().filter(|f| f.entity_id == id) {
            // 变形后的一切 SHOW 都只描述新身份，不能再回填原未知触发。
            frame.secret_identity_changed |= def.identity_changed;
            if frame.secret_identity_changed {
                continue;
            }
            if not_secret {
                frame.secret_trigger = None;
            } else if def.revealed {
                if let Some(card) = frame.secret_trigger.as_mut().filter(|c| c.is_empty()) {
                    card.clone_from(&card_id);
                }
            }
        }
        self.emit_secret_trigger(false);
    }

    fn emit_pending_combat_and_attach(
        &mut self,
        def: &PendingEntityDefinition,
        deferred_play: bool,
        combat_tags: &[String],
    ) {
        let id = def.id;
        // CARDTYPE/ZONE/CONTROLLER 已齐。战斗 tag 必须在 zone 之前发出：
        // 战棋阵容快照在 CREATED→PLAY 时拷贝战斗缓存，后发会变成白板随从。
        for tag in combat_tags {
            // 挂起的构筑入场在 Zone 后统一初始化，避免此处与收尾重复发标签。
            if deferred_play {
                continue;
            }
            if !self.is_bg()
                && (self.tag_of(id, "ZONE") == Some("HAND")
                    || crate::markers::is_entity_keyword(tag))
            {
                continue;
            }
            let Some(value) = self.tag_of(id, tag).map(str::to_owned) else {
                continue;
            };
            self.emit_combat_tag(id, tag, &value);
        }
        let attached = self.tag_of(id, "ATTACHED").map(str::to_owned);
        if let Some(attached) = attached.filter(|s| !s.is_empty()) {
            if self.tag_of(id, "CARDTYPE") == Some("ENCHANTMENT") {
                let ev = PowerEvent::EntityTag {
                    pending_one_mana_cancelled: false,
                    pending_two_mana_cancelled: false,
                    cached_cost: false,
                    whispers_cost_blocks: Vec::new(),
                    entity_id: id,
                    controller: self.tag_int(id, "CONTROLLER"),
                    card_id: self.card_id_of(id),
                    tag: "ATTACHED".to_owned(),
                    value: int_or_zero(&attached),
                    card_type: Some("ENCHANTMENT".to_owned()),
                    zone: None,
                };
                self.emit(ev);
                if def.is_create && !def.synthesized_snapshot {
                    self.note_constable_attachment(id, int_or_zero(&attached));
                }
            }
        }
    }

    fn emit_pending_zone_and_reveal(
        &mut self,
        def: &mut PendingEntityDefinition,
        deferred_play: bool,
    ) -> (bool, bool, bool) {
        let id = def.id;
        let mut entered_play = false;
        let mut counts_published = false;
        let burned = def.zone.as_ref().is_some_and(|z| {
            z.to == "GRAVEYARD"
                && (z.from == "DECK"
                    || (z.from == "SETASIDE"
                        && self.entities.get(&id).is_some_and(|e| e.left_deck)))
        });
        if def.is_create {
            let zone = self.tag_str(id, "ZONE");
            if def.origin_fresh && !def.synthesized_snapshot {
                if let Some(choice) = self
                    .play_stack
                    .last_mut()
                    .and_then(PlayFrame::card_opt_mut)
                    .and_then(|c| c.discover_products.as_mut())
                {
                    match zone.as_str() {
                        "HAND" => choice.hand.push(id),
                        "DECK" => choice.deck.push(id),
                        "PLAY" => choice.board.push(id),
                        _ => {}
                    }
                }
            }
            self.emit_zone_change(
                id,
                "CREATED",
                &zone,
                None,
                ZoneEmitFlags {
                    identity_changed: false,
                    synthesized_snapshot: def.synthesized_snapshot,
                    revealed_by_block: def.revealed || def.explicit_face,
                },
            );
            counts_published = true;
            entered_play = zone == "PLAY";
            self.emit_deck_effect_edge(id);
        }
        if let Some(z) = def.zone.take() {
            // 同块换控已并入 zone 事件的 fromController，不另发 ControlChange。
            let from_controller = if z.from_controller != 0 {
                Some(z.from_controller)
            } else {
                None
            };
            if !deferred_play {
                self.flush_pending_play_zone_for(id);
                self.emit_zone_change(
                    id,
                    &z.from,
                    &z.to,
                    from_controller,
                    ZoneEmitFlags {
                        identity_changed: def.identity_changed,
                        synthesized_snapshot: def.synthesized_snapshot,
                        revealed_by_block: def.revealed || def.explicit_face,
                    },
                );
            }
            counts_published = true;
            entered_play = z.to == "PLAY";
        } else if let Some(c) = def.ctrl.take() {
            let zone = self.tag_str(id, "ZONE");
            let card_id =
                self.public_control_change_card_id(id, c.to, def.revealed || def.explicit_face);
            // R17.17-01：与 `tags.rs:apply_controller_change` 镜像，定义块内的牌库匿名换控同样置 `hidden_in_deck = true`。
            if !self.is_bg() && zone == "DECK" && card_id.is_empty() {
                if let Some(ent) = self.entity_mut(id) {
                    ent.hidden_in_deck = true;
                }
            }
            let ev = PowerEvent::ControlChange {
                entity_id: id,
                card_id,
                from_controller: c.from,
                to_controller: c.to,
                zone,
            };
            self.emit(ev);
            self.emit_counts();
            counts_published = true;
        }
        let live_deck_reveal = def.live_deck_reveal && self.tag_of(id, "ZONE") == Some("DECK");
        if def.revealed || live_deck_reveal {
            let controller = self.tag_int(id, "CONTROLLER");
            let zone = self.tag_str(id, "ZONE");
            // 本地玩家判定兜底（弱启发）与双名局交叉校验：调度阶段只有「我」的手牌会被揭示。
            // 观战时被揭示的是「被观战者」，故弱启发解析的 local 不可用于战绩
            self.note_setup_reveal(id, controller, &zone);
            // 推迟的打出：揭示必须晚于它的 Zone（tracker 按首次入场计召唤类计数），随挂起一起发
            if !deferred_play {
                let observation = match (live_deck_reveal, def.revealed) {
                    (true, true) => crate::events::LiveDeckReveal::Revealed,
                    (true, false) => crate::events::LiveDeckReveal::Confirmed,
                    (false, _) => crate::events::LiveDeckReveal::None,
                };
                if let Some(entity) = self.entity_mut(id) {
                    entity.concealed_face = false;
                }
                self.emit_reveal(id, &zone, def.identity_changed, observation);
                if let Some(source) = self.direct_effect_frames().last().and_then(|power| {
                    (def.revealed
                        && zone == "DECK"
                        && power
                            .card()
                            .rafaam_replacements
                            .as_ref()
                            .is_some_and(|slots| slots.contains(&(id, false))))
                    .then_some(power.entity_id)
                }) {
                    self.note_deck_transform_target(id, source);
                }
                if def.revealed {
                    self.emit_deck_effect_edge(id);
                    if !self.is_bg()
                        && !self.in_game_reset()
                        && zone == "DECK"
                        && controller > 0
                        && self.play_stack.last().is_some_and(|f| {
                            matches!(f.block_type, BlockType::Power | BlockType::Trigger)
                                && (self.tag_of(f.entity_id, "DREDGE") == Some("1")
                                    || crate::card_id::is_manual_dredge(
                                        self.card_id_str(f.entity_id),
                                    ))
                        })
                    {
                        let card_id = self.card_id_of(id);
                        self.emit(PowerEvent::DeckEdge {
                            entity_id: id,
                            controller,
                            card_id,
                            edge: hm_contract::types::DeckPositionNamed::Top,
                            observed_cost: None,
                            dredged: true,
                        });
                    }
                }
            }
        }
        (entered_play, counts_published, burned)
    }

    fn finalize_pending_entity(
        &mut self,
        def: &PendingEntityDefinition,
        deferred_play: bool,
        entered_play: bool,
        combat_tags: &[String],
        counts_published: bool,
        burned: bool,
    ) {
        let id = def.id;
        if !def.synthesized_snapshot {
            self.resolve_sphere_choice(id, false);
            self.note_late_magnetic_attachment(id);
        }
        // 英雄实体揭示
        let hero_pid = self.hero_wanted.get(&id).copied().unwrap_or(0);
        let card_id = self.card_id_of(id);
        if hero_pid != 0 && !card_id.is_empty() {
            self.emit_hero(hero_pid, id, &card_id);
        }
        // 块内已发过的随从标签不重复；持续物在入场或场上换身份后才完成登记，
        // 其缓存属性需要在登记后补发，避免变形后的耐久 / 冷却被重建状态清空。
        if !deferred_play && (entered_play || self.tag_of(id, "ZONE") == Some("PLAY")) {
            self.emit_cached_constructed_play_combat(id, combat_tags);
        }
        if self.tag_of(id, "ZONE") == Some("HAND") {
            self.emit_cached_hand_state(id, def.alarashi_transform.is_some());
        }
        if let Some(active) = def.powered_up.filter(|_| self.tracks_powered_up(id)) {
            self.emit_named_entity_tag(id, "POWERED_UP", if active { "1" } else { "0" });
        }
        if self.tag_of(id, "ZONE") == Some("DECK")
            && !self.is_bg()
            && !self
                .entities
                .get(&id)
                .is_some_and(|e| e.hidden_in_deck || e.concealed_face)
        {
            self.emit_cached_cost_with_reveal(id, def.revealed || def.explicit_face);
        }
        // 非公开区域（`SETASIDE` / `GRAVEYARD` / `SECRET` 等）上的费用读数不得滞留在 `pending_cost_reads` 中冒充后续移区的新读数。
        self.pending_cost_reads.shift_remove(&id);
        if card_id == "GBL_003e" && self.tag_of(id, "ZONE") == Some("PLAY") {
            if let Some(frame) = self
                .play_stack
                .last_mut()
                .filter(|frame| frame.block_type == BlockType::Power)
            {
                let cands = &mut frame.card_mut().gbl_discount_candidates;
                if !cands.contains(&id) {
                    cands.push(id);
                }
            }
        }
        if card_id == crate::card_id::FOLLOW_PLAYER_ENCHANT
            || !self.pending_follow_markers.is_empty()
        {
            self.resolve_follow_markers(id);
        }
        // Publish after the Zone/Reveal that may invalidate a former identity.
        if !self.is_bg() && card_id == crate::card_id::NAGALING {
            if let Some(value) = self.tag_of(id, "ADDITIONAL_PLAY_REQS_1").map(str::to_owned) {
                self.emit_named_entity_tag(id, "ADDITIONAL_PLAY_REQS_1", &value);
            }
        }
        // Identity/zone publication clears old assembly. Publish the new halves afterwards,
        // including SETASIDE choice entities and Rajh's HERO_POWER.
        for name in CRAFTABLE_HALF_TAGS {
            if let Some(value) = self.tag_of(id, name).map(str::to_owned) {
                self.forward_be_tag(id, name, &value);
            }
        }
        if def.count_dirty && !counts_published {
            self.emit_counts();
        }
        if burned {
            self.refresh_godfrey_queue_for_burn(id);
        }
        if def.synthesized_snapshot || def.identity_changed {
            self.clear_pending_assembly(id);
        } else {
            self.publish_pending_assembly(id);
        }
        if def.synthesized_snapshot {
            let atlas = if self.card_id_str(id) == crate::card_id::GODFREY_ATLAS {
                id
            } else {
                self.tag_int(id, "CREATOR")
            };
            if atlas > 0 {
                self.emit_godfrey_queue(atlas);
            }
        }
    }

    pub(super) fn emit_game_over(&mut self, log_time: Option<&str>) {
        if self.game_over_emitted {
            return;
        }
        self.game_over_emitted = true;
        self.running = false;
        // 开局阶段内就终局（畸形 / 截断日志）：压着的 localPlayer 先于 gameOver 发出
        self.flush_deferred_local();

        // 双名局交叉校验冲突：调度期揭示证明本地是另一方，结果 / 姓名按证据方给（胜负不反转），
        // 但下游按 localPlayerId 记的牌不可信 → localResolved=false 不记战绩
        let local_pid = if self.local_conflict_pid != 0 {
            self.local_conflict_pid
        } else {
            self.local_player_id
        };
        let my_name = if local_pid != 0 {
            self.players.get(&local_pid).and_then(|p| p.name.clone())
        } else {
            None
        };
        let mut result = "UNKNOWN".to_owned();
        let mine = if local_pid != 0 {
            self.results_by_pid.get(&local_pid).map(String::as_str)
        } else {
            None
        };
        match mine {
            Some(m) if m != "PLAYING" && m != "INVALID" => {
                result = if m == "CONCEDED" { "LOST" } else { m }.to_owned();
            }
            // 本地玩家都没认出来时没有「对手」可言：取第一个玩家的结果取反等于随机猜边
            _ if local_pid == 0 => {}
            _ => {
                // 反推：用对手的结果取反（对手投降 / 离开 = 我方胜）
                for (pid, v) in &self.results_by_pid {
                    if *pid == local_pid {
                        continue;
                    }
                    if v == "WON" {
                        result = "LOST".to_owned();
                    } else if v == "LOST" || v == "CONCEDED" {
                        result = "WON".to_owned();
                    } else if v == "TIED" {
                        result = "TIED".to_owned();
                    }
                    if result != "UNKNOWN" {
                        break;
                    }
                }
            }
        }
        let mut opp_name: Option<String> = None;
        if self.is_bg() {
            // 战棋大厅 8 人都有名，「最后一个有名者」是无关玩家；只认当前交手对手，没有就不写
            let next_opp = self.bg_next_opp_pid();
            if next_opp != 0 {
                if let Some(opp) = self.players.get(&next_opp) {
                    if opp.player_id != local_pid {
                        opp_name = opp.name.clone();
                    }
                }
            }
        } else {
            let my_team = self.team_id_of(local_pid);
            let pids: Vec<i64> = self.players.values().map(|p| p.player_id).collect();
            for pid in pids {
                if pid == local_pid {
                    continue;
                }
                let Some(name) = self.players.get(&pid).and_then(|p| p.name.clone()) else {
                    continue;
                };
                // 同队（TEAM_ID 相同）的是队友，不是对手
                if my_team.is_some() && self.team_id_of(pid) == my_team {
                    continue;
                }
                opp_name = Some(name);
            }
        }
        // 战绩可信门槛：local 已解析且由玩家名解析（弱启发不算）、双名局校验无冲突、非观战、非重连合成局
        let local_resolved = self.local_player_id > 0
            && self.local_via_names
            && self.local_conflict_pid == 0
            && !self.spectating
            && !self.catchup_guard
            && !self.synthesized_start;
        if !local_resolved {
            self.note_unrecorded(log_time);
        }
        let spectated = if self.spectating || self.catchup_guard {
            Some(true)
        } else {
            None
        };
        self.emit(PowerEvent::GameOver {
            result,
            turns: self.last_turn,
            my_name,
            opp_name,
            local_resolved,
            log_time: log_time.filter(|s| !s.is_empty()).map(str::to_owned),
            spectated,
        });
    }

    /// 记一条「本局不记战绩」的原因（与上面 `local_resolved` 的各项一一对应，可同时成立，全列）。
    /// 附模式、回合、DebugPrintGame 真名数、是否经重连快照接续、终局时刻，供真机日志定位。
    pub(super) fn note_unrecorded(&mut self, log_time: Option<&str>) {
        let mut why: Vec<&str> = Vec::new();
        if self.local_player_id <= 0 {
            why.push("未识别本地玩家");
        } else if !self.local_via_names {
            why.push("本地玩家仅由调度期揭示弱启发认定（未经玩家名确认）");
        }
        if self.local_conflict_pid != 0 {
            why.push("双名局交叉校验冲突");
        }
        if self.spectating {
            why.push("观战");
        }
        if self.catchup_guard {
            why.push("追赶观战守卫未撤");
        }
        if self.synthesized_start {
            why.push("重连快照合成局（未见 CREATE_GAME）");
        }
        if self.unrecorded_notes.len() >= UNRECORDED_NOTES_MAX {
            self.unrecorded_notes.remove(0);
        }
        self.unrecorded_notes.push(format!(
            "{}；模式={}，回合={}，真名数={}{}，终局时刻={}",
            why.join("、"),
            self.meta.game_type.as_deref().unwrap_or("?"),
            self.last_turn,
            self.printed_names,
            if self.resumed_from_snapshot {
                "，经重连快照接续"
            } else {
                ""
            },
            log_time.filter(|s| !s.is_empty()).unwrap_or("?"),
        ));
    }

    /// 取走「本局不记战绩」诊断（见 `unrecorded_notes`）。hm-core 不依赖日志框架，由宿主
    /// 在解析器锁外写日志；不取也只留最近 `UNRECORDED_NOTES_MAX` 条。
    pub fn take_unrecorded_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.unrecorded_notes)
    }

    /// 取走其他一次性诊断（见 `diag_notes`，如本地玩家更正）。宿主在解析器锁外写日志。
    pub fn take_diag_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.diag_notes)
    }

    pub(super) fn reset_game(&mut self) {
        self.option_spell = None;
        self.published_spell_targets = false;
        self.pending_follow_markers.clear();
        self.hand_options.clear();
        self.option_parent = None;
        self.assembly_refs_to_publish.clear();
        self.action_checkpoints.clear();
        self.entities.clear();
        self.pending_cost_reads.clear();
        self.origin_entity_high_water = 0;
        self.be_named_seen.clear();
        self.be_numeric_noted.clear();
        self.assemble_noted.clear();
        self.players.clear();
        self.hand_count.clear();
        self.deck_count.clear();
        self.game_entity_id = 0;
        self.pending_entity = None;
        self.zero_tag_definitions.clear();
        self.live_definitions = false;
        self.pending_play_zones.clear();
        self.pending_bribe_copies.clear();
        self.two_mana_payment_order = 0;
        self.one_mana_payment_order = 0;
        self.last_two_mana_payment.clear();
        self.last_one_mana_payment.clear();
        self.suppressed_play_ctrl.clear();
        self.hero_wanted.clear();
        self.current_hero_by_pid.clear();
        self.hero_emitted.clear();
        self.local_player_id = 0;
        self.mulligan_phase = false;
        self.mulligan_dealing.clear();
        self.mulligan_choice_by_player.clear();
        self.unnamed_mulligan_owners.clear();
        self.setup_phase = true;
        self.in_secret_turn_start_window = false;
        self.last_turn = 0;
        self.current_player_id = 0;
        self.completed_attack_copy = None;
        // 没等到 BLOCK_END 的 PLAY 再也封不了口：结果按未知封口，tracker 不再等它
        self.drain_play_stack();
        self.sub_spells.clear();
        self.results_by_pid.clear();
        self.meta = GameMetaState::default();
        self.game_over_emitted = false;
        self.local_via_names = false;
        self.local_emit_deferred = false;
        self.weak_local_src = None;
        self.local_conflict_pid = 0;
        self.printed_names = 0;
        self.name_lines_seen = 0;
        self.synthesized_start = false;
        self.resumed_from_snapshot = false;
        self.synthesized_snapshot_active = false;
        self.pending_create_game = None;
        self.pending_joust_infos = 0;
        self.pending_dredge_targets = 0;
        self.pending_hand_buff_targets = None;
        self.pending_damage_meta = None;
        self.damage_meta_targets.clear();
        self.armor_damage = None;
        self.spell_damage_turns.clear();
        self.pending_discover = None;
        self.bg_next_opp_by_pid.clear();
        self.chosen_deck_effect = None;
        self.sphere_choice = None;
        self.chosen_aya = None;
        self.bg_seat_alias_owner.clear();
        self.bg_seat_named_turn = 0;
        self.terminal_since.clear();
        self.last_counts = None;
        self.last_meta_key.clear();
        self.parse_error_count = 0;
        self.last_parse_error.clear();
        // spectating 有意保留：观战会话跨多局，由 ==== 标记行 / reset_spectating() 控制
        // out 也有意保留：它是本行事件出口，不是局内状态
    }
}
