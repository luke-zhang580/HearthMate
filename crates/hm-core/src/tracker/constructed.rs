//! 构筑会话的事件处理。
//!
//! 事件处理通过 `impl Tracker` 更新同一会话；`hm-core` 回归用例与 `hm-golden` 整局重放覆盖这些入口。
//!
//! # 换区主流程（顺序有语义）
//!
//!
//! 1. `apply_deck_zone` —— 牌库侧扣减 / 挂账 / 销账（按**移动前**控制者分边）
//! 2. `apply_hand_zone` —— 离手清理（含非卡组牌打出计数采样，须在登记删除前）
//! 3. `apply_dest_zone` —— 去向方结算
//! 4. `apply_secrets_zone` —— 奥秘区进出
//! 5. `collect_grave` —— 墓地收集
//! 6. `track_effects_zone` —— 武器 / 任务 / 地标
//! 7. `track_minions_in_play` —— 场上随从登记最后更新：
//!    奥秘触发看到的必须是「移动前」的场面

use std::num::NonZeroI64;

use indexmap::{IndexMap, IndexSet};

use crate::card_id::{strip_set_prefix, ARCANE_SEAL, SPAWN_OF_CTHUN, WHISPERS_OF_THE_OLD_GODS};
use crate::events::{
    HandRecovery, PlayResolution, PlayTargetObservation, PowerEvent, SecretAction, ZoneBlockCtx,
};
use hm_contract::types::{DeckKnownSource, DeckPosition, EffectKind, MatchSide, OppHandOrigin};

use super::session::{
    board_entity_state, CreatorPoolActor, DeckKnownEntry, DiscoverSession, HandGained,
    HeldSpellCast, HeldSpellCasts, HeroVitals, PendingSpellCast, PlayedPoolEvidence, QuestTagCache,
    ReconnectBoardReplay, MAX_PENDING_CASTS,
};
use super::Tracker;
use crate::rules::secrets::{SecretTrigger, SecretTriggerCtx};
use crate::rules::special_counters::PlayerCounterTagKind;

mod reconnect_replay;

mod board_copy;
mod cheese;
mod deck_generation;
mod deck_ledger;
mod fins;

mod entity_tags;

mod spells;

mod bg_glue;

mod combat_reveal;
mod created_results;
mod opp_hand_enter;
mod plays_summons;
mod secrets_effects;
mod shaladrassil;
mod zone_flow;
/// 最近保留的发现会话数。
const RECENT_DISCOVERS_MAX: usize = 4;
/// 本局打出序列的保留条数。
pub const MAX_PLAY_TIMELINE: usize = 400;
/// 未来的时光流汇（过去的时光流汇 `TIME_436` 的衍生地标）。
const CONFLUX_FUTURE: &str = "TIME_436t2";

/// `zone` 事件的借用视图。
///
/// 分派时从 `PowerEvent::Zone` 借出字段，供换区各步骤共用，避免重复匹配枚举。
#[derive(Debug, Clone, Copy)]
pub struct ZoneEv<'a> {
    pub entity_id: i64,
    pub card_id: &'a str,
    pub controller: i64,
    pub from: &'a str,
    pub to: &'a str,
    pub during_mulligan: bool,
    pub being_played: bool,
    pub setup_phase: bool,
    pub premium: i64,
    pub creator_card_id: Option<&'a str>,
    pub creator_dbf_id: Option<i64>,
    pub from_controller: Option<i64>,
    pub secret_triggered: bool,
    pub dormant: bool,
    pub deathrattle: bool,
    pub reborn: bool,
    pub card_type: Option<&'a str>,
    pub identity_changed: bool,
    pub synthesized_snapshot: bool,
    pub secret_triggered_in_play: bool,
    /// 解析器附带的块上下文（区移动只由解析器产生，恒有）。
    pub block_ctx: &'a ZoneBlockCtx,
}

impl<'a> ZoneEv<'a> {
    fn hand_recovery(&self) -> Option<&'a HandRecovery> {
        if self.from != "SETASIDE"
            || self.to != "HAND"
            || self.setup_phase
            || self.during_mulligan
            || self.synthesized_snapshot
            || self.identity_changed
        {
            return None;
        }
        self.block_ctx.hand_recovery.as_deref()
    }
}

/// `entityTag` 事件的借用视图。
#[derive(Debug, Clone, Copy)]
pub struct TagEv<'a> {
    pub entity_id: i64,
    pub controller: i64,
    pub card_id: &'a str,
    pub tag: &'a str,
    pub value: i64,
    pub card_type: Option<&'a str>,
    pub zone: Option<&'a str>,
}

/// `TAG_SCRIPT_DATA_NUM_*` 的观测值：解析器把畸形值记成 −1 作废观测（`power.rs` 的
/// `entity_tag_value`），负值一律读成 `None` =「这次观测作废」。消费侧拿到 `None` 不能保留旧值——旧值此刻还
/// 成不成立无从得知：四本计数器的账（深渊诅咒、死亡之翼减费、葛拉卡、基尔加丹）把该实体 / 控制者记成
/// **作废标记**（值 `None`，区别于「没见过」的无键），读的一侧回「不知道」、徽章任何模式都不出，直到下一次正常
/// 观测；阿沙隆的两格进化同理，作废的那格记 −1，`ashalon_adapt_names` 见到就整侧回「不知道」；`script_data_num1` / `2`
/// 两张表的读点本就把「无键」当不知道（学派充能、生成池费用），作废直接删键，效果进度另记作废实体集合
///（`script_data_invalid`）回「不知道」；`TAG_SCRIPT_DATA_NUM_6`（Q8 历史池 / 侦察兵牌库顶）作废同 0 一样清掉、消费侧查不到就不出。
/// 构筑里所有读 `TAG_SCRIPT_DATA_NUM_*` 的消费点都从这里取数。
fn script_num(ev: &TagEv<'_>) -> Option<i64> {
    (ev.value >= 0).then_some(ev.value)
}

/// `TAG_SCRIPT_DATA_NUM_1` → 1，其余（`NUM_2`）→ 2：作废标记按（实体, 标签）分开记的键。
fn script_data_slot(tag: &str) -> u8 {
    if tag == "TAG_SCRIPT_DATA_NUM_1" {
        1
    } else {
        2
    }
}

/// `reveal` 事件的借用视图。
#[derive(Debug, Clone, Copy)]
pub struct RevealEv<'a> {
    pub entity_id: i64,
    pub card_id: &'a str,
    pub controller: i64,
    pub zone: &'a str,
    pub premium: i64,
    pub identity_changed: Option<bool>,
    pub creator_dbf_id: Option<i64>,
    pub creator_card_id: Option<&'a str>,
}

/// `damage` 事件里构筑侧要读的字段。
#[derive(Debug, Clone, Copy)]
pub struct DamageEv<'a> {
    pub controller: i64,
    pub is_hero: bool,
    pub amount: i64,
    pub armor_absorbed: Option<i64>,
    pub attacker_entity_id: Option<i64>,
    pub attacker_controller: Option<i64>,
    pub attacker_is_minion: Option<bool>,
    pub secret_action: Option<&'a SecretAction>,
}

/// `attack` 事件里构筑侧要读的字段。
#[derive(Debug, Clone, Copy)]
struct AttackEv<'a> {
    attacker_controller: i64,
    attacker_is_hero: bool,
    target_controller: i64,
    target_is_hero: bool,
    target_has_divine_shield: Option<bool>,
    has_redirect_target: Option<bool>,
    attack_resolution: Option<&'a SecretAction>,
    action: Option<&'a SecretAction>,
}

/// 入队一条待结算奥秘排除推理的参数。
struct SecretTriggerQueue<'a> {
    trigger: SecretTrigger,
    extra: Option<&'a SecretTriggerCtx>,
    require_in_play_entity_id: Option<i64>,
    played_minion_entity_id: Option<i64>,
    play: Option<(PlayTargetObservation, Option<i64>)>,
    require_minion_target: bool,
    action: Option<&'a SecretAction>,
    attack_resolution: Option<&'a SecretAction>,
}

/// `powerBlockEnd` 事件的借用视图。
#[derive(Debug, Clone, Copy)]
pub struct PowerBlockEndEv<'a> {
    pub entity_id: i64,
    pub card_id: &'a str,
    pub controller: i64,
    /// `BLOCK_START` 的 `Target=` 实体；`Target=0` 为 `None`。
    pub target_entity_id: Option<i64>,
    /// 块结束时该控制者手牌各实体的 `(实体 id, ZONE_POSITION)`，站位缺失记 0。
    pub hand_positions: &'a [(i64, i64)],
    pub refreshed_costs: &'a [i64],
}

/// 纯净圣母 `BE_036`。
const MOTHER: &str = "BE_036";
/// 圣母给目标那张的减费；每隔 1 位少减 1，距离 ≥ 这个数不减。
const MOTHER_REDUCTION: i64 = 5;

/// 构筑英雄生命标签白名单。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeroVitalField {
    Health,
    Damage,
    Armor,
}

/// 构筑英雄生命标签对应的字段。
#[must_use]
fn constructed_hero_vital_field(tag: &str) -> Option<HeroVitalField> {
    match tag {
        "HEALTH" => Some(HeroVitalField::Health),
        "DAMAGE" => Some(HeroVitalField::Damage),
        "ARMOR" => Some(HeroVitalField::Armor),
        _ => None,
    }
}

impl Tracker {
    /* ═══════════ 卡库小工具（避免在借用冲突处克隆整张卡） ═══════════ */

    /// 按精确 id 查询卡面类型。
    fn card_type_exact(&self, card_id: &str) -> Option<String> {
        self.cards.get(card_id).and_then(|c| c.card_type.clone())
    }

