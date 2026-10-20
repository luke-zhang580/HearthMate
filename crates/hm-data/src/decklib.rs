//! 卡组库（TS：`archive/electron-ts:src/main/deckLibrary.ts` 的 `DeckLibrary`）。
//!
//! # 磁盘格式
//!
//! ```text
//! decks.json       JSON 数组，JSON.stringify(decks, null, 1)
//!                  [{"id":"…","name":"…","code":"AAEB…","klass":"MAGE",
//!                    "tags":["天梯"],"notes":"…","createdAt":…,"updatedAt":…}]
//! decks.json.wal   增量：每条 "\n" + {"op":"put","deck":{…}} | {"op":"remove","id":"…"} + "\n"
//! ```
//!
//! # 为什么要 WAL（规格 D-22）
//!
//! 「写盘成功再改内存」是本包所有存储的共同不变量。卡组库上限是
//! 1000 副 × `notes` ≤ 100K 字符——每次点「保存」都全量重写一遍快照，
//! 最坏情况是上百 MB 的序列化落在一次点击上。改成每次只 fsync 追加**这一条**操作，
//! 攒够 [`MAX_DECK_WAL_OPS`] 条再压成快照：单次写入量与库规模无关，
//! 不变量一点没松（追加失败即返回错误、内存不动）。
//!
//! # 拒写闸门
//!
//! 读盘 I/O 失败、内容损坏未备份、或元素级损坏备份了却没能重写——
//! 三种情况都置位 `load_failed`，此后 `save` / `update` / `remove` 一律返回
//! [`DeckLibraryError::LoadFailed`]，`compact` 直接跳过。内存里那份是**不完整**的，
//! 写回去就等于用它覆盖用户真实的 `decks.json`。
//!
//! # TS → Rust 对应表
//!
//! | TS | Rust |
//! | --- | --- |
//! | `new DeckLibrary(file)` | [`DeckLibrary::open`] |
//! | `list` / `save` / `update` / `remove` | 同名 snake_case |
//! | `issues()` | [`DeckLibrarySnapshot::issues`] |
//! | `deckLibraryWalPath` | [`deck_library_wal_path`] |
//! | `DECK_LIBRARY_LOAD_FAILED` | [`DeckLibraryError::LoadFailed`] |
//! | `MAX_SAVED_DECKS` / `MAX_DECK_WAL_OPS` | 同名大写常量 |
//! | `deckLibDisplayName` / `deckHeroClassFromDbf` | [`deck_lib_display_name`] / 内联在 `hm-app` 的 `ipc::deck`（英雄 dbfId → 卡库查职业） |

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hm_core::types::{SavedDeck, StoreIssue, StoreIssueKind, StoreKind};
use serde_json::{json, Map, Value};

use crate::clock::Clock;
use crate::fs::atomic::{parent_dir, StaleTempOptions};
use crate::fs::{
    cleanup_stale_temp_files, is_not_found_error, read_json_array_safe, split_jsonl_lines,
    write_file_atomic, write_json_atomic, ArrayReadOptions, AtomicWriteOptions, FsError,
    JsonCorruptKind,
};
use crate::matches::record::clip_utf16;

/// 卡组库条数上限（TS `MAX_SAVED_DECKS`）。
pub const MAX_SAVED_DECKS: usize = 1000;
/// WAL 累计到这么多条就压成快照（TS `MAX_DECK_WAL_OPS`，规格 D-22）。
pub const MAX_DECK_WAL_OPS: usize = 50;

/// 快照文件 → WAL 文件名（TS `deckLibraryWalPath`）。
///
/// 名字进了备份白名单 [`crate::fs::backup::BACKUP_USER_DATA_FILES`]：
/// 不备份 WAL 等于丢掉最近几次保存 / 删除。
#[must_use]
pub fn deck_library_wal_path(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_os_string();
    name.push(".wal");
    PathBuf::from(name)
}

/// 卡组库错误。
#[derive(Debug, thiserror::Error)]
pub enum DeckLibraryError {
    /// 读盘未确认磁盘内容安全，禁止再用内存覆盖 `decks.json`
    /// （TS `DECK_LIBRARY_LOAD_FAILED`，IPC 原样回传该前缀）。
    #[error("deck-library-load-failed")]
    LoadFailed,
    /// 已达 [`MAX_SAVED_DECKS`]。
    #[error("deck limit reached")]
    LimitReached,
    /// 记录本身非法（缺 id / code，或 name 不是字符串）。
    #[error("invalid deck")]
    InvalidDeck,
    /// 底层文件操作失败。
    #[error(transparent)]
    Fs(#[from] FsError),
}

/// 空名用时间戳兜底；已有名只 trim（TS `deckLibDisplayName`）。
#[must_use]
pub fn deck_lib_display_name(name: Option<&str>, fallback: &str) -> String {
    match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => n.to_string(),
        None => fallback.to_string(),
    }
}

