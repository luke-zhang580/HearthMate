//! # 构筑对局状态机、会话与视图组装
//!
//! [`crate::tracker::Tracker`] 持有状态，各子模块通过 `impl Tracker` 实现事件处理、卡组绑定、对手视图、
//! 历史恢复、计数与查询。规则表、战棋操作与卡组日志来源分别由
//! [`crate::tracker::rules_api::RulesProvider`]、[`crate::tracker::bg_api::BgOps`] 和 [`crate::tracker::DecksSource`] 注入。
//! 规则的纯卡面匹配不经过 trait，直接调用 `crate::rules` 的自由函数。
//!
//! 战棋会话只有一份，留在 Tracker 上。可变操作通过 [`crate::tracker::bg_api::BgCtx`] 借出，
//! 只读操作使用 [`crate::tracker::bg_api::BgReadCtx`]；`bg_impl` 将接口接到战棋实现。
//! 战棋会话类型定义在 [`crate::bg::session`]，由 [`crate::tracker::session`] 重导出。
//!
//! ## 宿主边界
//!
//! - 到期清场和解绑宽限由宿主计时，再调用 [`crate::tracker::Tracker::fire_post_game_clear`] 或 [`crate::tracker::Tracker::detach_session`]。
//! - 战绩经 `on_match` 交出；重试、暂存与持久化由外部调用方处理。
//! - 时钟、日志时间锚和本地时区通过 `with_now` / `with_log_anchor` / `with_local_offset` 注入。
//! - 解析器由宿主持有；[`crate::tracker::Tracker::with_power_reset`] 注入实体表清空动作。
//!   一局收尾时先重置追踪状态，再清解析器，最后按原因处理重连快照，防止跨局实体 id 复用。
//! - [`crate::tracker::Tracker::session_vm`] 使用调用方提供的战绩行，时间与时区仍走注入点。
//!
//! `hm-golden` 的 `tracker_vm` 通过实际规则与战棋实现重放，严格比较 VM 字段；
//! 此模块不为缺少依赖设置字段掩码，也不包含战斗模拟。
//!
//! ## 给宿主（hm-app）的接线清单
//!
//! [`crate::tracker::Tracker::new`] 之后逐项 `with_*`，缺哪项就退化成哪项的空实现：
//!
//! | 注入点 | 应接 | 不接的后果 |
//! | --- | --- | --- |
//! | [`crate::tracker::Tracker::with_rules`] | `crate::rules::RuleSet::load(data/rules)` | 奥秘不排除、协同不点亮、oracle 不识别 |
//! | [`crate::tracker::Tracker::with_bg`] | [`crate::bg::BgOps::new`] | 战棋面板恒空、战棋局解析不出对手 |
//! | [`crate::tracker::Tracker::with_decks`] | [`crate::log::decks::DecksLogParser`]（行经 [`crate::tracker::Tracker::feed_decks`]） | 自动绑定卡组失效 |
//! | [`crate::tracker::Tracker::with_power_reset`] | 宿主那份 `PowerLogParser::reset` | 跨局实体 id 复用把上一局卡面带进新局 |
//! | [`crate::tracker::Tracker::with_now`] / [`crate::tracker::Tracker::with_local_offset`] / [`crate::tracker::Tracker::with_log_anchor`] | 真墙钟 / 本地时区 / `Power.log` mtime | 时间锚与思考计时失真 |
//! | [`crate::tracker::Tracker::with_on_change`] / [`crate::tracker::Tracker::with_on_match`] | 宿主的变更信号 / 待落库战绩队列 | 前端不刷新 / 战绩丢失 |
//! | [`crate::tracker::Tracker::with_archetypes`]（或 [`crate::tracker::Tracker::set_archetypes`]）/ [`crate::tracker::Tracker::set_quality`] | hm-data 的原型库 / 品质档案 | 原型名与金卡标记缺失 |
//!
//! 构造之后会变的依赖走 `set_*`：[`crate::tracker::Tracker::set_cards`]（换卡库）、
//! [`crate::tracker::Tracker::set_settings`]（设置下发）、
//! [`crate::tracker::Tracker::set_quality`] /
//! [`crate::tracker::Tracker::set_archetypes`]（宿主存储就绪后再接）。
//!
//! 另有两处不经 [`crate::tracker::Tracker`]：卡库要用
//! `hm_data` 的 `secrets_of_class_ruled` 预热奥秘池
//! （trait 上的 `secrets_of_class` 拿不到规则表，同名多版本会挑错版本；两条路共用同一份
//! 缓存，先调用的一路决定缓存结果）；另由宿主负责定时器调度。

mod amalgam;
pub mod arena_buckets;
mod assemble;
mod assemble_related;
mod beatrix;
pub mod bg_api;
mod bg_impl;
mod block_source;
pub mod card_details;
mod carress;
mod condition_hints;
pub mod constructed;
mod counter_preview;
pub mod counters;
pub mod deck;
mod deck_reverse;
pub mod decks_impl;
mod elise;
mod excavate;
mod highlights;
mod kazakus_trials;
pub mod live_assemble;
pub mod match_;
pub mod model;
/// 调度记录的取数状态机与调度建议。
pub mod mulligan;
mod once_per_game;
pub mod opp;
mod origin;
pub mod pools;
pub mod reconnect;
pub mod related;
mod relative_pools;
mod repackage;
mod rewind;
pub mod rules_api;
mod rules_impl;
pub mod secrets;
pub mod session;
mod shatter;
pub mod views;

use indexmap::{IndexMap, IndexSet};

use crate::card_id::is_the_coin;
use crate::cards_db::CardsDb;
use crate::collate::compare_card_name;
use crate::events::PowerEvent;
// 回合口径独立于 Tracker；保留既有公开路径。
pub use crate::game_turn::{game_round, hand_age_rounds};
use crate::log::time::LogDayCursor;
pub use arena_buckets::{ArenaBucketReference, ArenaLegendaryBucketSpec};
use hm_contract::bg::BgPoolVM;
use hm_contract::types::{
    AppSettings, BgVM, BoardVM, CoinPlay, DeckSource, DiscoverCardVM, DiscoverVM, EffectVM,
    EffectsVM, GameVM, MatchRecord, SpecialZoneCardVM, SpecialZoneVM,
};

use bg_api::{BgCtx, BgOps, BgReadCtx, NoBg};

use model::{
    effect_kind_order, empty_game, is_battlegrounds_type, is_unrecorded_game_type, push_effect_vm,
    unsupported_game_mode, DeckIndex, MAX_PENDING,
};
use reconnect::{reconnect_snapshot_usable, ReconnectSnapshot, RECONNECT_SNAPSHOT_TTL_MS};
use rules_api::{NoRules, RulesProvider};
use session::{BgSession, ConstructedSession};

/// 玩家弱启发每积累多少个缓冲事件尝试一次。
const LOCAL_GUESS_EVERY: usize = 64;
/// 玩家弱启发至少需要几张已知身份手牌。
const LOCAL_GUESS_MIN_HAND: i64 = 2;
/// 对局结束后自动清空残留的延迟（由宿主计时）。
pub const POST_GAME_CLEAR_MS: i64 = 10_000;
/// 日志根目录瞬时不可读时的解绑宽限（由宿主计时）。
pub const DETACH_GRACE_MS: i64 = 3_000;

/// 排队 / 编辑得到的卡组候选。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DeckCandidate {
    pub code: String,
    pub name: String,
    pub seq: i64,
}

/// 追踪器需要的 Decks.log 卡组来源接口。
///
/// 解析器本体在 [`crate::log::decks`]；这里只声明 tracker 需要的五项。
/// hm-core 自带的实现见 [`decks_impl`]（`impl DecksSource for DecksLogParser`）。
pub trait DecksSource: Send + Sync {
    /// 可绑定的排队卡组。
    fn bindable_queued(&self) -> Option<DeckCandidate>;
    /// 收藏界面最近保存的卡组。
    fn last_edited(&self) -> Option<DeckCandidate>;
    /// 崩溃重连合成局时，一次性允许绑定陈旧的排队卡组。
    fn allow_stale_bind(&mut self);
    /// 重置卡组日志会话。
    fn reset(&mut self);

    /// 喂入一行 Decks.log。
    ///
    /// 返回当前行是否生成需要同步的卡组块；排队与编辑块为真，卡库列表块为假。
    /// 默认实现恒 `false`，[`NoDecks`] 与只做查询的宿主不必实现。
    fn handle_line(&mut self, raw: &str) -> bool {
        let _ = raw;
        false
    }
}

/// 无 Decks.log：没有任何自动候选。
#[derive(Debug, Default, Clone, Copy)]
pub struct NoDecks;

impl DecksSource for NoDecks {
    fn bindable_queued(&self) -> Option<DeckCandidate> {
        None
    }
    fn last_edited(&self) -> Option<DeckCandidate> {
        None
    }
    fn allow_stale_bind(&mut self) {}
    fn reset(&mut self) {}
}

/// 收藏品质档案，按 dbfId 记录，不按卡组区分。
pub trait QualityStore: Send + Sync {
    /// 已学习到的 `dbfId → premium`；什么都没学到时为 `None`。
    fn get(&self) -> Option<IndexMap<i64, i64>>;
    /// 学习一条。
    fn set(&mut self, dbf_id: i64, premium: i64);
}

/// 进程内品质档案，缺省为空，不负责落盘。
#[derive(Debug, Default, Clone)]
pub struct MemoryQualityStore {
    by_dbf: IndexMap<i64, i64>,
}

impl QualityStore for MemoryQualityStore {
    fn get(&self) -> Option<IndexMap<i64, i64>> {
        (!self.by_dbf.is_empty()).then(|| self.by_dbf.clone())
    }
    fn set(&mut self, dbf_id: i64, premium: i64) {
        self.by_dbf.insert(dbf_id, premium);
    }
}

/// 本地原型库的匹配结果。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ArchetypeHit {
    pub name: String,
    pub matched_count: i64,
    pub core: Vec<ArchetypeCoreCard>,
    /// 原型库条目 id。
    pub id: String,
    /// 云端原型 id。
    pub cloud_id: Option<i64>,
    /// 云端胜率表（`cloud.archetypes`）的键：Firestone 原型名 slug；云端没有对应时 `None`。
    pub cloud_key: Option<String>,
    /// 逐张推测：原型核心牌 ∪ 本机历史里该原型对手出过的牌。
    /// 空 = 宿主没给推测，`oppVM.guess` 退回只列 `core` 的已见 / 未见。
    pub guess: Vec<ArchetypeGuessCard>,
    /// 推测用到的本机历史局数（0 = 只按核心牌先验）。
    pub history_games: i64,
}

/// 推测出的一张牌。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ArchetypeGuessCard {
    pub card_id: String,
    /// 推测概率 0–1。
    pub prob: f64,
    /// 原型核心牌。
    pub core: bool,
    /// 本局已见。
    pub seen: bool,
}

/// 原型核心卡及其出现次数。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ArchetypeCoreCard {
    pub card_id: String,
    pub seen: bool,
}

/// 本地原型库。
pub trait ArchetypeDb: Send + Sync {
    /// 按职业、已打出卡牌和语言查询原型。
    fn match_archetype(
        &self,
        klass: Option<&str>,
        played: &[String],
        lang: &str,
    ) -> Option<ArchetypeHit>;

    /// 结算时写进战绩的对手原型。
    ///
    /// 口径与历史离线回填是同一个纯函数（`hm_data::archetypes::classify`）：证据不足或并列不写。
    /// 缺省 `None`（不接原型库的宿主与金标重放都不写这个字段）。
    fn classify_for_record(
        &self,
        klass: Option<&str>,
        played: &[String],
    ) -> Option<hm_contract::types::MatchOppArchetype> {
        let _ = (klass, played);
        None
    }
}

#[derive(Debug, Clone, Default)]
struct TurnHistory {
    active: Option<i64>,
    my_completed: Option<i64>,
    opp_completed: Option<i64>,
    player_changed_before_turn: bool,
}

/// 将日志观测聚合为视图状态；子模块通过 `impl Tracker` 操作同一会话。
pub struct Tracker {
    // A checkpoint owns a second game session. Keep its storage off the startup thread stack.
    action_checkpoints: IndexMap<i64, Box<rewind::ActionCheckpoint>>,
    /// 最近一个顶层 PLAY 的块序号（`ActionCheckpoint.block_seq`）。回溯恢复不回退它：
    /// 恢复出的挂起推断序号更小，比较落空，只会等到下一个动作边界再结算。
    root_play_seq: Option<i64>,
    /// [`Tracker::refresh_names`] 的次数；回溯恢复据此判断检查点之后是否换过卡库。
    cards_generation: u64,
    /// 对手卡组导入 / 清除的次数；回溯恢复据此保留检查点之后的用户操作。
    opp_deck_revision: u64,
    live_assembly: Option<live_assemble::LiveAssemblyCapture>,
    hidden_assembly_choice: Option<(i64, i64)>,
    closed_assembly_choice: Option<(i64, i64)>,
    assembly_generation: u64,
    /* ── 对局会话 ── */
    /// 构筑对局会话。`reset_after_game` 整份换成 `Default`。宿主 / 测试的读面。
    pub cs: ConstructedSession,
    /// 按实际回合边界记录上一完整回合，兼容同一玩家连续行动。
    turn_history: TurnHistory,
    /// 日志确认过的打出卡牌类型，补足卡库尚未收录的新卡。
    played_card_types: IndexMap<String, String>,
    /// 战棋会话。`reset_bg` 整份换成 `Default`。宿主 / 测试的读面。
    pub bg: BgSession,

    /* ── 注入的依赖：构造期走 `with_*`，运行期替换走 `set_*` ── */
    /// 卡库。换一份走 [`Tracker::set_cards`]；留 `pub` 只为测试直接查卡面。
    pub cards: Box<dyn CardsDb>,
    rules: Box<dyn RulesProvider>,
    bg_ops: Box<dyn BgOps>,
    decks: Box<dyn DecksSource>,
    quality: Box<dyn QualityStore>,
    archetypes: Option<Box<dyn ArchetypeDb>>,
    /// 宿主通过 [`Tracker::set_settings`] 推送设置变更。
    /// 宿主也直接读它（战绩 / 片段开关），所以留 `pub`。
    pub settings: AppSettings,
    /// 可注入墙钟；生产接当前时间，金标可固定为输入时间。
    now: Box<dyn Fn() -> i64 + Send + Sync>,
    /// 本地 UTC 偏移（`hs/logTime.dayStartMs` 的本地时区、追赶起始日的目录名换算同源）。
    /// 默认 UTC；hm-app 经 [`Tracker::with_local_offset`] 注入系统时区。
    local_offset: crate::log::time::LocalOffset,
    /// `refreshLogAnchor` 的 `fs.statSync(Power.log).mtimeMs`。默认 0（= stat 失败分支）。
    log_anchor: Box<dyn Fn(&str) -> i64 + Send + Sync>,
    /// 视图状态变更通知。
    on_change: Box<dyn FnMut() + Send>,
    /// 战绩输出回调，附带是否来自追赶回放。
    on_match: Box<dyn FnMut(MatchRecord, bool) + Send>,
    /// 通知宿主清空解析器实体表。
    ///
    /// 解析器不归 [`crate::tracker::Tracker`] 所有，
    /// 清空动作因此走回调；默认空操作。宿主接法见 [`crate::tracker::Tracker::with_power_reset`]。
    on_power_reset: Box<dyn FnMut() + Send>,

