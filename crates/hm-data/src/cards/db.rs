//! 卡牌库（`archive/electron-ts:src/main/cards.ts` 的 `CardsDb` 类）。
//!
//! 来自 HearthstoneJSON（<https://hearthstonejson.com>），按语言缓存到本地；冷启动可用随包
//! 裁剪快照兜底。实现 [`hm_core::CardsDb`]，供 hm-core 的解析与 VM 组装查询。
//!
//! # 磁盘格式
//!
//! | 路径 | 内容 | 说明 |
//! | --- | --- | --- |
//! | `<cacheDir>/cards-<locale>-v7.json` | 裸 `CardData[]` | 无信封，字段 camelCase |
//! | `<cacheDir>/cards-<locale>-v7.meta.json` | `{ v: 1, build?, fetchedAt, validator?, bodySha256?, factsInherit? }` | `v` 不等于 1 即忽略；`bodySha256` 只在卡表确定就是 `build` 时写，读回一致才拿 `build` 当补充事实的版本（CDB-4）；`factsInherit: { from, bodySha256, changed? }` 是不是审阅过的 build 的卡表与 `from` 逐卡比对的结果（CDB-2） |
//! | `<cacheDir>/card-sets-v1.json` | 见 [`crate::cards::sets`] | |
//! | `<bundledDir>/cards-snapshot-<locale>.json.gz` | 见 [`crate::cards::snapshot`] | |
//!
//! # 与 TS 的结构性差异
//!
//! | TS | Rust | 理由 |
//! | --- | --- | --- |
//! | `load()` 的 `inflight` 单飞 + `loadGeneration` 代际 | 无 | TS 那套是为了让并发 `await` 不互相覆盖。本实现是**阻塞**的（见 [`crate::net::http_client`] 模块头），同一个 `&mut CardsDb` 上不可能有两次 load 交错，竞态本身不存在。调用方（hm-app）串行调度。 |
//! | `refreshRelated()` 的 `relatedInflight` | 同上 | |
//! | `Map` 插入序 | `Vec<CardData>` + `IndexMap<_, usize>` | 保 JS `Map` 的插入序语义（按名去重「先到先得」依赖它） |
//! | `onChange?()` 回调 | [`CardsDb::take_changed`] | 数据层不持有 UI 回调；调用方每次操作后查一次标志位 |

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
use std::sync::Mutex;
use std::time::Duration;

/* ═══════════════════════ 常量（cards.ts 顶部的三张白名单） ═══════════════════════ */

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

/// [`PAST_SETS_256589`] 核对到的卡库 build；别的 build 上过去系列池按未知处理。只是**估计**为该 build 的卡表
/// （按 `latest/` 别名下载、或 meta 没有正文证明的缓存）也按未知处理，判据是 `CardIndex::exact_build`（H-103）。
pub const PAST_SETS_BUILD: i64 = 256_589;

/// build 256589 的过去系列：Firestone 显式 Wild 系列对照 HSJSON 系列码，
/// 不含旧核心影子版本、皮肤、VANILLA 或当年标准；旧核心独占牌使用 LEGACY 版本。
/// 只供精确构建查询；不能拿未知新系列当作退环境。
pub const PAST_SETS_256589: [&str; 38] = [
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

/// 「劣化快照」判据（P2-6 衍生卡 / P2-8 Firestone 包共用）。
pub const SNAPSHOT_MIN_RATIO: f64 = 0.6;

/// 缓存元数据格式版本。
pub const CARDS_META_VERSION: i64 = 1;

const DEFAULT_CACHE_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// `/v1/latest/` 目录索引实测 8 KB；256 KB 足够。
const LATEST_INDEX_MAX_BYTES: u64 = 256 * 1024;
/// HearthstoneJSON `cards.json` 实测 zhCN ≈ 10 MB（2026-09，36 022 张；gzip 传输约 2 MB）；
/// 64 MB 是解压后的上限，留足余量（D-08）。
const CARDS_JSON_MAX_BYTES: u64 = 64 * 1024 * 1024;
/// `secrets_of_class` / `collectible_pool` 缓存条数上限（C-24）。
const POOL_CACHE_MAX: usize = 64;
/// 母卡上限：浮窗最多列 8 张。
pub const RELATED_PARENTS_MAX: usize = 8;

/* ═══════════════════════ 纯函数 ═══════════════════════ */

/// TTL 内视为新鲜；mtime 略超前 `now`（NTFS 时钟）仍算新鲜，不打网。
#[must_use]
pub fn is_card_cache_fresh(mtime_ms: i64, now_ms: i64, ttl_ms: i64) -> bool {
    if ttl_ms <= 0 {
        return false;
    }
    now_ms - mtime_ms <= ttl_ms
}

/// 冒烟模式下只在有缓存时才加载（TS 的 `cardsLoadOnReady`）。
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

/// 赛季过期哨兵（P1-6b）：统计已知基线外的「未知新系列」可收藏卡。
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

/// 卡池格式（TS 的 `CardPoolFormat`）。转自 hm-core：tracker 选池与本库裁剪用同一个类型。
pub use hm_core::cards_db::CardPoolFormat;

/// 普通随机生成不出的机制（只约束普通生成；`ids` 池与指名该机制的池照常）：泰坦（官方 TITANS FAQ、26.0.4）、
/// 古神（Black Empire 开发者答疑）、奇闻 Fabled 及其附带的 Fabled+（POOL-5，ClayByte 确认，见
/// `card-support-questions.md` Q4）、任务（官方 2019-11-01 文章“与任务一样……不能被随机效果生成”），以及带
/// CardDefs 标签 `DONT_PICK_FROM_SUBSETS` 的牌（用户第九轮裁定按标志排除；日志出现由随机生成产生的反例就改回候选，
/// 见 `card-support-questions.md` Q25）。夹具库（hm-golden `cards_fixture`）引用同一份。
pub const GENERATION_RESTRICTED_MECHANICS: [&str; 6] = [
    "TITAN",
    "OLD_GOD",
    "FABLED",
    "FABLED_PLUS",
    "QUEST",
    "DONT_PICK_FROM_SUBSETS",
];

/// [`GENERATION_RESTRICTED_MECHANICS`] 的豁免：池点名了这个机制本身；标志 `DONT_PICK_FROM_SUBSETS` 遇到点名任何机制的池
/// 都不排除（`card-support-questions.md` Q25：点名具体卡牌或机制的池不受影响）。夹具库引用同一份。
#[must_use]
pub fn generation_restriction_waived(tag: &str, named_mechanic: Option<&str>) -> bool {
    named_mechanic == Some(tag) || (tag == "DONT_PICK_FROM_SUBSETS" && named_mechanic.is_some())
}

/// 有一手说明不能被随机生成、又没有对应机制的单卡（`card-support-questions.md` Q25）：星空投影球、舞动全场
/// （暴雪社区经理 2024-03-22 在 X 上确认），克苏恩，破碎之劫与快刀乱斩（开发者说明，经 wiki 转引）；玛瑟里顿与
/// 黑暗之物照 Firestone 19.3.2 的 `BAN_LIST`（`card-support-questions.md` Q24 的全局排除）。按剥前缀后的
/// id 比较，约束范围同 [`GENERATION_RESTRICTED_MECHANICS`]。夹具库（hm-golden `cards_fixture`）引用同一份。
pub const GENERATION_RESTRICTED_IDS: [&str; 6] = [
    "TOY_378", "ETC_079", "DMF_254", "JAIL_500", "BT_850", "LOOT_526",
];

/// 竞技场（含地下竞技场）普通随机生成另外不出的牌，照 Firestone 19.3.2 的 `BAN_LIST_ARENA`
/// （`card-support-questions.md` Q24 的全局排除）。按剥前缀后的 id 比较；夹具库引用同一份。
pub const ARENA_GENERATION_RESTRICTED_IDS: [&str; 14] = [
    "FIR_907",
    "FIR_959",
    "GDB_145",
    "TLC_463",
    "EDR_846",
    "TLC_EVENT_400",
    "DINO_415",
    "DINO_401",
    "EDR_471",
    "CATA_465",
    "CAP_106",
    "END_001",
    "END_003",
    "END_000",
];

/// 不进生成 / 发现池与奥秘池的系列（RPL-3）：英雄皮肤，以及旧核心影子版本——卡面停在旧数值（如灵魂掠夺者 6 费、
/// 集体诉讼律师缺德莱尼），狂野池按卡名去重时会留下影子版本、丢掉现行卡面。`VANILLA` 另按格式判（经典只出它，
/// 其余格式都不出）。夹具库（hm-golden `cards_fixture`）引用同一份。
pub const UNGENERATABLE_SETS: [&str; 2] = ["HERO_SKINS", "CORE_HIDDEN"];

/// 池缓存键里的格式段。
fn pool_format_key(format: CardPoolFormat) -> &'static str {
    match format {
        CardPoolFormat::Standard => "standard",
        CardPoolFormat::Wild => "wild",
        CardPoolFormat::Arena => "arena",
        CardPoolFormat::None => "none",
        CardPoolFormat::Classic => "classic",
    }
}

/// 该系列的牌能不能进生成 / 发现池与奥秘池：[`UNGENERATABLE_SETS`] 一律不进；按格式的准入（含 `VANILLA`
/// 规则）另由 `format_allows` 判。
fn generatable_set(set: Option<&str>) -> bool {
    !set.is_some_and(|s| UNGENERATABLE_SETS.contains(&s))
}

/// 当前卡名数据的来源（D1）。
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

/// 搜索用预建索引条目（D-20）。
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

/// 组卡器搜索过滤（TS `searchCollectible` 的 `filter`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchFilter {
    pub card_class: Option<String>,
    pub rarity: Option<String>,
    pub card_type: Option<String>,
    /// `"7+"` 或十进制费用字符串。
    pub cost: Option<String>,
    /// 先按标准系列过滤，再排序和截断；默认保留所有系列。
    pub standard_only: bool,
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

/// 一张卡在某个生成池里的成员资格。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Membership {
    In,
    Out,
    Unknown,
}

/// 卡牌库。
#[derive(Debug)]
pub struct CardsDb {
    /// 卡表与各索引（B4-14：`Arc` 共享——只读快照 [`CardsDb::snapshot_copy`] 与工作库共用
    /// 同一份，不再常驻两份、也不再为了建快照从磁盘缓存重读一遍）。整份换新、永不就地改。
    index: std::sync::Arc<CardIndex>,

    pub status: CardsDbStatus,
    pub locale: String,
    /// 最近一次卡表下载失败的类别与原文（[`CardsDownloadError`]）。
    pub error: Option<hm_core::types::HostErrorVM>,
    /// 卡库下载成功但写盘失败（D-03）：内存已可用，只记状态供状态页。
    pub persist_error: Option<String>,
    /// `refresh_related` 抓取成功但写盘失败。
    pub related_persist_error: Option<String>,
    /// 当前内存数据的来源（D1）。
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
    /// 卡表 / build 目录的基址（F1-08 / WP-4F：`cloud-endpoints.json` 的 `cardsApiBase` 镜像）。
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
    /// 标准系列上次派生时的 build（CR-32：与竞技场派生分开记，互不冒签）。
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

/// [`CardsDb::new`] 的可选参数（TS 构造器的 `opts`）。
#[derive(Debug, Clone)]
pub struct CardsDbOptions {
    pub fetch_timeout: Duration,
    pub cache_ttl_ms: i64,
    pub download_max_attempts: u32,
    pub download_retry_base_delay: Duration,
    /// 随包卡库快照所在目录（打包后为 `<appPath>/data`）。
    pub bundled_dir: Option<PathBuf>,
    /// 数据源基址（F1-08 / WP-4F）：卡表与 build 目录走 `sources.cards_api`，缺省即 HearthstoneJSON。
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

    /// 只读快照（B4-14）：卡表与索引按 `Arc` 共享，其余（衍生关系 / Firestone 包 / 系列派生 /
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

    /// 两个库是否共用同一份卡表（B4-14 的判据；测试用）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn shares_index_with(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.index, &other.index)
    }

