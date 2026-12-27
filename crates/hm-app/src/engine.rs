//! 对局引擎装配：`hm_core::tracker::Tracker` + 四个日志解析器 + 内存读取快照。
//!
//! 引擎归 [`crate::engine_host::EngineHost`] 的专用线程独占：命令层、watcher、内存线程与定时器
//! 都把输入作为具体命令排给它，读者读它发布的事实与帧快照。
//!
//! # 线程模型
//!
//! | 谁 | 跑在哪 | 交给引擎什么 |
//! | --- | --- | --- |
//! | [`crate::watcher::spawn_log_watcher`] | 专用 OS 线程 `hm-log-watcher`（400 / 1800 ms 节拍） | 文件 IO 在本线程做完，只把**行**作为日志动作交给 [`Engine`] |
//! | [`crate::memory::spawn_window_tracker`] | tokio 任务（150 ms） | 不碰引擎，只写 `Ctx::hs_window*` |
//! | [`crate::memory::spawn_memory_reader`] | 独立 OS 线程（`hm_memory` 的读是同步阻塞调用） | 采样在本线程做完，只交 [`hm_memory::Frame`] 换算后的快照 |
//! | [`crate::engine_timers::spawn_engine_timers`] | 引擎线程自己的 250 ms 节拍 | 到点调 `fire_post_game_clear` / `detach_session` |
//! | IPC 命令 | Tauri 命令线程 / 阻塞池 | 导入、清除卡组与奥秘开关等具体命令 |
//!
//! 引擎只在 [`crate::engine_host::EngineHost`] 的专用线程上运行，输入按到达顺序逐条执行，不进 `Ctx`；
//! 悬浮层显隐、OBS、覆盖页、战棋榜读的是引擎发布的事实快照，不排引擎线程的队。
//!
//! **引擎线程上不做 IO**：一次 IO 会拖住排在后面的全部输入。本模块唯一要 IO 的是 `Tracker` 的
//! `log_anchor` 注入点（要 `stat` 一次 `Power.log`），因此改成由 [`crate::watcher`] 读好 mtime、
//! 引擎只读缓存：[`Engine::set_log_anchor`]。一条输入的执行时长上限：一次 `feed_*`（一个 poll 批次，
//! 实时最多几百行；追赶期一块 64 KiB）加一次 `state_snapshot`，都是纯内存运算。
//!
//! `Tracker::on_change` / `on_match` **不直接回调宿主**：它们只写 `Signals`（私有）的原子量与队列，
//! 由引擎线程执行完这条输入后 `take_changed()` / `take_matches()` 取走，再发布 / 交给持久化队列。
//!
//! # 注入件装配（`Tracker` 的七个接缝）
//!
//! `hm_core::tracker` 的注入点表见该模块头；本包逐项接的是：
//!
//! | 注入点 | 本包接的东西 |
//! | --- | --- |
//! | `with_rules` | `hm_core::rules::RuleSet::load(<随包 data/rules>)`（[`Engine::new`] 的 `rules_dir`） |
//! | `with_bg` | [`hm_core::bg::BgOps::new`] |
//! | `with_decks` | `DecksBridge`（与 [`Engine`] 共享同一个 `DecksLogParser`） |
//! | `with_power_reset` | 本包 `PowerLogParser::reset`（解析器因此是 `Arc<Mutex<_>>`） |
//! | `with_now` / `with_local_offset` / `with_log_anchor` | `hm_data::clock` / 系统时区（`LocalTz::System.local_offset()`） / watcher 读好的 mtime |
//! | `with_on_change` / `with_on_match` | `Signals` 的变更位 / 待落库战绩队列 |
//! | `set_archetypes` / `set_quality` | [`Engine::set_archetypes`] / [`Engine::set_quality`]（都由 `crate::stores` 提供） |
//! | `set_cards` / `set_settings` | [`Engine::set_cards`] / [`Engine::apply_settings`] |
//!
//! 另有两条不经 `Tracker`：卡库就绪 / 换快照后先调一次
//! `CardsDb::secrets_of_class_ruled` 预热奥秘池（`Engine::preheat_secret_pools`，
//! 与 trait 的 `secrets_of_class` 共用缓存，先调哪条哪条的结果被缓存；标准 / 狂野 / 竞技场 / 经典
//! 四档全预热，因为 `Tracker` 在竞技场局与经典局查的是 `CardPoolFormat::Arena` / `Classic` 两档）；
//! 定时器仍归宿主（[`crate::engine_timers::spawn_engine_timers`]）。
//!
//! # 与数据层（`crate::stores`）的接线
//!
//! 出口全部经 [`Engine::drain`]：引擎线程只做一次纯内存的队列搬运、交给持久化队列
//! （[`crate::drain::drain_engine`]），存储读写盘在持久化线程上执行。
//!
//! | 本模块产出 | 消费点 |
//! | --- | --- |
//! | [`Engine::take_matches`] → `Vec<(MatchRecord, bool)>` | `Stores::on_match(&to_value(rec), catchup)`（重试队列 / spill 在那边） |
//! | [`Engine::take_arena_chunk`] → `Vec<(ArenaEvent, bool)>` | `Stores::on_arena_event(&ev, catchup)` |
//! | [`Engine::take_deck_blocks`] → `Vec<DeckBlock>` | `Stores::bind_arena_queue_deck`（只认 `queue_kind == Arena`；绑定后按战绩回填模式） |
//! | [`Engine::take_memory_arena_deck`] → `ArenaDraft` | `crate::arena_mem_deck::apply_memory_arena_deck` → `ArenaService::apply_memory_draft` |
//! | [`Engine::arena_has_draft_choices`] | `crate::overlay::overlay_should_show` 的 `arena_drafting` |
//! | [`Engine::mem_reader`] 的三选一候选 | `Stores::build_arena_offer`（`hs.arenaOffer` / `get-arena-runs` 的 `offer`） |
//! | [`crate::watcher`] 换会话目录时 | `Stores::end_arena_log_session()` |
//! | [`Engine::set_session_rows`] ← 当日战绩行 | `MatchService::snapshot()` 的今日切片（`sessionRecapFrom` 的输入） |
//! | [`Engine::new`] 的卡库 ← | `Stores::cards_snapshot()`；刷新后 `store_tasks::push_cards_snapshot` → [`Engine::set_cards`] |
//! | [`Engine::set_quality`] ← | `crate::stores::QualityBridge`（`Stores::with_quality`） |
//! | 当前卡组 / 先后手 / 环境 / 职业 | `Stores::schedule_constructed_refresh`（500 ms 合并的构筑云刷新） |
//!
//! 不在引擎里、由数据面叠加的两处（代码里标「叠加点」）：`cardsDb` 分片的 `error`/`source`/`build`/`firestone`
//! （热帧里已由 [`crate::app::DataPlane`] 整片覆盖，这里那一份只在 `--replay` dump 时露脸），
//! 以及 `bg` 的云端英雄场均 / `discover` 的 meta 胜率 / `deck.record` / `opp.history`——
//! 它们要读 `Stores`，由 `app::compose_frame` 经 `hm_data::state_view::attach_store_lookups` 叠上
//! （在引擎线程与 `Ctx` 锁之外）。

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use hm_contract::bg::BgPoolVM;
use hm_contract::ipc::IpcErrorCode;
use hm_contract::types::{
    AppSettings, AppState, ArenaMode, CardLiteVM, CardsDbStatus, CardsDbVM, CatchupVM, MatchRecord,
    MemReaderVM, RankDetail, RankMedal,
};
use hm_core::bg::BgOps;
use hm_core::log::arena::{ArenaEvent, ArenaLogParser, SessionAnchor};
use hm_core::log::decks::{DeckBlock, DecksLogParser};
use hm_core::log::loading::{LoadingEvent, LoadingScreenParser};
use hm_core::log::power::PowerLogParser;
use hm_core::log::tail::{self, LineBatch, LogKind};
use hm_core::overlay_vm::ClientTable;
use hm_core::rules::RuleSet;
use hm_core::tracker::decks_impl::block_triggers_sync;
use hm_core::tracker::{
    ArchetypeDb, DeckCandidate, DecksSource, Tracker, DETACH_GRACE_MS, POST_GAME_CLEAR_MS,
};

