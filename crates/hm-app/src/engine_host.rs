//! 单写者引擎线程。输入有界排队，帧装配只克隆已发布的完整快照。
//! 引擎修订号由本线程生成；全局状态 seq 仍在 Broadcaster 采齐各数据面后生成。
//! 生产入口均为具体命令，窗口、网络、设置持久化不借用引擎。

use crate::engine::{CheckpointGame, Engine, EngineDrain, SessionRow, TruncationResets};
use crate::lock_order::{LockRank, OrderedRwLock};
use hm_contract::ipc::IpcErrorCode;
use hm_contract::types::{AppSettings, ArenaMode, CatchupVM, DeckVM, IngestIssue, MemReaderVM};
use hm_data::cloud::service::ArenaDiscoverSamples;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
mod frame;
pub use frame::{EngineFrameInput, EngineHsInput};

/* ─────────────────────────── 发布槽 ─────────────────────────── */

/// 发布槽：写者整份换新，读者克隆一个 `Arc`（FrameHub 的积木）。
///
/// 读写锁只护着一个指针：持锁时间是一次 `Arc` 克隆 / 替换。**叶子**，持着它不取任何别的锁；
/// 带秩（[`LockRank::FrameHub`]，锁序最后）：actor 发布、`Ctx` 锁内读都是正序，
/// 持着它再取其他已登记秩的锁，会在 debug 构建里当场报出逆序。
#[derive(Debug)]
pub struct Published<T> {
    slot: OrderedRwLock<Arc<T>>,
}

impl<T> Published<T> {
    #[must_use]
    pub fn new(value: T) -> Self {
        Self {
            slot: OrderedRwLock::new(LockRank::FrameHub, Arc::new(value)),
        }
    }

    /// 当前值。
    #[must_use]
    pub fn load(&self) -> Arc<T> {
        Arc::clone(&self.slot.read())
    }

    /// 整份换新。
    pub fn store(&self, value: T) {
        *self.slot.write() = Arc::new(value);
    }
}

impl<T: Default> Default for Published<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

/* ─────────────────────────── 引擎事实 ─────────────────────────── */

/// 引擎每次写完发布的一份小快照。读者要的都是这几项，读它们不必排引擎线程的队。
///
/// 实时输入写完后与引擎一致；历史追赶期间，对局字段保持最后的稳定值，避免历史局触发窗口 /
/// OBS 等副作用。场景、卡组码与竞技场选牌字段照常更新，追赶期间导入 / 清除卡组立即可见。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EngineFacts {
    /// 引擎已装配（`false` = 冷启动装配前）
    pub installed: bool,
    /// 发布时的引擎修订号（[`EngineHost::revision`]）
    pub revision: u64,
    /// `LoadingScreen` 的当前场景
    pub scene: Option<String>,
    /// 对局进行中（悬浮层显隐 / OBS 开录 / 「等新对局」闩）
    pub in_game: bool,
    /// 对局中且轮到我方（任务栏闪烁）
    pub my_turn: bool,
    /// 本局已有结果（OBS 停录）
    pub game_has_result: bool,
    /// Capture identity for read-only assembly input; rewind changes generation.
    pub assembly_match_started_at: Option<i64>,
    pub local_player_id: Option<i64>,
    pub assembly_generation: u64,
    /// 内存侧车读到三选一候选（悬浮层显隐的 `arena_drafting`）
    pub arena_has_draft_choices: bool,
    /// 战棋局（战棋榜循环判据之一）
    pub bg_mode: bool,
    /// `game.gameType`（战棋榜循环判据之二；Duo 取 Duo 榜）
    pub game_type: Option<String>,
    /// 当前卡组码（热键「下一套」、剪贴板监听）
    pub deck_code: Option<String>,
    /// 竞技场对局的（模式, 我方职业）：`metaStats` 叠竞技场胜率的键
    pub arena_meta_keys: Option<(ArenaMode, Option<String>)>,
    /// 我方当前英雄技能卡号（竞技场局内优先预取 `{class}-{heroPower}` 专属分表）
    pub arena_hero_power: Option<String>,
    /// 内存侧车那一帧的三选一候选 / 礼包子卡 / 礼包弹层（`hs.arenaOffer` 的入参）
    pub arena_choices: Option<Vec<String>>,
    pub arena_packages: Option<Vec<Vec<String>>>,
    pub arena_package_popup: Option<Vec<String>>,
    /// 最近一局的游戏客户端 build（补丁日自检）
    pub build_number: Option<i64>,
}

impl EngineFacts {
    fn of(engine: &Engine, revision: u64) -> Self {
        let (bg_mode, game_type) = engine.bg_leaderboard_probe();
        let mem = engine.mem_reader();
        EngineFacts {
            installed: true,
            revision,
            scene: engine.scene(),
            in_game: engine.in_game(),
            my_turn: engine.my_turn(),
            game_has_result: engine.game_has_result(),
            assembly_match_started_at: engine.tracker().match_started_at(),
            local_player_id: engine.tracker().local_player_id(),
            assembly_generation: engine.tracker().assembly_generation(),
            arena_has_draft_choices: engine.arena_has_draft_choices(),
            bg_mode,
            game_type,
            deck_code: engine.deck_code(),
            arena_meta_keys: engine.arena_meta_keys(),
            arena_hero_power: engine.my_hero_power_card_id(),
            arena_choices: mem.and_then(|m| m.arena_choices.clone()),
            arena_packages: mem.and_then(|m| m.arena_packages.clone()),
            arena_package_popup: mem.and_then(|m| m.arena_package_popup.clone()),
            build_number: engine.tracker().cs.meta.build_number,
        }
    }

    /// 战棋榜循环的两个判据（与 [`Engine::bg_leaderboard_probe`] 同口径）。
    #[must_use]
    pub fn bg_leaderboard_probe(&self) -> (bool, Option<String>) {
        (self.bg_mode, self.game_type.clone())
    }
}

/// 最近一次发布的引擎事实与完整快照。
#[derive(Debug, Default)]
pub struct FrameHub {
    facts: Published<EngineFacts>,
    snapshot: Published<EngineFrameInput>,
}

