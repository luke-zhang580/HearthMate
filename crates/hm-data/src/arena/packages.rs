//! 本机「传说 → 组卡」表（WP-4D，F1-06 c）：从选秀时读到的传说组候选里累积，
//! 竞技场对局中对手打出其中一张时，提示同组其余的牌。
//!
//! 竞技场的「传说组」（2025 改版）：开局三选一是三张传说，每张带一小组配套卡，选中即整组入组。
//! 完整组表只在 HSReplay 页面上（ToS 限制不可用），这里只收**本机亲眼见过**的组：
//! 内存侧车每次读到三选一与礼包子卡（`arenaChoices` / `arenaPackages`），三组都记下来。
//! 覆盖率随使用增长，界面标「本机学习」。
//!
//! # 文件格式（`<userData>/arena-packages.json`，新文件）
//!
//! ```text
//! {"version":1,"groups":{"<面卡 cardId>":{"members":["<组卡>",…],"firstTs":…,"updatedTs":…,"seenTs":…}}}
//! ```
//!
//! - 缺文件 = 空表（老用户升级零迁移；`arena.json` 的格式不动，R2）；
//! - 写入走原子写（`write_json_atomic` + fsync），与 `arena.json` 同档；
//! - 损坏口径与其它存储一致：根级坏档改名为 `.corrupt-<ts>` 让位、元素级坏条目先复制留底再用
//!   清洗结果重写、读盘 I/O 失败或留底失败一律拒写（不拿空 / 部分内存覆盖原文件）；
//! - `version` 高于本版本（将来的格式）时只读不写，不把新格式的数据覆盖成旧格式。
//!
//! # 累积与去重
//!
//! 同一组每帧都会读到，[`learn_arena_package_groups`] 只在「新面卡 / 新组员 / 本赛季第一次见到」时
//! 算变化：同一赛季内组员按首次见到的顺序并集保存、去重，面卡自己不算组员；上次见到早于本赛季
//! 起点（[`super::season::arena_season_start_ts`]）的组整组换成这次读到的组员。超过
//! [`ARENA_PACKAGE_MAX_MEMBERS`] 时先丢这一次没见到的旧组员。组数超过
//! [`ARENA_PACKAGE_MAX_GROUPS`] 时丢最久没更新的那组。
//!
//! # 提示判定（[`arena_package_hints`]）
//!
//! 选了传说就会带上整组配套卡，所以只在对手打出**面卡**时提示该组，且只用本赛季见到的组
//! （[`ArenaPackageIndex::since`]）；打出组员不提示（同一张牌可能在别的组里，猜不出是哪一组）。
//! 同组已全部打出就不再提示。卡牌 id 比较忽略 `CORE_` / `VAN_` 前缀。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hm_core::types::{
    ArenaPackageHintVM, CardLiteVM, HostErrorVM, StoreIssue, StoreIssueKind, StoreKind,
};
use indexmap::IndexMap;
use serde::Serialize;
use serde_json::Value;

use crate::arena_pick_score::is_arena_card_id;
use crate::clock::Clock;
use crate::fs::atomic::{parent_dir, StaleTempOptions};
use crate::fs::{
    cleanup_stale_temp_files, copy_corrupt, read_json_object_safe, write_json_atomic,
    AtomicWriteOptions, JsonCorruptKind,
};

/// 文件名（与 `arena.json` 同目录）。
pub const ARENA_PACKAGE_BOOK_FILE: &str = "arena-packages.json";
/// 本版本写出的 `version`。
pub const ARENA_PACKAGE_BOOK_VERSION: i64 = 1;
/// 单组组员上限（与侧车礼包子卡的上限同为 12）。
pub const ARENA_PACKAGE_MAX_MEMBERS: usize = 12;
/// 表里最多几组（远大于一个补丁的传说数）。
pub const ARENA_PACKAGE_MAX_GROUPS: usize = 1000;
/// 一帧里最多给几条对手提示（面板空间有限）。
pub const ARENA_PACKAGE_MAX_HINTS: usize = 3;

/// `arena.json` 的同目录下的表文件路径。
#[must_use]
pub fn arena_package_book_file(arena_file: &Path) -> PathBuf {
    parent_dir(arena_file).join(ARENA_PACKAGE_BOOK_FILE)
}

/// 表里的一组。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaPackageGroup {
    /// 组员（不含面卡），按首次见到的顺序。
    pub members: Vec<String>,
    /// 首次见到的时刻（epoch ms）。
    pub first_ts: i64,
    /// 组员最近一次变化的时刻（epoch ms）。
    pub updated_ts: i64,
    /// 本赛季第一次见到的时刻（epoch ms）；早于赛季起点的组不提示，下次见到时整组换新。
    pub seen_ts: i64,
}

/// 磁盘根形状。
#[derive(Debug, Serialize)]
struct BookFile<'a> {
    version: i64,
    groups: &'a IndexMap<String, ArenaPackageGroup>,
}

/// 一组侧车礼包子卡 → 组员（合法 id、去重、去掉面卡自己、截到上限）。
fn clean_members<'a>(face: &str, raw: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in raw {
        let id = id.trim();
        if id == face || !is_arena_card_id(id) || out.iter().any(|m| m == id) {
            continue;
        }
        out.push(id.to_string());
        if out.len() >= ARENA_PACKAGE_MAX_MEMBERS {
            break;
        }
    }
    out
}