    /* ── 编排状态；公开字段供宿主与测试读取 ── */
    pub scene: Option<String>,
    /// 我方卡组条目 + `cardId→dbf` 缓存的单写端。
    pub deck: DeckIndex,
    /// 备牌区：owner dbfId → (card dbfId → count)。
    pub sideboards: IndexMap<i64, IndexMap<i64, i64>>,
    reconnect_snapshot: Option<ReconnectSnapshot>,
    pub log_session_key: String,
    /// catchup 行的日期锚（Power.log mtime）。
    log_session_anchor_ts: i64,
    /// 追赶期跨日推进的日期游标。**墙钟帧**。
    log_day_cursor: LogDayCursor,
    /// watcher 预扫回放区间得出的「文件尾锚定」首行日期；`None` = 没有预扫。
    /// 仅初始化游标时读取，只允许将首行日期向后调整。
    catchup_day_hint: Option<crate::log::time::CatchupDayHint>,
    game_start_log_ts: Option<i64>,
    /// 本局由合成 gameStart（崩溃重连）开始。
    synthesized_bind: bool,

    pub active_code: Option<String>,
    active_name: String,
    active_source: DeckSource,
    /// `active_code` 解码一次得到的英雄 dbf。
    active_hero_dbf: Option<i64>,
    manual_code: Option<String>,
    manual_baseline_seq: i64,

    /// 追赶中（金标用例也直接拨它模拟追赶态）。
    pub catchup: bool,
    /// 分块追赶在途（首批追赶行 → `finish_power_catchup`）。
    catchup_active: bool,
    pub game_start_wall: i64,
    match_recorded: bool,
    /// 「本局不记战绩」诊断中 Tracker 这一侧的原因：解析器已判 `localResolved` 但仍不
    /// 落库（模式不记战绩 / 追赶缺 sourceKey）。解析器那一侧的原因由
    /// [`crate::log::power::PowerLogParser::take_unrecorded_notes`] 给，两边互斥，每局至多一条。
    /// 宿主经 [`Tracker::take_unrecorded_notes`] 取走写日志；有界（见 `UNRECORDED_NOTES_MAX`）。
    unrecorded_notes: Vec<String>,
    /// 已被对局消费掉的排队/编辑卡组 seq（乱斗守卫用）。**有意不随 `reset_session` 清零**；
    /// 测试直接读写它验证这条。
    pub used_queue_seq: i64,
    /// 本轮追赶开始时的 `used_queue_seq`（[`Tracker::restart_power_catchup`] 回滚用）。
    catchup_used_queue_seq_base: i64,
    /// Firestone 竞技场发现样本的卡号和补丁号。
    arena_discover_samples: Option<(IndexSet<String>, Option<i64>)>,
    /// Firestone 竞技场 / 地下竞技场传说卡牌包参考表。
    arena_legendary_buckets_normal: std::sync::Arc<ArenaBucketReference>,
    arena_legendary_buckets_ug: std::sync::Arc<ArenaBucketReference>,
    /// 备牌区「并入牌库」的主牌条目 dbf（Commander Beatrix 的 10 张复制）：条目完全由备牌区
    /// 复制组成时才登记。抽到按游戏口径记「不在初始卡组」（Techysaurus）。
    sideboard_joined: IndexSet<i64>,
}

impl std::fmt::Debug for Tracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tracker")
            .field("scene", &self.scene)
            .field("catchup", &self.catchup)
            .field("catchup_active", &self.catchup_active)
            .field("active_source", &self.active_source)
            .field("active_code", &self.active_code)
            .field("log_session_key", &self.log_session_key)
            .field("deck_entries", &self.deck.len())
            .field("in_game", &self.cs.game.in_game)
            .field("turn", &self.cs.game.turn)
            .field("my_player_id", &self.cs.my_player_id)
            .field("bg_mode", &self.bg.bg_mode)
            .finish_non_exhaustive()
    }
}

impl Tracker {
    /// 最小构造：空规则表、空战棋、无 Decks.log、无原型库、UTC 时区、墙钟恒 0。
    ///
    /// 创建追踪器；可通过 `with_*` 注入其余依赖。
    #[must_use]
    pub fn new(cards: Box<dyn CardsDb>) -> Self {
        Self {
            cs: ConstructedSession::default(),
            action_checkpoints: IndexMap::new(),
            root_play_seq: None,
            cards_generation: 0,
            opp_deck_revision: 0,
            live_assembly: None,
            hidden_assembly_choice: None,
            closed_assembly_choice: None,
            assembly_generation: 0,
            turn_history: TurnHistory::default(),
            played_card_types: IndexMap::new(),
            bg: BgSession::default(),
            cards,
            rules: Box::new(NoRules),
            bg_ops: Box::new(NoBg),
            decks: Box::new(NoDecks),
            quality: Box::new(MemoryQualityStore::default()),
            archetypes: None,
            settings: AppSettings::default(),
            now: Box::new(|| 0),
            local_offset: crate::log::time::LocalOffset::utc(),
            log_anchor: Box::new(|_| 0),
            on_change: Box::new(|| {}),
            on_match: Box::new(|_, _| {}),
            on_power_reset: Box::new(|| {}),
            scene: None,
            deck: DeckIndex::default(),
            sideboards: IndexMap::new(),
            reconnect_snapshot: None,
            log_session_key: String::new(),
            log_session_anchor_ts: 0,
            log_day_cursor: LogDayCursor::new(),
            catchup_day_hint: None,
            game_start_log_ts: None,
            synthesized_bind: false,
            active_code: None,
            active_name: String::new(),
            active_source: DeckSource::None,
            active_hero_dbf: None,
            manual_code: None,
            manual_baseline_seq: 0,
            catchup: false,
            catchup_active: false,
            game_start_wall: 0,
            match_recorded: false,
            unrecorded_notes: Vec::new(),
            used_queue_seq: 0,
            catchup_used_queue_seq_base: 0,
            arena_discover_samples: None,
            arena_legendary_buckets_normal: std::sync::Arc::default(),
            arena_legendary_buckets_ug: std::sync::Arc::default(),
            sideboard_joined: IndexSet::new(),
        }
    }

    /// 注入规则表（[`crate::rules`]）。
    #[must_use]
    pub fn with_rules(mut self, rules: Box<dyn RulesProvider>) -> Self {
        self.rules = rules;
        self
    }

    /// 注入战棋实现（[`crate::bg`]）。
    #[must_use]
    pub fn with_bg(mut self, bg_ops: Box<dyn BgOps>) -> Self {
        self.bg_ops = bg_ops;
        self
    }

    /// 注入 `PowerLogParser::reset` 的钩子。
    ///
    /// 解析器的实体表 / 标签缓存归宿主（hm-app 的 watcher 线程）所有，[`crate::tracker::Tracker`]
    /// 只在「一局收尾」时通知它清空。**必须接**：不接的话跨局的实体 id 复用会把上一局的
    /// 卡面带进新局。
    #[must_use]
    pub fn with_power_reset(mut self, reset: Box<dyn FnMut() + Send>) -> Self {
        self.on_power_reset = reset;
        self
    }

    /// 注入墙钟（金标：`meta.json.nowMs`）。
    #[must_use]
    pub fn with_now(mut self, now: Box<dyn Fn() -> i64 + Send + Sync>) -> Self {
        self.now = now;
        self
    }

    /// 注入 Decks.log 卡组来源（[`crate::log::decks`]）。
    #[must_use]
    pub fn with_decks(mut self, decks: Box<dyn DecksSource>) -> Self {
        self.decks = decks;
        self
    }

    /// 注入本地原型库（hm-data）。
    #[must_use]
    pub fn with_archetypes(mut self, archetypes: Box<dyn ArchetypeDb>) -> Self {
        self.archetypes = Some(archetypes);
        self
    }

    /// 注入本地 UTC 偏移（hm-app：系统时区；默认 UTC）。
    #[must_use]
    pub fn with_local_offset(mut self, local_offset: crate::log::time::LocalOffset) -> Self {
        self.local_offset = local_offset;
        self
    }

    /// 注入 `Power.log` mtime 的读法（`refreshLogAnchor` 的 `fs.statSync`；默认恒 0）。
    #[must_use]
    pub fn with_log_anchor(mut self, log_anchor: Box<dyn Fn(&str) -> i64 + Send + Sync>) -> Self {
        self.log_anchor = log_anchor;
        self
    }

    /// 注入状态变更通知，默认空操作。
    #[must_use]
    pub fn with_on_change(mut self, on_change: Box<dyn FnMut() + Send>) -> Self {
        self.on_change = on_change;
        self
    }

    /// 注入战绩输出回调，默认丢弃记录。
    #[must_use]
    pub fn with_on_match(mut self, on_match: Box<dyn FnMut(MatchRecord, bool) + Send>) -> Self {
        self.on_match = on_match;
        self
    }

    /* ── 运行期替换（宿主在依赖变更时推） ── */

    /// 换一份卡库（`refresh-cards` / 切语言）。只换句柄；名字缓存由调用方随后
    /// [`Tracker::refresh_names`] 刷新。
    pub fn set_cards(&mut self, cards: Box<dyn CardsDb>) {
        self.cards = cards;
    }

    /// 接收宿主推送的最新设置。
    pub fn set_settings(&mut self, settings: AppSettings) {
        self.settings = settings;
    }

    /// 换掉占位的 `MemoryQualityStore`，接宿主那份落盘品质档案。
    pub fn set_quality(&mut self, quality: Box<dyn QualityStore>) {
        self.quality = quality;
    }

    /// 接本地原型库（与 [`Tracker::with_archetypes`] 同义，给构造之后才就绪的宿主）。
    pub fn set_archetypes(&mut self, archetypes: Box<dyn ArchetypeDb>) {
        self.archetypes = Some(archetypes);
    }

    /// 测试里中途拨墙钟（生产只在构造期 [`Tracker::with_now`] 注入一次）。
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_now(&mut self, now: Box<dyn Fn() -> i64 + Send + Sync>) {
        self.now = now;
    }

    /// 当前墙钟。
    pub(crate) fn now_ms(&self) -> i64 {
        (self.now)()
    }

    /// 触发状态变更通知。
    pub(crate) fn fire_change(&mut self) {
        (self.on_change)();
    }

    /* ═══════════════════ 喂事件 ═══════════════════ */

    /// 处理已经解析的 `PowerEvent` 序列；文本行到事件的转换由宿主引擎完成。
    pub fn feed_power_events(&mut self, events: &[PowerEvent], catchup: bool, catchup_final: bool) {
        if catchup {
            self.refresh_log_anchor();
            if !self.catchup_active {
                // 本轮追赶的起点：失败重放时排队卡组序号回到这里
                self.catchup_used_queue_seq_base = self.used_queue_seq;
            }
            self.catchup_active = true;
        }
        self.catchup = catchup;
        for ev in events {
            self.on_power(ev);
        }
        // BLOCK_END can seal a previously emitted Zone without emitting another
        // event. Resolve it even for an empty final batch.
        self.settle_spell_casts();
        self.settle_root_play_secret_elims();
        self.catchup = false;
        // 追赶解析结束时：已离开对局场景，或重放出的对局已结束 → 清残留
        if catchup && catchup_final {
            self.finish_power_catchup();
            return;
        }
        // 分块追赶的中间批不广播
        if catchup {
            return;
        }
        self.fire_change();
    }

    /// 冷启动追赶中途失败，在从回放起点整段重放前重置追赶状态。
    ///
    /// 宿主已把解析器清掉；这里把 Tracker 自己的追赶状态一起作废，让重放与首轮逐位同构：
    /// 日期游标（单调水位停在失败点，不清的话重放出的同一局 ts 被钳到失败点 → 与首轮
    /// 不同 → 落库走碰撞键复制战绩）、预扫起始日（重试会重新预扫）、在途对局（重放会从
    /// `CREATE_GAME` 重新开局）、以及本轮追赶里消费掉的排队卡组序号（否则重放时同一局
    /// 绑不上同一副卡组）。场景（LoadingScreen 追赶先于 Power 喂完）保持不动。
    pub fn restart_power_catchup(&mut self) {
        self.log_day_cursor.reset(0);
        self.catchup_day_hint = None;
        self.catchup_active = false;
        self.used_queue_seq = self.catchup_used_queue_seq_base;
        self.clear_after_game(ClearReason::Session);
    }

    /// LogWatcher 分块回放完整结束后才允许清理。
    pub fn finish_power_catchup(&mut self) {
        self.catchup_active = false;
        if self.scene.as_deref().is_some_and(|s| s != "GAMEPLAY")
            || (!self.cs.game.in_game && self.cs.game.result.is_some())
        {
            self.clear_after_game(ClearReason::GameEnded);
        }
        self.fire_change();
    }

    /// 场景切换。
    pub fn on_scene(&mut self, scene: Option<String>) {
        self.settle_spell_casts();
        self.settle_play_secret_elims();
        let prev = self.scene.take();
        self.scene = scene;
        // 对局结束离开战斗场景：清空上一局的残留状态。
        // 但对局尚未结束就离场 = 断线 / 重连界面：先存重连快照再清场。
        if prev.as_deref() == Some("GAMEPLAY") && self.scene.as_deref() != Some("GAMEPLAY") {
            if self.cs.game.in_game {
                self.capture_reconnect_state();
                self.clear_after_game(ClearReason::Session);
            } else {
                self.clear_after_game(ClearReason::GameEnded);
            }
        }
        self.fire_change();
    }