/// 一次日志动作；同批截断、锚点与日志输入不可拆成可交错的消息。
#[derive(Debug)]
pub enum LogInput {
    Detach(i64),
    Reset {
        key: String,
        power_anchor: i64,
        arena_anchor: hm_core::log::arena::SessionAnchor,
    },
    Progress(Option<CatchupVM>),
    SpectateGuard(bool),
    Poll {
        resets: TruncationResets,
        error: Option<String>,
        issues: Vec<IngestIssue>,
        anchor: i64,
        arena: Vec<String>,
        batches: Vec<hm_core::log::tail::LineBatch>,
        now: i64,
    },
    IngestStatus {
        error: Option<String>,
        issues: Vec<IngestIssue>,
        now: i64,
    },
    Loading(Vec<String>),
    Arena {
        lines: Vec<String>,
        now: i64,
    },
    Power(Vec<String>),
    Decks(Vec<String>),
    CatchupBatches {
        anchor: i64,
        batches: Vec<hm_core::log::tail::LineBatch>,
    },
    DayHint(Option<hm_core::log::time::CatchupDayHint>),
    SnippetSkips(std::collections::HashSet<String>),
    /// 日志断点的恢复起点之前交回断线前的本局身份。
    ResumeGame(hm_core::tracker::reconnect::GameIdentity),
    RestartCatchup,
    FinishCatchup {
        rest: Vec<String>,
        guard: bool,
        error: Option<String>,
        issues: Vec<IngestIssue>,
    },
}

/// 一次日志动作的投递结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ingested {
    /// 引擎执行了这次输入。未装配、已停止时为 `false`：这批行没有进解析器，日志断点不能越过它们。
    pub delivered: bool,
    /// 需要广播（`Poll` / `IngestStatus` 的变化判定；其余输入恒为 `false`）。
    pub changed: bool,
    /// 执行之后的日志断点事实。
    pub game: CheckpointGame,
}

/// 常驻服务只提供时钟、通知与已有持久化队列；引擎线程不执行 IO。
pub struct RuntimeHooks {
    pub persister: Option<crate::engine_persist::DrainPersister>,
    pub now: Box<dyn Fn() -> i64 + Send + Sync>,
    pub changed: Box<dyn Fn() + Send + Sync>,
    pub health: Box<dyn Fn(Result<(), String>) + Send + Sync>,
}

impl std::fmt::Debug for RuntimeHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuntimeHooks")
            .field("persister", &self.persister)
            .finish_non_exhaustive()
    }
}

enum Command {
    Install(Box<Engine>),
    Log(LogInput),
    NoteLinePanic,
    Memory(Box<(Option<MemReaderVM>, Option<hm_memory::protocol::ArenaDraft>)>),
    Assembly(Option<Box<hm_core::tracker::live_assemble::LiveAssembly>>),
    ClearAssembly,
    NextDeck(Vec<String>),
    Import(String, bool),
    Clear(bool),
    Secret(String),
    CounterPreview(
        hm_contract::counters::SpecialCounterId,
        hm_contract::types::CardQueryContext,
    ),
    CardRelated(String, Option<hm_contract::types::CardQueryContext>, bool),
    SessionPins(hm_core::bg::panel::BgPins),
    Tick(i64),
    Drain(Option<crate::engine_persist::DrainPersister>),
    PersistAfterDrain(
        Option<crate::engine_persist::DrainPersister>,
        crate::engine_persist::PersistJob,
    ),
    Runtime(RuntimeHooks),
    Wake,
    Stop,
    #[cfg(test)]
    Pause(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>),
    #[cfg(test)]
    TakeFixture,
    #[cfg(test)]
    RestoreFixture(Box<Engine>, bool),
}

enum Reply {
    Unit,
    Logged(Ingested),
    Changed(bool),
    Error(Option<IpcErrorCode>),
    NextDeck(Result<bool, IpcErrorCode>),
    Offset(hm_core::log::time::LocalOffset),
    Poison(Option<crate::line_guard::LineSource>),
    CardRelated(Box<hm_core::tracker::card_details::CardRelatedContext>),
    CounterDetail(Box<Option<hm_contract::types::CardDetailVM>>),
    Drains(Vec<EngineDrain>),
    PersistFallback(Vec<EngineDrain>, crate::engine_persist::PersistJob),
    #[cfg(test)]
    Fixture(Option<Box<Engine>>),
}
type CommandResult = Result<Reply, Box<dyn std::any::Any + Send>>;
struct Envelope {
    command: Command,
    reply: oneshot::Sender<CommandResult>,
}

type ArenaLegendaryBucketsPair = (
    Arc<hm_core::tracker::ArenaBucketReference>,
    Arc<hm_core::tracker::ArenaBucketReference>,
);

/// 仅派生快照可覆盖旧值：它们不含日志事件或需要落库的内存帧。
#[derive(Default)]
struct PendingInputs {
    settings: Option<(u64, AppSettings)>,
    rows: Option<(i64, Arc<Vec<SessionRow>>)>,
    cards: Option<(u64, Arc<hm_data::cards::CardsDb>, String)>,
    discover: Option<Arc<ArenaDiscoverSamples>>,
    arena_legendary_buckets: Option<ArenaLegendaryBucketsPair>,
}

