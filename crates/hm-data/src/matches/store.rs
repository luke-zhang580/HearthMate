//! 战绩存储。
//!
//! # 磁盘布局与字节级格式
//!
//! ```text
//! matches.json          活动集快照。JSON 数组，JSON.stringify(records, null, 1)。
//!                       上限 MATCH_ACTIVE_RECORDS_MAX = 2000 条，超出滚动归档。
//!
//! matches.json.wal      预写日志。每一帧写成 "\n" + <紧凑 JSON> + "\n"：
//!                       **前置换行**让上次崩溃留下的半行成为独立坏行，
//!                       本帧仍是可恢复的完整 JSON 行。每帧写完即 fsync。
//!
//! matches.archive.jsonl 只追加的归档（见 super::archive）。
//! ```
//!
//! ## WAL 行的五种 op
//!
//! | 行 | 语义 |
//! | --- | --- |
//! | `{"op":"append","rec":{…}}` | 新增 / 整条覆盖 |
//! | `{"op":"note","key":"source:…","note":"…"}` | 改笔记 |
//! | `{"op":"sidecar","key":"…","bgRating":7200,"rank":{…}}` | 只补写缺失的侧车分数 |
//! | `{"op":"trim","keys":["source:…"]}` | 这些记录已进归档并移出活动集 |
//! | `{"op":"checkpoint","snapshotHash":"<64 位十六进制>"}` | 内容摘要检查点 |
//!
//! 其余形状都是坏行：重放时丢弃；原 WAL 先复制留底为 `.corrupt-<ts>`（同快照元素级损坏），再按合法行重写，
//! 留底失败就不重写（下次启动再试）。
//!
//! ## 检查点的内容身份
//!
//! `compact()` 从同一份记录生成正文与 `records_snapshot_hash` 规范化摘要，
//! 先同步检查点，再原子替换快照，最后清空 WAL。读写摘要算法相同。
//! 重放从最后一个与快照摘要相同的检查点之后开始。
//!
//! `checkpoint` 行带不出合法的 `snapshotHash`，提交边界就无从判断：不能假定 append / note / trim
//! 混合日志从头重放无害，也不能把它当坏行丢掉再重写（会回滚已提交的笔记、抹掉证据）。
//! 此时整份 WAL 不重放、不重写，快照只读不改，只展示已知快照并拒写（[`MatchStoreError::AmbiguousWal`]），
//! 交由既有备份 / 恢复流程处理。
//!
//! ## 拒写闸门
//!
//! - `snapshot_load_failed`：本次启动没能得到「磁盘上已被安全保留」的完整活动集（含 WAL 坏行没能留底）
//!   → `compact()` 直接返回（只追加 WAL），绝不用不完整内存覆盖磁盘历史、
//!   也不清空尚未重放的 WAL。
//! - `snapshot_unprotected`：磁盘可能还有内存里没有、**也没有备份**的历史
//!   → `clear_all_with()` 直接拒绝执行。

use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hm_contract::ipc::MATCH_PAGE_MAX_LIMIT;
use hm_contract::types::{
    HostErrorVM, MatchOppArchetype, MatchRecord, MatchSummary, MatchSummaryBg, MatchSummaryBgHero,
    MatchSummaryBucket, MatchSummaryFacets, MatchSummaryScope, RankMedal, StoreIssue,
    StoreIssueKind, StoreKind,
};
use hm_core::match_stats::add_summary_result;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::archive::{
    append_match_archive, archive_index_from_iter, archive_size, match_archive_index_path,
    match_archive_path, parse_match_archive_line, read_match_archive_line_at,
    read_match_archive_lines_map, read_match_archive_lines_upto, ArchiveAppend, ArchiveLine,
    MatchArchiveIndex,
};
use super::filter::{matches_filter, MatchFilter};
use super::record::{
    collision_family_prefix, collision_source_key, is_battlegrounds_type, match_duration_bucket,
    match_month_key, match_rate_from_wl, match_record_key, record_matches_key,
    records_snapshot_hash, same_match_fingerprint, same_stable_source_match, sanitize_match_rank,
    sanitize_match_record, streak_of_newest_first, MATCH_ACTIVE_RECORDS_MAX,
};
use super::{DeckFingerprint, NoDeckFingerprint};
use crate::clock::{Clock, LocalTz};
use crate::fs::atomic::{parent_dir, StaleTempOptions};
use crate::fs::backup_verify::WalLineClass;
use crate::fs::{
    cleanup_stale_temp_files, copy_exclusive, is_not_found_error, read_json_array_safe,
    removal_logged, remove_file_logged, remove_file_with_retry, split_jsonl_lines, to_json_bytes,
    write_file_atomic, write_json_atomic, ArrayReadOptions, AtomicWriteOptions, FsError,
    JsonCorruptKind,
};

