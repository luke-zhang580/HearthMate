//! 战绩落库失败的受控重试，
//! 以及启动 catchup 的侧车补录队列。
//!
//! # `pending-matches.json` 的字节格式
//!
//! ```text
//! {"v":1,
//!  "pending":[{"record":{…},"context":{"catchup":false},"attempts":3}],
//!  "failed":[{"record":{…},"reason":"exhausted","at":1768478400000}]}
//! ```
//!
//! `reason` 三种：`invalid`（记录本身非法）/ `exhausted`（跨启动累计重试超限）/
//! `overflow`（队列超长，最旧的一条被挤出）。
//!
//! 可选 `catchupClearedMatches` 保存实际清除的活动 / 归档 / 待重试记录的紧凑身份，
//! 由既有清除事务与 pending 一起提交 / 回滚，备份恢复也随同一文件换代。
//! 新清除不按墙钟排除未知对局，避免时钟回拨误丢新局；身份兼容重算日期与来源碰撞。
//! 旧构建写的时间边界 `catchupClearedThrough` 不再读写，与身份集合同在时忽略。
//! 两个键都缺的文件沿用全部追赶。旧构建写的清除元数据——只有时间边界（无从知道清过哪些局），或身份集合的
//! `legacyThrough` 不是 `null`——按损坏处理：整份复制留底为 `.corrupt-*`（队列条目只留在留底里），按空队列、
//! 无清除边界重建，留底失败才拒写。身份集合非法、或时间边界不是旧构建会写的非负整数时拒写，保留原件。
//!
//! # 只有 `invalid` 是真的永久失败
//!
//! `exhausted` / `overflow` 的记录本身是好的，只是写盘故障（磁盘满 / 杀软独占 WAL）持续太久或
//! 积压太多。它们停在 `failed` 里「暂停重试」，但保留再投通道（[`revive_parked_matches`]）：
//! 下次启动、以及本会话任一次落库成功之后重新入队（尝试次数从 0 数）。截断只裁 `invalid`
//! （最近 50 条），这两类一条不丢。清空中断后的还原未完成（`RecoveryPending`）是等外部条件的
//! 拒写，不计入尝试次数（[`counts_toward_attempts`]）。
//!
//! 旧构建读新文件：字段与取值都没变，照常读；旧构建按旧口径把 `failed` 截到 50 条。
//!
//! # 一条不变量：读不确认就不许写
//!
//! spill 里的记录是**已经落库失败**的战绩，磁盘上没有第二份副本。启动瞬间的一次
//! I/O 故障（杀软独占 / 网络盘抖动）会让两个内存队列都是空的，照常回写就等于
//! 用空队列抹掉它们。因此 [`PendingMatchSpill::read`] 没能确认「磁盘内容已被安全保留」
//! 时置位拒写，此后 [`PendingMatchSpill::write`] 一律拒绝——既不覆盖也不删除。
//! 「全空即删」也不是 `write()` 的隐式副作用：空队列老老实实写成
//! `{"v":1,"pending":[],"failed":[]}`。

use std::path::{Path, PathBuf};

use hm_contract::types::{HostErrorVM, MatchRecord};
use hm_core::err_kind::{of_io, ErrKind};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::record::match_record_key;
use super::store::MatchStoreError;
use super::CatchupClearBoundary;
use crate::clock::Clock;
use crate::fs::{copy_corrupt, read_json_object_safe, write_json_atomic, AtomicWriteOptions};

/// spill 文件名。
pub const PENDING_MATCHES_FILE: &str = "pending-matches.json";
/// 重试队列上限；超出时最旧的一条转入 `failed`。
pub const MAX_PENDING_MATCH_WRITES: usize = 200;
/// 单条记录跨启动累计重试上限。
pub const MAX_MATCH_WRITE_ATTEMPTS: u32 = 40;
/// `failed` 里 `invalid` 只保留最近 N 条；可重投的两类不裁。
const MAX_FAILED_MATCH_WRITES: usize = 50;
/// 读盘未确认后 `write()` 拒写的可判别错误串。
pub const PENDING_SPILL_LOAD_FAILED: &str =
    "pending-spill-load-failed; refusing to overwrite pending-matches.json";

/// 落库上下文。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PendingContext {
    /// 是否来自冷启动 catchup。
    pub catchup: bool,
}

/// 一条待重投的战绩。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingMatchWrite {
    /// 原始记录。
    pub record: MatchRecord,
    /// 落库上下文。
    pub context: PendingContext,
    /// 已尝试落库次数（含上次进程内的）；spill 时随记录一起持久化。
    pub attempts: u32,
}

/// 永久失败的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FailedMatchReason {
    /// 记录本身非法。
    Invalid,
    /// 跨启动累计重试超限。
    Exhausted,
    /// 队列超长被挤出。
    Overflow,
}

impl FailedMatchReason {
    /// 记录本身是好的、只是写盘故障挤出来的（`exhausted` / `overflow`）：保留再投通道，截断不裁。
    #[must_use]
    pub fn is_retryable(self) -> bool {
        matches!(self, Self::Exhausted | Self::Overflow)
    }
}

/// 一条永久失败的战绩。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FailedMatchWrite {
    /// 原始记录。
    pub record: MatchRecord,
    /// 失败原因。
    pub reason: FailedMatchReason,
    /// 判定时刻（epoch ms）。
    pub at: i64,
}

/// 落库结果分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchDeliverOutcome {
    /// 成功。
    Ok,
    /// 可重试。
    Retry,
    /// 永久失败。
    Permanent,
}

/// 是否永久失败。
///
/// [`MatchStoreError::InvalidRecord`] 表示记录非法，重试无意义。
/// 其它异常（ENOSPC / EPERM / WAL 写失败）视为可重试。
#[must_use]
pub fn is_permanent_match_write_error(err: &MatchStoreError) -> bool {
    matches!(err, MatchStoreError::InvalidRecord)
}

/// 这次失败算不算一次尝试。
///
/// [`MatchStoreError::RecoveryPending`] 是「清空中断后的还原还没做完」的拒写：等的是外部条件
/// （杀软放手 / 权限恢复），根本没去写。旧实现每次拒写 +1，还原持续失败约 20 min 后这一局就
/// 被判 exhausted。
#[must_use]
pub fn counts_toward_attempts(err: &MatchStoreError) -> bool {
    !matches!(
        err,
        MatchStoreError::RecoveryPending(_) | MatchStoreError::AmbiguousWal
    )
}

