//! 清空事务：清空日志（journal）的写入、提交与回滚、启动时恢复中断的清空、写前检查与清空入口。

use super::*;

impl ClearJournal {
    /// 登记在册、由本事务自建的恢复副本（文件名含 `.clear-restore-`），收尾时删掉。
    ///
    /// 只认这个名字：手改或外来的 journal 可能指向别的文件，那些不是本事务建的，不能删。
    pub(super) fn copies(&self) -> Vec<PathBuf> {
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
pub(super) const CLEAR_PHASE_MUTATING: &str = "mutating";

/// journal 阶段：已提交、只剩清理（启动时见到只删残留）。
pub(super) const CLEAR_PHASE_COMMITTED: &str = "committed";

/// journal 阶段：中断 / 失败的清空已全部回滚、只剩清理。启动时见到与 committed 同样
/// 只删残留、绝不再回滚。
pub(super) const CLEAR_PHASE_ROLLED_BACK: &str = "rolled-back";

pub(super) fn match_clear_journal_path(file: &Path) -> PathBuf {
    parent_dir(file).join("matches.clear-journal.json")
}

/// 读后直写，避免 `copy` 在部分平台 / mock 下走 rename 撞上 WAL 故障注入。
///
/// 没有副本（未登记或已不存在）视为无事可做；读副本或写回失败返回 `Err`（不再吞掉）。
pub(super) fn restore_file_from_backup(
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

impl MatchStore {
    /// 启动时收尾上次中断的 `clear_all`。
    ///
    /// 只有**全部还原成功**才删 journal；任一还原失败则记 [`StoreIssueKind::PersistFailed`]
    /// （`detail` 以 `clear-recovery` 开头），并把 journal 改写成只含失败项，下次启动继续重试——
    /// 已还原成功的文件不会再被旧副本覆盖。journal 读不出来（权限 / 占用）同样保留原样、记 issue。
    ///
    /// journal 认不出（非 JSON / 版本或阶段不认识 / 多出的键）：不能据以回滚，改名为 `.corrupt-<ts>`
    /// 留底并记 [`StoreIssueKind::Corrupt`]；它登记的恢复副本原样留给用户找回。
    /// 改名失败时原件不动、拒写——本会话再清除一次就会覆盖它。
    ///
    /// 每次调用都从「不拒写」起算，拒写与否只看这一次的结论（写入前的重试也走这里）。
    pub(super) fn recover_interrupted_clear(&mut self) {
        self.recovery_blocked = None;
        let journal_file = match_clear_journal_path(&self.file);
        if !journal_file.exists() {
            return;
        }
        let text = match fs::read_to_string(&journal_file) {
            Ok(text) => text,
            Err(error) => {
                let failures = [format!("journal: read: {error}")];
                // 读不出 journal 就不知道哪些文件待还原：一律拒写，等下次重试
                self.recovery_blocked = Some(failures[0].clone());
                self.note_clear_recovery_issue(&failures);
                return;
            }
        };
        let raw = match serde_json::from_str::<ClearJournal>(&text) {
            Ok(raw) if raw.v == 1 && raw.phase == CLEAR_PHASE_MUTATING => raw,
            // 已提交的清空只剩清理没做完——删掉残留副本与 journal，绝不回滚；
            // 已回滚完的同理。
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
    /// 快照 / WAL / 归档还有没还原的，本会话拒写（[`MatchStore::ensure_writable`]）——
    /// 否则下次重试用清空前副本整份覆盖，会话里新落的局会丢。待重投队列的还原是合并，不必拒写。
    ///
    /// 全部还原成功时，先把 journal 原子改写成 `rolled-back`，再删恢复副本、最后删 journal。
    /// 旧实现只删 journal：删不掉（杀软 / 索引器占着刚写的文件）时 journal 仍是 mutating、副本仍在，
    /// 下次启动再回滚一次，本会话新落的局被清空前副本整份覆盖。journal 改写失败时保留副本并拒写，
    /// 只有落盘后的 journal 已不再指向还原成功的旧副本，才允许本会话写新局。
    pub(super) fn finish_clear_journal(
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

    /// 已提交 / 已回滚清空的收尾：删恢复副本、再删 journal；删不掉只记日志（journal 已是
    /// committed / rolled-back，下次启动照样只清理不回滚）。
    /// 刚写完的文件常被杀软 / 索引器短暂占住，所以删除带退避重试。
    pub(super) fn cleanup_committed_clear(&self, journal_file: &Path, copies: &[PathBuf]) {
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

    /// 写入前的闸门：清空中断后的还原没做完就先重试；还原成功则从盘上重载后放行，
    /// 否则拒写（上层把这一局放进重试队列，不丢）。重试按 [`RECOVERY_RETRY_MIN`] 节流。
    pub(super) fn ensure_writable(&mut self) -> Result<(), MatchStoreError> {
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

    pub(in crate::matches) fn clear_recovery_pending(&self) -> bool {
        self.recovery_blocked.is_some()
    }

    #[cfg(test)]
    pub(in crate::matches) fn mark_snapshot_unprotected_for_test(&mut self) {
        self.snapshot_unprotected = true;
    }

    pub(super) fn reopen_options(&self) -> MatchStoreOptions {
        MatchStoreOptions {
            pending_file: self.pending_file.clone(),
            clock: self.clock,
            tz: self.tz,
            fingerprint: Some(Arc::clone(&self.fingerprint)),
        }
    }

    pub(super) fn note_clear_recovery_issue(&mut self, failures: &[String]) {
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
    pub(in crate::matches) fn remember_cleared_matches(
        &self,
        boundary: &mut super::super::CatchupClearBoundary,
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
    /// 返回删除条数。
    ///
    /// 按保护先于破坏的顺序执行：
    /// 恢复副本 → journal → 归档清空 → 快照写空 → WAL 写空 → 改内存。
    /// 副本失败即放弃（此时磁盘一字未动），之后任一步失败按 journal 回滚，内存不变。
    /// 用户可见的备份由调用方事先写成标准备份包（[`super::super::service::MatchService::clear`]）。
    ///
    /// 诊断（`last_clear_*`）先清空再过闸门：闸门拒绝（[`MatchStoreError::RecoveryPending`] /
    /// [`MatchStoreError::AmbiguousWal`] / [`MatchStoreError::Unprotected`]）时 `last_clear_error` 记下本次原因，
    /// 回包不会带着上一次清除的步骤。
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
                // 活动集键记忆随活动集一起清空（失败分支内存仍是 prev，记忆照旧对齐、不动）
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
                // 还原有失败项时保留 journal，下次启动由 recover_interrupted_clear 重试
                self.finish_clear_journal(&journal_file, &journal, &left, &failures);
                Err(error)
            }
        }
    }

    pub(super) fn clear_all_inner(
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

pub(super) fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// 按 journal 把四个文件从恢复副本写回。
///
/// 返回「仍未还原的项」组成的 journal（成功项已摘掉）与失败原因；失败为空即全部还原。
pub(super) fn rollback_clear(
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
        // 待重投队列按合并还原——这一次与下一次重试之间，本会话的 spill 会写进它
        if let Err(error) = merge_pending_from_backup(pending, journal.pending_backup.as_ref()) {
            failures.push(error.to_string());
            left.pending_backup = journal.pending_backup.clone();
        }
    }
    (left, failures)
}

/// 把清空前的待重投队列**并回**当前文件：副本里的条目在前，当前文件里多出来的
/// （本会话 spill 进去的）接在后面；同一条（整条 JSON 相同）只留一份。
/// 仅当前文件不存在时直接还原；读失败或队列形状不明时保留两份文件，不能覆盖尚未确认的待重投记录。
pub(super) fn merge_pending_from_backup(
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
