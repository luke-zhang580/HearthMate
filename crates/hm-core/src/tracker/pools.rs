//! `archive/electron-ts:src/main/trackerPools.ts` 的机械翻译：`graveVM` 入口 + `dynamicRelated`。
//!
//! # `dynamicRelated` 的分派顺序
//!
//! 每局一次（U-8）→ Q8 历史池（复生 / 黑暗之赐 / 星舰发射）→ 附魔反查（第十二轮第 9 / 13 族，
//! [`Tracker::r12_enchant_link_related`]）→ 实体关联标签（第十二轮第 6 项，[`Tracker::entity_link_related`]）→
//! 备牌区 → 机制池（`poolKindOf`）→
//! 显式生成多分支 → 牌库清单（`deck_list_of`）→ 牌库加成 / 抽牌池（`deckAffectOf` + `drawPoolOf`）→
//! 生成池（`genPoolOf`）→ Oracle（`oracleOf`）。
//! 显式多分支优先保留完整语义，例如 `LOOT_539` 同时展示揭示法术与召唤随从；
//! 它原有的静态抽牌池 API 仍保留，普通单池继续遵守原分派顺序。
//! “如果你的牌库里没有 X”的条件区块（[`Tracker::deck_condition_for`]）不占这个位置，与上面的区块并存。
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

use crate::cards_db::{AssembleMode, CardData, CardPoolFormat, MechanicFacts};
use crate::rules::deck_affect::{DeckAffectSource, HandAffectEntity};
use crate::rules::deck_model::SideboardKind;
use crate::rules::gen_pool::{
    card_matches_gen_pool_class, gen_pool_card_of, gen_pool_needs_klass, GenPoolCostSource,
    GenPoolCostState, GenPoolFilter, GenPoolFormat, GenPoolSource,
};
use crate::rules::pools::{
    card_matches_draw_pool, draw_pool_card_of, draw_pool_depends_on_facts, is_supplement_mechanic,
    neutral_of, select_deck_list, select_deck_list_branches, select_draw_pool, DeckListRule,
    DrawPoolFilter,
};
use crate::rules::start_deck::StartDeck;
use crate::types::{
    AssemblePoolVM, CardLiteVM, DeckSource, DynamicRelatedBranchVM, DynamicRelatedKind,
    DynamicRelatedVM, GraveKind, GraveVM, MatchSide, OracleKind, PoolSource,
};

use super::assemble::Half;
use super::related::{
    card_is_other_class, collect_grave_gen_pool_cards, exclude_gen_pool_self, fizzle_hand_preview,
    hand_affect_cards, last_played_turn_of, mixtape_oracle_cards, oracle_cards_from_ids,
    other_side, refine_died_gen_pool, relative_source_side, remaining_draw_pool_cards,
    resolve_deck_affect_related, sort_gen_pool, tess_oracle_cards, zone_matches_gen_pool,
    DeckAffectRelated, PoolUnknowns,
};
use super::views::{grave_vm_from, mechanic_pool_cards};
use super::Tracker;
use crate::rules::pools::PoolKind;

