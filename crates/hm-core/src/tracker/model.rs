//! 会话之外的纯数据结构与纯函数。

use indexmap::{IndexMap, IndexSet};

use crate::cards_db::{CardData, CardsDb, RuneCost};
use crate::collate::{compare_card_name, compare_key};
use crate::events::PlayResolution;
use crate::rules::deck_affect::{PlayerEffectMode, PlayerEffectRule};
use hm_contract::types::{
    DeckKnownCardVM, DeckPosition, DeckPositionNamed, EffectKind, EffectVM, GameVM, GraveKind,
    MatchTimelinePlay, SpellSchoolCountVM, UnsupportedMode,
};

use super::session::DeckKnownEntry;

/// 我方 / 对手卡组里的一条。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DeckEntry {
    pub dbf_id: i64,
    pub initial: i64,
    pub remaining: i64,
    pub premium: Option<i64>,
}

/// 墓地一条。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GraveEntry {
    pub card_id: String,
    pub count: i64,
    pub kind: GraveKind,
    pub deaths: Vec<GraveDeath>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GraveDeath {
    pub entity_id: i64,
    pub turn: i64,
    pub seq: i64,
}

/// 对局内的打出顺序与施放顺序：反制牌保留在打出记录中，但不能进入施放候选。
#[derive(Debug, Clone, Default)]
pub struct PlayTimeline {
    played: Vec<MatchTimelinePlay>,
    casts: Vec<RecordedCast>,
    /// 环形缓冲丢弃过的最晚回合；更晚的回合不受溢出影响。
    played_dropped_turn: Option<i64>,
    casts_dropped_turn: Option<i64>,
    /// Records before the latest gap remain evidence, but cannot establish an
    /// exact last play or cast.
    played_floor: usize,
    cast_floor: usize,
    gap: HistoryGap,
    /// 整局每次施放的一方与目标，不受缓冲上限淘汰（[`PlayTimeline::character_casts`]）。
    cast_targets: Vec<CastTarget>,
}

#[derive(Debug)]
struct CastTarget {
    side: hm_contract::types::MatchSide,
    card_id: String,
    target: crate::events::PlayTargetObservation,
}

impl Clone for CastTarget {
    fn clone(&self) -> Self {
        Self {
            side: self.side,
            card_id: self.card_id.clone(),
            target: self.target.detached(),
        }
    }
}

/// 本局打出 / 施放历史的缺口（重连期间没有记录）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum HistoryGap {
    #[default]
    None,
    /// 缺口之后还没观测到回合号，任何回合窗口都不能确认完整。
    Pending,
    /// 缺口止于该回合：此后的回合完整，该回合及更早的可能缺记录。
    Through(i64),
}

#[derive(Debug)]
struct RecordedCast {
    play: MatchTimelinePlay,
    target: crate::events::PlayTargetObservation,
}

impl Clone for RecordedCast {
    fn clone(&self) -> Self {
        Self {
            play: self.play.clone(),
            target: self.target.detached(),
        }
    }
}

impl PlayTimeline {
    pub fn record(
        &mut self,
        play: MatchTimelinePlay,
        cast: bool,
        target: crate::events::PlayTargetObservation,
        limit: usize,
    ) -> bool {
        let truncated = self.played.len() >= limit;
        if truncated {
            let dropped = self.played.remove(0);
            self.played_dropped_turn = self.played_dropped_turn.max(Some(dropped.turn));
            self.played_floor = self.played_floor.saturating_sub(1);
        }
        if cast {
            if self.casts.len() >= limit {
                let dropped = self.casts.remove(0);
                self.casts_dropped_turn = self.casts_dropped_turn.max(Some(dropped.play.turn));
                self.cast_floor = self.cast_floor.saturating_sub(1);
            }
            self.cast_targets.push(CastTarget {
                side: play.side,
                card_id: play.card_id.clone(),
                target: target.clone(),
            });
            self.casts.push(RecordedCast {
                play: play.clone(),
                target,
            });
        }
        // 缺口之后的第一条记录发生在缺口结束之后，它的回合是缺口回合的上界。
        self.observe_turn(play.turn);
        self.played.push(play);
        truncated
    }

