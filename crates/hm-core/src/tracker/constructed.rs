//! `archive/electron-ts:src/main/trackerCs.ts` 的机械翻译：构筑会话的事件处理。
//!
//! TS 的 `CsOps` 持一个 `host: CsHost` 反向引用；Rust 侧全部并进 `impl Tracker`，
//! 方法名与 TS 同名（`onZone` → `on_zone` …），方法体逐行对照。
//!
//! # `ZONE_PIPELINE`（顺序即语义）
//!
//! TS 的回归测试 `zonePipeline.test.ts` 只在 `archive/electron-ts`；主线以 hm-core 用例与 `hm-golden` 整局回放为准。
//!
//! 1. `apply_deck_zone` —— 牌库侧扣减 / 挂账 / 销账（按**移动前**控制者分边）
//! 2. `apply_hand_zone` —— 离手清理（含非卡组牌打出计数采样，须在登记删除前）
//! 3. `apply_dest_zone` —— 去向方结算
//! 4. `apply_secrets_zone` —— 奥秘区进出
//! 5. `collect_grave` —— 墓地收集
//! 6. `track_effects_zone` —— 武器 / 任务 / 地标
//! 7. `track_minions_in_play` —— 场上随从登记**最后**更新（七步都是本文件的私有方法）：
//!    奥秘触发看到的必须是「移动前」的场面

use indexmap::{IndexMap, IndexSet};

use crate::card_id::{is_the_coin, strip_set_prefix};
use crate::cards_db::CardPoolFormat;
use crate::events::{
    DiscoverChoice, PlayResolution, PlayTargetObservation, PowerEvent, ZoneBlockCtx,
};
use crate::types::{
    DeckKnownSource, DeckPosition, EffectKind, GraveKind, MatchSide, MatchTimelinePlay,
    OppHandOrigin,
};

use super::model::{
    grave_key, is_hs_secret_card, is_hs_secret_zone_quest, is_non_board_occupancy_type,
};
use super::session::{
    board_entity_state, BoardFlags, DeckKnownEntry, DiscoverSession, HandEnterTurn, HandGained,
    HeldSpellCast, HeldSpellCasts, HeroVitals, MinionInPlay, OppHandRec, OppSummonedRec,
    PendingDeckExit, PendingSecretElim, PendingSpellCast, QuestTagCache, ReconnectBoardReplay,
    TurnGraved, MAX_PENDING_CASTS,
};
use super::{model::EffectEntry, model::GraveEntry, Tracker};
use crate::rules::secrets::{SecretTrigger, SecretTriggerCtx};
use crate::rules::special_counters::PlayerCounterTagKind;

/// 最近保留的发现会话数（T-14）。
const RECENT_DISCOVERS_MAX: usize = 4;
/// 本局打出序列的保留条数（L9）。
pub const MAX_PLAY_TIMELINE: usize = 400;
/// 未来的时光流汇（过去的时光流汇 `TIME_436` 的衍生地标，第十二轮 L4b）。
const CONFLUX_FUTURE: &str = "TIME_436t2";

/// `zone` 事件的借用视图。
///
/// TS 里 `ev` 在七个子步骤间原样传递；Rust 的 `PowerEvent::Zone` 是枚举变体，
/// 每一步再 `match` 一次太吵，故分派器匹配时把字段借进本结构体。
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

/// `TAG_SCRIPT_DATA_NUM_*` 的观测值（复审 H-151）：解析器把畸形值记成 −1 作废观测（`power.rs` 的
/// `entity_tag_value`），负值一律读成 `None` =「这次观测作废」。消费侧拿到 `None` 不能保留旧值——旧值此刻还
/// 成不成立无从得知（U-7）：四本计数器的账（深渊诅咒、死亡之翼减费、葛拉卡、基尔加丹）把该实体 / 控制者记成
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
pub struct DamageEv {
    pub controller: i64,
    pub is_hero: bool,
    pub amount: i64,
    pub armor_absorbed: Option<i64>,
    pub attacker_entity_id: Option<i64>,
    pub attacker_controller: Option<i64>,
    pub attacker_is_minion: Option<bool>,
}

/// `powerBlockEnd` 事件的借用视图（第十二轮，`r12-parser-spec.md` 第 2 项）。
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

/// 构筑英雄生命标签白名单（TS `constructedHeroVitalField`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeroVitalField {
    Health,
    Damage,
    Armor,
}

