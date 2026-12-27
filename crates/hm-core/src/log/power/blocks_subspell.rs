//! 子法术帧栈（`SUB_SPELL_START` / `SUB_SPELL_END`）、`META_DATA` 行与拼点事件。

use super::*;

impl PowerLogParser {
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
            jar_first_arrival: self.specimen_jar_arrival_marker(source_entity_id),
            expected_targets,
            scion_pick,
            excavate_tier: None,
            shatter_pair,
            targets: Vec::new(),
            history_targets: None,
            deck_draw_or_burn_owners: Vec::new(),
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
        self.note_specimen_jar_targets(&frame);
        self.note_lightbug_sub_spell(&frame);
        let source = frame.source_entity_id;
        if frame.prefab == super::CONCOCTION_MIX_PREFAB
            && frame.expected_targets == Some(1)
            && frame.targets.as_slice() == [source]
            && frame.depth == self.play_stack.len()
        {
            self.note_concoction_mix(source);
        }
        if frame.prefab == RELIC_IMPROVEMENT_PREFAB
            && frame.expected_targets == Some(0)
            && frame.targets.is_empty()
            && frame.depth == self.play_stack.len()
        {
            self.mark_relic_progress(self.controller_of(source), RelicProgress::Improved);
        }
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
        let source_card_id = self.card_id_of(source);
        let is_kingslayer =
            !self.in_game_reset() && crate::card_id::is_kingslayer_whiff_source(&source_card_id);
        if boon_target.is_none()
            && !is_kingslayer
            && !SUB_SPELL_PREFABS.contains(&frame.prefab.as_str())
        {
            return;
        }
        let controller = self.controller_of(source);
        if frame.prefab == CHEESE_UPGRADE
            // HIDE_ENTITY clears an already revealed face. The tracker checks
            // the hand record and its starting value before applying this FX.
            && (!matches!(source_card_id.as_str(), "" | crate::card_id::DELICIOUS_CHEESE)
                || frame.expected_targets != Some(1)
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
            deck_draw_or_burn: if self.local_player_id > 0 {
                frame
                    .deck_draw_or_burn_owners
                    .iter()
                    .any(|&pid| pid > 0 && pid != self.local_player_id)
            } else {
                !frame.deck_draw_or_burn_owners.is_empty()
            },
        });
    }

    pub(super) fn shatter_move(&self, id: i64) -> Option<crate::events::ShatterMove> {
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

    pub(super) fn healing_is_modified(
        &self,
        controller: i64,
        player: i64,
        hero: i64,
        target: i64,
    ) -> bool {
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
        let has_global_modifier = |id| {
            ["ALL_HEALING_DOUBLE", "1058", "HEALING_DOES_DAMAGE", "326"]
                .iter()
                .any(|tag| self.tag_int(id, tag) != 0)
        };
        has_modifier(1)
            || has_modifier(player)
            || has_modifier(hero)
            || has_modifier(target)
            || self.entities.iter().any(|(&id, entity)| {
                entity.tags.get("ZONE").is_some_and(|zone| zone == "PLAY")
                    && self.tag_int(id, "SILENCED") == 0
                    && self.tag_int(id, "DORMANT") == 0
                    && if self.controller_of(id) == controller {
                        matches!(
                            crate::card_id::strip_set_prefix(&entity.card_id),
                            "BOT_236" | "EX1_350"
                        ) || has_modifier(id)
                    } else {
                        has_global_modifier(id)
                    }
            })
    }

    fn note_spell_damage(&mut self, target: i64, amount: i64) {
        if amount <= 0
            || self.last_turn <= 0
            || self.in_game_reset()
            || !matches!(self.tag_of(target, "CARDTYPE"), Some("MINION" | "HERO"))
        {
            return;
        }
        if !self.is_bg() {
            if let Some(hp) = self.play_stack.last().filter(|frame| {
                matches!(frame.block_type, BlockType::Power | BlockType::Trigger)
                    && frame.actor_controller > 0
                    && self.controller_of(frame.entity_id) == frame.actor_controller
                    && self.tag_of(frame.entity_id, "CARDTYPE") == Some("HERO_POWER")
            }) {
                self.emit(PowerEvent::PlayerTag {
                    player_id: hp.actor_controller,
                    tag: crate::events::HERO_POWER_DAMAGE_TAG.to_owned(),
                    value: amount,
                });
            }
        }
        let Some(effect) = self.play_stack.last().filter(|effect| {
            matches!(effect.block_type, BlockType::Power | BlockType::Trigger)
                && effect.actor_controller > 0
                && self.controller_of(effect.entity_id) == effect.actor_controller
                && self.tag_of(effect.entity_id, "CARDTYPE") == Some("SPELL")
                && !self.card_id_str(effect.entity_id).is_empty()
                && !self.is_entity_countered(effect.entity_id)
        }) else {
            return;
        };
        let owner = effect.actor_controller;
        let spell_entity = effect.entity_id;
        if let Some(play_frame) = self
            .play_stack
            .iter()
            .rfind(|f| f.block_type == BlockType::Play && f.entity_id == spell_entity)
        {
            play_frame.obs.play_target.add_damage(amount);
        } else if !self.is_bg() && owner > 0 {
            self.emit(PowerEvent::PlayerTag {
                player_id: owner,
                tag: crate::events::SPELL_DAMAGE_DEALT_TAG.to_owned(),
                value: amount,
            });
        }
        if self
            .spell_damage_turns
            .get(&owner)
            .is_some_and(|hit| hit.turn == self.last_turn)
        {
            return;
        }
        self.spell_damage_turns.insert(
            owner,
            SpellDamageTurn {
                turn: self.last_turn,
                published: false,
            },
        );
        if self.entities.values().any(|entity| {
            entity.card_id == crate::card_id::UNSTABLE_SPELLCASTER
                && entity
                    .tags
                    .get("ZONE")
                    .is_some_and(|zone| matches!(zone.as_str(), "HAND" | "DECK"))
                && entity
                    .tags
                    .get("CONTROLLER")
                    .and_then(|value| strict_int(value))
                    == Some(owner)
        }) {
            self.publish_spell_damage_turn(owner);
        }
    }

    pub(super) fn publish_spell_damage_turn(&mut self, owner: i64) {
        // 回放事件仅在受影响的手牌实体可见后才需要这一事实。
        let Some(proof) = self
            .spell_damage_turns
            .get_mut(&owner)
            .filter(|proof| !proof.published && proof.turn == self.last_turn)
        else {
            return;
        };
        proof.published = true;
        self.emit(PowerEvent::PlayerTag {
            player_id: owner,
            tag: crate::events::SPELL_DAMAGE_TURN_TAG.into(),
            value: self.last_turn,
        });
    }

    /// `META_DATA` 头行与随后的 `Info[i]` 行（头行给出 InfoCount，用有界计数器接住）：
    /// 构筑 DAMAGE 的实际伤害量（已含护甲吸收）与受击目标；JOUST 双方各亮一张牌库牌（牌库身份的一条来源）。
    /// 认领了这一行返回 `true`。
    pub(super) fn handle_meta_line(&mut self, t: &str) -> bool {
        if let Some(meta) = RE_META_DATA.captures(t) {
            self.close_pending();
            self.damage_meta_targets.clear();
            let count = js_parse_int(&meta[3]).unwrap_or(0).clamp(0, 16);
            self.begin_lavagorger_history_target(&meta[1], count);
            if &meta[1] == "HISTORY_TARGET_DONT_DUPLICATE_UNTIL_END" && count == 1 {
                self.begin_perjury_target();
            }
            self.note_highfather_healing_metadata(&meta[1], &meta[2], count);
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
            let in_dredge = !self.is_bg()
                && !self.in_game_reset()
                && &meta[1] == "HISTORY_TARGET"
                && count > 0
                && self.play_stack.last().is_some_and(|f| {
                    matches!(f.block_type, BlockType::Power | BlockType::Trigger)
                        && (self.tag_of(f.entity_id, "DREDGE") == Some("1")
                            || crate::card_id::is_manual_dredge(self.card_id_str(f.entity_id)))
                });
            self.pending_dredge_targets = if in_dredge { count } else { 0 };
            self.pending_hand_buff_targets = if !self.is_bg()
                && !self.in_game_reset()
                && matches!(&meta[1], "TARGET" | "HOLD_DRAWN_CARD")
                && count > 0
            {
                self.play_stack
                    .last()
                    .filter(|f| matches!(f.block_type, BlockType::Power | BlockType::Trigger))
                    .and_then(|f| {
                        let cid = self.card_id_of(f.entity_id);
                        (!cid.is_empty()).then_some((f.entity_id, cid, count))
                    })
            } else {
                None
            };
            return true;
        }
        if self.note_lavagorger_history_target(t) || self.note_highfather_healing_target(t) {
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
                if self.healing_is_modified(controller, player, hero, hero) {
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
                        self.note_spell_damage(id, amount);
                        self.emit_damage_taken(id, amount, single);
                    }
                }
                return true;
            }
            self.pending_damage_meta = None;
        }
        if self.pending_dredge_targets > 0 {
            if let Some(info) = RE_META_INFO.captures(t) {
                self.pending_dredge_targets -= 1;
                if let Some(target) = self.resolve_ref(&info[2]) {
                    if self.tag_of(target, "ZONE") == Some("DECK") {
                        let controller = self.controller_of(target);
                        if controller > 0 {
                            // R17.15-04 / R17.17-01：对手私有 `HISTORY_TARGET` 探底（对手牌库或 `REV_021` 探我方牌库）
                            // 除非明确带有 `REVEALED=1`，一律屏蔽缓存卡面（含明牌洗入的瘟疫/炸弹与拼点已见牌）。
                            let opp_actor = self.play_stack.last().is_some_and(|f| {
                                f.actor_controller > 0 && f.actor_controller != self.local_player_id
                            });
                            let hidden_opp = self.local_player_id > 0
                                && (controller != self.local_player_id || opp_actor)
                                && self.tag_by_alias(target, &["REVEALED", "410"]) != Some("1");
                            let card_id = if hidden_opp {
                                String::new()
                            } else {
                                self.card_id_of(target)
                            };
                            self.emit(PowerEvent::DeckEdge {
                                entity_id: target,
                                controller,
                                card_id,
                                edge: hm_contract::types::DeckPositionNamed::Top,
                                observed_cost: None,
                                dredged: true,
                            });
                        }
                    }
                }
                return true;
            }
            self.pending_dredge_targets = 0;
        }
        if let Some((source_eid, source_cid, remaining)) = self.pending_hand_buff_targets.take() {
            if let Some(info) = RE_META_INFO.captures(t) {
                if remaining > 1 {
                    self.pending_hand_buff_targets =
                        Some((source_eid, source_cid.clone(), remaining - 1));
                }
                if let Some(target) = self.resolve_ref(&info[2]) {
                    if self.tag_of(target, "ZONE") == Some("HAND") {
                        self.emit(PowerEvent::EntityTag {
                            pending_one_mana_cancelled: false,
                            pending_two_mana_cancelled: false,
                            cached_cost: false,
                            whispers_cost_blocks: Vec::new(),
                            entity_id: target,
                            controller: self.controller_of(target),
                            card_id: source_cid,
                            tag: crate::events::HAND_BUFF_SOURCE_TAG.to_owned(),
                            value: source_eid,
                            card_type: self.tag_opt(target, "CARDTYPE"),
                            zone: Some("HAND".to_owned()),
                        });
                    }
                }
                return true;
            }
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
