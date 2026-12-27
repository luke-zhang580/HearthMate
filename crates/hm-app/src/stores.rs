//! 宿主持久化与数据服务的编排入口。
//!
//! `Stores` 独立于设置状态与窗口壳层；引擎由 `EngineHost` 专用线程拥有。
//! 开档只装本地存储与索引，卡库下载、Firestone 本地包刷新、云刷新由 `store_tasks` 在窗口就绪后调度。
//! `ArenaService` / `CardsService` / `CloudService` / `MatchService` 持有领域状态与发布缓存；宿主调度任务与跨领域派生。
//!
//! 卡库分工作库和不可变发布快照：加载者在 `CardsService` 内串行，下载/写盘在卡库内容锁外，
//! 换索引后一次发布 `(revision, Arc<CardsDb>)`。引擎与分析请求读取发布快照。
//! 云刷新先取工作副本，放锁出网，再核对配置代际提交；关掉云统计会使旧在途结果失效。
//!
//! 锁顺序由 [`crate::lock_order::LockRank`] 定义，debug 下取锁前检查。
//! 主要嵌套边是：广播器依次采样数据；archetypes → memo。战绩内部写入闸与发布槽由服务拥有，热帧只借发布槽。
//! 云状态与 meta 由服务一次提交，宿主只借不可变快照。存储问题与 memo 为叶子。品质写盘经 quality_io 串行，
//! 短持 quality 准备/完成作业，IO 在内容锁外。竞技场服务内部锁只向其自身状态与只读快照收口，
//! 不回调宿主锁。设置内容、ShellState、FrameHub 与状态流订阅表各自短持，帧装配依次采快照。
//!
//! 不得持任何存储锁等待引擎命令或请求同步广播：引擎可能经 QualityBridge/ArchetypeBridge
//! 查询本地数据，反向等待会形成跨线程死锁。阻塞网络与文件作业放专用线程或 spawn_blocking。
//! 小锁只做内存交换，不能跨网络；大数据计算在取得快照后放锁进行。
//!
//! 战绩链路由 `on_match` 追加 WAL，失败进入有界重试/持久化队列；侧车补录保留开局时的来源与
//! 清除代次。`drain::deliver_drain` 统一投递实时与追赶产出，退出时先排空已接受的引擎命令。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;

pub type ArenaLegendaryBucketsRef = Arc<hm_core::tracker::ArenaBucketReference>;

use indexmap::IndexMap;
use serde_json::Value;

use hm_contract::ipc::ArenaRunRow;
use hm_contract::types::StoreIssue;
use hm_core::log::arena::ArenaEvent as CoreArenaEvent;
use hm_data::archetypes::db::ArchetypeDb;
use hm_data::arena::service::{ArenaMatchRow, ArenaRunsRequest, ArenaService};
pub use hm_data::arena::service::{ArenaOfferInput, ArenaRunsView, ARENA_DRAFT_FLUSH_COALESCE_MS};
#[cfg(test)]
use hm_data::arena::store::ArenaStore;
use hm_data::arena::view::ArenaViewBuilder;
use hm_data::art::cache::CardArtCache;
use hm_data::cards::db::{CardsDb, CardsDbOptions};
use hm_data::cards::official::OfficialImagesCache;
use hm_data::cards::service::CardsService;
#[cfg(test)]
use hm_data::cards::service::{
    CARDS_CATCHUP_INTERVAL_MS, CARDS_CATCHUP_PATIENCE_MS, CARDS_CATCHUP_SLOW_INTERVAL_MS,
};
use hm_data::clock::{Clock, LocalTz};
use hm_data::cloud::parse::{ArenaCardCloudStat, ArenaClassCloudStat, ConstructedSelection};
#[cfg(test)]
use hm_data::cloud::runtime::{ArenaClassFetch, ARENA_CLASS_FETCH_COOLDOWN_MS};
use hm_data::cloud::runtime::{CloudConfig, CloudService, CloudSnapshot};
pub use hm_data::cloud::runtime::{CloudState, ConstructedInput};
use hm_data::cloud::service::{CloudStatsOptions, CloudStatsService};
use hm_data::cloud::slices::CloudSlice;
use hm_data::decklib::{DeckLibrary, DeckLibraryReader};
use hm_data::matches::pending::PENDING_MATCHES_FILE;
pub use hm_data::matches::service::MatchLanded;
use hm_data::matches::service::{MatchService, MatchSnapshot};
#[cfg(test)]
use hm_data::matches::store::MatchStore;
use hm_data::matches::store::MatchStoreOptions;
use hm_data::meta::{MetaStatsDb, MetaStatsSource};
use hm_data::net::http_client::HttpClient;
use hm_data::net::policy::resolve_proxy_config;
// 数据源镜像、离线快照模式、国服官网卡库兜底
use hm_data::cards::cn_official::CnCardsFallback;
use hm_data::net::health::{HealthTrackingHttpClient, NetHealthTracker};
use hm_data::net::sources::DataSourceBases;
use hm_data::quality::QualityStore;

use crate::lock_order::{LockRank, OrderedMutex, OrderedRwLock};

