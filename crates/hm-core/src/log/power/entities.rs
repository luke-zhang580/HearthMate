//! 实体表：建 / 取实体、卡牌 id 与标签读取、实体引用解析、终局区实体回收、创建者卡牌 id 的冻结与查询、
//! 实体定义（FULL_ENTITY / SHOW_ENTITY）的开合与实体标签事件。

use super::*;

fn forget_hand_face_tags(entity: &mut HsEntity, keep_displayed_creator: bool) {
    for tag in ["CARDTYPE", "RARITY", "COST", "ATK", "HEALTH"] {
        entity.tags.shift_remove(tag);
    }
    if !keep_displayed_creator {
        entity.tags.shift_remove("DISPLAYED_CREATOR");
        entity.origin.displayed_creator = None;
    }
}

fn forget_transformed_tags(entity: &mut HsEntity) {
    for tag in [
        "COIN_CARD",
        "ADDITIONAL_PLAY_REQS_1",
        "CARD_ALTERNATE_COST",
        crate::card_id::TEMPORARY_TAG,
    ] {
        entity.tags.shift_remove(tag);
    }
    for tag in CRAFTABLE_HALF_TAGS {
        entity.tags.shift_remove(tag);
    }
}

impl PowerLogParser {
    pub(super) fn conceal_kiljaeden_deck_birth(&mut self, def: &mut PendingEntityDefinition) {
        let id = def.id;
        if self.is_bg()
            || !matches!(self.tag_of(id, "ZONE"), Some("DECK" | "SETASIDE"))
            || !matches!(
                self.tag_of(id, "CARDTYPE"),
                None | Some("MINION" | "INVALID")
            )
        {
            return;
        }
        use crate::card_id::{KILJAEDEN_PORTAL, KILJAEDEN_PORTAL_DBF};
        let portal_creator = self.creator_card_id_of(id).map_or_else(
            || self.tag_int(id, "CREATOR_DBID") == KILJAEDEN_PORTAL_DBF,
            |creator| creator == KILJAEDEN_PORTAL,
        );
        let controller = self.controller_of(id);
        let portal_trigger = self.play_stack.last().filter(|frame| {
            frame.block_type == BlockType::Trigger
                && self.card_id_str(frame.entity_id) == KILJAEDEN_PORTAL
                && self.tag_of(frame.entity_id, "ZONE") == Some("PLAY")
                && controller > 0
                && controller == self.controller_of(frame.entity_id)
        });
        let inferred_creator = portal_trigger.filter(|frame| {
            def.is_create
                && def.origin_fresh
                && !def.synthesized_snapshot
                && !self.in_game_reset()
                && self.tag_int(id, "CREATOR") <= 0
                && matches!(self.tag_int(id, "CREATOR_DBID"), 0 | KILJAEDEN_PORTAL_DBF)
                && matches!(self.tag_int(id, "DISPLAYED_CREATOR"), value if value == 0 || value == frame.entity_id)
        });
        let private_definition =
            def.is_create || def.synthesized_snapshot || portal_trigger.is_some();
        if !(inferred_creator.is_some() || portal_creator && private_definition) {
            return;
        }
        if let Some(frame) = inferred_creator {
            // 对手视角日志在新生成的传送门实体上可能省略 `CREATOR`；抽到该牌时保留物理触发源作为来源。
            let source = frame.entity_id.to_string();
            self.write_tag(id, "CREATOR", &source);
            self.note_origin_tag(id, "CREATOR", &source);
        }
        // 传送门通过私有定义生成牌库；创建块之外后续的 `SHOW_ENTITY` 仍可揭示同一实体。
        if let Some(entity) = self.entity_mut(id) {
            entity.card_id.clear();
            entity.concealed_face = true;
            forget_hand_face_tags(entity, true);
        }
        self.pending_cost_reads.shift_remove(&id);
        def.revealed = false;
        def.explicit_face = false;
        def.live_deck_reveal = false;
    }

    pub(super) fn conceal_rafaam_hand(
        &mut self,
        id: i64,
        controller: i64,
        cause: crate::events::HandTransformCause,
    ) {
        let Some(entity) = self.entity_mut(id) else {
            return;
        };
        entity.card_id.clear();
        entity.origin.identity_changed = true;
        entity.concealed_face = true;
        entity.rewind_discarded_card_id = None;
        forget_hand_face_tags(entity, false);
        forget_transformed_tags(entity);
        // 来源记录可能仍指向旧卡面（例如威兹班套牌）。
        entity.origin.creator = None;
        for tag in ["CREATOR", "CREATOR_DBID", CREATOR_CARDID_TAG] {
            entity.tags.shift_remove(tag);
        }
        self.emit(PowerEvent::HiddenHandTransform {
            entity_id: id,
            controller,
            cause: Some(cause),
        });
    }

