//! 卡牌库。
//!
//! 来自 HearthstoneJSON（<https://hearthstonejson.com>），按语言缓存到本地；冷启动可用随包
//! 裁剪快照兜底。实现 [`hm_core::CardsDb`]，供 hm-core 的解析与 VM 组装查询。
//!
//! # 磁盘格式
//!
//! | 路径 | 内容 | 说明 |
//! | --- | --- | --- |
//! | `<cacheDir>/cards-<locale>-v7.json` | 裸 `CardData[]` | 无信封，字段 camelCase |
//! | `<cacheDir>/cards-<locale>-v7.meta.json` | `{ v: 1, build?, fetchedAt, validator?, bodySha256?, factsInherit? }` | `v` 不等于 1 即忽略；`bodySha256` 只在卡表确定就是 `build` 时写，读回一致才拿 `build` 当补充事实的版本；`factsInherit: { from, bodySha256, changed? }` 记录未审阅 build 的卡表与 `from` 逐卡比对的结果 |
//! | `<cacheDir>/card-sets-v1.json` | 见 [`crate::cards::sets`] | |
//! | `<bundledDir>/cards-snapshot-<locale>.json.gz` | 见 [`crate::cards::snapshot`] | |
//!
//! # 调度与索引
//!
//! 加载是阻塞操作（见 [`crate::net::http_client`]）。独占 `&mut CardsDb` 不允许同一实例的加载交错；
//! 共享库由调用方调度并通过锁保护状态。
//! `Vec<CardData>` 与 `IndexMap<_, usize>` 保持插入顺序，按名去重的「先到先得」依赖此顺序。
//! 数据层不持有 UI 回调；调用方每次操作后用 [`CardsDb::take_changed`] 读取并清除变化标志。

use super::{
    card_id_lookup_keys, compare_by_cost_then_name, strip_set_prefix, type_upper, CardData,
    CardDataWire,
};
use crate::cards::assemble_pools::{self, AssemblePools};
use crate::cards::firestone::{self, FirestonePack};
use crate::cards::mechanics::{self, CardRecord, FactsSource, SUPPLEMENT_ACTIONS, SUPPLEMENT_TAGS};
use crate::cards::related::{self, related_data_entry_count, RelatedData, RelatedFetchError};
use crate::cards::sets::{self, ARENA_SETS_MIN_MATCHED, STANDARD_SETS_MIN_MATCHED};
use crate::cards::snapshot::{
    self, cards_snapshot_file_name, map_hsjson_cards, parse_hsjson_build,
};
use crate::clock::system_now_ms;
use crate::net::http_client::{gunzip_limited, HttpClient, HttpError, HttpRequest};
use crate::net::policy::{DEFAULT_FETCH_TIMEOUT_MS, DEFAULT_RETRY_BASE_DELAY_MS};
use crate::net::sources::DataSourceBases;
use crate::sync::lock;
use hm_core::cards_db::{
    AssembleCardPool, AssembleMode, BgCard, BgMinionPool, MechanicFacts, RelatedGroups,
};
use hm_core::rules::gen_pool::{
    card_matches_gen_pool, gen_pool_card_of, GenPoolCard, GenPoolFilter,
};
use hm_core::rules::RuleSet;
use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

mod load;

/// Verified BG tags omitted by the older trimmed snapshot, and Firestone's synergy annotations
/// that are absent from HearthstoneJSON. Apply only to the corresponding card-data build.
fn bg_mechanics_256589() -> &'static std::collections::HashMap<String, Vec<String>> {
    static TAGS: OnceLock<std::collections::HashMap<String, Vec<String>>> = OnceLock::new();
    TAGS.get_or_init(|| {
        serde_json::from_str(include_str!("../../data/bg-mechanics-256589.json"))
            .expect("bundled Battlegrounds mechanic tags are valid JSON")
    })
}
/// Build-specific annotations for the tavern pool, including facts absent from trimmed snapshots.
pub fn tavern_card(card: &CardData, build: Option<i64>) -> BgCard {
    let mut result = card.to_bg_card();
    if build == Some(256589) {
        if let Some(tags) = bg_mechanics_256589().get(&card.id) {
            for tag in tags {
                if !result.mechanic_tags.contains(tag) {
                    result.mechanic_tags.push(tag.clone());
                }
            }
        }
    }
    result
}

pub use load::{
    apply_arena_discover_pool_phased, load_cards_cache_only_phased, load_cards_phased,
    refresh_standard_sets_phased, CARDS_DOWNLOAD_MIN_RATIO,
};
use load::{
    load_assemble_pools, prune_stale_cache_versions, token_suffix_ok, StandardSetsFetchError,
    CARDS_CACHE_VERSION,
};
#[cfg(test)]
use load::{load_bundled_snapshot_at, peek_bundled_snapshot_build, read_cards_cache_body};

mod pools;
pub use pools::{
    generatable_printing, generation_restriction_waived, ARENA_GENERATION_RESTRICTED_IDS,
    GENERATION_RESTRICTED_IDS, GENERATION_RESTRICTED_MECHANICS, UNGENERATABLE_SETS,
};

mod related_queries;
pub use related_queries::{pick_newest_related, refresh_related_phased, RELATED_PARENTS_MAX};

/* ═══════════════════════ 常量 ═══════════════════════ */

/// 当前标准模式合法系列（白名单，2026 圣甲虫年 / Year of the Scarab）。
///
/// 维护：每个新扩展发布时追加其 set 码；每年三月轮换时移除退环境系列。
pub const STANDARD_SETS: [&str; 8] = [
    "CORE",                   // 当年核心系列
    "EVENT",                  // 活动/预发布卡
    "EMERALD_DREAM",          // Into the Emerald Dream（2025-03）
    "THE_LOST_CITY",          // The Lost City of Un'Goro（2025-07）
    "TIME_TRAVEL",            // Across the Timeways（2025-11）
    "CATACLYSM",              // CATACLYSM（2026-03）
    "ESCAPEFROM_VIOLET_HOLD", // Escape from Violet Hold（2026-07）
    "BE", // Reign of the Black Empire 黑暗帝国的统治（国际服 2026-10-20，国服 10-21；无轮换）
];

/// 【赛季轮换必改】Patch 37.0（2026-10-13）官方 Arena / Underground 赛季七系列白名单：
/// Reign of the Black Empire、Across the Timeways、TITANS、Showdown in the Badlands、
/// Perils in Paradise、Core、Event（10-14 真机竞技场选到的 BE / TTN / WW / VAC / TIME / CORE 卡与之吻合）。
pub const ARENA_SETS_37_0: [&str; 7] = [
    "BE",
    "TIME_TRAVEL",
    "TITANS",
    "WILD_WEST",
    "ISLAND_VACATION",
    "CORE",
    "EVENT",
];

// The 37.0 Arena rotation started at 254477. Patch 37.2 (258741) changes draft
// offering weights for Reign of the Black Empire while retaining that rotation.
const ARENA_ROTATION_37_0_BUILDS: std::ops::RangeInclusive<i64> = 254_477..=258_741;

// Blizzard removed Kith'ix from the draft pool in 37.0.2. Only the draft reference uses this rule.
const ARENA_DRAFT_BANS_37_0_2: &[&str] = &["BE_090"];

/// 发现池和磁盘缓存都可能仍是上一赛季；只有与官方轮换完全一致时才可替代内置名单。
fn arena_season_mismatch(sets: &[String]) -> Option<String> {
    let missing: Vec<&str> = ARENA_SETS_37_0
        .iter()
        .copied()
        .filter(|s| !sets.iter().any(|candidate| candidate == s))
        .collect();
    let unexpected: Vec<&str> = sets
        .iter()
        .map(String::as_str)
        .filter(|s| !ARENA_SETS_37_0.contains(s))
        .collect();
    (!missing.is_empty() || !unexpected.is_empty()).then(|| {
        format!(
            "arena sets differ from official 37.0 season: missing [{}], unexpected [{}]",
            missing.join(", "),
            unexpected.join(", ")
        )
    })
}

