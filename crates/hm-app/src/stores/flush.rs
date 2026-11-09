//! 收尾：脏数据写盘（品质档案退避）、备份前落盘与拷贝、退出前收尾。

use super::*;

impl Stores {
    /// 写盘防抖的一拍：脏了就落盘（TS 里是各 store 自己的 `persistDebounceMs` 定时器）。
    ///
    /// 写失败不再每拍（250 ms）重试——磁盘满 / 只读 / 被占用时那是每秒 4 次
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
    pub(super) fn flush_dirty_with(&self, now: i64, done_at: impl Fn() -> i64) {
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

    /// 备份前的冲刷（TS `backup-data` 开头那一段）：重试队列 spill、竞技场、品质
    /// 全部落盘，**任何一项失败即返回 `Err`**——否则备份包里是旧轮次 / 缺正在重试的战绩，
    /// 界面却报成功。与写盘退避无关：这里总是真写一次。
    ///
    /// 处于拒写态的存储（竞技场读失败 / 损坏没能留底；品质读失败 / 未来版本）视为
    /// 「无需写盘」——拒写是在保护盘上原文件，备份照常把原文件打进包。旧实现把它当写失败，
    /// 存储一变脏「备份」就恒失败，恰是最需要先手动备份的时候。真的写不出仍中止。
    ///
    /// # Errors
    /// spill 失败（带上文件层错误）或竞技场 / 品质有脏数据却写不出。
    pub fn flush_for_backup(&self) -> Result<(), BackupFlushError> {
        self.matches
            .flush()
            .map_err(BackupFlushError::PendingMatches)?;
        // 经落盘闸：与 flush 循环的锁外作业串行，旧作业不会晚于这一次落地
        if !self.flush_arena() && !self.arena.write_blocked() {
            return Err(BackupFlushError::Arena);
        }
        if !self.flush_quality().0 && !self.with_quality(|q| q.write_blocked()) {
            return Err(BackupFlushError::Quality);
        }
        Ok(())
    }

    /// 把备份白名单复制进 `dest`。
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
            let _decks = self.deck_lib.lock();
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

    /// 品质档案落盘：取落盘闸 → 短持 `quality` 把档案序列化成作业 → **锁外**写盘
    /// （durable，含 fsync）→ 短持 `quality` 记账。返回 `(写成了没有, 连败次数)`。
    ///
    /// 此前整段 `with_quality(|q| q.flush())`：fsync 期间 Tracker 在 `Ctx` 锁内经 [`QualityBridge`]
    /// 学品质 / 读品质都要等这把锁（`Ctx` → `quality` 嵌套，学到品质后 250 ms 内再学一张即中招）。
    pub(super) fn flush_quality(&self) -> (bool, u32) {
        use hm_data::quality::QualityFlushStep;
        let _io = self.quality_io.lock();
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

/// 写盘退避的基准间隔（TS `quality.ts` 的 250 ms）。
pub(super) const FLUSH_RETRY_BASE_MS: u64 = 250;

/// 品质第 `failures` 次连败之后等多久（[`FLUSH_RETRY_BASE_MS`] × 2^(n-1)）。连败
/// [`hm_data::quality::QUALITY_PERSIST_MAX_RETRIES`] 次就停止自动重试，所以不另设上限。
pub(super) fn flush_retry_delay_ms(failures: u32) -> i64 {
    let delay = hm_data::backoff::doubling_ms(FLUSH_RETRY_BASE_MS, failures, u64::MAX);
    i64::try_from(delay).unwrap_or(i64::MAX)
}

impl FlushBackoff {
    pub(super) fn note_quality(&self, ok: bool, retries: u32, now: i64) {
        let next = if ok {
            0
        } else {
            now.saturating_add(flush_retry_delay_ms(retries))
        };
        self.quality_next_at.store(next, Ordering::Relaxed);
    }
}