    /// A public hand-shift trigger can have no CHANGE_ENTITY in the opponent's log.
    pub(super) fn record_shifting_roll(
        &mut self,
        hand: i64,
        controller: i64,
        source: i64,
        effect: Option<&str>,
        seq: i64,
    ) {
        let Some(entity) = self.entity_mut(hand) else {
            return;
        };
        entity.card_id.clear();
        entity.origin.identity_changed = true;
        entity.concealed_face = true;
        entity.rewind_discarded_card_id = None;
        forget_hand_face_tags(entity, false);
        forget_transformed_tags(entity);
        self.emit(PowerEvent::HiddenHandTransform {
            entity_id: hand,
            controller,
            cause: Some(crate::events::HandTransformCause::HandTrigger {
                source,
                mirror: Self::mirror_roll(effect, seq),
                imposter: effect.and_then(crate::events::HandImposter::from_card),
            }),
        });
    }

    fn mirror_roll(effect: Option<&str>, seq: i64) -> Option<crate::events::HandMirrorRoll> {
        Some(crate::events::HandMirrorRoll {
            effect: crate::events::HandMirror::from_card(effect?)?,
            seq,
        })
    }

    pub(super) fn opponent_hand_can_transform(&self, id: i64, controller: i64) -> bool {
        !self.is_bg()
            && !self.setup_phase
            && !self.mulligan_phase
            && !self.synthesized_snapshot_active
            && controller > 0
            && self.local_player_id > 0
            && controller != self.local_player_id
            && self.tag_of(id, "ZONE") == Some("HAND")
            && !self.in_game_reset()
    }

    fn known_shifting_trigger(
        &self,
        hand: i64,
        controller: i64,
    ) -> Option<crate::events::HandTransformCause> {
        let frame = self.play_stack.last()?;
        let source = frame.entity_id;
        if frame.block_type != BlockType::Trigger || frame.actor_controller != controller {
            return None;
        }
        let starting_effect = frame
            .card()
            .hand_shift
            .filter(|(target, _)| *target == hand)
            .map(|(_, effect)| effect);
        let effect = if source == hand {
            let mut effects = starting_effect
                .into_iter()
                .chain(self.entities.keys().filter_map(|&id| {
                    (self.tag_of(id, "ZONE") == Some("PLAY")
                        && self.tag_int(id, "ATTACHED") == hand)
                        .then(|| crate::card_id::hand_shift_enchantment(self.card_id_str(id)))
                        .flatten()
                }));
            let first = effects.next()?;
            effects.all(|id| id == first).then_some(first)
        } else {
            Some(starting_effect?)
        };
        Some(crate::events::HandTransformCause::HandTrigger {
            source,
            mirror: Self::mirror_roll(effect, frame.seq),
            imposter: effect.and_then(crate::events::HandImposter::from_card),
        })
    }

    pub(super) fn ensure_entity(&mut self, id: i64) {
        self.origin_entity_high_water = self.origin_entity_high_water.max(id);
        self.entities.entry(id).or_default();
    }

    pub(super) fn entity_mut(&mut self, id: i64) -> Option<&mut HsEntity> {
        self.entities.get_mut(&id).map(Arc::make_mut)
    }

    pub(super) fn card_id_str(&self, id: i64) -> &str {
        self.entities.get(&id).map_or("", |e| e.card_id.as_str())
    }

    pub(super) fn card_id_of(&self, id: i64) -> String {
        self.card_id_str(id).to_owned()
    }

    pub(super) fn tag_of(&self, id: i64, tag: &str) -> Option<&str> {
        self.entities.get(&id)?.tags.get(tag).map(String::as_str)
    }

    /// 标签值按有界十进制前缀取整；缺省或解析失败时返回零。
    pub(super) fn tag_int(&self, id: i64, tag: &str) -> i64 {
        self.tag_of(id, tag).map_or(0, int_or_zero)
    }

    /// `e.tags.get(tag) ?? ''`
    pub(super) fn tag_str(&self, id: i64, tag: &str) -> String {
        self.tag_of(id, tag).unwrap_or("").to_owned()
    }

    /// `e.tags.get(tag) || undefined`（空串按缺省）
    pub(super) fn tag_opt(&self, id: i64, tag: &str) -> Option<String> {
        self.tag_of(id, tag)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }

    /// 实体引用可能是：数字 id、`[entityName=… id=… cardId=… player=…]`、`GameEntity`、玩家名。
    /// 只读实体引用里的实体 id（数字或 `[… id=N …]`），不像 [`Self::resolve_ref`] 那样回写。
    pub(super) fn ref_entity_id(reference: &str) -> Option<i64> {
        let r = reference.trim();
        if RE_ALL_DIGITS.is_match(r) {
            return js_parse_int(r);
        }
        r.starts_with('[')
            .then(|| RE_REF_BRACKET_ID.captures(r))
            .flatten()
            .and_then(|m| js_parse_int(&m[1]))
    }

