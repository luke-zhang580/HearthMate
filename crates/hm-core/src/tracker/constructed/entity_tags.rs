//! 实体与玩家标签：TAG_CHANGE 的构筑侧处理（费用 / 关键字 / 计数器 / 星舰 / Q8 历史 / 星灵折扣 / 英雄与场面标签）。

use super::*;
use crate::tracker::{rules_api::CounterTable, session::ResolvedRelic};

impl Tracker {
    /// 判断 `child` 是否属于 `parent` 的子选项/衍生卡（如 `BE_784t2` 之于 `BE_784`），
    /// 避免迟到 `CreatorUpdate` 报回母卡时把已绑定的子选项错判为来源变形。
    fn is_creator_sub_option(
        cards: &dyn crate::cards_db::CardsDb,
        child: &str,
        parent: &str,
    ) -> bool {
        let child_base = crate::card_id::strip_set_prefix(child);
        let parent_base = crate::card_id::strip_set_prefix(parent);
        if child_base == parent_base {
            return true;
        }
        if let Some(rest) = child_base.strip_prefix(parent_base) {
            let mut chars = rest.chars();
            if matches!(chars.next(), Some('t' | 'a' | 'b' | 'T' | 'A' | 'B'))
                && chars.all(|c| c.is_ascii_digit())
            {
                return true;
            }
        }
        cards
            .related_groups_of(parent)
            .tokens
            .iter()
            .any(|tok| tok.id == child)
    }

    /// 更新实体创建者记录。
    pub(super) fn on_creator_update(
        &mut self,
        entity_id: i64,
        controller: i64,
        zone: &str,
        creator_entity_id: Option<i64>,
        creator_card_id: Option<&str>,
        creator_dbf_id: Option<i64>,
    ) {
        if let Some(source) = creator_entity_id {
            self.check_beatrix_creator(entity_id, controller, zone, source);
            self.reject_public_hand_result_creator(entity_id, source);
            self.note_board_copy_creator(entity_id, controller, source);
            self.note_deck_generation_creator(entity_id, controller, zone == "DECK", source);
            self.check_shuffled_spell_creator(entity_id, controller, source);
        }
        let cc = creator_card_id
            .map(str::to_owned)
            .or_else(|| creator_dbf_id.and_then(|d| self.card_id_of_dbf(d)));
        if let Some(source) = creator_entity_id {
            self.note_secret_origin_creator(
                entity_id,
                controller,
                source,
                cc.as_deref().unwrap_or(""),
            );
        }
        let Some(cc) = cc else { return };
        if cc != crate::card_id::THISTLE_TEA_SET {
            self.invalidate_tea_set_pair(entity_id);
        }
        if self
            .cs
            .history
            .ectoplasm_births
            .get(&entity_id)
            .is_some_and(|birth| {
                cc != crate::card_id::SLIME_EM
                    || creator_entity_id.is_some_and(|source| source != birth.source_entity)
            })
        {
            self.cs.history.ectoplasm_births.swap_remove(&entity_id);
        }
        if let Some(source) = creator_entity_id.filter(|&id| id > 0) {
            self.cs.entity_creator_id.insert(entity_id, source);
        }
        // 已在我方牌库里的实体补到创建者（已知洗入牌的逐张来源）
        if zone == "DECK" {
            self.note_my_deck_creator(entity_id, controller, Some(cc.as_str()), None);
        }
        if let Some(rec) = self.cs.opp_hand.get_mut(&entity_id) {
            let proxy_parent = rec.creator_pool_actor.as_ref().and_then(|actor| {
                let creator = creator_entity_id?;
                (actor.matches_dark_gift_proxy(creator, &cc)
                    || actor.matches_creator_proxy(creator, &cc))
                .then(|| {
                    (
                        actor.displayed_source,
                        actor.displayed_source_card_id.clone(),
                    )
                })
            });
            let (creator_entity_id, normalized) = proxy_parent.unwrap_or((creator_entity_id, None));
            let cc = normalized.as_deref().unwrap_or(&cc);
            if rec.arcanomicon_leyline.is_some_and(|(source, _)| {
                creator_entity_id.is_some_and(|actual| actual != source)
                    || cc != crate::card_id::ARCANOMICON
            }) {
                rec.arcanomicon_leyline = None;
            }
            if rec.trust_fall.as_ref().is_some_and(|pair| {
                creator_entity_id.is_some_and(|id| id != pair.source) || cc != "WORK_001"
            }) {
                rec.trust_fall = None;
            }
            if rec.confirmed_choice.as_ref().is_some_and(|choice| {
                creator_entity_id.is_some_and(|actual| actual != choice.source_entity)
                    || cc != choice.source_card
            }) {
                rec.confirmed_choice = None;
            }
            if rec.coin_birth.as_ref().is_some_and(|birth| {
                creator_entity_id.is_some_and(|source| source != birth.source_entity)
                    || crate::card_id::strip_set_prefix(cc) != birth.source_card_id
            }) {
                rec.coin_birth = None;
                rec.aya_coin = None;
            }
            if let Some(source) = creator_entity_id {
                if let Some(expected) = rec.pending_discount_source.take() {
                    if expected != source {
                        rec.creation_cost_delta = None;
                    }
                }
            }
            let cards = self.cards.as_ref();
            let creator_identity_changed = rec.creator_pool_actor.as_ref().is_some_and(|actor| {
                actor.displayed_source.is_some()
                    && actor.displayed_source == creator_entity_id
                    && actor
                        .displayed_source_card_id
                        .as_deref()
                        .is_some_and(|id| id != cc && !Self::is_creator_sub_option(cards, id, cc))
            });
            if let Some(actor) = rec.creator_pool_actor.as_mut().filter(|actor| {
                creator_identity_changed
                    && actor.public_hand_birth.is_some_and(|birth| {
                        matches!(
                            birth.effect,
                            crate::card_id::PublicHandEffect::FixedDiscount(_)
                                | crate::card_id::PublicHandEffect::RepeatableSpell
                                | crate::card_id::PublicHandEffect::SizedCopy { .. }
                                | crate::card_id::PublicHandEffect::DefeatedMinionCopy
                        )
                    })
            }) {
                actor.public_hand_birth = None;
            }
            if !creator_identity_changed
                && rec
                    .creator_card_id
                    .as_deref()
                    .is_none_or(|id| id == cc || Self::is_creator_sub_option(cards, id, cc))
            {
                if let Some(actor) = rec.creator_pool_actor.as_mut().filter(|actor| {
                    actor.displayed_source.is_some() && actor.displayed_source == creator_entity_id
                }) {
                    actor.confirmed_by_creator = true;
                }
            }
            if !creator_identity_changed && rec.creator_card_id.is_none() {
                rec.creator_card_id = Some(cc.to_owned());
            }
            if rec.creator_pool_actor.as_ref().is_some_and(|actor| {
                (actor.action.is_some()
                    || actor.public_hand_birth.is_some_and(|birth| {
                        matches!(
                            birth.effect,
                            crate::card_id::PublicHandEffect::Gallywix { .. }
                        )
                    }))
                    && actor.displayed_source.is_some()
                    && creator_entity_id.is_some()
                    && actor.displayed_source != creator_entity_id
            }) {
                rec.creator_pool_actor = None;
            }
        }
        self.remember_played_creator_pool(entity_id);
        self.note_reload_repeat(entity_id, creator_entity_id);
        self.note_card_copy_links_on_creator(entity_id, creator_entity_id);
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
            && self
                .cs
                .secret_hand_origins
                .get(&entity_id)
                .is_none_or(|origin| {
                    !origin.creator_conflicted && origin.pending_direct_actor.is_none()
                })
        {
            self.cs.secret_creators.insert(entity_id, cc);
        }
    }

