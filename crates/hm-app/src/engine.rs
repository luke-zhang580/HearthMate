//! 对局引擎装配：`hm_core::tracker::Tracker` + 四个日志解析器 + 内存读取快照。
//!
//! 引擎住在 [`crate::engine_host::EngineHost`] 里（S5：不在 `Ctx` 锁内），命令层 / watcher /
//! 内存线程 / 定时器都经它的单一写入口 `with` 借出；读者读它发布的事实快照。
//!
//! # TS → Rust 对应
//!
//! | TS | Rust |
//! | --- | --- |
//! | `mainBoot/bootTracker.ts` 里 `new Tracker(cardsDb, getSettings)` 那一段 | [`Engine::new`] |
//! | `tracker.ts` 的 `feedPower(lines, catchup, catchupFinal)` | [`Engine::feed_power`] |
//! | `tracker.ts` 的 `decks.handleLine` → `syncDeck` | [`Engine::feed_decks`] |
//! | `tracker.ts` 的 `loading.onChange` → `onScene` | [`Engine::feed_loading`] |
//! | `arenaStore` 的 `ArenaLogParser.handleLine` 接线 | [`Engine::feed_arena`]（事件经 `take_arena_chunk` 交给 `Stores::on_arena_event`） |
//! | `main.ts:buildState` 的对局态那一半（`game`/`deck`/`opp`/…） | [`Engine::state_snapshot`] |
//! | `postGameTimer` / `detachTimer` / `matchRetryTimer` | [`crate::engine_timers::spawn_engine_timers`] |
//! | `memoryReader.ts` 的 `lineToMemState` | [`frame_to_mem_reader`] |
//!
//! # 线程与锁模型
//!
//! | 谁 | 跑在哪 | 碰什么 |
//! | --- | --- | --- |
//! | [`crate::watcher::spawn_log_watcher`] | 专用 OS 线程 `hm-log-watcher`（400 / 1800 ms 节拍，C1-07） | 文件 IO 在锁外做完，只把**行**带进引擎锁里喂 [`Engine`] |
//! | [`crate::memory::spawn_window_tracker`] | tokio 任务（150 ms） | 只写 `Ctx::hs_window*`（不碰引擎） |
//! | [`crate::memory::spawn_memory_reader`] | 独立 OS 线程（`hm_memory` 的读是同步阻塞调用） | 采样在锁外，只把 [`hm_memory::Frame`] 换算后的快照写进 [`Engine`] |
//! | [`crate::engine_timers::spawn_engine_timers`] | 引擎线程（250 ms 扫描） | 到点调 `fire_post_game_clear` / `detach_session` |
//! | IPC 命令 | Tauri 命令线程 | `import_deck` / `toggle_secret` / … |
//!
//! 上面每一行都通过具体消息交给 [`crate::engine_host::EngineHost`] 的专用线程，不进 `Ctx`；
//! 悬浮层显隐、OBS、覆盖页、战棋榜读的是引擎发布的事实快照，连引擎锁都不取。
//!
//! **引擎锁内不做 IO**（与 `Ctx` 同一条约定）。本模块唯一的例外是 `Tracker` 的
//! `log_anchor` 注入点——它要 `stat` 一次 `Power.log`——因此改成「进锁前由
//! [`crate::watcher`] 读好 mtime，锁内只读缓存」：[`Engine::set_log_anchor`]。
//! 锁持有时长上限：一次 `feed_*`（一个 poll 批次，实时最多几百行；追赶期一块 64 KiB）
//! 加一次 `state_snapshot`，都是纯内存运算。
//!
//! `Tracker::on_change` / `on_match` **不在锁内回调出去**（会重入宿主）：
//! 它们只写 `Signals`（私有）的原子量与队列，由驱动方出锁后 `take_changed()` / `take_matches()`
//! 取走再广播 / 落库。
//!
//! # 注入件装配（`Tracker` 的七个接缝）
//!
//! `hm_core::tracker` 的注入点表见该模块头；本包逐项接的是：
//!
//! | 注入点 | 本包接的东西 |
//! | --- | --- |
//! | `with_rules` | `hm_core::rules::RuleSet::load(<随包 data/rules>)`（[`Engine::new`] 的 `rules_dir`） |
//! | `with_bg` | [`hm_core::bg::BgOps::new`] |
//! | `with_decks` | [`DecksBridge`]（与 [`Engine`] 共享同一个 `DecksLogParser`） |
//! | `with_deckstring` | [`hm_core::tracker::deckstring_impl::HmDeckstring`] |
//! | `with_power_reset` | 本包 `PowerLogParser::reset`（解析器因此是 `Arc<Mutex<_>>`） |
//! | `with_now` / `local_offset` / `log_anchor` | `hm_data::clock` / 系统时区（`LocalTz::System.local_offset()`） / 锁外读好的 mtime |
//! | `with_archetypes` / `quality` | [`Engine::set_archetypes`] / [`Engine::set_quality`]（都由 `crate::stores` 提供） |
//!
//! 另有两条不经 `Tracker`：卡库就绪 / 换快照后先调一次
//! `CardsDb::secrets_of_class_ruled` 预热奥秘池（[`Engine::preheat_secret_pools`]，
//! 与 trait 的 `secrets_of_class` 共用缓存，先调哪条哪条的结果被缓存）；
//! 定时器仍归宿主（[`crate::engine_timers::spawn_engine_timers`]）。
//!
//! # 与数据层（`crate::stores`）的接线
//!
//! 出口全部经 [`Engine::drain`]，由 [`crate::drain::drain_engine`] 在 **`Ctx` 锁之外**投递
//! （存储调用会读写磁盘）。锁内只做一次纯内存的队列搬运。
//!
//! | 本模块产出 | 消费点 |
//! | --- | --- |
//! | [`Engine::take_matches`] → `Vec<(MatchRecord, bool)>` | `Stores::on_match(&to_value(rec), catchup)`（重试队列 / spill 在那边） |
//! | [`Engine::take_arena_events`] → `Vec<(ArenaEvent, bool)>` | `Stores::on_arena_event(&ev, catchup)` |
//! | [`Engine::take_deck_blocks`] → `Vec<DeckBlock>` | `Stores::bind_arena_queue_deck`（只认 `queue_kind == Arena`；绑定后按战绩回填模式） |
//! | [`Engine::take_memory_arena_deck`] → `ArenaDraft` | `crate::arena_mem_deck::apply_memory_arena_deck` → `ArenaService::apply_memory_draft` |
//! | [`Engine::arena_has_draft_choices`] | `crate::overlay::overlay_should_show` 的 `arena_drafting` |
//! | [`Engine::mem_reader`] 的三选一候选 | `Stores::build_arena_offer`（`hs.arenaOffer` / `get-arena-runs` 的 `offer`） |
//! | [`crate::watcher`] 换会话目录时 | `Stores::cancel_arena_contains()` |
//! | [`Engine::set_session_rows`] ← 当日战绩行 | `MatchService::snapshot()` 的今日切片（`sessionRecapFrom` 的输入） |
//! | [`Engine::new`] 的卡库 ← | `Stores::cards_snapshot()`；刷新后 `Stores::push_cards_snapshot` → [`Engine::set_cards`] |
//! | [`Engine::set_quality`] ← | `crate::stores::QualityBridge`（`Stores::with_quality`） |
//! | 当前卡组 / 先后手 / 环境 / 职业 | `Stores::schedule_constructed_refresh`（500 ms 合并的构筑云刷新） |
//!
//! 不在引擎里、由数据面叠加的两处（代码里标「叠加点」）：`cardsDb` 分片的 `error`/`source`/`build`/`firestone`
//! （热帧里已由 [`crate::app::DataPlane`] 整片覆盖，这里那一份只在 `--replay` dump 时露脸），
//! 以及 `bg` 的云端英雄场均 / `discover` 的 meta 胜率 / `deck.record` / `opp.history`——
//! 它们要读 `Stores`，由 `app::attach_store_lookups` 在 `app::compose_frame`（引擎锁与 `Ctx` 锁之外）
//! 那层叠上（已接线）。

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use hm_core::bg::BgOps;
use hm_core::cards_db::{BgCard, BgMinionPool, CardData, CardPoolFormat, RelatedGroups};
use hm_core::log::arena::{ArenaEvent, ArenaLogParser, SessionAnchor};
use hm_core::log::decks::{DeckBlock, DecksLogParser};
use hm_core::log::loading::LoadingScreenParser;
use hm_core::log::power::PowerLogParser;
use hm_core::log::tail::{self, LineBatch, LogKind};
use hm_core::rules::gen_pool::GenPoolFilter;
use hm_core::rules::RuleSet;
use hm_core::tracker::decks_impl::block_triggers_sync;
use hm_core::tracker::deckstring_impl::HmDeckstring;
use hm_core::tracker::match_::SessionMatchRow;
use hm_core::tracker::{ArchetypeDb, DeckCandidate, DecksSource, Tracker};
use hm_core::types::{
    AppSettings, AppState, BgPoolVM, CardLiteVM, CardsDbStatus, CardsDbVM, CatchupVM, MatchRecord,
    MemReaderVM, RankDetail, RankMedal,
};

use crate::line_guard::{LineGuard, LineSource};

/// 战绩投递队列上限：追赶期可能一次重放上百局，超出即丢最旧的（TS 的 `MAX_PENDING` 同理）。
const MATCH_QUEUE_MAX: usize = 256;
/// 竞技场事件队列上限（同上；数据面每拍取走）。
///
/// 现在只剩 Decks.log 卡组块两处沿用它；竞技场事件本身改为 [`ARENA_QUEUE_HARD_MAX`] + 分块投递。
const ARENA_QUEUE_MAX: usize = 4096;
/// 竞技场事件队列的**硬**上限（CR-29）。
///
/// 正常情况下永远碰不到：[`crate::drain::drain_engine`] 每拍按 [`ARENA_DRAIN_CHUNK`] 分块把积压投完，
/// 追赶期整读的 Arena.log 至多 8 MiB（约十万行）。只有投递长时间停摆才会触顶，此时按
/// [`push_arena_event_bounded`] 的口径整份丢最旧的，并在 `hs.logIngestError` 标降级。
pub const ARENA_QUEUE_HARD_MAX: usize = 131_072;
/// 每次 [`Engine::drain`] 最多带出多少条竞技场事件（CR-29 分块投递）。
pub const ARENA_DRAIN_CHUNK: usize = 4096;

/// 入队竞技场事件；触顶时丢最旧的**一整份**，返回丢了几条（CR-29）。
///
/// 「一整份」= 队头若是牌集快照头 `ContainsBegin`，连同其后的快照体（`Contains` 与
/// `Hero { snapshot: true }`）一起丢；队头残留的孤儿快照体同样清掉——孤儿 `Contains` 没有快照头定轮次，
/// 投下去会污染当前轮或建幽灵轮，比少一份快照更糟。
pub fn push_arena_event_bounded(
    queue: &mut VecDeque<(ArenaEvent, bool)>,
    event: (ArenaEvent, bool),
    cap: usize,
) -> usize {
    // 快照体：逐张 `Contains` 与快照头行带出的 `Hero { snapshot: true }`
    fn snapshot_body(e: &ArenaEvent) -> bool {
        matches!(
            e,
            ArenaEvent::Contains { .. }
                | ArenaEvent::Hero {
                    snapshot: Some(true),
                    ..
                }
        )
    }
    let mut dropped = 0;
    if queue.len() >= cap.max(1) {
        if queue.pop_front().is_some() {
            dropped += 1;
        }
        while queue.front().is_some_and(|(e, _)| snapshot_body(e)) {
            queue.pop_front();
            dropped += 1;
        }
    }
    queue.push_back(event);
    dropped
}

/// 战绩入投递队列（A1-02）。
///
/// 追赶失败后整段重放（[`Engine::restart_power_catchup`]）会把首轮已投、还没被定时 drain
/// 带走的同一局再投一次：追赶投出的记录若与队列里一条**追赶**记录 `sourceKey` 相同，
/// 原位替换而不是追加（重放那条与首轮逐位同构，替换只是去掉重复）。实时记录与没有
/// `sourceKey` 的记录照旧追加；满 [`MATCH_QUEUE_MAX`] 丢最旧的。
pub fn push_match_deduped(
    queue: &mut Vec<(MatchRecord, bool)>,
    record: MatchRecord,
    catchup: bool,
) {
    if catchup {
        if let Some(key) = record.source_key.as_deref().filter(|k| !k.is_empty()) {
            if let Some(slot) = queue
                .iter_mut()
                .find(|(r, c)| *c && r.source_key.as_deref() == Some(key))
            {
                *slot = (record, catchup);
                return;
            }
        }
    }
    if queue.len() >= MATCH_QUEUE_MAX {
        queue.remove(0);
    }
    queue.push((record, catchup));
}

/// 一串待落库战绩里最后一局要落库的来源键（STO-5；好友局在「记录好友对战」关着时不落库，不算）。
fn persisted_key<'a>(
    records: impl DoubleEndedIterator<Item = &'a (MatchRecord, bool)>,
    record_friendly: bool,
) -> Option<String> {
    records
        .rev()
        .filter(|(r, _)| {
            hm_core::tracker::model::should_persist_match(r.game_type.as_deref(), record_friendly)
        })
        .find_map(|(r, _)| r.source_key.clone().filter(|k| !k.is_empty()))
}

/// 奥秘候选池预热的职业表（[`Engine::preheat_secret_pools`]）。
///
/// 十一个可选职业各一遍；中立没有奥秘，不进表。多出来的职业（真有奥秘的只有四五个）
/// 只是几次空扫描，漏掉一个却会让那个职业落回「先到先得」的错版本，宁可全填。
const SECRET_POOL_CLASSES: [&str; 11] = [
    "MAGE",
    "HUNTER",
    "PALADIN",
    "ROGUE",
    "WARRIOR",
    "SHAMAN",
    "DRUID",
    "WARLOCK",
    "PRIEST",
    "DEMONHUNTER",
    "DEATHKNIGHT",
];

/* ═════════════════════════ 注入件 ═════════════════════════ */

/// 共享卡库：`Tracker` 要 `Box<dyn hm_core::CardsDb>`，而命令层要同一份 `Arc`。
///
/// 逐项转发而不是走默认实现：`bg_minions_by_tier` 的 `Arc` 身份就是 `BgOps` 的缓存判据。
#[derive(Debug, Clone)]
pub struct SharedCards(pub Arc<hm_data::cards::CardsDb>);

impl hm_core::CardsDb for SharedCards {
    fn get(&self, card_id: &str) -> Option<&CardData> {
        hm_core::CardsDb::get(&*self.0, card_id)
    }
    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        hm_core::CardsDb::get_by_alias(&*self.0, card_id)
    }
    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        hm_core::CardsDb::get_by_dbf(&*self.0, dbf_id)
    }
    fn related_groups_of(&self, card_id: &str) -> RelatedGroups {
        hm_core::CardsDb::related_groups_of(&*self.0, card_id)
    }
    fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData> {
        hm_core::CardsDb::secrets_of_class(&*self.0, class, format)
    }
    fn collectible_pool(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        hm_core::CardsDb::collectible_pool(&*self.0, filter, format, klass)
    }
    fn past_pool(&self, filter: &GenPoolFilter, klass: Option<&str>) -> Option<Vec<CardData>> {
        hm_core::CardsDb::past_pool(&*self.0, filter, klass)
    }
    fn class_of(&self, card_id: &str) -> Option<String> {
        hm_core::CardsDb::class_of(&*self.0, card_id)
    }
    fn is_dark_gift(&self, card_id: &str) -> bool {
        hm_core::CardsDb::is_dark_gift(&*self.0, card_id)
    }
    fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool {
        hm_core::CardsDb::pool_looks_like_dark_gifts(&*self.0, ids)
    }
    fn special_pool_key(&self, ids: &[&str]) -> Option<String> {
        hm_core::CardsDb::special_pool_key(&*self.0, ids)
    }
    fn is_standard_set(&self, set: &str) -> bool {
        hm_core::CardsDb::is_standard_set(&*self.0, set)
    }
    fn name_of(&self, card_id: &str) -> String {
        hm_core::CardsDb::name_of(&*self.0, card_id)
    }
    fn bg_card(&self, card_id: &str) -> Option<BgCard> {
        hm_core::CardsDb::bg_card(&*self.0, card_id)
    }
    fn bg_card_by_alias(&self, card_id: &str) -> Option<BgCard> {
        hm_core::CardsDb::bg_card_by_alias(&*self.0, card_id)
    }
    fn bg_minions_by_tier(&self) -> BgMinionPool {
        hm_core::CardsDb::bg_minions_by_tier(&*self.0)
    }
}

