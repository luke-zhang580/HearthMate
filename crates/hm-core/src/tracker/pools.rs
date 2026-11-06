//! `archive/electron-ts:src/main/trackerPools.ts` 的机械翻译：`graveVM` 入口 + `dynamicRelated`。
//!
//! # `dynamicRelated` 的分派顺序
//!
//! 备牌区 → 机制池（`poolKindOf`）→ 显式生成多分支 → 牌库加成 / 抽牌池
//! （`deckAffectOf` + `drawPoolOf`）→ 生成池（`genPoolOf`）→ Oracle（`oracleOf`）。
//! 显式多分支优先保留完整语义，例如 `LOOT_539` 同时展示揭示法术与召唤随从；
//! 它原有的静态抽牌池 API 仍保留，普通单池继续遵守原分派顺序。
//!
//! 曾经排在第二位的 `REV_246`（神秘访客）硬编码分支已收敛成 `deckAffect.json`
//! 里的一条普通规则（`{ costReduce, hand, gained, copiedFromOpponent, includeDeck }`），
//! 于是第三支就能覆盖它——一张卡要不要进「受影响」列表，从此只由规则表说了算。
//! 分派位置随之从第二位移到第三位：`REV_246` 不在 `poolRules` / `genPool` 里，
//! 卡名「神秘访客 / Mysterious Visitor」也不命中墓地池的名称兜底正则，
//! 顺序变化对它不产生影响。
//!
//! 早期只落地了第 1、2、3、6 支——第 4、5 支的入参是 `DeckAffectRule` /
//! `GenPoolFilter`，形状当时还未定。**顺序本身是语义**：命中前面任何一支
//! 都要就地 `return`（哪怕结果是「隐藏」），继续往后走会让同时登记了生成池与 Oracle
//! 的卡（Fizzle / Macaw 这类）显示错的池。早期的留空因此不只是「少两支」，
//! 还顺带把提前 `return` 一起去掉了；本波两处一起修好。
//!
//! # 「隐藏」与「不是这类卡」是两回事
//!
//! TS 里这两支的返回是三态（`undefined` / `null` / 对象），Rust 对应
//! `Option<Option<DynamicRelatedVM>>`：`None` = 不是这类查询卡，继续往后派；
//! `Some(None)` = 是，但当前展不开（没导入卡组 / 对手职业未知 / 子池全无法解析），
//! 按 C-09 隐藏而不是显示空池。

use crate::card_id::strip_set_prefix;
use indexmap::IndexMap;

use crate::cards_db::CardData;
use crate::rules::deck_affect::{DeckAffectSource, HandAffectEntity};
use crate::rules::gen_pool::{
    gen_pool_needs_klass, GenPoolCostState, GenPoolFilter, GenPoolSource,
};
use crate::rules::pools::{card_matches_draw_pool, draw_pool_card_of, DrawPoolFilter};
use crate::types::{
    AssemblePoolVM, CardLiteVM, DeckSource, DynamicRelatedBranchVM, DynamicRelatedKind,
    DynamicRelatedVM, GraveKind, GraveVM, MatchSide, OracleKind, PoolSource,
};

use super::related::{
    card_is_other_class, collect_grave_gen_pool_cards, exclude_gen_pool_self, fizzle_hand_preview,
    hand_affect_cards, last_played_turn_of, mixtape_oracle_cards, oracle_cards_from_ids,
    other_side, refine_died_gen_pool, relative_source_side, remaining_draw_pool_cards,
    resolve_deck_affect_related, sort_gen_pool, tess_oracle_cards, zone_matches_gen_pool,
    DeckAffectRelated, PoolUnknowns,
};
use super::rules_api::PoolKind;
use super::views::{grave_vm_from, mechanic_pool_cards};
use super::Tracker;

impl Tracker {
    /// TS `PoolOps.graveVM`。
    #[must_use]
    pub fn grave_vm(&self) -> Option<GraveVM> {
        grave_vm_from(&self.cs.my_grave, &self.cs.opp_grave, &*self.cards)
    }

    /// TS `poolByKind`（穷尽分派）。
    fn pool_by_kind(&self, kind: PoolKind, side: MatchSide) -> Vec<crate::cards_db::CardData> {
        let cards = &*self.cards;
        let grave = self.related_grave(side);
        match kind {
            PoolKind::Resurrect => mechanic_pool_cards(grave, cards, &|_| true),
            PoolKind::Deathrattle => {
                mechanic_pool_cards(grave, cards, &|c| c.has_mechanic("DEATHRATTLE"))
            }
            PoolKind::Murloc => {
                // 「亡者归来」（LOE_026，名称兜底的 Anyfin 同口径）卡文不带「友方」：双方本局阵亡的
                // 鱼人都会被召唤（IR-A2-09，⏳ 真机核实）；同表其余种类都写「友方」，只看查询控制方墓地
                let is_murloc = |c: &crate::cards_db::CardData| c.has_race("MURLOC");
                let mut out = mechanic_pool_cards(grave, cards, &is_murloc);
                for c in
                    mechanic_pool_cards(self.related_grave(other_side(side)), cards, &is_murloc)
                {
                    if !out.iter().any(|x| x.id == c.id) {
                        out.push(c);
                    }
                }
                sort_gen_pool(out)
            }
            PoolKind::Mech => mechanic_pool_cards(grave, cards, &|c| {
                c.has_race("MECHANICAL") || c.has_race("MECH")
            }),
            PoolKind::Taunt => mechanic_pool_cards(grave, cards, &|c| c.has_mechanic("TAUNT")),
        }
    }

    /// 对局相关的动态关联（卡图弹层；TS `dynamicRelated`）。
    #[must_use]
    pub fn dynamic_related(&self, card_id: &str) -> Option<DynamicRelatedVM> {
        self.dynamic_related_for(card_id, MatchSide::Me, None)
    }