/// 竞技场某职业的逐卡云统计表（普通 / 地下各一份；clippy::type_complexity）。
type ArenaClassTable = IndexMap<String, ArenaCardCloudStat>;

/// 原型库装配、历史回填、本机历史索引、对阵矩阵、
/// 应用内刷新（`stores/archetype_ops.rs`；不新增锁，也不新增嵌套取锁）。
mod archetype_ops;
pub use archetype_ops::{
    apply_archetypes_draft, refresh_archetypes_draft, revert_archetypes, spawn_archetype_backfill,
};

/// 备份占用上限（用户 2026-10-11 裁定）：GB → 字节换算与自动清理挂点（`stores/backup_quota.rs`；只依赖 hm-data，
/// 启动换入恢复与 `backup-data` / `clear-matches` 共用，放在这里免得 app → ipc 成环）。
pub(crate) mod backup_quota;

mod config_files;
pub(crate) use config_files::user_related_file;
use config_files::{
    invalid_json_config_issue, local_meta_files, lossy_config_issue, new_cards_db,
    unreadable_config_issue, META_STATS_FILE,
};

mod issues;
pub use issues::{RestoreNotice, RestoreNoticeKind};

mod net;
#[cfg(test)]
use net::describe_system_proxy;
use net::tracked;
#[cfg(test)]
pub(crate) use net::HTTP_CONNECT_TIMEOUT;
pub use net::{build_http_client, build_raw_http_client, ProxyApplyError};

mod shards;

mod arena;
pub(crate) use arena::ArenaDraftedCardsInput;
pub use arena::{
    arena_package_members, current_arena_hero_class, current_arena_hero_power_context,
};

mod flush;
#[cfg(test)]
use flush::flush_retry_delay_ms;

mod art;

mod firestone;
use firestone::firestone_pack;
pub use firestone::FirestoneRefreshOutcome;

/* ───────────────────────────── 常量 ───────────────────────────── */

/// 写盘防抖 / 竞技场静默窗的驱动节拍。
pub const STORE_FLUSH_TICK_MS: u64 = 250;
/// 战棋榜刷新的轮询节拍；真正该不该刷由 `bg_leaderboard_refresh_blocked` 判。
pub const LEADERBOARD_TICK_MS: u64 = 60_000;
/* ───────────────────────────── 路径 ───────────────────────────── */

/// 用户数据目录下各存储文件的路径。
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
    /// 国服官网卡库兜底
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

    /// 设置页那几项 → [`CloudSlice`]。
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
            arena_time_slice: s::parse_arena_time_slice(Some(&self.arena_time_slice))
                .or(base.arena_time_slice),
        }
    }
}

/* ───────────────────────────── 云内存态 ───────────────────────────── */

/// `metaStats` 分片（`Stores::meta_shard_at`）的竞技场叠加入参：
/// 竞技场对局里把当前模式 + 职业的竞技场卡牌胜率叠进 `metaStats`（只覆盖 wr / wrN / wrReliable）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArenaMetaInput {
    /// 对局 gameType 推出的竞技场模式
    pub mode: hm_contract::types::ArenaMode,
    /// 我方职业（`MAGE` 等）；职业分表优先，缺表回退全职业表
    pub hero_class: Option<String>,
    /// 归一化后的「职业-英雄技能」分表键（如 `mage-hero_08bp`）；命中时优先于职业分表
    pub power_context: Option<String>,
    /// `cloudStatsEnabled`：关着就不叠（竞技场表来自云端）
    pub cloud_enabled: bool,
}

/// `cloud` 分片（`Stores::cloud_shard_at`）的入参（云统计视图所读的设置）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CloudShardInput {
    /// `cloudStatsEnabled`
    pub enabled: bool,
    /// `constructedRank`（原样透出到 `cloud.constructed.rank`）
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

/* ───────────────────────────── 记忆化 ───────────────────────────── */

/// 按版本号记忆化的重字段。
///
/// 每次重建 `rev` +1：分片广播按 revision 判变（[`crate::state::ShardValue`]），
/// 键没变时复用同一个 `rev` 和 `Arc<Value>`，不深拷贝、不深比较。
///
/// **只做查 / 存**：`memo` 是锁序表里的叶子，持着它不许再取任何锁，
/// 所以构建一律在锁外做完再 [`Memo::store`]。
#[derive(Debug, Default)]
struct Memo {
    key: String,
    value: Arc<Value>,
    rev: u64,
    primed: bool,
}

/// 存档问题的发布快照。
#[derive(Debug, Default)]
struct IssueBoard {
    /// 本次启动「从备份恢复」的换入结论
    restore: Option<RestoreNotice>,
    /// 用户可编辑配置文件的读盘问题（读不了 / 不是合法 JSON / 有损读）：文件名 → 那一条；重读时按文件替换 / 清掉。
    config: IndexMap<String, StoreIssue>,
}