    /// 喂入 Decks.log 行；来源接口通过返回值通知是否需要同步卡组。
    pub fn feed_decks<'a>(&mut self, lines: impl IntoIterator<Item = &'a str>) {
        for line in lines {
            if self.decks.handle_line(line) {
                self.on_decks_event();
            }
        }
    }

    /// 排队或在收藏界面保存卡组后，同步活动卡组。
    pub fn on_decks_event(&mut self) {
        if self.cs.game.in_game {
            return;
        }
        self.apply_active_deck();
        self.fire_change();
    }

    /* ═══════════════════ 会话生命周期 ═══════════════════ */

    /// 把当前对局状态存成重连快照。
    fn capture_reconnect_state(&mut self) {
        if !self.cs.game.in_game {
            return;
        }
        let deck_remaining: IndexMap<i64, i64> = self
            .deck
            .entries()
            .iter()
            .map(|(dbf, e)| (*dbf, e.remaining))
            .collect();
        let mut snapshot = reconnect::capture_reconnect_snapshot(
            &self.cs,
            self.now_ms(),
            self.active_code.as_deref(),
            &deck_remaining,
        );
        // 离场后重连沿用同一局的来源键与开局时刻
        snapshot.match_source_key = self.cs.match_source_key.clone();
        snapshot.game_start_log_ts = self.game_start_log_ts;
        snapshot.game_start_wall = self.game_start_wall;
        // 战棋局连整份战棋会话一起存：离场清场的 reset_bg 会把它整份换新
        snapshot.bg = self.bg.bg_mode.then(|| self.bg.clone());
        self.reconnect_snapshot = Some(snapshot);
    }

    /// 重置为指定日志会话。
    pub fn reset_session(&mut self, log_session_key: &str) {
        if self.cs.game.in_game {
            self.capture_reconnect_state();
        }
        self.log_session_key = log_session_key.to_string();
        // 会话切换会作废在途追赶：标志不得留在 true
        self.catchup_active = false;
        self.log_day_cursor.reset(0);
        self.catchup_day_hint = None;
        // 日期锚延迟到首批 catchup 行到达时再 stat
        self.log_session_anchor_ts = 0;
        self.decks.reset();
        self.scene = None;
        self.clear_after_game(ClearReason::Session);
        self.fire_change();
    }

    /// catchup 行的日期锚。
    fn refresh_log_anchor(&mut self) {
        if self.log_session_key.is_empty() {
            self.log_session_anchor_ts = 0;
            return;
        }
        self.log_session_anchor_ts = (self.log_anchor)(&self.log_session_key);
    }

    /// 解除日志会话；解绑宽限由宿主计时。
    pub fn detach_session(&mut self) {
        self.reset_session("");
    }

    /// 清空一局对局的全部状态。
    fn reset_after_game(&mut self) {
        self.action_checkpoints.clear();
        self.root_play_seq = None;
        self.invalidate_live_assembly();
        self.cs = ConstructedSession::default();
        self.turn_history = TurnHistory::default();
        self.played_card_types.clear();
        self.reset_bg();
        self.apply_active_deck();
    }

    /// 对局结束后的完整回收。
    ///
    /// 解析器不归本结构所有，`this.power.reset()` 因此走
    /// [`crate::tracker::Tracker::with_power_reset`] 注入的回调（见本模块头第 6 条）。
    /// 先重置追踪状态，再通知解析器清空，最后按原因处理重连快照。
    fn clear_after_game(&mut self, reason: ClearReason) {
        self.synthesized_bind = false;
        self.reset_after_game();
        (self.on_power_reset)();
        if reason == ClearReason::GameEnded {
            self.reconnect_snapshot = None;
        }
    }

    /// 重置战棋会话和战棋派生缓存。
    fn reset_bg(&mut self) {
        self.bg = BgSession::default();
        self.bg_ops.reset();
    }

    /// 结算停留期结束后的清场；由宿主计时调用。
    pub fn fire_post_game_clear(&mut self) {
        if !self.cs.game.in_game && self.cs.game.result.is_some() {
            self.clear_after_game(ClearReason::GameEnded);
            self.fire_change();
        }
    }

    /// 卡牌数据库加载完成后刷新名称显示。
    ///
    /// 这也是 tracker 的「卡库变更」入口：宿主换了一份卡库（`Engine::set_cards`，
    /// 补丁日后台刷新 / 手动刷新 / 切语言）后调用，负缓存作废，补丁日记成「未知」的抽牌按新卡库重算。
    pub fn refresh_names(&mut self) {
        self.cards_generation = self.cards_generation.wrapping_add(1);
        self.rebuild_card_lookups();
        self.fire_change();
    }

    fn rebuild_card_lookups(&mut self) {
        self.deck.invalidate_lookup();
        self.cs.history.opp_deck.invalidate_lookup();
        self.reconcile_unresolved_draws();
    }

    /* ═══════════════════ 事件分派 ═══════════════════ */

    /// 解析器事件入口。
    pub fn on_power(&mut self, ev: &PowerEvent) {
        // Settle before checkpoints and turn changes so the frozen contribution
        // belongs to the same turn in line-by-line and whole-batch playback.
        self.settle_spell_casts();
        match ev {
            PowerEvent::GameStart {
                synthesized,
                reconnect,
                log_time,
            } => self.on_game_start(*synthesized, *reconnect, log_time.as_deref()),
            PowerEvent::GameMeta {
                build_number,
                game_type,
                format_type,
                scenario_id,
            } => self.on_game_meta(
                *build_number,
                game_type.as_deref(),
                format_type.as_deref(),
                *scenario_id,
            ),
            PowerEvent::PlayerName { player_id, name } => {
                if !name.is_empty() {
                    self.cs.player_names.insert(*player_id, name.clone());
                }
            }
            PowerEvent::PlayerTeam { player_id, team_id } => {
                self.on_player_team(*player_id, *team_id);
            }
            PowerEvent::LocalPlayer { player_id, name } => {
                self.on_local_player(*player_id, name.clone());
            }
            PowerEvent::Turn {
                turn,
                current_player_id,
            } => self.on_turn(*turn, *current_player_id),
            PowerEvent::Mulligan { active } => {
                let previous = self.cs.game.during_mulligan.replace(*active);
                if previous != Some(*active) && !self.bg.bg_mode {
                    if *active {
                        // CURRENT_PLAYER and TURN can arrive before BEGIN_MULLIGAN.
                        self.cs.turn_start_wall = 0;
                    } else if previous == Some(true)
                        && !self.catchup
                        && self.cs.game.in_game
                        && self.cs.game.turn > 0
                        && self.cs.current_player_at_turn > 0
                    {
                        self.cs.turn_start_wall = self.now_ms();
                    }
                }
                if !*active {
                    self.cs.game.mulligan_submitted = None;
                    // 过了调度：开局把自己拆掉的牌（Dragon Soul, Shattered）不再在牌库
                    self.consume_start_split_cards();
                }
            }
            PowerEvent::GameOver {
                result,
                turns,
                my_name,
                opp_name,
                local_resolved,
                log_time,
                ..
            } => self.on_game_over(
                result,
                *turns,
                my_name.as_deref(),
                opp_name.as_deref(),
                *local_resolved,
                log_time.as_deref(),
            ),
            PowerEvent::Fatigue { .. }
            | PowerEvent::SecretTriggered { .. }
            | PowerEvent::PlayerTag { .. }
            | PowerEvent::Discover { .. }
            | PowerEvent::DiscoverEnd { .. }
            | PowerEvent::AyaCoinChoice { .. }
            | PowerEvent::AyaCoinResolution { .. }
            | PowerEvent::HandSpellReplaced { .. }
            | PowerEvent::DeckTransformTarget { .. }
            | PowerEvent::HiddenHandTransform { .. }
            | PowerEvent::TransmogrifierResult { .. }
            | PowerEvent::ReplicatingSporeSummons { .. }
            | PowerEvent::BeatrixCopyRevealed { .. }
            | PowerEvent::MugZeeOpeningPower { .. }
            | PowerEvent::SoloistSecretOffered { .. }
            | PowerEvent::DeckDiscoverOffered { .. }
            | PowerEvent::RaithBattlecry { .. }
            | PowerEvent::AzureOathstoneCast { .. }
            | PowerEvent::ArchaedasHammerSpell { .. }
            | PowerEvent::TomeTranslatorDecoded { .. }
            | PowerEvent::ImpFormantInserted { .. }
            | PowerEvent::ImpFormantDrawSummon { .. }
            | PowerEvent::KazakusTrialComponentResolved { .. }
            | PowerEvent::CthunAbilitiesResolved { .. }
            | PowerEvent::CthunAbilitiesTriggered { .. }
            | PowerEvent::DemonicDynamicsFinale { .. }
            | PowerEvent::DarkGiftGranted { .. }
            | PowerEvent::TrustFallPartner { .. }
            | PowerEvent::SuspiciousGuessCopy { .. }
            | PowerEvent::TitanSpawnCopy { .. }
            | PowerEvent::FootstepsHandSource { .. }
            | PowerEvent::IvoryDiscoveryCost { .. }
            | PowerEvent::UnchosenHandOptions { .. }
            | PowerEvent::AssemblyOptionRevealed { .. }
            | PowerEvent::TeaSetHandPair { .. }
            | PowerEvent::FoolsGoldHandPair { .. }
            | PowerEvent::EmergencyMeetingHandGroup { .. }
            | PowerEvent::IcebeltDrawPair { .. }
            | PowerEvent::BeatrixDeckCopies { .. }
            | PowerEvent::RepackagedBox { .. }
            | PowerEvent::SpecimenJarContents { .. }
            | PowerEvent::HoggerCopyRevealed { .. }
            | PowerEvent::HoggerDeckCopies { .. }
            | PowerEvent::GodfreyQueue { .. }
            | PowerEvent::TouristRevealed { .. }
            | PowerEvent::StartOfGameAura { .. }
            | PowerEvent::Zone { .. }
            | PowerEvent::ControlChange { .. }
            | PowerEvent::CreatorUpdate { .. }
            | PowerEvent::Counts { .. }
            | PowerEvent::Reveal { .. }
            | PowerEvent::Joust { .. }
            | PowerEvent::DeckShuffled { .. }
            | PowerEvent::DeckEdge { .. }
            | PowerEvent::DeckTopToBottom { .. }
            | PowerEvent::DrawnSpellCopies { .. }
            | PowerEvent::DrawnSpellCast { .. }
            | PowerEvent::NoxiousBribeCopy { .. }
            | PowerEvent::WorldPillarHand { .. }
            | PowerEvent::DiscoverShuffleResult { .. }
            | PowerEvent::SymphonyResolved { .. }
            | PowerEvent::RelicCast { .. }
            | PowerEvent::HandDiscoveryResult { .. }
            | PowerEvent::EnemyDeckEffectResult { .. }
            | PowerEvent::Hero { .. }
            | PowerEvent::CurrentHero { .. }
            | PowerEvent::Attack { .. }
            | PowerEvent::Damage { .. }
            | PowerEvent::SpellTargetOption { .. }
            | PowerEvent::SpellTargetBranch { .. }
            | PowerEvent::SpellTargetOptionsExpired
            | PowerEvent::UluuChoices { .. }
            | PowerEvent::EntityTag { .. }
            | PowerEvent::ActionCheckpoint { .. }
            | PowerEvent::ActionRollback { .. }
            | PowerEvent::ManaExhausted { .. }
            | PowerEvent::TurnEndedWithoutMana { .. }
            | PowerEvent::CardPlayCount { .. }
            | PowerEvent::SecondCardDrawn { .. }
            | PowerEvent::HeroPowerUsed { .. }
            | PowerEvent::Rewind { .. }
            // POWER 块结束（圣母按对手 / 我方分边，得等 localPlayer 已知）
            // 与 `SUB_SPELL_END`（黑角的烧牌账，`block_source.rs`）都进构筑会话，与其它对局事件一样先过缓冲
            | PowerEvent::PowerBlockEnd { .. }
            | PowerEvent::SubSpellEnd { .. } => {
                if self.cs.my_player_id == 0 {
                    // 环形缓冲：满则丢最旧；localPlayer 到达后按原顺序重放（含 turn）。
                    self.enqueue_pending(ev.clone());
                    return;
                }
                self.handle_game_event(ev);
            }
        }
    }

    /// 暂存事件；满 [`MAX_PENDING`] 后再进入一条就丢弃最旧项。
    fn enqueue_pending(&mut self, ev: PowerEvent) {
        self.cs.pending.push_back(ev);
        let buffered = self.cs.pending.len();
        // localPlayer 迟迟不解析时，每积累一批就试一次 tracker 侧弱启发
        if buffered.is_multiple_of(LOCAL_GUESS_EVERY) && self.try_guess_local_player() {
            return;
        }
        if buffered <= MAX_PENDING {
            return;
        }
        self.cs.pending.pop_front();
        // 已丢事件：本局视图可能不完整，置位供 GameVM 警示
        self.cs.pending_overflowed = true;
    }

    /// 根据缓冲事件和已知手牌尝试推断本地玩家。
    fn try_guess_local_player(&mut self) -> bool {
        if self.cs.my_player_id != 0 {
            return false;
        }
        let mut tally: IndexMap<i64, i64> = IndexMap::new();
        for ev in &self.cs.pending {
            let controller = match ev {
                PowerEvent::Zone {
                    to,
                    card_id,
                    controller,
                    ..
                } if to == "HAND" && !card_id.is_empty() => *controller,
                PowerEvent::Reveal {
                    zone,
                    card_id,
                    controller,
                    ..
                } if zone == "HAND" && !card_id.is_empty() => *controller,
                _ => 0,
            };
            if controller > 0 {
                *tally.entry(controller).or_insert(0) += 1;
            }
        }
        if tally.len() != 1 {
            return false;
        }
        let Some((pid, count)) = tally.first().map(|(p, c)| (*p, *c)) else {
            return false;
        };
        if count < LOCAL_GUESS_MIN_HAND {
            return false;
        }
        self.cs.local_heuristic = true;
        let name = self.cs.player_names.get(&pid).cloned();
        self.on_local_player(pid, name);
        true
    }

    /// 开始新对局并初始化会话状态。
    fn on_game_start(
        &mut self,
        synthesized: Option<bool>,
        reconnect: Option<bool>,
        log_time: Option<&str>,
    ) {
        // 客户端内断线重连：同一局重打 CREATE_GAME + 全量实体快照。
        if reconnect == Some(true) && self.cs.game.in_game {
            self.action_checkpoints.clear();
            self.cs.entity_copied_from.clear();
            self.cs.pending_board_copies.clear();
            self.cs.deck_exit_pending = Default::default();
            self.cs.fins_copies.clear();
            self.cs.cheese_upgrades.clear();
            self.cs.murozond_members.clear();
            self.cs.shuffled_hand_products.clear();
            self.cs.whispers_deck_known_writes.clear();
            self.cs.history.my_amalgam_plays.clear();
            self.cs.play_timeline.mark_history_gap();
            self.cs.history.origin_history.mark_incomplete();
            // 会话留在内存里，断线前的牌库顶 / 底 / 序号也原样在：同样是缺口前的推断，作废
            self.forget_deck_order_after_gap();
            self.cs.game.during_mulligan = Some(false);
            // 重打的全量快照不是起手：调度记录到此为止
            self.cs.mulligan_capture.freeze();
            // 快照之前的法伤与当前发掘档位可能已在断线期间改变（回绕到 0 时快照不打印该标签），等玩家标签重发。
            self.cs.spell_power.clear();
            self.cs.temporary_spell_power.clear();
            self.cs.spell_power_double.clear();
            self.cs.excavate_tier.clear();
            self.synthesized_bind = false;
            self.match_recorded = false;
            // 随后的全量快照会把整手牌重放成 CREATED→HAND：与崩溃重连同一套 replay 表逐张
            // 命中时恢复入手回合 / 来源 / 获得 / held-oracle，快照里没有的（断线期间离手）不留
            self.cs.reconnect_opp_hand_replay = std::mem::take(&mut self.cs.opp_hand);
            self.cs.reconnect_my_hand_gained_replay = std::mem::take(&mut self.cs.my_hand_gained);
            self.cs.reconnect_held_replay = self
                .cs
                .held_spell_casts
                .keys()
                .copied()
                .filter(|eid| self.cs.my_hand.contains_key(eid))
                .collect();
            // 场上随从 / 对手奥秘（连排除集）/ 持续物 / 我方奥秘与手牌同样以快照为准重建：断线期间
            // 离场的实体只会以 CREATED→GRAVEYARD 之类重放，收不到 from:'PLAY' / 'SECRET'
            self.begin_reconnect_board_replay();
            self.mark_unobserved_turn();
            return;
        }
        let synthesized = synthesized == Some(true);
        // 断线后先离开了对局场景（on_scene 已存快照并清场）再重连：解析器照样按 STEP 标出
        // reconnect，但 tracker 已不在局内——与崩溃重连的合成局同样消费快照
        let reconnect_after_leave = reconnect == Some(true);
        self.synthesized_bind = synthesized;
        if synthesized {
            self.decks.allow_stale_bind();
        }
        // 快照只在印记有效期内被合成局 / 离场后的重连消费
        let usable = (synthesized || reconnect_after_leave)
            && reconnect_snapshot_usable(
                self.reconnect_snapshot.as_ref().map(|s| &s.stamp),
                self.now_ms(),
                RECONNECT_SNAPSHOT_TTL_MS,
            );
        let snapshot = if usable {
            self.reconnect_snapshot.clone()
        } else {
            None
        };
        self.reset_after_game();
        self.cs.game = empty_game(true);
        if !synthesized && !reconnect_after_leave {
            self.cs.history.origin_history.begin_game();
        }
        let stable_session_key = stable_session_key(&self.log_session_key);
        self.cs.match_source_key = match (stable_session_key.as_deref(), log_time) {
            (Some(key), Some(lt)) if !key.is_empty() => Some(match_::match_source_key(key, lt)),
            _ => None,
        };
        // 追赶游标的单调水位只在同一局内生效：次日同时段再打的一局不得被钳到上一局结束时刻
        self.log_day_cursor.begin_game();
        self.game_start_log_ts = self.log_timestamp(log_time);
        // 离场后的重连是同一局：战绩来源键 / 开局时刻沿用断线前的（时长按整局算，
        // 追赶重放同一段日志时也得到同一个来源键）
        if let (true, Some(snap)) = (reconnect_after_leave, snapshot.as_ref()) {
            if snap.match_source_key.is_some() {
                self.cs.match_source_key = snap.match_source_key.clone();
            }
            if snap.game_start_log_ts.is_some() {
                self.game_start_log_ts = snap.game_start_log_ts;
            }
        }
        let resumed_wall = snapshot
            .as_ref()
            .filter(|_| reconnect_after_leave)
            .and_then(|s| (s.game_start_wall > 0).then_some(s.game_start_wall));
        // 一份快照三张白名单
        if let Some(snapshot) = snapshot {
            // 战棋会话整份还原：之后与客户端内重连同一口径，快照重放在它上面走一遍
            if let Some(bg) = &snapshot.bg {
                self.bg = bg.clone();
            }
            let active_code = self.active_code.clone();
            let deck_restore = reconnect::restore_reconnect_snapshot(
                &mut self.cs,
                &snapshot,
                active_code.as_deref(),
            );
            self.apply_game_mode_flags();
            if let Some((entries, my_deck_count)) = deck_restore {
                for (dbf, remaining) in &entries {
                    if let Some(entry) = self.deck.get_mut(*dbf) {
                        entry.remaining = (*remaining).clamp(0, entry.initial);
                    }
                }
                self.cs.counts.deck.mine = my_deck_count.max(0);
            }
        }
        if synthesized || reconnect_after_leave {
            // A restored oracle only proves observed history. It cannot rule
            // out casts during the disconnected interval.
            self.cs.play_timeline.mark_history_gap();
            self.cs.history.origin_history.mark_incomplete();
            // history 组把 `deck_positions` 与已知牌的位置原样带了回来：只是缺口前的证据，作废
            self.forget_deck_order_after_gap();
            self.abandon_unsealed_plays();
            self.mark_unobserved_turn();
        }
        // 真实 CREATE_GAME 与已消费 / 已过期的快照都在这里作废
        self.reconnect_snapshot = None;
        self.cs.name.mine = None;
        self.match_recorded = false;
        self.game_start_wall = self.now_ms();
        if let Some(wall) = resumed_wall {
            self.game_start_wall = wall;
        }
    }

    /// 重连 / 中途接入：所在回合有一段没看到，非公平游戏到下一个回合边界前不判。
    fn mark_unobserved_turn(&mut self) {
        self.cs.opp_hero_damaged_on_my_turn = None;
        self.cs.unobserved_turn = Some(0);
    }

    /// 历史缺口（客户端内重连 / 离场后重连 / 合成局）之后作废两方牌库的位置情报——顶 / 底 / 序号——身份保留。
    ///
    /// 重连快照只给实体在哪个区，不给牌库内顺序、也不发洗牌事件：断线期间的洗牌、越时因果、顶底抽牌都看不见，
    /// 缺口前记下的「牌库顶 X / 底 Y」回来后只是过时的证据，不能再当确定值显示。与同处的
    /// `origin_history.mark_incomplete()`（来源史已不完整）同属作废历史推断。口径与洗牌相同
    /// （`clear_deck_order`：序号表清掉、已知牌表只抹位置），只是两方一起、不按玩家 id 挑边——离场后重连 / 合成局
    /// 走到这里时 `reset_after_game` 刚把会话换新、`LocalPlayer` 还没到，两方 id 都还是 0，按 id 点名挑不到对手
    /// 的表；而陷害置顶 / 亡语置底这类显式标记只在已知牌表里、不进序号表，所以两张表都要抹。
    fn forget_deck_order_after_gap(&mut self) {
        self.cs.history.deck_ends = Default::default();
        self.cs.history.deck_positions.clear();
        self.cs.history.deck_dredged.mine.clear();
        self.cs.history.deck_dredged.opp.clear();
        self.cs.history.opp_anonymous_dredged_top = None;
        // R17.7-01：任何未观测历史断层都可能包含断线期暗抽/暗偷，同步递增双侧隐藏离库计数，
        // 确保缺口前记下的牌库已知牌不再保留虚假的「公开保证仍在库」口径。
        self.cs.history.my_hidden_non_top_exits =
            self.cs.history.my_hidden_non_top_exits.saturating_add(1);
        self.cs.history.opp_hidden_non_top_exits =
            self.cs.history.opp_hidden_non_top_exits.saturating_add(1);
        for entry in self
            .cs
            .history
            .deck_known
            .mine
            .values_mut()
            .chain(self.cs.history.deck_known.opp.values_mut())
        {
            entry.position = None;
        }
    }

    /// 更新对局元信息。
    fn on_game_meta(
        &mut self,
        build_number: Option<i64>,
        game_type: Option<&str>,
        format_type: Option<&str>,
        scenario_id: Option<i64>,
    ) {
        let meta = &mut self.cs.meta;
        // DebugPrintGame rebuilds its snapshot one field at a time after reconnect.
        meta.build_number = build_number.or(meta.build_number);
        if let Some(game_type) = game_type {
            meta.game_type = Some(game_type.to_owned());
        }
        if let Some(format_type) = format_type {
            meta.format_type = Some(format_type.to_owned());
        }
        meta.scenario_id = scenario_id.or(meta.scenario_id);
        self.apply_game_mode_flags();
        // 乱斗常为随机/预设卡组：本局没有新的排队事件时不得沿用上一局的 lastQueued。
        if hm_contract::game_type::GameType::TavernBrawl.is(game_type) && !self.synthesized_bind {
            self.drop_stale_brawl_deck();
        }
    }

    fn apply_game_mode_flags(&mut self) {
        let game_type = self.cs.meta.game_type.as_deref();
        self.cs.game.unsupported_mode = unsupported_game_mode(game_type);
        if is_battlegrounds_type(game_type) {
            self.bg.bg_mode = true;
        }
    }

    /// 更新玩家队伍归属。
    fn on_player_team(&mut self, player_id: i64, team_id: i64) {
        let previous = self.bg.bg_team_by_pid.insert(player_id, team_id);
        // TEAM_ID 可能晚于首攻冻结盘；补齐关系后立即重建四盘输入。
        if previous != Some(team_id)
            && self.bg.bg_board_frozen
            && hm_contract::game_type::is_battlegrounds_duo(self.cs.meta.game_type.as_deref())
        {
            self.with_bg_ctx(|ops, ctx| ops.complete_frozen_duo_team_boards(ctx));
        }
    }

    /// 确认本地玩家并处理此前暂存的事件。
    fn on_local_player(&mut self, player_id: i64, name: Option<String>) {
        if self.cs.my_player_id != 0 && self.cs.local_heuristic {
            // 解析器随后给出的权威结论
            if player_id != self.cs.my_player_id {
                self.cs.local_heuristic_conflict = true;
            }
            if name.is_some() {
                self.cs.name.mine = name;
            }
            return;
        }
        if self.cs.my_player_id != 0 && player_id != self.cs.my_player_id {
            // 解析器已发出弱启发结论后又按唯一真名更正（真机缺陷 #7；2026 行序下解析器先压着
            // 弱启发、名字到了才发，这里只剩畸形行序）：此前事件已按旧本地归属、无法重建，
            // 改用新本地继续跟踪，同时置冲突位让 GameVM 提示本局视图可能不准
            self.cs.local_heuristic_conflict = true;
        }
        self.cs.my_player_id = player_id;
        if name.is_some() {
            self.cs.name.mine = name;
        }
        let buffered = std::mem::take(&mut self.cs.pending);
        // turn 也可能早于 localPlayer；必须重新走完整分派。
        for ev in &buffered {
            self.on_power(ev);
        }
    }

    /// 处理回合切换。
    fn on_turn(&mut self, turn: i64, current_player_id: i64) {
        if self.cs.my_player_id == 0 {
            // 回合推进是弱启发的自然检查点
            if !self.try_guess_local_player() {
                self.enqueue_pending(PowerEvent::Turn {
                    turn,
                    current_player_id,
                });
                return;
            }
        }
        if self.cs.unobserved_turn == Some(0) && turn > 0 {
            self.cs.unobserved_turn = Some(turn);
        }
        if turn != self.cs.game.turn {
            self.cs.map_offers.clear();
            self.cs.whispers_deck_known_writes.clear();
            self.cs.forget_following_ghosts(None);
        }
        if current_player_id == 0 {
            self.on_turn_without_current_player(turn);
            return;
        }
        let was_my_turn = self.cs.game.my_turn;
        let prev_turn = self.cs.game.turn;
        let turn_advanced = prev_turn > 0 && turn != prev_turn;
        self.cs.game.turn = turn;
        self.cs.play_timeline.observe_turn(turn);
        let now_my_turn = self.cs.my_player_id > 0 && current_player_id == self.cs.my_player_id;
        let flipped = was_my_turn != now_my_turn;
        let player_changed_before_turn = self.turn_history.player_changed_before_turn;
        // TURN 先到、CURRENT_PLAYER 后到；同一玩家的第二次通知才确认额外回合。
        let extra_turn = self.cs.extra_turn_candidate && !flipped && !turn_advanced;
        if turn_advanced {
            self.action_checkpoints.clear();
        }
        if flipped || extra_turn {
            self.finish_owner_turn_start_secret();
            self.settle_play_secret_elims();
            self.begin_secret_action();
        }
        // 思考计时
        if !self.catchup
            && (self.bg.bg_mode || self.cs.game.during_mulligan != Some(true))
            && (flipped || extra_turn || self.cs.turn_start_wall == 0)
        {
            if self.cs.turn_start_wall > 0 {
                let dt = self.now_ms() - self.cs.turn_start_wall;
                if was_my_turn {
                    self.cs.history.think_ms.mine += dt;
                } else {
                    self.cs.history.think_ms.opp += dt;
                }
            }
            self.cs.turn_start_wall = self.now_ms();
        }
        self.cs.game.my_turn = now_my_turn;
        if extra_turn {
            // 额外回合边界：对手的回合没有到来，非公平游戏说的“对手回合”从哪算起说不清，不判
            self.cs.opp_hero_damaged_on_my_turn = None;
        }
        if was_my_turn && (!self.cs.game.my_turn || extra_turn) {
            self.finish_end_mana_secret(turn);
            self.apply_secret_trigger_now(crate::rules::secrets::SecretTrigger::EndMyTurn);
        }
        // 奥秘方（对手）的回合开始：正常交给对手，或对手的额外回合；我方额外回合时它没有开始
        if !self.cs.game.my_turn && (was_my_turn || extra_turn) {
            if self.cs.in_turn_start_window {
                self.cs.pending_owner_turn_start = self
                    .secret_elimination_candidates(
                        crate::rules::secrets::SecretTrigger::OwnerTurnStart,
                        None,
                    )
                    .map(|p| (turn, p));
            } else {
                self.apply_secret_trigger_now(crate::rules::secrets::SecretTrigger::OwnerTurnStart);
            }
        }
        // 回合切换清零「本回合出牌数」（END_MY_TURN 采样之后）
        if flipped || extra_turn {
            self.cs.extra_turn_candidate = false;
            let unobserved = self.cs.unobserved_turn.is_some_and(|u| u == 0 || u == turn);
            if !unobserved {
                self.cs.unobserved_turn = None;
            }
            self.cs.opp_hero_damaged_on_my_turn =
                (flipped && now_my_turn && !unobserved).then_some(false);
            // CURRENT_PLAYER 也可能先于 TURN：先结算旧回合，等回合号补到时只更新归属，
            // 不把之后的 MAIN_START_TRIGGERS 再认成同一玩家的额外回合。
            self.turn_history.player_changed_before_turn =
                flipped && !turn_advanced && self.turn_history.active == Some(turn) && turn > 0;
            if was_my_turn {
                self.turn_history.my_completed = self.turn_history.active;
            } else {
                self.turn_history.opp_completed = self.turn_history.active;
            }
            self.turn_history.active = (turn > 0).then_some(turn);
            counters::roll_turn_counters(
                &mut self.cs,
                if was_my_turn { Side::Me } else { Side::Opp },
            );
            // 回溯只回滚到本回合那张牌打出之前：回合翻转即清
            self.cs.turn_played.clear();
            self.cs.turn_drawn.clear();
            self.cs.turn_graved.clear();
            self.cs.hero_attacks_this_turn.clear();
            self.cs.hero_extra_attacks_this_turn.clear();
            for state in self.cs.board.values_mut() {
                state.num_attacks_this_turn = 0;
                state.extra_attacks_this_turn = 0;
            }
            // 对手回合刚结束（切换到我方回合）：为「每回合结束减费 1」（如 `BE_257` 破冰而出）
            // 的隐藏手牌补记 -1；若本回合已经收到公开附魔减费则跳过，避免重复扣费。
            if !self.bg.bg_mode && flipped && !was_my_turn && now_my_turn && prev_turn > 0 {
                let targets: Vec<i64> = self
                    .cs
                    .opp_hand
                    .values()
                    .filter(|rec| {
                        rec.visible_card_id().is_none()
                            && rec.turn_end_discount_turn != Some(prev_turn)
                            && rec
                                .creator_card_id
                                .as_deref()
                                .or_else(|| self.public_hand_creator(rec.entity_id))
                                .is_some_and(|id| {
                                    self.rules
                                        .card_families()
                                        .is_some_and(|f| f.is_turn_end_discount_creator(id))
                                })
                    })
                    .map(|rec| rec.entity_id)
                    .collect();
                for eid in targets {
                    *self.cs.opp_hand_cost_delta.entry(eid).or_insert(0) -= 1;
                    if let Some(rec) = self.cs.opp_hand.get_mut(&eid) {
                        rec.turn_end_discount_turn = Some(prev_turn);
                    }
                }
            }
        }
        if self.turn_history.active.is_none() && turn > 0 {
            self.turn_history.active = Some(turn);
        }
        let prev_cp = self.cs.current_player_at_turn;
        if turn_advanced && player_changed_before_turn {
            self.turn_history.active = (turn > 0).then_some(turn);
            self.turn_history.player_changed_before_turn = false;
        } else if !self.bg.bg_mode && turn_advanced && current_player_id == prev_cp {
            self.cs.extra_turn_candidate = true;
        }
        // CURRENT_PLAYER 晚于 TURN 时补齐本回合归属；先于 TURN 时保留刚结束回合的
        // 行动方，直到新回合号到达，避免交接期间的读取把上一回合归给下一位玩家。
        if turn != prev_turn
            || self.cs.current_player_at_turn == 0
            || !self.turn_history.player_changed_before_turn
        {
            self.cs.current_player_at_turn = current_player_id;
        }
        // 战棋：阶段按 GameEntity TURN 奇偶切换，开战 / 收战与血线采样都在战棋包里
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.on_bg_turn(ctx));
        }
    }

    /// 「当前玩家 = 0」的回合事件。
    ///
    /// 重连快照重放时解析器已 reset（`current_player_id = 0`），先按 GameEntity 块发出 `TURN`，
    /// `CURRENT_PLAYER` 要等其后的 Player 块才到。这一条不是回合翻转：不判翻转、不触发「我方回合
    /// 结束」奥秘排除、不滚回合计数器、不结算思考计时，只记回合号。与「非我方回合收到 0」时
    /// [`Tracker::on_turn`] 的旧行为逐项等价——旧实现只在 `my_turn` 为真时把它误判成一次翻转。
    fn on_turn_without_current_player(&mut self, turn: i64) {
        if turn != self.cs.game.turn {
            self.cs.current_player_at_turn = 0;
        }
        self.cs.game.turn = turn;
        self.cs.play_timeline.observe_turn(turn);
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.on_bg_turn(ctx));
        }
    }

    /// 收尾对局并生成战绩。
    fn on_game_over(
        &mut self,
        result: &str,
        turns: i64,
        my_name: Option<&str>,
        opp_name: Option<&str>,
        local_resolved: bool,
        log_time: Option<&str>,
    ) {
        if !self.catchup && self.cs.turn_start_wall > 0 {
            let dt = self.now_ms() - self.cs.turn_start_wall;
            if self.cs.game.my_turn {
                self.cs.history.think_ms.mine += dt;
            } else {
                self.cs.history.think_ms.opp += dt;
            }
            self.cs.turn_start_wall = 0;
        }
        self.cs.game.in_game = false;
        self.cs.game.result = Some(result.to_owned());
        // 战棋血线的终局一点：血线只在 TURN 事件采样，最后一场战斗之后没有下一个
        // TURN，这一场的伤害只能在结算时补采（同一轮就地覆盖末点）——否则出局时曲线停在上一轮
        // 开战前的血量，与同一份 VM 的英雄表（0 血）自相矛盾
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.note_bg_hp_curve(ctx));
        }
        self.cs.cards_played_this_turn.mine = 0;
        self.cs.cards_played_this_turn.opp = 0;
        if my_name.is_some() {
            self.cs.name.mine = my_name.map(str::to_owned);
        }
        // 战棋 gameOver.oppName 只是大厅里 PlayerID 最大的玩家
        if !self.bg.bg_mode && opp_name.is_some() {
            self.cs.name.opp = opp_name.map(str::to_owned);
        }
        // 排队卡组消费打点（乱斗守卫用）
        if let Some(consumed) = self.auto_candidate() {
            self.used_queue_seq = self.used_queue_seq.max(consumed.seq);
        }
        // 战绩纯度门禁
        let unrecorded_type = is_unrecorded_game_type(self.cs.meta.game_type.as_deref());
        let recordable = local_resolved && !unrecorded_type;
        let source_ok = !self.catchup || self.cs.match_source_key.is_some();
        if local_resolved && !self.match_recorded && (unrecorded_type || !source_ok) {
            self.note_unrecorded(unrecorded_type, source_ok, log_time);
        }
        if source_ok && !self.match_recorded && recordable {
            let mut end_ts = self.log_timestamp(log_time);
            if let (Some(end), Some(start)) = (end_ts, self.game_start_log_ts) {
                if end < start {
                    end_ts = Some(end + 24 * 60 * 60 * 1000);
                }
            }
            let duration_sec = match (end_ts, self.game_start_log_ts) {
                (Some(end), Some(start)) if end >= start && end - start <= 12 * 60 * 60 * 1000 => {
                    Some(round_half_away_from_zero((end - start) as f64 / 1000.0))
                }
                _ => None,
            };
            let mut record = self.build_match_record(result, turns, end_ts, duration_sec);
            // 上一场战斗的盘面要在落库这一刻取：`bgVM()` 是 `&mut self`（BgOps 带缓存），
            // build_match_record 只借用 self，需修改状态的收尾保留在此调用点。
            if self.bg.bg_mode {
                record.bg_last_combat = self
                    .bg_vm()
                    .as_ref()
                    .and_then(crate::bg::view::snapshot_bg_board_export);
                // 本局认出的饰品 / 黑暗赠礼选择（本机统计的来源；没有就不写键）
                if !self.bg.bg_offer_picks.is_empty() {
                    record.bg_offer_picks = Some(self.bg.bg_offer_picks.clone());
                }
            }
            let catchup = self.catchup;
            (self.on_match)(record, catchup);
            self.match_recorded = true;
        }
    }

    /// 记一条 Tracker 侧的「本局不记战绩」原因（见 `unrecorded_notes`；不含玩家名）。
    fn note_unrecorded(&mut self, unrecorded_type: bool, source_ok: bool, log_time: Option<&str>) {
        const UNRECORDED_NOTES_MAX: usize = 8;
        let mut why: Vec<&str> = Vec::new();
        if unrecorded_type {
            why.push("模式不记战绩");
        }
        if !source_ok {
            why.push("追赶缺 sourceKey（会话目录名或开局时刻缺失）");
        }
        if self.unrecorded_notes.len() >= UNRECORDED_NOTES_MAX {
            self.unrecorded_notes.remove(0);
        }
        self.unrecorded_notes.push(format!(
            "{}；模式={}，追赶={}，终局时刻={}",
            why.join("、"),
            self.cs.meta.game_type.as_deref().unwrap_or("?"),
            self.catchup,
            log_time.filter(|s| !s.is_empty()).unwrap_or("?"),
        ));
    }

    /// 取走 Tracker 侧的「本局不记战绩」诊断（宿主写日志；hm-core 不依赖日志框架）。
    pub fn take_unrecorded_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.unrecorded_notes)
    }

    /// 事件 → 构筑会话。
    fn handle_game_event(&mut self, ev: &PowerEvent) {
        // 调度记录的取数：与构筑会话吃同一条（已按原序重放的）事件流
        if !self.bg.bg_mode {
            let me = self.cs.my_player_id;
            self.cs.mulligan_capture.on_event(ev, me);
        }
        self.cs_handle_game_event(ev);
    }

    /* ═══════════════════ 共用判定 ═══════════════════ */

    /// 统一的对手 playerId 解析。
    #[must_use]
    pub fn resolve_opp_pid(&self, candidates: Option<&[i64]>) -> i64 {
        let me = self.cs.my_player_id;
        let not_me = |pid: i64| pid > 0 && pid != me;
        if self.bg.bg_mode {
            if self.bg.bg_next_opp_pid > 0
                && candidates.is_none_or(|c| c.contains(&self.bg.bg_next_opp_pid))
            {
                return self.bg.bg_next_opp_pid;
            }
            let owned: Vec<i64>;
            let pool: &[i64] = match candidates {
                Some(c) => c,
                None => {
                    owned = self.bg.heroes_bg.values().map(|h| h.player_id).collect();
                    &owned
                }
            };
            let ctx = self.bg_read_ctx();
            for pid in pool {
                if not_me(*pid) && !self.bg_ops.is_bg_teammate(&ctx, *pid) {
                    return *pid;
                }
            }
            return 0;
        }
        if let Some(candidates) = candidates {
            for pid in candidates {
                if not_me(*pid) {
                    return *pid;
                }
            }
            return 0;
        }
        // 构筑无候选：日志见过的玩家中唯一「非我」playerId
        let cs = &self.cs;
        let seen: IndexSet<i64> = cs
            .heroes
            .keys()
            .chain(cs.fatigue.keys())
            .chain(cs.corpses.keys())
            .chain(cs.corpses_spent.keys())
            .chain(cs.excavate_tier.keys())
            .chain(cs.max_resources.keys())
            .copied()
            .filter(|pid| not_me(*pid))
            .collect();
        if seen.len() == 1 {
            seen[0]
        } else {
            0
        }
    }

    /// 查询指定玩家的职业。
    ///
    /// 卡库查不到英雄卡（补丁日 / 商城新皮肤，HearthstoneJSON 与随包快照都还没收录）时退回英雄
    /// 实体自己的 `CLASS` 标签：否则这一局的职业永久记成空，分职业统计进「未知」、
    /// 职业筛选漏局、对手原型不判。卡库查得到时仍以卡库为准（与既有口径一致）。
    #[must_use]
    pub fn class_of_player(&self, pid: i64) -> Option<String> {
        let hero = self.cs.heroes.get(&pid)?;
        self.cards
            .class_of(hero)
            .or_else(|| self.cs.hero_classes.get(&pid).cloned())
    }

    /// 我方当前英雄技能卡号（如 `HERO_08bp` 或异画皮肤技能卡号）；尚未看到实体时 `None`。
    #[must_use]
    pub fn my_hero_power_card_id(&self) -> Option<String> {
        let eid = self.cs.hero_power_entity.get(&self.cs.my_player_id)?;
        self.cs
            .hero_power_cards
            .get(eid)
            .filter(|id| !id.is_empty())
            .cloned()
    }

    fn generation_hero(&self, player: i64) -> session::GenerationHero {
        session::GenerationHero {
            class: self.current_pool_hero_class(player),
            faction_hero: self.cs.active_faction_heroes.get(&player).copied(),
        }
    }

    fn note_faction_hero(&mut self, player: i64, id: &str) {
        if let Some(hero) = crate::card_id::starcraft_hero(id) {
            self.cs.active_faction_heroes.insert(player, hero);
        } else {
            self.cs.active_faction_heroes.shift_remove(&player);
        }
    }

    fn current_pool_hero_class(&self, player: i64) -> Option<String> {
        if let Some((card, class)) = self.cs.current_pool_heroes.get(&player) {
            class.clone().or_else(|| self.cards.class_of(card))
        } else {
            self.class_of_player(player)
        }
    }

    /// 先后手只在调度窗口判定。
    pub(crate) fn note_opening_coin_play(&mut self) {
        if self.bg.bg_mode || !self.cs.game.in_game || self.cs.game.turn > 1 {
            return;
        }
        if self.cs.my_hand.is_empty() {
            return;
        }
        let mut has_coin = false;
        let mut known = 0;
        for card_id in self.cs.my_hand.values() {
            if card_id.is_empty() {
                continue;
            }
            known += 1;
            if is_the_coin(card_id) {
                has_coin = true;
            }
        }
        if has_coin {
            self.cs.history.opening_coin_play = Some(CoinPlay::Coin);
            return;
        }
        if self.cs.history.opening_coin_play.is_some() {
            return;
        }
        if known == 3 {
            self.cs.history.opening_coin_play = Some(CoinPlay::Play);
        }
    }

    /// 本地玩家名。
    #[must_use]
    pub fn local_player_name(&self) -> Option<&str> {
        self.cs.name.mine.as_deref()
    }

    /// A sample identifies a specific card print. Core and expansion versions may differ.
    pub fn set_arena_discover_samples(&mut self, ids: &[String], patch: Option<i64>) {
        let ids: IndexSet<_> = ids.iter().filter(|id| !id.is_empty()).cloned().collect();
        self.arena_discover_samples = (!ids.is_empty()).then_some((ids, patch));
    }

    /// 已装载的竞技场发现样本卡号数。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn arena_discover_pool_size(&self) -> usize {
        self.arena_discover_samples
            .as_ref()
            .map_or(0, |(ids, _)| ids.len())
    }

    /* ═══════════════════ 战棋接缝 ═══════════════════ */

    /// 借一次 [`BgCtx`] 给战棋实现。
    ///
    /// `bg_ops` 与 `bg` / `cs` / `cards` 是 [`crate::tracker::Tracker`] 的不同字段，但闭包同时要
    /// `&mut self.bg_ops` 与 `&mut self.bg`，借用检查器在方法调用里看不出不相交，
    /// 故先把 `bg_ops` 临时取出（`Box` 换成 `NoBg` 占位）再放回。
    pub(crate) fn with_bg_ctx<R>(
        &mut self,
        f: impl FnOnce(&mut dyn BgOps, &mut BgCtx<'_>) -> R,
    ) -> R {
        let mut ops = std::mem::replace(&mut self.bg_ops, Box::new(NoBg) as Box<dyn BgOps>);
        let mut ctx = BgCtx {
            bg: &mut self.bg,
            cs: &self.cs,
            cards: &*self.cards,
        };
        let out = f(&mut *ops, &mut ctx);
        self.bg_ops = ops;
        out
    }

    /// 只读上下文（trait 里签名为 `&self` 的那几个方法用）。
    #[must_use]
    pub(crate) fn bg_read_ctx(&self) -> BgReadCtx<'_> {
        BgReadCtx {
            bg: &self.bg,
            cs: &self.cs,
            cards: &*self.cards,
        }
    }

    /* ═══════════════════ 视图 ═══════════════════ */

    /// 纯读视图。
    #[must_use]
    pub fn game_vm(&self) -> GameVM {
        let opp_pid = if self.bg.bg_mode {
            0
        } else {
            self.resolve_opp_pid(None)
        };
        let local_unresolved = self.cs.game.in_game
            && ((self.cs.my_player_id == 0 && !self.cs.pending.is_empty())
                || self.cs.local_heuristic_conflict);
        let mut vm = self.cs.game.clone();
        // 局类型与赛制只记在 cs.meta 一处
        vm.game_type = self.cs.meta.game_type.clone();
        vm.format_type = self.cs.meta.format_type.clone();
        vm.my_class = self.class_of_player(self.cs.my_player_id);
        vm.turn_started_at = (self.cs.game.in_game && self.cs.turn_start_wall > 0)
            .then_some(self.cs.turn_start_wall);
        vm.my_think_sec = (self.cs.history.think_ms.mine as f64 / 1000.0).floor();
        vm.opp_think_sec = (self.cs.history.think_ms.opp as f64 / 1000.0).floor();
        vm.coin_play = self.cs.history.opening_coin_play;
        vm.pending_overflow = self.cs.pending_overflowed.then_some(true);
        vm.local_unresolved = local_unresolved.then_some(true);
        vm.play_timeline_truncated = self.cs.history.play_timeline_truncated.then_some(true);
        // unsupported_mode 已在 cs.game 里，clone 时带过来
        vm.match_started_at = self.retained_match_started_at();
        // 英雄血甲 / 法力 / 关键词 / 攻击 / 法强只在构筑局填：`cs.game` 自己从不写这些字段，战棋局保持缺省
        if !self.bg.bg_mode {
            let mine =
                views::constructed_hero_vitals(self.cs.hero_vitals.get(&self.cs.my_player_id));
            let opp = views::constructed_hero_vitals(self.cs.hero_vitals.get(&opp_pid));
            let my_pid = self.cs.my_player_id;
            let my_mana = views::remaining_mana(
                self.cs.mana.get(&my_pid).copied(),
                self.cs.temp_mana.get(&my_pid).copied(),
                self.cs.mana_used.get(&my_pid).copied(),
            );
            let opp_mana = views::remaining_mana(
                self.cs.mana.get(&opp_pid).copied(),
                self.cs.temp_mana.get(&opp_pid).copied(),
                self.cs.mana_used.get(&opp_pid).copied(),
            );
            if let Some(m) = mine {
                vm.my_hero_hp = Some(m.hp);
                vm.my_hero_max_hp = Some(m.max_hp);
                vm.my_hero_armor = self
                    .cs
                    .hero_vitals
                    .get(&my_pid)
                    .filter(|v| v.armor_known)
                    .map(|_| m.armor);
            }
            if let Some(o) = opp {
                vm.opp_hero_hp = Some(o.hp);
                vm.opp_hero_max_hp = Some(o.max_hp);
                vm.opp_hero_armor = self
                    .cs
                    .hero_vitals
                    .get(&opp_pid)
                    .filter(|v| v.armor_known)
                    .map(|_| o.armor);
            }
            if let Some(m) = my_mana {
                vm.my_mana = Some(m);
                vm.my_mana_max = self.cs.mana.get(&my_pid).copied();
            }
            if let Some(m) = opp_mana {
                vm.opp_mana = Some(m);
                vm.opp_mana_max = self.cs.mana.get(&opp_pid).copied();
            }
            let hero_keywords = |pid| {
                self.cs
                    .hero_entity_id
                    .get(&pid)
                    .and_then(|eid| self.cs.current_keywords(*eid))
                    .filter(|labels| !labels.is_empty())
            };
            vm.my_hero_keywords = hero_keywords(my_pid);
            vm.opp_hero_keywords = hero_keywords(opp_pid);
            vm.my_hero_atk = self.cs.hero_atk.get(&my_pid).copied().filter(|a| *a > 0);
            vm.opp_hero_atk = self.cs.hero_atk.get(&opp_pid).copied().filter(|a| *a > 0);
            // 法伤：“+N”是合计；翻倍时另给倍数 2^k（翻倍乘的是整次法术伤害，不能折进 N）。
            // 翻倍层数不知道时整格不出，免得照不翻倍去算
            let spell_power = |pid: i64| -> (Option<i64>, Option<i64>) {
                let Some(k) = self
                    .cs
                    .spell_power_double
                    .get(&pid)
                    .copied()
                    .filter(|k| (0..=30).contains(k))
                else {
                    return (None, None);
                };
                let total = self.cs.spell_power.get(&pid).copied().filter(|a| *a > 0);
                (total, (k > 0).then(|| 1_i64 << k))
            };
            (vm.my_spell_power, vm.my_spell_power_double) = spell_power(my_pid);
            (vm.opp_spell_power, vm.opp_spell_power_double) = spell_power(opp_pid);
        }
        vm
    }

    /// 组装发现视图。
    #[must_use]
    pub fn discover_vm(&self) -> Option<DiscoverVM> {
        if let Some(assembly) = self.live_assemble_vm() {
            return Some(assembly);
        }
        if self.assembly_choice_hidden() {
            return None;
        }
        let d = self.cs.discover.as_ref()?;
        if d.cards.is_empty() {
            return None;
        }
        if d.source_card_id.as_deref() == Some(crate::card_id::DARK_GIFT_PROXY)
            && (self.cs.my_player_id <= 0 || d.player_id != Some(self.cs.my_player_id))
        {
            return None;
        }
        let mine = d.player_id.is_none() || d.player_id == Some(self.cs.my_player_id);
        if !mine {
            return None;
        }
        let source = d
            .originating_card_id
            .as_deref()
            .and_then(|id| self.cards.get_by_alias(id))
            .or_else(|| {
                d.source_card_id
                    .as_deref()
                    .and_then(|id| self.cards.get_by_alias(id))
            });
        let arena_samples = self
            .arena_discover_samples
            .as_ref()
            .filter(|_| hm_contract::game_type::is_arena_type(self.cs.meta.game_type.as_deref()));
        Some(DiscoverVM {
            source_name: d
                .source_card_id
                .as_ref()
                .map(|id| source.map_or_else(|| id.clone(), |c| c.name.clone())),
            cards: d
                .cards
                .iter()
                .map(|c| {
                    let (entity_id, face) = c.displayed_card();
                    let dark_gift = c.offered_gift().map(|(gift_entity, gift_id)| {
                        let gift = self.cards.get_by_alias(gift_id);
                        hm_contract::types::DiscoverGiftVM {
                            entity_id: gift_entity,
                            card_id: gift_id.to_owned(),
                            name: gift.map_or_else(|| gift_id.to_owned(), |g| g.name.clone()),
                            cost: gift.map_or(0, |g| g.cost),
                        }
                    });
                    let card = self.cards.get_by_alias(face);
                    let sample = arena_samples.filter(|(ids, _)| ids.contains(face));
                    let assemble = self
                        .assemble_choice_text(c.entity_id, &c.card_id)
                        .or_else(|| self.assembled_text(entity_id, face));
                    DiscoverCardVM {
                        entity_id,
                        dark_gift,
                        assemble_half: self.assemble_choice_half(c.entity_id),
                        assemble,
                        card_id: face.to_owned(),
                        name: card.map_or_else(
                            || face.to_owned(),
                            |card| {
                                self.assembled_name(entity_id, face, &card.name)
                                    .unwrap_or_else(|| card.name.clone())
                            },
                        ),
                        cost: card.map_or(0, |x| x.cost),
                        in_arena_pool: sample.map(|_| true),
                        arena_discover_sample_patch: sample.and_then(|(_, patch)| *patch),
                        ..DiscoverCardVM::default()
                    }
                })
                .collect(),
        })
    }

    /// 组装持续效果视图。
    #[must_use]
    pub fn effects_vm(&self) -> Option<EffectsVM> {
        use crate::rules::deck_affect::{PlayerEffectMode, PlayerEffectTarget};
        if self.cs.my_player_id <= 0 {
            return None;
        }
        let mut mine: Vec<EffectVM> = Vec::new();
        let mut opp: Vec<EffectVM> = Vec::new();
        for e in self.cs.effects.values() {
            if e.controller <= 0 {
                continue;
            }
            let player_effect = matches!(
                e.kind,
                hm_contract::types::EffectKind::Permanent
                    | hm_contract::types::EffectKind::Conditional
                    | hm_contract::types::EffectKind::Temporary
            )
            .then(|| self.rules.player_effect_of(&e.card_id))
            .flatten();
            if (player_effect.is_some() || e.kind == hm_contract::types::EffectKind::Objective)
                && self.bg.bg_mode
            {
                continue;
            }
            let display_id = player_effect.map_or(e.card_id.as_str(), |rule| rule.card_id.as_str());
            // The public ongoing spell outlives its per-turn charge (e.g. Love Everlasting).
            // Keep enemy-target debuffs on the affected side as well as the owner's objective.
            if player_effect.is_some_and(|rule| {
                rule.mode == PlayerEffectMode::Temporary
                    && rule.target == PlayerEffectTarget::Controller
            }) && self.cs.effects.values().any(|source| {
                source.kind == hm_contract::types::EffectKind::Objective
                    && source.controller == e.controller
                    && self.same_card(&source.card_id, display_id)
            }) {
                continue;
            }
            let card = self.cards.get(display_id);
            let mut vm = EffectVM {
                // A controller's effect with a reviewed hover rule can be inspected
                // using the printed card even after the spell itself left play.
                entity_id: player_effect
                    .is_none_or(|rule| {
                        rule.target == PlayerEffectTarget::Controller
                            && self.rules.highlight_of(&e.card_id).is_some()
                    })
                    .then_some(e.entity_id),
                card_id: display_id.to_owned(),
                name: card.map_or_else(
                    || display_id.to_owned(),
                    |c| {
                        self.assembled_name(e.entity_id, display_id, &c.name)
                            .unwrap_or_else(|| c.name.clone())
                    },
                ),
                cost: card.map_or(0, |c| c.cost),
                kind: e.kind,
                keywords: self.cs.current_keywords(e.entity_id),
                assemble: self.assembled_text(e.entity_id, display_id),
                ..EffectVM::default()
            };
            // Spell-school rows put per-school charge labels in `keywords` instead of keyword labels.
            if player_effect.is_some_and(|rule| rule.mode == PlayerEffectMode::SpellSchools) {
                vm.keywords = self.spell_school_charges(e.controller, display_id);
            }
            // Countdown-style rows show their progress in `keywords` as well.
            if let Some(progress) = player_effect.and_then(|rule| rule.progress) {
                if let Some((text, danger)) =
                    self.effect_progress(e.entity_id, e.controller, &e.card_id, progress)
                {
                    vm.keywords = Some(vec![text]);
                    if danger {
                        vm.danger = Some(true);
                    }
                }
            } else if vm.keywords.is_none()
                && self.rules.counter_table_contains(
                    crate::tracker::rules_api::CounterTable::RuniGuardianEnchantmentIds,
                    &e.card_id,
                )
            {
                if let Some(entered) = e.entered_turn.filter(|&t| t > 0 && self.cs.game.turn >= t) {
                    let rem = (2 - (self.cs.game.turn - entered + 1).div_euclid(2)).clamp(1, 2);
                    vm.keywords = Some(vec![hm_contract::presentation::UiText::raw(
                        rem.to_string(),
                    )]);
                    if rem <= 1 {
                        vm.danger = Some(true);
                    }
                }
            }
            let is_eliza = self.rules.counter_table_contains(
                crate::tracker::rules_api::CounterTable::ElizaGorebladeEnchantmentIds,
                &e.card_id,
            );
            if is_eliza {
                let total_atk = self
                    .cs
                    .effects
                    .iter()
                    .filter(|(_, other)| {
                        other.controller == e.controller
                            && self.rules.counter_table_contains(
                                crate::tracker::rules_api::CounterTable::ElizaGorebladeEnchantmentIds,
                                &other.card_id,
                            )
                    })
                    .fold(0_i64, |sum, (eid, _)| {
                        sum.saturating_add(self.cs.spawn_time_count.get(eid).copied().unwrap_or(1))
                    });
                if total_atk > 0 {
                    vm.keywords = Some(vec![hm_contract::presentation::UiText::raw(format!(
                        "+{total_atk}"
                    ))]);
                }
            }
            // A quest's progress means nothing until its goal has been read.
            if e.kind == hm_contract::types::EffectKind::Quest {
                if let (Some(progress), Some(total)) = (e.progress, e.total.filter(|t| *t > 0)) {
                    vm.progress = Some(progress);
                    vm.total = Some(total);
                }
            }
            if e.kind == hm_contract::types::EffectKind::Objective {
                vm.progress = e.progress;
                vm.total = e.total;
            }
            // 已消耗的耐久未知时剩余耐久也未知
            let durability = e
                .durability
                .filter(|_| !self.cs.effect_damage_unlisted.contains(&e.entity_id));
            if e.kind == hm_contract::types::EffectKind::Weapon {
                vm.durability = durability;
                vm.damage = e.damage;
                vm.atk = self.cs.weapon_atk.get(&e.entity_id).copied().or(e.atk);
            }
            if e.kind == hm_contract::types::EffectKind::Location {
                vm.cooldown = e.cooldown;
                vm.uses = durability.map(|n| (n - e.damage.unwrap_or(0)).max(0));
            }
            // 武器「攻/剩余耐久」、任务达成
            crate::game_view::decorate_effect(&mut vm);
            let controlled_by_me = e.controller == self.cs.my_player_id;
            let (affects_me, affects_opp) =
                match player_effect.map_or(PlayerEffectTarget::Controller, |rule| rule.target) {
                    PlayerEffectTarget::Controller => (controlled_by_me, !controlled_by_me),
                    PlayerEffectTarget::Opponent => (!controlled_by_me, controlled_by_me),
                    PlayerEffectTarget::Both => (true, true),
                };
            if affects_me {
                push_effect_vm(&mut mine, vm.clone(), player_effect);
            }
            if affects_opp {
                push_effect_vm(&mut opp, vm, player_effect);
            }
        }
        self.append_played_global_effects(&mut mine, &mut opp);
        let sort = |list: &mut Vec<EffectVM>| {
            list.sort_by(|a, b| {
                effect_kind_order(a.kind)
                    .cmp(&effect_kind_order(b.kind))
                    .then(a.cost.cmp(&b.cost))
                    .then_with(|| compare_card_name(&a.name, &b.name))
            });
        };
        sort(&mut mine);
        sort(&mut opp);
        let void_mine = self.void_zone_vm(true);
        let void_opp = self.void_zone_vm(false);
        let godfrey_mine = self.godfrey_zone_vm(true);
        let godfrey_opp = self.godfrey_zone_vm(false);
        if mine.is_empty()
            && opp.is_empty()
            && [&void_mine, &void_opp, &godfrey_mine, &godfrey_opp]
                .iter()
                .all(|zone| zone.is_none())
        {
            return None;
        }
        Some(EffectsVM {
            mine,
            opp,
            void_mine,
            void_opp,
            godfrey_mine,
            godfrey_opp,
        })
    }

    fn append_played_global_effects(&self, mine: &mut Vec<EffectVM>, opp: &mut Vec<EffectVM>) {
        use crate::rules::deck_affect::{PlayerEffectMode, PlayerEffectRule, PlayerEffectTarget};
        use hm_contract::types::EffectKind;
        if self.bg.bg_mode || self.cs.my_player_id <= 0 {
            return;
        }
        let mut entries: Vec<(i64, String)> = self.cs.history.global_card_effects.clone();
        // 对战开始全局效果卡：我方查套牌表及我方公开/手牌实体，对手仅查公开实体（绝不读隐藏手牌/导入卡组），去重登记。
        let mut note_start_of_game = |pid: i64, card_id: &str| {
            if pid <= 0 || card_id.is_empty() {
                return;
            }
            if self
                .rules
                .played_global_effect_of(card_id)
                .is_some_and(|r| r.start_of_game)
            {
                let base = crate::card_id::strip_set_prefix(card_id).to_owned();
                if !entries.iter().any(|(c, id)| *c == pid && id == &base) {
                    entries.push((pid, base));
                }
            }
        };
        let my_pid = self.cs.my_player_id;
        for e in self.deck.values() {
            if let Some(card) = self.cards.get_by_dbf(e.dbf_id) {
                note_start_of_game(my_pid, &card.id);
            }
        }
        for cid in self.cs.my_hand.values() {
            note_start_of_game(my_pid, cid);
        }
        for cid in self.cs.played.mine.keys() {
            note_start_of_game(my_pid, cid);
        }
        for cid in &self.cs.counter_seen.mine {
            note_start_of_game(my_pid, cid);
        }
        let opp_pid = self.resolve_opp_pid(None);
        if opp_pid > 0 {
            for cid in self.cs.played.opp.keys() {
                note_start_of_game(opp_pid, cid);
            }
            for rec in self.cs.opp_hand.values() {
                if let Some(cid) = rec.card_id.as_deref() {
                    note_start_of_game(opp_pid, cid);
                }
            }
            for m in self.cs.minions_in_play.values() {
                if m.controller == opp_pid {
                    note_start_of_game(opp_pid, &m.card_id);
                }
            }
            for cid in &self.cs.counter_seen.opp {
                note_start_of_game(opp_pid, cid);
            }
        }
        for (controller, card_id) in entries {
            let Some(rule) = self.rules.played_global_effect_of(&card_id) else {
                continue;
            };
            let kind = match rule.mode {
                PlayerEffectMode::Permanent => EffectKind::Permanent,
                PlayerEffectMode::Conditional | PlayerEffectMode::SpellSchools => {
                    EffectKind::Conditional
                }
                PlayerEffectMode::Temporary => EffectKind::Temporary,
            };
            let card = self.cards.get_by_alias(&card_id);
            let vm = EffectVM {
                entity_id: None,
                card_id: card_id.clone(),
                name: card.map_or_else(|| card_id.clone(), |c| c.name.clone()),
                cost: card.map_or(0, |c| c.cost),
                kind,
                ..EffectVM::default()
            };
            let synth_rule = PlayerEffectRule {
                card_id,
                unique: rule.unique,
                mode: rule.mode,
                target: rule.target,
                progress: None,
            };
            let controlled_by_me = controller == self.cs.my_player_id;
            let (affects_me, affects_opp) = match rule.target {
                PlayerEffectTarget::Controller => (controlled_by_me, !controlled_by_me),
                PlayerEffectTarget::Opponent => (!controlled_by_me, controlled_by_me),
                PlayerEffectTarget::Both => (true, true),
            };
            if affects_me {
                push_effect_vm(mine, vm.clone(), Some(&synth_rule));
            }
            if affects_opp {
                push_effect_vm(opp, vm, Some(&synth_rule));
            }
        }
    }

    fn void_zone_vm(&self, mine: bool) -> Option<SpecialZoneVM> {
        if self.cs.my_player_id <= 0 || self.cs.history.void_cards.is_empty() {
            return None;
        }
        let cards = self
            .cs
            .history
            .void_cards
            .values()
            .filter(|card| card.controller > 0 && (card.controller == self.cs.my_player_id) == mine)
            .map(|card| card.card_id.as_str());
        self.special_zone_vm(
            cards,
            0,
            self.cs.play_timeline.has_gap() || self.cs.pending_overflowed,
        )
    }

    fn godfrey_zone_vm(&self, mine: bool) -> Option<SpecialZoneVM> {
        if self.cs.my_player_id <= 0 {
            return None;
        }
        if mine {
            if self.cs.godfrey_queues.is_empty() {
                return None;
            }
            let queues = self
                .cs
                .godfrey_queues
                .values()
                .filter(|queue| queue.controller == self.cs.my_player_id);
            let hidden = queues.clone().fold(0_i64, |total, queue| {
                total.saturating_add((queue.count - queue.known_cards.len() as i64).max(0))
            });
            let cards =
                queues.flat_map(|queue| queue.known_cards.iter().map(|(_, id)| id.as_str()));
            return self.special_zone_vm(cards, hidden, false);
        }
        self.godfrey_opp_zone_vm()
    }

    /// 对手戈弗雷区域（R15-D3-02）：绝不按 `godfrey_queues[atlas].known_cards` 逐张扣减隐藏回手牌
    /// （防烧 `{A, B}` 回手 `A` 后只展示 `[B]` 差集反推泄密 `A`）；仅由公开烧毁池减去已公开打出/揭示的牌构成。
    fn godfrey_opp_zone_vm(&self) -> Option<SpecialZoneVM> {
        let mut remaining_cards: Vec<&str> = Vec::new();
        let mut hidden: i64 = 0;
        let mut seen_atlases = IndexSet::new();
        for (&atlas_eid, (ctrl, burned)) in &self.cs.history.godfrey_burned_pool {
            if *ctrl <= 0 || *ctrl == self.cs.my_player_id {
                continue;
            }
            seen_atlases.insert(atlas_eid);
            let queue_count = self
                .cs
                .godfrey_queues
                .get(&atlas_eid)
                .filter(|q| q.controller == *ctrl)
                .map_or(0, |q| q.count);
            let mut resolved_counts: std::collections::HashMap<&str, usize> =
                std::collections::HashMap::new();
            if let Some(resolved) = self.cs.history.godfrey_resolved_cards.get(&atlas_eid) {
                for cid in resolved.values() {
                    *resolved_counts.entry(cid.as_str()).or_default() += 1;
                }
            }
            let mut atlas_known = 0_i64;
            for cid in burned.values() {
                if let Some(left) = resolved_counts.get_mut(cid.as_str()) {
                    if *left > 0 {
                        *left -= 1;
                        continue;
                    }
                }
                if !cid.is_empty() {
                    remaining_cards.push(cid.as_str());
                    atlas_known += 1;
                }
            }
            if queue_count > atlas_known {
                hidden = hidden.saturating_add(queue_count - atlas_known);
            }
        }
        for (&atlas_eid, queue) in &self.cs.godfrey_queues {
            if queue.controller <= 0
                || queue.controller == self.cs.my_player_id
                || seen_atlases.contains(&atlas_eid)
            {
                continue;
            }
            hidden = hidden.saturating_add((queue.count - queue.known_cards.len() as i64).max(0));
            for (_, cid) in &queue.known_cards {
                remaining_cards.push(cid.as_str());
            }
        }
        self.special_zone_vm(remaining_cards.into_iter(), hidden, false)
    }

    fn special_zone_vm<'a>(
        &self,
        ids: impl Iterator<Item = &'a str>,
        hidden_count: i64,
        partial: bool,
    ) -> Option<SpecialZoneVM> {
        let mut hidden_count = hidden_count.max(0);
        let mut counts: IndexMap<&str, i64> = IndexMap::new();
        for id in ids {
            if id.is_empty() {
                hidden_count += 1;
            } else {
                *counts.entry(id).or_default() += 1;
            }
        }
        if counts.is_empty() && hidden_count == 0 {
            return None;
        }
        let mut cards = counts
            .into_iter()
            .map(|(id, count)| {
                let card = self.cards.get_by_alias(id);
                SpecialZoneCardVM {
                    card_id: id.to_owned(),
                    name: card.map_or_else(|| id.to_owned(), |card| card.name.clone()),
                    cost: card.map_or(0, |card| card.cost),
                    count,
                }
            })
            .collect::<Vec<_>>();
        cards.sort_by(|a, b| {
            a.cost
                .cmp(&b.cost)
                .then_with(|| compare_card_name(&a.name, &b.name))
        });
        Some(SpecialZoneVM {
            cards,
            hidden_count,
            partial,
        })
    }

    /// Reprints such as Legacy `LEG_` cards get their own id and dbf but keep the
    /// card's name and type. A card missing from the database only matches by id.
    fn same_card(&self, a: &str, b: &str) -> bool {
        if crate::card_id::strip_set_prefix(a) == crate::card_id::strip_set_prefix(b) {
            return true;
        }
        let (Some(x), Some(y)) = (self.cards.get_by_alias(a), self.cards.get_by_alias(b)) else {
            return false;
        };
        (x.dbf_id != 0 && x.dbf_id == y.dbf_id)
            || (!x.name.is_empty() && x.name == y.name && x.card_type == y.card_type)
    }

    /// Progress of a countdown-style player effect (`card-support-questions.md` Q17; HDT
    /// `AvianaElunesChosenTurnCounter` / `TyrandeSpellsPlayedCounter`). With more than one live copy
    /// of the enchantment on that side HDT stops counting too, so none is given. A live enchantment
    /// without the tag reads 0: definitions do not print zero values.
    ///
    /// A rule without a total shows the script value as it is (HDT 2698623
    /// `Counters/WheelOfDeathTurnsCounter.cs` prints the bare number); with a total the row reads
    /// 「x/y」 (`Counters/AnachronosTurnCounter.cs` prints `n / 2`).
    fn effect_progress(
        &self,
        entity_id: i64,
        controller: i64,
        card_id: &str,
        rule: crate::rules::deck_affect::EffectProgressRule,
    ) -> Option<(hm_contract::presentation::UiText, bool)> {
        use crate::rules::deck_affect::ScriptDataTag;
        use hm_contract::presentation::UiText;
        if rule.total.is_some_and(|total| total <= 0) {
            return None;
        }
        let live = self
            .cs
            .effects
            .values()
            .filter(|other| other.controller == controller && other.card_id == card_id)
            .count();
        if live != 1 {
            return None;
        }
        // 最近一次观测作废：进度不知道，不写「0/3」这种确定口气的错值
        let slot: u8 = match rule.tag {
            ScriptDataTag::Num1 => 1,
            ScriptDataTag::Num2 => 2,
        };
        if self.cs.script_data_invalid.contains(&(entity_id, slot)) {
            return None;
        }
        let values = match rule.tag {
            ScriptDataTag::Num1 => &self.cs.script_data_num1,
            ScriptDataTag::Num2 => &self.cs.script_data_num2,
        };
        let value = values.get(&entity_id).copied().unwrap_or(0);
        let rem_danger = rule.danger_rem_le.is_some_and(|lim| {
            rule.total.is_some_and(|total| {
                let rem = if rule.countdown { value } else { total - value };
                value > 0 && rem <= lim
            })
        });
        let danger = rule.danger_le.is_some_and(|lim| value > 0 && value <= lim) || rem_danger;
        let Some(total) = rule.total else {
            return Some((UiText::raw(value.to_string()), danger));
        };
        let done = if rule.countdown { total - value } else { value }.clamp(0, total);
        Some((
            UiText::with_vars(
                "overlay.questProgress",
                [
                    ("x", UiText::raw(done.to_string())),
                    ("y", UiText::raw(total.to_string())),
                ],
            ),
            danger,
        ))
    }

    /// Live enchantments are the charge ledger, including duplicate copies.
    /// A cast alone does not prove consumption; removal from PLAY does.
    /// One charge of unknown school leaves the per-school split unknown, so no
    /// school is listed: the rest alone would read as every remaining charge.
    fn spell_school_charges(
        &self,
        controller: i64,
        card_id: &str,
    ) -> Option<Vec<hm_contract::presentation::UiText>> {
        use hm_contract::presentation::UiText;
        Some(
            self.school_charge_counts(controller, card_id)?
                .map(|(school, n)| {
                    UiText::with_vars(
                        "overlay.schoolCharges",
                        [
                            ("school", UiText::key(format!("school.{school}"))),
                            ("n", UiText::raw(n.to_string())),
                        ],
                    )
                })
                .collect(),
        )
    }

    fn remaining_spell_schools(&self, controller: i64, card_id: &str) -> Option<Vec<&'static str>> {
        (controller > 0).then_some(())?;
        Some(
            self.school_charge_counts(controller, card_id)?
                .map(|(school, _)| school)
                .collect(),
        )
    }

    fn school_charge_counts(
        &self,
        controller: i64,
        card_id: &str,
    ) -> Option<impl Iterator<Item = (&'static str, i64)>> {
        use crate::rules::deck_affect::PlayerEffectMode;
        use hm_contract::types::EffectKind;
        // HearthDb SpellSchool 1..7; missing/unrecognized tags remain unknown.
        const SCHOOLS: [&str; 7] = ["ARCANE", "FIRE", "FROST", "NATURE", "HOLY", "SHADOW", "FEL"];
        let mut counts = [0_i64; SCHOOLS.len()];
        for effect in self.cs.effects.values().filter(|effect| {
            effect.controller == controller
                && effect.kind == EffectKind::Conditional
                && self
                    .rules
                    .player_effect_of(&effect.card_id)
                    .is_some_and(|rule| {
                        rule.card_id == card_id && rule.mode == PlayerEffectMode::SpellSchools
                    })
        }) {
            let school = self
                .cs
                .script_data_num1
                .get(&effect.entity_id)
                .and_then(|n| usize::try_from(*n).ok())
                .filter(|n| (1..=7).contains(n))?;
            // `remaining_spell_schools` 按 7 槽数组天然去重（对齐 Firestone 19.5.14 therazane-spell-schools.ts），
            // `spell_school_charges` 同时保留多重附魔的准确充能计数。
            counts[school - 1] += 1;
        }
        Some(SCHOOLS.into_iter().zip(counts).filter(|&(_, n)| n > 0))
    }

    fn colossus_thaw_note(&self, entity_id: i64) -> Option<hm_contract::presentation::UiText> {
        use hm_contract::presentation::UiText;

        let state = self.cs.board.get(&entity_id)?;
        let mana = state
            .colossus_thaw_mana
            .filter(|_| state.flags.frozen && !state.flags.silenced)?;
        Some(UiText::with_vars(
            "overlay.colossusFrozenSpellMana",
            [("n", UiText::raw(mana.to_string()))],
        ))
    }

    /// 组装场面视图。
    #[must_use]
    pub fn board_vm(&self) -> Option<BoardVM> {
        views::board_vm_from(
            self.bg.bg_mode,
            &self.cs.minions_in_play,
            self.cs.my_player_id,
            &*self.cards,
            |eid| {
                views::board_combat_snap(&self.cs, eid, &|id| {
                    self.rules
                        .counter_table_contains(rules_api::CounterTable::OldGodIds, id)
                })
            },
            |eid| self.cs.current_keywords(eid),
            |eid, vm| {
                if let Some(name) = self.assembled_name(eid, &vm.card_id, &vm.name) {
                    vm.name = name;
                }
                vm.assemble = self.assembled_text(eid, &vm.card_id);
                if vm.card_id == crate::card_id::COLOSSUS_OF_THE_COLD {
                    let frozen_label = vm.keywords.as_mut().and_then(|labels| {
                        labels
                            .iter_mut()
                            .find(|label| label.key.as_deref() == Some("overlay.boardFrozen"))
                    });
                    if let Some((label, updated)) = frozen_label.zip(self.colossus_thaw_note(eid)) {
                        *label = updated;
                    }
                }
            },
        )
    }

    /// 战棋视图；未注入 [`crate::tracker::bg_api::BgOps`] 时为 `None`，见 [`bg_api::NoBg`]。
    pub fn bg_vm(&mut self) -> Option<BgVM> {
        self.with_bg_ctx(|ops, ctx| ops.bg_vm(ctx))
    }

    /// 内存侧车读到的本局可用种族。
    ///
    /// 真实日志里 `BACON_SUBSET_*` 挂在随从上、GameEntity 上没有，本局种族只有内存给得出
    /// （HDT 同口径）。写进战棋会话，随从池按它过滤（缓存键含种族，自动失效）；非白名单名字丢弃，
    /// 空列表不覆盖。
    pub fn note_bg_memory_races(&mut self, races: &[String]) {
        if !self.bg.bg_mode {
            return;
        }
        let set = crate::bg::tribes::bg_tribe_set(races);
        if !set.is_empty() && set != self.bg.bg_available_races {
            self.bg.bg_available_races = set;
        }
    }

    /// 战棋池视图；未注入 [`crate::tracker::bg_api::BgOps`] 时为 `None`。
    pub fn bg_pool_vm(&mut self) -> Option<BgPoolVM> {
        self.with_bg_ctx(|ops, ctx| ops.bg_pool_vm(ctx))
    }

    /// 上一次 [`Tracker::bg_pool_vm`] 那份池 VM 的身份（见 `BgOps::bg_pool_identity`）。
    #[must_use]
    pub fn bg_pool_identity(&self) -> Option<u64> {
        self.bg_ops.bg_pool_identity()
    }
}

