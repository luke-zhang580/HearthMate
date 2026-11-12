//! 实体与玩家标签：TAG_CHANGE 的构筑侧处理（费用 / 关键字 / 计数器 / 星舰 / Q8 历史 / 星灵折扣 / 英雄与场面标签）。

use super::*;

impl Tracker {
    /// 更新实体创建者记录。
    pub(super) fn on_creator_update(
        &mut self,
        entity_id: i64,
        controller: i64,
        zone: &str,
        creator_card_id: Option<&str>,
        creator_dbf_id: Option<i64>,
    ) {
        let cc = creator_card_id
            .map(str::to_owned)
            .or_else(|| creator_dbf_id.and_then(|d| self.card_id_of_dbf(d)));
        let Some(cc) = cc else { return };
        // 已在我方牌库里的实体补到创建者（已知洗入牌的逐张来源）
        if zone == "DECK" {
            self.note_my_deck_creator(entity_id, controller, Some(cc.as_str()), None);
        }
        if let Some(rec) = self.cs.opp_hand.get_mut(&entity_id) {
            if rec.creator_card_id.is_none() {
                rec.creator_card_id = Some(cc.clone());
            }
        }
        if self.cs.my_hand.contains_key(&entity_id)
            && !self.cs.history.my_hand_creator.contains_key(&entity_id)
        {
            self.cs
                .history
                .my_hand_creator
                .insert(entity_id, cc.clone());
        }
        if self.cs.active_secrets.contains_key(&entity_id)
            && !self.cs.secret_creators.contains_key(&entity_id)
        {
            self.cs.secret_creators.insert(entity_id, cc);
        }
    }

    pub(super) fn note_hand_and_keyword_tag(&mut self, ev: &TagEv<'_>) -> bool {
        if !self.bg.bg_mode && ev.tag == "ATK" && ev.value < 0 {
            self.cs.hand_attack.shift_remove(&ev.entity_id);
            self.cs.weapon_atk.shift_remove(&ev.entity_id);
            if ev.card_type == Some("HERO") {
                self.cs.hero_atk.shift_remove(&ev.controller);
            }
            if let Some(board) = self.cs.board.get_mut(&ev.entity_id) {
                board.atk = None;
            }
            if let Some(effect) = self.cs.effects.get_mut(&ev.entity_id) {
                effect.atk = None;
            }
            return true;
        }
        if !self.bg.bg_mode
            && matches!(ev.zone, Some("HAND" | "PLAY"))
            && crate::markers::is_entity_keyword(ev.tag)
        {
            let keywords = self.cs.entity_keywords.entry(ev.entity_id).or_default();
            if ev.tag == "SILENCED" && ev.value > 0 {
                keywords.retain(|tag, _| tag == "FROZEN");
            }
            let tag = if ev.tag == "VENOMOUS" {
                "POISONOUS"
            } else {
                ev.tag
            };
            keywords.insert(tag.to_owned(), ev.value > 0);
        }
        if !self.bg.bg_mode && ev.tag == "ATK" && ev.zone == Some("HAND") {
            self.cs.hand_attack.insert(ev.entity_id, ev.value.max(0));
            return true;
        }
        false
    }

    pub(super) fn note_entity_cost(&mut self, ev: &TagEv<'_>) {
        if !self.bg.bg_mode && ev.zone == Some("DECK") && ev.controller > 0 {
            // FULL_ENTITY may supply identity and COST without a separate Reveal.
            self.note_deck_known(
                ev.entity_id,
                ev.controller,
                ev.card_id,
                DeckKnownSource::Reveal,
                None,
            );
        }
        if ev.value >= 0 {
            self.cs.entity_cost.insert(ev.entity_id, ev.value);
        } else {
            self.cs.entity_cost.shift_remove(&ev.entity_id);
        }
    }