/// [`SavedDeck`] 具名字段的驼峰键（未知字段判定的快路径；漏登记的由探针兜底，IR-C-04）。
const SAVED_DECK_KEYS: &[&str] = &[
    "id",
    "name",
    "code",
    "klass",
    "tags",
    "notes",
    "createdAt",
    "updatedAt",
];

/// 能反序列化成 [`SavedDeck`] 的最小对象（探针底座）。
fn saved_deck_probe_base() -> Map<String, Value> {
    let mut base = Map::new();
    base.insert("id".into(), json!(""));
    base.insert("name".into(), json!(""));
    base.insert("code".into(), json!(""));
    base.insert("tags".into(), json!([]));
    base.insert("notes".into(), json!(""));
    base.insert("createdAt".into(), json!(0));
    base.insert("updatedAt".into(), json!(0));
    base
}

fn saved_deck_extra(deck: &SavedDeck) -> &Map<String, Value> {
    &deck.extra
}

/// 一条卡组的清洗（TS `sanitizeSavedDeck`）。
///
/// `now_ms` 用于补缺省的 `createdAt` / `updatedAt`。
///
/// 本构建不认识的字段原样收进 `extra`（IR-C-04）：WAL 与快照压缩照写，新构建加的字段
/// 在旧构建下不再被剥掉。
#[must_use]
pub fn sanitize_saved_deck(raw: &Value, now_ms: i64) -> Option<SavedDeck> {
    let v = raw.as_object()?;
    let id = v.get("id")?.as_str().filter(|s| !s.is_empty())?;
    let code = v.get("code")?.as_str().filter(|s| !s.is_empty())?;
    let name = v.get("name")?.as_str()?;
    let created_at = v
        .get("createdAt")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .map_or(now_ms, |n| n as i64);
    let updated_at = v
        .get("updatedAt")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .map_or(created_at, |n| n as i64);
    Some(SavedDeck {
        id: clip_utf16(id, 128),
        name: clip_utf16(name, 500),
        code: clip_utf16(code, 20_000),
        klass: v
            .get("klass")
            .and_then(Value::as_str)
            .map(|k| clip_utf16(k, 100)),
        tags: v
            .get("tags")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(Value::as_str)
                    .take(100)
                    .map(|t| clip_utf16(t, 100))
                    .collect()
            })
            .unwrap_or_default(),
        notes: v
            .get("notes")
            .and_then(Value::as_str)
            .map_or_else(String::new, |n| clip_utf16(n, 100_000)),
        created_at,
        updated_at,
        extra: crate::unknown_fields::unknown_fields::<SavedDeck>(
            v,
            SAVED_DECK_KEYS,
            saved_deck_probe_base,
            saved_deck_extra,
        ),
    })
}

/// 新增 / 修改卡组时的可写字段（TS `save` / `update` 的 `partial` / `patch`）。
#[derive(Debug, Clone, Default)]
pub struct DeckPatch {
    /// 卡组名。
    pub name: Option<String>,
    /// 卡组码。
    pub code: Option<String>,
    /// 职业。
    pub klass: Option<String>,
    /// 标签。
    pub tags: Option<Vec<String>>,
    /// 备注。
    pub notes: Option<String>,
}

/// WAL 行（TS `DeckWalOp`）。
#[derive(Debug, Clone)]
enum DeckWalOp {
    Put(Box<SavedDeck>),
    Remove(String),
}

impl DeckWalOp {
    fn to_json(&self) -> Value {
        match self {
            Self::Put(deck) => json!({ "op": "put", "deck": deck }),
            Self::Remove(id) => json!({ "op": "remove", "id": id }),
        }
    }
}

/// 热帧认领卡组只需要 id 与码，不复制名称、备注或未知持久化字段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeckLibraryRow {
    pub id: String,
    pub code: String,
}

/// 已完成写入的轻量发布面；修订号、问题与卡组投影一起换入。
#[derive(Debug, Default)]
pub struct DeckLibrarySnapshot {
    pub revision: u64,
    pub issues: Arc<Vec<StoreIssue>>,
    pub decks: Arc<Vec<DeckLibraryRow>>,
}

/// 与卡组库写锁独立的读句柄；读者不会排在 WAL fsync 或压缩后面。
#[derive(Debug, Clone, Default)]
pub struct DeckLibraryReader {
    published: Arc<Mutex<Arc<DeckLibrarySnapshot>>>,
}