/// 【赛季轮换必改】哨兵基线：全部已知可收藏系列码（49 个；2026-08-15 实测导出的 48 个，
/// 2026-10-14 按 HSJSON build 255026 补 `BE`，该 build 无其它未知可收藏系列）。
pub const KNOWN_COLLECTIBLE_SETS_2026_10: [&str; 49] = [
    "ALTERAC_VALLEY",
    "BE",
    "BATTLE_OF_THE_BANDS",
    "BLACK_TEMPLE",
    "BOOMSDAY",
    "BRM",
    "CATACLYSM",
    "CORE",
    "CORE_HIDDEN",
    "DALARAN",
    "DARKMOON_FAIRE",
    "DEMON_HUNTER_INITIATE",
    "DRAGONS",
    "EMERALD_DREAM",
    "ESCAPEFROM_VIOLET_HOLD",
    "EVENT",
    "EXPERT1",
    "GANGS",
    "GILNEAS",
    "GVG",
    "HERO_SKINS",
    "ICECROWN",
    "ISLAND_VACATION",
    "KARA",
    "LEGACY",
    "LOE",
    "LOOTAPALOOZA",
    "NAXX",
    "OG",
    "PATH_OF_ARTHAS",
    "RETURN_OF_THE_LICH_KING",
    "REVENDRETH",
    "SCHOLOMANCE",
    "SPACE",
    "STORMWIND",
    "TGT",
    "THE_BARRENS",
    "THE_LOST_CITY",
    "THE_SUNKEN_CITY",
    "TIME_TRAVEL",
    "TITANS",
    "TROLL",
    "ULDUM",
    "UNGORO",
    "VANILLA",
    "WHIZBANGS_WORKSHOP",
    "WILD_WEST",
    "WONDERS",
    "YEAR_OF_THE_DRAGON",
];

/// [`PAST_SETS_258741`] 核对到的卡库 build；别的 build 上过去系列池按未知处理。只是**估计**为该 build 的卡表
/// （按 `latest/` 别名下载、或 meta 没有正文证明的缓存）也按未知处理，判据是 `CardIndex::exact_build`。
pub const PAST_SETS_BUILD: i64 = 258_741;

/// build 258741 的过去系列：Firestone 显式 Wild 系列对照 HSJSON 系列码，
/// 不含旧核心影子版本、皮肤、VANILLA 或当年标准；旧核心独占牌使用 LEGACY 版本。
/// 只供精确构建查询；不能拿未知新系列当作退环境。
pub const PAST_SETS_258741: [&str; 38] = [
    "ALTERAC_VALLEY",
    "BATTLE_OF_THE_BANDS",
    "BLACK_TEMPLE",
    "BOOMSDAY",
    "BRM",
    "DALARAN",
    "DARKMOON_FAIRE",
    "DEMON_HUNTER_INITIATE",
    "DRAGONS",
    "EXPERT1",
    "GANGS",
    "GILNEAS",
    "GVG",
    "ICECROWN",
    "ISLAND_VACATION",
    "KARA",
    "LEGACY",
    "LOE",
    "LOOTAPALOOZA",
    "NAXX",
    "OG",
    "PATH_OF_ARTHAS",
    "RETURN_OF_THE_LICH_KING",
    "REVENDRETH",
    "SCHOLOMANCE",
    "SPACE",
    "STORMWIND",
    "TGT",
    "THE_BARRENS",
    "THE_SUNKEN_CITY",
    "TITANS",
    "TROLL",
    "ULDUM",
    "UNGORO",
    "WHIZBANGS_WORKSHOP",
    "WILD_WEST",
    "WONDERS",
    "YEAR_OF_THE_DRAGON",
];

/// 未知新系列可收藏卡达到该数量才告警。
pub const ARENA_SENTINEL_MIN_NEW_SET_CARDS: usize = 20;

/// 衍生关系与 Firestone 包共用的劣化快照判据。
pub const SNAPSHOT_MIN_RATIO: f64 = 0.6;

/// 缓存元数据格式版本。
pub const CARDS_META_VERSION: i64 = 1;

const DEFAULT_CACHE_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// `/v1/latest/` 目录索引实测 8 KB；256 KB 足够。
const LATEST_INDEX_MAX_BYTES: u64 = 256 * 1024;
/// HearthstoneJSON `cards.json` 实测 zhCN ≈ 10 MB（2026-09，36 022 张；gzip 传输约 2 MB）；
/// 64 MB 是解压后的上限，留足余量。
const CARDS_JSON_MAX_BYTES: u64 = 64 * 1024 * 1024;

/* ═══════════════════════ 纯函数 ═══════════════════════ */

/// TTL 内视为新鲜；mtime 略超前 `now`（NTFS 时钟）仍算新鲜，不打网。
#[must_use]
pub fn is_card_cache_fresh(mtime_ms: i64, now_ms: i64, ttl_ms: i64) -> bool {
    if ttl_ms <= 0 {
        return false;
    }
    now_ms - mtime_ms <= ttl_ms
}

/// 冒烟模式下只在有缓存时才加载。
#[must_use]
pub fn cards_load_on_ready(smoke: bool, has_cache: bool) -> bool {
    !smoke || has_cache
}

/// 返回劣化原因文案；未劣化返回 `None`。
///
/// 调用方负责「记录原因 + 保留旧快照 + 不写盘」，不得只 warn 就继续覆盖。
#[must_use]
pub fn snapshot_regression(
    label: &str,
    next_count: usize,
    prev_count: usize,
    ratio: f64,
) -> Option<String> {
    if next_count == 0 {
        return Some(format!("{label}: empty payload (0 entries)"));
    }
    if prev_count == 0 {
        return None;
    }
    let floor = (prev_count as f64 * ratio).ceil() as usize;
    if next_count >= floor {
        return None;
    }
    Some(format!(
        "{label}: entry count collapsed {prev_count} -> {next_count} (< {}% of current snapshot); keeping existing data",
        (ratio * 100.0).round() as i64
    ))
}

/// Firestone 包的条目数口径：related 源卡条目 + 具名分组条目。
#[must_use]
pub fn firestone_pack_entry_count(pack: Option<&FirestonePack>) -> usize {
    pack.map_or(0, |p| p.related.len() + p.groups.len())
}

/// 赛季过期哨兵结论。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArenaSetsSentinelResult {
    /// `true` = 出现疑似新扩展系列，两张白名单可能已过期。
    pub degraded: bool,
    /// 达到阈值的未知系列 → 可收藏卡数。
    pub suspect_sets: IndexMap<String, usize>,
}

/// 默认已知集合：哨兵基线 ∪ 两份白名单（白名单先于基线维护时不误报）。
#[must_use]
pub fn sentinel_known_sets() -> IndexSet<String> {
    KNOWN_COLLECTIBLE_SETS_2026_10
        .iter()
        .chain(STANDARD_SETS.iter())
        .chain(ARENA_SETS_37_0.iter())
        .map(|s| (*s).to_string())
        .collect()
}

