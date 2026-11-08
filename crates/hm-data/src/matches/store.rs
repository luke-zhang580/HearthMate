//! 战绩存储（TS：`archive/electron-ts:src/main/stats.ts` 的 `MatchStore`）。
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
//! ## 检查点的内容身份（RR-01）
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
//!
//! # TS → Rust 对应表
//!
//! | TS | Rust |
//! | --- | --- |
//! | `new MatchStore(file, {pendingFile})` | [`MatchStore::open`] |
//! | `list()` / `allRecords({includeArchived})` | [`MatchStore::list`] / [`MatchStore::export_snapshot`]（锁外拼全量，IR2-H-11） |
//! | `page(offset, limit, filter, before, opts)` | [`MatchStore::page_view`]（只投影列表行） |
//! | `summary(filter, opts)` / `deckStats(code, name)` | [`MatchStore::summary`] / [`MatchStore::deck_stats`] |
//! | `append` / `appendUnique` | [`MatchStore::append_unique`] |
//! | `setNote` / `patchMissingSidecar` | [`MatchStore::set_note`] / [`MatchStore::patch_missing_sidecar`] |
//! | `clearAll` | [`MatchStore::clear_all_with`] |
//! | `issues()` | [`MatchStore::issues`] |
//! | `archiveIndex` / `archivedCount` / `archiveMonths` | 同名 snake_case |
//! | `MATCH_STORE_UNPROTECTED` | [`MatchStoreError::Unprotected`] |

use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hm_contract::ipc::MATCH_PAGE_MAX_LIMIT;
use hm_core::match_stats::add_summary_result;
use hm_core::types::{
    HostErrorVM, MatchOppArchetype, MatchRecord, MatchSummary, MatchSummaryBg, MatchSummaryBgHero,
    MatchSummaryBucket, MatchSummaryFacets, MatchSummaryScope, RankMedal, StoreIssue,
    StoreIssueKind, StoreKind,
};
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