use crate::line_guard::{LineGuard, LineSource};

/// 战绩投递队列上限：追赶期可能一次重放上百局，超出即丢最旧的。
const MATCH_QUEUE_MAX: usize = 256;
/// 竞技场事件队列上限（同上；数据面每拍取走）。
///
/// 现在只剩 Decks.log 卡组块两处沿用它；竞技场事件本身改为 [`ARENA_QUEUE_HARD_MAX`] + 分块投递。
const ARENA_QUEUE_MAX: usize = 4096;
/// 竞技场事件队列的**硬**上限。
///
/// 正常情况下永远碰不到：[`crate::drain::drain_engine`] 每拍按 [`ARENA_DRAIN_CHUNK`] 分块把积压投完，
/// 追赶期整读的 Arena.log 至多 8 MiB（约十万行）。只有投递长时间停摆才会触顶，此时按
/// [`push_arena_event_bounded`] 的口径整份丢最旧的，并在 `hs.logIngestError` 标降级。
pub const ARENA_QUEUE_HARD_MAX: usize = 131_072;
/// 每次 [`Engine::drain`] 最多带出多少条竞技场事件。
pub const ARENA_DRAIN_CHUNK: usize = 4096;
/// 进入 GAMEPLAY 后等不到 `LoadingScreen.OnFadeInComplete()` 时，按淡入完成放行留牌舞台的时限。
///
/// 真机 10-14 的 7 局里「场景载入 → 淡入完成」都是 6.02–6.06 s：客户端固定等约 4 s 才开始转场，
/// 再各 1 s 淡出 / 淡入，资源加载在场景载入之前已完成，所以这段与机器快慢基本无关。取两倍，
/// 正常淡入总在兜底之前到；从不写淡入行的客户端最多比牌桌出现晚约 6 s 才贴舞台。
const CLIENT_TABLE_FADE_IN_FALLBACK_MS: i64 = 12_000;

/// 入队竞技场事件；触顶时丢最旧的**一整份**，返回丢了几条。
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

/// 战绩入投递队列。
///
/// 追赶失败后整段重放（[`Engine::restart_power_catchup`]）会把首轮已投、还没被定时 drain
/// 带走的同一局再投一次：追赶投出的记录若与队列里一条**追赶**记录 `sourceKey` 相同，
/// 原位替换而不是追加（重放那条与首轮逐位同构，替换只是去掉重复）。实时记录与没有
/// `sourceKey` 的记录照旧追加；满 `MATCH_QUEUE_MAX` 丢最旧的。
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

/// 一串待落库战绩里最后一局要落库的来源键（好友局在「记录好友对战」关着时不落库，不算）。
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

/* ═════════════════════════ 注入件 ═════════════════════════ */

/// 取引擎内部锁；**中毒时自愈**。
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
/// 解析器归 [`Engine`]（截断 / 换会话要清它）；`Tracker` 通过桥读取它的两个候选，
/// 两端使用同一个 `Arc<Mutex<_>>`。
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

/// `Tracker` 的两个回调出口。回调在 `Tracker` 处理事件的半途触发，所以只许写这里，
/// 由引擎线程执行完这条输入后取走（见模块头「线程模型」）。
#[derive(Debug, Default)]
struct Signals {
    changed: AtomicBool,
    matches: Mutex<Vec<(MatchRecord, bool)>>,
}

/* ═════════════════════════ Engine ═════════════════════════ */

/// 对局引擎：解析器 + 状态机 + 一层供 hm-app 取用的缓存。
pub struct Engine {
    tracker: Tracker,
    /// Power.log 解析器。**共享**：`Tracker::on_power_reset`
    /// 要在一局收尾时清它的实体表，而那个回调住在 `tracker` 里，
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
    /// 客户端牌桌是否已出现（留牌舞台的门）：只由 [`Engine::loading`] 报出的场景切换 / 淡入推进，
    /// 实时与追赶第 2 步走同一个 [`Engine::feed_loading`]；随该解析器一起复位为 `Unknown`。
    client_table: ClientTable,
    /// [`ClientTable::Loading`] 等淡入的兜底到期时刻（epoch ms，见 [`CLIENT_TABLE_FADE_IN_FALLBACK_MS`]）。
    client_table_due: Option<i64>,
    /// 冷启动追赶期按日志时间插进 Power 回放的场景切换：独立的一份解析器，只为
    /// 观战兜底推算「上一个场景」，不碰 [`Engine::loading`] 与 Tracker 的场景。
    catchup_scenes: LoadingScreenParser,
    /// 本轮追赶是否已经收到过 Power 批次（含 watcher 的空边界批次）：之前到的场景
    /// 切换早于「观战状态已确认」的起点，不喂兜底。
    catchup_scenes_live: bool,
    cards: Arc<hm_data::cards::CardsDb>,
    cards_locale: String,
    signals: Arc<Signals>,

