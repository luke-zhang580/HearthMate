//! 「从备份恢复」的两段式换入。
//!
//! # 为什么不能直接覆盖
//!
//! 进程内的各个 store（战绩 / 竞技场 / 卡组库 / 设置…）都持有内存态，且会在退出 flush、
//! 设置变更、下一局落库时整份回写。恢复时直接把备份拷进 userData，下一次回写就会用内存里的
//! 旧态把刚恢复的文件盖掉。因此恢复拆成两段：
//!
//! 1. **预览与确认**：[`prepare_restore`] 复制并校验到 `.restore-preview/`，只返回待确认摘要；
//!    [`stage_restore`] 在最终确认后把副本提升到两个固定暂存槽之一，原子提交
//!    `.restore-pending.json`。替换旧计划时先准备空闲槽，提交前旧计划保持完整。
//!    随后应用重启——退出 flush 写的仍是旧目录，无害。
//! 2. **换入**（[`apply_pending_restore`]，下次启动、任何 store 打开之前调用）：
//!    逐个把原文件挪进 `.restore-rollback/`、把暂存文件改名进 userData。
//!
//! # 失败与中断都能回退
//!
//! - 换入中途任何一步失败（改名已带 10 / 40 / 160 ms 退避重试）：按逆序撤销（暂存文件挪回
//!   暂存目录、原文件挪回原位），userData 回到恢复前的样子；**暂存与标记保留**、记下次数与原因，
//!   下次启动再试，连续 [`RESTORE_MAX_ATTEMPTS`] 次失败才丢弃（杀软占用一次就撤单，
//!   用户看到「即将重启以完成恢复」却还是旧数据）；
//! - 换入中途进程被杀：标记停在 `swapping` 阶段，下次启动先按同一套撤销规则回到换入前，
//!   再重新换入。撤销只依赖「文件在哪个目录」这一事实，不依赖内存状态：
//!   暂存目录里缺了某个文件 ⇔ 它已经被改名进 userData。
//! - 成功后被替换 / 挪走的原文件发布成标准备份包 `backups/hearthmate-backup-<stamp>-pre-restore/`
//!   （「从备份恢复」列得出、不会被下一次恢复删掉）。换入延期的那次会话照常在
//!   旧数据上读写，这些改动下次换入时就进这个包，而不是只留在 `.restore-previous/`（只留一代，下一次
//!   恢复先删）。发布失败才退回旧口径 `.restore-previous/`；旧口径目录被替换前同样先尝试落包。
//! - 安置原文件绝不靠删除了事：上一次没安置完的 `.restore-rollback/` 落包失败时改名成
//!   `.restore-rollback-<ms>` 留在 userData，连改名也失败就延期换入；已落包、只是删不掉的目录在同级留
//!   `<目录>.published` 标记，每次启动先重试删除，不会再发布成一份重复的包。落包时链接一律跳过。
//! - 目录一律经 `backup::remove_dir_via_tomb` 删除。每次启动先补删两处（userData 与 `backups/`）的
//!   删除残留与超龄的备份暂存目录；没有待换入标记时，超龄的暂存槽与预览目录也都是残留，一并补删。
//!
//! # 伴生文件
//!
//! `matches.json` / `decks.json` 各有一个 `.wal` 增量日志，开档时叠在快照上重放。
//! 备份里有快照却没有 WAL 时，userData 里现存的 WAL 属于**当前**数据，留着就会被重放进
//! 刚恢复的快照——所以一并挪进回滚目录（`displaced`）。
//!
//! 整树资源（[`BACKUP_USER_DATA_TREES`]：`skins` 皮肤底图与命名预设、`replays` 逐回合回放片段）
//! 同样暂存、整树换入、失败按同一套规则撤销：以前只换白名单文件，`settings.json` 回来了、
//! 它指向的 `skins/<槽>/` 底图却没回来；回放片段不进包时战绩回来了、回放全是 `notFound`。
//! 备份里有这棵树就整树换入，**空目录也算**（备份那一刻确实没有回放：换入空目录，现存的进恢复前备份包）；
//! 备份里根本没有这个目录时现存的原样保留（不带回放的备份没有 `replays/`：现存片段按 `sourceKey` 索引、
//! 对不上的只是孤儿，受片段保留上限约束，无害）。
//!
//! 战绩的待重投队列 `pending-matches.json` 同理：它是恢复前那一代战绩的待写记录，
//! 启动重投会把它们写进刚恢复的另一代战绩；备份里有快照却没有它时一并挪走（随恢复前备份包留底）。
//!
//! 战绩归档同理：备份里有 `matches.json` 却没有 `matches.archive.jsonl`（备份时还没滚动过）
//! 时，现存归档里的记录在备份快照里多半仍在活动集——留着就是同一局两份，
//! 之后每次滚动还会再归档一遍。归档索引 `matches.archive.index.json` 不进备份白名单，
//! 快照或归档被恢复时一律挪走（指纹是字节数，恢复后的归档碰巧同样大小就会命中旧索引）。

use std::fs;
use std::path::{Path, PathBuf};

use hm_contract::ipc::{
    RestoreEntryKind, RestorePreview, RestorePreviewEntry, RestoreSkippedLines,
};
use hm_contract::types::HostErrorVM;
use serde::{Deserialize, Serialize};