    pub(super) fn conceal_opening_opp_hand_trigger_ref(&mut self, reference: &str) {
        if self.local_player_id <= 0 {
            return;
        }
        let r = reference.trim();
        let Some(id) = Self::ref_entity_id(r).filter(|&id| id > 0) else {
            return;
        };
        if self.tag_by_alias(id, &["REVEALED", "410"]) == Some("1") {
            return;
        }
        let existing_ctrl = self.controller_of(id);
        let controller = if existing_ctrl > 0 {
            existing_ctrl
        } else {
            RE_REF_BRACKET_PLAYER
                .captures(r)
                .and_then(|m| js_parse_int(&m[1]))
                .unwrap_or(0)
        };
        if controller <= 0 || controller == self.local_player_id {
            return;
        }
        let zone = self
            .tag_of(id, "ZONE")
            .map(str::to_owned)
            .or_else(|| RE_REF_BRACKET_ZONE.captures(r).map(|m| m[1].to_owned()));
        if zone.as_deref() != Some("HAND") {
            return;
        }
        self.ensure_entity(id);
        if let Some(e) = self.entity_mut(id) {
            e.concealed_face = true;
            e.card_id.clear();
        }
        if let Some(card) = RE_REF_BRACKET_CARD
            .captures(r)
            .map(|m| m[1].to_owned())
            .filter(|c| !c.is_empty())
        {
            self.emit(PowerEvent::StartOfGameAura {
                controller,
                card_id: card,
            });
        }
    }

    pub(super) fn resolve_ref(&mut self, reference: &str) -> Option<i64> {
        let r = reference.trim();
        if RE_ALL_DIGITS.is_match(r) {
            let id = js_parse_int(r)?;
            self.ensure_entity(id);
            return Some(id);
        }
        if r.starts_with('[') {
            let im = RE_REF_BRACKET_ID.captures(r)?;
            let id = js_parse_int(&im[1]).unwrap_or(0);
            self.ensure_entity(id);
            let mut new_ref_evidence = false;
            if let Some(cm) = RE_REF_BRACKET_CARD.captures(r) {
                let card = &cm[1];
                if !card.is_empty()
                    && self.card_id_str(id).is_empty()
                    && !self.is_discarded_rewind_identity(id, card)
                    && self.entities.get(&id).is_none_or(|e| !e.concealed_face)
                {
                    if let Some(e) = self.entity_mut(id) {
                        e.card_id = card.to_owned();
                        new_ref_evidence = true;
                    }
                }
            }
            let mut count_changed = false;
            if let Some(pm) = RE_REF_BRACKET_PLAYER.captures(r) {
                if self.tag_of(id, "CONTROLLER").is_none() {
                    count_changed |= self.set_tag_tracked(id, "CONTROLLER", &pm[1]).1;
                    new_ref_evidence = true;
                }
            }
            if let Some(zm) = RE_REF_BRACKET_ZONE.captures(r) {
                if self.tag_of(id, "ZONE").is_none() {
                    count_changed |= self.set_tag_tracked(id, "ZONE", &zm[1]).1;
                    new_ref_evidence = true;
                }
            }
            // The same line can change the creator, owner, zone, or identity.
            if new_ref_evidence
                && self
                    .entities
                    .get(&id)
                    .is_some_and(|e| e.pending_assembly.is_some())
            {
                self.assembly_refs_to_publish.push(id);
            }
            if count_changed {
                if let Some(definition) = self.pending_entity.as_mut().filter(|d| d.id == id) {
                    definition.count_dirty = true;
                } else {
                    self.emit_counts();
                }
            }
            return Some(id);
        }
        if r == "GameEntity" {
            if self.game_entity_id == 0 {
                return None;
            }
            let id = self.game_entity_id;
            self.ensure_entity(id);
            return Some(id);
        }
        for p in self.players.values() {
            if p.name.as_deref() == Some(r) {
                let eid = p.entity_id;
                self.ensure_entity(eid);
                return Some(eid);
            }
        }
        // 对手 BattleTag 尚未写入 / GameInfo 对 UNKNOWN HUMAN PLAYER 不落 name：
        // CURRENT_PLAYER 仍会用该字符串引用玩家实体。唯一无名非本地槽可认领。
        if let Some((_, eid)) = self.claim_unnamed_opponent(r) {
            if eid != 0 {
                self.ensure_entity(eid);
                return Some(eid);
            }
        }
        // 战棋：酒馆座位每场战斗改名，解析不到的名字就是那个唯一的非本地玩家实体
        if let Some(eid) = self.bg_seat_entity_for_alias(r) {
            self.ensure_entity(eid);
            return Some(eid);
        }
        None
    }