impl DeckLibraryReader {
    #[must_use]
    pub fn snapshot(&self) -> Arc<DeckLibrarySnapshot> {
        Arc::clone(
            &self
                .published
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
}

/// 卡组库。
#[derive(Debug)]
pub struct DeckLibrary {
    file: PathBuf,
    wal_file: PathBuf,
    decks: Vec<SavedDeck>,
    load_failed: bool,
    issue_list: Vec<StoreIssue>,
    wal_ops: usize,
    clock: Clock,
    id_seq: u64,
    revision: u64,
    reader: DeckLibraryReader,
}

fn base_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

impl DeckLibrary {
    /// 打开（或首次创建）卡组库。构造过程永不失败，问题发布到 [`DeckLibrarySnapshot::issues`]。
    #[must_use]
    pub fn open(file: &Path, clock: Clock) -> Self {
        let mut lib = Self {
            file: file.to_path_buf(),
            wal_file: deck_library_wal_path(file),
            decks: Vec::new(),
            load_failed: false,
            issue_list: Vec::new(),
            wal_ops: 0,
            clock,
            id_seq: 0,
            revision: 0,
            reader: DeckLibraryReader::default(),
        };
        let dir = parent_dir(file);
        for base in [base_name(file), base_name(&lib.wal_file)] {
            let _ = cleanup_stale_temp_files(
                &dir,
                &StaleTempOptions {
                    base_name: Some(&base),
                    ..StaleTempOptions::default()
                },
            );
        }
        let now = clock.now_ms();
        let read = read_json_array_safe(
            file,
            &ArrayReadOptions {
                rewrite: true,
                indent: Some(1),
                clock,
            },
            |raw| sanitize_saved_deck(raw, now),
        );
        lib.decks = read.value;
        if let Some(error) = read.read_error {
            lib.load_failed = true;
            lib.note_issue(
                StoreIssueKind::ReadError,
                None,
                None,
                None,
                Some(error.to_string()),
            );
        }
        if let Some(info) = read.corrupt {
            // Encoding（CR-31，非法 UTF-8 有损读入）：已复制留底即可正常运行
            if info.backup.is_none() || (info.kind == JsonCorruptKind::Elements && !info.rewritten)
            {
                lib.load_failed = true;
            }
            lib.note_issue(
                StoreIssueKind::Corrupt,
                info.backup.as_deref().map(base_name),
                info.dropped.map(|n| n as i64),
                info.total.map(|n| n as i64),
                (info.kind == JsonCorruptKind::Encoding)
                    .then(|| crate::fs::INVALID_UTF8_DETAIL.to_string()),
            );
        }
        // 快照之后的增量操作（D-22）；**读失败时也重放**——
        // 这些是比快照更新的真实卡组，且此后一律拒写。
        lib.replay_wal(now);
        lib.publish();
        lib
    }

    /// 在装配期取一次；之后可在不借用卡组库的情况下读取最新发布面。
    #[must_use]
    pub fn reader(&self) -> DeckLibraryReader {
        self.reader.clone()
    }

    fn publish(&self) {
        let previous = self.reader.snapshot();
        let same_decks = self.decks.len() == previous.decks.len()
            && self
                .decks
                .iter()
                .zip(previous.decks.iter())
                .all(|(deck, row)| deck.id == row.id && deck.code == row.code);
        let same_issues = self.issue_list == *previous.issues;
        if previous.revision == self.revision && same_decks && same_issues {
            return;
        }
        let decks = if same_decks {
            Arc::clone(&previous.decks)
        } else {
            Arc::new(
                self.decks
                    .iter()
                    .map(|deck| DeckLibraryRow {
                        id: deck.id.clone(),
                        code: deck.code.clone(),
                    })
                    .collect(),
            )
        };
        let issues = if same_issues {
            Arc::clone(&previous.issues)
        } else {
            Arc::new(self.issue_list.clone())
        };
        *self
            .reader
            .published
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::new(DeckLibrarySnapshot {
            revision: self.revision,
            issues,
            decks,
        });
    }

    fn note_issue(
        &mut self,
        kind: StoreIssueKind,
        backup: Option<String>,
        dropped: Option<i64>,
        total: Option<i64>,
        detail: Option<String>,
    ) {
        self.issue_list.retain(|item| item.kind != kind);
        self.issue_list.push(StoreIssue {
            store: StoreKind::Decks,
            kind,
            ts: self.clock.now_ms(),
            backup,
            dropped,
            total,
            detail,
        });
    }

    /// 是否已进入拒写模式。
    #[must_use]
    pub fn load_failed(&self) -> bool {
        self.load_failed
    }

    /// 快照拷贝（TS `list()`）：调用方改动不会污染内部状态。
    #[must_use]
    pub fn list(&self) -> Vec<SavedDeck> {
        self.decks.clone()
    }

    /// 条数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.decks.len()
    }

    /// 是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.decks.is_empty()
    }

