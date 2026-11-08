//! # `hm-core::tracker` —— 构筑对局状态机、会话、VM 组装与编排
//!
//! `archive/electron-ts:src/main/gameSession.ts` + `archive/electron-ts:src/main/tracker*.ts`（约 6.4k 行，不含 `trackerBg`）的
//! 逐函数翻译。TS 侧把状态全留在 `Tracker` 上、行为切成八个 `*Ops` 子类，每个子类持一个
//! `host` 反向引用；Rust 没有这种双向别名，改为**状态与行为都挂 [`crate::tracker::Tracker`]**，
//! 行为按同一套文件边界拆成多个 `impl Tracker` 块。子类的私有 getter（`get cs()` 等）
//! 因此消失，调用点一律 `self.cs` / `self.cards`。
//!
//! ## TS → Rust 对应表
//!
//! | TS 文件 | Rust 模块 | 说明 |
//! | --- | --- | --- |
//! | `gameSession.ts` | [`crate::tracker::session`] | `ConstructedSession` / `BgSession` / `BoardEntityState`；工厂 → `Default` |
//! | `trackerModel.ts` | [`crate::tracker::model`] | `DeckIndex` / `DeckEntry` / `GraveEntry` / `EffectEntry` + 纯函数 |
//! | `tracker.ts` | 本文件 | 编排、场景、重连快照、事件分派、`gameVM` / `discoverVM` / `effectsVM` / `boardVM` |
//! | `trackerCs.ts` | [`crate::tracker::constructed`] | ZONE_PIPELINE 七步、`onReveal`、换控、挂账、Fizzle、Azalina、奥秘触发 |
//! | `trackerDeck.ts` | [`crate::tracker::deck`] | 卡组绑定 / 备牌区 / 品质 / `deckVM` |
//! | `trackerOpp.ts` | [`crate::tracker::opp`] | 对手卡组导入 / `oppVM` |
//! | `trackerMatch.ts` | [`crate::tracker::match_`] | 日志时间锚 + `MatchRecord` 组装（`match` 是关键字，故带尾下划线） |
//! | `trackerReconnect.ts` | [`crate::tracker::reconnect`] | 一份快照 + 三张白名单 |
//! | `trackerViews.ts` | [`crate::tracker::views`] | `graveVM` / `boardVM` / 机制池徽章的纯拼装 |
//! | `trackerCounters.ts` | [`crate::tracker::counters`] | `countersVM` + 协同判定与记忆化 |
//! | `trackerSecrets.ts` | [`crate::tracker::secrets`] | 手动排除 + `secretVM` |
//! | `trackerPools.ts` | [`crate::tracker::pools`] | `graveVM` 入口 + `dynamicRelated` |
//! | `trackerRelated.ts` | [`crate::tracker::related`] | `dynamicRelated` 的纯函数 |
//! | （无 TS 对应） | `condition_hints` | 手牌条件提示：本局 / 本回合 / 上回合 / 牌库张数 / 起始随从总消耗的条件区块与 `condition_met_reason` |
//! | `hs/secrets` / `hs/oracles` / `hs/poolRules` / `hs/specialCounters` … | [`crate::tracker::rules_api`] | trait；实现是 `crate::tracker::rules_impl`（`impl RulesProvider for RuleSet`） |
//! | `trackerBg.ts` | [`crate::tracker::bg_api`] | trait；实现是 `crate::tracker::bg_impl`（`impl BgOps for bg::BgOps`） |
//! | `hs/decksLog.ts` 被 tracker 用到的那一面 | [`crate::tracker::decks_impl`] | `impl DecksSource for DecksLogParser` |
//! | `deckstring.ts` 被 tracker 用到的那一面 | （无接缝） | hm-core 自己就是编解码所有者：[`crate::tracker::deck`] / [`crate::tracker::opp`] 直接调 [`crate::deckstring`] |
//!
//! ## [`crate::tracker::rules_api::RulesProvider`] 方法表（逐 TS 调用点的完整对照见该模块文档）
//!
//! | 方法 | TS 导出 |
//! | --- | --- |
//! | `oracle_base_id` / `oracle_of` / `held_oracle_cap` | `hs/oracles.ts` 的同名三件 |
//! | `secrets_eliminated_by` | `hs/secrets.ts:315 secretsEliminatedBy` |
//! | `normalize_secret_id` | `hs/secrets.ts:293 normalizeSecretId` |
//! | `secret_ids_from_related_cards` | `hs/secrets.ts:329 secretIdsFromRelatedCards` |
//! | `secret_source_eliminations` | `hs/secrets.ts:352 secretSourceEliminations` |
//! | `secret_trigger_info` | `hs/secrets.ts:278 secretTriggerInfo` |
//! | `player_counter_tag` | `hs/specialCounters.ts:328 PLAYER_COUNTER_TAGS` |
//! | `counter_table_contains` | 各张 `counterTable(...)`（枚举见 `rules_api::CounterTable`） |
//! | `libram_reduction_on_play` / `_on_death` | `LIBRAM_REDUCTION_ON_PLAY` / `_ON_DEATH` |
//! | `pool_kind_of` | `hs/poolRules.ts:58 poolKindOf` |
//! | 默认实现 `ids_touch_counter` / `count_played_against` / `count_died_against` / `libram_reduction_total` | `hs/specialCounters.ts` 的同名四件 |
//!
//! | `draw_pool_of` / `gen_pool_of` / `deck_affect_of`（都带默认实现） | `drawPoolOf` / `genPoolOf` / `deckAffectOf` |
//!
//! 判定用的纯函数（`cardMatchesDrawPool` / `cardMatchesGenPool(Shape)` /
//! `genPoolNeedsKlass` / `cardMatchesDeckAffect`）不查表，因此**不进 trait**：
//! [`crate::tracker::related`] 与 [`crate::tracker::pools`] 直接调
//! `crate::rules::{pools, gen_pool, deck_affect}`
//! 的同名自由函数。
//!
//! ## [`crate::tracker::bg_api::BgOps`] 方法表（逐 TS 调用点见该模块文档）
//!
//! | 分组 | 方法 |
//! | --- | --- |
//! | 事件入口 | `track_bg_zone` / `track_bg_env_zone` / `apply_bg_tag` / `note_bg_dark_gift` |
//! | 战棋专属事件 | `on_bg_turn` / `on_bg_attack` / `on_bg_reveal` / `on_bg_player_tag` / `on_bg_discover` / `on_bg_discover_end` |
//! | 阵容快照 | `attach_bg_board_live` / `snapshot_my_combat_board` / `complete_frozen_duo_team_boards` |
//! | 卡面构造 | `make_bg_board_card` |
//! | 派生状态 | `refresh_bg_triples_near` / `refresh_bg_pool_holding` / `note_bg_hp_curve` / `is_bg_teammate` |
//! | 视图 | `bg_vm` / `bg_pool_vm` / `bg_pool_identity` |
//! | 生命周期 | `reset`（TS 靠 `cache.session === this.bg` 的对象同一性作废缓存，Rust 改显式通知） |
//!
//! 战棋会话 [`crate::tracker::session::BgSession`]
//! **留在 [`crate::tracker::Tracker`] 上**：`trackerCs.ts` 自己也直接写
//! `bg.bgBoardBuf` / `bg.bgMyPlayMinions` / `bg.bgBoardFrozen`，与 `bgOps.*` 调用交织，
//! 实现方不能独占它。每次调用经 [`crate::tracker::bg_api::BgCtx`]（可写）/
//! [`crate::tracker::bg_api::BgReadCtx`]（只读）借出。
//! 战棋会话与它的值类型只在 [`crate::bg::session`] 定义一份（此前两包各翻译了一遍、类型互不兼容）：
//! [`crate::tracker::session`] 再导出
//! `BgSession` 及其内联值类型，`trackerModel.ts` 的战棋结构不经本包再导出。
//! 实现方经 `BgOps::with_session` 借入，自己不再持有会话。
//!
//! ## 已知语义差异（本波）
//!
//! 1. **定时器不在 hm-core**。TS 的 `postGameTimer`（结算后 10 s 清场）、`detachTimer`
//!    （解绑宽限）、`matchRetryTimer`（战绩重试退避）、`bgSimDebounce` 都是 `setTimeout`。
//!    hm-core 无运行时：状态与口径照搬，但「到点触发」改为 hm-app 调
//!    [`crate::tracker::Tracker::fire_post_game_clear`] /
//!    [`crate::tracker::Tracker::detach_session`]。金标是同步重放，
//!    这些定时器在录制期本就没触发过，VM 不受影响。
//! 2. **战绩重试队列与 spill 不在 hm-core**（`pendingMatches.ts` 是 IO 层）。
//!    [`crate::tracker::Tracker`] 只负责组装 `MatchRecord` 并投给
//!    `on_match`；限次 / 限长 / 落盘归 hm-app。
//! 3. **`refreshLogAnchor` 的 `fs.statSync`
//!    改为注入**（[`crate::tracker::Tracker::with_log_anchor`]），
//!    默认返回 0（= TS 里 stat 失败的分支）。
//! 4. **`dayStartMs`
//!    的本地时区改为注入**（[`crate::tracker::Tracker::with_local_offset`]），默认 UTC。
//!    金标导出钉了 `TZ=UTC`，与默认一致；hm-app 须注入真实本地时区。
//! 5. **`console.warn` → 无**：hm-core 不依赖 `tracing`；告警点用 `debug_*` 访问器暴露状态
//!    （`local_heuristic_conflict` / `pending_overflowed` 本就进 VM）。
//! 6. **`clearAfterGame` 的 `this.power.reset()` 走回调**：解析器的实体表
//!    归宿主（hm-app 的 watcher 线程）所有，[`crate::tracker::Tracker`] 只在一局收尾时通知它清空。
//!    用 [`crate::tracker::Tracker::with_power_reset`]
//!    注入，默认空操作。**宿主必须接**：不接的话跨局的
//!    实体 id 复用会把上一局的卡面带进新局。顺序与 TS 一致：`resetAfterGame()` →
//!    `power.reset()` → 按 reason 丢重连快照。
//! 7. **`session_vm` 的输入由调用方给**：TS 的 `sessionRecapFrom(matches.list(), now)`
//!    读的是战绩存档（`hm-data::matches`），不是对局状态；Rust 侧
//!    [`crate::tracker::Tracker::session_vm`] 收一组
//!    [`crate::tracker::match_::SessionRow`]，时钟与时区仍走注入点。
//! 8. **战绩重试队列 / spill 不在这里**（见上 2）：`Tracker::on_match` 投出去即结束。
//!
//! ## 金标：全集严格比对（无掩码）
//!
//! 早期的规则表与战棋是空实现（`NoRules` / `NoBg`），依赖它们的 VM 字段当时从
//! `crates/hm-golden/tests/tracker_vm.rs` 的严格比对中剔除。接缝接上之后**掩码与免检桶全部撤除**，
//! 每份金标的 VM 键都逐字段严格比对：
//!
//! | 原掩码 / 免检桶 | 解掩方式 |
//! | --- | --- |
//! | `bg` / `bgPool` 整键、战棋局的 `opp` 与 `counters.opp*` | `crate::tracker::bg_impl` |
//! | `secrets.candidates` | `crate::tracker::rules_impl` |
//! | `counters` 的 `*Synergy` 与规则表 / 玩家标签计数 | 同上（外加一处 `false` 不得写成缺省的修复） |
//! | 分块归属未知的金标 | 按 `meta.chunks[].lines` 切 `input.log`，逐批「行 → `PowerLogParser` → Tracker」 |
//! | 输入未完整导出的金标 | 导出器补 `meta.inputs`，重放器按它喂 Decks.log（Arena.log 不进 Tracker） |
//!
//! `BgVM` 已没有 `sim*` 字段（战斗模拟不移植，`rust/00` §0 第 1 条），比对也不再为它特判。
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
//! 缓存，先调哪条哪条的结果就被缓存），以及定时器（见上「已知语义差异」第 1 条）。