/// 赛季过期哨兵：统计已知基线外的「未知新系列」可收藏卡。
///
/// fail-open——`degraded` 仅用于警示日志 / 状态，不改变卡池行为。
pub fn arena_sets_sentinel<'a>(
    cards: impl IntoIterator<Item = &'a CardData>,
    known_sets: &IndexSet<String>,
    min_cards: usize,
) -> ArenaSetsSentinelResult {
    let mut counts: IndexMap<String, usize> = IndexMap::new();
    for c in cards {
        if !c.collectible {
            continue;
        }
        let Some(set) = c.set.as_deref().filter(|s| !s.is_empty()) else {
            continue;
        };
        if known_sets.contains(set) {
            continue;
        }
        *counts.entry(set.to_string()).or_insert(0) += 1;
    }
    let suspect_sets: IndexMap<String, usize> = counts
        .into_iter()
        .filter(|(_, n)| *n >= min_cards)
        .collect();
    ArenaSetsSentinelResult {
        degraded: !suspect_sets.is_empty(),
        suspect_sets,
    }
}

/// 卡池格式。转自 hm-core：tracker 选池与本库裁剪用同一个类型。
pub use hm_core::cards_db::CardPoolFormat;

/// 当前卡名数据的来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CardsDbSource {
    /// 还在用随包快照、后台仍在拉最新卡库。
    Bundled,
    Cache,
    Network,
}

/// 卡牌库状态机。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CardsDbStatus {
    #[default]
    Idle,
    Downloading,
    Ready,
    Error,
}

/// 最近一次 `refresh_related` 失败的结构化信息。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RelatedErrorInfo {
    pub message: String,
    pub page: Option<i64>,
    pub attempts: Option<i64>,
}

/// 搜索用预建索引条目。
#[derive(Debug, Clone)]
struct SearchEntry {
    idx: usize,
    name_lower: String,
    id_lower: String,
    type_upper: String,
    class_upper: String,
    classes_upper: Vec<String>,
    rarity_bucket: String,
}

/// 组卡器搜索过滤。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchFilter {
    pub card_class: Option<String>,
    pub rarity: Option<String>,
    pub card_type: Option<String>,
    /// `"7+"` 或十进制费用字符串。
    pub cost: Option<String>,
    /// 先按标准系列过滤，再排序和截断；默认保留所有系列。
    pub standard_only: bool,
    /// 明确选择狂野时应用当前的狂野构筑禁牌。
    pub wild_only: bool,
    /// 备牌编辑时在排序/截断前套共享候选规则。
    pub sideboard_owner: Option<i64>,
}

#[derive(Debug, Clone, Default)]
struct PoolState {
    last_error: Option<String>,
}

/// 生成池缓存条目：确定在池里的卡，与补充事实未知、拿不准在不在池里的卡名数。
#[derive(Debug, Clone, Default)]
struct GenPoolEntry {
    ids: Vec<String>,
    unknown: usize,
}

/// 卡牌库。
#[derive(Debug)]
pub struct CardsDb {
    /// 卡表与各索引（`Arc` 共享——只读快照 [`CardsDb::snapshot_copy`] 与工作库共用
    /// 同一份，不再常驻两份、也不再为了建快照从磁盘缓存重读一遍）。整份换新、永不就地改。
    index: std::sync::Arc<CardIndex>,

    pub status: CardsDbStatus,
    pub locale: String,
    /// 最近一次卡表下载失败的类别与原文（[`CardsDownloadError`]）。
    pub error: Option<hm_contract::types::HostErrorVM>,
    /// 卡库下载成功但写盘失败：内存已可用，只记状态供状态页。
    pub persist_error: Option<String>,
    /// `refresh_related` 抓取成功但写盘失败。
    pub related_persist_error: Option<String>,
    /// 当前内存数据的来源。
    pub source: Option<CardsDbSource>,
    /// 当前内存数据对应的 HearthstoneJSON build 号。
    pub build: Option<i64>,
    /// 补充事实来自哪个审阅过的 build：卡表就是它，或按记录比对从它继承（逐卡结果见
    /// [`hm_core::CardsDb::mechanic_facts`]）；`None` 时整张卡表的补充事实未知。
    pub facts_build: Option<i64>,
    /// 最近一次 build 探测到的线上 build；探测失败（离线）时缺省。
    pub latest_build: Option<i64>,
    /// 最近一次 `refresh_related` 失败的结构化信息。
    pub last_related_error: Option<RelatedErrorInfo>,

    /// 当前内存索引对应的 locale；`None` 表示尚无数据。
    loaded_locale: Option<String>,
    card_validator: Option<CardsValidator>,
    changed: bool,
    /// 内容修订与下载状态分开；304、错误和进度变化不能使查询快照失效。
    pub(super) content_revision: u64,

    cache_dir: PathBuf,
    bundled_dir: Option<PathBuf>,
    fetch_timeout: Duration,
    cache_ttl_ms: i64,
    download_max_attempts: u32,
    download_retry_base_delay: Duration,
    /// 卡表 / build 目录的基址（`cloud-endpoints.json` 的 `cardsApiBase` 镜像）。
    sources: DataSourceBases,

    related: RelatedData,
    /// 衍生卡 dbfId → 所有会产生它的母卡 dbfId（由 children 推导）。
    related_reverse: IndexMap<i64, Vec<i64>>,

    firestone_related: IndexMap<String, Vec<String>>,
    firestone_parents: IndexMap<String, Vec<String>>,
    dark_gifts: IndexSet<String>,
    firestone_groups: IndexMap<String, Vec<String>>,
    pub firestone_version: Option<String>,
    pub firestone_related_count: usize,
    /// 拼装牌的观测统计（随包快照，`card-support-questions.md` Q3）。
    assemble_pools: AssemblePools,

    derived_standard: Option<IndexSet<String>>,
    derived_arena: Option<IndexSet<String>>,
    standard_sets_state: PoolState,
    arena_sets_state: PoolState,
    /// 标准系列上次派生时的 build（与竞技场派生分开记，互不冒签）。
    standard_sets_build: Option<i64>,
    /// 竞技场系列上次派生时的 build（只记录，不做跳过判据）。
    arena_sets_build: Option<i64>,

    secret_pool: Mutex<IndexMap<String, Vec<String>>>,
    gen_pool_cache: Mutex<IndexMap<String, GenPoolEntry>>,
    /// [`hm_core::CardsDb::bg_minions_by_tier`] 的缓存。
    ///
    /// 存的是**成品 `Arc`** 而不是下标：调用方（`BgOps::bg_pool_vm`）按 `Arc::ptr_eq`
    /// 判缓存命中，每次返回新 `Arc` 等于缓存永不命中。只有 [`CardsDb::index`]
    /// （卡库重载）才会把它清空换新。
    bg_minions_cache: Mutex<Option<BgMinionPool>>,
}

/// [`CardsDb::new`] 的可选参数。
#[derive(Debug, Clone)]
pub struct CardsDbOptions {
    pub fetch_timeout: Duration,
    pub cache_ttl_ms: i64,
    pub download_max_attempts: u32,
    pub download_retry_base_delay: Duration,
    /// 随包卡库快照所在目录（打包后为 `<appPath>/data`）。
    pub bundled_dir: Option<PathBuf>,
    /// 数据源基址：卡表与 build 目录走 `sources.cards_api`，缺省即 HearthstoneJSON。
    pub sources: DataSourceBases,
}

impl Default for CardsDbOptions {
    fn default() -> Self {
        Self {
            fetch_timeout: Duration::from_millis(DEFAULT_FETCH_TIMEOUT_MS),
            cache_ttl_ms: DEFAULT_CACHE_TTL_MS,
            download_max_attempts: 3,
            download_retry_base_delay: Duration::from_millis(DEFAULT_RETRY_BASE_DELAY_MS),
            bundled_dir: None,
            sources: DataSourceBases::default(),
        }
    }
}

