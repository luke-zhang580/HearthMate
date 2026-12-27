//! 墓地视图与对局动态关联查询。
//!
//! [`Tracker::dynamic_related_for`] 以卡牌控制方和已校验实体为上下文；不按同名卡猜实体。
//! 分派先检查每局一次、历史池、附魔关联、实体关联与块来源，再查备牌区、拼装关联、墓地机制池。
//! 显式生成多分支优先于牌库清单和普通单池，随后处理牌库联动、生成池与 Oracle。
//! 命中某类查询后立即返回，包括“当前无法展示”，避免后续分支替换已经确定的语义。
//! 条件提示 [`Tracker::deck_condition_for`] 独立于这些关联区块。
//!
//! 中间查询用 `Option<Option<DynamicRelatedVM>>` 区分未命中与隐藏：
//! `None` 表示不是这类查询，`Some(None)` 表示已命中但事实不足或当前展不开；后者不能显示为空池。

use crate::card_id::strip_set_prefix;
use indexmap::{IndexMap, IndexSet};

use crate::cards_db::CardData;
use crate::rules::gen_pool::{GenPoolFilter, GenPoolSource};
use crate::rules::pools::{is_supplement_mechanic, DrawPoolFilter};
use hm_contract::types::{
    CardLiteVM, DynamicRelatedKind, DynamicRelatedVM, GraveKind, GraveVM, MatchSide, OracleKind,
    PoolSource,
};

use super::related::{last_played_turn_of, other_side, sort_gen_pool};
use super::views::{grave_vm_from, mechanic_pool_cards};
use super::Tracker;
use crate::rules::pools::PoolKind;

mod deck;
mod gen_pool;
mod oracles_history;
#[cfg(test)]
#[path = "pools_tests.rs"]
mod tests;

#[derive(Clone, Copy)]
struct GenPoolContext<'a> {
    side: MatchSide,
    faction_hero: Option<&'static str>,
    hero_class: Option<&'a str>,
    pool_class: Option<&'a str>,
    opponent_class_at_birth: Option<&'a str>,
    entity_id: Option<i64>,
}