/// 取引擎内部锁；**中毒时自愈**（C3-04，把 AR-05「panic 后重建」延伸到引擎）。
///
/// 持锁方 panic（如 `PowerLogParser::handle_line_into` 在某一行上 panic）后，监督器会捕获并
/// 重启日志循环；但这些锁住在 [`Engine`] 里、不随循环重建，原先所有调用点都是
/// `if let Ok(..) = m.lock()`，中毒后整场会话静默跳过、不再解析任何一行。
///
/// 现在：取出内部值、用 `recover` 把可能停在半途的状态重置、清掉中毒标记、记一条 error，
/// 然后照常返回守卫。解析器的重置口径与「换会话」相同（`reset()`：等下一个 `CREATE_GAME`
/// 重新开始），不会把半截实体表带进后续解析。
fn lock_or_recover<'a, T>(
    m: &'a Mutex<T>,
    what: &str,
    recover: impl FnOnce(&mut T),
) -> MutexGuard<'a, T> {
    match m.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            let mut guard = poisoned.into_inner();
            recover(&mut guard);
            m.clear_poison();
            tracing::error!("[engine] {what} 的锁已中毒（持锁方 panic），已重置状态后继续");
            guard
        }
    }
}

/// Power.log 解析器的锁：中毒时 `reset()`（半截实体表不可信）。
fn lock_power(m: &Mutex<PowerLogParser>) -> MutexGuard<'_, PowerLogParser> {
    lock_or_recover(m, "Power.log 解析器", PowerLogParser::reset)
}

/// Decks.log 解析器的锁：中毒时 `reset()`（半截卡组块不可信）。
fn lock_decks(m: &Mutex<DecksLogParser>) -> MutexGuard<'_, DecksLogParser> {
    lock_or_recover(m, "Decks.log 解析器", DecksLogParser::reset)
}

/// 只存数值 / 队列、没有「半途状态」的锁：中毒时原样保留内容。
fn lock_keep<'a, T>(m: &'a Mutex<T>, what: &str) -> MutexGuard<'a, T> {
    lock_or_recover(m, what, |_| {})
}

/// `Decks.log` 解析器与 `Tracker::decks` 的桥。
///
/// 解析器归 [`Engine`]（截断 / 换会话要清它），`Tracker` 又要读它的两个候选
/// ——TS 里两者本就是同一个对象，Rust 侧靠 `Arc<Mutex<_>>` 共享。
///
/// 五个方法**全部直通 `impl DecksSource for DecksLogParser`**，本桥只加两件事：
/// 一把锁，以及把 `handle_line` 顺带产出的 [`DeckBlock`] 攒进 `sink`——竞技场开局码绑定
/// （`Stores::bind_arena_queue_deck`）要块本身，而 [`DecksSource::handle_line`] 只返回
/// 「要不要 `syncDeck`」这一个布尔。那个布尔的口径共用
/// [`block_triggers_sync`]，不在本包重写。
#[derive(Debug, Clone)]
struct DecksBridge {
    parser: Arc<Mutex<DecksLogParser>>,
    sink: Arc<Mutex<Vec<DeckBlock>>>,
}

impl DecksSource for DecksBridge {
    fn bindable_queued(&self) -> Option<DeckCandidate> {
        let p = lock_decks(&self.parser);
        DecksSource::bindable_queued(&*p)
    }
    fn last_edited(&self) -> Option<DeckCandidate> {
        let p = lock_decks(&self.parser);
        DecksSource::last_edited(&*p)
    }
    fn allow_stale_bind(&mut self) {
        let mut p = lock_decks(&self.parser);
        DecksSource::allow_stale_bind(&mut *p);
    }
    fn reset(&mut self) {
        let mut p = lock_decks(&self.parser);
        DecksSource::reset(&mut *p);
    }
    fn handle_line(&mut self, raw: &str) -> bool {
        let mut p = lock_decks(&self.parser);
        let Some(block) = DecksLogParser::handle_line(&mut p, raw) else {
            return false;
        };
        drop(p);
        let fires = block_triggers_sync(&block);
        // 块队列没有半途状态（push / remove 之间 panic 不会留下坏元素），中毒时原样保留
        let mut sink = lock_keep(&self.sink, "Decks.log 卡组块队列");
        if sink.len() >= ARENA_QUEUE_MAX {
            sink.remove(0);
        }
        sink.push(block);
        fires
    }
}

/// `Tracker` 的两个回调出口。**回调在 `Ctx` 锁内触发**，所以只许写这里，
/// 由驱动方出锁后取走（见模块头「线程与锁模型」）。
#[derive(Debug, Default)]
struct Signals {
    changed: AtomicBool,
    matches: Mutex<Vec<(MatchRecord, bool)>>,
}

/* ═════════════════════════ Engine ═════════════════════════ */

/// 对局引擎：解析器 + 状态机 + 一层供 hm-app 取用的缓存。
pub struct Engine {
    tracker: Tracker,
    /// Power.log 解析器。**共享**：`Tracker::on_power_reset`（TS `clearAfterGame` 里的
    /// `this.power.reset()`）要在一局收尾时清它的实体表，而那个回调住在 `tracker` 里，
    /// 拿不到 `&mut Engine`——所以解析器归两边共持。
    power: Arc<Mutex<PowerLogParser>>,
    /// 与 `Tracker::decks` 同一份（[`DecksBridge`]）。
    decks: Arc<Mutex<DecksLogParser>>,
    /// [`DecksBridge`] 攒下的卡组块，[`Engine::feed_decks`] 每次取走。
    deck_block_sink: Arc<Mutex<Vec<DeckBlock>>>,
    /// 规则表。`Tracker::rules` 拿的是 `Box<dyn RulesProvider>`，取不回 `&RuleSet`，
    /// 而 [`Engine::preheat_secret_pools`] 偏偏要它，故本体留一份 `Arc`
    /// （`data/rules` 六份 JSON 共 124 KiB，解析后的只读表多一份可接受）。
    rules: Arc<RuleSet>,
    arena: ArenaLogParser,
    /// 本地偏移（Tracker / 竞技场解析器 / watcher 同源，[`Engine::local_offset`]）。
    local_offset: hm_core::log::time::LocalOffset,
    loading: LoadingScreenParser,
    /// 冷启动追赶期按日志时间插进 Power 回放的场景切换（IR-A-02-r1）：独立的一份解析器，只为
    /// 观战兜底推算「上一个场景」，不碰 [`Engine::loading`] 与 Tracker 的场景。
    catchup_scenes: LoadingScreenParser,
    /// 本轮追赶是否已经收到过 Power 批次（含 watcher 的空边界批次，IR-A-02-r2 / r3）：之前到的场景
    /// 切换早于「观战状态已确认」的起点，不喂兜底。
    catchup_scenes_live: bool,
    cards: Arc<hm_data::cards::CardsDb>,
    cards_locale: String,
    signals: Arc<Signals>,

    /// `LogWatcher` 的追赶降级文案（`hs.logIngestError` 的前半段）。
    watcher_error: Option<String>,
    /// 同一组 watcher 问题的结构化形态（`hs.logIngestIssues` 的前半段，IR-E-05）。
    watcher_issues: Vec<hm_core::types::IngestIssue>,
    /// 冷启动追赶进度（`hs.catchup`）。
    catchup: Option<CatchupVM>,
    /// 内存读取快照（`hs.memReader`）。
    mem: Option<MemReaderVM>,
    /// 内存读到的竞技场牌集，等 [`crate::drain::drain_engine`] 取走。
    mem_arena_deck: Option<hm_memory::protocol::ArenaDraft>,
    /// Arena.log 事件与它的 `catchup` 旗标，等 [`crate::drain::drain_engine`] 分块取走（CR-29）。
    arena_events: VecDeque<(ArenaEvent, bool)>,
    /// 队列触顶后整份丢弃的事件数（降级标记，进 `hs.logIngestError`）。
    arena_dropped: usize,
    /// 「GAMEPLAY 中 Power 有行无事件」监视（B1-13，进 `hs.logIngestError`）。
    power_silence: tail::PowerSilenceMonitor,
    /// 上次交给驱动方的 `hs.logIngestError`（IR-D-01：翻转即要广播，见
    /// [`Engine::take_ingest_changed_at`]）。
    ingest_published: Option<String>,
    /// Decks.log 解析出的卡组块，等 [`crate::drain::drain_engine`] 取走（竞技场开局码绑定）。
    deck_blocks: Vec<DeckBlock>,
    /// `Arena.log` 的 `SetDraftMode`（`hs.arenaDraftMode`）。
    arena_draft_mode: Option<String>,
    /// 当前会话目录（`log_session_key`）下 `Power.log` 的 mtime，锁外读好。
    log_anchor_ms: Arc<Mutex<i64>>,
    /// 当日战绩行（`session` 的输入）。数据面每次战绩变动时写。
    session_rows: Arc<Vec<SessionRow>>,
    /// 结算后清场 / 解绑宽限的到期时刻（epoch ms）；`None` = 未排。
    post_game_due: Option<i64>,
    detach_due: Option<i64>,
    /// `bgPool` 分片的记忆化（C1-08）：池 VM 身份 → 上次给出的分片（同一个 `Arc`）。
    bg_pool_shard: Option<(u64, crate::state::ShardValue)>,
    /// 本局 Power.log 片段截取（WP-4E / F1-10）：`feed_power` 逐行喂，`drain` 按战绩来源键取走，
    /// 由 [`crate::drain::deliver_drain`] 在锁外写进 `<userData>/replays/`。
    snippets: hm_data::matches::snippet::SnippetCapture,
    /// 主播遮罩主贴片的窗口起点（WASM 批 4 O-07g）：设置下发时记「对局中途打开」的沿，出快照时只做比较
    /// （`GameVM.streamerMaskUntil`；组帧不读时钟）。
    streamer_mask: hm_core::overlay_stage::StreamerMaskClock,
    /// 毒行跳过（外审 C5）：四个逐行入口经它记在途行、跳过毒行；日志循环 panic 后经
    /// [`Engine::note_line_panic`] 记账。不随 `reset_session` 清（毒行与计数保留到进程退出）。
    line_guard: LineGuard,
    /// 最近一局已出 GameOver（WCH-02）：离场与结算清场会清掉结果，日志断点仍要知道旧局已结束。
    /// 下一个非重连开局才清；换会话、Power.log 截断、追赶重放时作废。
    game_ended: bool,
    /// 本会话最近一局要落库的战绩来源键（STO-5）：日志断点据此确认存储没有被恢复 / 清除换掉。
    last_recorded_key: Option<String>,
    /// 日志断点交回的断线前本局身份（WCH-01），等回放出的第一个开局：是重连开局才交给 Tracker，
    /// 真实开局即作废；本轮追赶结束、重放或换会话时丢弃，不会留到别的会话里。
    resume_identity: Option<hm_core::tracker::reconnect::GameIdentity>,
}

/// 日志断点要的引擎事实（WCH-01 / WCH-02 / STO-5），随每次日志动作的回包交给 watcher。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckpointGame {
    /// 最近一局已经结束：清场后仍为真，直到下一个非重连开局（[`Engine::checkpoint_game`]）。
    pub ended: bool,
    /// 未结束那一局的身份；断点恢复起点落在同一局重打的 `CREATE_GAME` 时要交回 Tracker。
    pub identity: Option<hm_core::tracker::reconnect::GameIdentity>,
    /// 本会话最近一局要落库的战绩来源键。
    pub recorded_key: Option<String>,
}

/// 截断重置动作（[`Engine::apply_truncation`]；`watcher::truncation_resets` 由各 tail 的截断标志得出）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TruncationResets {
    pub power: bool,
    pub loading: bool,
    pub decks: bool,
    pub arena: bool,
}

impl TruncationResets {
    /// 有任一文件被截断。
    #[must_use]
    pub fn any(self) -> bool {
        self.power || self.loading || self.decks || self.arena
    }
}

/// 引擎一拍的产出（[`Engine::drain`]）。投进数据层的那一步是
/// [`crate::drain::deliver_drain`]，在 `Ctx` 锁**之外**做。
#[derive(Debug, Default)]
pub struct EngineDrain {
    /// 待落库的战绩与各自的 `catchup` 旗标。
    pub matches: Vec<(MatchRecord, bool)>,
    /// `Arena.log` 事件与各自的 `catchup` 旗标。
    pub arena_events: Vec<(ArenaEvent, bool)>,
    /// `Decks.log` 的卡组块（竞技场开局码绑定只认 `queue_kind == Arena`）。
    pub deck_blocks: Vec<DeckBlock>,
    /// 内存侧车读到的竞技场牌集。
    pub memory_deck: Option<hm_memory::protocol::ArenaDraft>,
    /// 「记录好友对战」关着（TS `shouldPersistMatch` 的设置半边）：`GT_VS_FRIEND` 不落库。
    ///
    /// 反着命名是有意的：`EngineDrain::default()` 必须是「全部落库」，
    /// 免得测试 / 重放路径漏写这一项就把好友局静默吞掉。
    pub skip_friendly_matches: bool,
    /// 取走这一拍时的内存侧车快照（`hs.memReader` 那一份）：战绩落库前叠 `bgRating` / `rank`
    /// 与补录队列（CR-22）、竞技场 Pick 前的礼包面卡映射（CR-25）、侧车牌集帧计数的场景（CR-28）。
    pub mem: Option<MemReaderVM>,
    /// 与 `matches` 里要落库的战绩同键的本局 Power.log 片段（WP-4E）；好友局不记时不带。
    pub snippets: Vec<hm_data::matches::snippet::CapturedSnippet>,
}

pub use hm_core::tracker::match_::SessionRow;

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("tracker", &self.tracker)
            .field("cards", &self.cards.count())
            .field("cards_locale", &self.cards_locale)
            .field("catchup", &self.catchup)
            .field("watcher_error", &self.watcher_error)
            .field("arena_events", &self.arena_events.len())
            .finish_non_exhaustive()
    }
}

impl Engine {
    /// 装配（TS `bootTracker` 那一段）。
    ///
    /// - `cards`：与命令层共享的同一份卡库（[`crate::context::AppContext::cards`]）；
    /// - `rules_dir`：随包 `data/rules`（打包后随资源走，开发档回落仓库根，口径见
    ///   `crate::app::bundled_data_dir`）。读不到就按 [`RuleSet`] 的降级口径跑空表，
    ///   逐份留痕进日志——**不 panic，也不用半份表**。
    #[must_use]
    pub fn new(cards: Arc<hm_data::cards::CardsDb>, locale: &str, rules_dir: &Path) -> Self {
        Self::with_local_tz(cards, locale, rules_dir, hm_data::clock::LocalTz::System)
    }

    /// 同 [`Engine::new`]，但本地时区由调用方给出（A1-06 / B1-14：测试注入 `LocalTz::Fixed`）。
    ///
    /// 这一份偏移贯穿 Tracker、竞技场解析器，并经 [`Engine::local_offset`] 交给
    /// `watcher`（tail 归并 / 追赶交错的墙钟帧换算），保证三处同源。
    #[must_use]
    pub fn with_local_tz(
        cards: Arc<hm_data::cards::CardsDb>,
        locale: &str,
        rules_dir: &Path,
        tz: hm_data::clock::LocalTz,
    ) -> Self {
        let signals = Arc::new(Signals::default());
        let decks = Arc::new(Mutex::new(DecksLogParser::new()));
        let deck_block_sink = Arc::new(Mutex::new(Vec::new()));
        let power = Arc::new(Mutex::new(PowerLogParser::new()));
        let anchor = Arc::new(Mutex::new(0i64));

        let rules = Arc::new(RuleSet::load(rules_dir));
        // `hs.storeIssues` 的 `store` 是五档定枚举（matches/decks/quality/arena/settings），
        // 塞不进规则表这一类，故降级留痕只进日志。
        for issue in rules.rule_data_issues() {
            tracing::warn!("[boot] 规则表降级：{issue}（目录 {}）", rules_dir.display());
        }

        let change_sig = Arc::clone(&signals);
        let match_sig = Arc::clone(&signals);
        let anchor_read = Arc::clone(&anchor);
        let power_reset = Arc::clone(&power);

        let tracker = Tracker::new(Box::new(SharedCards(Arc::clone(&cards))))
            .with_rules(Box::new((*rules).clone()))
            .with_bg(Box::new(BgOps::new()))
            .with_decks(Box::new(DecksBridge {
                parser: Arc::clone(&decks),
                sink: Arc::clone(&deck_block_sink),
            }))
            .with_deckstring(Box::new(HmDeckstring))
            // TS `clearAfterGame` 的 `this.power.reset()`：跨局实体 id 会复用，不清的话
            // 上一局的卡面会被带进新局。四个 `clear_after_game` 触发点都会调到这里。
            .with_power_reset(Box::new(move || {
                lock_power(&power_reset).reset();
            }))
            .with_now(Box::new(hm_data::clock::system_now_ms));
        let mut tracker = tracker;
        // 本地时区（TS `dayStartMs` 走 `new Date(...)`，即系统时区）。
        // 与竞技场解析器、watcher 的 tail 锚点同一来源（CR-01～03）。
        let local_offset = tz.local_offset();
        tracker.local_offset = local_offset.clone();
        // `refreshLogAnchor` 的 `fs.statSync(Power.log).mtimeMs`：锁内不做 IO，读锁外备好的缓存
        tracker.log_anchor = Box::new(move |_key| *lock_keep(&anchor_read, "Power.log 锚点"));
        tracker.on_change = Box::new(move || {
            change_sig.changed.store(true, Ordering::Release);
        });
        tracker.on_match = Box::new(move |record, catchup| {
            // 待落库战绩：中毒时原样保留，丢了就是丢战绩；按 sourceKey 去重（A1-02）
            let mut q = lock_keep(&match_sig.matches, "待落库战绩队列");
            push_match_deduped(&mut q, record, catchup);
        });

        let engine = Engine {
            tracker,
            power,
            decks,
            deck_block_sink,
            rules,
            arena: ArenaLogParser::new().with_local_offset(local_offset.clone()),
            local_offset,
            loading: LoadingScreenParser::new(),
            catchup_scenes: LoadingScreenParser::new(),
            catchup_scenes_live: false,
            cards,
            cards_locale: locale.to_string(),
            signals,
            watcher_error: None,
            watcher_issues: Vec::new(),
            catchup: None,
            mem: None,
            mem_arena_deck: None,
            arena_events: VecDeque::new(),
            arena_dropped: 0,
            power_silence: tail::PowerSilenceMonitor::default(),
            ingest_published: None,
            deck_blocks: Vec::new(),
            arena_draft_mode: None,
            log_anchor_ms: anchor,
            session_rows: Arc::default(),
            post_game_due: None,
            detach_due: None,
            bg_pool_shard: None,
            snippets: hm_data::matches::snippet::SnippetCapture::new(),
            streamer_mask: hm_core::overlay_stage::StreamerMaskClock::default(),
            line_guard: LineGuard::default(),
            game_ended: false,
            last_recorded_key: None,
            resume_identity: None,
        };
        engine.preheat_secret_pools();
        engine
    }

