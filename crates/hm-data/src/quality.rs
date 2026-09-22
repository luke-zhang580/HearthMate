//! 品质档案（TS：`archive/electron-ts:src/main/quality.ts` 的 `QualityStore`）。
//!
//! 记住「某张卡（dbfId）见过的最高品质」：1 金色 / 2 钻石 / 3 异画。
//! 对局中从 `Power.log` 的 `PREMIUM` 标签学习，跨对局持久化——
//! 卡组码本身不携带品质信息，这是唯一可靠的数据来源。
//!
//! # 磁盘格式 v2
//!
//! ```text
//! quality.json   {"version":2,"global":{"<dbfId>":1|2|3}}
//! ```
//!
//! **旧格式**（无 `version` 字段，`deckKey → { dbfId: premium }`）读到时迁移：
//! 全部合并进全局档案，同 dbf 冲突宁可保守**取最高**品质，随后以 v2 重写落盘。
//!
//! v2 起主存储是全局 dbfId 档案，理由是品质属于收藏而非某套卡组：
//! 按 deckKey 存会在「改一张卡 = 新 deckKey」时整套重学。
//! [`QualityStore::get`] 保持旧签名，返回全局档案的投影；消费方只把命中卡组条目的
//! dbf 投出去，卡组外的自然被忽略。有意接受的局限：同一张卡在不同卡组放不同版本时，
//! 一律按已见过的最高品质显示。
//!
//! # 三道拒写闸门
//!
//! | 情况 | 后果 |
//! | --- | --- |
//! | 读盘 I/O 失败 | 内存是空档案，写回去等于抹掉用户积累 → 本生命周期拒写 |
//! | 根形状损坏且**备份失败** | 原始坏档还在原地，不得覆盖 → 拒写 |
//! | `global` 字段坏 / 丢条目且备份失败 | 同上（规格 P2-17：此前它坏掉既不备份也不透出，下一次 `set()` 就把清零后的档案原子写回） |
//! | 读到**未来版本** | 降级运行时学到的品质不得用 v2 空档案覆盖新格式 → 拒写 |
//!
//! # 与 TS 的一处结构差异：写盘重试
//!
//! TS 用 `setTimeout` 做 250 ms 防抖 + 失败后翻倍退避（最多 3 次）。
//! Rust 侧存储不自带事件循环：[`QualityStore::flush`] 是同步的，
//! [`QualityStore::persist_retries`] 暴露已失败次数，由 hm-app 在事件循环里择机重试。
//! 「失败几次后放弃并记 issue」「新的学习重置重试预算」两条语义保留。

use std::path::{Path, PathBuf};

use hm_core::types::{StoreIssue, StoreIssueKind, StoreKind};
use indexmap::IndexMap;
use serde::Serialize;
use serde_json::Value;

use crate::clock::Clock;
use crate::fs::atomic::{parent_dir, StaleTempOptions};
use crate::fs::{
    cleanup_stale_temp_files, copy_exclusive, prune_corrupt_backups, read_json_object_safe,
    write_json_atomic, AtomicWriteOptions,
};

/// 磁盘格式版本（TS `QUALITY_FILE_VERSION`）。
pub const QUALITY_FILE_VERSION: i64 = 2;
/// 全局 dbfId 条目上限；超出按插入序滚动淘汰最旧（TS `MAX_QUALITY_ENTRIES`）。
///
/// 正常收藏（数千张）远达不到。
pub const MAX_QUALITY_ENTRIES: usize = 20_000;
/// 写盘失败后的最大重试次数（含首次）（TS `QUALITY_PERSIST_MAX_RETRIES`）。
pub const QUALITY_PERSIST_MAX_RETRIES: u32 = 3;

/// 条目是否合法（TS `validQualityEntry`）：键是 1–10 位十进制，值是整数 1–3。
#[must_use]
pub fn valid_quality_entry(dbf_id: &str, premium: &Value) -> bool {
    let key_ok = (1..=10).contains(&dbf_id.len()) && dbf_id.bytes().all(|b| b.is_ascii_digit());
    let value_ok = premium
        .as_f64()
        .is_some_and(|n| n.fract() == 0.0 && (1.0..=3.0).contains(&n));
    key_ok && value_ok
}