    /// 处理实体标签；raw 原样交给战棋实现。
    pub(super) fn on_entity_tag(&mut self, raw: &PowerEvent, ev: TagEv<'_>) {
        self.note_two_mana_cancel(
            &ev,
            matches!(
                raw,
                PowerEvent::EntityTag {
                    pending_two_mana_cancelled: true,
                    ..
                }
            ),
        );
        if self.note_hand_and_keyword_tag(&ev) {
            return;
        }
        // 奥秘职业 / 锁定、反制、预备（见 `super::secrets`）
        if self.on_secret_entity_tag(&ev) {
            return;
        }
        if ev.tag == "EXHAUSTED" {
            // 战棋英雄技能「本回合已用」镜像（`bgHeroPowerByPid[].exhausted`）只喂战斗模拟，
            // 随模拟一起不移植（见 `crate::bg` 模块文档的「被砍掉的模拟相关成员」）。
            // EXHAUSTED 在此处理后返回，不进入后面的标签流水线。
            return;
        }
        if ev.tag == "DISPLAYED_CREATOR" {
            let previous = self.cs.displayed_hand_creators.get(&ev.entity_id).copied();
            if ev.value > 0 {
                self.cs
                    .displayed_hand_creators
                    .insert(ev.entity_id, ev.value);
            } else {
                self.cs.displayed_hand_creators.shift_remove(&ev.entity_id);
            }
            if previous != Some(ev.value) {
                let pick = self.elemental_pick(ev.value, ev.controller);
                if let Some(card) = self.cs.opp_hand.get_mut(&ev.entity_id) {
                    card.elemental_pick = pick;
                }
            }
            return;
        }
        if ev.tag == "COIN_CARD" {
            if ev.value == 1 {
                self.cs
                    .coin_entities
                    .insert(ev.entity_id, ev.card_id.to_owned());
            } else {
                self.cs.coin_entities.shift_remove(&ev.entity_id);
            }
            return;
        }
        if ev.tag == "ZONE_POSITION" {
            self.note_zone_position_tag(&ev);
            return;
        }
        if ev.tag == "COPIED_FROM_ENTITY_ID" || ev.tag == "LINKED_ENTITY" {
            if ev.zone == Some("DECK") && ev.value > 0 {
                let card_id = if ev.card_id.is_empty() {
                    self.known_card_id_of_entity(ev.value)
                } else {
                    ev.card_id.to_owned()
                };
                if !card_id.is_empty() {
                    self.note_deck_known(
                        ev.entity_id,
                        ev.controller,
                        &card_id,
                        DeckKnownSource::Copied,
                        None,
                    );
                }
            }
            return;
        }
        if ev.tag == "PREMIUM" {
            if ev.value > 0 {
                self.bg.bg_premium_entities.insert(ev.entity_id);
            } else {
                self.bg.bg_premium_entities.shift_remove(&ev.entity_id);
            }
            if self.bg.bg_mode {
                self.with_bg_ctx(|ops, ctx| ops.refresh_bg_pool_holding(ctx));
            }
            return;
        }
        if ev.tag == "ATK" {
            if ev.card_type == Some("HERO") {
                if ev.controller != 0 {
                    self.cs.hero_atk.insert(ev.controller, ev.value.max(0));
                }
            } else if ev.card_type == Some("WEAPON")
                || self.cs.effects.get(&ev.entity_id).map(|e| e.kind) == Some(EffectKind::Weapon)
            {
                self.cs.weapon_atk.insert(ev.entity_id, ev.value);
            } else if ev.card_type == Some("MINION")
                || self.cs.minions_in_play.contains_key(&ev.entity_id)
            {
                let state = board_entity_state(&mut self.cs.board, ev.entity_id);
                state.controller = Some(ev.controller);
                state.atk = Some(ev.value);
            }
        }
        if ev.tag == "COST" {
            self.note_entity_cost(&ev);
        }
        if !self.bg.bg_mode {
            self.apply_constructed_board_tag(&ev);
        }
        if ev.tag == "FORGED" {
            if ev.value > 0 {
                self.cs.forged_entities.insert(ev.entity_id);
            } else {
                self.cs.forged_entities.shift_remove(&ev.entity_id);
            }
        }
        if ev.tag == "NUM_TURNS_IN_HAND" {
            if ev.value > 0 {
                self.cs.turns_in_hand.insert(ev.entity_id, ev.value);
            } else {
                self.cs.turns_in_hand.shift_remove(&ev.entity_id);
            }
        }
        // 两张表只记正值；0 与作废观测 -1 均清除记录，作废另记入 script_data_invalid。
        // （效果进度据此回「不知道」而不是 0），下一次正常观测即移除
        if ev.tag == "TAG_SCRIPT_DATA_NUM_1" {
            match script_num(&ev).filter(|n| *n > 0) {
                Some(n) => {
                    self.cs.script_data_num1.insert(ev.entity_id, n);
                }
                None => {
                    self.cs.script_data_num1.shift_remove(&ev.entity_id);
                }
            }
            self.note_script_data_validity(&ev);
            self.note_abyssal_curse_value(&ev);
            self.note_script_data_counters(&ev);
        }
        if ev.tag == "TAG_SCRIPT_DATA_NUM_2" {
            match script_num(&ev).filter(|n| *n > 0) {
                Some(n) => {
                    self.cs.script_data_num2.insert(ev.entity_id, n);
                }
                None => {
                    self.cs.script_data_num2.shift_remove(&ev.entity_id);
                }
            }
            self.note_script_data_validity(&ev);
            self.note_script_data_counters(&ev);
        }
        self.note_q8_history_tag(&ev);
        self.note_entity_link_tags(&ev);
        self.note_alt_card_text(&ev);
        self.note_late_entity_tags(raw, &ev);
    }