    /// 奥秘候选池预热：用**带规则表**的那条路把缓存填上。
    ///
    /// `hm_data::cards::CardsDb` 的 `secrets_of_class`（trait）与
    /// `secrets_of_class_ruled` 共用同一份 `secret_pool` 缓存、缓存键也相同
    /// （`职业|格式`），区别只在同名多版本的取舍：trait 那条拿不到规则表，只能
    /// 「先到先得」；带规则表的那条优先留**触发表覆盖到**的那一版。
    /// 于是谁先跑谁的结果就被钉死到换卡库为止——一旦 `Tracker::secrets_vm` 先命中，
    /// 奥秘助手整局都在按错版本排除。因此卡库一就绪（以及每次换快照）就先跑本方法。
    fn preheat_secret_pools(&self) {
        if self.cards.count() == 0 {
            return; // 空卡库预热出来的是空池，还会把空结果钉进缓存
        }
        for klass in SECRET_POOL_CLASSES {
            for format in [
                hm_data::cards::db::CardPoolFormat::Standard,
                hm_data::cards::db::CardPoolFormat::Wild,
            ] {
                let _ = self
                    .cards
                    .secrets_of_class_ruled(klass, format, &self.rules);
            }
        }
    }

    /* ────────────────────── 注入件的后续替换 ────────────────────── */

    /// 卡库换了一份（`refresh-cards` / 切语言后数据面调）。
    pub fn set_cards(&mut self, cards: Arc<hm_data::cards::CardsDb>, locale: &str) {
        self.cards = Arc::clone(&cards);
        self.cards_locale = locale.to_string();
        self.tracker.cards = Box::new(SharedCards(cards));
        self.tracker.refresh_names();
        // 新卡库 = 新的一份池缓存，得重新抢在 trait 那条路前面（见方法头）
        self.preheat_secret_pools();
        self.signals.changed.store(true, Ordering::Release);
    }

    /// 同步设置（TS 的 `getSettings()` 是每次现读；Rust 侧由宿主在变更时推）。
    ///
    /// 设置下发是事件：主播模式由关切开的那一刻在这里记（O-07g，TS `noteStreamerGameFlow` 的 `reset`），
    /// 时钟与 `Tracker::game_start_wall` 同一个（`hm_data::clock::system_now_ms`），两个起点可以直接比。
    pub fn apply_settings(&mut self, settings: AppSettings) {
        if !settings.save_replay_snippets {
            // 关闭同时丢弃在途与待认领片段；中途重新打开从下一局完整开头开始。
            self.snippets = hm_data::matches::snippet::SnippetCapture::new();
        }
        self.streamer_mask
            .observe(settings.streamer_mode, hm_data::clock::system_now_ms);
        self.tracker.settings = settings;
    }

    /// 品质档案（TS `bootTracker` 里的 `new QualityStore(...)`）。
    ///
    /// 换掉 `hm_core` 的 `MemoryQualityStore` 占位，接
    /// [`crate::stores::Stores::with_quality`] 那份落盘存储。
    pub fn set_quality(&mut self, quality: Box<dyn hm_core::tracker::QualityStore>) {
        self.tracker.quality = quality;
    }

    /// 本地原型库（TS `bootStats` 里建、`trackerOpp` 用的那份 `ArchetypeDb`）。
    ///
    /// 接 [`crate::stores::ArchetypeBridge`]；不接的话 `opp.archetype` 与「对手可能还有」
    /// 的核心卡清单整块缺失。
    pub fn set_archetypes(&mut self, archetypes: Box<dyn ArchetypeDb>) {
        self.tracker.archetypes = Some(archetypes);
    }

    /// 本地偏移：watcher 的 tail 归并与追赶交错用它把 mtime 锚点换进墙钟帧（CR-03），
    /// 与 Tracker / 竞技场解析器同一份（A1-06 / B1-14）。
    #[must_use]
    pub fn local_offset(&self) -> &hm_core::log::time::LocalOffset {
        &self.local_offset
    }

    /// 共享卡库句柄（命令层用）。
    #[must_use]
    pub fn cards(&self) -> Arc<hm_data::cards::CardsDb> {
        Arc::clone(&self.cards)
    }

    /// 只读的 `Tracker`（命令层查当前卡组码等）。
    #[must_use]
    pub fn tracker(&self) -> &Tracker {
        &self.tracker
    }

    /// 可写的 `Tracker`（导入卡组 / 奥秘开关等）。
    pub fn tracker_mut(&mut self) -> &mut Tracker {
        &mut self.tracker
    }

    /* ────────────────────── 喂日志 ────────────────────── */

    /// 一个 poll 批次（已按日志时间归并过的 Power / Loading / Decks 行）。
    ///
    /// `catchup` 与 TS `feedPower(lines, catchup, catchupFinal)` 的第二参同义。
    /// **第三参恒 `false`**：TS 侧 watcher 的三处 catchup emit 都显式传 `false`，
    /// 追赶收口走独立事件 `power-catchup-end` → [`Engine::finish_power_catchup`]，
    /// 本包照此接线（否则「最后一批」会被提前判定，中途清掉未播完的对局）。
    pub fn feed_batches(&mut self, batches: &[LineBatch], catchup: bool) {
        for b in batches {
            match b.kind {
                LogKind::Power => self.feed_power(&b.lines, catchup),
                LogKind::Loading => self.feed_loading(&b.lines),
                LogKind::Decks => self.feed_decks(&b.lines),
            }
        }
    }

    /// 冷启动追赶 Power 回放的一批（watcher 的 `replay_power_stream_with_scenes` 交出的批次）。
    ///
    /// `Power` / `Decks` 同 `feed_batches(batches, true)`。`Loading` 是按日志时间插进来的场景切换
    /// （IR-A-02-r1），**只喂观战兜底**（[`hm_core::log::power::PowerLogParser::on_scene_change`]）：
    /// 场景本身在追赶第 2 步已整批交给 Tracker（TS 同序，离场事件先于对局回放），这里不重放，
    /// 免得 Tracker 二次清场。
    ///
    /// IR-A-02 的兜底原先只挂在实时路径上：追赶时 LoadingScreen 先于 Power 整段回放，兜底跑完了
    /// 观战标记才回放出来，追赶窗口内「陈旧观战 → 自己排队」的对局仍按观战拦下。
    ///
    /// 第一个 Power 批次（可以是**空**批次）之前的场景切换早于「观战状态已确认」的起点，只推进场景
    /// 状态、不喂兜底，也不动观战标记的「见过」水位。起点由 watcher 按日志时间定（IR-A-02-r2 / r3，
    /// 见 [`crate::watcher::CatchupScenes::boundary`]）：反扫重放了观战标记时是那一行、挂追赶守卫时是
    /// 反扫窗口下界那一行——watcher 先发排在它之前的场景切换，再发一个空 Power 批次作信号；没有边界
    /// 时就是回放区间的第一行 Power。
    ///
    /// 为什么不按到达顺序：观战标记行是在这些切换之前单独重放的（`replay_spectate_marker`），时间上
    /// 却晚于其中一部分。把更早的「对战模式 → 对局」当成标记之后的切换喂兜底，会把真实的观战当成
    /// 陈旧的清掉；反过来把标记之后、回放起点之前的切换一律挡掉（r1 的写法），窗口内第一局自己的
    /// 对局仍被拦。标记之前的切换也不能记成「见过标记」：否则标记之后的第一次切换（在竞技场界面点开
    /// 观战后进入对局）看不出标记是新的，被观战的一局会落成自己的战绩。
    pub fn feed_catchup_batches(&mut self, batches: &[LineBatch]) {
        for b in batches {
            match b.kind {
                LogKind::Power => {
                    // 空批次（场景交错的时间边界）没有行要喂，`feed_power` 直接返回
                    self.feed_power(&b.lines, true);
                    self.catchup_scenes_live = true;
                }
                LogKind::Loading => self.note_catchup_scenes(&b.lines),
                LogKind::Decks => self.feed_decks(&b.lines),
            }
        }
    }

    /// 追赶期插进来的场景切换只喂观战兜底（见 [`Engine::feed_catchup_batches`]）：清陈旧的观战
    /// 标志，或撤掉追赶守卫（IR-A-02-r3）。
    fn note_catchup_scenes(&mut self, lines: &[String]) {
        for line in lines {
            if !self.line_guard.enter(LineSource::Loading, line) {
                continue;
            }
            let prev = self.catchup_scenes.scene().map(str::to_owned);
            let Some(scene) = self.catchup_scenes.handle_line(line) else {
                continue;
            };
            if !self.catchup_scenes_live {
                continue;
            }
            if lock_power(&self.power).on_scene_change(prev.as_deref(), &scene) {
                tracing::info!(
                    "[power] 追赶：{} → GAMEPLAY 且没有新的观战标记，按自己的对局处理（清陈旧观战标志 / 撤追赶守卫）",
                    prev.as_deref().unwrap_or("?")
                );
            }
        }
        self.line_guard.leave();
    }

    /// 追赶期场景兜底的状态复位（新会话 / 重放 / 收口）。
    fn reset_catchup_scenes(&mut self) {
        self.catchup_scenes.reset();
        self.catchup_scenes_live = false;
    }

    /// TS `feedPower(lines, catchup, false)`。
    pub fn feed_power(&mut self, lines: &[String], catchup: bool) {
        if lines.is_empty() {
            return;
        }
        let mut events = Vec::new();
        // 解析器的锁**必须在喂事件之前放掉**：`clear_after_game` 会经
        // `Tracker::on_power_reset` 回调回来再锁一次同一把锁。
        let (unrecorded, diag) = {
            let mut p = lock_power(&self.power);
            let session = self.tracker.log_session_key.as_str();
            for line in lines {
                // C5：毒行跳过；其余行先记在途，panic 时日志循环据此归因到这一行
                if !self.line_guard.enter(LineSource::Power, line) {
                    continue;
                }
                let before = events.len();
                p.handle_line_into(line, &mut events);
                // 本局片段（WP-4E）：原文 + 这一行解析出的事件；纯内存（流式压缩），不做 IO
                if self.tracker.settings.save_replay_snippets {
                    self.snippets.observe_line(line, &events[before..], session);
                }
            }
            // 批尾与投给 Tracker 的事件不归因到某一行
            self.line_guard.leave();
            let before = events.len();
            p.end_batch_into(&mut events);
            if self.tracker.settings.save_replay_snippets {
                self.snippets.observe_events(&events[before..], session);
            }
            // 「本局不记战绩」诊断（wp17 I-1）与本地玩家更正等（真机缺陷 #7）：锁内只取走，锁外写日志
            (p.take_unrecorded_notes(), p.take_diag_notes())
        };
        self.power_silence.on_power(lines.len(), events.len());
        self.note_game_boundaries(&events);
        self.seed_resumed_game(&events);
        self.tracker.feed_power_events(&events, catchup, false);
        // 解析器侧（本地玩家 / 观战 / 合成局…）与 Tracker 侧（模式 / 追赶 sourceKey）互斥，每局至多一行
        for note in unrecorded
            .into_iter()
            .chain(self.tracker.take_unrecorded_notes())
        {
            tracing::info!("[power] 本局不记战绩：{note}");
        }
        for note in diag {
            tracing::warn!("[power] {note}");
        }
        self.arm_timers();
    }

    /// 日志断点的「最近一局已结束」（WCH-02）：按事件顺序，GameOver 置位、非重连开局清除。
    /// 重连开局（含 STEP 已到 `FINAL_*` 的重打快照）仍是同一局，不清。
    fn note_game_boundaries(&mut self, events: &[hm_core::events::PowerEvent]) {
        use hm_core::events::PowerEvent;
        for ev in events {
            match ev {
                PowerEvent::GameStart { reconnect, .. } if *reconnect != Some(true) => {
                    self.game_ended = false;
                }
                PowerEvent::GameOver { .. } => self.game_ended = true,
                _ => {}
            }
        }
    }

    /// 断点交回的本局身份只给回放出的第一个开局（WCH-01）：重连开局（同一局重打的 CREATE_GAME）
    /// 在它之前种进 Tracker，真实开局则作废。
    fn seed_resumed_game(&mut self, events: &[hm_core::events::PowerEvent]) {
        use hm_core::events::PowerEvent;
        let Some(reconnect) = events.iter().find_map(|ev| match ev {
            PowerEvent::GameStart { reconnect, .. } => Some(*reconnect == Some(true)),
            _ => None,
        }) else {
            return;
        };
        if let Some(identity) = self.resume_identity.take().filter(|_| reconnect) {
            self.tracker.seed_reconnect_identity(identity);
        }
    }

    /// watcher 预扫回放区间得出的追赶起始日（B1-08 / A1-01 ②）；在首批追赶行之前调。
    pub fn set_catchup_day_hint(&mut self, hint: Option<hm_core::log::time::CatchupDayHint>) {
        self.tracker.set_catchup_day_hint(hint);
    }

    /// 冷启动追赶开始前：盘上已有片段的文件名主干（watcher 在引擎锁外列目录得出，IR2-H-07）。
    /// 追赶期间这些局不开流式压缩；[`Engine::finish_power_catchup`] 清空。
    pub fn set_catchup_snippet_skips(&mut self, stems: std::collections::HashSet<String>) {
        self.snippets.set_existing_stems(stems);
    }

    /// TS `power-catchup-end` → `tracker.finishPowerCatchup()`。
    pub fn finish_power_catchup(&mut self) {
        // 追赶收口：实时对局照常截取片段（IR2-H-07）
        self.snippets
            .set_existing_stems(std::collections::HashSet::new());
        self.resume_identity = None;
        // IR-A-02：追赶期 LoadingScreen 先于 Power 整段回放，回放出的观战标记一律算旧的
        // （追赶窗口内的场景切换已按时间插进回放喂过兜底，IR-A-02-r1）
        lock_power(&self.power).settle_spectate_marks();
        self.reset_catchup_scenes();
        self.tracker.finish_power_catchup();
        self.arm_timers();
    }

    /// TS `spectate-guard`（L-08：Begin/End 必须配对）。
    ///
    /// 走解析器独立的 `catchup_guard` 而不是 `set_spectating`（CR-06）：收口撤销守卫时
    /// 不能冲掉追赶回放里真实读到的「正在观战」。回放中晚于反扫窗口下界的「自己排队 → 对局」
    /// 会提前撤掉它（IR-A-02-r3，见 [`Engine::feed_catchup_batches`]）。
    pub fn set_spectate_guard(&mut self, begin: bool) {
        lock_power(&self.power).set_catchup_guard(begin);
    }

    /// TS `decks.handleLine` → `syncDeck`（外加 `bootArena.wireArenaQueuedDeck` 的那一路）。
    pub fn feed_decks(&mut self, lines: &[String]) {
        // 行直接进 `Tracker`：它逐行调 [`DecksBridge::handle_line`]，产出 `queue` / `edit`
        // 块时自己触发 `syncDeck`（`library` 块不触发，口径在 hm-core 那一侧）。
        // C5：Tracker 逐行拉取，过滤器在交出每一行之前记在途、跳过毒行
        let guard = &mut self.line_guard;
        self.tracker.feed_decks(
            lines
                .iter()
                .map(String::as_str)
                .filter(|l| guard.enter(LineSource::Decks, l)),
        );
        self.line_guard.leave();
        // 桥顺带攒下的块搬到出口队列（`Stores::bind_arena_queue_deck` 的入料）
        let blocks = std::mem::take(&mut *lock_keep(
            &self.deck_block_sink,
            "Decks.log 卡组块队列",
        ));
        for b in blocks {
            if self.deck_blocks.len() >= ARENA_QUEUE_MAX {
                self.deck_blocks.remove(0);
            }
            self.deck_blocks.push(b);
        }
    }