impl Tracker {
    pub(super) fn last_completed_turn(&self, side: MatchSide) -> Option<i64> {
        let observed = match side {
            MatchSide::Me => self.turn_history.my_completed,
            MatchSide::Opp => self.turn_history.opp_completed,
        };
        observed.or_else(|| {
            last_played_turn_of(
                side == MatchSide::Me,
                self.cs.game.turn,
                self.cs.game.my_turn,
            )
        })
    }
    pub(super) fn hand_copy_related(
        &self,
        pool: &super::session::HandCopyPool,
    ) -> DynamicRelatedVM {
        let mut unknown_count = pool.unknown_count;
        let cards = pool
            .cards
            .values()
            .filter_map(|id| match self.cards.get_by_alias(id) {
                Some(card) => Some(card.to_lite()),
                None => {
                    unknown_count += 1;
                    None
                }
            })
            .collect();
        DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some("pop.genPoolHandCopy".to_owned()),
            cards,
            unknown_count: (unknown_count > 0).then_some(unknown_count),
            ..DynamicRelatedVM::default()
        }
    }

    pub(super) fn mirror_candidates(
        &self,
        effect: crate::events::HandMirror,
        side: MatchSide,
    ) -> Option<super::session::MirrorCandidates> {
        use crate::events::HandMirror;
        let (cards, known, total) = match effect {
            HandMirror::Chameleos => {
                let cards: Vec<_> = self
                    .identified_hand_cards(side)
                    .into_iter()
                    .filter_map(|(_, id)| self.cards.get_by_alias(id).map(|c| c.id.clone()))
                    .collect();
                let count = match side {
                    MatchSide::Me => {
                        if self.cs.counts.hand_known.mine {
                            self.cs.counts.hand.mine
                        } else {
                            self.cs
                                .my_hand
                                .keys()
                                .filter(|e| !self.cs.pending_hand_exits.contains(*e))
                                .count() as i64
                        }
                    }
                    MatchSide::Opp => {
                        if self.cs.counts.hand_known.opp {
                            self.cs.counts.hand.opp
                        } else {
                            self.cs.opp_hand.len() as i64
                        }
                    }
                };
                let known = cards.len() as i64;
                (cards, known, Some(count))
            }
            HandMirror::DisguisedKthir => {
                let size = self.deck_count_observed(side).then_some(match side {
                    MatchSide::Me => self.cs.counts.deck.mine,
                    MatchSide::Opp => self.cs.counts.deck.opp,
                });
                let mut public = IndexMap::<String, i64>::new();
                for card in self.publicly_guaranteed_deck_copies(side) {
                    *public.entry(card.id.clone()).or_default() += 1;
                }
                let mut copies = public.clone();
                let modeled = match side {
                    MatchSide::Me => self.my_related_deck_reliable(),
                    MatchSide::Opp => self.opp_deck_model_reliable(),
                };
                for card in modeled
                    .then(|| self.related_deck_cards(side))
                    .flatten()
                    .unwrap_or_default()
                {
                    let remaining = match side {
                        MatchSide::Me => {
                            self.deck.get(card.dbf_id).map_or(0, |e| e.remaining.max(0))
                                + self.cs.created.get(&card.id).copied().unwrap_or(0).max(0)
                        }
                        MatchSide::Opp => self
                            .cs
                            .history
                            .opp_deck
                            .get(card.dbf_id)
                            .map_or(0, |e| e.remaining.max(0)),
                    };
                    let count = copies.entry(card.id).or_default();
                    *count = (*count).max(remaining);
                }
                if size.is_some_and(|n| copies.values().sum::<i64>() > n) {
                    copies = public;
                }
                let known = copies.values().sum();
                (
                    copies
                        .into_iter()
                        .filter(|(_, n)| *n > 0)
                        .map(|(id, _)| id)
                        .collect(),
                    known,
                    size,
                )
            }
        };
        if total.is_some_and(|n| n < known) {
            return None;
        }
        let unknown = total.unwrap_or(known) - known;
        (!cards.is_empty() || unknown > 0)
            .then_some(super::session::MirrorCandidates { cards, unknown })
    }

    pub(super) fn current_mirror_pool(
        &self,
        effect: crate::events::HandMirror,
        zone_owner: MatchSide,
    ) -> Option<DynamicRelatedVM> {
        use crate::events::HandMirror;
        let title = match (effect, zone_owner) {
            (HandMirror::Chameleos, MatchSide::Opp) => "pop.currentCopyHand",
            (HandMirror::DisguisedKthir, MatchSide::Opp) => "pop.currentCopyDeck",
            (HandMirror::Chameleos, MatchSide::Me) => "pop.currentCopyOwnHand",
            (HandMirror::DisguisedKthir, MatchSide::Me) => "pop.currentCopyOwnDeck",
        };
        Some(self.mirror_related(&self.mirror_candidates(effect, zone_owner)?, title))
    }

    pub(super) fn mirror_related(
        &self,
        candidates: &super::session::MirrorCandidates,
        title: &str,
    ) -> DynamicRelatedVM {
        let cards: Vec<_> = candidates
            .cards
            .iter()
            .filter_map(|id| self.cards.get_by_alias(id).map(CardData::to_lite))
            .collect();
        let unknown = candidates.unknown + (candidates.cards.len() - cards.len()) as i64;
        DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some(title.into()),
            cards,
            unknown_count: (unknown > 0).then_some(unknown),
            ..Default::default()
        }
    }

    /// 墓地视图；历史缺口时机制池徽章整块隐藏，两侧张数合计为 None，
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

    /// 按墓地机制池种类穷尽分派。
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
                // 鱼人都会被召唤（⏳ 真机核实）；同表其余种类都写「友方」，只看查询控制方墓地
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

    /// Keep independently observed dead copies. Firestone collapses repeated
    /// references to an entity only after applying the card's eligibility rules.
    fn death_entity_cards(&self, side: MatchSide, cards: &[CardData]) -> Vec<CardLiteVM> {
        let grave = self.related_grave(side);
        let mut entries = cards
            .iter()
            .enumerate()
            .flat_map(|(index, card)| {
                grave
                    .get(&super::model::grave_key(&card.id, GraveKind::Died))
                    .into_iter()
                    .flat_map(move |row| row.deaths.iter().map(move |death| (death, index)))
            })
            .collect::<Vec<_>>();
        entries.sort_by_key(|(death, _)| death.seq);
        let mut seen = IndexSet::new();
        entries.retain(|(death, _)| death.entity_id <= 0 || seen.insert(death.entity_id));
        entries.sort_by_key(|(_, index)| *index);
        entries
            .into_iter()
            .map(|(_, index)| cards[index].to_lite())
            .collect()
    }

    /// 测试用的我方无实体动态关联查询；生产卡牌详情通过
    /// [`Tracker::dynamic_related_for`] 提供查询方与经校验的实体。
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
        self.dynamic_related_inner(card_id, side, entity_id, false)
    }

    pub(super) fn arena_sideboard_cards(&self, card_id: &str) -> Option<&[String]> {
        if hm_contract::game_type::is_arena_type(self.cs.meta.game_type.as_deref()) {
            self.rules.arena_sideboard(card_id)
        } else {
            None
        }
    }

    pub(super) fn arena_sideboard_related(&self, card_id: &str) -> Option<DynamicRelatedVM> {
        let cards = self
            .arena_sideboard_cards(card_id)?
            .iter()
            .map(|id| self.cards.get_by_alias(id).cloned())
            .collect::<Option<Vec<_>>>()?;
        Some(self.sideboard_related(card_id, cards))
    }

    fn sideboard_related(&self, owner: &str, cards: Vec<CardData>) -> DynamicRelatedVM {
        let discount = self.permanent_generation_discount(owner);
        DynamicRelatedVM {
            kind: DynamicRelatedKind::Sideboard,
            cards: sort_gen_pool(cards)
                .iter()
                .map(|card| {
                    let mut face = card.to_lite();
                    face.generation_discount = discount;
                    face
                })
                .collect(),
            ..DynamicRelatedVM::default()
        }
    }

    fn hogger_copies_related(
        &self,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        let owner = self.related_player_id(side);
        let mut triggers = self
            .cs
            .history
            .hogger_copies
            .iter()
            .filter(|((actor, source), _)| {
                *actor == owner && entity_id.is_none_or(|id| id == *source)
            });
        let (_, entries) = triggers.next()?;
        if triggers.next().is_some() {
            return None;
        }
        let cards: Vec<_> = entries
            .values()
            .filter_map(super::session::OpeningCopyFace::known)
            .filter_map(|id| self.cards.get_by_alias(id))
            .map(CardData::to_lite)
            .collect();
        let unknown = entries.len() - cards.len();
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some("pop.hoggerCopies".into()),
            unknown_count: (unknown > 0).then_some(unknown as i64),
            cards,
            ..Default::default()
        })
    }

    pub(super) fn dynamic_related_inner(
        &self,
        card_id: &str,
        side: MatchSide,
        entity_id: Option<i64>,
        hand_preview: bool,
    ) -> Option<DynamicRelatedVM> {
        // 每局一次的牌这一方确定用掉之后，后来的同名牌不再触发：候选与关联不出
        if self.once_per_game_used(side, card_id) {
            return None;
        }
        if card_id == crate::card_id::BEFUDDLED_SUMMONER {
            return self.befuddled_summoner_targets(side, entity_id);
        }
        if let Some(entity) =
            entity_id.filter(|_| strip_set_prefix(card_id) == crate::card_id::BENEVOLENT_BANKER)
        {
            if !self
                .identified_hand_cards(side)
                .into_iter()
                .any(|(held, face)| held == entity && face == card_id)
            {
                return None;
            }
            return self.banker_deck_related(side, self.held_card_quickdraw(side, entity)?);
        }
        if let Some(effect) = crate::events::HandMirror::from_card(card_id) {
            let entity = entity_id?;
            if !self
                .identified_hand_cards(side)
                .into_iter()
                .any(|(id, face)| id == entity && face == card_id)
            {
                return None;
            }
            return self.current_mirror_pool(effect, other_side(side));
        }
        if strip_set_prefix(card_id) == crate::card_id::COMMANDER_BEATRIX {
            return self.beatrix_details(side, entity_id);
        }
        if card_id == crate::card_id::MUG_ZEE {
            return self.mugzee_details(side, entity_id);
        }
        match card_id {
            crate::card_id::REPACKAGED_BOX => return self.repackaged_box_details(side, entity_id?),
            crate::card_id::SPECIMEN_JAR => return self.specimen_jar_details(side, entity_id?),
            _ => {}
        }
        if strip_set_prefix(card_id) == crate::card_id::CHAINBREAKER_HOGGER {
            return self.hogger_copies_related(side, entity_id);
        }
        if strip_set_prefix(card_id) == crate::card_id::MUROZOND {
            return self.murozond_related(None);
        }
        if strip_set_prefix(card_id) == crate::card_id::AYA {
            return self.aya_related(side, entity_id);
        }
        if strip_set_prefix(card_id) == crate::card_id::DREAMPLANNER_ZEPHRYS {
            let tours = crate::card_id::ZEPHRYS_TOURS.map(|(id, _)| id);
            return self.zephrys_tours_related(&tours);
        }
        if card_id == crate::card_id::NIGHTMARE_FUEL {
            return self
                .opp_deck_birth_candidates(card_id, side)
                .map(|pool| self.birth_snapshot_related(&pool, PoolSource::OppDeck));
        }
        if card_id == crate::card_id::ECTOPLASM {
            let entity = entity_id
                .filter(|entity| self.detail_zone_entity_matches(*entity, card_id, side))?;
            return self.ectoplasm_related(&self.cs.history.ectoplasm_births.get(&entity)?.cards);
        }
        if super::elise::is_elise_location(card_id) {
            return self.elise_location_related(card_id, side, entity_id?);
        }
        if side == MatchSide::Opp && strip_set_prefix(card_id) == crate::card_id::DEJA_VU {
            let source = entity_id?;
            let mut pools = self
                .cs
                .opp_hand
                .values()
                .filter_map(|card| self.confirmed_hand_copy_pool(card))
                .filter(|pool| pool.source_entity == source);
            let pool = pools.next()?;
            return pools
                .all(|other| other == pool)
                .then(|| self.hand_copy_related(pool));
        }
        if let Some(vm) = self.q8_history_related(card_id, side, entity_id) {
            return vm;
        }
        let deck_cost_title = match strip_set_prefix(card_id) {
            "JAIL_327" | "JAIL_516" => Some("pop.pool_summonMinion"),
            crate::card_id::VIOLET_TREASUREGILL => Some("pop.pool_deck"),
            _ => None,
        };
        if let Some(title) = deck_cost_title {
            let rule = self.rules.highlight_of(card_id)?;
            let pool = self.deck_cost_candidates(rule, side);
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Drawpool,
                title_key: Some(title.into()),
                cards: pool.cards.iter().map(CardData::to_lite).collect(),
                unknown_count: pool.unknown_count,
                ..Default::default()
            });
        }
        if let Some(vm) = self.r12_enchant_link_related(card_id, entity_id) {
            return vm;
        }
        if let Some(vm) = self.r12_discard_link_related(card_id, entity_id) {
            return vm;
        }
        if let Some(vm) = self.entity_link_related(card_id, side, entity_id) {
            return vm;
        }
        // 黑角烧掉的牌 / 囤积者弃掉的牌 / 挖掘工的同稀有度发现池（`block_source.rs`）
        if let Some(vm) = self.r12_block_source_related(card_id, side, entity_id) {
            return vm;
        }
        if self.arena_sideboard_cards(card_id).is_some() {
            return self.arena_sideboard_related(card_id);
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
                // 变体按剥前缀后的基础 id 兜底；不按名字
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
                // 主人类型未登记时不知道备牌区怎么取用，与卡组面板一样不列出。
                let kind = self.sideboard_kind_of(owner_dbf)?;
                let cards = self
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
                return Some(self.sideboard_related(card_id, cards));
            }
        }
        if card_id == crate::card_id::FLAMESPITTER {
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                cards: vec![self
                    .cards
                    .get_by_alias(crate::card_id::OVERDRIVE)?
                    .to_lite()],
                ..DynamicRelatedVM::default()
            });
        }
        if card_id == crate::card_id::TINKER {
            let hero_class = self.current_pool_hero_class(self.related_player_id(side));
            return self.tinker_related(side, hero_class.as_deref(), true);
        }
        if self
            .rules
            .assemble()
            .and_then(|rules| rules.rule(card_id))
            .is_some()
        {
            let klass = self.class_of_player(self.related_player_id(side));
            return self
                .assemble_related(card_id, side, klass.as_deref())
                .flatten();
        }
        // 墓地机制池。重连 / 中途接入的缺口期间登场又阵亡的随从不在墓地里，集合不完整：命中即整块不出
        // 与 SecretsTriggered、Played 来源一样，集合不完整时不展示残缺候选。
        let base = strip_set_prefix(card_id);
        if let Some(kind) = self.rules.pool_kind_of(base) {
            if self.cs.play_timeline.has_gap() {
                return None;
            }
            let cards = self.pool_by_kind(kind, side);
            if cards.is_empty() {
                return None;
            }
            let single_grave = kind != PoolKind::Murloc;
            let cards = if matches!(
                base,
                "BE_017"
                    | "DAL_724"
                    | "ICC_835"
                    | "LOOT_507"
                    | "LOOT_507t"
                    | "LOOT_507t2"
                    | "OG_133"
                    | "SCH_514"
            ) {
                self.death_entity_cards(side, &cards)
            } else {
                cards.iter().map(CardData::to_lite).collect()
            };
            return Some(DynamicRelatedVM {
                kind: if single_grave {
                    DynamicRelatedKind::Genpool
                } else {
                    DynamicRelatedKind::Affected
                },
                cards,
                pool_source: single_grave.then_some(PoolSource::Died),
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
            return hit.map(|r| {
                let copy_counts = (r.kind == DynamicRelatedKind::Drawpool
                    && r.unknown_count.unwrap_or(0) == 0)
                    .then(|| self.deck_copy_counts(side))
                    .flatten();
                let total_copies: i64 = copy_counts.as_ref().map_or(0, |counts| {
                    r.cards
                        .iter()
                        .map(|c| counts.get(&c.id).copied().unwrap_or(1).max(1))
                        .sum()
                });
                let cards = r
                    .cards
                    .iter()
                    .map(|c| {
                        let mut lite = c.to_lite();
                        if let Some(counts) = copy_counts.as_ref() {
                            let n = counts.get(&c.id).copied().unwrap_or(1).max(1);
                            lite.copies = (n > 1).then_some(n);
                            lite.odds_bp = ratio_bp(n, total_copies);
                        }
                        lite
                    })
                    .collect();
                DynamicRelatedVM {
                    kind: r.kind,
                    affect_kind: r.affect_kind,
                    unknown_count: r.unknown_count,
                    pool_source: r.pool_source,
                    cards,
                    ..DynamicRelatedVM::default()
                }
            });
        }
        // 两张活动牌引用同一组克苏恩技能。目录预览与是否触发由各自的证据决定。
        if matches!(card_id, "BE_EVENT_106" | "BE_EVENT_107") {
            self.cards.get(card_id)?;
            return self
                .gen_pool_related("BE_013", side, None)
                .map(|vm| self.stamp_uniform_pool_odds("BE_013", vm));
        }
        // 生成 / 发现池（同上，命中即 return）
        if card_id == crate::card_id::ALAKIR_LORD_OF_STORMS
            || self.rules.gen_pool_of(card_id).is_some()
        {
            return self
                .gen_pool_related(card_id, side, entity_id)
                .or_else(|| {
                    if hand_preview {
                        self.known_hand_deck_pool(card_id, side, entity_id?)
                    } else {
                        None
                    }
                })
                .map(|vm| self.stamp_uniform_pool_odds(card_id, vm));
        }
        match self.rules.oracle_of(card_id) {
            Some(OracleKind::Tess) => self.tess_oracle(side),
            Some(OracleKind::Mixtape) => self.mixtape_oracle(side),
            Some(OracleKind::Held3) if side == MatchSide::Me => {
                self.held3_oracle(card_id, entity_id)
            }
            Some(OracleKind::Fizzle) if side == MatchSide::Me => self.fizzle_oracle(),
            Some(OracleKind::Macaw) => self.macaw_oracle(side),
            _ => None,
        }
    }

    pub(in crate::tracker) fn restamp_uniform_pool_odds(
        &self,
        card_id: &str,
        vm: &mut DynamicRelatedVM,
    ) {
        vm.uniform_odds_bp = None;
        vm.discover_hit_bp = None;
        if vm.kind == DynamicRelatedKind::Genpool
            && vm.assemble.is_none()
            && vm.branches.is_none()
            && vm.unknown_count.unwrap_or(0) == 0
            && vm.cards.len() >= 2
        {
            let n = vm.cards.len() as i64;
            vm.uniform_odds_bp = ratio_bp(1, n);
            if self
                .cards
                .get_by_alias(card_id)
                .is_some_and(|c| c.has_mechanic("DISCOVER"))
            {
                vm.discover_hit_bp = Some(if n <= 3 {
                    10_000
                } else {
                    ratio_bp(3, n).unwrap_or(1)
                });
            }
        }
    }

    pub(in crate::tracker) fn stamp_uniform_pool_odds(
        &self,
        card_id: &str,
        mut vm: DynamicRelatedVM,
    ) -> DynamicRelatedVM {
        self.restamp_uniform_pool_odds(card_id, &mut vm);
        vm
    }
}