use super::atomic::{removal_logged, write_json_atomic, AtomicWriteOptions, STALE_TEMP_MAX_AGE_MS};
use super::backup::{
    backup_copy_user_data_files, backup_copy_user_data_tree, backup_join, backups_dir,
    publish_backup, remove_dir_via_tomb, sweep_backup_leftovers, sweep_tombs,
    BACKUP_USER_DATA_FILES, BACKUP_USER_DATA_TREES, MATCH_STORE_FILES,
};
use super::backup_verify::{verify_staged_backup, BodyCheckers};
use super::FsError;
use crate::clock::iso_utc;

/// 暂存目录（相对 userData）。
pub const RESTORE_STAGING_DIR: &str = ".restore-staging";
/// 替换已确认计划时使用另一个固定槽，marker 原子提交前旧槽保持完整。
const RESTORE_STAGING_NEXT_DIR: &str = ".restore-staging-next";
/// 尚未确认的副本；启动换入只认 pending 标记，绝不会消费本目录。
pub const RESTORE_PREVIEW_DIR: &str = ".restore-preview";
/// 换入期间放原文件的目录（相对 userData）。
pub const RESTORE_ROLLBACK_DIR: &str = ".restore-rollback";
/// 最近一次成功换入前的原文件（相对 userData）。
pub const RESTORE_PREVIOUS_DIR: &str = ".restore-previous";
/// 待换入标记（相对 userData）。
pub const RESTORE_MARKER_FILE: &str = ".restore-pending.json";
/// 标记格式版本。
pub const RESTORE_MARKER_VERSION: u32 = 2;
/// 同一份暂存最多换入几次（失败即撤销、下次启动再试，到上限才丢弃）。
pub const RESTORE_MAX_ATTEMPTS: u32 = 3;
/// 换入前的原文件发布成的备份包目录名后缀：`hearthmate-backup-<stamp>-pre-restore`。
pub use super::backup::PRE_RESTORE_BACKUP_SUFFIX;
/// 旧口径 `.restore-previous/` 被替换前落成的备份包后缀。
pub(crate) const RESTORE_PREVIOUS_BACKUP_SUFFIX: &str = "-restore-previous";
/// 启动时发现的换入残留 `.restore-rollback/` 被清掉前落成的备份包后缀。
pub(crate) const RESTORE_ROLLBACK_BACKUP_SUFFIX: &str = "-restore-rollback";
/// 旧战绩对手原型重判的完成记录（相对 userData，不进备份）：有它就不再重判。
/// 换入了战绩文件就删掉它，换回来的记录下次启动按现行口径重判。
pub const ARCHETYPE_REJUDGE_MARKER_FILE: &str = "archetype-rejudge.json";

/// 归档索引（派生文件，不在备份白名单里）：快照或归档被恢复时一律挪走。
const ARCHIVE_INDEX_FILE: &str = "matches.archive.index.json";

/// 战绩「清空」的事务日志（`matches::store`，不在备份白名单里）：战绩快照被恢复时一律挪走。
///
/// 清空中断、还原又没做完时它停在 `mutating`，开档（[`crate::matches::MatchStore::open`]）按它回滚——
/// 留着它，刚换入的备份会被清空前的副本整份覆盖（用户选的备份白恢复了）。
const MATCH_CLEAR_JOURNAL_FILE: &str = "matches.clear-journal.json";

/// 清空事务自建的恢复副本名里的标记（`matches.json.clear-restore-<ts>` 等）。
/// journal 挪走后它们就没人清理了，换入时一并挪进回滚目录（随 pre-restore 包留底）。
const CLEAR_RESTORE_TAG: &str = ".clear-restore-";

/// 这次恢复要挪走哪些现存文件（标记里记「可能存在」的全部，换入时按现状挪）。
fn displaced_for(files: &[String]) -> Vec<String> {
    use super::backup::{DECK_STORE_FILES, DECK_STORE_SNAPSHOT, MATCH_STORE_SNAPSHOT};

    let has = |name: &str| files.iter().any(|f| f == name);
    let mut out = Vec::new();
    // WAL-only 完整包从空底座重放，同样换代。显式仅恢复归档或待重投时保留活动代。
    for (snapshot, wal, group) in [
        (
            MATCH_STORE_SNAPSHOT,
            "matches.json.wal",
            MATCH_STORE_FILES.as_slice(),
        ),
        (
            DECK_STORE_SNAPSHOT,
            "decks.json.wal",
            DECK_STORE_FILES.as_slice(),
        ),
    ] {
        if has(snapshot) || has(wal) {
            out.extend(
                group
                    .iter()
                    .filter(|name| !has(name))
                    .map(|name| (*name).to_owned()),
            );
        }
    }
    if replaces_match_generation(files) || has("matches.archive.jsonl") {
        out.push(ARCHIVE_INDEX_FILE.to_string());
    }
    // 换入的是另一代战绩，上一代没做完的清空事务不能再拿来回滚
    if replaces_match_generation(files) {
        out.push(MATCH_CLEAR_JOURNAL_FILE.to_string());
    }
    out
}

fn replaces_match_generation(files: &[String]) -> bool {
    files
        .iter()
        .any(|name| matches!(name.as_str(), "matches.json" | "matches.json.wal"))
}

/// 标记所处阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RestorePhase {
    /// 暂存完成，等下次启动换入。
    Staged,
    /// 换入进行中（启动时见到它 = 上次换入被中断）。
    Swapping,
}