    /// 局内实体表只在 `reset_game` 清空；长局（战棋）数万实体 × 十余标签可堆到 ~20 MB。
    /// 顶层 `BLOCK_END` 且实体数超软上限时，回收已进 GRAVEYARD/REMOVEDFROMGAME 至少
    /// [`ENTITY_RECYCLE_TURN_GRACE`] 回合、且未被 `play_stack` / 定义块 / 玩家槽 / 英雄槽引用的实体。
    /// 被回收的 id 若再被 `[ ]` 引用，`resolve_ref` 会按引用携带的 cardId/zone/player 重建。
    pub(super) fn recycle_terminal_entities(&mut self) {
        if self.entities.len() <= ENTITY_SOFT_CAP || self.terminal_since.is_empty() {
            return;
        }
        let mut referenced: HashSet<i64> = HashSet::new();
        for b in &self.play_stack {
            referenced.insert(b.entity_id);
            if let Some(t) = b.target_entity_id {
                if t != 0 {
                    referenced.insert(t);
                }
            }
        }
        if let Some(definition) = &self.pending_entity {
            referenced.insert(definition.id);
        }
        for pending in &self.pending_play_zones {
            referenced.insert(pending.entity_id);
        }
        for p in self.players.values() {
            referenced.insert(p.entity_id);
        }
        let mut doomed: Vec<i64> = Vec::new();
        let mut revived: Vec<i64> = Vec::new();
        for (id, since) in &self.terminal_since {
            if self.last_turn - *since < ENTITY_RECYCLE_TURN_GRACE {
                continue;
            }
            if referenced.contains(id)
                || self.hero_wanted.contains_key(id)
                || *id == self.game_entity_id
            {
                continue;
            }
            if let Some(e) = self.entities.get(id) {
                if !is_terminal_zone(e.tags.get("ZONE").map_or("", String::as_str)) {
                    revived.push(*id);
                    continue;
                }
            }
            doomed.push(*id);
        }
        for id in revived {
            self.terminal_since.shift_remove(&id);
        }
        if doomed.is_empty() {
            return;
        }
        let doomed_set: HashSet<i64> = doomed.iter().copied().collect();
        self.freeze_creator_card_ids(&doomed_set);
        self.entities.retain(|id, _| !doomed_set.contains(id));
        self.terminal_since.retain(|id, _| !doomed_set.contains(id));
        self.pending_cost_reads
            .retain(|id| !doomed_set.contains(id));
    }

    /// 回收前把 CREATOR→cardId 固化进引用方的实体快照。CREATOR 存的是创建者实体 id，
    /// 创建者被回收后按 id 查 cardId 只能得 `undefined`，衍生牌就此丢掉「由 X 生成」。
    pub(super) fn freeze_creator_card_ids(&mut self, doomed: &HashSet<i64>) {
        let mut writes: Vec<(i64, String)> = Vec::new();
        for (id, e) in &self.entities {
            if e.tags.contains_key(CREATOR_CARDID_TAG) {
                continue;
            }
            let creator_eid = e.tags.get("CREATOR").map_or(0, |v| int_or_zero(v));
            if creator_eid == 0 || !doomed.contains(&creator_eid) {
                continue;
            }
            if let Some(creator) = self.entities.get(&creator_eid) {
                if !creator.card_id.is_empty() {
                    writes.push((*id, creator.card_id.clone()));
                }
            }
        }
        for (id, card_id) in writes {
            if let Some(e) = self.entity_mut(id) {
                e.tags.insert(CREATOR_CARDID_TAG.to_owned(), card_id);
            }
        }
    }

    /// 创建者的 cardId：优先回收前固化下来的快照，其次按实体 id 现查。
    pub(super) fn creator_card_id_of(&self, id: i64) -> Option<String> {
        if let Some(frozen) = self.tag_opt(id, CREATOR_CARDID_TAG) {
            return Some(frozen);
        }
        let creator_eid = self.tag_int(id, "CREATOR");
        if creator_eid == 0 {
            return None;
        }
        let card = self.card_id_of(creator_eid);
        if card.is_empty() {
            None
        } else {
            Some(card)
        }
    }
}

impl PowerLogParser {
    pub(super) fn open_entity_creation(&mut self, id: i64, card_id: &str) {
        self.close_pending();
        let prior = self.entities.get(&id);
        let unset_zone = prior.is_none_or(|entity| !entity.tags.contains_key("ZONE"));
        let fresh = prior.is_none() && id > self.origin_entity_high_water;
        // 断线重连可能重复输出创建记录；已存在的实体仅在实际移区时发区域事件，或在补齐卡面时发揭示事件。
        let revealed = prior.is_some() && !card_id.is_empty() && self.card_id_str(id) != card_id;
        self.ensure_entity(id);
        if !card_id.is_empty() {
            if let Some(entity) = self.entity_mut(id) {
                entity.card_id = card_id.to_owned();
                entity.concealed_face = false;
                entity.hidden_in_deck = false;
            }
        }
        self.pending_entity = Some(PendingEntityDefinition {
            id,
            is_create: unset_zone,
            origin_fresh: fresh,
            synthesized_snapshot: self.synthesized_snapshot_active,
            revealed,
            explicit_face: !card_id.is_empty(),
            zero_fill: self.live_definitions && !card_id.is_empty(),
            ..Default::default()
        });
    }