    /// 缺口之后的记录（缺口前的记录不能确定「最后一张」）。目标为 `None` 的施放结果未知：
    /// 可能成功也可能被反制，不是成功施放的凭据。
    pub(super) fn records(
        &self,
        casts: bool,
    ) -> impl Iterator<Item = (&MatchTimelinePlay, Option<crate::events::PlayTarget>)> {
        self.casts
            .iter()
            .skip(self.cast_floor)
            .filter(move |_| casts)
            .filter_map(|entry| match entry.target.resolution() {
                PlayResolution::Sealed {
                    countered: true, ..
                } => None,
                PlayResolution::Sealed { target, .. } => Some((&entry.play, Some(target))),
                PlayResolution::Pending | PlayResolution::Abandoned => Some((&entry.play, None)),
            })
            .chain(
                self.played
                    .iter()
                    .skip(self.played_floor)
                    .filter(move |_| !casts)
                    .map(|play| (play, Some(crate::events::PlayTarget::Unknown))),
            )
    }

    /// 自开局以来的记录齐全：没有溢出丢弃，也没有缺口；施放历史里也没有再也封不了口的 PLAY。
    pub(super) fn complete(&self, casts: bool) -> bool {
        self.dropped_turn(casts).is_none()
            && self.gap == HistoryGap::None
            && !(casts && self.abandoned_cast(None))
    }

    fn abandoned_cast(&self, turn: Option<i64>) -> bool {
        self.casts.iter().skip(self.cast_floor).any(|entry| {
            turn.is_none_or(|turn| entry.play.turn == turn)
                && entry.target.resolution() == PlayResolution::Abandoned
        })
    }

    /// 回合 `turn` 的全部记录都在：溢出丢弃与缺口都止于更早的回合。
    pub(super) fn turn_complete(&self, casts: bool, turn: i64) -> bool {
        let gap = match self.gap {
            HistoryGap::None => None,
            HistoryGap::Pending => return false,
            HistoryGap::Through(through) => Some(through),
        };
        self.dropped_turn(casts)
            .max(gap)
            .is_none_or(|floor| turn > floor)
            && !(casts && self.abandoned_cast(Some(turn)))
    }

    /// 这一方本局确定成功、目标是角色（不分敌我）的施放次数；还没封口的不算。历史有缺口（重连、施放结果丢失），
    /// 或这一方有再也封不了口的施放时，整局次数无从得知，返回 `None`。
    pub(super) fn character_casts(&self, side: hm_contract::types::MatchSide) -> Option<i64> {
        if self.gap != HistoryGap::None {
            return None;
        }
        let mut n: i64 = 0;
        for cast in self.cast_targets.iter().filter(|c| c.side == side) {
            match cast.target.resolution() {
                PlayResolution::Sealed {
                    countered: false,
                    target: crate::events::PlayTarget::Character { .. },
                } => n = n.saturating_add(1),
                PlayResolution::Abandoned => return None,
                PlayResolution::Sealed { .. } | PlayResolution::Pending => {}
            }
        }
        Some(n)
    }

    /// 这一方本局确定成功、目标是角色的施放卡面明细（供对角色施法计数器悬停预览）。
    pub(super) fn character_cast_cards(
        &self,
        side: hm_contract::types::MatchSide,
    ) -> indexmap::IndexMap<String, i64> {
        let mut counts = indexmap::IndexMap::new();
        for cast in self.cast_targets.iter().filter(|c| c.side == side) {
            if matches!(
                cast.target.resolution(),
                PlayResolution::Sealed {
                    countered: false,
                    target: crate::events::PlayTarget::Character { .. },
                }
            ) && !cast.card_id.is_empty()
            {
                *counts.entry(cast.card_id.clone()).or_insert(0) += 1;
            }
        }
        counts
    }

    /// 这一方当前回合打出的法术卡面明细（供女王守卫 / 凯尔萨斯计数器悬停预览）。
    pub(super) fn turn_cast_cards(
        &self,
        side: hm_contract::types::MatchSide,
        turn: i64,
    ) -> indexmap::IndexMap<String, i64> {
        let mut counts = indexmap::IndexMap::new();
        for cast in self.casts.iter().skip(self.cast_floor) {
            if cast.play.side != side || cast.play.turn != turn || cast.play.card_id.is_empty() {
                continue;
            }
            if !matches!(
                cast.target.resolution(),
                PlayResolution::Sealed {
                    countered: true,
                    ..
                }
            ) {
                *counts.entry(cast.play.card_id.clone()).or_insert(0) += 1;
            }
        }
        counts
    }