/// 备份前冲刷没成的那一项（[`Stores::flush_for_backup`]）：任何一项失败都放弃备份。
#[derive(Debug, thiserror::Error)]
pub enum BackupFlushError {
    #[error("pending-matches: {0}")]
    PendingMatches(#[source] hm_data::fs::FsError),
    #[error("arena flush failed")]
    Arena,
    #[error("quality flush failed")]
    Quality,
}

#[derive(Debug, Default)]
struct StateMemo {
    meta: Memo,
    meta_sources: Memo,
    cloud: Memo,
    /// [`StoreLookups`] 的类型化缓存（`Memo` 只存 `Value`，这里存的是结构体）
    lookups: Option<(String, Arc<StoreLookups>)>,
    /// 对阵矩阵的记忆化（`archetype_ops`）：键 → 结果
    archetype_matrix: Option<(String, hm_data::archetypes::matrix::ArchetypeMatrix)>,
    /// 对阵矩阵真正重算的次数（回归测试）
    archetype_matrix_builds: u64,
}

/* ─────────────────── 锁外查表面（compose_frame 用） ─────────────────── */

pub use hm_data::state_view::{DeckLibLite, MatchLite, StoreLookups};

/* ───────────────────────────── 版本号 ───────────────────────────── */

#[derive(Debug, Default)]
pub(crate) struct Revisions {
    /// 本机原型库版本：库重新加载时推进，供云过期提示与对阵矩阵失效。
    archetypes_revision: AtomicI64,
    /// 云统计循环的代际：**只在** [`sync_cloud_stats`](crate::store_tasks::sync_cloud_stats) 起新循环时 +1。
    ///
    /// 与数据发布版本分离：每轮统计提交不终止周期任务。
    cloud_loop_epoch: AtomicI64,
}

impl Revisions {
    /// 起一条新的云统计循环，返回它的代际；旧循环在下一次检查时退出。
    pub(crate) fn begin_cloud_loop(&self) -> i64 {
        self.cloud_loop_epoch.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// `epoch` 这条循环是否仍是最新的。
    pub(crate) fn cloud_loop_current(&self, epoch: i64) -> bool {
        self.cloud_loop_epoch.load(Ordering::Relaxed) == epoch
    }

    /// 本机原型库更新后使依赖它的派生缓存失效。
    fn bump_archetypes_revision(&self) {
        self.archetypes_revision.fetch_add(1, Ordering::Relaxed);
    }
}

/* ───────────────────────── 品质档案桥 ───────────────────────── */

/// `hm_core::tracker::QualityStore`（Tracker 要的那一面）→ [`Stores::with_quality`]。
///
/// Tracker 位于引擎内部，品质存储由独立的 Stores 持有；此桥通过 `Arc<Stores>` 提供所需接口。
///
/// **不做 IO**：`hm_data` 的 `QualityStore::set` 只置脏标，真正落盘由
/// [`spawn_flush_loop`](crate::store_tasks::spawn_flush_loop) 的 `flush_dirty` 驱动——否则每学一张牌就写一次盘，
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
    fn get(&self) -> Option<IndexMap<i64, i64>> {
        let raw = self.0.with_quality(|q| q.get())?;
        let out: IndexMap<i64, i64> = raw
            .into_iter()
            .filter_map(|(k, v)| k.parse::<i64>().ok().map(|k| (k, v)))
            .collect();
        (!out.is_empty()).then_some(out)
    }
    fn set(&mut self, dbf_id: i64, premium: i64) {
        self.0.with_quality(|q| q.set(dbf_id, premium));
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
    /// 实时匹配 + 逐张推测；字段映射见 `archetype_ops::match_with_guess`。
    fn match_archetype(
        &self,
        klass: Option<&str>,
        played: &[String],
        lang: &str,
    ) -> Option<hm_core::tracker::ArchetypeHit> {
        archetype_ops::match_with_guess(&self.0, klass, played, lang)
    }

    /// 结算写入战绩的判定（与历史回填同一个纯函数）。
    fn classify_for_record(
        &self,
        klass: Option<&str>,
        played: &[String],
    ) -> Option<hm_contract::types::MatchOppArchetype> {
        archetype_ops::classify_for_record(&self.0, klass, played)
    }
}

/* ───────────────────────────── Stores ───────────────────────────── */

/// 全部 hm-data 存储的持有者。进程内一份，放在 `AppContext` 的**锁外**。
#[derive(Debug)]
pub struct Stores {
    paths: StorePaths,
    cards: CardsService,
    matches: MatchService,
    /// 竞技场状态、IO、静默窗、侧车去重、修订号与评分缓存由具体领域服务持有。
    arena: ArenaService,
    deck_lib: OrderedMutex<DeckLibrary>,
    deck_lib_reader: DeckLibraryReader,
    /// 品质档案的落盘串行闸：写盘在 `quality` 锁外，两次落盘作业不得交错
    quality_io: OrderedMutex<()>,
    quality: OrderedMutex<QualityStore>,
    archetypes: OrderedRwLock<ArchetypeDb>,
    cloud: CloudService,
    art: OrderedMutex<CardArtCache>,
    /// 卡图缓存根目录（不可变：协议处理器算路径不取锁）。
    art_root: PathBuf,
    /// 卡图回源池（单飞 + 有界工作线程）。
    art_fetch: crate::card_art::ArtFetchPool,
    official: OrderedMutex<OfficialImagesCache>,
    http: OrderedRwLock<HttpSlot>,
    /// 上一次比对系统代理签名的时刻（节流，免得每张卡图都读一遍注册表）。
    proxy_checked_at: AtomicI64,
    /// 配置与恢复问题；战绩问题由 MatchService 的发布快照提供。
    issue_board: OrderedMutex<IssueBoard>,
    memo: OrderedMutex<StateMemo>,
    pub(crate) revisions: Revisions,
    /// 后台卡库加载是否已经在跑（避免叠任务）；只经 [`Stores::claim_cards_load`] 领取与复位。
    cards_loading: AtomicBool,
    /// 品质写盘失败后的退避；竞技场退避由 ArenaService 管理。
    flush_backoff: FlushBackoff,
    /* ── 国服网络 ── */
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
    save_replay_snippets: AtomicBool,
    /// 持着广播锁做的竞技场轮次视图重建次数（回归测试断言 O(轮次) 的构建不在广播锁内）。
    #[cfg(test)]
    arena_builds_locked: std::sync::atomic::AtomicU64,
}

/// 后台卡库加载的领取凭证（[`Stores::claim_cards_load`]）：drop 时复位「加载中」标记。加载任务 panic、
/// 任务被取消时凭证随之析构，标记照样复位，后续的加载不会被永远挡在门外。
#[derive(Debug)]
pub(crate) struct CardsLoadClaim(Arc<Stores>);

impl Drop for CardsLoadClaim {
    fn drop(&mut self) {
        self.0.cards_loading.store(false, Ordering::Release);
    }
}

impl Stores {
    /// 打开各存储，坏档走 `.corrupt-*`
    /// 备份并记进 [`Stores::store_issues`]。
    #[must_use]
    pub fn open(paths: StorePaths, settings: &SettingsSnapshot) -> Arc<Self> {
        let clock = Clock::System;
        // 出站请求一律记账（离线快照模式判定）
        let net_health = Arc::new(NetHealthTracker::default());
        let http: Arc<dyn HttpClient> = tracked(build_http_client(settings), &net_health);
        // 数据源镜像与云统计端点（第 9 步）共用覆盖文件 `cloud-endpoints.json`：只读一次，
        // 缺失 / 读不了 / 损坏 / 非法项回落缺省，读不了与不是合法 JSON 的另挂存档问题
        let endpoints = hm_data::data_files::read_json(
            &paths
                .user_data
                .join(hm_data::cloud::endpoints::CLOUD_ENDPOINTS_FILE),
        );
        let data_sources = hm_data::net::sources::load_data_source_bases(endpoints.value.as_ref());
        if !data_sources.overridden.is_empty() || !data_sources.rejected.is_empty() {
            tracing::warn!(
                "[net] 数据源镜像覆盖：生效 {:?}，拒收 {:?}",
                data_sources.overridden,
                data_sources.rejected
            );
        }

        // 1. 卡库（构造即读一次 card-sets 缓存；卡名本体在 load_cards_on_ready 里补）
        let reference_pack = firestone_pack(&paths);
        let working_cards = new_cards_db(&paths, &data_sources.bases, &reference_pack);
        let cards = CardsService::new(
            working_cards,
            (!settings.lang.is_empty()).then(|| CardsDb::locale_of(&settings.lang)),
        );

        // 2. 战绩 + spill
        let matches = MatchService::open(
            &paths.matches,
            &paths.pending_matches,
            MatchStoreOptions {
                pending_file: Some(paths.pending_matches.clone()),
                clock,
                tz: LocalTz::System,
                // 牌表指纹：同一牌表的不同卡组码并桶（deckStats）
                fingerprint: Some(Arc::new(hm_data::matches::CoreDeckFingerprint)),
            },
        );
        let mut issue_board = IssueBoard {
            restore: None,
            config: IndexMap::new(),
        };

        // 3. 卡组库
        let deck_lib = DeckLibrary::open(&paths.decks, clock);
        let deck_lib_reader = deck_lib.reader();

        // 4. 竞技场（稀有度查询接卡库）
        let initial_matches = matches.snapshot();
        let arena = ArenaService::open(
            &paths.arena,
            paths.bundled_data.join("rules").join("deckModel.json"),
            clock,
            cards.snapshot().1,
            initial_matches.revision,
            &initial_matches.arena,
        );

        // 5. 品质档案
        let quality = QualityStore::open(Some(&paths.quality), clock);

        // 6. 卡图缓存
        let art = CardArtCache::new(&paths.user_data).with_bases(data_sources.bases.clone());

        // 7. 本地 meta（内置样本按 metaDemoMode 决定上不上屏）
        let mut meta = MetaStatsDb::new();
        let (meta_files, meta_signature) = local_meta_files(&paths);
        issue_board.note_config_read(
            META_STATS_FILE,
            meta_files.user_lossy,
            meta_files.user_invalid.as_deref(),
            meta_files.user_error.as_ref(),
        );
        let meta_sources: Vec<MetaStatsSource> = meta_files
            .rows
            .into_iter()
            .map(|(label, json)| MetaStatsSource { label, json })
            .collect();
        meta.load_from_sources(
            &meta_sources,
            &meta_signature,
            Some(settings.meta_demo_mode),
        );

        // 8. 对手原型库：标注来源，应用内刷新生成的旧文件不遮住更新的内置库；
        // 用户目录的 archetypes.json 读不了、不是合法 JSON 或有损读（非 UTF-8）都挂一条 store issue
        let (archetypes, archetypes_read) = archetype_ops::load_archetype_db(&paths);
        issue_board.note_config_read(
            "archetypes.json",
            archetypes_read.lossy,
            archetypes_read.invalid.as_deref(),
            archetypes_read.error.as_ref(),
        );

        // 9. 云统计：内置端点 + Firestone 解包 + 用户覆盖文件，逐字段校验
        let (applied, base) =
            hm_data::cloud::endpoints::cloud_endpoints_from_firestone_pack(Some(&reference_pack));
        if !applied.is_empty() {
            tracing::warn!("[cloud] Firestone 解包端点生效 {} 条", applied.len());
        }
        let merged = hm_data::cloud::endpoints::merge_cloud_endpoints(
            &hm_data::cloud::endpoints::default_cloud_endpoints(),
            &applied,
            base.as_deref(),
        );
        issue_board.note_config_read(
            hm_data::cloud::endpoints::CLOUD_ENDPOINTS_FILE,
            endpoints.lossy,
            endpoints.invalid.as_deref(),
            endpoints.error.as_ref(),
        );
        let load = hm_data::cloud::endpoints::load_cloud_endpoints_config(
            endpoints.value.as_ref(),
            &merged,
        );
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
            matches,
            arena,
            deck_lib: OrderedMutex::new(LockRank::DeckLib, deck_lib),
            deck_lib_reader,
            quality_io: OrderedMutex::new(LockRank::QualityIo, ()),
            quality: OrderedMutex::new(LockRank::Quality, quality),
            archetypes: OrderedRwLock::new(LockRank::Archetypes, archetypes),
            cloud: CloudService::new(
                CloudConfig {
                    enabled: settings.cloud_stats_enabled,
                    slice: settings.cloud_slice(),
                    demo_mode: settings.meta_demo_mode,
                },
                cloud,
                meta,
            ),
            art_root: art.dir().to_path_buf(),
            art: OrderedMutex::new(LockRank::Art, art),
            art_fetch: crate::card_art::ArtFetchPool::default(),
            official: OrderedMutex::new(
                LockRank::Official,
                OfficialImagesCache::new().with_api_base(&data_sources.bases.official_cards_api),
            ),
            http: OrderedRwLock::new(LockRank::Http, HttpSlot::new(http, settings)),
            proxy_checked_at: AtomicI64::new(0),
            issue_board: OrderedMutex::new(LockRank::IssueBoard, issue_board),
            memo: OrderedMutex::new(LockRank::Memo, StateMemo::default()),
            revisions: Revisions::default(),
            cards_loading: AtomicBool::new(false),
            flush_backoff: FlushBackoff::default(),
            data_sources: data_sources.bases,
            net_health,
            cn_fallback: CnCardsFallback::new(),
            cn_fallback_enabled: AtomicBool::new(settings.cn_cards_fallback),
            save_replay_snippets: AtomicBool::new(true),
            #[cfg(test)]
            arena_builds_locked: std::sync::atomic::AtomicU64::new(0),
        })
    }

