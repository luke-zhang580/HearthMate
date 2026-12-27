//! 解析器块上下文的消费侧：块发起实体、PLAY 目标实体与 `SUB_SPELL_END`。
//!
//! 解析器在 [`ZoneBlockCtx`](crate::events::ZoneBlockCtx) 上新带了两项——`block_source_entity`
//! （最内层 POWER / TRIGGER 块的发起实体）与 `play_target_entity`（打出者自己 PLAY 块的 `Target=`）——
//! 并对白名单特效发 [`PowerEvent::SubSpellEnd`](crate::events::PowerEvent::SubSpellEnd)。四族各取所需：
//!
//! | 族 | 读什么 | 记什么 |
//! | --- | --- | --- |
//! | 战争大师黑角 `CATA_720` | DeckBurn 特效的 `SUB_SPELL_END`：来源实体 + `Targets[i]` | [`deck_burned_by`](super::session::SessionHistory::deck_burned_by)：烧掉的双方牌库牌 |
//! | 宝石囤积者 `CATA_897` | 它的块里 HAND→GRAVEYARD 的非打出 / 块里进对手手牌的新牌 | [`discarded_by_entity`](super::session::SessionHistory::discarded_by_entity)；亡语回手的那张按它定身份 |
//! | 遗宝挖掘工 `TLC_109` | 它的块里 DECK→GRAVEYARD 的那张 | [`excavator_removed`](super::session::SessionHistory::excavator_removed)；发现池 = 同稀有度 |
//! | 恶念变异体 `CATA_697` | 它的块里进对手手牌的复制 + 它自己打出时的 `play_target_entity` | 复制的身份 = 目标手牌的已知身份 |
//!
//! 被消灭 / 弃掉的实体本身仍按原路走牌库扣减与墓地收集（[`super::constructed`] 的区移动流水线），这里只
//! 补「哪个实体干的」这层归属。身份拿不准一律不猜：来源实体解析不出的特效不记；目标手牌身份未知的
//! 复制不标；囤积者返还的身份由公开关联或唯一弃牌确认；几张被消灭的牌稀有度不一致时发现池整块不出。
//!
//! 三本账都是按事件累计的历史：重连 / 中途接入的缺口期间打出的那只整条缺失。不带实体的查询按方汇总，
//! 汇总在 `play_timeline.has_gap()` 时整块不出（与通用弃牌池 / 阵亡池同口径：有缺口的历史账不当完整的给）；带实体的查询只看
//! 那一只，它的战吼在缺口前记下就是完整的，照常给。

use indexmap::IndexMap;

use crate::card_id::{strip_set_prefix, GEMSTONE_HOARDER};
use crate::cards_db::CardData;
use crate::rules::gen_pool::GenPoolFilter;
use hm_contract::types::{DynamicRelatedKind, DynamicRelatedVM, MatchSide};

use super::constructed::{is_play_move, ZoneEv};
use super::related::sort_gen_pool;
use super::session::{ActorCards, AyaCoinTransform, AyaCoinVariant, AyaSourceChoice};
use super::Tracker;

/// 战争大师黑角「战吼：消灭双方牌库中所有消耗 (2) 或更少的牌」。
const BLACKHORN: &str = "CATA_720";
const HOARDED_GEMSTONE: &str = "CATA_897e3";
/// 遗宝挖掘工「战吼：消灭你牌库顶的牌，发现一张同稀有度的牌」。
const EXCAVATOR: &str = "TLC_109";
/// 恶念变异体「战吼：选择你手牌中的一张邪能法术，获得一张复制」。
const MUTANT: &str = "CATA_697";
/// 黑角烧牌的特效（`power.rs` `SUB_SPELL_PREFABS` 里的那一个；驯服宠物的两个归塔雅 / 动物伙伴那一路）。
const DECK_BURN_PREFAB: &str = "ReuseFX_Generic_DeckAE_DeckBurn_SourceSide_Super";
/// 黑角烧掉的牌的弹层标题「它从牌库消灭的牌」（字典键在 `locales/*.json`）：
/// 列的只是这只（或这一方的）黑角烧掉的，不是本局全部从牌库消灭的牌，标题不能写成全局范围。
const BURNED_TITLE_KEY: &str = "pop.genPoolBurned";
/// 囤积者弃掉的牌的弹层标题「它弃掉的牌」：不沿用通用弃牌池的 `pop.genPoolDiscarded`「本局弃牌」——
/// 弃牌套牌本局弃了很多张、悬停囤积者只列它弃的那一张，同一标题两种范围会被读成漏记。
const DISCARDED_TITLE_KEY: &str = "pop.genPoolDiscardedBy";

/// `subSpellEnd` 事件的借用视图（同 [`ZoneEv`] 的用法：分派器匹配时把字段借进来）。
#[derive(Debug, Clone, Copy)]
pub struct SubSpellEndEv<'a> {
    pub prefab: &'a str,
    pub source_entity_id: i64,
    /// 来源实体的卡号（驯服宠物一类按卡号查表；黑角不用）。
    pub source_card_id: &'a str,
    pub controller: i64,
    pub targets: &'a [i64],
    pub result_entity_id: Option<i64>,
    pub aya_coin_batch: Option<i64>,
    pub deck_draw_or_burn: bool,
}

fn icebelt_public_type(kind: &str) -> Option<&'static str> {
    ["MINION", "SPELL", "WEAPON", "LOCATION", "HERO"]
        .into_iter()
        .find(|&known| known == kind)
}