    /// 按别名查询卡面类型。
    fn card_type_alias(&self, card_id: &str) -> Option<String> {
        self.cards
            .get_by_alias(card_id)
            .and_then(|c| c.card_type.clone())
    }

    fn zone_card_type(&self, ev: &ZoneEv<'_>) -> Option<String> {
        ev.card_type
            .filter(|t| !t.is_empty() && *t != "INVALID")
            .map(str::to_owned)
            .or_else(|| self.card_type_alias(ev.card_id))
            .or_else(|| {
                (ev.from == "PLAY" && self.cs.minions_in_play.contains_key(&ev.entity_id))
                    .then(|| "MINION".to_string())
            })
    }

    /// 按 dbfId 查询卡牌 id。
    fn card_id_of_dbf(&self, dbf_id: i64) -> Option<String> {
        self.cards.get_by_dbf(dbf_id).map(|c| c.id.clone())
    }

    /// 统一判定一个已知正控制者是否属于对手（`my_player_id` 已知、控制者非零且不同于我方；见 TRK-01）。
    #[inline]
    pub(super) fn is_opponent_controller(&self, controller: i64) -> bool {
        self.cs.my_player_id > 0 && controller > 0 && controller != self.cs.my_player_id
    }

    /* ═══════════ 事件分派 ═══════════ */

    fn apply_trust_fall_partner(
        &mut self,
        hand: i64,
        source: i64,
        controller: i64,
        revealed: &str,
        combined: Option<[i64; 2]>,
    ) {
        if !self.is_opponent_controller(controller) {
            return;
        }
        let (Some(slot), Some(card)) = (
            self.cs.opp_hand.get_mut(&hand),
            self.cards.get_by_alias(revealed),
        ) else {
            return;
        };
        let (Some(attack), Some(health)) = (card.attack, card.health) else {
            return;
        };
        let printed = combined.and_then(|[atk, hp]| {
            let a = atk.checked_sub(attack)?;
            let h = hp.checked_sub(health)?;
            (a >= 0 && h > 0).then_some([a, h])
        });
        let pick = slot.trust_fall.get_or_insert_with(|| {
            Box::new(super::session::TrustFallStats {
                source,
                bonus: [attack, health],
                printed: None,
            })
        });
        if pick.source == source && pick.bonus == [attack, health] && printed.is_some() {
            pick.printed = printed;
        }
    }

    fn handle_opp_hand_insight_event(&mut self, ev: &PowerEvent) {
        match ev {
            PowerEvent::DemonicDynamicsFinale {
                source,
                target,
                controller,
            } => {
                if self.is_opponent_controller(*controller) {
                    self.cs
                        .history
                        .demonic_finale_targets
                        .insert((*source, *target));
                }
            }
            PowerEvent::DarkGiftGranted {
                target,
                effect,
                card_id,
                controller,
            } => {
                if card_id == "EDR_100t8" && *controller > 0 && !self.bg.bg_mode {
                    self.deck_ends_mut(*controller)
                        .confirm_dream_target(*target);
                }
                if self.is_opponent_controller(*controller) && self.cards.is_dark_gift(card_id) {
                    self.cs
                        .opp_dark_gifts
                        .entry(*target)
                        .or_default()
                        .insert(*effect, card_id.clone());
                }
            }
            PowerEvent::TrustFallPartner {
                hand,
                source,
                controller,
                revealed,
                combined,
            } => {
                self.apply_trust_fall_partner(*hand, *source, *controller, revealed, *combined);
            }
            PowerEvent::SuspiciousGuessCopy {
                hand,
                received,
                source,
                source_card,
                controller,
                card_id,
            } => {
                if let Some((seq, gift)) = received {
                    let record = self
                        .cs
                        .history
                        .opp_play_products
                        .entry((*source, *seq))
                        .or_insert_with(|| super::session::PlayProducts {
                            source: source_card.clone(),
                            ..Default::default()
                        });
                    if record.source == *source_card {
                        record
                            .given_to_us
                            .entry(gift.get())
                            .or_insert_with(|| card_id.clone());
                    }
                }
                if self.is_opponent_controller(*controller) {
                    if let (Some(slot), Some(source_card)) = (
                        self.cs.opp_hand.get_mut(hand),
                        crate::card_id::suspicious_discoverer(source_card),
                    ) {
                        slot.confirmed_choice = Some(super::session::ChoiceIdentity {
                            source_entity: *source,
                            source_card,
                            card: card_id.clone(),
                        });
                        self.note_created_hand_reveal(*hand, card_id, source_card);
                    }
                }
            }
            PowerEvent::TitanSpawnCopy {
                hand,
                source,
                controller,
                card_id,
            } => {
                if self.is_opponent_controller(*controller) {
                    if let Some(slot) = self.cs.opp_hand.get_mut(hand) {
                        slot.confirmed_choice = Some(super::session::ChoiceIdentity {
                            source_entity: *source,
                            source_card: crate::card_id::YSHAARJ_TITAN_BANE,
                            card: card_id.clone(),
                        });
                    }
                }
            }
            PowerEvent::FootstepsHandSource {
                hand,
                carrier,
                marker,
                controller,
                play_seq,
            } => {
                self.cs
                    .followup_discover_enchants
                    .insert(*marker, (*controller, Some(*hand)));
                if self.is_opponent_controller(*controller) {
                    if let Some(slot) = self.cs.opp_hand.get_mut(hand) {
                        let Some(id) = std::num::NonZeroI64::new(*carrier) else {
                            return;
                        };
                        let bound_seq = slot
                            .footsteps_carrier
                            .filter(|(previous, _)| *previous == id)
                            .and_then(|(_, seq)| seq)
                            .or(*play_seq);
                        slot.footsteps_carrier = Some((id, bound_seq));
                        if let Some(seq) = bound_seq {
                            let list = self
                                .cs
                                .history
                                .opp_footsteps_choices
                                .entry((*carrier, seq))
                                .or_default();
                            if !list.iter().any(|choice| choice.hand == *hand) {
                                list.push(super::session::FootstepsChoice {
                                    earlier_source: None,
                                    hand: *hand,
                                    hero: slot.generation_hero.clone(),
                                    unchosen: slot
                                        .unchosen_options
                                        .as_ref()
                                        .filter(|choice| choice.source == *carrier)
                                        .map(|choice| choice.others.clone())
                                        .unwrap_or_default(),
                                    selected: slot.visible_card_id().map(str::to_owned),
                                });
                            }
                        }
                    }
                }
            }
            PowerEvent::IvoryDiscoveryCost {
                hand,
                source,
                source_card,
                controller,
                amount,
                at_least,
            } => {
                if self.is_opponent_controller(*controller) {
                    if let Some(slot) = self.cs.opp_hand.get_mut(hand) {
                        slot.ivory_discovery = Some(Box::new(super::session::IvoryDiscoveryPick {
                            source: *source,
                            source_card: source_card.clone(),
                            amount: *amount,
                            at_least: *at_least,
                        }));
                    }
                }
            }
            PowerEvent::UnchosenHandOptions {
                target,
                source,
                source_card,
                cards,
                cost_delta,
            } => {
                if let Some(hand) = self.cs.opp_hand.get_mut(target) {
                    if let Some((carrier, Some(seq))) =
                        hand.footsteps_carrier.filter(|(id, _)| id.get() == *source)
                    {
                        if let Some(choice) = self
                            .cs
                            .history
                            .opp_footsteps_choices
                            .get_mut(&(carrier.get(), seq))
                            .and_then(|list| list.iter_mut().find(|choice| choice.hand == *target))
                        {
                            choice.unchosen.clone_from(cards);
                        }
                    }
                    hand.unchosen_options = Some(Box::new(super::session::PublicHandChoice {
                        source: *source,
                        source_card: source_card.clone(),
                        others: cards.clone(),
                        cost_delta: *cost_delta,
                        paired_entity: None,
                    }));
                }
            }
            PowerEvent::SoloistSecretOffered {
                source,
                controller,
                play_seq,
            } => {
                if self.is_opponent_controller(*controller) {
                    let actor = self.direct_pool_actor(
                        *controller,
                        *source,
                        crate::card_id::HARMONICA_SOLOIST,
                        Some(super::session::CreatorPoolAction::Play(*play_seq)),
                    );
                    self.record_played_creator_pool(actor, false);
                }
            }
            PowerEvent::DeckDiscoverOffered {
                source,
                source_card_id,
                controller,
                play_seq,
                enemy_deck_controller,
            } => {
                if source_card_id != crate::card_id::NAIELLE_TRACKING_POWER
                    && self.is_opponent_controller(*controller)
                {
                    let pool = if strip_set_prefix(source_card_id)
                        == crate::card_id::BENEVOLENT_BANKER
                    {
                        if enemy_deck_controller.is_some_and(|owner| owner != self.cs.my_player_id)
                        {
                            return;
                        }
                        self.banker_deck_related(MatchSide::Opp, enemy_deck_controller.is_some())
                    } else {
                        self.dynamic_related_for(source_card_id, MatchSide::Opp, None)
                            .or_else(|| self.known_deck_gen_pool(source_card_id, MatchSide::Opp))
                    };
                    if let Some(pool) = pool {
                        self.cs
                            .history
                            .opp_play_pools
                            .entry((*source, *play_seq))
                            .or_insert_with(|| {
                                super::session::PlayedPoolEvidence::DeckDiscover(Box::new(pool))
                            });
                    }
                }
            }
            PowerEvent::RaithBattlecry {
                source,
                controller,
                play_seq,
            } => {
                if self.is_opponent_controller(*controller) && !self.cs.play_timeline.has_gap() {
                    self.cs
                        .history
                        .opp_play_pools
                        .entry((*source, *play_seq))
                        .or_insert_with(|| {
                            PlayedPoolEvidence::RebornAtBattlecry(
                                self.cs
                                    .has_been_reborn
                                    .values()
                                    .filter(|(owner, _)| owner == controller)
                                    .map(|(_, id)| id.clone())
                                    .collect(),
                            )
                        });
                }
            }
            PowerEvent::AzureOathstoneCast {
                source,
                controller,
                play_seq,
            } => {
                let key = (*source, *play_seq);
                if self.is_opponent_controller(*controller)
                    && !self.cs.history.opp_play_pools.contains_key(&key)
                {
                    if let Some(pool) = self.dynamic_related_for(
                        crate::card_id::AZURE_OATHSTONE,
                        MatchSide::Opp,
                        None,
                    ) {
                        let cards = pool.cards.into_iter().map(|card| card.card_id).collect();
                        self.cs
                            .history
                            .opp_play_pools
                            .insert(key, PlayedPoolEvidence::OathstoneAtCast(cards));
                    }
                }
            }
            PowerEvent::HoggerDeckCopies {
                source,
                controller,
                copies,
            } => {
                for (entity, face) in copies {
                    if let Some(id) = face {
                        self.note_deck_known(
                            *entity,
                            *controller,
                            id,
                            DeckKnownSource::Reveal,
                            None,
                        );
                    }
                }
                let entries = copies
                    .iter()
                    .map(|(entity, id)| {
                        let face = id.clone().map_or(
                            super::session::OpeningCopyFace::Hidden,
                            super::session::OpeningCopyFace::Known,
                        );
                        (*entity, face)
                    })
                    .collect();
                self.cs
                    .history
                    .hogger_copies
                    .insert((*controller, *source), entries);
            }
            PowerEvent::GodfreyQueue {
                atlas_entity_id,
                controller,
                count,
                known_cards,
            } => {
                if !known_cards.is_empty() && *controller > 0 {
                    let entry = self
                        .cs
                        .history
                        .godfrey_burned_pool
                        .entry(*atlas_entity_id)
                        .or_insert_with(|| (*controller, IndexMap::new()));
                    entry.0 = *controller;
                    for (token_eid, cid) in known_cards {
                        if !cid.is_empty() {
                            entry.1.insert(*token_eid, cid.clone());
                        }
                    }
                }
                if *count <= 0 {
                    self.cs.godfrey_queues.shift_remove(atlas_entity_id);
                } else {
                    self.cs.godfrey_queues.insert(
                        *atlas_entity_id,
                        super::session::GodfreyQueue {
                            controller: *controller,
                            count: *count,
                            known_cards: if i64::try_from(known_cards.len())
                                .is_ok_and(|known| known <= *count)
                            {
                                known_cards.clone()
                            } else {
                                Vec::new()
                            },
                        },
                    );
                }
            }
            PowerEvent::StartOfGameAura {
                controller,
                card_id,
            } if !self.bg.bg_mode && *controller > 0 && !card_id.is_empty() => {
                let mine = *controller == self.cs.my_player_id;
                self.note_played_global_effect(mine, card_id);
                let seen = if mine {
                    &mut self.cs.counter_seen.mine
                } else {
                    &mut self.cs.counter_seen.opp
                };
                seen.insert(card_id.clone());
            }
            PowerEvent::TouristRevealed {
                controller,
                entity_id,
                card_id,
                tourist_for,
            } if !self.bg.bg_mode && *controller > 0 && !card_id.is_empty() => {
                if let Some(klass) = Self::card_class_from_tag(*tourist_for) {
                    let list = self.cs.revealed_tourists.entry(*controller).or_default();
                    if !list.iter().any(|(c, k)| c == card_id && *k == klass) {
                        list.push((card_id.clone(), klass));
                    }
                }
                if self.cs.my_player_id > 0 && *controller != self.cs.my_player_id {
                    self.note_deck_known(
                        *entity_id,
                        *controller,
                        card_id,
                        hm_contract::types::DeckKnownSource::Reveal,
                        None,
                    );
                }
            }
            _ => {}
        }
    }