    /// 这一方本局确定成功、目标是己方角色（控制者等于 `side_pid`）的施放次数；缺口或未决遗弃返回 `None`。
    pub(super) fn friendly_character_casts(
        &self,
        side: hm_contract::types::MatchSide,
        side_pid: i64,
    ) -> Option<i64> {
        if self.gap != HistoryGap::None || side_pid <= 0 {
            return None;
        }
        let mut n: i64 = 0;
        for cast in self.cast_targets.iter().filter(|c| c.side == side) {
            match cast.target.resolution() {
                PlayResolution::Sealed {
                    countered: false,
                    target: crate::events::PlayTarget::Character { controller, .. },
                } if controller == side_pid => n = n.saturating_add(1),
                PlayResolution::Abandoned => return None,
                PlayResolution::Sealed { .. } | PlayResolution::Pending => {}
            }
        }
        Some(n)
    }

    /// 本局历史有缺口：缺口期间的打出 / 施放不在任何聚合计数里。
    pub(super) fn has_gap(&self) -> bool {
        self.gap != HistoryGap::None
    }

    /// 缺口与它止于的回合（悬浮层计数徽章的门）：无缺口 `None`；有缺口时给缺口之后观测到的
    /// 第一个回合号，还没观测到为 `turn: None`。
    pub(super) fn history_gap(&self) -> Option<crate::counters::badges::HistoryGap> {
        match self.gap {
            HistoryGap::None => None,
            HistoryGap::Pending => Some(crate::counters::badges::HistoryGap { turn: None }),
            HistoryGap::Through(turn) => {
                Some(crate::counters::badges::HistoryGap { turn: Some(turn) })
            }
        }
    }

    fn dropped_turn(&self, casts: bool) -> Option<i64> {
        if casts {
            self.casts_dropped_turn
        } else {
            self.played_dropped_turn
        }
    }

    /// 标记打出与施放历史的缺口（三条重连路径；施放结果丢失或待定施法溢出时同样调用，
    /// 那时打出记录本身并未缺失，按缺口处理只会更保守）。缺口回合由之后
    /// 观测到的第一个回合号确定（[`PlayTimeline::observe_turn`]）。
    pub(super) fn mark_history_gap(&mut self) {
        self.played_floor = self.played.len();
        self.cast_floor = self.casts.len();
        self.gap = HistoryGap::Pending;
    }

    /// 缺口之后观测到的第一个回合号就是缺口的回合下限。重连快照先重放
    /// GameEntity 的 TURN，标记缺口时的 `game.turn` 仍是断线前（或清零后）的值。
    pub(super) fn observe_turn(&mut self, turn: i64) {
        if self.gap == HistoryGap::Pending && turn > 0 {
            self.gap = HistoryGap::Through(turn);
        }
    }
}

impl std::ops::Deref for PlayTimeline {
    type Target = [MatchTimelinePlay];