    /// `FULL_ENTITY - Updating` / `SHOW_ENTITY` / `CHANGE_ENTITY` / `TRANSFORMING_ENTITY` 的头行：
    /// 按新 cardId 改写身份并开一个定义块。`TRANSFORMING_ENTITY` 不算完整定义（`full = false`）。
    pub(super) fn open_entity_update(
        &mut self,
        reference: &str,
        new_card: &str,
        changes_identity: bool,
        full: bool,
    ) {
        self.close_pending();
        let Some(id) = self.resolve_ref(reference) else {
            return;
        };
        let controller = self.controller_of(id);
        let zone = self.tag_of(id, "ZONE");
        let effect_depth = self.direct_effect_frames().len();
        let opposing_hand = self.opponent_hand_can_transform(id, controller);
        let golden_kobold = self.golden_kobold_hand_effect(id, controller);
        let golden_replacement = changes_identity && full && golden_kobold.is_some();
        let private_kobold_slot = opposing_hand
            && golden_kobold.is_some()
            && self.play_stack[effect_depth - 1]
                .card()
                .golden_kobold_replacements
                .contains(&id);
        let private_rafaam_face = self.local_player_id > 0
            && controller > 0
            && controller != self.local_player_id
            && matches!(zone, Some("HAND" | "DECK"))
            && self.play_stack[..effect_depth].last().is_some_and(|power| {
                power.actor_controller == controller
                    && power
                        .card()
                        .rafaam_replacements
                        .as_ref()
                        .is_some_and(|slots| slots.contains(&(id, zone == Some("HAND"))))
            });
        let new_card = if private_rafaam_face || private_kobold_slot {
            ""
        } else {
            new_card
        };
        // 乌鲁在手牌中的自身触发通过同卡面 `CHANGE_ENTITY` 刷新选项，该牌保留原实体的来源归属。
        let refreshes_uluu_choices = changes_identity
            && full
            && new_card == crate::card_id::ULUU
            && self.card_id_str(id) == new_card
            && zone == Some("HAND")
            && controller > 0
            && self.play_stack.last().is_some_and(|trigger| {
                trigger.block_type == BlockType::Trigger
                    && trigger.entity_id == id
                    && trigger.actor_controller == controller
            });
        if !new_card.is_empty()
            && self.tag_of(id, "ZONE") == Some("DECK")
            && (changes_identity || self.entities.get(&id).is_some_and(|e| e.concealed_face))
        {
            if let Some(reveals) = self.play_stack[..effect_depth]
                .last_mut()
                .and_then(PlayFrame::card_opt_mut)
                .and_then(|c| c.deck_transform_reveals.as_mut())
            {
                reveals.push(id);
            }
        }
        use crate::events::{HandCostEffect, HandCostTransform, HandTransformCause};
        let other_transform = || {
            self.play_stack
                .last()
                .filter(|frame| {
                    opposing_hand
                        && frame.entity_id != id
                        && frame.actor_controller == controller
                        && self.controller_of(frame.entity_id) == controller
                })
                .and_then(|frame| {
                    let source = frame.entity_id;
                    let card = self.card_id_str(source);
                    let effect = match card {
                        "RLK_545" => Some(HandCostEffect::EnergyShaper),
                        "TTN_485" => Some(HandCostEffect::TheStarsAlign),
                        crate::card_id::ALARASHI => None,
                        _ => return None,
                    };
                    let play_seq = self.direct_deck_effect_play(source, card)?;
                    Some(match effect {
                        None => HandTransformCause::Alarashi {
                            source,
                            play_seq,
                            attack: None,
                            health: None,
                        },
                        Some(effect) => HandTransformCause::RelativeCost(HandCostTransform {
                            source,
                            play_seq,
                            effect,
                            previous_cost: self
                                .tag_of(id, "COST")
                                .and_then(|v| v.parse().ok())
                                .filter(|&n| n >= 0),
                        }),
                    })
                })
                .or_else(|| {
                    opposing_hand
                        .then(|| self.known_shifting_trigger(id, controller))
                        .flatten()
                })
        };
        let transformation = if golden_replacement && opposing_hand {
            golden_kobold
        } else {
            other_transform()
        };
        // The log may name a private transformation result inside the enclosing effect.
        let new_card = if transformation.is_some() {
            ""
        } else {
            new_card
        };
        let revealed =
            !new_card.is_empty() && (self.card_id_str(id) != new_card || golden_replacement);
        // 拉法姆起始 `POWER` 已使这些槽位失效并绑定了替换来源。
        let hidden_hand_change = !private_rafaam_face
            && !private_kobold_slot
            && opposing_hand
            && changes_identity
            && new_card.is_empty()
            && (full || transformation.is_some());
        if changes_identity {
            let depth = self.play_stack.len();
            for (index, frame) in self.play_stack.iter_mut().enumerate() {
                let frame_entity = frame.entity_id;
                if let Some(card) = frame.card_opt_mut() {
                    if let Some(target) = &mut card.transmogrifier_target {
                        if frame_entity == id || (target.entity == id && index + 1 != depth) {
                            card.transmogrifier_target = None;
                        } else if full && target.entity == id {
                            target.changed = true;
                        }
                    }
                }
            }
        }
        if revealed && !self.is_bg() {
            // 本实体挂起的打出以旧身份入场：Zone 与旧身份的揭示必须先于新身份发出
            self.flush_pending_play_zone_for(id);
            self.observe_tome_translation(id, new_card, full && changes_identity);
        }
        let displayed_for_new_face = hidden_hand_change
            && self
                .play_stack
                .last()
                .and_then(|frame| frame.card().transmogrifier_target.as_ref())
                .is_some_and(|target| target.entity == id && target.displayed);
        let clear_coin = (revealed || hidden_hand_change)
            && changes_identity
            && self.tag_of(id, "COIN_CARD") == Some("1");
        if !new_card.is_empty() {
            if let Some(e) = self.entity_mut(id) {
                e.hidden_in_deck = false;
            }
        }
        let entity = if changes_identity || revealed {
            self.entity_mut(id)
        } else {
            None
        };
        if let Some(e) = entity {
            e.origin.identity_changed |= changes_identity && !refreshes_uluu_choices;
            if revealed || hidden_hand_change {
                if changes_identity
                    && (e.card_id == crate::card_id::BOTTLED_LIGHTBUGS
                        || new_card == crate::card_id::BOTTLED_LIGHTBUGS)
                {
                    e.tags.shift_remove("TAG_SCRIPT_DATA_NUM_1");
                    e.tags.shift_remove("2");
                }
                if changes_identity
                    && (e.card_id == crate::card_id::COLOSSUS_OF_THE_COLD
                        || new_card == crate::card_id::COLOSSUS_OF_THE_COLD)
                {
                    e.tags.shift_remove("TAG_SCRIPT_DATA_NUM_1");
                }
                e.card_id = new_card.to_owned();
                e.concealed_face =
                    hidden_hand_change && (transformation.is_some() || e.concealed_face);
                e.rewind_discarded_card_id = None;
                if golden_replacement {
                    e.origin.creator = None;
                    for tag in ["CREATOR", "CREATOR_DBID", CREATOR_CARDID_TAG] {
                        e.tags.shift_remove(tag);
                    }
                }
                if hidden_hand_change {
                    forget_hand_face_tags(e, displayed_for_new_face);
                }
                if changes_identity {
                    forget_transformed_tags(e);
                }
            }
        }
        if golden_replacement && hidden_hand_change {
            self.play_stack[effect_depth - 1]
                .card_mut()
                .golden_kobold_replacements
                .push(id);
        }
        if golden_replacement && controller == self.local_player_id {
            // 在替换定义发布新卡面之前，先清除旧的手牌观测状态。
            self.emit(PowerEvent::HiddenHandTransform {
                entity_id: id,
                controller,
                cause: golden_kobold,
            });
        }
        let alarashi_transform = if hidden_hand_change {
            let cause = transformation.or_else(|| {
                self.play_stack.last().and_then(|frame| {
                    let source = frame.entity_id;
                    if frame.actor_controller != controller
                        || self.controller_of(source) != controller
                    {
                        return None;
                    }
                    let chalk_artist = crate::card_id::CHALK_ARTIST;
                    if frame.block_type == BlockType::Power
                        && self.card_id_str(source) == chalk_artist
                    {
                        return Some(HandTransformCause::ChalkArtist {
                            source,
                            play_seq: self.direct_deck_effect_play(source, chalk_artist)?,
                        });
                    }
                    if frame.block_type == BlockType::Trigger
                        && (source == id || self.tag_int(source, "ATTACHED") == id)
                    {
                        Some(HandTransformCause::HandTrigger {
                            source,
                            mirror: None,
                            imposter: None,
                        })
                    } else {
                        None
                    }
                })
            });
            self.emit_or_defer_hand_transform(id, controller, cause)
        } else {
            None
        };
        self.pending_entity = Some(PendingEntityDefinition {
            id,
            revealed,
            explicit_face: !new_card.is_empty(),
            identity_changed: revealed && changes_identity,
            alarashi_transform,
            rewind_hidden_option: full
                && new_card.is_empty()
                && !changes_identity
                && self.rewound_play_power().is_some(),
            synthesized_snapshot: self.synthesized_snapshot_active,
            live_deck_reveal: !new_card.is_empty()
                && !self.setup_phase
                && !self.mulligan_phase
                && !self.synthesized_snapshot_active,
            zero_fill: full && self.live_definitions && !new_card.is_empty(),
            entity_tags: if clear_coin {
                vec![("COIN_CARD".into(), 0)]
            } else {
                Vec::new()
            },
            ..Default::default()
        });
    }