    /* ─────────────────── 借用 ─────────────────── */

    #[must_use]
    pub fn paths(&self) -> &StorePaths {
        &self.paths
    }

    /// 查询在已发布快照上执行，不持卡库服务的内容锁。
    pub fn with_cards<R>(&self, f: impl FnOnce(&CardsDb) -> R) -> R {
        f(&self.cards_snapshot())
    }

    #[cfg(test)]
    pub fn with_cards_mut<R>(&self, f: impl FnOnce(&mut CardsDb) -> R) -> R {
        self.cards.with_db_for_test(None, f)
    }

    pub fn load_cards(&self, http: &dyn HttpClient, locale: &str, force_download: bool) -> bool {
        self.cards.load(http, locale, force_download)
    }

    pub fn set_cards_locale(&self, locale: &str) {
        self.cards.set_locale(locale);
    }

    pub fn take_cards_progress_dirty(&self) -> bool {
        self.cards.take_progress_dirty()
    }

    pub fn load_cards_cache_only(&self, locale: &str) -> bool {
        self.cards.load_cache_only(locale)
    }

    pub fn cards_have_cache(&self, locale: &str) -> bool {
        self.cards.has_cache(locale)
    }

    pub fn refresh_standard_sets(&self, http: &dyn HttpClient, force: bool) -> bool {
        self.cards.refresh_standard_sets(http, force)
    }