    fn deref(&self) -> &Self::Target {
        &self.played
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct UldirRuneProgress {
    pub runes_played: RuneCost,
    pub known_since_entry: bool,
    pub entered_in_block: Option<i64>,
}

impl UldirRuneProgress {
    pub fn observe_play(&mut self, cost: Option<RuneCost>) {
        let Some(cost) = cost else {
            self.known_since_entry = false;
            return;
        };
        let seen = &mut self.runes_played;
        seen.blood = seen.blood.max(cost.blood);
        seen.frost = seen.frost.max(cost.frost);
        seen.unholy = seen.unholy.max(cost.unholy);
    }
}

/// 场上持续物一条。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EffectEntry {
    pub entity_id: i64,
    pub card_id: String,
    pub controller: i64,
    pub kind: EffectKind,
    pub progress: Option<i64>,
    pub total: Option<i64>,
    /// 最大耐久：武器的 DURABILITY 或 HEALTH，以及地标的 HEALTH。
    pub durability: Option<i64>,
    /// 武器与地标已消耗的耐久（DAMAGE）。
    pub damage: Option<i64>,
    pub atk: Option<i64>,
    pub cooldown: Option<i64>,
    /// 效果进入 PLAY 时的对局回合号（供卢妮等固定回合倒计时计算剩余回合）。
    pub entered_turn: Option<i64>,
    /// 喷发火山上公开火焰加成标记所属的控制者与回合。
    pub(in crate::tracker) fire_bonus_turn: Option<(i64, i64)>,
    pub(in crate::tracker) uldir_runes: Option<UldirRuneProgress>,
}

// 战棋结构（`BgHeroEntry` / `BgBoardSnap` / `BgMinionCombat` / `BG_BOARDS_MAX` 等）
// 在 [`crate::bg::session`]，不在本模块。

/// localPlayer 未解析时的事件环形缓冲上限。
pub const MAX_PENDING: usize = 4000;

/// 不占随从格的 CARDTYPE。
pub const NON_BOARD_OCCUPANCY_TYPES: [&str; 8] = [
    "WEAPON",
    "HERO",
    "HERO_POWER",
    "SPELL",
    "ENCHANTMENT",
    "GAME",
    "PLAYER",
    "LOCATION",
];

/// 该 CARDTYPE 是否不占随从格。
#[must_use]
pub fn is_non_board_occupancy_type(card_type: &str) -> bool {
    NON_BOARD_OCCUPANCY_TYPES.contains(&card_type)
}

/// 墓地表的键 `${cardId}\0${kind}`，`kind` 是 `GraveKind` 变体的小写名。
#[must_use]
pub(super) fn grave_key(card_id: &str, kind: GraveKind) -> String {
    let kind = match kind {
        GraveKind::Died => "died",
        GraveKind::Discarded => "discarded",
        GraveKind::Milled => "milled",
    };
    format!("{card_id}\0{kind}")
}

/// 墓地条目排序权重。
#[must_use]
pub fn grave_kind_order(kind: GraveKind) -> i64 {
    match kind {
        GraveKind::Died => 0,
        GraveKind::Discarded => 1,
        GraveKind::Milled => 2,
    }
}

/// 持续物排序权重。
#[must_use]
pub fn effect_kind_order(kind: EffectKind) -> i64 {
    match kind {
        EffectKind::Weapon => 0,
        EffectKind::Quest => 1,
        EffectKind::Location => 2,
        EffectKind::Permanent => 3,
        EffectKind::Conditional => 4,
        EffectKind::Temporary => 5,
        EffectKind::Objective => 6,
    }
}

/// Aggregate live player enchantments after routing them to the affected side.
pub(super) fn push_effect_vm(
    list: &mut Vec<EffectVM>,
    vm: EffectVM,
    player_effect: Option<&PlayerEffectRule>,
) {
    if let Some(rule) = player_effect {
        if let Some(existing) = list
            .iter_mut()
            .find(|row| row.kind == vm.kind && row.card_id == vm.card_id)
        {
            if !rule.unique && rule.mode != PlayerEffectMode::SpellSchools {
                existing.stacks = Some(existing.stacks.unwrap_or(1) + 1);
            }
            if vm.danger == Some(true) {
                existing.danger = Some(true);
            }
            return;
        }
    }
    list.push(vm);
}

pub use hm_contract::game_type::is_battlegrounds_type;
use hm_contract::game_type::{is_mercenaries_type, GameType};

/// 不记战绩的对局类型。
#[must_use]
pub fn is_unrecorded_game_type(game_type: Option<&str>) -> bool {
    let Some(gt) = game_type else { return false };
    if gt.is_empty() {
        return false;
    }
    gt == GameType::VsAi.as_str()
        || gt == GameType::Tutorial.as_str()
        || gt.ends_with("_AI")
        || gt.contains("_VS_AI")
        || gt.contains("_AI_VS_")
        || hm_contract::game_type::is_constructed_duos(Some(gt))
}

/// 日志不可完整跟踪的模式。
#[must_use]
pub fn unsupported_game_mode(game_type: Option<&str>) -> Option<UnsupportedMode> {
    // 构筑双人模式（37.0 预埋）只兜底——告警行提示，对手区可能混入队友
    if hm_contract::game_type::is_constructed_duos(game_type) {
        return Some(UnsupportedMode::Duos);
    }
    is_mercenaries_type(game_type).then_some(UnsupportedMode::Mercenaries)
}

/// 战绩是否落库。
#[must_use]
pub fn should_persist_match(game_type: Option<&str>, record_friendly_matches: bool) -> bool {
    !GameType::VsFriend.is(game_type) || record_friendly_matches
}

/// 空 `GameVM`。
#[must_use]
pub fn empty_game(in_game: bool) -> GameVM {
    GameVM {
        in_game,
        turn: 0,
        my_turn: false,
        my_think_sec: 0.0,
        opp_think_sec: 0.0,
        ..GameVM::default()
    }
}

/// 学派计数表 → 列表（按键的码点序）。
#[must_use]
pub fn schools_to_list(m: &IndexMap<String, i64>) -> Vec<SpellSchoolCountVM> {
    let mut out: Vec<SpellSchoolCountVM> = m
        .iter()
        .map(|(school, count)| SpellSchoolCountVM {
            school: school.clone(),
            count: *count,
        })
        .collect();
    out.sort_by(|a, b| compare_key(&a.school, &b.school));
    out
}

/// 备牌区剩余。
#[must_use]
pub fn sideboard_remaining(initial: i64, played: i64) -> i64 {
    (initial - played.max(0)).max(0)
}

const QUEST_MECHANICS: [&str; 3] = ["QUEST", "QUESTLINE", "SIDE_QUEST"];

fn has_quest_mechanic(card: &CardData) -> bool {
    card.mechanics
        .as_ref()
        .is_some_and(|m| m.iter().any(|x| QUEST_MECHANICS.contains(&x.as_str())))
}

/// 真·奥秘：SPELL + SECRET 且不带任务机制。查不到不当奥秘。
#[must_use]
pub fn is_hs_secret_card(card: Option<&CardData>) -> bool {
    let Some(card) = card else { return false };
    if has_quest_mechanic(card) {
        return false;
    }
    card.card_type.as_deref() == Some("SPELL") && card.has_mechanic("SECRET")
}

/// SECRET 区里的任务 / 任务线。
#[must_use]
pub fn is_hs_secret_zone_quest(card: Option<&CardData>) -> bool {
    let Some(card) = card else { return false };
    if has_quest_mechanic(card) {
        return true;
    }
    card.card_type.as_deref() == Some("SPELL")
        && card.rarity.as_deref() == Some("LEGENDARY")
        && !card.has_mechanic("SECRET")
}

/// 对局中（重新）导入卡组后按本局历史近似重算 remaining。
///
/// 返回走的是哪条路径，便于测试与排查。
pub fn replay_deck_history(
    debited: &IndexSet<i64>,
    generated: &IndexSet<i64>,
    origins: &IndexMap<i64, String>,
    played: &IndexMap<String, i64>,
    grave: &IndexMap<String, GraveEntry>,
    hand_from_deck: &[String],
    mut dec: impl FnMut(&str, i64),
) -> ReplayPath {
    if !debited.is_empty() {
        for eid in debited {
            if generated.contains(eid) {
                continue;
            }
            if let Some(card_id) = origins.get(eid) {
                if !card_id.is_empty() {
                    dec(card_id, 1);
                }
            }
        }
        return ReplayPath::Entity;
    }
    for (card_id, n) in played {
        dec(card_id, *n);
    }
    for g in grave.values() {
        if matches!(g.kind, GraveKind::Milled | GraveKind::Discarded) {
            dec(&g.card_id, g.count);
        }
    }
    for card_id in hand_from_deck {
        dec(card_id, 1);
    }
    ReplayPath::Fallback
}

/// [`replay_deck_history`] 走的路径。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayPath {
    /// 观察到实体级 DECK 事件，按离库实体逐张扣。
    Entity,
    /// 兼容旧 / 不完整追赶日志的近似路径。
    Fallback,
}