/// 对局清场原因：日志会话变化或对局结束。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClearReason {
    /// 只换会话，重连快照保留待消费。
    Session,
    /// 对局已确认结束，一并作废重连快照。
    GameEnded,
}

/// 回合计数归档的一侧：我方或对手。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Me,
    Opp,
}

/// `path.basename(path.normalize(key)).toLowerCase()`。
fn stable_session_key(log_session_key: &str) -> Option<String> {
    if log_session_key.is_empty() {
        return None;
    }
    let trimmed = log_session_key.trim_end_matches(['/', '\\']);
    let base = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    Some(base.to_lowercase())
}

/// 将秒数按最近整数取整；恰为半数时远离零，使用 Rust 的 f64::round。
fn round_half_away_from_zero(v: f64) -> i64 {
    v.round() as i64
}

#[cfg(test)]
mod tests {
    use super::{stable_session_key, Tracker};
    use crate::cards_db::CardData;
    use crate::events::PowerEvent;
    use crate::log::power::PowerLogParser;
    use crate::test_support::scenario::{self, card, effect_parser, empty, header, power, ready};
    use hm_contract::types::EffectKind;

    #[test]
    fn first_turn_clock_excludes_mulligan_for_either_starting_player() {
        for first_player in [1, 2] {
            let mut tracker = empty(Vec::new());
            tracker.set_now(Box::new(|| 1_000));
            let mut parser = PowerLogParser::new();
            tracker.feed_power_events(&header(&mut parser), false, true);
            tracker.on_power(&PowerEvent::LocalPlayer {
                player_id: 1,
                name: Some("Alice#111".into()),
            });
            // The real 00:42 practice log reports CURRENT_PLAYER and TURN=1
            // before entering the mulligan step.
            let start = format!(
                "@{} CURRENT_PLAYER=1\n@1 TURN=1\n@1 STEP=BEGIN_MULLIGAN",
                first_player + 1
            );
            power(&mut parser, &mut tracker, &start, 1);
            let opening = tracker.game_vm();
            assert_eq!(opening.during_mulligan, Some(true));
            assert_eq!(opening.turn_started_at, None);
            assert!(opening.match_started_at.is_some());

            tracker.set_now(Box::new(|| 142_000));
            power(
                &mut parser,
                &mut tracker,
                "@1 STEP=MAIN_READY\n@1 STEP=MAIN_START_TRIGGERS\n@1 STEP=MAIN_ACTION",
                1,
            );
            let first_turn = tracker.game_vm();
            assert_eq!(first_turn.during_mulligan, Some(false));
            assert_eq!(first_turn.match_started_at, opening.match_started_at);
            assert_eq!(first_turn.turn_started_at, Some(142_000));
            assert_eq!(first_turn.my_turn, first_player == 1);

            tracker.set_now(Box::new(|| 146_000));
            tracker.on_power(&PowerEvent::Mulligan { active: false });
            assert_eq!(tracker.game_vm().turn_started_at, Some(142_000));
            tracker.on_power(&PowerEvent::Turn {
                turn: 2,
                current_player_id: 3 - first_player,
            });
            let next_turn = tracker.game_vm();
            assert_eq!(next_turn.turn_started_at, Some(146_000));
            assert_eq!(
                next_turn.my_think_sec,
                if first_player == 1 { 4.0 } else { 0.0 }
            );
            assert_eq!(
                next_turn.opp_think_sec,
                if first_player == 2 { 4.0 } else { 0.0 }
            );
        }
    }