mod wal;
pub(crate) use wal::classify_wal_line;
use wal::{WalOp, MAX_WAL_OPS};

mod archive_cache;
use archive_cache::merge_archive_before_active;

mod active_keys;
use active_keys::{known_key_hits, KeyEdit};

mod query;
use query::{lite_record, Slot};

mod summary;

mod deck_stats;

mod write;
#[cfg(test)]
use write::{identity_diff_fields, same_record_ignoring_card_names};
use write::{insert_by_ts, replace_keeping_ts_order};

mod clear_txn;
use clear_txn::append_suffix;
#[cfg(test)]
use clear_txn::{match_clear_journal_path, merge_pending_from_backup, CLEAR_PHASE_MUTATING};

/// `summary()` 记忆化缓存条数上限。
const SUMMARY_CACHE_MAX: usize = 16;
/// `summary_reply()` 回包缓存条数上限：回包带逐局序列（段位折线 / MMR 曲线各 ≤2000 点），一份最多
/// 约 200 KB，所以比摘要本体的 [`SUMMARY_CACHE_MAX`] 少；常见用法是战绩页在几组筛选之间来回切。
const SUMMARY_REPLY_CACHE_MAX: usize = 8;
/// 容纳卡组库 200 套的整批统计，避免一次查询立即淘汰同批结果。
const DECK_STATS_CACHE_MAX: usize = 256;
/// 卡组码指纹记忆化上限。
const FINGERPRINT_CACHE_MAX: usize = 4096;
/// 仅存稳定键，不保留重型记录。断档或批量改写在同次查询中退回首页快照。
const MATCH_CHANGES_MAX: usize = 256;
const MATCH_CHANGE_KEYS_MAX: usize = 512;
const MATCH_DELTA_KEYS_MAX: usize = 64;

#[derive(Debug)]
struct MatchChange {
    revision: u64,
    keys: Vec<String>,
}

/// 列表查询：首页、向前翻页和已加载窗口的版本增量共用筛选与投影。
#[derive(Debug, Default)]
pub struct MatchListQuery<'a> {
    pub sort: hm_contract::match_sort::MatchSort,
    pub offset: i64,
    pub limit: i64,
    pub filter: Option<&'a MatchFilter>,
    pub include_archived: bool,
    pub before: Option<&'a str>,
    pub base_revision: Option<u64>,
    pub since_revision: Option<u64>,
    pub oldest_key: Option<&'a str>,
}

/// 战绩存储的错误。
#[derive(Debug, thiserror::Error)]
pub enum MatchStoreError {
    /// 记录本身非法。
    ///
    /// 这是**永久失败**：重试无意义，见 `super::pending::is_permanent_match_write_error`。
    #[error("invalid match record")]
    InvalidRecord,
    /// 磁盘可能还有内存里没有、也没有备份的历史，`clear_all` 拒绝执行。
    #[error("match-store-unprotected: snapshot could not be read or backed up")]
    Unprotected,
    /// 底层文件操作失败（磁盘满 / 权限 / WAL 写失败）：**可重试**。
    #[error(transparent)]
    Fs(#[from] FsError),
    /// 上次「清除战绩」中断后的还原还没做完：待还原的文件下次重试会被副本覆盖，
    /// 本会话往里写的东西会丢，所以拒写——**可重试**（每次写入先重试还原，成功即放行）。
    #[error("clear-recovery pending: {0}")]
    RecoveryPending(String),
    /// WAL 里有认不出的检查点行，提交边界无从判断；须从核验后的备份恢复。可重试，后续对局进入待写队列。
    #[error("wal-recovery required: unrecognized checkpoint cannot prove snapshot identity")]
    AmbiguousWal,
    /// 本次启动没能完整读入活动集：整份改写会用残缺内存覆盖磁盘历史，下次启动读全了再做。
    #[error("snapshot-incomplete: active set was not fully loaded this session")]
    SnapshotIncomplete,
}

impl MatchStoreError {
    /// 存档问题那一份：文件操作失败带 io 类别，其余是 `other`。
    fn host_error(&self) -> HostErrorVM {
        match self {
            Self::Fs(e) => e.host_error(),
            other => hm_core::err_kind::other(other.to_string()),
        }
    }
}

/// 导出用的活动集快照 + 归档读取范围（[`MatchStore::export_snapshot`]）。
///
/// 不借用存储：调用方在 matches 锁内取到它就放锁，[`Self::into_csv_records`] 在锁外读归档、
/// 反序列化、去重。
#[derive(Debug)]
pub struct MatchExportSnapshot {
    /// 取快照时的活动集（时间升序）。
    active: Vec<MatchRecord>,
    /// 句柄绑定取快照时的文件；清除原子换档后仍可读取原前缀。
    archive: Option<Result<(fs::File, u64), std::io::Error>>,
}

impl MatchExportSnapshot {
    /// 锁外拼出全量记录（去重口径同 [`MatchStore::page_view`]：归档同键留最后一条、活动集里有的以
    /// 活动集为准；合并后按时刻与原始身份键稳定排序）。归档读失败时只给活动集，并把错误交回调用方
    /// （回到锁内经 [`MatchStore::note_export_archive_read`] 记 issue）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn into_records(self) -> (Vec<MatchRecord>, Option<std::io::Error>) {
        self.into_projected_records(std::convert::identity)
    }

