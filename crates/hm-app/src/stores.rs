//! 存储装配（`archive/electron-ts:src/main/mainBoot/{bootStores,bootStats,bootArena}.ts` 的 Rust 对位）。
//!
//! # 1. TS → Rust 对应表
//!
//! | TS | Rust |
//! | --- | --- |
//! | `bootStores.initAppStores` | [`Stores::open`] |
//! | `bootStores.loadCardsOnReady` | [`load_cards_on_ready`] |
//! | `bootStores.runDeferredStoreBoot`（Arena.log 一次性修复） | [`run_deferred_store_boot`] |
//! | `bootStats.initStatsServices` | [`Stores::open`] 的 meta / 原型 / 云统计三段 |
//! | `bootArena.initArenaParser` 的事件体 | [`Stores::on_arena_event`] |
//! | `bootArena.flushArenaQueueDeckCodes` | [`Stores::flush_arena_queue_codes`] |
//! | `bootTracker` 的 `onMatch` 体 | [`Stores::on_match`] |
//! | `mainCloud.syncCloudStats` / `refreshCloudStats` | [`sync_cloud_stats`] / [`refresh_cloud_stats_blocking`] |
//! | `mainCloud.refreshBgLeaderboard` | [`spawn_leaderboard_loop`] |
//! | `mainIntegrations.applyProxySettings` | [`Stores::apply_proxy`] |
//! | `main.ts:storeIssuesOf` | [`Stores::store_issues`] |
//! | `main.ts:buildCloudState` | [`Stores::cloud_shard`] |
//!
//! # 2. 打开顺序（与 `bootStores.ts` 逐行对应，顺序不能乱）
//!
//! 1. `CardsDb`（缓存目录 `<userData>/cards`，随包快照目录 `<appPath>/data`）
//!    → 衍生卡关系（用户目录优先）→ Firestone 包；
//! 2. `MatchStore`（`matches.json` + `pending-matches.json`）；
//! 3. `DeckLibrary`（`decks.json`）；
//! 4. `ArenaStore`（`arena.json`，稀有度查询接卡库）；
//! 5. `QualityStore`（`quality.json`，TS 里在 `bootTracker` 里建，Rust 侧统一收到这里）；
//! 6. `CardArtCache`（`<userData>/cards/art`）；
//! 7. `MetaStatsDb`（用户目录 → 内置模板，`metaDemoMode` 决定内置样本上不上屏）；
//! 8. `ArchetypeDb`（同上优先级）；
//! 9. `CloudStatsService`（`<userData>/cloud-cache`，端点 = 内置 + Firestone 解包 + 用户覆盖文件）。
//!
//! 一次性修复（`arena-repaired-v3`）与卡库下载都**不在**这条同步链路上：
//! 前者走 [`run_deferred_store_boot`]，后者走 [`load_cards_on_ready`]，都在开窗之后。
//!
//! # 3. 锁模型
//!
//! [`Stores`] **不在** [`crate::context::Ctx`] 的互斥锁里——那把锁的约定是「锁内不做 IO」，
//! 而这里每个存储调用都可能读写磁盘。命令体的写法是：
//!
//! ```text
//! let stores = ctx.stores();                 // Arc 克隆，无锁
//! let page = stores.with_matches(|m| m.page(..));  // 只锁这一个存储
//! ```
//!
//! 每个存储各一把锁（共 25 把），外加 `AppContext` 上的六把（设置命令串行闸、广播锁、引擎槽排在最前，
//! `Ctx` 与 FrameHub 发布槽排在最后，IR2-A-08；状态流 Channel 订阅表紧挨在 `Ctx` 之前，w0-channel），
//! **锁序**固定为下表自上而下：跨存储操作必须按序取、且尽量不嵌套。
//! 秩由 [`crate::lock_order::LockRank`] 给出，debug 构建里反序取锁（含同一把锁重入）直接 panic。
//! 「持着它还会取」一栏是现存的**全部**嵌套边；要新增嵌套，先改这张表与 `LockRank`
//! （`lock_order::tests::stores_doc_table_matches_rank_order` 核对两边一致）。
//!
//! <!-- lock-order:begin -->
//! | 秩 | 字段 | 类型 | 持着它还会取（出处） |
//! | --- | --- | --- | --- |
//! | 1 | `settings_serial` | `Mutex<()>`（`AppContext` 上，AR-01） | `Ctx`、各存储、引擎；`StreamerFlush` 同步推帧 → `broadcast`（`set-setting` / `set-lang` 的副作用） |
//! | 2 | `broadcast` | `Mutex<Broadcaster>`（`AppContext` 上，AR-14） | 帧装配：全部存储锁（`DataPlane::collect`）→ `engine` → `ctx` → `frame_hub`，**依次**取、不嵌套（`app::serial_frame`）；投递：`frame_channels`（w0-channel） |
//! | 3 | `engine` | `Mutex<Option<Engine>>`（`AppContext` 上的引擎槽，不在 `Stores` 里；S5） | `quality`（`QualityBridge`）、`archetypes` 读锁（`ArchetypeBridge`）：Tracker 在引擎锁内经桥查品质 / 原型；`frame_hub`（写完发布事实） |
//! | 4 | `cards_load_gate` | `Mutex<()>` | `cards` 写锁（hm-data 分段加载 `load_cards_phased` 一族，经带秩的 `RankedCards`，IR2-A-08）；`cards` 读锁 + `cards_ro` 写锁（`refresh_cards_snapshot` 派生并发布只读快照，A2-14） |
//! | 5 | `matches` | `Mutex<MatchStore>` | `issue_board`（`with_matches` 发布存档问题快照，B4-02） |
//! | 6 | `spill` | `Mutex<PendingMatchSpill>` | `queue`（`persist_queue`：持 spill 取队列快照、回写 `spill_error`，写序与快照序一致，IR2-A-13） |
//! | 7 | `queue` | `Mutex<PendingQueue>` | — |
//! | 8 | `sidecar_enrich` | `Mutex<Vec<PendingSidecarEnrichment>>` | — |
//! | 9 | `arena_mem_deck` | `Mutex<ArenaMemoryDeckApply>` | `arena`（去重后投权威牌集）、`arena_frame_stats`（有变化时发布帧计数快照，C1-10） |
//! | 10 | `arena_io` | `Mutex<()>` | `arena`（落盘串行闸：短持 `arena` 取快照 → 锁外写盘 → 短持 `arena` 记账，IR2-H-03） |
//! | 11 | `arena` | `Mutex<ArenaStore>` | `cards` 读锁（`ArenaStore` 经 `CardsRarity` 查稀有度） |
//! | 12 | `deck_lib` | `Mutex<DeckLibrary>` | — |
//! | 13 | `quality_io` | `Mutex<()>` | `quality`（落盘串行闸：短持 `quality` 取作业 → 锁外写盘 → 短持 `quality` 记账，C1-06） |
//! | 14 | `quality` | `Mutex<QualityStore>` | — |
//! | 15 | `cards` | `Arc<RwLock<CardsDb>>` | `cloud_state` 读锁（`build_arena_run_rows` / `build_arena_offer`） |
//! | 16 | `cards_ro` | `RwLock<Arc<CardsDb>>` | —（只取 / 换 `Arc`） |
//! | 17 | `cloud_config` | `Mutex<CloudConfig>` | `cloud`、`cloud_state` 写锁、`meta` 写锁（`commit_cloud_round` / `apply_cloud_settings`） |
//! | 18 | `meta` | `RwLock<MetaStatsDb>` | — |
//! | 19 | `archetypes` | `RwLock<ArchetypeDb>` | `cloud_state` 读锁（`cloud_shard` 未命中时的构建） |
//! | 20 | `cloud` | `Mutex<CloudStatsService>` | — |
//! | 21 | `cloud_state` | `RwLock<CloudState>` | — |
//! | 22 | `art` | `Mutex<CardArtCache>` | — |
//! | 23 | `official` | `Mutex<OfficialImagesCache>` | —（只查缓存 / 写回；出网在锁外：`lookup` → 放锁 `run` → `commit`，A15） |
//! | 24 | `http` | `RwLock<Arc<dyn HttpClient>>` | —（只取 / 换 `Arc`） |
//! | 25 | `arena_frame_stats` | `Mutex<Option<ArenaDeckFrameStats>>` | **叶子**：只存 / 取侧车牌集帧计数快照（C1-10：状态帧不再在 `Ctx` 内取进程级锁） |
//! | 26 | `issue_board` | `Mutex<IssueBoard>` | **叶子**：只存 / 取存档问题快照（B4-02：广播不再取 `matches`） |
//! | 27 | `memo` | `Mutex<StateMemo>` | **叶子**：只做查 / 存，构建一律在锁外 |
//! | 28 | `frame_channels` | `Mutex<FrameChannels>`（`AppContext` 上的状态流每窗 Channel 订阅表，w0-channel） | **叶子**：只做 Channel 投递 / 换表项。投递时持着 `broadcast` 取它（`app::dispatch_via`，正序）；订阅命令 / 关窗 / 页面重载摘除时不持任何锁；排在 `ctx` 之前——`Ctx` 锁内不得碰它 |
//! | 29 | `ctx` | `Mutex<Ctx>`（`AppContext.inner`，IR2-A-08） | **叶子**：锁内不做 IO、不取存储 / 引擎 / 广播锁 / 订阅表（设置到达序的内部小锁不进秩系统） |
//! | 30 | `frame_hub` | `RwLock<Arc<T>>`（FrameHub 的两个发布槽，IR2-A-08） | **叶子**：只换 / 克隆 `Arc` |
//! <!-- lock-order:end -->
//!
//! 为什么连「两边都只是读锁」的反序也不行（A2-04 = C1-02）：std `RwLock` 写优先，有写者排队时
//! 新读者也要等。于是「T1 持 A 读、等 B 读」+「T2 持 B 读、等 A 读」+ A、B 上各一个排队写者
//! 即成环；生产里写者常驻（每帧 `flush_now` 的 [`Stores::schedule_constructed_refresh`]、
//! 竞技场期间的 [`ensure_arena_class_stats`]、卡库下载 / 切语言）。旧实现的两处反序——
//! `arena_runs_view` 持 `memo` 构建（构建里读 `cloud_state`）对 `cloud_shard` 持 `cloud_state`
//! 取 `memo`、`build_arena_run_rows` 先 `cloud_state` 后 `cards` 对 `build_arena_offer` 先 `cards`
//! 后 `cloud_state`——都已按上表改正，每帧那两个写者也改成「先读锁比较、真要改才取写锁」。
//!
//! 与 `Stores` 之外的锁：引擎槽 → `quality` / `archetypes`（Tracker 在引擎锁内经
//! [`QualityBridge`] / [`ArchetypeBridge`] 取；S5 之前这条边是 `Ctx` → 存储）；反过来
//! **持着任何存储锁都不得取引擎、也不得取广播锁**（两者排在全部存储锁之前，debug 构建断言；
//! IR2-A-08 之前广播锁不在秩系统里，「存储锁 → 同步推帧」这种环不会被报出来）。`Ctx` 是叶子：
//! 持着它取任何存储锁 / 引擎 / 广播锁都会被断言；存储锁内进 `Ctx` 在秩上是正序，但仍按约定不做
//! （存储锁内常有 IO，会把 `Ctx` 一起拖住）。所以 `quality` 锁内不做 IO：品质档案的写盘（durable）
//! 在锁外，由 `quality_io` 串行（C1-06）。
//!
//! 云统计三把锁（AR-01 / FN-D-02）：`cloud_config`（开关 / 切片 / 代际）与 `cloud`（服务本体）
//! **都不跨网络持有**——一轮刷新是「持 `cloud` 取工作副本 → 锁外出网 → 持 `cloud_config`
//! 核对代际后提交进 `cloud` / `cloud_state` / `meta`」。改云设置只动 `cloud_config` 与 `cloud_state`，
//! 不再等在服务锁上。
//!
//! 锁被毒化时一律 `into_inner()` 继续用（与 [`crate::context::AppContext::with`] 同口径）：
//! 存储本身在 panic 之后仍是一致的，丢掉整个存储反而更糟。
//!
//! **阻塞网络**：`hm_data::net::HttpClient` 是阻塞接口，所有走网的调用
//! （卡库下载 / 云统计 / 卡图回源 / 官网品质图）必须在 `spawn_blocking` 或专用线程里跑，
//! 不能占着 tokio 的工作线程。
//!
//! # 4. 给引擎侧（`engine.rs` / `ipc/deck.rs` / `memory.rs`）的接口清单
//!
//! | 入口 | 用途 |
//! | --- | --- |
//! | [`Stores::cards`] | `Arc<RwLock<CardsDb>>`：Tracker 建索引 / 查名字，读走 `read()` |
//! | [`Stores::on_match`] | Tracker 的 `onMatch` 投递（落库 → 重试队列 → revision → 竞技场归属） |
//! | [`Stores::replay_pending_matches`] | 上次退出时 spill 的战绩重投（接线完成后调一次） |
//! | [`Stores::on_arena_event`] | `Arena.log` 解析器的事件入口（含 contains 静默窗口） |
//! | [`Stores::flush_arena_contains`] | 静默窗到期时提交牌集快照（由 [`spawn_flush_loop`] 驱动） |
//! | [`Stores::apply_memory_arena_deck`] | 内存侧车的权威牌集 / 礼包子卡候选 |
//! | [`Stores::bind_arena_queue_deck`] | 竞技场开局码 → 轮次绑定（`decks.onQueued`） |
//! | [`Stores::with_quality`] | Tracker 的品质档案 |
//! | [`Stores::with_arena`] / [`Stores::with_matches`] | 其余直接借用 |
//! | [`Stores::bump_arena_revision`] | 改了竞技场数据后抬版本号（`arenaRevision` 进状态帧） |
//!
//! 竞技场事件与内存候选**只经这两个入口**进 `ArenaStore`，引擎不直接持有存储。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, Ordering};
use std::sync::{Arc, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

use indexmap::IndexMap;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager as _};

use hm_core::log::arena::ArenaEvent as CoreArenaEvent;
use hm_core::types::StoreIssue;
use hm_data::archetypes::db::ArchetypeDb;
use hm_data::arena::repair::{apply_arena_event, ARENA_REPAIR_FLAG};
use hm_data::arena::runs::arena_mode_from_game_type;
use hm_data::arena::store::{ArenaStore, ArenaStoreOptions, RarityLookup};
use hm_data::art::cache::CardArtCache;
use hm_data::cards::db::{CardsDb, CardsDbOptions};
use hm_data::cards::official::OfficialImagesCache;
use hm_data::clock::{Clock, LocalTz};
use hm_data::cloud::orchestrate::{
    startup_delay_ms, CloudRefreshOutcome, CloudRetryState, CloudRoundAction,
};
use hm_data::cloud::parse::{
    ArenaCardCloudStat, ArenaClassCloudStat, BgHeroCloudStat, CloudFetchSizes,
    ConstructedArchetypeCloudStat, ConstructedSelection, CLOUD_CACHE_TTL_MS,
};
use hm_data::cloud::service::{CloudStatsOptions, CloudStatsService};
use hm_data::cloud::slices::CloudSlice;
use hm_data::decklib::DeckLibrary;
use hm_data::matches::pending::{
    classify_match_write_failure, counts_toward_attempts, enqueue_pending_sidecar_enrichment,
    partition_sidecar_enrichment, pending_match_key, rank_for_format, revive_parked_matches,
    should_enqueue_sidecar_enrichment, sidecar_enrich_kind_for, stamp_sidecar_enrichment,
    FailedMatchReason, FailedMatchWrite, MatchDeliverOutcome, PendingContext, PendingMatchSpill,
    PendingMatchWrite, PendingSidecarEnrichment, SidecarEnrichKind, MAX_MATCH_WRITE_ATTEMPTS,
    MAX_PENDING_MATCH_WRITES, PENDING_MATCHES_FILE, SIDECAR_ENRICH_MAX_AGE_MS,
    SIDECAR_ENRICH_PENDING_CAP,
};
use hm_data::matches::record::{match_record_key, sanitize_match_record};
use hm_data::matches::store::{MatchStore, MatchStoreOptions};
use hm_data::meta::{MetaStatsDb, MetaStatsSource};
use hm_data::net::http_client::HttpClient;
use hm_data::net::policy::resolve_proxy_config;
// WP-4F / F1-08：数据源镜像、离线快照模式、国服官网卡库兜底
use hm_data::cards::cn_official::CnCardsFallback;
use hm_data::net::health::{HealthTrackingHttpClient, NetHealthTracker};
use hm_data::net::sources::{DataSourceBases, DataSourcesLoadResult};
use hm_data::quality::QualityStore;

use crate::context::AppContext;
use crate::lock_order::{read_ranked, write_ranked, LockRank, OrderedMutex, OrderedRwLock, Ranked};

/// 竞技场某职业的逐卡云统计表（普通 / 地下各一份；clippy::type_complexity）。
type ArenaClassTable = IndexMap<String, ArenaCardCloudStat>;

/// WP-4A（F1-03 / F1-09，PR-01 / 02 / 05）：原型库装配、历史回填、本机历史索引、对阵矩阵、
/// 应用内刷新（`stores/archetype_ops.rs`；不新增锁，也不新增嵌套取锁）。
mod archetype_ops;
pub use archetype_ops::{
    apply_archetypes_draft, archetype_lang, refresh_archetypes_draft, revert_archetypes,
    spawn_archetype_backfill,
};

/* ───────────────────────────── 常量 ───────────────────────────── */

/// 写盘防抖 / 竞技场静默窗的驱动节拍。
pub const STORE_FLUSH_TICK_MS: u64 = 250;
/// 云统计固定周期（TS `CLOUD_CACHE_TTL_MS`，12 h）。
pub const CLOUD_REFRESH_INTERVAL_MS: i64 = CLOUD_CACHE_TTL_MS;
/// 战棋榜刷新的轮询节拍；真正该不该刷由 `bg_leaderboard_refresh_blocked` 判。
pub const LEADERBOARD_TICK_MS: u64 = 60_000;
/// 竞技场职业分表拉取失败（404 / 网络）后的冷却（B4-05）：旧实现失败即清在途键，
/// 进行中的轮次存在时**每个广播帧**都重打 CDN（每次 2 个 URL）。
pub const ARENA_CLASS_FETCH_COOLDOWN_MS: i64 = 30 * 60 * 1000;

/* ───────────────────────────── 路径 ───────────────────────────── */

/// 存储文件路径（TS `fsSafe.userDataFile` 的那一组）。
#[derive(Debug, Clone)]
pub struct StorePaths {
    /// `%APPDATA%\HearthMate`
    pub user_data: PathBuf,
    /// 随包数据目录（`<appPath>/data`）：卡库快照 / 关系 / Firestone 包 / meta / 原型。
    pub bundled_data: PathBuf,
    /// `<userData>/cards`（卡库缓存 + `art/` 子目录）
    pub cards_cache: PathBuf,
    /// `<userData>/cloud-cache`
    pub cloud_cache: PathBuf,
    /// `<userData>/matches.json`
    pub matches: PathBuf,
    /// `<userData>/pending-matches.json`
    pub pending_matches: PathBuf,
    /// `<userData>/decks.json`
    pub decks: PathBuf,
    /// `<userData>/arena.json`
    pub arena: PathBuf,
    /// `<userData>/quality.json`
    pub quality: PathBuf,
    /// `<userData>/skins`（`skin-pick-image` 的落地目录）
    pub skins: PathBuf,
    /// `<userData>/arena-repaired-v3`（一次性修复标记；v2 → v3 见 A1-07）
    pub arena_repair_flag: PathBuf,
}

impl StorePaths {
    /// 从 userData 根与随包数据目录推出其余路径。
    #[must_use]
    pub fn new(user_data: &Path, bundled_data: &Path) -> Self {
        Self {
            bundled_data: bundled_data.to_path_buf(),
            cards_cache: user_data.join("cards"),
            cloud_cache: user_data.join("cloud-cache"),
            matches: user_data.join("matches.json"),
            pending_matches: user_data.join(PENDING_MATCHES_FILE),
            decks: user_data.join("decks.json"),
            arena: user_data.join("arena.json"),
            quality: user_data.join("quality.json"),
            skins: crate::paths::skins_dir(user_data),
            arena_repair_flag: user_data.join(ARENA_REPAIR_FLAG),
            user_data: user_data.to_path_buf(),
        }
    }
}

/* ───────────────────────────── 设置快照 ───────────────────────────── */

/// 装配与后台任务要用的设置切片（一次取齐，避免反复进 `Ctx` 锁）。
#[derive(Debug, Clone, Default)]
pub struct SettingsSnapshot {
    pub lang: String,
    pub cloud_stats_enabled: bool,
    pub meta_demo_mode: bool,
    pub proxy_mode: String,
    pub proxy_url: String,
    pub constructed_rank: String,
    pub constructed_time: String,
    pub bg_mmr_slice: String,
    pub bg_time_slice: String,
    pub arena_time_slice: String,
    /// 国服官网卡库兜底（WP-4F / F1-08）
    pub cn_cards_fallback: bool,
}

impl SettingsSnapshot {
    /// 从设置库取一份（在 `Ctx` 锁内调用，出锁后再用）。
    #[must_use]
    pub fn of(settings: &crate::settings::SettingsStore) -> Self {
        Self {
            lang: settings.text("lang").to_string(),
            cloud_stats_enabled: settings.flag("cloudStatsEnabled"),
            meta_demo_mode: settings.flag("metaDemoMode"),
            proxy_mode: settings.text("proxyMode").to_string(),
            proxy_url: settings.text("proxyUrl").to_string(),
            constructed_rank: settings.text("constructedRank").to_string(),
            constructed_time: settings.text("constructedTime").to_string(),
            bg_mmr_slice: settings.text("bgMmrSlice").to_string(),
            bg_time_slice: settings.text("bgTimeSlice").to_string(),
            arena_time_slice: settings.text("arenaTimeSlice").to_string(),
            cn_cards_fallback: settings.flag("cnCardsFallback"),
        }
    }

    /// 设置页那几项 → [`CloudSlice`]（TS `cloudSliceFromSettings`）。
    #[must_use]
    pub fn cloud_slice(&self) -> CloudSlice {
        use hm_data::cloud::slices as s;
        let base = s::default_cloud_slice();
        CloudSlice {
            constructed_rank: s::parse_constructed_rank(Some(&self.constructed_rank))
                .unwrap_or(base.constructed_rank),
            constructed_time: s::parse_constructed_time(Some(&self.constructed_time))
                .unwrap_or(base.constructed_time),
            constructed_format: None,
            bg_mmr_slice: s::parse_bg_mmr_slice(Some(&self.bg_mmr_slice))
                .unwrap_or(base.bg_mmr_slice),
            bg_time_slice: s::parse_bg_time_slice(Some(&self.bg_time_slice))
                .unwrap_or(base.bg_time_slice),
            arena_time_slice: Some(
                s::parse_arena_time_slice(Some(&self.arena_time_slice))
                    .or(base.arena_time_slice)
                    .unwrap_or_else(|| s::ARENA_TIME_SLICE.to_string()),
            ),
        }
    }
}

/* ───────────────────────────── 云内存态 ───────────────────────────── */

/// `mainCloud.ts` 里散在 `AppContext` 上的云内存态。
#[derive(Debug, Default)]
pub struct CloudState {
    pub bg_heroes: Option<IndexMap<String, BgHeroCloudStat>>,
    /// WP-4C（F1-07）：战棋饰品选取后平均名次 / 选取率（Firestone，云统计开关下）
    pub bg_trinkets: Option<IndexMap<String, hm_data::cloud::bg_trinkets::BgTrinketCloudStat>>,
    pub arena_cards: Option<IndexMap<String, ArenaCardCloudStat>>,
    pub arena_ug_cards: Option<IndexMap<String, ArenaCardCloudStat>>,
    pub arena_class_normal: Option<IndexMap<String, ArenaClassCloudStat>>,
    pub arena_class_ug: Option<IndexMap<String, ArenaClassCloudStat>>,
    /// 职业分表（TS `cloudArenaClassNormal`）：`职业键 → 卡表`，按当前英雄职业按需拉。
    pub arena_by_class_normal: IndexMap<String, IndexMap<String, ArenaCardCloudStat>>,
    pub arena_by_class_ug: IndexMap<String, IndexMap<String, ArenaCardCloudStat>>,
    /// 在途的职业分表拉取键（`职业@时间切片`）；空 = 没有在跑的。
    pub arena_class_fetch_key: String,
    /// 职业分表拉取失败的时刻（B4-05）：键 `arena|职业@时间切片` / `underground|…`，
    /// [`ARENA_CLASS_FETCH_COOLDOWN_MS`] 内不再出网。
    pub arena_class_failed_at: IndexMap<String, i64>,
    pub archetypes: Option<IndexMap<String, ConstructedArchetypeCloudStat>>,
    pub constructed_loaded: bool,
    pub constructed_format: String,
    pub constructed_selection: Option<ConstructedSelection>,
    /// TS `cloudConstructedDeckKey`：牌表 + 切片 + 环境 + 职业的合成键。
    pub constructed_deck_key: String,
    /// 下一轮构筑刷新要用的入参（由引擎侧的当前卡组 / 对局推出来）。
    pub constructed_input: ConstructedInput,
    pub stats_updated_at: Option<f64>,
    pub stats_fetched_at: Option<f64>,
    pub stats_stale_at: Option<f64>,
    pub degraded: bool,
    pub upstream_constructed_patch: Option<String>,
    pub arena_patch_start_ms: Option<i64>,
    /// 最近一次拿到的竞技场发现池（非空才记；经 [`sync_engine_arena_discover`] 挂进引擎）。
    pub arena_discover_ids: Option<Vec<String>>,
    pub leaderboard_rows: Vec<hm_data::cloud::leaderboard::BgLeaderboardRow>,
    pub leaderboard_fetched_at: i64,
    pub leaderboard_failed_at: i64,
    /// 手上这份榜是不是 Duo 榜（B3-11：Duo 局查 `battlegroundsduo`，切模式立即重拉）
    pub leaderboard_duo: bool,
    /// 连续全失败次数的退避状态（TS `cloudStatsRetryFailCount`）。
    pub retry: CloudRetryState,
}

/// [`Stores::meta_shard`] 的竞技场叠加入参（C2-04，TS `buildMetaStats(game)`）：
/// 竞技场对局里把当前模式 + 职业的竞技场卡牌胜率叠进 `metaStats`（只覆盖 wr / wrN / wrReliable）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArenaMetaInput {
    /// 对局 gameType 推出的竞技场模式
    pub mode: hm_core::types::ArenaMode,
    /// 我方职业（`MAGE` 等）；职业分表优先，缺表回退全职业表
    pub hero_class: Option<String>,
    /// `cloudStatsEnabled`：关着就不叠（竞技场表来自云端）
    pub cloud_enabled: bool,
}

/// [`Stores::cloud_shard`] 的入参（TS `buildCloudState` 读的那几项设置）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CloudShardInput {
    /// `cloudStatsEnabled`
    pub enabled: bool,
    /// `constructedRank`（原样透出到 `cloud.constructed.rank`，C2-05）
    pub constructed_rank: String,
    /// `constructedTime`（原样透出到 `cloud.constructed.time`）
    pub constructed_time: String,
}

impl CloudShardInput {
    /// 从设置库取一份（在 `Ctx` 锁内调用）。
    #[must_use]
    pub fn of(settings: &crate::settings::SettingsStore) -> Self {
        Self {
            enabled: settings.flag("cloudStatsEnabled"),
            constructed_rank: settings.text("constructedRank").to_string(),
            constructed_time: settings.text("constructedTime").to_string(),
        }
    }
}

/// [`Stores::build_arena_offer`] 的入参：内存侧车那一帧的三选一候选 + 当前场景。
#[derive(Debug, Clone, Default)]
pub struct ArenaOfferInput {
    /// `m_choices`（恰好 3 张才算数）。
    pub choices: Option<Vec<String>>,
    /// 与 `choices` 对齐的礼包子卡。
    pub packages: Option<Vec<Vec<String>>>,
    /// 礼包弹层里展开的子卡。
    pub package_popup: Option<Vec<String>>,
    /// `LoadingScreen` 的当前场景（`DRAFT` 才允许回放上一帧）。
    pub scene: Option<String>,
}

/// 构筑云统计的入参（TS `refreshCloudStats` 开头从 tracker 取的那四项）。
#[derive(Debug, Clone, Default)]
pub struct ConstructedInput {
    /// 当前卡组里 `initial > 0` 的 cardId（已排序）。
    pub preferred_card_ids: Vec<String>,
    /// 先后手 / 对阵切片。
    pub mulligan: hm_data::cloud::parse::ConstructedMulliganSlice,
    /// `standard` / `wild`。
    pub format: String,
    /// 我方英雄职业（`MAGE` 等）。
    pub hero_class: String,
}

impl CloudState {
    /// TS `stopCloudStats()` 的清空段。
    fn reset(&mut self) {
        let leaderboard = std::mem::take(&mut self.leaderboard_rows);
        let fetched = self.leaderboard_fetched_at;
        let duo = self.leaderboard_duo;
        *self = Self::default();
        // 榜单与云统计开关无关（战棋对局才拉），不随之清空
        self.leaderboard_rows = leaderboard;
        self.leaderboard_fetched_at = fetched;
        self.leaderboard_duo = duo;
    }
}

/// 云统计的设置面（`cloudStatsEnabled` + 切片）与提交代际。
///
/// 每次 [`Stores::apply_cloud_settings`] 抬一次 `generation`；锁外跑的一轮刷新在提交前核对它，
/// 对不上就整轮作废——设置已经变了，旧切片的结果不能写进新状态。
#[derive(Debug, Clone)]
struct CloudConfig {
    enabled: bool,
    slice: CloudSlice,
    generation: u64,
}

/// 锁外跑一轮用的工作副本（[`Stores::cloud_working_copy`]）。
#[derive(Debug)]
pub struct CloudRound {
    /// 服务副本：开关与切片已按取副本那一刻的设置摆好。
    pub service: CloudStatsService,
    generation: u64,
}

/* ───────────────────────────── 记忆化 ───────────────────────────── */

/// 按版本号记忆化的重字段（TS `main.ts` 的 `MemoCell` 一族）。
///
/// 每次重建 `rev` +1：分片广播按 revision 判变（[`crate::state::ShardValue`]，AR-06），
/// 与 TS 的「按引用判变」同义——键没变 → 同一个 `rev`、同一个 `Arc<Value>`，不深拷贝、不深比较。
///
/// **只做查 / 存**（A2-04 = C1-02）：`memo` 是锁序表里的叶子，持着它不许再取任何锁，
/// 所以构建一律在锁外做完再 [`Memo::store`]。
#[derive(Debug, Default)]
struct Memo {
    key: String,
    value: Arc<Value>,
    rev: u64,
    primed: bool,
}

impl Memo {
    /// 键命中时返回缓存（**先比键**：调用方据此决定要不要构建，AR-06）。
    fn hit(&self, key: &str) -> Option<crate::state::ShardValue> {
        (self.primed && self.key == key)
            .then(|| crate::state::ShardValue::versioned(self.rev, Arc::clone(&self.value)))
    }

    /// 存一份锁外构建好的值。
    ///
    /// 构建在锁外，两条线程可能同时未命中、各建一份：同键已被别人先存上时沿用那一份
    /// （同键 ⇒ 同输入 ⇒ 同值），`rev` 不空跳——否则分片会被白白重发一次。
    fn store(&mut self, key: &str, value: Value) -> crate::state::ShardValue {
        if let Some(hit) = self.hit(key) {
            return hit;
        }
        self.key = key.to_string();
        self.value = Arc::new(value);
        self.rev += 1;
        self.primed = true;
        crate::state::ShardValue::versioned(self.rev, Arc::clone(&self.value))
    }
}

/// 竞技场轮次视图（`get-arena-runs` 的行 + `hs.arenaSeason`，C1-04）。
///
/// 记忆化存 `Arc`：每帧 [`Stores::arena_season`] 只读赛季摘要与行数，命中时零深拷贝
/// （旧实现命中也把整份轮次行 `Value` 深拷贝两遍，500 轮每帧 +73 ms）。
#[derive(Debug)]
pub struct ArenaRunsView {
    /// 全部轮次行（时间正序，未按赛季过滤）。每行一个 `Arc`：重建时没变的轮直接复用上一次的行（IR2-H-01）
    pub rows: Vec<Arc<Value>>,
    /// 赛季摘要
    pub season: hm_data::arena::season::ArenaSeasonRecap,
    /// `hs.arenaSeason`（类型化，每帧直接克隆这份小对象，C1-01）
    pub season_vm: hm_core::types::ArenaSeasonVM,
    /// `hs.arenaRedraft`：进行中轮次处于重抽时的整副排序（WP-4D，F1-06 b）；与轮次行同一次构建
    pub redraft: Option<hm_core::types::ArenaRedraftVM>,
}

/// 存档问题的发布快照（B4-02）。
#[derive(Debug, Default)]
struct IssueBoard {
    /// `MatchStore::issues()` 的最近一份
    matches: Vec<StoreIssue>,
    /// 本次启动「从备份恢复」的换入结论（B4-08）
    restore: Option<RestoreNotice>,
    /// 用户可编辑配置文件的有损读（IR-C-06）：文件名 → 那一条；重读时按文件替换 / 清掉。
    config: IndexMap<String, StoreIssue>,
}

impl IssueBoard {
    /// 按这一次读盘的结论更新某个配置文件的有损读问题（IR-C-06）。
    fn note_config_read(&mut self, file_name: &str, lossy: bool) {
        if lossy {
            self.config
                .insert(file_name.to_string(), lossy_config_issue(file_name));
        } else {
            self.config.shift_remove(file_name);
        }
    }
}

/// 用户可编辑配置文件不是 UTF-8 时挂的存档问题（IR-C-06）：`detail` = `invalid-utf8: <文件名>`。
///
/// 旧实现只写一行 warn：记事本另存 ANSI 的 `archetypes.json` 按 U+FFFD 替换后照常生效，
/// 原型名显示成「��」，状态页的存档问题一栏却是空的。
fn lossy_config_issue(file_name: &str) -> StoreIssue {
    StoreIssue {
        store: hm_core::types::StoreKind::Config,
        kind: hm_core::types::StoreIssueKind::Corrupt,
        ts: Clock::System.now_ms(),
        backup: None,
        dropped: None,
        total: None,
        detail: Some(format!("{}: {file_name}", hm_data::fs::INVALID_UTF8_DETAIL)),
    }
}

/// 「从备份恢复」换入结论的种类（B4-08）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreNoticeKind {
    /// 已换入。
    Applied,
    /// 失败、已撤销，下次启动再试。
    Deferred,
    /// 失败且不再重试（到上限 / 撤销未完成）。
    Failed,
    /// 标记无效，已丢弃（数据未动）。
    Discarded,
}

impl RestoreNoticeKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::Deferred => "deferred",
            Self::Failed => "failed",
            Self::Discarded => "discarded",
        }
    }
}

/// 本次启动的换入结论：首帧经 `hs.restoreNotice` 上屏 toast 一次；未成功的另挂一条存档问题。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreNotice {
    pub kind: RestoreNoticeKind,
    /// 换入的文件数（只有 `Applied` 有意义）。
    pub files: usize,
    /// 已失败次数（`Deferred` / `Failed`）。
    pub attempts: u32,
    pub error: Option<String>,
    /// 结论产生的时刻（渲染层据此只提示一次）。
    pub ts: i64,
}

impl RestoreNotice {
    #[must_use]
    pub fn new(
        kind: RestoreNoticeKind,
        files: usize,
        attempts: u32,
        error: Option<String>,
        ts: i64,
    ) -> Self {
        Self {
            kind,
            files,
            attempts,
            error,
            ts,
        }
    }

    /// `HsVM.restoreNotice` 契约类型（C1-01 合并时由手拼 JSON 改为类型化）。
    fn to_vm(&self) -> hm_core::types::RestoreNoticeVM {
        use hm_core::types::RestoreNoticeKind as K;
        hm_core::types::RestoreNoticeVM {
            kind: match self.kind {
                RestoreNoticeKind::Applied => K::Applied,
                RestoreNoticeKind::Deferred => K::Deferred,
                RestoreNoticeKind::Failed => K::Failed,
                RestoreNoticeKind::Discarded => K::Discarded,
            },
            files: i64::try_from(self.files).unwrap_or(i64::MAX),
            attempts: i64::from(self.attempts),
            error: self.error.clone(),
            ts: self.ts,
        }
    }

    /// 没恢复成的那几种挂一条存档问题（状态页常驻，直到下次启动）。
    fn issue(&self) -> Option<StoreIssue> {
        (self.kind != RestoreNoticeKind::Applied).then(|| StoreIssue {
            store: hm_core::types::StoreKind::Restore,
            kind: hm_core::types::StoreIssueKind::PersistFailed,
            ts: self.ts,
            backup: None,
            dropped: None,
            total: None,
            detail: Some(format!(
                "{}{}",
                self.kind.as_str(),
                self.error
                    .as_deref()
                    .map(|e| format!(": {e}"))
                    .unwrap_or_default()
            )),
        })
    }
}

#[derive(Debug, Default)]
struct StateMemo {
    meta: Memo,
    meta_sources: Memo,
    cloud: Memo,
    /// 竞技场轮次视图（类型化 `Arc`，C1-04）
    arena_runs: Option<(String, Arc<ArenaRunsView>)>,
    /// 轮次视图真正重建的次数（回归测试据此断言「连续两帧不重建」）
    arena_runs_builds: u64,
    /// 逐轮评分的增量缓存（IR2-H-01）：随轮次视图一起换，下一次未命中时按轮复用
    arena_rows: Option<Arc<ArenaRowCache>>,
    /// 逐轮真正重算过的轮数累计（回归测试：选秀每抓一张只重算当前轮）
    arena_rows_scored: u64,
    /// 持着广播锁时发生的轮次视图重建（回归测试：锁外预热之后应恒为 0；生产构建不记）
    arena_runs_builds_locked: u64,
    /// 三选一评分的记忆化（IR2-H-04）：键（候选 + 当前轮 + 卡库 / 云表指纹）→ 评分
    arena_offer: Option<(String, Option<hm_core::types::ArenaOfferVM>)>,
    /// 三选一真正重新打分的次数（回归测试：连续两帧同输入不重算）
    arena_offer_builds: u64,
    /// [`StoreLookups`] 的类型化缓存（`Memo` 只存 `Value`，这里存的是结构体）
    lookups: Option<(String, Arc<StoreLookups>)>,
    /// 查表面重建时现算的牌表指纹累计（IR2-H-06 回归：追加一局只补算新行）
    lookups_fingerprints: u64,
    /// 对阵矩阵的记忆化（IR2-H-05 ④，`archetype_ops`）：键 → 结果
    archetype_matrix: Option<(String, hm_data::archetypes::matrix::ArchetypeMatrix)>,
    /// 对阵矩阵真正重算的次数（回归测试）
    archetype_matrix_builds: u64,
}

/* ─────────────────── 锁外查表面（compose_frame 用） ─────────────────── */

/// 战绩行在「卡组战绩 / 重逢战绩」上只用到这几列。
#[derive(Debug, Clone)]
pub struct MatchLite {
    /// 落库时的卡组码；`matchesShareDeckList` 按牌表比，不是按码逐字比
    pub deck_code: Option<String>,
    /// `deck_code` 的牌表指纹，**在这里算一次**。
    ///
    /// 直接在每帧里调 `matches_share_deck_list` 的话，活动集每一行都要 base64 解码 +
    /// 序列化两遍（`deck_list_fingerprint` 对两侧各跑一次），2000 条实测 ~22 ms/帧（release），
    /// 而这段跑在 `Ctx` 互斥锁内。TS 侧 `withDeckRecord` 按 `(卡组码, matchesRevision)`
    /// 记忆化，整个扫描只在换卡组或新落库时跑一次——这里用同样的口径：指纹随版本号算一次，
    /// 帧里只剩字符串比较。
    pub deck_fingerprint: Option<String>,
    pub opp_name: Option<String>,
    pub result: String,
    /// 对局类型（IR2-I-01）：战棋 / 佣兵的旧记录可能带着上一局构筑的卡组码，
    /// 卡组战绩读时按它排除；战棋「前四记 WON」也不进重逢战绩。
    pub game_type: Option<String>,
}

impl MatchLite {
    /// 与当前卡组是否同牌表。语义逐条对齐 `matches_share_deck_list`：
    /// 两边都非空 → 先逐字比码，再比指纹，且**本行指纹必须存在**（解不开的码不算命中）。
    #[must_use]
    pub fn shares_deck_list(&self, code: &str, code_fingerprint: Option<&str>) -> bool {
        let Some(mine) = self.deck_code.as_deref().filter(|c| !c.is_empty()) else {
            return false;
        };
        if code.is_empty() {
            return false;
        }
        if mine == code {
            return true;
        }
        self.deck_fingerprint.is_some() && self.deck_fingerprint.as_deref() == code_fingerprint
    }
}

/// 卡组库里一套的极简投影（[`StoreLookups::deck_lib`]，r14）：认「当前卡组是库里哪一套」只要 id、码与牌表指纹。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeckLibLite {
    /// `SavedDeck.id`
    pub id: String,
    /// `SavedDeck.code`
    pub code: String,
    /// `code` 的牌表指纹（`hm_core::deckstring::deck_list_fingerprint`，随卡组库版本号算一次；解不开为 `None`）
    pub fingerprint: Option<String>,
}

/// `Ctx` 锁**外**取好的查表面：帧装配时 [`crate::app::compose_frame`] 只做纯查表。
///
/// 这几项的共同点是「要先有对局态才知道查什么」——卡组码、对手名、发现候选、战棋英雄
/// 都出自 `Engine::state_snapshot`，而存储调用会读写磁盘，不能进 `Ctx` 锁。于是按版本号
/// 在锁外整片取好（`Arc` 共享，每帧克隆是 O(1)），装配时只按键查（S5 起 `compose_frame`
/// 本身也在引擎锁与 `Ctx` 锁之外，见 [`crate::app::serial_frame`]）。
#[derive(Debug, Default)]
pub struct StoreLookups {
    /// 活动集战绩（`MatchStore::list` 的极简投影）
    pub matches: Vec<MatchLite>,
    /// 发现助手抽到胜率：键与 `MetaStatsDb` 内部的 `cards` 同键，查询侧复现它的归一化回退
    pub discover_wr: IndexMap<String, (f64, Option<f64>)>,
    /// 云端战棋英雄场均 / 前四 / 第一
    pub bg_heroes: IndexMap<String, BgHeroCloudStat>,
    /// 官方战棋榜（对手 MMR）
    pub leaderboard: Vec<hm_core::bg::leaderboard::BgLeaderboardRow>,
    /// WP-4C（F1-07）：云端战棋饰品统计（云统计关闭时为空）
    pub bg_trinkets: IndexMap<String, hm_data::cloud::bg_trinkets::BgTrinketCloudStat>,
    /// WP-4C（F1-07）：本机战绩派生的饰品 / 黑暗赠礼统计（单人 / Duo 分桶）
    pub bg_offer_mine: hm_core::bg::offers::BgOfferPersonalStats,
    /// r14：卡组库逐套的极简投影，顺序同 `deck-lib-list` 的回包（`DeckVM.libDeckId` 的数据源）
    pub deck_lib: Vec<DeckLibLite>,
}

impl StoreLookups {
    /// 当前卡组码在卡组库里是哪一套（TS `shared/overlay/panel.ts` `deckIndexOf` 884–893）：先认码文本相同的第一套
    /// （常见路径），认不出再按牌表指纹认第一套（`sameDeckList`：同一张牌表的码可以有不止一种写法）；`code` 为空、
    /// 或库里没有同牌表的一套时 `None`。`code_fingerprint` 是当前码的指纹（帧里只算一次）。
    #[must_use]
    pub fn deck_lib_id_of(&self, code: &str, code_fingerprint: Option<&str>) -> Option<&str> {
        if code.is_empty() {
            return None;
        }
        self.deck_lib
            .iter()
            .find(|d| d.code == code)
            .or_else(|| {
                let fp = code_fingerprint?;
                self.deck_lib
                    .iter()
                    .find(|d| d.fingerprint.as_deref() == Some(fp))
            })
            .map(|d| d.id.as_str())
    }

    /// `MetaStatsDb::get` 的同款归一化回退：先按归一 id 查，再按原样查。
    #[must_use]
    pub fn discover_wr_of(&self, card_id: &str) -> Option<(f64, Option<f64>)> {
        if card_id.is_empty() {
            return None;
        }
        self.discover_wr
            .get(hm_data::archetypes::normalize_card_id(card_id))
            .or_else(|| self.discover_wr.get(card_id))
            .copied()
    }
}

/* ───────────────────────────── 版本号 ───────────────────────────── */

#[derive(Debug, Default)]
struct Revisions {
    matches: AtomicI64,
    /// 「竞技场局战绩」版本号（IR2-H-01）：竞技场轮次视图的 W-L 只看竞技场局，旧键用
    /// `matchesRevision`，任何模式落库都整份重建。[`Stores::bump_matches_revision`] 保守地一起抬；
    /// 确知只动了非竞技场局的路径走 [`Stores::bump_matches_revision_non_arena`]。
    arena_matches: AtomicI64,
    arena: AtomicI64,
    meta: AtomicI64,
    /// 云数据代际：每轮刷新落地、每次开关重配都 +1，供分片记忆化判「云数据变了」。
    cloud_generation: AtomicI64,
    /// 卡组库版本号（r14）：[`Stores::with_deck_lib_mut`] 每次改完 +1，查表面（[`Stores::state_lookups`]）据此
    /// 重取 [`StoreLookups::deck_lib`]。
    deck_lib: AtomicI64,
    /// 云统计循环的代际（CR-30）：**只在** [`sync_cloud_stats`] 起新循环时 +1。
    ///
    /// 以前循环拿 `cloud_generation` 判「自己是不是最新那条」，而每轮刷新成功都会抬
    /// `cloud_generation` → 首轮成功后循环自行退出，12 h 周期刷新与部分失败退避全部失效。
    cloud_loop_epoch: AtomicI64,
}

impl Revisions {
    /// 起一条新的云统计循环，返回它的代际；旧循环在下一次检查时退出。
    fn begin_cloud_loop(&self) -> i64 {
        self.cloud_loop_epoch.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// `epoch` 这条循环是否仍是最新的（不受每轮刷新抬 `cloud_generation` 的影响）。
    fn cloud_loop_current(&self, epoch: i64) -> bool {
        self.cloud_loop_epoch.load(Ordering::Relaxed) == epoch
    }

    /// 一轮云数据落地 / 重配后抬云数据代际（分片记忆化键）。
    fn bump_cloud_generation(&self) {
        self.cloud_generation.fetch_add(1, Ordering::Relaxed);
    }
}

/* ───────────────────────── 重试队列 ───────────────────────── */

/// 落库失败的受控重试队列（TS `tracker` 里的 `pendingMatchWrites` / `failedMatchWrites`）。
#[derive(Debug, Default)]
struct PendingQueue {
    pending: Vec<PendingMatchWrite>,
    failed: Vec<FailedMatchWrite>,
    spill_error: Option<String>,
}

/// [`Stores::on_match`] 的结果（调用方据此决定要不要广播）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MatchLanded {
    /// 是不是一条新记录（`append_unique` 的返回值）。
    pub appended: bool,
    /// 本条进了重试队列。
    pub queued: bool,
    /// 本条被判永久失败。
    pub failed: bool,
}

/// 本次运行没能保存的对局（`HsVM.lostMatches`，C8）：只增不减，进程重启归零。
///
/// 两个来源都记在这里：持久化线程投递 panic 时那份 drain 里带的对局（[`Stores::note_lost_matches`]，
/// 由 `app.rs` 的健康回调调用）、重试队列判永久失败（`invalid`）放弃的对局（`Stores::enqueue_failure`）。
/// 不是锁、不进锁序表：两个原子量各自读写，帧里偶尔读到「计数已涨、时刻还是上一次」无妨。
#[derive(Debug, Default)]
struct LostMatches {
    count: AtomicI64,
    last_at: AtomicI64,
}

/* ───────────────────────── 品质档案桥 ───────────────────────── */

/// `hm_core::tracker::QualityStore`（Tracker 要的那一面）→ [`Stores::with_quality`]。
///
/// TS 里 `bootTracker` 直接把 `QualityStore` 实例塞给 tracker；Rust 侧 tracker 住在
/// 引擎锁内（S5，此前是 `Ctx` 锁内）、存储住在锁外，所以中间隔一层 `Arc<Stores>`。
///
/// **不做 IO**：`hm_data` 的 `QualityStore::set` 只置脏标，真正落盘由
/// [`spawn_flush_loop`] 的 `flush_dirty` 驱动——否则每学一张牌就写一次盘，
/// 而且会在引擎锁内做 IO。
#[derive(Debug)]
pub struct QualityBridge(Arc<Stores>);

impl QualityBridge {
    #[must_use]
    pub fn new(stores: &Arc<Stores>) -> Self {
        Self(Arc::clone(stores))
    }
}

impl hm_core::tracker::QualityStore for QualityBridge {
    /// hm-data 的键是字符串 dbfId（存档里就是那样），hm-core 要的是数字。
    fn get(&self, key: &str) -> Option<IndexMap<i64, i64>> {
        let raw = self.0.with_quality(|q| q.get(key))?;
        let out: IndexMap<i64, i64> = raw
            .into_iter()
            .filter_map(|(k, v)| k.parse::<i64>().ok().map(|k| (k, v)))
            .collect();
        (!out.is_empty()).then_some(out)
    }
    fn set(&mut self, key: &str, dbf_id: i64, premium: i64) {
        self.0.with_quality(|q| q.set(key, dbf_id, premium));
    }
}

/* ───────────────────────── 原型库桥 ───────────────────────── */

/// `hm_core::tracker::ArchetypeDb`（Tracker 要的那一面）→ [`Stores::with_archetypes`]。
///
/// 与 [`QualityBridge`] 同理隔一层 `Arc<Stores>`：原型库住在 `Ctx` 锁外，
/// 而 `trackerOpp` 每次算 `oppVM` 都要查一次。查询是纯内存匹配（`ArchetypeDb::match`
/// 在开档时就把核心卡编译好了），**不做 IO**。
#[derive(Debug)]
pub struct ArchetypeBridge(Arc<Stores>);

impl ArchetypeBridge {
    #[must_use]
    pub fn new(stores: &Arc<Stores>) -> Self {
        Self(Arc::clone(stores))
    }
}

impl hm_core::tracker::ArchetypeDb for ArchetypeBridge {
    /// 实时匹配 + 逐张推测（WP-4A / F1-09）；字段映射见 [`archetype_ops::match_with_guess`]。
    fn match_archetype(
        &self,
        klass: Option<&str>,
        played: &[String],
        lang: &str,
    ) -> Option<hm_core::tracker::ArchetypeHit> {
        archetype_ops::match_with_guess(&self.0, klass, played, lang)
    }

    /// 结算写入战绩的判定（WP-4A / F1-03；与历史回填同一个纯函数）。
    fn classify_for_record(
        &self,
        klass: Option<&str>,
        played: &[String],
    ) -> Option<hm_core::types::MatchOppArchetype> {
        archetype_ops::classify_for_record(&self.0, klass, played)
    }
}

/* ───────────────────────── 卡库稀有度桥 ───────────────────────── */

/// `ArenaStore` 的稀有度查询（TS `opts.rarityOf`）。
#[derive(Debug)]
struct CardsRarity(Arc<RwLock<CardsDb>>);

impl RarityLookup for CardsRarity {
    /// `ArenaStore` 持着 `arena` 锁调它：锁序表里 `arena` 排在 `cards` 之前。
    fn rarity_of(&self, card_id: &str) -> Option<String> {
        let db = read_ranked(&self.0, LockRank::Cards);
        db.get(card_id).and_then(|c| c.rarity.clone())
    }
}

/// 带秩的卡库写入口（IR2-A-08 ③）：hm-data 的分段加载（`load_cards_phased` 一族）经它取 `cards`
/// 写锁，debug 构建照样记账。旧实现直接把裸 `RwLock<CardsDb>` 交给 hm-data，那几次写锁不入账，
/// 「持着更靠后的锁去加载卡库」这种反序报不出来。
struct RankedCards<'a>(&'a RwLock<CardsDb>);

impl hm_data::cards::db::CardsDbAccess for RankedCards<'_> {
    fn with_db<R>(&self, f: impl FnOnce(&mut CardsDb) -> R) -> R {
        f(&mut write_ranked(self.0, LockRank::Cards))
    }
}

/* ───────────────────────────── Stores ───────────────────────────── */

/// 全部 hm-data 存储的持有者。进程内一份，放在 `AppContext` 的**锁外**。
#[derive(Debug)]
pub struct Stores {
    paths: StorePaths,
    /// 工作卡库。与 hm-data 的分段加载、`ArenaStore` 的稀有度桥共用，所以是裸 `RwLock`；
    /// 本模块内一律经 [`Stores::cards_read`] / [`Stores::cards_write`]（带秩记账）取。
    cards: Arc<RwLock<CardsDb>>,
    /// 不可变卡库快照（[`Stores::cards_snapshot`]）：整份换新，永不就地改。
    cards_ro: OrderedRwLock<Arc<CardsDb>>,
    matches: OrderedMutex<MatchStore>,
    spill: OrderedMutex<PendingMatchSpill>,
    queue: OrderedMutex<PendingQueue>,
    /// 侧车补录队列（TS `mainIntegrations.pendingSidecarEnrichment`，进程内有效，CR-22）：
    /// 落库时侧车还没读到 MMR / 段位的近期对局，等后续内存帧补写。
    sidecar_enrich: OrderedMutex<Vec<PendingSidecarEnrichment>>,
    /// 内存侧车牌集的去重状态与帧计数（C1-10，原 `memory` 里的进程级 static）：
    /// 每份存储各一份，同进程的多份存储（并行单测）不再共用一份去重指纹。
    arena_mem_deck: OrderedMutex<crate::arena_mem_deck::ArenaMemoryDeckApply>,
    /// 竞技场档案的落盘串行闸（IR2-H-03）：写盘在 `arena` 锁外，两次落盘作业不得交错
    /// （旧作业晚于新作业落地会把盘上内容写回旧版）
    arena_io: OrderedMutex<()>,
    arena: OrderedMutex<ArenaStore>,
    deck_lib: OrderedMutex<DeckLibrary>,
    /// 品质档案的落盘串行闸（C1-06）：写盘在 `quality` 锁外，两次落盘作业不得交错
    quality_io: OrderedMutex<()>,
    quality: OrderedMutex<QualityStore>,
    meta: OrderedRwLock<MetaStatsDb>,
    archetypes: OrderedRwLock<ArchetypeDb>,
    /// 云统计开关 / 切片 / 代际（AR-01 / FN-D-02 的独立小锁，从不跨 IO 持有）。
    cloud_config: OrderedMutex<CloudConfig>,
    /// 服务本体：只在「取工作副本」与「提交一轮」时短持，出网在副本上做。
    cloud: OrderedMutex<CloudStatsService>,
    cloud_state: OrderedRwLock<CloudState>,
    art: OrderedMutex<CardArtCache>,
    /// 卡图缓存根目录（不可变：协议处理器算路径不取锁，AR-03）。
    art_root: PathBuf,
    /// 卡图回源池（单飞 + 有界工作线程，AR-03）。
    art_fetch: crate::card_art::ArtFetchPool,
    official: OrderedMutex<OfficialImagesCache>,
    http: OrderedRwLock<HttpSlot>,
    /// 上一次比对系统代理签名的时刻（B4-07；节流，免得每张卡图都读一遍注册表）。
    proxy_checked_at: AtomicI64,
    /// 存档问题快照（B4-02）：`with_matches` 见到 issues 变了才发布，
    /// 每帧的 [`Stores::store_issues`] 只读它，不再取 `matches` 锁（分页持锁时广播不被挡）。
    issue_board: OrderedMutex<IssueBoard>,
    /// 侧车牌集帧计数的已发布快照（C1-10，原 `memory::PUBLISHED_FRAME_STATS`）：叶子。
    /// 帧装配在数据面里读它（[`crate::app::DataPlane::collect`]，`Ctx` 锁外）。
    arena_frame_stats: OrderedMutex<Option<crate::arena_mem_deck::ArenaDeckFrameStats>>,
    /// `issue_board.matches` 对应的 [`MatchStore::issues_revision`]。
    matches_issue_rev: std::sync::atomic::AtomicU64,
    /// 「清除全部战绩」的代次（NEW-core-data-01）：[`Stores::clear_matches`] 清零轮次胜负快照时，在同一段
    /// `arena` 锁内加一；[`Stores::settle_arena_run_tallies`] 取活动集投影**之前**记下它，回 `arena` 锁写入时
    /// 核对——变了就说明手里的投影可能是清除前的，整批作废。不是锁，不进锁序表。
    ///
    /// NEW-r8-data-integ-05：`clear_all` 成功时在同一段 `matches` 锁内也加一；重投批次
    /// （[`Stores::retry_pending_matches`] / [`Stores::replay_pending_matches`]）取出时记下，每条落库前在
    /// `matches` 锁内核对，变了就丢弃（清除之后不再「复活」清除前的待重投战绩）。
    matches_clear_epoch: std::sync::atomic::AtomicU64,
    memo: OrderedMutex<StateMemo>,
    revisions: Revisions,
    /// 本次运行没能保存的对局（C8，`hs.lostMatches`）。
    lost_matches: LostMatches,
    /// 竞技场 contains 静默窗到期时刻；0 = 没有在跑的窗口。
    arena_contains_due: AtomicI64,
    /// 卡库加载者之间的互斥（AR-02）：`load` / `refresh_*` 分段执行、写锁只在换索引时短持，
    /// 两个加载者交错会互相覆盖，所以加载者之间串行——**读者不经过这把锁**。
    /// 锁序在 `cards` 之前。
    cards_load_gate: OrderedMutex<()>,
    /// 卡库下载 / 云刷新是否已经在跑（避免叠任务）。
    cards_loading: AtomicBool,
    cloud_refreshing: AtomicBool,
    /// 构筑卡组刷新的合并到期时刻（epoch ms）；0 = 没有排队的。
    constructed_due: AtomicI64,
    /// 卡库正文下载进度（C2-06）：已收字节 / 总字节；-1 = 没有在下载 / 总长未知。
    cards_dl_received: AtomicI64,
    cards_dl_total: AtomicI64,
    /// 进度变了、还没广播过（[`spawn_flush_loop`] 每拍取走一次，下载期间 ≤4 帧/s）。
    cards_dl_dirty: AtomicBool,
    /// 竞技场 / 品质写盘失败后的退避（B4-11）。
    flush_backoff: FlushBackoff,
    /// 最近一局的游戏客户端 build（Power.log `BuildNumber`，B2-09）；0 = 未知。
    game_build: AtomicI64,
    /// 为追游戏 build 自动刷新卡库：上一次是为哪个 build、在什么时刻试的（节流）。
    cards_catchup_build: AtomicI64,
    cards_catchup_at: AtomicI64,
    /// 为这个游戏 build 第一次追版本的时刻（等太久改慢节奏，IR-C-09-r1）。
    cards_catchup_since: AtomicI64,
    /* ── WP-4F / F1-08：国服网络 ── */
    /// 数据源基址（`cloud-endpoints.json` 的镜像覆盖；启动时读一次，之后不变）。
    data_sources: DataSourceBases,
    /// 全部出站请求的记账与「离线快照模式」判定：生产客户端外面套一层
    /// [`HealthTrackingHttpClient`]。内部是一把**叶子**互斥锁（只在判定 / 记账的几条语句内持有，
    /// 不跨网络、持有时不取任何锁），所以不进上面的锁序表。
    net_health: Arc<NetHealthTracker>,
    /// 国服官网卡库兜底的检索缓存 / 熔断 / 故障记账（同为内部叶子锁，不进锁序表）。
    cn_fallback: CnCardsFallback,
    /// 设置 `cnCardsFallback`（[`Stores::apply_proxy`] 同步）。
    cn_fallback_enabled: AtomicBool,
    /// 卡库目标语言（IR-C-08）：按设置语言，[`Stores::open`] 与切语言（[`Stores::set_cards_locale`]）
    /// 时写入；加载者**取得闸门之后**按它加载，而不是按排队之前定死的参数。见 [`encode_cards_locale`]。
    cards_locale: AtomicU8,
    /// 随包 `rules/deckModel.json`（IR2-I-08：竞技场开局码的备牌区类型，只取「组卡时并入牌库」的份数）。
    /// 第一次解竞技场开局码时装一次，之后只读；不是锁，不进锁序表。
    arena_deck_model: std::sync::OnceLock<hm_core::rules::deck_model::DeckModelTables>,
}

/// 卡库语言 → [`Stores::cards_locale`] 的编码（0 = 未设，按调用方参数）。
/// [`CardsDb::locale_of`] 只产出这两种。
fn encode_cards_locale(locale: &str) -> u8 {
    match locale {
        "zhCN" => 1,
        "enUS" => 2,
        _ => 0,
    }
}

fn decode_cards_locale(code: u8) -> Option<&'static str> {
    match code {
        1 => Some("zhCN"),
        2 => Some("enUS"),
        _ => None,
    }
}

/// 卡库落后于游戏时自动刷新的最短间隔（B2-09：补丁当天 HearthstoneJSON 常滞后数小时，
/// 同一个游戏 build 每 30 min 最多探一次）。
pub const CARDS_CATCHUP_INTERVAL_MS: i64 = 30 * 60 * 1000;

/// 为同一个游戏 build 等数据源超过这么久（从第一次为它追版本算起）改用
/// [`CARDS_CATCHUP_SLOW_INTERVAL_MS`]（IR-C-09-r1）。
///
/// 2026-09-24 线上核对 HearthstoneJSON：近 45 个 build（平均 11.5 天一个）的首次上传时刻 31 个在
/// 16:26–18:55 UTC、43 个在 16:26–23:26 UTC（周二 24 个、周四 10 个，与暴雪惯常的上线窗口吻合），
/// 另两个在 13:53 与 07:00 UTC——会发布的 build 一般当天就到；目录索引本身带
/// `stale-while-revalidate=1800`，30 min 一探已是探测精度的下限。
/// 等过 12 h 还没有，多半是数据源不单独发布的 build（客户端 build 未必与数据源同步：金标里
/// 2026-09-10 的真实 zhCN 日志是 build 250339，同期数据源已发布 251332 / 251951），之后按慢节奏
/// 探，直到数据源出了更新的 build；用户随时可以点「立即刷新」。
pub const CARDS_CATCHUP_PATIENCE_MS: i64 = 12 * 60 * 60 * 1000;

/// 等数据源超过 [`CARDS_CATCHUP_PATIENCE_MS`] 之后的追版本间隔。
pub const CARDS_CATCHUP_SLOW_INTERVAL_MS: i64 = 3 * 60 * 60 * 1000;

/// 追版本节流间隔：为同一个游戏 build 已等了多久（`since` = 第一次追、`last_at` = 最近一次）。
#[must_use]
pub fn cards_catchup_interval(since: i64, last_at: i64) -> i64 {
    if last_at - since >= CARDS_CATCHUP_PATIENCE_MS {
        CARDS_CATCHUP_SLOW_INTERVAL_MS
    } else {
        CARDS_CATCHUP_INTERVAL_MS
    }
}

/// 读锁（带秩记账，见模块头锁序表）；毒化时继续用既有数据（与 `AppContext::with` 同口径）。
fn read_or_recover<T>(lock: &OrderedRwLock<T>) -> Ranked<RwLockReadGuard<'_, T>> {
    lock.read()
}

fn write_or_recover<T>(lock: &OrderedRwLock<T>) -> Ranked<RwLockWriteGuard<'_, T>> {
    lock.write()
}

fn lock_or_recover<T>(lock: &OrderedMutex<T>) -> Ranked<MutexGuard<'_, T>> {
    lock.lock()
}

/// 用户可编辑 / 可被截断的文本文件：字节读 + 退避重试 + 有损解码（B4-13）。
///
/// 旧实现 `read_to_string`：记事本改完另存 ANSI（GBK）即整份读不出，用户覆盖静默失效、
/// 回落内置——TS 是有损解码。非 UTF-8 记一条 warn（进诊断包）。
fn read_text_lossy(path: &Path) -> Option<String> {
    read_text_lossy_flagged(path).map(|(text, _)| text)
}

/// 同 [`read_text_lossy`]，另返回是否有损（用户可编辑的配置文件据此挂存档问题，IR-C-06）。
fn read_text_lossy_flagged(path: &Path) -> Option<(String, bool)> {
    match hm_data::fs::read_text_file_with_retry(path) {
        Ok(read) => {
            if read.lossy {
                tracing::warn!(
                    "[stores] {} 不是 UTF-8 编码（记事本另存 ANSI？），已按有损解码读取",
                    path.display()
                );
            }
            Some((read.text, read.lossy))
        }
        Err(_) => None,
    }
}

/// 用户目录优先、随包快照兜底地读一个 JSON（TS `userThenBundledJson`）。
///
/// 另返回用户目录那一份是否有损读入（IR-C-06；随包快照不算用户问题）。
fn user_then_bundled(paths: &StorePaths, file_name: &str) -> (Vec<(String, Value)>, bool) {
    let mut user_lossy = false;
    let rows: Vec<(String, Value)> = [
        (paths.user_data.join(file_name), true),
        (paths.bundled_data.join(file_name), false),
    ]
    .into_iter()
    .filter_map(|(p, is_user)| {
        let (text, lossy) = read_text_lossy_flagged(&p)?;
        if is_user && lossy {
            user_lossy = true;
        }
        let json = serde_json::from_str::<Value>(&text).ok()?;
        Some((p.to_string_lossy().to_string(), json))
    })
    .collect();
    (rows, user_lossy)
}

/// 衍生关系文件名。
const RELATED_FILE: &str = "related-cards.json";

/// 用户侧衍生关系缓存：`<userData>/cards/related-cards.json`（TS `relatedCardsJsonPaths(..)[0]`，
/// 也是 `refresh-related` 的落盘处，R2）。
pub(crate) fn user_related_file(paths: &StorePaths) -> PathBuf {
    paths.cards_cache.join(RELATED_FILE)
}

/// 衍生关系候选（TS `relatedCardsJsonPaths`：用户缓存、随包快照），外加旧 Rust 版误写的
/// `<userData>/related-cards.json`（读兼容；按 mtime 择优后自然被新缓存淘汰）。
fn related_candidates(paths: &StorePaths) -> Vec<(Value, i64)> {
    [
        user_related_file(paths),
        paths.user_data.join(RELATED_FILE),
        paths.bundled_data.join(RELATED_FILE),
    ]
    .into_iter()
    .filter_map(|p| {
        let mtime = std::fs::metadata(&p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or(0);
        let text = read_text_lossy(&p)?;
        let json = serde_json::from_str::<Value>(&text).ok()?;
        Some((json, mtime))
    })
    .collect()
}

/// 数据源基址（WP-4F / F1-08）：与云统计端点共用覆盖文件 `cloud-endpoints.json`，
/// 缺失 / 损坏 / 非法项回落缺省（R2）。
fn load_data_sources(paths: &StorePaths) -> DataSourcesLoadResult {
    let file = paths
        .user_data
        .join(hm_data::cloud::endpoints::CLOUD_ENDPOINTS_FILE);
    let raw = read_text_lossy(&file).and_then(|t| serde_json::from_str::<Value>(&t).ok());
    hm_data::net::sources::load_data_source_bases(raw.as_ref())
}

/// 生产客户端外面套记账装饰器（WP-4F / F1-08）：离线快照模式下收紧超时、取消重试，结果记回 `health`。
fn tracked(client: Arc<dyn HttpClient>, health: &Arc<NetHealthTracker>) -> Arc<dyn HttpClient> {
    Arc::new(HealthTrackingHttpClient::new(client, Arc::clone(health)))
}

/// 建一个带衍生关系与 Firestone 包的空卡库（工作库与只读快照共用这段初始化）。
fn new_cards_db(paths: &StorePaths) -> CardsDb {
    let mut cards = CardsDb::new(
        paths.cards_cache.clone(),
        CardsDbOptions {
            bundled_dir: Some(paths.bundled_data.clone()),
            // WP-4F / F1-08：卡表 / build 目录走覆盖文件里的镜像
            sources: load_data_sources(paths).bases,
            ..CardsDbOptions::default()
        },
    );
    // 全部合法候选按 mtime 择优（CR-57，TS `loadRelated`）：旧用户缓存不会永久遮蔽新版内置快照
    if let Some(data) =
        hm_data::cards::db::pick_newest_related(&related_candidates(paths), Clock::System.now_ms())
    {
        cards.set_related(data);
    }
    cards.load_firestone_pack(Some(&firestone_pack(paths)));
    cards
}

fn firestone_pack_candidates(paths: &StorePaths) -> Vec<Value> {
    [
        paths.cards_cache.join("firestone-pack.json"),
        paths.bundled_data.join("firestone-pack.json"),
    ]
    .into_iter()
    .filter_map(|path| {
        let text = read_text_lossy(&path)?;
        serde_json::from_str(&text).ok()
    })
    .collect()
}

/// 用户目录优先的 Firestone 包（卡库与云端点两处共用）。
fn firestone_pack(paths: &StorePaths) -> hm_data::cards::firestone::FirestonePack {
    hm_data::cards::firestone::pick_best_firestone_pack(&firestone_pack_candidates(paths))
}

/// 文件集签名（TS 的「路径 + mtime + size」）。
fn sources_signature(paths: &StorePaths, file_name: &str) -> String {
    let mut out = String::new();
    for p in [
        paths.user_data.join(file_name),
        paths.bundled_data.join(file_name),
    ] {
        let meta = std::fs::metadata(&p).ok();
        let size = meta.as_ref().map_or(0, std::fs::Metadata::len);
        let mtime = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis());
        out.push_str(&format!("{}|{size}|{mtime};", p.to_string_lossy()));
    }
    out
}

/// 本机 Firestone 包刷新结论。诊断文本包含版本或已检查路径，可直接写启动日志。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirestoneRefreshOutcome {
    Updated {
        version: String,
        related_sources: usize,
        groups: usize,
    },
    Skipped(String),
    Failed(String),
}

impl FirestoneRefreshOutcome {
    #[must_use]
    pub fn updated(&self) -> bool {
        matches!(self, Self::Updated { .. })
    }
}

/// 竞技场内存卡组的存储口子（WP-2C W1 / P1-4，切法 B5）：`arena_mem_deck` 经这个 trait 拿，不再引用 stores。
/// 逐个转调同名方法，锁序不变（`arena_mem_deck` → `arena` / `arena_frame_stats`）。
impl crate::arena_mem_deck::ArenaDeckStore for Stores {
    fn with_arena<R, F: FnOnce(&mut ArenaStore) -> R>(&self, f: F) -> R {
        Stores::with_arena(self, f)
    }

    fn bump_arena_revision(&self) -> i64 {
        Stores::bump_arena_revision(self)
    }

    fn apply_memory_arena_deck(&self, card_ids: &[String], run_id: Option<&str>) -> bool {
        Stores::apply_memory_arena_deck(self, card_ids, run_id)
    }

    fn with_arena_mem_deck<F: FnOnce(&mut crate::arena_mem_deck::ArenaMemoryDeckApply) -> bool>(
        &self,
        f: F,
    ) -> bool {
        Stores::with_arena_mem_deck(self, f)
    }
}

/// 卡图回源池的宿主口子（WP-2C W1 / P1-4，切法 B5）：card_art 经 [`crate::card_art::ArtSink`] 拿，不再引用
/// stores / context。取锁与搬迁前逐处相同：回源在锁外，只有落盘 / 记错 / 读回源参数各取一次 `art` 锁。
impl crate::card_art::ArtSink for Stores {
    fn art_fetch(&self) -> &crate::card_art::ArtFetchPool {
        Stores::art_fetch(self)
    }

    fn card_art_root(&self) -> &Path {
        Stores::card_art_root(self)
    }

    fn http(&self) -> Arc<dyn HttpClient> {
        Stores::http(self)
    }

    fn art_fetch_config(&self) -> (std::time::Duration, DataSourceBases) {
        self.with_art(|cache| (cache.fetch_timeout(), cache.bases().clone()))
    }

    fn store_fetched_art(&self, file: &Path, bytes: &[u8]) {
        self.with_art(|cache| cache.store_fetched(file, bytes));
    }

    fn note_art_fetch_error(&self, err: String) {
        self.with_art(|cache| cache.note_fetch_error(err));
    }

    /// 国服官网卡库兜底（WP-4F / F1-08，从 card_art.rs 搬来）：设置开启、中文整卡图、卡库里查得到 dbfId 与
    /// 中文卡名时才试。检索用卡库只读快照里的中文卡名（国服接口只有中文），按 dbfId 精确匹配；失败如实记进
    /// [`Stores::cn_fallback`]（状态页「网络」行），这里只返回有没有拿到图。
    fn cn_fallback_art(
        &self,
        http: &dyn HttpClient,
        art: &hm_data::art::url::NormalizedCardArt,
    ) -> Option<Vec<u8>> {
        // 品质键不走国服兜底（IR2-A-15）：国服接口缺金卡图时回的是普图，同样不能落进品质键
        if !self.cn_fallback_enabled()
            || !hm_data::cards::cn_official::cn_fallback_applies(art)
            || art.premium != hm_data::art::url::CardArtPremium::Plain
        {
            return None;
        }
        let db = self.cards_snapshot();
        // 卡库不是中文时按卡名检索必然落空，不白打一次
        if db.locale != "zhCN" {
            return None;
        }
        let (dbf_id, name) = db.get(&art.card_id).map(|c| (c.dbf_id, c.name.clone()))?;
        let search_url = self.data_sources().cn_cards_search_url();
        let now = hm_data::clock::system_now_ms();
        match self
            .cn_fallback()
            .card_art(http, &search_url, art, dbf_id, &name, now)
        {
            Ok(bytes) => bytes,
            Err(err) => {
                tracing::debug!("[card-art] 国服官网卡库兜底失败（{}）：{err}", art.card_id);
                None
            }
        }
    }

    fn art_wait_budget(&self, base: std::time::Duration) -> std::time::Duration {
        Stores::art_wait_budget(self, base)
    }
}

impl Stores {
    /// 按 `bootStores.ts` 的顺序打开全部存储。构造过程永不失败：坏档走 `.corrupt-*`
    /// 备份并记进 [`Stores::store_issues`]。
    #[must_use]
    pub fn open(paths: StorePaths, settings: &SettingsSnapshot) -> Arc<Self> {
        let clock = Clock::System;
        // WP-4F / F1-08：出站请求一律记账（离线快照模式判定）
        let net_health = Arc::new(NetHealthTracker::default());
        let http: Arc<dyn HttpClient> = tracked(build_http_client(settings), &net_health);
        let data_sources = load_data_sources(&paths);
        if !data_sources.overridden.is_empty() || !data_sources.rejected.is_empty() {
            tracing::warn!(
                "[net] 数据源镜像覆盖：生效 {:?}，拒收 {:?}",
                data_sources.overridden,
                data_sources.rejected
            );
        }

        // 1. 卡库（构造即读一次 card-sets 缓存；卡名本体在 load_cards_on_ready 里补）
        let cards = Arc::new(RwLock::new(new_cards_db(&paths)));
        // 只读快照先挂一份空的：真正的那一份由 `crate::app::install_engine` 在冷启动时
        // 用 [`Stores::load_cards_offline`] 装上（缓存 → 随包快照，绝不出网）。
        let cards_ro = OrderedRwLock::new(LockRank::CardsRo, Arc::new(new_cards_db(&paths)));

        // 2. 战绩 + spill
        let matches = MatchStore::open(
            &paths.matches,
            MatchStoreOptions {
                pending_file: Some(paths.pending_matches.clone()),
                clock,
                tz: LocalTz::System,
                // 牌表指纹（CR-24）：同一牌表的不同卡组码并桶（deckStats）
                fingerprint: Some(Arc::new(hm_data::matches::CoreDeckFingerprint)),
            },
        );
        let spill = PendingMatchSpill::new(&paths.pending_matches, clock);
        let mut issue_board = IssueBoard {
            matches: matches.issues(),
            restore: None,
            config: IndexMap::new(),
        };
        let matches_issue_rev = matches.issues_revision();

        // 3. 卡组库
        let deck_lib = DeckLibrary::open(&paths.decks, clock);

        // 4. 竞技场（稀有度查询接卡库）
        let arena = ArenaStore::open(
            &paths.arena,
            ArenaStoreOptions {
                persist_debounce_ms: hm_data::arena::store::DEFAULT_PERSIST_DEBOUNCE_MS,
                clock,
                rarity_of: Some(Arc::new(CardsRarity(Arc::clone(&cards)))),
            },
        );

        // 5. 品质档案
        let quality = QualityStore::open(Some(&paths.quality), clock);

        // 6. 卡图缓存
        let art = CardArtCache::new(&paths.user_data).with_bases(data_sources.bases.clone());

        // 7. 本地 meta（内置样本按 metaDemoMode 决定上不上屏）
        let mut meta = MetaStatsDb::new();
        let (meta_rows, meta_lossy) = user_then_bundled(&paths, "meta-stats.json");
        issue_board.note_config_read("meta-stats.json", meta_lossy);
        let meta_sources: Vec<MetaStatsSource> = meta_rows
            .into_iter()
            .map(|(label, json)| MetaStatsSource { label, json })
            .collect();
        meta.load_from_sources(
            &meta_sources,
            &sources_signature(&paths, "meta-stats.json"),
            Some(settings.meta_demo_mode),
        );

        // 8. 对手原型库（WP-4A：来源标注 + 应用内刷新生成的旧文件不遮住更新的内置库）
        let archetypes = archetype_ops::load_archetype_db(&paths);
        // IR-C-06：用户目录的 archetypes.json 有损读（非 UTF-8）挂一条 store issue；
        // 装配走 4A 的来源排序，这里只探用户文件的编码
        let archetypes_lossy = read_text_lossy_flagged(&paths.user_data.join("archetypes.json"))
            .is_some_and(|(_, lossy)| lossy);
        issue_board.note_config_read("archetypes.json", archetypes_lossy);

        // 9. 云统计：内置端点 + Firestone 解包 + 用户覆盖文件，逐字段校验
        let (applied, base) = hm_data::cloud::endpoints::cloud_endpoints_from_firestone_pack(Some(
            &firestone_pack(&paths),
        ));
        if !applied.is_empty() {
            tracing::warn!("[cloud] Firestone 解包端点生效 {} 条", applied.len());
        }
        let merged = hm_data::cloud::endpoints::merge_cloud_endpoints(
            &hm_data::cloud::endpoints::default_cloud_endpoints(),
            &applied,
            base.as_deref(),
        );
        let override_file = paths
            .user_data
            .join(hm_data::cloud::endpoints::CLOUD_ENDPOINTS_FILE);
        let override_text = read_text_lossy_flagged(&override_file);
        issue_board.note_config_read(
            hm_data::cloud::endpoints::CLOUD_ENDPOINTS_FILE,
            override_text.as_ref().is_some_and(|(_, lossy)| *lossy),
        );
        let override_json = override_text.and_then(|(t, _)| serde_json::from_str::<Value>(&t).ok());
        let load =
            hm_data::cloud::endpoints::load_cloud_endpoints_config(override_json.as_ref(), &merged);
        if !load.overridden.is_empty() || !load.rejected.is_empty() {
            tracing::warn!(
                "[cloud] 端点覆盖：生效 {:?}，拒收 {:?}",
                load.overridden,
                load.rejected
            );
        }
        let mut cloud = CloudStatsService::new(
            paths.cloud_cache.clone(),
            CloudStatsOptions {
                enabled: settings.cloud_stats_enabled,
                endpoints: load.config,
                ..CloudStatsOptions::default()
            },
        );
        cloud.configure_slice(&settings.cloud_slice());

        Arc::new(Self {
            paths,
            cards,
            cards_ro,
            matches: OrderedMutex::new(LockRank::Matches, matches),
            spill: OrderedMutex::new(LockRank::Spill, spill),
            queue: OrderedMutex::new(LockRank::Queue, PendingQueue::default()),
            sidecar_enrich: OrderedMutex::new(LockRank::SidecarEnrich, Vec::new()),
            arena_mem_deck: OrderedMutex::new(
                LockRank::ArenaMemDeck,
                crate::arena_mem_deck::ArenaMemoryDeckApply::default(),
            ),
            arena_io: OrderedMutex::new(LockRank::ArenaIo, ()),
            arena: OrderedMutex::new(LockRank::Arena, arena),
            deck_lib: OrderedMutex::new(LockRank::DeckLib, deck_lib),
            quality_io: OrderedMutex::new(LockRank::QualityIo, ()),
            quality: OrderedMutex::new(LockRank::Quality, quality),
            meta: OrderedRwLock::new(LockRank::Meta, meta),
            archetypes: OrderedRwLock::new(LockRank::Archetypes, archetypes),
            cloud_config: OrderedMutex::new(
                LockRank::CloudConfig,
                CloudConfig {
                    enabled: settings.cloud_stats_enabled,
                    slice: settings.cloud_slice(),
                    generation: 0,
                },
            ),
            cloud: OrderedMutex::new(LockRank::Cloud, cloud),
            cloud_state: OrderedRwLock::new(LockRank::CloudState, CloudState::default()),
            art_root: art.dir().to_path_buf(),
            art: OrderedMutex::new(LockRank::Art, art),
            art_fetch: crate::card_art::ArtFetchPool::default(),
            official: OrderedMutex::new(LockRank::Official, OfficialImagesCache::new()),
            http: OrderedRwLock::new(LockRank::Http, HttpSlot::new(http, settings)),
            proxy_checked_at: AtomicI64::new(0),
            issue_board: OrderedMutex::new(LockRank::IssueBoard, issue_board),
            arena_frame_stats: OrderedMutex::new(LockRank::ArenaFrameStats, None),
            matches_issue_rev: std::sync::atomic::AtomicU64::new(matches_issue_rev),
            matches_clear_epoch: std::sync::atomic::AtomicU64::new(0),
            memo: OrderedMutex::new(LockRank::Memo, StateMemo::default()),
            revisions: Revisions::default(),
            lost_matches: LostMatches::default(),
            arena_contains_due: AtomicI64::new(0),
            cards_load_gate: OrderedMutex::new(LockRank::CardsLoadGate, ()),
            cards_loading: AtomicBool::new(false),
            cloud_refreshing: AtomicBool::new(false),
            constructed_due: AtomicI64::new(0),
            cards_dl_received: AtomicI64::new(-1),
            cards_dl_total: AtomicI64::new(-1),
            cards_dl_dirty: AtomicBool::new(false),
            flush_backoff: FlushBackoff::default(),
            game_build: AtomicI64::new(0),
            cards_catchup_build: AtomicI64::new(0),
            cards_catchup_at: AtomicI64::new(0),
            cards_catchup_since: AtomicI64::new(0),
            // 设置里没有语言（测试夹具）时不设，按调用方参数
            cards_locale: AtomicU8::new(if settings.lang.is_empty() {
                0
            } else {
                encode_cards_locale(CardsDb::locale_of(&settings.lang))
            }),
            data_sources: data_sources.bases,
            net_health,
            cn_fallback: CnCardsFallback::new(),
            cn_fallback_enabled: AtomicBool::new(settings.cn_cards_fallback),
            arena_deck_model: std::sync::OnceLock::new(),
        })
    }

    /* ─────────────────── 借用 ─────────────────── */

    #[must_use]
    pub fn paths(&self) -> &StorePaths {
        &self.paths
    }

    /// 卡库（引擎的 Tracker 共用这一份）。
    #[must_use]
    pub fn cards(&self) -> &Arc<RwLock<CardsDb>> {
        &self.cards
    }

    /// 工作卡库的读锁（带秩记账：`cards` 在锁序表第 9 位）。
    fn cards_read(&self) -> Ranked<RwLockReadGuard<'_, CardsDb>> {
        read_ranked(&self.cards, LockRank::Cards)
    }

    /// 工作卡库的写锁（同上）。
    fn cards_write(&self) -> Ranked<RwLockWriteGuard<'_, CardsDb>> {
        write_ranked(&self.cards, LockRank::Cards)
    }

    /// 只读借卡库。
    pub fn with_cards<R>(&self, f: impl FnOnce(&CardsDb) -> R) -> R {
        f(&self.cards_read())
    }

    /// 可写借卡库（只有下载 / 刷新才需要）。
    ///
    /// **改完卡库要调 [`Stores::refresh_cards_snapshot`]**，否则 `Tracker` 手上那份
    /// 只读快照还是旧的。走 [`push_cards_snapshot`] 可以一步把新快照推给引擎。
    pub fn with_cards_mut<R>(&self, f: impl FnOnce(&mut CardsDb) -> R) -> R {
        f(&mut self.cards_write())
    }

    /// （重新）加载卡库（本地缓存 → 随包快照 → 网络）。返回卡表有没有换（IR-C-09：`false` 时
    /// 调用方不必换只读快照、不必重推引擎，见 [`hm_data::cards::db::load_cards_phased`]）。
    ///
    /// AR-02：分段执行（[`hm_data::cards::db::load_cards_phased`]），出网与读盘都不持写锁——
    /// 下载期间广播、`get-state`、组卡器搜索照常读，且能读到 `downloading`。
    pub fn load_cards(&self, http: &dyn HttpClient, locale: &str, force_download: bool) -> bool {
        let _gate = lock_or_recover(&self.cards_load_gate);
        let locale = self.target_cards_locale(locale);
        // 进度回调写原子量（C2-06）：`cards_db_vm` 在 downloading 期间透出，flush 循环定时广播
        let replaced = hm_data::cards::db::load_cards_phased(
            &RankedCards(self.cards.as_ref()),
            http,
            locale,
            force_download,
            |received, total| self.note_cards_progress(Some((received, total))),
        );
        self.note_cards_progress(None);
        replaced
    }

    /// 设置语言变了（切语言）：记下卡库目标语言（IR-C-08）。**在发起重载之前调**——
    /// 已在闸门外排队的旧请求（追版本刷新 / 刷新卡库）轮到时也按这个语言加载。
    pub fn set_cards_locale(&self, locale: &str) {
        self.cards_locale
            .store(encode_cards_locale(locale), Ordering::Release);
    }

    /// 取得闸门之后的实际加载语言（IR-C-08）：设置语言优先，未设时按调用方参数。
    ///
    /// `cards_load_gate` 是 std `Mutex`，不保证先来先得，各加载者的语言又在排队**之前**就定了：
    /// 补丁日追版本的后台刷新（按中文排队）与用户切到英文的重载同时等闸门时，后执行的可能是
    /// 中文，工作库与只读快照一起停在错误语言，直到下次切语言或重启。
    fn target_cards_locale<'a>(&self, requested: &'a str) -> &'a str {
        match decode_cards_locale(self.cards_locale.load(Ordering::Acquire)) {
            Some(target) if target != requested => {
                tracing::debug!("[cards] 加载按设置语言 {target}（调用方排队时是 {requested}）");
                target
            }
            _ => requested,
        }
    }

    /// 记一笔卡库下载进度；`None` = 下载结束（撤掉进度，C2-06）。
    fn note_cards_progress(&self, progress: Option<(u64, Option<u64>)>) {
        let (received, total) = progress.map_or((-1, -1), |(r, t)| {
            (
                i64::try_from(r).unwrap_or(i64::MAX),
                t.and_then(|t| i64::try_from(t).ok()).unwrap_or(-1),
            )
        });
        let old = self.cards_dl_received.swap(received, Ordering::Relaxed);
        self.cards_dl_total.store(total, Ordering::Relaxed);
        if old != received {
            self.cards_dl_dirty.store(true, Ordering::Release);
        }
    }

    /// 卡库下载进度变过、该广播一帧了（取走标记，C2-06）。
    pub fn take_cards_progress_dirty(&self) -> bool {
        self.cards_dl_dirty.swap(false, Ordering::AcqRel)
    }

    /// 只读本地缓存（不出网）；读盘与建索引在写锁外。
    pub fn load_cards_cache_only(&self, locale: &str) -> bool {
        let _gate = lock_or_recover(&self.cards_load_gate);
        let locale = self.target_cards_locale(locale);
        hm_data::cards::db::load_cards_cache_only_phased(&RankedCards(self.cards.as_ref()), locale)
    }

    /// 从官网派生标准系列（出网不持写锁，AR-02）。
    pub fn refresh_standard_sets(&self, http: &dyn HttpClient, force: bool) -> bool {
        let _gate = lock_or_recover(&self.cards_load_gate);
        hm_data::cards::db::refresh_standard_sets_phased(
            &RankedCards(self.cards.as_ref()),
            http,
            force,
        )
    }

    /// 重抓官网衍生卡关系（出网 / 落盘不持写锁，AR-02）。
    pub fn refresh_related(&self, http: &dyn HttpClient, save_to: &Path) -> bool {
        let _gate = lock_or_recover(&self.cards_load_gate);
        hm_data::cards::db::refresh_related_phased(&RankedCards(self.cards.as_ref()), http, save_to)
    }

    /// 不可变卡库快照。
    ///
    /// # 为什么要单独一份
    ///
    /// [`Stores::cards`] 是 `Arc<RwLock<CardsDb>>`（下载 / 刷新要 `&mut`），而
    /// `hm_core::CardsDb` 的 `get` 系列返回 `&CardData`——借用活不过读守卫，
    /// 所以 `Tracker`（以及按 dbfId 反查卡牌的那几条命令）只能吃 `Arc<CardsDb>`。
    /// 这一份**整份换新、永不就地改**：`Arc` 身份变了即所有派生缓存作废，
    /// 正是 `BgOps` 判 `bg_minions_by_tier` 命中的那个判据。
    #[must_use]
    pub fn cards_snapshot(&self) -> Arc<CardsDb> {
        Arc::clone(&read_or_recover(&self.cards_ro))
    }

    /// 冷启动装卡库：**工作库**离线载入（用户缓存 → v5 缓存 → 随包快照，绝不出网），
    /// 随后整份换一份只读快照。返回新快照。
    ///
    /// 后台下载归 [`load_cards_on_ready`]；它拉完后走 [`push_cards_snapshot`]。
    pub fn load_cards_offline(&self, locale: &str) -> Arc<CardsDb> {
        let _ = self.load_cards(&hm_data::net::http_client::OfflineHttpClient, locale, false);
        self.refresh_cards_snapshot(locale)
    }

    /// 从工作库派生只读快照并挂上（工作库改过之后调）。
    ///
    /// B4-14（= C1-14）：卡表与索引按 `Arc` 与工作库共享（[`CardsDb::snapshot_copy`]），
    /// 不再从磁盘缓存重建——旧口径常驻两份卡库（每份约 80 MB），且下载成功而缓存落盘失败时
    /// Tracker 用旧库、界面用新库。
    ///
    /// A2-14：派生 + 发布在 `cards_load_gate` 内，与加载者（下载 / 切语言）串行；快照恒等于
    /// 工作库当下的样子（含语言）。`locale` 只用来记一笔调用方期望与实际不符的情况——
    /// 旧口径按调用方给的语言读盘，快速连切语言时先开始的可能最后发布，引擎卡名停在另一种语言。
    pub fn refresh_cards_snapshot(&self, locale: &str) -> Arc<CardsDb> {
        let _gate = lock_or_recover(&self.cards_load_gate);
        let db = self.with_cards(CardsDb::snapshot_copy);
        if db.locale != locale {
            tracing::debug!(
                "[cards] 只读快照跟随工作库语言 {}（调用方期望 {locale}）",
                db.locale
            );
        }
        self.publish_cards_snapshot(Arc::new(db))
    }

    /// 直接挂一份现成的只读快照（测试夹具与 [`Stores::refresh_cards_snapshot`] 共用）。
    pub fn publish_cards_snapshot(&self, db: Arc<CardsDb>) -> Arc<CardsDb> {
        *write_or_recover(&self.cards_ro) = Arc::clone(&db);
        db
    }

    /// 从当前 Windows 用户的 Overwolf 扩展目录刷新 Firestone 包。
    ///
    /// 发现与 JS 解包先在临时值上完成；结构校验、劣化闸门、原子写全部通过后，才同时
    /// 替换工作卡库和只读快照。云端点与 Electron 一致：写进包，下一次启动重建云服务。
    pub fn refresh_firestone_pack_from_install(&self) -> FirestoneRefreshOutcome {
        match hm_data::cards::firestone::find_local_firestone() {
            Ok(install) => self.apply_firestone_install(&install),
            Err(error) => FirestoneRefreshOutcome::Skipped(error.to_string()),
        }
    }

    /// 平台无关的候选根入口，供合成安装目录测试。
    pub fn refresh_firestone_pack_from_roots(&self, roots: &[PathBuf]) -> FirestoneRefreshOutcome {
        match hm_data::cards::firestone::discover_firestone_in_roots(roots) {
            Ok(install) => self.apply_firestone_install(&install),
            Err(error) => FirestoneRefreshOutcome::Skipped(error.to_string()),
        }
    }

    fn apply_firestone_install(
        &self,
        install: &hm_data::cards::firestone::FirestoneInstall,
    ) -> FirestoneRefreshOutcome {
        use hm_data::cards::firestone::{
            compare_firestone_version, extract_firestone_pack_from_install, is_valid_firestone_pack,
        };
        use hm_data::fs::{write_json_atomic, AtomicWriteOptions};

        let current = firestone_pack(&self.paths);
        if !compare_firestone_version(&install.version, &current.version).is_gt() {
            return FirestoneRefreshOutcome::Skipped(format!(
                "local Firestone {} is not newer than active pack {}",
                install.version, current.version
            ));
        }
        let extracted = match extract_firestone_pack_from_install(install) {
            Ok(pack) => pack,
            Err(error) => return FirestoneRefreshOutcome::Failed(error.to_string()),
        };
        let value = match serde_json::to_value(&extracted) {
            Ok(value) => value,
            Err(error) => {
                return FirestoneRefreshOutcome::Failed(format!(
                    "Firestone pack serialization failed: {error}"
                ))
            }
        };
        if !is_valid_firestone_pack(&value) {
            return FirestoneRefreshOutcome::Failed(format!(
                "Firestone pack {} failed structural validation",
                extracted.version
            ));
        }
        let next_count = hm_data::cards::db::firestone_pack_entry_count(Some(&extracted));
        let current_count = hm_data::cards::db::firestone_pack_entry_count(Some(&current));
        if let Some(reason) = hm_data::cards::db::snapshot_regression(
            "firestone pack",
            next_count,
            current_count,
            hm_data::cards::db::SNAPSHOT_MIN_RATIO,
        ) {
            return FirestoneRefreshOutcome::Failed(format!(
                "{reason} (local version {})",
                install.version
            ));
        }

        let destination = self.paths.cards_cache.join("firestone-pack.json");
        if let Err(error) = write_json_atomic(
            &destination,
            &extracted,
            None,
            AtomicWriteOptions::durable(),
        ) {
            return FirestoneRefreshOutcome::Failed(format!(
                "persist {} failed: {error}",
                destination.display()
            ));
        }

        self.with_cards_mut(|db| db.load_firestone_pack(Some(&extracted)));
        let locale = self.with_cards(|db| db.locale.clone());
        self.refresh_cards_snapshot(&locale);
        FirestoneRefreshOutcome::Updated {
            version: extracted.version,
            related_sources: extracted.related.len(),
            groups: extracted.groups.len(),
        }
    }

    /// 借战绩库。issues 变了就顺手发布快照（仍在 `matches` 锁内，发布彼此串行；
    /// `issue_board` 秩更大，正序）。
    pub fn with_matches<R>(&self, f: impl FnOnce(&mut MatchStore) -> R) -> R {
        let mut guard = lock_or_recover(&self.matches);
        let out = f(&mut guard);
        let rev = guard.issues_revision();
        if self.matches_issue_rev.swap(rev, Ordering::AcqRel) != rev {
            lock_or_recover(&self.issue_board).matches = guard.issues();
        }
        out
    }

    pub fn with_arena<R>(&self, f: impl FnOnce(&mut ArenaStore) -> R) -> R {
        f(&mut lock_or_recover(&self.arena))
    }

    /// 只读访问卡组库（N3）：拿的是 `&DeckLibrary`，写库只能走 [`Self::with_deck_lib_mut`]——
    /// 此前这里给的是 `&mut`，经它写库不会抬卡组库版本号，查表面就一直读旧的 `libDeckId`。
    pub fn with_deck_lib<R>(&self, f: impl FnOnce(&DeckLibrary) -> R) -> R {
        f(&lock_or_recover(&self.deck_lib))
    }

    /// 改卡组库（存 / 改 / 删，r14）：改完（锁已放开）抬卡组库版本号，下一帧的查表面据此重取
    /// [`StoreLookups::deck_lib`]（`DeckVM.libDeckId` 跟着库变）。只读访问照旧走 [`Self::with_deck_lib`]——每帧的
    /// 存档问题也在那里读，抬版本号会让查表面每帧重建。先改后抬：读者看到新版本号时库一定已是新内容。
    pub fn with_deck_lib_mut<R>(&self, f: impl FnOnce(&mut DeckLibrary) -> R) -> R {
        let out = f(&mut lock_or_recover(&self.deck_lib));
        self.revisions.deck_lib.fetch_add(1, Ordering::Relaxed);
        out
    }

    pub fn with_quality<R>(&self, f: impl FnOnce(&mut QualityStore) -> R) -> R {
        f(&mut lock_or_recover(&self.quality))
    }

    pub fn with_meta<R>(&self, f: impl FnOnce(&MetaStatsDb) -> R) -> R {
        f(&read_or_recover(&self.meta))
    }

    pub fn with_archetypes<R>(&self, f: impl FnOnce(&ArchetypeDb) -> R) -> R {
        f(&read_or_recover(&self.archetypes))
    }

    pub fn with_cloud_state<R>(&self, f: impl FnOnce(&CloudState) -> R) -> R {
        f(&read_or_recover(&self.cloud_state))
    }

    /// 最近一次拿到的竞技场发现池（CR-56）。
    #[must_use]
    pub fn arena_discover_ids(&self) -> Option<Vec<String>> {
        read_or_recover(&self.cloud_state)
            .arena_discover_ids
            .clone()
    }

    /// 单测用：直接摆一份云状态（生产路径一律经 [`refresh_cloud_stats_blocking`]）。
    #[cfg(test)]
    pub fn with_cloud_state_mut_for_test<R>(&self, f: impl FnOnce(&mut CloudState) -> R) -> R {
        let out = f(&mut write_or_recover(&self.cloud_state));
        // 生产路径改云数据都伴随云数据代际（一轮提交 / 重配）：测试摆的状态同样作废按代际记忆化的
        // 派生物（竞技场逐轮评分缓存、三选一记忆化，IR2-H-01 / H-04）
        self.revisions.bump_cloud_generation();
        out
    }

    /// 取一份云服务工作副本（短持 `cloud_config` 与 `cloud`，都不跨 IO）。
    #[must_use]
    pub fn cloud_working_copy(&self) -> CloudRound {
        let cfg = lock_or_recover(&self.cloud_config).clone();
        let mut service = lock_or_recover(&self.cloud).clone();
        service.enabled = cfg.enabled;
        service.configure_slice(&cfg.slice);
        CloudRound {
            service,
            generation: cfg.generation,
        }
    }

    /// 在 `cloud_config` 锁内核对代际并提交一轮（`commit` 里只做内存写）。
    ///
    /// 代际对不上（期间改过云设置）返回 `None`，整轮作废。
    fn commit_cloud_round<R>(
        &self,
        round: CloudRound,
        full_round: bool,
        commit: impl FnOnce() -> R,
    ) -> Option<R> {
        let cfg = lock_or_recover(&self.cloud_config);
        if cfg.generation != round.generation {
            tracing::debug!(
                "[cloud] 设置在本轮期间变了（代际 {} → {}），结果作废",
                round.generation,
                cfg.generation
            );
            return None;
        }
        lock_or_recover(&self.cloud).absorb_round(round.service, full_round);
        let out = commit();
        drop(cfg);
        Some(out)
    }

    /// 云统计设置变了（TS `syncCloudStats` 的同步段）：换开关 / 切片、清内存态、抬代际。
    ///
    /// **不碰服务锁**（AR-01 / FN-D-02）：以前这里 `with_cloud` 改开关，云刷新在跑时要在
    /// 调用线程（主线程）上等满一整轮（单端点 15 s × 8）。
    ///
    /// 关掉云统计时恢复纯本地 meta（TS `reloadLocalMetaStats`，批 2 遗留）：已合并的云端条目清掉、
    /// 重读 `meta-stats.json` 并抬 `metaStatsRevision`。返回新代际。
    pub fn apply_cloud_settings(&self, settings: &SettingsSnapshot) -> u64 {
        let generation = {
            let mut cfg = lock_or_recover(&self.cloud_config);
            cfg.enabled = settings.cloud_stats_enabled;
            cfg.slice = settings.cloud_slice();
            cfg.generation += 1;
            write_or_recover(&self.cloud_state).reset();
            cfg.generation
        };
        // 代际必须在 reset **之后**抬：反过来的话，夹在两条语句之间的广播帧会读到新代际 +
        // 旧 `cloud_state`，把清空前的 `bg_heroes` 缓存到新键下——之后再没有代际变化把它顶掉
        // （关云统计那条路径直接 broadcast 返回）。这个次序下最坏只是某一帧提前拿到空表，下一帧自愈。
        self.revisions.bump_cloud_generation();
        if !settings.cloud_stats_enabled && read_or_recover(&self.meta).has_external() {
            write_or_recover(&self.meta).clear_external();
            self.reload_local_meta(settings.meta_demo_mode);
        }
        generation
    }

    /// 单测用：换取数客户端（生产路径经 [`Stores::apply_proxy`]）。
    #[cfg(test)]
    pub fn set_http_for_test(&self, http: Arc<dyn HttpClient>) {
        let mut slot = write_or_recover(&self.http);
        slot.client = http;
        slot.system_sig = None;
    }

    /// 单测用：换系统代理签名的探针（生产读注册表 / 环境变量）并按「跟随系统代理」重建。
    #[cfg(test)]
    pub fn set_system_proxy_probe_for_test(&self, probe: Arc<dyn Fn() -> String + Send + Sync>) {
        let mut slot = write_or_recover(&self.http);
        slot.system_sig = Some(probe());
        slot.probe = probe;
    }

    pub fn with_art<R>(&self, f: impl FnOnce(&mut CardArtCache) -> R) -> R {
        f(&mut lock_or_recover(&self.art))
    }

    /// 卡图缓存根目录（不可变，无锁）。
    #[must_use]
    pub fn card_art_root(&self) -> &Path {
        &self.art_root
    }

    /// 卡图回源池。
    #[must_use]
    pub fn art_fetch(&self) -> &crate::card_art::ArtFetchPool {
        &self.art_fetch
    }

    /// 排一次卡图回源（同键在途去重）；返回是否真的排上了。
    pub fn request_card_art(self: &Arc<Self>, art: hm_data::art::url::NormalizedCardArt) -> bool {
        self.art_fetch.request(self, art)
    }

    /// 官网卡图缓存。**闭包里不得出网**（外审 A15）：只做 `lookup` / `commit`，检索本身在锁外
    /// `OfficialFetch::run`（见 `ipc::cards::official_images`）。
    pub fn with_official<R>(&self, f: impl FnOnce(&mut OfficialImagesCache) -> R) -> R {
        f(&mut lock_or_recover(&self.official))
    }

    /// 当前取数客户端（跟随 `proxyMode` / `proxyUrl` 变化）。
    ///
    /// B4-07：「跟随系统代理」时，系统代理设置只在建客户端那一刻读一次（Windows：IE 代理设置——自动检测 /
    /// 设置脚本 / 固定代理 / 绕过表，IR2-D-02 起经 WinHTTP 逐地址解析；其它平台：代理环境变量）。这里出网前
    /// 比对签名（节流 [`PROXY_PROBE_INTERVAL_MS`]），变了就按同一设置重建——开机自启时 HearthMate 先于
    /// Clash / v2rayN 起来、或中途开关系统代理 / 改 PAC 地址 / 勾「自动检测设置」，都不必再重启。
    #[must_use]
    pub fn http(&self) -> Arc<dyn HttpClient> {
        let (client, sig, probe) = {
            let slot = read_or_recover(&self.http);
            (
                Arc::clone(&slot.client),
                slot.system_sig.clone(),
                Arc::clone(&slot.probe),
            )
        };
        let Some(sig) = sig else {
            return client;
        };
        let now = Clock::System.now_ms();
        let last = self.proxy_checked_at.load(Ordering::Relaxed);
        if last != 0 && now - last < PROXY_PROBE_INTERVAL_MS {
            return client;
        }
        self.proxy_checked_at.store(now, Ordering::Relaxed);
        let current = probe();
        if current == sig {
            return client;
        }
        let mut slot = write_or_recover(&self.http);
        if slot.system_sig.as_deref() != Some(sig.as_str()) {
            // 别的线程已经重建过
            return Arc::clone(&slot.client);
        }
        let snapshot = SettingsSnapshot {
            proxy_mode: slot.proxy_mode.clone(),
            proxy_url: slot.proxy_url.clone(),
            ..SettingsSnapshot::default()
        };
        tracing::info!(
            "[net] 系统代理变了，重建取数客户端（{}）",
            describe_system_proxy(&current)
        );
        slot.client = tracked(build_http_client(&snapshot), &self.net_health);
        slot.system_sig = Some(current);
        // 网络路径变了：离线快照模式重新判定（WP-4F）
        self.net_health.reset();
        Arc::clone(&slot.client)
    }

    /// 出网整轮失败后调：下一次 [`Stores::http`] 立即重新比对系统代理（不等节流窗）。
    pub fn recheck_system_proxy(&self) {
        self.proxy_checked_at.store(0, Ordering::Relaxed);
    }

    /// 设置里的代理变了：重建取数客户端（TS `applyProxySettings`）。
    pub fn apply_proxy(&self, settings: &SettingsSnapshot) {
        let next = tracked(build_http_client(settings), &self.net_health);
        {
            let mut slot = write_or_recover(&self.http);
            let probe = Arc::clone(&slot.probe);
            *slot = HttpSlot::new(next, settings);
            slot.probe = Arc::clone(&probe);
            if slot.system_sig.is_some() {
                slot.system_sig = Some(probe());
            }
        }
        // WP-4F / F1-08：换了代理就重新判定离线快照模式；国服兜底开关同属网络组设置
        self.net_health.reset();
        self.cn_fallback_enabled
            .store(settings.cn_cards_fallback, Ordering::Relaxed);
        let config = resolve_proxy_config(Some(&settings.proxy_mode), Some(&settings.proxy_url));
        tracing::info!(
            "[net] 代理口径：{}",
            hm_data::net::policy::proxy_config_summary(&config)
        );
    }

    /* ─────────────────── 国服网络（WP-4F / F1-08） ─────────────────── */

    /// 数据源基址（镜像覆盖后的）。
    #[must_use]
    pub fn data_sources(&self) -> &DataSourceBases {
        &self.data_sources
    }

    /// 出站请求记账（离线快照模式）。
    #[must_use]
    pub fn net_health(&self) -> &Arc<NetHealthTracker> {
        &self.net_health
    }

    /// 国服官网卡库兜底的状态。
    #[must_use]
    pub fn cn_fallback(&self) -> &CnCardsFallback {
        &self.cn_fallback
    }

    /// 设置里开了国服官网卡库兜底。
    #[must_use]
    pub fn cn_fallback_enabled(&self) -> bool {
        self.cn_fallback_enabled.load(Ordering::Relaxed)
    }

    /// 单测用：直接拨国服兜底开关（生产路径经 [`Stores::apply_proxy`]，那条会重建取数客户端）。
    #[cfg(test)]
    pub fn set_cn_fallback_enabled_for_test(&self, on: bool) {
        self.cn_fallback_enabled.store(on, Ordering::Relaxed);
    }

    /// 卡图协议请求等一次回源的预算：离线快照模式下收紧到快超时。
    #[must_use]
    pub fn art_wait_budget(&self, base: std::time::Duration) -> std::time::Duration {
        self.net_health.wait_budget(base)
    }

    /// `hs.netHealth`：离线快照模式，或国服兜底已开启但最近一次失败时下发；一切正常时 `None`。
    #[must_use]
    pub fn net_health_vm(&self) -> Option<hm_core::types::NetHealthVM> {
        let status = self.net_health.status();
        let cn_fallback_error = if self.cn_fallback_enabled() {
            self.cn_fallback.last_error()
        } else {
            None
        };
        if !status.slow && cn_fallback_error.is_none() {
            return None;
        }
        Some(hm_core::types::NetHealthVM {
            slow: status.slow,
            slow_since: status.slow_since,
            cn_fallback_error,
        })
    }

    /// 离线快照模式翻转过 / 国服兜底可用性翻转过、该广播一帧了（取走标记）。
    pub fn take_net_health_dirty(&self) -> bool {
        let net = self.net_health.take_changed();
        let cn = self.cn_fallback.take_changed();
        net || cn
    }

    /* ─────────────────── 版本号 ─────────────────── */

    #[must_use]
    pub fn matches_revision(&self) -> i64 {
        self.revisions.matches.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn arena_revision(&self) -> i64 {
        self.revisions.arena.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn meta_revision(&self) -> i64 {
        self.revisions.meta.load(Ordering::Relaxed)
    }

    /// 战绩变了（口径保守：竞技场局也可能变了，竞技场轮次视图随之作废）。
    pub fn bump_matches_revision(&self) -> i64 {
        self.revisions.arena_matches.fetch_add(1, Ordering::Relaxed);
        self.revisions.matches.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// 战绩变了、但确知只动了**非竞技场局**（天梯 / 战棋落库、侧车补录 MMR / 段位）：
    /// 竞技场轮次视图不作废（IR2-H-01）。
    pub fn bump_matches_revision_non_arena(&self) -> i64 {
        self.revisions.matches.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// 「竞技场局战绩」版本号（竞技场轮次视图的记忆化键，IR2-H-01）。
    fn arena_matches_revision(&self) -> i64 {
        self.revisions.arena_matches.load(Ordering::Relaxed)
    }

    pub fn bump_arena_revision(&self) -> i64 {
        self.revisions.arena.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn bump_meta_revision(&self) -> i64 {
        self.revisions.meta.fetch_add(1, Ordering::Relaxed) + 1
    }

    /* ─────────────────── 存档问题 ─────────────────── */

    /// 四个存储的存档问题（TS `storeIssuesOf`；设置那一份由 `app.rs` 自己加）。
    #[must_use]
    ///
    /// 战绩那一份读发布快照（B4-02）：每帧调用，不能排在一次数秒的分页后面。
    pub fn store_issues(&self) -> Vec<StoreIssue> {
        let (mut out, restore, config) = {
            let board = lock_or_recover(&self.issue_board);
            (
                board.matches.clone(),
                board.restore.as_ref().and_then(RestoreNotice::issue),
                board.config.values().cloned().collect::<Vec<_>>(),
            )
        };
        out.extend(restore);
        out.extend(config);
        out.extend(self.with_deck_lib(|d| d.issues()));
        out.extend(self.with_quality(|q| q.issues()));
        out.extend(self.with_arena(|a| a.issues()));
        out
    }

    /// 记下本次启动的「从备份恢复」换入结论（`app::boot` 在打开存储后调一次，B4-08）。
    pub fn set_restore_notice(&self, notice: RestoreNotice) {
        lock_or_recover(&self.issue_board).restore = Some(notice);
    }

    /// `hs.restoreNotice`。
    #[must_use]
    pub fn restore_notice_vm(&self) -> Option<hm_core::types::RestoreNoticeVM> {
        lock_or_recover(&self.issue_board)
            .restore
            .as_ref()
            .map(RestoreNotice::to_vm)
    }

    /* ─────────────────── 落库链（引擎侧调用） ─────────────────── */

    /// Tracker 的 `onMatch` 投递（TS `bootTracker.ts` 的副作用顺序）。
    ///
    /// 顺序是硬要求：**落库先于一切副作用**（T-25）——`append_unique` 失败进重试队列时
    /// 不能已经把竞技场模式改了、版本号抬了、侧车补录排了队。
    ///
    /// 落库成功（新增或重放合并）后才登记侧车补录（CR-22）；重试队列里的重投不再登记（TS 同）。
    pub fn on_match(&self, record: &Value, catchup: bool) -> MatchLanded {
        let Some(clean) = sanitize_match_record(record) else {
            tracing::warn!("[matches] 记录非法，直接判永久失败");
            return MatchLanded {
                failed: true,
                ..MatchLanded::default()
            };
        };
        let landed = self.deliver_match(&clean, catchup, 0, None);
        if !landed.queued && !landed.failed {
            self.remember_sidecar_enrichment(&clean, Clock::System.now_ms());
        }
        landed
    }

    /// 结束不足补录窗口且缺分数的对局登记进补录队列（TS `rememberPendingSidecarEnrichment`）。
    ///
    /// IR2-I-02：只有战棋（补 MMR）与天梯标准 / 狂野局（补段位）登记；竞技场 / 休闲 / 乱斗 /
    /// 好友 / 幻变…没有可补的分数，不排队（旧实现一律按段位排队，5 分钟内补写此刻的天梯徽章）。
    fn remember_sidecar_enrichment(&self, record: &hm_core::types::MatchRecord, now: i64) {
        let Some(kind) =
            sidecar_enrich_kind_for(record.game_type.as_deref(), record.format_type.as_deref())
        else {
            return;
        };
        if !should_enqueue_sidecar_enrichment(
            record.ts,
            now,
            kind,
            record.bg_rating,
            record.rank.as_ref(),
        ) {
            return;
        }
        let item = stamp_sidecar_enrichment(
            PendingSidecarEnrichment {
                key: match_record_key(record),
                kind,
                format_type: record.format_type.clone(),
                enqueued_at: None,
            },
            now,
        );
        let mut queue = lock_or_recover(&self.sidecar_enrich);
        *queue = enqueue_pending_sidecar_enrichment(&queue, item, SIDECAR_ENRICH_PENDING_CAP);
    }

    /// 内存帧到达时一次性补写补录队列（TS `applyPendingSidecarEnrichment`，规格 P2-20）。
    ///
    /// 每条补一次即出队；超出补录窗口的直接丢弃（晚到的分数会被「已有值不覆盖」永久固化）；
    /// 本帧仍没读到对应分数的留在队列里。写盘失败的也留下，下一帧再试。
    /// 返回是否补写了任何记录（调用方据此广播）。
    pub fn apply_pending_sidecar_enrichment(
        &self,
        bg_rating: Option<i64>,
        bg_duos_rating: Option<i64>,
        rank_detail: Option<&hm_core::types::RankDetail>,
        now: i64,
    ) -> bool {
        let queue: Vec<PendingSidecarEnrichment> = {
            let mut q = lock_or_recover(&self.sidecar_enrich);
            if q.is_empty() {
                return false;
            }
            std::mem::take(&mut *q)
        };
        let (live, expired) = partition_sidecar_enrichment(&queue, now, SIDECAR_ENRICH_MAX_AGE_MS);
        if !expired.is_empty() {
            tracing::warn!("[stats] 侧车补录：丢弃 {} 条过期项", expired.len());
        }
        let rating = bg_rating.filter(|r| *r > 0);
        let duos_rating = bg_duos_rating.filter(|r| *r > 0);
        let mut keep = Vec::new();
        let mut changed = false;
        for item in live {
            let patched = match item.kind {
                SidecarEnrichKind::Bg | SidecarEnrichKind::Bgduo => {
                    // B3-11：Duo 局补 Duo 分
                    let pick = if item.kind == SidecarEnrichKind::Bgduo {
                        duos_rating
                    } else {
                        rating
                    };
                    let Some(r) = pick else {
                        keep.push(item);
                        continue;
                    };
                    // MMR 上限 30000，转 f64 精确
                    self.with_matches(|m| m.patch_missing_sidecar(&item.key, Some(r as f64), None))
                }
                SidecarEnrichKind::Ladder => {
                    let Some(medal) = rank_for_format(rank_detail, item.format_type.as_deref())
                    else {
                        keep.push(item);
                        continue;
                    };
                    let value = serde_json::to_value(&medal).unwrap_or(Value::Null);
                    self.with_matches(|m| m.patch_missing_sidecar(&item.key, None, Some(&value)))
                }
            };
            match patched {
                Ok(hit) => changed |= hit,
                Err(e) => {
                    tracing::warn!("[stats] 侧车补录写盘失败，下一帧再试：{e}");
                    keep.push(item);
                }
            }
        }
        if !keep.is_empty() {
            let mut q = lock_or_recover(&self.sidecar_enrich);
            // 取走之后新登记的排在后面；合并时仍按 key 去重、按上限裁旧
            let mut merged = keep;
            for item in std::mem::take(&mut *q) {
                merged =
                    enqueue_pending_sidecar_enrichment(&merged, item, SIDECAR_ENRICH_PENDING_CAP);
            }
            *q = merged;
        }
        if changed {
            // 补录只写天梯段位 / 战棋 MMR：竞技场轮次视图不必重建（IR2-H-01）
            self.bump_matches_revision_non_arena();
        }
        changed
    }

    /// 上次退出时 spill 的战绩重投（TS `replayPendingMatchSpill`，T-02）。
    ///
    /// 必须在 [`Stores::on_match`] 的接线完成之后调用一次。
    ///
    /// IR-C-01：`failed` 里因写盘故障停下的条目（exhausted / overflow）也在这里重新入队一次、
    /// 尝试次数从 0 数——旧实现只重投 `pending`，腾出空间、重启之后这些局仍永久不进战绩。
    pub fn replay_pending_matches(&self) -> usize {
        let read = lock_or_recover(&self.spill).read();
        let mut batch = read.pending;
        let mut failed = read.failed;
        let room = MAX_PENDING_MATCH_WRITES.saturating_sub(batch.len());
        let revived = revive_parked_matches(&mut failed, room);
        if !revived.is_empty() {
            tracing::info!("[matches] 重新入队上次暂停重试的战绩 {} 条", revived.len());
        }
        batch.extend(revived);
        // NEW-r8-data-integ-05：这一批属于读 spill 时的代次；投递途中战绩被清除，余下的不再落库
        // （见 `deliver_match` 的 `batch_epoch`）
        let epoch = self.matches_clear_epoch.load(Ordering::SeqCst);
        {
            let mut queue = lock_or_recover(&self.queue);
            queue.failed = failed;
            queue.spill_error = read.error.clone();
        }
        let mut delivered = 0;
        for item in batch {
            let landed = self.deliver_match(
                &item.record,
                item.context.catchup,
                item.attempts,
                Some(epoch),
            );
            if landed.appended {
                delivered += 1;
            }
        }
        self.persist_queue();
        delivered
    }

    /// 重试队列里的记录再投一轮（写盘恢复后由 [`spawn_flush_loop`] 驱动）。
    ///
    /// NEW-r8-data-integ-05：取批次时（`queue` 锁内）记下清除代次 `matches_clear_epoch`。批次取出后
    /// 既不在队列里、也还没落库，「清除全部战绩」只清得到队列（`on_cleared`）——旧实现清除若夹在批次中间，
    /// 余下的清除前战绩会在清除之后落库（「复活」1 至数局）。现在每条落库前在 `matches` 锁内核对代次，
    /// 变了就丢弃（与清除丢弃挂起队列同口径）。
    pub fn retry_pending_matches(&self) -> usize {
        let (batch, epoch): (Vec<PendingMatchWrite>, u64) = {
            let mut queue = lock_or_recover(&self.queue);
            (
                std::mem::take(&mut queue.pending),
                self.matches_clear_epoch.load(Ordering::SeqCst),
            )
        };
        #[cfg(test)]
        retry_batch_probe::note();
        let mut ok = 0;
        for item in batch {
            let landed = self.deliver_match(
                &item.record,
                item.context.catchup,
                item.attempts,
                Some(epoch),
            );
            if landed.appended {
                ok += 1;
            }
        }
        if ok > 0 {
            self.persist_queue();
        }
        ok
    }

    /// `batch_epoch`：重投批次取出时的清除代次（`on_match` 的现场投递传 `None`）。与当前代次不同说明批次
    /// 取出之后战绩被清除过：不落库、不入队、无副作用，回 [`MatchLanded::default`]（NEW-r8-data-integ-05）。
    /// 核对与 `append_unique` 在同一段 `matches` 锁内，清除在同一把锁里「`clear_all` 成功 + 加代次」，所以只有
    /// 两种结局：落在清除之前（随后被清掉），或看得见新代次（丢弃）。
    fn deliver_match(
        &self,
        record: &hm_core::types::MatchRecord,
        catchup: bool,
        attempts: u32,
        batch_epoch: Option<u64>,
    ) -> MatchLanded {
        let value = match serde_json::to_value(record) {
            Ok(v) => v,
            Err(e) => {
                tracing::error!("[matches] 记录序列化失败：{e}");
                return MatchLanded {
                    failed: true,
                    ..MatchLanded::default()
                };
            }
        };
        // 1. 落库先于一切副作用（重投批次先在同一段锁内核对清除代次）
        let landed = self.with_matches(|m| {
            let stale = batch_epoch
                .is_some_and(|epoch| self.matches_clear_epoch.load(Ordering::SeqCst) != epoch);
            (!stale).then(|| m.append_unique(&value))
        });
        let Some(landed) = landed else {
            tracing::info!("[matches] 重投批次取出后战绩已被清除：这一局随清除丢弃，不再落库");
            return MatchLanded::default();
        };
        let appended = match landed {
            Ok(is_new) => is_new,
            Err(err) => {
                let (outcome, reason) =
                    classify_match_write_failure(&err, attempts, MAX_MATCH_WRITE_ATTEMPTS);
                tracing::warn!("[matches] 落库失败（{outcome:?}）：{err}");
                // IR-G-09：清空还原未完成的拒写不计次
                let next_attempts = if counts_toward_attempts(&err) {
                    attempts.saturating_add(1)
                } else {
                    attempts
                };
                self.enqueue_failure(record, catchup, next_attempts, outcome, reason);
                self.persist_queue();
                return MatchLanded {
                    appended: false,
                    queued: outcome == MatchDeliverOutcome::Retry,
                    failed: outcome == MatchDeliverOutcome::Permanent,
                };
            }
        };
        // 2. 竞技场模式回写（冷启动 catchup 同样回写；setCurrentMode 按对局时间定位轮次）；
        //    随后把各轮胜负固化进轮次（IR2-I-05：活动集滚动归档后旧轮次不再变成 0-0）
        let game_type = record.game_type.as_deref();
        if let Some(mode) = arena_mode_from_game_type(game_type) {
            if self.with_arena(|a| a.set_current_mode(mode, Some(record.ts))) {
                self.bump_arena_revision();
            }
            if self.settle_arena_run_tallies() {
                self.bump_arena_revision();
            }
        }
        // 3. 版本号：竞技场 W/L 由活动集现算、与轮次里的固化快照取大（IR2-I-05），同模式的后续比赛
        //    也要让页面重新取数。只有竞技场局才抬 arenaRevision / 竞技场局版本号（IR2-H-01）：旧实现任何模式落库都抬，
        //    下一帧在广播锁内把 ≤500 轮整份重建一遍、竞技场页也跟着重拉，而非竞技场局根本不进轮次归属
        if hm_data::arena::runs::is_arena_match_game_type(game_type) {
            self.bump_matches_revision();
            self.bump_arena_revision();
        } else {
            self.bump_matches_revision_non_arena();
        }
        // 4. 写路径已恢复：暂停重试的条目重新入队，下一拍重投（IR-C-01）
        self.revive_parked_matches();
        MatchLanded {
            appended,
            queued: false,
            failed: false,
        }
    }

    /// 落库成功后把 `failed` 里因写盘故障停下的条目（exhausted / overflow）取回重试队列（IR-C-01）。
    ///
    /// 不在这里直接投：调用方可能正在 [`Stores::retry_pending_matches`] 的批次里，
    /// 由 flush 循环下一拍（约 30 s）的重投接手。
    fn revive_parked_matches(&self) {
        let revived = {
            let mut queue = lock_or_recover(&self.queue);
            let room = MAX_PENDING_MATCH_WRITES.saturating_sub(queue.pending.len());
            let revived = revive_parked_matches(&mut queue.failed, room);
            let count = revived.len();
            for item in revived {
                let key = pending_match_key(&item.record);
                if !queue
                    .pending
                    .iter()
                    .any(|p| pending_match_key(&p.record) == key)
                {
                    queue.pending.push(item);
                }
            }
            count
        };
        if revived > 0 {
            tracing::info!("[matches] 写盘已恢复，重新入队暂停重试的战绩 {revived} 条");
            self.persist_queue();
        }
    }

    /// `next_attempts`：记下的累计尝试次数（调用方已按 [`counts_toward_attempts`] 决定加不加一）。
    fn enqueue_failure(
        &self,
        record: &hm_core::types::MatchRecord,
        catchup: bool,
        next_attempts: u32,
        outcome: MatchDeliverOutcome,
        reason: Option<FailedMatchReason>,
    ) {
        let mut queue = lock_or_recover(&self.queue);
        let now = Clock::System.now_ms();
        if outcome == MatchDeliverOutcome::Permanent {
            let reason = reason.unwrap_or(FailedMatchReason::Invalid);
            queue.failed.push(FailedMatchWrite {
                record: record.clone(),
                reason,
                at: now,
            });
            drop(queue);
            // C8：`invalid` 是真放弃了（`hs.pendingMatchWrites.failed` 加一）；exhausted 只是暂停重试，
            // 写盘恢复 / 下次启动还会重投，不算丢
            if !reason.is_retryable() {
                tracing::error!("[matches] 战绩判永久失败、放弃落库（ts={}）", record.ts);
                self.note_lost_matches(1, now);
            }
            return;
        }
        let key = pending_match_key(record);
        if let Some(existing) = queue
            .pending
            .iter_mut()
            .find(|p| pending_match_key(&p.record) == key)
        {
            existing.attempts = next_attempts;
            return;
        }
        queue.pending.push(PendingMatchWrite {
            record: record.clone(),
            context: PendingContext { catchup },
            attempts: next_attempts,
        });
        // 队列超长：最旧的一条转入 failed（overflow）
        while queue.pending.len() > MAX_PENDING_MATCH_WRITES {
            let dropped = queue.pending.remove(0);
            queue.failed.push(FailedMatchWrite {
                record: dropped.record,
                reason: FailedMatchReason::Overflow,
                at: now,
            });
        }
    }

    /// 把重试队列写进 spill（`pending-matches.json`）。
    ///
    /// IR2-A-13：**持 `spill`（秩 4）取 `queue`（秩 5）的快照再写**，写序与快照序一致——并发时
    /// 最后落盘的一定是较新的快照。旧实现「持 `queue` 取快照 → 放锁 → 再持 `spill` 写」：落库线程
    /// 新入队一局并先写完，flush 循环再把更早取的、不含那一局的快照写上去，进程随即退出的话那一局
    /// 既不在 `matches.json` 也不在 spill。写盘期间只占 `spill`，不占 `queue`（入队不被写盘挡住；
    /// 入队方随后自己的 `persist_queue` 会排在这次之后、拿到含新局的快照）。`spill_error` 也在
    /// `spill` 锁内回写，不会被较早那次写盘的结果覆盖。
    fn persist_queue(&self) {
        let mut spill = lock_or_recover(&self.spill);
        let (pending, failed) = {
            let queue = lock_or_recover(&self.queue);
            (queue.pending.clone(), queue.failed.clone())
        };
        let error = spill.write(&pending, &failed);
        lock_or_recover(&self.queue).spill_error = error;
    }

    /// `HsVM.pendingMatchWrites`（TS `pendingMatchWritesVM`）；队列全空时缺省。
    ///
    /// IR-C-01：`failed` 里暂停重试的（exhausted / overflow，启动或写盘恢复后会重投）计入 `retrying`，
    /// `failed` 只数真正永久失败的 `invalid`——状态页文案是「N 条永久失败」。
    #[must_use]
    pub fn pending_match_writes_vm(&self) -> Option<hm_core::types::PendingMatchWritesVM> {
        let queue = lock_or_recover(&self.queue);
        if queue.pending.is_empty() && queue.failed.is_empty() && queue.spill_error.is_none() {
            return None;
        }
        let parked = queue
            .failed
            .iter()
            .filter(|f| f.reason.is_retryable())
            .count();
        Some(hm_core::types::PendingMatchWritesVM {
            retrying: i64::try_from(queue.pending.len() + parked).unwrap_or(i64::MAX),
            failed: i64::try_from(queue.failed.len() - parked).unwrap_or(i64::MAX),
            spill_error: queue.spill_error.clone(),
        })
    }

    /// 记下 `n` 局没能保存的对局（C8）：持久化线程投递 panic 时那份 drain 里的对局数（`app.rs` 健康回调），
    /// 以及重试队列判永久失败放弃的一局（`Stores::enqueue_failure`）。`n == 0` 不记。
    pub fn note_lost_matches(&self, n: u32, now: i64) {
        if n == 0 {
            return;
        }
        self.lost_matches.last_at.store(now, Ordering::Relaxed);
        self.lost_matches
            .count
            .fetch_add(i64::from(n), Ordering::Relaxed);
    }

    /// `HsVM.lostMatches`（C8）：本次运行一局没丢时缺省。
    #[must_use]
    pub fn lost_matches_vm(&self) -> Option<hm_core::types::LostMatchesVM> {
        let count = self.lost_matches.count.load(Ordering::Relaxed);
        (count > 0).then(|| hm_core::types::LostMatchesVM {
            count,
            last_at: self.lost_matches.last_at.load(Ordering::Relaxed),
        })
    }

    /* ─────────────────── 竞技场入口（引擎侧调用） ─────────────────── */

    /// `Arena.log` 事件入口（TS `bootArena.initArenaParser` 的 `onEvent` 体）。
    ///
    /// 入参是 **`hm_core::log::arena::ArenaEvent`**（解析器的产物）；hm-data 直接消费同一类型（TD-02）。
    ///
    /// 返回 `true` = 数据变了、该广播。牌集快照（`contains*`）走静默窗：逐行不广播，
    /// 由 [`Stores::flush_arena_contains`] 在 `ARENA_CONTAINS_SETTLE_MS` 后一次性提交。
    pub fn on_arena_event(&self, event: &CoreArenaEvent, catchup: bool) -> bool {
        let timer_active = self.arena_contains_due.load(Ordering::Relaxed) > 0;
        let mut broadcast_now = true;
        if hm_core::log::arena::arena_should_flush_contains_on_event(event, timer_active) {
            self.arena_contains_due.store(0, Ordering::Relaxed);
            self.with_arena(|a| a.finish_contains());
        }
        self.with_arena(|a| {
            // 冷启动追赶也可能赶在卡库就绪之前：读不到稀有度的选牌照一次性修复同口径登记（IR-B-05）
            a.set_catching_up(catchup);
            apply_arena_event(a, event, catchup);
            a.set_catching_up(false);
        });
        match event {
            CoreArenaEvent::ContainsBegin { .. } | CoreArenaEvent::Contains { .. } => {
                self.arena_contains_due.store(
                    Clock::System.now_ms() + hm_core::log::arena::ARENA_CONTAINS_SETTLE_MS,
                    Ordering::Relaxed,
                );
                broadcast_now = false;
            }
            CoreArenaEvent::Mode { mode, .. }
                if hm_core::log::arena::arena_draft_mode_ends_run(mode) =>
            {
                self.arena_contains_due.store(0, Ordering::Relaxed);
            }
            _ => {}
        }
        if self.flush_arena_queue_codes() {
            broadcast_now = true;
        }
        if broadcast_now {
            self.bump_arena_revision();
        }
        broadcast_now
    }

    /// 静默窗到期：提交牌集快照（[`spawn_flush_loop`] 每拍检查一次）。
    ///
    /// 返回 `true` = 真的提交了，调用方广播。
    pub fn flush_arena_contains(&self) -> bool {
        let due = self.arena_contains_due.load(Ordering::Relaxed);
        if due == 0 || Clock::System.now_ms() < due {
            return false;
        }
        self.arena_contains_due.store(0, Ordering::Relaxed);
        self.with_arena(|a| a.finish_contains());
        self.bump_arena_revision();
        true
    }

    /// 取消在跑的静默窗（watcher 会话切换时用）。
    pub fn cancel_arena_contains(&self) {
        self.arena_contains_due.store(0, Ordering::Relaxed);
    }

    /// 竞技场开局码 → 轮次绑定（TS `bindArenaQueueDeck`，`decks.onQueued`）。
    ///
    /// 解码 → 完整即权威牌集整表替换，不完整挂起（C2-03）。解码时短持 `cards` 读锁、放掉之后
    /// 才进 `arena` 锁：不新增嵌套边（锁序表里 `arena` → `cards` 只登记给 `CardsRarity`）。
    pub fn bind_arena_queue_deck(&self, deck_id: &str, code: &str) -> bool {
        let decoded = self.decode_arena_code(code);
        let changed = self.with_arena(|a| a.bind_decoded_arena_deck(deck_id, code, &decoded));
        let flushed = self.flush_arena_queue_codes();
        if changed || flushed {
            self.bump_arena_revision();
        }
        changed || flushed
    }

    /// 随包卡组模型表（`rules/deckModel.json`，IR2-I-08）；读不到按空表（备牌区照样解出，只是不知道份数）。
    /// 与引擎的规则表同一份文件；组卡器 `decode-deck` 也按它判 Zilliax 一类的费用（NEW-core-data-04）。
    pub(crate) fn arena_deck_model(&self) -> &hm_core::rules::deck_model::DeckModelTables {
        self.arena_deck_model.get_or_init(|| {
            let file = self.paths.bundled_data.join("rules").join("deckModel.json");
            let value = std::fs::read_to_string(&file)
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .unwrap_or(Value::Null);
            hm_core::rules::deck_model::from_value(&value)
        })
    }

    /// 开局码按当前卡库解码（dbfId → cardId）；备牌区按随包卡组模型表标出「组卡时并入牌库」的份数
    /// （IR2-I-08，此前备牌区整段丢弃）。
    fn decode_arena_code(&self, code: &str) -> hm_data::arena::ArenaDeckDecode {
        use hm_core::rules::deck_model::SideboardKind;
        let model = self.arena_deck_model();
        let merge_copies =
            |owner: Option<&str>, owner_dbf: i64| match model.sideboard_kind(owner, owner_dbf) {
                Some(SideboardKind::Merge { copies }) => Some(copies),
                _ => None,
            };
        self.with_cards(|db| {
            hm_data::arena::decode_arena_deckstring_full(
                code,
                &|dbf| db.get_by_dbf(dbf).map(|c| c.id.clone()),
                &merge_copies,
            )
        })
    }

    /// 待绑定的开局码再试一轮：之前解不全的重新解码（卡库就绪后 dbfId → cardId 才查得到），
    /// 已解出、等轮次出现的冲刷到轮次上（TS `flushArenaQueueDeckCodes`，C2-03）。
    pub fn flush_arena_queue_codes(&self) -> bool {
        let pending = self.with_arena(|a| a.undecoded_queued_codes());
        let ready: Vec<_> = pending
            .into_iter()
            .map(|(id, code)| {
                let decoded = self.decode_arena_code(&code);
                (id, code, decoded)
            })
            .filter(|(_, _, decoded)| decoded.complete)
            .collect();
        self.with_arena(|a| {
            let mut any = false;
            for (id, code, decoded) in &ready {
                any |= a.bind_decoded_arena_deck(id, code, decoded);
            }
            a.flush_pending_queued_decks() || any
        })
    }

    /// 卡库就绪 / 刷新 / 切语言后的统一补偿入口（TS `retryPendingArenaDecksFor`，C2-03 / C2-10）：
    /// 重新注入稀有度查询（补做重放期读不到稀有度的传说团队预览折叠，A-22）、重投挂起的开局码。
    /// 有变化时抬 `arenaRevision` 并返回 `true`（调用方广播）。
    pub fn retry_pending_arena_decks(&self) -> bool {
        let rarity: Arc<dyn RarityLookup> = Arc::new(CardsRarity(Arc::clone(&self.cards)));
        let renormalized = self.with_arena(|a| a.set_rarity_of(Some(rarity)));
        let queued = self.flush_arena_queue_codes();
        let changed = renormalized || queued;
        if changed {
            self.bump_arena_revision();
        }
        changed
    }

    /// 内存侧车给出的权威牌集（TS `applyMemoryArenaDeckFromReader`）。
    ///
    /// `card_ids` 是 m_slots 里读出的卡 id 列表；返回 `true` = 数据变了、该广播。
    pub fn apply_memory_arena_deck(&self, card_ids: &[String], run_id: Option<&str>) -> bool {
        if card_ids.is_empty() {
            return false;
        }
        // TS `applyMemoryArenaDeck` 的 `{ clearRedrafting: false }`（CR-26）：侧车是完整牌集来源，
        // 但**不是**「重抽结束」的信号——结束重抽只由 Arena.log 的 finish_contains 负责，
        // 否则陈旧侧车帧会提前关掉重抽，地下竞技场重抽后退回旧牌组。
        let opts = hm_data::arena::AuthoritativeDeckOpts {
            run_id,
            ts: None,
            clear_redrafting: false,
            // 侧车每帧调用，无进行中轮次时建幽灵轮会截胡后续 add_pick（A-01）
            create_run: false,
            // 整表替换：错一帧下一帧即纠正（X-01）
            replace: true,
        };
        let changed = self.with_arena(|a| a.apply_authoritative_card_ids(card_ids, opts));
        if changed {
            self.bump_arena_revision();
        }
        changed
    }

    /// 在侧车牌集的去重状态上投一帧（[`crate::arena_mem_deck::apply_memory_arena_deck`]，C1-10）。
    ///
    /// `f` 返回「有没有变化」；有变化时顺手把帧计数快照发布进叶子锁 `arena_frame_stats`，
    /// 状态帧只读那一份（不去等这把会跨 `arena` 写入的锁）。锁序：`arena_mem_deck` →
    /// `arena` / `arena_frame_stats`。
    pub fn with_arena_mem_deck(
        &self,
        f: impl FnOnce(&mut crate::arena_mem_deck::ArenaMemoryDeckApply) -> bool,
    ) -> bool {
        let mut state = lock_or_recover(&self.arena_mem_deck);
        let changed = f(&mut state);
        if changed {
            *lock_or_recover(&self.arena_frame_stats) = state.published().cloned();
        }
        changed
    }

    /// 最近一次发布的侧车牌集帧计数（`hs.memReader.arenaDeckFrameStats` 的数据源，C1-10）。
    /// 还没有任何计数时为 `None`（TS `withArenaDeckFrameStats`：无数据不挂字段）。
    #[must_use]
    pub fn arena_deck_frame_stats(&self) -> Option<crate::arena_mem_deck::ArenaDeckFrameStats> {
        lock_or_recover(&self.arena_frame_stats)
            .as_ref()
            .filter(|s| !s.is_empty())
            .cloned()
    }

    /// 三选一礼包的面卡 → 子卡映射（内存侧车 `arenaChoices` / `arenaPackages`）。
    ///
    /// 由 [`crate::app::deliver_drain`] 在每个 `Pick` 事件前按当拍内存帧设置
    /// （[`arena_package_members`]；TS `bootArena` 的 pick 分支）。
    pub fn set_arena_package_members(
        &self,
        lookup: Option<Arc<dyn hm_data::arena::store::PackageMembers>>,
    ) {
        self.with_arena(|a| a.set_package_members_of(lookup));
    }

    /* ─────────────────── 构筑卡组刷新（500 ms 合并） ─────────────────── */

    /// TS `scheduleConstructedDeckRefresh` 的**存储侧**：写入新入参、判作废、排合并窗。
    ///
    /// 返回 `true` = 排了一次新的刷新（500 ms 后由 [`spawn_flush_loop`] 触发）。
    ///
    /// 作废判据是 [`hm_data::cloud::orchestrate::deck_refresh_invalidates_cloud`]：
    /// **牌表 / 环境 / 职业**变了才丢旧云数据；切片段（先后手 / 对阵）变化只重拉，
    /// 不作废——否则一换牌就把留牌率打成「无统计」。
    ///
    /// 每次 `flush_now` 都调：键没变（绝大多数帧）只取读锁比较就返回，真变了才取写锁
    /// （A2-04 = C1-02：每帧一个 cloud_state 写者，是锁环里常驻的那一方）。
    pub fn schedule_constructed_refresh(
        &self,
        input: ConstructedInput,
        demo_mode: bool,
        now_ms: i64,
    ) -> bool {
        let key = hm_data::cloud::parse::build_constructed_refresh_key(
            &input.preferred_card_ids,
            &input.mulligan,
            &input.format,
            &input.hero_class,
        );
        if read_or_recover(&self.cloud_state).constructed_deck_key == key {
            return false;
        }
        let invalidated = {
            let mut state = write_or_recover(&self.cloud_state);
            // 两次取锁之间别的帧可能已经写过同一个键
            if state.constructed_deck_key == key {
                return false;
            }
            let invalidated = hm_data::cloud::orchestrate::deck_refresh_invalidates_cloud(
                &state.constructed_deck_key,
                &key,
            );
            if invalidated {
                state.constructed_loaded = false;
                state.constructed_selection = None;
                state.stats_updated_at = None;
                state.stats_fetched_at = None;
                state.stats_stale_at = None;
            }
            state.constructed_deck_key = key;
            state.constructed_input = input;
            invalidated
        };
        if invalidated {
            // 云端合并过的 meta 要退回纯本地，否则上一套卡组的原型会一直挂着。
            // `demo_mode` 必须照传设置里那一份：写死 false 会顺手把演示模式关掉。
            // CR-34：重载默认保留云端条目（刷新卡库 / 切演示模式不丢），这里是真要作废。
            write_or_recover(&self.meta).clear_external();
            self.reload_local_meta(demo_mode);
        }
        self.constructed_due.store(
            now_ms + hm_data::cloud::parse::CLOUD_DECK_REFRESH_MS,
            Ordering::Relaxed,
        );
        true
    }

    /// 竞技场职业分表：当前职业缺表、且没有同键的拉取在途时认领这次拉取
    /// （返回普通 / 地下各缺不缺），否则 `None`（[`ensure_arena_class_stats`] 每帧都问）。
    ///
    /// 竞技场期间每帧都走：表已齐 / 拉取在途（绝大多数帧）只取读锁就返回，真要认领才取写锁
    /// 并在写锁里复核（A2-04 = C1-02：每帧一个 cloud_state 写者是锁环里常驻的那一方）。
    ///
    /// B4-05：某一档刚失败过（[`ARENA_CLASS_FETCH_COOLDOWN_MS`] 内）就不认领那一档。
    pub fn claim_arena_class_fetch(&self, class_ctx: &str, key: &str) -> Option<(bool, bool)> {
        self.claim_arena_class_fetch_at(class_ctx, key, Clock::System.now_ms())
    }

    /// [`Stores::claim_arena_class_fetch`] 的可注入时刻版。
    pub fn claim_arena_class_fetch_at(
        &self,
        class_ctx: &str,
        key: &str,
        now: i64,
    ) -> Option<(bool, bool)> {
        let cooling = |state: &CloudState, mode: &str| {
            state
                .arena_class_failed_at
                .get(&format!("{mode}|{key}"))
                .is_some_and(|at| now - *at < ARENA_CLASS_FETCH_COOLDOWN_MS)
        };
        let unclaimed = |state: &CloudState| {
            let need_normal =
                !state.arena_by_class_normal.contains_key(class_ctx) && !cooling(state, "arena");
            let need_ug =
                !state.arena_by_class_ug.contains_key(class_ctx) && !cooling(state, "underground");
            ((need_normal || need_ug) && state.arena_class_fetch_key != key)
                .then_some((need_normal, need_ug))
        };
        unclaimed(&read_or_recover(&self.cloud_state))?;
        let mut state = write_or_recover(&self.cloud_state);
        let need = unclaimed(&state)?;
        state.arena_class_fetch_key = key.to_string();
        Some(need)
    }

    /// 职业分表一轮拉取回来（锁内只做内存写）：成功的装表、失败的记冷却（B4-05），清在途键。
    /// 返回是否装了新表。`requested` 是认领时两档各要不要拉。
    pub fn finish_arena_class_fetch(
        &self,
        class_ctx: &str,
        key: &str,
        requested: (bool, bool),
        fetched: (Option<ArenaClassTable>, Option<ArenaClassTable>),
        now: i64,
    ) -> bool {
        let mut changed = false;
        let mut state = write_or_recover(&self.cloud_state);
        for (mode, wanted, table) in [
            ("arena", requested.0, fetched.0),
            ("underground", requested.1, fetched.1),
        ] {
            if !wanted {
                continue;
            }
            let failed_key = format!("{mode}|{key}");
            match table.filter(|m| !m.is_empty()) {
                Some(m) => {
                    let slot = if mode == "arena" {
                        &mut state.arena_by_class_normal
                    } else {
                        &mut state.arena_by_class_ug
                    };
                    slot.insert(class_ctx.to_string(), m);
                    state.arena_class_failed_at.shift_remove(&failed_key);
                    changed = true;
                }
                None => {
                    // 职业表失败保持 global，不打断选秀（TS 的 catch 分支）；冷却期内不再重打
                    state.arena_class_failed_at.insert(failed_key, now);
                }
            }
        }
        if state.arena_class_fetch_key == key {
            state.arena_class_fetch_key.clear();
        }
        changed
    }

    /// 合并窗到期了吗（[`spawn_flush_loop`] 每拍问一次）。到期即消费掉。
    pub fn constructed_refresh_due(&self, now_ms: i64) -> bool {
        let due = self.constructed_due.load(Ordering::Relaxed);
        if due == 0 || now_ms < due {
            return false;
        }
        self.constructed_due
            .compare_exchange(due, 0, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
    }

    /* ─────────────────── meta ─────────────────── */

    /// 重载本地 meta（用户目录优先、内置模板兜底）并抬版本号。
    ///
    /// TS `reloadLocalMetaStats`：云统计关闭、`refresh-cards`、`metaDemoMode` 改动三处调用。
    ///
    /// CR-34：已合并的云端条目在重载后重新套上（`constructed_loaded` 仍为 true，不会重拉）；
    /// 要退回纯本地先调 `MetaStatsDb::clear_external`。
    pub fn reload_local_meta(&self, demo_mode: bool) {
        let (rows, lossy) = user_then_bundled(&self.paths, "meta-stats.json");
        lock_or_recover(&self.issue_board).note_config_read("meta-stats.json", lossy);
        let sources: Vec<MetaStatsSource> = rows
            .into_iter()
            .map(|(label, json)| MetaStatsSource { label, json })
            .collect();
        let signature = sources_signature(&self.paths, "meta-stats.json");
        write_or_recover(&self.meta).load_from_sources(&sources, &signature, Some(demo_mode));
        self.bump_meta_revision();
    }

    /// `metaDemoMode` 切换（`SideEffect::SyncMetaDemoMode`）；真变化才抬版本号。
    pub fn set_meta_demo_mode(&self, on: bool) -> bool {
        let changed = write_or_recover(&self.meta).set_demo_mode(on);
        if changed {
            self.bump_meta_revision();
        }
        changed
    }

    /* ─────────────────── 状态分片 ─────────────────── */

    /// 锁外取一份 [`StoreLookups`]（按五个版本号记忆化，未变则复用同一个 `Arc`）。
    #[must_use]
    pub fn state_lookups(&self) -> Arc<StoreLookups> {
        let leaderboard_stamp = read_or_recover(&self.cloud_state).leaderboard_fetched_at;
        // 卡组库版本号（r14）先于库内容读：改动是「先改后抬」，看到新号时内容一定已新；看到旧号配新内容只会多建一次
        let key = format!(
            "{}|{}|{}|{leaderboard_stamp}|{}",
            self.matches_revision(),
            self.meta_revision(),
            self.revisions.cloud_generation.load(Ordering::Relaxed),
            self.revisions.deck_lib.load(Ordering::Relaxed),
        );
        let prev = {
            let memo = lock_or_recover(&self.memo);
            if let Some((cached, value)) = memo.lookups.as_ref() {
                if cached == &key {
                    return Arc::clone(value);
                }
            }
            memo.lookups.as_ref().map(|(_, value)| Arc::clone(value))
        };
        // 锁内只投影四列（B4-02：旧实现先 `list()` 深拷贝整个活动集再投影；IR2-I-01 加对局类型）；
        // 饰品 / 黑暗赠礼的本机统计（WP-4C，纯计数）同一次持锁算完。指纹要 base64 解码，放到锁外算
        type Row = (Option<String>, Option<String>, String, Option<String>);
        let (rows, bg_offer_mine): (Vec<Row>, _) = self.with_matches(|m| {
            let rows = m
                .records()
                .iter()
                .map(|r| {
                    (
                        r.deck_code.clone(),
                        r.opp_name.clone(),
                        r.result.clone(),
                        r.game_type.clone(),
                    )
                })
                .collect::<Vec<Row>>();
            (
                rows,
                hm_core::bg::offers::bg_offer_personal_stats(m.records()),
            )
        });
        // 牌表指纹沿用上一份查表面里同码的那个（IR2-H-06）：每局落库都抬战绩版本号，旧实现
        // 把活动集 2000 个卡组码的指纹全部重解一遍（每个 base64 解码 + 两次排序 + 序列化）
        let known: std::collections::HashMap<&str, &Option<String>> = prev
            .as_deref()
            .map(|p| {
                p.matches
                    .iter()
                    .filter_map(|m| m.deck_code.as_deref().map(|c| (c, &m.deck_fingerprint)))
                    .collect()
            })
            .unwrap_or_default();
        let mut computed = 0u64;
        let matches = rows
            .into_iter()
            .map(|(deck_code, opp_name, result, game_type)| {
                let deck_fingerprint = match deck_code.as_deref() {
                    None | Some("") => None,
                    Some(code) => match known.get(code) {
                        Some(fp) => (*fp).clone(),
                        None => {
                            computed += 1;
                            hm_core::deckstring::deck_list_fingerprint(Some(code))
                        }
                    },
                };
                MatchLite {
                    deck_fingerprint,
                    deck_code,
                    opp_name,
                    result,
                    game_type,
                }
            })
            .collect::<Vec<_>>();
        let discover_wr = self.with_meta(|meta| {
            let sample = meta.is_sample();
            meta.entries()
                .filter_map(|(id, st)| {
                    hm_data::meta::discover_wr_from_stats(Some(st), sample)
                        .map(|(wr, n)| (id.clone(), (wr, n)))
                })
                .collect::<IndexMap<_, _>>()
        });
        let (bg_heroes, leaderboard, bg_trinkets) = {
            let state = read_or_recover(&self.cloud_state);
            (
                state.bg_heroes.clone().unwrap_or_default(),
                state.leaderboard_rows.clone(),
                state.bg_trinkets.clone().unwrap_or_default(),
            )
        };
        // r14 卡组库投影（`DeckVM.libDeckId`）：锁内只取 id 与码（顺序同 `deck-lib-list`），指纹沿用上一份查表面里
        // 同码的那个、没有才在锁外现算（不计入战绩那一份的 `lookups_fingerprints`）
        let lib_rows: Vec<(String, String)> =
            self.with_deck_lib(|lib| lib.list().into_iter().map(|d| (d.id, d.code)).collect());
        let known_lib: std::collections::HashMap<&str, &Option<String>> = prev
            .as_deref()
            .map(|p| {
                p.deck_lib
                    .iter()
                    .map(|d| (d.code.as_str(), &d.fingerprint))
                    .collect()
            })
            .unwrap_or_default();
        let deck_lib = lib_rows
            .into_iter()
            .map(|(id, code)| {
                let fingerprint = match known_lib.get(code.as_str()) {
                    Some(fp) => (*fp).clone(),
                    None if code.is_empty() => None,
                    None => hm_core::deckstring::deck_list_fingerprint(Some(code.as_str())),
                };
                DeckLibLite {
                    id,
                    code,
                    fingerprint,
                }
            })
            .collect::<Vec<_>>();
        let out = Arc::new(StoreLookups {
            matches,
            discover_wr,
            bg_heroes,
            leaderboard,
            bg_trinkets,
            bg_offer_mine,
            deck_lib,
        });
        let mut memo = lock_or_recover(&self.memo);
        memo.lookups = Some((key, Arc::clone(&out)));
        memo.lookups_fingerprints += computed;
        out
    }

    /// 查表面重建时现算的牌表指纹累计（IR2-H-06 回归）。
    #[cfg(test)]
    pub(crate) fn lookups_fingerprints_computed(&self) -> u64 {
        lock_or_recover(&self.memo).lookups_fingerprints
    }

    /// 记下最近一局的游戏客户端 build（B2-09）。
    pub fn note_game_build(&self, build: Option<i64>) {
        if let Some(b) = build.filter(|b| *b > 0) {
            self.game_build.store(b, Ordering::Relaxed);
        }
    }

    /// 卡库落后于游戏：返回 `Some(游戏 build)`（卡库 build 未知时不判）。
    #[must_use]
    pub fn cards_behind_game(&self) -> Option<i64> {
        let game = self.game_build.load(Ordering::Relaxed);
        if game <= 0 {
            return None;
        }
        let cards = self.with_cards(|db| db.build)?;
        (cards < game).then_some(game)
    }

    /// 该不该为追游戏 build 刷一次卡库（B2-09 / F2-15）：落后、且这个游戏 build 在节流间隔内没试过。
    /// 返回 `true` 即占用这一次（调用方去刷）。
    ///
    /// 间隔见 [`cards_catchup_interval`]：前 [`CARDS_CATCHUP_PATIENCE_MS`] 每
    /// [`CARDS_CATCHUP_INTERVAL_MS`] 一次，之后每 [`CARDS_CATCHUP_SLOW_INTERVAL_MS`] 一次
    /// （IR-C-09-r1）；游戏换了 build 立即重试并从头计时。
    pub fn claim_cards_catchup(&self, now: i64) -> bool {
        let Some(game) = self.cards_behind_game() else {
            return false;
        };
        let last_build = self.cards_catchup_build.load(Ordering::Relaxed);
        let last_at = self.cards_catchup_at.load(Ordering::Relaxed);
        if last_build == game {
            let since = self.cards_catchup_since.load(Ordering::Relaxed);
            if now - last_at < cards_catchup_interval(since, last_at) {
                return false;
            }
        } else {
            self.cards_catchup_since.store(now, Ordering::Relaxed);
        }
        self.cards_catchup_build.store(game, Ordering::Relaxed);
        self.cards_catchup_at.store(now, Ordering::Relaxed);
        true
    }

    /// `AppState.cardsDb`（类型化 `CardsDbVM`，C1-01）。
    ///
    /// 不记忆化：取值就是卡库读锁下拷几个小字段，与算一把记忆化键同价。
    #[must_use]
    pub fn cards_db_vm(&self) -> hm_core::types::CardsDbVM {
        use hm_core::types::{CardsDbSource as Src, CardsDbStatus as St};
        use hm_data::cards::db::{CardsDbSource, CardsDbStatus};
        // 卡库落后于游戏（B2-09）：自己要取卡库读锁，放在下面那次取锁之前（不重入）
        let game_build = self.cards_behind_game();
        // 下一次自动追版本（IR-E-13）：只在为这个游戏 build 试过之后给出（节流见 claim_cards_catchup）
        let catchup_next_at = game_build.and_then(|game| {
            (self.cards_catchup_build.load(Ordering::Relaxed) == game).then(|| {
                let last_at = self.cards_catchup_at.load(Ordering::Relaxed);
                let since = self.cards_catchup_since.load(Ordering::Relaxed);
                last_at + cards_catchup_interval(since, last_at)
            })
        });
        self.with_cards(|db| hm_core::types::CardsDbVM {
            status: match db.status {
                CardsDbStatus::Idle => St::Idle,
                CardsDbStatus::Downloading => St::Downloading,
                CardsDbStatus::Ready => St::Ready,
                CardsDbStatus::Error => St::Error,
            },
            locale: db.locale.clone(),
            count: i64::try_from(db.count()).unwrap_or(i64::MAX),
            // 下载进度只在 downloading 期间透出（C2-06；契约：total 缺失时界面只显示已收字节）
            downloaded_bytes: (db.status == CardsDbStatus::Downloading)
                .then(|| self.cards_dl_received.load(Ordering::Relaxed))
                .filter(|n| *n >= 0),
            total_bytes: (db.status == CardsDbStatus::Downloading)
                .then(|| self.cards_dl_total.load(Ordering::Relaxed))
                .filter(|n| *n > 0),
            error: db.error.clone(),
            related_error: db.last_related_error.as_ref().map(|r| {
                hm_core::types::CardsDbRelatedError {
                    message: r.message.clone(),
                    page: r.page,
                    attempts: r.attempts,
                }
            }),
            firestone: db.firestone_version.clone().map(|version| {
                hm_core::types::CardsDbFirestone {
                    version,
                    related: i64::try_from(db.firestone_related_count).unwrap_or(i64::MAX),
                }
            }),
            source: db.source.map(|s| match s {
                CardsDbSource::Bundled => Src::Bundled,
                CardsDbSource::Cache => Src::Cache,
                CardsDbSource::Network => Src::Network,
            }),
            build: db.build,
            game_build,
            latest_build: db.latest_build,
            catchup_next_at,
        })
    }

    /// `AppState.metaStats`（TS `buildMetaStats(game)`）：本地 / 云端构筑 meta；竞技场对局里 `wr` 一列
    /// 换成当前模式 + 职业的竞技场卡牌胜率（C2-04），竞技场表外 / 样本不足的牌不再保留构筑 `wr`
    /// （IR-C-14 用户拍板，见 [`hm_data::arena_pick_score::merge_arena_meta_exclusive`]）。
    ///
    /// 记忆化键 = `metaStatsRevision`，竞技场对局另加（模式、职业、`arenaRevision`、竞技场云表指纹）。
    /// **先比键再构建**（AR-06）：旧实现每帧先 `to_vm_map()` 整表转换、再发现键没变丢掉。
    #[must_use]
    pub fn meta_shard(&self, arena: Option<&ArenaMetaInput>) -> crate::state::ShardValue {
        let key = self.meta_shard_key(arena);
        if let Some(hit) = lock_or_recover(&self.memo).meta.hit(&key) {
            return hit;
        }
        let base = {
            let meta = read_or_recover(&self.meta);
            (!meta.is_empty()).then(|| meta.to_map())
        };
        let merged = match arena {
            Some(a) => hm_data::arena_pick_score::merge_arena_meta_exclusive(
                base.as_ref(),
                self.arena_meta_table(a).as_ref(),
            ),
            None => base,
        };
        let map = merged.map(|m| {
            m.iter()
                .map(|(id, st)| (id.clone(), st.to_vm()))
                .collect::<IndexMap<_, _>>()
        });
        let value = match map {
            Some(m) => serde_json::to_value(m).unwrap_or(Value::Null),
            None => Value::Null,
        };
        lock_or_recover(&self.memo).meta.store(&key, value)
    }

    /// `AppState.metaStatsSources`（同上）。竞技场对局里换上竞技场胜率的牌 `wr` 来源记为 `local`：
    /// 数值已换成竞技场胜率，不能再挂着「Firestone 构筑 · 段位 · 时间」的云端注记（C2-04）；
    /// 表外 / 样本不足的牌 `wr` 已清空，来源一并撤掉——同样不挂构筑注记（IR-C-14）。
    #[must_use]
    pub fn meta_sources_shard(&self, arena: Option<&ArenaMetaInput>) -> crate::state::ShardValue {
        use hm_data::arena_pick_score::{arena_stats_as_meta, arena_wr_covered};
        let key = self.meta_shard_key(arena);
        if let Some(hit) = lock_or_recover(&self.memo).meta_sources.hit(&key) {
            return hit;
        }
        let mut map = {
            let meta = read_or_recover(&self.meta);
            (!meta.is_empty()).then(|| meta.to_source_map())
        };
        if let Some(a) = arena {
            let table = self.arena_meta_table(a);
            let table = table.as_ref().filter(|m| !m.is_empty());
            if let Some(sources) = map.as_mut() {
                for (id, src) in sources.iter_mut() {
                    src.wr = arena_wr_covered(table, id)
                        .then_some(hm_core::types::MetaStatSource::Local);
                }
            }
            let overlay = arena_stats_as_meta(table);
            if !overlay.is_empty() {
                let sources = map.get_or_insert_with(IndexMap::new);
                for id in overlay.into_keys() {
                    sources.entry(id).or_default().wr = Some(hm_core::types::MetaStatSource::Local);
                }
            }
        }
        let value = match map {
            Some(m) => serde_json::to_value(m).unwrap_or(Value::Null),
            None => Value::Null,
        };
        lock_or_recover(&self.memo).meta_sources.store(&key, value)
    }

    /// meta 两片的记忆化键（TS `memoKey(metaStatsRevision, mode, myClass, arenaRevision)`，
    /// 另加竞技场云表指纹：云刷新换表不一定抬 `arenaRevision`，C2-04）。
    fn meta_shard_key(&self, arena: Option<&ArenaMetaInput>) -> String {
        let meta_rev = self.meta_revision();
        let Some(a) = arena else {
            return format!("{meta_rev}");
        };
        let cloud = {
            let state = read_or_recover(&self.cloud_state);
            format!(
                "{}|{}|{}|{}|{:?}",
                state.arena_cards.as_ref().map_or(0, IndexMap::len),
                state.arena_ug_cards.as_ref().map_or(0, IndexMap::len),
                state.arena_by_class_normal.len(),
                state.arena_by_class_ug.len(),
                state.stats_fetched_at,
            )
        };
        format!(
            "{meta_rev}|{:?}|{}|{}|{}|{cloud}",
            a.mode,
            a.hero_class.as_deref().unwrap_or(""),
            a.cloud_enabled,
            self.arena_revision(),
        )
    }

    /// 竞技场对局要叠进 meta 的那张竞技场卡牌表（TS `pickArenaStatBundle(..).map`，C2-04）：职业分表
    /// 优先、缺表回退全职业表；模式已知，普通 / 地下不交叉回退。云统计关或还没拉到时 `None`。
    fn arena_meta_table(
        &self,
        a: &ArenaMetaInput,
    ) -> Option<IndexMap<String, hm_data::cloud::parse::ArenaCardCloudStat>> {
        use hm_data::arena_pick_score as score_mod;
        if !a.cloud_enabled {
            return None;
        }
        let state = read_or_recover(&self.cloud_state);
        // 借用职业分表（IR2-H-01 ④：旧实现两份整张深拷贝，只为选出其中一张）
        let normal = arena_stat_bundle(&state, true, false);
        let underground = arena_stat_bundle(&state, true, true);
        let mode = match a.mode {
            hm_core::types::ArenaMode::Underground => score_mod::ArenaStatsMode::Underground,
            hm_core::types::ArenaMode::Normal => score_mod::ArenaStatsMode::Normal,
        };
        // 模式已知：普通 / 地下表不交叉回退
        let picked = score_mod::pick_arena_stat_bundle(
            Some(mode),
            a.hero_class.as_deref(),
            &normal,
            &underground,
            false,
        );
        picked.map.cloned()
    }

    /// `AppState.metaStatsSample`。
    #[must_use]
    pub fn meta_sample(&self) -> bool {
        let meta = read_or_recover(&self.meta);
        hm_data::meta::meta_stats_sample_flag(meta.is_empty(), meta.is_sample())
    }

    /// 调度建议快照（WP-4B，F1-02）：按此刻的 meta 给战绩的起手逐张写「建议留 / 换 / 中性」
    /// （`MatchRecord.mulligan.initial[*].advice`）。口径同悬浮层留牌徽章：数据不可信不给建议。
    ///
    /// 落库前调（对局刚结束，meta 仍是这一局的卡组与切片）。锁：先 `cloud_state`、后 `meta`，
    /// **各取一次、不嵌套**（锁序表不变）。没有调度记录时不取任何锁。
    pub fn attach_mulligan_advice(&self, record: &mut hm_core::types::MatchRecord) {
        use hm_core::tracker::mulligan::{
            attach_mulligan_advice, mulligan_advice_for, MulliganAdviceInput,
        };
        let Some(mulligan) = record.mulligan.as_mut() else {
            return;
        };
        // 没匹配到原型时云端构筑是跨原型聚合（`cloud.constructed.aggregate`）
        let cloud_aggregate = !matches!(
            read_or_recover(&self.cloud_state).constructed_selection,
            Some(ConstructedSelection::Archetype { .. })
        );
        let meta = read_or_recover(&self.meta);
        let sample = hm_data::meta::meta_stats_sample_flag(meta.is_empty(), meta.is_sample());
        attach_mulligan_advice(mulligan, |card_id| {
            let st = meta.get(card_id)?;
            let from_cloud = meta.sources_of(card_id).and_then(|s| s.mull_keep)
                == Some(hm_core::types::MetaStatSource::Cloud);
            mulligan_advice_for(&MulliganAdviceInput {
                keep: st.mull_keep,
                keep_n: st.mull_keep_n,
                reliable: st.mull_keep_reliable,
                sliced: st.mull_keep_sliced,
                from_cloud,
                sample,
                cloud_aggregate,
            })
        });
    }

    /// `AppState.cloud`（TS `buildCloudState`，按输入键记忆化，M3）。
    ///
    /// **先比键再构建**（AR-06）：旧实现每帧先 `build_cloud_value` 再发现键没变丢掉。
    ///
    /// 锁序（A2-04 = C1-02）：`memo` 是叶子，**不在持 `cloud_state` 时取**——旧实现持着
    /// `cloud_state` 读锁取 `memo`，而 `arena_runs_view` 持着 `memo` 构建时要读 `cloud_state`，
    /// 加一个排队的 cloud_state 写者即三方死锁、状态帧停发。现在：读锁里算键 → 放锁查 memo →
    /// 未命中再按 `archetypes` → `cloud_state` 取锁构建（键与值出自同一次持锁）→ 放锁写回。
    #[must_use]
    pub fn cloud_shard(&self, input: &CloudShardInput) -> crate::state::ShardValue {
        let key = self.cloud_shard_key(&read_or_recover(&self.cloud_state), input);
        if let Some(hit) = lock_or_recover(&self.memo).cloud.hit(&key) {
            return hit;
        }
        let (key, built) = {
            let archetypes = read_or_recover(&self.archetypes);
            let state = read_or_recover(&self.cloud_state);
            (
                self.cloud_shard_key(&state, input),
                build_cloud_value(&state, input, &archetypes),
            )
        };
        lock_or_recover(&self.memo).cloud.store(&key, built)
    }

    /// 单测用：只给开关（段位 / 时间切片留空）。
    #[cfg(test)]
    pub(crate) fn cloud_shard_enabled(&self, enabled: bool) -> crate::state::ShardValue {
        self.cloud_shard(&CloudShardInput {
            enabled,
            ..CloudShardInput::default()
        })
    }

    /// [`Stores::cloud_shard`] 的记忆化键（`build_cloud_value` 读到的全部输入，含两项切片设置，C2-05）。
    fn cloud_shard_key(&self, state: &CloudState, input: &CloudShardInput) -> String {
        let archetypes_len = state.archetypes.as_ref().map_or(0, IndexMap::len);
        format!(
            "{}|{:?}|{:?}|{}|{}|{archetypes_len}|{:?}|{:?}|{}|{}|{:?}|{}|{}",
            input.enabled,
            input.constructed_rank,
            input.constructed_time,
            state.degraded,
            self.revisions.cloud_generation.load(Ordering::Relaxed),
            state.stats_fetched_at,
            state.stats_updated_at,
            state.constructed_loaded,
            state.constructed_format,
            state.upstream_constructed_patch,
            state.arena_class_normal.as_ref().map_or(0, IndexMap::len),
            state.arena_class_ug.as_ref().map_or(0, IndexMap::len),
        )
    }

    /* ─────────────────── 竞技场轮次视图 ─────────────────── */

    /// `get-arena-runs` 的完整载荷（TS `arenaRunsView` + IPC 层的赛季窗口与倒序）。
    ///
    /// 每行：`ArenaRun` 的全部字段 + `heroName` / `picks`（**每抓评分**）/ `wins` / `losses` /
    /// `score` / `statsMode` / `statsContext` / `refCards`（**参考榜**，只给进行中的轮次）。
    /// 与 `hs.arenaSeason` 共用同一次计算（[`Stores::arena_season`]）。
    ///
    /// 载荷要交给渲染层，这里是唯一一处复制轮次行：先按引用筛赛季、排倒序，再只克隆可见的那些。
    #[must_use]
    pub fn arena_runs_payload(&self, cloud_enabled: bool) -> Value {
        let view = self.arena_runs_view(cloud_enabled);
        let refs: Vec<&Value> = view.rows.iter().map(|r| &**r).collect();
        let visible = hm_data::arena::season::arena_runs_in_season(
            &refs,
            view.season.start_ts,
            &|r: &&Value| r["startTs"].as_i64().unwrap_or(0),
        );
        let newest_first = hm_data::arena::runs::arena_runs_newest_first(&visible);
        let mut rows: Vec<Value> = newest_first.into_iter().cloned().collect();
        attach_arena_high_win_ranks(&mut rows);
        Value::Array(rows)
    }

    /// `hs.arenaSeason` / `hs.arenaRunsTotal`（与 [`Stores::arena_runs_payload`] 同一份记忆化）。
    ///
    /// 每帧都调（[`crate::app::DataPlane::collect`]）：命中时只克隆赛季摘要这一个小对象、
    /// 读一次行数，不碰轮次行（C1-04）。
    #[must_use]
    pub fn arena_season(&self, cloud_enabled: bool) -> (hm_core::types::ArenaSeasonVM, i64) {
        let view = self.arena_runs_view(cloud_enabled);
        (view.season_vm.clone(), view.rows.len() as i64)
    }

    /// `hs.arenaRedraft`（WP-4D，F1-06 b）：进行中轮次处于重抽时的整副排序。
    ///
    /// 每帧都调：不在重抽中时只取一次竞技场锁就返回（绝大多数帧），在重抽中时与
    /// [`Stores::arena_season`] 共用同一份记忆化（命中即克隆这一小份）。
    #[must_use]
    pub fn arena_redraft(&self, cloud_enabled: bool) -> Option<hm_core::types::ArenaRedraftVM> {
        let redrafting = self.with_arena(|a| {
            a.current()
                .is_some_and(|r| r.done != Some(true) && r.redrafting == Some(true))
        });
        if !redrafting {
            return None;
        }
        self.arena_runs_view(cloud_enabled).redraft.clone()
    }

    /// 本帧内存三选一 + 礼包子卡记进本机「传说 → 组卡」表（WP-4D，F1-06 c）。
    ///
    /// 偏移失准（`offsetsSuspect`）的帧不学：那时读到的候选可能是垃圾串拼出的合法形状。
    /// 返回表是否有变化；表只在对局里给对手提示用，调用方**不必**为它广播。
    pub fn learn_arena_packages(&self, mem: &hm_core::types::MemReaderVM) -> bool {
        if mem.offsets_suspect == Some(true) {
            return false;
        }
        let (Some(choices), Some(packages)) =
            (mem.arena_choices.as_deref(), mem.arena_packages.as_deref())
        else {
            return false;
        };
        if choices.len() != 3 || packages.len() != 3 || packages.iter().all(Vec::is_empty) {
            return false;
        }
        self.with_arena(|a| a.learn_packages(choices, packages))
    }

    /// 本机「传说 → 组卡」表的查表索引（WP-4D；每帧一次，`Arc` 克隆）。
    #[must_use]
    pub fn arena_package_index(&self) -> Arc<hm_data::arena::packages::ArenaPackageIndex> {
        self.with_arena(|a| a.package_index())
    }

    /// 竞技场打分共用的卡库指纹（语言 / 张数 / 状态）。
    fn arena_cards_token(&self) -> String {
        self.with_cards(|db| format!("{}:{}:{:?}", db.locale, db.count(), db.status))
    }

    /// 竞技场打分共用的云表指纹 + 版本起点。
    ///
    /// 另带云数据代际（IR2-H-01）：逐轮评分缓存与三选一记忆化都据此整份作废——表的行数没变、
    /// 内容换了（12 h 周期刷新）也要重算。代际**先于**读表取：并发重配时最坏是按旧代际存了新数据，
    /// 下一次比键不中、重建一次。
    fn arena_cloud_token(&self, cloud_enabled: bool) -> (String, Option<i64>) {
        let generation = self.revisions.cloud_generation.load(Ordering::Relaxed);
        let state = read_or_recover(&self.cloud_state);
        (
            format!(
                "{cloud_enabled}|{generation}|{}|{}|{}|{}|{}|{}",
                state.arena_cards.as_ref().map_or(0, IndexMap::len),
                state.arena_ug_cards.as_ref().map_or(0, IndexMap::len),
                state.arena_class_normal.as_ref().map_or(0, IndexMap::len),
                state.arena_class_ug.as_ref().map_or(0, IndexMap::len),
                state.arena_by_class_normal.len(),
                state.arena_by_class_ug.len(),
            ),
            state.arena_patch_start_ms,
        )
    }

    /// 轮次行 + 赛季摘要。按 `arenaRevision | 竞技场局版本号 | 卡库指纹 | 云表指纹 | 赛季起点`
    /// 记忆化，存 `Arc`（C1-04）：键没变时返回同一份，不重建、不深拷贝。
    ///
    /// IR2-H-01：键里原先是 `matchesRevision`——任何模式落库都整份重建（≤500 轮逐抓重评分，
    /// C1-04 自测 108–303 ms），而且就在广播锁内。现在：① 键换成竞技场局版本号，天梯 / 战棋落库不作废；
    /// ② 未命中时逐轮按内容指纹复用上一次的行（[`Stores::build_arena_run_rows`]），选秀每抓一张只重算
    /// 当前轮；③ 版本号跳变后由持久化线程 / 帧装配在**广播锁外**先建好（[`Stores::prewarm_frame_memos`]），
    /// 锁内只取现成的 `Arc`。
    ///
    /// 锁序（A2-04 = C1-02）：`memo` 只做查 / 存，构建在锁外——旧实现持着 `memo` 跑
    /// [`Stores::build_arena_run_rows`]（里头要 `arena` / `matches` / `cards` / `cloud_state`），
    /// 与 [`Stores::cloud_shard`] 反序成环；每局结束那次 100–300 ms 的重建期间所有分片也都排在 `memo` 上。
    pub(crate) fn arena_runs_view(&self, cloud_enabled: bool) -> Arc<ArenaRunsView> {
        use hm_data::arena::season as season_mod;
        let now = Clock::System.now_ms();
        let cards_token = self.arena_cards_token();
        let (cloud_token, patch_start) = self.arena_cloud_token(cloud_enabled);
        let season_start =
            season_mod::arena_season_start_ts(season_mod::arena_season_clock(now), patch_start);
        let row_token = format!("{cards_token}|{cloud_token}");
        let key = format!(
            "{}|{}|{row_token}|{season_start}",
            self.arena_revision(),
            self.arena_matches_revision(),
        );
        let prev_rows = {
            let memo = lock_or_recover(&self.memo);
            if let Some((cached, view)) = memo.arena_runs.as_ref() {
                if cached == &key {
                    return Arc::clone(view);
                }
            }
            memo.arena_rows.clone()
        };
        // 未命中：锁外构建（逐轮复用上一次的评分，只重算变了的轮）
        let built_rows = self.build_arena_run_rows(cloud_enabled, &row_token, prev_rows.as_deref());
        let season_rows: Vec<season_mod::ArenaSeasonRow> = built_rows
            .rows
            .iter()
            .map(|r| arena_season_row_of(r))
            .collect();
        let season = season_mod::arena_season_recap(&season_rows, season_start);
        let ArenaRowsBuilt {
            rows,
            redraft,
            cache,
            scored,
        } = built_rows;
        let built = Arc::new(ArenaRunsView {
            season_vm: arena_season_vm(&season),
            season,
            rows,
            redraft,
        });
        let mut memo = lock_or_recover(&self.memo);
        // 两条线程同时未命中时，同键先存上的那份为准（与 [`Memo::store`] 同口径）
        if let Some((cached, view)) = memo.arena_runs.as_ref() {
            if cached == &key {
                return Arc::clone(view);
            }
        }
        if under_broadcast_lock() {
            memo.arena_runs_builds_locked += 1;
        }
        memo.arena_runs = Some((key, Arc::clone(&built)));
        memo.arena_rows = Some(Arc::new(cache));
        memo.arena_runs_builds += 1;
        memo.arena_rows_scored += scored as u64;
        built
    }

    /// 轮次视图实际重建过几次（回归测试用：连续两帧不应重建）。
    #[cfg(test)]
    pub(crate) fn arena_runs_builds(&self) -> u64 {
        lock_or_recover(&self.memo).arena_runs_builds
    }

    /// 逐轮真正重算过的轮数累计（IR2-H-01 回归：选秀每抓一张只加 1）。
    #[cfg(test)]
    pub(crate) fn arena_rows_scored(&self) -> u64 {
        lock_or_recover(&self.memo).arena_rows_scored
    }

    /// 持着广播锁时发生的轮次视图重建次数（IR2-H-01 回归：预热之后应为 0）。
    #[cfg(test)]
    pub(crate) fn arena_runs_builds_locked(&self) -> u64 {
        lock_or_recover(&self.memo).arena_runs_builds_locked
    }

    /// 版本号跳变之后把两份按版本号记忆化的重视图建好（IR2-H-01 / H-06）：竞技场轮次视图、查表面。
    ///
    /// 在**广播锁外**调——持久化线程落库之后、[`crate::app::serial_frame`] 取广播锁之前各调一次；
    /// 命中时只是比一次键（微秒级）。锁内的 [`crate::app::DataPlane::collect`] 随后只取现成的 `Arc`。
    pub fn prewarm_frame_memos(&self, cloud_enabled: bool) {
        let _ = self.arena_runs_view(cloud_enabled);
        let _ = self.state_lookups();
    }

    /// 各轮（`runs` 须已按开始时间排好）在**活动集**里现算的 W/L 记账，与 `runs` 等长。
    ///
    /// 锁内只投影竞技场局的四列（IR-C-15，B4-02 同类漏网）：旧实现 `list()` 深拷贝整个活动集
    /// （含出牌 / 时间轴，2000 条约 12 MB），任何模式落库后的下一帧都在 matches 锁内复制一次。
    /// 归轮是开局码指纹优先（D3 / CR-23），时间窗只兜底。
    fn arena_run_records(
        &self,
        runs: &[hm_core::types::ArenaRun],
    ) -> Vec<hm_data::arena::runs::ArenaRunRecord> {
        self.arena_run_records_with(runs, None).0
    }

    /// [`Stores::arena_run_records`] 的本体：`prev_fingerprints` 是上一次构建算过的开局码指纹
    /// （IR2-H-01：跨构建复用），返回值另带本次用到的码 → 指纹，供下一次构建复用。
    fn arena_run_records_with(
        &self,
        runs: &[hm_core::types::ArenaRun],
        prev_fingerprints: Option<&std::collections::HashMap<String, Option<String>>>,
    ) -> (
        Vec<hm_data::arena::runs::ArenaRunRecord>,
        std::collections::HashMap<String, Option<String>>,
    ) {
        use hm_data::arena::runs as runs_mod;
        /// 归轮要的四列（IR-C-15）。
        struct ArenaMatchRow {
            ts: i64,
            game_type: Option<String>,
            result: String,
            deck_code: Option<String>,
        }
        let rows: Vec<ArenaMatchRow> = self.with_matches(|m| {
            m.records()
                .iter()
                .filter(|r| runs_mod::is_arena_match_game_type(r.game_type.as_deref()))
                .map(|r| ArenaMatchRow {
                    ts: r.ts,
                    game_type: r.game_type.clone(),
                    result: r.result.clone(),
                    deck_code: r.deck_code.clone(),
                })
                .collect()
        });
        let refs: Vec<runs_mod::ArenaMatchRef<'_>> = rows
            .iter()
            .map(|r| runs_mod::ArenaMatchRef {
                ts: r.ts,
                game_type: r.game_type.as_deref(),
                result: r.result.as_str(),
                deck_code: r.deck_code.as_deref(),
            })
            .collect();
        // D3：开局码指纹优先归轮（CR-23），时间窗只兜底。同一串码在轮次表与战绩里反复出现：
        // 本次构建内按码记忆化，并沿用上一次构建算过的（IR2-H-01）
        let fp_memo: std::cell::RefCell<std::collections::HashMap<String, Option<String>>> =
            std::cell::RefCell::default();
        let fingerprint_of = |code: &str| -> Option<String> {
            if let Some(hit) = fp_memo.borrow().get(code) {
                return hit.clone();
            }
            let fp = match prev_fingerprints.and_then(|p| p.get(code)) {
                Some(hit) => hit.clone(),
                None => hm_core::deckstring::deck_list_fingerprint(Some(code)),
            };
            fp_memo.borrow_mut().insert(code.to_string(), fp.clone());
            fp
        };
        let records: Vec<hm_data::arena::runs::ArenaRunRecord> =
            runs_mod::group_arena_matches_by_run(runs, &refs, Some(&fingerprint_of))
                .iter()
                .zip(runs)
                .map(|(window, run)| runs_mod::arena_run_record_from_matches(run.mode, window))
                .collect();
        (records, fp_memo.into_inner())
    }

    /// 竞技场对局落库后把各轮的胜负固化进轮次（IR2-I-05）。返回是否改了任何一轮。
    ///
    /// 竞技场页的 W/L 原先只从活动集（最近 2000 局、各模式合计）现算，轮次本身不存胜负；轮次保留
    /// 500 轮，较早轮次的对局滚进归档后就显示 0-0、赛制被重判为普通竞技场。每局竞技场落库时对局都
    /// 还在活动集里，此刻现算的就是完整战绩：按 [`hm_data::arena::runs::arena_run_tally_update`]
    /// 「只增不减」写入 `ArenaRun.tally`，取数时与现算取局数多的一份。
    ///
    /// 锁序：先 `arena`（取轮次快照）后 `matches`（投影），各自取完即放，再回 `arena` 逐轮写，
    /// 不嵌套持锁。
    ///
    /// 与「清除全部战绩」的交错（NEW-core-data-01）：三段取锁之间没有串行，清除可以落在「取完投影」与
    /// 「回 `arena` 写」之间——此时投影是清除前的全量战绩，轮次快照已被清零（`None`），按「只增不减」
    /// 会把清除前的分账原样写回，战绩已空、竞技场页却仍是原 W-L（裁决 I-05 被悄悄抵消）。修法是代次校验：
    /// 取投影**之前**记下 [`Stores::matches_clear_epoch`]，写入时在 `arena` 锁内核对，变了整批作废。
    /// 清除在同一段 `arena` 锁里「加代次 + 清零」，所以只有两种结局：写在清零之前（随后被清掉），或写入时
    /// 看得见新代次（作废）。若首次读到的已是新代次，清除的 `clear_all` 必然先于本次投影，投影就是清除后的。
    /// 作废偶尔会连带丢掉一次合法的更新（投影恰好取在清除之后、代次却读在之前）：取数口径与现算取大，
    /// 下一局竞技场落库会补写，不丢数据。
    fn settle_arena_run_tallies(&self) -> bool {
        use hm_data::arena::runs as runs_mod;
        // 先记代次、再取轮次与投影，顺序不能反（见上）
        let epoch = self.matches_clear_epoch.load(Ordering::SeqCst);
        let runs = self.with_arena(|a| runs_mod::sort_arena_runs_chronologically(a.list()));
        if runs.is_empty() {
            return false;
        }
        let records = self.arena_run_records(&runs);
        let updates: Vec<(String, hm_core::types::ArenaRunTally)> = runs
            .iter()
            .zip(&records)
            .filter_map(|(run, record)| {
                runs_mod::arena_run_tally_update(run.tally.as_ref(), record)
                    .map(|tally| (run.id.clone(), tally))
            })
            .collect();
        if updates.is_empty() {
            return false;
        }
        #[cfg(test)]
        tally_settle_probe::note();
        let pending = updates.len();
        // 代次核对与写入在同一段 `arena` 锁内（清除的「加代次 + 清零」也在一段 `arena` 锁内）
        let written = self.with_arena(|a| {
            if self.matches_clear_epoch.load(Ordering::SeqCst) != epoch {
                return None;
            }
            Some(updates.into_iter().fold(false, |changed, (id, tally)| {
                a.set_run_tally(&id, tally) || changed
            }))
        });
        written.unwrap_or_else(|| {
            tracing::info!(
                "[arena] 取投影之后战绩被清除：本次 {pending} 轮胜负固化作废（不写回清除前的分账）"
            );
            false
        })
    }

    /// 轮次行 + 重抽整副排序（WP-4D：进行中轮次处于重抽时，与该行同一份统计表口径）。
    ///
    /// 增量（IR2-H-01）：每轮按「本轮内容 + 归属到它的竞技场局 W-L / 模式」取指纹；`token`（卡库 +
    /// 云表指纹）与上一次构建相同时逐轮比对，只重算指纹变了的轮——选秀每抓一张只动当前轮，其余轮
    /// 直接复用上一次的行（`Arc`，不深拷贝）。开局码指纹同样跨构建复用。
    fn build_arena_run_rows(
        &self,
        cloud_enabled: bool,
        token: &str,
        prev: Option<&ArenaRowCache>,
    ) -> ArenaRowsBuilt {
        use hm_data::arena::runs as runs_mod;
        let prev = prev.filter(|p| p.token == token);
        let runs = self.with_arena(|a| runs_mod::sort_arena_runs_chronologically(a.list()));
        if runs.is_empty() {
            return ArenaRowsBuilt::empty(token);
        }
        let (computed, fingerprints) =
            self.arena_run_records_with(&runs, prev.map(|p| &p.fingerprints));
        // 逐轮指纹：命中上一次的直接复用，没命中的记下来一次性重算
        let mut slots: Vec<Option<ArenaRowEntry>> = Vec::with_capacity(runs.len());
        let mut misses: Vec<(usize, u64, runs_mod::ArenaRunRecord)> = Vec::new();
        for (i, (run, computed)) in runs.iter().zip(computed).enumerate() {
            // IR2-I-05：活动集滚动归档后现算会变少甚至 0-0，与固化快照取局数多的一份
            let record =
                runs_mod::arena_run_record_with_tally(run.mode, computed, run.tally.as_ref());
            let hash = arena_run_content_hash(run, &record);
            match prev
                .and_then(|p| p.rows.get(&run.id))
                .filter(|e| e.hash == hash)
            {
                Some(hit) => slots.push(Some(hit.clone())),
                None => {
                    slots.push(None);
                    misses.push((i, hash, record));
                }
            }
        }
        let scored = misses.len();
        if !misses.is_empty() {
            // 锁序（A2-04 = C1-02）：先 `cards` 后 `cloud_state`，与 `build_arena_offer` 同向。
            // 旧实现反过来取，两边各遇一个排队写者（卡库提交 / 每帧的 cloud_state 写）即四方死锁
            let cards = self.cards_read();
            let state = read_or_recover(&self.cloud_state);
            let normal = arena_stat_bundle(&state, cloud_enabled, false);
            let underground = arena_stat_bundle(&state, cloud_enabled, true);
            let ctx = ArenaRowCtx {
                cards: &cards,
                state: &state,
                cloud_enabled,
                normal: &normal,
                underground: &underground,
            };
            for (i, hash, record) in misses {
                let (row, redraft) = arena_run_row(&ctx, &runs[i], &record);
                slots[i] = Some(ArenaRowEntry {
                    hash,
                    row: Arc::new(row),
                    redraft,
                });
            }
        }
        let mut out = Vec::with_capacity(runs.len());
        let mut redraft: Option<hm_core::types::ArenaRedraftVM> = None;
        let mut entries: std::collections::HashMap<String, ArenaRowEntry> =
            std::collections::HashMap::with_capacity(runs.len());
        for (run, slot) in runs.iter().zip(slots) {
            let Some(entry) = slot else { continue };
            if entry.redraft.is_some() {
                redraft.clone_from(&entry.redraft);
            }
            out.push(Arc::clone(&entry.row));
            entries.insert(run.id.clone(), entry);
        }
        ArenaRowsBuilt {
            rows: out,
            redraft,
            cache: ArenaRowCache {
                token: token.to_string(),
                rows: entries,
                fingerprints,
            },
            scored,
        }
    }

    /* ─────────────────── 竞技场三选一（直播） ─────────────────── */

    /// `hs.arenaOffer` 与 `get-arena-runs` 行上的 `offer`（TS `buildArenaOffer`）。
    ///
    /// **纯计算，不出网**（M-12）：职业云表缺失时的拉取归
    /// [`ensure_arena_class_stats`]，`buildState` 的调用栈里不许有网络副作用。
    ///
    /// 候选来自内存侧车（`hs.memReader` 的 `arenaChoices` / `arenaPackages` /
    /// `arenaPackagePopup`），由调用方从 [`crate::engine::Engine::mem_reader`] 取来。
    pub fn build_arena_offer(
        &self,
        input: &ArenaOfferInput,
        cloud_enabled: bool,
    ) -> Option<hm_core::types::ArenaOfferVM> {
        use hm_data::arena_pick_score as score_mod;
        let has_memory_draft = input.choices.as_ref().is_some_and(|c| !c.is_empty())
            || input.package_popup.as_ref().is_some_and(|p| !p.is_empty());
        let (live, draft_mode) =
            self.with_arena(|a| (a.live_offer().cloned(), a.draft_mode().map(str::to_owned)));
        // 既没有本帧候选、也没有可回放的上一帧：`resolve_arena_live_offer` 必回 `None`，
        // 不值得为它打一轮分（这条路每帧都走）。
        if !has_memory_draft && live.is_none() {
            return None;
        }
        let run = self.with_arena(|a| a.current().cloned());
        // 记忆化（IR2-H-04）：侧车 200 ms 一采、悬停 / 翻看都推帧，而同一组候选 + 同一轮 + 同一份
        // 卡库 / 云表的评分每帧都一样——旧实现每帧深拷贝两份职业分表再对同一组候选重打分
        let key = self.arena_offer_key(input, run.as_ref(), cloud_enabled);
        let cached = {
            let memo = lock_or_recover(&self.memo);
            memo.arena_offer
                .as_ref()
                .filter(|(k, _)| *k == key)
                .map(|(_, v)| v.clone())
        };
        let computed = match cached {
            Some(hit) => hit,
            None => {
                let built = self.score_arena_offer(input, run.as_ref(), cloud_enabled);
                let mut memo = lock_or_recover(&self.memo);
                memo.arena_offer = Some((key, built.clone()));
                memo.arena_offer_builds += 1;
                built
            }
        };
        let offer = score_mod::resolve_arena_live_offer(
            computed.as_ref(),
            live.as_ref(),
            has_memory_draft,
            input.scene.as_deref(),
            draft_mode.as_deref(),
        );
        self.with_arena(|a| a.set_live_offer(offer.clone()));
        offer
    }

    /// 三选一真正重新打分的次数（IR2-H-04 回归）。
    #[cfg(test)]
    pub(crate) fn arena_offer_builds(&self) -> u64 {
        lock_or_recover(&self.memo).arena_offer_builds
    }

    /// 三选一评分的记忆化键：候选 / 礼包 / 弹层 + 当前轮内容的指纹 + 卡库 / 云表指纹（IR2-H-04）。
    fn arena_offer_key(
        &self,
        input: &ArenaOfferInput,
        run: Option<&hm_core::types::ArenaRun>,
        cloud_enabled: bool,
    ) -> String {
        use std::hash::Hasher as _;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        hash_serialized(
            &mut h,
            &(&input.choices, &input.packages, &input.package_popup),
        );
        hash_serialized(&mut h, &run);
        let (cloud_token, _) = self.arena_cloud_token(cloud_enabled);
        format!(
            "{:016x}|{}|{cloud_token}",
            h.finish(),
            self.arena_cards_token()
        )
    }

    /// 三选一打分本体（纯计算、不出网；锁序 `cards` → `cloud_state`）。
    fn score_arena_offer(
        &self,
        input: &ArenaOfferInput,
        run: Option<&hm_core::types::ArenaRun>,
        cloud_enabled: bool,
    ) -> Option<hm_core::types::ArenaOfferVM> {
        use hm_data::arena_pick_score as score_mod;
        let active = hm_data::arena::live::arena_active_draft_run(run);
        // 锁序：`cards` → `cloud_state`（见模块头锁序表）
        let cards = self.cards_read();
        let hero_class = score_mod::arena_hero_card_class(
            active.and_then(|r| r.hero_card_id.as_deref()),
            |id: &str| cards.get(id).and_then(|c| c.card_class.clone()),
        );
        let state = read_or_recover(&self.cloud_state);
        let empty: ArenaClassTable = IndexMap::new();
        let normal_bundle = arena_stat_bundle(&state, cloud_enabled, false);
        let ug_bundle = arena_stat_bundle(&state, cloud_enabled, true);
        let stats_mode = run.and_then(|r| r.mode).map(|m| match m {
            hm_core::types::ArenaMode::Underground => score_mod::ArenaStatsMode::Underground,
            hm_core::types::ArenaMode::Normal => score_mod::ArenaStatsMode::Normal,
        });
        let picked = score_mod::pick_arena_stat_bundle(
            stats_mode,
            hero_class.as_deref(),
            &normal_bundle,
            &ug_bundle,
            true,
        );
        let stats = picked.map.unwrap_or(&empty);
        // 职业分表命中时再带一份 global 做回落（TS `globalStats`）
        let global_stats = match picked.stats_context.as_deref() {
            Some(ctx) if ctx != "global" => match picked.stats_mode {
                Some(score_mod::ArenaStatsMode::Underground) => ug_bundle.global,
                _ => normal_bundle.global,
            },
            _ => None,
        };
        let class_wr = arena_class_wr(
            &state,
            cloud_enabled,
            picked.stats_mode,
            hero_class.as_deref(),
        );
        // 三选一的卡组修正看的是牌库里真有的牌：「组卡时并入牌库」类备牌区按份数算进去（IR2-I-08）
        let picked_ids = active.map_or_else(Vec::new, |r| {
            let deck = arena_run_effective_deck(r);
            hm_data::arena::live::arena_live_deck_card_ids(&r.picks, deck.as_deref())
        });
        let score = |ids: &[String]| {
            score_mod::score_arena_offer(&score_mod::ScoreArenaOfferInput {
                card_ids: ids,
                picked_card_ids: &picked_ids,
                stats,
                global_stats,
                class_winrate: class_wr,
                lookup: &|id: &str| arena_lookup_card(&cards, id),
                root_of: Some(&|id: &str| Some(cards.get_root_card_id(id))),
                related_ids_of: Some(&|id: &str| cards.firestone_related_ids(id).to_vec()),
            })
        };
        let offer_vm = |list: Vec<hm_core::types::ArenaOfferCard>| {
            Some(hm_core::types::ArenaOfferVM {
                cards: list,
                source: hm_core::types::ArenaOfferSource::Memory,
                stats_mode: picked.stats_mode.map(arena_stats_mode_vm),
                // `global` / 职业键（`mage` …）→ 契约枚举；不认识的键不下发（与缺省同义）
                stats_context: picked
                    .stats_context
                    .clone()
                    .and_then(|ctx| serde_json::from_value(Value::from(ctx)).ok()),
                class_wr,
            })
        };

        let has_cards = cards.count() > 0;
        match input.choices.as_ref().filter(|c| c.len() == 3) {
            // 只有礼包弹层：整列都按「子卡」下发，不推荐任何一张
            None => input
                .package_popup
                .as_ref()
                .filter(|p| !p.is_empty() && has_cards)
                .and_then(|popup| {
                    let list = score(popup)
                        .into_iter()
                        .map(|mut c| {
                            c.recommended = Some(false);
                            c.is_package_card = Some(true);
                            c
                        })
                        .collect();
                    offer_vm(list)
                }),
            Some(choices) if has_cards => {
                let parents = score(choices);
                let mut list = score_mod::flatten_arena_offer_with_packages(
                    parents,
                    input.packages.as_deref(),
                    &|child_id: &str| {
                        score(std::slice::from_ref(&child_id.to_string()))
                            .into_iter()
                            .next()
                            .unwrap_or_else(|| hm_core::types::ArenaOfferCard {
                                card_id: child_id.to_string(),
                                name: child_id.to_string(),
                                cost: 0,
                                ..hm_core::types::ArenaOfferCard::default()
                            })
                    },
                );
                // 弹层里多出来的子卡补在末尾（TS 的 popup 补齐段）
                if let Some(popup) = input.package_popup.as_ref() {
                    let mut seen: indexmap::IndexSet<String> =
                        list.iter().map(|c| c.card_id.clone()).collect();
                    for id in popup {
                        if !seen.insert(id.clone()) {
                            continue;
                        }
                        let mut row = score(std::slice::from_ref(id))
                            .into_iter()
                            .next()
                            .unwrap_or_else(|| hm_core::types::ArenaOfferCard {
                                card_id: id.clone(),
                                name: id.clone(),
                                cost: 0,
                                ..hm_core::types::ArenaOfferCard::default()
                            });
                        row.recommended = Some(false);
                        row.is_package_card = Some(true);
                        list.push(row);
                    }
                }
                // 传说组整组分（WP-4D，F1-06 a）：父卡挂整组均分 / 最低分，推荐按整组分
                score_mod::apply_arena_package_scores(&mut list);
                offer_vm(list)
            }
            Some(_) => None,
        }
    }

    /* ─────────────────── 清除战绩 ─────────────────── */

    /// `clear-matches` 的事务体（TS `runClearMatchesAfterFlush` + `runClearMatches`）。
    ///
    /// 顺序：冲刷重试队列 → 标准备份包（唯一的用户可见备份，IR2-I-06）→ `clear_all`（含 journal 回滚）
    /// → 丢弃内存挂起队列 → 抬 `matchesRevision` / `arenaRevision`。
    #[must_use]
    pub fn clear_matches(&self) -> hm_data::matches::clear::ClearMatchesResult {
        use hm_data::matches::clear as clear_mod;
        let now = Clock::System.now_ms();
        let file = self.paths.matches.clone();
        let result = clear_mod::run_clear_matches_after_flush(
            || {
                self.persist_queue();
                let spill_error = lock_or_recover(&self.queue).spill_error.clone();
                let quality_ok = self.flush_quality().0;
                // IR2-I-05：竞技场轮次档随清除前备份包一起留底（撤销时恢复轮次胜负），先落盘；
                // 写不成不阻断清除，包里是盘上现有的那份（拒写是保护盘上原文件，不算失败，同 B4-10）
                if !self.flush_arena() && !self.with_arena(|a| a.write_blocked()) {
                    tracing::warn!("[matches] 清除前竞技场轮次档落盘失败，备份包里是盘上的旧版");
                }
                Ok(clear_mod::PersistFlushView {
                    ok: spill_error.is_none(),
                    spill_error,
                    quality_ok,
                })
            },
            || {
                // F2-13：先写一份标准备份包（「从备份恢复」认得出、toast 能一键撤销）；
                // 写不出即按「备份失败」放弃（Q1：先备份、失败即放弃）
                let undo = match self.write_pre_clear_backup(now) {
                    Ok(dir) => {
                        // IR-C-17：清除前备份包只留最近几份
                        let pruned = hm_data::fs::backup::prune_pre_clear_backups(
                            &self.paths.user_data,
                            hm_data::fs::backup::PRE_CLEAR_BACKUP_KEEP,
                        );
                        if !pruned.is_empty() {
                            tracing::info!("[matches] 修剪旧的清除前备份 {} 份", pruned.len());
                        }
                        dir
                    }
                    Err(e) => {
                        tracing::warn!("[matches] 清除前备份失败，放弃清除：{e}");
                        let mut out = clear_mod::ClearMatchesResult::failed(
                            clear_mod::ClearMatchesError::Backup,
                        );
                        out.detail = Some(e.to_string());
                        return out;
                    }
                };
                // IR2-I-06：备份包就是唯一的用户可见备份——不再在 userData 根目录另写旧式快照 / WAL
                // 副本（永不修剪、且与「撤销」恢复的不是同一份），结果里的备份路径即此包
                let mut out = clear_mod::run_clear_matches(
                    &file,
                    now,
                    Some(undo.as_path()),
                    || {
                        // 标准备份包里已有归档与待重投队列：不再另存旧式副本（IR-C-17）
                        self.with_matches(|m| {
                            let cleared =
                                m.clear_all_with(hm_data::matches::ClearOptions { packaged: true });
                            if cleared.is_ok() {
                                // NEW-r8-data-integ-05：清空与加代次在同一段 `matches` 锁内——在途的重投批次
                                // 落库前在这把锁里核对代次，清除之后的不再落库（`deliver_match`）。下面
                                // `on_cleared` 在 `arena` 锁内还会再加一次（NEW-core-data-01），多加只会让
                                // 更多清除前取的批次作废，不影响那边的推理
                                self.matches_clear_epoch.fetch_add(1, Ordering::SeqCst);
                            }
                            cleared
                        })
                        .map_err(|e| e.to_string())
                    },
                    || {
                        {
                            let mut queue = lock_or_recover(&self.queue);
                            queue.pending.clear();
                            queue.failed.clear();
                        }
                        self.persist_queue();
                        // IR2-I-05（用户裁决）：轮次胜负固化快照一并清零——取数回到现算（活动集已空即
                        // 0-0）；撤销清除换回清除前备份包里的 arena.json，一并恢复。轮次行缓存的指纹含
                        // 整个 ArenaRun（含 tally）与现算 W-L，下面抬 arenaRevision 后逐轮重建。
                        // NEW-core-data-01：代次与清零在同一段 `arena` 锁内——落库线程若正拿着清除前的投影
                        // 做固化（settle_arena_run_tallies），回 `arena` 锁写入时必然看到新代次而作废
                        let tallies = self.with_arena(|a| {
                            self.matches_clear_epoch.fetch_add(1, Ordering::SeqCst);
                            a.clear_run_tallies()
                        });
                        if tallies > 0 {
                            tracing::info!(
                                "[matches] 清除战绩：{tallies} 个竞技场轮次的胜负一并清零"
                            );
                        }
                        self.bump_matches_revision();
                        // 竞技场 W/L、对手重逢、卡组战绩都派生自 matches
                        self.bump_arena_revision();
                    },
                );
                if out.ok {
                    out.undo_backup = Some(undo);
                }
                out
            },
        );
        // 诊断只在成功或 write 失败时附（cancel / backup / flush 原样返回）
        let attach = result.ok || result.error == Some(clear_mod::ClearMatchesError::Write);
        if !attach {
            return result;
        }
        let (steps, backups, detail) = self.with_matches(|m| {
            (
                m.last_clear_steps.clone(),
                m.last_clear_backups.clone(),
                m.last_clear_error.clone(),
            )
        });
        result.with_diagnostics(&steps, &backups, detail.as_deref())
    }

    /// 清除前的标准备份包（F2-13）：`backups/hearthmate-backup-<stamp>-pre-clear/`，只含战绩文件，
    /// 在 `matches` 锁内复制（与并发落库互斥）。
    fn write_pre_clear_backup(&self, now: i64) -> Result<PathBuf, hm_data::fs::FsError> {
        use hm_data::fs::backup as bk;
        let user_data = self.paths.user_data.clone();
        let (dir, _copied) = bk::publish_backup(
            &bk::backups_dir(&user_data),
            &user_data,
            env!("CARGO_PKG_VERSION"),
            &crate::logging::iso_ms(now),
            now,
            bk::PRE_CLEAR_BACKUP_SUFFIX,
            false,
            |staging| {
                let _matches = lock_or_recover(&self.matches);
                bk::backup_copy_user_data_files(&bk::PRE_CLEAR_BACKUP_FILES, &user_data, staging)
            },
        )?;
        Ok(dir)
    }

    /* ─────────────────── 收尾 ─────────────────── */

    /// 写盘防抖的一拍：脏了就落盘（TS 里是各 store 自己的 `persistDebounceMs` 定时器）。
    ///
    /// B4-11：写失败不再每拍（250 ms）重试——磁盘满 / 只读 / 被占用时那是每秒 4 次
    /// 「建临时文件 + fsync + rename 失败」直到退出。品质按 TS 口径 250 ms × 2ⁿ 退避、
    /// 连败 3 次（`persist_gave_up`）后停到下一次学习；竞技场按同一公式退避（上限 60 s，不放弃）。
    ///
    /// 退避从**这次写完**的时刻起算：原子写对 rename 的 EACCES 类错误自带 10 / 40 / 160 ms 重试
    /// （`hm_data::fs::atomic`），Windows 上 rename 撞目录 / 被占用正是 ERROR_ACCESS_DENIED——一次失败的写
    /// 本身就要 ≥ 210 ms，按写前时刻起算的 250 ms 退避写完就几乎到期，下一拍立刻再试，退避形同虚设。
    pub fn flush_dirty(&self) {
        self.flush_dirty_with(Clock::System.now_ms(), || Clock::System.now_ms());
    }

    /// [`Stores::flush_dirty`] 的可注入时刻版（测试用）：判到期与退避起点都用注入的 `now`。
    #[cfg(test)]
    pub(crate) fn flush_dirty_at(&self, now: i64) {
        self.flush_dirty_with(now, || now);
    }

    /// `now` 判到期 / 合并窗，`done_at()` 是失败后退避的起点（写完那一刻）。
    fn flush_dirty_with(&self, now: i64, done_at: impl Fn() -> i64) {
        if now >= self.flush_backoff.arena_next_at.load(Ordering::Relaxed) {
            if let Some(ok) = self.flush_arena_coalesced(now) {
                self.flush_backoff.note_arena(ok, done_at());
            }
        }
        if now >= self.flush_backoff.quality_next_at.load(Ordering::Relaxed) {
            let (dirty, gave_up) = self.with_quality(|q| (q.is_dirty(), q.persist_gave_up()));
            if dirty && !gave_up {
                let (ok, retries) = self.flush_quality();
                self.flush_backoff.note_quality(ok, retries, done_at());
            }
        }
    }

    /// 竞技场档案的一拍（IR2-H-03）：选秀进行中按 [`ARENA_DRAFT_FLUSH_COALESCE_MS`] 合并，其余时候
    /// 脏了就写。返回 `None` = 这一拍不写（干净 / 还在合并窗内）。
    fn flush_arena_coalesced(&self, now: i64) -> Option<bool> {
        let (dirty, drafting) = self.with_arena(|a| {
            (
                a.is_dirty(),
                a.draft_mode().is_some_and(|m| {
                    m == "DRAFTING" || m == hm_core::log::arena::ARENA_REDRAFTING_MODE
                }),
            )
        });
        let since = &self.flush_backoff.arena_dirty_since;
        if !dirty {
            since.store(0, Ordering::Relaxed);
            return None;
        }
        let first = match since.load(Ordering::Relaxed) {
            0 => {
                since.store(now, Ordering::Relaxed);
                now
            }
            at => at,
        };
        if drafting && now - first < ARENA_DRAFT_FLUSH_COALESCE_MS {
            return None;
        }
        let ok = self.flush_arena();
        if ok {
            since.store(0, Ordering::Relaxed);
        }
        Some(ok)
    }

    /// 竞技场档案落盘（IR2-H-03）：取落盘闸 → 短持 `arena` 结算缓冲、取轮次快照、冲刷「传说 → 组卡」
    /// 小表 → **锁外**写 `arena.json`（durable）→ 短持 `arena` 记账。旧实现整段在 `arena` 锁内，
    /// 写盘期间帧装配取 `arena` 锁的五处全排在后面。
    fn flush_arena(&self) -> bool {
        use hm_data::arena::store::ArenaFlushStep;
        let _io = lock_or_recover(&self.arena_io);
        let (step, packages_ok) = self.with_arena(|a| (a.begin_flush(), a.flush_packages()));
        let runs_ok = match step {
            ArenaFlushStep::Clean => true,
            ArenaFlushStep::Blocked => false,
            ArenaFlushStep::Write(job) => {
                #[cfg(test)]
                arena_io_probe::note();
                let result = job.write();
                self.with_arena(|a| a.finish_flush(job.rev(), result))
            }
        };
        runs_ok && packages_ok
    }

    /// 备份前的冲刷（TS `backup-data` 开头那一段，B4-10）：重试队列 spill、竞技场、品质
    /// 全部落盘，**任何一项失败即返回 `Err`**——否则备份包里是旧轮次 / 缺正在重试的战绩，
    /// 界面却报成功。与写盘退避无关：这里总是真写一次。
    ///
    /// IR-C-03：处于拒写态的存储（竞技场读失败 / 损坏没能留底；品质读失败 / 未来版本）视为
    /// 「无需写盘」——拒写是在保护盘上原文件，备份照常把原文件打进包。旧实现把它当写失败，
    /// 存储一变脏「备份」就恒失败，恰是最需要先手动备份的时候。真的写不出仍中止。
    ///
    /// # Errors
    /// spill 失败（原因原样带回）或竞技场 / 品质有脏数据却写不出。
    pub fn flush_for_backup(&self) -> Result<(), String> {
        self.persist_queue();
        if let Some(error) = lock_or_recover(&self.queue).spill_error.clone() {
            return Err(format!("pending-matches: {error}"));
        }
        // 经落盘闸（IR2-H-03）：与 flush 循环的锁外作业串行，旧作业不会晚于这一次落地
        if !self.flush_arena() && !self.with_arena(|a| a.write_blocked()) {
            return Err("arena flush failed".to_string());
        }
        if !self.flush_quality().0 && !self.with_quality(|q| q.write_blocked()) {
            return Err("quality flush failed".to_string());
        }
        Ok(())
    }

    /// 把备份白名单复制进 `dest`（B4-03）。
    ///
    /// 战绩的快照 + WAL + 待重投队列在 `matches` 锁内复制、卡组库的快照 + WAL 在 `deck_lib`
    /// 锁内复制——旧实现逐个 `fs::copy` 不持锁，与落库线程的 compact（快照重写 + WAL 清空）
    /// 交错时备份 = 旧快照 + 空 WAL，缺最多 99 局却报成功。归档只追加：锁内记下字节数，
    /// 锁外只复制这个前缀（与锁内那份 WAL 的 trim 记录一致）。
    ///
    /// `after_file` 在每个文件复制完之后调用（测试据此在两个文件之间插入落库）。
    ///
    /// # Errors
    /// 任一复制失败。
    pub(crate) fn backup_copy_into(
        &self,
        dest: &Path,
        after_file: &mut dyn FnMut(&str),
    ) -> Result<Vec<String>, hm_data::fs::FsError> {
        use hm_data::fs::backup::{
            backup_copy_user_data_files, backup_join, BACKUP_USER_DATA_FILES,
        };
        const MATCHES_GROUP: [&str; 3] =
            ["matches.json", "matches.json.wal", "pending-matches.json"];
        const ARCHIVE: &str = "matches.archive.jsonl";
        const DECKS_GROUP: [&str; 2] = ["decks.json", "decks.json.wal"];
        let user_data = self.paths.user_data.as_path();
        let mut copied: Vec<String> = Vec::new();
        let copy_one = |name: &str,
                        copied: &mut Vec<String>,
                        after: &mut dyn FnMut(&str)|
         -> Result<(), hm_data::fs::FsError> {
            copied.extend(backup_copy_user_data_files(&[name], user_data, dest)?);
            after(name);
            Ok(())
        };
        let archive_len = {
            let _matches = lock_or_recover(&self.matches);
            for name in MATCHES_GROUP {
                copy_one(name, &mut copied, after_file)?;
            }
            std::fs::metadata(user_data.join(ARCHIVE))
                .ok()
                .map(|m| m.len())
        };
        if let Some(len) = archive_len {
            let src = backup_join(user_data, ARCHIVE)?;
            let out = backup_join(dest, ARCHIVE)?;
            copy_prefix(&src, &out, len)?;
            copied.push(ARCHIVE.to_string());
            after_file(ARCHIVE);
        }
        {
            let _decks = lock_or_recover(&self.deck_lib);
            for name in DECKS_GROUP {
                copy_one(name, &mut copied, after_file)?;
            }
        }
        for name in BACKUP_USER_DATA_FILES {
            if MATCHES_GROUP.contains(&name) || DECKS_GROUP.contains(&name) || name == ARCHIVE {
                continue;
            }
            copy_one(name, &mut copied, after_file)?;
        }
        // manifest 的 files 与 TS 一样按白名单顺序
        copied.sort_by_key(|n| {
            BACKUP_USER_DATA_FILES
                .iter()
                .position(|w| w == n)
                .unwrap_or(usize::MAX)
        });
        Ok(copied)
    }

    /// 退出前的检查点：全部落盘。
    pub fn shutdown(&self) {
        {
            // 先等在途的锁外作业（IR2-H-03），再在锁内整份冲刷；闸在取 `queue` 之前放掉（锁序）
            let _io = lock_or_recover(&self.arena_io);
            self.with_arena(|a| {
                a.flush();
                a.dispose();
            });
        }
        let _ = self.flush_quality();
        self.persist_queue();
    }

    /// 品质档案落盘（C1-06）：取落盘闸 → 短持 `quality` 把档案序列化成作业 → **锁外**写盘
    /// （durable，含 fsync）→ 短持 `quality` 记账。返回 `(写成了没有, 连败次数)`。
    ///
    /// 此前整段 `with_quality(|q| q.flush())`：fsync 期间 Tracker 在 `Ctx` 锁内经 [`QualityBridge`]
    /// 学品质 / 读品质都要等这把锁（`Ctx` → `quality` 嵌套，学到品质后 250 ms 内再学一张即中招）。
    fn flush_quality(&self) -> (bool, u32) {
        use hm_data::quality::QualityFlushStep;
        let _io = lock_or_recover(&self.quality_io);
        let job = match self.with_quality(QualityStore::begin_flush) {
            QualityFlushStep::Clean => return (true, self.with_quality(|q| q.persist_retries())),
            QualityFlushStep::Blocked => {
                return (false, self.with_quality(|q| q.persist_retries()));
            }
            QualityFlushStep::Write(job) => job,
        };
        #[cfg(test)]
        quality_io_probe::note();
        let result = job.write();
        self.with_quality(|q| (q.finish_flush(job.rev(), result), q.persist_retries()))
    }
}

/// 测试探针（C1-06）：品质档案真正写盘的那一刻回调，测试据此断言「此刻不持 `quality` 锁」。
#[cfg(test)]
pub(crate) mod quality_io_probe {
    use std::cell::RefCell;

    thread_local! {
        static PROBE: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    }

    /// 在本线程装一个探针（`None` 卸下）。
    pub(crate) fn set(probe: Option<Box<dyn Fn()>>) {
        PROBE.with(|p| *p.borrow_mut() = probe);
    }

    pub(super) fn note() {
        PROBE.with(|p| {
            if let Some(f) = p.borrow().as_ref() {
                f();
            }
        });
    }
}

/// 测试探针（NEW-core-data-01）：[`Stores::settle_arena_run_tallies`] 取完活动集投影、算好要写的分账、
/// 回 `arena` 锁写入之前回调（此刻不持任何存储锁），测试在这里插入「清除全部战绩」，构造落库线程与清除
/// 线程的交错时序。
#[cfg(test)]
pub(crate) mod tally_settle_probe {
    use std::cell::RefCell;

    thread_local! {
        static PROBE: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    }

    /// 在本线程装一个探针（`None` 卸下）。
    pub(crate) fn set(probe: Option<Box<dyn Fn()>>) {
        PROBE.with(|p| *p.borrow_mut() = probe);
    }

    pub(super) fn note() {
        PROBE.with(|p| {
            if let Some(f) = p.borrow().as_ref() {
                f();
            }
        });
    }
}

/// 测试探针（NEW-r8-data-integ-05）：[`Stores::retry_pending_matches`] 取出批次之后、逐条投递之前回调（此刻
/// 不持任何存储锁），测试在这里插入「清除全部战绩」，构造重投批次与清除的交错时序。
#[cfg(test)]
pub(crate) mod retry_batch_probe {
    use std::cell::RefCell;

    thread_local! {
        static PROBE: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    }

    /// 在本线程装一个探针（`None` 卸下）。
    pub(crate) fn set(probe: Option<Box<dyn Fn()>>) {
        PROBE.with(|p| *p.borrow_mut() = probe);
    }

    pub(super) fn note() {
        PROBE.with(|p| {
            if let Some(f) = p.borrow().as_ref() {
                f();
            }
        });
    }
}

/// 测试探针（IR2-H-03）：`arena.json` 真正写盘的那一刻回调，测试据此计写盘次数、断言「此刻不持 `arena` 锁」。
#[cfg(test)]
pub(crate) mod arena_io_probe {
    use std::cell::RefCell;

    thread_local! {
        static PROBE: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    }

    /// 在本线程装一个探针（`None` 卸下）。
    pub(crate) fn set(probe: Option<Box<dyn Fn()>>) {
        PROBE.with(|p| *p.borrow_mut() = probe);
    }

    pub(super) fn note() {
        PROBE.with(|p| {
            if let Some(f) = p.borrow().as_ref() {
                f();
            }
        });
    }
}

/// 赛季摘要 → `HsVM.arenaSeason` 契约类型。
fn arena_season_vm(
    recap: &hm_data::arena::season::ArenaSeasonRecap,
) -> hm_core::types::ArenaSeasonVM {
    let mode_vm =
        |m: &hm_data::arena::season::ArenaSeasonModeRecap| hm_core::types::ArenaSeasonModeVM {
            games: m.games,
            wins: m.wins,
            losses: m.losses,
            avg_wins: m.avg_wins,
            high_wins: m.high_wins,
        };
    hm_core::types::ArenaSeasonVM {
        games: recap.games,
        wins: recap.wins,
        losses: recap.losses,
        avg_wins: recap.avg_wins,
        avg_score: recap.avg_score,
        high_wins: recap.high_wins,
        start_ts: recap.start_ts,
        normal: recap.normal.as_ref().map(mode_vm),
        underground: recap.underground.as_ref().map(mode_vm),
    }
}

/* ─────────────────── 竞技场轮次行：逐轮增量（IR2-H-01） ─────────────────── */

/// 一轮算好的行（逐轮缓存的一格）。
#[derive(Debug, Clone)]
struct ArenaRowEntry {
    /// [`arena_run_content_hash`]：本轮内容 + 归属战绩的 W-L / 模式
    hash: u64,
    row: Arc<Value>,
    /// 进行中且重抽时的整副排序（与该行同一份统计表口径）
    redraft: Option<hm_core::types::ArenaRedraftVM>,
}

/// 逐轮评分的增量缓存：随轮次视图一起存进 `memo`，下一次未命中时按轮复用。
#[derive(Debug, Default)]
struct ArenaRowCache {
    /// 卡库 + 云表指纹：变了整份作废（打分输入变了，每轮都要重算）
    token: String,
    /// 轮次 id → 那一轮的行
    rows: std::collections::HashMap<String, ArenaRowEntry>,
    /// 开局码 → 牌表指纹（只留本次构建用到的码，有界）
    fingerprints: std::collections::HashMap<String, Option<String>>,
}

/// [`Stores::build_arena_run_rows`] 的产物。
#[derive(Debug)]
struct ArenaRowsBuilt {
    /// 全部轮次行（时间正序）
    rows: Vec<Arc<Value>>,
    redraft: Option<hm_core::types::ArenaRedraftVM>,
    /// 下一次构建要复用的缓存
    cache: ArenaRowCache,
    /// 本次真正重算的轮数
    scored: usize,
}

impl ArenaRowsBuilt {
    fn empty(token: &str) -> Self {
        Self {
            rows: Vec::new(),
            redraft: None,
            cache: ArenaRowCache {
                token: token.to_string(),
                ..ArenaRowCache::default()
            },
            scored: 0,
        }
    }
}

/// 逐轮评分的共用输入（只给未命中缓存的那些轮用；持着 `cards` / `cloud_state` 两把读锁）。
struct ArenaRowCtx<'a> {
    cards: &'a CardsDb,
    state: &'a CloudState,
    cloud_enabled: bool,
    normal: &'a hm_data::arena_pick_score::ArenaStatBundle<'a, ArenaCardCloudStat>,
    underground: &'a hm_data::arena_pick_score::ArenaStatBundle<'a, ArenaCardCloudStat>,
}

/// 一个模式下的全职业表 + 职业分表（**借用**，IR2-H-01 / H-04：旧实现每帧 / 每次重建都把职业分表
/// 整张深拷贝两份）。云统计关着时两张都缺省。
fn arena_stat_bundle(
    state: &CloudState,
    cloud_enabled: bool,
    underground: bool,
) -> hm_data::arena_pick_score::ArenaStatBundle<'_, ArenaCardCloudStat> {
    let (global, by_class) = if underground {
        (state.arena_ug_cards.as_ref(), &state.arena_by_class_ug)
    } else {
        (state.arena_cards.as_ref(), &state.arena_by_class_normal)
    };
    hm_data::arena_pick_score::ArenaStatBundle {
        global: global.filter(|_| cloud_enabled),
        by_class: cloud_enabled.then_some(by_class),
    }
}

/// hm-data 的打分模式 → 契约枚举。
fn arena_stats_mode_vm(
    mode: hm_data::arena_pick_score::ArenaStatsMode,
) -> hm_core::types::ArenaStatsMode {
    match mode {
        hm_data::arena_pick_score::ArenaStatsMode::Underground => {
            hm_core::types::ArenaStatsMode::Underground
        }
        hm_data::arena_pick_score::ArenaStatsMode::Normal => hm_core::types::ArenaStatsMode::Normal,
    }
}

/// 职业总胜率（云统计开着、概览表里有该职业时）。
fn arena_class_wr(
    state: &CloudState,
    cloud_enabled: bool,
    stats_mode: Option<hm_data::arena_pick_score::ArenaStatsMode>,
    hero_class: Option<&str>,
) -> Option<f64> {
    if !cloud_enabled {
        return None;
    }
    let overview = match stats_mode {
        Some(hm_data::arena_pick_score::ArenaStatsMode::Underground) => {
            state.arena_class_ug.as_ref()
        }
        _ => state.arena_class_normal.as_ref(),
    };
    hm_data::cloud::parse::arena_class_winrate(overview, hero_class)
}

/// 轮次行（`get-arena-runs` 的一行）→ 赛季摘要 / 高胜名次的输入行：只取 `startTs` / `wins` / `losses` /
/// `done` / `score` / `format` 六个键（缺键按 0 / 否 / 普通）。
fn arena_season_row_of(r: &Value) -> hm_data::arena::season::ArenaSeasonRow {
    hm_data::arena::season::ArenaSeasonRow {
        start_ts: r["startTs"].as_i64().unwrap_or(0),
        wins: r["wins"].as_i64().unwrap_or(0),
        losses: r["losses"].as_i64().unwrap_or(0),
        done: r["done"].as_bool().unwrap_or(false),
        score: r.get("score").and_then(Value::as_f64),
        format: if r["format"] == "underground" {
            hm_core::types::ArenaMode::Underground
        } else {
            hm_core::types::ArenaMode::Normal
        },
    }
}

/// 「高胜场次」名次（WASM 批 1，[`hm_data::arena::season::arena_high_win_ranks`]；TS `appArena.ts` 在
/// 渲染层按 `arenaHighWinRuns` 筛、按胜场 / 套分排）：`rows` 是竞技场页的列表顺序（赛季内、新的在前），
/// 名次写进入选行的 `highWinRank`，未入选的行不写。
fn attach_arena_high_win_ranks(rows: &mut [Value]) {
    let season_rows: Vec<hm_data::arena::season::ArenaSeasonRow> =
        rows.iter().map(arena_season_row_of).collect();
    let ranks = hm_data::arena::season::arena_high_win_ranks(&season_rows);
    for (row, rank) in rows.iter_mut().zip(ranks) {
        if let (Some(rank), Value::Object(m)) = (rank, row) {
            m.insert("highWinRank".to_string(), Value::from(rank));
        }
    }
}

/// 一轮的展示 / 打分行 + （进行中且重抽时）整副重抽排序。
///
/// 每行：`ArenaRun` 的全部字段 + `heroName` / `picks`（**每抓评分**）/ `wins` / `losses` /
/// `format` / `score` / `statsMode` / `statsContext` / `refCards`（**参考榜**，只给进行中的轮次）。
fn arena_run_row(
    ctx: &ArenaRowCtx<'_>,
    run: &hm_core::types::ArenaRun,
    record: &hm_data::arena::runs::ArenaRunRecord,
) -> (Value, Option<hm_core::types::ArenaRedraftVM>) {
    use hm_data::arena::runs as runs_mod;
    use hm_data::arena_pick_score as score_mod;
    let cards = ctx.cards;
    let empty: ArenaClassTable = IndexMap::new();
    // 赛制（D-15）：轮次模式 → 对局 gameType → 战绩推断；W-L 判色与赛季分列共用这一份
    let format = hm_data::arena::season::arena_run_format(
        run.mode.or(record.observed_mode),
        record.wins,
        record.losses,
    );
    let hero_class = score_mod::arena_hero_card_class(run.hero_card_id.as_deref(), |id: &str| {
        cards.get(id).and_then(|c| c.card_class.clone())
    });
    let stats_mode = record.observed_mode.map(|m| match m {
        hm_core::types::ArenaMode::Underground => score_mod::ArenaStatsMode::Underground,
        hm_core::types::ArenaMode::Normal => score_mod::ArenaStatsMode::Normal,
    });
    let picked = score_mod::pick_arena_stat_bundle(
        stats_mode,
        hero_class.as_deref(),
        ctx.normal,
        ctx.underground,
        true,
    );
    let stats = picked.map.unwrap_or(&empty);
    let class_wr = arena_class_wr(
        ctx.state,
        ctx.cloud_enabled,
        picked.stats_mode,
        hero_class.as_deref(),
    );
    // 展示 / 打分行：有权威牌集时以它为准，否则退回 Client chooses 流水。IR2-I-08（用户裁决）：
    // 「组卡时并入牌库」类备牌区（贝阿特丽克丝 ×10）按份数并进牌表——牌表展示、逐抓评分与套分同口径
    let effective_deck = arena_run_effective_deck(run);
    let rows = runs_mod::arena_run_pick_rows(&run.picks, effective_deck.as_deref());
    let named: Vec<(String, Option<String>)> = rows
        .iter()
        .map(|p| {
            (
                p.card_id.clone(),
                Some(runs_mod::arena_pick_display_name(
                    &p.name,
                    cards.get(&p.card_id).map(|c| c.name.as_str()),
                    &p.card_id,
                )),
            )
        })
        .collect();
    // 每抓评分：第 i 张只看见前 i-1 张，与当时三选一的卡组修正同口径
    let picks = score_mod::score_arena_picks_sequential(
        &named,
        stats,
        None,
        class_wr,
        &|id: &str| arena_lookup_card(cards, id),
        Some(&|id: &str| Some(cards.get_root_card_id(id))),
        Some(&|id: &str| cards.firestone_related_ids(id).to_vec()),
    );
    let score = hm_data::arena::season::arena_run_score_avg(
        &picks
            .iter()
            .map(|c| (c.projected_deck_score, c.rank_score))
            .collect::<Vec<_>>(),
    );
    let mut row = serde_json::to_value(run)
        .ok()
        .and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        })
        .unwrap_or_default();
    // 固化快照只是取数口径的输入（IR2-I-05），行上给的是合并后的 wins / losses
    row.remove("tally");
    // 备牌区（IR2-I-08）：只列主人仍在这一轮牌表里的条目（重抽换掉主人后开局码留下的
    // 备牌区不再展示），补卡名 / 费用 / 主人名给竞技场页直接画。「组卡时并入牌库」类已按份数
    // 并进上面的 `picks`，这里带着 `mergeCopies` 只供竞技场页写一行出处说明（不再重复列卡）
    row.remove("sideboards");
    let sideboards: Vec<Value> = run
        .sideboards
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter(|sb| rows.iter().any(|p| p.card_id == sb.owner_card_id))
        .map(|sb| {
            let card = cards.get(&sb.card_id);
            let owner = cards.get(&sb.owner_card_id);
            let mut entry = json!({
                "ownerCardId": sb.owner_card_id,
                "ownerName": owner.map_or_else(|| sb.owner_card_id.clone(), |c| c.name.clone()),
                "cardId": sb.card_id,
                "name": card.map_or_else(|| sb.card_id.clone(), |c| c.name.clone()),
                "cost": card.map_or(0, |c| c.cost),
                "count": sb.count,
            });
            if let Some(copies) = sb.merge_copies {
                entry["mergeCopies"] = json!(copies);
            }
            entry
        })
        .collect();
    if !sideboards.is_empty() {
        row.insert("sideboards".to_string(), Value::Array(sideboards));
    }
    if let Some(name) = run
        .hero_card_id
        .as_deref()
        .and_then(|id| cards.get(id))
        .map(|c| c.name.clone())
    {
        row.insert("heroName".to_string(), Value::from(name));
    }
    row.insert(
        "picks".to_string(),
        serde_json::to_value(&picks).unwrap_or(Value::Null),
    );
    row.insert("wins".to_string(), json!(record.wins));
    row.insert("losses".to_string(), json!(record.losses));
    row.insert(
        "format".to_string(),
        serde_json::to_value(format).unwrap_or(Value::Null),
    );
    if let Some(s) = score {
        row.insert("score".to_string(), json!(s));
    }
    // WASM 批 1（C.md §5.1 批 1 行）：竞技场页此前在渲染层现算的口径，按行上同一批字段算好随行下发——
    // W-L 判色（TS `arenaRecordTone(arenaRunFormat(run), wins, done)`）、已选曲线（`picksToCurve(picks)`）、
    // 标题张数（`arenaRunDisplayCount`）。张数 = 牌表行数 = `picks` 张数（NEW-core-data-03，r8-data ae31d496）：
    // 有权威牌集时 `picks` 就是按它逐张展开、「组卡时并入牌库」类备牌区按份数并入后的牌表，曲线也按它画；
    // 此前 TS 取行上 `deck` 合计（并入前的主牌区），贝阿特丽克丝轮次标题 30、牌表 40
    if let Some(tone) =
        hm_data::arena::season::arena_record_tone(format, record.wins, run.done.unwrap_or(false))
    {
        row.insert(
            "tone".to_string(),
            serde_json::to_value(tone).unwrap_or(Value::Null),
        );
    }
    row.insert(
        "curve".to_string(),
        json!(hm_data::cards::analysis::mana_curve(
            picks.iter().map(|p| p.cost as f64)
        )),
    );
    row.insert("displayCount".to_string(), json!(picks.len()));
    if picked.map.is_some() {
        if let Some(mode) = picked.stats_mode {
            let text = match mode {
                score_mod::ArenaStatsMode::Underground => "underground",
                score_mod::ArenaStatsMode::Normal => "normal",
            };
            row.insert("statsMode".to_string(), Value::from(text));
        }
        if let Some(stats_ctx) = picked.stats_context.clone() {
            row.insert("statsContext".to_string(), Value::from(stats_ctx));
        }
    }
    // 参考榜只给进行中的轮次（已结束的看它没有意义，还要多算一遍）
    if !run.done.unwrap_or(false) && picked.map.is_some() {
        if let Some(klass) = hero_class.as_deref() {
            let ref_cards = hm_data::cloud::parse::top_arena_cards_for_class(
                stats,
                |id: &str| arena_lookup_info(cards, id),
                Some(klass),
                30,
            );
            // WASM 批 1：参考副标题职业（TS `arenaRefKlassLabel`：第一张非中立），全中立不写
            let klasses: Vec<Option<String>> =
                ref_cards.iter().map(|c| Some(c.klass.clone())).collect();
            if let Some(klass) = score_mod::arena_ref_klass(&klasses) {
                row.insert("refKlass".to_string(), Value::from(klass));
            }
            row.insert(
                "refCards".to_string(),
                serde_json::to_value(&ref_cards).unwrap_or(Value::Null),
            );
        }
    }
    let redraft = arena_run_redraft(ctx, run, &picked, class_wr);
    (Value::Object(row), redraft)
}

/// 一轮用于展示 / 评分的牌表（IR2-I-08）：`ArenaRun.deck`（并入前的主牌区）+「组卡时并入牌库」类备牌区
/// 按份数并入（[`hm_data::arena::arena_deck_with_sideboards`]）。没有权威牌集时 `None`（调用方退回选牌流水）。
fn arena_run_effective_deck(
    run: &hm_core::types::ArenaRun,
) -> Option<Vec<hm_core::types::ArenaDeckEntry>> {
    run.deck.as_deref().map(|deck| {
        hm_data::arena::arena_deck_with_sideboards(
            deck,
            run.sideboards.as_deref().unwrap_or_default(),
        )
    })
}

/// 地下竞技场输后重抽（WP-4D，F1-06 b）：进行中、正在重抽、且有统计表时给整副排序。
/// 牌组取权威牌集（侧车开着时即重抽工作牌组），没有才退回选牌流水。
///
/// 这里用**并入前的主牌区**（IR2-I-08）：贝阿特丽克丝组卡并入的复制不是重抽能换掉的牌，
/// 列进「可考虑替换」只会误导；要换的是主人本身，它在主牌区里照常参与排序。
fn arena_run_redraft(
    ctx: &ArenaRowCtx<'_>,
    run: &hm_core::types::ArenaRun,
    picked: &hm_data::arena_pick_score::ArenaStatPick<'_, ArenaCardCloudStat>,
    class_wr: Option<f64>,
) -> Option<hm_core::types::ArenaRedraftVM> {
    use hm_data::arena_pick_score as score_mod;
    if run.done == Some(true) || run.redrafting != Some(true) {
        return None;
    }
    let map = picked.map?;
    let cards = ctx.cards;
    // 职业分表命中时带一份 global 做回落（与三选一同口径）
    let global_stats = match picked.stats_context.as_deref() {
        Some(stats_ctx) if stats_ctx != "global" => match picked.stats_mode {
            Some(score_mod::ArenaStatsMode::Underground) => ctx.underground.global,
            _ => ctx.normal.global,
        },
        _ => None,
    };
    let deck_ids = hm_data::arena::live::arena_live_deck_card_ids(&run.picks, run.deck.as_deref());
    let cards_ranked = score_mod::rank_arena_redraft(&score_mod::ArenaRedraftInput {
        deck_card_ids: &deck_ids,
        stats: map,
        global_stats,
        class_winrate: class_wr,
        lookup: &|id: &str| arena_lookup_card(cards, id),
        root_of: Some(&|id: &str| Some(cards.get_root_card_id(id))),
        replace_n: score_mod::ARENA_REDRAFT_REPLACE_N,
    });
    if cards_ranked.is_empty() {
        return None;
    }
    Some(hm_core::types::ArenaRedraftVM {
        run_id: run.id.clone(),
        cards: cards_ranked,
        replace_n: score_mod::ARENA_REDRAFT_REPLACE_N as i64,
        stats_mode: picked.stats_mode.map(arena_stats_mode_vm),
        stats_context: picked
            .stats_context
            .clone()
            .and_then(|stats_ctx| serde_json::from_value(Value::from(stats_ctx)).ok()),
    })
}

/// 把 serde 序列化的字节直接喂进哈希器（不落中间串）。
struct HashWriter<'a>(&'a mut std::collections::hash_map::DefaultHasher);

impl std::io::Write for HashWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        std::hash::Hasher::write(&mut *self.0, buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// 按 JSON 序列化内容喂哈希（写入端不会报错；类型都是可序列化的数据，失败也只是少喂几个字节）。
fn hash_serialized<T: serde::Serialize + ?Sized>(
    hasher: &mut std::collections::hash_map::DefaultHasher,
    value: &T,
) {
    let _ = serde_json::to_writer(HashWriter(hasher), value);
}

/// 一轮的内容指纹：`ArenaRun` 全部字段 + 归属到它的竞技场局 W-L / 判定模式（IR2-H-01）。
/// 行只由这些 + 卡库 / 云表决定，后两者由缓存的 `token` 管。
fn arena_run_content_hash(
    run: &hm_core::types::ArenaRun,
    record: &hm_data::arena::runs::ArenaRunRecord,
) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    hash_serialized(&mut h, run);
    record.wins.hash(&mut h);
    record.losses.hash(&mut h);
    let mode: u8 = match record.observed_mode {
        None => 0,
        Some(hm_core::types::ArenaMode::Normal) => 1,
        Some(hm_core::types::ArenaMode::Underground) => 2,
    };
    mode.hash(&mut h);
    h.finish()
}

/// 当前线程是否持着广播锁（回归测试据此断言「O(轮次) 的构建不在广播锁内」，IR2-H-01）。
#[cfg(test)]
fn under_broadcast_lock() -> bool {
    crate::lock_order::held_ranks().contains(&LockRank::Broadcaster)
}

/// 生产构建不记账。
#[cfg(not(test))]
fn under_broadcast_lock() -> bool {
    false
}

/// 只复制 `src` 的前 `len` 字节（只追加的归档：锁内记下的那一刻的内容，B4-03）。
fn copy_prefix(src: &Path, dest: &Path, len: u64) -> Result<(), hm_data::fs::FsError> {
    use std::io::{Read, Write};
    let io = |op: &'static str, path: &Path, e: std::io::Error| hm_data::fs::FsError::Io {
        op,
        path: path.to_path_buf(),
        source: e,
    };
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io("mkdir", parent, e))?;
    }
    let mut input = std::fs::File::open(src).map_err(|e| io("open", src, e))?;
    let mut output = std::fs::File::create(dest).map_err(|e| io("create", dest, e))?;
    let mut buf = Vec::new();
    Read::by_ref(&mut input)
        .take(len)
        .read_to_end(&mut buf)
        .map_err(|e| io("read", src, e))?;
    output.write_all(&buf).map_err(|e| io("write", dest, e))?;
    Ok(())
}

/// 写盘退避（B4-11）：下次允许尝试的时刻。
#[derive(Debug, Default)]
struct FlushBackoff {
    arena_next_at: AtomicI64,
    arena_failures: std::sync::atomic::AtomicU32,
    quality_next_at: AtomicI64,
    /// 竞技场档案这一段脏数据最早被看到的时刻（IR2-H-03 合并窗）；0 = 干净
    arena_dirty_since: AtomicI64,
}

/// 选秀进行中（`SetDraftMode` 为 DRAFTING / REDRAFTING）`arena.json` 的合并窗（IR2-H-03）。
///
/// 旧实现每个 250 ms 拍整档 durable 重写一次（500 轮约 2 MB、三次 fsync），一局选秀 30 抓 +
/// 侧车牌集回写 ≈ 30–40 次。选秀期改为最长 60 s 合并一次（一局选秀约 2–5 分钟 → 3–5 次），
/// 离开选秀态（选完 / 进奖励 / 放弃）的下一拍立即落盘，退出前 [`Stores::shutdown`] 照常冲刷。
/// 其间若进程崩溃，冷启动追赶会从 `Arena.log` 重放这一段选牌（选牌事件按日志时刻去重）。
pub const ARENA_DRAFT_FLUSH_COALESCE_MS: i64 = 60_000;

/// 写盘退避的基准间隔（TS `quality.ts` 的 250 ms）。
const FLUSH_RETRY_BASE_MS: i64 = 250;
/// 竞技场写盘退避上限（不放弃：轮次数据不可再生）。
const ARENA_FLUSH_RETRY_MAX_MS: i64 = 60_000;

/// 第 `failures` 次连败之后等多久（250 ms × 2^(n-1)，封顶 `max`）。
fn flush_retry_delay_ms(failures: u32, max: i64) -> i64 {
    let shift = failures.saturating_sub(1).min(20);
    (FLUSH_RETRY_BASE_MS << shift).min(max)
}

impl FlushBackoff {
    fn note_arena(&self, ok: bool, now: i64) {
        if ok {
            self.arena_failures.store(0, Ordering::Relaxed);
            self.arena_next_at.store(0, Ordering::Relaxed);
            return;
        }
        let n = self.arena_failures.fetch_add(1, Ordering::Relaxed) + 1;
        self.arena_next_at.store(
            now + flush_retry_delay_ms(n, ARENA_FLUSH_RETRY_MAX_MS),
            Ordering::Relaxed,
        );
    }

    fn note_quality(&self, ok: bool, retries: u32, now: i64) {
        let next = if ok {
            0
        } else {
            now + flush_retry_delay_ms(retries.max(1), i64::MAX)
        };
        self.quality_next_at.store(next, Ordering::Relaxed);
    }
}

/* ───────────────────────── 卡面查询辅助 ───────────────────────── */

/// 竞技场打分要的卡面（`arena_pick_score::ArenaOfferLookupCard`）。
fn arena_lookup_card(
    cards: &CardsDb,
    id: &str,
) -> Option<hm_data::arena_pick_score::ArenaOfferLookupCard> {
    let c = cards.get(id)?;
    Some(hm_data::arena_pick_score::ArenaOfferLookupCard {
        name: Some(c.name.clone()),
        cost: Some(c.cost as f64),
        card_class: c.card_class.clone(),
        classes: c.classes.clone().unwrap_or_default(),
        card_type: c.card_type.clone(),
        races: c.races.clone().unwrap_or_default(),
        rarity: c.rarity.clone(),
    })
}

/// 参考榜要的卡面（`cloud::parse::ArenaCardLookupInfo`）。
fn arena_lookup_info(
    cards: &CardsDb,
    id: &str,
) -> Option<hm_data::cloud::parse::ArenaCardLookupInfo> {
    let c = cards.get(id)?;
    Some(hm_data::cloud::parse::ArenaCardLookupInfo {
        name: Some(c.name.clone()),
        cost: Some(c.cost as f64),
        card_class: c.card_class.clone(),
        classes: c.classes.clone().unwrap_or_default(),
        card_type: c.card_type.clone(),
    })
}

/* ───────────────────────── cloud shard 构造 ───────────────────────── */

/// `AppState.cloud` 分片的值：类型化构造（[`build_cloud_vm`]）再序列化；没有可挂的内容时 `null`。
fn build_cloud_value(
    state: &CloudState,
    input: &CloudShardInput,
    archetypes: &ArchetypeDb,
) -> Value {
    build_cloud_vm(state, input, archetypes).map_or(Value::Null, |vm| {
        serde_json::to_value(vm).unwrap_or(Value::Null)
    })
}

/// `AppState.cloud`（TS `buildCloudState`）按契约类型 [`hm_core::types::CloudVM`] 逐字段构造（IR-D-30）。
///
/// 旧实现用 `Map` + `json!` 手拼：契约类型零构造、键名与大小写只靠人眼对齐，改字段时静态守卫照不出
/// （C2-05 的 rank / time 空串就出在这段）。现在字段集由类型决定，运行期键集另有对拍测试。
/// 没有任何可挂的内容时返回 `None`（帧里是 `null`）。
fn build_cloud_vm(
    state: &CloudState,
    input: &CloudShardInput,
    archetypes: &ArchetypeDb,
) -> Option<hm_core::types::CloudVM> {
    use hm_core::types::{CloudArchetypeStat, CloudArenaClassRow, CloudArenaClassesVM, CloudVM};
    let enabled = input.enabled;
    let mut cloud = CloudVM::default();
    let mut attached = false;
    if hm_data::cloud::parse::cloud_state_should_attach(
        enabled,
        state.archetypes.as_ref().map_or(0, IndexMap::len),
        state.constructed_loaded,
    ) {
        attached = true;
        cloud.archetypes = state
            .archetypes
            .as_ref()
            .filter(|m| !m.is_empty())
            .map(|map| {
                map.iter()
                    .map(|(k, v)| {
                        (
                            k.clone(),
                            CloudArchetypeStat {
                                wr: v.wr,
                                n: v.n as i64,
                            },
                        )
                    })
                    .collect()
            });
        if state.constructed_loaded {
            cloud.constructed = Some(constructed_view(state, input));
        }
    }
    if enabled {
        let ladder =
            |stats: Option<&IndexMap<String, ArenaClassCloudStat>>| -> Vec<CloudArenaClassRow> {
                hm_data::cloud::parse::arena_class_ladder_of(stats)
                    .into_iter()
                    .map(|r| CloudArenaClassRow {
                        player_class: r.player_class,
                        games: r.games as i64,
                        wins: r.wins as i64,
                        // WASM 批 1：梯队胜率与细条的色阶随行下发（TS `wrTone(row.wr)`）
                        wr_tone: Some(hm_data::matches::record::wr_tone(r.wr)),
                        wr: r.wr,
                    })
                    .collect()
            };
        let ug = ladder(state.arena_class_ug.as_ref());
        let normal = ladder(state.arena_class_normal.as_ref());
        if !ug.is_empty() || !normal.is_empty() {
            cloud.arena_classes = Some(CloudArenaClassesVM {
                underground: (!ug.is_empty()).then_some(ug),
                normal: (!normal.is_empty()).then_some(normal),
            });
            attached = true;
        }
    }
    if enabled && state.degraded {
        cloud.degraded = Some(true);
        attached = true;
    }
    // D12：本地原型库补丁落后上游主版本即提示过期
    if archetypes.is_stale(state.upstream_constructed_patch.as_deref()) {
        cloud.archetypes_stale = Some(true);
        cloud.archetypes_patch = archetypes.patch_tag().map(str::to_string);
        attached = true;
    }
    attached.then_some(cloud)
}

/// `AppState.cloud.constructed`（TS `cloudConstructedView`）。
fn constructed_view(
    state: &CloudState,
    input: &CloudShardInput,
) -> hm_core::types::CloudConstructedVM {
    use hm_core::types::{CloudConstructedVM, CloudSource, CoinPlay};
    let mut out = CloudConstructedVM {
        source: CloudSource::Firestone,
        format: state.constructed_format.clone(),
        // TS `cloudConstructedView({ rank: settings.constructedRank, time: settings.constructedTime })`（C2-05）
        rank: input.constructed_rank.clone(),
        time: input.constructed_time.clone(),
        updated_at: state.stats_updated_at.map(|v| v as i64),
        fetched_at: state.stats_fetched_at.map(|v| v as i64),
        aggregate: true,
        ..CloudConstructedVM::default()
    };
    if let Some(ConstructedSelection::Archetype {
        archetype_id,
        archetype_name,
        matched_cards,
        coin_play,
        opponent_class,
    }) = &state.constructed_selection
    {
        out.aggregate = false;
        out.archetype_id = Some(*archetype_id);
        out.archetype_name = Some(archetype_name.clone());
        out.matched_cards = Some(*matched_cards);
        // 切片只收已核实的 coin / play（`constructed_mulligan_slice_from`）
        out.coin_play = coin_play.as_deref().and_then(|cp| match cp {
            "coin" => Some(CoinPlay::Coin),
            "play" => Some(CoinPlay::Play),
            _ => None,
        });
        out.opponent_class = opponent_class.clone();
    }
    out
}

/* ───────────────────────── 取数客户端 ───────────────────────── */

/// 系统代理签名的最短比对间隔（B4-07）。
const PROXY_PROBE_INTERVAL_MS: i64 = 2_000;

/// 取数客户端槽位：客户端 + 建它时的代理设置 + 「跟随系统代理」时的系统代理签名（B4-07）。
struct HttpSlot {
    client: Arc<dyn HttpClient>,
    proxy_mode: String,
    proxy_url: String,
    /// 只有按「跟随系统代理」建的客户端才有；手动 / 直连为 `None`（不必比对）。
    system_sig: Option<String>,
    /// 读系统代理签名（生产：[`system_proxy_signature`]；测试可换）。
    probe: Arc<dyn Fn() -> String + Send + Sync>,
}

impl std::fmt::Debug for HttpSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpSlot")
            .field("proxy_mode", &self.proxy_mode)
            .field("system_sig", &self.system_sig)
            .finish_non_exhaustive()
    }
}

impl HttpSlot {
    fn new(client: Arc<dyn HttpClient>, settings: &SettingsSnapshot) -> Self {
        let config = resolve_proxy_config(Some(&settings.proxy_mode), Some(&settings.proxy_url));
        let follows_system = config.mode == Some("system");
        let probe: Arc<dyn Fn() -> String + Send + Sync> = Arc::new(system_proxy_signature);
        Self {
            client,
            proxy_mode: settings.proxy_mode.clone(),
            proxy_url: settings.proxy_url.clone(),
            system_sig: follows_system.then(|| probe()),
            probe,
        }
    }
}

/// 系统代理签名（B4-07）：Windows 读 `HKCU\…\Internet Settings` 的
/// `ProxyEnable` / `ProxyServer` / `ProxyOverride` / `AutoConfigURL`，外加经 WinHTTP 读的「自动检测设置」
/// （IR2-D-02：它不在这几个字符串值里；这几项都进「跟随系统」的解析计划，变了就重建客户端、重读计划）；
/// 其它平台读代理环境变量。
#[cfg(windows)]
fn system_proxy_signature() -> String {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
    else {
        return String::new();
    };
    let enable: u32 = key.get_value("ProxyEnable").unwrap_or(0);
    let server: String = key.get_value("ProxyServer").unwrap_or_default();
    let bypass: String = key.get_value("ProxyOverride").unwrap_or_default();
    let pac: String = key.get_value("AutoConfigURL").unwrap_or_default();
    let auto = u8::from(crate::system_proxy::ie_auto_detect());
    format!("enable={enable}|server={server}|bypass={bypass}|pac={pac}|auto={auto}")
}

#[cfg(not(windows))]
fn system_proxy_signature() -> String {
    [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "NO_PROXY",
        "no_proxy",
    ]
    .iter()
    .map(|k| format!("{k}={}", std::env::var(k).unwrap_or_default()))
    .collect::<Vec<_>>()
    .join("|")
}

/// 日志用：签名里带设置脚本（PAC）或「自动检测设置」（WPAD）时点明按 WinHTTP 逐地址解析（IR2-D-02）；
/// PAC 地址去掉账号口令与查询串（有的带令牌）。
fn describe_system_proxy(sig: &str) -> String {
    use hm_data::net::system_proxy::redact_pac_url;
    let mut auto_sources: Vec<String> = Vec::new();
    let mut shown: Vec<String> = Vec::new();
    for kv in sig.split('|') {
        match kv.strip_prefix("pac=").filter(|url| !url.is_empty()) {
            Some(url) => {
                let url = redact_pac_url(url);
                auto_sources.push(format!("设置脚本 PAC（{url}）"));
                shown.push(format!("pac={url}"));
            }
            None => {
                if kv == "auto=1" {
                    auto_sources.insert(0, "自动检测（WPAD）".to_string());
                }
                shown.push(kv.to_string());
            }
        }
    }
    let shown = shown.join("|");
    if auto_sources.is_empty() {
        return shown;
    }
    format!(
        "{shown}；系统代理用 {}，按 WinHTTP 逐地址解析，都不可用时回落固定代理 / 直连",
        auto_sources.join(" + ")
    )
}

/// 按设置里的代理口径建一个 [`HttpClient`]。
///
/// `proxyMode = manual` 且地址合法 → 走该代理；`direct` → 不走代理；
/// 其余（含 `manual` 但地址非法）→ 跟随系统：Windows 按 WinHTTP 解析 PAC / WPAD / 固定代理
/// （[`crate::system_proxy::system_mode_proxy`]，IR2-D-02），其它平台沿用 reqwest 的环境变量口径。
/// 每次建都改写诊断摘要 [`crate::system_proxy::proxy_route_report`]。
#[must_use]
pub fn build_http_client(settings: &SettingsSnapshot) -> Arc<dyn HttpClient> {
    let config = resolve_proxy_config(Some(&settings.proxy_mode), Some(&settings.proxy_url));
    build_http_client_from(&config)
}

/// 按设置里的代理口径建一个**原始** reqwest 阻塞客户端（不跟随重定向；手动 / 直连两路不改写诊断摘要，
/// 跟随系统一路由 [`crate::system_proxy::system_mode_proxy`] 照常写——同一份设置，写的内容与取数客户端一致）。
///
/// 给要自己读 4xx 响应体的调用方用（Twitch 授权，[`crate::integrations::twitch_auth`]）；
/// 取数一律走 [`build_http_client`]。建不起来把 reqwest 的错误原样交回，由调用方决定怎么降级。
#[cfg(feature = "reqwest-net")]
pub fn build_raw_http_client(
    settings: &SettingsSnapshot,
) -> Result<reqwest::blocking::Client, reqwest::Error> {
    let config = resolve_proxy_config(Some(&settings.proxy_mode), Some(&settings.proxy_url));
    reqwest_builder_from(&config, false).build()
}

/// 按代理口径配好 reqwest 构建器（不跟随重定向）。`report` 为真时手动 / 直连两路改写诊断摘要
/// [`crate::system_proxy::proxy_route_report`]（取数客户端报；旁路客户端不覆盖它）。
#[cfg(feature = "reqwest-net")]
fn reqwest_builder_from(
    config: &hm_data::net::policy::ProxyConfig,
    report: bool,
) -> reqwest::blocking::ClientBuilder {
    let set_report = |text: String| {
        if report {
            crate::system_proxy::set_proxy_route_report(text);
        }
    };
    let mut builder =
        reqwest::blocking::Client::builder().redirect(reqwest::redirect::Policy::none());
    if config.mode == Some("direct") {
        builder = builder.no_proxy();
        set_report("direct".to_string());
    } else if let Some(rules) = &config.proxy_rules {
        // CR-37：socks 需要 reqwest 的 `socks` 特性（工作区 Cargo.toml）；绕过串要换成
        // reqwest 的逗号口径，否则分号串整条被当成一个域名、本机地址也走代理。
        match reqwest::Proxy::all(hm_data::net::policy::reqwest_proxy_url(rules)) {
            Ok(proxy) => {
                let bypass = hm_data::net::policy::reqwest_no_proxy_list(
                    config.proxy_bypass_rules.as_deref().unwrap_or_default(),
                );
                builder = builder.proxy(proxy.no_proxy(reqwest::NoProxy::from_string(&bypass)));
                set_report(format!("manual {rules}"));
            }
            Err(e) => {
                tracing::warn!("[net] 手动代理地址不可用，回落 reqwest 的系统代理口径：{e}");
                set_report(format!(
                    "manual {rules} rejected by reqwest, fell back to reqwest system proxy"
                ));
            }
        }
    } else if let Some(proxy) = crate::system_proxy::system_mode_proxy() {
        // 跟随系统（IR2-D-02）：Windows 上逐地址解析 PAC / WPAD / 固定代理（自定义代理会关掉 reqwest
        // 自带的系统代理匹配器，由解析器管全部来源）；`None` = 沿用 reqwest（其它平台 / 环境变量优先）
        builder = builder.proxy(proxy);
    }
    builder
}

#[cfg(feature = "reqwest-net")]
fn build_http_client_from(config: &hm_data::net::policy::ProxyConfig) -> Arc<dyn HttpClient> {
    use hm_data::net::http_client::ReqwestHttpClient;
    match reqwest_builder_from(config, true).build() {
        Ok(client) => Arc::new(ReqwestHttpClient::with_client(client)),
        Err(e) => {
            tracing::error!("[net] 取数客户端构建失败，本次会话离线：{e}");
            Arc::new(hm_data::net::http_client::OfflineHttpClient)
        }
    }
}

#[cfg(not(feature = "reqwest-net"))]
fn build_http_client_from(_config: &hm_data::net::policy::ProxyConfig) -> Arc<dyn HttpClient> {
    Arc::new(hm_data::net::http_client::OfflineHttpClient)
}

/* ═════════════════════════ 后台任务（Tauri 侧） ═════════════════════════ */

/// 取当前设置快照（短暂进一次 `Ctx` 锁）。
fn settings_snapshot(app: &AppHandle) -> SettingsSnapshot {
    app.try_state::<AppContext>()
        .map(|ctx| ctx.with(|c| SettingsSnapshot::of(&c.settings)))
        .unwrap_or_default()
}

fn stores_of(app: &AppHandle) -> Option<Arc<Stores>> {
    app.try_state::<AppContext>().map(|ctx| ctx.stores())
}

/// 把 `Stores` 当前的只读卡库快照挂进对局引擎。
///
/// `Arc` 身份没变就什么也不做——`Tracker` 的 `refresh_names` 与 `BgOps` 的池缓存
/// 都按这个身份判失效，白推一次等于白丢一次缓存。
pub fn sync_engine_cards(app: &AppHandle, locale: &str) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let snapshot = ctx.stores().cards_snapshot();
    let loc = locale.to_string();
    // 只取引擎锁（S5：引擎不在 `Ctx` 里）
    ctx.engine().with(|e| {
        if !Arc::ptr_eq(&e.cards(), &snapshot) {
            e.set_cards(snapshot, &loc);
        }
    });
}

/// 把最近一轮云刷新拿到的竞技场发现池挂进对局引擎（TS `refreshCloudStats` 里的
/// `tracker.setArenaDiscoverIds(arenaDiscover)`，CR-56）。还没拿到过就不动（与 TS 同：只在非空时设）。
pub fn sync_engine_arena_discover(stores: &Stores, engine: &mut crate::engine::Engine) {
    apply_arena_discover(engine, stores.arena_discover_ids().as_deref());
}

fn apply_arena_discover(engine: &mut crate::engine::Engine, ids: Option<&[String]>) {
    if let Some(ids) = ids.filter(|v| !v.is_empty()) {
        engine.tracker_mut().set_arena_discover_ids(Some(ids));
    }
}

/// 卡库改过之后：重建只读快照（读磁盘，**在 `Ctx` 锁之外**）再推给对局引擎。
pub fn push_cards_snapshot(app: &AppHandle, locale: &str) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    ctx.stores().refresh_cards_snapshot(locale);
    sync_engine_cards(app, locale);
}

/// 起全部常驻后台任务（`app::boot_runtime` 调用）。
pub fn spawn_store_tasks(app: &AppHandle) {
    // B4-16：卡图缓存启动整理（按上限淘汰 + 清崩溃残留的临时图），阻塞线程里做
    if let Some(stores) = stores_of(app) {
        tauri::async_runtime::spawn_blocking(move || {
            let (evicted, temps) = stores.with_art(|art| art.startup_sweep());
            if evicted + temps > 0 {
                tracing::info!("[card-art] 启动整理：淘汰 {evicted} 张、清临时文件 {temps} 个");
            }
        });
    }
    spawn_flush_loop(app);
    load_cards_on_ready(app);
    run_deferred_store_boot(app);
    sync_cloud_stats(app);
    spawn_leaderboard_loop(app);
    // WP-4A（F1-03）：历史战绩离线回填对手原型（只补缺，后台一次）
    if let Some(stores) = stores_of(app) {
        spawn_archetype_backfill(stores);
    }
}

/// 写盘防抖 + 竞技场静默窗 + 重试队列的统一节拍。
///
/// 每拍经 supervisor 隔离 panic（A2-08，`LoopId::StoreFlush`）：旧实现里 `finish_contains`
/// 之类一旦 panic，循环永久退出，此后竞技场 / 品质的脏数据只剩退出时的 shutdown 落盘。
pub fn spawn_flush_loop(app: &AppHandle) {
    use crate::supervise::{LoopId, Tick};
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut ticker =
            tokio::time::interval(std::time::Duration::from_millis(STORE_FLUSH_TICK_MS));
        // 退避 / 休眠后不补拍（C6）。用 Delay：每拍至少隔满一个节拍，
        // `since_retry` 按拍数折算的重试间隔不被补拍压短
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut since_retry = 0u32;
        loop {
            ticker.tick().await;
            let Some(ctx) = handle.try_state::<AppContext>() else {
                continue;
            };
            if ctx.with(|c| c.is_quitting) {
                return;
            }
            let stores = ctx.stores();
            let host = LiveFlushHost {
                handle: &handle,
                ctx: &ctx,
            };
            let tick = ctx
                .supervisor()
                .tick_async(
                    LoopId::StoreFlush,
                    crate::logging::now_ms,
                    store_flush_tick(&host, &stores, &mut since_retry),
                )
                .await;
            if let Tick::Panicked { backoff_ms } = tick {
                // 私有状态重建：重投计数从头数
                since_retry = 0;
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
            }
        }
    });
}

/// flush 一拍对宿主的依赖（A2-08）。构筑云刷新只能经同步的
/// [`FlushHost::spawn_constructed_cloud_refresh`]「另起」：一拍里没有可 await 的云刷新 future，
/// 也拿不到 `AppHandle` 去直接跑 [`refresh_cloud_stats`]。生产实现是 [`LiveFlushHost`]，单测用记录桩。
trait FlushHost {
    /// 设置里开着云统计吗（`cloudStatsEnabled`）。
    fn cloud_stats_enabled(&self) -> bool;
    /// 另起任务跑一轮构筑云刷新，**同步返回**、不等它（A2-08）。
    fn spawn_constructed_cloud_refresh(&self);
    /// 推一帧。
    fn broadcast(&self);
}

/// [`FlushHost`] 的生产实现：`AppHandle` + `AppContext`。
struct LiveFlushHost<'a> {
    handle: &'a AppHandle,
    ctx: &'a AppContext,
}

impl FlushHost for LiveFlushHost<'_> {
    fn cloud_stats_enabled(&self) -> bool {
        self.ctx.with(|c| c.settings.flag("cloudStatsEnabled"))
    }

    fn spawn_constructed_cloud_refresh(&self) {
        spawn_constructed_cloud_refresh(self.handle);
    }

    fn broadcast(&self) {
        crate::app::broadcast(self.handle);
    }
}

/// 存储 flush 循环的一拍。
async fn store_flush_tick(host: &impl FlushHost, stores: &Arc<Stores>, since_retry: &mut u32) {
    // 构筑卡组刷新的 500 ms 合并窗：到期另起任务跑，不在本循环里 await（A2-08）
    if stores.constructed_refresh_due(Clock::System.now_ms()) && host.cloud_stats_enabled() {
        host.spawn_constructed_cloud_refresh();
    }
    let flushed = stores.flush_arena_contains();
    // 卡库下载进度变了：推一帧（C2-06；本循环 250 ms 一拍，下载期间最多 4 帧/s）
    let cards_progress = stores.take_cards_progress_dirty();
    // 离线快照模式 / 国服兜底可用性翻转：推一帧，状态页「网络」行跟上（WP-4F）
    let net_changed = stores.take_net_health_dirty();
    let stores_bg = Arc::clone(stores);
    let _ = tauri::async_runtime::spawn_blocking(move || stores_bg.flush_dirty()).await;
    *since_retry += 1;
    // 每 ~30 s 试一次重投（磁盘恢复后队列要能自己走完）
    if *since_retry >= 120 {
        *since_retry = 0;
        let stores_bg = Arc::clone(stores);
        let _ =
            tauri::async_runtime::spawn_blocking(move || stores_bg.retry_pending_matches()).await;
    }
    if flushed || cards_progress || net_changed {
        host.broadcast();
    }
}

/// 构筑卡组刷新到期：另起任务跑一轮云统计（A2-08）。
///
/// 一轮是 7 个以上端点顺序出网（单端点超时 15 s）；旧实现在 flush 循环里 await 它，这期间
/// 竞技场 contains 静默窗不提交、竞技场 / 品质脏数据不落盘、重试队列不重投。并发的另一轮
/// 由 `cloud_refreshing` 去重（[`refresh_cloud_stats`] 开头直接返回）。
fn spawn_constructed_cloud_refresh(handle: &AppHandle) {
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        refresh_cloud_stats(&handle).await;
    });
}

/// 启动后异步加载卡库（TS `loadCardsOnReady`）。
pub fn load_cards_on_ready(app: &AppHandle) {
    let Some(stores) = stores_of(app) else { return };
    let smoke = app.try_state::<AppContext>().is_some_and(|c| c.smoke());
    let settings = settings_snapshot(app);
    let locale = CardsDb::locale_of(&settings.lang).to_string();
    let has_cache = stores.with_cards(|db| db.has_cache(&locale));
    if !hm_data::cards::db::cards_load_on_ready(smoke, has_cache) {
        // 有新鲜缓存：只从缓存里读一次，不打网
        let stores_bg = Arc::clone(&stores);
        let loc = locale.clone();
        let handle = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            stores_bg.load_cards_cache_only(&loc);
            // 冷启动那一份快照已经由 `app::install_engine` 装上，这里不必再推；
            // 竞技场挂起的开局码 / 稀有度折叠照样要补一轮（C2-03 / C2-10）
            if stores_bg.retry_pending_arena_decks() {
                crate::app::broadcast(&handle);
            }
        });
        return;
    }
    if stores.cards_loading.swap(true, Ordering::AcqRel) {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let stores_bg = Arc::clone(&stores);
        let loc = locale.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || {
            let http = stores_bg.http();
            stores_bg.load_cards(http.as_ref(), &loc, false);
            // L5：标准系列从官网卡牌库派生；失败保留内置常量
            stores_bg.refresh_standard_sets(http.as_ref(), false);
        })
        .await;
        stores.cards_loading.store(false, Ordering::Release);
        // 卡库整份换新 → 只读快照换新 → 推给 Tracker（卡名 / 池子随之刷新）
        push_cards_snapshot(&handle, &locale);
        // 竞技场：挂起的开局码重投 + 稀有度折叠补做（C2-03 / C2-10）
        stores.retry_pending_arena_decks();
        crate::app::broadcast(&handle);
    });
}

/// 补丁日自检（B2-09 / F2-15）：游戏客户端 build 高于卡库 build 时后台刷新卡库。
///
/// 旧实现卡库只在启动与手动「刷新卡库」时探 build：常驻托盘 / 开机自启时整天不会再探，
/// 新卡以 `#dbf`、0 费出现，状态页仍是绿的。这里每帧（[`crate::app::flush_now`]）问一次，
/// 真正出网由 [`Stores::claim_cards_catchup`] 节流；HearthstoneJSON 还没跟上时这一轮只探 build、
/// 不下载，30 min 后再探（为同一个游戏 build 等过 12 h 后改 3 h，IR-C-09-r1）。数据源一有更新的
/// build 就按它的 build 目录下载（[`hm_data::cards::db::load_cards_phased`]）。界面经
/// `cardsDb.gameBuild` 提示「卡库落后」。
pub fn ensure_cards_current(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    if ctx.smoke() {
        return;
    }
    let stores = ctx.stores();
    // 引擎发布的事实（S5：不取锁）
    let game_build = ctx.engine().facts().build_number;
    stores.note_game_build(game_build);
    if !stores.claim_cards_catchup(Clock::System.now_ms()) {
        return;
    }
    if stores.cards_loading.swap(true, Ordering::AcqRel) {
        return;
    }
    let locale = CardsDb::locale_of(&settings_snapshot(app).lang).to_string();
    tracing::info!(
        "[cards] 游戏 build {:?} 高于卡库 build，后台刷新卡库",
        game_build
    );
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let stores_bg = Arc::clone(&stores);
        let loc = locale.clone();
        let replaced = tauri::async_runtime::spawn_blocking(move || {
            let http = stores_bg.http();
            stores_bg.load_cards(http.as_ref(), &loc, false)
        })
        .await
        // 任务 panic：按「换过」处理（照旧换快照），不因为少推一次而让引擎停在旧库
        .unwrap_or(true);
        stores.cards_loading.store(false, Ordering::Release);
        // IR-C-09：线上 build 没变 / 暂时连不上 / 新卡表被拒收时卡表原样——不换只读快照、不重推引擎
        // （旧实现每 30 min 换一次快照，引擎池缓存全作废）；状态帧照常广播（latestBuild / 下次重试时刻）
        if replaced {
            push_cards_snapshot(&handle, &locale);
            // 竞技场：挂起的开局码重投 + 稀有度折叠补做（C2-03 / C2-10，卡库刷新入口之一）
            stores.retry_pending_arena_decks();
        }
        crate::app::broadcast(&handle);
    });
}

/// 开窗后的一次性后台任务：`arena-repaired-v3`（TS `runDeferredStoreBoot`）。
pub fn run_deferred_store_boot(app: &AppHandle) {
    let Some(stores) = stores_of(app) else { return };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let stores_bg = Arc::clone(&stores);
        let firestone = tauri::async_runtime::spawn_blocking(move || {
            stores_bg.refresh_firestone_pack_from_install()
        })
        .await
        .unwrap_or_else(|error| {
            FirestoneRefreshOutcome::Failed(format!("Firestone refresh task failed: {error}"))
        });
        let firestone_updated = firestone.updated();
        match &firestone {
            FirestoneRefreshOutcome::Updated {
                version,
                related_sources,
                groups,
            } => {
                tracing::info!(
                    "[firestone] local pack {version} applied: related={related_sources}, groups={groups}"
                );
                let locale = CardsDb::locale_of(&settings_snapshot(&handle).lang);
                sync_engine_cards(&handle, locale);
            }
            FirestoneRefreshOutcome::Skipped(diagnostic) => {
                tracing::debug!("[firestone] refresh skipped: {diagnostic}");
            }
            FirestoneRefreshOutcome::Failed(diagnostic) => {
                tracing::warn!("[firestone] pack refresh failed: {diagnostic}");
            }
        }

        let logs_root = handle
            .try_state::<AppContext>()
            .map(|ctx| {
                ctx.with(|c| {
                    crate::hs_path::resolve_hs_logs_dir(
                        c.watcher_logs_dir.as_deref(),
                        &c.hs_install_dir,
                        |p| std::path::Path::new(p).exists(),
                    )
                })
            })
            .unwrap_or_default();
        let stores_bg = Arc::clone(&stores);
        let repaired =
            tauri::async_runtime::spawn_blocking(move || repair_arena_once(&stores_bg, &logs_root))
                .await
                .unwrap_or(false);
        if repaired || firestone_updated {
            if repaired {
                stores.bump_arena_revision();
            }
            crate::app::broadcast(&handle);
        }
    });
}

/// 一次性历史修复（`arena-repaired-v3` 标记幂等，TS `repairArenaFromLogsAsync`）。
///
/// 每个会话：Arena.log 按与实时 catchup **同一份会话锚**（`watcher::arena_session_anchor`：目录名 +
/// mtime + 跨日预扫，P2-13）重放，再读同会话的 Decks.log 把竞技场开局码重绑到轮次上（D3，A1-07）。
fn repair_arena_once(stores: &Stores, logs_root: &str) -> bool {
    let flag = stores.paths.arena_repair_flag.clone();
    let root = (!logs_root.is_empty()).then(|| PathBuf::from(logs_root));
    if !hm_data::arena::repair::should_repair_arena_from_logs(flag.exists(), root.as_deref()) {
        return false;
    }
    let Some(root) = root else { return false };
    let (dirs, _truncated) = hm_data::arena::repair::list_arena_session_dirs(
        &root,
        hm_data::arena::repair::DEFAULT_SESSION_LIMIT,
    );
    let mut files = 0usize;
    for dir in dirs {
        let arena_log = dir.join("Arena.log");
        // B4-13：炉石日志尾行可能被截在多字节字符中间，按有损解码读，别整份跳过
        let Some(text) = read_text_lossy(&arena_log) else {
            continue;
        };
        let mut parser = hm_core::log::arena::ArenaLogParser::new()
            .with_local_offset(LocalTz::System.local_offset());
        // 与实时 catchup 同一份会话锚（含跨日预扫 `scan_catchup_day_rollbacks`，A1-07）：
        // 多日会话的历史轮次时间不再偏早，同一条选牌两边算出同一个时刻（B3-15 按事件去重靠它）
        parser.reset_with_anchor(Some(crate::watcher::arena_session_anchor(&dir)));
        let now = Clock::System.now_ms();
        let events: Vec<CoreArenaEvent> = text
            .lines()
            .flat_map(|line| parser.handle_line(line, true, now))
            .collect();
        // Arena.log 之后再喂 Decks.log：轮次已建好，开局码直接落到对应轮（D3，A1-07）。
        // 与 Arena.log 同口径有损读 + 重试（IR-B-03）：炉石正在写的最新会话尾部常截在多字节字符中间，
        // 严格 UTF-8 会整份丢掉、该会话轮次拿不到开局码
        let decks_text = read_text_lossy(&dir.join("Decks.log"));
        stores.with_arena(|store| {
            hm_data::arena::repair::replay_arena_events(store, &events, true);
            store.end_replay_session();
            if let Some(text) = decks_text.as_deref() {
                hm_data::arena::repair::replay_decks_log_text(store, text);
            }
        });
        files += 1;
    }
    {
        // 经落盘闸（IR2-H-03）：flush 循环可能有一份锁外作业在途，旧快照不能晚于这次落地
        let _io = lock_or_recover(&stores.arena_io);
        stores.with_arena(|a| {
            a.normalize_all_picks();
            a.flush();
        });
    }
    // C3-12：标记写不进去只会让下次启动再修一遍（幂等），但要留痕
    if let Err(e) = std::fs::write(
        &flag,
        format!("{}\nfiles={files}\n", Clock::System.now_ms()),
    ) {
        tracing::warn!("[arena] 一次性修复标记写入失败（下次启动会再修一遍）：{e}");
    }
    files > 0
}

/* ───────────────────────── 云统计编排 ───────────────────────── */

/// 设置开关驱动（TS `syncCloudStats`）：按磁盘缓存年龄决定首刷延迟，之后固定 12 h。
pub fn sync_cloud_stats(app: &AppHandle) {
    let Some(stores) = stores_of(app) else { return };
    let settings = settings_snapshot(app);
    stores.apply_cloud_settings(&settings);
    // 关云统计也要让旧循环退出，故在判开关之前起新代际
    let epoch = stores.revisions.begin_cloud_loop();
    if !settings.cloud_stats_enabled {
        crate::app::broadcast(app);
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(stores) = stores_of(&handle) else {
            return;
        };
        let stores_bg = Arc::clone(&stores);
        let age = tauri::async_runtime::spawn_blocking(move || {
            // 读盘在工作副本上做，不占服务锁
            let c = stores_bg.cloud_working_copy().service;
            c.prune_cache(
                hm_data::cloud::service::CLOUD_CACHE_PRUNE_AGE_MS,
                Clock::System.now_ms() as f64,
            );
            c.oldest_cache_age_ms()
        })
        .await
        .ok()
        .flatten();
        let delay = startup_delay_ms(age).max(0) as u64;
        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        loop {
            if !stores.revisions.cloud_loop_current(epoch) {
                return;
            }
            refresh_cloud_stats(&handle).await;
            let wait = {
                let state = read_or_recover(&stores.cloud_state);
                if state.retry.fail_count() > 0 {
                    // 退避由 refresh 里推进；这里只取当前该等多久
                    hm_data::cloud::parse::cloud_retry_backoff_ms(
                        state.retry.fail_count() - 1,
                        hm_data::cloud::parse::CLOUD_STATS_RETRY_MS,
                        hm_data::cloud::parse::CLOUD_RETRY_MAX_MS,
                    )
                } else {
                    CLOUD_REFRESH_INTERVAL_MS
                }
            };
            tokio::time::sleep(std::time::Duration::from_millis(wait.max(1000) as u64)).await;
        }
    });
}

/* ───────────────────── 竞技场职业分表（按需拉） ───────────────────── */

/// 当前轮次的英雄职业（TS `currentArenaHeroClass`）。
#[must_use]
pub fn current_arena_hero_class(stores: &Stores) -> Option<String> {
    let hero = stores.with_arena(|a| a.current().and_then(|r| r.hero_card_id.clone()))?;
    stores.with_cards(|db| {
        hm_data::arena_pick_score::arena_hero_card_class(Some(&hero), |id: &str| {
            db.get(id).and_then(|c| c.card_class.clone())
        })
    })
}

/// 按当前英雄职业补拉竞技场职业分表（TS `ensureArenaClassStats`）。
///
/// TS 在 `flushState` 里 fire-and-forget 地调它；这里同样不阻塞广播——
/// 缺表判定在锁内做完（廉价），真正要出网才起 `spawn_blocking`。
///
/// P2-9：普通 / 地下**各判各的**。上游常见「一个 200 一个 404」，用「有一份就不再拉」
/// 会让另一份在整个 TTL 周期里永远补不上。
pub fn ensure_arena_class_stats(app: &AppHandle) {
    let Some(stores) = stores_of(app) else { return };
    let settings = settings_snapshot(app);
    if !settings.cloud_stats_enabled {
        return;
    }
    let Some(class_ctx) = current_arena_hero_class(&stores)
        .and_then(|k| hm_data::arena_pick_score::arena_class_context(Some(&k)))
    else {
        return;
    };
    let slice = settings.cloud_slice();
    let time = slice
        .arena_time_slice
        .clone()
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "last-patch".to_string());
    let key = format!("{class_ctx}@{time}");
    let Some((need_normal, need_ug)) = stores.claim_arena_class_fetch(&class_ctx, &key) else {
        return;
    };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let stores_bg = Arc::clone(&stores);
        let ctx_key = class_ctx.clone();
        let fetched = tauri::async_runtime::spawn_blocking(move || {
            let http = stores_bg.http();
            // 锁外在工作副本上出网，回来再提交（AR-01 / FN-D-02）
            let mut round = stores_bg.cloud_working_copy();
            let normal = need_normal
                .then(|| {
                    round
                        .service
                        .arena_card_stats(http.as_ref(), "arena", &ctx_key)
                })
                .flatten();
            let ug = need_ug
                .then(|| {
                    round
                        .service
                        .arena_card_stats(http.as_ref(), "underground", &ctx_key)
                })
                .flatten();
            Some((round, normal, ug))
        })
        .await
        .ok()
        .flatten();
        let Some((round, normal, ug)) = fetched else {
            return;
        };
        let fetched = (normal, ug);
        let committed = stores.commit_cloud_round(round, false, || {
            stores.finish_arena_class_fetch(
                &class_ctx,
                &key,
                (need_normal, need_ug),
                fetched,
                Clock::System.now_ms(),
            )
        });
        if committed == Some(true) {
            stores.bump_arena_revision();
            crate::app::broadcast(&handle);
        }
    });
}

/// 拉一轮云统计（TS `refreshCloudStats`）。
pub async fn refresh_cloud_stats(app: &AppHandle) {
    let Some(stores) = stores_of(app) else { return };
    if stores.cloud_refreshing.swap(true, Ordering::AcqRel) {
        return;
    }
    let stores_bg = Arc::clone(&stores);
    let settings = settings_snapshot(app);
    let done = tauri::async_runtime::spawn_blocking(move || {
        refresh_cloud_stats_blocking(&stores_bg, &settings)
    })
    .await
    .unwrap_or(false);
    stores.cloud_refreshing.store(false, Ordering::Release);
    if done {
        // 竞技场派生系列可能换过快照（`apply_arena_discover_pool`）
        sync_engine_cards(app, CardsDb::locale_of(&settings_snapshot(app).lang));
        // 先取出发现池再进引擎锁（持着存储锁不得取引擎）
        let discover = stores.arena_discover_ids();
        if let Some(ctx) = app.try_state::<AppContext>() {
            ctx.engine()
                .with(|e| apply_arena_discover(e, discover.as_deref()));
        }
        crate::app::broadcast(app);
    }
}

/// 一轮云统计的同步体（阻塞；测试可直接调）。返回是否该广播。
///
/// AR-01 / FN-D-02：先取服务工作副本（短持锁），**全部出网在副本上、锁外**做完，最后在
/// `cloud_config` 锁内核对代际、一次提交进 `cloud` / `cloud_state` / `meta`。期间改云设置
/// （[`Stores::apply_cloud_settings`]）不再等这一轮；代际变了这一轮整体作废、返回 `false`。
pub fn refresh_cloud_stats_blocking(stores: &Stores, settings: &SettingsSnapshot) -> bool {
    if !settings.cloud_stats_enabled {
        return false;
    }
    let http = stores.http();
    let now = Clock::System.now_ms();
    let mut round = stores.cloud_working_copy();
    let c = &mut round.service;
    // 补丁信息：竞技场时间窗与原型库过期判定都靠它
    let arena_patch = c.load_arena_meta_patch(http.as_ref());
    let constructed_patch = c.load_constructed_meta_patch(http.as_ref());
    let patch_date_ms = hm_data::arena::season::arena_patch_date_ms(
        arena_patch.as_ref().map(|p| p.date.as_str()),
        now,
    );
    // 构筑明细的四项入参来自对局引擎（当前卡组 / 先后手与对阵 / 环境与职业），
    // 由 `crate::app::schedule_constructed_deck_refresh` 在每帧下发时写进来。
    let input = read_or_recover(&stores.cloud_state)
        .constructed_input
        .clone();
    let mut resolved = hm_data::cloud::orchestrate::resolve_arena_cloud_slice(
        &settings.cloud_slice(),
        patch_date_ms,
        now,
    );
    // 构筑环境（standard / wild）设置页没有，由对局 formatType 注入
    if !input.format.is_empty() {
        resolved.constructed_format = Some(input.format.clone());
    }
    c.configure_slice(&resolved);
    let bg = c.bg_hero_stats(http.as_ref());
    // WP-4C（F1-07）：饰品统计（`enabled` 为假时服务直接返回 None，不出网）
    let bg_trinkets = c.bg_trinket_stats(http.as_ref());
    let arena = c.arena_card_stats(http.as_ref(), "arena", "global");
    let arena_ug = c.arena_card_stats(http.as_ref(), "underground", "global");
    let archetypes = c.constructed_archetypes(http.as_ref());
    let arena_class = c.arena_class_stats(http.as_ref(), "arena");
    let arena_class_ug = c.arena_class_stats(http.as_ref(), "underground");
    let arena_discover = c.arena_discover_pool(http.as_ref());
    let constructed = c.get_constructed_card_stats(
        http.as_ref(),
        &input.preferred_card_ids,
        (!input.mulligan.is_empty()).then_some(&input.mulligan),
        Some(input.hero_class.as_str()).filter(|k| !k.is_empty()),
    );
    let has_constructed = constructed.stats.as_ref().is_some_and(|m| !m.is_empty());
    let sizes = CloudFetchSizes {
        bg: bg.as_ref().map_or(0, IndexMap::len),
        arena: arena.as_ref().map_or(0, IndexMap::len),
        arena_ug: arena_ug.as_ref().map_or(0, IndexMap::len),
        archetypes: archetypes.as_ref().map_or(0, IndexMap::len),
        constructed: has_constructed,
    };
    let (service_updated, service_stale, degraded) =
        (c.updated_at, c.stale_updated_at, c.cloud_degraded());
    let outcome = CloudRefreshOutcome::from_round(
        sizes,
        constructed.constructed_source_updated_at,
        constructed.constructed_updated_at,
        service_updated,
        service_stale,
    );
    if let Some(ids) = arena_discover.as_ref().filter(|v| !v.is_empty()) {
        // 引擎侧的发现池过滤（CR-56）：同样与切片无关，出了阻塞线程后挂进引擎
        write_or_recover(&stores.cloud_state).arena_discover_ids = Some(ids.clone());
        // 与切片无关的全局派生：不随代际作废，照旧在提交前做（锁外读盘重建快照）
        if stores.with_cards_mut(|db| db.apply_arena_discover_pool(ids)) {
            // 派生竞技场系列变了 → 池子缓存要作废：只读快照整份换新
            // （挂进引擎那一步由 `refresh_cloud_stats` 出了阻塞线程后做）
            stores.refresh_cards_snapshot(CardsDb::locale_of(&settings.lang));
            stores.bump_arena_revision();
        }
    }
    let committed = stores.commit_cloud_round(round, true, || {
        let mut state = write_or_recover(&stores.cloud_state);
        state.degraded = degraded;
        if let Some(p) = constructed_patch.as_ref().and_then(|p| p.version.clone()) {
            state.upstream_constructed_patch = Some(p);
        }
        if let Some(ms) = patch_date_ms {
            if state.arena_patch_start_ms != Some(ms) {
                state.arena_patch_start_ms = Some(ms);
                stores.bump_arena_revision();
            }
        }
        if outcome.action == CloudRoundAction::RetryAll {
            state.retry.next_delay_ms();
            tracing::warn!("[cloud] 本轮全失败，进入退避重试");
            // B4-07：可能是系统代理刚变（开机自启早于代理软件）——下一轮出网前立即重新比对
            stores.recheck_system_proxy();
            // 全失败：只推进退避，不抬云代际（与改前同口径）
            return false;
        }
        if bg.is_some() {
            state.bg_heroes = bg;
        }
        if bg_trinkets.is_some() {
            state.bg_trinkets = bg_trinkets;
        }
        let fresh_arena_tables = arena.is_some() || arena_ug.is_some();
        if arena.is_some() {
            state.arena_cards = arena;
        }
        if arena_ug.is_some() {
            state.arena_ug_cards = arena_ug;
        }
        if arena_class.as_ref().is_some_and(|m| !m.is_empty()) {
            state.arena_class_normal = arena_class;
        }
        if arena_class_ug.as_ref().is_some_and(|m| !m.is_empty()) {
            state.arena_class_ug = arena_class_ug;
        }
        // TS `refreshCloudStats`：新一轮全职业表到手时职业分表一并作废，
        // 随后由 `ensure_arena_class_stats` 按当前英雄职业重拉。整轮都没拿到新数据
        // 就别清——清了只是把上一轮的好数据丢掉，下一轮照样拉不到。
        if fresh_arena_tables {
            state.arena_by_class_normal.clear();
            state.arena_by_class_ug.clear();
            state.arena_class_fetch_key.clear();
            // 新一轮全局表到手：上游可能已补上职业表，冷却一并作废（至多 12 h 一次）
            state.arena_class_failed_at.clear();
        }
        if archetypes.is_some() {
            state.archetypes = archetypes;
        }
        state.constructed_format.clone_from(&input.format);
        state.constructed_deck_key = hm_data::cloud::parse::build_constructed_refresh_key(
            &input.preferred_card_ids,
            &input.mulligan,
            &input.format,
            &input.hero_class,
        );
        let mut merge_meta = None;
        if has_constructed {
            state.constructed_loaded = true;
            state.constructed_selection = constructed.selection.clone();
            merge_meta = constructed.stats.as_ref();
        }
        state.stats_updated_at = outcome.updated_at;
        state.stats_fetched_at = outcome.fetched_at;
        // CR-33 遗留：陈旧缓存的落盘时间可能在未来（时钟回拨后保留原值，见 `clamp_fetched_at`），
        // 界面拿它显示「缓存于 …」，夹到不晚于 now，免得出现「未来时刻」。
        state.stats_stale_at = clamp_not_after(outcome.stale_at, now as f64);
        match outcome.action {
            CloudRoundAction::Done => state.retry.reset(),
            CloudRoundAction::RetryPartial => {
                state.retry.next_delay_ms();
            }
            CloudRoundAction::RetryAll => {}
        }
        drop(state);
        // meta 在 cloud_state 之前（锁序），先放掉状态锁再合并。
        // 整轮换（TS 的 `reloadLocalMetaStats(); mergeExternal(..)`）：上一轮的云端卡不残留
        if let Some(map) = merge_meta {
            write_or_recover(&stores.meta).replace_external(map);
            stores.bump_meta_revision();
        }
        true
    });
    match committed {
        // 代际变了：整轮作废
        None => false,
        Some(bump) => {
            if bump {
                stores.revisions.bump_cloud_generation();
            }
            true
        }
    }
}

/// 时间戳夹到不晚于 `now`（CR-33 遗留：界面上的「缓存于 …」不能是未来时刻）。
#[must_use]
pub fn clamp_not_after(at: Option<f64>, now: f64) -> Option<f64> {
    at.map(|v| v.min(now))
}

/// 战棋榜：只在战棋对局里刷，每区最多 4 页，成功后 60 min 内不再刷。
pub fn spawn_leaderboard_loop(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut ticker =
            tokio::time::interval(std::time::Duration::from_millis(LEADERBOARD_TICK_MS));
        // 退避 / 休眠后不补拍（C6）：休眠唤醒后只补一拍，不连发一串刷榜
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            let Some(ctx) = handle.try_state::<AppContext>() else {
                continue;
            };
            if ctx.with(|c| c.is_quitting) {
                return;
            }
            // 模式判定在退避判定之前：非战棋时连时间戳都不该被碰
            // C1-05 / S5：读引擎发布的事实，不取 `Ctx`、不等引擎锁
            let (bg_present, game_type) = ctx.engine().facts().bg_leaderboard_probe();
            if !hm_data::cloud::orchestrate::bg_leaderboard_wanted(bg_present, game_type.as_deref())
            {
                continue;
            }
            let stores = ctx.stores();
            let now = Clock::System.now_ms();
            // B3-11：Duo 局查 Duo 榜；手上的榜模式不符时不等退避，立即重拉
            let duo = hm_core::game_type::is_battlegrounds_duo(game_type.as_deref());
            let blocked = stores.with_cloud_state(|s| {
                s.leaderboard_duo == duo
                    && hm_data::cloud::orchestrate::bg_leaderboard_refresh_blocked(
                        now,
                        s.leaderboard_fetched_at,
                        s.leaderboard_failed_at,
                    )
            });
            if blocked {
                continue;
            }
            let stores_bg = Arc::clone(&stores);
            let ok = tauri::async_runtime::spawn_blocking(move || {
                refresh_leaderboard_blocking(&stores_bg, now, duo)
            })
            .await
            .unwrap_or(false);
            if ok {
                crate::app::broadcast(&handle);
            }
        }
    });
}

/// 四个大区并行拉取（阻塞体）。
fn refresh_leaderboard_blocking(stores: &Stores, now: i64, duo: bool) -> bool {
    use hm_data::cloud::leaderboard as lb;
    let http = stores.http();
    let mut pages = Vec::new();
    for region in lb::BG_LEADERBOARD_REGIONS {
        if let Some(rows) = lb::fetch_bg_leaderboard_region_for(
            http.as_ref(),
            region,
            lb::BG_LEADERBOARD_MAX_PAGES,
            duo,
        ) {
            pages.push(rows);
        }
    }
    let merged = lb::merge_bg_leaderboard_rows(&pages);
    let mut state = write_or_recover(&stores.cloud_state);
    if state.leaderboard_duo != duo {
        // 换了模式：旧榜是另一张，失败也不能拿它去查对手 MMR
        state.leaderboard_rows.clear();
        state.leaderboard_fetched_at = 0;
        state.leaderboard_duo = duo;
    }
    if merged.is_empty() {
        state.leaderboard_failed_at = now;
        tracing::warn!("[cloud] 战棋榜四区全失败");
        return false;
    }
    state.leaderboard_rows = merged;
    state.leaderboard_fetched_at = now;
    state.leaderboard_failed_at = 0;
    true
}

/// 内存侧车三选一的面卡 → 礼包子卡（TS `bootArena` 里传给 `setPackageMembersOf` 的闭包）。
#[derive(Debug)]
struct ChoicePackageMembers {
    choices: Vec<String>,
    packages: Vec<Vec<String>>,
}

impl hm_data::arena::store::PackageMembers for ChoicePackageMembers {
    fn members_of(&self, face_card_id: &str) -> Option<Vec<String>> {
        let idx = self.choices.iter().position(|c| c == face_card_id)?;
        self.packages.get(idx).cloned()
    }
}

/// 当拍的 `arenaChoices` / `arenaPackages` → 礼包映射（CR-25）。
///
/// 与 TS 同一门槛：**两者都恰好 3 项**才给映射，否则清空（`None`）——
/// 陈旧或残缺的候选不能把别的礼包子卡塞进 picks。
#[must_use]
pub fn arena_package_members(
    choices: Option<&[String]>,
    packages: Option<&[Vec<String>]>,
) -> Option<Arc<dyn hm_data::arena::store::PackageMembers>> {
    let (Some(choices), Some(packages)) = (choices, packages) else {
        return None;
    };
    if choices.len() != 3 || packages.len() != 3 {
        return None;
    }
    Some(Arc::new(ChoicePackageMembers {
        choices: choices.to_vec(),
        packages: packages.to_vec(),
    }))
}

/// 单测用：在临时 userData 目录上开一整套真存储（随包数据目录指向仓库的 `data/`）。
#[cfg(test)]
#[must_use]
pub fn test_stores(user_data: &Path) -> Arc<Stores> {
    let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    Stores::open(
        StorePaths::new(user_data, &bundled),
        &SettingsSnapshot::default(),
    )
}

/// 单测用：直接把一小撮卡塞进卡库（绕开下载）。
#[cfg(test)]
pub fn test_load_cards(stores: &Stores, wire: &Value) {
    let rows: Vec<hm_data::cards::CardDataWire> =
        serde_json::from_value(wire.clone()).expect("卡库夹具");
    stores.with_cards_mut(|db| db.load_from_array(rows.clone()));
    // 只读快照同步换新（`cards_snapshot` 的消费方也要看得见这批卡）
    let mut ro = new_cards_db(stores.paths());
    ro.load_from_array(rows);
    stores.publish_cards_snapshot(Arc::new(ro));
}

/// 锁序回归（A2-04 = C1-02）：死锁判定一律限时，修复回退时超时变红而不是把 CI 挂死。
#[cfg(test)]
#[path = "stores_lock_tests.rs"]
mod lock_tests;

#[cfg(test)]
mod tests {
    use super::{
        test_load_cards, test_stores, ArenaOfferInput, ConstructedInput, FirestoneRefreshOutcome,
        StorePaths, Stores,
    };
    use crate::stores::SettingsSnapshot;
    use indexmap::IndexMap;
    use serde_json::json;
    use std::sync::Arc;

    fn open(dir: &std::path::Path) -> std::sync::Arc<Stores> {
        test_stores(dir)
    }

    fn record(ts: i64) -> serde_json::Value {
        json!({
            "ts": ts,
            "result": "WON",
            "gameType": "GT_RANKED",
            "myClass": "MAGE",
            "oppClass": "DRUID",
            "formatType": "FT_STANDARD",
            "sourceKey": format!("test:{ts}"),
        })
    }

    /// 写一份衍生关系文件并把 mtime 钉到 `mtime_s`（epoch 秒）。`entries` 条母卡各带一张衍生卡。
    fn write_related(path: &std::path::Path, entries: usize, mtime_s: u64) {
        let mut children = serde_json::Map::new();
        let mut parents = serde_json::Map::new();
        for i in 0..entries {
            let parent = 1000 + i as i64;
            let kid = 2000 + i as i64;
            children.insert(parent.to_string(), json!([kid]));
            parents.insert(kid.to_string(), json!(parent));
        }
        std::fs::create_dir_all(path.parent().expect("父目录")).expect("建目录");
        std::fs::write(
            path,
            serde_json::to_string(&json!({ "children": children, "parents": parents }))
                .expect("序列化"),
        )
        .expect("写关系");
        let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(mtime_s);
        std::fs::File::options()
            .write(true)
            .open(path)
            .and_then(|f| f.set_modified(when))
            .expect("设 mtime");
    }

    /// CR-57：衍生关系在全部合法候选里按 mtime 择优（TS `loadRelated`）。旧实现「用户目录优先」：
    /// 老用户缓存会永久遮蔽新版安装包里更新的内置快照。
    #[test]
    fn related_picks_newest_candidate_over_stale_user_cache() {
        let dir = tempfile::tempdir().expect("临时目录");
        let user = dir.path().join("user");
        let bundled = dir.path().join("bundled");
        // 旧 Rust 版写在 userData 根下的缓存（1 组，2020 年）vs 新装包的内置快照（3 组，2026 年）
        write_related(&user.join("related-cards.json"), 1, 1_600_000_000);
        write_related(&bundled.join("related-cards.json"), 3, 1_780_000_000);
        let db = super::new_cards_db(&StorePaths::new(&user, &bundled));
        assert_eq!(db.related_entry_count(), 6, "更新的内置快照胜出");
    }

    /// CR-57（R2）：用户侧缓存在 TS 同形路径 `<userData>/cards/related-cards.json`；
    /// 比内置新时照样胜出，刷新也写到这里。
    #[test]
    fn related_reads_ts_path_under_cards_and_saves_there() {
        let dir = tempfile::tempdir().expect("临时目录");
        let user = dir.path().join("user");
        let bundled = dir.path().join("bundled");
        write_related(&bundled.join("related-cards.json"), 3, 1_600_000_000);
        write_related(
            &user.join("cards").join("related-cards.json"),
            2,
            1_700_000_000,
        );
        let paths = StorePaths::new(&user, &bundled);
        let db = super::new_cards_db(&paths);
        assert_eq!(db.related_entry_count(), 4, "TS 版写下的较新缓存胜出");
        assert_eq!(
            super::user_related_file(&paths),
            user.join("cards").join("related-cards.json")
        );
    }

    /// C1-01 / C2-06 运行期契约：生产的 `cardsDb`（每个来源都有值、正在下载）键集必须等于
    /// 契约类型 `CardsDbVM` 的字段表（Rust 真源 `test_support::contract_fields`）——`downloadedBytes` /
    /// `totalBytes` 就是这样漏掉的。
    #[test]
    fn cards_db_vm_covers_every_ts_field() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        s.with_cards_mut(|db| {
            db.status = hm_data::cards::db::CardsDbStatus::Downloading;
            db.error = Some("boom".to_string());
            db.source = Some(hm_data::cards::db::CardsDbSource::Bundled);
            db.build = Some(1);
            db.last_related_error = Some(hm_data::cards::db::RelatedErrorInfo {
                message: "x".to_string(),
                page: Some(1),
                attempts: Some(2),
            });
            db.firestone_version = Some("v1".to_string());
            db.latest_build = Some(1);
        });
        s.note_cards_progress(Some((1024, Some(4096))));
        // 游戏 build 高于卡库 build（B2-09）：gameBuild 也要在；试过一次追版本后给下次重试时刻（IR-E-13）
        s.note_game_build(Some(2));
        assert!(s.claim_cards_catchup(1_800_000_000_000));
        let vm = serde_json::to_value(s.cards_db_vm()).expect("序列化");
        let got: std::collections::BTreeSet<String> =
            vm.as_object().expect("对象").keys().cloned().collect();
        let want = crate::test_support::contract_fields::<hm_core::types::CardsDbVM>();
        assert_eq!(
            got, want,
            "生产 cardsDb 与契约类型 CardsDbVM 的字段表不一致"
        );
        assert_eq!(vm["downloadedBytes"], json!(1024));
        assert_eq!(vm["totalBytes"], json!(4096));
    }

    /// C2-06：首启下载 20 MB 卡库时状态页要看得到字节进度——下载在途时 `cardsDb` 带
    /// `downloadedBytes`（有总长再带 `totalBytes`），下载结束即撤掉；旧实现传空进度闭包，
    /// `cards.downloadingBytes` / `cards.downloadingProgress` 两个文案永远不可达。
    /// 强制刷新时闸门先拦下的是下载前补探 build 的那次请求（IR-C-09-r1），
    /// 这时也必须已进入下载（int-r6）。
    #[test]
    fn card_download_progress_reaches_the_frame() {
        use crate::test_support::GatedHttp;
        use std::time::Duration;
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = open(dir.path());
        let (http, entered) = GatedHttp::failing();
        let loader = {
            let stores = std::sync::Arc::clone(&stores);
            let http = std::sync::Arc::clone(&http);
            std::thread::spawn(move || stores.load_cards(http.as_ref(), "enUS", true))
        };
        entered
            .recv_timeout(Duration::from_secs(10))
            .expect("下载请求没发出去");
        let vm = stores.cards_db_vm();
        assert_eq!(vm.status, hm_core::types::CardsDbStatus::Downloading);
        assert_eq!(vm.downloaded_bytes, Some(0), "下载一开始就报 0 字节");
        assert_eq!(vm.total_bytes, None, "总长未知时不编一个");
        http.open();
        loader.join().expect("加载线程");
        let vm = stores.cards_db_vm();
        assert_eq!(vm.downloaded_bytes, None, "下载结束撤掉进度");
        assert_eq!(vm.total_bytes, None);
    }

    /// AR-02：卡库下载期间（HTTP 桩卡在闸门上）另一线程 100 ms 内读得到卡库状态，
    /// 且看到的是 `downloading`。以前整段 `load` 在 `RwLock` 写锁里，读者要等满 8 s + 3×15 s。
    /// 闸门先拦下的是下载前补探 build 的请求（IR-C-09-r1），这段出网同样算下载中（int-r6）。
    #[test]
    fn card_download_does_not_block_readers() {
        use crate::test_support::{within, GatedHttp};
        use std::time::Duration;
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = open(dir.path());
        let (http, entered) = GatedHttp::failing();
        let loader = {
            let stores = std::sync::Arc::clone(&stores);
            let http = std::sync::Arc::clone(&http);
            std::thread::spawn(move || stores.load_cards(http.as_ref(), "enUS", true))
        };
        entered
            .recv_timeout(Duration::from_secs(10))
            .expect("下载请求没发出去");
        let reader = std::sync::Arc::clone(&stores);
        let read = within(Duration::from_millis(100), move || {
            reader.cards_db_vm().status
        });
        let busy = within(Duration::from_millis(100), {
            let reader = std::sync::Arc::clone(&stores);
            move || reader.with_cards(|db| db.count())
        });
        http.open();
        loader.join().expect("加载线程");
        let (status, elapsed) = read.expect("下载期间读卡库状态被写锁挡住（>100 ms）");
        assert!(elapsed < Duration::from_millis(100), "{elapsed:?}");
        assert_eq!(status, hm_core::types::CardsDbStatus::Downloading);
        assert!(busy.is_some(), "下载期间查卡被挡住");
        // 下载失败且无缓存：落到 Error，读者随后看得到
        assert_ne!(
            stores.cards_db_vm().status,
            hm_core::types::CardsDbStatus::Downloading
        );
    }

    /// AR-01 / FN-D-02：云刷新一轮在出网（HTTP 桩卡在闸门上）时，改云设置 100 ms 内返回；
    /// 那一轮随后因代际变化整体作废，不把旧设置下的结果（这里是退避计数）写进新状态。
    /// 以前 `sync_cloud_stats` 要在调用线程上 `with_cloud`，等满整轮（单端点 15 s × 8）。
    #[test]
    fn cloud_settings_change_does_not_wait_for_refresh_round() {
        use crate::test_support::{within, GatedHttp};
        use std::time::Duration;
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = open(dir.path());
        let (http, entered) = GatedHttp::failing();
        stores.set_http_for_test(http.clone());
        let on = SettingsSnapshot {
            cloud_stats_enabled: true,
            ..SettingsSnapshot::default()
        };
        stores.apply_cloud_settings(&on);
        let round = {
            let stores = std::sync::Arc::clone(&stores);
            let on = on.clone();
            std::thread::spawn(move || super::refresh_cloud_stats_blocking(&stores, &on))
        };
        entered
            .recv_timeout(Duration::from_secs(10))
            .expect("云刷新没出网");
        let off = SettingsSnapshot::default();
        let applied = within(Duration::from_millis(100), {
            let stores = std::sync::Arc::clone(&stores);
            move || stores.apply_cloud_settings(&off)
        });
        http.open();
        let broadcast = round.join().expect("刷新线程");
        assert!(
            applied.is_some(),
            "云刷新出网期间改云设置被服务锁挡住（>100 ms）"
        );
        assert!(!broadcast, "代际已变的一轮不该提交");
        assert_eq!(
            stores.with_cloud_state(|s| s.retry.fail_count()),
            0,
            "作废的一轮把退避写进了新状态"
        );
    }

    /// 批 2 遗留（TS 三处 `reloadLocalMetaStats` 之一）：关掉云统计时已合并的云端 meta 要退回纯本地。
    #[test]
    fn turning_cloud_off_restores_local_meta() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = open(dir.path());
        let mut map = indexmap::IndexMap::new();
        map.insert(
            "CS2_029".to_string(),
            hm_data::meta::MetaCardStats {
                wr: Some(55.0),
                wr_n: Some(1000.0),
                ..hm_data::meta::MetaCardStats::default()
            },
        );
        super::write_or_recover(&stores.meta).merge_external(&map);
        assert!(stores.with_meta(hm_data::meta::MetaStatsDb::has_external));
        let before = stores.meta_revision();
        stores.apply_cloud_settings(&SettingsSnapshot::default());
        assert!(
            !stores.with_meta(hm_data::meta::MetaStatsDb::has_external),
            "关云统计后云端 meta 还挂着"
        );
        assert!(
            stores.meta_revision() > before,
            "meta 版本号没抬，界面不会重算"
        );
    }

    /// CR-33 遗留：陈旧回落所用缓存的 `fetchedAt` 在未来（时钟回拨）时，
    /// 界面用的 `stats_stale_at` 夹到不晚于 now。
    #[test]
    fn stale_cache_time_shown_in_ui_is_not_in_the_future() {
        use crate::test_support::GatedHttp;
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = open(dir.path());
        let (http, _entered) = GatedHttp::failing();
        http.open();
        stores.set_http_for_test(http);
        let on = SettingsSnapshot {
            cloud_stats_enabled: true,
            ..SettingsSnapshot::default()
        };
        stores.apply_cloud_settings(&on);
        let name = stores
            .cloud_working_copy()
            .service
            .current_slice_cache_keys()[1]
            .clone();
        assert!(name.starts_with("bg-hero-stats-"), "{name}");
        let future = hm_data::clock::system_now_ms() as f64 + 24.0 * 3600.0 * 1000.0;
        std::fs::create_dir_all(&stores.paths().cloud_cache).expect("建目录");
        std::fs::write(
            stores.paths().cloud_cache.join(format!("{name}.json")),
            json!({
                "fetchedAt": future,
                "data": { "lastUpdated": 1_700_000_000, "heroStats": [
                    { "heroCardId": "BG_HERO_A", "averagePosition": 3.42, "dataPoints": 1000 }
                ] }
            })
            .to_string(),
        )
        .expect("写缓存");
        assert!(super::refresh_cloud_stats_blocking(&stores, &on));
        let now = hm_data::clock::system_now_ms() as f64;
        let stale = stores
            .with_cloud_state(|s| s.stats_stale_at)
            .expect("陈旧回落应记 stale_at");
        assert!(stale <= now, "stale_at 在未来：{stale} > {now}");
        assert!(
            stores.with_cloud_state(|s| s.bg_heroes.is_some()),
            "陈旧数据要回落上屏"
        );
    }

    /// CR-56：云刷新拿到的竞技场发现池要挂进对局引擎（TS `tracker.setArenaDiscoverIds`），
    /// 否则发现池过滤恒关。离线时走陈旧缓存回落，同样生效；新装配的引擎也补挂。
    #[test]
    fn arena_discover_pool_reaches_engine_tracker() {
        use crate::test_support::GatedHttp;
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = open(dir.path());
        let (http, _entered) = GatedHttp::failing();
        http.open();
        stores.set_http_for_test(http);
        let on = SettingsSnapshot {
            cloud_stats_enabled: true,
            ..SettingsSnapshot::default()
        };
        stores.apply_cloud_settings(&on);
        std::fs::create_dir_all(&stores.paths().cloud_cache).expect("建目录");
        std::fs::write(
            stores
                .paths()
                .cloud_cache
                .join("arena-discover-latest.json"),
            json!({
                "fetchedAt": hm_data::clock::system_now_ms() as f64 - 1000.0,
                "data": { "cards": [{ "cardId": "CORE_CS2_029" }, { "cardId": "EX1_001" }] }
            })
            .to_string(),
        )
        .expect("写缓存");
        let _ = super::refresh_cloud_stats_blocking(&stores, &on);
        let mut engine = crate::engine::Engine::new(
            stores.cards_snapshot(),
            "zhCN",
            &stores.paths().bundled_data.join("rules"),
        );
        assert_eq!(engine.tracker().arena_discover_pool_size(), 0);
        super::sync_engine_arena_discover(&stores, &mut engine);
        assert!(
            engine.tracker().arena_discover_pool_size() >= 2,
            "发现池没挂进引擎"
        );
    }

    /// CR-37：手动填 socks5 代理时，出网真的走 SOCKS5 握手（而不是把它当 HTTP 代理）。
    #[cfg(feature = "reqwest-net")]
    #[test]
    fn manual_socks5_proxy_speaks_socks() {
        use std::io::Read as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("监听");
        let port = listener.local_addr().expect("端口").port();
        listener.set_nonblocking(true).expect("非阻塞");
        let server = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while std::time::Instant::now() < deadline {
                if let Ok((mut conn, _)) = listener.accept() {
                    let _ = conn.set_nonblocking(false);
                    let _ = conn.set_read_timeout(Some(std::time::Duration::from_secs(3)));
                    let mut first = [0u8; 1];
                    return conn.read_exact(&mut first).ok().map(|()| first[0]);
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            None
        });
        let settings = SettingsSnapshot {
            proxy_mode: "manual".to_string(),
            proxy_url: format!("socks5://127.0.0.1:{port}"),
            ..SettingsSnapshot::default()
        };
        let http = super::build_http_client(&settings);
        let req = hm_data::net::http_client::HttpRequest::new(
            "https://example.invalid/",
            1024,
            std::time::Duration::from_secs(3),
        );
        let _ = http.fetch_bytes_limited(&req);
        assert_eq!(
            server.join().expect("线程"),
            Some(0x05),
            "首字节应是 SOCKS5 版本号"
        );
    }

    #[test]
    fn cloud_loop_survives_refresh_generation_bumps() {
        // CR-30：每轮刷新都抬 cloud_generation，循环不能因此自行退出
        let rev = super::Revisions::default();
        rev.bump_cloud_generation(); // sync_cloud_stats 的重配
        let epoch = rev.begin_cloud_loop();
        assert!(rev.cloud_loop_current(epoch));
        rev.bump_cloud_generation(); // 第一轮刷新成功
        rev.bump_cloud_generation(); // 第二轮
        assert!(rev.cloud_loop_current(epoch), "刷新落地不应让循环退出");
        // 重新 sync（开关 / 切片变化）才让旧循环退出
        let next = rev.begin_cloud_loop();
        assert!(!rev.cloud_loop_current(epoch));
        assert!(rev.cloud_loop_current(next));
    }

    #[test]
    fn opens_every_store_and_reports_no_issue_on_fresh_dir() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        assert!(s.store_issues().is_empty(), "全新目录不该有存档问题");
        assert_eq!(s.matches_revision(), 0);
        assert_eq!(s.with_matches(|m| m.len()), 0);
        assert!(s.pending_match_writes_vm().is_none());
    }

    /// C8：本次运行没能保存的对局——重试队列判 `invalid` 永久失败（`pendingMatchWrites.failed` 加一）记一局；
    /// exhausted（暂停重试，写盘恢复 / 下次启动还会重投）不算；持久化线程投递 panic 报来的局数照加，0 局不记。
    #[test]
    fn lost_matches_count_abandoned_writes_and_dropped_drains() {
        use hm_data::matches::pending::{FailedMatchReason, MatchDeliverOutcome};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        assert!(s.lost_matches_vm().is_none(), "一局没丢时缺省");
        let rec = hm_core::types::MatchRecord {
            ts: 1,
            result: "WON".to_string(),
            ..hm_core::types::MatchRecord::default()
        };
        s.enqueue_failure(
            &rec,
            false,
            5,
            MatchDeliverOutcome::Permanent,
            Some(FailedMatchReason::Exhausted),
        );
        assert!(s.lost_matches_vm().is_none(), "exhausted 还会重投，不算丢");
        s.enqueue_failure(
            &rec,
            false,
            1,
            MatchDeliverOutcome::Permanent,
            Some(FailedMatchReason::Invalid),
        );
        let vm = s.lost_matches_vm().expect("放弃了一局");
        assert_eq!(vm.count, 1);
        assert!(vm.last_at > 0, "记下判定时刻");
        assert_eq!(
            s.pending_match_writes_vm().expect("有失败").failed,
            1,
            "与状态页的永久失败数同步涨"
        );
        s.note_lost_matches(0, 5);
        assert_eq!(s.lost_matches_vm().expect("仍在").count, 1, "0 局不记");
        s.note_lost_matches(2, 1_700_000_000_000);
        let vm = s.lost_matches_vm().expect("仍在");
        assert_eq!((vm.count, vm.last_at), (3, 1_700_000_000_000));
    }

    #[test]
    fn synthetic_firestone_install_persists_and_hot_swaps_both_card_dbs() {
        let tmp = tempfile::tempdir().expect("临时目录");
        let user = tmp.path().join("user");
        let bundled = tmp.path().join("bundled");
        std::fs::create_dir_all(&bundled).expect("bundled");
        let stores = Stores::open(
            StorePaths::new(&user, &bundled),
            &SettingsSnapshot::default(),
        );
        let root = tmp.path().join("firestone-extension");
        let files = root.join("999.1.0").join("Files");
        std::fs::create_dir_all(&files).expect("files");
        std::fs::write(
            files.join("64.fixture.js"),
            r#"
CardIds["Parent"] = "PARENT_1";
CardIds["Child"] = "CHILD_1";
CardIds["Gift"] = "GIFT_1";
const DARK_GIFTS = [cards.CardIds.Gift];
exports.RELATED_CARDS_DATA = {
  [cards.CardIds.Parent]: [cards.CardIds.Child],
};
"#,
        )
        .expect("related fixture");
        std::fs::write(
            files.join("main.fixture.js"),
            r#"const endpoint = "https://static.zerotoheroes.com/api/arena/stats/cards/%modeFilter%";"#,
        )
        .expect("main fixture");

        let outcome = stores.refresh_firestone_pack_from_roots(std::slice::from_ref(&root));
        assert!(
            matches!(
                outcome,
                FirestoneRefreshOutcome::Updated {
                    ref version,
                    related_sources: 1,
                    groups: 1
                } if version == "999.1.0"
            ),
            "{outcome:?}"
        );
        let persisted = user.join("cards").join("firestone-pack.json");
        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&persisted).expect("persisted pack"))
                .expect("pack json");
        assert_eq!(json["version"], "999.1.0");
        assert!(json["endpoints"]["arenaCards"].is_string());
        assert_eq!(
            stores
                .with_cards(|db| db.firestone_version.clone())
                .as_deref(),
            Some("999.1.0")
        );
        assert_eq!(
            stores.cards_snapshot().firestone_version.as_deref(),
            Some("999.1.0")
        );

        let second = stores.refresh_firestone_pack_from_roots(std::slice::from_ref(&root));
        assert!(matches!(second, FirestoneRefreshOutcome::Skipped(_)));
    }

    /// B4-13：用户覆盖文件（原型库 / 本地 meta / 云端点）被记事本另存成 ANSI 时照样读——
    /// 旧实现 `read_to_string` 整份失败，覆盖静默失效、回落内置。
    #[test]
    fn user_override_json_with_non_utf8_bytes_is_read_lossily() {
        let dir = tempfile::tempdir().expect("临时目录");
        let user = dir.path().join("user");
        let bundled = dir.path().join("bundled");
        std::fs::create_dir_all(&user).expect("mkdir");
        std::fs::create_dir_all(&bundled).expect("mkdir");
        let mut body = br#"{"archetypes":[{"name":""#.to_vec();
        body.extend_from_slice(&[0xd5, 0xc5, 0xc8, 0xfd]); // GBK「张三」
        body.extend_from_slice(br#""}]}"#);
        std::fs::write(user.join("archetypes.json"), &body).expect("写用户文件");
        std::fs::write(bundled.join("archetypes.json"), r#"{"archetypes":[]}"#).expect("写内置");
        let paths = StorePaths::new(&user, &bundled);
        let (got, lossy) = super::user_then_bundled(&paths, "archetypes.json");
        assert_eq!(got.len(), 2, "用户文件不能因为一个非 UTF-8 字节整份被忽略");
        assert!(got[0].0.contains("user"));
        assert!(lossy, "用户文件有损读要报出来（IR-C-06）");
    }

    /// IR-C-06：用户可编辑的配置文件（这里是 GBK 另存的 `archetypes.json`）有损读入后进存档问题，
    /// 标明文件；旧实现只写一行 warn，状态页的存档问题一栏空白。改回 UTF-8 后重开即消失。
    #[test]
    fn lossy_user_config_file_is_reported_as_a_store_issue() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut body = br#"{"archetypes":[{"name":""#.to_vec();
        body.extend_from_slice(&[0xd5, 0xc5, 0xc8, 0xfd]); // GBK「张三」
        body.extend_from_slice(br#""}]}"#);
        std::fs::write(dir.path().join("archetypes.json"), &body).expect("写用户文件");
        let s = open(dir.path());
        let issues = s.store_issues();
        let issue = issues
            .iter()
            .find(|i| i.store == hm_core::types::StoreKind::Config)
            .unwrap_or_else(|| panic!("要挂一条配置文件问题：{issues:?}"));
        assert_eq!(
            issue.detail.as_deref(),
            Some("invalid-utf8: archetypes.json")
        );
        assert_eq!(issue.kind, hm_core::types::StoreIssueKind::Corrupt);
        drop(s);
        std::fs::write(
            dir.path().join("archetypes.json"),
            r#"{"archetypes":[{"name":"张三"}]}"#,
        )
        .expect("改回 UTF-8");
        let s = open(dir.path());
        assert!(
            s.store_issues()
                .iter()
                .all(|i| i.store != hm_core::types::StoreKind::Config),
            "改回 UTF-8 后不再报"
        );
    }

    /// B2-09 / F2-15：游戏 build 高于卡库 build 时要自动刷新卡库并在 `cardsDb` 上带落后标记；
    /// 同一个游戏 build 30 min 内只试一次。旧实现卡库只在启动时探 build，状态页一直是绿的。
    #[test]
    fn game_build_ahead_of_cards_claims_a_catchup_and_flags_the_vm() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        s.load_cards(&hm_data::net::http_client::OfflineHttpClient, "zhCN", false);
        let cards_build = s.with_cards(|db| db.build).expect("随包快照有 build");
        let t0 = 1_800_000_000_000_i64;
        s.note_game_build(Some(cards_build));
        assert!(!s.claim_cards_catchup(t0), "不落后不刷");
        assert!(s.cards_db_vm().game_build.is_none());
        s.note_game_build(Some(cards_build + 1));
        assert_eq!(s.cards_db_vm().game_build, Some(cards_build + 1));
        assert!(s.claim_cards_catchup(t0), "落后就刷");
        assert!(!s.claim_cards_catchup(t0 + 60_000), "节流期内不重复");
        assert!(s.claim_cards_catchup(t0 + super::CARDS_CATCHUP_INTERVAL_MS + 1));
        // 游戏又出了新 build：立即再试
        s.note_game_build(Some(cards_build + 2));
        assert!(s.claim_cards_catchup(t0 + super::CARDS_CATCHUP_INTERVAL_MS + 2));
    }

    /// IR-C-09-r1：为同一个游戏 build 等数据源超过 12 h 后改成每 3 h 探一次（前 12 h 仍是 30 min），
    /// 下次自动检查时刻随之进帧；游戏换了 build 立即重试、重新计时。旧实现无限期每 30 min 一次——
    /// 数据源不单独发布的客户端 build 要一直探到下一个补丁（平均约 12 天）。
    #[test]
    fn catchup_backs_off_after_waiting_long_for_the_same_game_build() {
        use super::{
            CARDS_CATCHUP_INTERVAL_MS as FAST, CARDS_CATCHUP_PATIENCE_MS as PATIENCE,
            CARDS_CATCHUP_SLOW_INTERVAL_MS as SLOW,
        };
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        s.load_cards(&hm_data::net::http_client::OfflineHttpClient, "zhCN", false);
        let cards_build = s.with_cards(|db| db.build).expect("随包快照有 build");
        s.note_game_build(Some(cards_build + 1));
        let t0 = 1_800_000_000_000_i64;
        assert!(s.claim_cards_catchup(t0));
        // 前 12 h：每 30 min 一次
        let mut t = t0;
        while t - t0 < PATIENCE {
            assert!(!s.claim_cards_catchup(t + FAST - 1), "30 min 内不重复");
            t += FAST;
            assert!(s.claim_cards_catchup(t), "等了 {} min", (t - t0) / 60_000);
        }
        // 等满 12 h：改成 3 h 一次
        assert_eq!(s.cards_db_vm().catchup_next_at, Some(t + SLOW));
        assert!(
            !s.claim_cards_catchup(t + FAST),
            "等满 12 h 后不再每 30 min 探"
        );
        assert!(!s.claim_cards_catchup(t + SLOW - 1));
        assert!(s.claim_cards_catchup(t + SLOW));
        // 游戏换了 build：立即重试，重新按 30 min
        s.note_game_build(Some(cards_build + 2));
        let t1 = t + SLOW + 1;
        assert!(s.claim_cards_catchup(t1));
        assert_eq!(s.cards_db_vm().catchup_next_at, Some(t1 + FAST));
    }

    /// IR-C-09 ①：追版本刷新先探 build——线上仍是当前 build 时不重读缓存、不重建索引、不换只读快照
    /// （旧实现每 30 min 整份重读约 10 MB、重建索引、换快照，引擎池缓存全作废）。
    #[test]
    fn catchup_reload_skips_rebuild_when_latest_build_is_unchanged() {
        use hm_data::net::http_client::StubHttpClient;
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        s.load_cards(&hm_data::net::http_client::OfflineHttpClient, "zhCN", false);
        let old = s.refresh_cards_snapshot("zhCN");
        let build = old.build.expect("随包快照有 build");
        s.note_game_build(Some(build + 1));
        assert!(
            s.claim_cards_catchup(1_800_000_000_000),
            "游戏 build 更新：该追版本"
        );
        let stub = StubHttpClient::new();
        stub.route_bytes(
            hm_data::cards::snapshot::HSJSON_LATEST_INDEX_URL,
            format!("<a href=\"/v1/{build}/\">").into_bytes(),
        );
        s.load_cards(&stub, "zhCN", false);
        let new = s.refresh_cards_snapshot("zhCN");
        assert!(
            new.shares_index_with(&old),
            "线上 build 没变：索引与快照不换"
        );
        assert_eq!(s.with_cards(|db| db.latest_build), Some(build));
    }

    /// IR-C-09 ②③：追版本时线上暂时连不上 / 新卡表被 B4-19 拒收——卡表原样（不重读约 10 MB 缓存、
    /// 不重建索引），`load_cards` 报「没换」，追版本任务据此不换只读快照、不重推引擎；拒收原因留在
    /// `cardsDb.error`，线上 build 与下次自动重试时刻进帧（状态页区分「等待数据源」与「更新失败」）。
    /// 旧实现两种情况都整份重读缓存、重建索引、换快照（引擎池缓存全作废），每 30 min 一次。
    #[test]
    fn catchup_reload_keeps_the_index_when_offline_or_rejected() {
        use hm_data::net::http_client::{OfflineHttpClient, StubHttpClient};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        assert!(
            s.load_cards(&OfflineHttpClient, "zhCN", false),
            "冷启动装上随包卡表"
        );
        let old = s.refresh_cards_snapshot("zhCN");
        let build = old.build.expect("随包快照有 build");
        s.note_game_build(Some(build + 1));
        let t0 = 1_800_000_000_000;
        assert!(s.claim_cards_catchup(t0), "游戏 build 更新：该追版本");

        // 离线：探测失败
        assert!(
            !s.load_cards(&OfflineHttpClient, "zhCN", false),
            "离线：卡表没换"
        );
        assert!(
            s.with_cards(|db| db.shares_index_with(&old)),
            "离线不重读缓存、不重建索引"
        );
        let vm = s.cards_db_vm();
        assert_eq!(vm.latest_build, None, "探测失败：线上 build 未知");
        assert_eq!(
            vm.catchup_next_at,
            Some(t0 + super::CARDS_CATCHUP_INTERVAL_MS),
            "下次自动重试时刻进帧"
        );

        // 线上有新 build，但发布残缺（B4-19 拒收）
        let stub = StubHttpClient::new();
        stub.route_bytes(
            hm_data::cards::snapshot::HSJSON_LATEST_INDEX_URL,
            format!("<a href=\"/v1/{}/\">", build + 1).into_bytes(),
        );
        stub.route_json(
            hm_data::cards::snapshot::hsjson_cards_url("zhCN"),
            &json!([{ "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4 }]),
        );
        assert!(!s.load_cards(&stub, "zhCN", false), "拒收：卡表没换");
        assert!(
            s.with_cards(|db| db.shares_index_with(&old)),
            "拒收前不再先整份重读缓存"
        );
        let vm = s.cards_db_vm();
        assert_eq!(vm.status, hm_core::types::CardsDbStatus::Ready, "保留旧库");
        assert!(
            vm.error
                .as_deref()
                .is_some_and(|e| e.contains("card table")),
            "拒收原因留在 cardsDb.error：{:?}",
            vm.error
        );
        assert_eq!(vm.latest_build, Some(build + 1));
        assert_eq!(vm.game_build, Some(build + 1));

        // 线上回到与卡库相同（数据源没为这个客户端 build 发布）：旧的失败原因作废
        stub.route_bytes(
            hm_data::cards::snapshot::HSJSON_LATEST_INDEX_URL,
            format!("<a href=\"/v1/{build}/\">").into_bytes(),
        );
        assert!(!s.load_cards(&stub, "zhCN", false));
        let vm = s.cards_db_vm();
        assert_eq!(vm.error, None);
        assert_eq!(vm.latest_build, Some(build), "等待数据源：线上不比卡库新");
    }

    /// B4-14：只读快照从工作库派生、共享卡表——下载成功但缓存落盘失败时，快照照样是新库
    /// （旧口径从磁盘缓存重建：缓存写不进去就回到随包 / 旧缓存，Tracker 看不到新卡）。
    #[test]
    fn snapshot_follows_working_db_even_when_cache_persist_fails() {
        use hm_data::net::http_client::StubHttpClient;
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        // 缓存文件的位置被一个同名目录占住：落盘必失败
        std::fs::create_dir_all(dir.path().join("cards").join("cards-zhCN-v6.json"))
            .expect("占位目录");
        let stub = StubHttpClient::new();
        stub.route_bytes(
            hm_data::cards::snapshot::HSJSON_LATEST_INDEX_URL,
            b"<a href=\"/v1/999999/\">".to_vec(),
        );
        let mut rows: Vec<serde_json::Value> = (1..=10)
            .map(|i| json!({ "id": format!("GEN_{i}"), "dbfId": 10_000_000 + i, "name": format!("卡{i}"), "cost": 1 }))
            .collect();
        rows.push(json!({ "id": "BRAND_NEW_001", "dbfId": 999_001, "name": "新卡", "cost": 3 }));
        stub.route_json(
            hm_data::cards::snapshot::hsjson_cards_url("zhCN"),
            &serde_json::Value::Array(rows),
        );
        s.load_cards(&stub, "zhCN", true);
        assert!(
            s.with_cards(|db| db.persist_error.is_some()),
            "夹具：落盘失败"
        );
        let snap = s.refresh_cards_snapshot("zhCN");
        assert!(
            snap.get("BRAND_NEW_001").is_some(),
            "快照要看得见刚下载的新卡"
        );
        assert!(
            s.with_cards(|db| db.shares_index_with(&snap)),
            "快照与工作库共用卡表，不常驻两份"
        );
    }

    /// A2-14：快照发布与加载者串行、恒等于工作库当下的语言——旧口径按调用方给的语言读盘，
    /// 快速连切语言（或刷新与切语言重叠）时先开始的可能最后发布，引擎卡名停在另一种语言。
    /// IR-C-08：加载者取得闸门之后按**当时的设置语言**加载——设置已是英文，排队前定死中文的旧请求
    /// （补丁日追版本刷新）后到，也不能把工作库与只读快照拉回中文。
    #[test]
    fn stale_queued_card_load_follows_the_current_language_setting() {
        let dir = tempfile::tempdir().expect("临时目录");
        let bundled = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let s = Stores::open(
            StorePaths::new(dir.path(), &bundled),
            &SettingsSnapshot {
                lang: "en-US".to_string(),
                ..SettingsSnapshot::default()
            },
        );
        let offline = hm_data::net::http_client::OfflineHttpClient;
        s.load_cards(&offline, "enUS", false);
        s.refresh_cards_snapshot("enUS");
        // 排队更早、语言在排队前就定成中文的请求现在才轮到
        s.load_cards(&offline, "zhCN", false);
        s.refresh_cards_snapshot("zhCN");
        assert_eq!(s.cards_snapshot().locale, "enUS");
        // 切语言（set_cards_locale 先于重载）：同样以新设置为准
        s.set_cards_locale("zhCN");
        s.load_cards(&offline, "enUS", false);
        assert_eq!(s.refresh_cards_snapshot("enUS").locale, "zhCN");
    }

    #[test]
    fn snapshot_locale_follows_the_working_db() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        s.load_cards(&hm_data::net::http_client::OfflineHttpClient, "enUS", false);
        // 一个过期的调用方（它开始时设置还是中文）现在才来推快照
        let snap = s.refresh_cards_snapshot("zhCN");
        assert_eq!(snap.locale, "enUS");
        assert_eq!(s.cards_snapshot().locale, "enUS");
    }

    /// B4-07：「跟随系统代理」时出网前比对系统代理签名，变了就重建客户端——旧实现只在建客户端
    /// 那一刻读一次注册表，先于 Clash / v2rayN 起来就整个会话直连，直到改一次代理设置或重启。
    #[test]
    fn system_proxy_change_rebuilds_the_http_client() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let version = Arc::new(AtomicUsize::new(0));
        let probe_version = Arc::clone(&version);
        s.set_system_proxy_probe_for_test(Arc::new(move || {
            format!(
                "enable=1|server=127.0.0.1:{}",
                7890 + probe_version.load(Ordering::SeqCst)
            )
        }));
        let a = s.http();
        s.recheck_system_proxy();
        let same = s.http();
        assert!(Arc::ptr_eq(&a, &same), "签名没变不重建");
        version.store(1, Ordering::SeqCst);
        s.recheck_system_proxy();
        let b = s.http();
        assert!(!Arc::ptr_eq(&a, &b), "系统代理变了要重建客户端");
        // 手动代理不比对系统签名
        s.apply_proxy(&SettingsSnapshot {
            proxy_mode: "manual".to_string(),
            proxy_url: "http://127.0.0.1:8080".to_string(),
            ..SettingsSnapshot::default()
        });
        let manual = s.http();
        version.store(2, Ordering::SeqCst);
        s.recheck_system_proxy();
        assert!(Arc::ptr_eq(&manual, &s.http()));
    }

    /// WP-4F / F1-08：`cloud-endpoints.json` 里的卡库 / 卡图镜像启动即生效——卡库下载走镜像、
    /// 卡图缓存拿同一份基址，非法项回落缺省；老文件没有这些键时一切照旧（R2）。
    #[test]
    fn data_source_mirrors_come_from_the_endpoint_override_file() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            dir.path().join("cloud-endpoints.json"),
            r#"{"base":"https://cloud.mirror.cn/api","cardsApiBase":"https://hsjson.mirror.cn/v1/","cardArtBase":"http://insecure.mirror.cn/v1"}"#,
        )
        .expect("写覆盖文件");
        let s = open(dir.path());
        assert_eq!(s.data_sources().cards_api, "https://hsjson.mirror.cn/v1");
        assert_eq!(
            s.data_sources().card_art,
            hm_data::net::sources::DEFAULT_CARD_ART_BASE,
            "非 https 回落缺省"
        );
        assert_eq!(s.with_art(|a| a.bases().clone()), *s.data_sources());
        let stub = hm_data::net::http_client::StubHttpClient::new();
        stub.route_bytes(
            "https://hsjson.mirror.cn/v1/latest/",
            b"<a href=\"/v1/251952/\">".to_vec(),
        );
        stub.route_json(
            "https://hsjson.mirror.cn/v1/latest/zhCN/cards.json",
            &json!([{ "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "collectible": true }]),
        );
        s.load_cards(&stub, "zhCN", true);
        assert_eq!(s.with_cards(|db| db.count()), 1);
        assert_eq!(
            stub.call_count("https://api.hearthstonejson.com/v1/latest/zhCN/cards.json"),
            0,
            "配了镜像就不打缺省地址"
        );
        // IR-C-09-r1 之后卡表先按 build 目录取：同样走镜像，缺省地址一次都不碰（int-r6）
        assert_eq!(
            stub.call_count("https://hsjson.mirror.cn/v1/251952/zhCN/cards.json"),
            1,
            "build 目录走镜像"
        );
        assert_eq!(
            stub.call_count("https://api.hearthstonejson.com/v1/251952/zhCN/cards.json"),
            0,
            "build 目录也不打缺省地址"
        );

        // 老文件 / 没有覆盖文件：四项全缺省
        let plain = tempfile::tempdir().expect("临时目录");
        let s = open(plain.path());
        assert_eq!(
            *s.data_sources(),
            hm_data::net::sources::DataSourceBases::default()
        );
    }

    /// WP-4F / F1-08：离线快照模式进帧、翻转要广播；换代理（`apply_proxy`）重新判定；
    /// 国服兜底只有开着且失败过才进帧。
    #[test]
    fn net_health_vm_reports_offline_snapshot_mode_and_resets_on_proxy_change() {
        use hm_data::net::health::NetSample;
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        assert!(s.net_health_vm().is_none(), "一切正常时缺省");
        assert!(!s.take_net_health_dirty());
        for _ in 0..3 {
            s.net_health().record(NetSample::Timeout);
        }
        let vm = s.net_health_vm().expect("离线快照模式进帧");
        assert!(vm.slow);
        assert!(vm.slow_since.is_some());
        assert!(vm.cn_fallback_error.is_none());
        assert!(s.take_net_health_dirty(), "翻转要广播");
        assert_eq!(
            s.art_wait_budget(std::time::Duration::from_secs(10)),
            std::time::Duration::from_secs(4),
            "卡图协议请求只等快超时"
        );
        s.apply_proxy(&SettingsSnapshot {
            cn_cards_fallback: true,
            ..SettingsSnapshot::default()
        });
        assert!(s.net_health_vm().is_none(), "换代理后重新判定");
        assert!(s.cn_fallback_enabled(), "国服兜底开关随网络组设置同步");
        assert!(s.take_net_health_dirty());
        s.apply_proxy(&SettingsSnapshot::default());
        assert!(!s.cn_fallback_enabled());
    }

    /// IR2-D-02：签名里带 PAC / 自动检测时，日志点明按 WinHTTP 逐地址解析（不再说「不解析 PAC」），
    /// PAC 地址去掉查询串；两样都没有时原样。
    #[test]
    fn describe_system_proxy_names_pac() {
        let text = super::describe_system_proxy(
            "enable=0|server=|bypass=|pac=http://x/p.pac?token=secret|auto=0",
        );
        assert!(text.contains("PAC（http://x/p.pac）"), "{text}");
        assert!(text.contains("pac=http://x/p.pac|"), "{text}");
        assert!(text.contains("WinHTTP"), "{text}");
        assert!(!text.contains("不解析"), "{text}");
        assert!(!text.contains("WPAD"), "{text}");
        assert!(!text.contains("secret"), "PAC 地址不带查询串：{text}");
        let auto =
            super::describe_system_proxy("enable=1|server=127.0.0.1:7890|bypass=|pac=|auto=1");
        assert!(auto.contains("自动检测（WPAD）"), "{auto}");
        assert_eq!(
            super::describe_system_proxy("enable=0|server=|bypass=|pac=|auto=0"),
            "enable=0|server=|bypass=|pac=|auto=0"
        );
        assert_eq!(
            super::describe_system_proxy("enable=0|server=|bypass=|pac="),
            "enable=0|server=|bypass=|pac=",
            "非 Windows / 老签名没有 auto= 字段"
        );
    }

    /// B4-05：职业分表 404 / 网络失败要冷却——旧实现失败即清在途键，进行中的竞技场轮次存在时
    /// 每个广播帧都重打 CDN（审阅复现：5 次调用出网 10 次）。普通 / 地下各冷各的。
    #[test]
    fn arena_class_table_failures_cool_down_per_mode() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let key = "MAGE@last-patch";
        let t0 = 1_800_000_000_000_i64;
        assert_eq!(
            s.claim_arena_class_fetch_at("MAGE", key, t0),
            Some((true, true))
        );
        assert!(!s.finish_arena_class_fetch("MAGE", key, (true, true), (None, None), t0));
        assert_eq!(
            s.claim_arena_class_fetch_at("MAGE", key, t0 + 80),
            None,
            "下一帧不应再出网"
        );
        let after = t0 + super::ARENA_CLASS_FETCH_COOLDOWN_MS + 1;
        assert_eq!(
            s.claim_arena_class_fetch_at("MAGE", key, after),
            Some((true, true))
        );
        // 普通 200、地下 404（上游常态）：普通装表，只有地下进冷却
        let mut table = indexmap::IndexMap::new();
        table.insert(
            "CORE_CS2_029".to_string(),
            hm_data::cloud::parse::ArenaCardCloudStat::default(),
        );
        assert!(s.finish_arena_class_fetch("MAGE", key, (true, true), (Some(table), None), after));
        assert_eq!(s.claim_arena_class_fetch_at("MAGE", key, after + 80), None);
        assert_eq!(
            s.claim_arena_class_fetch_at(
                "MAGE",
                key,
                after + super::ARENA_CLASS_FETCH_COOLDOWN_MS + 1
            ),
            Some((false, true)),
            "冷却过后只补地下那一档"
        );
    }

    /// A3-03：清空中断后的还原没做完时落的局进重试队列而不是写进待还原的 WAL
    /// （旧实现照常写 WAL，下次启动重试还原把它整份覆盖、这一局消失）；故障一消失，
    /// 重投即落库，重开后仍在。
    #[cfg(unix)]
    #[test]
    fn match_landing_while_clear_recovery_is_pending_is_queued_then_lands() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        let snap_backup = ud.join("matches.json.clear-restore-1");
        let wal_backup = ud.join("matches.json.wal.clear-restore-1");
        std::fs::write(&snap_backup, json!([record(1)]).to_string()).expect("写");
        std::fs::write(
            &wal_backup,
            format!("{}\n", json!({ "op": "append", "rec": record(2) })),
        )
        .expect("写");
        std::fs::write(ud.join("matches.json"), "[]").expect("写");
        std::fs::write(ud.join("matches.json.wal"), "").expect("写");
        std::fs::write(
            ud.join("matches.clear-journal.json"),
            json!({ "v": 1, "phase": "mutating", "snapshotBackup": snap_backup, "walBackup": wal_backup })
                .to_string(),
        )
        .expect("写 journal");
        std::fs::set_permissions(&wal_backup, std::fs::Permissions::from_mode(0o000))
            .expect("chmod");
        if std::fs::read(&wal_backup).is_ok() {
            return; // root：权限挡不住读
        }
        let keys = |s: &Stores| -> Vec<String> {
            let mut k: Vec<String> = s.with_matches(|m| {
                m.list()
                    .iter()
                    .filter_map(|r| r.source_key.clone())
                    .collect()
            });
            k.sort();
            k
        };
        {
            let s = open(ud);
            let landed = s.on_match(&record(3), false);
            assert!(landed.queued && !landed.appended, "{landed:?}");
            assert_eq!(
                std::fs::read_to_string(ud.join("matches.json.wal")).expect("读"),
                "",
                "待还原的 WAL 没被写"
            );
            std::fs::set_permissions(&wal_backup, std::fs::Permissions::from_mode(0o644))
                .expect("chmod");
            std::thread::sleep(std::time::Duration::from_millis(1_100)); // 还原重试节流 1 s
            assert_eq!(s.retry_pending_matches(), 1);
            assert_eq!(keys(&s), vec!["test:1", "test:2", "test:3"]);
            s.shutdown();
        }
        let s = open(ud);
        assert_eq!(keys(&s), vec!["test:1", "test:2", "test:3"]);
    }

    /// 读回 `pending-matches.json`。
    fn read_spill(ud: &std::path::Path) -> serde_json::Value {
        serde_json::from_str(
            &std::fs::read_to_string(ud.join("pending-matches.json")).expect("读 spill"),
        )
        .expect("spill 是 JSON")
    }

    /// `matches.json.wal` 的位置被同名非空目录占住：`append_wal` 必失败（`Fs`，可重试）。
    fn block_match_wal(ud: &std::path::Path) -> std::path::PathBuf {
        let wal = ud.join("matches.json.wal");
        let _ = std::fs::remove_file(&wal);
        std::fs::create_dir_all(wal.join("blocker")).expect("占位目录");
        wal
    }

    /// 可重试故障一直持续，直到这一局的累计重试次数耗尽（生产节拍约 30 s 一次，这里连投）。
    fn exhaust_match_write(s: &Stores, rec: &serde_json::Value) {
        let landed = s.on_match(rec, false);
        assert!(landed.queued && !landed.appended, "{landed:?}");
        for _ in 0..hm_data::matches::pending::MAX_MATCH_WRITE_ATTEMPTS {
            s.retry_pending_matches();
        }
    }

    /// IR-C-01（并 IR-G-09）：可重试故障（磁盘满 / 杀软独占 WAL）累计 40 次后，旧实现把这一局转进
    /// `failed`（exhausted）就再也不投——下次启动 `replay_pending_matches` 只重投 `pending`，
    /// 腾出空间、重启之后这一局仍不在战绩里。现在：启动时把 exhausted 的条目重新入队、重投即落库。
    #[test]
    fn exhausted_match_write_is_redelivered_on_next_start() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        {
            let s = open(ud);
            let wal = block_match_wal(ud);
            exhaust_match_write(&s, &record(1));
            let spill = read_spill(ud);
            assert_eq!(spill["pending"], json!([]), "{spill}");
            assert_eq!(
                spill["failed"][0]["reason"],
                json!("exhausted"),
                "夹具：重试次数已耗尽：{spill}"
            );
            // 故障消失（腾出空间 / 杀软放手），本会话之后没有再打新的一局
            std::fs::remove_dir_all(&wal).expect("解除占位");
            s.retry_pending_matches();
            s.shutdown();
        }
        let s = open(ud);
        s.replay_pending_matches();
        assert_eq!(s.with_matches(|m| m.len()), 1, "耗尽的那一局下次启动要落库");
        assert!(
            s.pending_match_writes_vm().is_none(),
            "{:?}",
            s.pending_match_writes_vm()
        );
    }

    /// IR-C-01：写路径恢复（本会话任一次落库成功）后自动重投 exhausted 的条目，不必等重启。
    #[test]
    fn exhausted_match_writes_are_redelivered_once_a_write_succeeds() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        let s = open(ud);
        let wal = block_match_wal(ud);
        exhaust_match_write(&s, &record(1));
        std::fs::remove_dir_all(&wal).expect("解除占位");
        assert!(s.on_match(&record(2), false).appended, "写盘已恢复");
        s.retry_pending_matches();
        let mut ts: Vec<i64> = s.with_matches(|m| m.list().iter().map(|r| r.ts).collect());
        ts.sort_unstable();
        assert_eq!(ts, vec![1, 2], "耗尽的那一局随后补进战绩");
        assert!(
            s.pending_match_writes_vm().is_none(),
            "{:?}",
            s.pending_match_writes_vm()
        );
    }

    /// IR-G-09：清空中断后的还原未完成（`RecoveryPending` 拒写）不计入重试次数——旧实现每次拒写 +1，
    /// 还原在会话内持续失败约 20 min 后这一局就转成永久失败，还原成功了也不再落库。
    #[cfg(unix)]
    #[test]
    fn recovery_pending_rejections_do_not_exhaust_the_match_write() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        let snap_backup = ud.join("matches.json.clear-restore-1");
        let wal_backup = ud.join("matches.json.wal.clear-restore-1");
        std::fs::write(&snap_backup, json!([record(1)]).to_string()).expect("写");
        std::fs::write(
            &wal_backup,
            format!("{}\n", json!({ "op": "append", "rec": record(2) })),
        )
        .expect("写");
        std::fs::write(ud.join("matches.json"), "[]").expect("写");
        std::fs::write(ud.join("matches.json.wal"), "").expect("写");
        std::fs::write(
            ud.join("matches.clear-journal.json"),
            json!({ "v": 1, "phase": "mutating", "snapshotBackup": snap_backup, "walBackup": wal_backup })
                .to_string(),
        )
        .expect("写 journal");
        std::fs::set_permissions(&wal_backup, std::fs::Permissions::from_mode(0o000))
            .expect("chmod");
        if std::fs::read(&wal_backup).is_ok() {
            return; // root：权限挡不住读
        }
        let s = open(ud);
        assert!(s.on_match(&record(3), false).queued);
        // 还原重试按 1 s 节流：这一串重投全部直接被拒写
        for _ in 0..hm_data::matches::pending::MAX_MATCH_WRITE_ATTEMPTS + 5 {
            s.retry_pending_matches();
        }
        let vm = s.pending_match_writes_vm().expect("有挂起");
        assert_eq!((vm.retrying, vm.failed), (1, 0), "拒写不耗尽重试：{vm:?}");
        assert_eq!(
            read_spill(ud)["pending"][0]["attempts"],
            json!(0),
            "拒写不计次"
        );
        std::fs::set_permissions(&wal_backup, std::fs::Permissions::from_mode(0o644))
            .expect("chmod");
        std::thread::sleep(std::time::Duration::from_millis(1_100)); // 还原重试节流 1 s
        assert_eq!(s.retry_pending_matches(), 1);
        let mut keys: Vec<String> = s.with_matches(|m| {
            m.list()
                .iter()
                .filter_map(|r| r.source_key.clone())
                .collect()
        });
        keys.sort();
        assert_eq!(keys, vec!["test:1", "test:2", "test:3"]);
    }

    /// B4-08：换入没成功要常驻一条存档问题，并经 `hs.restoreNotice` 首帧提示（成功也提示一次）。
    #[test]
    fn restore_notice_surfaces_as_store_issue_and_vm() {
        use super::{RestoreNotice, RestoreNoticeKind};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        assert!(s.restore_notice_vm().is_none());
        s.set_restore_notice(RestoreNotice::new(
            RestoreNoticeKind::Deferred,
            0,
            1,
            Some("rename matches.json: busy".to_string()),
            42,
        ));
        let issues = s.store_issues();
        let issue = issues
            .iter()
            .find(|i| i.store == hm_core::types::StoreKind::Restore)
            .expect("挂一条恢复问题");
        assert!(issue.detail.as_deref().is_some_and(|d| d.contains("busy")));
        let vm = serde_json::to_value(s.restore_notice_vm().expect("vm")).expect("序列化");
        assert_eq!(vm["kind"], json!("deferred"));
        assert_eq!(vm["attempts"], json!(1));
        assert_eq!(vm["ts"], json!(42));
        s.set_restore_notice(RestoreNotice::new(
            RestoreNoticeKind::Applied,
            3,
            0,
            None,
            43,
        ));
        assert!(
            s.store_issues()
                .iter()
                .all(|i| i.store != hm_core::types::StoreKind::Restore),
            "成功不挂存档问题"
        );
        assert_eq!(s.restore_notice_vm().expect("vm").files, 3);
    }

    /// IR-C-17：一次清除只留一份整库归档副本（标准 pre-clear 包里那份，不再另存
    /// `matches.archive.pre-clear-*`），回滚用的 `.clear-restore-*` 清掉；pre-clear 包只留最近 3 份。
    /// 旧实现每次清除永久多出两份归档（1 万条约 120 MB），从不修剪。
    #[test]
    fn clearing_keeps_one_archive_copy_and_prunes_old_pre_clear_packages() {
        fn files_under(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("readdir").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    files_under(&path, out);
                } else {
                    out.push(path);
                }
            }
        }
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        let s = open(ud);
        assert!(s.on_match(&record(2), false).appended);
        let archived = hm_data::matches::record::sanitize_match_record(&record(1)).expect("合法");
        let archive_body = format!("{}\n", serde_json::to_string(&archived).expect("json"));
        std::fs::write(ud.join("matches.archive.jsonl"), &archive_body).expect("写归档");
        assert!(s.clear_matches().ok);
        let mut files = Vec::new();
        files_under(ud, &mut files);
        let archive_copies: Vec<&std::path::PathBuf> = files
            .iter()
            .filter(|p| std::fs::read_to_string(p).ok().as_deref() == Some(archive_body.as_str()))
            .collect();
        assert_eq!(
            archive_copies.len(),
            1,
            "只留标准包里那一份：{archive_copies:?}"
        );
        assert!(
            files
                .iter()
                .all(|p| !p.to_string_lossy().contains(".clear-restore-")),
            "恢复副本清掉：{files:?}"
        );
        for _ in 0..3 {
            std::thread::sleep(std::time::Duration::from_millis(5)); // 备份包目录名到毫秒
            assert!(s.clear_matches().ok);
        }
        let packages: Vec<std::path::PathBuf> = hm_data::fs::backup::discover_backup_dirs(ud)
            .into_iter()
            .filter(|d| d.to_string_lossy().ends_with("-pre-clear"))
            .collect();
        assert_eq!(
            packages.len(),
            hm_data::fs::backup::PRE_CLEAR_BACKUP_KEEP,
            "{packages:?}"
        );
    }

    /// IR-C-03：品质档案是未来版本（回退到旧构建）时拒写是保护——变脏后「备份」照常成功，
    /// 盘上原文件原样进包、也不被覆盖；旧实现把拒写当写失败，恒回 `{ok:false,error:"write"}`。
    #[test]
    fn backup_succeeds_while_quality_store_refuses_writes() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        let future = r#"{"version":99,"global":{"1":2}}"#;
        std::fs::write(ud.join("quality.json"), future).expect("写");
        let s = open(ud);
        assert!(s.with_quality(|q| q.set("deck", 7, 2)), "夹具：品质变脏");
        assert!(s.with_quality(|q| q.write_blocked()), "夹具：未来版本拒写");
        let parent = tempfile::tempdir().expect("备份目录");
        let out = crate::ipc::data::backup_stores_into(&s, parent.path(), "t");
        assert_eq!(out["ok"], json!(true), "{out}");
        let pkg = std::path::PathBuf::from(out["path"].as_str().expect("path"));
        assert_eq!(
            std::fs::read_to_string(pkg.join("quality.json")).expect("原文件进包"),
            future
        );
        assert_eq!(
            std::fs::read_to_string(ud.join("quality.json")).expect("原文件"),
            future,
            "未来版本文件不被覆盖"
        );
    }

    /// IR-C-03：`arena.json` 启动时读失败（杀软独占）后打过一局竞技场——拒写态不算写失败；
    /// 对照：真实写失败（品质档案位置被目录占住）仍中止备份。
    #[test]
    fn backup_flush_skips_refusing_arena_but_fails_on_real_write_errors() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        std::fs::create_dir_all(ud.join("arena.json").join("x"))
            .expect("占位：读 arena.json 必失败");
        let s = open(ud);
        let now = hm_data::clock::system_now_ms();
        let run_id = s.with_arena(|a| a.begin_run(Some("draft:1"), Some(now), false));
        assert!(!run_id.is_empty());
        assert!(
            s.with_arena(|a| a.is_dirty() && a.write_blocked()),
            "夹具：竞技场拒写且变脏"
        );
        assert_eq!(s.flush_for_backup(), Ok(()));
        std::fs::create_dir(ud.join("quality.json")).expect("占位目录");
        assert!(s.with_quality(|q| q.set("deck", 7, 2)));
        assert_eq!(
            s.flush_for_backup(),
            Err("quality flush failed".to_string()),
            "真实写失败仍中止"
        );
    }

    /// B4-11：品质写盘失败后不再每拍（250 ms）重试——旧实现磁盘满 / 只读时每秒 4 次
    /// 「建临时文件 + fsync + rename 失败」直到退出。现在 250 ms × 2ⁿ 退避、连败 3 次后停到下一次学习。
    #[test]
    fn quality_flush_failures_back_off_and_give_up_until_next_set() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        assert!(s.with_quality(|q| q.set("deck", 1, 2)));
        // quality.json 被一个同名目录占住：原子写的 rename 必失败
        std::fs::create_dir(dir.path().join("quality.json")).expect("占位目录");
        for _ in 0..10 {
            s.flush_dirty();
        }
        assert_eq!(
            s.with_quality(|q| q.persist_retries()),
            1,
            "退避期内不应再试"
        );
        let t0 = hm_data::clock::Clock::System.now_ms();
        s.flush_dirty_at(t0 + 300); // 第 1 次失败后等 250 ms
        assert_eq!(s.with_quality(|q| q.persist_retries()), 2);
        s.flush_dirty_at(t0 + 400); // 第 2 次失败后等 500 ms，还没到
        assert_eq!(s.with_quality(|q| q.persist_retries()), 2);
        s.flush_dirty_at(t0 + 900);
        assert_eq!(s.with_quality(|q| q.persist_retries()), 3);
        assert!(s.with_quality(|q| q.persist_gave_up()), "连败 3 次放弃");
        s.flush_dirty_at(t0 + 3_600_000);
        assert_eq!(s.with_quality(|q| q.persist_retries()), 3, "放弃后不再试");
        // 新的学习重置预算
        assert!(s.with_quality(|q| q.set("deck", 1, 3)));
        s.flush_dirty_at(t0 + 3_600_001);
        assert_eq!(s.with_quality(|q| q.persist_retries()), 1);
        std::fs::remove_dir(dir.path().join("quality.json")).expect("移除占位");
    }

    /// 退避从写完起算：失败的写本身比首档退避（250 ms）还慢时（Windows 上 rename 撞目录是 ERROR_ACCESS_DENIED，
    /// 原子写自带 10 / 40 / 160 ms 重试），紧接着的下一拍不得再试。按写前时刻起算时这里会立刻第 2 次写，
    /// 上面那条用例在 Windows runner 上就是这样红的（10 拍里试了 2 次）。
    #[test]
    fn quality_flush_backoff_starts_when_the_failed_write_finishes() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        assert!(s.with_quality(|q| q.set("deck", 1, 2)));
        std::fs::create_dir(dir.path().join("quality.json")).expect("占位目录");
        super::quality_io_probe::set(Some(Box::new(|| {
            std::thread::sleep(std::time::Duration::from_millis(300));
        })));
        s.flush_dirty();
        super::quality_io_probe::set(None);
        assert_eq!(s.with_quality(|q| q.persist_retries()), 1, "夹具：首写失败");
        s.flush_dirty();
        assert_eq!(
            s.with_quality(|q| q.persist_retries()),
            1,
            "慢失败写完后的下一拍仍在退避期内"
        );
        std::fs::remove_dir(dir.path().join("quality.json")).expect("移除占位");
    }

    /// C1-06：品质档案写盘（durable，含 fsync）在 `quality` 锁外——Tracker 在 `Ctx` 锁内经桥学品质
    /// 不必等一把正在 fsync 的锁。三条落盘路径（防抖写盘 / 备份前冲刷 / 退出检查点）走同一条三段式。
    #[test]
    fn quality_flush_writes_outside_the_quality_lock() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let hits = Arc::new(AtomicUsize::new(0));
        let held = Arc::new(AtomicUsize::new(0));
        {
            let (hits, held) = (Arc::clone(&hits), Arc::clone(&held));
            super::quality_io_probe::set(Some(Box::new(move || {
                hits.fetch_add(1, Ordering::SeqCst);
                if crate::lock_order::held_ranks().contains(&crate::lock_order::LockRank::Quality) {
                    held.fetch_add(1, Ordering::SeqCst);
                }
            })));
        }
        assert!(s.with_quality(|q| q.set("deck", 1, 2)));
        s.flush_dirty_at(hm_data::clock::Clock::System.now_ms());
        assert!(s.with_quality(|q| q.set("deck", 2, 2)));
        s.flush_for_backup().expect("备份前冲刷");
        assert!(s.with_quality(|q| q.set("deck", 3, 2)));
        s.shutdown();
        super::quality_io_probe::set(None);
        assert_eq!(hits.load(Ordering::SeqCst), 3, "三次写盘都走了落盘作业");
        assert_eq!(held.load(Ordering::SeqCst), 0, "写盘时不得持 quality 锁");
        assert!(!s.with_quality(|q| q.is_dirty()));
    }

    /// IR2-H-03：选秀期（`SetDraftMode` DRAFTING）`arena.json` 合并写——30 抓、每抓之后一拍（250 ms），
    /// 写盘 ≤ 3 次（旧实现每拍整档 durable 重写一次 = 30 次）；离开选秀态的下一拍立即落盘；
    /// 写盘那一刻不持 `arena` 锁（锁内只取快照）。
    #[test]
    fn arena_writes_coalesce_while_drafting_and_run_outside_the_lock() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let hits = Arc::new(AtomicUsize::new(0));
        let held = Arc::new(AtomicUsize::new(0));
        {
            let (hits, held) = (Arc::clone(&hits), Arc::clone(&held));
            super::arena_io_probe::set(Some(Box::new(move || {
                hits.fetch_add(1, Ordering::SeqCst);
                if crate::lock_order::held_ranks().contains(&crate::lock_order::LockRank::Arena) {
                    held.fetch_add(1, Ordering::SeqCst);
                }
            })));
        }
        let t0 = hm_data::clock::Clock::System.now_ms();
        s.with_arena(|a| {
            a.begin_run(Some("draft:1"), Some(t0), false);
            a.set_draft_mode(Some("DRAFTING"));
        });
        for k in 0..30_i64 {
            s.with_arena(|a| a.add_pick(&format!("PICK_{k}"), "x", None));
            s.flush_dirty_at(t0 + 250 * (k + 1));
        }
        let during = hits.load(Ordering::SeqCst);
        assert!(during <= 3, "选秀 30 抓内写盘 {during} 次（应 ≤ 3）");
        assert!(s.with_arena(|a| a.is_dirty()), "合并窗内还没落盘");
        // 选完：离开选秀态，下一拍立即落盘
        s.with_arena(|a| a.set_draft_mode(Some("ACTIVE_DRAFT_DECK")));
        s.flush_dirty_at(t0 + 250 * 31);
        assert!(!s.with_arena(|a| a.is_dirty()), "出了选秀立即落盘");
        assert_eq!(hits.load(Ordering::SeqCst), during + 1);
        let text = std::fs::read_to_string(dir.path().join("arena.json")).expect("读回");
        assert!(text.contains("PICK_29"), "30 抓都在盘上");
        // 选秀中超过合并窗照样写（崩溃最多丢一个窗口，冷启动追赶从 Arena.log 补回）
        s.with_arena(|a| {
            a.set_draft_mode(Some("DRAFTING"));
            a.add_pick("LATE", "x", None);
        });
        s.flush_dirty_at(t0 + 250 * 32);
        s.flush_dirty_at(t0 + 250 * 32 + super::ARENA_DRAFT_FLUSH_COALESCE_MS);
        assert!(!s.with_arena(|a| a.is_dirty()), "合并窗到了就写");
        super::arena_io_probe::set(None);
        assert_eq!(held.load(Ordering::SeqCst), 0, "写盘时不得持 arena 锁");
    }

    #[test]
    fn flush_retry_delay_doubles_and_caps() {
        assert_eq!(super::flush_retry_delay_ms(1, 60_000), 250);
        assert_eq!(super::flush_retry_delay_ms(2, 60_000), 500);
        assert_eq!(super::flush_retry_delay_ms(3, 60_000), 1_000);
        assert_eq!(super::flush_retry_delay_ms(40, 60_000), 60_000);
    }

    /// 落库抬战绩版本号；只有竞技场局才抬 `arenaRevision`（IR2-H-01：旧实现任何模式都抬，
    /// 竞技场轮次视图因此每局都整份重建、竞技场页每局都白重拉）。
    #[test]
    fn on_match_appends_and_bumps_revisions() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let landed = s.on_match(&record(1_700_000_000_000), false);
        assert!(landed.appended);
        assert_eq!(s.matches_revision(), 1);
        assert_eq!(s.arena_revision(), 0, "天梯局不抬 arenaRevision");
        assert_eq!(s.with_matches(|m| m.len()), 1);
        let mut arena = record(1_700_000_060_000);
        arena["gameType"] = json!("GT_ARENA");
        assert!(s.on_match(&arena, false).appended);
        assert_eq!(s.matches_revision(), 2);
        assert!(s.arena_revision() >= 1, "竞技场局抬 arenaRevision");
    }

    /// catchup 整文件重放：同一条 `sourceKey` 只进一次活动集。
    #[test]
    fn on_match_is_idempotent_for_catchup_replay() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let rec = record(1_700_000_001_000);
        assert!(s.on_match(&rec, true).appended);
        let again = s.on_match(&rec, true);
        assert!(!again.appended, "同一 sourceKey 重放不得再追加");
        assert_eq!(s.with_matches(|m| m.len()), 1);
    }

    #[test]
    fn invalid_record_is_permanently_failed_not_queued() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let landed = s.on_match(&json!({ "nope": true }), false);
        assert!(landed.failed);
        assert!(!landed.queued);
        assert_eq!(s.matches_revision(), 0, "非法记录不抬版本号");
    }

    /// C2-04：竞技场对局里 `metaStats` 叠上当前模式 + 职业的竞技场卡牌胜率（TS `buildMetaStats`）；
    /// 旧实现只以 meta 版本号为键、从不合并——卡组行 tooltip 显示的是构筑 meta 或空白。
    #[test]
    fn arena_game_meta_merges_arena_card_winrates() {
        use hm_core::types::ArenaMode;
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let stat = |wr: f64| hm_data::cloud::parse::ArenaCardCloudStat {
            deck_wr: Some(wr),
            deck_n: Some(5000.0),
            ..Default::default()
        };
        s.with_cloud_state_mut_for_test(|st| {
            st.arena_ug_cards = Some(IndexMap::from([("CS2_029".to_string(), stat(61.5))]));
            st.arena_by_class_ug = IndexMap::from([(
                "mage".to_string(),
                IndexMap::from([("CS2_029".to_string(), stat(63.0))]),
            )]);
        });
        let plain = s.meta_shard(None);
        let ug_mage = super::ArenaMetaInput {
            mode: ArenaMode::Underground,
            hero_class: Some("MAGE".to_string()),
            cloud_enabled: true,
        };
        let merged = s.meta_shard(Some(&ug_mage));
        assert_ne!(merged.rev, plain.rev, "竞技场对局换键");
        assert_eq!(merged.value["CS2_029"]["wr"], json!(63.0), "职业分表优先");
        assert_eq!(merged.value["CS2_029"]["wrN"], json!(5000));
        let ug_priest = super::ArenaMetaInput {
            hero_class: Some("PRIEST".to_string()),
            ..ug_mage.clone()
        };
        assert_eq!(
            s.meta_shard(Some(&ug_priest)).value["CS2_029"]["wr"],
            json!(61.5),
            "职业分表缺 → 全职业表"
        );
        let normal = super::ArenaMetaInput {
            mode: ArenaMode::Normal,
            ..ug_mage.clone()
        };
        assert!(
            s.meta_shard(Some(&normal)).value.get("CS2_029").is_none(),
            "普通模式不得拿地下表顶上"
        );
        let off = super::ArenaMetaInput {
            cloud_enabled: false,
            ..ug_mage.clone()
        };
        assert!(s.meta_shard(Some(&off)).value.get("CS2_029").is_none());
        assert_eq!(
            s.meta_sources_shard(Some(&ug_mage)).value["CS2_029"]["wr"],
            json!("local"),
            "叠上的那些不再挂构筑云端注记"
        );
        let before = s.meta_shard(Some(&ug_mage)).rev;
        s.bump_arena_revision();
        assert_ne!(
            s.meta_shard(Some(&ug_mage)).rev,
            before,
            "竞技场数据变了换键"
        );
    }

    /// IR-C-14（= IR-G-08，用户拍板）：竞技场对局里 `wr` 一列只留竞技场口径——竞技场表外 / 样本不足
    /// （< `ARENA_MIN_WR_SAMPLE`）的牌不再给构筑 `wr`（`wrReliable = false`，界面「—」+「竞技场样本不足」），
    /// 也不再挂 Firestone 构筑注记（来源撤掉）。旧实现保留构筑值与 `cloud` 来源。
    #[test]
    fn arena_game_meta_drops_constructed_wr_outside_the_arena_table() {
        use hm_core::types::ArenaMode;
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let constructed = |wr: f64| hm_data::meta::MetaCardStats {
            wr: Some(wr),
            wr_n: Some(800.0),
            wr_reliable: Some(true),
            ..hm_data::meta::MetaCardStats::default()
        };
        let cloud = IndexMap::from([
            // 竞技场表有、样本够
            ("CS2_029".to_string(), constructed(50.0)),
            // 竞技场表有、样本不足
            ("CS2_033".to_string(), constructed(52.0)),
            // 竞技场表没有
            ("EX1_277".to_string(), constructed(48.0)),
        ]);
        super::write_or_recover(&s.meta).merge_external(&cloud);
        s.revisions
            .meta
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let stat = |wr: f64, n: f64| hm_data::cloud::parse::ArenaCardCloudStat {
            deck_wr: Some(wr),
            deck_n: Some(n),
            ..Default::default()
        };
        s.with_cloud_state_mut_for_test(|st| {
            st.arena_cards = Some(IndexMap::from([
                ("CS2_029".to_string(), stat(58.0, 5000.0)),
                ("CS2_033".to_string(), stat(70.0, 40.0)),
            ]));
        });
        assert_eq!(
            s.meta_shard(None).value["EX1_277"]["wr"],
            json!(48.0),
            "构筑对局照旧"
        );
        let normal = super::ArenaMetaInput {
            mode: ArenaMode::Normal,
            hero_class: Some("MAGE".to_string()),
            cloud_enabled: true,
        };
        let merged = s.meta_shard(Some(&normal));
        assert_eq!(
            merged.value["CS2_029"]["wr"],
            json!(58.0),
            "表内换竞技场胜率"
        );
        for id in ["CS2_033", "EX1_277"] {
            assert!(
                merged.value[id].get("wr").is_none(),
                "{id}：表外 / 样本不足不再给构筑 wr：{}",
                merged.value[id]
            );
            assert_eq!(
                merged.value[id]["wrReliable"],
                json!(false),
                "{id}：标样本不足"
            );
        }
        assert_eq!(
            merged.value["CS2_033"]["wrN"],
            json!(40),
            "样本数记竞技场的"
        );
        assert!(merged.value["EX1_277"].get("wrN").is_none());

        let sources = s.meta_sources_shard(Some(&normal));
        assert_eq!(sources.value["CS2_029"]["wr"], json!("local"));
        for id in ["CS2_033", "EX1_277"] {
            assert!(
                sources.value[id].get("wr").is_none(),
                "{id}：不再挂 Firestone 构筑注记：{}",
                sources.value
            );
        }
        assert_eq!(
            s.meta_sources_shard(None).value["EX1_277"]["wr"],
            json!("cloud"),
            "构筑对局的来源不动"
        );

        // 云统计关（没有竞技场表）：构筑 wr 同样不给，但不标样本不足（没有数据 ≠ 样本不够）
        let off = super::ArenaMetaInput {
            cloud_enabled: false,
            ..normal.clone()
        };
        let merged_off = s.meta_shard(Some(&off));
        assert!(merged_off.value["EX1_277"].get("wr").is_none());
        assert!(merged_off.value["EX1_277"].get("wrReliable").is_none());
    }

    /// IR-D-30 / IR-G-12：`cloud` 与 `metaStatsSources` 两片按契约类型构造——装满每个可选字段后，
    /// 生产分片（含嵌套）的键集与契约类型的字段表（Rust 真源）逐层一致。旧实现 `cloud` 手拼 `Map`、
    /// `metaStatsSources` 走 hm-data 的同形副本：改键名 / 大小写时 ts_contract 与 roundtrip 都绿，渲染层静默缺值。
    #[test]
    fn production_cloud_and_meta_sources_cover_every_ts_field() {
        use hm_data::cloud::parse::{
            ArenaClassCloudStat, ConstructedArchetypeCloudStat, ConstructedSelection,
        };
        use std::collections::BTreeSet;
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        s.with_cloud_state_mut_for_test(|st| {
            st.archetypes = Some(IndexMap::from([(
                "pure-paladin".to_string(),
                ConstructedArchetypeCloudStat {
                    wr: 55.0,
                    n: 1200.0,
                },
            )]));
            st.constructed_loaded = true;
            st.constructed_format = "standard".to_string();
            st.stats_updated_at = Some(1_700_000_000_000.0);
            st.stats_fetched_at = Some(1_700_000_100_000.0);
            st.constructed_selection = Some(ConstructedSelection::Archetype {
                archetype_id: 7,
                archetype_name: "pure-paladin".to_string(),
                matched_cards: 6,
                coin_play: Some("coin".to_string()),
                opponent_class: Some("mage".to_string()),
            });
            let row = |class: &str| ArenaClassCloudStat {
                player_class: class.to_string(),
                games: 100.0,
                wins: 55.0,
                wr: 55.0,
            };
            st.arena_class_normal = Some(IndexMap::from([("MAGE".to_string(), row("MAGE"))]));
            st.arena_class_ug = Some(IndexMap::from([("ROGUE".to_string(), row("ROGUE"))]));
            st.degraded = true;
            // 随包原型库标注 36.x：上游主版本更高即过期（archetypesStale / archetypesPatch）
            st.upstream_constructed_patch = Some("99.0".to_string());
        });
        let cloud = s.cloud_shard(&super::CloudShardInput {
            enabled: true,
            constructed_rank: "legend".to_string(),
            constructed_time: "past-seven".to_string(),
        });
        let keys = |v: &serde_json::Value| -> BTreeSet<String> {
            v.as_object()
                .unwrap_or_else(|| panic!("应是对象：{v}"))
                .keys()
                .cloned()
                .collect()
        };
        // 字段表取 Rust 真源（r15 起不再读 ts-rs 生成物）
        use crate::test_support::contract_fields as fields;
        use hm_core::types as contract;
        let v = &cloud.value;
        assert_eq!(keys(v), fields::<contract::CloudVM>(), "cloud：{v}");
        assert_eq!(
            keys(&v["constructed"]),
            fields::<contract::CloudConstructedVM>()
        );
        assert_eq!(
            keys(&v["arenaClasses"]),
            fields::<contract::CloudArenaClassesVM>()
        );
        assert_eq!(
            keys(&v["arenaClasses"]["normal"][0]),
            fields::<contract::CloudArenaClassRow>()
        );
        assert_eq!(
            keys(&v["archetypes"]["pure-paladin"]),
            fields::<contract::CloudArchetypeStat>()
        );
        assert_eq!(v["constructed"]["coinPlay"], json!("coin"));
        assert_eq!(v["constructed"]["source"], json!("Firestone"));
        assert_eq!(v["archetypes"]["pure-paladin"]["n"], json!(1200));
        // WASM 批 1：梯队行的色阶随行下发（55 → 中档），渲染层不再 wrTone(row.wr)
        assert_eq!(v["arenaClasses"]["normal"][0]["wrTone"], json!("wr-mid"));
        // 反序列化回契约类型也要成立（形状由类型决定，不靠手拼对齐）
        let typed: hm_core::types::CloudVM =
            serde_json::from_value((**v).clone()).expect("cloud 分片是 CloudVM");
        assert_eq!(typed.degraded, Some(true));

        let full = hm_data::meta::MetaCardStats {
            wr: Some(55.0),
            wr_n: Some(500.0),
            wr_reliable: Some(true),
            mull_keep: Some(40.0),
            mull_keep_n: Some(300.0),
            mull_keep_reliable: Some(true),
            mull_wr: Some(52.0),
            mull_wr_n: Some(300.0),
            mull_wr_reliable: Some(true),
            ..hm_data::meta::MetaCardStats::default()
        };
        super::write_or_recover(&s.meta)
            .merge_external(&IndexMap::from([("CS2_029".to_string(), full)]));
        s.revisions
            .meta
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let sources = s.meta_sources_shard(None);
        assert_eq!(
            keys(&sources.value["CS2_029"]),
            fields::<contract::MetaStatSourceEntry>(),
            "metaStatsSources：{}",
            sources.value
        );
        let typed: IndexMap<String, hm_core::types::MetaStatSourceEntry> =
            serde_json::from_value((*sources.value).clone()).expect("是 MetaStatSourceEntry 表");
        assert_eq!(
            typed["CS2_029"].wr,
            Some(hm_core::types::MetaStatSource::Cloud)
        );
    }

    #[test]
    fn meta_and_cloud_shards_are_stable_across_frames() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        // 键没变 → 同一个 revision、同一个 Arc（不深拷贝，AR-06）
        let (a, b) = (s.meta_shard(None), s.meta_shard(None));
        assert_eq!(a.rev, b.rev);
        assert!(std::sync::Arc::ptr_eq(&a.value, &b.value));
        let (c, d) = (s.cloud_shard_enabled(false), s.cloud_shard_enabled(false));
        assert_eq!(c.rev, d.rev);
        assert!(std::sync::Arc::ptr_eq(&c.value, &d.value));
        // 云关闭且没有原型过期信息时整块缺省
        assert!(c.value.is_null() || c.value.is_object());
        // 输入键变了（云开关）→ 新 revision
        assert_ne!(s.cloud_shard_enabled(true).rev, c.rev);
        // meta 版本号抬了 → 新 revision
        s.revisions
            .meta
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        assert_ne!(s.meta_shard(None).rev, a.rev);
    }

    /// `MatchLite::shares_deck_list` 是 `matches_share_deck_list` 的「指纹预算好」版本，
    /// 两者在同一组输入上必须给同一答案——否则把指纹搬到锁外就改了口径。
    #[test]
    fn shares_deck_list_matches_the_core_predicate() {
        use hm_core::deckstring::{deck_list_fingerprint, matches_share_deck_list};

        const A: &str = "AAECAa0GAewHAoYIicMCAA==";
        const A_SHARE: &str =
            "### 我的卡组\n# 职业：德鲁伊\nAAECAa0GAewHAoYIicMCAA==\n# 1x 蓝腮战士";
        const B: &str = "AAECAa0GAAGGCAA=";
        // 解不开的码：`deck_list_fingerprint` 返回 None，只剩逐字相等那一条路
        const JUNK: &str = "not-a-deck-code";

        let row = |code: Option<&str>| super::MatchLite {
            deck_fingerprint: deck_list_fingerprint(code),
            deck_code: code.map(str::to_owned),
            opp_name: None,
            result: "WON".to_string(),
            game_type: None,
        };
        let cases: [(Option<&str>, &str); 8] = [
            (Some(A), A),       // 逐字相等
            (Some(A_SHARE), A), // 码不同、牌表相同（分享文本）
            (Some(A), A_SHARE), // 反向
            (Some(B), A),       // 另一套牌
            (None, A),          // 旧记录没有卡组码
            (Some(""), A),      // 空码
            (Some(JUNK), JUNK), // 两边都解不开，但逐字相等
            (Some(JUNK), A),    // 解不开且不相等
        ];
        for (stored, current) in cases {
            let expected = matches_share_deck_list(stored, Some(current));
            let actual = row(stored)
                .shares_deck_list(current, deck_list_fingerprint(Some(current)).as_deref());
            assert_eq!(actual, expected, "stored={stored:?} current={current}");
        }
        // 自证扫描面：这组输入里真假两种答案都出现过，不是「全 false 也全过」
        assert!(cases
            .iter()
            .any(|(stored, current)| matches_share_deck_list(*stored, Some(current))));
        assert!(cases
            .iter()
            .any(|(stored, current)| !matches_share_deck_list(*stored, Some(current))));
    }

    #[test]
    fn cards_db_vm_has_contract_fields() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let vm = serde_json::to_value(s.cards_db_vm()).expect("序列化");
        assert!(vm.get("status").is_some());
        assert!(vm.get("locale").is_some());
        assert_eq!(vm["count"], json!(0));
    }

    #[test]
    fn settings_snapshot_maps_to_cloud_slice() {
        let snap = SettingsSnapshot {
            constructed_rank: "legend".to_string(),
            constructed_time: "past-seven".to_string(),
            bg_mmr_slice: "mmr-100".to_string(),
            bg_time_slice: "past-three".to_string(),
            // 竞技场的拼写与构筑不同：`past-7` 而不是 `past-seven`（后者 403）
            arena_time_slice: "past-7".to_string(),
            ..SettingsSnapshot::default()
        };
        let slice = snap.cloud_slice();
        assert_eq!(slice.constructed_rank, "legend");
        assert_eq!(slice.constructed_time, "past-seven");
        assert_eq!(slice.bg_time_slice, "past-three");
        assert_eq!(slice.arena_time_slice.as_deref(), Some("past-7"));
        // 非法值回落默认
        let bad = SettingsSnapshot {
            constructed_rank: "nope".to_string(),
            ..SettingsSnapshot::default()
        };
        assert_eq!(bad.cloud_slice().constructed_rank, "legend-diamond");
    }

    /// 构筑刷新键：切片段变化只重拉，牌表 / 环境 / 职业变化才作废旧云数据。
    #[test]
    fn constructed_refresh_debounces_and_invalidates_by_identity() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let input = |cards: &[&str], coin: Option<&str>, format: &str| ConstructedInput {
            preferred_card_ids: cards.iter().map(|c| (*c).to_string()).collect(),
            mulligan: hm_data::cloud::parse::constructed_mulligan_slice_from(coin, None),
            format: format.to_string(),
            hero_class: "MAGE".to_string(),
        };
        // 装一份「已经刷过」的云状态，好看出作废
        s.with_cloud_state_mut_for_test(|st| {
            st.constructed_loaded = true;
            st.stats_fetched_at = Some(1.0);
        });

        assert!(
            s.schedule_constructed_refresh(input(&["A"], None, "standard"), false, 1_000),
            "首次必排"
        );
        assert!(
            !s.schedule_constructed_refresh(input(&["A"], None, "standard"), false, 1_000),
            "键没变不重排"
        );
        // 合并窗：500 ms 之前不到期
        assert!(!s.constructed_refresh_due(1_400));
        assert!(s.constructed_refresh_due(1_500));
        assert!(!s.constructed_refresh_due(9_999), "到期只消费一次");

        // 切片段变化：重拉但**不**作废旧云数据
        s.with_cloud_state_mut_for_test(|st| st.constructed_loaded = true);
        assert!(s.schedule_constructed_refresh(
            input(&["A"], Some("coin"), "standard"),
            false,
            2_000
        ));
        assert!(
            s.with_cloud_state(|st| st.constructed_loaded),
            "先后手变化不该丢旧云数据"
        );

        // 牌表变化：作废
        assert!(s.schedule_constructed_refresh(
            input(&["B"], Some("coin"), "standard"),
            false,
            3_000
        ));
        assert!(
            s.with_cloud_state(|st| !st.constructed_loaded && st.stats_fetched_at.is_none()),
            "牌表变化要作废旧云数据"
        );
    }

    /// WP-4B（F1-02）：落库前按此刻的 meta 给起手逐张写调度建议（悬浮层留牌徽章同口径）。
    /// 云端构筑没匹配到原型（跨原型聚合）时，云端来源的留牌率不当建议；匹配到原型后 ≥55 留、
    /// ≤45 换；没数据的牌不给；换入的牌不写。
    #[test]
    fn mulligan_advice_snapshot_follows_meta_trust() {
        use hm_core::types::{MatchMulligan, MatchMulliganCard, MatchRecord, MulliganAdvice};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let stat = |keep: f64| hm_data::meta::MetaCardStats {
            mull_keep: Some(keep),
            mull_keep_n: Some(800.0),
            mull_keep_reliable: Some(true),
            ..hm_data::meta::MetaCardStats::default()
        };
        let mut cloud = IndexMap::new();
        cloud.insert("CS2_029".to_string(), stat(70.0));
        cloud.insert("EX1_066".to_string(), stat(30.0));
        super::write_or_recover(&s.meta).merge_external(&cloud);
        let card = |id: &str| MatchMulliganCard {
            card_id: id.to_string(),
            name: id.to_string(),
            advice: None,
        };
        let rec = || MatchRecord {
            ts: 1,
            result: "WON".to_string(),
            mulligan: Some(MatchMulligan {
                initial: vec![card("CS2_029"), card("EX1_066"), card("NO_DATA_1")],
                replaced: vec![card("EX1_066")],
                final_hand: vec![card("CS2_029"), card("NO_DATA_1"), card("CS2_029")],
                coin: false,
            }),
            ..MatchRecord::default()
        };
        let advice_of = |r: &MatchRecord| -> Vec<Option<MulliganAdvice>> {
            r.mulligan
                .as_ref()
                .map(|m| m.initial.iter().map(|c| c.advice).collect())
                .unwrap_or_default()
        };

        let mut aggregate = rec();
        s.attach_mulligan_advice(&mut aggregate);
        assert_eq!(
            advice_of(&aggregate),
            vec![None, None, None],
            "跨原型聚合不给建议"
        );

        super::write_or_recover(&s.cloud_state).constructed_selection =
            Some(hm_data::cloud::parse::ConstructedSelection::Archetype {
                archetype_id: 7,
                archetype_name: "test".to_string(),
                matched_cards: 12,
                coin_play: None,
                opponent_class: None,
            });
        let mut matched = rec();
        s.attach_mulligan_advice(&mut matched);
        assert_eq!(
            advice_of(&matched),
            vec![Some(MulliganAdvice::Keep), Some(MulliganAdvice::Swap), None]
        );
        let m = matched.mulligan.as_ref().expect("有调度记录");
        assert!(
            m.final_hand.iter().all(|c| c.advice.is_none()),
            "建议只写起手"
        );

        // 没有调度记录的战绩原样返回
        let mut plain = MatchRecord {
            ts: 2,
            result: "LOST".to_string(),
            ..MatchRecord::default()
        };
        s.attach_mulligan_advice(&mut plain);
        assert!(plain.mulligan.is_none());
    }

    /// CR-34：刷新卡库（同路径重载本地 meta）保留已合并的云 meta；换牌表作废时才退回纯本地。
    #[test]
    fn reload_local_meta_keeps_cloud_until_deck_invalidates() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        s.reload_local_meta(false);
        let mut cloud = indexmap::IndexMap::new();
        cloud.insert(
            "CLOUD_ONLY_1".to_string(),
            hm_data::meta::MetaCardStats {
                wr: Some(61.0),
                wr_n: Some(500.0),
                wr_reliable: Some(true),
                ..hm_data::meta::MetaCardStats::default()
            },
        );
        super::write_or_recover(&s.meta).merge_external(&cloud);
        let wr = |s: &Stores| s.with_meta(|m| m.get("CLOUD_ONLY_1").and_then(|st| st.wr));
        assert_eq!(wr(&s), Some(61.0));
        s.reload_local_meta(false); // refresh-cards
        assert_eq!(wr(&s), Some(61.0), "刷新卡库不丢云 meta");
        assert!(s.set_meta_demo_mode(true));
        assert_eq!(wr(&s), Some(61.0), "切演示模式不丢云 meta");
        let input = |card: &str| ConstructedInput {
            preferred_card_ids: vec![card.to_string()],
            mulligan: hm_data::cloud::parse::constructed_mulligan_slice_from(None, None),
            format: "standard".to_string(),
            hero_class: "MAGE".to_string(),
        };
        assert!(s.schedule_constructed_refresh(input("A"), true, 1_000));
        assert!(s.schedule_constructed_refresh(input("B"), true, 2_000));
        assert_eq!(wr(&s), None, "牌表变化作废云 meta");
    }

    /// 没有本帧候选、也没有可回放的上一帧：三选一直接缺省，不打分。
    #[test]
    fn arena_offer_is_absent_without_memory_candidates() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        assert!(s
            .build_arena_offer(&super::ArenaOfferInput::default(), true)
            .is_none());
        let only_scene = super::ArenaOfferInput {
            scene: Some("DRAFT".to_string()),
            ..super::ArenaOfferInput::default()
        };
        assert!(s.build_arena_offer(&only_scene, true).is_none());
    }

    /// B3-13：新一轮选秀模式未知（没有对局、没有重抽）时三选一用**普通**表打分——普通是默认
    /// 入口；旧实现先取地下表。
    #[test]
    fn unknown_mode_offer_scores_with_the_normal_table() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        test_load_cards(
            &s,
            &json!([
                { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4 },
                { "id": "CS2_033", "dbfId": 395, "name": "水元素", "cost": 4 },
                { "id": "CS2_024", "dbfId": 662, "name": "寒冰箭", "cost": 2 }
            ]),
        );
        let stat = |wr: f64| hm_data::cloud::parse::ArenaCardCloudStat {
            deck_wr: Some(wr),
            deck_n: Some(5000.0),
            ..Default::default()
        };
        s.with_cloud_state_mut_for_test(|st| {
            st.arena_cards = Some(IndexMap::from([("CS2_029".to_string(), stat(52.0))]));
            st.arena_ug_cards = Some(IndexMap::from([("CS2_029".to_string(), stat(66.0))]));
        });
        s.with_arena(|a| {
            a.begin_run(Some("draft:9"), Some(1), false);
        });
        let offer = s
            .build_arena_offer(
                &ArenaOfferInput {
                    choices: Some(vec!["CS2_029".into(), "CS2_033".into(), "CS2_024".into()]),
                    scene: Some("DRAFT".into()),
                    ..ArenaOfferInput::default()
                },
                true,
            )
            .expect("有候选");
        assert_eq!(
            offer.stats_mode,
            Some(hm_core::types::ArenaStatsMode::Normal),
            "模式未知：普通表优先"
        );
        assert_eq!(offer.cards[0].wr, Some(52.0));
    }

    /// WP-4D（F1-06 a）：传说组三选一（带礼包子卡）接上整组分——父卡挂整组均分 / 最低分，
    /// 推荐按整组分走（父卡 A 逐张最强、配套弱，推荐落在整组更好的 B）。
    #[test]
    fn legendary_group_offer_carries_group_scores() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        test_load_cards(
            &s,
            &json!([
                { "id": "LEG_A", "dbfId": 1, "name": "传说 A", "cost": 5 },
                { "id": "LEG_B", "dbfId": 2, "name": "传说 B", "cost": 5 },
                { "id": "LEG_C", "dbfId": 3, "name": "传说 C", "cost": 5 },
                { "id": "A_1", "dbfId": 4, "name": "A1", "cost": 1 },
                { "id": "B_1", "dbfId": 5, "name": "B1", "cost": 1 },
                { "id": "C_1", "dbfId": 6, "name": "C1", "cost": 1 }
            ]),
        );
        let stat = |wr: f64| hm_data::cloud::parse::ArenaCardCloudStat {
            deck_wr: Some(wr),
            deck_n: Some(5000.0),
            in_starting_deck: Some(5000.0),
            ..Default::default()
        };
        s.with_cloud_state_mut_for_test(|st| {
            st.arena_cards = Some(IndexMap::from([
                ("LEG_A".to_string(), stat(62.0)),
                ("A_1".to_string(), stat(44.0)),
                ("LEG_B".to_string(), stat(58.0)),
                ("B_1".to_string(), stat(57.0)),
                ("LEG_C".to_string(), stat(55.0)),
                ("C_1".to_string(), stat(50.0)),
            ]));
        });
        s.with_arena(|a| {
            a.begin_run(Some("draft:4"), Some(1), false);
        });
        let offer = s
            .build_arena_offer(
                &ArenaOfferInput {
                    choices: Some(vec!["LEG_A".into(), "LEG_B".into(), "LEG_C".into()]),
                    packages: Some(vec![
                        vec!["A_1".into()],
                        vec!["B_1".into()],
                        vec!["C_1".into()],
                    ]),
                    scene: Some("DRAFT".into()),
                    ..ArenaOfferInput::default()
                },
                true,
            )
            .expect("有候选");
        let card = |id: &str| {
            offer
                .cards
                .iter()
                .find(|c| c.card_id == id)
                .expect(id)
                .clone()
        };
        assert_eq!(card("LEG_A").package_avg, Some(53.0));
        assert_eq!(card("LEG_A").package_min, Some(44.0));
        assert_eq!(card("LEG_B").package_avg, Some(57.5));
        assert_eq!(card("LEG_B").package_size, Some(2));
        assert_eq!(card("LEG_B").recommended, Some(true), "推荐按整组分");
        assert!(card("LEG_A").recommended.is_none());
        assert!(card("A_1").package_avg.is_none(), "子卡不挂整组分");
    }

    /// WP-4D（F1-06 b）：地下竞技场重抽中，`hs.arenaRedraft` 给当前牌组按云端分从低到高的整副排序，
    /// 最低的 5 张标「可考虑替换」；不在重抽中时缺省。
    #[test]
    fn redraft_ranks_the_current_deck_while_redrafting() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let stat = |wr: f64| hm_data::cloud::parse::ArenaCardCloudStat {
            deck_wr: Some(wr),
            deck_n: Some(5000.0),
            in_starting_deck: Some(5000.0),
            ..Default::default()
        };
        s.with_cloud_state_mut_for_test(|st| {
            st.arena_ug_cards = Some(IndexMap::from([
                ("W1".to_string(), stat(41.0)),
                ("W2".to_string(), stat(42.0)),
                ("W3".to_string(), stat(43.0)),
                ("W4".to_string(), stat(44.0)),
                ("M1".to_string(), stat(50.0)),
                ("S1".to_string(), stat(60.0)),
            ]));
        });
        s.with_arena(|a| {
            a.begin_run(Some("draft:5"), Some(1), false);
            for id in ["S1", "W3", "M1", "W1", "W1", "W4", "W2", "NODATA"] {
                a.add_pick(id, id, None);
            }
        });
        s.bump_arena_revision();
        assert!(s.arena_redraft(true).is_none(), "不在重抽中时缺省");

        s.with_arena(|a| a.begin_redraft(Some(2)));
        s.bump_arena_revision();
        let vm = s.arena_redraft(true).expect("重抽中给整副排序");
        let run_id = s
            .with_arena(|a| a.current().map(|r| r.id.clone()))
            .expect("进行中");
        assert_eq!(vm.run_id, run_id);
        assert_eq!(vm.replace_n, 5);
        assert_eq!(
            vm.stats_mode,
            Some(hm_core::types::ArenaStatsMode::Underground)
        );
        let rows: Vec<(&str, i64, Option<i64>)> = vm
            .cards
            .iter()
            .map(|c| (c.card_id.as_str(), c.count, c.replace_count))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("W1", 2, Some(2)),
                ("W2", 1, Some(1)),
                ("W3", 1, Some(1)),
                ("W4", 1, Some(1)),
                ("M1", 1, None),
                ("S1", 1, None),
                ("NODATA", 1, None),
            ]
        );
        assert!(s.arena_redraft(false).is_none(), "云统计关着没有分可排");
    }

    /// A1-07：一次性竞技场修复在重放每个会话的 Arena.log 之后，还要读同会话的 Decks.log 把
    /// 竞技场开局码重绑到轮次上（D3「开局码指纹优先归轮」的原料）；Arena.log 按文件尾锚定
    /// 跨日（`scan_catchup_day_rollbacks`，TS `reset(sessionDir)` 的 P2-13）；标记升到 v3，
    /// 已经跑过 Rust v2 的用户补跑一次。旧实现不读 Decks.log、`scan: None`，照样写 v2 标记。
    #[test]
    fn one_shot_repair_rebinds_deck_codes_and_anchors_multi_day_sessions() {
        use std::time::{Duration, UNIX_EPOCH};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        // 已跑过 Rust v2 修复的用户：旧标记在也要补跑
        std::fs::write(dir.path().join("arena-repaired-v2"), "1\nfiles=1\n").expect("写旧标记");
        let logs = dir.path().join("Logs");
        let session = logs.join("Hearthstone_2026_09_20_10_00_00");
        std::fs::create_dir_all(&session).expect("建会话目录");
        let code = deck_code(vec![(315, 2)]);
        std::fs::write(
            session.join("Arena.log"),
            "D 11:00:00.0000000 DraftManager.OnBegin - Draft Deck ID: 555\n\
             D 12:00:00.0000000 Client chooses: 火球术 (CS2_029)\n",
        )
        .expect("写 Arena.log");
        std::fs::write(
            session.join("Decks.log"),
            format!(
                "I 12:30:00.0000000 Starting Arena Game With Deck:\n\
                 I 12:30:00.0000000 ### 竞技场\n\
                 I 12:30:00.0000000 # Deck ID: 555\n\
                 I 12:30:00.0000000 {code}\n"
            ),
        )
        .expect("写 Decks.log");
        // 会话跨了两天：Arena.log 最后一次写入在 09-22 12:30（UTC 口径的 epoch）
        let mtime = UNIX_EPOCH + Duration::from_millis(1_790_080_200_000);
        std::fs::File::options()
            .write(true)
            .open(session.join("Arena.log"))
            .and_then(|f| f.set_modified(mtime))
            .expect("改 mtime");
        assert!(super::repair_arena_once(&s, &logs.to_string_lossy()));
        let run = s
            .with_arena(|a| a.list().first().cloned())
            .expect("修出一轮");
        assert_eq!(run.run_key.as_deref(), Some("draft:555"));
        assert_eq!(
            run.deck_codes,
            Some(vec![code]),
            "Decks.log 的开局码重绑到轮次上"
        );
        // 文件尾锚定：开始时刻落在最后一次写入那天（旧实现按会话目录名那天，早了两天）
        assert!(
            1_790_080_200_000 - run.start_ts < 24 * 3_600_000,
            "startTs {} 没按文件尾锚定",
            run.start_ts
        );
        assert!(dir.path().join("arena-repaired-v3").exists(), "标记升 v3");
        // 幂等：标记在就不再跑
        assert!(!super::repair_arena_once(&s, &logs.to_string_lossy()));
    }

    /// C2-03：Decks.log 排队开局码「解码 → 权威牌集整表替换」（规格 D3 / N03 优先级 2）。
    /// 卡库未就绪时只记码、挂起；卡库就绪（`retry_pending_arena_decks`）后重投，轮次牌组换成
    /// 开局码的牌表——内存侧车关着时，这是漏抓 / 礼包子卡 / 重抽后牌组得到纠正的唯一来源。
    /// 旧实现只把码记到轮次上，`apply_queued_arena_deck` 生产不可达。
    #[test]
    fn queued_arena_deckstring_becomes_the_authoritative_deck() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        s.with_arena(|a| {
            a.begin_run(Some("draft:42"), Some(100), false);
            a.add_pick("CS2_029", "火球术", Some(110));
        });
        let code = deck_code(vec![(315, 2), (395, 3)]);
        assert!(s.bind_arena_queue_deck("42", &code), "码先记到轮次上");
        let run = s.with_arena(|a| a.current().cloned()).expect("轮次");
        assert_eq!(run.deck_codes, Some(vec![code.clone()]));
        assert!(run.deck.is_none(), "卡库没就绪：解不全，不许拿残缺牌表覆盖");
        test_load_cards(
            &s,
            &json!([
                { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "rarity": "FREE" },
                { "id": "CS2_033", "dbfId": 395, "name": "水元素", "cost": 4, "rarity": "FREE" }
            ]),
        );
        let rev = s.arena_revision();
        assert!(s.retry_pending_arena_decks(), "卡库就绪后重投");
        assert!(s.arena_revision() > rev, "抬 arenaRevision");
        let run = s.with_arena(|a| a.current().cloned()).expect("轮次");
        let deck: Vec<(String, i64)> = run
            .deck
            .unwrap_or_default()
            .into_iter()
            .map(|e| (e.card_id, e.count))
            .collect();
        assert_eq!(
            deck,
            vec![("CS2_029".to_string(), 2), ("CS2_033".to_string(), 3)],
            "竞技场不限张数：3 张水元素照记"
        );
        assert_eq!(run.picks.len(), 5, "选牌流水按权威牌集对齐");
        // 卡库已就绪时直接落：新一轮的码一到就替换
        s.with_arena(|a| {
            a.begin_run(Some("draft:43"), Some(200), false);
        });
        assert!(s.bind_arena_queue_deck("43", &deck_code(vec![(315, 1)])));
        let run = s.with_arena(|a| a.current().cloned()).expect("轮次");
        assert_eq!(run.deck.map(|d| d.len()), Some(1));
    }

    /// IR2-I-08：竞技场开局码的备牌区（E.T.C. 的乐队、贝阿特丽克丝的并入随从）落到轮次上，
    /// 按随包 deckModel.json 标出并入份数；`ArenaRun.deck` 存并入前的主牌区。用户裁决：并入类按份数并进
    /// 轮次行的牌表（逐抓评分 / 套分同口径），不进牌库的乐队单列；轮次行给竞技场页补好卡名 / 主人名。
    /// 旧实现只解主牌区，备牌区整段丢弃；r7-data 只单列、没并进牌表。
    #[test]
    fn arena_opening_code_sideboards_reach_the_run_and_the_row() {
        use hm_core::deckstring::{encode_deckstring, DeckDefinition, SideboardCard};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        test_load_cards(
            &s,
            &json!([
                { "id": "ETC_080", "dbfId": 90749, "name": "乐队经理", "cost": 3, "rarity": "LEGENDARY" },
                { "id": "JAIL_397", "dbfId": 126621, "name": "贝阿特丽克丝", "cost": 5, "rarity": "LEGENDARY" },
                { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "rarity": "FREE" },
                { "id": "SB_DRUM", "dbfId": 900001, "name": "鼓手", "cost": 2, "rarity": "FREE" },
                { "id": "SB_GUITAR", "dbfId": 900002, "name": "吉他手", "cost": 3, "rarity": "FREE" },
                { "id": "SB_MINI", "dbfId": 900003, "name": "小随从", "cost": 2, "rarity": "FREE" }
            ]),
        );
        s.with_arena(|a| {
            a.begin_run(Some("draft:9"), Some(100), false);
        });
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(90749, 1), (126621, 1), (315, 2)],
            sideboards: vec![
                SideboardCard {
                    card: 900001,
                    owner: 90749,
                    count: 1,
                },
                SideboardCard {
                    card: 900002,
                    owner: 90749,
                    count: 1,
                },
                SideboardCard {
                    card: 900003,
                    owner: 126621,
                    count: 1,
                },
            ],
        })
        .expect("编码带备牌区的码");
        assert!(s.bind_arena_queue_deck("9", &code));
        let run = s.with_arena(|a| a.current().cloned()).expect("轮次");
        let mut deck: Vec<String> = run
            .deck
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.card_id)
            .collect();
        deck.sort();
        assert_eq!(
            deck,
            ["CS2_029", "ETC_080", "JAIL_397"],
            "主牌区不混进备牌区的牌"
        );
        let sideboards = run.sideboards.clone().expect("备牌区落到轮次上");
        let merge_of = |card: &str| {
            sideboards
                .iter()
                .find(|e| e.card_id == card)
                .map(|e| (e.owner_card_id.clone(), e.merge_copies))
        };
        assert_eq!(merge_of("SB_DRUM"), Some(("ETC_080".to_string(), None)));
        assert_eq!(merge_of("SB_GUITAR"), Some(("ETC_080".to_string(), None)));
        assert_eq!(
            merge_of("SB_MINI"),
            Some(("JAIL_397".to_string(), Some(10))),
            "贝阿特丽克丝按 deckModel.json 并入 ×10"
        );
        let rows = s.build_arena_run_rows(false, "", None).rows;
        let picks: Vec<(String, String)> = rows[0]["picks"]
            .as_array()
            .expect("逐抓评分行")
            .iter()
            .map(|p| {
                (
                    p["cardId"].as_str().unwrap_or_default().to_string(),
                    p["name"].as_str().unwrap_or_default().to_string(),
                )
            })
            .collect();
        assert_eq!(
            picks.len(),
            1 + 1 + 2 + 10,
            "两张主人 + 两张火球 + 并入的 10 张：{picks:?}"
        );
        assert_eq!(
            picks
                .iter()
                .filter(|(id, name)| id == "SB_MINI" && name == "小随从")
                .count(),
            10,
            "贝阿特丽克丝按份数并进牌表（卡名取卡库）"
        );
        assert!(
            picks
                .iter()
                .all(|(id, _)| id != "SB_DRUM" && id != "SB_GUITAR"),
            "E.T.C. 的乐队不进牌库：{picks:?}"
        );
        assert_eq!(
            rows[0]["deck"].as_array().map(Vec::len),
            Some(3),
            "行上的 deck 仍是并入前的主牌区"
        );
        // WASM 批 1 + NEW-core-data-03：标题张数 = 牌表行数（含并入的 10 张），不是 deck 合计 4；
        // 曲线按同一份牌表分桶（乐队经理 3、贝阿特丽克丝 5、火球 4 ×2、小随从 2 ×10）；进行中 0 胜不上色
        assert_eq!(rows[0]["displayCount"], json!(14), "{}", rows[0]);
        assert_eq!(rows[0]["curve"], json!([0, 0, 10, 1, 2, 1, 0, 0]));
        assert!(rows[0].get("tone").is_none());
        let row_sideboards = rows[0]["sideboards"].as_array().expect("行上带备牌区");
        assert_eq!(row_sideboards.len(), 3);
        let mini = row_sideboards
            .iter()
            .find(|e| e["cardId"] == json!("SB_MINI"))
            .expect("并入随从");
        assert_eq!(mini["name"], json!("小随从"));
        assert_eq!(mini["ownerName"], json!("贝阿特丽克丝"));
        assert_eq!(mini["mergeCopies"], json!(10));
        assert_eq!(mini["cost"], json!(2));
    }

    /// C2-10：一次性修复（卡库未就绪的重放）里读不到稀有度的轮次，卡库就绪后补做传说团队
    /// 预览折叠（A-22）。旧实现从不调 `set_rarity_of`，三张预览各记一次选牌、永不折叠。
    #[test]
    fn cards_ready_renormalizes_rarity_blind_replayed_runs() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        s.with_arena(|a| {
            a.begin_replay_session();
            a.begin_run(Some("draft:7"), Some(1), true);
            for (i, id) in ["LEG_A", "LEG_B", "LEG_C", "COM_A"].into_iter().enumerate() {
                a.add_pick(id, "", Some(2 + i as i64));
            }
            a.end_replay_session();
        });
        assert_eq!(
            s.with_arena(|a| a.current().map(|r| r.picks.len())),
            Some(4),
            "卡库没就绪：认不出传说，照记"
        );
        test_load_cards(
            &s,
            &json!([
                { "id": "LEG_A", "dbfId": 9001, "name": "A", "cost": 5, "rarity": "LEGENDARY" },
                { "id": "LEG_B", "dbfId": 9002, "name": "B", "cost": 5, "rarity": "LEGENDARY" },
                { "id": "LEG_C", "dbfId": 9003, "name": "C", "cost": 5, "rarity": "LEGENDARY" },
                { "id": "COM_A", "dbfId": 9004, "name": "D", "cost": 1, "rarity": "COMMON" }
            ]),
        );
        assert!(s.retry_pending_arena_decks());
        let picks: Vec<String> = s
            .with_arena(|a| a.current().map(|r| r.picks.clone()))
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.card_id)
            .collect();
        assert_eq!(picks, vec!["LEG_C".to_string(), "COM_A".to_string()]);
    }

    /// IR-B-05：冷启动追赶（`catchup = true`，不走一次性修复）赶在卡库就绪之前时，传说团队预览的
    /// 多张传说同样登记，卡库就绪后补折叠。旧实现只在一次性修复的重放期登记（C2-10 只补了那条路）。
    #[test]
    fn cards_ready_renormalizes_rarity_blind_catchup_runs() {
        use hm_core::log::arena::ArenaEvent;
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        s.on_arena_event(
            &ArenaEvent::Begin {
                run_key: Some("draft:8".into()),
                ts: Some(1),
            },
            true,
        );
        for (i, id) in ["LEG_A", "LEG_B", "LEG_C", "COM_A"].into_iter().enumerate() {
            s.on_arena_event(
                &ArenaEvent::Pick {
                    card_id: id.to_string(),
                    name: String::new(),
                    ts: Some(2 + i as i64),
                },
                true,
            );
        }
        assert_eq!(
            s.with_arena(|a| a.current().map(|r| r.picks.len())),
            Some(4),
            "卡库没就绪：认不出传说，照记"
        );
        test_load_cards(
            &s,
            &json!([
                { "id": "LEG_A", "dbfId": 9001, "name": "A", "cost": 5, "rarity": "LEGENDARY" },
                { "id": "LEG_B", "dbfId": 9002, "name": "B", "cost": 5, "rarity": "LEGENDARY" },
                { "id": "LEG_C", "dbfId": 9003, "name": "C", "cost": 5, "rarity": "LEGENDARY" },
                { "id": "COM_A", "dbfId": 9004, "name": "D", "cost": 1, "rarity": "COMMON" }
            ]),
        );
        assert!(s.retry_pending_arena_decks(), "追赶期登记过的轮次要补折叠");
        let picks: Vec<String> = s
            .with_arena(|a| a.current().map(|r| r.picks.clone()))
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.card_id)
            .collect();
        assert_eq!(picks, vec!["LEG_C".to_string(), "COM_A".to_string()]);
    }

    /// 一份跨两天的会话目录：Arena.log 只有 `OnBegin - Draft Deck ID: 555` + 一次选牌，
    /// 最后一次写入在 09-22 12:30（与 A1-07 用例同一份口径）。
    fn write_multi_day_arena_session(root: &std::path::Path) -> std::path::PathBuf {
        use std::time::{Duration, UNIX_EPOCH};
        let logs = root.join("Logs");
        let session = logs.join("Hearthstone_2026_09_20_10_00_00");
        std::fs::create_dir_all(&session).expect("建会话目录");
        std::fs::write(
            session.join("Arena.log"),
            "D 11:00:00.0000000 DraftManager.OnBegin - Draft Deck ID: 555\n\
             D 12:00:00.0000000 Client chooses: 火球术 (CS2_029)\n",
        )
        .expect("写 Arena.log");
        let mtime = UNIX_EPOCH + Duration::from_millis(1_790_080_200_000);
        std::fs::File::options()
            .write(true)
            .open(session.join("Arena.log"))
            .and_then(|f| f.set_modified(mtime))
            .expect("改 mtime");
        logs
    }

    /// IR-B-02：跑过 Rust v2 的用户，v2 缺跨日锚定落下的偏早轮次在 v3 补跑时纠正到文件尾锚定那一天。
    /// 旧实现 `begin_run` 命中已有 runKey 从不改 `start_ts`，A1-07 升 v3 只兑现了开局码重绑那一半。
    #[test]
    fn one_shot_repair_redates_runs_left_early_by_v2() {
        const DAY: i64 = 24 * 3_600_000;
        // 同一份会话在空存储上修一遍，拿到文件尾锚定的正确时刻（与跑测试的机器时区无关）
        let fresh_dir = tempfile::tempdir().expect("临时目录");
        let fresh = open(fresh_dir.path());
        let fresh_logs = write_multi_day_arena_session(fresh_dir.path());
        assert!(super::repair_arena_once(
            &fresh,
            &fresh_logs.to_string_lossy()
        ));
        let expected = fresh
            .with_arena(|a| a.list().first().map(|r| r.start_ts))
            .expect("修出一轮");

        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        // v2 落盘的同一轮：开始时刻早了两天
        s.with_arena(|a| {
            a.begin_run(Some("draft:555"), Some(expected - 2 * DAY), false);
            a.flush();
        });
        std::fs::write(dir.path().join("arena-repaired-v2"), "1\nfiles=1\n").expect("写旧标记");
        let logs = write_multi_day_arena_session(dir.path());
        assert!(super::repair_arena_once(&s, &logs.to_string_lossy()));
        let runs = s.with_arena(|a| a.list().to_vec());
        assert_eq!(runs.len(), 1, "同键复用同一轮");
        assert_eq!(runs[0].run_key.as_deref(), Some("draft:555"));
        assert_eq!(
            runs[0].start_ts, expected,
            "偏早两天的存量轮次按文件尾锚定纠正"
        );
    }

    /// IR-B-03：一次性修复里 Decks.log 与 Arena.log 同口径有损读——炉石正在写的会话尾部截在多字节
    /// 字符中间，旧实现 `read_to_string` 严格 UTF-8 整份丢掉，该会话轮次拿不到开局码。
    #[test]
    fn one_shot_repair_reads_a_truncated_decks_log() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let logs = dir.path().join("Logs");
        let session = logs.join("Hearthstone_2026_09_21_10_00_00");
        std::fs::create_dir_all(&session).expect("建会话目录");
        std::fs::write(
            session.join("Arena.log"),
            "D 11:00:00.0000000 DraftManager.OnBegin - Draft Deck ID: 777\n\
             D 12:00:00.0000000 Client chooses: 火球术 (CS2_029)\n",
        )
        .expect("写 Arena.log");
        let code = deck_code(vec![(315, 2)]);
        let mut decks = format!(
            "I 12:30:00.0000000 Starting Arena Game With Deck:\n\
             I 12:30:00.0000000 ### 竞技场\n\
             I 12:30:00.0000000 # Deck ID: 777\n\
             I 12:30:00.0000000 {code}\n\
             I 12:40:00.0000000 Finding Game With Deck: 竞"
        )
        .into_bytes();
        // 「竞」的三个字节只写进去两个：整份不再是合法 UTF-8
        decks.truncate(decks.len() - 1);
        assert!(String::from_utf8(decks.clone()).is_err());
        std::fs::write(session.join("Decks.log"), &decks).expect("写 Decks.log");
        assert!(super::repair_arena_once(&s, &logs.to_string_lossy()));
        let run = s
            .with_arena(|a| a.list().first().cloned())
            .expect("修出一轮");
        assert_eq!(
            run.deck_codes,
            Some(vec![code]),
            "截断的 Decks.log 照样重绑开局码"
        );
    }

    fn deck_code(cards: Vec<(i64, i64)>) -> String {
        hm_core::deckstring::encode_deckstring(&hm_core::deckstring::DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards,
            sideboards: vec![],
        })
        .expect("编码卡组码")
    }

    /// 同一牌表的另一种写法：无备牌区时省掉尾部 `0x00`（CR-36 之前本仓编码器的产物，
    /// 老用户战绩 / 竞技场存档里还留着这种码），两串码文本不同、牌表相同。
    fn legacy_variant(code: &str) -> String {
        use base64::Engine as _;
        let mut bytes = base64::engine::general_purpose::STANDARD
            .decode(code)
            .expect("解 base64");
        assert_eq!(bytes.pop(), Some(0), "编码器应以备牌区标志 0 收尾");
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    /// CR-24：同一牌表的两串不同卡组码，卡组战绩要并成一桶（生产注入真实牌表指纹）。
    #[test]
    fn deck_stats_merge_different_codes_of_the_same_list() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let a = deck_code(vec![(315, 2), (1007, 2)]);
        let b = legacy_variant(&a);
        assert_ne!(a, b, "前提：两串码文本不同");
        for (ts, code) in [(1_000, &a), (2_000, &b)] {
            let mut rec = record(ts);
            rec["deckCode"] = json!(code);
            assert!(s.on_match(&rec, false).appended);
        }
        let stats = s.with_matches(|m| m.deck_stats(&a, None));
        assert_eq!(stats.total, 2, "同牌表两串码应并成一桶：{stats:?}");
    }

    /// CR-23：竞技场 W/L 归轮按开局码指纹优先（D3），时间窗只兜底。
    #[test]
    fn arena_match_groups_by_opening_code_fingerprint_first() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let now = hm_data::clock::system_now_ms();
        let code_a = deck_code(vec![(315, 2), (1007, 2)]);
        let code_b = deck_code(vec![(315, 1), (1007, 1)]);
        s.with_arena(|a| {
            a.begin_run(Some("draft:1"), Some(now - 3 * 3_600_000), false);
            a.note_queued_arena_deck_code("1", &code_a);
            a.begin_run(Some("draft:2"), Some(now - 2 * 3_600_000), false);
            a.note_queued_arena_deck_code("2", &code_b);
        });
        // 时间上落在第 2 轮的窗口里，但开局码（旧写法，文本不同）属于第 1 轮
        let mut rec = record(now - 3_600_000);
        rec["gameType"] = json!("GT_ARENA");
        rec["deckCode"] = json!(legacy_variant(&code_a));
        assert!(s.on_match(&rec, false).appended);
        let rows = s.build_arena_run_rows(false, "", None).rows;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["wins"], json!(1), "第 1 轮该记这场胜：{rows:?}");
        assert_eq!(rows[1]["wins"], json!(0), "第 2 轮不该记");
    }

    /// IR2-I-05：竞技场轮次胜负在落库时固化进轮次；活动集滚动归档（2000 局上限）之后，
    /// 较早轮次仍是原战绩、赛制不变（修前现算只读活动集：0-0，模式未知时被重判为普通竞技场）。
    #[test]
    fn arena_run_record_survives_rolling_archive() {
        let dir = tempfile::tempdir().expect("临时目录");
        let now = hm_data::clock::system_now_ms();
        let hour = 3_600_000;
        let codes = [
            deck_code(vec![(315, 2), (1007, 2)]),
            deck_code(vec![(315, 1), (1007, 1)]),
            deck_code(vec![(315, 2), (1007, 1)]),
        ];
        let landed: Vec<serde_json::Value> = {
            let s = open(dir.path());
            s.with_arena(|a| {
                for (i, code) in codes.iter().enumerate() {
                    let n = i as i64;
                    a.begin_run(
                        Some(&format!("draft:{}", i + 1)),
                        Some(now - (30 - 10 * n) * hour),
                        false,
                    );
                    a.note_queued_arena_deck_code(&(i + 1).to_string(), code);
                }
            });
            // 第 1 轮地下竞技场 2-1，第 2 轮普通 1-2，第 3 轮普通 3-0
            let games: [(usize, &str, [&str; 3]); 3] = [
                (0, "GT_UNDERGROUND_ARENA", ["WON", "LOST", "WON"]),
                (1, "GT_ARENA", ["LOST", "WON", "LOST"]),
                (2, "GT_ARENA", ["WON", "WON", "WON"]),
            ];
            for (run, game_type, results) in games {
                for (k, result) in results.iter().enumerate() {
                    let ts = now - (30 - 10 * run as i64) * hour + (k as i64 + 1) * 60_000;
                    let mut rec = record(ts);
                    rec["gameType"] = json!(game_type);
                    rec["result"] = json!(result);
                    rec["deckCode"] = json!(codes[run]);
                    assert!(s.on_match(&rec, false).appended);
                }
            }
            let tallies: Vec<Option<hm_core::types::ArenaRunTally>> = s.with_arena(|a| {
                hm_data::arena::runs::sort_arena_runs_chronologically(a.list())
                    .into_iter()
                    .map(|r| r.tally)
                    .collect()
            });
            assert_eq!(
                tallies[0],
                Some(hm_core::types::ArenaRunTally {
                    normal_wins: 0,
                    normal_losses: 0,
                    underground_wins: 2,
                    underground_losses: 1,
                }),
                "落库即固化分账"
            );
            s.flush_dirty();
            s.with_matches(|m| m.list())
                .iter()
                .map(|r| serde_json::to_value(r).expect("序列化"))
                .collect()
        };
        assert_eq!(landed.len(), 9);
        // 之后又打了 2000 局天梯：写成快照（省掉 2000 次 WAL fsync），重开时 open 的滚动归档
        // 把最旧的 9 局竞技场挪进归档——与运行期逐局滚出是同一个 trim_to_cap
        let mut all = landed;
        all.extend((0..2000).map(|i| record(now + i)));
        std::fs::write(
            dir.path().join("matches.json"),
            serde_json::to_string(&serde_json::Value::Array(all)).expect("json"),
        )
        .expect("写快照");
        let _ = std::fs::remove_file(dir.path().join("matches.json.wal"));
        let s = open(dir.path());
        assert_eq!(s.with_matches(|m| m.len()), 2000, "活动集只留最近 2000 局");
        assert_eq!(
            s.with_matches(|m| m.archived_count()),
            9,
            "竞技场 9 局已滚进归档"
        );
        let rows = s.build_arena_run_rows(false, "", None).rows;
        assert_eq!(rows.len(), 3);
        let wl = |i: usize| (rows[i]["wins"].clone(), rows[i]["losses"].clone());
        assert_eq!(
            wl(0),
            (json!(2), json!(1)),
            "第 1 轮仍是 2-1：{:?}",
            rows[0]
        );
        assert_eq!(wl(1), (json!(1), json!(2)));
        assert_eq!(wl(2), (json!(3), json!(0)));
        assert_eq!(
            rows[0]["format"],
            json!("underground"),
            "赛制不被重判为普通竞技场"
        );
        assert!(rows[0].get("tally").is_none(), "行上只给合并后的胜负");
    }

    /// IR2-E-19：轮次行的逐抓评分带卡库稀有度（`arena_lookup_card` → `ArenaOfferCard.rarity`），竞技场页
    /// 选牌行宝石据此着色；卡库里没有的牌不带这个键。修前轮次行 `picks` 无稀有度，26 张宝石全是普通灰底。
    /// （传说走「传说 → 组卡」浏览缓冲、不直接落选牌流水，这里用史诗 / 基本卡。）
    #[test]
    fn arena_run_row_picks_carry_card_rarity() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        test_load_cards(
            &s,
            &json!([
                { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "rarity": "FREE" },
                { "id": "EX1_279", "dbfId": 1004, "name": "炎爆术", "cost": 10, "rarity": "EPIC" }
            ]),
        );
        s.with_arena(|a| {
            a.begin_run(Some("draft:e19"), Some(100), false);
            a.add_pick("EX1_279", "炎爆术", Some(110));
            a.add_pick("CS2_029", "火球术", Some(120));
            a.add_pick("NOPE_404", "未知", Some(130));
        });
        let rows = s.build_arena_run_rows(false, "", None).rows;
        assert_eq!(rows.len(), 1);
        let rarities: Vec<Option<&str>> = rows[0]["picks"]
            .as_array()
            .expect("picks")
            .iter()
            .map(|p| p["rarity"].as_str())
            .collect();
        assert_eq!(rarities, vec![Some("EPIC"), Some("FREE"), None]);
    }

    /// NEW-core-data-01：「清除全部战绩」落在竞技场落库固化步骤的中间——`settle_arena_run_tallies` 已取到
    /// 清除前的活动集投影（4 局 → 3-1）、还没回 `arena` 锁写入——之后，清除前的分账不得被写回轮次。
    /// 修前三段取锁之间无串行：清除把快照清成 `None`，settle 随即按「只增不减」写入 3-1，战绩已空、
    /// 竞技场页该轮仍是 3-1（裁决 I-05 的「清零」被悄悄抵消）。交错用探针在同一线程里确定地构造。
    #[test]
    fn clearing_matches_mid_settle_does_not_write_back_pre_clear_tallies() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let now = hm_data::clock::system_now_ms();
        let hour = 3_600_000;
        let start = now - 3 * hour;
        s.with_arena(|a| {
            a.begin_run(Some("draft:1"), Some(start), false);
        });
        // 同一轮（时间窗兜底归轮）的第 k 局竞技场
        let arena_game = |k: i64, result: &str| {
            let mut rec = record(start + (k + 1) * 60_000);
            rec["gameType"] = json!("GT_ARENA");
            rec["result"] = json!(result);
            rec
        };
        for (k, result) in ["WON", "WON", "LOST"].into_iter().enumerate() {
            assert!(s.on_match(&arena_game(k as i64, result), false).appended);
        }
        let wl = |s: &Arc<Stores>| {
            s.with_arena(|a| {
                a.list()
                    .first()
                    .and_then(|r| r.tally.as_ref())
                    .map(|t| (t.normal_wins, t.normal_losses))
            })
        };
        assert_eq!(wl(&s), Some((2, 1)), "前提：落库即固化 2-1");

        // 第 4 局落库：settle 取完清除前的投影、算出 3-1、回 arena 锁写入之前，清除全部战绩
        let fired = Arc::new(AtomicUsize::new(0));
        {
            let (inner, fired) = (Arc::clone(&s), Arc::clone(&fired));
            super::tally_settle_probe::set(Some(Box::new(move || {
                if fired.fetch_add(1, Ordering::SeqCst) == 0 {
                    let out = inner.clear_matches();
                    assert!(out.ok, "{out:?}");
                }
            })));
        }
        let landed = s.on_match(&arena_game(3, "WON"), false);
        super::tally_settle_probe::set(None);
        assert!(landed.appended);
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "前提：清除确实夹在 settle 的投影与写入之间"
        );
        assert_eq!(s.with_matches(|m| m.len()), 0, "战绩已清空（含第 4 局）");
        assert_eq!(wl(&s), None, "清除前的 3-1 不得被写回轮次");
        let rows = s.build_arena_run_rows(false, "", None).rows;
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0]["wins"].clone(), rows[0]["losses"].clone()),
            (json!(0), json!(0)),
            "竞技场页该轮 0-0：{:?}",
            rows[0]
        );

        // 代次只作废清除前取的那一批：清除之后新落库的竞技场局照常固化（不是「清过一次就不再写」）
        assert!(s.on_match(&arena_game(4, "WON"), false).appended);
        assert_eq!(wl(&s), Some((1, 0)), "清除后的新一局照常固化");
    }

    /// NEW-r8-data-integ-05：「清除全部战绩」夹在重投批次中间时，批次里余下的清除前战绩不得在清除之后落库。
    /// 修前 `retry_pending_matches` 先把队列整批取走再逐条投递，`clear_matches` 只清得到队列，清除之后批次照样
    /// 落库（「复活」）。交错用探针在同一线程里确定地构造。
    #[test]
    fn clearing_matches_mid_retry_batch_does_not_resurrect_pre_clear_matches() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        let s = open(ud);
        assert!(s.on_match(&record(1), false).appended, "前提：先有一局");
        let wal = block_match_wal(ud);
        assert!(
            s.on_match(&record(2), false).queued,
            "写盘故障：这一局进重试队列"
        );
        std::fs::remove_dir_all(&wal).expect("解除占位");

        let fired = Arc::new(AtomicUsize::new(0));
        {
            let (inner, fired) = (Arc::clone(&s), Arc::clone(&fired));
            super::retry_batch_probe::set(Some(Box::new(move || {
                if fired.fetch_add(1, Ordering::SeqCst) == 0 {
                    let out = inner.clear_matches();
                    assert!(out.ok, "{out:?}");
                }
            })));
        }
        let delivered = s.retry_pending_matches();
        super::retry_batch_probe::set(None);
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "前提：清除确实夹在取批次与投递之间"
        );
        assert_eq!(delivered, 0, "批次随清除丢弃");
        assert_eq!(
            s.with_matches(|m| m.len()),
            0,
            "清除前的待重投战绩不得在清除之后落库"
        );
        assert!(
            s.pending_match_writes_vm().is_none(),
            "{:?}",
            s.pending_match_writes_vm()
        );

        // 代次只作废清除前取的那一批：清除之后照常落库，新的重投批次照常投递
        assert!(s.on_match(&record(3), false).appended);
        let wal = block_match_wal(ud);
        assert!(s.on_match(&record(4), false).queued);
        std::fs::remove_dir_all(&wal).expect("解除占位");
        assert_eq!(s.retry_pending_matches(), 1, "清除之后的重投照常落库");
        let mut ts: Vec<i64> = s.with_matches(|m| m.list().iter().map(|r| r.ts).collect());
        ts.sort_unstable();
        assert_eq!(ts, vec![3, 4]);
    }

    /// 20 轮（19 轮已结束 + 1 轮进行中）× 30 抓的竞技场存储。
    fn stores_with_arena_history(dir: &std::path::Path) -> (Arc<Stores>, i64) {
        let s = open(dir);
        let base = hm_data::clock::system_now_ms() - 30 * 3_600_000;
        s.with_arena(|a| {
            for i in 0..20_i64 {
                a.begin_run(
                    Some(&format!("draft:{i}")),
                    Some(base + i * 3_600_000),
                    false,
                );
                for k in 0..30 {
                    a.add_pick(&format!("CARD_{i}_{k}"), "x", None);
                }
            }
        });
        s.bump_arena_revision();
        (s, base)
    }

    /// IR2-H-01 ①：选秀每抓一张只重算当前那一轮（旧实现每次整份重建：≤500 轮 × 30 抓逐抓重评分，
    /// C1-04 自测 108–303 ms）。计数断言：30 次选牌后重算的轮数 = 30，「整份重建」= 0。
    #[test]
    fn arena_picks_rescore_only_the_current_run() {
        let dir = tempfile::tempdir().expect("临时目录");
        let (s, _) = stores_with_arena_history(dir.path());
        let first = s.arena_runs_view(true);
        assert_eq!(first.rows.len(), 20);
        assert_eq!(s.arena_rows_scored(), 20, "首次构建逐轮算一遍");
        for k in 0..30 {
            s.with_arena(|a| a.add_pick(&format!("NEW_{k}"), "x", None));
            s.bump_arena_revision();
            let view = s.arena_runs_view(true);
            assert_eq!(view.rows.len(), 20);
            // 已结束的 19 轮是同一份行（Arc 复用，不重算、不深拷贝）
            assert!(Arc::ptr_eq(&view.rows[0], &first.rows[0]));
        }
        assert_eq!(s.arena_runs_builds(), 31, "每抓一次视图重建（键变了）");
        assert_eq!(
            s.arena_rows_scored(),
            20 + 30,
            "每抓只重算当前轮：{}",
            s.arena_rows_scored()
        );
        // 当前轮的行确实是新的：30 + 30 抓
        let view = s.arena_runs_view(true);
        assert_eq!(
            view.rows[19]["picks"].as_array().map(Vec::len),
            Some(60),
            "当前轮带上了新抓的牌"
        );
    }

    /// IR2-H-01 ②：非竞技场对局落库不作废竞技场轮次视图（键里的 `matchesRevision` 换成竞技场局版本号），
    /// 也不抬 `arenaRevision`（竞技场页不白重拉）；竞技场局落库照常重建、只重算归属到的那一轮。
    #[test]
    fn non_arena_match_does_not_rebuild_the_arena_view() {
        let dir = tempfile::tempdir().expect("临时目录");
        let (s, base) = stores_with_arena_history(dir.path());
        let _ = s.arena_runs_view(true);
        let (builds, scored, arena_rev) = (
            s.arena_runs_builds(),
            s.arena_rows_scored(),
            s.arena_revision(),
        );
        assert!(
            s.on_match(&record(base + 5 * 3_600_000 + 60_000), false)
                .appended
        );
        let _ = s.arena_runs_view(true);
        assert_eq!(s.arena_runs_builds(), builds, "天梯局落库：轮次视图不重建");
        assert_eq!(
            s.arena_revision(),
            arena_rev,
            "天梯局落库：不抬 arenaRevision"
        );
        assert!(s.matches_revision() > 0, "战绩版本号照抬");
        // 竞技场局：落在第 5 轮的窗口里
        let mut rec = record(base + 5 * 3_600_000 + 120_000);
        rec["gameType"] = json!("GT_ARENA");
        assert!(s.on_match(&rec, false).appended);
        let view = s.arena_runs_view(true);
        assert_eq!(s.arena_runs_builds(), builds + 1, "竞技场局落库：重建一次");
        assert_eq!(view.rows[5]["wins"], json!(1));
        assert!(
            s.arena_rows_scored() - scored <= 2,
            "只重算归属那一轮（外加被回写模式的当前轮）：{}",
            s.arena_rows_scored() - scored
        );
    }

    /// IR2-H-04：三选一评分按（候选、礼包、弹层、当前轮、卡库 / 云表指纹）记忆化——侧车 200 ms 一采、
    /// 同一组候选连续多帧不重算；候选或当前轮一变才重算。
    #[test]
    fn arena_offer_is_memoized_for_identical_inputs() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        s.with_arena(|a| {
            a.begin_run(
                Some("draft:1"),
                Some(hm_data::clock::system_now_ms()),
                false,
            );
            a.set_draft_mode(Some("DRAFTING"));
        });
        let input = ArenaOfferInput {
            choices: Some(vec!["CS2_029".into(), "CS2_024".into(), "CS2_023".into()]),
            scene: Some("DRAFT".into()),
            ..ArenaOfferInput::default()
        };
        for _ in 0..10 {
            let _ = s.build_arena_offer(&input, true);
        }
        assert_eq!(s.arena_offer_builds(), 1, "同输入十帧只打一次分");
        let other = ArenaOfferInput {
            choices: Some(vec!["CS2_032".into(), "CS2_024".into(), "CS2_023".into()]),
            ..input.clone()
        };
        let _ = s.build_arena_offer(&other, true);
        let _ = s.build_arena_offer(&other, true);
        assert_eq!(s.arena_offer_builds(), 2, "候选换了重算一次");
        s.with_arena(|a| a.add_pick("CS2_032", "x", None));
        let _ = s.build_arena_offer(&other, true);
        assert_eq!(
            s.arena_offer_builds(),
            3,
            "当前轮多了一抓（卡组修正变了）重算一次"
        );
    }

    /// IR2-H-06：追加一局后查表面只补算新行的牌表指纹（沿用上一份里同码的那个）；
    /// 旧实现每次战绩版本号变化把活动集全部卡组码重解一遍（2000 条 = 2000 次 base64 解码 + 排序 + 序列化）。
    #[test]
    fn lookups_reuse_deck_fingerprints_after_one_more_match() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let base = 1_700_000_000_000_i64;
        for i in 0..50_i64 {
            let mut rec = record(base + i * 60_000);
            rec["deckCode"] = json!(format!("CODE{i}"));
            assert!(s.on_match(&rec, true).appended);
        }
        let first = s.state_lookups();
        assert_eq!(first.matches.len(), 50);
        assert_eq!(s.lookups_fingerprints_computed(), 50, "首次逐码算一遍");
        let mut rec = record(base + 51 * 60_000);
        rec["deckCode"] = json!("CODE_NEW");
        assert!(s.on_match(&rec, true).appended);
        let again = s.state_lookups();
        assert!(!Arc::ptr_eq(&first, &again), "战绩变了换一份");
        assert_eq!(again.matches.len(), 51);
        assert!(
            s.lookups_fingerprints_computed() - 50 <= 2,
            "追加一局只补算新行：{}",
            s.lookups_fingerprints_computed() - 50
        );
    }

    /// r14 `DeckVM.libDeckId` 的数据源：查表面带卡组库逐套的 id / 码 / 牌表指纹（顺序同 `deck-lib-list`）；
    /// 经 `with_deck_lib_mut` 存 / 删之后下一份查表面跟着变，只读的 `with_deck_lib`（每帧的存档问题）不让它重建。
    #[test]
    fn lookups_carry_the_deck_library_and_follow_its_revision() {
        use hm_data::decklib::DeckPatch;
        // 同一套德鲁伊牌的两种写法（码 / 分享整段）+ 另一套
        const DECK_A: &str = "AAECAa0GAewHAoYIicMCAA==";
        const DECK_A_SHARE: &str =
            "### 我的卡组\n# 职业：德鲁伊\nAAECAa0GAewHAoYIicMCAA==\n# 1x 蓝腮战士";
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let save = |name: &str, code: &str| {
            s.with_deck_lib_mut(|lib| {
                lib.save(&DeckPatch {
                    name: Some(name.to_string()),
                    code: Some(code.to_string()),
                    ..DeckPatch::default()
                })
            })
            .expect("存卡组")
        };
        let empty = s.state_lookups();
        assert!(empty.deck_lib.is_empty(), "空库");
        let share = save("分享", DECK_A_SHARE);
        let plain = save("原码", DECK_A);
        let first = s.state_lookups();
        assert!(!Arc::ptr_eq(&empty, &first), "存了卡组：换一份查表面");
        let ids: Vec<&str> = first.deck_lib.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, [share.id.as_str(), plain.id.as_str()], "顺序同 list()");
        assert_eq!(
            first.deck_lib[1].fingerprint,
            hm_core::deckstring::deck_list_fingerprint(Some(DECK_A))
        );
        assert_eq!(
            first.deck_lib[0].fingerprint, first.deck_lib[1].fingerprint,
            "分享整段与原码同牌表"
        );
        // 只读访问不抬版本号：查表面不重建
        let _ = s.with_deck_lib(|lib| lib.list());
        let _ = s.store_issues();
        assert!(Arc::ptr_eq(&first, &s.state_lookups()), "只读不重建");
        // 认当前那套：文本相同的先认，认不出按指纹
        let fp = hm_core::deckstring::deck_list_fingerprint(Some(DECK_A));
        assert_eq!(
            first.deck_lib_id_of(DECK_A, fp.as_deref()),
            Some(plain.id.as_str())
        );
        // 删掉原码那套：下一份查表面只剩分享整段，按指纹认它
        assert!(s
            .with_deck_lib_mut(|lib| lib.remove(&plain.id))
            .expect("删除"));
        let after = s.state_lookups();
        assert!(!Arc::ptr_eq(&first, &after), "删了卡组：换一份查表面");
        assert_eq!(after.deck_lib.len(), 1);
        assert_eq!(
            after.deck_lib_id_of(DECK_A, fp.as_deref()),
            Some(share.id.as_str())
        );
    }
}