impl Tracker {
    /// TS `PoolOps.graveVM`。历史有缺口时墓地机制池徽章整块不出（B1-1 → H-117），两侧张数合计给 `None`（H-162）；
    /// 逐张观测到的墓地行照旧。
    #[must_use]
    pub fn grave_vm(&self) -> Option<GraveVM> {
        grave_vm_from(
            &self.cs.history.grave.mine,
            &self.cs.history.grave.opp,
            &*self.cards,
            !self.cs.play_timeline.has_gap(),
        )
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

    /// 对局相关的动态关联（卡图弹层；TS `dynamicRelated`）按我方、不指实体查：生产入口（卡牌详情）都带
    /// 查询方与实体走 [`Tracker::dynamic_related_for`]，这个简写只给用例用。
    #[cfg(any(test, feature = "test-support"))]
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
        // 每局一次的牌这一方确定用掉之后，后来的同名牌不再触发：候选与关联不出（U-8）
        if self.once_per_game_used(side, card_id) {
            return None;
        }
        if let Some(vm) = self.q8_history_related(card_id, side, entity_id) {
            return vm;
        }
        if let Some(vm) = self.r12_enchant_link_related(card_id, entity_id) {
            return vm;
        }
        if let Some(vm) = self.entity_link_related(card_id, entity_id) {
            return vm;
        }
        // 第十二轮：黑角烧掉的牌 / 囤积者弃掉的牌 / 挖掘工的同稀有度发现池（`block_source.rs`）
        if let Some(vm) = self.r12_block_source_related(card_id, side, entity_id) {
            return vm;
        }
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
                // 主人类型未登记时不知道备牌区怎么取用，与卡组面板一样不列出（U-7）。
                let kind = self.sideboard_kind_of(owner_dbf)?;
                let mut cards: Vec<crate::cards_db::CardData> = self
                    .sideboards
                    .get(&owner_dbf)
                    .map(|m| {
                        m.iter()
                            .filter(|(dbf, count)| {
                                kind != crate::rules::deck_model::SideboardKind::Separate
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
            return assembled;
        }
        // 墓地机制池。重连 / 中途接入的缺口期间登场又阵亡的随从不在墓地里，集合不完整：命中即整块不出
        // （复审 B1-1 → H-117，口径同下方 `SecretsTriggered` / `Played` 叶子）
        if let Some(kind) = self.rules.pool_kind_of(strip_set_prefix(card_id)) {
            if self.cs.play_timeline.has_gap() {
                return None;
            }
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
        // 牌库清单：标题不是“抽牌池”，或分几支依次取牌（命中即 return）
        if let Some(rule) = self.rules.deck_list_of(card_id) {
            return self.deck_list_related(card_id, side, rule);
        }
        // 对手的牌库通常拿不全：“抽本局打出过的牌的另一份复制”在对手侧改列对手本局打出过的牌，
        // 标题“本局打出过的”，不当成抽牌池（`card-support-questions.md` Q8）
        if side == MatchSide::Opp
            && self
                .rules
                .draw_pool_of(card_id)
                .is_some_and(|f| f.played_this_game == Some(true))
        {
            let played = GenPoolFilter {
                source: Some(GenPoolSource::Played),
                any_class: Some(true),
                exclude_self: Some(false),
                ..GenPoolFilter::default()
            };
            return self
                .related_filter(card_id, &played, side, entity_id)
                .map(|mut vm| {
                    let mut seen = std::collections::HashSet::new();
                    vm.cards
                        .retain(|c| seen.insert(strip_set_prefix(&c.card_id).to_owned()));
                    vm.title_key = Some("pop.genPoolPlayed".to_owned());
                    vm
                });
        }
        // 手牌减费 / 牌库加成 / 抽牌池（命中即 return，哪怕是「隐藏」）
        if let Some(hit) = self.deck_affect_related(card_id, side) {
            return hit.map(|r| DynamicRelatedVM {
                kind: r.kind,
                affect_kind: r.affect_kind,
                unknown_count: r.unknown_count,
                pool_source: r.pool_source,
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
            Some(OracleKind::Mixtape) => self.mixtape_oracle(side),
            Some(OracleKind::Held3) if side == MatchSide::Me => {
                self.held3_oracle(card_id, entity_id)
            }
            Some(OracleKind::Fizzle) if side == MatchSide::Me => self.fizzle_oracle(),
            Some(OracleKind::Macaw) if side == MatchSide::Me => self.macaw_oracle(),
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
                    .chain(self.cs.history.secret_triggers.keys())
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
            MatchSide::Me => &self.cs.played.mine,
            MatchSide::Opp => &self.cs.played.opp,
        }
    }

    /// 抽牌池 `playedThisGame`：这一方本局打出过的牌（剥前缀）。打出记录有缺口时不知道，为 `None`。
    fn played_this_game(&self, side: MatchSide) -> Option<Vec<&str>> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        Some(
            played_ids(self.related_played(side))
                .map(strip_set_prefix)
                .collect(),
        )
    }

    fn related_grave(&self, side: MatchSide) -> &IndexMap<String, super::model::GraveEntry> {
        match side {
            MatchSide::Me => &self.cs.history.grave.mine,
            MatchSide::Opp => &self.cs.history.grave.opp,
        }
    }

    /// TS `applyActiveDeck` 之后的「有没有卡组可谈」判据
    /// （`!(activeSource === 'none' && entries.size === 0)`）。
    fn has_imported_deck(&self) -> bool {
        !(self.active_source == DeckSource::None && self.deck.is_empty())
    }

    /// 对手卡组模型可信（`OppVM.deckModelReliable`，也是对手侧关联池的判据）。与我方的
    /// [`Self::my_deck_model_tainted`] 不是同一口径：对手的条目只来自导入的卡组码，剩余还得与日志里的
    /// 牌库张数对得上才可信；对手侧也没有卡库解析不出的未扣账抽牌。
    pub(super) fn opp_deck_model_reliable(&self) -> bool {
        self.cs.history.opp_deck_imported
            && !self.cs.deck_model_tainted.opp
            && !self.cs.pending_deck_exit.values().any(|p| !p.mine)
            && self
                .cs
                .history
                .opp_deck
                .values()
                .map(|e| e.remaining)
                .sum::<i64>()
                == self.cs.counts.deck.opp
    }

    /// 整副变形、挂账的匿名离库或卡库查不到的抽牌：我方卡组模型的 `remaining`
    /// 只是上界（`DeckVM.modelTainted` 与我方关联池同一口径）。
    pub(super) fn my_deck_model_tainted(&self) -> bool {
        self.cs.deck_model_tainted.mine
            || self.cs.pending_deck_exit.values().any(|p| p.mine)
            || !self.cs.history.my_unresolved_draws.is_empty()
    }

    pub(super) fn my_related_deck_reliable(&self) -> bool {
        self.has_imported_deck() && !self.my_deck_model_tainted()
    }

    fn deck_count_observed(&self, side: MatchSide) -> bool {
        !(self.cs.game.in_game || self.cs.game.result.is_some())
            || match side {
                MatchSide::Me => self.cs.counts.deck_known.mine,
                MatchSide::Opp => self.cs.counts.deck_known.opp,
            }
    }

    /// 只用导入且仍可靠的模型或日志明确揭示的在库实体，不把套牌猜测当成已知牌。
    pub(super) fn related_deck_cards(&self, side: MatchSide) -> Option<Vec<CardData>> {
        if side == MatchSide::Me {
            return self
                .my_related_deck_reliable()
                .then(|| self.remaining_draw_pool(&DrawPoolFilter::default()));
        }
        // 对手的未知张数只能由牌库张数推出；未观测时不能把已知部分当成完整池。
        if !self.deck_count_observed(side) {
            return None;
        }
        if self.opp_deck_model_reliable() {
            return Some(remaining_draw_pool_cards(
                self.cs.history.opp_deck.values(),
                &*self.cards,
                &DrawPoolFilter::default(),
            ));
        }
        if !self.cs.game.in_game
            && self.cs.history.deck_known.opp.is_empty()
            && self.cs.counts.deck.opp == 0
        {
            return None;
        }
        let mut cards = IndexMap::new();
        for known in self.cs.history.deck_known.opp.values() {
            if let Some(card) = self.cards.get_by_alias(&known.card_id) {
                cards.insert(card.id.clone(), card.clone());
            }
        }
        Some(sort_gen_pool(cards.into_values().collect()))
    }

    pub(super) fn related_deck_unknown(&self, side: MatchSide) -> i64 {
        if side == MatchSide::Me {
            // 模型被污染时整副牌库都按未知计（`any` 并集会跳过展不开的牌库子池）。
            if self.my_deck_model_tainted() {
                return self.cs.counts.deck.mine.max(0);
            }
            // 张数未观测时，可靠模型里身份未知的只有记账的隐藏洗入。
            if !self.deck_count_observed(side) {
                return self.cs.created.get("?").copied().unwrap_or(0).max(0);
            }
            return self.unknown_in_deck_count();
        }
        let known = if self.opp_deck_model_reliable() {
            self.cs
                .history
                .opp_deck
                .values()
                .filter(|e| self.cards.get_by_dbf(e.dbf_id).is_some())
                .map(|e| e.remaining.max(0))
                .sum()
        } else {
            self.cs
                .history
                .deck_known
                .opp
                .values()
                .filter(|e| self.cards.get_by_alias(&e.card_id).is_some())
                .count() as i64
        };
        self.cs.counts.deck.opp.saturating_sub(known).max(0)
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
            // 过滤器带对手侧没有等价物的键：整块不出，不把条件静默放宽（B1-5 / H-121）
            let Some(filter) = super::related::hand_pool_filter(&hand.filter) else {
                return Some(None);
            };
            // 拼装半段判不出 / 挂着赋予机制的附魔：整块不出（H-119）
            let Some(mut cards) = self.hand_gen_pool(&filter, klass.as_deref(), MatchSide::Opp)
            else {
                return Some(None);
            };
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
            // 对手手里身份隐藏的牌拿不准是否受影响：有就整块不出（U-7）
            if unknown.count().is_some() {
                return Some(None);
            }
            if !cards.is_empty() {
                return Some(Some(DeckAffectRelated {
                    kind: DynamicRelatedKind::Affected,
                    affect_kind: hand.affect,
                    cards,
                    unknown_count: None,
                    pool_source: hand
                        .affect
                        .and_then(super::related::hand_affect_pool_source),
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
        // 补充事实未知的牌在不在池里说不准（CDB-2）：整块不出
        if draw_pool_depends_on_facts(card_id, filter, &cards, &|c| self.facts_unknown(c)) {
            return Some(None);
        }
        // 对手没有逐张的洗入来源账：要求「不在起始套牌」的分支保持未知。
        let Some(cards) = select_draw_pool(card_id, filter, &cards, None) else {
            return Some(None);
        };
        // 对手牌库里身份隐藏的牌拿不准是否符合过滤条件：有就整块不出（U-7）
        if self.related_deck_unknown(MatchSide::Opp) > 0 {
            return Some(None);
        }
        if draw.is_none() && cards.is_empty() {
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
                .and_then(|r| r.affect),
            cards,
            unknown_count: None,
            pool_source: None,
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
        let draw = self.rules.draw_pool_of(card_id);
        // 卡组模型不可靠时牌库侧（抽牌池 / 牌库加成）不展开，手牌侧照常。
        let hit = resolve_deck_affect_related(
            rule,
            draw,
            self.my_related_deck_reliable(),
            &|f| self.query_draw_pool(card_id, f),
            &|rule| hand_affect_cards(entities.iter(), &*self.cards, rule),
            &|rule| {
                (rule.include_deck == Some(true)).then(|| self.related_deck_unknown(MatchSide::Me))
            },
        );
        // 牌库侧的块（抽牌池、牌库加成）遇到身份隐藏的牌：只有“只取洗入牌、别无条件”且未知的
        // 全是隐藏洗入时，它们才确定在池里，按背面朝上计数；其余拿不准，整块不出（U-7）。
        let unknown = self.related_deck_unknown(MatchSide::Me);
        if unknown == 0 {
            // 牌库里没有受影响的牌：整块不出（抽牌池照常给空表）
            return hit.map(|r| {
                r.filter(|r| r.kind != DynamicRelatedKind::Affected || !r.cards.is_empty())
            });
        }
        let hidden = self.cs.created.get("?").copied().unwrap_or(0);
        let deck_rule = rule.filter(|r| r.source == DeckAffectSource::Deck);
        let created_only = draw
            .or_else(|| deck_rule.map(|r| &r.filter))
            .is_some_and(|f| {
                f.not_in_initial_deck == Some(true)
                    && DrawPoolFilter {
                        not_in_initial_deck: None,
                        ..f.clone()
                    } == DrawPoolFilter::default()
            });
        hit.map(|r| {
            r.and_then(|mut r| {
                if r.kind != DynamicRelatedKind::Drawpool && deck_rule.is_none() {
                    return Some(r);
                }
                (created_only && unknown == hidden).then(|| {
                    r.unknown_count = Some(hidden);
                    r
                })
            })
        })
    }

    /// 抽牌池 / 牌库联动的候选：卡组剩余与已知洗入牌分开交给 [`select_draw_pool`]，
    /// 「不在起始套牌」「排除自身」「费用最高 / 最低」这类条件只能对集合判定。
    /// 补充事实未知的牌让成员拿不准时为 `None`（CDB-2）。
    fn query_draw_pool(&self, card_id: &str, filter: &DrawPoolFilter) -> Option<Vec<CardData>> {
        let all = DrawPoolFilter::default();
        let mut initial =
            remaining_draw_pool_cards(self.deck.entries().values(), &*self.cards, &all);
        let mut created: Vec<CardData> = self
            .cs
            .created
            .iter()
            .filter(|(id, n)| **n > 0 && id.as_str() != "?")
            .filter_map(|(id, _)| self.cards.get_by_alias(id).cloned())
            .collect();
        if filter.played_this_game == Some(true) {
            let played = self.played_this_game(MatchSide::Me)?;
            initial.retain(|c| played.contains(&strip_set_prefix(&c.id)));
            created.retain(|c| played.contains(&strip_set_prefix(&c.id)));
        }
        if draw_pool_depends_on_facts(card_id, filter, initial.iter().chain(&created), &|c| {
            self.facts_unknown(c)
        }) {
            return None;
        }
        let cards = select_draw_pool(card_id, filter, &initial, Some(&created)).unwrap_or_default();
        Some(sort_gen_pool(cards))
    }

    /// 己方牌库里的每种牌和张数：卡组剩余与已知洗入牌按卡牌 id 合并。牌库模型不可靠、牌库里有
    /// 身份隐藏的牌、或有卡库查不到的牌时，牌库内容拿不准，返回 `None`（U-7）。
    fn my_deck_copies(&self) -> Option<Vec<(CardData, i64)>> {
        if !self.my_related_deck_reliable() || self.related_deck_unknown(MatchSide::Me) > 0 {
            return None;
        }
        let mut out: IndexMap<String, (CardData, i64)> = IndexMap::new();
        for e in self.deck.entries().values().filter(|e| e.remaining > 0) {
            let card = self.cards.get_by_dbf(e.dbf_id)?;
            out.entry(card.id.clone())
                .or_insert_with(|| (card.clone(), 0))
                .1 += e.remaining;
        }
        for (id, n) in &self.cs.created {
            if *n <= 0 || id == "?" {
                continue;
            }
            let card = self.cards.get_by_alias(id)?;
            out.entry(card.id.clone())
                .or_insert_with(|| (card.clone(), 0))
                .1 += *n;
        }
        Some(out.into_values().collect())
    }

    /// 牌库清单（玛加萨“抽到后会留在手里的牌”、克洛诺戈尔“你抽到的 / 对手抽走的”）。
    /// 只看己方牌库。
    fn deck_list_related(
        &self,
        card_id: &str,
        side: MatchSide,
        rule: &DeckListRule,
    ) -> Option<DynamicRelatedVM> {
        if side == MatchSide::Opp {
            return None;
        }
        let deck = self.my_deck_copies()?;
        let lite = |cards: Vec<CardData>| -> Vec<CardLiteVM> {
            sort_gen_pool(cards).iter().map(CardData::to_lite).collect()
        };
        let title_key = rule.title.map(|t| t.key().to_owned());
        if let Some(filter) = &rule.filter {
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Drawpool,
                title_key,
                cards: lite(select_deck_list(card_id, filter, &deck)?),
                ..DynamicRelatedVM::default()
            });
        }
        let branches = rule.branches.as_deref()?;
        let filters: Vec<&DrawPoolFilter> = branches.iter().map(|b| &b.filter).collect();
        let picked = select_deck_list_branches(card_id, &filters, &deck)?;
        let out: Vec<DynamicRelatedBranchVM> = branches
            .iter()
            .zip(picked)
            .map(|(b, cards)| DynamicRelatedBranchVM {
                label: b.label.clone(),
                cards: lite(cards),
                pool_source: None,
                unknown_count: None,
            })
            .collect();
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Drawpool,
            title_key,
            cards: out.first().map(|b| b.cards.clone()).unwrap_or_default(),
            branches: Some(out),
            ..DynamicRelatedVM::default()
        })
    }

    /// 己方起始卡组里的每种牌和张数：导入卡组的起始张数（`DeckEntry::initial`），不随抽牌、洗入变化。
    /// 「如果你的套牌里没有相同的牌 / 没有法术牌」（[`Tracker::deck_condition_for`] 的 `startDeck`）与
    /// 「起始随从的总消耗」（威拉诺兹，`condition_hints`）共用这一份清单，两处口径不会再分叉。
    ///
    /// 卡组没导入、模型不可靠（导入的可能不是这副）或有卡库查不到的牌时，起始卡组拿不准，返回 `None`（U-7）。
    /// 卡组带组卡时并入牌库的备牌区（Commander Beatrix `JAIL_397` 的 10 张复制，`deckModel.json` 的 merge）时也返回
    /// `None`：`deckModel.json` 按 wiki 记「不算初始卡组」，而 zhCN 卡文写的是「十张复制会加入你的套牌」，
    /// 条件卡文又恰好用「套牌」指起始卡组，两种读法都成立；真机验收记录里没有带 Beatrix 的对局（R12 预审 G3-B1），
    /// 拿到证据前不猜。
    pub(super) fn my_start_deck_copies(&self) -> Option<Vec<(CardData, i64)>> {
        if !self.my_related_deck_reliable() || self.has_merged_sideboard() {
            return None;
        }
        let mut out: IndexMap<String, (CardData, i64)> = IndexMap::new();
        for e in self.deck.entries().values().filter(|e| e.initial > 0) {
            let card = self.cards.get_by_dbf(e.dbf_id)?;
            out.entry(card.id.clone())
                .or_insert_with(|| (card.clone(), 0))
                .1 += e.initial;
        }
        Some(out.into_values().collect())
    }

    /// 卡组码里有「组卡时并入牌库」的备牌区（`deckModel.json` 的 merge，Commander Beatrix），且真选了牌。
    fn has_merged_sideboard(&self) -> bool {
        self.sideboards.iter().any(|(owner, parts)| {
            parts.values().any(|n| *n > 0)
                && matches!(
                    self.sideboard_kind_of(*owner),
                    Some(SideboardKind::Merge { .. })
                )
        })
    }

    /// “如果你的牌库里没有 X”：牌库里让条件不成立的牌，空列表表示条件已满足。只看己方牌库；
    /// 牌库内容拿不准，或“没有中立牌”遇到卡库没有职业信息的牌时不出（U-7）；多职业牌按职业牌算（`card-support-questions.md` Q23 甲）。
    ///
    /// 过滤器带 `startDeck` 的（孤胆游侠雷诺 `WW_0700` 等 9 张「如果你的套牌里没有相同的牌」、妖术长官 `JAIL_806`
    /// 「如果你的套牌中没有法术牌」——enUS "If your deck started with no duplicates / spells"，R12 L3a）看的是
    /// **起始卡组**（[`Self::my_start_deck_copies`]，卡组带 Beatrix 的 merge 备牌区时不出）而不是当前牌库，
    /// 列表随之改用“起始卡组里的重复牌 / 法术”标题；条件已满足仍用 `pop.conditionMet`。
    /// 同段登记的手牌条件（本局 / 本回合 / 上回合 / 牌库张数 / 起始随从总消耗）走 [`Tracker::condition_hint_for`]。
    #[must_use]
    pub fn deck_condition_for(&self, card_id: &str, side: MatchSide) -> Option<DynamicRelatedVM> {
        if let Some(rule) = self.rules.hand_condition_of(card_id) {
            return self.condition_hint_for(card_id, rule, side);
        }
        let rule = self.rules.deck_condition_of(card_id)?;
        if side == MatchSide::Opp {
            return None;
        }
        let start_deck = rule.start_deck == Some(true);
        let filter = DrawPoolFilter {
            start_deck: None,
            ..rule.clone()
        };
        let deck = if start_deck {
            self.my_start_deck_copies()?
        } else {
            self.my_deck_copies()?
        };
        if filter.neutral.is_some()
            && deck
                .iter()
                .any(|(card, _)| neutral_of(&draw_pool_card_of(card)).is_none())
        {
            return None;
        }
        let cards = select_deck_list(card_id, &filter, &deck)?;
        let title_key = if cards.is_empty() {
            "pop.conditionMet"
        } else if start_deck {
            start_deck_condition_title(&filter)
        } else {
            "pop.conditionBlockers"
        };
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Drawpool,
            title_key: Some(title_key.to_owned()),
            cards: sort_gen_pool(cards).iter().map(CardData::to_lite).collect(),
            ..DynamicRelatedVM::default()
        })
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
            self.creator_copies_from_opponent(
                self.cs.history.my_hand_creator.get(eid).map(String::as_str),
            )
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

    /// 拼装（`card-support-questions.md` Q3，照 Firestone 19.3.2 `assemble-tooltip.ts`）：可拼装随从来自独立 CardDefs
    /// 事实表，格式合法与同名 Core 去重沿用收藏池。有观测统计时，主体是统计里见过的可拼装随从、组件是见过的组件
    /// （再过卡面上的组件条件），都按出现局数排；没有统计时主体按卡面条件、组件取全部可拼装随从。
    ///
    /// 三态同 [`resolve_deck_affect_related`]：职业还没识别、或没有统计又没有可靠卡面条件（拉基）时命中但隐藏（U-7）；
    /// 组件成员在补充事实上拿不准时同样隐藏（CDB-2）。
    fn assemble_related(&self, card_id: &str, side: MatchSide) -> Option<Option<DynamicRelatedVM>> {
        let table = self.rules.assemble()?;
        let rule = table.rule(card_id)?;
        let mut metadata = AssemblePoolVM {
            game_build: table.game_build.clone(),
            ..AssemblePoolVM::default()
        };
        let klass = self.class_of_player(self.related_player_id(side));
        if klass.is_none() {
            return Some(None);
        }
        let stats = self
            .cards
            .assemble_card_pool(card_id, self.assemble_mode(), klass.as_deref());
        if stats.is_none() && rule.unknown {
            return Some(None);
        }
        let format = self.constructed_format();
        let pool = |base: &GenPoolFilter| {
            let mut filter = base.clone();
            filter.ids = Some(table.components.keys().cloned().collect());
            if self
                .cards
                .collectible_pool_unknown(&filter, format, klass.as_deref())
                > 0
            {
                return None;
            }
            Some(
                self.cards
                    .collectible_pool(&filter, format, klass.as_deref())
                    .into_iter()
                    .filter(|c| table.components.contains_key(&c.id))
                    .collect::<Vec<_>>(),
            )
        };
        let (primary, secondary) = match &stats {
            Some(stats) => {
                let any_class = |base: &GenPoolFilter| GenPoolFilter {
                    any_class: Some(true),
                    ..base.clone()
                };
                let (Some(bodies), Some(parts)) = (
                    pool(&any_class(&GenPoolFilter::default())),
                    pool(&any_class(&rule.secondary)),
                ) else {
                    return Some(None);
                };
                (
                    ranked_by_games(bodies, &stats.bases),
                    ranked_by_games(parts, &stats.donors),
                )
            }
            None => {
                let (Some(bodies), Some(parts)) = (pool(&rule.primary), pool(&rule.secondary))
                else {
                    return Some(None);
                };
                let bodies = bodies
                    .into_iter()
                    .filter(|c| {
                        !rule.end_of_turn || table.components[&c.id].en[0].contains("At the end of")
                    })
                    .collect();
                (bodies, parts)
            }
        };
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
            unknown_count: None,
        })
        .collect();
        Some(Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            branches: Some(branches),
            assemble: Some(metadata),
            ..DynamicRelatedVM::default()
        }))
    }

    /// 拼装统计取哪一份（Firestone `assembleModeOf`）：竞技场、乱斗各自统计，其余都按构筑。
    fn assemble_mode(&self) -> AssembleMode {
        match self.cs.meta.game_type.as_deref() {
            Some("GT_ARENA") => AssembleMode::Arena,
            Some("GT_TAVERNBRAWL") => AssembleMode::Brawl,
            _ => AssembleMode::Constructed,
        }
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
            for b in branches {
                // 单支展不开就整支不出（不是整块隐藏）：另一支还能看
                let Some(raw) =
                    self.resolve_gen_pool_cards(card_id, &b.filter, klass, side, entity_id)
                else {
                    continue;
                };
                // 隐藏身份的牌拿不准是否属于这一支：整支不出（U-7）
                let branch_unknown = self.gen_pool_unknowns(&b.filter, side);
                if !branch_unknown.certainly_in(&b.filter) {
                    continue;
                }
                let cards = exclude_gen_pool_self(card_id, &b.filter, raw);
                out.push(DynamicRelatedBranchVM {
                    label: b.label.clone(),
                    cards: cards.iter().map(CardData::to_lite).collect(),
                    // 分支各有来源（`TIME_432` 我方 / 对手牌库），不能丢（IR-A2-07）
                    pool_source: b.filter.source.map(pool_source_of),
                    // 确定在这一支里的隐藏牌按支计：纠缠宿命的我方 / 对手牌库各自的背面牌归到各自的页签
                    unknown_count: branch_unknown.count(),
                });
            }
            let first = out.first()?.clone();
            // 只剩一支时整块的合计就是这一支的；多于一支时合计分不到某一支，不给（界面按支画背面牌）
            let unknown_count = match out.as_slice() {
                [single] => single.unknown_count,
                _ => None,
            };
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                cards: first.cards,
                pool_source: first.pool_source,
                branches: Some(out),
                unknown_count,
                ..DynamicRelatedVM::default()
            });
        }
        let raw = self.resolve_gen_pool_cards(card_id, filter, klass, side, entity_id)?;
        let unknown = self.gen_pool_unknowns(filter, side);
        if !unknown.certainly_in(filter) {
            return None;
        }
        let cards = exclude_gen_pool_self(card_id, filter, raw);
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            cards: cards.iter().map(CardData::to_lite).collect(),
            pool_source: filter.source.map(pool_source_of),
            unknown_count: unknown.count(),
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
        self.resolve_gen_pool_at(card_id, filter, klass, query_side, entity_id, true)
    }

    /// `root`：不在 `any` 子池里。Discover 的来源职业回退只在根上判空
    /// （HDT DiscoverPoolCard：整个基础池为空才回退），子池各自为空不回退。
    fn resolve_gen_pool_at(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        query_side: MatchSide,
        entity_id: Option<i64>,
        root: bool,
    ) -> Option<Vec<CardData>> {
        if self.battlecry_source_left_hand(filter, query_side, entity_id) {
            return None;
        }
        if let Some(relative) = &filter.relative_cost {
            let costs = self.relative_pool_costs(relative, query_side, entity_id)?;
            let mut base = filter.clone();
            base.relative_cost = None;
            let cards =
                self.resolve_gen_pool_at(card_id, &base, klass, query_side, entity_id, root)?;
            return super::relative_pools::restrict_costs(cards, costs, relative);
        }
        if let Some(state) = filter.cost_state {
            let mut resolved = filter.clone();
            let value = self.gen_pool_state_cost(card_id, state, query_side, entity_id)?;
            // 「可用的」类状态是上限（消耗 ≤ 值），其余是精确费用
            if state.is_upper_bound() {
                resolved.max_cost = Some(value);
            } else {
                resolved.cost = Some(value);
            }
            resolved.cost_state = None;
            return self
                .resolve_gen_pool_at(card_id, &resolved, klass, query_side, entity_id, root);
        }
        // 分支过滤器只能由 `gen_pool_related` 展开，递归到这里说明规则表写错了
        if filter.branches.as_deref().is_some_and(|b| !b.is_empty()) {
            return None;
        }
        if filter.uncast_spell_school == Some(true) {
            let schools = self.uncast_spell_schools(query_side)?;
            let mut base = filter.clone();
            base.uncast_spell_school = None;
            let mut cards =
                self.resolve_gen_pool_at(card_id, &base, klass, query_side, entity_id, root)?;
            // 在合法池上做上下文过滤，不把耗尽的派系展开成 any=[]（空 OR 会放宽）。
            cards.retain(|c| {
                c.card_type.as_deref() == Some("SPELL")
                    && c.spell_school
                        .as_deref()
                        .is_some_and(|school| schools.contains(&school))
            });
            return Some(cards);
        }
        if filter.unplayed_minion_type == Some(true) {
            let open = self.unplayed_minion_types(query_side)?;
            let mut base = filter.clone();
            base.unplayed_minion_type = None;
            let mut cards =
                self.resolve_gen_pool_at(card_id, &base, klass, query_side, entity_id, root)?;
            // ALL 类型恒入池；单 / 双类型随从有一种类型还能让计数增加就入池（HDT `MountainMap`）
            cards.retain(|c| {
                c.card_type.as_deref() == Some("MINION")
                    && c.races.as_deref().unwrap_or(&[]).iter().any(|race| {
                        let race = race.to_uppercase();
                        race == "ALL" || open.contains(&race.as_str())
                    })
            });
            return Some(cards);
        }
        if filter.any.as_deref().is_some_and(|a| !a.is_empty()) {
            let cards = self.any_gen_pool(card_id, filter, klass, query_side, entity_id)?;
            if root && cards.is_empty() && discover_class_fallback_applies(filter) {
                if let Some(klass) = self.discover_fallback_class(card_id, klass) {
                    return self.any_gen_pool(card_id, filter, Some(klass), query_side, entity_id);
                }
            }
            return Some(cards);
        }
        let cards = self.resolve_gen_pool_leaf(card_id, filter, klass, query_side, root)?;
        if self.observed_leaf_uncertain(card_id, filter, klass, query_side, &cards) {
            return None;
        }
        Some(cards)
    }

    /// 叶子池：`any` 与各类包装都已展开，按 `source` 取材。
    fn resolve_gen_pool_leaf(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        query_side: MatchSide,
        root: bool,
    ) -> Option<Vec<CardData>> {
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
                // 写了职业条件（幼虫“另一职业”、米米尔隆“本方职业 + 中立”）才逐张按职业筛，否则整集照列；
                // 职业未知时上方 `gen_pool_needs_klass` 已整块不出，不会把整集当确定候选列出来
                let class_bound = filter.exclude_player_class == Some(true)
                    || filter.class_only == Some(true)
                    || filter.player_class_or_neutral == Some(true)
                    || filter
                        .pool_classes
                        .as_deref()
                        .is_some_and(|c| !c.is_empty());
                let cards = ids
                    .iter()
                    .filter_map(|id| self.cards.get(id).cloned())
                    .filter(|c| {
                        !class_bound
                            || card_matches_gen_pool_class(&gen_pool_card_of(c), filter, klass)
                    })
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
            GenPoolSource::Hand => self.hand_gen_pool(filter, klass, source_side),
            // 缺口期间的触发 / 打出 / 施放没有记录，聚合集合不完整；时间线按缺口下限单独判定。
            GenPoolSource::SecretsTriggered => (!self.cs.play_timeline.has_gap()).then(|| {
                self.zone_pool_by_id(
                    self.cs
                        .history
                        .secret_triggers
                        .get(&self.related_player_id(source_side))
                        .into_iter()
                        .flat_map(|cards| cards.keys().map(String::as_str)),
                    filter,
                    klass,
                )
            }),
            GenPoolSource::Played | GenPoolSource::OppPlayed => {
                if filter.needs_play_timeline() {
                    return self.timeline_cards(source_side, card_id, filter, klass);
                }
                (!self.cs.play_timeline.has_gap()).then(|| {
                    self.zone_pool_by_id(
                        played_ids(self.related_played(source_side)),
                        filter,
                        klass,
                    )
                })
            }
            GenPoolSource::Cast | GenPoolSource::OppCast => {
                if filter.needs_play_timeline() {
                    return self.timeline_cards(source_side, card_id, filter, klass);
                }
                self.cast_gen_pool(card_id, filter, klass, source_side)
            }
            // 缺口期间的阵亡 / 弃牌同样没有记录（快照只补得出「断线前在场」的随从），墓地集合不完整（B1-1 → H-117）
            GenPoolSource::Died | GenPoolSource::OppDied => (!self.cs.play_timeline.has_gap())
                .then(|| {
                    self.grave_gen_pool(
                        self.related_grave(source_side),
                        filter,
                        klass,
                        GraveKind::Died,
                        query_side,
                    )
                }),
            GenPoolSource::Discarded => (!self.cs.play_timeline.has_gap()).then(|| {
                self.grave_gen_pool(
                    self.related_grave(source_side),
                    filter,
                    klass,
                    GraveKind::Discarded,
                    query_side,
                )
            }),
            GenPoolSource::StartingHand => self.starting_hand_gen_pool(filter, klass, source_side),
            GenPoolSource::OppClass | GenPoolSource::Collectible | GenPoolSource::Past => {
                self.class_gen_pool(card_id, filter, klass, source_side, root)
            }
        }
    }

    /// 起手池（R22 N2）：调度结束后的手牌，不含幸运币，含这张牌自己（`card-support-questions.md` “本轮已自行确定”）。
    /// 只看己方；调度还没结束、或起手里有身份始终未知的牌时不出（U-7）。
    fn starting_hand_gen_pool(
        &self,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        side: MatchSide,
    ) -> Option<Vec<CardData>> {
        let capture = &self.cs.mulligan_capture;
        if side == MatchSide::Opp || !capture.is_frozen() || capture.has_unknown_identity() {
            return None;
        }
        let hands = capture.hands()?;
        Some(self.zone_pool_by_id(hands.final_hand.iter().map(String::as_str), filter, klass))
    }

    /// `any` 子池的并集，相对过滤器施加在并集上。子池全部展不开（无卡组 /
    /// 职业未知）→ 隐藏，不显示空池（C-09）。
    fn any_gen_pool(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        query_side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<Vec<CardData>> {
        let mut seen: IndexMap<String, CardData> = IndexMap::new();
        let mut resolved = false;
        for sub in filter.any.iter().flatten() {
            let merged = filter.merged_for_any_branch(sub);
            let Some(part) =
                self.resolve_gen_pool_at(card_id, &merged, klass, query_side, entity_id, false)
            else {
                // 展不开的子池照常跳过；在补充事实上拿不准的子池让整个并集拿不准（CDB-2）
                if self.gen_pool_uncertain(card_id, &merged, klass, query_side) {
                    return None;
                }
                continue;
            };
            resolved = true;
            for c in part {
                seen.insert(c.id.clone(), c);
            }
        }
        resolved.then(|| sort_gen_pool(refine_died_gen_pool(seen.into_values().collect(), filter)))
    }

    /// 收藏 / 过去系列 / 对手职业池。
    fn class_gen_pool(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        source_side: MatchSide,
        root: bool,
    ) -> Option<Vec<CardData>> {
        let source = filter.source.unwrap_or(GenPoolSource::Collectible);
        let opp_klass;
        let pool_klass = if source == GenPoolSource::OppClass {
            opp_klass = self.class_of_player(self.related_player_id(source_side));
            // 对手职业未知：不猜 → 隐藏（C-09）
            opp_klass.as_deref()?
        } else {
            klass.unwrap_or_default()
        };
        let pool_klass = (!pool_klass.is_empty()).then_some(pool_klass);
        // 起始牌库看生成方：对手职业池的 `source_side` 是对手
        let gen_side = if source == GenPoolSource::OppClass {
            other_side(source_side)
        } else {
            source_side
        };
        let get_pool = |klass| {
            let cards = if source == GenPoolSource::Past {
                self.cards.past_pool(&filter.without_source(), klass)
            } else {
                let filter = filter.without_source();
                // 规则写死了赛制（具象炉石恒标准池）就不随对局；否则按当前对局的格式
                let format = match filter.format {
                    Some(GenPoolFormat::Standard) => CardPoolFormat::Standard,
                    Some(GenPoolFormat::Wild) => CardPoolFormat::Wild,
                    None => self.constructed_format(),
                };
                // 成员在补充事实上拿不准（CDB-2）：整块不出，也不当空池去回退
                (self.cards.collectible_pool_unknown(&filter, format, klass) == 0)
                    .then(|| self.cards.collectible_pool(&filter, format, klass))
            };
            cards.map(|cards| self.start_deck_admitted(cards, gen_side))
        };
        let cards = get_pool(pool_klass)?;
        if root && cards.is_empty() && discover_class_fallback_applies(filter) {
            if let Some(fallback) = self.discover_fallback_class(card_id, pool_klass) {
                return get_pool(Some(fallback));
            }
        }
        Some(cards)
    }

    /// 起始牌库同组（`card-support-questions.md` Q24，按 Firestone）：生成方起始牌库里没有同组的牌时，
    /// 克苏恩、迦拉克隆、灌注、兆示、星际派系的牌不进普通随机生成池；起始牌库未知时按生成方职业猜。
    fn start_deck_admitted(&self, mut cards: Vec<CardData>, side: MatchSide) -> Vec<CardData> {
        let Some(tables) = self.rules.start_deck() else {
            return cards;
        };
        let klass = self.class_of_player(self.related_player_id(side));
        let open = tables.open(self.start_deck(side).as_ref(), klass.as_deref());
        cards.retain(|c| tables.admits(&open, &c.id));
        cards
    }

    /// 生成方的起始牌库：我方取绑定卡组码的初始牌表（含并进主牌的备牌区）；对手只在用户导入了卡组码时知道。
    fn start_deck(&self, side: MatchSide) -> Option<StartDeck> {
        let entries: Vec<&super::model::DeckEntry> = match side {
            MatchSide::Me => self.deck.values().collect(),
            MatchSide::Opp if self.cs.history.opp_deck_imported => {
                self.cs.history.opp_deck.values().collect()
            }
            MatchSide::Opp => Vec::new(),
        };
        if entries.is_empty() {
            return None;
        }
        let mut deck = StartDeck::default();
        for entry in entries.into_iter().filter(|e| e.initial > 0) {
            match self.cards.get_by_dbf(entry.dbf_id) {
                Some(card) => {
                    deck.ids.insert(card.id.clone());
                }
                None => deck.unlisted = true,
            }
        }
        Some(deck)
    }

    /// Discover 的本职业池为空时改用来源卡的唯一职业（HDT DiscoverPoolCard）；
    /// 不猜中立牌的随机职业，与当前池职业相同时不回退。
    fn discover_fallback_class(&self, card_id: &str, klass: Option<&str>) -> Option<&str> {
        let card = self.cards.get_by_alias(card_id)?;
        let fallback = match card
            .classes
            .as_deref()
            .filter(|classes| !classes.is_empty())
        {
            Some([fallback]) => Some(fallback.as_str()),
            None => card.card_class.as_deref(),
            _ => None,
        };
        fallback.filter(|c| *c != "NEUTRAL" && Some(*c) != klass.filter(|k| !k.is_empty()))
    }

    /// 这张牌的补充事实未知（CDB-2）：卡面上没有补充标签不代表它没有。
    fn facts_unknown(&self, card: &CardData) -> bool {
        self.cards.mechanic_facts(&card.id) == MechanicFacts::Unknown
    }

    /// 对局内集合（打出 / 施放 / 手牌 / 牌库 / 墓地 / 奥秘触发 / 不在起始套牌）的叶子池在补充事实上拿不准（CDB-2）：
    /// 过滤器点名补充标签时，去掉这些条件与集合相对条件再取一次；多出来的未知牌、或带排除 / 相对条件时出现的任何未知牌，
    /// 在不在池里都说不准。收藏 / 过去系列 / 对手职业池由卡库按同一口径判。
    fn observed_leaf_uncertain(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        query_side: MatchSide,
        strict: &[CardData],
    ) -> bool {
        if !is_observed_leaf(filter) || !gen_pool_names_supplement(filter) {
            return false;
        }
        let relaxed = without_supplement_conditions(filter);
        let Some(loose) = self.resolve_gen_pool_leaf(card_id, &relaxed, klass, query_side, false)
        else {
            return true;
        };
        let any_unknown = filter
            .exclude_mechanic
            .as_deref()
            .is_some_and(is_supplement_mechanic)
            || gen_pool_has_set_keys(filter);
        loose
            .iter()
            .any(|c| self.facts_unknown(c) && (any_unknown || !strict.iter().any(|s| s.id == c.id)))
    }

    /// `any` 的一支展不开时，分清是展不开（照常跳过，C-09）还是在补充事实上拿不准（CDB-2）。外层包装（相对费用、
    /// 费用状态、未施放派系、未打出类型）只会再收窄结果，去掉后判更保守。
    /// 收藏 / 对手职业叶子不看过滤器是否点名补充标签：普通生成的隐含排除也取决于补充事实。
    fn gen_pool_uncertain(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        query_side: MatchSide,
    ) -> bool {
        if let Some(any) = filter.any.as_deref().filter(|a| !a.is_empty()) {
            return any.iter().any(|sub| {
                self.gen_pool_uncertain(
                    card_id,
                    &filter.merged_for_any_branch(sub),
                    klass,
                    query_side,
                )
            });
        }
        let leaf = GenPoolFilter {
            relative_cost: None,
            cost_state: None,
            uncast_spell_school: None,
            unplayed_minion_type: None,
            ..filter.clone()
        };
        if is_observed_leaf(&leaf) {
            return self
                .resolve_gen_pool_leaf(card_id, &leaf, klass, query_side, false)
                .is_some_and(|strict| {
                    self.observed_leaf_uncertain(card_id, &leaf, klass, query_side, &strict)
                });
        }
        let source = leaf.source.unwrap_or(GenPoolSource::Collectible);
        if source != GenPoolSource::OppClass && klass.is_none() && gen_pool_needs_klass(&leaf) {
            return false;
        }
        if source == GenPoolSource::Past {
            // 过去池只在系列范围未知或有牌补充事实未知时展不开；狂野收藏池按卡名扣掉已确定的同名牌，判不出这里的未知
            return self
                .cards
                .past_pool(&leaf.without_source(), klass.filter(|k| !k.is_empty()))
                .is_none();
        }
        if leaf.ids.as_deref().is_some_and(|ids| !ids.is_empty()) {
            return false;
        }
        let opp_klass = (source == GenPoolSource::OppClass).then(|| {
            self.class_of_player(self.related_player_id(relative_source_side(source, query_side)))
        });
        let pool_klass = match &opp_klass {
            Some(None) => return false,
            Some(Some(k)) => Some(k.as_str()),
            None => klass,
        };
        self.cards.collectible_pool_unknown(
            &leaf.without_source(),
            self.constructed_format(),
            pool_klass.filter(|k| !k.is_empty()),
        ) > 0
    }

    /// 本局成功施放的法术集合（不含被反制的打出）。
    fn cast_gen_pool(
        &self,
        card_id: &str,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        source_side: MatchSide,
    ) -> Option<Vec<CardData>> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let (played, countered, unconfirmed) = if source_side == MatchSide::Me {
            (
                &self.cs.played.mine,
                &self.cs.history.countered_played.mine,
                &self.cs.history.unconfirmed_spells.mine,
            )
        } else {
            (
                &self.cs.played.opp,
                &self.cs.history.countered_played.opp,
                &self.cs.history.unconfirmed_spells.opp,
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
        let ids = played.iter().filter_map(|(id, _)| {
            (successful(id) > 0
                && self
                    .cards
                    .get_by_alias(id)
                    .is_some_and(|c| c.card_type.as_deref() == Some("SPELL")))
            .then_some(id.as_str())
        });
        Some(self.zone_pool_by_id(ids, filter, klass))
    }

    /// 本局尚未成功施放的七种派系。历史有缺口，或待结算的施法可能消耗一个
    /// 仍未施放的派系（卡库查不到的牌派系未知）时无从判定。
    fn uncast_spell_schools(&self, side: MatchSide) -> Option<Vec<&'static str>> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let (schools, unconfirmed) = match side {
            MatchSide::Me => (
                &self.cs.history.spell_schools.mine,
                &self.cs.history.unconfirmed_spells.mine,
            ),
            MatchSide::Opp => (
                &self.cs.history.spell_schools.opp,
                &self.cs.history.unconfirmed_spells.opp,
            ),
        };
        let uncast: Vec<&'static str> = UNCAST_SPELL_SCHOOLS
            .into_iter()
            .filter(|school| schools.get(*school).copied().unwrap_or(0) <= 0)
            .collect();
        let pending = unconfirmed.iter().any(|(id, count)| {
            *count > 0
                && self.cards.get_by_alias(id).is_none_or(|card| {
                    card.spell_school
                        .as_deref()
                        .is_some_and(|school| uncast.contains(&school))
                })
        });
        (!pending).then_some(uncast)
    }

    /// 本局还能让“不同随从类型”数增加的类型（`card-support-questions.md` Q19，与万灵节计数同一套最大匹配）。
    /// 打出历史有缺口、或有打出的牌卡库查不到时无从判定。
    fn unplayed_minion_types(&self, side: MatchSide) -> Option<Vec<&'static str>> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let (played, countered) = match side {
            MatchSide::Me => (&self.cs.played.mine, &self.cs.history.countered_played.mine),
            MatchSide::Opp => (&self.cs.played.opp, &self.cs.history.countered_played.opp),
        };
        super::counters::open_minion_types(played, countered, self.cards.as_ref())
    }

    /// 战吼专属的状态费用 / 相对费用池（`battlecryOnly: true`）只对还在手里的来源实体成立：来源离手后战吼
    /// 已经结算（在场 / 阵亡 / 成了英雄），当前的手牌数 / 攻击 / 武器 / 同伴费用都不再是当时的输入，照
    /// `RemainingMana` 分支的口径不出（B1-2 / H-118）。不带实体的查询（卡组列表 / 发现候选）按“若现在打出”
    /// 预览，不受影响；亡语 / 持续效果会再读状态的牌（`battlecryOnly: false` 或不写）也不受影响。
    fn battlecry_source_left_hand(
        &self,
        filter: &GenPoolFilter,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> bool {
        if filter.battlecry_only != Some(true)
            || (filter.cost_state.is_none() && filter.relative_cost.is_none())
        {
            return false;
        }
        let Some(entity) = entity_id else {
            return false;
        };
        let in_hand = match side {
            MatchSide::Me => self.cs.my_hand.contains_key(&entity),
            MatchSide::Opp => self.cs.opp_hand.contains_key(&entity),
        };
        !in_hand
    }

    /// 某方当前剩余法力 = `RESOURCES` + `TEMP_RESOURCES` − `RESOURCES_USED`；三项任一没观测到就是未知（`None`），
    /// 不拿 0 补（重连 / 中途接入后的玩家标签由全量快照重发，等它）。
    fn remaining_mana_of(&self, player: i64) -> Option<i64> {
        self.cs
            .mana
            .get(&player)?
            .checked_add(*self.cs.temp_mana.get(&player)?)?
            .checked_sub(*self.cs.mana_used.get(&player)?)
    }

    fn gen_pool_state_cost(
        &self,
        card_id: &str,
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
            // 「可用的」上限（`card-support-questions.md` Q9 / r12；Firestone 19.3.2 frantic-forger.ts）：
            // 剩余法力 − 造假者自身费用，最低 0（`Math.max(0, manaLeft - forgerCost)`）；剩余法力未知时不猜。
            GenPoolCostState::RemainingManaAfterSource => {
                let remaining = self.remaining_mana_of(player)?;
                // 来源费用：指定实体的当前费用，否则查询卡的印刷费用（Firestone 同样回退到卡库费用）
                let source_cost = entity_id
                    .and_then(|entity| self.cs.entity_cost.get(&entity).copied())
                    .or_else(|| self.cards.get_by_alias(card_id).map(|c| c.cost))?;
                // 造假者只在手里时才有「打出后剩多少」可算
                let entity = entity_id?;
                let in_hand = match side {
                    MatchSide::Me => self.cs.my_hand.contains_key(&entity),
                    MatchSide::Opp => self.cs.opp_hand.contains_key(&entity),
                };
                if !in_hand {
                    return None;
                }
                Some(remaining.saturating_sub(source_cost).max(0))
            }
            // 月亮的祝福（Firestone 19.3.2 blessing-of-the-moon.ts）：`manaLeft − heroPowerCost + imbueLevel`，
            // **不钳零**——技能付不起时上限为负、池为空，整块不出，不列 0 费牧师牌（D-57 预审 G1-L1b-1）。
            // 技能费用读在场英雄技能实体的当前 `COST`（`hero_power_entity` → `entity_cost`），不退回印刷费 2：
            // 技能被改费时印刷费推出的上限是猜的（U-7）；没有在场技能 / 它的费用未知 → 不出。
            // 灌注层数缺省 0：`IMBUES_THIS_GAME` 是玩家标签，开局 / 重连全量快照都会给出，没给就是 0 层。
            GenPoolCostState::HeroPowerManaWithImbue => {
                let hero_power = *self.cs.hero_power_entity.get(&player)?;
                // 指名了别的实体（不是在场的那只技能）不出；指名在场技能本身照常
                if entity_id.is_some_and(|entity| entity != hero_power) {
                    return None;
                }
                let hero_power_cost = *self.cs.entity_cost.get(&hero_power)?;
                let imbue = self.cs.imbue.get(&player).copied().unwrap_or(0);
                let bound = self
                    .remaining_mana_of(player)?
                    .checked_sub(hero_power_cost)?
                    .checked_add(imbue)?;
                (bound >= 0).then_some(bound)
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
                        MatchSide::Me if self.cs.counts.hand_known.mine => self.cs.counts.hand.mine,
                        MatchSide::Opp if self.cs.counts.hand_known.opp => self.cs.counts.hand.opp,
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
    ///
    /// 机制条件（`mechanic` / `excludeMechanic`）按印刷机制判，两处例外（H-119）：拼装实体按
    /// 有效半段合成（[`Self::assembled_hand_mechanics`]）；机制**读不出**的实体——拼装半段判不出，
    /// 或挂着已知会赋予该机制的附魔（[`Self::granted_mechanic_hosts`]）——只要机制之外的条件
    /// 没把它排除，就 `None` 整块不出：残缺的清单会被读成完整的（U-7）。其它条件已排除的
    /// （剃刀野猪的 ≤3 费池里一张 7 费的拼装随从）机制怎样都进不了池，不影响。
    fn hand_gen_pool(
        &self,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        side: MatchSide,
    ) -> Option<Vec<CardData>> {
        let reads_mechanics = gen_pool_mechanic_keys(filter).next().is_some();
        let granted_hosts = if reads_mechanics {
            self.granted_mechanic_hosts(filter, side)
        } else {
            Vec::new()
        };
        let mut current = Vec::new();
        for (eid, card) in self.related_hand_entries(filter, side) {
            let Some(mut card) = card else { continue };
            if reads_mechanics {
                let mechanics = if granted_hosts.contains(&eid) {
                    HandMechanics::Unknown
                } else {
                    self.assembled_hand_mechanics(eid, &card)
                };
                match mechanics {
                    HandMechanics::Printed => {}
                    HandMechanics::Assembled(mechanics) => card.mechanics = mechanics,
                    HandMechanics::Unknown => {
                        let rest = GenPoolFilter {
                            mechanic: None,
                            mechanics: None,
                            exclude_mechanic: None,
                            ..filter.clone()
                        };
                        if zone_matches_gen_pool(&card, &rest, klass) {
                            return None;
                        }
                        continue;
                    }
                }
            }
            if zone_matches_gen_pool(&card, filter, klass) {
                current.push(card);
            }
        }
        let mut seen = IndexMap::new();
        for c in refine_died_gen_pool(current, filter) {
            if let Some(base) = self.cards.get_by_alias(&c.id) {
                seen.insert(base.id.clone(), base.clone());
            }
        }
        Some(sort_gen_pool(seen.into_values().collect()))
    }

    /// 拼装实体在手牌池里的机制（H-119 (a)，Firestone `getProcessedCard` 的拼装分支）。
    ///
    /// 拼装随从的关键词全在前半（触发半段）：Firestone 参考数据里 314 张拼装组件的 `assembleHalves`
    /// 逐张核过，`DEATHRATTLE` 等关键词机制在且只在 `first.mechanics`，后半只有效果描述标签
    /// （`DEAL_DAMAGE` / `DISCOVER`…）与效果文本顺带提到的关键词。所以有效前半来自哪张卡，实体就按
    /// 那张卡的印刷机制判；后半来源卡自己是亡语随从不算（实体只拿了它的效果）。
    ///
    /// 两个半段任一判不出（捐献半段的 dbf 在卡库里查不到，或半段值不是 0 / dbf）→ `Unknown`：
    /// 不把这张实体按印刷机制混进池里，调用方让整块不出。这里不读实体标签：没有样本证明拼装随从在手时会同步关键词标签。
    fn assembled_hand_mechanics(&self, entity_id: i64, card: &CardData) -> HandMechanics {
        let Some(halves) = self.assembled_halves(entity_id) else {
            return HandMechanics::Printed;
        };
        let mut sources = halves.into_iter().map(|dbf| match Half::of(dbf) {
            Half::Own => Some(card),
            Half::Dbf(dbf) => self.cards.get_by_dbf(dbf),
            Half::Open | Half::Invalid => None,
        });
        let trigger = sources.next().flatten();
        let effect = sources.next().flatten();
        match (trigger, effect) {
            (Some(trigger), Some(_)) => HandMechanics::Assembled(trigger.mechanics.clone()),
            _ => HandMechanics::Unknown,
        }
    }

    /// 这一侧手里挂着「已知会赋予该机制」的附魔的实体（H-119 (b)）：龙骑士塔瑞萨 `DRG_235e`
    /// 给手牌里的龙挂上亡语、瓦兰奈尔 `LOOT_500e` 给手牌里的随从挂上亡语——那张牌印刷上没有
    /// 亡语，按印刷筛的手牌池会漏列。HDT / Firestone 都漏，也没有样本证明手牌实体会同步
    /// `DEATHRATTLE` 标签，所以不读标签、不猜：这些实体的机制按读不出处理（[`Self::hand_gen_pool`]）。
    /// 附魔表取 `deckAffect.json` 的 `grantedMechanics`；宿主已离手（打出后附魔跟到场上）不算。
    fn granted_mechanic_hosts(&self, filter: &GenPoolFilter, side: MatchSide) -> Vec<i64> {
        let in_hand = |eid: &i64| match side {
            MatchSide::Me => self.cs.my_hand.contains_key(eid),
            MatchSide::Opp => self.cs.opp_hand.contains_key(eid),
        };
        self.cs
            .ench_parent
            .iter()
            .filter(|(ench, parent)| {
                in_hand(parent)
                    && self.cs.ench_cards.get(*ench).is_some_and(|id| {
                        gen_pool_mechanic_keys(filter)
                            .any(|mechanic| self.rules.enchantment_grants_mechanic(id, mechanic))
                    })
            })
            .map(|(_, parent)| *parent)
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
            MatchSide::Me => self.cs.counts.hand.mine.max(self.cs.my_hand.len() as i64),
            MatchSide::Opp => self.cs.counts.hand.opp.max(self.cs.opp_hand.len() as i64),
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
                .history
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
        let timeline = &self.cs.play_timeline;
        let complete = match (filter.played_this_turn, last_turn) {
            (Some(true), _) => timeline.turn_complete(casts, turn),
            (_, Some(last)) => timeline.turn_complete(casts, last),
            _ => timeline.complete(casts),
        };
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
                    PlayTarget::Character { controller, .. } if owner > 0 => {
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

    /// TS `tessOracle`：重放本局查询控制方打出的其他职业牌。职业未知则整块隐藏；重连 / 中途接入的缺口期间
    /// 打出的牌没有记录，打出集合不完整，同样整块不出（复审 B1-1 → H-117）。
    fn tess_oracle(&self, side: MatchSide) -> Option<DynamicRelatedVM> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let my_klass = self.class_of_player(self.related_player_id(side))?;
        let vm = tess_oracle_cards(self.related_played(side), &my_klass, &*self.cards);
        // 卡库没有职业信息的牌拿不准是不是他职业：有就整块不出（U-7）
        vm.unknown_count.is_none().then_some(vm)
    }

    /// TS `mixtapeOracle`：发现本局对手打出过的牌。缺口期间对手的打出没有记录，整块不出（B1-1 → H-117）。
    fn mixtape_oracle(&self, side: MatchSide) -> Option<DynamicRelatedVM> {
        (!self.cs.play_timeline.has_gap())
            .then(|| mixtape_oracle_cards(self.related_played(other_side(side)), &*self.cards))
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
    fn assembled_effect_half(&self, entity_id: i64) -> Half {
        self.assembled_halves(entity_id)
            .map_or(Half::Own, |[_, effect]| Half::of(effect))
    }

    /// 效果半段非法时这张牌的身份拿不准，持有记录不出。
    fn held3_entity_history(&self, entity_id: i64, want: &str) -> Option<&[String]> {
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

    /// TS `fizzleOracle`。
    fn fizzle_oracle(&self) -> Option<DynamicRelatedVM> {
        let ids = match &self.cs.fizzle_snapshot {
            Some(ids) => ids.clone(),
            // 打出前的预览：手牌里有身份为空的实体时，预览会少掉它们（U-7）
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

    /// TS `macawOracle`。「上一个战吼」是「最后一张」语义：重连 / 中途接入的缺口期间可能打出过别的战吼，
    /// 缺口之后没有再观测到记下的那张打出时拿不准，整块不出（B1-1 块外线索 → H-117；口径同
    /// [`Self::timeline_cards`] 的 `lastPlayed`——缺口之后的记录可以重新确定「最后一张」）。
    fn macaw_oracle(&self) -> Option<DynamicRelatedVM> {
        let last = self.cs.last_battlecry_card_id.as_deref();
        if self.cs.play_timeline.has_gap()
            && !last.is_some_and(|last| {
                self.cs
                    .play_timeline
                    .records(false)
                    .any(|(play, _)| play.side == MatchSide::Me && play.card_id == last)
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
    /// 第十二轮第 11 族（锐目侦察兵的牌库顶，表 `LOOKOUT_IDS`）也从这里走。
    fn q8_history_related(
        &self,
        card_id: &str,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<Option<DynamicRelatedVM>> {
        if self
            .rules
            .counter_table_contains(super::rules_api::CounterTable::LookoutIds, card_id)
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

    fn q8_reborn_pool(&self, side: MatchSide) -> Option<Vec<CardData>> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let pid = self.related_player_id(side);
        let mut seen = std::collections::HashSet::new();
        let mut cards = Vec::new();
        for (controller, card_id) in self.cs.has_been_reborn.values() {
            if *controller != pid || !seen.insert(strip_set_prefix(card_id).to_owned()) {
                continue;
            }
            if let Some(card) = self.cards.get_by_alias(card_id).cloned() {
                cards.push(card);
            }
        }
        Some(sort_gen_pool(cards))
    }

    fn q8_nightmare_pool(&self, side: MatchSide, entity_id: Option<i64>) -> Option<Vec<CardData>> {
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

    fn q8_starship_pool(&self, side: MatchSide) -> Option<Vec<CardData>> {
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let pid = self.related_player_id(side);
        let mut cards = Vec::new();
        for launch in &self.cs.history.starships_launched {
            if launch.controller != pid {
                continue;
            }
            // 有部件卡号未知的那次发射：其余部件不能当完整清单，整块不出（U-7，同缺口）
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

    /// 第十二轮第 9 / 13 族（`card-support-questions.md` Q27）：悬停场上的饥饿古树 `EDR_494` 列它吃过的
    /// 随从、悬停霜之哀伤 `RLK_086` / `CORE_RLK_086` 列它杀过的随从——都是「宿主实体 → 挂着的附魔 →
    /// `TAG_SCRIPT_DATA_NUM_1` → 被吃 / 被杀实体 → 卡号」。形状同 [`Self::q8_history_related`]：
    /// `None` = 不是这两张；`Some(None)` = 是，但没给宿主实体、某件附魔反查不到或此刻没东西，整块不出。
    /// 两边都查（对手侧的被吃随从若日志不揭示，反查不到就不出）。
    fn r12_enchant_link_related(
        &self,
        card_id: &str,
        entity_id: Option<i64>,
    ) -> Option<Option<DynamicRelatedVM>> {
        // 霜之哀伤的附魔沿用旧版 `ICC_314t1e`（Trapped Soul），不是 `RLK_086e`
        let enchant = match strip_set_prefix(card_id) {
            "EDR_494" => "EDR_494e",
            "RLK_086" => "ICC_314t1e",
            _ => return None,
        };
        // 候选按宿主实体算；没有实体（卡组列表 / 不带实体的入口）分不清哪一棵 / 哪一把，不猜（U-7）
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

    /// 按宿主收集附魔并经 `TAG_SCRIPT_DATA_NUM_1` 反查实体卡号：`ench_parent == host` 且
    /// `ench_cards == enchant_card_id` 的附魔，各取 `script_data_num1` 指向的实体，再从 `grave_entity_cards`
    /// 取卡号。按附魔首次挂上的顺序、不去重。两张表只在附魔进墓地（`ENCHANTMENT → GRAVEYARD`）或 `ATTACHED`
    /// 清零时删（`detach_enchant`），附魔去 `SETASIDE` / `REMOVEDFROMGAME` 不删——所以「留下的就是仍挂在
    /// 宿主上的」只是近似，对 Firestone `ZONE == PLAY` 的判定是近似而非等价（D-57 预审 L4c-1）；霜之哀伤
    /// 「附魔离场即不算」覆盖的是进墓地这条常见路径。
    /// 任一附魔缺 `NUM_1` 或反查不到卡号 → 整块 `None`（U-7，同 H-88 口径：不把残缺清单当完整）。
    fn enchant_linked_cards(&self, host_entity: i64, enchant_card_id: &str) -> Option<Vec<String>> {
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

    /// 第十二轮第 6 项（G 衍生 17 族第 11 / 12 / 14 / 16）：实体关联标签指向的那一张牌。
    /// `None` = 不是这几张；`Some(None)` = 是，但没有实体 / 实体没带标签 / 卡库解析不到，整块不出
    /// （U-7：Firestone 对缺标签的锤子退回「任意法术」池，这里不按卡文猜）。
    /// 关联随实体走、不看控制方：实体与查询方的归属由详情入口校验（`detail_entity_matches`），这里不按同名卡猜实体。
    fn entity_link_related(
        &self,
        card_id: &str,
        entity_id: Option<i64>,
    ) -> Option<Option<DynamicRelatedVM>> {
        let card = match strip_set_prefix(card_id) {
            // 1078：锤子要施放的法术 / 蛋要孵化的随从 / 学徒要施放的法术（值 = 关联牌 dbfId）
            "BE_055t" | "EDR_454t" | "TIME_704t" => entity_id
                .and_then(|entity| self.cs.linked_dbf.get(&entity))
                .and_then(|dbf| self.cards.get_by_dbf(*dbf)),
            // 4：光环要重放的那张牌的实体 → 卡号（查不到不猜）
            "EDR_259e1" => entity_id
                .and_then(|entity| self.cs.linked_entity.get(&entity))
                .and_then(|target| self.linked_entity_card_id(*target))
                .and_then(|id| self.cards.get_by_alias(&id)),
            _ => return None,
        };
        Some(card.map(|card| DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some("pop.linkedCard".to_owned()),
            cards: vec![card.to_lite()],
            ..DynamicRelatedVM::default()
        }))
    }

    /// `TAG_SCRIPT_DATA_ENT_1` 指向的实体 → 卡号：先查牌库 / 手牌的已知身份（`known_card_id_of_entity`），再查
    /// SETASIDE 里公开过身份的实体（乌索尔的光环指向的就是一张放在 SETASIDE 的法术复制）；都没有就 `None`（不猜）。
    fn linked_entity_card_id(&self, target: i64) -> Option<String> {
        Some(self.known_card_id_of_entity(target))
            .filter(|id| !id.is_empty())
            .or_else(|| self.cs.setaside_identity.get(&target).cloned())
    }

    /// 时间之沙 `TIME_EVENT_999t` 创建进对手手里的牌：只有带 `SHATTERED=1`（4240）的才给候选，没带的不给
    /// （U-7，第十二轮第 6 项第 17 族）。门槛照 Firestone 19.3.2
    /// `libs/game-state/src/lib/services/cards/sands-of-time-token.ts`：`publicCreator: true`（创建者公开），
    /// `guessInfo` 先查创建出来的牌带不带 `SHATTERED === 1`（`options.tags` 或 `card.tags`），没带直接回 `null`，
    /// 带了才按「当前职业的法术」给候选。Firestone 源码没有写这道门槛的理由，这里只照搬门槛、不替它补理由。
    /// 其它创建者不设门槛。
    pub(super) fn created_candidates_allowed(&self, entity_id: i64, creator: Option<&str>) -> bool {
        creator.is_none_or(|creator| strip_set_prefix(creator) != "TIME_EVENT_999t")
            || self.shattered_gate(entity_id)
    }

    /// 实体是否带 `SHATTERED=1`（4240）：时间之沙创建的牌出候选前先过这道门槛。
    pub(super) fn shattered_gate(&self, entity_id: i64) -> bool {
        self.cs.shattered.contains(&entity_id)
    }

    /// 第十二轮第 11 族：锐目侦察兵（表 `LOOKOUT_IDS`，`EDR_950`）「（我知道它的名字！）」——侦察兵在我方手里且
    /// `USE_ALTERNATE_CARD_TEXT = 1` 时，客户端把下一张将抽到的牌的 dbfId 写在它的 `TAG_SCRIPT_DATA_NUM_6`
    /// → 单张候选「牌库顶」。给了实体就只看那一张侦察兵；没给（卡组行）看手里全部侦察兵，它们说法一致才出。
    /// 955 回 0、侦察兵离手（打出后抽牌由正常抽牌消化）就不再知道；对手侧实体隐藏、`NUM_6` 不公开 → 不出（U-7）。
    fn lookout_deck_top(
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
                .counter_table_contains(super::rules_api::CounterTable::LookoutIds, id)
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
    /// 拿不准就不出（U-7）：历史有缺口（重连 / 中途接入——断线期间的升级没看到，累计档位说不准）、账里有查不到加价的卡、
    /// 查询方未知。对手侧同一本账但缺省**不加查询卡的偏移**：对手的升级牌一般只在打出后才看得见、那次已经记进账里，
    /// 再加偏移会多算一档（Firestone 19.3.2 `animal-companion.ts` 同口径：我方当前费用 + 偏移、对手当前费用）；
    /// 只有查询的是**还在对手手里、身份已知**的那张（`queried_in_opp_hand`，如弹回手的雷象）才加偏移——它还没打出
    /// （复审 H-164 ①）。
    pub(super) fn animal_companion_target_cost(
        &self,
        side: MatchSide,
        offset: i64,
        queried_in_opp_hand: bool,
    ) -> Option<i64> {
        const BASE_COST: i64 = 3;
        const MAX_COST: i64 = 10;
        if self.cs.play_timeline.has_gap() {
            return None;
        }
        let player = self.related_player_id(side);
        if player <= 0 {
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
        let offset = if side == MatchSide::Me || queried_in_opp_hand {
            offset
        } else {
            0
        };
        Some(cost.min(MAX_COST).saturating_add(offset).min(MAX_COST))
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
        GenPoolSource::StartingHand => PoolSource::StartingHand,
    }
}

/// `uncastSpellSchool` 只看这七种派系；无派系法术不进池。
const UNCAST_SPELL_SCHOOLS: [&str; 7] =
    ["ARCANE", "FIRE", "FROST", "NATURE", "HOLY", "SHADOW", "FEL"];

/// 只有 Discover 的「玩家职业 + 中立」池在本职业为空时回退；随机生成、对手职业、
/// 不限职业、其他职业与固定职业池不回退。`any` 要求每个子池都符合。
fn discover_class_fallback_applies(filter: &GenPoolFilter) -> bool {
    matches!(
        filter.source.unwrap_or(GenPoolSource::Collectible),
        GenPoolSource::Collectible | GenPoolSource::Past
    ) && filter.exclude_self != Some(false)
        && filter.any_class != Some(true)
        && filter.exclude_player_class != Some(true)
        && filter
            .pool_classes
            .as_deref()
            .is_none_or(|classes| classes.is_empty())
        && filter
            .any
            .iter()
            .flatten()
            .all(|sub| discover_class_fallback_applies(&filter.merged_for_any_branch(sub)))
}

/// 叶子池取材于对局内集合（不是收藏 / 过去系列 / 对手职业池）。
fn is_observed_leaf(filter: &GenPoolFilter) -> bool {
    filter.not_in_initial_deck.is_some()
        || !matches!(
            filter.source.unwrap_or(GenPoolSource::Collectible),
            GenPoolSource::Collectible | GenPoolSource::Past | GenPoolSource::OppClass
        )
}

/// 手牌来源池里一张实体的机制从哪儿来（H-119，见 [`Tracker::hand_gen_pool`]）。
enum HandMechanics {
    /// 不是拼装实体：照印刷。
    Printed,
    /// 拼装实体，按有效前半来源卡的印刷机制。
    Assembled(Option<Vec<String>>),
    /// 读不出：拼装半段判不出，或挂着已知会赋予机制的附魔。其它条件没排除它就整块不出。
    Unknown,
}

/// 叶子过滤器读到的机制条件（`mechanic` / `excludeMechanic` / 任一命中的 `mechanics`）；`any` 在叶子之前已展开。
fn gen_pool_mechanic_keys(filter: &GenPoolFilter) -> impl Iterator<Item = &str> {
    filter
        .mechanic
        .iter()
        .chain(filter.exclude_mechanic.iter())
        .chain(filter.mechanics.iter().flatten())
        .map(String::as_str)
}

/// 过滤器（含 `any` 各支）点名补充标签（CDB-2）。
fn gen_pool_names_supplement(filter: &GenPoolFilter) -> bool {
    gen_pool_mechanic_keys(filter).any(is_supplement_mechanic)
        || filter.any.iter().flatten().any(gen_pool_names_supplement)
}

/// 去掉点名补充标签的条件，以及只能对整个匹配集合判定的相对条件，只留逐张就能判的。
fn without_supplement_conditions(filter: &GenPoolFilter) -> GenPoolFilter {
    let keep = |m: &Option<String>| m.clone().filter(|m| !is_supplement_mechanic(m));
    GenPoolFilter {
        mechanic: keep(&filter.mechanic),
        exclude_mechanic: keep(&filter.exclude_mechanic),
        // 任一命中的机制集只要含一个补充标签，整个集合都说不准，一并去掉
        mechanics: filter
            .mechanics
            .clone()
            .filter(|list| !list.iter().any(|m| is_supplement_mechanic(m))),
        highest_cost: None,
        highest_distinct: None,
        last_died: None,
        last_played: None,
        first_played: None,
        ..filter.clone()
    }
}

/// 只能对整个匹配集合判定的相对条件（最高费、最后阵亡 / 打出、第一张打出）。
fn gen_pool_has_set_keys(filter: &GenPoolFilter) -> bool {
    filter.highest_cost == Some(true)
        || filter.highest_distinct.is_some()
        || filter.last_died == Some(true)
        || filter.last_played == Some(true)
        || filter.first_played == Some(true)
}

/// Firestone `rankOptions`：只留统计里见过的牌（按精确卡号或剥 `CORE_` / `VAN_` 后的基础卡号查），按出现局数
/// 从多到少、同数按卡名；有局数时占比四舍五入到 0.1% 为 0 的不列。
fn ranked_by_games(cards: Vec<CardData>, games: &IndexMap<String, i64>) -> Vec<CardData> {
    let mut seen: Vec<(CardData, i64)> = cards
        .into_iter()
        .filter_map(|c| {
            let n = games
                .get(&c.id)
                .or_else(|| games.get(strip_set_prefix(&c.id)))
                .copied()?;
            Some((c, n))
        })
        .collect();
    let total = seen
        .iter()
        .fold(0_i64, |sum, (_, n)| sum.saturating_add(*n));
    if total > 0 {
        seen.retain(|(_, n)| n.saturating_mul(2000) >= total);
    }
    seen.sort_by(|(a, x), (b, y)| y.cmp(x).then_with(|| a.name.cmp(&b.name)));
    seen.into_iter().map(|(c, _)| c).collect()
}

/// `myPlayed` / `oppPlayed`（`cardId → 次数`）里张数为正的那些 id。
fn played_ids(played: &IndexMap<String, i64>) -> impl Iterator<Item = &str> {
    played
        .iter()
        .filter(|(_, n)| **n > 0)
        .map(|(id, _)| id.as_str())
}

/// 看起始卡组的条件卡列表非空时的标题（R12 L3a）：“没有重复的牌”列起始卡组里的重复牌，“没有法术牌”列起始卡组里的法术；
/// 别的条件退回通用的“让条件不成立的牌”。
fn start_deck_condition_title(filter: &DrawPoolFilter) -> &'static str {
    if filter.duplicates == Some(true) {
        "pop.conditionStartDupes"
    } else if filter.card_type.as_deref() == Some("SPELL") {
        "pop.conditionStartSpells"
    } else {
        "pop.conditionBlockers"
    }
}

#[cfg(test)]
mod tests {
    use indexmap::IndexMap;
    use serde_json::{json, Value};

    use crate::cards_db::{
        BgMinionPool, CardData, CardPoolFormat, CardsDb, MechanicFacts, RelatedGroups,
    };
    use crate::events::PowerEvent as E;
    use crate::log::power::PowerLogParser as P;
    use crate::rules::gen_pool::{card_matches_gen_pool, gen_pool_card_of, GenPoolFilter};
    use crate::rules::RuleSet;
    use crate::test_support::scenario::{cast_scenario, dealt, effect_parser, lines, power, ready};
    use crate::test_support::MapCardsDb;
    use crate::tracker::Tracker;
    use crate::types::{
        CardLiteVM,
        MatchSide::{self, Me},
    };

    fn card(id: &str, card_type: &str, class: &str) -> CardData {
        CardData {
            id: id.into(),
            name: id.into(),
            cost: 1,
            card_type: Some(card_type.into()),
            card_class: Some(class.into()),
            collectible: true,
            ..CardData::default()
        }
    }

    fn with(mut card: CardData, edit: impl FnOnce(&mut CardData)) -> CardData {
        edit(&mut card);
        card
    }

    fn mechanic(id: &str, card_type: &str, class: &str, mechanic: &str) -> CardData {
        with(card(id, card_type, class), |c| {
            c.mechanics = Some(vec![mechanic.into()]);
        })
    }

    fn school(id: &str, school: &str) -> CardData {
        with(card(id, "SPELL", "MAGE"), |c| {
            c.spell_school = Some(school.into());
        })
    }

    fn gen_pool(rules: Value) -> (&'static str, Value) {
        let doc = json!({ "schema": "hearthmate.rules.genPool/1", "manual": { "rules": rules } });
        ("genPool.json", doc)
    }

    /// 我方（1）战士、对手（2）法师，第 3 回合我方行动。
    fn tracker(cards: Vec<CardData>, files: &[(&str, Value)]) -> Tracker {
        tracker_with_unknown(cards, files, &[])
    }

    /// 同 [`tracker`]，`unknown` 里的牌补充事实未知（CDB-2）。
    fn tracker_with_unknown(
        cards: Vec<CardData>,
        files: &[(&str, Value)],
        unknown: &[&str],
    ) -> Tracker {
        tracker_on(Box::new(map_db(cards, unknown)), files)
    }

    fn map_db(cards: Vec<CardData>, unknown: &[&str]) -> MapCardsDb {
        let mut db = MapCardsDb::from_cards(cards.into_iter().zip(1000..).map(|(mut c, dbf)| {
            c.dbf_id = dbf;
            c
        }));
        db.gen_pool = true;
        db.unknown_facts = unknown.iter().map(|id| (*id).to_owned()).collect();
        db
    }

    fn tracker_on(db: Box<dyn CardsDb>, files: &[(&str, Value)]) -> Tracker {
        let texts: IndexMap<String, String> = files
            .iter()
            .map(|(file, doc)| ((*file).to_owned(), doc.to_string()))
            .collect();
        let rules = Box::new(RuleSet::from_texts(&texts));
        let mut t = ready(Tracker::new(db).with_rules(rules));
        for (pid, klass) in [(1, "WARRIOR"), (2, "MAGE")] {
            t.cs.heroes.insert(pid, format!("HERO_{pid}"));
            t.cs.hero_classes.insert(pid, klass.into());
        }
        t
    }

    fn ids(cards: Vec<CardLiteVM>) -> Vec<String> {
        let mut ids: Vec<_> = cards.into_iter().map(|c| c.card_id).collect();
        ids.sort();
        ids
    }

    fn pool(t: &Tracker, card_id: &str, side: MatchSide) -> Option<Vec<String>> {
        Some(ids(t.dynamic_related_for(card_id, side, None)?.cards))
    }

    fn branch(t: &Tracker, card_id: &str, label: &str) -> Option<Vec<String>> {
        let branches = t.dynamic_related_for(card_id, Me, None)?.branches?;
        Some(ids(branches.into_iter().find(|b| b.label == label)?.cards))
    }

    fn want(list: &[&str]) -> Option<Vec<String>> {
        Some(list.iter().map(|id| (*id).to_owned()).collect())
    }

    fn send(t: &mut Tracker, events: &[E]) {
        t.feed_power_events(events, false, true);
    }

    fn turn(t: &mut Tracker, turn: i64, current_player_id: i64) {
        send(
            t,
            &[E::Turn {
                turn,
                current_player_id,
            }],
        );
    }

    fn reconnect(t: &mut Tracker) {
        send(
            t,
            &[E::GameStart {
                synthesized: None,
                reconnect: Some(true),
                log_time: None,
            }],
        );
    }

    /// 解析器开到第 3 回合我方行动。开局、本地玩家与回合已由 [`ready`] 直接喂给 tracker（见
    /// [`tracker_on`]），这里只建解析器自己的实体表：`setup`（场景行）在开局发牌期解析，事件不喂 tracker。
    fn parser(setup: &str) -> P {
        let mut p = effect_parser();
        lines(
            &mut p,
            &format!("{setup}@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1"),
        );
        p
    }

    /// 场景行经解析器喂给 tracker（一批）。
    fn log(p: &mut P, t: &mut Tracker, text: &str) {
        power(p, t, text, usize::MAX);
    }

    /// `side` 方手里的牌（实体 `eid`、卡号 `card`）在自己的 PLAY 块里打出（HAND→PLAY，`being_played`），
    /// 经解析器喂给 tracker。
    fn play(p: &mut P, t: &mut Tracker, plays: &[(i64, &str, i64)]) {
        let text: Vec<String> = plays
            .iter()
            .map(|(eid, card, side)| {
                let card_type = t
                    .cards
                    .get(card)
                    .and_then(|c| c.card_type.clone())
                    .expect(card);
                format!(
                    "+{eid} {card}\n:t={card_type}\n:p={side}\n:z=HAND\n>PLAY {eid} 0\n@{eid} z=PLAY\n."
                )
            })
            .collect();
        log(p, t, &text.join("\n"));
    }

    /// `card-support-questions.md` Q8：克罗米的“本局打出过”要看打出记录，记录有缺口时整块不出。
    #[test]
    fn played_this_game_draw_pool_hides_after_a_history_gap() {
        let mut t = tracker(Vec::new(), &[]);
        let filter = crate::rules::pools::DrawPoolFilter {
            played_this_game: Some(true),
            ..Default::default()
        };
        assert_eq!(t.query_draw_pool("TIME_103", &filter), Some(Vec::new()));
        t.cs.play_timeline.mark_history_gap();
        assert_eq!(t.query_draw_pool("TIME_103", &filter), None);
    }

    /// `card-support-questions.md` Q8：对手的牌库通常拿不全，对手的克罗米不当抽牌池算，列对手本局打出过的牌
    /// （剥前缀去重，标题“本局已打出”，不管牌库里还有没有）；打出记录有缺口时整块不出。
    #[test]
    fn played_this_game_lists_the_opponent_plays() {
        let cards = vec![
            card("TIME_103", "MINION", "NEUTRAL"),
            card("X", "MINION", "MAGE"),
            card("CORE_X", "MINION", "MAGE"),
            card("Y", "SPELL", "MAGE"),
        ];
        let files = [(
            "poolRules.json",
            json!({ "schema": "hearthmate.rules.poolRules/1",
                "drawPool": { "rules": { "TIME_103": { "playedThisGame": true } } } }),
        )];
        let mut t = tracker(cards, &files);
        t.cs.played.opp.insert("X".into(), 1);
        t.cs.played.opp.insert("Y".into(), 2);
        t.cs.played.opp.insert("CORE_X".into(), 1);
        let vm = t
            .dynamic_related_for("TIME_103", MatchSide::Opp, None)
            .expect("应列出对手打出过的牌");
        assert_eq!(vm.kind, crate::types::DynamicRelatedKind::Genpool);
        assert_eq!(vm.pool_source, Some(crate::types::PoolSource::Played));
        assert_eq!(vm.title_key.as_deref(), Some("pop.genPoolPlayed"));
        let mut got: Vec<&str> = vm
            .cards
            .iter()
            .map(|c| crate::card_id::strip_set_prefix(&c.card_id))
            .collect();
        got.sort_unstable();
        assert_eq!(got, ["X", "Y"], "X 与 CORE_X 是同一张，只列一次");
        t.cs.play_timeline.mark_history_gap();
        assert_eq!(pool(&t, "TIME_103", MatchSide::Opp), None);
    }

    #[test]
    fn discover_class_fallback_judges_the_whole_any_pool() {
        let cards = vec![
            card("BAR_030", "MINION", "HUNTER"),
            with(card("N_BEAST", "MINION", "NEUTRAL"), |c| {
                c.races = Some(vec!["BEAST".into()]);
            }),
            mechanic("H_SECRET", "SPELL", "HUNTER", "SECRET"),
            card("W_WEAPON", "WEAPON", "WARRIOR"),
            card("H_KODO", "MINION", "HUNTER"),
            card("FIR_920", "SPELL", "ROGUE"),
            mechanic("R_COMBO", "MINION", "ROGUE", "COMBO"),
            mechanic("N_BATTLECRY", "MINION", "NEUTRAL", "BATTLECRY"),
            card("H_DISCOVER", "SPELL", "HUNTER"),
        ];
        let rules = gen_pool(json!({
            "BAR_030": { "any": [
                { "race": "BEAST", "type": "MINION" },
                { "mechanic": "SECRET", "type": "SPELL" },
                { "types": ["WEAPON"] }
            ] },
            "H_KODO": { "any": [{ "mechanic": "SECRET", "type": "SPELL" }, { "types": ["WEAPON"] }] },
            "FIR_920": { "type": "MINION", "any": [
                { "mechanic": "COMBO" }, { "mechanic": "BATTLECRY" }, { "mechanic": "STEALTH" }
            ] },
            "H_DISCOVER": { "mechanic": "SECRET", "type": "SPELL" }
        }));
        let mut t = tracker(cards, &[rules]);
        assert_eq!(pool(&t, "BAR_030", Me), want(&["N_BEAST", "W_WEAPON"]));
        assert_eq!(pool(&t, "H_KODO", Me), want(&["W_WEAPON"]));
        assert_eq!(
            pool(&t, "H_DISCOVER", Me),
            want(&["H_SECRET"]),
            "单池为空仍回退"
        );
        t.cs.hero_classes.insert(1, "MAGE".into());
        assert_eq!(pool(&t, "FIR_920", Me), want(&["N_BATTLECRY"]));
        assert_eq!(
            pool(&t, "H_KODO", Me),
            want(&["H_SECRET"]),
            "子池全空时整个 any 按来源职业重算"
        );
    }

    fn timeline_cards() -> Vec<CardData> {
        vec![
            school("F1", "FIRE"),
            school("F2", "FIRE"),
            school("N1", "NATURE"),
            card("M1", "MINION", "NEUTRAL"),
            card("M2", "MINION", "NEUTRAL"),
            card("MAGE_M", "MINION", "MAGE"),
            mechanic("SECRET_A", "SPELL", "HUNTER", "SECRET"),
        ]
    }

    fn timeline_tracker() -> Tracker {
        let rules = gen_pool(json!({
            "DAL_558": { "source": "cast", "anyClass": true, "playedThisTurn": true, "type": "SPELL" },
            "JAIL_500": { "source": "played", "anyClass": true, "playedThisTurn": true },
            "WW_053": { "source": "oppPlayed", "anyClass": true, "playedLastTurn": true, "excludeSelf": false },
            "VAC_333": { "source": "played", "excludePlayerClass": true, "lastPlayed": true },
            "CS3_005": { "source": "oppPlayed", "anyClass": true, "lastPlayed": true, "excludeSelf": false },
            "TTN_476": { "anyClass": true, "type": "SPELL", "uncastSpellSchool": true },
            "TRL_065": { "source": "cast", "anyClass": true, "type": "SPELL" },
            "OPP_PLAYED": { "source": "oppPlayed", "anyClass": true },
            "MIS_914": { "source": "secretsTriggered", "anyClass": true, "excludeSelf": false }
        }));
        tracker(timeline_cards(), &[rules])
    }

    #[test]
    fn turn_windows_reopen_after_the_gap_turn() {
        let mut t = timeline_tracker();
        let mut p = parser("");
        play(&mut p, &mut t, &[(10, "F1", 1)]);
        assert_eq!(pool(&t, "DAL_558", Me), want(&["F1"]));
        reconnect(&mut t);
        assert_eq!(pool(&t, "DAL_558", Me), None, "缺口回合尚未观测");
        turn(&mut t, 10, 1);
        // 回合处理把重连快照重放的回合号交给时间线（`PlayTimeline::observe_turn`）。
        t.cs.play_timeline.observe_turn(10);
        assert_eq!(
            pool(&t, "DAL_558", Me),
            None,
            "第 10 回合断线前的部分可能有施法"
        );
        turn(&mut t, 11, 2);
        play(&mut p, &mut t, &[(20, "M1", 2)]);
        turn(&mut t, 12, 1);
        assert_eq!(pool(&t, "WW_053", Me), want(&["M1"]));
        assert_eq!(pool(&t, "DAL_558", Me), want(&[]));
        play(&mut p, &mut t, &[(11, "F2", 1)]);
        assert_eq!(pool(&t, "DAL_558", Me), want(&["F2"]));
    }

    #[test]
    fn first_record_after_the_gap_bounds_the_gap_turn() {
        let mut t = timeline_tracker();
        let mut p = parser("");
        reconnect(&mut t);
        play(&mut p, &mut t, &[(10, "F1", 1)]);
        assert_eq!(pool(&t, "DAL_558", Me), None);
        turn(&mut t, 4, 2);
        turn(&mut t, 5, 1);
        assert_eq!(pool(&t, "DAL_558", Me), want(&[]));
        play(&mut p, &mut t, &[(11, "F2", 1)]);
        assert_eq!(pool(&t, "DAL_558", Me), want(&["F2"]));
    }

    #[test]
    fn overflow_only_hides_the_dropped_turns() {
        let mut t = timeline_tracker();
        let mut p = parser("");
        let limit = crate::tracker::constructed::MAX_PLAY_TIMELINE as i64;
        let plays: Vec<_> = (0..=limit).map(|n| (100 + n, "M1", 1)).collect();
        play(&mut p, &mut t, &plays);
        assert_eq!(pool(&t, "JAIL_500", Me), None);
        turn(&mut t, 4, 2);
        turn(&mut t, 5, 1);
        play(&mut p, &mut t, &[(600, "M2", 1)]);
        assert_eq!(pool(&t, "JAIL_500", Me), want(&["M2"]));
    }

    #[test]
    fn last_played_needs_a_hit_after_the_gap() {
        let mut t = timeline_tracker();
        let mut p = parser("");
        play(&mut p, &mut t, &[(10, "MAGE_M", 1), (20, "M1", 2)]);
        assert_eq!(pool(&t, "VAC_333", Me), want(&["MAGE_M"]));
        assert_eq!(pool(&t, "CS3_005", Me), want(&["M1"]));
        reconnect(&mut t);
        assert_eq!(pool(&t, "VAC_333", Me), None);
        assert_eq!(pool(&t, "CS3_005", Me), None);
        play(&mut p, &mut t, &[(21, "M2", 2)]);
        assert_eq!(pool(&t, "CS3_005", Me), want(&["M2"]));
    }

    #[test]
    fn history_gap_hides_aggregate_sets() {
        let mut t = timeline_tracker();
        let mut p = parser("");
        play(&mut p, &mut t, &[(10, "F1", 1), (20, "M1", 2)]);
        send(
            &mut t,
            &[E::SecretTriggered {
                entity_id: 30,
                card_id: "SECRET_A".into(),
                controller: 1,
                block_seq: 30,
                root_block_seq: 30,
            }],
        );
        let queries = [
            ("TTN_476", want(&["N1"])),
            ("TRL_065", want(&["F1"])),
            ("OPP_PLAYED", want(&["M1"])),
            ("MIS_914", want(&["SECRET_A"])),
        ];
        for (query, cards) in &queries {
            assert_eq!(&pool(&t, query, Me), cards, "{query}");
        }
        reconnect(&mut t);
        for (query, _) in &queries {
            assert_eq!(pool(&t, query, Me), None, "{query}");
        }
    }

    #[test]
    fn unconfirmed_casts_keep_uncast_schools_unknown() {
        let target = ["M", "1", "90"];
        let (mut t, mut p) = cast_scenario(timeline_tracker(), 1, "F1", &target, "", 1, false);
        assert_eq!(pool(&t, "TTN_476", Me), None);
        power(&mut p, &mut t, ".", 1);
        assert_eq!(pool(&t, "TTN_476", Me), want(&["N1"]));
        let open = |id: i64, card: &str| {
            format!(
                "+{id} {card}\n:t=S\n:p=1\n:z=HAND\n>PLAY {id} 0\n@{id} z=PLAY\n@{id} z=GRAVEYARD"
            )
        };
        power(&mut p, &mut t, &open(101, "F2"), 1);
        assert_eq!(
            pool(&t, "TTN_476", Me),
            want(&["N1"]),
            "火焰已施放，未结算的同派系法术改变不了结果"
        );
        power(&mut p, &mut t, &format!(".\n{}", open(102, "NEW_SPELL")), 1);
        assert_eq!(pool(&t, "TTN_476", Me), None, "卡库查不到的法术派系未知");
    }

    #[test]
    fn deck_pools_need_a_counted_reliable_deck_model() {
        let cards = vec![
            card("CATA_820", "SPELL", "HUNTER"),
            card("D_MIN", "MINION", "NEUTRAL"),
            card("D_SPELL", "SPELL", "NEUTRAL"),
            card("EDR_873", "MINION", "NEUTRAL"),
        ];
        let files = [
            gen_pool(json!({
                "CATA_820": { "branches": [
                    { "label": "deck", "filter": { "source": "deck", "type": "MINION", "excludeSelf": false } },
                    { "label": "hand", "filter": { "source": "hand", "type": "MINION", "excludeSelf": false } }
                ] },
                "MY_DECK": { "source": "deck", "anyClass": true, "excludeSelf": false },
                "OPP_DECK": { "source": "oppDeck", "anyClass": true }
            })),
            (
                "poolRules.json",
                json!({ "schema": "hearthmate.rules.poolRules/1",
                    "drawPool": { "rules": { "DRAW_X": { "type": "MINION" } } } }),
            ),
            (
                "deckModel.json",
                json!({ "schema": "hearthmate.rules.deckModel/1",
                    "taintOnPlay": { "EDR_873": "整副牌库变形" } }),
            ),
        ];
        let mut t = tracker(cards, &files);
        // 解析器的牌库张数与下面喂给 tracker 的最终张数一致（我方 3、对手 30），打出时它发出的张数才对得上。
        let decks: Vec<String> = (200..203)
            .map(|eid| format!("{eid}::1:DECK"))
            .chain((300..330).map(|eid| format!("{eid}::2:DECK")))
            .collect();
        let mut p = parser(&dealt(&decks.join(" ")));
        for (id, count) in [("D_MIN", 2), ("D_SPELL", 1)] {
            let dbf = t.cards.get(id).map(|c| c.dbf_id).expect(id);
            t.deck.add(dbf, count);
        }
        t.cs.created.insert("?".into(), 1);
        let unknown = |t: &Tracker, id: &str| {
            let vm = t.dynamic_related_for(id, Me, None)?;
            Some((ids(vm.cards), vm.unknown_count))
        };
        let deck = (vec!["D_MIN".to_owned(), "D_SPELL".to_owned()], Some(1));
        // 我方张数未观测时，可靠模型的未知牌就是隐藏洗入；对手的未知数只能由张数推出。
        assert_eq!(unknown(&t, "MY_DECK"), Some(deck.clone()));
        assert_eq!(pool(&t, "OPP_DECK", Me), None);
        let counts = |me: i64, opp: i64| -> IndexMap<String, i64> {
            [("1".to_owned(), me), ("2".to_owned(), opp)]
                .into_iter()
                .collect()
        };
        send(
            &mut t,
            &[E::Counts {
                hand: counts(0, 0),
                deck: counts(4, 30),
            }],
        );
        assert_eq!(unknown(&t, "MY_DECK"), Some(deck));
        // 隐藏洗入的那张拿不准是不是随从：带条件的分支和抽牌池整块不出（U-7）
        assert_eq!(branch(&t, "CATA_820", "deck"), None);
        assert_eq!(pool(&t, "DRAW_X", Me), None);
        assert_eq!(unknown(&t, "OPP_DECK"), Some((Vec::new(), Some(30))));
        t.cs.created.insert("?".into(), 0);
        send(
            &mut t,
            &[E::Counts {
                hand: counts(0, 0),
                deck: counts(3, 30),
            }],
        );
        assert_eq!(branch(&t, "CATA_820", "deck"), want(&["D_MIN"]));
        assert_eq!(pool(&t, "DRAW_X", Me), want(&["D_MIN"]));
        play(&mut p, &mut t, &[(30, "EDR_873", 1)]);
        assert_eq!(
            branch(&t, "CATA_820", "deck"),
            None,
            "整副变形后模型只是上界"
        );
        assert_eq!(branch(&t, "CATA_820", "hand"), want(&[]));
        assert_eq!(pool(&t, "DRAW_X", Me), None);
        assert_eq!(t.related_deck_unknown(Me), 3, "整副牌库都按未知计");
    }

    #[test]
    fn calia_can_resurrect_a_dead_copy_of_herself() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/rules/genPool.json");
        let text = std::fs::read_to_string(path).expect("genPool.json");
        let rules: Value = serde_json::from_str(&text).expect("genPool.json");
        let cards = vec![
            with(card("CATA_002", "MINION", "PRIEST"), |c| c.cost = 6),
            with(card("LOW", "MINION", "NEUTRAL"), |c| c.cost = 2),
        ];
        let mut t = tracker(cards, &[("genPool.json", rules)]);
        let mut p = parser("");
        for (eid, id) in [(40, "CATA_002"), (41, "LOW")] {
            play(&mut p, &mut t, &[(eid, id, 1)]);
            log(&mut p, &mut t, &format!("@{eid} z=GRAVEYARD"));
        }
        assert_eq!(pool(&t, "CATA_002", Me), want(&["CATA_002"]));
    }

    /// CDB-2：补充事实未知的牌让收藏池、发现回退与 `any` 并集拿不准——整块不出，而不是空池或残缺的并集；
    /// 其余条件已排除的未知牌不算。
    #[test]
    fn unknown_facts_hide_collectible_pools_instead_of_emptying_them() {
        let cards = vec![
            card("CATA_621", "SPELL", "PALADIN"),
            mechanic("P_AURA", "SPELL", "PALADIN", "PALADIN_AURA"),
            card("P_NEW", "SPELL", "PALADIN"),
            card("P_NEW_MINION", "MINION", "PALADIN"),
            card("X_DISC", "SPELL", "ROGUE"),
            mechanic("R_COMBO", "MINION", "ROGUE", "COMBO"),
            card("W_NEW", "MINION", "WARRIOR"),
            card("FIR_920", "SPELL", "ROGUE"),
            mechanic("N_BATTLECRY", "MINION", "NEUTRAL", "BATTLECRY"),
        ];
        let rules = || {
            gen_pool(json!({
                "CATA_621": { "type": "SPELL", "mechanic": "PALADIN_AURA", "poolClasses": ["PALADIN"], "excludeSelf": false },
                "X_DISC": { "mechanic": "COMBO", "type": "MINION" },
                "FIR_920": { "type": "MINION", "any": [
                    { "mechanic": "COMBO" }, { "mechanic": "BATTLECRY" }, { "mechanic": "STEALTH" }
                ] }
            }))
        };
        let t = tracker(cards.clone(), &[rules()]);
        assert_eq!(pool(&t, "CATA_621", Me), want(&["P_AURA"]));
        assert_eq!(
            pool(&t, "X_DISC", Me),
            want(&["R_COMBO"]),
            "本职业池为空，按来源职业回退"
        );
        assert_eq!(pool(&t, "FIR_920", Me), want(&["N_BATTLECRY"]));
        let t = tracker_with_unknown(cards.clone(), &[rules()], &["P_NEW"]);
        assert_eq!(pool(&t, "CATA_621", Me), None, "未知的圣骑士法术可能是光环");
        let t = tracker_with_unknown(cards.clone(), &[rules()], &["P_NEW_MINION"]);
        assert_eq!(
            pool(&t, "CATA_621", Me),
            want(&["P_AURA"]),
            "类型不符的未知牌不算"
        );
        let t = tracker_with_unknown(cards, &[rules()], &["W_NEW"]);
        assert_eq!(pool(&t, "X_DISC", Me), None, "本职业池拿不准时不当空池回退");
        assert_eq!(
            pool(&t, "FIR_920", Me),
            None,
            "连击一支拿不准，整个并集都拿不准"
        );
    }

    /// 普通随机生成排除带泰坦 / 奇闻等补充标签的牌（hm-data 口径）：补充事实未知的牌即使过滤器不点名补充标签，
    /// 在不在池里也说不准。[`MapCardsDb`] 不做这层排除，其余查询照转。过去池取系列为 [`PAST_SET`] 的收藏牌，
    /// 其中有拿不准的牌时整池展不开（同 hm-data）。
    struct RestrictedGenerationDb(MapCardsDb);

    const PAST_SET: &str = "PAST";

    impl RestrictedGenerationDb {
        fn hinges_on_facts(
            &self,
            card: &CardData,
            filter: &GenPoolFilter,
            klass: Option<&str>,
        ) -> bool {
            self.0.unknown_facts.contains(&card.id)
                && card_matches_gen_pool(&gen_pool_card_of(card), filter, klass)
        }
    }

    impl CardsDb for RestrictedGenerationDb {
        fn get(&self, card_id: &str) -> Option<&CardData> {
            self.0.get(card_id)
        }
        fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
            self.0.get_by_alias(card_id)
        }
        fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
            self.0.get_by_dbf(dbf_id)
        }
        fn related_groups_of(&self, card_id: &str) -> RelatedGroups {
            self.0.related_groups_of(card_id)
        }
        fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData> {
            self.0.secrets_of_class(class, format)
        }
        fn collectible_pool(
            &self,
            filter: &GenPoolFilter,
            format: CardPoolFormat,
            klass: Option<&str>,
        ) -> Vec<CardData> {
            let mut cards = self.0.collectible_pool(filter, format, klass);
            cards.retain(|c| !self.hinges_on_facts(c, filter, klass));
            cards
        }
        fn collectible_pool_unknown(
            &self,
            filter: &GenPoolFilter,
            format: CardPoolFormat,
            klass: Option<&str>,
        ) -> usize {
            self.0.collectible_pool_unknown(filter, format, klass)
                + self
                    .0
                    .collectible_pool(filter, format, klass)
                    .iter()
                    .filter(|c| self.hinges_on_facts(c, filter, klass))
                    .count()
        }
        fn past_pool(&self, filter: &GenPoolFilter, klass: Option<&str>) -> Option<Vec<CardData>> {
            let cards: Vec<_> = self
                .0
                .collectible_pool(filter, CardPoolFormat::Wild, klass)
                .into_iter()
                .filter(|c| c.set.as_deref() == Some(PAST_SET))
                .collect();
            (!cards.iter().any(|c| self.hinges_on_facts(c, filter, klass))).then_some(cards)
        }
        fn mechanic_facts(&self, card_id: &str) -> MechanicFacts {
            self.0.mechanic_facts(card_id)
        }
        fn class_of(&self, card_id: &str) -> Option<String> {
            self.0.class_of(card_id)
        }
        fn is_dark_gift(&self, card_id: &str) -> bool {
            self.0.is_dark_gift(card_id)
        }
        fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool {
            self.0.pool_looks_like_dark_gifts(ids)
        }
        fn special_pool_key(&self, ids: &[&str]) -> Option<String> {
            self.0.special_pool_key(ids)
        }
        fn is_standard_set(&self, set: &str) -> bool {
            self.0.is_standard_set(set)
        }
        fn bg_minions_by_tier(&self) -> BgMinionPool {
            self.0.bg_minions_by_tier()
        }
    }

    /// CDB-2：普通派系 `any` 不点名补充标签，但隐含排除取决于补充事实；任何一支拿不准，整个并集都不出，
    /// 而不是把其余几支当成完整的池。补充事实未知、却被其余条件排除的牌不算。
    #[test]
    fn unknown_facts_hide_plain_any_pools_through_implicit_exclusions() {
        let cards = vec![
            card("TSC_772", "SPELL", "MAGE"),
            school("M_FIRE", "FIRE"),
            school("M_FROST", "FROST"),
            school("M_NATURE", "NATURE"),
            school("M_ARCANE", "ARCANE"),
            card("M_MINION", "MINION", "MAGE"),
        ];
        let rules = gen_pool(json!({
            "TSC_772": { "any": [
                { "spellSchool": "FIRE", "type": "SPELL" },
                { "spellSchool": "FROST", "type": "SPELL" },
                { "spellSchool": "NATURE", "type": "SPELL" }
            ] }
        }));
        let schools = |unknown: &[&str]| {
            let db = RestrictedGenerationDb(map_db(cards.clone(), unknown));
            let mut t = tracker_on(Box::new(db), std::slice::from_ref(&rules));
            t.cs.hero_classes.insert(1, "MAGE".into());
            pool(&t, "TSC_772", Me)
        };
        let all = want(&["M_FIRE", "M_FROST", "M_NATURE"]);
        assert_eq!(schools(&[]), all);
        assert_eq!(schools(&["M_ARCANE", "M_MINION"]), all, "其余条件已排除");
        assert_eq!(
            schools(&["M_NATURE"]),
            None,
            "自然一支拿不准，不能只列火焰与冰霜"
        );
    }

    /// CDB-2：`any` 里的过去池一支有补充事实未知的牌时展不开，整个并集不出，不把其余几支当成完整的池；
    /// 过去系列之外的未知牌不影响。
    #[test]
    fn unknown_facts_in_a_past_branch_hide_the_whole_any_pool() {
        let past = |id: &str| {
            with(card(id, "MINION", "NEUTRAL"), |c| {
                c.set = Some(PAST_SET.into());
            })
        };
        let cards = vec![
            card("PAST_ANY", "SPELL", "MAGE"),
            past("P_OLD"),
            past("P_NEW"),
            school("M_FIRE", "FIRE"),
            with(card("C_NEW", "MINION", "NEUTRAL"), |c| {
                c.set = Some("CORE".into());
            }),
        ];
        let rules = gen_pool(json!({
            "PAST_ANY": { "any": [
                { "source": "past", "type": "MINION", "anyClass": true },
                { "spellSchool": "FIRE", "type": "SPELL" }
            ] }
        }));
        let union = |unknown: &[&str]| {
            let db = RestrictedGenerationDb(map_db(cards.clone(), unknown));
            let mut t = tracker_on(Box::new(db), std::slice::from_ref(&rules));
            t.cs.hero_classes.insert(1, "MAGE".into());
            pool(&t, "PAST_ANY", Me)
        };
        let all = want(&["M_FIRE", "P_NEW", "P_OLD"]);
        assert_eq!(union(&[]), all);
        assert_eq!(union(&["C_NEW"]), all, "不在过去系列里");
        assert_eq!(
            union(&["P_NEW"]),
            None,
            "过去池一支拿不准，不能只列火焰法术"
        );
    }

    /// CDB-2：对局内集合（打出过的牌）里补充事实未知的牌，过滤器点名补充标签时整块不出；
    /// 卡面上已有这个标签的未知牌照常算，不点名补充标签的池不受影响。
    #[test]
    fn unknown_facts_hide_observed_pools_that_name_a_supplement_tag() {
        let cards = vec![
            card("DMF_188", "SPELL", "NEUTRAL"),
            card("TAUNT_Q", "SPELL", "NEUTRAL"),
            mechanic("K_CORR", "MINION", "NEUTRAL", "CORRUPTED_CARD"),
            mechanic("K_TAUNT", "MINION", "NEUTRAL", "TAUNT"),
            mechanic("U_NATIVE", "MINION", "NEUTRAL", "CORRUPTED_CARD"),
            card("U_NEW", "MINION", "NEUTRAL"),
        ];
        let rules = || {
            gen_pool(json!({
                "DMF_188": { "source": "played", "anyClass": true, "mechanic": "CORRUPTED_CARD", "excludeSelf": false },
                "TAUNT_Q": { "source": "played", "anyClass": true, "mechanic": "TAUNT", "excludeSelf": false }
            }))
        };
        let played = |unknown: &[&str]| {
            let mut t = tracker_with_unknown(cards.clone(), &[rules()], unknown);
            for id in ["K_CORR", "K_TAUNT", "U_NATIVE", "U_NEW"] {
                t.cs.played.mine.insert(id.into(), 1);
            }
            t
        };
        assert_eq!(
            pool(&played(&[]), "DMF_188", Me),
            want(&["K_CORR", "U_NATIVE"])
        );
        let t = played(&["U_NEW"]);
        assert_eq!(pool(&t, "DMF_188", Me), None, "未知的牌可能是腐化过的牌");
        assert_eq!(
            pool(&t, "TAUNT_Q", Me),
            want(&["K_TAUNT"]),
            "TAUNT 是原生标签"
        );
        assert_eq!(
            pool(&played(&["U_NATIVE"]), "DMF_188", Me),
            want(&["K_CORR", "U_NATIVE"]),
            "卡面上已有这个标签"
        );
    }

    /// CDB-2：场上随从没观测到休眠标签、卡面也没有，而它的补充事实未知时，“是否休眠”说不准，
    /// 依赖它的相对费用池整块不出。
    #[test]
    fn unknown_facts_hide_relative_pools_that_check_dormant() {
        let cards = vec![
            card("CATA_567", "SPELL", "SHAMAN"),
            with(card("M_NEW", "MINION", "NEUTRAL"), |c| c.cost = 3),
            with(card("FOUR", "MINION", "NEUTRAL"), |c| c.cost = 4),
        ];
        let rules = || {
            gen_pool(json!({
                "CATA_567": { "type": "MINION", "anyClass": true, "excludeSelf": false,
                    "relativeCost": { "source": "friendlyMinions", "offset": 1, "evolve": true } }
            }))
        };
        let board = |unknown: &[&str]| {
            let mut t = tracker_with_unknown(cards.clone(), &[rules()], unknown);
            let mut p = parser("");
            log(
                &mut p,
                &mut t,
                "+60 M_NEW\n:t=MINION\n:p=1\n:COST=3\n:z=HAND\n>PLAY 60 0\n@60 z=PLAY\n.",
            );
            t
        };
        assert_eq!(pool(&board(&[]), "CATA_567", Me), want(&["FOUR"]));
        assert_eq!(
            pool(&board(&["M_NEW"]), "CATA_567", Me),
            None,
            "未知的随从可能在休眠"
        );
    }

    /// CDB-2：抽牌池点名补充标签（连击）时，牌库里补充事实未知的牌让池整块不出；不点名的抽牌池照常。
    #[test]
    fn unknown_facts_hide_draw_pools_that_name_a_supplement_tag() {
        let cards = vec![
            card("GIL_557", "SPELL", "ROGUE"),
            card("DRAW_ANY", "SPELL", "NEUTRAL"),
            mechanic("R_COMBO", "MINION", "ROGUE", "COMBO"),
            card("D_NEW", "MINION", "NEUTRAL"),
        ];
        let files = || {
            [(
                "poolRules.json",
                json!({ "schema": "hearthmate.rules.poolRules/1",
                    "drawPool": { "rules": {
                        "GIL_557": { "mechanic": "COMBO" },
                        "DRAW_ANY": { "type": "MINION" }
                    } } }),
            )]
        };
        let with_deck = |unknown: &[&str]| {
            let mut t = tracker_with_unknown(cards.clone(), &files(), unknown);
            for id in ["R_COMBO", "D_NEW"] {
                let dbf = t.cards.get(id).map(|c| c.dbf_id).expect(id);
                t.deck.add(dbf, 1);
            }
            t
        };
        assert_eq!(pool(&with_deck(&[]), "GIL_557", Me), want(&["R_COMBO"]));
        let t = with_deck(&["D_NEW"]);
        assert_eq!(pool(&t, "GIL_557", Me), None, "未知的随从可能是连击牌");
        assert_eq!(pool(&t, "DRAW_ANY", Me), want(&["D_NEW", "R_COMBO"]));
    }
}