    fn golden_kobold_hand_effect(
        &self,
        target: i64,
        controller: i64,
    ) -> Option<crate::events::HandTransformCause> {
        if controller <= 0
            || self.local_player_id <= 0
            || self.setup_phase
            || self.mulligan_phase
            || self.synthesized_snapshot_active
            || self.tag_of(target, "ZONE") != Some("HAND")
        {
            return None;
        }
        let power = self.direct_effect_frames().last()?;
        let source = power.entity_id;
        if power.block_type != BlockType::Power
            || source == target
            || power.actor_controller != controller
            || self.controller_of(source) != controller
        {
            return None;
        }
        let card = self.card_id_str(source);
        let manager_token = match card {
            crate::card_id::GOLDEN_KOBOLD => false,
            crate::card_id::GOLDEN_KOBOLD_MANAGER => true,
            _ => return None,
        };
        Some(crate::events::HandTransformCause::GoldenKobold {
            source,
            play_seq: self.direct_deck_effect_play(source, card)?,
            manager_token,
        })
    }

    fn emit_or_defer_hand_transform(
        &mut self,
        entity_id: i64,
        controller: i64,
        cause: Option<crate::events::HandTransformCause>,
    ) -> Option<PendingAlarashiTransform> {
        if let Some(crate::events::HandTransformCause::Alarashi {
            source, play_seq, ..
        }) = cause
        {
            return Some(PendingAlarashiTransform {
                controller,
                source,
                play_seq,
            });
        }
        self.emit(PowerEvent::HiddenHandTransform {
            entity_id,
            controller,
            cause,
        });
        None
    }

