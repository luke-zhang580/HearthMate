//! 归档：归档条目与内存缓存、磁盘索引的读写与失效、归档读失败的问题记账、追加归档后的索引更新。

use super::*;

/// 去重并按时刻排序的归档行，以及活动集。
pub(super) fn merge_archive_before_active(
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

impl ArchiveEntry {
    pub(super) fn from_line(line: ArchiveLine) -> Self {
        Self {
            // 旧记录的身份包含出牌明细，必须在轻量投影丢弃它之前计算。
            key: match_record_key(&line.record),
            lite: lite_record(line.record),
            offset: line.offset,
            len: line.len,
        }
    }
}

impl ArchiveCache {
    pub(super) fn from_entries(size: u64, mut entries: Vec<ArchiveEntry>) -> Self {
        entries.sort_by_key(|e| e.lite.ts);
        let mut cache = Self {
            size,
            entries,
            kept: std::collections::HashMap::new(),
        };
        cache.rebuild_kept();
        cache
    }

    pub(super) fn rebuild_kept(&mut self) {
        self.kept.clear();
        for (i, entry) in self.entries.iter().enumerate() {
            let kept = self.kept.entry(entry.key.clone()).or_insert(i);
            if entry.offset > self.entries[*kept].offset {
                *kept = i;
            }
        }
    }

    /// 只聚合归档自身的最后版本；活动集变化不能改变这份可持久化的索引。
    pub(super) fn index(&self, tz: LocalTz) -> MatchArchiveIndex {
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

    /// 追加写成功后的增量更新。
    pub(super) fn extend(&mut self, records: Vec<(MatchRecord, String)>, placed: &ArchiveAppend) {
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

pub(super) fn is_archive_read_detail(detail: Option<&str>) -> bool {
    detail == Some(ARCHIVE_READ_DETAIL)
}

impl MatchStore {
    /// 归档按月聚合索引。
    ///
    /// 盘上与内存索引只描述归档自身；本次返回时用轻量缓存扣除活动集中的同键记录。
    /// 未变的活动集复用同文件保存的查询签名与结果；签名不符才初始化归档缓存。
    /// 缓存就绪后只查询至多 2000 个活动键，活动集变化不重读归档。
    /// 滚动归档由 [`MatchStore::trim_to_cap`] 增量更新索引与缓存。
    ///
    /// 归档**读失败**时不建索引、不写盘、不缓存（旧实现按「0 条」建索引并落盘，
    /// 恢复可读后因 size 未变一直命中「归档 0 局」），返回盘上最后一份索引（没有就空），
    /// 并记一条 `read-error`（`detail` 以 `archive` 开头）。stat 失败同样处理。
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

    pub(super) fn archive_calendar(&self) -> Option<String> {
        match self.tz {
            LocalTz::Fixed(minutes) => {
                Some(format!("fixed:{minutes};TZ:{:?}", std::env::var_os("TZ")))
            }
            LocalTz::System => crate::clock::system_calendar_fingerprint(self.clock.now_ms()),
        }
    }

    pub(super) fn archive_active_hash(&mut self) -> String {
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
    pub(super) fn read_disk_index(&self, calendar: &str) -> Option<CachedArchiveIndex> {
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
            index: super::super::archive::decode_archive_index_value(&parsed)?,
            calendar: Some(calendar.to_string()),
            active_query: parsed.get("activeQuery").and_then(|query| {
                Some(ArchiveQuery {
                    active_hash: query.get("activeHash")?.as_str()?.to_string(),
                    index: super::super::archive::decode_archive_index_value(query.get("index")?)?,
                })
            }),
        })
    }

    /// 索引只是加速件，写不进去不影响本次查询（记一条 persist-failed）。
    ///
    /// 不 fsync：它能从归档重建——掉电后读到旧版、半截或认不出的内容，都按缺失或 `size`
    /// 指纹不符处理，下次查询重建；rename 仍是原子的。
    pub(super) fn persist_archive_index(&mut self, index: &CachedArchiveIndex) {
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

    /// 活动集之外的归档局数，复用索引与轻量缓存。
    pub fn archived_count(&mut self) -> i64 {
        self.archive_index().total
    }

    /// 归档按月胜负。生产经 `get-archive-summary` 的回包取，这里给单测、集成测试
    /// （`matches_volume`）与金标对拍用。
    #[cfg(any(test, feature = "test-support"))]
    pub fn archive_months(&mut self) -> IndexMap<String, MatchSummaryBucket> {
        self.archive_index().months
    }

    /// 确保归档轻量缓存与当前文件一致；按 size 记忆化。
    ///
    /// 读失败（含 stat 失败）返回 `false`：**不缓存**、记 issue，调用方按「这一次拿不到归档」处理。
    pub(super) fn ensure_archive_cache(&mut self) -> bool {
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
    pub(super) fn note_archive_read_issue(&mut self, error: &std::io::Error) {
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

    pub(super) fn clear_archive_read_issue(&mut self) {
        let before = self.issue_list.len();
        self.issue_list.retain(|i| {
            !(i.kind == StoreIssueKind::ReadError && is_archive_read_detail(i.detail.as_deref()))
        });
        if self.issue_list.len() != before {
            self.issue_rev += 1;
        }
    }

    /// 只跳过完整内容相同的已归档记录。补录后的同键记录必须追加，保留新的笔记 / 明细。
    /// `load`：开档裁剪时允许建缓存；运行期只用现成缓存并按位置回读命中的少量行。
    /// 回读失败仍追加，宁可保留可去重的副本，也不能丢掉待裁剪的完整记录。
    pub(super) fn archived_records_match(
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

    /// 滚动归档成功后**增量**更新索引与轻量缓存并写回索引。
    ///
    /// 旧实现什么都不更新：size 一变，下一次 `page(不含归档)` 里的 `archived_count()`
    /// 就整份重读归档（1 万条 4–5 s，持 matches 锁）——满 2000 条之后是每局一次。
    pub(super) fn note_archive_appended(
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
}