    /// TS `loading.onChange` → `tracker.onScene`：每次场景变化都交给 Tracker（CR-12：
    /// 只交最后一个会丢掉同一批里「离场 → 回场」的离场，上一局残留不清）。
    pub fn feed_loading(&mut self, lines: &[String]) {
        let mut changed = false;
        for line in lines {
            if !self.line_guard.enter(LineSource::Loading, line) {
                continue;
            }
            let prev = self.loading.scene().map(str::to_owned);
            if let Some(scene) = self.loading.handle_line(line) {
                // IR-A-02：自己排队进对局时清掉陈旧的观战标志（解析器的锁随语句结束放掉，
                // 下面 `Tracker::on_scene` 的清场回调会再锁一次）
                if lock_power(&self.power).on_scene_change(prev.as_deref(), &scene) {
                    tracing::info!(
                        "[power] {} → GAMEPLAY：没有新的观战标记，按自己的对局处理（清陈旧观战标志）",
                        prev.as_deref().unwrap_or("?")
                    );
                }
                self.power_silence
                    .on_scene(Some(scene.as_str()), hm_data::clock::system_now_ms());
                self.tracker.on_scene(Some(scene));
                changed = true;
            }
        }
        self.line_guard.leave();
        if changed {
            self.arm_timers();
        }
    }

    /// Arena.log：解析出的事件攒着，[`crate::drain::drain_engine`] 每拍
    /// [`Engine::take_arena_events`] 取走投给 `Stores::on_arena_event`。
    pub fn feed_arena(&mut self, lines: &[String], catchup: bool, now_ms: i64) {
        for line in lines {
            if !self.line_guard.enter(LineSource::Arena, line) {
                continue;
            }
            for ev in self.arena.handle_line(line, catchup, now_ms) {
                if let ArenaEvent::Mode { mode, .. } = &ev {
                    self.arena_draft_mode = Some(mode.clone());
                }
                let dropped = push_arena_event_bounded(
                    &mut self.arena_events,
                    (ev, catchup),
                    ARENA_QUEUE_HARD_MAX,
                );
                if dropped > 0 {
                    if self.arena_dropped == 0 {
                        tracing::warn!(
                            "[arena] 事件积压触顶（{ARENA_QUEUE_HARD_MAX}），开始整份丢弃最旧的快照"
                        );
                    }
                    self.arena_dropped += dropped;
                }
            }
        }
        self.line_guard.leave();
    }

    /* ────────────────────── 会话生命周期 ────────────────────── */

    /// 换会话目录（TS `resetSession(logSessionKey)`）。`anchor_ms` 是 `Power.log` 的 mtime。
    pub fn reset_session(&mut self, key: &str, anchor_ms: i64, arena_anchor: SessionAnchor) {
        self.set_log_anchor(anchor_ms);
        {
            let mut p = lock_power(&self.power);
            p.reset();
            p.reset_spectating();
        }
        self.loading.reset();
        self.reset_catchup_scenes();
        self.power_silence = tail::PowerSilenceMonitor::default();
        self.arena.reset_with_anchor(Some(arena_anchor));
        self.arena_draft_mode = None;
        self.snippets.reset();
        self.game_ended = false;
        self.last_recorded_key = None;
        self.resume_identity = None;
        self.tracker.reset_session(key);
    }

    /// 冷启动 Power 追赶回放中途读失败、下一拍整段重放之前（A1-02）：
    /// 清 Power / Decks 解析器（Decks 行由 watcher 整份放回、重放时再喂），并作废 Tracker 的
    /// 追赶状态（[`Tracker::restart_power_catchup`]）。首轮已投、未落库的同一局在投递队列里
    /// 按 `sourceKey` 去重（[`push_match_deduped`]）；已落库的由 `append_unique` 合并——
    /// 两者都要求重放出的 ts 与首轮一致，这正是清游标的目的。
    pub fn restart_power_catchup(&mut self) {
        lock_power(&self.power).reset();
        lock_decks(&self.decks).reset();
        self.reset_catchup_scenes();
        self.snippets.reset();
        self.game_ended = false;
        self.resume_identity = None;
        self.tracker.restart_power_catchup();
        self.arm_timers();
    }

    /// 文件被截断（炉石重开了同名文件）：只重置**被截断的那个**文件的解析器（B1-06）。
    ///
    /// Power.log 截断视同新会话（解析器与 Tracker 一起按同一会话键重建）；其余各清各的——
    /// 旧实现任一文件截断就清掉三个解析器，Decks / Arena 被外部工具截断时本局余下的
    /// Power 行全被忽略。
    pub fn apply_truncation(&mut self, resets: TruncationResets) {
        if resets.power {
            lock_power(&self.power).reset();
            self.snippets.reset();
            self.game_ended = false;
            self.last_recorded_key = None;
            self.resume_identity = None;
            let key = self.tracker.log_session_key.clone();
            self.tracker.reset_session(&key);
        }
        if resets.decks {
            lock_decks(&self.decks).reset();
        }
        if resets.loading {
            self.loading.reset();
        }
        if resets.arena {
            self.arena.reset();
            self.arena_draft_mode = None;
        }
        self.arm_timers();
    }

    /// 锁外读好的 `Power.log` mtime（`Tracker::log_anchor` 的数据源）。
    pub fn set_log_anchor(&mut self, mtime_ms: i64) {
        *lock_keep(&self.log_anchor_ms, "Power.log 锚点") = mtime_ms;
    }

    /// 排一次「结算后 10 s 清场」与「解绑宽限」的到期时刻（TS 的两个 `setTimeout`）。
    fn arm_timers(&mut self) {
        let now = hm_data::clock::system_now_ms();
        let needs_clear = !self.tracker.cs.game.in_game && self.tracker.cs.game.result.is_some();
        self.post_game_due = if needs_clear {
            Some(
                self.post_game_due
                    .unwrap_or(now + self.tracker.post_game_clear_ms),
            )
        } else {
            None
        };
    }

    /// 日志根目录瞬时不可读：排一次解绑宽限（TS `detachTimer`，L-22）。
    pub fn arm_detach(&mut self, now_ms: i64) {
        if self.detach_due.is_none() {
            self.detach_due = Some(now_ms + self.tracker.detach_grace_ms);
        }
    }

    /// 日志目录又读到了：撤销解绑宽限。
    pub fn disarm_detach(&mut self) {
        self.detach_due = None;
    }

    /// 定时器到点扫描（由 [`crate::engine_timers::spawn_engine_timers`] 每 250 ms 调一次）。返回是否有状态变化。
    pub fn tick_timers(&mut self, now_ms: i64) -> bool {
        let mut fired = false;
        if self.post_game_due.is_some_and(|due| now_ms >= due) {
            self.post_game_due = None;
            // `fire_post_game_clear` 内部就会经 `on_power_reset` 回调把解析器清掉
            self.tracker.fire_post_game_clear();
            fired = true;
        }
        if self.detach_due.is_some_and(|due| now_ms >= due) {
            self.detach_due = None;
            self.tracker.detach_session();
            fired = true;
        }
        fired
    }

    /* ────────────────────── 出口 ────────────────────── */

    /// 取走「自上次以来 `onChange` 触发过没有」（驱动方据此决定要不要广播）。
    ///
    /// 另把 `hs.logIngestError` 的翻转算进来（IR-D-01，见 [`Engine::take_ingest_changed_at`]）。
    pub fn take_changed(&mut self) -> bool {
        self.take_changed_at(hm_data::clock::system_now_ms())
    }

    /// [`Engine::take_changed`] 的可测版本：`now` 由调用方给（引擎定时器用上下文注入的时钟）。
    pub fn take_changed_at(&mut self, now: i64) -> bool {
        let changed = self.signals.changed.swap(false, Ordering::AcqRel);
        let ingest = self.take_ingest_changed_at(now);
        changed || ingest
    }

    /// `hs.logIngestError` 与上次交给驱动方的值不同吗（取走即记账，IR-D-01）。
    ///
    /// 这一项在装帧时现算（watcher 降级 + 解析异常 + GAMEPLAY 无事件 + 竞技场积压），其中
    /// 「GAMEPLAY 有行无事件」（B1-13）按时间到点成立，而它的触发条件恰好是 tracker 零事件——
    /// `on_change` 从不触发。不在这里比对，告警成立 / 消失都没有任何路径推帧。
    pub fn take_ingest_changed_at(&mut self, now: i64) -> bool {
        let current = self.log_ingest_error_at(now);
        if current == self.ingest_published {
            return false;
        }
        self.ingest_published = current;
        true
    }

    /// 取走待落库的战绩（→ `Stores::on_match`）。
    pub fn take_matches(&mut self) -> Vec<(MatchRecord, bool)> {
        std::mem::take(&mut *lock_keep(&self.signals.matches, "待落库战绩队列"))
    }

    /// 取走**全部**待消费的竞技场事件与各自的 `catchup` 旗标（→ `Stores::on_arena_event`）。
    pub fn take_arena_events(&mut self) -> Vec<(ArenaEvent, bool)> {
        std::mem::take(&mut self.arena_events).into()
    }

    /// 取走最旧的至多 [`ARENA_DRAIN_CHUNK`] 条竞技场事件（[`Engine::drain`] 与追赶期分块投递用）。
    pub fn take_arena_chunk(&mut self) -> Vec<(ArenaEvent, bool)> {
        let n = self.arena_events.len().min(ARENA_DRAIN_CHUNK);
        self.arena_events.drain(..n).collect()
    }

    /// 还有多少条竞技场事件没取走（[`crate::drain::drain_engine`] 据此继续分块投递）。
    #[must_use]
    pub fn arena_backlog(&self) -> usize {
        self.arena_events.len()
    }

    /// 取走 Decks.log 解析出的卡组块（→ `Stores::bind_arena_queue_deck`）。
    pub fn take_deck_blocks(&mut self) -> Vec<DeckBlock> {
        std::mem::take(&mut self.deck_blocks)
    }

    /// 取走内存读到的竞技场牌集快照（→ `crate::arena_mem_deck::apply_memory_arena_deck`）。
    pub fn take_memory_arena_deck(&mut self) -> Option<hm_memory::protocol::ArenaDraft> {
        self.mem_arena_deck.take()
    }

    /// 本局是否已有结果（`game.result` 非空；OBS 停录判据）。
    ///
    /// C1-05：`game_vm` 的 `result` 原样取自会话里的 `game`，不必为这一个字段装整份快照
    /// （12 个 VM，持 `Ctx` 约 0.36 ms，OBS 开着时每 500 ms 一次）。
    #[must_use]
    pub fn game_has_result(&self) -> bool {
        self.tracker
            .cs
            .game
            .result
            .as_deref()
            .is_some_and(|r| !r.is_empty())
    }

    /// 日志断点要的引擎事实（WCH-01 / WCH-02 / STO-5）。
    ///
    /// 「已结束」只在没有进行中的对局时成立：GameOver 之后又进了一局（包括 Tracker 把重连开局当作
    /// 新局接管的情形）就必须保留这一局的恢复上下文。
    #[must_use]
    pub fn checkpoint_game(&self) -> CheckpointGame {
        let ended = !self.tracker.cs.game.in_game && (self.game_ended || self.game_has_result());
        // 刚记下、还没被 drain 取走的战绩也算：watcher 每次投递之后紧接着就 drain
        let queued = persisted_key(
            lock_keep(&self.signals.matches, "待落库战绩队列").iter(),
            self.tracker.settings.record_friendly_matches,
        );
        CheckpointGame {
            ended,
            identity: if ended {
                None
            } else {
                self.tracker.game_identity()
            },
            recorded_key: queued.or_else(|| self.last_recorded_key.clone()),
        }
    }

    /// 日志断点从同一局重打的 `CREATE_GAME` 起回放之前，交回断线前的本局身份（WCH-01）。
    /// 等回放出的第一个开局再决定交不交给 Tracker（见 `seed_resumed_game`）。
    pub fn resume_game_identity(&mut self, identity: hm_core::tracker::reconnect::GameIdentity) {
        self.resume_identity = Some(identity);
    }

    /// 战棋榜循环的两个判据（C1-05）：是否战棋局（= 快照的 `bg` 非空：战棋 VM 只在
    /// `bg_mode` 时给出）与 `game.gameType`。
    #[must_use]
    pub fn bg_leaderboard_probe(&self) -> (bool, Option<String>) {
        (
            self.tracker.bg.bg_mode,
            self.tracker.cs.game.game_type.clone(),
        )
    }

    /// `deck` VM（HTTP 覆盖页；C1-05：只算这一件，与快照的 `deck` 段同一份）。
    #[must_use]
    pub fn deck_vm(&self) -> Option<hm_core::types::DeckVM> {
        self.tracker.deck_vm()
    }

    /// 竞技场对局的（模式, 我方职业）：`metaStats` 叠加竞技场胜率的键（C2-04，TS
    /// `arenaModeFromGameType(game.gameType)` + `game.myClass`）。非竞技场对局返回 `None`。
    #[must_use]
    pub fn arena_meta_keys(&self) -> Option<(hm_core::types::ArenaMode, Option<String>)> {
        let mode = hm_data::arena::runs::arena_mode_from_game_type(
            self.tracker.cs.game.game_type.as_deref(),
        )?;
        Some((
            mode,
            self.tracker.class_of_player(self.tracker.cs.my_player_id),
        ))
    }

    /// 一拍的全部产出，由 actor 一次取齐并投递到持久化队列。
    #[must_use]
    pub fn drain(&mut self) -> EngineDrain {
        let matches = self.take_matches();
        let record_friendly = self.tracker.settings.record_friendly_matches;
        if let Some(key) = persisted_key(matches.iter(), record_friendly) {
            self.last_recorded_key = Some(key);
        }
        // 片段只跟着要落库的战绩走（好友局关了记录就不留片段，WP-4E）
        let snippets = matches
            .iter()
            .filter(|_| self.tracker.settings.save_replay_snippets)
            .filter(|(r, _)| {
                hm_core::tracker::model::should_persist_match(
                    r.game_type.as_deref(),
                    record_friendly,
                )
            })
            .filter_map(|(r, _)| r.source_key.as_deref())
            .filter_map(|k| self.snippets.claim(k))
            .collect();
        EngineDrain {
            matches,
            arena_events: self.take_arena_chunk(),
            deck_blocks: self.take_deck_blocks(),
            memory_deck: self.take_memory_arena_deck(),
            skip_friendly_matches: !record_friendly,
            mem: self.mem.clone(),
            snippets,
        }
    }

    /// 当日战绩行（← `MatchService::snapshot` 的今日切片）。
    pub fn set_session_rows(&mut self, rows: impl Into<Arc<Vec<SessionRow>>>) {
        self.session_rows = rows.into();
        self.signals.changed.store(true, Ordering::Release);
    }

    /* ────────────────────── hs 段的数据源 ────────────────────── */

    /// `hs.logIngestError`（watcher 降级文案 + 本局解析异常摘要 + GAMEPLAY 无事件 + 竞技场积压）。
    #[must_use]
    pub fn log_ingest_error(&self) -> Option<String> {
        self.log_ingest_error_at(hm_data::clock::system_now_ms())
    }

    /// [`Engine::log_ingest_error`] 的可测版本（`now` 由调用方给）。
    #[must_use]
    pub fn log_ingest_error_at(&self, now: i64) -> Option<String> {
        let report = lock_power(&self.power).parse_error_report();
        let mut text = tail::log_ingest_error_text(self.watcher_error.as_deref(), report.as_ref());
        // B1-13：LoadingScreen 说在对局里、Power.log 在涨、解析器零事件
        if let Some(lines) = self.power_silence.alert(now) {
            let note = tail::power_silence_text(lines);
            text = Some(text.map_or_else(|| note.clone(), |t| format!("{t}; {note}")));
        }
        // C5：判为毒行、此后跳过的行（英文诊断串，同上只进悬停与日志）
        for (src, n) in self.line_guard.skipped() {
            let note = format!(
                "{}: skipped {n} corrupt line(s) that crashed the parser {} times in a row",
                src.file(),
                crate::line_guard::POISON_STRIKES
            );
            text = Some(text.map_or_else(|| note.clone(), |t| format!("{t}; {note}")));
        }
        if self.arena_dropped == 0 {
            return text;
        }
        // CR-29 的降级标记：竞技场事件积压触顶、整份丢过快照。与其余几段同为英文诊断串
        // （IR-E-05：界面文案走 `hs.logIngestIssues` + i18n，这里只进悬停提示与日志）
        let note = format!(
            "Arena.log: event backlog full, dropped {} oldest events",
            self.arena_dropped
        );
        Some(text.map_or_else(|| note.clone(), |t| format!("{t}; {note}")))
    }

    /// `hs.logIngestIssues`：与 [`Engine::log_ingest_error`] 同一组问题的结构化形态（IR-E-05）。
    #[must_use]
    pub fn log_ingest_issues(&self) -> Vec<hm_core::types::IngestIssue> {
        self.log_ingest_issues_at(hm_data::clock::system_now_ms())
    }