    pub(super) fn note_hand_and_keyword_tag(&mut self, ev: &TagEv<'_>) -> bool {
        if !self.bg.bg_mode && ev.tag == crate::events::MAGNETIZED_PLAY_TAG && ev.value > 0 {
            self.cs
                .pending_secret_elims
                .retain(|p| p.played_minion_entity_id != Some(ev.entity_id));
            return true;
        }
        if !self.bg.bg_mode && ev.tag == crate::events::HAND_BUFF_SOURCE_TAG {
            if !ev.card_id.is_empty()
                && self.cs.opp_hand.contains_key(&ev.entity_id)
                && self.rules.hand_buff_target_type(ev.card_id).is_some()
            {
                self.cs
                    .history
                    .opp_hand_buff_sources
                    .entry(ev.entity_id)
                    .or_default()
                    .insert(ev.card_id.to_owned());
            }
            return true;
        }
        if !self.bg.bg_mode && ev.tag == "DURABILITY" && ev.zone == Some("HAND") {
            if ev.value < 0 {
                self.cs.hand_durability.shift_remove(&ev.entity_id);
            } else {
                self.cs.hand_durability.insert(ev.entity_id, ev.value);
            }
            return true;
        }
        if !self.bg.bg_mode && ev.zone == Some("HAND") {
            match ev.tag {
                "IMMOLATING" => {
                    let st = self.cs.hand_immolate.entry(ev.entity_id).or_default();
                    st.immolating = ev.value > 0;
                    if !st.immolating {
                        st.stage = 0;
                    }
                    return true;
                }
                "IMMOLATESTAGE" => {
                    let st = self.cs.hand_immolate.entry(ev.entity_id).or_default();
                    st.stage = ev.value.max(0);
                    return true;
                }
                "SUPPRESS_IMMOLATE_VISUAL_FOR_OPPONENT" => {
                    let st = self.cs.hand_immolate.entry(ev.entity_id).or_default();
                    st.suppress_for_opp = ev.value > 0;
                    return true;
                }
                "REVEALED"
                    if ev.value == 0
                        && self.cs.my_player_id > 0
                        && ev.controller > 0
                        && ev.controller != self.cs.my_player_id =>
                {
                    if let Some(rec) = self.cs.opp_hand.get_mut(&ev.entity_id) {
                        rec.card_id = None;
                    }
                    self.cs.entity_cost.shift_remove(&ev.entity_id);
                    self.cs.hand_attack.shift_remove(&ev.entity_id);
                    self.cs.hand_health.shift_remove(&ev.entity_id);
                    self.cs.hand_durability.shift_remove(&ev.entity_id);
                    self.cs.forget_keywords(ev.entity_id);
                    self.cs.hand_immolate.shift_remove(&ev.entity_id);
                    return true;
                }
                _ => {}
            }
        }
        if !self.bg.bg_mode && ev.tag == "HEALTH" && ev.value < 0 && ev.zone == Some("HAND") {
            self.cs.hand_health.shift_remove(&ev.entity_id);
            return true;
        }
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
            if ev.tag == "SILENCED" && ev.value > 0 {
                self.cs.forget_board_grants(ev.entity_id);
                if ev.card_id == crate::card_id::SPECIMEN_JAR {
                    self.cs.script_data_num6.shift_remove(&ev.entity_id);
                    self.cs.specimen_jar_contents.shift_remove(&ev.entity_id);
                }
                if let Some(keywords) = self.cs.entity_keywords.get_mut(&ev.entity_id) {
                    keywords.retain(|tag, _| tag == "FROZEN");
                }
            }
            let keywords = self.cs.entity_keywords.entry(ev.entity_id).or_default();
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
        if !self.bg.bg_mode && ev.tag == "HEALTH" && ev.zone == Some("HAND") {
            self.cs.hand_health.insert(ev.entity_id, ev.value.max(0));
            return true;
        }
        false
    }