    /// CSV 专用：只保留列、筛选与对手名脱敏需要的字段；仍按完整记录的身份去重 / 排序。
    /// 明细仅从此次导出的中间值移除，不改写磁盘；调用方不得将结果当完整记录使用。
    #[must_use]
    pub fn into_csv_records(self) -> (Vec<MatchRecord>, Option<std::io::Error>) {
        self.into_projected_records(super::csv::project_csv_record)
    }

    fn into_projected_records(
        self,
        project: fn(MatchRecord) -> MatchRecord,
    ) -> (Vec<MatchRecord>, Option<std::io::Error>) {
        let Some(archive) = self.archive else {
            return (self.active.into_iter().map(project).collect(), None);
        };
        match archive.and_then(|(file, limit)| {
            read_match_archive_lines_upto(file, limit, |line| {
                (match_record_key(&line.record), project(line.record))
            })
        }) {
            Ok(lines) => (
                merge_archive_before_active(lines, self.active, project),
                None,
            ),
            Err(error) => (self.active.into_iter().map(project).collect(), Some(error)),
        }
    }
}

/// 一套卡组的战绩（`get-deck-stats` IPC）：契约类型，定义在 `hm_contract::ipc`，这里保留旧路径。
pub use hm_contract::ipc::DeckStats;

/// [`MatchStore::open`] 的可选参数，含金标注入点。
#[derive(Debug, Clone, Default)]
pub struct MatchStoreOptions {
    /// `pending-matches.json` 路径；`clear_all` 会一并备份并清空它。
    pub pending_file: Option<PathBuf>,
    /// 墙钟（issue 的 ts、`.clear-restore-<ts>` / `.corrupt-<ts>` 文件名）。
    pub clock: Clock,
    /// 本地时区（月份键、CSV、今日战绩）。
    pub tz: LocalTz,
    /// 卡组码 → 牌表指纹。缺省 [`NoDeckFingerprint`]（按码原文聚合）；生产注入
    /// [`super::CoreDeckFingerprint`]（`hm-app` 的 `Stores::open`）。
    pub fingerprint: Option<Arc<dyn DeckFingerprint>>,
}

/// [`MatchStore::rejudge_opp_archetypes`] 的计数（活动集 + 归档）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArchetypeRejudge {
    /// 进了判定的局数（天梯 / 休闲 / 好友）。
    pub judged: usize,
    /// 对手原型字段有变化的局数。
    pub changed: usize,
    /// 原来有原型、重判后改为未识别的局数。
    pub unidentified: usize,
}

/// [`MatchStore::clear_all_with`] 的选项：与清除同事务写进待重投队列的清除边界。
#[derive(Debug, Clone, Copy, Default)]
pub struct ClearOptions<'a> {
    /// 已删除对局的身份。
    pub catchup_cleared_matches: Option<&'a super::CatchupClearBoundary>,
}

/// 开档读到的 WAL：合法行（原文 + 解析结果）与有没有坏行。
struct WalLoad {
    lines: Vec<(String, WalOp)>,
    invalid_tail: bool,
}