/// 把一帧三选一 + 礼包子卡记进表（纯函数）。返回表是否有变化。
///
/// 只认「恰好三张候选 + 三组礼包」的帧（与侧车的礼包口径一致）；没有子卡的候选不是传说组，跳过。
/// 本赛季见过的组按并集追加新组员，组员集合没变就不算变化（每帧重读同一组不会反复落盘）；
/// 上次见到早于 `season_start` 的组整组换成这次读到的组员。
pub fn learn_arena_package_groups(
    groups: &mut IndexMap<String, ArenaPackageGroup>,
    choices: &[String],
    packages: &[Vec<String>],
    now: i64,
    season_start: i64,
) -> bool {
    if choices.len() != 3 || packages.len() != 3 {
        return false;
    }
    let mut changed = false;
    for (face, package) in choices.iter().zip(packages) {
        let face = face.trim();
        if !is_arena_card_id(face) {
            continue;
        }
        let observed = clean_members(face, package.iter().map(String::as_str));
        if observed.is_empty() {
            continue;
        }
        if let Some(group) = groups.get_mut(face) {
            if group.seen_ts < season_start {
                group.members = observed;
                group.updated_ts = now;
                group.seen_ts = now;
                changed = true;
                continue;
            }
            let mut merged = group.members.clone();
            for id in &observed {
                if !merged.contains(id) {
                    merged.push(id.clone());
                }
            }
            // 超上限：先丢这一次没见到的旧组员（补丁换组后的残留），仍超再截尾
            while merged.len() > ARENA_PACKAGE_MAX_MEMBERS {
                match merged.iter().position(|m| !observed.contains(m)) {
                    Some(pos) => {
                        merged.remove(pos);
                    }
                    None => merged.truncate(ARENA_PACKAGE_MAX_MEMBERS),
                }
            }
            if merged != group.members {
                group.members = merged;
                group.updated_ts = now;
                changed = true;
            }
            continue;
        }
        groups.insert(
            face.to_string(),
            ArenaPackageGroup {
                members: observed,
                first_ts: now,
                updated_ts: now,
                seen_ts: now,
            },
        );
        changed = true;
    }
    if groups.len() > ARENA_PACKAGE_MAX_GROUPS {
        evict_oldest_groups(groups);
    }
    changed
}

/// 超过组数上限时丢最久没更新的组（同刻按表序先丢前面的）。
fn evict_oldest_groups(groups: &mut IndexMap<String, ArenaPackageGroup>) {
    while groups.len() > ARENA_PACKAGE_MAX_GROUPS {
        let oldest = groups
            .iter()
            .enumerate()
            .min_by_key(|(i, (_, g))| (g.updated_ts, *i))
            .map(|(i, _)| i);
        match oldest {
            Some(i) => {
                groups.shift_remove_index(i);
            }
            None => break,
        }
    }
}

/// 卡牌 id 的比较键：忽略 `CORE_` / `VAN_` 前缀（对手日志里的 id 与侧车读到的 id 可能差一个前缀）。
fn card_key(id: &str) -> String {
    hm_core::card_id::strip_set_prefix(id.trim()).to_string()
}

/// 查表用的只读索引（[`ArenaPackageBook`] 每次变化时重建一份，状态帧按 `Arc` 共享）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArenaPackageIndex {
    /// 面卡 → 组员（与表同序）。
    groups: IndexMap<String, Vec<String>>,
    /// 面卡的比较键 → 面卡（表序里第一张）。
    faces: HashMap<String, String>,
    /// 面卡 → 本赛季第一次见到的时刻。
    seen: HashMap<String, i64>,
}

impl ArenaPackageIndex {
    /// 从表建索引。
    #[must_use]
    pub fn from_groups(groups: &IndexMap<String, ArenaPackageGroup>) -> Self {
        let mut index = Self::default();
        for (face, group) in groups {
            index.groups.insert(face.clone(), group.members.clone());
            index
                .faces
                .entry(card_key(face))
                .or_insert_with(|| face.clone());
            index.seen.insert(face.clone(), group.seen_ts);
        }
        index
    }

    /// 是否每一组都是 `season_start` 之后见到的。
    #[must_use]
    pub fn all_seen_since(&self, season_start: i64) -> bool {
        self.seen.values().all(|ts| *ts >= season_start)
    }

    /// 只留 `season_start` 之后见到的组（本赛季的组表）。
    #[must_use]
    pub fn since(&self, season_start: i64) -> Self {
        let mut index = Self::default();
        for (face, members) in &self.groups {
            let seen = self.seen.get(face).copied().unwrap_or(0);
            if seen < season_start {
                continue;
            }
            index.groups.insert(face.clone(), members.clone());
            index
                .faces
                .entry(card_key(face))
                .or_insert_with(|| face.clone());
            index.seen.insert(face.clone(), seen);
        }
        index
    }

    /// 表里有几组。
    #[must_use]
    pub fn len(&self) -> usize {
        self.groups.len()
    }