/// 失败分类。
///
/// 不计次的失败（[`counts_toward_attempts`]）永远只是 `Retry`。
#[must_use]
pub fn classify_match_write_failure(
    err: &MatchStoreError,
    attempts_so_far: u32,
    max_attempts: u32,
) -> (MatchDeliverOutcome, Option<FailedMatchReason>) {
    if is_permanent_match_write_error(err) {
        return (
            MatchDeliverOutcome::Permanent,
            Some(FailedMatchReason::Invalid),
        );
    }
    if !counts_toward_attempts(err) {
        return (MatchDeliverOutcome::Retry, None);
    }
    if attempts_so_far.saturating_add(1) >= max_attempts {
        return (
            MatchDeliverOutcome::Permanent,
            Some(FailedMatchReason::Exhausted),
        );
    }
    (MatchDeliverOutcome::Retry, None)
}

/// 把 `failed` 里可重投的条目（[`FailedMatchReason::is_retryable`]）按原顺序取回重试队列。
///
/// 最多取 `room` 条（重试队列的剩余容量，免得一次挤爆队列、把更多条目推成 `overflow`）；
/// 取回的条目尝试次数从 0 数，`invalid` 与超出容量的原样留在 `failed`。
#[must_use]
pub fn revive_parked_matches(
    failed: &mut Vec<FailedMatchWrite>,
    room: usize,
) -> Vec<PendingMatchWrite> {
    let mut revived = Vec::new();
    if room == 0 || !failed.iter().any(|f| f.reason.is_retryable()) {
        return revived;
    }
    let mut kept = Vec::with_capacity(failed.len());
    for item in failed.drain(..) {
        if item.reason.is_retryable() && revived.len() < room {
            revived.push(PendingMatchWrite {
                record: item.record,
                context: PendingContext::default(),
                attempts: 0,
            });
        } else {
            kept.push(item);
        }
    }
    *failed = kept;
    revived
}

/// `failed` 落盘前的截断：`invalid` 只留最近 [`MAX_FAILED_MATCH_WRITES`] 条，可重投的一条不裁。
fn cap_failed(failed: &[FailedMatchWrite]) -> Vec<&FailedMatchWrite> {
    let invalid = failed.iter().filter(|f| !f.reason.is_retryable()).count();
    let mut excess = invalid.saturating_sub(MAX_FAILED_MATCH_WRITES);
    failed
        .iter()
        .filter(|f| {
            if excess > 0 && !f.reason.is_retryable() {
                excess -= 1;
                return false;
            }
            true
        })
        .collect()
}

/// 去重键：`sourceKey` 优先，不再全量 `JSON.stringify`。
#[must_use]
pub fn pending_match_key(record: &MatchRecord) -> String {
    match_record_key(record)
}

/// spill 文件的读结果。
#[derive(Debug, Default)]
pub struct PendingSpillRead {
    /// 待重投队列。
    pub pending: Vec<PendingMatchWrite>,
    /// 永久失败列表。
    pub failed: Vec<FailedMatchWrite>,
    /// 读盘问题，含已留底的损坏 / 旧构建文件；是否拒写看 [`PendingMatchSpill::write_blocked`]。
    pub error: Option<HostErrorVM>,
    /// 已留底的旧队列按空队列重建。
    pub(super) legacy_set_aside: bool,
}

/// 队列文件自己的问题（损坏、认不出、拒写）：没有系统错误可判类别。
pub(crate) fn spill_note(detail: impl Into<String>) -> HostErrorVM {
    HostErrorVM {
        kind: ErrKind::Other,
        detail: detail.into(),
    }
}

/// `pending-matches.json` 的读写。
#[derive(Debug)]
pub struct PendingMatchSpill {
    file: PathBuf,
    clock: Clock,
    /// 读盘未确认磁盘内容安全：本实例此后拒写。
    load_failed: bool,
    catchup_cleared_matches: Option<CatchupClearBoundary>,
}

fn is_record_like(v: &Value) -> bool {
    v.get("ts").and_then(Value::as_f64).is_some()
}

/// 清洗待重试项：只要求 `record.ts` 是数字，其余字段补缺省。
fn sanitize_pending(raw: &Value) -> Option<PendingMatchWrite> {
    let obj = raw.as_object()?;
    let record_value = obj.get("record")?;
    if !is_record_like(record_value) {
        return None;
    }
    // 此处不做完整战绩清洗，记录原样保留，落库时才清洗；
    // Rust 需要具体类型，因此按契约反序列化，失败即丢弃该条。
    let record: MatchRecord = serde_json::from_value(record_value.clone()).ok()?;
    let catchup = obj
        .get("context")
        .and_then(|c| c.get("catchup"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let attempts = obj
        .get("attempts")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .map_or(0, |n| n.floor().max(0.0) as u32);
    Some(PendingMatchWrite {
        record,
        context: PendingContext { catchup },
        attempts,
    })
}

/// 清洗失败项：`reason` 不认识时归到 `invalid`，`at` 非数字归 0。
fn sanitize_failed(raw: &Value) -> Option<FailedMatchWrite> {
    let obj = raw.as_object()?;
    let record_value = obj.get("record")?;
    if !is_record_like(record_value) {
        return None;
    }
    let record: MatchRecord = serde_json::from_value(record_value.clone()).ok()?;
    let reason = match obj.get("reason").and_then(Value::as_str) {
        Some("exhausted") => FailedMatchReason::Exhausted,
        Some("overflow") => FailedMatchReason::Overflow,
        _ => FailedMatchReason::Invalid,
    };
    let at = obj
        .get("at")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .map_or(0, |n| n as i64);
    Some(FailedMatchWrite { record, reason, at })
}

#[derive(Debug, Serialize)]
struct PendingMatchFile<'a> {
    v: i64,
    pending: &'a [PendingMatchWrite],
    failed: Vec<&'a FailedMatchWrite>,
    #[serde(
        rename = "catchupClearedMatches",
        skip_serializing_if = "Option::is_none"
    )]
    catchup_cleared_matches: Option<&'a CatchupClearBoundary>,
}

#[derive(Debug, thiserror::Error)]
enum PendingMetadataError {
    #[error("invalid catchup clear boundary (refusing to overwrite)")]
    Time,
    #[error("invalid catchup clear identities (refusing to overwrite)")]
    Identities,
    /// 旧构建写的：只有时间边界，或身份集合带 `legacyThrough`。读取器整份留底后按空队列重建。
    #[error("catchup clear boundary from an older build")]
    OlderBuild,
}