impl CardsDb {
    /// 建库。构造时会读一次 `card-sets-v1.json`（离线启动直接吃上次派生结果）。
    #[must_use]
    pub fn new(cache_dir: impl Into<PathBuf>, opts: CardsDbOptions) -> Self {
        let assemble_pools = opts
            .bundled_dir
            .as_deref()
            .map(load_assemble_pools)
            .unwrap_or_default();
        let mut db = Self {
            index: std::sync::Arc::new(CardIndex::default()),
            status: CardsDbStatus::Idle,
            locale: "zhCN".into(),
            error: None,
            persist_error: None,
            related_persist_error: None,
            source: None,
            build: None,
            facts_build: None,
            latest_build: None,
            last_related_error: None,
            loaded_locale: None,
            card_validator: None,
            changed: false,
            content_revision: 0,
            cache_dir: cache_dir.into(),
            bundled_dir: opts.bundled_dir,
            fetch_timeout: opts.fetch_timeout,
            cache_ttl_ms: opts.cache_ttl_ms.max(0),
            download_max_attempts: opts.download_max_attempts,
            download_retry_base_delay: opts.download_retry_base_delay,
            sources: opts.sources,
            related: RelatedData::default(),
            related_reverse: IndexMap::new(),
            firestone_related: IndexMap::new(),
            firestone_parents: IndexMap::new(),
            dark_gifts: IndexSet::new(),
            firestone_groups: IndexMap::new(),
            firestone_version: None,
            firestone_related_count: 0,
            assemble_pools,
            derived_standard: None,
            derived_arena: None,
            standard_sets_state: PoolState::default(),
            arena_sets_state: PoolState::default(),
            standard_sets_build: None,
            arena_sets_build: None,
            secret_pool: Mutex::new(IndexMap::new()),
            gen_pool_cache: Mutex::new(IndexMap::new()),
            bg_minions_cache: Mutex::new(None),
        };
        db.load_card_sets_cache();
        db
    }

    /// 只读快照：卡表与索引按 `Arc` 共享，其余（衍生关系 / Firestone 包 / 系列派生 /
    /// 状态）复制一份，池缓存从空开始。旧口径是从磁盘缓存重建——常驻两份卡库（每份约 80 MB），
    /// 而缓存落盘失败时 Tracker 用旧库、界面用新库。
    #[must_use]
    pub fn snapshot_copy(&self) -> Self {
        Self {
            index: std::sync::Arc::clone(&self.index),
            status: self.status,
            // 加载目标可以先变；内容语言只随索引安装改变。
            locale: self.loaded_locale.as_ref().unwrap_or(&self.locale).clone(),
            error: self.error.clone(),
            persist_error: self.persist_error.clone(),
            related_persist_error: self.related_persist_error.clone(),
            source: self.source,
            build: self.build,
            facts_build: self.facts_build,
            latest_build: self.latest_build,
            last_related_error: self.last_related_error.clone(),
            loaded_locale: self.loaded_locale.clone(),
            card_validator: self.card_validator.clone(),
            changed: false,
            content_revision: self.content_revision,
            cache_dir: self.cache_dir.clone(),
            bundled_dir: self.bundled_dir.clone(),
            fetch_timeout: self.fetch_timeout,
            cache_ttl_ms: self.cache_ttl_ms,
            download_max_attempts: self.download_max_attempts,
            download_retry_base_delay: self.download_retry_base_delay,
            sources: self.sources.clone(),
            related: self.related.clone(),
            related_reverse: self.related_reverse.clone(),
            firestone_related: self.firestone_related.clone(),
            firestone_parents: self.firestone_parents.clone(),
            dark_gifts: self.dark_gifts.clone(),
            firestone_groups: self.firestone_groups.clone(),
            firestone_version: self.firestone_version.clone(),
            firestone_related_count: self.firestone_related_count,
            assemble_pools: self.assemble_pools.clone(),
            derived_standard: self.derived_standard.clone(),
            derived_arena: self.derived_arena.clone(),
            standard_sets_state: self.standard_sets_state.clone(),
            arena_sets_state: self.arena_sets_state.clone(),
            standard_sets_build: self.standard_sets_build,
            arena_sets_build: self.arena_sets_build,
            secret_pool: Mutex::new(IndexMap::new()),
            gen_pool_cache: Mutex::new(IndexMap::new()),
            bg_minions_cache: Mutex::new(None),
        }
    }