/// WAL 累计到这么多条就压缩快照（TS `MAX_WAL_OPS`）。
const MAX_WAL_OPS: usize = 100;
/// `summary()` 记忆化缓存条数上限（TS `SUMMARY_CACHE_MAX`）。
const SUMMARY_CACHE_MAX: usize = 16;
/// `summary_reply()` 回包缓存条数上限（M-09）：回包带逐局序列（段位折线 / MMR 曲线各 ≤2000 点），一份最多
/// 约 200 KB，所以比摘要本体的 [`SUMMARY_CACHE_MAX`] 少；常见用法是战绩页在几组筛选之间来回切。
const SUMMARY_REPLY_CACHE_MAX: usize = 8;
/// 容纳卡组库 200 套的整批统计，避免一次查询立即淘汰同批结果。
const DECK_STATS_CACHE_MAX: usize = 256;
/// 卡组码指纹记忆化上限（TS `FINGERPRINT_CACHE_MAX`）。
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
    /// 记录本身非法（TS `throw new Error('invalid match record')`）。
    ///
    /// 这是**永久失败**：重试无意义，见 `super::pending::is_permanent_match_write_error`。
    #[error("invalid match record")]
    InvalidRecord,
    /// 磁盘可能还有内存里没有、也没有备份的历史，`clear_all` 拒绝执行
    /// （TS `MATCH_STORE_UNPROTECTED`）。
    #[error("match-store-unprotected: snapshot could not be read or backed up")]
    Unprotected,
    /// 底层文件操作失败（磁盘满 / 权限 / WAL 写失败）：**可重试**。
    #[error(transparent)]
    Fs(#[from] FsError),
    /// 上次「清除战绩」中断后的还原还没做完（A3-03）：待还原的文件下次重试会被副本覆盖，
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

/// 导出用的活动集快照 + 归档读取范围（IR2-H-11，[`MatchStore::export_snapshot`]）。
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

/// 归档行（去重后、按时刻排序）+ 活动集（B4-01 / IR-C-07 的去重口径）。
fn merge_archive_before_active(
    lines: Vec<(String, MatchRecord)>,
    active: Vec<MatchRecord>,
    project: fn(MatchRecord) -> MatchRecord,
) -> Vec<MatchRecord> {
    let active: Vec<_> = active
        .into_iter()
        .map(|record| (match_record_key(&record), project(record)))
        .collect();
    let active_keys: std::collections::HashSet<&str> =
        active.iter().map(|(key, _)| key.as_str()).collect();
    let mut archived = IndexMap::new();
    for (key, record) in lines {
        if !active_keys.contains(key.as_str()) {
            archived.insert(key, record); // 文件中的最后一版胜出
        }
    }
    let mut out: Vec<_> = archived.into_iter().chain(active).collect();
    out.sort_by(|(key_a, a), (key_b, b)| a.ts.cmp(&b.ts).then_with(|| key_a.cmp(key_b)));
    out.into_iter().map(|(_, record)| record).collect()
}

/// 一套卡组的战绩（`get-deck-stats` IPC）：契约类型，定义在 `hm_contract::ipc`（IR2-C-05），这里保留旧路径。
pub use hm_contract::ipc::DeckStats;

/// [`MatchStore::open`] 的可选参数（TS 的 `opts` + 金标注入点）。
#[derive(Debug, Clone, Default)]
pub struct MatchStoreOptions {
    /// `pending-matches.json` 路径；`clear_all` 会一并备份并清空它。
    pub pending_file: Option<PathBuf>,
    /// 墙钟（issue 的 ts、`.clear-restore-<ts>` / `.corrupt-<ts>` 文件名）。
    pub clock: Clock,
    /// 本地时区（月份键、CSV、今日战绩）。
    pub tz: LocalTz,
    /// 卡组码 → 牌表指纹。缺省 [`NoDeckFingerprint`]（按码原文聚合）；生产注入
    /// [`super::CoreDeckFingerprint`]（`hm-app` 的 `Stores::open`，CR-24）。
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

/// WAL 行（TS `MatchWalOp`）。
#[derive(Debug, Clone)]
enum WalOp {
    Append(Box<MatchRecord>),
    Note {
        key: String,
        note: String,
    },
    Sidecar {
        key: String,
        bg_rating: Option<i64>,
        rank: Option<RankMedal>,
    },
    Trim(Vec<String>),
    Checkpoint {
        snapshot_hash: String,
    },
}

/// 一行 WAL 的解析结果（[`parse_wal_line`]）；三种与恢复前校验的 [`WalLineClass`] 一一对应（[`classify_wal_line`]）。
enum WalLine {
    Op(WalOp),
    /// `checkpoint` 行带不出合法的 `snapshotHash`：提交边界无从判断，整份 WAL 不可用。
    UnknownCheckpoint,
    Bad,
}

/// 开档读到的 WAL：合法行（原文 + 解析结果）与有没有坏行。
struct WalLoad {
    lines: Vec<(String, WalOp)>,
    invalid_tail: bool,
}

impl WalOp {
    fn is_checkpoint(&self) -> bool {
        matches!(self, Self::Checkpoint { .. })
    }

    /// 序列化成 WAL 行（键序与 TS 的对象字面量一致，便于人工比对）。
    fn to_json(&self) -> Value {
        match self {
            Self::Append(rec) => json!({ "op": "append", "rec": rec }),
            Self::Note { key, note } => json!({ "op": "note", "key": key, "note": note }),
            Self::Sidecar {
                key,
                bg_rating,
                rank,
            } => {
                let mut obj = serde_json::Map::new();
                obj.insert("op".into(), json!("sidecar"));
                obj.insert("key".into(), json!(key));
                if let Some(v) = bg_rating {
                    obj.insert("bgRating".into(), json!(v));
                }
                if let Some(v) = rank {
                    obj.insert("rank".into(), json!(v));
                }
                Value::Object(obj)
            }
            Self::Trim(keys) => json!({ "op": "trim", "keys": keys }),
            Self::Checkpoint { snapshot_hash } => {
                json!({ "op": "checkpoint", "snapshotHash": snapshot_hash })
            }
        }
    }
}

/// 归档缓存里的一条（B4-02）：**轻量投影** + 稳定键 + 文件位置。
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

impl ArchiveEntry {
    fn from_line(line: ArchiveLine) -> Self {
        Self {
            // 旧记录的身份包含出牌明细，必须在轻量投影丢弃它之前计算。
            key: match_record_key(&line.record),
            lite: lite_record(line.record),
            offset: line.offset,
            len: line.len,
        }
    }
}

#[derive(Debug)]
struct ArchiveCache {
    /// 建缓存时归档的字节数（指纹）。
    size: u64,
    /// 按 ts 升序（稳定排序：同 ts 保持文件顺序）。
    entries: Vec<ArchiveEntry>,
    /// 键 → 保留的那一条的下标（归档内同键多次时留最后一条，B4-04②）。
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

impl ArchiveCache {
    fn from_entries(size: u64, mut entries: Vec<ArchiveEntry>) -> Self {
        entries.sort_by_key(|e| e.lite.ts);
        let mut cache = Self {
            size,
            entries,
            kept: std::collections::HashMap::new(),
        };
        cache.rebuild_kept();
        cache
    }

    fn rebuild_kept(&mut self) {
        self.kept.clear();
        for (i, entry) in self.entries.iter().enumerate() {
            let kept = self.kept.entry(entry.key.clone()).or_insert(i);
            if entry.offset > self.entries[*kept].offset {
                *kept = i;
            }
        }
    }

    /// 只聚合归档自身的最后版本；活动集变化不能改变这份可持久化的索引。
    fn index(&self, tz: LocalTz) -> MatchArchiveIndex {
        archive_index_from_iter(
            self.entries
                .iter()
                .enumerate()
                .filter(|(i, entry)| self.kept.get(&entry.key) == Some(i))
                .map(|(_, entry)| &entry.lite),
            self.size,
            tz,
        )
    }

    /// 追加写成功后的增量更新（B4-02）。
    fn extend(&mut self, records: Vec<(MatchRecord, String)>, placed: &ArchiveAppend) {
        let last_ts = self.entries.last().map(|e| e.lite.ts);
        let mut sorted = true;
        let mut prev = last_ts;
        for ((record, key), (offset, len)) in records.into_iter().zip(placed.lines.iter()) {
            if prev.is_some_and(|p| record.ts < p) {
                sorted = false;
            }
            prev = Some(record.ts);
            self.entries.push(ArchiveEntry {
                lite: lite_record(record),
                key,
                offset: *offset,
                len: *len,
            });
        }
        if sorted {
            let base = self.entries.len() - placed.lines.len().min(self.entries.len());
            for i in base..self.entries.len() {
                self.kept.insert(self.entries[i].key.clone(), i);
            }
        } else {
            self.entries.sort_by_key(|e| e.lite.ts);
            self.rebuild_kept();
        }
        self.size = placed.end_size;
    }
}

/// 轻量投影：只去掉大字段，筛选 / 汇总 / 月份 / 游标要用的列全保留。
///
/// 英雄身份（`myHero` / `oppHero`）只给活动集的职业回填用，筛选 / 汇总用不到，也去掉；整条记录回读时从文件取。
fn lite_record(mut record: MatchRecord) -> MatchRecord {
    record.my_played = None;
    record.opp_played = None;
    record.timeline = None;
    record.bg_last_combat = None;
    record.my_hero = None;
    record.opp_hero = None;
    record
}

/// 按对局时刻把一条记录插进活动集（IR2-I-09）：放在最后一条 `ts <= rec.ts` 的记录之后。
///
/// 活动集约定时间升序（分页从尾部倒取、滚动归档从头部淘汰）。旧实现一律 `push`：落库失败进重试
/// 队列的 20:00 那局在 20:30 重投成功时排到了 20:20 那局之后，战绩表把它显示成最新一局，滚动归档
/// 也按插入序淘汰。从尾部往回找——实时对局几乎总是最新的，一步就停；同刻的记录保持先来后到。
/// 对旧版本留下的乱序数组同样有确定结果（重放与实时写入走同一条规则，顺序一致）。
///
/// 返回插入的下标（M-09：活动集键记忆据此同步，[`KeyEdit::Inserted`]）。
fn insert_by_ts(records: &mut Vec<MatchRecord>, rec: MatchRecord) -> usize {
    let at = records
        .iter()
        .rposition(|r| r.ts <= rec.ts)
        .map_or(0, |i| i + 1);
    records.insert(at, rec);
    at
}

/// 用 `rec` 顶替第 `index` 条（IR2-I-09，WAL 重放的整条覆盖）：时刻没变原位替换；变了就挪到新时刻的
/// 位置，免得活动集的时间升序被一条改过时刻的记录打破。
fn replace_keeping_ts_order(records: &mut Vec<MatchRecord>, index: usize, rec: MatchRecord) {
    if records[index].ts == rec.ts {
        records[index] = rec;
    } else {
        records.remove(index);
        insert_by_ts(records, rec);
    }
}

/// 同键重放合并的「无变化」判定（第十四轮裁定：真机验收执行记录 §14.3 第 4 条选 B；原口径是整条 `==`）：
/// 逐字段相等，但落库时从卡库解析出来的**展示名**不参与比较——
/// - 牌表 `myPlayed` / `oppPlayed` 只比（牌 ID，张数），**不比顺序**：落库按「张数 → 费用 → 卡名」排
///   （`played_list`），卡名换了语言，同张数同费用那几张的先后也跟着变；
/// - `timeline` 逐条比（回合，方位，牌 ID），顺序就是打出顺序，照比；
/// - 调度记录三张表只比牌 ID 与云端建议；战棋英雄名 `bgHeroName`、上次战斗阵容里的随从名同样不比。
///
/// 这些名字都是 `build_match_record` 按**当时**卡库语言解析的，只用于展示，不进任何统计口径（统计都按牌 ID）。
/// 同一局换了语言再重放、只差这些名字时视为同一条：不写 WAL、已存记录原样保留（卡名停在先落库那种语言）——
/// 否则每切一次语言，冷启动追赶就把窗口内每一局再写一行 WAL（wp18 S-2 诊断：同键 5 行、卡名中英来回；§12.2）。
/// 用户笔记、卡组名、玩家名是用户文本，不是卡库解析的名字，照样算差异；牌 ID / 张数 / 其余字段任一不同仍覆盖写。
fn same_record_ignoring_card_names(a: &MatchRecord, b: &MatchRecord) -> bool {
    strip_card_names(a) == strip_card_names(b)
}

/// [`same_record_ignoring_card_names`] 的归一化：抹掉卡库解析的展示名，牌表按（牌 ID，张数）排序；其余字段原样，
/// 于是两份归一化结果的 `==` 就是「除展示名外逐字段相等」——`MatchRecord` 以后加字段也自动参与比较。
fn strip_card_names(record: &MatchRecord) -> MatchRecord {
    fn strip_played(rows: &mut Option<Vec<hm_core::types::MatchPlayedCard>>) {
        if let Some(rows) = rows.as_mut() {
            for row in rows.iter_mut() {
                row.name.clear();
            }
            rows.sort_unstable_by(|x, y| x.card_id.cmp(&y.card_id).then(x.count.cmp(&y.count)));
        }
    }
    let mut out = record.clone();
    strip_played(&mut out.my_played);
    strip_played(&mut out.opp_played);
    for play in out.timeline.iter_mut().flatten() {
        play.name.clear();
    }
    if let Some(mulligan) = out.mulligan.as_mut() {
        for card in mulligan
            .initial
            .iter_mut()
            .chain(mulligan.replaced.iter_mut())
            .chain(mulligan.final_hand.iter_mut())
        {
            card.name.clear();
        }
    }
    out.bg_hero_name = None;
    if let Some(combat) = out.bg_last_combat.as_mut() {
        for minion in combat.mine.iter_mut().chain(combat.opp.iter_mut()) {
            minion.name = None;
        }
    }
    out
}

/// 同键重放合并时哪几项变了，只给字段名（日志不写
/// 对手名 / 卡组码）。牌表与逐次打出的牌和张数都相同、只差卡名时记 `*.name`——卡库语言前后不同（wp18 S-2 诊断）。
/// 第十四轮起只差卡名不再触发写入（[`same_record_ignoring_card_names`]），`*.name` 只会与别的差异一起出现在日志里。
fn identity_diff_fields(old: &MatchRecord, new: &MatchRecord) -> Vec<&'static str> {
    fn played_ids(rows: &Option<Vec<hm_core::types::MatchPlayedCard>>) -> Option<Vec<(&str, i64)>> {
        rows.as_ref().map(|v| {
            let mut ids: Vec<(&str, i64)> =
                v.iter().map(|c| (c.card_id.as_str(), c.count)).collect();
            // 卡名换了语言，同张数同费用的排序也会变：按牌比，不按顺序比
            ids.sort_unstable();
            ids
        })
    }
    fn timeline_ids(
        rows: &Option<Vec<hm_core::types::MatchTimelinePlay>>,
    ) -> Option<Vec<(i64, hm_core::types::MatchSide, &str)>> {
        rows.as_ref().map(|v| {
            v.iter()
                .map(|p| (p.turn, p.side, p.card_id.as_str()))
                .collect()
        })
    }
    let mut out = Vec::new();
    for (name, differs) in [
        ("ts", old.ts != new.ts),
        ("result", old.result != new.result),
        ("turns", old.turns != new.turns),
        ("durationSec", old.duration_sec != new.duration_sec),
        ("gameType", old.game_type != new.game_type),
        ("formatType", old.format_type != new.format_type),
        ("scenarioId", old.scenario_id != new.scenario_id),
        ("myClass", old.my_class != new.my_class),
        ("oppClass", old.opp_class != new.opp_class),
        ("myName", old.my_name != new.my_name),
        ("oppName", old.opp_name != new.opp_name),
        ("deckName", old.deck_name != new.deck_name),
        ("deckCode", old.deck_code != new.deck_code),
        ("bgPlace", old.bg_place != new.bg_place),
        ("bgHeroCardId", old.bg_hero_card_id != new.bg_hero_card_id),
        ("bgHeroName", old.bg_hero_name != new.bg_hero_name),
        ("bgRating", old.bg_rating != new.bg_rating),
        ("bgLastCombat", old.bg_last_combat != new.bg_last_combat),
        ("rank", old.rank != new.rank),
        ("coinPlay", old.coin_play != new.coin_play),
        ("oppArchetype", old.opp_archetype != new.opp_archetype),
        ("mulligan", old.mulligan != new.mulligan),
        ("bgOfferPicks", old.bg_offer_picks != new.bg_offer_picks),
        ("note", old.note != new.note),
        ("myHero", old.my_hero != new.my_hero),
        ("oppHero", old.opp_hero != new.opp_hero),
    ] {
        if differs {
            out.push(name);
        }
    }
    for (name, name_only, a, b) in [
        ("myPlayed", "myPlayed.name", &old.my_played, &new.my_played),
        (
            "oppPlayed",
            "oppPlayed.name",
            &old.opp_played,
            &new.opp_played,
        ),
    ] {
        if a != b {
            out.push(if played_ids(a) == played_ids(b) {
                name_only
            } else {
                name
            });
        }
    }
    if old.timeline != new.timeline {
        out.push(
            if timeline_ids(&old.timeline) == timeline_ids(&new.timeline) {
                "timeline.name"
            } else {
                "timeline"
            },
        );
    }
    out
}

/// 卡组战绩的整数化投影（IR2-H-02）：按修订号建一次（O(活动集)，每个卡组码只解一次指纹），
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

impl DeckStatsAgg {
    fn into_stats(self, list_key: String) -> DeckStats {
        let Self {
            bucket,
            by_opp,
            by_name_count,
        } = self;
        let by_opp_rows = Some(super::view::wl_bar_rows_by_total(&by_opp));
        let rate = match_rate_from_wl(bucket.w, bucket.l);
        DeckStats {
            scope: "active".to_string(),
            active_limit: MATCH_ACTIVE_RECORDS_MAX as i64,
            list_key,
            w: bucket.w,
            l: bucket.l,
            tied: bucket.tied,
            total: bucket.total,
            rate,
            by_opp,
            by_name_count,
            by_opp_rows,
            rate_tone: Some(super::record::wr_tone(rate as f64)),
        }
    }
}

/// 字符串 → 从 1 起的编号（0 留给「没有」）。
fn intern_deck_key(map: &mut std::collections::HashMap<String, u32>, key: String) -> u32 {
    let next = u32::try_from(map.len() + 1).unwrap_or(u32::MAX);
    *map.entry(key).or_insert(next)
}

/// 结果串归一到四种（与 [`add_summary_result`] 的分支一一对应）。
fn deck_result_tag(result: &str) -> &'static str {
    match result {
        "WON" => "WON",
        "LOST" => "LOST",
        "TIED" => "TIED",
        _ => "",
    }
}

impl DeckStatsIndex {
    fn opp_id(&mut self, opp: &str) -> u32 {
        if let Some(id) = self.opp_ids.get(opp) {
            return *id;
        }
        let id = u32::try_from(self.opps.len()).unwrap_or(u32::MAX);
        self.opps.push(opp.to_string());
        self.opp_ids.insert(opp.to_string(), id);
        id
    }

    /// 一次扫描分发到整批查询；同牌表优先，同名命中只补一次，保留对手桶原始顺序。
    fn query_many(&self, queries: &[(&str, &str)]) -> Vec<DeckStatsAgg> {
        let mut lists: std::collections::HashMap<u32, Vec<usize>> = Default::default();
        let mut names: std::collections::HashMap<u32, Vec<usize>> = Default::default();
        let mut query_lists = Vec::with_capacity(queries.len());
        let mut out: Vec<_> = queries.iter().map(|_| DeckStatsAgg::default()).collect();
        for (i, (list, name)) in queries.iter().enumerate() {
            let list = self.list_ids.get(*list).copied();
            query_lists.push(list);
            if let Some(list) = list {
                lists.entry(list).or_default().push(i);
            }
            if let Some(name) = self.name_ids.get(*name) {
                names.entry(*name).or_default().push(i);
            }
        }
        for row in &self.rows {
            let opp = self.opps.get(row.opp as usize).map_or("_", String::as_str);
            let mut add = |i: usize, by_name: bool| {
                let agg = &mut out[i];
                agg.by_name_count += i64::from(by_name);
                add_summary_result(&mut agg.bucket, row.result);
                add_summary_result(agg.by_opp.entry(opp.to_string()).or_default(), row.result);
            };
            for &i in lists.get(&row.list).into_iter().flatten() {
                add(i, false);
            }
            for &i in names.get(&row.name).into_iter().flatten() {
                if query_lists[i] != Some(row.list) {
                    add(i, true);
                }
            }
        }
        out
    }
}

/// 范围里的一条：活动集下标或归档缓存下标（按引用筛选，只有结果页才克隆，B4-02）。
#[derive(Debug, Clone, Copy)]
enum Slot {
    Active(usize),
    Archived(usize),
}

/// 摘要缓存的范围 + 筛选键（`summary_cache` 与 `summary_reply_cache` 共用）。范围必须进键，否则「含归档」与
/// 「只看活动集」会互相串味（D4）；筛选按 [`MatchFilter::cache_key`]（筛选项填空串与不填同键）。
fn summary_cache_key(filter: Option<&MatchFilter>, include_archived: bool) -> String {
    format!(
        "{}|{}",
        if include_archived { "all" } else { "active" },
        filter.map(MatchFilter::cache_key).unwrap_or_default()
    )
}

/// 活动集去重键的内存记忆（M-09 / NEW-r13-host-02）：与 [`MatchStore::records`] 逐下标对齐的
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

/// 写入点对活动集做了什么（[`MatchStore::sync_active_keys`]）；下标都是改完之后 `records` 里的下标。
#[derive(Debug, Clone, Copy)]
enum KeyEdit {
    /// 第 `at` 条是新插入的（[`insert_by_ts`] 的返回值）。
    Inserted(usize),
    /// 第 `at` 条整条换了，下标不变（重放合并）。
    Replaced(usize),
    /// 最旧的 `n` 条移出了活动集（滚动归档）。
    Drained(usize),
    /// 只改了不进键的字段（笔记 / 侧车分数 / 对手原型，见 [`super::record::match_identity_payload`]）。
    Unchanged,
}

/// [`match_record_key`] 已知时的 [`record_matches_key`]（同一口径：键相同，或旧记录额外接受 `ts:<ts>`）。
/// 活动集的键取自记忆、归档一侧取自缓存，都不必再为旧记录算一遍 SHA-256。
fn known_key_hits(record: &MatchRecord, record_key: &str, key: &str) -> bool {
    record_key == key
        || (record.source_key.as_ref().is_none_or(String::is_empty)
            && key == format!("ts:{}", record.ts))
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
    /// issues 每变一次 +1（hm-app 据此发布快照，B4-02）。
    issue_rev: u64,
    revision: u64,
    changes: VecDeque<MatchChange>,
    change_floor: u64,
    summary_cache: IndexMap<String, MatchSummary>,
    /// `summary_reply()` 的回包缓存（M-09，NEW-w2-deck-matches-02）：键 = 数据代次 + 范围 + 筛选（范围 / 筛选
    /// 与 `summary_cache` 同一个键，[`summary_cache_key`]），与摘要本体缓存一起在 [`MatchStore::bump_revision`]
    /// 作废。旧实现每次取都对全范围现算逐局序列，且整段在 matches 锁内。
    summary_reply_cache: IndexMap<String, MatchSummary>,
    /// 回包真正派生过几次（回归测试：同一修订内同一范围 / 筛选只派生一次）
    summary_reply_builds: u64,
    deck_stats_cache: IndexMap<String, DeckStats>,
    /// 卡组战绩的整数化投影（IR2-H-02）：按修订号建一次，[`MatchStore::bump_revision`] 作废
    deck_stats_index: Option<DeckStatsIndex>,
    /// 投影真正建过几次（回归测试：一次修订内 200 套卡组只建一次）
    deck_stats_index_builds: u64,
    /// 活动集去重键的内存记忆（M-09，[`ActiveKeys`]）：`None` = 还没建或已作废，用到时现建。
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
    /// 最近一次 `clear_all` 走到的事务步骤（TS `lastClearSteps`，供 UI 展示）。
    pub last_clear_steps: Vec<String>,
    /// 最近一次 `clear_all` 的失败原因（TS `lastClearError`）。
    pub last_clear_error: Option<String>,
    /// 清空中断后的还原未完成（A3-03）：`Some(原因)` 时拒写，每次写入先重试还原。
    recovery_blocked: Option<String>,
    /// 上一次重试还原的时刻（节流，免得每个内存帧的补录都去读一遍副本；单调时钟）。
    recovery_retry_at: Option<std::time::Instant>,
    /// WAL 累计到这么多条才压缩（IR-C-16：压缩失败后退避 [`MAX_WAL_OPS`] 次写操作再试，
    /// 不再每一局都整份序列化 + 失败写一遍）。成功即回到 [`MAX_WAL_OPS`]。
    next_compact_at: usize,
    /// 测试用：`clear_all` 成功后跳过全部清理（模拟删 journal / 删副本失败，C3-03）。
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

/// `clearAll` 的事务日志（TS `MatchClearJournal`）。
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

impl ClearJournal {
    /// 登记在册、由本事务自建的恢复副本（文件名含 `.clear-restore-`），收尾时删掉。
    ///
    /// 只认这个名字：手改或外来的 journal 可能指向别的文件，那些不是本事务建的，不能删。
    fn copies(&self) -> Vec<PathBuf> {
        [
            &self.snapshot_backup,
            &self.wal_backup,
            &self.archive_backup,
            &self.pending_backup,
        ]
        .into_iter()
        .flatten()
        .filter(|p| base_name(p).contains(".clear-restore-"))
        .cloned()
        .collect()
    }
}

/// journal 阶段：事务进行中（启动时见到即回滚）。
const CLEAR_PHASE_MUTATING: &str = "mutating";
/// journal 阶段：已提交、只剩清理（启动时见到只删残留，C3-03）。
const CLEAR_PHASE_COMMITTED: &str = "committed";
/// journal 阶段：中断 / 失败的清空已全部回滚、只剩清理（IR-G-03）。启动时见到与 committed 同样
/// 只删残留、绝不再回滚。
const CLEAR_PHASE_ROLLED_BACK: &str = "rolled-back";

fn match_clear_journal_path(file: &Path) -> PathBuf {
    parent_dir(file).join("matches.clear-journal.json")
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

/// 读后直写，避免 `copy` 在部分平台 / mock 下走 rename 撞上 WAL 故障注入（TS `restoreFileFromBackup`）。
///
/// 没有副本（未登记或已不存在）视为无事可做；读副本或写回失败返回 `Err`（TD-11：不再吞掉）。
fn restore_file_from_backup(
    dest: &Path,
    backup: Option<&PathBuf>,
) -> Result<(), ClearRestoreError> {
    let Some(backup) = backup else {
        return Ok(());
    };
    if !backup.exists() {
        return Ok(());
    }
    let file = || base_name(dest);
    let data = fs::read(backup).map_err(|source| ClearRestoreError::ReadBackup {
        file: file(),
        source,
    })?;
    fs::write(dest, data).map_err(|source| ClearRestoreError::Write {
        file: file(),
        source,
    })
}

/// `detail` 是否是归档读失败（[`MatchStore::note_archive_read_issue`] 写的前缀）。
/// 归档读失败那条 issue 的 `detail`（状态页据此换「归档读取失败」的句式）。
const ARCHIVE_READ_DETAIL: &str = "archive";
/// 写后压缩失败那条 issue 的 `detail`（压缩成功时按它摘掉）。
const COMPACT_DETAIL: &str = "compact";

fn is_archive_read_detail(detail: Option<&str>) -> bool {
    detail == Some(ARCHIVE_READ_DETAIL)
}

fn base_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

impl MatchStore {
    /// 打开（或首次创建）战绩存储。
    ///
    /// 构造过程永不失败：读盘问题一律记进 [`MatchStore::issues`] 并按拒写闸门降级，
    /// 与 TS 构造函数同口径。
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
        // L-27：清理上次崩溃遗留的原子写临时文件（只清本文件、非本进程、超龄的）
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
        // 元素级损坏（D-02）先复制备份、再用清洗结果重写原文件，并向状态页透出。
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
                    // CR-31：非法 UTF-8 已有损读入、原始字节已复制留底 → 正常运行；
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
        // IR2-I-09：活动集按对局时刻升序（分页从尾部倒取、滚动归档从头部淘汰）；快照不是这个顺序（手改过）
        // 就在这里稳定排序一次（同刻保持原相对顺序；已有序时不动），下一次压缩落盘。
        if !store.records.is_sorted_by_key(|r| r.ts) {
            store.records.sort_by_key(|r| r.ts);
        }
        // M-09：快照读入 / WAL 重放 / 排序都不维护活动集键记忆（也不经 bump_revision），开档裁剪之前统一
        // 从「没有记忆」起（裁剪按需现算被裁那几条的键），第一次用到时再建
        store.active_keys = None;
        // 超出上限（上次归档失败 / 手改的快照）：读入后先归档、再压缩快照，
        // 让磁盘立刻反映裁剪结果，避免下次启动重复归档同一批。
        // A3-03：还原未完成时归档 / 快照可能下次被副本覆盖，先不动；WAL 认不出时原件一律不动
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
    /// hm-app 的派生视图（对阵矩阵，IR2-H-05）据此记忆化。
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// issues 的变更计数：没变就不必再克隆（hm-app 的存档问题快照据此发布，B4-02）。
    #[must_use]
    pub fn issues_revision(&self) -> u64 {
        self.issue_rev
    }

    /// 活动集只读借用（不复制；投影型调用方在锁内只取要的列，B4-02）。
    #[must_use]
    pub fn records(&self) -> &[MatchRecord] {
        &self.records
    }

    /// 本次启动以来的存档问题（TS `issues()`）：损坏已备份 / 读失败 / 归档失败 / 落盘失败。
    #[must_use]
    pub fn issues(&self) -> Vec<StoreIssue> {
        self.issue_list.clone()
    }

    /// 活动集只读快照（TS `list()`；返回副本，调用方随便排序也不会破坏内部不变量）。
    #[must_use]
    pub fn list(&self) -> Vec<MatchRecord> {
        self.records.clone()
    }

    /// 活动集条数（TS `list().length`，不必复制整表）。
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// 活动集是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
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
        // M-09：活动集键记忆——本次写入已在写入点同步（sync_active_keys）的跟到新代次，没同步的整份作废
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

    fn changed_keys_since(&self, revision: u64) -> Option<BTreeSet<String>> {
        if revision < self.change_floor || revision > self.revision {
            return None;
        }
        let keys: BTreeSet<_> = self
            .changes
            .iter()
            .filter(|change| change.revision > revision)
            .flat_map(|change| change.keys.iter().cloned())
            .collect();
        (keys.len() <= MATCH_DELTA_KEYS_MAX).then_some(keys)
    }

    /// 活动集键记忆（M-09，[`ActiveKeys`]）：代次与条数都对得上才算数，否则 `None`（调用方现算或现建）。
    ///
    /// 单元测试构建里每次都与全量重算逐条对拍——store 的全部用例因此都兼作「增量维护 = 全量重算」的检查。
    fn live_active_keys(&self) -> Option<&[String]> {
        let memo = self
            .active_keys
            .as_ref()
            .filter(|memo| memo.rev == self.revision && memo.keys.len() == self.records.len())?;
        #[cfg(test)]
        assert_eq!(
            memo.keys,
            self.records
                .iter()
                .map(match_record_key)
                .collect::<Vec<String>>(),
            "M-09：活动集键记忆与全量重算不一致（有写入点漏了 sync_active_keys）"
        );
        Some(memo.keys.as_slice())
    }

    /// 确保活动集键记忆可用：没有或对不上就整份现建一次（旧记录 2000 条约 245 ms，之后增量维护）。
    fn ensure_active_keys(&mut self) {
        if self.live_active_keys().is_some() {
            return;
        }
        self.active_keys = Some(ActiveKeys {
            keys: self.records.iter().map(match_record_key).collect(),
            archive_hash: None,
            rev: self.revision,
            synced: false,
        });
        self.active_keys_builds += 1;
    }

    /// 活动集的键（与 `records` 逐下标对齐）：有记忆就借用，没有就现算一份（不建记忆）。
    /// 热路径先调 [`MatchStore::ensure_active_keys`]，这里就总是借用。
    fn active_keys_view(&self) -> std::borrow::Cow<'_, [String]> {
        match self.live_active_keys() {
            Some(keys) => std::borrow::Cow::Borrowed(keys),
            None => std::borrow::Cow::Owned(self.records.iter().map(match_record_key).collect()),
        }
    }

    /// 写入点同步活动集键记忆（M-09）：紧跟在改 `records` 之后、[`MatchStore::bump_revision`] 之前调用。
    ///
    /// 记忆不在、或不是对齐到本代次的（条数按 `edit` 倒推改动前也要对得上）就丢掉，下次现建；只有新进来 /
    /// 换掉的那一条要算键（新局都带 `sourceKey`，就是拼一个字符串）。
    fn sync_active_keys(&mut self, edit: KeyEdit) {
        let rev = self.revision;
        let now = self.records.len();
        let before = match edit {
            KeyEdit::Inserted(_) => now.checked_sub(1),
            KeyEdit::Drained(n) => now.checked_add(n),
            KeyEdit::Replaced(_) | KeyEdit::Unchanged => Some(now),
        };
        let aligned = self
            .active_keys
            .as_ref()
            .is_some_and(|memo| memo.rev == rev && Some(memo.keys.len()) == before);
        if !aligned {
            self.active_keys = None;
            return;
        }
        let Some(memo) = self.active_keys.as_mut() else {
            return;
        };
        if !matches!(edit, KeyEdit::Unchanged) {
            memo.archive_hash = None;
        }
        match edit {
            KeyEdit::Inserted(at) => memo.keys.insert(at, match_record_key(&self.records[at])),
            KeyEdit::Replaced(at) => memo.keys[at] = match_record_key(&self.records[at]),
            KeyEdit::Drained(n) => {
                memo.keys.drain(..n);
            }
            KeyEdit::Unchanged => {}
        }
        memo.synced = true;
    }

    /// 活动集里第一条命中 `key` 的下标（[`record_matches_key`] 口径；键取自记忆，M-09）。
    fn active_position(&mut self, key: &str) -> Option<usize> {
        self.ensure_active_keys();
        let keys = self.active_keys_view();
        self.records
            .iter()
            .zip(keys.iter())
            .position(|(record, record_key)| known_key_hits(record, record_key, key))
    }

    /// 活动集全部去重键（[`match_record_key`]，M-09：取自内存记忆，不再逐条现算）。
    ///
    /// `get-match-page`（含归档）据此标出哪几行来自归档：旧实现由调用方在 matches 锁内对 `records()`
    /// 逐条算键，无 `sourceKey` 的旧记录每条一次 JSON + SHA-256，与范围里的去重各付一遍。
    #[cfg(test)]
    pub(crate) fn active_key_set(&mut self) -> std::collections::HashSet<String> {
        self.ensure_active_keys();
        self.active_keys_view().iter().cloned().collect()
    }

    /* ─────────────────────────── 归档可查（D4） ─────────────────────────── */

    /// 归档按月聚合索引（TS `archiveIndex()`）。
    ///
    /// 盘上与内存索引只描述归档自身；本次返回时用轻量缓存扣除活动集中的同键记录。
    /// 未变的活动集复用同文件保存的查询签名与结果；签名不符才初始化归档缓存。
    /// 缓存就绪后只查询至多 2000 个活动键，活动集变化不重读归档。
    /// 滚动归档由 [`MatchStore::trim_to_cap`] 增量更新索引与缓存（B4-02）。
    ///
    /// B4-01：归档**读失败**时不建索引、不写盘、不缓存（旧实现按「0 条」建索引并落盘，
    /// 恢复可读后因 size 未变一直命中「归档 0 局」），返回盘上最后一份索引（没有就空），
    /// 并记一条 `read-error`（`detail` 以 `archive` 开头）。stat 失败同样处理（TD-E-132）。
    pub fn archive_index(&mut self) -> MatchArchiveIndex {
        let size = match archive_size(&self.archive_file) {
            Ok(size) => size,
            Err(error) => {
                self.note_archive_read_issue(&error);
                return self
                    .archive_index_cache
                    .as_ref()
                    .map(|cached| cached.index.clone())
                    .unwrap_or_else(MatchArchiveIndex::empty);
            }
        };
        if size == 0 {
            self.archive_index_cache = None;
            return MatchArchiveIndex::empty();
        }
        let calendar = self.archive_calendar();
        if self
            .archive_index_cache
            .as_ref()
            .is_none_or(|i| i.index.size != size || i.calendar != calendar)
        {
            self.archive_index_cache = calendar
                .as_deref()
                .and_then(|calendar| self.read_disk_index(calendar))
                .filter(|i| i.index.size == size);
        }
        let active_hash = self.archive_active_hash();
        if let Some(query) = self
            .archive_index_cache
            .as_ref()
            .and_then(|cached| cached.active_query.as_ref())
            .filter(|query| query.active_hash == active_hash && query.index.size == size)
        {
            return query.index.clone();
        }
        if !self.ensure_archive_cache() {
            // 暂不可读时不能判断重叠；沿用最后已知归档聚合并透出 read-error，不写回不完整结果。
            return self
                .archive_index_cache
                .as_ref()
                .map(|cached| cached.index.clone())
                .unwrap_or_else(MatchArchiveIndex::empty);
        }
        let tz = self.tz;
        if self.archive_index_cache.is_none() {
            let index = self
                .archive_cache
                .as_ref()
                .map_or_else(MatchArchiveIndex::empty, |cache| cache.index(tz));
            self.archive_index_cache = Some(CachedArchiveIndex {
                index,
                calendar,
                active_query: None,
            });
        }
        let mut index = self
            .archive_index_cache
            .as_ref()
            .map(|cached| cached.index.clone())
            .unwrap_or_else(MatchArchiveIndex::empty);
        if let Some(cache) = self.archive_cache.as_ref() {
            let keys = self.active_keys_view();
            let active: std::collections::HashSet<&str> = keys.iter().map(String::as_str).collect();
            for key in active {
                if let Some(kept) = cache.kept.get(key) {
                    // 活动版本可能已改月份 / 胜负 / 模式，必须扣原归档值而非活动值。
                    index.remove(&cache.entries[*kept].lite, tz);
                }
            }
        }
        if let Some(cached) = self.archive_index_cache.as_mut() {
            cached.active_query = Some(ArchiveQuery {
                active_hash,
                index: index.clone(),
            });
        }
        if let Some(cached) = self.archive_index_cache.clone() {
            self.persist_archive_index(&cached);
        }
        index
    }

    fn archive_calendar(&self) -> Option<String> {
        match self.tz {
            LocalTz::Fixed(minutes) => {
                Some(format!("fixed:{minutes};TZ:{:?}", std::env::var_os("TZ")))
            }
            LocalTz::System => crate::clock::system_calendar_fingerprint(self.clock.now_ms()),
        }
    }

    fn archive_active_hash(&mut self) -> String {
        self.ensure_active_keys();
        let memo = self.active_keys.as_mut().expect("active keys initialized");
        if let Some(hash) = &memo.archive_hash {
            return hash.clone();
        }
        let sorted: BTreeSet<&str> = memo.keys.iter().map(String::as_str).collect();
        // 字符串集合序列化不会失败；JSON 编码避免键内分隔符造成歧义。
        let hash =
            hm_core::util::sha256_hex(&serde_json::to_vec(&sorted).expect("active keys serialize"));
        memo.archive_hash = Some(hash.clone());
        hash
    }

    /// 盘上的索引；缺口径标记（[`ARCHIVE_INDEX_ONLY_FLAG`]）或日历不符的当缺失，重建一次。
    fn read_disk_index(&self, calendar: &str) -> Option<CachedArchiveIndex> {
        let text =
            crate::fs::read_text_file_with_retry(&match_archive_index_path(&self.archive_file))
                .ok()?
                .text;
        let parsed = serde_json::from_str::<Value>(&text).ok()?;
        if parsed.get(ARCHIVE_INDEX_ONLY_FLAG).and_then(Value::as_bool) != Some(true)
            || parsed.get("calendar").and_then(Value::as_str) != Some(calendar)
        {
            return None;
        }
        Some(CachedArchiveIndex {
            index: super::archive::decode_archive_index_value(&parsed)?,
            calendar: Some(calendar.to_string()),
            active_query: parsed.get("activeQuery").and_then(|query| {
                Some(ArchiveQuery {
                    active_hash: query.get("activeHash")?.as_str()?.to_string(),
                    index: super::archive::decode_archive_index_value(query.get("index")?)?,
                })
            }),
        })
    }

    /// 索引只是加速件，写不进去不影响本次查询（记一条 persist-failed）。
    ///
    /// 不 fsync（TD-E-198）：它能从归档重建——掉电后读到旧版、半截或认不出的内容，都按缺失或 `size`
    /// 指纹不符处理，下次查询重建；rename 仍是原子的。
    fn persist_archive_index(&mut self, index: &CachedArchiveIndex) {
        let index_file = match_archive_index_path(&self.archive_file);
        let mut body = match serde_json::to_value(index) {
            Ok(body) => body,
            Err(error) => {
                tracing::warn!("[matches] 归档索引序列化失败：{error}");
                return;
            }
        };
        if let Value::Object(map) = &mut body {
            map.insert(ARCHIVE_INDEX_ONLY_FLAG.to_string(), Value::Bool(true));
        }
        if let Err(error) = write_json_atomic(&index_file, &body, None, AtomicWriteOptions::fast())
        {
            self.note_issue(
                StoreIssueKind::PersistFailed,
                None,
                None,
                None,
                Some("archive index".to_owned()),
                Some(error.host_error()),
            );
        }
    }

    /// 活动集之外的归档局数（TS `archivedCount()`；复用索引与轻量缓存）。
    pub fn archived_count(&mut self) -> i64 {
        self.archive_index().total
    }

    /// 归档按月胜负（TS `archiveMonths()`）。生产经 `get-archive-summary` 的回包取，这里给单测、集成测试
    /// （`matches_volume`）与金标对拍用。
    #[cfg(any(test, feature = "test-support"))]
    pub fn archive_months(&mut self) -> IndexMap<String, MatchSummaryBucket> {
        self.archive_index().months
    }

    /// 确保归档轻量缓存与当前文件一致；按 size 记忆化（TS `archiveRecords()` 的读取段）。
    ///
    /// 读失败（含 stat 失败）返回 `false`（B4-01）：**不缓存**、记 issue，调用方按「这一次拿不到归档」处理。
    fn ensure_archive_cache(&mut self) -> bool {
        let size = match archive_size(&self.archive_file) {
            Ok(size) => size,
            Err(error) => {
                self.note_archive_read_issue(&error);
                return false;
            }
        };
        if self.archive_cache.as_ref().is_some_and(|c| c.size == size) {
            return true;
        }
        if size == 0 {
            self.archive_cache = Some(ArchiveCache::from_entries(0, Vec::new()));
            return true;
        }
        match read_match_archive_lines_map(&self.archive_file, ArchiveEntry::from_line) {
            Ok(entries) => {
                self.clear_archive_read_issue();
                self.archive_cache = Some(ArchiveCache::from_entries(size, entries));
                true
            }
            Err(error) => {
                self.note_archive_read_issue(&error);
                false
            }
        }
    }

    /// 归档读失败的 issue（`read-error`，`detail` = `archive`，`error` 是读失败本身）。
    ///
    /// 同类 issue 只留一条（`note_issue` 按 kind 去重）：快照 / WAL 的读失败更要紧
    /// （那是拒写闸门的依据），已经挂着时不拿归档的覆盖它。
    fn note_archive_read_issue(&mut self, error: &std::io::Error) {
        tracing::warn!("[matches] 归档读取失败，本次查询不含归档：{error}");
        let other_read_error = self.issue_list.iter().any(|i| {
            i.kind == StoreIssueKind::ReadError && !is_archive_read_detail(i.detail.as_deref())
        });
        if other_read_error {
            return;
        }
        self.note_issue(
            StoreIssueKind::ReadError,
            None,
            None,
            None,
            Some(ARCHIVE_READ_DETAIL.to_owned()),
            Some(hm_core::err_kind::io_error(error)),
        );
    }

    fn clear_archive_read_issue(&mut self) {
        let before = self.issue_list.len();
        self.issue_list.retain(|i| {
            !(i.kind == StoreIssueKind::ReadError && is_archive_read_detail(i.detail.as_deref()))
        });
        if self.issue_list.len() != before {
            self.issue_rev += 1;
        }
    }

    /// 范围（TS `recordsInScope`）：归档（按 ts 升序）+ 活动集，**只给下标**（B4-02）。
    ///
    /// 去重（B4-04②）：同一局同时在活动集与归档时（恢复旧备份 / 「归档已写、Trim WAL 未写」
    /// 的崩溃窗口）以活动集为准；归档内同键多次只留最后一条。
    ///
    /// M-09（NEW-r13-host-02）：活动集的键取自内存记忆（[`ActiveKeys`]）。旧实现每次调用都为活动集逐条现算
    /// [`match_record_key`]，无 `sourceKey` 的旧记录每条一次 JSON + SHA-256（2000 条约 245 ms）——每次落库后、
    /// 每个新筛选、每次 `page(含归档)` / `archetype_matrix(含归档)` / 归档行查找都再付一遍。
    fn scope(&mut self, include_archived: bool) -> Vec<Slot> {
        let archived = include_archived
            && self.ensure_archive_cache()
            && self
                .archive_cache
                .as_ref()
                .is_some_and(|c| !c.entries.is_empty());
        self.ensure_active_keys();
        let mut out = Vec::with_capacity(self.records.len());
        if let Some(cache) = self.archive_cache.as_ref().filter(|_| archived) {
            let keys = self.active_keys_view();
            let active: std::collections::HashSet<&str> = keys.iter().map(String::as_str).collect();
            out.reserve(cache.entries.len());
            for (i, entry) in cache.entries.iter().enumerate() {
                if cache.kept.get(&entry.key) == Some(&i) && !active.contains(entry.key.as_str()) {
                    out.push(Slot::Archived(i));
                }
            }
        }
        out.extend((0..self.records.len()).map(Slot::Active));
        // 晚到的旧局可能早于归档末条；两段直接拼接会破坏游标与增量窗口。
        out.sort_by(|a, b| {
            self.slot_record(*a)
                .ts
                .cmp(&self.slot_record(*b).ts)
                .then_with(|| self.slot_key(*a).cmp(self.slot_key(*b)))
        });
        out
    }

    /// 范围里的归档下标只跟着归档缓存一起生成（[`MatchStore::scope`]）；缓存不在就是不变量破了。
    fn scoped_archive(&self) -> &ArchiveCache {
        self.archive_cache.as_ref().expect("scope 保有归档缓存")
    }

    fn slot_key(&self, slot: Slot) -> &str {
        match slot {
            Slot::Active(index) => {
                &self
                    .active_keys
                    .as_ref()
                    .expect("scope 保有活动集键缓存")
                    .keys[index]
            }
            Slot::Archived(index) => &self.scoped_archive().entries[index].key,
        }
    }

    /// 下标 → 记录（归档那一侧是轻量投影）。
    fn slot_record(&self, slot: Slot) -> &MatchRecord {
        match slot {
            Slot::Active(i) => &self.records[i],
            Slot::Archived(i) => &self.scoped_archive().entries[i].lite,
        }
    }

    /// 游标命中（TS `recordMatchesKey`）；归档一侧用预存的键，活动集一侧用 `active_keys`（与 `records`
    /// 逐下标对齐，[`MatchStore::active_keys_view`]；M-09）——缺这一下标时退回现算。
    fn slot_matches_key(&self, slot: Slot, key: &str, active_keys: &[String]) -> bool {
        match slot {
            Slot::Active(i) => match active_keys.get(i) {
                Some(record_key) => known_key_hits(&self.records[i], record_key, key),
                None => record_matches_key(&self.records[i], key),
            },
            Slot::Archived(i) => {
                let entry = &self.scoped_archive().entries[i];
                known_key_hits(&entry.lite, &entry.key, key)
            }
        }
    }

    /// 结果页 → 整条记录：活动集直接克隆，归档的按位置从文件回读（回读不到退回投影）。
    fn materialize(&self, slots: &[Slot]) -> Vec<MatchRecord> {
        let mut handle: Option<Option<fs::File>> = None;
        let size_ok = self
            .archive_cache
            .as_ref()
            .is_some_and(|c| archive_size(&self.archive_file).ok() == Some(c.size));
        slots
            .iter()
            .map(|slot| match *slot {
                Slot::Active(i) => self.records[i].clone(),
                Slot::Archived(i) => {
                    let entry = &self.scoped_archive().entries[i];
                    let file = handle.get_or_insert_with(|| {
                        size_ok
                            .then(|| fs::File::open(&self.archive_file).ok())
                            .flatten()
                    });
                    file.as_mut()
                        .and_then(|f| read_match_archive_line_at(f, entry.offset, entry.len))
                        .filter(|full| match_record_key(full) == entry.key)
                        .unwrap_or_else(|| {
                            tracing::debug!("[matches] 归档回读失败，本条退回投影：{}", entry.key);
                            entry.lite.clone()
                        })
                }
            })
            .collect()
    }

    /// 按需含归档的全量记录（TS `allRecords`；去重口径同 [`MatchStore::page_view`]）。生产的 CSV / 导出
    /// 已全部改走 [`MatchStore::export_snapshot`]（IR2-H-11）；这里留给单测、集成测试（`matches_volume`）
    /// 与 hm-app 的测试当「锁内全量」对拍基准，跨 crate 的测试经 `test-support` 特性取。
    ///
    /// 要整条记录，归档部分现读一遍（不进缓存）；读失败时只给活动集并记 issue（B4-01）。
    /// 调用方持着 matches 锁时整段都在锁内——导出这类重活改走 [`MatchStore::export_snapshot`]
    /// （IR2-H-11：锁内只克隆活动集，归档读取 / 反序列化 / 去重在锁外）。
    #[cfg(any(test, feature = "test-support"))]
    pub fn all_records(&mut self, include_archived: bool) -> Vec<MatchRecord> {
        let (records, archive_error) = self
            .export_snapshot(include_archived)
            .into_projected_records(std::convert::identity);
        if include_archived {
            self.note_export_archive_read(archive_error.as_ref());
        }
        records
    }

    /// 导出用的锁内快照（IR2-H-11）：只克隆活动集，并捕获归档读句柄与此刻的字节数。
    ///
    /// 旧实现 CSV 导出（含归档）整段在 matches 锁内：整读归档（1 万条约 60 MB）→ 逐行反序列化 →
    /// 去重 → 生成 CSV，期间落库、局末查表、分页 / 汇总全部排队。快照是独立的值（不借用存储），
    /// 取完即可放锁，[`MatchExportSnapshot::into_csv_records`] 在锁外完成其余部分；读归档的结果再经
    /// [`MatchStore::note_export_archive_read`] 回到锁内记 / 清 issue。
    #[must_use]
    pub fn export_snapshot(&self, include_archived: bool) -> MatchExportSnapshot {
        let archive = if include_archived {
            match fs::File::open(&self.archive_file) {
                Ok(file) => Some(file.metadata().map(|meta| (file, meta.len()))),
                Err(error) if crate::fs::is_not_found_error(&error) => None,
                Err(error) => Some(Err(error)),
            }
        } else {
            None
        };
        MatchExportSnapshot {
            active: self.records.clone(),
            archive,
        }
    }

    /// 锁外读归档的结果回写（IR2-H-11；与 [`MatchStore::export_snapshot`] 配对）：读失败记
    /// 归档读失败的 issue（`ReadError`，detail 以 `archive` 起头），成功清掉旧的那条。
    pub fn note_export_archive_read(&mut self, error: Option<&std::io::Error>) {
        match error {
            Some(error) => self.note_archive_read_issue(error),
            None => self.clear_archive_read_issue(),
        }
    }

    /* ─────────────────────────── 读：分页 / 汇总 ─────────────────────────── */

    fn filtered_slots(
        &mut self,
        filter: Option<&MatchFilter>,
        include_archived: bool,
    ) -> Vec<Slot> {
        let slots = self.scope(include_archived);
        match filter.filter(|filter| !filter.is_empty()) {
            Some(filter) => slots
                .into_iter()
                .filter(|slot| matches_filter(self.slot_record(*slot), Some(filter), self.tz))
                .collect(),
            None => slots,
        }
    }

    /// 列表直接投影轻量记录（归档不回读整行）。增量断档或分页跨版本时同包回首页，
    /// 不用「先探测、再全拉」的第二次 IPC，也不会遗漏旧局补录、改筛选字段或删除。
    pub fn page_view(&mut self, query: MatchListQuery<'_>) -> hm_contract::ipc::MatchPageReply {
        let mut hits = self.filtered_slots(query.filter, query.include_archived);
        if !query.sort.is_default() {
            let sort_key = |slot| {
                let m = self.slot_record(slot);
                hm_contract::match_sort::MatchSortKey {
                    ts: m.ts,
                    duration: m.duration_sec,
                    turns: m.turns,
                    key: self.slot_key(slot),
                }
            };
            hits.sort_by(|a, b| query.sort.compare(sort_key(*a), sort_key(*b)));
        }
        let archived = (!query.include_archived).then(|| self.archived_count());
        let total = hits.len();
        let row = |slot: Slot| {
            super::view::match_page_row(
                self.slot_record(slot),
                self.slot_key(slot),
                matches!(slot, Slot::Archived(_)),
            )
        };
        let before = query.before.filter(|key| !key.is_empty());
        if before.is_none() {
            if let Some(keys) = query
                .since_revision
                .and_then(|revision| self.changed_keys_since(revision))
            {
                let start = match query.oldest_key.filter(|key| !key.is_empty()) {
                    Some(key) => hits.iter().position(|slot| self.slot_key(*slot) == key),
                    None => Some(0),
                };
                if let Some(start) = start {
                    let reply = hm_contract::ipc::MatchPageReply {
                        total: total as i64,
                        records: hits[start..]
                            .iter()
                            .filter(|slot| keys.contains(self.slot_key(**slot)))
                            .map(|slot| row(*slot))
                            .collect(),
                        revision: self.revision,
                        reset: false,
                        removed_keys: keys.into_iter().collect(),
                        archived,
                    };
                    // 字段长度来自历史文件，单靠条数不足以限制增量载荷。
                    if serde_json::to_vec(&reply).is_ok_and(|bytes| bytes.len() <= 50 * 1024) {
                        return reply;
                    }
                }
            }
        }
        let before_at = before
            .filter(|_| {
                query.since_revision.is_none() && query.base_revision == Some(self.revision)
            })
            .and_then(|key| hits.iter().position(|slot| self.slot_key(*slot) == key));
        let reset = before_at.is_none();
        let end = before_at.unwrap_or_else(|| {
            let offset = if before.is_none() && query.since_revision.is_none() {
                query.offset.max(0) as usize
            } else {
                0
            };
            total.saturating_sub(offset)
        });
        let start = end.saturating_sub(query.limit.clamp(1, MATCH_PAGE_MAX_LIMIT) as usize);
        hm_contract::ipc::MatchPageReply {
            total: total as i64,
            records: hits[start..end].iter().map(|slot| row(*slot)).collect(),
            revision: self.revision,
            reset,
            removed_keys: Vec::new(),
            archived,
        }
    }

    /// 汇总统计（TS `summary()`）。
    ///
    /// IR-H2-04：顶层胜负（`w` / `l` / `tied` / `total`）、`months`、`byCoin`、`byDuration`、
    /// `byClass` / `vsClass` 与 `streak` 只统计**非战棋**局；战棋局只进 `bg` / `bgDuo`。
    /// 筛选范围内的全部局数 = `total + bg.games + bgDuo.games`（`firstTs` / `lastTs` 仍覆盖全部）。
    ///
    /// `byClass` / `vsClass` / `months` / `byDeck` 均只统计筛选后的记录（同一口径）；
    /// `facets` 刻意为**全集**（筛选下拉需要列出所有出现过的模式 / 职业，与聚合口径无关）。
    pub fn summary(
        &mut self,
        filter: Option<&MatchFilter>,
        include_archived: bool,
    ) -> MatchSummary {
        self.cached_summary(filter, include_archived, None)
    }

    /// [`MatchStore::summary`] 的本体（按 [`summary_cache_key`] 记忆化）。`slots` 是调用方已取好的范围
    /// （[`MatchStore::summary_reply`] 未命中时与逐局序列共用一次 [`MatchStore::scope`]）；`None` 时未命中才现取。
    fn cached_summary(
        &mut self,
        filter: Option<&MatchFilter>,
        include_archived: bool,
        slots: Option<&[Slot]>,
    ) -> MatchSummary {
        let cache_key = summary_cache_key(filter, include_archived);
        if let Some(cached) = self.summary_cache.get(&cache_key) {
            return cached.clone();
        }
        let out = match slots {
            Some(slots) => self.compute_summary(slots, filter, include_archived),
            None => {
                let slots = self.scope(include_archived);
                self.compute_summary(&slots, filter, include_archived)
            }
        };
        if self.summary_cache.len() >= SUMMARY_CACHE_MAX {
            self.summary_cache.shift_remove_index(0);
        }
        self.summary_cache.insert(cache_key, out.clone());
        out
    }

    /// `get-match-summary` 的回包（WASM 批 2，M-06「摘要为唯一口径」）：[`MatchStore::summary`] 本体 + 宿主
    /// 派生的展示投影（[`super::view::attach_summary_views`]：分享图数字、段位折线、MMR 曲线、月度趋势、
    /// 筛选下拉选项、只有战棋局时的战棋四格）。
    ///
    /// 本体照旧按筛选键缓存（金标只比本体）；逐局序列按同一个范围、同一个筛选（含「结果」筛选；主播模式下
    /// 也按对手名筛，与摘要本体同口径——TS 旧 `filteredMatches` 在主播模式下跳过对手名筛选，M-13）派生——
    /// 范围是全量（「含归档」时连归档），不再只看渲染层已加载的页。
    ///
    /// M-09：整份回包按「数据代次 + 范围 + 筛选」缓存（`summary_reply_cache`），与摘要本体缓存同时作废
    /// （`bump_revision`：落库 / 改笔记 / 补写 / 回填 / 清除）。翻页、切回同一筛选、重进战绩页
    /// 不再在 matches 锁内重扫全范围；只有每局落库后的第一次取要现算（与摘要本体同一时机）。
    pub fn summary_reply(
        &mut self,
        filter: Option<&MatchFilter>,
        include_archived: bool,
    ) -> MatchSummary {
        let cache_key = format!(
            "{}|{}",
            self.revision,
            summary_cache_key(filter, include_archived)
        );
        if let Some(cached) = self.summary_reply_cache.get(&cache_key) {
            return cached.clone();
        }
        let out = self.compute_summary_reply(filter, include_archived);
        if self.summary_reply_cache.len() >= SUMMARY_REPLY_CACHE_MAX {
            self.summary_reply_cache.shift_remove_index(0);
        }
        self.summary_reply_cache.insert(cache_key, out.clone());
        out
    }

    /// 不经回包缓存派生一份 [`MatchStore::summary_reply`]（摘要本体仍走自己的缓存）。
    fn compute_summary_reply(
        &mut self,
        filter: Option<&MatchFilter>,
        include_archived: bool,
    ) -> MatchSummary {
        self.summary_reply_builds += 1;
        let tz = self.tz;
        // 只取一次范围：摘要本体未命中时与逐局序列共用（「含归档」的 scope 要为活动集逐条算去重键，
        // 无 sourceKey 的旧记录每条一次 JSON + SHA-256）
        let slots = self.scope(include_archived);
        let mut out = self.cached_summary(filter, include_archived, Some(slots.as_slice()));
        let filtered: Vec<&MatchRecord> = slots
            .iter()
            .map(|slot| self.slot_record(*slot))
            .filter(|record| matches_filter(record, filter, tz))
            .collect();
        super::view::attach_summary_views(&mut out, &filtered, filter);
        out
    }

    /// 卡组码 → 牌表指纹，带记忆化（TS `deckListFingerprintMemo`，规格 D-10）。
    fn deck_list_fingerprint_memo(&mut self, code: &str) -> Option<String> {
        if let Some(cached) = self.fingerprint_cache.get(code) {
            return cached.clone();
        }
        let fp = self.fingerprint.fingerprint(code);
        if self.fingerprint_cache.len() >= FINGERPRINT_CACHE_MAX {
            self.fingerprint_cache.shift_remove_index(0);
        }
        self.fingerprint_cache.insert(code.to_string(), fp.clone());
        fp
    }

    /// `slots`：[`MatchStore::scope`] 取好的范围（B4-02：按下标取范围、按引用汇总，旧实现先深拷贝整个范围）。
    fn compute_summary(
        &mut self,
        slots: &[Slot],
        filter: Option<&MatchFilter>,
        include_archived: bool,
    ) -> MatchSummary {
        let tz = self.tz;
        // 卡组码 → 指纹先算好（记忆化要可变借用 self，汇总阶段只读借用）；F1-02 留牌统计按牌表归组
        let mut codes: indexmap::IndexSet<String> = indexmap::IndexSet::new();
        for slot in slots {
            if let Some(code) = self
                .slot_record(*slot)
                .deck_code
                .as_deref()
                .filter(|c| !c.is_empty())
            {
                if !codes.contains(code) {
                    codes.insert(code.to_string());
                }
            }
        }
        let mut fingerprints: IndexMap<String, String> = IndexMap::new();
        for code in codes {
            let fp = self
                .deck_list_fingerprint_memo(&code)
                .unwrap_or_else(|| code.clone());
            fingerprints.insert(code, fp);
        }
        let scope: Vec<&MatchRecord> = slots.iter().map(|s| self.slot_record(*s)).collect();
        let mut out = MatchSummary {
            w: 0,
            l: 0,
            tied: 0,
            total: 0,
            by_class: IndexMap::new(),
            vs_class: IndexMap::new(),
            months: IndexMap::new(),
            by_coin: IndexMap::new(),
            by_duration: IndexMap::new(),
            facets: MatchSummaryFacets::default(),
            first_ts: None,
            last_ts: None,
            streak: None,
            bg: MatchSummaryBg {
                games: 0,
                place_n: 0,
                place_sum: 0,
                top4: 0,
                top1: 0,
                // R-18：名次墙（索引 0..7 = 第 1..8 名）与其余 bg 字段同口径
                places: Some(vec![0; 8]),
                heroes: IndexMap::new(),
                top2: None,
            },
            bg_duo: None,
            scope: Some(if include_archived {
                MatchSummaryScope::All
            } else {
                MatchSummaryScope::Active
            }),
            mulligan: None,
            // 分享图数字与 WASM 批 2 的逐局序列 / 图表数值由 `summary_reply`（`get-match-summary` 命令）
            // 从本摘要派生后附上（`super::view::attach_summary_views`），摘要本体不带（金标同口径）
            share_card: None,
            rank_series: None,
            bg_rating_series: None,
            month_trend: None,
            filter_options: None,
            bg_only_metrics: None,
            // r10 补缺的卡片投影（四宫格行 / 战棋统计卡）同上，只在回包上附（`super::panels`）
            bar_rows: None,
            bg_stats: None,
        };
        // WP-4B（F1-02）：留牌统计与其余汇总同一遍筛选
        let mut mulligan_scope: Vec<&MatchRecord> = Vec::new();
        let mut game_types: Vec<String> = Vec::new();
        let mut my_classes: Vec<String> = Vec::new();
        let mut format_types: Vec<String> = Vec::new();
        let mut month_keys: Vec<String> = Vec::new();
        let mut opp_classes: Vec<String> = Vec::new();
        let push_unique = |bag: &mut Vec<String>, value: &str| {
            if !bag.iter().any(|v| v == value) {
                bag.push(value.to_string());
            }
        };
        for record in scope.iter().copied() {
            if let Some(v) = record.game_type.as_deref().filter(|s| !s.is_empty()) {
                push_unique(&mut game_types, v);
            }
            if let Some(v) = record.my_class.as_deref().filter(|s| !s.is_empty()) {
                push_unique(&mut my_classes, v);
            }
            if let Some(v) = record.opp_class.as_deref().filter(|s| !s.is_empty()) {
                push_unique(&mut opp_classes, v);
            }
            if let Some(v) = record
                .format_type
                .as_deref()
                .filter(|s| !s.is_empty() && *s != "FT_UNKNOWN")
            {
                push_unique(&mut format_types, v);
            }
            push_unique(&mut month_keys, &match_month_key(record.ts, tz));
            if !matches_filter(record, filter, tz) {
                continue;
            }
            if record.mulligan.is_some() {
                mulligan_scope.push(record);
            }
            // 日期范围照常覆盖全部筛选后的记录：分享图的战棋块与胜负块同一时间段
            out.first_ts = Some(out.first_ts.map_or(record.ts, |v| v.min(record.ts)));
            out.last_ts = Some(out.last_ts.map_or(record.ts, |v| v.max(record.ts)));
            // IR-H2-04：战棋局没有我方 / 对手职业，`result` 又是「前四记 WON」——旧实现把它们一律记进
            // `_`（界面叫「未知」），分职业 / 对阵职业各多一行「未知 2-1」，按时长也混进前四率；
            // 总胜负 / 场次 / 月份 / 连胜同样把「前四」当胜。用户拍板：战棋从总胜负里拆出来——
            // 总胜负、场次、月份、先后手、按时长、分职业 / 对阵职业、连胜只统计非战棋局；
            // 战棋另有 `bg` / `bgDuo` 两个桶（场均名次 / 前四率，Duo 前二）。持久化的 `result` 不变（R2）。
            let battlegrounds = is_battlegrounds_type(record.game_type.as_deref());
            if !battlegrounds {
                add_summary_result_top(&mut out, &record.result);
                let mine = record
                    .my_class
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("_");
                let opp = record
                    .opp_class
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("_");
                add_summary_result(
                    out.by_class.entry(mine.to_string()).or_default(),
                    &record.result,
                );
                add_summary_result(
                    out.vs_class.entry(opp.to_string()).or_default(),
                    &record.result,
                );
                let month = match_month_key(record.ts, tz);
                add_summary_result(out.months.entry(month).or_default(), &record.result);
                if let Some(coin) = record.coin_play {
                    let key = match coin {
                        hm_core::types::CoinPlay::Coin => "coin",
                        hm_core::types::CoinPlay::Play => "play",
                    };
                    add_summary_result(
                        out.by_coin.entry(key.to_string()).or_default(),
                        &record.result,
                    );
                }
                add_summary_result(
                    out.by_duration
                        .entry(match_duration_bucket(record.duration_sec).to_string())
                        .or_default(),
                    &record.result,
                );
                continue;
            }
            // B3-11：Duo（4 队、名次 1–4）与单人分桶，前四率 / 场均名次不再混算
            let duo = hm_core::game_type::is_battlegrounds_duo(record.game_type.as_deref());
            let slots: i64 = if duo { 4 } else { 8 };
            let bucket = if duo {
                out.bg_duo.get_or_insert_with(|| MatchSummaryBg {
                    games: 0,
                    place_n: 0,
                    place_sum: 0,
                    top4: 0,
                    top1: 0,
                    places: Some(vec![0; 4]),
                    heroes: IndexMap::new(),
                    top2: Some(0),
                })
            } else {
                &mut out.bg
            };
            bucket.games += 1;
            if let Some(place) = record.bg_place {
                bucket.place_n += 1;
                bucket.place_sum += place;
                if place <= 4 {
                    bucket.top4 += 1;
                }
                if place <= 2 {
                    if let Some(top2) = bucket.top2.as_mut() {
                        *top2 += 1;
                    }
                }
                if place == 1 {
                    bucket.top1 += 1;
                }
                // 越界名次（脏数据）只进 placeN/placeSum，不污染名次墙
                if (1..=slots).contains(&place) {
                    if let Some(places) = bucket.places.as_mut() {
                        places[(place - 1) as usize] += 1;
                    }
                }
            }
            if let Some(hero_id) = record.bg_hero_card_id.as_deref().filter(|s| !s.is_empty()) {
                // B3-10：战绩存原 id（含皮肤），按英雄聚合时归一到基础英雄，同一英雄不因皮肤拆桶
                let hero_id = hm_core::bg::hero_picks::bg_hero_base_id(hero_id);
                let bucket = match out.bg_duo.as_mut() {
                    Some(duo_bucket) if duo => duo_bucket,
                    _ => &mut out.bg,
                };
                let hero = bucket.heroes.entry(hero_id.to_string()).or_insert_with(|| {
                    MatchSummaryBgHero {
                        name: record
                            .bg_hero_name
                            .clone()
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| hero_id.to_string()),
                        games: 0,
                        place_n: 0,
                        place_sum: 0,
                        top4: 0,
                        top1: 0,
                        // IR-B-06：Duo 英雄表按前二判胜
                        top2: duo.then_some(0),
                    }
                });
                hero.games += 1;
                if let Some(place) = record.bg_place {
                    hero.place_n += 1;
                    hero.place_sum += place;
                    if place <= 4 {
                        hero.top4 += 1;
                    }
                    if place <= 2 {
                        if let Some(top2) = hero.top2.as_mut() {
                            *top2 += 1;
                        }
                    }
                    if place == 1 {
                        hero.top1 += 1;
                    }
                }
            }
        }
        out.mulligan = super::insights::mulligan_summary(mulligan_scope, |code| {
            fingerprints
                .get(code)
                .cloned()
                .unwrap_or_else(|| code.to_string())
        });
        game_types.sort();
        my_classes.sort();
        format_types.sort();
        month_keys.sort();
        opp_classes.sort();
        out.facets = MatchSummaryFacets {
            game_types,
            my_classes,
            format_types,
            months: month_keys,
            opp_classes,
        };
        // 结果筛选只影响列表 / 汇总，不能删除中间败局后伪造连续胜负。
        // IR-H2-04：连胜 / 连败与总胜负同口径，只数非战棋局（战棋「前四」不算胜，也不打断构筑连胜）
        let streak_filter = filter.map(MatchFilter::without_result);
        let mut newest: Vec<&MatchRecord> = scope
            .iter()
            .copied()
            .filter(|r| !is_battlegrounds_type(r.game_type.as_deref()))
            .filter(|r| matches_filter(r, streak_filter.as_ref(), tz))
            .collect();
        newest.sort_by_key(|r| std::cmp::Reverse(r.ts));
        let results: Vec<&str> = newest.iter().map(|r| r.result.as_str()).collect();
        out.streak = streak_of_newest_first(&results);
        out
    }

    /// 一套卡组的战绩（TS `deckStats`）。
    ///
    /// 给了 `deck_name` 就按「同名 ∪ 同牌表」聚合：只按牌表指纹匹配意味着换一张牌统计就归零，
    /// 而玩家心里那套牌是跨小改动连续的。名字为空（竞技场、未命名卡组）时退回纯牌表匹配。
    ///
    /// 战棋 / 佣兵记录一律不算（IR2-I-01，[`hm_core::game_type::is_deckless_type`]）：旧版本在
    /// 「同一次启动先构筑后战棋」时把上一局的卡组码 / 卡组名照写进了这类记录，盘上格式不动（R2），
    /// 读时排除——否则战棋前四（`WON`）会算进这副构筑卡组的胜负。
    pub fn deck_stats(&mut self, deck_code: &str, deck_name: Option<&str>) -> DeckStats {
        self.deck_stats_batch(&[(deck_code, deck_name)])
            .pop()
            .expect("单项批量查询有结果")
    }

    /// 整批卡组只扫一次活动集投影；结果按输入顺序返回，同一修订复用已有统计。
    pub fn deck_stats_batch(&mut self, queries: &[(&str, Option<&str>)]) -> Vec<DeckStats> {
        let normalized: Vec<_> = queries
            .iter()
            .map(|(code, name)| {
                let code = code.trim();
                let list = if code.is_empty() {
                    String::new()
                } else {
                    self.deck_list_fingerprint_memo(code)
                        .unwrap_or_else(|| code.to_string())
                };
                let name = name.unwrap_or("").trim().to_string();
                let key = format!("{list}|{name}|active|{MATCH_ACTIVE_RECORDS_MAX}");
                (list, name, key)
            })
            .collect();
        let mut results: Vec<_> = normalized
            .iter()
            .map(|(_, _, key)| self.deck_stats_cache.get(key).cloned())
            .collect();
        let missing: Vec<_> = results
            .iter()
            .enumerate()
            .filter_map(|(i, value)| value.is_none().then_some(i))
            .collect();
        if !missing.is_empty() {
            self.ensure_deck_stats_index();
            let pending: Vec<_> = missing
                .iter()
                .map(|&i| (normalized[i].0.as_str(), normalized[i].1.as_str()))
                .collect();
            let index = self.deck_stats_index.as_ref().expect("统计索引已建立");
            for (i, agg) in missing.into_iter().zip(index.query_many(&pending)) {
                let stats = agg.into_stats(normalized[i].0.clone());
                if self.deck_stats_cache.len() >= DECK_STATS_CACHE_MAX {
                    self.deck_stats_cache.shift_remove_index(0);
                }
                self.deck_stats_cache
                    .insert(normalized[i].2.clone(), stats.clone());
                results[i] = Some(stats);
            }
        }
        results
            .into_iter()
            .map(|value| value.expect("每条查询都有统计结果"))
            .collect()
    }

    /// 建 [`DeckStatsIndex`]（本修订内还没建过时）。
    fn ensure_deck_stats_index(&mut self) {
        if self.deck_stats_index.is_some() {
            return;
        }
        // 先投影出要用的列：卡组码要进指纹记忆化（可变借用 self），遍历记录时不能同时借
        type Raw = (Option<String>, Option<String>, String, &'static str);
        let raw: Vec<Raw> = self
            .records
            .iter()
            // IR2-I-01：战棋 / 佣兵不用构筑卡组，旧记录里带的码 / 名是上一局构筑残留的
            .filter(|r| !hm_core::game_type::is_deckless_type(r.game_type.as_deref()))
            .map(|r| {
                (
                    r.deck_code.clone().filter(|c| !c.is_empty()),
                    r.deck_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|n| !n.is_empty())
                        .map(str::to_owned),
                    r.opp_class
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("_")
                        .to_owned(),
                    deck_result_tag(&r.result),
                )
            })
            .collect();
        let mut index = DeckStatsIndex::default();
        for (code, name, opp, result) in raw {
            let list = match code {
                Some(code) => {
                    let key = self.deck_list_fingerprint_memo(&code).unwrap_or(code);
                    intern_deck_key(&mut index.list_ids, key)
                }
                None => 0,
            };
            let name = name.map_or(0, |n| intern_deck_key(&mut index.name_ids, n));
            let opp = index.opp_id(&opp);
            index.rows.push(DeckStatsRow {
                list,
                name,
                opp,
                result,
            });
        }
        self.deck_stats_index = Some(index);
        self.deck_stats_index_builds += 1;
    }

    /* ─────────────────────────── 写 ─────────────────────────── */

    /// 追加一条战绩；冷启动 catchup 可重复重放，带稳定 `sourceKey` 的记录只接受一次（TS `appendUnique`）。
    ///
    /// 返回 `true` = 这是一条新记录；`false` = 命中已有记录并按重放语义合并。
    ///
    /// # Errors
    /// 记录非法（[`MatchStoreError::InvalidRecord`]）或 WAL 写盘失败。随后的快照压缩失败不算
    /// （记录已在 WAL 与内存里，改记 `PersistFailed`，IR-C-16）。
    pub fn append_unique(&mut self, rec: &Value) -> Result<bool, MatchStoreError> {
        self.ensure_writable()?;
        let mut clean = sanitize_match_record(rec).ok_or(MatchStoreError::InvalidRecord)?;
        if let Some(root_source_key) = clean.source_key.clone().filter(|k| !k.is_empty()) {
            let family_prefix = collision_family_prefix(&root_source_key);
            let family_indices: Vec<usize> = self
                .records
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    r.source_key.as_deref() == Some(root_source_key.as_str())
                        || r.source_key
                            .as_deref()
                            .is_some_and(|k| k.starts_with(&family_prefix))
                })
                .map(|(i, _)| i)
                .collect();
            let matching: Vec<usize> = family_indices
                .iter()
                .copied()
                .filter(|i| same_stable_source_match(&self.records[*i], &clean))
                .collect();
            // 缺失字段是「未知」而不是通配授权；多个候选同时兼容时无法安全判断属于哪局，
            // 必须稳定分流，不能用 find 固定污染第一条。
            if matching.len() == 1 {
                self.merge_replay_into(matching[0], &clean)?;
                return Ok(false);
            }
            if !family_indices.is_empty() {
                // 极少数同名日志会话 + 同秒 CREATE_GAME 会撞基础键；按对局指纹稳定分流。
                clean.source_key = Some(collision_source_key(&clean, &root_source_key));
                let collision_index = self
                    .records
                    .iter()
                    .position(|r| r.source_key == clean.source_key);
                if let Some(index) = collision_index {
                    self.merge_replay_into(index, &clean)?;
                    return Ok(false);
                }
            }
        }
        self.append_wal(&WalOp::Append(Box::new(clean.clone())))?;
        // IR2-I-09：新局按对局时刻插入
        let at = insert_by_ts(&mut self.records, clean);
        self.sync_active_keys(KeyEdit::Inserted(at));
        self.bump_revision(Some(vec![match_record_key(&self.records[at])]));
        let should_compact = self.wal_ops >= self.next_compact_at;
        self.trim_to_cap(false);
        if should_compact {
            self.compact_after_write();
        }
        Ok(true)
    }

    /// 活动集超出上限时：最旧的记录先追加进归档文件，成功后写 WAL `trim` 并移出内存
    /// （TS `trimToCap`）。归档失败则本轮不裁剪、不覆盖，并向状态页透出。
    ///
    /// IR-C-07：完整内容已经在归档里的记录不再追加第二份——「归档已写、Trim WAL 未写」的崩溃窗口、或
    /// trim 记录写失败之后，下次启动同一批会再滚一次。`check_archive`（开档时）：归档缓存不在就
    /// 读一遍核对（只在开档要裁剪时发生：升级旧数据 / 上次丢了 trim）；运行期只用现成的缓存，
    /// 不为它整份重读（B4-02）。
    fn trim_to_cap(&mut self, check_archive: bool) -> bool {
        if self.records.len() <= MATCH_ACTIVE_RECORDS_MAX {
            return false;
        }
        let overflow = self.records.len() - MATCH_ACTIVE_RECORDS_MAX;
        let evicted: Vec<MatchRecord> = self.records[..overflow].to_vec();
        // M-09：有记忆就取现成的键（开档裁剪时没有记忆，只现算被裁的这几条）
        let keys: Vec<String> = match self.live_active_keys() {
            Some(active) => active[..overflow].to_vec(),
            None => evicted.iter().map(match_record_key).collect(),
        };
        let already = self.archived_records_match(&evicted, &keys, check_archive);
        let (fresh, fresh_keys): (Vec<MatchRecord>, Vec<String>) = evicted
            .into_iter()
            .zip(keys.iter().cloned())
            .zip(already)
            .filter_map(|(row, archived)| (!archived).then_some(row))
            .unzip();
        let placed = if fresh.is_empty() {
            None
        } else {
            match append_match_archive(&self.archive_file, &fresh) {
                Ok(placed) => Some(placed),
                Err(error) => {
                    self.note_issue(
                        StoreIssueKind::ArchiveFailed,
                        None,
                        None,
                        None,
                        None,
                        Some(error.host_error()),
                    );
                    return false;
                }
            }
        };
        self.clear_issue(StoreIssueKind::ArchiveFailed);
        // 归档已成功；trim 记录缺失只会让下次启动把同一批再滚一次（开档时核对归档，不再重复追加）
        if let Err(error) = self.append_wal(&WalOp::Trim(keys.clone())) {
            tracing::warn!("[matches] 归档后的 trim 记录写入失败（下次启动再裁剪这一批）：{error}");
        }
        self.records.drain(..overflow);
        self.sync_active_keys(KeyEdit::Drained(overflow));
        if let Some(placed) = placed {
            self.note_archive_appended(fresh, fresh_keys, &placed);
        }
        self.bump_revision(Some(keys));
        true
    }

    /// 只跳过完整内容相同的已归档记录。补录后的同键记录必须追加，保留新的笔记 / 明细。
    /// `load`：开档裁剪时允许建缓存；运行期只用现成缓存并按位置回读命中的少量行。
    /// 回读失败仍追加，宁可保留可去重的副本，也不能丢掉待裁剪的完整记录。
    fn archived_records_match(
        &mut self,
        records: &[MatchRecord],
        keys: &[String],
        load: bool,
    ) -> Vec<bool> {
        let fresh = self
            .archive_cache
            .as_ref()
            .is_some_and(|c| archive_size(&self.archive_file).ok() == Some(c.size));
        if !fresh && !(load && self.ensure_archive_cache()) {
            return vec![false; records.len()];
        }
        let Ok(mut handle) = fs::File::open(&self.archive_file) else {
            return vec![false; records.len()];
        };
        match self.archive_cache.as_ref() {
            Some(cache) => records
                .iter()
                .zip(keys)
                .map(|(record, key)| {
                    cache.kept.get(key).is_some_and(|index| {
                        let entry = &cache.entries[*index];
                        read_match_archive_line_at(&mut handle, entry.offset, entry.len)
                            .is_some_and(|archived| archived == *record)
                    })
                })
                .collect(),
            None => vec![false; records.len()],
        }
    }

    /// 滚动归档成功后**增量**更新索引与轻量缓存并写回索引（B4-02）。
    ///
    /// 旧实现什么都不更新：size 一变，下一次 `page(不含归档)` 里的 `archived_count()`
    /// 就整份重读归档（1 万条 4–5 s，持 matches 锁）——满 2000 条之后是每局一次。
    fn note_archive_appended(
        &mut self,
        evicted: Vec<MatchRecord>,
        keys: Vec<String>,
        placed: &ArchiveAppend,
    ) {
        let calendar = self.archive_calendar();
        if placed.start_size == 0 {
            self.archive_cache = Some(ArchiveCache::from_entries(0, Vec::new()));
        }
        let Some(cache) = self
            .archive_cache
            .as_mut()
            .filter(|cache| cache.size == placed.start_size)
        else {
            // 没有成员缓存就不能知道是否替换同键旧版本；下次查询一次建缓存，不能盲加盘上聚合。
            self.archive_cache = None;
            self.archive_index_cache = None;
            return;
        };
        let tz = self.tz;
        let mut cached = self
            .archive_index_cache
            .take()
            .filter(|cached| cached.index.size == placed.start_size && cached.calendar == calendar)
            .unwrap_or_else(|| CachedArchiveIndex {
                index: cache.index(tz),
                calendar,
                active_query: None,
            });
        // 一次追加里同键也只保留最后版本；旧版本只扣一次，活动集扣除留给查询时处理。
        let latest: IndexMap<&str, &MatchRecord> =
            keys.iter().map(String::as_str).zip(&evicted).collect();
        for (key, record) in latest {
            if let Some(kept) = cache.kept.get(key) {
                cached.index.remove(&cache.entries[*kept].lite, tz);
            }
            cached.index.add(record, tz);
        }
        cached.index.size = placed.end_size;
        cached.active_query = None;
        cache.extend(evicted.into_iter().zip(keys).collect(), placed);
        self.archive_index_cache = Some(cached);
        // records 已完成裁剪且活动键已同步，保存的查询签名必须对应裁剪后的集合。
        let _ = self.archive_index();
    }

    /// 按稳定键取一条整记录：先查活动集，`include_archived` 时再查归档（IR-E-09）。
    ///
    /// 「含归档」范围里展开的归档行也要能导入对手卡组 / 导出回放——两者只读这一条；旧实现只在
    /// 活动集里找，归档行必然「找不到」。归档一侧与 [`MatchStore::page_view`] 同口径去重（同键留最后一条、
    /// 活动集里有的以活动集为准），整条按位置从文件回读（回读不到退回轻量投影）。
    pub fn find_record(&mut self, key: &str, include_archived: bool) -> Option<MatchRecord> {
        if let Some(index) = self.active_position(key) {
            return Some(self.records[index].clone());
        }
        if !include_archived || key.is_empty() {
            return None;
        }
        // 只找归档行：活动集一侧不用键（传空表）
        let hit = self.scope(true).into_iter().rev().find(|slot| {
            matches!(slot, Slot::Archived(_)) && self.slot_matches_key(*slot, key, &[])
        })?;
        self.materialize(&[hit]).into_iter().next()
    }

    /// 按稳定键定位并更新笔记（TS `setNote`）；成功返回 `true`。
    ///
    /// 只认活动集：归档是只追加的 JSONL，改不了单条——归档行的笔记在渲染层只读（IR-E-09，
    /// 分页行带 `archived: true`）。
    ///
    /// # Errors
    /// WAL 追加失败（压缩失败只记 issue，IR-C-16）。
    pub fn set_note(&mut self, key: &str, note: &str) -> Result<bool, MatchStoreError> {
        self.ensure_writable()?;
        let Some(index) = self.active_position(key) else {
            return Ok(false);
        };
        let clean = super::record::clip_utf16(note, 100_000);
        let record_key = self.active_keys_view()[index].clone();
        self.append_wal(&WalOp::Note {
            key: record_key.clone(),
            note: clean.clone(),
        })?;
        self.records[index].note = Some(clean);
        // 笔记不进身份载荷：键不变
        self.sync_active_keys(KeyEdit::Unchanged);
        self.bump_revision(Some(vec![record_key]));
        if self.wal_ops >= self.next_compact_at {
            self.compact_after_write();
        }
        Ok(true)
    }

    /// 只补写缺失的侧车分数（`bgRating` / `rank`）；已有值不覆盖（TS `patchMissingSidecar`）。
    ///
    /// # Errors
    /// WAL 追加失败（压缩失败只记 issue，IR-C-16）。
    pub fn patch_missing_sidecar(
        &mut self,
        key: &str,
        bg_rating: Option<f64>,
        rank: Option<&Value>,
    ) -> Result<bool, MatchStoreError> {
        self.ensure_writable()?;
        let Some(index) = self.active_position(key) else {
            return Ok(false);
        };
        let next_bg = bg_rating
            .filter(|n| n.is_finite())
            .map(|n| n.floor().clamp(0.0, 30_000.0) as i64);
        let next_rank = sanitize_match_rank(rank);
        let write_bg = next_bg.is_some() && self.records[index].bg_rating.is_none();
        let write_rank = next_rank.is_some() && self.records[index].rank.is_none();
        if !write_bg && !write_rank {
            return Ok(false);
        }
        let record_key = self.active_keys_view()[index].clone();
        self.append_wal(&WalOp::Sidecar {
            key: record_key.clone(),
            bg_rating: if write_bg { next_bg } else { None },
            rank: if write_rank { next_rank.clone() } else { None },
        })?;
        if write_bg {
            self.records[index].bg_rating = next_bg;
        }
        if write_rank {
            self.records[index].rank = next_rank;
        }
        // 侧车分数不进身份载荷：键不变
        self.sync_active_keys(KeyEdit::Unchanged);
        self.bump_revision(Some(vec![record_key]));
        if self.wal_ops >= self.next_compact_at {
            self.compact_after_write();
        }
        Ok(true)
    }

    /// 从已保存的英雄证据回填活动集缺失的职业；已有职业不改写。
    /// 回填前保存包含 WAL 增量的完整快照，职业进入旧记录身份键，更新后重建键缓存。
    ///
    /// # Errors
    /// 存储不可写、备份或快照压缩失败。
    pub fn backfill_classes(
        &mut self,
        mut resolve: impl FnMut(&MatchRecord) -> (Option<String>, Option<String>),
    ) -> Result<usize, MatchStoreError> {
        if self.snapshot_load_failed {
            return Ok(0);
        }
        self.ensure_writable()?;
        let missing = |class: &Option<String>| class.as_ref().is_none_or(|c| c.trim().is_empty());
        let updates: Vec<_> = self
            .records
            .iter()
            .enumerate()
            .filter_map(|(index, rec)| {
                if !missing(&rec.my_class) && !missing(&rec.opp_class) {
                    return None;
                }
                let (my_class, opp_class) = resolve(rec);
                let my_class = my_class.filter(|c| missing(&rec.my_class) && !c.trim().is_empty());
                let opp_class =
                    opp_class.filter(|c| missing(&rec.opp_class) && !c.trim().is_empty());
                (my_class.is_some() || opp_class.is_some()).then_some((index, my_class, opp_class))
            })
            .collect();
        if updates.is_empty() {
            return Ok(0);
        }
        self.compact()?;
        let backup = append_suffix(
            &self.file,
            &format!(".pre-class-backfill-{}", self.clock.now_ms()),
        );
        copy_exclusive(&self.file, &backup).map_err(|e| FsError::io("backup", &backup, e))?;
        fs::File::options()
            .write(true)
            .open(&backup)
            .and_then(|file| file.sync_all())
            .map_err(|e| FsError::io("sync-backup", &backup, e))?;
        let filled = updates.len();
        let mut records = self.records.clone();
        for (index, my_class, opp_class) in updates {
            let rec = &mut records[index];
            if my_class.is_some() {
                rec.my_class = my_class;
            }
            if opp_class.is_some() {
                rec.opp_class = opp_class;
            }
        }
        let payload = to_json_bytes(&records, Some(1))?;
        self.append_wal(&WalOp::Checkpoint {
            snapshot_hash: records_snapshot_hash(&records),
        })?;
        #[cfg(test)]
        self.fail_compact_at("backfill-checkpoint")?;
        write_file_atomic(&self.file, &payload, AtomicWriteOptions::durable())?;
        // 快照替换是提交点；此前失败不发布内存改动，此后清 WAL 失败也不能把成功回填报成失败。
        self.records = records;
        self.active_keys = None;
        self.bump_revision(None);
        match write_file_atomic(&self.wal_file, b"", AtomicWriteOptions::durable()) {
            Ok(()) => self.wal_ops = 0,
            Err(error) => {
                tracing::warn!("[matches] class backfill committed; WAL cleanup deferred: {error}");
                self.note_issue(
                    StoreIssueKind::PersistFailed,
                    None,
                    None,
                    None,
                    None,
                    Some(error.host_error()),
                );
            }
        }
        Ok(filled)
    }

    /// 按现行口径重判全部战绩的对手原型（活动集 + 归档）；`dry_run` 只计数、不改。
    ///
    /// - `rejudge` 返回 `None` 的记录原样不动，返回 `Some(新字段)` 的整字段替换，其它字段一概不改；
    /// - 归档平时只追加、不改写；这里是一次性迁移，整份原子重写：只重写字段有变化的行，坏行和没变的行
    ///   逐字节保留；之后作废归档缓存与索引；
    /// - 先写归档、再原子压缩快照。中途失败或退出时重跑一遍即可：同一份原型库，判定结果不变。
    ///
    /// 拒写时 `dry_run` 同样报错：调用方按试算结果先写备份包，拒写时备份了也改不成。
    ///
    /// # Errors
    /// 存储拒写（清空还原未完成 / WAL 认不出）、本次没能完整读入活动集
    /// （[`MatchStoreError::SnapshotIncomplete`]）、读归档失败或落盘失败。
    pub fn rejudge_opp_archetypes(
        &mut self,
        mut rejudge: impl FnMut(&MatchRecord) -> Option<Option<MatchOppArchetype>>,
        dry_run: bool,
    ) -> Result<ArchetypeRejudge, MatchStoreError> {
        self.ensure_writable()?;
        if self.snapshot_load_failed {
            return Err(MatchStoreError::SnapshotIncomplete);
        }
        let mut counts = ArchetypeRejudge::default();
        let mut apply = |rec: &mut MatchRecord, counts: &mut ArchetypeRejudge| -> bool {
            let Some(next) = rejudge(rec) else {
                return false;
            };
            counts.judged += 1;
            if rec.opp_archetype == next {
                return false;
            }
            counts.changed += 1;
            if rec.opp_archetype.is_some() && next.is_none() {
                counts.unidentified += 1;
            }
            rec.opp_archetype = next;
            true
        };
        let archive = match crate::fs::read_bytes_with_retry(&self.archive_file) {
            Ok(bytes) => bytes,
            Err(e) if crate::fs::is_not_found_error(&e) => Vec::new(),
            Err(e) => return Err(FsError::io("read", &self.archive_file, e).into()),
        };
        let mut archive_changed = false;
        let mut lines: Vec<Vec<u8>> = Vec::new();
        for raw in archive.split(|b| *b == b'\n') {
            let mut line = raw.to_vec();
            if let Some(mut rec) = parse_match_archive_line(raw) {
                if apply(&mut rec, &mut counts) {
                    line = serde_json::to_vec(&rec).map_err(FsError::json)?;
                    archive_changed = true;
                }
            }
            lines.push(line);
        }
        let mut records = self.records.clone();
        let mut changed_keys = Vec::new();
        for rec in &mut records {
            if apply(rec, &mut counts) {
                changed_keys.push(match_record_key(rec));
            }
        }
        if dry_run || counts.changed == 0 {
            return Ok(counts);
        }
        if archive_changed {
            write_file_atomic(
                &self.archive_file,
                &lines.join(&b'\n'),
                AtomicWriteOptions::durable(),
            )?;
            self.archive_cache = None;
            self.archive_index_cache = None;
            // 索引残留会在下次 archive_index() 时重建
            remove_file_logged(
                &match_archive_index_path(&self.archive_file),
                "[matches] 删除归档索引",
            );
        }
        if !changed_keys.is_empty() {
            let prev = std::mem::replace(&mut self.records, records);
            if let Err(e) = self.compact() {
                self.records = prev;
                return Err(e);
            }
        }
        // 对手原型不进身份载荷：键不变。归档行的改动没有活动集键可报，只能整体重置
        self.sync_active_keys(KeyEdit::Unchanged);
        self.bump_revision((!archive_changed).then_some(changed_keys));
        Ok(counts)
    }

    /// 「对手原型 × 我的卡组」对阵矩阵（WP-4A / PR-02）：范围与筛选同 [`MatchStore::summary`]，
    /// 卡组按牌表指纹合并（同 `byDeckList`）；分桶见 [`crate::archetypes::matrix`]。
    pub fn archetype_matrix(
        &mut self,
        filter: Option<&MatchFilter>,
        include_archived: bool,
        label_of: &dyn Fn(&str) -> Option<crate::archetypes::db::ArchetypeLabel>,
    ) -> crate::archetypes::matrix::ArchetypeMatrix {
        use crate::archetypes::matrix::{build_archetype_matrix, MatrixInput, MATRIX_MAX_DECKS};
        let tz = self.tz;
        let slots = self.scope(include_archived);
        let hits: Vec<Slot> = slots
            .into_iter()
            .filter(|s| {
                let r = self.slot_record(*s);
                hm_core::game_type::archetype_names_apply(
                    r.game_type.as_deref(),
                    r.format_type.as_deref(),
                ) && matches_filter(r, filter, tz)
            })
            .collect();
        // 卡组键先算好（指纹记忆化要可变借用 self，分桶阶段只读借用）
        let mut keys: Vec<String> = Vec::with_capacity(hits.len());
        for slot in &hits {
            let (code, name) = {
                let r = self.slot_record(*slot);
                (
                    r.deck_code.clone().filter(|c| !c.is_empty()),
                    r.deck_name.clone().filter(|n| !n.is_empty()),
                )
            };
            keys.push(match (code, name) {
                (Some(code), _) => self.deck_list_fingerprint_memo(&code).unwrap_or(code),
                (None, Some(name)) => format!("name:{name}"),
                (None, None) => String::new(),
            });
        }
        let inputs: Vec<MatrixInput<'_>> = hits
            .iter()
            .zip(keys.iter())
            .map(|(slot, key)| MatrixInput {
                record: self.slot_record(*slot),
                deck_key: key.as_str(),
            })
            .collect();
        let mut out = build_archetype_matrix(&inputs, label_of, MATRIX_MAX_DECKS);
        out.scope = if include_archived { "all" } else { "active" }.to_string();
        out
    }

    /// 重放命中已有记录：新字段覆盖旧字段，但保留原 `sourceKey`、用户笔记与
    /// `ts` / `durationSec`（后两者原记录缺失时才取重放值，CR-02b；TS `mergeReplayInto`）。完整合并结果无变化才不写 WAL
    /// （重复 catchup 不膨胀日志）；「无变化」不看卡库解析的卡名（[`same_record_ignoring_card_names`]，§14.3 第 4 条选 B）。
    fn merge_replay_into(
        &mut self,
        index: usize,
        clean: &MatchRecord,
    ) -> Result<(), MatchStoreError> {
        let existing = self.records[index].clone();
        let mut merged = clean.clone();
        merged.source_key = existing.source_key.clone();
        // CR-02b：时刻以先落库的那条为准（实时记录的 ts / 时长是墙钟直接算的，
        // 追赶重放只能靠日志时刻折日，错一个时区就会改写正确值）；原记录缺时长才由重放补
        merged.ts = existing.ts;
        if existing.duration_sec > 0 {
            merged.duration_sec = existing.duration_sec;
        }
        if existing.note.is_some() && clean.note.is_none() {
            merged.note = existing.note.clone();
        }
        // WP-4A：重放那份没判出原型（或当时没有原型库）时，保留已有的（含离线回填的）
        if existing.opp_archetype.is_some() && clean.opp_archetype.is_none() {
            merged.opp_archetype = existing.opp_archetype.clone();
        }
        // 重放那份没认出英雄时保留已有的（职业回填靠它）
        if clean.my_hero.is_none() {
            merged.my_hero = existing.my_hero.clone();
        }
        if clean.opp_hero.is_none() {
            merged.opp_hero = existing.opp_hero.clone();
        }
        // 只差卡名语言（含随之而变的牌表顺序）也算相同：不写、已存记录原样保留
        if same_record_ignoring_card_names(&existing, &merged) {
            return Ok(());
        }
        // wp18 S-2：同键重放确有字段不同才会走到这里（相同的上面已返回、不写 WAL）；记下是哪几项（只记字段名）
        tracing::info!(
            "[matches] 同键重放与已存记录不同，覆盖写一行 WAL：{}",
            identity_diff_fields(&existing, &merged).join(",")
        );
        self.append_wal(&WalOp::Append(Box::new(merged.clone())))?;
        self.records[index] = merged;
        // sourceKey 沿用原记录，键通常不变；照样按整条换过同步（新键只是拼一个字符串）
        self.sync_active_keys(KeyEdit::Replaced(index));
        self.bump_revision(Some(vec![
            match_record_key(&existing),
            match_record_key(&self.records[index]),
        ]));
        Ok(())
    }

    /// 追加一帧 WAL（TS `appendWal`）：`"\n" + JSON + "\n"`，写完即 fsync。
    fn append_wal(&mut self, op: &WalOp) -> Result<(), MatchStoreError> {
        use std::io::Write;
        let dir = parent_dir(&self.wal_file);
        fs::create_dir_all(&dir).map_err(|e| FsError::io("mkdir", &dir, e))?;
        let mut handle = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.wal_file)
            .map_err(|e| FsError::io("open", &self.wal_file, e))?;
        // 每帧前置换行：若上次崩溃留下半行，本帧仍会成为独立可恢复 JSON 行。
        let line = format!("\n{}\n", op.to_json());
        handle
            .write_all(line.as_bytes())
            .map_err(|e| FsError::io("write", &self.wal_file, e))?;
        handle
            .sync_all()
            .map_err(|e| FsError::io("fsync", &self.wal_file, e))?;
        self.wal_ops += 1;
        Ok(())
    }

    /// 写操作之后的压缩（IR-C-16）。本次写入已在 WAL 与内存里：压缩失败（磁盘将满——几 KB 的 WAL 行
    /// 写得进、十几 MB 的快照写不进）不影响它的成功返回，改记 `PersistFailed`（`detail` 为 `compact`，
    /// 系统原因进 `error`），并退避 [`MAX_WAL_OPS`] 次写操作再试。旧实现整体返回 `Err`：宿主把已落库的局放进重试队列、
    /// 跳过侧车补录登记，之后每一局都再整份序列化 + 失败写一遍。
    fn compact_after_write(&mut self) {
        match self.compact() {
            Ok(()) => {
                self.next_compact_at = MAX_WAL_OPS;
                let before = self.issue_list.len();
                self.issue_list.retain(|i| {
                    !(i.kind == StoreIssueKind::PersistFailed
                        && i.detail.as_deref() == Some(COMPACT_DETAIL))
                });
                if self.issue_list.len() != before {
                    self.issue_rev += 1;
                }
            }
            Err(error) => {
                tracing::warn!("[matches] 快照压缩失败（本次写入已在 WAL 里，稍后再压）：{error}");
                self.next_compact_at = self.wal_ops.saturating_add(MAX_WAL_OPS);
                self.note_issue(
                    StoreIssueKind::PersistFailed,
                    None,
                    None,
                    None,
                    Some(COMPACT_DETAIL.to_owned()),
                    Some(error.host_error()),
                );
            }
        }
    }

    /// 压缩快照（TS `compact`）。
    ///
    /// # Errors
    /// WAL 追加或原子写失败。
    fn compact(&mut self) -> Result<(), MatchStoreError> {
        if self.ambiguous_wal {
            return Err(MatchStoreError::AmbiguousWal);
        }
        // 快照或 WAL 未能完整读入时只追加 WAL；绝不能用不完整内存覆盖磁盘历史，
        // 也不清空未重放的增量。下次启动读取恢复后会重放本次 WAL 并按正常阈值压缩。
        if self.snapshot_load_failed {
            return Ok(());
        }
        // 正文和规范化摘要来自同一份记录，不能混用原始 JSON 字节摘要。
        let payload = to_json_bytes(&self.records, Some(1))?;
        self.append_wal(&WalOp::Checkpoint {
            snapshot_hash: records_snapshot_hash(&self.records),
        })?;
        #[cfg(test)]
        self.fail_compact_at("checkpoint")?;
        write_file_atomic(&self.file, &payload, AtomicWriteOptions::durable())?;
        #[cfg(test)]
        self.fail_compact_at("snapshot")?;
        let dir = parent_dir(&self.wal_file);
        fs::create_dir_all(&dir).map_err(|e| FsError::io("mkdir", &dir, e))?;
        write_file_atomic(&self.wal_file, b"", AtomicWriteOptions::durable())?;
        self.wal_ops = 0;
        Ok(())
    }

    #[cfg(test)]
    fn fail_compact_at(&self, stage: &str) -> Result<(), MatchStoreError> {
        if self.compact_stop_after == Some(stage) {
            return Err(FsError::io(
                "injected compact failure",
                &self.file,
                std::io::Error::other(stage),
            )
            .into());
        }
        Ok(())
    }

    /* ─────────────────────────── WAL 重放 ─────────────────────────── */

    /// 读 WAL 并逐行解析（开档只读这一遍）。没有 WAL、读失败、有认不出的检查点时返回 `None`：
    /// 读失败与认不出的检查点都置拒写闸门并记 `read-error`，后者原件一字不动。
    fn load_wal(&mut self) -> Option<WalLoad> {
        // CR-31：按字节读、按字节切行；截在多字节字符中间的尾行只算坏行
        let bytes = match fs::read(&self.wal_file) {
            Ok(bytes) => bytes,
            Err(error) => {
                // ENOENT = 首次使用，没有增量；
                // EACCES / EIO / EISDIR 等必须拒压，否则不完整内存会清空 WAL。
                if !is_not_found_error(&error) {
                    self.snapshot_load_failed = true;
                    self.snapshot_unprotected = true;
                    self.note_issue(
                        StoreIssueKind::ReadError,
                        None,
                        None,
                        None,
                        Some("wal".to_owned()),
                        Some(hm_core::err_kind::io_error(&error)),
                    );
                }
                return None;
            }
        };
        let mut load = WalLoad {
            lines: Vec::new(),
            invalid_tail: false,
        };
        for line in split_jsonl_lines(&bytes) {
            let Some(line) = line else {
                load.invalid_tail = true;
                continue;
            };
            if line.trim().is_empty() {
                continue;
            }
            match parse_wal_line(line) {
                WalLine::Op(op) => load.lines.push((line.to_string(), op)),
                // 进程在 append 中途退出时只会留下半行；忽略损坏尾部。
                WalLine::Bad => load.invalid_tail = true,
                WalLine::UnknownCheckpoint => {
                    self.ambiguous_wal = true;
                    self.snapshot_load_failed = true;
                    self.note_issue(
                        StoreIssueKind::ReadError,
                        None,
                        None,
                        None,
                        Some(
                            "wal-recovery: unrecognized checkpoint; writes blocked; restore a verified backup"
                                .to_owned(),
                        ),
                        None,
                    );
                    return None;
                }
            }
        }
        Some(load)
    }

    fn replay_wal(&mut self, wal: WalLoad) {
        let WalLoad {
            lines: parsed,
            invalid_tail,
        } = wal;
        // 只有内容摘要能证明提交边界；从最后一个与快照摘要相同的检查点之后重放。
        let mut snapshot_hash: Option<String> = None;
        let mut checkpoint_index: Option<usize> = None;
        for (i, (_, op)) in parsed.iter().enumerate() {
            if let WalOp::Checkpoint {
                snapshot_hash: line_hash,
            } = op
            {
                let hash =
                    snapshot_hash.get_or_insert_with(|| records_snapshot_hash(&self.records));
                if line_hash == hash {
                    checkpoint_index = Some(i);
                }
            }
        }
        let start = checkpoint_index.map_or(0, |i| i + 1);
        let active = &parsed[start..];
        for (_, op) in active {
            self.apply_wal_op(op);
            if !op.is_checkpoint() {
                self.wal_ops += 1;
            }
        }
        if invalid_tail {
            // 剔掉的行可能是旧版本写的、本版本认不出的记录：先把原 WAL 复制留底（与快照元素级损坏同一套
            // `.corrupt-<ts>` 命名与轮转），再按合法行重写。留底失败就不重写，且本次启动只追加不压缩
            // （压缩同样会清空 WAL），原 WAL 原样留到下次启动再试。
            if let Some(backup) = crate::fs::copy_corrupt(&self.wal_file, &self.clock) {
                tracing::warn!(
                    "[matches] WAL 有无法重放的行，原件已留底为 {}，按合法行重写",
                    base_name(&backup)
                );
                let body = if active.is_empty() {
                    String::new()
                } else {
                    let lines: Vec<&str> = active.iter().map(|(line, _)| line.as_str()).collect();
                    format!("{}\n", lines.join("\n"))
                };
                if let Err(error) = write_file_atomic(
                    &self.wal_file,
                    body.as_bytes(),
                    AtomicWriteOptions::durable(),
                ) {
                    // C3-12：下次启动再试，但要留痕
                    tracing::warn!("[matches] WAL 坏行剔除重写失败（下次启动再试）：{error}");
                }
            } else {
                tracing::warn!(
                    "[matches] WAL 坏行留底失败，本次不重写、只追加不压缩（下次启动再试）"
                );
                self.snapshot_load_failed = true;
            }
        }
        // 超出上限的部分由 open() 的 trim_to_cap 归档后再移除，这里不截断。
    }

    fn apply_wal_op(&mut self, op: &WalOp) {
        match op {
            WalOp::Append(clean) => {
                let clean = clean.as_ref();
                let existing = self.records.iter().position(|r| {
                    match (clean.source_key.as_deref(), r.source_key.as_deref()) {
                        (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => a == b,
                        (None | Some(""), None | Some("")) => same_match_fingerprint(r, clean),
                        _ => false,
                    }
                });
                // IR2-I-09：与实时写入同一套就位规则，重放后的顺序与写入时一致
                match existing {
                    Some(index) => {
                        replace_keeping_ts_order(&mut self.records, index, clean.clone())
                    }
                    None => {
                        insert_by_ts(&mut self.records, clean.clone());
                    }
                }
            }
            WalOp::Note { key, note } => self.apply_note(key, note),
            WalOp::Sidecar {
                key,
                bg_rating,
                rank,
            } => {
                if let Some(index) = self.records.iter().position(|r| record_matches_key(r, key)) {
                    if bg_rating.is_some() && self.records[index].bg_rating.is_none() {
                        self.records[index].bg_rating = *bg_rating;
                    }
                    if rank.is_some() && self.records[index].rank.is_none() {
                        self.records[index].rank = rank.clone();
                    }
                }
            }
            WalOp::Trim(keys) => {
                // 这些记录已进归档；按键移除最旧的一条同键记录，不再重复归档
                for key in keys {
                    if let Some(index) = self
                        .records
                        .iter()
                        .position(|r| match_record_key(r) == *key)
                    {
                        self.records.remove(index);
                    }
                }
            }
            WalOp::Checkpoint { .. } => {}
        }
    }

    fn apply_note(&mut self, key: &str, note: &str) {
        if let Some(index) = self.records.iter().position(|r| record_matches_key(r, key)) {
            self.records[index].note = Some(note.to_string());
        }
    }

    /* ─────────────────────────── 清空 ─────────────────────────── */

    /// 启动时收尾上次中断的 `clear_all`（TS `recoverInterruptedClear`）。
    ///
    /// TD-11：只有**全部还原成功**才删 journal；任一还原失败则记 [`StoreIssueKind::PersistFailed`]
    /// （`detail` 以 `clear-recovery` 开头），并把 journal 改写成只含失败项，下次启动继续重试——
    /// 已还原成功的文件不会再被旧副本覆盖。journal 读不出来（权限 / 占用）同样保留原样、记 issue。
    ///
    /// journal 认不出（非 JSON / 版本或阶段不认识 / 多出的键）：不能据以回滚，改名为 `.corrupt-<ts>`
    /// 留底并记 [`StoreIssueKind::Corrupt`]；它登记的恢复副本原样留给用户找回（C-Q5 甲）。
    /// 改名失败时原件不动、拒写——本会话再清除一次就会覆盖它。
    ///
    /// 每次调用都从「不拒写」起算，拒写与否只看这一次的结论（写入前的重试也走这里）。
    fn recover_interrupted_clear(&mut self) {
        self.recovery_blocked = None;
        let journal_file = match_clear_journal_path(&self.file);
        if !journal_file.exists() {
            return;
        }
        let text = match fs::read_to_string(&journal_file) {
            Ok(text) => text,
            Err(error) => {
                let failures = [format!("journal: read: {error}")];
                // 读不出 journal 就不知道哪些文件待还原：一律拒写，等下次重试（A3-03）
                self.recovery_blocked = Some(failures[0].clone());
                self.note_clear_recovery_issue(&failures);
                return;
            }
        };
        let raw = match serde_json::from_str::<ClearJournal>(&text) {
            Ok(raw) if raw.v == 1 && raw.phase == CLEAR_PHASE_MUTATING => raw,
            // C3-03：已提交的清空只剩清理没做完——删掉残留副本与 journal，绝不回滚；
            // IR-G-03：已回滚完的同理
            Ok(raw)
                if raw.v == 1
                    && (raw.phase == CLEAR_PHASE_COMMITTED
                        || raw.phase == CLEAR_PHASE_ROLLED_BACK) =>
            {
                self.cleanup_committed_clear(&journal_file, &raw.copies());
                return;
            }
            _ => {
                let backup = crate::fs::backup_corrupt(&journal_file, &self.clock);
                tracing::warn!(
                    "[matches] 清空事务日志认不出，不回滚，留底为 {:?}",
                    backup.as_deref().map(base_name)
                );
                if backup.is_none() {
                    self.recovery_blocked = Some("journal: unrecognized; backup failed".into());
                }
                self.note_issue(
                    StoreIssueKind::Corrupt,
                    backup.as_deref().map(base_name),
                    None,
                    None,
                    Some("clear-journal".into()),
                    None,
                );
                return;
            }
        };
        let (left, failures) = rollback_clear(
            &raw,
            &self.file,
            &self.wal_file,
            &self.archive_file,
            self.pending_file.as_deref(),
        );
        self.finish_clear_journal(&journal_file, &raw, &left, &failures);
    }

    /// 还原收尾：无失败则收成终态并清理；有失败改写成只含失败项（改写失败则原 journal 不动）并记 issue。
    ///
    /// A3-03：快照 / WAL / 归档还有没还原的，本会话拒写（[`MatchStore::ensure_writable`]）——
    /// 否则下次重试用清空前副本整份覆盖，会话里新落的局会丢。待重投队列的还原是合并，不必拒写。
    ///
    /// IR-G-03：全部还原成功时，先把 journal 原子改写成 `rolled-back`，再删恢复副本、最后删 journal。
    /// 旧实现只删 journal：删不掉（杀软 / 索引器占着刚写的文件）时 journal 仍是 mutating、副本仍在，
    /// 下次启动再回滚一次，本会话新落的局被清空前副本整份覆盖。journal 改写失败时保留副本并拒写，
    /// 只有落盘后的 journal 已不再指向还原成功的旧副本，才允许本会话写新局。
    fn finish_clear_journal(
        &mut self,
        journal_file: &Path,
        original: &ClearJournal,
        left: &ClearJournal,
        failures: &[String],
    ) {
        if failures.is_empty() {
            if journal_file.exists() {
                let done = ClearJournal {
                    phase: CLEAR_PHASE_ROLLED_BACK.to_string(),
                    ..original.clone()
                };
                if let Err(error) =
                    write_json_atomic(journal_file, &done, Some(1), AtomicWriteOptions::durable())
                {
                    let failures = [format!("journal: mark rolled-back: {error}")];
                    self.recovery_blocked = Some(failures[0].clone());
                    self.note_clear_recovery_issue(&failures);
                    return;
                }
            }
            self.recovery_blocked = None;
            self.cleanup_committed_clear(journal_file, &original.copies());
            return;
        }
        if let Err(error) =
            write_json_atomic(journal_file, left, Some(1), AtomicWriteOptions::durable())
        {
            let mut failures = failures.to_vec();
            failures.push(format!("journal: retain unresolved restores: {error}"));
            self.recovery_blocked = Some(failures.join("; "));
            self.note_clear_recovery_issue(&failures);
            return;
        }
        let blocking = left.snapshot_backup.is_some()
            || left.wal_backup.is_some()
            || left.archive_backup.is_some()
            || left.pending_backup.is_some();
        self.recovery_blocked = blocking.then(|| failures.join("; "));
        self.note_clear_recovery_issue(failures);
    }

    /// 已提交 / 已回滚清空的收尾：删恢复副本、再删 journal；删不掉只记日志（C3-03：journal 已是
    /// committed / rolled-back，下次启动照样只清理不回滚）。
    /// 刚写完的文件常被杀软 / 索引器短暂占住，所以删除带退避重试。
    fn cleanup_committed_clear(&self, journal_file: &Path, copies: &[PathBuf]) {
        #[cfg(test)]
        if self.skip_clear_cleanup_for_test {
            return;
        }
        for extra in copies {
            removal_logged(
                extra,
                "[matches] 删除清空恢复副本",
                remove_file_with_retry(extra),
            );
        }
        removal_logged(
            journal_file,
            "[matches] 删除清空事务日志",
            remove_file_with_retry(journal_file),
        );
    }

    /// 写入前的闸门（A3-03）：清空中断后的还原没做完就先重试；还原成功则从盘上重载后放行，
    /// 否则拒写（上层把这一局放进重试队列，不丢）。重试按 [`RECOVERY_RETRY_MIN`] 节流。
    fn ensure_writable(&mut self) -> Result<(), MatchStoreError> {
        if self.ambiguous_wal {
            return Err(MatchStoreError::AmbiguousWal);
        }
        let Some(reason) = self.recovery_blocked.clone() else {
            return Ok(());
        };
        if self
            .recovery_retry_at
            .is_some_and(|at| at.elapsed() < RECOVERY_RETRY_MIN)
        {
            return Err(MatchStoreError::RecoveryPending(reason));
        }
        self.recovery_retry_at = Some(std::time::Instant::now());
        let noted_before = self.issue_list.clone();
        self.recover_interrupted_clear();
        if let Some(reason) = self.recovery_blocked.clone() {
            return Err(MatchStoreError::RecoveryPending(reason));
        }
        // 这次重试才把认不出的 journal 改名留底：journal 已不在盘上，下面重开读不回这条 Corrupt（留底文件名
        // 在里面），带到重开后的存储上
        let moved_aside: Vec<StoreIssue> = self
            .issue_list
            .iter()
            .filter(|issue| issue.kind == StoreIssueKind::Corrupt && !noted_before.contains(issue))
            .cloned()
            .collect();
        // 还原完成后按盘上的新样子重开；运行中清空也能进入此路径，内容版本不能倒退。
        tracing::warn!("[matches] 清空中断的还原已在运行中完成，按还原后的数据重载");
        let prev_rev = self.issue_rev;
        let content_rev = self.revision;
        *self = Self::open(&self.file.clone(), self.reopen_options());
        for issue in moved_aside {
            self.issue_list.retain(|item| item.kind != issue.kind);
            self.issue_list.push(issue);
        }
        self.issue_rev += prev_rev + 1;
        self.revision = content_rev;
        self.bump_revision(None);
        if self.ambiguous_wal {
            Err(MatchStoreError::AmbiguousWal)
        } else {
            Ok(())
        }
    }

    pub(super) fn clear_recovery_pending(&self) -> bool {
        self.recovery_blocked.is_some()
    }

    #[cfg(test)]
    pub(super) fn mark_snapshot_unprotected_for_test(&mut self) {
        self.snapshot_unprotected = true;
    }

    fn reopen_options(&self) -> MatchStoreOptions {
        MatchStoreOptions {
            pending_file: self.pending_file.clone(),
            clock: self.clock,
            tz: self.tz,
            fingerprint: Some(Arc::clone(&self.fingerprint)),
        }
    }

    fn note_clear_recovery_issue(&mut self, failures: &[String]) {
        tracing::warn!("[matches] 清空中断的还原未完成：{}", failures.join("; "));
        self.note_issue(
            StoreIssueKind::PersistFailed,
            None,
            None,
            None,
            Some("clear-recovery".to_owned()),
            Some(hm_core::err_kind::other(failures.join("; "))),
        );
    }

    /// 清除事务前逐条投影身份，不把归档明细再次收集成全量记录。
    pub(super) fn remember_cleared_matches(
        &self,
        boundary: &mut super::CatchupClearBoundary,
    ) -> Result<(), std::io::Error> {
        for record in &self.records {
            boundary.remember(record);
        }
        read_match_archive_lines_map(&self.archive_file, |line| {
            boundary.remember(&line.record);
        })?;
        Ok(())
    }

    /// 不带清除边界的 [`MatchStore::clear_all_with`]。
    #[cfg(test)]
    pub fn clear_all(&mut self) -> Result<i64, MatchStoreError> {
        self.clear_all_with(ClearOptions::default())
    }

    /// 清空全部对局记录（含 WAL 与归档），连同待重投队列里的清除边界一起提交（见 [`ClearOptions`]），
    /// 返回删除条数（TS `clearAll`）。
    ///
    /// 顺序按「保护先于破坏」（规格 §3.1 / M-01）：
    /// 恢复副本 → journal → 归档清空 → 快照写空 → WAL 写空 → 改内存。
    /// 副本失败即放弃（此时磁盘一字未动），之后任一步失败按 journal 回滚，内存不变。
    /// 用户可见的备份由调用方事先写成标准备份包（[`super::service::MatchService::clear`]）。
    ///
    /// 诊断（`last_clear_*`）先清空再过闸门：闸门拒绝（[`MatchStoreError::RecoveryPending`] /
    /// [`MatchStoreError::AmbiguousWal`] / [`MatchStoreError::Unprotected`]）时 `last_clear_error` 记下本次原因，
    /// 回包不会带着上一次清除的步骤（DATA-01）。
    ///
    /// # Errors
    /// [`MatchStoreError::Unprotected`]（磁盘可能还有没备份的历史）或任一步落盘失败。
    pub fn clear_all_with(&mut self, opts: ClearOptions<'_>) -> Result<i64, MatchStoreError> {
        self.last_clear_steps = Vec::new();
        self.last_clear_error = None;
        let gate = match self.ensure_writable() {
            Ok(()) if self.snapshot_unprotected => Err(MatchStoreError::Unprotected),
            other => other,
        };
        if let Err(error) = gate {
            self.last_clear_error = Some(error.to_string());
            return Err(error);
        }
        let prev = self.records.clone();
        let n = prev.len() as i64;
        let ts = self.clock.now_ms();
        let journal_file = match_clear_journal_path(&self.file);
        let mut journal = ClearJournal {
            v: 1,
            phase: CLEAR_PHASE_MUTATING.to_string(),
            ..ClearJournal::default()
        };
        let mut restore_copies: Vec<PathBuf> = Vec::new();
        match self.clear_all_inner(
            &prev,
            ts,
            opts,
            &journal_file,
            &mut journal,
            &mut restore_copies,
        ) {
            Ok(()) => {
                self.records = Vec::new();
                // M-09：活动集键记忆随活动集一起清空（失败分支内存仍是 prev，记忆照旧对齐、不动）
                self.active_keys = None;
                self.snapshot_load_failed = false;
                self.wal_ops = 0;
                self.next_compact_at = MAX_WAL_OPS;
                self.archive_cache = None;
                self.archive_index_cache = None;
                // 索引残留会在下次 archive_index() 因 size 不符而重建
                remove_file_logged(
                    &match_archive_index_path(&self.archive_file),
                    "[matches] 删除归档索引",
                );
                self.bump_revision(None);
                // inner 已持久化 committed；副本 / journal 删不掉也不能再回滚成功的清空。
                self.cleanup_committed_clear(&journal_file, &restore_copies);
                Ok(n)
            }
            Err(error) => {
                self.last_clear_error = Some(error.to_string());
                let (left, failures) = rollback_clear(
                    &journal,
                    &self.file,
                    &self.wal_file,
                    &self.archive_file,
                    self.pending_file.as_deref(),
                );
                // 磁盘恢复副本已尽量还原；内存仍是 prev
                if let Err(write_error) =
                    write_json_atomic(&self.file, &prev, Some(1), AtomicWriteOptions::durable())
                {
                    tracing::warn!("[matches] 清空失败后回写快照也失败：{write_error}");
                }
                // TD-11：还原有失败项时保留 journal，下次启动由 recover_interrupted_clear 重试
                self.finish_clear_journal(&journal_file, &journal, &left, &failures);
                Err(error)
            }
        }
    }

    fn clear_all_inner(
        &mut self,
        prev: &[MatchRecord],
        ts: i64,
        opts: ClearOptions<'_>,
        journal_file: &Path,
        journal: &mut ClearJournal,
        restore_copies: &mut Vec<PathBuf>,
    ) -> Result<(), MatchStoreError> {
        if self.archive_file.exists() {
            let restore = append_suffix(&self.archive_file, &format!(".clear-restore-{ts}"));
            copy_exclusive(&self.archive_file, &restore)
                .map_err(|e| FsError::io("copy", &self.archive_file, e))?;
            journal.archive_backup = Some(restore.clone());
            restore_copies.push(restore);
        }
        if self.file.exists() || !prev.is_empty() {
            let restore = append_suffix(&self.file, &format!(".clear-restore-{ts}"));
            if self.file.exists() {
                copy_exclusive(&self.file, &restore)
                    .map_err(|e| FsError::io("copy", &self.file, e))?;
            } else {
                write_json_atomic(&restore, &prev, Some(1), AtomicWriteOptions::durable())?;
            }
            journal.snapshot_backup = Some(restore.clone());
            restore_copies.push(restore);
        }
        if self.wal_file.exists() {
            let restore = append_suffix(&self.wal_file, &format!(".clear-restore-{ts}"));
            copy_exclusive(&self.wal_file, &restore)
                .map_err(|e| FsError::io("copy", &self.wal_file, e))?;
            journal.wal_backup = Some(restore.clone());
            restore_copies.push(restore);
        }
        if let Some(pending) = self.pending_file.clone() {
            if pending.exists() {
                let restore = append_suffix(&pending, &format!(".clear-restore-{ts}"));
                copy_exclusive(&pending, &restore).map_err(|e| FsError::io("copy", &pending, e))?;
                journal.pending_backup = Some(restore.clone());
                restore_copies.push(restore);
            }
        }
        write_json_atomic(
            journal_file,
            journal,
            Some(1),
            AtomicWriteOptions::durable(),
        )?;
        self.last_clear_steps.push("journal".to_string());
        if journal.archive_backup.is_some() {
            write_file_atomic(&self.archive_file, b"", AtomicWriteOptions::durable())?;
            self.last_clear_steps.push("archive-clear".to_string());
        }
        write_json_atomic(
            &self.file,
            &Vec::<MatchRecord>::new(),
            Some(1),
            AtomicWriteOptions::durable(),
        )?;
        self.last_clear_steps.push("snapshot".to_string());
        match write_file_atomic(&self.wal_file, b"", AtomicWriteOptions::durable()) {
            Ok(()) => self.last_clear_steps.push("wal".to_string()),
            Err(error) => {
                // 回滚由 clear_all 的 Err 分支统一做（并按结果决定 journal 去留）
                self.last_clear_error = Some(error.to_string());
                return Err(error.into());
            }
        }
        if let Some(pending) = self.pending_file.clone() {
            if pending.exists() {
                let mut empty = json!({ "v": 1, "pending": [], "failed": [] });
                if let Some(boundary) = opts.catchup_cleared_matches {
                    empty["catchupClearedMatches"] = json!(boundary);
                }
                write_json_atomic(&pending, &empty, Some(1), AtomicWriteOptions::durable())?;
                self.last_clear_steps.push("pending".to_string());
            }
        }
        // committed 也属于事务写入：失败交给外层统一回滚，内存此时尚未清空。
        // 写成之前保留 mutating 的 journal，回滚失败后下次启动仍会继续还原。
        let committed = ClearJournal {
            phase: CLEAR_PHASE_COMMITTED.to_string(),
            ..journal.clone()
        };
        #[cfg(test)]
        if self.fail_clear_commit_for_test {
            return Err(FsError::io(
                "write",
                journal_file,
                std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "injected clear commit failure",
                ),
            )
            .into());
        }
        write_json_atomic(
            journal_file,
            &committed,
            Some(1),
            AtomicWriteOptions::durable(),
        )?;
        *journal = committed;
        Ok(())
    }
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// 按 journal 把四个文件从恢复副本写回。
///
/// 返回「仍未还原的项」组成的 journal（成功项已摘掉）与失败原因；失败为空即全部还原。
fn rollback_clear(
    journal: &ClearJournal,
    file: &Path,
    wal_file: &Path,
    archive_file: &Path,
    pending_file: Option<&Path>,
) -> (ClearJournal, Vec<String>) {
    let mut left = ClearJournal {
        v: journal.v,
        phase: journal.phase.clone(),
        ..ClearJournal::default()
    };
    let mut failures = Vec::new();
    let mut restore = |dest: &Path, backup: Option<&PathBuf>, slot: &mut Option<PathBuf>| {
        if let Err(error) = restore_file_from_backup(dest, backup) {
            failures.push(error.to_string());
            *slot = backup.cloned();
        }
    };
    restore(
        file,
        journal.snapshot_backup.as_ref(),
        &mut left.snapshot_backup,
    );
    restore(wal_file, journal.wal_backup.as_ref(), &mut left.wal_backup);
    restore(
        archive_file,
        journal.archive_backup.as_ref(),
        &mut left.archive_backup,
    );
    if let Some(pending) = pending_file {
        // A3-03：待重投队列按合并还原——这一次与下一次重试之间，本会话的 spill 会写进它
        if let Err(error) = merge_pending_from_backup(pending, journal.pending_backup.as_ref()) {
            failures.push(error.to_string());
            left.pending_backup = journal.pending_backup.clone();
        }
    }
    (left, failures)
}