pub struct EngineHost {
    tx: mpsc::Sender<Envelope>,
    hub: Arc<FrameHub>,
    pending: Arc<Mutex<PendingInputs>>,
    #[cfg(test)]
    fixture: crate::lock_order::OrderedMutex<()>,
}
impl std::fmt::Debug for EngineHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineHost")
            .field("revision", &self.revision())
            .finish_non_exhaustive()
    }
}
impl Default for EngineHost {
    fn default() -> Self {
        Self::new()
    }
}
impl EngineHost {
    #[must_use]
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel(64);
        let hub = Arc::new(FrameHub::default());
        let pending = Arc::new(Mutex::new(PendingInputs::default()));
        let actor_hub = Arc::clone(&hub);
        let actor_pending = Arc::clone(&pending);
        if let Err(error) = std::thread::Builder::new()
            .name("hm-engine".into())
            .spawn(move || {
                tauri::async_runtime::block_on(Actor::new(actor_hub, actor_pending).run(rx));
            })
        {
            tracing::error!("[engine] 引擎线程启动失败：{error}");
        }
        Self {
            tx,
            hub,
            pending,
            #[cfg(test)]
            fixture: crate::lock_order::OrderedMutex::new(LockRank::Engine, ()),
        }
    }
    #[must_use]
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }
    async fn request(&self, command: Command) -> Option<Reply> {
        let (reply, receive) = oneshot::channel();
        self.tx.send(Envelope { command, reply }).await.ok()?;
        match receive.await.ok()? {
            Ok(reply) => Some(reply),
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }
    /// 同步入口供专用线程、主线程或阻塞池调用。异步任务使用 request；不得在
    /// current_thread runtime 的任务里同步等待。watcher 驱动所用的 Tauri runtime 为 multi_thread。
    fn call(&self, command: Command) -> Option<Reply> {
        let call = || {
            let (reply, receive) = oneshot::channel();
            self.tx.blocking_send(Envelope { command, reply }).ok()?;
            match receive.blocking_recv().ok()? {
                Ok(reply) => Some(reply),
                Err(payload) => std::panic::resume_unwind(payload),
            }
        };
        // watcher 的独立线程用 block_on 驱动追赶；进入运行时的同步入口须显式声明阻塞段。
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::block_in_place(call)
        } else {
            call()
        }
    }
    pub fn install(&self, engine: Engine) {
        let _ = self.call(Command::Install(Box::new(engine)));
    }
    pub fn start_runtime(&self, hooks: RuntimeHooks) {
        let _ = self.call(Command::Runtime(hooks));
    }
    #[must_use]
    pub fn snapshot(&self) -> Arc<EngineFrameInput> {
        self.hub.snapshot.load()
    }
    #[must_use]
    pub fn facts(&self) -> Arc<EngineFacts> {
        self.hub.facts.load()
    }
    /// 引擎线程已不再接收输入（退出时 [`EngineHost::stop`] 之后，或线程已退出）。
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.tx.is_closed()
    }
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.facts().revision
    }
    #[must_use]
    pub fn latest_deck_vm(&self) -> Option<DeckVM> {
        self.snapshot().snapshot.deck.clone()
    }
    #[must_use]
    pub fn deck_code(&self) -> Option<String> {
        self.facts().deck_code.clone()
    }
    /// 执行一次日志动作。断点事实取自引擎线程（历史追赶期公开 facts 刻意不发布旧对局状态）。
    pub fn ingest(&self, input: LogInput) -> Ingested {
        match self.call(Command::Log(input)) {
            Some(Reply::Logged(ingested)) => ingested,
            _ => Ingested::default(),
        }
    }
    pub fn reset_session(
        &self,
        key: String,
        power_anchor: i64,
        arena_anchor: hm_core::log::arena::SessionAnchor,
    ) -> Option<hm_core::log::time::LocalOffset> {
        match self.call(Command::Log(LogInput::Reset {
            key,
            power_anchor,
            arena_anchor,
        })) {
            Some(Reply::Offset(offset)) => Some(offset),
            _ => None,
        }
    }
    pub fn note_line_panic(&self) -> Option<crate::line_guard::LineSource> {
        match self.call(Command::NoteLinePanic) {
            Some(Reply::Poison(source)) => source,
            _ => None,
        }
    }
    pub fn set_memory(
        &self,
        vm: Option<MemReaderVM>,
        deck: Option<hm_memory::protocol::ArenaDraft>,
    ) -> bool {
        matches!(
            self.call(Command::Memory(Box::new((vm, deck)))),
            Some(Reply::Changed(true))
        )
    }
    pub fn set_assembly(
        &self,
        state: Option<hm_core::tracker::live_assemble::LiveAssembly>,
    ) -> bool {
        matches!(
            self.call(Command::Assembly(state.map(Box::new))),
            Some(Reply::Changed(true))
        )
    }
    /// 撤掉内存拼装快照、不标隐藏（[`crate::engine::Engine::clear_live_assembly`]）。
    pub fn clear_assembly(&self) -> bool {
        matches!(
            self.call(Command::ClearAssembly),
            Some(Reply::Changed(true))
        )
    }
    pub fn set_cards(&self, revision: u64, cards: Arc<hm_data::cards::CardsDb>, locale: String) {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending
            .cards
            .as_ref()
            .is_none_or(|(old, _, _)| revision >= *old)
        {
            pending.cards = Some((revision, cards, locale));
        }
        drop(pending);
        self.wake();
    }
    pub fn set_discover(&self, samples: Option<Arc<ArenaDiscoverSamples>>) {
        if let Some(samples) = samples {
            self.pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .discover = Some(samples);
            self.wake();
        }
    }
    pub fn set_arena_legendary_buckets(
        &self,
        normal: Option<Arc<hm_core::tracker::ArenaBucketReference>>,
        underground: Option<Arc<hm_core::tracker::ArenaBucketReference>>,
    ) {
        if normal.is_some() || underground.is_some() {
            self.pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .arena_legendary_buckets =
                Some((normal.unwrap_or_default(), underground.unwrap_or_default()));
            self.wake();
        }
    }
    pub fn next_deck(&self, codes: Vec<String>) -> Result<bool, IpcErrorCode> {
        match self.call(Command::NextDeck(codes)) {
            Some(Reply::NextDeck(result)) => result,
            _ => Err(IpcErrorCode::Unavailable),
        }
    }
    pub fn set_session_pins(&self, pins: hm_core::bg::panel::BgPins) {
        let _ = self.call(Command::SessionPins(pins));
    }
    pub async fn card_related_async(
        &self,
        id: String,
        query: Option<hm_contract::types::CardQueryContext>,
        opponent_row: bool,
    ) -> hm_core::tracker::card_details::CardRelatedContext {
        // 引擎不可用时没有对局上下文可用，但本卡的静态母卡 / 衍生物照样成立
        let fallback = hm_core::tracker::card_details::CardRelatedContext {
            effect_id: Some(id.clone()),
            ..Default::default()
        };
        match self
            .request(Command::CardRelated(id, query, opponent_row))
            .await
        {
            Some(Reply::CardRelated(related)) => *related,
            _ => fallback,
        }
    }
    pub async fn counter_preview_async(
        &self,
        id: hm_contract::counters::SpecialCounterId,
        query: hm_contract::types::CardQueryContext,
    ) -> Option<hm_contract::types::CardDetailVM> {
        match self.request(Command::CounterPreview(id, query)).await {
            Some(Reply::CounterDetail(detail)) => *detail,
            _ => None,
        }
    }

    pub async fn import_deck_async(&self, text: String, opponent: bool) -> Option<IpcErrorCode> {
        match self.request(Command::Import(text, opponent)).await {
            Some(Reply::Error(error)) => error,
            _ => Some(IpcErrorCode::Unavailable),
        }
    }
    pub async fn clear_deck_async(&self, opponent: bool) {
        let _ = self.request(Command::Clear(opponent)).await;
    }
    pub async fn toggle_secret_async(&self, id: String) {
        let _ = self.request(Command::Secret(id)).await;
    }
    /// 阻塞池里的同步入口（按战绩导入对手卡组）；异步任务用 [`EngineHost::import_deck_async`]。
    pub fn import_opponent_deck(&self, text: &str) -> Option<IpcErrorCode> {
        match self.call(Command::Import(text.to_string(), true)) {
            Some(Reply::Error(error)) => error,
            _ => Some(IpcErrorCode::Unavailable),
        }
    }
    /// 从外部驱动一拍定时器；生产的节拍在引擎线程内直接执行同一条命令（`start_runtime`）。
    #[cfg(test)]
    pub fn tick(&self, now: i64) -> bool {
        matches!(self.call(Command::Tick(now)), Some(Reply::Changed(true)))
    }
    pub fn drain_to(
        &self,
        persister: Option<crate::engine_persist::DrainPersister>,
    ) -> Vec<EngineDrain> {
        match self.call(Command::Drain(persister)) {
            Some(Reply::Drains(drains)) => drains,
            _ => Vec::new(),
        }
    }
    /// 同一命令先排既有产出再排写作业。这里只等待入队确认，真实 IO 回包由作业负责。
    /// 无队列或队列退出时把未入队的产出与作业一起交回宿主，按原序在阻塞线程执行。
    pub(crate) fn persist_after_drain(
        &self,
        persister: Option<crate::engine_persist::DrainPersister>,
        job: crate::engine_persist::PersistJob,
    ) -> Option<(Vec<EngineDrain>, crate::engine_persist::PersistJob)> {
        match self.call(Command::PersistAfterDrain(persister, job)) {
            Some(Reply::PersistFallback(drains, job)) => Some((drains, job)),
            _ => None,
        }
    }
    /// CLI dump 等显式等待派生输入的读点；普通帧只读已发布快照。
    pub fn publish_pending(&self) {
        let _ = self.call(Command::Wake);
    }
    fn wake(&self) {
        let (reply, _) = oneshot::channel();
        // 满队列已有可唤醒的工作；actor 每次收件都会检查派生输入槽。
        let _ = self.tx.try_send(Envelope {
            command: Command::Wake,
            reply,
        });
    }
    pub fn apply_settings(&self, revision: u64, settings: AppSettings) {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending
            .settings
            .as_ref()
            .is_none_or(|(old, _)| revision >= *old)
        {
            pending.settings = Some((revision, settings));
        }
        drop(pending);
        self.wake();
    }
    pub fn set_session_rows(&self, revision: i64, rows: Arc<Vec<SessionRow>>) {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending
            .rows
            .as_ref()
            .is_none_or(|(old, _)| revision >= *old)
        {
            pending.rows = Some((revision, rows));
        }
        drop(pending);
        self.wake();
    }
    /// 关闭接收端并处理所有已接受输入。返回最后未能入持久化队列的产出。
    pub fn stop(&self, timeout: Duration) -> Option<Vec<EngineDrain>> {
        let stop = || {
            tauri::async_runtime::block_on(async {
                match tokio::time::timeout(timeout, self.request(Command::Stop))
                    .await
                    .ok()
                    .flatten()?
                {
                    Reply::Drains(drains) => Some(drains),
                    _ => None,
                }
            })
        };
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::block_in_place(stop)
        } else {
            stop()
        }
    }
    #[cfg(test)]
    pub fn with<R>(&self, f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
        self.fixture_access(true, f)
    }
    #[cfg(test)]
    pub fn read<R>(&self, f: impl FnOnce(&Engine) -> R) -> Option<R> {
        self.fixture_access(false, |engine| f(engine))
    }
    #[cfg(test)]
    fn fixture_access<R>(&self, changed: bool, f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
        let _fixture = self.fixture.lock();
        let Some(Reply::Fixture(Some(mut engine))) = self.call(Command::TakeFixture) else {
            return None;
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&mut engine)));
        let _ = self.call(Command::RestoreFixture(engine, changed));
        match result {
            Ok(value) => Some(value),
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }
}