    /// 是否 GameEntity / 玩家实体（其初始 ZONE 赋值不算区移动）。
    pub(super) fn is_meta_entity(&self, id: i64) -> bool {
        if id == self.game_entity_id {
            return true;
        }
        if let Some(ct) = self.tag_of(id, "CARDTYPE") {
            if ct == "GAME" || ct == "PLAYER" {
                return true;
            }
        }
        self.player_id_of_entity(id) > 0
    }
}

impl PowerLogParser {
    /// 块外独立到达的 CREATOR / CREATOR_DBID（实体入区之后才补到）。
    pub(super) fn emit_creator_update(&mut self, id: i64, tag: &str, value: &str) {
        let creator_card_id = if tag == "CREATOR" {
            self.creator_card_id_of(id)
        } else {
            None
        };
        let creator_dbf_id = if tag == "CREATOR_DBID" {
            int_or_none(value)
        } else {
            None
        };
        let creator_entity_id = (tag == "CREATOR")
            .then(|| int_or_none(value))
            .flatten()
            .filter(|creator| *creator > 0);
        if creator_card_id.is_some()
            || creator_dbf_id.is_some()
            || (creator_entity_id.is_some()
                && !self.is_bg()
                && self.tag_of(id, "ZONE") == Some("SECRET"))
        {
            let ev = PowerEvent::CreatorUpdate {
                entity_id: id,
                controller: self.tag_int(id, "CONTROLLER"),
                zone: self.tag_str(id, "ZONE"),
                creator_entity_id,
                creator_card_id,
                creator_dbf_id,
            };
            self.emit(ev);
        }
    }
}

impl PowerLogParser {
    /// R17.13-01：与 `public_control_change_card_id` / `finalize_zone_deck_face` 对齐：
    /// 凡 `e.hidden_in_deck` 且当前区域非公开揭示（非 PLAY/GRAVEYARD，且非己方 HAND）一律不论控制者屏蔽 `card_id`；
    /// `e.concealed_face` 仍维持仅针对对手控制者屏蔽。
    pub(super) fn hide_entity_tag_face(&self, id: i64, controller: i64) -> bool {
        if self.is_bg() || self.tag_by_alias(id, &["REVEALED", "410"]) == Some("1") {
            return false;
        }
        let Some(ent) = self.entities.get(&id) else {
            return false;
        };
        let zone = self.tag_of(id, "ZONE");
        let opp_side =
            self.local_player_id > 0 && controller > 0 && controller != self.local_player_id;
        let hide_deck = ent.hidden_in_deck
            && !matches!(zone, Some("PLAY" | "GRAVEYARD"))
            && (self.local_player_id <= 0
                || controller != self.local_player_id
                || zone != Some("HAND"));
        hide_deck || (opp_side && ent.concealed_face)
    }

    /// R17.17-01 / R17.18-01：构筑牌库内未经 `REVEALED=1` 的对手牌库实体标签，或对手动作块内对任一侧牌库的标签，
    /// 一律屏蔽缓存卡面与卡类（共享给 `emit_entity_tag` 与 `emit_named_entity_tag`）。
    pub(super) fn hide_unrevealed_deck_tag(&self, id: i64, controller: i64) -> bool {
        if self.is_bg()
            || self.local_player_id <= 0
            || self.tag_of(id, "ZONE") != Some("DECK")
            || self.tag_by_alias(id, &["REVEALED", "410"]) == Some("1")
        {
            return false;
        }
        let opp_actor = self
            .play_stack
            .last()
            .is_some_and(|f| f.actor_controller > 0 && f.actor_controller != self.local_player_id);
        (controller > 0 && controller != self.local_player_id) || opp_actor
    }

    pub(super) fn emit_entity_tag(&mut self, id: i64, tag: &str, value: &str) {
        self.emit_entity_tag_inner(id, tag, value, false);
    }