/// 归档缓存里的一条：**轻量投影** + 稳定键 + 文件位置。
///
/// 旧缓存常驻整条记录（出牌 / 时间轴，1 万条约 300 MB）；这里只留筛选 / 汇总要用的列，
/// 分页结果页的整条记录按 `offset` / `len` 从文件回读。
#[derive(Debug)]
struct ArchiveEntry {
    /// 去掉 `myPlayed` / `oppPlayed` / `timeline` / `bgLastCombat` 的记录。
    lite: MatchRecord,
    /// [`match_record_key`]（旧记录的键要哈希出牌，投影之后算不出来，所以先存）。
    key: String,
    offset: u64,
    len: u32,
}

#[derive(Debug)]
struct ArchiveCache {
    /// 建缓存时归档的字节数（指纹）。
    size: u64,
    /// 按 ts 升序（稳定排序：同 ts 保持文件顺序）。
    entries: Vec<ArchiveEntry>,
    /// 键 → 保留的那一条的下标（归档内同键多次时留最后一条）。
    kept: std::collections::HashMap<String, usize>,
}

/// 主聚合只计归档；附带的小查询缓存只对同一活动键集合、时区和归档大小有效。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CachedArchiveIndex {
    #[serde(flatten)]
    index: MatchArchiveIndex,
    #[serde(skip_serializing_if = "Option::is_none")]
    calendar: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    active_query: Option<ArchiveQuery>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ArchiveQuery {
    active_hash: String,
    index: MatchArchiveIndex,
}

/// 卡组战绩的整数化投影：按修订号建一次（O(活动集)，每个卡组码只解一次指纹），
/// 之后每套卡组的统计只剩整数比较。
///
/// 卡组库 200 套 × 活动集 2000 条：旧实现每套卡组一次 IPC、每次都在 matches 锁内全扫活动集，
/// 逐行克隆卡组码与指纹串（O(D×M) 次小字符串分配），而一局落库就把 64 条的结果缓存整份清空。
#[derive(Debug, Default)]
struct DeckStatsIndex {
    /// 牌表键（指纹，解不出时是卡组码原文）→ 编号（从 1 起；0 = 该局没有卡组码）
    list_ids: std::collections::HashMap<String, u32>,
    /// 卡组名（去首尾空白）→ 编号（从 1 起；0 = 没有名字）
    name_ids: std::collections::HashMap<String, u32>,
    /// 对手职业（缺省记 `_`）→ 编号；编号即 `opps` 的下标
    opp_ids: std::collections::HashMap<String, u32>,
    opps: Vec<String>,
    /// 活动集里每条非战棋 / 佣兵记录，保持原顺序（`by_opp` 的插入序与逐行扫描一致）
    rows: Vec<DeckStatsRow>,
}

/// [`DeckStatsIndex`] 的一行。
#[derive(Debug, Clone, Copy)]
struct DeckStatsRow {
    list: u32,
    name: u32,
    opp: u32,
    /// `WON` / `LOST` / `TIED` / 其它（只计总场次）
    result: &'static str,
}

/// 一次「同名 ∪ 同牌表」聚合的结果。
#[derive(Debug, Default)]
struct DeckStatsAgg {
    bucket: MatchSummaryBucket,
    by_opp: IndexMap<String, MatchSummaryBucket>,
    by_name_count: i64,
}

/// 活动集去重键的内存记忆：与 [`MatchStore::records`] 逐下标对齐的
/// [`match_record_key`]。
///
/// 旧实现每次「含归档」的范围（摘要 / 回包 / 分页 / 对阵矩阵 / 归档行查找）都为活动集逐条现算键：无
/// `sourceKey` 的旧记录每条一次 JSON + SHA-256（约 120 µs，2000 条约 245 ms，持 matches 锁）。现在
/// 第一次用到时建一次，之后由写入点增量维护（[`MatchStore::sync_active_keys`]）。
///
/// **只是内存派生物**：不改写 `sourceKey`、不落盘（`legacy:` 键已写进现有 WAL 的 note / sidecar / trim 行与
/// 清除身份，口径一变就对不上，见 `record.rs` 模块头），键的口径仍是 [`match_record_key`] 本身。
///
/// 失效（宁慢不错）：
/// - `rev` 是记忆对齐到的数据代次。写入点同步后置 `synced`，[`MatchStore::bump_revision`] 见到 `synced`
///   才把 `rev` 跟到新代次，否则整份作废——漏了同步的写入点只会让下一次现建，不会用到旧键；
/// - 用之前再核一次代次与条数（[`MatchStore::live_active_keys`]），对不上就现建；
/// - 开档（快照 / WAL 重放 / 排序 / 开档裁剪都不维护）、清除成功、清除中断还原后的重开都从「没有记忆」起。
#[derive(Debug)]
struct ActiveKeys {
    keys: Vec<String>,
    /// 按集合排序去重的归档查询签名；仅键编辑失效，分页 / 笔记 / 侧车更新可复用。
    archive_hash: Option<String>,
    /// 对齐到的数据代次（[`MatchStore::revision`]）。
    rev: u64,
    /// 本代次内的写入已同步进 `keys`（写入点置位、`bump_revision` 消费）。
    synced: bool,
}

