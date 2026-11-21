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

use indexmap::{IndexMap, IndexSet};

use crate::card_id::{is_the_coin, strip_set_prefix};
use crate::cards_db::CardPoolFormat;
use crate::events::{
    HandRecovery, PlayResolution, PlayTargetObservation, PowerEvent, SecretAction,
    SecretActionState, ZoneBlockCtx,
};
use hm_contract::types::{
    DeckKnownSource, DeckPosition, EffectKind, GraveKind, MatchSide, MatchTimelinePlay,
    OppHandOrigin,
};

use super::model::{
    grave_key, is_hs_secret_card, is_hs_secret_zone_quest, is_non_board_occupancy_type,
};
use super::session::{
    board_entity_state, AscentCost, AyaCoinTransform, BoardFlags, CoinBirth, CreatorPoolActor,
    DeckKnownEntry, DiscoverSession, HandEnterTurn, HandGained, HeldSpellCast, HeldSpellCasts,
    HeroVitals, MinionInPlay, OppHandRec, OppPlay, OppSummonedRec, PendingDeckExit,
    PendingSecretElim, PendingSpellCast, PlayedPoolEvidence, QuestTagCache, ReconnectBoardReplay,
    TurnGraved, MAX_PENDING_CASTS,
};
use super::{model::EffectEntry, model::GraveEntry, Tracker};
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

    fn handle_opp_hand_insight_event(&mut self, ev: &PowerEvent) {
        match ev {
            PowerEvent::DarkGiftGranted {
                target,
                effect,
                card_id,
                controller,
            } => {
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
                if self.is_opponent_controller(*controller) {
                    if let (Some(slot), Some(card)) = (
                        self.cs.opp_hand.get_mut(hand),
                        self.cards.get_by_alias(revealed),
                    ) {
                        if let (Some(attack), Some(health)) = (card.attack, card.health) {
                            let printed = combined.and_then(|[atk, hp]| {
                                let a = atk.checked_sub(attack)?;
                                let h = hp.checked_sub(health)?;
                                (a >= 0 && h > 0).then_some([a, h])
                            });
                            let pick = slot.trust_fall.get_or_insert_with(|| {
                                Box::new(super::session::TrustFallStats {
                                    source: *source,
                                    bonus: [attack, health],
                                    printed: None,
                                })
                            });
                            if pick.source == *source
                                && pick.bonus == [attack, health]
                                && printed.is_some()
                            {
                                pick.printed = printed;
                            }
                        }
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
                    hand.unchosen_options = Some(Box::new(super::session::PublicHandChoice {
                        source: *source,
                        source_card: source_card.clone(),
                        others: cards.clone(),
                        cost_delta: *cost_delta,
                        paired_entity: None,
                    }));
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
            _ => {}
        }
    }

    /// 分派构筑对局事件。
    pub(super) fn cs_handle_game_event(&mut self, ev: &PowerEvent) {
        match ev {
            PowerEvent::DarkGiftGranted { .. }
            | PowerEvent::TrustFallPartner { .. }
            | PowerEvent::TitanSpawnCopy { .. }
            | PowerEvent::IvoryDiscoveryCost { .. }
            | PowerEvent::UnchosenHandOptions { .. }
            | PowerEvent::RaithBattlecry { .. }
            | PowerEvent::HoggerDeckCopies { .. }
            | PowerEvent::GodfreyQueue { .. } => self.handle_opp_hand_insight_event(ev),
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
            PowerEvent::IcebeltDrawPair {
                source,
                controller,
                cards,
                card_types,
            } => {
                self.note_icebelt_draws(*source, *controller, *cards, card_types);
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
            PowerEvent::DiscoverEnd { choice_id } => self.on_discover_end(*choice_id),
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
            PowerEvent::DeckTransformTarget {
                entity_id,
                controller,
                source,
                source_card_id,
                play_seq,
                face_revealed,
            } => {
                if self.cs.my_player_id <= 0 || self.bg.bg_mode {
                    return;
                }
                let mine = *controller == self.cs.my_player_id;
                // Replacement changes the face in place. It does not move the deck slot.
                if !face_revealed {
                    let known = if mine {
                        &mut self.cs.history.deck_known.mine
                    } else {
                        &mut self.cs.history.deck_known.opp
                    };
                    known.shift_remove(entity_id);
                }
                self.forget_changed_identity(*entity_id, Some(mine), true);
                if !mine {
                    let actor = self.direct_pool_actor(
                        *controller,
                        *source,
                        source_card_id,
                        Some(super::session::CreatorPoolAction::Play(*play_seq)),
                    );
                    self.cs.history.opp_deck_generation_births.insert(
                        *entity_id,
                        super::session::DeckGenerationBirth {
                            controller: *controller,
                            actor,
                        },
                    );
                }
            }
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
                deck_observation: crate::events::LiveDeckReveal::Confirmed,
                ..
            } => self.note_deck_known(
                *entity_id,
                *controller,
                card_id,
                DeckKnownSource::Reveal,
                None,
            ),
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
            } => {
                self.note_shuffled_spell_cast(*entity_id, *controller, card_id, *creator_entity_id);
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
                if self.cs.my_player_id > 0
                    && *controller > 0
                    && *controller != self.cs.my_player_id
                {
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
                if self.cs.my_player_id > 0
                    && *controller > 0
                    && *controller != self.cs.my_player_id
                {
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
            PowerEvent::DiscoverShuffleResult {
                controller,
                source_entity_id,
                source_card_id,
                play_seq,
                hand_entity_id,
                selected,
                shuffled,
            } => {
                if self.cs.my_player_id > 0
                    && *controller > 0
                    && *controller != self.cs.my_player_id
                {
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
                if *controller > 0 && *controller != self.cs.my_player_id {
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
            } => {
                // 效果改写了该牌的顺序，旧的绝对序号不能在下次揭示时覆盖新的边缘信息。
                self.cs.history.deck_positions.shift_remove(entity_id);
                self.note_deck_known(
                    *entity_id,
                    *controller,
                    card_id,
                    DeckKnownSource::Reveal,
                    Some(DeckPosition::Named(*edge)),
                );
                let known = if *controller == self.cs.my_player_id {
                    &mut self.cs.history.deck_known.mine
                } else {
                    &mut self.cs.history.deck_known.opp
                };
                if let Some(index) = known.get_index_of(entity_id) {
                    let target = if *edge == hm_contract::types::DeckPositionNamed::Top {
                        0
                    } else {
                        known.len() - 1
                    };
                    known.move_index(index, target);
                }
            }
            PowerEvent::ActionCheckpoint {
                entity_id,
                block_seq,
            } => {
                self.settle_secret_elims_before(*block_seq);
                self.cs.pending_end_mana_secret = None;
                self.root_play_seq = Some(*block_seq);
                self.checkpoint_action(*block_seq);
                self.capture_school_holders(*entity_id);
                self.note_origin_play_opened(*entity_id);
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
            } => self.on_power_block_end(PowerBlockEndEv {
                entity_id: *entity_id,
                card_id,
                controller: *controller,
                target_entity_id: *target_entity_id,
                hand_positions,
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
            } => self.on_sub_spell_end(super::block_source::SubSpellEndEv {
                prefab,
                source_entity_id: *source_entity_id,
                source_card_id,
                controller: *controller,
                targets,
                result_entity_id: *result_entity_id,
                aya_coin_batch: *aya_coin_batch,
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

    /// 白名单卡牌（解析器 `POWER_BLOCK_END_CARD_IDS`）的 POWER 块结束：按卡号分派，每张卡一个独立函数。
    /// 塔雅 `MEND_304` 仍在解析器白名单里，但计次改读游戏给的玩家标签 `EXTRA_ANIMAL_COMPANION`（4629，
    /// `on_player_tag`），这里不再数她的块。
    fn on_power_block_end(&mut self, ev: PowerBlockEndEv<'_>) {
        match strip_set_prefix(ev.card_id) {
            MOTHER => self.note_mother_discount(&ev),
            _ => {
                // 其它白名单卡各加一臂、各一个独立函数
            }
        }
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

    /* ═══════════ zone ═══════════ */

    /// 处理换区；raw 为字段借自的原始事件，并原样交给战棋实现。
    fn on_zone(&mut self, raw: &PowerEvent, ev: ZoneEv<'_>) {
        // 移动前的控制者：换控+换区同块发生时与 controller 不同
        let from_ctrl = ev.from_controller.unwrap_or(ev.controller);
        let from_mine = from_ctrl == self.cs.my_player_id;
        let mine = ev.controller == self.cs.my_player_id;
        self.on_zone_clear_hand_and_opp_state(&ev, from_ctrl, from_mine);
        self.on_zone_sync_transient_state(&ev, from_ctrl, from_mine, mine);
        // 重连快照重放以快照为准重建在场 / 在手集合
        let replayed_card_id = self.apply_reconnect_replay(&ev, mine);
        let ev = ZoneEv {
            card_id: replayed_card_id.as_deref().unwrap_or(ev.card_id),
            ..ev
        };
        self.on_zone_record_origins(&ev);
        // 裂魂者的敌方复制带 CREATOR/CREATOR_DBID 指向 JAIL_430
        let az_copy = self.is_azalina_copy(ev.creator_card_id, ev.creator_dbf_id);
        // 开局发牌阶段生成的牌库不计（以卡组码为准）
        if ev.setup_phase && ev.to == "DECK" && ev.from == "CREATED" && !az_copy {
            return;
        }
        self.on_zone_shuffle_and_draw_meta(&ev, from_mine);
        self.on_zone_pipeline(
            raw,
            &ev,
            replayed_card_id.is_some(),
            from_mine,
            mine,
            az_copy,
        );
    }

    /// 换区前半段：清理与手牌/对手派生追踪相关的临时态。
    fn on_zone_clear_hand_and_opp_state(
        &mut self,
        ev: &ZoneEv<'_>,
        from_ctrl: i64,
        from_mine: bool,
    ) {
        self.cs.astrobiologist_effects.swap_remove(&ev.entity_id);
        if ev.card_id == crate::card_id::ASTROBIOLOGIST_EFFECT
            && ev.to == "PLAY"
            && !ev.synthesized_snapshot
            && !ev.identity_changed
            && ev.from_controller.is_none()
            && ev.creator_card_id == Some(crate::card_id::ASTROBIOLOGIST)
        {
            if let (Some(parent), Some(seq)) = (
                ev.block_ctx.astrobiologist_parent,
                ev.block_ctx.direct_created_play_seq,
            ) {
                self.cs
                    .astrobiologist_effects
                    .insert(ev.entity_id, (parent, seq));
            }
        }
        if ev.from == "HAND"
            && ev.to != "HAND"
            && !ev.identity_changed
            && !ev.synthesized_snapshot
            && !ev.block_ctx.in_game_reset
            && ev.from_controller.is_none_or(|old| old == ev.controller)
            && !ev.card_id.is_empty()
        {
            self.reveal_icebelt_partner(ev.entity_id, ev.controller, ev.card_id);
        }
        if ev.identity_changed
            || ev.synthesized_snapshot
            || ev.from_controller.is_some_and(|from| from != ev.controller)
            || !(ev.from == "DECK" && ev.to == "HAND" || ev.from == ev.to)
        {
            self.cs.opp_dark_gifts.swap_remove(&ev.entity_id);
        }
        if ev.to != "HAND"
            || ev.identity_changed
            || ev.from_controller.is_some_and(|from| from != ev.controller)
        {
            self.reset_school_holder(ev.entity_id);
        }
        if !matches!(ev.to, "HAND" | "DECK")
            || ev.identity_changed
            || (ev.from == "HAND" && ev.to == "DECK")
            || ev.from_controller.is_some_and(|from| from != ev.controller)
        {
            self.cs.yshaarj_remaining.shift_remove(&ev.entity_id);
        }
        self.cs.pending_hand_exits.swap_remove(&ev.entity_id);
        if let Some(action) = &ev.block_ctx.secret_action {
            self.settle_secret_elims_before(action.seq);
        }
        self.track_shuffled_hand_product(ev);
        if from_ctrl > 0
            && !from_mine
            && from_ctrl == ev.controller
            && ev.from == "HAND"
            && ev.to == "GRAVEYARD"
            && !is_play_move(ev)
        {
            self.note_discarded_pool_result(ev);
        }
        // A discard or a forced summon can publicly name the transformed hand
        // entity for the first time, without a SHOW_ENTITY or a PLAY block.
        if from_ctrl > 0
            && !from_mine
            && ev.from == "HAND"
            && (is_play_move(ev)
                || (from_ctrl == ev.controller && matches!(ev.to, "PLAY" | "GRAVEYARD")))
            && !ev.identity_changed
            && !ev.synthesized_snapshot
            && !ev.block_ctx.in_game_reset
            && !ev.card_id.is_empty()
        {
            self.note_hand_transform_reveal(ev.entity_id, ev.card_id);
        }
        if from_ctrl > 0
            && !from_mine
            && is_play_move(ev)
            && !ev.identity_changed
            && !ev.card_id.is_empty()
        {
            self.note_aya_coin_reveal(ev.entity_id, ev.card_id);
            self.note_generated_card_play(ev);
            if ev.creator_card_id == Some(crate::card_id::BREAKOUT_ARCHITECT)
                && !ev.synthesized_snapshot
                && !ev.block_ctx.in_game_reset
            {
                self.note_breakout_spell_reveal(
                    ev.entity_id,
                    ev.card_id,
                    ev.block_ctx.creator_entity_id.map(|id| id.get()),
                );
            }
        }
        if ev.identity_changed {
            self.forget_changed_identity(ev.entity_id, Some(from_mine), ev.from == "DECK");
        }
        if from_ctrl != ev.controller || is_play_move(ev) {
            self.cs
                .history
                .opp_drawn_spell_copies
                .swap_remove(&ev.entity_id);
        }
    }

    /// 换区前半段：同步实体临时区状态与快照/侧边栏/站位记录。
    fn on_zone_sync_transient_state(
        &mut self,
        ev: &ZoneEv<'_>,
        from_ctrl: i64,
        from_mine: bool,
        mine: bool,
    ) {
        self.track_fins_copy(ev);
        self.track_generated_deck_card(ev);
        if matches!(ev.from, "CREATED" | "SETASIDE")
            && ev.to == "HAND"
            && !ev.identity_changed
            && !ev.setup_phase
            && !ev.synthesized_snapshot
        {
            if let Some(birth) = &ev.block_ctx.ectoplasm_birth {
                self.cs
                    .history
                    .ectoplasm_births
                    .insert(ev.entity_id, (**birth).clone());
            }
            if let Some(outcome) = &ev.block_ctx.informant_outcome {
                self.note_informant_outcome(ev.controller, outcome);
            }
        }
        if ev.card_id == "CATA_614" && ev.to == "HAND" {
            self.cs
                .history
                .informant_outcomes
                .swap_remove(&ev.entity_id);
        }
        if ev.synthesized_snapshot && ev.from == "CREATED" {
            self.forget_snapshot_redefined_state(ev.entity_id, ev.card_id);
            if ev.to == "HAND" && ev.controller > 0 && ev.controller == self.cs.my_player_id {
                self.cs
                    .my_hand_payment
                    .insert(ev.entity_id, super::session::HandPayment::Unknown);
            }
        }
        if ev.to != "HAND" || ev.controller != self.cs.my_player_id {
            self.cs.my_hand_payment.shift_remove(&ev.entity_id);
        }
        if !matches!(ev.to, "HAND" | "PLAY") {
            self.cs.forget_keywords(ev.entity_id);
        }
        if ev.to != "HAND" {
            self.cs.hand_attack.shift_remove(&ev.entity_id);
            self.cs.hand_temporary.shift_remove(&ev.entity_id);
            self.cs.marshspawn_powered.shift_remove(&ev.entity_id);
        }
        if ev.to != "PLAY"
            || self
                .cs
                .board_positions
                .get(&ev.entity_id)
                .is_some_and(|(owner, _)| *owner != ev.controller)
        {
            self.cs.board_positions.shift_remove(&ev.entity_id);
        }
        if self.cs.pending_end_mana_secret.is_some()
            && ((ev.to == "PLAY" && ev.controller > 0 && !mine)
                || (ev.from == "PLAY" && from_ctrl > 0 && !from_mine))
            && matches!(
                self.zone_card_type(ev).as_deref(),
                Some("MINION" | "LOCATION") | None
            )
        {
            self.cs.pending_end_mana_secret = None;
        }
        if mine && ev.from == "SETASIDE" && matches!(ev.to, "HAND" | "GRAVEYARD") {
            if let Some(origin) = self.cs.history.sideboard_offers.shift_remove(&ev.entity_id) {
                self.cs
                    .history
                    .sideboard_taken
                    .entry(ev.entity_id)
                    .or_insert(origin);
            }
        }
        // 一次性 Held3 保护只对「权威快照仍在我方 HAND」有效
        if ev.to != "HAND" || ev.controller != self.cs.my_player_id {
            self.cs.reconnect_held_replay.shift_remove(&ev.entity_id);
        }
    }

    /// 换区中段（重连补卡号后、开局早退前）：登记实体起源、虚空/高弗雷与战棋环境字段。
    fn on_zone_record_origins(&mut self, ev: &ZoneEv<'_>) {
        self.note_q8_history_zone(ev);
        self.note_entity_link_zone(ev);
        if ev.to != "SETASIDE" {
            self.cs.history.void_cards.shift_remove(&ev.entity_id);
        } else if ev.from == "DECK"
            && ev.block_ctx.irida_void_entry
            && !ev.block_ctx.in_game_reset
            && !ev.setup_phase
            && !ev.synthesized_snapshot
        {
            self.cs.history.void_cards.insert(
                ev.entity_id,
                super::session::VoidCard {
                    controller: ev.controller,
                    card_id: ev.card_id.to_owned(),
                },
            );
        }
        if ev.to != "PLAY" {
            self.cs.godfrey_queues.shift_remove(&ev.entity_id);
        }
        // 对手手牌来源保护只对「权威快照仍在对手 HAND」有效
        if ev.to != "HAND" || ev.controller == self.cs.my_player_id {
            self.cs
                .reconnect_opp_hand_replay
                .shift_remove(&ev.entity_id);
        }
        // Capture initial DECK facts before the setup early return, and freeze
        // every accepted play before hand cleanup or nonempty-cardId gates.
        self.note_origin_zone(ev);
        if !self.cs.history.beatrix_batches.is_empty() {
            self.move_beatrix_copy(
                ev.entity_id,
                ev.controller,
                ev.to,
                ev.identity_changed || ev.synthesized_snapshot,
            );
        }
        self.note_scythe_consumed(ev);
        // 未来的时光流汇（TIME_436t2）：地标最近召唤的随从 → 同一地标复制进手的牌的身份
        self.note_conflux_future_zone(ev);
        // 战棋会话字段只在战棋局 / GameType 尚未知时维护
        if self.bg_env_open() {
            if ev.premium > 0 {
                self.bg.bg_premium_entities.insert(ev.entity_id);
            } else {
                self.bg.bg_premium_entities.shift_remove(&ev.entity_id);
            }
            if self.bg.bg_mode && ev.controller == self.cs.my_player_id && ev.to == "HAND" {
                if let Some(ct) = ev.card_type {
                    if ct != "INVALID" {
                        self.bg.bg_hand_types.insert(ev.entity_id, ct.to_string());
                    }
                }
            } else if ev.from == "HAND" {
                self.bg.bg_hand_types.shift_remove(&ev.entity_id);
            }
        }
    }

    /// 换区中段（开局早退后）：洗入计数与定向抽牌来源。
    fn on_zone_shuffle_and_draw_meta(&mut self, ev: &ZoneEv<'_>, from_mine: bool) {
        // 回溯的逆向区移动：撤销第一次结算记下的抽牌 / 阵亡，不当成洗入
        let rewind_undo = self.rewind_undo_zone(ev, from_mine);
        // 按目标牌库控制者归边；同一块与牌库主人组合只计一次洗入。
        if !self.bg.bg_mode
            && !rewind_undo
            && ev.to == "DECK"
            && ev.from != "DECK"
            && !ev.setup_phase
            && !ev.during_mulligan
            && !ev.synthesized_snapshot
            && ev.controller > 0
            && self.shuffle_counts_once(ev)
        {
            if ev.controller == self.cs.my_player_id {
                self.cs.history.shuffled.mine += 1;
            } else {
                self.cs.history.shuffled.opp += 1;
            }
        }
        // 抽牌来源独立于 CREATOR；生成后洗入的牌也可能被定向抽到。
        // HDT: commit 98de5ceaab1f57ac181d0f1e8dbe6810909965bf (SecretsManager).
        if !matches!(ev.to, "HAND" | "SECRET") {
            self.cs.history.entity_drawers.shift_remove(&ev.entity_id);
        }
        if ev.from == "DECK" && ev.to == "HAND" && !self.bg.bg_mode {
            self.cs.history.entity_drawers.shift_remove(&ev.entity_id);
            if !ev.setup_phase && !ev.during_mulligan && !ev.synthesized_snapshot {
                if let Some(source) = &ev.block_ctx.draw_source_card_id {
                    self.cs
                        .history
                        .entity_drawers
                        .insert(ev.entity_id, source.clone());
                }
            }
        }
        if let Some(recovery) = ev.hand_recovery() {
            self.cs
                .history
                .entity_drawers
                .insert(ev.entity_id, recovery.source_card_id().into());
        }
    }

    /// 换区后半段：主 `ZONE_PIPELINE` 与收尾清理。
    fn on_zone_pipeline(
        &mut self,
        raw: &PowerEvent,
        ev: &ZoneEv<'_>,
        replayed: bool,
        from_mine: bool,
        mine: bool,
        az_copy: bool,
    ) {
        // 越时因果打出：反转打出方牌库的位置情报（须先于 note_my_play 登记 turn_played）
        self.note_deck_reverse_play(ev);
        // 本回合连击牌：在流水线把这张登进 `turn_played` 之前判回溯重放
        self.note_combo_play_this_turn(ev);
        // 以恰好 2 费打出的牌：打出者自己 PLAY 块里第一条区移动带的实付
        self.note_two_mana_play(ev);

        // ---- ZONE_PIPELINE ----
        self.apply_deck_zone(ev, from_mine, az_copy);
        self.note_secret_from_hand(ev);
        self.apply_hand_zone(ev, from_mine);
        if !mine
            && !ev.synthesized_snapshot
            && !ev.identity_changed
            && matches!(ev.from, "CREATED" | "SETASIDE")
        {
            if let Some((target, delta)) = ev.block_ctx.generated_hand_cost_enchant {
                if self.cs.opp_hand.contains_key(&target) {
                    self.cs
                        .generated_hand_cost_enchants
                        .entry(ev.entity_id)
                        .or_insert((target, delta));
                }
            }
        }
        if ev.to == "PLAY"
            && ev.controller > 0
            && crate::card_id::followup_discover(ev.card_id).is_some()
        {
            self.cs
                .followup_discover_enchants
                .insert(ev.entity_id, ev.controller);
        } else if ev.from == "PLAY" || ev.identity_changed {
            self.cs
                .followup_discover_enchants
                .swap_remove(&ev.entity_id);
        }
        self.note_board_copy_zone(ev);
        if ev.card_type == Some("ENCHANTMENT") && matches!(ev.to, "GRAVEYARD" | "REMOVEDFROMGAME") {
            self.detach_enchant(ev.entity_id);
        }
        // FULL_ENTITY 可能先发 ZONE_POSITION 再发 zone；离手/进场则丢掉站位
        if ev.to != "HAND" {
            self.cs.entity_pos.shift_remove(&ev.entity_id);
        }
        self.apply_dest_zone(ev, mine, from_mine, az_copy);
        if ev.to != "HAND" {
            self.cs.cheese_upgrades.swap_remove(&ev.entity_id);
        }
        self.apply_secrets_zone(ev);
        self.note_direct_secret_birth(ev);
        self.note_public_generated_hand_result(ev);
        self.note_received_play_result(ev);
        self.note_direct_spell_result(ev);
        self.note_deck_cast_result(ev);
        // 墓地收集（双方）
        if ev.to == "GRAVEYARD" && !ev.card_id.is_empty() {
            self.collect_grave(mine, ev);
            self.note_grave_entity_card(ev);
        }
        // 场上持续物：武器 / 任务 / 地标（双方）
        self.track_effects_zone(ev);
        // 重连重放补过卡号时，按补后的卡号重建一份交给战棋实现
        let rebuilt = replayed.then(|| zone_event_of(ev));
        let raw = rebuilt.as_ref().unwrap_or(raw);
        // 酒馆战棋：英雄注册 + 对手阵容快照
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.track_bg_zone(ctx, raw));
        }
        // 环境信息：异常可能出现在 GameType 之前
        if self.bg_env_open() {
            self.with_bg_ctx(|ops, ctx| ops.track_bg_env_zone(ctx, raw));
        }
        // 场上随从登记最后更新
        self.track_minions_in_play(ev);
        // 在场英雄技能实体（月亮的祝福读它的 COST）
        self.track_hero_power_zone(ev);
        // ---- pipeline 结束 ----
        // 块发起实体与 PLAY 目标实体的消费（囤积者 / 挖掘工 / 变异体，`block_source.rs`）
        self.note_block_source_zone(ev);
        // 奥秘职业 / 锁定清理、无面谜团记录、预备标记清理；Kindred 种族 / 学派
        self.note_secret_zone(ev);
        self.note_kindred_play(ev, from_mine);
        self.note_mother_zone(ev);
        if ev.from == "HAND" {
            self.cs
                .history
                .my_hand_enter_turn
                .shift_remove(&ev.entity_id);
            self.cs.entity_cost.shift_remove(&ev.entity_id);
        }
        // 任务进度缓存只对仍在局内的实体有意义
        if ev.to == "GRAVEYARD" || ev.to == "REMOVEDFROMGAME" {
            self.cs.quest_tag_cache.shift_remove(&ev.entity_id);
        }
        if mine && ev.to == "HAND" {
            self.note_opening_coin_play_if_due();
        }
    }

    /// 实体换了身份：按实体记的派生状态一律作废。`owner_mine` 是变形前的归属，未知时不判污染；
    /// 牌库里（或隐藏离库尚未销账）的牌被变形，该侧逐张剩余不再可信。
    fn forget_transformed_entity(
        &mut self,
        entity_id: i64,
        owner_mine: Option<bool>,
        in_deck: bool,
    ) {
        self.cs.history.entity_drawers.shift_remove(&entity_id);
        self.cs.aya_choices.shift_remove(&entity_id);
        self.cs.nagaling_spells.shift_remove(&entity_id);
        self.cs.hand_temporary.shift_remove(&entity_id);
        self.cs.marshspawn_powered.shift_remove(&entity_id);
        self.cs.forget_keywords(entity_id);
        self.cs.my_hand_payment.shift_remove(&entity_id);
        self.cs.entity_cost.shift_remove(&entity_id);
        self.cs.opp_hand_cost_delta.shift_remove(&entity_id);
        self.cs.opp_dark_gifts.swap_remove(&entity_id);
        self.cs.opp_hand_cost_unknown.shift_remove(&entity_id);
        self.cs
            .generated_hand_cost_enchants
            .retain(|_, (target, _)| *target != entity_id);
        self.cs.history.opp_prepared.shift_remove(&entity_id);
        if let Some(hand) = self.cs.opp_hand.get_mut(&entity_id) {
            hand.creation_cost_delta = None;
            hand.alarashi_transform = None;
            hand.cost_transform = None;
            hand.transform_hero = None;
            hand.mirror_form = None;
            hand.unchosen_options = None;
            hand.ivory_discovery = None;
            hand.trust_fall = None;
            hand.pending_discount_source = None;
            hand.forged_in_hand = false;
            hand.health_payment_override = None;
            hand.ascent = None;
            hand.creator_pool_actor = None;
            hand.generation_action = None;
            hand.aya_coin = None;
            hand.coin_birth = None;
            hand.runic_discovery = None;
            hand.shatter = None;
            hand.attack_pool_pick = None;
            hand.attack_pool_play_seq = None;
            hand.recovered_card_id = None;
            hand.confirmed_choice = None;
            hand.icebelt_draw = None;
            hand.identified_by_bwonsamdi_boon = false;
            hand.arcanomicon_leyline = None;
        }
        self.cs.hand_attack.shift_remove(&entity_id);
        self.cs.assembled.shift_remove(&entity_id);
        self.cs.elise_location_parts.shift_remove(&entity_id);
        let Some(mine) = owner_mine else { return };
        let pending_exit = self
            .cs
            .pending_deck_exit
            .get(&entity_id)
            .is_some_and(|p| p.mine == mine);
        if !in_deck && !pending_exit {
            return;
        }
        if mine {
            if !self.bg.bg_mode && self.cs.my_deck_generated.insert(entity_id) {
                self.cs.deck_model_tainted.mine = true;
            }
        } else if self.cs.history.opp_deck_generated.insert(entity_id) {
            self.cs.deck_model_tainted.opp = true;
        }
    }

    /// 实体换了身份的统一入口：换区变形（`on_zone`）与原地变形（`on_reveal`，`CHANGE_ENTITY` 只发揭示）
    /// 都从这里清同一套东西——按实体记的派生状态，以及 Q8 的复生 / 发射台 / 黑暗之赐历史
    /// （`session.rs` 约定「变形时清掉」）。参数同 [`Self::forget_transformed_entity`]。
    fn forget_changed_identity(&mut self, entity_id: i64, owner_mine: Option<bool>, in_deck: bool) {
        self.cs.shuffled_hand_products.swap_remove(&entity_id);
        self.cs.astrobiologist_effects.swap_remove(&entity_id);
        self.reset_school_holder(entity_id);
        self.cs.history.my_amalgam_plays.swap_remove(&entity_id);
        self.cs.pending_board_copies.swap_remove(&entity_id);
        self.cs.fins_copies.swap_remove(&entity_id);
        self.cs.cheese_upgrades.swap_remove(&entity_id);
        self.forget_unrevealed_setup_copy(entity_id);
        self.move_beatrix_copy(entity_id, 0, "", true);
        for copies in self.cs.history.hogger_copies.values_mut() {
            if let Some(face @ super::session::OpeningCopyFace::Hidden) = copies.get_mut(&entity_id)
            {
                *face = super::session::OpeningCopyFace::ChangedBeforeReveal;
            }
        }
        self.forget_secret_hand_origin(entity_id);
        self.cs.history.opp_dark_gift_births.swap_remove(&entity_id);
        self.cs
            .history
            .opp_deck_generation_births
            .swap_remove(&entity_id);
        self.cs
            .history
            .opp_drawn_spell_copies
            .swap_remove(&entity_id);
        self.cs.history.ectoplasm_births.swap_remove(&entity_id);
        self.cs.history.informant_outcomes.swap_remove(&entity_id);
        self.forget_transformed_entity(entity_id, owner_mine, in_deck);
        self.forget_q8_entity(entity_id, true);
    }

    fn note_hidden_hand_transform(
        &mut self,
        entity: i64,
        controller: i64,
        cause: Option<crate::events::HandTransformCause>,
    ) {
        use crate::events::HandTransformCause;
        let opponent = self.related_player_id(MatchSide::Opp);
        if self.bg.bg_mode
            || self.cs.my_player_id <= 0
            || controller <= 0
            || controller == self.cs.my_player_id
            || (opponent > 0 && controller != opponent)
        {
            return;
        }
        // A hand slot and its non-local controller are known even before the opponent's hero.
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        if let Some(HandTransformCause::HandTrigger {
            mirror: Some(roll), ..
        }) = cause
        {
            // A trigger, CHANGE_ENTITY and the following enchantment can all describe the same roll.
            if hand
                .mirror_form
                .as_ref()
                .is_some_and(|form| form.roll == roll)
            {
                return;
            }
        }
        let (turn, origin) = (hand.turn, hand.origin);
        let hero = self.generation_hero(controller);
        let alarashi = match cause {
            Some(HandTransformCause::Alarashi { source, play_seq }) => Some((source, play_seq)),
            _ => None,
        };
        let retained_cost = self.cs.entity_cost.get(&entity).copied().filter(|cost| {
            alarashi.is_some() && *cost >= 0 && !self.cs.opp_hand_cost_unknown.contains(&entity)
        });
        let retained_attack = self
            .cs
            .hand_attack
            .get(&entity)
            .copied()
            .filter(|_| alarashi.is_some());
        let cost_transform = match cause {
            Some(HandTransformCause::RelativeCost(change)) => {
                // TRANSFORMING_ENTITY and CHANGE_ENTITY can describe one change.
                // Keep the cost before its first definition, including an unknown cost.
                Some(
                    hand.cost_transform
                        .filter(|first| {
                            first.source == change.source
                                && first.play_seq == change.play_seq
                                && first.effect == change.effect
                        })
                        .unwrap_or(change),
                )
            }
            _ => None,
        };
        self.forget_changed_identity(entity, Some(false), false);
        self.cs.coin_entities.shift_remove(&entity);
        self.cs.forged_entities.shift_remove(&entity);
        self.cs.displayed_hand_creators.shift_remove(&entity);
        if let Some(HandTransformCause::HandTrigger { source, .. }) = cause {
            if let Some(buffs) = self.cs.history.opp_hand_buffs.get_mut(&entity) {
                buffs.retain(|enchantment, card| {
                    (source == entity || source == *enchantment)
                        && super::opp::HandShift::enchantment_source(card).is_some()
                });
            }
        } else {
            self.cs.history.opp_hand_buffs.shift_remove(&entity);
        }
        if let Some((source, seq)) = alarashi {
            let actor = self.direct_pool_actor(
                controller,
                source,
                crate::card_id::ALARASHI,
                Some(super::session::CreatorPoolAction::Play(seq)),
            );
            let record = self
                .cs
                .history
                .opp_play_pools
                .entry((source, seq))
                .or_insert_with(|| PlayedPoolEvidence::Alarashi {
                    actor: Box::new(actor),
                    forms: IndexMap::new(),
                });
            if let PlayedPoolEvidence::Alarashi { forms, .. } = record {
                forms.entry(entity).or_insert(super::session::AlarashiForm {
                    cost: retained_cost,
                    revealed: None,
                });
            }
            if let Some(cost) = retained_cost {
                self.cs.entity_cost.insert(entity, cost);
            }
            if let Some(attack) = retained_attack {
                self.cs.hand_attack.insert(entity, attack);
            }
        }
        if let Some(change) = cost_transform {
            let record = self
                .cs
                .history
                .opp_play_pools
                .entry((change.source, change.play_seq))
                .or_insert_with(|| PlayedPoolEvidence::HandTransforms {
                    effect: change.effect,
                    hero: hero.clone(),
                    targets: IndexMap::new(),
                    revealed: IndexMap::new(),
                });
            if let PlayedPoolEvidence::HandTransforms {
                effect, targets, ..
            } = record
            {
                if *effect == change.effect {
                    targets.entry(entity).or_insert(change);
                }
            }
        }
        let mirror_form = match cause {
            Some(HandTransformCause::HandTrigger {
                mirror: Some(roll), ..
            }) => Some(Box::new(super::session::MirrorForm {
                roll,
                candidates: self.mirror_candidates(roll.effect, MatchSide::Me),
            })),
            _ => None,
        };
        self.cs.opp_hand.insert(
            entity,
            OppHandRec {
                entity_id: entity,
                turn,
                origin,
                alarashi_transform: alarashi,
                cost_transform,
                transform_hero: cause.map(|_| Box::new(hero)),
                mirror_form,
                ..OppHandRec::default()
            },
        );
    }

    fn note_hand_transform_reveal(&mut self, entity: i64, card: &str) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        if let Some(key) = hand.alarashi_transform {
            if let Some(PlayedPoolEvidence::Alarashi { forms, .. }) =
                self.cs.history.opp_play_pools.get_mut(&key)
            {
                if let Some(form) = forms.get_mut(&entity) {
                    form.revealed.get_or_insert_with(|| card.to_owned());
                }
            }
            return;
        }
        let Some(change) = hand.cost_transform else {
            return;
        };
        if let Some(PlayedPoolEvidence::HandTransforms { revealed, .. }) = self
            .cs
            .history
            .opp_play_pools
            .get_mut(&(change.source, change.play_seq))
        {
            revealed.entry(entity).or_insert_with(|| card.to_owned());
        }
    }

    fn note_transmogrifier_result(
        &mut self,
        entity: i64,
        controller: i64,
        source: i64,
        seq: std::num::NonZeroI64,
        displayed: bool,
    ) {
        if controller <= 0
            || controller != self.related_player_id(MatchSide::Opp)
            || self
                .cs
                .opp_hand
                .get(&entity)
                .is_none_or(|hand| hand.origin != OppHandOrigin::Drawn)
        {
            return;
        }
        if displayed {
            self.cs.displayed_hand_creators.insert(entity, source);
        } else if self.cs.displayed_hand_creators.get(&entity) == Some(&source) {
            // An earlier identity's displayed creator cannot confirm this transformation.
            self.cs.displayed_hand_creators.shift_remove(&entity);
        }
        let actor = self.direct_pool_actor(
            controller,
            source,
            crate::card_id::TRANSMOGRIFIER,
            Some(super::session::CreatorPoolAction::Trigger(seq)),
        );
        if let Some(hand) = self.cs.opp_hand.get_mut(&entity) {
            hand.creator_card_id = None;
            hand.creator_pool_actor = Some(actor);
        }
    }

    fn note_hidden_spell_replacement(
        &mut self,
        entity: i64,
        controller: i64,
        effect: &str,
        source: Option<i64>,
    ) {
        if controller <= 0
            || controller == self.cs.my_player_id
            || !self.cs.opp_hand.contains_key(&entity)
        {
            return;
        }
        let coin_source = source.filter(|_| effect == crate::card_id::AGENT_OF_THE_OLD_ONES);
        let cost = self.cs.entity_cost.get(&entity).copied();
        let ascent = source
            .filter(|_| effect == crate::card_id::YOGG_ASCENT)
            .and_then(|source| {
                let hand = self.cs.opp_hand.get(&entity)?;
                let printed = self
                    .projected_opp_hand_card_id(hand)
                    .and_then(|id| self.cards.get_by_alias(id))
                    .filter(|card| card.card_type.as_deref() == Some("SPELL") && card.cost >= 0)
                    .map(|card| card.cost);
                let observed = cost.filter(|n| *n >= 0);
                let preview_cost = printed.filter(|printed| match observed {
                    Some(actual) => actual == *printed,
                    None => {
                        !self.cs.opp_hand_cost_unknown.contains(&entity)
                            && self.opp_hand_cost_delta(entity).is_none()
                            && hand.creation_cost_delta.is_none()
                            && hand.pending_discount_source.is_none()
                    }
                });
                Some(AscentCost {
                    source,
                    printed,
                    observed,
                    preview_cost,
                })
            });
        self.forget_changed_identity(entity, Some(false), false);
        if let Some(cost) = cost.filter(|_| coin_source.is_none()) {
            self.cs.entity_cost.insert(entity, cost);
        }
        self.cs.coin_entities.shift_remove(&entity);
        self.cs.forged_entities.shift_remove(&entity);
        self.cs.history.opp_hand_buffs.shift_remove(&entity);
        let aya_coin = coin_source.and(self.cs.opp_aya_replacement);
        if let Some(hand) = self.cs.opp_hand.get_mut(&entity) {
            hand.card_id = None;
            hand.opening_coin = false;
            hand.ascent = ascent;
            hand.creator_card_id = Some(effect.to_owned());
            hand.coin_birth = coin_source.map(|source_entity| CoinBirth {
                source_entity,
                source_card_id: effect.to_owned(),
                confirmed: true,
            });
            hand.aya_coin = aya_coin;
            hand.hand_copy_pool = None;
            hand.excavated_treasure = None;
            hand.informant_class = None;
            hand.scion_runes = 0;
        }
    }

    /// 重连快照重新定义实体时不打印值为 0 的标签：断线期间失去的关键词与手牌攻击只能整体作废，
    /// 由区移动之后补发的标签重建。公开实体没给的关键词是未知的，也不回落到牌面；
    /// 未公开实体（无 cardId）的标签本就不可见，缺席不说明什么。
    fn forget_snapshot_redefined_state(&mut self, entity_id: i64, card_id: &str) {
        self.cs.astrobiologist_effects.swap_remove(&entity_id);
        self.cs.hand_attack.shift_remove(&entity_id);
        self.cs.hand_temporary.shift_remove(&entity_id);
        self.cs.marshspawn_powered.shift_remove(&entity_id);
        if let Some(board) = self.cs.board.get_mut(&entity_id) {
            board.flags = BoardFlags::default();
        }
        if self.bg.bg_mode || card_id.is_empty() {
            self.cs.forget_keywords(entity_id);
            return;
        }
        let unlisted = crate::markers::TRACKED_MECHANICS
            .iter()
            .map(|m| m.as_str())
            .chain(["FROZEN", "SILENCED"])
            .map(|tag| (tag.to_owned(), false))
            .collect();
        self.cs.entity_keywords.insert(entity_id, unlisted);
        self.cs.partial_keywords.insert(entity_id);
    }

    /// 换区主流程中的去向方结算。
    fn apply_dest_zone(&mut self, ev: &ZoneEv<'_>, mine: bool, from_mine: bool, az_copy: bool) {
        if mine {
            self.apply_my_dest_zone(ev, from_mine, az_copy);
        } else {
            self.apply_opp_dest_zone(ev, from_mine);
        }
    }

    /// 在起手阶段满足条件时记录幸运币打出。
    fn note_opening_coin_play_if_due(&mut self) {
        if self.bg.bg_mode || !self.cs.game.in_game || self.cs.game.turn > 1 {
            return;
        }
        self.note_opening_coin_play();
    }

    /* ═══════════ 重连快照重放 ═══════════ */

    /* ═══════════ controlChange ═══════════ */

    /// 处理实体控制者变化。
    fn on_control_change(
        &mut self,
        entity_id: i64,
        card_id: &str,
        from_controller: i64,
        to_controller: i64,
        zone: &str,
    ) {
        if self.bg.bg_mode && zone == "PLAY" && from_controller != to_controller {
            self.bg.bg_shop.shift_remove(&entity_id);
            self.bg.bg_shop_slots.shift_remove(&entity_id);
            if from_controller == self.cs.my_player_id {
                self.bg.bg_my_play_minions.shift_remove(&entity_id);
            }
        }
        if from_controller != to_controller {
            self.cs.astrobiologist_effects.swap_remove(&entity_id);
            self.cs.marshspawn_powered.shift_remove(&entity_id);
            self.cs.opp_dark_gifts.swap_remove(&entity_id);
            self.reset_school_holder(entity_id);
            self.cs.yshaarj_remaining.shift_remove(&entity_id);
            self.move_beatrix_copy(entity_id, to_controller, zone, true);
        }
        for controller in [from_controller, to_controller] {
            self.note_origin_controller(entity_id, controller);
        }
        let to_me = to_controller == self.cs.my_player_id;
        let from_me = from_controller == self.cs.my_player_id;
        if zone == "SETASIDE" {
            if let Some(card) = self.cs.history.void_cards.get_mut(&entity_id) {
                card.controller = to_controller;
            }
        }
        if from_controller != to_controller {
            self.cs
                .generated_hand_cost_enchants
                .retain(|enchant, (target, _)| *enchant != entity_id && *target != entity_id);
            self.cs.history.my_amalgam_plays.swap_remove(&entity_id);
            self.cs
                .history
                .opp_drawn_spell_copies
                .swap_remove(&entity_id);
            self.cs.pending_board_copies.swap_remove(&entity_id);
            self.cs.fins_copies.swap_remove(&entity_id);
            self.cs.cheese_upgrades.swap_remove(&entity_id);
            self.forget_secret_hand_origin(entity_id);
            self.cs.godfrey_queues.shift_remove(&entity_id);
            self.cs.history.opp_dark_gift_births.swap_remove(&entity_id);
        }
        match zone {
            "HAND" => {
                if to_me {
                    // 对手手牌被偷/换到我手
                    self.cs.opp_hand.shift_remove(&entity_id);
                    self.cs.history.opp_prepared.shift_remove(&entity_id);
                    self.cs.history.stolen_hand.shift_remove(&entity_id);
                    let original_deck_entity = self.original_deck_entity(entity_id, true);
                    let joined_copy = self.is_sideboard_joined_copy(entity_id, card_id);
                    if !card_id.is_empty() && (!original_deck_entity || joined_copy) {
                        self.cs.my_hand_gained.insert(
                            entity_id,
                            HandGained {
                                card_id: card_id.to_owned(),
                                foreign: false,
                            },
                        );
                    }
                    self.cs.my_hand.insert(entity_id, card_id.to_owned());
                    self.cs.history.my_hand_enter_turn.insert(
                        entity_id,
                        HandEnterTurn {
                            turn: self.cs.game.turn,
                            from_mulligan: false,
                        },
                    );
                    if from_controller > 0 && from_controller != self.cs.my_player_id {
                        self.cs.reconnect_held_replay.shift_remove(&entity_id);
                    }
                    self.cs.reconnect_opp_hand_replay.shift_remove(&entity_id);
                    self.touch_held_oracle(entity_id, card_id, true);
                } else if from_me {
                    // 我的手牌被偷/换到对手手
                    self.cs.my_hand_gained.shift_remove(&entity_id);
                    self.cs.my_hand.shift_remove(&entity_id);
                    self.cs.history.my_hand_creator.shift_remove(&entity_id);
                    self.cs.history.my_hand_enter_turn.shift_remove(&entity_id);
                    self.cs.reconnect_held_replay.shift_remove(&entity_id);
                    self.cs.reconnect_opp_hand_replay.shift_remove(&entity_id);
                    self.cs.held_spell_casts.shift_remove(&entity_id);
                    self.cs.opp_hand.insert(
                        entity_id,
                        OppHandRec {
                            entity_id,
                            alarashi_transform: None,
                            cost_transform: None,
                            transform_hero: None,
                            mirror_form: None,
                            turn: self.cs.game.turn,
                            origin: OppHandOrigin::Created,
                            opening_coin: false,
                            aya_coin: None,
                            coin_birth: None,
                            attack_pool_pick: None,
                            unchosen_options: None,
                            ivory_discovery: None,
                            trust_fall: None,
                            ascent: None,
                            generation_hero: Default::default(),
                            attack_pool_play_seq: None,
                            scion_runes: 0,
                            creation_cost_delta: None,
                            pending_discount_source: None,
                            forged_in_hand: false,
                            health_payment_override: None,
                            recovered_card_id: None,
                            confirmed_choice: None,
                            icebelt_draw: None,
                            identified_by_bwonsamdi_boon: false,
                            arcanomicon_leyline: None,
                            informant_class: None,
                            creator_pool_actor: None,
                            generation_action: None,
                            hand_copy_pool: None,
                            excavated_treasure: None,
                            runic_discovery: None,
                            shatter: None,
                            card_id: (!card_id.is_empty()).then(|| card_id.to_owned()),
                            creator_card_id: None,
                        },
                    );
                    self.cs.history.stolen_hand.insert(entity_id);
                }
            }
            "DECK" => {
                self.transfer_deck_entity(entity_id, from_controller, to_controller, card_id);
            }
            "PLAY" => {
                // 精神控制类：场上持续物换边；随从计数跟随新控制者
                if from_controller != to_controller {
                    self.cs.pending_end_mana_secret = None;
                }
                if let Some(eff) = self.cs.effects.get_mut(&entity_id) {
                    eff.controller = to_controller;
                }
                if let Some(minion) = self.cs.minions_in_play.get_mut(&entity_id) {
                    minion.controller = to_controller;
                    if from_controller != to_controller {
                        minion.hand_play_turn = None;
                    }
                }
                if self.cs.unknown_type_in_play.contains_key(&entity_id) {
                    self.cs
                        .unknown_type_in_play
                        .insert(entity_id, to_controller);
                }
                if let Some(board) = self.cs.board.get_mut(&entity_id) {
                    board.controller = Some(to_controller);
                }
                if self.bg.bg_mode {
                    self.bg_control_change_play(entity_id, card_id, from_me, to_me, to_controller);
                }
            }
            "SECRET" => {
                if self.cs.effects.get(&entity_id).is_some_and(|effect| {
                    matches!(effect.kind, EffectKind::Quest | EffectKind::Objective)
                }) || self.secret_effect_kind(Some(card_id)).is_some()
                {
                    self.remember_secret_effect(
                        entity_id,
                        (!card_id.is_empty()).then_some(card_id),
                        to_controller,
                    );
                } else if to_me {
                    // 奥秘被偷到我方
                    self.cs.active_secrets.shift_remove(&entity_id);
                    self.cs.secret_creators.shift_remove(&entity_id);
                    self.cs.opp_known_secrets.shift_remove(&entity_id);
                    if self.is_secret_card(Some(card_id)) {
                        self.cs
                            .my_secret_cards
                            .insert(entity_id, card_id.to_owned());
                    }
                } else if from_me {
                    // 我方奥秘被偷
                    self.cs.my_secret_cards.shift_remove(&entity_id);
                    self.cs.active_secrets.insert(entity_id, IndexSet::new());
                    if self.is_secret_card(Some(card_id)) {
                        self.cs
                            .opp_known_secrets
                            .insert(entity_id, card_id.to_owned());
                    }
                }
            }
            _ => {}
        }
        if self.bg.bg_mode && matches!(zone, "HAND" | "PLAY") {
            self.with_bg_ctx(|ops, ctx| ops.refresh_bg_pool_holding(ctx));
        }
    }

    /* ═══════════ creatorUpdate ═══════════ */

    /* ═══════════ entityTag ═══════════ */

    /* ═══════════ playerTag / discover / attack / damage / counts ═══════════ */

    fn on_discover(&mut self, raw: &PowerEvent, session: DiscoverSession) {
        let source_card_id = session.source_card_id.as_deref();
        let source_entity_id = session.source_entity_id;
        let player_id = session.player_id;
        if let Some(source) = source_entity_id.filter(|_| source_card_id == Some("CATA_614")) {
            self.cs.history.informant_outcomes.swap_remove(&source);
        }
        if player_id == Some(self.cs.my_player_id)
            && source_card_id.map(strip_set_prefix) == Some(crate::card_id::AYA)
        {
            if let Some(source) = source_entity_id {
                self.cs.aya_choices.shift_remove(&source);
            }
        }
        self.note_assemble_offers(&session);
        self.note_sideboard_offers(player_id, source_card_id, &session.cards);
        // 我方无面谜团给出的两张
        self.note_faceless_offer(
            player_id,
            source_card_id,
            session.cards.iter().map(|c| c.card_id.clone()).collect(),
        );
        self.cs.discover = Some(session.clone());
        // 迟到的 EntitiesChosen 按 choiceId 归因
        self.cs.recent_discovers.insert(session.choice_id, session);
        while self.cs.recent_discovers.len() > RECENT_DISCOVERS_MAX {
            let Some(oldest) = self.cs.recent_discovers.keys().next().copied() else {
                break;
            };
            self.cs.recent_discovers.shift_remove(&oldest);
        }
        // 饰品 / 黑暗赠礼选择时刻登记候选（选择统计与落库）
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.on_bg_discover(ctx, raw));
        }
    }

    fn note_informant_outcome(
        &mut self,
        controller: i64,
        outcome: &crate::events::InformantOutcome,
    ) {
        if controller <= 0 || self.cs.my_player_id <= 0 || self.bg.bg_mode {
            return;
        }
        let Some(class) = self
            .infer_informant_class(outcome.offered.iter().map(String::as_str))
            .map(str::to_owned)
        else {
            return;
        };
        let history = &mut self.cs.history;
        if let Some(seq) = outcome
            .play_seq
            .filter(|_| controller != self.cs.my_player_id)
        {
            history.opp_play_pools.insert(
                (outcome.source_entity, seq),
                PlayedPoolEvidence::InformantClass(class.clone()),
            );
        }
        history
            .informant_outcomes
            .insert(outcome.source_entity, (controller, class));
    }

    /// 结束发现会话。
    fn on_discover_end(&mut self, choice_id: Option<i64>) {
        // 饰品 / 黑暗赠礼的选择窗口关闭
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.on_bg_discover_end(ctx, choice_id));
        }
        let current_choice = self.cs.discover.as_ref().map(|d| d.choice_id);
        // choiceId 比对
        let d = match choice_id {
            Some(cid) if current_choice != Some(cid) => self.cs.recent_discovers.get(&cid).cloned(),
            _ => self.cs.discover.clone(),
        };
        if let Some(d) = &d {
            self.note_assemble_offers(d);
            if !self.bg.bg_mode
                && (d.player_id.is_none() || d.player_id == Some(self.cs.my_player_id))
            {
                let has_discover = d
                    .source_card_id
                    .as_deref()
                    .and_then(|id| self.cards.get_by_alias(id))
                    .is_some_and(|c| card_has_mechanic(Some(c), "DISCOVER"));
                if has_discover {
                    self.cs.history.my_discovers += 1;
                }
            }
            self.cs.recent_discovers.shift_remove(&d.choice_id);
        }
        let is_current = d.as_ref().map(|d| d.choice_id) == current_choice && d.is_some();
        self.finish_live_assembly(choice_id);
        if is_current || choice_id.is_none() {
            if let Some(closed) = self.match_started_at().zip(current_choice) {
                self.closed_assembly_choice = Some(closed);
            }
            self.cs.discover = None;
            self.set_live_assembly(None);
        }
    }

    /// 处理攻击观测。
    fn on_attack(&mut self, ev: AttackEv<'_>) {
        let AttackEv {
            attacker_controller,
            attacker_is_hero,
            target_controller,
            target_is_hero,
            target_has_divine_shield,
            has_redirect_target,
            attack_resolution,
            action,
        } = ev;
        // 战棋：战斗阶段内首攻冻结阵容；招募阶段的攻击不算开战
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.on_bg_attack(ctx));
        }
        // 本局英雄攻击次数（战棋战斗不计）
        if !self.bg.bg_mode && attacker_is_hero && attacker_controller > 0 {
            if attacker_controller == self.cs.my_player_id {
                self.cs.history.hero_attacks.mine += 1;
            } else {
                self.cs.history.hero_attacks.opp += 1;
            }
        }
        // 本局友方角色攻击次数（`card-support-questions.md` Q17，穆拉丁的奋战；每个攻击块一次，战棋战斗不计）
        if !self.bg.bg_mode && attacker_controller > 0 {
            if attacker_controller == self.cs.my_player_id {
                self.cs.history.friendly_attacks.mine += 1;
            } else {
                self.cs.history.friendly_attacks.opp += 1;
            }
        }
        if let Some(action) = action {
            self.settle_secret_elims_before(action.seq);
        } else {
            self.settle_play_secret_elims();
        }
        if attacker_controller != self.cs.my_player_id {
            // 对手攻击是可确认动作边界
            self.begin_secret_action();
        } else if attacker_controller == self.cs.my_player_id
            && target_controller != self.cs.my_player_id
        {
            self.begin_secret_action();
            // 奥秘在其控制者（对手）回合不触发
            if self.cs.game.my_turn {
                let extra = SecretTriggerCtx {
                    attacker_is_hero: Some(attacker_is_hero),
                    target_has_divine_shield,
                    has_redirect_target,
                    ..SecretTriggerCtx::default()
                };
                let trigger_attack = |tracker: &mut Self, trigger| {
                    tracker.queue_secret_trigger(SecretTriggerQueue {
                        trigger,
                        extra: Some(&extra),
                        require_in_play_entity_id: None,
                        play: None,
                        require_minion_target: false,
                        action,
                        attack_resolution,
                    });
                };
                trigger_attack(self, SecretTrigger::AttackAny);
                if !attacker_is_hero {
                    trigger_attack(self, SecretTrigger::AttackByMinion);
                }
                if target_is_hero {
                    trigger_attack(self, SecretTrigger::AttackHero);
                    if !attacker_is_hero {
                        trigger_attack(self, SecretTrigger::AttackHeroByMinion);
                    }
                } else {
                    trigger_attack(self, SecretTrigger::AttackMinion);
                }
            }
        }
    }

    /// 处理伤害观测。
    fn on_damage(&mut self, ev: DamageEv<'_>) {
        if let Some(action) = ev.secret_action {
            self.settle_secret_elims_before(action.seq);
        }
        // 本回合英雄受击次数
        self.note_hero_hit_this_turn(ev);
        // 己方回合内英雄受到的伤害（累计饱和：畸形日志的极值不得溢出）
        if !self.bg.bg_mode && ev.is_hero && ev.controller > 0 {
            if ev.controller == self.cs.my_player_id {
                if self.cs.game.my_turn {
                    self.cs.history.damage_on_turn.mine = self
                        .cs
                        .history
                        .damage_on_turn
                        .mine
                        .saturating_add(ev.amount);
                }
            } else if !self.cs.game.my_turn {
                self.cs.history.damage_on_turn.opp =
                    self.cs.history.damage_on_turn.opp.saturating_add(ev.amount);
            }
        }
        // 清算（CS3_016）：归因 + 回合闸门 + 攻击者存活门。打在英雄身上被护甲吸收的部分也算（`card-support-questions.md`
        // 按已确认的吸收口径清算；`amount` 本身含吸收量，吸收量未知就不给
        if self.cs.game.my_turn
            && ev.attacker_entity_id.is_some()
            && ev.attacker_controller == Some(self.cs.my_player_id)
            && ev.attacker_is_minion == Some(true)
        {
            let extra = SecretTriggerCtx {
                minion_damage_dealt: if ev.is_hero {
                    ev.armor_absorbed.map(|_| ev.amount)
                } else {
                    Some(ev.amount)
                },
                ..SecretTriggerCtx::default()
            };
            self.fire_secret_trigger_for_play(
                SecretTrigger::MinionDealtDamage,
                Some(&extra),
                ev.attacker_entity_id,
                None,
                ev.secret_action,
            );
        }
        // 非公平游戏：我方回合对手英雄受伤（`Meta=DAMAGE` 含护甲吸收的部分，护甲被打掉也算）
        if !self.bg.bg_mode
            && self.cs.game.my_turn
            && ev.is_hero
            && ev.controller > 0
            && ev.controller != self.cs.my_player_id
            && ev.amount > 0
        {
            self.fire_secret_trigger_for_play(
                SecretTrigger::OwnerHeroDamaged,
                None,
                None,
                None,
                ev.secret_action,
            );
            if let Some(damaged) = self.cs.opp_hero_damaged_on_my_turn.as_mut() {
                *damaged = true;
            }
        }
    }

    /// `TAG_SCRIPT_DATA_NUM_1/2` 的作废标记：这次观测作废（[`script_num`] 为 `None`）就把实体记进
    /// `script_data_invalid`，正常观测（含 0）移除；效果进度读到作废实体回「不知道」。效果离场时由 `effects` 的清理一并移除。
    fn note_script_data_validity(&mut self, ev: &TagEv<'_>) {
        let key = (ev.entity_id, script_data_slot(ev.tag));
        if script_num(ev).is_none() {
            self.cs.script_data_invalid.insert(key);
        } else {
            self.cs.script_data_invalid.shift_remove(&key);
        }
    }

    /* ═══════════ 未来的时光流汇（TIME_436t2） ═══════════ */

    /// 「发现并召唤一条消耗 ≥5 的龙，并获取一张它的复制」：复制进手的身份 = **同一次使用**里这座地标刚召唤到场的
    /// 那只随从。Firestone `cards/conflux-future.ts` 的 `guessCardId` 是在**当前场上**取 `creatorEntityId == 地标实体`
    /// 里最新的一个；我们没有逐实体的场面快照，用「同一个块」代替「刚刚、还在场」：一次使用在日志里就是一个块，
    /// 召唤与复制进手都在里面。两边都记。创建者实体取解析器块上下文里的来源事实（`CREATOR` 的实体 id 与
    /// 它当时的卡号）；没有块上下文（JSON / 手写事件）或不在任何块里（重连快照把整手牌重放成顶层的 `CREATED→HAND`、
    /// 开局发牌）就既不记也不绑——拿不准不猜。
    ///
    /// * 随从 `→ PLAY`（非 PLAY→PLAY）且 `CREATOR` 是该地标：记为这个地标「本块召唤的」（块序号 + 卡号），
    ///   覆盖上一次使用的记录；随从离场不清——旧记录的块序号不会再出现，绑不到后面的复制；
    /// * `CREATED → HAND` 且 `CREATOR` 是该地标：只有记录的块序号与这次移动相同（同一次使用里刚召唤过）才绑给
    ///   这张手牌，首次写入为准；满场召唤不出来、只进复制的那次，块里没召唤就不绑；洗回牌库再抽回来的（DECK→HAND）
    ///   不绑；
    /// * 离手 / 变形：绑定作废（打出已揭示身份）。
    fn note_conflux_future_zone(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode {
            return;
        }
        if ev.identity_changed || (ev.from == "HAND" && ev.to != "HAND") {
            self.cs
                .history
                .conflux_hand_guess
                .shift_remove(&ev.entity_id);
        }
        let Some(creator) = ev
            .block_ctx
            .origin
            .as_deref()
            .and_then(|o| o.creator.as_ref())
            .filter(|c| c.entity_id > 0 && c.entity_id != ev.entity_id)
        else {
            return;
        };
        let creator_card = if creator.card_id.is_empty() {
            ev.creator_card_id.unwrap_or_default()
        } else {
            creator.card_id.as_str()
        };
        if strip_set_prefix(creator_card) != CONFLUX_FUTURE {
            return;
        }
        // 同一次使用 = 同一个块；不在任何块里的移动（快照重放、顶层行）没有「这次使用」可言
        let Some(block_seq) = ev.block_ctx.block_seq else {
            return;
        };
        if ev.to == "PLAY" && ev.from != "PLAY" {
            if !ev.card_id.is_empty() && self.zone_card_type(ev).as_deref() == Some("MINION") {
                self.cs
                    .history
                    .conflux_latest_summon
                    .insert(creator.entity_id, (block_seq, ev.card_id.to_owned()));
            }
        } else if ev.to == "HAND" && ev.from == "CREATED" {
            let same_use = self
                .cs
                .history
                .conflux_latest_summon
                .get(&creator.entity_id)
                .filter(|(seq, _)| *seq == block_seq);
            if let Some((_, summoned)) = same_use {
                self.cs
                    .history
                    .conflux_hand_guess
                    .entry(ev.entity_id)
                    .or_insert_with(|| summoned.clone());
            }
        }
    }

    /// 实体关联标签。`DISPLAY_CARD_ON_MOUSEOVER`（1078）=
    /// 关联牌 dbfId，`TAG_SCRIPT_DATA_ENT_1`（4）= 另一实体的 id，`SHATTERED`（4240）= 时间之沙创建的牌碎裂过。
    /// 解析器只转发正值 / `=1`，这里仍按值清掉（JSON 回放与将来放宽口径都对）。不按卡号过滤：标签挂在哪个实体
    /// 就记哪个（1078 / 4 也被别的牌用），查询时由卡号分派（`Tracker::entity_link_related`）。战棋不记。
    fn note_entity_link_tags(&mut self, ev: &TagEv<'_>) {
        if self.bg.bg_mode || ev.entity_id <= 0 {
            return;
        }
        match ev.tag {
            "DISPLAY_CARD_ON_MOUSEOVER" => {
                if ev.value > 0 {
                    self.cs.linked_dbf.insert(ev.entity_id, ev.value);
                } else {
                    self.cs.linked_dbf.shift_remove(&ev.entity_id);
                }
            }
            "TAG_SCRIPT_DATA_ENT_1" => {
                if ev.value > 0 {
                    self.cs.linked_entity.insert(ev.entity_id, ev.value);
                } else {
                    self.cs.linked_entity.shift_remove(&ev.entity_id);
                }
            }
            "SHATTERED" => {
                if ev.value == 1 {
                    self.cs.shattered.insert(ev.entity_id);
                } else {
                    self.cs.shattered.shift_remove(&ev.entity_id);
                }
            }
            _ => {}
        }
    }

    /// 关联标签随实体走：进 `SETASIDE` / `REMOVEDFROMGAME` 时清（同 Q8 `forget_q8_entity`）。创建进 `SETASIDE` 的
    /// 不清——定义块里的标签在 `CREATED→SETASIDE` 之前发出（恐怖之卵就是先在 SETASIDE 建好再上场）。变形也不清：
    /// 阿扎达斯之锤本身就是被发现的法术 `CHANGE_ENTITY` 变来的，新身份的 1078 同样先于 Zone 到；没带标签的
    /// 新身份不在分派表里，查不到。洗回牌库 / 进墓地都留着（学徒洗回牌库仍要列那张法术）。
    ///
    /// 同时维护 `setaside_identity`：带卡号进 SETASIDE 的实体记下身份（乌索尔的光环要重放的复制就放在那里），
    /// 离开 SETASIDE 的清掉。
    fn note_entity_link_zone(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode {
            return;
        }
        if ev.from == "SETASIDE" && ev.to != "SETASIDE" {
            self.cs.setaside_identity.shift_remove(&ev.entity_id);
        }
        if ev.to == "SETASIDE" && !ev.card_id.is_empty() {
            self.cs
                .setaside_identity
                .insert(ev.entity_id, ev.card_id.to_owned());
        }
        if ev.from == "CREATED" || !matches!(ev.to, "SETASIDE" | "REMOVEDFROMGAME") {
            return;
        }
        self.cs.linked_dbf.shift_remove(&ev.entity_id);
        self.cs.linked_entity.shift_remove(&ev.entity_id);
        self.cs.shattered.shift_remove(&ev.entity_id);
    }

    /// 在 SETASIDE 里被揭示 / 换身份的实体（对手乌索尔的法术复制先匿名建在 SETASIDE，再 `SHOW_ENTITY` 揭示）：
    /// 记下身份供 `TAG_SCRIPT_DATA_ENT_1` 反查。战棋不记。
    fn note_entity_link_reveal(&mut self, entity_id: i64, card_id: &str, zone: &str) {
        if self.bg.bg_mode || zone != "SETASIDE" || card_id.is_empty() {
            return;
        }
        self.cs
            .setaside_identity
            .insert(entity_id, card_id.to_owned());
    }

    /// `USE_ALTERNATE_CARD_TEXT`（955）按实体存——锐目侦察兵 `EDR_950` 在我方手里且为 1 时，
    /// 它的 `TAG_SCRIPT_DATA_NUM_6`（`note_q8_history_tag` 已存）是牌库顶那张牌的 dbfId（`pools.rs` 消费）。
    /// 0 / 负值删键（0 = 侦察兵不再知道下一张）。解析器不按区域 / 卡号过滤，这里也只按实体存；战棋不记。
    fn note_alt_card_text(&mut self, ev: &TagEv<'_>) {
        if self.bg.bg_mode || ev.tag != "USE_ALTERNATE_CARD_TEXT" || ev.entity_id <= 0 {
            return;
        }
        if ev.value > 0 {
            self.cs.alt_text.insert(ev.entity_id, ev.value);
        } else {
            self.cs.alt_text.shift_remove(&ev.entity_id);
        }
    }

    /// Q17 第 5b 批：动物伙伴升级特效（`CATAFX_TamePet_Reveal_Super` / `CATAFX_TamePet_Reveal_Fadeout_Super`）的
    /// `SUB_SPELL_END`，来源卡是驯服宠物 / 迁徙的雷象 / 自由漫步 → 记一次生效（Firestone `animal-companion-buffs.ts`：
    /// 来源实体即「缓冲实体」；该侧此后的伙伴费用按这份账累加，`Tracker::animal_companion_target_cost`）。两个 prefab
    /// 可能同一次效果各发一条，按来源实体去重；来源解析不到（实体 0 / 卡号空且查不到身份）不记。战棋不记。
    pub(super) fn note_tame_pet_sub_spell(
        &mut self,
        prefab: &str,
        source_entity_id: i64,
        source_card_id: &str,
        controller: i64,
    ) {
        const TAME_PET_PREFABS: [&str; 2] = [
            "CATAFX_TamePet_Reveal_Super",
            "CATAFX_TamePet_Reveal_Fadeout_Super",
        ];
        if self.bg.bg_mode
            || controller <= 0
            || source_entity_id <= 0
            || !TAME_PET_PREFABS.contains(&prefab)
        {
            return;
        }
        let card_id = if source_card_id.is_empty() {
            self.known_card_id_of_entity(source_entity_id)
        } else {
            source_card_id.to_owned()
        };
        if card_id.is_empty()
            || !self.rules.counter_table_contains(
                super::rules_api::CounterTable::AnimalCompanionUpgradeIds,
                &card_id,
            )
            || self
                .cs
                .history
                .companion_upgrades
                .iter()
                .any(|u| u.entity_id == source_entity_id)
        {
            return;
        }
        self.cs
            .history
            .companion_upgrades
            .push(super::session::CompanionUpgrade {
                controller,
                entity_id: source_entity_id,
                card_id,
            });
    }

    /// 更新已观测的区域张数。
    fn on_counts(&mut self, hand: &IndexMap<String, i64>, deck: &IndexMap<String, i64>) {
        let my = self.cs.my_player_id;
        let mut pids: Vec<i64> = Vec::new();
        for key in hand.keys().chain(deck.keys()) {
            let Ok(p) = key.parse::<i64>() else { continue };
            if p > 0 && p != my && !pids.contains(&p) {
                pids.push(p);
            }
        }
        let opp_id = self.resolve_opp_pid(Some(&pids));
        let get = |m: &IndexMap<String, i64>, pid: i64| -> i64 {
            if pid == 0 {
                0
            } else {
                m.get(&pid.to_string()).copied().unwrap_or(0)
            }
        };
        // 张数下限为 0。
        self.cs.counts = super::session::Counts {
            hand: super::session::PerSide {
                mine: get(hand, my).max(0),
                opp: get(hand, opp_id).max(0),
            },
            hand_known: super::session::PerSide {
                mine: my > 0 && hand.get(&my.to_string()).is_some_and(|n| *n >= 0),
                opp: opp_id > 0 && hand.get(&opp_id.to_string()).is_some_and(|n| *n >= 0),
            },
            deck: super::session::PerSide {
                mine: get(deck, my).max(0),
                opp: get(deck, opp_id).max(0),
            },
            deck_known: super::session::PerSide {
                mine: my > 0 && deck.get(&my.to_string()).is_some_and(|n| *n >= 0),
                opp: opp_id > 0 && deck.get(&opp_id.to_string()).is_some_and(|n| *n >= 0),
            },
        };
        self.cs.history.deck_ends.mine.awaiting_count = false;
        self.cs.history.deck_ends.opp.awaiting_count = false;
    }

    /* ═══════════ reveal / joust ═══════════ */

    /// 处理身份揭示；raw 原样交给战棋实现。
    fn on_reveal(&mut self, raw: &PowerEvent, ev: RevealEv<'_>) {
        self.on_reveal_opp_and_transient(&ev);
        self.on_reveal_secrets(&ev);
        self.on_reveal_in_play(&ev);
        self.on_reveal_deck_and_hand(&ev);
        if self.bg.bg_mode && !ev.card_id.is_empty() {
            // 先更新 my_hand 身份，再让战棋重算变形后的牌池占用和三连提示。
            self.with_bg_ctx(|ops, ctx| ops.on_bg_reveal(ctx, raw));
            if matches!(ev.zone, "HAND" | "PLAY") {
                self.with_bg_ctx(|ops, ctx| ops.refresh_bg_pool_holding(ctx));
            }
        }
    }

    /// 身份揭示（1/4）：对手手牌/明牌揭示、变身清理、连接/虚空/品质。
    fn on_reveal_opp_and_transient(&mut self, ev: &RevealEv<'_>) {
        let RevealEv {
            entity_id,
            card_id,
            controller,
            zone,
            premium,
            identity_changed,
            creator_card_id,
            ..
        } = *ev;
        if zone == "PLAY" && controller > 0 && crate::card_id::followup_discover(card_id).is_some()
        {
            self.cs
                .followup_discover_enchants
                .insert(entity_id, controller);
        } else if identity_changed == Some(true) {
            self.cs.followup_discover_enchants.swap_remove(&entity_id);
        }
        if zone == "HAND" && identity_changed != Some(true) && !card_id.is_empty() {
            self.reveal_icebelt_partner(entity_id, controller, card_id);
        }
        if identity_changed == Some(true) || card_id != crate::card_id::YSHAARJ_TITAN_BANE {
            self.cs.yshaarj_remaining.shift_remove(&entity_id);
        }
        if zone == "PLAY" && !card_id.is_empty() && identity_changed == Some(true) {
            if let Some(slot) = self.bg.bg_shop_slots.get_mut(&entity_id) {
                *slot = crate::bg::pool::bg_shop_slot(
                    entity_id,
                    slot.position,
                    card_id,
                    slot.minion_card_id.is_some(),
                    premium == 1,
                    &*self.cards,
                );
            }
        }
        self.with_bg_ctx(|ops, ctx| ops.note_bg_dark_gift(ctx, card_id));
        if zone == "SECRET"
            && identity_changed != Some(true)
            && !self.cs.opp_known_secrets.contains_key(&entity_id)
        {
            self.note_generated_secret_reveal(entity_id, controller, card_id, creator_card_id);
        }
        if controller > 0
            && controller != self.cs.my_player_id
            && matches!(zone, "HAND" | "PLAY")
            && identity_changed != Some(true)
            && !card_id.is_empty()
        {
            self.note_pillar_hand_face(entity_id, card_id, creator_card_id);
            self.note_hand_transform_reveal(entity_id, card_id);
            self.note_aya_coin_reveal(entity_id, card_id);
            if zone == "HAND" {
                if let Some(creator) = creator_card_id {
                    self.note_created_hand_reveal(entity_id, card_id, creator);
                }
                if creator_card_id.is_none_or(|id| id == crate::card_id::ASTROBIOLOGIST_EFFECT) {
                    self.note_astrobiologist_reveal(entity_id, card_id);
                }
                if creator_card_id.is_none_or(|id| id == crate::card_id::SCION_OF_INSIGHT) {
                    self.remember_scion_choice(entity_id, Some(card_id));
                }
                self.note_fixed_hand_result(entity_id, card_id, creator_card_id);
                self.note_murozond_reveal(entity_id, card_id, creator_card_id);
            }
            if creator_card_id == Some(crate::card_id::BREAKOUT_ARCHITECT) {
                self.note_breakout_spell_reveal(entity_id, card_id, None);
            }
        }
        if identity_changed == Some(true) {
            let owner_mine = (controller > 0).then_some(controller == self.cs.my_player_id);
            self.forget_changed_identity(entity_id, owner_mine, zone == "DECK");
            if card_id != crate::card_id::GODFREY_ATLAS {
                self.cs.godfrey_queues.shift_remove(&entity_id);
            }
        }
        if !card_id.is_empty() && card_id != crate::card_id::ECTOPLASM {
            self.cs.history.ectoplasm_births.swap_remove(&entity_id);
        }
        self.note_entity_link_reveal(entity_id, card_id, zone);
        if zone == "SETASIDE" && (!card_id.is_empty() || identity_changed == Some(true)) {
            if let Some(card) = self.cs.history.void_cards.get_mut(&entity_id) {
                card.card_id = card_id.to_owned();
            }
        }
        if premium > 0 {
            self.bg.bg_premium_entities.insert(entity_id);
        } else {
            self.bg.bg_premium_entities.shift_remove(&entity_id);
        }
    }

    /// 身份揭示（2/4）：奥秘区身份与排除同步。
    fn on_reveal_secrets(&mut self, ev: &RevealEv<'_>) {
        let RevealEv {
            entity_id,
            card_id,
            controller,
            zone,
            ..
        } = *ev;
        // 身份揭示与离开奥秘区是两件事；仍在 SECRET 的明牌奥秘继续显示并计数。
        if zone != "SECRET"
            && self.cs.active_secrets.contains_key(&entity_id)
            && self
                .cs
                .last_opp_secret_response
                .is_none_or(|(_, answered)| answered != entity_id)
        {
            self.drop_responded_secret_elims();
        }
        self.exclude_revealed_secret(entity_id, card_id);
        if zone == "SECRET"
            && controller > 0
            && controller != self.cs.my_player_id
            && self.is_secret_card(Some(card_id))
        {
            self.cs.active_secrets.entry(entity_id).or_default();
            self.cs
                .opp_known_secrets
                .insert(entity_id, card_id.to_string());
        } else {
            self.cs.active_secrets.shift_remove(&entity_id);
            self.forget_secret_hand_origin(entity_id);
            self.cs.secret_creators.shift_remove(&entity_id);
            self.cs.opp_known_secrets.shift_remove(&entity_id);
        }
        if zone == "SECRET"
            && controller == self.cs.my_player_id
            && self.is_secret_card(Some(card_id))
        {
            self.cs
                .my_secret_cards
                .insert(entity_id, card_id.to_string());
        }
    }

    /// 身份揭示（3/4）：场上随从、持续物、英雄技能与奥秘区效果实体。
    fn on_reveal_in_play(&mut self, ev: &RevealEv<'_>) {
        let RevealEv {
            entity_id,
            card_id,
            controller,
            zone,
            identity_changed,
            creator_dbf_id,
            creator_card_id,
            ..
        } = *ev;
        if zone == "PLAY" && !card_id.is_empty() {
            self.note_protoss_discount(
                entity_id,
                card_id,
                controller,
                creator_card_id,
                creator_dbf_id,
            );
            let card_type = self.card_type_exact(card_id);
            let current_power = self.cs.hero_power_entity.get(&controller).copied();
            if card_type.as_deref() == Some("HERO_POWER")
                && controller > 0
                && current_power.is_none_or(|active| active == entity_id)
            {
                self.register_hero_power(controller, entity_id, card_id);
            } else if current_power == Some(entity_id) && identity_changed == Some(true) {
                self.cs.hero_power_cards.shift_remove(&entity_id);
                if card_type.is_some() {
                    self.cs.hero_power_entity.shift_remove(&controller);
                }
            }
            let existing = self.cs.minions_in_play.get(&entity_id);
            let existing_seq = existing.map(|m| m.seq);
            let hand_play_turn = existing
                .filter(|m| {
                    identity_changed != Some(true)
                        && m.card_id == card_id
                        && m.controller == controller
                })
                .and_then(|m| m.hand_play_turn);
            match card_type.as_deref() {
                Some("MINION") => {
                    if identity_changed == Some(true)
                        && self.cs.game.in_game
                        && !self.bg.bg_mode
                        && self.cs.my_player_id > 0
                        && controller > 0
                        && controller != self.cs.my_player_id
                        && self
                            .cs
                            .minions_in_play
                            .get(&entity_id)
                            .is_some_and(|previous| {
                                previous.controller == controller && previous.card_id != card_id
                            })
                    {
                        self.cs
                            .history
                            .opp_summoned
                            .entry(card_id.to_owned())
                            .or_default()
                            .transformed_count += 1;
                    }
                    let seq = existing_seq.unwrap_or_else(|| {
                        self.cs.play_seq += 1;
                        self.cs.play_seq
                    });
                    self.cs.minions_in_play.insert(
                        entity_id,
                        MinionInPlay {
                            controller,
                            card_id: card_id.to_string(),
                            seq,
                            hand_play_turn,
                        },
                    );
                    self.cs.unknown_type_in_play.shift_remove(&entity_id);
                    self.cs.effects.shift_remove(&entity_id);
                }
                Some(_) => {
                    self.cs.minions_in_play.shift_remove(&entity_id);
                    self.clear_constructed_board_combat(entity_id);
                    self.cs.unknown_type_in_play.shift_remove(&entity_id);
                    if let Some(kind) = self.play_effect_kind(card_id) {
                        if let Some(effect) = self
                            .cs
                            .effects
                            .get_mut(&entity_id)
                            .filter(|e| e.card_id == card_id && e.kind == kind)
                        {
                            // 同块的入场事件已登记属性，随后揭示同一身份不应再次清空。
                            effect.controller = controller;
                        } else {
                            self.cs.effects.insert(
                                entity_id,
                                EffectEntry {
                                    entity_id,
                                    card_id: card_id.to_string(),
                                    controller,
                                    kind,
                                    ..EffectEntry::default()
                                },
                            );
                        }
                    } else {
                        self.cs.effects.shift_remove(&entity_id);
                    }
                }
                None => {
                    if let Some(m) = self.cs.minions_in_play.get_mut(&entity_id) {
                        m.card_id = card_id.to_string();
                    }
                    if let Some(effect) = self.cs.effects.get_mut(&entity_id) {
                        effect.card_id = card_id.to_string();
                    }
                }
            }
        } else if zone == "SECRET" && !card_id.is_empty() {
            if let Some(existing) = self.cs.effects.get_mut(&entity_id) {
                existing.card_id = card_id.to_string();
            }
            self.remember_secret_effect(entity_id, Some(card_id), controller);
        }
    }

    /// 身份揭示（4/4）：牌库与手牌记录、挂账补扣与品质学习。
    fn on_reveal_deck_and_hand(&mut self, ev: &RevealEv<'_>) {
        let RevealEv {
            entity_id,
            card_id,
            controller,
            zone,
            premium,
            creator_dbf_id,
            creator_card_id,
            ..
        } = *ev;
        // 我方牌库内的牌被揭示（探底/裂魂者的敌方复制 / 从牌库发现等）
        if controller == self.cs.my_player_id && zone == "DECK" && !card_id.is_empty() {
            // 揭示时带的创建者同样是逐张来源
            self.note_my_deck_creator(entity_id, controller, creator_card_id, creator_dbf_id);
            self.note_my_deck_reveal(
                entity_id,
                card_id,
                self.is_azalina_copy(creator_card_id, creator_dbf_id),
            );
        }
        // 对手手牌被明示
        if controller != self.cs.my_player_id && zone == "HAND" && !card_id.is_empty() {
            let cc = creator_card_id
                .map(str::to_owned)
                .or_else(|| creator_dbf_id.and_then(|d| self.card_id_of_dbf(d)));
            if let Some(rec) = self.cs.opp_hand.get_mut(&entity_id) {
                rec.card_id = Some(card_id.to_string());
                if rec.creator_card_id.is_none() {
                    if let Some(cc) = cc {
                        rec.creator_card_id = Some(cc);
                    }
                }
            }
        }
        // 我方手牌变形（CHANGE_ENTITY）
        if controller == self.cs.my_player_id && zone == "HAND" && !card_id.is_empty() {
            let had_gained = self.cs.my_hand_gained.contains_key(&entity_id);
            if let Some(gained) = self.cs.my_hand_gained.get_mut(&entity_id) {
                gained.card_id = card_id.to_string();
            }
            if self.cs.my_hand.contains_key(&entity_id) {
                let prev = self.cs.my_hand.get(&entity_id).cloned().unwrap_or_default();
                self.cs.my_hand.insert(entity_id, card_id.to_string());
                self.note_my_hand_creator(entity_id, creator_card_id, creator_dbf_id);
                self.touch_held_oracle(entity_id, card_id, false);
                // 隐藏入手牌延迟揭示时，已观察的生成 / 他方来源不因重连挂账而丢失。
                let acquired = self.acquired_hand_entity(entity_id, card_id);
                if !had_gained
                    && prev.is_empty()
                    && (acquired
                        || (!self.cs.pending_deck_exit.contains_key(&entity_id)
                            && !self.cs.my_deck_origin.contains_key(&entity_id)))
                {
                    self.cs.my_hand_gained.insert(
                        entity_id,
                        HandGained {
                            card_id: card_id.to_string(),
                            foreign: false,
                        },
                    );
                }
            }
        }
        // 牌库内揭示：身份就此已知
        if zone == "DECK" && !card_id.is_empty() {
            self.note_deck_known(
                entity_id,
                controller,
                card_id,
                DeckKnownSource::Reveal,
                None,
            );
        }
        // 隐藏离库的挂账实体现在揭示了身份：补记扣减
        let px = self.cs.pending_deck_exit.get(&entity_id).copied();
        if let (Some(px), false) = (px, card_id.is_empty()) {
            self.cs.pending_deck_exit.shift_remove(&entity_id);
            let az = self.is_azalina_copy(None, creator_dbf_id);
            if px.mine {
                self.cs
                    .my_deck_origin
                    .insert(entity_id, card_id.to_string());
                if az {
                    self.cs.my_deck_generated.insert(entity_id);
                }
                self.debit_my_deck_card(entity_id, card_id);
                self.cs.my_deck_debited.insert(entity_id);
                // 补记「获得」标记
                if zone == "HAND" && controller == self.cs.my_player_id {
                    let foreign = az || self.drawn_face_outside_list(entity_id, card_id);
                    if foreign
                        || self.cs.my_deck_generated.contains(&entity_id)
                        || self.is_sideboard_joined_copy(entity_id, card_id)
                    {
                        self.cs.my_hand_gained.insert(
                            entity_id,
                            HandGained {
                                card_id: card_id.to_string(),
                                foreign,
                            },
                        );
                    }
                }
            } else {
                self.cs
                    .history
                    .opp_deck_origin
                    .insert(entity_id, card_id.to_string());
                if !self.cs.history.opp_deck_generated.contains(&entity_id) {
                    self.opp_dec_remaining(card_id);
                }
                self.cs.history.opp_deck_debited.insert(entity_id);
            }
        }
        // 品质学习
        if controller == self.cs.my_player_id && !card_id.is_empty() && premium > 0 {
            self.learn_premium(card_id, premium);
        }
        if controller == self.cs.my_player_id && zone == "HAND" {
            self.note_opening_coin_play_if_due();
        }
    }

    /// 记录拼点揭示。
    fn on_joust(&mut self, entity_id: i64, card_id: &str, controller: i64, zone: &str) {
        if !zone.is_empty() && zone != "DECK" {
            return;
        }
        self.note_deck_known(entity_id, controller, card_id, DeckKnownSource::Joust, None);
    }

    /* ═══════════ 牌库知识模型 ═══════════ */

    /* ═══════════ ZONE_PIPELINE 各步 ═══════════ */

    /// pipeline 2：手牌侧清理。
    fn apply_hand_zone(&mut self, ev: &ZoneEv<'_>, from_mine: bool) {
        if ev.from != "HAND" || ev.to == "HAND" {
            return;
        }
        // 非起始卡组牌打出计数：登记删除前采样
        // 被效果从手牌拉上场（无 PLAY 块）不是「打出」：HAND→PLAY 只认 being_played
        let played_now = is_play_move(ev);
        if played_now && !self.bg.bg_mode && !ev.card_id.is_empty() {
            if from_mine {
                if self.acquired_hand_entity(ev.entity_id, ev.card_id) {
                    self.cs.history.not_in_deck_played.mine += 1;
                }
            } else if let Some(rec) = self.cs.opp_hand.get(&ev.entity_id) {
                if rec.origin == OppHandOrigin::Created || rec.creator_card_id.is_some() {
                    self.cs.history.not_in_deck_played.opp += 1;
                }
            }
        }
        if from_mine {
            self.cs.my_hand_gained.shift_remove(&ev.entity_id);
            self.cs.my_hand.shift_remove(&ev.entity_id);
            self.cs.history.my_hand_creator.shift_remove(&ev.entity_id);
            if !ev.being_played {
                self.cs.held_spell_casts.shift_remove(&ev.entity_id);
            }
        } else {
            if ev.during_mulligan && ev.to == "DECK" {
                self.cs.history.mulligan_count += 1;
            }
            self.cs.opp_hand.shift_remove(&ev.entity_id);
            self.cs
                .generated_hand_cost_enchants
                .retain(|_, (target, _)| *target != ev.entity_id);
            // 离开对手手牌即不再是「被偷在手」
            self.cs.history.stolen_hand.shift_remove(&ev.entity_id);
            self.clear_hand_buffs(ev.entity_id);
        }
    }

    /// pipeline 3a：去向方为我。
    fn apply_my_dest_zone(&mut self, ev: &ZoneEv<'_>, from_mine: bool, az_copy: bool) {
        let pending_exit = self.cs.pending_deck_exit.get(&ev.entity_id).copied();
        if pending_exit.is_some_and(|p| p.mine) && !ev.card_id.is_empty() {
            self.cs.pending_deck_exit.shift_remove(&ev.entity_id);
            self.cs
                .my_deck_origin
                .insert(ev.entity_id, ev.card_id.to_owned());
            if !self.cs.my_deck_debited.contains(&ev.entity_id) {
                if az_copy {
                    self.cs.my_deck_generated.insert(ev.entity_id);
                }
                self.debit_my_deck_card(ev.entity_id, ev.card_id);
                self.cs.my_deck_debited.insert(ev.entity_id);
            }
        }
        // 调度阶段抽牌不计；从对手牌库拉来的不算「抽牌」
        if ev.from == "DECK"
            && ev.to == "HAND"
            && from_mine
            && !ev.during_mulligan
            && !ev.setup_phase
            && !self.rewind_replayed(ev, false)
        {
            self.cs.history.cards_drawn.mine += 1;
            self.cs.cards_drawn_this_turn.mine += 1;
            // Older or synthetic streams can supply only the moves, without
            // a root action or the game's separate draw count.
            if ev.block_ctx.secret_action.is_none()
                && !ev.synthesized_snapshot
                && !ev.block_ctx.in_game_reset
                && self.cs.unobserved_turn.is_none()
                && self.cs.cards_drawn_this_turn.mine == 2
            {
                self.begin_secret_action();
                self.fire_secret_trigger(SecretTrigger::CardDrawn, None, None);
            }
        }
        // 我方手牌实体登记
        if ev.to == "HAND" {
            self.cs.my_hand.insert(ev.entity_id, ev.card_id.to_owned());
            // 重连快照重放的是已在手的牌：已有入手回合就保留
            let keep_enter_turn = ev.synthesized_snapshot
                && self
                    .cs
                    .history
                    .my_hand_enter_turn
                    .contains_key(&ev.entity_id);
            if !keep_enter_turn {
                self.cs.history.my_hand_enter_turn.insert(
                    ev.entity_id,
                    HandEnterTurn {
                        turn: self.cs.game.turn,
                        from_mulligan: ev.during_mulligan || ev.setup_phase,
                    },
                );
            }
            self.note_my_hand_creator(ev.entity_id, ev.creator_card_id, ev.creator_dbf_id);
            self.touch_held_oracle(ev.entity_id, ev.card_id, ev.from != "HAND");
        }
        // 我方手牌「获得」跟踪
        if ev.to == "HAND" && !ev.card_id.is_empty() && ev.synthesized_snapshot && !az_copy {
            let replayed = self
                .cs
                .reconnect_my_hand_gained_replay
                .shift_remove(&ev.entity_id);
            let acquired = self.acquired_hand_entity(ev.entity_id, ev.card_id)
                || (!self.original_deck_entity(ev.entity_id, true)
                    && (ev.creator_card_id.is_some()
                        || ev.creator_dbf_id.is_some()
                        || is_the_coin(ev.card_id)));
            if replayed.is_some() || acquired {
                self.cs.my_hand_gained.insert(
                    ev.entity_id,
                    HandGained {
                        card_id: ev.card_id.to_owned(),
                        foreign: replayed.is_some_and(|r| r.foreign),
                    },
                );
            }
        } else if ev.to == "HAND"
            && !ev.card_id.is_empty()
            && (az_copy
                || (!ev.setup_phase && !ev.during_mulligan)
                || (ev.from == "CREATED" && is_the_coin(ev.card_id)))
        {
            // 幸运币开局（setup / 调度期）CREATED→HAND 也登记「获得」：与对手侧（setup 阶段
            // CREATED→HAND 记「生成」）同一口径计「非起始卡组牌」（见 counters.rs）
            let own_draw = ev.from == "DECK" && from_mine;
            let foreign =
                az_copy || (own_draw && self.drawn_face_outside_list(ev.entity_id, ev.card_id));
            let original_deck_entity = self.original_deck_entity(ev.entity_id, true);
            // 并入牌库的备牌区复制（Beatrix）在卡组模型里，但按游戏口径不算初始卡组
            let joined_copy = self.is_sideboard_joined_copy(ev.entity_id, ev.card_id);
            // 本局洗入 / 偷来进我方牌库的实体被抽到：不在初始卡组（Techysaurus 口径）
            let generated_draw = own_draw && self.cs.my_deck_generated.contains(&ev.entity_id);
            if (!own_draw && !original_deck_entity) || foreign || joined_copy || generated_draw {
                self.cs.my_hand_gained.insert(
                    ev.entity_id,
                    HandGained {
                        card_id: ev.card_id.to_owned(),
                        foreign,
                    },
                );
            }
        }
        // 品质学习（对手打到我方一侧的伪装随从是对手的牌）
        if !ev.card_id.is_empty() && ev.premium > 0 && (from_mine || !is_play_move(ev)) {
            self.learn_premium(ev.card_id, ev.premium);
        }
        // 打出按发起方归属（伪装随从可打到任意一侧，落点不等于打出方）
        if is_play_move(ev) && !ev.card_id.is_empty() {
            if from_mine {
                self.note_my_play(ev);
            } else {
                self.note_opp_play(ev);
            }
        }
        if ev.from == "PLAY"
            && ev.to == "GRAVEYARD"
            && self.zone_card_type(ev).as_deref() == Some("MINION")
        {
            self.cs.history.minions_died.mine += 1;
            self.cs.minions_died_this_turn.mine += 1;
        }
    }

    /// 我方打出一张牌（HAND→PLAY/SECRET 经 PLAY 块，或直接进奥秘区）的全部记账。
    fn note_my_play(&mut self, ev: &ZoneEv<'_>) {
        // 回溯重放同一张牌不是第二次打出
        if self.rewind_replayed(ev, true) {
            self.begin_secret_action();
            return;
        }
        if crate::card_id::strip_set_prefix(ev.card_id) == crate::card_id::AMALGAM_OF_THE_DEEP {
            self.cs.history.my_amalgam_plays.swap_remove(&ev.entity_id);
            if let Some(play) = self.amalgam_play(ev) {
                self.cs.history.my_amalgam_plays.insert(ev.entity_id, play);
            }
        }
        {
            let cur = self.cs.played.mine.get(ev.card_id).copied().unwrap_or(0);
            self.cs.played.mine.insert(ev.card_id.to_owned(), cur + 1);
            let card = self.cards.get_by_alias(ev.card_id).cloned();
            let card_type = self.zone_card_type(ev);
            if let Some(card_type) = &card_type {
                self.played_card_types
                    .insert(ev.card_id.to_owned(), card_type.clone());
            }
            // 被反制（COUNTER）：打出照记，法术类计数（本回合法术 / 学派 / 法术法力 / 持有期 oracle）
            // 不计（HDT v1.44.6 同口径）
            let spell = card_type.as_deref() == Some("SPELL");
            let observation = self.spell_observation(ev);
            let countered = !spell && self.note_countered_play(ev.entity_id, ev.card_id, true);
            if !spell && !countered && self.rules.deck_taint_on_play(ev.card_id) {
                self.cs.deck_model_tainted.mine = true;
            }
            self.note_match_play(MatchSide::Me, ev, spell, observation.clone());
            if spell {
                self.record_spell_cast(ev, true, card.as_ref(), observation.clone());
            }
            if ev.being_played {
                self.cs.cards_played_this_turn.mine += 1;
                self.note_dragon_played(ev.card_id, true);
                if !countered && !spell {
                    self.note_elemental_play(card.as_ref(), card_type.as_deref(), true);
                    self.note_once_per_game_play(MatchSide::Me, ev.card_id);
                }
                self.note_class_played(ev.card_id, true);
                self.begin_secret_action();
                let entered = self
                    .cs
                    .history
                    .my_hand_enter_turn
                    .get(&ev.entity_id)
                    .copied();
                let played_entered_hand_this_turn = entered
                    .filter(|e| !e.from_mulligan)
                    .map(|e| e.turn == self.cs.game.turn);
                let extra = SecretTriggerCtx {
                    played_entered_hand_this_turn,
                    ..SecretTriggerCtx::default()
                };
                // PLAY 块内已有奥秘 TRIGGER（法术反制等）：这次打出被奥秘响应了，
                // 不再按「已打出 / 已施放」排除其它奥秘。
                // 奥秘在其控制者（对手）回合不触发：打出类排除只在「我方发起且我方回合」生效
                if !ev.secret_triggered_in_play && self.cs.game.my_turn {
                    let play = (observation.clone(), ev.block_ctx.block_seq);
                    let action = ev.block_ctx.secret_action.as_ref();
                    self.fire_secret_trigger_for_play(
                        SecretTrigger::CardPlayed,
                        Some(&extra),
                        None,
                        (spell || action.is_some()).then(|| play.clone()),
                        action,
                    );
                    // 休眠入场不触发点名系奥秘
                    if card_type.as_deref() == Some("MINION") && !ev.dormant {
                        self.fire_secret_trigger_for_play(
                            SecretTrigger::MinionPlayed,
                            None,
                            None,
                            action.map(|_| play.clone()),
                            action,
                        );
                    } else if card_type.as_deref() == Some("SPELL") {
                        // SPELL_PLAYED describes the attempted play (it includes
                        // Counterspell). Non-trigger inference must still wait
                        // for the whole PLAY's response window to close.
                        self.fire_secret_trigger_for_play(
                            SecretTrigger::SpellPlayed,
                            None,
                            None,
                            Some(play.clone()),
                            action,
                        );
                        // 目标要等 PLAY 封口才知道是不是随从
                        self.queue_secret_trigger(SecretTriggerQueue {
                            trigger: SecretTrigger::SpellTargetsMinion,
                            extra: None,
                            require_in_play_entity_id: None,
                            play: Some(play),
                            require_minion_target: true,
                            action,
                            attack_resolution: None,
                        });
                    } else if card_type.as_deref() == Some("WEAPON") && !countered {
                        self.fire_secret_trigger_for_play(
                            SecretTrigger::WeaponPlayed,
                            None,
                            None,
                            Some(play),
                            action,
                        );
                    }
                }
                let mechanics = card.as_ref().and_then(|c| c.mechanics.clone());
                if !countered && !spell {
                    self.note_oracle_play(ev.card_id, mechanics.as_deref());
                }
            }
        }
    }

    /// pipeline 3b：去向方为对手。
    fn apply_opp_dest_zone(&mut self, ev: &ZoneEv<'_>, from_mine: bool) {
        if ev.from == "DECK"
            && ev.to == "HAND"
            && !from_mine
            && !ev.during_mulligan
            && !ev.setup_phase
            && !self.rewind_replayed(ev, false)
        {
            self.cs.history.cards_drawn.opp += 1;
            self.cs.cards_drawn_this_turn.opp += 1;
        }
        // 打出按发起方归属：我方把伪装随从打到对手一侧也是「我方打出」
        if is_play_move(ev) && !ev.card_id.is_empty() {
            if from_mine {
                self.note_my_play(ev);
            } else {
                self.note_opp_play(ev);
            }
        }
        // 衍生/召唤进场提醒（重连快照重放在场随从不是召唤）
        self.note_opp_summoned(ev);
        if ev.from == "PLAY"
            && ev.to == "GRAVEYARD"
            && self.zone_card_type(ev).as_deref() == Some("MINION")
        {
            self.cs.history.minions_died.opp += 1;
            self.cs.minions_died_this_turn.opp += 1;
            // 奥秘在其控制者（对手）回合不触发
            if self.cs.game.my_turn {
                let died = self.cards.get_by_alias(ev.card_id);
                let db_occupies = died.map(|d| {
                    d.mechanics
                        .as_ref()
                        .is_some_and(|m| m.iter().any(|x| x == "DEATHRATTLE" || x == "REBORN"))
                });
                let dr = if ev.deathrattle || ev.reborn {
                    Some(true)
                } else {
                    db_occupies
                };
                let extra = SecretTriggerCtx {
                    died_has_deathrattle: dr,
                    owner_death_survivor: self.avenge_survivor(ev),
                    died_turn_after_hand_play: self.died_turn_after_hand_play(ev).then_some(true),
                    ..SecretTriggerCtx::default()
                };
                self.fire_secret_trigger_for_play(
                    SecretTrigger::OppMinionDied,
                    Some(&extra),
                    None,
                    None,
                    ev.block_ctx.secret_action.as_ref(),
                );
            }
        }
        self.track_opp_hand_enter(ev, from_mine);
    }

    /// 对手打出一张牌的全部记账（含对手牌库挂账的「二选一」销账）。
    fn note_opp_play(&mut self, ev: &ZoneEv<'_>) {
        if self.rewind_replayed(ev, true) {
            self.begin_secret_action();
            return;
        }
        self.finish_board_copies(ev);
        self.note_cheese_play(ev);
        if let Some(seq) = ev
            .block_ctx
            .first_play_zone_seq
            .filter(|_| ev.card_id == crate::card_id::CHRONO_LORD_EPOCH)
        {
            let pool = self.dynamic_related_for(ev.card_id, MatchSide::Opp, None);
            if let Some(pool) = pool {
                let record = self
                    .cs
                    .history
                    .opp_play_pools
                    .entry((ev.entity_id, seq))
                    .or_insert_with(|| PlayedPoolEvidence::EnemyDeckEffect {
                        source: ev.card_id.to_owned(),
                        prior_minions: Vec::new(),
                        destroy_targets: IndexMap::new(),
                        top_cards: IndexMap::new(),
                    });
                if let PlayedPoolEvidence::EnemyDeckEffect { prior_minions, .. } = record {
                    *prior_minions = pool.cards.into_iter().map(|c| c.card_id).collect();
                }
            }
        }
        if strip_set_prefix(ev.card_id) == crate::card_id::DREAMPLANNER_ZEPHRYS {
            if let Some((seq, tours)) = ev
                .block_ctx
                .first_play_zone_seq
                .zip(ev.block_ctx.zephrys_play_tours.as_ref())
            {
                self.cs.history.opp_play_pools.insert(
                    (ev.entity_id, seq),
                    PlayedPoolEvidence::ZephrysTours(tours.clone()),
                );
            }
        }
        if let Some((seq, play)) = ev.block_ctx.first_play_zone_seq.zip(self.amalgam_play(ev)) {
            self.cs.history.opp_play_pools.insert(
                (ev.entity_id, seq),
                PlayedPoolEvidence::Amalgam {
                    play,
                    revealed: IndexMap::new(),
                },
            );
        }
        let informant_class = (ev.card_id == "CATA_614")
            .then(|| self.informant_class(ev.entity_id))
            .flatten();
        {
            let cur = self.cs.played.opp.get(ev.card_id).copied().unwrap_or(0);
            self.cs.played.opp.insert(ev.card_id.to_owned(), cur + 1);
            let play_seq = ev.block_ctx.first_play_zone_seq;
            let play = OppPlay {
                entity_id: ev.entity_id,
                seq: play_seq,
                choose_one_index: ev.block_ctx.play_choose_one_index,
                choose_one_face: ev.block_ctx.play_choose_one_face.clone(),
                excavation_legendaries: play_seq.and_then(|_| {
                    self.excavator_legendaries(ev.card_id, self.related_player_id(MatchSide::Opp))
                        .map(Vec::into_boxed_slice)
                }),
                excavated_twice: self
                    .rules
                    .hand_condition_of(ev.card_id)
                    .filter(|rule| **rule == crate::rules::pools::HandCondition::ExcavatedTwice)
                    .and_then(|rule| self.missing_for_resource_condition(rule, MatchSide::Opp))
                    .map(|left| left == 0),
            };
            let history = &mut self.cs.history;
            if let Some(prior) = history.opp_last_play.insert(ev.card_id.to_owned(), play) {
                if let Some(seq) = prior.seq.filter(|seq| Some(*seq) != play_seq) {
                    let key = (prior.entity_id, seq);
                    // An earlier play can still have generated cards in hand.
                    if !matches!(
                        history.opp_play_pools.get(&key),
                        Some(
                            PlayedPoolEvidence::Creator { .. }
                                | PlayedPoolEvidence::Breakout { .. }
                                | PlayedPoolEvidence::DeckCast { .. }
                                | PlayedPoolEvidence::BoardCopies(_)
                                | PlayedPoolEvidence::FinsCopies(_)
                                | PlayedPoolEvidence::Amalgam { .. }
                                | PlayedPoolEvidence::HandTransforms { .. }
                                | PlayedPoolEvidence::Alarashi { .. }
                                | PlayedPoolEvidence::Attacks { .. }
                                | PlayedPoolEvidence::Scion { .. }
                                | PlayedPoolEvidence::HandCopy { .. }
                        )
                    ) {
                        history.opp_play_pools.swap_remove(&key);
                    }
                }
            }
            if let (Some(seq), Some(class)) = (play_seq, informant_class) {
                history
                    .opp_play_pools
                    .entry((ev.entity_id, seq))
                    .or_insert_with(|| PlayedPoolEvidence::InformantClass(class.to_owned()));
            }
            if let Some(seq) = play_seq.filter(|_| ev.card_id == crate::card_id::ECTOPLASM) {
                if let Some(birth) = history.ectoplasm_births.get(&ev.entity_id) {
                    history.opp_play_pools.insert(
                        (ev.entity_id, seq),
                        PlayedPoolEvidence::Ectoplasm(birth.cards.clone()),
                    );
                }
            }
            if ev.premium > 0 {
                let prev = self
                    .cs
                    .history
                    .opp_premium
                    .get(ev.card_id)
                    .copied()
                    .unwrap_or(0);
                self.cs
                    .history
                    .opp_premium
                    .insert(ev.card_id.to_owned(), prev.max(ev.premium));
            }
            // 对手牌库扣减「二选一」。挂账按离库时的牌库归边（p.mine）：我方牌库隐藏离开、
            // 进了对手手牌再被打出的，销的是我方那本账
            match self.cs.pending_deck_exit.shift_remove(&ev.entity_id) {
                Some(p) if !p.mine => {
                    self.cs
                        .history
                        .opp_deck_origin
                        .insert(ev.entity_id, ev.card_id.to_owned());
                    if !self.cs.history.opp_deck_generated.contains(&ev.entity_id) {
                        self.opp_dec_remaining(ev.card_id);
                    }
                    self.cs.history.opp_deck_debited.insert(ev.entity_id);
                }
                Some(_) => {
                    self.cs
                        .my_deck_origin
                        .insert(ev.entity_id, ev.card_id.to_owned());
                    if !self.cs.my_deck_debited.contains(&ev.entity_id) {
                        self.debit_my_deck_card(ev.entity_id, ev.card_id);
                        self.cs.my_deck_debited.insert(ev.entity_id);
                    }
                }
                None => {}
            }
            let card = self.cards.get_by_alias(ev.card_id).cloned();
            let card_type = self.zone_card_type(ev);
            if let Some(card_type) = &card_type {
                self.played_card_types
                    .insert(ev.card_id.to_owned(), card_type.clone());
            }
            // 被我方反制的对手法术：同我方口径不计法术类计数
            let spell = card_type.as_deref() == Some("SPELL");
            let observation = self.spell_observation(ev);
            let countered = !spell && self.note_countered_play(ev.entity_id, ev.card_id, false);
            if !spell && !countered && self.rules.deck_taint_on_play(ev.card_id) {
                self.cs.deck_model_tainted.opp = true;
            }
            if !countered
                && ev.being_played
                && strip_set_prefix(ev.card_id) == crate::card_id::CHATTY_MACAW
            {
                if let Some((seq, spell)) = ev.block_ctx.first_play_zone_seq.and_then(|seq| {
                    let pool = self.dynamic_related_for(ev.card_id, MatchSide::Opp, None)?;
                    let spell = pool.cards.into_iter().next()?.card_id;
                    Some((seq, spell))
                }) {
                    self.cs
                        .history
                        .opp_play_pools
                        .insert((ev.entity_id, seq), PlayedPoolEvidence::EnemySpell(spell));
                }
            }
            self.note_match_play(MatchSide::Opp, ev, spell, observation.clone());
            if spell {
                self.record_spell_cast(ev, false, card.as_ref(), observation);
            }
            if ev.being_played {
                self.begin_secret_action();
                self.cs.cards_played_this_turn.opp += 1;
                self.note_dragon_played(ev.card_id, false);
                if !countered && !spell {
                    self.note_elemental_play(card.as_ref(), card_type.as_deref(), false);
                    self.note_once_per_game_play(MatchSide::Opp, ev.card_id);
                }
                self.note_class_played(ev.card_id, false);
            }
        }
    }

    /// 对手侧衍生 / 召唤进场提醒（HAND / PLAY 以外进场）。
    fn note_opp_summoned(&mut self, ev: &ZoneEv<'_>) {
        if ev.to == "PLAY"
            && ev.from != "HAND"
            && ev.from != "PLAY"
            && !ev.card_id.is_empty()
            && !ev.setup_phase
            && !ev.synthesized_snapshot
            && !self.bg.bg_mode
        {
            let t = self.zone_card_type(ev);
            if matches!(t.as_deref(), Some("MINION" | "WEAPON")) && !ev.identity_changed {
                let (actor, seq, source) = match ev.from {
                    "CREATED" if ev.block_ctx.direct_created_play_seq.is_none() => {
                        // A second copy can name the first summoned minion as its creator.
                        // Require both physical entities to belong to the source's own play.
                        let block = ev.block_ctx;
                        let source = block
                            .block_source_entity
                            .zip(block.direct_minion_effect_play_seq)
                            .filter(|key| {
                                self.cs
                                    .history
                                    .opp_play_products
                                    .get(key)
                                    .is_some_and(|record| {
                                        block.draw_source_card_id.as_deref()
                                            == Some(record.source.as_str())
                                            && block
                                                .creator_entity_id
                                                .and_then(|id| record.minions.get(&id.get()))
                                                .is_some_and(|parent| parent.card_id == ev.card_id)
                                    })
                            });
                        (
                            source.map(|key| key.0),
                            source.map(|key| key.1),
                            block.draw_source_card_id.as_deref(),
                        )
                    }
                    "CREATED" | "SETASIDE" => (
                        ev.block_ctx.creator_entity_id.map(|id| id.get()),
                        ev.block_ctx.direct_created_play_seq,
                        ev.creator_card_id,
                    ),
                    "DECK"
                        if t.as_deref() == Some("MINION")
                            && ev.from_controller.is_none_or(|p| p == ev.controller) =>
                    {
                        (
                            ev.block_ctx.block_source_entity,
                            ev.block_ctx.direct_minion_effect_play_seq,
                            ev.block_ctx.draw_source_card_id.as_deref(),
                        )
                    }
                    _ => (None, None, None),
                };
                if let (Some(actor), Some(seq), Some(source_id)) = (actor, seq, source) {
                    let record = self
                        .cs
                        .history
                        .opp_play_products
                        .entry((actor, seq))
                        .or_insert_with(|| super::session::PlayProducts {
                            source: source_id.to_owned(),
                            ..Default::default()
                        });
                    if record.source == source_id {
                        if t.as_deref() == Some("WEAPON") {
                            record
                                .weapons
                                .entry(ev.entity_id)
                                .or_insert_with(|| ev.card_id.to_owned());
                        } else {
                            let (attack, health) = ev.block_ctx.direct_summon_stats;
                            record.minions.entry(ev.entity_id).or_insert_with(|| {
                                super::session::SummonedMinion {
                                    card_id: ev.card_id.to_owned(),
                                    attack,
                                    health,
                                }
                            });
                        }
                    }
                }
                let later = match ev.from {
                    "DECK"
                        if ev
                            .from_controller
                            .is_none_or(|owner| owner == ev.controller) =>
                    {
                        ev.block_ctx.aura_recruit.map(|(source, seq)| {
                            (
                                source,
                                "JAIL_327",
                                crate::events::SummonEffect {
                                    seq,
                                    location: None,
                                },
                            )
                        })
                    }
                    "CREATED" | "SETASIDE" => ev
                        .block_ctx
                        .creator_entity_id
                        .zip(ev.creator_card_id)
                        .zip(ev.block_ctx.later_summon.as_ref())
                        .map(|((entity, source), effect)| (entity.get(), source, effect.clone())),
                    _ => None,
                };
                if let (Some("MINION"), Some((source, source_card, effect))) = (t.as_deref(), later)
                {
                    let record = self
                        .cs
                        .history
                        .opp_later_summons
                        .entry((source, effect.seq))
                        .or_insert_with(|| super::session::LaterSummons {
                            source: source_card.to_owned(),
                            effect,
                            cards: IndexMap::new(),
                        });
                    if record.source == source_card {
                        record
                            .cards
                            .entry(ev.entity_id)
                            .or_insert_with(|| ev.card_id.to_owned());
                    }
                }
            }
            let counts = matches!(
                t.as_deref(),
                Some("MINION") | Some("WEAPON") | Some("LOCATION")
            ) || t.is_none();
            if counts {
                match self.cs.history.opp_summoned.get_mut(ev.card_id) {
                    Some(cur) => {
                        cur.count += 1;
                        if cur.creator_card_id.is_none() && ev.creator_card_id.is_some() {
                            cur.creator_card_id = ev.creator_card_id.map(str::to_owned);
                        }
                    }
                    None => {
                        self.cs.history.opp_summoned.insert(
                            ev.card_id.to_owned(),
                            OppSummonedRec {
                                count: 1,
                                transformed_count: 0,
                                creator_card_id: ev.creator_card_id.map(str::to_owned),
                            },
                        );
                    }
                }
            }
        }
    }

    /// 真机开局先发后手的四张库牌，再创建匿名幸运币；皮肤 ID 要到打出时才揭示。
    /// 仅认首回合先手已确定、调度前的第五张无创建者手牌，重连与正常生成不能据此猜牌。
    fn is_opening_coin_deal(&self, ev: &ZoneEv<'_>) -> bool {
        !self.bg.bg_mode
            && self.cs.game.in_game
            && self.cs.game.turn == 1
            && self.cs.my_player_id > 0
            && self.cs.current_player_at_turn == self.cs.my_player_id
            && ev.controller > 0
            && ev.controller != self.cs.my_player_id
            && ev.from == "CREATED"
            && ev.setup_phase
            && !ev.during_mulligan
            && !ev.synthesized_snapshot
            && (ev.card_id.is_empty() || is_the_coin(ev.card_id))
            && ev.creator_card_id.is_none()
            && ev.creator_dbf_id.is_none()
            && matches!(ev.card_type, None | Some("INVALID" | "SPELL"))
            && self.cs.opp_hand.len() == 4
            && self
                .cs
                .opp_hand
                .values()
                .all(|c| c.origin == OppHandOrigin::Start)
    }

    fn generated_coin_at_birth(
        &self,
        ev: &ZoneEv<'_>,
    ) -> Option<(CoinBirth, Option<AyaCoinTransform>)> {
        use crate::card_id::{strip_set_prefix, AYA, TIMELESS_CHEST};

        let block = ev.block_ctx;
        if block.in_game_reset {
            return None;
        }
        let id = strip_set_prefix(block.draw_source_card_id.as_deref()?);
        let source = block.block_source_entity?;
        let (observed, actor) = block.hidden_hand_pool_source?;
        if observed != source
            || ev
                .creator_card_id
                .is_some_and(|raw| strip_set_prefix(raw) != id)
        {
            return None;
        }
        // These effects create only Coins for the matching recipient. A draw
        // or transfer of an existing card never reaches this birth handler.
        let creates_coin = match id {
            "CATA_EVENT_402" | "SW_070" | "SW_434" | "TIME_054" | "TTN_002t20" => true,
            TIMELESS_CHEST | "DAL_771" | "LOOT_144" | "TRL_504" => actor != ev.controller,
            AYA | "AT_031" | "CFM_669" | "DAL_366t3" | "DRG_027" | "GIL_687" | "JAIL_720"
            | "JAIL_851" | "JAIL_851e" | "JAIL_851e1" | "JAM_000t3" | "LOE_012" | "LOOT_534"
            | "TOY_510" | "TTN_002t20e" | "TTN_921" | "TTN_921e" | "VAC_330" | "VAC_460"
            | "WON_340" | "WORK_019" | "WW_001t18" | "WW_006" | "WW_363" | "WW_901" | "YOD_030" => {
                actor == ev.controller
            }
            _ => false,
        };
        if !creates_coin {
            return None;
        }
        let replacement = if id == AYA {
            Some(self.cs.opp_aya_replacement.filter(|coin| {
                coin.source_entity == source && block.block_seq == Some(coin.batch)
            })?)
        } else {
            self.cs.opp_aya_replacement
        };
        let confirmed = match self.cs.displayed_hand_creators.get(&ev.entity_id) {
            Some(observed) if *observed == source => true,
            Some(_) => return None,
            None => false,
        };
        Some((
            CoinBirth {
                source_entity: source,
                source_card_id: id.to_owned(),
                confirmed,
            },
            replacement,
        ))
    }

    fn hand_copy_pool_at_birth(&self, ev: &ZoneEv<'_>) -> Option<super::session::HandCopyPool> {
        let block = ev.block_ctx;
        let (source_entity, controller) = block.hidden_hand_pool_source?;
        if block.in_game_reset
            || self.cs.my_player_id <= 0
            || controller != ev.controller
            || controller == self.cs.my_player_id
            || block.block_source_entity != Some(source_entity)
            || block
                .draw_source_card_id
                .as_deref()
                .map(crate::card_id::strip_set_prefix)
                != Some(crate::card_id::DEJA_VU)
        {
            return None;
        }
        let mut cards = IndexMap::new();
        let mut unknown_count = 0;
        for (&entity, id) in &self.cs.my_hand {
            if id.is_empty() {
                unknown_count += 1;
            } else {
                cards.insert(entity, id.clone());
            }
        }
        if self.cs.counts.hand_known.mine {
            unknown_count += (self.cs.counts.hand.mine - self.cs.my_hand.len() as i64).max(0);
        }
        (!cards.is_empty() || unknown_count > 0).then_some(super::session::HandCopyPool {
            source_entity,
            play_seq: block.related_pool_play_seq,
            cards,
            unknown_count,
        })
    }

    fn remember_played_hand_copy(&mut self, entity: i64) {
        let Some(pool) = self
            .cs
            .opp_hand
            .get(&entity)
            .and_then(|card| self.confirmed_hand_copy_pool(card))
            .filter(|pool| pool.play_seq.is_some())
            .cloned()
        else {
            return;
        };
        let Some(seq) = pool.play_seq else { return };
        let record = self
            .cs
            .history
            .opp_play_pools
            .entry((pool.source_entity, seq))
            .or_insert_with(|| PlayedPoolEvidence::HandCopy {
                pool: pool.clone(),
                revealed: IndexMap::new(),
            });
        if !matches!(record, PlayedPoolEvidence::HandCopy { pool: saved, .. } if saved == &pool) {
            *record = PlayedPoolEvidence::Ambiguous;
        }
    }

    fn remember_played_attack_pool(&mut self, entity: i64) {
        let Some(card) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some(seq) = card.attack_pool_play_seq else {
            return;
        };
        let Some(pick) = self.confirmed_attack_pool_pick(card) else {
            return;
        };
        if let PlayedPoolEvidence::Attacks { source, values, .. } = self
            .cs
            .history
            .opp_play_pools
            .entry((pick.source_entity, seq))
            .or_insert_with(|| PlayedPoolEvidence::Attacks {
                source: pick.creator,
                values: Default::default(),
                revealed: IndexMap::new(),
            })
        {
            if *source == pick.creator {
                if let Some(attack) = pick.attack {
                    values.insert((attack, card.generation_hero.clone()));
                }
            }
        }
    }

    fn note_astrobiologist_reveal(&mut self, entity: i64, face: &str) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some(actor) = hand
            .creator_pool_actor
            .as_ref()
            .filter(|actor| actor.astrobiologist_play.is_some())
        else {
            return;
        };
        let Some(key) = hand.generation_action else {
            return;
        };
        if actor.displayed_source != Some(key.0)
            || hand.forged_in_hand
            || self
                .cs
                .displayed_hand_creators
                .get(&entity)
                .is_some_and(|shown| *shown != key.0)
            || hand.visible_card_id().is_some_and(|id| id != face)
            || !self
                .cards
                .get_by_alias(face)
                .is_some_and(|card| card.card_type.as_deref() == Some("SPELL"))
        {
            return;
        }
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&key)
        {
            revealed.entry(entity).or_insert_with(|| face.to_owned());
        }
    }

    /// A named SHOW_ENTITY can reveal a created card before it leaves the hand.
    fn note_created_hand_reveal(&mut self, entity: i64, face: &str, creator: &str) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some((source, seq)) = hand.generation_action else {
            return;
        };
        if hand.origin != OppHandOrigin::Created
            || hand.private_discover_draw(Some(creator))
            || hand.forged_in_hand
            || hand.visible_card_id().is_some_and(|known| known != face)
            || self
                .cs
                .displayed_hand_creators
                .get(&entity)
                .is_some_and(|shown| *shown != source)
        {
            return;
        }
        let Some(actor) = self.confirmed_creator_pool_actor(hand, creator) else {
            return;
        };
        if actor.side != MatchSide::Opp
            || actor.displayed_source != Some(source)
            || actor.displayed_source_card_id.as_deref() != Some(creator)
            || actor
                .action
                .as_ref()
                .is_none_or(|action| action.seq() != seq)
        {
            return;
        }
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&(source, seq))
        {
            revealed.entry(entity).or_insert_with(|| face.to_owned());
        }
    }

    fn remember_played_creator_pool(&mut self, entity: i64) {
        use crate::card_id::{
            fixed_public_hand_card, PublicHandEffect, BREAKOUT_ARCHITECT, TINKER,
        };

        let Some(card) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some(creator) = card
            .creator_pool_actor
            .as_ref()
            .and_then(|actor| actor.displayed_source_card_id.as_deref())
        else {
            return;
        };
        if creator == crate::card_id::SCION_OF_INSIGHT {
            self.remember_scion_choice(entity, None);
            return;
        }
        let breakout = creator == BREAKOUT_ARCHITECT;
        let fixed = fixed_public_hand_card(creator).is_some();
        let mana_discover = crate::card_id::discovers_at_remaining_mana(creator);
        let required_effect = match creator {
            BREAKOUT_ARCHITECT => Some(PublicHandEffect::BreakoutSpell),
            _ if fixed => Some(PublicHandEffect::Fixed),
            _ => None,
        };
        let observed_filter = self.observed_creator_filter(creator, entity);
        let eligible = if creator == crate::card_id::MUROZOND {
            self.confirmed_public_hand_birth(card)
                .is_some_and(|(_, _, birth)| {
                    matches!(birth.effect, PublicHandEffect::FabledBundle(_))
                })
        } else if creator == TINKER {
            self.confirmed_public_hand_birth(card)
                .is_some_and(|(_, _, birth)| {
                    matches!(birth.effect, PublicHandEffect::Assembly { .. })
                })
        } else if let Some(required) = required_effect {
            self.confirmed_public_hand_birth(card)
                .is_some_and(|(actor, _, birth)| {
                    use super::session::CreatorPoolAction;
                    birth.effect == required
                        && (!fixed
                            || match actor.action.as_ref() {
                                Some(CreatorPoolAction::Location(_)) => {
                                    crate::card_id::strip_set_prefix(creator)
                                        == crate::card_id::SPAWNING_POOL
                                }
                                Some(CreatorPoolAction::Trigger(_)) => {
                                    creator == crate::card_id::SUNDANCER
                                }
                                Some(CreatorPoolAction::Play(_)) => {
                                    crate::card_id::strip_set_prefix(creator)
                                        == crate::card_id::GORGONZORMU
                                        || crate::card_id::fixed_play_hand_card(creator).is_some()
                                }
                                _ => false,
                            })
                })
        } else if mana_discover {
            // Payment determines the candidates. A public result has its own
            // evidence in the source play, the hand entity and its later reveal.
            card.creator_pool_actor.as_ref().is_some_and(|actor| {
                matches!(
                    actor.action,
                    Some(super::session::CreatorPoolAction::Play(_))
                )
            })
        } else if creator == crate::card_id::NIGHTMARE_FUEL {
            true
        } else {
            observed_filter.is_some()
        };
        if !eligible || card.private_discover_draw(Some(creator)) {
            return;
        }
        let actor = if fixed || creator == crate::card_id::MUROZOND {
            self.confirmed_public_hand_birth(card)
                .map(|(actor, _, _)| actor)
        } else {
            self.confirmed_creator_pool_actor(card, creator)
        };
        let Some(actor) = actor.filter(|actor| {
            actor.side == MatchSide::Opp
                && (actor.hero.class.is_some()
                    || fixed
                    || breakout
                    || mana_discover
                    || observed_filter.is_some()
                    || matches!(
                        creator,
                        crate::card_id::NIGHTMARE_FUEL | crate::card_id::MUROZOND
                    ))
        }) else {
            return;
        };
        if card
            .creator_card_id
            .as_deref()
            .is_some_and(|id| id != creator)
        {
            return;
        }
        let (Some(source), Some(action)) = (actor.displayed_source, actor.action.as_ref()) else {
            return;
        };
        let seq = action.seq();
        let actor = actor.clone();
        if let Some(PublicHandEffect::FabledBundle(Some(power))) =
            actor.public_hand_birth.map(|birth| birth.effect)
        {
            self.note_murozond_member(entity, source, power, None);
        }
        if let Some(proxy) = actor.dark_gift_proxy {
            self.cs
                .history
                .opp_dark_gift_births
                .entry(entity)
                .or_insert(super::session::DarkGiftHandBirth { source, seq, proxy });
        }
        self.record_played_creator_pool(actor, breakout);
        if !breakout
            && matches!(
                self.cs.history.opp_play_pools.get(&(source, seq)),
                Some(PlayedPoolEvidence::Creator { .. })
            )
        {
            if let Some(card) = self.cs.opp_hand.get_mut(&entity) {
                card.generation_action.get_or_insert((source, seq));
            }
        }
    }

    pub(super) fn remember_scion_choice(&mut self, entity: i64, revealed_id: Option<&str>) {
        use super::session::CreatorPoolAction;
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let id = crate::card_id::SCION_OF_INSIGHT;
        let Some(actor) = self.confirmed_creator_pool_actor(hand, id) else {
            return;
        };
        let (Some(source), Some(CreatorPoolAction::Play(seq))) =
            (actor.displayed_source, actor.action.as_ref())
        else {
            return;
        };
        if actor.displayed_source_card_id.as_deref() != Some(id)
            || actor.side != MatchSide::Opp
            || self
                .cs
                .displayed_hand_creators
                .get(&entity)
                .is_some_and(|creator| *creator != source)
            || hand.forged_in_hand
            || hand.private_discover_draw(Some(id))
            || revealed_id
                .zip(hand.visible_card_id())
                .is_some_and(|(new, old)| new != old)
        {
            return;
        }
        let key = (source, *seq);
        let choice = (actor.hero.clone(), hand.scion_runes);
        let evidence = self
            .cs
            .history
            .opp_play_pools
            .entry(key)
            .or_insert_with(|| PlayedPoolEvidence::Scion {
                picks: IndexMap::new(),
                revealed: IndexMap::new(),
            });
        if let PlayedPoolEvidence::Scion { picks, revealed } = evidence {
            picks.insert(entity, choice);
            if let Some(id) = revealed_id {
                revealed.entry(entity).or_insert_with(|| id.to_owned());
            }
            if let Some(hand) = self.cs.opp_hand.get_mut(&entity) {
                hand.generation_action = Some(key);
            }
        }
    }

    fn note_murozond_member(
        &mut self,
        entity: i64,
        source: i64,
        power: std::num::NonZeroI64,
        id: Option<&str>,
    ) {
        let member =
            self.cs
                .murozond_members
                .entry(entity)
                .or_insert(super::session::FabledHandMember {
                    source,
                    power,
                    original: None,
                });
        if member.source == source && member.power == power && member.original.is_none() {
            member.original = id.filter(|id| !id.is_empty()).map(str::to_owned);
        }
    }

    fn note_murozond_reveal(&mut self, entity: i64, id: &str, creator: Option<&str>) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        if hand.forged_in_hand
            || hand.visible_card_id().is_some_and(|visible| visible != id)
            || creator.is_some_and(|id| id != crate::card_id::MUROZOND)
        {
            return;
        }
        let Some((actor, _, birth)) = self.confirmed_public_hand_birth(hand) else {
            return;
        };
        let (Some(source), crate::card_id::PublicHandEffect::FabledBundle(Some(power))) =
            (actor.displayed_source, birth.effect)
        else {
            return;
        };
        self.note_murozond_member(entity, source, power, Some(id));
    }

    fn note_fixed_hand_result(&mut self, entity: i64, card_id: &str, creator: Option<&str>) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some((actor, source_id, birth)) = self.confirmed_public_hand_birth(hand) else {
            return;
        };
        if birth.effect != crate::card_id::PublicHandEffect::Fixed
            || crate::card_id::fixed_public_hand_card(source_id) != Some(card_id)
            || creator.is_some_and(|id| id != source_id)
        {
            return;
        }
        let Some((source, action)) = actor.displayed_source.zip(actor.action.as_ref()) else {
            return;
        };
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) = self
            .cs
            .history
            .opp_play_pools
            .get_mut(&(source, action.seq()))
        {
            revealed.entry(entity).or_insert_with(|| card_id.to_owned());
        }
    }

    pub(super) fn record_played_creator_pool(&mut self, actor: CreatorPoolActor, breakout: bool) {
        let (Some(source), Some(action)) = (actor.displayed_source, actor.action.as_ref()) else {
            return;
        };
        let seq = action.seq();
        let record = self
            .cs
            .history
            .opp_play_pools
            .entry((source, seq))
            .or_insert_with(|| {
                if breakout {
                    PlayedPoolEvidence::Breakout {
                        actor: Box::new(actor.clone()),
                        revealed: IndexMap::new(),
                    }
                } else {
                    PlayedPoolEvidence::Creator {
                        actor: Box::new(actor.clone()),
                        revealed: IndexMap::new(),
                    }
                }
            });
        let saved = match record {
            PlayedPoolEvidence::Creator { actor, .. } if !breakout => Some(actor.as_mut()),
            PlayedPoolEvidence::Breakout { actor, .. } if breakout => Some(actor.as_mut()),
            _ => None,
        };
        if let Some(saved) = saved.filter(|saved| {
            saved.hero == actor.hero
                && saved.opponent_class == actor.opponent_class
                && saved.opponent_class_changed == actor.opponent_class_changed
                && saved.discover_mana == actor.discover_mana
                && saved.sands_of_time_rewound == actor.sands_of_time_rewound
                && saved.astrobiologist_play == actor.astrobiologist_play
        }) {
            if saved.deck_candidates != actor.deck_candidates {
                saved.deck_candidates = None;
            }
        } else {
            *record = PlayedPoolEvidence::Ambiguous;
        }
    }

    pub(super) fn direct_collectible_spell_source(&self, source: &str) -> bool {
        use crate::rules::gen_pool::GenPoolSource;
        self.rules.gen_pool_of(source).is_some_and(|filter| {
            (filter.card_type.as_deref() == Some("SPELL")
                || filter
                    .types
                    .as_ref()
                    .is_some_and(|types| types.iter().any(|kind| kind == "SPELL")))
                && matches!(filter.source, None | Some(GenPoolSource::Collectible))
        })
    }

    pub(super) fn direct_pool_actor(
        &self,
        controller: i64,
        source: i64,
        source_id: &str,
        action: Option<super::session::CreatorPoolAction>,
    ) -> CreatorPoolActor {
        let opponent_class = self.current_pool_hero_class(self.cs.my_player_id);
        let opponent_class_changed = self
            .class_of_player(self.cs.my_player_id)
            .is_some_and(|initial| Some(&initial) != opponent_class.as_ref());
        CreatorPoolActor {
            side: MatchSide::Opp,
            hero: self.generation_hero(controller),
            opponent_class,
            opponent_class_changed,
            displayed_source: Some(source),
            displayed_source_card_id: Some(source_id.to_owned()),
            astrobiologist_play: None,
            dark_gift_proxy: None,
            deck_candidates: None,
            confirmed_by_creator: false,
            action,
            discover_mana: None,
            sands_of_time_rewound: None,
            moon_blessing: None,
            public_hand_birth: None,
        }
    }

    fn note_received_play_result(&mut self, ev: &ZoneEv<'_>) {
        let Some(seq) = ev.block_ctx.received_from_opponent_play else {
            return;
        };
        let (Some(source), Some(face), Some(origin)) = (
            ev.block_ctx.creator_entity_id,
            ev.creator_card_id,
            ev.block_ctx.origin.as_deref(),
        ) else {
            return;
        };
        if !matches!(ev.from, "CREATED" | "SETASIDE")
            || ev.from_controller.is_some()
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.card_id.is_empty()
            || face.is_empty()
            || origin.definition != crate::events::OriginDefinition::LiveCreationObserved
            || origin.initial_controller != Some(ev.controller)
            || origin.identity_changed
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
            || origin.forged == Some(true)
            || origin
                .displayed_creator
                .as_ref()
                .is_some_and(|creator| creator.entity_id > 0 && creator.entity_id != source.get())
        {
            return;
        }
        let equipped = ev.to == "PLAY" && self.zone_card_type(ev).as_deref() == Some("WEAPON");
        if ev.to != "HAND" && !equipped {
            return;
        }
        let record = self
            .cs
            .history
            .opp_play_products
            .entry((source.get(), seq))
            .or_insert_with(|| super::session::PlayProducts {
                source: face.to_owned(),
                ..Default::default()
            });
        if record.source == face {
            let products = if equipped {
                &mut record.equipped_for_us
            } else {
                &mut record.given_to_us
            };
            products
                .entry(ev.entity_id)
                .or_insert_with(|| ev.card_id.to_owned());
        }
    }

    /// Generated cards may already have a public identity when they enter the opponent's hand.
    fn note_public_generated_hand_result(&mut self, ev: &ZoneEv<'_>) {
        if ev.to != "HAND"
            || !matches!(ev.from, "CREATED" | "SETASIDE")
            || self.bg.bg_mode
            || self.cs.my_player_id <= 0
            || ev.controller <= 0
            || ev.controller == self.cs.my_player_id
            || ev.from_controller.is_some()
            || ev.setup_phase
            || ev.during_mulligan
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.block_ctx.in_game_reset
        {
            return;
        }
        use super::session::CreatorPoolAction;
        let Some(origin) = ev.block_ctx.origin.as_deref() else {
            return;
        };
        if origin.definition != crate::events::OriginDefinition::LiveCreationObserved
            || origin.initial_controller != Some(ev.controller)
            || origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
        {
            return;
        }
        let (source, source_id, action) = if let Some(proxy) = ev.block_ctx.dark_gift_hand_proxy {
            let (Some(parent), Some(seq)) = (
                &ev.block_ctx.dark_gift_creator,
                ev.block_ctx.related_pool_play_seq,
            ) else {
                return;
            };
            if ev.creator_card_id != Some(crate::card_id::DARK_GIFT_PROXY)
                || origin
                    .creator
                    .as_ref()
                    .is_none_or(|c| c.entity_id != proxy.get())
                || origin
                    .displayed_creator
                    .as_ref()
                    .is_none_or(|c| c.entity_id != parent.entity_id || c.card_id != parent.card_id)
            {
                return;
            }
            (
                parent.entity_id,
                parent.card_id.as_str(),
                CreatorPoolAction::Play(seq),
            )
        } else {
            let action = ev
                .block_ctx
                .direct_created_play_seq
                .map(CreatorPoolAction::Play)
                .or_else(|| {
                    ev.block_ctx
                        .related_pool_trigger_seq
                        .map(CreatorPoolAction::Trigger)
                });
            let (Some(source), Some(id), Some(action)) =
                (ev.block_ctx.creator_entity_id, ev.creator_card_id, action)
            else {
                return;
            };
            if origin
                .creator
                .as_ref()
                .is_none_or(|c| c.entity_id != source.get())
                || origin
                    .displayed_creator
                    .as_ref()
                    .is_some_and(|c| c.entity_id != source.get())
            {
                return;
            }
            (source.get(), id, action)
        };
        if source_id == crate::card_id::MUROZOND {
            let Some(crate::card_id::PublicHandEffect::FabledBundle(Some(power))) =
                ev.block_ctx.public_hand_effect
            else {
                return;
            };
            self.note_murozond_member(ev.entity_id, source, power, Some(ev.card_id));
            if ev.card_id.is_empty() {
                return;
            }
        } else if !self
            .cards
            .get_by_alias(ev.card_id)
            .is_some_and(|card| card.collectible)
            || if crate::card_id::discovers_at_remaining_mana(source_id) {
                ev.block_ctx.mana_discover.is_none()
                    || !matches!(action, CreatorPoolAction::Play(_))
            } else {
                self.observed_creator_filter(source_id, ev.entity_id)
                    .is_none()
            }
        {
            return;
        }
        if crate::card_id::strip_set_prefix(source_id) == crate::card_id::BLOODSCALP_STRATEGIST
            && (!matches!(action, CreatorPoolAction::Play(_))
                || self.weapon_slot(ev.controller).flatten().is_none()
                || self
                    .cards
                    .get_by_alias(ev.card_id)
                    .and_then(|card| card.card_type.as_deref())
                    != Some("SPELL"))
        {
            return;
        }
        let seq = action.seq();
        let mut actor = self.direct_pool_actor(ev.controller, source, source_id, Some(action));
        actor.discover_mana = ev
            .block_ctx
            .mana_discover
            .and_then(|pick| pick.mana_after_payment);
        if source_id == crate::card_id::ASTROBIOLOGIST_EFFECT {
            actor.astrobiologist_play = self
                .cs
                .opp_hand
                .get(&ev.entity_id)
                .and_then(|hand| self.confirmed_creator_pool_actor(hand, source_id))
                .filter(|birth| {
                    birth.displayed_source == Some(source) && birth.action == actor.action
                })
                .and_then(|birth| birth.astrobiologist_play);
        }
        actor.confirmed_by_creator = true;
        self.record_played_creator_pool(actor, false);
        if let Some(PlayedPoolEvidence::Creator { actor, revealed }) =
            self.cs.history.opp_play_pools.get_mut(&(source, seq))
        {
            if actor.displayed_source_card_id.as_deref() == Some(source_id) {
                revealed
                    .entry(ev.entity_id)
                    .or_insert_with(|| ev.card_id.to_owned());
                if let Some(hand) = self.cs.opp_hand.get_mut(&ev.entity_id) {
                    hand.generation_action = Some((source, seq));
                }
            }
        }
    }

    fn reject_public_hand_result_creator(&mut self, entity: i64, creator: i64) {
        if self
            .cs
            .murozond_members
            .get(&entity)
            .is_some_and(|member| creator > 0 && member.source != creator)
        {
            self.cs.murozond_members.swap_remove(&entity);
        }
        let Some(hand) = self.cs.opp_hand.get_mut(&entity) else {
            return;
        };
        if hand
            .trust_fall
            .as_ref()
            .is_some_and(|pick| creator > 0 && pick.source != creator)
        {
            hand.trust_fall = None;
        }
        if hand
            .ivory_discovery
            .as_ref()
            .is_some_and(|pick| creator > 0 && pick.source != creator)
        {
            hand.ivory_discovery = None;
        }
        if hand
            .unchosen_options
            .as_ref()
            .is_some_and(|choice| creator > 0 && choice.source != creator)
        {
            hand.unchosen_options = None;
        }
        if let Some(actor) = hand.creator_pool_actor.as_mut() {
            if actor.displayed_source != Some(creator)
                && actor.public_hand_birth.is_some_and(|birth| {
                    matches!(
                        birth.effect,
                        crate::card_id::PublicHandEffect::Assembly { .. }
                    )
                })
            {
                actor.public_hand_birth = None;
            }
        }
        let Some(key) = hand
            .generation_action
            .filter(|(source, _)| creator > 0 && creator != *source)
        else {
            return;
        };
        if let Some(PlayedPoolEvidence::Scion { picks, revealed }) =
            self.cs.history.opp_play_pools.get_mut(&key)
        {
            picks.shift_remove(&entity);
            revealed.shift_remove(&entity);
            hand.scion_runes = 0;
            hand.generation_action = None;
            return;
        }
        if hand.visible_card_id().is_some() {
            if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
                self.cs.history.opp_play_pools.get_mut(&key)
            {
                if revealed.shift_remove(&entity).is_some() {
                    hand.generation_action = None;
                }
            }
        }
    }

    /// An actual cast enters PLAY. The unused candidates from the same effect stay in SETASIDE.
    fn note_direct_spell_result(&mut self, ev: &ZoneEv<'_>) {
        if ev.to != "PLAY"
            || !matches!(ev.from, "CREATED" | "SETASIDE")
            || ev.controller <= 0
            || self.cs.my_player_id <= 0
            || ev.controller == self.cs.my_player_id
            || ev.from_controller.is_some()
            || ev.identity_changed
            || ev.setup_phase
            || ev.synthesized_snapshot
            || ev.block_ctx.in_game_reset
        {
            return;
        }
        let (Some(source), Some(source_id), Some(seq), Some(origin)) = (
            ev.block_ctx.creator_entity_id,
            ev.creator_card_id,
            ev.block_ctx.direct_created_play_seq,
            ev.block_ctx.origin.as_deref(),
        ) else {
            return;
        };
        if origin.definition != crate::events::OriginDefinition::LiveCreationObserved
            || origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
            || origin
                .creator
                .iter()
                .chain(origin.displayed_creator.iter())
                .any(|creator| {
                    creator.entity_id > 0
                        && (creator.entity_id != source.get()
                            || (!creator.card_id.is_empty() && creator.card_id != source_id))
                })
            || !self.direct_collectible_spell_source(source_id)
            || !self
                .cards
                .get_by_alias(ev.card_id)
                .is_some_and(|card| card.collectible && card.card_type.as_deref() == Some("SPELL"))
        {
            return;
        }
        let mut actor = self.direct_pool_actor(
            ev.controller,
            source.get(),
            source_id,
            Some(super::session::CreatorPoolAction::Play(seq)),
        );
        actor.confirmed_by_creator = true;
        self.record_played_creator_pool(actor, false);
        if let Some(PlayedPoolEvidence::Creator { actor, revealed }) =
            self.cs.history.opp_play_pools.get_mut(&(source.get(), seq))
        {
            if actor.displayed_source_card_id.as_deref() == Some(source_id) {
                revealed
                    .entry(ev.entity_id)
                    .or_insert_with(|| ev.card_id.to_owned());
            }
        }
    }

    pub(super) fn is_spell_card(&self, id: &str) -> bool {
        self.cards
            .get_by_alias(id)
            .is_some_and(|card| card.card_type.as_deref() == Some("SPELL"))
    }

    fn note_deck_cast_result(&mut self, ev: &ZoneEv<'_>) {
        let (Some(action), Some(source), Some(card_id)) = (
            ev.block_ctx.deck_cast_action,
            ev.block_ctx.block_source_entity,
            ev.block_ctx.draw_source_card_id.as_deref(),
        ) else {
            return;
        };
        if self.cs.my_player_id <= 0
            || ev.controller <= 0
            || ev.controller == self.cs.my_player_id
            || ev.setup_phase
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.from_controller.is_some()
            || ev.block_ctx.in_game_reset
        {
            return;
        }
        let hidden = ev.card_id.is_empty();
        let secret_only = crate::card_id::casts_secret_from_deck(card_id);
        if (hidden && (ev.to != "SECRET" || (!secret_only && !ev.block_ctx.entering_secret)))
            || (!hidden
                && (!self.is_spell_card(ev.card_id)
                    || (secret_only && !self.is_secret_card(Some(ev.card_id)))))
        {
            return;
        }
        let seq = action.seq();
        let evidence = self
            .cs
            .history
            .opp_play_pools
            .entry((source, seq))
            .or_insert_with(|| PlayedPoolEvidence::DeckCast {
                source: card_id.to_owned(),
                action,
                revealed: IndexMap::new(),
            });
        let PlayedPoolEvidence::DeckCast {
            source: recorded,
            action: recorded_action,
            revealed,
        } = evidence
        else {
            return;
        };
        if recorded != card_id || *recorded_action != action {
            return;
        }
        if !hidden {
            revealed
                .entry(ev.entity_id)
                .or_insert_with(|| ev.card_id.to_owned());
        } else {
            let mut saved =
                super::session::SecretHandOrigin::new(card_id, source, ev.controller, Some(seq));
            saved.deck_cast = true;
            self.cs.secret_hand_origins.insert(ev.entity_id, saved);
        }
    }

    /// A publicly named discard identifies the generated card without counting it as played.
    fn note_discarded_pool_result(&mut self, ev: &ZoneEv<'_>) {
        use super::session::CreatorPoolAction;
        if ev.synthesized_snapshot
            || ev.block_ctx.in_game_reset
            || ev.identity_changed
            || ev.card_id.is_empty()
        {
            return;
        }
        let Some(hand) = self.cs.opp_hand.get(&ev.entity_id) else {
            return;
        };
        let Some((source, seq)) = hand.generation_action else {
            return;
        };
        let Some(origin) = ev.block_ctx.origin.as_deref() else {
            return;
        };
        let Some(creator) = hand
            .creator_pool_actor
            .as_ref()
            .and_then(|a| a.displayed_source_card_id.as_deref())
        else {
            return;
        };
        let Some(actor) = self.confirmed_creator_pool_actor(hand, creator) else {
            return;
        };
        if actor.side != MatchSide::Opp
            || actor.displayed_source != Some(source)
            || !matches!(actor.action.as_ref(), Some(action) if action.seq() == seq && match action {
                CreatorPoolAction::Location(activation) => activation.is_confirmed(),
                CreatorPoolAction::Play(_) | CreatorPoolAction::Trigger(_) | CreatorPoolAction::SecretTrigger { .. } => true,
            })
            || hand.origin != OppHandOrigin::Created
            || hand.private_discover_draw(Some(creator))
            || hand.forged_in_hand
            || hand.visible_card_id().is_some_and(|id| id != ev.card_id)
            || ev.creator_card_id.is_some_and(|id| id != creator)
            || self
                .cs
                .displayed_hand_creators
                .get(&ev.entity_id)
                .is_some_and(|id| *id != source)
            || origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|id| id > 0)
            || origin.transform_count.unwrap_or(0) > 0
            || (!crate::card_id::discovers_at_remaining_mana(creator)
                && self
                    .observed_creator_filter(creator, ev.entity_id)
                    .is_none())
        {
            return;
        }
        let mut reported = origin
            .creator
            .iter()
            .chain(&origin.displayed_creator)
            .filter(|r| r.entity_id > 0);
        if !reported
            .clone()
            .any(|r| r.entity_id == source && r.card_id == creator)
            || reported
                .any(|r| r.entity_id != source || (!r.card_id.is_empty() && r.card_id != creator))
        {
            return;
        }
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&(source, seq))
        {
            revealed
                .entry(ev.entity_id)
                .or_insert_with(|| ev.card_id.to_owned());
        }
    }

    fn note_pillar_hand_face(&mut self, entity: i64, face: &str, creator: Option<&str>) {
        if face.is_empty() || creator.is_some_and(|id| id != "DEEP_999t3") {
            return;
        }
        let Some(choice) = self
            .cs
            .opp_hand
            .get(&entity)
            .and_then(|hand| hand.unchosen_options.as_deref())
        else {
            return;
        };
        let Some(peer) = choice.paired_entity else {
            return;
        };
        let source = choice.source;
        if self
            .cs
            .displayed_hand_creators
            .get(&entity)
            .is_some_and(|id| *id != source)
        {
            return;
        }
        let Some(other) = self
            .cs
            .opp_hand
            .get_mut(&peer)
            .and_then(|slot| slot.unchosen_options.as_deref_mut())
        else {
            return;
        };
        if other.paired_entity == Some(entity) && other.source == source && other.others.len() == 2
        {
            if let Some(index) = other.others.iter().position(|id| id == face) {
                other.others.remove(index);
            }
        }
    }

    /// Preserve the generated identity when the played form identifies it.
    fn note_generated_card_play(&mut self, ev: &ZoneEv<'_>) {
        if ev.synthesized_snapshot || ev.block_ctx.in_game_reset {
            return;
        }
        let Some(origin) = ev.block_ctx.origin.as_deref() else {
            return;
        };
        if self.note_attack_pool_result(ev, origin) {
            return;
        }
        if origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
        {
            self.note_transformed_generation_result(ev, origin);
            return;
        }
        if ev.from == "HAND"
            && ev.from_controller.is_none()
            && !ev.identity_changed
            && ev.controller > 0
            && ev.controller != self.cs.my_player_id
        {
            self.note_pillar_hand_face(ev.entity_id, ev.card_id, ev.creator_card_id);
        }
        let hand = self.cs.opp_hand.get(&ev.entity_id);
        if hand.is_some_and(|hand| {
            hand.forged_in_hand
                || hand
                    .visible_card_id()
                    .is_some_and(|known| known != ev.card_id)
        }) {
            return;
        }
        if let Some(birth) = self
            .cs
            .history
            .opp_dark_gift_births
            .swap_remove(&ev.entity_id)
        {
            if !birth.matches_origin(origin) {
                return;
            }
            if let Some(PlayedPoolEvidence::Creator { actor, revealed }) = self
                .cs
                .history
                .opp_play_pools
                .get_mut(&(birth.source, birth.seq))
            {
                if ev.creator_card_id.is_none_or(|id| {
                    actor.displayed_source_card_id.as_deref() == Some(id)
                        || (id == crate::card_id::DARK_GIFT_PROXY
                            && origin
                                .creator
                                .as_ref()
                                .is_some_and(|creator| birth.matches_proxy(creator)))
                }) {
                    revealed
                        .entry(ev.entity_id)
                        .or_insert_with(|| ev.card_id.to_owned());
                }
            }
            return;
        }
        let Some(hand) = hand else { return };
        if let Some(pool) = self.confirmed_hand_copy_origin(hand) {
            if let Some(seq) = pool.play_seq.filter(|_| {
                ev.from_controller.is_none()
                    && ev
                        .creator_card_id
                        .is_none_or(|id| strip_set_prefix(id) == crate::card_id::DEJA_VU)
                    && origin
                        .creator
                        .iter()
                        .chain(origin.displayed_creator.iter())
                        .all(|creator| {
                            creator.entity_id <= 0 || creator.entity_id == pool.source_entity
                        })
            }) {
                self.note_hand_copy_result(pool.source_entity, seq, ev.entity_id, ev.card_id);
            }
            return;
        }
        let Some(creator) = hand
            .creator_pool_actor
            .as_ref()
            .and_then(|actor| actor.displayed_source_card_id.as_deref())
        else {
            return;
        };
        let Some(actor) = self.confirmed_creator_pool_actor(hand, creator) else {
            return;
        };
        let (Some(source), Some(action)) = (actor.displayed_source, actor.action.as_ref()) else {
            return;
        };
        let seq = action.seq();
        if hand.private_discover_draw(Some(creator))
            || ev.creator_card_id.is_some_and(|id| id != creator)
            || origin
                .creator
                .iter()
                .chain(origin.displayed_creator.iter())
                .any(|reported| reported.entity_id > 0 && reported.entity_id != source)
        {
            return;
        }
        if creator == crate::card_id::SCION_OF_INSIGHT && ev.from_controller.is_none() {
            self.remember_scion_choice(ev.entity_id, Some(ev.card_id));
            return;
        }
        let effect = actor.public_hand_birth.map(|birth| birth.effect);
        if creator == crate::card_id::MUROZOND && ev.from_controller.is_none() {
            self.note_murozond_reveal(ev.entity_id, ev.card_id, ev.creator_card_id);
        }
        let revealed = match self.cs.history.opp_play_pools.get_mut(&(source, seq)) {
            Some(PlayedPoolEvidence::Creator { revealed, .. }) => Some(revealed),
            Some(PlayedPoolEvidence::Amalgam { revealed, .. })
                if effect == Some(crate::card_id::PublicHandEffect::AmalgamTribe) =>
            {
                Some(revealed)
            }
            _ => None,
        };
        if let Some(revealed) = revealed {
            revealed
                .entry(ev.entity_id)
                .or_insert_with(|| ev.card_id.to_owned());
        }
    }

    pub(super) fn note_hand_copy_result(
        &mut self,
        source: i64,
        seq: std::num::NonZeroI64,
        entity: i64,
        id: &str,
    ) {
        if let Some(PlayedPoolEvidence::HandCopy { pool, revealed }) =
            self.cs.history.opp_play_pools.get_mut(&(source, seq))
        {
            if pool.unknown_count > 0
                || pool
                    .cards
                    .values()
                    .any(|candidate| strip_set_prefix(candidate) == strip_set_prefix(id))
            {
                revealed.entry(entity).or_insert_with(|| id.to_owned());
            }
        }
    }

    /// Handle a played product of an attack-based pool, with the original identity if proven.
    fn note_attack_pool_result(
        &mut self,
        ev: &ZoneEv<'_>,
        origin: &crate::events::EntityOriginObservation,
    ) -> bool {
        let Some(hand) = self.cs.opp_hand.get(&ev.entity_id) else {
            return false;
        };
        let Some((seq, pick)) = hand
            .attack_pool_play_seq
            .zip(self.confirmed_attack_pool_pick(hand))
        else {
            return false;
        };
        if ev.from_controller.is_some()
            || hand.forged_in_hand
            || origin.forged == Some(true)
            || hand
                .visible_card_id()
                .is_some_and(|known| known != ev.card_id)
            || ev
                .creator_card_id
                .is_some_and(|id| strip_set_prefix(id) != pick.creator)
            || origin
                .creator
                .iter()
                .chain(origin.displayed_creator.iter())
                .any(|creator| {
                    creator.entity_id > 0
                        && (creator.entity_id != pick.source_entity
                            || (!creator.card_id.is_empty()
                                && strip_set_prefix(&creator.card_id) != pick.creator))
                })
        {
            return true;
        }
        let result =
            if origin.identity_changed || origin.transformed_from_card.is_some_and(|dbf| dbf > 0) {
                // Titanographer Osk changes into its Titan-specific form in hand.
                // The public original dbfId and the revealed form must both identify Osk.
                if !ev.card_id.starts_with("TLC_452t")
                    || origin
                        .transformed_from_card
                        .and_then(|dbf| self.card_id_of_dbf(dbf))
                        .as_deref()
                        != Some("TLC_452")
                {
                    return true;
                }
                "TLC_452"
            } else {
                ev.card_id
            };
        if let Some(PlayedPoolEvidence::Attacks {
            source, revealed, ..
        }) = self
            .cs
            .history
            .opp_play_pools
            .get_mut(&(pick.source_entity, seq))
        {
            if *source == pick.creator {
                revealed
                    .entry(ev.entity_id)
                    .or_insert_with(|| result.to_owned());
            }
        }
        true
    }

    fn note_transformed_generation_result(
        &mut self,
        ev: &ZoneEv<'_>,
        origin: &crate::events::EntityOriginObservation,
    ) {
        if ev.from_controller.is_some() {
            return;
        }
        let Some(key) = self
            .cs
            .opp_hand
            .get(&ev.entity_id)
            .and_then(|hand| hand.generation_action)
        else {
            return;
        };
        let Some(original) = origin
            .transformed_from_card
            .filter(|dbf| *dbf > 0)
            .and_then(|dbf| self.card_id_of_dbf(dbf))
        else {
            return;
        };
        let Some(record @ PlayedPoolEvidence::Creator { actor, .. }) =
            self.cs.history.opp_play_pools.get(&key)
        else {
            return;
        };
        let Some(source_id) = actor.displayed_source_card_id.as_deref() else {
            return;
        };

        // A single confirmed Forge has a known original-to-result pair. Miraleth's
        // own shifting effect keeps its original dbfId across in-hand copies.
        let proven = if origin.forged == Some(true) {
            origin.transform_count == Some(1)
                && crate::card_id::forged_variant(&original) == Some(ev.card_id)
                && origin
                    .creator
                    .iter()
                    .chain(origin.displayed_creator.iter())
                    .all(|creator| {
                        creator.entity_id == 0
                            || creator.entity_id == key.0
                            || actor.matches_dark_gift_proxy(creator.entity_id, &creator.card_id)
                    })
        } else {
            original == "DINO_407"
                && origin.shifting == Some(true)
                && origin.transform_count.is_some_and(|count| count > 0)
                && self
                    .cards
                    .get_by_alias(ev.card_id)
                    .is_some_and(|card| card.card_type.as_deref() == Some("MINION"))
        };
        if !proven
            || self
                .played_pool_related(source_id, record)
                .is_some_and(|pool| {
                    !pool
                        .cards
                        .iter()
                        .chain(pool.branches.iter().flatten().flat_map(|b| &b.cards))
                        .any(|card| {
                            crate::card_id::strip_set_prefix(&card.card_id)
                                == crate::card_id::strip_set_prefix(&original)
                        })
                })
        {
            return;
        }
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&key)
        {
            revealed.entry(ev.entity_id).or_insert(original);
        }
    }

    fn note_breakout_spell_reveal(&mut self, entity: i64, id: &str, creator_entity: Option<i64>) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some((actor, _, birth)) = self.confirmed_public_hand_birth(hand) else {
            return;
        };
        if birth.effect != crate::card_id::PublicHandEffect::BreakoutSpell
            || !self
                .cards
                .get_by_alias(id)
                .is_some_and(|card| card.card_type.as_deref() == Some("SPELL") && card.cost >= 5)
        {
            return;
        }
        let (Some(source), Some(super::session::CreatorPoolAction::Play(seq))) =
            (actor.displayed_source, actor.action.as_ref())
        else {
            return;
        };
        if creator_entity.is_some_and(|creator| creator != source) {
            return;
        }
        if let Some(PlayedPoolEvidence::Breakout { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&(source, *seq))
        {
            revealed.entry(entity).or_insert_with(|| id.to_owned());
        }
    }

    /// Reuse the original generation context when the same unchanged card is drawn back.
    fn dark_gift_redraw(&self, ev: &ZoneEv<'_>, from_mine: bool) -> Option<CreatorPoolActor> {
        if ev.from != "DECK"
            || from_mine
            || !ev.card_id.is_empty()
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.block_ctx.in_game_reset
        {
            return None;
        }
        let origin = ev.block_ctx.origin.as_deref()?;
        let birth = self.cs.history.opp_dark_gift_births.get(&ev.entity_id)?;
        if origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
            || !birth.matches_origin(origin)
        {
            return None;
        }
        let PlayedPoolEvidence::Creator { actor, .. } = self
            .cs
            .history
            .opp_play_pools
            .get(&(birth.source, birth.seq))?
        else {
            return None;
        };
        let mut actor = actor.as_ref().clone();
        actor.confirmed_by_creator = origin.creator.as_ref().is_some_and(|creator| {
            creator.entity_id == birth.source || birth.matches_proxy(creator)
        });
        (actor.confirmed_by_creator
            || self.cs.displayed_hand_creators.get(&ev.entity_id) == Some(&birth.source))
        .then_some(actor)
    }

    /// 对手手牌逐张追踪（入手）。
    fn track_opp_hand_enter(&mut self, ev: &ZoneEv<'_>, from_mine: bool) {
        if ev.to == "HAND" {
            if let Some(replayed) = self
                .cs
                .reconnect_opp_hand_replay
                .shift_remove(&ev.entity_id)
            {
                let mut rec = replayed;
                rec.generation_action = None;
                rec.ascent = None;
                rec.aya_coin = None;
                rec.coin_birth = None;
                rec.runic_discovery = None;
                rec.shatter = None;
                rec.health_payment_override = None;
                rec.recovered_card_id = None;
                rec.confirmed_choice = None;
                rec.icebelt_draw = None;
                rec.identified_by_bwonsamdi_boon = false;
                rec.unchosen_options = None;
                rec.ivory_discovery = None;
                rec.trust_fall = None;
                rec.arcanomicon_leyline = None;
                if let Some(actor) = rec.creator_pool_actor.as_mut() {
                    actor.discover_mana = None;
                    if actor
                        .displayed_source_card_id
                        .as_deref()
                        .is_some_and(crate::card_id::discovers_at_remaining_mana)
                    {
                        actor.action = None;
                    }
                    if actor.public_hand_birth.is_some_and(|birth| {
                        birth.effect == crate::card_id::PublicHandEffect::BreakoutSpell
                    }) {
                        actor.public_hand_birth = None;
                    }
                    if let Some(birth) = actor.public_hand_birth.as_mut() {
                        birth.health_payment_turn = None;
                        birth.pending_assembly_option = None;
                    }
                }
                if !ev.card_id.is_empty() {
                    rec.card_id = Some(ev.card_id.to_owned());
                }
                if rec.creator_card_id.is_none() && ev.creator_card_id.is_some() {
                    rec.creator_card_id = ev.creator_card_id.map(str::to_owned);
                }
                self.cs.opp_hand.insert(ev.entity_id, rec);
            } else {
                // 曾离开过对手牌库的非生成实体是原卡组牌：弹回手（PLAY→HAND）等回手不是「生成」，
                // 否则重打会误计 opp_not_in_deck_played
                let original_deck_card = self.original_deck_entity(ev.entity_id, false);
                let origin = if ev.from == "CREATED" {
                    OppHandOrigin::Created
                } else if ev.during_mulligan || ev.setup_phase {
                    OppHandOrigin::Start
                } else if (ev.from == "DECK" && !from_mine) || original_deck_card {
                    OppHandOrigin::Drawn
                } else {
                    OppHandOrigin::Created
                };
                let opening_coin = self.is_opening_coin_deal(ev);
                // 发牌来源单独记录；匿名币仅用经典卡图占位，随后揭示以真实皮肤覆盖。
                let card_id = if opening_coin && ev.card_id.is_empty() {
                    Some("GAME_005".to_owned())
                } else {
                    (!ev.card_id.is_empty()).then(|| ev.card_id.to_owned())
                };
                let created_in_hand =
                    !ev.synthesized_snapshot && matches!(ev.from, "SETASIDE" | "CREATED");
                let excavated_treasure = ev
                    .block_ctx
                    .excavate_hand_birth
                    .filter(|(_, owner, _)| {
                        created_in_hand
                            && !ev.setup_phase
                            && !ev.identity_changed
                            && card_id.is_none()
                            && *owner == ev.controller
                    })
                    .and_then(|(actor, owner, tier)| {
                        let obtained = if tier == 0 {
                            self.highest_reachable_excavate_tier(owner)?
                        } else {
                            tier
                        };
                        let cards = self.excavate_rewards(owner, obtained);
                        (!cards.is_empty()).then_some((actor, cards))
                    });
                let hand_copy_pool = (created_in_hand && !ev.setup_phase && card_id.is_none())
                    .then(|| self.hand_copy_pool_at_birth(ev))
                    .flatten();
                let runic_discovery = (created_in_hand && !ev.setup_phase && card_id.is_none())
                    .then(|| self.runic_discovery_at_birth(ev))
                    .flatten();
                let (coin_birth, aya_coin) =
                    (created_in_hand && !ev.setup_phase && card_id.is_none())
                        .then(|| self.generated_coin_at_birth(ev))
                        .flatten()
                        .map_or((None, None), |(birth, replacement)| {
                            (Some(birth), replacement)
                        });
                let dark_gift_creator = ev.block_ctx.dark_gift_creator.as_ref().filter(|source| {
                    !ev.synthesized_snapshot
                        && !ev.block_ctx.in_game_reset
                        && !ev.identity_changed
                        && (source.card_id == "EDR_882"
                            || (created_in_hand
                                && self
                                    .shared_creator_filter(&source.card_id, ev.entity_id)
                                    .is_some()))
                });
                let dark_gift_proxy = dark_gift_creator
                    .and(ev.block_ctx.dark_gift_hand_proxy)
                    .map(|entity| entity.get());
                let creator_pool_actor = (created_in_hand
                    && !ev.setup_phase
                    && (card_id.is_none() || ev.block_ctx.astrobiologist_parent.is_some()))
                .then(|| {
                    let (displayed_source, controller) = if let Some(source) = dark_gift_creator {
                        (dark_gift_proxy.map(|_| source.entity_id), source.controller)
                    } else if ev.creator_card_id.is_some() && ev.block_ctx.creator_controller > 0 {
                        let source = ev
                            .block_ctx
                            .hidden_hand_pool_source
                            .map(|(source, _)| source)
                            .filter(|source| {
                                Some(*source) == ev.block_ctx.creator_entity_id.map(|id| id.get())
                                    && ev.block_ctx.hidden_hand_pool_source_card_id.as_deref()
                                        == ev.creator_card_id
                            });
                        (source, ev.block_ctx.creator_controller)
                    } else {
                        let (source, controller) = ev.block_ctx.hidden_hand_pool_source?;
                        (Some(source), controller)
                    };
                    let side = if controller == self.cs.my_player_id && controller > 0 {
                        MatchSide::Me
                    } else if controller == ev.controller && controller > 0 {
                        MatchSide::Opp
                    } else {
                        return None;
                    };
                    let opposing_controller = if side == MatchSide::Me {
                        ev.controller
                    } else {
                        self.cs.my_player_id
                    };
                    let opponent_class = self.current_pool_hero_class(opposing_controller);
                    let opponent_class_changed = self
                        .class_of_player(opposing_controller)
                        .is_some_and(|initial| Some(&initial) != opponent_class.as_ref());
                    use super::session::CreatorPoolAction;
                    let action = displayed_source
                        .filter(|_| {
                            !ev.synthesized_snapshot
                                && !ev.identity_changed
                                && !ev.block_ctx.in_game_reset
                        })
                        .and_then(|_| {
                            let block = ev.block_ctx;
                            block
                                .location_activation
                                .clone()
                                .map(CreatorPoolAction::Location)
                                .or_else(|| {
                                    block.related_pool_play_seq.map(CreatorPoolAction::Play)
                                })
                                .or_else(|| {
                                    block
                                        .related_pool_trigger_seq
                                        .map(CreatorPoolAction::Trigger)
                                })
                        });
                    let displayed_source_card_id = displayed_source
                        .and_then(|_| ev.block_ctx.hidden_hand_pool_source_card_id.clone());
                    if displayed_source_card_id
                        .as_deref()
                        .is_some_and(crate::card_id::discovers_at_remaining_mana)
                        && ev.block_ctx.mana_discover.is_none()
                    {
                        return None;
                    }
                    if displayed_source_card_id
                        .as_deref()
                        .or(ev.creator_card_id)
                        .map(crate::card_id::strip_set_prefix)
                        == Some(crate::card_id::BLOODSCALP_STRATEGIST)
                        && (!matches!(action, Some(CreatorPoolAction::Play(_)))
                            || self.weapon_slot(controller).flatten().is_none())
                    {
                        return None;
                    }
                    let deck_candidates = (action.is_some()
                        && displayed_source_card_id.as_deref()
                            == Some(crate::card_id::NIGHTMARE_FUEL))
                    .then(|| self.nightmare_fuel_deck_candidates(side))
                    .flatten();
                    Some(CreatorPoolActor {
                        side,
                        hero: self.generation_hero(controller),
                        opponent_class,
                        opponent_class_changed,
                        displayed_source,
                        displayed_source_card_id,
                        astrobiologist_play: ev.block_ctx.astrobiologist_parent.and_then(
                            |parent| {
                                let play =
                                    self.cs.astrobiologist_effects.get(&displayed_source?)?;
                                (parent == play.0
                                    && matches!(action, Some(CreatorPoolAction::Trigger(_))))
                                .then_some(*play)
                            },
                        ),
                        dark_gift_proxy,
                        deck_candidates,
                        confirmed_by_creator: dark_gift_proxy.is_none()
                            && ev.creator_card_id.is_some()
                            && ev.block_ctx.creator_controller > 0,
                        sands_of_time_rewound: action
                            .as_ref()
                            .and(ev.block_ctx.sands_of_time_rewound),
                        action,
                        discover_mana: if ev.synthesized_snapshot || ev.identity_changed {
                            None
                        } else {
                            displayed_source
                                .and(ev.block_ctx.mana_discover)
                                .and_then(|pick| pick.mana_after_payment)
                        },
                        moon_blessing: ev.block_ctx.moon_blessing.map(|pick| {
                            super::session::MoonBlessingBirth {
                                source_entity: pick.source_entity,
                                remaining_mana: pick.remaining_mana,
                                imbue: self.cs.imbue.get(&controller).copied(),
                            }
                        }),
                        public_hand_birth: displayed_source
                            .filter(|source| {
                                ev.block_ctx.block_source_entity == Some(*source)
                                    && !ev.block_ctx.in_game_reset
                                    && !ev.identity_changed
                            })
                            .and_then(|source| {
                                let id = ev.block_ctx.draw_source_card_id.as_deref()?;
                                let gallywix = ev.block_ctx.gallywix_result.as_deref();
                                let mut target_dbf = gallywix
                                    .map(|birth| birth.card_id.as_str())
                                    .or(ev.block_ctx.amalgam_target.as_deref())
                                    .and_then(|target| self.cards.get_by_alias(target))
                                    .map(|target| target.dbf_id);
                                let effect = if matches!(
                                    ev.block_ctx.public_hand_effect,
                                    Some(crate::card_id::PublicHandEffect::Assembly { .. })
                                ) {
                                    self.rules.assemble()?.rule(id)?;
                                    let selected_half =
                                        ev.block_ctx.assembly_donor.as_deref().and_then(|donor| {
                                            target_dbf = Some(self.assembly_donor_dbf(donor)?);
                                            Some(donor.half)
                                        });
                                    crate::card_id::PublicHandEffect::Assembly { selected_half }
                                } else if let Some(birth) = gallywix.filter(|_| {
                                    target_dbf.is_some()
                                        && crate::card_id::strip_set_prefix(id)
                                            == crate::card_id::GALLYWIX
                                }) {
                                    crate::card_id::PublicHandEffect::Gallywix {
                                        copied_from: birth.copied_from,
                                    }
                                } else if target_dbf.is_some()
                                    && crate::card_id::strip_set_prefix(id)
                                        == crate::card_id::AMALGAM_OF_THE_DEEP
                                {
                                    crate::card_id::PublicHandEffect::AmalgamTribe
                                } else {
                                    ev.block_ctx
                                        .public_hand_effect
                                        .or_else(|| crate::card_id::public_hand_effect(id))?
                                };
                                let generation_cost = match effect {
                                    crate::card_id::PublicHandEffect::JadeGuardians {
                                        unpublished_payments,
                                    } => {
                                        let paid = self
                                            .cs
                                            .history
                                            .two_mana
                                            .opp
                                            .saturating_add(i64::from(unpublished_payments));
                                        (!self.cs.play_timeline.has_gap() || paid >= 8)
                                            .then(|| 8 - paid.clamp(0, 8))
                                    }
                                    crate::card_id::PublicHandEffect::MerithraDiscount => Some(1),
                                    _ => None,
                                };
                                Some(super::session::PublicHandBirth {
                                    pending_assembly_option: ev.block_ctx.assembly_option.filter(
                                        |_| {
                                            matches!(
                                                effect,
                                                crate::card_id::PublicHandEffect::Assembly {
                                                    selected_half: None
                                                }
                                            )
                                        },
                                    ),
                                    effect,
                                    generation_cost,
                                    target_dbf,
                                    script_value: self.cs.script_data_num1.get(&source).copied(),
                                    health_payment_turn: (effect
                                        == crate::card_id::PublicHandEffect::OnyxiaMinion
                                        && self.cs.game.turn > 0)
                                        .then_some(self.cs.game.turn),
                                })
                            }),
                    })
                })
                .flatten()
                .or_else(|| self.dark_gift_redraw(ev, from_mine))
                .or_else(|| self.generated_deck_origin(ev));
                let frozen_creator = creator_pool_actor
                    .as_ref()
                    .and_then(|actor| actor.displayed_source_card_id.as_deref())
                    .filter(|_| origin == OppHandOrigin::Drawn)
                    .map(str::to_owned);
                let mut pending_discount_source = None;
                let recovery = ev.hand_recovery();
                let creation_cost_delta = matches!(recovery, Some(HandRecovery::Godfrey { .. }))
                    .then_some(-1)
                    .or_else(|| {
                        created_in_hand
                            .then(|| {
                                let creator = ev
                                    .creator_card_id
                                    .or_else(|| self.public_hand_creator(ev.entity_id));
                                let (creator, pending_source) = match creator {
                                    Some(creator) => (creator, None),
                                    None => (
                                        ev.block_ctx.draw_source_card_id.as_deref()?,
                                        Some(ev.block_ctx.block_source_entity?),
                                    ),
                                };
                                let discount = match crate::card_id::strip_set_prefix(creator) {
                                    "JAIL_875" => self
                                        .cs
                                        .hero_atk
                                        .get(&ev.controller)
                                        .copied()
                                        .filter(|attack| *attack > 0)?,
                                    source => {
                                        crate::card_id::permanent_generation_discount(source)?
                                    }
                                };
                                pending_discount_source = pending_source;
                                Some(-discount)
                            })
                            .flatten()
                    });
                let attack_pool_pick = (created_in_hand && !ev.block_ctx.in_game_reset)
                    .then(|| {
                        ev.block_ctx.attack_pool_pick.or_else(|| {
                            self.cs
                                .displayed_hand_creators
                                .get(&ev.entity_id)
                                .and_then(|source| self.attack_pool_pick(*source, ev.controller))
                        })
                    })
                    .flatten();
                let attack_pool_play_seq = attack_pool_pick
                    .filter(|pick| Some(*pick) == ev.block_ctx.attack_pool_pick)
                    .and(ev.block_ctx.related_pool_play_seq);
                let informant_class = created_in_hand
                    .then(|| {
                        let source = self.cs.displayed_hand_creators.get(&ev.entity_id)?;
                        self.displayed_informant_class(ev.entity_id, *source)
                    })
                    .flatten();
                self.cs.opp_hand.insert(
                    ev.entity_id,
                    OppHandRec {
                        entity_id: ev.entity_id,
                        alarashi_transform: None,
                        cost_transform: None,
                        transform_hero: None,
                        mirror_form: None,
                        attack_pool_pick,
                        unchosen_options: None,
                        ivory_discovery: None,
                        trust_fall: None,
                        ascent: None,
                        generation_hero: if created_in_hand {
                            self.generation_hero(ev.controller)
                        } else {
                            Default::default()
                        },
                        attack_pool_play_seq,
                        scion_runes: 0,
                        creation_cost_delta,
                        pending_discount_source,
                        forged_in_hand: false,
                        health_payment_override: None,
                        recovered_card_id: match recovery {
                            Some(HandRecovery::Godfrey { mirrored_id }) => mirrored_id.clone(),
                            _ => None,
                        },
                        confirmed_choice: None,
                        icebelt_draw: None,
                        identified_by_bwonsamdi_boon: false,
                        arcanomicon_leyline: None,
                        informant_class,
                        creator_pool_actor,
                        generation_action: None,
                        hand_copy_pool,
                        excavated_treasure,
                        runic_discovery,
                        shatter: (created_in_hand && !ev.block_ctx.in_game_reset)
                            .then(|| ev.block_ctx.shatter.clone())
                            .flatten(),
                        turn: self.cs.game.turn,
                        origin,
                        opening_coin,
                        aya_coin,
                        coin_birth,
                        card_id,
                        creator_card_id: dark_gift_creator
                            .map(|source| source.card_id.clone())
                            .or(frozen_creator)
                            .or_else(|| ev.creator_card_id.map(str::to_owned)),
                    },
                );
                self.remember_played_attack_pool(ev.entity_id);
                self.remember_played_hand_copy(ev.entity_id);
                self.remember_played_creator_pool(ev.entity_id);
            }
            self.adopt_hand_buffs(ev.entity_id);
        }
    }

    /* ═══════════ 奥秘 / 任务 ═══════════ */

    /// 是否为奥秘卡。
    pub(super) fn is_secret_card(&self, card_id: Option<&str>) -> bool {
        let Some(card_id) = card_id.filter(|c| !c.is_empty()) else {
            return false;
        };
        is_hs_secret_card(self.cards.get_by_alias(card_id))
    }

    /// Public SECRET-zone objectives and sigils are ongoing spells.
    /// 构筑里补充事实未知的牌分不清是不是持续法术 / 任务（OBJECTIVE、SIGIL、QUESTLINE 都是补充标签），
    /// 拿不准就不判。
    fn secret_effect_kind(&self, card_id: Option<&str>) -> Option<EffectKind> {
        let card = self.cards.get_by_alias(card_id.filter(|c| !c.is_empty())?);
        if !self.bg.bg_mode
            && card.is_some_and(|c| {
                self.cards.mechanic_facts(&c.id) == crate::cards_db::MechanicFacts::Unknown
            })
        {
            return None;
        }
        if !self.bg.bg_mode
            && card.is_some_and(|c| c.has_mechanic("OBJECTIVE") || c.has_mechanic("SIGIL"))
        {
            Some(EffectKind::Objective)
        } else {
            is_hs_secret_zone_quest(card).then_some(EffectKind::Quest)
        }
    }

    /// 同一玩家在场奥秘不可同名：`entity_id` 这个在场未知奥秘揭示为 `card_id` 时，
    /// 与它同时在场的其余未知奥秘都不可能是它。
    fn exclude_revealed_secret(&mut self, entity_id: i64, card_id: &str) {
        if card_id.is_empty()
            || !self.cs.active_secrets.contains_key(&entity_id)
            || !self.is_secret_card(Some(card_id))
        {
            return;
        }
        let nid = self.rules.normalize_secret_id(card_id);
        for (eid, set) in &mut self.cs.active_secrets {
            if *eid != entity_id {
                set.insert(nid.clone());
            }
        }
    }

    /// Preserve independent quest/objective entities and their reported progress.
    fn remember_secret_effect(&mut self, entity_id: i64, card_id: Option<&str>, controller: i64) {
        let cached = self.cs.quest_tag_cache.get(&entity_id).copied();
        let existing_kind = self.cs.effects.get(&entity_id).map(|e| e.kind);
        let kind = self
            .secret_effect_kind(card_id)
            .or_else(|| card_id.is_none().then_some(existing_kind).flatten());
        let Some(kind) =
            kind.filter(|kind| matches!(kind, EffectKind::Quest | EffectKind::Objective))
        else {
            self.cs.effects.shift_remove(&entity_id);
            return;
        };
        let mut confirmed = false;
        if matches!(
            existing_kind,
            Some(EffectKind::Quest | EffectKind::Objective)
        ) {
            if let Some(existing) = self.cs.effects.get_mut(&entity_id) {
                existing.kind = kind;
                if let Some(cid) = card_id {
                    existing.card_id = cid.to_string();
                }
                if controller > 0 {
                    existing.controller = controller;
                }
                if let Some(c) = cached {
                    if c.progress.is_some() {
                        existing.progress = c.progress;
                    }
                    if c.total.is_some() {
                        existing.total = c.total;
                    }
                }
            }
            confirmed = true;
        } else if existing_kind.is_none() && controller > 0 {
            self.cs.effects.insert(
                entity_id,
                EffectEntry {
                    entity_id,
                    card_id: card_id.unwrap_or_default().to_string(),
                    controller,
                    kind,
                    progress: cached.and_then(|c| c.progress),
                    total: cached.and_then(|c| c.total),
                    ..EffectEntry::default()
                },
            );
            confirmed = true;
        }
        if !confirmed {
            return;
        }
        self.cs.my_secret_cards.shift_remove(&entity_id);
        self.cs.active_secrets.shift_remove(&entity_id);
        self.forget_secret_hand_origin(entity_id);
        self.cs.secret_creators.shift_remove(&entity_id);
        self.cs.opp_known_secrets.shift_remove(&entity_id);
    }

    /// pipeline 4：奥秘区跟踪。
    fn apply_secrets_zone(&mut self, ev: &ZoneEv<'_>) {
        if ev.to == "SECRET"
            && ev.controller == self.cs.my_player_id
            && self.is_secret_card(Some(ev.card_id))
        {
            self.cs
                .my_secret_cards
                .insert(ev.entity_id, ev.card_id.to_owned());
        } else if ev.to == "SECRET"
            && ev.card_id.is_empty()
            && ev.controller == self.cs.my_player_id
        {
            // 我方奥秘 SHOW_ENTITY 迟到：身份等 reveal 补登记
        } else if ev.to == "SECRET"
            && ev.from != "SECRET"
            && ev.controller > 0
            && ev.controller != self.cs.my_player_id
            && self.is_secret_card(Some(ev.card_id))
        {
            // 对手奥秘以明牌入区（FULL_ENTITY 带 CardID：我方无面谜团分给对手的那张、
            // Product 9 重施的已揭示奥秘等）：照样计数，按已知奥秘展示、不参与候选推断
            if !ev.synthesized_snapshot || !self.cs.active_secrets.contains_key(&ev.entity_id) {
                self.cs.active_secrets.insert(ev.entity_id, IndexSet::new());
            }
            self.cs
                .opp_known_secrets
                .insert(ev.entity_id, ev.card_id.to_owned());
        } else if ev.to == "SECRET" && ev.card_id.is_empty() {
            // 对手侧盖下时无身份，只能先按奥秘收着；重连快照重放同一个奥秘不清掉已有排除
            if !ev.synthesized_snapshot || !self.cs.active_secrets.contains_key(&ev.entity_id) {
                self.cs.active_secrets.insert(ev.entity_id, IndexSet::new());
            }
            let creator = ev
                .creator_card_id
                .map(str::to_owned)
                .or_else(|| ev.creator_dbf_id.and_then(|d| self.card_id_of_dbf(d)));
            if let Some(creator) =
                creator.filter(|_| !self.cs.secret_hand_origins.contains_key(&ev.entity_id))
            {
                self.cs.secret_creators.insert(ev.entity_id, creator);
            }
        } else if ev.from == "SECRET" && ev.to != "SECRET" {
            if !ev.synthesized_snapshot
                && !ev.block_ctx.in_game_reset
                && self
                    .cs
                    .secret_hand_origins
                    .get(&ev.entity_id)
                    .is_some_and(|saved| {
                        ev.block_ctx
                            .origin
                            .as_deref()
                            .is_some_and(|origin| saved.matches_origin(origin))
                    })
            {
                self.note_generated_secret_reveal(
                    ev.entity_id,
                    ev.controller,
                    ev.card_id,
                    ev.creator_card_id,
                );
            }
            // 触发揭示（TRIGGER 块内离区）；我方奥秘的触发与对手奥秘的推断无关
            if ev.secret_triggered
                && ev.from_controller.unwrap_or(ev.controller) != self.cs.my_player_id
            {
                if let Some(action) = &ev.block_ctx.secret_action {
                    self.answer_opp_secret_trigger(action.seq, ev.entity_id);
                } else {
                    self.drop_responded_secret_elims();
                }
            }
            self.exclude_revealed_secret(ev.entity_id, ev.card_id);
            self.cs.active_secrets.shift_remove(&ev.entity_id);
            self.forget_secret_hand_origin(ev.entity_id);
            self.cs.secret_creators.shift_remove(&ev.entity_id);
            self.cs.opp_known_secrets.shift_remove(&ev.entity_id);
            self.cs.my_secret_cards.shift_remove(&ev.entity_id);
        }
    }

    /// 在场英雄技能登记：进 PLAY 的 HERO_POWER 按
    /// 控制者记下（同实体换身份照样重记），离开 PLAY 时注销。换英雄技能 / 换英雄的新旧两条区移动不论先后，
    /// 旧实体离场只注销仍指向它的那条。月亮的祝福 `EDR_449p` 的费用上限读这个实体的 `entity_cost`。
    fn track_hero_power_zone(&mut self, ev: &ZoneEv<'_>) {
        if ev.to == "PLAY"
            && ev.controller > 0
            && self.zone_card_type(ev).as_deref() == Some("HERO_POWER")
        {
            self.register_hero_power(ev.controller, ev.entity_id, ev.card_id);
        } else if ev.from == "PLAY" {
            self.cs
                .hero_power_entity
                .retain(|_, eid| *eid != ev.entity_id);
            self.cs.hero_power_cards.shift_remove(&ev.entity_id);
        }
    }

    fn register_hero_power(&mut self, controller: i64, entity: i64, card_id: &str) {
        self.cs.hero_power_entity.retain(|_, id| *id != entity);
        if let Some(old) = self.cs.hero_power_entity.insert(controller, entity) {
            self.cs.hero_power_cards.shift_remove(&old);
        }
        if card_id.is_empty() {
            self.cs.hero_power_cards.shift_remove(&entity);
        } else {
            self.cs.hero_power_cards.insert(entity, card_id.to_owned());
        }
    }

    /// pipeline 7：场上随从登记。
    fn track_minions_in_play(&mut self, ev: &ZoneEv<'_>) {
        if ev.to == "PLAY" {
            // 值为 0 的 DAMAGE 不打印：实时入场没给就是没受伤；快照重新定义时没给是未知
            if !self.bg.bg_mode && ev.from != "PLAY" && !ev.synthesized_snapshot {
                board_entity_state(&mut self.cs.board, ev.entity_id)
                    .damage
                    .get_or_insert(0);
            }
            let t = self.zone_card_type(ev);
            match t.as_deref() {
                Some("MINION") => {
                    let previous = self.cs.minions_in_play.get(&ev.entity_id);
                    let prev_seq = previous.map(|m| m.seq);
                    let hand_play_turn = if !ev.identity_changed
                        && !ev.synthesized_snapshot
                        && !ev.block_ctx.in_game_reset
                        && !ev.setup_phase
                        && ev.controller > 0
                        && ev.from_controller.is_none()
                        && !ev.card_id.is_empty()
                    {
                        if is_play_move(ev) && ev.block_ctx.first_play_zone_seq.is_some() {
                            (self.cs.game.turn > 0).then_some(self.cs.game.turn)
                        } else if ev.from == "PLAY" {
                            previous
                                .filter(|m| {
                                    m.card_id == ev.card_id && m.controller == ev.controller
                                })
                                .and_then(|m| m.hand_play_turn)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    // 首次进场（打出或召唤）才计入种族/衍生物入场计数
                    if prev_seq.is_none()
                        && !self.bg.bg_mode
                        && !ev.setup_phase
                        && !ev.synthesized_snapshot
                    {
                        self.note_summoned(ev.controller, ev.card_id);
                        // HDT DeathrattleMinionsSummonedThisGameCounter @ 555499e：
                        // 活体 DEATHRATTLE 或卡库亡语均算；重连快照/重复进场由外层排除。
                        let deathrattle = ev.deathrattle
                            || self.cards.get_by_alias(ev.card_id).is_some_and(|c| {
                                c.mechanics
                                    .as_ref()
                                    .is_some_and(|m| m.iter().any(|x| x == "DEATHRATTLE"))
                            });
                        if deathrattle && ev.controller > 0 {
                            let count = if ev.controller == self.cs.my_player_id {
                                &mut self.cs.history.deathrattle_summons.mine
                            } else {
                                &mut self.cs.history.deathrattle_summons.opp
                            };
                            *count = count.saturating_add(1);
                        }
                    }
                    let seq = prev_seq.unwrap_or_else(|| {
                        self.cs.play_seq += 1;
                        self.cs.play_seq
                    });
                    self.cs.minions_in_play.insert(
                        ev.entity_id,
                        MinionInPlay {
                            controller: ev.controller,
                            card_id: ev.card_id.to_owned(),
                            seq,
                            hand_play_turn,
                        },
                    );
                    self.cs.unknown_type_in_play.shift_remove(&ev.entity_id);
                }
                Some("LOCATION") if !self.cs.effects.contains_key(&ev.entity_id) => {
                    // A location whose identity is still hidden nevertheless occupies a slot.
                    self.cs.minions_in_play.shift_remove(&ev.entity_id);
                    self.cs
                        .unknown_type_in_play
                        .insert(ev.entity_id, ev.controller);
                    self.clear_constructed_board_combat(ev.entity_id);
                }
                Some(t) if is_non_board_occupancy_type(t) => {
                    self.cs.minions_in_play.shift_remove(&ev.entity_id);
                    self.clear_constructed_board_combat(ev.entity_id);
                    self.cs.unknown_type_in_play.shift_remove(&ev.entity_id);
                }
                _ => {
                    // 卡库未知 / CARDTYPE 未揭示：可能占格
                    self.cs
                        .unknown_type_in_play
                        .insert(ev.entity_id, ev.controller);
                }
            }
        } else if ev.from == "PLAY" {
            self.cs.minions_in_play.shift_remove(&ev.entity_id);
            self.cs.unknown_type_in_play.shift_remove(&ev.entity_id);
            self.clear_constructed_board_combat(ev.entity_id);
            self.cs.weapon_atk.shift_remove(&ev.entity_id);
        }
    }

    /// 触发时刻的奥秘条件上下文。
    #[must_use]
    fn secret_ctx(&self) -> SecretTriggerCtx {
        let mut owner = 0;
        let mut actor = Some(0);
        for (eid, m) in &self.cs.minions_in_play {
            if m.controller == self.cs.my_player_id {
                // 动作方随从里剔除濒死（DAMAGE ≥ HEALTH，DEATHS 块在 PLAY 块之后才结算）与休眠的：
                // 它们都不是奥秘的合法目标，算进去会把「需要我方有随从」的奥秘误排除
                match self.board_minion_is_dying_or_dormant(*eid) {
                    Some(false) => actor = actor.map(|n| n + 1),
                    Some(true) => {}
                    None => actor = None,
                }
            } else {
                owner += 1;
            }
        }
        let mut owner_occupancy = owner;
        for e in self.cs.effects.values() {
            if e.kind == EffectKind::Location && e.controller != self.cs.my_player_id {
                owner_occupancy += 1;
            }
        }
        let mut owner_unknown = 0;
        for c in self.cs.unknown_type_in_play.values() {
            if *c != self.cs.my_player_id {
                owner_occupancy += 1;
                owner_unknown += 1;
            }
        }
        SecretTriggerCtx {
            owner_minions_in_play: Some(owner),
            owner_board_occupancy: Some(owner_occupancy),
            actor_minions_in_play: actor,
            owner_hand_size: self
                .cs
                .counts
                .hand_known
                .opp
                .then_some(self.cs.counts.hand.opp),
            owner_hand_limit: self
                .cs
                .hand_limits
                .get(&self.resolve_opp_pid(None))
                .copied(),
            actor_cards_played_this_turn: Some(self.cs.cards_played_this_turn.mine),
            actor_cards_drawn_this_turn: Some(self.cs.cards_drawn_this_turn.mine),
            is_actor_turn: Some(self.cs.game.my_turn),
            owner_has_unknown_in_play: Some(owner_unknown > 0),
            owner_hero_damaged_this_turn: self.cs.opp_hero_damaged_on_my_turn,
            ..SecretTriggerCtx::default()
        }
    }

    /// 场上随从已濒死（DAMAGE ≥ HEALTH）或休眠。血量未知时不下结论（按存活算）；
    /// 重连快照没列出 DORMANT 的随从是否休眠未知（`None`）。
    pub(super) fn board_minion_is_dying_or_dormant(&self, entity_id: i64) -> Option<bool> {
        let b = self.cs.board.get(&entity_id);
        let dying = b
            .is_some_and(|b| matches!((b.health, b.damage), (Some(h), Some(d)) if h > 0 && d >= h));
        if dying || b.is_some_and(|b| b.flags.dormant) {
            return Some(true);
        }
        (!self.cs.keywords_unlisted(entity_id)).then_some(false)
    }

    fn observed_secret_death(ev: &ZoneEv<'_>) -> bool {
        ev.block_ctx.in_death_resolution
            && ev.block_ctx.secret_action.is_some()
            && !ev.synthesized_snapshot
            && !ev.setup_phase
            && !ev.identity_changed
            && ev.from_controller.is_none()
            && !ev.block_ctx.in_game_reset
            && ev.controller > 0
    }

    fn died_turn_after_hand_play(&self, ev: &ZoneEv<'_>) -> bool {
        Self::observed_secret_death(ev)
            && ev.block_ctx.died_in_first_turn_in_play
            && self
                .cs
                .minions_in_play
                .get(&ev.entity_id)
                .is_some_and(|minion| {
                    minion.controller == ev.controller
                        && minion.card_id == ev.card_id
                        && minion.hand_play_turn.and_then(|turn| turn.checked_add(1))
                            == Some(self.cs.game.turn)
                })
    }

    fn avenge_survivor(&self, ev: &ZoneEv<'_>) -> Option<i64> {
        if !Self::observed_secret_death(ev) {
            return None;
        }
        self.cs.minions_in_play.iter().find_map(|(&id, minion)| {
            (id != ev.entity_id
                && minion.controller == ev.controller
                && self.confirmed_active_minion(id))
            .then_some(id)
        })
    }

    fn confirmed_active_minion(&self, id: i64) -> bool {
        !self.cs.keywords_unlisted(id)
            && self.cs.board.get(&id).is_some_and(|board| {
                !board.flags.dormant
                    && matches!((board.health, board.damage),
                (Some(health), Some(damage)) if health > damage && damage >= 0)
            })
    }

    /// 没有解析器结算块的事件沿用旧的动作边界。已知根块的候选等待该块封口。
    pub(super) fn begin_secret_action(&mut self) {
        if self.cs.pending_secret_elims.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.cs.pending_secret_elims);
        for p in pending {
            if p.action.is_some() {
                self.cs.pending_secret_elims.push(p);
                continue;
            }
            match p.play.as_ref().map(PlayTargetObservation::resolution) {
                None => self.apply_secret_elimination(p),
                Some(PlayResolution::Abandoned) => {}
                // Nested actions are not the end of the owning spell's response
                // window, even if an entire input batch already sealed it.
                Some(_) => self.cs.pending_secret_elims.push(p),
            }
        }
    }

    /// Settle completed observations at a turn or scene boundary.
    pub(super) fn settle_play_secret_elims(&mut self) {
        self.settle_play_secret_elims_if(|_| true);
    }

    fn settle_secret_elims_before(&mut self, next_root: i64) {
        self.settle_play_secret_elims_if(|p| p.root_seq().is_some_and(|seq| seq < next_root));
    }

    /// At the end of the input batch all responses in any completed root have
    /// reached the tracker. A nested PLAY can seal before its root closes.
    pub(super) fn settle_root_play_secret_elims(&mut self) {
        let root = self.root_play_seq;
        self.settle_play_secret_elims_if(|p| {
            p.action.is_some() || p.play_block_seq.is_none() || p.play_block_seq == root
        });
    }

    fn settle_play_secret_elims_if(&mut self, can_settle: impl Fn(&PendingSecretElim) -> bool) {
        let window_lost = !self.cs.game.my_turn;
        for p in std::mem::take(&mut self.cs.pending_secret_elims) {
            let action = p.action.as_ref().map(SecretAction::state);
            let attack = p.attack_resolution.as_ref().map(SecretAction::state);
            let play = p.play.as_ref().map(PlayTargetObservation::resolution);
            if action == Some(SecretActionState::Abandoned)
                || attack == Some(SecretActionState::Abandoned)
                || matches!(
                    play,
                    Some(
                        PlayResolution::Abandoned
                            | PlayResolution::Sealed {
                                countered: true,
                                ..
                            }
                    )
                )
            {
                continue;
            }
            let waiting = action == Some(SecretActionState::Open)
                || attack == Some(SecretActionState::Open)
                || play == Some(PlayResolution::Pending);
            if waiting && window_lost {
                continue;
            }
            if !waiting && (action.is_some() || play.is_some()) && can_settle(&p) {
                self.apply_secret_elimination(p);
            } else {
                self.cs.pending_secret_elims.push(p);
            }
        }
    }

    /// An opponent secret left play without a SecretTriggered event to place it.
    fn drop_responded_secret_elims(&mut self) {
        self.cs.pending_secret_elims.clear();
        self.cs.pending_end_mana_secret = None;
    }

    fn answer_opp_secret_trigger(&mut self, root_block_seq: i64, entity_id: i64) {
        self.settle_secret_elims_before(root_block_seq);
        self.cs.last_opp_secret_response = Some((root_block_seq, entity_id));
        self.cs.pending_end_mana_secret = None;
        self.cs
            .pending_secret_elims
            .retain(|p| p.root_seq().is_some_and(|seq| seq > root_block_seq));
    }

    /// The parser restarts at a reconnect snapshot: a PLAY it had not sealed
    /// never will be. Such a cast stays in the unconfirmed aggregate as an
    /// unknown outcome; inferences of sealed PLAYs land, the rest are dropped.
    pub(super) fn abandon_unsealed_plays(&mut self) {
        self.settle_spell_casts();
        if !self.cs.history.pending_spell_casts.is_empty() {
            self.cs.history.pending_spell_casts.clear();
            self.cs.play_timeline.mark_history_gap();
        }
        self.settle_play_secret_elims();
        self.drop_responded_secret_elims();
    }

    pub(super) fn finish_end_mana_secret(&mut self, turn: i64) {
        if let Some((observed_turn, pending)) = self.cs.pending_end_mana_secret.take() {
            if (observed_turn..=observed_turn.saturating_add(1)).contains(&turn) {
                self.apply_secret_elimination(pending);
            }
        }
    }

    fn apply_secret_elimination(&mut self, mut p: PendingSecretElim) {
        if p.require_minion_target
            && !matches!(
                p.play.as_ref().map(PlayTargetObservation::resolution),
                Some(PlayResolution::Sealed {
                    target: crate::events::PlayTarget::Character { minion: true, .. },
                    countered: false,
                })
            )
        {
            return;
        }
        if let Some(ordinal) = p.card_play_ordinal {
            // The played card can fill the opposing board or hand before the
            // secret checks. A condition has to hold both at the count and now.
            let ctx = SecretTriggerCtx {
                actor_cards_played_this_turn: Some(ordinal),
                ..self.secret_ctx()
            };
            let eligible = self
                .rules
                .secrets_eliminated_by(SecretTrigger::CardPlayCount, &ctx);
            p.ids.retain(|id| eligible.contains(id));
        }
        if let Some((id, seq)) = p.avenge_survivor {
            let still_eligible = self.cs.minions_in_play.get(&id).is_some_and(|minion| {
                minion.seq == seq && minion.controller == self.resolve_opp_pid(None)
            }) && self.confirmed_active_minion(id);
            if !still_eligible {
                p.ids.retain(|id| id != "FP1_020");
            }
        }
        if p.ids.iter().any(|id| id == "TIME_620")
            && self
                .secret_ctx()
                .owner_board_occupancy
                .is_none_or(|count| count >= 7)
        {
            p.ids.retain(|id| id != "TIME_620");
        }
        if p.ids.iter().any(|id| id == "ULD_152")
            && !p.pressure_plate_targets.iter().any(|&(id, seq)| {
                self.cs.minions_in_play.get(&id).is_some_and(|minion| {
                    minion.seq == seq && minion.controller == self.cs.my_player_id
                }) && self.confirmed_active_minion(id)
            })
        {
            p.ids.retain(|id| id != "ULD_152");
        }
        // 存活门：清算要摧毁造成伤害的随从。
        if p.require_in_play_entity_id
            .is_some_and(|eid| !self.cs.minions_in_play.contains_key(&eid))
        {
            return;
        }
        for eid in &p.targets {
            if self.cs.secret_locked.contains(eid) {
                continue;
            }
            let Some(set) = self.cs.active_secrets.get_mut(eid) else {
                continue;
            };
            for id in &p.ids {
                set.insert(id.clone());
            }
        }
    }

    /// 按触发动作和上下文计算奥秘排除。
    pub(super) fn fire_secret_trigger(
        &mut self,
        trigger: SecretTrigger,
        extra: Option<&SecretTriggerCtx>,
        require_in_play_entity_id: Option<i64>,
    ) {
        self.fire_secret_trigger_for_play(trigger, extra, require_in_play_entity_id, None, None);
    }

    fn fire_secret_trigger_for_play(
        &mut self,
        trigger: SecretTrigger,
        extra: Option<&SecretTriggerCtx>,
        require_in_play_entity_id: Option<i64>,
        play: Option<(PlayTargetObservation, Option<i64>)>,
        action: Option<&SecretAction>,
    ) {
        self.queue_secret_trigger(SecretTriggerQueue {
            trigger,
            extra,
            require_in_play_entity_id,
            play,
            require_minion_target: false,
            action,
            attack_resolution: None,
        });
    }

    fn queue_secret_trigger(&mut self, req: SecretTriggerQueue<'_>) {
        let SecretTriggerQueue {
            trigger,
            extra,
            require_in_play_entity_id,
            play,
            require_minion_target,
            action,
            attack_resolution,
        } = req;
        if attack_resolution.is_some_and(|attack| attack.state() == SecretActionState::Abandoned) {
            return;
        }
        if let Some(action) = action {
            if self
                .cs
                .last_opp_secret_response
                .is_some_and(|(seq, _)| seq == action.seq)
            {
                return;
            }
        }
        let Some(mut pending) = self.secret_elimination_candidates(trigger, extra) else {
            return;
        };
        if action.is_none()
            && play.is_none()
            && require_in_play_entity_id.is_none()
            && self.cs.active_secrets.len() <= 1
        {
            self.apply_secret_elimination(pending);
            return;
        }
        // An unfinished/corrupt PLAY may never release its inference.
        if self.cs.pending_secret_elims.len() >= MAX_PENDING_CASTS {
            return;
        }
        let (play, play_block_seq) = play.unzip();
        pending.require_in_play_entity_id = require_in_play_entity_id;
        pending.play = play;
        pending.play_block_seq = play_block_seq.flatten();
        pending.require_minion_target = require_minion_target;
        pending.action = action.cloned();
        pending.attack_resolution = attack_resolution.cloned();
        pending.avenge_survivor = extra
            .and_then(|ctx| ctx.owner_death_survivor)
            .and_then(|id| {
                self.cs
                    .minions_in_play
                    .get(&id)
                    .map(|minion| (id, minion.seq))
            });
        if trigger == SecretTrigger::CardPlayCount {
            pending.card_play_ordinal = extra.and_then(|ctx| ctx.actor_cards_played_this_turn);
        }
        self.cs.pending_secret_elims.push(pending);
    }

    fn secret_elimination_candidates(
        &self,
        trigger: SecretTrigger,
        extra: Option<&SecretTriggerCtx>,
    ) -> Option<PendingSecretElim> {
        if self.cs.active_secrets.is_empty() {
            return None;
        }
        let base = self.secret_ctx();
        let ctx = match extra {
            Some(extra) => base.overlay(extra),
            None => base,
        };
        let eliminated = self.rules.secrets_eliminated_by(trigger, &ctx);
        if eliminated.is_empty() {
            return None;
        }
        // 锁定的奥秘（Tight-Lipped Witness 在场）不落排除，挂起时也不收进目标
        let targets: Vec<i64> = self
            .cs
            .active_secrets
            .keys()
            .copied()
            .filter(|eid| !self.secret_is_locked(*eid))
            .collect();
        // A deferred PLAY can arrive before its final damage or death tags.
        // Only a confirmed target in the same board stay supports exclusion.
        let pressure_plate_targets = if eliminated.iter().any(|id| id == "ULD_152") {
            self.cs
                .minions_in_play
                .iter()
                .filter_map(|(&id, minion)| {
                    (minion.controller == self.cs.my_player_id && self.confirmed_active_minion(id))
                        .then_some((id, minion.seq))
                })
                .collect()
        } else {
            Vec::new()
        };
        (!targets.is_empty()).then_some(PendingSecretElim {
            ids: eliminated,
            targets,
            pressure_plate_targets,
            ..Default::default()
        })
    }

    /* ═══════════ 墓地 / 持续物 ═══════════ */

    /// pipeline 5：墓地收集。
    fn collect_grave(&mut self, mine: bool, ev: &ZoneEv<'_>) {
        let from_play_type = if ev.from == "PLAY" {
            self.zone_card_type(ev)
        } else {
            None
        };
        let kind = if matches!(from_play_type.as_deref(), Some("MINION") | Some("WEAPON")) {
            Some(GraveKind::Died)
        } else if ev.from == "HAND" && !ev.being_played {
            Some(GraveKind::Discarded)
        } else if ev.from == "DECK" {
            Some(GraveKind::Milled)
        } else {
            None
        };
        let Some(kind) = kind else { return };
        let turn = self.cs.game.turn;
        let key = grave_key(ev.card_id, kind);
        let death = if kind == GraveKind::Died {
            self.cs.history.death_seq += 1;
            Some(super::model::GraveDeath {
                entity_id: ev.entity_id,
                turn,
                seq: self.cs.history.death_seq,
            })
        } else {
            None
        };
        // 本回合进墓地的登记：回溯回滚时据此撤销
        let minion_died = from_play_type.as_deref() == Some("MINION");
        self.cs.turn_graved.insert(
            ev.entity_id,
            TurnGraved {
                mine,
                key: key.clone(),
                death_seq: death.as_ref().map(|death| death.seq),
                minion_died,
            },
        );
        let map = if mine {
            &mut self.cs.history.grave.mine
        } else {
            &mut self.cs.history.grave.opp
        };
        match map.get_mut(&key) {
            Some(cur) => {
                cur.count += 1;
                cur.deaths.extend(death);
            }
            None => {
                map.insert(
                    key,
                    GraveEntry {
                        card_id: ev.card_id.to_owned(),
                        count: 1,
                        kind,
                        deaths: death.into_iter().collect(),
                    },
                );
            }
        }
    }

    /// 实体进墓地时记下它的卡号（`SessionHistory::grave_entity_cards`）。
    /// 饥饿古树 / 霜之哀伤附魔的 `TAG_SCRIPT_DATA_NUM_1` 要反查的随从都在墓地；只记这条区移动带的卡号，
    /// 不按同名猜。重连全量重放的 `CREATED → GRAVEYARD` 也走这里，账随之重建。
    fn note_grave_entity_card(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode {
            return;
        }
        self.cs
            .grave_entity_cards
            .insert(ev.entity_id, ev.card_id.to_owned());
    }

    fn play_effect_kind(&self, card_id: &str) -> Option<EffectKind> {
        if !self.bg.bg_mode {
            if let Some(rule) = self.rules.player_effect_of(card_id) {
                return Some(match rule.mode {
                    crate::rules::deck_affect::PlayerEffectMode::Permanent => EffectKind::Permanent,
                    crate::rules::deck_affect::PlayerEffectMode::SpellSchools
                    | crate::rules::deck_affect::PlayerEffectMode::Conditional => {
                        EffectKind::Conditional
                    }
                    crate::rules::deck_affect::PlayerEffectMode::Temporary => EffectKind::Temporary,
                });
            }
        }
        match self.card_type_exact(card_id).as_deref() {
            Some("WEAPON") => Some(EffectKind::Weapon),
            Some("LOCATION") => Some(EffectKind::Location),
            // 拉吉的被动英雄技能（`deckAffect.json` 的 `passiveHeroPowers`）
            Some("HERO_POWER") if self.rules.passive_hero_power(card_id) => {
                Some(EffectKind::Permanent)
            }
            _ => None,
        }
    }

    /// pipeline 6：武器 / 任务 / 地标 / 已识别的玩家附魔。
    fn track_effects_zone(&mut self, ev: &ZoneEv<'_>) {
        if !ev.synthesized_snapshot {
            self.cs.effect_damage_unlisted.shift_remove(&ev.entity_id);
        }
        // 离场：武器 / 地标离开 PLAY
        if ev.from == "PLAY" && ev.to != "PLAY" {
            let kind = self.cs.effects.get(&ev.entity_id).map(|e| e.kind);
            if kind.is_some_and(|kind| !matches!(kind, EffectKind::Quest | EffectKind::Objective)) {
                self.cs.effects.shift_remove(&ev.entity_id);
                self.cs
                    .script_data_invalid
                    .retain(|(eid, _)| *eid != ev.entity_id);
            }
        }
        // 离场：任务 / 持续法术离开 SECRET
        if ev.from == "SECRET"
            && ev.to != "SECRET"
            && self
                .cs
                .effects
                .get(&ev.entity_id)
                .is_some_and(|e| matches!(e.kind, EffectKind::Quest | EffectKind::Objective))
        {
            self.cs.effects.shift_remove(&ev.entity_id);
            self.cs.quest_tag_cache.shift_remove(&ev.entity_id);
            self.cs
                .script_data_invalid
                .retain(|(eid, _)| *eid != ev.entity_id);
        }
        if ev.card_id.is_empty() {
            return;
        }
        // 入场：按附魔实体确认玩家效果；打出来源卡本身并不代表条件已满足。
        if ev.to == "PLAY" {
            self.note_protoss_discount(
                ev.entity_id,
                ev.card_id,
                ev.controller,
                ev.creator_card_id,
                ev.creator_dbf_id,
            );
            if let Some(kind) = self.play_effect_kind(ev.card_id) {
                self.cs.effects.insert(
                    ev.entity_id,
                    EffectEntry {
                        entity_id: ev.entity_id,
                        card_id: ev.card_id.to_owned(),
                        controller: ev.controller,
                        kind,
                        cooldown: (kind == EffectKind::Location && !ev.synthesized_snapshot)
                            .then_some(0),
                        ..EffectEntry::default()
                    },
                );
            }
            // 值为 0 的 DAMAGE 不打印：快照重新定义的武器 / 地标没给 DAMAGE，已消耗的耐久是未知
            if ev.synthesized_snapshot
                && self
                    .cs
                    .effects
                    .get(&ev.entity_id)
                    .is_some_and(|e| matches!(e.kind, EffectKind::Weapon | EffectKind::Location))
            {
                self.cs.effect_damage_unlisted.insert(ev.entity_id);
            }
        }
        // 入场：已知身份的任务 / 持续法术进入 SECRET。
        if ev.to == "SECRET" {
            self.remember_secret_effect(ev.entity_id, Some(ev.card_id), ev.controller);
        }
    }

    /* ═══════════ 计数 / 记账小工具 ═══════════ */

    /// 记录召唤观测。
    fn note_summoned(&mut self, controller: i64, card_id: &str) {
        if controller == 0 {
            return;
        }
        let mine = controller == self.cs.my_player_id;
        if self
            .rules
            .counter_table_contains(super::rules_api::CounterTable::WatchPostCards, card_id)
        {
            if mine {
                self.cs.history.watch_posts_summoned.mine += 1;
            } else {
                self.cs.history.watch_posts_summoned.opp += 1;
            }
        }
        let card = self.cards.get_by_alias(card_id);
        if card.is_some_and(|c| c.has_race("DRAGON")) {
            if mine {
                self.cs.history.dragons_summoned.mine += 1;
            } else {
                self.cs.history.dragons_summoned.opp += 1;
            }
        }
        if card.is_some_and(|c| c.has_race("PIRATE")) {
            if mine {
                self.cs.history.pirates_summoned.mine += 1;
            } else {
                self.cs.history.pirates_summoned.opp += 1;
            }
        }
        if card.is_some_and(|c| c.has_race("BEAST")) {
            if mine {
                self.cs.history.beasts_summoned.mine += 1;
            } else {
                self.cs.history.beasts_summoned.opp += 1;
            }
        }
        let base = strip_set_prefix(card_id);
        if self
            .rules
            .counter_table_contains(super::rules_api::CounterTable::TreantTokenIds, base)
        {
            if mine {
                self.cs.history.treants.mine += 1;
            } else {
                self.cs.history.treants.opp += 1;
            }
        }
        if self
            .rules
            .counter_table_contains(super::rules_api::CounterTable::EarthenGolemIds, base)
        {
            if mine {
                self.cs.history.earthen_golems.mine += 1;
            } else {
                self.cs.history.earthen_golems.opp += 1;
            }
        }
    }

    /// 记录我方手牌创建者。
    fn note_my_hand_creator(
        &mut self,
        entity_id: i64,
        creator_card_id: Option<&str>,
        creator_dbf_id: Option<i64>,
    ) {
        if self.cs.history.my_hand_creator.contains_key(&entity_id) {
            return;
        }
        let cc = creator_card_id
            .map(str::to_string)
            .or_else(|| creator_dbf_id.and_then(|d| self.card_id_of_dbf(d)));
        if let Some(cc) = cc {
            self.cs.history.my_hand_creator.insert(entity_id, cc);
        }
    }

    /// 我方牌库实体的创建者（Rust 新增）：同 [`Self::note_my_hand_creator`]，
    /// 首次写入为准；`controller` 不是我方（进的是对手牌库）或战棋局时什么都不做。
    fn note_my_deck_creator(
        &mut self,
        entity_id: i64,
        controller: i64,
        creator_card_id: Option<&str>,
        creator_dbf_id: Option<i64>,
    ) {
        if self.bg.bg_mode
            || controller != self.cs.my_player_id
            || self.cs.my_deck_creator.contains_key(&entity_id)
        {
            return;
        }
        let cc = creator_card_id
            .filter(|c| !c.is_empty())
            .map(str::to_string)
            .or_else(|| creator_dbf_id.and_then(|d| self.card_id_of_dbf(d)));
        if let Some(cc) = cc {
            self.cs.my_deck_creator.insert(entity_id, cc);
        }
    }

    /// 将出牌记入有界对局时间线。
    fn note_match_play(
        &mut self,
        side: MatchSide,
        ev: &ZoneEv<'_>,
        cast: bool,
        target: PlayTargetObservation,
    ) {
        if self.bg.bg_mode {
            return;
        }
        let card_id = ev.card_id;
        let name = self
            .cards
            .get(card_id)
            .map_or_else(|| card_id.to_string(), |c| c.name.clone());
        let play = MatchTimelinePlay {
            turn: self.cs.game.turn.max(1),
            side,
            card_id: card_id.to_string(),
            name,
        };
        self.cs.history.play_timeline_truncated |=
            self.cs
                .play_timeline
                .record(play, cast, target, MAX_PLAY_TIMELINE);
    }

    /* ═══════════ 卡组条目增减 ═══════════ */

    /// 查询我方卡组中的 dbfId。
    pub(super) fn dbf_of(&mut self, card_id: &str) -> Option<i64> {
        self.deck.dbf_of(&*self.cards, card_id)
    }

    /// 查询对手卡组中的 dbfId；未导入对手卡组时为 None。
    pub(super) fn opp_dbf_of(&mut self, card_id: &str) -> Option<i64> {
        if !self.cs.history.opp_deck_imported {
            return None;
        }
        self.cs.history.opp_deck.dbf_of(&*self.cards, card_id)
    }

    /// 更新收藏品质。
    fn learn_premium(&mut self, card_id: &str, premium: i64) {
        let Some(e) = self.deck.entry_of_mut(&*self.cards, card_id) else {
            return;
        };
        if e.premium.unwrap_or(0) < premium {
            e.premium = Some(premium);
        }
        let dbf_id = e.dbf_id;
        self.quality.set(dbf_id, premium);
    }

    /// 生成与发现收藏池的赛制档。
    ///
    /// 与奥秘池共用 `Tracker::card_pool_format`，按本局生成牌的分支选择。
    /// 经典格式只取经典池。收藏来源的生成池通过当季竞技场名单选格式。
    /// 集成测试直接核对格式判定，因此保留公开入口。
    #[must_use]
    pub fn constructed_format(&self) -> CardPoolFormat {
        self.card_pool_format(true)
    }

    /* ═══════════ Oracle 持有期 ═══════════ */

    /* ═══════════ 手牌附魔状态迁移 ═══════════ */

    /// 将附魔关联到手牌实体。
    fn apply_hand_attach(
        &mut self,
        ench_id: i64,
        parent_id: i64,
        card_id: Option<String>,
        parent_in_opp_hand: bool,
    ) {
        if self
            .cs
            .generated_hand_cost_enchants
            .get(&ench_id)
            .is_some_and(|(target, _)| *target != parent_id)
        {
            self.cs.generated_hand_cost_enchants.shift_remove(&ench_id);
        }
        let prev = self.cs.ench_parent.get(&ench_id).copied();
        if let Some(prev) = prev {
            if prev != parent_id {
                if let Some(m) = self.cs.history.opp_hand_buffs.get_mut(&prev) {
                    m.shift_remove(&ench_id);
                }
            }
        }
        if parent_id <= 0 {
            self.cs.ench_parent.shift_remove(&ench_id);
            self.cs.ench_cards.shift_remove(&ench_id);
            if let Some(prev) = prev {
                if let Some(m) = self.cs.history.opp_hand_buffs.get_mut(&prev) {
                    m.shift_remove(&ench_id);
                }
            }
            return;
        }
        self.cs.ench_parent.insert(ench_id, parent_id);
        match &card_id {
            Some(cid) => {
                self.cs.ench_cards.insert(ench_id, cid.clone());
            }
            None => {
                self.cs.ench_cards.shift_remove(&ench_id);
                if let Some(buffs) = self.cs.history.opp_hand_buffs.get_mut(&parent_id) {
                    buffs.shift_remove(&ench_id);
                }
            }
        }
        // 父卡尚未进手时只记附魔关系
        let Some(cid) = card_id else { return };
        if !parent_in_opp_hand {
            return;
        }
        self.cs
            .history
            .opp_hand_buffs
            .entry(parent_id)
            .or_default()
            .insert(ench_id, cid);
    }

    /// 将已观测的附魔接回手牌实体。
    fn adopt_hand_buffs(&mut self, parent_id: i64) {
        let pairs: Vec<(i64, String)> = self
            .cs
            .ench_parent
            .iter()
            .filter(|(_, p)| **p == parent_id)
            .filter_map(|(ench_id, _)| {
                self.cs
                    .ench_cards
                    .get(ench_id)
                    .filter(|c| !c.is_empty())
                    .map(|c| (*ench_id, c.clone()))
            })
            .collect();
        if pairs.is_empty() {
            return;
        }
        let slot = self.cs.history.opp_hand_buffs.entry(parent_id).or_default();
        for (ench_id, card_id) in pairs {
            slot.insert(ench_id, card_id);
        }
    }

    /// 移除附魔关联。
    fn detach_enchant(&mut self, ench_id: i64) {
        self.cs.generated_hand_cost_enchants.shift_remove(&ench_id);
        let parent = self.cs.ench_parent.shift_remove(&ench_id);
        self.cs.ench_cards.shift_remove(&ench_id);
        if let Some(parent) = parent {
            if let Some(m) = self.cs.history.opp_hand_buffs.get_mut(&parent) {
                m.shift_remove(&ench_id);
            }
        }
    }

    /// 清空指定手牌实体的附魔记录。
    fn clear_hand_buffs(&mut self, parent_id: i64) {
        self.cs.history.opp_hand_buffs.shift_remove(&parent_id);
    }

    /* ═══════════ 本回合窗口量（亚基巨怪 / 狡诈的郊狼） ═══════════ */

    /// 亚基巨怪（`BE_721`）：本回合打出的连击牌按打出方记一张。口径同 `cards_played_this_turn.mine`——
    /// 从手牌经 PLAY 块打出，被反制的也算（Firestone 用打出记录）；连击看卡库 `COMBO`。卡库查不到的牌、补充事实未知
    ///（`MechanicFacts::Unknown`）且卡面没写连击的牌可能另带连击，不能当「不是连击」给确定值：记进
    /// `combo_unknown_this_turn`，这一侧本回合的数整个不出（口径同本局的 `count_played_combo`）。
    /// 回溯重放的同一张不是第二次打出：要在 `note_my_play` / `note_opp_play` 把它登进 `turn_played`
    /// 之前判，所以在区移动流水线之前调用。
    fn note_combo_play_this_turn(&mut self, ev: &ZoneEv<'_>) {
        let player = ev.from_controller.unwrap_or(ev.controller);
        if self.bg.bg_mode
            || player <= 0
            || !is_play_move(ev)
            || ev.card_id.is_empty()
            || ev.setup_phase
            || ev.during_mulligan
            || (self.cs.turn_played.contains(&ev.entity_id) && self.rewinding(ev))
        {
            return;
        }
        let card = self.cards.get_by_alias(ev.card_id);
        if !card_has_mechanic(card, "COMBO") {
            let unknown = card.is_none_or(|c| {
                self.cards.mechanic_facts(&c.id) == crate::cards_db::MechanicFacts::Unknown
            });
            if unknown {
                self.cs.combo_unknown_this_turn.insert(player);
            }
            return;
        }
        let n = self.cs.combo_this_turn.entry(player).or_insert(0);
        *n = n.saturating_add(1);
    }

    /// Count an observed two-mana payment once; an ordinary countered card still counts.
    /// A payer cancellation before publication is carried by the parser on the delayed zone.
    fn note_two_mana_play(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode || ev.block_ctx.play_payment != Some(2) || ev.from == "PLAY" {
            return;
        }
        let player = ev.from_controller.unwrap_or(ev.controller);
        let (Some(seq), Some(payer)) = (
            ev.block_ctx
                .first_play_zone_seq
                .map(std::num::NonZeroI64::get),
            ev.block_ctx
                .play_payer_entity
                .map(std::num::NonZeroI64::get),
        ) else {
            return;
        };
        if player <= 0 || !self.cs.two_mana_blocks.insert((seq, ev.entity_id)) {
            return;
        }
        let Some(order) = ev
            .block_ctx
            .play_payment_order
            .map(std::num::NonZeroU64::get)
        else {
            return;
        };
        let latest = self
            .cs
            .two_mana_payment_order
            .get(&player)
            .is_none_or(|old| order >= *old);
        if latest {
            self.cs.two_mana_payment_order.insert(player, order);
        }
        if ev.block_ctx.play_payer_cancelled {
            if latest {
                self.cs.two_mana_payers.shift_remove(&player);
            }
            return;
        }
        if latest {
            self.cs.two_mana_payers.insert(player, payer);
        }
        let n = if player == self.cs.my_player_id {
            &mut self.cs.history.two_mana.mine
        } else {
            &mut self.cs.history.two_mana.opp
        };
        *n = n.saturating_add(1);
    }

    /// Match the real payer entity, not its card or a guessed PlayerID offset.
    /// A cancellation attached to a pending payment consumes the old binding
    /// without decrementing that older count. Repeated tags cannot consume it twice.
    fn note_two_mana_cancel(&mut self, ev: &TagEv<'_>, pending: bool) {
        if self.bg.bg_mode || ev.tag != "COUNTER" || ev.value <= 0 {
            return;
        }
        let player = self
            .cs
            .two_mana_payers
            .iter()
            .find_map(|(&player, &payer)| (payer == ev.entity_id).then_some(player));
        let Some(player) = player else { return };
        self.cs.two_mana_payers.shift_remove(&player);
        if pending {
            return;
        }
        let n = if player == self.cs.my_player_id {
            &mut self.cs.history.two_mana.mine
        } else {
            &mut self.cs.history.two_mana.opp
        };
        *n = n.saturating_sub(1).max(0);
    }

    /// 狡诈的郊狼（`TIME_047`）：英雄每受到一次伤害按英雄的控制者记一次。每条 `Meta=DAMAGE` 的受击者各算
    /// 一次（一次多目标各记各的），量含被护甲吸收的部分；0 伤害与非当前英雄解析器已滤掉，这里再守一道。
    fn note_hero_hit_this_turn(&mut self, ev: DamageEv<'_>) {
        if self.bg.bg_mode || !ev.is_hero || ev.controller <= 0 || ev.amount <= 0 {
            return;
        }
        let n = self
            .cs
            .hero_hits_this_turn
            .entry(ev.controller)
            .or_insert(0);
        *n = n.saturating_add(1);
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
