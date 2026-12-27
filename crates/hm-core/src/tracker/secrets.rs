//! 奥秘助手：候选池推断、手动排除状态与 `SecretVM`。
//!
//! 触发 / 排除的事件处理在 [`super::constructed`]；本模块另管奥秘助手用到的
//! 实体标签（`CLASS` / `SECRET_LOCKED` / `COUNTER` / `PREPARE_REVEALED`）与无面谜团记录。
//!
//! # 候选池
//!
//! * **按每个奥秘自己的职业取池**：解析器在奥秘入 SECRET 区时转发实体的 `CLASS`
//!   （HDT `Secret.cs` 同口径）。普通来源拿不到时退回对手英雄职业；固定职业的来源（声明式
//!   生成池的 `poolClasses`）取来源职业与实体 `CLASS` 的交集，过去来源（`source: past`）只按
//!   实体 `CLASS` 过滤，二者都不退回英雄职业。多个奥秘职业不同时候选取各池的并集，一张候选
//!   「可能」= 至少一个池里有它、且那个奥秘没排除它。
//! * **池算不出来**（卡库给不出过去来源的池；英雄职业与实体 `CLASS` 都未知；固定职业来源的职业集合
//!   与实体 `CLASS` 不相交）：只有这个奥秘未解析，它只知道排除过什么、可能是任何一张；候选仍由
//!   已解析的池组成，「可能 x/y」不给（未解析不能伪装成「已解析、没有候选」的空池）。
//! * **创建者池只排除能断定的**：按当时状态定费的来源（`MIS_303` / `YOP_029` / `EDR_520` / `RLK_545` …）
//!   光看卡面判不了，判不了就不排除（三值形态匹配）。
//! * **格式**：竞技场 / 地下竞技场的卡组奥秘和普通收藏池生成的奥秘按当季系列过滤。
//!   明确指定格式、确切 ID 或过去系列的来源走各自的池。来源未归类的生成奥秘放宽到狂野。
//!   经典只取 `VANILLA`；乱斗与幻变按狂野。
//! * **无面谜团（TIME_860）**：我方打出时，对手那个奥秘就是我看到的两张里「没选的那张」；
//!   对手打出时，分给我的那张不会是对手自己的（HDT `SecretsManager` 同口径）。

use indexmap::{IndexMap, IndexSet};

use crate::cards_db::{card_class_name, CardData, CardPoolFormat};
use crate::rules::gen_pool::{
    card_matches_gen_pool_shape_known, gen_pool_card_of, GenPoolFilter, GenPoolSource,
};
use crate::rules::pools::DrawPoolFilter;
use hm_contract::types::{CardLiteVM, MatchSide, SecretCardVM, SecretVM};

use super::constructed::{TagEv, ZoneEv};
use super::session::{
    CreatorPoolAction, CreatorPoolActor, FacelessEnigmaRec, PlayedPoolEvidence, SecretHandOrigin,
};
use super::Tracker;

/// 一个未知奥秘在候选推断里的全部约束。
struct SecretSlot {
    /// 该奥秘可能来自的池（归一化 id）。
    pool: IndexSet<String>,
    /// 已排除（归一化 id）。
    elim: IndexSet<String>,
}

/// 全部未知活跃奥秘槽解析与不动点传播结果：（候选卡索引，各已知池槽位，未解析槽位的排除集）。
type ResolvedSecretSlots = (
    IndexMap<String, CardData>,
    Vec<(i64, SecretSlot)>,
    Vec<IndexSet<String>>,
);

/// 学派是公开抽牌条件；费用等可在牌库内被修改，不能拿卡库基础值硬排除。
fn drawn_school_matches(card: &CardData, filter: &DrawPoolFilter) -> bool {
    if let Some(any) = filter.any.as_ref().filter(|a| !a.is_empty()) {
        return any
            .iter()
            .any(|sub| drawn_school_matches(card, &filter.merged_with(sub)));
    }
    filter
        .spell_school
        .as_ref()
        .is_none_or(|s| card.spell_school.as_ref() == Some(s))
}

impl Tracker {
    /// Transfer the generation evidence before the hand slot is removed.
    pub(super) fn note_secret_from_hand(&mut self, ev: &ZoneEv<'_>) {
        if ev.from != "HAND"
            || ev.to != "SECRET"
            || !ev.block_ctx.entering_secret
            || !ev.card_id.is_empty()
            || ev.controller <= 0
            || ev.controller == self.cs.my_player_id
            || ev.from_controller.is_some()
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.block_ctx.in_game_reset
        {
            return;
        }
        let Some(saved) = self.secret_from_hand(ev) else {
            return;
        };
        self.cs
            .secret_creators
            .insert(ev.entity_id, saved.source.clone());
        self.cs.secret_hand_origins.insert(ev.entity_id, saved);
    }

    fn secret_from_hand(&self, ev: &ZoneEv<'_>) -> Option<SecretHandOrigin> {
        let hand = self.cs.opp_hand.get(&ev.entity_id)?;
        if let Some(pool) = self.confirmed_hand_copy_pool(hand) {
            if hand.forged_in_hand || !super::constructed::is_play_move(ev) {
                return None;
            }
            let mut saved = SecretHandOrigin::new(
                crate::card_id::DEJA_VU,
                pool.source_entity,
                ev.controller,
                Some(pool.play_seq?),
            );
            if !saved.matches_origin(ev.block_ctx.origin.as_deref()?) {
                return None;
            }
            if pool.unknown_count == 0 {
                saved.candidates = pool
                    .cards
                    .values()
                    .filter(|id| self.is_secret_card(Some(id)))
                    .cloned()
                    .collect();
            }
            return Some(saved);
        }
        if let Some((seq, pick)) = hand
            .attack_pool_play_seq
            .zip(self.confirmed_attack_pool_pick(hand))
        {
            if hand.forged_in_hand || !super::constructed::is_play_move(ev) {
                return None;
            }
            let mut saved =
                SecretHandOrigin::new(pick.creator, pick.source_entity, ev.controller, Some(seq));
            if !saved.matches_origin(ev.block_ctx.origin.as_deref()?) {
                return None;
            }
            if let Some(pool) = pick.attack.and_then(|attack| {
                self.attack_generated_pool(
                    pick.creator,
                    attack,
                    MatchSide::Opp,
                    &hand.generation_hero,
                )
            }) {
                saved.candidates = pool
                    .cards
                    .into_iter()
                    .filter(|card| self.is_secret_card(Some(&card.card_id)))
                    .map(|card| card.card_id)
                    .collect();
            }
            return Some(saved);
        }
        let source = hand
            .creator_pool_actor
            .as_ref()?
            .displayed_source_card_id
            .as_deref()
            .or(hand.creator_card_id.as_deref())?;
        let actor = self.confirmed_creator_pool_actor(hand, source)?;
        if actor.side != MatchSide::Opp || hand.forged_in_hand {
            return None;
        }
        let mut saved = SecretHandOrigin::new(
            source,
            actor
                .displayed_source
                .or_else(|| ev.block_ctx.creator_entity_id.map(|id| id.get()))?,
            ev.controller,
            actor.action.as_ref().map(|action| action.seq()),
        );
        saved.proxy = actor.dark_gift_proxy;
        if !saved.matches_origin(ev.block_ctx.origin.as_deref()?) {
            return None;
        }
        saved.candidates = self.secret_candidates_at_birth(
            source,
            self.shared_creator_filter(source, ev.entity_id),
            actor,
        );
        Some(saved)
    }

