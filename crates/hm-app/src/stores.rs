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

/// WP-4A（PR-01 / 02 / 05）：原型库装配、历史回填、本机历史索引、对阵矩阵、
/// 应用内刷新（`stores/archetype_ops.rs`；不新增锁，也不新增嵌套取锁）。
mod archetype_ops;
pub use archetype_ops::{
    apply_archetypes_draft, refresh_archetypes_draft, revert_archetypes, spawn_archetype_backfill,
};

/// 备份占用上限（用户 2026-10-11 裁定）：GB → 字节换算与自动清理挂点（`stores/backup_quota.rs`；只依赖 hm-data，
/// 启动换入恢复与 `backup-data` / `clear-matches` 共用，放在这里免得 app → ipc 成环）。
pub(crate) mod backup_quota;

/* ───────────────────────────── 常量 ───────────────────────────── */

/// 写盘防抖 / 竞技场静默窗的驱动节拍。
pub const STORE_FLUSH_TICK_MS: u64 = 250;
/// 战棋榜刷新的轮询节拍；真正该不该刷由 `bg_leaderboard_refresh_blocked` 判。
pub const LEADERBOARD_TICK_MS: u64 = 60_000;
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

/// `metaStats` 分片（`Stores::meta_shard_at`）的竞技场叠加入参（TS `buildMetaStats(game)`）：
/// 竞技场对局里把当前模式 + 职业的竞技场卡牌胜率叠进 `metaStats`（只覆盖 wr / wrN / wrReliable）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArenaMetaInput {
    /// 对局 gameType 推出的竞技场模式
    pub mode: hm_contract::types::ArenaMode,
    /// 我方职业（`MAGE` 等）；职业分表优先，缺表回退全职业表
    pub hero_class: Option<String>,
    /// `cloudStatsEnabled`：关着就不叠（竞技场表来自云端）
    pub cloud_enabled: bool,
}

/// `cloud` 分片（`Stores::cloud_shard_at`）的入参（TS `buildCloudState` 读的那几项设置）。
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

/// 按版本号记忆化的重字段（TS `main.ts` 的 `MemoCell` 一族）。
///
/// 每次重建 `rev` +1：分片广播按 revision 判变（[`crate::state::ShardValue`]），
/// 与 TS 的「按引用判变」同义——键没变 → 同一个 `rev`、同一个 `Arc<Value>`，不深拷贝、不深比较。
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