    fn apply_arena_discover_pool(&self, card_ids: &[String]) -> bool {
        self.cards.apply_arena_discover_pool(card_ids)
    }

    fn apply_assemble_cloud(&self, files: &IndexMap<String, Arc<Value>>) -> bool {
        self.cards.apply_assemble_cloud(files)
    }

    pub fn refresh_related(&self, http: &dyn HttpClient, save_to: &Path) -> bool {
        self.cards.refresh_related(http, save_to)
    }

    #[must_use]
    pub fn cards_snapshot(&self) -> Arc<CardsDb> {
        self.cards.snapshot().1
    }

    /// 修订号与查询输入在同一槽位原子发布。
    #[must_use]
    pub fn cards_snapshot_with_revision(&self) -> (u64, Arc<CardsDb>) {
        self.cards.snapshot()
    }

    pub fn load_cards_offline(&self, locale: &str) -> Arc<CardsDb> {
        let _ = self.load_cards(&hm_data::net::http_client::OfflineHttpClient, locale, false);
        self.refresh_cards_snapshot()
    }

    /// 内容提交已由服务发布；宿主只把同一修订送给依赖卡库的领域服务。快照的语言恒是工作库当下的语言。
    pub fn refresh_cards_snapshot(&self) -> Arc<CardsDb> {
        let (revision, db) = self.cards.snapshot();
        self.arena.publish_cards(revision, Arc::clone(&db));
        db
    }