struct Actor {
    engine: Option<Engine>,
    hub: Arc<FrameHub>,
    pending: Arc<Mutex<PendingInputs>>,
    hooks: Option<RuntimeHooks>,
    revision: u64,
    settings_revision: u64,
    rows_revision: i64,
    cards_revision: u64,
    dirty: bool,
    snapshot_day: Option<i64>,
    pending_drains: Vec<EngineDrain>,
}
impl Actor {
    fn new(hub: Arc<FrameHub>, pending: Arc<Mutex<PendingInputs>>) -> Self {
        Self {
            engine: None,
            hub,
            pending,
            hooks: None,
            revision: 0,
            settings_revision: 0,
            rows_revision: -1,
            cards_revision: 0,
            dirty: false,
            snapshot_day: None,
            pending_drains: Vec::new(),
        }
    }
    fn now(&self) -> i64 {
        self.hooks
            .as_ref()
            .map_or_else(hm_data::clock::system_now_ms, |hooks| (hooks.now)())
    }
    fn mark_changed(&mut self) {
        self.revision += 1;
        self.dirty = true;
        if let Some(engine) = &self.engine {
            let mut facts = EngineFacts::of(engine, self.revision);
            if engine.catchup().is_some() {
                // 历史回放只推进解析器；窗口显隐、热键等不能把旧局当成当前局。卡组码与卡组面板
                // 同口径照常发布：追赶期间导入 / 清除卡组要立即可见。
                let mut stable = (*self.hub.facts.load()).clone();
                stable.installed = facts.installed;
                stable.revision = self.revision;
                stable.scene = facts.scene;
                stable.deck_code = facts.deck_code;
                stable.arena_has_draft_choices = facts.arena_has_draft_choices;
                stable.arena_choices = facts.arena_choices;
                stable.arena_packages = facts.arena_packages;
                stable.arena_package_popup = facts.arena_package_popup;
                facts = stable;
            }
            self.hub.facts.store(facts);
        }
    }
    fn publish(&mut self) {
        if !self.dirty {
            return;
        }
        let now = self.now();
        if let Some(engine) = &mut self.engine {
            let frame = if engine.catchup().is_some() {
                // 只冻结对局字段：卡组面板、今日战绩与卡库状态不属于旧局，用户导入卡组、
                // 存储回喂的当日战绩照常发布；追赶进度与实时内存诊断同样持续更新。
                let mut stable = (*self.hub.snapshot.load()).clone();
                stable.hs = EngineHsInput::of(engine, now);
                stable.cards = Some(engine.cards());
                stable.revision = self.revision;
                stable.snapshot.deck = engine.deck_vm();
                stable.snapshot.session = engine.session_recap();
                stable.snapshot.cards_db = engine.cards_db_vm();
                stable
            } else {
                EngineFrameInput::of(engine, self.revision, now)
            };
            self.hub.snapshot.store(frame);
        }
        self.dirty = false;
        if let Some(hooks) = &self.hooks {
            (hooks.changed)();
        }
    }
    fn apply_pending(&mut self) {
        if self.engine.is_none() {
            return;
        }
        let pending = std::mem::take(
            &mut *self
                .pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let engine = self.engine.as_mut().expect("checked");
        let mut changed = false;
        if let Some((revision, settings)) = pending
            .settings
            .filter(|(revision, _)| *revision >= self.settings_revision)
        {
            engine.apply_settings(settings);
            self.settings_revision = revision;
            changed = true;
        }
        if let Some((revision, rows)) = pending
            .rows
            .filter(|(revision, _)| *revision >= self.rows_revision)
        {
            engine.set_session_rows(rows);
            self.rows_revision = revision;
            changed = true;
        }
        if let Some((revision, cards, locale)) = pending
            .cards
            .filter(|(revision, _, _)| *revision >= self.cards_revision)
        {
            if !Arc::ptr_eq(&engine.cards(), &cards) {
                engine.set_cards(cards, &locale);
                changed = true;
            }
            self.cards_revision = revision;
        }
        if let Some(samples) = pending.discover {
            engine
                .tracker_mut()
                .set_arena_discover_samples(&samples.card_ids, samples.patch);
            changed = true;
        }
        if let Some((normal, underground)) = pending.arena_legendary_buckets {
            engine
                .tracker_mut()
                .set_arena_bucket_references(normal, underground);
            changed = true;
        }
        if changed {
            self.mark_changed();
        }
    }
    fn drain(
        &mut self,
        target: Option<&crate::engine_persist::DrainPersister>,
    ) -> Vec<EngineDrain> {
        // 逐份等待入队：队列满时停在当前块，不把整个竞技场积压先复制到临时 Vec。
        // 消费者的 after 只更新派生输入槽，不同步等待本 actor，因此背压没有回边。
        let mut drains = Vec::new();
        let mut enqueue = |drain| match target {
            Some(target) => {
                if let Err(drain) = target.send(drain) {
                    drains.push(*drain);
                }
            }
            None => drains.push(drain),
        };
        for drain in std::mem::take(&mut self.pending_drains) {
            enqueue(drain);
        }
        if let Some(engine) = &mut self.engine {
            let first = engine.drain();
            let mem = first.mem.clone();
            enqueue(first);
            while engine.arena_backlog() > 0 {
                let arena_events = engine.take_arena_chunk();
                if arena_events.is_empty() {
                    break;
                }
                enqueue(EngineDrain {
                    arena_events,
                    mem: mem.clone(),
                    ..EngineDrain::default()
                });
            }
        }
        drains
    }
    async fn run(mut self, mut rx: mpsc::Receiver<Envelope>) {
        let mut publish_tick = tokio::time::interval(Duration::from_millis(80));
        publish_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut timer_tick = tokio::time::interval(Duration::from_millis(250));
        timer_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut stopping = Vec::new();
        loop {
            let envelope = tokio::select! {
                input = rx.recv() => input,
                _ = publish_tick.tick(), if stopping.is_empty() => {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| { self.apply_pending(); self.publish(); }));
                    self.note_health(result.map_err(|_| "发布引擎快照 panic".to_string())); continue;
                }
                _ = timer_tick.tick(), if self.hooks.is_some() && stopping.is_empty() => {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        self.apply_pending(); let now = self.now();
                        let _ = self.execute(Command::Tick(now));
                        let target = self.hooks.as_ref().and_then(|hooks| hooks.persister.clone());
                        if let Some(target) = target {
                            self.pending_drains = self.drain(Some(&target));
                            if !self.pending_drains.is_empty() {
                                // 队列已退出：产出留给下次显式 drain 的同步退路，不逐拍搬空队列。
                                self.hooks.as_mut().expect("runtime installed").persister = None;
                            }
                        }
                        self.publish();
                    }));
                    self.note_health(result.map_err(|_| "引擎定时器 panic".to_string())); continue;
                }
            };
            let Some(Envelope { command, reply }) = envelope else {
                break;
            };
            if matches!(command, Command::Stop) {
                rx.close();
                stopping.push(reply);
                continue;
            }
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.apply_pending();
                self.execute(command)
            }));
            let _ = reply.send(result);
        }
        if !stopping.is_empty() {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.apply_pending();
                self.publish();
                let target = self
                    .hooks
                    .as_ref()
                    .and_then(|hooks| hooks.persister.clone());
                Reply::Drains(self.drain(target.as_ref()))
            }));
            // 多个退出入口可以同时到达，但未入队产出只交回第一个调用方一次。
            let first = stopping.remove(0);
            let failed = result.is_err();
            let _ = first.send(result);
            for reply in stopping {
                let result = if failed {
                    Err(Box::new("engine stop panic") as Box<dyn std::any::Any + Send>)
                } else {
                    Ok(Reply::Drains(Vec::new()))
                };
                let _ = reply.send(result);
            }
        }
    }
    fn note_health(&self, result: Result<(), String>) {
        if let Some(hooks) = &self.hooks {
            (hooks.health)(result);
        }
    }
    fn execute(&mut self, command: Command) -> Reply {
        match command {
            Command::Install(engine) => {
                self.snapshot_day = Some(engine.local_offset().local_day_start_ms(self.now()));
                self.engine = Some(*engine);
                self.mark_changed();
                self.publish();
                return Reply::Unit;
            }
            Command::Runtime(hooks) => {
                self.hooks = Some(hooks);
                return Reply::Unit;
            }
            Command::Drain(target) => return Reply::Drains(self.drain(target.as_ref())),
            Command::PersistAfterDrain(target, job) => {
                let drains = self.drain(target.as_ref());
                let job = match target {
                    Some(target) => match target.run_job(job) {
                        Ok(()) => return Reply::Unit,
                        Err(job) => job,
                    },
                    None => job,
                };
                return Reply::PersistFallback(drains, job);
            }
            Command::Wake => {
                self.publish();
                return Reply::Unit;
            }
            #[cfg(test)]
            Command::Pause(entered, release) => {
                let _ = entered.send(());
                let _ = release.recv_timeout(Duration::from_secs(5));
                return Reply::Unit;
            }
            #[cfg(test)]
            Command::TakeFixture => return Reply::Fixture(self.engine.take().map(Box::new)),
            #[cfg(test)]
            Command::RestoreFixture(engine, changed) => {
                self.engine = Some(*engine);
                if changed {
                    self.mark_changed();
                    self.publish();
                }
                return Reply::Unit;
            }
            _ => {}
        }
        let Some(engine) = &mut self.engine else {
            return Reply::Error(Some(IpcErrorCode::Unavailable));
        };
        let mut force = false;
        let mut unchanged = false;
        let reply = match command {
            Command::Log(input) => {
                let (reply, quiet) = log_reply(engine, input);
                unchanged = quiet;
                reply
            }
            Command::NoteLinePanic => return Reply::Poison(engine.note_line_panic()),
            Command::Memory(update) => {
                let (vm, deck) = *update;
                let hover_changed = engine
                    .mem_reader()
                    .map(|m| (&m.hover_card_id, &m.hover_context, &m.hover_anchor))
                    != vm
                        .as_ref()
                        .map(|m| (&m.hover_card_id, &m.hover_context, &m.hover_anchor));
                engine.set_mem_reader(vm, deck);
                let changed = engine.take_changed();
                force = changed && hover_changed;
                Reply::Changed(changed)
            }
            Command::Assembly(state) => {
                engine.set_live_assembly(state.map(|s| *s));
                let changed = engine.take_changed();
                force = changed;
                Reply::Changed(changed)
            }
            Command::ClearAssembly => {
                engine.clear_live_assembly();
                let changed = engine.take_changed();
                force = changed;
                Reply::Changed(changed)
            }
            Command::NextDeck(codes) => {
                force = true;
                Reply::NextDeck(
                    match hm_domain::policy::next_deck_code(&codes, engine.deck_code().as_deref()) {
                        None => Ok(false),
                        Some(code) => engine.import_deck(&code).map_or(Ok(true), Err),
                    },
                )
            }
            Command::Import(text, opponent) => {
                force = true;
                Reply::Error(if opponent {
                    engine.import_opponent_deck(&text)
                } else {
                    engine.import_deck(&text)
                })
            }
            Command::Clear(opponent) => {
                force = true;
                if opponent {
                    engine.clear_opponent_deck();
                } else {
                    engine.clear_manual_deck();
                }
                Reply::Unit
            }
            Command::Secret(id) => {
                force = true;
                engine.toggle_secret(&id);
                Reply::Unit
            }
            Command::CounterPreview(id, query) => {
                return Reply::CounterDetail(Box::new(
                    engine.tracker().counter_preview(id, &query),
                ));
            }
            Command::CardRelated(id, query, opponent_row) => {
                return Reply::CardRelated(Box::new(if opponent_row {
                    engine.tracker().opponent_row_details(&id, query.as_ref())
                } else {
                    engine.tracker().card_related_context(&id, query.as_ref())
                }))
            }
            Command::SessionPins(pins) => {
                force = true;
                if engine.tracker().bg.bg_mode {
                    engine.tracker_mut().bg.bg_session_pins = pins;
                }
                Reply::Unit
            }
            Command::Tick(now) => {
                force = true;
                let fired = engine.tick_timers(now);
                let day = engine.local_offset().local_day_start_ms(now);
                let new_day = self.snapshot_day.replace(day).is_some_and(|old| old != day);
                Reply::Changed(engine.take_changed_at(now) || fired || new_day)
            }
            _ => return Reply::Unit,
        };
        if !unchanged && !matches!(reply, Reply::Changed(false)) {
            self.mark_changed();
        }
        if force {
            self.publish();
        }
        reply
    }
}