    fn secret_candidates_at_birth(
        &self,
        source: &str,
        filter: Option<&GenPoolFilter>,
        actor: &CreatorPoolActor,
    ) -> Box<[String]> {
        let Some(pool) = filter
            .and_then(|filter| self.related_filter_for_birth(source, filter, Some(actor)))
            .filter(|pool| {
                pool.unknown_count.unwrap_or_default() == 0
                    && pool
                        .branches
                        .iter()
                        .flatten()
                        .all(|branch| branch.unknown_count.unwrap_or_default() == 0)
            })
        else {
            return Box::default();
        };
        pool.cards
            .into_iter()
            .chain(
                pool.branches
                    .into_iter()
                    .flatten()
                    .flat_map(|branch| branch.cards),
            )
            .filter(|card| self.is_secret_card(Some(&card.card_id)))
            .map(|card| card.card_id)
            .collect::<IndexSet<_>>()
            .into_iter()
            .collect()
    }

    /// A battlecry or spell can create the secret directly, with no hand slot to preserve.
    pub(super) fn note_direct_secret_birth(&mut self, ev: &ZoneEv<'_>) {
        if !matches!(ev.from, "CREATED" | "SETASIDE")
            || ev.to != "SECRET"
            || !ev.block_ctx.entering_secret
            || ev.controller <= 0
            || self.cs.my_player_id <= 0
            || ev.controller == self.cs.my_player_id
            || ev.from_controller.is_some()
            || ev.synthesized_snapshot
            || ev.setup_phase
            || ev.identity_changed
            || ev.block_ctx.in_game_reset
            || !self.cs.active_secrets.contains_key(&ev.entity_id)
        {
            return;
        }
        let (Some(source), Some(entity)) = (
            ev.block_ctx.draw_source_card_id.as_deref(),
            ev.block_ctx.block_source_entity,
        ) else {
            return;
        };
        let wisdomball = source == crate::card_id::MAGIC_WISDOMBALL;
        if !wisdomball && !self.direct_collectible_spell_source(source) {
            return;
        }
        let action = if wisdomball {
            // End-of-turn weapon casts have their own source and no hand PLAY.
            None
        } else if crate::card_id::strip_set_prefix(source) == crate::card_id::PERJURY {
            let Some(seq) = ev.block_ctx.related_pool_trigger_seq else {
                return;
            };
            Some(CreatorPoolAction::Trigger(seq))
        } else if let Some((seq, replaced)) = &ev.block_ctx.orion_secret_trigger {
            Some(CreatorPoolAction::SecretTrigger {
                seq: *seq,
                replaced: replaced.clone(),
            })
        } else if let Some(seq) = ev.block_ctx.related_pool_play_seq {
            Some(CreatorPoolAction::Play(seq))
        } else {
            return;
        };
        let seq = action.as_ref().map(CreatorPoolAction::seq);
        let actor = self.direct_pool_actor(ev.controller, entity, source, action);
        let candidates =
            self.secret_candidates_at_birth(source, self.rules.gen_pool_of(source), &actor);
        let mut saved = SecretHandOrigin::new(source, entity, ev.controller, seq);
        saved.candidates = candidates;
        saved.pending_direct_actor = Some(Box::new(actor));
        let mut confirmed = false;
        if let Some(origin) = ev.block_ctx.origin.as_deref() {
            let has_creator = origin
                .creator
                .iter()
                .chain(origin.displayed_creator.iter())
                .any(|creator| creator.entity_id > 0);
            confirmed = saved.matches_origin(origin);
            if origin.identity_changed
                || origin.forged == Some(true)
                || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
            {
                return;
            }
            if has_creator && !confirmed {
                saved.creator_conflicted = true;
                saved.pending_direct_actor = None;
                self.cs.secret_creators.shift_remove(&ev.entity_id);
            }
        }
        self.cs.secret_hand_origins.insert(ev.entity_id, saved);
        if confirmed {
            self.note_secret_origin_creator(ev.entity_id, ev.controller, entity, source);
        }
    }

    pub(super) fn note_secret_origin_creator(
        &mut self,
        entity: i64,
        controller: i64,
        source: i64,
        source_id: &str,
    ) {
        let Some(saved) = self.cs.secret_hand_origins.get_mut(&entity) else {
            return;
        };
        if saved.deck_cast || saved.creator_conflicted {
            return;
        }
        if !saved.matches_creator(source, source_id)
            || (controller > 0 && controller != saved.controller)
        {
            saved.creator_conflicted = true;
            saved.pending_direct_actor = None;
            self.cs.secret_creators.shift_remove(&entity);
            // A SHOW can name a secret while it is still active. Retract just
            // this product if later public tags contradict its attribution.
            if let Some(
                PlayedPoolEvidence::Creator { revealed, .. }
                | PlayedPoolEvidence::Attacks { revealed, .. }
                | PlayedPoolEvidence::HandCopy { revealed, .. },
            ) = saved
                .action
                .and_then(|seq| self.cs.history.opp_play_pools.get_mut(&(saved.entity, seq)))
            {
                revealed.shift_remove(&entity);
            }
            return;
        }
        if controller != saved.controller {
            return;
        }
        let Some(mut actor) = saved.pending_direct_actor.take() else {
            return;
        };
        let source_id = saved.source.clone();
        actor.confirmed_by_creator = true;
        self.cs.secret_creators.insert(entity, source_id.clone());
        self.record_played_creator_pool(*actor, false);
        if let Some(known) = self.cs.opp_known_secrets.get(&entity).cloned() {
            self.note_generated_secret_reveal(entity, controller, &known, Some(&source_id));
        }
    }

    pub(super) fn forget_secret_hand_origin(&mut self, entity: i64) {
        if let Some(origin) = self.cs.secret_hand_origins.shift_remove(&entity) {
            if self.cs.secret_creators.get(&entity) == Some(&origin.source) {
                self.cs.secret_creators.shift_remove(&entity);
            }
        }
    }