mod assemble;
mod assemble_related;
pub mod bg_api;
mod bg_impl;
mod block_source;
pub mod card_details;
mod condition_hints;
pub mod constructed;
pub mod counters;
pub mod deck;
mod deck_reverse;
pub mod decks_impl;
mod highlights;
pub mod live_assemble;
pub mod match_;
pub mod model;
/// 调度记录的取数状态机与调度建议（WP-4B，F1-02）。
pub mod mulligan;
mod once_per_game;
pub mod opp;
mod origin;
pub mod pools;
pub mod reconnect;
pub mod related;
mod relative_pools;
mod rewind;
pub mod rules_api;
mod rules_impl;
pub mod secrets;
pub mod session;
pub mod views;

use indexmap::{IndexMap, IndexSet};

use crate::card_id::{card_id_lookup_keys, is_the_coin};
use crate::cards_db::CardsDb;
use crate::collate::compare_card_name;
use crate::events::PowerEvent;
// 回合口径独立于 Tracker；保留既有公开路径。
pub use crate::game_turn::{game_round, hand_age_rounds};
use crate::log::time::LogDayCursor;
use crate::types::{
    AppSettings, BgPoolVM, BgVM, BoardVM, CoinPlay, DeckSource, DiscoverCardVM, DiscoverVM,
    EffectVM, EffectsVM, GameVM, MatchRecord,
};