/// 日志动作的回包：`Reset` 交回本地偏移，其余带上投递结果与执行后的断点事实。
/// 第二项为真表示 `Poll` / `IngestStatus` 判定本次没有变化，不推进修订号。
fn log_reply(engine: &mut Engine, input: LogInput) -> (Reply, bool) {
    let (changed, quiet) = match apply_log(engine, input) {
        Reply::Changed(changed) => (changed, !changed),
        Reply::Unit => (false, false),
        other => return (other, false),
    };
    let ingested = Ingested {
        delivered: true,
        changed,
        game: engine.checkpoint_game(),
    };
    (Reply::Logged(ingested), quiet)
}

fn apply_log(engine: &mut Engine, input: LogInput) -> Reply {
    match input {
        LogInput::Detach(now) => {
            engine.set_catchup(None);
            engine.arm_detach(now);
        }
        LogInput::Reset {
            key,
            power_anchor,
            arena_anchor,
        } => {
            engine.disarm_detach();
            if engine.catchup().is_some() {
                // 作废的历史中间态不能成为新会话的「断线前当前局」。
                engine.restart_power_catchup();
            }
            engine.set_catchup(None);
            engine.reset_session(&key, power_anchor, arena_anchor);
            return Reply::Offset(engine.local_offset().clone());
        }
        LogInput::Progress(progress) => engine.set_catchup(progress),
        LogInput::SpectateGuard(guard) => engine.set_spectate_guard(guard),
        LogInput::Poll {
            resets,
            error,
            issues,
            anchor,
            arena,
            batches,
            now,
        } => {
            if resets.any() {
                engine.apply_truncation(resets);
            }
            engine.set_watcher_error(error);
            engine.set_watcher_issues(issues);
            engine.set_log_anchor(anchor);
            if !arena.is_empty() {
                engine.feed_arena(&arena, false, now);
            }
            engine.feed_batches(&batches, true);
            return Reply::Changed(engine.take_changed_at(now));
        }
        LogInput::IngestStatus { error, issues, now } => {
            engine.set_watcher_error(error);
            engine.set_watcher_issues(issues);
            return Reply::Changed(engine.take_ingest_changed_at(now));
        }
        LogInput::Loading(lines) => engine.feed_loading(&lines),
        LogInput::Arena { lines, now } => engine.feed_arena(&lines, true, now),
        LogInput::Power(lines) => engine.feed_power(&lines, true),
        LogInput::Decks(lines) => engine.feed_decks(&lines),
        LogInput::CatchupBatches { anchor, batches } => {
            engine.set_log_anchor(anchor);
            engine.feed_catchup_batches(&batches);
        }
        LogInput::DayHint(hint) => engine.set_catchup_day_hint(hint),
        LogInput::SnippetSkips(stems) => engine.set_catchup_snippet_skips(stems),
        LogInput::ResumeGame(identity) => engine.resume_game_identity(identity),
        LogInput::RestartCatchup => engine.restart_power_catchup(),
        LogInput::FinishCatchup {
            rest,
            guard,
            error,
            issues,
        } => {
            if !rest.is_empty() {
                engine.feed_decks(&rest);
            }
            if guard {
                engine.set_spectate_guard(false);
            }
            engine.set_catchup(None);
            engine.set_watcher_error(error);
            engine.set_watcher_issues(issues);
            engine.finish_power_catchup();
        }
    }
    Reply::Unit
}
#[cfg(test)]
mod tests {
    use super::EngineHost;
    use hm_contract::ipc::IpcErrorCode;
    use std::sync::mpsc;
    use std::sync::Arc;
    use std::time::Duration;