    /// `LogWatcher` 的追赶降级文案（`hs.logIngestError` 的前半段）。
    watcher_error: Option<String>,
    /// 同一组 watcher 问题的结构化形态（`hs.logIngestIssues` 的前半段）。
    watcher_issues: Vec<hm_contract::types::IngestIssue>,
    /// 冷启动追赶进度（`hs.catchup`）。
    catchup: Option<CatchupVM>,
    /// 内存读取快照（`hs.memReader`）。
    mem: Option<MemReaderVM>,
    /// 内存读到的竞技场牌集，等 [`crate::drain::drain_engine`] 取走。
    mem_arena_deck: Option<hm_memory::protocol::ArenaDraft>,
    /// Arena.log 事件与它的 `catchup` 旗标，等 [`crate::drain::drain_engine`] 分块取走。
    arena_events: VecDeque<(ArenaEvent, bool)>,
    /// 队列触顶后整份丢弃的事件数（降级标记，进 `hs.logIngestError`）。
    arena_dropped: usize,
    /// 「GAMEPLAY 中 Power 有行无事件」监视（进 `hs.logIngestError`）。
    power_silence: tail::PowerSilenceMonitor,
    /// Changes when Power.log can change match-bound card details, including a block close.
    power_revision: u64,
    /// 上次交给驱动方的 `hs.logIngestError`（翻转即要广播，见
    /// [`Engine::take_ingest_changed_at`]）。
    ingest_published: Option<String>,
    /// Decks.log 解析出的卡组块，等 [`crate::drain::drain_engine`] 取走（竞技场开局码绑定）。
    deck_blocks: Vec<DeckBlock>,
    collection_sync: VecDeque<CollectionSync>,
    /// 当前会话目录（`log_session_key`）下 `Power.log` 的 mtime，由 watcher 读好。
    log_anchor_ms: Arc<Mutex<i64>>,
    /// 当日战绩行（`session` 的输入）。数据面每次战绩变动时写。
    session_rows: Arc<Vec<SessionRow>>,
    /// 结算后清场 / 解绑宽限的到期时刻（epoch ms）；`None` = 未排。
    post_game_due: Option<i64>,
    detach_due: Option<i64>,
    /// `bgPool` 分片的记忆化：池 VM 身份 → 上次给出的分片（同一个 `Arc`）。
    bg_pool_shard: Option<(u64, crate::state::ShardValue)>,
    /// 本局 Power.log 片段截取：`feed_power` 逐行喂，`drain` 按战绩来源键取走，
    /// 由 [`crate::drain::deliver_drain`] 在持久化线程上写进 `<userData>/replays/`。
    snippets: hm_data::matches::snippet::SnippetCapture,
    /// 主播遮罩主贴片的窗口起点：设置下发时记「对局中途打开」的沿，出快照时只做比较
    /// （`GameVM.streamerMaskUntil`；组帧不读时钟）。
    streamer_mask: hm_core::overlay_stage::StreamerMaskClock,
    /// 毒行跳过（外审 C5）：四个逐行入口经它记在途行、跳过毒行；日志循环 panic 后经
    /// [`Engine::note_line_panic`] 记账。不随 `reset_session` 清（毒行与计数保留到进程退出）。
    line_guard: LineGuard,
    /// 最近一局已出 GameOver：离场与结算清场会清掉结果，日志断点仍要知道旧局已结束。
    /// 下一个非重连开局才清；换会话、Power.log 截断、追赶重放时作废。
    game_ended: bool,
    /// 本会话最近一局要落库的战绩来源键：日志断点据此确认存储没有被恢复 / 清除换掉。
    last_recorded_key: Option<String>,
    /// 日志断点交回的断线前本局身份，等回放出的第一个开局：是重连开局才交给 Tracker，
    /// 真实开局即作废；本轮追赶结束、重放或换会话时丢弃，不会留到别的会话里。
    resume_identity: Option<hm_core::tracker::reconnect::GameIdentity>,
}

/// 日志断点要的引擎事实，随每次日志动作的回包交给 watcher。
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
    pub collection_sync: VecDeque<CollectionSync>,
    /// 内存侧车读到的竞技场牌集。
    pub memory_deck: Option<hm_memory::protocol::ArenaDraft>,
    /// 「记录好友对战」关着：`GT_VS_FRIEND` 不落库。
    ///
    /// 反着命名是有意的：`EngineDrain::default()` 必须是「全部落库」，
    /// 免得测试 / 重放路径漏写这一项就把好友局静默吞掉。
    pub skip_friendly_matches: bool,
    /// 取走这一拍时的内存侧车快照（`hs.memReader` 那一份）：战绩落库前叠 `bgRating` / `rank`
    /// 与补录队列、竞技场 Pick 前的礼包面卡映射、侧车牌集帧计数的场景。
    pub mem: Option<MemReaderVM>,
    /// 与 `matches` 里要落库的战绩同键的本局 Power.log 片段；好友局不记时不带。
    pub snippets: Vec<hm_data::matches::snippet::CapturedSnippet>,
}

/// 实时收藏操作。离场时在持久化线程补看同会话的删除记录。
#[derive(Debug, serde::Serialize)]
pub enum CollectionSync {
    Saved(DeckBlock),
    Left {
        session: String,
        decks: Vec<DeckBlock>,
    },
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
    /// 装配解析器、追踪器及其共享输入。
    ///
    /// - `cards`：与命令层共享的同一份卡库（[`crate::stores::Stores::cards_snapshot`]）；
    /// - `rules_dir`：随包 `data/rules`（打包后随资源走，开发档回落仓库根，口径见
    ///   `crate::app::bundled_data_dir`）。读不到就按 [`RuleSet`] 的降级口径跑空表，
    ///   逐份留痕进日志——**不 panic，也不用半份表**。
    #[must_use]
    pub fn new(cards: Arc<hm_data::cards::CardsDb>, locale: &str, rules_dir: &Path) -> Self {
        Self::with_local_tz(cards, locale, rules_dir, hm_data::clock::LocalTz::System)
    }

    /// 同 [`Engine::new`]，但本地时区由调用方给出（测试注入 `LocalTz::Fixed`）。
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

        // 取系统本地时区，供按本地日期划分会话。
        // 与竞技场解析器、watcher 的 tail 锚点使用同一时间来源。
        let local_offset = tz.local_offset();
        let tracker = Tracker::new(Box::new(Arc::clone(&cards)))
            .with_rules(Box::new((*rules).clone()))
            .with_bg(Box::new(BgOps::new()))
            .with_decks(Box::new(DecksBridge {
                parser: Arc::clone(&decks),
                sink: Arc::clone(&deck_block_sink),
            }))
            // 清场时重置 Power 解析器：跨局实体 id 会复用，不清的话
            // 上一局的卡面会被带进新局。四个 `clear_after_game` 触发点都会调到这里。
            .with_power_reset(Box::new(move || {
                lock_power(&power_reset).reset();
            }))
            .with_now(Box::new(hm_data::clock::system_now_ms))
            .with_local_offset(local_offset.clone())
            // `refreshLogAnchor` 的 `fs.statSync(Power.log).mtimeMs`：引擎线程不做 IO，读 watcher 备好的缓存
            .with_log_anchor(Box::new(move |_key| {
                *lock_keep(&anchor_read, "Power.log 锚点")
            }))
            .with_on_change(Box::new(move || {
                change_sig.changed.store(true, Ordering::Release);
            }))
            .with_on_match(Box::new(move |record, catchup| {
                // 待落库战绩：中毒时原样保留，丢了就是丢战绩；按 sourceKey 去重
                let mut q = lock_keep(&match_sig.matches, "待落库战绩队列");
                push_match_deduped(&mut q, record, catchup);
            }));

