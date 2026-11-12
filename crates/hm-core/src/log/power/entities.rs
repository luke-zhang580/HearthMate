//! 实体表：建 / 取实体、卡牌 id 与标签读取、实体引用解析、终局区实体回收、创建者卡牌 id 的冻结与查询、
//! 实体定义（FULL_ENTITY / SHOW_ENTITY）的开合与实体标签事件。

use super::*;

impl PowerLogParser {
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
            if let Some(cm) = RE_REF_BRACKET_CARD.captures(r) {
                let card = &cm[1];
                if !card.is_empty() && self.card_id_str(id).is_empty() {
                    if let Some(e) = self.entity_mut(id) {
                        e.card_id = card.to_owned();
                    }
                }
            }
            let mut count_changed = false;
            if let Some(pm) = RE_REF_BRACKET_PLAYER.captures(r) {
                if self.tag_of(id, "CONTROLLER").is_none() {
                    count_changed |= self.set_tag_tracked(id, "CONTROLLER", &pm[1]).1;
                }
            }
            if let Some(zm) = RE_REF_BRACKET_ZONE.captures(r) {
                if self.tag_of(id, "ZONE").is_none() {
                    count_changed |= self.set_tag_tracked(id, "ZONE", &zm[1]).1;
                }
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
        let revealed = !new_card.is_empty() && self.card_id_str(id) != new_card;
        if revealed && !self.is_bg() {
            // 本实体挂起的打出以旧身份入场：Zone 与旧身份的揭示必须先于新身份发出
            self.flush_pending_play_zone_for(id);
        }
        let clear_coin = revealed && changes_identity && self.tag_of(id, "COIN_CARD") == Some("1");
        let entity = if changes_identity || revealed {
            self.entity_mut(id)
        } else {
            None
        };
        if let Some(e) = entity {
            e.origin.identity_changed |= changes_identity;
            if revealed {
                e.card_id = new_card.to_owned();
                if changes_identity {
                    e.tags.shift_remove("COIN_CARD");
                    for tag in CRAFTABLE_HALF_TAGS {
                        e.tags.shift_remove(tag);
                    }
                }
            }
        }
        self.pending_entity = Some(PendingEntityDefinition {
            id,
            revealed,
            identity_changed: revealed && changes_identity,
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
        if creator_card_id.is_some() || creator_dbf_id.is_some() {
            let ev = PowerEvent::CreatorUpdate {
                entity_id: id,
                controller: self.tag_int(id, "CONTROLLER"),
                zone: self.tag_str(id, "ZONE"),
                creator_card_id,
                creator_dbf_id,
            };
            self.emit(ev);
        }
    }
}

impl PowerLogParser {
    pub(super) fn emit_entity_tag(&mut self, id: i64, tag: &str, value: &str) {
        let ev = PowerEvent::EntityTag {
            pending_two_mana_cancelled: false,
            entity_id: id,
            controller: self.tag_int(id, "CONTROLLER"),
            card_id: self.card_id_of(id),
            tag: tag.to_owned(),
            value: self.entity_tag_value(tag, value),
            card_type: self.tag_opt(id, "CARDTYPE"),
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