    /// 大载荷只能在消费者轮到它时交接。actor 在交接前不能接收下一份内存产出，
    /// 交接之后消费者还在执行时，后序 Flush 仍必须等它落完及 after 完成。
    #[test]
    fn oversized_drain_backpressures_actor_and_flush_keeps_the_barrier() {
        let host = EngineHost::shared();
        host.install(crate::test_support::test_engine());
        let (first_entered, first_started) = mpsc::channel();
        let (release_first, first_gate) = mpsc::channel();
        let (large_entered, large_started) = mpsc::channel();
        let (release_large, large_gate) = mpsc::channel();
        let (delivered, deliveries) = mpsc::channel();
        let (published, afters) = mpsc::channel();
        let persister = crate::engine_persist::DrainPersister::spawn_with_test_budget(
            2_048,
            move |drain| {
                if let Some(draft) = &drain.memory_deck {
                    let len = draft.choices.as_ref().unwrap()[0].len();
                    if len > 2_048 {
                        large_entered.send(()).unwrap();
                        large_gate.recv_timeout(Duration::from_secs(5)).unwrap();
                    }
                    delivered.send(len).unwrap();
                    return true;
                }
                false
            },
            move |changed| {
                let _ = published.send(changed);
            },
        )
        .expect("持久化线程");
        persister
            .run_job(Box::new(move || {
                first_entered.send(()).unwrap();
                first_gate.recv_timeout(Duration::from_secs(5)).unwrap();
                false
            }))
            .unwrap_or_else(|_| panic!("前序慢盘"));
        first_started.recv_timeout(Duration::from_secs(5)).unwrap();
        host.set_memory(
            None,
            Some(hm_memory::protocol::ArenaDraft {
                choices: Some(vec!["a".repeat(4_096)]),
                ..Default::default()
            }),
        );
        let (drained, drained_result) = mpsc::channel();
        let sender = persister.clone();
        let actor = Arc::clone(&host);
        let producer = std::thread::spawn(move || {
            drained.send(actor.drain_to(Some(sender))).unwrap();
        });
        let start = std::time::Instant::now();
        while persister.stats().oversized_waiting == 0 {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        // 直接排命令并保留回包，证明它已经到达，而不是第二个测试线程尚未获得调度。
        let (reply, next_applied) = tokio::sync::oneshot::channel();
        assert!(host
            .tx
            .try_send(super::Envelope {
                command: super::Command::Memory(Box::new((
                    None,
                    Some(hm_memory::protocol::ArenaDraft {
                        choices: Some(vec!["b".into()]),
                        ..Default::default()
                    })
                ))),
                reply,
            })
            .is_ok());
        let mut next_applied = next_applied;
        let pending = next_applied.try_recv();
        let held = persister.stats();
        let drained_early = drained_result.try_recv();
        release_first.send(()).unwrap();
        large_started.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(next_applied.blocking_recv().unwrap().is_ok());
        assert!(drained_result
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .is_empty());
        producer.join().unwrap();
        // 新产出排在大载荷之后；大载荷仍在执行，所以 Flush 不能提前确认。
        assert!(host.drain_to(Some(persister.clone())).is_empty());
        let not_flushed = !persister.flush(Duration::from_millis(20));
        release_large.send(()).unwrap();
        assert!(persister.flush(Duration::from_secs(5)));
        assert!(matches!(
            pending,
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        ));
        assert!(matches!(drained_early, Err(mpsc::TryRecvError::Empty)));
        assert!(not_flushed);
        assert!(held.producer_held_estimated_bytes > held.capacity_estimated_bytes);
        assert!(held.queued_estimated_bytes <= held.capacity_estimated_bytes);
        assert_eq!(deliveries.try_iter().collect::<Vec<_>>(), vec![4_096, 1]);
        assert!(afters.try_iter().any(|changed| changed));
        let done = persister.stats();
        assert_eq!(done.oversized_handoffs, 1);
        assert_eq!(done.producer_held_estimated_bytes, 0);
        assert_eq!(done.queued_estimated_bytes, 0);
        assert!(done.estimated_byte_high_water <= done.capacity_estimated_bytes);
        assert!(host.stop(Duration::from_secs(5)).is_some());
    }

    /// 引擎事实随每次写入发布：喂进真实日志开头一段后，读者看到的「对局中」「场景」与引擎一致；
    /// 修订号单调递增。
    #[test]
    fn facts_follow_every_write() {
        let host = EngineHost::new();
        assert!(!host.facts().installed);
        assert!(host.with(|_| ()).is_none(), "未装配：不调闭包");
        host.install(crate::test_support::test_engine());
        let r0 = host.revision();
        assert!(host.facts().installed);
        assert!(!host.facts().in_game);
        host.with(|e| e.feed_power(&crate::test_support::real_arena_log_head(400), false))
            .expect("已装配");
        let facts = host.facts();
        assert!(facts.in_game, "喂到开局之后发布「对局中」");
        assert_eq!(facts.in_game, host.read(|e| e.in_game()).expect("已装配"));
        assert_eq!(
            facts.deck_code,
            host.read(|e| e.deck_code()).expect("已装配")
        );
        assert!(facts.revision > r0, "每次写入修订号递增");
        assert_eq!(facts.revision, host.revision());
        // 只读借用不发布、不改修订号
        let before = host.revision();
        let _ = host.read(|e| e.game_has_result());
        assert_eq!(host.revision(), before);
    }

    #[test]
    fn catchup_publishes_progress_and_memory_without_historical_decks() {
        let host = EngineHost::new();
        host.install(crate::test_support::test_engine());
        let before = serde_json::to_value(&host.snapshot().snapshot).expect("初始快照");
        host.with(|engine| {
            engine.set_catchup(Some(hm_contract::types::CatchupVM {
                phase: hm_contract::types::CatchupPhase::Replay,
                bytes_done: 64,
                bytes_total: 1024,
            }));
            engine.feed_power(&crate::test_support::real_arena_log_head(400), true);
        });
        assert!(host
            .read(|engine| engine.in_game())
            .expect("引擎已进入旧局"));
        assert!(!host.facts().in_game, "旧局不能触发悬浮层和 OBS 的开局行为");
        assert_eq!(
            serde_json::to_value(&host.snapshot().snapshot).unwrap(),
            before
        );
        assert_eq!(host.snapshot().hs.catchup.as_ref().unwrap().bytes_done, 64);

        host.set_memory(
            Some(hm_contract::types::MemReaderVM {
                attached: true,
                ..Default::default()
            }),
            None,
        );
        host.call(super::Command::Wake);
        assert!(host.snapshot().hs.mem_reader.as_ref().unwrap().attached);
        assert_eq!(
            serde_json::to_value(&host.snapshot().snapshot).unwrap(),
            before
        );

        host.with(|engine| {
            engine.finish_power_catchup();
            engine.set_catchup(None);
        });
        assert!(host.snapshot().hs.catchup.is_none());
        assert!(host.facts().in_game, "收口后才发布恢复好的当前局");
        assert_ne!(
            serde_json::to_value(&host.snapshot().snapshot).unwrap(),
            before
        );
        assert_eq!(
            serde_json::to_value(&host.snapshot().snapshot).unwrap(),
            host.with(|engine| serde_json::to_value(engine.state_snapshot()).unwrap())
                .unwrap()
        );
    }

    /// 追赶期间只冻结对局字段。导入卡组照常进卡组面板与卡组码事实，存储回喂的今日战绩照常
    /// 发布；回放中的旧局仍不进对局字段。
    #[test]
    fn catchup_freezes_only_game_fields_and_deck_imports_stay_visible() {
        use hm_core::deckstring::{encode_deckstring, DeckDefinition};
        let host = EngineHost::new();
        host.install(crate::test_support::test_engine());
        let game_before = serde_json::to_value(&host.snapshot().snapshot.game).unwrap();
        let session_before = serde_json::to_value(&host.snapshot().snapshot.session).unwrap();
        host.with(|engine| {
            engine.set_catchup(Some(hm_contract::types::CatchupVM {
                phase: hm_contract::types::CatchupPhase::Replay,
                bytes_done: 64,
                bytes_total: 1024,
            }));
            engine.feed_power(&crate::test_support::real_arena_log_head(400), true);
        });
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(101, 2), (102, 1)],
            sideboards: Vec::new(),
        })
        .unwrap();
        assert_eq!(
            tauri::async_runtime::block_on(host.import_deck_async(code.clone(), false)),
            None,
            "追赶中导入卡组"
        );
        host.set_session_rows(
            1,
            Arc::new(vec![crate::engine::SessionRow {
                ts: hm_data::clock::system_now_ms(),
                result: "WON".into(),
                bg_place: None,
                bg_rating: None,
                duo: false,
                battlegrounds: false,
            }]),
        );
        host.publish_pending();
        let frame = host.snapshot();
        assert_eq!(
            frame.snapshot.deck.as_ref().and_then(|d| d.code.as_deref()),
            Some(code.as_str()),
            "卡组面板照常从引擎取"
        );
        assert_eq!(host.facts().deck_code.as_deref(), Some(code.as_str()));
        assert_ne!(
            serde_json::to_value(&frame.snapshot.session).unwrap(),
            session_before,
            "今日战绩照常发布"
        );
        assert_eq!(
            serde_json::to_value(&frame.snapshot.game).unwrap(),
            game_before,
            "回放中的旧局不进对局字段"
        );
        assert!(!host.facts().in_game);
    }

    /// 引擎不可用时没有对局上下文，但本卡的静态母卡 / 衍生物照样按本卡取。
    #[test]
    fn card_related_falls_back_to_the_card_itself_without_an_engine() {
        let host = EngineHost::new();
        let related =
            tauri::async_runtime::block_on(host.card_related_async("CS2_029".into(), None, false));
        assert_eq!(related.effect_id.as_deref(), Some("CS2_029"));
        assert!(related.dynamic.is_none() && related.assemble.is_none());
    }

    #[test]
    fn session_reset_clears_cancelled_catchup() {
        let host = EngineHost::new();
        host.install(crate::test_support::test_engine());
        host.with(|engine| {
            engine.set_catchup(Some(hm_contract::types::CatchupVM {
                phase: hm_contract::types::CatchupPhase::Replay,
                bytes_done: 64,
                bytes_total: 1024,
            }));
            engine.feed_power(&crate::test_support::real_arena_log_head(400), true);
        });
        assert!(host.read(|engine| engine.in_game()).unwrap());
        host.reset_session("new-session".into(), 0, Default::default());
        host.call(super::Command::Wake);
        assert!(host.read(|engine| engine.catchup().is_none()).unwrap());
        assert!(host.snapshot().hs.catchup.is_none());
        assert!(!host.facts().in_game, "新会话不能带入已取消的历史对局");
    }

    /// Stop 关闭接收端，但在它前后已经获准入队的输入仍必须全部执行。
    #[test]
    fn stop_drains_every_accepted_input() {
        use super::{Command, Envelope, Reply};
        let host = EngineHost::shared();
        host.install(crate::test_support::test_engine());
        let (entered, wait_entered) = mpsc::channel();
        let (release, wait_release) = mpsc::channel();
        let actor = {
            let host = Arc::clone(&host);
            std::thread::spawn(move || {
                host.call(Command::Pause(entered, wait_release));
            })
        };
        wait_entered.recv().expect("actor 暂停");
        let (stop_reply, stopped) = tokio::sync::oneshot::channel();
        assert!(
            host.tx
                .try_send(Envelope {
                    command: Command::Stop,
                    reply: stop_reply,
                })
                .is_ok(),
            "Stop 入队"
        );
        let (reply, applied) = tokio::sync::oneshot::channel();
        assert!(
            host.tx
                .try_send(Envelope {
                    command: Command::Memory(Box::new((
                        Some(hm_contract::types::MemReaderVM {
                            attached: true,
                            ..Default::default()
                        }),
                        None,
                    ))),
                    reply,
                })
                .is_ok(),
            "关闭前已接受"
        );
        release.send(()).expect("继续");
        actor.join().expect("actor");
        assert!(applied.blocking_recv().expect("已应用").is_ok());
        let result = stopped.blocking_recv().expect("排空完成");
        let Ok(Reply::Drains(drains)) = result else {
            panic!("停止未交回产出");
        };
        assert!(drains
            .iter()
            .any(|drain| drain.mem.as_ref().is_some_and(|mem| mem.attached)));
        assert_eq!(
            tauri::async_runtime::block_on(host.import_deck_async("AAEC".into(), false)),
            Some(IpcErrorCode::Unavailable),
            "关闭后拒绝新命令"
        );
    }

    /// 引擎正在执行长批次时，设置可以落盘并与旧引擎快照组成新帧。
    #[test]
    fn snapshot_readers_and_new_settings_frames_never_wait_for_the_actor() {
        let dir = tempfile::tempdir().expect("目录");
        let ctx = Arc::new(crate::context::test_context(dir.path()));
        ctx.engine().install(crate::test_support::test_engine());
        let before = crate::app::serial_frame(&ctx, false).frame.seq;
        let revision = ctx.engine().revision();
        let (entered, wait_entered) = mpsc::channel();
        let (release, wait_release) = mpsc::channel();
        let holder = {
            let ctx = Arc::clone(&ctx);
            std::thread::spawn(move || {
                ctx.engine()
                    .call(super::Command::Pause(entered, wait_release));
            })
        };
        wait_entered.recv().expect("actor 正在执行");
        let reader = {
            let ctx = Arc::clone(&ctx);
            crate::test_support::within(Duration::from_secs(2), move || {
                let patch = serde_json::json!({"overlayEnabled": false})
                    .as_object()
                    .expect("补丁")
                    .clone();
                ctx.write_settings(&patch).expect("设置写盘");
                let (frame_revision, state) = {
                    let sf = crate::app::serial_frame(&ctx, false);
                    (sf.engine_revision, sf.frame.to_state_map())
                };
                (ctx.engine().facts().installed, frame_revision, state)
            })
        };
        release.send(()).expect("放行");
        holder.join().expect("工作线程");
        let ((installed, frame_revision, state), _) = reader.expect("设置与广播被引擎挡住");
        assert!(installed);
        assert_eq!(frame_revision, revision);
        assert!(state["seq"].as_i64().expect("seq") > before);
        assert_eq!(state["settings"]["overlayEnabled"], false);
    }
}