#[derive(Debug, Serialize)]
struct QualityFile<'a> {
    version: i64,
    global: &'a IndexMap<String, i64>,
}

/// `global` 字段的清洗结果（TS `sanitizeGlobalCards` 的三态返回）。
#[derive(Debug, Default)]
struct SanitizedGlobal {
    map: IndexMap<String, i64>,
    /// 根形状坏（`global` 不是纯对象）。
    shape_broken: bool,
    dropped: i64,
    total: i64,
}

/// v2 的 `global` 清洗（TS `sanitizeGlobalCards`，规格 P2-17）。
///
/// 返回三态信息，让调用方能像 MatchStore / DeckLibrary 一样区分「根形状坏」与
/// 「元素级坏」，而不是把两者都当成「空档案 / 精简档案」静默接受。
fn sanitize_global_cards(raw: Option<&Value>) -> SanitizedGlobal {
    let Some(Value::Object(entries)) = raw else {
        return SanitizedGlobal {
            shape_broken: true,
            ..SanitizedGlobal::default()
        };
    };
    let total = entries.len();
    let skip = total.saturating_sub(MAX_QUALITY_ENTRIES);
    let mut map = IndexMap::new();
    let mut dropped = 0i64;
    for (dbf_id, premium) in entries.iter().skip(skip) {
        if !valid_quality_entry(dbf_id, premium) {
            dropped += 1;
            continue;
        }
        let value = premium.as_f64().unwrap_or(0.0) as i64;
        map.insert(dbf_id.clone(), value);
    }
    SanitizedGlobal {
        map,
        shape_broken: false,
        dropped,
        total: total as i64,
    }
}

/// 旧 per-deck 格式迁移（TS `migrateLegacyQualityData`）：
/// 合并所有卡组的档案，同 dbf **取最高**品质（宁可保守多显示）。
fn migrate_legacy_quality_data(raw: &serde_json::Map<String, Value>) -> IndexMap<String, i64> {
    let mut out: IndexMap<String, i64> = IndexMap::new();
    for (deck_key, cards) in raw {
        if deck_key.is_empty() || deck_key.len() > 20_000 {
            continue;
        }
        let Some(cards) = cards.as_object() else {
            continue;
        };
        for (dbf_id, premium) in cards {
            if !valid_quality_entry(dbf_id, premium) {
                continue;
            }
            let value = premium.as_f64().unwrap_or(0.0) as i64;
            if out.get(dbf_id).copied().unwrap_or(0) < value {
                out.insert(dbf_id.clone(), value);
            }
        }
    }
    while out.len() > MAX_QUALITY_ENTRIES {
        out.shift_remove_index(0);
    }
    out
}

/// 全局品质档案（dbfId → 最高 premium）；`deck_key` 参数仅为 API 兼容保留。
#[derive(Debug)]
pub struct QualityStore {
    file: Option<PathBuf>,
    global: IndexMap<String, i64>,
    dirty: bool,
    /// 读失败后内存可能是空档案；品质可再学习，但绝不能用空档案覆盖用户积累。
    load_failed: bool,
    /// 读到未知 / 未来版本：生命周期内禁止写盘。
    future_version: bool,
    persist_retries: u32,
    persist_warned: bool,
    issue_list: Vec<StoreIssue>,
    clock: Clock,
}

fn base_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