    /// 两个库是否共用同一份卡表，供测试检查。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn shares_index_with(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.index, &other.index)
    }

    /// 语言码归一。
    #[must_use]
    pub fn locale_of(lang: &str) -> &'static str {
        hm_contract::types::Lang::from_tag(lang).card_locale()
    }

    /// 读一次「自上次调用以来是否有变化」并清零。
    pub fn take_changed(&mut self) -> bool {
        std::mem::replace(&mut self.changed, false)
    }

    /// 当前卡数。
    #[must_use]
    pub fn count(&self) -> usize {
        self.index.cards.len()
    }

    fn mark_changed(&mut self) {
        self.changed = true;
    }

    fn mark_content_changed(&mut self) {
        self.content_revision += 1;
        self.mark_changed();
    }

    /* ---------------- 路径 ---------------- */

    fn cache_path(&self, locale: &str) -> PathBuf {
        self.cache_dir
            .join(format!("cards-{locale}-v{CARDS_CACHE_VERSION}.json"))
    }

    fn meta_path(&self, locale: &str) -> PathBuf {
        self.cache_dir
            .join(format!("cards-{locale}-v{CARDS_CACHE_VERSION}.meta.json"))
    }

    fn card_sets_path(&self) -> PathBuf {
        self.cache_dir.join("card-sets-v1.json")
    }

    /// 该语言是否已有当前版本的本地缓存。看本地路径时删掉同语言旧版本。
    #[must_use]
    pub fn has_cache(&self, locale: &str) -> bool {
        prune_stale_cache_versions(&self.cache_dir, locale);
        self.cache_path(locale).exists()
    }

    /* ---------------- 加载 ---------------- */

    /* ---------------- 索引 ---------------- */

    /// 测试注入卡表时整表重建索引（生产的分段加载直接调 `CardIndex::build`，磁盘形态 [`CardDataWire`]
    /// 在那里转成内存形态 [`CardData`]）。
    #[cfg(any(test, feature = "test-support"))]
    fn index(&mut self, raw: Vec<CardDataWire>, facts: &FactsSource) {
        self.card_validator = None;
        let locale = self.loaded_locale.clone();
        let index = CardIndex::build(raw, facts);
        self.facts_build = index.facts_build;
        self.index = std::sync::Arc::new(index);
        self.clear_pool_caches();
        self.loaded_locale = locale;
        self.mark_content_changed();
    }

    /* ---------------- 查询 ---------------- */

    /// 精确 id 查询。
    #[must_use]
    pub fn get(&self, card_id: &str) -> Option<&CardData> {
        self.index
            .by_id
            .get(card_id)
            .map(|idx| &self.index.cards[*idx])
    }

    /// Match the same printing across the two Core prefix spellings in card data.
    #[must_use]
    pub fn get_by_printing(&self, card_id: &str) -> Option<&CardData> {
        self.get(card_id).or_else(|| {
            super::core_printing_spellings(card_id)?
                .iter()
                .filter(|spelling| spelling.as_str() != card_id)
                .find_map(|spelling| self.get(spelling))
        })
    }

    /// 精确 id 优先，再试剥 `CORE_` / `VAN_` 与复刻前缀。
    #[must_use]
    pub fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        if card_id.is_empty() {
            return None;
        }
        self.get_by_printing(card_id).or_else(|| {
            card_id_lookup_keys(card_id)
                .iter()
                .skip(1)
                .find_map(|key| self.get_by_printing(key))
        })
    }

    /// 按 dbfId 查询。
    #[must_use]
    pub fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        self.index
            .by_dbf
            .get(&dbf_id)
            .map(|idx| &self.index.cards[*idx])
    }

    /// 卡牌职业。
    #[must_use]
    pub fn class_of(&self, card_id: &str) -> Option<String> {
        self.get_by_alias(card_id)
            .and_then(|c| c.card_class.clone())
    }

    /// 可收藏卡按名称 / id 子串搜索，最多 `limit` 条。
    #[must_use]
    pub fn search_collectible(
        &self,
        query: &str,
        limit: usize,
        filter: &SearchFilter,
    ) -> Vec<&CardData> {
        let owner = match filter.sideboard_owner {
            Some(id) => match self.get_by_dbf(id) {
                Some(card) => Some(self.builder_card(card)),
                None => return Vec::new(),
            },
            None => None,
        };
        let ignores_class = owner.as_ref().is_some_and(|c| {
            hm_contract::deck_rules::sideboard_kind(c)
                == Some(hm_contract::deck_rules::SideboardKind::King)
        });
        let q = query.trim().to_lowercase();
        let klass = filter
            .card_class
            .as_deref()
            .unwrap_or("")
            .to_ascii_uppercase();
        let rarity = filter.rarity.as_deref().unwrap_or("").to_ascii_uppercase();
        let ty = filter
            .card_type
            .as_deref()
            .unwrap_or("")
            .to_ascii_uppercase();
        let cost = filter.cost.as_deref().unwrap_or("");
        if q.chars().count() < 2 && klass.is_empty() {
            return Vec::new();
        }
        let standard_sets = filter.standard_only.then(|| self.standard_sets());
        let mut out: Vec<&CardData> = Vec::new();
        for e in &self.index.search_index {
            let c = &self.index.cards[e.idx];
            if standard_sets
                .as_ref()
                .is_some_and(|sets| c.set.as_ref().is_none_or(|set| !sets.contains(set)))
            {
                continue;
            }
            if filter.wild_only && hm_contract::deck_rules::is_wild_deck_banned(c.dbf_id) {
                continue;
            }
            if !klass.is_empty() && !ignores_class {
                if e.classes_upper.is_empty() {
                    if e.class_upper != klass && e.class_upper != "NEUTRAL" {
                        continue;
                    }
                } else if !e.classes_upper.contains(&klass) {
                    continue;
                }
            }
            if !rarity.is_empty() && e.rarity_bucket != rarity {
                continue;
            }
            if !ty.is_empty() && e.type_upper != ty {
                continue;
            }
            if cost == "7+" {
                if c.cost < 7 {
                    continue;
                }
            } else if !cost.is_empty() {
                // 非数字或小数费用都不能匹配整数费用，
                // 解析不出 i64 时跳过该候选。
                match cost.parse::<i64>() {
                    Ok(want) if c.cost == want => {}
                    _ => continue,
                }
            }
            if q.chars().count() >= 2 && !e.name_lower.contains(&q) && !e.id_lower.contains(&q) {
                continue;
            }
            let sideboard_format = if filter.standard_only {
                hm_contract::deck_rules::BUILDER_FORMAT_STANDARD
            } else if filter.wild_only {
                hm_contract::deck_rules::BUILDER_FORMAT_WILD
            } else {
                hm_contract::deck_rules::BUILDER_FORMAT_ANY
            };
            if owner.as_ref().is_some_and(|owner| {
                hm_contract::deck_rules::sideboard_candidate(
                    owner,
                    &self.builder_card(c),
                    &klass,
                    sideboard_format,
                )
                .is_err()
            }) {
                continue;
            }
            out.push(c);
        }
        out.sort_by(|a, b| compare_by_cost_then_name(a, b));
        out.truncate(limit);
        out
    }

    pub fn builder_card(&self, c: &CardData) -> hm_contract::deck_rules::DraftCard {
        let r = c.rune_cost.unwrap_or_default();
        hm_contract::deck_rules::DraftCard {
            construction: self.construction_of(c.dbf_id),
            card_type: c.card_type.clone(),
            rune_cost: Some(hm_contract::types::DeckRunes {
                blood: r.blood,
                frost: r.frost,
                unholy: r.unholy,
            }),
            deck_eligible: Some(c.is_deck_eligible()),
            standard_legal: self.standard_legality(c.set.as_deref()),
            card_id: c.id.clone(),
            name: c.name.clone(),
            cost: c.cost,
            dbf_id: c.dbf_id,
            count: 1,
            card_class: c.card_class.clone(),
            rarity: c.rarity.clone(),
            classes: c.classes.clone(),
        }
    }

    /* ---------------- 标准 / 竞技场卡池 ---------------- */

    /// 当前标准合法系列。派生失败时返回内置常量。
    #[must_use]
    pub fn standard_sets(&self) -> IndexSet<String> {
        self.derived_standard
            .clone()
            .unwrap_or_else(|| STANDARD_SETS.iter().map(|s| (*s).to_string()).collect())
    }

    /// 某系列是否在标准。
    #[must_use]
    pub fn is_standard_set_opt(&self, set: Option<&str>) -> bool {
        set.is_some_and(|s| !s.is_empty() && self.standard_sets().contains(s))
    }

    /// 组卡校验只使用与当前卡库版本相符的派生卡池；内置兜底不作确定合法性结论。
    #[must_use]
    pub fn standard_legality(&self, set: Option<&str>) -> Option<bool> {
        let set = set.filter(|s| !s.is_empty())?;
        let sets = self.derived_standard.as_ref()?;
        self.has_standard_legality().then(|| sets.contains(set))
    }

    pub(super) fn has_standard_legality(&self) -> bool {
        self.derived_standard.is_some()
            && self.build.is_some()
            && self.standard_sets_build == self.build
            && self.standard_sets_state.last_error.is_none()
    }

    /// 当前竞技场赛季系列（由已抓取的发现池反推；失败回落 [`ARENA_SETS_37_0`]）。
    #[must_use]
    pub fn arena_sets(&self) -> IndexSet<String> {
        self.derived_arena
            .clone()
            .unwrap_or_else(|| ARENA_SETS_37_0.iter().map(|s| (*s).to_string()).collect())
    }

    /// 某系列是否在本赛季竞技场。
    #[must_use]
    pub fn is_arena_set_opt(&self, set: Option<&str>) -> bool {
        set.is_some_and(|s| !s.is_empty() && self.arena_sets().contains(s))
    }

    pub(crate) fn arena_draft_reference_excludes(&self, card_id: &str) -> bool {
        // Cloud statistics may mix Core_ spellings or share a draft sample
        // across printings. Resolve the exact printing, without set fallback.
        let printing = self
            .get_by_printing(card_id)
            .or_else(|| self.get(&card_id.to_ascii_uppercase()));
        if printing.is_some_and(|card| card.set.as_deref() == Some("CORE_HIDDEN")) {
            return true;
        }
        self.build
            .is_some_and(|build| build >= 256_589 && ARENA_ROTATION_37_0_BUILDS.contains(&build))
            && ARENA_DRAFT_BANS_37_0_2.contains(&strip_set_prefix(card_id))
    }

    /// 卡牌库加载后的赛季哨兵结论（供协调层挂状态 / 徽标）。
    #[must_use]
    pub fn arena_sets_status(&self) -> ArenaSetsSentinelResult {
        self.index.arena_sentinel.clone()
    }

    /// 用已抓取的 Firestone 竞技场发现池反推本赛季系列（不额外走网络）。
    /// 返回是否改变了生效集合。
    pub fn apply_arena_discover_pool(&mut self, card_ids: &[String]) -> bool {
        let cell = ExclusiveCardsDb(std::cell::RefCell::new(self));
        apply_arena_discover_pool_phased(&cell, card_ids)
    }

    /// 云端拼装观测覆盖随包快照：`countedThrough` 比手头新才换那一份。
    pub fn apply_assemble_cloud(
        &mut self,
        files: &IndexMap<String, std::sync::Arc<Value>>,
    ) -> bool {
        let mut changed = false;
        for (mode, raw) in files {
            changed |= self.assemble_pools.apply_cloud_file(mode, raw);
        }
        if changed {
            self.mark_content_changed();
        }
        changed
    }

    fn commit_arena_discover_pool(&mut self, card_ids: &[String]) -> (bool, Option<CardSetsWrite>) {
        let sets_of: Vec<Option<String>> = card_ids
            .iter()
            .map(|id| self.get_by_alias(id).and_then(|c| c.set.clone()))
            .collect();
        let result = sets::derive_sets_from(sets_of, |s| s.clone(), ARENA_SETS_MIN_MATCHED);
        match result {
            sets::CardSetsDeriveResult::Rejected { reason } => {
                self.arena_sets_state.last_error = Some(reason);
                (false, None)
            }
            sets::CardSetsDeriveResult::Ok { sets } => {
                if let Some(reason) = arena_season_mismatch(&sets) {
                    self.arena_sets_state.last_error = Some(reason);
                    // 落盘时移除被拒收的旧缓存；保留标准卡池和已验证的竞技场卡池。
                    return (
                        false,
                        Some(self.stage_card_sets_cache(sets::CardSetsPool::Arena)),
                    );
                }
                let next: IndexSet<String> = sets.into_iter().collect();
                let changed = self.derived_arena.as_ref() != Some(&next);
                self.derived_arena = Some(next);
                self.arena_sets_state.last_error = None;
                if changed {
                    self.clear_pool_caches();
                    self.mark_content_changed();
                }
                (
                    changed,
                    Some(self.stage_card_sets_cache(sets::CardSetsPool::Arena)),
                )
            }
        }
    }

    /// 从官网卡牌库 `?set=standard` 派生当前标准系列。
    ///
    /// `build` 未变且已有派生结果时直接跳过——一次轮换只值得拉一遍。
    /// 共享库走 [`refresh_standard_sets_phased`]（出网不持锁）。
    pub fn refresh_standard_sets(&mut self, http: &dyn HttpClient, force: bool) -> bool {
        let cell = ExclusiveCardsDb(std::cell::RefCell::new(self));
        refresh_standard_sets_phased(&cell, http, force)
    }

    /// 标准系列刷新的 plan 段：该跳过时 `None`，否则给出抓取用的超时与重试间隔。
    fn standard_sets_plan(&self, force: bool) -> Option<(Duration, Duration)> {
        if self.index.cards.is_empty() {
            return None;
        }
        if !force
            && self.derived_standard.is_some()
            && self.build.is_some()
            && self.standard_sets_build == self.build
        {
            return None;
        }
        Some((self.fetch_timeout, self.download_retry_base_delay))
    }

    /// 标准系列刷新的 commit 段：更新派生集合并准备锁外缓存写入。
    fn commit_standard_sets(
        &mut self,
        fetched: Result<Vec<i64>, StandardSetsFetchError>,
    ) -> (bool, Option<CardSetsWrite>) {
        let dbf_ids = match fetched {
            Ok(ids) => ids,
            Err(err) => {
                self.standard_sets_state.last_error = Some(err.to_string());
                return (false, None);
            }
        };
        let sets_of: Vec<Option<String>> = dbf_ids
            .iter()
            .map(|id| self.get_by_dbf(*id).and_then(|c| c.set.clone()))
            .collect();
        let result = sets::derive_sets_from(sets_of, |s| s.clone(), STANDARD_SETS_MIN_MATCHED);
        match result {
            sets::CardSetsDeriveResult::Rejected { reason } => {
                self.standard_sets_state.last_error = Some(reason);
                (false, None)
            }
            sets::CardSetsDeriveResult::Ok { sets } => {
                let next: IndexSet<String> = sets.into_iter().collect();
                let changed = self.derived_standard.as_ref() != Some(&next);
                self.derived_standard = Some(next);
                self.standard_sets_state.last_error = None;
                if changed {
                    self.clear_pool_caches();
                    self.mark_content_changed();
                }
                (
                    changed,
                    Some(self.stage_card_sets_cache(sets::CardSetsPool::Standard)),
                )
            }
        }
    }

    /* ---------------- 衍生关系 ---------------- */
}