    /// 表是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// 某张面卡的组员。
    #[must_use]
    pub fn members_of(&self, face: &str) -> Option<&[String]> {
        self.groups.get(face).map(Vec::as_slice)
    }
}

/// 对手传说组提示（纯函数，F1-06 c）。
///
/// `opp_played` 是对手本局打出过的牌（按打出顺序）；`lookup` 给卡名 / 费用 / 稀有度
/// （查不到时卡名用 id、费用 0）。按首次触发的顺序最多给 [`ARENA_PACKAGE_MAX_HINTS`] 条。
#[must_use]
pub fn arena_package_hints(
    index: &ArenaPackageIndex,
    opp_played: &[&str],
    lookup: &dyn Fn(&str) -> Option<CardLiteVM>,
) -> Vec<ArenaPackageHintVM> {
    if index.is_empty() || opp_played.is_empty() {
        return Vec::new();
    }
    let played_keys: std::collections::HashSet<String> =
        opp_played.iter().map(|id| card_key(id)).collect();
    let mut faces: Vec<&str> = Vec::new();
    for id in opp_played {
        let Some(face) = index.faces.get(&card_key(id)).map(String::as_str) else {
            continue;
        };
        if !faces.contains(&face) {
            faces.push(face);
        }
    }
    let card = |id: &str| {
        lookup(id).unwrap_or_else(|| CardLiteVM {
            card_id: id.to_string(),
            name: id.to_string(),
            ..CardLiteVM::default()
        })
    };
    let mut out = Vec::new();
    for face in faces {
        let Some(members) = index.groups.get(face) else {
            continue;
        };
        let mut played = Vec::new();
        let mut rest = Vec::new();
        for id in std::iter::once(face).chain(members.iter().map(String::as_str)) {
            if played_keys.contains(&card_key(id)) {
                played.push(card(id));
            } else {
                rest.push(card(id));
            }
        }
        if rest.is_empty() {
            continue;
        }
        out.push(ArenaPackageHintVM {
            face: card(face),
            played,
            rest,
        });
        if out.len() >= ARENA_PACKAGE_MAX_HINTS {
            break;
        }
    }
    out
}

/// 一条组记录的清洗。`None` = 整条丢弃（面卡非法 / 不是对象 / 没有一个合法组员）。
fn sanitize_group(face: &str, raw: &Value) -> Option<ArenaPackageGroup> {
    if !is_arena_card_id(face) {
        return None;
    }
    let obj = raw.as_object()?;
    let members = clean_members(
        face,
        obj.get("members")?
            .as_array()?
            .iter()
            .filter_map(Value::as_str),
    );
    if members.is_empty() {
        return None;
    }
    let ts = |key: &str| {
        obj.get(key)
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite() && *n >= 0.0)
            .map_or(0, |n| n as i64)
    };
    Some(ArenaPackageGroup {
        members,
        first_ts: ts("firstTs"),
        updated_ts: ts("updatedTs"),
        seen_ts: ts("seenTs"),
    })
}

fn base_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// 本机「传说 → 组卡」表（`arena-packages.json`）。由 [`super::store::ArenaStore`] 持有，
/// 共用竞技场那把锁与写盘防抖。
#[derive(Debug)]
pub struct ArenaPackageBook {
    file: PathBuf,
    clock: Clock,
    /// 0 = 学到即写；非 0 = 只置脏，等 [`ArenaPackageBook::flush`]（与 `ArenaStore` 同口径）。
    persist_debounce_ms: u64,
    groups: IndexMap<String, ArenaPackageGroup>,
    index: Arc<ArenaPackageIndex>,
    dirty: bool,
    revision: u64,
    /// 读盘 I/O 失败：保留原文件，本次启动拒写。
    load_failed: bool,
    /// 坏档没能留下备份：本次启动拒写。
    snapshot_unprotected: bool,
    /// 文件是更新版本写的：只读不写。
    newer_version: bool,
    persist_warned: bool,
    issue_list: Vec<StoreIssue>,
}

impl ArenaPackageBook {
    /// 打开（缺文件即空表）。构造永不失败，问题记进 [`ArenaPackageBook::issues`]。
    #[must_use]
    pub fn open(file: &Path, clock: Clock, persist_debounce_ms: u64) -> Self {
        let mut book = Self {
            file: file.to_path_buf(),
            clock,
            persist_debounce_ms,
            groups: IndexMap::new(),
            index: Arc::new(ArenaPackageIndex::default()),
            dirty: false,
            revision: 0,
            load_failed: false,
            snapshot_unprotected: false,
            newer_version: false,
            persist_warned: false,
            issue_list: Vec::new(),
        };
        // 与其它存储同口径：清掉上次崩溃遗留的原子写临时文件
        let base = base_name(file);
        let _ = cleanup_stale_temp_files(
            &parent_dir(file),
            &StaleTempOptions {
                base_name: Some(&base),
                ..StaleTempOptions::default()
            },
        );
        book.load_from_disk();
        book.index = Arc::new(ArenaPackageIndex::from_groups(&book.groups));
        book
    }