/// `.restore-pending.json` 的内容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreMarker {
    /// 格式版本（只认 [`RESTORE_MARKER_VERSION`]）。
    pub v: u32,
    /// 阶段。
    pub phase: RestorePhase,
    /// 暂存在第二个固定槽 `.restore-staging-next`（替换已确认的计划时用）；省略即 `.restore-staging`。
    #[serde(default, skip_serializing_if = "is_false")]
    pub staging_next: bool,
    /// 暂存目录里、要换进 userData 的文件名。
    pub files: Vec<String>,
    /// 此次预览已确认 WAL-only 包可独立重放。旧标记缺省时不替换已有底座。
    #[serde(default, skip_serializing_if = "is_false")]
    pub verified_wal_only: bool,
    /// 只挪走不换入的现存文件（快照恢复了、备份里却没有的 WAL / 归档 / 待重投队列等）。
    pub displaced: Vec<String>,
    /// 已失败的换入次数（省略即 0）。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub attempts: u32,
    /// 上一次换入失败的原因。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// 整树换入的目录（`skins` / `replays`；省略即不换目录）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trees: Vec<String>,
}

// `trivially_copy_pass_by_ref` 属 `clippy::pedantic` 组，工作区从未开启该组
// （`Cargo.toml` 只开默认组，rust.yml 的 `cargo clippy` 也没加 `-W clippy::pedantic`），
// 这条 lint 从不会触发——之前这里的 `#[allow]` 是个死注解，删掉不影响任何构建。
// 签名保持 `&u32` 是 serde 的 `skip_serializing_if` 硬约束（必须接引用）。
fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// [`apply_pending_restore`] 的结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreOutcome {
    /// 没有待换入的恢复。
    Nothing,
    /// 已换入。
    Applied {
        /// 实际换进 userData 的文件（随后是整树换入的目录名，如 `skins`）。
        files: Vec<String>,
        /// 实际挪走的旧 WAL。
        displaced: Vec<String>,
        /// 换入前的原文件放在哪：通常是 `backups/hearthmate-backup-<stamp>-pre-restore/`，
        /// 发布失败时退回 `.restore-previous/`。
        previous_dir: PathBuf,
    },
    /// 标记读不懂（版本不认识 / 损坏）：已丢弃标记与暂存，userData 未动。
    Discarded(String),
    /// 换入失败、已撤销到恢复前；暂存与标记保留，下次启动再试。
    Deferred {
        /// 连同这一次已失败几次。
        attempts: u32,
        /// 这一次失败的原因（类别在这里判，原文进日志与标记）。
        error: HostErrorVM,
    },
    /// 连续失败到 [`RESTORE_MAX_ATTEMPTS`]：已撤销并丢弃标记与暂存。
    GaveUp {
        /// 最后一次失败的原因。
        error: HostErrorVM,
    },
}

fn staging_dir(user_data: &Path, next: bool) -> PathBuf {
    user_data.join(if next {
        RESTORE_STAGING_NEXT_DIR
    } else {
        RESTORE_STAGING_DIR
    })
}

fn rollback_dir(user_data: &Path) -> PathBuf {
    user_data.join(RESTORE_ROLLBACK_DIR)
}

fn marker_path(user_data: &Path) -> PathBuf {
    user_data.join(RESTORE_MARKER_FILE)
}

fn remove_dir_if_present(dir: &Path) -> Result<(), FsError> {
    match remove_dir_via_tomb(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(FsError::io("rmdir", dir, e)),
    }
}

/// 尽力删除目录：失败只记日志（没删掉的由启动清扫补删）。
fn remove_dir_logged(dir: &Path) {
    if let Err(e) = remove_dir_if_present(dir) {
        tracing::warn!("[restore] 清理目录失败：{e}");
    }
}

fn remove_file_if_present(file: &Path) -> Result<(), FsError> {
    match fs::remove_file(file) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(FsError::io("unlink", file, e)),
    }
}

/// 带退避重试的改名（杀软 / 索引器瞬时占用不该一次就撤单）。
fn rename(from: &Path, to: &Path) -> Result<(), FsError> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| FsError::io("mkdir", parent, e))?;
    }
    super::atomic::rename_with_retry(from, to).map_err(|e| FsError::io("rename", from, e))
}

/// 换入后清掉只读属性：从只读介质拷来的备份经 `fs::copy`（Windows 上是
/// `CopyFileExW`）带着只读属性，而 `fs::rename` 不带 `IGNORE_READONLY`——换入后这个存储
/// 就永久写不进。Unix 上只补属主写位（不放开组 / 其他人）。
fn clear_readonly(file: &Path) {
    let Ok(meta) = fs::metadata(file) else {
        return;
    };
    let mut perms = meta.permissions();
    if !perms.readonly() {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        perms.set_mode(perms.mode() | 0o200);
    }
    #[cfg(not(unix))]
    {
        // Windows 只读是单个属性位；清除该位会触发此 lint，
        // 这里使用 expect 明确记录平台限定的豁免。
        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "Windows：只读是单个属性位"
        )]
        perms.set_readonly(false);
    }
    if let Err(e) = fs::set_permissions(file, perms) {
        tracing::warn!("[restore] 清除只读属性失败（{}）：{e}", file.display());
    }
}

fn write_marker(user_data: &Path, marker: &RestoreMarker) -> Result<(), FsError> {
    write_json_atomic(
        &marker_path(user_data),
        marker,
        None,
        AtomicWriteOptions::durable(),
    )
}