/// 一副卡组的条目 + `cardId → dbf` 记忆化表的单写端：我方绑定的卡组
/// （`Tracker::deck`）与对手导入的卡组（`SessionHistory::opp_deck`）各持一份。
///
/// 不变量：条目成员变化（`add` / `clear`）必然清缓存；卡库变化（`invalidate_lookup`）只清缓存。
/// 条目按插入序保存（`oppVM.deck` / `oppDeckSig` 按插入序遍历）。
#[derive(Debug, Clone, Default)]
pub struct DeckIndex {
    map: IndexMap<i64, DeckEntry>,
    /// cardId → 当前卡组 dbf（`Some(None)` = 负缓存）。
    by_card_id: IndexMap<String, Option<i64>>,
}

impl DeckIndex {
    /// 只读视图（形状仍是有序表，供既有宿主接口遍历）。
    #[must_use]
    pub fn entries(&self) -> &IndexMap<i64, DeckEntry> {
        &self.map
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    #[must_use]
    pub fn get(&self, dbf: i64) -> Option<&DeckEntry> {
        self.map.get(&dbf)
    }

    pub fn get_mut(&mut self, dbf: i64) -> Option<&mut DeckEntry> {
        self.map.get_mut(&dbf)
    }

    pub fn values(&self) -> impl Iterator<Item = &DeckEntry> {
        self.map.values()
    }

    /// 逐条可变遍历（回溯恢复时把剩余张数复位成初始张数）；条目成员不变，不动缓存。
    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut DeckEntry> {
        self.map.values_mut()
    }

    /// 追加 `count` 张（同 dbf 合并）。
    pub fn add(&mut self, dbf: i64, count: i64) {
        match self.map.get_mut(&dbf) {
            Some(cur) => {
                cur.initial += count;
                cur.remaining += count;
            }
            None => {
                self.map.insert(
                    dbf,
                    DeckEntry {
                        dbf_id: dbf,
                        initial: count,
                        remaining: count,
                        premium: None,
                    },
                );
            }
        }
        self.by_card_id.clear();
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.by_card_id.clear();
    }

    /// 卡库异步加载 / 换语言：别名可见性变了，负缓存必须作废。
    pub fn invalidate_lookup(&mut self) {
        self.by_card_id.clear();
    }

    /// 记忆化的 `cardId → dbf`（`None` 值是负缓存）。
    ///
    /// 直接吃 [`CardsDb`] 而不收查找闭包：闭包得借住 `DeckIndex::entries`，
    /// 与这里的 `&mut self` 借用冲突。
    pub fn dbf_of(&mut self, cards: &dyn CardsDb, card_id: &str) -> Option<i64> {
        if card_id.is_empty() {
            return None;
        }
        if let Some(cached) = self.by_card_id.get(card_id) {
            return *cached;
        }
        let found = lookup_dbf_in(cards, card_id, &self.map);
        self.by_card_id.insert(card_id.to_string(), found);
        found
    }

    /// `cardId` 对应的卡组条目。
    pub fn entry_of_mut(&mut self, cards: &dyn CardsDb, card_id: &str) -> Option<&mut DeckEntry> {
        let dbf = self.dbf_of(cards, card_id)?;
        self.map.get_mut(&dbf)
    }
}

/// 卡组条目查找：优先 dbfId，变体按名字兜底。
#[must_use]
fn lookup_dbf_in(
    cards: &dyn CardsDb,
    card_id: &str,
    entries: &IndexMap<i64, DeckEntry>,
) -> Option<i64> {
    let card = cards.get_by_alias(card_id)?;
    if card.dbf_id != 0 && entries.contains_key(&card.dbf_id) {
        return Some(card.dbf_id);
    }
    // 变体卡（如核心系列 / 签名版）兜底：按名字匹配
    let name = card.name.clone();
    for dbf in entries.keys() {
        if let Some(c) = cards.get_by_dbf(*dbf) {
            if c.name == name {
                return Some(*dbf);
            }
        }
    }
    None
}

pub(super) fn deck_known_vms_with_cost(
    known: &IndexMap<i64, DeckKnownEntry>,
    cards: &dyn CardsDb,
    deck_count: i64,
    cost_of: impl Fn(i64, &DeckKnownEntry, i64) -> i64,
) -> Vec<DeckKnownCardVM> {
    let mut out: Vec<DeckKnownCardVM> = Vec::new();
    for (&entity, entry) in known {
        if entry.card_id.is_empty() {
            continue;
        }
        let card = cards.get_by_alias(&entry.card_id);
        out.push(DeckKnownCardVM {
            entity_id: Some(entity),
            card_id: entry.card_id.clone(),
            name: card.map_or_else(|| entry.card_id.clone(), |c| c.name.clone()),
            cost: cost_of(entity, entry, card.map_or(0, |face| face.cost)),
            rarity: card.and_then(|c| c.rarity.clone()),
            source: entry.source,
            position: match entry.position {
                Some(DeckPosition::Index(1)) => Some(DeckPosition::Named(DeckPositionNamed::Top)),
                Some(DeckPosition::Index(n)) if deck_count > 0 && n == deck_count => {
                    Some(DeckPosition::Named(DeckPositionNamed::Bottom))
                }
                other => other,
            },
            ..DeckKnownCardVM::default()
        });
    }
    out.sort_by(|a, b| {
        let order = deck_known_order(a.position).cmp(&deck_known_order(b.position));
        // 同一端的多张牌沿日志顺序展示，不能按费用 / 名称重新排序。
        if matches!(a.position, Some(DeckPosition::Named(_))) && a.position == b.position {
            order
        } else {
            order
                .then(a.cost.cmp(&b.cost))
                .then_with(|| compare_card_name(&a.name, &b.name))
        }
    });
    out
}

/// 排序权重里「位置未知」的哨兵（2⁵³ − 1，远大于任何牌库序号）。
const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

/// 排序权重：牌库顶最前、牌库底最后，中间按原始序号。
pub(super) fn deck_known_order(position: Option<DeckPosition>) -> i64 {
    match position {
        Some(DeckPosition::Named(DeckPositionNamed::Top)) => -1,
        Some(DeckPosition::Named(DeckPositionNamed::Bottom)) => MAX_SAFE_INTEGER,
        Some(DeckPosition::Index(n)) => n,
        None => MAX_SAFE_INTEGER - 1,
    }
}

/// 牌库顶 / 底的已知牌。
#[must_use]
pub fn known_at_deck_edge(
    cards: &[DeckKnownCardVM],
    edge: DeckPositionNamed,
) -> Vec<DeckKnownCardVM> {
    cards
        .iter()
        .filter(|c| c.position == Some(DeckPosition::Named(edge)))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        effect_kind_order, grave_kind_order, is_unrecorded_game_type, replay_deck_history,
        schools_to_list, should_persist_match, sideboard_remaining, unsupported_game_mode,
        GraveEntry, PlayTimeline, ReplayPath,
    };
    use crate::events::PlayTargetObservation;
    use hm_contract::types::{
        EffectKind, GraveKind, MatchSide, MatchTimelinePlay, UnsupportedMode,
    };
    use indexmap::{IndexMap, IndexSet};