    fn effect_rules() -> crate::rules::RuleSet {
        fn temporary(card_id: &str) -> serde_json::Value {
            serde_json::json!({ "cardId": card_id, "unique": false, "mode": "temporary" })
        }
        let mut enemy = temporary("TTN_851");
        enemy["target"] = "enemy".into();
        let mut texts = indexmap::IndexMap::new();
        texts.insert(
            "deckAffect.json".to_owned(),
            serde_json::json!({
                "schema": crate::rules::deck_affect::SCHEMA,
                "playerEffects": {
                    "ETC_335e": temporary("ETC_335"),
                    "WW_341e": temporary("WW_341"),
                    "TTN_854e": temporary("TTN_854"),
                    "TTN_851e": enemy,
                    "TTN_908e": temporary("TTN_908"),
                }
            })
            .to_string(),
        );
        crate::rules::RuleSet::from_texts(&texts)
    }

    fn effect_cards() -> Vec<CardData> {
        let objective = |id: &str, dbf: i64, name: &str| CardData {
            name: name.into(),
            mechanics: Some(vec!["OBJECTIVE".into()]),
            ..card(id, dbf, "SPELL")
        };
        let charge = |id: &str, dbf: i64, name: &str| CardData {
            name: name.into(),
            collectible: false,
            ..card(id, dbf, "ENCHANTMENT")
        };
        vec![
            objective("ETC_335", 1, "Ballad"),
            charge("ETC_335e", 2, "Ballad"),
            objective("WW_341", 3, "Saloon"),
            charge("WW_341e", 4, "Saloon"),
            objective("TTN_854", 5, "Contract"),
            charge("TTN_854e", 6, "Contract"),
            objective("TTN_851", 7, "Curse"),
            charge("TTN_851e", 8, "Curse"),
            objective("TTN_908", 96917, "Crusader Aura"),
            charge("TTN_908e", 96918, "Crusader Aura"),
            objective("LEG_TTN_908", 130586, "Crusader Aura"),
        ]
    }