use bg_api::{BgCtx, BgOps, BgReadCtx, NoBg};

use model::{
    effect_kind_order, empty_game, is_battlegrounds_type, is_unrecorded_game_type, push_effect_vm,
    unsupported_game_mode, DeckIndex, MAX_PENDING,
};
use reconnect::{reconnect_snapshot_usable, ReconnectSnapshot, RECONNECT_SNAPSHOT_TTL_MS};
use rules_api::{NoRules, RulesProvider};
use session::{BgSession, ConstructedSession};

/// L-23 弱启发：每积累多少个缓冲事件试一次。
const LOCAL_GUESS_EVERY: usize = 64;
/// L-23 弱启发：至少几张带身份的手牌才敢下结论。
const LOCAL_GUESS_MIN_HAND: i64 = 2;
/// 对局结束后自动清空残留的延迟（由宿主计时）。
pub const POST_GAME_CLEAR_MS: i64 = 10_000;
/// 日志根目录瞬时不可读时的解绑宽限（由宿主计时）。
pub const DETACH_GRACE_MS: i64 = 3_000;

/// 排队 / 编辑得到的卡组候选（TS `DecksLogParser` 的 `bindableQueued` / `lastEdited`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DeckCandidate {
    pub code: String,
    pub name: String,
    pub seq: i64,
}

/// Decks.log 侧的卡组来源（TS `DecksLogParser` 被 tracker 用到的那一面）。
///
/// 解析器本体在 [`crate::log::decks`]；这里只声明 tracker 需要的五项。
/// hm-core 自带的实现见 [`decks_impl`]（`impl DecksSource for DecksLogParser`）。
pub trait DecksSource: Send + Sync {
    /// TS `decks.bindableQueued`：可绑定的排队卡组。
    fn bindable_queued(&self) -> Option<DeckCandidate>;
    /// TS `decks.lastEdited`：收藏界面最近保存的卡组。
    fn last_edited(&self) -> Option<DeckCandidate>;
    /// TS `decks.allowStaleBind()`：一次性放行陈旧的 `lastQueued`（崩溃重连合成局）。
    fn allow_stale_bind(&mut self);
    /// TS `decks.reset()`。
    fn reset(&mut self);

    /// 喂一行 Decks.log（TS `Tracker.feedDecks` 的循环体）。
    ///
    /// 返回「这一行产出的块会不会触发 `syncDeck`」：TS 把 `onQueued` / `onEdited`
    /// 都接到 `syncDeck`，`onLibrary`（登录时的收藏列表）**不接**。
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

/// 品质档案（TS `QualityStore` 被 tracker 用到的那一面）：品质属于收藏，按 dbfId 记、不分卡组。
pub trait QualityStore: Send + Sync {
    /// 已学习到的 `dbfId → premium`；什么都没学到时为 `None`。
    fn get(&self) -> Option<IndexMap<i64, i64>>;
    /// 学习一条。
    fn set(&mut self, dbf_id: i64, premium: i64);
}

/// 进程内品质档案（无落盘）。TS 的 `QualityStore` 默认也是「文件不存在即空」。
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

/// 本地原型库命中（TS `ArchetypeDb.match` 的返回）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ArchetypeHit {
    pub name: String,
    pub matched_count: i64,
    pub core: Vec<ArchetypeCoreCard>,
    /// 原型库条目 id（WP-4A）。
    pub id: String,
    /// 云端原型 id（WP-4A）。
    pub cloud_id: Option<i64>,
    /// 云端胜率表（`cloud.archetypes`）的键：Firestone 原型名 slug（IR-G3-01）；云端没有对应时 `None`。
    pub cloud_key: Option<String>,
    /// 逐张推测（WP-4A / F1-09）：原型核心牌 ∪ 本机历史里该原型对手出过的牌。
    /// 空 = 宿主没给推测，`oppVM.guess` 退回只列 `core` 的已见 / 未见。
    pub guess: Vec<ArchetypeGuessCard>,
    /// 推测用到的本机历史局数（0 = 只按核心牌先验）。
    pub history_games: i64,
}

/// 推测出的一张牌（WP-4A / F1-09）。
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

/// 原型核心卡（TS `{ cardId, seen }`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ArchetypeCoreCard {
    pub card_id: String,
    pub seen: bool,
}

/// 本地原型库（TS `ArchetypeDb`）。
pub trait ArchetypeDb: Send + Sync {
    /// TS `archetypes.match(klass, playedIds, lang)`。
    fn match_archetype(
        &self,
        klass: Option<&str>,
        played: &[String],
        lang: &str,
    ) -> Option<ArchetypeHit>;