    fn note_cthun_abilities(
        &mut self,
        card_id: &str,
        source: i64,
        controller: i64,
        block_seq: NonZeroI64,
        abilities: &[String],
    ) {
        if !self.cs.game.in_game || self.bg.bg_mode || controller <= 0 || abilities.is_empty() {
            return;
        }
        if matches!(card_id, ARCANE_SEAL | SPAWN_OF_CTHUN) {
            self.cs
                .history
                .origin_history
                .starting_cthun_owners
                .insert(controller);
        }
        if self
            .local_player_id()
            .is_none_or(|local| local == controller)
        {
            return;
        }
        if let Some(play) = self
            .cs
            .history
            .opp_last_play
            .get_mut(card_id)
            .filter(|play| play.entity_id == source && play.seq == Some(block_seq))
        {
            abilities.clone_into(&mut play.cthun_abilities);
        }
    }

    fn handle_card_pool_receipt_event(&mut self, ev: &PowerEvent) {
        match ev {
            PowerEvent::TomeTranslatorDecoded {
                source,
                controller,
                play_seq,
                card_id,
            } if self.is_opponent_controller(*controller) => {
                self.cs
                    .history
                    .opp_play_pools
                    .entry((*source, *play_seq))
                    .or_insert_with(|| PlayedPoolEvidence::TomeDecoded(card_id.clone()));
            }
            PowerEvent::ImpFormantInserted {
                deck_entity,
                source,
                source_card_id,
                source_controller,
                play_seq,
            } => {
                self.cs
                    .history
                    .imp_formants
                    .entry(*deck_entity)
                    .or_insert_with(|| super::session::ImpFormantHistory {
                        source: *source,
                        source_card_id: source_card_id.clone(),
                        source_controller: *source_controller,
                        play_seq: *play_seq,
                        summoned: IndexMap::new(),
                    });
            }
            PowerEvent::ImpFormantDrawSummon {
                deck_entity,
                summoned_entity,
                controller,
                stats: (attack, health),
            } if *controller > 0 => {
                if let Some(entry) = self.cs.history.imp_formants.get_mut(deck_entity) {
                    entry.summoned.entry(*summoned_entity).or_insert_with(|| {
                        super::session::SummonedMinion {
                            card_id: crate::card_id::IMP_FORMANT.into(),
                            attack: *attack,
                            health: *health,
                        }
                    });
                }
            }
            PowerEvent::CthunAbilitiesTriggered {
                source_card_id,
                source,
                controller,
                block_seq,
                ability_card_ids,
            } if self.cs.game.in_game
                && !self.bg.bg_mode
                && *source > 0
                && *controller > 0
                && !ability_card_ids.is_empty() =>
            {
                self.cs
                    .history
                    .cthun_triggers
                    .entry((*source, *block_seq))
                    .or_insert_with(|| super::session::CthunTriggerReceipt {
                        source: source_card_id.clone(),
                        controller: *controller,
                        abilities: ability_card_ids.clone(),
                    });
            }
            PowerEvent::UluuChoices {
                entity_id,
                controller,
                cards,
            } if self.local_player_id() == Some(*controller)
                && self.cs.game.turn > 0
                && self.cs.my_hand.get(entity_id).map(String::as_str)
                    == Some(crate::card_id::ULUU) =>
            {
                self.cs
                    .uluu_choices
                    .insert(*entity_id, (self.cs.game.turn, cards.clone()));
            }
            _ => {}
        }
    }