    type Rows = Vec<(EffectKind, String)>;

    /// (owner's side, other side).
    fn effect_rows(t: &Tracker, owner: i64) -> (Rows, Rows) {
        let vm = t.effects_vm().unwrap_or_default();
        let rows = |list: Vec<hm_contract::types::EffectVM>| -> Rows {
            list.into_iter().map(|e| (e.kind, e.card_id)).collect()
        };
        if owner == 1 {
            (rows(vm.mine), rows(vm.opp))
        } else {
            (rows(vm.opp), rows(vm.mine))
        }
    }

    /// An objective and its per-turn charge live and end independently; while both are
    /// live the owner's charge row folds into the objective, Legacy reprints included.
    #[test]
    fn temporary_charge_folds_into_the_same_objective_card() {
        for (objective, charge, shown) in [
            ("ETC_335", "ETC_335e", "ETC_335"),
            ("WW_341", "WW_341e", "WW_341"),
            ("TTN_854", "TTN_854e", "TTN_854"),
            ("TTN_851", "TTN_851e", "TTN_851"),
            ("TTN_908", "TTN_908e", "TTN_908"),
            ("LEG_TTN_908", "TTN_908e", "TTN_908"),
        ] {
            let enemy = charge == "TTN_851e";
            for owner in [1, 2] {
                let mut t = ready(empty(effect_cards()).with_rules(Box::new(effect_rules())));
                let mut p = effect_parser();
                let expect = |t: &Tracker, objective_live: bool, charge_live: bool, step: &str| {
                    let mut own: Rows = Vec::new();
                    let mut other: Rows = Vec::new();
                    if charge_live && enemy {
                        other.push((EffectKind::Temporary, shown.to_owned()));
                    } else if charge_live && !objective_live {
                        own.push((EffectKind::Temporary, shown.to_owned()));
                    }
                    if objective_live {
                        own.push((EffectKind::Objective, objective.to_owned()));
                    }
                    assert_eq!(
                        effect_rows(t, owner),
                        (own, other),
                        "{objective} + {charge}, owner {owner}: {step}"
                    );
                };
                let enter =
                    |id: i64| format!("+{id} {objective}\n:p={owner}\n:t=S\n:z=SECRET\n@1 TURN=3");
                power(
                    &mut p,
                    &mut t,
                    &format!("+101 {charge}\n:p={owner}\n:t=ENCHANTMENT\n:z=PLAY\n@1 TURN=3"),
                    1,
                );
                expect(&t, false, true, "charge only");
                power(&mut p, &mut t, &enter(100), 1);
                expect(&t, true, true, "both live");
                power(&mut p, &mut t, "@100 z=GRAVEYARD", 1);
                expect(&t, false, true, "objective ended");
                power(&mut p, &mut t, &enter(102), 1);
                expect(&t, true, true, "objective again");
                power(&mut p, &mut t, "@101 z=GRAVEYARD", 1);
                expect(&t, true, false, "charge ended");
            }
        }
    }