    pub(super) fn note_entity_cost(
        &mut self,
        ev: &TagEv<'_>,
        cached: bool,
        whispers_cost_blocks: &[i64],
    ) {
        if cached
            && ev.zone == Some("HAND")
            && self
                .cs
                .opp_hand
                .get(&ev.entity_id)
                .is_some_and(|hand| hand.tutor_draw_cost_delta.is_some())
        {
            // 进入手牌时日志可能重发抽牌减费前的缓存旧费用。
            return;
        }
        // R17.3-08 / R17.14-03 / R17.16-01：双侧牌库匿名实体（`card_id == ""`）的 COST 标签一律忽略，
        // 严禁按私有 `entity_id` 回填 `deck_known[eid].observed_cost`、`whispers_deck_known_writes`、
        // `entity_cost` 或 `old_god_cost_reads`（杜绝对手 `REV_021` 探底等场景在 `my_hidden_non_top_exits == 0` 下泄露）。
        if !self.bg.bg_mode
            && ev.zone == Some("DECK")
            && ev.controller > 0
            && self.cs.my_player_id > 0
            && ev.card_id.is_empty()
        {
            return;
        }
        if !self.bg.bg_mode && ev.zone == Some("DECK") && ev.controller > 0 {
            if !ev.card_id.is_empty() {
                self.reconcile_revealed_deck_owner(ev.entity_id, ev.controller, ev.card_id, false);
            }
            // FULL_ENTITY may supply identity and COST without a separate Reveal.
            self.note_deck_known(
                ev.entity_id,
                ev.controller,
                ev.card_id,
                DeckKnownSource::Reveal,
                None,
            );
            let side = if ev.controller == self.cs.my_player_id {
                hm_contract::types::MatchSide::Me
            } else {
                hm_contract::types::MatchSide::Opp
            };
            let current_card_id = if ev.card_id.is_empty() {
                let known = if side == hm_contract::types::MatchSide::Me {
                    &self.cs.history.deck_known.mine
                } else {
                    &self.cs.history.deck_known.opp
                };
                known.get(&ev.entity_id).map(|e| e.card_id.clone())
            } else {
                Some(ev.card_id.to_owned())
            };
            let old_god_reduction = current_card_id
                .as_deref()
                .map_or(0, |cid| self.old_god_cost_reduction(side, cid));
            let is_mine = side == hm_contract::types::MatchSide::Me;
            let known = if is_mine {
                &mut self.cs.history.deck_known.mine
            } else {
                &mut self.cs.history.deck_known.opp
            };
            if let Some(entry) = known.get_mut(&ev.entity_id) {
                if ev.value >= 0 {
                    entry.observed_cost = Some(ev.value);
                    entry.observed_old_god_reduction = old_god_reduction;
                    for &whispers_eid in whispers_cost_blocks {
                        self.cs.whispers_deck_known_writes.insert((
                            is_mine,
                            whispers_eid,
                            ev.entity_id,
                        ));
                    }
                } else {
                    entry.observed_cost = None;
                    entry.observed_old_god_reduction = 0;
                    self.cs
                        .whispers_deck_known_writes
                        .retain(|&(m, _, target)| !(m == is_mine && target == ev.entity_id));
                }
            }
        }
        if ev.value >= 0 {
            self.cs.entity_cost.insert(ev.entity_id, ev.value);
        } else {
            self.cs.entity_cost.shift_remove(&ev.entity_id);
        }
        let history = &mut self.cs.history;
        if cached
            && history
                .old_god_cost_reads
                .get(&ev.entity_id)
                .is_some_and(|read| read.controller == ev.controller && read.cost == ev.value)
        {
            return;
        }
        if ev.value >= 0 && ev.controller > 0 && !self.bg.bg_mode {
            self.record_old_god_cost_read(ev.entity_id, ev.controller, ev.value);
        } else {
            history.old_god_cost_reads.shift_remove(&ev.entity_id);
        }
    }

    pub(super) fn record_old_god_cost_read(&mut self, entity: i64, controller: i64, cost: i64) {
        if cost < 0 || controller <= 0 || self.bg.bg_mode {
            return;
        }
        let reduction = if controller == self.cs.my_player_id {
            self.cs.history.old_god_cost_reduction.mine
        } else {
            self.cs.history.old_god_cost_reduction.opp
        };
        let mother_delta = self
            .cs
            .opp_hand_cost_delta
            .get(&entity)
            .copied()
            .unwrap_or(0);
        crate::tracker::session::bounded_insert(
            &mut self.cs.history.old_god_cost_reads,
            entity,
            crate::tracker::session::OldGodCostRead {
                controller,
                cost,
                reduction,
                mother_delta,
            },
        );
    }

