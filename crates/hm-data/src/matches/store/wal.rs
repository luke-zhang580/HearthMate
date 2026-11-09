//! 预写日志：追加、读取与重放、单行解析，以及写后压缩。

use super::*;

/// WAL 累计到这么多条就压缩快照。
pub(super) const MAX_WAL_OPS: usize = 100;

/// WAL 行。
#[derive(Debug, Clone)]
pub(super) enum WalOp {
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
pub(super) enum WalLine {
    Op(WalOp),
    /// `checkpoint` 行带不出合法的 `snapshotHash`：提交边界无从判断，整份 WAL 不可用。
    UnknownCheckpoint,
    Bad,
}

impl WalOp {
    pub(super) fn is_checkpoint(&self) -> bool {
        matches!(self, Self::Checkpoint { .. })
    }

    /// 序列化成 WAL 行，保持既有磁盘格式的字段顺序。
    pub(super) fn to_json(&self) -> Value {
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

impl MatchStore {
    /// 追加一帧 WAL：`"\n" + JSON + "\n"`，写完即 fsync。
    pub(super) fn append_wal(&mut self, op: &WalOp) -> Result<(), MatchStoreError> {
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

    /// 写操作之后的压缩。本次写入已在 WAL 与内存里：压缩失败（磁盘将满——几 KB 的 WAL 行
    /// 写得进、十几 MB 的快照写不进）不影响它的成功返回，改记 `PersistFailed`（`detail` 为 `compact`，
    /// 系统原因进 `error`），并退避 [`MAX_WAL_OPS`] 次写操作再试。旧实现整体返回 `Err`：宿主把已落库的局放进重试队列、
    /// 跳过侧车补录登记，之后每一局都再整份序列化 + 失败写一遍。
    pub(super) fn compact_after_write(&mut self) {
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

    /// 压缩快照。
    ///
    /// # Errors
    /// WAL 追加或原子写失败。
    pub(super) fn compact(&mut self) -> Result<(), MatchStoreError> {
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
    pub(super) fn fail_compact_at(&self, stage: &str) -> Result<(), MatchStoreError> {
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

    /// 读 WAL 并逐行解析（开档只读这一遍）。没有 WAL、读失败、有认不出的检查点时返回 `None`：
    /// 读失败与认不出的检查点都置拒写闸门并记 `read-error`，后者原件一字不动。
    pub(super) fn load_wal(&mut self) -> Option<WalLoad> {
        // 按字节读、按字节切行；截在多字节字符中间的尾行只算坏行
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

    pub(super) fn replay_wal(&mut self, wal: WalLoad) {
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
                    // 下次启动再试，但要留痕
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

    pub(super) fn apply_wal_op(&mut self, op: &WalOp) {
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
                // 与实时写入同一套就位规则，重放后的顺序与写入时一致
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

    pub(super) fn apply_note(&mut self, key: &str, note: &str) {
        if let Some(index) = self.records.iter().position(|r| record_matches_key(r, key)) {
            self.records[index].note = Some(note.to_string());
        }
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

/// 解析一行 WAL。
pub(super) fn parse_wal_line(line: &str) -> WalLine {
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
pub(super) fn parse_wal_op(obj: &serde_json::Map<String, Value>) -> Option<WalOp> {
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
                note: super::super::record::clip_utf16(note, 100_000),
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