/// 战绩存储。
#[derive(Debug)]
pub struct MatchStore {
    file: PathBuf,
    wal_file: PathBuf,
    archive_file: PathBuf,
    pending_file: Option<PathBuf>,
    records: Vec<MatchRecord>,
    wal_ops: usize,
    snapshot_load_failed: bool,
    snapshot_unprotected: bool,
    ambiguous_wal: bool,
    issue_list: Vec<StoreIssue>,
    /// issues 每变一次 +1（hm-app 据此发布快照）。
    issue_rev: u64,
    revision: u64,
    changes: VecDeque<MatchChange>,
    change_floor: u64,
    summary_cache: IndexMap<String, MatchSummary>,
    /// `summary_reply()` 的回包缓存：键 = 数据代次 + 范围 + 筛选（范围 / 筛选
    /// 与 `summary_cache` 同一个键，[`summary_cache_key`]），与摘要本体缓存一起在 [`MatchStore::bump_revision`]
    /// 作废。旧实现每次取都对全范围现算逐局序列，且整段在 matches 锁内。
    summary_reply_cache: IndexMap<String, MatchSummary>,
    /// 回包真正派生过几次（回归测试：同一修订内同一范围 / 筛选只派生一次）
    summary_reply_builds: u64,
    deck_stats_cache: IndexMap<String, DeckStats>,
    /// 卡组战绩的整数化投影：按修订号建一次，[`MatchStore::bump_revision`] 作废
    deck_stats_index: Option<DeckStatsIndex>,
    /// 投影真正建过几次（回归测试：一次修订内 200 套卡组只建一次）
    deck_stats_index_builds: u64,
    /// 活动集去重键的内存记忆（[`ActiveKeys`]）：`None` = 还没建或已作废，用到时现建。
    active_keys: Option<ActiveKeys>,
    /// 记忆真正现建过几次（回归测试：落库 / 滚动 / 改笔记之后不重建）
    active_keys_builds: u64,
    archive_cache: Option<ArchiveCache>,
    /// 仅聚合归档的最后同键版本；不包含会随活动集变化的查询扣除。
    archive_index_cache: Option<CachedArchiveIndex>,
    fingerprint_cache: IndexMap<String, Option<String>>,
    fingerprint: Arc<dyn DeckFingerprint>,
    clock: Clock,
    tz: LocalTz,
    /// 最近一次 `clear_all` 走到的事务步骤，供 UI 展示。
    pub last_clear_steps: Vec<String>,
    /// 最近一次 `clear_all` 的失败原因。
    pub last_clear_error: Option<String>,
    /// 清空中断后的还原未完成：`Some(原因)` 时拒写，每次写入先重试还原。
    recovery_blocked: Option<String>,
    /// 上一次重试还原的时刻（节流，免得每个内存帧的补录都去读一遍副本；单调时钟）。
    recovery_retry_at: Option<std::time::Instant>,
    /// WAL 累计到这么多条才压缩（压缩失败后退避 [`MAX_WAL_OPS`] 次写操作再试，
    /// 不再每一局都整份序列化 + 失败写一遍）。成功即回到 [`MAX_WAL_OPS`]。
    next_compact_at: usize,
    /// 测试用：`clear_all` 成功后跳过全部清理（模拟删 journal / 删副本失败）。
    #[cfg(test)]
    skip_clear_cleanup_for_test: bool,
    #[cfg(test)]
    fail_clear_commit_for_test: bool,
    #[cfg(test)]
    compact_stop_after: Option<&'static str>,
}

/// 写入时重试还原的最短间隔。
const RECOVERY_RETRY_MIN: std::time::Duration = std::time::Duration::from_secs(1);

/// 磁盘归档索引的口径标记：索引只计归档（同键留最后一版、`months` 不含战棋），活动集的重叠留到查询时扣。
/// 没有它的索引按缺失处理、从归档重建一次。不进 [`MatchArchiveIndex`]（金标与 IPC 的形状不变）。
const ARCHIVE_INDEX_ONLY_FLAG: &str = "archiveOnly";