/// 把清空前的待重投队列**并回**当前文件（A3-03）：副本里的条目在前，当前文件里多出来的
/// （本会话 spill 进去的）接在后面；同一条（整条 JSON 相同）只留一份。
/// 仅当前文件不存在时直接还原；读失败或队列形状不明时保留两份文件，不能覆盖尚未确认的待重投记录。
fn merge_pending_from_backup(
    dest: &Path,
    backup: Option<&PathBuf>,
) -> Result<(), ClearRestoreError> {
    let Some(backup) = backup else {
        return Ok(());
    };
    if !backup.exists() {
        return Ok(());
    }
    let name = base_name(dest);
    let saved = crate::fs::read_text_file_with_retry(backup).map_err(|source| {
        ClearRestoreError::ReadBackup {
            file: name.clone(),
            source,
        }
    })?;
    let parse = |text: &str, which: &'static str| {
        let shape = |shape: &'static str| ClearRestoreError::Shape {
            file: name.clone(),
            which,
            shape,
        };
        let value =
            serde_json::from_str::<Value>(text).map_err(|source| ClearRestoreError::Parse {
                file: name.clone(),
                which,
                source,
            })?;
        let Value::Object(map) = value else {
            return Err(shape(" is not a pending queue object"));
        };
        let mut recognized = false;
        for (list, not_array) in [
            ("pending", ".pending is not an array"),
            ("failed", ".failed is not an array"),
        ] {
            match map.get(list) {
                Some(Value::Array(_)) => recognized = true,
                Some(_) => return Err(shape(not_array)),
                None => {}
            }
        }
        if !recognized {
            return Err(shape(" has no pending queues"));
        }
        Ok(map)
    };
    let mut merged = parse(&saved.text, "backup")?;
    let current = match crate::fs::read_text_file_with_retry(dest) {
        Ok(text) => Some(parse(&text.text, "current")?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(source) => {
            return Err(ClearRestoreError::ReadCurrent { file: name, source });
        }
    };
    if let Some(current) = current {
        for list in ["pending", "failed"] {
            let Some(extra) = current.get(list).and_then(Value::as_array) else {
                continue;
            };
            let slot = merged
                .entry(list.to_string())
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Value::Array(rows) = slot {
                for row in extra {
                    if !rows.contains(row) {
                        rows.push(row.clone());
                    }
                }
            }
        }
    }
    write_json_atomic(
        dest,
        &Value::Object(merged),
        Some(1),
        AtomicWriteOptions::durable(),
    )
    .map_err(|source| ClearRestoreError::WriteQueue { file: name, source })
}