    /// 语言码归一（TS 的 `CardsDb.localeOf`）。
    #[must_use]
    pub fn locale_of(lang: &str) -> &'static str {
        hm_contract::types::Lang::from_tag(lang).card_locale()
    }

    /// 读一次「自上次调用以来是否有变化」并清零（替代 TS 的 `onChange` 回调）。
    pub fn take_changed(&mut self) -> bool {
        std::mem::replace(&mut self.changed, false)
    }

    /// 当前卡数（TS 的 `count`）。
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

    /// 该语言是否已有当前版本的本地缓存。看本地路径时删掉同语言旧版本（复审 H-82）。
    #[must_use]
    pub fn has_cache(&self, locale: &str) -> bool {
        prune_stale_cache_versions(&self.cache_dir, locale);
        self.cache_path(locale).exists()
    }

    /* ---------------- 加载 ---------------- */

    /// 只读本地缓存（不下载）：离线回放工具用（D-32）。成功返回 `true`。
    pub fn load_cache_only(&mut self, locale: &str) -> bool {
        let cell = ExclusiveCardsDb(std::cell::RefCell::new(self));
        load_cards_cache_only_phased(&cell, locale)
    }

    /// 测试：不经网络与缓存，直接注入卡牌数据；卡面上的 `mechanics` 就是全部补充事实。
    #[cfg(any(test, feature = "test-support"))]
    pub fn load_from_array(&mut self, raw: Vec<CardDataWire>) {
        self.inject(raw, None, &FactsSource::AsGiven);
    }

    /// 测试（金标读离线快照）：保留快照明确的构建号；没有版本的数组不得继承上次卡库的版本。补充事实按
    /// “卡表就是这个 build”取。
    #[cfg(any(test, feature = "test-support"))]
    pub fn load_from_array_with_build(&mut self, raw: Vec<CardDataWire>, build: Option<i64>) {
        self.inject(raw, build, &FactsSource::exact(build));
    }

    #[cfg(any(test, feature = "test-support"))]
    fn inject(&mut self, raw: Vec<CardDataWire>, build: Option<i64>, facts: &FactsSource) {
        self.index(raw, facts);
        self.build = build;
        self.loaded_locale = Some(self.locale.clone());
        self.status = CardsDbStatus::Ready;
        self.mark_changed();
    }

    /// 优先读本地缓存；无缓存、缓存损坏或强制刷新时从 HearthstoneJSON 下载。
    ///
    /// 语义逐条对齐 TS 的 `load()`：
    /// - 磁盘命中为同步读取，不进入 `Downloading` 状态（该状态仅表示真的在走网络）；
    /// - 缓存解析 / 校验失败会删除坏文件并落入网络下载分支（自愈）；
    /// - 下载失败时：目标 locale 有可用数据（内存或磁盘）才报 `Ready`，否则 `Error`。
    ///
    /// 这是独占借用的便捷入口；共享库（[`CardsService`](crate::cards::service::CardsService) 的 `Mutex`）
    /// 走 [`load_cards_phased`]，两者是**同一段**分段流程（AR-02），只是「锁」换成了 `&mut`。
    pub fn load(&mut self, http: &dyn HttpClient, locale: &str, force_download: bool) {
        self.load_with_progress(http, locale, force_download, |_, _| {});
    }

    /// [`CardsDb::load`] + 卡库正文的流式字节进度。回调只覆盖大卡库正文，
    /// 不把 8 KiB build 探测混入同一个进度条。
    pub fn load_with_progress(
        &mut self,
        http: &dyn HttpClient,
        locale: &str,
        force_download: bool,
        progress: impl FnMut(u64, Option<u64>),
    ) {
        let cell = ExclusiveCardsDb(std::cell::RefCell::new(self));
        load_cards_phased(&cell, http, locale, force_download, progress);
    }

    /// 分段加载的第一步（锁内、纯内存）：记下目标语言，取一份路径与超时配置；顺手删同语言旧版本缓存。
    fn begin_load(&mut self, locale: &str) -> CardsLoadPlan {
        prune_stale_cache_versions(&self.cache_dir, locale);
        self.locale = locale.to_string();
        CardsLoadPlan {
            locale: locale.to_string(),
            cache: self.cache_path(locale),
            meta: self.meta_path(locale),
            bundled_dir: self.bundled_dir.clone(),
            fetch_timeout: self.fetch_timeout,
            cache_ttl_ms: self.cache_ttl_ms,
            download_max_attempts: self.download_max_attempts,
            download_retry_base_delay: self.download_retry_base_delay,
            sources: self.sources.clone(),
            validator: (self.loaded_locale.as_deref() == Some(locale))
                .then(|| self.card_validator.clone())
                .flatten(),
        }
    }

    /// 换上一份在锁外建好的索引（锁内只做字段交换 + 清池缓存）。
    fn install_index(&mut self, index: CardIndex, locale: &str) {
        self.card_validator = None;
        self.facts_build = index.facts_build;
        self.index = std::sync::Arc::new(index);
        self.clear_pool_caches();
        self.loaded_locale = Some(locale.to_string());
        self.mark_content_changed();
    }

    /// 落盘结果记账（D-03：失败只记 `persist_error`，内存已可用）。
    fn note_persist(&mut self, result: Result<(), crate::fs::FsError>) {
        match result {
            Ok(()) => self.persist_error = None,
            Err(err) => {
                tracing::warn!("[cards] cache persist failed: {err}");
                self.persist_error = Some(err.to_string());
            }
        }
    }

    fn mark_loaded(&mut self, source: CardsDbSource, build: Option<i64>) {
        self.source = Some(source);
        self.build = build;
        self.status = CardsDbStatus::Ready;
        self.error = None;
        self.mark_changed();
    }

    /// 加载中途 panic：停在「下载中」的状态改成错误。上一次失败的原因不属于这一次，一并清掉。
    pub(super) fn abort_download(&mut self) {
        if self.status == CardsDbStatus::Downloading {
            self.status = CardsDbStatus::Error;
            self.error = None;
            self.mark_changed();
        }
    }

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

    fn clear_pool_caches(&self) {
        lock(&self.secret_pool).clear();
        lock(&self.gen_pool_cache).clear();
        *lock(&self.bg_minions_cache) = None;
    }

    /* ---------------- 查询 ---------------- */

    /// 精确 id 查询（TS 的 `get`）。
    #[must_use]
    pub fn get(&self, card_id: &str) -> Option<&CardData> {
        self.index
            .by_id
            .get(card_id)
            .map(|idx| &self.index.cards[*idx])
    }

    /// 精确 id 优先，再试剥 `CORE_` / `VAN_` 与复刻前缀。
    #[must_use]
    pub fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        if card_id.is_empty() {
            return None;
        }
        card_id_lookup_keys(card_id)
            .iter()
            .find_map(|key| self.get(key))
    }

    /// 按 dbfId 查询。
    #[must_use]
    pub fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        self.index
            .by_dbf
            .get(&dbf_id)
            .map(|idx| &self.index.cards[*idx])
    }

    /// 卡牌职业（TS 的 `classOf`）。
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
                // TS：`c.cost !== Number(cost)`；`Number('abc')` 是 NaN、`Number('3.5')`
                // 是小数，都与整数费用比不相等 → 全部跳过，与「解析不出 i64 即跳过」等价。
                match cost.parse::<i64>() {
                    Ok(want) if c.cost == want => {}
                    _ => continue,
                }
            }
            if q.chars().count() >= 2 && !e.name_lower.contains(&q) && !e.id_lower.contains(&q) {
                continue;
            }
            if owner.as_ref().is_some_and(|owner| {
                hm_contract::deck_rules::sideboard_candidate(
                    owner,
                    &self.builder_card(c),
                    &klass,
                    if filter.standard_only { 2 } else { 1 },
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
            rune_cost: Some(hm_core::types::DeckRunes {
                blood: r.blood,
                frost: r.frost,
                unholy: r.unholy,
            }),
            deck_eligible: Some(c.is_constructed_card()),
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

    /// 当前战棋随从池：仅 `bgPool` 为真**且** `techLevel` 有值的随从，按酒馆等级分组，
    /// 组内 `cost → compare_card_name(name)`（TS `bgMinionsByTier`）。
    ///
    /// 返回的 [`BgMinionPool`] 是缓存里的那一个 `Arc`：TS 侧同名方法带缓存、调用方按
    /// `Map` 身份判命中，Rust 侧对应 [`std::sync::Arc::ptr_eq`]。缓存只在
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
                    .map(|i| self.index.cards[*i].to_bg_card())
                    .collect(),
            );
        }
        let pool: BgMinionPool = std::sync::Arc::new(buckets);
        // 竞态下另一个线程可能已经填好；沿用已存的那份，保住 `Arc` 身份的唯一性。
        BgMinionPool::clone(lock(&self.bg_minions_cache).get_or_insert(pool))
    }

    /// 某职业当前所有可收藏奥秘（奥秘助手候选池），按卡名去重；标准模式排除已退环境系列，
    /// 不可生成系列（[`UNGENERATABLE_SETS`]，RPL-3）与生成池同口径排除。
    ///
    /// `known_secret` 对应 TS 的 `SECRET_TRIGGERS[normalizeSecretId(id)]`（规则表在 `hm_core::rules`）：
    /// 同名多版本时优先保留触发规则表覆盖的版本。传 `|_| false` 即退化为「先到先得」。
    pub fn secrets_of_class_with(
        &self,
        klass: &str,
        format: CardPoolFormat,
        known_secret: impl Fn(&str) -> bool,
    ) -> Vec<CardData> {
        let cache_key = format!("{klass}|{}", pool_format_key(format));
        if let Some(hit) = self.cached_pool(&self.secret_pool, &cache_key) {
            return hit;
        }
        if format == CardPoolFormat::None {
            return Vec::new();
        }
        let mut by_name: IndexMap<String, usize> = IndexMap::new();
        for (idx, c) in self.index.cards.iter().enumerate() {
            if !c.collectible
                || c.card_type.as_deref() != Some("SPELL")
                || c.card_class.as_deref() != Some(klass)
                || !c.has_mechanic("SECRET")
            {
                continue;
            }
            if !generatable_set(c.set.as_deref()) {
                continue; // 英雄皮肤与旧核心影子版本不进池
            }
            if !self.format_allows(format, c.set.as_deref()) {
                continue;
            }
            match by_name.get(&c.name).copied() {
                None => {
                    by_name.insert(c.name.clone(), idx);
                }
                Some(prev) => {
                    let prev_known = known_secret(&self.index.cards[prev].id);
                    let cur_known = known_secret(&c.id);
                    if cur_known && !prev_known {
                        by_name.insert(c.name.clone(), idx);
                    }
                }
            }
        }
        self.finish_pool(&self.secret_pool, cache_key, by_name)
    }

    /// [`CardsDb::secrets_of_class_with`] 接 `hm_core::rules`：同名多版本时优先保留
    /// **触发规则表覆盖到**的那一版（TS：`SECRET_TRIGGERS[normalizeSecretId(id)]`）。
    ///
    /// trait 的 `secrets_of_class` 拿不到 [`RuleSet`]（规则表在 hm-app 侧加载），
    /// 需要加权的调用方走这一条；两条路共用同一份 `secret_pool` 缓存，缓存键相同，
    /// 因此**先调哪一条，哪一条的结果就被缓存**——hm-app 在卡库就绪后统一走本方法。
    #[must_use]
    pub fn secrets_of_class_ruled(
        &self,
        klass: &str,
        format: CardPoolFormat,
        rules: &RuleSet,
    ) -> Vec<CardData> {
        let secrets = rules.secrets();
        self.secrets_of_class_with(klass, format, |id| {
            secrets
                .triggers()
                .contains_key(&secrets.normalize_secret_id(id))
        })
    }

    /// 生成 / 发现池（TS `collectiblePool(filter, format, klass?)`）：可收藏、可生成系列（[`UNGENERATABLE_SETS`]
    /// 之外，经典只出 VANILLA、其余格式不出）、格式合法、符合 [`GenPoolFilter`]；按卡名去重，标准模式同名优先保留
    /// CORE 系列。普通生成排除泰坦、古神、奇闻（Fabled 与 Fabled+）、任务（[`GENERATION_RESTRICTED_MECHANICS`]）、
    /// 几张点名的单卡（[`GENERATION_RESTRICTED_IDS`]）与三符文牌，竞技场另排除 [`ARENA_GENERATION_RESTRICTED_IDS`]；
    /// 明确的机制池和 `ids` 保留自身规则。
    /// 只列确定在池里的卡：补充事实未知的卡，在不在池里取决于那些事实时不列（个数见
    /// [`hm_core::CardsDb::collectible_pool_unknown`]）。
    #[must_use]
    pub fn collectible_pool_filtered(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        let entry = self.generation_pool(filter, format, klass, false);
        self.cards_of(&entry.ids)
    }

    fn cards_of(&self, ids: &[String]) -> Vec<CardData> {
        ids.iter().filter_map(|id| self.get(id).cloned()).collect()
    }

    /// 缓存键 = `JSON.stringify(filter) | klass | past | format`（TS 是
    /// `${JSON.stringify(filter)}|${format}|${klass ?? ''}`；字段顺序不同但同样唯一，
    /// 这个键不进磁盘也不进 IPC）。过滤器序列化失败时退化成 `#unkeyed`，
    /// 只影响缓存命中率不影响结果。
    fn generation_pool(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
        past: bool,
    ) -> GenPoolEntry {
        // 给固定的占位键会让不同筛选条件共用一份缓存
        let key = format!(
            "{}|{}|{past}|{}",
            serde_json::to_string(filter)
                .expect("生成池筛选条件是派生 Serialize 的结构体，没有非字符串键"),
            klass.unwrap_or(""),
            pool_format_key(format)
        );
        if let Some(hit) = lock(&self.gen_pool_cache).get(&key).cloned() {
            return hit;
        }
        if format == CardPoolFormat::None {
            return GenPoolEntry::default();
        }
        let explicit = filter.ids.as_deref().is_some_and(|ids| !ids.is_empty());
        // “来自过去”不出当前标准里有同名可收藏牌的旧版本（用户第九轮裁定，见 `card-support-questions.md` Q26）
        let standard_names: IndexSet<&str> = if past {
            self.index
                .cards
                .iter()
                .filter(|c| {
                    c.collectible && self.format_allows(CardPoolFormat::Standard, c.set.as_deref())
                })
                .map(|c| c.name.as_str())
                .collect()
        } else {
            IndexSet::new()
        };
        let mut by_name: IndexMap<String, usize> = IndexMap::new();
        let mut unsure: IndexSet<String> = IndexSet::new();
        for (idx, c) in self.index.cards.iter().enumerate() {
            if !c.collectible
                || !generatable_set(c.set.as_deref())
                || !self.format_allows(format, c.set.as_deref())
            {
                continue;
            }
            if past
                && (!c
                    .set
                    .as_deref()
                    .is_some_and(|s| PAST_SETS_256589.contains(&s))
                    || standard_names.contains(c.name.as_str()))
            {
                continue;
            }
            if format == CardPoolFormat::Arena
                && !explicit
                && ARENA_GENERATION_RESTRICTED_IDS.contains(&strip_set_prefix(&c.id))
            {
                continue;
            }
            match self.generation_membership(idx, c, filter, klass, explicit) {
                Membership::Out => {}
                Membership::Unknown => {
                    unsure.insert(c.name.clone());
                }
                Membership::In => match by_name.get(&c.name).copied() {
                    None => {
                        by_name.insert(c.name.clone(), idx);
                    }
                    Some(prev) => {
                        if c.set.as_deref() == Some("CORE")
                            && self.index.cards[prev].set.as_deref() != Some("CORE")
                        {
                            by_name.insert(c.name.clone(), idx);
                        }
                    }
                },
            }
        }
        let mut members: Vec<&CardData> = by_name
            .values()
            .map(|idx| &self.index.cards[*idx])
            .collect();
        members.sort_by(|a, b| compare_by_cost_then_name(a, b));
        let entry = GenPoolEntry {
            ids: members.iter().map(|c| c.id.clone()).collect(),
            unknown: unsure
                .iter()
                .filter(|name| !by_name.contains_key(*name))
                .count(),
        };
        let mut cache = lock(&self.gen_pool_cache);
        if cache.len() >= POOL_CACHE_MAX {
            cache.shift_remove_index(0);
        }
        cache.insert(key, entry.clone());
        entry
    }

    /// 补充事实已知的卡按卡面判定；未知的卡逐一假设它还带某个补充标签（或都不带），结论随假设变就拿不准。
    /// 过滤条件每一支至多要求一个机制、排除一个机制，逐个标签假设足以覆盖。
    fn generation_membership(
        &self,
        idx: usize,
        c: &CardData,
        filter: &GenPoolFilter,
        klass: Option<&str>,
        explicit: bool,
    ) -> Membership {
        // 普通生成的限制只约束普通随机生成，不修改基础收藏池、组牌查询或对局内复制来源。
        let admits = |card: &GenPoolCard| {
            (explicit
                || (GENERATION_RESTRICTED_MECHANICS.into_iter().all(|tag| {
                    !card
                        .mechanics
                        .as_deref()
                        .unwrap_or_default()
                        .iter()
                        .any(|m| m == tag)
                        || generation_restriction_waived(tag, filter.mechanic.as_deref())
                }) && !GENERATION_RESTRICTED_IDS.contains(&strip_set_prefix(&c.id))
                    && c.rune_cost.is_none_or(|r| {
                        r.blood.saturating_add(r.frost).saturating_add(r.unholy) < 3
                    })))
                && card_matches_gen_pool(card, filter, klass)
        };
        let card = gen_pool_card_of(c);
        let known = admits(&card);
        if self.index.facts.get(idx) != Some(&MechanicFacts::Unknown) {
            return if known {
                Membership::In
            } else {
                Membership::Out
            };
        }
        let flips = SUPPLEMENT_TAGS
            .into_iter()
            .chain(SUPPLEMENT_ACTIONS)
            .filter(|tag| !c.has_mechanic(tag))
            .any(|tag| {
                let mut variant = card.clone();
                variant
                    .mechanics
                    .get_or_insert_with(Vec::new)
                    .push(tag.to_owned());
                admits(&variant) != known
            });
        match (known, flips) {
            (_, true) => Membership::Unknown,
            (true, false) => Membership::In,
            (false, false) => Membership::Out,
        }
    }

    fn format_allows(&self, format: CardPoolFormat, set: Option<&str>) -> bool {
        hm_core::cards_db::format_allows(
            format,
            set,
            |s| self.is_standard_set_opt(Some(s)),
            |s| self.is_arena_set_opt(Some(s)),
        )
    }

    fn cached_pool(
        &self,
        cache: &Mutex<IndexMap<String, Vec<String>>>,
        key: &str,
    ) -> Option<Vec<CardData>> {
        let ids = lock(cache).get(key).cloned()?;
        Some(ids.iter().filter_map(|id| self.get(id).cloned()).collect())
    }

    fn finish_pool(
        &self,
        cache: &Mutex<IndexMap<String, Vec<String>>>,
        key: String,
        by_name: IndexMap<String, usize>,
    ) -> Vec<CardData> {
        let mut out: Vec<CardData> = by_name
            .values()
            .map(|idx| self.index.cards[*idx].clone())
            .collect();
        out.sort_by(compare_by_cost_then_name);
        let mut map = lock(cache);
        // 小型有界缓存：超过上限按插入序淘汰最旧
        if map.len() >= POOL_CACHE_MAX {
            map.shift_remove_index(0);
        }
        map.insert(key, out.iter().map(|c| c.id.clone()).collect());
        out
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

    /// 卡牌库加载后的赛季哨兵结论（供协调层挂状态 / 徽标）。
    #[must_use]
    pub fn arena_sets_status(&self) -> ArenaSetsSentinelResult {
        self.index.arena_sentinel.clone()
    }

    fn load_card_sets_cache(&mut self) {
        let Ok(text) = std::fs::read_to_string(self.card_sets_path()) else {
            return;
        };
        let Some(cache) = sets::decode_card_sets_cache(&text) else {
            return;
        };
        self.standard_sets_build = cache.standard_build;
        if let Some(standard) = cache.standard {
            self.derived_standard = Some(standard.into_iter().collect());
        }
        if let Some(arena) = cache.arena {
            if let Some(reason) = arena_season_mismatch(&arena) {
                self.arena_sets_state.last_error = Some(reason);
            } else {
                self.derived_arena = Some(arena.into_iter().collect());
                self.arena_sets_build = cache.arena_build;
            }
        }
    }

    /// 只准备缓存正文；`pool` 盖当前 build 的章，另一份沿用原章。落盘由 phased 入口在锁外执行。
    fn stage_card_sets_cache(&self, pool: sets::CardSetsPool) -> CardSetsWrite {
        let sorted = |set: &Option<IndexSet<String>>| -> Option<Vec<String>> {
            set.as_ref().map(|s| {
                let mut v: Vec<String> = s.iter().cloned().collect();
                v.sort();
                v
            })
        };
        let (standard_build, arena_build) = match pool {
            sets::CardSetsPool::Standard => (self.build, self.arena_sets_build),
            sets::CardSetsPool::Arena => (
                self.standard_sets_build,
                self.derived_arena.as_ref().and(self.build),
            ),
        };
        let cache = sets::CardSetsCache::new(
            standard_build,
            arena_build,
            sorted(&self.derived_standard),
            sorted(&self.derived_arena),
        );
        CardSetsWrite {
            path: self.card_sets_path(),
            cache,
        }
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
    /// 共享库走 [`refresh_standard_sets_phased`]（出网不持锁，AR-02）。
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

    /// 当前生效的衍生关系条目数（母卡 + 衍生卡）。
    #[must_use]
    #[cfg(any(test, feature = "test-support"))]
    pub fn related_entry_count(&self) -> usize {
        related_data_entry_count(&self.related)
    }

    fn build_related_reverse(&mut self) {
        self.related_reverse.clear();
        for (parent_dbf, kids) in &self.related.children {
            let Ok(parent) = parent_dbf.parse::<i64>() else {
                continue;
            };
            for k in kids {
                self.related_reverse.entry(*k).or_default().push(parent);
            }
        }
    }

    /// 装入一份衍生关系（TS 的 `loadRelated` 已按 mtime 择优后调用）。
    ///
    /// TS 侧的「多候选文件按 mtime 择优」在 Rust 侧拆成两步：调用方读文件与 mtime、
    /// 用 [`pick_newest_related`] 选出胜者，再调本方法。这样数据层不必处理 asar 特例。
    pub fn set_related(&mut self, data: RelatedData) {
        if self.related == data {
            return;
        }
        self.related = data;
        self.build_related_reverse();
        self.mark_content_changed();
    }

    /// 只有官网本次全分页覆盖的 dbfId 才有确定的构筑事实。
    pub fn construction_of(&self, dbf: i64) -> Option<hm_contract::ipc::DeckConstructionCard> {
        self.related.construction.as_ref()?.card(dbf)
    }

    /// 合并本机 Firestone 解包的 `RELATED_CARDS` / `DARK_GIFTS`。
    pub fn load_firestone_pack(&mut self, pack: Option<&FirestonePack>) {
        let empty = firestone::empty_firestone_pack();
        let data = match pack {
            Some(p) if !p.related.is_empty() => p,
            _ => &empty,
        };
        self.firestone_related.clear();
        self.firestone_parents.clear();
        self.dark_gifts.clear();
        self.firestone_groups = data.groups.clone();
        self.firestone_version = (data.version != "0").then(|| data.version.clone());
        self.firestone_related_count = 0;
        for (src, ids) in &data.related {
            if ids.is_empty() {
                continue;
            }
            self.firestone_related_count += 1;
            for key in card_id_lookup_keys(src) {
                self.firestone_related
                    .entry(key)
                    .or_insert_with(|| ids.clone());
            }
            for id in ids {
                for child_key in card_id_lookup_keys(id) {
                    let parents = self.firestone_parents.entry(child_key).or_default();
                    if !parents.iter().any(|p| p == src) {
                        parents.push(src.clone());
                    }
                }
            }
        }
        for id in data.groups.get("DARK_GIFTS").map_or(&[][..], Vec::as_slice) {
            for key in card_id_lookup_keys(id) {
                self.dark_gifts.insert(key);
            }
        }
        self.mark_content_changed();
    }

    /// 这张卡在 Firestone 解包里的 related 列表。
    #[must_use]
    pub fn firestone_related_ids(&self, card_id: &str) -> &[String] {
        if card_id.is_empty() {
            return &[];
        }
        for key in card_id_lookup_keys(card_id) {
            if let Some(ids) = self.firestone_related.get(&key) {
                if !ids.is_empty() {
                    return ids;
                }
            }
        }
        &[]
    }

    /// 是否噩梦礼品（`DARK_GIFTS`）。
    #[must_use]
    pub fn is_dark_gift_id(&self, card_id: &str) -> bool {
        if card_id.is_empty() {
            return false;
        }
        card_id_lookup_keys(card_id)
            .iter()
            .any(|key| self.dark_gifts.contains(key))
    }

    /// 这组牌属于哪个 Firestone 具名池。
    #[must_use]
    pub fn special_pool_key_of(&self, ids: &[&str]) -> Option<String> {
        firestone::special_pool_key_of(ids, &self.firestone_groups)
    }

    /// 牌池是否「看起来是黑暗馈赠」。
    #[must_use]
    pub fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool {
        if self.dark_gifts.is_empty() {
            return false;
        }
        firestone::dark_gift_pool_hit(ids, |id| self.is_dark_gift_id(id))
    }

    /// 从官网卡牌库 API 重新抓取衍生关系并缓存。
    ///
    /// 返回内存内容是否改变。有效结果始终尝试落盘，写失败记
    /// [`CardsDb::related_persist_error`]，不撤销内存更新（D-03）。劣化闸门见 [`snapshot_regression`]。
    /// 共享库走 [`refresh_related_phased`]（出网 / 落盘不持锁，AR-02）。
    pub fn refresh_related(&mut self, http: &dyn HttpClient, save_to: &Path) -> bool {
        let cell = ExclusiveCardsDb(std::cell::RefCell::new(self));
        refresh_related_phased(&cell, http, save_to)
    }

    /// 过劣化闸门后仅在内容变化时换内存；相同结果仍返回待落盘数据，以重试上次写入。
    fn commit_related(
        &mut self,
        fetched: Result<RelatedData, RelatedFetchError>,
        reported_page_count: Option<i64>,
    ) -> Option<(RelatedData, bool)> {
        match fetched {
            Ok(data) => {
                let regression = snapshot_regression(
                    "related cards",
                    related_data_entry_count(&data),
                    related_data_entry_count(&self.related),
                    SNAPSHOT_MIN_RATIO,
                );
                if let Some(reason) = regression {
                    let page_count =
                        reported_page_count.map_or_else(|| "?".to_string(), |n| n.to_string());
                    let message = format!("{reason} (api pageCount={page_count})");
                    tracing::warn!("[cards] {message}");
                    self.last_related_error = Some(RelatedErrorInfo {
                        message,
                        page: None,
                        attempts: None,
                    });
                    return None;
                }
                let changed = self.related != data;
                if changed {
                    self.related = data;
                    self.build_related_reverse();
                    self.mark_content_changed();
                }
                self.last_related_error = None;
                Some((self.related.clone(), changed))
            }
            Err(RelatedFetchError {
                message,
                page,
                attempts,
            }) => {
                self.last_related_error = Some(RelatedErrorInfo {
                    message,
                    page: Some(page),
                    attempts: Some(attempts),
                });
                None
            }
        }
    }

    /// 母卡集合：官方 `parentId` / `childIds` 反向索引 + Firestone 反向 related。
    /// 按卡名去重（同名多版本只留先到的一张），满 8 张即停。
    fn related_parents_of(&self, card_id: &str, base: Option<&CardData>) -> Vec<usize> {
        let mut by_name: IndexMap<String, usize> = IndexMap::new();
        let take = |idx: usize, by_name: &mut IndexMap<String, usize>| -> bool {
            let c = &self.index.cards[idx];
            if c.id != card_id
                && c.card_type.as_deref() != Some("ENCHANTMENT")
                && !by_name.contains_key(&c.name)
            {
                by_name.insert(c.name.clone(), idx);
            }
            by_name.len() >= RELATED_PARENTS_MAX
        };
        if let Some(base) = base.filter(|b| b.dbf_id != 0) {
            let mut parent_dbfs: Vec<i64> = Vec::new();
            if let Some(direct) = self.related.parents.get(&base.dbf_id.to_string()) {
                parent_dbfs.push(*direct);
            }
            if let Some(rev) = self.related_reverse.get(&base.dbf_id) {
                parent_dbfs.extend(rev.iter().copied());
            }
            parent_dbfs.extend_from_slice(super::related_supplement::parents_of(base.dbf_id));
            for dbf in parent_dbfs {
                if let Some(idx) = self.index.by_dbf.get(&dbf).copied() {
                    if take(idx, &mut by_name) {
                        return by_name.into_values().collect();
                    }
                }
            }
        }
        // Firestone 反向：这张牌被哪些母卡标成 related（含 CORE_/VAN_ 互查）
        let mut seen: IndexSet<String> = IndexSet::new();
        for key in card_id_lookup_keys(card_id) {
            for parent_id in self
                .firestone_parents
                .get(&key)
                .map_or(&[][..], Vec::as_slice)
            {
                seen.insert(parent_id.clone());
            }
        }
        for parent_id in &seen {
            let idx = card_id_lookup_keys(parent_id)
                .iter()
                .find_map(|k| self.index.by_id.get(k).copied());
            if let Some(idx) = idx {
                if take(idx, &mut by_name) {
                    break;
                }
            }
        }
        by_name.into_values().collect()
    }

    /// 衍生物集合：官方 `childIds` + Firestone `RELATED_CARDS_DATA` + token 命名约定兜底。
    fn related_tokens_of(&self, card_id: &str, base: Option<&CardData>) -> Vec<usize> {
        let mut out: IndexMap<String, usize> = IndexMap::new();
        let add =
            |idx: usize, keep_self: bool, keep_ench: bool, out: &mut IndexMap<String, usize>| {
                let c = &self.index.cards[idx];
                if !keep_self && c.id == card_id {
                    return;
                }
                if !keep_ench && c.card_type.as_deref() == Some("ENCHANTMENT") {
                    return;
                }
                out.insert(c.id.clone(), idx);
            };
        if let Some(base) = base.filter(|b| b.dbf_id != 0) {
            if let Some(kids) = self.related.children.get(&base.dbf_id.to_string()) {
                for dbf in kids {
                    if let Some(idx) = self.index.by_dbf.get(dbf).copied() {
                        add(idx, false, false, &mut out);
                    }
                }
            }
            for dbf in super::related_supplement::children_of(base.dbf_id) {
                if let Some(idx) = self.index.by_dbf.get(dbf).copied() {
                    add(idx, false, false, &mut out);
                }
            }
        }
        for id in self.firestone_related_ids(card_id) {
            let idx = card_id_lookup_keys(id)
                .iter()
                .find_map(|k| self.index.by_id.get(k).copied());
            if let Some(idx) = idx {
                add(idx, false, false, &mut out);
            }
        }
        // token 命名约定兜底：索引在构建期已排除魔法效果，这里只需跳过自身
        let stripped = strip_set_prefix(card_id);
        let keys: Vec<&str> = if stripped == card_id {
            vec![card_id]
        } else {
            vec![card_id, stripped]
        };
        for key in keys {
            if let Some(idxs) = self.index.token_by_base.get(key) {
                for idx in idxs.clone() {
                    add(idx, false, true, &mut out);
                }
            }
        }
        out.into_values().collect()
    }

    /// 一张卡的「相关衍生卡」，按角色分组（TS 的 `relatedGroupsOf`）。
    #[must_use]
    pub fn related_groups(&self, card_id: &str) -> RelatedGroups {
        let base = self.get_by_alias(card_id);
        let parent_idxs = self.related_parents_of(card_id, base);
        let token_idxs = self.related_tokens_of(card_id, base);
        let mut parents: Vec<CardData> = parent_idxs
            .iter()
            .map(|i| self.index.cards[*i].clone())
            .collect();
        parents.sort_by(compare_by_cost_then_name);
        let parent_ids: IndexSet<&str> = parents.iter().map(|c| c.id.as_str()).collect();
        let mut tokens: Vec<CardData> = token_idxs
            .iter()
            .map(|i| self.index.cards[*i].clone())
            .filter(|c| !parent_ids.contains(c.id.as_str()))
            .collect();
        tokens.sort_by(compare_by_cost_then_name);
        RelatedGroups { parents, tokens }
    }
}

/// 多个候选衍生关系文件按 mtime 择优（TS `loadRelated` 的纯逻辑部分）。
///
/// 现有快照没有版本元数据，因此在全部合法候选（[`related::is_valid_related_data`]，构筑事实必填）中
/// 按 mtime 选最新者；同 mtime 保持传入优先级。时钟漂移的未来文件按「刚更新」处理（钳到 `now_ms`）。
#[must_use]
pub fn pick_newest_related(candidates: &[(Value, i64)], now_ms: i64) -> Option<RelatedData> {
    let mut best: Option<(RelatedData, i64)> = None;
    for (parsed, raw_mtime) in candidates {
        if !related::is_valid_related_data(parsed) {
            continue;
        }
        let Ok(data) = serde_json::from_value::<RelatedData>(parsed.clone()) else {
            continue;
        };
        if data.children.is_empty() && data.parents.is_empty() {
            continue;
        }
        let mtime = (*raw_mtime).min(now_ms);
        if best.as_ref().is_none_or(|(_, m)| mtime > *m) {
            best = Some((data, mtime));
        }
    }
    best.map(|(data, _)| data)
}

/* ═══════════════════════ hm_core::CardsDb 实现 ═══════════════════════ */

impl hm_core::CardsDb for CardsDb {
    /* 下面的转发都调到**同名固有方法**上（固有方法优先于 trait 方法解析），
    不会自递归；语义与 TS `archive/electron-ts:src/main/cards.ts` 的同名方法逐条对应。 */

    fn get(&self, card_id: &str) -> Option<&CardData> {
        self.get(card_id)
    }

    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        self.get_by_alias(card_id)
    }

    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        self.get_by_dbf(dbf_id)
    }

    /// 衍生关系组（TS `relatedGroupsOf`：`{ parents, tokens }`）。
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
        // H-103：只认卡表**确定**就是 [`PAST_SETS_BUILD`]（`CardIndex::exact_build`，CDB-4 口径：随包快照 /
        // 按 build 目录下载 / meta 证明正文），不看 [`CardsDb::build`]——按 `latest/` 别名下载的卡表 `build`
        // 只是保守估计，估计值恰好是 256589 而卡表不是时，系列成员与 Q26 的旧版本排除名单都对不上，池会缺牌
        // 或多牌；继承（CDB-2）只证明记录相同的那些牌的事实，不证明整张卡表的系列成员与该 build 一致。
        // 拿不准就不给（U-7）。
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

    /// 这**一组**候选属于哪个 Firestone 具名池（TS `specialPoolKey(ids)`）。
    fn special_pool_key(&self, ids: &[&str]) -> Option<String> {
        self.special_pool_key_of(ids)
    }

    fn is_standard_set(&self, set: &str) -> bool {
        self.is_standard_set_opt(Some(set))
    }

    /// 赛季名单健康时按 [`Self::arena_sets`] 下结论；哨兵报了名单外的新系列（名单可能过期）或最近一次派生
    /// 出错时拿不准，计数器门控照旧显示。
    fn arena_set_legality(&self, set: &str) -> Option<bool> {
        if self.index.arena_sentinel.degraded || self.arena_sets_state.last_error.is_some() {
            return None;
        }
        Some(self.is_arena_set_opt(Some(set)))
    }

    /* `name_of` 用 trait 的默认实现（别名查表取名，查不到回落 cardId）。 */

    fn bg_minions_by_tier(&self) -> BgMinionPool {
        self.bg_minions_by_tier()
    }
}

/* ═══════════════════════ 内部类型与工具 ═══════════════════════ */

/* ═══════════════════════ 分段加载（AR-02） ═══════════════════════ */

/// 分段操作要借用卡库的那把「锁」。
///
/// AR-02：`load` / `refresh_standard_sets` / `refresh_related` 以前整段在 `RwLock` 写锁内跑，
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
    /// 补充事实的来源（CDB-4 / CDB-2）：随包快照就是它的 build；缓存要 meta 证明正文就是 build，或记着与
    /// 这份正文对得上的继承比对。
    facts: FactsSource,
    /// 随包快照顶替了 build 更旧的用户缓存（B4-09）：装上后立即落成用户缓存。
    supersedes_cache: bool,
    /// 卡表本体（磁盘形态）。
    cards: Vec<CardDataWire>,
    validator: Option<CardsValidator>,
}

#[derive(Debug)]
enum CardsDownload {
    NotModified(CardsValidator),
    Updated {
        cards: Vec<CardDataWire>,
        stamp: Option<i64>,
        validator: Option<CardsValidator>,
        /// 继承比对要用的原始记录；卡表就是审阅过的 build 时不取。
        records: Option<Vec<CardRecord>>,
    },
}

/// 下载到的卡表与上一份审阅过的 build 的比对（CDB-2）。
#[derive(Debug)]
enum Comparison {
    /// 卡表就是审阅过的 build，或没有可比的。
    NotNeeded,
    /// 比过了，随 meta 落盘；`changed` 为 `None`：数据源没有那份卡表，审阅 build 换掉之前不再试。
    Done {
        from: i64,
        changed: Option<Vec<String>>,
    },
    /// 这次没比成：不留 validator，下回整份重下再比。
    Retry,
}

/// 卡表下载的条数劣化闸门（B4-19）：新卡表不足当前同语言卡库的这个比例即拒收、保留旧库。
pub const CARDS_DOWNLOAD_MIN_RATIO: f64 = 0.9;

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
    fn host_error(&self) -> hm_core::types::HostErrorVM {
        let kind = match self {
            Self::Http(e) => e.err_kind(),
            _ => hm_core::err_kind::ErrKind::Other,
        };
        hm_core::types::HostErrorVM {
            kind,
            detail: self.to_string(),
        }
    }
}

/// 卡表缓存文件名里的版本号；卡表形态变了就加一（v7：`card-support-questions.md` Q21 的 `elite`）。
const CARDS_CACHE_VERSION: u32 = 7;

/// 同语言旧版本的卡表缓存（`cards-<locale>-v<N>.json` 与 `.meta.json`，N 不是 [`CARDS_CACHE_VERSION`]）不会再被读，
/// 读本地时删掉；缓存能重新下载，不留 `.corrupt-*` 备份（复审 H-82）。
fn prune_stale_cache_versions(dir: &Path, locale: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let prefix = format!("cards-{locale}-v");
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(rest) = name
            .strip_prefix(&prefix)
            .and_then(|r| r.strip_suffix(".json"))
        else {
            continue;
        };
        let version = rest.strip_suffix(".meta").unwrap_or(rest);
        if version
            .parse::<u32>()
            .is_ok_and(|v| v != CARDS_CACHE_VERSION)
        {
            if let Err(err) = std::fs::remove_file(entry.path()) {
                tracing::debug!("[cards] stale cache {name} not removed: {err}");
            }
        }
    }
}