impl CardsDb {
    /// 当前战棋随从池：仅 `bgPool` 为真**且** `techLevel` 有值的随从，按酒馆等级分组，
    /// 组内 `cost → compare_card_name(name)`。
    ///
    /// 返回的 [`BgMinionPool`] 是缓存里的那一个 `Arc`，调用方可用
    /// [`std::sync::Arc::ptr_eq`] 判断缓存身份。缓存只在
    /// [`CardsDb::index`]（卡库重载）时失效，因此同一份卡表上连续调用恒返回同一指针。
    #[must_use]
    pub fn bg_minions_by_tier(&self) -> BgMinionPool {
        if let Some(hit) = lock(&self.bg_minions_cache).as_ref() {
            return BgMinionPool::clone(hit);
        }
        let mut idx_buckets: IndexMap<i64, Vec<usize>> = IndexMap::new();
        for (idx, c) in self.index.cards.iter().enumerate() {
            if !c.bg_pool {
                continue;
            }
            let Some(tier) = c.tech_level else {
                continue;
            };
            idx_buckets.entry(tier).or_default().push(idx);
        }
        let mut buckets: IndexMap<i64, Vec<BgCard>> = IndexMap::new();
        for (tier, mut idxs) in idx_buckets {
            idxs.sort_by(|a, b| {
                compare_by_cost_then_name(&self.index.cards[*a], &self.index.cards[*b])
            });
            buckets.insert(
                tier,
                idxs.iter()
                    .map(|i| tavern_card(&self.index.cards[*i], self.build))
                    .collect(),
            );
        }
        let pool: BgMinionPool = std::sync::Arc::new(buckets);
        // 竞态下另一个线程可能已经填好；沿用已存的那份，保住 `Arc` 身份的唯一性。
        BgMinionPool::clone(lock(&self.bg_minions_cache).get_or_insert(pool))
    }
    /// 牌池是否「看起来是黑暗馈赠」。
    #[must_use]
    pub fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool {
        if self.dark_gifts.is_empty() {
            return false;
        }
        firestone::dark_gift_pool_hit(ids, |id| self.is_dark_gift_id(id))
    }
}

/* ═══════════════════════ hm_core::CardsDb 实现 ═══════════════════════ */

impl hm_core::CardsDb for CardsDb {
    /* 下面的转发都调到**同名固有方法**上（固有方法优先于 trait 方法解析），
    不会自递归。 */