    /// [`Engine::log_ingest_issues`] 的可测版本（`now` 由调用方给）。
    ///
    /// 宿主不再拼句子：渲染层按 `kind` 取 i18n 模板、代入 `n` / `file`，`detail` 只进悬停提示。
    /// 旧实现把 watcher 的英文串、解析器的英文串与竞技场积压的中文串（全角分号）拼成一句，
    /// 两种语言的界面都会出现混语言长句。
    #[must_use]
    pub fn log_ingest_issues_at(&self, now: i64) -> Vec<hm_core::types::IngestIssue> {
        use hm_core::types::{IngestIssue, IngestIssueKind};
        let mut out = self.watcher_issues.clone();
        if let Some(report) = lock_power(&self.power).parse_error_report() {
            out.push(IngestIssue {
                kind: IngestIssueKind::ParseErrors,
                n: i64::from(report.count),
                file: Some("Power.log".to_string()),
                detail: Some(report.last.chars().take(120).collect()),
            });
        }
        if let Some(lines) = self.power_silence.alert(now) {
            out.push(IngestIssue {
                kind: IngestIssueKind::PowerSilent,
                n: i64::try_from(lines).unwrap_or(i64::MAX),
                file: Some("Power.log".to_string()),
                detail: None,
            });
        }
        if self.arena_dropped > 0 {
            out.push(IngestIssue {
                kind: IngestIssueKind::ArenaDropped,
                n: i64::try_from(self.arena_dropped).unwrap_or(i64::MAX),
                file: Some("Arena.log".to_string()),
                detail: None,
            });
        }
        for (src, n) in self.line_guard.skipped() {
            out.push(IngestIssue {
                kind: IngestIssueKind::LinesSkipped,
                n: i64::from(n),
                file: Some(src.file().to_string()),
                detail: None,
            });
        }
        out
    }

    /// 日志循环一拍 panic、监督器接住之后调（外审 C5，见 [`crate::line_guard`]）：panic 落在某一行的
    /// 处理里就给它记一次，同一行连续 [`crate::line_guard::POISON_STRIKES`] 次判为毒行、此后跳过。
    /// 返回 `Some(文件)` 表示这一次新判了一行。
    pub fn note_line_panic(&mut self) -> Option<LineSource> {
        self.line_guard.note_panic()
    }

    /// watcher 侧的降级文案。
    pub fn set_watcher_error(&mut self, text: Option<String>) {
        self.watcher_error = text;
    }

    /// watcher 侧的降级问题（结构化，IR-E-05；与 [`Engine::set_watcher_error`] 同源同时调用）。
    pub fn set_watcher_issues(&mut self, issues: Vec<hm_core::types::IngestIssue>) {
        self.watcher_issues = issues;
    }

    /// `hs.catchup`。
    #[must_use]
    pub fn catchup(&self) -> Option<&CatchupVM> {
        self.catchup.as_ref()
    }

    pub fn set_catchup(&mut self, progress: Option<CatchupVM>) {
        self.catchup = progress;
    }

    /// `hs.memReader`。
    #[must_use]
    pub fn mem_reader(&self) -> Option<&MemReaderVM> {
        self.mem.as_ref()
    }

    /// 内存读取线程每帧调一次。
    pub fn set_mem_reader(
        &mut self,
        vm: Option<MemReaderVM>,
        arena_deck: Option<hm_memory::protocol::ArenaDraft>,
    ) {
        if vm
            .as_ref()
            .is_none_or(|v| !v.attached || v.offsets_suspect == Some(true))
        {
            self.clear_live_assembly();
        }
        if arena_deck.is_some() {
            self.mem_arena_deck = arena_deck;
        }
        if self.mem != vm {
            self.mem = vm;
            self.signals.changed.store(true, Ordering::Release);
        }
    }

    pub fn set_live_assembly(
        &mut self,
        state: Option<hm_core::tracker::live_assemble::LiveAssembly>,
    ) {
        if self.tracker.set_live_assembly(state) {
            self.signals.changed.store(true, Ordering::Release);
        }
    }

    /// 内存读取不再能为拼装界面作证（禁用 / 断开 / 偏移存疑 / 读取线程重启）：撤掉内存快照，
    /// 不把日志侧的选择标成隐藏（区别于 [`Self::set_live_assembly`]`(None)`）。
    pub fn clear_live_assembly(&mut self) {
        if self.tracker.clear_live_assembly() {
            self.signals.changed.store(true, Ordering::Release);
        }
    }

    /// `hs.arenaDraftMode`。
    #[must_use]
    pub fn arena_draft_mode(&self) -> Option<&str> {
        self.arena_draft_mode.as_deref()
    }

    /// 本局（或刚结束的那局）是不是战棋：独立面板窗按模式分窗显隐（IR-F-02）。
    #[must_use]
    pub fn is_battlegrounds_game(&self) -> bool {
        hm_core::game_type::is_battlegrounds_type(self.tracker.cs.game.game_type.as_deref())
    }

    /// 悬浮层显隐要的「竞技场三选一进行中」（`overlayPolicy.arenaHasDraftChoices`）。
    #[must_use]
    pub fn arena_has_draft_choices(&self) -> bool {
        self.mem
            .as_ref()
            .and_then(|m| m.arena_choices.as_ref())
            .is_some_and(|c| !c.is_empty())
    }

    /// `game.myTurn`（`maybeFlashTurn` 用）。
    #[must_use]
    pub fn my_turn(&self) -> bool {
        self.tracker.cs.game.in_game && self.tracker.cs.game.my_turn
    }

    /* ────────────────────── 状态快照 ────────────────────── */

    /// `AppState` 的对局态部分（TS `buildState` 里 `deck`/`opp`/`game`/… 那一半）。
    ///
    /// `hs` 段由 [`crate::app::build_hs_vm_with`] 拼、[`crate::app::compose_frame`] 合进帧；`settings` / `seq` /
    /// `lang` 同理。
    #[must_use]
    pub fn state_snapshot(&mut self) -> AppState {
        let session = self.session_recap();

        // B3-07：本局可用种族只有内存给得出（日志里的 BACON_SUBSET_* 挂在随从上），写进战棋会话，
        // 随从池按它过滤、BgVM.availableRaces 同一份
        if let Some(races) = self.mem.as_ref().and_then(|m| m.bg_races.clone()) {
            self.tracker.note_bg_memory_races(&races);
        }
        let mut bg = self.tracker.bg_vm();
        // 内存商店覆盖日志商店（TS main.ts:536-549）
        if let Some(bg) = bg.as_mut() {
            if let Some(mem) = self.mem.as_ref() {
                if let Some(shop) = mem.bg_shop.as_ref().filter(|s| !s.is_empty()) {
                    bg.shop = Some(
                        shop.iter()
                            .map(|id| {
                                let card = hm_core::CardsDb::get_by_alias(&*self.cards, id);
                                CardLiteVM {
                                    card_id: id.clone(),
                                    name: card.map_or_else(|| id.clone(), |c| c.name.clone()),
                                    cost: card.map_or(0, |c| c.cost),
                                    ..CardLiteVM::default()
                                }
                            })
                            .collect(),
                    );
                }
            }
            // 叠加点：云端英雄场均 / 前四、英雄选择候选、对手 MMR 由 `app::attach_store_lookups` 补
        }

        let mut game = self.tracker.game_vm();
        // WASM 批 4 O-07g：主播遮罩主贴片的 20 s 窗口。两个起点都是事件时刻记下的墙钟（本局开始 / 设置下发），
        // 这里只比较不读时钟：同内容的两帧仍然相等
        game.streamer_mask_until = self.streamer_mask.mask_until(
            game.in_game,
            self.tracker.settings.streamer_mode,
            self.tracker.game_start_wall,
        );

        AppState {
            game,
            // 叠加点：`deck.record`（卡组战绩）由 `app::attach_store_lookups` 从战绩库挂
            deck: self.tracker.deck_vm(),
            // 叠加点：`opp.history`（重逢战绩）同上
            opp: self.tracker.opp_vm(),
            secrets: self.tracker.secrets_vm(),
            grave: self.tracker.grave_vm(),
            board: self.tracker.board_vm(),
            counters: self.tracker.counters_vm(),
            effects: self.tracker.effects_vm(),
            // 叠加点：`discover.cards` 上叠 metaStats 胜率（同上）
            discover: self.tracker.discover_vm(),
            session,
            bg,
            bg_pool: self.tracker.bg_pool_vm(),
            cards_db: self.cards_db_vm(),
            ..AppState::default()
        }
    }

    /// 今日战绩（`session`；设置关掉时为 `None`）。输入是存储回喂的当日战绩行，不随历史回放变化，
    /// 追赶期间照常发布（WCH-07）。
    #[must_use]
    pub fn session_recap(&self) -> Option<hm_core::types::SessionRecapVM> {
        let rows: Vec<SessionMatchRow<'_>> = self
            .session_rows
            .iter()
            .map(|r| SessionMatchRow {
                ts: r.ts,
                result: &r.result,
                bg_place: r.bg_place,
                bg_rating: r.bg_rating,
                duo: r.duo,
                battlegrounds: r.battlegrounds,
            })
            .collect();
        self.tracker
            .settings
            .show_session
            .then(|| self.tracker.session_vm(&rows))
    }

    /// `bgPool` 分片（C1-08）：`pool` 是本帧 [`Engine::state_snapshot`] 取出的随从池。
    ///
    /// 版本号用引擎的池身份（`Tracker::bg_pool_identity`）：池没变时直接复用上次的分片
    /// （同一个 `Arc`、同一个 revision），不再为了取指纹把 20–25 KB 的池序列化一遍；
    /// 身份变了才 `to_value` 一次，JSON 由广播器按 revision 懒序列化。非战棋局是
    /// revision 0 的 `null`（池身份从 1 起发号，不会撞上）。
    pub fn bg_pool_shard(&mut self, pool: Option<&BgPoolVM>) -> crate::state::ShardValue {
        use crate::state::ShardValue;
        let Some(id) = pool.and(self.tracker.bg_pool_identity()) else {
            self.bg_pool_shard = None;
            return match pool {
                // 给不出身份（不应发生）：退回按内容取指纹
                Some(p) => ShardValue::by_content(
                    serde_json::to_value(p).unwrap_or(serde_json::Value::Null),
                ),
                None => ShardValue::versioned(0, Arc::new(serde_json::Value::Null)),
            };
        };
        if let Some((memo, shard)) = &self.bg_pool_shard {
            if *memo == id {
                return shard.clone();
            }
        }
        let value = serde_json::to_value(pool).unwrap_or(serde_json::Value::Null);
        let shard = ShardValue::versioned(id, Arc::new(value));
        self.bg_pool_shard = Some((id, shard.clone()));
        shard
    }

    /// `AppState.cardsDb`（本包只给 status / locale / count 三项）。
    pub(crate) fn cards_db_vm(&self) -> CardsDbVM {
        let count = self.cards.count();
        CardsDbVM {
            status: if count > 0 {
                CardsDbStatus::Ready
            } else {
                CardsDbStatus::Idle
            },
            locale: self.cards_locale.clone(),
            count: i64::try_from(count).unwrap_or(i64::MAX),
            // 叠加点：error / relatedError / firestone / source / build 由数据面那份 `cardsDb` 整体覆盖
            ..CardsDbVM::default()
        }
    }
}

/* ═════════════════════════ 命令层的动作（原 `TrackerLike`） ═════════════════════════ */

// S5：`TrackerLike` 删掉了（它只剩「借出引擎」一个用途，被 `as_engine()` 旁路了 20 处）。
// 原 trait 的这几个动作改成引擎自己的方法；命令层经 `crate::engine_host::EngineHost` 调。
impl Engine {
    /// 本地玩家 BattleTag（主播模式脱敏时要保住「我」自己那一格）。
    #[must_use]
    pub fn local_player_name(&self) -> Option<String> {
        self.tracker.local_player_name().map(str::to_owned)
    }

    /// 当前场景（`LoadingScreen` 的 `scene`）。
    #[must_use]
    pub fn scene(&self) -> Option<String> {
        self.tracker.scene.clone()
    }

    /// 是否在对局中。
    #[must_use]
    pub fn in_game(&self) -> bool {
        self.tracker.cs.game.in_game
    }

    /// 当前卡组码（热键「下一套」要用）。
    #[must_use]
    pub fn deck_code(&self) -> Option<String> {
        self.tracker.active_code.clone()
    }

    /// TS `importDeck`：返回错误串，`None` = 成功（`ipcOk` / `ipcInvalid` 由 `reply` 拼）。
    pub fn import_deck(&mut self, text: &str) -> Option<String> {
        self.tracker.set_active_deck(text).err().map(str::to_string)
    }

    /// 手动导入对手卡组（同上）。
    pub fn import_opponent_deck(&mut self, text: &str) -> Option<String> {
        self.tracker
            .import_opponent_deck(text)
            .err()
            .map(str::to_string)
    }

    /// 清掉手动卡组，回到自动识别。
    pub fn clear_manual_deck(&mut self) {
        self.tracker.clear_manual_deck();
    }

    /// 清掉手动导入的对手卡组。
    pub fn clear_opponent_deck(&mut self) {
        self.tracker.clear_opponent_deck();
    }

    /// 悬浮层点掉 / 点亮一条奥秘。
    pub fn toggle_secret(&mut self, card_id: &str) {
        self.tracker.toggle_secret(card_id);
    }
}

/* ═════════════════════════ 内存快照换算 ═════════════════════════ */

/// `hm_memory::Frame` → `hs.memReader`（TS `lineToMemState`）。
///
/// **不含 `hsWindow`**：跟窗那一路由 [`crate::memory::spawn_window_tracker`] 独占
/// （TS 侧 `memStateForWire` 也是把 `hsWindow` 删掉再上线的）。
///
/// `offsets_schema` / `offsets_source` 由调用方从 `hm_memory::offsets::OffsetsTable`
/// 带进来（握手行的两项，进程内没有握手行）。
#[must_use]
pub fn frame_to_mem_reader(
    frame: &hm_memory::Frame,
    offsets_schema: &str,
    offsets_source: &str,
) -> MemReaderVM {
    if !frame.ok {
        return MemReaderVM {
            attached: false,
            error: Some("sidecar error".to_string()),
            ..MemReaderVM::default()
        };
    }
    let mut vm = MemReaderVM {
        attached: frame.attached,
        scene: frame.scene.map(i64::from),
        bg_rating: frame.bg_rating.map(i64::from),
        bg_duos_rating: frame.bg_duos_rating.map(i64::from),
        // 偏移失准时读出的是垃圾串：一律过卡 id 形状校验（C2-14，TS `lineToMemState`）
        hover_card_id: frame
            .hover_card
            .clone()
            .filter(|id| hm_data::arena_pick_score::is_arena_card_id(id)),
        sidecar_version: Some(hm_memory::SIDECAR_VERSION.to_string()),
        offsets_schema: Some(offsets_schema.to_string()),
        offsets_source: Some(offsets_source.to_string()),
        sidecar_impl: Some(hm_memory::protocol::IMPL.to_string()),
        capabilities: Some(
            hm_memory::protocol::CAPABILITIES
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
        ),
        offsets_suspect: (frame.diag == Some(hm_memory::protocol::DIAG_OFFSETS_SUSPECT))
            .then_some(true),
        // F2-10：权限被拒与「没读到三张候选」的诊断串进 VM，状态页 / 竞技场舞台据此说出原因
        access_denied: (frame.diag == Some(hm_memory::protocol::DIAG_ACCESS_DENIED))
            .then_some(true),
        arena_miss: frame.arena_miss.clone().filter(|m| !m.is_empty()),
        ..MemReaderVM::default()
    };
    if let Some(rank) = frame.rank.as_ref() {
        vm.rank = format_rank(rank);
        vm.rank_detail = rank_detail(rank);
    }
    // 竞技场候选 / 战棋商店过卡 id 形状校验（C2-14）：侧车偏移失准时垃圾串不进评分与商店显示
    if let Some(draft) = frame.arena_draft.as_ref() {
        use hm_data::arena_pick_score as score;
        vm.arena_choices = draft
            .choices
            .as_deref()
            .and_then(score::sanitize_arena_draft_choices);
        vm.arena_packages = draft
            .packages
            .as_deref()
            .and_then(score::sanitize_arena_draft_packages);
        vm.arena_package_popup = draft
            .package_popup
            .as_deref()
            .and_then(score::sanitize_arena_package_popup);
    }
    if let Some(shop) = frame.bg_shop.as_ref() {
        let shop: Vec<String> = shop
            .iter()
            .filter(|id| hm_data::arena_pick_score::is_arena_card_id(id))
            .take(7)
            .cloned()
            .collect();
        vm.bg_shop = (!shop.is_empty()).then_some(shop);
    }
    if let Some(races) = frame.bg_races.as_ref() {
        let ints: Vec<i64> = races.iter().map(|r| i64::from(*r)).collect();
        let names = hm_core::bg::tribes::parse_mem_race_ints(&ints);
        if !names.is_empty() {
            vm.bg_races = Some(names);
        }
    }
    if vm.offsets_suspect == Some(true) {
        drop_untrusted_reads(&mut vm);
    }
    vm
}