    #[test]
    fn one_charge_of_unknown_school_hides_the_whole_split() {
        let rules = || {
            crate::rules::RuleSet::load(
                &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"),
            )
        };
        let cards = vec![
            card("BE_337", 1, "SPELL"),
            CardData {
                collectible: false,
                ..card("BE_337e2", 2, "ENCHANTMENT")
            },
        ];
        let charges = |t: &Tracker| {
            t.effects_vm()
                .and_then(|vm| vm.mine.into_iter().find(|e| e.card_id == "BE_337"))
                .map(|e| e.keywords.map(|k| k.len()))
        };
        for chunk in [1, usize::MAX] {
            let mut t = ready(empty(cards.clone()).with_rules(Box::new(rules())));
            let mut p = effect_parser();
            let known = "+100 BE_337e2\n:t=ENCHANTMENT\n:p=1\n:TAG_SCRIPT_DATA_NUM_1=2\n:z=PLAY\n\
                +101 BE_337e2\n:t=ENCHANTMENT\n:p=1\n:TAG_SCRIPT_DATA_NUM_1=3\n:z=PLAY\n@1 TURN=3";
            power(&mut p, &mut t, known, chunk);
            assert_eq!(charges(&t), Some(Some(2)), "chunk {chunk}");
            let unknown = "+102 BE_337e2\n:t=ENCHANTMENT\n:p=1\n:z=PLAY\n@1 TURN=3";
            power(&mut p, &mut t, unknown, chunk);
            assert_eq!(charges(&t), Some(None), "chunk {chunk}");
            power(&mut p, &mut t, "@102 TAG_SCRIPT_DATA_NUM_1=5", chunk);
            assert_eq!(charges(&t), Some(Some(3)), "chunk {chunk}");
        }
    }

