//! 战绩领域的运行期 owner：存储、重试、补录与清除同一写入边界。
//! 热帧只读取已发布轻量快照，不等待 WAL、归档查询或备份 IO。
use super::pending::*;
use super::record::{match_record_key, sanitize_match_record};
use super::store::{
    DeckStats, MatchExportSnapshot, MatchListQuery, MatchStore, MatchStoreError, MatchStoreOptions,
};
use super::view::{ArenaMatchRow, MatchLite};
use super::MatchFilter;
use crate::archetypes::{
    db::{ArchetypeDb, ArchetypeLabel},
    predict::{build_archetype_history, ArchetypeHistory},
};
use crate::clock::{Clock, LocalTz};
use crate::sync::lock;
use hm_contract::types::{MatchRecord, StoreIssue};
use hm_core::tracker::match_::SessionRow;
use indexmap::IndexMap;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// 重判前备份的文件：战绩存储的全部文件（快照、WAL、归档、待重投队列）。
const REJUDGE_BACKUP_FILES: &[&str] = &crate::fs::backup::MATCH_STORE_FILES;

#[derive(Debug, Default)]
struct PendingQueue {
    pending: Vec<PendingMatchWrite>,
    failed: Vec<FailedMatchWrite>,
    spill_error: Option<hm_contract::types::HostErrorVM>,
}
#[derive(Debug, Default)]
struct LostMatches {
    count: AtomicI64,
    last_at: AtomicI64,
}
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MatchLanded {
    pub appended: bool,
    pub queued: bool,
    pub failed: bool,
    pub arena_changed: bool,
}
#[derive(Debug, Default)]
pub struct MatchRetry {
    pub appended: usize,
    pub arena_changed: bool,
}

/// [`MatchService::rejudge_archetypes`] 的结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArchetypeRejudgeRun {
    pub counts: super::ArchetypeRejudge,
    /// 改写前写的备份包；没有改动时 `None`。
    pub backup: Option<PathBuf>,
    /// 重判提交时仍在待重投队列里、之后还会落库的局数：它们没经过这次重判。
    pub queued: usize,
}

/// 各投影与 revision 一起发布；状态变化复用已有 Arc，不复制整记录。
#[derive(Debug, Default)]
pub struct MatchSnapshot {
    pub revision: u64,
    pub clear_epoch: u64,
    pub arena_revision: u64,
    pub issues_revision: u64,
    pub issues: Arc<Vec<StoreIssue>>,
    pub matches: Arc<Vec<MatchLite>>,
    pub personal_mulligan: Arc<super::insights::PersonalMulliganIndex>,
    pub arena: Arc<Vec<ArenaMatchRow>>,
    pub session: Arc<Vec<SessionRow>>,
    pub history: Arc<IndexMap<String, ArchetypeHistory>>,
    pub bg_offer_mine: Arc<hm_core::bg::offers::BgOfferPersonalStats>,
    pub fingerprints_computed: u64,
}

#[derive(Debug)]
pub struct MatchService {
    initial_legacy_pending_set_aside: bool,
    transaction: Mutex<()>,
    store: Mutex<MatchStore>,
    spill: Mutex<PendingMatchSpill>,
    queue: Mutex<PendingQueue>,
    sidecar_enrich: Mutex<Vec<PendingSidecarEnrichment>>,
    matches_clear_epoch: AtomicU64,
    lost_matches: LostMatches,
    published: Mutex<Arc<MatchSnapshot>>,
    user_data: PathBuf,
}