/// 读取与恢复预览共用；消费身份 JSON，避免再次克隆整个清除历史。
fn read_clear_metadata(
    map: &mut Map<String, Value>,
) -> Result<Option<CatchupClearBoundary>, PendingMetadataError> {
    if let Some(value) = map.remove("catchupClearedMatches") {
        let boundary = serde_json::from_value::<CatchupClearBoundary>(value)
            .map_err(|_| PendingMetadataError::Identities)?;
        if boundary.written_by_older_build() {
            return Err(PendingMetadataError::OlderBuild);
        }
        if !boundary.valid() {
            return Err(PendingMetadataError::Identities);
        }
        return Ok(Some(boundary));
    }
    match map.get("catchupClearedThrough") {
        None => Ok(None),
        // 旧构建只写非负整数；别的取值哪个构建都不会写，认不出。
        Some(through) if through.as_i64().is_some_and(|n| n >= 0) => {
            Err(PendingMetadataError::OlderBuild)
        }
        Some(_) => Err(PendingMetadataError::Time),
    }
}

fn has_spill_queue(map: &Map<String, Value>) -> bool {
    ["pending", "failed"]
        .iter()
        .any(|key| map.get(*key).is_some_and(Value::is_array))
}

fn decode_queue<T>(value: Option<&Value>, decode: fn(&Value) -> Option<T>) -> (Vec<T>, usize) {
    match value {
        None => (Vec::new(), 0),
        Some(Value::Array(rows)) => {
            let loaded: Vec<_> = rows.iter().filter_map(decode).collect();
            let rejected = rows.len() - loaded.len();
            (loaded, rejected)
        }
        Some(_) => (Vec::new(), 1),
    }
}

fn queue_value<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    // 早期无版本文件允许一侧为 null，另一侧仍须是数组。
    map.get(key)
        .filter(|value| map.contains_key("v") || !value.is_null())
}

/// 分类队列头和清除元数据。现行文件含不可恢复的条目时，确认前拒收整包。
pub(crate) fn classify_spill_metadata(
    mut value: Value,
) -> crate::fs::backup_verify::PendingMetadata {
    use crate::fs::backup_verify::PendingMetadata;
    let Some(map) = value.as_object_mut().filter(|map| has_spill_queue(map)) else {
        return PendingMetadata::Reject;
    };
    match read_clear_metadata(map) {
        Ok(_)
            if decode_queue(queue_value(map, "pending"), sanitize_pending).1 == 0
                && decode_queue(queue_value(map, "failed"), sanitize_failed).1 == 0 =>
        {
            PendingMetadata::Load
        }
        Ok(_) => PendingMetadata::Reject,
        Err(PendingMetadataError::OlderBuild) => PendingMetadata::SetAside,
        Err(_) => PendingMetadata::Reject,
    }
}

impl PendingMatchSpill {
    /// 绑定一个 spill 文件。
    #[must_use]
    pub fn new(file: &Path, clock: Clock) -> Self {
        Self {
            file: file.to_path_buf(),
            clock,
            load_failed: false,
            catchup_cleared_matches: None,
        }
    }

    /// spill 文件路径。
    #[must_use]
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// 本实例是否已进入拒写模式。
    #[must_use]
    pub fn write_blocked(&self) -> bool {
        self.load_failed
    }

    pub(crate) fn block_writes(&mut self) {
        self.load_failed = true;
    }

    /// 仅在包含 pending 文件的清除事务提交成功后更新内存镜像。
    pub(crate) fn set_clear_boundary(&mut self, boundary: CatchupClearBoundary) {
        self.catchup_cleared_matches = Some(boundary);
    }

    pub(crate) fn next_clear_boundary(&self) -> CatchupClearBoundary {
        self.catchup_cleared_matches
            .clone()
            .unwrap_or_else(CatchupClearBoundary::new)
    }

    pub(crate) fn was_cleared(&self, record: &MatchRecord) -> bool {
        self.catchup_cleared_matches
            .as_ref()
            .is_some_and(|boundary| boundary.contains(record))
    }

    /// 读队列。任何「没能确认磁盘内容已被安全保留」的情形都置位拒写。
    pub fn read(&mut self) -> PendingSpillRead {
        let existed = self.file.exists();
        let mut error: Option<HostErrorVM> = None;
        let mut legacy_set_aside = false;
        let raw = read_json_object_safe(&self.file, &self.clock);
        if let Some(io_error) = raw.read_error {
            // I/O 故障不等于内容损坏：fsSafe 刻意保留了原文件，这里必须一起把写盘闸门关上。
            self.load_failed = true;
            error = Some(HostErrorVM {
                kind: of_io(&io_error),
                detail: io_error.to_string(),
            });
        }
        if let Some(info) = raw.corrupt {
            error = Some(spill_note(self.note_corrupt_backup(info.backup.as_deref())));
        }
        let mut map = raw.value;
        self.catchup_cleared_matches = match read_clear_metadata(&mut map) {
            Ok(identities) => identities,
            // 旧构建写的文件总带队列；没有队列的交给下面「认不出」的判定。
            Err(PendingMetadataError::OlderBuild) => {
                if has_spill_queue(&map) {
                    // 与损坏同口径整份复制留底（含队列条目）；可写才按空队列重建，拒写时队列照常读进内存。
                    let backup = copy_corrupt(&self.file, &self.clock);
                    error = Some(spill_note(self.note_corrupt_backup(backup.as_deref())));
                    if !self.load_failed {
                        legacy_set_aside = true;
                        map.clear();
                    }
                }
                None
            }
            Err(invalid) => {
                self.load_failed = true;
                error = Some(spill_note(invalid.to_string()));
                None
            }
        };
        let (pending, bad_pending) = decode_queue(queue_value(&map, "pending"), sanitize_pending);
        let (failed, bad_failed) = decode_queue(queue_value(&map, "failed"), sanitize_failed);
        if error.is_none() && bad_pending + bad_failed > 0 {
            self.load_failed = true;
            error = Some(spill_note(format!(
                "invalid pending queue data ({bad_pending} pending, {bad_failed} failed; refusing to overwrite)"
            )));
        }
        // 根是合法对象但两个队列都不在：内容无法识别且没被备份过，同样不得覆盖。
        if existed && error.is_none() && !has_spill_queue(&map) {
            self.load_failed = true;
            error = Some(spill_note(
                "unrecognized spill file (refusing to overwrite)",
            ));
        }
        PendingSpillRead {
            pending,
            failed,
            error,
            legacy_set_aside,
        }
    }