    fn load_from_disk(&mut self) {
        let read = read_json_object_safe(&self.file, &self.clock);
        if let Some(error) = read.read_error {
            // 瞬时 / 持续 I/O 故障不等于内容损坏：保留原文件，本次启动不写
            self.load_failed = true;
            self.note_issue(
                StoreIssueKind::ReadError,
                None,
                None,
                None,
                None,
                Some(hm_core::err_kind::io_error(&error)),
            );
            return;
        }
        if let Some(corrupt) = read.corrupt.as_ref() {
            if corrupt.backup.is_none() {
                self.snapshot_unprotected = true;
            }
            let detail = (corrupt.kind == JsonCorruptKind::Encoding)
                .then(|| crate::fs::INVALID_UTF8_DETAIL.to_string());
            let backup = corrupt.backup.as_deref().map(base_name);
            self.note_issue(StoreIssueKind::Corrupt, backup, None, None, detail, None);
        }
        let root = read.value;
        if root
            .get("version")
            .and_then(Value::as_i64)
            .is_some_and(|v| v > ARENA_PACKAGE_BOOK_VERSION)
        {
            tracing::warn!("[arena-packages] 文件来自更新的版本，本次只读不写");
            self.newer_version = true;
        }
        let Some(raw_groups) = root.get("groups").and_then(Value::as_object) else {
            return;
        };
        let total = raw_groups.len();
        let mut dropped = 0usize;
        for (face, raw) in raw_groups {
            match sanitize_group(face, raw) {
                Some(group) => {
                    self.groups.insert(face.clone(), group);
                }
                None => dropped += 1,
            }
        }
        // 超上限只是容量策略，不是损坏
        if self.groups.len() > ARENA_PACKAGE_MAX_GROUPS {
            evict_oldest_groups(&mut self.groups);
        }
        if dropped == 0 || read.corrupt.is_some() {
            return;
        }
        // 元素级损坏：先复制留底，留底成功才用清洗结果重写；留底失败本次拒写
        let backup = copy_corrupt(&self.file, &self.clock);
        if backup.is_none() {
            self.snapshot_unprotected = true;
        } else {
            self.dirty = true;
            self.write_now();
        }
        self.note_issue(
            StoreIssueKind::Corrupt,
            backup.as_deref().map(base_name),
            Some(dropped as i64),
            Some(total as i64),
            None,
            None,
        );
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
        self.issue_list.push(StoreIssue {
            store: StoreKind::Arena,
            kind,
            ts: self.clock.now_ms(),
            backup,
            dropped,
            total,
            detail,
            error,
        });
    }

    /// 本次启动以来的存档问题（并入 `ArenaStore::issues`）。
    #[must_use]
    pub fn issues(&self) -> Vec<StoreIssue> {
        self.issue_list.clone()
    }

    /// 当前表（面卡 → 组）。
    #[must_use]
    #[cfg(test)]
    pub fn groups(&self) -> &IndexMap<String, ArenaPackageGroup> {
        &self.groups
    }

    /// 查表索引（状态帧每拍取一次，`Arc` 克隆）。
    #[must_use]
    pub fn index(&self) -> Arc<ArenaPackageIndex> {
        Arc::clone(&self.index)
    }

    /// 记一帧三选一 + 礼包子卡（见 [`learn_arena_package_groups`]）。返回表是否有变化。
    pub fn learn(
        &mut self,
        choices: &[String],
        packages: &[Vec<String>],
        season_start: i64,
    ) -> bool {
        let now = self.clock.now_ms();
        if !learn_arena_package_groups(&mut self.groups, choices, packages, now, season_start) {
            return false;
        }
        self.index = Arc::new(ArenaPackageIndex::from_groups(&self.groups));
        if self.write_blocked() {
            // 拒写：只在内存里累积（本次会话照样能提示），不置脏——否则「永远脏」会一直拖着
            // 写盘退避，备份前的冲刷也会因它报失败
            return true;
        }
        self.dirty = true;
        self.revision = self.revision.wrapping_add(1);
        if self.persist_debounce_ms == 0 {
            self.write_now();
        }
        true
    }

    /// 是否有未落盘的改动。
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// 脏了就落盘；返回「没有待写的改动」（拒写闸门关着时也算没写成）。
    pub fn flush(&mut self) -> bool {
        if !self.dirty {
            return true;
        }
        self.write_now()
    }

    /// 本次启动是否拒写（读盘失败 / 坏档无备份 / 文件来自更新版本）。
    #[must_use]
    pub fn write_blocked(&self) -> bool {
        self.load_failed || self.snapshot_unprotected || self.newer_version
    }

    fn write_now(&mut self) -> bool {
        if self.write_blocked() {
            return false;
        }
        let job = self.flush_job();
        self.finish_flush(job.revision, job.write())
    }

    fn flush_job(&self) -> ArenaPackageFlushJob {
        ArenaPackageFlushJob {
            file: self.file.clone(),
            groups: self.groups.clone(),
            revision: self.revision,
        }
    }

    /// 锁内只取快照；调用方在竞技场落盘闸下、存储锁外写入。
    pub fn begin_flush(&self) -> ArenaPackageFlushStep {
        if !self.dirty {
            ArenaPackageFlushStep::Clean
        } else if self.write_blocked() {
            ArenaPackageFlushStep::Blocked
        } else {
            ArenaPackageFlushStep::Write(self.flush_job())
        }
    }

