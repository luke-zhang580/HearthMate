//! 块与出牌帧：BLOCK_START / BLOCK_END、出牌帧与子法术帧栈、攻击 / 奥秘触发 / 对决、出牌区的待定落区与
//! 出牌目标观察、按块缓存的构筑出牌事件、区域变化事件与 META_DATA 行。

use super::*;

impl PowerLogParser {
    /// 深度上限：损坏日志漏 BLOCK_END 时丢最老的帧，栈不得无界增长。被丢的 PLAY 再也封不了口：
    /// 它挂起的入场趁帧还在栈里发出（块上下文仍带 being_played 与目标句柄），随后句柄按未知封口。
    pub(super) fn evict_oldest_frame(&mut self) {
        let Some(oldest) = self.play_stack.first() else {
            return;
        };
        if oldest.block_type == "PLAY" {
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
        self.play_stack.remove(0).play_target.abandon();
    }

    /// `BLOCK_START`：入栈；顶层动作的检查点 / 回溯恢复、PLAY 目标、奥秘触发与攻击事件。
    pub(super) fn handle_block_start(&mut self, t: &str, block_type: &str, actor_ref: &str) {
        self.close_pending();
        self.pending_damage_meta = None;
        self.damage_meta_targets.clear();
        self.synthesized_snapshot_active = false;
        if block_type == "GAME_RESET" {
            self.live_definitions = false;
        }
        let actor = self.resolve_ref(actor_ref);
        if self.play_stack.len() >= MAX_PLAY_STACK {
            self.evict_oldest_frame();
        }
        self.block_seq += 1;
        if self.play_stack.is_empty() && !self.is_bg() {
            if let Some(actor) = actor.filter(|id| *id > 0) {
                match block_type {
                    "PLAY" => self.checkpoint_action(actor, self.block_seq),
                    "GAME_RESET" => self.restore_action(actor),
                    _ => {}
                }
            }
        }
        let actor_controller = actor.map_or(0, |id| self.controller_of(id));
        let play_target_id = (block_type == "PLAY")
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
        let secret_trigger = self.secret_trigger_card(t, block_type, actor);
        self.play_stack.push(PlayFrame {
            block_type: block_type.to_owned(),
            entity_id: actor.unwrap_or(0),
            target_entity_id: play_target_id.or_else(|| Self::power_block_target(t, block_type)),
            play_target: crate::events::PlayTargetObservation::pending(play_target),
            play_target_conflicted: false,
            seq: self.block_seq,
            actor_controller,
            payment: None,
            first_zone_payment: None,
            payment_cancelled: false,
            payment_published: false,
            payment_order: None,
            secret_trigger,
            secret_identity_changed: false,
        });
        self.emit_secret_trigger(false);
        // 回溯撤销最近一个动作的块：边界事件先发，块内的逆向区移动带 in_game_reset
        if block_type == "GAME_RESET" {
            self.emit(PowerEvent::Rewind {
                source: "GAME_RESET".to_owned(),
            });
        }
        if let Some(trigger_id) = actor.filter(|id| {
            block_type == "TRIGGER"
                && self.tag_of(*id, "ZONE") == Some("SECRET")
                && !self.is_quest_entity(*id)
        }) {
            self.mark_plays_answered_by_secret(trigger_id);
        }
        if let Some(actor_id) = actor.filter(|_| block_type == "ATTACK") {
            self.emit_attack(t, actor_id);
        }
    }

    /// POWER 块 `BLOCK_START` 的 `Target=` 实体 id。只读引用里的 id，
    /// 不像 PLAY 那样经 `resolve_ref` 回写实体表：每局几百个 POWER 块，回写引用里的区 / 控制者会
    /// 多发 counts。`Target=0` / 缺省 / 不是 POWER 块 → `None`。
    pub(super) fn power_block_target(t: &str, block_type: &str) -> Option<i64> {
        if block_type != "POWER" {
            return None;
        }
        RE_BLOCK_TARGET
            .captures(t)
            .and_then(|m| Self::ref_entity_id(&m[1]))
            .filter(|id| *id > 0)
    }

    /// 明确的奥秘 TRIGGER（`TriggerKeyword=SECRET`，构筑、非回溯块）的奥秘卡号；身份未公开时为空串。
    pub(super) fn secret_trigger_card(
        &self,
        t: &str,
        block_type: &str,
        actor: Option<i64>,
    ) -> Option<String> {
        let actor = actor.filter(|id| {
            *id > 0
                && !self.is_quest_entity(*id)
                && self.tag_of(*id, "CARDTYPE") != Some("ENCHANTMENT")
        })?;
        (block_type == "TRIGGER"
            && t.split_ascii_whitespace()
                .any(|s| s == "TriggerKeyword=SECRET")
            && !self.is_bg()
            && !self.play_stack.iter().any(|f| f.block_type == "GAME_RESET"))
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
                });
            }
            return;
        };
        if let Some(frame) = self.play_stack.last_mut() {
            frame.target_entity_id = Some(target_id);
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
        self.emit(PowerEvent::Attack {
            attacker_controller,
            attacker_is_hero,
            target_controller: self.tag_int(target_id, "CONTROLLER"),
            target_is_hero,
            target_has_divine_shield,
        });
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
            .is_some_and(|f| f.block_type == "PLAY");
        if ending_is_play {
            if let Some(frame) = self.play_stack.last() {
                frame
                    .play_target
                    .seal(self.tag_int(frame.entity_id, "COUNTER") != 0);
            }
            self.flush_pending_play_zone();
            self.release_suppressed_play_ctrl();
        }
        if let Some(frame) = self.play_stack.pop() {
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
        }
        // 所在块先于 `SUB_SPELL_END` 结束（损坏日志）：特效随块丢弃，不留给下一段 `SUB_SPELL_END`
        let depth = self.play_stack.len();
        self.sub_spells.retain(|s| s.depth <= depth);
        if self.play_stack.is_empty() {
            self.recycle_terminal_entities();
        }
    }

    /// 白名单卡牌（[`POWER_BLOCK_END_CARD_IDS`]）的 POWER 块结束：
    /// 带块开始时发起者的控制者、`BLOCK_START` 的 `Target=` 实体与该控制者手牌此刻的站位快照。
    /// 卡号按块结束时的实体表取（块内揭示的身份也算）。战棋不发。
    pub(super) fn emit_power_block_end(&mut self, frame: &PlayFrame) {
        if frame.block_type != "POWER" || self.is_bg() {
            return;
        }
        let card_id = self.card_id_of(frame.entity_id);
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
            self.open_sub_spell(&m[1], &m[2]);
            return true;
        }
        if t == "SUB_SPELL_END" {
            self.close_pending();
            self.close_sub_spell();
            return true;
        }
        if let Some(m) = RE_SUB_SPELL_TARGET.captures(t) {
            self.close_pending();
            let target = Self::ref_entity_id(&m[1]).filter(|id| *id > 0);
            if let (Some(frame), Some(id)) = (self.sub_spells.last_mut(), target) {
                frame.targets.push(id);
            }
            return true;
        }
        false
    }

    /// 入栈一段特效：prefab 取 `SpellPrefabGUID=` 冒号前；`Source=0` 时用所在块的发起实体
    /// （不在块内则为 0）。只读引用里的 id，不回写实体表。
    pub(super) fn open_sub_spell(&mut self, prefab_guid: &str, source: &str) {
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
        self.sub_spells.push(SubSpellFrame {
            prefab: prefab.to_owned(),
            source_entity_id,
            depth: self.play_stack.len(),
            targets: Vec::new(),
        });
    }

    /// `SUB_SPELL_END`：出栈；白名单 prefab（[`SUB_SPELL_PREFABS`]）发事件，来源卡号与控制者按此刻
    /// 的实体表取（来源为 0 时卡号空、控制者 0，仍然发出，由消费侧决定）。战棋不发。
    pub(super) fn close_sub_spell(&mut self) {
        let Some(frame) = self.sub_spells.pop() else {
            return;
        };
        if self.is_bg() || !SUB_SPELL_PREFABS.contains(&frame.prefab.as_str()) {
            return;
        }
        let source = frame.source_entity_id;
        self.emit(PowerEvent::SubSpellEnd {
            prefab: frame.prefab,
            source_entity_id: source,
            source_card_id: self.card_id_of(source),
            controller: self.controller_of(source),
            targets: frame.targets,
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
            // 伤害量畸形时不当 0，这次伤害不计
            self.pending_damage_meta = (&meta[1] == "DAMAGE" && count > 0 && !self.is_bg())
                .then(|| strict_int(&meta[2]))
                .flatten()
                .map(|amount| (amount, count, count == 1));
            self.pending_joust_infos = if &meta[1] == "JOUST" { count } else { 0 };
            return true;
        }
        if let Some((amount, remaining, single)) = self.pending_damage_meta {
            if let Some(info) = RE_META_INFO.captures(t) {
                self.pending_damage_meta =
                    (remaining > 1).then_some((amount, remaining - 1, single));
                if let Some(id) = self.resolve_ref(&info[1]) {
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
                self.emit_joust(&info[1]);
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
        for tag in ["SILENCED", "FROZEN", "VENOMOUS"].into_iter().chain(
            hm_contract::types::TRACKED_MECHANICS
                .iter()
                .map(|m| m.as_str()),
        ) {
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
            if let Some(value) = self.tag_of(id, "ATK").map(str::to_owned) {
                self.emit_combat_tag(id, "ATK", &value);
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
        let being_played = self
            .play_stack
            .iter()
            .any(|b| b.block_type == "PLAY" && b.entity_id == id);
        let ZoneObservation {
            creator_card_id,
            creator_dbf_id,
            block_ctx,
        } = self
            .emit_observed
            .take()
            .unwrap_or_else(|| self.zone_observation(id));
        // 触发揭示 vs 被摧毁：离开 SECRET 区且处于该奥秘自己的 TRIGGER 块内才算触发
        // （照明弹 / 秘法吞噬者的摧毁走 POWER 块，不应作废其他奥秘的排除）
        let secret_triggered = from == "SECRET"
            && to != "SECRET"
            && self
                .play_stack
                .iter()
                .any(|b| b.block_type == "TRIGGER" && b.entity_id == id);
        if let Some(seq) = block_ctx.first_play_zone_seq.map(NonZeroI64::get) {
            if let Some(frame) = self.play_stack.iter_mut().find(|b| b.seq == seq) {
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
            block_ctx,
        };
        self.emit(ev);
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
        let counted_card = !self.is_bg()
            && self
                .play_stack
                .last()
                .is_some_and(|b| self.tag_of(b.entity_id, "CARDTYPE") != Some("HERO_POWER"));
        if let Some(frame) = self.play_stack.last_mut().filter(|b| {
            b.block_type == "PLAY" && b.actor_controller == player_id && player_id != 0 && spent > 0
        }) {
            let total = frame.payment.map_or(0, |(_, _, n)| n).saturating_add(spent);
            frame.payment = Some((player_id, id, total));
            if counted_card && total == 2 && frame.payment_order.is_none() {
                self.two_mana_payment_order = self.two_mana_payment_order.saturating_add(1);
                let order = self.two_mana_payment_order;
                frame.payment_order = Some(order);
            }
        }
    }

    /// CREATOR 标签值为创建者实体 id，解析其 cardId；CREATOR_DBID 直接透传 dbfId。
    pub(super) fn zone_observation(&mut self, id: i64) -> ZoneObservation {
        let observed = ZoneObservation {
            creator_card_id: self.creator_card_id_of(id),
            creator_dbf_id: self.tag_of(id, "CREATOR_DBID").and_then(int_or_none),
            block_ctx: self.zone_block_ctx(id),
        };
        if let Some(seq) = observed.block_ctx.first_play_zone_seq.map(NonZeroI64::get) {
            if let Some(frame) = self.play_stack.iter_mut().find(|b| b.seq == seq) {
                frame.first_zone_payment = Some(observed.block_ctx.play_payment);
            }
        }
        observed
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
            .rfind(|b| b.block_type == "PLAY" && b.entity_id == id);
        let (play_target, play_target_entity, play_payment, origin) = if self.is_bg() {
            (
                crate::events::PlayTargetObservation::default(),
                None,
                None,
                None,
            )
        } else {
            (
                own_play.map(|b| b.play_target.clone()).unwrap_or_default(),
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
            .find(|b| matches!(b.block_type.as_str(), "POWER" | "TRIGGER"));
        ZoneBlockCtx {
            block_seq: top.map(|b| b.seq),
            block_controller: top.map_or(0, |b| b.actor_controller),
            creator_controller: if creator_eid > 0 && self.entities.contains_key(&creator_eid) {
                self.controller_of(creator_eid)
            } else {
                0
            },
            in_game_reset: self.play_stack.iter().any(|b| b.block_type == "GAME_RESET"),
            play_target,
            play_target_entity,
            play_payment,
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
            .rfind(|b| b.block_type == "PLAY" && b.entity_id == source)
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
            frame.play_target.set(crate::events::PlayTarget::Unknown);
            frame.play_target_conflicted = true;
            return;
        }
        if target.is_some_and(|id| id > 0) {
            frame.target_entity_id = target;
            frame.play_target.set(observed);
        }
    }

    /// 实体若是某个进行中 PLAY 块的发起者，返回该块开始时的控制者（最内层那个；0 视为未知）。
    pub(super) fn play_actor_controller(&self, id: i64) -> Option<i64> {
        self.play_stack
            .iter()
            .rev()
            .find(|b| b.block_type == "PLAY" && b.entity_id == id)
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