impl MatchService {
    pub fn open(file: &Path, pending: &Path, mut options: MatchStoreOptions) -> Self {
        let clock = options.clock;
        options.pending_file = Some(pending.to_owned());
        let store = MatchStore::open(file, options);
        // 先让存储收尾中断的清除，再加载同一代 pending 与清除边界。
        // watcher 可早于异步重投到达；此时 flush / 新局失败不能覆盖尚未加载的旧队列。
        let mut spill = PendingMatchSpill::new(pending, clock);
        let mut read = spill.read();
        if store.clear_recovery_pending() {
            // 未提交清除留下的新边界不能当成用户已清除；也不能覆盖尚待还原的旧队列。
            spill.block_writes();
            read.error = Some(super::pending::spill_note(
                "clear recovery incomplete; restore file access and restart",
            ));
        }
        let service = Self {
            initial_legacy_pending_set_aside: read.legacy_set_aside && !spill.write_blocked(),
            transaction: Mutex::new(()),
            store: Mutex::new(store),
            spill: Mutex::new(spill),
            queue: Mutex::new(PendingQueue {
                pending: read.pending,
                failed: read.failed,
                spill_error: read.error,
            }),
            sidecar_enrich: Mutex::default(),
            matches_clear_epoch: AtomicU64::new(0),
            lost_matches: LostMatches::default(),
            published: Mutex::new(Arc::new(MatchSnapshot::default())),
            user_data: crate::fs::atomic::parent_dir(file).to_owned(),
        };
        service.publish(&lock(&service.store), true);
        service
    }
    pub fn snapshot(&self) -> Arc<MatchSnapshot> {
        Arc::clone(&lock(&self.published))
    }
    /// 首次开档对换入的待重投文件的处理结果。启动完成提示在任何重投开始前读取。
    pub fn pending_startup_result(&self) -> (bool, Option<hm_contract::types::HostErrorVM>) {
        (
            self.initial_legacy_pending_set_aside,
            lock(&self.queue).spill_error.clone(),
        )
    }
    fn with_store<R>(&self, f: impl FnOnce(&mut MatchStore) -> R) -> R {
        let mut store = lock(&self.store);
        let result = f(&mut store);
        self.publish(&store, false);
        result
    }
    fn publish(&self, store: &MatchStore, force: bool) {
        let previous = self.snapshot();
        let epoch = self.matches_clear_epoch.load(Ordering::Acquire);
        if !force
            && previous.revision == store.revision()
            && previous.issues_revision == store.issues_revision()
            && previous.clear_epoch == epoch
        {
            return;
        }
        let changed = force || previous.revision != store.revision();
        let mut computed = previous.fingerprints_computed;
        let (matches, arena, session, history, bg_offer_mine, personal_mulligan) = if changed {
            let mut known: HashMap<&str, Option<String>> = previous
                .matches
                .iter()
                .filter_map(|m| {
                    m.deck_code
                        .as_deref()
                        .map(|c| (c, m.deck_fingerprint.clone()))
                })
                .collect();
            let mut personal_mulligan = super::insights::PersonalMulliganIndex::default();
            let matches = store
                .records()
                .iter()
                .map(|r| {
                    let fp = r
                        .deck_code
                        .as_deref()
                        .filter(|c| !c.is_empty())
                        .and_then(|code| {
                            known
                                .entry(code)
                                .or_insert_with(|| {
                                    computed += 1;
                                    hm_core::deckstring::deck_list_fingerprint(Some(code))
                                })
                                .clone()
                        });
                    personal_mulligan.record(r, fp.as_deref());
                    MatchLite {
                        deck_code: r.deck_code.clone(),
                        deck_fingerprint: fp,
                        opp_name: r.opp_name.clone(),
                        opp_class: r.opp_class.clone(),
                        result: r.result.clone(),
                        game_type: r.game_type.clone(),
                    }
                })
                .collect();
            let session = store.records().iter().map(SessionRow::from).collect();
            (
                Arc::new(matches),
                Arc::new(ArenaMatchRow::from_records(store.records())),
                Arc::new(session),
                Arc::new(build_archetype_history(store.records())),
                Arc::new(hm_core::bg::offers::bg_offer_personal_stats(
                    store.records(),
                )),
                Arc::new(personal_mulligan),
            )
        } else {
            (
                Arc::clone(&previous.matches),
                Arc::clone(&previous.arena),
                Arc::clone(&previous.session),
                Arc::clone(&previous.history),
                Arc::clone(&previous.bg_offer_mine),
                Arc::clone(&previous.personal_mulligan),
            )
        };
        let arena_revision = previous
            .arena_revision
            .wrapping_add(u64::from(previous.arena != arena));
        *lock(&self.published) = Arc::new(MatchSnapshot {
            arena_revision,
            revision: store.revision(),
            clear_epoch: epoch,
            issues_revision: store.issues_revision(),
            issues: Arc::new(store.issues()),
            matches,
            arena,
            session,
            history,
            bg_offer_mine,
            personal_mulligan,
            fingerprints_computed: computed,
        });
    }
    pub fn on_match(&self, record: &Value, catchup: bool) -> MatchLanded {
        let _transaction = lock(&self.transaction);
        let Some(clean) = sanitize_match_record(record) else {
            tracing::warn!("[matches] 记录非法，直接判永久失败");
            return MatchLanded {
                failed: true,
                ..MatchLanded::default()
            };
        };
        if catchup {
            let spill = lock(&self.spill);
            if !spill.write_blocked() && spill.was_cleared(&clean) {
                return MatchLanded::default();
            }
        }
        self.deliver_match(&clean, catchup, 0, None)
    }

    fn remember_sidecar_enrichment(&self, record: &hm_contract::types::MatchRecord, now: i64) {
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
        let mut queue = lock(&self.sidecar_enrich);
        *queue = enqueue_pending_sidecar_enrichment(&queue, item, SIDECAR_ENRICH_PENDING_CAP);
    }