    /// 结算时写进战绩的对手原型（WP-4A / F1-03）。
    ///
    /// 口径与历史离线回填是同一个纯函数（`hm_data::archetypes::classify`）：证据不足或并列不写。
    /// 缺省 `None`（不接原型库的宿主与金标重放都不写这个字段）。
    fn classify_for_record(
        &self,
        klass: Option<&str>,
        played: &[String],
    ) -> Option<crate::types::MatchOppArchetype> {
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

/// 把三个日志解析器的事件聚合成 UI 需要的视图状态（TS `class Tracker`）。
///
/// TS 里的 `implements BgHost, CsHost, …` 八个宿主接口在 Rust 侧不存在：
/// 子模块不再是对象，只是 `impl Tracker` 的分块。
pub struct Tracker {
    action_checkpoint: Option<rewind::ActionCheckpoint>,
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
    /// TS `getSettings()`。TS 每次读最新值；Rust 侧由宿主在变更时经 [`Tracker::set_settings`] 推。
    /// 宿主也直接读它（战绩 / 片段开关），所以留 `pub`。
    pub settings: AppSettings,
    /// 墙钟注入点（P0-B 金标导出）。生产恒为「现在」，金标注入 `meta.json.nowMs`。
    now: Box<dyn Fn() -> i64 + Send + Sync>,
    /// 本地 UTC 偏移（`hs/logTime.dayStartMs` 的本地时区、追赶起始日的目录名换算同源）。
    /// 默认 UTC；hm-app 经 [`Tracker::with_local_offset`] 注入系统时区。
    local_offset: crate::log::time::LocalOffset,
    /// `refreshLogAnchor` 的 `fs.statSync(Power.log).mtimeMs`。默认 0（= stat 失败分支）。
    log_anchor: Box<dyn Fn(&str) -> i64 + Send + Sync>,
    /// TS `onChange`。
    on_change: Box<dyn FnMut() + Send>,
    /// TS `onMatch(record, { catchup })`。
    on_match: Box<dyn FnMut(MatchRecord, bool) + Send>,
    /// TS `clearAfterGame` 里的 `this.power.reset()`（解析器实体表清空）。
    ///
    /// 解析器不归 [`Tracker`] 所有（见本模块头「已知语义差异」第 6 条），
    /// 清空动作因此走回调；默认空操作。宿主接法见 [`Tracker::with_power_reset`]。
    on_power_reset: Box<dyn FnMut() + Send>,

    /* ── 编排状态（TS 里同名字段）；留 `pub` 的是宿主 / 测试的读面 ── */
    pub scene: Option<String>,
    /// 我方卡组条目 + `cardId→dbf` 缓存的单写端（T-08）。
    pub deck: DeckIndex,
    /// 备牌区：owner dbfId → (card dbfId → count)。
    pub sideboards: IndexMap<i64, IndexMap<i64, i64>>,
    reconnect_snapshot: Option<ReconnectSnapshot>,
    pub log_session_key: String,
    /// catchup 行的日期锚（Power.log mtime）。
    log_session_anchor_ts: i64,
    /// 追赶期跨日推进的日期游标（L7）。**墙钟帧**（B1-07）。
    log_day_cursor: LogDayCursor,
    /// watcher 预扫回放区间得出的「文件尾锚定」首行日期（B1-08）；`None` = 没有预扫。
    /// 只在游标初始化时读，且只把首行往后挪（与竞技场 P2-13 同口径）。
    catchup_day_hint: Option<crate::log::time::CatchupDayHint>,
    game_start_log_ts: Option<i64>,
    /// 本局由合成 gameStart（崩溃重连）开始（L-28）。
    synthesized_bind: bool,

    pub active_code: Option<String>,
    active_name: String,
    active_source: DeckSource,
    /// `active_code` 解码一次得到的英雄 dbf（T-07）。
    active_hero_dbf: Option<i64>,
    manual_code: Option<String>,
    manual_baseline_seq: i64,

    /// 追赶中（金标用例也直接拨它模拟追赶态）。
    pub catchup: bool,
    /// 分块追赶在途（首批追赶行 → `finish_power_catchup`）。
    catchup_active: bool,
    pub game_start_wall: i64,
    match_recorded: bool,
    /// 「本局不记战绩」诊断中 Tracker 这一侧的原因（wp17 I-1）：解析器已判 `localResolved` 但仍不
    /// 落库（模式不记战绩 / 追赶缺 sourceKey）。解析器那一侧的原因由
    /// [`crate::log::power::PowerLogParser::take_unrecorded_notes`] 给，两边互斥，每局至多一条。
    /// 宿主经 [`Tracker::take_unrecorded_notes`] 取走写日志；有界（见 `UNRECORDED_NOTES_MAX`）。
    unrecorded_notes: Vec<String>,
    /// 已被对局消费掉的排队/编辑卡组 seq（乱斗守卫用）。**有意不随 `reset_session` 清零**；
    /// 测试直接读写它验证这条。
    pub used_queue_seq: i64,
    /// 本轮追赶开始时的 `used_queue_seq`（[`Tracker::restart_power_catchup`] 回滚用）。
    catchup_used_queue_seq_base: i64,
    /// Firestone 竞技场 discover/latest 池；非竞技场对局不用。
    arena_discover_ids: Option<IndexSet<String>>,
    /// 备牌区「并入牌库」的主牌条目 dbf（B2-02，Commander Beatrix 的 10 张复制）：条目完全由备牌区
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
    /// 对应 TS 的 `new Tracker(cardsDb, getSettings)`；其余依赖用 `with_*` 换掉。
    #[must_use]
    pub fn new(cards: Box<dyn CardsDb>) -> Self {
        Self {
            cs: ConstructedSession::default(),
            action_checkpoint: None,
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
            arena_discover_ids: None,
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

    /// 注入 `PowerLogParser::reset` 的钩子（TS `clearAfterGame` 的 `this.power.reset()`）。
    ///
    /// 解析器的实体表 / 标签缓存归宿主（hm-app 的 watcher 线程）所有，[`Tracker`]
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

    /// 注入 TS `onChange` 回调（默认空操作）。
    #[must_use]
    pub fn with_on_change(mut self, on_change: Box<dyn FnMut() + Send>) -> Self {
        self.on_change = on_change;
        self
    }

    /// 注入 TS `onMatch(record, { catchup })` 回调（默认丢弃）。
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

    /// 同步设置（TS `getSettings()` 每次现读；Rust 侧由宿主在变更时推）。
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

    /// 当前墙钟（TS `this.now()`）。
    pub(crate) fn now_ms(&self) -> i64 {
        (self.now)()
    }

    /// TS `onChange()`。
    pub(crate) fn fire_change(&mut self) {
        (self.on_change)();
    }

    /* ═══════════════════ 喂事件 ═══════════════════ */

    /// TS `feedPower(lines, catchup, catchupFinal)` 的**事件版**。
    ///
    /// 本方法直接吃 `PowerEvent` 序列，与 TS 里
    /// `this.power.onEvent = (ev) => this.onPower(ev)` 的入口等价；「行 → 事件」那一层在
    /// `hm-app` 的 `Engine::feed_power`（解析器与 tracker 分开持有）。
    pub fn feed_power_events(&mut self, events: &[PowerEvent], catchup: bool, catchup_final: bool) {
        if catchup {
            self.refresh_log_anchor();
            if !self.catchup_active {
                // 本轮追赶的起点：失败重放时排队卡组序号回到这里（A1-02）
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

    /// 冷启动追赶回放中途失败、下一拍要从回放起点**整段重放**之前调（A1-02，CR-07 的另一半）。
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

    /// LogWatcher 分块回放完整结束后才允许清理（TS `finishPowerCatchup`）。
    pub fn finish_power_catchup(&mut self) {
        self.catchup_active = false;
        if self.scene.as_deref().is_some_and(|s| s != "GAMEPLAY")
            || (!self.cs.game.in_game && self.cs.game.result.is_some())
        {
            self.clear_after_game(ClearReason::GameEnded);
        }
        self.fire_change();
    }

    /// 场景切换（TS `loading.onChange`）。
    pub fn on_scene(&mut self, scene: Option<String>) {
        self.settle_spell_casts();
        self.settle_play_secret_elims();
        let prev = self.scene.take();
        self.scene = scene;
        // 对局结束离开战斗场景：清空上一局的残留状态。
        // 但对局尚未结束就离场 = 断线 / 重连界面（L11）：先存重连快照再清场。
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

    /// 喂若干行 Decks.log（TS `feedDecks` + 构造函数里 `decks.onQueued/onEdited = syncDeck`）。
    ///
    /// TS 的 `feedDecks` 只是循环 `decks.handleLine(l)`，`syncDeck` 由解析器的回调触发；
    /// Rust 侧 [`DecksSource::handle_line`] 把「要不要触发」作为返回值交回来。
    pub fn feed_decks<'a>(&mut self, lines: impl IntoIterator<Item = &'a str>) {
        for line in lines {
            if self.decks.handle_line(line) {
                self.on_decks_event();
            }
        }
    }

    /// 排队 / 在收藏界面保存卡组（TS 构造函数里的 `syncDeck`）。
    pub fn on_decks_event(&mut self) {
        if self.cs.game.in_game {
            return;
        }
        self.apply_active_deck();
        self.fire_change();
    }

    /* ═══════════════════ 会话生命周期 ═══════════════════ */

    /// 把当前对局状态存成重连快照（TS `captureReconnectState`）。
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
        // 离场后重连（B1-03）沿用同一局的来源键与开局时刻
        snapshot.match_source_key = self.cs.match_source_key.clone();
        snapshot.game_start_log_ts = self.game_start_log_ts;
        snapshot.game_start_wall = self.game_start_wall;
        // 战棋局连整份战棋会话一起存（IR2-I-03）：离场清场的 reset_bg 会把它整份换新
        snapshot.bg = self.bg.bg_mode.then(|| self.bg.clone());
        self.reconnect_snapshot = Some(snapshot);
    }

    /// TS `resetSession(logSessionKey)`。
    pub fn reset_session(&mut self, log_session_key: &str) {
        if self.cs.game.in_game {
            self.capture_reconnect_state();
        }
        self.log_session_key = log_session_key.to_string();
        // 会话切换会作废在途追赶：标志不得留在 true
        self.catchup_active = false;
        self.log_day_cursor.reset(0);
        self.catchup_day_hint = None;
        // 日期锚延迟到首批 catchup 行到达时再 stat（T-22 / L-29）
        self.log_session_anchor_ts = 0;
        self.decks.reset();
        self.scene = None;
        self.clear_after_game(ClearReason::Session);
        self.fire_change();
    }

    /// catchup 行的日期锚（TS `refreshLogAnchor`）。
    fn refresh_log_anchor(&mut self) {
        if self.log_session_key.is_empty() {
            self.log_session_anchor_ts = 0;
            return;
        }
        self.log_session_anchor_ts = (self.log_anchor)(&self.log_session_key);
    }

    /// 日志会话解除（TS `detachSession`；宽限计时归宿主）。
    pub fn detach_session(&mut self) {
        self.reset_session("");
    }

    /// 清空一局对局的全部状态（TS `resetAfterGame`）。
    fn reset_after_game(&mut self) {
        self.action_checkpoint = None;
        self.root_play_seq = None;
        self.invalidate_live_assembly();
        self.cs = ConstructedSession::default();
        self.turn_history = TurnHistory::default();
        self.played_card_types.clear();
        self.reset_bg();
        self.apply_active_deck();
    }

    /// 对局结束后的完整回收（TS `clearAfterGame`）。
    ///
    /// 解析器不归本结构所有，`this.power.reset()` 因此走
    /// [`Tracker::with_power_reset`] 注入的回调（见本模块头第 6 条）。
    /// 顺序与 TS 一致：先 `resetAfterGame()`，再 `power.reset()`，最后按 reason 丢快照。
    fn clear_after_game(&mut self, reason: ClearReason) {
        self.synthesized_bind = false;
        self.reset_after_game();
        (self.on_power_reset)();
        if reason == ClearReason::GameEnded {
            self.reconnect_snapshot = None;
        }
    }

    /// TS `resetBg`。
    fn reset_bg(&mut self) {
        self.bg = BgSession::default();
        self.bg_ops.reset();
    }

    /// 结算停留期到点（TS `postGameTimer` 的回调体）。由宿主计时后调用。
    pub fn fire_post_game_clear(&mut self) {
        if !self.cs.game.in_game && self.cs.game.result.is_some() {
            self.clear_after_game(ClearReason::GameEnded);
            self.fire_change();
        }
    }

    /// 卡牌数据库加载完成后刷新名称显示（TS `refreshNames`）。
    ///
    /// 这也是 tracker 的「卡库变更」入口（B2-09）：宿主换了一份卡库（`Engine::set_cards`，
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

    /// 解析器事件入口（TS `onPower`）。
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
                self.cs.game.during_mulligan = Some(*active);
                if !*active {
                    // 过了调度：开局把自己拆掉的牌（Dragon Soul, Shattered）不再在牌库（B2-16）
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
            | PowerEvent::Zone { .. }
            | PowerEvent::ControlChange { .. }
            | PowerEvent::CreatorUpdate { .. }
            | PowerEvent::Counts { .. }
            | PowerEvent::Reveal { .. }
            | PowerEvent::Joust { .. }
            | PowerEvent::DeckShuffled { .. }
            | PowerEvent::DeckEdge { .. }
            | PowerEvent::Hero { .. }
            | PowerEvent::Attack { .. }
            | PowerEvent::Damage { .. }
            | PowerEvent::EntityTag { .. }
            | PowerEvent::ActionCheckpoint { .. }
            | PowerEvent::ActionRollback { .. }
            | PowerEvent::Rewind { .. }
            // 第十二轮（`r12-parser-spec.md` 第 2 / 4 项）：POWER 块结束（圣母按对手 / 我方分边，得等 localPlayer 已知）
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

    /// TS `enqueuePending`：缓冲满 [`MAX_PENDING`] 再进一条就丢最旧的一条。
    fn enqueue_pending(&mut self, ev: PowerEvent) {
        self.cs.pending.push_back(ev);
        let buffered = self.cs.pending.len();
        // localPlayer 迟迟不解析时，每积累一批就试一次 tracker 侧弱启发（L-23）
        if buffered.is_multiple_of(LOCAL_GUESS_EVERY) && self.try_guess_local_player() {
            return;
        }
        if buffered <= MAX_PENDING {
            return;
        }
        self.cs.pending.pop_front();
        // 已丢事件：本局视图可能不完整，置位供 GameVM 警示（P3-25）
        self.cs.pending_overflowed = true;
    }

    /// TS `tryGuessLocalPlayer`（L-23）。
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

    /// TS `onGameStart`。
    fn on_game_start(
        &mut self,
        synthesized: Option<bool>,
        reconnect: Option<bool>,
        log_time: Option<&str>,
    ) {
        // 客户端内断线重连（L2）：同一局重打 CREATE_GAME + 全量实体快照。
        if reconnect == Some(true) && self.cs.game.in_game {
            self.cs.play_timeline.mark_history_gap();
            self.cs.history.origin_history.mark_incomplete();
            // 会话留在内存里，断线前的牌库顶 / 底 / 序号也原样在：同样是缺口前的推断，作废（H-157）
            self.forget_deck_order_after_gap();
            self.cs.game.during_mulligan = Some(false);
            // 重打的全量快照不是起手（WP-4B）：调度记录到此为止
            self.cs.mulligan_capture.freeze();
            // 快照不补 0：法伤翻倍层数从此不知道，等下一条标签（复审 H-38）
            self.cs.spell_power_double.clear();
            self.synthesized_bind = false;
            self.match_recorded = false;
            // 随后的全量快照会把整手牌重放成 CREATED→HAND：与崩溃重连同一套 replay 表逐张
            // 命中时恢复入手回合 / 来源 / 获得 / held-oracle，快照里没有的（断线期间离手）不留（CR-45）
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
            // 离场的实体只会以 CREATED→GRAVEYARD 之类重放，收不到 from:'PLAY' / 'SECRET'（IR2-I2-02）
            self.begin_reconnect_board_replay();
            self.mark_unobserved_turn();
            return;
        }
        let synthesized = synthesized == Some(true);
        // 断线后先离开了对局场景（on_scene 已存快照并清场）再重连：解析器照样按 STEP 标出
        // reconnect，但 tracker 已不在局内——与崩溃重连的合成局同样消费快照（B1-03 = CR-08）
        let reconnect_after_leave = reconnect == Some(true);
        self.synthesized_bind = synthesized;
        if synthesized {
            self.decks.allow_stale_bind();
        }
        // 快照只在印记有效期内被合成局 / 离场后的重连消费（T-03）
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
        // 追赶游标的单调水位只在同一局内生效（IR-A-01）：次日同时段再打的一局不得被钳到上一局结束时刻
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
            // 战棋会话整份还原（IR2-I-03）：之后与客户端内重连同一口径，快照重放在它上面走一遍
            if let Some(bg) = &snapshot.bg {
                self.bg = bg.clone();
            }
            let active_code = self.active_code.clone();
            let deck_restore = reconnect::restore_reconnect_snapshot(
                &mut self.cs,
                &snapshot,
                active_code.as_deref(),
            );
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
            // history 组把 `deck_positions` 与已知牌的位置原样带了回来：只是缺口前的证据，作废（H-157）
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

    /// 历史缺口（客户端内重连 / 离场后重连 / 合成局）之后作废两方牌库的位置情报——顶 / 底 / 序号——身份保留
    /// （H-157，U-7）。
    ///
    /// 重连快照只给实体在哪个区，不给牌库内顺序、也不发洗牌事件：断线期间的洗牌、越时因果、顶底抽牌都看不见，
    /// 缺口前记下的「牌库顶 X / 底 Y」回来后只是过时的证据，不能再当确定值显示。与同处的
    /// `origin_history.mark_incomplete()`（来源史已不完整）同属作废历史推断。口径与洗牌相同
    /// （`clear_deck_order`：序号表清掉、已知牌表只抹位置），只是两方一起、不按玩家 id 挑边——离场后重连 / 合成局
    /// 走到这里时 `reset_after_game` 刚把会话换新、`LocalPlayer` 还没到，两方 id 都还是 0，按 id 点名挑不到对手
    /// 的表；而陷害置顶 / 亡语置底这类显式标记只在已知牌表里、不进序号表，所以两张表都要抹。
    fn forget_deck_order_after_gap(&mut self) {
        self.cs.history.deck_positions.clear();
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

    /// TS `onGameMeta`。
    fn on_game_meta(
        &mut self,
        build_number: Option<i64>,
        game_type: Option<&str>,
        format_type: Option<&str>,
        scenario_id: Option<i64>,
    ) {
        self.cs.meta = session::GameMeta {
            build_number,
            game_type: game_type.map(str::to_owned),
            format_type: format_type.map(str::to_owned),
            scenario_id,
        };
        if let Some(unsupported) = unsupported_game_mode(game_type) {
            self.cs.game.unsupported_mode = Some(unsupported);
        }
        if is_battlegrounds_type(game_type) {
            self.bg.bg_mode = true;
        }
        // 乱斗常为随机/预设卡组：本局没有新的排队事件时不得沿用上一局的 lastQueued。
        if crate::game_type::GameType::TavernBrawl.is(game_type) && !self.synthesized_bind {
            self.drop_stale_brawl_deck();
        }
    }

    /// TS `onPlayerTeam`。
    fn on_player_team(&mut self, player_id: i64, team_id: i64) {
        let previous = self.bg.bg_team_by_pid.insert(player_id, team_id);
        // TEAM_ID 可能晚于首攻冻结盘；补齐关系后立即重建四盘输入。
        if previous != Some(team_id)
            && self.bg.bg_board_frozen
            && crate::game_type::is_battlegrounds_duo(self.cs.meta.game_type.as_deref())
        {
            self.with_bg_ctx(|ops, ctx| ops.complete_frozen_duo_team_boards(ctx));
        }
    }

    /// TS `onLocalPlayer`。
    fn on_local_player(&mut self, player_id: i64, name: Option<String>) {
        if self.cs.my_player_id != 0 && self.cs.local_heuristic {
            // 解析器随后给出的权威结论（L-23）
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

    /// TS `onTurn`。
    fn on_turn(&mut self, turn: i64, current_player_id: i64) {
        if self.cs.my_player_id == 0 {
            // 回合推进是弱启发的自然检查点（L-23）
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
        if flipped || extra_turn {
            self.settle_play_secret_elims();
            self.begin_secret_action();
        }
        // 思考计时
        if !self.catchup
            && current_player_id > 0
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
            self.fire_secret_trigger(crate::rules::secrets::SecretTrigger::EndMyTurn, None, None);
        }
        // 奥秘方（对手）的回合开始：正常交给对手，或对手的额外回合；我方额外回合时它没有开始
        if !self.cs.game.my_turn && (was_my_turn || extra_turn) {
            self.fire_secret_trigger(
                crate::rules::secrets::SecretTrigger::OwnerTurnStart,
                None,
                None,
            );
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
            // 回溯只回滚到本回合那张牌打出之前（B2-06）：回合翻转即清
            self.cs.turn_played.clear();
            self.cs.turn_drawn.clear();
            self.cs.turn_graved.clear();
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
        // 战棋：阶段按 GameEntity TURN 奇偶切换（B3-03），开战 / 收战与血线采样都在战棋包里
        if self.bg.bg_mode {
            self.with_bg_ctx(|ops, ctx| ops.on_bg_turn(ctx));
        }
    }

    /// 「当前玩家 = 0」的回合事件（IR2-I2-01）。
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

    /// TS `onGameOver`。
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
        // 战棋血线的终局一点（IR2-I2-05）：血线只在 TURN 事件采样，最后一场战斗之后没有下一个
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
        // 战棋 gameOver.oppName 只是大厅里 PlayerID 最大的玩家（L-21）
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
            // 而 `build_match_record` 是 `&self`，所以这一段留在调用点（TS 在同一函数里）
            if self.bg.bg_mode {
                record.bg_last_combat = self
                    .bg_vm()
                    .as_ref()
                    .and_then(crate::bg::view::snapshot_bg_board_export);
                // WP-4C（F1-07）：本局认出的饰品 / 黑暗赠礼选择（本机统计的来源；没有就不写键）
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

    /// 事件 → 构筑会话（TS `handleGameEvent` → `CsOps.handleGameEvent`）。
    fn handle_game_event(&mut self, ev: &PowerEvent) {
        // 调度记录的取数（WP-4B，F1-02）：与构筑会话吃同一条（已按原序重放的）事件流
        if !self.bg.bg_mode {
            let me = self.cs.my_player_id;
            self.cs.mulligan_capture.on_event(ev, me);
        }
        self.cs_handle_game_event(ev);
    }

    /* ═══════════════════ 共用判定 ═══════════════════ */

    /// 统一的对手 playerId 解析（TS `resolveOppPid`）。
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

    /// TS `classOfPlayer`。
    ///
    /// 卡库查不到英雄卡（补丁日 / 商城新皮肤，HearthstoneJSON 与随包快照都还没收录）时退回英雄
    /// 实体自己的 `CLASS` 标签（IR2-I-04）：否则这一局的职业永久记成空，分职业统计进「未知」、
    /// 职业筛选漏局、对手原型不判。卡库查得到时仍以卡库为准（与既有口径一致）。
    #[must_use]
    pub fn class_of_player(&self, pid: i64) -> Option<String> {
        let hero = self.cs.heroes.get(&pid)?;
        self.cards
            .class_of(hero)
            .or_else(|| self.cs.hero_classes.get(&pid).cloned())
    }

    /// 先后手只在调度窗口判定（TS `noteOpeningCoinPlay`）。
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

    /// 本地玩家名（TS `get localPlayerName`）。
    #[must_use]
    pub fn local_player_name(&self) -> Option<&str> {
        self.cs.name.mine.as_deref()
    }

    /// TS `setArenaDiscoverIds`。
    pub fn set_arena_discover_ids(&mut self, ids: Option<&[String]>) {
        let Some(ids) = ids else {
            self.arena_discover_ids = None;
            return;
        };
        let mut next: IndexSet<String> = IndexSet::new();
        for id in ids {
            if id.is_empty() {
                continue;
            }
            for key in card_id_lookup_keys(id) {
                next.insert(key);
            }
        }
        self.arena_discover_ids = if next.is_empty() { None } else { Some(next) };
    }

    /// 当前生效的竞技场发现池键数（含去前缀后的别名键；0 = 未挂池、过滤关闭；测试用）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn arena_discover_pool_size(&self) -> usize {
        self.arena_discover_ids.as_ref().map_or(0, IndexSet::len)
    }

    /// TS `arenaDiscoverHas`。
    fn arena_discover_has(&self, card_id: &str) -> bool {
        let Some(ids) = &self.arena_discover_ids else {
            return false;
        };
        card_id_lookup_keys(card_id).iter().any(|k| ids.contains(k))
    }

    /* ═══════════════════ 战棋接缝 ═══════════════════ */

    /// 借一次 [`BgCtx`] 给战棋实现。
    ///
    /// `bg_ops` 与 `bg` / `cs` / `cards` 是 [`Tracker`] 的不同字段，但闭包同时要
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

    /// 纯读视图（TS `gameVM`，T-19）。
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
        vm.match_started_at = self.match_started_at();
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
            // 法伤（复审 H-38）：“+N”是合计；翻倍时另给倍数 2^k（翻倍乘的是整次法术伤害，不能折进 N）。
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

    /// TS `discoverVM`。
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
        let mine = d.player_id.is_none() || d.player_id == Some(self.cs.my_player_id);
        if !mine {
            return None;
        }
        let source = d
            .source_card_id
            .as_deref()
            .and_then(|id| self.cards.get_by_alias(id));
        let arena_gate = self.arena_discover_ids.is_some()
            && crate::game_type::is_arena_type(self.cs.meta.game_type.as_deref());
        Some(DiscoverVM {
            source_name: d
                .source_card_id
                .as_ref()
                .map(|id| source.map_or_else(|| id.clone(), |c| c.name.clone())),
            cards: d
                .cards
                .iter()
                .map(|c| {
                    let card = self.cards.get_by_alias(&c.card_id);
                    let in_arena_pool = arena_gate && self.arena_discover_has(&c.card_id);
                    DiscoverCardVM {
                        entity_id: c.entity_id,
                        assemble_half: self.assemble_choice_half(c.entity_id),
                        assemble: self.assemble_choice_text(c.entity_id, &c.card_id),
                        card_id: c.card_id.clone(),
                        name: card.map_or_else(|| c.card_id.clone(), |x| x.name.clone()),
                        cost: card.map_or(0, |x| x.cost),
                        in_arena_pool: in_arena_pool.then_some(true),
                        ..DiscoverCardVM::default()
                    }
                })
                .collect(),
        })
    }

    /// TS `effectsVM`。
    #[must_use]
    pub fn effects_vm(&self) -> Option<EffectsVM> {
        use crate::rules::deck_affect::{PlayerEffectMode, PlayerEffectTarget};
        if self.cs.effects.is_empty() {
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
                crate::types::EffectKind::Permanent
                    | crate::types::EffectKind::Conditional
                    | crate::types::EffectKind::Temporary
            )
            .then(|| self.rules.player_effect_of(&e.card_id))
            .flatten();
            if (player_effect.is_some() || e.kind == crate::types::EffectKind::Objective)
                && self.cs.my_player_id <= 0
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
                source.kind == crate::types::EffectKind::Objective
                    && source.controller == e.controller
                    && self.same_card(&source.card_id, display_id)
            }) {
                continue;
            }
            let card = self.cards.get(display_id);
            let mut vm = EffectVM {
                entity_id: player_effect.is_none().then_some(e.entity_id),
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
                if let Some(text) =
                    self.effect_progress(e.entity_id, e.controller, &e.card_id, progress)
                {
                    vm.keywords = Some(vec![text]);
                }
            }
            // A quest's progress means nothing until its goal has been read.
            if e.kind == crate::types::EffectKind::Quest {
                if let (Some(progress), Some(total)) = (e.progress, e.total.filter(|t| *t > 0)) {
                    vm.progress = Some(progress);
                    vm.total = Some(total);
                }
            }
            if e.kind == crate::types::EffectKind::Objective {
                vm.progress = e.progress;
                vm.total = e.total;
            }
            // 已消耗的耐久未知时剩余耐久也未知
            let durability = e
                .durability
                .filter(|_| !self.cs.effect_damage_unlisted.contains(&e.entity_id));
            if e.kind == crate::types::EffectKind::Weapon {
                vm.durability = durability;
                vm.damage = e.damage;
                vm.atk = self.cs.weapon_atk.get(&e.entity_id).copied().or(e.atk);
            }
            if e.kind == crate::types::EffectKind::Location {
                vm.cooldown = e.cooldown;
                vm.uses = durability.map(|n| (n - e.damage.unwrap_or(0)).max(0));
            }
            // WASM 批 4 O-02：武器「攻/剩余耐久」、任务达成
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
        if mine.is_empty() && opp.is_empty() {
            return None;
        }
        Some(EffectsVM { mine, opp })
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
    ) -> Option<crate::types::UiText> {
        use crate::rules::deck_affect::ScriptDataTag;
        use crate::types::UiText;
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
        // 最近一次观测作废（H-151）：进度不知道，不写「0/3」这种确定口气的错值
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
        let Some(total) = rule.total else {
            return Some(UiText::raw(value.to_string()));
        };
        let done = if rule.countdown { total - value } else { value }.clamp(0, total);
        Some(UiText::with_vars(
            "overlay.questProgress",
            [
                ("x", UiText::raw(done.to_string())),
                ("y", UiText::raw(total.to_string())),
            ],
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
    ) -> Option<Vec<crate::types::UiText>> {
        use crate::rules::deck_affect::PlayerEffectMode;
        use crate::types::{EffectKind, UiText};
        // HearthDb SpellSchool 1..7; missing/unrecognized tags remain unknown.
        const KEYS: [&str; 7] = [
            "school.ARCANE",
            "school.FIRE",
            "school.FROST",
            "school.NATURE",
            "school.HOLY",
            "school.SHADOW",
            "school.FEL",
        ];
        let mut counts = [0_i64; 7];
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
            counts[school - 1] += 1;
        }
        Some(
            (0..7)
                .filter(|school| counts[*school] > 0)
                .map(|school| {
                    UiText::with_vars(
                        "overlay.schoolCharges",
                        [
                            ("school", UiText::key(KEYS[school])),
                            ("n", UiText::raw(counts[school].to_string())),
                        ],
                    )
                })
                .collect(),
        )
    }

    /// TS `boardVM`。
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
            },
        )
    }

    /// TS `bgVM`（未注入 [`bg_api::BgOps`] 时恒为 `None`，见 [`bg_api::NoBg`]）。
    pub fn bg_vm(&mut self) -> Option<BgVM> {
        self.with_bg_ctx(|ops, ctx| ops.bg_vm(ctx))
    }

    /// 内存侧车读到的本局可用种族（B3-07）。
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

    /// TS `bgPoolVM`（未注入 [`bg_api::BgOps`] 时恒为 `None`）。
    pub fn bg_pool_vm(&mut self) -> Option<BgPoolVM> {
        self.with_bg_ctx(|ops, ctx| ops.bg_pool_vm(ctx))
    }

    /// 上一次 [`Tracker::bg_pool_vm`] 那份池 VM 的身份（C1-08，见 `BgOps::bg_pool_identity`）。
    #[must_use]
    pub fn bg_pool_identity(&self) -> Option<u64> {
        self.bg_ops.bg_pool_identity()
    }
}

/// `clearAfterGame` 的两个原因（TS `'session' | 'gameEnded'`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClearReason {
    /// 只换会话，重连快照保留待消费。
    Session,
    /// 对局已确认结束，一并作废重连快照（T-03）。
    GameEnded,
}

/// `rollTurnCounters` 的一侧（TS `'me' | 'opp'`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Me,
    Opp,
}

/// `path.basename(path.normalize(key)).toLowerCase()`（TS `onGameStart`）。
fn stable_session_key(log_session_key: &str) -> Option<String> {
    if log_session_key.is_empty() {
        return None;
    }
    let trimmed = log_session_key.trim_end_matches(['/', '\\']);
    let base = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    Some(base.to_lowercase())
}

/// JS `Math.round`：`.5` 远离零取整（Rust 的 `f64::round` 同语义）。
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
    use crate::types::EffectKind;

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
        let rows = |list: Vec<crate::types::EffectVM>| -> Rows {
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