/// `clearAll` 的事务日志。
///
/// 多出的键一律不认：四个副本路径都是可选的，宽松解析会把别的写法读成「没有副本」，
/// 回滚什么都不还原却报成功，所以认不出就走损坏分支（[`MatchStore::recover_interrupted_clear`]）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ClearJournal {
    v: i64,
    phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    snapshot_backup: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    wal_backup: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    archive_backup: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pending_backup: Option<PathBuf>,
}

/// 清空回滚时某个文件没还原成（[`rollback_clear`]）：`file` 是目标文件名，文字进 `clear-recovery` 存档问题的 `detail`。
#[derive(Debug, thiserror::Error)]
enum ClearRestoreError {
    #[error("{file}: read backup: {source}")]
    ReadBackup {
        file: String,
        source: std::io::Error,
    },
    #[error("{file}: read current: {source}")]
    ReadCurrent {
        file: String,
        source: std::io::Error,
    },
    #[error("{file}: write: {source}")]
    Write {
        file: String,
        source: std::io::Error,
    },
    #[error("{file}: write: {source}")]
    WriteQueue { file: String, source: FsError },
    #[error("{file}: parse {which}: {source}")]
    Parse {
        file: String,
        which: &'static str,
        source: serde_json::Error,
    },
    /// 队列形状认不出（不是对象 / 队列不是数组 / 两个队列都没有）：不覆盖尚未确认的待重投记录
    #[error("{file}: {which}{shape}")]
    Shape {
        file: String,
        which: &'static str,
        shape: &'static str,
    },
}

/// `detail` 是否是归档读失败（[`MatchStore::note_archive_read_issue`] 写的前缀）。
/// 归档读失败那条 issue 的 `detail`（状态页据此换「归档读取失败」的句式）。
const ARCHIVE_READ_DETAIL: &str = "archive";
/// 写后压缩失败那条 issue 的 `detail`（压缩成功时按它摘掉）。
const COMPACT_DETAIL: &str = "compact";

fn base_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