/// 一份已校验、尚未确认的副本。宿主只保留一份；丢弃值即取消预览，不动已排期的恢复。
#[derive(Debug)]
pub struct PreparedRestore {
    user_data: PathBuf,
    preview_dir: PathBuf,
    marker: RestoreMarker,
    preview: RestorePreview,
}

impl PreparedRestore {
    #[must_use]
    pub fn preview(&self) -> &RestorePreview {
        &self.preview
    }

    /// 明确取消时回报清理失败；退出等隐式丢弃由 Drop 尽力清理。
    pub fn cancel(self) -> Result<(), FsError> {
        remove_dir_if_present(&self.preview_dir)
    }
}

impl Drop for PreparedRestore {
    fn drop(&mut self) {
        if let Err(error) = remove_dir_if_present(&self.preview_dir) {
            tracing::warn!("[restore] 未确认副本清理失败：{error}");
        }
    }
}

/// 选择后的第一步：复制并校验到独立 preview 目录，返回摘要；不写恢复标记、不撤销已有计划。
/// 空备份返回 None。确认时只消费这份副本，来源目录此后发生变化不会改变恢复内容。
pub fn prepare_restore(
    names: &[&str],
    backup_dir: &Path,
    user_data: &Path,
    checkers: &BodyCheckers,
) -> Result<Option<PreparedRestore>, FsError> {
    let preview_dir = user_data.join(RESTORE_PREVIEW_DIR);
    remove_dir_if_present(&preview_dir)?;
    let prepared = (|| -> Result<Option<PreparedRestore>, FsError> {
        let files = backup_copy_user_data_files(names, backup_dir, &preview_dir)?;
        let mut trees = Vec::new();
        let mut tree_files = Vec::new();
        for tree in BACKUP_USER_DATA_TREES {
            let copied = backup_copy_user_data_tree(tree, backup_dir, &preview_dir)?;
            // 备份里有这棵树就整树换入，空目录也算（备份那一刻确实没有回放 / 皮肤，复制会建出
            // 空目录）；备份里根本没有这个目录（不带回放的备份、清除前备份）才保留现存的
            if !copied.is_empty() || preview_dir.join(tree).is_dir() {
                trees.push(tree.to_string());
                tree_files.extend(copied);
            }
        }
        // 校验暂存副本（换入的就是这里验过的字节），不通过不写标记；
        // 放在判空之前——清单列了文件、备份里却一个都没有，是「不完整」而不是「空」
        let verdict = verify_staged_backup(
            backup_dir,
            &preview_dir,
            names,
            &files,
            &tree_files,
            checkers,
        )?;
        if files.is_empty() && trees.is_empty() {
            return Ok(None);
        }
        for (file, bad) in &verdict.skipped_lines {
            tracing::warn!(
                "[restore] {file} 有 {bad} 行无法解析，加载时会跳过（读取器逐行容错口径）"
            );
        }
        let displaced = displaced_for(&files);
        let bytes_of = |name: &str| -> Result<u64, FsError> {
            let path = backup_join(&preview_dir, name)?;
            fs::metadata(&path)
                .map(|m| m.len())
                .map_err(|e| FsError::io("stat", &path, e))
        };
        let mut entries = Vec::new();
        for name in &files {
            entries.push(RestorePreviewEntry {
                name: name.clone(),
                kind: RestoreEntryKind::File,
                bytes: bytes_of(name)?,
                replaces_current: user_data.join(name).exists(),
            });
        }
        for tree in &trees {
            let prefix = format!("{tree}/");
            let bytes = tree_files
                .iter()
                .filter(|f| f.starts_with(&prefix))
                .try_fold(0u64, |sum, file| bytes_of(file).map(|bytes| sum + bytes))?;
            entries.push(RestorePreviewEntry {
                name: tree.clone(),
                kind: RestoreEntryKind::Tree,
                bytes,
                replaces_current: user_data.join(tree).exists(),
            });
        }
        let mut displaced_existing: Vec<String> = displaced
            .iter()
            .filter(|name| user_data.join(name).exists())
            .cloned()
            .collect();
        if replaces_match_generation(&files) {
            displaced_existing.extend(clear_restore_copies(user_data));
        }
        let preview = RestorePreview {
            source_name: backup_dir
                .file_name()
                .unwrap_or(backup_dir.as_os_str())
                .to_string_lossy()
                .into_owned(),
            entries,
            displaced: displaced_existing,
            retained_trees: BACKUP_USER_DATA_TREES
                .iter()
                .filter(|tree| {
                    !trees.iter().any(|name| name == **tree) && user_data.join(tree).exists()
                })
                .map(|tree| (*tree).to_owned())
                .collect(),
            skipped_lines: verdict
                .skipped_lines
                .into_iter()
                .map(|(file, lines)| RestoreSkippedLines {
                    file,
                    lines: lines as u64,
                })
                .collect(),
            legacy_pending_set_aside: verdict.legacy_pending_set_aside.then_some(true),
            replaces_scheduled_restore: marker_path(user_data).exists(),
            created_at: verdict.created_at,
            app_version: verdict.app_version,
        };
        let verified_wal_only = wal_only_snapshots(&files).next().is_some();
        Ok(Some(PreparedRestore {
            user_data: user_data.to_owned(),
            preview_dir: preview_dir.clone(),
            preview,
            marker: RestoreMarker {
                v: RESTORE_MARKER_VERSION,
                phase: RestorePhase::Staged,
                staging_next: false,
                files,
                verified_wal_only,
                displaced,
                attempts: 0,
                last_error: None,
                trees,
            },
        }))
    })();
    match prepared {
        Ok(Some(prepared)) => Ok(Some(prepared)),
        other => {
            remove_dir_logged(&preview_dir);
            other
        }
    }
}