    pub(super) fn note_generated_secret_reveal(
        &mut self,
        entity: i64,
        controller: i64,
        card_id: &str,
        creator: Option<&str>,
    ) {
        let Some(saved) = self.cs.secret_hand_origins.get(&entity) else {
            return;
        };
        if saved.deck_cast {
            if saved.controller == controller && self.is_secret_card(Some(card_id)) {
                if let Some(PlayedPoolEvidence::DeckCast { revealed, .. }) = saved
                    .action
                    .and_then(|seq| self.cs.history.opp_play_pools.get_mut(&(saved.entity, seq)))
                {
                    revealed.entry(entity).or_insert_with(|| card_id.to_owned());
                }
            }
            return;
        }
        if saved.creator_conflicted
            || saved.pending_direct_actor.is_some()
            || saved.controller != controller
            || creator.is_some_and(|id| {
                id != saved.source
                    && !(saved.proxy.is_some() && id == crate::card_id::DARK_GIFT_PROXY)
            })
            || !self.is_secret_card(Some(card_id))
        {
            return;
        }
        let Some(seq) = saved.action else { return };
        if saved.source == crate::card_id::DEJA_VU {
            self.note_hand_copy_result(saved.entity, seq, entity, card_id);
            return;
        }
        let revealed = match self.cs.history.opp_play_pools.get_mut(&(saved.entity, seq)) {
            Some(PlayedPoolEvidence::Creator { actor, revealed })
                if actor.displayed_source_card_id.as_deref() == Some(saved.source.as_str()) =>
            {
                revealed
            }
            Some(PlayedPoolEvidence::Attacks {
                source, revealed, ..
            }) if *source == saved.source => revealed,
            _ => return,
        };
        revealed.entry(entity).or_insert_with(|| card_id.to_owned());
    }

    /// 手动排除/恢复某个奥秘候选。
    pub fn toggle_secret(&mut self, card_id: &str) {
        let nid = self.rules.normalize_secret_id(card_id);
        if self.cs.history.secret_manual_excluded.contains(&nid) {
            self.cs.history.secret_manual_excluded.shift_remove(&nid);
        } else {
            self.cs.history.secret_manual_excluded.insert(nid);
        }
        self.fire_change();
    }

    /// 奥秘没有可用的来源池规则时采用的格式档。
    ///
    /// 竞技场局里即使是未归类来源的奥秘也使用当季竞技场池，避免混入全狂野数十张噪声奥秘。
    #[must_use]
    pub fn secret_pool_format(&self, created: bool) -> CardPoolFormat {
        if hm_contract::game_type::is_arena_type(self.cs.meta.game_type.as_deref()) {
            return CardPoolFormat::Arena;
        }
        self.card_pool_format(created)
    }

    /// 本局的默认卡池格式档。已知的收藏牌生成来源再由 `collectible_gen_format` 选择实际格式。
    ///
    /// | 局面 | `generated = false`（卡组里带来的） | `generated = true`（本局生成 / 发现的） |
    /// | --- | --- | --- |
    /// | 竞技场 / 地下竞技场 | 本赛季竞技场池 | 狂野（来源规则未确定） |
    /// | 乱斗 | 狂野 | 狂野 |
    /// | `FT_STANDARD` | 标准 | 标准 |
    /// | `FT_CLASSIC` | 只取 `VANILLA` | 只取 `VANILLA` |
    /// | 其余（狂野；幻变 `FT_TWIST` 已退役） | 狂野 | 狂野 |
    #[must_use]
    pub(crate) fn card_pool_format(&self, generated: bool) -> CardPoolFormat {
        use hm_contract::game_type::FormatType;
        let gt = self.cs.meta.game_type.as_deref();
        if hm_contract::game_type::is_arena_type(gt) {
            return if generated {
                CardPoolFormat::Wild
            } else {
                CardPoolFormat::Arena
            };
        }
        if hm_contract::game_type::GameType::TavernBrawl.is(gt) {
            return CardPoolFormat::Wild;
        }
        match FormatType::of(self.cs.meta.format_type.as_deref()) {
            Some(FormatType::Standard) => CardPoolFormat::Standard,
            Some(FormatType::Classic) => CardPoolFormat::Classic,
            // 狂野；幻变（FT_TWIST）已退役，按狂野处理
            Some(FormatType::Wild | FormatType::Twist) | None => CardPoolFormat::Wild,
        }
    }

    /// 无面谜团对某个对手奥秘的约束：`(只能是这些, 不会是这些)`（均为原始 id）。
    fn faceless_pin(&self, entity_id: i64) -> Option<(Vec<String>, Vec<String>)> {
        let rec = self
            .cs
            .history
            .faceless_enigma
            .values()
            .find(|r| r.opp_secrets.contains(&entity_id))?;
        if !rec.offer.is_empty() {
            let mut allowed = rec.offer.clone();
            if let Some(mine) = &rec.mine {
                let mine_nid = self.rules.normalize_secret_id(mine);
                if let Some(at) = allowed
                    .iter()
                    .position(|id| self.rules.normalize_secret_id(id) == mine_nid)
                {
                    allowed.remove(at);
                }
            }
            return Some((allowed, Vec::new()));
        }
        rec.mine.clone().map(|m| (Vec::new(), vec![m]))
    }