    /// 分派构筑对局事件。
    pub(super) fn cs_handle_game_event(&mut self, ev: &PowerEvent) {
        match ev {
            PowerEvent::DemonicDynamicsFinale { .. }
            | PowerEvent::DarkGiftGranted { .. }
            | PowerEvent::TrustFallPartner { .. }
            | PowerEvent::SuspiciousGuessCopy { .. }
            | PowerEvent::TitanSpawnCopy { .. }
            | PowerEvent::FootstepsHandSource { .. }
            | PowerEvent::IvoryDiscoveryCost { .. }
            | PowerEvent::UnchosenHandOptions { .. }
            | PowerEvent::SoloistSecretOffered { .. }
            | PowerEvent::DeckDiscoverOffered { .. }
            | PowerEvent::RaithBattlecry { .. }
            | PowerEvent::AzureOathstoneCast { .. }
            | PowerEvent::HoggerDeckCopies { .. }
            | PowerEvent::GodfreyQueue { .. }
            | PowerEvent::TouristRevealed { .. }
            | PowerEvent::StartOfGameAura { .. } => self.handle_opp_hand_insight_event(ev),
            PowerEvent::TomeTranslatorDecoded { .. }
            | PowerEvent::ImpFormantInserted { .. }
            | PowerEvent::ImpFormantDrawSummon { .. }
            | PowerEvent::CthunAbilitiesTriggered { .. }
            | PowerEvent::UluuChoices { .. } => self.handle_card_pool_receipt_event(ev),
            PowerEvent::ArchaedasHammerSpell {
                weapon,
                controller,
                card_id,
            } => self.note_archaedas_hammer_spell(*weapon, *controller, card_id),
            PowerEvent::KazakusTrialComponentResolved {
                trial,
                trial_card_id,
                controller,
                component,
                component_card_id,
                discounted_hand_entities,
            } => self.note_kazakus_trial_resolution(
                *trial,
                trial_card_id,
                *controller,
                *component,
                component_card_id,
                discounted_hand_entities,
            ),
            PowerEvent::CthunAbilitiesResolved {
                source_card_id,
                source,
                controller,
                block_seq,
                ability_card_ids,
            } => self.note_cthun_abilities(
                source_card_id,
                *source,
                *controller,
                *block_seq,
                ability_card_ids,
            ),
            PowerEvent::SpellTargetOption {
                spell,
                target,
                allowed,
            } => {
                self.cs
                    .spell_target_options
                    .insert((*spell, *target), *allowed);
            }
            PowerEvent::SpellTargetBranch {
                spell,
                child,
                card_id,
            } => {
                self.cs
                    .spell_target_branches
                    .insert(*child, (*spell, card_id.clone()));
            }
            PowerEvent::SpellTargetOptionsExpired => {
                self.cs.spell_target_options.clear();
                self.cs.spell_target_branches.clear();
            }
            PowerEvent::Zone {
                entity_id,
                card_id,
                controller,
                from,
                to,
                during_mulligan,
                being_played,
                setup_phase,
                premium,
                creator_card_id,
                creator_dbf_id,
                from_controller,
                secret_triggered,
                dormant,
                deathrattle,
                reborn,
                card_type,
                identity_changed,
                synthesized_snapshot,
                secret_triggered_in_play,
                block_ctx,
            } => self.on_zone(
                ev,
                ZoneEv {
                    entity_id: *entity_id,
                    card_id,
                    controller: *controller,
                    from,
                    to,
                    during_mulligan: *during_mulligan,
                    being_played: *being_played,
                    setup_phase: *setup_phase,
                    premium: *premium,
                    creator_card_id: creator_card_id.as_deref(),
                    creator_dbf_id: *creator_dbf_id,
                    from_controller: *from_controller,
                    secret_triggered: *secret_triggered,
                    dormant: *dormant,
                    deathrattle: *deathrattle,
                    reborn: *reborn,
                    card_type: card_type.as_deref(),
                    identity_changed: *identity_changed,
                    synthesized_snapshot: *synthesized_snapshot,
                    secret_triggered_in_play: *secret_triggered_in_play,
                    block_ctx,
                },
            ),
            PowerEvent::AssemblyOptionRevealed {
                target,
                source,
                controller,
                option,
                donor,
            } => {
                self.note_late_assembly_donor(*target, *source, *controller, *option, donor);
            }
            PowerEvent::TeaSetHandPair {
                source,
                controller,
                cards,
            } => {
                if self.is_opponent_controller(*controller) {
                    self.bind_tea_set_pair(*source, *cards);
                }
            }
            PowerEvent::FoolsGoldHandPair {
                source,
                controller,
                play_seq,
                cards,
            } => {
                if self.is_opponent_controller(*controller) {
                    self.bind_fools_gold_pair(*source, *play_seq, *cards);
                }
            }
            PowerEvent::EmergencyMeetingHandGroup {
                source,
                controller,
                play_seq,
                cards,
            } => {
                if self.is_opponent_controller(*controller) {
                    self.bind_emergency_meeting_group(*source, *play_seq, *cards);
                }
            }
            PowerEvent::IcebeltDrawPair {
                source,
                controller,
                cards,
                card_types,
                both_non_minions,
            } => {
                self.note_icebelt_draws(
                    *source,
                    *controller,
                    *cards,
                    card_types,
                    *both_non_minions,
                );
            }
            PowerEvent::MugZeeOpeningPower {
                source,
                controller,
                entity,
                card_id,
            } => {
                self.cs
                    .history
                    .mugzee_opening_powers
                    .entry((*controller, *source))
                    .or_default()
                    .insert(*entity, card_id.clone());
            }
            PowerEvent::BeatrixDeckCopies {
                source,
                controller,
                copies,
            } => {
                self.record_beatrix_batch(*source, *controller, copies);
            }
            PowerEvent::RepackagedBox {
                source,
                source_controller,
                play_seq,
                entity,
                controller,
                contents,
            } => {
                self.record_repackaged_box(
                    *entity,
                    *controller,
                    (*source_controller, *source, *play_seq),
                    contents,
                );
            }
            PowerEvent::BeatrixCopyRevealed {
                source,
                controller,
                entity,
                card_id,
            } => {
                self.reveal_beatrix_copy(*source, *controller, *entity, card_id);
            }
            PowerEvent::HoggerCopyRevealed {
                source,
                controller,
                entity,
                card_id,
            } => {
                self.note_hogger_copy_face(*controller, *source, *entity, card_id);
            }
            PowerEvent::ControlChange {
                entity_id,
                card_id,
                from_controller,
                to_controller,
                zone,
            } => {
                self.on_control_change(*entity_id, card_id, *from_controller, *to_controller, zone)
            }
            PowerEvent::CreatorUpdate {
                entity_id,
                controller,
                zone,
                creator_entity_id,
                creator_card_id,
                creator_dbf_id,
            } => self.on_creator_update(
                *entity_id,
                *controller,
                zone,
                *creator_entity_id,
                creator_card_id.as_deref(),
                *creator_dbf_id,
            ),
            PowerEvent::EntityTag {
                entity_id,
                controller,
                card_id,
                tag,
                value,
                card_type,
                zone,
                ..
            } => self.on_entity_tag(
                ev,
                TagEv {
                    entity_id: *entity_id,
                    controller: *controller,
                    card_id,
                    tag,
                    value: *value,
                    card_type: card_type.as_deref(),
                    zone: zone.as_deref(),
                },
            ),
            PowerEvent::Fatigue { player_id, value } => {
                self.cs.fatigue.insert(*player_id, *value);
            }
            PowerEvent::PlayerTag {
                player_id,
                tag,
                value,
            } => self.on_player_tag(*player_id, tag, *value),
            PowerEvent::ManaExhausted {
                player_id,
                block_seq,
                resolution,
                secret_action,
            } => {
                if *player_id == self.cs.my_player_id && self.cs.game.my_turn {
                    if let Some(resolution) = resolution {
                        self.fire_secret_trigger_for_play(
                            SecretTrigger::ManaExhausted,
                            None,
                            None,
                            Some((resolution.clone(), Some(*block_seq))),
                            secret_action.as_ref(),
                        );
                    }
                }
            }
            PowerEvent::TurnEndedWithoutMana { player_id, turn } => {
                if *player_id == self.cs.my_player_id && self.cs.game.my_turn {
                    self.cs.pending_end_mana_secret = self
                        .secret_elimination_candidates(SecretTrigger::EndMyTurnWithoutMana, None)
                        .map(|pending| (*turn, pending));
                }
            }
            PowerEvent::CardPlayCount {
                player_id,
                turn,
                count,
                block_seq,
                resolution,
                secret_action,
            } => {
                if *player_id != self.cs.my_player_id
                    || !self.cs.game.my_turn
                    || self.cs.game.turn != *turn
                    || self.cs.unobserved_turn.is_some()
                    || self.root_play_seq != Some(*block_seq)
                {
                    return;
                }
                let Some(resolution) = resolution else {
                    return;
                };
                let Some(ordinal) = self.cs.my_counted_plays.observe(*turn, *count, resolution)
                else {
                    return;
                };
                let extra = SecretTriggerCtx {
                    actor_cards_played_this_turn: Some(ordinal),
                    ..Default::default()
                };
                self.fire_secret_trigger_for_play(
                    SecretTrigger::CardPlayCount,
                    Some(&extra),
                    None,
                    Some((resolution.clone(), Some(*block_seq))),
                    secret_action.as_ref(),
                );
            }
            PowerEvent::SecondCardDrawn {
                player_id,
                turn,
                secret_action,
            } => {
                if *player_id == self.cs.my_player_id
                    && self.cs.game.my_turn
                    && self.cs.game.turn == *turn
                    && self.cs.unobserved_turn.is_none()
                    && secret_action.is_some()
                {
                    self.fire_secret_trigger_for_play(
                        SecretTrigger::CardDrawn,
                        Some(&SecretTriggerCtx {
                            actor_cards_drawn_this_turn: Some(2),
                            ..Default::default()
                        }),
                        None,
                        None,
                        secret_action.as_ref(),
                    );
                }
            }
            PowerEvent::HeroPowerUsed {
                player_id,
                secret_action,
            } => {
                if *player_id == self.cs.my_player_id
                    && self.cs.game.my_turn
                    && self.cs.unobserved_turn.is_none()
                    && secret_action.is_some()
                {
                    self.fire_secret_trigger_for_play(
                        SecretTrigger::HeroPowerUsed,
                        None,
                        None,
                        None,
                        secret_action.as_ref(),
                    );
                }
            }
            PowerEvent::SecretTriggered {
                entity_id,
                card_id,
                controller,
                block_seq,
                root_block_seq,
            } => {
                if *controller > 0 && self.cs.secret_trigger_blocks.insert(*block_seq) {
                    let count = self
                        .cs
                        .history
                        .secret_triggers
                        .entry(*controller)
                        .or_default()
                        .entry(card_id.clone())
                        .or_default();
                    *count = count.saturating_add(1);
                    if *controller != self.cs.my_player_id {
                        self.answer_opp_secret_trigger(*root_block_seq, *entity_id);
                    }
                }
            }
            PowerEvent::Discover {
                choice_id,
                player_id,
                source_card_id,
                source_entity_id,
                originating_card_id,
                originating_entity_id,
                cards,
            } => self.on_discover(
                ev,
                DiscoverSession {
                    choice_id: *choice_id,
                    player_id: *player_id,
                    source_card_id: source_card_id.clone(),
                    source_entity_id: *source_entity_id,
                    originating_card_id: originating_card_id.clone(),
                    originating_entity_id: *originating_entity_id,
                    cards: cards.clone(),
                },
            ),
            PowerEvent::DiscoverEnd {
                choice_id,
                hidden_discover,
            } => self.on_discover_end(
                *choice_id,
                hidden_discover
                    .as_ref()
                    .map(|(pid, src)| (*pid, src.as_str())),
            ),
            PowerEvent::AyaCoinChoice {
                source_entity_id,
                controller,
                card_id,
            } => self.note_local_aya_choice(*source_entity_id, *controller, card_id),
            PowerEvent::AyaCoinResolution {
                source_entity_id,
                controller,
                block_seq,
            } => self.note_opp_aya_resolution(*source_entity_id, *controller, *block_seq),
            PowerEvent::HiddenHandTransform {
                entity_id,
                controller,
                cause,
            } => {
                self.note_hidden_hand_transform(*entity_id, *controller, *cause);
            }
            PowerEvent::TransmogrifierResult {
                entity_id,
                controller,
                source,
                block_seq,
                displayed_in_trigger,
            } => {
                self.note_transmogrifier_result(
                    *entity_id,
                    *controller,
                    *source,
                    *block_seq,
                    *displayed_in_trigger,
                );
            }
            PowerEvent::SpecimenJarContents {
                entity_id,
                contents_card_id,
            } => self.note_specimen_jar_contents(*entity_id, contents_card_id),
            PowerEvent::ReplicatingSporeSummons { controller, cards } => {
                if *controller <= 0 || self.bg.bg_mode {
                    return;
                }
                let mut observed = indexmap::IndexMap::<_, usize>::new();
                for card in cards {
                    *observed.entry(card).or_default() += 1;
                }
                let remembered = self
                    .cs
                    .history
                    .replicating_spore_summons
                    .entry(*controller)
                    .or_default();
                // 每次施放都可能重复召出此前的随从；重复次数按单次施放取上界而非跨次累加，满场截断也可能少于先前已知数。
                for (card, count) in observed {
                    let saved = remembered.entry(card.clone()).or_default();
                    *saved = (*saved).max(count);
                }
            }
            PowerEvent::DeckTransformTarget {
                entity_id,
                controller,
                source,
                source_card_id,
                play_seq,
                face_revealed,
            } => self.handle_deck_transform_target(
                *entity_id,
                *controller,
                *source,
                source_card_id,
                *play_seq,
                *face_revealed,
            ),
            PowerEvent::HandSpellReplaced {
                entity_id,
                controller,
                effect_card_id,
                source_entity_id,
            } => self.note_hidden_spell_replacement(
                *entity_id,
                *controller,
                effect_card_id,
                *source_entity_id,
            ),
            PowerEvent::Attack {
                attacker_controller,
                attacker_is_hero,
                target_controller,
                target_is_hero,
                target_has_divine_shield,
                has_redirect_target,
                attack_resolution,
                secret_action,
            } => self.on_attack(AttackEv {
                attacker_controller: *attacker_controller,
                attacker_is_hero: *attacker_is_hero,
                target_controller: *target_controller,
                target_is_hero: *target_is_hero,
                target_has_divine_shield: *target_has_divine_shield,
                has_redirect_target: *has_redirect_target,
                attack_resolution: attack_resolution.as_ref(),
                action: secret_action.as_ref(),
            }),
            PowerEvent::Damage {
                controller,
                is_hero,
                amount,
                armor_absorbed,
                attacker_entity_id,
                attacker_controller,
                attacker_is_minion,
                secret_action,
                ..
            } => self.on_damage(DamageEv {
                controller: *controller,
                is_hero: *is_hero,
                amount: *amount,
                armor_absorbed: *armor_absorbed,
                attacker_entity_id: *attacker_entity_id,
                attacker_controller: *attacker_controller,
                attacker_is_minion: *attacker_is_minion,
                secret_action: secret_action.as_ref(),
            }),
            PowerEvent::Counts { hand, deck } => self.on_counts(hand, deck),
            PowerEvent::Hero {
                player_id,
                hero_card_id,
                card_class,
            } => {
                self.note_faction_hero(*player_id, hero_card_id);
                self.cs.heroes.insert(*player_id, hero_card_id.clone());
                // 英雄实体的 CLASS 标签：卡库查不到这个英雄（新皮肤）时的职业兜底
                if let Some(class) = card_class {
                    self.cs.hero_classes.insert(*player_id, class.clone());
                }
            }
            PowerEvent::CurrentHero {
                keep_prior_class,
                player_id,
                hero_card_id,
                card_class,
            } => {
                self.note_faction_hero(*player_id, hero_card_id);
                if *keep_prior_class {
                    return;
                }
                if !self.cs.heroes.contains_key(player_id) {
                    // A cold reconnect may have no observed starting hero.
                    self.cs.heroes.insert(*player_id, hero_card_id.clone());
                    if let Some(class) = card_class {
                        self.cs.hero_classes.insert(*player_id, class.clone());
                    }
                }
                self.cs
                    .current_pool_heroes
                    .insert(*player_id, (hero_card_id.clone(), card_class.clone()));
            }
            PowerEvent::Reveal {
                entity_id,
                card_id,
                controller,
                zone,
                creator_dbf_id,
                creator_card_id,
                deck_observation: crate::events::LiveDeckReveal::Confirmed,
                ..
            } => {
                self.move_repackaged_box(*entity_id, *controller, card_id);
                if zone == "DECK" && !card_id.is_empty() {
                    // R17.13-03 / R17.14-05 / R17.15-03 / R17.15-05：镜像 `combat_reveal.rs` 统一传入 `is_azalina_copy`
                    // 与同侧回归门控，再由 `reconcile_revealed_deck_owner` 处理对侧幽灵清理、`created["?"]` 与挂账结算。
                    let az = self.is_azalina_copy(creator_card_id.as_deref(), *creator_dbf_id);
                    let pending_mine = self
                        .cs
                        .pending_deck_exit
                        .get(entity_id)
                        .is_some_and(|p| p.has_mine_accounting());
                    if *controller == self.cs.my_player_id {
                        self.note_my_deck_creator(
                            *entity_id,
                            *controller,
                            creator_card_id.as_deref(),
                            *creator_dbf_id,
                        );
                        if !pending_mine {
                            self.note_my_deck_reveal(*entity_id, card_id, az);
                        }
                    }
                    self.reconcile_revealed_deck_owner(*entity_id, *controller, card_id, az);
                }
                self.note_deck_known(
                    *entity_id,
                    *controller,
                    card_id,
                    DeckKnownSource::Reveal,
                    None,
                );
            }
            PowerEvent::Reveal {
                entity_id,
                card_id,
                controller,
                zone,
                premium,
                identity_changed,
                creator_dbf_id,
                creator_card_id,
                ..
            } => self.on_reveal(
                ev,
                RevealEv {
                    entity_id: *entity_id,
                    card_id,
                    controller: *controller,
                    zone,
                    premium: *premium,
                    identity_changed: *identity_changed,
                    creator_dbf_id: *creator_dbf_id,
                    creator_card_id: creator_card_id.as_deref(),
                },
            ),
            PowerEvent::Joust {
                entity_id,
                card_id,
                controller,
                zone,
            } => self.on_joust(*entity_id, card_id, *controller, zone),
            PowerEvent::DeckShuffled { player_id } => self.clear_deck_order(*player_id),
            PowerEvent::DeckTopToBottom {
                controller,
                entity_id,
                card_id,
            } => self.move_deck_top_to_bottom(*controller, *entity_id, card_id),
            PowerEvent::DrawnSpellCopies {
                controller,
                source_entity_id,
                source_card_id,
                play_seq,
                card_id,
                entities,
            } => {
                self.note_drawn_spell_copies(
                    *controller,
                    *source_entity_id,
                    source_card_id,
                    *play_seq,
                    card_id,
                    entities,
                );
            }
            PowerEvent::DrawnSpellCast {
                entity_id,
                controller,
                card_id,
                creator_entity_id,
                cast_seq,
            } => {
                self.note_shuffled_spell_cast(
                    *entity_id,
                    *controller,
                    card_id,
                    *creator_entity_id,
                    *cast_seq,
                );
            }
            PowerEvent::EnemyDeckEffectResult {
                source_card_id,
                controller,
                source_entity_id,
                play_seq,
                entity_id,
                card_id,
                moved_to_top,
            } => {
                if self.is_opponent_controller(*controller) {
                    let record = self
                        .cs
                        .history
                        .opp_play_pools
                        .entry((*source_entity_id, *play_seq))
                        .or_insert_with(|| PlayedPoolEvidence::EnemyDeckEffect {
                            source: source_card_id.clone(),
                            prior_minions: Vec::new(),
                            destroy_targets: IndexMap::new(),
                            top_cards: IndexMap::new(),
                        });
                    if let PlayedPoolEvidence::EnemyDeckEffect {
                        source,
                        destroy_targets,
                        top_cards,
                        ..
                    } = record
                    {
                        let group = if *moved_to_top {
                            top_cards
                        } else {
                            destroy_targets
                        };
                        if source == source_card_id {
                            group.insert(*entity_id, card_id.clone());
                        }
                    }
                }
            }
            PowerEvent::WorldPillarHand {
                controller,
                source,
                play_seq,
                hand,
                cards,
            } => {
                if self.is_opponent_controller(*controller) {
                    self.cs
                        .history
                        .pillar_hands
                        .entry((*source, *play_seq))
                        .or_default()
                        .insert(*hand, cards.clone());
                    for (entity, peer) in [(hand[0], hand[1]), (hand[1], hand[0])] {
                        if let Some(slot) = self.cs.opp_hand.get_mut(&entity) {
                            slot.unchosen_options =
                                Some(Box::new(super::session::PublicHandChoice {
                                    source: *source,
                                    source_card: "DEEP_999t3".into(),
                                    others: cards.to_vec(),
                                    cost_delta: None,
                                    paired_entity: Some(peer),
                                }));
                        }
                    }
                    for entity in hand {
                        if let Some(face) = self
                            .cs
                            .opp_hand
                            .get(entity)
                            .and_then(|slot| slot.visible_card_id())
                            .map(str::to_owned)
                        {
                            self.note_pillar_hand_face(*entity, &face, None);
                        }
                    }
                }
            }
            PowerEvent::RelicCast {
                controller,
                entity_id,
                card_id,
                cast_seq,
                total_observed,
                xymox,
            } => self.record_relic_cast(
                *controller,
                *entity_id,
                card_id,
                *cast_seq,
                *total_observed,
                xymox.as_ref(),
            ),
            PowerEvent::HandDiscoveryResult {
                source,
                source_card_id,
                play_seq,
                controller,
                cards,
            } => self.record_hand_discovery(*source, source_card_id, *play_seq, *controller, cards),
            PowerEvent::SymphonyResolved {
                controller,
                source_entity_id,
                play_seq,
                movement_entity_id,
                selected,
                shuffled,
            } => {
                if self.is_opponent_controller(*controller) {
                    self.cs
                        .history
                        .opp_shuffle_choices
                        .entry((*source_entity_id, *play_seq))
                        .or_default()
                        .insert(
                            *movement_entity_id,
                            super::session::ShuffleOutcome {
                                source: "ETC_085",
                                selected: selected.clone(),
                                shuffled: shuffled.clone(),
                            },
                        );
                }
            }
            PowerEvent::DiscoverShuffleResult {
                controller,
                source_entity_id,
                source_card_id,
                play_seq,
                hand_entity_id,
                selected,
                shuffled,
            } => {
                if self.is_opponent_controller(*controller) {
                    let source = match source_card_id.as_str() {
                        "TLC_514" => "TLC_514",
                        "EDR_882" => "EDR_882",
                        _ => return,
                    };
                    self.cs
                        .history
                        .opp_shuffle_choices
                        .entry((*source_entity_id, *play_seq))
                        .or_default()
                        .insert(
                            *hand_entity_id,
                            super::session::ShuffleOutcome {
                                source,
                                selected: selected.clone(),
                                shuffled: shuffled.clone(),
                            },
                        );
                    if let Some(hand) = self.cs.opp_hand.get_mut(hand_entity_id) {
                        hand.confirmed_choice = Some(super::session::ChoiceIdentity {
                            source_entity: *source_entity_id,
                            source_card: source,
                            card: selected.clone(),
                        });
                    }
                }
            }
            PowerEvent::NoxiousBribeCopy {
                entity_id,
                controller,
                source_entity_id,
                card_id,
            } => {
                if self.is_opponent_controller(*controller) {
                    if let Some(hand) = self.cs.opp_hand.get_mut(entity_id) {
                        hand.confirmed_choice = Some(super::session::ChoiceIdentity {
                            source_entity: *source_entity_id,
                            source_card: crate::card_id::NOXIOUS_BRIBE,
                            card: card_id.clone(),
                        });
                    }
                }
            }
            PowerEvent::DeckEdge {
                entity_id,
                controller,
                card_id,
                edge,
                observed_cost,
                dredged,
            } => self.note_deck_edge(
                *entity_id,
                *controller,
                card_id,
                *edge,
                *observed_cost,
                *dredged,
            ),
            PowerEvent::ActionCheckpoint {
                entity_id,
                block_seq,
                is_play,
            } => {
                if *is_play {
                    self.settle_secret_elims_before(*block_seq);
                    self.cs.pending_end_mana_secret = None;
                    self.root_play_seq = Some(*block_seq);
                }
                self.checkpoint_action(*entity_id, *block_seq, *is_play);
                if *is_play {
                    self.capture_school_holders(*entity_id);
                    self.note_origin_play_opened(*entity_id);
                }
            }
            PowerEvent::ActionRollback { block_seq } => {
                self.restore_action(*block_seq);
                self.note_origin_rollback();
            }
            PowerEvent::Rewind { source } => self.note_origin_rewind(source),
            // 以下由 tracker 主体消费，不进构筑会话块
            PowerEvent::GameStart { .. }
            | PowerEvent::GameMeta { .. }
            | PowerEvent::LocalPlayer { .. }
            | PowerEvent::Turn { .. }
            | PowerEvent::Mulligan { .. }
            | PowerEvent::PlayerTeam { .. }
            | PowerEvent::PlayerName { .. }
            | PowerEvent::GameOver { .. } => {}
            // 解析器事件：白名单卡牌的 POWER 块结束
            PowerEvent::PowerBlockEnd {
                entity_id,
                card_id,
                controller,
                target_entity_id,
                hand_positions,
                refreshed_costs,
            } => self.on_power_block_end(PowerBlockEndEv {
                entity_id: *entity_id,
                card_id,
                controller: *controller,
                target_entity_id: *target_entity_id,
                hand_positions,
                refreshed_costs,
            }),
            // 白名单特效的 `SUB_SPELL_END`（黑角烧牌账，`block_source.rs`）
            PowerEvent::SubSpellEnd {
                prefab,
                source_entity_id,
                source_card_id,
                controller,
                targets,
                result_entity_id,
                aya_coin_batch,
                deck_draw_or_burn,
            } => self.on_sub_spell_end(super::block_source::SubSpellEndEv {
                prefab,
                source_entity_id: *source_entity_id,
                source_card_id,
                controller: *controller,
                targets,
                result_entity_id: *result_entity_id,
                aya_coin_batch: *aya_coin_batch,
                deck_draw_or_burn: *deck_draw_or_burn,
            }),
        }
        self.note_counter_seen(ev);
    }