fn wal_only_snapshots(files: &[String]) -> impl Iterator<Item = &'static str> + '_ {
    [
        ("matches.json", "matches.json.wal"),
        ("decks.json", "decks.json.wal"),
    ]
    .into_iter()
    .filter_map(|(snapshot, wal)| {
        (files.iter().any(|name| name == wal) && !files.iter().any(|name| name == snapshot))
            .then_some(snapshot)
    })
}

/// 最终确认：把已经校验的副本提升为既有恢复计划，再写标记；不重新读取备份来源。
/// 此后原有启动换入、回滚与恢复前备份流程保持不变。
pub fn stage_restore(prepared: PreparedRestore) -> Result<Vec<String>, FsError> {
    stage_restore_with(prepared, write_marker)
}

fn stage_restore_with(
    mut prepared: PreparedRestore,
    commit: impl FnOnce(&Path, &RestoreMarker) -> Result<(), FsError>,
) -> Result<Vec<String>, FsError> {
    let user_data = &prepared.user_data;
    let previous = match fs::read(marker_path(user_data)) {
        Ok(bytes) => Some(
            serde_json::from_slice::<RestoreMarker>(&bytes).map_err(|e| {
                FsError::io(
                    "read-marker",
                    &marker_path(user_data),
                    std::io::Error::new(std::io::ErrorKind::InvalidData, e),
                )
            })?,
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(FsError::io("read", &marker_path(user_data), error)),
    };
    prepared.marker.staging_next = previous.as_ref().is_some_and(|old| !old.staging_next);
    let staging = staging_dir(user_data, prepared.marker.staging_next);
    remove_dir_if_present(&staging)?;
    let staged = (|| {
        rename(&prepared.preview_dir, &staging)?;
        commit(user_data, &prepared.marker)?;
        Ok(prepared
            .marker
            .files
            .iter()
            .chain(&prepared.marker.trees)
            .cloned()
            .collect())
    })();
    if staged.is_err() {
        remove_dir_logged(&staging);
    } else if let Some(previous) = previous {
        remove_dir_logged(&staging_dir(user_data, previous.staging_next));
    }
    staged
}

/// 撤销（部分）换入：回到「暂存目录齐全、userData 是原样」。只看文件在哪，可重复执行。
fn undo_swap(user_data: &Path, marker: &RestoreMarker) -> Result<(), FsError> {
    let staging = staging_dir(user_data, marker.staging_next);
    let rollback = rollback_dir(user_data);
    let mut first_err: Option<FsError> = None;
    let mut keep = |r: Result<(), FsError>| {
        if let Err(e) = r {
            first_err.get_or_insert(e);
        }
    };
    for name in marker.displaced.iter().rev() {
        let (Ok(saved), Ok(live)) = (backup_join(&rollback, name), backup_join(user_data, name))
        else {
            continue;
        };
        if saved.exists() {
            keep(rename(&saved, &live));
        }
    }
    // 整树与文件同一套规则：暂存里缺这棵树 ⇔ 它已被改名进 userData
    for name in marker.trees.iter().rev() {
        let (Ok(staged), Ok(saved), Ok(live)) = (
            backup_join(&staging, name),
            backup_join(&rollback, name),
            backup_join(user_data, name),
        ) else {
            continue;
        };
        if !staged.exists() && live.exists() {
            keep(rename(&live, &staged));
        }
        if saved.exists() {
            keep(rename(&saved, &live));
        }
    }
    for name in marker.files.iter().rev() {
        let (Ok(staged), Ok(saved), Ok(live)) = (
            backup_join(&staging, name),
            backup_join(&rollback, name),
            backup_join(user_data, name),
        ) else {
            continue;
        };
        // 暂存里缺它 ⇔ 它已被改名进 userData：挪回暂存
        if !staged.exists() && live.exists() {
            keep(rename(&live, &staged));
        }
        if saved.exists() {
            keep(rename(&saved, &live));
        }
    }
    first_err.map_or(Ok(()), Err)
}

/// userData 根下清空事务自建的恢复副本（战绩快照 / WAL / 归档 / 待重投队列各一份）。
/// 读不了目录当没有。
fn clear_restore_copies(user_data: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(user_data) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|n| {
            n.contains(CLEAR_RESTORE_TAG)
                && (n.starts_with("matches.") || n.starts_with("pending-matches."))
        })
        .collect();
    names.sort();
    names
}