    /// 处理实体标签；raw 原样交给战棋实现。
    pub(super) fn on_entity_tag(&mut self, raw: &PowerEvent, ev: TagEv<'_>) {
        if self.on_early_entity_tag(&ev) {
            return;
        }
        let (pending_one, pending_two) = match raw {
            PowerEvent::EntityTag {
                pending_one_mana_cancelled,
                pending_two_mana_cancelled,
                ..
            } => (*pending_one_mana_cancelled, *pending_two_mana_cancelled),
            _ => (false, false),
        };
        self.note_mana_cancel(&ev, pending_one, pending_two);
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
            self.on_displayed_creator_tag(&ev);
            return;
        }
        if self.on_identity_or_position_tag(&ev) {
            return;
        }
        self.on_combat_and_script_entity_tag(raw, &ev);
        self.note_q8_history_tag(&ev);
        self.note_entity_link_tags(&ev);
        self.note_alt_card_text(&ev);
        self.note_late_entity_tags(raw, &ev);
    }

    fn on_early_entity_tag(&mut self, ev: &TagEv<'_>) -> bool {
        match ev.tag {
            crate::card_id::LIGHTBUG_BOTTLE_TAG => {
                self.note_lightbug_bottle(ev);
            }
            "POWERED_UP" => {
                if !self.bg.bg_mode
                    && ev.zone == Some("HAND")
                    && ev.controller > 0
                    && (crate::card_id::has_hand_power_flag(ev.card_id)
                        || (ev.card_id.is_empty() && ev.controller == self.cs.my_player_id))
                    && matches!(ev.value, 0 | 1)
                {
                    match crate::card_id::strip_set_prefix(ev.card_id) {
                        face @ ("WC_803" | crate::card_id::UNSTABLE_SPELLCASTER)
                            if ev.value == 1 && self.cs.game.turn > 0 =>
                        {
                            let turns = if face == crate::card_id::UNSTABLE_SPELLCASTER {
                                &mut self.cs.last_spell_damage_turn
                            } else {
                                &mut self.cs.last_healing_turn
                            };
                            turns.insert(ev.controller, self.cs.game.turn);
                        }
                        "WC_803" | crate::card_id::UNSTABLE_SPELLCASTER => {}
                        _ => {
                            self.cs.hand_powered_up.insert(ev.entity_id, ev.value == 1);
                        }
                    }
                } else if !self.bg.bg_mode
                    && ev.zone == Some("PLAY")
                    && ev.controller > 0
                    && ev.card_id == crate::card_id::ERUPTING_VOLCANO
                    && matches!(ev.value, 0 | 1)
                {
                    if let Some(location) =
                        self.cs.effects.get_mut(&ev.entity_id).filter(|effect| {
                            effect.card_id == ev.card_id && effect.controller == ev.controller
                        })
                    {
                        let turn = self.cs.game.turn;
                        location.fire_bonus_turn =
                            (ev.value == 1 && turn > 0).then_some((ev.controller, turn));
                    }
                }
            }
            tag if tag == crate::card_id::TEMPORARY_TAG => {
                if !self.bg.bg_mode
                    && ev.zone == Some("HAND")
                    && ev.controller > 0
                    && matches!(ev.value, 0 | 1)
                {
                    self.cs.hand_temporary.insert(
                        ev.entity_id,
                        crate::tracker::session::HandTemporary::Tag(ev.value == 1),
                    );
                }
            }
            "ADDITIONAL_PLAY_REQS_1" => {
                if !self.bg.bg_mode && ev.card_id == crate::card_id::NAGALING && ev.controller > 0 {
                    if ev.value > 0 {
                        self.cs.nagaling_spells.insert(ev.entity_id, ev.value);
                    } else {
                        self.cs.nagaling_spells.shift_remove(&ev.entity_id);
                    }
                }
            }
            tag if tag == crate::events::DEFERRED_HAND_EXIT_TAG => {
                if ev.zone == Some("PLAY")
                    && (self.cs.my_hand.contains_key(&ev.entity_id)
                        || self.cs.opp_hand.contains_key(&ev.entity_id))
                {
                    self.cs.pending_hand_exits.insert(ev.entity_id);
                }
            }
            _ => return false,
        }
        true
    }

    fn on_displayed_creator_tag(&mut self, ev: &TagEv<'_>) {
        if matches!(self.cs.hand_temporary.get(&ev.entity_id),
            Some(crate::tracker::session::HandTemporary::Generated { source, .. }) if *source != ev.value)
        {
            self.cs.hand_temporary.swap_remove(&ev.entity_id);
        }
        self.reject_public_hand_result_creator(ev.entity_id, ev.value);
        self.note_board_copy_creator(ev.entity_id, ev.controller, ev.value);
        self.note_deck_generation_creator(
            ev.entity_id,
            ev.controller,
            ev.zone == Some("DECK"),
            ev.value,
        );
        self.check_shuffled_spell_creator(ev.entity_id, ev.controller, ev.value);
        if self
            .cs
            .history
            .ectoplasm_births
            .get(&ev.entity_id)
            .is_some_and(|birth| ev.value != birth.source_entity)
        {
            self.cs.history.ectoplasm_births.swap_remove(&ev.entity_id);
        }
        self.note_secret_origin_creator(ev.entity_id, ev.controller, ev.value, "");
        let previous = self.cs.displayed_hand_creators.get(&ev.entity_id).copied();
        if ev.value > 0 {
            self.cs
                .displayed_hand_creators
                .insert(ev.entity_id, ev.value);
        } else {
            self.cs.displayed_hand_creators.shift_remove(&ev.entity_id);
        }
        if previous != Some(ev.value) {
            let pick = self.attack_pool_pick(ev.value, ev.controller);
            let informant_class = self.displayed_informant_class(ev.entity_id, ev.value);
            if let Some(card) = self.cs.opp_hand.get_mut(&ev.entity_id) {
                card.informant_class = informant_class;
                if card.ascent.is_some_and(|ascent| ascent.source != ev.value) {
                    card.ascent = None;
                    if card.creator_card_id.as_deref() == Some(crate::card_id::YOGG_ASCENT) {
                        card.creator_card_id = None;
                    }
                }
                if card
                    .arcanomicon_leyline
                    .is_some_and(|(source, _)| source != ev.value)
                {
                    card.arcanomicon_leyline = None;
                }
                if card
                    .trust_fall
                    .as_ref()
                    .is_some_and(|pair| pair.source != ev.value)
                {
                    card.trust_fall = None;
                }
                if card
                    .confirmed_choice
                    .as_ref()
                    .is_some_and(|choice| choice.source_entity != ev.value)
                {
                    card.confirmed_choice = None;
                }
                if let Some(birth) = card.coin_birth.as_mut() {
                    if birth.source_entity == ev.value {
                        birth.confirmed = true;
                    } else {
                        card.coin_birth = None;
                        card.aya_coin = None;
                    }
                }
                if let Some(source) = card.pending_discount_source.take() {
                    if source != ev.value {
                        card.creation_cost_delta = None;
                    }
                }
                if card
                    .attack_pool_pick
                    .is_none_or(|old| old.source_entity != ev.value)
                {
                    card.attack_pool_pick = pick;
                    card.attack_pool_play_seq = None;
                }
            }
            self.remember_played_attack_pool(ev.entity_id);
            self.remember_played_hand_copy(ev.entity_id);
            self.remember_played_creator_pool(ev.entity_id);
            self.note_reload_repeat(ev.entity_id, (ev.value > 0).then_some(ev.value));
            self.note_card_copy_links_on_creator(ev.entity_id, (ev.value > 0).then_some(ev.value));
        }
    }

    fn on_identity_or_position_tag(&mut self, ev: &TagEv<'_>) -> bool {
        match ev.tag {
            "COIN_CARD" => {
                if ev.value == 1 {
                    self.cs
                        .coin_entities
                        .insert(ev.entity_id, ev.card_id.to_owned());
                } else {
                    self.cs.coin_entities.shift_remove(&ev.entity_id);
                }
            }
            "CARD_ALTERNATE_COST" => {
                if ev.value > 0 {
                    self.cs.entity_alternate_cost.insert(ev.entity_id, ev.value);
                    for pending in &mut self.cs.history.pending_spell_casts {
                        if pending.entity_id == ev.entity_id {
                            pending.alt_paid = true;
                        }
                    }
                } else {
                    self.cs.entity_alternate_cost.shift_remove(&ev.entity_id);
                }
                if ev.controller > 0
                    && ev.controller == self.cs.my_player_id
                    && ev.zone == Some("HAND")
                {
                    use crate::tracker::session::HandPayment;
                    match ev.value {
                        0 => {
                            self.cs.my_hand_payment.shift_remove(&ev.entity_id);
                        }
                        1 => {
                            self.cs
                                .my_hand_payment
                                .insert(ev.entity_id, HandPayment::Health);
                        }
                        _ => {
                            self.cs
                                .my_hand_payment
                                .insert(ev.entity_id, HandPayment::Unknown);
                        }
                    }
                }
                if let Some(card) = self.cs.opp_hand.get_mut(&ev.entity_id) {
                    card.health_payment_override = (ev.value >= 0).then_some(ev.value == 1);
                }
            }
            "MODULAR_ENTITY_PART_1" | "MODULAR_ENTITY_PART_2" => {
                let index = usize::from(ev.tag == "MODULAR_ENTITY_PART_2");
                if super::super::elise::is_elise_location(ev.card_id) {
                    self.cs
                        .elise_location_parts
                        .entry(ev.entity_id)
                        .or_default()[index] = ev.value;
                }
                self.note_kazakus_trial_part(ev, index);
            }
            "ZONE_POSITION" => self.note_zone_position_tag(ev),
            "COPIED_FROM_ENTITY_ID" | "LINKED_ENTITY" => {
                if ev.tag == "COPIED_FROM_ENTITY_ID" && ev.value > 0 {
                    self.cs.entity_copied_from.insert(ev.entity_id, ev.value);
                    if let Some(actor) = self
                        .cs
                        .opp_hand
                        .get_mut(&ev.entity_id)
                        .and_then(|card| card.creator_pool_actor.as_mut())
                    {
                        if actor.public_hand_birth.is_some_and(|birth| {
                            matches!(
                                birth.effect,
                                crate::card_id::PublicHandEffect::Gallywix { copied_from }
                                if copied_from.map(|entity| entity.get()) != Some(ev.value)
                            )
                        }) {
                            actor.public_hand_birth = None;
                        }
                    }
                    if self.cs.opp_hand.contains_key(&ev.entity_id)
                        && self.cs.opp_hand.contains_key(&ev.value)
                    {
                        self.link_opp_hand_copies(ev.entity_id, ev.value);
                    }
                }
                if ev.zone == Some("DECK")
                    && ev.value > 0
                    && !self.cs.shattered.contains(&ev.entity_id)
                    && !self.cs.shattered.contains(&ev.value)
                {
                    let card_id = if !ev.card_id.is_empty() {
                        ev.card_id.to_owned()
                    } else if ev.controller == self.cs.my_player_id {
                        self.known_card_id_of_entity(ev.value)
                    } else {
                        // 对手牌库内的隐藏复制绝不反查我方私有手牌/牌库，只读取对手已公开手牌/场面身份。
                        self.public_card_id_of_entity(ev.value)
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
            }
            "PREMIUM" => {
                if ev.value > 0 {
                    self.bg.bg_premium_entities.insert(ev.entity_id);
                } else {
                    self.bg.bg_premium_entities.shift_remove(&ev.entity_id);
                }
                if self.bg.bg_mode {
                    if let Some(slot) = self.bg.bg_shop_slots.get_mut(&ev.entity_id) {
                        if let Some(id) = slot.minion_card_id.as_deref() {
                            *slot = crate::bg::pool::bg_shop_slot(
                                ev.entity_id,
                                slot.position,
                                id,
                                true,
                                ev.value == 1,
                                &*self.cards,
                            );
                        }
                    }
                    self.with_bg_ctx(|ops, ctx| ops.refresh_bg_pool_holding(ctx));
                }
            }
            _ => return false,
        }
        true
    }

    fn on_combat_and_script_entity_tag(&mut self, raw: &PowerEvent, ev: &TagEv<'_>) {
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
            let (cached_cost, whispers_cost_blocks) = match raw {
                PowerEvent::EntityTag {
                    cached_cost,
                    whispers_cost_blocks,
                    ..
                } => (*cached_cost, whispers_cost_blocks.as_slice()),
                _ => (false, &[][..]),
            };
            self.note_entity_cost(ev, cached_cost, whispers_cost_blocks);
        }
        if !self.bg.bg_mode {
            self.apply_constructed_board_tag(ev);
        }
        if ev.tag == "FORGED" {
            if ev.value > 0 {
                self.cs.forged_entities.insert(ev.entity_id);
            } else {
                self.cs.forged_entities.shift_remove(&ev.entity_id);
            }
        }
        if ev.tag == "FORGE_REVEALED"
            && ev.value == 1
            && ev.zone == Some("HAND")
            && ev.controller > 0
            && ev.controller != self.cs.my_player_id
        {
            if let Some(card) = self.cs.opp_hand.get_mut(&ev.entity_id) {
                card.forged_in_hand = true;
                card.copied_card_id = None;
            }
            self.unlink_opp_hand_copy_links(ev.entity_id);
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
            self.note_lightbug_bottle(ev);
            match script_num(ev).filter(|n| *n > 0) {
                Some(n) => {
                    self.cs.script_data_num1.insert(ev.entity_id, n);
                }
                None => {
                    self.cs.script_data_num1.shift_remove(&ev.entity_id);
                }
            }
            self.note_script_data_validity(ev);
            if !self.bg.bg_mode
                && ev.card_id == crate::card_id::YSHAARJ_TITAN_BANE
                && matches!(ev.zone, Some("HAND" | "DECK"))
                && ev.controller > 0
            {
                if let Some(value) = script_num(ev).filter(|n| *n <= 30) {
                    self.cs
                        .yshaarj_remaining
                        .insert(ev.entity_id, (ev.controller, value));
                } else {
                    self.cs.yshaarj_remaining.shift_remove(&ev.entity_id);
                }
            }
            self.note_abyssal_curse_value(ev);
            self.note_script_data_counters(ev);
        }
        if ev.tag == "TAG_SCRIPT_DATA_NUM_2" {
            match script_num(ev).filter(|n| *n > 0) {
                Some(n) => {
                    self.cs.script_data_num2.insert(ev.entity_id, n);
                }
                None => {
                    self.cs.script_data_num2.shift_remove(&ev.entity_id);
                }
            }
            self.note_script_data_validity(ev);
            self.note_script_data_counters(ev);
        }
    }

    fn note_lightbug_bottle(&mut self, ev: &TagEv<'_>) {
        let known_bottle = ev.card_id == crate::card_id::BOTTLED_LIGHTBUGS
            || (ev.card_id.is_empty() && self.cs.lightbug_bottles.contains_key(&ev.entity_id));
        if !self.bg.bg_mode
            && known_bottle
            && ev.controller > 0
            && matches!(ev.zone, Some("SETASIDE" | "HAND" | "DECK" | "PLAY"))
        {
            let count = script_num(ev).filter(|n| *n <= 10);
            self.cs.lightbug_bottles.insert(ev.entity_id, count);
        }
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
            if !self.bg.bg_in_combat && ev.zone == Some("PLAY") {
                let on_tavern_side = ev.controller > 0
                    && ev.controller != self.cs.my_player_id
                    && (self.bg.bg_seat_pid == 0 || ev.controller == self.bg.bg_seat_pid);
                if let Some(slot) = self.bg.bg_shop_slots.get_mut(&ev.entity_id) {
                    slot.position = if on_tavern_side { ev.value } else { 0 };
                }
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

    pub(super) fn record_relic_cast(
        &mut self,
        controller: i64,
        entity_id: i64,
        card_id: &str,
        cast_seq: NonZeroI64,
        total_observed: bool,
        xymox: Option<&crate::events::XymoxRelicSource>,
    ) {
        if controller <= 0 || entity_id <= 0 || !crate::card_id::is_relic(card_id) {
            return;
        }
        let history = &mut self.cs.history;
        let indexmap::map::Entry::Vacant(entry) = history.relic_casts.entry((entity_id, cast_seq))
        else {
            return;
        };
        entry.insert(ResolvedRelic {
            card_id: card_id.to_owned(),
            xymox: xymox.cloned(),
        });
        if !total_observed
            && self
                .rules
                .counter_table_contains(CounterTable::RelicCards, card_id)
        {
            let count = history.relic_improvements.entry(controller).or_default();
            *count = count.saturating_add(1);
        }
    }

    /// 处理玩家标签。
    pub(super) fn on_player_tag(&mut self, player_id: i64, tag: &str, value: i64) {
        if tag == crate::events::MAIN_START_STEP_TAG {
            if !self.bg.bg_mode {
                if value == 0 {
                    self.cs.in_turn_start_window = true;
                } else {
                    self.cs.in_turn_start_window = false;
                    self.finish_owner_turn_start_secret();
                }
            }
            return;
        }
        if tag == crate::events::SPELL_DAMAGE_TURN_TAG {
            if value > 0 && player_id > 0 && !self.bg.bg_mode {
                self.cs.last_spell_damage_turn.insert(player_id, value);
            }
            return;
        }
        if tag == crate::events::SPELL_DAMAGE_DEALT_TAG {
            if value > 0 && player_id > 0 && !self.bg.bg_mode {
                let slot = if player_id == self.cs.my_player_id {
                    &mut self.cs.spell_damage_this_turn.mine
                } else {
                    &mut self.cs.spell_damage_this_turn.opp
                };
                *slot = slot.saturating_add(value);
            }
            return;
        }
        if tag == crate::events::HERO_POWER_DAMAGE_TAG {
            if value > 0 && player_id > 0 && !self.bg.bg_mode {
                let slot = if player_id == self.cs.my_player_id {
                    &mut self.cs.history.hero_power_damage.mine
                } else {
                    &mut self.cs.history.hero_power_damage.opp
                };
                *slot = slot.saturating_add(value);
            }
            return;
        }
        if tag == crate::events::HEALING_INCREASE_TAG {
            if value > 0 && player_id > 0 && self.cs.game.turn > 0 && !self.bg.bg_mode {
                self.cs
                    .last_healing_turn
                    .insert(player_id, self.cs.game.turn);
            }
            return;
        }
        if tag == "HEALING_DOES_DAMAGE" {
            if player_id > 0 && !self.bg.bg_mode {
                if value > 0 {
                    self.cs.healing_deals_damage.insert(player_id);
                } else if value == 0 {
                    self.cs.healing_deals_damage.shift_remove(&player_id);
                }
            }
            return;
        }
        if tag == "MAX_EXCAVATE_TIER" {
            if player_id > 0 && !self.bg.bg_mode {
                self.cs.max_excavate_tier.insert(player_id, value);
            }
            return;
        }
        if tag == "NUM_FRIENDLY_MINIONS_THAT_DIED_THIS_TURN" {
            if player_id > 0 && value >= 0 && !self.bg.bg_mode {
                self.cs.reported_turn_deaths.insert(player_id, value);
            }
            return;
        }
        if tag == crate::events::RELIC_IMPROVEMENTS_TAG {
            if player_id > 0 && value >= 0 && !self.bg.bg_mode {
                self.cs.history.relic_improvements.insert(player_id, value);
            }
            return;
        }
        if tag == "MULLIGAN_STATE" {
            if player_id == self.cs.my_player_id
                && self.cs.game.during_mulligan != Some(false)
                && !self.bg.bg_mode
            {
                self.cs.game.mulligan_submitted = (value == 1).then_some(true);
            }
            return;
        }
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
        // 兆示层数只收非零值（HDT `HeraldCounter` 同口径：清零不覆盖已兆示的层数）
        let herald_reset =
            self.rules.player_counter_tag(tag) == Some(PlayerCounterTagKind::Herald) && value == 0;
        if let Some(field) = self.rules.player_counter_tag(tag).filter(|_| !herald_reset) {
            if field == PlayerCounterTagKind::Excavate
                && !self.bg.bg_mode
                && player_id > 0
                && matches!(value, 2 | 3)
            {
                self.cs.history.excavated_twice.insert(player_id);
            }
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
                PlayerCounterTagKind::RecruitAtkBuff => &mut self.cs.recruit_atk_buff,
                PlayerCounterTagKind::RecruitHpBuff => &mut self.cs.recruit_hp_buff,
            };
            if !self.bg.bg_mode && field == PlayerCounterTagKind::Corpses && value < 0 {
                slot.shift_remove(&player_id);
            } else {
                slot.insert(player_id, value);
            }
        }
        // 硬币 / 激活后的临时水晶，剩余法力要把它加回来。
        if !self.bg.bg_mode {
            let state = match tag {
                "RESOURCES" => Some(&mut self.cs.mana),
                "RESOURCES_USED" => Some(&mut self.cs.mana_used),
                "TEMP_RESOURCES" => Some(&mut self.cs.temp_mana),
                "MAXHANDSIZE" => Some(&mut self.cs.hand_limits),
                _ => None,
            };
            if let Some(state) = state {
                if tag != "MAXHANDSIZE"
                    && player_id == self.cs.my_player_id
                    && state.get(&player_id).copied() != Some(value)
                {
                    self.cs.pending_end_mana_secret = None;
                }
                if value < 0 || (tag == "MAXHANDSIZE" && value == 0) {
                    state.shift_remove(&player_id);
                } else {
                    state.insert(player_id, value);
                }
            }
        }
        if tag == "CURRENT_SPELLPOWER" && !self.bg.bg_mode {
            self.cs.spell_power.insert(player_id, value);
        }
        if tag == "CURRENT_TEMP_SPELLPOWER" && !self.bg.bg_mode {
            self.cs.temporary_spell_power.insert(player_id, value);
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
                // 0 = 不再知道；作废观测同样清掉，消费侧（Q8 历史池 / 侦察兵牌库顶 / 标本罐回退）没有这一项就不出
                Some(n) if n != 0 => {
                    self.cs.script_data_num6.insert(ev.entity_id, n);
                    self.cs.specimen_jar_contents.shift_remove(&ev.entity_id);
                }
                _ => {
                    self.cs.script_data_num6.shift_remove(&ev.entity_id);
                    self.cs.specimen_jar_contents.shift_remove(&ev.entity_id);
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
            "HIDDEN_SCRIPT_DATA_4" | "HIDDEN_SCRIPT_DATA_5" | "HIDDEN_SCRIPT_DATA_6" => {
                let idx = match ev.tag {
                    "HIDDEN_SCRIPT_DATA_4" => 0,
                    "HIDDEN_SCRIPT_DATA_5" => 1,
                    _ => 2,
                };
                if ev.value > 0 {
                    self.cs.hidden_script_data.entry(ev.entity_id).or_default()[idx] = ev.value;
                    if ev.controller > 0
                        && self.cards.get_by_dbf(ev.value).is_some_and(|c| {
                            c.card_type.as_deref() == Some("MINION") && c.has_race("BEAST")
                        })
                    {
                        self.cs
                            .companion_hidden_entity
                            .insert(ev.controller, ev.entity_id);
                    }
                } else if let Some(arr) = self.cs.hidden_script_data.get_mut(&ev.entity_id) {
                    arr[idx] = 0;
                }
            }
            "SPAWN_TIME_COUNT" => {
                if ev.value >= 2 {
                    self.cs.spawn_time_count.insert(ev.entity_id, ev.value);
                    if let Some((_, n)) = self.cs.protoss_discounts.get_mut(&ev.entity_id) {
                        *n = (*n).max(ev.value);
                    }
                } else {
                    self.cs.spawn_time_count.shift_remove(&ev.entity_id);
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

    pub(super) fn note_specimen_jar_contents(&mut self, entity_id: i64, contents_card_id: &str) {
        if let Some(card) = self.cards.get(contents_card_id).filter(|card| {
            card.id != crate::card_id::SPECIMEN_JAR
                && card.card_type.as_deref() == Some("MINION")
                && card.dbf_id > 0
        }) {
            self.cs
                .specimen_jar_contents
                .entry(entity_id)
                .or_insert(card.dbf_id);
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
            "GRAVEYARD" | "DECK" if ev.card_id == crate::card_id::SPECIMEN_JAR => {
                self.cs.script_data_num6.shift_remove(&ev.entity_id);
                self.cs.specimen_jar_contents.shift_remove(&ev.entity_id);
            }
            "HAND" if ev.from == "PLAY" && ev.card_id == crate::card_id::SPECIMEN_JAR => {
                self.cs.script_data_num6.shift_remove(&ev.entity_id);
                self.cs.specimen_jar_contents.shift_remove(&ev.entity_id);
            }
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
        self.cs.specimen_jar_contents.shift_remove(&entity_id);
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

    /// 灵能之力（`SC_755e`）与折跃门临时附魔（`SC_751e`）进场：同一附魔实体只记一次；
    /// `SC_755e` 永久累加（阿塔尼斯 -2，其余 -1），`SC_751e` 在场期间提供额外 -3、离场即清除。
    pub(super) fn note_protoss_discount(
        &mut self,
        entity_id: i64,
        card_id: &str,
        controller: i64,
        creator_card_id: Option<&str>,
        creator_dbf_id: Option<i64>,
    ) {
        use super::super::rules_api::CounterTable as T;
        if self.bg.bg_mode || controller <= 0 {
            return;
        }
        if self
            .rules
            .counter_table_contains(T::ProtossTempDiscountEnchantments, card_id)
        {
            self.cs
                .protoss_temp_discounts
                .entry(entity_id)
                .or_insert((controller, 3));
            return;
        }
        if self.cs.protoss_discounts.contains_key(&entity_id)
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
        let base = if double { 2 } else { 1 };
        let stacked = self
            .cs
            .spawn_time_count
            .get(&entity_id)
            .copied()
            .unwrap_or(1);
        self.cs
            .protoss_discounts
            .insert(entity_id, (controller, base.max(stacked)));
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
            let (cooldown, controller, loc_card) = self
                .cs
                .effects
                .get(&ev.entity_id)
                .map(|e| (e.cooldown, e.controller, e.card_id.clone()))
                .unwrap_or((None, 0, String::new()));
            if !self.bg.bg_mode && cooldown == Some(0) && ev.value > 0 && controller > 0 {
                if controller == self.cs.my_player_id {
                    self.cs.history.locations_used.mine += 1;
                    if !loc_card.is_empty() {
                        *self
                            .cs
                            .history
                            .locations_used_cards
                            .mine
                            .entry(loc_card)
                            .or_insert(0) += 1;
                    }
                } else {
                    self.cs.history.locations_used.opp += 1;
                    if !loc_card.is_empty() {
                        *self
                            .cs
                            .history
                            .locations_used_cards
                            .opp
                            .entry(loc_card)
                            .or_insert(0) += 1;
                    }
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
        if let Some(max_hp) = v.health {
            let cur_hp = max_hp.saturating_sub(v.damage.max(0));
            let prev = self.cs.hero_last_hp.insert(pid, (ev.entity_id, cur_hp));
            if !self.bg.bg_mode
                && self.cs.game.in_game
                && self.cs.game.turn > 0
                && self.cs.game.during_mulligan != Some(true)
            {
                if let Some((prev_eid, prev_hp)) = prev {
                    if prev_eid == ev.entity_id && prev_hp != cur_hp {
                        let my_hero = pid == self.cs.my_player_id;
                        if my_hero && self.cs.game.my_turn {
                            self.cs.history.hero_life_changes_on_turn.mine = self
                                .cs
                                .history
                                .hero_life_changes_on_turn
                                .mine
                                .saturating_add(1);
                        } else if !my_hero && !self.cs.game.my_turn {
                            self.cs.history.hero_life_changes_on_turn.opp = self
                                .cs
                                .history
                                .hero_life_changes_on_turn
                                .opp
                                .saturating_add(1);
                        }
                    }
                }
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
        if ev.card_type == Some("HERO") && ev.zone == Some("PLAY") && ev.controller > 0 {
            if ev.tag == "FROZEN" {
                if ev.value > 0 {
                    self.cs.hero_frozen.insert(ev.controller);
                } else {
                    self.cs.hero_frozen.shift_remove(&ev.controller);
                }
            } else if matches!(ev.tag, "WINDFURY" | "MEGA_WINDFURY") {
                if ev.value > 0 {
                    self.cs.hero_windfury.insert(ev.controller);
                } else {
                    self.cs.hero_windfury.shift_remove(&ev.controller);
                }
            } else if ev.tag == "NUM_ATTACKS_THIS_TURN" {
                self.cs
                    .hero_attacks_this_turn
                    .insert(ev.controller, ev.value.max(0));
            } else if ev.tag == "EXTRA_ATTACKS_THIS_TURN" {
                self.cs
                    .hero_extra_attacks_this_turn
                    .insert(ev.controller, ev.value.max(0));
            } else if ev.tag == "CANNOT_ATTACK_HEROES" {
                if ev.value > 0 {
                    self.cs.hero_cannot_attack_heroes.insert(ev.controller);
                } else {
                    self.cs
                        .hero_cannot_attack_heroes
                        .shift_remove(&ev.controller);
                }
            }
            return;
        }
        if ev.card_type == Some("WEAPON") && ev.tag == "CANNOT_ATTACK_HEROES" {
            if ev.zone == Some("PLAY") && ev.value > 0 {
                self.cs.weapon_cannot_attack_heroes.insert(ev.entity_id);
            } else {
                self.cs
                    .weapon_cannot_attack_heroes
                    .shift_remove(&ev.entity_id);
            }
            return;
        }
        let is_minion =
            ev.card_type == Some("MINION") || self.cs.minions_in_play.contains_key(&ev.entity_id);
        if !is_minion {
            return;
        }
        if ev.tag == "TAG_SCRIPT_DATA_NUM_1"
            && ev.card_id == crate::card_id::COLOSSUS_OF_THE_COLD
            && ev.zone == Some("PLAY")
        {
            let state = board_entity_state(&mut self.cs.board, ev.entity_id);
            state.colossus_thaw_mana = script_num(ev).filter(|n| (1..=99).contains(n));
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
        if matches!(
            ev.tag,
            "NUM_ATTACKS_THIS_TURN" | "EXTRA_ATTACKS_THIS_TURN" | "CANNOT_ATTACK_HEROES"
        ) {
            if ev.value > 0 {
                let state = board_entity_state(&mut self.cs.board, ev.entity_id);
                match ev.tag {
                    "NUM_ATTACKS_THIS_TURN" => state.num_attacks_this_turn = ev.value,
                    "EXTRA_ATTACKS_THIS_TURN" => state.extra_attacks_this_turn = ev.value,
                    _ => state.cannot_attack_heroes = true,
                }
            } else if let Some(state) = self.cs.board.get_mut(&ev.entity_id) {
                match ev.tag {
                    "NUM_ATTACKS_THIS_TURN" => state.num_attacks_this_turn = 0,
                    "EXTRA_ATTACKS_THIS_TURN" => state.extra_attacks_this_turn = 0,
                    _ => state.cannot_attack_heroes = false,
                }
            }
            return;
        }
        if matches!(ev.tag, "CHARGE" | "RUSH") {
            let on = ev.value > 0;
            if on {
                let state = board_entity_state(&mut self.cs.board, ev.entity_id);
                if ev.tag == "CHARGE" {
                    state.charge = true;
                } else {
                    state.rush = true;
                }
            } else if let Some(state) = self.cs.board.get_mut(&ev.entity_id) {
                if ev.tag == "CHARGE" {
                    state.charge = false;
                } else {
                    state.rush = false;
                }
            }
            return;
        }
        if !super::super::session::BoardFlags::known_tag(ev.tag) {
            return;
        }
        if ev.value > 0 {
            let state = board_entity_state(&mut self.cs.board, ev.entity_id);
            state.flags.set_tag(ev.tag, true);
            if ev.tag == "MEGA_WINDFURY" {
                state.mega_windfury = true;
            }
            if ev.tag == "SILENCED" {
                state.colossus_thaw_mana = None;
                state.mega_windfury = false;
                state.charge = false;
                state.rush = false;
                state.cannot_attack_heroes = false;
            }
        } else if let Some(state) = self.cs.board.get_mut(&ev.entity_id) {
            state.flags.set_tag(ev.tag, false);
            if ev.tag == "MEGA_WINDFURY" {
                state.mega_windfury = false;
            }
            if ev.tag == "FROZEN" {
                state.colossus_thaw_mana = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::events::PowerEvent;
    use crate::log::power::PowerLogParser;
    use crate::rules::RuleSet;
    use crate::test_support::scenario::{self, card, ranked_header};
    use crate::test_support::MapCardsDb;
    use crate::tracker::Tracker;

    #[test]
    fn late_parent_creator_update_sets_confirmed_by_creator_for_be784t2() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
        let mut h1 = card("HERO_08", 637, "HERO");
        h1.card_class = Some("MAGE".into());
        let mut h2 = card("HERO_09", 813, "HERO");
        h2.card_class = Some("PRIEST".into());
        let db = MapCardsDb {
            alias_lookup: true,
            class_lookup: true,
            gen_pool: true,
            ..MapCardsDb::from_cards(vec![
                h1,
                h2,
                card("BE_784", 95070, "MINION"),
                card("BE_784t", 95071, "SPELL"),
                card("BE_784t2", 95072, "SPELL"),
            ])
        };
        let mut t = Tracker::new(Box::new(db))
            .with_rules(Box::new(RuleSet::load(&dir)))
            .with_now(Box::new(|| 36_000_000));
        let mut p = PowerLogParser::new();
        t.feed_power_events(&ranked_header(&mut p), false, true);
        t.cs.meta.format_type = Some("FT_STANDARD".into());
        let setup = scenario::lines(
            &mut p,
            "+4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
             +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
             +20 BE_784\n:p=2\n:t=MINION\n:z=HAND\n\
             +21 BE_784t\n:p=2\n:t=SPELL\n:z=SETASIDE\n:PARENT_CARD=20\n\
             +22 BE_784t2\n:p=2\n:t=SPELL\n:z=SETASIDE\n:PARENT_CARD=20\n\
             @1 STEP=MAIN_ACTION\n@1 TURN=4\n@3 CURRENT_PLAYER=1",
        );
        t.feed_power_events(&setup, false, true);
        let mut evs = Vec::new();
        for line in [
            "D 12:00:01.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=20 EffectCardId= EffectIndex=0 Target=0 SubOption=1",
            "D 12:00:01.0100000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=20 tag=ZONE value=PLAY",
            "D 12:00:01.0200000 GameState.DebugPrintPower() -     BLOCK_START BlockType=POWER Entity=20 EffectCardId= EffectIndex=0 Target=0 SubOption=1",
            "D 12:00:01.0300000 GameState.DebugPrintPower() -         FULL_ENTITY - Creating ID=60 CardID=",
            "D 12:00:01.0300000 GameState.DebugPrintPower() -             tag=CONTROLLER value=2",
            "D 12:00:01.0300000 GameState.DebugPrintPower() -             tag=ZONE value=HAND",
            "D 12:00:01.0400000 GameState.DebugPrintPower() -     BLOCK_END",
            "D 12:00:01.0500000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=20 tag=ZONE value=GRAVEYARD",
            "D 12:00:01.0600000 GameState.DebugPrintPower() - BLOCK_END",
        ] {
            p.handle_line_into(line, &mut evs);
        }
        t.feed_power_events(&evs, false, true);
        let before =
            t.cs.opp_hand
                .get(&60)
                .and_then(|r| r.creator_pool_actor.as_ref())
                .expect("actor created from BE_784 SubOption=1");
        assert!(
            !before.confirmed_by_creator,
            "without birth CREATOR tag, confirmed_by_creator starts false"
        );
        t.feed_power_events(
            &[PowerEvent::CreatorUpdate {
                entity_id: 60,
                controller: 2,
                zone: "HAND".into(),
                creator_entity_id: Some(20),
                creator_card_id: Some("BE_784".into()),
                creator_dbf_id: None,
            }],
            false,
            true,
        );
        let after =
            t.cs.opp_hand
                .get(&60)
                .and_then(|r| r.creator_pool_actor.as_ref())
                .expect("actor kept after parent CreatorUpdate");
        assert!(
            after.confirmed_by_creator,
            "late parent CreatorUpdate must flip confirmed_by_creator=true for sub-option BE_784t2"
        );
        assert!(
            !t.cs.history.opp_play_pools.is_empty(),
            "late parent CreatorUpdate must record confirmed opp_play_pools entry"
        );
    }
}