    /// 一个未知奥秘的候选池与排除集（按职业 / 来源取池、按格式档收窄，再叠无面谜团的约束）。
    ///
    /// 池算不出来时为 `None`（该格未解析）：卡库给不出过去来源的池；英雄职业与实体 `CLASS` 都未知；
    /// 固定职业来源的职业集合与实体 `CLASS` 不相交。空池会被当成「已解析、没有候选」，不能用它顶替。
    fn secret_slot(
        &self,
        entity_id: i64,
        elim: &IndexSet<String>,
        hero_class: Option<&str>,
        known_ids: &[String],
        cards_out: &mut IndexMap<String, CardData>,
    ) -> Option<SecretSlot> {
        let creator = self.cs.secret_creators.get(&entity_id).map(String::as_str);
        let entity_class = self.cs.secret_classes.get(&entity_id).map(String::as_str);
        // 创建者的声明式生成池（收藏来源）；对局内复制 / 复活池会受当时状态影响，不能用当前状态倒推。
        let creator_pool = creator
            .and_then(|id| self.rules.gen_pool_of(id))
            .filter(|f| matches!(f.source, None | Some(GenPoolSource::Collectible)));
        let explicit_ids = creator
            .and_then(|id| self.rules.fixed_creator_secrets(id))
            .or_else(|| {
                creator_pool
                    .and_then(|f| f.ids.as_deref())
                    .filter(|ids| !ids.is_empty())
            });
        let pin = self.faceless_pin(entity_id);
        let origin = self.cs.secret_hand_origins.get(&entity_id);
        let frozen_ids = origin
            .filter(|saved| {
                !saved.creator_conflicted
                    && saved.pending_direct_actor.is_none()
                    && creator == Some(saved.source.as_str())
                    && !saved.candidates.is_empty()
            })
            .map(|saved| saved.candidates.as_ref());
        let candidate_pool = if let Some(ids) = frozen_ids {
            self.secret_cards_from_ids(ids, entity_class)
        } else if origin
            .is_some_and(|saved| saved.creator_conflicted || saved.pending_direct_actor.is_some())
        {
            None
        } else {
            self.secret_base_pool(
                creator,
                creator_pool,
                explicit_ids,
                entity_class,
                hero_class,
            )
        };
        let mut pool_cards = match candidate_pool {
            Some(cards) => cards,
            // 我方无面谜团钉住了「只能是这几张」：候选就是它们，不需要职业池
            None if pin.as_ref().is_some_and(|(allowed, _)| !allowed.is_empty()) => Vec::new(),
            None => return None,
        };
        let mut elim = elim.clone();
        elim.extend(known_ids.iter().cloned());
        if let Some(PlayedPoolEvidence::Creator { actor, .. }) = self
            .cs
            .secret_hand_origins
            .get(&entity_id)
            .and_then(|saved| {
                self.cs
                    .history
                    .opp_play_pools
                    .get(&(saved.entity, saved.action?))
            })
        {
            if let Some(CreatorPoolAction::SecretTrigger { replaced, .. }) = &actor.action {
                elim.insert(self.rules.normalize_secret_id(replaced));
            }
        }
        if let Some((allowed, excluded)) = pin {
            for id in &excluded {
                elim.insert(self.rules.normalize_secret_id(id));
            }
            if !allowed.is_empty() {
                // 我看到的那张可能不在该职业 / 格式池里（「随机奥秘」的池未证）：补进候选
                for id in &allowed {
                    let nid = self.rules.normalize_secret_id(id);
                    let present = pool_cards
                        .iter()
                        .any(|c| self.rules.normalize_secret_id(&c.id) == nid);
                    if !present {
                        if let Some(c) = self.cards.get_by_alias(id) {
                            pool_cards.push(c.clone());
                        }
                    }
                }
                let allow: IndexSet<String> = allowed
                    .iter()
                    .map(|id| self.rules.normalize_secret_id(id))
                    .collect();
                for c in &pool_cards {
                    let nid = self.rules.normalize_secret_id(&c.id);
                    if !allow.contains(&nid) {
                        elim.insert(nid);
                    }
                }
            }
        }
        let pool_ids: Vec<String> = pool_cards.iter().map(|c| c.id.clone()).collect();
        if let Some(creator) = creator.filter(|_| frozen_ids.is_none()) {
            // 列出的确切 id 以生成池为准（Tavish 的 RELATED 只有 7 张），不再按 RELATED 收窄。
            if explicit_ids.is_none() {
                let related = self
                    .cards
                    .related_groups_in(creator, self.related_parent_scope());
                let allowed = self.rules.secret_ids_from_related_cards(&related.tokens);
                for id in self
                    .rules
                    .secret_source_eliminations(&pool_ids, allowed.as_deref())
                {
                    elim.insert(id);
                }
            }
            // 没有固定 RELATED tokens 的随机生成器，也可由声明式生成池约束学派/形态。
            // 只排除光看卡面就能断定不在池里的；按当时状态定费 / 相对费用的来源判不了（`None`），
            // 判不了就不排除——否则该职业的奥秘会被整列划掉。
            if let Some(filter) = creator_pool {
                for c in &pool_cards {
                    if card_matches_gen_pool_shape_known(&gen_pool_card_of(c), filter)
                        == Some(false)
                    {
                        elim.insert(self.rules.normalize_secret_id(&c.id));
                    }
                }
            }
        }
        // 抽牌器约束与创建者池取交集，包含生成后洗入再抽到的奥秘。
        // HDT: https://github.com/HearthSim/Hearthstone-Deck-Tracker/commit/98de5ceaab1f57ac181d0f1e8dbe6810909965bf
        if let Some(filter) = self
            .cs
            .history
            .entity_drawers
            .get(&entity_id)
            .and_then(|id| self.rules.draw_pool_of(id))
        {
            for c in &pool_cards {
                if !drawn_school_matches(c, filter) {
                    elim.insert(self.rules.normalize_secret_id(&c.id));
                }
            }
        }
        let mut pool = IndexSet::new();
        for c in pool_cards {
            pool.insert(self.rules.normalize_secret_id(&c.id));
            cards_out.entry(c.id.clone()).or_insert(c);
        }
        Some(SecretSlot { pool, elim })
    }

    /// 一个未知奥秘的基础候选池：过去来源池 > 创建者列出的确切 id > 固定职业来源 > 实体 `CLASS` / 英雄职业。
    ///
    /// 算不出来为 `None`：卡库给不出过去来源的池；创建者列出的确切 id 在卡库里一张都查不到；
    /// 固定职业来源的职业集合与实体 `CLASS` 不相交；任意职业来源（`anyClass`，如镜像实体）而实体没有 `CLASS`
    /// ——退回英雄职业等于猜；英雄职业与实体 `CLASS` 都未知（不猜池，也不用空池顶替）。
    fn secret_base_pool(
        &self,
        creator: Option<&str>,
        creator_pool: Option<&GenPoolFilter>,
        explicit_ids: Option<&[String]>,
        entity_class: Option<&str>,
        hero_class: Option<&str>,
    ) -> Option<Vec<CardData>> {
        if let Some(filter) = self.past_secret_filter(creator) {
            return self.past_secret_pool(filter, entity_class);
        }
        if let Some(ids) = explicit_ids {
            // 来源列出了确切的奥秘（如 Beaststalker Tavish 的 9 张强化奥秘，都不可收藏）：候选就是这几张。
            // 按职业取可收藏奥秘的话，会被形态过滤全部排除。一张都查不到（卡库太旧）就是判不了，不当「已解析 0 张」。
            return self.secret_cards_from_ids(ids, entity_class);
        }
        let format = if let Some(filter) = creator_pool.filter(|f| {
            f.format.is_some() || (f.any.is_none() && f.all.is_none() && f.branches.is_none())
        }) {
            self.collectible_gen_format(filter)?
        } else {
            let format = self.secret_pool_format(creator.is_some());
            if format == CardPoolFormat::Arena && !self.has_arena_generation_sets() {
                return None;
            }
            format
        };
        // 任意职业的来源（`anyClass: true`，如镜像实体）能出任何职业的奥秘：实体没带 CLASS 时退回英雄职业就是猜
        if creator_pool.is_some_and(|f| f.any_class == Some(true)) && entity_class.is_none() {
            return None;
        }
        if let Some(classes) = creator_pool
            .and_then(|f| f.pool_classes.as_deref())
            .filter(|classes| !classes.is_empty())
        {
            // 固定职业来源（如孤注一掷）不取施法者英雄职业。
            // 实体 CLASS 是更具体的观测；已知时与来源职业取交集，交集为空就是规则表与实体对不上：判不了。
            let classes: Vec<&str> = classes
                .iter()
                .map(String::as_str)
                .filter(|class| entity_class.is_none_or(|known| known == *class))
                .collect();
            return (!classes.is_empty()).then(|| {
                classes
                    .iter()
                    .flat_map(|class| self.cards.secrets_of_class(class, format))
                    .collect()
            });
        }
        // 英雄职业与实体 CLASS 都未知：不猜池
        let klass = entity_class.or(hero_class)?;
        Some(self.cards.secrets_of_class(klass, format))
    }