    fn get(&self, card_id: &str) -> Option<&CardData> {
        self.get(card_id)
    }

    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        self.get_by_alias(card_id)
    }

    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        self.get_by_dbf(dbf_id)
    }

    /// 衍生关系组，包含父卡与衍生卡列表。
    fn related_groups_of(&self, card_id: &str) -> RelatedGroups {
        self.related_groups(card_id)
    }

    /// 某职业的全部可收藏奥秘。
    ///
    /// 同名多版本这里走「先到先得」：规则表（`SECRET_TRIGGERS`）不在 trait 的入参里，
    /// 需要加权的调用方用 [`CardsDb::secrets_of_class_ruled`]，两者共用同一份缓存。
    fn secrets_of_class(
        &self,
        class: &str,
        format: hm_core::cards_db::CardPoolFormat,
    ) -> Vec<CardData> {
        self.secrets_of_class_with(class, format, |_| false)
    }

    /// 生成 / 发现池（直通 [`CardsDb::collectible_pool_filtered`]）。
    fn collectible_pool(
        &self,
        filter: &GenPoolFilter,
        format: hm_core::cards_db::CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        self.collectible_pool_filtered(filter, format, klass)
    }

    fn collectible_pool_unknown(
        &self,
        filter: &GenPoolFilter,
        format: hm_core::cards_db::CardPoolFormat,
        klass: Option<&str>,
    ) -> usize {
        self.generation_pool(filter, format, klass, false).unknown
    }

    fn past_pool(&self, filter: &GenPoolFilter, klass: Option<&str>) -> Option<Vec<CardData>> {
        // 只认卡表**确定**就是 [`PAST_SETS_BUILD`]（`CardIndex::exact_build`：随包快照 /
        // 按 build 目录下载 / meta 证明正文），不看 [`CardsDb::build`]——按 `latest/` 别名下载的卡表 `build`
        // 只是保守估计，恰好等于已核实的版本也不能证明系列成员符合该版名单。混用会使候选池缺牌
        // 或多牌；继承只证明记录相同的那些牌的事实，不证明整张卡表的系列成员与该 build 一致。
        // 拿不准就不给。
        if self.index.exact_build != Some(PAST_SETS_BUILD) {
            return None;
        }
        let entry = self.generation_pool(filter, CardPoolFormat::Wild, klass, true);
        (entry.unknown == 0).then(|| self.cards_of(&entry.ids))
    }

    fn assemble_card_pool(
        &self,
        card_id: &str,
        mode: AssembleMode,
        class: Option<&str>,
    ) -> Option<AssembleCardPool> {
        self.assemble_pools.pool(card_id, mode, class).cloned()
    }

    fn highlight_tags(&self, card_id: &str) -> Option<&[String]> {
        let card = self
            .index
            .by_id
            .get(card_id)
            .and_then(|i| self.index.cards.get(*i))?;
        super::highlight_tags::tags(card, self.index.exact_build)
    }

    fn mechanic_facts(&self, card_id: &str) -> MechanicFacts {
        self.index
            .by_id
            .get(card_id)
            .and_then(|idx| self.index.facts.get(*idx))
            .copied()
            .unwrap_or(MechanicFacts::Unknown)
    }

    fn class_of(&self, card_id: &str) -> Option<String> {
        self.class_of(card_id)
    }

    fn is_dark_gift(&self, card_id: &str) -> bool {
        self.is_dark_gift_id(card_id)
    }

    fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool {
        self.pool_looks_like_dark_gifts(ids)
    }

    /// 这**一组**候选属于哪个 Firestone 具名池。
    fn special_pool_key(&self, ids: &[&str]) -> Option<String> {
        self.special_pool_key_of(ids)
    }

    fn is_standard_set(&self, set: &str) -> bool {
        self.is_standard_set_opt(Some(set))
    }

    /// 已核实的卡库版本使用官方轮换。拒收的观察数据不影响这份轮换；未知版本仍要看派生状态和哨兵。
    fn arena_set_legality(&self, set: &str) -> Option<bool> {
        let verified_rotation = self
            .build
            .is_some_and(|build| ARENA_ROTATION_37_0_BUILDS.contains(&build));
        if self.index.cards.is_empty()
            || self.index.arena_sentinel.degraded
            || (self.arena_sets_state.last_error.is_some() && !verified_rotation)
        {
            return None;
        }
        Some(self.is_arena_set_opt(Some(set)))
    }

    fn arena_set_legality_at_build(&self, set: &str, game_build: Option<i64>) -> Option<bool> {
        let catalog_build = self.build?;
        let game_build = game_build.unwrap_or(catalog_build);
        if !ARENA_ROTATION_37_0_BUILDS.contains(&catalog_build)
            || !ARENA_ROTATION_37_0_BUILDS.contains(&game_build)
            || game_build > catalog_build
        {
            return None;
        }
        self.arena_set_legality(set)
    }

    /* `name_of` 用 trait 的默认实现（别名查表取名，查不到回落 cardId）。 */

    fn bg_minions_by_tier(&self) -> BgMinionPool {
        self.bg_minions_by_tier()
    }
}

/* ═══════════════════════ 内部类型与工具 ═══════════════════════ */

/* ═══════════════════════ 分段加载 ═══════════════════════ */

/// 分段操作要借用卡库的那把「锁」。
///
/// `load` / `refresh_standard_sets` / `refresh_related` 以前整段在 `RwLock` 写锁内跑，
/// 探测 + 下载最长 8 s + 3×15 s，期间广播 / `get-state` / 组卡器搜索全部排队。
/// 现在拆成 **plan（锁内、纯内存）→ fetch（无锁：磁盘读 / 出网 / 建索引）→ commit（锁内、字段交换）**，
/// 每一次 [`CardsDbAccess::with_db`] 都只持锁做内存操作。
///
/// 独占借用走 [`ExclusiveCardsDb`]（`CardsDb::load` 等便捷入口），共享库走
/// [`CardsService`](crate::cards::service::CardsService) 内部的 `Mutex`（内容有变时同一段锁内发布只读快照）。
pub trait CardsDbAccess {
    /// 在锁内对卡库做一次**纯内存**操作。
    fn with_db<R>(&self, f: impl FnOnce(&mut CardsDb) -> R) -> R;
}

/// `&mut CardsDb` 的「锁」：独占借用下分段流程与整段执行等价。
#[derive(Debug)]
pub struct ExclusiveCardsDb<'a>(pub std::cell::RefCell<&'a mut CardsDb>);

impl CardsDbAccess for ExclusiveCardsDb<'_> {
    fn with_db<R>(&self, f: impl FnOnce(&mut CardsDb) -> R) -> R {
        let mut guard = self.0.borrow_mut();
        f(&mut guard)
    }
}

/// 一次加载在锁外要用到的全部配置（[`CardsDb::begin_load`] 取出）。
#[derive(Debug, Clone)]
struct CardsLoadPlan {
    locale: String,
    cache: PathBuf,
    meta: PathBuf,
    bundled_dir: Option<PathBuf>,
    fetch_timeout: Duration,
    cache_ttl_ms: i64,
    download_max_attempts: u32,
    download_retry_base_delay: Duration,
    sources: DataSourceBases,
    validator: Option<CardsValidator>,
}

/// 锁外读到的本地数据（v7 缓存 → 随包快照，先到先得；随包 build 更高时随包胜出）。
#[derive(Debug)]
struct LocalCardsRead {
    source: CardsDbSource,
    build: Option<i64>,
    /// 补充事实的来源：随包快照就是它的 build；缓存要 meta 证明正文就是 build，或记着与
    /// 这份正文对得上的继承比对。
    facts: FactsSource,
    /// 随包快照顶替了 build 更旧的用户缓存：装上后立即落成用户缓存。
    supersedes_cache: bool,
    /// 卡表本体（磁盘形态）。
    cards: Vec<CardDataWire>,
    validator: Option<CardsValidator>,
}

