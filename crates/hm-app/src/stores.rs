//! 宿主持久化与数据服务的编排入口。
//!
//! `Stores` 独立于设置状态与窗口壳层；引擎由 `EngineHost` 专用线程拥有。
//! 开档只装本地存储与索引，卡库下载、竞技场历史修复、云刷新由 `store_tasks` 在窗口就绪后调度。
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
use std::sync::{Arc, MutexGuard, RwLockReadGuard, RwLockWriteGuard};

use indexmap::IndexMap;
use serde_json::Value;

use hm_core::ipc::ArenaRunRow;
use hm_core::log::arena::ArenaEvent as CoreArenaEvent;
use hm_core::types::StoreIssue;
use hm_data::archetypes::db::ArchetypeDb;
use hm_data::arena::repair::ARENA_REPAIR_FLAG;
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
// WP-4F / F1-08：数据源镜像、离线快照模式、国服官网卡库兜底
use hm_data::cards::cn_official::CnCardsFallback;
use hm_data::net::health::{HealthTrackingHttpClient, NetHealthTracker};
use hm_data::net::sources::{DataSourceBases, DataSourcesLoadResult};
use hm_data::quality::QualityStore;

use crate::lock_order::{LockRank, OrderedMutex, OrderedRwLock, Ranked};

/// 竞技场某职业的逐卡云统计表（普通 / 地下各一份；clippy::type_complexity）。
type ArenaClassTable = IndexMap<String, ArenaCardCloudStat>;

/// WP-4A（F1-03 / F1-09，PR-01 / 02 / 05）：原型库装配、历史回填、本机历史索引、对阵矩阵、
/// 应用内刷新（`stores/archetype_ops.rs`；不新增锁，也不新增嵌套取锁）。
mod archetype_ops;
pub use archetype_ops::{
    apply_archetypes_draft, archetype_lang, refresh_archetypes_draft, revert_archetypes,
    spawn_archetype_backfill,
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

/// 存档问题的发布快照（B4-02）。
#[derive(Debug, Default)]
struct IssueBoard {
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
    /// [`StoreLookups`] 的类型化缓存（`Memo` 只存 `Value`，这里存的是结构体）
    lookups: Option<(String, Arc<StoreLookups>)>,
    /// 对阵矩阵的记忆化（IR2-H-05 ④，`archetype_ops`）：键 → 结果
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
    /// 云统计循环的代际（CR-30）：**只在** [`sync_cloud_stats`](crate::store_tasks::sync_cloud_stats) 起新循环时 +1。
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
    /// 品质档案的落盘串行闸（C1-06）：写盘在 `quality` 锁外，两次落盘作业不得交错
    quality_io: OrderedMutex<()>,
    quality: OrderedMutex<QualityStore>,
    archetypes: OrderedRwLock<ArchetypeDb>,
    cloud: CloudService,
    art: OrderedMutex<CardArtCache>,
    /// 卡图缓存根目录（不可变：协议处理器算路径不取锁，AR-03）。
    art_root: PathBuf,
    /// 卡图回源池（单飞 + 有界工作线程，AR-03）。
    art_fetch: crate::card_art::ArtFetchPool,
    official: OrderedMutex<OfficialImagesCache>,
    http: OrderedRwLock<HttpSlot>,
    /// 上一次比对系统代理签名的时刻（B4-07；节流，免得每张卡图都读一遍注册表）。
    proxy_checked_at: AtomicI64,
    /// 配置与恢复问题；战绩问题由 MatchService 的发布快照提供。
    issue_board: OrderedMutex<IssueBoard>,
    memo: OrderedMutex<StateMemo>,
    pub(crate) revisions: Revisions,
    /// 卡库下载 / 云刷新是否已经在跑（避免叠任务）。
    pub(crate) cards_loading: AtomicBool,
    /// 品质写盘失败后的退避；竞技场退避由 ArenaService 管理。
    flush_backoff: FlushBackoff,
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
    save_replay_snippets: AtomicBool,
}

/// 读锁（带秩记账，见模块头锁序表）；毒化时继续用既有数据（与 `AppContext::with` 同口径）。
fn read_or_recover<T>(lock: &OrderedRwLock<T>) -> Ranked<RwLockReadGuard<'_, T>> {
    lock.read()
}

fn write_or_recover<T>(lock: &OrderedRwLock<T>) -> Ranked<RwLockWriteGuard<'_, T>> {
    lock.write()
}

pub(crate) fn lock_or_recover<T>(lock: &OrderedMutex<T>) -> Ranked<MutexGuard<'_, T>> {
    lock.lock()
}