    /// 留底结果写成读结果的提示。留底成功（改名或复制为 `.corrupt-*`）才允许后续覆盖；
    /// 留底失败则原件还在原地、没有副本，本实例拒写。
    fn note_corrupt_backup(&mut self, backup: Option<&Path>) -> String {
        let Some(backup) = backup else {
            self.load_failed = true;
            return "corrupt spill file (backup failed; refusing to overwrite)".into();
        };
        let name = backup
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        format!("corrupt spill file (backed up as {name})")
    }

    /// 写队列；返回错误（成功 `None`）。
    ///
    /// 空队列写成空的 v1 文件，不再隐式删档。
    pub fn write(
        &mut self,
        pending: &[PendingMatchWrite],
        failed: &[FailedMatchWrite],
    ) -> Option<HostErrorVM> {
        if self.load_failed {
            return Some(spill_note(PENDING_SPILL_LOAD_FAILED));
        }
        let body = PendingMatchFile {
            v: 1,
            pending,
            failed: cap_failed(failed),
            catchup_cleared_matches: self.catchup_cleared_matches.as_ref(),
        };
        write_json_atomic(&self.file, &body, None, AtomicWriteOptions::durable())
            .err()
            .map(|e| {
                let mut error = e.host_error();
                error.detail = error.detail.chars().take(200).collect();
                error
            })
    }
}

/* ────────────────── 启动 catchup 的侧车补录队列 ────────────────── */

/// 启动 catchup 时侧车尚未就绪；只补最近结束、且缺分数的对局。
pub const SIDECAR_ENRICH_MAX_AGE_MS: i64 = 10 * 60 * 1000;
/// 补录队列上限。
pub const SIDECAR_ENRICH_PENDING_CAP: usize = 20;

/// 补录种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SidecarEnrichKind {
    /// 战棋 MMR。
    Bg,
    /// 战棋 Duo 分（内存里与单人分是两个字段；旧数据没有这个值，读旧队列不受影响）。
    Bgduo,
    /// 构筑段位。
    Ladder,
}

/// 一条待补录。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingSidecarEnrichment {
    /// 记录键（[`match_record_key`]）。
    pub key: String,
    /// 补哪一种分数。
    pub kind: SidecarEnrichKind,
    /// 赛制。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format_type: Option<String>,
    /// 入队时刻（epoch ms）。**缺省视为过期**——补录窗口内的条目一律打时间戳。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enqueued_at: Option<i64>,
}

/// 入队打时间戳：已带 `enqueuedAt` 的原样保留。
#[must_use]
pub fn stamp_sidecar_enrichment(
    mut item: PendingSidecarEnrichment,
    now_ms: i64,
) -> PendingSidecarEnrichment {
    if item.enqueued_at.is_none() {
        item.enqueued_at = Some(now_ms);
    }
    item
}

/// 出队前按补录窗口分流。
///
/// 入队有 10 分钟窗口、出队却完全不看时间的话，一条两小时前的战棋对局会被后来某一帧
/// 读到的 MMR 补写上去，且「已有值不覆盖」让这个错值永久固化。窗口口径必须入队出队一致：
/// **超时直接丢弃**，而不是无限期保留。
#[must_use]
pub fn partition_sidecar_enrichment(
    queue: &[PendingSidecarEnrichment],
    now_ms: i64,
    max_age_ms: i64,
) -> (Vec<PendingSidecarEnrichment>, Vec<PendingSidecarEnrichment>) {
    let mut live = Vec::new();
    let mut expired = Vec::new();
    for item in queue {
        let fresh = item
            .enqueued_at
            .is_some_and(|at| at <= now_ms && now_ms.saturating_sub(at) < max_age_ms);
        if fresh {
            live.push(item.clone());
        } else {
            expired.push(item.clone());
        }
    }
    (live, expired)
}

/// 结束不足 10 分钟且对应分数缺失才登记。
#[must_use]
pub fn should_enqueue_sidecar_enrichment(
    ended_at: i64,
    now_ms: i64,
    kind: SidecarEnrichKind,
    bg_rating: Option<i64>,
    rank: Option<&hm_contract::types::RankMedal>,
) -> bool {
    let age = now_ms.saturating_sub(ended_at);
    if !(0..SIDECAR_ENRICH_MAX_AGE_MS).contains(&age) {
        return false;
    }
    match kind {
        SidecarEnrichKind::Bg | SidecarEnrichKind::Bgduo => !bg_rating.is_some_and(|n| n > 0),
        SidecarEnrichKind::Ladder => rank.is_none(),
    }
}

/// 同 key 不重复；超出上限丢最旧。
#[must_use]
pub fn enqueue_pending_sidecar_enrichment(
    list: &[PendingSidecarEnrichment],
    item: PendingSidecarEnrichment,
    cap: usize,
) -> Vec<PendingSidecarEnrichment> {
    if list.iter().any(|row| row.key == item.key) {
        return list.to_vec();
    }
    let mut next = list.to_vec();
    next.push(item);
    if next.len() > cap {
        let drop = next.len() - cap;
        next.drain(..drop);
    }
    next
}

/// 对局结束时刻的补录种类：战棋类为 bg，其余为 ladder。
#[must_use]
pub fn sidecar_enrich_kind(game_type: Option<&str>) -> SidecarEnrichKind {
    if hm_contract::game_type::is_battlegrounds_duo(game_type) {
        SidecarEnrichKind::Bgduo
    } else if hm_contract::game_type::is_battlegrounds_type(game_type) {
        SidecarEnrichKind::Bg
    } else {
        SidecarEnrichKind::Ladder
    }
}

/// 这一局该不该带天梯段位：只有天梯（`GT_RANKED`）的标准 / 狂野局。
///
/// 内存里的段位只有标准 / 狂野两档天梯徽章（[`hm_contract::types::RankDetail`]）。竞技场 / 休闲 /
/// 乱斗 / 好友 / 练习局没有段位可言，写进去就是「此刻的天梯徽章」冒充这局的段位——段位折线
/// 打完一局竞技场（日志赛制 `FT_WILD`）就换成由竞技场局组成的「狂野」线；幻变（`FT_TWIST`）/
/// 经典（`FT_CLASSIC`）天梯各有自己的徽章、内存没读，写标准徽章同样是错值。缺赛制的判不出档，也不写。
#[must_use]
pub fn ladder_rank_applies(game_type: Option<&str>, format_type: Option<&str>) -> bool {
    use hm_contract::game_type::{FormatType, GameType};
    GameType::Ranked.is(game_type)
        && matches!(
            FormatType::of(format_type),
            Some(FormatType::Standard | FormatType::Wild)
        )
}

