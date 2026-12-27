//! 发现、攻击、伤害、脚本与实体链接及明牌揭示处理。

use indexmap::IndexMap;

use crate::card_id::strip_set_prefix;
use crate::events::PowerEvent;
use hm_contract::types::{DeckKnownSource, EffectKind};

use crate::rules::secrets::{SecretTrigger, SecretTriggerCtx};
use crate::tracker::session::{DiscoverSession, HandGained, MinionInPlay, PlayedPoolEvidence};
use crate::tracker::{model::EffectEntry, Tracker};

use super::{
    card_has_mechanic, script_data_slot, script_num, AttackEv, DamageEv, RevealEv,
    SecretTriggerQueue, TagEv, ZoneEv, CONFLUX_FUTURE, RECENT_DISCOVERS_MAX,
};

impl Tracker {
    /* ═══════════ creatorUpdate ═══════════ */

    /* ═══════════ entityTag ═══════════ */

    /* ═══════════ playerTag / discover / attack / damage / counts ═══════════ */

    pub(super) fn on_discover(&mut self, raw: &PowerEvent, session: DiscoverSession) {
        let source_card_id = session.source_card_id.as_deref();
        let source_entity_id = session.source_entity_id;
        let player_id = session.player_id;
        if let Some(source) = source_entity_id.filter(|_| source_card_id == Some("CATA_614")) {
            self.cs.history.informant_outcomes.swap_remove(&source);
        }
        if player_id == Some(self.cs.my_player_id)
            && source_card_id.map(strip_set_prefix) == Some(crate::card_id::AYA)
        {
            if let Some(source) = source_entity_id {
                self.cs.aya_choices.shift_remove(&source);
            }
        }
        if self
            .local_player_id()
            .is_some_and(|id| Some(id) == player_id)
            && source_card_id.is_some_and(|id| {
                self.rules
                    .card_families()
                    .is_some_and(|f| f.is_discover_map(id))
            })
        {
            self.cs
                .map_offers
                .insert(session.choice_id, session.clone());
        }
        self.note_assemble_offers(&session);
        self.note_rightmost_hand_discover(&session);
        self.note_sideboard_offers(player_id, source_card_id, &session.cards);
        // 我方无面谜团给出的两张
        self.note_faceless_offer(
            player_id,
            source_card_id,
            session.cards.iter().map(|c| c.card_id.clone()).collect(),
        );
        self.cs.discover = Some(session.clone());
        // 迟到的 EntitiesChosen 按 choiceId 归因
        self.cs.recent_discovers.insert(session.choice_id, session);
        while self.cs.recent_discovers.len() > RECENT_DISCOVERS_MAX {
            let Some(oldest) = self.cs.recent_discovers.keys().next().copied() else {
                break;
            };
            self.cs.recent_discovers.shift_remove(&oldest);
        }
        // 饰品 / 黑暗赠礼选择时刻登记候选（选择统计与落库）
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.on_bg_discover(ctx, raw));
        }
    }

    pub(super) fn note_informant_outcome(
        &mut self,
        controller: i64,
        outcome: &crate::events::InformantOutcome,
    ) {
        if controller <= 0 || self.cs.my_player_id <= 0 || self.bg.bg_mode {
            return;
        }
        let Some(class) = self
            .infer_informant_class(outcome.offered.iter().map(String::as_str))
            .map(str::to_owned)
        else {
            return;
        };
        let history = &mut self.cs.history;
        if let Some(seq) = outcome
            .play_seq
            .filter(|_| controller != self.cs.my_player_id)
        {
            history.opp_play_pools.insert(
                (outcome.source_entity, seq),
                PlayedPoolEvidence::InformantClass(class.clone()),
            );
        }
        history
            .informant_outcomes
            .insert(outcome.source_entity, (controller, class));
    }

    /// 结束发现会话。
    pub(super) fn on_discover_end(
        &mut self,
        choice_id: Option<i64>,
        hidden_discover: Option<(i64, &str)>,
    ) {
        // 饰品 / 黑暗赠礼的选择窗口关闭
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.on_bg_discover_end(ctx, choice_id));
        }
        let current_choice = self.cs.discover.as_ref().map(|d| d.choice_id);
        // choiceId 比对
        let d = match choice_id {
            Some(cid) if current_choice != Some(cid) => self.cs.recent_discovers.get(&cid).cloned(),
            _ => self.cs.discover.clone(),
        };
        if let Some(d) = &d {
            self.remember_first_corrupted_offer(d);
            self.note_assemble_offers(d);
            if !self.bg.bg_mode {
                let has_discover = d
                    .source_card_id
                    .as_deref()
                    .and_then(|id| self.cards.get_by_alias(id))
                    .is_some_and(|c| card_has_mechanic(Some(c), "DISCOVER"));
                if has_discover {
                    if d.player_id.is_none() || d.player_id == Some(self.cs.my_player_id) {
                        self.cs.history.my_discovers += 1;
                    } else if d.player_id.is_some_and(|p| p > 0) {
                        self.cs.history.opp_discovers += 1;
                    }
                }
            }
            self.cs.recent_discovers.shift_remove(&d.choice_id);
        } else if let Some((pid, src)) = hidden_discover {
            if !self.bg.bg_mode && pid > 0 {
                let has_discover = self
                    .cards
                    .get_by_alias(src)
                    .is_some_and(|c| card_has_mechanic(Some(c), "DISCOVER"));
                if has_discover {
                    if pid == self.cs.my_player_id {
                        self.cs.history.my_discovers += 1;
                    } else {
                        self.cs.history.opp_discovers += 1;
                    }
                }
            }
        }
        let is_current = d.as_ref().map(|d| d.choice_id) == current_choice && d.is_some();
        self.finish_live_assembly(choice_id);
        if is_current || choice_id.is_none() {
            if let Some(closed) = self.match_started_at().zip(current_choice) {
                self.closed_assembly_choice = Some(closed);
            }
            self.cs.discover = None;
            self.set_live_assembly(None);
        }
    }

    fn remember_first_corrupted_offer(&mut self, choice: &DiscoverSession) {
        let source = crate::card_id::FIRST_CORRUPTED;
        let Some(player) = self.local_player_id() else {
            return;
        };
        if self.bg.bg_mode
            || choice.player_id != Some(player)
            || choice.source_card_id.as_deref() != Some(source)
        {
            return;
        }
        let [first, second, third] = choice.cards.as_slice() else {
            return;
        };
        let options = [first.entity_id, second.entity_id, third.entity_id];
        if options.into_iter().any(|id| id <= 0)
            || options[0] == options[1]
            || options[0] == options[2]
            || options[1] == options[2]
        {
            return;
        }
        if let Some(entity) = choice.source_entity_id.filter(|&entity| {
            self.cs
                .minions_in_play
                .get(&entity)
                .is_some_and(|minion| minion.controller == player && minion.card_id == source)
                || (self.cs.pending_hand_exits.contains(&entity)
                    && self.cs.my_hand.get(&entity).map(String::as_str) == Some(source))
        }) {
            self.cs
                .first_corrupted_offers
                .insert(entity, choice.clone());
        }
    }

    /// 处理攻击观测。
    pub(super) fn on_attack(&mut self, ev: AttackEv<'_>) {
        let AttackEv {
            attacker_controller,
            attacker_is_hero,
            target_controller,
            target_is_hero,
            target_has_divine_shield,
            has_redirect_target,
            attack_resolution,
            action,
        } = ev;
        // 战棋：战斗阶段内首攻冻结阵容；招募阶段的攻击不算开战
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.on_bg_attack(ctx));
        }
        // 本局英雄攻击次数（战棋战斗不计）
        if !self.bg.bg_mode && attacker_is_hero && attacker_controller > 0 {
            if attacker_controller == self.cs.my_player_id {
                self.cs.history.hero_attacks.mine += 1;
            } else {
                self.cs.history.hero_attacks.opp += 1;
            }
            *self
                .cs
                .hero_attacks_this_turn
                .entry(attacker_controller)
                .or_insert(0) += 1;
        }
        // 本局友方角色攻击次数（`card-support-questions.md` Q17，穆拉丁的奋战；每个攻击块一次，战棋战斗不计）
        if !self.bg.bg_mode && attacker_controller > 0 {
            if attacker_controller == self.cs.my_player_id {
                self.cs.history.friendly_attacks.mine += 1;
            } else {
                self.cs.history.friendly_attacks.opp += 1;
            }
        }
        if let Some(action) = action {
            self.settle_secret_elims_before(action.seq);
        } else {
            self.settle_play_secret_elims();
        }
        if attacker_controller != self.cs.my_player_id {
            // 对手攻击是可确认动作边界
            self.begin_secret_action();
        } else if attacker_controller == self.cs.my_player_id
            && target_controller != self.cs.my_player_id
        {
            self.begin_secret_action();
            // 奥秘在其控制者（对手）回合不触发
            if self.cs.game.my_turn {
                let extra = SecretTriggerCtx {
                    attacker_is_hero: Some(attacker_is_hero),
                    target_has_divine_shield,
                    has_redirect_target,
                    ..SecretTriggerCtx::default()
                };
                let trigger_attack = |tracker: &mut Self, trigger| {
                    tracker.queue_secret_trigger(SecretTriggerQueue {
                        trigger,
                        extra: Some(&extra),
                        require_in_play_entity_id: None,
                        played_minion_entity_id: None,
                        play: None,
                        require_minion_target: false,
                        action,
                        attack_resolution,
                    });
                };
                trigger_attack(self, SecretTrigger::AttackAny);
                if !attacker_is_hero {
                    trigger_attack(self, SecretTrigger::AttackByMinion);
                }
                if target_is_hero {
                    trigger_attack(self, SecretTrigger::AttackHero);
                    if !attacker_is_hero {
                        trigger_attack(self, SecretTrigger::AttackHeroByMinion);
                    }
                } else {
                    trigger_attack(self, SecretTrigger::AttackMinion);
                }
            }
        }
    }

    /// 处理伤害观测。
    pub(super) fn on_damage(&mut self, ev: DamageEv<'_>) {
        if let Some(action) = ev.secret_action {
            self.settle_secret_elims_before(action.seq);
        }
        // 火炬 `CATA_585`：记录伤害溢出量供同块回手实体继承。
        if !self.bg.bg_mode && ev.amount > 0 {
            if let Some(attacker) = ev.attacker_entity_id {
                let attacker_card = self
                    .cs
                    .my_hand
                    .get(&attacker)
                    .map(String::as_str)
                    .or_else(|| {
                        self.cs
                            .opp_hand
                            .get(&attacker)
                            .and_then(|h| self.projected_opp_hand_card_id(h))
                    })
                    .or_else(|| {
                        self.cs
                            .grave_entity_cards
                            .get(&attacker)
                            .map(String::as_str)
                    })
                    .or_else(|| self.cs.effects.get(&attacker).map(|e| e.card_id.as_str()));
                if attacker_card.map(strip_set_prefix) == Some("CATA_585") {
                    let base = self
                        .cs
                        .script_data_num1
                        .get(&attacker)
                        .copied()
                        .filter(|&n| n > 0)
                        .or_else(|| self.cs.stored_hand_damage.get(&attacker).copied())
                        .unwrap_or(8);
                    let sp = ev
                        .attacker_controller
                        .map(|c| {
                            let s = self.cs.spell_power.get(&c).copied().unwrap_or(0)
                                + self.cs.temporary_spell_power.get(&c).copied().unwrap_or(0);
                            s.max(0)
                        })
                        .unwrap_or(0);
                    let excess = (base + sp - ev.amount).max(0);
                    if excess > 0 {
                        if self.cs.torch_pending_excess.len() >= 8 {
                            self.cs.torch_pending_excess.shift_remove_index(0);
                        }
                        self.cs.torch_pending_excess.insert(attacker, excess);
                    }
                }
            }
        }
        // 本回合英雄受击次数
        self.note_hero_hit_this_turn(ev);
        // 己方回合内英雄受到的伤害，以及本回合双方英雄各自受到的伤害（累计饱和：畸形日志的极值不得溢出）
        if !self.bg.bg_mode && ev.is_hero && ev.controller > 0 {
            if ev.amount > 0 {
                if ev.controller == self.cs.my_player_id {
                    self.cs.hero_damage_taken_this_turn.mine = self
                        .cs
                        .hero_damage_taken_this_turn
                        .mine
                        .saturating_add(ev.amount);
                } else {
                    self.cs.hero_damage_taken_this_turn.opp = self
                        .cs
                        .hero_damage_taken_this_turn
                        .opp
                        .saturating_add(ev.amount);
                }
            }
            if ev.controller == self.cs.my_player_id {
                if self.cs.game.my_turn {
                    self.cs.history.damage_on_turn.mine = self
                        .cs
                        .history
                        .damage_on_turn
                        .mine
                        .saturating_add(ev.amount);
                    if ev.amount > 0 {
                        self.cs.history.damage_on_turn_hits.mine =
                            self.cs.history.damage_on_turn_hits.mine.saturating_add(1);
                    }
                }
            } else if !self.cs.game.my_turn {
                self.cs.history.damage_on_turn.opp =
                    self.cs.history.damage_on_turn.opp.saturating_add(ev.amount);
                if ev.amount > 0 {
                    self.cs.history.damage_on_turn_hits.opp =
                        self.cs.history.damage_on_turn_hits.opp.saturating_add(1);
                }
            }
        }
        // 清算（CS3_016）：归因 + 回合闸门 + 攻击者存活门。打在英雄身上被护甲吸收的部分也算（`card-support-questions.md`
        // 按已确认的吸收口径清算；`amount` 本身含吸收量，吸收量未知就不给
        if self.cs.game.my_turn
            && ev.attacker_entity_id.is_some()
            && ev.attacker_controller == Some(self.cs.my_player_id)
            && ev.attacker_is_minion == Some(true)
        {
            let extra = SecretTriggerCtx {
                minion_damage_dealt: if ev.is_hero {
                    ev.armor_absorbed.map(|_| ev.amount)
                } else {
                    Some(ev.amount)
                },
                ..SecretTriggerCtx::default()
            };
            self.fire_secret_trigger_for_play(
                SecretTrigger::MinionDealtDamage,
                Some(&extra),
                ev.attacker_entity_id,
                None,
                ev.secret_action,
            );
        }
        // 非公平游戏：我方回合对手英雄受伤（`Meta=DAMAGE` 含护甲吸收的部分，护甲被打掉也算）
        if !self.bg.bg_mode
            && self.cs.game.my_turn
            && ev.is_hero
            && ev.controller > 0
            && ev.controller != self.cs.my_player_id
            && ev.amount > 0
        {
            self.fire_secret_trigger_for_play(
                SecretTrigger::OwnerHeroDamaged,
                None,
                None,
                None,
                ev.secret_action,
            );
            if let Some(damaged) = self.cs.opp_hero_damaged_on_my_turn.as_mut() {
                *damaged = true;
            }
        }
    }

    /// `TAG_SCRIPT_DATA_NUM_1/2` 的作废标记：这次观测作废（[`script_num`] 为 `None`）就把实体记进
    /// `script_data_invalid`，正常观测（含 0）移除；效果进度读到作废实体回「不知道」。效果离场时由 `effects` 的清理一并移除。
    pub(super) fn note_script_data_validity(&mut self, ev: &TagEv<'_>) {
        let key = (ev.entity_id, script_data_slot(ev.tag));
        if script_num(ev).is_none() {
            self.cs.script_data_invalid.insert(key);
        } else {
            self.cs.script_data_invalid.shift_remove(&key);
        }
    }

    /* ═══════════ 未来的时光流汇（TIME_436t2） ═══════════ */

    /// 「发现并召唤一条消耗 ≥5 的龙，并获取一张它的复制」：复制进手的身份 = **同一次使用**里这座地标刚召唤到场的
    /// 那只随从。Firestone `cards/conflux-future.ts` 的 `guessCardId` 是在**当前场上**取 `creatorEntityId == 地标实体`
    /// 里最新的一个；我们没有逐实体的场面快照，用「同一个块」代替「刚刚、还在场」：一次使用在日志里就是一个块，
    /// 召唤与复制进手都在里面。两边都记。创建者实体取解析器块上下文里的来源事实（`CREATOR` 的实体 id 与
    /// 它当时的卡号）；没有块上下文（JSON / 手写事件）或不在任何块里（重连快照把整手牌重放成顶层的 `CREATED→HAND`、
    /// 开局发牌）就既不记也不绑——拿不准不猜。
    ///
    /// * 随从 `→ PLAY`（非 PLAY→PLAY）且 `CREATOR` 是该地标：记为这个地标「本块召唤的」（块序号 + 卡号），
    ///   覆盖上一次使用的记录；随从离场不清——旧记录的块序号不会再出现，绑不到后面的复制；
    /// * `CREATED → HAND` 且 `CREATOR` 是该地标：只有记录的块序号与这次移动相同（同一次使用里刚召唤过）才绑给
    ///   这张手牌，首次写入为准；满场召唤不出来、只进复制的那次，块里没召唤就不绑；洗回牌库再抽回来的（DECK→HAND）
    ///   不绑；
    /// * 离手 / 变形：绑定作废（打出已揭示身份）。
    pub(super) fn note_conflux_future_zone(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode {
            return;
        }
        if ev.identity_changed || (ev.from == "HAND" && ev.to != "HAND") {
            self.cs
                .history
                .conflux_hand_guess
                .shift_remove(&ev.entity_id);
        }
        let Some(creator) = ev
            .block_ctx
            .origin
            .as_deref()
            .and_then(|o| o.creator.as_ref())
            .filter(|c| c.entity_id > 0 && c.entity_id != ev.entity_id)
        else {
            return;
        };
        let creator_card = if creator.card_id.is_empty() {
            ev.creator_card_id.unwrap_or_default()
        } else {
            creator.card_id.as_str()
        };
        if strip_set_prefix(creator_card) != CONFLUX_FUTURE {
            return;
        }
        // 同一次使用 = 同一个块；不在任何块里的移动（快照重放、顶层行）没有「这次使用」可言
        let Some(block_seq) = ev.block_ctx.block_seq else {
            return;
        };
        if ev.to == "PLAY" && ev.from != "PLAY" {
            if !ev.card_id.is_empty() && self.zone_card_type(ev).as_deref() == Some("MINION") {
                self.cs
                    .history
                    .conflux_latest_summon
                    .insert(creator.entity_id, (block_seq, ev.card_id.to_owned()));
            }
        } else if ev.to == "HAND" && ev.from == "CREATED" {
            let same_use = self
                .cs
                .history
                .conflux_latest_summon
                .get(&creator.entity_id)
                .filter(|(seq, _)| *seq == block_seq);
            if let Some((_, summoned)) = same_use {
                self.cs
                    .history
                    .conflux_hand_guess
                    .entry(ev.entity_id)
                    .or_insert_with(|| summoned.clone());
            }
        }
    }

    pub(super) fn note_archaedas_hammer_spell(
        &mut self,
        weapon: i64,
        controller: i64,
        card_id: &str,
    ) {
        if self.cs.game.in_game && !self.bg.bg_mode && weapon > 0 && controller > 0 {
            self.cs
                .history
                .archaedas_hammer_spells
                .insert(weapon, (controller, card_id.to_owned()));
        }
    }

    /// 实体关联标签。`DISPLAY_CARD_ON_MOUSEOVER`（1078）=
    /// 关联牌 dbfId，`TAG_SCRIPT_DATA_ENT_1`（4）= 另一实体的 id，`SHATTERED`（4240）= 时间之沙创建的牌碎裂过。
    /// 解析器只转发正值 / `=1`，这里仍按值清掉（JSON 回放与将来放宽口径都对）。不按卡号过滤：标签挂在哪个实体
    /// 就记哪个（1078 / 4 也被别的牌用），查询时由卡号分派（`Tracker::entity_link_related`）。战棋不记。
    pub(super) fn note_entity_link_tags(&mut self, ev: &TagEv<'_>) {
        if self.bg.bg_mode || ev.entity_id <= 0 {
            return;
        }
        match ev.tag {
            "DISPLAY_CARD_ON_MOUSEOVER" => {
                if ev.value > 0 {
                    self.cs.linked_dbf.insert(ev.entity_id, ev.value);
                } else {
                    self.cs.linked_dbf.shift_remove(&ev.entity_id);
                }
            }
            "TAG_SCRIPT_DATA_ENT_1" => {
                if ev.value > 0 {
                    self.cs.linked_entity.insert(ev.entity_id, ev.value);
                } else {
                    self.cs.linked_entity.shift_remove(&ev.entity_id);
                }
            }
            "CARDTEXT_ENTITY_0" | "CARDTEXT_ENTITY_1" => {
                let slot = usize::from(ev.tag == "CARDTEXT_ENTITY_1");
                if ev.value > 0 {
                    self.cs
                        .entity_cardtext_entities
                        .entry(ev.entity_id)
                        .or_default()[slot] = Some(ev.value);
                } else if let Some(pair) = self.cs.entity_cardtext_entities.get_mut(&ev.entity_id) {
                    pair[slot] = None;
                    if pair.iter().all(Option::is_none) {
                        self.cs.entity_cardtext_entities.shift_remove(&ev.entity_id);
                    }
                }
            }
            "SHATTERED" => {
                if ev.value == 1 {
                    self.cs.shattered.insert(ev.entity_id);
                } else {
                    self.cs.shattered.shift_remove(&ev.entity_id);
                }
            }
            _ => {}
        }
    }

    /// 关联标签随实体走：进 `SETASIDE` / `REMOVEDFROMGAME` 时清（同 Q8 `forget_q8_entity`）。创建进 `SETASIDE` 的
    /// 不清——定义块里的标签在 `CREATED→SETASIDE` 之前发出（恐怖之卵就是先在 SETASIDE 建好再上场）。变形也不清：
    /// 阿扎达斯之锤本身就是被发现的法术 `CHANGE_ENTITY` 变来的，新身份的 1078 同样先于 Zone 到；没带标签的
    /// 新身份不在分派表里，查不到。洗回牌库 / 进墓地都留着（学徒洗回牌库仍要列那张法术）。
    ///
    /// 同时维护 `setaside_identity`：带卡号进 SETASIDE 的实体记下身份（乌索尔的光环要重放的复制就放在那里），
    /// 离开 SETASIDE 的清掉。
    pub(super) fn note_entity_link_zone(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode {
            return;
        }
        if ev.from == "SETASIDE" && ev.to != "SETASIDE" {
            self.cs.setaside_identity.shift_remove(&ev.entity_id);
        }
        if ev.to == "SETASIDE" && !ev.card_id.is_empty() {
            self.cs
                .setaside_identity
                .insert(ev.entity_id, ev.card_id.to_owned());
        }
        if ev.from == "CREATED" || !matches!(ev.to, "SETASIDE" | "REMOVEDFROMGAME") {
            return;
        }
        self.cs.linked_dbf.shift_remove(&ev.entity_id);
        self.cs.linked_entity.shift_remove(&ev.entity_id);
        self.cs.entity_cardtext_entities.shift_remove(&ev.entity_id);
        self.cs
            .history
            .archaedas_hammer_spells
            .swap_remove(&ev.entity_id);
        self.cs.shattered.shift_remove(&ev.entity_id);
    }

    /// 在 SETASIDE 里被揭示 / 换身份的实体（对手乌索尔的法术复制先匿名建在 SETASIDE，再 `SHOW_ENTITY` 揭示）：
    /// 记下身份供 `TAG_SCRIPT_DATA_ENT_1` 反查。战棋不记。
    pub(super) fn note_entity_link_reveal(&mut self, entity_id: i64, card_id: &str, zone: &str) {
        if self.bg.bg_mode || zone != "SETASIDE" || card_id.is_empty() {
            return;
        }
        self.cs
            .setaside_identity
            .insert(entity_id, card_id.to_owned());
    }

    /// `USE_ALTERNATE_CARD_TEXT`（955）按实体存——锐目侦察兵 `EDR_950` 在我方手里且为 1 时，
    /// 它的 `TAG_SCRIPT_DATA_NUM_6`（`note_q8_history_tag` 已存）是牌库顶那张牌的 dbfId（`pools.rs` 消费）。
    /// 0 / 负值删键（0 = 侦察兵不再知道下一张）。解析器不按区域 / 卡号过滤，这里也只按实体存；战棋不记。
    pub(super) fn note_alt_card_text(&mut self, ev: &TagEv<'_>) {
        if self.bg.bg_mode || ev.tag != "USE_ALTERNATE_CARD_TEXT" || ev.entity_id <= 0 {
            return;
        }
        if ev.value > 0 {
            self.cs.alt_text.insert(ev.entity_id, ev.value);
        } else {
            self.cs.alt_text.shift_remove(&ev.entity_id);
        }
    }

    /// Q17 第 5b 批：动物伙伴升级特效（`CATAFX_TamePet_Reveal_Super` / `CATAFX_TamePet_Reveal_Fadeout_Super`）的
    /// `SUB_SPELL_END`，来源卡是驯服宠物 / 迁徙的雷象 / 自由漫步 → 记一次生效（Firestone `animal-companion-buffs.ts`：
    /// 来源实体即「缓冲实体」；该侧此后的伙伴费用按这份账累加，`Tracker::animal_companion_target_cost`）。两个 prefab
    /// 可能同一次效果各发一条，按来源实体去重；来源解析不到（实体 0 / 卡号空且查不到身份）不记。战棋不记。
    pub(in crate::tracker) fn note_tame_pet_sub_spell(
        &mut self,
        prefab: &str,
        source_entity_id: i64,
        source_card_id: &str,
        controller: i64,
    ) {
        const TAME_PET_PREFABS: [&str; 2] = [
            "CATAFX_TamePet_Reveal_Super",
            "CATAFX_TamePet_Reveal_Fadeout_Super",
        ];
        if self.bg.bg_mode
            || controller <= 0
            || source_entity_id <= 0
            || !TAME_PET_PREFABS.contains(&prefab)
        {
            return;
        }
        let card_id = if source_card_id.is_empty() {
            self.known_card_id_of_entity(source_entity_id)
        } else {
            source_card_id.to_owned()
        };
        if card_id.is_empty()
            || !self.rules.counter_table_contains(
                crate::tracker::rules_api::CounterTable::AnimalCompanionUpgradeIds,
                &card_id,
            )
            || self
                .cs
                .history
                .companion_upgrades
                .iter()
                .any(|u| u.entity_id == source_entity_id)
        {
            return;
        }
        self.cs
            .history
            .companion_upgrades
            .push(crate::tracker::session::CompanionUpgrade {
                controller,
                entity_id: source_entity_id,
                card_id,
            });
    }

    /// 更新已观测的区域张数。
    pub(super) fn on_counts(&mut self, hand: &IndexMap<String, i64>, deck: &IndexMap<String, i64>) {
        let my = self.cs.my_player_id;
        let mut pids: Vec<i64> = Vec::new();
        for key in hand.keys().chain(deck.keys()) {
            let Ok(p) = key.parse::<i64>() else { continue };
            if p > 0 && p != my && !pids.contains(&p) {
                pids.push(p);
            }
        }
        let opp_id = self.resolve_opp_pid(Some(&pids));
        let get = |m: &IndexMap<String, i64>, pid: i64| -> i64 {
            if pid == 0 {
                0
            } else {
                m.get(&pid.to_string()).copied().unwrap_or(0)
            }
        };
        // 张数下限为 0。
        self.cs.counts = crate::tracker::session::Counts {
            hand: crate::tracker::session::PerSide {
                mine: get(hand, my).max(0),
                opp: get(hand, opp_id).max(0),
            },
            hand_known: crate::tracker::session::PerSide {
                mine: my > 0 && hand.get(&my.to_string()).is_some_and(|n| *n >= 0),
                opp: opp_id > 0 && hand.get(&opp_id.to_string()).is_some_and(|n| *n >= 0),
            },
            deck: crate::tracker::session::PerSide {
                mine: get(deck, my).max(0),
                opp: get(deck, opp_id).max(0),
            },
            deck_known: crate::tracker::session::PerSide {
                mine: my > 0 && deck.get(&my.to_string()).is_some_and(|n| *n >= 0),
                opp: opp_id > 0 && deck.get(&opp_id.to_string()).is_some_and(|n| *n >= 0),
            },
        };
        self.cs.history.deck_ends.mine.awaiting_count = false;
        self.cs.history.deck_ends.opp.awaiting_count = false;
        // 对齐 Firestone `forgetAdditionalKnownCardsWhenDeckEmpty`：仅在实时离库使牌库归零时清理残留已知牌库行（重连快照期间不误清）。
        let deck_exit = std::mem::take(&mut self.cs.deck_exit_pending);
        if deck_exit.opp && self.cs.counts.deck_known.opp && self.cs.counts.deck.opp == 0 {
            self.cs.history.deck_known.opp.clear();
            self.cs.history.deck_ends.opp = crate::tracker::session::DeckEnds::default();
            self.cs.history.deck_dredged.opp.clear();
            self.cs.history.opp_anonymous_dredged_top = None;
            if opp_id > 0 {
                self.cs
                    .history
                    .deck_positions
                    .retain(|_, (ctrl, _)| *ctrl != opp_id);
                // R17.3-07：对手牌库归零时同步清理残留对手碧阿崔克丝副本。
                self.clear_beatrix_deck_copies(opp_id);
            }
        }
        if deck_exit.mine && self.cs.counts.deck_known.mine && self.cs.counts.deck.mine == 0 {
            self.cs.history.deck_known.mine.clear();
            self.cs.history.deck_ends.mine = crate::tracker::session::DeckEnds::default();
            self.cs.history.deck_dredged.mine.clear();
            if my > 0 {
                self.cs
                    .history
                    .deck_positions
                    .retain(|_, (ctrl, _)| *ctrl != my);
                self.clear_beatrix_deck_copies(my);
            }
        }
    }

    /* ═══════════ reveal / joust ═══════════ */

    /// 处理身份揭示；raw 原样交给战棋实现。
    pub(super) fn on_reveal(&mut self, raw: &PowerEvent, ev: RevealEv<'_>) {
        self.note_hand_discovery_reveal(&ev);
        if !self.bg.bg_mode
            && ev.identity_changed == Some(true)
            && !ev.card_id.is_empty()
            && self.cs.my_player_id > 0
            && ev.controller > 0
        {
            if ev.controller == self.cs.my_player_id {
                let prev_id = match ev.zone {
                    "HAND" => self.cs.my_hand.get(&ev.entity_id).cloned(),
                    "PLAY" => self
                        .cs
                        .minions_in_play
                        .get(&ev.entity_id)
                        .map(|m| m.card_id.clone()),
                    "DECK" => self
                        .cs
                        .history
                        .deck_known
                        .mine
                        .get(&ev.entity_id)
                        .map(|e| e.card_id.clone()),
                    _ => None,
                };
                if let Some(orig) = prev_id.filter(|o| !o.is_empty() && o != ev.card_id) {
                    *self
                        .cs
                        .my_transformed
                        .entry((orig, ev.card_id.to_owned()))
                        .or_insert(0) += 1;
                }
            } else {
                let prev_id = match ev.zone {
                    "HAND" => self
                        .cs
                        .opp_hand
                        .get(&ev.entity_id)
                        .and_then(|r| r.visible_card_id())
                        .map(str::to_owned),
                    "PLAY" => self
                        .cs
                        .minions_in_play
                        .get(&ev.entity_id)
                        .map(|m| m.card_id.clone()),
                    "DECK" => self
                        .cs
                        .history
                        .deck_known
                        .opp
                        .get(&ev.entity_id)
                        .map(|e| e.card_id.clone()),
                    _ => None,
                };
                if let Some(orig) = prev_id.filter(|o| !o.is_empty() && o != ev.card_id) {
                    *self
                        .cs
                        .opp_transformed
                        .entry((orig, ev.card_id.to_owned()))
                        .or_insert(0) += 1;
                }
            }
        }
        if ev.identity_changed != Some(true) && !ev.card_id.is_empty() {
            self.move_repackaged_box(ev.entity_id, ev.controller, ev.card_id);
        }
        self.on_reveal_opp_and_transient(&ev);
        self.on_reveal_secrets(&ev);
        self.on_reveal_in_play(&ev);
        self.on_reveal_deck_and_hand(&ev);
        if self.bg.bg_mode && !ev.card_id.is_empty() {
            // 先更新 my_hand 身份，再让战棋重算变形后的牌池占用和三连提示。
            self.with_bg_ctx(|ops, ctx| ops.on_bg_reveal(ctx, raw));
            if matches!(ev.zone, "HAND" | "PLAY") {
                self.with_bg_ctx(|ops, ctx| ops.refresh_bg_pool_holding(ctx));
            }
        }
    }

    /// 身份揭示（1/4）：对手手牌/明牌揭示、变身清理、连接/虚空/品质。
    pub(super) fn on_reveal_opp_and_transient(&mut self, ev: &RevealEv<'_>) {
        let RevealEv {
            entity_id,
            card_id,
            controller,
            zone,
            premium,
            identity_changed,
            creator_card_id,
            ..
        } = *ev;
        if zone == "HAND" && identity_changed != Some(true) && !card_id.is_empty() {
            self.note_footsteps_reveal(entity_id, card_id);
        }
        if identity_changed == Some(true) {
            self.cs.forget_following_ghosts(Some(entity_id));
            self.unlink_opp_hand_copy_links(entity_id);
        }
        if zone == "PLAY"
            && controller > 0
            && self
                .rules
                .card_families()
                .is_some_and(|f| f.is_followup_enchant(card_id))
        {
            self.cs
                .followup_discover_enchants
                .insert(entity_id, (controller, None));
        } else if identity_changed == Some(true) {
            self.cs.followup_discover_enchants.swap_remove(&entity_id);
        }
        if zone == "HAND" && identity_changed != Some(true) && !card_id.is_empty() {
            self.reveal_icebelt_partner(entity_id, controller, card_id);
        }
        if identity_changed == Some(true) || card_id != crate::card_id::YSHAARJ_TITAN_BANE {
            self.cs.yshaarj_remaining.shift_remove(&entity_id);
        }
        if zone == "PLAY" && !card_id.is_empty() && identity_changed == Some(true) {
            if let Some(slot) = self.bg.bg_shop_slots.get_mut(&entity_id) {
                *slot = crate::bg::pool::bg_shop_slot(
                    entity_id,
                    slot.position,
                    card_id,
                    slot.minion_card_id.is_some(),
                    premium == 1,
                    &*self.cards,
                );
            }
        }
        self.with_bg_ctx(|ops, ctx| ops.note_bg_dark_gift(ctx, card_id));
        if zone == "SECRET"
            && identity_changed != Some(true)
            && !self.cs.opp_known_secrets.contains_key(&entity_id)
        {
            self.note_generated_secret_reveal(entity_id, controller, card_id, creator_card_id);
        }
        if controller > 0
            && controller != self.cs.my_player_id
            && matches!(zone, "HAND" | "PLAY")
            && identity_changed != Some(true)
            && !card_id.is_empty()
        {
            self.reveal_ordered_draw(entity_id, card_id);
            self.note_tea_set_face(entity_id, card_id, creator_card_id);
            self.propagate_card_copy_links(entity_id, card_id);
            self.note_pillar_hand_face(entity_id, card_id, creator_card_id);
            self.note_hand_transform_reveal(entity_id, card_id, creator_card_id);
            self.note_aya_coin_reveal(entity_id, card_id);
            if zone == "HAND" {
                if let Some(creator) = creator_card_id {
                    self.note_created_hand_reveal(entity_id, card_id, creator);
                }
                self.note_player_effect_reveal(entity_id, card_id, creator_card_id);
                if creator_card_id.is_none_or(|id| id == crate::card_id::SCION_OF_INSIGHT) {
                    self.remember_scion_choice(entity_id, Some(card_id));
                }
                self.note_fixed_hand_result(entity_id, card_id, creator_card_id);
                self.note_murozond_reveal(entity_id, card_id, creator_card_id);
                self.note_shaladrassil_reveal(entity_id, controller, card_id, creator_card_id);
            }
            if creator_card_id == Some(crate::card_id::BREAKOUT_ARCHITECT) {
                self.note_breakout_spell_reveal(entity_id, card_id, None);
            }
            if zone != "SETASIDE" {
                self.note_godfrey_card_resolved(entity_id, controller, card_id, creator_card_id);
            }
        }
        if identity_changed == Some(true) {
            let owner_mine = (controller > 0).then_some(controller == self.cs.my_player_id);
            self.cs.forget_board_grants(entity_id);
            self.forget_changed_identity(entity_id, owner_mine, zone == "DECK");
            if !card_id.is_empty() {
                // R17.11-04 / R17.13-02：公开 `CHANGE_ENTITY` 换脸时仍清理旧礼盒身份及当侧牌库 `origins`。
                self.forget_repackaged_identity(entity_id);
                if zone == "DECK" && controller > 0 && self.cs.my_player_id > 0 {
                    self.deck_ends_mut(controller)
                        .origins
                        .swap_remove(&entity_id);
                }
            }
            if card_id != crate::card_id::GODFREY_ATLAS {
                self.cs.godfrey_queues.shift_remove(&entity_id);
            }
        }
        if !card_id.is_empty() && card_id != crate::card_id::ECTOPLASM {
            self.cs.history.ectoplasm_births.swap_remove(&entity_id);
        }
        if identity_changed == Some(true) && card_id != crate::card_id::ARCHAEDAS_HAMMER {
            self.cs
                .history
                .archaedas_hammer_spells
                .swap_remove(&entity_id);
        }
        self.note_entity_link_reveal(entity_id, card_id, zone);
        if zone == "SETASIDE" && (!card_id.is_empty() || identity_changed == Some(true)) {
            if let Some(card) = self.cs.history.void_cards.get_mut(&entity_id) {
                card.card_id = card_id.to_owned();
            }
        }
        if premium > 0 {
            self.bg.bg_premium_entities.insert(entity_id);
        } else {
            self.bg.bg_premium_entities.shift_remove(&entity_id);
        }
    }

    /// 身份揭示（2/4）：奥秘区身份与排除同步。
    pub(super) fn on_reveal_secrets(&mut self, ev: &RevealEv<'_>) {
        let RevealEv {
            entity_id,
            card_id,
            controller,
            zone,
            ..
        } = *ev;
        if ev.identity_changed == Some(true) {
            self.cs.hidden_secret_plays.swap_remove(&entity_id);
        } else if zone == "SECRET" {
            self.reveal_hidden_secret_play(entity_id, controller, card_id);
        }
        // 身份揭示与离开奥秘区是两件事；仍在 SECRET 的明牌奥秘继续显示并计数。
        if zone != "SECRET"
            && self.cs.active_secrets.contains_key(&entity_id)
            && self
                .cs
                .last_opp_secret_response
                .is_none_or(|(_, answered)| answered != entity_id)
        {
            self.drop_responded_secret_elims();
        }
        self.exclude_revealed_secret(entity_id, card_id);
        if zone == "SECRET"
            && controller > 0
            && controller != self.cs.my_player_id
            && self.is_secret_card(Some(card_id))
        {
            self.cs.active_secrets.entry(entity_id).or_default();
            self.cs
                .opp_known_secrets
                .insert(entity_id, card_id.to_string());
        } else {
            self.cs.active_secrets.shift_remove(&entity_id);
            self.forget_secret_hand_origin(entity_id);
            self.cs.secret_creators.shift_remove(&entity_id);
            self.cs.opp_known_secrets.shift_remove(&entity_id);
        }
        if zone == "SECRET"
            && controller == self.cs.my_player_id
            && self.is_secret_card(Some(card_id))
        {
            self.cs
                .my_secret_cards
                .insert(entity_id, card_id.to_string());
        }
    }

    /// 身份揭示（3/4）：场上随从、持续物、英雄技能与奥秘区效果实体。
    pub(super) fn on_reveal_in_play(&mut self, ev: &RevealEv<'_>) {
        let RevealEv {
            entity_id,
            card_id,
            controller,
            zone,
            identity_changed,
            creator_dbf_id,
            creator_card_id,
            ..
        } = *ev;
        if zone == "PLAY" && !card_id.is_empty() {
            self.note_protoss_discount(
                entity_id,
                card_id,
                controller,
                creator_card_id,
                creator_dbf_id,
            );
            let card_type = self.card_type_exact(card_id);
            let current_power = self.cs.hero_power_entity.get(&controller).copied();
            if card_type.as_deref() == Some("HERO_POWER")
                && controller > 0
                && current_power.is_none_or(|active| active == entity_id)
            {
                self.register_hero_power(controller, entity_id, card_id);
            } else if current_power == Some(entity_id) && identity_changed == Some(true) {
                self.cs.hero_power_cards.shift_remove(&entity_id);
                if card_type.is_some() {
                    self.cs.hero_power_entity.shift_remove(&controller);
                }
            }
            let existing = self.cs.minions_in_play.get(&entity_id);
            let existing_seq = existing.map(|m| m.seq);
            let hand_play_turn = existing
                .filter(|m| {
                    identity_changed != Some(true)
                        && m.card_id == card_id
                        && m.controller == controller
                })
                .and_then(|m| m.hand_play_turn);
            match card_type.as_deref() {
                Some("MINION") => {
                    if identity_changed == Some(true)
                        && self.cs.game.in_game
                        && !self.bg.bg_mode
                        && self.cs.my_player_id > 0
                        && controller > 0
                        && controller != self.cs.my_player_id
                        && self
                            .cs
                            .minions_in_play
                            .get(&entity_id)
                            .is_some_and(|previous| {
                                previous.controller == controller && previous.card_id != card_id
                            })
                    {
                        self.cs
                            .history
                            .opp_summoned
                            .entry(card_id.to_owned())
                            .or_default()
                            .transformed_count += 1;
                    }
                    let entered_turn = existing.and_then(|m| m.entered_turn);
                    let seq = existing_seq.unwrap_or_else(|| {
                        self.cs.play_seq += 1;
                        self.cs.play_seq
                    });
                    self.cs.minions_in_play.insert(
                        entity_id,
                        MinionInPlay {
                            controller,
                            card_id: card_id.to_string(),
                            seq,
                            hand_play_turn,
                            entered_turn,
                        },
                    );
                    self.cs.unknown_type_in_play.shift_remove(&entity_id);
                    self.cs.effects.shift_remove(&entity_id);
                }
                Some(_) => {
                    self.cs.minions_in_play.shift_remove(&entity_id);
                    self.clear_constructed_board_combat(entity_id);
                    self.cs.unknown_type_in_play.shift_remove(&entity_id);
                    if let Some(kind) = self.play_effect_kind(card_id) {
                        if let Some(effect) = self
                            .cs
                            .effects
                            .get_mut(&entity_id)
                            .filter(|e| e.card_id == card_id && e.kind == kind)
                        {
                            // 同块的入场事件已登记属性，随后揭示同一身份不应再次清空。
                            if effect.controller != controller {
                                effect.uldir_runes = effect.uldir_runes.map(|_| Default::default());
                            }
                            effect.controller = controller;
                        } else {
                            self.cs.effects.insert(
                                entity_id,
                                EffectEntry {
                                    entity_id,
                                    card_id: card_id.to_string(),
                                    controller,
                                    kind,
                                    uldir_runes: (kind == EffectKind::Location
                                        && !self.bg.bg_mode
                                        && crate::card_id::strip_set_prefix(card_id)
                                            == crate::card_id::ULDIR_QUARANTINE)
                                        .then(Default::default),
                                    ..EffectEntry::default()
                                },
                            );
                        }
                    } else {
                        self.cs.effects.shift_remove(&entity_id);
                    }
                }
                None => {
                    if let Some(m) = self.cs.minions_in_play.get_mut(&entity_id) {
                        m.card_id = card_id.to_string();
                    }
                    if let Some(effect) = self.cs.effects.get_mut(&entity_id) {
                        effect.card_id = card_id.to_string();
                    }
                }
            }
        } else if zone == "SECRET" && !card_id.is_empty() {
            if let Some(existing) = self.cs.effects.get_mut(&entity_id) {
                existing.card_id = card_id.to_string();
            }
            self.remember_secret_effect(entity_id, Some(card_id), controller);
        }
    }

    /// 身份揭示（4/4）：牌库与手牌记录、挂账补扣与品质学习。
    pub(super) fn on_reveal_deck_and_hand(&mut self, ev: &RevealEv<'_>) {
        let RevealEv {
            entity_id,
            card_id,
            controller,
            zone,
            premium,
            creator_dbf_id,
            creator_card_id,
            ..
        } = *ev;
        // 我方牌库内的牌被揭示（探底/裂魂者的敌方复制 / 从牌库发现等）；
        // R17.15-03：同侧回归（`pending_deck_exit[eid].mine`）不提前把 `"?"` 转成实牌，留给 `reconcile_revealed_deck_owner` 撤销双偷占位。
        if controller == self.cs.my_player_id && zone == "DECK" && !card_id.is_empty() {
            // 揭示时带的创建者同样是逐张来源
            self.note_my_deck_creator(entity_id, controller, creator_card_id, creator_dbf_id);
            if !self
                .cs
                .pending_deck_exit
                .get(&entity_id)
                .is_some_and(|p| p.has_mine_accounting())
            {
                self.note_my_deck_reveal(
                    entity_id,
                    card_id,
                    self.is_azalina_copy(creator_card_id, creator_dbf_id),
                );
            }
        }
        // 任一侧非牌库实体被明示（含对手暗牌显形及被偷入我方手牌后的 SHOW_ENTITY），
        // 不再保留隐藏离库占位（含碧阿崔克丝副本与 Kingslayers 洗入目标，R17.3-07 / R17.9-02 / R17.10-01）
        if zone != "DECK" && !card_id.is_empty() {
            self.drop_deck_known(entity_id);
            self.cs
                .history
                .opp_known_shuffled_targets
                .shift_remove(&entity_id);
            if !self.cs.history.beatrix_batches.is_empty() {
                self.move_beatrix_copy(entity_id, controller, zone, card_id, false);
            }
        }
        // 对手手牌被明示
        if controller != self.cs.my_player_id && zone == "HAND" && !card_id.is_empty() {
            self.move_repackaged_box(entity_id, controller, card_id);
            let cc = creator_card_id
                .map(str::to_owned)
                .or_else(|| creator_dbf_id.and_then(|d| self.card_id_of_dbf(d)));
            if let Some(rec) = self.cs.opp_hand.get_mut(&entity_id) {
                rec.card_id = Some(card_id.to_string());
                if rec.creator_card_id.is_none() {
                    if let Some(cc) = cc {
                        rec.creator_card_id = Some(cc);
                    }
                }
            }
        }
        // 牌库内揭示：身份就此已知，同步清理对侧幽灵 `deck_known`、Beatrix 跨侧占位、Kingslayers 目标、
        // `created["?"]` 与跨侧 `pending_deck_exit`（R17.12-05 / R17.14-05 / R17.15-05 / R17.16-03 / R17.17-03）。
        if zone == "DECK" && !card_id.is_empty() {
            let az = self.is_azalina_copy(creator_card_id, creator_dbf_id);
            self.reconcile_revealed_deck_owner(entity_id, controller, card_id, az);
            self.note_deck_known(
                entity_id,
                controller,
                card_id,
                DeckKnownSource::Reveal,
                None,
            );
        }
        // 隐藏离库的挂账实体现在揭示了身份：先按双侧位结算（恢复双偷原态，避免 `my_hand` 误把原牌标作「获得」），
        // 再执行我方手牌更新与「获得」补记（R17.6-04 / R17.15-05 / R17.17-03）。
        let px = self.cs.pending_deck_exit.get(&entity_id).copied();
        let had_pending = px.is_some();
        let mut settled_az = false;
        if let (Some(px), false) = (px, card_id.is_empty()) {
            let az =
                px.has_mine_accounting() && self.is_azalina_copy(creator_card_id, creator_dbf_id);
            settled_az = az;
            self.settle_pending_deck_exit(entity_id, card_id, az);
        }
        // 我方手牌变形（CHANGE_ENTITY）与隐藏入手延迟揭示
        if controller == self.cs.my_player_id && zone == "HAND" && !card_id.is_empty() {
            let had_gained = self.cs.my_hand_gained.contains_key(&entity_id);
            if let Some(gained) = self.cs.my_hand_gained.get_mut(&entity_id) {
                gained.card_id = card_id.to_string();
            }
            if self.cs.my_hand.contains_key(&entity_id) {
                let prev = self.cs.my_hand.get(&entity_id).cloned().unwrap_or_default();
                self.cs.my_hand.insert(entity_id, card_id.to_string());
                self.note_my_hand_creator(entity_id, creator_card_id, creator_dbf_id);
                self.touch_held_oracle(entity_id, card_id, false);
                // 隐藏入手牌延迟揭示时，已观察的生成 / 他方来源不因重连挂账而丢失。
                let acquired = self.acquired_hand_entity(entity_id, card_id);
                let transformed_in_hand = ev.identity_changed == Some(true) && prev != card_id;
                if !had_gained
                    && (transformed_in_hand
                        || (prev.is_empty()
                            && (acquired
                                || (!had_pending
                                    && !self.cs.my_deck_origin.contains_key(&entity_id)))))
                {
                    self.cs.my_hand_gained.insert(
                        entity_id,
                        HandGained {
                            card_id: card_id.to_string(),
                            foreign: false,
                        },
                    );
                }
            }
            if px.is_some_and(|p| p.has_mine_accounting()) {
                let foreign = settled_az || self.drawn_face_outside_list(entity_id, card_id);
                if foreign
                    || self.cs.my_deck_generated.contains(&entity_id)
                    || self.cs.my_deck_transformed.contains(&entity_id)
                    || self.is_sideboard_joined_copy(entity_id, card_id)
                {
                    self.cs.my_hand_gained.insert(
                        entity_id,
                        HandGained {
                            card_id: card_id.to_string(),
                            foreign,
                        },
                    );
                }
            }
        }
        // 品质学习
        if controller == self.cs.my_player_id && !card_id.is_empty() && premium > 0 {
            self.learn_premium(card_id, premium);
        }
        if controller == self.cs.my_player_id && zone == "HAND" {
            self.note_opening_coin_play_if_due();
        }
    }

    /// 记录拼点揭示。
    pub(super) fn on_joust(&mut self, entity_id: i64, card_id: &str, controller: i64, zone: &str) {
        if !zone.is_empty() && zone != "DECK" {
            return;
        }
        self.reconcile_revealed_deck_owner(entity_id, controller, card_id, false);
        self.note_deck_known(entity_id, controller, card_id, DeckKnownSource::Joust, None);
    }
}