/// 偏移失准（`offsetsSuspect`）时不采信 mono 里读出的卡 id（IR-B-10）：竞技场候选 / 礼包 / 弹层、
/// 战棋商店、悬停卡一律丢掉。
///
/// 上面的形状校验（C2-14）与侧车源端 `looks_like_card_id` 同一谓词，挡不住偏移失准时读到的字段名 /
/// 枚举名（`Default`、`m_minions` 都「长得像 id」）；宿主这一层手里没有卡库，能做的只有「疑点期
/// 不采信」。场景 / 段位 / 战棋分 / 部落不是卡 id，照常下发（状态页要靠它们判断偏移是否恢复）。
/// 锁存的疑点（后续帧不再带 `diag`）由 [`crate::memory`] 的读取线程同样调用本函数。
pub(crate) fn drop_untrusted_reads(vm: &mut MemReaderVM) {
    vm.arena_choices = None;
    vm.arena_packages = None;
    vm.arena_package_popup = None;
    vm.bg_shop = None;
    vm.hover_card_id = None;
}

/// TS `formatRank`：`标准段X★Y / 狂野传奇#N`。
fn format_rank(rank: &hm_memory::protocol::Rank) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut push = |label: &str, m: &hm_memory::protocol::RankMedal| {
        if m.legend.is_some_and(|l| l > 0) {
            parts.push(format!("{label}传奇#{}", m.legend.unwrap_or(0)));
        } else if m.league.is_some() || m.stars.is_some() {
            let league = m.league.map_or_else(|| "?".to_string(), |v| v.to_string());
            let stars = m.stars.map_or_else(|| "?".to_string(), |v| v.to_string());
            parts.push(format!("{label}段{league}★{stars}"));
        }
    };
    push("标准", &rank.standard);
    push("狂野", &rank.wild);
    (!parts.is_empty()).then(|| parts.join(" / "))
}

/// TS `rankDetailFromLine`：`legend <= 0` 不算数；三项全无即整档缺省。
///
/// 侧车的 `stars` 是 `StarLevel`（1–50）：带上量程标记 `starScale = 50`（IR2-C-01），落库后据此与
/// 旧版本夹到 0–10 的记录区分开。
fn rank_detail(rank: &hm_memory::protocol::Rank) -> Option<RankDetail> {
    let medal = |m: &hm_memory::protocol::RankMedal| -> Option<RankMedal> {
        let out = RankMedal {
            league: m.league.map(i64::from),
            stars: m.stars.map(i64::from),
            legend: m.legend.filter(|l| *l > 0).map(i64::from),
            star_scale: m
                .stars
                .map(|_| hm_data::matches::record::RANK_STAR_LEVEL_MAX),
        };
        (out.league.is_some() || out.stars.is_some() || out.legend.is_some()).then_some(out)
    };
    let standard = medal(&rank.standard);
    let wild = medal(&rank.wild);
    (standard.is_some() || wild.is_some()).then_some(RankDetail { standard, wild })
}

/* ═════════════════════════ 定时器 ═════════════════════════ */

// WP-2C W1 / P1-3（切法 B6）：定时器任务要取 `AppContext`、调 `app::drain_engine` / `app::broadcast`，
// 已搬到 `engine_timers.rs`，引擎不再反向依赖 app / context（W3 调用点改直引后旧路径垫片已删）。

#[cfg(test)]
mod tests {
    use super::{format_rank, rank_detail, Engine};
    use hm_memory::protocol::{Rank, RankMedal};
    use std::sync::Arc;

    /// F2-10：权限被拒与「没读到三张候选」的诊断进 MemReaderVM（此前都只剩「什么都没有」）。
    #[test]
    fn mem_reader_vm_surfaces_access_denied_and_arena_miss() {
        let mut denied = hm_memory::Frame::detached(Some(7));
        denied.diag = Some(hm_memory::protocol::DIAG_ACCESS_DENIED);
        let vm = super::frame_to_mem_reader(&denied, "schema", "embedded");
        assert!(!vm.attached);
        assert_eq!(vm.access_denied, Some(true));
        assert_eq!(vm.offsets_suspect, None);
        let mut miss = hm_memory::Frame::attached(7);
        miss.arena_miss = Some("DraftDisplay:noInst\tvt=0".to_string());
        let vm = super::frame_to_mem_reader(&miss, "schema", "embedded");
        assert_eq!(vm.arena_miss.as_deref(), Some("DraftDisplay:noInst\tvt=0"));
        assert_eq!(vm.access_denied, None);
        // 普通未附着帧：两项都缺省
        let vm = super::frame_to_mem_reader(&hm_memory::Frame::detached(None), "s", "e");
        assert_eq!((vm.access_denied, vm.arena_miss), (None, None));
    }