    /// 只从已接受的实际归属集合记本局观察事实，不扫描实体卡号或推测来源。
    fn note_counter_seen(&mut self, ev: &PowerEvent) {
        if self.bg.bg_mode
            || !self.cs.game.in_game
            || !matches!(
                ev,
                PowerEvent::Zone { .. }
                    | PowerEvent::Reveal { .. }
                    | PowerEvent::ControlChange { .. }
                    | PowerEvent::DeckEdge { .. }
                    | PowerEvent::DeckTopToBottom { .. }
                    | PowerEvent::Joust { .. }
            )
        {
            return;
        }
        let cs = &mut self.cs;
        // 库存账也包含初始定义和重连快照，只采纳本条事件已经确认的身份。
        let known =
            |entity_id: &i64, controller: i64, card_id: &str, source: Option<DeckKnownSource>| {
                if controller <= 0 || cs.my_player_id <= 0 || card_id.is_empty() {
                    return None;
                }
                let mine = controller == cs.my_player_id;
                let deck = if mine {
                    &cs.history.deck_known.mine
                } else {
                    &cs.history.deck_known.opp
                };
                deck.get(entity_id)
                    .filter(|entry| {
                        entry.card_id == card_id
                            && source.is_none_or(|source| entry.source == source)
                    })
                    .map(|entry| (mine, &entry.card_id))
            };
        let deck_observation = match ev {
            PowerEvent::Zone {
                entity_id,
                card_id,
                controller,
                from,
                to,
                setup_phase,
                during_mulligan,
                synthesized_snapshot,
                ..
            } if *controller > 0
                && to == "DECK"
                && from != "DECK"
                && !setup_phase
                && !during_mulligan
                && !synthesized_snapshot =>
            {
                if *controller == cs.my_player_id {
                    cs.my_deck_origin
                        .get(entity_id)
                        .filter(|id| !id.is_empty() && *id == card_id)
                        .map(|id| (true, id))
                } else {
                    // 只采纳牌库账已经归因给我方的洗入事件。
                    known(
                        entity_id,
                        *controller,
                        card_id,
                        Some(DeckKnownSource::ShuffledByMe),
                    )
                }
            }
            PowerEvent::Reveal {
                entity_id,
                card_id,
                controller,
                deck_observation:
                    crate::events::LiveDeckReveal::Revealed | crate::events::LiveDeckReveal::Confirmed,
                ..
            }
            | PowerEvent::DeckEdge {
                entity_id,
                card_id,
                controller,
                ..
            }
            | PowerEvent::DeckTopToBottom {
                entity_id: Some(entity_id),
                card_id,
                controller,
            } => known(entity_id, *controller, card_id, None),
            PowerEvent::Joust {
                entity_id,
                card_id,
                controller,
                zone,
            } if zone.is_empty() || zone == "DECK" => known(entity_id, *controller, card_id, None),
            _ => None,
        };
        if let Some((mine, id)) = deck_observation {
            let seen = if mine {
                &mut cs.counter_seen.mine
            } else {
                &mut cs.counter_seen.opp
            };
            seen.insert(id.clone());
        }
        cs.counter_seen.mine.extend(
            cs.my_hand
                .values()
                .chain(cs.played.mine.keys())
                .chain(cs.history.grave.mine.values().map(|entry| &entry.card_id))
                .filter(|id| !id.is_empty())
                .cloned(),
        );
        cs.counter_seen.opp.extend(
            cs.played
                .opp
                .keys()
                .chain(
                    cs.opp_hand
                        .values()
                        .filter_map(|entry| entry.card_id.as_ref()),
                )
                .filter(|id| !id.is_empty())
                .cloned(),
        );
    }

