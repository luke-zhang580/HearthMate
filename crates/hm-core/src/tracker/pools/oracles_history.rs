//! 出牌时间线、已观测 Oracle、Q8 历史池与附魔/实体关联查询。

use crate::card_id::strip_set_prefix;
use indexmap::IndexMap;

use crate::cards_db::pool_filter::CastTarget;
use crate::cards_db::CardData;
use crate::events::PlayTarget;
use crate::rules::gen_pool::{GenPoolCostSource, GenPoolFilter, GenPoolSource};
use hm_contract::types::{
    CardLiteVM, DynamicRelatedKind, DynamicRelatedVM, EffectKind, MatchSide, OracleKind,
};

use crate::tracker::assemble::Half;
use crate::tracker::related::{
    fizzle_hand_preview, mixtape_oracle_cards, oracle_cards_from_ids, other_side, sort_gen_pool,
    tess_oracle_cards, zone_matches_gen_pool,
};
use crate::tracker::Tracker;

fn cast_target_matches(wanted: CastTarget, owner: i64, target: PlayTarget) -> Option<bool> {
    match (wanted, target) {
        (_, PlayTarget::NoTarget)
        | (CastTarget::Friendly | CastTarget::FriendlyMinion, PlayTarget::NonCharacter { .. })
        | (CastTarget::FriendlyMinion, PlayTarget::Character { minion: false, .. }) => Some(false),
        (_, PlayTarget::Character { controller, .. }) if owner > 0 && controller > 0 => {
            Some(controller == owner)
        }
        (CastTarget::Enemy, PlayTarget::NonCharacter { controller })
            if controller > 0 && owner > 0 && controller != owner =>
        {
            Some(false)
        }
        _ => None,
    }
}