    /// 写盘期间新学到的组保留脏标记，下一次冲刷再写。
    pub fn finish_flush(&mut self, revision: u64, result: Result<(), crate::fs::FsError>) -> bool {
        match result {
            Ok(()) => {
                if revision == self.revision {
                    self.dirty = false;
                }
                self.issue_list
                    .retain(|item| item.kind != StoreIssueKind::PersistFailed);
                self.persist_warned = false;
                true
            }
            Err(error) => {
                let text = error.to_string();
                self.note_issue(
                    StoreIssueKind::PersistFailed,
                    None,
                    None,
                    None,
                    None,
                    Some(error.host_error()),
                );
                if !self.persist_warned {
                    self.persist_warned = true;
                    tracing::warn!("[arena-packages] persist failed: {text}");
                }
                false
            }
        }
    }
}

/// 竞技场组卡表的锁外写盘计划。
#[derive(Debug)]
pub enum ArenaPackageFlushStep {
    Clean,
    Blocked,
    Write(ArenaPackageFlushJob),
}

#[derive(Debug)]
pub struct ArenaPackageFlushJob {
    file: PathBuf,
    groups: IndexMap<String, ArenaPackageGroup>,
    revision: u64,
}

impl ArenaPackageFlushJob {
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// # Errors
    /// 返回原子写入错误，交回 `finish_flush` 记录。
    pub fn write(&self) -> Result<(), crate::fs::FsError> {
        write_json_atomic(
            &self.file,
            &BookFile {
                version: ARENA_PACKAGE_BOOK_VERSION,
                groups: &self.groups,
            },
            Some(1),
            AtomicWriteOptions::durable(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    fn frame(faces: [&str; 3], packages: [&[&str]; 3]) -> (Vec<String>, Vec<Vec<String>>) {
        (ids(&faces), packages.iter().map(|p| ids(p)).collect())
    }

    fn members(groups: &IndexMap<String, ArenaPackageGroup>, face: &str) -> Vec<String> {
        groups
            .get(face)
            .map(|g| g.members.clone())
            .unwrap_or_default()
    }

    /// 累积：三组都记；同一帧重读不算变化；新组员按并集追加、去重、面卡不算组员。
    #[test]
    fn learning_accumulates_and_deduplicates() {
        let mut groups = IndexMap::new();
        let (choices, packages) = frame(
            ["LEG_A", "LEG_B", "LEG_C"],
            [&["A_1", "A_2", "A_2", "LEG_A"], &["B_1"], &[]],
        );
        assert!(learn_arena_package_groups(
            &mut groups,
            &choices,
            &packages,
            10,
            0
        ));
        assert_eq!(groups.len(), 2, "没有子卡的候选不是传说组");
        assert_eq!(
            members(&groups, "LEG_A"),
            ids(&["A_1", "A_2"]),
            "去重、去掉面卡自己"
        );
        assert_eq!(groups["LEG_A"].first_ts, 10);

        // 每帧重读同一组：无变化、不改时间戳
        assert!(!learn_arena_package_groups(
            &mut groups,
            &choices,
            &packages,
            20,
            0
        ));
        assert_eq!(groups["LEG_A"].updated_ts, 10);

        // 另一次选秀又遇到 LEG_A，这次读到一张新组员：并集追加，旧组员保留在前
        let (choices2, packages2) = frame(
            ["LEG_D", "LEG_A", "LEG_E"],
            [&["D_1"], &["A_3", "A_1"], &["E_1", "E_2"]],
        );
        assert!(learn_arena_package_groups(
            &mut groups,
            &choices2,
            &packages2,
            30,
            0
        ));
        assert_eq!(members(&groups, "LEG_A"), ids(&["A_1", "A_2", "A_3"]));
        assert_eq!(groups["LEG_A"].first_ts, 10);
        assert_eq!(groups["LEG_A"].updated_ts, 30);
        assert_eq!(groups.len(), 4);
    }

    /// 只认三张候选 + 三组礼包；非法 id 逐张丢。
    #[test]
    fn learning_rejects_malformed_frames() {
        let mut groups = IndexMap::new();
        assert!(!learn_arena_package_groups(
            &mut groups,
            &ids(&["LEG_A", "LEG_B"]),
            &[ids(&["A_1"]), ids(&["B_1"])],
            1,
            0
        ));
        let (choices, packages) = frame(
            ["LEG_A", "!!", "LEG_C"],
            [&["A_1", "bad id"], &["B_1"], &["HERO_08bp"]],
        );
        assert!(learn_arena_package_groups(
            &mut groups,
            &choices,
            &packages,
            1,
            0
        ));
        assert_eq!(groups.keys().collect::<Vec<_>>(), vec!["LEG_A"]);
        assert_eq!(members(&groups, "LEG_A"), ids(&["A_1"]));
    }

    /// 组员超上限：先挤掉这一次没见到的旧组员（补丁换组的残留）。
    #[test]
    fn member_cap_drops_stale_members_first() {
        let mut groups = IndexMap::new();
        let old: Vec<String> = (0..ARENA_PACKAGE_MAX_MEMBERS)
            .map(|i| format!("OLD_{i:02}"))
            .collect();
        let old_refs: Vec<&str> = old.iter().map(String::as_str).collect();
        let (choices, packages) = frame(["LEG_A", "LEG_B", "LEG_C"], [&old_refs, &[], &[]]);
        assert!(learn_arena_package_groups(
            &mut groups,
            &choices,
            &packages,
            1,
            0
        ));
        let (choices, packages) = frame(
            ["LEG_A", "LEG_B", "LEG_C"],
            [&["NEW_1", "OLD_05"], &[], &[]],
        );
        assert!(learn_arena_package_groups(
            &mut groups,
            &choices,
            &packages,
            2,
            0
        ));
        let got = members(&groups, "LEG_A");
        assert_eq!(got.len(), ARENA_PACKAGE_MAX_MEMBERS);
        assert!(got.contains(&"NEW_1".to_string()) && got.contains(&"OLD_05".to_string()));
        assert!(!got.contains(&"OLD_00".to_string()), "最旧的未见组员先出局");
    }

    /// 组数超上限：丢最久没更新的那组。
    #[test]
    fn group_cap_evicts_the_stalest_group() {
        let mut groups: IndexMap<String, ArenaPackageGroup> = (0..ARENA_PACKAGE_MAX_GROUPS)
            .map(|i| {
                (
                    format!("LEG_{i:04}"),
                    ArenaPackageGroup {
                        members: vec!["X_1".to_string()],
                        first_ts: 100 + i as i64,
                        updated_ts: 100 + i as i64,
                        seen_ts: 100 + i as i64,
                    },
                )
            })
            .collect();
        groups["LEG_0003"].updated_ts = 1;
        let (choices, packages) = frame(["NEW_A", "LEG_0001", "LEG_0002"], [&["N_1"], &[], &[]]);
        assert!(learn_arena_package_groups(
            &mut groups,
            &choices,
            &packages,
            5000,
            0
        ));
        assert_eq!(groups.len(), ARENA_PACKAGE_MAX_GROUPS);
        assert!(groups.contains_key("NEW_A"));
        assert!(!groups.contains_key("LEG_0003"));
    }

    fn book_with(groups: &[(&str, &[&str])]) -> ArenaPackageIndex {
        let map: IndexMap<String, ArenaPackageGroup> = groups
            .iter()
            .map(|(face, members)| {
                (
                    (*face).to_string(),
                    ArenaPackageGroup {
                        members: ids(members),
                        ..ArenaPackageGroup::default()
                    },
                )
            })
            .collect();
        ArenaPackageIndex::from_groups(&map)
    }

    fn lite(id: &str) -> Option<CardLiteVM> {
        Some(CardLiteVM {
            card_id: id.to_string(),
            name: format!("名:{id}"),
            cost: 3,
            ..CardLiteVM::default()
        })
    }

    fn rest_ids(hint: &ArenaPackageHintVM) -> Vec<String> {
        hint.rest.iter().map(|c| c.card_id.clone()).collect()
    }

    /// 上次见到早于本赛季起点的组：这次读到时整组换新；同一赛季内再读到不算变化。
    #[test]
    fn learning_replaces_groups_last_seen_before_the_season() {
        let mut groups = IndexMap::new();
        let (choices, packages) = frame(
            ["LEG_A", "LEG_B", "LEG_C"],
            [&["A_1", "A_2"], &["B_1"], &[]],
        );
        assert!(learn_arena_package_groups(
            &mut groups,
            &choices,
            &packages,
            10,
            0
        ));
        let (choices, packages) = frame(["LEG_A", "LEG_D", "LEG_E"], [&["A_3"], &["D_1"], &[]]);
        assert!(learn_arena_package_groups(
            &mut groups,
            &choices,
            &packages,
            60,
            50
        ));
        assert_eq!(
            members(&groups, "LEG_A"),
            ids(&["A_3"]),
            "补丁换组：旧组员不留"
        );
        assert_eq!(groups["LEG_A"].seen_ts, 60);
        assert_eq!(groups["LEG_A"].first_ts, 10);
        assert_eq!(groups["LEG_B"].seen_ts, 10, "这一帧没见到的组不动");
        assert!(!learn_arena_package_groups(
            &mut groups,
            &choices,
            &packages,
            70,
            50
        ));
    }

    /// 只用本赛季见到的组。
    #[test]
    fn index_since_keeps_only_this_seasons_groups() {
        let map: IndexMap<String, ArenaPackageGroup> = [("LEG_OLD", 10), ("LEG_NEW", 60)]
            .into_iter()
            .map(|(face, seen)| {
                (
                    face.to_string(),
                    ArenaPackageGroup {
                        members: vec![format!("{face}_1")],
                        seen_ts: seen,
                        ..ArenaPackageGroup::default()
                    },
                )
            })
            .collect();
        let index = ArenaPackageIndex::from_groups(&map);
        assert!(index.all_seen_since(10));
        assert!(!index.all_seen_since(50));
        let current = index.since(50);
        assert_eq!(current.len(), 1);
        assert!(current.members_of("LEG_OLD").is_none());
        assert!(arena_package_hints(&current, &["LEG_OLD"], &lite).is_empty());
        assert_eq!(arena_package_hints(&current, &["LEG_NEW"], &lite).len(), 1);
    }

    /// 只在对手打出面卡时提示：列出全部组员，已打出的归进 played；打出组员不提示。
    #[test]
    fn hints_follow_only_a_played_face() {
        let index = book_with(&[
            ("LEG_A", &["A_1", "A_2", "A_3"]),
            ("LEG_B", &["B_1", "B_2"]),
        ]);
        let by_face = arena_package_hints(&index, &["CS2_029", "LEG_A"], &lite);
        assert_eq!(by_face.len(), 1);
        assert_eq!(by_face[0].face.card_id, "LEG_A");
        assert_eq!(by_face[0].face.name, "名:LEG_A");
        assert_eq!(rest_ids(&by_face[0]), ids(&["A_1", "A_2", "A_3"]));
        assert_eq!(by_face[0].played.len(), 1);

        assert!(
            arena_package_hints(&index, &["B_2"], &lite).is_empty(),
            "只打出组员：同一张牌可能在别的组里，不提示"
        );

        // 两组都触发：按面卡打出的顺序；先打出的组员归进 played
        let both = arena_package_hints(&index, &["B_2", "LEG_B", "A_2", "LEG_A"], &lite);
        let faces: Vec<&str> = both.iter().map(|h| h.face.card_id.as_str()).collect();
        assert_eq!(faces, vec!["LEG_B", "LEG_A"]);
        assert_eq!(rest_ids(&both[0]), ids(&["B_1"]));
        assert_eq!(rest_ids(&both[1]), ids(&["A_1", "A_3"]));
    }

    /// 整组打完不再提示；面卡带前缀照样认；没命中为空；查不到卡面时用 id。
    #[test]
    fn hints_skip_finished_groups_and_normalize_prefixes() {
        let index = book_with(&[("LEG_A", &["SHARED", "A_1"]), ("LEG_B", &["SHARED", "B_1"])]);
        assert!(arena_package_hints(&index, &["SHARED"], &lite).is_empty());
        let hints = arena_package_hints(&index, &["SHARED", "LEG_A"], &lite);
        assert_eq!(hints.len(), 1);
        assert_eq!(rest_ids(&hints[0]), ids(&["A_1"]), "已打出的组员不再列");
        assert!(
            arena_package_hints(&index, &["LEG_A", "SHARED", "A_1"], &lite)
                .iter()
                .all(|h| h.face.card_id != "LEG_A")
        );
        let core = arena_package_hints(&index, &["CORE_LEG_B"], &lite);
        assert_eq!(core.len(), 1);
        assert_eq!(core[0].face.card_id, "LEG_B");
        assert!(arena_package_hints(&index, &["CS2_029"], &lite).is_empty());
        assert!(arena_package_hints(&ArenaPackageIndex::default(), &["LEG_A"], &lite).is_empty());
        let bare = arena_package_hints(&index, &["LEG_B"], &|_: &str| None);
        assert_eq!(bare[0].rest[0].name, "SHARED");
        assert_eq!(bare[0].rest[0].cost, 0);
    }

    fn frame_owned() -> (Vec<String>, Vec<Vec<String>>) {
        frame(
            ["LEG_A", "LEG_B", "LEG_C"],
            [&["A_1", "A_2"], &["B_1"], &[]],
        )
    }

    /// 落盘：学到即写（防抖 0），重开读得回来；防抖非 0 时只置脏、flush 才写。
    #[test]
    fn book_persists_and_reloads() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join(ARENA_PACKAGE_BOOK_FILE);
        let mut book = ArenaPackageBook::open(&file, Clock::Fixed(1_000), 0);
        assert!(book.index().is_empty(), "缺文件 = 空表");
        let (choices, packages) = frame_owned();
        assert!(book.learn(&choices, &packages, 0));
        assert!(!book.is_dirty());
        assert!(!book.learn(&choices, &packages, 0), "重复一帧不算变化");
        let text = std::fs::read_to_string(&file).expect("已落盘");
        let raw: Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(raw["version"], serde_json::json!(1));
        assert_eq!(
            raw["groups"]["LEG_A"]["members"],
            serde_json::json!(["A_1", "A_2"])
        );
        assert_eq!(raw["groups"]["LEG_A"]["firstTs"], serde_json::json!(1_000));
        assert_eq!(raw["groups"]["LEG_A"]["seenTs"], serde_json::json!(1_000));

        let reopened = ArenaPackageBook::open(&file, Clock::Fixed(2_000), 0);
        assert_eq!(reopened.groups(), book.groups());
        assert_eq!(
            reopened.index().members_of("LEG_B"),
            Some(&["B_1".to_string()][..])
        );
        assert!(reopened.issues().is_empty());

        let deferred_file = dir.path().join("deferred.json");
        let mut deferred = ArenaPackageBook::open(&deferred_file, Clock::Fixed(1), 250);
        assert!(deferred.learn(&choices, &packages, 0));
        assert!(deferred.is_dirty() && !deferred_file.exists());
        assert!(deferred.flush());
        assert!(!deferred.is_dirty() && deferred_file.exists());
    }

    #[test]
    fn out_of_lock_flush_keeps_changes_learned_during_write() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join(ARENA_PACKAGE_BOOK_FILE);
        let mut book = ArenaPackageBook::open(&file, Clock::Fixed(1), 250);
        let (choices, mut packages) = frame_owned();
        book.learn(&choices, &packages, 0);
        let ArenaPackageFlushStep::Write(job) = book.begin_flush() else {
            panic!("待写作业")
        };
        packages[0].push("A_NEW".into());
        book.learn(&choices, &packages, 0);
        assert!(book.finish_flush(job.revision(), job.write()));
        assert!(book.is_dirty());
        assert!(book.flush());
        let reopened = ArenaPackageBook::open(&file, Clock::Fixed(1), 250);
        assert!(reopened.groups()[&choices[0]]
            .members
            .contains(&"A_NEW".to_owned()));
    }

    /// 根级坏档：改名 `.corrupt-<ts>` 让位、记 issue、从空表开始，之后照常可写。
    #[test]
    fn corrupt_root_is_backed_up_and_replaced() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join(ARENA_PACKAGE_BOOK_FILE);
        std::fs::write(&file, "{not json").expect("写坏档");
        let mut book = ArenaPackageBook::open(&file, Clock::Fixed(42), 0);
        assert!(book.index().is_empty());
        let issue = book.issues().pop().expect("记了 issue");
        assert_eq!(issue.kind, StoreIssueKind::Corrupt);
        assert_eq!(issue.store, StoreKind::Arena);
        assert_eq!(
            issue.backup.as_deref(),
            Some("arena-packages.json.corrupt-42")
        );
        assert!(dir.path().join("arena-packages.json.corrupt-42").exists());
        let (choices, packages) = frame_owned();
        assert!(book.learn(&choices, &packages, 0));
        assert!(file.exists(), "有备份即可正常写");
    }