    /// 既有存储夹具装配；生产只使用 MatchService 的具体操作和发布快照。
    #[cfg(test)]
    pub fn with_matches<R>(&self, f: impl FnOnce(&mut MatchStore) -> R) -> R {
        self.matches.test_with_store(f)
    }

    pub fn matches(&self) -> &MatchService {
        &self.matches
    }
    pub fn match_snapshot(&self) -> Arc<MatchSnapshot> {
        self.matches.snapshot()
    }

    pub fn arena(&self) -> &ArenaService {
        &self.arena
    }

    #[cfg(test)]
    pub fn with_arena<R>(&self, f: impl FnOnce(&mut ArenaStore) -> R) -> R {
        self.arena.with_store_for_test(f)
    }

    /// 需要完整卡组正文的 IPC 查询；帧查询只读独立的轻量发布面。
    pub fn with_deck_lib<R>(&self, f: impl FnOnce(&DeckLibrary) -> R) -> R {
        f(&self.deck_lib.lock())
    }

    /// 写入由卡组库发布对应的轻量读快照；帧读取无需等待这把写锁及其 WAL / fsync。
    pub fn with_deck_lib_mut<R>(&self, f: impl FnOnce(&mut DeckLibrary) -> R) -> R {
        f(&mut self.deck_lib.lock())
    }

    /// 落库线程在每份片段写入前读最新开关，已排队的旧 drain 也服从关闭操作。
    pub fn set_replay_capture_enabled(&self, enabled: bool) {
        self.save_replay_snippets.store(enabled, Ordering::Release);
    }
    #[must_use]
    pub fn replay_capture_enabled(&self) -> bool {
        self.save_replay_snippets.load(Ordering::Acquire)
    }

    pub fn with_quality<R>(&self, f: impl FnOnce(&mut QualityStore) -> R) -> R {
        f(&mut self.quality.lock())
    }

    #[cfg(test)]
    pub fn with_meta<R>(&self, f: impl FnOnce(&MetaStatsDb) -> R) -> R {
        f(&self.cloud.snapshot().meta)
    }

    pub fn with_archetypes<R>(&self, f: impl FnOnce(&ArchetypeDb) -> R) -> R {
        f(&self.archetypes.read())
    }

    pub(crate) fn cloud(&self) -> &CloudService {
        &self.cloud
    }

    pub fn cloud_snapshot(&self) -> Arc<CloudSnapshot> {
        self.cloud.snapshot()
    }

    #[cfg(test)]
    pub fn with_cloud_state<R>(&self, f: impl FnOnce(&CloudState) -> R) -> R {
        f(&self.cloud.snapshot().state)
    }

    pub fn arena_discover_samples(
        &self,
    ) -> Option<Arc<hm_data::cloud::service::ArenaDiscoverSamples>> {
        self.cloud.snapshot().state.arena_discover_samples.clone()
    }

    pub fn arena_legendary_buckets(
        &self,
    ) -> (
        Option<ArenaLegendaryBucketsRef>,
        Option<ArenaLegendaryBucketsRef>,
    ) {
        let snap = self.cloud.snapshot();
        (
            snap.state.arena_legendary_buckets_normal.clone(),
            snap.state.arena_legendary_buckets_ug.clone(),
        )
    }

    #[cfg(test)]
    pub fn with_cloud_state_mut_for_test<R>(&self, f: impl FnOnce(&mut CloudState) -> R) -> R {
        self.cloud.test_mutate_state(f)
    }

    pub fn apply_cloud_settings(&self, settings: &SettingsSnapshot) -> u64 {
        self.cloud.configure(CloudConfig {
            enabled: settings.cloud_stats_enabled,
            slice: settings.cloud_slice(),
            demo_mode: settings.meta_demo_mode,
        })
    }