    pub(super) fn note_zone_position_tag(&mut self, ev: &TagEv<'_>) {
        if !self.bg.bg_mode {
            if ev.zone == Some("PLAY") && ev.value > 0 && ev.controller > 0 {
                self.cs
                    .board_positions
                    .insert(ev.entity_id, (ev.controller, ev.value));
            } else {
                self.cs.board_positions.shift_remove(&ev.entity_id);
            }
        }
        if self.bg.bg_mode {
            if ev.value > 0 {
                self.bg.bg_play_pos.insert(ev.entity_id, ev.value);
            } else {
                self.bg.bg_play_pos.shift_remove(&ev.entity_id);
            }
            if self.bg.bg_board_collecting && self.bg.bg_board_buf.contains_key(&ev.entity_id) {
                self.with_bg_ctx(|ops, ctx| ops.attach_bg_board_live(ctx));
            }
        }
        // 牌库内的位置变化（挖掘置底 / 「置于牌库顶」）：位置即情报
        if ev.zone == Some("DECK") {
            self.note_deck_position(ev.entity_id, ev.controller, ev.value, ev.card_id);
        }
        // 场上随从的站位不入表
        if !self.cs.minions_in_play.contains_key(&ev.entity_id) {
            self.cs.entity_pos.insert(ev.entity_id, ev.value);
        }
    }