    fn assert_writable(&self) -> Result<(), DeckLibraryError> {
        if self.load_failed {
            return Err(DeckLibraryError::LoadFailed);
        }
        Ok(())
    }

    /// 时间前缀便于排查 + 48 位随机（TS `newId`，规格 D-34）。
    ///
    /// Rust 侧用「时钟 + 进程内序号」代替 `randomBytes(6)`：
    /// 这个 id 只是本地存档主键，不跨进程比对。
    fn new_id(&mut self) -> String {
        self.id_seq += 1;
        format!("{:x}{:012x}", self.clock.now_ms(), self.id_seq)
    }

    /// 新增一套卡组（TS `save`）。
    ///
    /// # Errors
    /// 拒写模式、已达上限、或记录非法 / 落盘失败。
    pub fn save(&mut self, patch: &DeckPatch) -> Result<SavedDeck, DeckLibraryError> {
        self.assert_writable()?;
        if self.decks.len() >= MAX_SAVED_DECKS {
            return Err(DeckLibraryError::LimitReached);
        }
        let now = self.clock.now_ms();
        let id = self.new_id();
        let deck = sanitize_saved_deck(
            &json!({
                "id": id,
                "name": patch.name.clone().unwrap_or_default(),
                "code": patch.code.clone().unwrap_or_default(),
                "klass": patch.klass,
                "tags": patch.tags.clone().unwrap_or_default(),
                "notes": patch.notes.clone().unwrap_or_default(),
                "createdAt": now,
                "updatedAt": now,
            }),
            now,
        )
        .ok_or(DeckLibraryError::InvalidDeck)?;
        let mut next = self.decks.clone();
        next.push(deck.clone());
        self.commit(&DeckWalOp::Put(Box::new(deck.clone())), next)?;
        Ok(deck)
    }

    /// 改一套卡组（TS `update`）；id 不存在返回 `Ok(None)`。
    ///
    /// `id` 与 `createdAt` 不可改，`updatedAt` 由本方法打。
    ///
    /// # Errors
    /// 拒写模式、记录非法或落盘失败。
    pub fn update(
        &mut self,
        id: &str,
        patch: &DeckPatch,
    ) -> Result<Option<SavedDeck>, DeckLibraryError> {
        self.assert_writable()?;
        let Some(idx) = self.decks.iter().position(|d| d.id == id) else {
            return Ok(None);
        };
        let cur = self.decks[idx].clone();
        let now = self.clock.now_ms();
        let mut merged = json!({
            "id": cur.id,
            "name": patch.name.clone().unwrap_or(cur.name),
            "code": patch.code.clone().unwrap_or(cur.code),
            "klass": patch.klass.clone().or(cur.klass),
            "tags": patch.tags.clone().unwrap_or(cur.tags),
            "notes": patch.notes.clone().unwrap_or(cur.notes),
            "createdAt": cur.created_at,
            "updatedAt": now,
        });
        // IR-C-04：本构建不认识的字段随改动原样带上（改名 / 改备注不该剥掉新构建写的字段）
        if let Value::Object(map) = &mut merged {
            for (key, value) in cur.extra {
                map.entry(key).or_insert(value);
            }
        }
        let next_deck = sanitize_saved_deck(&merged, now).ok_or(DeckLibraryError::InvalidDeck)?;
        let mut next = self.decks.clone();
        next[idx] = next_deck.clone();
        self.commit(&DeckWalOp::Put(Box::new(next_deck.clone())), next)?;
        Ok(Some(next_deck))
    }

    /// 删一套卡组（TS `remove`）；返回是否真的删掉了。
    ///
    /// # Errors
    /// 拒写模式或落盘失败。
    pub fn remove(&mut self, id: &str) -> Result<bool, DeckLibraryError> {
        self.assert_writable()?;
        let next: Vec<SavedDeck> = self.decks.iter().filter(|d| d.id != id).cloned().collect();
        if next.len() == self.decks.len() {
            return Ok(false);
        }
        self.commit(&DeckWalOp::Remove(id.to_string()), next)?;
        Ok(true)
    }

    /// 增量写盘（TS `commit`，规格 D-22）：**先追加 WAL 再改内存**。
    fn commit(&mut self, op: &DeckWalOp, next: Vec<SavedDeck>) -> Result<(), DeckLibraryError> {
        self.assert_writable()?;
        self.append_wal(op)?;
        self.decks = next;
        self.revision += 1;
        // WAL 已耐久落盘；先发布新内容，随后的整库压缩不阻挡热读。
        self.publish();
        if self.wal_ops >= MAX_DECK_WAL_OPS {
            self.compact();
        }
        Ok(())
    }