impl Tracker {
    pub(super) fn specimen_jar_details(
        &self,
        side: MatchSide,
        entity: i64,
    ) -> Option<DynamicRelatedVM> {
        use crate::card_id::SPECIMEN_JAR;

        let dbf = self
            .cs
            .script_data_num6
            .get(&entity)
            .or_else(|| self.cs.specimen_jar_contents.get(&entity))
            .copied()?;
        let contents = self.cards.get_by_dbf(dbf)?;
        if contents.id == SPECIMEN_JAR || contents.card_type.as_deref() != Some("MINION") {
            return None;
        }
        let owner = self.related_player_id(side);
        let on_board = self
            .cs
            .minions_in_play
            .get(&entity)
            .is_some_and(|minion| minion.card_id == SPECIMEN_JAR && minion.controller == owner);
        if on_board
            && self
                .cs
                .board
                .get(&entity)
                .is_some_and(|state| state.flags.silenced)
        {
            return None;
        }
        if owner <= 0
            || (!on_board
                && !self
                    .identified_hand_cards(side)
                    .into_iter()
                    .any(|(id, card)| id == entity && card == SPECIMEN_JAR))
        {
            return None;
        }
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some("pop.linkedCard".to_owned()),
            cards: vec![contents.to_lite()],
            ..DynamicRelatedVM::default()
        })
    }

    /// 按打出时间线取最后、第一、本回合或上一回合的匹配牌。
    pub(super) fn timeline_cards(
        &self,
        side: MatchSide,
        card_id: &str,
        filter: &GenPoolFilter,
        klass: Option<&str>,
    ) -> Option<Vec<CardData>> {
        let rest = GenPoolFilter {
            last_played: None,
            first_played: None,
            played_this_turn: None,
            played_last_turn: None,
            cast_target: None,
            ..filter.clone()
        };
        let skip_self = filter.exclude_self != Some(false);
        let turn = self.cs.game.turn;
        let last_turn = (filter.played_last_turn == Some(true))
            .then(|| self.last_completed_turn(side))
            .flatten();
        let casts = matches!(
            filter.source,
            Some(GenPoolSource::Cast | GenPoolSource::OppCast)
        );
        // Target filters are only meaningful for successful casts.
        if filter.cast_target.is_some() && !casts {
            return None;
        }
        let timeline = &self.cs.play_timeline;
        let complete = match (filter.played_this_turn, last_turn) {
            (Some(true), _) => timeline.turn_complete(casts, turn),
            (_, Some(last)) => timeline.turn_complete(casts, last),
            _ => timeline.complete(casts),
        };
        let mut ordered = Vec::new();
        let mut seen = IndexMap::new();
        let mut unresolved = Vec::new();
        let cast_target = filter.cast_target.map(|target| {
            let target_side = if target == CastTarget::Enemy {
                other_side(side)
            } else {
                side
            };
            (target, self.related_player_id(target_side))
        });
        for (index, (play, target)) in self.cs.play_timeline.records(casts).enumerate() {
            if play.side != side
                || (filter.played_this_turn == Some(true) && play.turn != turn)
                || (filter.played_last_turn == Some(true) && last_turn != Some(play.turn))
            {
                continue;
            }
            let Some(card) = self.cards.get_by_alias(&play.card_id) else {
                unresolved.push((index, play.card_id.clone()));
                continue;
            };
            if !zone_matches_gen_pool(card, &rest, klass)
                || (skip_self && strip_set_prefix(card_id) == strip_set_prefix(&card.id))
            {
                continue;
            }
            let Some(target) = target else {
                unresolved.push((index, card.id.clone()));
                continue;
            };
            if let Some((wanted, owner)) = cast_target {
                match cast_target_matches(wanted, owner, target) {
                    Some(true) => {}
                    Some(false) => continue,
                    None => {
                        unresolved.push((index, card.id.clone()));
                        continue;
                    }
                }
            }
            ordered.push((index, card.clone()));
            seen.insert(card.id.clone(), card.clone());
        }
        if filter.last_played == Some(true) {
            return match ordered.pop() {
                Some((index, card)) if unresolved.iter().all(|(unknown, _)| *unknown < index) => {
                    Some(vec![card])
                }
                None if complete && unresolved.is_empty() => Some(Vec::new()),
                _ => None,
            };
        }
        if filter.first_played == Some(true) {
            return match ordered.into_iter().next() {
                Some((index, card))
                    if complete && unresolved.iter().all(|(unknown, _)| *unknown > index) =>
                {
                    Some(vec![card])
                }
                None if complete && unresolved.is_empty() => Some(Vec::new()),
                _ => None,
            };
        }
        if matches!(
            strip_set_prefix(card_id),
            crate::card_id::CHRONO_LORD_EPOCH | crate::card_id::LYNESSA_SUNSORROW
        ) {
            // 每次打出或施放都是独立事件，同名卡牌亦分别计次。
            return (complete && unresolved.is_empty())
                .then(|| ordered.into_iter().map(|(_, card)| card).collect());
        }
        (complete && unresolved.iter().all(|(_, id)| seen.contains_key(id)))
            .then(|| sort_gen_pool(seen.into_values().collect()))
    }

    pub(super) fn lookup_lite(&self) -> impl Fn(&str) -> Option<CardLiteVM> + '_ {
        move |id: &str| {
            self.cards
                .get_by_alias(id)
                .map(crate::cards_db::CardData::to_lite)
        }
    }

    /// 重放查询控制方本局打出的异职业牌；职业未知时隐藏，重连或中途接入缺口期间
    /// 的出牌记录不完整时同样整块隐藏。
    pub(super) fn tess_oracle(&self, side: MatchSide) -> Option<DynamicRelatedVM> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let my_klass = self.class_of_player(self.related_player_id(side))?;
        let vm = tess_oracle_cards(self.related_played(side), &my_klass, &*self.cards);
        // 卡库没有职业信息的牌拿不准是不是他职业：有就整块不出
        vm.unknown_count.is_none().then_some(vm)
    }

    /// 对手本局打出过的牌；历史缺口期间出牌记录不完整时整块隐藏。
    pub(super) fn mixtape_oracle(&self, side: MatchSide) -> Option<DynamicRelatedVM> {
        (!self.cs.play_timeline.has_gap())
            .then(|| mixtape_oracle_cards(self.related_played(other_side(side)), &*self.cards))
    }

    /// 指定实体只读仍在手的该实体；聚合行只有所有同名候选历史一致才可共用。
    pub(super) fn held3_oracle(
        &self,
        card_id: &str,
        entity_id: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        let want = self.rules.oracle_base_id(card_id);
        if let Some(entity_id) = entity_id {
            return Some(oracle_cards_from_ids(
                OracleKind::Held3,
                self.held3_entity_history(entity_id, &want)?,
                &self.lookup_lite(),
            ));
        }
        let mut shared: Option<&[String]> = None;
        for (eid, id) in &self.cs.my_hand {
            let effect = match self.assembled_effect_half(*eid) {
                Half::Dbf(dbf) => self.cards.get_by_dbf(dbf),
                Half::Own | Half::Open => None,
                // 效果半段非法：不知道这张是不是同名候选，聚合行整块不出
                Half::Invalid => return None,
            };
            if self.rules.oracle_base_id(id) != want
                && !effect.is_some_and(|c| self.rules.oracle_base_id(&c.id) == want)
            {
                continue;
            }
            // 同名但尚无持有记录同样是未知，不能只比较恰好有记录的那几张。
            let history = self.held3_entity_history(*eid, &want)?;
            if shared.is_some_and(|other| other != history) {
                return None;
            }
            shared = Some(history);
        }
        Some(oracle_cards_from_ids(
            OracleKind::Held3,
            shared?,
            &self.lookup_lite(),
        ))
    }

    /// 拼装实体的效果半段（后半）：来源卡 dbf、实体自己的（没拼装也算），或日志里的非法值。
    pub(super) fn assembled_effect_half(&self, entity_id: i64) -> Half {
        self.assembled_halves(entity_id)
            .map_or(Half::Own, |[_, effect]| Half::of(effect))
    }

    /// 效果半段非法时这张牌的身份拿不准，持有记录不出。
    pub(super) fn held3_entity_history(&self, entity_id: i64, want: &str) -> Option<&[String]> {
        let current = self.cs.my_hand.get(&entity_id)?;
        let effect = match self.assembled_effect_half(entity_id) {
            Half::Dbf(dbf) => self.cards.get_by_dbf(dbf)?.id.as_str(),
            Half::Own | Half::Open => current.as_str(),
            Half::Invalid => return None,
        };
        let record = self.cs.held_spell_casts.get(&entity_id)?;
        // 记录仍按原身份写入；不同效果的拼装卡不能借用原卡持有期。
        (record.history_known()
            && self.rules.oracle_base_id(effect) == want
            && self.rules.oracle_base_id(&record.card_id) == want)
            .then_some(record.spells.as_slice())
    }

    /// 查询菲兹尔手牌快照。
    pub(super) fn fizzle_oracle(&self) -> Option<DynamicRelatedVM> {
        let ids = match &self.cs.fizzle_snapshot {
            Some(ids) => ids.clone(),
            // 打出前的预览：手牌里有身份为空的实体时，预览会少掉它们
            None if self.cs.my_hand.values().any(String::is_empty) => return None,
            None => fizzle_hand_preview(self.cs.my_hand.values().cloned(), &|id| {
                self.rules.fizzle_source(id)
            }),
        };
        Some(oracle_cards_from_ids(
            OracleKind::Fizzle,
            &ids,
            &self.lookup_lite(),
        ))
    }

    /// 查询上一个战吼；历史缺口期间可能另有战吼打出，
    /// 缺口后未重新观测到记下的战吼时，无法证明它仍是最后一次，整块隐藏（与
    /// [`Self::timeline_cards`] 的 `lastPlayed`——缺口之后的记录可以重新确定「最后一张」）。
    pub(super) fn macaw_oracle(&self, side: MatchSide) -> Option<DynamicRelatedVM> {
        let last = match side {
            MatchSide::Me => self.cs.last_battlecry_card_id.as_deref(),
            MatchSide::Opp => self.cs.opp_last_battlecry_card_id.as_deref(),
        };
        if self.cs.play_timeline.has_gap()
            && !last.is_some_and(|last| {
                self.cs
                    .play_timeline
                    .records(false)
                    .any(|(play, _)| play.side == side && play.card_id == last)
            })
        {
            return None;
        }
        let ids: Vec<String> = last.map(str::to_owned).into_iter().collect();
        Some(oracle_cards_from_ids(
            OracleKind::Macaw,
            &ids,
            &self.lookup_lite(),
        ))
    }

    /// `card-support-questions.md` Q8：复生 / 黑暗之赐 / 星舰发射的历史池。
    /// `None` = 不是这几张；`Some(None)` = 是，但缺口或此刻没东西，整块不出。
    /// （锐目侦察兵的牌库顶，表 `LOOKOUT_IDS`）也从这里走。
    pub(super) fn q8_history_related(
        &self,
        card_id: &str,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<Option<DynamicRelatedVM>> {
        if self
            .rules
            .counter_table_contains(crate::tracker::rules_api::CounterTable::LookoutIds, card_id)
        {
            return Some(self.lookout_deck_top(side, entity_id));
        }
        let Some(cards) = (match strip_set_prefix(card_id) {
            "CAP_806" => self.q8_reborn_pool(side),
            "EDR_487" => self.q8_nightmare_pool(side, entity_id),
            "SC_400" | "SC_414" | "SC_414t" => self.q8_starship_pool(side),
            _ => return None,
        }) else {
            return Some(None);
        };
        Some((!cards.is_empty()).then(|| DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            cards: cards.iter().map(CardData::to_lite).collect(),
            ..DynamicRelatedVM::default()
        }))
    }

    pub(super) fn q8_reborn_pool(&self, side: MatchSide) -> Option<Vec<CardData>> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let pid = self.related_player_id(side);
        let mut cards = Vec::new();
        for (controller, card_id) in self.cs.has_been_reborn.values() {
            // The ledger is keyed by entity. Separate minions with the same face can all return.
            if *controller != pid {
                continue;
            }
            if let Some(card) = self.cards.get_by_alias(card_id).cloned() {
                cards.push(card);
            }
        }
        Some(sort_gen_pool(cards))
    }

    pub(in crate::tracker) fn q8_nightmare_pool(
        &self,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<Vec<CardData>> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let pid = self.related_player_id(side);
        let mut cards = Vec::new();
        if side == MatchSide::Me {
            for (eid, n) in &self.cs.nightmare_bonus {
                if n.controller != pid
                    || n.card_type != "SPELL"
                    || matches!(n.zone.as_str(), "SETASIDE" | "REMOVEDFROMGAME")
                {
                    continue;
                }
                if entity_id.is_some_and(|wallow| *eid <= wallow) {
                    continue;
                }
                if let Some(card) = self.cards.get_by_alias(&n.card_id).cloned() {
                    cards.push(card);
                }
            }
        } else {
            for (eid, n) in &self.cs.nightmare_bonus {
                if n.controller != pid
                    || n.card_type != "ENCHANTMENT"
                    || !matches!(n.zone.as_str(), "PLAY" | "REMOVEDFROMGAME")
                {
                    continue;
                }
                let dbf = self
                    .cs
                    .script_data_num6
                    .get(eid)
                    .copied()
                    .filter(|v| *v > 0)?;
                let card = self.cards.get_by_dbf(dbf).cloned()?;
                cards.push(card);
            }
        }
        Some(cards)
    }

    pub(super) fn q8_starship_pool(&self, side: MatchSide) -> Option<Vec<CardData>> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let pid = self.related_player_id(side);
        let mut cards = Vec::new();
        for launch in &self.cs.history.starships_launched {
            if launch.controller != pid {
                continue;
            }
            // 有部件卡号未知的那次发射：其余部件不能当完整清单，整块不出（同缺口）
            if launch.has_unknown_piece {
                return None;
            }
            if let Some(card) = self.cards.get_by_alias(&launch.starship_id).cloned() {
                cards.push(card);
            }
            for piece in &launch.pieces {
                if let Some(card) = self.cards.get_by_alias(piece).cloned() {
                    cards.push(card);
                }
            }
        }
        Some(cards)
    }

    /// （`card-support-questions.md` Q27）：悬停场上的饥饿古树 `EDR_494` 列它吃过的
    /// 随从、悬停霜之哀伤 `RLK_086` / `CORE_RLK_086` 列它杀过的随从——都是「宿主实体 → 挂着的附魔 →
    /// `TAG_SCRIPT_DATA_NUM_1` → 被吃 / 被杀实体 → 卡号」。形状同 [`Self::q8_history_related`]：
    /// `None` = 不是这两张；`Some(None)` = 是，但没给宿主实体、某件附魔反查不到或此刻没东西，整块不出。
    /// 两边都查（对手侧的被吃随从若日志不揭示，反查不到就不出）。
    pub(super) fn r12_enchant_link_related(
        &self,
        card_id: &str,
        entity_id: Option<i64>,
    ) -> Option<Option<DynamicRelatedVM>> {
        let enchant = self
            .rules
            .card_families()
            .and_then(|f| f.enchant_linked_enchant(card_id))
            .or_else(|| {
                (strip_set_prefix(card_id) == crate::card_id::HUNGERING_ANCIENT)
                    .then_some(crate::card_id::HUNGERING_ANCIENT_FEED)
            })?;
        // 候选按宿主实体算；没有实体（卡组列表 / 不带实体的入口）分不清哪一棵 / 哪一把，不猜
        let Some(host) = entity_id.filter(|id| *id > 0) else {
            return Some(None);
        };
        let Some(ids) = self.enchant_linked_cards(host, enchant) else {
            return Some(None);
        };
        // 卡库里查不到的卡号同样算反查失败：不把其余几张当完整列表
        let cards: Option<Vec<CardData>> = ids
            .iter()
            .map(|id| self.cards.get_by_alias(id).cloned())
            .collect();
        let Some(cards) = cards else {
            return Some(None);
        };
        Some((!cards.is_empty()).then(|| DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            cards: cards.iter().map(CardData::to_lite).collect(),
            ..DynamicRelatedVM::default()
        }))
    }

    /// 弃牌关联实体池（如佐拉玛特的监狱 `JAIL_887` 及其随从 `JAIL_887t2`）：
    /// - 监狱自身：收集 `LAST_AFFECTED_BY == prison_id` 的已弃卡牌；
    /// - 佐拉玛特本体：先沿 `entity_creator_id` 找到所属监狱 `prison_id`，按多重集扣除本实体已归还（创建）过的卡牌。
    pub(super) fn r12_discard_link_related(
        &self,
        card_id: &str,
        entity_id: Option<i64>,
    ) -> Option<Option<DynamicRelatedVM>> {
        let families = self.rules.card_families()?;
        let is_prison = families.is_discard_linked_prison(card_id);
        let is_obliterator = families.discard_linked_prison(card_id).is_some();
        if !is_prison && !is_obliterator {
            return None;
        }
        let Some(host) = entity_id.filter(|&id| id > 0) else {
            return Some(None);
        };
        let prison_id = if is_prison {
            host
        } else {
            match self.cs.entity_creator_id.get(&host).copied() {
                Some(pid) if pid > 0 => pid,
                _ => return Some(None),
            }
        };
        let mut remaining: Vec<String> = self
            .cs
            .discarded_entities
            .iter()
            .filter(|(_, _, affected)| *affected == Some(prison_id))
            .map(|(_, cid, _)| cid.clone())
            .collect();
        if is_obliterator {
            if let Some(created) = self.cs.created_by_entity.get(&host) {
                for returned in created {
                    if let Some(pos) = remaining.iter().position(|c| c == returned) {
                        remaining.remove(pos);
                    }
                }
            }
        }
        let cards: Vec<CardData> = remaining
            .iter()
            .filter_map(|id| self.cards.get_by_alias(id).cloned())
            .collect();
        Some((!cards.is_empty()).then(|| DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some("pop.genPoolDiscardedBy".to_owned()),
            cards: cards.iter().map(CardData::to_lite).collect(),
            ..DynamicRelatedVM::default()
        }))
    }

    /// 按宿主收集附魔并经 `TAG_SCRIPT_DATA_NUM_1` 反查实体卡号：`ench_parent == host` 且
    /// `ench_cards == enchant_card_id` 的附魔，各取 `script_data_num1` 指向的实体，再从 `grave_entity_cards`
    /// 取卡号。按附魔首次挂上的顺序、不去重。附魔进墓地、移出游戏或 `ATTACHED` 清零后从当前列表移除。
    /// `SETASIDE` 的附魔可继续保留链接，所以相关集合和 Firestone `ZONE == PLAY` 的判断仍有区别。
    /// 任一附魔缺 NUM_1 或无法反查卡号时整块返回 None，不把残缺清单当成完整清单。
    pub(in crate::tracker) fn enchant_linked_cards(
        &self,
        host_entity: i64,
        enchant_card_id: &str,
    ) -> Option<Vec<String>> {
        self.cs
            .ench_parent
            .iter()
            .filter(|(ench, parent)| {
                **parent == host_entity
                    && self
                        .cs
                        .ench_cards
                        .get(*ench)
                        .is_some_and(|id| id == enchant_card_id)
            })
            .map(|(ench, _)| {
                let target = self
                    .cs
                    .script_data_num1
                    .get(ench)
                    .copied()
                    .filter(|id| *id > 0)?;
                self.cs
                    .grave_entity_cards
                    .get(&target)
                    .filter(|id| !id.is_empty())
                    .cloned()
            })
            .collect()
    }

    /// 公开绑定优先显示标签指向的牌。锤子缺标签时可使用其同次公开施放的法术。
    /// 外层 `Option` 表示此卡由实体关联逻辑处理。
    pub(super) fn entity_link_related(
        &self,
        card_id: &str,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<Option<DynamicRelatedVM>> {
        let source = strip_set_prefix(card_id);
        let families = self.rules.card_families();
        let is_linked_dbf = source == crate::card_id::ARCHAEDAS_HAMMER
            || families.is_some_and(|f| f.is_linked_dbf_card(source));
        let card = if is_linked_dbf {
            // 1078：锤子要施放的法术 / 蛋要孵化的随从 / 学徒要施放的法术（值 = 关联牌 dbfId）
            let hammer = source == crate::card_id::ARCHAEDAS_HAMMER;
            let dbf = entity_id
                .filter(|&entity| {
                    !hammer
                        || side == MatchSide::Me
                        || self.opponent_hammer_was_equipped(entity, card_id)
                })
                .and_then(|entity| self.cs.linked_dbf.get(&entity));
            let public_spell = entity_id
                .filter(|_| hammer && dbf.is_none() && self.cs.my_player_id > 0)
                .and_then(|entity| self.cs.history.archaedas_hammer_spells.get(&entity))
                .filter(|(controller, _)| {
                    (*controller == self.cs.my_player_id) == (side == MatchSide::Me)
                })
                .and_then(|(_, id)| self.cards.get_by_alias(id))
                .filter(|card| card.card_type.as_deref() == Some("SPELL"));
            dbf.and_then(|dbf| self.cards.get_by_dbf(*dbf))
                .or(public_spell)
                .filter(|card| !hammer || card.card_type.as_deref() == Some("SPELL"))
        } else if families.is_some_and(|f| f.is_linked_entity_card(source)) {
            // 4：光环要重放的那张牌的实体 → 卡号（查不到不猜）
            entity_id
                .and_then(|entity| self.cs.linked_entity.get(&entity))
                .and_then(|target| self.linked_entity_card_id(*target))
                .and_then(|id| self.cards.get_by_alias(&id))
        } else {
            // 2655/2656（`CARDTEXT_ENTITY_0/1`）：随身行李箱（`VAC_935t`）等封存的两张实体牌。
            let pair = entity_id.and_then(|e| self.cs.entity_cardtext_entities.get(&e))?;
            let cards: Vec<hm_contract::types::CardLiteVM> = pair
                .iter()
                .flatten()
                .filter_map(|&target| self.linked_entity_card_id(target))
                .filter_map(|id| self.cards.get_by_alias(&id))
                .map(CardData::to_lite)
                .collect();
            return Some((!cards.is_empty()).then(|| DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                title_key: Some("pop.linkedCard".to_owned()),
                cards,
                ..DynamicRelatedVM::default()
            }));
        };
        Some(card.map(|card| DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some("pop.linkedCard".to_owned()),
            cards: vec![card.to_lite()],
            ..DynamicRelatedVM::default()
        }))
    }

    fn opponent_hammer_was_equipped(&self, entity: i64, card_id: &str) -> bool {
        self.cs.my_player_id > 0
            && (self.cs.effects.get(&entity).is_some_and(|effect| {
                effect.kind == EffectKind::Weapon
                    && effect.card_id == card_id
                    && effect.controller > 0
                    && effect.controller != self.cs.my_player_id
            }) || self
                .cs
                .history
                .opp_last_play
                .get(card_id)
                .is_some_and(|play| play.entity_id == entity))
    }

    /// `TAG_SCRIPT_DATA_ENT_1` 指向的实体 → 卡号：先查牌库 / 手牌的已知身份（`known_card_id_of_entity`），再查
    /// SETASIDE 里公开过身份的实体（乌索尔的光环指向的就是一张放在 SETASIDE 的法术复制）；都没有就 `None`（不猜）。
    pub(super) fn linked_entity_card_id(&self, target: i64) -> Option<String> {
        Some(self.known_card_id_of_entity(target))
            .filter(|id| !id.is_empty())
            .or_else(|| self.cs.setaside_identity.get(&target).cloned())
    }

    /// 时间之沙 `TIME_EVENT_999t` 创建进对手手里的牌：只有带 `SHATTERED=1`（4240）的才给候选，没带的不给
    /// 门槛照 Firestone 19.3.2
    /// `libs/game-state/src/lib/services/cards/sands-of-time-token.ts`：`publicCreator: true`（创建者公开），
    /// `guessInfo` 先查创建出来的牌带不带 `SHATTERED === 1`（`options.tags` 或 `card.tags`），没带直接回 `null`，
    /// 带了才按「当前职业的法术」给候选。Firestone 源码没有写这道门槛的理由，这里只照搬门槛、不替它补理由。
    /// 其它创建者不设门槛。
    pub(in crate::tracker) fn created_candidates_allowed(
        &self,
        entity_id: i64,
        creator: Option<&str>,
    ) -> bool {
        creator.is_none_or(|creator| strip_set_prefix(creator) != "TIME_EVENT_999t")
            || self.shattered_gate(entity_id)
    }

    /// 实体是否带 `SHATTERED=1`（4240）：时间之沙创建的牌出候选前先过这道门槛。
    pub(in crate::tracker) fn shattered_gate(&self, entity_id: i64) -> bool {
        self.cs.shattered.contains(&entity_id)
    }

    /// 锐目侦察兵（表 `LOOKOUT_IDS`，`EDR_950`）「（我知道它的名字！）」——侦察兵在我方手里且
    /// `USE_ALTERNATE_CARD_TEXT = 1` 时，客户端把下一张将抽到的牌的 dbfId 写在它的 `TAG_SCRIPT_DATA_NUM_6`
    /// → 单张候选「牌库顶」。给了实体就只看那一张侦察兵；没给（卡组行）看手里全部侦察兵，它们说法一致才出。
    /// 955 回 0、侦察兵离手（打出后抽牌由正常抽牌消化）就不再知道；对手侧实体隐藏、`NUM_6` 不公开 → 不出。
    pub(super) fn lookout_deck_top(
        &self,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        if side != MatchSide::Me {
            return None;
        }
        let mut top: Option<i64> = None;
        for (eid, id) in &self.cs.my_hand {
            if !self
                .rules
                .counter_table_contains(crate::tracker::rules_api::CounterTable::LookoutIds, id)
                || entity_id.is_some_and(|want| want != *eid)
            {
                continue;
            }
            if self.cs.alt_text.get(eid).copied() != Some(1) {
                continue;
            }
            let Some(dbf) = self
                .cs
                .script_data_num6
                .get(eid)
                .copied()
                .filter(|v| *v > 0)
            else {
                continue;
            };
            if top.is_some_and(|known| known != dbf) {
                // 两张侦察兵指向不同的牌：说法不一，不猜
                return None;
            }
            top = Some(dbf);
        }
        let card = self.cards.get_by_dbf(top?)?;
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some("pop.genPoolDeckTop".to_owned()),
            cards: vec![card.to_lite()],
            ..DynamicRelatedVM::default()
        })
    }

    /// Q17 第 5b 批：驯服宠物 / 迁徙的雷象 / 自由漫步「把此后的动物伙伴换成费用 +1 / +2 的随机野兽」的目标费用
    ///（`relativeCost.source = animalCompanion`）。本侧当前伙伴费用 = 基准 3 + 本局生效过的升级（`companion_upgrades`
    /// 账，每张的加价取它自己的 `relativeCost.offset`：驯服宠物 / 迁徙的雷象 +1、自由漫步 +2，不在代码里写卡号），
    /// 封顶 10；再加查询卡的 `offset`，同样封顶 10（Firestone 19.3.2 `animal-companion-buffs.ts` 的
    /// `animalCompanionCostFromBuffAmount` = `min(10, 3 + buff)`；悬停池：`services/cards/animal-companion.ts`）。
    /// 拿不准就不出：历史有缺口（重连 / 中途接入——断线期间的升级没看到，累计档位说不准）、账里有查不到加价的卡、
    /// 查询方未知。对手侧同一本账但缺省**不加查询卡的偏移**：对手的升级牌一般只在打出后才看得见、那次已经记进账里，
    /// 再加偏移会多算一档（Firestone 19.3.2 `animal-companion.ts` 同口径：我方当前费用 + 偏移、对手当前费用）；
    /// 只有查询的是**还在对手手里、身份已知**的那张（`queried_in_opp_hand`，如弹回手的雷象）才加偏移——它还没打出。
    pub(in crate::tracker) fn latest_companion_hidden_dbfs(&self, player: i64) -> Option<[i64; 3]> {
        let from_upgrade = self
            .cs
            .history
            .companion_upgrades
            .iter()
            .rev()
            .find(|u| u.controller == player)
            .and_then(|u| self.cs.hidden_script_data.get(&u.entity_id).copied())
            .filter(|arr| arr.iter().any(|&dbf| dbf > 0));
        from_upgrade.or_else(|| {
            self.cs
                .companion_hidden_entity
                .get(&player)
                .and_then(|eid| self.cs.hidden_script_data.get(eid).copied())
                .filter(|arr| arr.iter().any(|&dbf| dbf > 0))
        })
    }

    pub(in crate::tracker) fn animal_companion_target_cost(
        &self,
        side: MatchSide,
        offset: i64,
        queried_in_opp_hand: bool,
    ) -> Option<i64> {
        const BASE_COST: i64 = 3;
        const MAX_COST: i64 = 10;
        let player = self.related_player_id(side);
        if player <= 0 {
            return None;
        }
        let applied_offset = if side == MatchSide::Me || queried_in_opp_hand {
            offset
        } else {
            0
        };
        if let Some(dbfs) = self.latest_companion_hidden_dbfs(player) {
            if let Some(revealed_cost) = dbfs
                .iter()
                .filter(|&&dbf| dbf > 0)
                .find_map(|&dbf| self.cards.get_by_dbf(dbf))
                .map(|c| c.cost)
            {
                return Some(
                    revealed_cost
                        .clamp(BASE_COST, MAX_COST)
                        .saturating_add(applied_offset)
                        .min(MAX_COST),
                );
            }
        }
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let mut cost = BASE_COST;
        for upgrade in self
            .cs
            .history
            .companion_upgrades
            .iter()
            .filter(|u| u.controller == player)
        {
            let rule = self.rules.gen_pool_of(&upgrade.card_id)?;
            let relative = rule
                .relative_cost
                .as_ref()
                .filter(|r| r.source == GenPoolCostSource::AnimalCompanion)?;
            cost = cost.saturating_add(relative.offset);
        }
        Some(
            cost.min(MAX_COST)
                .saturating_add(applied_offset)
                .min(MAX_COST),
        )
    }
}