impl CardsLoadPlan {
    /// 读本地数据（**无锁**）：损坏的缓存文件就地删除（自愈），与旧 `load_local_data` 同序；同语言旧版本的缓存一并删掉。
    fn read_local(&self) -> Option<LocalCardsRead> {
        if let Some(dir) = self.cache.parent() {
            prune_stale_cache_versions(dir, &self.locale);
        }
        if let Some(cached) = read_cached_cards(&self.cache, read_cache_meta_at(&self.meta), |b| {
            self.sources.hsjson_build_cards_url(b, &self.locale)
        }) {
            let build = cached.build;
            // B4-09：随包快照比缓存新（较久没联网后升级了 HearthMate，而启动探测 / 下载又失败）
            // 就改用随包——旧实现有缓存就不看随包，离线时旧缓存永远压过更新的随包快照
            if let Some(cached_build) = build {
                let bundled =
                    peek_bundled_snapshot_build(self.bundled_dir.as_deref(), &self.locale);
                if bundled.is_some_and(|b| b > cached_build) {
                    if let Some(snapshot) =
                        load_bundled_snapshot_at(self.bundled_dir.as_deref(), &self.locale)
                    {
                        tracing::info!(
                            "[cards] 随包卡库 build {} 新于缓存 {cached_build}，改用随包",
                            snapshot.build
                        );
                        return Some(LocalCardsRead {
                            source: CardsDbSource::Bundled,
                            build: Some(snapshot.build),
                            facts: FactsSource::exact(Some(snapshot.build)),
                            supersedes_cache: true,
                            cards: snapshot.cards,
                            validator: None,
                        });
                    }
                }
            }
            if build.is_none() {
                if let Some(bundled) = self.bundled_over_unstamped(cached.cards.len()) {
                    return Some(bundled);
                }
            }
            return Some(LocalCardsRead {
                source: CardsDbSource::Cache,
                build,
                facts: cached.facts,
                supersedes_cache: false,
                cards: cached.cards,
                validator: cached
                    .validator
                    .filter(|v| v.locale == self.locale && v.build == build),
            });
        }
        let snapshot = load_bundled_snapshot_at(self.bundled_dir.as_deref(), &self.locale)?;
        Some(LocalCardsRead {
            source: CardsDbSource::Bundled,
            build: Some(snapshot.build),
            facts: FactsSource::exact(Some(snapshot.build)),
            supersedes_cache: false,
            cards: snapshot.cards,
            validator: None,
        })
    }

    /// 缓存说不出 build（meta 缺失或没盖章）时按张数与随包快照比（真机验收 H-4）：卡只增不减，张数少的
    /// 那份是更早的 build——随包更多就改用随包并落成带 build 的缓存。旧口径这类缓存一律压过随包
    /// （B4-09 只比得了有 build 的缓存）：实测切到英文后 35807 张的旧缓存压过 36022 张的随包快照。
    fn bundled_over_unstamped(&self, cached: usize) -> Option<LocalCardsRead> {
        let snapshot = load_bundled_snapshot_at(self.bundled_dir.as_deref(), &self.locale)?;
        let bundled = snapshot.cards.len();
        if bundled <= cached {
            return None;
        }
        tracing::info!(
            "[cards] 缓存没有 build 记录（{cached} 张），随包卡库 build {} 有 {bundled} 张，改用随包",
            snapshot.build
        );
        Some(LocalCardsRead {
            source: CardsDbSource::Bundled,
            build: Some(snapshot.build),
            facts: FactsSource::exact(Some(snapshot.build)),
            supersedes_cache: true,
            cards: snapshot.cards,
            validator: None,
        })
    }

    /// 线上当前 build 号：8 KB 的目录索引，一次尝试 + 短超时（**无锁**）。
    fn fetch_latest_build(&self, http: &dyn HttpClient) -> Option<i64> {
        self.probe_latest_build(http).0
    }

    /// [`Self::fetch_latest_build`] 的完整形态：另报这次探测是否**根本没连上**（本端超时 / 传输层失败——
    /// 断网、代理指向死端口、被阻断；服务端回了任何 HTTP 状态都不算）。
    fn probe_latest_build(&self, http: &dyn HttpClient) -> (Option<i64>, bool) {
        let req = HttpRequest::new(
            self.sources.hsjson_latest_index_url(),
            LATEST_INDEX_MAX_BYTES,
            self.fetch_timeout.min(Duration::from_millis(8_000)),
        );
        match http.fetch_bytes_limited(&req) {
            Ok(body) => (parse_hsjson_build(&String::from_utf8_lossy(&body)), false),
            Err(e) => (
                None,
                matches!(e, HttpError::Timeout | HttpError::Network(_)),
            ),
        }
    }

    /// 从 HearthstoneJSON 下载并裁剪为 `CardData` 列表（**无锁**）。返回卡表与它**确定**对应的 build。
    ///
    /// IR-C-09-r1（2026-09-24 线上核对）：`latest/` 别名与目录索引在 CDN 上各自缓存
    /// （`max-age=60, stale-while-revalidate=1800`；实抓到索引 `REVALIDATED` 的同时别名卡表
    /// `UPDATING`、`age: 284`，即正拿旧副本应答），上游发布也要先传 build 目录、约 3 s 后才拷到
    /// `latest/`。所以「按别名下载、再探一次索引盖章」会把旧卡表盖成新 build，之后直到下一个 build
    /// 都不再更新。知道线上 build 时改取**该 build 的目录**（`/v1/<build>/<locale>/cards.json`，
    /// `max-age=600, s-maxage=60`，无 stale 应答），返回 `Some(build)`。
    ///
    /// 镜像没有逐 build 目录（403 / 404）或 build 未知时回落到 `latest/` 别名，返回 `None`，由调用方
    /// 按下载前后两次探测保守盖章。其它失败（超时 / 断网 / 5xx）直接报错，不再多等一轮别名。
    fn download(
        &self,
        http: &dyn HttpClient,
        build: Option<i64>,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<CardsDownload, CardsDownloadError> {
        let latest_url = self.sources.hsjson_cards_url(&self.locale);
        let (response, url, stamp) = match build {
            Some(build) => {
                let url = self.sources.hsjson_build_cards_url(build, &self.locale);
                match self.fetch_cards_response(http, &url, Some(build), progress) {
                    Ok(response) => (response, url, Some(build)),
                    Err(HttpError::Status(status @ (403 | 404))) => {
                        tracing::info!(
                            "[cards] 数据源没有 build {build} 的目录（HTTP {status}），改取 latest 别名"
                        );
                        let response =
                            self.fetch_cards_response(http, &latest_url, Some(build), progress)?;
                        (response, latest_url, None)
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            None => {
                let response = self.fetch_cards_response(http, &latest_url, None, progress)?;
                (response, latest_url, None)
            }
        };
        if response.status == 304 {
            let mut validator = self
                .validator
                .as_ref()
                .filter(|v| v.matches(&url, &self.locale, build))
                .cloned()
                .ok_or(CardsDownloadError::NotModifiedWithoutCache)?;
            validator.etag = response.etag.or(validator.etag);
            validator.last_modified = response.last_modified.or(validator.last_modified);
            return Ok(CardsDownload::NotModified(validator));
        }
        if !(200..300).contains(&response.status) {
            return Err(HttpError::Status(response.status).into());
        }
        let json: Value = serde_json::from_slice(&response.body)?;
        let cards = map_hsjson_cards(&json)?;
        let records = (!stamp.is_some_and(mechanics::covers_build))
            .then(|| mechanics::card_records(json))
            .flatten();
        let validator =
            (response.etag.is_some() || response.last_modified.is_some()).then(|| CardsValidator {
                url,
                locale: self.locale.clone(),
                build,
                etag: response.etag,
                last_modified: response.last_modified,
                cache_hash: String::new(),
            });
        Ok(CardsDownload::Updated {
            cards,
            stamp,
            validator,
            records,
        })
    }

    /// 下载到的卡表的补充事实（CDB-2）：卡表就是审阅过的 build 时直接用；否则取上一份审阅过的 build 的同语言
    /// 记录（按 build 目录）逐卡比对，记录相同的卡沿用它的事实。
    fn download_facts(
        &self,
        http: &dyn HttpClient,
        stamp: Option<i64>,
        records: Option<Vec<CardRecord>>,
    ) -> (FactsSource, Comparison) {
        if let Some(build) = stamp.filter(|b| mechanics::covers_build(*b)) {
            return (FactsSource::Exact(build), Comparison::NotNeeded);
        }
        let (Some(records), Some(from)) = (records, mechanics::inheritance_source()) else {
            return (FactsSource::Unknown, Comparison::NotNeeded);
        };
        let req = HttpRequest::new(
            self.sources.hsjson_build_cards_url(from, &self.locale),
            CARDS_JSON_MAX_BYTES,
            self.fetch_timeout,
        )
        .with_attempts(self.download_max_attempts, self.download_retry_base_delay);
        let reviewed = match http.fetch_bytes_limited(&req) {
            Ok(body) => serde_json::from_slice(&body)
                .ok()
                .and_then(mechanics::card_records),
            Err(HttpError::Status(403 | 404)) => None,
            Err(error) => {
                tracing::warn!(
                    "[cards] 取 build {from} 的卡表做补充事实比对失败，下次整份重下再比：{error}"
                );
                return (FactsSource::Unknown, Comparison::Retry);
            }
        };
        let Some(reviewed) = reviewed else {
            tracing::warn!("[cards] 数据源没有 build {from} 的可用卡表，补充事实未知");
            return (
                FactsSource::Unknown,
                Comparison::Done {
                    from,
                    changed: None,
                },
            );
        };
        let changed = mechanics::changed_cards(&records, reviewed);
        tracing::info!(
            "[cards] 卡表不是审阅过的 build：沿用 build {from} 的补充事实，{} 张新卡或改过的卡事实未知",
            changed.len()
        );
        (
            FactsSource::Inherit {
                from,
                changed: changed.clone(),
            },
            Comparison::Done {
                from,
                changed: Some(changed.into_iter().collect()),
            },
        )
    }

    /// 取一份卡表正文（带重试与读体进度，**无锁**）。
    fn fetch_cards_response(
        &self,
        http: &dyn HttpClient,
        url: &str,
        build: Option<i64>,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<crate::net::http_client::HttpResponse, HttpError> {
        let mut req = HttpRequest::new(url, CARDS_JSON_MAX_BYTES, self.fetch_timeout)
            .with_attempts(self.download_max_attempts, self.download_retry_base_delay);
        if let Some(validator) = self
            .validator
            .as_ref()
            .filter(|v| v.matches(url, &self.locale, build))
        {
            if let Some(etag) = &validator.etag {
                req = req.with_header("If-None-Match", etag);
            } else if let Some(modified) = &validator.last_modified {
                req = req.with_header("If-Modified-Since", modified);
            }
        }
        http.fetch_response_limited_with_progress(&req, progress)
    }

    /// mtime TTL：只在探测不到 build 号时兜底（**无锁**）。
    fn cache_is_fresh(&self) -> bool {
        let Ok(meta) = std::fs::metadata(&self.cache) else {
            return false;
        };
        let Some(mtime) = file_mtime_ms(&meta) else {
            return false;
        };
        is_card_cache_fresh(mtime, system_now_ms(), self.cache_ttl_ms)
    }

    /// 落盘卡表 + build 元数据（**无锁**）。
    ///
    /// `exact`：卡表确定就是 `build`（按 build 目录下载 / 随包快照）。只有这时 meta 才记正文摘要，
    /// 读回时据此把 `build` 当补充事实的版本（CDB-4）；按 `latest/` 别名下载的只盖比新旧用的 build。
    /// `comparison`：与上一份审阅过的 build 的比对，连同正文摘要记进 meta（CDB-2）。
    fn persist(
        &self,
        raw: &[CardDataWire],
        build: Option<i64>,
        exact: bool,
        comparison: Comparison,
        validator: &mut Option<CardsValidator>,
    ) -> Result<(), crate::fs::FsError> {
        // 先写正文，失败时旧 meta 不动；只有对应正文已经落盘才提交 validator。正文可再生：
        // 读回校验不过即删掉重下，meta 按正文摘要核对，不付 fsync。
        let bytes = crate::fs::to_json_bytes(&raw, None)?;
        let hash = hm_core::util::sha256_hex(&bytes);
        if let Some(v) = validator {
            v.cache_hash.clone_from(&hash);
        }
        crate::fs::write_file_atomic(&self.cache, &bytes, crate::fs::AtomicWriteOptions::fast())?;
        let facts_inherit = match comparison {
            Comparison::Done { from, changed } => Some(FactsInherit {
                from,
                body_sha256: hash.clone(),
                changed,
            }),
            Comparison::NotNeeded | Comparison::Retry => None,
        };
        self.persist_meta(
            build,
            validator.clone(),
            exact.then_some(hash),
            facts_inherit,
        )
    }

    fn persist_meta(
        &self,
        build: Option<i64>,
        validator: Option<CardsValidator>,
        body_sha256: Option<String>,
        facts_inherit: Option<FactsInherit>,
    ) -> Result<(), crate::fs::FsError> {
        let meta = CardsCacheMeta {
            v: CARDS_META_VERSION,
            build,
            fetched_at: Some(system_now_ms()),
            validator,
            body_sha256,
            facts_inherit,
        };
        super::write_json_atomic(&self.meta, &meta)
    }
}

/// 缓存卡表连同它的 meta（[`read_cards_cache_body`] 的口径）。
#[derive(Debug)]
struct CachedCards {
    cards: Vec<CardDataWire>,
    build: Option<i64>,
    /// 补充事实的来源：meta 证明正文就是审阅过的 `build`（CDB-4），或记着与这份正文对得上的继承比对（CDB-2）；
    /// 否则未知。
    facts: FactsSource,
    validator: Option<CardsValidator>,
}

/// meta 与正文分别原子写：正文提交后 meta 写入失败时，旧 meta 的 validator 与 build 都不能套在新正文上，
/// 所以两者都按正文摘要核对。validator 对不上就作废；`build` 照旧用于比新旧，但只有证明卡表就是这个 build
/// 才当补充事实的版本：meta 记的正文摘要一致，或摘要一致的 validator 来自这个 build 的目录（`build_url`）。
/// 继承比对同样要正文摘要一致，且比的是当前的继承来源；比对缺失或过时（审阅 build 已换）时作废 validator，
/// 让下一次下载整份重下、重新比对。
fn read_cached_cards(
    cache: &Path,
    meta: Option<CardsCacheMeta>,
    build_url: impl Fn(i64) -> String,
) -> Option<CachedCards> {
    let wants_hash = meta.as_ref().is_some_and(|m| {
        m.validator.is_some() || m.body_sha256.is_some() || m.facts_inherit.is_some()
    });
    let (cards, hash) = read_cards_cache_body(cache, wants_hash)?;
    let (build, validator, body_sha256, facts_inherit) = meta
        .map_or((None, None, None, None), |m| {
            (m.build, m.validator, m.body_sha256, m.facts_inherit)
        });
    let validator = validator.filter(|v| hash.as_deref() == Some(v.cache_hash.as_str()));
    let exact = (body_sha256.is_some() && body_sha256 == hash)
        || validator
            .as_ref()
            .zip(build)
            .is_some_and(|(v, b)| v.build == Some(b) && v.url == build_url(b));
    let facts = match build.filter(|b| exact && mechanics::covers_build(*b)) {
        Some(build) => Some(FactsSource::Exact(build)),
        None => facts_inherit
            .filter(|f| {
                hash.as_deref() == Some(f.body_sha256.as_str())
                    && mechanics::inheritance_source() == Some(f.from)
            })
            .map(|f| match f.changed {
                Some(changed) => FactsSource::Inherit {
                    from: f.from,
                    changed: changed.into_iter().collect(),
                },
                None => FactsSource::Unknown,
            }),
    };
    Some(CachedCards {
        cards,
        build,
        validator: validator.filter(|_| facts.is_some()),
        facts: facts.unwrap_or(FactsSource::Unknown),
    })
}

/// 读一份 `cards-*.json` 缓存正文；缺失返回 `None`，解析 / 校验失败删除坏文件后返回 `None`（自愈）。
/// `with_hash` 时一并算出正文的 SHA-256（与 [`CardsLoadPlan::persist`] 记下的同口径）。
///
/// B4-12：**读失败（I/O）不删**——杀软 / 共享冲突占用一次就删掉 6.5 MB 缓存、整份重下，
/// 旧实现把读失败与内容损坏混为一谈。读按字节 + 退避重试，有损解码。
fn read_cards_cache_body(
    cache: &Path,
    with_hash: bool,
) -> Option<(Vec<CardDataWire>, Option<String>)> {
    if !cache.exists() {
        return None;
    }
    let text = match crate::fs::read_text_file_with_retry(cache) {
        Ok(read) => read.text,
        Err(error) => {
            tracing::warn!(
                "[cards] 卡库缓存读取失败（保留文件，下次再读）：{} {error}",
                cache.display()
            );
            return None;
        }
    };
    let hash = with_hash.then(|| hm_core::util::sha256_hex(text.as_bytes()));
    // 直接反序列化成类型化结构（IR2-H-10）：旧实现先整棵 `serde_json::Value` 校验、再 `from_value`
    // 二次反序列化，读盘瞬时文本 + Value 树 + 类型化三份并存（卡库常驻数十 MB 的量级）
    match serde_json::from_str::<Vec<CardDataWire>>(&text) {
        Ok(cards) if super::valid_wire_cards(&cards) => Some((cards, hash)),
        _ => {
            crate::fs::remove_file_logged(cache, "[cards] 删除读不懂的卡库缓存");
            None
        }
    }
}

/// 缓存元数据（build 号）；缺失 / 损坏返回 `None`。
fn read_cache_meta_at(meta_path: &Path) -> Option<CardsCacheMeta> {
    let text = std::fs::read_to_string(meta_path).ok()?;
    let parsed: Value = serde_json::from_str(&text).ok()?;
    let o = parsed.as_object()?;
    if o.get("v").and_then(Value::as_i64) != Some(CARDS_META_VERSION) {
        return None;
    }
    let build = o
        .get("build")
        .and_then(Value::as_i64)
        .filter(|b| *b > 0 && *b <= 9_007_199_254_740_991);
    Some(CardsCacheMeta {
        v: CARDS_META_VERSION,
        build,
        fetched_at: o.get("fetchedAt").and_then(Value::as_i64),
        validator: o
            .get("validator")
            .and_then(|v| serde_json::from_value::<CardsValidator>(v.clone()).ok()),
        body_sha256: o
            .get("bodySha256")
            .and_then(Value::as_str)
            .map(str::to_owned),
        facts_inherit: o
            .get("factsInherit")
            .and_then(|v| serde_json::from_value::<FactsInherit>(v.clone()).ok()),
    })
}

/// 随包的拼装统计快照（`card-support-questions.md` Q3）；读不到或形状不对时为空，拼装候选回落到卡面规则。
fn load_assemble_pools(dir: &Path) -> AssemblePools {
    let path = dir.join(assemble_pools::SNAPSHOT_FILE);
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(
                    "[cards] assemble pools snapshot unreadable: {} {err}",
                    path.display()
                );
            }
            return AssemblePools::default();
        }
    };
    let reader = flate2::read::GzDecoder::new(std::io::BufReader::new(file));
    match serde_json::from_reader::<_, Value>(reader) {
        Ok(raw) => AssemblePools::from_snapshot(&raw),
        Err(err) => {
            tracing::warn!(
                "[cards] assemble pools snapshot unreadable: {} {err}",
                path.display()
            );
            AssemblePools::default()
        }
    }
}

/// 只看随包快照的 build 号（B4-09）：解压开头 4 KB、找头部的 `"locale"` 与 `"build"`，
/// 不解析整份卡表——每次有缓存的启动都要比一次，不能多付一次完整解压。
fn peek_bundled_snapshot_build(dir: Option<&Path>, locale: &str) -> Option<i64> {
    use std::io::Read as _;
    let file = dir?.join(cards_snapshot_file_name(locale));
    let handle = std::fs::File::open(file).ok()?;
    let mut head = Vec::new();
    flate2::read::GzDecoder::new(handle)
        .take(4096)
        .read_to_end(&mut head)
        .ok()?;
    let text = String::from_utf8_lossy(&head);
    let field = |name: &str| -> Option<&str> {
        let at = text.find(&format!("\"{name}\":"))? + name.len() + 3;
        Some(text[at..].trim_start())
    };
    let locale_ok = field("locale")?.starts_with(&format!("\"{locale}\""));
    let digits: String = field("build")?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    locale_ok.then(|| digits.parse().ok()).flatten()
}

/// 首装离线兜底（D1）：解压随包裁剪快照，卡名立即可用。
fn load_bundled_snapshot_at(dir: Option<&Path>, locale: &str) -> Option<snapshot::CardsSnapshot> {
    let dir = dir?;
    let file = dir.join(cards_snapshot_file_name(locale));
    let gz = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!("[cards] bundled snapshot unreadable: {err}");
            }
            return None;
        }
    };
    let plain = match gunzip_limited(&gz, CARDS_JSON_MAX_BYTES) {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!("[cards] bundled snapshot unreadable: {err}");
            return None;
        }
    };
    let text = String::from_utf8_lossy(&plain);
    match snapshot::decode_cards_snapshot(&text) {
        Some(s) if s.locale == locale => Some(s),
        _ => {
            tracing::warn!("[cards] bundled snapshot rejected (locale {locale})");
            None
        }
    }
}