/// 这一次换入实际要挪走的现存文件：标记里的 `displaced`，外加清空事务的残留。
///
/// 战绩快照在换入之列时（journal 已由 [`displaced_for`] 列进标记），它指向的 `.clear-restore-*` 副本按换入
/// 这一刻的现状补进来——暂存之后、重启之前运行中的还原可能已经把它们删了。
fn displaced_at_apply(user_data: &Path, marker: &RestoreMarker) -> Vec<String> {
    let mut out = marker.displaced.clone();
    for name in displaced_for(&marker.files) {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    if !replaces_match_generation(&marker.files) {
        return out;
    }
    for name in clear_restore_copies(user_data) {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// 换入；返回实际挪走的旧 WAL（标记里列的是「可能存在」的全部伴生 WAL——暂存之后、
/// 重启之前内存里的旧 store 仍可能新建它们，所以标记不按暂存那一刻的现状裁剪）。
fn swap_in(user_data: &Path, marker: &RestoreMarker) -> Result<Vec<String>, FsError> {
    let staging = staging_dir(user_data, marker.staging_next);
    let rollback = rollback_dir(user_data);
    for name in &marker.files {
        let staged = backup_join(&staging, name)?;
        let saved = backup_join(&rollback, name)?;
        let live = backup_join(user_data, name)?;
        if live.exists() {
            rename(&live, &saved)?;
        }
        rename(&staged, &live)?;
        clear_readonly(&live);
    }
    // 整树换入：现存的整棵挪进回滚目录，暂存的整棵改名进来
    for name in &marker.trees {
        let staged = backup_join(&staging, name)?;
        let saved = backup_join(&rollback, name)?;
        let live = backup_join(user_data, name)?;
        if live.exists() {
            rename(&live, &saved)?;
        }
        rename(&staged, &live)?;
    }
    let mut moved = Vec::new();
    for name in &marker.displaced {
        let saved = backup_join(&rollback, name)?;
        let live = backup_join(user_data, name)?;
        if live.exists() {
            rename(&live, &saved)?;
            moved.push(name.clone());
        }
    }
    Ok(moved)
}

/// 目录里的文件名（单层；备份白名单顺序在前，其余按名字）。读不了目录当空；链接跳过并记日志。
fn files_in(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| match e.file_type() {
            Ok(kind) if kind.is_symlink() => {
                tracing::warn!("[restore] 跳过链接 {}（不跟随）", e.path().display());
                false
            }
            Ok(kind) => kind.is_file(),
            Err(_) => false,
        })
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .collect();
    names.sort_by_key(|n| {
        let rank = BACKUP_USER_DATA_FILES
            .iter()
            .position(|w| w == n)
            .unwrap_or(usize::MAX);
        (rank, n.clone())
    });
    names
}

/// 把 `dir` 里的文件（换入前的原文件）发布成 `userData/backups/` 下的标准备份包。
///
/// 目录不存在或为空返回 `Ok(None)`。只复制不挪动：发布失败时原目录原样还在。
fn publish_dir_as_backup(
    user_data: &Path,
    dir: &Path,
    suffix: &str,
    now_ms: i64,
) -> Result<Option<PathBuf>, FsError> {
    let names = files_in(dir);
    // 整树（换入前的旧 `skins` / `replays`）一并进包
    let has_trees = BACKUP_USER_DATA_TREES
        .iter()
        .any(|tree| dir.join(tree).is_dir());
    if names.is_empty() && !has_trees {
        return Ok(None);
    }
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let (pkg, _) = publish_backup(
        &backups_dir(user_data),
        dir,
        env!("CARGO_PKG_VERSION"),
        &iso_utc(now_ms),
        now_ms,
        suffix,
        &BACKUP_USER_DATA_TREES,
        |staging| backup_copy_user_data_files(&refs, dir, staging),
    )?;
    Ok(Some(pkg))
}

/// 目录内容已另存为备份包、只差删除的标记：与目录同级的 `<目录名>.published`。
fn published_tag(dir: &Path) -> PathBuf {
    let mut name = dir.as_os_str().to_os_string();
    name.push(".published");
    PathBuf::from(name)
}

/// 删除内容已落包的目录。删不掉时留下 [`published_tag`] 并记日志：下次启动只删、不再落包——
/// 以前删除失败被吞，下次恢复会把同一批文件再发布成一份重复的包。
fn remove_published(dir: &Path) -> Result<(), FsError> {
    let tag = published_tag(dir);
    if let Err(e) = remove_dir_if_present(dir) {
        tracing::warn!(
            "[restore] {} 已落成备份包，删除失败，下次启动重试：{e}",
            dir.display()
        );
        if let Err(tag_error) = fs::write(&tag, b"") {
            tracing::warn!("[restore] 写待删标记失败（{}）：{tag_error}", tag.display());
        }
        return Err(e);
    }
    remove_file_if_present(&tag)
}

/// 每次启动先重试删除上次已落包、只差删除的目录。
fn retry_published_cleanup(user_data: &Path) {
    for dir in [
        rollback_dir(user_data),
        user_data.join(RESTORE_PREVIOUS_DIR),
    ] {
        if published_tag(&dir).exists() {
            let _ = remove_published(&dir);
        }
    }
}

/// [`salvage_then_remove`] 没能腾掉目录。
enum SalvageError {
    /// 落包失败（已记日志）：目录里的文件没有别的副本，必须原样保留。
    Unpublished,
    /// 已落包、只是删不掉（或清不掉旧标记）：已留下 [`published_tag`]。
    Undeleted(FsError),
}

/// 目录先落成备份包再删；已有 [`published_tag`] 时只删、不再落包。
fn salvage_then_remove(
    user_data: &Path,
    dir: &Path,
    suffix: &str,
    now_ms: i64,
) -> Result<(), SalvageError> {
    let tag = published_tag(dir);
    if !dir.exists() {
        return remove_file_if_present(&tag).map_err(SalvageError::Undeleted);
    }
    if !tag.exists() {
        match publish_dir_as_backup(user_data, dir, suffix, now_ms) {
            Ok(Some(pkg)) => tracing::warn!(
                "[restore] {} 里的原文件已另存为备份包 {}",
                dir.display(),
                pkg.display()
            ),
            Ok(None) => {}
            Err(e) => {
                tracing::warn!("[restore] {} 落成备份包失败：{e}", dir.display());
                return Err(SalvageError::Unpublished);
            }
        }
    }
    remove_published(dir).map_err(SalvageError::Undeleted)
}

/// 落包失败的原文件目录改名留在 userData：`<目录名>-<ms>`，重名时再加序号。返回新位置。
fn set_aside(dir: &Path, now_ms: i64) -> Result<PathBuf, FsError> {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    for n in 0..100u32 {
        let candidate = dir.with_file_name(if n == 0 {
            format!("{name}-{now_ms}")
        } else {
            format!("{name}-{now_ms}-{n}")
        });
        if fs::symlink_metadata(&candidate).is_err() {
            rename(dir, &candidate)?;
            return Ok(candidate);
        }
    }
    Err(FsError::io(
        "rename",
        dir,
        std::io::Error::from(std::io::ErrorKind::AlreadyExists),
    ))
}

/// 换入前腾空 `.restore-rollback/`。里面若有上一次没安置完的原文件：先落包再删；落包失败绝不删除，
/// 改名留底。返回错误（连改名也失败，或已落包的目录删不掉）时调用方延期换入。
fn settle_rollback(user_data: &Path, now_ms: i64) -> Result<(), FsError> {
    let rollback = rollback_dir(user_data);
    match salvage_then_remove(user_data, &rollback, RESTORE_ROLLBACK_BACKUP_SUFFIX, now_ms) {
        Ok(()) => Ok(()),
        Err(SalvageError::Unpublished) => {
            let aside = set_aside(&rollback, now_ms)?;
            tracing::warn!("[restore] 上次换入前的原文件改留在 {}", aside.display());
            Ok(())
        }
        Err(SalvageError::Undeleted(e)) => Err(e),
    }
}

/// 换入成功后安置原文件：优先发布成 `-pre-restore` 备份包（「从备份恢复」列得出、
/// 下一次恢复不会删）；发布失败才退回旧口径 `.restore-previous/`。返回原文件现在在哪。
fn keep_pre_restore_files(user_data: &Path, rollback: &Path, now_ms: i64) -> PathBuf {
    let previous = user_data.join(RESTORE_PREVIOUS_DIR);
    // 上一代 `.restore-previous`（上次落包失败留下的）：先落包再腾位，落不成就留着
    let _ = salvage_then_remove(user_data, &previous, RESTORE_PREVIOUS_BACKUP_SUFFIX, now_ms);
    match publish_dir_as_backup(user_data, rollback, PRE_RESTORE_BACKUP_SUFFIX, now_ms) {
        Ok(Some(pkg)) => {
            let _ = remove_published(rollback);
            pkg
        }
        Ok(None) => {
            // 没有被替换的原文件（userData 里原本没有这些文件）
            let _ = remove_published(rollback);
            backups_dir(user_data)
        }
        Err(e) => {
            tracing::warn!("[restore] 换入前的原文件落成备份包失败，退回 .restore-previous：{e}");
            // 残留的待删标记属于已删掉的上一代：不清掉它，下次启动会把新挪进去的原文件当成已落包删掉
            let vacant =
                !previous.exists() && remove_file_if_present(&published_tag(&previous)).is_ok();
            if vacant && fs::rename(rollback, &previous).is_ok() {
                previous
            } else {
                rollback.to_path_buf()
            }
        }
    }
}

/// 这一次换入没做成、userData 仍是换入前的样子：记下次数与原因，下次启动再试；到上限才放弃。
fn defer(user_data: &Path, marker: RestoreMarker, error: HostErrorVM) -> RestoreOutcome {
    let attempts = marker.attempts + 1;
    if attempts >= RESTORE_MAX_ATTEMPTS {
        discard(user_data);
        return RestoreOutcome::GaveUp { error };
    }
    let retry = RestoreMarker {
        phase: RestorePhase::Staged,
        attempts,
        last_error: Some(error.detail.clone()),
        ..marker
    };
    if let Err(write_error) = write_marker(user_data, &retry) {
        tracing::warn!("[restore] 记录换入失败次数失败：{write_error}");
    }
    RestoreOutcome::Deferred { attempts, error }
}

/// 丢弃待换入的恢复（标记 + 暂存）；userData 不动。
fn discard(user_data: &Path) {
    if let Err(e) = remove_file_if_present(&marker_path(user_data)) {
        tracing::warn!("[restore] 删除恢复标记失败：{e}");
    }
    remove_dir_logged(&staging_dir(user_data, false));
    remove_dir_logged(&staging_dir(user_data, true));
}

/// 没有待换入标记时，暂存槽与预览目录都是上一次没删掉的残留（预览只活在内存里的未确认副本，启动时不会有）；
/// 超龄的才删（口径同原子写临时文件，[`STALE_TEMP_MAX_AGE_MS`]）。
fn sweep_stale_restore_dirs(user_data: &Path, now_ms: i64) {
    for dir in [
        user_data.join(RESTORE_PREVIEW_DIR),
        staging_dir(user_data, false),
        staging_dir(user_data, true),
    ] {
        let Some(modified_ms) = fs::metadata(&dir)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_millis()).ok())
        else {
            continue;
        };
        if now_ms.saturating_sub(modified_ms) >= STALE_TEMP_MAX_AGE_MS {
            remove_dir_logged(&dir);
        }
    }
}