/// 卡表下载失败：状态页按 [`CardsDownloadError::host_error`] 的类别写短因，原文进悬停提示。
#[derive(Debug, thiserror::Error)]
enum CardsDownloadError {
    #[error(transparent)]
    Http(#[from] HttpError),
    /// 数据源回了 304，本地却没有与之对应的卡表。
    #[error("HTTP 304 without matching cached cards")]
    NotModifiedWithoutCache,
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Payload(#[from] snapshot::CardsPayloadError),
    /// 条数劣化闸门拒收（[`snapshot_regression`] 的原因）。
    #[error("{0}")]
    Regression(String),
}

impl CardsDownloadError {
    fn host_error(&self) -> hm_contract::types::HostErrorVM {
        let kind = match self {
            Self::Http(e) => e.err_kind(),
            _ => hm_core::err_kind::ErrKind::Other,
        };
        hm_contract::types::HostErrorVM {
            kind,
            detail: self.to_string(),
        }
    }
}

/// 缓存卡表连同它的 meta（[`read_cards_cache_body`] 的口径）。
#[derive(Debug)]
struct CachedCards {
    cards: Vec<CardDataWire>,
    build: Option<i64>,
    /// 补充事实的来源：meta 证明正文就是审阅过的 `build`，或记着与这份正文对得上的继承比对；
    /// 否则未知。
    facts: FactsSource,
    validator: Option<CardsValidator>,
}

/// 在锁外建好的整份索引（[`CardsDb::install_index`] 在锁内一次换上）。
#[derive(Debug, Default)]
struct CardIndex {
    cards: Vec<CardData>,
    /// 逐卡的补充事实来源（与 `cards` 同下标）。
    facts: Vec<MechanicFacts>,
    /// 补充事实来自哪个审阅过的 build（[`CardsDb::facts_build`]）。
    facts_build: Option<i64>,
    /// 卡表**确定**就是哪个审阅过的 build（随包快照、按 build 目录下载、meta 证明正文，即补充事实
    /// 来源是 `FactsSource::Exact`）。按 `latest/` 别名下载、`build` 只是保守估计的卡表，以及继承与
    /// 未知事实的卡表都是 `None`——`facts_build` 在继承时也写成审阅 build，分不出两者，过去系列池只认这里。
    /// 随 `index` 的 `Arc` 进只读快照（[`CardsDb::snapshot_copy`]）。
    exact_build: Option<i64>,
    by_id: IndexMap<String, usize>,
    by_dbf: IndexMap<i64, usize>,
    token_by_base: IndexMap<String, Vec<usize>>,
    search_index: Vec<SearchEntry>,
    arena_sentinel: ArenaSetsSentinelResult,
}

impl CardIndex {
    fn build(mut raw: Vec<CardDataWire>, source: &FactsSource) -> Self {
        let (facts_build, states) = mechanics::apply(&mut raw, source);
        let exact_build = match source {
            FactsSource::Exact(build) => Some(*build),
            FactsSource::Inherit { .. } | FactsSource::Unknown => None,
            // 变体只在测试 / `test-support` 下存在，臂也跟着门控（不然非测试构建编不过）
            #[cfg(any(test, feature = "test-support"))]
            FactsSource::AsGiven => None,
        };
        let mut cards: Vec<CardData> = Vec::with_capacity(raw.len());
        let mut facts: Vec<MechanicFacts> = Vec::with_capacity(raw.len());
        let mut by_id: IndexMap<String, usize> = IndexMap::new();
        let mut by_dbf: IndexMap<i64, usize> = IndexMap::new();
        for (c, state) in raw.into_iter().map(CardData::from).zip(states) {
            // JS `Map.set` 语义：键已存在时保持位置、替换值
            match by_id.get(&c.id).copied() {
                Some(idx) => {
                    if c.dbf_id != 0 {
                        by_dbf.insert(c.dbf_id, idx);
                    }
                    cards[idx] = c;
                    facts[idx] = state;
                }
                None => {
                    let idx = cards.len();
                    by_id.insert(c.id.clone(), idx);
                    if c.dbf_id != 0 {
                        by_dbf.insert(c.dbf_id, idx);
                    }
                    cards.push(c);
                    facts.push(state);
                }
            }
        }
        let token_by_base = build_token_index(&cards);
        let search_index = build_search_index(&cards);
        let arena_sentinel = arena_sets_sentinel(
            cards.iter(),
            &sentinel_known_sets(),
            ARENA_SENTINEL_MIN_NEW_SET_CARDS,
        );
        if arena_sentinel.degraded {
            let sets = arena_sentinel
                .suspect_sets
                .iter()
                .map(|(set, n)| format!("{set}({n})"))
                .collect::<Vec<_>>()
                .join(", ");
            tracing::warn!(
                "[cards] 竞技场/标准白名单疑似过期：检测到未知新系列 {sets}；赛季轮换后需更新 ARENA_SETS_37_0 / STANDARD_SETS / KNOWN_COLLECTIBLE_SETS_2026_10"
            );
        }
        Self {
            cards,
            facts,
            facts_build,
            exact_build,
            by_id,
            by_dbf,
            token_by_base,
            search_index,
            arena_sentinel,
        }
    }
}

/// token 命名兜底的反向索引：id 中每个小写 `t` 之前的前缀 → 以
/// `<前缀>t…` 命名的非魔法效果卡。`t` 之后只允许短小写 / 数字尾巴。
fn build_token_index(cards: &[CardData]) -> IndexMap<String, Vec<usize>> {
    let mut token_by_base: IndexMap<String, Vec<usize>> = IndexMap::new();
    let mut adds: Vec<(String, usize)> = Vec::new();
    for (idx, c) in cards.iter().enumerate() {
        if c.card_type.as_deref() == Some("ENCHANTMENT") {
            continue;
        }
        for (i, byte) in c.id.as_bytes().iter().enumerate() {
            if *byte != b't' {
                continue;
            }
            if !token_suffix_ok(&c.id[i + 1..]) {
                continue;
            }
            let base = &c.id[..i];
            if base.is_empty() {
                continue;
            }
            adds.push((base.to_string(), idx));
            let stripped = strip_set_prefix(base);
            if stripped != base && !stripped.is_empty() {
                adds.push((stripped.to_string(), idx));
            }
        }
    }
    for (key, idx) in adds {
        token_by_base.entry(key).or_default().push(idx);
    }
    token_by_base
}

/// 组卡器搜索索引：只含可放入构筑主牌的卡面，字段大小写化一次。
fn build_search_index(cards: &[CardData]) -> Vec<SearchEntry> {
    cards
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is_deck_eligible() && c.dbf_id != 0)
        .map(|(idx, c)| {
            let rarity_upper = c.rarity.as_deref().unwrap_or("").to_ascii_uppercase();
            SearchEntry {
                idx,
                name_lower: c.name.to_lowercase(),
                id_lower: c.id.to_lowercase(),
                type_upper: type_upper(c),
                class_upper: c.card_class.as_deref().unwrap_or("").to_ascii_uppercase(),
                classes_upper: c
                    .classes
                    .as_deref()
                    .unwrap_or(&[])
                    .iter()
                    .map(|x| x.to_ascii_uppercase())
                    .collect(),
                rarity_bucket: if rarity_upper == "FREE" {
                    "COMMON".to_string()
                } else {
                    rarity_upper
                },
            }
        })
        .collect()
}

struct CardSetsWrite {
    path: PathBuf,
    cache: sets::CardSetsCache,
}

/// `cards-<locale>-v7.meta.json` 的正文。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CardsCacheMeta {
    v: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    build: Option<i64>,
    #[serde(rename = "fetchedAt", skip_serializing_if = "Option::is_none")]
    fetched_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    validator: Option<CardsValidator>,
    /// 卡表确定就是 `build`（按 build 目录下载 / 随包快照）时记下的正文 SHA-256；读回一致才把 `build`
    /// 当补充事实的版本。
    #[serde(
        rename = "bodySha256",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    body_sha256: Option<String>,
    #[serde(
        rename = "factsInherit",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    facts_inherit: Option<FactsInherit>,
}

/// 卡表不是审阅过的 build 时，与上一份审阅过的 build（`from`）逐卡比对的结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FactsInherit {
    from: i64,
    /// 比对的那份正文的 SHA-256（[`CardsLoadPlan::persist`] 同口径）。
    body_sha256: String,
    /// 记录与 `from` 不同的卡（新卡、改过的卡）；缺省：数据源没有 `from` 的卡表，全部未知。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    changed: Option<Vec<String>>,
}

/// validator 只能用于产生当前卡体的同一 URL / locale / build。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CardsValidator {
    url: String,
    locale: String,
    build: Option<i64>,
    etag: Option<String>,
    last_modified: Option<String>,
    cache_hash: String,
}

#[cfg(test)]
#[path = "db_tests.rs"]
mod tests;