    pub(super) fn note_late_entity_tags(&mut self, raw: &PowerEvent, ev: &TagEv<'_>) {
        if ev.tag == "TITAN_ABILITY_USED_1" {
            self.cs.titan_used1.insert(ev.entity_id, ev.value);
        }
        if ev.tag == "TITAN_ABILITY_USED_2" {
            self.cs.titan_used2.insert(ev.entity_id, ev.value);
        }
        if ev.tag == "TITAN_ABILITY_USED_3" {
            self.cs.titan_used3.insert(ev.entity_id, ev.value);
        }
        // 古神第 4 项技能（1–3 与泰坦同一组标签，解析器已统一成泰坦旧名）
        if ev.tag == "ACTIVATABLE_MINION_ABILITY_USED_4" {
            self.cs.titan_used4.insert(ev.entity_id, ev.value);
        }
        // HDT AssembledHalves: first=trigger, second=effect. A choice entity sets the half it
        // does NOT provide to 1; the other (dbf) half is the one it offers (`offered_half`).
        // 负值原样存下，由 `assemble::Half::of` 标成非法：实时路径（`hm-memory` / `live_assemble`）
        // 读到负半段整条拒收，日志路径则把它标成非法，让每个消费方都按「拿不准」处理。
        if ev.tag == "CRAFTABLE_FIRST_HALF_DBID" || ev.tag == "CRAFTABLE_SECOND_HALF_DBID" {
            let half = usize::from(ev.tag == "CRAFTABLE_SECOND_HALF_DBID");
            if let Some(slot) = self
                .cs
                .assembled
                .entry(ev.entity_id)
                .or_default()
                .get_mut(half)
            {
                *slot = ev.value;
            }
        }
        if ev.tag == "ATTACHED" {
            self.note_counter_enchant(ev.entity_id, ev.card_id, ev.controller);
            let parent_in_opp_hand = self.cs.opp_hand.contains_key(&ev.value);
            self.apply_hand_attach(
                ev.entity_id,
                ev.value,
                (!ev.card_id.is_empty()).then(|| ev.card_id.to_owned()),
                parent_in_opp_hand,
            );
        }
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.apply_bg_tag(ctx, raw));
        } else if ev.card_type == Some("HERO") && constructed_hero_vital_field(ev.tag).is_some() {
            self.apply_constructed_hero_tag(ev);
        }
        self.apply_effect_tag(ev);
    }

    /// 处理玩家标签。
    pub(super) fn on_player_tag(&mut self, player_id: i64, tag: &str, value: i64) {
        if tag == crate::events::MINION_MANA_SPENT_TAG {
            if !self.bg.bg_mode && player_id > 0 && value > 0 {
                let count = if player_id == self.cs.my_player_id {
                    &mut self.cs.history.minion_mana.mine
                } else {
                    &mut self.cs.history.minion_mana.opp
                };
                *count = count.saturating_add(value);
            }
            return;
        }
        // 四个 CTHUN_ABILITYn_USED 并成按位记的「已触发种类」（0 值不清位，同兆示口径）
        let value =
            if self.rules.player_counter_tag(tag) == Some(PlayerCounterTagKind::CthunAbilities) {
                let prev = self
                    .cs
                    .cthun_abilities
                    .get(&player_id)
                    .copied()
                    .unwrap_or(0);
                prev | super::super::counters::cthun_ability_bit(tag)
                    .filter(|_| value > 0)
                    .unwrap_or(0)
            } else {
                value
            };
        let hero_power_prev = (self.rules.player_counter_tag(tag)
            == Some(PlayerCounterTagKind::HeroPower))
        .then(|| self.cs.hero_power_used.get(&player_id).copied());
        // 兆示层数只收非零值（HDT `HeraldCounter` 同口径：清零不覆盖已兆示的层数）
        let herald_reset =
            self.rules.player_counter_tag(tag) == Some(PlayerCounterTagKind::Herald) && value == 0;
        if let Some(field) = self.rules.player_counter_tag(tag).filter(|_| !herald_reset) {
            let slot = match field {
                PlayerCounterTagKind::Corpses => &mut self.cs.corpses,
                PlayerCounterTagKind::CorpsesSpent => &mut self.cs.corpses_spent,
                PlayerCounterTagKind::Excavate => &mut self.cs.excavate_tier,
                PlayerCounterTagKind::MaxResources => &mut self.cs.max_resources,
                PlayerCounterTagKind::OverloadOwed => &mut self.cs.overload_owed,
                PlayerCounterTagKind::OverloadLocked => &mut self.cs.overload_locked,
                PlayerCounterTagKind::OverloadGame => &mut self.cs.overload_this_game,
                PlayerCounterTagKind::HeroPower => &mut self.cs.hero_power_used,
                PlayerCounterTagKind::Jade => &mut self.cs.jade_golem,
                PlayerCounterTagKind::Invoke => &mut self.cs.invoke_count,
                PlayerCounterTagKind::CthunAtk => &mut self.cs.cthun_atk_buff,
                PlayerCounterTagKind::CthunHp => &mut self.cs.cthun_hp_buff,
                PlayerCounterTagKind::CthunEye => &mut self.cs.cthun_eye,
                PlayerCounterTagKind::CthunBody => &mut self.cs.cthun_body,
                PlayerCounterTagKind::CthunMaw => &mut self.cs.cthun_maw,
                PlayerCounterTagKind::CthunHeart => &mut self.cs.cthun_heart,
                PlayerCounterTagKind::Imbue => &mut self.cs.imbue,
                PlayerCounterTagKind::Starship => &mut self.cs.starship_discount,
                PlayerCounterTagKind::Herald => &mut self.cs.herald,
                PlayerCounterTagKind::CthunAbilities => &mut self.cs.cthun_abilities,
                PlayerCounterTagKind::Healed => &mut self.cs.amount_healed,
                PlayerCounterTagKind::LeylineTrigger => &mut self.cs.leyline_trigger,
                PlayerCounterTagKind::Asteroid => &mut self.cs.asteroid_damage,
                PlayerCounterTagKind::AnimalCompanion => &mut self.cs.extra_animal_companion,
            };
            if !self.bg.bg_mode && field == PlayerCounterTagKind::Corpses && value < 0 {
                slot.shift_remove(&player_id);
            } else {
                slot.insert(player_id, value);
            }
        }
        if let Some(prev) = hero_power_prev {
            self.note_hero_power_used(player_id, prev, value);
        }
        // 硬币 / 激活后的临时水晶，剩余法力要把它加回来。
        if !self.bg.bg_mode {
            let state = match tag {
                "RESOURCES" => Some(&mut self.cs.mana),
                "RESOURCES_USED" => Some(&mut self.cs.mana_used),
                "TEMP_RESOURCES" => Some(&mut self.cs.temp_mana),
                _ => None,
            };
            if let Some(state) = state {
                if value < 0 {
                    state.shift_remove(&player_id);
                } else {
                    state.insert(player_id, value);
                }
            }
        }
        if tag == "CURRENT_SPELLPOWER" && !self.bg.bg_mode {
            self.cs.spell_power.insert(player_id, value);
        }
        if tag == "SPELLPOWER_DOUBLE" && !self.bg.bg_mode && value >= 0 {
            self.cs.spell_power_double.insert(player_id, value);
        }
        if tag == "LEYLINE_EFFECT_INCREASE" && !self.bg.bg_mode && player_id > 0 && value > 0 {
            self.cs.leyline_effect_increase.insert(player_id, value);
        }
        // 战棋金币 / 下回合金币 / 血宝石：由 BgOps 维护
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.on_bg_player_tag(ctx, player_id, tag, value));
        }
    }

    /// 深渊诅咒（`card-support-questions.md` Q20，按 HDT `AbyssalCurseCounter`）：记下每个控制者的诅咒最近一次的伤害值，
    /// 诅咒离手后不清；事件上没有身份时取已知身份。观测作废（[`script_num`] 为 `None`）时该控制者记成
    /// 作废标记（值 `None`，区别于「没见过」的无键）：读的一侧回「不知道」、徽章任何模式都不出，直到下一次正常观测。
    pub(super) fn note_abyssal_curse_value(&mut self, ev: &TagEv<'_>) {
        if self.bg.bg_mode || ev.controller <= 0 {
            return;
        }
        let card_id = if ev.card_id.is_empty() {
            self.known_card_id_of_entity(ev.entity_id)
        } else {
            ev.card_id.to_owned()
        };
        if card_id.is_empty()
            || !self.rules.counter_table_contains(
                super::super::rules_api::CounterTable::AbyssalCurseTokens,
                &card_id,
            )
        {
            return;
        }
        // 作废（`None`）也记下来：该控制者的值此后「不知道」，直到下一次正常观测
        self.cs
            .abyssal_curse_latest
            .insert(ev.controller, script_num(ev));
    }

    /// 计数器里按 `TAG_SCRIPT_DATA_NUM_1` / `NUM_2` 记的卡（`card-support-questions.md` Q17）：死亡之翼减费按附魔实体记、取本侧之和，
    /// 潜入葛拉卡与基尔加丹的传送门按控制者记最近一次的值，阿沙隆的完美异变按附魔实体记两格进化。事件上没有身份时取已知身份。
    /// 观测作废（[`script_num`] 为 `None`）时该实体 / 控制者记成作废标记（四本账值 `None`、阿沙隆那格 −1），
    /// 不保留旧值，读的一侧据此回「不知道」。
    pub(super) fn note_script_data_counters(&mut self, ev: &TagEv<'_>) {
        use super::super::rules_api::CounterTable as T;
        if self.bg.bg_mode || ev.controller <= 0 {
            return;
        }
        let card_id = if ev.card_id.is_empty() {
            self.known_card_id_of_entity(ev.entity_id)
        } else {
            ev.card_id.to_owned()
        };
        if card_id.is_empty() {
            return;
        }
        let value = script_num(ev);
        let has = |table| self.rules.counter_table_contains(table, &card_id);
        if has(T::AshalonEnchantments) {
            let slot = usize::from(ev.tag != "TAG_SCRIPT_DATA_NUM_1");
            let adapts = self
                .cs
                .ashalon_adapts
                .entry(ev.entity_id)
                .or_insert((ev.controller, [0, 0]));
            adapts.0 = ev.controller;
            // 作废观测记 −1：读侧见到任一格作废就整枚不出，下一次正常观测才恢复
            adapts.1[slot] = value.unwrap_or(-1);
            return;
        }
        if ev.tag == "TAG_SCRIPT_DATA_NUM_1" {
            if has(T::DeathwingDiscountEnchantments) {
                match value {
                    // 正常观测到 0：这张没减费，不上账
                    Some(0) => {
                        self.cs.deathwing_discounts.shift_remove(&ev.entity_id);
                    }
                    // 正值上账；作废记 `None`，整侧的和随之「不知道」
                    value => {
                        self.cs
                            .deathwing_discounts
                            .insert(ev.entity_id, (ev.controller, value));
                    }
                }
            }
            if has(T::GolakkaIds) {
                self.cs.golakka_buff.insert(ev.controller, value);
            }
        } else if has(T::KiljaedenPortalIds) {
            self.cs.kiljaeden_buff.insert(ev.controller, value);
        }
    }

    /// 计数器里按附魔进场记的卡（`card-support-questions.md` Q17）：星界自动机、青玉展品、白银之手新兵增益、魔网减费。同一附魔实体只记一次
    ///（定义与改挂都会再报 `ATTACHED`），事件上没有身份时取已知身份。
    pub(super) fn note_counter_enchant(&mut self, entity_id: i64, card_id: &str, controller: i64) {
        use super::super::rules_api::CounterTable as T;
        if self.bg.bg_mode || controller <= 0 || self.cs.counter_enchants.contains_key(&entity_id) {
            return;
        }
        let card_id = if card_id.is_empty() {
            self.known_card_id_of_entity(entity_id)
        } else {
            card_id.to_owned()
        };
        let counted = [
            T::AstralAutomatonEnchantments,
            T::JadeDisplayEnchantments,
            T::RecruitAttackEnchantments,
            T::RecruitHealthEnchantments,
            T::LeylineCostEnchantments,
        ]
        .into_iter()
        .any(|table| self.rules.counter_table_contains(table, &card_id));
        if counted {
            self.cs
                .counter_enchants
                .insert(entity_id, (controller, card_id));
        }
    }

    /// `card-support-questions.md` Q8：复生 / 黑暗之赐 / 星舰发射。战棋不记。
    pub(super) fn note_q8_history_tag(&mut self, ev: &TagEv<'_>) {
        if self.bg.bg_mode || ev.entity_id <= 0 {
            return;
        }
        match ev.tag {
            "HAS_BEEN_REBORN" => {
                if ev.value <= 0
                    || !self.cs.game.in_game
                    || self.cs.game.during_mulligan == Some(true)
                {
                    return;
                }
                let card_id = self.q8_tag_card_id(ev);
                if card_id.is_empty() {
                    return;
                }
                self.cs
                    .has_been_reborn
                    .insert(ev.entity_id, (ev.controller, card_id));
            }
            "IS_NIGHTMARE_BONUS" => {
                if ev.value <= 0 {
                    self.cs.nightmare_bonus.shift_remove(&ev.entity_id);
                    return;
                }
                let card_id = self.q8_tag_card_id(ev);
                if card_id.is_empty() {
                    return;
                }
                self.cs.nightmare_bonus.insert(
                    ev.entity_id,
                    super::super::session::NightmareBonus {
                        controller: ev.controller,
                        card_id,
                        card_type: ev.card_type.unwrap_or_default().to_owned(),
                        zone: ev.zone.unwrap_or_default().to_owned(),
                    },
                );
            }
            "TAG_SCRIPT_DATA_NUM_6" => match script_num(ev) {
                // 0 = 不再知道；作废观测同样清掉，消费侧（Q8 历史池 / 侦察兵牌库顶）没有这一项就不出
                Some(n) if n != 0 => {
                    self.cs.script_data_num6.insert(ev.entity_id, n);
                }
                _ => {
                    self.cs.script_data_num6.shift_remove(&ev.entity_id);
                }
            },
            "LAUNCHPAD" => {
                let prev = self.cs.launchpad.insert(ev.entity_id, ev.value);
                if ev.value == 1 && ev.controller > 0 {
                    self.cs.launchpad_owner.insert(ev.entity_id, ev.controller);
                }
                if prev != Some(1) || ev.value != 0 {
                    return;
                }
                self.note_starship_launch(ev);
            }
            "PARENT_CARD" => {
                if ev.value > 0 {
                    let card_id = self.q8_tag_card_id(ev);
                    self.cs
                        .parent_card
                        .insert(ev.entity_id, (ev.value, card_id));
                } else {
                    self.cs.parent_card.shift_remove(&ev.entity_id);
                }
            }
            _ => {}
        }
    }

    pub(super) fn note_starship_launch(&mut self, ev: &TagEv<'_>) {
        let card_id = self.q8_tag_card_id(ev);
        if card_id.is_empty() {
            return;
        }
        if self
            .cards
            .get_by_alias(&card_id)
            .is_some_and(|c| !c.has_mechanic("STARSHIP"))
        {
            return;
        }
        let owner = self
            .cs
            .launchpad_owner
            .get(&ev.entity_id)
            .copied()
            .filter(|c| *c > 0)
            .unwrap_or(ev.controller);
        let mut pieces = Vec::new();
        // 部件卡号未知（`PARENT_CARD` 来时没卡号、也查不到）：进不了清单，但要记下清单不完整
        let mut has_unknown_piece = false;
        for (parent, piece_id) in self.cs.parent_card.values() {
            if *parent != ev.entity_id {
                continue;
            }
            if piece_id.is_empty() {
                has_unknown_piece = true;
                continue;
            }
            if self
                .cards
                .get_by_alias(piece_id)
                .is_some_and(|c| !c.has_mechanic("STARSHIP_PIECE"))
            {
                continue;
            }
            pieces.push(piece_id.clone());
        }
        self.cs
            .history
            .starships_launched
            .push(super::super::session::StarshipLaunch {
                controller: owner,
                starship_id: card_id,
                pieces,
                has_unknown_piece,
            });
    }

    pub(super) fn q8_tag_card_id(&self, ev: &TagEv<'_>) -> String {
        if ev.card_id.is_empty() {
            self.known_card_id_of_entity(ev.entity_id)
        } else {
            ev.card_id.to_owned()
        }
    }

    pub(super) fn note_q8_history_zone(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode {
            return;
        }
        if let Some(n) = self.cs.nightmare_bonus.get_mut(&ev.entity_id) {
            n.zone = ev.to.to_owned();
        }
        match ev.to {
            "SETASIDE" => self.forget_q8_entity(ev.entity_id, true),
            "REMOVEDFROMGAME" => self.forget_q8_entity(ev.entity_id, false),
            _ => {}
        }
    }

    /// 复生与发射台随实体消失；黑暗之赐附魔在 `REMOVEDFROMGAME` 仍用来还原对手侧清单。
    pub(super) fn forget_q8_entity(&mut self, entity_id: i64, drop_nightmare: bool) {
        if self.bg.bg_mode {
            return;
        }
        self.cs.has_been_reborn.shift_remove(&entity_id);
        self.cs.parent_card.shift_remove(&entity_id);
        self.cs.launchpad.shift_remove(&entity_id);
        self.cs.launchpad_owner.shift_remove(&entity_id);
        if drop_nightmare
            || self
                .cs
                .nightmare_bonus
                .get(&entity_id)
                .is_none_or(|n| n.card_type != "ENCHANTMENT")
        {
            self.cs.nightmare_bonus.shift_remove(&entity_id);
            self.cs.script_data_num6.shift_remove(&entity_id);
        }
    }

    /// 灵能之力（`SC_755e`）进场（`card-support-questions.md` Q17）：同一附魔实体只记一次；创建者在
    /// `PROTOSS_DOUBLE_DISCOUNT_CREATORS`（阿塔尼斯）里的减 2，其余减 1。`ATTACHED` 不带创建者，所以挂在区移动与揭示上。
    pub(super) fn note_protoss_discount(
        &mut self,
        entity_id: i64,
        card_id: &str,
        controller: i64,
        creator_card_id: Option<&str>,
        creator_dbf_id: Option<i64>,
    ) {
        use super::super::rules_api::CounterTable as T;
        if self.bg.bg_mode
            || controller <= 0
            || self.cs.protoss_discounts.contains_key(&entity_id)
            || !self
                .rules
                .counter_table_contains(T::ProtossDiscountEnchantments, card_id)
        {
            return;
        }
        let creator = creator_card_id.map(str::to_owned).or_else(|| {
            creator_dbf_id
                .and_then(|dbf| self.cards.get_by_dbf(dbf))
                .map(|c| c.id.clone())
        });
        let double = creator.is_some_and(|id| {
            self.rules
                .counter_table_contains(T::ProtossDoubleDiscountCreators, &id)
        });
        self.cs
            .protoss_discounts
            .insert(entity_id, (controller, if double { 2 } else { 1 }));
    }

    /// 应用持续效果标签。
    pub(super) fn apply_effect_tag(&mut self, ev: &TagEv<'_>) {
        if ev.tag == "QUEST_PROGRESS" || ev.tag == "QUEST_PROGRESS_TOTAL" {
            let mut cached = self
                .cs
                .quest_tag_cache
                .get(&ev.entity_id)
                .copied()
                .unwrap_or(QuestTagCache::default());
            if ev.tag == "QUEST_PROGRESS" {
                cached.progress = Some(ev.value);
            } else {
                cached.total = Some(ev.value);
            }
            self.cs.quest_tag_cache.insert(ev.entity_id, cached);
            let is_secret_effect = self
                .cs
                .effects
                .get(&ev.entity_id)
                .is_some_and(|e| matches!(e.kind, EffectKind::Quest | EffectKind::Objective));
            // Battlegrounds offers/publishes its quests outside SECRET as well.
            let bg_quest = self.bg.bg_mode
                && self.secret_effect_kind(Some(ev.card_id)) == Some(EffectKind::Quest);
            if is_secret_effect || ev.zone == Some("SECRET") || bg_quest {
                let cid = (!ev.card_id.is_empty()).then(|| ev.card_id.to_owned());
                self.remember_secret_effect(ev.entity_id, cid.as_deref(), ev.controller);
            }
            return;
        }
        let Some(entry_kind) = self.cs.effects.get(&ev.entity_id).map(|e| e.kind) else {
            return;
        };
        if ev.tag == "LOCATION_ACTION_COOLDOWN" && entry_kind == EffectKind::Location {
            // 地标使用：已确认开放的地标进入冷却才算使用；快照初始冷却不算新使用。
            let (cooldown, controller) = self
                .cs
                .effects
                .get(&ev.entity_id)
                .map(|e| (e.cooldown, e.controller))
                .unwrap_or((None, 0));
            if !self.bg.bg_mode && cooldown == Some(0) && ev.value > 0 && controller > 0 {
                if controller == self.cs.my_player_id {
                    self.cs.history.locations_used.mine += 1;
                } else {
                    self.cs.history.locations_used.opp += 1;
                }
            }
        }
        let Some(entry) = self.cs.effects.get_mut(&ev.entity_id) else {
            return;
        };
        if (ev.tag == "DURABILITY" && entry.kind == EffectKind::Weapon)
            || (ev.tag == "HEALTH"
                && matches!(entry.kind, EffectKind::Weapon | EffectKind::Location))
        {
            entry.durability = Some(ev.value);
        } else if ev.tag == "DAMAGE"
            && matches!(entry.kind, EffectKind::Weapon | EffectKind::Location)
        {
            entry.damage = Some(ev.value);
            self.cs.effect_damage_unlisted.shift_remove(&ev.entity_id);
        } else if ev.tag == "ATK" && entry.kind == EffectKind::Weapon {
            entry.atk = Some(ev.value);
        } else if ev.tag == "LOCATION_ACTION_COOLDOWN" && entry.kind == EffectKind::Location {
            entry.cooldown = Some(ev.value);
        }
    }

    /// 应用构筑英雄标签。
    pub(super) fn apply_constructed_hero_tag(&mut self, ev: &TagEv<'_>) {
        let Some(field) = constructed_hero_vital_field(ev.tag) else {
            return;
        };
        let pid = ev.controller;
        if pid == 0 {
            return;
        }
        // 手牌/牌库/墓地英雄牌不得盖掉场上英雄
        if ev.zone.is_some_and(|z| z != "PLAY") {
            return;
        }
        let bound = self.cs.hero_entity_id.get(&pid).copied();
        match bound {
            Some(b) if b != ev.entity_id => {
                self.cs.hero_entity_id.insert(pid, ev.entity_id);
                self.cs.hero_vitals.insert(pid, HeroVitals::default());
            }
            None => {
                self.cs.hero_entity_id.insert(pid, ev.entity_id);
            }
            _ => {}
        }
        let v = self.cs.hero_vitals.entry(pid).or_default();
        match field {
            HeroVitalField::Health => v.health = Some(ev.value),
            HeroVitalField::Damage => v.damage = ev.value,
            HeroVitalField::Armor => {
                v.armor = ev.value.max(0);
                v.armor_known = ev.value >= 0;
            }
        }
    }

    /// 清除构筑场面战斗状态。
    pub(super) fn clear_constructed_board_combat(&mut self, entity_id: i64) {
        self.cs.board.shift_remove(&entity_id);
        self.cs.titan_used1.shift_remove(&entity_id);
        self.cs.titan_used2.shift_remove(&entity_id);
        self.cs.titan_used3.shift_remove(&entity_id);
        self.cs.titan_used4.shift_remove(&entity_id);
    }

    /// 应用构筑场面标签。
    pub(super) fn apply_constructed_board_tag(&mut self, ev: &TagEv<'_>) {
        let is_minion =
            ev.card_type == Some("MINION") || self.cs.minions_in_play.contains_key(&ev.entity_id);
        if !is_minion {
            return;
        }
        if ev.tag == "HEALTH" || ev.tag == "DAMAGE" {
            let state = board_entity_state(&mut self.cs.board, ev.entity_id);
            if ev.tag == "HEALTH" {
                state.health = Some(ev.value);
            } else {
                state.damage = Some(ev.value);
            }
            return;
        }
        if !super::super::session::BoardFlags::known_tag(ev.tag) {
            return;
        }
        if ev.value > 0 {
            board_entity_state(&mut self.cs.board, ev.entity_id)
                .flags
                .set_tag(ev.tag, true);
        } else if let Some(state) = self.cs.board.get_mut(&ev.entity_id) {
            state.flags.set_tag(ev.tag, false);
        }
    }
}
