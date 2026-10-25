//! `archive/electron-ts:src/main/trackerPools.ts` 的机械翻译：`graveVM` 入口 + `dynamicRelated`。
//!
//! # `dynamicRelated` 的分派顺序（五支）
//!
//! 备牌区 → 机制池（`poolKindOf`）→ 牌库加成 / 抽牌池
//! （`deckAffectOf` + `drawPoolOf`）→ 生成池（`genPoolOf`）→ Oracle（`oracleOf`）。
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
use crate::rules::gen_pool::{gen_pool_needs_klass, GenPoolFilter, GenPoolSource};
use crate::rules::pools::{card_matches_draw_pool, draw_pool_card_of, DrawPoolFilter};
use crate::types::{
    AssemblePoolVM, CardLiteVM, DeckSource, DynamicRelatedBranchVM, DynamicRelatedKind,
    DynamicRelatedVM, GraveKind, GraveVM, MatchSide, OracleKind, PoolSource,
};

use super::related::{
    card_is_other_class, collect_grave_gen_pool_cards, exclude_gen_pool_self, fizzle_hand_preview,
    hand_affect_cards, last_played_turn_of, mixtape_oracle_cards, oracle_cards_from_ids,
    refine_died_gen_pool, remaining_draw_pool_cards, resolve_deck_affect_related, sort_gen_pool,
    tess_oracle_cards, zone_matches_gen_pool,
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
    fn pool_by_kind(&self, kind: PoolKind) -> Vec<crate::cards_db::CardData> {
        let cards = &*self.cards;
        let grave = &self.cs.my_grave;
        match kind {
            PoolKind::Resurrect => mechanic_pool_cards(grave, cards, &|_| true),
            PoolKind::Deathrattle => {
                mechanic_pool_cards(grave, cards, &|c| c.has_mechanic("DEATHRATTLE"))
            }
            PoolKind::Murloc => {
                // 「亡者归来」（LOE_026，名称兜底的 Anyfin 同口径）卡文不带「友方」：双方本局阵亡的
                // 鱼人都会被召唤（IR-A2-09，⏳ 真机核实）；同表其余种类都写「友方」，只看我方墓地
                let is_murloc = |c: &crate::cards_db::CardData| c.has_race("MURLOC");
                let mut out = mechanic_pool_cards(grave, cards, &is_murloc);
                for c in mechanic_pool_cards(&self.cs.opp_grave, cards, &is_murloc) {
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
        let card = self.cards.get_by_alias(card_id);
        if let Some(card) = card {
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
                let mut cards: Vec<crate::cards_db::CardData> = self
                    .sideboards
                    .get(&owner_dbf)
                    .map(|m| {
                        m.keys()
                            .filter_map(|dbf| self.cards.get_by_dbf(*dbf).cloned())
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
        if let Some(assembled) = self.assemble_related(card_id) {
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
            let cards = self.pool_by_kind(kind);
            if cards.is_empty() {
                return None;
            }
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Affected,
                cards: cards.iter().map(|c| c.to_lite()).collect(),
                ..DynamicRelatedVM::default()
            });
        }
        // 手牌减费 / 牌库加成 / 抽牌池（命中即 return，哪怕是「隐藏」）
        if let Some(hit) = self.deck_affect_related(card_id) {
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
            return self.gen_pool_related(card_id);
        }
        match self.rules.oracle_of(card_id) {
            Some(OracleKind::Tess) => self.tess_oracle(),
            Some(OracleKind::Mixtape) => Some(self.mixtape_oracle()),
            Some(OracleKind::Held3) => Some(self.held3_oracle(card_id)),
            Some(OracleKind::Fizzle) => Some(self.fizzle_oracle()),
            Some(OracleKind::Macaw) => Some(self.macaw_oracle()),
            None => None,
        }
    }

    /// TS `applyActiveDeck` 之后的「有没有卡组可谈」判据
    /// （`!(activeSource === 'none' && entries.size === 0)`）。
    fn has_imported_deck(&self) -> bool {
        !(self.active_source == DeckSource::None && self.deck.is_empty())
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
    ) -> Option<Option<super::related::DeckAffectRelated>> {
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
    fn assemble_related(&self, card_id: &str) -> Option<DynamicRelatedVM> {
        let table = self.rules.assemble()?;
        let rule = table.rule(card_id)?;
        let mut metadata = AssemblePoolVM {
            game_build: table.game_build.clone(),
            notice: "pop.assembleRange".into(),
            ..AssemblePoolVM::default()
        };
        let klass = self.class_of_player(self.cs.my_player_id);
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
    fn gen_pool_related(&self, card_id: &str) -> Option<DynamicRelatedVM> {
        let filter = self.rules.gen_pool_of(card_id)?.clone();
        let klass = self.class_of_player(self.cs.my_player_id);
        let klass = klass.as_deref();
        if let Some(branches) = filter.branches.as_deref().filter(|b| !b.is_empty()) {
            let mut out: Vec<DynamicRelatedBranchVM> = Vec::new();
            for b in branches {
                // 单支展不开就整支不出（不是整块隐藏）：另一支还能看
                let Some(raw) = self.resolve_gen_pool_cards(card_id, &b.filter, klass) else {
                    continue;
                };
                let cards = exclude_gen_pool_self(card_id, &b.filter, raw);
                out.push(DynamicRelatedBranchVM {
                    label: b.label.clone(),
                    cards: cards.iter().map(CardData::to_lite).collect(),
                    // 分支各有来源（`TIME_432` 我方 / 对手牌库），不能丢（IR-A2-07）
                    pool_source: b.filter.source.map(pool_source_of),
                });
            }
            let first = out.first()?.clone();
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                cards: first.cards,
                pool_source: first.pool_source,
                branches: Some(out),
                ..DynamicRelatedVM::default()
            });
        }
        // 收藏池必须知道玩家职业才能裁；对局内集合不用（牌已经在那一区里了）
        if gen_pool_needs_klass(&filter)
            && klass.is_none()
            && filter.source.unwrap_or(GenPoolSource::Collectible) == GenPoolSource::Collectible
        {
            return None;
        }
        let raw = self.resolve_gen_pool_cards(card_id, &filter, klass)?;
        let cards = exclude_gen_pool_self(card_id, &filter, raw);
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            cards: cards.iter().map(CardData::to_lite).collect(),
            pool_source: filter.source.map(pool_source_of),
            ..DynamicRelatedVM::default()
        })
    }

    /// TS `resolveGenPoolCards`：按 `source` 取材。`None` = 展不开（隐藏，C-09）。
    fn resolve_gen_pool_cards(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        klass: Option<&str>,
    ) -> Option<Vec<CardData>> {
        // 分支过滤器只能由 `gen_pool_related` 展开，递归到这里说明规则表写错了
        if filter.branches.as_deref().is_some_and(|b| !b.is_empty()) {
            return None;
        }
        if let Some(any) = filter.any.as_deref().filter(|a| !a.is_empty()) {
            let mut seen: IndexMap<String, CardData> = IndexMap::new();
            let mut resolved = false;
            for sub in any {
                let merged = filter.merged_for_any_branch(sub);
                let Some(part) = self.resolve_gen_pool_cards(card_id, &merged, klass) else {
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
            GenPoolSource::Deck => {
                if !self.has_imported_deck() {
                    return None;
                }
                let mut cards: Vec<crate::cards_db::CardData> = self
                    .deck
                    .entries()
                    .values()
                    .filter(|e| e.remaining > 0)
                    .filter_map(|e| self.cards.get_by_dbf(e.dbf_id))
                    .filter(|c| zone_matches_gen_pool(c, filter, klass))
                    .cloned()
                    .collect();
                // 已知身份的洗入牌也在牌库里（B2-19）；「?」桶身份未知，不进池
                for (card_id, n) in &self.cs.created {
                    if *n <= 0 || card_id == "?" {
                        continue;
                    }
                    let Some(c) = self.cards.get_by_alias(card_id) else {
                        continue;
                    };
                    if zone_matches_gen_pool(c, filter, klass)
                        && !cards.iter().any(|x| x.id == c.id)
                    {
                        cards.push(c.clone());
                    }
                }
                Some(sort_gen_pool(refine_died_gen_pool(cards, filter)))
            }
            GenPoolSource::Hand => Some(self.zone_pool_by_id(
                self.cs.my_hand.values().map(String::as_str),
                filter,
                klass,
            )),
            GenPoolSource::Played => {
                if filter.needs_play_timeline() {
                    return Some(self.timeline_cards(MatchSide::Me, card_id, filter, klass));
                }
                Some(self.zone_pool_by_id(played_ids(&self.cs.my_played), filter, klass))
            }
            GenPoolSource::Cast | GenPoolSource::OppCast => {
                let mine = source == GenPoolSource::Cast;
                let side = if mine { MatchSide::Me } else { MatchSide::Opp };
                if filter.needs_play_timeline() {
                    return Some(self.timeline_cards(side, card_id, filter, klass));
                }
                let (played, countered) = if mine {
                    (&self.cs.my_played, &self.cs.my_countered_played)
                } else {
                    (&self.cs.opp_played, &self.cs.opp_countered_played)
                };
                let ids = played.iter().filter_map(|(id, count)| {
                    let countered = countered.get(id).copied().unwrap_or(0);
                    (*count > countered
                        && self
                            .cards
                            .get_by_alias(id)
                            .is_some_and(|c| c.card_type.as_deref() == Some("SPELL")))
                    .then_some(id.as_str())
                });
                Some(self.zone_pool_by_id(ids, filter, klass))
            }
            GenPoolSource::OppPlayed => {
                if filter.needs_play_timeline() {
                    return Some(self.timeline_cards(MatchSide::Opp, card_id, filter, klass));
                }
                Some(self.zone_pool_by_id(played_ids(&self.cs.opp_played), filter, klass))
            }
            GenPoolSource::Died => {
                Some(self.grave_gen_pool(&self.cs.my_grave, filter, klass, GraveKind::Died))
            }
            GenPoolSource::OppDied => {
                Some(self.grave_gen_pool(&self.cs.opp_grave, filter, klass, GraveKind::Died))
            }
            GenPoolSource::Discarded => {
                Some(self.grave_gen_pool(&self.cs.my_grave, filter, klass, GraveKind::Discarded))
            }
            GenPoolSource::OppDeck => {
                let cards = self
                    .cs
                    .opp_entries
                    .values()
                    .filter(|e| e.remaining > 0)
                    .filter_map(|e| self.cards.get_by_dbf(e.dbf_id))
                    .filter(|c| zone_matches_gen_pool(c, filter, klass))
                    .cloned()
                    .collect();
                Some(sort_gen_pool(refine_died_gen_pool(cards, filter)))
            }
            GenPoolSource::OppClass | GenPoolSource::Collectible => {
                let opp_klass;
                let pool_klass = if source == GenPoolSource::OppClass {
                    opp_klass = self.class_of_player(self.resolve_opp_pid(None));
                    // 对手职业未知：不猜 → 隐藏（C-09）
                    opp_klass.as_deref()?
                } else {
                    if gen_pool_needs_klass(filter) && klass.is_none() {
                        return None;
                    }
                    klass.unwrap_or_default()
                };
                let pool_klass = (!pool_klass.is_empty()).then_some(pool_klass);
                Some(self.cards.collectible_pool(
                    &filter.without_source(),
                    self.constructed_format(),
                    pool_klass,
                ))
            }
        }
    }

    /// 「一堆 cardId → 去重后的匹配集合」：手牌 / 已打出三支共用。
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
    ) -> Vec<CardData> {
        let filtered;
        let mut effective_filter;
        let (grave, filter) = if let Some(last_turn) = self
            .turn_history
            .my_completed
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
            self.cs.game.my_turn,
        )
    }

    /// TS `timelineCards`：按打出时间线取「最后 / 第一 / 本回合 / 上一回合」的匹配牌。
    fn timeline_cards(
        &self,
        side: MatchSide,
        card_id: &str,
        filter: &GenPoolFilter,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        // 相对位置（last/first/thisTurn/lastTurn）在这里用完就清掉，
        // 否则 `zone_matches_gen_pool` 会拿它们当形态条件再判一次
        let rest = GenPoolFilter {
            last_played: None,
            first_played: None,
            played_this_turn: None,
            played_last_turn: None,
            ..filter.clone()
        };
        let skip_self = filter.exclude_self != Some(false);
        let self_base = skip_self.then(|| strip_set_prefix(card_id).to_string());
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
        let mut ordered: Vec<CardData> = Vec::new();
        let mut seen: IndexMap<String, CardData> = IndexMap::new();
        let timeline = if matches!(
            filter.source,
            Some(GenPoolSource::Cast | GenPoolSource::OppCast)
        ) {
            self.cs.play_timeline.casts()
        } else {
            &self.cs.play_timeline
        };
        for play in timeline {
            if play.side != side {
                continue;
            }
            if filter.played_this_turn == Some(true) && play.turn != turn {
                continue;
            }
            if filter.played_last_turn == Some(true) && last_turn != Some(play.turn) {
                continue;
            }
            let Some(c) = self.cards.get_by_alias(&play.card_id) else {
                continue;
            };
            if !zone_matches_gen_pool(c, &rest, klass) {
                continue;
            }
            if self_base
                .as_deref()
                .is_some_and(|b| !b.is_empty() && strip_set_prefix(&c.id) == b)
            {
                continue;
            }
            ordered.push(c.clone());
            seen.insert(c.id.clone(), c.clone());
        }
        if filter.last_played == Some(true) {
            return ordered.pop().into_iter().collect();
        }
        if filter.first_played == Some(true) {
            return ordered.into_iter().take(1).collect();
        }
        sort_gen_pool(seen.into_values().collect())
    }

    fn lookup_lite(&self) -> impl Fn(&str) -> Option<CardLiteVM> + '_ {
        move |id: &str| {
            self.cards
                .get_by_alias(id)
                .map(crate::cards_db::CardData::to_lite)
        }
    }

    /// TS `tessOracle`：重放本局我方打出的其他职业牌。职业未知则整块隐藏。
    fn tess_oracle(&self) -> Option<DynamicRelatedVM> {
        let my_klass = self.class_of_player(self.cs.my_player_id)?;
        Some(tess_oracle_cards(
            &self.cs.my_played,
            &my_klass,
            &*self.cards,
        ))
    }

    /// TS `mixtapeOracle`：发现本局对手打出过的牌。
    fn mixtape_oracle(&self) -> DynamicRelatedVM {
        mixtape_oracle_cards(&self.cs.opp_played, &*self.cards)
    }

    /// TS `held3Oracle`：持有期间施放的法术。
    fn held3_oracle(&self, card_id: &str) -> DynamicRelatedVM {
        let want = self.rules.oracle_base_id(card_id);
        let mut in_hand: Vec<&Vec<String>> = Vec::new();
        let mut all: Vec<&Vec<String>> = Vec::new();
        for (eid, rec) in &self.cs.held_spell_casts {
            if self.rules.oracle_base_id(&rec.card_id) != want {
                continue;
            }
            all.push(&rec.spells);
            if self.cs.my_hand.contains_key(eid) {
                in_hand.push(&rec.spells);
            }
        }
        let pool = if in_hand.is_empty() { &all } else { &in_hand };
        let best = pool
            .iter()
            .copied()
            .max_by_key(|s| s.len())
            .cloned()
            .unwrap_or_default();
        oracle_cards_from_ids(OracleKind::Held3, &best, &self.lookup_lite())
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
        GenPoolSource::Collectible => PoolSource::Collectible,
        GenPoolSource::Deck => PoolSource::Deck,
        GenPoolSource::Hand => PoolSource::Hand,
        GenPoolSource::Died => PoolSource::Died,
        GenPoolSource::OppDied => PoolSource::OppDied,
        GenPoolSource::OppDeck => PoolSource::OppDeck,
        GenPoolSource::OppClass => PoolSource::OppClass,
        GenPoolSource::Played => PoolSource::Played,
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