    pub(super) fn emit_entity_tag_inner(
        &mut self,
        id: i64,
        tag: &str,
        value: &str,
        revealed_by_block: bool,
    ) {
        if self.is_pending_concealed_opening_opp_hand(id) {
            return;
        }
        let cached_cost = tag == "COST" && !self.pending_cost_reads.shift_remove(&id);
        let whispers_cost_blocks = if tag == "COST"
            && !cached_cost
            && !self.is_bg()
            && strict_int(value).is_some_and(|v| v >= 0)
        {
            self.active_whispers_cost_blocks(id)
        } else {
            Vec::new()
        };
        let controller = self.tag_int(id, "CONTROLLER");
        let hide_face = self.hide_entity_tag_face(id, controller);
        let in_explicit_def = revealed_by_block
            || self
                .pending_entity
                .as_ref()
                .is_some_and(|d| d.id == id && (d.revealed || d.explicit_face));
        let hide = hide_face || (!in_explicit_def && self.hide_unrevealed_deck_tag(id, controller));
        let in_constructed_deck = !self.is_bg() && self.tag_of(id, "ZONE") == Some("DECK");
        // R17.16-01 / R17.17-01 / R17.18-01 / R17.19-01：构筑牌库内任何被屏蔽实体的 `ZONE_POSITION`
        // 统一匿名化为 `entity_id: 0, card_id: "", card_type: None`；其余被屏蔽标签无条件抹除 `card_type`，
        // 杜绝明牌洗入/拼点牌与空面 `CARDTYPE=INVALID/MINION` 间的 World A vs B 侧信道分叉。
        let anon_deck_pos = tag == "ZONE_POSITION" && in_constructed_deck && hide;
        let (entity_id, card_id, card_type) = if anon_deck_pos {
            (0, String::new(), None)
        } else if hide {
            (id, String::new(), None)
        } else {
            (id, self.card_id_of(id), self.tag_opt(id, "CARDTYPE"))
        };
        let ev = PowerEvent::EntityTag {
            pending_one_mana_cancelled: false,
            pending_two_mana_cancelled: false,
            cached_cost,
            whispers_cost_blocks,
            entity_id,
            controller,
            card_id,
            tag: tag.to_owned(),
            value: self.entity_tag_value(tag, value),
            card_type,
            // 牌库知识模型要按区分流：库内位置与手牌站位语义完全不同
            zone: self.tag_opt(id, "ZONE"),
        };
        self.emit(ev);
    }

    /// 构筑里这几项的观测值参与费用 / 血甲 / 站位 / 计数判断：畸形值记 -1 作废观测，不能当 0。
    /// 战棋保持 `parseInt || 0`。
    pub(super) fn entity_tag_value(&self, tag: &str, value: &str) -> i64 {
        if !self.is_bg()
            && matches!(
                tag,
                "COST" | "ARMOR" | "ATK" | "ZONE_POSITION" | "TAG_SCRIPT_DATA_NUM_1"
            )
        {
            strict_int(value).unwrap_or(-1)
        } else {
            int_or_zero(value)
        }
    }

    /// 以实体当前身份发出揭示；`zone` 是揭示时所在的区（推迟的打出可能已经再次移区）。
    pub(super) fn emit_reveal(
        &mut self,
        id: i64,
        zone: &str,
        identity_changed: bool,
        deck_observation: crate::events::LiveDeckReveal,
    ) {
        let source = self.tag_int(id, "CREATOR");
        let creator = self.card_id_str(source);
        if source > 0
            && matches!(
                creator,
                crate::card_id::CHAINBREAKER_HOGGER | crate::card_id::COMMANDER_BEATRIX
            )
            && !identity_changed
            && !self.synthesized_snapshot_active
            && !self.is_bg()
            && !self.in_game_reset()
            && !self.card_id_str(id).is_empty()
            && self.tag_int(id, "TRANSFORMED_FROM_CARD") == 0
            && matches!(self.tag_int(id, "DISPLAYED_CREATOR"), other if other == 0 || other == source)
            && self.controller_of(id) > 0
            && self.controller_of(id) == self.controller_of(source)
        {
            let controller = self.controller_of(id);
            let card_id = self.card_id_of(id);
            let event = if creator == crate::card_id::COMMANDER_BEATRIX {
                PowerEvent::BeatrixCopyRevealed {
                    source,
                    controller,
                    entity: id,
                    card_id,
                }
            } else {
                PowerEvent::HoggerCopyRevealed {
                    source,
                    controller,
                    entity: id,
                    card_id,
                }
            };
            self.emit(event);
        }
        let ev = PowerEvent::Reveal {
            deck_observation,
            entity_id: id,
            card_id: self.card_id_of(id),
            controller: self.tag_int(id, "CONTROLLER"),
            zone: zone.to_owned(),
            premium: self.tag_of(id, "PREMIUM").map_or(0, int_or_zero),
            identity_changed: if identity_changed { Some(true) } else { None },
            creator_dbf_id: self.tag_of(id, "CREATOR_DBID").and_then(int_or_none),
            creator_card_id: self.creator_card_id_of(id),
        };
        self.emit(ev);
    }

    pub(super) fn is_entity_definition(&self, id: i64) -> bool {
        self.pending_entity.as_ref().is_some_and(|d| d.id == id)
    }
}