impl Memo {
    /// 键命中时返回缓存（**先比键**：调用方据此决定要不要构建）。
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

/// 存档问题的发布快照。
#[derive(Debug, Default)]
struct IssueBoard {
    /// 本次启动「从备份恢复」的换入结论
    restore: Option<RestoreNotice>,
    /// 用户可编辑配置文件的读盘问题（读不了 / 不是合法 JSON / 有损读）：文件名 → 那一条；重读时按文件替换 / 清掉。
    config: IndexMap<String, StoreIssue>,
}

impl IssueBoard {
    /// 按这一次读盘的结论更新某个配置文件的问题：读不了优先于不是合法 JSON，再优先于有损读，
    /// 一个文件只挂一条；都没有就清掉。
    fn note_config_read(
        &mut self,
        file_name: &str,
        lossy: bool,
        invalid: Option<&str>,
        error: Option<&std::io::Error>,
    ) {
        let issue = match (error, invalid) {
            (Some(error), _) => Some(unreadable_config_issue(file_name, error)),
            (None, Some(parse_error)) => Some(invalid_json_config_issue(file_name, parse_error)),
            (None, None) => lossy.then(|| lossy_config_issue(file_name)),
        };
        match issue {
            Some(issue) => {
                self.config.insert(file_name.to_string(), issue);
            }
            None => {
                self.config.shift_remove(file_name);
            }
        }
    }
}

/// 用户可编辑配置文件在、却读不了（无权限、是目录、I/O 错误）时挂的存档问题：`detail` = 文件名，`error` 是读失败本身。
///
/// 这一次照常改用随包数据或缺省值；不挂的话与「没有这个文件」分不开，用户的覆盖文件静默失效。
fn unreadable_config_issue(file_name: &str, error: &std::io::Error) -> StoreIssue {
    StoreIssue {
        store: hm_contract::types::StoreKind::Config,
        kind: hm_contract::types::StoreIssueKind::ReadError,
        ts: Clock::System.now_ms(),
        backup: None,
        dropped: None,
        total: None,
        detail: Some(file_name.to_string()),
        error: Some(hm_core::err_kind::io_error(error)),
    }
}

/// 用户可编辑配置文件读到了却不是合法 JSON（手改写坏）时挂的存档问题：
/// `detail` = `invalid-json: <文件名>: <解析错误原文>`。
///
/// 这一次照常改用随包数据或缺省值；界面按前缀换成本地化的一句，解析错误原文（英文、带行列）只进悬停。
fn invalid_json_config_issue(file_name: &str, parse_error: &str) -> StoreIssue {
    StoreIssue {
        store: hm_contract::types::StoreKind::Config,
        kind: hm_contract::types::StoreIssueKind::Corrupt,
        ts: Clock::System.now_ms(),
        backup: None,
        dropped: None,
        total: None,
        detail: Some(format!(
            "{}: {file_name}: {parse_error}",
            hm_data::data_files::INVALID_JSON_DETAIL
        )),
        error: None,
    }
}

/// 用户可编辑配置文件不是 UTF-8 时挂的存档问题：`detail` = `invalid-utf8: <文件名>`。
///
/// 旧实现只写一行 warn：记事本另存 ANSI 的 `archetypes.json` 按 U+FFFD 替换后照常生效，
/// 原型名显示成「��」，状态页的存档问题一栏却是空的。
fn lossy_config_issue(file_name: &str) -> StoreIssue {
    StoreIssue {
        store: hm_contract::types::StoreKind::Config,
        kind: hm_contract::types::StoreIssueKind::Corrupt,
        ts: Clock::System.now_ms(),
        backup: None,
        dropped: None,
        total: None,
        detail: Some(format!("{}: {file_name}", hm_data::fs::INVALID_UTF8_DETAIL)),
        error: None,
    }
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

/// 「从备份恢复」换入结论的种类。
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
    pub error: Option<hm_contract::types::HostErrorVM>,
    /// 结论产生的时刻（渲染层据此只提示一次）。
    pub ts: i64,
}

impl RestoreNotice {
    #[must_use]
    pub fn new(
        kind: RestoreNoticeKind,
        files: usize,
        attempts: u32,
        error: Option<hm_contract::types::HostErrorVM>,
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
    fn to_vm(&self) -> hm_contract::types::RestoreNoticeVM {
        use hm_contract::types::RestoreNoticeKind as K;
        hm_contract::types::RestoreNoticeVM {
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
            store: hm_contract::types::StoreKind::Restore,
            kind: hm_contract::types::StoreIssueKind::PersistFailed,
            ts: self.ts,
            backup: None,
            dropped: None,
            total: None,
            detail: Some(self.kind.as_str().to_string()),
            error: self.error.clone(),
        })
    }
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
/// TS 里 `bootTracker` 直接把 `QualityStore` 实例塞给 tracker；Rust 侧 tracker 住在
/// 引擎锁内（S5，此前是 `Ctx` 锁内）、存储住在锁外，所以中间隔一层 `Arc<Stores>`。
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
    /// 实时匹配 + 逐张推测；字段映射见 [`archetype_ops::match_with_guess`]。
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

/// 用户侧衍生关系缓存：`<userData>/cards/related-cards.json`（TS `relatedCardsJsonPaths(..)[0]`，
/// 也是 `refresh-related` 的落盘处，R2）。
pub(crate) fn user_related_file(paths: &StorePaths) -> PathBuf {
    paths.cards_cache.join(hm_data::data_files::RELATED_FILE)
}

/// 生产客户端外面套记账装饰器：离线快照模式下收紧超时、取消重试，结果记回 `health`。
fn tracked(client: Arc<dyn HttpClient>, health: &Arc<NetHealthTracker>) -> Arc<dyn HttpClient> {
    Arc::new(HealthTrackingHttpClient::new(client, Arc::clone(health)))
}

/// 从本次启动读取的数据源配置与参考包建立工作库；发布快照直接从它复制。
fn new_cards_db(
    paths: &StorePaths,
    sources: &DataSourceBases,
    pack: &hm_data::cards::firestone::FirestonePack,
) -> CardsDb {
    let mut cards = CardsDb::new(
        paths.cards_cache.clone(),
        CardsDbOptions {
            bundled_dir: Some(paths.bundled_data.clone()),
            // 卡表 / build 目录走覆盖文件里的镜像
            sources: sources.clone(),
            ..CardsDbOptions::default()
        },
    );
    // 全部合法候选按 mtime 择优：旧用户缓存不会永久遮蔽新版内置快照
    let related = hm_data::data_files::related_candidates(&paths.cards_cache, &paths.bundled_data);
    if let Some(data) = hm_data::cards::db::pick_newest_related(&related, Clock::System.now_ms()) {
        cards.set_related(data);
    }
    cards.load_firestone_pack(Some(pack));
    cards
}

/// 用户目录优先的 Firestone 包（卡库与云端点两处共用）。
fn firestone_pack(paths: &StorePaths) -> hm_data::cards::firestone::FirestonePack {
    hm_data::cards::firestone::pick_best_firestone_pack(
        &hm_data::data_files::firestone_pack_candidates(&paths.cards_cache, &paths.bundled_data),
    )
}

/// 本地 meta 文件名（用户目录与随包数据目录同名）。
const META_STATS_FILE: &str = "meta-stats.json";

/// 本地 meta 的用户文件与随包模板（[`hm_data::data_files::user_then_bundled`]），连同两份的文件签名。
fn local_meta_files(paths: &StorePaths) -> (hm_data::data_files::UserThenBundled, String) {
    let files = hm_data::data_files::user_then_bundled(
        &paths.user_data,
        &paths.bundled_data,
        META_STATS_FILE,
    );
    let signature = hm_data::data_files::sources_signature(
        &paths.user_data,
        &paths.bundled_data,
        META_STATS_FILE,
    );
    (files, signature)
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

/// 后台卡库加载的领取凭证（[`Stores::claim_cards_load`]）：drop 时复位「加载中」标记。加载任务 panic、
/// 任务被取消时凭证随之析构，标记照样复位，后续的加载不会被永远挡在门外。
#[derive(Debug)]
pub(crate) struct CardsLoadClaim(Arc<Stores>);

impl Drop for CardsLoadClaim {
    fn drop(&mut self) {
        self.0.cards_loading.store(false, Ordering::Release);
    }
}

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

    fn store_fetched_art(&self, file: &Path, bytes: &[u8]) -> bool {
        self.with_art(|cache| cache.store_fetched(file, bytes))
    }

    fn official_premium_art(
        &self,
        http: &dyn HttpClient,
        art: &hm_data::art::url::NormalizedCardArt,
        timeout: std::time::Duration,
    ) -> Option<Vec<u8>> {
        use hm_data::art::url::{CardArtKind, CardArtPremium};
        let premium = match (art.kind, art.premium) {
            (CardArtKind::Render, CardArtPremium::Golden) => 1,
            (CardArtKind::Render, CardArtPremium::Diamond) => 2,
            (CardArtKind::Render, CardArtPremium::Signature) => 3,
            _ => return None,
        };
        let db = self.cards_snapshot();
        // 官网按本地卡名检索，再以 dbfId 精确匹配；不让请求自己提供 URL 或检索身份。
        if db.locale != art.locale {
            return None;
        }
        let card = db.get(&art.card_id).filter(|card| card.dbf_id > 0)?;
        let images = self.official_images(http, card.dbf_id, &card.name, art.locale)?;
        let url = hm_data::cards::official::resolve_official_premium_image(Some(&images), premium)?;
        let request =
            hm_data::net::HttpRequest::new(url, hm_data::art::cache::CARD_ART_MAX_BYTES, timeout);
        match http.fetch_bytes_limited(&request) {
            Ok(bytes) => hm_data::art::cache::looks_like_image(&bytes).then_some(bytes),
            Err(err) => {
                tracing::debug!("[card-art] 官网品质图下载失败：{err}");
                None
            }
        }
    }

    /// 国服官网卡库兜底（从 card_art.rs 搬来）：设置开启、中文整卡图、卡库里查得到 dbfId 与
    /// 中文卡名时才试。检索用卡库只读快照里的中文卡名（国服接口只有中文），按 dbfId 精确匹配；失败如实记进
    /// [`Stores::cn_fallback`]（状态页「网络」行），这里只返回有没有拿到图。
    fn cn_fallback_art(
        &self,
        http: &dyn HttpClient,
        art: &hm_data::art::url::NormalizedCardArt,
    ) -> Option<Vec<u8>> {
        // 品质键不走国服兜底：国服接口缺金卡图时回的是普图，同样不能落进品质键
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
        // 出站请求一律记账（离线快照模式判定）
        let net_health = Arc::new(NetHealthTracker::default());
        let http: Arc<dyn HttpClient> = tracked(build_http_client(settings), &net_health);
        // 数据源镜像与云统计端点（第 9 步）共用覆盖文件 `cloud-endpoints.json`：只读一次，
        // 缺失 / 读不了 / 损坏 / 非法项回落缺省（R2），读不了与不是合法 JSON 的另挂存档问题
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

        // 8. 对手原型库（WP-4A：来源标注 + 应用内刷新生成的旧文件不遮住更新的内置库）；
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
    #[cfg(test)]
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

        let destination = self
            .paths
            .cards_cache
            .join(hm_data::data_files::FIRESTONE_PACK_FILE);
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

        self.cards.apply_firestone_pack(&extracted);
        self.refresh_cards_snapshot();
        FirestoneRefreshOutcome::Updated {
            version: extracted.version,
            related_sources: extracted.related.len(),
            groups: extracted.groups.len(),
        }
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

    pub fn arena_discover_ids(&self) -> Option<Vec<String>> {
        self.cloud
            .snapshot()
            .state
            .arena_discover_ids
            .as_deref()
            .cloned()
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

    /// 单测用：换取数客户端（生产路径经 [`Stores::apply_proxy`]）。
    #[cfg(test)]
    pub fn set_http_for_test(&self, http: Arc<dyn HttpClient>) {
        let mut slot = self.http.write();
        slot.client = http;
        slot.system_sig = None;
    }

    /// 单测用：换系统代理签名的探针（生产读注册表 / 环境变量）并按「跟随系统代理」重建。
    #[cfg(test)]
    pub fn set_system_proxy_probe_for_test(&self, probe: Arc<dyn Fn() -> String + Send + Sync>) {
        let mut slot = self.http.write();
        slot.system_sig = Some(probe());
        slot.probe = probe;
    }

    pub fn with_art<R>(&self, f: impl FnOnce(&mut CardArtCache) -> R) -> R {
        f(&mut self.art.lock())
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

    /// 官网卡图缓存。**闭包里不得出网**（外审 A15）：只做 `lookup` / `commit`，检索本身在锁外
    /// `OfficialFetch::run`（见 [`Stores::official_images`]）。
    pub fn with_official<R>(&self, f: impl FnOnce(&mut OfficialImagesCache) -> R) -> R {
        f(&mut self.official.lock())
    }

    /// 品质回源所需的官网地址：短持缓存锁查 / 写，检索出网在锁外。
    pub(crate) fn official_images(
        &self,
        http: &dyn HttpClient,
        dbf_id: i64,
        name: &str,
        lang: &str,
    ) -> Option<hm_data::cards::official::OfficialImages> {
        use hm_data::cards::official::OfficialLookup;
        let now = hm_data::clock::system_now_ms();
        match self.with_official(|cache| cache.lookup(dbf_id, name, lang, now)) {
            OfficialLookup::Ready(images) => images,
            OfficialLookup::Fetch(fetch) => {
                if !self.art_fetch.allow_official_fetch(now) {
                    return None;
                }
                let fetched = fetch.run(http);
                self.with_official(|cache| cache.commit(fetched, hm_data::clock::system_now_ms()))
            }
        }
    }

    /// 当前取数客户端（跟随 `proxyMode` / `proxyUrl` 变化）。
    ///
    /// 「跟随系统代理」时，系统代理设置只在建客户端那一刻读一次（Windows：IE 代理设置——自动检测 /
    /// 设置脚本 / 固定代理 / 绕过表，IR2-D-02 起经 WinHTTP 逐地址解析；其它平台：代理环境变量）。这里出网前
    /// 比对签名（节流 [`PROXY_PROBE_INTERVAL_MS`]），变了就按同一设置重建——开机自启时 HearthMate 先于
    /// Clash / v2rayN 起来、或中途开关系统代理 / 改 PAC 地址 / 勾「自动检测设置」，都不必再重启。
    #[must_use]
    pub fn http(&self) -> Arc<dyn HttpClient> {
        let (client, sig, probe) = {
            let slot = self.http.read();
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
        let mut slot = self.http.write();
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
        // 网络路径变了：离线快照模式重新判定
        self.net_health.reset();
        Arc::clone(&slot.client)
    }

    /// 出网整轮失败后调：下一次 [`Stores::http`] 立即重新比对系统代理（不等节流窗）。
    pub fn recheck_system_proxy(&self) {
        self.proxy_checked_at.store(0, Ordering::Relaxed);
    }

    /// 设置里的代理变了：重建取数客户端。
    pub fn apply_proxy(&self, settings: &SettingsSnapshot) -> Result<(), ProxyApplyError> {
        let (client, applied) = build_http_client_checked(settings);
        let next = tracked(client, &self.net_health);
        {
            let mut slot = self.http.write();
            let probe = Arc::clone(&slot.probe);
            *slot = HttpSlot::new(next, settings);
            slot.probe = Arc::clone(&probe);
            if slot.system_sig.is_some() {
                slot.system_sig = Some(probe());
            }
        }
        // 换了代理就重新判定离线快照模式；国服兜底开关同属网络组设置
        self.net_health.reset();
        self.cn_fallback_enabled
            .store(settings.cn_cards_fallback, Ordering::Relaxed);
        let config = resolve_proxy_config(Some(&settings.proxy_mode), Some(&settings.proxy_url));
        tracing::info!(
            "[net] 代理口径：{}",
            hm_data::net::policy::proxy_config_summary(&config)
        );
        applied
    }

    /* ─────────────────── 国服网络 ─────────────────── */

    /// 数据源基址（镜像覆盖后的）。
    #[must_use]
    pub fn data_sources(&self) -> &DataSourceBases {
        &self.data_sources
    }

    /// 出站请求记账（离线快照模式）。
    #[cfg(test)]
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
    pub fn net_health_vm(&self) -> Option<hm_contract::types::NetHealthVM> {
        let status = self.net_health.status();
        let cn_fallback_error = if self.cn_fallback_enabled() {
            self.cn_fallback.last_error()
        } else {
            None
        };
        if !status.slow && cn_fallback_error.is_none() {
            return None;
        }
        Some(hm_contract::types::NetHealthVM {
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

    /// 四个存储的存档问题（TS `storeIssuesOf`；设置那一份由 `app.rs` 自己加）。
    ///
    /// 战绩那一份读发布快照：每帧调用，不能排在一次数秒的分页后面；快照在取存档问题板之前
    /// 取好——问题板是叶子锁，持着它不碰 MatchService 的发布槽。
    #[must_use]
    pub fn store_issues(&self) -> Vec<StoreIssue> {
        let mut out = self.matches.snapshot().issues.as_ref().clone();
        let (restore, config) = {
            let board = self.issue_board.lock();
            (
                board.restore.as_ref().and_then(RestoreNotice::issue),
                board.config.values().cloned().collect::<Vec<_>>(),
            )
        };
        out.extend(restore);
        out.extend(config);
        out.extend(self.deck_lib_reader.snapshot().issues.iter().cloned());
        out.extend(self.with_quality(|q| q.issues()));
        out.extend(self.arena.issues());
        out
    }

    /// 记下本次启动的「从备份恢复」换入结论（`app::boot` 在打开存储后调一次）。
    pub fn set_restore_notice(&self, notice: RestoreNotice) {
        self.issue_board.lock().restore = Some(notice);
    }

    /// `hs.restoreNotice`。
    #[must_use]
    pub fn restore_notice_vm(&self) -> Option<hm_contract::types::RestoreNoticeVM> {
        self.issue_board
            .lock()
            .restore
            .as_ref()
            .map(RestoreNotice::to_vm)
    }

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
    pub fn note_lost_matches(&self, n: u32, now: i64) {
        self.matches.note_lost_matches(n, now);
    }
    pub fn lost_matches_vm(&self) -> Option<hm_contract::types::LostMatchesVM> {
        self.matches.lost_matches_vm()
    }
    /* ─────────────────── 竞技场入口（引擎侧调用） ─────────────────── */

    /// 宿主只适配日志钟/卡库快照；静默窗与轮次状态由竞技场服务管理。
    pub fn on_arena_event(&self, event: &CoreArenaEvent, catchup: bool) -> bool {
        self.arena.on_event(
            event,
            catchup,
            Clock::System.now_ms(),
            &self.cards_snapshot(),
        )
    }
    pub fn flush_arena_contains(&self) -> bool {
        self.arena.flush_contains(Clock::System.now_ms())
    }
    pub fn cancel_arena_contains(&self) {
        self.arena.cancel_contains();
    }
    pub fn bind_arena_queue_deck(&self, deck_id: &str, code: &str) -> bool {
        let changed = self
            .arena
            .bind_queue_deck(deck_id, code, &self.cards_snapshot());
        if changed {
            self.arena.backfill_modes(&self.arena_match_rows());
        }
        changed
    }
    pub(crate) fn arena_deck_model(&self) -> &hm_core::rules::deck_model::DeckModelTables {
        self.arena.deck_model()
    }
    pub fn retry_pending_arena_decks(&self) -> bool {
        self.arena.cards_ready(self.cards_snapshot())
    }
    pub fn arena_deck_frame_stats(
        &self,
    ) -> Option<hm_data::arena::memory_deck::ArenaDeckFrameStats> {
        self.arena.frame_stats()
    }
    pub fn set_arena_package_members(
        &self,
        lookup: Option<Arc<dyn hm_data::arena::store::PackageMembers>>,
    ) {
        self.arena.set_package_members(lookup);
    }

    pub fn schedule_constructed_refresh(&self, input: ConstructedInput, now_ms: i64) -> bool {
        self.cloud.schedule_constructed(input, now_ms)
    }

    pub fn constructed_refresh_due(&self, now_ms: i64) -> bool {
        self.cloud.take_constructed_due(now_ms)
    }

    #[cfg(test)]
    pub(crate) fn claim_arena_class_fetch(&self, class_ctx: &str) -> Option<ArenaClassFetch> {
        self.cloud
            .claim_arena_class_fetch(class_ctx, Clock::System.now_ms())
    }

    #[cfg(test)]
    fn claim_arena_class_fetch_at(&self, class_ctx: &str, now: i64) -> Option<ArenaClassFetch> {
        self.cloud.claim_arena_class_fetch(class_ctx, now)
    }

    #[cfg(test)]
    fn finish_arena_class_fetch(
        &self,
        fetch: ArenaClassFetch,
        fetched: (Option<ArenaClassTable>, Option<ArenaClassTable>),
        now: i64,
    ) -> bool {
        self.cloud.finish_arena_class_fetch(fetch, fetched, now)
    }

    /* ─────────────────── meta ─────────────────── */

    /// 重载本地 meta（用户目录优先、内置模板兜底）并抬版本号。
    ///
    /// TS `reloadLocalMetaStats`：云统计关闭、`refresh-cards`、`metaDemoMode` 改动三处调用。
    ///
    /// 已合并的云端条目在重载后重新套上（`constructed_loaded` 仍为 true，不会重拉）；
    /// 要退回纯本地先调 `MetaStatsDb::clear_external`。
    pub fn reload_local_meta(&self) {
        let (files, signature) = local_meta_files(&self.paths);
        self.issue_board.lock().note_config_read(
            META_STATS_FILE,
            files.user_lossy,
            files.user_invalid.as_deref(),
            files.user_error.as_ref(),
        );
        let sources: Vec<MetaStatsSource> = files
            .rows
            .into_iter()
            .map(|(label, json)| MetaStatsSource { label, json })
            .collect();
        self.cloud.replace_local_meta(&sources, &signature);
    }

    /// `metaDemoMode` 切换（`SideEffect::SyncMetaDemoMode`）；真变化才抬版本号。
    pub fn set_meta_demo_mode(&self, on: bool) -> bool {
        self.cloud.set_meta_demo_mode(on)
    }

    /* ─────────────────── 状态分片 ─────────────────── */

    /// 锁外取一份 [`StoreLookups`]（按五个版本号记忆化，未变则复用同一个 `Arc`）。
    #[must_use]
    pub fn state_lookups(&self) -> Arc<StoreLookups> {
        self.state_lookups_at(&self.cloud.snapshot(), &self.matches.snapshot())
    }

    pub(crate) fn state_lookups_at(
        &self,
        cloud: &CloudSnapshot,
        match_snapshot: &MatchSnapshot,
    ) -> Arc<StoreLookups> {
        let leaderboard_stamp = cloud.leaderboard_revision;
        let library = self.deck_lib_reader.snapshot();
        let key = format!(
            "{}|{}|{}|{leaderboard_stamp}|{}",
            match_snapshot.revision, cloud.meta_revision, cloud.revision, library.revision,
        );
        let prev = {
            let memo = self.memo.lock();
            if let Some((cached, value)) = memo.lookups.as_ref() {
                if cached == &key {
                    return Arc::clone(value);
                }
            }
            memo.lookups.as_ref().map(|(_, value)| Arc::clone(value))
        };
        let matches = Arc::clone(&match_snapshot.matches);
        let bg_offer_mine = Arc::clone(&match_snapshot.bg_offer_mine);
        let discover_wr = Arc::clone(&cloud.discover_wr);
        let bg_heroes = cloud.state.bg_heroes.clone().unwrap_or_default();
        let leaderboard = Arc::clone(&cloud.state.leaderboard_rows);
        let bg_trinkets = cloud.state.bg_trinkets.clone().unwrap_or_default();
        // id / 码与 revision 来自同一独立发布槽；指纹沿用上一份查表面里同码的结果。
        let known_lib: std::collections::HashMap<&str, &Option<String>> = prev
            .as_deref()
            .map(|p| {
                p.deck_lib
                    .iter()
                    .map(|d| (d.code.as_str(), &d.fingerprint))
                    .collect()
            })
            .unwrap_or_default();
        let deck_lib = library
            .decks
            .iter()
            .map(|row| {
                let (id, code) = (row.id.clone(), row.code.clone());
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
            leaderboard_duo: cloud.state.leaderboard_duo,
            bg_trinkets,
            bg_offer_mine,
            deck_lib,
        });
        let mut memo = self.memo.lock();
        memo.lookups = Some((key, Arc::clone(&out)));
        out
    }

    /// 查表面重建时现算的牌表指纹累计（IR2-H-06 回归）。
    #[cfg(test)]
    pub(crate) fn lookups_fingerprints_computed(&self) -> u64 {
        self.matches.snapshot().fingerprints_computed
    }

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

    #[must_use]
    pub fn cards_db_vm(&self) -> hm_contract::types::CardsDbVM {
        self.cards.view()
    }

    pub(crate) fn cards_frame_view(&self) -> (hm_contract::types::CardsDbVM, Arc<CardsDb>) {
        self.cards.frame_view()
    }

    /// 测试用：在当前云快照上算 [`Stores::meta_shard_at`]。
    #[cfg(test)]
    #[must_use]
    pub fn meta_shard(&self, arena: Option<&ArenaMetaInput>) -> crate::state::ShardValue {
        let cloud = self.cloud.snapshot();
        self.meta_shard_at(&cloud, arena)
    }

    /// `AppState.metaStats`（TS `buildMetaStats(game)`）：本地 / 云端构筑 meta；竞技场对局里 `wr` 一列
    /// 换成当前模式 + 职业的竞技场卡牌胜率，竞技场表外 / 样本不足的牌不再保留构筑 `wr`
    /// （IR-C-14 用户拍板，见 [`hm_data::arena_pick_score::merge_arena_meta_exclusive`]）。
    /// 云快照由帧装配与其它数据面共用一份（[`crate::app::DataPlane::collect`]）。
    ///
    /// 记忆化键 = `metaStatsRevision`，竞技场对局另加（模式、职业、`arenaRevision`、竞技场云表指纹）。
    /// **先比键再构建**：旧实现每帧先 `to_vm_map()` 整表转换、再发现键没变丢掉。
    pub(crate) fn meta_shard_at(
        &self,
        cloud: &CloudSnapshot,
        arena: Option<&ArenaMetaInput>,
    ) -> crate::state::ShardValue {
        let key = self.meta_shard_key(cloud, arena);
        if let Some(hit) = self.memo.lock().meta.hit(&key) {
            return hit;
        }
        let base = {
            let meta = &cloud.meta;
            (!meta.is_empty()).then(|| meta.to_map())
        };
        let merged = match arena {
            Some(a) => hm_data::arena_pick_score::merge_arena_meta_exclusive(
                base.as_ref(),
                self.arena_meta_table(&cloud.state, a),
            ),
            None => base,
        };
        let map = merged.map(|m| {
            m.iter()
                .map(|(id, st)| (id.clone(), st.to_vm()))
                .collect::<IndexMap<_, _>>()
        });
        let value = match map {
            Some(m) => serde_json::to_value(m).expect("按卡 id 的表：字符串键、契约结构值"),
            None => Value::Null,
        };
        self.memo.lock().meta.store(&key, value)
    }

    /// 测试用：在当前云快照上算 [`Stores::meta_sources_shard_at`]。
    #[cfg(test)]
    #[must_use]
    pub fn meta_sources_shard(&self, arena: Option<&ArenaMetaInput>) -> crate::state::ShardValue {
        let cloud = self.cloud.snapshot();
        self.meta_sources_shard_at(&cloud, arena)
    }

    /// `AppState.metaStatsSources`（同 [`Stores::meta_shard_at`]）。竞技场对局里换上竞技场胜率的牌 `wr` 来源记为
    /// `local`：数值已换成竞技场胜率，不能再挂着「Firestone 构筑 · 段位 · 时间」的云端注记；
    /// 表外 / 样本不足的牌 `wr` 已清空，来源一并撤掉——同样不挂构筑注记。
    pub(crate) fn meta_sources_shard_at(
        &self,
        cloud: &CloudSnapshot,
        arena: Option<&ArenaMetaInput>,
    ) -> crate::state::ShardValue {
        use hm_data::arena_pick_score::{arena_stats_as_meta, arena_wr_covered};
        let key = self.meta_shard_key(cloud, arena);
        if let Some(hit) = self.memo.lock().meta_sources.hit(&key) {
            return hit;
        }
        let mut map = {
            let meta = &cloud.meta;
            (!meta.is_empty()).then(|| meta.to_source_map())
        };
        if let Some(a) = arena {
            let table = self.arena_meta_table(&cloud.state, a);
            let table = table.filter(|m| !m.is_empty());
            if let Some(sources) = map.as_mut() {
                for (id, src) in sources.iter_mut() {
                    src.wr = arena_wr_covered(table, id)
                        .then_some(hm_contract::types::MetaStatSource::Local);
                }
            }
            let overlay = arena_stats_as_meta(table);
            if !overlay.is_empty() {
                let sources = map.get_or_insert_with(IndexMap::new);
                for id in overlay.into_keys() {
                    sources.entry(id).or_default().wr =
                        Some(hm_contract::types::MetaStatSource::Local);
                }
            }
        }
        let value = match map {
            Some(m) => serde_json::to_value(m).expect("按卡 id 的表：字符串键、契约结构值"),
            None => Value::Null,
        };
        self.memo.lock().meta_sources.store(&key, value)
    }

    /// meta 两片的记忆化键（TS `memoKey(metaStatsRevision, mode, myClass, arenaRevision)`，
    /// 另加竞技场云表指纹：云刷新换表不一定抬 `arenaRevision`）。
    fn meta_shard_key(&self, cloud: &CloudSnapshot, arena: Option<&ArenaMetaInput>) -> String {
        let meta_rev = cloud.meta_revision;
        let Some(a) = arena else {
            return format!("{meta_rev}");
        };
        format!(
            "{meta_rev}|{:?}|{}|{}|{}|{}",
            a.mode,
            a.hero_class.as_deref().unwrap_or(""),
            a.cloud_enabled,
            self.arena_revision(),
            cloud.revision
        )
    }

    /// 竞技场对局要叠进 meta 的那张竞技场卡牌表（TS `pickArenaStatBundle(..).map`）：职业分表
    /// 优先、缺表回退全职业表；模式已知，普通 / 地下不交叉回退。云统计关或还没拉到时 `None`。
    fn arena_meta_table<'a>(
        &self,
        state: &'a CloudState,
        a: &ArenaMetaInput,
    ) -> Option<&'a ArenaClassTable> {
        if !a.cloud_enabled {
            return None;
        }
        let (global, classes) = match a.mode {
            hm_contract::types::ArenaMode::Normal => {
                (&state.arena_cards, &state.arena_by_class_normal)
            }
            hm_contract::types::ArenaMode::Underground => {
                (&state.arena_ug_cards, &state.arena_by_class_ug)
            }
        };
        hm_data::arena_pick_score::arena_class_context(a.hero_class.as_deref())
            .and_then(|class| classes.get(&class))
            .filter(|m| !m.is_empty())
            .map(Arc::as_ref)
            .or(global.as_deref())
    }

    /// 调度建议快照：按此刻的 meta 给战绩的起手逐张写「建议留 / 换 / 中性」
    /// （`MatchRecord.mulligan.initial[*].advice`）。口径同悬浮层留牌徽章：数据不可信不给建议。
    ///
    /// 落库前取同一份云与 meta 快照；没有调度记录时不取快照。
    pub fn attach_mulligan_advice(&self, record: &mut hm_contract::types::MatchRecord) {
        use hm_core::tracker::mulligan::{
            attach_mulligan_advice, mulligan_advice_for, MulliganAdviceInput,
        };
        if record.mulligan.is_none() {
            return;
        }
        let cloud = self.cloud.snapshot();
        let context_matches = self
            .constructed_input_for_record(record)
            .is_some_and(|input| cloud.constructed_context_matches(&input));
        let Some(mulligan) = record.mulligan.as_mut() else {
            return;
        };
        // 没匹配到原型时云端构筑是跨原型聚合（`cloud.constructed.aggregate`）
        let cloud_aggregate = !matches!(
            cloud.state.constructed_selection,
            Some(ConstructedSelection::Archetype { .. })
        );
        let meta = &cloud.meta;
        let sample = hm_data::meta::meta_stats_sample_flag(meta.is_empty(), meta.is_sample());
        attach_mulligan_advice(mulligan, |card_id| {
            let st = meta.get(card_id)?;
            let from_cloud = meta.sources_of(card_id).and_then(|s| s.mull_keep)
                == Some(hm_contract::types::MetaStatSource::Cloud);
            if from_cloud && !context_matches {
                return None;
            }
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

    // 延迟 drain 的记录可能已经不是当前对局；只能以记录自己的牌表和切片核对已加载统计。
    fn constructed_input_for_record(
        &self,
        record: &hm_contract::types::MatchRecord,
    ) -> Option<ConstructedInput> {
        use hm_core::deckstring::{decode_deckstring, extract_deckstring};
        use hm_core::rules::deck_model::SideboardKind;
        use hm_data::cloud::parse;
        if !hm_contract::game_type::is_archetype_eligible(record.game_type.as_deref()) {
            return None;
        }
        let code = extract_deckstring(record.deck_code.as_deref()?)?;
        let definition = decode_deckstring(&code).ok()?;
        let cards = self.cards_snapshot();
        let mut ids = definition
            .cards
            .iter()
            .filter(|(_, count)| *count > 0)
            .map(|(dbf, _)| cards.get_by_dbf(*dbf).map(|card| card.id.clone()))
            .collect::<Option<Vec<_>>>()?;
        // 与引擎 initial 一致：仅并入类备牌算进主牌身份，E.T.C. 等附件不算。
        for row in &definition.sideboards {
            let owner = cards.get_by_dbf(row.owner);
            if row.count > 0
                && matches!(
                    self.arena_deck_model().sideboard_kind(owner.map(|c| c.id.as_str()), row.owner),
                    Some(SideboardKind::Merge { copies }) if copies > 0
                )
            {
                ids.push(cards.get_by_dbf(row.card)?.id.clone());
            }
        }
        ids.sort();
        ids.dedup();
        let hero_class = record
            .my_class
            .clone()
            .filter(|c| !c.is_empty())
            .or_else(|| {
                cards
                    .get_by_dbf(*definition.heroes.first()?)?
                    .card_class
                    .clone()
            })?;
        let coin = record
            .coin_play
            .map(|c| c == hm_contract::types::CoinPlay::Coin);
        let format = record
            .format_type
            .as_deref()
            .unwrap_or(if definition.format == 1 {
                "FT_WILD"
            } else {
                "FT_STANDARD"
            });
        Some(ConstructedInput {
            preferred_card_ids: ids,
            mulligan: parse::constructed_mulligan_slice_from(
                coin.map(|coin| if coin { "coin" } else { "play" }),
                record.opp_class.as_deref(),
            ),
            format: parse::constructed_cloud_format(
                true,
                record.game_type.as_deref(),
                Some(format),
            ),
            hero_class,
        })
    }

    /// 测试用：在当前云快照上算 [`Stores::cloud_shard_at`]。
    #[cfg(test)]
    #[must_use]
    pub fn cloud_shard(&self, input: &CloudShardInput) -> crate::state::ShardValue {
        self.cloud_shard_at(&self.cloud.snapshot(), input)
    }

    /// `AppState.cloud`（TS `buildCloudState`，按输入键记忆化，M3）。
    ///
    /// **先比键再构建**：旧实现每帧先 `build_cloud_value` 再发现键没变丢掉。
    ///
    /// 发布快照无需借领域锁；本机原型库与分片 memo 按宿主锁序访问。
    pub(crate) fn cloud_shard_at(
        &self,
        cloud: &CloudSnapshot,
        input: &CloudShardInput,
    ) -> crate::state::ShardValue {
        let archetypes = self.archetypes.read();
        let key = format!(
            "{}|{}|{}|{}|{}",
            cloud.revision,
            self.revisions.archetypes_revision.load(Ordering::Relaxed),
            input.enabled,
            input.constructed_rank,
            input.constructed_time
        );
        if let Some(hit) = self.memo.lock().cloud.hit(&key) {
            return hit;
        }
        let built = build_cloud_value(&cloud.state, input, &archetypes);
        drop(archetypes);
        self.memo.lock().cloud.store(&key, built)
    }

    /// 单测用：只给开关（段位 / 时间切片留空）。
    #[cfg(test)]
    pub(crate) fn cloud_shard_enabled(&self, enabled: bool) -> crate::state::ShardValue {
        self.cloud_shard(&CloudShardInput {
            enabled,
            ..CloudShardInput::default()
        })
    }

    /* ─────────────────── 竞技场轮次视图 ─────────────────── */

    /// `get-arena-runs` 的完整载荷（TS `arenaRunsView` + IPC 层的赛季窗口与倒序）。
    ///
    /// 每行：`ArenaRun` 的全部字段 + `heroName` / `picks`（**每抓评分**）/ `wins` / `losses` /
    /// `score` / `statsMode` / `statsContext` / `refCards`（**参考榜**，只给进行中的轮次）。
    /// 与帧装配的 `hs.arenaSeason` / `hs.arenaRunsTotal` 共用同一份记忆化视图（[`Stores::arena_runs_view_at`]）。
    ///
    /// 载荷要交给渲染层，这里是唯一一处复制轮次行：先按引用筛赛季、排倒序，再只克隆可见的那些。
    #[must_use]
    pub fn arena_runs_payload(&self, cloud_enabled: bool) -> Vec<ArenaRunRow> {
        self.arena_runs_view(cloud_enabled).payload()
    }

    /// `hs.arenaRedraft`：进行中轮次处于重抽时的整副排序（测试用；帧装配同口径就地取）。
    #[cfg(test)]
    #[must_use]
    pub fn arena_redraft(&self, cloud_enabled: bool) -> Option<hm_contract::types::ArenaRedraftVM> {
        self.arena
            .is_redrafting()
            .then(|| self.arena_runs_view(cloud_enabled).redraft.clone())
            .flatten()
    }

    /// 本帧内存三选一 + 礼包子卡记进本机「传说 → 组卡」表。
    ///
    /// 偏移失准（`offsetsSuspect`）的帧不学：那时读到的候选可能是垃圾串拼出的合法形状。
    /// 同时记为本轮最近一次见到的传说组候选（[`hm_data::arena::store::ArenaStore::note_recent_packages`]）。
    /// 返回表是否有变化；表只在对局里给对手提示用，调用方**不必**为它广播。
    pub fn learn_arena_packages(&self, mem: &hm_contract::types::MemReaderVM) -> bool {
        self.arena.learn_packages(mem, self.arena_season_start())
    }

    /// 本机「传说 → 组卡」表的查表索引（每帧一次，`Arc` 克隆）。只含本赛季见到的组。
    #[must_use]
    pub fn arena_package_index(&self) -> Arc<hm_data::arena::packages::ArenaPackageIndex> {
        let index = self.arena.package_index();
        let season_start = self.arena_season_start();
        if index.all_seen_since(season_start) {
            index
        } else {
            Arc::new(index.since(season_start))
        }
    }

    /// 竞技场本赛季起点：云端补丁日，拿不到时回退 30 天（与竞技场页同口径）。
    fn arena_season_start(&self) -> i64 {
        use hm_data::arena::season::{arena_season_clock, arena_season_start_ts};
        arena_season_start_ts(
            arena_season_clock(hm_data::clock::system_now_ms()),
            self.cloud_snapshot().state.arena_patch_start_ms,
        )
    }

    fn arena_cloud_token(cloud: &CloudSnapshot, enabled: bool) -> (String, Option<i64>) {
        (
            format!("{enabled}|{}", cloud.arena_revision),
            cloud.state.arena_patch_start_ms,
        )
    }

    /// 命中不投影战绩；未命中只在各依赖锁内采数据，领域评分与缓存归 ArenaService。
    pub(crate) fn arena_runs_view(&self, cloud_enabled: bool) -> Arc<ArenaRunsView> {
        let (revision, cards) = self.cards_snapshot_with_revision();
        self.arena_runs_view_at(
            &self.cloud.snapshot(),
            &self.matches.snapshot(),
            revision,
            &cards,
            cloud_enabled,
        )
    }

    pub(crate) fn arena_runs_view_at(
        &self,
        cloud: &CloudSnapshot,
        matches: &MatchSnapshot,
        cards_revision: u64,
        cards: &CardsDb,
        cloud_enabled: bool,
    ) -> Arc<ArenaRunsView> {
        let (cloud_token, patch_start) = Self::arena_cloud_token(cloud, cloud_enabled);
        let work = match self.arena.begin_runs_view(
            cards_revision,
            matches.arena_revision,
            &cloud_token,
            patch_start,
            Clock::System.now_ms(),
        ) {
            ArenaRunsRequest::Cached(view) => return view,
            ArenaRunsRequest::Build(work) => work,
        };
        #[cfg(test)]
        if under_broadcast_lock() {
            self.arena_builds_locked.fetch_add(1, Ordering::Relaxed);
        }
        let rows = &matches.arena;
        self.arena.finish_runs_view(
            work,
            rows,
            &arena_view_builder(cards, &cloud.state, cloud_enabled),
        )
    }

    fn arena_match_rows(&self) -> Arc<Vec<ArenaMatchRow>> {
        Arc::clone(&self.matches.snapshot().arena)
    }

    fn settle_arena_run_tallies(&self) -> bool {
        let snapshot = self.arena.tally_snapshot();
        let rows = self.arena_match_rows();
        #[cfg(test)]
        tally_settle_probe::note();
        self.arena.settle_tallies(snapshot, &rows)
    }

    pub fn prewarm_frame_memos(&self, cloud_enabled: bool) {
        let _ = self.arena_runs_view(cloud_enabled);
        let _ = self.state_lookups();
    }

    pub fn build_arena_offer(
        &self,
        input: &ArenaOfferInput,
        cloud_enabled: bool,
    ) -> Option<hm_contract::types::ArenaOfferVM> {
        let (revision, cards) = self.cards_snapshot_with_revision();
        self.build_arena_offer_at(
            &self.cloud.snapshot(),
            revision,
            &cards,
            input,
            cloud_enabled,
        )
    }

    pub(crate) fn build_arena_offer_at(
        &self,
        cloud: &CloudSnapshot,
        cards_revision: u64,
        cards: &CardsDb,
        input: &ArenaOfferInput,
        cloud_enabled: bool,
    ) -> Option<hm_contract::types::ArenaOfferVM> {
        let (cloud_token, _) = Self::arena_cloud_token(cloud, cloud_enabled);
        self.arena.build_offer(
            input,
            cards_revision,
            &cloud_token,
            &arena_view_builder(cards, &cloud.state, cloud_enabled),
        )
    }

    #[cfg(test)]
    pub(crate) fn arena_runs_builds(&self) -> u64 {
        self.arena.cache_counts().0
    }
    #[cfg(test)]
    pub(crate) fn arena_rows_scored(&self) -> u64 {
        self.arena.cache_counts().1
    }
    #[cfg(test)]
    pub(crate) fn arena_runs_builds_locked(&self) -> u64 {
        self.arena_builds_locked.load(Ordering::Relaxed)
    }
    #[cfg(test)]
    pub(crate) fn arena_offer_builds(&self) -> u64 {
        self.arena.cache_counts().2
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
        let result =
            self.matches
                .clear(now, &crate::logging::iso_ms(now), env!("CARGO_PKG_VERSION"));
        if result.ok {
            self.arena.clear_tallies(self.matches.snapshot().revision);
            // 服务放锁后可能已有新局；清零后用最新发布面重算，不抹掉这些新提交。
            self.apply_match_arena_effects();
        }
        result
    }
    /* ─────────────────── 收尾 ─────────────────── */

    /// 写盘防抖的一拍：脏了就落盘（TS 里是各 store 自己的 `persistDebounceMs` 定时器）。
    ///
    /// 写失败不再每拍（250 ms）重试——磁盘满 / 只读 / 被占用时那是每秒 4 次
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
        self.arena.flush_dirty(now, &done_at);
        if now >= self.flush_backoff.quality_next_at.load(Ordering::Relaxed) {
            let (dirty, gave_up) = self.with_quality(|q| (q.is_dirty(), q.persist_gave_up()));
            if dirty && !gave_up {
                let (ok, retries) = self.flush_quality();
                self.flush_backoff.note_quality(ok, retries, done_at());
            }
        }
    }

    pub(crate) fn flush_arena(&self) -> bool {
        self.arena.flush()
    }

    /// 备份前的冲刷（TS `backup-data` 开头那一段）：重试队列 spill、竞技场、品质
    /// 全部落盘，**任何一项失败即返回 `Err`**——否则备份包里是旧轮次 / 缺正在重试的战绩，
    /// 界面却报成功。与写盘退避无关：这里总是真写一次。
    ///
    /// 处于拒写态的存储（竞技场读失败 / 损坏没能留底；品质读失败 / 未来版本）视为
    /// 「无需写盘」——拒写是在保护盘上原文件，备份照常把原文件打进包。旧实现把它当写失败，
    /// 存储一变脏「备份」就恒失败，恰是最需要先手动备份的时候。真的写不出仍中止。
    ///
    /// # Errors
    /// spill 失败（带上文件层错误）或竞技场 / 品质有脏数据却写不出。
    pub fn flush_for_backup(&self) -> Result<(), BackupFlushError> {
        self.matches
            .flush()
            .map_err(BackupFlushError::PendingMatches)?;
        // 经落盘闸：与 flush 循环的锁外作业串行，旧作业不会晚于这一次落地
        if !self.flush_arena() && !self.arena.write_blocked() {
            return Err(BackupFlushError::Arena);
        }
        if !self.flush_quality().0 && !self.with_quality(|q| q.write_blocked()) {
            return Err(BackupFlushError::Quality);
        }
        Ok(())
    }

    /// 把备份白名单复制进 `dest`。
    ///
    /// 战绩的快照、WAL、待重投由 MatchService 在同一写入边界复制，归档句柄和前缀长度
    /// 在该边界捕获后锁外复制；
    /// 卡组库快照与 WAL 在 `deck_lib` 锁内复制，避免压缩夹在两个文件之间丢记录。
    ///
    /// `after_file` 在完整战绩文件组复制后、其余每个文件复制后调用，仅供既有备份并发夹具。
    ///
    /// # Errors
    /// 任一复制失败。
    pub(crate) fn backup_copy_into(
        &self,
        dest: &Path,
        after_file: &mut dyn FnMut(&str),
    ) -> Result<Vec<String>, hm_data::fs::FsError> {
        use hm_data::fs::backup::{backup_copy_user_data_files, BACKUP_USER_DATA_FILES};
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
        let match_files = self.matches.copy_backup_group(dest)?;
        for name in &match_files {
            after_file(name);
        }
        copied.extend(match_files);
        {
            let _decks = self.deck_lib.lock();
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

    /// 退出前逐项尝试检查点，不因一项失败跳过其余存储。
    /// 返回本次写入是否均成功；待写战绩成功保存到重投文件不等于已进入战绩主库。
    /// 拒写保护仍保留原文件，同时报告这次有新数据未写入。
    pub fn shutdown(&self) -> bool {
        let arena = self.arena.flush();
        if !arena {
            tracing::warn!(
                write_blocked = self.arena.write_blocked(),
                "[shutdown] 竞技场检查点未完成"
            );
        }
        let quality = self.flush_quality().0;
        if !quality {
            tracing::warn!(
                write_blocked = self.with_quality(|q| q.write_blocked()),
                "[shutdown] 品质档案检查点未完成"
            );
        }
        let pending_matches = match self.matches.flush() {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!("[shutdown] 待写战绩检查点未完成：{error}");
                false
            }
        };
        arena && quality && pending_matches
    }

    /// 品质档案落盘：取落盘闸 → 短持 `quality` 把档案序列化成作业 → **锁外**写盘
    /// （durable，含 fsync）→ 短持 `quality` 记账。返回 `(写成了没有, 连败次数)`。
    ///
    /// 此前整段 `with_quality(|q| q.flush())`：fsync 期间 Tracker 在 `Ctx` 锁内经 [`QualityBridge`]
    /// 学品质 / 读品质都要等这把锁（`Ctx` → `quality` 嵌套，学到品质后 250 ms 内再学一张即中招）。
    fn flush_quality(&self) -> (bool, u32) {
        use hm_data::quality::QualityFlushStep;
        let _io = self.quality_io.lock();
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

fn arena_view_builder<'a>(
    cards: &'a CardsDb,
    cloud: &'a CloudState,
    enabled: bool,
) -> ArenaViewBuilder<'a> {
    ArenaViewBuilder {
        cards,
        normal: arena_stat_bundle(cloud, enabled, false),
        underground: arena_stat_bundle(cloud, enabled, true),
        classes_normal: cloud.arena_class_normal.as_deref().filter(|_| enabled),
        classes_underground: cloud.arena_class_ug.as_deref().filter(|_| enabled),
    }
}

/// 一个模式下的全职业表 + 职业分表（**借用**，IR2-H-01 / H-04：旧实现每帧 / 每次重建都把职业分表
/// 整张深拷贝两份）。云统计关着时两张都缺省。
fn arena_stat_bundle(
    state: &CloudState,
    cloud_enabled: bool,
    underground: bool,
) -> hm_data::arena_pick_score::ArenaStatBundle<'_, ArenaCardCloudStat> {
    let (global, by_class) = if underground {
        (state.arena_ug_cards.as_deref(), &state.arena_by_class_ug)
    } else {
        (state.arena_cards.as_deref(), &state.arena_by_class_normal)
    };
    hm_data::arena_pick_score::ArenaStatBundle {
        global: global.filter(|_| cloud_enabled),
        by_class: cloud_enabled.then_some(by_class),
    }
}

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

/// 写盘退避的基准间隔（TS `quality.ts` 的 250 ms）。
const FLUSH_RETRY_BASE_MS: u64 = 250;

/// 品质第 `failures` 次连败之后等多久（[`FLUSH_RETRY_BASE_MS`] × 2^(n-1)）。连败
/// [`hm_data::quality::QUALITY_PERSIST_MAX_RETRIES`] 次就停止自动重试，所以不另设上限。
fn flush_retry_delay_ms(failures: u32) -> i64 {
    let delay = hm_data::backoff::doubling_ms(FLUSH_RETRY_BASE_MS, failures, u64::MAX);
    i64::try_from(delay).unwrap_or(i64::MAX)
}

impl FlushBackoff {
    fn note_quality(&self, ok: bool, retries: u32, now: i64) {
        let next = if ok {
            0
        } else {
            now.saturating_add(flush_retry_delay_ms(retries))
        };
        self.quality_next_at.store(next, Ordering::Relaxed);
    }
}

/* ───────────────────────── cloud shard 构造 ───────────────────────── */

/// `AppState.cloud` 分片的值：类型化构造（[`build_cloud_vm`]）再序列化；没有可挂的内容时 `null`。
///
/// 序列化失败时给 `null` 会和「没有云统计」分不开，而契约结构体的序列化失败不了，所以直接 `expect`。
fn build_cloud_value(
    state: &CloudState,
    input: &CloudShardInput,
    archetypes: &ArchetypeDb,
) -> Value {
    build_cloud_vm(state, input, archetypes).map_or(Value::Null, |vm| {
        serde_json::to_value(vm).expect("CloudVM 是契约结构体")
    })
}

/// `AppState.cloud` 按契约类型 [`hm_contract::types::CloudVM`] 逐字段构造。
///
/// 旧实现用 `Map` + `json!` 手拼：契约类型零构造、键名与大小写只靠人眼对齐，改字段时静态守卫照不出
/// （C2-05 的 rank / time 空串就出在这段）。现在字段集由类型决定，运行期键集另有对拍测试。
/// 没有任何可挂的内容时返回 `None`（帧里是 `null`）。
fn build_cloud_vm(
    state: &CloudState,
    input: &CloudShardInput,
    archetypes: &ArchetypeDb,
) -> Option<hm_contract::types::CloudVM> {
    use hm_contract::types::{
        CloudArchetypeStat, CloudArenaClassRow, CloudArenaClassesVM, CloudVM,
    };
    let enabled = input.enabled;
    let mut cloud = CloudVM::default();
    let mut attached = false;
    if hm_data::cloud::parse::cloud_state_should_attach(
        enabled,
        state.archetypes.as_deref().map_or(0, IndexMap::len),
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
                        // 梯队胜率与细条的色阶随行下发（TS `wrTone(row.wr)`）
                        wr_tone: hm_core::match_stats::wr_tone(r.wr),
                        wr: r.wr,
                    })
                    .collect()
            };
        let ug = ladder(state.arena_class_ug.as_deref());
        let normal = ladder(state.arena_class_normal.as_deref());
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

/// `AppState.cloud.constructed`。
fn constructed_view(
    state: &CloudState,
    input: &CloudShardInput,
) -> hm_contract::types::CloudConstructedVM {
    use hm_contract::types::{CloudConstructedVM, CloudSource, CoinPlay};
    let mut out = CloudConstructedVM {
        source: CloudSource::Firestone,
        format: state.constructed_format.clone(),
        // TS `cloudConstructedView({ rank: settings.constructedRank, time: settings.constructedTime })`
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

/// 系统代理签名的最短比对间隔。
const PROXY_PROBE_INTERVAL_MS: i64 = 2_000;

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

/// 系统代理签名：Windows 读 `HKCU\…\Internet Settings` 的
/// `ProxyEnable` / `ProxyServer` / `ProxyOverride` / `AutoConfigURL`，外加经 WinHTTP 读的「自动检测设置」
/// （它不在这几个字符串值里；这几项都进「跟随系统」的解析计划，变了就重建客户端、重读计划）；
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

/// 日志用：签名里带设置脚本（PAC）或「自动检测设置」（WPAD）时点明按 WinHTTP 逐地址解析；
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
/// （[`crate::system_proxy::system_mode_proxy`]），其它平台沿用 reqwest 的环境变量口径。
/// 每次建都改写诊断摘要 [`crate::system_proxy::proxy_route_report`]。
#[must_use]
pub fn build_http_client(settings: &SettingsSnapshot) -> Arc<dyn HttpClient> {
    build_http_client_checked(settings).0
}

#[derive(Debug, thiserror::Error)]
pub enum ProxyApplyError {
    #[error("manual proxy URL is invalid; using system proxy")]
    InvalidManualUrl,
    #[error("manual proxy URL was rejected: {0}; using system proxy")]
    Rejected(String),
}

fn build_http_client_checked(
    settings: &SettingsSnapshot,
) -> (Arc<dyn HttpClient>, Result<(), ProxyApplyError>) {
    let mut config = resolve_proxy_config(Some(&settings.proxy_mode), Some(&settings.proxy_url));
    let applied = if settings.proxy_mode == "manual" && config.proxy_rules.is_none() {
        Err(ProxyApplyError::InvalidManualUrl)
    } else {
        Ok(())
    };
    let applied = match &config.proxy_rules {
        Some(rules) => reqwest::Proxy::all(hm_data::net::policy::reqwest_proxy_url(rules))
            .map(|_| ())
            .map_err(|error| ProxyApplyError::Rejected(error.to_string())),
        None => applied,
    };
    if applied.is_err() {
        config = resolve_proxy_config(Some("system"), None);
    }
    let client = build_http_client_from(&config);
    if let Err(error) = &applied {
        tracing::warn!("[net] {error}");
        crate::system_proxy::set_proxy_route_report(format!(
            "manual invalid, fell back to system: {error}"
        ));
    }
    (client, applied)
}

/// 按设置里的代理口径建一个**原始** reqwest 阻塞客户端（不跟随重定向；手动 / 直连两路不改写诊断摘要，
/// 跟随系统一路由 [`crate::system_proxy::system_mode_proxy`] 照常写——同一份设置，写的内容与取数客户端一致）。
///
/// 给要自己读 4xx 响应体的调用方用（Twitch 授权，[`crate::integrations::twitch_auth`]）；
/// 取数一律走 [`build_http_client`]。建不起来把 reqwest 的错误原样交回，由调用方决定怎么降级。
pub fn build_raw_http_client(
    settings: &SettingsSnapshot,
) -> Result<reqwest::blocking::Client, reqwest::Error> {
    let config = resolve_proxy_config(Some(&settings.proxy_mode), Some(&settings.proxy_url));
    reqwest_builder_from(&config, false).build()
}

/// 建连（TCP + 代理隧道 + TLS 握手）的超时上限（真机验收 H-2）。此前只有每次请求的总超时：代理指向不应答的
/// 地址 / 连接被阻断时，每次尝试都要等满总超时（卡表正文 15 s × 3 次），「刷新卡牌数据」半分钟以上没有结论。
/// 取 8 s：与 build 探测的总超时同值，慢链路上正常的握手远不到这个数。
pub(crate) const HTTP_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

/// 按代理口径配好 reqwest 构建器（不跟随重定向、建连超时 [`HTTP_CONNECT_TIMEOUT`]）。`report` 为真时手动 / 直连
/// 两路改写诊断摘要 [`crate::system_proxy::proxy_route_report`]（取数客户端报；旁路客户端不覆盖它）。
fn reqwest_builder_from(
    config: &hm_data::net::policy::ProxyConfig,
    report: bool,
) -> reqwest::blocking::ClientBuilder {
    let set_report = |text: String| {
        if report {
            crate::system_proxy::set_proxy_route_report(text);
        }
    };
    let mut builder = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(HTTP_CONNECT_TIMEOUT);
    if config.mode == Some("direct") {
        builder = builder.no_proxy();
        set_report("direct".to_string());
    } else if let Some(rules) = &config.proxy_rules {
        // socks 需要 reqwest 的 `socks` 特性（工作区 Cargo.toml）；绕过串要换成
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
        // 跟随系统：Windows 上逐地址解析 PAC / WPAD / 固定代理（自定义代理会关掉 reqwest
        // 自带的系统代理匹配器，由解析器管全部来源）；`None` = 沿用 reqwest（其它平台 / 环境变量优先）
        builder = builder.proxy(proxy);
    }
    builder
}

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

/* ═════════════════════════ 后台任务（Tauri 侧） ═════════════════════════ */
// WP-2C W2 / P2-4（切法 B5）：`AppHandle` 编排段已搬到 `src/store_tasks.rs`；W3 / P3-2b 起旧路径垫片已删，
// 调用方一律直引 `crate::store_tasks::…`。`build_http_client` 等出网装配仍在本文件。
// 单测经 `super::` 取的私有件（`lock_tests` 的 flush 一拍桩）。
#[cfg(test)]
use crate::store_tasks::{store_flush_tick, FlushHost};

/* ───────────────────── 竞技场职业分表（按需拉） ───────────────────── */

/// 当前轮次的英雄职业。
#[must_use]
pub fn current_arena_hero_class(stores: &Stores) -> Option<String> {
    let hero = stores.arena.current().and_then(|r| r.hero_card_id)?;
    stores.with_cards(|db| {
        hm_data::arena_pick_score::arena_hero_card_class(Some(&hero), |id: &str| {
            db.get(id).and_then(|c| c.card_class.clone())
        })
    })
}

/// 跨领域派生在 CloudService 完成提交后执行，不持云领域锁。
pub fn refresh_cloud_stats_blocking(stores: &Stores) -> bool {
    let effects = stores
        .cloud
        .refresh(stores.http().as_ref(), Clock::System.now_ms());
    if let Some(ids) = stores.cloud.snapshot().state.arena_discover_ids.as_deref() {
        if stores.apply_arena_discover_pool(ids) {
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

/// 当拍的 `arenaChoices` / `arenaPackages` → 礼包映射。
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