    /* ─────────────────── 国服网络 ─────────────────── */

    /* ─────────────────── 版本号 ─────────────────── */

    #[must_use]
    pub fn matches_revision(&self) -> i64 {
        self.matches.snapshot().revision as i64
    }

    #[must_use]
    pub fn arena_revision(&self) -> i64 {
        self.arena.revision()
    }

    #[cfg(test)]
    #[must_use]
    pub fn meta_revision(&self) -> i64 {
        self.cloud.snapshot().meta_revision
    }

    /// 竞技场相关战绩变化，使轮次投影失效；列表版本只由 MatchStore 的内容版本决定。
    fn bump_arena_matches_revision(&self) {
        self.arena.invalidate_matches();
    }

    /// 「竞技场局战绩」版本号（竞技场轮次视图的记忆化键）。
    /// ArenaService 与缓存一起持有这个修订号。
    pub fn bump_arena_revision(&self) -> i64 {
        self.arena.invalidate()
    }

    /* ─────────────────── 存档问题 ─────────────────── */

    /* ─────────────────── 落库链（引擎侧调用） ─────────────────── */

    /// 服务先提交战绩，宿主随后应用竞技场派生；不在服务锁中回调宿主。
    pub fn on_match(&self, record: &Value, catchup: bool) -> MatchLanded {
        let landed = self.matches.on_match(record, catchup);
        if landed.arena_changed {
            self.apply_match_arena_effects();
        }
        landed
    }
    fn apply_match_arena_effects(&self) {
        let current = self.matches.snapshot();
        self.arena
            .apply_match_modes(current.revision, &current.arena);
        self.settle_arena_run_tallies();
        self.bump_arena_matches_revision();
        self.bump_arena_revision();
    }
    pub fn replay_pending_matches(&self) -> usize {
        let out = self.matches.replay_pending_matches();
        if out.arena_changed {
            self.apply_match_arena_effects();
        }
        out.appended
    }
    pub fn retry_pending_matches(&self) -> usize {
        let out = self.matches.retry_pending_matches();
        if out.arena_changed {
            self.apply_match_arena_effects();
        }
        out.appended
    }
    pub fn apply_pending_sidecar_enrichment(
        &self,
        bg_rating: Option<i64>,
        bg_duos_rating: Option<i64>,
        rank_detail: Option<&hm_contract::types::RankDetail>,
        scene: Option<i64>,
        now: i64,
    ) -> bool {
        self.matches.apply_pending_sidecar_enrichment(
            bg_rating,
            bg_duos_rating,
            rank_detail,
            scene,
            now,
        )
    }
    pub fn pending_match_writes_vm(&self) -> Option<hm_contract::types::PendingMatchWritesVM> {
        self.matches.pending_match_writes_vm()
    }

    pub(crate) fn pending_startup_result(&self) -> (bool, Option<hm_contract::types::HostErrorVM>) {
        self.matches.pending_startup_result()
    }
    pub fn note_lost_matches(&self, n: u32, now: i64) {
        self.matches.note_lost_matches(n, now);
    }
    pub fn lost_matches_vm(&self) -> Option<hm_contract::types::LostMatchesVM> {
        self.matches.lost_matches_vm()
    }
    /* ─────────────────── 竞技场入口（引擎侧调用） ─────────────────── */

    /* ─────────────────── meta ─────────────────── */

    /* ─────────────────── 状态分片 ─────────────────── */

    pub fn note_game_build(&self, build: Option<i64>) {
        self.cards.note_game_build(build);
    }

    pub fn claim_cards_catchup(&self, now: i64) -> bool {
        self.cards.claim_catchup(now)
    }

    /// 领取后台卡库加载；已有一轮在跑时回 `None`。
    pub(crate) fn claim_cards_load(self: &Arc<Self>) -> Option<CardsLoadClaim> {
        (!self.cards_loading.swap(true, Ordering::AcqRel)).then(|| CardsLoadClaim(Arc::clone(self)))
    }

    /* ─────────────────── 竞技场轮次视图 ─────────────────── */

    pub fn prewarm_frame_memos(&self, cloud_enabled: bool) {
        let _ = self.arena_runs_view(cloud_enabled);
        let _ = self.state_lookups();
    }

    /* ─────────────────── 清除战绩 ─────────────────── */

    /// 先冲刷跨领域存储；战绩包复制与清空由服务在同一事务内完成。
    #[must_use]
    pub fn clear_matches(&self) -> hm_data::matches::clear::ClearMatchesResult {
        if !self.flush_quality().0 && !self.with_quality(|q| q.write_blocked()) {
            tracing::warn!("[matches] 清除前品质档案落盘失败，备份保留盘上版本");
        }
        if !self.flush_arena() && !self.arena.write_blocked() {
            tracing::warn!("[matches] 清除前竞技场落盘失败，备份保留盘上版本");
        }
        let now = Clock::System.now_ms();
        let result = self.matches.clear(
            now,
            &hm_data::clock::iso_utc(now),
            env!("CARGO_PKG_VERSION"),
        );
        if result.ok {
            self.arena.clear_tallies(self.matches.snapshot().revision);
            // 服务放锁后可能已有新局；清零后用最新发布面重算，不抹掉这些新提交。
            self.apply_match_arena_effects();
        }
        result
    }
    /* ─────────────────── 收尾 ─────────────────── */
}