/// `MatchSummary` 自身也是一个胜负桶（TS 里 `interface MatchSummary extends MatchSummaryBucket`）。
fn add_summary_result_top(out: &mut MatchSummary, result: &str) {
    out.total += 1;
    match result {
        "WON" => out.w += 1,
        "LOST" => out.l += 1,
        "TIED" => out.tied += 1,
        _ => {}
    }
}

/// 恢复前校验（`fs::backup_verify`）用：这一行在开档读 WAL（[`MatchStore::load_wal`]）时归哪一类——同一个
/// 解析器、同一套三类，认不出的检查点两边都判整份 WAL 不可用。
pub(crate) fn classify_wal_line(line: &str) -> WalLineClass {
    match parse_wal_line(line) {
        WalLine::Op(_) => WalLineClass::Valid,
        WalLine::Bad => WalLineClass::Bad,
        WalLine::UnknownCheckpoint => WalLineClass::UnknownCheckpoint,
    }
}

/// 解析一行 WAL（TS `replayWal` 里那串 if/else）。
fn parse_wal_line(line: &str) -> WalLine {
    let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(line) else {
        return WalLine::Bad;
    };
    if obj.get("op").and_then(Value::as_str) == Some("checkpoint") {
        let hash = obj.get("snapshotHash").and_then(Value::as_str).filter(|h| {
            h.len() == 64
                && h.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        });
        return hash.map_or(WalLine::UnknownCheckpoint, |h| {
            WalLine::Op(WalOp::Checkpoint {
                snapshot_hash: h.to_string(),
            })
        });
    }
    parse_wal_op(&obj).map_or(WalLine::Bad, WalLine::Op)
}

/// 检查点以外的 op；`None` = 坏行。
fn parse_wal_op(obj: &serde_json::Map<String, Value>) -> Option<WalOp> {
    match obj.get("op")?.as_str()? {
        "append" => {
            let rec = sanitize_match_record(obj.get("rec")?)?;
            Some(WalOp::Append(Box::new(rec)))
        }
        "note" => {
            let key = obj
                .get("key")
                .and_then(Value::as_str)
                .filter(|k| !k.is_empty())?;
            let note = obj.get("note")?.as_str()?;
            Some(WalOp::Note {
                key: key.to_string(),
                note: super::record::clip_utf16(note, 100_000),
            })
        }
        "sidecar" => {
            let key = obj
                .get("key")
                .and_then(Value::as_str)
                .filter(|k| !k.is_empty())?;
            let bg_rating = obj
                .get("bgRating")
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite())
                .map(|n| n.floor().clamp(0.0, 30_000.0) as i64);
            let rank = sanitize_match_rank(obj.get("rank"));
            if bg_rating.is_none() && rank.is_none() {
                return None;
            }
            Some(WalOp::Sidecar {
                key: key.to_string(),
                bg_rating,
                rank,
            })
        }
        "trim" => {
            let keys = obj.get("keys")?.as_array()?;
            let mut out = Vec::with_capacity(keys.len());
            for k in keys {
                let s = k.as_str().filter(|s| !s.is_empty())?;
                out.push(s.to_string());
            }
            Some(WalOp::Trim(out))
        }
        _ => None,
    }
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
mod tests {
    use super::*;

    fn rec_json(ts: i64) -> Value {
        json!({
            "ts": ts,
            "sourceKey": format!("m-{ts}"),
            "result": "WON",
            "turns": 8,
            "durationSec": 300,
            "gameType": "GT_RANKED",
            "formatType": "FT_STANDARD",
        })
    }

    fn opts() -> MatchStoreOptions {
        MatchStoreOptions {
            clock: Clock::Fixed(1_700_000_000_000),
            tz: LocalTz::Fixed(0),
            ..MatchStoreOptions::default()
        }
    }

    fn bg_json(ts: i64, game_type: &str, hero: &str, place: i64) -> Value {
        json!({
            "ts": ts,
            "sourceKey": format!("bg-{ts}"),
            "result": "WON",
            "turns": 8,
            "durationSec": 300,
            "gameType": game_type,
            "bgHeroCardId": hero,
            "bgHeroName": hero,
            "bgPlace": place,
        })
    }