impl QualityStore {
    /// 打开（或首次创建）品质档案。`file = None` 时是纯内存实例（测试用）。
    #[must_use]
    pub fn open(file: Option<&Path>, clock: Clock) -> Self {
        let mut store = Self {
            file: file.map(Path::to_path_buf),
            global: IndexMap::new(),
            dirty: false,
            load_failed: false,
            future_version: false,
            persist_retries: 0,
            persist_warned: false,
            issue_list: Vec::new(),
            clock,
        };
        let Some(file) = file else { return store };
        let base = base_name(file);
        let _ = cleanup_stale_temp_files(
            &parent_dir(file),
            &StaleTempOptions {
                base_name: Some(&base),
                ..StaleTempOptions::default()
            },
        );
        // 根不是对象（null / 数组 / 半截 JSON）时回退空对象并备份坏文件；
        // 备份失败则本生命周期禁写（D-09）
        let read = read_json_object_safe(file, &clock);
        if let Some(error) = read.read_error {
            store.load_failed = true;
            store.note_issue(
                StoreIssueKind::ReadError,
                None,
                None,
                None,
                Some(error.to_string()),
            );
        }
        if let Some(info) = read.corrupt {
            if info.backup.is_none() {
                store.load_failed = true;
            }
            store.note_issue(
                StoreIssueKind::Corrupt,
                info.backup.as_deref().map(base_name),
                None,
                None,
                None,
            );
        }
        let raw = read.value;
        if let Some(version) = raw.get("version").and_then(Value::as_f64) {
            // 版本化格式：只认识 v2。未知（更新）版本从空档案开始、标 future_version，
            // 避免降级运行时学到品质后用 v2 空档案覆盖新格式文件。
            if (version as i64) == QUALITY_FILE_VERSION {
                store.load_global(raw.get("global"));
            } else {
                store.future_version = true;
            }
            return store;
        }
        // 旧格式：迁移合并进全局档案；有迁移内容时标脏，尽快以 v2 格式重写落盘
        store.global = migrate_legacy_quality_data(&raw);
        if !store.global.is_empty() {
            store.dirty = true;
        }
        store
    }

    /// v2 的真实数据全在 `global` 里（TS `loadGlobal`，规格 P2-17）。
    ///
    /// 与根形状损坏同一套三态：**先备份**（保护先于破坏，M-01 口径），
    /// 备份成功才允许后续覆盖；备份失败即本生命周期拒写，两种情况都进 `issues()`。
    fn load_global(&mut self, raw_global: Option<&Value>) {
        let parsed = sanitize_global_cards(raw_global);
        self.global = parsed.map;
        if !parsed.shape_broken && parsed.dropped == 0 {
            return;
        }
        let backup = self.copy_corrupt();
        if backup.is_none() {
            self.load_failed = true;
        }
        let (dropped, total) = if parsed.shape_broken {
            (None, None)
        } else {
            (Some(parsed.dropped), Some(parsed.total))
        };
        self.note_issue(
            StoreIssueKind::Corrupt,
            backup.as_deref().map(base_name),
            dropped,
            total,
            None,
        );
    }