impl MatchStore {
    /// 打开（或首次创建）战绩存储。
    ///
    /// 构造过程永不失败：读盘问题一律记进 [`MatchStore::issues`] 并按拒写闸门降级。
    #[must_use]
    pub fn open(file: &Path, opts: MatchStoreOptions) -> Self {
        let mut wal_name = file.as_os_str().to_os_string();
        wal_name.push(super::clear::MATCHES_WAL_SUFFIX);
        let mut store = Self {
            file: file.to_path_buf(),
            wal_file: PathBuf::from(wal_name),
            archive_file: match_archive_path(file),
            pending_file: opts.pending_file,
            records: Vec::new(),
            wal_ops: 0,
            snapshot_load_failed: false,
            snapshot_unprotected: false,
            ambiguous_wal: false,
            issue_list: Vec::new(),
            issue_rev: 0,
            revision: 0,
            changes: VecDeque::new(),
            change_floor: 0,
            summary_cache: IndexMap::new(),
            summary_reply_cache: IndexMap::new(),
            summary_reply_builds: 0,
            deck_stats_cache: IndexMap::new(),
            deck_stats_index: None,
            deck_stats_index_builds: 0,
            active_keys: None,
            active_keys_builds: 0,
            archive_cache: None,
            archive_index_cache: None,
            fingerprint_cache: IndexMap::new(),
            fingerprint: opts
                .fingerprint
                .unwrap_or_else(|| Arc::new(NoDeckFingerprint)),
            clock: opts.clock,
            tz: opts.tz,
            last_clear_steps: Vec::new(),
            last_clear_error: None,
            recovery_blocked: None,
            recovery_retry_at: None,
            next_compact_at: MAX_WAL_OPS,
            #[cfg(test)]
            skip_clear_cleanup_for_test: false,
            #[cfg(test)]
            fail_clear_commit_for_test: false,
            #[cfg(test)]
            compact_stop_after: None,
        };
        store.recover_interrupted_clear();
        // WAL 只读这一遍，而且要在快照清洗之前：认不出的检查点让整份日志不可用，快照与 WAL 原件都是恢复证据。
        let wal = store.load_wal();
        // 清理上次崩溃遗留的原子写临时文件（只清本文件、非本进程、超龄的）
        let dir = parent_dir(file);
        let base = base_name(file);
        let _ = cleanup_stale_temp_files(
            &dir,
            &StaleTempOptions {
                base_name: Some(&base),
                ..StaleTempOptions::default()
            },
        );
        // 根不是数组（{} / null / 半截 JSON）时回退空数组并备份坏文件；
        // 元素级损坏先复制备份、再用清洗结果重写原文件，并向状态页透出。
        let read = read_json_array_safe(
            file,
            &ArrayReadOptions {
                rewrite: !store.ambiguous_wal,
                indent: Some(1),
                clock: store.clock,
            },
            sanitize_match_record,
        );
        store.records = read.value;
        if let Some(error) = read.read_error {
            store.snapshot_load_failed = true;
            store.snapshot_unprotected = true;
            store.note_issue(
                StoreIssueKind::ReadError,
                None,
                None,
                None,
                None,
                Some(hm_core::err_kind::io_error(&error)),
            );
        }
        if let Some(info) = read.corrupt {
            match info.kind {
                JsonCorruptKind::Elements => {
                    // 备份 + 重写都成功：磁盘已是清洗后的合法快照，可正常运行；
                    // 否则本次启动只追加 WAL。
                    if info.backup.is_none() || !info.rewritten {
                        store.snapshot_load_failed = true;
                    }
                }
                JsonCorruptKind::Encoding => {
                    // 非法 UTF-8 已有损读入、原始字节已复制留底 → 正常运行；
                    // 留底失败时本次启动只追加 WAL（下面同时置 unprotected）。
                    if info.backup.is_none() {
                        store.snapshot_load_failed = true;
                    }
                }
                JsonCorruptKind::Parse | JsonCorruptKind::Shape => {
                    // 根级损坏：原文件已改名让位。本次启动禁止 compact，
                    // 用户可把 .corrupt 改回原名后重启，WAL 会在其上重放本次新增对局。
                    store.snapshot_load_failed = true;
                }
            }
            if info.backup.is_none() {
                store.snapshot_unprotected = true;
            }
            store.note_issue(
                StoreIssueKind::Corrupt,
                info.backup.as_deref().map(base_name),
                info.dropped.map(|n| n as i64),
                info.total.map(|n| n as i64),
                (info.kind == JsonCorruptKind::Encoding)
                    .then(|| crate::fs::INVALID_UTF8_DETAIL.to_string()),
                None,
            );
        }
        if let Some(wal) = wal {
            store.replay_wal(wal);
        }
        // 活动集按对局时刻升序（分页从尾部倒取、滚动归档从头部淘汰）；快照不是这个顺序（手改过）
        // 就在这里稳定排序一次（同刻保持原相对顺序；已有序时不动），下一次压缩落盘。
        if !store.records.is_sorted_by_key(|r| r.ts) {
            store.records.sort_by_key(|r| r.ts);
        }
        // 快照读入 / WAL 重放 / 排序都不维护活动集键记忆（也不经 bump_revision），开档裁剪之前统一
        // 从「没有记忆」起（裁剪按需现算被裁那几条的键），第一次用到时再建
        store.active_keys = None;
        // 超出上限（上次归档失败 / 手改的快照）：读入后先归档、再压缩快照，
        // 让磁盘立刻反映裁剪结果，避免下次启动重复归档同一批。
        // 还原未完成时归档 / 快照可能下次被副本覆盖，先不动；WAL 认不出时原件一律不动
        if store.recovery_blocked.is_none()
            && !store.ambiguous_wal
            && store.trim_to_cap(true)
            && !store.snapshot_load_failed
        {
            if let Err(error) = store.compact() {
                store.note_issue(
                    StoreIssueKind::PersistFailed,
                    None,
                    None,
                    None,
                    None,
                    Some(error.host_error()),
                );
            }
        }
        store
    }

    fn note_issue(
        &mut self,
        kind: StoreIssueKind,
        backup: Option<String>,
        dropped: Option<i64>,
        total: Option<i64>,
        detail: Option<String>,
        error: Option<HostErrorVM>,
    ) {
        self.issue_list.retain(|item| item.kind != kind);
        self.issue_rev += 1;
        self.issue_list.push(StoreIssue {
            store: StoreKind::Matches,
            kind,
            ts: self.clock.now_ms(),
            backup,
            dropped,
            total,
            detail,
            error,
        });
    }