    /* ═══════════ POWER 块结束 ═══════════ */

    /// 白名单卡牌（解析器 `POWER_BLOCK_END_CARD_IDS`）的 POWER 块结束，按卡号分派。
    /// 塔雅 `MEND_304` 仍在解析器白名单里，但计次改读游戏给的玩家标签 `EXTRA_ANIMAL_COMPANION`（4629，
    /// `on_player_tag`），这里不再数她的块。
    fn on_power_block_end(&mut self, ev: PowerBlockEndEv<'_>) {
        match strip_set_prefix(ev.card_id) {
            MOTHER => self.note_mother_discount(&ev),
            WHISPERS_OF_THE_OLD_GODS if self.cs.game.in_game && ev.controller > 0 => {
                let is_mine = ev.controller == self.cs.my_player_id;
                let mut block_writes = IndexSet::new();
                self.cs.whispers_deck_known_writes.retain(
                    |&(entry_mine, whispers_eid, target_eid)| {
                        if entry_mine == is_mine && whispers_eid == ev.entity_id {
                            block_writes.insert(target_eid);
                            false
                        } else {
                            true
                        }
                    },
                );
                let history = &mut self.cs.history;
                let reduction = if is_mine {
                    &mut history.old_god_cost_reduction.mine
                } else {
                    &mut history.old_god_cost_reduction.opp
                };
                *reduction = reduction.saturating_add(2);
                for entity in ev.refreshed_costs {
                    if let Some(read) = history.old_god_cost_reads.get_mut(entity) {
                        if read.controller == ev.controller {
                            read.reduction = *reduction;
                        }
                    }
                    // R17.7-02 / R17.8-02：仅对当前 `ev.entity_id` 低语块内实际写入了 `deck_known.{mine|opp}[entity].observed_cost`
                    // 的精确条目步进 +2（上限 `*reduction`），嵌套低语副本互不抽干且双侧零泄漏一致。
                    if block_writes.contains(entity) {
                        let known = if is_mine {
                            &mut history.deck_known.mine
                        } else {
                            &mut history.deck_known.opp
                        };
                        if let Some(entry) = known.get_mut(entity) {
                            if entry.observed_cost.is_some() {
                                entry.observed_old_god_reduction = entry
                                    .observed_old_god_reduction
                                    .saturating_add(2)
                                    .min(*reduction);
                            }
                        }
                    }
                }
            }
            "BE_728" if self.cs.game.in_game && !self.bg.bg_mode && ev.controller > 0 => {
                self.note_zakajz_cost_shift(&ev);
            }
            cid if self.cs.game.in_game
                && !self.bg.bg_mode
                && ev.controller > 0
                && self.rules.counter_table_contains(
                    crate::tracker::rules_api::CounterTable::VoidSoulIds,
                    cid,
                ) =>
            {
                let slot = if ev.controller == self.cs.my_player_id {
                    &mut self.cs.history.void_soul_triggers.mine
                } else {
                    &mut self.cs.history.void_soul_triggers.opp
                };
                *slot = slot.saturating_add(1);
            }
            _ => {
                // 其它白名单卡各加一臂、各一个独立函数
            }
        }
    }