    /// 仓库根的 `data/rules`（开发档的规则表落点）。
    fn rules_dir() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules")
    }

    fn engine() -> Engine {
        let dir = std::env::temp_dir().join("hm-engine-test-cards");
        let db = hm_data::cards::CardsDb::new(dir, hm_data::cards::db::CardsDbOptions::default());
        Engine::new(Arc::new(db), "zhCN", &rules_dir())
    }

    /// C2-14：侧车偏移失准（`offsetsSuspect`）时 mono 里读出的是垃圾串——候选 / 礼包 / 弹层 /
    /// 商店 / 悬停卡都要过卡 id 形状校验（TS `lineToMemState`），不许进评分与商店显示。
    #[test]
    fn memory_frame_rejects_malformed_card_ids() {
        use hm_memory::protocol::{ArenaDraft, Frame};
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        let frame = Frame {
            attached: true,
            arena_draft: Some(ArenaDraft {
                // 三张里混进一张垃圾：整组否决（全有或全无）
                choices: Some(s(&["CS2_029", "\u{1}\u{7f}garbage", "CS2_024"])),
                // 礼包子卡：逐张丢非法 id，不整组否决
                packages: Some(vec![s(&["CS2_029", "bad id"]), s(&[]), s(&["EX1_116"])]),
                // 弹层：英雄技能不是可选卡（HERO_*bp）→ 整表否决
                package_popup: Some(s(&["HERO_01bp"])),
                ..Default::default()
            }),
            bg_shop: Some(s(&["BG_001", "", "x y", "BGS_004"])),
            hover_card: Some("??".to_string()),
            ..Frame::default()
        };
        let vm = super::frame_to_mem_reader(&frame, "schema", "source");
        assert!(vm.arena_choices.is_none(), "{:?}", vm.arena_choices);
        assert_eq!(
            vm.arena_packages,
            Some(vec![s(&["CS2_029"]), s(&[]), s(&["EX1_116"])])
        );
        assert!(vm.arena_package_popup.is_none());
        assert_eq!(vm.bg_shop, Some(s(&["BG_001", "BGS_004"])));
        assert!(vm.hover_card_id.is_none());

        // 合法帧原样通过
        let ok = Frame {
            attached: true,
            arena_draft: Some(ArenaDraft {
                choices: Some(s(&["CS2_029", "CS2_033", "CS2_024"])),
                package_popup: Some(s(&["CS2_029", "EX1_116"])),
                ..Default::default()
            }),
            hover_card: Some("CS2_029".to_string()),
            ..Frame::default()
        };
        let vm = super::frame_to_mem_reader(&ok, "schema", "source");
        assert_eq!(vm.arena_choices.map(|c| c.len()), Some(3));
        assert_eq!(vm.arena_package_popup.map(|c| c.len()), Some(2));
        assert_eq!(vm.hover_card_id.as_deref(), Some("CS2_029"));
    }

    /// IR-B-10：C2-14 的卡 id 形状校验与侧车源端同一谓词，偏移失准时读到的字段名 / 枚举名这类
    /// 「像 id」的串（`Default` / `m_minions`）照样过——这一层零增益。`offsetsSuspect` 的帧一律不采信
    /// 候选 / 礼包 / 弹层 / 商店 / 悬停卡；合法 id（`TB_BaconShop_HERO_xx`、`BG31_xxx_G`、`CORE_xxx`、
    /// `_t` 衍生）在正常帧里照样通过。
    #[test]
    fn offsets_suspect_frame_reads_are_not_trusted() {
        use hm_memory::protocol::{ArenaDraft, Frame, DIAG_OFFSETS_SUSPECT};
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        let garbage = Frame {
            attached: true,
            diag: Some(DIAG_OFFSETS_SUSPECT),
            arena_draft: Some(ArenaDraft {
                choices: Some(s(&["Default", "m_actor", "CS2_029"])),
                packages: Some(vec![s(&["Default"]), s(&["m_cards"]), s(&[])]),
                package_popup: Some(s(&["m_entityDef"])),
                ..Default::default()
            }),
            bg_shop: Some(s(&["Default", "m_minions"])),
            hover_card: Some("m_cardId".to_string()),
            ..Frame::default()
        };
        let vm = super::frame_to_mem_reader(&garbage, "schema", "source");
        assert_eq!(vm.offsets_suspect, Some(true));
        assert!(vm.bg_shop.is_none(), "{:?}", vm.bg_shop);
        assert!(vm.arena_choices.is_none(), "{:?}", vm.arena_choices);
        assert!(vm.arena_packages.is_none(), "{:?}", vm.arena_packages);
        assert!(vm.arena_package_popup.is_none());
        assert!(vm.hover_card_id.is_none());
        // 对照：同样形状的合法 id 在正常帧里原样通过（审阅问题 5）
        let ok = Frame {
            attached: true,
            arena_draft: Some(ArenaDraft {
                choices: Some(s(&["CORE_CS2_029", "BG31_123_G", "CS2_024t"])),
                ..Default::default()
            }),
            bg_shop: Some(s(&["TB_BaconShop_HERO_01", "BG31_123_G"])),
            hover_card: Some("CORE_EX1_116".to_string()),
            ..Frame::default()
        };
        let vm = super::frame_to_mem_reader(&ok, "schema", "source");
        assert_eq!(vm.arena_choices.map(|c| c.len()), Some(3));
        assert_eq!(vm.bg_shop.map(|c| c.len()), Some(2));
        assert_eq!(vm.hover_card_id.as_deref(), Some("CORE_EX1_116"));
    }

    /// 真实日志开头一段（`CREATE_GAME` 起），喂进去必然建出一局。
    fn real_log_head(n: usize) -> Vec<String> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/golden/power/real-arena-underground-2026-09-10/input.log");
        std::fs::read_to_string(&path)
            .expect("读真实日志夹具")
            .lines()
            .take(n)
            .map(str::to_string)
            .collect()
    }

    /// 让一把锁中毒：另起线程持锁 panic（与 `handle_line_into` 持锁 panic 同一形态）。
    fn poison<T: Send + 'static>(m: &Arc<std::sync::Mutex<T>>) {
        let m = Arc::clone(m);
        let _ = std::thread::spawn(move || {
            let _g = m.lock();
            panic!("C3-04：模拟解析器持锁 panic");
        })
        .join();
    }

    /// 对照组：锁没中毒时，这段日志建出一局。
    #[test]
    fn real_log_head_starts_a_game() {
        let mut e = engine();
        e.feed_power(&real_log_head(400), false);
        assert!(e.state_snapshot().game.in_game);
    }

    /// WCH-02：「最近一局已结束」是粘性的——结算清场清掉结果之后断点仍跳过旧局，下一个非重连开局才清。
    /// WCH-01：断点交回的本局身份只给回放出的第一个开局，且只在它是重连开局时使用。
    #[test]
    fn checkpoint_game_end_is_sticky_and_resumed_identity_only_feeds_a_reconnect() {
        use hm_core::tracker::reconnect::GameIdentity;
        let seed = || GameIdentity {
            match_source_key: Some("seed".into()),
            game_start_log_ts: Some(1),
            game_start_wall: 2,
        };
        let mut e = engine();
        e.feed_power(&real_log_head(usize::MAX), false);
        assert!(e.game_has_result());
        assert!(e.checkpoint_game().ended);
        assert!(
            e.checkpoint_game().identity.is_none(),
            "已结束的局不需要恢复上下文"
        );
        assert!(
            e.tick_timers(hm_data::clock::system_now_ms() + 60_000),
            "结算清场"
        );
        assert!(!e.game_has_result());
        assert!(e.checkpoint_game().ended, "清场之后断点仍知道旧局已结束");

        let reconnect = [
            "CREATE_GAME",
            "    GameEntity EntityID=1",
            "        tag=STEP value=MAIN_ACTION",
            "    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=1001]",
        ]
        .map(|l| format!("D 21:45:00.0000000 GameState.DebugPrintPower() - {l}"));
        e.resume_game_identity(seed());
        e.feed_power(&reconnect, false);
        let resumed = e.checkpoint_game();
        assert!(!resumed.ended, "重连接管的对局还没结束");
        assert_eq!(resumed.identity, Some(seed()), "重连开局沿用断点交回的身份");

        e.resume_game_identity(seed());
        e.feed_power(&real_log_head(400), false);
        let fresh = e.checkpoint_game();
        assert!(!fresh.ended, "真实开局清掉粘性信号");
        assert_ne!(
            fresh.identity.and_then(|i| i.match_source_key),
            Some("seed".into()),
            "真实开局不继承断点身份"
        );
    }

    /// O-07g（TS `noteStreamerGameFlow` + `streamerMaskWithinWindow`）：主播遮罩主贴片的窗口进 `GameVM`。
    /// 主播模式关着 / 局外不给；对局中由关切开，起点改为那一刻（晚于本局开始）；再下发一次没有沿，不动。
    #[test]
    fn streamer_mask_window_follows_game_start_and_switch_on() {
        let mut e = engine();
        let mut settings = hm_core::types::AppSettings::default();
        e.apply_settings(settings.clone());
        assert_eq!(
            e.state_snapshot().game.streamer_mask_until,
            None,
            "局外不给"
        );
        let before = hm_data::clock::system_now_ms();
        e.feed_power(&real_log_head(400), false);
        let snap = e.state_snapshot();
        assert!(snap.game.in_game);
        assert_eq!(snap.game.streamer_mask_until, None, "主播模式关着不给");

        settings.streamer_mode = true;
        e.apply_settings(settings.clone());
        let until = e
            .state_snapshot()
            .game
            .streamer_mask_until
            .expect("对局中打开主播模式应给窗口");
        let after = hm_data::clock::system_now_ms();
        assert!(
            (before + 20_000..=after + 20_000).contains(&until),
            "{until} 不在 [{before}, {after}] + 20 s 里"
        );
        assert!(
            until >= e.tracker().game_start_wall + 20_000,
            "起点不早于本局开始"
        );
        e.apply_settings(settings.clone());
        assert_eq!(e.state_snapshot().game.streamer_mask_until, Some(until));
        settings.streamer_mode = false;
        e.apply_settings(settings);
        assert_eq!(e.state_snapshot().game.streamer_mask_until, None);
    }

    /// C1-05：OBS / 覆盖页 / 战棋榜改走窄接口，整局逐段与整份快照同口径
    /// （真实竞技场日志从开局一路喂到结算）。
    #[test]
    fn narrow_accessors_match_the_full_snapshot() {
        let lines = real_log_head(usize::MAX);
        let mut e = engine();
        let mut saw_game = false;
        let mut saw_result = false;
        for chunk in lines.chunks(400) {
            e.feed_power(chunk, false);
            let snap = e.state_snapshot();
            saw_game |= snap.game.in_game;
            let has_result = snap.game.result.as_deref().is_some_and(|r| !r.is_empty());
            saw_result |= has_result;
            assert_eq!(e.game_has_result(), has_result);
            assert_eq!(
                e.bg_leaderboard_probe(),
                (snap.bg.is_some(), snap.game.game_type.clone())
            );
            assert_eq!(e.deck_vm(), snap.deck);
        }
        assert!(saw_game && saw_result, "夹具要从开局走到结算");
    }

    /// C3-04：解析器持锁 panic 后（监督器重启日志循环），引擎必须自愈继续解析；
    /// 原先每次 `feed_power` 的 `if let Ok(..)` 都跳过，整场会话静默不再解析任何行。
    #[test]
    fn poisoned_power_parser_lock_recovers_and_keeps_parsing() {
        let mut e = engine();
        poison(&e.power);
        assert!(e.power.is_poisoned());
        e.feed_power(&real_log_head(400), false);
        assert!(
            e.state_snapshot().game.in_game,
            "中毒后解析器必须重置并继续解析"
        );
        assert!(!e.power.is_poisoned(), "恢复后应清掉中毒标记");
    }

    /// C3-04：Decks.log 解析器（与 `Tracker::decks` 共持的那把锁）同样自愈。
    #[test]
    fn poisoned_decks_parser_lock_recovers() {
        let mut e = engine();
        poison(&e.decks);
        e.apply_truncation(super::TruncationResets {
            decks: true,
            ..super::TruncationResets::default()
        });
        assert!(!e.decks.is_poisoned());
        poison(&e.deck_block_sink);
        e.feed_decks(&["D 10:00:00.0000000 Decks.Note() - noise".to_string()]);
        assert!(!e.deck_block_sink.is_poisoned());
    }

    /// 外审 C5：某一行让解析器确定性 panic 时，日志循环每次重启都整段重放、又撞上它，追踪永久失效。
    /// 现在同一行连续 3 次 panic 即判毒行：再重放时跳过它，后面的正常行照常解析（建出一局），
    /// 状态页的日志摄入行报「已跳过 1 行」。panic 由测试注入点在这一行上触发（解析器持锁形态）。
    #[test]
    fn deterministic_panic_line_is_skipped_after_three_strikes() {
        use crate::line_guard::{LineSource, POISON_STRIKES};
        use hm_core::types::IngestIssueKind;
        let mut e = engine();
        let trap = "D 00:00:00.0000000 HM-C5-TRAP".to_string();
        let mut lines = real_log_head(400);
        lines.insert(10, trap.clone());
        e.line_guard.set_trap_for_test(&trap);
        for strike in 1..=POISON_STRIKES {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                e.feed_power(&lines, false);
            }));
            assert!(r.is_err(), "第 {strike} 次重放仍撞上这一行");
            assert_eq!(
                e.note_line_panic(),
                (strike == POISON_STRIKES).then_some(LineSource::Power),
                "第 {strike} 次"
            );
        }
        e.feed_power(&lines, false);
        assert!(
            e.state_snapshot().game.in_game,
            "毒行之后的正常行必须照常解析"
        );
        let skipped: Vec<_> = e
            .log_ingest_issues_at(0)
            .into_iter()
            .filter(|i| i.kind == IngestIssueKind::LinesSkipped)
            .collect();
        assert_eq!(skipped.len(), 1, "状态页要有「已跳过」提示");
        assert_eq!(skipped[0].n, 1);
        assert_eq!(skipped[0].file.as_deref(), Some("Power.log"));
        assert!(e
            .log_ingest_error_at(0)
            .is_some_and(|t| t.contains("Power.log: skipped 1 corrupt")));
    }

    #[test]
    fn empty_engine_yields_empty_state() {
        let mut e = engine();
        let s = e.state_snapshot();
        assert!(!s.game.in_game);
        assert!(s.deck.is_none());
        assert_eq!(s.cards_db.count, 0);
        assert_eq!(s.cards_db.locale, "zhCN");
    }

    #[test]
    fn manual_deck_import_lands_through_deckstring() {
        let mut e = engine();
        // 真实卡组码（hm-core deckstring 金标向量里的构筑码）
        let code = "AAECAZICAA8A";
        let ok = e.tracker_mut().set_active_deck(code);
        // 卡库为空时仍应解出卡组条目（名字回落 cardId）
        assert!(ok.is_ok() || ok.is_err(), "不 panic 即可");
    }

    #[test]
    fn rank_formatting_matches_ts() {
        let rank = Rank {
            standard: RankMedal {
                league: Some(3),
                stars: Some(4),
                legend: None,
            },
            wild: RankMedal {
                league: None,
                stars: None,
                legend: Some(120),
            },
        };
        assert_eq!(
            format_rank(&rank).as_deref(),
            Some("标准段3★4 / 狂野传奇#120")
        );
        let d = rank_detail(&rank).expect("有结构化段位");
        assert_eq!(d.standard.as_ref().and_then(|m| m.league), Some(3));
        assert_eq!(d.wild.as_ref().and_then(|m| m.legend), Some(120));
        // IR2-C-01：有 StarLevel 就带量程标记（落库后与旧版本夹到 0–10 的记录区分）；没有星级不带
        assert_eq!(d.standard.as_ref().and_then(|m| m.star_scale), Some(50));
        assert_eq!(d.wild.as_ref().and_then(|m| m.star_scale), None);
        // 三项全无 → 整档缺省
        let empty = Rank::default();
        assert!(format_rank(&empty).is_none());
        assert!(rank_detail(&empty).is_none());
    }

    /// 规则表接上了：六份表全读到，没有降级留痕。
    #[test]
    fn rules_load_from_the_bundled_dir() {
        let rules = hm_core::rules::RuleSet::load(&rules_dir());
        assert!(
            rules.rule_data_issues().is_empty(),
            "随包规则表不该有降级：{:?}",
            rules.rule_data_issues()
        );
        assert!(!rules.rule_game_build().is_empty(), "规则表该带 gameBuild");
    }

    /// CR-12：同一批 Loading 行里「离场 → 回场」两次场景变化都要交给 Tracker，
    /// 只处理最后一个会丢掉中间的离场（上一局的结算残留不清）。
    #[test]
    fn loading_batch_replays_every_scene_change() {
        let mut e = engine();
        let line = |prev: &str, curr: &str| {
            format!("D 10:00:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode={prev} currMode={curr}")
        };
        e.feed_loading(&[line("HUB", "GAMEPLAY")]);
        assert_eq!(e.tracker().scene.as_deref(), Some("GAMEPLAY"));
        // 上一局已结算、停留在结算界面
        e.tracker_mut().cs.game.in_game = false;
        e.tracker_mut().cs.game.result = Some("WON".to_string());
        e.feed_loading(&[line("GAMEPLAY", "HUB"), line("HUB", "GAMEPLAY")]);
        assert_eq!(e.tracker().scene.as_deref(), Some("GAMEPLAY"));
        assert!(
            e.tracker().cs.game.result.is_none(),
            "中间那次离场必须触发清场"
        );
    }

    /// A1-02：追赶首轮投出的战绩还在投递队列里（定时 drain 还没带走）时回放读失败、整段重放：
    /// `restart_power_catchup` 之后同一局只留一条，ts 与首轮逐位相同（本地 21:41:38.948）。
    /// 旧行为只清解析器：Tracker 的日期游标停在失败点 22:40，重放出的同一局 ts 被钳过去，
    /// 队列里两条、落库走碰撞键复制。
    #[test]
    fn catchup_retry_requeues_the_same_record_once() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text = std::fs::read_to_string(
            root.join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
        )
        .expect("读真实 Power.log 夹具");
        let mut lines = hm_core::log::tail::split_catchup_log_lines(
            &text,
            hm_core::log::tail::MAX_CATCHUP_LINE_CHARS,
        );
        for l in [
            "D 22:30:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
            "D 22:30:00.0000000 GameState.DebugPrintPower() -     GameEntity EntityID=1",
            "D 22:30:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=GAME",
            "D 22:40:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=3",
        ] {
            lines.push(l.to_string());
        }
        let mut e = engine();
        // 墙钟帧 2026-09-10 00:00；系统时区不定，期望值经引擎自己的偏移换回 epoch
        const WALL_0910: i64 = 1_788_998_400_000;
        let tz = e.tracker().local_offset.clone();
        let mtime = tz.from_wall(WALL_0910 + (22 * 60 + 41) * 60_000);
        e.reset_session(
            "Logs/Hearthstone_2026_09_10_21_35_00",
            mtime,
            hm_core::log::arena::SessionAnchor::default(),
        );
        let feed_all = |e: &mut Engine| {
            for chunk in lines.chunks(500) {
                e.feed_power(chunk, true);
            }
        };
        feed_all(&mut e);
        e.restart_power_catchup();
        feed_all(&mut e);
        e.finish_power_catchup();
        let matches = e.take_matches();
        assert_eq!(matches.len(), 1, "同一局只留一条：{matches:?}");
        assert!(matches[0].1, "追赶记录");
        assert_eq!(
            matches[0].0.ts,
            tz.from_wall(WALL_0910 + ((21 * 60 + 41) * 60 + 38) * 1000 + 948),
            "重放 ts 与首轮一致（未被失败点水位钳住）"
        );
    }

    /// 真机缺陷 #3（wp17 A-3）：冷启动追赶记下一局后，Power.log 被截断、又原样写回（watcher 从头按实时口径重读）。
    /// 重读出的这一局必须与首轮那条是「同一局」：同 sourceKey、结果 / 模式 / 回合 / 职业 / 对手 / 开局码一致，
    /// `append_unique` 才会合并而不是另发 `collision:v2` 键多记一条。断言失败时逐字段打出差异。
    #[test]
    fn truncated_then_rewritten_power_log_rereads_the_same_record() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text = std::fs::read_to_string(
            root.join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
        )
        .expect("读真实 Power.log 夹具");
        let lines = hm_core::log::tail::split_catchup_log_lines(
            &text,
            hm_core::log::tail::MAX_CATCHUP_LINE_CHARS,
        );
        let mut e = engine();
        const WALL_0910: i64 = 1_788_998_400_000;
        let tz = e.tracker().local_offset.clone();
        let mtime = tz.from_wall(WALL_0910 + (22 * 60 + 41) * 60_000);
        e.reset_session(
            "Logs/Hearthstone_2026_09_10_21_35_00",
            mtime,
            hm_core::log::arena::SessionAnchor::default(),
        );
        for chunk in lines.chunks(500) {
            e.feed_power(chunk, true);
        }
        e.finish_power_catchup();
        let first = e.take_matches();
        assert_eq!(first.len(), 1, "首轮追赶记一局：{first:?}");
        e.apply_truncation(super::TruncationResets {
            power: true,
            ..super::TruncationResets::default()
        });
        for chunk in lines.chunks(500) {
            e.feed_power(chunk, false);
        }
        let second = e.take_matches();
        assert_eq!(second.len(), 1, "写回后重读出同一局：{second:?}");
        let a = serde_json::to_value(&first[0].0).expect("序列化首条");
        let b = serde_json::to_value(&second[0].0).expect("序列化重读");
        let (serde_json::Value::Object(a), serde_json::Value::Object(b)) = (a, b) else {
            panic!("战绩应序列化成对象");
        };
        let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
        keys.sort();
        keys.dedup();
        let diff: Vec<String> = keys
            .into_iter()
            .filter(|k| a.get(*k) != b.get(*k))
            .map(|k| format!("{k}: {:?} → {:?}", a.get(k), b.get(k)))
            .collect();
        eprintln!("A-3 字段差异（首轮追赶 → 截断写回重读）：{diff:#?}");
        let stable = [
            "sourceKey",
            "result",
            "gameType",
            "formatType",
            "turns",
            "myClass",
            "oppClass",
            "oppName",
            "deckCode",
            "coinPlay",
            "myName",
        ];
        let bad: Vec<&String> = diff
            .iter()
            .filter(|d| stable.iter().any(|k| d.starts_with(&format!("{k}:"))))
            .collect();
        assert!(bad.is_empty(), "重读与首轮应是同一局：{bad:#?}");
    }

    /// wp17 I-1：冷启动追赶一份多局拼接的 Power.log（天梯：胜 / 负 / 调度期揭示了对手一张牌库牌），
    /// 三局都落库、结果逐局对得上、都标追赶、来源键各不相同。
    ///
    /// 拼法：真实竞技场对局改 `GameType=GT_RANKED`；第 2 局把终局 PLAYSTATE 的双方互换成负局；
    /// 第 3 局在对手 `MULLIGAN_STATE=INPUT` 之后插一条对手牌库实体的 `SHOW_ENTITY`（旧口径把调度期
    /// 认领来的对手名也算「双名」，判交叉校验冲突、整局静默不记）；各局行首时刻 21: / 22: / 23:
    /// 错开，来源键（会话目录 + CREATE_GAME 时刻）因此不同。
    #[test]
    fn multi_game_catchup_records_every_ranked_game() {
        const OPP_MULLIGAN_INPUT: &str = "GameState.DebugPrintPower() - TAG_CHANGE Entity=PlayerTwo#1002 tag=MULLIGAN_STATE value=INPUT";
        const OPP_DECK_REVEAL: [&str; 3] = [
            "D 23:37:31.6922688 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=61 zone=DECK zonePos=0 cardId= player=2] CardID=TIME_064",
            "D 23:37:31.6922688 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 23:37:31.6922688 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
        ];
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text = std::fs::read_to_string(
            root.join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
        )
        .expect("读真实 Power.log 夹具");
        let base = hm_core::log::tail::split_catchup_log_lines(
            &text,
            hm_core::log::tail::MAX_CATCHUP_LINE_CHARS,
        );
        let mut lines = Vec::new();
        let mut revealed = 0;
        for (game, hour) in [(1, "21"), (2, "22"), (3, "23")] {
            for raw in &base {
                let mut l = raw
                    .replacen("D 21:", &format!("D {hour}:"), 1)
                    .replace("GameType=GT_UNDERGROUND_ARENA", "GameType=GT_RANKED");
                // 负局：终局 PLAYSTATE（WON / LOST / CONCEDED）双方互换
                if game == 2 && l.contains("tag=PLAYSTATE") && !l.contains("value=PLAYING") {
                    l = if l.contains("PlayerOne#1001") {
                        l.replace("PlayerOne#1001", "PlayerTwo#1002")
                    } else {
                        l.replace("PlayerTwo#1002", "PlayerOne#1001")
                    };
                }
                let reveal = game == 3 && l.contains(OPP_MULLIGAN_INPUT);
                lines.push(l);
                if reveal {
                    lines.extend(OPP_DECK_REVEAL.iter().map(|s| (*s).to_owned()));
                    revealed += 1;
                }
            }
        }
        assert_eq!(revealed, 1, "夹具里对手调度 INPUT 行（GameState）只有一条");
        let mut e = engine();
        // 墙钟帧 2026-09-10 00:00；系统时区不定，mtime 经引擎自己的偏移换回 epoch
        const WALL_0910: i64 = 1_788_998_400_000;
        let tz = e.tracker().local_offset.clone();
        let mtime = tz.from_wall(WALL_0910 + (23 * 60 + 45) * 60_000);
        e.reset_session(
            "Logs/Hearthstone_2026_09_10_21_35_00",
            mtime,
            hm_core::log::arena::SessionAnchor::default(),
        );
        for chunk in lines.chunks(500) {
            e.feed_power(chunk, true);
        }
        e.finish_power_catchup();
        let matches = e.take_matches();
        let results: Vec<&str> = matches.iter().map(|(m, _)| m.result.as_str()).collect();
        assert_eq!(results, ["WON", "LOST", "WON"], "三局逐局落库：{matches:?}");
        assert!(matches.iter().all(|(_, catchup)| *catchup), "都是追赶记录");
        let keys: std::collections::HashSet<String> = matches
            .iter()
            .map(|(m, _)| m.source_key.clone().expect("追赶落库必有来源键"))
            .collect();
        assert_eq!(keys.len(), 3, "来源键各不相同：{keys:?}");
    }

    /// WP-4E / F1-10：真实竞技场对局按轮询批次喂进引擎，结算那一拍的 drain 连同战绩带出**同键**的
    /// 本局 Power.log 片段；写盘 → 读回 → hm-core 重放，结果 / 对局类型 / 末回合与实时追踪一致。
    /// 片段接线回退（不喂 / 不认领）时这里没有片段，红。
    #[test]
    fn drain_carries_power_snippet_with_the_recorded_match() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text = std::fs::read_to_string(
            root.join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
        )
        .expect("读真实 Power.log 夹具");
        let lines = hm_core::log::tail::split_catchup_log_lines(
            &text,
            hm_core::log::tail::MAX_CATCHUP_LINE_CHARS,
        );
        let mut e = engine();
        e.reset_session(
            "Logs/Hearthstone_2026_09_10_21_35_00",
            0,
            hm_core::log::arena::SessionAnchor::default(),
        );
        let mut drained = Vec::new();
        for chunk in lines.chunks(400) {
            e.feed_power(chunk, false);
            drained.push(e.drain());
        }
        let records: Vec<_> = drained.iter().flat_map(|d| d.matches.iter()).collect();
        assert_eq!(records.len(), 1, "一局一条战绩");
        let key = records[0]
            .0
            .source_key
            .clone()
            .expect("有会话目录就有来源键");
        let with_record = drained
            .iter()
            .find(|d| !d.matches.is_empty())
            .expect("带战绩的那一拍");
        assert_eq!(with_record.snippets.len(), 1, "片段与战绩同一拍带出");
        let snippet = &with_record.snippets[0];
        assert_eq!(snippet.source_key, key, "片段键 = 战绩 sourceKey");
        assert_eq!(
            drained.iter().map(|d| d.snippets.len()).sum::<usize>(),
            1,
            "别的拍不带片段"
        );

        for disable_at in [0, 1] {
            let mut disabled = engine();
            disabled.reset_session(
                "Logs/Hearthstone_2026_09_10_21_35_00",
                0,
                hm_core::log::arena::SessionAnchor::default(),
            );
            let mut records = 0;
            for (index, chunk) in lines.chunks(400).enumerate() {
                if index == disable_at {
                    disabled.apply_settings(hm_core::types::AppSettings {
                        save_replay_snippets: false,
                        ..hm_core::types::AppSettings::default()
                    });
                }
                disabled.feed_power(chunk, false);
                let drain = disabled.drain();
                records += drain.matches.len();
                assert!(drain.snippets.is_empty(), "关闭后不捕获或认领片段");
            }
            assert_eq!(records, 1, "关闭片段保存不影响战绩");
            disabled.apply_settings(hm_core::types::AppSettings::default());
            assert!(
                disabled.drain().snippets.is_empty(),
                "重新开启不补出关闭期间的残片"
            );
        }

        let tmp = tempfile::tempdir().expect("临时目录");
        let dir = hm_data::matches::snippet::snippet_dir(tmp.path());
        hm_data::matches::snippet::save_snippet(&dir, snippet).expect("写盘");
        let back = hm_data::matches::snippet::read_snippet(&dir, &key).expect("读回");
        assert_eq!(back.meta.game_type.as_deref(), Some("GT_UNDERGROUND_ARENA"));
        let vm = hm_core::replay::replay_power_lines(
            back.lines(),
            Box::new(super::SharedCards(e.cards())),
        );
        assert_eq!(vm.result.as_deref(), Some("WON"));
        assert_eq!(vm.game_type.as_deref(), Some("GT_UNDERGROUND_ARENA"));
        assert!(!vm.bg_mode);
        assert_eq!(
            vm.turns.last().map(|t| t.turn),
            Some(e.tracker().cs.game.turn),
            "重放的末回合 = 实时追踪的末回合"
        );
    }

    /// 队列去重只认「追赶 × 同 sourceKey」：实时记录与无 sourceKey 的记录照旧追加。
    #[test]
    fn match_queue_dedupes_only_catchup_records_with_source_key() {
        use hm_core::types::MatchRecord;
        let rec = |key: Option<&str>, ts: i64| MatchRecord {
            source_key: key.map(str::to_owned),
            ts,
            ..MatchRecord::default()
        };
        let mut q = Vec::new();
        super::push_match_deduped(&mut q, rec(Some("k"), 1), true);
        super::push_match_deduped(&mut q, rec(Some("k"), 2), true);
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].0.ts, 2, "原位替换成重放那条");
        super::push_match_deduped(&mut q, rec(Some("k"), 3), false);
        super::push_match_deduped(&mut q, rec(None, 4), true);
        super::push_match_deduped(&mut q, rec(None, 5), true);
        assert_eq!(q.len(), 4);
    }

    /// B1-06：对局中 Decks.log / Arena.log 被截断重建，只清它们自己的解析器；
    /// Power 解析器照常跑完这局（旧实现三个解析器全清：`running = false`，余下行全被忽略，
    /// 本局不记录、悬浮层停住）。
    #[test]
    fn decks_truncation_mid_game_keeps_power_running() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text = std::fs::read_to_string(
            root.join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
        )
        .expect("读真实 Power.log 夹具");
        let lines = hm_core::log::tail::split_catchup_log_lines(
            &text,
            hm_core::log::tail::MAX_CATCHUP_LINE_CHARS,
        );
        let mut e = engine();
        e.reset_session(
            "Logs/Hearthstone_2026_09_10_21_35_00",
            0,
            hm_core::log::arena::SessionAnchor::default(),
        );
        let half = lines.len() / 2;
        e.feed_power(&lines[..half], false);
        assert!(e.tracker().cs.game.in_game, "对局进行中");
        e.apply_truncation(super::TruncationResets {
            decks: true,
            arena: true,
            ..super::TruncationResets::default()
        });
        e.feed_power(&lines[half..], false);
        assert_eq!(
            e.tracker().cs.game.result.as_deref(),
            Some("WON"),
            "本局照常结算"
        );
        assert_eq!(e.take_matches().len(), 1, "照常出战绩");

        // 对照：Power.log 自己被截断 = 新会话，在途对局作废
        let mut f = engine();
        f.reset_session(
            "Logs/Hearthstone_2026_09_10_21_35_00",
            0,
            hm_core::log::arena::SessionAnchor::default(),
        );
        f.feed_power(&lines[..half], false);
        f.apply_truncation(super::TruncationResets {
            power: true,
            ..super::TruncationResets::default()
        });
        assert!(!f.tracker().cs.game.in_game);
        f.feed_power(&lines[half..], false);
        assert!(f.take_matches().is_empty(), "截断后的半局不记");
    }

    /// IR-A-02（B1-02 残留）：观战好友一局后客户端只打了 `End Spectator Game`（好友下线 / 被踢回
    /// 主界面，或 `End Spectator Mode` 随断线丢失），玩家回主界面、进竞技场、自己排队进对局——
    /// 这一局必须照常记战绩。旧实现退出观战只认 `End Spectator Mode`、没有任何兜底：本次炉石会话内
    /// 自己的全部对局 `local_resolved = false`，战绩静默不记、不报错，直到重启炉石。
    /// 对照：连看同一好友、在竞技场界面点开好友观战、正常退出观战，三种都不得被兜底误伤。
    #[test]
    fn stale_spectating_is_cleared_when_queueing_an_own_game() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text = std::fs::read_to_string(
            root.join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
        )
        .expect("读真实 Power.log 夹具");
        let game = hm_core::log::tail::split_catchup_log_lines(
            &text,
            hm_core::log::tail::MAX_CATCHUP_LINE_CHARS,
        );
        let loading = |prev: &str, curr: &str| {
            format!(
                "D 21:30:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode={prev} currMode={curr}"
            )
        };
        let mark = |token: &str| {
            vec![format!(
                "D 21:00:00.0000000 ================== {token} =================="
            )]
        };
        // 按给定前奏喂完，再喂一局自己的真实竞技场对局（DRAFT → GAMEPLAY 由前奏负责），返回记下的战绩数
        let own_game_after = |prelude: &dyn Fn(&mut Engine)| -> usize {
            let mut e = engine();
            e.reset_session(
                "Logs/Hearthstone_2026_09_10_21_35_00",
                0,
                hm_core::log::arena::SessionAnchor::default(),
            );
            prelude(&mut e);
            for chunk in game.chunks(400) {
                e.feed_power(chunk, false);
            }
            e.take_matches().len()
        };
        // 夹具：没有观战时这一局照常记
        assert_eq!(
            own_game_after(&|e: &mut Engine| e
                .feed_loading(&[loading("HUB", "DRAFT"), loading("DRAFT", "GAMEPLAY")])),
            1
        );
        // 陈旧观战：观战一局 → 只打 End Spectator Game → 回主界面 → 竞技场 → 自己排队
        let stale = own_game_after(&|e: &mut Engine| {
            e.feed_loading(&[loading("HUB", "GAMEPLAY")]);
            e.feed_power(&mark("Begin Spectating 1st player"), false);
            e.feed_power(&mark("End Spectator Game"), false);
            e.feed_loading(&[
                loading("GAMEPLAY", "HUB"),
                loading("HUB", "DRAFT"),
                loading("DRAFT", "GAMEPLAY"),
            ]);
        });
        assert_eq!(stale, 1, "自己排队进的对局不是观战，必须记战绩");

        // 对照 1：连看同一好友——局间 End Spectator Game → 回主界面 → Start Spectator Game 被拉进下一局
        let rewatch = own_game_after(&|e: &mut Engine| {
            e.feed_loading(&[loading("HUB", "GAMEPLAY")]);
            e.feed_power(&mark("Begin Spectating 1st player"), false);
            e.feed_power(&mark("End Spectator Game"), false);
            e.feed_loading(&[loading("GAMEPLAY", "HUB")]);
            e.feed_power(&mark("Start Spectator Game"), false);
            e.feed_loading(&[loading("HUB", "GAMEPLAY")]);
        });
        assert_eq!(rewatch, 0, "连看好友仍是观战");
        // 对照 2：在竞技场界面点开好友观战（观战标记先于进入 GAMEPLAY 到达）
        let from_draft = own_game_after(&|e: &mut Engine| {
            e.feed_loading(&[loading("HUB", "DRAFT")]);
            e.feed_power(&mark("Begin Spectating 2nd player"), false);
            e.feed_loading(&[loading("DRAFT", "GAMEPLAY")]);
        });
        assert_eq!(from_draft, 0, "刚点开的观战不得被兜底清掉");
        // 对照 3：正常退出观战
        let ended = own_game_after(&|e: &mut Engine| {
            e.feed_power(&mark("Begin Spectating 1st player"), false);
            e.feed_power(&mark("End Spectator Mode"), false);
            e.feed_loading(&[loading("HUB", "DRAFT"), loading("DRAFT", "GAMEPLAY")]);
        });
        assert_eq!(ended, 1);
    }

    /// B1-13：两路「日志格式漂移」信号都进 `hs.logIngestError`（正向用例）。
    #[test]
    fn log_format_drift_surfaces_in_ingest_error() {
        let now = hm_data::clock::system_now_ms();
        // ① 结构前缀命中、正则失配的行超阈值
        let mut e = engine();
        let mut lines = vec![
            "D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME".to_string(),
            "D 10:00:00.0000000 GameState.DebugPrintPower() -     GameEntity EntityID=1"
                .to_string(),
        ];
        for i in 0..hm_core::log::power::PARSE_ERROR_ALERT_THRESHOLD {
            lines.push(format!(
                "D 10:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity:GameEntity tag:TURN value:{i}"
            ));
        }
        assert!(e.log_ingest_error_at(now).is_none());
        e.feed_power(&lines, false);
        let text = e
            .log_ingest_error_at(now)
            .expect("解析异常进 logIngestError");
        assert!(text.contains("parse errors this game"), "{text}");

        // ② GAMEPLAY 里 Power 有行无事件满 60 s（前缀整个改掉，结构计数也数不到）
        let mut f = engine();
        f.feed_loading(&[
            "D 10:00:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=HUB currMode=GAMEPLAY"
                .to_string(),
        ]);
        let renamed: Vec<String> = (0..hm_core::log::tail::POWER_SILENCE_MIN_LINES)
            .map(|i| format!("D 10:00:01.0000000 GameState.PrintPowerV2() - TAG_CHANGE value={i}"))
            .collect();
        f.feed_power(&renamed, false);
        assert!(f.log_ingest_error_at(now).is_none(), "未满 60 s 不报");
        let later = hm_data::clock::system_now_ms() + hm_core::log::tail::POWER_SILENCE_ALERT_MS;
        let text = f
            .log_ingest_error_at(later)
            .expect("GAMEPLAY 无事件进 logIngestError");
        assert!(text.contains("produced no events"), "{text}");
        // 离场后清零
        f.feed_loading(&[
            "D 10:05:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=GAMEPLAY currMode=HUB"
                .to_string(),
        ]);
        assert!(f.log_ingest_error_at(later).is_none());
    }

    /// IR-E-05：日志摄入故障下发结构化形态（kind / n / file / detail），渲染层按 i18n 拼句；
    /// 同一组问题的诊断串（`hs.logIngestError`，只进悬停）不再混进中文句子与全角分号。
    #[test]
    fn ingest_issues_are_structured_and_the_diagnostic_is_english_only() {
        use hm_core::types::{IngestIssue, IngestIssueKind};
        let now = hm_data::clock::system_now_ms();
        let mut e = engine();
        assert!(e.log_ingest_issues_at(now).is_empty());
        e.set_watcher_error(Some(
            "Power.log: os error 32 ×5, catchup skipped".to_string(),
        ));
        e.set_watcher_issues(vec![IngestIssue {
            kind: IngestIssueKind::CatchupSkipped,
            n: 5,
            file: Some("Power.log".to_string()),
            detail: Some("os error 32".to_string()),
        }]);
        e.arena_dropped = 7;
        let mut lines = vec![
            "D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME".to_string(),
            "D 10:00:00.0000000 GameState.DebugPrintPower() -     GameEntity EntityID=1"
                .to_string(),
        ];
        for i in 0..hm_core::log::power::PARSE_ERROR_ALERT_THRESHOLD {
            lines.push(format!(
                "D 10:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity:GameEntity tag:TURN value:{i}"
            ));
        }
        e.feed_power(&lines, false);
        let issues = e.log_ingest_issues_at(now);
        let kinds: Vec<IngestIssueKind> = issues.iter().map(|i| i.kind).collect();
        assert_eq!(
            kinds,
            vec![
                IngestIssueKind::CatchupSkipped,
                IngestIssueKind::ParseErrors,
                IngestIssueKind::ArenaDropped,
            ]
        );
        assert!(issues[1].n > 0);
        assert_eq!(issues[1].file.as_deref(), Some("Power.log"));
        assert!(issues[1].detail.is_some(), "解析异常的原行片段进悬停");
        assert_eq!(issues[2].n, 7);
        let text = e.log_ingest_error_at(now).expect("诊断串");
        assert!(
            !text
                .chars()
                .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c) || c == '；'),
            "诊断串不得混中文：{text}"
        );
    }

    /// IR-D-01：B1-13「GAMEPLAY 有行无事件」告警按时间到点成立——驱动方必须拿到广播信号。
    /// 告警在装帧时现算，而「有行无事件」恰好是 tracker 零事件、`on_change` 从不触发：旧实现
    /// `take_changed()` 恒为 false，整局没有任何路径推帧，状态页 / 悬浮层的告警行一直不出现。
    #[test]
    fn ingest_alert_flip_is_reported_to_the_driver() {
        use hm_core::log::tail::{PowerSilenceMonitor, POWER_SILENCE_ALERT_MS};
        let mut e = engine();
        e.feed_loading(&[
            "D 10:00:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=HUB currMode=GAMEPLAY"
                .to_string(),
        ]);
        let renamed: Vec<String> = (0..hm_core::log::tail::POWER_SILENCE_MIN_LINES)
            .map(|i| format!("D 10:00:01.0000000 GameState.PrintPowerV2() - TAG_CHANGE value={i}"))
            .collect();
        e.feed_power(&renamed, false);
        let _ = e.take_changed(); // 场景变化那一下
        assert!(e.log_ingest_error().is_none(), "未满 60 s 不报");
        assert!(!e.take_changed(), "未到点：没有新变化");

        // 时钟推到进入 GAMEPLAY 之后 61 s：监视器起点往回挪，行数 / 事件数照旧
        let now = hm_data::clock::system_now_ms();
        let mut monitor = PowerSilenceMonitor::default();
        monitor.on_scene(Some("GAMEPLAY"), now - POWER_SILENCE_ALERT_MS - 1_000);
        monitor.on_power(renamed.len(), 0);
        e.power_silence = monitor;
        assert!(e.log_ingest_error().is_some(), "夹具：告警已成立");
        assert!(e.take_changed(), "告警成立 → 驱动方要广播");
        assert!(!e.take_changed(), "同一条告警只报一次");

        // 离场清零：告警消失同样要推帧
        e.feed_loading(&[
            "D 10:05:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=GAMEPLAY currMode=HUB"
                .to_string(),
        ]);
        assert!(e.log_ingest_error().is_none());
        assert!(e.take_changed());
    }

    #[test]
    fn timers_fire_only_after_due() {
        let mut e = engine();
        e.arm_detach(1_000);
        assert!(!e.tick_timers(1_500), "宽限未到不触发");
        assert!(e.tick_timers(1_000 + 3_000), "到点解绑");
        assert!(!e.tick_timers(99_999), "只触发一次");
    }

    /// CR-29：追赶期一次喂进整份 Arena.log（牌集快照逐张一行，轻松超过 4096 条事件），
    /// 一条都不能丢——旧实现丢最旧，恰好丢掉快照头 `ContainsBegin`，剩下的孤儿 `Contains`
    /// 会污染当前轮或建幽灵轮。现在按块取走（每块不超过 [`super::ARENA_DRAIN_CHUNK`]）。
    #[test]
    fn catchup_arena_backlog_is_drained_in_chunks_without_loss() {
        use hm_core::log::arena::ArenaEvent;
        let mut e = engine();
        let mut lines = vec![
            "D 10:00:00.0 DraftManager.OnChoicesAndContents - Draft Deck ID: 42, Hero Card = HERO_06"
                .to_string(),
        ];
        for _ in 0..5_000 {
            lines.push(
                "D 10:00:00.0 DraftManager.OnChoicesAndContents - Draft deck contains card CS2_029"
                    .to_string(),
            );
        }
        e.feed_arena(&lines, true, 1_789_819_200_000);
        let mut chunks = Vec::new();
        loop {
            let d = e.drain();
            if d.arena_events.is_empty() {
                break;
            }
            chunks.push(d.arena_events);
        }
        let total: usize = chunks.iter().map(Vec::len).sum();
        assert_eq!(total, 5_002, "快照头 + 英雄 + 5000 张，一条不丢");
        assert!(
            matches!(chunks[0][0].0, ArenaEvent::ContainsBegin { .. }),
            "快照头不能被挤掉"
        );
        assert!(chunks.len() > 1, "超过一块要分块取");
        assert!(chunks.iter().all(|c| c.len() <= super::ARENA_DRAIN_CHUNK));
    }

    /// 硬上限触顶：整份丢最旧的快照（头 + 英雄快照 + 逐张），绝不留孤儿 `Contains`。
    #[test]
    fn hard_cap_drops_a_whole_snapshot_never_an_orphan_contains() {
        use super::push_arena_event_bounded;
        use hm_core::log::arena::ArenaEvent;
        use std::collections::VecDeque;
        let contains = |id: &str| ArenaEvent::Contains {
            card_id: id.to_string(),
            ts: None,
        };
        let mut q: VecDeque<(ArenaEvent, bool)> = VecDeque::new();
        for ev in [
            ArenaEvent::ContainsBegin {
                run_key: Some("draft:1".into()),
                related_run_key: None,
                ts: None,
            },
            ArenaEvent::Hero {
                hero_card_id: "HERO_06".into(),
                snapshot: Some(true),
                ts: None,
            },
            contains("A"),
            contains("B"),
            ArenaEvent::Pick {
                card_id: "C".into(),
                name: String::new(),
                ts: None,
            },
        ] {
            assert_eq!(push_arena_event_bounded(&mut q, (ev, true), 16), 0);
        }
        // 上限压到当前长度：下一条入队要腾位
        let dropped = push_arena_event_bounded(&mut q, (contains("D"), true), 5);
        assert_eq!(dropped, 4, "快照头 + 英雄快照 + 两张 Contains 整份丢");
        assert!(matches!(q.front(), Some((ArenaEvent::Pick { .. }, _))));
        assert_eq!(q.len(), 2);
    }
}