    fn append_wal(&mut self, op: &DeckWalOp) -> Result<(), DeckLibraryError> {
        let dir = parent_dir(&self.wal_file);
        fs::create_dir_all(&dir).map_err(|e| FsError::io("mkdir", &dir, e))?;
        let mut handle = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.wal_file)
            .map_err(|e| FsError::io("open", &self.wal_file, e))?;
        // 每条前置换行：上次崩溃留下半行时，本条仍是独立可恢复的 JSON 行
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

    /// 把 WAL 逐条套到快照上（TS `replayWal`）；坏行跳过，末尾坏行会被去掉。
    fn replay_wal(&mut self, now_ms: i64) {
        // CR-31：按字节读、按字节切行；截在多字节字符中间的行只算坏行
        let bytes = match fs::read(&self.wal_file) {
            Ok(bytes) => bytes,
            Err(error) => {
                // ENOENT = 首次使用；其它读失败按快照读失败同口径拒写，
                // 禁止用不完整内存压缩覆盖 WAL。
                if is_not_found_error(&error) {
                    return;
                }
                self.load_failed = true;
                self.note_issue(
                    StoreIssueKind::ReadError,
                    None,
                    None,
                    None,
                    Some(format!("wal: {error}")),
                );
                return;
            }
        };
        let mut valid_lines: Vec<&str> = Vec::new();
        let mut invalid = false;
        for line in split_jsonl_lines(&bytes) {
            let Some(line) = line else {
                invalid = true;
                continue;
            };
            if line.trim().is_empty() {
                continue;
            }
            let parsed = serde_json::from_str::<Value>(line)
                .ok()
                .and_then(|value| parse_deck_wal_op(&value, now_ms));
            match parsed {
                None => {
                    invalid = true;
                    continue;
                }
                Some(DeckWalOp::Put(deck)) => {
                    match self.decks.iter().position(|d| d.id == deck.id) {
                        Some(idx) => self.decks[idx] = *deck,
                        None => self.decks.push(*deck),
                    }
                }
                Some(DeckWalOp::Remove(id)) => self.decks.retain(|d| d.id != id),
            }
            valid_lines.push(line);
            self.wal_ops += 1;
        }
        if invalid {
            // 原 WAL 仍在；本次已按合法行恢复，下次启动再试
            let body = if valid_lines.is_empty() {
                String::new()
            } else {
                format!("{}\n", valid_lines.join("\n"))
            };
            if let Err(error) = write_file_atomic(
                &self.wal_file,
                body.as_bytes(),
                AtomicWriteOptions::durable(),
            ) {
                // C3-12：下次启动再试，但要留痕
                tracing::warn!("[decks] WAL 坏行剔除重写失败（下次启动再试）：{error}");
            }
        }
    }

    /// 快照压缩（TS `compact`）：全量原子重写 `decks.json`，成功后清空 WAL。
    ///
    /// 读失败时不压缩（内存可能不完整，绝不覆盖磁盘）；压缩失败只记 issue——
    /// 操作已在 WAL 里落盘，数据仍完整，下次操作会再试。
    pub fn compact(&mut self) {
        if self.load_failed {
            return;
        }
        let result = write_json_atomic(
            &self.file,
            &self.decks,
            Some(1),
            AtomicWriteOptions::durable(),
        )
        .and_then(|()| write_file_atomic(&self.wal_file, b"", AtomicWriteOptions::durable()));
        match result {
            Ok(()) => self.wal_ops = 0,
            Err(error) => self.note_issue(
                StoreIssueKind::PersistFailed,
                None,
                None,
                None,
                Some(error.to_string()),
            ),
        }
        self.publish();
    }
}

/// 恢复前校验（审阅 A01，`fs::backup_verify`）用：这一行在 `replay_wal` 里算不算合法记录——同一套
/// 「JSON 解析 + `parse_deck_wal_op`」，校验口径不会比真实重放更严或更松。
pub(crate) fn deck_wal_line_is_valid(line: &str, now_ms: i64) -> bool {
    serde_json::from_str::<Value>(line)
        .ok()
        .and_then(|value| parse_deck_wal_op(&value, now_ms))
        .is_some()
}