    fn record(timeline: &mut PlayTimeline, turn: i64, cast: bool) {
        let play = MatchTimelinePlay {
            turn,
            side: MatchSide::Me,
            card_id: "X".into(),
            name: "X".into(),
        };
        timeline.record(play, cast, PlayTargetObservation::completed(false), 2);
    }

    #[test]
    fn timeline_floor_follows_dropped_turns_and_the_gap_turn() {
        let mut t = PlayTimeline::default();
        for turn in [1, 1, 2] {
            record(&mut t, turn, true);
        }
        assert!(!t.complete(false) && !t.has_gap());
        assert!(!t.turn_complete(false, 1) && t.turn_complete(false, 2));

        t.mark_history_gap();
        assert!(t.has_gap() && !t.turn_complete(true, 9), "缺口回合未观测");
        assert_eq!(
            t.records(false).count(),
            0,
            "缺口前的记录不参与「最后一张」"
        );
        t.observe_turn(5);
        t.observe_turn(7);
        assert!(!t.turn_complete(true, 5) && t.turn_complete(true, 6));

        record(&mut t, 6, true);
        assert_eq!(t.records(true).count(), 1);
        assert!(!t.complete(true), "有过缺口的历史不再齐全");

        t.mark_history_gap();
        record(&mut t, 8, false);
        assert!(
            !t.turn_complete(false, 8) && t.turn_complete(false, 9),
            "缺口后的第一条记录给出缺口回合的上界"
        );
    }