        let engine = Engine {
            tracker,
            power,
            decks,
            deck_block_sink,
            rules,
            arena: ArenaLogParser::new().with_local_offset(local_offset.clone()),
            local_offset,
            loading: LoadingScreenParser::new(),
            client_table: ClientTable::Unknown,
            client_table_due: None,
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
            power_revision: 0,
            ingest_published: None,
            deck_blocks: Vec::new(),
            collection_sync: VecDeque::new(),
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
    ///
    /// 四档格式（标准 / 狂野 / 竞技场 / 经典）都要预热：`Tracker::card_pool_format` 在竞技场 /
    /// 地下竞技场局查 `CardPoolFormat::Arena`、在经典局查 `Classic`，缓存键按格式分开，漏掉
    /// 哪一档哪一档就落回「先到先得」。`None` 档恒空、不进缓存，不用预热。
    fn preheat_secret_pools(&self) {
        if self.cards.count() == 0 {
            return; // 空卡库预热出来的是空池，还会把空结果钉进缓存
        }
        // 每个可选职业各一遍（中立没有奥秘）：没有奥秘的职业只是几次空扫描，漏掉一个却会让
        // 那个职业落回「先到先得」的错版本
        for klass in hm_contract::deck_rules::BUILDER_CLASSES {
            for format in [
                hm_data::cards::db::CardPoolFormat::Standard,
                hm_data::cards::db::CardPoolFormat::Wild,
                hm_data::cards::db::CardPoolFormat::Arena,
                hm_data::cards::db::CardPoolFormat::Classic,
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
        self.tracker.set_cards(Box::new(cards));
        self.tracker.refresh_names();
        // 新卡库 = 新的一份池缓存，得重新抢在 trait 那条路前面（见方法头）
        self.preheat_secret_pools();
        self.signals.changed.store(true, Ordering::Release);
    }

    /// 同步宿主在设置变更时推送的设置快照。
    ///
    /// 设置下发是事件：主播模式由关切开的那一刻在这里记，
    /// 时钟与 `Tracker::game_start_wall` 同一个（`hm_data::clock::system_now_ms`），两个起点可以直接比。
    pub fn apply_settings(&mut self, settings: AppSettings) {
        if !settings.save_replay_snippets {
            // 关闭同时丢弃在途与待认领片段；中途重新打开从下一局完整开头开始。
            self.snippets = hm_data::matches::snippet::SnippetCapture::new();
        }
        self.streamer_mask
            .observe(settings.streamer_mode, hm_data::clock::system_now_ms);
        self.tracker.set_settings(settings);
    }

    /// 连接品质档案读取接口。
    ///
    /// 换掉 `hm_core` 的 `MemoryQualityStore` 占位，接
    /// [`crate::stores::Stores::with_quality`] 那份落盘存储。
    pub fn set_quality(&mut self, quality: Box<dyn hm_core::tracker::QualityStore>) {
        self.tracker.set_quality(quality);
    }

    /// 设置对手原型推断使用的本地原型库。
    ///
    /// 接 [`crate::stores::ArchetypeBridge`]；不接的话 `opp.archetype` 与「对手可能还有」
    /// 的核心卡清单整块缺失。
    pub fn set_archetypes(&mut self, archetypes: Box<dyn ArchetypeDb>) {
        self.tracker.set_archetypes(archetypes);
    }

    /// 本地偏移：watcher 的 tail 归并与追赶交错用它把 mtime 锚点换进墙钟帧，
    /// 与 Tracker / 竞技场解析器同一份。
    #[must_use]
    pub fn local_offset(&self) -> &hm_core::log::time::LocalOffset {
        &self.local_offset
    }

    /// 共享卡库句柄（命令层用）。
    #[must_use]
    pub fn cards(&self) -> Arc<hm_data::cards::CardsDb> {
        Arc::clone(&self.cards)
    }

    pub(crate) fn rules(&self) -> Arc<RuleSet> {
        Arc::clone(&self.rules)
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
    /// `live` 只在监听真实增量时为真，离线回放不会自动改卡组库。
    pub fn feed_batches(&mut self, batches: &[LineBatch], live: bool) {
        for b in batches {
            match b.kind {
                LogKind::Power => self.feed_power(&b.lines, false),
                LogKind::Loading => self.feed_loading_batch(&b.lines, live),
                LogKind::Decks => self.feed_decks_batch(&b.lines, live),
            }
        }
    }

    /// 冷启动追赶 Power 回放的一批（watcher 的 `replay_power_stream_with_scenes` 交出的批次）。
    ///
    /// `Power` 走追赶模式，`Decks` 只读历史牌表。`Loading` 是按日志时间插进来的场景切换，
    /// **只喂观战兜底**（[`hm_core::log::power::PowerLogParser::on_scene_change`]）：
    /// 场景本身在追赶第 2 步已整批交给 Tracker（离场事件先于对局回放），这里不重放，
    /// 免得 Tracker 二次清场。
    ///
    /// 追赶时 LoadingScreen 先于 Power 整段回放，若观战兜底仅在实时路径运行，则兜底跑完后
    /// 观战标记才回放出来，追赶窗口内「陈旧观战 → 自己排队」的对局会被误按观战拦下。
    ///
    /// 第一个 Power 批次（可以是**空**批次）之前的场景切换早于「观战状态已确认」的起点，只推进场景
    /// 状态、不喂兜底，也不动观战标记的「见过」水位。起点由 watcher 按日志时间定（
    /// 见 [`crate::watcher::CatchupScenes::boundary`]）：反扫重放了观战标记时是那一行、挂追赶守卫时是
    /// 反扫窗口下界那一行——watcher 先发排在它之前的场景切换，再发一个空 Power 批次作信号；没有边界
    /// 时就是回放区间的第一行 Power。
    ///
    /// 为什么不按到达顺序：观战标记行是在这些切换之前单独重放的（`replay_spectate_marker`），时间上
    /// 却晚于其中一部分。把更早的「对战模式 → 对局」当成标记之后的切换喂兜底，会把真实的观战当成
    /// 陈旧的清掉；反过来把标记之后、回放起点之前的切换一律挡掉，窗口内第一局自己的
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
    /// 标志，或撤掉追赶守卫。
    fn note_catchup_scenes(&mut self, lines: &[String]) {
        for line in lines {
            if !self.line_guard.enter(LineSource::Loading, line) {
                continue;
            }
            let prev = self.catchup_scenes.scene().map(str::to_owned);
            let Some(LoadingEvent::Scene(scene)) = self.catchup_scenes.handle_line(line) else {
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

    /// 解析 Power 行并将事件交给 tracker；本批不负责追赶收口。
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
                // 毒行跳过；其余行先记在途，panic 时日志循环据此归因到这一行
                if !self.line_guard.enter(LineSource::Power, line) {
                    continue;
                }
                let before = events.len();
                p.handle_line_into(line, &mut events);
                // 本局片段：原文 + 这一行解析出的事件；纯内存（流式压缩），不做 IO
                if self.tracker.settings.save_replay_snippets {
                    self.snippets.observe_line(line, &events[before..], session);
                }
            }
            // 这一批的行都处理完了；之后投给 Tracker 的事件不归因到某一行
            self.line_guard.leave();
            // 「本局不记战绩」诊断与本地玩家更正等（真机缺陷 #7）：锁内只取走，锁外写日志
            (p.take_unrecorded_notes(), p.take_diag_notes())
        };
        // The client can deliver GameState before LoadingScreen confirms GAMEPLAY.
        // Animation channels may then be the only traffic until the player acts.
        let candidate_lines = if events.is_empty() {
            lines
                .iter()
                .filter(|line| {
                    !line.split_ascii_whitespace().nth(2).is_some_and(|method| {
                        method.starts_with("PowerTaskList.")
                            || method.starts_with("PowerProcessor.")
                    })
                })
                .count()
        } else {
            lines.len()
        };
        self.power_silence.on_power(candidate_lines, events.len());
        // Card queries read the tracker. A batch with no events can change log
        // diagnostics, but has supplied no new tracker evidence to a held tooltip.
        if !events.is_empty() {
            self.power_revision = self.power_revision.wrapping_add(1);
        }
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

    pub(crate) fn power_revision(&self) -> u64 {
        self.power_revision
    }

    /// 日志断点的「最近一局已结束」：按事件顺序，GameOver 置位、非重连开局清除。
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

    /// 断点交回的本局身份只给回放出的第一个开局：重连开局（同一局重打的 CREATE_GAME）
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

    /// watcher 预扫回放区间得出的追赶起始日；在首批追赶行之前调。
    pub fn set_catchup_day_hint(&mut self, hint: Option<hm_core::log::time::CatchupDayHint>) {
        self.tracker.set_catchup_day_hint(hint);
    }

    /// 冷启动追赶开始前：盘上已有片段的文件名主干（watcher 在日志线程上列目录得出）。
    /// 追赶期间这些局不开流式压缩；[`Engine::finish_power_catchup`] 清空。
    pub fn set_catchup_snippet_skips(&mut self, stems: std::collections::HashSet<String>) {
        self.snippets.set_existing_stems(stems);
    }

    /// 清空追赶专用状态并通知 tracker 收口，然后重算到期任务。
    pub fn finish_power_catchup(&mut self) {
        // 追赶收口：实时对局照常截取片段
        self.snippets
            .set_existing_stems(std::collections::HashSet::new());
        self.resume_identity = None;
        // 追赶期 LoadingScreen 先于 Power 整段回放，回放出的观战标记一律算旧的
        // （追赶窗口内的场景切换已按时间插进回放喂过兜底）
        lock_power(&self.power).settle_spectate_marks();
        self.reset_catchup_scenes();
        self.tracker.finish_power_catchup();
        self.arm_timers();
    }

    /// 设置追赶观战守卫；开启与结束必须配对。
    ///
    /// 走解析器独立的 `catchup_guard` 而不是 `set_spectating`：收口撤销守卫时
    /// 不能冲掉追赶回放里真实读到的「正在观战」。回放中晚于反扫窗口下界的「自己排队 → 对局」
    /// 会提前撤掉它（见 [`Engine::feed_catchup_batches`]）。
    pub fn set_spectate_guard(&mut self, begin: bool) {
        lock_power(&self.power).set_catchup_guard(begin);
    }

    /// 喂入 Decks 日志并收集竞技场开局码绑定使用的卡组块。
    pub fn feed_decks(&mut self, lines: &[String]) {
        self.feed_decks_batch(lines, false);
    }

    fn feed_decks_batch(&mut self, lines: &[String], live: bool) {
        // 行直接进 `Tracker`：它逐行调 [`DecksBridge::handle_line`]，产出 `queue` / `edit`
        // 块时自己触发 `syncDeck`（`library` 块不触发，口径在 hm-core 那一侧）。
        // Tracker 逐行拉取，过滤器在交出每一行之前记在途、跳过毒行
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
            if live
                && b.trigger == hm_core::log::decks::DeckTrigger::Edit
                && b.collection_id().is_some()
            {
                self.queue_collection_sync(CollectionSync::Saved(b.clone()));
            }
            if self.deck_blocks.len() >= ARENA_QUEUE_MAX {
                self.deck_blocks.remove(0);
            }
            self.deck_blocks.push(b);
        }
    }

    /// 每次场景变化都交给 Tracker（
    /// 只交最后一个会丢掉同一批里「离场 → 回场」的离场，上一局残留不清）。
    ///
    /// 场景切换与淡入同时推进 [`ClientTable`]。追赶第 2 步整批喂的也是这里，追赶收口时的
    /// 牌桌状态与实时逐行喂到同一位置时相同；兜底时限从处理到那一行起算，不按行内时刻。
    pub fn feed_loading(&mut self, lines: &[String]) {
        self.feed_loading_batch(lines, false);
    }

    fn feed_loading_batch(&mut self, lines: &[String], live: bool) {
        let mut changed = false;
        for line in lines {
            if !self.line_guard.enter(LineSource::Loading, line) {
                continue;
            }
            let prev = self.loading.scene().map(str::to_owned);
            let Some(event) = self.loading.handle_line(line) else {
                continue;
            };
            let scene = match event {
                LoadingEvent::Scene(scene) => scene,
                LoadingEvent::FadeInComplete => {
                    changed |= self.advance_client_table(self.client_table.on_fade_in_complete());
                    continue;
                }
            };
            if live
                && scene != "COLLECTIONMANAGER"
                && line.contains(" - prevMode=COLLECTIONMANAGER currMode=")
            {
                let decks = lock_decks(&self.decks).collection_decks().to_vec();
                if !decks.is_empty() {
                    self.queue_collection_sync(CollectionSync::Left {
                        session: self.tracker.log_session_key.clone(),
                        decks,
                    });
                }
            }
            let now = hm_data::clock::system_now_ms();
            self.advance_client_table(ClientTable::from_scene(&scene));
            self.client_table_due = (self.client_table == ClientTable::Loading)
                .then_some(now + CLIENT_TABLE_FADE_IN_FALLBACK_MS);
            // 自己排队进对局时清掉陈旧的观战标志（解析器的锁随语句结束放掉，
            // 下面 `Tracker::on_scene` 的清场回调会再锁一次）
            if lock_power(&self.power).on_scene_change(prev.as_deref(), &scene) {
                tracing::info!(
                    "[power] {} → GAMEPLAY：没有新的观战标记，按自己的对局处理（清陈旧观战标志）",
                    prev.as_deref().unwrap_or("?")
                );
            }
            self.power_silence.on_scene(Some(scene.as_str()), now);
            self.tracker.on_scene(Some(scene));
            changed = true;
        }
        self.line_guard.leave();
        if changed {
            self.arm_timers();
        }
    }

    /// 换牌桌状态；变了就标一次 `onChange`（只有它变时 Tracker 不会替我们标）。返回是否变了。
    fn advance_client_table(&mut self, next: ClientTable) -> bool {
        if next == self.client_table {
            return false;
        }
        if next != ClientTable::Loading {
            self.client_table_due = None;
        }
        self.client_table = next;
        self.signals.changed.store(true, Ordering::Release);
        true
    }

    /// 牌桌状态清回 `Unknown`（[`Engine::loading`] 复位时同步调）。
    fn reset_client_table(&mut self) {
        self.advance_client_table(ClientTable::Unknown);
    }

    /// 客户端牌桌状态（帧装配的留牌舞台门，[`crate::engine_host::EngineFrameInput::client_table`]）。
    #[must_use]
    pub fn client_table(&self) -> ClientTable {
        self.client_table
    }

    /// Arena.log：解析出的事件攒着，[`crate::drain::drain_engine`] 每拍
    /// [`Engine::take_arena_chunk`] 分块取走投给 `Stores::on_arena_event`。
    pub fn feed_arena(&mut self, lines: &[String], catchup: bool, now_ms: i64) {
        for line in lines {
            if !self.line_guard.enter(LineSource::Arena, line) {
                continue;
            }
            for ev in self.arena.handle_line(line, catchup, now_ms) {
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

    /// 更换日志会话目录。`anchor_ms` 是 `Power.log` 的 mtime。
    pub fn reset_session(&mut self, key: &str, anchor_ms: i64, arena_anchor: SessionAnchor) {
        self.set_log_anchor(anchor_ms);
        {
            let mut p = lock_power(&self.power);
            p.reset();
            p.reset_spectating();
        }
        self.loading.reset();
        self.reset_client_table();
        self.reset_catchup_scenes();
        self.power_silence = tail::PowerSilenceMonitor::default();
        self.arena.reset_with_anchor(Some(arena_anchor));
        self.snippets.reset();
        self.game_ended = false;
        self.last_recorded_key = None;
        self.resume_identity = None;
        self.tracker.reset_session(key);
    }

    /// 冷启动 Power 追赶回放中途读失败、下一拍整段重放之前：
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

    /// 文件被截断（炉石重开了同名文件）：只重置**被截断的那个**文件的解析器。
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
            self.reset_client_table();
        }
        if resets.arena {
            self.arena.reset();
        }
        self.arm_timers();
    }

    /// watcher 读好的 `Power.log` mtime（`Tracker::log_anchor` 的数据源）。
    pub fn set_log_anchor(&mut self, mtime_ms: i64) {
        *lock_keep(&self.log_anchor_ms, "Power.log 锚点") = mtime_ms;
    }

    /// 排一次「结算后 10 s 清场」与「解绑宽限」的到期时刻。
    fn arm_timers(&mut self) {
        let now = hm_data::clock::system_now_ms();
        let needs_clear = !self.tracker.cs.game.in_game && self.tracker.cs.game.result.is_some();
        self.post_game_due = if needs_clear {
            Some(self.post_game_due.unwrap_or(now + POST_GAME_CLEAR_MS))
        } else {
            None
        };
    }

    /// 日志根目录瞬时不可读：排一次解绑宽限。
    pub fn arm_detach(&mut self, now_ms: i64) {
        if self.detach_due.is_none() {
            self.detach_due = Some(now_ms + DETACH_GRACE_MS);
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
        if self.client_table_due.is_some_and(|due| now_ms >= due) {
            tracing::info!(
                "[loading] 进入 GAMEPLAY {} s 仍无 OnFadeInComplete，按牌桌已淡入放行留牌舞台",
                CLIENT_TABLE_FADE_IN_FALLBACK_MS / 1000
            );
            fired |= self.advance_client_table(self.client_table.on_fade_in_complete());
        }
        fired
    }

    /* ────────────────────── 出口 ────────────────────── */

    /// 取走「自上次以来 `onChange` 触发过没有」（驱动方据此决定要不要广播）。
    ///
    /// 另把 `hs.logIngestError` 的翻转算进来（见 [`Engine::take_ingest_changed_at`]）。
    pub fn take_changed(&mut self) -> bool {
        self.take_changed_at(hm_data::clock::system_now_ms())
    }

    /// [`Engine::take_changed`] 的可测版本：`now` 由调用方给（引擎定时器用上下文注入的时钟）。
    pub fn take_changed_at(&mut self, now: i64) -> bool {
        let changed = self.signals.changed.swap(false, Ordering::AcqRel);
        let ingest = self.take_ingest_changed_at(now);
        changed || ingest
    }

    /// `hs.logIngestError` 与上次交给驱动方的值不同吗（取走即记账）。
    ///
    /// 这一项在装帧时现算（watcher 降级 + 解析异常 + GAMEPLAY 无事件 + 竞技场积压），其中
    /// 「GAMEPLAY 有行无事件」按时间到点成立，而它的触发条件恰好是 tracker 零事件——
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

    fn queue_collection_sync(&mut self, event: CollectionSync) {
        const MAX_PENDING_COLLECTION_EVENTS: usize = 32;
        if self.collection_sync.len() == MAX_PENDING_COLLECTION_EVENTS {
            self.collection_sync.pop_front();
        }
        self.collection_sync.push_back(event);
    }

    /// 取走内存读到的竞技场牌集快照（→ `crate::arena_mem_deck::apply_memory_arena_deck`）。
    pub fn take_memory_arena_deck(&mut self) -> Option<hm_memory::protocol::ArenaDraft> {
        self.mem_arena_deck.take()
    }

    /// 本局是否已有结果（`game.result` 非空；OBS 停录判据）。
    ///
    /// `game_vm` 的 `result` 原样取自会话里的 `game`，不必为这一个字段装整份快照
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

    /// 日志断点要的引擎事实。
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

    /// 日志断点从同一局重打的 `CREATE_GAME` 起回放之前，交回断线前的本局身份。
    /// 等回放出的第一个开局再决定交不交给 Tracker（见 `seed_resumed_game`）。
    pub fn resume_game_identity(&mut self, identity: hm_core::tracker::reconnect::GameIdentity) {
        self.resume_identity = Some(identity);
    }

    /// 战棋榜循环的两个判据：是否战棋局（= 快照的 `bg` 非空：战棋 VM 只在
    /// `bg_mode` 时给出）与 `game.gameType`。
    #[must_use]
    pub fn bg_leaderboard_probe(&self) -> (bool, Option<String>) {
        (
            self.tracker.bg.bg_mode,
            self.tracker.cs.meta.game_type.clone(),
        )
    }

    /// HTTP 覆盖页使用的 `deck` VM；只计算这一段，口径与快照的 `deck` 相同。
    #[must_use]
    pub fn deck_vm(&self) -> Option<hm_contract::types::DeckVM> {
        self.tracker.deck_vm()
    }

    /// 竞技场对局的（模式, 我方职业），用作 `metaStats` 叠加竞技场胜率的键；
    /// 非竞技场对局返回 `None`。
    #[must_use]
    pub fn arena_meta_keys(&self) -> Option<(hm_contract::types::ArenaMode, Option<String>)> {
        let mode = hm_data::arena::runs::arena_mode_from_game_type(
            self.tracker.cs.meta.game_type.as_deref(),
        )?;
        Some((
            mode,
            self.tracker.class_of_player(self.tracker.cs.my_player_id),
        ))
    }

    /// 我方当前英雄技能卡号（竞技场局内预取 / 命中 `{class}-{heroPower}` 分表用）。
    #[must_use]
    pub(crate) fn my_hero_power_card_id(&self) -> Option<String> {
        self.tracker.my_hero_power_card_id()
    }

    /// 一拍的全部产出，由 actor 一次取齐并投递到持久化队列。
    #[must_use]
    pub fn drain(&mut self) -> EngineDrain {
        let matches = self.take_matches();
        let record_friendly = self.tracker.settings.record_friendly_matches;
        if let Some(key) = persisted_key(matches.iter(), record_friendly) {
            self.last_recorded_key = Some(key);
        }
        // 片段只跟着要落库的战绩走（好友局关了记录就不留片段）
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
            collection_sync: std::mem::take(&mut self.collection_sync),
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
    pub fn log_ingest_error_at(&self, now: i64) -> Option<String> {
        let report = lock_power(&self.power).parse_error_report();
        let mut text = tail::log_ingest_error_text(self.watcher_error.as_deref(), report.as_ref());
        // LoadingScreen 说在对局里、Power.log 在涨、解析器零事件
        if let Some(lines) = self.power_silence.alert(now) {
            let note = tail::power_silence_text(lines);
            text = Some(text.map_or_else(|| note.clone(), |t| format!("{t}; {note}")));
        }
        // 判为毒行、此后跳过的行（英文诊断串，同上只进悬停与日志）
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
        // 竞技场事件队列的降级标记：竞技场事件积压触顶、整份丢过快照。与其余几段同为英文诊断串
        // （界面文案走 `hs.logIngestIssues` + i18n，这里只进悬停提示与日志）
        let note = format!(
            "Arena.log: event backlog full, dropped {} oldest events",
            self.arena_dropped
        );
        Some(text.map_or_else(|| note.clone(), |t| format!("{t}; {note}")))
    }

    /// `hs.logIngestIssues`：与 [`Engine::log_ingest_error_at`] 同一组问题的结构化形态。
    ///
    /// 宿主不再拼句子：渲染层按 `kind` 取 i18n 模板、代入 `n` / `file`，`detail` 只进悬停提示。
    /// 旧实现把 watcher 的英文串、解析器的英文串与竞技场积压的中文串（全角分号）拼成一句，
    /// 两种语言的界面都会出现混语言长句。
    #[must_use]
    pub fn log_ingest_issues_at(&self, now: i64) -> Vec<hm_contract::types::IngestIssue> {
        use hm_contract::types::{IngestIssue, IngestIssueKind};
        let mut out = self.watcher_issues.clone();
        if let Some(report) = lock_power(&self.power).parse_error_report() {
            out.push(IngestIssue {
                kind: IngestIssueKind::ParseErrors,
                n: i64::from(report.count),
                file: "Power.log".to_string(),
                detail: Some(report.last.chars().take(120).collect()),
            });
        }
        if let Some(lines) = self.power_silence.alert(now) {
            out.push(IngestIssue {
                kind: IngestIssueKind::PowerSilent,
                n: i64::try_from(lines).unwrap_or(i64::MAX),
                file: "Power.log".to_string(),
                detail: None,
            });
        }
        if self.arena_dropped > 0 {
            out.push(IngestIssue {
                kind: IngestIssueKind::ArenaDropped,
                n: i64::try_from(self.arena_dropped).unwrap_or(i64::MAX),
                file: "Arena.log".to_string(),
                detail: None,
            });
        }
        for (src, n) in self.line_guard.skipped() {
            out.push(IngestIssue {
                kind: IngestIssueKind::LinesSkipped,
                n: i64::from(n),
                file: src.file().to_string(),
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

    /// watcher 侧的降级问题（结构化，与 [`Engine::set_watcher_error`] 同源同时调用）。
    pub fn set_watcher_issues(&mut self, issues: Vec<hm_contract::types::IngestIssue>) {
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

    /// `AppState` 的对局态部分（`deck` / `opp` / `game` 等引擎字段）。
    ///
    /// `hs` 段由 [`crate::app::build_hs_vm_with`] 拼、[`crate::app::compose_frame`] 合进帧；`settings` / `seq` /
    /// `lang` 同理。
    #[must_use]
    pub fn state_snapshot(&mut self) -> AppState {
        let session = self.session_recap();

        // 本局可用种族只有内存给得出（日志里的 BACON_SUBSET_* 挂在随从上），写进战棋会话，
        // 随从池按它过滤、BgVM.availableRaces 同一份
        if let Some(races) = self.mem.as_ref().and_then(|m| m.bg_races.clone()) {
            self.tracker.note_bg_memory_races(&races);
        }
        let mut bg = self.tracker.bg_vm();
        // 内存商店覆盖日志商店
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
        // 主播遮罩主贴片的 20 s 窗口。两个起点都是事件时刻记下的墙钟（本局开始 / 设置下发），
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
            secrets: self
                .tracker
                .secrets_vm_focused(self.focused_opp_secret_eid())
                .0,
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
    /// 追赶期间照常发布。
    #[must_use]
    pub fn session_recap(&self) -> Option<hm_contract::types::SessionRecapVM> {
        self.tracker
            .settings
            .show_session
            .then(|| self.tracker.session_vm(&self.session_rows))
    }

    /// `bgPool` 分片：`pool` 是本帧 [`Engine::state_snapshot`] 取出的随从池。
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
                Some(p) => {
                    ShardValue::by_content(serde_json::to_value(p).expect("BgPoolVM 是契约结构体"))
                }
                None => ShardValue::versioned(0, Arc::new(serde_json::Value::Null)),
            };
        };
        if let Some((memo, shard)) = &self.bg_pool_shard {
            if *memo == id {
                return shard.clone();
            }
        }
        // 给 `null` 会让这一局的随从池在界面上整片消失，直到池身份再变
        let value = serde_json::to_value(pool).expect("BgPoolVM 是契约结构体");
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

/* ═════════════════════════ 命令层的动作 ═════════════════════════ */

// 只在引擎线程上调：`crate::engine_host::EngineHost` 发布事实与帧时读，执行导入 / 清除 / 奥秘命令时写。
impl Engine {
    /// 本地玩家 BattleTag（主播模式脱敏时要保住「我」自己那一格）。
    #[must_use]
    pub fn local_player_name(&self) -> Option<String> {
        self.tracker.local_player_name().map(str::to_owned)
    }

    /// 内存读卡正在悬停的敌方奥秘实体 ID（含未揭示与已知奥秘球；`secrets_vm_focused` 内部校验 `active_secrets` 归属）。
    #[must_use]
    pub fn focused_opp_secret_eid(&self) -> Option<i64> {
        self.mem_reader()
            .and_then(|m| m.hover_context.as_ref())
            .filter(|ctx| ctx.side == hm_contract::types::MatchSide::Opp)
            .and_then(|ctx| ctx.entity_id)
    }

    /// 当前悬停命中的敌方活跃奥秘球槽位 `(1-based 序号, 在场奥秘总数)`。
    #[must_use]
    pub fn focused_secret_slot(&self) -> Option<(usize, usize)> {
        self.tracker
            .secrets_vm_focused(self.focused_opp_secret_eid())
            .1
    }

    /// 按当前悬停聚焦的敌方奥秘球计算候选元数据（未聚焦时为全部活跃槽位汇总）。
    #[must_use]
    pub fn focused_secret_cand_meta(&self) -> Vec<hm_contract::opp_panel::SecretCandMetaVM> {
        self.tracker
            .secret_cand_meta_focused(self.focused_opp_secret_eid())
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

    /// 导入卡组并返回错误码，`None` = 成功。tracker 只有「卡组码抠不出 / 解不开」这一种失败（`invalid`）。
    pub fn import_deck(&mut self, text: &str) -> Option<IpcErrorCode> {
        self.tracker
            .set_active_deck(text)
            .err()
            .map(|_| IpcErrorCode::Invalid)
    }

    /// 手动导入对手卡组（同上）。
    pub fn import_opponent_deck(&mut self, text: &str) -> Option<IpcErrorCode> {
        self.tracker
            .import_opponent_deck(text)
            .err()
            .map(|_| IpcErrorCode::Invalid)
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

/// `hm_memory::Frame` → `hs.memReader`。
///
/// **不含 `hsWindow`**：跟窗那一路由 [`crate::memory::spawn_window_tracker`] 独占
/// 窗口句柄不进入下发的内存读取快照。
#[must_use]
pub fn frame_to_mem_reader(frame: &hm_memory::Frame) -> MemReaderVM {
    let mut vm = MemReaderVM {
        attached: frame.attached,
        scene: frame.scene.map(i64::from),
        bg_rating: frame.bg_rating.map(i64::from),
        bg_duos_rating: frame.bg_duos_rating.map(i64::from),
        // 偏移失准时读出的是垃圾串：一律过卡 id 形状校验
        hover_card_id: frame
            .hover_card
            .clone()
            .filter(|id| hm_data::arena_pick_score::is_arena_card_id(id)),
        offsets_suspect: (frame.diag == Some(hm_memory::protocol::DIAG_OFFSETS_SUSPECT))
            .then_some(true),
        // 权限被拒与「没读到三张候选」的诊断串进 VM，状态页 / 竞技场舞台据此说出原因
        access_denied: (frame.diag == Some(hm_memory::protocol::DIAG_ACCESS_DENIED))
            .then_some(true),
        arena_miss: frame.arena_miss.clone().filter(|m| !m.is_empty()),
        ..MemReaderVM::default()
    };
    if let Some(rank) = frame.rank.as_ref() {
        vm.rank = format_rank(rank);
        vm.rank_detail = rank_detail(rank);
    }
    // 竞技场候选 / 战棋商店过卡 id 形状校验：侧车偏移失准时垃圾串不进评分与商店显示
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
        vm.arena_selection_mode = draft.underground_active.map(|active| match active {
            true => ArenaMode::Underground,
            false => ArenaMode::Normal,
        });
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

/// 偏移失准（`offsetsSuspect`）时不采信 mono 里读出的卡 id：竞技场候选 / 礼包 / 弹层、
/// 战棋商店、悬停卡一律丢掉。
///
/// 上面的形状校验与侧车源端 `looks_like_card_id` 同一谓词，挡不住偏移失准时读到的字段名 /
/// 枚举名（`Default`、`m_minions` 都「长得像 id」）；宿主这一层手里没有卡库，能做的只有「疑点期
/// 不采信」。场景 / 段位 / 战棋分 / 部落不是卡 id，照常下发（状态页要靠它们判断偏移是否恢复）。
/// 锁存的疑点（后续帧不再带 `diag`）由 [`crate::memory`] 的读取线程同样调用本函数。
pub(crate) fn drop_untrusted_reads(vm: &mut MemReaderVM) {
    vm.arena_choices = None;
    vm.arena_packages = None;
    vm.arena_package_popup = None;
    vm.arena_selection_mode = None;
    vm.bg_shop = None;
    vm.hover_card_id = None;
    vm.hover_context = None;
    vm.hover_anchor = None;
}

/// 段位诊断文本：`标准段X★Y / 狂野传奇#N`。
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

/// 从日志段位行生成分档详情：`legend <= 0` 不算数；三项全无即整档缺省。
///
/// 侧车的 `stars` 是 `StarLevel`（1–50）：带上量程标记 `starScale = 50`，落库后据此与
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

// 定时器编排位于 `engine_timers.rs`：它读取 AppContext 并安排落库 / 广播，
// Engine 只保存到期状态，不反向依赖 app / context。

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