fn parse_deck_wal_op(value: &Value, now_ms: i64) -> Option<DeckWalOp> {
    let obj = value.as_object()?;
    match obj.get("op")?.as_str()? {
        "put" => Some(DeckWalOp::Put(Box::new(sanitize_saved_deck(
            obj.get("deck")?,
            now_ms,
        )?))),
        "remove" => {
            let id = obj.get("id")?.as_str().filter(|s| !s.is_empty())?;
            Some(DeckWalOp::Remove(id.to_string()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(name: &str, code: &str) -> DeckPatch {
        DeckPatch {
            name: Some(name.to_string()),
            code: Some(code.to_string()),
            ..DeckPatch::default()
        }
    }

    fn clock() -> Clock {
        Clock::Fixed(1_768_478_400_000)
    }

    #[test]
    fn save_update_remove_round_trip_through_wal() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("decks.json");
        let id = {
            let mut lib = DeckLibrary::open(&file, clock());
            let reader = lib.reader();
            assert!(reader.snapshot().decks.is_empty());
            let deck = lib.save(&patch("速攻猎", "AAEB")).expect("保存");
            let saved = reader.snapshot();
            assert_eq!(saved.revision, 1);
            assert_eq!(saved.decks[0].id, deck.id);
            assert_eq!(saved.decks[0].code, "AAEB");
            lib.update(
                &deck.id,
                &DeckPatch {
                    notes: Some("改过".into()),
                    ..DeckPatch::default()
                },
            )
            .expect("修改");
            let updated = reader.snapshot();
            assert_eq!(updated.revision, 2);
            assert!(
                Arc::ptr_eq(&saved.decks, &updated.decks),
                "改备注复用轻投影"
            );
            lib.save(&patch("要删的", "AAEC")).expect("保存");
            assert_eq!(reader.snapshot().decks.len(), 2);
            assert_eq!(saved.decks.len(), 1, "旧发布面保持不变");
            deck.id
        };
        // 没 compact：快照还不存在，全靠 WAL 重放
        assert!(!file.exists());
        let mut lib = DeckLibrary::open(&file, clock());
        let reader = lib.reader();
        assert_eq!(lib.len(), 2);
        assert_eq!(reader.snapshot().decks.len(), 2, "启动发布含 WAL 重放结果");
        assert_eq!(lib.list()[0].notes, "改过");
        let extra = lib.list()[1].id.clone();
        assert!(lib.remove(&extra).expect("删除"));
        assert_eq!(reader.snapshot().decks.len(), 1);
        let removed_revision = reader.snapshot().revision;
        assert!(!lib.remove("nope").expect("删不存在的"));
        assert_eq!(reader.snapshot().revision, removed_revision);
        drop(lib);
        let lib = DeckLibrary::open(&file, clock());
        assert_eq!(lib.len(), 1);
        assert_eq!(lib.list()[0].id, id);
    }

    #[test]
    fn wal_frames_are_newline_wrapped_and_compaction_clears_them() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("decks.json");
        let mut lib = DeckLibrary::open(&file, clock());
        let reader = lib.reader();
        lib.save(&patch("a", "AAEB")).expect("保存");
        let saved = reader.snapshot();
        let wal = fs::read_to_string(deck_library_wal_path(&file)).expect("读 WAL");
        assert!(wal.starts_with('\n'), "每条前置换行");
        lib.compact();
        assert_eq!(
            fs::read_to_string(deck_library_wal_path(&file)).expect("读 WAL"),
            "",
            "压缩后清空 WAL"
        );
        assert!(fs::read_to_string(&file)
            .expect("读快照")
            .starts_with("[\n {"));
        assert!(
            Arc::ptr_eq(&saved, &reader.snapshot()),
            "压缩不改变内容修订"
        );

        // WAL 写失败不能提前发布未提交的卡组。
        let wal = deck_library_wal_path(&file);
        fs::remove_file(&wal).expect("删 WAL");
        fs::create_dir(&wal).expect("占位 WAL");
        assert!(lib.save(&patch("未落盘", "AAEC")).is_err());
        assert!(Arc::ptr_eq(&saved, &reader.snapshot()));
        fs::remove_dir(&wal).expect("解除 WAL 占位");

        // 压缩失败的问题也发布；已耐久落盘的卡组与轻投影不变。
        fs::remove_file(&file).expect("删快照");
        fs::create_dir(&file).expect("占位快照");
        lib.compact();
        let failed = reader.snapshot();
        assert_eq!(failed.revision, saved.revision);
        assert!(Arc::ptr_eq(&failed.decks, &saved.decks));
        assert!(failed
            .issues
            .iter()
            .any(|i| i.kind == StoreIssueKind::PersistFailed));

        // 宿主持有写库锁时，独立读句柄仍可读取上次提交的发布面。
        let writer = Mutex::new(lib);
        let _writing = writer.lock().expect("写锁");
        let (send, receive) = std::sync::mpsc::channel();
        let reading = std::thread::spawn(move || send.send(reader.snapshot()).expect("读快照"));
        let visible = receive
            .recv_timeout(std::time::Duration::from_secs(3))
            .expect("热读不能等待写库锁");
        assert_eq!(visible.decks.len(), 1);
        reading.join().expect("读取线程");
    }

    #[test]
    fn broken_wal_lines_are_dropped_and_healed() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("decks.json");
        let wal = deck_library_wal_path(&file);
        fs::write(
            &wal,
            "\n{\"op\":\"put\",\"deck\":{\"id\":\"a\",\"name\":\"n\",\"code\":\"AAEB\"}}\n\n{\"op\":\"put\",\"deck\":{\n\n{\"op\":\"nope\"}\n\n{\"op\":\"put\",\"deck\":{\"id\":\"b\",\"name\":\"m\",\"code\":\"AAEC\"}}\n",
        )
        .expect("写 WAL");
        let lib = DeckLibrary::open(&file, clock());
        assert_eq!(lib.len(), 2);
        let healed = fs::read_to_string(&wal).expect("读回");
        assert_eq!(
            healed.lines().filter(|l| !l.trim().is_empty()).count(),
            2,
            "坏行应被剔除并原子重写"
        );
    }

    #[test]
    fn wal_tail_cut_inside_utf8_char_is_a_bad_line_not_a_read_error() {
        // CR-31：WAL 截在多字节 UTF-8 中间不能让整个卡组库永久拒写
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("decks.json");
        let wal = deck_library_wal_path(&file);
        let mut body =
            "\n{\"op\":\"put\",\"deck\":{\"id\":\"a\",\"name\":\"速攻\",\"code\":\"AAEB\"}}\n\n"
                .as_bytes()
                .to_vec();
        body.extend_from_slice("{\"op\":\"put\",\"deck\":{\"id\":\"b\",\"name\":\"".as_bytes());
        body.extend_from_slice(&"速".as_bytes()[..2]); // 半个汉字，进程在这里被杀
        fs::write(&wal, &body).expect("写 WAL");
        let mut lib = DeckLibrary::open(&file, clock());
        assert!(!lib.load_failed(), "坏尾巴只算坏行");
        assert_eq!(lib.len(), 1);
        assert_eq!(lib.list()[0].name, "速攻");
        lib.save(&patch("新", "AAEC")).expect("仍可写");
        let healed = fs::read(&wal).expect("读回");
        assert!(std::str::from_utf8(&healed).is_ok(), "坏行已剔除");
    }

    #[test]
    fn snapshot_with_invalid_utf8_is_read_lossily_and_backed_up() {
        // CR-31：用户用 GBK 记事本存过 decks.json → 有损读 + 留底 + 记 issue，而不是永久拒写
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("decks.json");
        let mut body = br#"[{"id":"a","name":""#.to_vec();
        body.extend_from_slice(&[0xcb, 0xd9, 0xb9, 0xa5]); // 「速攻」的 GBK 字节
        body.extend_from_slice(br#"","code":"AAEB"}]"#);
        fs::write(&file, &body).expect("写");
        let mut lib = DeckLibrary::open(&file, clock());
        assert!(!lib.load_failed(), "有备份即可正常运行");
        assert_eq!(lib.len(), 1);
        assert!(lib.list()[0].name.contains('\u{fffd}'));
        let backup = dir.path().join("decks.json.corrupt-1768478400000");
        assert_eq!(fs::read(&backup).expect("留底"), body, "原始字节原样留底");
        let snapshot = lib.reader().snapshot();
        let issue = snapshot
            .issues
            .iter()
            .find(|i| i.kind == StoreIssueKind::Corrupt)
            .expect("记 issue");
        assert_eq!(
            issue.backup.as_deref(),
            Some("decks.json.corrupt-1768478400000")
        );
        lib.save(&patch("新", "AAEC")).expect("仍可写");
    }

    #[test]
    fn element_corruption_without_backup_blocks_writes() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("decks.json");
        fs::write(&file, r#"[{"id":"a","name":"n","code":"AAEB"},null]"#).expect("写");
        // 占住备份名，让复制备份失败
        fs::create_dir(dir.path().join("decks.json.corrupt-1768478400000")).expect("占位");
        let mut lib = DeckLibrary::open(&file, clock());
        assert!(lib.load_failed(), "没备份成功必须拒写");
        let err = lib.save(&patch("x", "AAEB")).expect_err("必须拒绝");
        assert_eq!(err.to_string(), "deck-library-load-failed");
        assert_eq!(
            fs::read_to_string(&file).expect("读回"),
            r#"[{"id":"a","name":"n","code":"AAEB"},null]"#,
            "原始文件必须原样保留"
        );
    }

    #[test]
    fn sanitize_requires_id_code_and_name() {
        let now = 7;
        assert!(sanitize_saved_deck(&json!({ "id": "a", "code": "c", "name": "" }), now).is_some());
        assert!(sanitize_saved_deck(&json!({ "id": "", "code": "c", "name": "n" }), now).is_none());
        assert!(sanitize_saved_deck(&json!({ "id": "a", "name": "n" }), now).is_none());
        assert!(sanitize_saved_deck(&json!({ "id": "a", "code": "c" }), now).is_none());
        // 缺时间戳时用 now 补，updatedAt 跟随 createdAt
        let deck = sanitize_saved_deck(&json!({ "id": "a", "code": "c", "name": "n" }), now)
            .expect("清洗");
        assert_eq!((deck.created_at, deck.updated_at), (now, now));
    }

    /// IR-C-04：卡组库保留本构建不认识的字段——快照压缩、WAL 重放、改备注都原样带着。
    /// 旧实现按已知字段重建，新构建加的字段在旧构建下一次压缩（每 50 次操作）就整批剥掉。
    #[test]
    fn unknown_deck_fields_survive_compaction_wal_and_update() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("decks.json");
        fs::write(
            &file,
            r#"[{"id":"a","name":"n","code":"AAEB","futureField":{"x":1}}]"#,
        )
        .expect("写");
        let field_of = |id: &str| -> Value {
            let rows: Value =
                serde_json::from_str(&fs::read_to_string(&file).expect("读")).expect("json");
            rows.as_array()
                .expect("数组")
                .iter()
                .find(|d| d["id"] == json!(id))
                .map_or(Value::Null, |d| d["futureField"].clone())
        };
        {
            let mut lib = DeckLibrary::open(&file, clock());
            lib.update(
                "a",
                &DeckPatch {
                    notes: Some("改过".into()),
                    ..DeckPatch::default()
                },
            )
            .expect("修改");
            for i in 0..MAX_DECK_WAL_OPS {
                lib.save(&patch(&format!("d{i}"), "AAEC")).expect("保存");
            }
            assert_eq!(field_of("a"), json!({ "x": 1 }), "自动压缩后仍在");
            lib.compact();
        }
        // 新构建写的 WAL put 带新字段 → 重放 → 压缩
        fs::write(
            deck_library_wal_path(&file),
            "\n{\"op\":\"put\",\"deck\":{\"id\":\"b\",\"name\":\"m\",\"code\":\"AAEC\",\"futureField\":2}}\n",
        )
        .expect("写 WAL");
        let mut lib = DeckLibrary::open(&file, clock());
        lib.compact();
        assert_eq!(field_of("b"), json!(2));
        assert_eq!(field_of("a"), json!({ "x": 1 }));
        let a = lib.list().into_iter().find(|d| d.id == "a").expect("在");
        assert_eq!(a.notes, "改过");
        assert_eq!(a.extra.get("futureField"), Some(&json!({ "x": 1 })));
    }

    /// IR-C-04：登记表与类型的具名字段一致；没有未知字段的旧记录写出来与以前相同（R2）。
    #[test]
    fn saved_deck_key_table_matches_the_type() {
        for key in SAVED_DECK_KEYS {
            assert!(
                crate::unknown_fields::is_named_field::<SavedDeck>(
                    key,
                    saved_deck_probe_base,
                    saved_deck_extra
                ),
                "{key} 不是 SavedDeck 的具名字段"
            );
        }
        let deck = sanitize_saved_deck(
            &json!({
                "id": "a", "name": "n", "code": "c", "klass": "MAGE", "tags": ["t"],
                "notes": "x", "createdAt": 1, "updatedAt": 2,
            }),
            7,
        )
        .expect("清洗");
        assert!(deck.extra.is_empty());
        let out = serde_json::to_value(&deck).expect("序列化");
        let keys: Vec<&String> = out.as_object().expect("对象").keys().collect();
        assert_eq!(keys, SAVED_DECK_KEYS.to_vec());
    }

    #[test]
    fn display_name_falls_back_on_blank() {
        assert_eq!(deck_lib_display_name(Some("  x  "), "fb"), "x");
        assert_eq!(deck_lib_display_name(Some("   "), "fb"), "fb");
        assert_eq!(deck_lib_display_name(None, "fb"), "fb");
    }

    #[test]
    fn limit_is_enforced() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut lib = DeckLibrary::open(&dir.path().join("decks.json"), clock());
        lib.decks = (0..MAX_SAVED_DECKS)
            .map(|i| SavedDeck {
                id: format!("d{i}"),
                code: "AAEB".into(),
                ..SavedDeck::default()
            })
            .collect();
        let err = lib.save(&patch("x", "AAEB")).expect_err("必须拒绝");
        assert_eq!(err.to_string(), "deck limit reached");
    }
}