/// 用户可编辑 / 可被截断的文本文件：字节读 + 退避重试 + 有损解码（B4-13）。
///
/// 旧实现 `read_to_string`：记事本改完另存 ANSI（GBK）即整份读不出，用户覆盖静默失效、
/// 回落内置——TS 是有损解码。非 UTF-8 记一条 warn（进诊断包）。
pub(crate) fn read_text_lossy(path: &Path) -> Option<String> {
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
            // WP-4F / F1-08：卡表 / build 目录走覆盖文件里的镜像
            sources: sources.clone(),
            ..CardsDbOptions::default()
        },
    );
    // 全部合法候选按 mtime 择优（CR-57，TS `loadRelated`）：旧用户缓存不会永久遮蔽新版内置快照
    if let Some(data) =
        hm_data::cards::db::pick_newest_related(&related_candidates(paths), Clock::System.now_ms())
    {
        cards.set_related(data);
    }
    cards.load_firestone_pack(Some(pack));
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
                self.with_art(|cache| cache.note_fetch_error(err.to_string()));
                None
            }
        }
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
                // 牌表指纹（CR-24）：同一牌表的不同卡组码并桶（deckStats）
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

    pub fn card_sets_degraded(&self) -> bool {
        self.cards.arena_sets_degraded()
    }

    pub fn refresh_standard_sets(&self, http: &dyn HttpClient, force: bool) -> bool {
        self.cards.refresh_standard_sets(http, force)
    }

    fn apply_arena_discover_pool(&self, card_ids: &[String]) -> bool {
        self.cards.apply_arena_discover_pool(card_ids)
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
        self.refresh_cards_snapshot(locale)
    }

    /// 内容提交已由服务发布；宿主只把同一修订送给依赖卡库的领域服务。
    pub fn refresh_cards_snapshot(&self, locale: &str) -> Arc<CardsDb> {
        let (revision, db) = self.cards.snapshot();
        if db.locale != locale {
            tracing::debug!(
                "[cards] 只读快照跟随工作库语言 {}（调用方期望 {locale}）",
                db.locale
            );
        }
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

        self.cards.apply_firestone_pack(&extracted);
        let locale = self.cards_snapshot().locale.clone();
        self.refresh_cards_snapshot(&locale);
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
        f(&lock_or_recover(&self.deck_lib))
    }

    /// 写入由卡组库发布对应的轻量读快照；帧读取无需等待这把写锁及其 WAL / fsync。
    pub fn with_deck_lib_mut<R>(&self, f: impl FnOnce(&mut DeckLibrary) -> R) -> R {
        f(&mut lock_or_recover(&self.deck_lib))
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
        f(&mut lock_or_recover(&self.quality))
    }

    #[cfg(test)]
    pub fn with_meta<R>(&self, f: impl FnOnce(&MetaStatsDb) -> R) -> R {
        f(&self.cloud.snapshot().meta)
    }

    pub fn with_archetypes<R>(&self, f: impl FnOnce(&ArchetypeDb) -> R) -> R {
        f(&read_or_recover(&self.archetypes))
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
    /// `OfficialFetch::run`（见 [`Stores::official_images`]）。
    pub fn with_official<R>(&self, f: impl FnOnce(&mut OfficialImagesCache) -> R) -> R {
        f(&mut lock_or_recover(&self.official))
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
    pub fn apply_proxy(&self, settings: &SettingsSnapshot) -> Result<(), ProxyApplyError> {
        let (client, applied) = build_http_client_checked(settings);
        let next = tracked(client, &self.net_health);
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
        applied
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
        self.matches.snapshot().revision as i64
    }

    #[must_use]
    pub fn arena_revision(&self) -> i64 {
        self.arena.revision()
    }

    #[must_use]
    pub fn meta_revision(&self) -> i64 {
        self.cloud.snapshot().meta_revision
    }

    /// 竞技场相关战绩变化，使轮次投影失效；列表版本只由 MatchStore 的内容版本决定。
    fn bump_arena_matches_revision(&self) {
        self.arena.invalidate_matches();
    }

    /// 「竞技场局战绩」版本号（竞技场轮次视图的记忆化键，IR2-H-01）。
    /// ArenaService 与缓存一起持有这个修订号。
    pub fn bump_arena_revision(&self) -> i64 {
        self.arena.invalidate()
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
                self.matches.snapshot().issues.as_ref().clone(),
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
        rank_detail: Option<&hm_core::types::RankDetail>,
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
    pub fn pending_match_writes_vm(&self) -> Option<hm_core::types::PendingMatchWritesVM> {
        self.matches.pending_match_writes_vm()
    }
    pub fn note_lost_matches(&self, n: u32, now: i64) {
        self.matches.note_lost_matches(n, now);
    }
    pub fn lost_matches_vm(&self) -> Option<hm_core::types::LostMatchesVM> {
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
    pub fn flush_arena_queue_codes(&self) -> bool {
        self.arena.flush_queue_codes(&self.cards_snapshot())
    }
    pub fn retry_pending_arena_decks(&self) -> bool {
        self.arena.cards_ready(self.cards_snapshot())
    }
    pub fn apply_memory_arena_deck(&self, ids: &[String], run_id: Option<&str>) -> bool {
        self.arena.apply_memory_ids(ids, run_id)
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
    /// CR-34：已合并的云端条目在重载后重新套上（`constructed_loaded` 仍为 true，不会重拉）；
    /// 要退回纯本地先调 `MetaStatsDb::clear_external`。
    pub fn reload_local_meta(&self) {
        let (rows, lossy) = user_then_bundled(&self.paths, "meta-stats.json");
        lock_or_recover(&self.issue_board).note_config_read("meta-stats.json", lossy);
        let sources: Vec<MetaStatsSource> = rows
            .into_iter()
            .map(|(label, json)| MetaStatsSource { label, json })
            .collect();
        let signature = sources_signature(&self.paths, "meta-stats.json");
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
            let memo = lock_or_recover(&self.memo);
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
        let mut memo = lock_or_recover(&self.memo);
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

    #[must_use]
    pub fn cards_behind_game(&self) -> Option<i64> {
        self.cards.behind_game()
    }

    pub fn claim_cards_catchup(&self, now: i64) -> bool {
        self.cards.claim_catchup(now)
    }

    #[must_use]
    pub fn cards_db_vm(&self) -> hm_core::types::CardsDbVM {
        self.cards.view()
    }

    pub(crate) fn cards_frame_view(&self) -> (hm_core::types::CardsDbVM, Arc<CardsDb>) {
        self.cards.frame_view()
    }

    /// `AppState.metaStats`（TS `buildMetaStats(game)`）：本地 / 云端构筑 meta；竞技场对局里 `wr` 一列
    /// 换成当前模式 + 职业的竞技场卡牌胜率（C2-04），竞技场表外 / 样本不足的牌不再保留构筑 `wr`
    /// （IR-C-14 用户拍板，见 [`hm_data::arena_pick_score::merge_arena_meta_exclusive`]）。
    ///
    /// 记忆化键 = `metaStatsRevision`，竞技场对局另加（模式、职业、`arenaRevision`、竞技场云表指纹）。
    /// **先比键再构建**（AR-06）：旧实现每帧先 `to_vm_map()` 整表转换、再发现键没变丢掉。
    #[must_use]
    pub fn meta_shard(&self, arena: Option<&ArenaMetaInput>) -> crate::state::ShardValue {
        let cloud = self.cloud.snapshot();
        self.meta_shard_at(&cloud, arena)
    }

    pub(crate) fn meta_shard_at(
        &self,
        cloud: &CloudSnapshot,
        arena: Option<&ArenaMetaInput>,
    ) -> crate::state::ShardValue {
        let key = self.meta_shard_key(cloud, arena);
        if let Some(hit) = lock_or_recover(&self.memo).meta.hit(&key) {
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
        let cloud = self.cloud.snapshot();
        self.meta_sources_shard_at(&cloud, arena)
    }

    pub(crate) fn meta_sources_shard_at(
        &self,
        cloud: &CloudSnapshot,
        arena: Option<&ArenaMetaInput>,
    ) -> crate::state::ShardValue {
        use hm_data::arena_pick_score::{arena_stats_as_meta, arena_wr_covered};
        let key = self.meta_shard_key(cloud, arena);
        if let Some(hit) = lock_or_recover(&self.memo).meta_sources.hit(&key) {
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

    /// 竞技场对局要叠进 meta 的那张竞技场卡牌表（TS `pickArenaStatBundle(..).map`，C2-04）：职业分表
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
            hm_core::types::ArenaMode::Normal => (&state.arena_cards, &state.arena_by_class_normal),
            hm_core::types::ArenaMode::Underground => {
                (&state.arena_ug_cards, &state.arena_by_class_ug)
            }
        };
        hm_data::arena_pick_score::arena_class_context(a.hero_class.as_deref())
            .and_then(|class| classes.get(&class))
            .filter(|m| !m.is_empty())
            .map(Arc::as_ref)
            .or(global.as_deref())
    }

    /// `AppState.metaStatsSample`。
    #[must_use]
    pub fn meta_sample(&self) -> bool {
        let cloud = self.cloud.snapshot();
        let meta = &cloud.meta;
        hm_data::meta::meta_stats_sample_flag(meta.is_empty(), meta.is_sample())
    }

    /// 调度建议快照（WP-4B，F1-02）：按此刻的 meta 给战绩的起手逐张写「建议留 / 换 / 中性」
    /// （`MatchRecord.mulligan.initial[*].advice`）。口径同悬浮层留牌徽章：数据不可信不给建议。
    ///
    /// 落库前取同一份云与 meta 快照；没有调度记录时不取快照。
    pub fn attach_mulligan_advice(&self, record: &mut hm_core::types::MatchRecord) {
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
        let mulligan = record.mulligan.as_mut().expect("已检查调度记录");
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
                == Some(hm_core::types::MetaStatSource::Cloud);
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
        record: &hm_core::types::MatchRecord,
    ) -> Option<ConstructedInput> {
        use hm_core::deckstring::{decode_deckstring, extract_deckstring};
        use hm_core::rules::deck_model::SideboardKind;
        use hm_data::cloud::parse;
        if !hm_core::game_type::is_archetype_eligible(record.game_type.as_deref()) {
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
            .map(|c| c == hm_core::types::CoinPlay::Coin);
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

    /// `AppState.cloud`（TS `buildCloudState`，按输入键记忆化，M3）。
    ///
    /// **先比键再构建**（AR-06）：旧实现每帧先 `build_cloud_value` 再发现键没变丢掉。
    ///
    /// 发布快照无需借领域锁；本机原型库与分片 memo 按宿主锁序访问。
    #[must_use]
    pub fn cloud_shard(&self, input: &CloudShardInput) -> crate::state::ShardValue {
        self.cloud_shard_at(&self.cloud.snapshot(), input)
    }

    pub(crate) fn cloud_shard_at(
        &self,
        cloud: &CloudSnapshot,
        input: &CloudShardInput,
    ) -> crate::state::ShardValue {
        let archetypes = read_or_recover(&self.archetypes);
        let key = format!(
            "{}|{}|{}|{}|{}",
            cloud.revision,
            self.revisions.archetypes_revision.load(Ordering::Relaxed),
            input.enabled,
            input.constructed_rank,
            input.constructed_time
        );
        if let Some(hit) = lock_or_recover(&self.memo).cloud.hit(&key) {
            return hit;
        }
        let built = build_cloud_value(&cloud.state, input, &archetypes);
        drop(archetypes);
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

    /* ─────────────────── 竞技场轮次视图 ─────────────────── */

    /// `get-arena-runs` 的完整载荷（TS `arenaRunsView` + IPC 层的赛季窗口与倒序）。
    ///
    /// 每行：`ArenaRun` 的全部字段 + `heroName` / `picks`（**每抓评分**）/ `wins` / `losses` /
    /// `score` / `statsMode` / `statsContext` / `refCards`（**参考榜**，只给进行中的轮次）。
    /// 与 `hs.arenaSeason` 共用同一次计算（[`Stores::arena_season`]）。
    ///
    /// 载荷要交给渲染层，这里是唯一一处复制轮次行：先按引用筛赛季、排倒序，再只克隆可见的那些。
    #[must_use]
    pub fn arena_runs_payload(&self, cloud_enabled: bool) -> Vec<ArenaRunRow> {
        self.arena_runs_view(cloud_enabled).payload()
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
        self.arena
            .is_redrafting()
            .then(|| self.arena_runs_view(cloud_enabled).redraft.clone())
            .flatten()
    }

    /// 本帧内存三选一 + 礼包子卡记进本机「传说 → 组卡」表（WP-4D，F1-06 c）。
    ///
    /// 偏移失准（`offsetsSuspect`）的帧不学：那时读到的候选可能是垃圾串拼出的合法形状。
    /// 同时记为本轮最近一次见到的传说组候选（[`hm_data::arena::store::ArenaStore::note_recent_packages`]）。
    /// 返回表是否有变化；表只在对局里给对手提示用，调用方**不必**为它广播。
    pub fn learn_arena_packages(&self, mem: &hm_core::types::MemReaderVM) -> bool {
        self.arena.learn_packages(mem)
    }

    /// 本机「传说 → 组卡」表的查表索引（WP-4D；每帧一次，`Arc` 克隆）。
    #[must_use]
    pub fn arena_package_index(&self) -> Arc<hm_data::arena::packages::ArenaPackageIndex> {
        self.arena.package_index()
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
        let rows = &matches.arena;
        self.arena.finish_runs_view(
            work,
            rows,
            &arena_view_builder(cards, &cloud.state, cloud_enabled),
            under_broadcast_lock(),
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
    ) -> Option<hm_core::types::ArenaOfferVM> {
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
    ) -> Option<hm_core::types::ArenaOfferVM> {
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
        self.arena.cache_counts().2
    }
    #[cfg(test)]
    pub(crate) fn arena_offer_builds(&self) -> u64 {
        self.arena.cache_counts().3
    }

    /* ─────────────────── 清除战绩 ─────────────────── */

    /// 先冲刷跨领域存储；战绩包复制与清空由服务在同一事务内完成。
    #[must_use]
    pub fn clear_matches(&self) -> hm_data::matches::clear::ClearMatchesResult {
        let _ = self.flush_quality();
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
        self.matches
            .flush()
            .map_err(|error| format!("pending-matches: {error}"))?;
        // 经落盘闸（IR2-H-03）：与 flush 循环的锁外作业串行，旧作业不会晚于这一次落地
        if !self.flush_arena() && !self.arena.write_blocked() {
            return Err("arena flush failed".to_string());
        }
        if !self.flush_quality().0 && !self.with_quality(|q| q.write_blocked()) {
            return Err("quality flush failed".to_string());
        }
        Ok(())
    }

    /// 把备份白名单复制进 `dest`（B4-03）。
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

/// 写盘退避（B4-11）：下次允许尝试的时刻。
#[derive(Debug, Default)]
struct FlushBackoff {
    quality_next_at: AtomicI64,
}

/// 写盘退避的基准间隔（TS `quality.ts` 的 250 ms）。
const FLUSH_RETRY_BASE_MS: i64 = 250;

/// 第 `failures` 次连败之后等多久（250 ms × 2^(n-1)，封顶 `max`）。
fn flush_retry_delay_ms(failures: u32, max: i64) -> i64 {
    let shift = failures.saturating_sub(1).min(20);
    (FLUSH_RETRY_BASE_MS << shift).min(max)
}

impl FlushBackoff {
    fn note_quality(&self, ok: bool, retries: u32, now: i64) {
        let next = if ok {
            0
        } else {
            now + flush_retry_delay_ms(retries.max(1), i64::MAX)
        };
        self.quality_next_at.store(next, Ordering::Relaxed);
    }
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
                        // WASM 批 1：梯队胜率与细条的色阶随行下发（TS `wrTone(row.wr)`）
                        wr_tone: Some(hm_core::match_stats::wr_tone(r.wr)),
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
    #[cfg(feature = "reqwest-net")]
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
#[cfg(feature = "reqwest-net")]
pub fn build_raw_http_client(
    settings: &SettingsSnapshot,
) -> Result<reqwest::blocking::Client, reqwest::Error> {
    let config = resolve_proxy_config(Some(&settings.proxy_mode), Some(&settings.proxy_url));
    reqwest_builder_from(&config, false).build()
}

/// 建连（TCP + 代理隧道 + TLS 握手）的超时上限（真机验收 H-2）。此前只有每次请求的总超时：代理指向不应答的
/// 地址 / 连接被阻断时，每次尝试都要等满总超时（卡表正文 15 s × 3 次），「刷新卡牌数据」半分钟以上没有结论。
/// 取 8 s：与 build 探测的总超时同值，慢链路上正常的握手远不到这个数。
#[cfg(feature = "reqwest-net")]
pub(crate) const HTTP_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

/// 按代理口径配好 reqwest 构建器（不跟随重定向、建连超时 [`HTTP_CONNECT_TIMEOUT`]）。`report` 为真时手动 / 直连
/// 两路改写诊断摘要 [`crate::system_proxy::proxy_route_report`]（取数客户端报；旁路客户端不覆盖它）。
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
    let mut builder = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(HTTP_CONNECT_TIMEOUT);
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
// WP-2C W2 / P2-4（切法 B5）：`AppHandle` 编排段已搬到 `src/store_tasks.rs`；W3 / P3-2b 起旧路径垫片已删，
// 调用方一律直引 `crate::store_tasks::…`。`build_http_client` 等出网装配仍在本文件。
// 单测经 `super::` 取的私有件（`tests` 的 Arena.log 修复用例、`lock_tests` 的 flush 一拍桩）。
#[cfg(test)]
use crate::store_tasks::{repair_arena_once, store_flush_tick, FlushHost};

/* ───────────────────── 竞技场职业分表（按需拉） ───────────────────── */

/// 当前轮次的英雄职业（TS `currentArenaHeroClass`）。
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
pub fn refresh_cloud_stats_blocking(stores: &Stores, settings: &SettingsSnapshot) -> bool {
    let effects = stores
        .cloud
        .refresh(stores.http().as_ref(), Clock::System.now_ms());
    if let Some(ids) = stores.cloud.snapshot().state.arena_discover_ids.as_deref() {
        if stores.apply_arena_discover_pool(ids) {
            stores.refresh_cards_snapshot(CardsDb::locale_of(&settings.lang));
            stores.bump_arena_revision();
        }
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
    stores.with_cards_mut(|db| db.load_from_array(rows));
    let locale = stores.cards_snapshot().locale.clone();
    stores.refresh_cards_snapshot(&locale);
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

    #[test]
    fn invalid_manual_proxy_reports_failure_and_keeps_system_fallback() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        let mut settings = SettingsSnapshot {
            proxy_mode: "manual".to_string(),
            proxy_url: "http://".to_string(),
            ..SettingsSnapshot::default()
        };
        assert!(matches!(
            stores.apply_proxy(&settings),
            Err(super::ProxyApplyError::InvalidManualUrl)
        ));
        assert!(super::read_or_recover(&stores.http).system_sig.is_some());
        settings.proxy_url = "http://127.0.0.1:8080".to_string();
        assert!(stores.apply_proxy(&settings).is_ok());
        assert!(super::read_or_recover(&stores.http).system_sig.is_none());
    }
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
        let db = super::new_cards_db(
            &StorePaths::new(&user, &bundled),
            &Default::default(),
            &Default::default(),
        );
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
        let db = super::new_cards_db(&paths, &Default::default(), &Default::default());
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
        s.cards.with_db_for_test(Some((1024, Some(4096))), |_| ());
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
        // 阻塞池排队时携带的旧设置快照不能覆盖真正开工时的配置代际。
        let latest = SettingsSnapshot {
            cloud_stats_enabled: true,
            constructed_rank: "legend".into(),
            ..SettingsSnapshot::default()
        };
        stores.apply_cloud_settings(&latest);
        let keys = stores
            .cloud()
            .current_slice_cache_keys(hm_data::clock::Clock::System.now_ms());
        std::fs::create_dir_all(&stores.paths.cloud_cache).expect("缓存目录");
        std::fs::write(stores.paths.cloud_cache.join(format!("{}.json", keys[10])),
            json!({ "fetchedAt": hm_data::clock::system_now_ms(), "data": { "stats": { "QUEUED_CARD": { "wr": 60.0, "wrN": 500, "wrReliable": true } } } }).to_string())
            .expect("写当前切片缓存");
        assert!(super::refresh_cloud_stats_blocking(&stores, &on));
        assert!(
            stores.with_cloud_state(|state| state.constructed_loaded),
            "旧快照不能让当前代际抓回旧切片"
        );
        assert!(stores
            .cloud()
            .current_slice_cache_keys(hm_data::clock::Clock::System.now_ms())[10]
            .contains("legend"));
    }

    /// 换卡组不取消其它云表，但旧局的构筑结果不能顶回新输入或补进 meta。
    #[test]
    fn cloud_round_keeps_global_tables_but_discards_replaced_deck_result() {
        use crate::test_support::GatedHttp;
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let on = SettingsSnapshot {
            cloud_stats_enabled: true,
            ..SettingsSnapshot::default()
        };
        s.apply_cloud_settings(&on);
        let input = |id: &str| ConstructedInput {
            preferred_card_ids: vec![id.into()],
            format: "standard".into(),
            hero_class: "MAGE".into(),
            ..ConstructedInput::default()
        };
        s.schedule_constructed_refresh(input("OLD_CARD"), 1_000);
        let keys = s
            .cloud()
            .current_slice_cache_keys(hm_data::clock::Clock::System.now_ms());
        let fetched = hm_data::clock::system_now_ms() as f64 - 1_000.0;
        std::fs::create_dir_all(&s.paths.cloud_cache).expect("建缓存目录");
        for (name, data) in [
            (
                &keys[1],
                json!({ "heroStats": [{ "heroCardId": "BG_HERO_A", "averagePosition": 3.42, "dataPoints": 1000 }] }),
            ),
            (
                &keys[2],
                json!({ "stats": [{ "cardId": "ARENA_CARD", "stats": { "drawn": 1000, "drawnThenWin": 600 } }] }),
            ),
            (
                &keys[10],
                json!({ "stats": { "OLD_CARD": { "wr": 61.0, "wrN": 500, "wrReliable": true } }, "sourceUpdatedAt": 999.0 }),
            ),
        ] {
            std::fs::write(
                s.paths.cloud_cache.join(format!("{name}.json")),
                json!({ "fetchedAt": fetched, "data": data }).to_string(),
            )
            .expect("写缓存");
        }
        let old_class = s.claim_arena_class_fetch("MAGE").expect("旧职业补拉");
        let (http, entered) = GatedHttp::failing();
        s.set_http_for_test(http.clone());
        let round = {
            let (s, on) = (Arc::clone(&s), on.clone());
            std::thread::spawn(move || super::refresh_cloud_stats_blocking(&s, &on))
        };
        entered
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("旧请求已出网");
        s.schedule_constructed_refresh(input("NEW_CARD"), 2_000);
        http.open();
        assert!(round.join().expect("刷新线程"), "全局战棋数据仍可提交");
        s.with_cloud_state(|state| {
            assert!(state.bg_heroes.is_some());
            assert!(!state.constructed_loaded);
            assert_eq!(state.constructed_deck_key, input("NEW_CARD").key());
        });
        let new_class = s
            .claim_arena_class_fetch("MAGE")
            .expect("全局表发布后可重新补拉同键");
        let table =
            || IndexMap::from([("ARENA_CARD".into(), super::ArenaCardCloudStat::default())]);
        assert!(!s.finish_arena_class_fetch(old_class, (Some(table()), Some(table())), 3_000));
        assert!(s.with_cloud_state(
            |st| st.arena_by_class_normal.is_empty() && st.arena_by_class_ug.is_empty()
        ));
        assert!(s.finish_arena_class_fetch(new_class, (Some(table()), Some(table())), 3_000));
        assert!(!s.with_meta(hm_data::meta::MetaStatsDb::has_external));
        assert!(s.constructed_refresh_due(2_500), "新输入的补刷仍在");
        assert!(super::refresh_cloud_stats_blocking(&s, &on));
        assert!(
            s.with_cloud_state(|state| state.constructed_loaded),
            "当前请求的回落结果仍可用"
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
        stores.cloud().test_merge_meta(&map);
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
        // 开关保持开着、只切段位也必须清掉上一切片，失败时不能继续展示旧切片统计。
        stores.cloud().test_merge_meta(&map);
        stores.apply_cloud_settings(&SettingsSnapshot {
            cloud_stats_enabled: true,
            constructed_rank: "legend".into(),
            ..SettingsSnapshot::default()
        });
        assert!(!stores.with_meta(hm_data::meta::MetaStatsDb::has_external));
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
            .cloud()
            .current_slice_cache_keys(hm_data::clock::Clock::System.now_ms())[1]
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

    #[test]
    fn fresh_cloud_cache_is_loaded_before_startup_waits_for_ttl() {
        use crate::test_support::GatedHttp;
        use hm_data::cloud::orchestrate::startup_delay_ms;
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
        let now = hm_data::clock::system_now_ms();
        let fetched_at = now - 60_000;
        let name = stores.cloud().current_slice_cache_keys(now)[1].clone();
        assert!(name.starts_with("bg-hero-stats-"));
        std::fs::create_dir_all(&stores.paths().cloud_cache).expect("缓存目录");
        std::fs::write(
            stores.paths().cloud_cache.join(format!("{name}.json")),
            json!({
                "fetchedAt": fetched_at,
                "data": { "heroStats": [
                    { "heroCardId": "BG_HERO_A", "averagePosition": 3.42, "dataPoints": 1000 }
                ] }
            })
            .to_string(),
        )
        .expect("写新鲜磁盘缓存");
        assert!(stores.cloud_snapshot().state.bg_heroes.is_none());
        assert_eq!(
            startup_delay_ms(stores.cloud().prepare_cache(now)),
            0,
            "内存没有数据时，不能因为磁盘缓存还有约 12 小时有效期就推迟首次装载"
        );
        assert!(super::refresh_cloud_stats_blocking(&stores, &on));
        let loaded = stores.cloud_snapshot();
        assert!(loaded
            .state
            .bg_heroes
            .as_ref()
            .is_some_and(|m| m.contains_key("BG_HERO_A")));
        assert_eq!(
            loaded.state.stats_fetched_at,
            Some(fetched_at as f64),
            "界面使用缓存的真实抓取时间，而不是伪报刚更新"
        );
        assert!(
            startup_delay_ms(stores.cloud().prepare_cache(now)) > 0,
            "数据已发布后继续尊重有效缓存，不重复出网刷新"
        );
        stores.apply_cloud_settings(&SettingsSnapshot::default());
        stores.apply_cloud_settings(&on);
        assert!(stores.cloud_snapshot().state.bg_heroes.is_none());
        assert_eq!(
            startup_delay_ms(stores.cloud().prepare_cache(now)),
            0,
            "重新启用云统计清空了内存，也必须立即恢复缓存"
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
        crate::store_tasks::sync_engine_arena_discover(&stores, &mut engine);
        assert!(
            engine.tracker().arena_discover_pool_size() >= 2,
            "发现池没挂进引擎"
        );
        stores.apply_cloud_settings(&SettingsSnapshot::default());
        assert!(
            stores.arena_discover_ids().is_some(),
            "全局发现池不随统计切片清空"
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

    /// 真机验收 H-2（M26）：代理收下连接却一直不应答（死代理 / 连接被阻断）时，到建连超时
    /// [`super::HTTP_CONNECT_TIMEOUT`] 即失败、不等满请求的总超时；错误按「连不上」归类（状态行 / toast 的短因是
    /// 「网络不可达」，不是「请求超时」）。
    #[cfg(feature = "reqwest-net")]
    #[test]
    fn dead_proxy_fails_at_the_connect_timeout() {
        use std::time::{Duration, Instant};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("监听");
        let port = listener.local_addr().expect("端口").port();
        listener.set_nonblocking(true).expect("非阻塞");
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        // 收下连接、不读不回，一直握到测试取完结果
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut held = None;
            while held.is_none() && Instant::now() < deadline {
                match listener.accept() {
                    Ok((conn, _)) => held = Some(conn),
                    Err(_) => std::thread::sleep(Duration::from_millis(20)),
                }
            }
            let _ = done_rx.recv_timeout(Duration::from_secs(30));
            held.is_some()
        });
        let settings = SettingsSnapshot {
            proxy_mode: "manual".to_string(),
            proxy_url: format!("http://127.0.0.1:{port}"),
            ..SettingsSnapshot::default()
        };
        let http = super::build_http_client(&settings);
        let req = hm_data::net::http_client::HttpRequest::new(
            "https://example.invalid/",
            1024,
            Duration::from_secs(30),
        );
        let started = Instant::now();
        let result = http.fetch_bytes_limited(&req);
        let elapsed = started.elapsed();
        let _ = done_tx.send(());
        assert!(server.join().expect("线程"), "请求应先连到代理");
        assert!(
            matches!(
                result,
                Err(hm_data::net::http_client::HttpError::Network(_))
            ),
            "{result:?}"
        );
        assert!(
            elapsed >= super::HTTP_CONNECT_TIMEOUT - Duration::from_secs(1)
                && elapsed < Duration::from_secs(20),
            "应在建连超时到点时失败：{elapsed:?}"
        );
    }

    #[test]
    fn cloud_loop_survives_refresh_generation_bumps() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = open(dir.path());
        let settings = SettingsSnapshot {
            cloud_stats_enabled: true,
            ..Default::default()
        };
        stores.apply_cloud_settings(&settings);
        let epoch = stores.revisions.begin_cloud_loop();
        let before = stores.cloud_snapshot().revision;
        let (http, _requests) = crate::test_support::GatedHttp::failing();
        http.open();
        stores.set_http_for_test(http);
        assert!(super::refresh_cloud_stats_blocking(&stores, &settings));
        assert!(stores.cloud_snapshot().revision > before);
        assert!(
            stores.revisions.cloud_loop_current(epoch),
            "真实刷新发布不终止重试循环"
        );
        let next = stores.revisions.begin_cloud_loop();
        assert!(!stores.revisions.cloud_loop_current(epoch));
        assert!(stores.revisions.cloud_loop_current(next));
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
        let revision = s.cards_snapshot_with_revision().0;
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
        assert!(Arc::ptr_eq(&old, &new), "状态更新不重建发布快照");
        assert_eq!(s.cards_snapshot_with_revision().0, revision);
        assert_eq!(s.with_cards_mut(|db| db.latest_build), Some(build));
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

        // 同 build 也重新校验正文：服务器仍返回残缺卡表，不能清掉这次拒收原因。
        stub.route_bytes(
            hm_data::cards::snapshot::HSJSON_LATEST_INDEX_URL,
            format!("<a href=\"/v1/{build}/\">").into_bytes(),
        );
        assert!(!s.load_cards(&stub, "zhCN", false));
        let vm = s.cards_db_vm();
        assert!(vm
            .error
            .as_deref()
            .is_some_and(|e| e.contains("card table")));
        assert!(s.with_cards(|db| db.shares_index_with(&old)));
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
            s.with_cards_mut(|db| db.persist_error.is_some()),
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
        })
        .expect("手动代理有效");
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
        })
        .expect("系统代理有效");
        assert!(s.net_health_vm().is_none(), "换代理后重新判定");
        assert!(s.cn_fallback_enabled(), "国服兜底开关随网络组设置同步");
        assert!(s.take_net_health_dirty());
        s.apply_proxy(&SettingsSnapshot::default())
            .expect("系统代理有效");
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
        s.apply_cloud_settings(&SettingsSnapshot {
            cloud_stats_enabled: true,
            ..SettingsSnapshot::default()
        });
        let t0 = 1_800_000_000_000_i64;
        let first = s.claim_arena_class_fetch_at("MAGE", t0).expect("认领");
        assert_eq!(first.requested(), (true, true));
        assert!(!s.finish_arena_class_fetch(first, (None, None), t0));
        assert!(
            s.claim_arena_class_fetch_at("MAGE", t0 + 80).is_none(),
            "下一帧不应再出网"
        );
        let after = t0 + super::ARENA_CLASS_FETCH_COOLDOWN_MS + 1;
        let retry = s
            .claim_arena_class_fetch_at("MAGE", after)
            .expect("冷却后重试");
        assert_eq!(retry.requested(), (true, true));
        let table = || {
            indexmap::IndexMap::from([(
                "CORE_CS2_029".to_string(),
                hm_data::cloud::parse::ArenaCardCloudStat::default(),
            )])
        };
        assert!(s.finish_arena_class_fetch(retry, (Some(table()), None), after));
        assert!(s.claim_arena_class_fetch_at("MAGE", after + 80).is_none());
        let retry = s
            .claim_arena_class_fetch_at("MAGE", after + super::ARENA_CLASS_FETCH_COOLDOWN_MS + 1)
            .expect("补地下表");
        assert_eq!(retry.requested(), (false, true), "冷却过后只补地下那一档");

        assert!(s.finish_arena_class_fetch(retry, (None, Some(table())), after));

        // 自动竞技场时间窗与全局表一致；补丁龄变化后旧职业表不再挡住重拉。
        s.with_cloud_state_mut_for_test(|state| state.arena_patch_start_ms = Some(t0));
        let fresh = s
            .claim_arena_class_fetch_at("MAGE", t0 + 1_000)
            .expect("新补丁时间窗");
        assert_eq!(fresh.key(), "MAGE@past-3");
        assert!(fresh.cache_keys().iter().any(|key| key.contains("past-3")));
        assert!(s.finish_arena_class_fetch(fresh, (Some(table()), Some(table())), t0 + 1_000));
        // 补丁缓存缺失且本轮取数失败，整轮与职业补拉仍共用已知补丁窗口。
        let (http, requests) = crate::test_support::GatedHttp::failing();
        http.open();
        let _ = s.cloud().refresh(http.as_ref(), t0 + 2_000);
        let urls: Vec<_> = requests
            .try_iter()
            .filter(|url| url.contains("/arena/stats/") && !url.contains("/discover/"))
            .collect();
        assert!(!urls.is_empty());
        assert!(urls.iter().all(|url| url.contains("/past-3/")), "{urls:?}");
        assert_eq!(s.cloud_snapshot().state.arena_patch_start_ms, Some(t0));
        let older = s
            .claim_arena_class_fetch_at("MAGE", t0 + 4 * 24 * 60 * 60 * 1_000)
            .expect("补丁龄变化后重拉");
        assert_eq!(older.key(), "MAGE@last-patch");
        assert_eq!(older.requested(), (true, true));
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

    /// 退出检查点每一项都可能单独失败。其它项仍写到盘上，解除故障后再试，
    /// 重开并重投只得到一条战绩；不能把“函数返回了”当作三项都成功。
    #[test]
    fn shutdown_reports_each_write_failure_and_continues_other_checkpoints() {
        for fault in [
            None,
            Some("arena.json"),
            Some("quality.json"),
            Some("pending-matches.json"),
        ] {
            let dir = tempfile::tempdir().expect("临时目录");
            let ud = dir.path();
            let s = open(ud);
            let run = s.with_arena(|a| a.begin_run(Some("draft:shutdown"), Some(100), false));
            assert!(!run.is_empty());
            assert!(s.with_quality(|q| q.set("deck", 7, 2)));
            let wal = block_match_wal(ud);
            assert!(s.on_match(&record(9), false).queued);
            // 此前已保存的 spill 不作本次检查点的证据，必须重新写出。
            std::fs::remove_file(ud.join("pending-matches.json")).expect("移除旧 spill");
            if let Some(name) = fault {
                std::fs::create_dir(ud.join(name)).expect("注入写入失败");
            }
            assert_eq!(s.shutdown(), fault.is_none(), "故障项：{fault:?}");
            if fault != Some("arena.json") {
                let saved: serde_json::Value = serde_json::from_slice(
                    &std::fs::read(ud.join("arena.json")).expect("竞技场仍落盘"),
                )
                .expect("竞技场 JSON");
                assert_eq!(saved["runs"][0]["id"], run);
            }
            if fault != Some("quality.json") {
                let saved: serde_json::Value = serde_json::from_slice(
                    &std::fs::read(ud.join("quality.json")).expect("品质仍落盘"),
                )
                .expect("品质 JSON");
                assert_eq!(saved["global"]["7"], 2);
            }
            if fault != Some("pending-matches.json") {
                assert_eq!(
                    read_spill(ud)["pending"][0]["record"]["sourceKey"],
                    "test:9"
                );
            }
            if let Some(name) = fault {
                std::fs::remove_dir(ud.join(name)).expect("解除写入故障");
            }
            assert!(s.shutdown(), "恢复后的检查点：{fault:?}");
            drop(s);
            std::fs::remove_dir_all(wal).expect("解除临时 WAL 故障");
            let reopened = open(ud);
            assert_eq!(reopened.replay_pending_matches(), 1);
            assert_eq!(reopened.replay_pending_matches(), 0);
            assert_eq!(reopened.with_matches(|m| m.len()), 1);
            assert_eq!(reopened.with_arena(|a| a.list()[0].id.clone()), run);
            assert_eq!(reopened.with_quality(|q| q.get("deck").unwrap()["7"]), 2);
        }
    }

    #[test]
    fn shutdown_preserves_protected_quality_file_and_reports_unwritten_changes() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        let future = r#"{"version":99,"global":{"1":2}}"#;
        std::fs::write(ud.join("quality.json"), future).expect("未来版本文件");
        let s = open(ud);
        assert!(s.with_quality(|q| q.set("deck", 7, 2)));
        assert!(!s.shutdown(), "保护性拒写不能算新数据已保存");
        assert_eq!(
            std::fs::read_to_string(ud.join("quality.json")).unwrap(),
            future
        );
        assert_eq!(read_spill(ud)["pending"], json!([]), "其它检查点仍执行");
    }

    /// 可重试故障一直持续，直到这一局的累计重试次数耗尽（生产节拍约 30 s 一次，这里连投）。
    fn exhaust_match_write(s: &Stores, rec: &serde_json::Value) {
        let landed = s.on_match(rec, false);
        assert!(landed.queued && !landed.appended, "{landed:?}");
        for _ in 0..hm_data::matches::pending::MAX_MATCH_WRITE_ATTEMPTS {
            s.retry_pending_matches();
        }
    }

    /// 重投期间有另一局失败并写 spill，尚未处理的批次必须仍在盘上（含启动重放）。
    #[test]
    fn retry_batch_remains_durable_when_another_match_is_queued() {
        for replay in [false, true] {
            let dir = tempfile::tempdir().expect("临时目录");
            let ud = dir.path();
            let s = open(ud);
            let wal = block_match_wal(ud);
            assert!(s.on_match(&record(1), false).queued);
            assert!(s.on_match(&record(2), false).queued);
            let s = if replay {
                drop(s);
                open(ud)
            } else {
                s
            };
            let inner = Arc::clone(&s);
            super::retry_batch_probe::set(Some(Box::new(move || {
                assert!(inner.on_match(&record(3), false).queued);
                let spill = read_spill(&inner.paths.user_data);
                let mut keys: Vec<_> = spill["pending"]
                    .as_array()
                    .expect("pending")
                    .iter()
                    .map(|p| p["record"]["sourceKey"].as_str().expect("key"))
                    .collect();
                keys.sort_unstable();
                assert_eq!(keys, ["test:1", "test:2", "test:3"], "{spill}");
            })));
            assert_eq!(
                if replay {
                    s.replay_pending_matches()
                } else {
                    s.retry_pending_matches()
                },
                0,
            );
            super::retry_batch_probe::set(None);
            assert_eq!(
                read_spill(ud)["pending"].as_array().expect("pending").len(),
                3
            );
            std::fs::remove_dir_all(&wal).expect("解除占位");
            assert_eq!(s.retry_pending_matches(), 3);
            assert!(s.pending_match_writes_vm().is_none());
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
    ///
    /// N4（NEW-r15b1-c13-ci-01）：旧写法第二拍走墙钟 `flush_dirty()`，赌「写完到下一拍不到 250 ms」，
    /// 慢机调度停顿即假红。250 ms 是生产常量（[`super::FLUSH_RETRY_BASE_MS`]），`HM_TEST_TIME_SCALE`
    /// 放大测试侧等待撑不宽它，于是改走注入时刻：读回退避点，墙钟只用来夹「写前 / 写后」，
    /// `sleep` 只保证「至少睡够」——机器越慢夹得越松，不会假红。
    #[test]
    fn quality_flush_backoff_starts_when_the_failed_write_finishes() {
        use std::sync::atomic::Ordering;
        /// 探针让失败的写至少慢这么久：须明显大于首档退避，按写前时刻起算的旧实现才分得出来。
        const SLOW_WRITE_MS: i64 = 300;
        let base = super::FLUSH_RETRY_BASE_MS;
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        assert!(s.with_quality(|q| q.set("deck", 1, 2)));
        std::fs::create_dir(dir.path().join("quality.json")).expect("占位目录");
        super::quality_io_probe::set(Some(Box::new(|| {
            std::thread::sleep(std::time::Duration::from_millis(SLOW_WRITE_MS as u64));
        })));
        let before = hm_data::clock::Clock::System.now_ms();
        s.flush_dirty();
        let after = hm_data::clock::Clock::System.now_ms();
        super::quality_io_probe::set(None);
        assert_eq!(s.with_quality(|q| q.persist_retries()), 1, "夹具：首写失败");
        let next_at = s.flush_backoff.quality_next_at.load(Ordering::Relaxed);
        // 下界：从写完起算 ≥ before + 慢写 + 250；按写前起算只有 ≈ before + 250。
        // 取两者正中（各留慢写一半的余量），时钟取整 / 微调不会把对的实现判红。
        assert!(
            next_at > before + base + SLOW_WRITE_MS / 2,
            "退避要从慢失败写完的时刻起算：next_at={next_at} before={before}"
        );
        // 上界：起算点不晚于 flush_dirty 返回
        assert!(
            next_at <= after + base,
            "退避起算点不应晚于写完返回：next_at={next_at} after={after}"
        );
        // 行为面（注入时刻，不受调度停顿影响）：写完之后、到期之前的一拍不再试，到期那一拍照常重试
        s.flush_dirty_at(next_at - 1);
        assert_eq!(
            s.with_quality(|q| q.persist_retries()),
            1,
            "慢失败写完后的下一拍仍在退避期内"
        );
        s.flush_dirty_at(next_at);
        assert_eq!(
            s.with_quality(|q| q.persist_retries()),
            2,
            "退避到期照常重试"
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
            hm_data::arena::service::io_probe::set(Some(Box::new(move |state_unlocked| {
                hits.fetch_add(1, Ordering::SeqCst);
                if !state_unlocked {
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
        hm_data::arena::service::io_probe::set(None);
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
        let revision = s.matches_revision();
        let again = s.on_match(&rec, true);
        assert!(!again.appended, "同一 sourceKey 重放不得再追加");
        assert_eq!(s.with_matches(|m| m.len()), 1);
        assert_eq!(s.matches_revision(), revision, "无内容变化不触发列表刷新");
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
            st.arena_ug_cards = Some(Arc::new(IndexMap::from([(
                "CS2_029".to_string(),
                stat(61.5),
            )])));
            st.arena_by_class_ug = IndexMap::from([(
                "mage".to_string(),
                IndexMap::from([("CS2_029".to_string(), stat(63.0))]).into(),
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
        s.cloud().test_merge_meta(&cloud);

        let stat = |wr: f64, n: f64| hm_data::cloud::parse::ArenaCardCloudStat {
            deck_wr: Some(wr),
            deck_n: Some(n),
            ..Default::default()
        };
        s.with_cloud_state_mut_for_test(|st| {
            st.arena_cards = Some(Arc::new(IndexMap::from([
                ("CS2_029".to_string(), stat(58.0, 5000.0)),
                ("CS2_033".to_string(), stat(70.0, 40.0)),
            ])));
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
            st.archetypes = Some(Arc::new(IndexMap::from([(
                "pure-paladin".to_string(),
                ConstructedArchetypeCloudStat {
                    wr: 55.0,
                    n: 1200.0,
                },
            )])));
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
            st.arena_class_normal = Some(Arc::new(IndexMap::from([(
                "MAGE".to_string(),
                row("MAGE"),
            )])));
            st.arena_class_ug = Some(Arc::new(IndexMap::from([(
                "ROGUE".to_string(),
                row("ROGUE"),
            )])));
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
        s.cloud()
            .test_merge_meta(&IndexMap::from([("CS2_029".to_string(), full)]));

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
        // 本地 meta 重载 → 新 revision
        s.reload_local_meta();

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
        s.apply_cloud_settings(&SettingsSnapshot {
            cloud_stats_enabled: true,
            ..Default::default()
        });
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
            s.schedule_constructed_refresh(input(&["A"], None, "standard"), 1_000),
            "首次必排"
        );
        assert!(
            !s.schedule_constructed_refresh(input(&["A"], None, "standard"), 1_000),
            "键没变不重排"
        );
        // 合并窗：500 ms 之前不到期
        assert!(!s.constructed_refresh_due(1_400));
        assert!(s.constructed_refresh_due(1_500));
        assert!(!s.constructed_refresh_due(9_999), "到期只消费一次");

        // 切片变更保留通用胜率，但上一先后手的留牌指标必须在请求前撤下。
        let loaded = input(&["A"], None, "standard");
        s.with_cloud_state_mut_for_test(|st| {
            st.constructed_loaded = true;
            st.constructed_meta_input = Some(loaded.clone());
        });
        s.cloud().test_merge_meta(&IndexMap::from([(
            "A".into(),
            hm_data::meta::MetaCardStats {
                wr: Some(55.0),
                mull_keep: Some(70.0),
                mull_keep_n: Some(800.0),
                mull_keep_reliable: Some(true),
                ..Default::default()
            },
        )]));
        let before = s.cloud_snapshot();
        assert!(before.constructed_context_matches(&loaded));
        let next = input(&["A"], Some("coin"), "standard");
        assert!(s.schedule_constructed_refresh(next.clone(), 2_000));
        let after = s.cloud_snapshot();
        assert!(after.meta_revision > before.meta_revision);
        assert_eq!(
            after.arena_revision, before.arena_revision,
            "构筑切片不作废竞技场评分缓存"
        );
        assert_eq!(after.meta.get("A").and_then(|m| m.wr), Some(55.0));
        assert_eq!(after.meta.get("A").and_then(|m| m.mull_keep), None);
        assert!(!after.constructed_context_matches(&next));
        assert_eq!(before.meta.get("A").and_then(|m| m.mull_keep), Some(70.0));
        assert!(
            s.with_cloud_state(|st| st.constructed_loaded),
            "先后手变化不该丢旧云数据"
        );

        // 牌表变化：作废
        assert!(s.schedule_constructed_refresh(input(&["B"], Some("coin"), "standard"), 3_000));
        assert!(
            s.with_cloud_state(|st| !st.constructed_loaded && st.stats_fetched_at.is_none()),
            "牌表变化要作废旧云数据"
        );
        s.cloud().test_set_refreshing(true);
        assert!(
            !s.constructed_refresh_due(4_000),
            "已有刷新时不能消费补刷请求"
        );
        let _ = s.cloud().refresh(s.http().as_ref(), 5_000);
        s.cloud().test_set_refreshing(false);
        assert!(!s.constructed_refresh_due(5_400));
        assert!(s.constructed_refresh_due(5_500), "旧轮结束后补刷最新请求");
    }

    /// WP-4B（F1-02）：落库前按此刻的 meta 给起手逐张写调度建议（悬浮层留牌徽章同口径）。
    /// 云端构筑没匹配到原型（跨原型聚合）时，云端来源的留牌率不当建议；匹配到原型后 ≥55 留、
    /// ≤45 换；没数据的牌不给；换入的牌不写。
    #[test]
    fn mulligan_advice_snapshot_follows_meta_trust() {
        use hm_core::types::{MatchMulligan, MatchMulliganCard, MatchRecord, MulliganAdvice};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        test_load_cards(
            &s,
            &json!([
                { "id": "CS2_029", "dbfId": 315, "name": "Fireball", "cost": 4, "rarity": "FREE" },
                { "id": "EX1_066", "dbfId": 906, "name": "Ooze", "cost": 2, "rarity": "COMMON" }
            ]),
        );
        let input = ConstructedInput {
            preferred_card_ids: vec!["CS2_029".into(), "EX1_066".into()],
            format: "standard".into(),
            hero_class: "MAGE".into(),
            mulligan: hm_data::cloud::parse::constructed_mulligan_slice_from(
                Some("play"),
                Some("ROGUE"),
            ),
        };
        let stat = |keep: f64| hm_data::meta::MetaCardStats {
            mull_keep: Some(keep),
            mull_keep_n: Some(800.0),
            mull_keep_reliable: Some(true),
            ..hm_data::meta::MetaCardStats::default()
        };
        let mut cloud = IndexMap::new();
        cloud.insert("CS2_029".to_string(), stat(70.0));
        cloud.insert("EX1_066".to_string(), stat(30.0));
        s.cloud().test_merge_meta(&cloud);
        let card = |id: &str| MatchMulliganCard {
            card_id: id.to_string(),
            name: id.to_string(),
            advice: None,
        };
        let rec = || MatchRecord {
            ts: 1,
            result: "WON".to_string(),
            game_type: Some("GT_RANKED".into()),
            deck_code: Some(deck_code(vec![(315, 2), (906, 2)])),
            my_class: Some("MAGE".into()),
            opp_class: Some("ROGUE".into()),
            coin_play: Some(hm_core::types::CoinPlay::Play),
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

        s.with_cloud_state_mut_for_test(|state| {
            state.constructed_meta_input = Some(input.clone());
            state.constructed_input = input.clone();
            state.constructed_selection =
                Some(hm_data::cloud::parse::ConstructedSelection::Archetype {
                    archetype_id: 7,
                    archetype_name: "test".to_string(),
                    matched_cards: 12,
                    coin_play: None,
                    opponent_class: None,
                })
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

        for changed in [
            "deck",
            "opponent",
            "coin",
            "unknown-coin",
            "class",
            "format",
            "missing-code",
        ] {
            let mut stale = rec();
            match changed {
                "deck" => stale.deck_code = Some(deck_code(vec![(315, 2)])),
                "opponent" => stale.opp_class = Some("DRUID".into()),
                "coin" => stale.coin_play = Some(hm_core::types::CoinPlay::Coin),
                "unknown-coin" => stale.coin_play = None,
                "class" => stale.my_class = Some("DRUID".into()),
                "format" => stale.format_type = Some("FT_WILD".into()),
                _ => stale.deck_code = None,
            }
            s.attach_mulligan_advice(&mut stale);
            assert_eq!(
                advice_of(&stale),
                vec![None, None, None],
                "迟到记录不能借当前云统计：{changed}"
            );
        }
        // 下一请求不是已加载来源：只更新 scheduled input 也不能冒充本局已加载统计。
        s.with_cloud_state_mut_for_test(|state| {
            let mut old = input.clone();
            old.mulligan.opponent_class = Some("DRUID".into());
            state.constructed_meta_input = Some(old);
        });
        let mut pending = rec();
        s.attach_mulligan_advice(&mut pending);
        assert_eq!(advice_of(&pending), vec![None, None, None]);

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
        s.reload_local_meta();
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
        s.cloud().test_merge_meta(&cloud);
        let wr = |s: &Stores| s.with_meta(|m| m.get("CLOUD_ONLY_1").and_then(|st| st.wr));
        assert_eq!(wr(&s), Some(61.0));
        s.reload_local_meta(); // refresh-cards
        assert_eq!(wr(&s), Some(61.0), "刷新卡库不丢云 meta");
        assert!(s.set_meta_demo_mode(true));
        assert_eq!(wr(&s), Some(61.0), "切演示模式不丢云 meta");
        let input = |card: &str| ConstructedInput {
            preferred_card_ids: vec![card.to_string()],
            mulligan: hm_data::cloud::parse::constructed_mulligan_slice_from(None, None),
            format: "standard".to_string(),
            hero_class: "MAGE".to_string(),
        };
        assert!(s.schedule_constructed_refresh(input("A"), 1_000));
        assert!(s.schedule_constructed_refresh(input("B"), 2_000));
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
            st.arena_cards = Some(Arc::new(IndexMap::from([(
                "CS2_029".to_string(),
                stat(52.0),
            )])));
            st.arena_ug_cards = Some(Arc::new(IndexMap::from([(
                "CS2_029".to_string(),
                stat(66.0),
            )])));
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

    /// 真机缺陷 #11：选英雄三选一是皮肤卡号（卡牌统计表里没有）——按卡库 `cardClass`（缺卡时按
    /// `HERO_<两位数>`）查职业总胜率，胜率最高的挂推荐；职业表缺该职业时不编数。
    #[test]
    fn hero_choice_offer_uses_class_winrates() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        test_load_cards(
            &s,
            &json!([
                { "id": "HERO_01q", "dbfId": 1, "name": "冬天爷爷麦格尼", "cost": 0,
                  "type": "HERO", "cardClass": "WARRIOR" },
                { "id": "HERO_09aa", "dbfId": 2, "name": "勇士泰兰德", "cost": 0,
                  "type": "HERO", "cardClass": "PRIEST" }
            ]),
        );
        let row = |class: &str, wr: f64| hm_data::cloud::parse::ArenaClassCloudStat {
            player_class: class.to_string(),
            games: 2000.0,
            wins: wr * 20.0,
            wr,
        };
        s.with_cloud_state_mut_for_test(|st| {
            st.arena_class_normal = Some(Arc::new(IndexMap::from([
                ("warrior".to_string(), row("warrior", 49.5)),
                ("priest".to_string(), row("priest", 53.1)),
            ])));
        });
        s.with_arena(|a| {
            a.begin_run(Some("draft:9536685330"), Some(1), false);
        });
        let offer = s
            .build_arena_offer(
                &ArenaOfferInput {
                    // HERO_04bs 不在卡库：按编号归到圣骑士，职业表里没有 → 不给胜率
                    choices: Some(vec![
                        "HERO_01q".into(),
                        "HERO_09aa".into(),
                        "HERO_04bs".into(),
                    ]),
                    scene: Some("DRAFT".into()),
                    ..ArenaOfferInput::default()
                },
                true,
            )
            .expect("英雄三选一也给候选");
        let wr: Vec<Option<f64>> = offer.cards.iter().map(|c| c.wr).collect();
        assert_eq!(wr, vec![Some(49.5), Some(53.1), None]);
        assert_eq!(offer.cards[1].n, Some(2000));
        assert_eq!(offer.cards[1].name, "勇士泰兰德");
        let best: Vec<bool> = offer
            .cards
            .iter()
            .map(|c| c.recommended == Some(true))
            .collect();
        assert_eq!(best, vec![false, true, false]);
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
            st.arena_cards = Some(Arc::new(IndexMap::from([
                ("LEG_A".to_string(), stat(62.0)),
                ("A_1".to_string(), stat(44.0)),
                ("LEG_B".to_string(), stat(58.0)),
                ("B_1".to_string(), stat(57.0)),
                ("LEG_C".to_string(), stat(55.0)),
                ("C_1".to_string(), stat(50.0)),
            ])));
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
            st.arena_ug_cards = Some(Arc::new(IndexMap::from([
                ("W1".to_string(), stat(41.0)),
                ("W2".to_string(), stat(42.0)),
                ("W3".to_string(), stat(43.0)),
                ("W4".to_string(), stat(44.0)),
                ("M1".to_string(), stat(50.0)),
                ("S1".to_string(), stat(60.0)),
            ])));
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
        let rows = s.arena_runs_view(false).rows.clone();
        let picks: Vec<(String, String)> = rows[0]
            .picks
            .iter()
            .map(|p| (p.card_id.clone(), p.name.clone()))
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
            rows[0].deck.as_ref().map(Vec::len),
            Some(3),
            "行上的 deck 仍是并入前的主牌区"
        );
        // WASM 批 1 + NEW-core-data-03：标题张数 = 牌表行数（含并入的 10 张），不是 deck 合计 4；
        // 曲线按同一份牌表分桶（乐队经理 3、贝阿特丽克丝 5、火球 4 ×2、小随从 2 ×10）；进行中 0 胜不上色
        assert_eq!(rows[0].display_count, Some(14), "{:?}", rows[0]);
        assert_eq!(
            rows[0].curve.as_deref(),
            Some([0, 0, 10, 1, 2, 1, 0, 0].as_slice())
        );
        assert!(rows[0].tone.is_none());
        let row_sideboards = rows[0].sideboards.as_ref().expect("行上带备牌区");
        assert_eq!(row_sideboards.len(), 3);
        let mini = row_sideboards
            .iter()
            .find(|e| e.card_id == "SB_MINI")
            .expect("并入随从");
        assert_eq!(mini.name, "小随从");
        assert_eq!(mini.owner_name, "贝阿特丽克丝");
        assert_eq!(mini.merge_copies, Some(10));
        assert_eq!(mini.cost, 2);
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
        // 落盘失败不能写「已修复」标记，否则重启后永远跳过这批历史。
        let arena_file = &s.paths().arena;
        let _ = std::fs::remove_file(arena_file);
        std::fs::create_dir(arena_file).expect("占位目录");
        assert!(!super::repair_arena_once(&s, &logs.to_string_lossy()));
        assert!(!s.paths().arena_repair_flag.exists());
        std::fs::remove_dir(arena_file).expect("移除占位");
        assert!(super::repair_arena_once(&s, &logs.to_string_lossy()));
        assert!(s.paths().arena_repair_flag.exists());
        let run = s
            .with_arena(|a| a.list().first().cloned())
            .expect("修出一轮");
        assert_eq!(
            run.deck_codes,
            Some(vec![code]),
            "截断的 Decks.log 照样重绑开局码"
        );
    }

    /// 缺陷 #2（A1-07）：Logs 根在、但没有可修的会话（真机 6 个会话都没有 Arena.log）时照样写 v3 标记
    /// （`files=0`），之后不再每次启动扫描；旧实现在这条路上同样写标记，但根拿错（会话目录）或拿空时
    /// 直接返回——这里锁住「根在就结案」。
    #[test]
    fn one_shot_repair_closes_out_when_no_session_has_an_arena_log() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let logs = dir.path().join("Logs");
        std::fs::create_dir_all(logs.join("Hearthstone_2026_09_22_23_14_58")).expect("建会话目录");
        assert!(
            !super::repair_arena_once(&s, &logs.to_string_lossy()),
            "没有可修的数据"
        );
        let flag = std::fs::read_to_string(dir.path().join("arena-repaired-v3")).expect("写了标记");
        assert!(flag.contains("files=0"), "标记：{flag}");
        // 空根同样结案
        let empty_dir = tempfile::tempdir().expect("临时目录");
        let empty = open(empty_dir.path());
        let empty_logs = empty_dir.path().join("Logs");
        std::fs::create_dir_all(&empty_logs).expect("建空 Logs");
        assert!(!super::repair_arena_once(
            &empty,
            &empty_logs.to_string_lossy()
        ));
        assert!(empty_dir.path().join("arena-repaired-v3").exists());
    }

    /// 缺陷 #2（A1-07）：会话没有 Arena.log 也读 Decks.log——开局码按 Deck ID 只落到 `draft:<id>` 那一轮，
    /// 对不上的不猜。旧实现缺 Arena.log 就整个会话跳过，存量轮次永远拿不到 deckCodes。
    #[test]
    fn one_shot_repair_binds_deck_codes_from_sessions_without_arena_log() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        s.with_arena(|a| {
            a.begin_run(Some("draft:555"), Some(1_788_053_839_771), false);
            a.begin_run(Some("draft:556"), Some(1_788_053_853_269), false);
            a.flush();
        });
        let logs = dir.path().join("Logs");
        let session = logs.join("Hearthstone_2026_09_22_23_14_58");
        std::fs::create_dir_all(&session).expect("建会话目录");
        let code = deck_code(vec![(315, 2)]);
        let stray = deck_code(vec![(316, 2)]);
        std::fs::write(
            session.join("Decks.log"),
            format!(
                "I 12:30:00.0000000 Starting Arena Game With Deck:\n\
                 I 12:30:00.0000000 ### 竞技场\n\
                 I 12:30:00.0000000 # Deck ID: 555\n\
                 I 12:30:00.0000000 {code}\n\
                 I 13:30:00.0000000 Starting Arena Game With Deck:\n\
                 I 13:30:00.0000000 ### 竞技场\n\
                 I 13:30:00.0000000 # Deck ID: 999\n\
                 I 13:30:00.0000000 {stray}\n"
            ),
        )
        .expect("写 Decks.log");
        assert!(super::repair_arena_once(&s, &logs.to_string_lossy()));
        let runs = s.with_arena(|a| a.list().to_vec());
        let codes_of = |key: &str| {
            runs.iter()
                .find(|r| r.run_key.as_deref() == Some(key))
                .and_then(|r| r.deck_codes.clone())
        };
        assert_eq!(
            codes_of("draft:555"),
            Some(vec![code]),
            "对得上的轮次补上开局码"
        );
        assert_eq!(codes_of("draft:556"), None, "对不上的轮次不猜");
        assert_eq!(runs.len(), 2, "不为对不上的码新建轮次");
        assert!(dir.path().join("arena-repaired-v3").exists());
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
        let rows = s.arena_runs_view(false).rows.clone();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].wins, 1, "第 1 轮该记这场胜：{rows:?}");
        assert_eq!(rows[1].wins, 0, "第 2 轮不该记");
    }

    /// 缺陷 #2 附记 / §4.6：落库的竞技场局按与 W/L 同一口径（开局码指纹优先）回写轮次模式。
    /// 普通 / 地下两轮交替打：普通轮那一局时间上落在后开的地下轮窗口里，旧实现把「普通」写进地下轮、
    /// 普通轮的模式一直空着（旧轮被污染、新轮缺模式）。
    #[test]
    fn arena_mode_follows_the_deck_fingerprint_not_the_time_window() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let now = hm_data::clock::system_now_ms();
        let hour = 3_600_000;
        let normal_code = deck_code(vec![(315, 2), (1007, 2)]);
        let underground_code = deck_code(vec![(315, 1), (1007, 1)]);
        s.with_arena(|a| {
            a.begin_run(Some("draft:1"), Some(now - 30 * hour), false);
            a.note_queued_arena_deck_code("1", &normal_code);
            a.begin_run(Some("draft:2"), Some(now - 20 * hour), false);
            a.note_queued_arena_deck_code("2", &underground_code);
        });
        for (ts, game_type, code) in [
            (now - 5 * hour, "GT_ARENA", &normal_code),
            (now - 4 * hour, "GT_UNDERGROUND_ARENA", &underground_code),
        ] {
            let mut rec = record(ts);
            rec["gameType"] = json!(game_type);
            rec["deckCode"] = json!(code);
            assert!(s.on_match(&rec, false).appended);
        }
        let mode_of = |key: &str| {
            s.with_arena(|a| {
                a.list()
                    .iter()
                    .find(|r| r.run_key.as_deref() == Some(key))
                    .and_then(|r| r.mode)
            })
        };
        assert_eq!(
            mode_of("draft:1"),
            Some(hm_core::types::ArenaMode::Normal),
            "普通轮按指纹写上模式"
        );
        assert_eq!(
            mode_of("draft:2"),
            Some(hm_core::types::ArenaMode::Underground),
            "地下轮不被普通局改写"
        );
    }

    /// 缺陷 #2 附记 / §4.6：冷启动追赶里战绩先落库、Decks.log 的开局码随后才绑上（同一份 drain 的投递顺序）。
    /// 落库那一刻既没有指纹可认、时间窗也对不上这一轮（两路日志锚定差了日期），模式没写；开局码绑上后补写。
    #[test]
    fn arena_mode_backfills_when_the_deck_code_binds_after_the_match() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        let now = hm_data::clock::system_now_ms();
        let hour = 3_600_000;
        let code = deck_code(vec![(315, 2), (1007, 2)]);
        s.with_arena(|a| {
            a.begin_run(Some("draft:1000000003"), Some(now - 10 * hour), false);
        });
        let mut rec = record(now - 20 * hour);
        rec["gameType"] = json!("GT_UNDERGROUND_ARENA");
        rec["deckCode"] = json!(code);
        assert!(s.on_match(&rec, true).appended);
        let mode = || s.with_arena(|a| a.list().first().and_then(|r| r.mode));
        assert_eq!(mode(), None, "落库时认不出是哪一轮");
        assert!(s.bind_arena_queue_deck("1000000003", &code));
        assert_eq!(
            mode(),
            Some(hm_core::types::ArenaMode::Underground),
            "开局码绑上后按指纹补写模式"
        );
        // 已有模式（界面选过）不被补写覆盖
        s.with_arena(|a| {
            let id = a.list()[0].id.clone();
            a.set_run_mode(&id, hm_core::types::ArenaMode::Normal);
        });
        s.bind_arena_queue_deck("1000000003", &code);
        assert_eq!(mode(), Some(hm_core::types::ArenaMode::Normal));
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
        let rows = s.arena_runs_view(false).rows.clone();
        assert_eq!(rows.len(), 3);
        let wl = |i: usize| (rows[i].wins, rows[i].losses);
        assert_eq!(wl(0), (2, 1), "第 1 轮仍是 2-1：{:?}", rows[0]);
        assert_eq!(wl(1), (1, 2));
        assert_eq!(wl(2), (3, 0));
        assert_eq!(
            rows[0].format,
            hm_core::types::ArenaMode::Underground,
            "赛制不被重判为普通竞技场"
        );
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
        let first = s.arena_runs_view(false);
        let rows = &first.rows;
        assert_eq!(rows.len(), 1);
        let rarities: Vec<Option<&str>> =
            rows[0].picks.iter().map(|p| p.rarity.as_deref()).collect();
        assert_eq!(rarities, vec![Some("EPIC"), Some("FREE"), None]);
        let (revision, captured) = s.cards_snapshot_with_revision();
        let before = s.cards_db_vm();
        let arena_revision = s.arena_revision();
        test_load_cards(
            &s,
            &json!([
                { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "rarity": "FREE" },
                { "id": "EX1_279", "dbfId": 1004, "name": "新版炎爆术", "cost": 9, "rarity": "RARE" }
            ]),
        );
        let (next_revision, current) = s.cards_snapshot_with_revision();
        let after = s.cards_db_vm();
        assert_eq!(
            (before.locale, before.count, before.status, before.build),
            (after.locale, after.count, after.status, after.build)
        );
        assert!(
            next_revision > revision,
            "同数量 / 同 build 更新也抬快照修订号"
        );
        assert_eq!(after.revision, next_revision);
        assert!(
            s.arena_revision() > arena_revision,
            "卡库更新也通知已打开的竞技场页，不依赖牌集或稀有度重归一"
        );
        assert_eq!(
            captured.get("EX1_279").expect("旧卡").name,
            "炎爆术",
            "已捕获快照不变"
        );
        let refreshed = s.arena_runs_view(false);
        assert!(!Arc::ptr_eq(&first.rows[0], &refreshed.rows[0]));
        assert_eq!(refreshed.rows[0].picks[0].rarity.as_deref(), Some("RARE"));
        let arena_revision = s.arena_revision();
        s.arena.publish_cards(revision, captured);
        let published = s.refresh_cards_snapshot(&current.locale);
        assert!(Arc::ptr_eq(&published, &current));
        assert_eq!(
            s.cards_snapshot_with_revision().0,
            next_revision,
            "同一份 Arc 不虚增修订号"
        );
        assert_eq!(
            s.arena_revision(),
            arena_revision,
            "旧卡库或重复发布不能触发竞技场重拉"
        );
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
        let stale_modes = s.match_snapshot();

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
            2,
            "旧投影提交前清除，再按清除后的最新快照结算一次"
        );
        assert_eq!(s.with_matches(|m| m.len()), 0, "战绩已清空（含第 4 局）");
        assert_eq!(wl(&s), None, "清除前的 3-1 不得被写回轮次");
        let rows = s.arena_runs_view(false).rows.clone();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].wins, rows[0].losses),
            (0, 0),
            "竞技场页该轮 0-0：{:?}",
            rows[0]
        );

        // 代次只作废清除前取的那一批：清除之后新落库的竞技场局照常固化（不是「清过一次就不再写」）
        assert!(s.on_match(&arena_game(4, "WON"), false).appended);
        assert_eq!(wl(&s), Some((1, 0)), "清除后的新一局照常固化");
        let mut underground = arena_game(5, "WON");
        underground["gameType"] = json!("GT_UNDERGROUND_ARENA");
        assert!(s.on_match(&underground, false).appended);
        s.arena
            .apply_match_modes(stale_modes.revision, &stale_modes.arena);
        assert_eq!(
            s.arena.current().expect("轮次").mode,
            Some(hm_core::types::ArenaMode::Underground),
            "清除前迟到的模式投影不能盖掉新局"
        );
        let current = s.match_snapshot();
        let id = s.arena.current().expect("轮次").id;
        s.arena
            .set_run_mode(&id, hm_core::types::ArenaMode::Normal, current.revision);
        s.arena.apply_match_modes(current.revision, &current.arena);
        assert_eq!(
            s.arena.current().expect("轮次").mode,
            Some(hm_core::types::ArenaMode::Normal),
            "同一份事实重复到达不撤销手动选择"
        );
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
        assert_eq!(view.rows[19].picks.len(), 60, "当前轮带上了新抓的牌");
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
        assert_eq!(view.rows[5].wins, 1);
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
        test_load_cards(
            &s,
            &json!([
                { "id": "CS2_032", "dbfId": 1004, "name": "旧名", "cost": 7 }
            ]),
        );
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
        test_load_cards(
            &s,
            &json!([
                { "id": "CS2_032", "dbfId": 1004, "name": "新名", "cost": 6 }
            ]),
        );
        let refreshed = s.build_arena_offer(&other, true).expect("三选一");
        assert_eq!(s.arena_offer_builds(), 4, "同卡数更新也重算一次");
        assert_eq!(
            refreshed
                .cards
                .iter()
                .find(|c| c.card_id == "CS2_032")
                .expect("更新的卡")
                .name,
            "新名"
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
    /// 存 / 删之后下一份查表面跟着变；只读与问题查询不会让它重建。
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
        // 写库可能正在 fsync；帧的存档问题与未命中的查表面只读发布槽，不再取写锁。
        s.with_deck_lib(|_| {
            super::lock_or_recover(&s.memo).lookups = None;
            assert_eq!(s.state_lookups().deck_lib.len(), 1);
            let _ = s.store_issues();
        });
    }
}