    /// 查询方是卡牌的控制方；实体身份由详情入口校验，不能按同名卡猜实体。
    #[must_use]
    pub fn dynamic_related_for(
        &self,
        card_id: &str,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        let card = self.cards.get_by_alias(card_id);
        if let Some(card) = card {
            if side == MatchSide::Opp
                && self
                    .rules
                    .sideboard_kind(Some(&card.id), card.dbf_id)
                    .is_some()
            {
                return None;
            }
            // 备牌区主人（乐队经理 ETC / 千变机甲）→ 组进去的牌
            let mut owner_dbf = (card.dbf_id != 0 && self.sideboards.contains_key(&card.dbf_id))
                .then_some(card.dbf_id);
            if owner_dbf.is_none() {
                // 变体按剥前缀后的基础 id 兜底；不按名字（C-21）
                let base = strip_set_prefix(&card.id).to_string();
                for dbf in self.sideboards.keys() {
                    if self
                        .cards
                        .get_by_dbf(*dbf)
                        .is_some_and(|c| strip_set_prefix(&c.id) == base)
                    {
                        owner_dbf = Some(*dbf);
                        break;
                    }
                }
            }
            if let Some(owner_dbf) = owner_dbf {
                if side == MatchSide::Opp {
                    return None;
                }
                let mut cards: Vec<crate::cards_db::CardData> = self
                    .sideboards
                    .get(&owner_dbf)
                    .map(|m| {
                        m.iter()
                            .filter(|(dbf, count)| {
                                self.sideboard_kind_of(owner_dbf)
                                    != Some(crate::rules::deck_model::SideboardKind::Separate)
                                    || self.sideboard_taken(owner_dbf, **dbf) < **count
                            })
                            .filter_map(|(dbf, _)| self.cards.get_by_dbf(*dbf).cloned())
                            .collect()
                    })
                    .unwrap_or_default();
                cards = sort_gen_pool(cards);
                return Some(DynamicRelatedVM {
                    kind: DynamicRelatedKind::Sideboard,
                    cards: cards.iter().map(|c| c.to_lite()).collect(),
                    ..DynamicRelatedVM::default()
                });
            }
        }
        if let Some(assembled) = self.assemble_related(card_id, side) {
            return Some(assembled);
        }
        let base_id = strip_set_prefix(card_id);
        // 墓地机制池
        let pool_kind = self.rules.pool_kind_of(
            base_id,
            card.map(|c| c.name.as_str()),
            card.and_then(|c| c.card_type.as_deref()),
        );
        if let Some(kind) = pool_kind {
            let cards = self.pool_by_kind(kind, side);
            if cards.is_empty() {
                return None;
            }
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Affected,
                cards: cards.iter().map(|c| c.to_lite()).collect(),
                ..DynamicRelatedVM::default()
            });
        }
        // Explicit branches describe the complete effect (e.g. Spiteful Summoner's
        // revealed spell AND summoned minion). Keep the static draw sub-pool API,
        // but do not let that single sub-pool hide the complete detail.
        if self
            .rules
            .gen_pool_of(card_id)
            .is_some_and(|f| f.branches.as_ref().is_some_and(|b| !b.is_empty()))
        {
            return self.gen_pool_related(card_id, side, entity_id);
        }
        // 手牌减费 / 牌库加成 / 抽牌池（命中即 return，哪怕是「隐藏」）
        if let Some(hit) = self.deck_affect_related(card_id, side) {
            return hit.map(|r| DynamicRelatedVM {
                kind: r.kind,
                affect_kind: r.affect_kind,
                unknown_count: r.unknown_count,
                cards: r
                    .cards
                    .iter()
                    .map(crate::cards_db::CardData::to_lite)
                    .collect(),
                ..DynamicRelatedVM::default()
            });
        }
        // 生成 / 发现池（同上，命中即 return）
        if self.rules.gen_pool_of(card_id).is_some() {
            return self.gen_pool_related(card_id, side, entity_id);
        }
        match self.rules.oracle_of(card_id) {
            Some(OracleKind::Tess) => self.tess_oracle(side),
            Some(OracleKind::Mixtape) => Some(self.mixtape_oracle(side)),
            Some(OracleKind::Held3) if side == MatchSide::Me => {
                self.held3_oracle(card_id, entity_id)
            }
            Some(OracleKind::Fizzle) if side == MatchSide::Me => Some(self.fizzle_oracle()),
            Some(OracleKind::Macaw) if side == MatchSide::Me => Some(self.macaw_oracle()),
            _ => None,
        }
    }

    pub(super) fn related_player_id(&self, side: MatchSide) -> i64 {
        match side {
            MatchSide::Me => self.cs.my_player_id,
            MatchSide::Opp => {
                let resolved = self.resolve_opp_pid(None);
                if resolved > 0 || self.cs.my_player_id <= 0 || self.bg.bg_mode {
                    return resolved;
                }
                // 英雄尚未就绪时，公开日志也可确定查询控制方；只在关联查询内兜底。
                let mut candidate = 0;
                for &pid in self
                    .cs
                    .player_names
                    .keys()
                    .chain(self.cs.secret_triggers.keys())
                {
                    if pid <= 0 || pid == self.cs.my_player_id {
                        continue;
                    }
                    if candidate > 0 && candidate != pid {
                        return 0;
                    }
                    candidate = pid;
                }
                candidate
            }
        }
    }

    fn related_played(&self, side: MatchSide) -> &IndexMap<String, i64> {
        match side {
            MatchSide::Me => &self.cs.my_played,
            MatchSide::Opp => &self.cs.opp_played,
        }
    }

    fn related_grave(&self, side: MatchSide) -> &IndexMap<String, super::model::GraveEntry> {
        match side {
            MatchSide::Me => &self.cs.my_grave,
            MatchSide::Opp => &self.cs.opp_grave,
        }
    }

    /// TS `applyActiveDeck` 之后的「有没有卡组可谈」判据
    /// （`!(activeSource === 'none' && entries.size === 0)`）。
    fn has_imported_deck(&self) -> bool {
        !(self.active_source == DeckSource::None && self.deck.is_empty())
    }

    fn opp_related_deck_reliable(&self) -> bool {
        self.cs.opp_deck_imported
            && !self.cs.opp_deck_model_tainted
            && !self.cs.pending_deck_exit.values().any(|p| !p.mine)
            && self
                .cs
                .opp_entries
                .values()
                .map(|e| e.remaining)
                .sum::<i64>()
                == self.cs.counts.opp_deck
    }

    /// 只用导入且仍可靠的模型或日志明确揭示的在库实体，不把套牌猜测当成已知牌。
    pub(super) fn related_deck_cards(&self, side: MatchSide) -> Option<Vec<CardData>> {
        if side == MatchSide::Me {
            return self
                .has_imported_deck()
                .then(|| self.remaining_draw_pool(&DrawPoolFilter::default()));
        }
        if self.opp_related_deck_reliable() {
            return Some(remaining_draw_pool_cards(
                self.cs.opp_entries.values(),
                &*self.cards,
                &DrawPoolFilter::default(),
            ));
        }
        if !self.cs.game.in_game
            && self.cs.opp_deck_known.is_empty()
            && self.cs.counts.opp_deck == 0
        {
            return None;
        }
        let mut cards = IndexMap::new();
        for known in self.cs.opp_deck_known.values() {
            if let Some(card) = self.cards.get_by_alias(&known.card_id) {
                cards.insert(card.id.clone(), card.clone());
            }
        }
        Some(sort_gen_pool(cards.into_values().collect()))
    }

    pub(super) fn related_deck_unknown(&self, side: MatchSide) -> i64 {
        if side == MatchSide::Me {
            return self.unknown_in_deck_count();
        }
        let known = if self.opp_related_deck_reliable() {
            self.cs
                .opp_entries
                .values()
                .filter(|e| self.cards.get_by_dbf(e.dbf_id).is_some())
                .map(|e| e.remaining.max(0))
                .sum()
        } else {
            self.cs
                .opp_deck_known
                .values()
                .filter(|e| self.cards.get_by_alias(&e.card_id).is_some())
                .count() as i64
        };
        self.cs.counts.opp_deck.saturating_sub(known).max(0)
    }

    /// 对手没有对称的获得/复制账；这些规则保留未知，不能套用我方来源证据。
    fn opp_deck_affect_related(&self, card_id: &str) -> Option<Option<DeckAffectRelated>> {
        let rule = self.rules.deck_affect_of(card_id);
        let draw = self.rules.draw_pool_of(card_id);
        if rule.is_none() && draw.is_none() {
            return None;
        }
        if let Some(hand) = rule.filter(|r| r.source == DeckAffectSource::Hand) {
            if hand.gained.is_some()
                || hand.copied_from_opponent.is_some()
                || hand.include_deck == Some(true)
            {
                return Some(None);
            }
            let klass = self.class_of_player(self.related_player_id(MatchSide::Opp));
            if hand.other_class.is_some() && klass.is_none() {
                return Some(None);
            }
            let filter = super::related::hand_pool_filter(&hand.filter);
            let mut cards = self.hand_gen_pool(&filter, klass.as_deref(), MatchSide::Opp);
            cards.retain(|c| {
                hand.other_class.is_none_or(|want| {
                    klass.as_deref().and_then(|k| card_is_other_class(c, k)) == Some(want)
                })
            });
            let mut unknown = self.related_hand_unknowns(&filter, MatchSide::Opp);
            if hand.other_class.is_some() {
                for (eid, rec) in &self.cs.opp_hand {
                    if rec
                        .card_id
                        .as_deref()
                        .and_then(|id| self.cards.get_by_alias(id))
                        .is_some_and(|card| {
                            klass
                                .as_deref()
                                .and_then(|k| card_is_other_class(card, k))
                                .is_none()
                        })
                    {
                        unknown.add_hand_entity(MatchSide::Opp, *eid);
                    }
                }
            }
            let unknown = unknown.count().unwrap_or(0);
            if !cards.is_empty() || unknown > 0 {
                return Some(Some(DeckAffectRelated {
                    kind: DynamicRelatedKind::Affected,
                    affect_kind: Some(hand.affect),
                    cards,
                    unknown_count: (unknown > 0).then_some(unknown),
                }));
            }
            if draw.is_none() {
                return Some(None);
            }
        }
        let Some(filter) = draw.or_else(|| rule.map(|r| &r.filter)) else {
            return Some(None);
        };
        let Some(cards) = self.related_deck_cards(MatchSide::Opp) else {
            return Some(None);
        };
        let cards: Vec<_> = cards
            .into_iter()
            .filter(|c| card_matches_draw_pool(&draw_pool_card_of(c), filter))
            .collect();
        let unknown = self.related_deck_unknown(MatchSide::Opp);
        if draw.is_none() && cards.is_empty() && unknown == 0 {
            return Some(None);
        }
        Some(Some(DeckAffectRelated {
            kind: if draw.is_some() {
                DynamicRelatedKind::Drawpool
            } else {
                DynamicRelatedKind::Affected
            },
            affect_kind: rule
                .filter(|r| r.source == DeckAffectSource::Deck)
                .map(|r| r.affect),
            cards,
            unknown_count: (unknown > 0).then_some(unknown),
        }))
    }

    /// TS `remainingDrawPool`：卡组剩余 + 已知身份的洗入牌。
    ///
    /// 洗入牌（`cs.created`，非「?」桶）同样在牌库里（IR-A2-05）：抽牌池与
    /// `deckAffect source:deck` 与生成池 `Deck` 源（B2-19）同口径。
    fn remaining_draw_pool(&self, filter: &DrawPoolFilter) -> Vec<crate::cards_db::CardData> {
        let mut cards =
            remaining_draw_pool_cards(self.deck.entries().values(), &*self.cards, filter);
        let before = cards.len();
        for (card_id, n) in &self.cs.created {
            if *n <= 0 || card_id == "?" {
                continue;
            }
            let Some(c) = self.cards.get_by_alias(card_id) else {
                continue;
            };
            if card_matches_draw_pool(&draw_pool_card_of(c), filter)
                && !cards.iter().any(|x| x.id == c.id)
            {
                cards.push(c.clone());
            }
        }
        if cards.len() == before {
            return cards;
        }
        sort_gen_pool(cards)
    }

    /// TS 里 `dynamicRelated` 内联的 `resolveDeckAffectRelated(...)` 调用。
    fn deck_affect_related(
        &self,
        card_id: &str,
        side: MatchSide,
    ) -> Option<Option<super::related::DeckAffectRelated>> {
        if side == MatchSide::Opp {
            return self.opp_deck_affect_related(card_id);
        }
        let rule = self.rules.deck_affect_of(card_id);
        // 实体上下文只在真有手牌规则时才建（每次弹层查询都要遍历手牌 + 获得账）
        let entities = rule
            .filter(|r| r.source == DeckAffectSource::Hand)
            .map(|_| self.hand_affect_entities())
            .unwrap_or_default();
        resolve_deck_affect_related(
            rule,
            self.rules.draw_pool_of(card_id),
            self.has_imported_deck(),
            &|f| self.remaining_draw_pool(f),
            &|rule| hand_affect_cards(entities.iter(), &*self.cards, rule),
            &|rule| (rule.include_deck == Some(true)).then(|| self.unknown_in_deck_count()),
        )
    }

    /// 手牌 + 「获得账」的实体级上下文（来源谓词 `gained` / `copiedFromOpponent` / `otherClass` 的输入）。
    ///
    /// 三段来源，与它取代的 `REV_246` 硬编码分支逐条对应：
    ///
    /// | 这里的一段 | 旧分支里的 |
    /// | --- | --- |
    /// | `my_hand` 里的实体（`in_hand`） | `myHandGained` 与手牌的交集 |
    /// | 只在 `my_hand_gained` 上、已不在手牌的实体 | `myHandGained` 的其余部分 |
    /// | `created`（已知洗入牌库的获得牌） | `fuzzy` 里来自 `created` 的那批 |
    ///
    /// 「从对手复制」与「另一职业」分开判（IR-A2-06，原先合成一个 `foreign` 并集）：
    ///
    /// * `copied_from_opponent`：来源确定的敌方复制（内战同职业也算）——`HandGained.foreign`，
    ///   或手牌实体的 CREATOR 是「复制对手牌」的卡（[`Tracker::creator_copies_from_opponent`]，
    ///   IR-A2-06-r2：身份窃贼 / 思维窃取这类直接进手的复制）；`created` 里的已知洗入牌按
    ///   逐张记下的牌库创建者判（[`Tracker::deck_copies_from_opponent`]，IR-A2-06-r1：大主教
    ///   本尼迪塔斯 / 裂魂者这类洗进牌库的复制），同一张卡里有证据的与没证据的分开各出一条；
    /// * `other_class`：[`card_is_other_class`]（与 tess 同一个判定；我方职业或卡牌职业未知时不算）。
    fn hand_affect_entities(&self) -> Vec<HandAffectEntity> {
        let my_klass = self.class_of_player(self.cs.my_player_id);
        let other_class = |card_id: &str| {
            let Some(my_klass) = my_klass.as_deref().filter(|k| !k.is_empty()) else {
                return false;
            };
            self.cards
                .get_by_alias(card_id)
                .and_then(|c| card_is_other_class(c, my_klass))
                .unwrap_or(false)
        };
        // 手牌实体的 CREATOR 是「复制对手牌」的卡（IR-A2-06-r2）
        let copied_by_creator = |eid: &i64| {
            self.creator_copies_from_opponent(self.cs.my_hand_creator.get(eid).map(String::as_str))
        };
        let mut out: Vec<HandAffectEntity> = Vec::new();
        for (eid, card_id) in &self.cs.my_hand {
            if card_id.is_empty() {
                continue;
            }
            let gained = self.cs.my_hand_gained.get(eid);
            out.push(HandAffectEntity {
                card_id: card_id.clone(),
                gained: gained.is_some(),
                copied_from_opponent: gained.is_some_and(|g| g.foreign) || copied_by_creator(eid),
                other_class: other_class(card_id),
                in_hand: true,
            });
        }
        for (eid, g) in &self.cs.my_hand_gained {
            if g.card_id.is_empty() || self.cs.my_hand.contains_key(eid) {
                continue;
            }
            out.push(HandAffectEntity {
                card_id: g.card_id.clone(),
                gained: true,
                copied_from_opponent: g.foreign || copied_by_creator(eid),
                other_class: other_class(&g.card_id),
                in_hand: false,
            });
        }
        // '?' 是隐藏洗入（身份未知），并入 unknownCount 而不是逐张列
        let deck_copies = self.deck_copies_from_opponent();
        for (card_id, n) in &self.cs.created {
            if card_id == "?" || *n <= 0 {
                continue;
            }
            // 有「从对手复制」证据的张数（IR-A2-06-r1）；其余张数没有来源证据，不算（宁可少列，不猜）
            let copied = deck_copies.get(card_id).copied().unwrap_or(0).min(*n);
            let entity = |copied_from_opponent: bool| HandAffectEntity {
                card_id: card_id.clone(),
                gained: true,
                copied_from_opponent,
                other_class: other_class(card_id),
                in_hand: false,
            };
            if copied > 0 {
                out.push(entity(true));
            }
            if *n > copied {
                out.push(entity(false));
            }
        }
        out
    }

    /// 牌库里仍在的已知洗入牌中，有「从对手复制」证据的张数（cardId → 张数，IR-A2-06-r1）。
    ///
    /// 与 `created` 同一本账的口径：身份记在 `my_deck_origin`，未扣账（不在 `my_deck_debited`）
    /// 即仍算在库；证据是入库时 / 入库后记下的创建者（`my_deck_creator`）。
    fn deck_copies_from_opponent(&self) -> IndexMap<String, i64> {
        let mut out: IndexMap<String, i64> = IndexMap::new();
        for (eid, creator) in &self.cs.my_deck_creator {
            if self.cs.my_deck_debited.contains(eid)
                || !self.creator_copies_from_opponent(Some(creator.as_str()))
            {
                continue;
            }
            let Some(card_id) = self.cs.my_deck_origin.get(eid).filter(|c| !c.is_empty()) else {
                continue;
            };
            *out.entry(card_id.clone()).or_insert(0) += 1;
        }
        out
    }

    /// 这个创建者是不是「复制对手牌」的卡（IR-A2-06-r1 / r2）：规则表的
    /// `copiedFromOpponentCreators`，外加裂魂者阿扎莉娜（[`Tracker::is_azalina_copy`] 的
    /// 既有口径，空规则表下也认）。
    fn creator_copies_from_opponent(&self, creator: Option<&str>) -> bool {
        creator.is_some_and(|c| {
            !c.is_empty()
                && (self.is_azalina_copy(Some(c), None) || self.rules.copies_from_opponent(c))
        })
    }

    /* ═══════════════ 生成 / 发现池（TS `genPoolRelated` 一族） ═══════════════ */

    /// 组件名单来自独立 CardDefs 事实表；复用收藏池的格式与同名 Core 去重。
    /// 次半是所有可选主半对应费用窗口的并集，不把未知配对排斥伪装成合法组合。
    fn assemble_related(&self, card_id: &str, side: MatchSide) -> Option<DynamicRelatedVM> {
        let table = self.rules.assemble()?;
        let rule = table.rule(card_id)?;
        let mut metadata = AssemblePoolVM {
            game_build: table.game_build.clone(),
            notice: "pop.assembleRange".into(),
            ..AssemblePoolVM::default()
        };
        let klass = self.class_of_player(self.related_player_id(side));
        if rule.unknown || klass.is_none() {
            metadata.notice = if rule.unknown {
                "pop.assembleRajhUnknown"
            } else {
                "pop.assembleClassUnknown"
            }
            .into();
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                assemble: Some(metadata),
                ..DynamicRelatedVM::default()
            });
        }
        let pool = |base: &GenPoolFilter| {
            let mut filter = base.clone();
            filter.ids = Some(table.components.keys().cloned().collect());
            self.cards
                .collectible_pool(&filter, self.constructed_format(), klass.as_deref())
                .into_iter()
                .filter(|c| table.components.contains_key(&c.id))
                .collect::<Vec<_>>()
        };
        let primary: Vec<_> = pool(&rule.primary)
            .into_iter()
            .filter(|c| {
                !rule.end_of_turn || table.components[&c.id].en[0].contains("At the end of")
            })
            .collect();
        let secondary: Vec<_> = pool(&rule.secondary)
            .into_iter()
            .filter(|c| {
                rule.independent_cost
                    || primary.iter().any(|p| {
                        if p.cost >= 9 {
                            (8..=10).contains(&c.cost)
                        } else {
                            (p.cost..=p.cost + 2).contains(&c.cost)
                        }
                    })
            })
            .collect();
        for c in primary.iter().chain(&secondary) {
            metadata
                .components
                .insert(c.id.clone(), table.components[&c.id].clone());
        }
        let branches = [
            ("assemblePrimary", primary),
            ("assembleSecondary", secondary),
        ]
        .into_iter()
        .map(|(label, cards)| DynamicRelatedBranchVM {
            label: label.into(),
            cards: cards.iter().map(CardData::to_lite).collect(),
            pool_source: None,
            preview: None,
        })
        .collect();
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            branches: Some(branches),
            assemble: Some(metadata),
            ..DynamicRelatedVM::default()
        })
    }

    /// TS `genPoolRelated`：把过滤器展开成卡表 + 费用分桶（有分支时逐支各一份）。
    fn gen_pool_related(
        &self,
        card_id: &str,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        let filter = self.rules.gen_pool_of(card_id)?.clone();
        self.related_filter(card_id, &filter, side, entity_id)
    }

    pub(super) fn related_filter(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        let klass = self.class_of_player(self.related_player_id(side));
        let klass = klass.as_deref();
        if let Some(branches) = filter.branches.as_deref().filter(|b| !b.is_empty()) {
            let mut out: Vec<DynamicRelatedBranchVM> = Vec::new();
            let mut unknown = PoolUnknowns::default();
            for b in branches {
                // 单支展不开就整支不出（不是整块隐藏）：另一支还能看
                let Some(raw) =
                    self.resolve_gen_pool_cards(card_id, &b.filter, klass, side, entity_id)
                else {
                    continue;
                };
                unknown.merge(self.gen_pool_unknowns(&b.filter, side));
                let cards = exclude_gen_pool_self(card_id, &b.filter, raw);
                out.push(DynamicRelatedBranchVM {
                    label: b.label.clone(),
                    cards: cards.iter().map(CardData::to_lite).collect(),
                    // 分支各有来源（`TIME_432` 我方 / 对手牌库），不能丢（IR-A2-07）
                    pool_source: b.filter.source.map(pool_source_of),
                    preview: super::relative_pools::preview(&b.filter),
                });
            }
            let first = out.first()?.clone();
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                cards: first.cards,
                pool_source: first.pool_source,
                preview: first.preview,
                branches: Some(out),
                unknown_count: unknown.count(),
                ..DynamicRelatedVM::default()
            });
        }
        let raw = self.resolve_gen_pool_cards(card_id, filter, klass, side, entity_id)?;
        let cards = exclude_gen_pool_self(card_id, filter, raw);
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            cards: cards.iter().map(CardData::to_lite).collect(),
            pool_source: filter.source.map(pool_source_of),
            preview: super::relative_pools::preview(filter),
            unknown_count: self.gen_pool_unknowns(filter, side).count(),
            ..DynamicRelatedVM::default()
        })
    }

    /// TS `resolveGenPoolCards`：按 `source` 取材。`None` = 展不开（隐藏，C-09）。
    fn resolve_gen_pool_cards(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        query_side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<Vec<CardData>> {
        if let Some(relative) = &filter.relative_cost {
            let costs = self.relative_pool_costs(relative, query_side, entity_id)?;
            let mut base = filter.clone();
            base.relative_cost = None;
            let cards =
                self.resolve_gen_pool_cards(card_id, &base, klass, query_side, entity_id)?;
            return super::relative_pools::restrict_costs(cards, costs, relative);
        }
        if let Some(state) = filter.cost_state {
            let mut resolved = filter.clone();
            resolved.cost = Some(self.gen_pool_state_cost(state, query_side, entity_id)?);
            resolved.cost_state = None;
            return self.resolve_gen_pool_cards(card_id, &resolved, klass, query_side, entity_id);
        }
        // 分支过滤器只能由 `gen_pool_related` 展开，递归到这里说明规则表写错了
        if filter.branches.as_deref().is_some_and(|b| !b.is_empty()) {
            return None;
        }
        if filter.uncast_spell_school == Some(true) {
            let mut base = filter.clone();
            base.uncast_spell_school = None;
            let mut cards =
                self.resolve_gen_pool_cards(card_id, &base, klass, query_side, entity_id)?;
            let schools = if query_side == MatchSide::Me {
                &self.cs.my_spell_schools
            } else {
                &self.cs.opp_spell_schools
            };
            // 在合法池上做上下文过滤，不把耗尽的派系展开成 any=[]（空 OR 会放宽）。
            cards.retain(|c| {
                c.card_type.as_deref() == Some("SPELL")
                    && c.spell_school.as_deref().is_some_and(|school| {
                        matches!(
                            school,
                            "ARCANE" | "FIRE" | "FROST" | "NATURE" | "HOLY" | "SHADOW" | "FEL"
                        ) && schools.get(school).copied().unwrap_or(0) <= 0
                    })
            });
            return Some(cards);
        }
        if let Some(any) = filter.any.as_deref().filter(|a| !a.is_empty()) {
            let mut seen: IndexMap<String, CardData> = IndexMap::new();
            let mut resolved = false;
            for sub in any {
                let merged = filter.merged_for_any_branch(sub);
                let Some(part) =
                    self.resolve_gen_pool_cards(card_id, &merged, klass, query_side, entity_id)
                else {
                    continue;
                };
                resolved = true;
                for c in part {
                    seen.insert(c.id.clone(), c);
                }
            }
            // 子池全部展不开（无卡组 / 职业未知）→ 隐藏，不显示空池（C-09）
            if !resolved {
                return None;
            }
            return Some(sort_gen_pool(refine_died_gen_pool(
                seen.into_values().collect(),
                filter,
            )));
        }
        let source = filter.source.unwrap_or(GenPoolSource::Collectible);
        let source_side = relative_source_side(source, query_side);
        // 逐叶处理职业条件：历史/牌库中的「其他职业」也需要我方职业，
        // 未知时不能把无法判断伪装成空池。OppClass 在下方独立解析对手职业。
        if source != GenPoolSource::OppClass && klass.is_none() && gen_pool_needs_klass(filter) {
            return None;
        }
        if let Some(non_initial) = filter.not_in_initial_deck {
            return non_initial
                .then(|| self.origin_history_cards(source_side, card_id, filter))
                .flatten();
        }
        // 精确 id 集（含不可收藏 token）：走 `get`，不走卡池与格式裁剪
        if let Some(ids) = filter.ids.as_deref().filter(|i| !i.is_empty()) {
            if source == GenPoolSource::Collectible {
                let cards = ids
                    .iter()
                    .filter_map(|id| self.cards.get(id).cloned())
                    .collect();
                return Some(sort_gen_pool(cards));
            }
        }
        match source {
            GenPoolSource::Deck | GenPoolSource::OppDeck => {
                let cards = self
                    .related_deck_cards(source_side)?
                    .into_iter()
                    .filter(|c| zone_matches_gen_pool(c, filter, klass))
                    .collect();
                Some(sort_gen_pool(refine_died_gen_pool(cards, filter)))
            }
            GenPoolSource::Hand => Some(self.hand_gen_pool(filter, klass, source_side)),
            GenPoolSource::SecretsTriggered => Some(
                self.zone_pool_by_id(
                    self.cs
                        .secret_triggers
                        .get(&self.related_player_id(source_side))
                        .into_iter()
                        .flat_map(|cards| cards.keys().map(String::as_str)),
                    filter,
                    klass,
                ),
            ),
            GenPoolSource::Played | GenPoolSource::OppPlayed => {
                if filter.needs_play_timeline() {
                    return self.timeline_cards(source_side, card_id, filter, klass);
                }
                Some(self.zone_pool_by_id(
                    played_ids(self.related_played(source_side)),
                    filter,
                    klass,
                ))
            }
            GenPoolSource::Cast | GenPoolSource::OppCast => {
                let mine = source_side == MatchSide::Me;
                if filter.needs_play_timeline() {
                    return self.timeline_cards(source_side, card_id, filter, klass);
                }
                let (played, countered, unconfirmed) = if mine {
                    (
                        &self.cs.my_played,
                        &self.cs.my_countered_played,
                        &self.cs.my_unconfirmed_spells,
                    )
                } else {
                    (
                        &self.cs.opp_played,
                        &self.cs.opp_countered_played,
                        &self.cs.opp_unconfirmed_spells,
                    )
                };
                let successful = |id: &str| {
                    played
                        .get(id)
                        .copied()
                        .unwrap_or(0)
                        .saturating_sub(countered.get(id).copied().unwrap_or(0))
                        .saturating_sub(unconfirmed.get(id).copied().unwrap_or(0))
                };
                // An unfinished cast can add a new identity to this set. Do not
                // present the known subset as a complete pool; a duplicate of
                // an already confirmed identity cannot change the candidate set.
                if unconfirmed.iter().any(|(id, count)| {
                    *count > 0
                        && successful(id) <= 0
                        && self.cards.get_by_alias(id).is_none_or(|card| {
                            zone_matches_gen_pool(card, filter, klass)
                                && (filter.exclude_self == Some(false)
                                    || strip_set_prefix(&card.id) != strip_set_prefix(card_id))
                        })
                }) {
                    return None;
                }
                let ids = played.iter().filter_map(|(id, count)| {
                    let countered = countered.get(id).copied().unwrap_or(0);
                    let unconfirmed = unconfirmed.get(id).copied().unwrap_or(0);
                    (count.saturating_sub(countered).saturating_sub(unconfirmed) > 0
                        && self
                            .cards
                            .get_by_alias(id)
                            .is_some_and(|c| c.card_type.as_deref() == Some("SPELL")))
                    .then_some(id.as_str())
                });
                Some(self.zone_pool_by_id(ids, filter, klass))
            }
            GenPoolSource::Died | GenPoolSource::OppDied => Some(self.grave_gen_pool(
                self.related_grave(source_side),
                filter,
                klass,
                GraveKind::Died,
                query_side,
            )),
            GenPoolSource::Discarded => Some(self.grave_gen_pool(
                self.related_grave(source_side),
                filter,
                klass,
                GraveKind::Discarded,
                query_side,
            )),
            GenPoolSource::OppClass | GenPoolSource::Collectible | GenPoolSource::Past => {
                let opp_klass;
                let pool_klass = if source == GenPoolSource::OppClass {
                    opp_klass = self.class_of_player(self.related_player_id(source_side));
                    // 对手职业未知：不猜 → 隐藏（C-09）
                    opp_klass.as_deref()?
                } else {
                    klass.unwrap_or_default()
                };
                let pool_klass = (!pool_klass.is_empty()).then_some(pool_klass);
                let get_pool = |klass| {
                    if source == GenPoolSource::Past {
                        self.cards.past_pool(&filter.without_source(), klass)
                    } else {
                        Some(self.cards.collectible_pool(
                            &filter.without_source(),
                            self.constructed_format(),
                            klass,
                        ))
                    }
                };
                let mut cards = get_pool(pool_klass)?;
                // Discover 的本职业池为空时，使用来源卡的唯一职业（HDT DiscoverPoolCard）。
                // 不替换“对手职业”/“其他职业”、随机生成或明确职业池，也不猜中立牌的随机职业。
                if cards.is_empty()
                    && matches!(source, GenPoolSource::Collectible | GenPoolSource::Past)
                    && filter.exclude_self != Some(false)
                    && filter.any_class != Some(true)
                    && filter.exclude_player_class != Some(true)
                    && filter
                        .pool_classes
                        .as_deref()
                        .is_none_or(|classes| classes.is_empty())
                {
                    let fallback = self.cards.get_by_alias(card_id).and_then(|card| {
                        match card
                            .classes
                            .as_deref()
                            .filter(|classes| !classes.is_empty())
                        {
                            Some([klass]) => Some(klass.as_str()),
                            None => card.card_class.as_deref(),
                            _ => None,
                        }
                    });
                    if let Some(fallback) =
                        fallback.filter(|c| *c != "NEUTRAL" && Some(*c) != pool_klass)
                    {
                        cards = get_pool(Some(fallback))?;
                    }
                }
                Some(cards)
            }
        }
    }

    fn gen_pool_state_cost(
        &self,
        state: GenPoolCostState,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<i64> {
        let player = self.related_player_id(side);
        if player <= 0 {
            return None;
        }
        match state {
            GenPoolCostState::Leyline => {
                self.cs.leyline_effect_increase.get(&player)?.checked_add(6)
            }
            GenPoolCostState::CorpsesUpTo8 => {
                // Firestone records a positive-corpse play requirement. Triggered casts
                // at zero need separate evidence; do not advertise a guessed zero-cost summon.
                self.cs
                    .corpses
                    .get(&player)
                    .filter(|n| **n > 0)
                    .map(|n| (*n).min(8))
            }
            GenPoolCostState::ArmorUpTo10 => self
                .cs
                .hero_vitals
                .get(&player)
                .filter(|v| v.armor_known)
                .map(|v| v.armor.clamp(0, 10)),
            GenPoolCostState::WeaponAttack => {
                let weapon = self.related_weapon(player)?;
                self.cs
                    .weapon_atk
                    .get(&weapon.entity_id)
                    .copied()
                    .or(weapon.atk)
            }
            GenPoolCostState::RemainingMana => {
                let entity = entity_id?;
                let in_play = self.cs.effects.get(&entity).is_some_and(|e| {
                    e.controller == player && e.kind == crate::types::EffectKind::Location
                });
                let in_hand = match side {
                    MatchSide::Me => self.cs.my_hand.contains_key(&entity),
                    MatchSide::Opp => self.cs.opp_hand.contains_key(&entity),
                };
                // An in-play location does not pay its placement cost again. An old
                // Battlecry's remaining-mana snapshot cannot be replaced by today's mana.
                // For a held source, explicit zero avoids guessing alternate payment.
                if !in_play && !(in_hand && self.cs.entity_cost.get(&entity) == Some(&0)) {
                    return None;
                }
                let remaining = self
                    .cs
                    .mana
                    .get(&player)?
                    .checked_add(*self.cs.temp_mana.get(&player)?)?
                    .checked_sub(*self.cs.mana_used.get(&player)?)?;
                // Zero-mana cast/activation requirements need separate source evidence.
                (remaining > 0).then_some(remaining)
            }
            GenPoolCostState::SourceAttack
            | GenPoolCostState::HandSizeAfterPlaying
            | GenPoolCostState::SourceScript1 => {
                // 不以同名首张手牌或印刷身材冒充指定实体的实际状态。
                let entity = entity_id?;
                let in_hand = match side {
                    MatchSide::Me => self.cs.my_hand.contains_key(&entity),
                    MatchSide::Opp => self.cs.opp_hand.contains_key(&entity),
                };
                let in_play = self
                    .cs
                    .minions_in_play
                    .get(&entity)
                    .is_some_and(|m| m.controller == player);
                if !in_hand && !in_play {
                    return None;
                }
                if state == GenPoolCostState::SourceScript1 {
                    self.cs
                        .script_data_num1
                        .get(&entity)
                        .copied()
                        .filter(|n| *n > 0)
                } else if state == GenPoolCostState::SourceAttack {
                    if in_hand {
                        self.cs.hand_attack.get(&entity).copied()
                    } else {
                        self.cs.board.get(&entity)?.atk
                    }
                } else {
                    let count = match side {
                        MatchSide::Me if self.cs.counts.my_hand_known => self.cs.counts.my_hand,
                        MatchSide::Opp if self.cs.counts.opp_hand_known => self.cs.counts.opp_hand,
                        _ => return None,
                    };
                    count.checked_sub(i64::from(in_hand)).filter(|n| *n >= 0)
                }
            }
        }
        .filter(|n| *n >= 0)
    }

    pub(super) fn related_weapon(&self, player: i64) -> Option<&super::model::EffectEntry> {
        use crate::types::EffectKind;
        if self
            .cs
            .unknown_type_in_play
            .values()
            .any(|owner| *owner <= 0 || *owner == player)
            || self
                .cs
                .effects
                .values()
                .any(|e| e.kind == EffectKind::Weapon && e.controller <= 0)
        {
            return None;
        }
        let mut weapons = self
            .cs
            .effects
            .values()
            .filter(|e| e.controller == player && e.kind == EffectKind::Weapon);
        let weapon = weapons.next()?;
        weapons.next().is_none().then_some(weapon)
    }

    /// 先按手牌实体的当前费用/攻击筛选，再按身份去重；同名两张的附魔可能不同。
    /// 卡图候选仍是印刷卡资料，不将一张实体的附魔冒充所有同名牌的卡面。
    fn hand_gen_pool(
        &self,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        side: MatchSide,
    ) -> Vec<CardData> {
        let current = self
            .related_hand_cards(filter, side)
            .into_iter()
            .filter(|c| zone_matches_gen_pool(c, filter, klass))
            .collect();
        let mut seen = IndexMap::new();
        for c in refine_died_gen_pool(current, filter) {
            if let Some(base) = self.cards.get_by_alias(&c.id) {
                seen.insert(base.id.clone(), base.clone());
            }
        }
        sort_gen_pool(seen.into_values().collect())
    }

    fn related_hand_cards(&self, filter: &GenPoolFilter, side: MatchSide) -> Vec<CardData> {
        self.related_hand_entries(filter, side)
            .into_iter()
            .filter_map(|(_, card)| card)
            .collect()
    }

    fn related_hand_entries(
        &self,
        filter: &GenPoolFilter,
        side: MatchSide,
    ) -> Vec<(i64, Option<CardData>)> {
        let entity_card = |eid: &i64, id: &str| {
            let mut card = self.cards.get_by_alias(id)?.clone();
            if side == MatchSide::Opp
                && ((super::related::hand_pool_needs_cost(filter)
                    && !self.cs.entity_cost.contains_key(eid))
                    || (super::related::hand_pool_needs_attack(filter)
                        && !self.cs.hand_attack.contains_key(eid))
                    || super::related::hand_pool_needs_health(filter))
            {
                // 对手隐藏属性没有实体证据，不能以印刷值断言匹配。
                return None;
            }
            if let Some(cost) = self.cs.entity_cost.get(eid) {
                card.cost = *cost;
            }
            if let Some(attack) = self.cs.hand_attack.get(eid) {
                card.attack = Some(*attack);
            }
            Some(card)
        };
        match side {
            MatchSide::Me => self
                .cs
                .my_hand
                .iter()
                .map(|(eid, id)| (*eid, entity_card(eid, id)))
                .collect(),
            MatchSide::Opp => self
                .cs
                .opp_hand
                .iter()
                .map(|(eid, rec)| {
                    (
                        *eid,
                        rec.card_id.as_deref().and_then(|id| entity_card(eid, id)),
                    )
                })
                .collect(),
        }
    }

    fn related_hand_unknowns(&self, filter: &GenPoolFilter, side: MatchSide) -> PoolUnknowns {
        let total = match side {
            MatchSide::Me => self.cs.counts.my_hand.max(self.cs.my_hand.len() as i64),
            MatchSide::Opp => self.cs.counts.opp_hand.max(self.cs.opp_hand.len() as i64),
        };
        let entries = self.related_hand_entries(filter, side);
        let mut unknown = PoolUnknowns::default();
        unknown.add(
            GenPoolSource::Hand,
            side,
            total.saturating_sub(entries.len() as i64).max(0),
        );
        for (eid, card) in entries {
            if card.is_none() {
                unknown.add_hand_entity(side, eid);
            }
        }
        unknown
    }

    fn gen_pool_unknowns(&self, filter: &GenPoolFilter, query_side: MatchSide) -> PoolUnknowns {
        let mut unknown = PoolUnknowns::default();
        if let Some(any) = filter.any.as_deref().filter(|a| !a.is_empty()) {
            for sub in any {
                unknown
                    .merge(self.gen_pool_unknowns(&filter.merged_for_any_branch(sub), query_side));
            }
            return unknown;
        }
        let source = filter.source.unwrap_or(GenPoolSource::Collectible);
        let side = relative_source_side(source, query_side);
        let count = match source {
            GenPoolSource::Hand => return self.related_hand_unknowns(filter, side),
            GenPoolSource::Deck | GenPoolSource::OppDeck => self.related_deck_unknown(side),
            GenPoolSource::SecretsTriggered => self
                .cs
                .secret_triggers
                .get(&self.related_player_id(side))
                .into_iter()
                .flat_map(|m| m.iter())
                .filter(|(id, _)| self.cards.get_by_alias(id).is_none())
                .fold(0_i64, |n, (_, count)| n.saturating_add((*count).max(0))),
            _ => 0,
        };
        unknown.add(source, side, count);
        unknown
    }

    /// 「一堆 cardId → 去重后的匹配集合」：已打出 / 施放历史共用。
    fn zone_pool_by_id<'a>(
        &self,
        ids: impl Iterator<Item = &'a str>,
        filter: &GenPoolFilter,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        let mut seen: IndexMap<String, CardData> = IndexMap::new();
        for id in ids {
            let Some(c) = self.cards.get_by_alias(id) else {
                continue;
            };
            if zone_matches_gen_pool(c, filter, klass) {
                seen.insert(c.id.clone(), c.clone());
            }
        }
        sort_gen_pool(refine_died_gen_pool(seen.into_values().collect(), filter))
    }

    /// TS `collectDiedGenPool` / `collectGraveGenPool`。
    fn grave_gen_pool(
        &self,
        grave: &IndexMap<String, super::model::GraveEntry>,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        kind: GraveKind,
        query_side: MatchSide,
    ) -> Vec<CardData> {
        let filtered;
        let mut effective_filter;
        let completed = if query_side == MatchSide::Me {
            self.turn_history.my_completed
        } else {
            self.turn_history.opp_completed
        };
        let (grave, filter) = if let Some(last_turn) = completed
            .filter(|_| kind == GraveKind::Died && filter.died_after_my_last_turn == Some(true))
        {
            filtered = grave
                .iter()
                .filter(|(_, entry)| {
                    entry
                        .died_turns
                        .as_deref()
                        .is_some_and(|turns| turns.iter().any(|turn| *turn > last_turn))
                })
                .map(|(key, entry)| (key.clone(), entry.clone()))
                .collect();
            effective_filter = filter.clone();
            effective_filter.died_after_my_last_turn = None;
            (&filtered, &effective_filter)
        } else {
            (grave, filter)
        };
        collect_grave_gen_pool_cards(
            grave,
            filter,
            klass,
            kind,
            &*self.cards,
            self.cs.game.turn,
            self.cs.game.my_turn == (query_side == MatchSide::Me),
        )
    }

    /// TS `timelineCards`：按打出时间线取「最后 / 第一 / 本回合 / 上一回合」的匹配牌。
    fn timeline_cards(
        &self,
        side: MatchSide,
        card_id: &str,
        filter: &GenPoolFilter,
        klass: Option<&str>,
    ) -> Option<Vec<CardData>> {
        use crate::cards_db::pool_filter::CastTarget;
        use crate::events::PlayTarget;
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
            .then(|| {
                let observed = if side == MatchSide::Me {
                    self.turn_history.my_completed
                } else {
                    self.turn_history.opp_completed
                };
                observed.or_else(|| {
                    last_played_turn_of(side == MatchSide::Me, turn, self.cs.game.my_turn)
                })
            })
            .flatten();
        let casts = matches!(
            filter.source,
            Some(GenPoolSource::Cast | GenPoolSource::OppCast)
        );
        // Target filters are only meaningful for successful casts.
        if filter.cast_target.is_some() && !casts {
            return None;
        }
        let truncated = if casts {
            self.cs.play_timeline.casts_truncated()
        } else {
            self.cs.play_timeline_truncated
        };
        let first_turn = self
            .cs
            .play_timeline
            .records(casts)
            .next()
            .map(|(p, _)| p.turn);
        let complete = !truncated
            || last_turn
                .zip(first_turn)
                .is_some_and(|(last, first)| last > first);
        let mut ordered = Vec::new();
        let mut seen = IndexMap::new();
        let mut unresolved = Vec::new();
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
            if let Some(wanted) = filter.cast_target {
                let owner = match wanted {
                    CastTarget::Friendly => self.related_player_id(side),
                    CastTarget::Enemy => self.related_player_id(other_side(side)),
                };
                match target {
                    PlayTarget::NoTarget => continue,
                    PlayTarget::NonCharacter { controller }
                        if wanted == CastTarget::Friendly
                            || (controller > 0 && owner > 0 && controller != owner) =>
                    {
                        continue
                    }
                    PlayTarget::Character { controller } if owner > 0 => {
                        if controller != owner {
                            continue;
                        }
                    }
                    _ => {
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
        (complete && unresolved.iter().all(|(_, id)| seen.contains_key(id)))
            .then(|| sort_gen_pool(seen.into_values().collect()))
    }

    fn lookup_lite(&self) -> impl Fn(&str) -> Option<CardLiteVM> + '_ {
        move |id: &str| {
            self.cards
                .get_by_alias(id)
                .map(crate::cards_db::CardData::to_lite)
        }
    }

    /// TS `tessOracle`：重放本局查询控制方打出的其他职业牌。职业未知则整块隐藏。
    fn tess_oracle(&self, side: MatchSide) -> Option<DynamicRelatedVM> {
        let my_klass = self.class_of_player(self.related_player_id(side))?;
        Some(tess_oracle_cards(
            self.related_played(side),
            &my_klass,
            &*self.cards,
        ))
    }

    /// TS `mixtapeOracle`：发现本局对手打出过的牌。
    fn mixtape_oracle(&self, side: MatchSide) -> DynamicRelatedVM {
        mixtape_oracle_cards(self.related_played(other_side(side)), &*self.cards)
    }

    /// 指定实体只读仍在手的该实体；聚合行只有所有同名候选历史一致才可共用。
    fn held3_oracle(&self, card_id: &str, entity_id: Option<i64>) -> Option<DynamicRelatedVM> {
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
            let effect = self
                .assembled_halves(*eid)
                .filter(|halves| halves[1] > 1)
                .and_then(|halves| self.cards.get_by_dbf(halves[1]));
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

    fn held3_entity_history(&self, entity_id: i64, want: &str) -> Option<&[String]> {
        let current = self.cs.my_hand.get(&entity_id)?;
        let effect = match self.assembled_halves(entity_id) {
            Some([_, effect]) if effect > 1 => self.cards.get_by_dbf(effect)?.id.as_str(),
            _ => current.as_str(),
        };
        let record = self.cs.held_spell_casts.get(&entity_id)?;
        // 记录仍按原身份写入；不同效果的拼装卡不能借用原卡持有期。
        (record.history_known()
            && self.rules.oracle_base_id(effect) == want
            && self.rules.oracle_base_id(&record.card_id) == want)
            .then_some(record.spells.as_slice())
    }

    /// TS `fizzleOracle`。
    fn fizzle_oracle(&self) -> DynamicRelatedVM {
        let ids = match &self.cs.fizzle_snapshot {
            Some(ids) => ids.clone(),
            None => fizzle_hand_preview(self.cs.my_hand.values().cloned(), &|id| {
                self.rules.oracle_base_id(id)
            }),
        };
        oracle_cards_from_ids(OracleKind::Fizzle, &ids, &self.lookup_lite())
    }

    /// TS `macawOracle`。
    fn macaw_oracle(&self) -> DynamicRelatedVM {
        let ids: Vec<String> = self.cs.last_battlecry_card_id.clone().into_iter().collect();
        oracle_cards_from_ids(OracleKind::Macaw, &ids, &self.lookup_lite())
    }
}

/// `GenPoolSource`（规则层）→ `PoolSource`（VM 契约）：同名同集。
fn pool_source_of(source: GenPoolSource) -> PoolSource {
    match source {
        GenPoolSource::Collectible | GenPoolSource::Past => PoolSource::Collectible,
        GenPoolSource::Deck => PoolSource::Deck,
        GenPoolSource::Hand => PoolSource::Hand,
        GenPoolSource::Died => PoolSource::Died,
        GenPoolSource::OppDied => PoolSource::OppDied,
        GenPoolSource::OppDeck => PoolSource::OppDeck,
        GenPoolSource::OppClass => PoolSource::OppClass,
        GenPoolSource::Played => PoolSource::Played,
        GenPoolSource::SecretsTriggered => PoolSource::SecretsTriggered,
        GenPoolSource::Cast => PoolSource::Cast,
        GenPoolSource::OppCast => PoolSource::OppCast,
        GenPoolSource::OppPlayed => PoolSource::OppPlayed,
        GenPoolSource::Discarded => PoolSource::Discarded,
    }
}

/// `myPlayed` / `oppPlayed`（`cardId → 次数`）里张数为正的那些 id。
fn played_ids(played: &IndexMap<String, i64>) -> impl Iterator<Item = &str> {
    played
        .iter()
        .filter(|(_, n)| **n > 0)
        .map(|(id, _)| id.as_str())
}