/// 这一局落库时要补哪一种侧车分数：战棋按单人 / Duo 补 MMR，天梯标准 / 狂野局补段位，
/// 其余模式（竞技场 / 休闲 / 乱斗 / 好友 / 幻变 / 经典…）什么都不补——既不叠当前帧，也不进补录队列。
#[must_use]
pub fn sidecar_enrich_kind_for(
    game_type: Option<&str>,
    format_type: Option<&str>,
) -> Option<SidecarEnrichKind> {
    match sidecar_enrich_kind(game_type) {
        SidecarEnrichKind::Ladder => {
            ladder_rank_applies(game_type, format_type).then_some(SidecarEnrichKind::Ladder)
        }
        bg => Some(bg),
    }
}

/// 按赛制取段位：狂野局取 `wild`、标准局取 `standard`。
///
/// 不再「缺哪个退另一个」——狂野局没读到狂野徽章时退标准徽章，落库后标签写「狂野」、
/// 数值却是标准天梯；宁可这一局缺段位（补录窗口内还会再试），也不写别的天梯的徽章。
/// 标准 / 狂野以外的赛制一律不取。
#[must_use]
pub fn rank_for_format(
    detail: Option<&hm_contract::types::RankDetail>,
    format_type: Option<&str>,
) -> Option<hm_contract::types::RankMedal> {
    use hm_contract::game_type::FormatType;
    let detail = detail?;
    match FormatType::of(format_type)? {
        FormatType::Wild => detail.wild.clone(),
        FormatType::Standard => detail.standard.clone(),
        FormatType::Classic | FormatType::Twist => None,
    }
}

/// 这一局落库前能不能叠「当前」内存帧的分数。
///
/// 实时局一律可以。追赶重放的是**历史**对局：
/// 内存帧是此刻的分数，只有结束不足补录窗口（[`SIDECAR_ENRICH_MAX_AGE_MS`]）的那几局
/// 才可信——否则每次冷启动都会把当前 MMR 写进几天前的战棋局，而重放合并「新字段覆盖旧字段」
/// 会让错值逐次漂移。窗口与补录队列同口径。
#[must_use]
pub fn sidecar_enrich_allowed(ended_at: i64, now_ms: i64, catchup: bool) -> bool {
    !catchup || (0..SIDECAR_ENRICH_MAX_AGE_MS).contains(&now_ms.saturating_sub(ended_at))
}

/// 按对局模式取内存帧里的战棋分（HDT 口径 `IsBattlegroundsDuosMatch ? DuosRating : Rating`）。
#[must_use]
pub fn bg_rating_for(
    kind: SidecarEnrichKind,
    bg_rating: Option<i64>,
    bg_duos_rating: Option<i64>,
) -> Option<i64> {
    match kind {
        SidecarEnrichKind::Bgduo => bg_duos_rating,
        _ => bg_rating,
    }
}