    /// B3-10：战绩存原 id（含皮肤），按英雄聚合时归一到基础英雄，同一英雄不因皮肤拆成两桶。
    #[test]
    fn bg_hero_summary_folds_skins_into_base_hero() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
        store
            .append_unique(&bg_json(1, "GT_BATTLEGROUNDS", "TB_BaconShop_HERO_49", 1))
            .expect("写入");
        store
            .append_unique(&bg_json(
                2,
                "GT_BATTLEGROUNDS",
                "TB_BaconShop_HERO_49_SKIN_A",
                5,
            ))
            .expect("写入");
        let summary = store.summary(None, false);
        let keys: Vec<&String> = summary.bg.heroes.keys().collect();
        assert_eq!(keys, vec!["TB_BaconShop_HERO_49"]);
        assert_eq!(summary.bg.heroes["TB_BaconShop_HERO_49"].games, 2);
        assert_eq!(
            store.list()[1].bg_hero_card_id.as_deref(),
            Some("TB_BaconShop_HERO_49_SKIN_A"),
            "战绩保留原 id"
        );
    }

    /// IR-H2-04：战棋局不进分职业 / 对阵职业 / 按时长三个构筑向分项——旧实现全落 `_`（界面「未知」），
    /// 前四按 WON 混进按时长的胜负。战棋桶照常统计；缺职业的构筑局仍记 `_`。
    /// （用户拍板后总场次也不含战棋，见 `summary_totals_months_coin_and_streak_exclude_battlegrounds`。）
    #[test]
    fn summary_class_and_duration_breakdowns_exclude_battlegrounds() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
        let mut ranked = rec_json(1);
        ranked["myClass"] = json!("MAGE");
        ranked["oppClass"] = json!("DRUID");
        store.append_unique(&ranked).expect("构筑");
        store.append_unique(&rec_json(2)).expect("缺职业的构筑局");
        store
            .append_unique(&bg_json(3, "GT_BATTLEGROUNDS", "TB_BaconShop_HERO_49", 2))
            .expect("战棋");
        store
            .append_unique(&bg_json(
                4,
                "GT_BATTLEGROUNDS_DUO",
                "TB_BaconShop_HERO_15",
                1,
            ))
            .expect("Duo");
        let summary = store.summary(None, false);
        assert_eq!(summary.total, 2, "总场次只数两局构筑（战棋拆出总胜负）");
        assert_eq!(summary.by_class.get("MAGE").map(|b| b.total), Some(1));
        assert_eq!(
            summary.by_class.get("_").map(|b| b.total),
            Some(1),
            "「未知」只剩缺职业的构筑局，不再装战棋：{:?}",
            summary.by_class
        );
        assert_eq!(summary.vs_class.get("_").map(|b| b.total), Some(1));
        let by_class_total: i64 = summary.by_class.values().map(|b| b.total).sum();
        let vs_class_total: i64 = summary.vs_class.values().map(|b| b.total).sum();
        let duration_total: i64 = summary.by_duration.values().map(|b| b.total).sum();
        assert_eq!(
            (by_class_total, vs_class_total, duration_total),
            (2, 2, 2),
            "三个分项只数两局构筑"
        );
        assert_eq!(summary.bg.games, 1);
        assert_eq!(summary.bg_duo.as_ref().map(|b| b.games), Some(1));
    }

    /// 计数指纹器（IR2-H-02）：数一共解了几次卡组码。
    #[derive(Debug, Default)]
    struct CountingFingerprint(std::sync::atomic::AtomicUsize);

    impl crate::matches::DeckFingerprint for CountingFingerprint {
        fn fingerprint(&self, deck_code: &str) -> Option<String> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Some(format!("fp:{deck_code}"))
        }
    }

    /// IR2-H-02：卡组库 200 套——一次修订内只建一次整数化投影、每个卡组码只解一次指纹（旧实现每套
    /// 卡组都全扫活动集、逐行克隆卡组码与指纹串）；口径与逐行扫描相同（同名 ∪ 同牌表、按对手职业分桶）。
    /// 落库一局后投影作废、重建一次，已解过的码不再解。
    #[test]
    fn deck_stats_for_many_decks_build_one_index_per_revision() {
        let dir = tempfile::tempdir().expect("临时目录");
        let counter = Arc::new(CountingFingerprint::default());
        let fingerprint: Arc<dyn crate::matches::DeckFingerprint> = counter.clone();
        let mut store = MatchStore::open(
            &dir.path().join("matches.json"),
            MatchStoreOptions {
                fingerprint: Some(fingerprint),
                ..opts()
            },
        );
        for i in 0..2000_i64 {
            let mut r = rec_json(i + 1);
            r["deckCode"] = json!(format!("CODE{}", i % 200));
            r["deckName"] = json!(format!("卡组{}", i % 200));
            r["oppClass"] = json!(if i % 2 == 0 { "MAGE" } else { "DRUID" });
            r["result"] = json!(if i % 3 == 0 { "LOST" } else { "WON" });
            store.append_unique(&r).expect("落库");
        }
        let builds = store.deck_stats_index_builds;
        let decks: Vec<_> = (0..200)
            .map(|d| (format!("CODE{d}"), format!("卡组{d}")))
            .collect();
        let queries: Vec<_> = decks
            .iter()
            .map(|(code, name)| (code.as_str(), Some(name.as_str())))
            .collect();
        let started = std::time::Instant::now();
        let all = store.deck_stats_batch(&queries);
        eprintln!(
            "200 decks / 2000 matches batch cold: {:?}",
            started.elapsed()
        );
        let started = std::time::Instant::now();
        assert_eq!(store.deck_stats_batch(&queries), all);
        eprintln!(
            "200 decks / 2000 matches batch cached: {:?}",
            started.elapsed()
        );
        assert_eq!(all.len(), 200);
        assert_eq!(
            store.deck_stats_index_builds,
            builds + 1,
            "200 套只建一次投影"
        );
        assert_eq!(
            counter.0.load(std::sync::atomic::Ordering::Relaxed),
            200,
            "每个卡组码只解一次指纹"
        );
        assert_eq!(all.iter().map(|s| s.total).sum::<i64>(), 2000);
        // 第 0 套：每隔 200 局命中一次，6 胜 4 负，都对法师
        assert_eq!(
            (all[0].w, all[0].l, all[0].total, all[0].by_name_count),
            (6, 4, 10, 0)
        );
        assert_eq!(all[0].by_opp.get("MAGE").map(|b| b.total), Some(10));
        // 本套对阵的展示行随战绩下发（6 胜 4 负 → 60%、高档）
        let rows = all[0].by_opp_rows.as_deref().unwrap_or_default();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(
            (rows[0].key.as_str(), rows[0].rate, rows[0].rate_tone),
            ("MAGE", 60, hm_core::types::WrTone::High)
        );
        // 总胜率的色阶随战绩下发（TS `fillDeckRecord`：60 → 高档）
        assert_eq!(
            (all[0].rate, all[0].rate_tone),
            (60, Some(hm_core::types::WrTone::High))
        );
        // 同名换了牌表：按名字并进来，计入 by_name_count
        let mut renamed = rec_json(10_000);
        renamed["deckCode"] = json!("CODE_OTHER");
        renamed["deckName"] = json!("卡组1");
        store.append_unique(&renamed).expect("落库");
        let mut batch = store.deck_stats_batch(&[
            ("CODE1", Some("卡组1")),
            ("CODE_OTHER", Some("卡组1")),
            ("CODE1", Some("卡组1")),
        ]);
        let d1 = batch.remove(0);
        assert_eq!((d1.total, d1.by_name_count), (11, 1), "{d1:?}");
        assert_eq!((batch[0].total, batch[0].by_name_count), (11, 10));
        assert_eq!(
            serde_json::to_value(&d1).unwrap(),
            serde_json::to_value(&batch[1]).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&d1).unwrap(),
            serde_json::to_value(store.deck_stats("CODE1", Some("卡组1"))).unwrap()
        );
        assert_eq!(
            store.deck_stats_index_builds,
            builds + 2,
            "落库一局重建一次"
        );
        let _ = store.deck_stats("CODE2", Some("卡组2"));
        assert_eq!(
            store.deck_stats_index_builds,
            builds + 2,
            "同一修订内不再重建"
        );
        assert_eq!(
            counter.0.load(std::sync::atomic::Ordering::Relaxed),
            201,
            "已解过的码不再解，只多了新码"
        );
    }

    /// IR2-I-01：旧版本在「同一次启动先构筑后战棋」时，把上一局构筑的卡组码 / 卡组名写进了战棋记录
    /// （佣兵同理）。盘上格式不动（R2），卡组战绩读时排除这类记录——按牌表、按卡组名两条匹配路都不收。
    #[test]
    fn deck_stats_skip_legacy_deckless_records_carrying_a_deck() {
        const CODE: &str = "AAECAa0GAewHAoYIicMCAA==";
        const NAME: &str = "我的构筑";
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
        let mut ranked = rec_json(1);
        ranked["result"] = json!("LOST");
        ranked["deckCode"] = json!(CODE);
        ranked["deckName"] = json!(NAME);
        store.append_unique(&ranked).expect("构筑负");
        // 三条旧数据：战棋前四 / Duo 第一（都记 WON）、佣兵胜，都带着那副构筑卡组
        let mut solo = bg_json(2, "GT_BATTLEGROUNDS", "TB_BaconShop_HERO_49", 3);
        let mut duo = bg_json(3, "GT_BATTLEGROUNDS_DUO", "TB_BaconShop_HERO_15", 1);
        let mut mercs = rec_json(4);
        mercs["gameType"] = json!("GT_MERCENARIES_PVP");
        for legacy in [&mut solo, &mut duo, &mut mercs] {
            legacy["deckCode"] = json!(CODE);
            legacy["deckName"] = json!(NAME);
            store
                .append_unique(&*legacy)
                .expect("旧版本写下的带卡组记录");
        }

        let by_list = store.deck_stats(CODE, None);
        assert_eq!(
            (by_list.w, by_list.l, by_list.total),
            (0, 1, 1),
            "按牌表只数那局构筑：旧实现 3-1：{by_list:?}"
        );
        let by_name = store.deck_stats(CODE, Some(NAME));
        assert_eq!(
            (by_name.w, by_name.l, by_name.total, by_name.by_name_count),
            (0, 1, 1, 0),
            "同名那条路也不收战棋 / 佣兵：{by_name:?}"
        );
        // 读时过滤，不改盘上记录（R2）
        assert_eq!(
            store
                .records()
                .iter()
                .filter(|r| r.deck_code.as_deref() == Some(CODE))
                .count(),
            4
        );
    }

    /// IR2-C-01：补录的段位（StarLevel 45 = 钻石 6，带量程标记）写进 WAL，重开重放后原样读回；
    /// 旧实现 sanitize 时把 stars 夹到 10（读回「青铜 1」），量程标记也会丢。
    #[test]
    fn sidecar_rank_keeps_star_level_and_scale_across_reopen() {
        let dir = tempfile::tempdir().expect("临时目录");
        let path = dir.path().join("matches.json");
        {
            let mut store = MatchStore::open(&path, opts());
            store.append_unique(&rec_json(1)).expect("天梯");
            let rank = json!({ "league": 5, "stars": 45, "starScale": 50 });
            assert!(store
                .patch_missing_sidecar("source:m-1", None, Some(&rank))
                .expect("补录"));
        }
        let store = MatchStore::open(&path, opts());
        let got = store.records()[0].rank.clone().expect("段位已补");
        assert_eq!(
            (got.league, got.stars, got.star_scale),
            (Some(5), Some(45), Some(50))
        );
    }

    /// IR-H2-04（用户拍板：战棋拆出总胜负）：顶层 w / l / tied / total、月份、先后手与连胜只数非战棋局；
    /// 战棋前四（`result = WON`）既不算胜也不打断构筑连胜，只进 `bg` / `bgDuo`。
    /// 全部局数 = total + bg.games + bgDuo.games；日期范围仍覆盖全部筛选后的记录。
    #[test]
    fn summary_totals_months_coin_and_streak_exclude_battlegrounds() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
        let mut won = rec_json(1);
        won["coinPlay"] = json!("coin");
        store.append_unique(&won).expect("构筑胜");
        let mut lost = rec_json(2);
        lost["result"] = json!("LOST");
        lost["coinPlay"] = json!("play");
        store.append_unique(&lost).expect("构筑负");
        // 两局战棋都是「前四记 WON」，且排在最新：旧实现把它们算成 3-1 / 月份 4 场 / 连胜 2
        let mut solo = bg_json(3, "GT_BATTLEGROUNDS", "TB_BaconShop_HERO_49", 3);
        solo["coinPlay"] = json!("coin");
        store.append_unique(&solo).expect("战棋");
        store
            .append_unique(&bg_json(
                4,
                "GT_BATTLEGROUNDS_DUO",
                "TB_BaconShop_HERO_15",
                1,
            ))
            .expect("Duo");

        let summary = store.summary(None, false);
        assert_eq!(
            (summary.w, summary.l, summary.tied, summary.total),
            (1, 1, 0, 2),
            "总胜负只数构筑"
        );
        let month = summary.months.get("1970-01").expect("有这个月");
        assert_eq!((month.w, month.l, month.total), (1, 1, 2), "月份同口径");
        assert_eq!(summary.months.len(), 1);
        let coin_total: i64 = summary.by_coin.values().map(|b| b.total).sum();
        assert_eq!(coin_total, 2, "先后手只数构筑：{:?}", summary.by_coin);
        let streak = summary.streak.as_ref().expect("最新一局构筑是负");
        assert_eq!(
            (streak.result, streak.count),
            (hm_core::types::StreakResult::Lost, 1),
            "连胜只看构筑局：战棋前四不算连胜"
        );
        let bg_all = summary.bg.games + summary.bg_duo.as_ref().map_or(0, |b| b.games);
        assert_eq!(bg_all, 2, "战棋另进 bg / bgDuo");
        assert_eq!(summary.total + bg_all, 4, "全部局数由三桶相加");
        assert_eq!((summary.first_ts, summary.last_ts), (Some(1), Some(4)));

        // 只看战棋：胜负格为空（0 场、无连胜、无月份），战棋桶照常
        let bg_only = MatchFilter {
            game_type: Some("GT_BATTLEGROUNDS".to_string()),
            ..MatchFilter::default()
        };
        let summary = store.summary(Some(&bg_only), false);
        assert_eq!((summary.w, summary.l, summary.total), (0, 0, 0));
        assert!(summary.months.is_empty(), "只看战棋时没有胜负月份");
        assert!(summary.streak.is_none(), "只看战棋时没有连胜 / 连败");
        assert_eq!(summary.bg.games, 1);
        assert_eq!(summary.bg.top4, 1);
    }

    /// B3-11：Duo（名次 1–4）与单人分桶，前四率 / 场均名次不再混算；Duo 以前二为胜。
    #[test]
    fn bg_summary_keeps_duo_in_its_own_bucket() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
        store
            .append_unique(&bg_json(1, "GT_BATTLEGROUNDS", "TB_BaconShop_HERO_49", 6))
            .expect("写入");
        store
            .append_unique(&bg_json(
                2,
                "GT_BATTLEGROUNDS_DUO",
                "TB_BaconShop_HERO_15",
                2,
            ))
            .expect("写入");
        store
            .append_unique(&bg_json(
                3,
                "GT_BATTLEGROUNDS_DUO",
                "TB_BaconShop_HERO_15",
                4,
            ))
            .expect("写入");
        let summary = store.summary(None, false);
        assert_eq!(summary.bg.games, 1);
        assert_eq!(summary.bg.top4, 0);
        assert_eq!(summary.bg.top2, None);
        assert!(!summary.bg.heroes.contains_key("TB_BaconShop_HERO_15"));
        let duo = summary.bg_duo.expect("Duo 桶");
        assert_eq!(duo.games, 2);
        assert_eq!(duo.top2, Some(1), "Duo 以前二为胜");
        assert_eq!(duo.places, Some(vec![0, 1, 0, 1]));
        assert_eq!(duo.heroes["TB_BaconShop_HERO_15"].games, 2);
        // IR-B-06：Duo 英雄表的前二场次（单人英雄不填）
        assert_eq!(duo.heroes["TB_BaconShop_HERO_15"].top2, Some(1));
        assert_eq!(summary.bg.heroes["TB_BaconShop_HERO_49"].top2, None);
    }

    /// WP-4B（F1-02）：留牌统计与其余汇总同一遍筛选（同一个缓存键）；筛选范围里没有调度记录时缺省。
    #[test]
    fn summary_includes_mulligan_stats_under_the_same_filter() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
        store.append_unique(&rec_json(1)).expect("写入");
        assert!(
            store.summary(None, false).mulligan.is_none(),
            "旧战绩没有调度记录"
        );
        let with_mulligan = |ts: i64, opp: &str, result: &str| {
            json!({
                "ts": ts,
                "sourceKey": format!("mu-{ts}"),
                "result": result,
                "turns": 8,
                "durationSec": 300,
                "gameType": "GT_RANKED",
                "formatType": "FT_STANDARD",
                "deckCode": "CODE",
                "oppClass": opp,
                "mulligan": {
                    "initial": [
                        { "cardId": "A", "name": "甲", "advice": "keep" },
                        { "cardId": "B", "name": "乙" }
                    ],
                    "replaced": [{ "cardId": "B", "name": "乙" }],
                    "final": [{ "cardId": "A", "name": "甲" }, { "cardId": "C", "name": "丙" }],
                    "coin": false
                }
            })
        };
        store
            .append_unique(&with_mulligan(2, "HUNTER", "WON"))
            .expect("写入");
        store
            .append_unique(&with_mulligan(3, "PRIEST", "LOST"))
            .expect("写入");
        let all = store.summary(None, false).mulligan.expect("有留牌统计");
        assert_eq!(all.games, 2);
        let keys: Vec<(String, Option<String>)> = all
            .groups
            .iter()
            .map(|g| (g.deck_key.clone(), g.opp_class.clone()))
            .collect();
        assert_eq!(
            keys,
            vec![
                ("CODE".to_string(), None),
                ("CODE".to_string(), Some("HUNTER".to_string())),
                ("CODE".to_string(), Some("PRIEST".to_string())),
            ]
        );
        let a = all.groups[0]
            .cards
            .iter()
            .find(|c| c.card_id == "A")
            .expect("A");
        assert_eq!(
            (
                a.kept,
                a.kept_wins,
                a.kept_decided,
                a.advice_n,
                a.advice_agree
            ),
            (2, 1, 2, 2, 2)
        );
        let only_hunter = MatchFilter {
            opp_class: Some("HUNTER".to_string()),
            ..MatchFilter::default()
        };
        let hunter = store
            .summary(Some(&only_hunter), false)
            .mulligan
            .expect("筛选后仍有");
        assert_eq!(hunter.games, 1);
        assert!(hunter
            .groups
            .iter()
            .all(|g| g.opp_class.as_deref() != Some("PRIEST")));
    }

    /// IR2-I-09：活动集按对局时刻排序——重试队列晚到的旧局、晚于追赶重投的 spill 局不再排在最新位置；
    /// WAL 重放后顺序不变，旧版本留下的乱序快照开档即按时刻排好。
    #[test]
    fn late_landing_older_match_is_placed_by_ts_and_survives_reopen() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let ts_of = |recs: &[MatchRecord]| recs.iter().map(|r| r.ts).collect::<Vec<i64>>();
        {
            let mut store = MatchStore::open(&file, opts());
            store.append_unique(&rec_json(2000)).expect("写入");
            // 20:00 那局落库失败，20:20 那局先落了；重试成功时它是更早的一局
            store.append_unique(&rec_json(1000)).expect("重试队列晚到");
            assert!(store.append_unique(&rec_json(1500)).expect("spill 重投"));
            store.append_unique(&rec_json(3000)).expect("写入");
            assert_eq!(ts_of(store.records()), vec![1000, 1500, 2000, 3000]);
            let page = store.view_page(10, None, false);
            assert_eq!(page_ts(&page), vec![1000, 1500, 2000, 3000], "分页时间升序");
            let latest = store.view_page(1, None, false);
            assert_eq!(page_ts(&latest), vec![3000], "最新一页是时刻最晚的一局");
            // 游标语义不变：按键定位，取它之前的
            let before = store.view_page_before(10, "source:m-2000", false);
            assert!(!before.reset);
            assert_eq!(page_ts(&before), vec![1000, 1500]);
        }
        // 全靠 WAL 重放：顺序与写入时一致
        let store = MatchStore::open(&file, opts());
        assert_eq!(ts_of(store.records()), vec![1000, 1500, 2000, 3000]);

        // 旧版本按落库先后写下的乱序快照：开档即按时刻稳定排序
        let legacy_dir = tempfile::tempdir().expect("临时目录");
        let legacy = legacy_dir.path().join("matches.json");
        fs::write(
            &legacy,
            serde_json::to_string(&json!([rec_json(3000), rec_json(1000), rec_json(2000)]))
                .expect("json"),
        )
        .expect("写旧快照");
        let mut store = MatchStore::open(&legacy, opts());
        assert_eq!(ts_of(store.records()), vec![1000, 2000, 3000]);
        store.append_unique(&rec_json(1500)).expect("写入");
        assert_eq!(ts_of(store.records()), vec![1000, 1500, 2000, 3000]);
        drop(store);
        let store = MatchStore::open(&legacy, opts());
        assert_eq!(
            ts_of(store.records()),
            vec![1000, 1500, 2000, 3000],
            "乱序快照 + WAL 重放后同样有序"
        );
        // H05：已加载窗口里的晚到旧局必须增量出现；窗口之前的补录留给「更早」。
        let mut store = store;
        let first = store.page_view(MatchListQuery {
            limit: 2,
            ..MatchListQuery::default()
        });
        assert!(first.reset);
        store.append_unique(&rec_json(2500)).expect("窗口内晚到");
        store.append_unique(&rec_json(500)).expect("窗口外晚到");
        let delta = store.page_view(MatchListQuery {
            limit: 2,
            since_revision: Some(first.revision),
            oldest_key: Some("source:m-2000"),
            ..MatchListQuery::default()
        });
        assert!(!delta.reset);
        assert_eq!(
            delta.records.iter().map(|r| r.ts).collect::<Vec<_>>(),
            [2500]
        );
        assert_eq!(delta.total, 6);
        let stale_older = store.page_view(MatchListQuery {
            limit: 2,
            before: Some("source:m-2000"),
            base_revision: Some(first.revision),
            ..MatchListQuery::default()
        });
        assert!(stale_older.reset, "跨版本翻页同包重置，不能拼出缺口");
        let older = store.page_view(MatchListQuery {
            limit: 10,
            before: Some("source:m-2000"),
            base_revision: Some(delta.revision),
            ..MatchListQuery::default()
        });
        assert!(!older.reset);
        assert_eq!(
            older.records.iter().map(|r| r.ts).collect::<Vec<_>>(),
            [500, 1000, 1500]
        );
        for i in 0..=MATCH_CHANGES_MAX {
            store
                .set_note("source:m-3000", &i.to_string())
                .expect("备注变化");
        }
        assert!(
            store
                .page_view(MatchListQuery {
                    limit: 2,
                    since_revision: Some(delta.revision),
                    oldest_key: Some("source:m-2000"),
                    ..MatchListQuery::default()
                })
                .reset,
            "有界日志断档同包重置"
        );
    }

    #[test]
    fn append_then_reopen_replays_wal() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        {
            let mut store = MatchStore::open(&file, opts());
            store.append_unique(&rec_json(1)).expect("写入");
            store.append_unique(&rec_json(2)).expect("写入");
            assert_eq!(store.len(), 2);
        }
        // 没有 compact，快照还不存在，全靠 WAL 重放
        assert!(!file.exists());
        let store = MatchStore::open(&file, opts());
        assert_eq!(store.len(), 2);
        assert_eq!(store.list()[1].ts, 2);
        assert!(store.issues().is_empty());
    }

    #[test]
    fn wal_frames_are_newline_wrapped() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut store = MatchStore::open(&file, opts());
        store.append_unique(&rec_json(1)).expect("写入");
        let text = fs::read_to_string(dir.path().join("matches.json.wal")).expect("读 WAL");
        assert!(text.starts_with('\n'), "每帧前置换行");
        assert!(text.ends_with('\n'));
        assert_eq!(text.lines().filter(|l| !l.trim().is_empty()).count(), 1);
    }

    #[test]
    fn append_unique_is_idempotent_on_same_source_key() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut store = MatchStore::open(&file, opts());
        assert!(store.append_unique(&rec_json(1)).expect("首次"));
        assert!(
            !store.append_unique(&rec_json(1)).expect("重放"),
            "同键第二次不应新增"
        );
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn sorted_pages_cover_active_and_archive_with_stable_ties_and_unknown_durations() {
        use hm_contract::match_sort::MatchSort;
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let rows: Vec<Value> = [
            (1, 999, 1),
            (2, 5, 20),
            (3, 0, 20),
            (4, 5, 4),
            (5, 99, 6),
            (6, 1, 7),
        ]
        .into_iter()
        .map(|(ts, duration, turns)| {
            let mut row = rec_json(ts);
            row["durationSec"] = json!(duration);
            row["turns"] = json!(turns);
            row
        })
        .collect();
        fs::write(
            dir.path().join("matches.archive.jsonl"),
            rows[..3]
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .expect("归档");
        let mut store = MatchStore::open(&file, opts());
        for row in &rows[3..] {
            store.append_unique(row).expect("活动集");
        }
        for (sort, expected) in [
            (MatchSort::Newest, [6, 5, 4, 3, 2, 1]),
            (MatchSort::Oldest, [1, 2, 3, 4, 5, 6]),
            (MatchSort::Longest, [1, 5, 4, 2, 6, 3]),
            (MatchSort::Shortest, [6, 4, 2, 5, 1, 3]),
            (MatchSort::MostTurns, [3, 2, 6, 5, 4, 1]),
            (MatchSort::FewestTurns, [1, 4, 5, 6, 3, 2]),
        ] {
            let mut before: Option<String> = None;
            let mut actual = Vec::new();
            for _ in 0..3 {
                let page = store.page_view(MatchListQuery {
                    sort,
                    limit: 2,
                    include_archived: true,
                    before: before.as_deref(),
                    base_revision: Some(store.revision()),
                    ..MatchListQuery::default()
                });
                assert_eq!(page.total, 6);
                assert_eq!(page.reset, before.is_none());
                before = page.records.first().map(|r| r.record_key.clone());
                actual.extend(page.records.iter().rev().map(|r| r.ts));
            }
            assert_eq!(actual, expected, "{sort:?}");
        }
        let first = store.page_view(MatchListQuery {
            sort: MatchSort::Longest,
            limit: 2,
            include_archived: true,
            ..MatchListQuery::default()
        });
        let mut late = rec_json(7);
        late["durationSec"] = json!(1200);
        store.append_unique(&late).expect("新长局");
        let delta = store.page_view(MatchListQuery {
            sort: MatchSort::Longest,
            limit: 2,
            include_archived: true,
            since_revision: Some(first.revision),
            oldest_key: Some(&first.records[0].record_key),
            ..MatchListQuery::default()
        });
        assert!(!delta.reset);
        assert_eq!(delta.records.iter().map(|r| r.ts).collect::<Vec<_>>(), [7]);
    }

    fn wal_line_count(dir: &Path) -> usize {
        fs::read_to_string(dir.join("matches.json.wal"))
            .expect("读 WAL")
            .lines()
            .filter(|l| !l.trim().is_empty())
            .count()
    }

    /// wp18 S-2（验收 §12.2）：截断写回后按实时口径重读同一局——同键、时刻折到当天（差 7 h）、时长按墙钟
    /// （原记录有时长，以原记录为准），合并结果与已存记录相同：不写 WAL、不升修订号（不广播）、返回「不是新记录」。
    #[test]
    fn same_key_identical_replay_writes_no_wal_line() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut store = MatchStore::open(&file, opts());
        let first = rec_json(1);
        assert!(store.append_unique(&first).expect("首次"));
        assert_eq!(wal_line_count(dir.path()), 1);
        let rev = store.revision();
        let mut replay = first.clone();
        replay["ts"] = json!(1 + 7 * 3_600_000);
        replay["durationSec"] = json!(2);
        assert!(!store.append_unique(&replay).expect("重放"));
        assert_eq!(
            wal_line_count(dir.path()),
            1,
            "合并结果与已存记录相同：不写 WAL"
        );
        assert_eq!(store.revision(), rev, "未变化：不升修订号");
        assert_eq!(store.len(), 1);
        assert_eq!(store.list()[0].ts, 1, "时刻以先落库的为准");
        assert_eq!(store.list()[0].duration_sec, 300);
    }

    /// 同键重放补开局码或身份指纹以外的明细，同样落一行 WAL 并刷新该键；相同补录保持幂等。
    #[test]
    fn same_key_replay_with_new_field_writes_one_wal_line() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let code = "AAECAa0GAewHAoYIicMCAA==";
        {
            let mut store = MatchStore::open(&file, opts());
            let first = rec_json(1);
            assert!(store.append_unique(&first).expect("首次"));
            let rev = store.revision();
            let mut replay = first.clone();
            replay["deckCode"] = json!(code);
            assert!(!store.append_unique(&replay).expect("补字段"));
            assert_eq!(wal_line_count(dir.path()), 2, "字段确有不同：照旧写一行");
            assert!(store.revision() > rev);
            assert_eq!(store.len(), 1);
            assert_eq!(store.list()[0].deck_code.as_deref(), Some(code));
            let rev = store.revision();
            replay["mulligan"] = json!({
                "initial": [{ "cardId": "A", "name": "甲" }],
                "replaced": [],
                "final": [{ "cardId": "A", "name": "甲" }],
                "coin": false
            });
            replay["myHero"] = json!("HERO_08");
            assert!(
                same_match_fingerprint(
                    &store.records()[0],
                    &sanitize_match_record(&replay).expect("补录")
                ),
                "这些明细不属于身份指纹，但必须持久化"
            );
            assert!(!store.append_unique(&replay).expect("补齐明细"));
            assert_eq!(wal_line_count(dir.path()), 3);
            let delta = store.page_view(MatchListQuery {
                limit: 200,
                since_revision: Some(rev),
                oldest_key: Some("source:m-1"),
                ..MatchListQuery::default()
            });
            assert!(!delta.reset);
            assert!(delta.revision > rev);
            assert_eq!(delta.removed_keys, ["source:m-1"]);
            assert_eq!(delta.records[0].record_key, "source:m-1");
            assert!(!store.append_unique(&replay).expect("重复补录"));
            assert_eq!(store.revision(), delta.revision);
            assert_eq!(wal_line_count(dir.path()), 3, "完整内容相同才跳过写入");
        }
        let store = MatchStore::open(&file, opts());
        assert_eq!(store.len(), 1);
        assert_eq!(store.list()[0].deck_code.as_deref(), Some(code));
        assert!(store.records()[0].mulligan.is_some());
        assert_eq!(store.records()[0].my_hero.as_deref(), Some("HERO_08"));
    }

    /// wp18 S-2 诊断：只差卡名（卡库语言前后不同，牌与张数相同、排序随名字变）记 `*.name`；真不同的字段记字段名。
    #[test]
    fn identity_diff_fields_tells_locale_only_name_changes_apart() {
        let card = |id: &str, name: &str, count: i64| hm_core::types::MatchPlayedCard {
            card_id: id.to_string(),
            name: name.to_string(),
            count,
        };
        let play = |id: &str, name: &str| hm_core::types::MatchTimelinePlay {
            turn: 1,
            side: hm_core::types::MatchSide::Me,
            card_id: id.to_string(),
            name: name.to_string(),
        };
        let mut zh = sanitize_match_record(&rec_json(1)).expect("记录");
        zh.my_played = Some(vec![
            card("VAC_409", "鹦鹉乐园", 1),
            card("TOY_714", "飞速离架", 1),
        ]);
        zh.timeline = Some(vec![play("VAC_409", "鹦鹉乐园")]);
        let mut en = zh.clone();
        en.my_played = Some(vec![
            card("TOY_714", "Fly Off the Shelves", 1),
            card("VAC_409", "Parrot Sanctuary", 1),
        ]);
        en.timeline = Some(vec![play("VAC_409", "Parrot Sanctuary")]);
        assert_eq!(
            identity_diff_fields(&zh, &en),
            ["myPlayed.name", "timeline.name"]
        );
        assert!(
            !same_match_fingerprint(&zh, &en),
            "现行指纹含卡名：语言不同即判不同"
        );
        en.deck_code = Some("AAEB".to_string());
        en.my_played = Some(vec![card("VAC_409", "Parrot Sanctuary", 2)]);
        assert_eq!(
            identity_diff_fields(&zh, &en),
            ["deckCode", "myPlayed", "timeline.name"]
        );
        assert!(identity_diff_fields(&zh, &zh).is_empty());
    }

    /// 第十四轮裁定（§14.3 第 4 条选 B）的比较规则本身：卡库解析的展示名（牌表 / timeline / 调度记录的卡名、
    /// 战棋英雄名、上次战斗阵容的随从名）不算差异，牌表不比顺序；牌 ID、张数、timeline 顺序 / 回合、调度的
    /// 云端建议、用户文本、英雄 ID 任一不同都算。
    #[test]
    fn same_record_ignoring_card_names_compares_ids_and_counts_only() {
        use hm_core::types::{
            MatchBgCombat, MatchBgCombatMinion, MatchMulligan, MatchMulliganCard, MatchPlayedCard,
            MatchSide, MatchTimelinePlay, MulliganAdvice,
        };
        let card = |id: &str, name: &str, count: i64| MatchPlayedCard {
            card_id: id.to_string(),
            name: name.to_string(),
            count,
        };
        let play = |turn: i64, side: MatchSide, id: &str, name: &str| MatchTimelinePlay {
            turn,
            side,
            card_id: id.to_string(),
            name: name.to_string(),
        };
        let mull = |id: &str, name: &str| MatchMulliganCard {
            card_id: id.to_string(),
            name: name.to_string(),
            advice: None,
        };
        let minion = |name: &str| MatchBgCombatMinion {
            card_id: "BG_X".to_string(),
            name: Some(name.to_string()),
            atk: 2,
            health: 3,
            ..MatchBgCombatMinion::default()
        };
        let mut zh = sanitize_match_record(&rec_json(1)).expect("记录");
        zh.my_played = Some(vec![
            card("VAC_409", "鹦鹉乐园", 1),
            card("TOY_714", "飞速离架", 1),
        ]);
        zh.opp_played = Some(vec![card("CS2_029", "火球术", 2)]);
        zh.timeline = Some(vec![
            play(1, MatchSide::Me, "VAC_409", "鹦鹉乐园"),
            play(2, MatchSide::Opp, "CS2_029", "火球术"),
        ]);
        zh.mulligan = Some(MatchMulligan {
            initial: vec![mull("VAC_409", "鹦鹉乐园"), mull("TOY_714", "飞速离架")],
            replaced: vec![mull("TOY_714", "飞速离架")],
            final_hand: vec![mull("VAC_409", "鹦鹉乐园"), mull("CS2_029", "火球术")],
            coin: false,
        });
        zh.bg_hero_card_id = Some("TB_BaconShop_HERO_49".to_string());
        zh.bg_hero_name = Some("雷诺·杰克逊".to_string());
        zh.bg_last_combat = Some(MatchBgCombat {
            mine: vec![minion("随从")],
            opp: vec![minion("对面随从")],
            ..MatchBgCombat::default()
        });
        let mut en = zh.clone();
        // 同张数同费用的两张按卡名排序：换了语言先后也换
        en.my_played = Some(vec![
            card("TOY_714", "Fly Off the Shelves", 1),
            card("VAC_409", "Parrot Sanctuary", 1),
        ]);
        en.opp_played = Some(vec![card("CS2_029", "Fireball", 2)]);
        en.timeline = Some(vec![
            play(1, MatchSide::Me, "VAC_409", "Parrot Sanctuary"),
            play(2, MatchSide::Opp, "CS2_029", "Fireball"),
        ]);
        en.mulligan = Some(MatchMulligan {
            initial: vec![
                mull("VAC_409", "Parrot Sanctuary"),
                mull("TOY_714", "Fly Off the Shelves"),
            ],
            replaced: vec![mull("TOY_714", "Fly Off the Shelves")],
            final_hand: vec![
                mull("VAC_409", "Parrot Sanctuary"),
                mull("CS2_029", "Fireball"),
            ],
            coin: false,
        });
        en.bg_hero_name = Some("Reno Jackson".to_string());
        en.bg_last_combat = Some(MatchBgCombat {
            mine: vec![minion("Minion")],
            opp: vec![minion("Their minion")],
            ..MatchBgCombat::default()
        });
        assert_ne!(zh, en, "整条 == 的旧口径判它们不同");
        assert!(same_record_ignoring_card_names(&zh, &en));
        assert!(same_record_ignoring_card_names(&en, &zh), "对称");
        assert!(same_record_ignoring_card_names(&zh, &zh));
        assert!(
            !same_match_fingerprint(&zh, &en),
            "身份指纹（legacy 键 / 碰撞键）不在本裁定范围内，仍含卡名"
        );

        // 下面每一处改动都该算差异
        let differs = |mutate: &dyn Fn(&mut MatchRecord), what: &str| {
            let mut other = en.clone();
            mutate(&mut other);
            assert!(
                !same_record_ignoring_card_names(&zh, &other),
                "{what} 不同应判不同"
            );
        };
        differs(
            &|r| r.my_played.as_mut().expect("牌表")[0].count = 2,
            "牌表张数",
        );
        differs(
            &|r| r.opp_played.as_mut().expect("牌表")[0].card_id = "EX1_001".to_string(),
            "牌表牌 ID",
        );
        differs(
            &|r| r.my_played.as_mut().expect("牌表").truncate(1),
            "牌表少一张",
        );
        differs(&|r| r.opp_played = None, "牌表缺省与有值");
        differs(&|r| r.opp_played = Some(Vec::new()), "牌表空表与有值");
        differs(
            &|r| r.timeline.as_mut().expect("timeline").swap(0, 1),
            "timeline 顺序",
        );
        differs(
            &|r| r.timeline.as_mut().expect("timeline")[0].turn = 2,
            "timeline 回合",
        );
        differs(
            &|r| r.timeline.as_mut().expect("timeline")[0].side = MatchSide::Opp,
            "timeline 方位",
        );
        differs(&|r| r.timeline = None, "timeline 缺省与有值");
        differs(
            &|r| r.mulligan.as_mut().expect("调度").initial[0].card_id = "EX1_001".to_string(),
            "调度牌 ID",
        );
        differs(
            &|r| r.mulligan.as_mut().expect("调度").initial[0].advice = Some(MulliganAdvice::Keep),
            "调度云端建议",
        );
        differs(
            &|r| r.mulligan.as_mut().expect("调度").coin = true,
            "调度后手",
        );
        differs(
            &|r| r.bg_hero_card_id = Some("TB_BaconShop_HERO_01".to_string()),
            "战棋英雄 ID",
        );
        differs(
            &|r| r.bg_last_combat.as_mut().expect("阵容").mine[0].atk = 9,
            "阵容身材",
        );
        differs(
            &|r| r.deck_name = Some("我的卡组".to_string()),
            "卡组名（用户文本）",
        );
        differs(&|r| r.note = Some("笔记".to_string()), "笔记（用户文本）");
        differs(
            &|r| r.opp_name = Some("对手#1234".to_string()),
            "对手名（用户文本）",
        );
        differs(&|r| r.result = "LOST".to_string(), "胜负");
    }

    /// 同一局在某种卡库语言下落库的样子：牌表 / timeline / 调度记录都带该语言的卡名（wp18 S-2 证据包里
    /// 中英来回的就是这类名字）。牌表顺序也随语言变——落库按「张数 → 费用 → 卡名」排，这两张同张数同费用，
    /// 中文 鹦鹉乐园 排前、英文 Fly Off the Shelves 排前。
    fn localized_rec_json(ts: i64, english: bool) -> Value {
        let name = |id: &str| match (id, english) {
            ("VAC_409", false) => "鹦鹉乐园",
            ("VAC_409", true) => "Parrot Sanctuary",
            ("TOY_714", false) => "飞速离架",
            ("TOY_714", true) => "Fly Off the Shelves",
            ("CS2_029", false) => "火球术",
            ("CS2_029", true) => "Fireball",
            _ => "?",
        };
        let card = |id: &str, count: i64| json!({ "cardId": id, "name": name(id), "count": count });
        let play = |turn: i64, side: &str, id: &str| json!({ "turn": turn, "side": side, "cardId": id, "name": name(id) });
        let mull = |id: &str| json!({ "cardId": id, "name": name(id) });
        let mut rec = rec_json(ts);
        rec["myPlayed"] = if english {
            json!([card("TOY_714", 1), card("VAC_409", 1)])
        } else {
            json!([card("VAC_409", 1), card("TOY_714", 1)])
        };
        rec["oppPlayed"] = json!([card("CS2_029", 2)]);
        rec["timeline"] = json!([
            play(1, "me", "VAC_409"),
            play(2, "opp", "CS2_029"),
            play(3, "me", "TOY_714"),
        ]);
        rec["mulligan"] = json!({
            "initial": [mull("VAC_409"), mull("TOY_714")],
            "replaced": [mull("TOY_714")],
            "final": [mull("VAC_409"), mull("CS2_029")],
            "coin": false,
        });
        rec
    }

    /// 第十四轮裁定（真机验收执行记录 §14.3 第 4 条选 B，§12.2）：同一局换了卡库语言再重放——牌表 / timeline /
    /// 调度记录只差卡名（同张数同费用的牌表顺序也随名字变），判同一条：不写 WAL（字节数都不变）、不升修订号、
    /// 已存记录原样保留。
    #[test]
    fn same_key_replay_differing_only_in_card_name_language_writes_no_wal_line() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let wal = dir.path().join("matches.json.wal");
        let mut store = MatchStore::open(&file, opts());
        let zh = localized_rec_json(1, false);
        assert!(store.append_unique(&zh).expect("首次"));
        let stored = store.records()[0].clone();
        assert_eq!(stored.my_played.as_ref().map(Vec::len), Some(2));
        assert!(stored.mulligan.is_some());
        let wal_bytes = fs::metadata(&wal).expect("WAL").len();
        let rev = store.revision();
        let en = localized_rec_json(1, true);
        assert_ne!(
            sanitize_match_record(&en).expect("记录"),
            stored,
            "两份确实不是逐字节相同：卡名与牌表顺序不同"
        );
        assert!(!store.append_unique(&en).expect("英文重放"));
        assert_eq!(wal_line_count(dir.path()), 1, "只差卡名语言：不写 WAL");
        assert_eq!(
            fs::metadata(&wal).expect("WAL").len(),
            wal_bytes,
            "WAL 一个字节都不多"
        );
        assert_eq!(store.revision(), rev, "未变化：不升修订号（不广播）");
        assert_eq!(store.len(), 1);
        assert_eq!(
            store.records()[0],
            stored,
            "已存记录原样保留（含先落库那种语言的卡名与顺序）"
        );
        // 切回中文再重放同样不写
        assert!(!store.append_unique(&zh).expect("中文重放"));
        assert_eq!(wal_line_count(dir.path()), 1);
        assert_eq!(store.revision(), rev);
    }

    /// 回归：同键重放的牌表张数或牌 ID 确有不同（不只是卡名）——照旧合并、写一行 WAL、升修订号。
    #[test]
    fn same_key_replay_with_changed_card_count_or_id_still_writes_wal_line() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut store = MatchStore::open(&file, opts());
        assert!(store
            .append_unique(&localized_rec_json(1, false))
            .expect("首次"));
        let rev = store.revision();
        // 张数不同（卡名顺便换成英文：差异里只有张数该算数）
        let mut more = localized_rec_json(1, true);
        more["myPlayed"][0]["count"] = json!(2);
        assert!(!store.append_unique(&more).expect("张数变了"));
        assert_eq!(wal_line_count(dir.path()), 2, "张数确有不同：写一行");
        assert!(store.revision() > rev);
        assert_eq!(store.len(), 1);
        let played = store.records()[0].my_played.clone().expect("牌表");
        assert_eq!(
            played
                .iter()
                .find(|c| c.card_id == "TOY_714")
                .map(|c| c.count),
            Some(2)
        );
        // 牌 ID 不同
        let rev = store.revision();
        let mut other = more.clone();
        other["timeline"][0]["cardId"] = json!("EX1_001");
        assert!(!store.append_unique(&other).expect("牌 ID 变了"));
        assert_eq!(wal_line_count(dir.path()), 3, "牌 ID 确有不同：写一行");
        assert!(store.revision() > rev);
        assert_eq!(
            store.records()[0]
                .timeline
                .as_ref()
                .map(|t| t[0].card_id.as_str()),
            Some("EX1_001")
        );
        // 相同内容再重放：幂等
        assert!(!store.append_unique(&other).expect("重复重放"));
        assert_eq!(wal_line_count(dir.path()), 3);
    }

    /// 回归：同键重放除卡名外还有别的字段不同（卡组名是用户文本、先后手）——照旧覆盖写一行 WAL，
    /// 覆盖后的记录是重放那份（含它那种语言的卡名）。胜负 / 回合数不在此列：它们进 `same_stable_source_match`，
    /// 不同就不算同一局，走碰撞键另记一条，到不了合并。
    #[test]
    fn same_key_replay_with_non_name_difference_still_writes_wal_line() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut store = MatchStore::open(&file, opts());
        assert!(store
            .append_unique(&localized_rec_json(1, false))
            .expect("首次"));
        let rev = store.revision();
        let mut named = localized_rec_json(1, true);
        named["deckName"] = json!("我的卡组");
        assert!(!store.append_unique(&named).expect("卡组名变了"));
        assert_eq!(
            wal_line_count(dir.path()),
            2,
            "卡组名是用户文本：算差异，写一行"
        );
        assert!(store.revision() > rev);
        assert_eq!(store.len(), 1);
        let rec = &store.records()[0];
        assert_eq!(rec.deck_name.as_deref(), Some("我的卡组"));
        assert_eq!(
            rec.timeline.as_ref().map(|t| t[0].name.as_str()),
            Some("Parrot Sanctuary"),
            "覆盖写入的是重放那份，卡名随它"
        );
        let rev = store.revision();
        let mut coin = named.clone();
        coin["coinPlay"] = json!("coin");
        assert!(!store.append_unique(&coin).expect("先后手变了"));
        assert_eq!(wal_line_count(dir.path()), 3);
        assert!(store.revision() > rev);
        assert_eq!(
            store.records()[0].coin_play,
            Some(hm_core::types::CoinPlay::Coin)
        );
    }

    #[test]
    fn set_note_survives_reopen_and_keeps_note_on_replay() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        {
            let mut store = MatchStore::open(&file, opts());
            store.append_unique(&rec_json(1)).expect("写入");
            assert!(store.set_note("source:m-1", "笔记").expect("改笔记"));
            let filter = MatchFilter {
                note: Some("笔记".to_owned()),
                ..MatchFilter::default()
            };
            let first = store.page_view(MatchListQuery {
                limit: 200,
                filter: Some(&filter),
                ..MatchListQuery::default()
            });
            store.append_unique(&rec_json(2)).expect("另一局");
            store.set_note("source:m-2", "笔记").expect("进入筛选");
            let delta = store.page_view(MatchListQuery {
                limit: 200,
                filter: Some(&filter),
                since_revision: Some(first.revision),
                oldest_key: Some("source:m-1"),
                ..MatchListQuery::default()
            });
            assert!(!delta.reset);
            assert_eq!(delta.records[0].record_key, "source:m-2");
            store.set_note("source:m-2", "别的内容").expect("离开筛选");
            let removed = store.page_view(MatchListQuery {
                limit: 200,
                filter: Some(&filter),
                since_revision: Some(delta.revision),
                oldest_key: Some("source:m-1"),
                ..MatchListQuery::default()
            });
            assert!(!removed.reset);
            assert!(removed.records.is_empty());
            assert_eq!(removed.removed_keys, ["source:m-2"]);
            // 重放同一局不得抹掉笔记
            assert!(!store.append_unique(&rec_json(1)).expect("重放"));
            assert_eq!(store.list()[0].note.as_deref(), Some("笔记"));
        }
        let store = MatchStore::open(&file, opts());
        assert_eq!(store.list()[0].note.as_deref(), Some("笔记"));
    }

    #[test]
    fn checkpoint_skips_replayed_prefix() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        {
            let mut store = MatchStore::open(&file, opts());
            for i in 1..=101 {
                store.append_unique(&rec_json(i)).expect("写入");
            }
            // 第 100 帧触发 compact：快照落地、WAL 清空后又写了第 101 条
            assert_eq!(store.len(), 101);
        }
        let text = fs::read_to_string(dir.path().join("matches.json.wal")).expect("读 WAL");
        assert_eq!(
            text.lines().filter(|l| !l.trim().is_empty()).count(),
            1,
            "compact 后 WAL 只剩 compact 之后那一帧"
        );
        let store = MatchStore::open(&file, opts());
        assert_eq!(store.len(), 101, "快照 + 残余 WAL 必须恰好还原");
    }

    #[test]
    fn equal_length_note_survives_interrupted_compact() {
        for stage in ["checkpoint", "snapshot"] {
            let dir = tempfile::tempdir().expect("临时目录");
            let file = dir.path().join("matches.json");
            let mut store = MatchStore::open(&file, opts());
            let mut record = rec_json(1);
            record["note"] = json!("aaaa");
            record["myHero"] = json!("HERO_01");
            store.append_unique(&record).expect("写入");
            store.compact().expect("旧快照");
            let old_bytes = fs::metadata(&file).expect("快照").len();
            store.set_note("source:m-1", "bbbb").expect("笔记 WAL");
            assert_eq!(
                to_json_bytes(&store.records, Some(1)).unwrap().len() as u64,
                old_bytes
            );
            store.compact_stop_after = Some(stage);
            assert!(store.compact().is_err());
            drop(store);
            for _ in 0..2 {
                let restored = MatchStore::open(&file, opts());
                assert_eq!(restored.list()[0].note.as_deref(), Some("bbbb"), "{stage}");
                assert_eq!(restored.list()[0].my_hero.as_deref(), Some("HERO_01"));
                assert_eq!(restored.len(), 1);
            }
        }
    }

    /// CR-03 / TD-E-128（U-5）：`checkpoint` 行不是合法的 v1 `snapshotHash`（旧 v2、哈希坏、缺哈希）就判不出
    /// 提交边界——后面跟着匹配的 v1 检查点也一样：整份 WAL 不重放、不重写，快照与 WAL 原件不动、不另存副本，
    /// 拒绝一切写入并记 `wal-recovery`。换上核验过的 WAL（这里直接移走）之后照常写。
    #[test]
    fn unrecognized_checkpoint_blocks_writes_and_leaves_originals_untouched() {
        let unknown = [
            json!({ "op": "checkpoint", "v": 2, "count": 1, "bytes": 1 }),
            json!({ "op": "checkpoint", "snapshotHash": "not-a-hash" }),
            json!({ "op": "checkpoint" }),
        ];
        for (line, strong_after) in unknown.iter().flat_map(|l| [(l, false), (l, true)]) {
            for source_key in [true, false] {
                let label = format!("{line} strong={strong_after} sourceKey={source_key}");
                let dir = tempfile::tempdir().expect("临时目录");
                let file = dir.path().join("matches.json");
                let mut record = rec_json(1);
                if !source_key {
                    record.as_object_mut().expect("对象").remove("sourceKey");
                }
                record["note"] = json!("aaaa");
                let records = vec![sanitize_match_record(&record).expect("清洗")];
                fs::write(&file, to_json_bytes(&records, Some(1)).expect("json")).expect("快照");
                let key = match_record_key(&records[0]);
                let mut body = format!(
                    "\n{}\n",
                    json!({ "op": "note", "key": key, "note": "bbbb" })
                );
                body.push_str(&format!("\n{line}\n"));
                if strong_after {
                    let strong = json!({
                        "op": "checkpoint",
                        "snapshotHash": records_snapshot_hash(&records),
                    });
                    body.push_str(&format!("\n{strong}\n"));
                }
                body.push_str(&format!(
                    "\n{}\n\n{{broken",
                    json!({ "op": "append", "rec": rec_json(2) })
                ));
                let wal_file = dir.path().join("matches.json.wal");
                fs::write(&wal_file, &body).expect("WAL");
                let snapshot = fs::read(&file).expect("快照");
                for _ in 0..2 {
                    let mut reopened = MatchStore::open(&file, opts());
                    assert_eq!(reopened.len(), 1, "{label}：不重放");
                    assert_eq!(reopened.records[0].note.as_deref(), Some("aaaa"), "{label}");
                    assert!(
                        reopened
                            .issues()
                            .iter()
                            .any(|i| i.kind == StoreIssueKind::ReadError
                                && i.detail
                                    .as_deref()
                                    .is_some_and(|d| d.starts_with("wal-recovery:"))),
                        "{label}：{:?}",
                        reopened.issues()
                    );
                    assert!(
                        matches!(
                            reopened.append_unique(&rec_json(3)),
                            Err(MatchStoreError::AmbiguousWal)
                        ),
                        "{label}"
                    );
                    assert!(
                        matches!(
                            reopened.set_note(&key, "cccc"),
                            Err(MatchStoreError::AmbiguousWal)
                        ),
                        "{label}"
                    );
                    assert!(
                        matches!(reopened.clear_all(), Err(MatchStoreError::AmbiguousWal)),
                        "{label}"
                    );
                    assert_eq!(fs::read(&file).expect("快照"), snapshot, "{label}");
                    assert_eq!(fs::read_to_string(&wal_file).expect("WAL"), body, "{label}");
                }
                let names: Vec<String> = fs::read_dir(dir.path())
                    .expect("readdir")
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .collect();
                assert_eq!(names.len(), 2, "{label}：不另存副本 {names:?}");
                fs::remove_file(&wal_file).expect("移走 WAL");
                let mut restored = MatchStore::open(&file, opts());
                restored
                    .append_unique(&rec_json(3))
                    .unwrap_or_else(|e| panic!("{label}：换掉 WAL 之后照常写：{e}"));
            }
        }
    }

    /// CR-02 / TD-E-128（U-5）：旧笔记行 `{"op":"note","ts":…}`（没有 key）按坏行丢弃、WAL 按合法行重写；
    /// 同一份 WAL 里今天写出的行（v1 检查点 / append / 带 key 的 note / sidecar）照常重放，不判整份损坏。
    /// 重写前原 WAL 原样留底为 `matches.json.wal.corrupt-<ts>`（丢掉的旧行还能找回）；重写后再开不再另留。
    #[test]
    fn legacy_note_by_ts_line_is_dropped_without_failing_current_lines() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut keyless = rec_json(1);
        keyless.as_object_mut().expect("对象").remove("sourceKey");
        let snapshot = vec![sanitize_match_record(&keyless).expect("清洗")];
        fs::write(&file, to_json_bytes(&snapshot, Some(1)).expect("json")).expect("写快照");
        let wal = dir.path().join("matches.json.wal");
        let lines = [
            json!({ "op": "checkpoint", "snapshotHash": records_snapshot_hash(&snapshot) }),
            json!({ "op": "note", "ts": 1, "note": "旧笔记" }),
            json!({ "op": "append", "rec": rec_json(100_000) }),
            json!({ "op": "note", "key": "source:m-100000", "note": "新笔记" }),
            json!({ "op": "sidecar", "key": "source:m-100000", "bgRating": 7200 }),
        ];
        let body: String = lines.iter().map(|l| format!("\n{l}\n")).collect();
        fs::write(&wal, &body).expect("写 WAL");
        let store = MatchStore::open(&file, opts());
        assert!(!store.ambiguous_wal && !store.snapshot_load_failed);
        assert!(store.issues().is_empty(), "{:?}", store.issues());
        assert_eq!(store.len(), 2);
        assert_eq!(store.records[0].note, None, "旧笔记行不再生效");
        assert_eq!(store.records[1].note.as_deref(), Some("新笔记"));
        assert_eq!(store.records[1].bg_rating, Some(7200));
        let healed = fs::read_to_string(&wal).expect("读回");
        assert!(!healed.contains("旧笔记"), "{healed}");
        assert_eq!(
            healed.lines().filter(|l| !l.trim().is_empty()).count(),
            3,
            "{healed}"
        );
        let kept = dir.path().join("matches.json.wal.corrupt-1700000000000");
        assert_eq!(
            fs::read_to_string(&kept).expect("重写前留底"),
            body,
            "留底是重写前的原 WAL"
        );
        drop(store);
        let reopened = MatchStore::open(&file, opts());
        assert_eq!(reopened.len(), 2);
        let corrupt_copies = fs::read_dir(dir.path())
            .expect("readdir")
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".corrupt-"))
            .count();
        assert_eq!(corrupt_copies, 1, "重写后的 WAL 合法，再开不另留底");
    }

    /// WAL 有坏行但留底写不出来（这里用同名目录占住留底文件名）：本次照常按合法行重放，WAL 原样不动，
    /// 压缩也不清空它（只追加），等下次启动留底成功再重写。
    #[test]
    fn wal_with_bad_lines_is_not_rewritten_when_the_corrupt_copy_fails() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let wal = dir.path().join("matches.json.wal");
        let body = format!(
            "\n{}\n\n{}\n\n{}\n",
            json!({ "op": "append", "rec": rec_json(1) }),
            json!({ "op": "note", "ts": 1, "note": "旧笔记" }),
            json!({ "op": "append", "rec": rec_json(2) }),
        );
        fs::write(&wal, &body).expect("写 WAL");
        let blocker = dir.path().join("matches.json.wal.corrupt-1700000000000");
        fs::create_dir(&blocker).expect("占位");
        let mut store = MatchStore::open(&file, opts());
        assert_eq!(store.len(), 2, "合法行照常重放");
        assert_eq!(
            fs::read_to_string(&wal).expect("读回"),
            body,
            "留底失败不重写"
        );
        store.compact().expect("只追加不压缩");
        assert_eq!(
            fs::read_to_string(&wal).expect("读回"),
            body,
            "压缩不清空没留底的 WAL"
        );
        drop(store);
        fs::remove_dir(&blocker).expect("移走占位");
        let store = MatchStore::open(&file, opts());
        assert_eq!(store.len(), 2);
        assert_eq!(fs::read_to_string(&blocker).expect("这次留底成功"), body);
        assert!(!fs::read_to_string(&wal).expect("读回").contains("旧笔记"));
    }

    #[test]
    fn broken_wal_tail_is_dropped_and_rewritten() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let wal = dir.path().join("matches.json.wal");
        fs::write(
            &wal,
            format!(
                "\n{}\n\n{{\"op\":\"append\",\"rec\":{{\"ts\":\n\n{{\"op\":\"nonsense\"}}\n\n{}\n",
                json!({ "op": "append", "rec": rec_json(1) }),
                json!({ "op": "append", "rec": rec_json(2) }),
            ),
        )
        .expect("写 WAL");
        let store = MatchStore::open(&file, opts());
        assert_eq!(store.len(), 2);
        let healed = fs::read_to_string(&wal).expect("读回");
        assert_eq!(
            healed.lines().filter(|l| !l.trim().is_empty()).count(),
            2,
            "坏行应被剔除并原子重写"
        );
    }

    #[test]
    fn wal_tail_cut_inside_utf8_char_does_not_block_compaction() {
        // CR-31：WAL 截在多字节 UTF-8 中间 → 只算坏尾行，战绩库照常压缩
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let wal = dir.path().join("matches.json.wal");
        let mut body =
            format!("\n{}\n\n", json!({ "op": "append", "rec": rec_json(1) })).into_bytes();
        body.extend_from_slice("{\"op\":\"append\",\"rec\":{\"myClass\":\"".as_bytes());
        body.extend_from_slice(&"法".as_bytes()[..1]);
        fs::write(&wal, &body).expect("写 WAL");
        let store = MatchStore::open(&file, opts());
        assert!(!store.snapshot_load_failed, "坏尾巴不等于读失败");
        assert_eq!(store.len(), 1);
        assert!(
            store
                .issues()
                .iter()
                .all(|i| i.kind != StoreIssueKind::ReadError),
            "{:?}",
            store.issues()
        );
    }

    #[test]
    fn snapshot_with_invalid_utf8_is_read_lossily_and_backed_up() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut rec = rec_json(1);
        rec["oppName"] = json!("PLACEHOLDER");
        let text = serde_json::to_string(&json!([rec])).expect("序列化");
        let (head, tail) = text.split_once("PLACEHOLDER").expect("占位");
        let mut body = head.as_bytes().to_vec();
        body.extend_from_slice(&[0xd5, 0xc5, 0xc8, 0xfd]); // GBK「张三」
        body.extend_from_slice(tail.as_bytes());
        fs::write(&file, &body).expect("写");
        let store = MatchStore::open(&file, opts());
        assert!(!store.snapshot_load_failed, "已留底即可正常压缩");
        assert_eq!(store.len(), 1);
        let issue = store
            .issues()
            .into_iter()
            .find(|i| i.kind == StoreIssueKind::Corrupt)
            .expect("记 issue");
        let backup = dir.path().join(issue.backup.expect("有备份"));
        assert_eq!(fs::read(&backup).expect("留底"), body);
    }

    /// CR-05 / TD-E-121：用户可见的备份只有调用方先写的标准备份包；存储层只写回滚用的
    /// `.clear-restore-*`，提交后删掉，不在用户目录另留 `*.pre-clear-*`。
    #[test]
    fn clear_all_backs_up_then_empties() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let pending = dir.path().join("pending-matches.json");
        fs::write(&pending, r#"{"v":1,"pending":[],"failed":[]}"#).expect("待重投队列");
        let mut store = MatchStore::open(
            &file,
            MatchStoreOptions {
                pending_file: Some(pending),
                ..opts()
            },
        );
        store.append_unique(&rec_json(1)).expect("写入");
        append_match_archive(
            &match_archive_path(&file),
            &[sanitize_match_record(&rec_json(0)).expect("清洗")],
        )
        .expect("归档");
        let revision = store.revision();
        let cleared = store.clear_all().expect("清空");
        let reset = store.page_view(MatchListQuery {
            limit: 200,
            since_revision: Some(revision),
            ..MatchListQuery::default()
        });
        assert!(reset.reset && reset.records.is_empty());
        assert_eq!(cleared, 1);
        assert_eq!(store.len(), 0);
        assert_eq!(store.archived_count(), 0, "归档也要清空");
        assert_eq!(
            store.last_clear_steps,
            ["journal", "archive-clear", "snapshot", "wal", "pending"]
        );
        assert_eq!(fs::read_to_string(&file).expect("读快照"), "[]");
        assert!(!match_clear_journal_path(&file).exists(), "事务日志须清掉");
        let left: Vec<String> = fs::read_dir(dir.path())
            .expect("readdir")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains(".pre-clear-") || n.contains(".clear-restore-"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    /// DATA-01：闸门拒绝清除时 `last_clear_error` 记下本次原因，上一次清除的步骤与备份路径不再残留。
    #[test]
    fn clear_gate_failures_replace_the_previous_diagnostics() {
        type Gate = (fn(&mut MatchStore), &'static str);
        let gates: [Gate; 3] = [
            (|s| s.snapshot_unprotected = true, "match-store-unprotected"),
            (
                |s| {
                    s.recovery_blocked = Some("archive: busy".into());
                    s.recovery_retry_at = Some(std::time::Instant::now());
                },
                "clear-recovery pending: archive: busy",
            ),
            (|s| s.ambiguous_wal = true, "wal-recovery required"),
        ];
        for (block, reason) in gates {
            let dir = tempfile::tempdir().expect("临时目录");
            let file = dir.path().join("matches.json");
            let mut store = MatchStore::open(&file, opts());
            store.append_unique(&rec_json(1)).expect("写入");
            append_match_archive(
                &match_archive_path(&file),
                &[sanitize_match_record(&rec_json(0)).expect("清洗")],
            )
            .expect("归档");
            store.clear_all().expect("第一次清空");
            assert!(!store.last_clear_steps.is_empty());
            store.append_unique(&rec_json(2)).expect("再写入");
            block(&mut store);
            let error = store.clear_all().expect_err(reason);
            assert!(error.to_string().starts_with(reason), "{error}");
            assert_eq!(
                store.last_clear_error.as_deref(),
                Some(error.to_string().as_str())
            );
            assert!(store.last_clear_steps.is_empty(), "{reason}");
            assert_eq!(store.len(), 1, "拒绝时不动数据");
        }
    }

    /// IR-E-09：「含归档」范围里的归档行按键取得到整条记录（导入对手卡组 / 导出回放只读这一条；
    /// 旧实现只查活动集，必然「找不到」）。笔记仍只写活动集（归档是只追加的 JSONL），归档键回 false。
    #[test]
    fn find_record_reaches_archived_rows_but_notes_stay_active_only() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut old = rec_json(1);
        old["oppPlayed"] = json!([{ "cardId": "CS2_029", "name": "Fireball", "count": 1 }]);
        append_match_archive(
            &match_archive_path(&file),
            &[sanitize_match_record(&old).expect("清洗")],
        )
        .expect("归档");
        let mut store = MatchStore::open(&file, opts());
        store.append_unique(&rec_json(2)).expect("写入");
        assert_eq!(
            store.find_record("source:m-2", false).map(|r| r.ts),
            Some(2)
        );
        assert!(
            store.find_record("source:m-1", false).is_none(),
            "不含归档时只查活动集"
        );
        let archived = store.find_record("source:m-1", true).expect("归档行取得到");
        assert_eq!(archived.ts, 1);
        assert_eq!(
            archived.opp_played.as_ref().map(Vec::len),
            Some(1),
            "整条回读，不是去掉出牌的轻量投影"
        );
        assert!(store.find_record("source:none", true).is_none());
        assert!(
            !store.set_note("source:m-1", "x").expect("不报错"),
            "归档行笔记不可写"
        );
    }

    /// 写一份「清空进行到一半」的事务日志（TS `MatchClearJournal`，phase = mutating）。
    fn write_mutating_journal(file: &Path, journal: &serde_json::Value) {
        fs::write(
            match_clear_journal_path(file),
            serde_json::to_string(journal).expect("序列化"),
        )
        .expect("写 journal");
    }

    #[test]
    fn interrupted_clear_is_rolled_back_and_journal_removed() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let backup = dir.path().join("matches.json.clear-restore-1");
        fs::write(
            &backup,
            serde_json::to_string(&json!([rec_json(1)])).expect("序列化"),
        )
        .expect("写备份");
        fs::write(&file, "[]").expect("清空到一半的快照");
        write_mutating_journal(
            &file,
            &json!({ "v": 1, "phase": "mutating", "snapshotBackup": backup }),
        );
        let store = MatchStore::open(&file, opts());
        assert_eq!(store.len(), 1, "快照从恢复副本还原");
        assert!(
            !match_clear_journal_path(&file).exists(),
            "全部还原成功才删 journal"
        );
        assert!(store.issues().is_empty(), "{:?}", store.issues());
        assert!(!backup.exists(), "回滚成功后恢复副本删掉（IR-C-17）");
    }

    /// journal 只有驼峰一种写法：读写同形，别的键名一律不认（CR-01）。
    #[test]
    fn clear_journal_round_trips_camel_case_and_rejects_other_keys() {
        let camel = json!({
            "v": 1, "phase": "mutating",
            "snapshotBackup": "/a", "walBackup": "/b", "archiveBackup": "/c", "pendingBackup": "/d",
        });
        let journal: ClearJournal = serde_json::from_value(camel.clone()).expect("驼峰");
        assert_eq!(journal.snapshot_backup.as_deref(), Some(Path::new("/a")));
        assert_eq!(journal.wal_backup.as_deref(), Some(Path::new("/b")));
        assert_eq!(journal.archive_backup.as_deref(), Some(Path::new("/c")));
        assert_eq!(journal.pending_backup.as_deref(), Some(Path::new("/d")));
        assert_eq!(serde_json::to_value(&journal).expect("序列化"), camel);
        let snake = json!({
            "v": 1, "phase": "mutating",
            "snapshot_backup": "/a", "wal_backup": "/b", "archive_backup": "/c", "pending_backup": "/d",
        });
        assert!(serde_json::from_value::<ClearJournal>(snake).is_err());
    }

    /// TD-11：还原写失败不得被吞——记 issue、保留 journal（只留下没还原成功的那几项），
    /// 下次启动继续重试；已还原成功的文件不再被旧副本覆盖。
    #[test]
    fn interrupted_clear_rollback_failure_keeps_journal_and_notes_issue() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let snap_backup = dir.path().join("matches.json.clear-restore-1");
        let wal_backup = dir.path().join("matches.json.wal.clear-restore-1");
        fs::write(
            &snap_backup,
            serde_json::to_string(&json!([rec_json(1)])).expect("序列化"),
        )
        .expect("写备份");
        fs::write(&wal_backup, "").expect("写 WAL 备份");
        // 让 WAL 的还原必然失败：目标路径是个目录
        fs::create_dir(dir.path().join("matches.json.wal")).expect("占位目录");
        write_mutating_journal(
            &file,
            &json!({
                "v": 1,
                "phase": "mutating",
                "snapshotBackup": snap_backup,
                "walBackup": wal_backup,
            }),
        );
        let store = MatchStore::open(&file, opts());
        assert_eq!(store.len(), 1, "能还原的照样还原");
        let journal = match_clear_journal_path(&file);
        assert!(journal.exists(), "还原失败必须保留 journal");
        let kept: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&journal).expect("读 journal")).expect("JSON");
        assert_eq!(kept["phase"], json!("mutating"));
        assert!(
            kept.get("snapshotBackup").is_none(),
            "已还原的项从 journal 里摘掉：{kept}"
        );
        assert_eq!(kept["walBackup"], json!(wal_backup), "只留下没还原的那项");
        let issue = store
            .issues()
            .into_iter()
            .find(|i| {
                i.detail
                    .as_deref()
                    .is_some_and(|d| d.starts_with("clear-recovery"))
            })
            .unwrap_or_else(|| panic!("须记 issue：{:?}", store.issues()));
        assert_eq!(issue.kind, StoreIssueKind::PersistFailed);

        // 启动时恢复和运行中恢复都保持版本约定：新开档从 0 开始，运行中重载只能向前并要求 reset。
        drop(store);
        let wal = dir.path().join("matches.json.wal");
        fs::remove_dir(&wal).expect("解除还原阻塞");
        let mut store = MatchStore::open(&file, opts());
        assert_eq!(store.revision(), 0, "新会话版本仍从 0 开始");
        store.append_unique(&rec_json(2)).expect("运行中新增");
        store.append_unique(&rec_json(3)).expect("再次新增");
        let rev = store.revision();
        fs::copy(&wal, &wal_backup).expect("保存清空前 WAL");
        fs::remove_file(&wal).expect("模拟清空已改 WAL");
        fs::create_dir(&wal).expect("阻止清空回滚");
        write_mutating_journal(
            &file,
            &json!({ "v": 1, "phase": "mutating", "walBackup": wal_backup }),
        );
        store.recover_interrupted_clear();
        assert!(store.recovery_blocked.is_some());
        fs::remove_dir(&wal).expect("解除运行中还原阻塞");
        store
            .append_unique(&rec_json(4))
            .expect("写入前完成还原并重载");
        assert!(store.revision() > rev, "重载不能把已发布的内容版本归零");
        let page = store.page_view(MatchListQuery {
            limit: 200,
            since_revision: Some(rev),
            oldest_key: Some("source:m-1"),
            ..MatchListQuery::default()
        });
        assert!(page.reset, "重载边界后的旧游标必须同包重置");
        assert_eq!(
            page.records.iter().map(|r| r.ts).collect::<Vec<_>>(),
            [1, 2, 3, 4]
        );
    }

    /// C3-03：清空**已成功**之后删 journal 失败（杀软 / 索引器占着），恢复副本也没删掉——
    /// 旧实现 journal 恒为 `mutating`，下次启动当成中断事务回滚，「清除全部战绩」被撤销、战绩复活。
    /// 现在成功提交后先把 journal 改写成 `committed`，启动时对它只做清理。
    #[test]
    fn committed_clear_is_not_rolled_back_when_cleanup_fails() {
        {
            let dir = tempfile::tempdir().expect("临时目录");
            let file = dir.path().join("matches.json");
            let wal = dir.path().join("matches.json.wal");
            let archive = match_archive_path(&file);
            let pending = dir.path().join("pending-matches.json");
            fs::write(&file, json!([rec_json(1)]).to_string()).expect("原快照");
            fs::write(
                &wal,
                format!("{}\n", json!({"op":"append","rec":rec_json(2)})),
            )
            .expect("原 WAL");
            append_match_archive(
                &archive,
                &[sanitize_match_record(&rec_json(0)).expect("记录")],
            )
            .expect("原归档");
            let mut old_boundary = super::super::CatchupClearBoundary::new();
            old_boundary.remember(&sanitize_match_record(&rec_json(8)).expect("已清除旧记录"));
            let pending_before = json!({"v":1,"pending":[{"record":rec_json(7)}],"failed":[],"catchupClearedMatches":old_boundary});
            fs::write(&pending, pending_before.to_string()).expect("原 pending");
            let options = MatchStoreOptions {
                pending_file: Some(pending.clone()),
                ..opts()
            };
            let mut store = MatchStore::open(&file, options.clone());
            let revision = store.revision();
            let originals: Vec<_> = [&wal, &archive]
                .into_iter()
                .map(|path| fs::read(path).expect("原文件"))
                .collect();
            store.fail_clear_commit_for_test = true;
            store.skip_clear_cleanup_for_test = true;
            let mut new_boundary = old_boundary;
            store
                .remember_cleared_matches(&mut new_boundary)
                .expect("捕获新清除身份");
            assert!(
                store
                    .clear_all_with(ClearOptions {
                        catchup_cleared_matches: Some(&new_boundary),
                    })
                    .is_err(),
                "committed 没落盘不能报成功"
            );
            assert_eq!(sorted_keys(&store), ["m-1", "m-2"]);
            assert_eq!(store.revision(), revision, "失败不发布空数据版本");
            for (path, before) in [&wal, &archive].into_iter().zip(originals) {
                assert_eq!(fs::read(path).expect("还原文件"), before, "{path:?}");
            }
            let pending_after: Value =
                serde_json::from_str(&fs::read_to_string(&pending).expect("还原 pending"))
                    .expect("JSON");
            assert_eq!(pending_after, pending_before);
            let journal: Value = serde_json::from_str(
                &fs::read_to_string(match_clear_journal_path(&file)).expect("回滚日志"),
            )
            .expect("JSON");
            assert_eq!(journal["phase"], "rolled-back");
            drop(store);
            let mut reopened = MatchStore::open(&file, options);
            assert_eq!(sorted_keys(&reopened), ["m-1", "m-2"], "重开无丢局或重复");
            assert_eq!(reopened.archived_count(), 1);
        }
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut store = MatchStore::open(&file, opts());
        store.append_unique(&rec_json(1)).expect("写入");
        store.skip_clear_cleanup_for_test = true; // 删 journal / 删副本全部「失败」
        assert_eq!(store.clear_all().expect("清空"), 1);
        drop(store);
        let journal = match_clear_journal_path(&file);
        assert!(journal.exists(), "夹具：清理失败，journal 留在盘上");
        let leftovers = |d: &Path| -> Vec<String> {
            fs::read_dir(d)
                .expect("readdir")
                .flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.contains(".clear-restore-"))
                .collect()
        };
        assert!(!leftovers(dir.path()).is_empty(), "夹具：恢复副本也留着");
        let store = MatchStore::open(&file, opts());
        assert_eq!(store.len(), 0, "已提交的清空不应被回滚");
        assert!(!journal.exists(), "committed journal 启动时删掉");
        assert!(leftovers(dir.path()).is_empty(), "残留的恢复副本一并清掉");
    }

    /// 清空进行到一半：快照 / WAL 已写空，副本里是 m-1（快照）与 m-2（WAL）。返回 journal 与两份副本路径。
    fn half_cleared_fixture(dir: &Path, file: &Path) -> (Value, PathBuf, PathBuf) {
        let snap_backup = dir.join("matches.json.clear-restore-1");
        let wal_backup = dir.join("matches.json.wal.clear-restore-1");
        fs::write(
            &snap_backup,
            serde_json::to_string(&json!([rec_json(1)])).expect("json"),
        )
        .expect("写");
        fs::write(
            &wal_backup,
            format!("{}\n", json!({"op":"append","rec": rec_json(2)})),
        )
        .expect("写");
        fs::write(file, "[]").expect("写");
        fs::write(dir.join("matches.json.wal"), "").expect("写");
        let journal = json!({
            "v": 1,
            "phase": "mutating",
            "snapshotBackup": snap_backup,
            "walBackup": wal_backup,
        });
        (journal, snap_backup, wal_backup)
    }

    fn sorted_keys(store: &MatchStore) -> Vec<String> {
        let mut k: Vec<String> = store
            .list()
            .iter()
            .filter_map(|r| r.source_key.clone())
            .collect();
        k.sort();
        k
    }

    /// IR-G-03：启动回滚**成功**之后删 journal 失败（杀软 / 索引器占着刚写的文件）——旧实现 journal
    /// 仍是 mutating、恢复副本也没删，下次启动再回滚一次，本会话新落的局被清空前副本整份覆盖。
    #[test]
    fn rolled_back_clear_is_not_rolled_back_again_when_journal_removal_fails() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let (journal, snap_backup, wal_backup) = half_cleared_fixture(dir.path(), &file);
        write_mutating_journal(&file, &journal);
        {
            let mut store = MatchStore::open(&file, opts());
            assert_eq!(sorted_keys(&store), vec!["m-1", "m-2"], "回滚成功");
            store.append_unique(&rec_json(3)).expect("本会话新落一局");
        }
        // 模拟删 journal 失败：原样的 mutating journal 还在盘上
        write_mutating_journal(&file, &journal);
        let store = MatchStore::open(&file, opts());
        assert_eq!(
            sorted_keys(&store),
            vec!["m-1", "m-2", "m-3"],
            "本会话新落的局不得被二次回滚覆盖"
        );
        assert!(
            !snap_backup.exists() && !wal_backup.exists(),
            "回滚成功后恢复副本删掉（IR-C-17）"
        );
        assert!(!match_clear_journal_path(&file).exists());
    }

    /// IR-G-03：回滚成功后副本与 journal 都删不掉——journal 已原子收成 `rolled-back`，
    /// 之后每次启动都只清理、不回滚。
    #[test]
    fn rolled_back_journal_is_terminal_even_if_cleanup_fails() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let (journal, snap_backup, wal_backup) = half_cleared_fixture(dir.path(), &file);
        let journal_file = match_clear_journal_path(&file);
        let terminal = {
            let mut store = MatchStore::open(&file, opts());
            store.skip_clear_cleanup_for_test = true; // 删副本 / 删 journal 全部「失败」
            write_mutating_journal(&file, &journal);
            store.recover_interrupted_clear();
            let text = fs::read_to_string(&journal_file).expect("journal 删不掉，仍在");
            let kept: Value = serde_json::from_str(&text).expect("json");
            assert_eq!(kept["phase"], json!("rolled-back"), "{kept}");
            assert!(
                snap_backup.exists() && wal_backup.exists(),
                "夹具：副本也没删掉"
            );
            text
        };
        {
            let mut store = MatchStore::open(&file, opts());
            assert_eq!(sorted_keys(&store), vec!["m-1", "m-2"]);
            store.append_unique(&rec_json(3)).expect("本会话新落一局");
        }
        // 删除持续失败：终态 journal 与两份副本原样还在
        fs::write(&journal_file, &terminal).expect("写回");
        fs::write(
            &snap_backup,
            serde_json::to_string(&json!([rec_json(1)])).expect("json"),
        )
        .expect("写回");
        fs::write(
            &wal_backup,
            format!("{}\n", json!({"op":"append","rec": rec_json(2)})),
        )
        .expect("写回");
        let store = MatchStore::open(&file, opts());
        assert_eq!(sorted_keys(&store), vec!["m-1", "m-2", "m-3"]);
    }

    #[test]
    fn clear_journal_write_failure_keeps_recovery_blocked_and_copies() {
        for pending_failed in [false, true] {
            let dir = tempfile::tempdir().expect("临时目录");
            let file = dir.path().join("matches.json");
            let mut store = MatchStore::open(&file, opts());
            let backup = dir.path().join("matches.json.clear-restore-1");
            fs::write(&backup, "[]").expect("恢复副本");
            let journal_file = match_clear_journal_path(&file);
            // 目录使 journal 的原子替换失败；成功回滚与仅 pending 未恢复都不能放行。
            fs::create_dir(&journal_file).expect("阻止 journal 替换");
            let original = ClearJournal {
                v: 1,
                phase: CLEAR_PHASE_MUTATING.to_string(),
                snapshot_backup: Some(backup.clone()),
                ..ClearJournal::default()
            };
            let left = ClearJournal {
                snapshot_backup: None,
                pending_backup: pending_failed.then(|| dir.path().join("pending.clear-restore-1")),
                ..original.clone()
            };
            let failures = if pending_failed {
                vec!["pending: busy".to_string()]
            } else {
                Vec::new()
            };
            store.finish_clear_journal(&journal_file, &original, &left, &failures);
            assert!(
                store.recovery_blocked.is_some(),
                "pending_failed={pending_failed}"
            );
            assert!(backup.exists(), "journal 未推进不得清理旧副本");
            store.recovery_retry_at = Some(std::time::Instant::now());
            assert!(matches!(
                store.append_unique(&rec_json(3)),
                Err(MatchStoreError::RecoveryPending(_))
            ));
            assert_eq!(store.len(), 0, "拒写期间的新局由上层保留在 pending");
        }
    }

    /// IR-G-03：journal 指向的不是本事务建的 `.clear-restore-*` 副本（手改 / 外来的 journal）——
    /// 回滚照样用它还原，但收尾不删它。
    #[test]
    fn rollback_cleanup_keeps_user_visible_pre_clear_backups() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let backup = dir.path().join("matches.pre-clear-1.json");
        fs::write(
            &backup,
            serde_json::to_string(&json!([rec_json(1)])).expect("序列化"),
        )
        .expect("写备份");
        fs::write(&file, "[]").expect("清空到一半的快照");
        write_mutating_journal(
            &file,
            &json!({ "v": 1, "phase": "mutating", "snapshotBackup": backup }),
        );
        let store = MatchStore::open(&file, opts());
        assert_eq!(store.len(), 1);
        assert!(backup.exists(), "用户可见的 pre-clear 备份不删");
        assert!(!match_clear_journal_path(&file).exists());
    }

    /// A3-03：还原失败项留在 journal 等下次启动重试时，本会话**不得**往待还原的目标写新数据——
    /// 旧实现照常往 WAL 追加，下次启动重试用清空前副本整份覆盖 WAL，本会话新打的局消失。
    /// 现在：写入先重试还原；还原不成就拒写（上层进重试队列，不丢）；一旦还原成功，从盘上重载后照常写。
    #[cfg(unix)]
    #[test]
    fn failed_wal_restore_blocks_writes_until_recovery_succeeds() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let wal = dir.path().join("matches.json.wal");
        let snap_backup = dir.path().join("matches.json.clear-restore-1");
        let wal_backup = dir.path().join("matches.json.wal.clear-restore-1");
        fs::write(
            &snap_backup,
            serde_json::to_string(&json!([rec_json(1)])).expect("json"),
        )
        .expect("写");
        fs::write(
            &wal_backup,
            format!("{}\n", json!({"op":"append","rec": rec_json(2)})),
        )
        .expect("写");
        fs::write(&file, "[]").expect("写");
        fs::write(&wal, "").expect("写");
        write_mutating_journal(
            &file,
            &json!({"v":1,"phase":"mutating","snapshotBackup": snap_backup, "walBackup": wal_backup}),
        );
        fs::set_permissions(&wal_backup, fs::Permissions::from_mode(0o000)).expect("chmod");
        if fs::read(&wal_backup).is_ok() {
            fs::set_permissions(&wal_backup, fs::Permissions::from_mode(0o644)).expect("chmod");
            return; // root：权限挡不住读
        }
        let keys = |s: &MatchStore| -> Vec<String> {
            let mut k: Vec<String> = s
                .list()
                .iter()
                .filter_map(|r| r.source_key.clone())
                .collect();
            k.sort();
            k
        };
        {
            let mut store = MatchStore::open(&file, opts());
            assert!(
                store.append_unique(&rec_json(3)).is_err(),
                "WAL 还原未完成时不得往 WAL 追加"
            );
            assert_eq!(fs::read_to_string(&wal).expect("读 WAL"), "", "WAL 未被写");
            // 故障消失：同一会话里下一次写入先完成还原并从盘上重载，再照常落库
            fs::set_permissions(&wal_backup, fs::Permissions::from_mode(0o644)).expect("chmod");
            store.recovery_retry_at = None; // 跳过 1 s 节流
            store
                .append_unique(&rec_json(3))
                .expect("还原成功后照常落库");
            assert_eq!(keys(&store), vec!["m-1", "m-2", "m-3"]);
            assert!(
                !match_clear_journal_path(&file).exists(),
                "还原完成即删 journal"
            );
        }
        let store = MatchStore::open(&file, opts());
        assert_eq!(
            keys(&store),
            vec!["m-1", "m-2", "m-3"],
            "重开后本会话新局仍在"
        );
    }

    /// A3-03：待重投队列（pending-matches.json）的还原改为**合并**——会话里 spill 进去的记录
    /// 不被下次重试整份覆盖掉。
    #[test]
    fn pending_restore_merges_instead_of_overwriting() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let pending = dir.path().join("pending-matches.json");
        let backup = dir.path().join("pending-matches.json.clear-restore-1");
        let item = |ts: i64| json!({ "record": rec_json(ts), "context": { "catchup": false }, "attempts": 1 });
        fs::write(
            &backup,
            json!({"v":1,"pending":[item(1)],"failed":[]}).to_string(),
        )
        .expect("写");
        // 本会话 spill 进去的（清空之后）
        fs::write(
            &pending,
            json!({"v":1,"pending":[item(7)],"failed":[]}).to_string(),
        )
        .expect("写");
        write_mutating_journal(
            &file,
            &json!({"v":1,"phase":"mutating","pendingBackup": backup}),
        );
        let _store = MatchStore::open(
            &file,
            MatchStoreOptions {
                pending_file: Some(pending.clone()),
                ..opts()
            },
        );
        let merged: Value =
            serde_json::from_str(&fs::read_to_string(&pending).expect("读")).expect("json");
        let ts: Vec<i64> = merged["pending"]
            .as_array()
            .expect("pending")
            .iter()
            .filter_map(|p| p["record"]["ts"].as_i64())
            .collect();
        assert!(ts.contains(&1) && ts.contains(&7), "合并而非覆盖：{merged}");

        fs::write(&backup, r#"{"v":1,"pending":[],"failed":[]}"#).expect("备份");
        for raw in [
            "{ incomplete",
            "[]",
            r#"{"v":1,"unknown":[]}"#,
            r#"{"v":1,"pending":[],"failed":{"record":"unread"}}"#,
        ] {
            fs::write(&pending, raw).expect("当前队列");
            assert!(merge_pending_from_backup(&pending, Some(&backup)).is_err());
            assert_eq!(fs::read_to_string(&pending).expect("原文件"), raw);
            assert!(backup.exists());
        }
        fs::remove_file(&pending).expect("移除文件");
        fs::create_dir(&pending).expect("模拟不可读文件");
        let error = merge_pending_from_backup(&pending, Some(&backup)).expect_err("读失败");
        assert!(
            matches!(error, ClearRestoreError::ReadCurrent { .. }),
            "{error}"
        );
        assert!(error.to_string().contains("read current"), "{error}");
        assert!(pending.is_dir());
        fs::remove_dir(&pending).expect("解除读失败");

        let saved = json!({"v":1,"pending":[{"record":rec_json(1)}]});
        fs::write(&backup, saved.to_string()).expect("旧版只含 pending");
        merge_pending_from_backup(&pending, Some(&backup)).expect("文件不存在可以还原");
        let restored: Value =
            serde_json::from_str(&fs::read_to_string(&pending).expect("读")).expect("JSON");
        assert_eq!(restored, saved);
        let current = json!({"v":1,"failed":[{"record":rec_json(7),"reason":"exhausted"}]});
        fs::write(&pending, current.to_string()).expect("旧版只含 failed");
        merge_pending_from_backup(&pending, Some(&backup)).expect("两个队列合并");
        let merged: Value =
            serde_json::from_str(&fs::read_to_string(&pending).expect("读")).expect("JSON");
        assert_eq!(merged["pending"], saved["pending"]);
        assert_eq!(merged["failed"], current["failed"]);
        fs::write(&backup, r#"{"v":1,"pending":{}}"#).expect("形状不明的副本");
        let before = fs::read(&pending).expect("当前内容");
        assert!(merge_pending_from_backup(&pending, Some(&backup)).is_err());
        assert_eq!(fs::read(&pending).expect("当前内容保留"), before);

        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;

            let current = json!({"v":1,"pending":[{"record":rec_json(7)}],"failed":[]});
            fs::write(&pending, current.to_string()).expect("新局唯一的 spill 副本");
            fs::write(&backup, r#"{"v":1,"pending":[],"failed":[]}"#).expect("清空前副本");
            // 允许写与替换，禁止读：旧实现吞读错后仍能成功用旧备份覆盖新局。
            let locked = fs::OpenOptions::new()
                .write(true)
                .share_mode(0x2 | 0x4)
                .open(&pending)
                .expect("锁住读权限");
            let error = merge_pending_from_backup(&pending, Some(&backup)).expect_err("拒绝覆盖");
            assert!(
                matches!(error, ClearRestoreError::ReadCurrent { .. }),
                "{error}"
            );
            drop(locked);
            let kept: Value =
                serde_json::from_str(&fs::read_to_string(&pending).expect("读回")).expect("JSON");
            assert_eq!(kept, current);
        }
    }

    /// C-Q5 甲：认不出的 journal（半截 JSON / 版本或阶段不认识 / 多出的键）不能据以回滚——改名为
    /// `.corrupt-<ts>` 留底并记 Corrupt issue，之后写入照常；它登记的恢复副本没人删，留给用户找回。
    #[test]
    fn unrecognized_clear_journal_is_kept_as_evidence() {
        for raw in [
            "{ 半截".to_string(),
            json!({ "v": 2, "phase": "mutating" }).to_string(),
            json!({ "v": 1, "phase": "unknown" }).to_string(),
            json!({ "v": 1, "phase": "mutating", "futureBackup": "/x" }).to_string(),
        ] {
            let dir = tempfile::tempdir().expect("临时目录");
            let file = dir.path().join("matches.json");
            fs::write(match_clear_journal_path(&file), &raw).expect("写 journal");
            let mut store = MatchStore::open(&file, opts());
            assert!(!match_clear_journal_path(&file).exists(), "{raw}");
            let issue = store
                .issues()
                .into_iter()
                .find(|i| i.kind == StoreIssueKind::Corrupt)
                .unwrap_or_else(|| panic!("{raw}：须记 Corrupt issue"));
            let kept = dir.path().join(issue.backup.expect("改名留底"));
            assert!(
                base_name(&kept).starts_with("matches.clear-journal.json.corrupt-"),
                "{kept:?}"
            );
            assert_eq!(fs::read_to_string(&kept).expect("留底"), raw);
            store.append_unique(&rec_json(1)).expect("留底之后照常写入");
        }
    }

    /// CR-01（U-5）：旧 Rust 版写出的蛇形键 journal 不再认（`deny_unknown_fields`）：不回滚，按认不出的
    /// journal 留底；它指向的 `.clear-restore-*` 副本原样留着。
    #[test]
    fn snake_case_clear_journal_is_quarantined_not_rolled_back() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let backup = dir.path().join("matches.json.clear-restore-1");
        fs::write(
            &backup,
            serde_json::to_string(&json!([rec_json(1)])).expect("序列化"),
        )
        .expect("写备份");
        fs::write(&file, "[]").expect("清空到一半的快照");
        write_mutating_journal(
            &file,
            &json!({ "v": 1, "phase": "mutating", "snapshot_backup": backup }),
        );
        let store = MatchStore::open(&file, opts());
        assert_eq!(store.len(), 0, "认不出的 journal 不能据以回滚");
        assert!(!match_clear_journal_path(&file).exists());
        assert!(backup.exists(), "恢复副本留给用户找回");
        let issue = store
            .issues()
            .into_iter()
            .find(|i| i.kind == StoreIssueKind::Corrupt)
            .expect("记 Corrupt issue");
        let kept = dir.path().join(issue.backup.expect("journal 改名留底"));
        assert!(fs::read_to_string(kept)
            .expect("留底")
            .contains("snapshot_backup"));
    }

    /// C-Q5 甲：认不出的 journal 改名留底失败时原件不动、本会话拒写（再清除一次会覆盖它）；
    /// 下一次写入前重试，留底成功即放行。
    #[cfg(windows)]
    #[test]
    fn clear_journal_that_cannot_be_moved_aside_blocks_writes_until_it_can() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let journal = match_clear_journal_path(&file);
        fs::write(&journal, "{ 半截").expect("写 journal");
        // FILE_SHARE_READ：读得到，改名不行
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&journal)
            .expect("占住 journal");
        let mut store = MatchStore::open(&file, opts());
        assert!(journal.exists(), "留底失败：原件不动");
        assert!(
            store
                .issues()
                .iter()
                .any(|i| i.kind == StoreIssueKind::Corrupt && i.backup.is_none()),
            "{:?}",
            store.issues()
        );
        store.recovery_retry_at = Some(std::time::Instant::now());
        assert!(matches!(
            store.append_unique(&rec_json(1)),
            Err(MatchStoreError::RecoveryPending(_))
        ));
        drop(held);
        store.recovery_retry_at = None;
        store.append_unique(&rec_json(1)).expect("留底成功后放行");
        assert!(!journal.exists());
        assert_eq!(store.len(), 1);
    }

    /// 认不出的 journal 开档时改名留底失败、写入前重试才成功：重试记下的那条 Corrupt（带留底文件名）在放行时
    /// 的重开之后仍在。journal 已不在盘上，重开读盘读不回它；丢了它，状态页就指不出那份留底。
    #[cfg(windows)]
    #[test]
    fn clear_journal_moved_aside_on_retry_keeps_its_corrupt_issue() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let journal = match_clear_journal_path(&file);
        fs::write(&journal, "{ 半截").expect("写 journal");
        // FILE_SHARE_READ：读得到，改名不行
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&journal)
            .expect("占住 journal");
        let mut store = MatchStore::open(&file, opts());
        assert!(store.clear_recovery_pending(), "夹具：开档时留底失败、拒写");
        drop(held);
        store.append_unique(&rec_json(1)).expect("重试留底后放行");
        assert!(!journal.exists());
        let issue = store
            .issues()
            .into_iter()
            .find(|i| i.kind == StoreIssueKind::Corrupt)
            .unwrap_or_else(|| panic!("重试时记的 Corrupt 丢了：{:?}", store.issues()));
        assert_eq!(issue.detail.as_deref(), Some("clear-journal"));
        let kept = dir.path().join(issue.backup.expect("带着留底文件名"));
        assert!(
            base_name(&kept).starts_with("matches.clear-journal.json.corrupt-"),
            "{kept:?}"
        );
        assert_eq!(fs::read_to_string(&kept).expect("留底"), "{ 半截");
    }

    #[test]
    fn clear_all_refuses_when_unprotected() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut store = MatchStore::open(&file, opts());
        store.snapshot_unprotected = true;
        let err = store.clear_all().expect_err("必须拒绝");
        assert!(err.to_string().starts_with("match-store-unprotected"));
    }

    fn write_archive_lines(file: &Path, n: i64) {
        let mut body = String::new();
        for i in 0..n {
            let rec = sanitize_match_record(&rec_json(i + 1)).expect("清洗");
            body.push_str(&serde_json::to_string(&rec).expect("序列化"));
            body.push('\n');
        }
        fs::write(match_archive_path(file), body).expect("写归档");
    }

    /// IR2-H-11：导出快照是独立的值——取完即可放锁，存储照常写入（落库 / 滚动归档），
    /// 锁外拼出的全量与取快照那一刻的 `all_records(true)` 一致：之后追加的活动集记录与归档行都不进来。
    #[test]
    fn export_snapshot_resolves_without_the_store() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        fs::write(&file, "[]").expect("快照");
        write_archive_lines(&file, 3);
        let mut store = MatchStore::open(&file, opts());
        store.append_unique(&rec_json(10)).expect("写入");
        // 活动集与归档同键：以活动集为准，只出一条
        store.append_unique(&rec_json(2)).expect("写入");
        let keys = |recs: &[MatchRecord]| recs.iter().map(match_record_key).collect::<Vec<_>>();
        let expected = keys(&store.all_records(true));
        assert_eq!(
            expected.len(),
            4,
            "归档 3 条（其中 1 条被活动集顶替）+ 活动集 2 条"
        );
        let snapshot = store.export_snapshot(true);
        let csv_snapshot = store.export_snapshot(true);
        // 「导出进行中」：存储不被占着，照常落库、归档文件也在变
        store
            .append_unique(&rec_json(20))
            .expect("导出期间照常落库");
        append_match_archive(
            &match_archive_path(&file),
            &[sanitize_match_record(&rec_json(5)).expect("清洗")],
        )
        .expect("归档追加");
        let (records, error) = snapshot.into_records();
        assert!(error.is_none());
        assert_eq!(keys(&records), expected, "只含取快照那一刻的内容");
        let (csv_records, error) = csv_snapshot.into_csv_records();
        assert!(error.is_none());
        assert_eq!(
            super::super::csv::matches_to_csv(&csv_records, LocalTz::Fixed(480)),
            super::super::csv::matches_to_csv(&records, LocalTz::Fixed(480)),
            "CSV 投影也绑定取快照时的活动集和归档前缀"
        );
        // 不含归档：就是活动集快照
        let (active, error) = store.export_snapshot(false).into_records();
        assert!(error.is_none());
        assert_eq!(active.len(), 3);
        // 清除会原子替换归档路径；已开始的导出仍读取之前捕获的完整文件。
        let expected = keys(&store.all_records(true));
        let snapshot = store.export_snapshot(true);
        let csv_snapshot = store.export_snapshot(true);
        store.clear_all().expect("导出期间清除");
        let (records, error) = snapshot.into_records();
        assert!(error.is_none(), "{error:?}");
        assert_eq!(keys(&records), expected, "清除不能静默截掉正在导出的归档");
        let (csv_records, error) = csv_snapshot.into_csv_records();
        assert!(error.is_none());
        assert_eq!(
            super::super::csv::matches_to_csv(&csv_records, LocalTz::Fixed(480)),
            super::super::csv::matches_to_csv(&records, LocalTz::Fixed(480))
        );
    }

    #[test]
    fn export_rejects_truncated_archive_in_full_and_csv_modes() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        fs::write(&file, "[]").expect("快照");
        write_archive_lines(&file, 3);
        let mut store = MatchStore::open(&file, opts());
        store.append_unique(&rec_json(10)).expect("活动记录");
        let full = store.export_snapshot(true);
        let csv = store.export_snapshot(true);
        let archive = match_archive_path(&file);
        let bytes = fs::read(&archive).expect("归档");
        let first_line = bytes.iter().position(|b| *b == b'\n').unwrap() + 1;
        fs::OpenOptions::new()
            .write(true)
            .open(archive)
            .unwrap()
            .set_len(first_line as u64)
            .expect("真实截断，仅剩第一条");
        for (rows, error) in [full.into_records(), csv.into_csv_records()] {
            assert_eq!(error.unwrap().kind(), std::io::ErrorKind::UnexpectedEof);
            assert_eq!(rows.len(), 1, "不能把可读的部分归档当完整导出");
            assert_eq!(rows[0].ts, 10, "出错时只返回活动快照");
        }
    }

    /// B4-01：归档读失败（杀软独占 / 权限抖动）不是「空归档」——旧实现按 0 条建索引并
    /// **落盘**（size 为指纹），恢复可读后「归档 0 局」一直粘着；含归档的列表 / CSV 也静默缺归档。
    #[cfg(unix)]
    #[test]
    fn unreadable_archive_is_not_indexed_cached_or_persisted() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        fs::write(&file, "[]").expect("快照");
        write_archive_lines(&file, 5);
        let archive = match_archive_path(&file);
        fs::set_permissions(&archive, fs::Permissions::from_mode(0o000)).expect("chmod");
        if fs::read(&archive).is_ok() {
            // root 跑测试时权限挡不住读，本用例无从复现
            fs::set_permissions(&archive, fs::Permissions::from_mode(0o644)).expect("chmod");
            return;
        }
        {
            let mut store = MatchStore::open(&file, opts());
            let _ = store.archived_count();
            let _ = store.all_records(true);
            assert!(
                !match_archive_index_path(&archive).exists(),
                "读失败时不得写索引"
            );
            assert!(
                store
                    .issues()
                    .iter()
                    .any(|i| i.kind == StoreIssueKind::ReadError
                        && i.detail
                            .as_deref()
                            .is_some_and(|d| d.starts_with("archive"))),
                "读失败要记 issue：{:?}",
                store.issues()
            );
            // 同一会话里恢复可读：没有缓存空结果，下一次就读得到
            fs::set_permissions(&archive, fs::Permissions::from_mode(0o644)).expect("chmod");
            assert_eq!(store.archived_count(), 5, "读失败的空结果不得被缓存");
            assert!(
                store.issues().iter().all(|i| !i
                    .detail
                    .as_deref()
                    .is_some_and(|d| d.starts_with("archive"))),
                "恢复后清掉归档读失败的 issue"
            );
        }
        let mut store = MatchStore::open(&file, opts());
        assert_eq!(store.archived_count(), 5);
        assert_eq!(store.all_records(true).len(), 5);
    }

    /// B4-01：归档里有一条 UTF-8 半行（追加中途被杀）只丢那一行，其余照常计数与列出。
    #[test]
    fn archive_with_torn_utf8_line_keeps_other_records() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        fs::write(&file, "[]").expect("快照");
        write_archive_lines(&file, 2);
        let archive = match_archive_path(&file);
        let mut bytes = fs::read(&archive).expect("读");
        let mut torn = rec_json(9);
        torn["oppName"] = json!("对手甲乙丙");
        let torn = serde_json::to_string(&torn).expect("序列化");
        let cut = torn.find("对手").expect("有中文") + 4;
        bytes.extend_from_slice(&torn.as_bytes()[..cut]);
        bytes.extend_from_slice(b"\r\n\n");
        // 坏行后的旧记录仍按原始字节位置回读；投影前先算完整身份键，
        // 同键最后一行胜出，分页 / 明细不能丢掉已从轻量缓存移除的大字段与英雄身份。
        let mut legacy = rec_json(3);
        legacy.as_object_mut().unwrap().remove("sourceKey");
        legacy["myPlayed"] = json!([{ "cardId": "CS2_029", "name": "火球术", "count": 2 }]);
        legacy["timeline"] =
            json!([{ "turn": 2, "side": "me", "cardId": "CS2_029", "name": "火球术" }]);
        legacy["myHero"] = json!("HERO_07");
        legacy["note"] = json!("较早版本");
        bytes.extend_from_slice(legacy.to_string().as_bytes());
        bytes.extend_from_slice(b"\r\n");
        legacy["note"] = json!("最后版本");
        bytes.extend_from_slice(legacy.to_string().as_bytes()); // 最后一行没有换行
        fs::write(&archive, &bytes).expect("写");
        let mut store = MatchStore::open(&file, opts());
        assert_eq!(store.archived_count(), 3);
        let page = store.view_page(50, None, true);
        assert_eq!(page.total, 3);
        assert_eq!(page_ts(&page), [1, 2, 3]);
        let records = store.page_records(&page, true);
        let full = &records[2];
        assert_eq!(full.note.as_deref(), Some("最后版本"));
        assert_eq!(full.my_played.as_ref().unwrap()[0].count, 2);
        assert_eq!(full.timeline.as_ref().unwrap()[0].name, "火球术");
        assert_eq!(full.my_hero.as_deref(), Some("HERO_07"));
        assert_eq!(
            store.find_record(&match_record_key(full), true).as_ref(),
            Some(full)
        );
        assert_eq!(store.all_records(true), records);
    }

    /// 英雄身份是具名字段：快照压缩 / WAL 重放照写；重放那份没认出英雄时，合并保留已有的。
    /// 本构建不认识的键读入时丢掉，压缩后快照里不再有。
    #[test]
    fn match_heroes_survive_compaction_wal_and_replay_merge() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut first = rec_json(1);
        first["myHero"] = json!("HERO_01");
        first["futureField"] = json!(1);
        fs::write(&file, serde_json::to_string(&json!([first])).expect("json")).expect("写快照");
        let mut via_wal = rec_json(2);
        via_wal["oppHero"] = json!("HERO_02");
        fs::write(
            dir.path().join("matches.json.wal"),
            format!("\n{}\n", json!({ "op": "append", "rec": via_wal })),
        )
        .expect("写 WAL");
        let snapshot_field = |ts: i64, key: &str| -> Value {
            let rows: Value =
                serde_json::from_str(&fs::read_to_string(&file).expect("读快照")).expect("json");
            rows.as_array()
                .expect("数组")
                .iter()
                .find(|r| r["ts"] == json!(ts))
                .map_or(Value::Null, |r| r[key].clone())
        };
        for round in 0..3_i64 {
            let mut store = MatchStore::open(&file, opts());
            for i in 0..MAX_WAL_OPS as i64 {
                store
                    .append_unique(&rec_json(10_000 + round * 1_000 + i))
                    .expect("写入");
            }
            drop(store);
            assert_eq!(
                snapshot_field(1, "myHero"),
                json!("HERO_01"),
                "第 {round} 轮压缩后仍在"
            );
            assert_eq!(
                snapshot_field(2, "oppHero"),
                json!("HERO_02"),
                "WAL 重放进来的也在（第 {round} 轮）"
            );
            assert_eq!(
                snapshot_field(1, "futureField"),
                Value::Null,
                "第 {round} 轮"
            );
        }
        // 冷启动追赶重投同一局：重放那份没认出英雄，合并时照旧记录保留
        let mut store = MatchStore::open(&file, opts());
        let mut replay = rec_json(1);
        replay["oppName"] = json!("追赶补到的对手名");
        assert!(!store.append_unique(&replay).expect("重放"));
        drop(store);
        let store = MatchStore::open(&file, opts());
        let merged = store.list().into_iter().find(|r| r.ts == 1).expect("还在");
        assert_eq!(merged.opp_name.as_deref(), Some("追赶补到的对手名"));
        assert_eq!(merged.my_hero.as_deref(), Some("HERO_01"), "重放合并保留");
    }

    /// 滚动归档把挤出的记录连同英雄身份一起写进归档，含归档查询读得回。
    #[test]
    fn match_heroes_survive_rolling_archive() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut rows: Vec<Value> = (1..=MATCH_ACTIVE_RECORDS_MAX as i64 + 1)
            .map(rec_json)
            .collect();
        rows[0]["myHero"] = json!("keep");
        fs::write(&file, serde_json::to_string(&rows).expect("json")).expect("写快照");
        let mut store = MatchStore::open(&file, opts());
        assert_eq!(
            store.len(),
            MATCH_ACTIVE_RECORDS_MAX,
            "超出上限的一条进归档"
        );
        let archived = fs::read_to_string(match_archive_path(&file)).expect("读归档");
        assert!(archived.contains(r#""myHero":"keep""#), "{archived}");
        let all = store.all_records(true);
        let oldest = all.iter().find(|r| r.ts == 1).expect("在归档里");
        assert_eq!(oldest.my_hero.as_deref(), Some("keep"));
    }

    /// 同键整条重写（`WalOp::Append`）写出的那行带着英雄身份，关库重开仍在；重放那份没认出英雄时
    /// 合并保留已有的，写出的那行同样带着。不经合并、直接落进 WAL 的同键整条缺英雄时，重放按整条替换，
    /// 英雄随之没有。
    #[test]
    fn same_key_wal_rewrites_carry_heroes() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let wal = dir.path().join("matches.json.wal");
        let last_wal_heroes = || -> (Value, Value) {
            let text = fs::read_to_string(&wal).expect("读 WAL");
            let line = text
                .lines()
                .rfind(|l| !l.trim().is_empty())
                .expect("有一行");
            let row: Value = serde_json::from_str(line).expect("json");
            assert_eq!(row["op"], json!("append"));
            (row["rec"]["myHero"].clone(), row["rec"]["oppHero"].clone())
        };
        let heroes = (json!("HERO_01"), json!("HERO_02"));
        let mut first = rec_json(1);
        first["myHero"] = heroes.0.clone();
        first["oppHero"] = heroes.1.clone();
        {
            let mut store = MatchStore::open(&file, opts());
            assert!(store.append_unique(&first).expect("首次"));
            let mut with_heroes = first.clone();
            with_heroes["deckCode"] = json!("AAECAa0GAewHAoYIicMCAA==");
            assert!(!store.append_unique(&with_heroes).expect("同键带英雄"));
            assert_eq!(wal_line_count(dir.path()), 2);
            assert_eq!(last_wal_heroes(), heroes);
            let mut without = with_heroes.clone();
            let obj = without.as_object_mut().expect("对象");
            obj.remove("myHero");
            obj.remove("oppHero");
            without["oppName"] = json!("重放补到的对手名");
            assert!(!store.append_unique(&without).expect("同键不带英雄"));
            assert_eq!(wal_line_count(dir.path()), 3);
            assert_eq!(last_wal_heroes(), heroes, "合并结果整条写出，英雄随行");
        }
        let store = MatchStore::open(&file, opts());
        assert_eq!(store.len(), 1);
        let rec = &store.records()[0];
        assert_eq!(rec.opp_name.as_deref(), Some("重放补到的对手名"));
        assert_eq!(
            (rec.my_hero.as_deref(), rec.opp_hero.as_deref()),
            (Some("HERO_01"), Some("HERO_02"))
        );
        drop(store);

        let mut foreign = rec_json(1);
        foreign["oppName"] = json!("外来整条");
        let mut text = fs::read_to_string(&wal).expect("读 WAL");
        text.push_str(&format!(
            "\n{}\n",
            json!({ "op": "append", "rec": foreign })
        ));
        fs::write(&wal, text).expect("写 WAL");
        let store = MatchStore::open(&file, opts());
        assert_eq!(store.len(), 1);
        let rec = &store.records()[0];
        assert_eq!(rec.opp_name.as_deref(), Some("外来整条"));
        assert_eq!(
            (rec.my_hero.as_deref(), rec.opp_hero.as_deref()),
            (None, None),
            "WAL 重放按整条替换"
        );
    }

    /// 快照、WAL、归档里带本构建不认识的键的记录照常读入：不记问题、不拒写；
    /// 之后压缩写出的快照与 WAL 里不再有这些键。归档只追加，原行不改写。
    #[test]
    fn records_with_unknown_keys_stay_writable_and_are_written_back_without_them() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut snap = rec_json(1);
        snap["myHero"] = json!("HERO_01");
        snap["futureField"] = json!({ "nested": [1, null] });
        fs::write(&file, serde_json::to_string(&json!([snap])).expect("json")).expect("写快照");
        let mut via_wal = rec_json(2);
        via_wal["futureField"] = json!(2);
        fs::write(
            dir.path().join("matches.json.wal"),
            format!(
                "\n{}\n",
                json!({ "op": "append", "futureOpField": true, "rec": via_wal })
            ),
        )
        .expect("写 WAL");
        let mut archived = rec_json(0);
        archived["oppHero"] = json!("HERO_09");
        archived["futureField"] = json!(3);
        fs::write(match_archive_path(&file), format!("{archived}\n")).expect("写归档");

        let mut store = MatchStore::open(&file, opts());
        assert!(store.issues().is_empty(), "{:?}", store.issues());
        assert_eq!(store.len(), 2);
        assert_eq!(store.archived_count(), 1);
        assert_eq!(
            store
                .find_record("source:m-0", true)
                .and_then(|r| r.opp_hero),
            Some("HERO_09".into())
        );
        assert!(store.set_note("source:m-1", "读入后改备注").expect("可写"));
        store.append_unique(&rec_json(3)).expect("可写");
        for i in 0..MAX_WAL_OPS as i64 {
            store.append_unique(&rec_json(100 + i)).expect("写入");
        }
        assert!(store.issues().is_empty(), "{:?}", store.issues());
        drop(store);
        let snapshot = fs::read_to_string(&file).expect("读快照");
        let wal = fs::read_to_string(dir.path().join("matches.json.wal")).expect("读 WAL");
        for text in [&snapshot, &wal] {
            assert!(!text.contains("futureField"), "{text}");
            assert!(!text.contains("futureOpField"), "{text}");
        }
        let store = MatchStore::open(&file, opts());
        let first = store.list().into_iter().find(|r| r.ts == 1).expect("还在");
        assert_eq!(first.note.as_deref(), Some("读入后改备注"));
        assert_eq!(first.my_hero.as_deref(), Some("HERO_01"));
        assert!(store.list().iter().any(|r| r.ts == 2));
    }

    /// IR-C-07：「归档已写、Trim WAL 未写」崩溃之后，下次启动同一批再裁剪一次——旧实现再追加一份，
    /// 归档里同一局两行、「已归档 N 局」偏大。现在开档裁剪前核对归档，已在的不再追加。
    #[test]
    fn lost_trim_does_not_archive_the_same_batch_twice() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let rows: Vec<Value> = (1..=MATCH_ACTIVE_RECORDS_MAX as i64 + 1)
            .map(rec_json)
            .collect();
        fs::write(&file, serde_json::to_string(&rows).expect("json")).expect("写快照");
        // 崩溃前那一次滚动：最旧的 m-1 已写进归档，trim 记录没写下
        append_match_archive(
            &match_archive_path(&file),
            &[sanitize_match_record(&rows[0]).expect("清洗")],
        )
        .expect("归档");
        let mut store = MatchStore::open(&file, opts());
        assert_eq!(store.len(), MATCH_ACTIVE_RECORDS_MAX);
        let archived = fs::read_to_string(match_archive_path(&file)).expect("读归档");
        assert_eq!(
            archived.lines().filter(|l| !l.trim().is_empty()).count(),
            1,
            "同一局不追加第二份"
        );
        assert_eq!(store.archived_count(), 1);
        assert_eq!(store.all_records(true).len(), MATCH_ACTIVE_RECORDS_MAX + 1);

        // 同键补录后再次滚动：原归档只有旧内容，不能把新笔记 / 明细当重复丢掉。
        // 补正后的时刻更早，仍按文件中的最后版本取值，不能按 ts 选旧版本。
        let mut corrected = rows[0].clone();
        corrected["ts"] = json!(0);
        corrected["note"] = json!("补录后的复盘");
        corrected["myHero"] = json!("HERO_09");
        corrected["oppPlayed"] = json!([{ "cardId": "CS2_029", "name": "Fireball", "count": 1 }]);
        store.append_unique(&corrected).expect("补录归档旧局");
        store.append_unique(&corrected).expect("相同补录再次重试");
        let expected = sanitize_match_record(&corrected).expect("清洗补录");
        assert_eq!(
            store.find_record("source:m-1", true),
            Some(expected.clone())
        );
        assert_eq!(store.archived_count(), 1, "更新同键记录不增加归档局数");
        let archived = fs::read_to_string(match_archive_path(&file)).expect("读归档");
        assert_eq!(
            archived
                .lines()
                .filter(|line| !line.trim().is_empty())
                .count(),
            2,
            "内容改变追加一次，同内容重试不重复"
        );
        let (exported, error) = store.export_snapshot(true).into_records();
        assert!(error.is_none());
        assert_eq!(
            exported
                .iter()
                .find(|row| row.source_key.as_deref() == Some("m-1")),
            Some(&expected)
        );
        drop(store);
        let mut reopened = MatchStore::open(&file, opts());
        reopened
            .append_unique(&corrected)
            .expect("尚未查询归档时重试旧局");
        assert_eq!(reopened.find_record("source:m-1", true), Some(expected));
        assert_eq!(reopened.archived_count(), 1);
    }

    /// IR-C-07：索引与「含归档」的范围同口径去重——不含归档的总数 + 已归档 == 含归档的总数；盘上聚合只描述
    /// 归档。之后开档直接复用（不为局数解析 JSONL），活动集变了只扣重叠；坏查询缓存、时区口径改变都重建。
    #[test]
    fn archive_index_is_reused_and_subtracts_the_current_active_set() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        fs::write(
            &file,
            serde_json::to_string(&json!([rec_json(5)])).expect("json"),
        )
        .expect("写快照");
        let archive = match_archive_path(&file);
        let line = |ts: i64| {
            serde_json::to_string(&sanitize_match_record(&rec_json(ts)).expect("清洗"))
                .expect("json")
        };
        fs::write(&archive, format!("{}\n{}\n{}\n", line(1), line(1), line(5))).expect("写归档");
        let mut store = MatchStore::open(&file, opts());
        assert_eq!(
            store.archived_count(),
            1,
            "m-1 两行算一局、m-5 在活动集里不算"
        );
        let active_only = store.view_page(50, None, false);
        let with_archive = store.view_page(50, None, true);
        assert_eq!(
            active_only.total + active_only.archived.expect("archived"),
            with_archive.total
        );
        let on_disk: Value = serde_json::from_str(
            &fs::read_to_string(match_archive_index_path(&archive)).expect("读索引"),
        )
        .expect("json");
        assert_eq!(on_disk["total"], json!(2), "盘上聚合独立于活动集");
        assert_eq!(on_disk[ARCHIVE_INDEX_ONLY_FLAG], json!(true));

        drop(store);
        let mut store = MatchStore::open(&file, opts());
        assert!(store.archive_cache.is_none());
        assert_eq!(store.archived_count(), 1);
        assert!(
            store.archive_cache.is_none(),
            "活动键和时区未变，重开首页不能为归档局数解析 JSONL"
        );
        let index_file = match_archive_index_path(&archive);
        let cached_query = fs::read(&index_file).expect("读查询索引");
        assert!(store
            .set_note("source:m-5", "更改笔记不改变去重键")
            .expect("笔记"));
        assert_eq!(store.archived_count(), 1);
        assert!(store.archive_cache.is_none());
        assert_eq!(fs::read(&index_file).expect("读查询索引"), cached_query);

        // 归档正文和字节数未变，唯一的归档局重新进入活动集；查询必须立即扣掉旧归档值。
        // 活动版本月份与胜负都变了，不能拿它自己的桶去扣归档。
        let mut replay = rec_json(1);
        replay["ts"] = json!(1_700_000_000_000_i64);
        replay["result"] = json!("LOST");
        store.append_unique(&replay).expect("旧局补录回活动集");
        assert_eq!(store.archived_count(), 0);
        assert!(
            store.archive_cache.is_some(),
            "活动集合改变后只初始化一次成员缓存"
        );
        assert!(store.archive_months().is_empty());
        assert_eq!(
            store.view_page(50, None, false).total,
            store.view_page(50, None, true).total
        );
        drop(store);
        let mut reopened = MatchStore::open(&file, opts());
        assert_eq!(reopened.archived_count(), 0, "重开后也按当前活动集扣重叠");
        assert!(reopened.archive_months().is_empty());
        assert!(reopened.archive_cache.is_none(), "新活动签名也已持久化");
        // 查询加速件也沿用既有索引版本 / 非负计数校验；坏缓存不能直接显示错误局数。
        for (field, invalid) in [("v", 99), ("total", -1)] {
            let mut cached: Value =
                serde_json::from_slice(&fs::read(&index_file).unwrap()).unwrap();
            cached["activeQuery"]["index"][field] = json!(invalid);
            fs::write(&index_file, cached.to_string()).unwrap();
            reopened = MatchStore::open(&file, opts());
            assert_eq!(reopened.archived_count(), 0);
            assert!(reopened.archive_cache.is_some(), "坏查询缓存需重建");
        }
        reopened.tz = LocalTz::Fixed(480);
        assert_eq!(reopened.archived_count(), 0);
        assert!(
            reopened.archive_cache.is_some(),
            "时区口径改变不能复用旧聚合"
        );
    }

    /// 盘上索引缺口径标记 `archiveOnly`（逐行计数、`months` 含战棋、扣过当时活动集的旧口径，日历对得上也一样）
    /// 一律当缺失、从归档重建：同键算一局、战棋只进 `total` 不进 `months`（IR-H2-04③）、活动集里有的查询时
    /// 再扣。写回的索引只描述归档，下次开档直接复用。
    #[test]
    fn archive_index_without_archive_only_marker_is_rebuilt() {
        for stale in [
            json!({}),
            json!({ "dedup": true }),
            json!({ "dedup": true, "monthsNonBg": true }),
        ] {
            let dir = tempfile::tempdir().expect("临时目录");
            let file = dir.path().join("matches.json");
            fs::write(
                &file,
                serde_json::to_string(&json!([rec_json(5)])).expect("json"),
            )
            .expect("写快照");
            let archive = match_archive_path(&file);
            let line = |v: Value| {
                serde_json::to_string(&sanitize_match_record(&v).expect("清洗")).expect("json")
            };
            // 归档：天梯 m-1（两行，同键算一局）、m-5（活动集里也有，不算）、单人战棋、Duo 战棋
            let body = [
                line(rec_json(1)),
                line(rec_json(1)),
                line(rec_json(5)),
                line(bg_json(2, "GT_BATTLEGROUNDS", "TB_BaconShop_HERO_01", 3)),
                line(bg_json(
                    3,
                    "GT_BATTLEGROUNDS_DUO",
                    "TB_BaconShop_HERO_02",
                    1,
                )),
            ]
            .join("\n")
                + "\n";
            fs::write(&archive, body).expect("写归档");
            let size = fs::metadata(&archive).expect("stat").len();
            let month = match_month_key(1, LocalTz::Fixed(0));
            let index_file = match_archive_index_path(&archive);
            let mut store = MatchStore::open(&file, opts());
            // 旧口径：逐行计数 5 局，两局战棋（存的都是 WON）也算成了胜
            let mut old = json!({
                "v": 1,
                "size": size,
                "total": 5,
                "months": { month.as_str(): { "w": 5, "l": 0, "tied": 0, "total": 5 } },
                "calendar": store.archive_calendar(),
            });
            let flags = stale.as_object().expect("对象").clone();
            old.as_object_mut().expect("对象").extend(flags);
            fs::write(&index_file, old.to_string()).expect("写旧索引");

            assert_eq!(
                store.archived_count(),
                3,
                "{stale}：战棋照算；m-1 两行算一局、m-5 在活动集里不算"
            );
            let months = store.archive_months();
            assert_eq!(
                months.get(&month),
                Some(&MatchSummaryBucket {
                    w: 1,
                    l: 0,
                    tied: 0,
                    total: 1
                }),
                "{stale}：只剩天梯 m-1：{months:?}"
            );
            assert_eq!(months.len(), 1);
            let active_only = store.view_page(50, None, false);
            assert_eq!(
                active_only.total + active_only.archived.expect("archived"),
                store.view_page(50, None, true).total
            );

            // 重建后的盘上索引只描述归档：包含查询时被活动集遮住的 m-5。
            let text = fs::read_to_string(&index_file).expect("读索引");
            let on_disk: Value = serde_json::from_str(&text).expect("json");
            assert_eq!(on_disk[ARCHIVE_INDEX_ONLY_FLAG], json!(true));
            assert!(on_disk.get("dedup").is_none() && on_disk.get("monthsNonBg").is_none());
            assert_eq!(on_disk["total"], json!(4));
            assert_eq!(
                super::super::archive::decode_archive_index(&text),
                store
                    .archive_index_cache
                    .as_ref()
                    .map(|cached| cached.index.clone())
            );

            // 下次开档复用重建的聚合：增添哨兵月份，仍须读到；成员缓存初始化不重算已有聚合。
            let mut tagged = on_disk;
            tagged["months"]["1999-01"] = json!({ "w": 9, "l": 9, "tied": 0, "total": 18 });
            tagged
                .as_object_mut()
                .expect("object")
                .remove("activeQuery");
            fs::write(&index_file, tagged.to_string()).expect("写哨兵");
            drop(store);
            let mut reopened = MatchStore::open(&file, opts());
            assert_eq!(reopened.archived_count(), 3);
            assert!(
                reopened.archive_months().contains_key("1999-01"),
                "重建后的归档聚合直接复用"
            );
        }
    }

    /// IR-C-16：记录已写进 WAL 与内存之后，同一次调用里的快照压缩失败（磁盘将满：几 KB 的 WAL 行
    /// 写得进、十几 MB 的快照写不进）不再让 `append` 返回 `Err`——旧实现宿主把已落库的局放进重试队列、
    /// 跳过侧车补录，之后每一局都再整份序列化 + 失败写一遍。现在记 `PersistFailed`，退避 100 次写操作再试。
    #[test]
    fn compact_failure_does_not_fail_the_append() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let wal = dir.path().join("matches.json.wal");
        let mut store = MatchStore::open(&file, opts());
        fs::create_dir_all(file.join("x")).expect("占位目录：快照的原子改名必失败");
        for i in 1..=150 {
            store
                .append_unique(&rec_json(i))
                .expect("记录已在 WAL 里，压缩失败不算写失败");
        }
        assert_eq!(store.len(), 150);
        let issue = store
            .issues()
            .into_iter()
            .find(|i| i.kind == StoreIssueKind::PersistFailed)
            .expect("记 issue");
        assert_eq!(issue.detail.as_deref(), Some(COMPACT_DETAIL), "{issue:?}");
        assert!(
            issue.error.is_some(),
            "压缩失败的系统原因随 issue 带上：{issue:?}"
        );
        let checkpoints = |text: &str| {
            text.lines()
                .filter(|l| l.contains("\"checkpoint\""))
                .count()
        };
        assert_eq!(
            checkpoints(&fs::read_to_string(&wal).expect("读 WAL")),
            1,
            "失败后退避，不每一局都重压"
        );
        // 空间腾出：退避期满的那一次压缩成功，issue 清掉
        fs::remove_dir_all(&file).expect("解除占位");
        for i in 151..=200 {
            store.append_unique(&rec_json(i)).expect("写入");
        }
        assert!(
            store
                .issues()
                .iter()
                .all(|i| i.kind != StoreIssueKind::PersistFailed),
            "{:?}",
            store.issues()
        );
        assert_eq!(
            fs::read_to_string(&wal).expect("读 WAL"),
            "",
            "压缩成功清空 WAL"
        );
        drop(store);
        assert_eq!(MatchStore::open(&file, opts()).len(), 200);
    }

    #[test]
    fn invalid_record_is_a_permanent_failure() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
        let err = store
            .append_unique(&json!({ "ts": "x" }))
            .expect_err("必须拒绝");
        assert_eq!(err.to_string(), "invalid match record");
    }

    /// WASM 批 2（M-06）：`summary_reply` 的逐局序列与摘要同一个范围、同一个筛选——「含归档」时连归档一起
    /// 按时间排，「结果」筛选照样生效（与渲染层旧的 `filteredMatches` 同口径）；摘要本体不带派生字段。
    #[test]
    fn summary_reply_series_follow_scope_and_filter() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let ranked = |ts: i64, stars: i64, result: &str| {
            let mut v = rec_json(ts);
            v["result"] = json!(result);
            v["rank"] = json!({ "league": 5, "stars": stars, "starScale": 50 });
            v
        };
        let line = |v: &Value| {
            serde_json::to_string(&sanitize_match_record(v).expect("清洗")).expect("json")
        };
        fs::write(
            &file,
            serde_json::to_string(&json!([ranked(30, 30, "WON")])).expect("json"),
        )
        .expect("写快照");
        fs::write(
            match_archive_path(&file),
            format!(
                "{}\n{}\n",
                line(&ranked(10, 10, "WON")),
                line(&ranked(20, 20, "LOST"))
            ),
        )
        .expect("写归档");
        let mut store = MatchStore::open(&file, opts());
        let scores = |s: &MatchSummary| -> Vec<i64> {
            s.rank_series
                .as_ref()
                .map(|r| r.points.iter().map(|p| p.score).collect())
                .unwrap_or_default()
        };
        assert_eq!(scores(&store.summary_reply(None, false)), [30]);
        assert_eq!(
            scores(&store.summary_reply(None, true)),
            [10, 20, 30],
            "含归档：连归档一起按时间排"
        );
        let lost = MatchFilter {
            result: Some("LOST".to_string()),
            ..MatchFilter::default()
        };
        assert_eq!(scores(&store.summary_reply(Some(&lost), true)), [20]);
        // 段位筛选使用同一全范围口径，不能只过滤当前页或复用别的段位摘要。
        for (tier, expected) in [("bronze", 10), ("silver", 20), ("gold", 30)] {
            let filter = MatchFilter {
                rank_tier: Some(tier.into()),
                ..Default::default()
            };
            assert_eq!(
                scores(&store.summary_reply(Some(&filter), true)),
                [expected]
            );
            let page = store.view_page(1, Some(&filter), true);
            assert_eq!(page.total, 1);
            assert_eq!(page.records[0].ts, expected);
            let matrix = store.archetype_matrix(Some(&filter), true, &|_| None);
            assert_eq!(matrix.total, 1);
        }
        let archived_rank = MatchFilter {
            rank_tier: Some("bronze".into()),
            ..Default::default()
        };
        assert_eq!(store.view_page(1, Some(&archived_rank), false).total, 0);
        let body = store.summary(None, true);
        assert!(
            body.rank_series.is_none() && body.share_card.is_none(),
            "摘要本体（金标口径）不带派生字段"
        );
    }

    /// M-09（NEW-w2-deck-matches-02）：`summary_reply` 回包按「数据代次 + 范围 + 筛选」缓存。同一修订内重复取
    /// 不再派生（命中与清空两级缓存后的现算逐字段相同）；范围 / 筛选不同各算各的；落库 / 改笔记 / 清除让缓存
    /// 与摘要本体一起作废，回包立刻反映新数据；摘要本体不被回包的派生字段污染。
    #[test]
    fn summary_reply_is_cached_per_revision_scope_and_filter() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let ranked = |ts: i64, stars: i64, result: &str| {
            let mut v = rec_json(ts);
            v["result"] = json!(result);
            v["rank"] = json!({ "league": 5, "stars": stars, "starScale": 50 });
            v
        };
        let line = |v: &Value| {
            serde_json::to_string(&sanitize_match_record(v).expect("清洗")).expect("json")
        };
        fs::write(
            &file,
            serde_json::to_string(&json!([ranked(20, 20, "LOST"), ranked(30, 30, "WON")]))
                .expect("json"),
        )
        .expect("写快照");
        fs::write(
            match_archive_path(&file),
            format!("{}\n", line(&ranked(10, 10, "WON"))),
        )
        .expect("写归档");
        let mut store = MatchStore::open(&file, opts());
        let scores = |s: &MatchSummary| -> Vec<i64> {
            s.rank_series
                .as_ref()
                .map(|r| r.points.iter().map(|p| p.score).collect())
                .unwrap_or_default()
        };
        // 清空两级缓存后现算一份（无缓存口径），用来对拍
        let uncached = |store: &mut MatchStore, filter: Option<&MatchFilter>, all: bool| {
            store.summary_cache.clear();
            store.summary_reply_cache.clear();
            store.summary_reply(filter, all)
        };

        let first = store.summary_reply(None, true);
        assert_eq!(store.summary_reply_builds, 1);
        assert_eq!(scores(&first), [10, 20, 30]);
        assert_eq!(store.summary_reply(None, true), first);
        assert_eq!(
            store.summary_reply_builds, 1,
            "同一修订、同一范围与筛选：命中缓存"
        );
        assert_eq!(
            store.summary(None, true).rank_series,
            None,
            "摘要本体不被回包的派生字段污染"
        );

        // 范围不同、筛选不同：各算各的，各自命中
        let active = store.summary_reply(None, false);
        assert_eq!(scores(&active), [20, 30]);
        let lost = MatchFilter {
            result: Some("LOST".to_string()),
            ..MatchFilter::default()
        };
        let lost_reply = store.summary_reply(Some(&lost), true);
        assert_eq!(scores(&lost_reply), [20]);
        assert_eq!(store.summary_reply_builds, 3);
        assert_eq!(store.summary_reply(None, false), active);
        assert_eq!(store.summary_reply(Some(&lost), true), lost_reply);
        assert_eq!(store.summary_reply_builds, 3, "两组都命中");
        assert_eq!(
            store.summary_reply(Some(&MatchFilter::default()), true),
            first,
            "空筛选与缺省同结果"
        );

        // 命中 = 无缓存现算（逐字段）
        assert_eq!(uncached(&mut store, None, true), first);
        assert_eq!(uncached(&mut store, Some(&lost), true), lost_reply);
        assert_eq!(uncached(&mut store, None, false), active);

        // 落库一局：缓存作废，回包含新局；作废后的结果仍与无缓存现算一致
        let builds = store.summary_reply_builds;
        store.append_unique(&ranked(40, 40, "WON")).expect("落库");
        let after = store.summary_reply(None, true);
        assert_eq!(store.summary_reply_builds, builds + 1, "落库后重新派生");
        assert_eq!(scores(&after), [10, 20, 30, 40]);
        assert_eq!(after.total, first.total + 1);
        assert_eq!(
            store.summary_reply(None, false).total,
            active.total + 1,
            "另一范围的旧回包也已作废"
        );
        assert_eq!(uncached(&mut store, None, true), after);

        // 改笔记：同样作废（笔记筛选立刻命中）
        let key = match_record_key(&store.list()[0]);
        assert!(store.set_note(&key, "复盘").expect("写笔记"));
        let noted = MatchFilter {
            note: Some("复盘".to_string()),
            ..MatchFilter::default()
        };
        let noted_reply = store.summary_reply(Some(&noted), true);
        assert_eq!(noted_reply.total, 1, "{noted_reply:?}");
        assert_eq!(uncached(&mut store, Some(&noted), true), noted_reply);

        // 清除全部战绩：回包回到空
        let cached_before_clear = store.summary_reply(None, false);
        assert!(cached_before_clear.total > 0);
        store.clear_all().expect("清除");
        let cleared = store.summary_reply(None, false);
        assert_eq!(cleared.total, 0, "{cleared:?}");
        assert_eq!(scores(&cleared), Vec::<i64>::new());
    }

    /// M-09：回包缓存有上限（每份带逐局序列），超出时按插入序淘汰最早的一份。
    #[test]
    fn summary_reply_cache_is_bounded() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
        store.append_unique(&rec_json(1)).expect("落库");
        for i in 0..SUMMARY_REPLY_CACHE_MAX + 3 {
            let filter = MatchFilter {
                opp_name: Some(format!("对手{i}")),
                ..MatchFilter::default()
            };
            let _ = store.summary_reply(Some(&filter), false);
        }
        assert_eq!(store.summary_reply_cache.len(), SUMMARY_REPLY_CACHE_MAX);
        let builds = store.summary_reply_builds;
        let oldest = MatchFilter {
            opp_name: Some("对手0".to_string()),
            ..MatchFilter::default()
        };
        let _ = store.summary_reply(Some(&oldest), false);
        assert_eq!(store.summary_reply_builds, builds + 1, "最早的一份已被淘汰");
    }

    /// CR-04（U-5）：`dedup` / `monthsNonBg` 两个一次性重建标记退役——带 `archiveOnly` 与当前日历的盘上索引
    /// 直接复用，不因缺这两个键整份重读归档；写出的索引也不再带它们。
    #[test]
    fn archive_index_without_retired_markers_is_reused() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        fs::write(&file, "[]").expect("快照");
        write_archive_lines(&file, 3);
        let index_file = match_archive_index_path(&match_archive_path(&file));
        assert_eq!(MatchStore::open(&file, opts()).archived_count(), 3);
        let mut cached: Value =
            serde_json::from_slice(&fs::read(&index_file).expect("索引")).expect("json");
        assert_eq!(cached[ARCHIVE_INDEX_ONLY_FLAG], json!(true));
        let obj = cached.as_object_mut().expect("对象");
        assert!(
            obj.remove("dedup").is_none() && obj.remove("monthsNonBg").is_none(),
            "不再写退役标记：{obj:?}"
        );
        // 复用探针：重建的话是 3
        cached["activeQuery"]["index"]["total"] = json!(42);
        fs::write(&index_file, cached.to_string()).expect("写回");
        let mut store = MatchStore::open(&file, opts());
        assert_eq!(store.archived_count(), 42, "沿用盘上索引");
        assert!(store.archive_cache.is_none(), "没有为它重读归档");
    }

    /// CR-08（C-Q6 甲）：带 `sourceKey` 的记录不再顶替 ±30 s 内无 `sourceKey` 的旧记录（「同局升级」），
    /// 另记一条；旧记录与它的笔记原样保留。写入与 WAL 重放同口径。
    #[test]
    fn sourced_record_no_longer_replaces_a_keyless_one() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut keyless = rec_json(1_000_000);
        keyless.as_object_mut().expect("对象").remove("sourceKey");
        keyless["note"] = json!("旧笔记");
        let sourced = rec_json(1_010_000);
        {
            let mut store = MatchStore::open(&file, opts());
            store.append_unique(&keyless).expect("旧记录");
            assert!(store.append_unique(&sourced).expect("落库"), "是新记录");
            assert_eq!(store.len(), 2);
        }
        let store = MatchStore::open(&file, opts());
        assert_eq!(store.len(), 2, "重放不顶替");
        assert_eq!(store.records[0].source_key, None);
        assert_eq!(store.records[0].note.as_deref(), Some("旧笔记"));
        assert_eq!(store.records[1].source_key.as_deref(), Some("m-1010000"));
        assert_eq!(store.records[1].note, None, "不继承旧记录的笔记");
    }

    /// CR-08 的前提：watcher 恒给会话目录键，实时对局落库时恒带 `sourceKey`（hm-core 开局时由会话键 +
    /// CREATE_GAME 时刻生成），所以删掉「同局升级」只影响旧构建留下的无键记录。
    #[test]
    fn live_tracker_records_always_carry_a_source_key() {
        use hm_core::log::power::PowerLogParser;
        use hm_core::log::tail::{split_catchup_log_lines, MAX_CATCHUP_LINE_CHARS};
        use hm_core::tracker::Tracker;
        use std::sync::Mutex;
        let input = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/golden/power/real-arena-underground-2026-09-10/input.log");
        let text = fs::read_to_string(&input).expect("读真实 Power.log 夹具");
        let sink: Arc<Mutex<Vec<MatchRecord>>> = Arc::default();
        let out = Arc::clone(&sink);
        let mut tracker = Tracker::new(Box::new(hm_core::test_support::NullCardsDb::default()))
            .with_on_match(Box::new(move |rec, _| out.lock().expect("锁").push(rec)));
        tracker.reset_session("Logs/Hearthstone_2026_09_10_21_35_00");
        let mut parser = PowerLogParser::new();
        for chunk in split_catchup_log_lines(&text, MAX_CATCHUP_LINE_CHARS).chunks(500) {
            let mut events = Vec::new();
            for line in chunk {
                parser.handle_line_into(line, &mut events);
            }
            tracker.feed_power_events(&events, false, false);
        }
        let records = sink.lock().expect("锁").clone();
        assert!(!records.is_empty(), "夹具里有一局");
        assert!(
            records
                .iter()
                .all(|r| r.source_key.as_deref().is_some_and(|k| !k.is_empty())),
            "{records:?}"
        );
    }

    /// TD-E-131：范围下标的不变量（归档下标只在归档缓存在时出现）破了就按同一句话 panic；
    /// 不再静默换成活动集第 0 条、空记录或「不命中」。
    #[test]
    fn slot_accessors_panic_on_a_broken_scope_invariant() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        fs::write(&file, "[]").expect("快照");
        write_archive_lines(&file, 2);
        let mut store = MatchStore::open(&file, opts());
        store.append_unique(&rec_json(10)).expect("活动集");
        let archived = store
            .scope(true)
            .into_iter()
            .find(|slot| matches!(slot, Slot::Archived(_)))
            .expect("有归档行");
        store.archive_cache = None;
        type Probe = fn(&MatchStore, Slot);
        let probes: [(&str, Probe); 4] = [
            ("slot_key", |s, slot| {
                let _ = s.slot_key(slot);
            }),
            ("slot_record", |s, slot| {
                let _ = s.slot_record(slot);
            }),
            ("slot_matches_key", |s, slot| {
                let _ = s.slot_matches_key(slot, "source:m-1", &[]);
            }),
            ("materialize", |s, slot| {
                let _ = s.materialize(&[slot]);
            }),
        ];
        for (name, probe) in probes {
            let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                probe(&store, archived);
            }));
            let payload = caught.expect_err(name);
            let message = payload
                .downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_default();
            assert!(message.contains("scope 保有归档缓存"), "{name}：{message}");
        }
    }

    /// TD-E-132：归档 stat 失败（权限 / 占用 / 路径非法）是读失败而不是「没有归档」：记归档读失败的 issue，
    /// 沿用最后已知的索引，不把「已归档 N 局」清零。
    #[test]
    fn archive_stat_failure_is_a_read_error_not_an_empty_archive() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        fs::write(&file, "[]").expect("快照");
        write_archive_lines(&file, 3);
        let mut store = MatchStore::open(&file, opts());
        assert_eq!(store.archived_count(), 3);
        store.archive_file = if cfg!(windows) {
            dir.path().join("bad?name.archive.jsonl")
        } else {
            let plain = dir.path().join("plain-file");
            fs::write(&plain, b"x").expect("普通文件");
            plain.join("matches.archive.jsonl")
        };
        let stat = fs::metadata(&store.archive_file).expect_err("夹具：stat 必失败");
        assert!(!is_not_found_error(&stat), "夹具：不是「不存在」：{stat:?}");
        assert_eq!(store.archived_count(), 3, "沿用最后已知的索引");
        let _ = store.view_page(50, None, true);
        assert!(
            store
                .issues()
                .iter()
                .any(|i| i.kind == StoreIssueKind::ReadError
                    && i.detail.as_deref() == Some("archive")
                    && i.error.is_some()),
            "{:?}",
            store.issues()
        );
    }
}

/// WP-4A（F1-03，R2）：对手原型回填 / 对阵矩阵的读写测试（单独成文件，免与本文件的大测试块冲突）。
#[cfg(test)]
#[path = "store_archetype_tests.rs"]
mod archetype_tests;

/// M-09（NEW-r13-host-02）：活动集去重键内存记忆的对拍 / 失效条件测试（单独成文件，免与本文件的大测试块冲突）。
#[cfg(test)]
#[path = "store_active_keys_tests.rs"]
mod active_keys_tests;