    #[test]
    fn abandoned_cast_is_unknown_and_leaves_its_turn_incomplete() {
        let mut t = PlayTimeline::default();
        record(&mut t, 4, true);
        let abandoned = PlayTargetObservation::pending(crate::events::PlayTarget::NoTarget);
        let play = MatchTimelinePlay {
            turn: 5,
            side: MatchSide::Me,
            card_id: "Y".into(),
            name: "Y".into(),
        };
        t.record(play, true, abandoned.clone(), 9);
        abandoned.abandon();
        let targets: Vec<_> = t
            .records(true)
            .map(|(p, target)| (p.turn, target))
            .collect();
        assert_eq!(
            targets,
            [(4, Some(crate::events::PlayTarget::Unknown)), (5, None)]
        );
        assert!(!t.complete(true) && t.complete(false));
        assert!(t.turn_complete(true, 4) && !t.turn_complete(true, 5));
        assert!(!t.has_gap(), "打出记录本身没有缺失");
    }

    #[test]
    fn game_type_predicates_match_ts() {
        assert!(is_unrecorded_game_type(Some("GT_VS_AI")));
        assert!(is_unrecorded_game_type(Some("GT_TUTORIAL")));
        assert!(is_unrecorded_game_type(Some("GT_ARENA_AI")));
        assert!(is_unrecorded_game_type(Some("GT_X_VS_AI_Y")));
        assert!(is_unrecorded_game_type(Some("GT_AI_VS_X")));
        assert!(!is_unrecorded_game_type(Some("GT_RANKED")));
        assert!(!is_unrecorded_game_type(None));

        assert_eq!(
            unsupported_game_mode(Some("GT_MERCENARIES_PVP")),
            Some(UnsupportedMode::Mercenaries)
        );
        assert_eq!(unsupported_game_mode(Some("GT_RANKED")), None);
        // 构筑双人模式不记战绩、告警；战棋双人照旧
        assert!(is_unrecorded_game_type(Some("GT_HEARTHSTONE_DUOS_TEAMS")));
        assert!(is_unrecorded_game_type(Some("GT_HEARTHSTONE_DUOS_RANDOMS")));
        assert!(!is_unrecorded_game_type(Some("GT_BATTLEGROUNDS_DUO")));
        assert_eq!(
            unsupported_game_mode(Some("GT_HEARTHSTONE_DUOS_RANDOMS")),
            Some(UnsupportedMode::Duos)
        );
        assert_eq!(unsupported_game_mode(Some("GT_BATTLEGROUNDS_DUO")), None);
    }

