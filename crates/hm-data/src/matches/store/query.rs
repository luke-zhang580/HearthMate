//! 查询：范围与槽位、记录物化、分页视图、导出快照与按键查记录。

use super::*;

/// 轻量投影：只去掉大字段，筛选 / 汇总 / 月份 / 游标要用的列全保留。
///
/// 英雄身份（`myHero` / `oppHero`）只给活动集的职业回填用，筛选 / 汇总用不到，也去掉；整条记录回读时从文件取。
pub(super) fn lite_record(mut record: MatchRecord) -> MatchRecord {
    record.my_played = None;
    record.opp_played = None;
    record.timeline = None;
    record.bg_last_combat = None;
    record.my_hero = None;
    record.opp_hero = None;
    record
}

/// 范围里的一条：活动集下标或归档缓存下标（按引用筛选，只有结果页才克隆）。
#[derive(Debug, Clone, Copy)]
pub(super) enum Slot {
    Active(usize),
    Archived(usize),
}

impl MatchStore {
    /// 活动集只读借用（不复制；投影型调用方在锁内只取要的列）。
    #[must_use]
    pub fn records(&self) -> &[MatchRecord] {
        &self.records
    }

    /// 活动集只读快照；返回副本，调用方排序不会破坏内部不变量。
    #[must_use]
    pub fn list(&self) -> Vec<MatchRecord> {
        self.records.clone()
    }

    /// 活动集条数，不复制整表。
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// 活动集是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// 范围：归档（按 ts 升序）+ 活动集，**只给下标**。
    ///
    /// 去重：同一局同时在活动集与归档时（恢复旧备份 / 「归档已写、Trim WAL 未写」
    /// 的崩溃窗口）以活动集为准；归档内同键多次只留最后一条。
    ///
    /// 活动集的键取自内存记忆（[`ActiveKeys`]）。旧实现每次调用都为活动集逐条现算
    /// [`match_record_key`]，无 `sourceKey` 的旧记录每条一次 JSON + SHA-256（2000 条约 245 ms）——每次落库后、
    /// 每个新筛选、每次 `page(含归档)` / `archetype_matrix(含归档)` / 归档行查找都再付一遍。
    pub(super) fn scope(&mut self, include_archived: bool) -> Vec<Slot> {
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
    pub(super) fn scoped_archive(&self) -> &ArchiveCache {
        self.archive_cache.as_ref().expect("scope 保有归档缓存")
    }

    pub(super) fn slot_key(&self, slot: Slot) -> &str {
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
    pub(super) fn slot_record(&self, slot: Slot) -> &MatchRecord {
        match slot {
            Slot::Active(i) => &self.records[i],
            Slot::Archived(i) => &self.scoped_archive().entries[i].lite,
        }
    }

    /// 游标命中；归档一侧用预存的键，活动集一侧用 `active_keys`（与 `records`
    /// 逐下标对齐，[`MatchStore::active_keys_view`]）——缺这一下标时退回现算。
    pub(super) fn slot_matches_key(&self, slot: Slot, key: &str, active_keys: &[String]) -> bool {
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
    pub(super) fn materialize(&self, slots: &[Slot]) -> Vec<MatchRecord> {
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

    /// 按需含归档的全量记录，去重口径同 [`MatchStore::page_view`]。生产的 CSV / 导出
    /// 已全部改走 [`MatchStore::export_snapshot`]；这里留给单测、集成测试（`matches_volume`）
    /// 与 hm-app 的测试当「锁内全量」对拍基准，跨 crate 的测试经 `test-support` 特性取。
    ///
    /// 要整条记录，归档部分现读一遍（不进缓存）；读失败时只给活动集并记 issue。
    /// 调用方持着 matches 锁时整段都在锁内——导出这类重活改走 [`MatchStore::export_snapshot`]
    /// （锁内只克隆活动集，归档读取 / 反序列化 / 去重在锁外）。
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

    /// 导出用的锁内快照：只克隆活动集，并捕获归档读句柄与此刻的字节数。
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

    /// 锁外读归档的结果回写（与 [`MatchStore::export_snapshot`] 配对）：读失败记
    /// 归档读失败的 issue（`ReadError`，detail 以 `archive` 起头），成功清掉旧的那条。
    pub fn note_export_archive_read(&mut self, error: Option<&std::io::Error>) {
        match error {
            Some(error) => self.note_archive_read_issue(error),
            None => self.clear_archive_read_issue(),
        }
    }

    pub(super) fn filtered_slots(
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
            super::super::view::match_page_row(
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

    /// 按稳定键取一条整记录：先查活动集，`include_archived` 时再查归档。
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
}