    fn secret_cards_from_ids(
        &self,
        ids: &[String],
        entity_class: Option<&str>,
    ) -> Option<Vec<CardData>> {
        let cards: Vec<_> = ids
            .iter()
            .filter(|id| self.is_secret_card(Some(id)))
            .filter_map(|id| self.cards.get_by_alias(id))
            .filter(|card| {
                entity_class.is_none_or(|class| {
                    card.card_class.as_deref() == Some(class)
                        || card
                            .classes
                            .as_ref()
                            .is_some_and(|classes| classes.iter().any(|name| name == class))
                })
            })
            .cloned()
            .collect();
        (!cards.is_empty()).then_some(cards)
    }

    /// 过去来源的生成池：CREATOR 指向来源卡本身，或指向它挂在奥秘上的附魔
    /// （`secrets.json` 的 `pastSecretEnchantments`）。
    fn past_secret_filter(
        &self,
        creator: Option<&str>,
    ) -> Option<&crate::rules::gen_pool::GenPoolFilter> {
        let creator = creator?;
        let creator = self.rules.past_secret_source(creator).unwrap_or(creator);
        let filter = self.rules.gen_pool_of(creator)?;
        (filter.source == Some(GenPoolSource::Past)).then_some(filter)
    }

    /// 过去来源能在标准对局留下狂野奥秘；使用实体 CLASS，不用英雄职业限制跨职业生成。
    fn past_secret_pool(
        &self,
        filter: &crate::rules::gen_pool::GenPoolFilter,
        klass: Option<&str>,
    ) -> Option<Vec<CardData>> {
        let mut filter = filter.without_source();
        // 发现的职业是生成时的职业；此处只有奥秘的公开 CLASS，不能用后来换过的英雄猜。
        filter.any_class = Some(true);
        let mut pool = self.cards.past_pool(&filter, None)?;
        pool.retain(|c| {
            c.has_mechanic("SECRET")
                && klass.is_none_or(|klass| {
                    c.card_class.as_deref() == Some(klass)
                        || c.classes
                            .as_ref()
                            .is_some_and(|cs| cs.iter().any(|k| k == klass))
                })
        });
        Some(pool)
    }