impl Tracker {
    pub(super) fn note_ordered_draw(&mut self, ev: &ZoneEv<'_>) {
        use super::session::{OrderedDrawSlot, OrderedDrawSource, PlayedPoolEvidence};
        let Some(cause) = ev.block_ctx.ordered_draw else {
            return;
        };
        let source = cause.source.get();
        if ev.from != "DECK"
            || !self.is_opponent_controller(ev.controller)
            || ev.synthesized_snapshot
            || ev.setup_phase
            || ev.identity_changed
            || ev.from_controller.is_some()
            || self.assembled_halves(source).is_some()
        {
            return;
        }
        let hand = self.cs.opp_hand.get_mut(&ev.entity_id);
        if !cause.casts_when_drawn && ev.to != "GRAVEYARD" && hand.is_none() {
            return;
        }
        let batch = self
            .cs
            .history
            .opp_play_pools
            .entry((source, cause.play))
            .or_insert_with(|| PlayedPoolEvidence::OrderedDraws {
                effect: cause.effect,
                batches: IndexMap::new(),
            });
        let PlayedPoolEvidence::OrderedDraws { effect, batches } = batch else {
            return;
        };
        if *effect != cause.effect {
            return;
        }
        let kind = ev
            .card_type
            .and_then(icebelt_public_type)
            .or_else(|| cause.casts_when_drawn.then_some("SPELL"));
        batches
            .entry(cause.power)
            .or_default()
            .push(OrderedDrawSlot {
                entity: ev.entity_id,
                face: (!ev.card_id.is_empty()).then(|| ev.card_id.to_owned()),
                kind: kind.map(str::to_owned),
            });
        if let Some(hand) = hand {
            hand.ordered_draw = Some(Box::new(OrderedDrawSource {
                entity: source,
                play: cause.play,
                power: cause.power,
            }));
        }
    }

    pub(super) fn reveal_ordered_draw(&mut self, entity: i64, face: &str) {
        use super::session::PlayedPoolEvidence;
        if face.is_empty() {
            return;
        }
        let Some(source) = self
            .cs
            .opp_hand
            .get(&entity)
            .filter(|h| {
                !h.forged_in_hand
                    && h.cost_transform.is_none()
                    && h.visible_card_id().is_none_or(|id| id == face)
            })
            .and_then(|h| h.ordered_draw.as_deref())
        else {
            return;
        };
        let Some(PlayedPoolEvidence::OrderedDraws { batches, .. }) = self
            .cs
            .history
            .opp_play_pools
            .get_mut(&(source.entity, source.play))
        else {
            return;
        };
        if let Some(slot) = batches
            .get_mut(&source.power)
            .and_then(|slots| slots.iter_mut().rev().find(|s| s.entity == entity))
        {
            if slot.face.is_none() {
                slot.face = Some(face.to_owned());
            }
        }
    }