/// 在锁外建好的整份索引（[`CardsDb::install_index`] 在锁内一次换上）。
#[derive(Debug, Default)]
struct CardIndex {
    cards: Vec<CardData>,
    /// 逐卡的补充事实来源（与 `cards` 同下标）。
    facts: Vec<MechanicFacts>,
    /// 补充事实来自哪个审阅过的 build（[`CardsDb::facts_build`]）。
    facts_build: Option<i64>,
    /// 卡表**确定**就是哪个审阅过的 build（CDB-4 口径：随包快照、按 build 目录下载、meta 证明正文，即补充事实
    /// 来源是 `FactsSource::Exact`）。按 `latest/` 别名下载、`build` 只是保守估计的卡表，以及继承（CDB-2）与
    /// 未知事实的卡表都是 `None`——`facts_build` 在继承时也写成审阅 build，分不出两者，过去系列池只认这里（H-103）。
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

/// token 命名兜底的反向索引（P2-21a）：id 中每个小写 `t` 之前的前缀 → 以
/// `<前缀>t…` 命名的非魔法效果卡。`t` 之后只允许短小写 / 数字尾巴（D-31）。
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

/// 组卡器搜索索引（D-20）：只含可放入构筑主牌的卡面，字段大小写化一次。
fn build_search_index(cards: &[CardData]) -> Vec<SearchEntry> {
    cards
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is_constructed_card() && c.dbf_id != 0)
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

/// 分段加载（AR-02）：与旧的整段 `load` 逐步同义，但**每次持锁只做内存操作**。
///
/// | 段 | 持锁 | 做什么 |
/// | --- | --- | --- |
/// | plan | 是 | 记目标语言、取路径与超时 |
/// | 读本地 | 否 | v7 → 随包快照；坏文件就地删 |
/// | 建索引 | 否 | [`CardIndex::build`] |
/// | commit 本地 | 是 | 换索引 + `mark_loaded` |
/// | 探 build | 否 | 8 KB 目录索引（有本地数据时：决定要不要下载） |
/// | 标 `Downloading` | 是 | 读者此刻能看到「下载中」（此后一定出网下载） |
/// | 补探 build | 否 | 强制刷新 / 无本地数据：选取哪个 build 目录 |
/// | 下载 + 重探 build + 建索引 | 否 | 最长 3×15 s |
/// | commit 下载 | 是 | 换索引 + `mark_loaded(Network)` |
/// | 落盘 | 否 | 卡表 + meta，结果回锁内记账 |
///
/// 并发的两次 load 由 CardsService 的加载闸串行；本函数不自带互斥，
/// 以免读者被加载者挡住。
///
/// 返回卡表有没有换（装了新索引）：`false` 时工作库的卡表原样，调用方不必换只读快照、不必重推
/// 引擎（IR-C-09：追版本刷新每 30 min 一轮，旧实现每轮都换快照，引擎池缓存全作废）。
pub fn load_cards_phased<A: CardsDbAccess + ?Sized>(
    db: &A,
    http: &dyn HttpClient,
    locale: &str,
    force_download: bool,
    mut progress: impl FnMut(u64, Option<u64>),
) -> bool {
    let mut plan = db.with_db(|d| d.begin_load(locale));

    // 已按这个语言装好时先探 build，不重读缓存。线上更旧或离线保留内存；相同 build
    // 也条件复核（IR-C-09-r2：同号可能重传），304 保留索引，200 仍过完整校验。
    // B2-09 的追版本刷新每 30 min 一轮：HSJSON 没为某个客户端热修 build 单独发布、或暂时连不上时，
    // 旧实现每轮都整份重读约 10 MB 缓存、重建索引、换只读快照、重推引擎（池缓存全作废）。
    let mut skip_local = force_download;
    // 本轮探到的线上 build（外层 `Some` = 这一轮探过；内层 `None` = 探测失败）。下载按它的 build 目录取
    // （IR-C-09-r1），不拿上一轮留下的 `latest_build`（CR-35：会话中途可能已换了补丁）。
    let mut probed: Option<Option<i64>> = None;
    if !force_download {
        let loaded_build = db.with_db(|d| {
            (d.status == CardsDbStatus::Ready
                && d.loaded_locale.as_deref() == Some(locale)
                && !d.index.cards.is_empty())
            .then_some(d.build)
            .flatten()
        });
        if let Some(build) = loaded_build {
            let latest = plan.fetch_latest_build(http);
            match latest {
                Some(latest) if latest >= build => {
                    db.with_db(|d| d.latest_build = Some(latest));
                    probed = Some(Some(latest));
                    skip_local = true;
                }
                Some(latest) => {
                    db.with_db(|d| {
                        d.latest_build = Some(latest);
                        d.error = None;
                    });
                    return false;
                }
                None => {
                    db.with_db(|d| d.latest_build = None);
                    return false;
                }
            }
        }
    }

    let local = if skip_local { None } else { plan.read_local() };
    if let Some(local) = local {
        plan.validator = local.validator.clone();
        let bundled_cards = (local.source == CardsDbSource::Bundled).then(|| local.cards.clone());
        let index = CardIndex::build(local.cards, &local.facts);
        db.with_db(|d| {
            d.install_index(index, locale);
            d.mark_loaded(local.source, local.build);
            d.card_validator = local.validator;
        });
        // B4-09：随包顶替了更旧的缓存——立刻落成用户缓存，离线也不再回到旧缓存
        if local.supersedes_cache {
            if let Some(cards) = bundled_cards.as_ref() {
                let result =
                    plan.persist(cards, local.build, true, Comparison::NotNeeded, &mut None);
                db.with_db(|d| d.note_persist(result));
            }
        }
        // 过期判定（D2）：以 HearthstoneJSON 的 build 号为准；探测不到才回落 mtime TTL。
        // 本地 build 高于线上时保留缓存；相同 build 继续条件复核。build 号就是客户端 build、
        // 随发布单调增长（2026-09-24 核对：近 45 个 build 的发布时刻与号码同序）；线上比本地旧只会是
        // CDN 拿旧索引应答（`stale-while-revalidate=1800`）或镜像落后，这时去下载只会换回更旧的卡表
        // （与上面「已装好先探 build」同口径）。
        let latest = plan.fetch_latest_build(http);
        probed = Some(latest);
        // 随包快照没有可信 mtime，探测失败时一律当过期继续尝试下载。
        let fresh_by_mtime =
            latest.is_none() && local.source != CardsDbSource::Bundled && plan.cache_is_fresh();
        db.with_db(|d| d.latest_build = latest);
        let current = match latest {
            None => fresh_by_mtime,
            Some(latest) => local.build.is_some_and(|b| b > latest),
        };
        if current {
            // 随包快照不低于线上 build：落成用户缓存，之后启动不必再解压一遍。
            if let Some(cards) = bundled_cards {
                let result =
                    plan.persist(&cards, local.build, true, Comparison::NotNeeded, &mut None);
                db.with_db(|d| d.note_persist(result));
            }
            return true;
        }
    }

    // 走到这里就一定下载：**先**标 `Downloading`、报 0 字节，再补探 build（int-r6）。
    // 补探只是在选取哪个 build 目录，属于下载这一段。先探再标的话，强制刷新 / 无本地数据时，
    // 界面在这次出网（最长 8 s 超时）期间停在旧状态：点「重试」后「卡牌数据错误」原样挂着，
    // 无本地数据时停在 idle；帧也要等补探结束才广播。这与「一开始下载就看得到」
    // （C2-06 / AR-02）不一致。
    db.with_db(|d| {
        d.status = CardsDbStatus::Downloading;
        d.mark_changed();
    });
    progress(0, None);

    // 要下载哪个 build：本轮还没探过（强制刷新 / 无本地数据）就先探一次
    let target = match probed {
        Some(latest) => latest,
        None => {
            let (latest, unreachable) = plan.probe_latest_build(http);
            if latest.is_some() {
                db.with_db(|d| d.latest_build = latest);
            }
            // 真机验收 H-2（M26）：同一数据源的目录索引都没连上（断网 / 代理指向死端口 / 被阻断）时，卡表正文
            // 大概率同样连不上——只试一次，不再按 3 次 + 退避等满；「刷新卡牌数据」尽快落到失败与短因上
            // （旧口径断网时状态行在「正在加载卡牌数据…」停 20 s 以上）。探测有应答（含 4xx / 5xx）照旧重试
            if unreachable {
                plan.download_max_attempts = 1;
            }
            latest
        }
    };

    let downloaded = plan
        .download(http, target, &mut progress)
        .and_then(|download| {
            let CardsDownload::Updated { cards: raw, .. } = &download else {
                return Ok(download);
            };
            // B4-19：条数劣化闸门——HSJSON 某次发布不完整（合法 JSON、卡数骤减）时整份替换会让
            // 大量卡名退化成 cardId 直到下个 build；不足当前同语言卡库的 90% 即拒收、保留旧库
            let current = db.with_db(|d| {
                if d.loaded_locale.as_deref() == Some(locale) {
                    d.index.cards.len()
                } else {
                    0
                }
            });
            match snapshot_regression("card table", raw.len(), current, CARDS_DOWNLOAD_MIN_RATIO) {
                Some(reason) => Err(CardsDownloadError::Regression(reason)),
                None => Ok(download),
            }
        });
    match downloaded {
        Ok(CardsDownload::NotModified(validator)) => {
            // 正文没变：上一份 meta 记的正文摘要与继承比对仍属于它（同一 build 才有 304，validator 按 build 匹配）
            let (body_sha256, facts_inherit) = read_cache_meta_at(&plan.meta)
                .filter(|m| m.build == validator.build)
                .map_or((None, None), |m| (m.body_sha256, m.facts_inherit));
            let result = plan.persist_meta(
                validator.build,
                Some(validator.clone()),
                body_sha256,
                facts_inherit,
            );
            db.with_db(|d| {
                if result.is_ok() {
                    d.card_validator = Some(validator);
                }
                d.note_persist(result);
                d.status = CardsDbStatus::Ready;
                d.error = None;
                d.mark_changed();
            });
            // 冷启动已经装过本地索引；运行中的 304 保持同一 Arc 与发布修订号。
            !skip_local
        }
        Ok(CardsDownload::Updated {
            cards: raw,
            stamp,
            mut validator,
            records,
        }) => {
            // 按 build 目录下载的（IR-C-09-r1）：卡表就是这个 build，直接盖章。
            // 回落到 `latest/` 别名的（build 未知 / 镜像没有逐 build 目录）：下载后**重探**（CR-35：
            // 会话中途上线新补丁再点「刷新卡库」，拿旧值盖章会让下次启动再整份下载一遍）；与下载前探到的
            // 不一致时取**较小**的——下载期间上游换了 build 时别名给的可能仍是旧卡表，盖大号会把它标成新
            // build、直到下一个 build 都不再更新；盖小号最多让下一轮多下一次。都探不到才回落已知值。
            let after = if stamp.is_none() {
                plan.fetch_latest_build(http)
            } else {
                None
            };
            let build = match (stamp, target, after) {
                (Some(build), _, _) => Some(build),
                (None, Some(before), Some(after)) => Some(before.min(after)),
                (None, before, after) => {
                    after.or(before).or_else(|| db.with_db(|d| d.latest_build))
                }
            };
            // 审阅过的 build 只认按 build 目录取到的卡表（CDB-4）：别名卡表盖的 build 只是保守估计，与其它卡表
            // 一样逐卡比对上一份审阅过的 build（CDB-2）
            let (facts, comparison) = plan.download_facts(http, stamp, records);
            if matches!(comparison, Comparison::Retry) {
                validator = None;
            }
            let index = CardIndex::build(raw.clone(), &facts);
            // D-03：先入内存再 best-effort 落盘。
            db.with_db(|d| {
                d.install_index(index, locale);
                d.latest_build = after.or(target).or(build);
                d.mark_loaded(CardsDbSource::Network, build);
            });
            if let Some(v) = &mut validator {
                v.build = build;
            }
            let result = plan.persist(&raw, build, stamp.is_some(), comparison, &mut validator);
            db.with_db(|d| {
                if result.is_ok() {
                    d.card_validator = validator;
                }
                d.note_persist(result);
                d.mark_changed();
            });
            true
        }
        Err(e) => {
            let kept = db.with_db(|d| {
                d.error = Some(e.host_error());
                // 同语言旧数据仍在内存（含内置快照）：刷新失败不降级
                let kept = d.loaded_locale.as_deref() == Some(locale) && !d.index.cards.is_empty();
                if kept {
                    d.status = CardsDbStatus::Ready;
                    d.mark_changed();
                }
                kept
            });
            // 旧卡表原样留着（下载失败 / 被 B4-19 拒收）：卡表没换。读盘的那一段（skip_local 为假时）
            // 已经在上面装过本地索引，那种情况返回 true
            if kept {
                return !skip_local;
            }
            let fallback = read_cached_cards(&plan.cache, read_cache_meta_at(&plan.meta), |b| {
                plan.sources.hsjson_build_cards_url(b, &plan.locale)
            })
            .map(|cached| (CardIndex::build(cached.cards, &cached.facts), cached.build));
            db.with_db(|d| {
                match fallback {
                    Some((index, build)) => {
                        d.install_index(index, locale);
                        d.source = Some(CardsDbSource::Cache);
                        d.build = build;
                        d.status = CardsDbStatus::Ready;
                    }
                    None => d.status = CardsDbStatus::Error,
                }
                d.mark_changed();
            });
            true
        }
    }
}

/// [`CardsDb::load_cache_only`] 的分段版：读文件与建索引都在锁外（AR-02）。
pub fn load_cards_cache_only_phased<A: CardsDbAccess + ?Sized>(db: &A, locale: &str) -> bool {
    let plan = db.with_db(|d| d.begin_load(locale));
    let loaded = read_cached_cards(&plan.cache, read_cache_meta_at(&plan.meta), |b| {
        plan.sources.hsjson_build_cards_url(b, &plan.locale)
    })
    .map(|cached| (CardIndex::build(cached.cards, &cached.facts), cached.build));
    let Some((index, build)) = loaded else {
        return false;
    };
    db.with_db(|d| {
        d.install_index(index, locale);
        d.build = build;
        d.status = CardsDbStatus::Ready;
        d.error = None;
        d.mark_changed();
    });
    true
}

struct CardSetsWrite {
    path: PathBuf,
    cache: sets::CardSetsCache,
}

/// 标准/竞技场共写一份缓存；调用方必须与卡库加载一起串行调度，锁外写盘后才提交持久化 build 章。
fn persist_card_sets<A: CardsDbAccess + ?Sized>(db: &A, job: Option<CardSetsWrite>) {
    let Some(job) = job else { return };
    match super::write_json_atomic(&job.path, &job.cache) {
        Ok(()) => db.with_db(|d| {
            d.standard_sets_build = job.cache.standard_build;
            d.arena_sets_build = job.cache.arena_build;
        }),
        Err(err) => tracing::warn!("[cards] card sets cache persist failed: {err}"),
    }
}

/// 分段派生竞技场系列：锁内更新集合，锁外保存缓存。与标准系列刷新、卡库加载共用调用方的串行闸。
pub fn apply_arena_discover_pool_phased<A: CardsDbAccess + ?Sized>(
    db: &A,
    card_ids: &[String],
) -> bool {
    let (changed, job) = db.with_db(|d| d.commit_arena_discover_pool(card_ids));
    persist_card_sets(db, job);
    changed
}

/// 分段刷新标准系列：判跳过（锁内）→ 抓官网分页（无锁）→ 派生（锁内）→ 落盘（无锁）→ 盖章（锁内）。
///
/// 语义与 [`CardsDb::refresh_standard_sets`] 相同（后者就是走这里）。
/// 调用方须与竞技场系列刷新、卡库加载串行调度，防止两份缓存写入覆盖。
pub fn refresh_standard_sets_phased<A: CardsDbAccess + ?Sized>(
    db: &A,
    http: &dyn HttpClient,
    force: bool,
) -> bool {
    let Some((timeout, retry_delay, api_base)) = db.with_db(|d| {
        d.standard_sets_plan(force)
            .map(|(timeout, delay)| (timeout, delay, d.sources.official_cards_api.clone()))
    }) else {
        return false;
    };
    let fetched = fetch_official_standard_dbf_ids_with(http, &api_base, timeout, retry_delay);
    let (changed, job) = db.with_db(|d| d.commit_standard_sets(fetched));
    persist_card_sets(db, job);
    changed
}

/// 分段刷新衍生卡关系（AR-02）：抓取（无锁）→ 劣化闸门 + 换内存（锁内）→ 落盘（无锁）→ 记账（锁内）。
///
/// 语义与 [`CardsDb::refresh_related`] 相同（后者就是走这里）。
pub fn refresh_related_phased<A: CardsDbAccess + ?Sized>(
    db: &A,
    http: &dyn HttpClient,
    save_to: &Path,
) -> bool {
    let mut reported_page_count: Option<i64> = None;
    let api_base = db.with_db(|d| d.sources.official_cards_api.clone());
    let fetched = related::fetch_related_from_blizzard(http, &api_base, |_page, page_count| {
        reported_page_count.get_or_insert(page_count);
    });
    let accepted = db.with_db(|d| d.commit_related(fetched, reported_page_count));
    let Some((data, changed)) = accepted else {
        return false;
    };
    let result = super::write_json_atomic(save_to, &data);
    db.with_db(|d| match result {
        Ok(()) => d.related_persist_error = None,
        Err(err) => {
            tracing::warn!("[cards] related cache persist failed: {err}");
            d.related_persist_error = Some(err.to_string());
        }
    });
    changed
}

#[derive(Debug, thiserror::Error)]
enum StandardSetsFetchError {
    #[error(transparent)]
    Http(#[from] HttpError),
    #[error("unexpected official cards payload at page {page}")]
    Payload { page: i64 },
}

fn fetch_official_standard_dbf_ids_with(
    http: &dyn HttpClient,
    api_base: &str,
    timeout: Duration,
    retry_delay: Duration,
) -> Result<Vec<i64>, StandardSetsFetchError> {
    let mut ids = Vec::new();
    let mut page_count = 1i64;
    let mut page = 1i64;
    while page <= page_count {
        let req = HttpRequest::new(
            sets::official_standard_page_url(api_base, page as u32),
            sets::OFFICIAL_STANDARD_MAX_BYTES,
            timeout,
        )
        .with_attempts(2, retry_delay);
        let json = http.fetch_json_limited(&req)?;
        let parsed = sets::parse_official_cards_page(&json)
            .ok_or(StandardSetsFetchError::Payload { page })?;
        ids.extend(parsed.dbf_ids);
        page_count = parsed.page_count;
        page += 1;
    }
    Ok(ids)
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
    /// 当补充事实的版本（CDB-4）。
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

/// 卡表不是审阅过的 build 时，与上一份审阅过的 build（`from`）逐卡比对的结果（CDB-2）。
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

impl CardsValidator {
    fn matches(&self, url: &str, locale: &str, build: Option<i64>) -> bool {
        self.url == url
            && self.locale == locale
            && self.build == build
            && (self.etag.is_some() || self.last_modified.is_some())
    }
}

/// token 命名约定：`<母卡id>t` 后只允许 0–4 个小写字母 / 数字（TS 的 `TOKEN_SUFFIX_RE`）。
fn token_suffix_ok(suffix: &str) -> bool {
    suffix.len() <= 4
        && suffix
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
}

fn file_mtime_ms(meta: &std::fs::Metadata) -> Option<i64> {
    meta.modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::http_client::StubHttpClient;
    use serde_json::json;

    fn card(id: &str, dbf: i64, cost: f64) -> CardDataWire {
        CardDataWire {
            id: id.into(),
            dbf_id: dbf,
            name: format!("name-{id}"),
            cost,
            collectible: Some(true),
            set: Some("CORE".into()),
            ..CardDataWire::default()
        }
    }

    fn db_in(dir: &Path) -> CardsDb {
        CardsDb::new(dir, CardsDbOptions::default())
    }

    #[test]
    fn highlight_facts_follow_the_real_loader_build_proof_and_exact_identity() {
        use std::io::Write as _;
        let dir = tmp_dir("highlight-build-proof");
        let bundled = dir.join("bundled");
        std::fs::create_dir_all(&bundled).unwrap();
        let cards = json!([
            {"id":"EX1_259", "dbfId":629, "name":"Lightning Storm", "cost":3, "type":"SPELL", "set":"EXPERT1"},
            {"id":"VAN_EX1_259", "dbfId":69637, "name":"Classic Lightning Storm", "cost":3, "type":"SPELL", "set":"VANILLA"}
        ]);
        let snapshot = snapshot::CardsSnapshot {
            v: snapshot::CARDS_SNAPSHOT_VERSION,
            locale: "zhCN".into(),
            build: 256_589,
            generated_at: "2026-11-08".into(),
            cards: map_hsjson_cards(&cards).unwrap(),
        };
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(
            snapshot::encode_cards_snapshot(&snapshot)
                .unwrap()
                .as_bytes(),
        )
        .unwrap();
        std::fs::write(
            bundled.join(cards_snapshot_file_name("zhCN")),
            gz.finish().unwrap(),
        )
        .unwrap();
        let mut db = CardsDb::new(
            dir.join("exact"),
            CardsDbOptions {
                bundled_dir: Some(bundled),
                ..CardsDbOptions::default()
            },
        );
        db.load(&StubHttpClient::new(), "zhCN", false);
        assert_eq!(db.source, Some(CardsDbSource::Bundled));
        assert_eq!(
            hm_core::CardsDb::highlight_tags(&db, "EX1_259").unwrap(),
            ["DEAL_DAMAGE"]
        );
        assert_eq!(hm_core::CardsDb::highlight_tags(&db, "VAN_EX1_259"), None);
        assert_eq!(hm_core::CardsDb::highlight_tags(&db, "CORE_EX1_259"), None);
        assert_eq!(
            hm_core::CardsDb::highlight_tags(&db.snapshot_copy(), "EX1_259").unwrap(),
            ["DEAL_DAMAGE"]
        );

        let stub = StubHttpClient::new();
        stub.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            snapshot::hsjson_fixture::latest_index(256_589),
        );
        stub.route_json(snapshot::hsjson_cards_url("zhCN"), &cards);
        let mut estimated = db_in(&dir.join("estimated"));
        estimated.load(&stub, "zhCN", true);
        assert_eq!(estimated.build, Some(256_589));
        assert_eq!(estimated.index.exact_build, None);
        assert_eq!(
            hm_core::CardsDb::highlight_tags(&estimated, "EX1_259"),
            None
        );
        let mut changed = card("EX1_259", 630, 3.0);
        db.load_from_array_with_build(vec![changed.clone()], Some(256_589));
        assert_eq!(hm_core::CardsDb::highlight_tags(&db, "EX1_259"), None);
        changed.dbf_id = 629;
        db.load_from_array_with_build(vec![changed.clone()], Some(256_590));
        assert_eq!(hm_core::CardsDb::highlight_tags(&db, "EX1_259"), None);
        db.load_from_array_with_build(vec![changed], None);
        assert_eq!(hm_core::CardsDb::highlight_tags(&db, "EX1_259"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn any_class() -> GenPoolFilter {
        GenPoolFilter {
            any_class: Some(true),
            ..GenPoolFilter::default()
        }
    }

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hm-cards-{tag}-{}-{}",
            std::process::id(),
            system_now_ms()
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    /// `card-support-questions.md` Q3：随包目录里的拼装统计快照在建库时读入；没有随包目录或快照里没有这张牌时没有统计。
    #[test]
    fn bundled_assemble_pools_are_read_at_construction() {
        use std::io::Write as _;
        let dir = tmp_dir("assemble-pools");
        let bundled = dir.join("bundled");
        std::fs::create_dir_all(&bundled).expect("mkdir");
        let body = json!({"version": 1, "modes": {"constructed": {"cards": {
            "BE_004": {"bases": {"BE_204": 3}, "donors": {"BE_994": 2}}
        }}}});
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(body.to_string().as_bytes()).expect("gzip");
        std::fs::write(
            bundled.join(assemble_pools::SNAPSHOT_FILE),
            gz.finish().expect("gzip"),
        )
        .expect("write");
        let db = CardsDb::new(
            dir.join("cache"),
            CardsDbOptions {
                bundled_dir: Some(bundled),
                ..CardsDbOptions::default()
            },
        );
        let pool = |db: &CardsDb, id: &str| {
            hm_core::CardsDb::assemble_card_pool(db, id, AssembleMode::Constructed, None)
        };
        assert_eq!(
            pool(&db, "BE_004").and_then(|p| p.bases.get("BE_204").copied()),
            Some(3)
        );
        assert!(pool(&db, "BE_571").is_none());
        assert!(
            pool(&db_in(&dir.join("bare")), "BE_004").is_none(),
            "没有随包目录"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cloud_assemble_overlay_replaces_only_newer_counted_through() {
        use std::io::Write as _;
        let dir = tmp_dir("assemble-cloud");
        let bundled = dir.join("bundled");
        std::fs::create_dir_all(&bundled).expect("mkdir");
        let body = json!({"version": 1, "modes": {"constructed": {
            "countedThrough": "2026-11-06 23:35:30",
            "cards": {"BE_004": {"bases": {"OLD": 1}, "donors": {}}}
        }}});
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(body.to_string().as_bytes()).expect("gzip");
        std::fs::write(
            bundled.join(assemble_pools::SNAPSHOT_FILE),
            gz.finish().expect("gzip"),
        )
        .expect("write");
        let mut db = CardsDb::new(
            dir.join("cache"),
            CardsDbOptions {
                bundled_dir: Some(bundled),
                ..CardsDbOptions::default()
            },
        );
        let pool = |db: &CardsDb| {
            hm_core::CardsDb::assemble_card_pool(db, "BE_004", AssembleMode::Constructed, None)
                .and_then(|p| p.bases.keys().next().cloned())
        };
        let overlay = |through: &str, base: &str| {
            let mut files = IndexMap::new();
            files.insert(
                "constructed".into(),
                std::sync::Arc::new(json!({
                    "countedThrough": through,
                    "cards": {"BE_004": {"bases": { (base): 2 }, "donors": {}}}
                })),
            );
            files
        };
        assert!(db.apply_assemble_cloud(&overlay("2026-11-07 00:50:30", "NEW")));
        assert_eq!(pool(&db).as_deref(), Some("NEW"));
        assert!(!db.apply_assemble_cloud(&overlay("2026-11-06 12:00:00", "STALE")));
        assert_eq!(pool(&db).as_deref(), Some("NEW"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn standard_legality_requires_current_derived_facts() {
        let dir = tmp_dir("builder-legality");
        let mut db = db_in(&dir);
        assert_eq!(db.standard_legality(Some("CORE")), None);
        db.build = Some(123);
        db.standard_sets_build = Some(123);
        db.derived_standard = Some(["CORE".to_owned()].into_iter().collect());
        assert_eq!(db.standard_legality(Some("CORE")), Some(true));
        assert_eq!(db.standard_legality(Some("OLD_SET")), Some(false));
        assert_eq!(db.standard_legality(None), None);
        db.standard_sets_build = Some(122);
        assert_eq!(db.standard_legality(Some("CORE")), None);
        db.standard_sets_build = Some(123);
        db.standard_sets_state.last_error = Some("offline".into());
        assert_eq!(db.standard_legality(Some("CORE")), None);
        // 查询走发布快照：实际派生、锁外持久化盖章与错误恢复都必须发布合法性事实。
        let cards = (0..STANDARD_SETS_MIN_MATCHED)
            .map(|i| {
                let mut c = card(&format!("S_{i}"), i as i64 + 1, 1.0);
                c.set = Some(["CORE", "EXPERT1", "NEW"][i % 3].into());
                c
            })
            .collect();
        db.load_from_array(cards);
        db.build = Some(124);
        let service = super::super::service::CardsService::new(db, None);
        let stub = StubHttpClient::new();
        stub.route_json(
            sets::official_standard_page_url(crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE, 1),
            &json!({ "cards": (1..=STANDARD_SETS_MIN_MATCHED).map(|id| json!({ "id": id })).collect::<Vec<_>>() }),
        );
        assert!(service.refresh_standard_sets(&stub, true));
        let (revision, known) = service.snapshot();
        assert_eq!(known.standard_legality(Some("CORE")), Some(true));
        service.with_db_for_test(None, |db| db.build = Some(125));
        assert_eq!(service.snapshot().1.standard_legality(Some("CORE")), None);
        assert!(
            service.refresh_standard_sets(&stub, true),
            "集合未变但新 build 事实已确认，也必须同步给宿主"
        );
        assert_eq!(
            service.snapshot().1.standard_legality(Some("CORE")),
            Some(true)
        );
        assert!(service.snapshot().0 > revision);
        assert!(service.refresh_standard_sets(&StubHttpClient::new(), true));
        assert_eq!(service.snapshot().1.standard_legality(Some("CORE")), None);
        assert!(service.refresh_standard_sets(&stub, true));
        assert_eq!(
            service.snapshot().1.standard_legality(Some("CORE")),
            Some(true)
        );
    }

    #[test]
    fn locale_of_maps_zh_to_zhcn() {
        assert_eq!(CardsDb::locale_of("zh-CN"), "zhCN");
        assert_eq!(CardsDb::locale_of("ZH"), "zhCN");
        assert_eq!(CardsDb::locale_of("zh_TW"), "zhCN");
        assert_eq!(CardsDb::locale_of("en-US"), "enUS");
        assert_eq!(CardsDb::locale_of("fr-FR"), "enUS");
        assert_eq!(CardsDb::locale_of(""), "zhCN");
    }

    #[test]
    fn cache_freshness_tolerates_future_mtime() {
        assert!(is_card_cache_fresh(1_000, 1_000, 100));
        assert!(
            is_card_cache_fresh(2_000, 1_000, 100),
            "NTFS 时钟超前仍算新鲜"
        );
        assert!(!is_card_cache_fresh(0, 1_000, 100));
        assert!(!is_card_cache_fresh(0, 0, 0), "ttl=0 恒过期");
    }

    #[test]
    fn snapshot_regression_gate() {
        assert_eq!(
            snapshot_regression("x", 0, 10, SNAPSHOT_MIN_RATIO).as_deref(),
            Some("x: empty payload (0 entries)")
        );
        assert!(snapshot_regression("x", 5, 0, SNAPSHOT_MIN_RATIO).is_none());
        assert!(snapshot_regression("x", 60, 100, SNAPSHOT_MIN_RATIO).is_none());
        let msg = snapshot_regression("related cards", 59, 100, SNAPSHOT_MIN_RATIO)
            .expect("should regress");
        assert!(msg.contains("collapsed 100 -> 59"), "{msg}");
        assert!(msg.contains("< 60%"), "{msg}");
    }

    #[test]
    fn sentinel_flags_unknown_sets_over_threshold() {
        let known = sentinel_known_sets();
        let mut cards: Vec<CardDataWire> = Vec::new();
        for i in 0..ARENA_SENTINEL_MIN_NEW_SET_CARDS {
            let mut c = card(&format!("N_{i}"), i as i64 + 1, 1.0);
            c.set = Some("BRAND_NEW".into());
            cards.push(c);
        }
        // 未达阈值的另一个新系列不上报
        let mut lone = card("L_1", 999, 1.0);
        lone.set = Some("ANOTHER_NEW".into());
        cards.push(lone);
        let core: Vec<CardData> = cards.iter().map(CardDataWire::to_core).collect();
        let out = arena_sets_sentinel(core.iter(), &known, ARENA_SENTINEL_MIN_NEW_SET_CARDS);
        assert!(out.degraded);
        assert_eq!(out.suspect_sets.len(), 1);
        assert_eq!(out.suspect_sets.get("BRAND_NEW"), Some(&20));
    }

    #[test]
    fn sentinel_ignores_known_sets_and_non_collectible() {
        let known = sentinel_known_sets();
        let mut c = card("X_1", 1, 1.0);
        c.set = Some("TITANS".into());
        let mut nc = card("X_2", 2, 1.0);
        nc.set = Some("BRAND_NEW".into());
        nc.collectible = Some(false);
        let out = arena_sets_sentinel([&c.to_core(), &nc.to_core()], &known, 1);
        assert!(!out.degraded);
    }

    /// 37.0 / 「黑暗帝国的统治」（`BE`）：HSJSON 255026 有 135 张 BE 可收集卡，真机此前一直报
    /// 「检测到未知新系列 BE(135)」；三张常量补上 `BE` 后不再告警。
    #[test]
    fn sentinel_accepts_black_empire_set_37_0() {
        let dir = tmp_dir("be-sets");
        let mut db = db_in(&dir);
        let cards: Vec<CardDataWire> = (0..135)
            .map(|i| {
                let mut c = card(&format!("BE_{i:03}"), 128_000 + i, 1.0);
                c.set = Some("BE".into());
                c
            })
            .collect();
        db.load_from_array(cards);
        let status = db.arena_sets_status();
        assert!(!status.degraded, "{:?}", status.suspect_sets);
        assert!(KNOWN_COLLECTIBLE_SETS_2026_10.contains(&"BE"));
        // 无派生来源时回落内置常量：标准含 BE（无轮换，紫罗兰监狱仍在标准）
        assert!(db.is_standard_set_opt(Some("BE")));
        assert!(db.is_standard_set_opt(Some("ESCAPEFROM_VIOLET_HOLD")));
        // 37.0 竞技场七系列：含 BE / TITANS / WILD_WEST / ISLAND_VACATION，不再含紫罗兰监狱等 36.0 系列
        for set in [
            "BE",
            "TIME_TRAVEL",
            "TITANS",
            "WILD_WEST",
            "ISLAND_VACATION",
            "CORE",
            "EVENT",
        ] {
            assert!(db.is_arena_set_opt(Some(set)), "{set}");
        }
        for set in [
            "ESCAPEFROM_VIOLET_HOLD",
            "WHIZBANGS_WORKSHOP",
            "BATTLE_OF_THE_BANDS",
            "REVENDRETH",
        ] {
            assert!(!db.is_arena_set_opt(Some(set)), "{set}");
        }
        assert_eq!(db.arena_sets().len(), ARENA_SETS_37_0.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 竞技场系列合法性只在赛季名单健康时下结论：名单内 `Some(true)`、名单外 `Some(false)`；最近一次派生出错，
    /// 或哨兵在卡库里数出名单外的新系列（名单可能过期）时都回「拿不准」，计数器门控据此不收。
    #[test]
    fn arena_set_legality_answers_only_with_a_healthy_season_list() {
        let dir = tmp_dir("arena-legality");
        let mut db = db_in(&dir);
        db.load_from_array(vec![card("A_0", 1, 1.0)]);
        assert_eq!(
            hm_core::CardsDb::arena_set_legality(&db, "TITANS"),
            Some(true)
        );
        assert_eq!(
            hm_core::CardsDb::arena_set_legality(&db, "GANGS"),
            Some(false)
        );
        assert_eq!(
            hm_core::CardsDb::arena_set_legality(&db, ""),
            Some(false),
            "空系列名不在任何名单里"
        );
        db.arena_sets_state.last_error = Some("matched 1 < 40".into());
        assert_eq!(
            hm_core::CardsDb::arena_set_legality(&db, "TITANS"),
            None,
            "派生出错：拿不准"
        );
        db.arena_sets_state.last_error = None;
        let suspect: Vec<CardDataWire> = (0..ARENA_SENTINEL_MIN_NEW_SET_CARDS)
            .map(|i| {
                let mut c = card(&format!("NEW_{i}"), 500 + i as i64, 1.0);
                c.set = Some("BRAND_NEW".into());
                c
            })
            .collect();
        db.load_from_array(suspect);
        assert!(db.arena_sets_status().degraded, "前置：哨兵报了未知新系列");
        assert_eq!(
            hm_core::CardsDb::arena_set_legality(&db, "TITANS"),
            None,
            "名单可能过期：拿不准"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn alias_and_dbf_lookups() {
        let dir = tmp_dir("alias");
        let mut db = db_in(&dir);
        db.load_from_array(vec![card("CS2_029", 315, 4.0)]);
        assert_eq!(db.get("CS2_029").map(|c| c.dbf_id), Some(315));
        assert_eq!(db.get_by_alias("CORE_CS2_029").map(|c| c.dbf_id), Some(315));
        assert_eq!(db.get_by_dbf(315).map(|c| c.id.as_str()), Some("CS2_029"));
        assert_eq!(hm_core::CardsDb::name_of(&db, "CS2_029"), "name-CS2_029");
        assert_eq!(hm_core::CardsDb::name_of(&db, "NOPE"), "NOPE");
        assert!(db.get_by_alias("").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn token_index_matches_startswith_semantics() {
        let dir = tmp_dir("token");
        let mut db = db_in(&dir);
        let mut parent = card("EDR_100", 1, 5.0);
        parent.card_type = Some("SPELL".into());
        let mut token = card("EDR_100t8", 2, 3.0);
        token.card_type = Some("MINION".into());
        let mut ench = card("EDR_100t9e", 3, 0.0);
        ench.card_type = Some("ENCHANTMENT".into());
        // D-31：`Story_` 里的 t 后面跟长尾巴，不建键
        let story = card("Story_01_Thing_Long", 4, 1.0);
        db.load_from_array(vec![parent, token, ench, story]);
        let groups = db.related_groups("EDR_100");
        let ids: Vec<&str> = groups.tokens.iter().map(|c| c.id.as_str()).collect();
        assert!(ids.contains(&"EDR_100t8"), "{ids:?}");
        assert!(!ids.contains(&"Story_01_Thing_Long"), "{ids:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn related_groups_merge_children_and_firestone() {
        let dir = tmp_dir("related");
        let mut db = db_in(&dir);
        db.load_from_array(vec![
            card("P_1", 10, 3.0),
            card("C_1", 11, 1.0),
            card("F_1", 13, 4.0),
        ]);
        db.set_related(RelatedData {
            construction: None,
            children: IndexMap::from([("10".to_string(), vec![11])]),
            parents: IndexMap::from([("11".to_string(), 10)]),
        });
        let mut pack = firestone::empty_firestone_pack();
        pack.version = "1".into();
        pack.related.insert("P_1".into(), vec!["F_1".into()]);
        db.load_firestone_pack(Some(&pack));
        let groups = db.related_groups("P_1");
        let token_ids: Vec<&str> = groups.tokens.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(token_ids, vec!["C_1", "F_1"], "按 cost→name 排序");
        // 反向：C_1 的母卡是 P_1
        let child = db.related_groups("C_1");
        assert_eq!(
            child
                .parents
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            vec!["P_1"]
        );
        // trait 直出 { parents, tokens }（与固有方法同一份结果）
        let via_trait = hm_core::CardsDb::related_groups_of(&db, "P_1");
        assert!(via_trait.parents.is_empty());
        assert_eq!(
            via_trait
                .tokens
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            vec!["C_1", "F_1"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R21b 补充表：卡文点名、官网与 Firestone 都漏的衍生卡按 dbfId 生效，母卡方向同样补上；dbfId 对不上不生效。
    #[test]
    fn related_supplement_adds_named_tokens_both_ways() {
        let dir = tmp_dir("related-supplement");
        let mut db = db_in(&dir);
        db.load_from_array(vec![
            card("BE_259", 129851, 3.0),
            card("BE_254", 129790, 2.0),
            card("BE_258", 129999, 1.0),
            card("CATA_202", 123074, 2.0),
            card("CATA_134", 122971, 3.0),
            card("CATA_306", 122874, 3.0),
            card("CATA_479", 123139, 4.0),
            card("CATA_489", 123692, 5.0),
            card("CATA_820", 121757, 6.0),
            card("CAP_405t9", 999, 2.0),
            card("CORE_LOOT_368", 126893, 1.0),
        ]);
        db.set_related(RelatedData {
            construction: None,
            children: IndexMap::from([("129999".to_string(), vec![129790])]),
            parents: IndexMap::new(),
        });
        let ids = |cards: &[CardData]| cards.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&db.related_groups("BE_259").tokens), ["BE_254"]);
        assert_eq!(
            ids(&db.related_groups("BE_254").parents),
            ["BE_258", "BE_259"],
            "官网母卡与补充表母卡并列，按费用排"
        );
        assert_eq!(
            ids(&db.related_groups("CATA_202").tokens),
            ["CATA_134", "CATA_306", "CATA_479", "CATA_489", "CATA_820"]
        );
        assert!(
            db.related_groups("CAP_405t9").tokens.is_empty(),
            "dbfId 与补充表不符时不套用"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 真机缺陷 #15：战棋英雄阿塔尼斯（`BG31_HERO_802` / dbf 118510）的官方 childIds 7 张
    /// （英雄技能 1 + 衍生随从 6，卡库 build 255026 的真实卡号 / 类型）全部留在衍生物里，
    /// 不按「英雄技能 / 不可收藏 / 战棋」过滤；没列进 childIds 的金色版 `_G` 不被命名兜底带进来；
    /// 列进 childIds 的魔法效果照旧剔掉。真机截图「衍生牌 ×7」与此一致（验收文字里的「×2」是误记）。
    #[test]
    fn battlegrounds_hero_children_are_all_kept() {
        let dir = tmp_dir("bg-related");
        let mut db = db_in(&dir);
        let mk = |id: &str, dbf: i64, ty: &str, name: &str| {
            let mut c = card(id, dbf, 0.0);
            c.card_type = Some(ty.into());
            c.name = name.into();
            c.collectible = Some(false);
            c.set = Some("BATTLEGROUNDS".into());
            c
        };
        db.load_from_array(vec![
            mk("BG31_HERO_802", 118_510, "HERO", "阿塔尼斯"),
            mk("BG31_HERO_802p", 119_196, "HERO_POWER", "折跃门"),
            mk("BG31_HERO_802pt", 119_758, "MINION", "巨像"),
            mk("BG31_HERO_802pt1", 119_760, "MINION", "航母"),
            mk("BG31_HERO_802pt1t", 119_762, "MINION", "拦截机"),
            mk("BG31_HERO_802pt4", 119_768, "MINION", "不朽者"),
            mk("BG31_HERO_802pt4_G", 119_769, "MINION", "不朽者"),
            mk("BG31_HERO_802pt5", 119_770, "MINION", "虚空辉光舰"),
            mk("BG31_HERO_802pt7", 119_960, "MINION", "母舰"),
            mk("BG31_HERO_802e", 119_999, "ENCHANTMENT", "阿塔尼斯效果"),
        ]);
        let kids = vec![
            119_196, 119_758, 119_760, 119_762, 119_768, 119_770, 119_960, 119_999,
        ];
        let parents = kids.iter().map(|k| (k.to_string(), 118_510)).collect();
        db.set_related(RelatedData {
            construction: None,
            children: IndexMap::from([("118510".to_string(), kids)]),
            parents,
        });
        let groups = db.related_groups("BG31_HERO_802");
        let mut ids: Vec<&str> = groups.tokens.iter().map(|c| c.id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(
            ids,
            vec![
                "BG31_HERO_802p",
                "BG31_HERO_802pt",
                "BG31_HERO_802pt1",
                "BG31_HERO_802pt1t",
                "BG31_HERO_802pt4",
                "BG31_HERO_802pt5",
                "BG31_HERO_802pt7",
            ],
            "7 张 childIds 全留、魔法效果剔掉、金色版不进"
        );
        assert!(groups.parents.is_empty(), "{:?}", groups.parents);
        // 反向：衍生随从的来源是阿塔尼斯
        let back = db.related_groups("BG31_HERO_802pt4");
        assert_eq!(
            back.parents
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            vec!["BG31_HERO_802"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn secrets_pool_dedupes_by_name_and_filters_format() {
        let dir = tmp_dir("secrets");
        let mut db = db_in(&dir);
        let mk = |id: &str, set: &str, name: &str| CardDataWire {
            id: id.into(),
            dbf_id: id.len() as i64 * 7,
            name: name.into(),
            cost: 2.0,
            card_type: Some("SPELL".into()),
            card_class: Some("MAGE".into()),
            set: Some(set.into()),
            collectible: Some(true),
            mechanics: Some(vec!["SECRET".into()]),
            ..CardDataWire::default()
        };
        db.load_from_array(vec![
            mk("OLD_1", "EXPERT1", "同名奥秘"),
            mk("CORE_1", "CORE", "同名奥秘"),
            mk("VAN_X", "VANILLA", "经典专用"),
            mk("WILD_1", "GVG", "狂野奥秘"),
        ]);
        let wild = db.secrets_of_class_with("MAGE", CardPoolFormat::Wild, |_| false);
        let ids: Vec<&str> = wild.iter().map(|c| c.id.as_str()).collect();
        assert!(!ids.contains(&"VAN_X"), "VANILLA 必须排除：{ids:?}");
        assert_eq!(ids.len(), 2, "同名去重后只剩两张：{ids:?}");
        assert!(ids.contains(&"OLD_1"), "先到先得：{ids:?}");
        // 规则表覆盖版本优先。注意：缓存键不含触发表（与 TS 一致，那边是模块常量），
        // 所以换判据前必须清缓存，否则拿到的是上一次的结果。
        db.clear_pool_caches();
        let known = db.secrets_of_class_with("MAGE", CardPoolFormat::Wild, |id| id == "CORE_1");
        assert!(known.iter().any(|c| c.id == "CORE_1"));
        // 标准只收白名单
        db.clear_pool_caches();
        let std_pool = db.secrets_of_class_with("MAGE", CardPoolFormat::Standard, |_| false);
        assert_eq!(std_pool.len(), 1);
        assert_eq!(std_pool[0].id, "CORE_1");
        // none 恒空
        assert!(db
            .secrets_of_class_with("MAGE", CardPoolFormat::None, |_| false)
            .is_empty());
        // B2-05：经典只出 VANILLA；竞技场按赛季白名单（EXPERT1 / GVG 不在 36.0 池里）
        db.clear_pool_caches();
        let classic = db.secrets_of_class_with("MAGE", CardPoolFormat::Classic, |_| false);
        assert_eq!(
            classic.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["VAN_X"]
        );
        let arena = db.secrets_of_class_with("MAGE", CardPoolFormat::Arena, |_| false);
        assert_eq!(
            arena.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["CORE_1"]
        );
        // trait 入口与固有方法同一套裁剪
        db.clear_pool_caches();
        let via_trait = hm_core::CardsDb::secrets_of_class(
            &db,
            "MAGE",
            hm_core::cards_db::CardPoolFormat::Classic,
        );
        assert_eq!(via_trait.len(), 1);
        assert_eq!(via_trait[0].id, "VAN_X");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 竞技场 / 经典两档的同名多版本取舍同样由「哪条路先跑」钉死：带规则表的一条先填缓存，之后无规则表的
    /// trait 路径读到的就是触发表覆盖的那一版（宿主预热依赖的正是这一点，所以四档格式都得预热）；反过来
    /// trait 先跑则「先到先得」，把触发表外的版本钉进缓存，带规则表的一条也翻不回来。眼下三份随包 / 金标
    /// 快照里竞技场白名单与 `VANILLA` 系列都没有同名多版本奥秘，这里用造的卡锁住该性质。
    #[test]
    fn arena_and_classic_secret_pools_pin_whichever_path_runs_first() {
        fn ids(pool: &[CardData]) -> Vec<&str> {
            pool.iter().map(|c| c.id.as_str()).collect()
        }
        let dir = tmp_dir("secrets-arena-classic");
        let mut db = db_in(&dir);
        let mk = |id: &str, set: &str, name: &str| CardDataWire {
            id: id.into(),
            dbf_id: id.len() as i64 * 7,
            name: name.into(),
            cost: 3.0,
            card_type: Some("SPELL".into()),
            card_class: Some("MAGE".into()),
            set: Some(set.into()),
            collectible: Some(true),
            mechanics: Some(vec!["SECRET".into()]),
            ..CardDataWire::default()
        };
        // 触发表外的那版排在前面：「先到先得」会挑中它。TITANS / CORE 都在竞技场白名单里，
        // 两张 VANILLA 都能进经典池
        db.load_from_array(vec![
            mk("TTN_X", "TITANS", "同名竞技场奥秘"),
            mk("CORE_EX1_289", "CORE", "同名竞技场奥秘"),
            mk("VAN_TTN_X", "VANILLA", "同名经典奥秘"),
            mk("VAN_EX1_289", "VANILLA", "同名经典奥秘"),
        ]);
        let ruled = |id: &str| id == "CORE_EX1_289" || id == "VAN_EX1_289";

        // 带规则表先跑：两档都留触发表覆盖的那版
        let arena = db.secrets_of_class_with("MAGE", CardPoolFormat::Arena, ruled);
        assert_eq!(ids(&arena), ["CORE_EX1_289"]);
        let classic = db.secrets_of_class_with("MAGE", CardPoolFormat::Classic, ruled);
        assert_eq!(ids(&classic), ["VAN_EX1_289"]);
        // 不清缓存：trait 路径读到的是被钉住的同一结果
        let via_trait = hm_core::CardsDb::secrets_of_class(&db, "MAGE", CardPoolFormat::Arena);
        assert_eq!(
            ids(&via_trait),
            ["CORE_EX1_289"],
            "竞技场档缓存该由带规则表的那条钉住"
        );
        let via_trait = hm_core::CardsDb::secrets_of_class(&db, "MAGE", CardPoolFormat::Classic);
        assert_eq!(
            ids(&via_trait),
            ["VAN_EX1_289"],
            "经典档缓存该由带规则表的那条钉住"
        );

        // 反过来 trait 先跑：先到先得，钉住的是触发表外的那版——预热要抢在前面的原因
        db.clear_pool_caches();
        let via_trait = hm_core::CardsDb::secrets_of_class(&db, "MAGE", CardPoolFormat::Arena);
        assert_eq!(ids(&via_trait), ["TTN_X"]);
        let via_trait = hm_core::CardsDb::secrets_of_class(&db, "MAGE", CardPoolFormat::Classic);
        assert_eq!(ids(&via_trait), ["VAN_TTN_X"]);
        let arena = db.secrets_of_class_with("MAGE", CardPoolFormat::Arena, ruled);
        assert_eq!(
            ids(&arena),
            ["TTN_X"],
            "缓存已被 trait 路径钉死，带规则表也翻不回来"
        );
        let classic = db.secrets_of_class_with("MAGE", CardPoolFormat::Classic, ruled);
        assert_eq!(ids(&classic), ["VAN_TTN_X"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn collectible_pool_prefers_core_on_name_clash() {
        let dir = tmp_dir("pool");
        let mut db = db_in(&dir);
        let mk = |id: &str, set: &str| CardDataWire {
            id: id.into(),
            dbf_id: id.len() as i64,
            name: "重名".into(),
            cost: 1.0,
            set: Some(set.into()),
            collectible: Some(true),
            ..CardDataWire::default()
        };
        db.load_from_array(vec![mk("OLD", "EXPERT1"), mk("CORE_NEW", "CORE")]);
        let pool = db.collectible_pool_filtered(&any_class(), CardPoolFormat::Wild, None);
        assert_eq!(pool.len(), 1);
        assert_eq!(pool[0].id, "CORE_NEW", "标准同名优先 CORE");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// RPL-3：旧核心影子版本（CORE_HIDDEN）不进狂野生成池与奥秘池——以前同名去重先到先得，
    /// 留下的是影子版的过期卡面（6 费）而不是现行的 5 费版本。
    #[test]
    fn core_hidden_shadows_stay_out_of_generation_and_secret_pools() {
        let dir = tmp_dir("core-hidden");
        let mut db = db_in(&dir);
        let mk = |id: &str, dbf: i64, set: &str, name: &str, cost: f64, spell: bool| CardDataWire {
            id: id.into(),
            dbf_id: dbf,
            name: name.into(),
            cost,
            card_type: Some(if spell { "SPELL" } else { "MINION" }.into()),
            card_class: Some("ROGUE".into()),
            set: Some(set.into()),
            collectible: Some(true),
            mechanics: spell.then(|| vec!["SECRET".to_owned()]),
            ..CardDataWire::default()
        };
        db.load_from_array(vec![
            mk("CORE_ICC_910", 1, "CORE_HIDDEN", "Pillager", 6.0, false),
            mk("ICC_910", 2, "ICECROWN", "Pillager", 5.0, false),
            mk("CORE_SEC_1", 3, "CORE_HIDDEN", "Shadow Secret", 2.0, true),
            mk("SEC_1", 4, "LEGACY", "Shadow Secret", 2.0, true),
        ]);
        let wild = db.collectible_pool_filtered(&any_class(), CardPoolFormat::Wild, None);
        let ids: Vec<(&str, i64)> = wild.iter().map(|c| (c.id.as_str(), c.cost)).collect();
        assert_eq!(ids, [("SEC_1", 2), ("ICC_910", 5)]);
        let secrets = db.secrets_of_class_with("ROGUE", CardPoolFormat::Wild, |_| false);
        assert_eq!(
            secrets.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["SEC_1"]
        );
        assert!(UNGENERATABLE_SETS.contains(&"HERO_SKINS"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// POOL-5：普通生成池比照泰坦排除奇闻（FABLED / FABLED_PLUS）；`ids` 池与指名该机制的池照常。
    #[test]
    fn fabled_cards_stay_out_of_ordinary_generation_pools() {
        let dir = tmp_dir("fabled");
        let mut db = db_in(&dir);
        let mk = |id: &str, dbf: i64, mechanic: Option<&str>| CardDataWire {
            id: id.into(),
            dbf_id: dbf,
            name: format!("name-{id}"),
            cost: 5.0,
            card_type: Some("MINION".into()),
            set: Some("TIME_TRAVEL".into()),
            collectible: Some(true),
            mechanics: mechanic.map(|m| vec![m.to_owned()]),
            ..CardDataWire::default()
        };
        db.load_from_array(vec![
            mk("TIME_211", 1, Some("FABLED")),
            mk("TIME_005", 2, Some("FABLED_PLUS")),
            mk("TTN_1", 3, Some("TITAN")),
            mk("PLAIN", 4, None),
        ]);
        let ids = |filter: GenPoolFilter| -> Vec<String> {
            db.collectible_pool_filtered(&filter, CardPoolFormat::Wild, None)
                .into_iter()
                .map(|c| c.id)
                .collect()
        };
        let any = GenPoolFilter {
            any_class: Some(true),
            ..GenPoolFilter::default()
        };
        assert_eq!(ids(any.clone()), ["PLAIN"]);
        assert_eq!(
            ids(GenPoolFilter {
                mechanic: Some("FABLED".into()),
                ..any.clone()
            }),
            ["TIME_211"]
        );
        assert_eq!(
            ids(GenPoolFilter {
                ids: Some(vec!["TIME_211".into(), "TIME_005".into()]),
                ..any
            }),
            ["TIME_005", "TIME_211"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `card-support-questions.md` Q26：“来自过去”的生成不出当前标准里有同名可收藏牌的旧版本；别的过去牌照常。
    #[test]
    fn past_pool_skips_old_versions_reprinted_in_standard() {
        let dir = tmp_dir("past-dupes");
        let mut db = db_in(&dir);
        let mk = |id: &str, dbf: i64, name: &str, set: &str| CardDataWire {
            id: id.into(),
            dbf_id: dbf,
            name: name.into(),
            cost: 1.0,
            card_type: Some("SPELL".into()),
            set: Some(set.into()),
            collectible: Some(true),
            ..CardDataWire::default()
        };
        db.load_from_array(vec![
            mk("BOT_OLD", 1, "闪电箭", "BOOMSDAY"),
            mk("CORE_BOT_OLD", 2, "闪电箭", "CORE"),
            mk("BOT_ONLY", 3, "只在过去", "BOOMSDAY"),
        ]);
        let filter = GenPoolFilter {
            any_class: Some(true),
            ..GenPoolFilter::default()
        };
        assert_eq!(
            db.generation_pool(&filter, CardPoolFormat::Wild, None, true)
                .ids,
            ["BOT_ONLY"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// H-103 三种来路共用的 HSJSON 卡表：一张过去系列（BOOMSDAY）的可收藏法术，一张当前标准（BE）的。
    fn past_pool_cards() -> Value {
        json!([
            { "id": "BOT_PAST", "dbfId": 1, "name": "过去的牌", "cost": 1, "type": "SPELL",
              "set": "BOOMSDAY", "collectible": true },
            { "id": "BE_NOW", "dbfId": 2, "name": "当前的牌", "cost": 1, "type": "SPELL",
              "set": "BE", "collectible": true }
        ])
    }

    fn past_pool_ids(db: &CardsDb) -> Option<Vec<String>> {
        hm_core::CardsDb::past_pool(db, &any_class(), None)
            .map(|cards| cards.into_iter().map(|c| c.id).collect())
    }

    /// H-103 ①：随包快照就是 [`PAST_SETS_BUILD`]（卡表确定是该 build）→ 过去系列池有值；只读快照同一份索引。
    #[test]
    fn past_pool_is_given_for_the_bundled_snapshot_of_its_build() {
        use std::io::Write as _;
        let dir = tmp_dir("past-bundled");
        let bundled = dir.join("bundled");
        std::fs::create_dir_all(&bundled).expect("mkdir");
        let snapshot = snapshot::CardsSnapshot {
            v: snapshot::CARDS_SNAPSHOT_VERSION,
            locale: "zhCN".into(),
            build: PAST_SETS_BUILD,
            generated_at: "2026-11-07".into(),
            cards: map_hsjson_cards(&past_pool_cards()).expect("裁剪"),
        };
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(
            snapshot::encode_cards_snapshot(&snapshot)
                .expect("encode")
                .as_bytes(),
        )
        .expect("gzip");
        std::fs::write(
            bundled.join(cards_snapshot_file_name("zhCN")),
            gz.finish().expect("gzip"),
        )
        .expect("write");
        let mut db = CardsDb::new(
            dir.join("cache"),
            CardsDbOptions {
                bundled_dir: Some(bundled),
                ..CardsDbOptions::default()
            },
        );
        db.load(&StubHttpClient::new(), "zhCN", false); // 全部 404 = 离线
        assert_eq!(db.source, Some(CardsDbSource::Bundled));
        assert_eq!(db.build, Some(PAST_SETS_BUILD));
        assert_eq!(past_pool_ids(&db), Some(vec!["BOT_PAST".to_owned()]));
        assert_eq!(
            past_pool_ids(&db.snapshot_copy()),
            Some(vec!["BOT_PAST".to_owned()]),
            "只读快照共用索引，判据一起带过去"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// H-103 ②：按 `latest/` 别名下载、`build` 只是保守估计恰好等于 [`PAST_SETS_BUILD`] 的卡表，补充事实不管是
    /// 未知还是继承（记录逐卡全同也一样——继承不证明系列成员与该 build 一致），过去系列池都按未知处理（U-7）；
    /// 落盘重开、以及只盖了 build 没有正文证明的缓存（CDB-4）同样如此。
    #[test]
    fn past_pool_is_withheld_when_the_build_is_only_estimated() {
        let cards = past_pool_cards();
        let alias_url = snapshot::hsjson_cards_url("zhCN");
        let reviewed_url = snapshot::hsjson_build_cards_url(PAST_SETS_BUILD, "zhCN");

        // 未知：镜像只同步了 latest/（build 目录 404），比对也比不了
        let dir = tmp_dir("past-alias-unknown");
        let stub = StubHttpClient::new();
        stub.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            snapshot::hsjson_fixture::latest_index(PAST_SETS_BUILD),
        );
        stub.route_json(&alias_url, &cards);
        let mut db = db_in(&dir);
        db.load(&stub, "zhCN", true);
        assert_eq!(db.source, Some(CardsDbSource::Network));
        assert_eq!(db.build, Some(PAST_SETS_BUILD), "估计值恰好是 256589");
        assert_eq!(db.facts_build, None);
        assert_eq!(
            hm_core::CardsDb::mechanic_facts(&db, "BOT_PAST"),
            MechanicFacts::Unknown
        );
        assert_eq!(past_pool_ids(&db), None);
        let mut reopened = db_in(&dir);
        assert!(reopened.load_cache_only("zhCN"));
        assert_eq!(reopened.build, Some(PAST_SETS_BUILD));
        assert_eq!(
            past_pool_ids(&reopened),
            None,
            "重开：meta 只盖了估计的 build"
        );
        let _ = std::fs::remove_dir_all(&dir);

        // 继承：下载前探不到 build、别名下载后探到 256589；与 256589 目录的卡表逐卡比对记录全同
        let dir = tmp_dir("past-alias-inherit");
        let stub = StubHttpClient::new();
        stub.route_json(&alias_url, &cards);
        stub.route_json(&reviewed_url, &cards);
        let http = SequencedIndex {
            stub,
            bodies: Mutex::new(
                [
                    "<html>no build here</html>".to_owned(),
                    snapshot::hsjson_fixture::latest_index(PAST_SETS_BUILD),
                ]
                .into_iter()
                .collect(),
            ),
        };
        let mut db = db_in(&dir);
        db.load(&http, "zhCN", true);
        assert_eq!(db.source, Some(CardsDbSource::Network));
        assert_eq!(http.stub.call_count(&alias_url), 1, "走的是别名");
        assert_eq!(db.build, Some(PAST_SETS_BUILD), "下载后探到的 build 盖章");
        assert_eq!(
            db.facts_build,
            Some(PAST_SETS_BUILD),
            "补充事实从 256589 继承"
        );
        assert_eq!(
            hm_core::CardsDb::mechanic_facts(&db, "BOT_PAST"),
            MechanicFacts::Inherited
        );
        assert_eq!(
            past_pool_ids(&db),
            None,
            "facts_build 是 256589 也不算：继承不证明卡表就是该 build"
        );
        let mut reopened = db_in(&dir);
        assert!(reopened.load_cache_only("zhCN"));
        assert_eq!(
            hm_core::CardsDb::mechanic_facts(&reopened, "BOT_PAST"),
            MechanicFacts::Inherited
        );
        assert_eq!(past_pool_ids(&reopened), None);
        let _ = std::fs::remove_dir_all(&dir);

        // 只盖了 build、没有正文证明的缓存（CDB-4）
        let dir = tmp_dir("past-unproven-cache");
        seed_cache(&dir, PAST_SETS_BUILD, &cards);
        let mut db = db_in(&dir);
        assert!(db.load_cache_only("zhCN"));
        assert_eq!(db.build, Some(PAST_SETS_BUILD));
        assert_eq!(past_pool_ids(&db), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// H-103 ③：按 build 目录下载到的卡表就是 [`PAST_SETS_BUILD`] → 有值；meta 记了正文摘要，重开仍确定。
    #[test]
    fn past_pool_is_given_for_a_build_directory_download() {
        let dir = tmp_dir("past-build-dir");
        let stub = StubHttpClient::new();
        stub.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            snapshot::hsjson_fixture::latest_index(PAST_SETS_BUILD),
        );
        stub.route_json(
            snapshot::hsjson_build_cards_url(PAST_SETS_BUILD, "zhCN"),
            &past_pool_cards(),
        );
        let mut db = db_in(&dir);
        db.load(&stub, "zhCN", true);
        assert_eq!(db.source, Some(CardsDbSource::Network));
        assert_eq!(db.build, Some(PAST_SETS_BUILD));
        assert_eq!(db.facts_build, Some(PAST_SETS_BUILD));
        assert_eq!(past_pool_ids(&db), Some(vec!["BOT_PAST".to_owned()]));
        let mut reopened = db_in(&dir);
        assert!(reopened.load_cache_only("zhCN"));
        assert_eq!(
            past_pool_ids(&reopened),
            Some(vec!["BOT_PAST".to_owned()]),
            "meta 记了正文摘要，重开仍确定是该 build"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `card-support-questions.md` Q25：任务、带 `DONT_PICK_FROM_SUBSETS` 标志的牌与几张点名的单卡不进普通生成池；
    /// `ids` 池与点名机制的池照常（成员带标志也照常）。
    #[test]
    fn quests_and_named_cards_stay_out_of_ordinary_generation_pools() {
        let dir = tmp_dir("quests");
        let mut db = db_in(&dir);
        let mk = |id: &str, dbf: i64, mechanic: Option<&str>| CardDataWire {
            id: id.into(),
            dbf_id: dbf,
            name: format!("name-{id}"),
            cost: 1.0,
            card_type: Some("SPELL".into()),
            set: Some("UNGORO".into()),
            collectible: Some(true),
            mechanics: mechanic.map(|m| vec![m.to_owned()]),
            ..CardDataWire::default()
        };
        db.load_from_array(vec![
            CardDataWire {
                mechanics: Some(vec!["QUEST".into(), "DONT_PICK_FROM_SUBSETS".into()]),
                ..mk("UNG_028", 1, None)
            },
            mk("TOY_378", 2, None),
            mk("JAIL_500", 3, None),
            mk("PLAIN", 4, None),
            mk("DRG_099", 5, Some("DONT_PICK_FROM_SUBSETS")),
            mk("BT_850", 6, None),
        ]);
        let ids = |filter: GenPoolFilter| -> Vec<String> {
            db.collectible_pool_filtered(&filter, CardPoolFormat::Wild, None)
                .into_iter()
                .map(|c| c.id)
                .collect()
        };
        let any = GenPoolFilter {
            any_class: Some(true),
            ..GenPoolFilter::default()
        };
        assert_eq!(ids(any.clone()), ["PLAIN"]);
        assert_eq!(
            ids(GenPoolFilter {
                mechanic: Some("QUEST".into()),
                ..any.clone()
            }),
            ["UNG_028"],
            "点名机制的池不受标志影响"
        );
        assert_eq!(
            ids(GenPoolFilter {
                ids: Some(vec!["TOY_378".into(), "DRG_099".into()]),
                ..any
            }),
            ["DRG_099", "TOY_378"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `card-support-questions.md` Q24 的全局排除：Firestone `BAN_LIST_ARENA` 的牌只在竞技场的普通生成里不出。
    #[test]
    fn arena_bans_only_apply_to_arena_generation() {
        let dir = tmp_dir("arena-bans");
        let mut db = db_in(&dir);
        let mk = |id: &str, dbf: i64| CardDataWire {
            id: id.into(),
            dbf_id: dbf,
            name: format!("name-{id}"),
            cost: 1.0,
            card_type: Some("SPELL".into()),
            set: Some("TIME_TRAVEL".into()),
            collectible: Some(true),
            ..CardDataWire::default()
        };
        db.load_from_array(vec![mk("END_001", 1), mk("PLAIN", 2)]);
        let any = GenPoolFilter {
            any_class: Some(true),
            ..GenPoolFilter::default()
        };
        let ids = |filter: &GenPoolFilter, format| -> Vec<String> {
            db.collectible_pool_filtered(filter, format, None)
                .into_iter()
                .map(|c| c.id)
                .collect()
        };
        assert_eq!(ids(&any, CardPoolFormat::Arena), ["PLAIN"]);
        assert_eq!(ids(&any, CardPoolFormat::Wild), ["END_001", "PLAIN"]);
        let named = GenPoolFilter {
            ids: Some(vec!["END_001".into()]),
            ..any
        };
        assert_eq!(
            ids(&named, CardPoolFormat::Arena),
            ["END_001"],
            "点名的池照常"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// trait 侧的 `collectible_pool` 与本包的
    /// `collectible_pool_filtered` 同口径：格式裁剪照旧，过滤器为空即全卡池。
    #[test]
    fn trait_collectible_pool_applies_format_and_filter() {
        let dir = tmp_dir("fmt");
        let mut db = db_in(&dir);
        let mut wild_only = card("W_1", 1, 1.0);
        wild_only.set = Some("GVG".into());
        db.load_from_array(vec![card("S_1", 2, 1.0), wild_only]);
        let any = GenPoolFilter {
            any_class: Some(true),
            ..GenPoolFilter::default()
        };
        let ids = |v: Vec<CardData>| -> Vec<String> { v.into_iter().map(|c| c.id).collect() };
        assert_eq!(
            ids(hm_core::CardsDb::collectible_pool(
                &db,
                &any,
                hm_core::cards_db::CardPoolFormat::Standard,
                None
            )),
            vec!["S_1".to_string()],
            "standard 只留标准系列"
        );
        assert_eq!(
            hm_core::CardsDb::collectible_pool(
                &db,
                &any,
                hm_core::cards_db::CardPoolFormat::Wild,
                None
            )
            .len(),
            2,
            "wild = 全卡池"
        );
        assert!(
            hm_core::CardsDb::collectible_pool(
                &db,
                &any,
                hm_core::cards_db::CardPoolFormat::None,
                None
            )
            .is_empty(),
            "none 不出候选"
        );
        let minions_only = GenPoolFilter {
            any_class: Some(true),
            card_type: Some("MINION".into()),
            ..GenPoolFilter::default()
        };
        assert!(
            hm_core::CardsDb::collectible_pool(
                &db,
                &minions_only,
                hm_core::cards_db::CardPoolFormat::Wild,
                None
            )
            .is_empty(),
            "夹具卡没有 type，随从过滤器一张都不该命中"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_filters_and_limits() {
        let dir = tmp_dir("search");
        let mut db = db_in(&dir);
        let mk = |id: &str, name: &str, cost: f64, ty: &str, rarity: &str| CardDataWire {
            id: id.into(),
            dbf_id: id.len() as i64 * 11,
            name: name.into(),
            cost,
            card_type: Some(ty.into()),
            rarity: Some(rarity.into()),
            card_class: Some("MAGE".into()),
            collectible: Some(true),
            ..CardDataWire::default()
        };
        let mut initial_hero = mk("HERO_1", "fire hero", 0.0, "HERO", "FREE");
        initial_hero.set = Some("HERO_SKINS".into());
        db.load_from_array(vec![
            mk("AAA_1", "fireball", 4.0, "SPELL", "FREE"),
            mk("AAA_2", "firelands", 9.0, "MINION", "LEGENDARY"),
            mk("BBB_1", "frost", 3.0, "SPELL", "COMMON"),
            mk("HERO_CARD", "fire hero card", 6.0, "HERO", "LEGENDARY"),
            initial_hero,
        ]);
        let hits = db.search_collectible("fire", 30, &SearchFilter::default());
        let ids: Vec<&str> = hits.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["AAA_1", "HERO_CARD", "AAA_2"],
            "可收藏英雄牌按名称可搜：{ids:?}"
        );
        let heroes = db.search_collectible(
            "",
            30,
            &SearchFilter {
                card_class: Some("MAGE".into()),
                card_type: Some("HERO".into()),
                ..SearchFilter::default()
            },
        );
        assert_eq!(
            heroes.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["HERO_CARD"],
            "职业浏览保留英雄卡，排除初始英雄"
        );
        // FREE 归 COMMON 桶
        let common = db.search_collectible(
            "fire",
            30,
            &SearchFilter {
                rarity: Some("common".into()),
                ..SearchFilter::default()
            },
        );
        assert_eq!(common.len(), 1);
        assert_eq!(common[0].id, "AAA_1");
        // 7+ 费
        let expensive = db.search_collectible(
            "fire",
            30,
            &SearchFilter {
                cost: Some("7+".into()),
                ..SearchFilter::default()
            },
        );
        assert_eq!(expensive.len(), 1);
        assert_eq!(expensive[0].id, "AAA_2");
        // 少于两字符且无职业过滤 → 空
        assert!(db
            .search_collectible("f", 30, &SearchFilter::default())
            .is_empty());
        // limit 生效
        assert_eq!(
            db.search_collectible("fire", 1, &SearchFilter::default())
                .len(),
            1
        );
        let mut wild = mk("OLD", "fire wild", 0.0, "SPELL", "COMMON");
        wild.set = Some("GVG".into());
        let mut standard = mk("NEW", "fire standard", 6.0, "HERO", "LEGENDARY");
        standard.set = Some("CORE".into());
        db.load_from_array(vec![wild, standard]);
        assert_eq!(
            db.search_collectible("fire", 1, &SearchFilter::default())[0].id,
            "OLD",
            "未指定格式仍搜全系列"
        );
        let standard = db.search_collectible(
            "fire",
            1,
            &SearchFilter {
                standard_only: true,
                ..SearchFilter::default()
            },
        );
        assert_eq!(standard[0].id, "NEW", "标准过滤必须先于 limit");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bg_minions_group_by_tier() {
        let dir = tmp_dir("bg");
        let mut db = db_in(&dir);
        let mk = |id: &str, tier: f64, cost: f64| CardDataWire {
            id: id.into(),
            dbf_id: id.len() as i64 * 3,
            name: format!("n-{id}"),
            cost,
            tech_level: Some(tier),
            bg_pool: Some(true),
            ..CardDataWire::default()
        };
        let mut not_pool = mk("NP", 1.0, 1.0);
        not_pool.bg_pool = Some(false);
        db.load_from_array(vec![
            mk("T1_B", 1.0, 3.0),
            mk("T1_A", 1.0, 1.0),
            mk("T2", 2.0, 2.0),
            not_pool,
        ]);
        let tiers = db.bg_minions_by_tier();
        assert_eq!(tiers.len(), 2);
        let t1: Vec<&str> = tiers[&1].iter().map(|c| c.id.as_str()).collect();
        assert_eq!(t1, vec!["T1_A", "T1_B"], "组内按 cost 排序");
        // 第二次走缓存，结果一致
        assert_eq!(db.bg_minions_by_tier().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn poison<T>(mutex: &Mutex<T>) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = mutex.lock();
            panic!("持锁时 panic");
        }));
        assert!(mutex.is_poisoned());
    }

    /// 池缓存的锁被 panic 毒化后照常取回：照样写缓存、同一份卡表恒返回同一个战棋池 `Arc`，换卡表时照样清空。
    #[test]
    fn poisoned_pool_caches_still_cache_and_clear() {
        let dir = tmp_dir("poisoned-pools");
        let mut db = db_in(&dir);
        let minion = |id: &str, tier: f64| CardDataWire {
            id: id.into(),
            dbf_id: id.len() as i64 * 3,
            name: format!("n-{id}"),
            cost: 1.0,
            tech_level: Some(tier),
            bg_pool: Some(true),
            ..CardDataWire::default()
        };
        db.load_from_array(vec![minion("OLD", 1.0), card("OLD_C", 11, 2.0)]);
        poison(&db.secret_pool);
        poison(&db.gen_pool_cache);
        poison(&db.bg_minions_cache);

        let first = db.bg_minions_by_tier();
        assert!(std::sync::Arc::ptr_eq(&first, &db.bg_minions_by_tier()));
        let pool = db.collectible_pool_filtered(&any_class(), CardPoolFormat::Wild, None);
        assert_eq!(
            pool.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["OLD_C"]
        );
        assert!(db
            .secrets_of_class_with("MAGE", CardPoolFormat::Wild, |_| false)
            .is_empty());
        assert_eq!(
            (lock(&db.gen_pool_cache).len(), lock(&db.secret_pool).len()),
            (1, 1),
            "毒化后照常写缓存"
        );

        db.load_from_array(vec![minion("NEW", 2.0), card("NEW_C", 12, 2.0)]);
        assert_eq!(
            (lock(&db.gen_pool_cache).len(), lock(&db.secret_pool).len()),
            (0, 0),
            "换卡表清空缓存"
        );
        let second = db.bg_minions_by_tier();
        assert!(!std::sync::Arc::ptr_eq(&first, &second));
        assert_eq!(second.keys().copied().collect::<Vec<_>>(), [2]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dark_gifts_and_special_pools_from_firestone() {
        let dir = tmp_dir("fs-pack");
        let mut db = db_in(&dir);
        db.load_from_array(vec![
            card("DG_1", 1, 1.0),
            card("DG_2", 2, 1.0),
            card("DG_3", 3, 1.0),
        ]);
        let mut pack = firestone::empty_firestone_pack();
        pack.version = "18.1".into();
        pack.related.insert("P".into(), vec!["DG_1".into()]);
        pack.groups.insert(
            "DARK_GIFTS".into(),
            vec!["DG_1".into(), "DG_2".into(), "DG_3".into()],
        );
        db.load_firestone_pack(Some(&pack));
        assert_eq!(db.firestone_version.as_deref(), Some("18.1"));
        assert_eq!(db.firestone_related_count, 1);
        assert!(db.is_dark_gift_id("DG_1"));
        assert!(db.is_dark_gift_id("CORE_DG_1"), "CORE_ 互查");
        assert!(!db.is_dark_gift_id("OTHER"));
        assert!(db.pool_looks_like_dark_gifts(&["DG_1", "DG_2", "DG_3"]));
        assert_eq!(
            db.special_pool_key_of(&["DG_1", "DG_2"]).as_deref(),
            Some("DARK_GIFTS")
        );
        // 空包清空状态
        db.load_firestone_pack(None);
        assert!(db.firestone_version.is_none());
        assert!(!db.is_dark_gift_id("DG_1"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pick_newest_related_clamps_future_mtime() {
        let related = |children: Value| {
            json!({ "children": children, "parents": {}, "construction": {
                "v": 1, "source": "official", "revision": "r", "covered": [1], "cards": {}
            }})
        };
        let old = related(json!({ "1": [2] }));
        let new = related(json!({ "3": [4] }));
        let picked = pick_newest_related(&[(old.clone(), 100), (new, 200)], 1_000).expect("pick");
        assert!(picked.children.contains_key("3"));
        // 未来文件钳到 now：与 now 相同的候选按「先到先得」
        let picked2 = pick_newest_related(
            &[(old, 5_000), (related(json!({ "9": [1] })), 1_000)],
            1_000,
        )
        .expect("pick");
        assert!(picked2.children.contains_key("1"));
        assert!(pick_newest_related(&[(json!({}), 1)], 10).is_none());
    }

    /// 没有构筑事实的关系缓存不是合法候选：再新也跳过，随包快照连同它的构筑事实胜出。
    #[test]
    fn pick_newest_related_skips_candidates_without_construction() {
        let bundled = json!({"children":{"1":[2]},"parents":{},"construction":{
            "v":1,"source":"official","revision":"sha256:offline","covered":[1,2],"cards":{}
        }});
        let stale = json!({"children":{"3":[4]},"parents":{}});
        let picked =
            pick_newest_related(&[(stale.clone(), 200), (bundled, 100)], 1_000).expect("随包合法");
        assert_eq!(
            picked.children.keys().collect::<Vec<_>>(),
            ["1"],
            "缺构筑事实的较新缓存不参与择优"
        );
        assert!(picked.construction.expect("构筑事实").card(1).is_some());
        assert!(pick_newest_related(&[(stale, 200)], 1_000).is_none());
    }

    #[test]
    fn load_uses_cache_and_writes_v7_plus_meta() {
        use crate::net::http_client::HttpResponse;
        let dir = tmp_dir("load");
        let stub = StubHttpClient::new();
        stub.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            b"<a href=\"/v1/251952/\">".to_vec(),
        );
        let url = snapshot::hsjson_cards_url("zhCN");
        let cards = |cost| json!([{ "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": cost, "collectible": true }]);
        let response = |body: &Value, etag: &str| HttpResponse {
            etag: Some(etag.into()),
            last_modified: Some("Wed, 14 Oct 2026 00:00:00 GMT".into()),
            ..HttpResponse::ok(body.to_string().into_bytes())
        };
        let unchanged = || HttpResponse {
            status: 304,
            body: Vec::new(),
            etag: None,
            last_modified: None,
        };
        stub.route_response(&url, response(&cards(4), "\"cards-1\""));
        let mut db = db_in(&dir);
        db.load(&stub, "zhCN", false);
        assert_eq!(db.status, CardsDbStatus::Ready);
        assert_eq!(db.source, Some(CardsDbSource::Network));
        assert_eq!(db.build, Some(251_952));
        assert_eq!(db.count(), 1);
        assert!(db.persist_error.is_none(), "{:?}", db.persist_error);
        // v7 + meta 落盘，且 meta 版本号与 TS 一致
        let cache_text = std::fs::read_to_string(dir.join("cards-zhCN-v7.json")).expect("v7");
        assert!(cache_text.starts_with('['), "裸数组，无信封：{cache_text}");
        let meta: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("cards-zhCN-v7.meta.json")).expect("meta"),
        )
        .expect("meta json");
        assert_eq!(meta["v"], json!(1));
        assert_eq!(meta["build"], json!(251_952));
        assert!(meta["fetchedAt"].is_number());

        // 同 build 也请求精确端点；有 validator 的缓存只接收 304，无需重新构建。
        stub.route_response(&url, unchanged());
        let downloads = stub.call_count(&snapshot::hsjson_cards_url("zhCN"));
        let mut db2 = db_in(&dir);
        db2.load(&stub, "zhCN", false);
        assert_eq!(db2.source, Some(CardsDbSource::Cache));
        assert_eq!(db2.build, Some(251_952));
        assert_eq!(
            stub.call_count(&snapshot::hsjson_cards_url("zhCN")),
            downloads + 1,
            "同 build 做条件复核"
        );
        assert_eq!(
            stub.last_request(&url).unwrap().headers,
            vec![("If-None-Match".into(), "\"cards-1\"".into())]
        );
        let before = db2.snapshot_copy();
        assert!(!load_cards_phased(
            &ExclusiveCardsDb(std::cell::RefCell::new(&mut db2)),
            &stub,
            "zhCN",
            false,
            |_, _| {}
        ));
        assert!(db2.shares_index_with(&before), "运行中的304保持index Arc");

        stub.route_response(&url, response(&cards(5), "\"cards-2\""));
        db2.load(&stub, "zhCN", false);
        assert_eq!(db2.get("CS2_029").unwrap().cost, 5);
        assert!(!db2.shares_index_with(&before), "同号重传更新真正卡体");
        let updated = db2.snapshot_copy();
        let meta_before = std::fs::read(db2.meta_path("zhCN")).unwrap();
        stub.route_response(&url, response(&json!({}), "\"invalid\""));
        db2.load(&stub, "zhCN", false);
        assert!(db2.shares_index_with(&updated));
        assert!(db2.error.is_some());
        assert_eq!(
            std::fs::read(db2.meta_path("zhCN")).unwrap(),
            meta_before,
            "非法新体不提交validator"
        );
        stub.route_response(&url, unchanged());
        db2.load(&stub, "zhCN", false);
        assert!(db2.shares_index_with(&updated));
        assert_eq!(stub.last_request(&url).unwrap().headers[0].1, "\"cards-2\"");

        let english = snapshot::hsjson_cards_url("enUS");
        stub.route_response(&english, response(&cards(6), "\"english\""));
        db2.load(&stub, "enUS", false);
        assert!(
            stub.last_request(&english).unwrap().headers.is_empty(),
            "validator不跨语言"
        );
        db2.sources.cards_api = "https://mirror.example/v1".into();
        let mirror = db2.sources.hsjson_cards_url("enUS");
        stub.route_bytes(
            db2.sources.hsjson_latest_index_url(),
            snapshot::hsjson_fixture::latest_index(251_952),
        );
        stub.route_response(&mirror, response(&cards(7), "\"mirror\""));
        db2.load(&stub, "enUS", false);
        assert!(
            stub.last_request(&mirror).unwrap().headers.is_empty(),
            "validator不跨数据源URL"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn conditional_cards_require_the_matching_persisted_body() {
        use crate::net::http_client::HttpResponse;
        let dir = tmp_dir("cards-validator-body");
        let cards = |cost| json!([{ "id":"CARD", "dbfId":1, "name":"Card", "cost":cost }]);
        seed_cache(&dir, 251_952, &cards(1)); // 旧用户 meta 无 validator。
        let url = snapshot::hsjson_build_cards_url(251_952, "zhCN");
        let stub = StubHttpClient::new();
        stub.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            snapshot::hsjson_fixture::latest_index(251_952),
        );
        let modified = "Wed, 14 Oct 2026 00:00:00 GMT";
        stub.route_response(
            &url,
            HttpResponse {
                last_modified: Some(modified.into()),
                ..HttpResponse::ok(cards(2).to_string().into_bytes())
            },
        );
        let mut db = db_in(&dir);
        db.load(&stub, "zhCN", false);
        assert!(stub.last_request(&url).unwrap().headers.is_empty());
        let before = db.snapshot_copy();
        stub.route_response(
            &url,
            HttpResponse {
                status: 304,
                body: Vec::new(),
                etag: None,
                last_modified: None,
            },
        );
        db.load(&stub, "zhCN", false);
        assert!(db.shares_index_with(&before));
        assert_eq!(
            stub.last_request(&url).unwrap().headers,
            vec![("If-Modified-Since".into(), modified.into())]
        );

        // 模拟正文提交后 meta 写失败：旧 hash 不允许对更新后的正文发旧条件头。
        std::fs::write(db.cache_path("zhCN"), cards(3).to_string()).unwrap();
        let mut reopened = db_in(&dir);
        reopened.load(&stub, "zhCN", false);
        assert!(stub.last_request(&url).unwrap().headers.is_empty());
        assert_eq!(reopened.get("CARD").unwrap().cost, 3);
        let error = reopened.error.clone().unwrap();
        assert!(error.detail.contains("304 without matching"), "{error:?}");
        assert_eq!(error.kind, hm_core::err_kind::ErrKind::Other);

        // 正文写入失败必须保留旧 meta，不能发布新 validator。
        let meta = std::fs::read(reopened.meta_path("zhCN")).unwrap();
        std::fs::remove_file(reopened.cache_path("zhCN")).unwrap();
        std::fs::create_dir(reopened.cache_path("zhCN")).unwrap();
        stub.route_response(
            &url,
            HttpResponse {
                etag: Some("\"new\"".into()),
                ..HttpResponse::ok(cards(4).to_string().into_bytes())
            },
        );
        reopened.load(&stub, "zhCN", true);
        assert!(reopened.persist_error.is_some());
        assert!(reopened.card_validator.is_none());
        assert_eq!(std::fs::read(reopened.meta_path("zhCN")).unwrap(), meta);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// F1-08 / WP-4F：`cardsApiBase` 配了镜像，build 探测与卡表下载都走镜像，缺省地址一次都不碰；
    /// 只读快照（`snapshot_copy`）带着同一份基址。
    #[test]
    fn load_downloads_from_the_configured_mirror() {
        let dir = tmp_dir("mirror");
        let mirror = DataSourceBases {
            cards_api: "https://hsjson.mirror.cn/v1".to_string(),
            ..DataSourceBases::default()
        };
        let stub = StubHttpClient::new();
        stub.route_bytes(
            "https://hsjson.mirror.cn/v1/latest/",
            b"<a href=\"/v1/251952/\">".to_vec(),
        );
        stub.route_json(
            "https://hsjson.mirror.cn/v1/latest/zhCN/cards.json",
            &json!([{ "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "collectible": true }]),
        );
        let mut db = CardsDb::new(
            &dir,
            CardsDbOptions {
                sources: mirror.clone(),
                ..CardsDbOptions::default()
            },
        );
        db.load(&stub, "zhCN", false);
        assert_eq!(db.source, Some(CardsDbSource::Network));
        assert_eq!(db.build, Some(251_952));
        assert_eq!(db.count(), 1);
        assert_eq!(stub.call_count(snapshot::HSJSON_LATEST_INDEX_URL), 0);
        assert_eq!(stub.call_count(&snapshot::hsjson_cards_url("zhCN")), 0);
        // IR-C-09-r1 之后卡表先按 build 目录取：这一请求同样走镜像（镜像没登记 build 目录
        // → 404 → 回落镜像别名）。只查别名的话，build 目录误打缺省地址也会被 404 回落掩住、
        // 照样绿（int-r6）。
        assert_eq!(
            stub.call_count("https://hsjson.mirror.cn/v1/251952/zhCN/cards.json"),
            1,
            "build 目录走镜像"
        );
        assert_eq!(
            stub.call_count(&snapshot::hsjson_build_cards_url(251_952, "zhCN")),
            0,
            "build 目录也不碰缺省地址"
        );
        assert_eq!(db.snapshot_copy().sources, mirror);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn forced_refresh_reprobes_build_after_download() {
        // CR-35：强制刷新不能拿启动时缓存的 latest_build 盖章（跨补丁后下次启动会再下一遍）
        let dir = tmp_dir("force-build");
        let stub = StubHttpClient::new();
        stub.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            b"<a href=\"/v1/251952/\">".to_vec(),
        );
        stub.route_json(
            snapshot::hsjson_cards_url("zhCN"),
            &json!([{ "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "collectible": true }]),
        );
        db_in(&dir).load(&stub, "zhCN", false);
        // 旧源没有 validator：同 build 完整复核，不能仅凭 build 永久跳过。
        let mut db = db_in(&dir);
        db.load(&stub, "zhCN", false);
        assert_eq!(db.source, Some(CardsDbSource::Network));
        assert_eq!(db.build, Some(251_952));
        // 会话中途上线新补丁，用户点「刷新卡库」
        stub.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            b"<a href=\"/v1/260000/\">".to_vec(),
        );
        db.load(&stub, "zhCN", true);
        assert_eq!(db.build, Some(260_000), "下载成功后必须重探 build");
        let meta: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("cards-zhCN-v7.meta.json")).expect("meta"),
        )
        .expect("meta json");
        assert_eq!(meta["build"], json!(260_000));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 在缓存目录里放一份 v7 卡表 + meta（`build` 盖章）。
    fn seed_cache(dir: &Path, build: i64, cards: &Value) {
        std::fs::write(dir.join("cards-zhCN-v7.json"), cards.to_string()).expect("写缓存");
        std::fs::write(
            dir.join("cards-zhCN-v7.meta.json"),
            json!({ "v": 1, "build": build, "fetchedAt": system_now_ms() }).to_string(),
        )
        .expect("写 meta");
    }

    fn cached_build(dir: &Path) -> Option<i64> {
        let meta: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("cards-zhCN-v7.meta.json")).expect("meta"),
        )
        .expect("meta json");
        meta["build"].as_i64()
    }

    /// 目录索引按调用次序依次应答（最后一份一直留着），其余地址交给桩：模拟「下载期间上游换了 build」。
    #[derive(Debug)]
    struct SequencedIndex {
        stub: StubHttpClient,
        bodies: Mutex<std::collections::VecDeque<String>>,
    }

    impl HttpClient for SequencedIndex {
        fn fetch_response_limited_with_progress(
            &self,
            req: &HttpRequest,
            progress: &mut dyn FnMut(u64, Option<u64>),
        ) -> Result<crate::net::http_client::HttpResponse, HttpError> {
            if req.url == snapshot::HSJSON_LATEST_INDEX_URL {
                let mut bodies = self.bodies.lock().expect("lock");
                let body = if bodies.len() > 1 {
                    bodies.pop_front()
                } else {
                    bodies.front().cloned()
                };
                return body
                    .map(|b| crate::net::http_client::HttpResponse::ok(b.into_bytes()))
                    .ok_or(HttpError::Status(404));
            }
            self.stub
                .fetch_response_limited_with_progress(req, progress)
        }
    }

    /// IR-C-09-r1：卡表按目录索引给出的 build 目录下载（`/v1/<build>/<locale>/cards.json`），不走
    /// `latest/` 别名。2026-09-24 实抓：`/v1/latest/` 索引 `cf-cache-status: REVALIDATED` 的同时，
    /// `latest/zhCN/cards.json` 是 `UPDATING`、`age: 284`——CDN 正拿旧副本应答（两者都是
    /// `stale-while-revalidate=1800`、各自缓存）。旧实现按别名下载、再探索引盖章：旧卡表被盖成新
    /// build，之后启动与追版本都认为已是最新，新卡直到下一个 build 都显示成 `#dbf`。
    #[test]
    fn download_uses_the_build_directory_named_by_the_index() {
        let dir = tmp_dir("build-dir");
        let old_cards = json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]);
        seed_cache(&dir, 251_951, &old_cards);
        let sources = DataSourceBases::default();
        let stub = StubHttpClient::new();
        stub.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            snapshot::hsjson_fixture::LATEST_INDEX_251952,
        );
        // 别名：CDN 还拿着上一个 build 的副本
        stub.route_json(snapshot::hsjson_cards_url("zhCN"), &old_cards);
        stub.route_json(
            sources.hsjson_build_cards_url(251_952, "zhCN"),
            &json!([
                { "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 },
                { "id": "NEW_1", "dbfId": 2, "name": "新", "cost": 2 }
            ]),
        );
        let mut db = db_in(&dir);
        db.load(&stub, "zhCN", false);
        assert_eq!(db.source, Some(CardsDbSource::Network));
        assert_eq!(db.build, Some(251_952));
        assert!(db.get("NEW_1").is_some(), "装的是 251952 目录里的卡表");
        assert_eq!(
            stub.call_count(&sources.hsjson_build_cards_url(251_952, "zhCN")),
            1
        );
        assert_eq!(
            stub.call_count(&snapshot::hsjson_cards_url("zhCN")),
            0,
            "上游有 build 目录时不碰 latest 别名"
        );
        assert_eq!(cached_build(&dir), Some(251_952));
        let cached = std::fs::read_to_string(dir.join("cards-zhCN-v7.json")).expect("缓存");
        assert!(cached.contains("NEW_1"), "落盘的也是 251952 的卡表");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 一律连不上（传输层失败），记下每次请求：看卡表正文被给了几次尝试。
    #[derive(Debug, Default)]
    struct DeadNet {
        seen: Mutex<Vec<HttpRequest>>,
    }

    impl HttpClient for DeadNet {
        fn fetch_response_limited_with_progress(
            &self,
            req: &HttpRequest,
            _progress: &mut dyn FnMut(u64, Option<u64>),
        ) -> Result<crate::net::http_client::HttpResponse, HttpError> {
            self.seen.lock().expect("lock").push(req.clone());
            Err(HttpError::Network(
                "error sending request for url (https://api.hearthstonejson.com/v1/latest/)".into(),
            ))
        }
    }

    /// 真机验收 H-2（M26）：「刷新卡牌数据」（强制下载）时目录索引探测根本没连上（断网 / 代理指向死端口）——
    /// 卡表正文只试一次，失败原文落到 `error`、保留旧库；探测有应答（404）时正文照旧按 3 次重试。
    #[test]
    fn forced_refresh_tries_once_when_the_source_is_unreachable() {
        let dir = tmp_dir("dead-net");
        let old_cards = json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]);
        seed_cache(&dir, 251_951, &old_cards);
        let mut db = db_in(&dir);
        // 先从缓存装好（索引 404 = 有应答但探不到 build，缓存按 mtime 算新鲜，不下载）
        db.load(&StubHttpClient::new(), "zhCN", false);
        assert_eq!(db.status, CardsDbStatus::Ready);
        assert!(db.get("OLD_1").is_some());

        let dead = DeadNet::default();
        db.load(&dead, "zhCN", true);
        let seen = dead.seen.lock().expect("lock").clone();
        let urls: Vec<&str> = seen.iter().map(|r| r.url.as_str()).collect();
        assert_eq!(
            urls,
            vec![
                snapshot::HSJSON_LATEST_INDEX_URL.to_string(),
                snapshot::hsjson_cards_url("zhCN"),
            ],
            "先探目录索引，再取一次别名卡表"
        );
        assert_eq!(seen[1].max_attempts, 1, "探测没连上：正文只试一次");
        assert_eq!(db.status, CardsDbStatus::Ready, "保留旧库");
        assert!(db.get("OLD_1").is_some());
        assert!(
            db.error
                .as_ref()
                .is_some_and(|e| e.kind == hm_core::err_kind::ErrKind::Net
                    && e.detail.contains("error sending request")),
            "连不上判成「网络不可达」，原文留着：{:?}",
            db.error
        );

        // 对照：探测有应答（404）时正文照旧按配置的次数重试
        let stub = StubHttpClient::new();
        db.load(&stub, "zhCN", true);
        let alias = stub
            .last_request(&snapshot::hsjson_cards_url("zhCN"))
            .expect("取过别名卡表");
        assert_eq!(
            alias.max_attempts,
            CardsDbOptions::default().download_max_attempts
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// IR-C-09-r1：build 目录因超时 / 5xx 失败时不再回落到别名多等一轮（别名同源，大概率同样失败）；
    /// 只有 403 / 404（镜像没有逐 build 目录）才回落。
    #[test]
    fn build_directory_outage_does_not_fall_back_to_the_alias() {
        let dir = tmp_dir("build-dir-503");
        let old_cards = json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]);
        seed_cache(&dir, 251_951, &old_cards);
        let sources = DataSourceBases::default();
        let stub = StubHttpClient::new();
        stub.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            snapshot::hsjson_fixture::LATEST_INDEX_251952,
        );
        stub.route_status(sources.hsjson_build_cards_url(251_952, "zhCN"), 503);
        stub.route_json(snapshot::hsjson_cards_url("zhCN"), &old_cards);
        let mut db = db_in(&dir);
        db.load(&stub, "zhCN", false);
        assert_eq!(stub.call_count(&snapshot::hsjson_cards_url("zhCN")), 0);
        assert_eq!(db.status, CardsDbStatus::Ready, "保留缓存");
        assert_eq!(db.build, Some(251_951));
        assert_eq!(db.latest_build, Some(251_952));
        assert_eq!(
            db.error,
            Some(hm_core::types::HostErrorVM {
                kind: hm_core::err_kind::ErrKind::Other,
                detail: "HTTP 503".into(),
            })
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// IR-C-09-r1：启动时本地 build **高于**探到的线上 build（CDN 拿旧索引应答 / 镜像落后）也算最新，
    /// 不下载——旧口径要求相等，会去下一份更旧的卡表把新卡库换掉（与「已装好先探 build」口径不一致）。
    #[test]
    fn startup_keeps_a_cache_newer_than_the_probed_build() {
        let dir = tmp_dir("cache-newer");
        seed_cache(
            &dir,
            251_952,
            &json!([
                { "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 },
                { "id": "NEW_1", "dbfId": 2, "name": "新", "cost": 2 }
            ]),
        );
        let sources = DataSourceBases::default();
        let stub = StubHttpClient::new();
        stub.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            snapshot::hsjson_fixture::latest_index(251_951),
        );
        let stale = json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]);
        stub.route_json(snapshot::hsjson_cards_url("zhCN"), &stale);
        stub.route_json(sources.hsjson_build_cards_url(251_951, "zhCN"), &stale);
        let mut db = db_in(&dir);
        db.load(&stub, "zhCN", false);
        assert_eq!(db.source, Some(CardsDbSource::Cache));
        assert_eq!(db.build, Some(251_952));
        assert_eq!(db.latest_build, Some(251_951));
        assert!(db.get("NEW_1").is_some());
        assert!(db.error.is_none(), "{:?}", db.error);
        assert_eq!(stub.call_count(&snapshot::hsjson_cards_url("zhCN")), 0);
        assert_eq!(
            stub.call_count(&sources.hsjson_build_cards_url(251_951, "zhCN")),
            0
        );
        assert_eq!(cached_build(&dir), Some(251_952));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// IR-C-09-r1：镜像没有逐 build 目录、回落到 `latest/` 别名时，下载前后两次探测不一致（下载期间
    /// 上游换了 build）就按**较小**的盖章——别名给的可能还是旧卡表。旧实现拿下载后那次盖章，
    /// 旧卡表被标成新 build。盖小号的代价只是下一轮再下一次；`latest_build` 记新的，状态页与追版本都
    /// 看得到「数据源已有新 build」。
    #[test]
    fn alias_fallback_stamps_the_older_of_the_two_probes() {
        let dir = tmp_dir("alias-min");
        let cards = json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]);
        seed_cache(&dir, 251_950, &cards);
        let stub = StubHttpClient::new();
        // 两个 build 目录都没登记（404）= 镜像只同步了 latest/
        stub.route_json(snapshot::hsjson_cards_url("zhCN"), &cards);
        let http = SequencedIndex {
            stub,
            bodies: Mutex::new(
                [
                    snapshot::hsjson_fixture::latest_index(251_951),
                    snapshot::hsjson_fixture::latest_index(251_952),
                ]
                .into_iter()
                .collect(),
            ),
        };
        let mut db = db_in(&dir);
        db.load(&http, "zhCN", false);
        assert_eq!(db.source, Some(CardsDbSource::Network));
        assert_eq!(
            http.stub.call_count(&snapshot::hsjson_cards_url("zhCN")),
            1,
            "回落到别名"
        );
        assert_eq!(db.build, Some(251_951), "两次探测取小的盖章");
        assert_eq!(db.latest_build, Some(251_952));
        assert_eq!(cached_build(&dir), Some(251_951));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// CDB-4：缓存 meta 的 build 只有证明卡表就是它时才当补充事实的版本——meta 记的正文摘要一致，
    /// 或摘要一致的 validator 来自这个 build 的目录；否则事实未知（TIME_211 不带 FABLED）。
    #[test]
    fn cached_build_is_a_facts_version_only_when_the_body_is_proven() {
        let dir = tmp_dir("facts-proof");
        let body = json!([{ "id": "TIME_211", "dbfId": 119_928, "name": "Fabled", "cost": 5 }])
            .to_string();
        let hash = hm_core::util::sha256_hex(body.as_bytes());
        let fabled = |meta: Value| {
            std::fs::write(dir.join("cards-zhCN-v7.json"), &body).expect("写缓存");
            std::fs::write(dir.join("cards-zhCN-v7.meta.json"), meta.to_string()).expect("写 meta");
            let mut db = db_in(&dir);
            assert!(db.load_cache_only("zhCN"));
            assert_eq!(db.build, Some(256_589), "比新旧用的 build 照旧");
            db.get("TIME_211").expect("卡").has_mechanic("FABLED")
        };
        let validator = |url: String| {
            json!({
                "url": url, "locale": "zhCN", "build": 256_589,
                "etag": "\"e\"", "lastModified": null, "cacheHash": hash
            })
        };
        assert!(!fabled(json!({ "v": 1, "build": 256_589 })), "没有证明");
        assert!(fabled(
            json!({ "v": 1, "build": 256_589, "bodySha256": hash })
        ));
        assert!(
            !fabled(json!({ "v": 1, "build": 256_589, "bodySha256": "0".repeat(64) })),
            "meta 之后正文换过"
        );
        let build_dir = DataSourceBases::default().hsjson_build_cards_url(256_589, "zhCN");
        assert!(fabled(
            json!({ "v": 1, "build": 256_589, "validator": validator(build_dir) })
        ));
        assert!(
            !fabled(json!({
                "v": 1, "build": 256_589,
                "validator": validator(snapshot::hsjson_cards_url("zhCN"))
            })),
            "别名下载的卡表"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// CDB-4：按 build 目录下载的卡表带补充事实、meta 记正文摘要；回落到别名的只盖保守的 build，
    /// 事实未知、不记摘要。重开读缓存与下载时同口径。
    #[test]
    fn only_build_directory_downloads_carry_facts() {
        let cards = json!([{ "id": "TIME_211", "dbfId": 119_928, "name": "Fabled", "cost": 5 }]);
        let sources = DataSourceBases::default();
        for exact in [true, false] {
            let dir = tmp_dir(if exact { "facts-dir" } else { "facts-alias" });
            let stub = StubHttpClient::new();
            stub.route_bytes(
                snapshot::HSJSON_LATEST_INDEX_URL,
                snapshot::hsjson_fixture::latest_index(256_589),
            );
            if exact {
                stub.route_json(sources.hsjson_build_cards_url(256_589, "zhCN"), &cards);
            } else {
                stub.route_json(snapshot::hsjson_cards_url("zhCN"), &cards);
            }
            let mut db = db_in(&dir);
            db.load(&stub, "zhCN", true);
            assert_eq!(db.build, Some(256_589), "exact={exact}");
            assert_eq!(
                db.get("TIME_211").expect("卡").has_mechanic("FABLED"),
                exact
            );
            let meta: Value = serde_json::from_str(
                &std::fs::read_to_string(dir.join("cards-zhCN-v7.meta.json")).expect("meta"),
            )
            .expect("json");
            assert_eq!(meta.get("bodySha256").is_some(), exact, "{meta}");
            let mut reopened = db_in(&dir);
            assert!(reopened.load_cache_only("zhCN"));
            assert_eq!(
                reopened.get("TIME_211").expect("卡").has_mechanic("FABLED"),
                exact
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    fn minion(id: &str, dbf: i64, cost: i64, text: &str) -> Value {
        json!({
            "id": id, "dbfId": dbf, "name": id, "cost": cost, "type": "MINION",
            "set": "EMERALD_DREAM", "collectible": true, "text": text
        })
    }

    fn meta_of(dir: &Path) -> Value {
        serde_json::from_str(
            &std::fs::read_to_string(dir.join("cards-zhCN-v7.meta.json")).expect("meta"),
        )
        .expect("json")
    }

    /// CDB-2：卡表不是审阅过的 build 时，按 build 目录取上一份审阅过的 build（256589）的同语言卡表逐卡比对：
    /// 记录相同的卡沿用它的补充事实，新卡与改过的卡事实未知；比对结果随正文摘要记进 meta，重开照用。
    #[test]
    fn uncovered_build_inherits_facts_of_unchanged_cards() {
        let dir = tmp_dir("inherit");
        let sources = DataSourceBases::default();
        let reviewed = json!([
            minion("BE_013", 132_339, 10, "Old God"),
            minion("TIME_211", 119_928, 5, "Fabled"),
            minion("PLAIN_1", 1, 5, "plain"),
        ]);
        let patched = json!([
            minion("BE_013", 132_339, 10, "Old God"),
            minion("TIME_211", 119_928, 5, "Fabled, now rewritten"),
            minion("PLAIN_1", 1, 5, "plain"),
            minion("NEW_1", 2, 5, "new"),
        ]);
        let stub = StubHttpClient::new();
        stub.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            snapshot::hsjson_fixture::latest_index(257_000),
        );
        stub.route_json(sources.hsjson_build_cards_url(257_000, "zhCN"), &patched);
        stub.route_json(sources.hsjson_build_cards_url(256_589, "zhCN"), &reviewed);
        let mut db = db_in(&dir);
        db.load(&stub, "zhCN", true);
        assert_eq!(db.build, Some(257_000));
        assert_eq!(db.facts_build, Some(256_589));
        let check = |db: &CardsDb| {
            let facts = |id: &str| hm_core::CardsDb::mechanic_facts(db, id);
            assert_eq!(facts("BE_013"), MechanicFacts::Inherited);
            assert_eq!(facts("PLAIN_1"), MechanicFacts::Inherited);
            assert_eq!(facts("TIME_211"), MechanicFacts::Unknown, "改过的卡");
            assert_eq!(facts("NEW_1"), MechanicFacts::Unknown, "新卡");
            assert_eq!(facts("MISSING"), MechanicFacts::Unknown);
            assert!(db.get("BE_013").expect("卡").has_mechanic("OLD_GOD"));
            assert!(!db.get("TIME_211").expect("卡").has_mechanic("FABLED"));
            let ordinary = GenPoolFilter {
                card_type: Some("MINION".into()),
                ..any_class()
            };
            let pool = |filter: &GenPoolFilter| {
                let ids: Vec<String> = hm_core::CardsDb::collectible_pool(
                    db,
                    filter,
                    hm_core::cards_db::CardPoolFormat::Wild,
                    None,
                )
                .into_iter()
                .map(|c| c.id)
                .collect();
                let unknown = hm_core::CardsDb::collectible_pool_unknown(
                    db,
                    filter,
                    hm_core::cards_db::CardPoolFormat::Wild,
                    None,
                );
                (ids, unknown)
            };
            assert_eq!(
                pool(&ordinary),
                (vec!["PLAIN_1".to_owned()], 2),
                "古神照旧排除；新卡与改过的卡可能是古神 / 奇闻，不列为确定候选"
            );
            let objectives = GenPoolFilter {
                mechanic: Some("OBJECTIVE".into()),
                ..ordinary.clone()
            };
            assert_eq!(pool(&objectives), (Vec::new(), 2), "不能当成确定为空");
            let ten = GenPoolFilter {
                cost: Some(10),
                ..ordinary
            };
            assert_eq!(pool(&ten), (Vec::new(), 0), "费用排除了未知的卡");
        };
        check(&db);
        let meta = meta_of(&dir);
        let body = std::fs::read(dir.join("cards-zhCN-v7.json")).expect("正文");
        assert_eq!(
            meta["factsInherit"],
            json!({
                "from": 256_589,
                "bodySha256": hm_core::util::sha256_hex(&body),
                "changed": ["NEW_1", "TIME_211"]
            })
        );
        let mut reopened = db_in(&dir);
        assert!(reopened.load_cache_only("zhCN"));
        assert_eq!(reopened.facts_build, Some(256_589));
        check(&reopened);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 带 `If-None-Match` 的卡表请求一律 304（正文没变），其余交给桩。
    #[derive(Debug)]
    struct Conditional(StubHttpClient);

    impl HttpClient for Conditional {
        fn fetch_response_limited_with_progress(
            &self,
            req: &HttpRequest,
            progress: &mut dyn FnMut(u64, Option<u64>),
        ) -> Result<crate::net::http_client::HttpResponse, HttpError> {
            if req.headers.iter().any(|(name, _)| name == "If-None-Match") {
                return Ok(crate::net::http_client::HttpResponse {
                    status: 304,
                    body: Vec::new(),
                    etag: None,
                    last_modified: None,
                });
            }
            self.0.fetch_response_limited_with_progress(req, progress)
        }
    }

    /// CDB-2：比对用的卡表这次取不到（超时 / 5xx）时事实全部未知，不记比对、不留 validator，下一次下载整份重下
    /// 再比；数据源压根没有那份卡表（404）时记下“比不了”、留着 validator，换审阅 build 之前不再重下。
    #[test]
    fn unreachable_reviewed_table_leaves_facts_unknown() {
        let sources = DataSourceBases::default();
        let patched = json!([minion("BE_013", 132_339, 10, "Old God")]);
        for transient in [true, false] {
            let dir = tmp_dir(if transient {
                "inherit-503"
            } else {
                "inherit-404"
            });
            let http = Conditional(StubHttpClient::new());
            http.0.route_bytes(
                snapshot::HSJSON_LATEST_INDEX_URL,
                snapshot::hsjson_fixture::latest_index(257_000),
            );
            http.0.route_response(
                sources.hsjson_build_cards_url(257_000, "zhCN"),
                crate::net::http_client::HttpResponse {
                    etag: Some("\"p\"".into()),
                    ..crate::net::http_client::HttpResponse::ok(patched.to_string().into_bytes())
                },
            );
            let reviewed_url = sources.hsjson_build_cards_url(256_589, "zhCN");
            if transient {
                http.0.route_status(&reviewed_url, 503);
            }
            let mut db = db_in(&dir);
            db.load(&http, "zhCN", true);
            assert_eq!(db.build, Some(257_000), "transient={transient}");
            assert_eq!(db.facts_build, None);
            assert_eq!(
                hm_core::CardsDb::mechanic_facts(&db, "BE_013"),
                MechanicFacts::Unknown
            );
            assert!(!db.get("BE_013").expect("卡").has_mechanic("OLD_GOD"));
            assert_eq!(db.card_validator.is_some(), !transient);
            let meta = meta_of(&dir);
            assert_eq!(meta.get("validator").is_some(), !transient, "{meta}");
            if transient {
                assert!(meta.get("factsInherit").is_none(), "{meta}");
            } else {
                assert_eq!(meta["factsInherit"]["from"], json!(256_589));
                assert!(meta["factsInherit"].get("changed").is_none(), "{meta}");
            }
            let mut reopened = db_in(&dir);
            assert!(reopened.load_cache_only("zhCN"));
            assert_eq!(
                hm_core::CardsDb::mechanic_facts(&reopened, "BE_013"),
                MechanicFacts::Unknown
            );
            // 比对卡表恢复后：只有无条件重下的那一种补上比对
            http.0.route_json(&reviewed_url, &patched);
            let before = http.0.call_count(&reviewed_url);
            db.load(&http, "zhCN", false);
            assert_eq!(http.0.call_count(&reviewed_url) > before, transient);
            assert_eq!(
                hm_core::CardsDb::mechanic_facts(&db, "BE_013"),
                if transient {
                    MechanicFacts::Inherited
                } else {
                    MechanicFacts::Unknown
                }
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// CDB-2：meta 里的继承比对只在正文摘要对得上、且比的就是当前的继承来源时才用；比对过时（审阅 build 已换）
    /// 或摘要对不上时事实未知，并作废 validator 让下一次下载整份重下、重新比对。
    #[test]
    fn stale_or_foreign_inheritance_records_are_ignored() {
        let dir = tmp_dir("inherit-stale");
        let body = json!([minion("BE_013", 132_339, 10, "Old God")]).to_string();
        let hash = hm_core::util::sha256_hex(body.as_bytes());
        std::fs::write(dir.join("cards-zhCN-v7.json"), &body).expect("写缓存");
        let open = |inherit: Value| {
            let validator = json!({
                "url": "https://example.invalid/cards.json", "locale": "zhCN", "build": 257_000,
                "etag": "\"e\"", "lastModified": null, "cacheHash": hash
            });
            std::fs::write(
                dir.join("cards-zhCN-v7.meta.json"),
                json!({ "v": 1, "build": 257_000, "validator": validator, "factsInherit": inherit })
                    .to_string(),
            )
            .expect("写 meta");
            let mut db = db_in(&dir);
            db.load(&crate::net::http_client::OfflineHttpClient, "zhCN", false);
            assert_eq!(db.source, Some(CardsDbSource::Cache));
            (
                hm_core::CardsDb::mechanic_facts(&db, "BE_013"),
                db.card_validator.is_some(),
            )
        };
        assert_eq!(
            open(json!({ "from": 256_589, "bodySha256": hash, "changed": [] })),
            (MechanicFacts::Inherited, true)
        );
        for stale in [
            json!({ "from": 255_026, "bodySha256": hash, "changed": [] }),
            json!({ "from": 256_589, "bodySha256": "0".repeat(64), "changed": [] }),
            Value::Null,
        ] {
            assert_eq!(
                open(stale.clone()),
                (MechanicFacts::Unknown, false),
                "{stale}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// CDB-2 验收（C 的条件）：发版用的随包卡库逐卡都有审阅过的补充事实——随包 build 必须是审阅过的 build，
    /// 不能靠继承或留着未知的卡出包。
    #[test]
    fn release_snapshots_have_reviewed_facts_for_every_card() {
        let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        for locale in ["zhCN", "enUS"] {
            let dir = tmp_dir(&format!("release-{locale}"));
            let mut db = CardsDb::new(
                &dir,
                CardsDbOptions {
                    bundled_dir: Some(bundled.clone()),
                    ..CardsDbOptions::default()
                },
            );
            db.load(&crate::net::http_client::OfflineHttpClient, locale, false);
            assert_eq!(db.source, Some(CardsDbSource::Bundled), "{locale}");
            assert!(db.count() > 30_000, "{locale}: {}", db.count());
            assert_eq!(db.facts_build, db.build, "{locale}");
            let unreviewed: Vec<&str> = db
                .index
                .cards
                .iter()
                .filter(|c| hm_core::CardsDb::mechanic_facts(&db, &c.id) != MechanicFacts::Reviewed)
                .map(|c| c.id.as_str())
                .take(5)
                .collect();
            assert!(unreviewed.is_empty(), "{locale}: {unreviewed:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn load_offline_with_no_data_reports_error() {
        let dir = tmp_dir("offline");
        let stub = StubHttpClient::new();
        let mut db = db_in(&dir);
        db.load(&stub, "zhCN", false);
        assert_eq!(db.status, CardsDbStatus::Error);
        assert!(db.error.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B4-09：随包快照 build 新于用户缓存时改用随包并落成缓存——旧实现有缓存就不看随包，
    /// 较久没联网后升级、启动探测又失败时一直用旧缓存，新卡显示成 cardId。
    #[test]
    fn newer_bundled_snapshot_supersedes_older_cache_offline() {
        let dir = tmp_dir("bundled-newer");
        std::fs::write(
            dir.join("cards-zhCN-v7.json"),
            json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]).to_string(),
        )
        .expect("写缓存");
        std::fs::write(
            dir.join("cards-zhCN-v7.meta.json"),
            json!({ "v": 1, "build": 100, "fetchedAt": system_now_ms() }).to_string(),
        )
        .expect("写 meta");
        let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let bundled_build =
            peek_bundled_snapshot_build(Some(&bundled), "zhCN").expect("随包快照头部有 build");
        assert!(bundled_build > 100);
        let mut db = CardsDb::new(
            &dir,
            CardsDbOptions {
                bundled_dir: Some(bundled),
                ..CardsDbOptions::default()
            },
        );
        db.load(&StubHttpClient::new(), "zhCN", false); // 全部 404 = 离线
        assert_eq!(db.build, Some(bundled_build));
        assert!(db.count() > 1000, "用的是随包卡表：{}", db.count());
        assert!(db.get("OLD_1").is_none());
        let meta: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("cards-zhCN-v7.meta.json")).expect("meta"),
        )
        .expect("json");
        assert_eq!(meta["build"], json!(bundled_build), "随包落成用户缓存");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 真机验收 H-4：说不出 build 的缓存（meta 缺失）张数少于随包快照时改用随包并落成带 build 的缓存——
    /// 旧口径这类缓存一律压过随包（实测切到英文后 35807 张的旧缓存压过 36022 张的随包快照）；张数多于随包时照旧用缓存。
    #[test]
    fn bundled_snapshot_supersedes_smaller_cache_without_build() {
        let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let open = |dir: &Path| {
            CardsDb::new(
                dir,
                CardsDbOptions {
                    bundled_dir: Some(bundled.clone()),
                    ..CardsDbOptions::default()
                },
            )
        };
        let bundled_build =
            peek_bundled_snapshot_build(Some(&bundled), "enUS").expect("随包快照头部有 build");
        let bundled_count = load_bundled_snapshot_at(Some(&bundled), "enUS")
            .expect("随包英文快照")
            .cards
            .len();
        let old = json!([{ "id": "OLD_1", "dbfId": 1, "name": "Old", "cost": 1 }]);

        // v7 缓存没有 meta：说不出 build
        let dir = tmp_dir("unstamped-v7");
        std::fs::write(dir.join("cards-enUS-v7.json"), old.to_string()).expect("写缓存");
        let mut db = open(&dir);
        db.load(&StubHttpClient::new(), "enUS", false); // 全部 404 = 离线
        assert_eq!(db.build, Some(bundled_build));
        assert!(db.count() > 1000, "用的是随包卡表：{}", db.count());
        assert!(db.get("OLD_1").is_none());
        let meta: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("cards-enUS-v7.meta.json")).expect("meta"),
        )
        .expect("json");
        assert_eq!(
            meta["build"],
            json!(bundled_build),
            "随包落成带 build 的缓存"
        );
        let _ = std::fs::remove_dir_all(&dir);

        // 对照：张数多于随包的无 build 缓存照旧用缓存
        let dir = tmp_dir("unstamped-bigger");
        let rows: Vec<Value> = (1..=bundled_count + 1)
            .map(|i| json!({ "id": format!("GEN_{i}"), "dbfId": 10_000_000 + i, "name": format!("Card {i}"), "cost": 1 }))
            .collect();
        std::fs::write(
            dir.join("cards-enUS-v7.json"),
            Value::Array(rows).to_string(),
        )
        .expect("写缓存");
        let mut db = open(&dir);
        db.load(&StubHttpClient::new(), "enUS", false);
        assert_eq!(db.source, Some(CardsDbSource::Cache));
        assert_eq!(db.build, None);
        assert_eq!(db.count(), bundled_count + 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `cards-<locale>-v6.json` 与它的 meta 不是缓存（加 `elite` 字段时升到 v7，旧缓存里没有这个字段，
    /// `card-support-questions.md` Q21）：不算已有缓存、离线与只读缓存都不读它，读本地时删掉（复审 H-82）；
    /// 别的语言的旧缓存等那个语言读本地时再删。
    #[test]
    fn stale_cache_versions_are_never_read_and_get_removed() {
        let dir = tmp_dir("v6-orphan");
        let v6 = dir.join("cards-zhCN-v6.json");
        let v6_meta = dir.join("cards-zhCN-v6.meta.json");
        let other_locale = dir.join("cards-enUS-v6.json");
        std::fs::write(
            &v6,
            json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]).to_string(),
        )
        .expect("写 v6");
        std::fs::write(&v6_meta, json!({ "v": 1, "build": 1 }).to_string()).expect("写 v6 meta");
        std::fs::write(&other_locale, "[]").expect("写 enUS v6");
        let mut db = db_in(&dir);
        assert!(!db.has_cache("zhCN"));
        assert!(!db.load_cache_only("zhCN"));
        assert!(!v6.exists() && !v6_meta.exists(), "读本地时删掉旧版本");
        assert!(other_locale.exists());
        db.load(&StubHttpClient::new(), "zhCN", false); // 全部 404 = 离线
        assert_eq!(db.status, CardsDbStatus::Error);
        assert!(db.get("OLD_1").is_none());

        let stub = StubHttpClient::new();
        stub.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            snapshot::hsjson_fixture::latest_index(251_952),
        );
        stub.route_json(
            snapshot::hsjson_build_cards_url(251_952, "zhCN"),
            &json!([{ "id": "NEW_1", "dbfId": 2, "name": "新", "cost": 2 }]),
        );
        db.load(&stub, "zhCN", false);
        assert_eq!(db.source, Some(CardsDbSource::Network));
        assert!(db.get("NEW_1").is_some());
        assert!(dir.join("cards-zhCN-v7.json").exists());
        assert!(!v6.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B4-19：下载结果条数骤减（上游发布不完整）时拒收、保留旧库并记错误。
    #[test]
    fn collapsed_card_table_download_is_rejected() {
        let dir = tmp_dir("collapse");
        let stub = StubHttpClient::new();
        stub.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            b"<a href=\"/v1/100/\">".to_vec(),
        );
        let full: Vec<Value> = (1..=20)
            .map(|i| json!({ "id": format!("C_{i}"), "dbfId": i, "name": format!("卡{i}"), "cost": 1 }))
            .collect();
        stub.route_json(snapshot::hsjson_cards_url("zhCN"), &Value::Array(full));
        let mut db = db_in(&dir);
        db.load(&stub, "zhCN", false);
        assert_eq!(db.count(), 20);
        // 新 build 上线，但发布残缺：只剩 5 张
        stub.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            b"<a href=\"/v1/101/\">".to_vec(),
        );
        let broken: Vec<Value> = (1..=5)
            .map(|i| json!({ "id": format!("C_{i}"), "dbfId": i, "name": format!("卡{i}"), "cost": 1 }))
            .collect();
        stub.route_json(snapshot::hsjson_cards_url("zhCN"), &Value::Array(broken));
        db.load(&stub, "zhCN", true);
        assert_eq!(db.count(), 20, "保留旧库");
        assert_eq!(db.status, CardsDbStatus::Ready);
        assert!(
            db.error
                .as_ref()
                .is_some_and(|e| e.kind == hm_core::err_kind::ErrKind::Other
                    && e.detail.contains("card table")),
            "{:?}",
            db.error
        );
        let cached: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("cards-zhCN-v7.json")).expect("缓存"),
        )
        .expect("json");
        assert_eq!(cached.as_array().map(Vec::len), Some(20), "残缺卡表不落盘");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B4-12：缓存读失败（杀软 / 共享冲突）不是损坏，不得删文件。
    #[cfg(unix)]
    #[test]
    fn unreadable_cache_is_not_deleted() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp_dir("unreadable");
        let cache = dir.join("cards-zhCN-v7.json");
        std::fs::write(
            &cache,
            json!([{ "id": "A", "dbfId": 1, "name": "甲", "cost": 1 }]).to_string(),
        )
        .expect("写");
        std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o000)).expect("chmod");
        if std::fs::read(&cache).is_ok() {
            let _ = std::fs::remove_dir_all(&dir);
            return; // root
        }
        let mut db = db_in(&dir);
        assert!(!db.load_cache_only("zhCN"));
        std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        assert!(cache.exists(), "读失败不删缓存");
        assert!(db.load_cache_only("zhCN"), "恢复可读后照常用");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// IR2-H-10：缓存直接反序列化成类型化卡表（不再先建整棵 `Value` 树再二次反序列化）；
    /// 类型表达不了的几条（空数组、空 id / name、非正 dbfId）与字段类型不符照旧判坏、删除自愈。
    #[test]
    fn cache_reads_typed_in_one_pass_and_rejects_bad_rows() {
        let dir = tmp_dir("typed-cache");
        let path = dir.join("cards-zhCN-v7.json");
        std::fs::write(
            &path,
            r#"[{"id":"A","dbfId":1,"name":"甲","cost":1,"mechanics":["TAUNT"]}]"#,
        )
        .expect("write");
        let (cards, _) = read_cards_cache_body(&path, false).expect("合法缓存");
        assert_eq!(cards.len(), 1);
        assert_eq!(
            cards[0].mechanics.as_deref(),
            Some(&["TAUNT".to_string()][..])
        );
        for bad in [
            r#"[]"#,
            r#"[{"id":"A","dbfId":0,"name":"甲","cost":1}]"#,
            r#"[{"id":"","dbfId":1,"name":"甲","cost":1}]"#,
            r#"[{"id":"A","dbfId":1,"name":"","cost":1}]"#,
            r#"[{"id":"A","dbfId":1,"name":"甲","cost":"1"}]"#,
            r#"[{"id":"A","dbfId":1,"name":"甲","cost":1,"mechanics":"TAUNT"}]"#,
            r#"{"id":"A"}"#,
        ] {
            std::fs::write(&path, bad).expect("write");
            assert!(read_cards_cache_body(&path, false).is_none(), "{bad}");
            assert!(!path.exists(), "坏缓存删除自愈：{bad}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_cache_is_deleted_and_self_heals() {
        let dir = tmp_dir("corrupt");
        std::fs::write(dir.join("cards-zhCN-v7.json"), "{not json").expect("write");
        let stub = StubHttpClient::new();
        stub.route_json(
            snapshot::hsjson_cards_url("zhCN"),
            &json!([{ "id": "A", "dbfId": 1, "name": "甲", "cost": 1 }]),
        );
        let mut db = db_in(&dir);
        db.load(&stub, "zhCN", false);
        assert_eq!(db.status, CardsDbStatus::Ready);
        assert_eq!(db.count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn card_sets_cache_round_trips_and_derives_arena() {
        let dir = tmp_dir("sets");
        let mut db = db_in(&dir);
        let mut cards = Vec::new();
        for i in 0..ARENA_SETS_MIN_MATCHED {
            let mut c = card(&format!("A_{i}"), i as i64 + 1, 1.0);
            c.set = Some(ARENA_SETS_37_0[i % ARENA_SETS_37_0.len()].to_owned());
            cards.push(c);
        }
        db.load_from_array(cards);
        db.build = Some(777);
        let ids: Vec<String> = (0..ARENA_SETS_MIN_MATCHED)
            .map(|i| format!("A_{i}"))
            .collect();
        assert!(db.apply_arena_discover_pool(&ids));
        assert_eq!(db.arena_sets().len(), ARENA_SETS_37_0.len());
        assert!(db.derived_arena.is_some(), "派生结果生效");
        // 再来一次同样的池子：不算改变
        assert!(!db.apply_arena_discover_pool(&ids));
        // 新实例从缓存恢复
        let db2 = db_in(&dir);
        assert_eq!(db2.arena_sets().len(), ARENA_SETS_37_0.len());
        assert!(db2.derived_arena.is_some(), "读回缓存，不是内置名单");
        assert_eq!(db2.arena_sets_build, Some(777));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn arena_derivation_does_not_stamp_standard_build() {
        // CR-32：竞技场派生落盘时不能把标准系列的 build 盖章一起刷新
        let dir = tmp_dir("sets-stamp");
        std::fs::write(
            dir.join("card-sets-v1.json"),
            r#"{"v":1,"build":1,"standardBuild":1,"standard":["S_0","S_1","S_2"]}"#,
        )
        .expect("write");
        let mut db = db_in(&dir);
        let mut cards = Vec::new();
        for i in 0..ARENA_SETS_MIN_MATCHED {
            let mut c = card(&format!("A_{i}"), i as i64 + 1, 1.0);
            c.set = Some(ARENA_SETS_37_0[i % ARENA_SETS_37_0.len()].to_owned());
            cards.push(c);
        }
        db.load_from_array(cards);
        db.build = Some(2); // 跨补丁：标准系列按 build 1 派生，理应重拉
        let ids: Vec<String> = (0..ARENA_SETS_MIN_MATCHED)
            .map(|i| format!("A_{i}"))
            .collect();
        assert!(db.apply_arena_discover_pool(&ids));
        // 桩客户端没有路由官网 → 真去拉就会记一次失败
        let stub = StubHttpClient::new();
        db.sources.official_cards_api = "https://mirror.example/cards".to_owned();
        assert!(!db.refresh_standard_sets(&stub, false));
        assert!(stub
            .last_request(&sets::official_standard_page_url(
                &db.sources.official_cards_api,
                1
            ))
            .is_some());
        assert!(
            db.standard_sets_state.last_error.is_some(),
            "标准系列必须在新 build 下重新派生"
        );
        // 盘上：竞技场盖新 build，标准仍是旧 build
        let text = std::fs::read_to_string(dir.join("card-sets-v1.json")).expect("read");
        let cache = sets::decode_card_sets_cache(&text).expect("decode");
        assert_eq!(cache.standard_build, Some(1));
        assert_eq!(cache.arena_build, Some(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn arena_discover_pool_rejects_thin_sample() {
        let dir = tmp_dir("thin");
        let mut db = db_in(&dir);
        db.load_from_array(vec![card("A_0", 1, 1.0)]);
        assert!(!db.apply_arena_discover_pool(&["A_0".into()]));
        assert!(db.derived_arena.is_none(), "沿用内置赛季名单");
        assert_eq!(
            db.arena_sets_state.last_error,
            Some(format!("matched 1 < {ARENA_SETS_MIN_MATCHED}"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_arena_cache_and_discovery_pool_cannot_override_official_rotation() {
        let dir = tmp_dir("old-arena-season");
        let old_sets = [
            "BATTLE_OF_THE_BANDS",
            "CORE",
            "ESCAPEFROM_VIOLET_HOLD",
            "EVENT",
            "REVENDRETH",
            "TIME_TRAVEL",
            "WHIZBANGS_WORKSHOP",
        ];
        std::fs::write(
            dir.join("card-sets-v1.json"),
            json!({"v": 1, "standardBuild": 777, "standard": ["CORE", "BE", "EVENT"],
                "arenaBuild": 777, "arena": old_sets})
            .to_string(),
        )
        .expect("write old season");
        let mut db = db_in(&dir);
        let expected: IndexSet<String> = ARENA_SETS_37_0.iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(db.arena_sets(), expected, "旧缓存必须回落官方赛季名单");
        assert!(db.derived_arena.is_none());
        assert_eq!(db.standard_sets_build, Some(777), "保留标准卡池版本");
        let cards = (0..ARENA_SETS_MIN_MATCHED)
            .map(|i| {
                let mut c = card(&format!("OLD_{i}"), i as i64 + 1, 1.0);
                c.set = Some(old_sets[i % old_sets.len()].to_owned());
                c
            })
            .collect();
        db.load_from_array(cards);
        db.build = Some(777);
        let ids = (0..ARENA_SETS_MIN_MATCHED)
            .map(|i| format!("OLD_{i}"))
            .collect::<Vec<_>>();
        assert!(!db.apply_arena_discover_pool(&ids), "足量旧发现池仍须拒收");
        assert_eq!(db.arena_sets(), expected);
        assert!(db
            .arena_sets_state
            .last_error
            .as_deref()
            .is_some_and(|e| e.contains("official 37.0")));
        let text = std::fs::read_to_string(dir.join("card-sets-v1.json")).expect("read cache");
        let cache = sets::decode_card_sets_cache(&text).expect("standard retained");
        assert!(cache.arena.is_none(), "清除不可信竞技场缓存");
        assert_eq!(cache.arena_build, None);
        assert_eq!(cache.standard_build, Some(777));
        assert_eq!(db_in(&dir).arena_sets(), expected, "重开也不恢复旧赛季");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn arena_season_requires_all_and_only_official_sets() {
        let mut sets: Vec<String> = ARENA_SETS_37_0.iter().map(|s| (*s).to_owned()).collect();
        sets.reverse();
        assert!(arena_season_mismatch(&sets).is_none(), "顺序无关");
        sets.retain(|s| s != "BE");
        assert!(arena_season_mismatch(&sets)
            .expect("missing expansion")
            .contains("missing [BE]"));
        sets.push("BE".into());
        sets.push("WHIZBANGS_WORKSHOP".into());
        assert!(arena_season_mismatch(&sets)
            .expect("extra old set")
            .contains("unexpected [WHIZBANGS_WORKSHOP]"));
    }

    #[test]
    fn refresh_related_blocks_regression() {
        let dir = tmp_dir("refresh-rel");
        let stub = StubHttpClient::new();
        // 只有一条，远低于现有 10 条的 60%
        stub.route_json(
            related::related_page_url(crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE, 1),
            &json!({ "pageCount": 1, "cards": [{ "id": 1, "childIds": [2] }] }),
        );
        let mut db = db_in(&dir);
        let mut children = IndexMap::new();
        for i in 1..=10i64 {
            children.insert(i.to_string(), vec![i + 100]);
        }
        db.set_related(RelatedData {
            construction: None,
            children,
            parents: IndexMap::new(),
        });
        let save_to = dir.join("related-cards.json");
        assert!(!db.refresh_related(&stub, &save_to), "劣化必须拒绝");
        assert_eq!(db.related_entry_count(), 10, "旧数据保留");
        assert!(!save_to.exists(), "不得写盘");
        let msg = db
            .last_related_error
            .as_ref()
            .expect("error")
            .message
            .clone();
        assert!(msg.contains("api pageCount=1"), "{msg}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_related_success_writes_and_clears_error() {
        let dir = tmp_dir("refresh-ok");
        let stub = StubHttpClient::new();
        let api = "https://mirror.example/cards";
        stub.route_json(
            related::related_page_url(api, 1),
            &json!({ "pageCount": 1, "cards": [
                { "id": 1, "childIds": [2, 3] },
                { "id": 2, "parentId": 1 }
            ] }),
        );
        let mut db = db_in(&dir);
        db.sources.official_cards_api = api.to_owned();
        let save_to = dir.join("related-cards.json");
        assert!(db.refresh_related(&stub, &save_to));
        assert!(save_to.exists());
        assert!(db.last_related_error.is_none());
        assert!(db.related_persist_error.is_none());
        let installed = db.related.clone();
        assert!(!db.refresh_related(&stub, &save_to), "相同内容不发布新快照");

        // 内容相同仍更新错误状态，并重试落盘；返回值只反映内容变动。
        db.last_related_error = Some(RelatedErrorInfo {
            message: "previous fetch failed".into(),
            page: Some(1),
            attempts: Some(3),
        });
        assert!(!db.refresh_related(&stub, &dir), "目录不能用作缓存文件");
        assert!(db.last_related_error.is_none());
        assert!(db.related_persist_error.is_some());
        assert_eq!(db.related, installed);
        assert!(!db.refresh_related(&stub, &save_to), "重试写盘也不抬修订");
        assert!(db.related_persist_error.is_none());
        assert_eq!(
            serde_json::from_slice::<RelatedData>(&std::fs::read(&save_to).expect("read cache"))
                .expect("decode cache"),
            installed,
            "恢复后缓存完整保存"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn card_lite_skips_absent_fields() {
        let mut c = card("X", 1, 3.0).to_core();
        c.mechanics = Some(Vec::new());
        let lite = c.to_lite();
        assert_eq!(lite.cost, 3);
        assert!(lite.mechanics.is_none(), "空 mechanics 不占位");
        assert!(lite.attack.is_none());
        let value = serde_json::to_value(&lite).expect("serialize");
        assert!(value.get("attack").is_none());
        assert!(value.get("mechanics").is_none());
    }
}