    fn clear_issue(&mut self, kind: StoreIssueKind) {
        let before = self.issue_list.len();
        self.issue_list.retain(|item| item.kind != kind);
        if self.issue_list.len() != before {
            self.issue_rev += 1;
        }
    }

    /// 内容修订号：任何一次写入（追加 / 合并 / 补录 / 笔记 / 回填 / 清空 / 归档滚动）都 +1。
    /// hm-app 的派生视图（对阵矩阵）据此记忆化。
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// issues 的变更计数：没变就不必再克隆（hm-app 的存档问题快照据此发布）。
    #[must_use]
    pub fn issues_revision(&self) -> u64 {
        self.issue_rev
    }

    /// 本次启动以来的存档问题：损坏已备份 / 读失败 / 归档失败 / 落盘失败。
    #[must_use]
    pub fn issues(&self) -> Vec<StoreIssue> {
        self.issue_list.clone()
    }

    fn bump_revision(&mut self, keys: Option<Vec<String>>) {
        self.revision += 1;
        if let Some(keys) = keys.filter(|keys| keys.len() <= MATCH_DELTA_KEYS_MAX) {
            self.changes.push_back(MatchChange {
                revision: self.revision,
                keys,
            });
            while self.changes.len() > MATCH_CHANGES_MAX
                || self.changes.iter().map(|c| c.keys.len()).sum::<usize>() > MATCH_CHANGE_KEYS_MAX
            {
                if let Some(old) = self.changes.pop_front() {
                    self.change_floor = old.revision;
                }
            }
        } else {
            self.changes.clear();
            self.change_floor = self.revision;
        }
        self.summary_cache.clear();
        self.summary_reply_cache.clear();
        self.deck_stats_cache.clear();
        self.deck_stats_index = None;
        // 活动集键记忆——本次写入已在写入点同步（sync_active_keys）的跟到新代次，没同步的整份作废
        // （下次用到时现建：漏了同步的写入点只会慢一次，不会拿旧键去重）
        let rev = self.revision;
        self.active_keys = self
            .active_keys
            .take()
            .filter(|memo| memo.synced && memo.rev + 1 == rev)
            .map(|memo| ActiveKeys {
                rev,
                synced: false,
                ..memo
            });
        // 归档缓存按文件字节数自失效，这里不必清；清空战绩走 clear_all 显式重置
    }

    /* ─────────────────────────── 归档可查 ─────────────────────────── */

    /* ─────────────────────────── 读：分页 / 汇总 ─────────────────────────── */

    /* ─────────────────────────── 写 ─────────────────────────── */

    /* ─────────────────────────── WAL 重放 ─────────────────────────── */

    /* ─────────────────────────── 清空 ─────────────────────────── */
}

#[cfg(test)]
impl MatchStore {
    /// 列表 IPC 的首页（默认排序）。
    fn view_page(
        &mut self,
        limit: i64,
        filter: Option<&MatchFilter>,
        include_archived: bool,
    ) -> hm_contract::ipc::MatchPageReply {
        self.page_view(MatchListQuery {
            limit,
            filter,
            include_archived,
            ..MatchListQuery::default()
        })
    }

    /// 列表 IPC 的「加载更早」：游标只在客户端持有的修订号仍是当前修订时生效。
    fn view_page_before(
        &mut self,
        limit: i64,
        before: &str,
        include_archived: bool,
    ) -> hm_contract::ipc::MatchPageReply {
        let base_revision = Some(self.revision);
        self.page_view(MatchListQuery {
            limit,
            include_archived,
            before: Some(before),
            base_revision,
            ..MatchListQuery::default()
        })
    }

    /// 分页行 → 整条记录（行只带列表列）。
    fn page_records(
        &mut self,
        reply: &hm_contract::ipc::MatchPageReply,
        include_archived: bool,
    ) -> Vec<MatchRecord> {
        reply
            .records
            .iter()
            .filter_map(|row| self.find_record(&row.record_key, include_archived))
            .collect()
    }
}

#[cfg(test)]
fn page_ts(reply: &hm_contract::ipc::MatchPageReply) -> Vec<i64> {
    reply.records.iter().map(|row| row.ts).collect()
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;

/// 对手原型回填 / 对阵矩阵的读写测试，单独成文件。
#[cfg(test)]
#[path = "store_archetype_tests.rs"]
mod archetype_tests;

/// 活动集去重键内存记忆的对拍 / 失效条件测试（单独成文件，免与本文件的大测试块冲突）。
#[cfg(test)]
#[path = "store_active_keys_tests.rs"]
mod active_keys_tests;