/// 落库前叠内存帧的 `bgRating` / `rank`。返回是否改了记录。
///
/// - 战棋：`bg_rating > 0` 才写，夹到 `0..=30000`；Duo 局由调用方传 Duo 分（见 [`bg_rating_for`]）；
/// - 天梯标准 / 狂野局：按赛制取段位徽章；
/// - 其余模式（竞技场 / 休闲 / 乱斗 / 好友 / 幻变…）不写，
///   防止把当前天梯徽章带入不适用的对局。
pub fn enrich_match_from_sidecar(
    record: &mut MatchRecord,
    bg_rating: Option<i64>,
    rank_detail: Option<&hm_contract::types::RankDetail>,
) -> bool {
    match sidecar_enrich_kind_for(record.game_type.as_deref(), record.format_type.as_deref()) {
        None => false,
        Some(SidecarEnrichKind::Bg | SidecarEnrichKind::Bgduo) => {
            let Some(rating) = bg_rating.filter(|r| *r > 0) else {
                return false;
            };
            record.bg_rating = Some(rating.clamp(0, 30_000));
            true
        }
        Some(SidecarEnrichKind::Ladder) => {
            let Some(medal) = rank_for_format(rank_detail, record.format_type.as_deref()) else {
                return false;
            };
            record.rank = Some(medal);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rec(ts: i64) -> MatchRecord {
        MatchRecord {
            ts,
            result: "WON".to_string(),
            ..MatchRecord::default()
        }
    }

    fn pending(ts: i64) -> PendingMatchWrite {
        PendingMatchWrite {
            record: rec(ts),
            context: PendingContext { catchup: true },
            attempts: 2,
        }
    }

    /// Duo 局取 Duo 分，单人局取单人分；旧队列里的 "bg" 照常解析。
    #[test]
    fn duo_matches_take_duos_rating() {
        let kind = sidecar_enrich_kind(Some("GT_BATTLEGROUNDS_DUO"));
        assert_eq!(kind, SidecarEnrichKind::Bgduo);
        assert_eq!(bg_rating_for(kind, Some(6100), Some(4200)), Some(4200));
        let solo = sidecar_enrich_kind(Some("GT_BATTLEGROUNDS"));
        assert_eq!(bg_rating_for(solo, Some(6100), Some(4200)), Some(6100));
        let mut record = MatchRecord {
            game_type: Some("GT_BATTLEGROUNDS_DUO".into()),
            ..rec(1)
        };
        assert!(enrich_match_from_sidecar(
            &mut record,
            bg_rating_for(kind, Some(6100), Some(4200)),
            None
        ));
        assert_eq!(record.bg_rating, Some(4200));
        let old: SidecarEnrichKind = serde_json::from_value(json!("bg")).expect("旧值");
        assert_eq!(old, SidecarEnrichKind::Bg);
    }

    #[test]
    fn empty_queue_writes_an_empty_v1_file() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join(PENDING_MATCHES_FILE);
        let mut spill = PendingMatchSpill::new(&file, Clock::Fixed(1));
        assert!(spill.write(&[], &[]).is_none());
        let text = std::fs::read_to_string(&file).expect("读回");
        assert_eq!(text, r#"{"v":1,"pending":[],"failed":[]}"#);
    }

    #[test]
    fn round_trip_preserves_attempts() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join(PENDING_MATCHES_FILE);
        let mut spill = PendingMatchSpill::new(&file, Clock::Fixed(1));
        assert!(spill.write(&[pending(7)], &[]).is_none());
        let mut reader = PendingMatchSpill::new(&file, Clock::Fixed(1));
        let read = reader.read();
        assert!(read.error.is_none());
        assert_eq!(read.pending, vec![pending(7)]);
    }

    #[test]
    fn unrecognized_file_blocks_writes() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join(PENDING_MATCHES_FILE);
        std::fs::write(&file, json!({ "something": 1 }).to_string()).expect("写");
        let mut spill = PendingMatchSpill::new(&file, Clock::Fixed(1));
        let read = spill.read();
        assert!(read.error.is_some());
        assert!(spill.write_blocked());
        assert_eq!(
            spill.write(&[], &[]),
            Some(spill_note(PENDING_SPILL_LOAD_FAILED)),
            "拒写模式下既不覆盖也不删除"
        );
        assert!(file.exists());
    }

    /// 旧构建写的两种清除元数据：只有时间边界；身份集合带迁移来的时间下限（`legacyThrough`）。
    /// 两份都带一条待重投、一条暂停重试的队列条目。
    fn older_build_spills() -> [Value; 2] {
        let mut identities = CatchupClearBoundary::new();
        identities.remember(&MatchRecord {
            source_key: Some("cleared-before-upgrade".into()),
            ..rec(3)
        });
        let mut identities = serde_json::to_value(identities).expect("身份集合");
        identities["legacyThrough"] = json!(1_600_000_000_000_i64);
        let time_only = json!({
            "v": 1,
            "pending": [pending(7)],
            "failed": [{"record": rec(8), "reason": "overflow", "at": 1}],
            "catchupClearedThrough": 1_700_000_000_000_i64,
        });
        let mut with_identities = time_only.clone();
        with_identities["catchupClearedMatches"] = identities;
        [time_only, with_identities]
    }

    /// 整份复制留底（含队列条目），按空队列、无清除边界重建，提示与损坏同形，之后照常写盘。
    fn assert_set_aside_and_rebuilt(body: &Value) {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join(PENDING_MATCHES_FILE);
        let original = body.to_string();
        std::fs::write(&file, &original).expect("旧构建的队列文件");
        let mut spill = PendingMatchSpill::new(&file, Clock::Fixed(42));
        let read = spill.read();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("pending-matches.json.corrupt-42"))
                .ok()
                .as_deref(),
            Some(original.as_str()),
            "整份留底"
        );
        assert_eq!(
            read.error,
            Some(spill_note(
                "corrupt spill file (backed up as pending-matches.json.corrupt-42)"
            ))
        );
        assert!(!spill.write_blocked(), "留底成功即可覆盖：{original}");
        assert!(
            read.pending.is_empty() && read.failed.is_empty(),
            "按空队列重建"
        );
        assert!(spill.write(&[pending(9)], &[]).is_none(), "之后照常写盘");
        let text = std::fs::read_to_string(&file).expect("读回");
        assert!(!text.contains("catchupCleared"), "不带清除边界：{text}");
        let reread = PendingMatchSpill::new(&file, Clock::Fixed(43)).read();
        assert!(reread.error.is_none(), "{:?}", reread.error);
        assert_eq!(reread.pending, vec![pending(9)]);
    }

    /// 旧构建只写了时间边界，无从知道清过哪些局：留底后重建，不再拒写。
    #[test]
    fn older_build_time_boundary_is_set_aside_and_rebuilt() {
        let [time_only, _] = older_build_spills();
        assert_set_aside_and_rebuilt(&time_only);
    }

    /// 旧构建的身份集合带着本构建不再认的时间下限：同上。
    #[test]
    fn older_build_legacy_through_is_set_aside_and_rebuilt() {
        let [_, with_identities] = older_build_spills();
        assert_set_aside_and_rebuilt(&with_identities);
    }

    /// 留底失败：原件还在原地、没有副本，与损坏同口径拒写，既不覆盖也不删除；队列照常读进内存。
    #[test]
    fn older_build_spill_stays_blocked_when_backup_fails() {
        for body in older_build_spills() {
            let dir = tempfile::tempdir().expect("临时目录");
            let file = dir.path().join(PENDING_MATCHES_FILE);
            let original = body.to_string();
            std::fs::write(&file, &original).expect("旧构建的队列文件");
            // 占住备份名，让复制留底失败
            std::fs::create_dir(dir.path().join("pending-matches.json.corrupt-42")).expect("占位");
            let mut spill = PendingMatchSpill::new(&file, Clock::Fixed(42));
            let read = spill.read();
            assert_eq!(
                read.error,
                Some(spill_note(
                    "corrupt spill file (backup failed; refusing to overwrite)"
                )),
                "{original}"
            );
            assert!(spill.write_blocked());
            assert_eq!(read.pending, vec![pending(7)]);
            assert_eq!(read.failed.len(), 1);
            assert_eq!(
                spill.write(&[], &[]),
                Some(spill_note(PENDING_SPILL_LOAD_FAILED))
            );
            assert_eq!(std::fs::read_to_string(&file).expect("原件"), original);
        }
    }

    #[test]
    fn failed_list_is_capped_to_the_newest() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join(PENDING_MATCHES_FILE);
        let mut spill = PendingMatchSpill::new(&file, Clock::Fixed(1));
        let failed: Vec<FailedMatchWrite> = (0..60)
            .map(|i| FailedMatchWrite {
                record: rec(i),
                reason: FailedMatchReason::Invalid,
                at: i,
            })
            .collect();
        assert!(spill.write(&[], &failed).is_none());
        let read = PendingMatchSpill::new(&file, Clock::Fixed(1)).read();
        assert_eq!(read.failed.len(), MAX_FAILED_MATCH_WRITES);
        assert_eq!(read.failed[0].record.ts, 10, "invalid 保留最近 50 条");
    }

    /// `failed` 截断只裁 `invalid`。exhausted / overflow 是写盘故障挤出来的合法战绩、
    /// 下次启动还要重投，旧实现一律只留最近 50 条，第 51 条起最旧的永久丢失。
    #[test]
    fn failed_cap_never_drops_retryable_entries() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join(PENDING_MATCHES_FILE);
        let mut spill = PendingMatchSpill::new(&file, Clock::Fixed(1));
        let failed: Vec<FailedMatchWrite> = (0..180)
            .map(|i| FailedMatchWrite {
                record: rec(i),
                reason: match i % 3 {
                    0 => FailedMatchReason::Invalid,
                    1 => FailedMatchReason::Exhausted,
                    _ => FailedMatchReason::Overflow,
                },
                at: i,
            })
            .collect();
        assert!(spill.write(&[], &failed).is_none());
        let read = PendingMatchSpill::new(&file, Clock::Fixed(1)).read();
        let count =
            |reason: FailedMatchReason| read.failed.iter().filter(|f| f.reason == reason).count();
        assert_eq!(
            count(FailedMatchReason::Exhausted),
            60,
            "exhausted 一条不丢"
        );
        assert_eq!(count(FailedMatchReason::Overflow), 60, "overflow 一条不丢");
        assert_eq!(
            count(FailedMatchReason::Invalid),
            MAX_FAILED_MATCH_WRITES,
            "invalid 仍只留最近 50 条"
        );
        let oldest_invalid = read
            .failed
            .iter()
            .find(|f| f.reason == FailedMatchReason::Invalid)
            .map(|f| f.record.ts);
        assert_eq!(oldest_invalid, Some(30), "裁掉的是最旧的 10 条 invalid");
        let ts: Vec<i64> = read.failed.iter().map(|f| f.record.ts).collect();
        assert!(ts.windows(2).all(|w| w[0] < w[1]), "保持原顺序：{ts:?}");
    }

    /// 取回可重投的条目按原顺序、不超过剩余容量，尝试次数从 0 数；`invalid` 留在原处。
    #[test]
    fn revive_parked_takes_retryable_entries_up_to_room() {
        let failed_row = |ts: i64, reason: FailedMatchReason| FailedMatchWrite {
            record: rec(ts),
            reason,
            at: ts,
        };
        let mut failed = vec![
            failed_row(1, FailedMatchReason::Invalid),
            failed_row(2, FailedMatchReason::Exhausted),
            failed_row(3, FailedMatchReason::Overflow),
            failed_row(4, FailedMatchReason::Exhausted),
        ];
        let revived = revive_parked_matches(&mut failed, 2);
        let ts: Vec<i64> = revived.iter().map(|p| p.record.ts).collect();
        assert_eq!(ts, vec![2, 3]);
        assert!(revived
            .iter()
            .all(|p| p.attempts == 0 && !p.context.catchup));
        let left: Vec<i64> = failed.iter().map(|f| f.record.ts).collect();
        assert_eq!(left, vec![1, 4], "invalid 与超出容量的留下");
        assert!(revive_parked_matches(&mut failed, 0).is_empty());
        assert_eq!(revive_parked_matches(&mut failed, 10).len(), 1);
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].reason, FailedMatchReason::Invalid);
    }

    /// 清空中断后的还原未完成（`RecoveryPending`）是等外部条件的拒写，不是一次失败的写入，
    /// 不得把这一局推向 exhausted。
    #[test]
    fn recovery_pending_never_exhausts() {
        for err in [
            MatchStoreError::RecoveryPending("journal: read: busy".into()),
            MatchStoreError::AmbiguousWal,
        ] {
            for attempts in [
                0,
                MAX_MATCH_WRITE_ATTEMPTS - 1,
                MAX_MATCH_WRITE_ATTEMPTS * 10,
            ] {
                assert_eq!(
                    classify_match_write_failure(&err, attempts, MAX_MATCH_WRITE_ATTEMPTS),
                    (MatchDeliverOutcome::Retry, None),
                    "attempts={attempts}"
                );
            }
        }
    }

    #[test]
    fn classify_splits_permanent_from_retryable() {
        let invalid = MatchStoreError::InvalidRecord;
        assert_eq!(
            classify_match_write_failure(&invalid, 0, MAX_MATCH_WRITE_ATTEMPTS).0,
            MatchDeliverOutcome::Permanent
        );
        let io = MatchStoreError::Unprotected;
        assert_eq!(
            classify_match_write_failure(&io, 0, MAX_MATCH_WRITE_ATTEMPTS).0,
            MatchDeliverOutcome::Retry
        );
        assert_eq!(
            classify_match_write_failure(
                &io,
                MAX_MATCH_WRITE_ATTEMPTS - 1,
                MAX_MATCH_WRITE_ATTEMPTS
            ),
            (
                MatchDeliverOutcome::Permanent,
                Some(FailedMatchReason::Exhausted)
            )
        );
    }

    #[test]
    fn sidecar_window_is_symmetric() {
        let now = 1_000_000i64;
        let item = |at: Option<i64>| PendingSidecarEnrichment {
            key: format!("k{at:?}"),
            kind: SidecarEnrichKind::Bg,
            format_type: None,
            enqueued_at: at,
        };
        let queue = vec![
            item(Some(now - 1)),
            item(Some(now - SIDECAR_ENRICH_MAX_AGE_MS)),
            item(None),
            item(Some(now + 5)),
        ];
        let (live, expired) = partition_sidecar_enrichment(&queue, now, SIDECAR_ENRICH_MAX_AGE_MS);
        assert_eq!(live.len(), 1, "只有窗口内的活着");
        assert_eq!(expired.len(), 3, "超时 / 无时间戳 / 未来时刻都丢弃");
    }

    #[test]
    fn enqueue_dedupes_and_drops_oldest() {
        let mk = |k: &str| PendingSidecarEnrichment {
            key: k.to_string(),
            kind: SidecarEnrichKind::Ladder,
            format_type: None,
            enqueued_at: Some(0),
        };
        let mut list = Vec::new();
        for i in 0..25 {
            list = enqueue_pending_sidecar_enrichment(
                &list,
                mk(&format!("k{i}")),
                SIDECAR_ENRICH_PENDING_CAP,
            );
        }
        assert_eq!(list.len(), SIDECAR_ENRICH_PENDING_CAP);
        assert_eq!(list[0].key, "k5");
        let same = enqueue_pending_sidecar_enrichment(&list, mk("k5"), SIDECAR_ENRICH_PENDING_CAP);
        assert_eq!(same.len(), SIDECAR_ENRICH_PENDING_CAP, "同 key 不重复入队");
    }

    /// 落库前叠内存帧——战棋写 MMR（夹上限），其余按赛制取段位。
    #[test]
    fn enrich_writes_bg_rating_or_rank_by_kind() {
        use hm_contract::types::{RankDetail, RankMedal};
        let medal = |league: i64| RankMedal {
            league: Some(league),
            stars: Some(3),
            legend: None,
            star_scale: Some(50),
        };
        let detail = RankDetail {
            standard: Some(medal(5)),
            wild: Some(medal(2)),
        };
        let mut bg = rec(1);
        bg.game_type = Some("GT_BATTLEGROUNDS".into());
        assert!(enrich_match_from_sidecar(
            &mut bg,
            Some(45_000),
            Some(&detail)
        ));
        assert_eq!(bg.bg_rating, Some(30_000), "夹到 30000");
        assert!(bg.rank.is_none(), "战棋不写段位");
        let mut bg0 = rec(2);
        bg0.game_type = Some("GT_BATTLEGROUNDS_FRIENDLY".into());
        assert!(
            !enrich_match_from_sidecar(&mut bg0, Some(0), None),
            "0 分不算读到"
        );
        assert!(bg0.bg_rating.is_none());

        let mut ranked = rec(3);
        ranked.game_type = Some("GT_RANKED".into());
        ranked.format_type = Some("FT_WILD".into());
        assert!(enrich_match_from_sidecar(
            &mut ranked,
            Some(6000),
            Some(&detail)
        ));
        assert_eq!(ranked.rank, Some(medal(2)), "狂野取 wild");
        assert!(ranked.bg_rating.is_none(), "天梯不写 MMR");
        let only_std = RankDetail {
            standard: Some(medal(5)),
            wild: None,
        };
        // 狂野局缺狂野徽章时不再退标准徽章（落库后标签「狂野」、数值却是标准天梯）
        assert_eq!(
            rank_for_format(Some(&only_std), Some("FT_WILD")),
            None,
            "缺 wild 不退 standard"
        );
        assert_eq!(
            rank_for_format(Some(&only_std), Some("FT_STANDARD")),
            Some(medal(5))
        );
        assert_eq!(rank_for_format(None, Some("FT_STANDARD")), None);
    }

    /// 只有天梯标准 / 狂野局写段位；竞技场 / 休闲 / 乱斗 / 好友 / 练习与幻变 / 经典天梯
    /// 既不叠当前帧的天梯徽章，也不进补录队列（旧实现一律按 `Ladder` 写「此刻的标准 / 狂野徽章」）。
    #[test]
    fn only_ranked_standard_or_wild_takes_a_rank() {
        use hm_contract::types::{RankDetail, RankMedal};
        let medal = |stars: i64| RankMedal {
            league: Some(5),
            stars: Some(stars),
            legend: None,
            star_scale: Some(50),
        };
        let detail = RankDetail {
            standard: Some(medal(46)),
            wild: Some(medal(12)),
        };
        let with = |gt: &str, ft: Option<&str>| MatchRecord {
            game_type: Some(gt.to_string()),
            format_type: ft.map(str::to_string),
            ..rec(1)
        };
        for (gt, ft) in [
            ("GT_ARENA", Some("FT_WILD")),
            ("GT_UNDERGROUND_ARENA", Some("FT_WILD")),
            ("GT_CASUAL", Some("FT_STANDARD")),
            ("GT_TAVERNBRAWL", Some("FT_WILD")),
            ("GT_VS_FRIEND", Some("FT_STANDARD")),
            ("GT_VS_AI", Some("FT_STANDARD")),
            ("GT_RANKED", Some("FT_TWIST")),
            ("GT_RANKED", Some("FT_CLASSIC")),
            ("GT_RANKED", None),
        ] {
            let mut r = with(gt, ft);
            assert!(
                !enrich_match_from_sidecar(&mut r, Some(6000), Some(&detail)),
                "{gt} / {ft:?} 不该叠段位"
            );
            assert!(r.rank.is_none(), "{gt} / {ft:?} 落库不得带段位");
            assert!(r.bg_rating.is_none(), "{gt} / {ft:?} 也不写 MMR");
            assert_eq!(
                sidecar_enrich_kind_for(Some(gt), ft),
                None,
                "{gt} / {ft:?} 不进补录队列"
            );
            assert!(!ladder_rank_applies(Some(gt), ft));
        }
        let mut std_ranked = with("GT_RANKED", Some("FT_STANDARD"));
        assert!(enrich_match_from_sidecar(
            &mut std_ranked,
            None,
            Some(&detail)
        ));
        assert_eq!(std_ranked.rank, Some(medal(46)), "标准天梯取标准徽章");
        let mut wild_ranked = with("GT_RANKED", Some("FT_WILD"));
        assert!(enrich_match_from_sidecar(
            &mut wild_ranked,
            None,
            Some(&detail)
        ));
        assert_eq!(wild_ranked.rank, Some(medal(12)), "狂野天梯取狂野徽章");
        assert_eq!(
            sidecar_enrich_kind_for(Some("GT_RANKED"), Some("FT_WILD")),
            Some(SidecarEnrichKind::Ladder)
        );
        // 战棋照旧按单人 / Duo 补 MMR，与赛制无关
        assert_eq!(
            sidecar_enrich_kind_for(Some("GT_BATTLEGROUNDS"), Some("FT_WILD")),
            Some(SidecarEnrichKind::Bg)
        );
        assert_eq!(
            sidecar_enrich_kind_for(Some("GT_BATTLEGROUNDS_DUO"), None),
            Some(SidecarEnrichKind::Bgduo)
        );
    }

    /// 补录窗口的时刻差不溢出（宿主传进来的是 tracker 的原始时刻，没经过落库清洗）。
    #[test]
    fn enrich_windows_never_overflow_on_extreme_timestamps() {
        let now = 1_700_000_000_000_i64;
        for ts in [i64::MIN, i64::MAX] {
            assert!(!sidecar_enrich_allowed(ts, now, true), "{ts}");
            assert!(
                !should_enqueue_sidecar_enrichment(ts, now, SidecarEnrichKind::Bg, None, None),
                "{ts}"
            );
        }
        let queue = vec![PendingSidecarEnrichment {
            key: "k".to_string(),
            kind: SidecarEnrichKind::Bg,
            format_type: None,
            enqueued_at: Some(i64::MIN),
        }];
        let (live, expired) = partition_sidecar_enrichment(&queue, now, SIDECAR_ENRICH_MAX_AGE_MS);
        assert!(live.is_empty() && expired.len() == 1);
    }

    /// 追赶重放只对补录窗口内的对局叠当前帧；实时局一律叠。
    #[test]
    fn enrich_window_only_gates_catchup() {
        let now = 100 * 60 * 1000;
        assert!(sidecar_enrich_allowed(0, now, false));
        assert!(!sidecar_enrich_allowed(0, now, true));
        assert!(sidecar_enrich_allowed(now - 1000, now, true));
        assert!(
            !sidecar_enrich_allowed(now + 1000, now, true),
            "未来时刻不信"
        );
    }

    #[test]
    fn should_enqueue_only_when_fresh_and_missing() {
        let now = 1_000_000i64;
        assert!(should_enqueue_sidecar_enrichment(
            now - 1000,
            now,
            SidecarEnrichKind::Bg,
            None,
            None
        ));
        assert!(!should_enqueue_sidecar_enrichment(
            now - 1000,
            now,
            SidecarEnrichKind::Bg,
            Some(7200),
            None
        ));
        assert!(!should_enqueue_sidecar_enrichment(
            now - SIDECAR_ENRICH_MAX_AGE_MS,
            now,
            SidecarEnrichKind::Bg,
            None,
            None
        ));
    }
}