    /// 复制备份原档（原文件原位保留，直到后续原子写覆盖它）；成功返回备份路径。
    fn copy_corrupt(&self) -> Option<PathBuf> {
        let file = self.file.as_ref()?;
        if !file.exists() {
            return None;
        }
        let mut name = file.as_os_str().to_os_string();
        name.push(format!(".corrupt-{}", self.clock.now_ms()));
        let dest = PathBuf::from(name);
        // 没有可恢复副本时绝不覆盖用户积累。
        copy_exclusive(file, &dest).ok()?;
        let _ = prune_corrupt_backups(file, crate::fs::CORRUPT_BACKUP_KEEP);
        Some(dest)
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
            store: StoreKind::Quality,
            kind,
            ts: self.clock.now_ms(),
            backup,
            dropped,
            total,
            detail,
        });
    }

    /// 本次启动以来的档案问题（TS `issues()`）。
    #[must_use]
    pub fn issues(&self) -> Vec<StoreIssue> {
        self.issue_list.clone()
    }

    /// 合并视图（TS `get(deckKey)`）：返回全局档案的投影快照。
    ///
    /// 空 `deck_key`（无活跃卡组）与空档案返回 `None`，语义与旧 API 一致。
    #[must_use]
    pub fn get(&self, deck_key: &str) -> Option<IndexMap<String, i64>> {
        if deck_key.is_empty() || self.global.is_empty() {
            return None;
        }
        Some(self.global.clone())
    }

    /// 记录品质（全局**只升不降**），返回是否有变化（TS `set`）。
    ///
    /// 空 `deck_key`（无活跃卡组）不学习。**调用方需自行择机 [`QualityStore::flush`]。**
    pub fn set(&mut self, deck_key: &str, dbf_id: i64, premium: i64) -> bool {
        if deck_key.is_empty()
            || deck_key.len() > 20_000
            || dbf_id <= 0
            || !(1..=3).contains(&premium)
        {
            return false;
        }
        let key = dbf_id.to_string();
        if self.global.get(&key).copied().unwrap_or(0) >= premium {
            return false;
        }
        if !self.global.contains_key(&key) && self.global.len() >= MAX_QUALITY_ENTRIES {
            self.global.shift_remove_index(0);
        }
        self.global.insert(key, premium);
        self.dirty = true;
        // 上一轮已放弃后的新学习：重置重试预算
        if self.persist_warned {
            self.persist_retries = 0;
            self.persist_warned = false;
        }
        true
    }

    /// 是否有未落盘的改动。
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// 已连续失败的写盘次数（hm-app 的退避调度据此决定还要不要再试）。
    #[must_use]
    pub fn persist_retries(&self) -> u32 {
        self.persist_retries
    }

    /// 是否已放弃重试（TS `persistWarned`）。
    #[must_use]
    pub fn persist_gave_up(&self) -> bool {
        self.persist_warned
    }

    fn persist_blocked(&self) -> bool {
        self.load_failed || self.future_version || self.file.is_none()
    }

    /// 是否处于拒写模式（读失败 / 未来版本 / 纯内存实例）。
    #[must_use]
    pub fn write_blocked(&self) -> bool {
        self.persist_blocked()
    }

    /// 落盘（TS `flush`）。成功或无需写盘返回 `true`；
    /// **有脏数据却写不出返回 `false`（备份流程须据此中止）**。
    pub fn flush(&mut self) -> bool {
        if !self.dirty {
            return true;
        }
        // 读失败 / 未来版本：品质可再学习，但绝不能覆盖用户积累或新格式文件
        if self.persist_blocked() {
            return false;
        }
        let Some(file) = self.file.clone() else {
            return false;
        };
        let body = QualityFile {
            version: QUALITY_FILE_VERSION,
            global: &self.global,
        };
        match write_json_atomic(&file, &body, None, AtomicWriteOptions::durable()) {
            Ok(()) => {
                self.dirty = false;
                self.persist_retries = 0;
                self.persist_warned = false;
                true
            }
            Err(error) => {
                self.persist_retries += 1;
                if self.persist_retries >= QUALITY_PERSIST_MAX_RETRIES && !self.persist_warned {
                    self.persist_warned = true;
                    let text = error.to_string();
                    tracing::warn!("[quality] persist failed after retries: {text}");
                    self.note_issue(StoreIssueKind::PersistFailed, None, None, None, Some(text));
                }
                false
            }
        }
    }
}

impl Drop for QualityStore {
    /// 与 TS 的 `dispose()` 同口径：析构时尽力落盘。
    fn drop(&mut self) {
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn clock() -> Clock {
        Clock::Fixed(1_768_478_400_000)
    }

    #[test]
    fn v2_round_trips() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("quality.json");
        {
            let mut store = QualityStore::open(Some(&file), clock());
            assert!(store.set("deck", 1234, 2));
            assert!(!store.set("deck", 1234, 1), "只升不降");
            assert!(store.set("deck", 1234, 3));
            assert!(store.flush());
        }
        assert_eq!(
            std::fs::read_to_string(&file).expect("读回"),
            r#"{"version":2,"global":{"1234":3}}"#
        );
        let store = QualityStore::open(Some(&file), clock());
        assert_eq!(
            store.get("deck").and_then(|m| m.get("1234").copied()),
            Some(3)
        );
        assert_eq!(store.get("").map(|m| m.len()), None, "空 deckKey 返回 None");
    }