/// 第二段：启动时、**任何 store 打开之前**把暂存的备份换进 userData。
///
/// 没有标记 → [`RestoreOutcome::Nothing`]；标记读不懂 → 丢弃并 [`RestoreOutcome::Discarded`]。
///
/// 换入失败但撤销成功，或腾不出回滚目录：[`RestoreOutcome::Deferred`]（标记与暂存保留，
/// 下次启动再试），到 [`RESTORE_MAX_ATTEMPTS`] 次时 [`RestoreOutcome::GaveUp`]（丢弃）。
///
/// 每次启动都先重试删除上次已落包、只差删除的目录，再做启动清扫（见模块头），
/// 与有没有待换入的恢复无关。
///
/// 换入了战绩文件时删掉 [`ARCHETYPE_REJUDGE_MARKER_FILE`]；删不掉只记日志，不影响换入结果。
///
/// # Errors
/// 撤销本身也失败（错误里带换入那一步的原因），残留文件留在 `.restore-rollback/`、标记停在
/// `swapping`，下次启动先按同一套规则撤销；或读标记 / 写标记失败。
pub fn apply_pending_restore(user_data: &Path) -> Result<RestoreOutcome, FsError> {
    retry_published_cleanup(user_data);
    let now_ms = crate::clock::system_now_ms();
    sweep_tombs(user_data);
    sweep_backup_leftovers(user_data, now_ms);
    let marker_file = marker_path(user_data);
    let bytes = match fs::read(&marker_file) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            sweep_stale_restore_dirs(user_data, now_ms);
            return Ok(RestoreOutcome::Nothing);
        }
        Err(e) => return Err(FsError::io("read", &marker_file, e)),
    };
    let marker = match serde_json::from_slice::<RestoreMarker>(&bytes) {
        Ok(m) if m.v == RESTORE_MARKER_VERSION => m,
        Ok(m) => {
            discard(user_data);
            return Ok(RestoreOutcome::Discarded(format!(
                "标记版本 {} 不认识",
                m.v
            )));
        }
        Err(e) => {
            discard(user_data);
            return Ok(RestoreOutcome::Discarded(format!("标记损坏：{e}")));
        }
    };
    let rollback = rollback_dir(user_data);
    if marker.phase == RestorePhase::Swapping {
        // 上次换入被中断：先回到换入前，再从头换
        undo_swap(user_data, &marker)?;
    }
    if !marker.verified_wal_only
        && wal_only_snapshots(&marker.files).any(|name| user_data.join(name).exists())
    {
        return Ok(defer(
            user_data,
            marker,
            hm_core::err_kind::other(
                "旧恢复计划仅含 WAL，无法确认与当前快照的关系；请重新选择备份并确认",
            ),
        ));
    }
    if let Err(error) = super::backup_verify::verify_wal_base(
        &staging_dir(user_data, marker.staging_next),
        &marker.files,
    ) {
        return Ok(defer(user_data, marker, error.host_error()));
    }
    // 撤销后回滚目录只剩空壳；否则可能是上一次成功换入后没安置完的原文件（崩溃 / 落包与改名都失败）
    if let Err(e) = settle_rollback(user_data, now_ms) {
        return Ok(defer(user_data, marker, e.host_error()));
    }
    // 先落进 swapping 标记再动文件：中断后下次启动按同一份清单撤销，包含动态残留。
    let swapping = RestoreMarker {
        phase: RestorePhase::Swapping,
        displaced: displaced_at_apply(user_data, &marker),
        ..marker.clone()
    };
    write_marker(user_data, &swapping)?;
    let displaced = match swap_in(user_data, &swapping) {
        Ok(moved) => moved,
        Err(e) => {
            if undo_swap(user_data, &swapping).is_err() {
                // 撤销没做完：标记停在 swapping，下次启动先撤销再换
                return Err(e);
            }
            // 撤销后只剩空目录；只删空目录，万一还有东西就留给下次换入前落包
            removal_logged(
                &rollback,
                "[restore] 撤销换入后删除回滚目录",
                fs::remove_dir(&rollback),
            );
            return Ok(defer(user_data, marker, e.host_error()));
        }
    };
    // 标记先删：此后再中断也只是原文件还在回滚目录里（下次换入前先落包），数据已经是恢复后的样子
    remove_file_if_present(&marker_file)?;
    // marker 已删除，两个槽都不再属于有效计划（另一个可能是提交前崩溃留下的副本）。
    remove_dir_logged(&staging_dir(user_data, false));
    remove_dir_logged(&staging_dir(user_data, true));
    let previous_dir = keep_pre_restore_files(user_data, &rollback, now_ms);
    if marker
        .files
        .iter()
        .any(|f| MATCH_STORE_FILES.contains(&f.as_str()))
    {
        let rejudge = user_data.join(ARCHETYPE_REJUDGE_MARKER_FILE);
        if let Err(e) = remove_file_if_present(&rejudge) {
            tracing::warn!("[restore] 删除重判记录失败（换回的战绩不会自动重判）：{e}");
        }
    }
    Ok(RestoreOutcome::Applied {
        files: marker.files.into_iter().chain(marker.trees).collect(),
        displaced,
        previous_dir,
    })
}

#[cfg(test)]
#[path = "restore_tests.rs"]
mod tests;