    /// 元素级坏条目：丢掉坏条目、先复制留底再用清洗结果重写原文件。
    #[test]
    fn bad_entries_are_dropped_after_a_backup_copy() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join(ARENA_PACKAGE_BOOK_FILE);
        std::fs::write(
            &file,
            r#"{"version":1,"groups":{"LEG_A":{"members":["A_1"],"firstTs":5,"updatedTs":6},"!!":{"members":["X_1"]},"LEG_B":{"members":[]},"LEG_C":"oops"}}"#,
        )
        .expect("写档");
        let book = ArenaPackageBook::open(&file, Clock::Fixed(77), 0);
        assert_eq!(book.groups().keys().collect::<Vec<_>>(), vec!["LEG_A"]);
        assert_eq!(book.groups()["LEG_A"].updated_ts, 6);
        let issue = book.issues().pop().expect("issue");
        assert_eq!((issue.dropped, issue.total), (Some(3), Some(4)));
        assert!(
            dir.path().join("arena-packages.json.corrupt-77").exists(),
            "先留底"
        );
        let rewritten: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).expect("读")).expect("JSON");
        assert_eq!(
            rewritten["groups"].as_object().map(|g| g.len()),
            Some(1),
            "用清洗结果重写"
        );
    }

    /// 更新版本写的文件：照读，但本次不写（不把新格式覆盖成旧格式）；只在内存里累积、不置脏。
    #[test]
    fn newer_version_is_read_only() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join(ARENA_PACKAGE_BOOK_FILE);
        let original = r#"{"version":9,"groups":{"LEG_A":{"members":["A_1"]}},"extra":true}"#;
        std::fs::write(&file, original).expect("写档");
        let mut book = ArenaPackageBook::open(&file, Clock::Fixed(1), 0);
        assert_eq!(
            book.index().members_of("LEG_A"),
            Some(&["A_1".to_string()][..])
        );
        assert!(book.write_blocked());
        let (choices, packages) = frame_owned();
        assert!(
            book.learn(&choices, &packages, 0),
            "内存里照样累积（本次会话可用）"
        );
        assert_eq!(
            book.index().members_of("LEG_A"),
            Some(&["A_1".to_string(), "A_2".to_string()][..])
        );
        assert!(!book.is_dirty(), "拒写时不置脏，免得拖住写盘退避与备份");
        assert!(book.flush());
        assert_eq!(std::fs::read_to_string(&file).expect("读"), original);
    }

    /// 读盘 I/O 失败（这里用「同名目录」模拟）：保留原物、记 ReadError、本次拒写。
    #[test]
    fn read_error_blocks_writes() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join(ARENA_PACKAGE_BOOK_FILE);
        std::fs::create_dir(&file).expect("建同名目录");
        let mut book = ArenaPackageBook::open(&file, Clock::Fixed(1), 0);
        assert!(book.write_blocked());
        assert_eq!(
            book.issues().pop().map(|i| i.kind),
            Some(StoreIssueKind::ReadError)
        );
        let (choices, packages) = frame_owned();
        assert!(book.learn(&choices, &packages, 0));
        assert!(file.is_dir(), "原物不动");
    }
}