    #[test]
    fn misc_pure_helpers() {
        assert_eq!(sideboard_remaining(3, 5), 0);
        assert_eq!(sideboard_remaining(3, -1), 3);
        assert_eq!(sideboard_remaining(3, 1), 2);
        assert!(!should_persist_match(Some("GT_VS_FRIEND"), false));
        assert!(should_persist_match(Some("GT_VS_FRIEND"), true));
        assert!(should_persist_match(Some("GT_RANKED"), false));
        assert_eq!(grave_kind_order(GraveKind::Milled), 2);
        assert_eq!(effect_kind_order(EffectKind::Location), 2);
    }

    #[test]
    fn schools_sort_by_code_point() {
        let mut m = IndexMap::new();
        m.insert("FIRE".to_string(), 2);
        m.insert("ARCANE".to_string(), 1);
        let list = schools_to_list(&m);
        assert_eq!(list[0].school, "ARCANE");
        assert_eq!(list[1].school, "FIRE");
    }

    #[test]
    fn replay_prefers_entity_path_when_debited() {
        let mut debited = IndexSet::new();
        debited.insert(1);
        debited.insert(2);
        let mut generated = IndexSet::new();
        generated.insert(2);
        let mut origins = IndexMap::new();
        origins.insert(1, "A".to_string());
        origins.insert(2, "B".to_string());
        let mut hits: Vec<(String, i64)> = Vec::new();
        let path = replay_deck_history(
            &debited,
            &generated,
            &origins,
            &IndexMap::new(),
            &IndexMap::new(),
            &[],
            |id, n| hits.push((id.to_string(), n)),
        );
        assert_eq!(path, ReplayPath::Entity);
        assert_eq!(hits, vec![("A".to_string(), 1)]);
    }

    #[test]
    fn replay_fallback_counts_played_milled_discarded_and_hand() {
        let mut played = IndexMap::new();
        played.insert("P".to_string(), 2);
        let mut grave = IndexMap::new();
        grave.insert(
            "M\0milled".to_string(),
            GraveEntry {
                card_id: "M".into(),
                count: 1,
                kind: GraveKind::Milled,
                ..GraveEntry::default()
            },
        );
        grave.insert(
            "D\0died".to_string(),
            GraveEntry {
                card_id: "D".into(),
                count: 1,
                kind: GraveKind::Died,
                ..GraveEntry::default()
            },
        );
        let mut hits: Vec<(String, i64)> = Vec::new();
        let path = replay_deck_history(
            &IndexSet::new(),
            &IndexSet::new(),
            &IndexMap::new(),
            &played,
            &grave,
            &["H".to_string()],
            |id, n| hits.push((id.to_string(), n)),
        );
        assert_eq!(path, ReplayPath::Fallback);
        assert_eq!(
            hits,
            vec![("P".into(), 2), ("M".into(), 1), ("H".into(), 1)],
            "died 不单独扣（已由 played 覆盖）"
        );
    }
}