/// 测试探针：品质档案真正写盘的那一刻回调，测试据此断言「此刻不持 `quality` 锁」。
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

/// 测试探针：[`Stores::settle_arena_run_tallies`] 取完活动集投影、算好要写的分账、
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

/// 测试探针：[`Stores::retry_pending_matches`] 取出批次之后、逐条投递之前回调（此刻
/// 不持任何存储锁），测试在这里插入「清除全部战绩」，构造重投批次与清除的交错时序。
#[cfg(test)]
pub(crate) use hm_data::matches::service::retry_batch_probe;

/// 当前线程是否持着广播锁（回归测试据此断言「O(轮次) 的构建不在广播锁内」）。
#[cfg(test)]
fn under_broadcast_lock() -> bool {
    crate::lock_order::held_ranks().contains(&LockRank::Broadcaster)
}

/// 写盘退避：下次允许尝试的时刻。
#[derive(Debug, Default)]
struct FlushBackoff {
    quality_next_at: AtomicI64,
}

/* ───────────────────────── cloud shard 构造 ───────────────────────── */

/* ───────────────────────── 取数客户端 ───────────────────────── */

/// 取数客户端槽位：客户端 + 建它时的代理设置 + 「跟随系统代理」时的系统代理签名。
struct HttpSlot {
    client: Arc<dyn HttpClient>,
    proxy_mode: String,
    proxy_url: String,
    /// 只有按「跟随系统代理」建的客户端才有；手动 / 直连为 `None`（不必比对）。
    system_sig: Option<String>,
    /// 读系统代理签名（生产：[`system_proxy_signature`]；测试可换）。
    probe: Arc<dyn Fn() -> String + Send + Sync>,
}

/* ═════════════════════════ 后台任务（Tauri 侧） ═════════════════════════ */
// AppHandle 相关后台编排由 `crate::store_tasks` 提供，调用方直接引用；
// 出网客户端装配由本模块的 net 子模块提供。
// 单测经 `super::` 取的私有件（`lock_tests` 的 flush 一拍桩）。
#[cfg(test)]
use crate::store_tasks::{store_flush_tick, FlushHost};

/* ───────────────────── 竞技场职业分表（按需拉） ───────────────────── */

/// 跨领域派生在 CloudService 完成提交后执行，不持云领域锁。
pub fn refresh_cloud_stats_blocking(stores: &Stores) -> bool {
    let archetypes = stores.with_archetypes(Clone::clone);
    let match_archetype = |upstream: Option<&str>, hero_class: &str, card_ids: &[String]| {
        if archetypes.is_stale(upstream) {
            return None;
        }
        let (arch, matched_cards) = archetypes.match_complete_deck(hero_class, card_ids)?;
        let cloud_id = arch.cloud_id.filter(|id| *id > 0)?;
        let cloud_key = hm_data::archetypes::db::archetype_cloud_key(arch)?;
        Some(hm_data::cloud::CompleteDeckArchetype {
            cloud_id,
            cloud_key,
            klass: arch.klass.clone(),
            matched_cards,
        })
    };
    let effects = stores.cloud.refresh_with_archetypes(
        stores.http().as_ref(),
        Clock::System.now_ms(),
        Some(&match_archetype),
    );
    if let Some(samples) = stores.arena_discover_samples() {
        if stores.apply_arena_discover_pool(&samples.card_ids) {
            stores.refresh_cards_snapshot();
            stores.bump_arena_revision();
        }
    }
    let assemble = stores.cloud.snapshot().state.assemble_files.clone();
    if !assemble.is_empty() && stores.apply_assemble_cloud(&assemble) {
        stores.refresh_cards_snapshot();
    }
    if effects.arena_changed {
        stores.bump_arena_revision();
    }
    if effects.recheck_proxy {
        stores.recheck_system_proxy();
    }
    effects.committed
}

/// 榜单生命周期独立于统计开关，HTTP 在服务锁外执行。
pub(crate) fn refresh_leaderboard_blocking(stores: &Stores, now: i64, duo: bool) -> bool {
    stores
        .cloud
        .refresh_leaderboard(stores.http().as_ref(), now, duo)
}

/// 内存侧车三选一的面卡 → 礼包子卡。
#[derive(Debug)]
struct ChoicePackageMembers {
    choices: Vec<String>,
    packages: Vec<Vec<String>>,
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
    stores.with_cards_mut(|db| db.load_from_array(rows));
    stores.refresh_cards_snapshot();
}

/// 锁序回归：死锁判定一律限时，修复回退时超时变红而不是把 CI 挂死。
#[cfg(test)]
#[path = "stores_lock_tests.rs"]
mod lock_tests;

#[cfg(test)]
#[path = "stores_tests.rs"]
mod tests;