    #[test]
    fn quest_progress_waits_for_its_goal() {
        let quest = CardData {
            mechanics: Some(vec!["QUEST".into()]),
            ..card("Q1", 9, "SPELL")
        };
        let progress = |t: &Tracker| {
            t.effects_vm()
                .and_then(|vm| vm.mine.into_iter().find(|e| e.card_id == "Q1"))
                .map(|e| (e.progress, e.total))
        };
        for chunk in [1, usize::MAX] {
            let mut t = ready(empty(vec![quest.clone()]));
            let mut p = effect_parser();
            power(
                &mut p,
                &mut t,
                "+100 Q1\n:p=1\n:t=S\n:z=SECRET\n:QUEST_PROGRESS=2\n@1 TURN=3",
                chunk,
            );
            assert_eq!(progress(&t), Some((None, None)), "chunk {chunk}");
            power(&mut p, &mut t, "@100 QUEST_PROGRESS_TOTAL=6", chunk);
            assert_eq!(progress(&t), Some((Some(2), Some(6))), "chunk {chunk}");
        }
    }

    #[test]
    fn temporary_charge_stays_beside_a_different_objective() {
        let mut t = ready(empty(effect_cards()).with_rules(Box::new(effect_rules())));
        let mut p = effect_parser();
        power(
            &mut p,
            &mut t,
            "+101 TTN_908e\n:p=1\n:t=ENCHANTMENT\n:z=PLAY\n@1 TURN=3",
            1,
        );
        power(
            &mut p,
            &mut t,
            "+100 ETC_335\n:p=1\n:t=S\n:z=SECRET\n@1 TURN=3",
            1,
        );
        assert_eq!(
            effect_rows(&t, 1).0,
            [
                (EffectKind::Temporary, "TTN_908".to_owned()),
                (EffectKind::Objective, "ETC_335".to_owned()),
            ]
        );
    }

    #[test]
    fn session_key_is_the_lowercased_basename() {
        assert_eq!(stable_session_key(""), None);
        assert_eq!(
            stable_session_key(r"C:\Logs\Hearthstone_2026_09_22\"),
            Some("hearthstone_2026_09_22".into())
        );
        assert_eq!(
            stable_session_key("/var/logs/SESSION-01"),
            Some("session-01".into())
        );
    }

    fn rigged_faire_tracker() -> Tracker {
        let rules = crate::rules::RuleSet::load(
            &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"),
        );
        let mut t = empty(vec![card("M2", 12, "MINION"), card("HERO_01", 900, "HERO")])
            .with_rules(Box::new(rules));
        t.now = Box::new(|| 36000000);
        t
    }

    fn feed(t: &mut Tracker, evs: Vec<serde_json::Value>) {
        let evs: Vec<PowerEvent> = evs
            .into_iter()
            .map(|v| serde_json::from_value(v).expect("event"))
            .collect();
        t.feed_power_events(&evs, false, true);
    }

    fn feed_parsed(t: &mut Tracker, evs: &[PowerEvent]) {
        t.feed_power_events(evs, false, true);
    }

    fn turn(turn: i64, current: i64) -> serde_json::Value {
        serde_json::json!({ "type": "turn", "turn": turn, "currentPlayerId": current })
    }

    /// 场景行版重连快照头（与 `reconnect_replay` 同口径）。
    const RECONNECT_SCENARIO: &str = "CREATE_GAME
GameEntity EntityID=1
:STEP=MAIN_ACTION
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
:t=PLAYER
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
:t=PLAYER
";

    /// 对手奥秘 50 与对手随从 60：`snapshot` 时按重连快照重放（`CREATED→<区>`）。
    fn opp_secret_and_minion(snapshot: bool) -> Vec<PowerEvent> {
        let entities = "+60 M2\n:p=2\n:t=M\n:z=PLAY\n+50\n:p=2\n:t=S\n:z=SECRET\n";
        if snapshot {
            let mut p = PowerLogParser::new();
            scenario::lines(
                &mut p,
                &format!("{RECONNECT_SCENARIO}{entities}@1 STEP=MAIN_ACTION"),
            )
            .into_iter()
            .filter(|e| {
                matches!(
                    e,
                    PowerEvent::Zone {
                        synthesized_snapshot: true,
                        ..
                    }
                )
            })
            .collect()
        } else {
            let mut p = PowerLogParser::new();
            let _ = header(&mut p);
            scenario::lines(&mut p, &format!("{entities}@1 STEP=MAIN_ACTION"))
        }
    }

    fn rigged_faire_excluded(t: &Tracker) -> bool {
        t.cs.active_secrets
            .get(&50)
            .is_some_and(|s| s.contains("DMF_107"))
    }

    fn start(t: &mut Tracker, synthesized: bool) {
        feed(
            t,
            vec![
                serde_json::json!({ "type": "gameStart", "synthesized": synthesized.then_some(true) }),
                serde_json::json!({ "type": "localPlayer", "playerId": 1, "name": "Me#1" }),
                serde_json::json!({ "type": "hero", "playerId": 2, "heroCardId": "HERO_01" }),
                turn(3, 1),
            ],
        );
        feed_parsed(t, &opp_secret_and_minion(synthesized));
    }

    /// 我方回合中途客户端内重连：断线那段对手英雄可能受过伤，非公平游戏这一回合不判；
    /// 下一个我方回合照常从“没受伤”记起。
    #[test]
    fn rigged_faire_is_not_judged_on_the_turn_of_an_in_client_reconnect() {
        let mut t = rigged_faire_tracker();
        start(&mut t, false);
        assert_eq!(t.cs.opp_hero_damaged_on_my_turn, Some(false));
        feed(
            &mut t,
            vec![
                serde_json::json!({ "type": "gameStart", "reconnect": true }),
                turn(3, 0),
                turn(3, 1),
            ],
        );
        feed_parsed(&mut t, &opp_secret_and_minion(true));
        assert_eq!(t.cs.opp_hero_damaged_on_my_turn, None);
        feed(&mut t, vec![turn(4, 2)]);
        assert!(
            !rigged_faire_excluded(&t),
            "{:?}",
            t.cs.active_secrets.get(&50)
        );

        feed(&mut t, vec![turn(5, 1)]);
        assert_eq!(t.cs.opp_hero_damaged_on_my_turn, Some(false));
        feed(&mut t, vec![turn(6, 2)]);
        assert!(
            rigged_faire_excluded(&t),
            "{:?}",
            t.cs.active_secrets.get(&50)
        );
    }

    /// 从我方回合中途接入（合成开局 + 快照）：同上。
    #[test]
    fn rigged_faire_is_not_judged_on_the_turn_joined_mid_game() {
        let mut t = rigged_faire_tracker();
        start(&mut t, true);
        assert!(t.cs.game.my_turn);
        assert_eq!(t.cs.opp_hero_damaged_on_my_turn, None);
        feed(&mut t, vec![turn(4, 2)]);
        assert!(
            !rigged_faire_excluded(&t),
            "{:?}",
            t.cs.active_secrets.get(&50)
        );

        feed(&mut t, vec![turn(5, 1)]);
        assert_eq!(t.cs.opp_hero_damaged_on_my_turn, Some(false));
        feed(&mut t, vec![turn(6, 2)]);
        assert!(
            rigged_faire_excluded(&t),
            "{:?}",
            t.cs.active_secrets.get(&50)
        );
    }
}