    pub(super) fn ordered_draw_type(
        &self,
        hand: &super::session::OppHandRec,
    ) -> Option<&'static str> {
        use super::session::PlayedPoolEvidence;
        let source = hand.ordered_draw.as_ref()?;
        let PlayedPoolEvidence::OrderedDraws { effect, batches } =
            self.cs
                .history
                .opp_play_pools
                .get(&(source.entity, source.play))?
        else {
            return None;
        };
        let types = effect.card_types();
        let slots = batches.get(&source.power)?;
        if slots.len() > types.len() {
            return None;
        }
        let index = slots.iter().rposition(|s| s.entity == hand.entity_id)?;
        // 跳过缺失的类型槽位，仅展示所有合法子序列共有的卡牌类型。
        let mut candidates = (1u8..(1 << types.len())).filter_map(|mask| {
            if mask.count_ones() as usize != slots.len() {
                return None;
            }
            let mut order = types
                .iter()
                .copied()
                .enumerate()
                .filter_map(|(bit, kind)| (mask & (1 << bit) != 0).then_some(kind));
            let candidate = order.clone().nth(index)?;
            slots
                .iter()
                .all(|slot| {
                    let expected = order.next();
                    let printed = slot
                        .face
                        .as_deref()
                        .and_then(|id| self.cards.get_by_alias(id))
                        .and_then(|card| card.card_type.as_deref());
                    slot.kind
                        .as_deref()
                        .into_iter()
                        .chain(printed)
                        .all(|known| Some(known) == expected)
                })
                .then_some(candidate)
        });
        let first = candidates.next()?;
        candidates.all(|other| other == first).then_some(first)
    }

    pub(super) fn note_icebelt_draws(
        &mut self,
        source: i64,
        owner: i64,
        cards: [i64; 2],
        logged: &[Option<String>; 2],
        both_non_minions: bool,
    ) {
        use super::session::IcebeltDraw;
        if owner <= 0
            || owner != self.related_player_id(hm_contract::types::MatchSide::Opp)
            || self.assembled_halves(source).is_some()
            || cards[0] == cards[1]
        {
            return;
        }
        let mut types = logged
            .each_ref()
            .map(|kind| kind.as_deref().and_then(icebelt_public_type));
        for (index, entity) in cards.iter().enumerate() {
            let Some(hand) = self.cs.opp_hand.get(entity) else {
                return;
            };
            let printed = hand
                .visible_card_id()
                .and_then(|id| self.cards.get_by_alias(id))
                .and_then(|card| icebelt_public_type(card.card_type.as_deref()?));
            if types[index]
                .zip(printed)
                .is_some_and(|(logged, card)| logged != card)
            {
                return;
            }
            types[index] = types[index].or(printed);
        }
        if types == [Some("MINION"); 2] {
            return;
        }
        let both_non_minions = both_non_minions && !types.contains(&Some("MINION"));
        for (index, entity) in cards.iter().enumerate() {
            let other = 1 - index;
            let evidence = match (types[index], types[other]) {
                (Some(kind), _) => Some(IcebeltDraw::PublicType(kind)),
                (None, _) if both_non_minions => Some(IcebeltDraw::NonMinion),
                (None, Some("MINION")) => Some(IcebeltDraw::NonMinion),
                (None, None) => Some(IcebeltDraw::Partner(cards[other])),
                _ => None,
            };
            if let Some(hand) = self.cs.opp_hand.get_mut(entity) {
                hand.icebelt_draw = evidence;
            }
        }
    }

    pub(super) fn reveal_icebelt_partner(&mut self, entity: i64, owner: i64, card_id: &str) {
        use super::session::IcebeltDraw;
        let Some(IcebeltDraw::Partner(other)) = self
            .cs
            .opp_hand
            .get(&entity)
            .and_then(|hand| hand.icebelt_draw)
        else {
            return;
        };
        if owner <= 0 || owner != self.related_player_id(hm_contract::types::MatchSide::Opp) {
            return;
        }
        let Some(kind) = self
            .cards
            .get_by_alias(card_id)
            .and_then(|card| icebelt_public_type(card.card_type.as_deref()?))
        else {
            return;
        };
        if let Some(partner) = self
            .cs
            .opp_hand
            .get_mut(&other)
            .filter(|h| h.icebelt_draw == Some(IcebeltDraw::Partner(entity)))
        {
            partner.icebelt_draw = (kind == "MINION").then_some(IcebeltDraw::NonMinion);
        }
    }
    /* ═══════════ 事件侧 ═══════════ */

    /// `SUB_SPELL_END` 按 prefab 分派：黑角的 DeckBurn 在这里；驯服宠物 / 迁徙的雷象 / 自由漫步的
    /// `CATAFX_TamePet_*`（Q17 5b，`constructed.rs::note_tame_pet_sub_spell`）自己按 prefab 与来源卡过滤。战棋不发，收到也不记。
    ///
    /// DeckBurn 是通用复用特效（prefab 名 `ReuseFX_Generic_*`），只在来源卡就是黑角 `CATA_720` 时记账：别的牌
    /// 将来若复用同一特效，不能混进黑角的汇总清单。
    pub(super) fn on_sub_spell_end(&mut self, ev: SubSpellEndEv<'_>) {
        if self.bg.bg_mode {
            return;
        }
        if !ev.deck_draw_or_burn
            && self.cs.my_player_id > 0
            && ev.controller == self.cs.my_player_id
        {
            if let Some(target_card) = self
                .rules
                .card_families()
                .and_then(|f| f.kingslayer_whiff_target(ev.source_card_id))
                .map(str::to_owned)
            {
                let base_target = crate::card_id::strip_set_prefix(&target_card);
                // R17.8-03 [P0]：Kingslayers 空发公开证明对手牌库内已无目标卡：
                // 1. 公开清除全部匹配 `base_target` 的 `deck_known.opp` 与 `opp_known_shuffled_targets`；
                // 2. 严禁按私有 `entity_id` 在多张暗手牌中精确点位，仅当符合公开来源条件的隐藏手牌槽
                //    总数恰好 == 1 时才标记该唯一手牌槽。
                let deck_eids: Vec<i64> = self
                    .cs
                    .history
                    .deck_known
                    .opp
                    .iter()
                    .filter(|(_, entry)| {
                        crate::card_id::strip_set_prefix(&entry.card_id) == base_target
                    })
                    .map(|(&eid, _)| eid)
                    .collect();
                for eid in deck_eids {
                    self.drop_deck_known_side(eid, false);
                }
                let mut matched_targets: Vec<(String, i64)> = Vec::new();
                self.cs
                    .history
                    .opp_known_shuffled_targets
                    .retain(|_, (cid, shuffled_turn)| {
                        if crate::card_id::strip_set_prefix(cid) == base_target {
                            matched_targets.push((cid.clone(), *shuffled_turn));
                            false
                        } else {
                            true
                        }
                    });
                if let Some((cid, _)) = matched_targets.first() {
                    let from_setup = matched_targets
                        .iter()
                        .any(|(_, shuffled_turn)| *shuffled_turn == 0);
                    let min_turn = matched_targets
                        .iter()
                        .map(|(_, shuffled_turn)| *shuffled_turn)
                        .min()
                        .unwrap_or(0);
                    let eligible_slots: Vec<i64> = self
                        .cs
                        .opp_hand
                        .iter()
                        .filter(|(_, h)| {
                            self.projected_opp_hand_card_id(h).is_none()
                                && if from_setup {
                                    matches!(
                                        h.origin,
                                        hm_contract::types::OppHandOrigin::Drawn
                                            | hm_contract::types::OppHandOrigin::Start
                                    )
                                } else {
                                    h.origin == hm_contract::types::OppHandOrigin::Drawn
                                        && (h.turn <= 0 || h.turn >= min_turn)
                                }
                        })
                        .map(|(&eid, _)| eid)
                        .collect();
                    if eligible_slots.len() == 1 {
                        if let Some(hand) = self.cs.opp_hand.get_mut(&eligible_slots[0]) {
                            hand.card_id = Some(cid.clone());
                        }
                    }
                }
            }
        }
        if crate::card_id::grants_bwonsamdi_boon(ev.source_card_id) {
            if let Some(target) = ev.result_entity_id.filter(|target| {
                ev.targets == [*target] && *target != ev.source_entity_id && ev.controller > 0
            }) {
                let existing = self
                    .cs
                    .opp_hand
                    .get(&target)
                    .and_then(|hand| self.projected_opp_hand_card_id(hand));
                if existing.is_some_and(|id| id != crate::card_id::BWONSAMDI) {
                    return;
                }
                self.settle_pending_deck_exit(target, crate::card_id::BWONSAMDI, false);
                if self.cs.my_player_id > 0 && ev.controller != self.cs.my_player_id {
                    if let Some(hand) = self.cs.opp_hand.get_mut(&target) {
                        hand.identified_by_bwonsamdi_boon = true;
                    }
                    self.drop_deck_known(target);
                } else if ev.controller == self.cs.my_player_id {
                    if let Some(face) = self
                        .cs
                        .my_hand
                        .get_mut(&target)
                        .filter(|face| face.is_empty())
                    {
                        *face = crate::card_id::BWONSAMDI.into();
                    }
                }
                if let Some(minion) = self.cs.minions_in_play.get_mut(&target).filter(|minion| {
                    minion.controller == ev.controller && minion.card_id.is_empty()
                }) {
                    minion.card_id = crate::card_id::BWONSAMDI.into();
                }
            }
            return;
        }
        if ev.prefab == crate::log::power::CHEESE_UPGRADE {
            self.note_cheese_upgrade(ev.source_entity_id, ev.controller);
            return;
        }
        if ev.prefab == crate::log::power::HOGDRIVER_CHARGE_FX {
            let opp_pid = self.related_player_id(MatchSide::Opp);
            if opp_pid > 0
                && ev.controller == opp_pid
                && self
                    .rules
                    .card_families()
                    .is_some_and(|f| f.is_hogdriver_draw_source(ev.source_card_id))
                && self.assembled_halves(ev.source_entity_id).is_none()
            {
                if let Some(draws) = self.cs.hogdriver_draws.shift_remove(&ev.source_entity_id) {
                    for eid in draws {
                        if let Some(hand) = self.cs.opp_hand.get_mut(&eid) {
                            if hand.visible_card_id().is_none() && hand.icebelt_draw.is_none() {
                                hand.icebelt_draw =
                                    Some(super::session::IcebeltDraw::PublicType("MINION"));
                            }
                        }
                    }
                }
            }
            return;
        }
        if ev.prefab == crate::log::power::TWILIGHT_MEDIUM_DECK_FX {
            if ev.controller > 0 && self.cs.my_player_id > 0 {
                let mine = ev.controller == self.cs.my_player_id;
                let side = if mine { MatchSide::Me } else { MatchSide::Opp };
                let top_card = if mine {
                    &self.cs.history.deck_known.mine
                } else {
                    &self.cs.history.deck_known.opp
                }
                .iter()
                .find(|(_, e)| {
                    e.position
                        == Some(hm_contract::types::DeckPosition::Named(
                            hm_contract::types::DeckPositionNamed::Top,
                        ))
                })
                .map(|(&eid, e)| (eid, e.card_id.clone()));
                if let Some((top_eid, top_cid)) = top_card {
                    let reduction = self.old_god_cost_reduction(side, &top_cid);
                    let known_map = if mine {
                        &mut self.cs.history.deck_known.mine
                    } else {
                        &mut self.cs.history.deck_known.opp
                    };
                    if let Some(entry) = known_map.get_mut(&top_eid) {
                        entry.observed_cost = Some(0);
                        entry.observed_old_god_reduction = reduction;
                    }
                    self.cs.entity_cost.insert(top_eid, 0);
                } else {
                    let pending = if mine {
                        &mut self.cs.top_deck_zero_cost.mine
                    } else {
                        &mut self.cs.top_deck_zero_cost.opp
                    };
                    *pending = pending.saturating_add(1);
                }
            }
            return;
        }
        if ev.prefab == crate::log::power::ARCANOMICON_SPAWN {
            if ev.source_card_id == crate::card_id::ARCANOMICON
                && ev.controller == self.related_player_id(hm_contract::types::MatchSide::Opp)
                && ev.controller > 0
                && ev.targets.len() == crate::card_id::ARCANOMICON_LEYLINES.len()
            {
                for (&entity, id) in ev.targets.iter().zip(crate::card_id::ARCANOMICON_LEYLINES) {
                    if self.cs.displayed_hand_creators.get(&entity) != Some(&ev.source_entity_id) {
                        continue;
                    }
                    if let Some(card) = self.cs.opp_hand.get_mut(&entity).filter(|card| {
                        card.visible_card_id().is_none()
                            && card
                                .creator_card_id
                                .as_deref()
                                .is_none_or(|raw| raw == ev.source_card_id)
                    }) {
                        card.arcanomicon_leyline = Some((ev.source_entity_id, id));
                    }
                }
            }
            return;
        }
        if ev.prefab == crate::log::power::AYA_COIN_TRANSFORM_PREFAB {
            if let Some(batch) = ev
                .aya_coin_batch
                .filter(|_| ev.controller > 0 && ev.controller != self.cs.my_player_id)
            {
                self.note_aya_coin_transform(batch, ev.source_entity_id, ev.controller, ev.targets);
                return;
            }
            for entity in ev.targets {
                let Some((origin, turn, is_hidden)) = self.cs.opp_hand.get(entity).map(|card| {
                    (
                        card.origin,
                        card.turn,
                        self.projected_opp_hand_card_id(card).is_none(),
                    )
                }) else {
                    continue;
                };
                // R17.10-03：阿雅莲花币变形兜底分支（`aya_coin_batch == None`）同样对称失效
                // `opp_known_shuffled_targets`，严禁私有 `entity_id` 删表。
                if is_hidden {
                    self.invalidate_opp_shuffled_targets_on_hidden_hand_slot(origin, turn);
                } else {
                    self.cs
                        .history
                        .opp_known_shuffled_targets
                        .shift_remove(entity);
                }
                self.cs.coin_entities.entry(*entity).or_default();
            }
            return;
        }
        if ev.source_card_id == crate::card_id::SCION_OF_INSIGHT
            && ev.controller == self.related_player_id(hm_contract::types::MatchSide::Opp)
            && ev.controller > 0
            && ev.targets == [ev.source_entity_id]
        {
            if let Some(index) = crate::log::power::SCION_RUNE_PREFABS
                .iter()
                .position(|&prefab| prefab == ev.prefab)
            {
                if let Some(pick) = ev
                    .result_entity_id
                    .and_then(|id| self.cs.opp_hand.get_mut(&id))
                    .filter(|pick| pick.card_id.as_deref().is_none_or(str::is_empty))
                {
                    pick.scion_runes |= 1 << index;
                    let entity = pick.entity_id;
                    self.remember_scion_choice(entity, None);
                }
                return;
            }
        }
        self.note_tame_pet_sub_spell(
            ev.prefab,
            ev.source_entity_id,
            ev.source_card_id,
            ev.controller,
        );
        if ev.prefab == DECK_BURN_PREFAB && strip_set_prefix(ev.source_card_id) == BLACKHORN {
            self.note_deck_burn(ev);
        }
    }

    fn note_aya_coin_transform(
        &mut self,
        batch: i64,
        source_entity: i64,
        controller: i64,
        targets: &[i64],
    ) {
        self.note_opp_aya_resolution(source_entity, controller, batch);
        let variant = self
            .cs
            .aya_choices
            .get(&source_entity)
            .filter(|choice| choice.batch == Some(batch))
            .map_or(AyaCoinVariant::Pending, |choice| choice.variant);
        for entity in targets {
            let Some((already_confirmed, origin, turn, is_hidden)) =
                self.cs.opp_hand.get(entity).map(|card| {
                    (
                        card.confirmed_aya_coin()
                            .is_some_and(|coin| coin.batch == batch),
                        card.origin,
                        card.turn,
                        self.projected_opp_hand_card_id(card).is_none(),
                    )
                })
            else {
                continue;
            };
            if already_confirmed {
                continue;
            }
            // R17.9-01：阿雅手内原地变形同样对称失效 `opp_known_shuffled_targets`，严禁私有 `entity_id` 删表。
            if is_hidden {
                self.invalidate_opp_shuffled_targets_on_hidden_hand_slot(origin, turn);
            } else {
                self.cs
                    .history
                    .opp_known_shuffled_targets
                    .shift_remove(entity);
            }
            let Some(card) = self.cs.opp_hand.get_mut(entity) else {
                continue;
            };
            // 原地变为阿雅莲花币时彻底清空旧身份、旧展示创建者与旧来源上下文，避免残留前任生成池（如 CATA_200）
            let was_ascent = card.ascent.is_some();
            card.reset_for_identity_change();
            card.card_id = None;
            if was_ascent {
                self.cs.entity_cost.shift_remove(entity);
                self.cs.history.old_god_cost_reads.shift_remove(entity);
            }
            self.cs.displayed_hand_creators.shift_remove(entity);
            self.cs.history.entity_drawers.shift_remove(entity);
            card.creator_card_id = Some(crate::card_id::AYA.to_owned());
            card.aya_coin = Some(AyaCoinTransform {
                batch,
                source_entity,
                variant,
            });
        }
    }

    pub(super) fn note_opp_aya_resolution(&mut self, source: i64, controller: i64, batch: i64) {
        if controller <= 0 || controller == self.cs.my_player_id || self.bg.bg_mode {
            return;
        }
        let pending = AyaSourceChoice {
            controller,
            batch: Some(batch),
            variant: AyaCoinVariant::Pending,
        };
        let choice = self.cs.aya_choices.entry(source).or_insert(pending);
        if choice.controller != controller || choice.batch.is_none_or(|old| old < batch) {
            *choice = pending;
        }
        if self
            .cs
            .opp_aya_replacement
            .is_none_or(|old| old.batch < batch)
        {
            self.cs.opp_aya_replacement = Some(AyaCoinTransform {
                batch,
                source_entity: source,
                variant: AyaCoinVariant::Pending,
            });
        }
    }

    pub(super) fn note_aya_coin_reveal(&mut self, entity: i64, card_id: &str) {
        let Some(card) = self.cs.opp_hand.get_mut(&entity) else {
            return;
        };
        let coin = card.confirmed_aya_coin();
        let Some(id) = crate::card_id::aya_coin_variant(card_id) else {
            card.aya_coin = None;
            if !crate::card_id::is_the_coin(card_id) {
                card.coin_birth = None;
            }
            return;
        };
        let Some(coin) = coin else { return };
        let variant = match coin.variant {
            AyaCoinVariant::Pending => AyaCoinVariant::Confirmed(id),
            AyaCoinVariant::Confirmed(previous) if previous == id => coin.variant,
            AyaCoinVariant::Confirmed(_) | AyaCoinVariant::Conflicting => {
                AyaCoinVariant::Conflicting
            }
        };
        if let Some(source) = self.cs.aya_choices.get_mut(&coin.source_entity) {
            if source.batch == Some(coin.batch) {
                source.variant = variant;
            }
        }
        if let Some(active) = self
            .cs
            .opp_aya_replacement
            .as_mut()
            .filter(|c| c.batch == coin.batch)
        {
            active.variant = variant;
        }
        for card in self.cs.opp_hand.values_mut() {
            if let Some(coin) = card
                .aya_coin
                .as_mut()
                .filter(|other| other.batch == coin.batch)
            {
                coin.variant = variant;
            }
        }
    }

    pub(super) fn note_local_aya_choice(&mut self, source: i64, controller: i64, card_id: &str) {
        if controller <= 0 || controller != self.cs.my_player_id || self.bg.bg_mode {
            return;
        }
        if let Some(id) = crate::card_id::aya_coin_variant(card_id) {
            self.cs.aya_choices.insert(
                source,
                AyaSourceChoice {
                    controller,
                    batch: None,
                    variant: AyaCoinVariant::Confirmed(id),
                },
            );
        }
    }

    pub(super) fn aya_related(
        &self,
        side: MatchSide,
        entity: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        use crate::card_id::{aya_coin_options, AYA};
        let controller = self.related_player_id(side);
        let chosen = entity.and_then(|entity| {
            let card = self.cs.minions_in_play.get(&entity)?;
            let choice = self.cs.aya_choices.get(&entity)?;
            if strip_set_prefix(&card.card_id) != AYA
                || card.controller != controller
                || choice.controller != controller
            {
                return None;
            }
            match choice.variant {
                AyaCoinVariant::Confirmed(id) => Some(id),
                AyaCoinVariant::Pending | AyaCoinVariant::Conflicting => None,
            }
        });
        let cards: Vec<_> = match chosen {
            Some(id) => self
                .cards
                .get_by_alias(id)
                .map(CardData::to_lite)
                .into_iter()
                .collect(),
            None => aya_coin_options()
                .iter()
                .filter_map(|id| self.cards.get_by_alias(id).map(CardData::to_lite))
                .collect(),
        };
        (!cards.is_empty()).then_some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            cards,
            ..DynamicRelatedVM::default()
        })
    }

    /// DeckBurn 特效结束：`Targets[i]` 就是这次烧掉的牌，身份取它们**烧掉那一刻**的卡号——同一块里先于
    /// `SUB_SPELL_END` 到的 DECK→GRAVEYARD 区移动已把带卡号的那张写进 `grave_entity_cards`。来源实体连所在块
    /// 都解析不出（0）时不知道是谁烧的，不记；烧掉那一刻没揭示身份的记空串，候选时只计数。
    fn note_deck_burn(&mut self, ev: SubSpellEndEv<'_>) {
        if ev.source_entity_id <= 0 || ev.targets.is_empty() {
            return;
        }
        let cards: Vec<String> = ev
            .targets
            .iter()
            .map(|target| self.deck_exit_identity(*target).unwrap_or_default())
            .collect();
        let entry = self
            .cs
            .history
            .deck_burned_by
            .entry(ev.source_entity_id)
            .or_default();
        if ev.controller > 0 {
            entry.controller = ev.controller;
        }
        entry.cards.extend(cards);
    }

    /// 被烧实体烧掉那一刻的身份：进墓地的区移动带卡号时 `note_grave_entity_card` 记下的那一个
    /// （`SessionHistory::grave_entity_cards`）。不退回 `*_deck_origin`——那是「离库时」记下的身份，只在
    /// 带身份回到牌库时才刷新，离库后变形、再隐藏着洗回牌库、再被烧掉的牌会被记成旧卡；
    /// 烧掉时没揭示就是不知道，不拿旧身份猜。
    fn deck_exit_identity(&self, entity_id: i64) -> Option<String> {
        self.cs
            .grave_entity_cards
            .get(&entity_id)
            .filter(|id| !id.is_empty())
            .cloned()
    }

    /// 区移动里读块发起实体 / PLAY 目标实体。在区移动流水线之后调用：对手手牌登记
    /// （`track_opp_hand_enter`）已经写好，这里只给它补身份。回溯的逆向区移动（GAME_RESET 块）不是效果，不读。
    pub(super) fn note_block_source_zone(&mut self, ev: &ZoneEv<'_>) {
        use crate::card_id::{HUNGERING_ANCIENT, HUNGERING_ANCIENT_FEED};

        if self.bg.bg_mode || ev.synthesized_snapshot {
            return;
        }
        let ctx = ev.block_ctx;
        if ctx.in_game_reset {
            return;
        }
        // 变异体自己的打出推迟到 PLAY 块尾才到：块内先进手的复制已在 `mutant_copies` 里等着
        if is_play_move(ev) && strip_set_prefix(ev.card_id) == MUTANT {
            self.resolve_mutant_copies(ev.entity_id, ctx.play_target_entity);
        }
        let Some(actor) = ctx.block_source_entity else {
            return;
        };
        // 发起实体的卡号：块内移动的那张不是发起者自己时解析器才给（抽牌来源同一字段）
        let actor_card = ctx.draw_source_card_id.as_deref().map(strip_set_prefix);
        let owner = ev.from_controller.unwrap_or(ev.controller);
        match (actor_card, ev.from, ev.to) {
            (Some(GEMSTONE_HOARDER), "HAND", "GRAVEYARD") if !ev.being_played => {
                note_actor_card(
                    &mut self.cs.history.discarded_by_entity,
                    actor,
                    owner,
                    ev.card_id,
                );
            }
            (Some(GEMSTONE_HOARDER), _, "HAND") => self.note_hoarder_return(actor, ev),
            (Some(HUNGERING_ANCIENT | HUNGERING_ANCIENT_FEED), _, "HAND") => {
                self.note_ancient_return(actor, ev)
            }
            (Some(EXCAVATOR), "DECK", "GRAVEYARD") => {
                note_actor_card(
                    &mut self.cs.history.excavator_removed,
                    actor,
                    owner,
                    ev.card_id,
                );
            }
            (Some(MUTANT), _, "HAND") => self.note_mutant_copy(actor, ev),
            (Some(card), "PLAY", "SETASIDE" | "REMOVEDFROMGAME")
                if self.rules.counter_table_contains(
                    crate::tracker::rules_api::CounterTable::AnachronosIds,
                    card,
                ) =>
            {
                let eff_ctrl = ctx.block_controller;
                let is_minion = ev.card_type == Some("MINION")
                    || (ev.card_type.is_none()
                        && self
                            .cards
                            .get_by_alias(ev.card_id)
                            .is_some_and(|c| c.card_type.as_deref() == Some("MINION")));
                if eff_ctrl > 0 && !ev.card_id.is_empty() && is_minion {
                    self.cs
                        .anachronos_banished
                        .push(crate::tracker::session::AnachronosBanished {
                            effect_controller: eff_ctrl,
                            minion_owner: owner,
                            card_id: ev.card_id.to_owned(),
                        });
                }
            }
            (Some(card), "HAND", "SETASIDE")
                if owner > 0
                    && self.rules.counter_table_contains(
                        crate::tracker::rules_api::CounterTable::RuniGuardianIds,
                        card,
                    ) =>
            {
                self.cs
                    .runi_stored_cards
                    .entry(owner)
                    .or_default()
                    .push(ev.card_id.to_owned());
            }
            _ => {}
        }
    }

    fn note_ancient_return(&mut self, actor: i64, ev: &ZoneEv<'_>) {
        use crate::card_id::HUNGERING_ANCIENT_FEED;

        if !ev.card_id.is_empty()
            || ev.controller <= 0
            || ev.controller == self.cs.my_player_id
            || matches!(ev.from, "DECK" | "HAND")
            || ev.block_ctx.block_controller != ev.controller
        {
            return;
        }
        let creator = ev
            .block_ctx
            .creator_entity_id
            .map(std::num::NonZeroI64::get);
        let displayed = ev.block_ctx.origin.as_deref().and_then(|origin| {
            origin
                .displayed_creator
                .as_ref()
                .map(|creator| creator.entity_id)
                .filter(|&id| id > 0)
        });
        let link = ev.block_ctx.ancient_feed_return;
        let agrees = |id| id == actor || link.is_some_and(|(host, _)| id == host);
        if creator.or(displayed).is_none()
            || creator.is_some_and(|id| !agrees(id))
            || displayed.is_some_and(|id| !agrees(id))
        {
            return;
        }
        let card_id = if ev.block_ctx.draw_source_card_id.as_deref() == Some(HUNGERING_ANCIENT_FEED)
        {
            // 物理「喂我」附魔直接指向此处退回手牌的唯一随从。
            link.and_then(|(_, target)| self.deck_exit_identity(target))
        } else {
            // 当所有关联随从都是同名牌时，宿主仍可唯一确定该卡面身份。
            self.enchant_linked_cards(actor, HUNGERING_ANCIENT_FEED)
                .and_then(|cards| single_identity(&cards))
        };
        if let Some(card) = self.cs.opp_hand.get_mut(&ev.entity_id) {
            if card.card_id.is_none() {
                card.card_id = card_id;
            }
        }
    }

    /// 囤积者的返还按附魔指向的公开弃牌实体识别。缺附魔时可用该囤积者唯一的已知弃牌。
    fn note_hoarder_return(&mut self, hoarder: i64, ev: &ZoneEv<'_>) {
        if !ev.card_id.is_empty()
            || ev.controller == self.cs.my_player_id
            || ev.from == "DECK"
            || ev
                .block_ctx
                .creator_entity_id
                .is_some_and(|id| id.get() != hoarder)
        {
            return;
        }
        let linked = self
            .enchant_linked_cards(hoarder, HOARDED_GEMSTONE)
            .filter(|cards| !cards.is_empty());
        let observed = self.cs.history.discarded_by_entity.get(&hoarder);
        let candidates = linked
            .as_deref()
            .or_else(|| observed.map(|entry| entry.cards.as_slice()));
        let Some(card_id) = candidates.and_then(single_identity) else {
            return;
        };
        if let Some(rec) = self.cs.opp_hand.get_mut(&ev.entity_id) {
            if rec.card_id.is_none() {
                rec.card_id = Some(card_id);
            }
        }
    }

    /// 变异体的块里有身份未知的牌进对手手牌：先记下，等它自己的打出区移动带来目标实体。
    fn note_mutant_copy(&mut self, mutant: i64, ev: &ZoneEv<'_>) {
        if !ev.card_id.is_empty()
            || ev.controller == self.cs.my_player_id
            || !self.cs.opp_hand.contains_key(&ev.entity_id)
        {
            return;
        }
        self.cs
            .mutant_copies
            .entry(mutant)
            .or_default()
            .push(ev.entity_id);
    }

    /// 变异体打出（PLAY 块尾）：目标身份已知时直接定身份，未知时建立双向复制链接，任一侧揭示即互传。
    fn resolve_mutant_copies(&mut self, mutant: i64, target: Option<i64>) {
        let Some(copies) = self.cs.mutant_copies.shift_remove(&mutant) else {
            return;
        };
        let Some(target) = target.filter(|&id| id > 0) else {
            return;
        };
        let known = self
            .cs
            .opp_hand
            .get(&target)
            .and_then(|rec| rec.card_id.clone())
            .filter(|id| !id.is_empty());
        for copy in copies {
            if let Some(identity) = &known {
                if let Some(rec) = self.cs.opp_hand.get_mut(&copy) {
                    if rec.card_id.is_none() {
                        rec.card_id = Some(identity.clone());
                    }
                }
            }
            self.link_opp_hand_copies(copy, target);
        }
    }

    pub(super) fn note_scythe_consumed(&mut self, ev: &ZoneEv<'_>) {
        if !ev.block_ctx.scythe_consumed
            || ev.block_ctx.in_game_reset
            || ev.synthesized_snapshot
            || ev.controller <= 0
            || ev.entity_id <= 0
            || !matches!(ev.from, "CREATED" | "DECK")
            || !matches!(ev.to, "GRAVEYARD" | "REMOVEDFROMGAME")
            || self
                .cards
                .get_by_alias(ev.card_id)
                .and_then(|card| card.card_type.as_deref())
                != Some("MINION")
        {
            return;
        }
        let sides = &mut self.cs.history.scythe_consumed;
        let cards = if ev.controller == self.cs.my_player_id {
            &mut sides.mine
        } else {
            &mut sides.opp
        };
        cards
            .entry(ev.entity_id)
            .or_insert_with(|| ev.card_id.to_owned());
    }

    /* ═══════════ 候选 / 关联 ═══════════ */

    /// 悬停黑角 / 囤积者 / 挖掘工的动态关联（照 Q8 历史池的形状）。`None` = 不是这几张；
    /// `Some(None)` = 是，但此刻没东西或拿不准，整块不出。
    pub(super) fn r12_block_source_related(
        &self,
        card_id: &str,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<Option<DynamicRelatedVM>> {
        match strip_set_prefix(card_id) {
            BLACKHORN => Some(self.actor_cards_related(
                &self.cs.history.deck_burned_by,
                side,
                entity_id,
                BURNED_TITLE_KEY,
            )),
            GEMSTONE_HOARDER => Some(self.actor_cards_related(
                &self.cs.history.discarded_by_entity,
                side,
                entity_id,
                DISCARDED_TITLE_KEY,
            )),
            EXCAVATOR => Some(self.relic_miner_related(card_id, side, entity_id)),
            "RLK_214t" => {
                let ledger = &self.cs.history.scythe_consumed;
                let cards = if side == MatchSide::Me {
                    &ledger.mine
                } else {
                    &ledger.opp
                };
                let cards: Vec<_> = cards
                    .values()
                    .filter_map(|id| {
                        self.cards
                            .get_by_alias(id)
                            .map(crate::cards_db::CardData::to_lite)
                    })
                    .collect();
                Some((!cards.is_empty()).then_some(DynamicRelatedVM {
                    kind: DynamicRelatedKind::Genpool,
                    cards,
                    ..DynamicRelatedVM::default()
                }))
            }
            _ => None,
        }
    }

    /// 某个实体名下的卡号（给了实体就只看它；没给按查询方汇总该方所有同名实体的）。空串 = 身份未揭示。
    /// 汇总在历史有缺口时回 `None`（整块不出）：缺口期间打出的那只整条缺失，汇总清单不能当完整的给
    /// （与通用弃牌池 / 阵亡池同口径）；按实体查的那只记下了就是完整的，照常给。
    fn actor_cards_of(
        &self,
        ledger: &IndexMap<i64, ActorCards>,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<Vec<String>> {
        match entity_id {
            Some(entity_id) => Some(
                ledger
                    .get(&entity_id)
                    .map(|actor| actor.cards.clone())
                    .unwrap_or_default(),
            ),
            None if self.cs.play_timeline.has_gap() => None,
            None => {
                let pid = self.related_player_id(side);
                Some(
                    ledger
                        .values()
                        .filter(|actor| pid > 0 && actor.controller == pid)
                        .flat_map(|actor| actor.cards.iter().cloned())
                        .collect(),
                )
            }
        }
    }

    /// 烧掉 / 弃掉的牌列成卡表：同一张烧了两份就列两份（是账不是池）；身份未揭示或卡库查不到的只计数。
    fn actor_cards_related(
        &self,
        ledger: &IndexMap<i64, ActorCards>,
        side: MatchSide,
        entity_id: Option<i64>,
        title_key: &str,
    ) -> Option<DynamicRelatedVM> {
        let ids = self.actor_cards_of(ledger, side, entity_id)?;
        let mut unknown = 0_i64;
        let mut cards: Vec<CardData> = Vec::new();
        for id in &ids {
            match self.cards.get_by_alias(id).filter(|_| !id.is_empty()) {
                Some(card) => cards.push(card.clone()),
                None => unknown += 1,
            }
        }
        if cards.is_empty() && unknown == 0 {
            return None;
        }
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some(title_key.to_owned()),
            cards: sort_gen_pool(cards).iter().map(CardData::to_lite).collect(),
            unknown_count: (unknown > 0).then_some(unknown),
            ..DynamicRelatedVM::default()
        })
    }

    /// 挖掘工的发现池：被消灭那张的稀有度 × 本职业 + 中立的发现池（规则层现成的 `rarity` 过滤器，
    /// 职业未知时由 `related_filter` 隐藏）。没记到 / 身份未揭示 / 卡库没稀有度 / 几张稀有度不一致 → 不出；
    /// 不带实体的汇总在历史有缺口时 → 不出（缺口期间那只漏掉会错放行「稀有度一致」）。
    fn relic_miner_related(
        &self,
        card_id: &str,
        side: MatchSide,
        entity_id: Option<i64>,
    ) -> Option<DynamicRelatedVM> {
        let mut rarity: Option<String> = None;
        for removed in self.actor_cards_of(&self.cs.history.excavator_removed, side, entity_id)? {
            let found = self
                .cards
                .get_by_alias(&removed)
                .filter(|_| !removed.is_empty())?
                .rule_rarity()?;
            if rarity.as_ref().is_some_and(|known| *known != found) {
                return None;
            }
            rarity = Some(found);
        }
        let filter = GenPoolFilter {
            rarity: Some(rarity?),
            ..GenPoolFilter::default()
        };
        self.related_filter(card_id, &filter, side, entity_id)
    }
}

/// 往某个发起实体名下记一张（空串 = 身份未揭示）；控制者只在解析得出时覆盖。
fn note_actor_card(
    ledger: &mut IndexMap<i64, ActorCards>,
    actor: i64,
    controller: i64,
    card_id: &str,
) {
    let entry = ledger.entry(actor).or_default();
    if controller > 0 {
        entry.controller = controller;
    }
    entry.cards.push(card_id.to_owned());
}

/// 一批记录里唯一确定的身份：至少一张、全部已揭示且同一卡号；否则 `None`（不猜）。
fn single_identity(cards: &[String]) -> Option<String> {
    let first = cards.first().filter(|id| !id.is_empty())?;
    cards.iter().all(|id| id == first).then(|| first.clone())
}