    /// 收集全部未知活跃奥秘槽并执行多奥秘唯一性不动点传播：
    /// 炉石同局对手场上不允许存在两张同名奥秘；若某个槽位的剩余合法候选已收窄为唯一 1 张，
    /// 则将其从其余槽位及未解析槽位中划掉（前提是不把目标槽位清零），循环至不动点。
    fn resolve_secret_slots(&self) -> ResolvedSecretSlots {
        let hero_class = self.class_of_player(self.resolve_opp_pid(None));
        // 身份已知的在场奥秘：同名奥秘不可同时在场，其余未知奥秘都排除它们
        let known_ids: Vec<String> = self
            .cs
            .opp_known_secrets
            .iter()
            .filter(|(eid, _)| self.cs.active_secrets.contains_key(*eid))
            .map(|(_, card_id)| self.rules.normalize_secret_id(card_id))
            .collect();
        let mut cards: IndexMap<String, CardData> = IndexMap::new();
        let mut slots: Vec<(i64, SecretSlot)> = Vec::new();
        // 池算不出来的奥秘只知道排除过什么，可能是任何一张
        let mut unresolved: Vec<IndexSet<String>> = Vec::new();
        for (eid, elim) in self
            .cs
            .active_secrets
            .iter()
            .filter(|(eid, _)| !self.cs.opp_known_secrets.contains_key(*eid))
        {
            match self.secret_slot(*eid, elim, hero_class.as_deref(), &known_ids, &mut cards) {
                Some(slot) => slots.push((*eid, slot)),
                None => unresolved.push(elim.iter().chain(&known_ids).cloned().collect()),
            }
        }
        // 不动点传播（参考 Firestone secret-uniqueness.ts）：
        // 某个槽位只剩 1 张未排除候选时，从其它槽位排除同名奥秘（若对方槽位还有其它合法候选）。
        let manual = &self.cs.history.secret_manual_excluded;
        let max_passes = slots.len().saturating_add(1);
        for _ in 0..max_passes {
            let locked: Vec<(usize, String)> = slots
                .iter()
                .enumerate()
                .filter_map(|(idx, (_, slot))| {
                    let mut iter = slot
                        .pool
                        .iter()
                        .filter(|id| !slot.elim.contains(*id) && !manual.contains(*id));
                    let only = iter.next()?;
                    if iter.next().is_none() {
                        Some((idx, only.clone()))
                    } else {
                        None
                    }
                })
                .collect();
            if locked.is_empty() {
                break;
            }
            let mut changed = false;
            for (src_idx, locked_id) in locked {
                for (dst_idx, (_, slot)) in slots.iter_mut().enumerate() {
                    if dst_idx == src_idx
                        || !slot.pool.contains(&locked_id)
                        || slot.elim.contains(&locked_id)
                    {
                        continue;
                    }
                    let has_other_valid = slot.pool.iter().any(|id| {
                        id != &locked_id && !slot.elim.contains(id) && !manual.contains(id)
                    });
                    if has_other_valid {
                        slot.elim.insert(locked_id.clone());
                        changed = true;
                    }
                }
                for elim in &mut unresolved {
                    if elim.insert(locked_id.clone()) {
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        (cards, slots, unresolved)
    }

    /// 奥秘助手的 VM（键名是 `secrets`，故方法名取复数）。
    #[must_use]
    pub fn secrets_vm(&self) -> Option<SecretVM> {
        if self.cs.active_secrets.is_empty() {
            return None;
        }
        let (cards, slots, unresolved) = self.resolve_secret_slots();
        // 全部活跃奥秘身份已知时无候选可猜
        let mut candidates: Vec<SecretCardVM> = if slots.is_empty() {
            Vec::new()
        } else {
            cards
                .values()
                .map(|c| {
                    let nid = self.rules.normalize_secret_id(&c.id);
                    let possible_somewhere = slots
                        .iter()
                        .any(|(_, s)| s.pool.contains(&nid) && !s.elim.contains(&nid))
                        || unresolved.iter().any(|elim| !elim.contains(&nid));
                    let manual = self.cs.history.secret_manual_excluded.contains(&nid);
                    let info = self.rules.secret_trigger_info(&nid);
                    SecretCardVM {
                        card_id: c.id.clone(),
                        name: c.name.clone(),
                        cost: c.cost,
                        possible: !manual && possible_somewhere,
                        triggers: (!info.triggers.is_empty()).then(|| {
                            info.triggers
                                .iter()
                                .map(|t| t.as_str().to_string())
                                .collect()
                        }),
                        manual_only: info.manual_only.then_some(true),
                        conditional: info.conditional.then_some(true),
                        manual: manual.then_some(true),
                    }
                })
                .collect()
        };
        let known: Vec<CardLiteVM> = self
            .cs
            .opp_known_secrets
            .values()
            .map(|card_id| {
                let card = self
                    .cards
                    .get(card_id)
                    .or_else(|| self.cards.get_by_alias(card_id));
                CardLiteVM {
                    card_id: card_id.clone(),
                    name: card.map_or_else(|| card_id.clone(), |c| c.name.clone()),
                    cost: card.map_or(0, |c| c.cost),
                    ..CardLiteVM::default()
                }
            })
            .collect();
        // 仍可能的在前、已排除沉底（稳定排序，渲染层再排一遍不换序），并给出「可能 x/y」的 x
        crate::game_view::sort_secret_candidates(&mut candidates);
        Some(SecretVM {
            count: self.cs.active_secrets.len() as i64,
            possible_count: unresolved
                .is_empty()
                .then(|| crate::game_view::secret_possible_count(&candidates)),
            candidates,
            known: (!known.is_empty()).then_some(known),
        })
    }

    /// 组装奥秘候选与已确认奥秘的职业色带、多奥秘命中槽位数及最窄候选池张数；
    /// 当悬停聚焦到单颗敌方活跃奥秘球时仅按该槽位计算命中数与最窄池宽，
    /// 避免其它奥秘槽的多槽计数 `×2`/`×3` 泄漏到单球聚焦视图。
    #[must_use]
    pub fn secret_cand_meta_focused(
        &self,
        focused_eid: Option<i64>,
    ) -> Vec<hm_contract::opp_panel::SecretCandMetaVM> {
        use hm_contract::opp_panel::SecretCandMetaVM;
        if self.cs.active_secrets.is_empty() {
            return Vec::new();
        }
        let focused = focused_eid.filter(|eid| self.cs.active_secrets.contains_key(eid));
        if let Some(eid) = focused {
            if let Some(card_id) = self.cs.opp_known_secrets.get(&eid) {
                let card = self
                    .cards
                    .get(card_id)
                    .or_else(|| self.cards.get_by_alias(card_id));
                return vec![SecretCandMetaVM {
                    card_id: card_id.clone(),
                    card_class: card.and_then(|c| c.card_class.clone()),
                    slot_hits: 1,
                    narrowest_pool: 1,
                }];
            }
        }
        let (cards, slots, unresolved) = self.resolve_secret_slots();
        if let Some(eid) = focused {
            if let Some((_, slot)) = slots.iter().find(|(slot_eid, _)| *slot_eid == eid) {
                let live_len = slot
                    .pool
                    .iter()
                    .filter(|id| {
                        !slot.elim.contains(*id)
                            && !self.cs.history.secret_manual_excluded.contains(*id)
                    })
                    .count() as i64;
                return cards
                    .values()
                    .filter(|c| slot.pool.contains(&self.rules.normalize_secret_id(&c.id)))
                    .map(|c| {
                        let nid = self.rules.normalize_secret_id(&c.id);
                        let manual = self.cs.history.secret_manual_excluded.contains(&nid);
                        let alive = !manual && !slot.elim.contains(&nid);
                        SecretCandMetaVM {
                            card_id: c.id.clone(),
                            card_class: c.card_class.clone(),
                            slot_hits: i64::from(alive),
                            narrowest_pool: if alive { live_len.max(1) } else { 999 },
                        }
                    })
                    .collect();
            }
        }
        let slot_live_sizes: Vec<i64> = slots
            .iter()
            .map(|(_, s)| {
                s.pool
                    .iter()
                    .filter(|id| {
                        !s.elim.contains(*id)
                            && !self.cs.history.secret_manual_excluded.contains(*id)
                    })
                    .count() as i64
            })
            .collect();
        let mut out = Vec::with_capacity(cards.len() + self.cs.opp_known_secrets.len());
        for card_id in self.cs.opp_known_secrets.values() {
            let card = self
                .cards
                .get(card_id)
                .or_else(|| self.cards.get_by_alias(card_id));
            out.push(SecretCandMetaVM {
                card_id: card_id.clone(),
                card_class: card.and_then(|c| c.card_class.clone()),
                slot_hits: 1,
                narrowest_pool: 1,
            });
        }
        for c in cards.values() {
            let nid = self.rules.normalize_secret_id(&c.id);
            let manual = self.cs.history.secret_manual_excluded.contains(&nid);
            let mut hits = 0_i64;
            let mut narrowest = i64::MAX;
            if !manual {
                for ((_, slot), &live_len) in slots.iter().zip(&slot_live_sizes) {
                    if slot.pool.contains(&nid) && !slot.elim.contains(&nid) {
                        hits += 1;
                        narrowest = narrowest.min(live_len.max(1));
                    }
                }
                for elim in &unresolved {
                    if !elim.contains(&nid) {
                        hits += 1;
                    }
                }
            }
            if narrowest == i64::MAX {
                narrowest = 999;
            }
            out.push(SecretCandMetaVM {
                card_id: c.id.clone(),
                card_class: c.card_class.clone(),
                slot_hits: hits,
                narrowest_pool: narrowest,
            });
        }
        out
    }

    /// 按当前局内悬停的敌方奥秘实体过滤候选池：
    /// 未悬停或实体不在当前活跃奥秘列表时返回完整合并视图；命中第 `idx` 颗活跃奥秘球时仅投影该球的候选或已知牌。
    #[must_use]
    pub fn secrets_vm_focused(
        &self,
        focused_eid: Option<i64>,
    ) -> (Option<SecretVM>, Option<(usize, usize)>) {
        let Some(eid) = focused_eid else {
            return (self.secrets_vm(), None);
        };
        let Some((pos, _)) = self
            .cs
            .active_secrets
            .iter()
            .enumerate()
            .find(|(_, (active_eid, _))| **active_eid == eid)
        else {
            return (self.secrets_vm(), None);
        };
        let total_active = self.cs.active_secrets.len();
        let slot_meta = Some((pos + 1, total_active));
        if let Some(card_id) = self.cs.opp_known_secrets.get(&eid) {
            let card = self
                .cards
                .get(card_id)
                .or_else(|| self.cards.get_by_alias(card_id));
            return (
                Some(SecretVM {
                    count: total_active as i64,
                    possible_count: None,
                    candidates: Vec::new(),
                    known: Some(vec![CardLiteVM {
                        card_id: card_id.clone(),
                        name: card.map_or_else(|| card_id.clone(), |c| c.name.clone()),
                        cost: card.map_or(0, |c| c.cost),
                        ..CardLiteVM::default()
                    }]),
                }),
                slot_meta,
            );
        }
        let (cards, slots, _) = self.resolve_secret_slots();
        let Some((_, slot)) = slots.into_iter().find(|(slot_eid, _)| *slot_eid == eid) else {
            return (self.secrets_vm(), slot_meta);
        };
        let mut candidates: Vec<SecretCardVM> = cards
            .values()
            .filter(|c| slot.pool.contains(&self.rules.normalize_secret_id(&c.id)))
            .map(|c| {
                let nid = self.rules.normalize_secret_id(&c.id);
                let possible = !slot.elim.contains(&nid);
                let manual = self.cs.history.secret_manual_excluded.contains(&nid);
                let info = self.rules.secret_trigger_info(&nid);
                SecretCardVM {
                    card_id: c.id.clone(),
                    name: c.name.clone(),
                    cost: c.cost,
                    possible: !manual && possible,
                    triggers: (!info.triggers.is_empty()).then(|| {
                        info.triggers
                            .iter()
                            .map(|t| t.as_str().to_string())
                            .collect()
                    }),
                    manual_only: info.manual_only.then_some(true),
                    conditional: info.conditional.then_some(true),
                    manual: manual.then_some(true),
                }
            })
            .collect();
        crate::game_view::sort_secret_candidates(&mut candidates);
        (
            Some(SecretVM {
                count: total_active as i64,
                possible_count: Some(crate::game_view::secret_possible_count(&candidates)),
                candidates,
                known: None,
            }),
            slot_meta,
        )
    }

    /* ═══════════ 解析器转发的实体标签 ═══════════ */

    /// `CLASS` / `SECRET_LOCKED` / `COUNTER` / `PREPARE(_REVEALED)`；认领了返回 `true`。
    pub(crate) fn on_secret_entity_tag(&mut self, ev: &TagEv<'_>) -> bool {
        match ev.tag {
            "CLASS" => {
                if let Some(name) = card_class_name(ev.value) {
                    self.cs.secret_classes.insert(ev.entity_id, name.to_owned());
                }
            }
            "SECRET_LOCKED" => {
                if ev.value > 0 {
                    self.cs.secret_locked.insert(ev.entity_id);
                } else {
                    self.cs.secret_locked.shift_remove(&ev.entity_id);
                }
            }
            "COUNTER" => {
                // The raw PLAY observation settles spell accounting once at
                // BLOCK_END. This set also serves BG spells (real BG logs can
                // omit the outer PLAY's BLOCK_END) and non-spell plays;
                // repeated tags must not themselves increment aggregate counts.
                if ev.value > 0 {
                    self.cs.countered.insert(ev.entity_id);
                } else {
                    self.cs.countered.shift_remove(&ev.entity_id);
                }
            }
            "PREPARE_REVEALED" => {
                // 游戏分开上报投入的法力和关键词额外减的 1，末尾的 0 是信号复位。
                if ev.value > 0
                    && ev.controller > 0
                    && ev.controller != self.cs.my_player_id
                    && self.cs.opp_hand.contains_key(&ev.entity_id)
                {
                    let amount = self
                        .cs
                        .history
                        .opp_prepared
                        .entry(ev.entity_id)
                        .or_default();
                    *amount = amount.saturating_add(ev.value);
                }
            }
            "PREPARE" => {}
            _ => return false,
        }
        true
    }

    /// 非施法记账路径的打出是否被反制；法术由逐 PLAY 观测结算，
    /// 不能假设 COUNTER 总在首次 Zone 消费前到达。
    pub(crate) fn note_countered_play(
        &mut self,
        entity_id: i64,
        card_id: &str,
        mine: bool,
    ) -> bool {
        if !self.cs.countered.contains(&entity_id) {
            return false;
        }
        let map = if mine {
            &mut self.cs.history.countered_played.mine
        } else {
            &mut self.cs.history.countered_played.opp
        };
        *map.entry(card_id.to_owned()).or_insert(0) += 1;
        true
    }

    /// 奥秘锁定期间不落排除（HDT `Secret.Exclude` 遇 `SECRET_LOCKED` 跳过）。
    #[must_use]
    pub(crate) fn secret_is_locked(&self, entity_id: i64) -> bool {
        self.cs.secret_locked.contains(&entity_id)
    }

    /// 发现事件：我方无面谜团给出的两张。
    pub(crate) fn note_faceless_offer(
        &mut self,
        player_id: Option<i64>,
        source_card_id: Option<&str>,
        card_ids: Vec<String>,
    ) {
        if player_id != Some(self.cs.my_player_id)
            || !self.rules.is_faceless_enigma(source_card_id, None)
            || card_ids.is_empty()
        {
            return;
        }
        let turn = self.cs.game.turn;
        let rec = self.cs.history.faceless_enigma.entry(turn).or_default();
        rec.offer = card_ids;
    }

    /// 创建者是无面谜团（`secrets.json` 的 `facelessEnigma`）：先按 CREATOR 的卡牌 id，
    /// 日志只给 `CREATOR_DBID` 时按 dbfId。
    fn is_faceless_creator(&self, ev: &ZoneEv<'_>) -> bool {
        self.rules
            .is_faceless_enigma(ev.creator_card_id, ev.creator_dbf_id)
    }

    /// 区移动收尾（pipeline 之后）：奥秘职业 / 锁定的清理、无面谜团记录、预备标记清理。
    pub(crate) fn note_secret_zone(&mut self, ev: &ZoneEv<'_>) {
        if ev.from == "SECRET" && ev.to != "SECRET" {
            self.cs.secret_classes.shift_remove(&ev.entity_id);
            self.cs.secret_locked.shift_remove(&ev.entity_id);
        }
        if ev.from == "HAND" && ev.to != "HAND" {
            self.cs.history.opp_prepared.shift_remove(&ev.entity_id);
        }
        if ev.to == "SECRET" && ev.from != "SECRET" && self.is_faceless_creator(ev) {
            let turn = self.cs.game.turn;
            let mine = ev.controller == self.cs.my_player_id;
            let rec: &mut FacelessEnigmaRec =
                self.cs.history.faceless_enigma.entry(turn).or_default();
            if mine {
                if !ev.card_id.is_empty() {
                    rec.mine = Some(ev.card_id.to_owned());
                }
            } else if !rec.opp_secrets.contains(&ev.entity_id) {
                rec.opp_secrets.push(ev.entity_id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use indexmap::IndexSet;

    use crate::cards_db::CardData;
    use crate::test_support::scenario::{card, ready};
    use crate::test_support::{MapCardsDb, SecretPoolRule};
    use crate::tracker::Tracker;

    fn secret(id: &str, dbf_id: i64, class: &str) -> CardData {
        CardData {
            mechanics: Some(vec!["SECRET".into()]),
            card_class: Some(class.into()),
            set: Some("CORE".into()),
            ..card(id, dbf_id, "SPELL")
        }
    }

    #[test]
    fn conflicting_creator_retracts_only_its_active_secret_from_the_play() {
        use super::{CreatorPoolAction, PlayedPoolEvidence, SecretHandOrigin};
        use std::num::NonZeroI64;

        let db =
            MapCardsDb::from_cards([secret("JAIL_315", 1, "MAGE"), secret("END_024", 2, "MAGE")]);
        let mut t = ready(Tracker::new(Box::new(db)));
        let seq = NonZeroI64::new(7).unwrap();
        let actor = t.direct_pool_actor(2, 29, "JAIL_321", Some(CreatorPoolAction::Play(seq)));
        t.record_played_creator_pool(actor, false);
        for (entity, id) in [(317, "JAIL_315"), (318, "END_024")] {
            t.cs.secret_hand_origins.insert(
                entity,
                SecretHandOrigin {
                    source: "JAIL_321".into(),
                    entity: 29,
                    controller: 2,
                    proxy: None,
                    action: Some(seq),
                    candidates: Box::default(),
                    creator_conflicted: false,
                    deck_cast: false,
                    pending_direct_actor: None,
                },
            );
            t.note_generated_secret_reveal(entity, 2, id, Some("JAIL_321"));
        }
        t.note_secret_origin_creator(317, 2, 137, "JAIL_321");
        t.note_generated_secret_reveal(317, 2, "JAIL_315", Some("JAIL_321"));
        let PlayedPoolEvidence::Creator { revealed, .. } = &t.cs.history.opp_play_pools[&(29, seq)]
        else {
            panic!("expected the original play");
        };
        assert_eq!(revealed.len(), 1);
        assert_eq!(revealed.get(&318).map(String::as_str), Some("END_024"));
    }

    #[test]
    fn unresolved_past_pool_keeps_the_other_secret_candidates() {
        let rules = crate::rules::RuleSet::load(
            &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"),
        );
        let db = MapCardsDb {
            secrets_by_mechanic: SecretPoolRule::ByClassAndFormat {
                standard_sets: vec!["CORE".into()],
                arena_sets: vec!["CORE".into()],
            },
            ..MapCardsDb::from_cards([
                secret("EX1_287", 1, "MAGE"),
                secret("EX1_289", 2, "MAGE"),
                secret("EX1_610", 3, "HUNTER"),
            ])
        };
        let mut t = ready(Tracker::new(Box::new(db)).with_rules(Box::new(rules)));
        let ice_barrier = IndexSet::from(["EX1_289".to_string()]);
        t.cs.active_secrets.insert(50, ice_barrier.clone());
        t.cs.secret_creators.insert(50, "WON_040".into());
        t.cs.active_secrets.insert(51, ice_barrier);
        t.cs.secret_classes.insert(51, "MAGE".into());
        let vm = t.secrets_vm().expect("有在场奥秘");
        let candidates: Vec<_> = vm
            .candidates
            .iter()
            .map(|c| (c.card_id.as_str(), c.possible))
            .collect();
        assert_eq!(candidates, [("EX1_287", true), ("EX1_289", false)]);
        assert_eq!(vm.possible_count, None);
    }

    /// 来源生成池列了确切 id（Beaststalker Tavish 的 9 张强化奥秘，`card-support-questions.md` 本轮已自行确定）：
    /// 候选就是这几张，可收藏的猎人奥秘不进候选。
    #[test]
    fn explicit_creator_ids_are_the_secret_pool() {
        let rules = crate::rules::RuleSet::load(
            &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"),
        );
        let improved = [
            "AV_113t1",
            "AV_113t2",
            "AV_113t3",
            "AV_113t7",
            "AV_113t8",
            "AV_113t9",
            "MAW_010t",
            "NX2_013t2",
            "TSC_929t",
        ];
        let mut cards: Vec<CardData> = improved
            .iter()
            .zip(100..)
            .map(|(id, dbf)| CardData {
                set: Some("ALTERAC_VALLEY".into()),
                ..secret(id, dbf, "HUNTER")
            })
            .collect();
        cards.push(secret("EX1_610", 3, "HUNTER"));
        let db = MapCardsDb {
            secrets_by_mechanic: SecretPoolRule::ByClassAndFormat {
                standard_sets: vec!["CORE".into()],
                arena_sets: vec!["CORE".into()],
            },
            ..MapCardsDb::from_cards(cards)
        };
        let mut t = ready(Tracker::new(Box::new(db)).with_rules(Box::new(rules)));
        t.cs.active_secrets.insert(60, IndexSet::new());
        t.cs.secret_creators.insert(60, "AV_113".into());
        t.cs.secret_classes.insert(60, "HUNTER".into());
        let vm = t.secrets_vm().expect("有在场奥秘");
        let mut possible: Vec<&str> = vm
            .candidates
            .iter()
            .filter(|c| c.possible)
            .map(|c| c.card_id.as_str())
            .collect();
        possible.sort_unstable();
        assert_eq!(possible, improved);
        assert!(vm.candidates.iter().all(|c| c.card_id != "EX1_610"));
    }

    #[test]
    fn secrets_vm_focused_narrows_to_hovered_secret_orb_slot() {
        let mage_sec = CardData {
            id: "MAGE_SEC".into(),
            dbf_id: 201,
            name: "法师奥秘".into(),
            cost: 3,
            card_type: Some("SPELL".into()),
            card_class: Some("MAGE".into()),
            set: Some("CORE".into()),
            collectible: true,
            mechanics: Some(vec!["SECRET".into()]),
            ..Default::default()
        };
        let hunter_sec = CardData {
            id: "HUNT_SEC".into(),
            dbf_id: 202,
            name: "猎人奥秘".into(),
            cost: 2,
            card_type: Some("SPELL".into()),
            card_class: Some("HUNTER".into()),
            set: Some("CORE".into()),
            collectible: true,
            mechanics: Some(vec!["SECRET".into()]),
            ..Default::default()
        };
        let db = MapCardsDb {
            secrets_by_mechanic: SecretPoolRule::ByClassAndFormat {
                standard_sets: vec!["CORE".into()],
                arena_sets: vec!["CORE".into()],
            },
            ..MapCardsDb::from_cards([mage_sec, hunter_sec])
        };
        let mut t = ready(Tracker::new(Box::new(db)));
        t.cs.active_secrets.insert(71, IndexSet::new());
        t.cs.secret_classes.insert(71, "MAGE".into());
        t.cs.active_secrets.insert(72, IndexSet::new());
        t.cs.secret_classes.insert(72, "HUNTER".into());

        let (all_vm, slot_none) = t.secrets_vm_focused(None);
        assert_eq!(slot_none, None);
        assert_eq!(all_vm.expect("合并奥秘").candidates.len(), 2);

        let (orb2_vm, slot2) = t.secrets_vm_focused(Some(72));
        assert_eq!(slot2, Some((2, 2)));
        let orb2 = orb2_vm.expect("第二颗奥秘球");
        assert_eq!(orb2.count, 2);
        assert_eq!(orb2.candidates.len(), 1);
        assert_eq!(orb2.candidates[0].card_id, "HUNT_SEC");
    }
}