pub(super) fn ratio_bp(part: i64, total: i64) -> Option<u16> {
    if total <= 0 || part <= 0 {
        return None;
    }
    let bp = (part.saturating_mul(10_000).saturating_add(total / 2)) / total;
    Some(bp.clamp(1, 10_000) as u16)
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

/// 叶子池取材于对局内集合（不是收藏 / 过去系列 / 对手职业池）。
fn is_observed_leaf(filter: &GenPoolFilter) -> bool {
    filter.not_in_initial_deck.is_some()
        || !matches!(
            filter.source.unwrap_or(GenPoolSource::Collectible),
            GenPoolSource::Collectible | GenPoolSource::Past | GenPoolSource::OppClass
        )
}

fn stable_creator_source(id: &str, filter: &GenPoolFilter) -> bool {
    !matches!(strip_set_prefix(id), "CATA_614" | "TIME_EVENT_999t") && stable_creator_filter(filter)
}

fn stable_creator_filter(filter: &GenPoolFilter) -> bool {
    !is_observed_leaf(filter)
        && filter.cost_state.is_none()
        && filter.relative_cost.is_none()
        && filter.uncast_spell_school != Some(true)
        && filter.unplayed_minion_type != Some(true)
        && !filter.needs_play_timeline()
        && filter
            .any
            .iter()
            .flatten()
            .chain(filter.all.iter().flatten())
            .all(stable_creator_filter)
        && filter
            .branches
            .iter()
            .flatten()
            .all(|branch| stable_creator_filter(&branch.filter))
}

/// 手牌来源池里一张实体的机制从哪儿来（见 [`Tracker::hand_gen_pool`]）。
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

/// 过滤器（含 `any` 各支）点名补充标签。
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
/// 从多到少、同数按卡名；有局数时占比四舍五入到 0.1% 为 0 的不列。返回 `(带局数的牌列表, 总样本局数)`。
fn ranked_by_games(
    cards: Vec<CardData>,
    games: &IndexMap<String, i64>,
    offered: impl Fn(&str) -> bool,
) -> (Vec<(CardData, i64)>, i64) {
    let mut seen: Vec<_> = cards
        .into_iter()
        .filter_map(|c| {
            let pinned = offered(&c.id);
            let n = games
                .get(&c.id)
                .or_else(|| games.get(strip_set_prefix(&c.id)))
                .copied()
                .or(pinned.then_some(0))?;
            Some((c, n, pinned))
        })
        .collect();
    let total = seen
        .iter()
        .fold(0_i64, |sum, (_, n, _)| sum.saturating_add(*n));
    if total > 0 {
        seen.retain(|(_, n, pinned)| *pinned || n.saturating_mul(2000) >= total);
    }
    seen.sort_by(|(a, x, _), (b, y, _)| y.cmp(x).then_with(|| a.name.cmp(&b.name)));
    (seen.into_iter().map(|(c, n, _)| (c, n)).collect(), total)
}

/// `myPlayed` / `oppPlayed`（`cardId → 次数`）里张数为正的那些 id。
fn played_ids(played: &IndexMap<String, i64>) -> impl Iterator<Item = &str> {
    played
        .iter()
        .filter(|(_, n)| **n > 0)
        .map(|(id, _)| id.as_str())
}

/// 看起始卡组的条件卡列表非空时的标题：“没有重复的牌”列起始卡组里的重复牌，“没有法术牌”列起始卡组里的法术；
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