    /// 全局古神减费作为手牌或牌库中已知卡面的费用兜底。
    pub(super) fn old_god_cost_reduction(&self, side: MatchSide, card_id: &str) -> i64 {
        let reduction = match side {
            MatchSide::Me => self.cs.history.old_god_cost_reduction.mine,
            MatchSide::Opp => self.cs.history.old_god_cost_reduction.opp,
        };
        if reduction > 0
            && self
                .rules
                .counter_table_contains(super::rules_api::CounterTable::OldGodIds, card_id)
        {
            reduction
        } else {
            0
        }
    }

    /// 仅凭 `DeckKnownEntry` 自身记录的 `(observed_cost, observed_old_god_reduction)` 与当前全局减费计算牌库行费用，
    /// 不读暗离库时按私有实体删除的 `old_god_cost_reads`（R17.6-02 零泄漏）。
    pub(super) fn deck_known_observed_cost(
        &self,
        side: MatchSide,
        entry: &DeckKnownEntry,
    ) -> Option<i64> {
        let observed = entry.observed_cost?;
        let current = self.old_god_cost_reduction(side, &entry.card_id);
        if current == 0 {
            return Some(observed);
        }
        Some(
            observed
                .saturating_sub(
                    current
                        .saturating_sub(entry.observed_old_god_reduction)
                        .max(0),
                )
                .max(0),
        )
    }

    /// 已观测到的显式费用在观测边界处已包含此前生效的全部减费。
    pub(super) fn observed_old_god_cost(
        &self,
        side: MatchSide,
        entity: i64,
        card_id: &str,
        cost: i64,
    ) -> i64 {
        let reduction = self.old_god_cost_reduction(side, card_id);
        if reduction == 0 {
            return cost;
        }
        let Some(read) = self
            .cs
            .history
            .old_god_cost_reads
            .get(&entity)
            .filter(|read| {
                read.cost == cost
                    && (read.controller == self.cs.my_player_id) == (side == MatchSide::Me)
            })
        else {
            return cost;
        };
        cost.saturating_sub(reduction.saturating_sub(read.reduction).max(0))
            .max(0)
    }

    /// 纯净圣母 `BE_036`「战吼：使你手牌中的一张牌法力值消耗减少 (5)，向左右依次递减 (1)」
    /// （Firestone 19.3.2 `libs/game-state/src/lib/services/cards/mother.ts` 的 `powerEnd`）。
    ///
    /// 只算**对手**手牌：我方手牌会收到 `COST` 标签（`entity_cost` 已是减过的费用），再推算就重复计了。
    /// 对手手牌收不到 `COST`、附魔 `BE_036e2` 对手侧没有卡号，所以按块结束时的 `Target=`（被选中的那张）
    /// 与手牌站位推算：目标 −5，距离 d 的牌 −(5 − d)，d ≥ 5 不减；多次打出累加。站位用事件里的快照
    /// （解析器实体表、块结束时），不用 tracker 当时的手牌顺序——圣母自己的 HAND→PLAY 要到 PLAY 块尾才发。
    ///
    /// 拿不准就不动：没有目标（`Target=0`）、目标不在手牌站位表里或站位为 0，整次跳过；
    /// 站位为 0 的手牌（没给 `ZONE_POSITION` 的实体，含挂在手牌上的附魔）不参与推算。
    fn note_mother_discount(&mut self, ev: &PowerBlockEndEv<'_>) {
        if self.bg.bg_mode || ev.controller <= 0 || ev.controller == self.cs.my_player_id {
            return;
        }
        let Some(target) = ev.target_entity_id.filter(|id| *id > 0) else {
            return;
        };
        let Some(&(_, target_pos)) = ev
            .hand_positions
            .iter()
            .find(|(id, pos)| *id == target && *pos > 0)
        else {
            return;
        };
        for &(entity_id, pos) in ev.hand_positions {
            if pos <= 0 {
                continue;
            }
            let distance = (pos - target_pos).abs();
            if distance >= MOTHER_REDUCTION {
                continue;
            }
            *self.cs.opp_hand_cost_delta.entry(entity_id).or_insert(0) -=
                MOTHER_REDUCTION - distance;
        }
    }

    /// 记录对手通过戈弗雷地图集（`JAIL_509e`）回手并已公开揭示/打出的牌，从烧毁池多重集中扣减一次。
    pub(super) fn note_godfrey_card_resolved(
        &mut self,
        entity_id: i64,
        controller: i64,
        card_id: &str,
        creator_card_id: Option<&str>,
    ) {
        if card_id.is_empty() || self.cs.history.godfrey_burned_pool.is_empty() {
            return;
        }
        let atlas_eid = self
            .cs
            .entity_creator_id
            .get(&entity_id)
            .copied()
            .filter(|cid| self.cs.history.godfrey_burned_pool.contains_key(cid))
            .or_else(|| {
                let is_atlas = creator_card_id == Some(crate::card_id::GODFREY_ATLAS)
                    || self
                        .cs
                        .history
                        .entity_drawers
                        .get(&entity_id)
                        .map(String::as_str)
                        == Some(crate::card_id::GODFREY_ATLAS)
                    || self
                        .cs
                        .opp_hand
                        .get(&entity_id)
                        .and_then(|h| h.creator_card_id.as_deref())
                        == Some(crate::card_id::GODFREY_ATLAS);
                if !is_atlas {
                    return None;
                }
                self.cs
                    .history
                    .godfrey_burned_pool
                    .iter()
                    .rev()
                    .find_map(|(&aid, (ctrl, _))| (*ctrl == controller).then_some(aid))
            });
        if let Some(atlas_eid) = atlas_eid {
            self.cs
                .history
                .godfrey_resolved_cards
                .entry(atlas_eid)
                .or_default()
                .insert(entity_id, card_id.to_owned());
        }
    }

    /// 扎卡兹（`BE_728`）战吼结算：已知手牌与牌库中的随从费用 -1、法术费用 +1（不含自身）。
    fn note_zakajz_cost_shift(&mut self, ev: &PowerBlockEndEv<'_>) {
        let is_mine = ev.controller == self.cs.my_player_id;
        if !is_mine {
            let shifts: Vec<(i64, i64)> = self
                .cs
                .opp_hand
                .iter()
                .filter(|(&eid, _)| eid != ev.entity_id)
                .filter_map(|(&eid, rec)| {
                    let cid = self.projected_opp_hand_card_id(rec)?;
                    let kind = self.cards.get_by_alias(cid)?.card_type.as_deref()?;
                    match kind {
                        "MINION" => Some((eid, -1)),
                        "SPELL" => Some((eid, 1)),
                        _ => None,
                    }
                })
                .collect();
            for (eid, delta) in shifts {
                *self.cs.opp_hand_cost_delta.entry(eid).or_insert(0) += delta;
            }
        }
        let deck_known = if is_mine {
            &mut self.cs.history.deck_known.mine
        } else {
            &mut self.cs.history.deck_known.opp
        };
        for (&eid, entry) in deck_known.iter_mut() {
            if eid == ev.entity_id {
                continue;
            }
            let Some(card) = self.cards.get_by_alias(&entry.card_id) else {
                continue;
            };
            let delta = match card.card_type.as_deref() {
                Some("MINION") => -1,
                Some("SPELL") => 1,
                _ => continue,
            };
            let base = entry.observed_cost.unwrap_or(card.cost);
            entry.observed_cost = Some((base + delta).max(0));
        }
    }