    #[test]
    fn legacy_per_deck_format_migrates_to_the_highest_premium() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("quality.json");
        std::fs::write(
            &file,
            json!({
                "deckA": { "1": 1, "2": 3 },
                "deckB": { "1": 2, "bad": 9, "3": 0 },
            })
            .to_string(),
        )
        .expect("写");
        let mut store = QualityStore::open(Some(&file), clock());
        assert!(store.is_dirty(), "迁移出内容即标脏，尽快以 v2 重写");
        let map = store.get("deck").expect("有档案");
        assert_eq!(map.get("1").copied(), Some(2), "同 dbf 取最高");
        assert_eq!(map.get("2").copied(), Some(3));
        assert_eq!(map.get("3"), None, "0 不是合法品质");
        assert!(store.flush());
        assert!(std::fs::read_to_string(&file)
            .expect("读回")
            .starts_with(r#"{"version":2"#));
    }

    #[test]
    fn future_version_never_overwrites() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("quality.json");
        let original = json!({ "version": 99, "global": { "1": 3 }, "newField": true }).to_string();
        std::fs::write(&file, &original).expect("写");
        let mut store = QualityStore::open(Some(&file), clock());
        assert!(store.write_blocked());
        assert!(store.set("deck", 7, 1), "仍可在内存里学习");
        assert!(!store.flush(), "但绝不落盘");
        assert_eq!(std::fs::read_to_string(&file).expect("读回"), original);
    }

    #[test]
    fn broken_global_is_backed_up_before_any_rewrite() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("quality.json");
        std::fs::write(
            &file,
            json!({ "version": 2, "global": { "1": 3, "bad": 2, "2": 9 } }).to_string(),
        )
        .expect("写");
        let store = QualityStore::open(Some(&file), clock());
        let issue = &store.issues()[0];
        assert_eq!(issue.kind, StoreIssueKind::Corrupt);
        assert_eq!(issue.dropped, Some(2));
        assert_eq!(issue.total, Some(3));
        assert!(issue.backup.is_some(), "丢条目前必须先备份（P2-17）");
        assert!(!store.write_blocked(), "备份成功即可正常运行");
    }

    #[test]
    fn broken_global_without_backup_blocks_writes() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("quality.json");
        let original = json!({ "version": 2, "global": { "1": 3, "bad": 2 } }).to_string();
        std::fs::write(&file, &original).expect("写");
        std::fs::create_dir(dir.path().join("quality.json.corrupt-1768478400000")).expect("占位");
        let mut store = QualityStore::open(Some(&file), clock());
        assert!(store.write_blocked(), "备份失败即拒写");
        store.set("deck", 5, 3);
        assert!(!store.flush());
        assert_eq!(std::fs::read_to_string(&file).expect("读回"), original);
    }

    #[test]
    fn root_shape_corruption_backs_up_and_resets() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("quality.json");
        std::fs::write(&file, b"[1,2,3]").expect("写");
        let store = QualityStore::open(Some(&file), clock());
        assert_eq!(store.issues()[0].kind, StoreIssueKind::Corrupt);
        assert!(store.issues()[0].backup.is_some());
        assert!(!file.exists(), "根级损坏改名让位");
    }

    #[test]
    fn entry_validation_matches_ts() {
        assert!(valid_quality_entry("1", &json!(1)));
        assert!(valid_quality_entry("1234567890", &json!(3)));
        assert!(!valid_quality_entry("12345678901", &json!(3)), "11 位太长");
        assert!(!valid_quality_entry("", &json!(1)));
        assert!(!valid_quality_entry("a1", &json!(1)));
        assert!(!valid_quality_entry("1", &json!(0)));
        assert!(!valid_quality_entry("1", &json!(4)));
        assert!(!valid_quality_entry("1", &json!(1.5)));
        assert!(!valid_quality_entry("1", &json!("1")));
    }
}