    pub fn apply_pending_sidecar_enrichment(
        &self,
        bg_rating: Option<i64>,
        bg_duos_rating: Option<i64>,
        rank_detail: Option<&hm_contract::types::RankDetail>,
        scene: Option<i64>,
        now: i64,
    ) -> bool {
        let _transaction = lock(&self.transaction);
        let queue: Vec<PendingSidecarEnrichment> = {
            let mut q = lock(&self.sidecar_enrich);
            if q.is_empty() {
                return false;
            }
            std::mem::take(&mut *q)
        };
        let (live, expired) = partition_sidecar_enrichment(&queue, now, SIDECAR_ENRICH_MAX_AGE_MS);
        if !expired.is_empty() {
            // 真机缺陷 #14：带上最后一帧的有无与场景，区分「内存一直没读到」与「读到了却没补上」
            tracing::warn!(
                "[stats] 侧车补录：丢弃 {} 条过期项（最后一帧：场景={}，段位={}，战棋分={}）",
                expired.len(),
                scene.map_or_else(|| "无".to_string(), |s| s.to_string()),
                sidecar_rank_presence(rank_detail),
                if bg_rating.is_some_and(|r| r > 0) {
                    "有"
                } else {
                    "无"
                },
            );
        }
        let rating = bg_rating.filter(|r| *r > 0);
        let duos_rating = bg_duos_rating.filter(|r| *r > 0);
        let mut keep = Vec::new();
        let mut changed = false;
        for item in live {
            let patched = match item.kind {
                SidecarEnrichKind::Bg | SidecarEnrichKind::Bgduo => {
                    // Duo 局补 Duo 分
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
                    self.with_store(|m| m.patch_missing_sidecar(&item.key, Some(r as f64), None))
                }
                SidecarEnrichKind::Ladder => {
                    let Some(medal) = rank_for_format(rank_detail, item.format_type.as_deref())
                    else {
                        keep.push(item);
                        continue;
                    };
                    let value = serde_json::to_value(&medal).expect("RankMedal 是契约结构体");
                    self.with_store(|m| m.patch_missing_sidecar(&item.key, None, Some(&value)))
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
            let mut q = lock(&self.sidecar_enrich);
            // 取走之后新登记的排在后面；合并时仍按 key 去重、按上限裁旧
            let mut merged = keep;
            for item in std::mem::take(&mut *q) {
                merged =
                    enqueue_pending_sidecar_enrichment(&merged, item, SIDECAR_ENRICH_PENDING_CAP);
            }
            *q = merged;
        }
        changed
    }

    pub fn replay_pending_matches(&self) -> MatchRetry {
        let transaction = lock(&self.transaction);
        let epoch = self.matches_clear_epoch.load(Ordering::SeqCst);
        self.revive_parked_matches();
        // open 已加载队列；整个重投批次仍留在队列中，备份 / 新失败不能漏掉尚未投递的局。
        // 清除发生在逐条投递之间时，原有 epoch 检查仍丢弃旧批次。
        let batch = lock(&self.queue).pending.clone();
        drop(transaction);
        self.retry_pending_batch(&batch, epoch)
    }

    pub fn retry_pending_matches(&self) -> MatchRetry {
        let (batch, epoch): (Vec<PendingMatchWrite>, u64) = {
            let _transaction = lock(&self.transaction);
            let queue = lock(&self.queue);
            (
                queue.pending.clone(),
                self.matches_clear_epoch.load(Ordering::SeqCst),
            )
        };
        if batch.is_empty() {
            return MatchRetry::default();
        }
        self.retry_pending_batch(&batch, epoch)
    }

    fn retry_pending_batch(&self, batch: &[PendingMatchWrite], epoch: u64) -> MatchRetry {
        #[cfg(any(test, feature = "test-support"))]
        retry_batch_probe::note();
        let mut out = MatchRetry::default();
        for item in batch {
            let _transaction = lock(&self.transaction);
            let landed = self.deliver_match(
                &item.record,
                item.context.catchup,
                item.attempts,
                Some(epoch),
            );
            if landed.appended {
                out.appended += 1;
            }
            out.arena_changed |= landed.arena_changed;
        }
        let _transaction = lock(&self.transaction);
        self.persist_queue();
        out
    }

    fn deliver_match(
        &self,
        record: &hm_contract::types::MatchRecord,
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
        let catchup_blocked = catchup && lock(&self.spill).write_blocked();
        let landed = self.with_store(|m| {
            let epoch = self.matches_clear_epoch.load(Ordering::SeqCst);
            let stale = batch_epoch.is_some_and(|batch| batch != epoch);
            (!stale).then(|| {
                let result = if catchup_blocked {
                    Err(MatchStoreError::RecoveryPending(
                        PENDING_SPILL_LOAD_FAILED.into(),
                    ))
                } else {
                    m.append_unique(&value)
                };
                (epoch, result)
            })
        });
        let Some((delivery_epoch, landed)) = landed else {
            tracing::info!("[matches] 重投批次取出后战绩已被清除：这一局随清除丢弃，不再落库");
            return MatchLanded::default();
        };
        let appended = match landed {
            Ok(is_new) => is_new,
            Err(err) => {
                let (outcome, reason) =
                    classify_match_write_failure(&err, attempts, MAX_MATCH_WRITE_ATTEMPTS);
                tracing::warn!(
                    "[matches] 落库失败（{}）：{err}",
                    match_write_failure_note(reason)
                );
                // 清空还原未完成的拒写不计次
                let next_attempts = if counts_toward_attempts(&err) {
                    attempts.saturating_add(1)
                } else {
                    attempts
                };
                if !self.enqueue_failure(
                    record,
                    catchup,
                    next_attempts,
                    outcome,
                    reason,
                    // 现场投递失败到入队之间也可能发生清除，不能只保护重投批次。
                    Some(delivery_epoch),
                ) {
                    return MatchLanded::default();
                }
                self.persist_queue();
                return MatchLanded {
                    appended: false,
                    queued: outcome == MatchDeliverOutcome::Retry,
                    failed: outcome == MatchDeliverOutcome::Permanent,
                    arena_changed: false,
                };
            }
        };
        if let Some(epoch) = batch_epoch {
            let mut queue = lock(&self.queue);
            if self.matches_clear_epoch.load(Ordering::SeqCst) == epoch {
                let key = pending_match_key(record);
                queue
                    .pending
                    .retain(|p| pending_match_key(&p.record) != key);
                queue
                    .failed
                    .retain(|p| !p.reason.is_retryable() || pending_match_key(&p.record) != key);
            }
        }
        self.revive_parked_matches();
        // 现场落库、运行期重试与启动重投共用成功边界；已清除的旧批次在前面返回，
        // 不会重新登记补录。沿用原有模式、缺值与结束时间限制。
        self.remember_sidecar_enrichment(record, Clock::System.now_ms());
        MatchLanded {
            appended,
            queued: false,
            failed: false,
            arena_changed: matches!(
                hm_contract::game_type::GameType::of(record.game_type.as_deref()),
                Some(
                    hm_contract::game_type::GameType::Arena
                        | hm_contract::game_type::GameType::UndergroundArena
                )
            ),
        }
    }

    fn revive_parked_matches(&self) {
        let revived = {
            let mut queue = lock(&self.queue);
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

    fn enqueue_failure(
        &self,
        record: &hm_contract::types::MatchRecord,
        catchup: bool,
        next_attempts: u32,
        outcome: MatchDeliverOutcome,
        reason: Option<FailedMatchReason>,
        batch_epoch: Option<u64>,
    ) -> bool {
        let mut queue = lock(&self.queue);
        if batch_epoch.is_some_and(|epoch| self.matches_clear_epoch.load(Ordering::SeqCst) != epoch)
        {
            return false;
        }
        let now = Clock::System.now_ms();
        let key = pending_match_key(record);
        // 批次仍在队列期间可能被新局挤到 overflow；再次尝试时只保留这一份最新状态。
        queue
            .failed
            .retain(|p| !p.reason.is_retryable() || pending_match_key(&p.record) != key);
        if outcome == MatchDeliverOutcome::Permanent {
            queue
                .pending
                .retain(|p| pending_match_key(&p.record) != key);
            let reason = reason.unwrap_or(FailedMatchReason::Invalid);
            queue.failed.push(FailedMatchWrite {
                record: record.clone(),
                reason,
                at: now,
            });
            drop(queue);
            // `invalid` 是真放弃了（`hs.pendingMatchWrites.failed` 加一）；exhausted 只是暂停重试，
            // 写盘恢复 / 下次启动还会重投，不算丢
            if !reason.is_retryable() {
                tracing::error!("[matches] 战绩判永久失败、放弃落库（ts={}）", record.ts);
                self.note_lost_matches(1, now);
            }
            return true;
        }
        if let Some(existing) = queue
            .pending
            .iter_mut()
            .find(|p| pending_match_key(&p.record) == key)
        {
            existing.attempts = existing.attempts.max(next_attempts);
            return true;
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
        true
    }

    fn persist_queue(&self) {
        let mut spill = lock(&self.spill);
        let (pending, failed) = {
            let queue = lock(&self.queue);
            (queue.pending.clone(), queue.failed.clone())
        };
        let error = spill.write(&pending, &failed);
        lock(&self.queue).spill_error = error;
    }

    pub fn pending_match_writes_vm(&self) -> Option<hm_contract::types::PendingMatchWritesVM> {
        let queue = lock(&self.queue);
        if queue.pending.is_empty() && queue.failed.is_empty() && queue.spill_error.is_none() {
            return None;
        }
        let parked = queue
            .failed
            .iter()
            .filter(|f| f.reason.is_retryable())
            .count();
        Some(hm_contract::types::PendingMatchWritesVM {
            retrying: i64::try_from(queue.pending.len() + parked).unwrap_or(i64::MAX),
            failed: i64::try_from(queue.failed.len() - parked).unwrap_or(i64::MAX),
            spill_error: queue.spill_error.clone(),
        })
    }

    pub fn note_lost_matches(&self, n: u32, now: i64) {
        if n == 0 {
            return;
        }
        self.lost_matches.last_at.store(now, Ordering::Relaxed);
        self.lost_matches
            .count
            .fetch_add(i64::from(n), Ordering::Relaxed);
    }

    pub fn lost_matches_vm(&self) -> Option<hm_contract::types::LostMatchesVM> {
        let count = self.lost_matches.count.load(Ordering::Relaxed);
        (count > 0).then(|| hm_contract::types::LostMatchesVM {
            count,
            last_at: self.lost_matches.last_at.load(Ordering::Relaxed),
        })
    }
    pub fn page(&self, query: MatchListQuery<'_>) -> hm_contract::ipc::MatchPageReply {
        self.with_store(|m| m.page_view(query))
    }
    pub fn detail(&self, key: &str) -> Option<hm_contract::ipc::MatchDetailReply> {
        self.with_store(|m| {
            let record = m.find_record(key, true)?;
            Some(super::view::match_detail(
                record,
                key.to_owned(),
                m.revision(),
            ))
        })
    }
    pub fn find_record(&self, key: &str) -> Option<MatchRecord> {
        self.with_store(|m| m.find_record(key, true))
    }
    pub fn summary(
        &self,
        filter: &MatchFilter,
        archived: bool,
    ) -> hm_contract::types::MatchSummary {
        self.with_store(|m| m.summary_reply(Some(filter), archived))
    }
    pub fn archive_summary(&self) -> hm_contract::ipc::ArchiveSummaryReply {
        let index = self.with_store(MatchStore::archive_index);
        let mut out = hm_core::ipc::archive_summary_from_index(index.total, index.months);
        super::panels::attach_archive_views(&mut out);
        out
    }
    pub fn deck_stats(&self, code: &str, name: Option<&str>) -> DeckStats {
        self.with_store(|m| m.deck_stats(code, name))
    }
    pub fn deck_stats_batch(&self, queries: &[(&str, Option<&str>)]) -> Vec<DeckStats> {
        self.with_store(|m| m.deck_stats_batch(queries))
    }
    pub fn set_note(&self, key: &str, note: &str) -> Result<bool, MatchStoreError> {
        let _transaction = lock(&self.transaction);
        self.with_store(|m| m.set_note(key, note))
    }
    pub fn missing_class_heroes(&self) -> Vec<String> {
        self.with_store(|m| {
            m.records()
                .iter()
                .flat_map(|r| {
                    [
                        (
                            r.my_class.as_ref().is_none_or(|c| c.trim().is_empty()),
                            &r.my_hero,
                        ),
                        (
                            r.opp_class.as_ref().is_none_or(|c| c.trim().is_empty()),
                            &r.opp_hero,
                        ),
                    ]
                    .into_iter()
                    .filter(|(missing, _)| *missing)
                    .filter_map(|(_, hero)| hero.clone())
                })
                .collect()
        })
    }
    pub fn backfill_classes(
        &self,
        classes: &HashMap<String, String>,
    ) -> Result<usize, MatchStoreError> {
        let _transaction = lock(&self.transaction);
        self.with_store(|m| {
            m.backfill_classes(|r| {
                let class = |hero: &Option<String>| {
                    hero.as_deref().and_then(|hero| classes.get(hero)).cloned()
                };
                (class(&r.my_hero), class(&r.opp_hero))
            })
        })
    }
    /// 按现行口径重判全部战绩的对手原型（活动集 + 归档）。有改动时先写一份标准备份包（「从备份恢复」
    /// 认得出，超出备份占用上限时按自动备份清理），备份失败就不改；没有改动时不写备份。
    ///
    /// # Errors
    /// 存储拒写或本次没能完整读入（此时不写备份包）、读归档失败、备份或落盘失败。
    pub fn rejudge_archetypes(
        &self,
        db: &ArchetypeDb,
        app_version: &str,
        iso: &str,
        now: i64,
    ) -> Result<ArchetypeRejudgeRun, MatchStoreError> {
        use crate::fs::backup as bk;
        let _transaction = lock(&self.transaction);
        let rejudge = |r: &MatchRecord| crate::archetypes::classify::rejudge_opp_archetype(db, r);
        let plan = self.with_store(|m| m.rejudge_opp_archetypes(&rejudge, true))?;
        if plan.changed == 0 {
            return Ok(ArchetypeRejudgeRun {
                counts: plan,
                backup: None,
                queued: self.landable_queued(),
            });
        }
        let (backup, _) = bk::publish_backup(
            &bk::backups_dir(&self.user_data),
            &self.user_data,
            app_version,
            iso,
            now,
            bk::PRE_REJUDGE_BACKUP_SUFFIX,
            &[],
            |staging| {
                let _store = lock(&self.store);
                bk::backup_copy_user_data_files(REJUDGE_BACKUP_FILES, &self.user_data, staging)
            },
        )?;
        let counts = self.with_store(|m| m.rejudge_opp_archetypes(&rejudge, false))?;
        Ok(ArchetypeRejudgeRun {
            counts,
            backup: Some(backup),
            queued: self.landable_queued(),
        })
    }
    /// 队列里还会落库的局：待重投的，加上写盘恢复后会重新入队的（`exhausted` / `overflow`）。
    fn landable_queued(&self) -> usize {
        let queue = lock(&self.queue);
        queue.pending.len()
            + queue
                .failed
                .iter()
                .filter(|f| f.reason.is_retryable())
                .count()
    }
    pub fn archetype_matrix(
        &self,
        filter: &MatchFilter,
        archived: bool,
        labels: &HashMap<String, ArchetypeLabel>,
    ) -> hm_contract::ipc::ArchetypeMatrix {
        self.with_store(|m| {
            m.archetype_matrix(Some(filter), archived, &|id| labels.get(id).cloned())
        })
    }
    pub fn export_snapshot(&self, archived: bool) -> MatchExportSnapshot {
        self.with_store(|m| m.export_snapshot(archived))
    }
    pub fn note_export_archive_read(&self, error: Option<&std::io::Error>) {
        self.with_store(|m| m.note_export_archive_read(error));
    }
    pub fn today(&self, now: i64, tz: LocalTz) -> super::record::TodayRecord {
        super::record::today_record_from_session(&self.snapshot().session, now, tz)
    }
    pub fn flush(&self) -> Result<(), crate::fs::FsError> {
        let _transaction = lock(&self.transaction);
        self.persist_queue();
        lock(&self.queue)
            .spill_error
            .clone()
            .map_or(Ok(()), |error| {
                Err(crate::fs::FsError::io(
                    "spill",
                    &self.user_data.join(PENDING_MATCHES_FILE),
                    std::io::Error::other(error.detail),
                ))
            })
    }
    /// 活动文件同一写入边界复制；归档读句柄与长度同锁捕获，大前缀在锁外复制。
    pub fn copy_backup_group(&self, dest: &Path) -> Result<Vec<String>, crate::fs::FsError> {
        use crate::fs::{backup, FsError};
        use std::io::Read;
        const ARCHIVE: &str = backup::MATCH_STORE_ARCHIVE;
        let source = backup::backup_join(&self.user_data, ARCHIVE)?;
        let (mut copied, archive) = {
            let _transaction = lock(&self.transaction);
            self.persist_queue();
            if let Some(error) = lock(&self.queue).spill_error.clone() {
                return Err(FsError::io(
                    "spill",
                    &self.user_data.join(PENDING_MATCHES_FILE),
                    std::io::Error::other(error.detail),
                ));
            }
            let _store = lock(&self.store);
            let copied = backup::backup_copy_user_data_files(
                &backup::MATCH_STORE_ACTIVE_FILES,
                &self.user_data,
                dest,
            )?;
            let archive = match std::fs::File::open(&source) {
                Ok(file) => {
                    let len = file
                        .metadata()
                        .map_err(|e| FsError::io("metadata", &source, e))?
                        .len();
                    Some((file, len))
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(FsError::io("open", &source, error)),
            };
            (copied, archive)
        };
        #[cfg(test)]
        backup_tests::after_capture();
        if let Some((file, len)) = archive {
            let target = backup::backup_join(dest, ARCHIVE)?;
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| FsError::io("mkdir", parent, e))?;
            }
            let mut output =
                std::fs::File::create(&target).map_err(|e| FsError::io("create", &target, e))?;
            let copied_len = std::io::copy(&mut file.take(len), &mut output)
                .map_err(|e| FsError::io("copy", &source, e))?;
            if copied_len != len {
                return Err(FsError::io(
                    "copy",
                    &source,
                    std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "archive prefix truncated",
                    ),
                ));
            }
            copied.push(ARCHIVE.to_owned());
        }
        Ok(copied)
    }
    /// 用户撤销包与清空共享整个写事务；复制完成到 clear 之间不会插入新战绩。
    pub fn clear(
        &self,
        now: i64,
        iso: &str,
        app_version: &str,
    ) -> super::clear::ClearMatchesResult {
        use super::clear::{ClearMatchesError, ClearMatchesResult};
        use crate::fs::backup as bk;
        let transaction = lock(&self.transaction);
        self.persist_queue();
        if let Some(error) = lock(&self.queue).spill_error.clone() {
            let mut result = ClearMatchesResult::failed(ClearMatchesError::Flush);
            result.detail = Some(error.detail);
            return result;
        }
        let mut boundary = lock(&self.spill).next_clear_boundary();
        if let Err(error) = lock(&self.store).remember_cleared_matches(&mut boundary) {
            let mut result = ClearMatchesResult::failed(ClearMatchesError::Write);
            result.detail = Some(error.to_string());
            return result;
        }
        {
            let queue = lock(&self.queue);
            for record in queue.pending.iter().map(|item| &item.record).chain(
                queue
                    .failed
                    .iter()
                    .filter(|item| item.reason.is_retryable())
                    .map(|item| &item.record),
            ) {
                // spill 可能来自旧版本；只有合法且实际可重投的对局才进入清除集合。
                if let Some(record) = sanitize_match_record(
                    &serde_json::to_value(record).expect("MatchRecord 是契约结构体"),
                ) {
                    boundary.remember(&record);
                }
            }
        }
        let backup = bk::publish_backup(
            &bk::backups_dir(&self.user_data),
            &self.user_data,
            app_version,
            iso,
            now,
            bk::PRE_CLEAR_BACKUP_SUFFIX,
            &[],
            |staging| {
                let _store = lock(&self.store);
                bk::backup_copy_user_data_files(
                    &bk::PRE_CLEAR_BACKUP_FILES,
                    &self.user_data,
                    staging,
                )
            },
        );
        let undo = match backup {
            Ok((dir, _)) => dir,
            Err(error) => {
                let mut result = ClearMatchesResult::failed(ClearMatchesError::Backup);
                result.detail = Some(error.to_string());
                return result;
            }
        };
        // 存储层的错误保留类型：闸门拒绝（RecoveryPending / AmbiguousWal / Unprotected）与写盘失败
        // 都进日志；原因随回包的 `detail` 返回（存储层已先清掉上一次清除的诊断）。
        let mut store_error = None;
        let mut out = super::clear::run_clear_matches(&undo, || {
            self.with_store(|m| {
                let result = m.clear_all_with(super::ClearOptions {
                    catchup_cleared_matches: Some(&boundary),
                });
                if result.is_ok() {
                    lock(&self.spill).set_clear_boundary(boundary);
                    self.matches_clear_epoch.fetch_add(1, Ordering::SeqCst);
                    {
                        let mut queue = lock(&self.queue);
                        queue.pending.clear();
                        queue.failed.clear();
                    }
                    lock(&self.sidecar_enrich).clear();
                    self.persist_queue();
                }
                result
            })
            .map_err(|error| store_error = Some(error))
        });
        if out.ok {
            out.undo_backup = Some(undo);
        }
        if let Some(error) = &store_error {
            tracing::warn!("[matches] 清除战绩失败：{error}");
        }
        let fallback = store_error.as_ref().map(ToString::to_string);
        let out = self.with_store(|m| {
            out.with_diagnostics(
                &m.last_clear_steps,
                m.last_clear_error.as_deref().or(fallback.as_deref()),
            )
        });
        drop(transaction);
        if out.ok {
            bk::prune_pre_clear_backups(&self.user_data, bk::PRE_CLEAR_BACKUP_KEEP);
        }
        out
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_with_store<R>(&self, f: impl FnOnce(&mut MatchStore) -> R) -> R {
        self.with_store(f)
    }
}

fn match_write_failure_note(reason: Option<FailedMatchReason>) -> &'static str {
    match reason {
        None => "稍后重试",
        Some(r) if r.is_retryable() => {
            "重试次数已用尽，本次运行暂停重试；写盘恢复后或下次启动时再试"
        }
        Some(_) => "记录非法，永久失败、放弃落库",
    }
}
fn sidecar_rank_presence(detail: Option<&hm_contract::types::RankDetail>) -> &'static str {
    match detail.map(|d| (d.standard.is_some(), d.wild.is_some())) {
        Some((true, true)) => "有（标准 + 狂野）",
        Some((true, false)) => "仅标准",
        Some((false, true)) => "仅狂野",
        _ => "无",
    }
}
#[cfg(any(test, feature = "test-support"))]
pub mod retry_batch_probe {
    use std::cell::RefCell;

    thread_local! {
        static PROBE: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    }

    /// 在本线程装一个探针（`None` 卸下）。
    pub fn set(probe: Option<Box<dyn Fn()>>) {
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

#[cfg(test)]
#[path = "service_backup_tests.rs"]
mod backup_tests;

#[cfg(test)]
#[path = "service_recovery_tests.rs"]
mod recovery_tests;

#[cfg(test)]
mod tests {
    use super::*;
    fn open(dir: &Path) -> MatchService {
        MatchService::open(
            &dir.join("matches.json"),
            &dir.join(PENDING_MATCHES_FILE),
            MatchStoreOptions {
                pending_file: Some(dir.join(PENDING_MATCHES_FILE)),
                ..MatchStoreOptions::default()
            },
        )
    }
    #[test]
    fn match_write_failure_log_wording_matches_the_status_page() {
        use crate::matches::pending::{classify_match_write_failure, FailedMatchReason};
        let io = crate::matches::store::MatchStoreError::Fs(crate::fs::FsError::Io {
            op: "append",
            path: std::path::PathBuf::from("matches.json.wal"),
            source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        });
        let (_, exhausted) = classify_match_write_failure(&io, 39, 40);
        assert_eq!(exhausted, Some(FailedMatchReason::Exhausted));
        let note = super::match_write_failure_note(exhausted);
        assert!(
            note.contains("暂停重试") && !note.contains("永久"),
            "{note}"
        );
        let (_, retry) = classify_match_write_failure(&io, 0, 40);
        assert_eq!(super::match_write_failure_note(retry), "稍后重试");
        let note = super::match_write_failure_note(Some(FailedMatchReason::Invalid));
        assert!(note.contains("永久失败"), "{note}");
        let note = super::match_write_failure_note(Some(FailedMatchReason::Overflow));
        assert!(note.contains("暂停重试"), "{note}");
    }
    #[test]
    fn lost_matches_count_abandoned_writes_and_dropped_drains() {
        use crate::matches::pending::{FailedMatchReason, MatchDeliverOutcome};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = open(dir.path());
        assert!(s.lost_matches_vm().is_none(), "一局没丢时缺省");
        let rec = hm_contract::types::MatchRecord {
            ts: 1,
            result: "WON".to_string(),
            ..hm_contract::types::MatchRecord::default()
        };
        s.enqueue_failure(
            &rec,
            false,
            5,
            MatchDeliverOutcome::Permanent,
            Some(FailedMatchReason::Exhausted),
            None,
        );
        assert!(s.lost_matches_vm().is_none(), "exhausted 还会重投，不算丢");
        s.enqueue_failure(
            &rec,
            false,
            1,
            MatchDeliverOutcome::Permanent,
            Some(FailedMatchReason::Invalid),
            None,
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
    /// 闸门拒绝清除时，回包带本次原因，不带上一次清除的步骤与备份路径。
    #[test]
    fn clear_rejected_by_a_gate_reports_its_reason_not_stale_diagnostics() {
        use crate::matches::clear::ClearMatchesError;
        let dir = tempfile::tempdir().expect("临时目录");
        let service = open(dir.path());
        let record =
            |ts: i64| serde_json::json!({"ts": ts, "result": "WON", "sourceKey": format!("k{ts}")});
        assert!(service.on_match(&record(1), true).appended);
        let first = service.clear(100, "2026-11-06T00:00:00.000Z", "test");
        assert!(first.ok && first.steps.is_some(), "{first:?}");
        assert!(service.on_match(&record(200), true).appended);
        service.test_with_store(MatchStore::mark_snapshot_unprotected_for_test);
        let out = service.clear(300, "2026-11-06T00:00:01.000Z", "test");
        assert!(!out.ok);
        assert_eq!(out.error, Some(ClearMatchesError::Write));
        assert!(
            out.detail
                .as_deref()
                .is_some_and(|d| d.starts_with("match-store-unprotected")),
            "{out:?}"
        );
        assert_eq!(out.steps, None, "不带上一次清除的步骤：{out:?}");
        assert_eq!(out.backups.map(|b| b.len()), Some(1), "只有本次的撤销包");
        assert!(
            service.find_record("source:k200").is_some(),
            "拒绝时不动数据"
        );
    }
    #[test]
    fn persist_queue_last_writer_has_latest_snapshot() {
        use std::sync::mpsc;
        use std::time::Duration;
        let dir = tempfile::tempdir().expect("临时目录");
        let service = Arc::new(open(dir.path()));
        let (tx, rx) = mpsc::channel();
        let writer;
        {
            let _store = lock(&service.store);
            let _spill = lock(&service.spill);
            let (s, writer_tx) = (Arc::clone(&service), tx.clone());
            writer = std::thread::spawn(move || {
                s.flush().expect("spill");
                writer_tx.send("flushed").expect("send");
            });
            // 与慢盘持锁路径相同：热读取只借发布槽，不借 store、spill 或 transaction。
            let s = Arc::clone(&service);
            let reader = std::thread::spawn(move || {
                let snapshot = s.snapshot();
                assert_eq!(snapshot.revision, 0);
                tx.send("snapshot").expect("send");
            });
            assert_eq!(
                rx.recv_timeout(Duration::from_secs(3))
                    .expect("热读不能等 IO"),
                "snapshot"
            );
            reader.join().expect("reader");
            lock(&service.queue).pending.push(PendingMatchWrite {
                record: MatchRecord {
                    ts: 7,
                    result: "WON".into(),
                    source_key: Some("test:7".into()),
                    ..MatchRecord::default()
                },
                context: PendingContext { catchup: false },
                attempts: 1,
            });
        }
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(3)).expect("writer"),
            "flushed"
        );
        writer.join().expect("writer");
        let spill: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join(PENDING_MATCHES_FILE)).expect("spill"),
        )
        .expect("json");
        assert_eq!(spill["pending"][0]["record"]["sourceKey"], "test:7");
        assert!(service
            .pending_match_writes_vm()
            .is_some_and(|v| v.spill_error.is_none()));
    }

    const REJUDGE_ISO: &str = "2026-11-07T00:00:00.000Z";

    fn rejudge_db() -> ArchetypeDb {
        let mut db = ArchetypeDb::new();
        db.load_from_values(&[serde_json::json!({ "patch": "36.6", "archetypes": [{
            "id": "hunter-face",
            "klass": "HUNTER",
            "name": { "zh": "快攻猎", "en": "Face Hunter" },
            "coreCards": ["A", "B", "C"],
            "minMatches": 2,
            "evidencePatch": "36.6",
            "signatureCards": ["A", "B", "C"]
        }] })]);
        db
    }

    /// 一局按现行口径判得出「快攻猎」、却没带原型的天梯局。
    fn unjudged(ts: i64) -> Value {
        serde_json::json!({
            "ts": ts,
            "sourceKey": format!("r{ts}"),
            "gameType": "GT_RANKED",
            "formatType": "FT_STANDARD",
            "myClass": "MAGE",
            "oppClass": "HUNTER",
            "result": "WON",
            "oppPlayed": (["A", "B", "C"]
                .map(|id| serde_json::json!({ "cardId": id, "name": id, "count": 1 }))),
        })
    }

    fn rejudge(service: &MatchService) -> Result<ArchetypeRejudgeRun, MatchStoreError> {
        service.rejudge_archetypes(&rejudge_db(), "9.9.9", REJUDGE_ISO, 1)
    }

    #[test]
    fn rejudge_refuses_a_snapshot_that_was_not_fully_read() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(dir.path().join("matches.json"), "{ 写坏了").expect("写坏快照");
        let service = open(dir.path());
        let error = rejudge(&service).expect_err("没读全不能算重判过");
        assert!(
            matches!(error, MatchStoreError::SnapshotIncomplete),
            "{error}"
        );
        assert!(crate::fs::backup::discover_backup_dirs(dir.path()).is_empty());
    }

    #[test]
    fn rejudge_in_a_write_refused_store_publishes_no_backup() {
        use crate::fs::backup::discover_backup_dirs;
        let dir = tempfile::tempdir().expect("临时目录");
        assert!(open(dir.path()).on_match(&unjudged(1), true).appended);
        let journal = dir.path().join("matches.clear-journal.json");
        std::fs::create_dir(&journal).expect("读不出的清空事务日志");
        let service = open(dir.path());
        let error = rejudge(&service).expect_err("拒写");
        assert!(
            matches!(error, MatchStoreError::RecoveryPending(_)),
            "{error}"
        );
        assert!(
            discover_backup_dirs(dir.path()).is_empty(),
            "拒写时试算就停：不写备份包"
        );
        drop(service);

        std::fs::remove_dir(&journal).expect("解除拒写");
        let run = rejudge(&open(dir.path())).expect("可写后照常重判");
        assert_eq!(run.counts.changed, 1);
        let backup = run.backup.expect("改写前的备份包");
        let name = backup.file_name().and_then(|n| n.to_str()).expect("目录名");
        assert_eq!(
            crate::fs::BackupKind::from_dir_name(name),
            crate::fs::BackupKind::PreRejudge,
            "按自动备份清理"
        );
    }

    #[test]
    fn rejudge_counts_records_still_waiting_to_be_redelivered() {
        let dir = tempfile::tempdir().expect("临时目录");
        let service = open(dir.path());
        let record = |ts| sanitize_match_record(&unjudged(ts)).expect("合法记录");
        {
            let mut queue = lock(&service.queue);
            queue.pending.push(PendingMatchWrite {
                record: record(1),
                context: PendingContext::default(),
                attempts: 1,
            });
            for (ts, reason) in [
                (2, FailedMatchReason::Exhausted),
                (3, FailedMatchReason::Invalid),
            ] {
                queue.failed.push(FailedMatchWrite {
                    record: record(ts),
                    reason,
                    at: 1,
                });
            }
        }
        let run = rejudge(&service).expect("重判");
        assert_eq!(run.counts.judged, 0, "队列里的局还没落库");
        assert_eq!(run.queued, 2, "invalid 不会再落库");

        assert_eq!(service.replay_pending_matches().appended, 2);
        let run = rejudge(&service).expect("重投之后再判");
        assert_eq!((run.counts.changed, run.queued), (2, 0));
    }
}