    /// 对手手牌某实体的累计费用修正（负数减费、正数加费）；没有或为 0 给 `None`（契约「0 不写」）。
    /// 跨过历史缺口的牌（`opp_hand_cost_unknown`）修正未知，也给 `None`——不把缺口前记下的半截当确定值。
    /// 供 `OppHandCardVM.cost_delta` 取值；也是集成测试的读点，所以留 `pub`。
    #[must_use]
    pub fn opp_hand_cost_delta(&self, entity_id: i64) -> Option<i64> {
        if self.cs.opp_hand_cost_unknown.contains(&entity_id) {
            return None;
        }
        self.cs
            .opp_hand_cost_delta
            .get(&entity_id)
            .copied()
            .filter(|delta| *delta != 0)
    }

    /// 区移动收尾：圣母的费用修正跟着那张手牌，离手即消——`from == HAND`（打出 / 弃掉 / 洗回 / 换控）
    /// 或 `to != HAND`（快照重放把断线期间打出的那张给成 `CREATED → PLAY`，不是从手里走的，也得清：否则
    /// 同一实体之后弹回手会把旧的 −n 重新读出来）；变身（附魔随之脱落）在 [`Self::forget_transformed_entity`]
    /// 里清，区移动与揭示两条路都走它。全量快照重放到对手手里的牌（`CREATED → HAND`）跨过了缺口，记成
    /// 「修正未知」。
    fn note_mother_zone(&mut self, ev: &ZoneEv<'_>) {
        if ev.from == "HAND" || ev.to != "HAND" {
            self.cs.opp_hand_cost_delta.shift_remove(&ev.entity_id);
            self.cs.opp_hand_cost_unknown.shift_remove(&ev.entity_id);
            return;
        }
        if ev.synthesized_snapshot
            && !self.bg.bg_mode
            && ev.controller > 0
            && ev.controller != self.cs.my_player_id
        {
            self.cs.opp_hand_cost_unknown.insert(ev.entity_id);
        }
    }

    fn handle_deck_transform_target(
        &mut self,
        entity_id: i64,
        controller: i64,
        source: i64,
        source_card_id: &str,
        play_seq: std::num::NonZeroI64,
        face_revealed: bool,
    ) {
        if self.cs.my_player_id <= 0 || controller <= 0 || self.bg.bg_mode {
            return;
        }
        let mine = controller == self.cs.my_player_id;
        // R17.4-05 / R17.8-05：双侧牌库隐藏变形（`!face_revealed`，如艾萨拉之火 / 愚人套牌）均严禁按私有
        // `entity_id` 选择性删 `deck_known` / 单独作废碧阿崔克丝，统一按公开 `deck_replacement_exempt` 规则
        // 对称清理该侧所有非豁免条目（调单侧 `drop_deck_known_side`，防误抹另一侧已揭示的偷入牌）。
        if !face_revealed {
            let side = if mine { MatchSide::Me } else { MatchSide::Opp };
            let deck_known = if mine {
                &self.cs.history.deck_known.mine
            } else {
                &self.cs.history.deck_known.opp
            };
            let removed: Vec<i64> = deck_known
                .iter()
                .filter(|(_, entry)| {
                    !self
                        .cards
                        .get_by_alias(&entry.card_id)
                        .is_some_and(|card| Self::deck_replacement_exempt(source_card_id, card))
                })
                .map(|(&eid, _)| eid)
                .collect();
            for eid in removed {
                self.drop_deck_known_side_in_place(eid, mine);
            }
            // R17.13-02：仅对变形当侧对称清理非豁免 `deck_ends.{mine|opp}.origins`（按 `deck_replacement_exempt`
            // 判 `DeckTopEffect::description().1`），绝不碰对侧。
            let ends = if mine {
                &self.cs.history.deck_ends.mine
            } else {
                &self.cs.history.deck_ends.opp
            };
            let removed_origins: Vec<i64> = ends
                .origins
                .iter()
                .filter(|(_, origin)| {
                    let probe = crate::cards_db::CardData {
                        card_type: Some(origin.effect.description().1.to_owned()),
                        ..Default::default()
                    };
                    !Self::deck_replacement_exempt(source_card_id, &probe)
                })
                .map(|(&eid, _)| eid)
                .collect();
            for eid in removed_origins {
                self.drop_deck_known_side_in_place(eid, mine);
            }
            if !Self::deck_replacement_is_partial(source_card_id) {
                if mine {
                    self.cs.history.deck_dredged.mine.clear();
                } else {
                    self.cs.history.opp_anonymous_dredged_top = None;
                    self.cs.history.deck_dredged.opp.clear();
                }
            }
            self.clear_non_exempt_beatrix_copies(controller, side, source_card_id);
            if !mine {
                // R17.9-01 [P0]：按公开豁免规则对称清扫 `opp_known_shuffled_targets`，严禁按私有 `entity_id` 删表。
                self.cs
                    .history
                    .opp_known_shuffled_targets
                    .retain(|_, (cid, _)| {
                        self.cards
                            .get_by_alias(cid)
                            .is_some_and(|card| Self::deck_replacement_exempt(source_card_id, card))
                    });
                self.cs.deck_model_tainted.opp = true;
                // R17.6-05：若对手牌库隐藏变形命中被暗偷的我方实体，记入 `my_deck_transformed` 防后续打出误扣我方剩余牌库；
                // 并按公开门控 `pending_deck_exit.values().any(|p| p.mine)` 对称置 `deck_model_tainted.mine = true`。
                if self
                    .cs
                    .pending_deck_exit
                    .get(&entity_id)
                    .is_some_and(|p| p.mine)
                {
                    self.cs.my_deck_transformed.insert(entity_id);
                }
                if self.cs.pending_deck_exit.values().any(|p| p.mine) {
                    self.cs.deck_model_tainted.mine = true;
                }
                // R17.5-04：隐藏原地变形只记入 `opp_hidden_transformed`、绝不写入 `opp_deck_generated`。
                self.cs.history.opp_hidden_transformed.insert(entity_id);
            }
            self.forget_hidden_deck_transform_entity(entity_id, mine);
        } else {
            // Replacement changes the face in place. It does not move the deck slot.
            self.forget_changed_identity(entity_id, Some(mine), true);
            self.deck_ends_mut(controller)
                .origins
                .swap_remove(&entity_id);
        }
        if !mine {
            let mut actor = self.direct_pool_actor(
                controller,
                source,
                source_card_id,
                Some(super::session::CreatorPoolAction::Play(play_seq)),
            );
            actor.confirmed_by_creator = crate::card_id::strip_set_prefix(source_card_id)
                == crate::card_id::ARCH_VILLAIN_RAFAAM;
            self.cs.history.opp_deck_generation_births.insert(
                entity_id,
                super::session::DeckGenerationBirth {
                    controller,
                    actor,
                    creator_proxy: None,
                },
            );
        }
    }
}

/// 实际 Power 输入必须有本实体 PLAY；从手牌被效果挂出的奥秘也不能算手动施放。
pub(super) fn is_play_move(ev: &ZoneEv<'_>) -> bool {
    ev.from == "HAND" && ev.being_played
}

/// 卡面是否包含指定机制，比较不分大小写。
#[must_use]
pub(super) fn card_has_mechanic(card: Option<&crate::cards_db::CardData>, mechanic: &str) -> bool {
    card.and_then(|c| c.mechanics.as_ref())
        .is_some_and(|m| m.iter().any(|x| x.eq_ignore_ascii_case(mechanic)))
}

/// 卡面是否属于元素种族，比较不分大小写。
#[must_use]
fn card_is_elemental(card: Option<&crate::cards_db::CardData>) -> bool {
    card.is_some_and(|c| c.has_race("ELEMENTAL"))
}

/// 重连重放补出卡号后，把 [`ZoneEv`] 还原成 [`PowerEvent`] 交给战棋实现（它的签名吃原事件）。
fn zone_event_of(ev: &ZoneEv<'_>) -> PowerEvent {
    PowerEvent::Zone {
        entity_id: ev.entity_id,
        card_id: ev.card_id.to_owned(),
        controller: ev.controller,
        from: ev.from.to_owned(),
        to: ev.to.to_owned(),
        during_mulligan: ev.during_mulligan,
        being_played: ev.being_played,
        setup_phase: ev.setup_phase,
        premium: ev.premium,
        creator_card_id: ev.creator_card_id.map(str::to_owned),
        creator_dbf_id: ev.creator_dbf_id,
        from_controller: ev.from_controller,
        secret_triggered: ev.secret_triggered,
        dormant: ev.dormant,
        deathrattle: ev.deathrattle,
        reborn: ev.reborn,
        card_type: ev.card_type.map(str::to_owned),
        identity_changed: ev.identity_changed,
        synthesized_snapshot: ev.synthesized_snapshot,
        secret_triggered_in_play: ev.secret_triggered_in_play,
        block_ctx: Box::new(ev.block_ctx.clone()),
    }
}

#[cfg(test)]
#[path = "constructed_tests.rs"]
mod tests;