/// TS `constructedHeroVitalField(tag)`。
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

    /// TS `this.cardsDb.get(id)?.type`。
    fn card_type_exact(&self, card_id: &str) -> Option<String> {
        self.cards.get(card_id).and_then(|c| c.card_type.clone())
    }

    /// TS `this.cardsDb.getByAlias(id)?.type`。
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

    /// TS `this.cardsDb.getByDbf(dbf)?.id`。
    fn card_id_of_dbf(&self, dbf_id: i64) -> Option<String> {
        self.cards.get_by_dbf(dbf_id).map(|c| c.id.clone())
    }

    /* ═══════════ 事件分派 ═══════════ */

    /// TS `CsOps.handleGameEvent`。
    pub(super) fn cs_handle_game_event(&mut self, ev: &PowerEvent) {
        match ev {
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
                creator_card_id,
                creator_dbf_id,
            } => self.on_creator_update(
                *entity_id,
                *controller,
                zone,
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
            PowerEvent::SecretTriggered {
                card_id,
                controller,
                block_seq,
                root_block_seq,
                ..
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
                        self.answer_opp_secret_trigger(*root_block_seq);
                    }
                }
            }
            PowerEvent::Discover {
                choice_id,
                player_id,
                source_card_id,
                source_entity_id,
                cards,
            } => self.on_discover(
                ev,
                *choice_id,
                *player_id,
                source_card_id.as_deref(),
                *source_entity_id,
                cards,
            ),
            PowerEvent::DiscoverEnd { choice_id } => self.on_discover_end(*choice_id),
            PowerEvent::Attack {
                attacker_controller,
                attacker_is_hero,
                target_controller,
                target_is_hero,
                target_has_divine_shield,
            } => self.on_attack(
                *attacker_controller,
                *attacker_is_hero,
                *target_controller,
                *target_is_hero,
                *target_has_divine_shield,
            ),
            PowerEvent::Damage {
                controller,
                is_hero,
                amount,
                armor_absorbed,
                attacker_entity_id,
                attacker_controller,
                attacker_is_minion,
                ..
            } => self.on_damage(DamageEv {
                controller: *controller,
                is_hero: *is_hero,
                amount: *amount,
                armor_absorbed: *armor_absorbed,
                attacker_entity_id: *attacker_entity_id,
                attacker_controller: *attacker_controller,
                attacker_is_minion: *attacker_is_minion,
            }),
            PowerEvent::Counts { hand, deck } => self.on_counts(hand, deck),
            PowerEvent::Hero {
                player_id,
                hero_card_id,
                card_class,
            } => {
                self.cs.heroes.insert(*player_id, hero_card_id.clone());
                // 英雄实体的 CLASS 标签：卡库查不到这个英雄（新皮肤）时的职业兜底（IR2-I-04）
                if let Some(class) = card_class {
                    self.cs.hero_classes.insert(*player_id, class.clone());
                }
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
                    let target = if *edge == crate::types::DeckPositionNamed::Top {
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
                self.settle_play_secret_elims();
                self.root_play_seq = Some(*block_seq);
                self.checkpoint_action(*block_seq);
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
            // 第十二轮解析器新事件（`r12-parser-spec.md` 第 2 项）：白名单卡牌的 POWER 块结束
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
            // 第十二轮第 4 项：白名单特效的 `SUB_SPELL_END`（黑角烧牌账，`block_source.rs`）
            PowerEvent::SubSpellEnd {
                prefab,
                source_entity_id,
                source_card_id,
                controller,
                targets,
            } => self.on_sub_spell_end(super::block_source::SubSpellEndEv {
                prefab,
                source_entity_id: *source_entity_id,
                source_card_id,
                controller: *controller,
                targets,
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
        // 库存账也包含初始定义和重连快照，只有本条事件的已接受身份能补入观察史。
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
            } if to == "DECK"
                && from != "DECK"
                && !setup_phase
                && !during_mulligan
                && !synthesized_snapshot =>
            {
                cs.my_deck_origin
                    .get(entity_id)
                    .filter(|id| *id == card_id)
                    .map(|id| (*controller, id))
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
            } => cs
                .history
                .deck_known
                .mine
                .get(entity_id)
                .filter(|entry| entry.card_id == *card_id)
                .map(|entry| (*controller, &entry.card_id)),
            PowerEvent::Joust {
                entity_id,
                card_id,
                controller,
                zone,
            } if zone.is_empty() || zone == "DECK" => cs
                .history
                .deck_known
                .mine
                .get(entity_id)
                .filter(|entry| entry.card_id == *card_id)
                .map(|entry| (*controller, &entry.card_id)),
            _ => None,
        };
        if let Some((controller, id)) = deck_observation {
            if controller > 0 && controller == cs.my_player_id && !id.is_empty() {
                cs.counter_seen.mine.insert(id.clone());
            }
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

    /* ═══════════ POWER 块结束（第十二轮，`r12-parser-spec.md` 第 2 项） ═══════════ */

    /// 白名单卡牌（解析器 `POWER_BLOCK_END_CARD_IDS`）的 POWER 块结束：按卡号分派，每张卡一个独立函数。
    /// 塔雅 `MEND_304` 仍在解析器白名单里，但计次改读游戏给的玩家标签 `EXTRA_ANIMAL_COMPANION`（4629，
    /// `on_player_tag`；复审 G2-L5c-2），这里不再数她的块。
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
    /// 拿不准就不动（U-7）：没有目标（`Target=0`）、目标不在手牌站位表里或站位为 0，整次跳过；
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
    /// 「修正未知」（D-57 预审 L5a-1）。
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

    /// TS `onZone`。`raw` 是 `ev` 借自的那条事件，原样交给战棋实现。
    fn on_zone(&mut self, raw: &PowerEvent, ev: ZoneEv<'_>) {
        // 移动前的控制者：换控+换区同块发生时与 controller 不同
        let from_ctrl = ev.from_controller.unwrap_or(ev.controller);
        let from_mine = from_ctrl == self.cs.my_player_id;
        if ev.identity_changed {
            self.forget_changed_identity(ev.entity_id, Some(from_mine), ev.from == "DECK");
        }
        if ev.synthesized_snapshot && ev.from == "CREATED" {
            self.forget_snapshot_redefined_state(ev.entity_id, ev.card_id);
        }
        if !matches!(ev.to, "HAND" | "PLAY") {
            self.cs.forget_keywords(ev.entity_id);
        }
        if ev.to != "HAND" {
            self.cs.hand_attack.shift_remove(&ev.entity_id);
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
        let mine = ev.controller == self.cs.my_player_id;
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
        // 重连快照重放以快照为准重建在场 / 在手集合（IR2-I2-02 / I2-04）
        let replayed_card_id = self.apply_reconnect_replay(&ev, mine);
        let ev = ZoneEv {
            card_id: replayed_card_id.as_deref().unwrap_or(ev.card_id),
            ..ev
        };
        self.note_q8_history_zone(&ev);
        self.note_entity_link_zone(&ev);
        // 对手手牌来源保护只对「权威快照仍在对手 HAND」有效
        if ev.to != "HAND" || ev.controller == self.cs.my_player_id {
            self.cs
                .reconnect_opp_hand_replay
                .shift_remove(&ev.entity_id);
        }

        // Capture initial DECK facts before the setup early return, and freeze
        // every accepted play before hand cleanup or nonempty-cardId gates.
        self.note_origin_zone(&ev);
        // 未来的时光流汇（TIME_436t2）：地标最近召唤的随从 → 同一地标复制进手的牌的身份（第十二轮 L4b）
        self.note_conflux_future_zone(&ev);

        // 战棋会话字段只在战棋局 / GameType 尚未知时维护（T-23）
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
        // 裂魂者的敌方复制带 CREATOR/CREATOR_DBID 指向 JAIL_430
        let az_copy = self.is_azalina_copy(ev.creator_card_id, ev.creator_dbf_id);
        // 开局发牌阶段生成的牌库不计（以卡组码为准）
        if ev.setup_phase && ev.to == "DECK" && ev.from == "CREATED" && !az_copy {
            return;
        }
        // 回溯的逆向区移动（B2-06）：撤销第一次结算记下的抽牌 / 阵亡，不当成洗入
        let rewind_undo = self.rewind_undo_zone(&ev, from_mine);
        // 本局洗入牌库（T-24：按目标牌库的控制者归边；B2-07：按「块 × 牌库主人」计次）
        if !self.bg.bg_mode
            && !rewind_undo
            && ev.to == "DECK"
            && ev.from != "DECK"
            && !ev.setup_phase
            && !ev.during_mulligan
            && !ev.synthesized_snapshot
            && ev.controller > 0
            && self.shuffle_counts_once(&ev)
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

        // 越时因果打出：反转打出方牌库的位置情报（R12 L4a；须先于 note_my_play 登记 turn_played）
        self.note_deck_reverse_play(&ev);
        // 本回合连击牌（R12）：在流水线把这张登进 `turn_played` 之前判回溯重放
        self.note_combo_play_this_turn(&ev);
        // 以恰好 2 费打出的牌：打出者自己 PLAY 块里第一条区移动带的实付
        self.note_two_mana_play(&ev);

        // ---- ZONE_PIPELINE ----
        self.apply_deck_zone(&ev, from_mine, az_copy);
        self.apply_hand_zone(&ev, from_mine);
        if ev.card_type == Some("ENCHANTMENT") && ev.to == "GRAVEYARD" {
            self.detach_enchant(ev.entity_id);
        }
        // FULL_ENTITY 可能先发 ZONE_POSITION 再发 zone；离手/进场则丢掉站位
        if ev.to != "HAND" {
            self.cs.entity_pos.shift_remove(&ev.entity_id);
        }
        self.apply_dest_zone(&ev, mine, from_mine, az_copy);
        self.apply_secrets_zone(&ev);
        // 墓地收集（双方）
        if ev.to == "GRAVEYARD" && !ev.card_id.is_empty() {
            self.collect_grave(mine, &ev);
            self.note_grave_entity_card(&ev);
        }
        // 场上持续物：武器 / 任务 / 地标（双方）
        self.track_effects_zone(&ev);
        // 重连重放补过卡号时，按补后的卡号重建一份交给战棋实现
        let rebuilt = replayed_card_id.is_some().then(|| zone_event_of(&ev));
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
        self.track_minions_in_play(&ev);
        // 在场英雄技能实体（月亮的祝福读它的 COST，G1-L1b-1）
        self.track_hero_power_zone(&ev);
        // ---- pipeline 结束 ----
        // 第十二轮第 3 / 5 项：块发起实体与 PLAY 目标实体的消费（囤积者 / 挖掘工 / 变异体，`block_source.rs`）
        self.note_block_source_zone(&ev);
        // WP-1C：奥秘职业 / 锁定清理、无面谜团记录、预备标记清理；Kindred 种族 / 学派
        self.note_secret_zone(&ev);
        self.note_kindred_play(&ev, from_mine);
        self.note_mother_zone(&ev);
        if ev.from == "HAND" {
            self.cs
                .history
                .my_hand_enter_turn
                .shift_remove(&ev.entity_id);
            self.cs.entity_cost.shift_remove(&ev.entity_id);
        }
        // 任务进度缓存只对仍在局内的实体有意义（T-21）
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
        self.cs.forget_keywords(entity_id);
        self.cs.entity_cost.shift_remove(&entity_id);
        self.cs.opp_hand_cost_delta.shift_remove(&entity_id);
        self.cs.opp_hand_cost_unknown.shift_remove(&entity_id);
        self.cs.hand_attack.shift_remove(&entity_id);
        self.cs.assembled.shift_remove(&entity_id);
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
        self.forget_transformed_entity(entity_id, owner_mine, in_deck);
        self.forget_q8_entity(entity_id, true);
    }

    /// 重连快照重新定义实体时不打印值为 0 的标签：断线期间失去的关键词与手牌攻击只能整体作废，
    /// 由区移动之后补发的标签重建。公开实体没给的关键词是未知的，也不回落到牌面；
    /// 未公开实体（无 cardId）的标签本就不可见，缺席不说明什么。
    fn forget_snapshot_redefined_state(&mut self, entity_id: i64, card_id: &str) {
        self.cs.hand_attack.shift_remove(&entity_id);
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

    /// 缺失动作检查点的旧输入只对明确的 GAME_RESET 区移动做有限回退。
    /// 单个标签没有结束边界，不得据此抑制整回合的正常动作。
    /// `deck_reverse.rs` 的回溯判定也走这里，不另抄一份（G3-C2）。
    pub(super) fn rewinding(&self, ev: &ZoneEv<'_>) -> bool {
        ev.block_ctx.in_game_reset
    }

    /// 回溯窗口里的逆向区移动：本回合抽到的牌回库 → 撤销那次抽牌；本回合进墓地的牌离开墓地 →
    /// 撤销墓地条目（与阵亡计数）。返回是否撤销了（撤销了的这次移动不再算洗入）。
    /// 没有回溯边界时什么都不做——正常对局里墓地的牌被复活仍算死过。
    fn rewind_undo_zone(&mut self, ev: &ZoneEv<'_>, from_mine: bool) -> bool {
        if self.bg.bg_mode || !self.rewinding(ev) {
            return false;
        }
        if ev.from == "HAND" && ev.to == "DECK" && self.cs.turn_drawn.shift_remove(&ev.entity_id) {
            let (all, turn) = if from_mine {
                (
                    &mut self.cs.history.cards_drawn.mine,
                    &mut self.cs.cards_drawn_this_turn.mine,
                )
            } else {
                (
                    &mut self.cs.history.cards_drawn.opp,
                    &mut self.cs.cards_drawn_this_turn.opp,
                )
            };
            *all = (*all - 1).max(0);
            *turn = (*turn - 1).max(0);
            return true;
        }
        if ev.from == "GRAVEYARD" && ev.to != "GRAVEYARD" {
            if let Some(rec) = self.cs.turn_graved.shift_remove(&ev.entity_id) {
                let map = if rec.mine {
                    &mut self.cs.history.grave.mine
                } else {
                    &mut self.cs.history.grave.opp
                };
                if let Some(g) = map.get_mut(&rec.key) {
                    g.count -= 1;
                    if let Some(turns) = g.died_turns.as_mut() {
                        turns.pop();
                    }
                    if g.count <= 0 {
                        map.shift_remove(&rec.key);
                    }
                }
                if rec.minion_died {
                    let (all, turn) = if rec.mine {
                        (
                            &mut self.cs.history.minions_died.mine,
                            &mut self.cs.minions_died_this_turn.mine,
                        )
                    } else {
                        (
                            &mut self.cs.history.minions_died.opp,
                            &mut self.cs.minions_died_this_turn.opp,
                        )
                    };
                    *all = (*all - 1).max(0);
                    *turn = (*turn - 1).max(0);
                }
                return true;
            }
        }
        false
    }

    /// 回溯窗口里同一实体的第二次打出 / 抽到（B2-06）：重放不是新的动作。
    /// 不在窗口里时只登记，返回 false。
    fn rewind_replayed(&mut self, ev: &ZoneEv<'_>, played: bool) -> bool {
        let seen = if played {
            &mut self.cs.turn_played
        } else {
            &mut self.cs.turn_drawn
        };
        let fresh = seen.insert(ev.entity_id);
        !fresh && self.rewinding(ev)
    }

    /// 这次进牌库的移动是否算一次「洗入」（B2-07）。
    ///
    /// 游戏的「洗入次数」按**次**计（Knockback / Underbrush Tracker / Lie in Wait 都写 each time；
    /// Academic Espionage 洗入 10 张算 1 次），日志里「同一次效果」就是同一个块：同一块洗进
    /// 同一副牌库的 N 张只算一次。只统计牌库主人自己发起的洗入——我方把炸弹洗进对手牌库，
    /// 不算对手「洗入过」。块发起方未知（GameEntity 发起 / 解析不出）时不排除，只做块内去重。
    /// 不在任何块里的移动逐张计。
    ///
    /// 交易（DECK_ACTION 块，牌库主人发起）与开局效果仍各计一次：游戏口径未证（⏳ 真机）。
    fn shuffle_counts_once(&mut self, ev: &ZoneEv<'_>) -> bool {
        let Some(seq) = ev.block_ctx.block_seq else {
            return true;
        };
        let initiator = ev.block_ctx.block_controller;
        if initiator > 0 && initiator != ev.controller {
            return false;
        }
        self.cs.shuffle_blocks.insert((seq, ev.controller))
    }

    /// 战棋会话字段是否仍需维护（TS `bgEnvOpen`）。
    fn bg_env_open(&self) -> bool {
        self.bg.bg_mode || self.cs.meta.game_type.is_none()
    }

    /// 去向方结算（pipeline 第 3 步；TS `applyDestZone`）。
    fn apply_dest_zone(&mut self, ev: &ZoneEv<'_>, mine: bool, from_mine: bool, az_copy: bool) {
        if mine {
            self.apply_my_dest_zone(ev, from_mine, az_copy);
        } else {
            self.apply_opp_dest_zone(ev, from_mine);
        }
    }

    /// TS `noteOpeningCoinPlayIfDue`（T-19）。
    fn note_opening_coin_play_if_due(&mut self) {
        if self.bg.bg_mode || !self.cs.game.in_game || self.cs.game.turn > 1 {
            return;
        }
        self.note_opening_coin_play();
    }

    /* ═══════════ 重连快照重放（IR2-I2-02 / I2-04） ═══════════ */

    /// 客户端内重连（L2）：快照重放开始前，把「在场 / 在手」集合整体移进
    /// [`ReconnectBoardReplay`]（见该类型的文档）。
    ///
    /// 类型未知的在场实体没有可还原的内容，直接清掉：重放命中时由管线第 7 步重新登记。
    /// 手牌保留实体与已知身份作基线——重放的 `CREATED→HAND` 由管线重新登记（CR-45 的入手回合 /
    /// 获得标记另有 replay 表）。
    ///
    /// 快照按当前状态重新定义实体，值为 0 的标签不打印，断线期间失去的状态不会以 0 出现：
    /// 英雄血甲与攻击、场上随从的攻击 / 血量 / 伤害、武器攻击在这里清空，由快照里定义的标签重建
    /// （它们先于区移动到达），快照没给的保持未知；
    /// 实体关键词、场上随从的关键词位与手牌攻击在各自的重放区移动处清空（`on_zone`），由区移动
    /// 之后补发的标签重建。解析器已在快照前重置，此前未封口的打出不会再封口。
    ///
    /// 战棋局不做：战棋会话按 L2 原样保留、由战棋包自己维护（阶段切换时按场上 + 手牌重算随从池，
    /// 这里清掉手牌会让重放前那一拍算少），追踪器这几张在场表在战棋局也不上屏；战棋侧
    /// `bg_my_play_minions` 的同类幽灵见报告（战斗期副本语义待真实日志）。
    pub(super) fn begin_reconnect_board_replay(&mut self) {
        self.abandon_unsealed_plays();
        if self.bg.bg_mode {
            return;
        }
        let cs = &mut self.cs;
        cs.two_mana_payers.clear();
        cs.two_mana_payment_order.clear();
        cs.hero_vitals.clear();
        cs.hero_atk.clear();
        cs.board.clear();
        cs.weapon_atk.clear();
        let hand = std::mem::take(&mut cs.my_hand);
        cs.reconnect_board_replay = ReconnectBoardReplay {
            minions: std::mem::take(&mut cs.minions_in_play),
            secrets: std::mem::take(&mut cs.active_secrets),
            secret_creators: std::mem::take(&mut cs.secret_creators),
            opp_known_secrets: std::mem::take(&mut cs.opp_known_secrets),
            secret_classes: std::mem::take(&mut cs.secret_classes),
            secret_locked: std::mem::take(&mut cs.secret_locked),
            my_secret_cards: std::mem::take(&mut cs.my_secret_cards),
            effects: std::mem::take(&mut cs.effects),
            hand_baseline: Some(hand),
        };
        cs.unknown_type_in_play.clear();
        cs.board_positions.clear();
    }

    /// 区移动入口的重放钩子（pipeline 之前）：合成快照的 `CREATED→<区>` 命中基线即按重放给出的区
    /// 还原或补记；第一条非快照的区移动到达时收尾，未命中的整体丢弃（断线期间离场的实体不留幽灵）。
    ///
    /// 还原放在 pipeline 之前：后续步骤看到的是「已在场」——场序（`seq`）、奥秘排除集
    /// （`apply_secrets_zone` 的 CR-45 分支）、持续物状态都沿用断线前的。
    ///
    /// 隐藏实体按已知来源补出卡号时返回补出的卡号，这次区移动之后的步骤都按它走。
    fn apply_reconnect_replay(&mut self, ev: &ZoneEv<'_>, mine: bool) -> Option<String> {
        if !ev.synthesized_snapshot {
            if !self.cs.reconnect_board_replay.is_idle() {
                self.finish_reconnect_board_replay();
            }
            return None;
        }
        if ev.from != "CREATED" {
            return None;
        }
        let (drawn_from_my_deck, replayed_card_id) = self.reconcile_replayed_deck(ev, mine);
        let ev = &ZoneEv {
            card_id: replayed_card_id.as_deref().unwrap_or(ev.card_id),
            ..*ev
        };
        let eid = ev.entity_id;
        let replay = &mut self.cs.reconnect_board_replay;
        let minion = replay.minions.shift_remove(&eid);
        let effect = replay.effects.shift_remove(&eid);
        let in_hand_before = replay.hand_baseline.as_ref().map(|b| b.contains_key(&eid));
        if ev.to == "SECRET" {
            self.restore_replayed_secret(eid);
        } else {
            self.drop_replayed_secret(eid);
        }
        // 任务与持续法术在 SECRET 区，武器 / 地标 / 玩家附魔在 PLAY 区。
        let effect_in_play = effect
            .as_ref()
            .is_some_and(|e| !matches!(e.kind, EffectKind::Quest | EffectKind::Objective));
        let effect_stays = effect.as_ref().is_some_and(|e| {
            if matches!(e.kind, EffectKind::Quest | EffectKind::Objective) {
                ev.to == "SECRET"
            } else {
                ev.to == "PLAY"
            }
        });
        let minion_stays = minion.is_some() && ev.to == "PLAY";
        let left_play = (minion.is_some() && !minion_stays) || (effect_in_play && !effect_stays);
        if !self.bg.bg_mode && ev.to == "GRAVEYARD" {
            // 断线期间阵亡：原在场的随从 / 武器（地标离场不算「阵亡」，collect_grave 也不收）
            let dead = minion.as_ref().map(|m| m.card_id.clone()).or_else(|| {
                effect
                    .as_ref()
                    .filter(|e| e.kind == EffectKind::Weapon)
                    .map(|e| e.card_id.clone())
            });
            if let Some(card_id) = dead {
                self.note_died_while_disconnected(ev, mine, &card_id);
            }
        }
        if left_play {
            self.clear_constructed_board_combat(eid);
            self.cs.weapon_atk.shift_remove(&eid);
        }
        if let Some(rec) = minion.filter(|_| minion_stays) {
            self.cs.minions_in_play.insert(eid, rec);
        }
        if let Some(mut e) = effect.filter(|_| effect_stays) {
            if matches!(e.kind, EffectKind::Weapon | EffectKind::Location) {
                e.durability = None;
                e.damage = None;
                e.atk = None;
                e.cooldown = None;
            }
            self.cs.effects.insert(eid, e);
        }
        if mine && !self.bg.bg_mode && ev.to == "HAND" && in_hand_before == Some(false) {
            self.note_drawn_while_disconnected(ev, drawn_from_my_deck);
        }
        replayed_card_id
    }

    /// 重放命中一个断线前在场的奥秘：排除集 / 来源 / 已知身份 / 职业 / 锁定一并回填。
    fn restore_replayed_secret(&mut self, eid: i64) {
        let replay = &mut self.cs.reconnect_board_replay;
        let elims = replay.secrets.shift_remove(&eid);
        let creator = replay.secret_creators.shift_remove(&eid);
        let known = replay.opp_known_secrets.shift_remove(&eid);
        let class = replay.secret_classes.shift_remove(&eid);
        let locked = replay.secret_locked.shift_remove(&eid);
        let mine = replay.my_secret_cards.shift_remove(&eid);
        if let Some(set) = elims {
            self.cs.active_secrets.insert(eid, set);
        }
        if let Some(c) = creator {
            self.cs.secret_creators.insert(eid, c);
        }
        if let Some(k) = known {
            self.cs.opp_known_secrets.insert(eid, k);
        }
        if let Some(c) = class {
            self.cs.secret_classes.insert(eid, c);
        }
        if locked {
            self.cs.secret_locked.insert(eid);
        }
        if let Some(c) = mine {
            self.cs.my_secret_cards.insert(eid, c);
        }
    }

    /// 重放给出的区不是 SECRET：这个奥秘断线期间已离场（触发 / 被摧毁），基线里的一切都作废。
    fn drop_replayed_secret(&mut self, eid: i64) {
        let replay = &mut self.cs.reconnect_board_replay;
        replay.secrets.shift_remove(&eid);
        replay.secret_creators.shift_remove(&eid);
        replay.opp_known_secrets.shift_remove(&eid);
        replay.secret_classes.shift_remove(&eid);
        replay.secret_locked.shift_remove(&eid);
        replay.my_secret_cards.shift_remove(&eid);
    }

    /// 快照重放结束：没被命中的基线就是断线期间离场的实体，整体丢弃（随从 / 武器的战斗状态一并清）。
    ///
    /// 快照里根本没重放的随从（墓地实体若不在快照里，⏳ 真实客户端内重连日志待证）无从判断是阵亡、
    /// 回手还是被移出游戏，只丢不补记墓地。
    fn finish_reconnect_board_replay(&mut self) {
        let replay = std::mem::take(&mut self.cs.reconnect_board_replay);
        for eid in replay.minions.keys().chain(replay.effects.keys()) {
            self.clear_constructed_board_combat(*eid);
            self.cs.weapon_atk.shift_remove(eid);
        }
    }

    /// 断线期间阵亡（IR2-I2-02）：原在场、快照重放成 `CREATED→GRAVEYARD` 的随从 / 武器，按
    /// `PLAY→GRAVEYARD` 补记墓地（`died`）与全局阵亡数。
    ///
    /// 回合不可考：墓地的死亡回合记成重连所在回合，「本回合阵亡」不补；也不触发奥秘——断线期间的
    /// 动作不是本方能观察到的动作边界。管线第 5 步看到的仍是 `from = CREATED`，不会重复记。
    fn note_died_while_disconnected(&mut self, ev: &ZoneEv<'_>, mine: bool, card_id: &str) {
        let dead = ZoneEv {
            from: "PLAY",
            card_id: if ev.card_id.is_empty() {
                card_id
            } else {
                ev.card_id
            },
            ..*ev
        };
        if dead.card_id.is_empty() {
            return;
        }
        self.collect_grave(mine, &dead);
        if self.card_type_alias(dead.card_id).as_deref() == Some("MINION") {
            if mine {
                self.cs.history.minions_died.mine += 1;
            } else {
                self.cs.history.minions_died.opp += 1;
            }
        }
    }

    /// 按已观察到的旧牌库来源结算一次离库；身份未知的原始牌继续挂账。
    /// 生成牌的空来源代表「?」桶，无需猜初始卡组的哪一行。
    fn settle_deck_exit(&mut self, entity_id: i64, mine: bool, revealed_id: &str) -> bool {
        if self.deck_debited(mine).contains(&entity_id) {
            return false;
        }
        let origin = self.deck_origins(mine).get(&entity_id).cloned();
        let generated = self.deck_generated(mine).contains(&entity_id);
        let card_id = origin
            .as_deref()
            .filter(|id| !id.is_empty())
            .unwrap_or(revealed_id);
        if card_id.is_empty() && !generated {
            return false;
        }
        if mine {
            let debit_id = if generated && origin.as_deref() == Some("") {
                ""
            } else {
                card_id
            };
            self.debit_my_deck_card(entity_id, debit_id);
        } else if !generated {
            self.opp_dec_remaining(card_id);
        }
        if origin.as_ref().is_none_or(String::is_empty) && !revealed_id.is_empty() {
            self.deck_origins_mut(mine)
                .insert(entity_id, revealed_id.to_string());
        }
        self.deck_debited_mut(mine).insert(entity_id);
        if self
            .cs
            .pending_deck_exit
            .get(&entity_id)
            .is_some_and(|p| p.mine == mine)
        {
            self.cs.pending_deck_exit.shift_remove(&entity_id);
        }
        self.drop_deck_known(entity_id);
        true
    }

    /// FULL_ENTITY 的当前区域没有旧区域：只用既有来源对齐牌库，不推测未观察的打出 / 阵亡。
    /// 返回是否确认从我方牌库离开，用于既有「断线期间入手」抽牌口径；隐藏实体按已知来源补出卡号时
    /// 一并返回补出的卡号。
    fn reconcile_replayed_deck(&mut self, ev: &ZoneEv<'_>, mine: bool) -> (bool, Option<String>) {
        if self.bg.bg_mode {
            return (false, None);
        }
        let eid = ev.entity_id;
        for side in [true, false] {
            let known = if side {
                self.cs.history.deck_known.mine.get(&eid)
            } else {
                self.cs.history.deck_known.opp.get(&eid)
            };
            if (!side || self.cs.reconnect_board_replay.hand_baseline.is_some())
                && !self.deck_origins(side).contains_key(&eid)
            {
                if let Some(card_id) = known.map(|r| r.card_id.clone()) {
                    self.deck_origins_mut(side).insert(eid, card_id);
                }
            }
        }
        let mut replayed_card_id = None;
        if ev.card_id.is_empty() {
            let prior_owner = [mine, !mine].into_iter().find(|side| {
                self.deck_origins(*side).contains_key(&eid)
                    && !self.deck_debited(*side).contains(&eid)
            });
            let known_hand = self
                .cs
                .reconnect_board_replay
                .hand_baseline
                .as_ref()
                .and_then(|hand| hand.get(&eid))
                .or_else(|| {
                    self.cs
                        .reconnect_my_hand_gained_replay
                        .get(&eid)
                        .map(|r| &r.card_id)
                })
                .or_else(|| {
                    self.cs
                        .reconnect_opp_hand_replay
                        .get(&eid)
                        .and_then(|r| r.card_id.as_ref())
                });
            let known = known_hand
                .filter(|id| !id.is_empty())
                .or_else(|| {
                    self.cs
                        .reconnect_board_replay
                        .minions
                        .get(&eid)
                        .map(|r| &r.card_id)
                        .filter(|id| !id.is_empty())
                })
                .or_else(|| {
                    self.cs
                        .reconnect_board_replay
                        .effects
                        .get(&eid)
                        .map(|r| &r.card_id)
                        .filter(|id| !id.is_empty())
                })
                .or_else(|| {
                    prior_owner
                        .and_then(|side| self.deck_origins(side).get(&eid))
                        .filter(|id| !id.is_empty())
                })
                .or_else(|| {
                    self.deck_origins(mine)
                        .get(&eid)
                        .filter(|id| !id.is_empty())
                });
            replayed_card_id = known.cloned();
        }
        let card_id = replayed_card_id.as_deref().unwrap_or(ev.card_id);
        if mine
            && ev.to == "HAND"
            && !card_id.is_empty()
            && !self.original_deck_entity(eid, true)
            && self.cs.reconnect_opp_hand_replay.contains_key(&eid)
        {
            self.cs.my_hand_gained.insert(
                eid,
                HandGained {
                    card_id: card_id.to_owned(),
                    foreign: false,
                },
            );
        }
        let mut from_my_deck = false;
        for side in [true, false] {
            let Some(origin) = self.deck_origins(side).get(&eid).cloned() else {
                continue;
            };
            if self.deck_debited(side).contains(&eid) {
                continue;
            }
            let stays_in_deck = side == mine && ev.to == "DECK";
            let changed_in_deck = stays_in_deck
                && !card_id.is_empty()
                && origin != card_id
                && (!origin.is_empty() || self.deck_generated(side).contains(&eid));
            if stays_in_deck && !changed_in_deck {
                continue;
            }
            let original = self.original_deck_entity(eid, side);
            let settled = self.settle_deck_exit(eid, side, card_id);
            from_my_deck |= side && settled;
            if changed_in_deck && original {
                if side {
                    self.cs.deck_model_tainted.mine = true;
                } else {
                    self.cs.deck_model_tainted.opp = true;
                }
                self.deck_generated_mut(side).insert(eid);
            }
        }
        // 已在手 / 场上的他方来源也可能回到本方库；来源分类不依赖旧离库账是否已结算。
        if ev.to == "DECK"
            && self.deck_origins(!mine).contains_key(&eid)
            && !self.original_deck_entity(eid, mine)
        {
            self.deck_generated_mut(mine).insert(eid);
        }
        (from_my_deck, replayed_card_id)
    }

    /// 重连的新入手牌：确认旧我方库来源时保留其抽牌口径；无来源时沿用无 creator 的推断。
    /// 对手来源不能扣我方同名牌。只补全局抽牌，不补未知回合或触发奥秘。
    fn note_drawn_while_disconnected(&mut self, ev: &ZoneEv<'_>, from_my_deck: bool) {
        let eid = ev.entity_id;
        if from_my_deck {
            self.cs.history.cards_drawn.mine += 1;
            return;
        }
        if ev.card_id.is_empty()
            || ev.creator_card_id.is_some()
            || ev.creator_dbf_id.is_some()
            || self.cs.my_deck_debited.contains(&eid)
            || self.cs.history.opp_deck_origin.contains_key(&eid)
            || self.cs.reconnect_opp_hand_replay.contains_key(&eid)
        {
            return;
        }
        if self.settle_deck_exit(eid, true, ev.card_id) {
            self.cs.history.cards_drawn.mine += 1;
        }
    }

    /* ═══════════ controlChange ═══════════ */

    /// TS `onControlChange`。
    fn on_control_change(
        &mut self,
        entity_id: i64,
        card_id: &str,
        from_controller: i64,
        to_controller: i64,
        zone: &str,
    ) {
        for controller in [from_controller, to_controller] {
            self.note_origin_controller(entity_id, controller);
        }
        let to_me = to_controller == self.cs.my_player_id;
        let from_me = from_controller == self.cs.my_player_id;
        match zone {
            "HAND" => {
                if to_me {
                    // 对手手牌被偷/换到我手
                    self.cs.opp_hand.shift_remove(&entity_id);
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
                            turn: self.cs.game.turn,
                            origin: OppHandOrigin::Created,
                            opening_coin: false,
                            card_id: (!card_id.is_empty()).then(|| card_id.to_owned()),
                            creator_card_id: None,
                        },
                    );
                    self.cs.history.stolen_hand.insert(entity_id);
                }
            }
            "DECK" => {
                if from_me == to_me {
                    return;
                }
                self.settle_deck_exit(entity_id, from_me, card_id);
                if !self.original_deck_entity(entity_id, to_me) {
                    self.deck_generated_mut(to_me).insert(entity_id);
                }
                self.record_deck_entry(entity_id, card_id, false, to_me);
            }
            "PLAY" => {
                // 精神控制类：场上持续物换边；随从计数跟随新控制者
                if let Some(eff) = self.cs.effects.get_mut(&entity_id) {
                    eff.controller = to_controller;
                }
                if let Some(minion) = self.cs.minions_in_play.get_mut(&entity_id) {
                    minion.controller = to_controller;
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

    /// `onControlChange` 的 `zone === 'PLAY'` 分支里的战棋部分。
    ///
    /// TS 里这段直接写 `bg.bgDuoBoardBuf` / `bg.bgMyPlayMinions` 等（构筑侧直接改战棋会话，
    /// 见 [`super::bg_api`] 模块文档），Rust 侧照搬。
    fn bg_control_change_play(
        &mut self,
        entity_id: i64,
        card_id: &str,
        from_me: bool,
        to_me: bool,
        to_controller: i64,
    ) {
        let is_duo = crate::game_type::is_battlegrounds_duo(self.cs.meta.game_type.as_deref());
        let mine_before_move = self.bg.bg_my_play_minions.get(&entity_id).cloned();
        if self.bg.bg_board_collecting && is_duo {
            let mut moved = None;
            for board in self.bg.bg_duo_board_buf.values_mut() {
                if let Some(card) = board.get(&entity_id) {
                    moved = Some(card.clone());
                }
                board.shift_remove(&entity_id);
            }
            if moved.is_none() && from_me {
                if let Some(mine) = self.bg.bg_my_play_minions.get(&entity_id).cloned() {
                    moved = Some(self.with_bg_ctx(|ops, ctx| {
                        ops.make_bg_board_card(ctx, entity_id, &mine.card_id, &mine.name, mine.cost)
                    }));
                }
            }
            if let (Some(moved), true) = (moved, to_controller > 0) {
                self.bg
                    .bg_duo_board_buf
                    .entry(to_controller)
                    .or_default()
                    .insert(entity_id, moved);
                self.bg.bg_duo_observed_pids.insert(to_controller);
            }
        }
        if to_me {
            let card = self.cards.get(card_id);
            let is_minion = self.cs.minions_in_play.contains_key(&entity_id)
                || card.and_then(|c| c.card_type.as_deref()) == Some("MINION");
            if is_minion {
                let (name, cost) =
                    card.map_or_else(|| (card_id.to_string(), 0), |c| (c.name.clone(), c.cost));
                self.bg.bg_my_play_minions.insert(
                    entity_id,
                    super::session::BgPlayMinion {
                        card_id: card_id.to_string(),
                        name,
                        cost,
                    },
                );
            }
            self.bg.bg_board_buf.shift_remove(&entity_id);
            if self.bg.bg_board_collecting && !self.bg.bg_board_frozen {
                self.with_bg_ctx(|ops, ctx| ops.attach_bg_board_live(ctx));
            }
        } else if from_me {
            self.bg.bg_my_play_minions.shift_remove(&entity_id);
            let live = !is_duo
                && self.bg.bg_board_collecting
                && !self.bg.bg_board_frozen
                && to_controller > 0;
            if let (true, Some(m)) = (live, mine_before_move) {
                if self.bg.bg_board_owner_pid == 0 {
                    self.bg.bg_board_owner_pid = to_controller;
                }
                let card = self.with_bg_ctx(|ops, ctx| {
                    ops.make_bg_board_card(ctx, entity_id, &m.card_id, &m.name, m.cost)
                });
                self.bg.bg_board_buf.insert(entity_id, card);
                self.with_bg_ctx(|ops, ctx| ops.attach_bg_board_live(ctx));
            }
        }
        if self.bg.bg_board_collecting && !self.bg.bg_board_frozen {
            self.with_bg_ctx(|ops, ctx| ops.snapshot_my_combat_board(ctx));
        }
        self.with_bg_ctx(|ops, ctx| ops.refresh_bg_triples_near(ctx));
    }

    /* ═══════════ creatorUpdate ═══════════ */

    /// TS `onCreatorUpdate`。
    fn on_creator_update(
        &mut self,
        entity_id: i64,
        controller: i64,
        zone: &str,
        creator_card_id: Option<&str>,
        creator_dbf_id: Option<i64>,
    ) {
        let cc = creator_card_id
            .map(str::to_owned)
            .or_else(|| creator_dbf_id.and_then(|d| self.card_id_of_dbf(d)));
        let Some(cc) = cc else { return };
        // 已在我方牌库里的实体补到创建者（IR-A2-06-r1：已知洗入牌的逐张来源）
        if zone == "DECK" {
            self.note_my_deck_creator(entity_id, controller, Some(cc.as_str()), None);
        }
        if let Some(rec) = self.cs.opp_hand.get_mut(&entity_id) {
            if rec.creator_card_id.is_none() {
                rec.creator_card_id = Some(cc.clone());
            }
        }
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
        {
            self.cs.secret_creators.insert(entity_id, cc);
        }
    }

    /* ═══════════ entityTag ═══════════ */

    fn note_hand_and_keyword_tag(&mut self, ev: &TagEv<'_>) -> bool {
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
            let keywords = self.cs.entity_keywords.entry(ev.entity_id).or_default();
            if ev.tag == "SILENCED" && ev.value > 0 {
                keywords.retain(|tag, _| tag == "FROZEN");
            }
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
        false
    }

    fn note_entity_cost(&mut self, ev: &TagEv<'_>) {
        if !self.bg.bg_mode && ev.zone == Some("DECK") && ev.controller > 0 {
            // FULL_ENTITY may supply identity and COST without a separate Reveal.
            self.note_deck_known(
                ev.entity_id,
                ev.controller,
                ev.card_id,
                DeckKnownSource::Reveal,
                None,
            );
        }
        if ev.value >= 0 {
            self.cs.entity_cost.insert(ev.entity_id, ev.value);
        } else {
            self.cs.entity_cost.shift_remove(&ev.entity_id);
        }
    }

    /// TS `onEntityTag`。`raw` 是 `ev` 借自的那条事件，原样交给战棋实现。
    fn on_entity_tag(&mut self, raw: &PowerEvent, ev: TagEv<'_>) {
        self.note_two_mana_cancel(
            &ev,
            matches!(
                raw,
                PowerEvent::EntityTag {
                    pending_two_mana_cancelled: true,
                    ..
                }
            ),
        );
        if self.note_hand_and_keyword_tag(&ev) {
            return;
        }
        // WP-1C：奥秘职业 / 锁定、反制、预备（见 `super::secrets`）
        if self.on_secret_entity_tag(&ev) {
            return;
        }
        if ev.tag == "EXHAUSTED" {
            // D5 的「本回合已用」镜像（`bgHeroPowerByPid[].exhausted`）只喂战斗模拟，
            // 随模拟一起不移植（见 `crate::bg` 模块文档的「被砍掉的模拟相关成员」）。
            // 这一支仍要 `return`：EXHAUSTED 不进后面的标签流水线（与 TS 同）。
            return;
        }
        if ev.tag == "ZONE_POSITION" {
            self.note_zone_position_tag(&ev);
            return;
        }
        if ev.tag == "COPIED_FROM_ENTITY_ID" || ev.tag == "LINKED_ENTITY" {
            if ev.zone == Some("DECK") && ev.value > 0 {
                let card_id = if ev.card_id.is_empty() {
                    self.known_card_id_of_entity(ev.value)
                } else {
                    ev.card_id.to_owned()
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
            return;
        }
        if ev.tag == "PREMIUM" {
            if ev.value > 0 {
                self.bg.bg_premium_entities.insert(ev.entity_id);
            } else {
                self.bg.bg_premium_entities.shift_remove(&ev.entity_id);
            }
            if self.bg.bg_mode {
                self.with_bg_ctx(|ops, ctx| ops.refresh_bg_pool_holding(ctx));
            }
            return;
        }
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
            self.note_entity_cost(&ev);
        }
        if !self.bg.bg_mode {
            self.apply_constructed_board_tag(&ev);
        }
        if ev.tag == "FORGED" {
            if ev.value > 0 {
                self.cs.forged_entities.insert(ev.entity_id);
            } else {
                self.cs.forged_entities.shift_remove(&ev.entity_id);
            }
        }
        if ev.tag == "NUM_TURNS_IN_HAND" {
            if ev.value > 0 {
                self.cs.turns_in_hand.insert(ev.entity_id, ev.value);
            } else {
                self.cs.turns_in_hand.shift_remove(&ev.entity_id);
            }
        }
        // 两张表只记正值；0 与作废的观测（H-151 的 −1）都清掉该实体的记录，作废另记进 `script_data_invalid`
        // （效果进度据此回「不知道」而不是 0），下一次正常观测即移除
        if ev.tag == "TAG_SCRIPT_DATA_NUM_1" {
            match script_num(&ev).filter(|n| *n > 0) {
                Some(n) => {
                    self.cs.script_data_num1.insert(ev.entity_id, n);
                }
                None => {
                    self.cs.script_data_num1.shift_remove(&ev.entity_id);
                }
            }
            self.note_script_data_validity(&ev);
            self.note_abyssal_curse_value(&ev);
            self.note_script_data_counters(&ev);
        }
        if ev.tag == "TAG_SCRIPT_DATA_NUM_2" {
            match script_num(&ev).filter(|n| *n > 0) {
                Some(n) => {
                    self.cs.script_data_num2.insert(ev.entity_id, n);
                }
                None => {
                    self.cs.script_data_num2.shift_remove(&ev.entity_id);
                }
            }
            self.note_script_data_validity(&ev);
            self.note_script_data_counters(&ev);
        }
        self.note_q8_history_tag(&ev);
        self.note_entity_link_tags(&ev);
        self.note_alt_card_text(&ev);
        self.note_late_entity_tags(raw, &ev);
    }

    fn note_zone_position_tag(&mut self, ev: &TagEv<'_>) {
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
            if self.bg.bg_board_collecting && self.bg.bg_board_buf.contains_key(&ev.entity_id) {
                self.with_bg_ctx(|ops, ctx| ops.attach_bg_board_live(ctx));
            }
        }
        // 牌库内的位置变化（挖掘置底 / 「置于牌库顶」）：位置即情报（L4）
        if ev.zone == Some("DECK") {
            self.note_deck_position(ev.entity_id, ev.controller, ev.value, ev.card_id);
        }
        // 场上随从的站位不入表
        if !self.cs.minions_in_play.contains_key(&ev.entity_id) {
            self.cs.entity_pos.insert(ev.entity_id, ev.value);
        }
    }

    fn note_late_entity_tags(&mut self, raw: &PowerEvent, ev: &TagEv<'_>) {
        if ev.tag == "TITAN_ABILITY_USED_1" {
            self.cs.titan_used1.insert(ev.entity_id, ev.value);
        }
        if ev.tag == "TITAN_ABILITY_USED_2" {
            self.cs.titan_used2.insert(ev.entity_id, ev.value);
        }
        if ev.tag == "TITAN_ABILITY_USED_3" {
            self.cs.titan_used3.insert(ev.entity_id, ev.value);
        }
        // F1-01：古神第 4 项技能（1–3 与泰坦同一组标签，解析器已统一成泰坦旧名）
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

    /* ═══════════ playerTag / discover / attack / damage / counts ═══════════ */

    /// TS `onPlayerTag`。
    fn on_player_tag(&mut self, player_id: i64, tag: &str, value: i64) {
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
        // F1-01：四个 CTHUN_ABILITYn_USED 并成按位记的「已触发种类」（0 值不清位，同兆示口径）
        let value =
            if self.rules.player_counter_tag(tag) == Some(PlayerCounterTagKind::CthunAbilities) {
                let prev = self
                    .cs
                    .cthun_abilities
                    .get(&player_id)
                    .copied()
                    .unwrap_or(0);
                prev | super::counters::cthun_ability_bit(tag)
                    .filter(|_| value > 0)
                    .unwrap_or(0)
            } else {
                value
            };
        let hero_power_prev = (self.rules.player_counter_tag(tag)
            == Some(PlayerCounterTagKind::HeroPower))
        .then(|| self.cs.hero_power_used.get(&player_id).copied());
        // 兆示层数只收非零值（HDT `HeraldCounter` 同口径：清零不覆盖已兆示的层数，B2-21）
        let herald_reset =
            self.rules.player_counter_tag(tag) == Some(PlayerCounterTagKind::Herald) && value == 0;
        if let Some(field) = self.rules.player_counter_tag(tag).filter(|_| !herald_reset) {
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
            };
            if !self.bg.bg_mode && field == PlayerCounterTagKind::Corpses && value < 0 {
                slot.shift_remove(&player_id);
            } else {
                slot.insert(player_id, value);
            }
        }
        if let Some(prev) = hero_power_prev {
            self.note_hero_power_used(player_id, prev, value);
        }
        // IR-A2-02：硬币 / 激活后的临时水晶，剩余法力要把它加回来。
        if !self.bg.bg_mode {
            let state = match tag {
                "RESOURCES" => Some(&mut self.cs.mana),
                "RESOURCES_USED" => Some(&mut self.cs.mana_used),
                "TEMP_RESOURCES" => Some(&mut self.cs.temp_mana),
                _ => None,
            };
            if let Some(state) = state {
                if value < 0 {
                    state.shift_remove(&player_id);
                } else {
                    state.insert(player_id, value);
                }
            }
        }
        if tag == "CURRENT_SPELLPOWER" && !self.bg.bg_mode {
            self.cs.spell_power.insert(player_id, value);
        }
        if tag == "SPELLPOWER_DOUBLE" && !self.bg.bg_mode && value >= 0 {
            self.cs.spell_power_double.insert(player_id, value);
        }
        if tag == "LEYLINE_EFFECT_INCREASE" && !self.bg.bg_mode && player_id > 0 && value > 0 {
            self.cs.leyline_effect_increase.insert(player_id, value);
        }
        // 战棋金币 / 下回合金币 / 血宝石：由 BgOps 维护（B3-16）
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.on_bg_player_tag(ctx, player_id, tag, value));
        }
    }

    /// TS `onDiscover`。`raw` 是这几个字段借自的那条事件，原样交给战棋实现。
    fn on_discover(
        &mut self,
        raw: &PowerEvent,
        choice_id: i64,
        player_id: Option<i64>,
        source_card_id: Option<&str>,
        source_entity_id: Option<i64>,
        cards: &[DiscoverChoice],
    ) {
        let session = DiscoverSession {
            choice_id,
            player_id,
            source_card_id: source_card_id.map(str::to_owned),
            source_entity_id,
            cards: cards.to_vec(),
        };
        self.note_sideboard_offers(player_id, source_card_id, cards);
        // 我方无面谜团给出的两张（B2-03）
        self.note_faceless_offer(
            player_id,
            source_card_id,
            cards.iter().map(|c| c.card_id.clone()).collect(),
        );
        self.cs.discover = Some(session.clone());
        // 迟到的 EntitiesChosen 按 choiceId 归因（T-14）
        self.cs.recent_discovers.insert(choice_id, session);
        while self.cs.recent_discovers.len() > RECENT_DISCOVERS_MAX {
            let Some(oldest) = self.cs.recent_discovers.keys().next().copied() else {
                break;
            };
            self.cs.recent_discovers.shift_remove(&oldest);
        }
        // WP-4C：饰品 / 黑暗赠礼选择时刻登记候选（选择统计与落库）
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.on_bg_discover(ctx, raw));
        }
    }

    /// TS `onDiscoverEnd`。
    fn on_discover_end(&mut self, choice_id: Option<i64>) {
        // WP-4C：饰品 / 黑暗赠礼的选择窗口关闭
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.on_bg_discover_end(ctx, choice_id));
        }
        let current_choice = self.cs.discover.as_ref().map(|d| d.choice_id);
        // choiceId 比对（T-14）
        let d = match choice_id {
            Some(cid) if current_choice != Some(cid) => self.cs.recent_discovers.get(&cid).cloned(),
            _ => self.cs.discover.clone(),
        };
        if let Some(d) = &d {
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

    /// TS `onAttack`。
    fn on_attack(
        &mut self,
        attacker_controller: i64,
        attacker_is_hero: bool,
        target_controller: i64,
        target_is_hero: bool,
        target_has_divine_shield: Option<bool>,
    ) {
        // 战棋：战斗阶段内首攻冻结阵容；招募阶段的攻击不算开战（B3-03）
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
        // An attack starts a new root action. A spell's own inference only
        // exists once its PLAY publishes the spell's zone, after any attack
        // that the spell itself forces.
        self.settle_play_secret_elims();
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
                    ..SecretTriggerCtx::default()
                };
                self.fire_secret_trigger(SecretTrigger::AttackAny, Some(&extra), None);
                if !attacker_is_hero {
                    self.fire_secret_trigger(SecretTrigger::AttackByMinion, Some(&extra), None);
                }
                if target_is_hero {
                    self.fire_secret_trigger(SecretTrigger::AttackHero, Some(&extra), None);
                    if !attacker_is_hero {
                        self.fire_secret_trigger(
                            SecretTrigger::AttackHeroByMinion,
                            Some(&extra),
                            None,
                        );
                    }
                } else {
                    self.fire_secret_trigger(SecretTrigger::AttackMinion, Some(&extra), None);
                }
            }
        }
    }

    /// TS `onDamage`。
    fn on_damage(&mut self, ev: DamageEv) {
        // 本回合英雄受击次数（R12）
        self.note_hero_hit_this_turn(ev);
        // 己方回合内英雄受到的伤害（累计饱和：畸形日志的极值不得溢出，B1-09）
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
        // “本轮已自行确定”清算一条，用户第九轮乙；`amount` 本身含吸收量），吸收量未知就不给（U-7）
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
            self.fire_secret_trigger(
                SecretTrigger::MinionDealtDamage,
                Some(&extra),
                ev.attacker_entity_id,
            );
        }
        // 非公平游戏：我方回合对手英雄受伤（`Meta=DAMAGE` 含护甲吸收的部分，护甲被打掉也算）
        if !self.bg.bg_mode
            && self.cs.game.my_turn
            && ev.is_hero
            && ev.controller > 0
            && ev.controller != self.cs.my_player_id
        {
            if let Some(damaged) = self.cs.opp_hero_damaged_on_my_turn.as_mut() {
                *damaged = true;
            }
        }
    }

    /// 毒镖陷阱（`card-support-questions.md` 本轮已自行确定）：我方回合英雄技能使用次数上涨就是用了英雄技能。本局头一次没有旧值
    /// （零值标签不打印），缺省按 0 算；本局历史有缺口（重连等）时一律不判，快照带来的值只当基线。
    fn note_hero_power_used(&mut self, player_id: i64, prev: Option<i64>, value: i64) {
        if self.bg.bg_mode
            || player_id != self.cs.my_player_id
            || !self.cs.game.my_turn
            || self.cs.play_timeline.has_gap()
        {
            return;
        }
        if value > prev.unwrap_or(0) {
            self.begin_secret_action();
            self.fire_secret_trigger(SecretTrigger::HeroPowerUsed, None, None);
        }
    }

    /// 深渊诅咒（`card-support-questions.md` Q20，按 HDT `AbyssalCurseCounter`）：记下每个控制者的诅咒最近一次的伤害值，
    /// 诅咒离手后不清；事件上没有身份时取已知身份。观测作废（[`script_num`] 为 `None`，复审 H-151）时该控制者记成
    /// 作废标记（值 `None`，区别于「没见过」的无键）：读的一侧回「不知道」、徽章任何模式都不出，直到下一次正常观测。
    fn note_abyssal_curse_value(&mut self, ev: &TagEv<'_>) {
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
                super::rules_api::CounterTable::AbyssalCurseTokens,
                &card_id,
            )
        {
            return;
        }
        // 作废（`None`）也记下来：该控制者的值此后「不知道」，直到下一次正常观测（复审 H-151）
        self.cs
            .abyssal_curse_latest
            .insert(ev.controller, script_num(ev));
    }

    /// 计数器里按 `TAG_SCRIPT_DATA_NUM_1` / `NUM_2` 记的卡（`card-support-questions.md` Q17）：死亡之翼减费按附魔实体记、取本侧之和，
    /// 潜入葛拉卡与基尔加丹的传送门按控制者记最近一次的值，阿沙隆的完美异变按附魔实体记两格进化。事件上没有身份时取已知身份。
    /// 观测作废（[`script_num`] 为 `None`，复审 H-151）时该实体 / 控制者记成作废标记（四本账值 `None`、阿沙隆那格 −1），
    /// 不保留旧值，读的一侧据此回「不知道」。
    fn note_script_data_counters(&mut self, ev: &TagEv<'_>) {
        use super::rules_api::CounterTable as T;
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
            // 作废观测（H-151）记 −1：读侧见到任一格作废就整枚不出，下一次正常观测才恢复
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
    fn note_counter_enchant(&mut self, entity_id: i64, card_id: &str, controller: i64) {
        use super::rules_api::CounterTable as T;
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

    /// `TAG_SCRIPT_DATA_NUM_1/2` 的作废标记（复审 H-151）：这次观测作废（[`script_num`] 为 `None`）就把实体记进
    /// `script_data_invalid`，正常观测（含 0）移除；效果进度读到作废实体回「不知道」。效果离场时由 `effects` 的清理一并移除。
    fn note_script_data_validity(&mut self, ev: &TagEv<'_>) {
        let key = (ev.entity_id, script_data_slot(ev.tag));
        if script_num(ev).is_none() {
            self.cs.script_data_invalid.insert(key);
        } else {
            self.cs.script_data_invalid.shift_remove(&key);
        }
    }

    /// `card-support-questions.md` Q8：复生 / 黑暗之赐 / 星舰发射。战棋不记。
    fn note_q8_history_tag(&mut self, ev: &TagEv<'_>) {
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
                    super::session::NightmareBonus {
                        controller: ev.controller,
                        card_id,
                        card_type: ev.card_type.unwrap_or_default().to_owned(),
                        zone: ev.zone.unwrap_or_default().to_owned(),
                    },
                );
            }
            "TAG_SCRIPT_DATA_NUM_6" => match script_num(ev) {
                // 0 = 不再知道；作废观测（H-151）同样清掉，消费侧（Q8 历史池 / 侦察兵牌库顶）没有这一项就不出
                Some(n) if n != 0 => {
                    self.cs.script_data_num6.insert(ev.entity_id, n);
                }
                _ => {
                    self.cs.script_data_num6.shift_remove(&ev.entity_id);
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
            _ => {}
        }
    }

    fn note_starship_launch(&mut self, ev: &TagEv<'_>) {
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
        // 部件卡号未知（`PARENT_CARD` 来时没卡号、也查不到）：进不了清单，但要记下清单不完整（U-7）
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
            .push(super::session::StarshipLaunch {
                controller: owner,
                starship_id: card_id,
                pieces,
                has_unknown_piece,
            });
    }

    fn q8_tag_card_id(&self, ev: &TagEv<'_>) -> String {
        if ev.card_id.is_empty() {
            self.known_card_id_of_entity(ev.entity_id)
        } else {
            ev.card_id.to_owned()
        }
    }

    fn note_q8_history_zone(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode {
            return;
        }
        if let Some(n) = self.cs.nightmare_bonus.get_mut(&ev.entity_id) {
            n.zone = ev.to.to_owned();
        }
        match ev.to {
            "SETASIDE" => self.forget_q8_entity(ev.entity_id, true),
            "REMOVEDFROMGAME" => self.forget_q8_entity(ev.entity_id, false),
            _ => {}
        }
    }

    /// 复生与发射台随实体消失；黑暗之赐附魔在 `REMOVEDFROMGAME` 仍用来还原对手侧清单。
    fn forget_q8_entity(&mut self, entity_id: i64, drop_nightmare: bool) {
        if self.bg.bg_mode {
            return;
        }
        self.cs.has_been_reborn.shift_remove(&entity_id);
        self.cs.parent_card.shift_remove(&entity_id);
        self.cs.launchpad.shift_remove(&entity_id);
        self.cs.launchpad_owner.shift_remove(&entity_id);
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

    /// 灵能之力（`SC_755e`）进场（`card-support-questions.md` Q17）：同一附魔实体只记一次；创建者在
    /// `PROTOSS_DOUBLE_DISCOUNT_CREATORS`（阿塔尼斯）里的减 2，其余减 1。`ATTACHED` 不带创建者，所以挂在区移动与揭示上。
    fn note_protoss_discount(
        &mut self,
        entity_id: i64,
        card_id: &str,
        controller: i64,
        creator_card_id: Option<&str>,
        creator_dbf_id: Option<i64>,
    ) {
        use super::rules_api::CounterTable as T;
        if self.bg.bg_mode
            || controller <= 0
            || self.cs.protoss_discounts.contains_key(&entity_id)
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
        self.cs
            .protoss_discounts
            .insert(entity_id, (controller, if double { 2 } else { 1 }));
    }

    /* ═══════════ 未来的时光流汇（TIME_436t2，第十二轮 L4b） ═══════════ */

    /// 「发现并召唤一条消耗 ≥5 的龙，并获取一张它的复制」：复制进手的身份 = **同一次使用**里这座地标刚召唤到场的
    /// 那只随从。Firestone `cards/conflux-future.ts` 的 `guessCardId` 是在**当前场上**取 `creatorEntityId == 地标实体`
    /// 里最新的一个；我们没有逐实体的场面快照，用「同一个块」代替「刚刚、还在场」：一次使用在日志里就是一个块，
    /// 召唤与复制进手都在里面（G3-D1）。两边都记。创建者实体取解析器块上下文里的来源事实（`CREATOR` 的实体 id 与
    /// 它当时的卡号）；没有块上下文（JSON / 手写事件）或不在任何块里（重连快照把整手牌重放成顶层的 `CREATED→HAND`、
    /// 开局发牌）就既不记也不绑——拿不准不猜（U-7，G3-D2）。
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

    /// 第十二轮第 6 项（G 衍生 17 族第 11 / 12 / 14 / 16 / 17）：实体关联标签。`DISPLAY_CARD_ON_MOUSEOVER`（1078）=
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

    /// 第十二轮第 11 族：`USE_ALTERNATE_CARD_TEXT`（955）按实体存——锐目侦察兵 `EDR_950` 在我方手里且为 1 时，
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
    /// 可能同一次效果各发一条，按来源实体去重；来源解析不到（实体 0 / 卡号空且查不到身份）不记（U-7）。战棋不记。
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

    /// TS `onCounts`。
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
        // clamp ≥0（P3-26 防御）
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
    }

    /* ═══════════ reveal / joust ═══════════ */

    /// TS `onReveal`。`raw` 是 `ev` 借自的那条事件，原样交给战棋实现。
    fn on_reveal(&mut self, raw: &PowerEvent, ev: RevealEv<'_>) {
        let RevealEv {
            entity_id,
            card_id,
            controller,
            zone,
            premium,
            identity_changed,
            creator_dbf_id,
            creator_card_id,
        } = ev;
        self.with_bg_ctx(|ops, ctx| ops.note_bg_dark_gift(ctx, card_id));
        if identity_changed == Some(true) {
            let owner_mine = (controller > 0).then_some(controller == self.cs.my_player_id);
            self.forget_changed_identity(entity_id, owner_mine, zone == "DECK");
        }
        self.note_entity_link_reveal(entity_id, card_id, zone);
        if premium > 0 {
            self.bg.bg_premium_entities.insert(entity_id);
        } else {
            self.bg.bg_premium_entities.shift_remove(&entity_id);
        }
        // 身份揭示与离开奥秘区是两件事；仍在 SECRET 的明牌奥秘继续显示并计数。
        if zone != "SECRET" && self.cs.active_secrets.contains_key(&entity_id) {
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
        if zone == "PLAY" && !card_id.is_empty() {
            self.note_protoss_discount(
                entity_id,
                card_id,
                controller,
                creator_card_id,
                creator_dbf_id,
            );
            let card_type = self.card_type_exact(card_id);
            let existing_seq = self.cs.minions_in_play.get(&entity_id).map(|m| m.seq);
            match card_type.as_deref() {
                Some("MINION") => {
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
        // 我方牌库内的牌被揭示（探底/裂魂者的敌方复制 / 从牌库发现等）
        if controller == self.cs.my_player_id && zone == "DECK" && !card_id.is_empty() {
            // 揭示时带的创建者同样是逐张来源（IR-A2-06-r1）
            self.note_my_deck_creator(entity_id, controller, creator_card_id, creator_dbf_id);
            self.note_my_deck_reveal(entity_id, card_id, creator_dbf_id);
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
        // 牌库内揭示：身份就此已知（L3）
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
                    let foreign = az
                        || (!self.cs.history.my_unresolved_draws.contains_key(&entity_id)
                            && self.dbf_of(card_id).is_none());
                    if foreign {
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
        if self.bg.bg_mode && !card_id.is_empty() {
            // 先更新 my_hand 身份，再让战棋重算变形后的牌池占用和三连提示。
            self.with_bg_ctx(|ops, ctx| ops.on_bg_reveal(ctx, raw));
            if matches!(zone, "HAND" | "PLAY") {
                self.with_bg_ctx(|ops, ctx| ops.refresh_bg_pool_holding(ctx));
            }
        }
    }

    /// 我方牌库内的牌被揭示身份时的 created 记账（B2-08）。
    ///
    /// - 隐藏洗入的生成牌（记在「?」桶、origin 为空）：「?」转正成具体卡；
    /// - 已按这个身份计入过的生成牌（洗入时身份就可见）：不再计第二次——旧实现在这里重复
    ///   `inc_created`，两张都抽走后牌库面板还剩一张幽灵；
    /// - 生成牌被揭示成另一张（牌库内变形）：旧身份扣掉、新身份记上；
    /// - 其余（非生成实体）：卡组码里没有的卡 / 裂魂者复制按旧口径记进 created。
    fn note_my_deck_reveal(&mut self, entity_id: i64, card_id: &str, creator_dbf_id: Option<i64>) {
        let generated = self.cs.my_deck_generated.contains(&entity_id);
        let origin = self.cs.my_deck_origin.get(&entity_id).cloned();
        match origin {
            Some(o) if generated && o.is_empty() => {
                let unk = self.cs.created.get("?").copied().unwrap_or(0);
                if unk > 0 {
                    self.cs.created.insert("?".to_string(), unk - 1);
                }
                self.inc_created(card_id);
                self.cs
                    .my_deck_origin
                    .insert(entity_id, card_id.to_string());
            }
            Some(o) if generated && o == card_id => {}
            Some(o) if generated => {
                self.dec_created_only(&o);
                self.inc_created(card_id);
                self.cs
                    .my_deck_origin
                    .insert(entity_id, card_id.to_string());
            }
            _ => {
                if self.is_azalina_copy(None, creator_dbf_id) || self.dbf_of(card_id).is_none() {
                    self.inc_created(card_id);
                }
            }
        }
    }

    /// TS `onJoust`（L3）。
    fn on_joust(&mut self, entity_id: i64, card_id: &str, controller: i64, zone: &str) {
        if !zone.is_empty() && zone != "DECK" {
            return;
        }
        self.note_deck_known(entity_id, controller, card_id, DeckKnownSource::Joust, None);
    }

    /* ═══════════ 牌库知识模型（L3/L4） ═══════════ */

    /// TS `knownCardIdOfEntity`。
    pub(super) fn known_card_id_of_entity(&self, entity_id: i64) -> String {
        let pick = |s: Option<&String>| s.filter(|x| !x.is_empty()).cloned();
        pick(
            self.cs
                .history
                .deck_known
                .mine
                .get(&entity_id)
                .map(|e| &e.card_id),
        )
        .or_else(|| {
            pick(
                self.cs
                    .history
                    .deck_known
                    .opp
                    .get(&entity_id)
                    .map(|e| &e.card_id),
            )
        })
        .or_else(|| pick(self.cs.my_deck_origin.get(&entity_id)))
        .or_else(|| pick(self.cs.history.opp_deck_origin.get(&entity_id)))
        .or_else(|| pick(self.cs.my_hand.get(&entity_id)))
        .or_else(|| {
            self.cs
                .opp_hand
                .get(&entity_id)
                .and_then(|r| r.card_id.clone())
                .filter(|x| !x.is_empty())
        })
        .unwrap_or_default()
    }

    /// TS `noteDeckKnown`。集成测试直接调它模拟「牌库位置已知」，所以留 `pub`。
    pub fn note_deck_known(
        &mut self,
        entity_id: i64,
        controller: i64,
        card_id: &str,
        source: DeckKnownSource,
        position: Option<DeckPosition>,
    ) {
        if entity_id == 0 || card_id.is_empty() || self.bg.bg_mode {
            return;
        }
        let position = position.or_else(|| {
            self.cs
                .history
                .deck_positions
                .get(&entity_id)
                .filter(|(pid, pos)| *pid == controller && *pos > 0)
                .map(|(_, pos)| DeckPosition::Index(*pos))
        });
        let mine = controller == self.cs.my_player_id;
        let known = if mine {
            &mut self.cs.history.deck_known.mine
        } else {
            &mut self.cs.history.deck_known.opp
        };
        if let Some(prev) = known.get_mut(&entity_id) {
            prev.card_id = card_id.to_string();
            if position.is_some() {
                prev.position = position;
            }
            return;
        }
        known.insert(
            entity_id,
            DeckKnownEntry {
                card_id: card_id.to_string(),
                position,
                source,
            },
        );
    }

    /// TS `dropDeckKnown`。
    fn drop_deck_known(&mut self, entity_id: i64) {
        self.cs.history.deck_positions.shift_remove(&entity_id);
        self.cs.history.deck_known.mine.shift_remove(&entity_id);
        self.cs.history.deck_known.opp.shift_remove(&entity_id);
    }

    /// TS `noteDeckPosition`（L4）。
    fn note_deck_position(
        &mut self,
        entity_id: i64,
        controller: i64,
        position: i64,
        card_id: &str,
    ) {
        if self.bg.bg_mode {
            return;
        }
        let mine = controller == self.cs.my_player_id;
        if position > 0 {
            self.cs
                .history
                .deck_positions
                .insert(entity_id, (controller, position));
        } else {
            self.cs.history.deck_positions.shift_remove(&entity_id);
        }
        let known = if mine {
            &mut self.cs.history.deck_known.mine
        } else {
            &mut self.cs.history.deck_known.opp
        };
        if position <= 0 {
            // 位置归零表示不再知道其顺序；卡牌身份仍已知，但不能继续标作牌库顶 / 底。
            if let Some(prev) = known.get_mut(&entity_id) {
                prev.position = None;
            }
            return;
        }
        if !known.contains_key(&entity_id) && !card_id.is_empty() {
            known.insert(
                entity_id,
                DeckKnownEntry {
                    card_id: card_id.to_string(),
                    position: None,
                    source: DeckKnownSource::Reveal,
                },
            );
        }
        let Some(prev) = known.get_mut(&entity_id) else {
            return;
        };
        // 保留原始序号，输出 VM 时结合最新张数判顶 / 底，避免 counts 晚一拍导致误判。
        prev.position = Some(DeckPosition::Index(position));
        // 位置只说明当前顺序，不能据此认定来源是探底；保留已有的明确来源。
    }

    /* ═══════════ ZONE_PIPELINE 各步 ═══════════ */

    /// 作废 `controller` 牌库的全部位置情报，身份保留（洗牌；越时因果战吼次数拿不准时也走这里，`deck_reverse.rs`）。
    pub(super) fn clear_deck_order(&mut self, controller: i64) {
        self.cs
            .history
            .deck_positions
            .retain(|_, (pid, _)| *pid != controller);
        let known = if controller == self.cs.my_player_id {
            &mut self.cs.history.deck_known.mine
        } else {
            &mut self.cs.history.deck_known.opp
        };
        for entry in known.values_mut() {
            entry.position = None;
        }
    }

    /// pipeline 1：牌库侧结算（TS `applyDeckZone`）。
    fn apply_deck_zone(&mut self, ev: &ZoneEv<'_>, from_mine: bool, az_copy: bool) {
        if ev.from == "DECK" && ev.to != "DECK" {
            self.drop_deck_known(ev.entity_id);
            // 隐藏洗入的生成牌 origin 记的是空串（B2-08）：离库时身份可见就补上
            if self
                .deck_origins(from_mine)
                .get(&ev.entity_id)
                .is_none_or(String::is_empty)
            {
                self.deck_origins_mut(from_mine)
                    .insert(ev.entity_id, ev.card_id.to_owned());
            }
            if az_copy {
                self.deck_generated_mut(from_mine).insert(ev.entity_id);
            }
            if ev.card_id.is_empty() {
                // 身份未知（日志先移区、后揭示）：挂账
                self.cs
                    .pending_deck_exit
                    .insert(ev.entity_id, PendingDeckExit { mine: from_mine });
            } else if !self.deck_debited(from_mine).contains(&ev.entity_id) && from_mine {
                self.debit_my_deck_card(ev.entity_id, ev.card_id);
                self.cs.my_deck_debited.insert(ev.entity_id);
            } else if !self.deck_debited(from_mine).contains(&ev.entity_id) {
                // 对手的牌离开其牌库且身份已知
                if !self.cs.history.opp_deck_generated.contains(&ev.entity_id) {
                    self.opp_dec_remaining(ev.card_id);
                }
                self.cs.history.opp_deck_debited.insert(ev.entity_id);
            }
        }
        if ev.to != "DECK" {
            return;
        }
        // 进我方牌库的实体记下创建者：`created` 只按 cardId 计张数，「从对手复制」的证据按实体记
        // （IR-A2-06-r1；只收我方牌库，控制者判定在函数里）
        self.note_my_deck_creator(
            ev.entity_id,
            ev.controller,
            ev.creator_card_id,
            ev.creator_dbf_id,
        );
        // 我方把牌洗进对手牌库（L3）
        if !ev.card_id.is_empty()
            && !ev.setup_phase
            && !ev.synthesized_snapshot
            && self.cs.my_player_id > 0
            && ev.controller != self.cs.my_player_id
        {
            let mine = self.moved_into_deck_by_me(ev);
            self.note_deck_known(
                ev.entity_id,
                ev.controller,
                ev.card_id,
                if mine {
                    DeckKnownSource::ShuffledByMe
                } else {
                    DeckKnownSource::Reveal
                },
                None,
            );
        }
        // 隐藏挂账的实体又回到牌库：销账
        let pending_return = self.cs.pending_deck_exit.get(&ev.entity_id).copied();
        let to_mine = ev.controller == self.cs.my_player_id;
        let returning_to_same_deck = pending_return.is_some_and(|p| p.mine == to_mine);
        if returning_to_same_deck {
            self.cs.pending_deck_exit.shift_remove(&ev.entity_id);
            if !ev.card_id.is_empty() {
                self.deck_origins_mut(to_mine)
                    .insert(ev.entity_id, ev.card_id.to_owned());
            }
            self.deck_debited_mut(to_mine).shift_remove(&ev.entity_id);
            return;
        }
        if let Some(pending) = pending_return.filter(|p| p.mine != to_mine) {
            self.settle_deck_exit(ev.entity_id, pending.mine, ev.card_id);
        }
        if ev.from == "CREATED"
            && ev.synthesized_snapshot
            && ev.creator_card_id.is_none()
            && ev.creator_dbf_id.is_none()
            && !self.deck_origins(to_mine).contains_key(&ev.entity_id)
            && !self.deck_generated(to_mine).contains(&ev.entity_id)
        {
            // 合成快照把身份可见的原始库牌重放成 CREATED→DECK，且无 creator
            if !ev.card_id.is_empty() {
                self.deck_origins_mut(to_mine)
                    .insert(ev.entity_id, ev.card_id.to_owned());
            }
            self.deck_debited_mut(to_mine).shift_remove(&ev.entity_id);
            return;
        }
        // synthesized 初始快照可能先声明 STEP=MAIN_ACTION、再枚举整副牌库；
        // 这类 FULL_ENTITY 不是本局刚生成。仅有 creator 证据时按生成牌处理。
        if ev.from == "CREATED"
            && !ev.setup_phase
            && !ev.during_mulligan
            && !self.deck_origins(to_mine).contains_key(&ev.entity_id)
            && (!ev.synthesized_snapshot
                || ev.creator_card_id.is_some()
                || ev.creator_dbf_id.is_some())
        {
            self.deck_generated_mut(to_mine).insert(ev.entity_id);
        }
        if az_copy {
            self.deck_generated_mut(to_mine).insert(ev.entity_id);
        }
        let snapshot_create = ev.from == "CREATED" && ev.synthesized_snapshot;
        self.record_deck_entry(ev.entity_id, ev.card_id, snapshot_create, to_mine);
    }

    /// 同实体回到牌库恢复自己的原始条目；新来源只计生成桶。隐藏快照保留已有身份。
    /// `snapshot_create`：合成快照把实体重放成 `CREATED→DECK`（换控入库恒为 false）。
    fn record_deck_entry(
        &mut self,
        entity_id: i64,
        card_id: &str,
        snapshot_create: bool,
        mine: bool,
    ) {
        let origin = self.deck_origins(mine).get(&entity_id).cloned();
        let card_id = if card_id.is_empty() {
            origin.as_deref().unwrap_or("")
        } else {
            card_id
        };
        if snapshot_create
            && origin.as_deref() == Some(card_id)
            && !self.deck_debited(mine).contains(&entity_id)
        {
            return;
        }
        let same_card = !card_id.is_empty() && origin.as_deref() == Some(card_id);
        if same_card
            && self.original_deck_entity(entity_id, mine)
            && self.deck_debited_mut(mine).shift_remove(&entity_id)
        {
            if mine {
                self.inc_remaining(card_id);
            } else {
                self.opp_inc_remaining(card_id);
            }
        } else if !card_id.is_empty() {
            if mine {
                self.inc_created(card_id);
            }
            self.deck_origins_mut(mine)
                .insert(entity_id, card_id.to_string());
            self.deck_generated_mut(mine).insert(entity_id);
            self.deck_debited_mut(mine).shift_remove(&entity_id);
        } else if self.deck_generated(mine).contains(&entity_id)
            && (origin.is_none() || self.deck_debited(mine).contains(&entity_id))
        {
            if mine {
                self.inc_created("");
            }
            self.deck_origins_mut(mine).insert(entity_id, String::new());
            self.deck_debited_mut(mine).shift_remove(&entity_id);
        }
    }

    /// 从我方牌库抽到的这张是不是「并入牌库的备牌区复制」（Beatrix 的 10 张，B2-02）。
    /// 本局生成 / 洗入的实体另算（它们本来就不在卡组条目里）。
    fn is_sideboard_joined_copy(&mut self, entity_id: i64, card_id: &str) -> bool {
        if self.sideboard_joined.is_empty() || self.cs.my_deck_generated.contains(&entity_id) {
            return false;
        }
        self.dbf_of(card_id)
            .is_some_and(|dbf| self.sideboard_joined.contains(&dbf))
    }

    /// 进对手牌库的这张牌是不是我方效果放进去的（CR-50）。
    ///
    /// 我方的牌换控 + 换区同块（`from_controller` = 我）最直接；生成牌没有 `from_controller`，
    /// 旧实现按目标牌库的控制者判成「揭示」。改为依次看 CREATOR 的控制者、块发起方的控制者。
    fn moved_into_deck_by_me(&self, ev: &ZoneEv<'_>) -> bool {
        let me = self.cs.my_player_id;
        if ev.from_controller.unwrap_or(ev.controller) == me {
            return true;
        }
        let ctx = ev.block_ctx;
        if ctx.creator_controller > 0 {
            return ctx.creator_controller == me;
        }
        ctx.block_controller == me
    }

    fn original_deck_entity(&self, entity_id: i64, mine: bool) -> bool {
        self.deck_origins(mine).contains_key(&entity_id)
            && !self.deck_generated(mine).contains(&entity_id)
    }

    /// 明牌获得记录与并入备牌是明确例外；补证只取已有来源，不把原牌上的新 creator 当生成。
    /// 在离手采样时也读取这些事实：SHOW_ENTITY 可先移到 PLAY 才 Reveal，未必有明牌 HAND。
    fn acquired_hand_entity(&mut self, entity_id: i64, card_id: &str) -> bool {
        self.cs.my_hand_gained.contains_key(&entity_id)
            || self.is_sideboard_joined_copy(entity_id, card_id)
            || (!self.original_deck_entity(entity_id, true)
                && (self.cs.my_deck_generated.contains(&entity_id)
                    || self.cs.history.opp_deck_origin.contains_key(&entity_id)
                    || self.cs.history.my_hand_creator.contains_key(&entity_id)))
    }

    fn deck_origins(&self, mine: bool) -> &IndexMap<i64, String> {
        if mine {
            &self.cs.my_deck_origin
        } else {
            &self.cs.history.opp_deck_origin
        }
    }
    fn deck_origins_mut(&mut self, mine: bool) -> &mut IndexMap<i64, String> {
        if mine {
            &mut self.cs.my_deck_origin
        } else {
            &mut self.cs.history.opp_deck_origin
        }
    }
    fn deck_debited(&self, mine: bool) -> &IndexSet<i64> {
        if mine {
            &self.cs.my_deck_debited
        } else {
            &self.cs.history.opp_deck_debited
        }
    }
    fn deck_debited_mut(&mut self, mine: bool) -> &mut IndexSet<i64> {
        if mine {
            &mut self.cs.my_deck_debited
        } else {
            &mut self.cs.history.opp_deck_debited
        }
    }
    fn deck_generated(&self, mine: bool) -> &IndexSet<i64> {
        if mine {
            &self.cs.my_deck_generated
        } else {
            &self.cs.history.opp_deck_generated
        }
    }
    fn deck_generated_mut(&mut self, mine: bool) -> &mut IndexSet<i64> {
        if mine {
            &mut self.cs.my_deck_generated
        } else {
            &mut self.cs.history.opp_deck_generated
        }
    }

    /// pipeline 2：手牌侧清理（TS `applyHandZone`）。
    fn apply_hand_zone(&mut self, ev: &ZoneEv<'_>, from_mine: bool) {
        if ev.from != "HAND" || ev.to == "HAND" {
            return;
        }
        // 非起始卡组牌打出计数：登记删除前采样
        // 被效果从手牌拉上场（无 PLAY 块）不是「打出」：HAND→PLAY 只认 being_played（CR-47）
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
            // 离开对手手牌即不再是「被偷在手」（T-21）
            self.cs.history.stolen_hand.shift_remove(&ev.entity_id);
            self.clear_hand_buffs(ev.entity_id);
        }
    }

    /// pipeline 3a：去向方为我（TS `applyMyDestZone`）。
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
            self.begin_secret_action();
            self.fire_secret_trigger(SecretTrigger::CardDrawn, None, None);
        }
        // 我方手牌实体登记
        if ev.to == "HAND" {
            self.cs.my_hand.insert(ev.entity_id, ev.card_id.to_owned());
            // 重连快照重放的是已在手的牌：已有入手回合就保留（CR-45）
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
            // CREATED→HAND 记「生成」）同一口径计「非起始卡组牌」（IR2-I2-06，见 counters.rs）
            let own_draw = ev.from == "DECK" && from_mine;
            // 卡库还没收录的新卡（B2-09）：不知道是不是卡组里那张，记「未知」而不是「获得·异职业」
            let unresolved = own_draw
                && self
                    .cs
                    .history
                    .my_unresolved_draws
                    .contains_key(&ev.entity_id);
            let foreign = az_copy || (own_draw && !unresolved && self.dbf_of(ev.card_id).is_none());
            let original_deck_entity = self.original_deck_entity(ev.entity_id, true);
            // 并入牌库的备牌区复制（Beatrix，B2-02）在卡组模型里，但按游戏口径不算初始卡组
            let joined_copy = self.is_sideboard_joined_copy(ev.entity_id, ev.card_id);
            // 本局洗入 / 偷来进我方牌库的实体被抽到：不在初始卡组（Techysaurus 口径，B2-13）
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
        // 品质学习（对手打到我方一侧的伪装随从是对手的牌，B2-01）
        if !ev.card_id.is_empty() && ev.premium > 0 && (from_mine || !is_play_move(ev)) {
            self.learn_premium(ev.card_id, ev.premium);
        }
        // 打出按发起方归属（B2-01：伪装随从可打到任意一侧，落点不等于打出方）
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
        // 回溯重放同一张牌不是第二次打出（B2-06）
        if self.rewind_replayed(ev, true) {
            self.begin_secret_action();
            return;
        }
        // 打出后牌库整体变形 / 送进虚空（deckModel.json 的 taintOnPlay，B2-16）
        if self.rules.deck_taint_on_play(ev.card_id) {
            self.cs.deck_model_tainted.mine = true;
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
            // 不计（B2-15，HDT v1.44.6 同口径）
            let spell = card_type.as_deref() == Some("SPELL");
            let observation = self.spell_observation(ev);
            let countered = !spell && self.note_countered_play(ev.entity_id, ev.card_id, true);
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
                // 不再按「已打出 / 已施放」排除其它奥秘（CR-46）。
                // 奥秘在其控制者（对手）回合不触发：打出类排除只在「我方发起且我方回合」生效（B2-01）
                if !ev.secret_triggered_in_play && self.cs.game.my_turn {
                    let play = (observation.clone(), ev.block_ctx.block_seq);
                    self.fire_secret_trigger_for_play(
                        SecretTrigger::CardPlayed,
                        Some(&extra),
                        None,
                        spell.then(|| play.clone()),
                    );
                    // 休眠入场不触发点名系奥秘
                    if card_type.as_deref() == Some("MINION") && !ev.dormant {
                        self.fire_secret_trigger(SecretTrigger::MinionPlayed, None, None);
                    } else if card_type.as_deref() == Some("SPELL") {
                        // SPELL_PLAYED describes the attempted play (it includes
                        // Counterspell). Non-trigger inference must still wait
                        // for the whole PLAY's response window to close.
                        self.fire_secret_trigger_for_play(
                            SecretTrigger::SpellPlayed,
                            None,
                            None,
                            Some(play.clone()),
                        );
                        // 目标要等 PLAY 封口才知道是不是随从
                        self.queue_secret_trigger(
                            SecretTrigger::SpellTargetsMinion,
                            None,
                            None,
                            Some(play),
                            true,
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

    /// pipeline 3b：去向方为对手（TS `applyOppDestZone`）。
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
        // 打出按发起方归属（B2-01）：我方把伪装随从打到对手一侧也是「我方打出」
        if is_play_move(ev) && !ev.card_id.is_empty() {
            if from_mine {
                self.note_my_play(ev);
            } else {
                self.note_opp_play(ev);
            }
        }
        // 衍生/召唤进场提醒（重连快照重放在场随从不是召唤，CR-45）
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
                    ..SecretTriggerCtx::default()
                };
                self.fire_secret_trigger(SecretTrigger::OppMinionDied, Some(&extra), None);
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
        {
            let cur = self.cs.played.opp.get(ev.card_id).copied().unwrap_or(0);
            self.cs.played.opp.insert(ev.card_id.to_owned(), cur + 1);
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
            // 进了对手手牌再被打出的，销的是我方那本账（CR-49）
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
            // 被我方反制的对手法术：同我方口径不计法术类计数（B2-15）
            let spell = card_type.as_deref() == Some("SPELL");
            let observation = self.spell_observation(ev);
            let countered = !spell && self.note_countered_play(ev.entity_id, ev.card_id, false);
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

    /// 对手手牌逐张追踪（入手）。
    fn track_opp_hand_enter(&mut self, ev: &ZoneEv<'_>, from_mine: bool) {
        if ev.to == "HAND" {
            if let Some(replayed) = self
                .cs
                .reconnect_opp_hand_replay
                .shift_remove(&ev.entity_id)
            {
                let mut rec = replayed;
                if !ev.card_id.is_empty() {
                    rec.card_id = Some(ev.card_id.to_owned());
                }
                if rec.creator_card_id.is_none() && ev.creator_card_id.is_some() {
                    rec.creator_card_id = ev.creator_card_id.map(str::to_owned);
                }
                self.cs.opp_hand.insert(ev.entity_id, rec);
            } else {
                // 曾离开过对手牌库的非生成实体是原卡组牌：弹回手（PLAY→HAND）等回手不是「生成」，
                // 否则重打会误计 opp_not_in_deck_played（CR-10）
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
                self.cs.opp_hand.insert(
                    ev.entity_id,
                    OppHandRec {
                        entity_id: ev.entity_id,
                        turn: self.cs.game.turn,
                        origin,
                        opening_coin,
                        card_id,
                        creator_card_id: ev.creator_card_id.map(str::to_owned),
                    },
                );
            }
            self.adopt_hand_buffs(ev.entity_id);
        }
    }

    /* ═══════════ 奥秘 / 任务 ═══════════ */

    /// TS `isSecretCard`。
    fn is_secret_card(&self, card_id: Option<&str>) -> bool {
        let Some(card_id) = card_id.filter(|c| !c.is_empty()) else {
            return false;
        };
        is_hs_secret_card(self.cards.get_by_alias(card_id))
    }

    /// Public SECRET-zone objectives are ongoing spells, not completed quests.
    /// 构筑里补充事实未知的牌分不清是不是持续法术 / 任务（OBJECTIVE、QUESTLINE 都是补充标签，CDB-2），按 U-7 不判。
    fn secret_effect_kind(&self, card_id: Option<&str>) -> Option<EffectKind> {
        let card = self.cards.get_by_alias(card_id.filter(|c| !c.is_empty())?);
        if !self.bg.bg_mode
            && card.is_some_and(|c| {
                self.cards.mechanic_facts(&c.id) == crate::cards_db::MechanicFacts::Unknown
            })
        {
            return None;
        }
        if !self.bg.bg_mode && card.is_some_and(|c| c.has_mechanic("OBJECTIVE")) {
            Some(EffectKind::Objective)
        } else {
            is_hs_secret_zone_quest(card).then_some(EffectKind::Quest)
        }
    }

    /// 同一玩家在场奥秘不可同名（CR-48）：`entity_id` 这个在场未知奥秘揭示为 `card_id` 时，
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
        self.cs.secret_creators.shift_remove(&entity_id);
        self.cs.opp_known_secrets.shift_remove(&entity_id);
    }

    /// pipeline 4：奥秘区跟踪（TS `applySecretsZone`）。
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
            // 我方奥秘 SHOW_ENTITY 迟到（T-15）：身份等 reveal 补登记
        } else if ev.to == "SECRET"
            && ev.from != "SECRET"
            && ev.controller > 0
            && ev.controller != self.cs.my_player_id
            && self.is_secret_card(Some(ev.card_id))
        {
            // 对手奥秘以明牌入区（FULL_ENTITY 带 CardID：我方无面谜团分给对手的那张、
            // Product 9 重施的已揭示奥秘等，B2-12）：照样计数，按已知奥秘展示、不参与候选推断
            if !ev.synthesized_snapshot || !self.cs.active_secrets.contains_key(&ev.entity_id) {
                self.cs.active_secrets.insert(ev.entity_id, IndexSet::new());
            }
            self.cs
                .opp_known_secrets
                .insert(ev.entity_id, ev.card_id.to_owned());
        } else if ev.to == "SECRET" && ev.card_id.is_empty() {
            // 对手侧盖下时无身份，只能先按奥秘收着；重连快照重放同一个奥秘不清掉已有排除（CR-45）
            if !ev.synthesized_snapshot || !self.cs.active_secrets.contains_key(&ev.entity_id) {
                self.cs.active_secrets.insert(ev.entity_id, IndexSet::new());
            }
            let creator = ev
                .creator_card_id
                .map(str::to_owned)
                .or_else(|| ev.creator_dbf_id.and_then(|d| self.card_id_of_dbf(d)));
            if let Some(creator) = creator {
                self.cs.secret_creators.insert(ev.entity_id, creator);
            }
        } else if ev.from == "SECRET" && ev.to != "SECRET" {
            // 触发揭示（TRIGGER 块内离区）；我方奥秘的触发与对手奥秘的推断无关
            if ev.secret_triggered
                && ev.from_controller.unwrap_or(ev.controller) != self.cs.my_player_id
            {
                self.drop_responded_secret_elims();
            }
            self.exclude_revealed_secret(ev.entity_id, ev.card_id);
            self.cs.active_secrets.shift_remove(&ev.entity_id);
            self.cs.secret_creators.shift_remove(&ev.entity_id);
            self.cs.opp_known_secrets.shift_remove(&ev.entity_id);
            self.cs.my_secret_cards.shift_remove(&ev.entity_id);
        }
    }

    /// 在场英雄技能登记（L1c `track_hero_power_zone`，D-57 预审 G1-L1b-1 借入）：进 PLAY 的 `HERO_POWER` 按
    /// 控制者记下（同实体换身份照样重记），离开 PLAY 时注销。换英雄技能 / 换英雄的新旧两条区移动不论先后，
    /// 旧实体离场只注销仍指向它的那条。月亮的祝福 `EDR_449p` 的费用上限读这个实体的 `entity_cost`。
    fn track_hero_power_zone(&mut self, ev: &ZoneEv<'_>) {
        if ev.to == "PLAY" {
            if ev.controller > 0 && self.zone_card_type(ev).as_deref() == Some("HERO_POWER") {
                self.cs
                    .hero_power_entity
                    .insert(ev.controller, ev.entity_id);
            }
        } else if ev.from == "PLAY" {
            self.cs
                .hero_power_entity
                .retain(|_, eid| *eid != ev.entity_id);
        }
    }

    /// pipeline 7：场上随从登记（TS `trackMinionsInPlay`）。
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
                    let prev_seq = self.cs.minions_in_play.get(&ev.entity_id).map(|m| m.seq);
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

    /// 触发时刻的奥秘条件上下文（TS `secretCtx`）。
    #[must_use]
    fn secret_ctx(&self) -> SecretTriggerCtx {
        let mut owner = 0;
        let mut actor = Some(0);
        for (eid, m) in &self.cs.minions_in_play {
            if m.controller == self.cs.my_player_id {
                // 动作方随从里剔除濒死（DAMAGE ≥ HEALTH，DEATHS 块在 PLAY 块之后才结算）与休眠的：
                // 它们都不是奥秘的合法目标，算进去会把「需要我方有随从」的奥秘误排除（B2-17）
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
            owner_hand_size: Some(self.cs.counts.hand.opp),
            actor_cards_played_this_turn: Some(self.cs.cards_played_this_turn.mine),
            actor_cards_drawn_this_turn: Some(self.cs.cards_drawn_this_turn.mine),
            is_actor_turn: Some(self.cs.game.my_turn),
            owner_has_unknown_in_play: Some(owner_unknown > 0),
            owner_hero_damaged_this_turn: self.cs.opp_hero_damaged_on_my_turn,
            ..SecretTriggerCtx::default()
        }
    }

    /// 场上随从已濒死（DAMAGE ≥ HEALTH）或休眠（B2-17）。血量未知时不下结论（按存活算）；
    /// 重连快照没列出 DORMANT 的随从是否休眠未知（`None`）。
    fn board_minion_is_dying_or_dormant(&self, entity_id: i64) -> Option<bool> {
        let b = self.cs.board.get(&entity_id);
        let dying = b
            .is_some_and(|b| matches!((b.health, b.damage), (Some(h), Some(d)) if h > 0 && d >= h));
        if dying || b.is_some_and(|b| b.flags.dormant) {
            return Some(true);
        }
        (!self.cs.keywords_unlisted(entity_id)).then_some(false)
    }

    /// 新动作边界：把上一动作缓冲的排除落账（TS `beginSecretAction`）。
    pub(super) fn begin_secret_action(&mut self) {
        if self.cs.pending_secret_elims.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.cs.pending_secret_elims);
        for p in pending {
            match p.play.as_ref().map(PlayTargetObservation::resolution) {
                None => self.apply_secret_elimination(p),
                Some(PlayResolution::Abandoned) => {}
                // Nested actions are not the end of the owning spell's response
                // window, even if an entire input batch already sealed it.
                Some(_) => self.cs.pending_secret_elims.push(p),
            }
        }
    }

    /// Only batch completion, the next root PLAY or an attack is a safe
    /// boundary: all SecretTriggered events belonging to the previous PLAY were
    /// consumed. Play inferences are only made on my turn, so on the opponent's
    /// turn a PLAY that is still unsealed never will be.
    pub(super) fn settle_play_secret_elims(&mut self) {
        self.settle_play_secret_elims_if(|_| true);
    }

    /// Batch completion is not an action boundary: a sealed PLAY nested in a
    /// root action that is still open may yet be answered within that root.
    /// Only the root PLAY itself is known to have ended once sealed.
    pub(super) fn settle_root_play_secret_elims(&mut self) {
        let root = self.root_play_seq;
        self.settle_play_secret_elims_if(|seq| seq.is_none() || seq == root);
    }

    fn settle_play_secret_elims_if(&mut self, root_ended: impl Fn(Option<i64>) -> bool) {
        let window_lost = !self.cs.game.my_turn;
        for p in std::mem::take(&mut self.cs.pending_secret_elims) {
            let ended = root_ended(p.play_block_seq);
            match p.play.as_ref().map(PlayTargetObservation::resolution) {
                Some(PlayResolution::Sealed {
                    countered: false, ..
                }) if ended => self.apply_secret_elimination(p),
                Some(PlayResolution::Sealed { .. }) if ended => {}
                Some(PlayResolution::Abandoned) => {}
                Some(PlayResolution::Pending) if window_lost => {}
                _ => self.cs.pending_secret_elims.push(p),
            }
        }
    }

    /// An opponent secret left play without a SecretTriggered event to place it.
    fn drop_responded_secret_elims(&mut self) {
        self.cs.pending_secret_elims.clear();
    }

    /// An opponent secret triggered in root action `root_block_seq`. A sealed
    /// PLAY whose root action already ended was not answered by it and settles
    /// first; everything else may have been answered and is dropped.
    fn answer_opp_secret_trigger(&mut self, root_block_seq: i64) {
        for p in std::mem::take(&mut self.cs.pending_secret_elims) {
            let earlier_root = p.play_block_seq.is_some_and(|seq| root_block_seq > seq);
            let sealed = matches!(
                p.play.as_ref().map(PlayTargetObservation::resolution),
                Some(PlayResolution::Sealed {
                    countered: false,
                    ..
                })
            );
            if earlier_root && sealed {
                self.apply_secret_elimination(p);
            }
        }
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
        self.cs.pending_secret_elims.clear();
    }

    fn apply_secret_elimination(&mut self, p: PendingSecretElim) {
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

    /// TS `fireSecretTrigger`。
    pub(super) fn fire_secret_trigger(
        &mut self,
        trigger: SecretTrigger,
        extra: Option<&SecretTriggerCtx>,
        require_in_play_entity_id: Option<i64>,
    ) {
        self.fire_secret_trigger_for_play(trigger, extra, require_in_play_entity_id, None);
    }

    fn fire_secret_trigger_for_play(
        &mut self,
        trigger: SecretTrigger,
        extra: Option<&SecretTriggerCtx>,
        require_in_play_entity_id: Option<i64>,
        play: Option<(PlayTargetObservation, Option<i64>)>,
    ) {
        self.queue_secret_trigger(trigger, extra, require_in_play_entity_id, play, false);
    }

    fn queue_secret_trigger(
        &mut self,
        trigger: SecretTrigger,
        extra: Option<&SecretTriggerCtx>,
        require_in_play_entity_id: Option<i64>,
        play: Option<(PlayTargetObservation, Option<i64>)>,
        require_minion_target: bool,
    ) {
        if self.cs.active_secrets.is_empty() {
            return;
        }
        let base = self.secret_ctx();
        let ctx = match extra {
            Some(extra) => base.overlay(extra),
            None => base,
        };
        let eliminated = self.rules.secrets_eliminated_by(trigger, &ctx);
        if eliminated.is_empty() {
            return;
        }
        // 锁定的奥秘（Tight-Lipped Witness 在场）不落排除，挂起时也不收进目标（B2-04）
        let targets: Vec<i64> = self
            .cs
            .active_secrets
            .keys()
            .copied()
            .filter(|eid| !self.secret_is_locked(*eid))
            .collect();
        if targets.is_empty() {
            return;
        }
        // 单奥秘：立即落账；多奥秘：延迟到下一动作边界
        if play.is_none()
            && require_in_play_entity_id.is_none()
            && self.cs.active_secrets.len() <= 1
        {
            for eid in &targets {
                if let Some(set) = self.cs.active_secrets.get_mut(eid) {
                    for id in &eliminated {
                        set.insert(id.clone());
                    }
                }
            }
            return;
        }
        // An unfinished/corrupt PLAY may never release its inference. Dropping
        // an inference is conservative; retaining an unbounded queue is not.
        if self.cs.pending_secret_elims.len() >= MAX_PENDING_CASTS {
            return;
        }
        let (play, play_block_seq) = play.unzip();
        self.cs.pending_secret_elims.push(PendingSecretElim {
            ids: eliminated,
            targets,
            require_in_play_entity_id,
            play,
            play_block_seq: play_block_seq.flatten(),
            require_minion_target,
        });
    }

    /* ═══════════ 墓地 / 持续物 ═══════════ */

    /// pipeline 5：墓地收集（TS `collectGrave`）。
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
        let next_seq = if kind == GraveKind::Died {
            self.cs.history.death_seq += 1;
            Some(self.cs.history.death_seq)
        } else {
            None
        };
        // 本回合进墓地的登记：回溯回滚时据此撤销（B2-06）
        let minion_died = from_play_type.as_deref() == Some("MINION");
        self.cs.turn_graved.insert(
            ev.entity_id,
            TurnGraved {
                mine,
                key: key.clone(),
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
                if kind == GraveKind::Died {
                    cur.died_turns.get_or_insert_with(Vec::new).push(turn);
                    cur.last_seq = next_seq;
                }
            }
            None => {
                map.insert(
                    key,
                    GraveEntry {
                        card_id: ev.card_id.to_owned(),
                        count: 1,
                        kind,
                        died_turns: (kind == GraveKind::Died).then(|| vec![turn]),
                        last_seq: next_seq,
                    },
                );
            }
        }
    }

    /// 第十二轮第 9 / 13 族：实体进墓地时记下它的卡号（`SessionHistory::grave_entity_cards`）。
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
            // 拉吉的被动英雄技能（`deckAffect.json` 的 `passiveHeroPowers`，TD-E-109）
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

    /// TS `applyEffectTag`。
    fn apply_effect_tag(&mut self, ev: &TagEv<'_>) {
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
            let (cooldown, controller) = self
                .cs
                .effects
                .get(&ev.entity_id)
                .map(|e| (e.cooldown, e.controller))
                .unwrap_or((None, 0));
            if !self.bg.bg_mode && cooldown == Some(0) && ev.value > 0 && controller > 0 {
                if controller == self.cs.my_player_id {
                    self.cs.history.locations_used.mine += 1;
                } else {
                    self.cs.history.locations_used.opp += 1;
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

    /// TS `applyConstructedHeroTag`。
    fn apply_constructed_hero_tag(&mut self, ev: &TagEv<'_>) {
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
    }

    /// TS `clearConstructedBoardCombat`。
    fn clear_constructed_board_combat(&mut self, entity_id: i64) {
        self.cs.board.shift_remove(&entity_id);
        self.cs.titan_used1.shift_remove(&entity_id);
        self.cs.titan_used2.shift_remove(&entity_id);
        self.cs.titan_used3.shift_remove(&entity_id);
        self.cs.titan_used4.shift_remove(&entity_id);
    }

    /// TS `applyConstructedBoardTag`。
    fn apply_constructed_board_tag(&mut self, ev: &TagEv<'_>) {
        let is_minion =
            ev.card_type == Some("MINION") || self.cs.minions_in_play.contains_key(&ev.entity_id);
        if !is_minion {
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
        if !super::session::BoardFlags::known_tag(ev.tag) {
            return;
        }
        if ev.value > 0 {
            board_entity_state(&mut self.cs.board, ev.entity_id)
                .flags
                .set_tag(ev.tag, true);
        } else if let Some(state) = self.cs.board.get_mut(&ev.entity_id) {
            state.flags.set_tag(ev.tag, false);
        }
    }

    /* ═══════════ 计数 / 记账小工具 ═══════════ */

    /// TS `noteDragonPlayed`。
    fn note_dragon_played(&mut self, card_id: &str, mine: bool) {
        let is_dragon = self
            .cards
            .get_by_alias(card_id)
            .is_some_and(|c| c.has_race("DRAGON"));
        if !is_dragon {
            return;
        }
        if mine {
            self.cs.history.dragons_played.mine += 1;
        } else {
            self.cs.history.dragons_played.opp += 1;
        }
    }

    /// TS `noteSummoned`。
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

    /// TS `spellManaSpent`。
    fn spell_mana_spent(&self, entity_id: i64, card_cost: Option<i64>) -> i64 {
        let cost = self
            .cs
            .entity_cost
            .get(&entity_id)
            .copied()
            .or(card_cost)
            .unwrap_or(0);
        cost.max(0)
    }

    /// TS `noteMyHandCreator`。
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

    /// 我方牌库实体的创建者（IR-A2-06-r1，Rust 新增）：同 [`Self::note_my_hand_creator`]，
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

    /// TS `noteClassPlayed`。
    fn note_class_played(&mut self, card_id: &str, mine: bool) {
        let pid = if mine {
            self.cs.my_player_id
        } else {
            self.resolve_opp_pid(None)
        };
        let klass = self.class_of_player(pid);
        let Some(klass) = klass else { return };
        let Some(card) = self.cards.get_by_alias(card_id) else {
            return;
        };
        let want = klass.to_uppercase();
        let mut classes: Vec<String> = Vec::new();
        if let Some(c) = &card.card_class {
            classes.push(c.to_uppercase());
        }
        if let Some(cs) = &card.classes {
            classes.extend(cs.iter().map(|c| c.to_uppercase()));
        }
        let hit = classes
            .iter()
            .any(|c| !c.is_empty() && c != "NEUTRAL" && *c == want);
        if !hit {
            return;
        }
        if mine {
            self.cs.history.class_played.mine += 1;
        } else {
            self.cs.history.class_played.opp += 1;
        }
    }

    /// Elementals are counted on play; successful spells settle separately.
    fn note_elemental_play(
        &mut self,
        card: Option<&crate::cards_db::CardData>,
        card_type: Option<&str>,
        mine: bool,
    ) {
        if card_type == Some("MINION") && card_is_elemental(card) {
            if mine {
                self.cs.elementals_this_turn.mine += 1;
            } else {
                self.cs.elementals_this_turn.opp += 1;
            }
        }
    }

    fn spell_observation(&self, ev: &ZoneEv<'_>) -> PlayTargetObservation {
        // Constructed cast history waits for the whole PLAY to close. Real BG
        // logs (e.g. 139963) can omit the outer PLAY's BLOCK_END, so preserve
        // BG's event-time COUNTER handling instead of leaving tavern spells
        // permanently unconfirmed.
        if self.bg.bg_mode {
            return PlayTargetObservation::completed(self.cs.countered.contains(&ev.entity_id));
        }
        ev.block_ctx.play_target.clone()
    }

    fn record_spell_cast(
        &mut self,
        ev: &ZoneEv<'_>,
        mine: bool,
        card: Option<&crate::cards_db::CardData>,
        observation: PlayTargetObservation,
    ) {
        let mana = ev
            .being_played
            .then(|| self.spell_mana_spent(ev.entity_id, card.map(|c| c.cost)));
        let unconfirmed = if mine {
            &mut self.cs.history.unconfirmed_spells.mine
        } else {
            &mut self.cs.history.unconfirmed_spells.opp
        };
        let count = unconfirmed.entry(ev.card_id.to_owned()).or_default();
        *count = count.saturating_add(1);
        if mine && ev.being_played {
            self.record_held_spell(ev.card_id, observation.clone());
        }
        if self.cs.history.pending_spell_casts.len() >= MAX_PENDING_CASTS {
            // Missing BLOCK_END must not become a successful cast merely to
            // enforce the bound. Its unconfirmed aggregate remains excluded.
            self.cs.history.pending_spell_casts.remove(0);
            self.cs.play_timeline.mark_history_gap();
        }
        self.cs.history.pending_spell_casts.push(PendingSpellCast {
            card_id: ev.card_id.to_owned(),
            mine,
            turn: self.cs.game.turn,
            mana,
            school: card.and_then(|c| c.spell_school.clone()),
            observation,
        });
        self.settle_spell_casts();
    }

    /// Resolve only this PLAY's successful-spell contributions. Card-play
    /// history, deck/hand movements and unrelated effects are never rolled back.
    pub(super) fn settle_spell_casts(&mut self) {
        for play in std::mem::take(&mut self.cs.history.pending_spell_casts) {
            match play.observation.resolution() {
                PlayResolution::Sealed { .. } => {}
                // A PLAY never outlives its turn.
                PlayResolution::Pending if play.turn == self.cs.game.turn => {
                    self.cs.history.pending_spell_casts.push(play);
                    continue;
                }
                // The outcome is lost: the cast stays in the unconfirmed
                // aggregate as unknown.
                PlayResolution::Pending | PlayResolution::Abandoned => {
                    self.cs.play_timeline.mark_history_gap();
                    continue;
                }
            }
            let unconfirmed = if play.mine {
                &mut self.cs.history.unconfirmed_spells.mine
            } else {
                &mut self.cs.history.unconfirmed_spells.opp
            };
            if let Some(count) = unconfirmed.get_mut(&play.card_id) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    unconfirmed.shift_remove(&play.card_id);
                }
            }
            if play.observation.countered() {
                let counts = if play.mine {
                    &mut self.cs.history.countered_played.mine
                } else {
                    &mut self.cs.history.countered_played.opp
                };
                let count = counts.entry(play.card_id).or_default();
                *count = count.saturating_add(1);
                continue;
            }
            let side = if play.mine {
                MatchSide::Me
            } else {
                MatchSide::Opp
            };
            self.note_once_per_game_cast(side, &play.card_id);
            if let Some(spent) = play.mana {
                let total = if play.mine {
                    &mut self.cs.history.spell_mana.mine
                } else {
                    &mut self.cs.history.spell_mana.opp
                };
                *total = total.saturating_add(spent);
                let completed = if play.mine {
                    self.turn_history.my_completed
                } else {
                    self.turn_history.opp_completed
                };
                let count = if play.turn == self.cs.game.turn {
                    Some(if play.mine {
                        &mut self.cs.spells_this_turn.mine
                    } else {
                        &mut self.cs.spells_this_turn.opp
                    })
                } else if completed == Some(play.turn) {
                    Some(if play.mine {
                        &mut self.cs.spells_last_turn.mine
                    } else {
                        &mut self.cs.spells_last_turn.opp
                    })
                } else {
                    None
                };
                if let Some(count) = count {
                    *count = count.saturating_add(1);
                }
            }
            if let Some(school) = play.school {
                let schools = if play.mine {
                    &mut self.cs.history.spell_schools.mine
                } else {
                    &mut self.cs.history.spell_schools.opp
                };
                let count = schools.entry(school).or_default();
                *count = count.saturating_add(1);
            }
        }
        for record in self.cs.held_spell_casts.values_mut() {
            record.settle(self.rules.held_oracle_cap(&record.card_id));
        }
    }

    fn record_held_spell(&mut self, card_id: &str, observation: PlayTargetObservation) {
        for (eid, record) in &mut self.cs.held_spell_casts {
            if !self.cs.my_hand.contains_key(eid) {
                continue;
            }
            let cap = self.rules.held_oracle_cap(&record.card_id);
            if cap.is_some_and(|c| record.spells.len() >= c) {
                continue;
            }
            if record.pending.len() >= MAX_PENDING_CASTS {
                record.incomplete = true;
            } else if !record.incomplete {
                record.pending.push(HeldSpellCast {
                    card_id: card_id.to_owned(),
                    observation: observation.clone(),
                });
            }
            record.settle(cap);
        }
    }

    /// TS `noteMatchPlay`（L9 环形缓冲）。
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

    /// TS `dbfOf`。
    pub(super) fn dbf_of(&mut self, card_id: &str) -> Option<i64> {
        self.deck.dbf_of(&*self.cards, card_id)
    }

    /// TS `oppDbfOf`：没导入对手卡组时一律 `None`。
    pub(super) fn opp_dbf_of(&mut self, card_id: &str) -> Option<i64> {
        if !self.cs.history.opp_deck_imported {
            return None;
        }
        self.cs.history.opp_deck.dbf_of(&*self.cards, card_id)
    }

    /// TS `oppDecRemaining`。
    pub(super) fn opp_dec_remaining(&mut self, card_id: &str) {
        let Some(dbf) = self.opp_dbf_of(card_id) else {
            return;
        };
        if let Some(e) = self.cs.history.opp_deck.get_mut(dbf) {
            if e.remaining > 0 {
                e.remaining -= 1;
            }
        }
    }

    /// TS `oppIncRemaining`。
    fn opp_inc_remaining(&mut self, card_id: &str) {
        let Some(dbf) = self.opp_dbf_of(card_id) else {
            return;
        };
        if let Some(e) = self.cs.history.opp_deck.get_mut(dbf) {
            if e.remaining < e.initial {
                e.remaining += 1;
            }
        }
    }

    /// 我方牌库一张牌（身份已知）离库的扣账：生成牌只扣 created；卡组里还有卡库解析不出的新卡、
    /// 而这张卡库也查不到时（补丁日，B2-09）先记进 `my_unresolved_draws` 不扣——不知道它是不是
    /// 那一行，等卡库更新后由 [`Tracker::refresh_names`] 重算；其余按卡组条目扣。
    fn debit_my_deck_card(&mut self, entity_id: i64, card_id: &str) {
        if self.cs.my_deck_generated.contains(&entity_id) {
            self.dec_created_only(card_id);
        } else if self.cards.get_by_alias(card_id).is_none() && self.deck_has_unresolved_entries() {
            self.cs
                .history
                .my_unresolved_draws
                .insert(entity_id, card_id.to_string());
        } else {
            self.dec_remaining(card_id);
        }
    }

    /// 卡组条目里有卡库解析不出的 dbf（补丁日卡库落后，B2-09）。
    fn deck_has_unresolved_entries(&self) -> bool {
        self.deck
            .values()
            .any(|e| e.remaining > 0 && self.cards.get_by_dbf(e.dbf_id).is_none())
    }

    /// 卡库换了一份之后重算 `my_unresolved_draws`（B2-09）：现在解析得出、且在卡组里的补扣那一行；
    /// 解析得出却不在卡组里（或卡组已全部解析、这张仍查不到）的是卡组外的牌，还在手里就补记
    /// 「获得·异职业」；仍无从判断的留待下次。
    pub(super) fn reconcile_unresolved_draws(&mut self) {
        let pending = std::mem::take(&mut self.cs.history.my_unresolved_draws);
        for (entity_id, card_id) in pending {
            let known = self.cards.get_by_alias(&card_id).is_some();
            if !known && self.deck_has_unresolved_entries() {
                self.cs
                    .history
                    .my_unresolved_draws
                    .insert(entity_id, card_id);
                continue;
            }
            if known && self.dbf_of(&card_id).is_some() {
                self.dec_remaining(&card_id);
            } else if self.cs.my_hand.contains_key(&entity_id) {
                self.cs.my_hand_gained.insert(
                    entity_id,
                    HandGained {
                        card_id,
                        foreign: true,
                    },
                );
            }
        }
    }

    /// TS `decRemaining`。
    fn dec_remaining(&mut self, card_id: &str) {
        if let Some(e) = self.deck.entry_of_mut(&*self.cards, card_id) {
            if e.remaining > 0 {
                e.remaining -= 1;
                return;
            }
        }
        self.dec_created_only(card_id);
    }

    /// TS `decCreatedOnly`。
    fn dec_created_only(&mut self, card_id: &str) {
        let cur = self.cs.created.get(card_id).copied().unwrap_or(0);
        if cur > 0 {
            self.cs.created.insert(card_id.to_string(), cur - 1);
            return;
        }
        // 隐藏洗入的牌离开牌库时才揭示身份：从未知桶扣
        let unk = self.cs.created.get("?").copied().unwrap_or(0);
        if unk > 0 {
            self.cs.created.insert("?".to_string(), unk - 1);
        }
    }

    /// TS `isAzalinaCopy`（裂魂者阿扎莉娜）：创建者在 `deckModel.json` 的 `setupDeckCopyCreators`
    /// 里（TD-E-109，此前写死 `JAIL_430`）。规则表的集成测试直接读它，所以留 `pub`。
    pub fn is_azalina_copy(
        &self,
        creator_card_id: Option<&str>,
        creator_dbf_id: Option<i64>,
    ) -> bool {
        let by_dbf = creator_dbf_id.and_then(|d| self.card_id_of_dbf(d));
        let id = by_dbf.or_else(|| creator_card_id.map(str::to_string));
        id.is_some_and(|id| self.rules.copies_deck_at_setup(&id))
    }

    /// TS `incRemaining`。
    fn inc_remaining(&mut self, card_id: &str) {
        if let Some(e) = self.deck.entry_of_mut(&*self.cards, card_id) {
            if e.remaining < e.initial {
                e.remaining += 1;
                return;
            }
        }
        self.inc_created(card_id);
    }

    /// TS `incCreated`。
    fn inc_created(&mut self, card_id: &str) {
        let key = if card_id.is_empty() { "?" } else { card_id };
        let cur = self.cs.created.get(key).copied().unwrap_or(0);
        self.cs.created.insert(key.to_string(), cur + 1);
    }

    /// TS `learnPremium`。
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

    /// TS `constructedFormat`：生成 / 发现池（收藏池生成规则）的格式档。
    ///
    /// 与奥秘池共用 `Tracker::card_pool_format` 的分支表，按「本局生成的牌」取：B2-05 当初只改了
    /// 奥秘池，这里仍把经典模式（`FT_CLASSIC`）当狂野，而狂野池恰好排除 `VANILLA`——经典局里收藏池
    /// 生成牌的候选一张经典卡都没有（IR2-I2-03）。竞技场照旧放宽到狂野（与有来源奥秘同口径，
    /// 竞技场生成 / 发现是否受当季竞技场池限制未证）。集成测试据此核对格式判定，所以留 `pub`。
    #[must_use]
    pub fn constructed_format(&self) -> CardPoolFormat {
        self.card_pool_format(true)
    }

    /* ═══════════ Oracle 持有期 ═══════════ */

    /// TS `touchHeldOracle`。
    fn touch_held_oracle(&mut self, entity_id: i64, card_id: &str, reset_spells: bool) {
        let has_rec = self.cs.held_spell_casts.contains_key(&entity_id);
        // synthesized FULL_ENTITY 可先以匿名 CREATED→HAND 到达
        if card_id.is_empty()
            && reset_spells
            && self.cs.reconnect_held_replay.contains(&entity_id)
            && has_rec
        {
            return;
        }
        if self.rules.oracle_of(card_id) != Some(crate::types::OracleKind::Held3) {
            self.cs.reconnect_held_replay.shift_remove(&entity_id);
            self.cs.held_spell_casts.shift_remove(&entity_id);
            return;
        }
        let rec_card_id = self
            .cs
            .held_spell_casts
            .get(&entity_id)
            .map(|r| r.card_id.clone());
        let replaying_same_held_entity = reset_spells
            && self.cs.reconnect_held_replay.shift_remove(&entity_id)
            && rec_card_id.as_deref() == Some(card_id);
        if !reset_spells && has_rec && self.cs.reconnect_held_replay.contains(&entity_id) {
            // 匿名重放已由 SHOW 确认身份
            self.cs.reconnect_held_replay.shift_remove(&entity_id);
            if rec_card_id.as_deref() != Some(card_id) {
                self.cs.held_spell_casts.insert(
                    entity_id,
                    HeldSpellCasts {
                        card_id: card_id.to_string(),
                        spells: Vec::new(),
                        ..Default::default()
                    },
                );
                return;
            }
        }
        if !has_rec || (reset_spells && !replaying_same_held_entity) {
            self.cs.held_spell_casts.insert(
                entity_id,
                HeldSpellCasts {
                    card_id: card_id.to_string(),
                    spells: Vec::new(),
                    ..Default::default()
                },
            );
        } else if let Some(rec) = self.cs.held_spell_casts.get_mut(&entity_id) {
            rec.card_id = card_id.to_string();
        }
    }

    /// TS `noteOraclePlay`：我方成功打出（未被反制）的非法术牌的 oracle 记账。法术不走这里——
    /// 调用方按类型分流，持有期记录由 `record_spell_cast` 按真实封口观测记，不在这里当作已成功。
    fn note_oracle_play(&mut self, card_id: &str, mechanics: Option<&[String]>) {
        // 31.4.2 起摄影师与快照每局仅生效一次；拍快照的牌在 `oracles.json` 的 `fizzleSources`（TD-E-109）
        if self.rules.fizzle_source(card_id) && self.cs.fizzle_snapshot.is_none() {
            self.cs.fizzle_snapshot = Some(self.cs.my_hand.values().cloned().collect());
        }
        let has_battlecry = mechanics.is_some_and(|m| m.iter().any(|x| x == "BATTLECRY"));
        if has_battlecry && self.rules.oracle_of(card_id) != Some(crate::types::OracleKind::Macaw) {
            self.cs.last_battlecry_card_id = Some(card_id.to_string());
        }
    }

    /* ═══════════ 手牌附魔（TS hs/handPools 的四个状态迁移） ═══════════ */

    /// TS `applyHandAttach`。
    fn apply_hand_attach(
        &mut self,
        ench_id: i64,
        parent_id: i64,
        card_id: Option<String>,
        parent_in_opp_hand: bool,
    ) {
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

    /// TS `adoptHandBuffs`。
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

    /// TS `detachEnchant`。
    fn detach_enchant(&mut self, ench_id: i64) {
        let parent = self.cs.ench_parent.shift_remove(&ench_id);
        self.cs.ench_cards.shift_remove(&ench_id);
        if let Some(parent) = parent {
            if let Some(m) = self.cs.history.opp_hand_buffs.get_mut(&parent) {
                m.shift_remove(&ench_id);
            }
        }
    }

    /// TS `clearHandBuffs`。
    fn clear_hand_buffs(&mut self, parent_id: i64) {
        self.cs.history.opp_hand_buffs.shift_remove(&parent_id);
    }

    /* ═══════════ 本回合窗口量（R12：亚基巨怪 / 狡诈的郊狼） ═══════════ */

    /// 亚基巨怪（`BE_721`，R12）：本回合打出的连击牌按打出方记一张。口径同 `cards_played_this_turn.mine`——
    /// 从手牌经 PLAY 块打出，被反制的也算（Firestone 用打出记录）；连击看卡库 `COMBO`。卡库查不到的牌、补充事实未知
    ///（`MechanicFacts::Unknown`）且卡面没写连击的牌可能另带连击，不能当「不是连击」给确定值：记进
    /// `combo_unknown_this_turn`，这一侧本回合的数整个不出（口径同本局的 `count_played_combo`，CDB-2；复审 G2-L2c-1）。
    /// 回溯重放的同一张不是第二次打出（B2-06）：要在 `note_my_play` / `note_opp_play` 把它登进 `turn_played`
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

    /// 狡诈的郊狼（`TIME_047`，R12）：英雄每受到一次伤害按英雄的控制者记一次。每条 `Meta=DAMAGE` 的受击者各算
    /// 一次（一次多目标各记各的），量含被护甲吸收的部分；0 伤害与非当前英雄解析器已滤掉，这里再守一道。
    fn note_hero_hit_this_turn(&mut self, ev: DamageEv) {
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

/// TS `cardHasMechanic`（大小写不敏感）。
#[must_use]
pub(super) fn card_has_mechanic(card: Option<&crate::cards_db::CardData>, mechanic: &str) -> bool {
    card.and_then(|c| c.mechanics.as_ref())
        .is_some_and(|m| m.iter().any(|x| x.eq_ignore_ascii_case(mechanic)))
}

/// TS `cardIsElemental`（大小写不敏感）。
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
        block_ctx: ev.block_ctx.clone(),
    }
}

#[cfg(test)]
mod tests {
    use crate::cards_db::CardData;
    use crate::events::PowerEvent as E;
    use crate::log::power::PowerLogParser as P;
    use crate::test_support::scenario::{card, header, lines, power, ready};
    use crate::test_support::MapCardsDb;
    use crate::tracker::Tracker;
    use indexmap::IndexSet;

    const BOTH: [usize; 2] = [1, usize::MAX];

    /// 第 3 回合我方回合：对手英雄 11 与两个未知奥秘 50 / 51，我方场上随从 60、手里法术 100。
    const OPEN: &str = "@1 STEP=MAIN_READY
@1 TURN=3
@2 CURRENT_PLAYER=1
+11 HERO_08
:t=H
:p=2
:z=PLAY
+50
:t=S
:p=2
:z=SECRET
+51
:t=S
:p=2
:z=SECRET
+60 M1
:t=M
:p=1
:z=PLAY
+100 FB
:t=S
:p=1
:z=HAND";

    /// 客户端内重连重打的 CREATE_GAME（第 3 回合我方回合），后接全量实体快照。
    const RECREATE: &str = "CREATE_GAME
    GameEntity EntityID=1
        tag=CARDTYPE value=GAME
        tag=TURN value=3
        tag=STEP value=MAIN_ACTION
    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
        tag=CONTROLLER value=1
        tag=CARDTYPE value=PLAYER
        tag=CURRENT_PLAYER value=1
    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
        tag=CONTROLLER value=2
        tag=CARDTYPE value=PLAYER";

    /// 施放 100 至公开法术区移动（尚无 BLOCK_END）。
    const CAST_OPEN: &str = ">PLAY 100 0\n@100 z=PLAY\n@100 z=GRAVEYARD";

    fn secret(id: &str, dbf_id: i64) -> CardData {
        CardData {
            mechanics: Some(vec!["SECRET".into()]),
            ..card(id, dbf_id, "SPELL")
        }
    }

    fn table(log: &str, chunk: usize) -> Tracker {
        let rules = crate::rules::RuleSet::load(
            &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"),
        );
        let cards = MapCardsDb::from_cards([
            card("FB", 1, "SPELL"),
            card("M1", 2, "MINION"),
            secret("EX1_610", 3),
            secret("EX1_611", 4),
            secret("KAR_004", 5),
        ]);
        let mut t = ready(Tracker::new(Box::new(cards)).with_rules(Box::new(rules)));
        let mut p = P::new();
        t.feed_power_events(&header(&mut p), false, true);
        t.feed_power_events(
            &[E::LocalPlayer {
                player_id: 1,
                name: Some("Alice#111".into()),
            }],
            false,
            true,
        );
        power(&mut p, &mut t, &format!("{OPEN}\n{log}"), chunk);
        t
    }

    fn elims(t: &Tracker, entity_id: i64) -> IndexSet<String> {
        t.cs.active_secrets
            .get(&entity_id)
            .cloned()
            .unwrap_or_default()
    }

    #[test]
    fn finished_spell_inference_survives_a_later_attack_trigger() {
        let log = format!(
            "{CAST_OPEN}\n.\n>ATTACK 60 11\n>TRIGGER 50 0 SECRET\n~50 EX1_611\n:z=GRAVEYARD\n.\n."
        );
        let [line, batch] = BOTH.map(|chunk| elims(&table(&log, chunk), 51));
        assert_eq!(line, batch);
        assert!(batch.contains("EX1_287"), "施法无响应：{batch:?}");
        assert!(!batch.contains("EX1_610"), "奥秘响应了这次攻击：{batch:?}");
    }

    /// 扰咒术：法术以随从为目标、封口未被反制才排除；以英雄为目标不排除。
    #[test]
    fn spellbender_needs_a_spell_on_a_minion() {
        for (target, on_minion) in [(60, true), (11, false)] {
            let log = format!(
                ">PLAY 100 {target}\n@100 CARD_TARGET={target}\n@100 z=PLAY\n@100 z=GRAVEYARD\n.\n@1 TURN=4\n@3 CURRENT_PLAYER=1"
            );
            let [line, batch] = BOTH.map(|chunk| elims(&table(&log, chunk), 51));
            assert_eq!(line, batch);
            assert!(batch.contains("EX1_287"), "target={target}: {batch:?}");
            assert_eq!(
                batch.contains("tt_010"),
                on_minion,
                "target={target}: {batch:?}"
            );
        }
    }

    #[test]
    fn own_secret_trigger_keeps_inferences_about_opponent_secrets() {
        let log = format!(
            "+70 EX1_610\n:t=S\n:p=1\n:z=SECRET\n{CAST_OPEN}\n.\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n>TRIGGER 70 0 SECRET\n@70 z=GRAVEYARD\n."
        );
        let [line, batch] = BOTH.map(|chunk| {
            let t = table(&log, chunk);
            (elims(&t, 51), t.cs.pending_secret_elims.len())
        });
        assert_eq!(line, batch);
        assert!(batch.0.contains("EX1_287"), "{:?}", batch.0);
    }

    #[test]
    fn secret_answering_the_spell_voids_its_inference() {
        let log = format!("{CAST_OPEN}\n>TRIGGER 50 0 SECRET\n~50 KAR_004\n:z=GRAVEYARD\n.\n.");
        let [line, batch] = BOTH.map(|chunk| elims(&table(&log, chunk), 51));
        assert_eq!(line, batch);
        assert!(!batch.contains("EX1_287"), "{batch:?}");
    }

    /// 对手奥秘触发：直接成块，或嵌在我方随从的触发块里。
    const SECRET_TRIGGERS: [&str; 2] = [
        "BLOCK_START BlockType=TRIGGER Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=1 cardId= player=2] EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1 TriggerKeyword=SECRET
    SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=1 cardId= player=2] CardID=EX1_295
        tag=CONTROLLER value=2
        tag=CARDTYPE value=SPELL
        tag=ZONE value=SECRET
    TAG_CHANGE Entity=[entityName=Ice Block id=50 zone=SECRET zonePos=1 cardId=EX1_295 player=2] tag=ZONE value=GRAVEYARD
BLOCK_END",
        "BLOCK_START BlockType=TRIGGER Entity=[entityName=M1 id=60 zone=PLAY zonePos=1 cardId=M1 player=1] EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1 TriggerKeyword=TRIGGER_VISUAL
    BLOCK_START BlockType=TRIGGER Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=1 cardId= player=2] EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1 TriggerKeyword=SECRET
        SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=1 cardId= player=2] CardID=EX1_295
            tag=CONTROLLER value=2
            tag=CARDTYPE value=SPELL
            tag=ZONE value=SECRET
        TAG_CHANGE Entity=[entityName=Ice Block id=50 zone=SECRET zonePos=1 cardId=EX1_295 player=2] tag=ZONE value=GRAVEYARD
    BLOCK_END
BLOCK_END",
    ];

    /// 同一段触发放在法术自己的 PLAY 块里是回应，放在 PLAY 封口之后的根块里不是。
    #[test]
    fn secret_trigger_root_decides_the_spell_inference() {
        for trigger in SECRET_TRIGGERS {
            for (log, answered) in [
                (format!("{CAST_OPEN}\n{trigger}\n."), true),
                (format!("{CAST_OPEN}\n.\n{trigger}"), false),
            ] {
                let [line, batch] = BOTH.map(|chunk| {
                    let t = table(&log, chunk);
                    (
                        elims(&t, 51),
                        t.cs.history.secret_triggers.get(&2).map(|s| s.len()),
                    )
                });
                assert_eq!(line, batch, "{log}");
                let (elims, triggers) = batch;
                assert_eq!(triggers, Some(1), "{log}");
                assert_eq!(elims.contains("EX1_287"), !answered, "{log}\n{elims:?}");
            }
        }
    }

    /// 根动作里嵌套的施放，已封口而根动作未结束：同一根动作里的奥秘触发仍可能是在回应它；
    /// 根动作结束后没有触发，就在下一个动作边界落定。
    #[test]
    fn nested_cast_waits_for_its_root_action() {
        let nested = ">POWER 60 0\n>PLAY 100 0\n@100 z=PLAY\n@100 z=GRAVEYARD\n.";
        let answered = format!("{nested}\n>TRIGGER 50 0 SECRET\n~50 KAR_004\n:z=GRAVEYARD\n.\n.");
        let unanswered = format!("{nested}\n.\n>ATTACK 60 11\n.");
        for (log, inferred) in [(answered, false), (unanswered, true)] {
            let [line, batch] = BOTH.map(|chunk| elims(&table(&log, chunk), 51));
            assert_eq!(line, batch, "{log}");
            assert_eq!(batch.contains("EX1_287"), inferred, "{log}\n{batch:?}");
        }
    }

    #[test]
    fn unsealed_play_is_unknown_after_reconnect() {
        let reconnect = E::GameStart {
            synthesized: None,
            reconnect: Some(true),
            log_time: None,
        };
        let [line, batch] = BOTH.map(|chunk| {
            let mut t = table(CAST_OPEN, chunk);
            assert_eq!(t.cs.history.pending_spell_casts.len(), 1, "PLAY 尚未封口");
            assert!(!t.cs.pending_secret_elims.is_empty());
            t.feed_power_events(std::slice::from_ref(&reconnect), false, true);
            let after_reconnect = (
                t.cs.history.pending_spell_casts.len(),
                t.cs.pending_secret_elims.len(),
            );
            let turns = [(4, 2), (5, 1)].map(|(turn, current_player_id)| E::Turn {
                turn,
                current_player_id,
            });
            t.feed_power_events(&turns, false, true);
            (
                after_reconnect,
                t.cs.history.pending_spell_casts.len(),
                t.cs.history.unconfirmed_spells.mine.clone(),
                t.counters_vm().map(|c| c.my_spells_played),
            )
        });
        assert_eq!(line, batch);
        let (after_reconnect, pending, unconfirmed, spells_played) = batch;
        assert_eq!(after_reconnect, (0, 0));
        assert_eq!(pending, 0);
        assert_eq!(unconfirmed.get("FB"), Some(&1), "结果未知");
        assert_eq!(spells_played, Some(0));
    }

    #[test]
    fn unsealed_play_is_unknown_after_leaving_and_reconnecting() {
        let [line, batch] = BOTH.map(|chunk| {
            let mut t = table(CAST_OPEN, chunk);
            t.on_scene(Some("GAMEPLAY".into()));
            t.on_scene(Some("HUB".into()));
            t.feed_power_events(
                &[
                    E::GameStart {
                        synthesized: None,
                        reconnect: Some(true),
                        log_time: None,
                    },
                    E::LocalPlayer {
                        player_id: 1,
                        name: Some("Alice#111".into()),
                    },
                    E::Turn {
                        turn: 3,
                        current_player_id: 1,
                    },
                ],
                false,
                true,
            );
            (
                t.cs.history.pending_spell_casts.len(),
                t.cs.history.unconfirmed_spells.mine.clone(),
                t.spell_results_lost(true),
            )
        });
        assert_eq!(line, batch);
        let (pending, unconfirmed, lost) = batch;
        assert_eq!(pending, 0);
        assert_eq!(unconfirmed.get("FB"), Some(&1), "结果未知");
        assert!(lost);
    }

    /// 手里有持有期 oracle 101 时施放 100，再嵌套到解析器块栈上限（64 层）：PLAY 被驱逐，再也封不了口。
    fn abandoned_cast(chunk: usize) -> Tracker {
        let log = format!(
            "+101 TSC_087\n:t=M\n:p=1\n:z=HAND\n{CAST_OPEN}\n{}",
            ">POWER 1 0\n".repeat(64)
        );
        table(&log, chunk)
    }

    #[test]
    fn abandoned_cast_moves_to_the_unknown_bucket() {
        let [line, batch] = BOTH.map(|chunk| {
            let t = abandoned_cast(chunk);
            (
                t.cs.history.pending_spell_casts.len(),
                t.cs.history.unconfirmed_spells.mine.clone(),
                t.spell_results_lost(true),
                t.cs.play_timeline.has_gap(),
            )
        });
        assert_eq!(line, batch);
        let (pending, unconfirmed, lost, gap) = batch;
        assert_eq!(pending, 0, "不等回合结束");
        assert_eq!(unconfirmed.get("FB"), Some(&1));
        assert!(lost && gap);
    }

    #[test]
    fn abandoned_cast_voids_its_secret_inference() {
        let [line, batch] = BOTH.map(|chunk| {
            let t = abandoned_cast(chunk);
            (
                t.cs.pending_secret_elims.iter().any(|p| p.play.is_some()),
                elims(&t, 51),
            )
        });
        assert_eq!(line, batch);
        assert!(!batch.0, "推断不滞留");
        assert!(!batch.1.contains("EX1_287"), "{:?}", batch.1);
    }

    #[test]
    fn abandoned_cast_leaves_held_history_incomplete() {
        let [line, batch] = BOTH.map(|chunk| {
            let t = abandoned_cast(chunk);
            t.cs.held_spell_casts
                .get(&101)
                .map(|r| (r.spells.clone(), r.pending.len(), r.incomplete))
        });
        assert_eq!(line, batch);
        assert_eq!(batch, Some((Vec::new(), 0, true)));
    }

    /// H-122：法术的持有期记录只由 `record_spell_cast` 按真实封口观测记一次——施放 FB 封口后，
    /// 手里的持有期 oracle 101 恰好记到一条 FB，没有别处再补一条「已成功」的重复记录。
    #[test]
    fn a_sealed_cast_is_held_exactly_once() {
        let log = format!("+101 TSC_087\n:t=M\n:p=1\n:z=HAND\n{CAST_OPEN}\n.");
        let [line, batch] = BOTH.map(|chunk| {
            let t = table(&log, chunk);
            t.cs.held_spell_casts
                .get(&101)
                .map(|r| (r.spells.clone(), r.pending.len(), r.incomplete))
        });
        assert_eq!(line, batch);
        assert_eq!(batch, Some((vec!["FB".to_owned()], 0, false)));
    }

    #[test]
    fn unsealed_play_is_unknown_once_its_turn_ends() {
        let log = format!("{CAST_OPEN}\n@1 TURN=4\n@3 CURRENT_PLAYER=1");
        let [line, batch] = BOTH.map(|chunk| {
            let t = table(&log, chunk);
            (
                t.cs.history.pending_spell_casts.len(),
                t.cs.pending_secret_elims.iter().any(|p| p.play.is_some()),
                t.cs.history.unconfirmed_spells.mine.clone(),
                (
                    t.cs.play_timeline.complete(true),
                    t.cs.play_timeline.has_gap(),
                ),
            )
        });
        assert_eq!(line, batch);
        assert_eq!(batch.0, 0);
        assert!(!batch.1, "施法的推断不滞留");
        assert_eq!(batch.2.get("FB"), Some(&1), "结果未知");
        assert_eq!(batch.3, (false, true), "施放历史有缺口");
    }

    #[test]
    fn reconnect_snapshot_drops_state_lost_while_disconnected() {
        let mut t = ready(Tracker::new(Box::new(MapCardsDb::from_cards([
            card("HERO_01", 1, "HERO"),
            card("M1", 2, "MINION"),
        ]))));
        let mut p = P::new();
        t.feed_power_events(&header(&mut p), false, true);
        t.feed_power_events(
            &[E::LocalPlayer {
                player_id: 1,
                name: Some("Alice#111".into()),
            }],
            false,
            true,
        );
        power(
            &mut p,
            &mut t,
            "@1 STEP=MAIN_READY
@1 TURN=3
@2 CURRENT_PLAYER=1
+10 HERO_01
:t=H
:p=1
:z=PLAY
:HEALTH=30
:DAMAGE=4
:ARMOR=5
+60 M1
:t=M
:p=1
:z=PLAY
:TAUNT=1
:DIVINE_SHIELD=1
+80 M1
:t=M
:p=1
:z=HAND
:ATK=5
@1 STEP=MAIN_ACTION",
            1,
        );
        assert_eq!(t.cs.entity_keywords[&60].get("DIVINE_SHIELD"), Some(&true));
        assert_eq!(t.cs.hand_attack.get(&80), Some(&5));
        assert!(t.cs.hero_vitals[&1].armor_known);
        power(
            &mut p,
            &mut t,
            &format!(
                "{RECREATE}
+10 HERO_01
:t=H
:p=1
:z=PLAY
:HEALTH=30
+60 M1
:t=M
:p=1
:z=PLAY
:TAUNT=1
+80 M1
:t=M
:p=1
:z=HAND
@1 STEP=MAIN_ACTION"
            ),
            usize::MAX,
        );
        let keywords = t.cs.entity_keywords.get(&60).cloned().unwrap_or_default();
        assert_ne!(keywords.get("DIVINE_SHIELD"), Some(&true), "{keywords:?}");
        assert_eq!(keywords.get("TAUNT"), Some(&true));
        let board = t.board_vm().expect("场上有随从");
        let minion = board
            .mine
            .iter()
            .find(|m| m.entity_id == 60)
            .expect("随从 60 仍在场");
        assert_eq!((minion.divine_shield, minion.taunt), (None, Some(true)));
        assert_eq!(t.cs.hand_attack.get(&80), None);
        let hero = t.cs.hero_vitals[&1];
        assert_eq!(
            (hero.health, hero.damage, hero.armor_known),
            (Some(30), 0, false)
        );
    }

    /// 开局发进牌库的隐藏牌 70 之后带上费用 3；再由 `CHANGE_ENTITY` 以新身份 Y 移到手里：
    /// 换身份的区移动作废旧费用，解析器随后按新身份重新发布费用 5。两步分开喂，先验「作废」
    /// 再验「重发」——合在一批里看不出旧费用有没有被清掉，只会被 5 盖住。
    #[test]
    fn identity_change_on_a_zone_move_clears_the_cached_cost() {
        let mut t = ready(Tracker::new(Box::new(MapCardsDb::default())));
        let mut p = P::new();
        t.feed_power_events(&header(&mut p), false, true);
        t.feed_power_events(
            &[E::LocalPlayer {
                player_id: 1,
                name: Some("Alice#111".into()),
            }],
            false,
            true,
        );
        power(
            &mut p,
            &mut t,
            "+70\n:p=1\n:z=DECK\n@1 STEP=MAIN_READY\n@70 COST=3",
            usize::MAX,
        );
        assert_eq!(t.cs.entity_cost.get(&70), Some(&3));
        let moved = lines(&mut p, "!70 Y\n:COST=5\n:z=HAND\n@1 STEP=MAIN_ACTION");
        let zone_at = moved
            .iter()
            .position(|e| {
                matches!(
                    e,
                    E::Zone {
                        entity_id: 70,
                        identity_changed: true,
                        ..
                    }
                )
            })
            .expect("换身份的区移动");
        t.feed_power_events(&moved[..=zone_at], false, true);
        assert_eq!(
            t.cs.entity_cost.get(&70),
            None,
            "换身份的区移动作废旧身份的费用"
        );
        assert!(t.cs.deck_model_tainted.mine, "牌库里的牌变形了");
        t.feed_power_events(&moved[zone_at + 1..], false, true);
        assert_eq!(
            t.cs.entity_cost.get(&70),
            Some(&5),
            "解析器随后按新身份重新发布费用"
        );
    }

    #[test]
    fn turn_end_lands_a_finished_spell_inference() {
        let log = format!(
            "{CAST_OPEN}\n.\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n>TRIGGER 50 0 SECRET\n~50 EX1_611\n:z=GRAVEYARD\n."
        );
        let [line, batch] = BOTH.map(|chunk| elims(&table(&log, chunk), 51));
        assert_eq!(line, batch);
        assert!(batch.contains("EX1_287"), "施法无响应：{batch:?}");
    }

    /// 圣盾随从 60 → 客户端内重连 → 快照只列 TAUNT：圣盾是未知，不是“没有”，也不回落到牌面。
    #[test]
    fn reconnect_snapshot_leaves_unlisted_keywords_unknown() {
        let before = "@1 STEP=MAIN_READY
@1 TURN=3
@2 CURRENT_PLAYER=1
+60 K1
:t=M
:p=1
:z=PLAY
:TAUNT=1
:DIVINE_SHIELD=1
+80 K1
:t=M
:p=1
:z=HAND
:TAUNT=1
:DIVINE_SHIELD=1
+90
:t=M
:p=2
:z=HAND
@1 STEP=MAIN_ACTION";
        let after = format!(
            "{RECREATE}
+60 K1
:t=M
:p=1
:z=PLAY
:TAUNT=1
+80 K1
:t=M
:p=1
:z=HAND
+90
:t=M
:p=2
:z=HAND
@1 STEP=MAIN_ACTION"
        );
        let read = |t: &Tracker| {
            let hand = t.cs.keywords_unlisted(80);
            let board = t
                .board_vm()
                .and_then(|b| b.mine.into_iter().find(|m| m.entity_id == 60))
                .map(|m| (m.keywords, m.divine_shield, m.taunt));
            (
                t.cs.keywords_unlisted(60),
                hand,
                board,
                t.secret_ctx().actor_minions_in_play,
                t.cs.entity_keywords.get(&90).cloned(),
            )
        };
        let [line, batch] = BOTH.map(|chunk| {
            let mut t = ready(Tracker::new(Box::new(MapCardsDb::from_cards([CardData {
                mechanics: Some(vec!["TAUNT".into(), "DIVINE_SHIELD".into()]),
                ..card("K1", 2, "MINION")
            }]))));
            let mut p = P::new();
            t.feed_power_events(&header(&mut p), false, true);
            t.feed_power_events(
                &[E::LocalPlayer {
                    player_id: 1,
                    name: Some("Alice#111".into()),
                }],
                false,
                true,
            );
            power(&mut p, &mut t, before, chunk);
            let live = read(&t);
            power(&mut p, &mut t, &after, chunk);
            let redefined = read(&t);
            power(&mut p, &mut t, "@80 TAUNT=1", chunk);
            (live, redefined, read(&t).1)
        });
        assert_eq!(line, batch);
        let (live, redefined, retagged) = batch;
        let both = vec![
            crate::types::UiText::key("marker.TAUNT"),
            crate::types::UiText::key("marker.DIVINE_SHIELD"),
        ];
        assert_eq!(
            live,
            (
                false,
                false,
                Some((Some(both), Some(true), Some(true))),
                Some(1),
                None
            ),
            "现场看到的完整定义照常"
        );
        let (unlisted, hand, board, actor, hidden) = redefined;
        assert!(unlisted);
        assert!(hand, "快照重新定义的公开手牌关键词未知");
        assert!(retagged, "补发的 TAUNT 只是其中一部分");
        assert_eq!(
            board,
            Some((None, None, Some(true))),
            "关键词列表只知道一部分就不给；圣盾不显示"
        );
        assert_eq!(actor, None, "休眠与否未知，我方可作目标的随从数不出");
        assert_eq!(hidden, None, "未公开的手牌不是完整定义");
    }

    /// 客户端内重连快照重放 `entities`（场景行）：另起一个解析器从 [`RECREATE`] 重放，只把带
    /// `synthesized_snapshot` 的区移动喂给 `t`（与 `tracker::tests::opp_secret_and_minion` 同口径，
    /// 重连开局本身不喂，隔离快照重定义），返回重放后的解析器供快照之后的日志行使用。
    fn replay_snapshot(t: &mut Tracker, entities: &str) -> P {
        let mut p = P::new();
        let redefined: Vec<E> = lines(
            &mut p,
            &format!("{RECREATE}\n{entities}\n@1 STEP=MAIN_ACTION"),
        )
        .into_iter()
        .filter(|e| {
            matches!(
                e,
                E::Zone {
                    synthesized_snapshot: true,
                    ..
                }
            )
        })
        .collect();
        t.feed_power_events(&redefined, false, true);
        p
    }

    /// 场上随从 60（嘲讽 + 圣盾）与手牌 80（嘲讽），之后取一个动作检查点（块序 7），
    /// 再由快照重放把两者重新定义一次；返回重放后的解析器。
    fn snapshot_redefined_after_checkpoint(chunk: usize) -> (Tracker, P) {
        let mut t = ready(Tracker::new(Box::new(MapCardsDb::from_cards([card(
            "K1", 2, "MINION",
        )]))));
        let mut p = P::new();
        t.feed_power_events(&header(&mut p), false, true);
        t.feed_power_events(
            &[E::LocalPlayer {
                player_id: 1,
                name: Some("Alice#111".into()),
            }],
            false,
            true,
        );
        power(
            &mut p,
            &mut t,
            "@1 STEP=MAIN_READY
@1 TURN=3
@2 CURRENT_PLAYER=1
+60 K1
:t=M
:p=1
:z=PLAY
:TAUNT=1
:DIVINE_SHIELD=1
+80 K1
:t=M
:p=1
:z=HAND
:TAUNT=1
@1 STEP=MAIN_ACTION",
            chunk,
        );
        let checkpoint = E::ActionCheckpoint {
            entity_id: 80,
            block_seq: 7,
        };
        t.feed_power_events(&[checkpoint], false, true);
        let p = replay_snapshot(
            &mut t,
            "+60 K1\n:t=M\n:p=1\n:z=PLAY\n+80 K1\n:t=M\n:p=1\n:z=HAND",
        );
        (t, p)
    }

    #[test]
    fn rollback_restores_partial_keywords_with_the_keyword_table() {
        let [line, batch] = BOTH.map(|chunk| {
            let (mut t, _) = snapshot_redefined_after_checkpoint(chunk);
            let redefined = (t.cs.keywords_unlisted(60), t.cs.keywords_unlisted(80));
            t.feed_power_events(&[E::ActionRollback { block_seq: 7 }], false, true);
            (
                redefined,
                t.cs.keywords_unlisted(60),
                t.cs.entity_keywords.get(&60).cloned(),
            )
        });
        assert_eq!(line, batch);
        let (redefined, unlisted, keywords) = batch;
        assert_eq!(redefined, (true, true));
        assert!(!unlisted, "回到快照之前");
        let keywords = keywords.unwrap_or_default();
        assert_eq!(
            (keywords.get("TAUNT"), keywords.get("DIVINE_SHIELD")),
            (Some(&true), Some(&true))
        );
    }

    /// 快照之后 60 阵亡、80 在手里变形（`CHANGE_ENTITY`，解析器发出换身份的揭示）。
    #[test]
    fn leaving_or_transforming_forgets_partial_keywords_with_the_keyword_table() {
        let [line, batch] = BOTH.map(|chunk| {
            let (mut t, mut p) = snapshot_redefined_after_checkpoint(chunk);
            assert!(t.cs.keywords_unlisted(60) && t.cs.keywords_unlisted(80));
            power(
                &mut p,
                &mut t,
                "@60 z=GRAVEYARD\n!80 K2\n:z=HAND\n@1 STEP=MAIN_ACTION",
                chunk,
            );
            [60, 80].map(|id| {
                (
                    t.cs.keywords_unlisted(id),
                    t.cs.entity_keywords.contains_key(&id),
                )
            })
        });
        assert_eq!(line, batch);
        assert_eq!(batch, [(false, false); 2]);
    }

    /// 断线前：我方随从 60 受伤 2、62 攻击 4；对手随从 61 受伤 1；双方武器 70 / 71 各受伤 1。
    /// 重连快照不打印值为 0 的标签：60 被治满、62 攻击被降到 0 都不会以 0 出现。
    #[test]
    fn reconnect_snapshot_does_not_keep_combat_values_it_left_out() {
        let before = "@1 STEP=MAIN_READY
@1 TURN=3
@2 CURRENT_PLAYER=1
+60 M1
:t=M
:p=1
:z=PLAY
:ATK=3
:HEALTH=5
+61 M1
:t=M
:p=2
:z=PLAY
:ATK=2
:HEALTH=4
+62 M1
:t=M
:p=1
:z=PLAY
:ATK=4
:HEALTH=2
+70 W1
:t=W
:p=1
:z=PLAY
:ATK=3
:DURABILITY=2
+71 W1
:t=W
:p=2
:z=PLAY
:ATK=2
:DURABILITY=3
@60 DAMAGE=2
@61 DAMAGE=1
@70 DAMAGE=1
@71 DAMAGE=1
@1 STEP=MAIN_ACTION";
        let after = format!(
            "{RECREATE}
+60 M1
:t=M
:p=1
:z=PLAY
:ATK=3
:HEALTH=5
+61 M1
:t=M
:p=2
:z=PLAY
:ATK=2
:HEALTH=4
:DAMAGE=3
+62 M1
:t=M
:p=1
:z=PLAY
:HEALTH=2
+70 W1
:t=W
:p=1
:z=PLAY
:ATK=3
:DURABILITY=2
+71 W1
:t=W
:p=2
:z=PLAY
:ATK=2
:DURABILITY=3
:DAMAGE=2
@1 STEP=MAIN_ACTION"
        );
        let read = |t: &Tracker| {
            let board = t.board_vm().unwrap_or_default();
            let minion = |id: i64| {
                board
                    .mine
                    .iter()
                    .chain(&board.opp)
                    .find(|m| m.entity_id == id)
                    .map(|m| (m.atk, m.health))
            };
            let effects = t.effects_vm().unwrap_or_default();
            let weapon = |mine: bool| {
                let side = if mine { &effects.mine } else { &effects.opp };
                side.iter()
                    .find(|e| e.kind == crate::types::EffectKind::Weapon)
                    .map(|e| (e.durability, e.damage, e.atk_durability.clone()))
            };
            (
                [minion(60), minion(61), minion(62), minion(63)],
                [weapon(true), weapon(false)],
            )
        };
        let text = |s: &str| Some(crate::types::UiText::raw(s));
        let [line, batch] = BOTH.map(|chunk| {
            let mut t = ready(Tracker::new(Box::new(MapCardsDb::from_cards([
                card("M1", 2, "MINION"),
                card("W1", 3, "WEAPON"),
            ]))));
            let mut p = P::new();
            t.feed_power_events(&header(&mut p), false, true);
            t.feed_power_events(
                &[E::LocalPlayer {
                    player_id: 1,
                    name: Some("Alice#111".into()),
                }],
                false,
                true,
            );
            power(&mut p, &mut t, before, chunk);
            let live = read(&t);
            power(&mut p, &mut t, &after, chunk);
            let redefined = read(&t);
            power(
                &mut p,
                &mut t,
                ">TRIGGER 60 0\n@60 DAMAGE=0\n@70 DAMAGE=0\n+63 M1\n:t=M\n:p=1\n:z=PLAY\n:ATK=1\n:HEALTH=1\n.",
                chunk,
            );
            (live, redefined, read(&t))
        });
        assert_eq!(line, batch);
        let (live, redefined, retagged) = batch;
        assert_eq!(
            live,
            (
                [
                    Some((Some(3), Some(3))),
                    Some((Some(2), Some(3))),
                    Some((Some(4), Some(2))),
                    None
                ],
                [
                    Some((Some(2), Some(1), text("3/1"))),
                    Some((Some(3), Some(1), text("2/2")))
                ],
            )
        );
        assert_eq!(
            redefined,
            (
                [
                    Some((Some(3), None)),
                    Some((Some(2), Some(1))),
                    Some((None, None)),
                    None
                ],
                [
                    Some((None, None, text("3"))),
                    Some((Some(3), Some(2), text("2/1")))
                ],
            ),
            "快照没给的伤害 / 攻击是未知，给了的照用"
        );
        assert_eq!(
            retagged.0[0],
            Some((Some(3), Some(5))),
            "之后的 DAMAGE=0 让它重新可知"
        );
        assert_eq!(
            retagged.0[3],
            Some((Some(1), Some(1))),
            "快照之后实时入场的随从没给 DAMAGE 就是没受伤"
        );
        assert_eq!(retagged.1[0], Some((Some(2), Some(0), text("3/2"))));
    }
}
