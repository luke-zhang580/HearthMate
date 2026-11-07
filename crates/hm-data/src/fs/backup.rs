//! 备份包与恢复入口（TS：`archive/electron-ts:src/main/fsSafe.ts` 的 `BACKUP_*` / `backup*` /
//! `listCorruptBackups` / `restoreUserDataFiles` / `userDataFile`）。
//!
//! # 备份包长什么样
//!
//! ```text
//! <userData>/backups/hearthmate-backup-2026-09-19T12-00-00-000Z/
//!   matches.json           ← USER_DATA_FILES 逐个复制（缺文件跳过，不造空档）
//!   matches.json.wal
//!   matches.archive.jsonl
//!   …
//!   skins/…                ← BACKUP_USER_DATA_TREES 整树复制（皮肤底图与命名预设）
//!   replays/…              ← 同上（逐回合回放片段 `<键>.log.gz`，审阅 A03）
//!   manifest.json          ← { format, version, createdAt, files, entries, skippedLinks?, note }
//! ```
//!
//! 写入过程先落在 `.hearthmate-backup-<pid>-<nowMs>.tmp` 暂存目录，成功后整体改名——
//! 与单文件原子写同一思路（中途失败不会留下半个备份包）。目录一律经 [`remove_dir_via_tomb`] 删除
//! （NET-10），没删净的残留与没删掉的暂存目录由 [`sweep_backup_leftovers`] 补删。
//!
//! # 链接（NET-04）
//!
//! 符号链接与 junction 一律不跟随（既可越出用户目录，也可形成无限递归）。整树里遇到的链接跳过、
//! 记日志，发布备份时写进清单的 `skippedLinks`，并随发布结果交回调用方（「备份」按钮的回包据此提示用户，
//! [`publish_backup_with_links`]）；回放体积统计（[`replays_dir_bytes`]）同口径不计入；
//! 恢复前安置旧文件（`restore` 的内部目录落包）也走同一套复制，链接不会再让落包失败。
//! 白名单单文件本身是链接时仍整包拒绝（[`FsError::EscapesUserData`]）：这些文件由应用原子写出，
//! 是链接说明被人为替换过，宁可失败也不发布缺核心存储的包。
//!
//! # TS → Rust 对应表
//!
//! | TS | Rust |
//! | --- | --- |
//! | `BACKUP_USER_DATA_FILES` | [`BACKUP_USER_DATA_FILES`] |
//! | `BACKUP_USER_DATA_TREES` | [`BACKUP_USER_DATA_TREES`] |
//! | `backupDirStamp(iso)` | [`backup_dir_stamp`] |
//! | `backupDestDir(parent, stamp)` | [`backup_dest_dir`] |
//! | `backupStagingDir(parent, pid, nowMs)` | [`backup_staging_dir`] |
//! | `isBackupDirName(name)` | [`is_backup_dir_name`] |
//! | `backupCopyUserDataFiles` | [`backup_copy_user_data_files`] |
//! | `backupCopyUserDataTree` | [`backup_copy_user_data_tree`] |
//! | `restoreUserDataFiles` | [`crate::fs::restore::stage_restore`]（暂存 + 重启前换入；IR2-B-02 删了只在测试里用的同名副本） |
//! | `listCorruptBackups` | `list_corrupt_backups_from`（按文件名分组；生产没有调用方，只在测试里编；读目录的磁盘版已删） |
//! | `backupDigestOf` / `backupFileDigest` | [`BackupManifestEntry`]（sha256 由调用方提供，见下） |
//! | `backupManifestJson` | [`backup_manifest_json`] |
//! | `userDataFile` / `backupJoin` | [`user_data_file`] / [`backup_join`] |

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::FsError;

/// 用户目录里可进备份包的文件名（[`USER_DATA_FILES`] 的名字，顺序同表）；缺文件跳过，不造空档。
/// manifest 的 `files` 按这个顺序排。
pub const BACKUP_USER_DATA_FILES: [&str; USER_DATA_FILES.len()] = file_names(Pick::All);

/// 用户数据文件表（TD-E-192）：备份白名单、清除前备份、战绩备份、恢复前正文校验都从这里派生，文件名只在这里写一遍。
pub const USER_DATA_FILES: [UserDataFile; 13] = [
    UserDataFile::json("matches.json", JsonRoot::Array)
        .match_store()
        .pre_clear(),
    UserDataFile::lines("matches.json.wal")
        .match_store()
        .pre_clear(),
    // 只追加的战绩归档与退出时 spill 的待重投队列：不备份等于备份包缺一段历史
    UserDataFile::lines("matches.archive.jsonl")
        .match_store()
        .append_only()
        .pre_clear(),
    UserDataFile::json("pending-matches.json", JsonRoot::Object)
        .match_store()
        .pre_clear(),
    UserDataFile::json("decks.json", JsonRoot::Array),
    // 卡组库的增量 WAL（D-22）：不备份等于丢掉最近几次保存 / 删除
    UserDataFile::lines("decks.json.wal"),
    UserDataFile::json("settings.json", JsonRoot::Object),
    UserDataFile::json("arena.json", JsonRoot::RunsObject).pre_clear(),
    // 本机「传说 → 组卡」表（WP-4D，F1-06 c）：选秀时一局局攒下来的，重下载不回来
    UserDataFile::json("arena-packages.json", JsonRoot::Object),
    UserDataFile::json("quality.json", JsonRoot::Object),
    UserDataFile::json("meta-stats.json", JsonRoot::Object),
    UserDataFile::json("archetypes.json", JsonRoot::Object),
    UserDataFile::json("cloud-endpoints.json", JsonRoot::Object),
];

/// [`USER_DATA_FILES`] 的一行：一个可进备份包的用户数据文件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserDataFile {
    /// 相对 userData 的单层文件名。
    pub name: &'static str,
    /// 恢复前怎么核正文（`backup_verify`）。
    pub body: UserDataBody,
    /// 清除战绩前的备份带不带它（[`PRE_CLEAR_BACKUP_FILES`]）。
    pub pre_clear: bool,
    /// 由战绩存储持有（[`MATCH_STORE_FILES`]）：备份时在战绩的写事务内复制。
    pub match_store: bool,
    /// 只追加、清除时整份原子换档：备份时写事务内只捕获读句柄与长度，锁外复制前缀（[`MATCH_STORE_ARCHIVE`]）。
    pub append_only: bool,
}

impl UserDataFile {
    const fn json(name: &'static str, root: JsonRoot) -> Self {
        Self {
            name,
            body: UserDataBody::Json(root),
            pre_clear: false,
            match_store: false,
            append_only: false,
        }
    }

    const fn lines(name: &'static str) -> Self {
        Self {
            name,
            body: UserDataBody::Lines,
            pre_clear: false,
            match_store: false,
            append_only: false,
        }
    }

    const fn pre_clear(self) -> Self {
        Self {
            pre_clear: true,
            ..self
        }
    }

    const fn match_store(self) -> Self {
        Self {
            match_store: true,
            ..self
        }
    }

    const fn append_only(self) -> Self {
        Self {
            append_only: true,
            ..self
        }
    }
}

/// 用户数据文件的正文口径（与各自读取器一致，见 `backup_verify` 模块头）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserDataBody {
    /// JSON，顶层须是这种形状。
    Json(JsonRoot),
    /// 逐行容错读取的 WAL / 归档。
    Lines,
}

/// 读取器期望的 JSON 顶层类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonRoot {
    /// 裸数组（`matches.json` / `decks.json`，`read_json_array_safe`）。
    Array,
    /// 对象（`read_json_object_safe` 一类）。
    Object,
    /// 竞技场：`runs` 是数组的对象（`arena::store` 的读法）。
    RunsObject,
}

/// 表里这个文件的正文口径；不在表里（整树文件等）返回 `None`。
#[must_use]
pub fn user_data_body(name: &str) -> Option<UserDataBody> {
    USER_DATA_FILES
        .iter()
        .find(|file| file.name == name)
        .map(|file| file.body)
}

/// 从表里派生清单时挑哪些文件（const fn 里调不了闭包，按口径分支）。
#[derive(Clone, Copy)]
enum Pick {
    All,
    PreClear,
    MatchStore,
    MatchStoreActive,
    MatchStoreArchive,
}

impl Pick {
    const fn takes(self, file: &UserDataFile) -> bool {
        match self {
            Self::All => true,
            Self::PreClear => file.pre_clear,
            Self::MatchStore => file.match_store,
            Self::MatchStoreActive => file.match_store && !file.append_only,
            Self::MatchStoreArchive => file.match_store && file.append_only,
        }
    }
}

/// 表里按 `pick` 挑出的文件个数。
const fn file_count(pick: Pick) -> usize {
    let mut count = 0;
    let mut i = 0;
    while i < USER_DATA_FILES.len() {
        if pick.takes(&USER_DATA_FILES[i]) {
            count += 1;
        }
        i += 1;
    }
    count
}

/// 表里按 `pick` 挑出的文件名，顺序同表；`N` 必须等于 [`file_count`]。
const fn file_names<const N: usize>(pick: Pick) -> [&'static str; N] {
    let mut out = [""; N];
    let mut n = 0;
    let mut i = 0;
    while i < USER_DATA_FILES.len() {
        if pick.takes(&USER_DATA_FILES[i]) {
            out[n] = USER_DATA_FILES[i].name;
            n += 1;
        }
        i += 1;
    }
    assert!(n == N, "数组长度与 USER_DATA_FILES 不符");
    out
}

/// 战绩存储持有的文件（快照、WAL、归档、待重投队列），顺序同表。
pub const MATCH_STORE_FILES: [&str; file_count(Pick::MatchStore)] = file_names(Pick::MatchStore);

/// [`MATCH_STORE_FILES`] 里要在写事务内整份复制的：除归档以外的几份。
pub const MATCH_STORE_ACTIVE_FILES: [&str; file_count(Pick::MatchStoreActive)] =
    file_names(Pick::MatchStoreActive);

/// 战绩归档：[`MATCH_STORE_FILES`] 里唯一只追加的一份。
pub const MATCH_STORE_ARCHIVE: &str = file_names::<1>(Pick::MatchStoreArchive)[0];

/// 需要整树复制的用户资源；相对 userData 的单层目录名。
///
/// - `skins`：皮肤底图与命名预设（IR-C-11）；
/// - `replays`：逐回合回放片段（`matches::snippet::SNIPPET_DIR`，审阅 A03）——战绩按 `sourceKey`
///   索引它们，不进包则换机 / 重装恢复后战绩回来、回放全是 `notfound`。目录受保留上限约束
///   （`SNIPPET_KEEP_MAX` 个 / `SNIPPET_TOTAL_MAX_BYTES`），单包最多多出这么大。
///
/// [`publish_backup`] 的 `trees` 参数决定带哪几棵：「备份」按钮缺省 [`backup_trees`]`(true)`（全部），
/// 恢复前原文件落包带全部，清除前备份（[`PRE_CLEAR_BACKUP_FILES`]）传空——清除战绩不动这两棵树。
/// 恢复时备份里有哪棵（空目录也算）才换哪棵，备份里没有这个目录的现存树原样保留
/// （`restore::stage_restore`）。
pub const BACKUP_USER_DATA_TREES: [&str; 2] = ["skins", BACKUP_REPLAYS_TREE];

/// 回放片段整树（`matches::snippet::SNIPPET_DIR`，审阅 A03）。
pub const BACKUP_REPLAYS_TREE: &str = "replays";

/// 不含回放片段的整树（[`backup_trees`]`(false)`）。
const BACKUP_USER_DATA_TREES_WITHOUT_REPLAYS: [&str; 1] = ["skins"];

/// 「备份」要带的整树（审阅 A03）：缺省含回放片段；`include_replays = false` 去掉 `replays`
///（设置页「备份包含回放片段」取消勾选，`backup-data` 的 `includeReplays: false`）。
#[must_use]
pub fn backup_trees(include_replays: bool) -> &'static [&'static str] {
    if include_replays {
        &BACKUP_USER_DATA_TREES
    } else {
        &BACKUP_USER_DATA_TREES_WITHOUT_REPLAYS
    }
}

/// 回放片段目录（`userData/replays`，[`BACKUP_REPLAYS_TREE`]）当前占用的字节数（审阅 A03 跟进：设置页「备份包含回放
/// 片段」复选框旁的体积）。只 stat、不读内容；口径同「备份」复制整树（[`walk_tree`]）：递归计普通文件，跳过原子写的
/// 临时文件（`.<名>.<pid>.<hex>.tmp`）、链接与非 UTF-8 文件名；目录不存在 / 读不了的项记 0。
#[must_use]
pub fn replays_dir_bytes(user_data: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![user_data.join(BACKUP_REPLAYS_TREE)];
    while let Some(dir) = stack.pop() {
        let Ok(meta) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if is_link(&meta) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if name.starts_with('.') && name.ends_with(".tmp") {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if is_link(&meta) {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// 备份清单格式版本（TS `BACKUP_MANIFEST_FORMAT`）。
pub const BACKUP_MANIFEST_FORMAT: u32 = 2;
/// 备份包统一落在 `userData/backups`。
pub const BACKUPS_DIR_NAME: &str = "backups";

#[must_use]
pub fn backups_dir(user_data: &Path) -> PathBuf {
    user_data.join(BACKUPS_DIR_NAME)
}

/// 清单末尾的固定提示（TS `BACKUP_MANIFEST_NOTE`；Rust 版凭据改存系统凭据管理器，
/// 见 `hm-app::secrets`，原文 "machine-bound safeStorage" 已不符，审阅附带项改写）。
pub const BACKUP_MANIFEST_NOTE: &str =
    "Integration secrets are kept in the OS credential store (Windows Credential Manager) and are not included; they may need to be re-entered.";

/// 备份目录名前缀（TS `BACKUP_DIR_PREFIX`）。
pub(crate) const BACKUP_DIR_PREFIX: &str = "hearthmate-backup-";

/// ISO 时间戳改成目录名安全片段（TS `backupDirStamp`）：`:` 与 `.` 换成 `-`。
#[must_use]
pub fn backup_dir_stamp(iso: &str) -> String {
    iso.chars()
        .map(|c| if c == ':' || c == '.' { '-' } else { c })
        .collect()
}

/// 备份包目录（TS `backupDestDir`）。
#[must_use]
pub fn backup_dest_dir(parent: &Path, stamp: &str) -> PathBuf {
    parent.join(format!("{BACKUP_DIR_PREFIX}{stamp}"))
}

/// 备份写入过程的暂存目录（TS `backupStagingDir`）。
#[must_use]
pub fn backup_staging_dir(parent: &Path, pid: u32, now_ms: i64) -> PathBuf {
    parent.join(format!(".hearthmate-backup-{pid}-{now_ms}.tmp"))
}

/// 目录名是否是本应用产出的备份包（TS `isBackupDirName`）。
#[must_use]
pub fn is_backup_dir_name(name: &str) -> bool {
    name.starts_with(BACKUP_DIR_PREFIX)
}

/// `userData/backups/` 下的备份包，按名字倒序（时间戳名即新 → 旧）。
#[must_use]
pub fn discover_backup_dirs(user_data: &Path) -> Vec<PathBuf> {
    let root = backups_dir(user_data);
    let Ok(entries) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_string();
            (is_backup_dir_name(&name) && entry.file_type().ok()?.is_dir()).then_some(name)
        })
        .collect();
    names.sort_by(|a, b| b.cmp(a));
    names.into_iter().map(|name| root.join(name)).collect()
}

/// 恢复目录选择器起点：有备份包时是 `backups/`，还没有时是 userData（`backups/` 可能还不存在）。
#[must_use]
pub fn backup_restore_start_dir(user_data: &Path) -> PathBuf {
    if discover_backup_dirs(user_data).is_empty() {
        user_data.to_path_buf()
    } else {
        backups_dir(user_data)
    }
}

/// 用户目录下的**单层**文件/目录名；拒绝 `../` 与子路径（TS `userDataFile`）。
///
/// # Errors
/// `file_name` 不是单层文件名时返回 [`FsError::EscapesUserData`]。
pub fn user_data_file(user_data: &Path, file_name: &str) -> Result<PathBuf, FsError> {
    let single = !file_name.is_empty()
        && !file_name.contains(['/', '\\', ':', '\0'])
        && !file_name.ends_with(['.', ' '])
        && file_name != "."
        && file_name != ".."
        && Path::new(file_name).file_name().and_then(|n| n.to_str()) == Some(file_name);
    if !single {
        return Err(FsError::EscapesUserData {
            rel: file_name.to_string(),
        });
    }
    Ok(user_data.join(file_name))
}

/// 用户目录下的相对路径（备份皮肤树用）；拒绝 `.` / `..` 与绝对路径（TS `userDataRel`）。
///
/// # Errors
/// 段里含 `.` / `..`、为空、或结果逃出 `user_data` 时返回 [`FsError::EscapesUserData`]。
pub fn user_data_rel(user_data: &Path, rel: &str) -> Result<PathBuf, FsError> {
    let parts: Vec<&str> = rel
        .split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .collect();
    // 不能仅按分隔符切段：Windows 的盘符段会让 PathBuf::push 换根，冒号也可打开 ADS。
    // 所有平台都按同一规则拒绝，避免 Linux CI 放过 Windows 路径。
    let bad = parts.is_empty()
        || rel.starts_with(['/', '\\'])
        || rel.contains([':', '\0'])
        || parts.iter().any(|p| p.ends_with(['.', ' ']));
    if bad {
        return Err(FsError::EscapesUserData {
            rel: rel.to_string(),
        });
    }
    let mut dest = user_data.to_path_buf();
    for part in parts {
        dest.push(part);
    }
    Ok(dest)
}

/// 备份包内的路径拼接（TS `backupJoin`）：含分隔符走相对路径校验，否则走单层文件名校验。
///
/// # Errors
/// 同 [`user_data_file`] / [`user_data_rel`]。
pub fn backup_join(root: &Path, name: &str) -> Result<PathBuf, FsError> {
    if name.contains('/') || name.contains('\\') {
        user_data_rel(root, name)
    } else {
        user_data_file(root, name)
    }
}

/// 逐个复制白名单文件（TS `backupCopyUserDataFiles`）；返回实际复制的文件名。
///
/// 缺文件跳过（不造空档），任一复制失败即整体返回错误（调用方据此放弃并清暂存目录）。
///
/// # Errors
/// 名称越界、文件本身是链接（见模块头「链接」）或复制失败。
pub fn backup_copy_user_data_files(
    names: &[&str],
    user_data: &Path,
    dest_dir: &Path,
) -> Result<Vec<String>, FsError> {
    let mut copied = Vec::new();
    for name in names {
        let src = backup_join(user_data, name)?;
        let meta = match fs::symlink_metadata(&src) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(FsError::io("metadata", &src, error)),
        };
        if is_link(&meta) {
            return Err(FsError::EscapesUserData {
                rel: (*name).to_string(),
            });
        }
        let dest = backup_join(dest_dir, name)?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| FsError::io("mkdir", parent, e))?;
        }
        fs::copy(&src, &dest).map_err(|e| FsError::io("copy", &src, e))?;
        copied.push((*name).to_string());
    }
    Ok(copied)
}

/// 复制 userData 下的一棵目录树（TS `backupCopyUserDataTree`）；返回 POSIX 相对路径。缺目录跳过，
/// 链接跳过并记日志（NET-04）。
///
/// # Errors
/// 路径越界或复制失败。
pub fn backup_copy_user_data_tree(
    rel_dir: &str,
    user_data: &Path,
    dest_dir: &Path,
) -> Result<Vec<String>, FsError> {
    Ok(copy_tree(rel_dir, user_data, dest_dir)?.copied)
}

/// 一棵整树的复制结果（POSIX 相对路径）。
#[derive(Debug, Default)]
struct TreeCopy {
    copied: Vec<String>,
    /// 没跟随的链接（NET-04），发布时写进清单的 `skippedLinks`。
    skipped_links: Vec<String>,
}

fn copy_tree(rel_dir: &str, user_data: &Path, dest_dir: &Path) -> Result<TreeCopy, FsError> {
    let mut out = TreeCopy::default();
    walk_tree(&rel_dir.replace('\\', "/"), user_data, dest_dir, &mut out)?;
    Ok(out)
}

/// 符号链接与 junction（NET-01）。只看 `is_symlink()`：std 在 Windows 上要求重解析标签带名称代理位，
/// OneDrive 云文件占位符、重复数据删除文件等其他重解析点是普通文件 / 目录——以前另查
/// `FILE_ATTRIBUTE_REPARSE_POINT`，把它们当链接，云同步目录里的备份恢复不了、清除前备份也失败。
fn is_link(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

fn walk_tree(
    rel: &str,
    user_data: &Path,
    dest_dir: &Path,
    out: &mut TreeCopy,
) -> Result<(), FsError> {
    let src = user_data_rel(user_data, rel)?;
    let metadata = fs::symlink_metadata(&src);
    #[cfg(test)]
    let metadata = tree_tests::metadata_result(rel, metadata);
    let meta = match metadata {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(FsError::io("metadata", &src, error)),
    };
    // 链接和 Windows junction 不能跟随：既可越出用户目录，也可形成无限递归。跳过并记下（NET-04）。
    if is_link(&meta) {
        tracing::warn!(
            "[backup] 跳过链接 {}（不跟随符号链接 / junction）",
            src.display()
        );
        out.skipped_links.push(rel.to_string());
        return Ok(());
    }
    if meta.is_dir() {
        let dest = user_data_rel(dest_dir, rel)?;
        fs::create_dir_all(&dest).map_err(|e| FsError::io("mkdir", &dest, e))?;
        let entries = fs::read_dir(&src).map_err(|e| FsError::io("readdir", &src, e))?;
        #[cfg(test)]
        let entries = entries.map(|entry| tree_tests::entry_result(rel, entry));
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| FsError::io("readdir", &src, e))?;
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            // 原子写的临时文件（`.<名>.<pid>.<hex>.tmp`）：写到一半的片段 / 底图不进包（审阅 A03）
            if name != "." && name != ".." && !(name.starts_with('.') && name.ends_with(".tmp")) {
                names.push(name);
            }
        }
        names.sort();
        for name in names {
            walk_tree(&format!("{rel}/{name}"), user_data, dest_dir, out)?;
        }
        return Ok(());
    }
    if !meta.is_file() {
        return Ok(());
    }
    let dest = user_data_rel(dest_dir, rel)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| FsError::io("mkdir", parent, e))?;
    }
    #[cfg(test)]
    tree_tests::before_copy(rel, &src, &dest);
    match fs::copy(&src, &dest) {
        Ok(_) => {}
        // 列目录之后、复制之前文件没了（回放片段的原子写临时文件改名走、保留上限淘汰旧片段，
        // 都不持任何备份能等的锁）。NotFound 也可能指复制目标，只有确认来源已不存在才跳过；
        // 无法确认（包括元数据读取失败）时仍报告复制失败，不能发布漏项的成功包。
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !src.try_exists().unwrap_or(true) => {
            return Ok(());
        }
        Err(e) => return Err(FsError::io("copy", &src, e)),
    }
    // 回放按修改时间淘汰；Linux 的 copy 不保留它，备份/恢复不能重排旧片段。
    #[cfg(unix)]
    {
        let modified = meta.modified().map_err(|e| FsError::io("mtime", &src, e))?;
        fs::File::open(&dest)
            .and_then(|file| file.set_times(fs::FileTimes::new().set_modified(modified)))
            .map_err(|e| FsError::io("set-mtime", &dest, e))?;
    }
    out.copied.push(rel.to_string());
    Ok(())
}

/// 备份清单里的一条（TS `BackupManifestEntry`）。
///
/// `sha256` 由调用方（hm-app）算——本包不引 sha2 依赖；
/// 战绩存储自己的内容摘要口径见 `matches::store`（v1 规范化内容摘要）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupManifestEntry {
    /// 备份包内的相对名。
    pub name: String,
    /// 字节数。
    pub bytes: u64,
    /// 内容 sha256（小写十六进制）。
    pub sha256: String,
}

/// 备份清单（TS `backupManifestJson` 的入参 + 固定字段）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct BackupManifest<'a> {
    format: u32,
    version: &'a str,
    created_at: &'a str,
    files: &'a [String],
    /// 逐文件摘要；恢复前校验要求它在（空 userData 的备份是空数组）。
    entries: &'a [BackupManifestEntry],
    /// 整树里没跟随的链接（NET-04）；没有时不写。
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    skipped_links: &'a [String],
    note: &'static str,
}

/// 备份清单 JSON 文本（TS `backupManifestJson`）：2 空格缩进 + 末尾换行。
///
/// # Errors
/// 序列化失败。
pub fn backup_manifest_json(
    version: &str,
    created_at: &str,
    files: &[String],
    entries: &[BackupManifestEntry],
    skipped_links: &[String],
) -> Result<String, FsError> {
    let manifest = BackupManifest {
        format: BACKUP_MANIFEST_FORMAT,
        version,
        created_at,
        files,
        entries,
        skipped_links,
        note: BACKUP_MANIFEST_NOTE,
    };
    let bytes = super::atomic::to_json_bytes(&manifest, Some(2))?;
    let mut text = String::from_utf8(bytes).map_err(|_| FsError::InvalidPath {
        path: PathBuf::from("manifest.json"),
    })?;
    text.push('\n');
    Ok(text)
}

/// 清除战绩前自动写的标准备份包，目录名后缀（F2-13）：`hearthmate-backup-<stamp>-pre-clear`。
///
/// 仍以 [`is_backup_dir_name`] 的前缀开头，「从备份恢复」能认出它；只含战绩那几个文件与竞技场轮次档，
/// 恢复它只撤销清除，不动设置 / 卡组库。
pub const PRE_CLEAR_BACKUP_SUFFIX: &str = "-pre-clear";

/// 重判旧战绩的对手原型前自动写的标准备份包，目录名后缀：`hearthmate-backup-<stamp>-pre-archetype-rejudge`。
pub const PRE_REJUDGE_BACKUP_SUFFIX: &str = "-pre-archetype-rejudge";

/// 清除前备份里的文件（[`USER_DATA_FILES`] 里标了 `pre_clear` 的：战绩快照 + WAL + 归档 + 待重投队列 +
/// 竞技场轮次档）。
///
/// `arena.json`（IR2-I-05，用户裁决）：清除全部战绩时竞技场轮次的胜负固化快照（`ArenaRun.tally`）一并清零，
/// 撤销清除要一并恢复——撤销换回的就是这份清除前的轮次档（同一时刻的战绩与轮次，口径一致）。
/// 代价：清除与撤销之间新记下的轮次改动随之回到清除前（冷启动追赶会从 Arena.log 补回当前会话的选牌）。
pub const PRE_CLEAR_BACKUP_FILES: [&str; file_count(Pick::PreClear)] = file_names(Pick::PreClear);

/// 清除前备份包最多留几份（IR-C-17：每次清除一份整库归档，永不修剪时漫游配置越滚越大）。
pub const PRE_CLEAR_BACKUP_KEEP: usize = 3;

/// 只留 `backups/` 下最新 `keep` 份清除前备份包（名字以 [`PRE_CLEAR_BACKUP_SUFFIX`] 结尾），
/// 返回删掉的目录（IR-C-17）。经 [`remove_dir_via_tomb`] 删，删不掉的整包原样保留。
pub fn prune_pre_clear_backups(user_data: &Path, keep: usize) -> Vec<PathBuf> {
    // discover_backup_dirs 已按名字倒序：时间戳名即新 → 旧
    let mut dirs: Vec<PathBuf> = discover_backup_dirs(user_data)
        .into_iter()
        .filter(|dir| {
            dir.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(PRE_CLEAR_BACKUP_SUFFIX))
        })
        .collect();
    let stale = dirs.split_off(keep.min(dirs.len()));
    stale
        .into_iter()
        .filter(|dir| match remove_dir_via_tomb(dir) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(
                    "[backup] 修剪旧的清除前备份失败，整包保留（{}）：{e}",
                    dir.display()
                );
                false
            }
        })
        .collect()
}

/// 删除中目录的改名前缀：不以 [`BACKUP_DIR_PREFIX`] 开头，不会被当成备份包列出或恢复。
const TOMB_PREFIX: &str = ".hm-deleting-";

/// 删一个目录，不留「删了一半、仍以原名出现」的残缺目录（NET-10：备份包、备份暂存目录与恢复用的目录都这样删）。
///
/// 先在同级原子改名为 `.hm-deleting-<名>-<纳秒>`：改名失败（Windows 上目录里有文件被占用时即失败）= 一个文件都
/// 没动，原样返回错误；改名成功后整树删除，删不净的残留只记日志，由 [`sweep_tombs`] 补删。
///
/// # Errors
/// 不是目录（含链接）或改名失败；目录不存在时是 `NotFound`。
pub(crate) fn remove_dir_via_tomb(dir: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(dir)?.is_dir() {
        return Err(io::Error::from(io::ErrorKind::NotADirectory));
    }
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name().and_then(|n| n.to_str()))
    else {
        return fs::remove_dir_all(dir);
    };
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let tomb = parent.join(format!("{TOMB_PREFIX}{name}-{nanos}"));
    fs::rename(dir, &tomb)?;
    if let Err(e) = fs::remove_dir_all(&tomb) {
        tracing::warn!(
            "[backup] {} 已移出原位，残留未删净 {}：{e}（下次清扫补删）",
            dir.display(),
            tomb.display()
        );
    }
    Ok(())
}

/// 补删 `root` 下 [`remove_dir_via_tomb`] 没删净的 `.hm-deleting-*`。失败只记日志。
pub(crate) fn sweep_tombs(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let is_tomb = entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.starts_with(TOMB_PREFIX));
        if is_tomb && entry.file_type().is_ok_and(|t| t.is_dir()) {
            if let Err(e) = fs::remove_dir_all(entry.path()) {
                tracing::warn!("[backup] 补删残留 {} 失败：{e}", entry.path().display());
            }
        }
    }
}

/// `backups/` 的清扫（NET-10）：补删删除残留，以及发布失败又没删掉的暂存目录
/// `.hearthmate-backup-<pid>-<ms>.tmp`——不属于本进程、且名字里的时刻已超过
/// [`super::atomic::STALE_TEMP_MAX_AGE_MS`]（与原子写临时文件同一口径）。失败只记日志。
pub(crate) fn sweep_backup_leftovers(user_data: &Path, now_ms: i64) {
    let root = backups_dir(user_data);
    sweep_tombs(&root);
    let Ok(entries) = fs::read_dir(&root) else {
        return;
    };
    let own_pid = std::process::id();
    for entry in entries.flatten() {
        let Some((pid, ms)) = entry.file_name().to_str().and_then(parse_staging_name) else {
            continue;
        };
        if pid == own_pid || now_ms.saturating_sub(ms) < super::atomic::STALE_TEMP_MAX_AGE_MS {
            continue;
        }
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        if let Err(e) = remove_dir_via_tomb(&entry.path()) {
            tracing::warn!("[backup] 补删暂存目录 {} 失败：{e}", entry.path().display());
        }
    }
}

/// [`backup_staging_dir`] 的名字 → `(pid, ms)`。
fn parse_staging_name(name: &str) -> Option<(u32, i64)> {
    let rest = name
        .strip_prefix('.')?
        .strip_prefix(BACKUP_DIR_PREFIX)?
        .strip_suffix(".tmp")?;
    let (pid, ms) = rest.split_once('-')?;
    Some((pid.parse().ok()?, ms.parse().ok()?))
}

/// 最新一份清除前备份（`backups/` 下名字以 [`PRE_CLEAR_BACKUP_SUFFIX`] 结尾的备份包）。
#[must_use]
pub fn latest_pre_clear_backup(user_data: &Path) -> Option<PathBuf> {
    discover_backup_dirs(user_data)
        .into_iter()
        .filter(|dir| dir.join("manifest.json").is_file())
        .find(|dir| {
            dir.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(PRE_CLEAR_BACKUP_SUFFIX))
        })
}

/// [`publish_backup_with_links`] 发布出的备份包。
#[derive(Debug)]
pub struct PublishedBackup {
    /// 备份包目录。
    pub dir: PathBuf,
    /// 进包的文件：`copy_files` 复制的白名单文件在前，整树文件（POSIX 相对路径）在后。
    pub copied: Vec<String>,
    /// 整树里没跟随的链接（POSIX 相对路径），同清单的 `skippedLinks`。
    pub skipped_links: Vec<String>,
}

/// 发布一个备份包（TS `backup-data` 的后半段；「备份」按钮与清除前备份共用，F2-13）。
///
/// 暂存目录 `.hearthmate-backup-<pid>-<ms>.tmp` → `copy_files` 复制白名单文件 →
/// `trees` 里的整树复制（空切片 = 不带整树；只认 [`BACKUP_USER_DATA_TREES`] 里的名字——恢复也只认这些，
/// 审阅 A03；树里的链接跳过并记进清单 `skippedLinks`，NET-04）→ 逐文件 sha256 写 manifest →
/// 整体改名为 `hearthmate-backup-<stamp><dir_suffix>`。任一步失败清掉暂存目录、返回错误；暂存目录删不掉时
/// 记日志，由 [`sweep_backup_leftovers`] 补删。
///
/// 返回备份包目录、复制了哪些文件与整树里跳过的链接（[`PublishedBackup`]）。
///
/// # Errors
/// 建暂存目录 / 复制 / 读回算摘要 / 写 manifest / 改名任一失败。
// IR-G2-04：改 `#[expect]`（C3-10 的口径）——8 个参数确实超过默认阈值 7，
// 拆结构体会让调用点（备份 / 清除战绩前置备份两处）各自多包一层，暂不做。
#[expect(
    clippy::too_many_arguments,
    reason = "8 参数：路径三段 + 版本/时间戳/后缀 + 整树清单 + 复制回调"
)]
pub fn publish_backup_with_links(
    parent: &Path,
    user_data: &Path,
    version: &str,
    created_at_iso: &str,
    now_ms: i64,
    dir_suffix: &str,
    trees: &[&str],
    copy_files: impl FnOnce(&Path) -> Result<Vec<String>, FsError>,
) -> Result<PublishedBackup, FsError> {
    fs::create_dir_all(parent).map_err(|e| FsError::io("mkdir", parent, e))?;
    let staging = backup_staging_dir(parent, std::process::id(), now_ms);
    let final_dir = backup_dest_dir(
        parent,
        &format!("{}{dir_suffix}", backup_dir_stamp(created_at_iso)),
    );
    fs::create_dir(&staging).map_err(|e| FsError::io("mkdir", &staging, e))?;
    let result = (|| -> Result<(Vec<String>, Vec<String>), FsError> {
        let mut copied = copy_files(&staging)?;
        let mut skipped_links = Vec::new();
        for &tree in trees {
            if BACKUP_USER_DATA_TREES.contains(&tree) {
                let tree = copy_tree(tree, user_data, &staging)?;
                copied.extend(tree.copied);
                skipped_links.extend(tree.skipped_links);
            }
        }
        // A01：读不回刚复制的文件就让整次发布失败——静默漏项会写出一份「缺摘要」的清单，
        // 恢复前校验就核不到这个文件
        let entries = copied
            .iter()
            .map(|name| {
                let path = staging.join(name);
                let bytes = fs::read(&path).map_err(|e| FsError::io("read", &path, e))?;
                Ok(BackupManifestEntry {
                    name: name.clone(),
                    bytes: bytes.len() as u64,
                    sha256: hm_core::util::sha256_hex(&bytes),
                })
            })
            .collect::<Result<Vec<BackupManifestEntry>, FsError>>()?;
        let manifest =
            backup_manifest_json(version, created_at_iso, &copied, &entries, &skipped_links)?;
        super::atomic::write_file_atomic(
            &staging.join("manifest.json"),
            manifest.as_bytes(),
            super::atomic::AtomicWriteOptions::fast(),
        )?;
        fs::rename(&staging, &final_dir).map_err(|e| FsError::io("rename", &staging, e))?;
        Ok((copied, skipped_links))
    })();
    match result {
        Ok((copied, skipped_links)) => Ok(PublishedBackup {
            dir: final_dir,
            copied,
            skipped_links,
        }),
        Err(e) => {
            if let Err(clean) = remove_dir_via_tomb(&staging) {
                tracing::warn!(
                    "[backup] 发布失败后清理暂存目录 {} 失败：{clean}",
                    staging.display()
                );
            }
            Err(e)
        }
    }
}

/// [`publish_backup_with_links`] 只回 `(备份包目录, 复制了哪些文件)`（清除前备份、重判前备份都不带整树，
/// 用不着跳过的链接）。
///
/// # Errors
/// 同 [`publish_backup_with_links`]。
#[expect(
    clippy::too_many_arguments,
    reason = "8 参数：路径三段 + 版本/时间戳/后缀 + 整树清单 + 复制回调"
)]
pub fn publish_backup(
    parent: &Path,
    user_data: &Path,
    version: &str,
    created_at_iso: &str,
    now_ms: i64,
    dir_suffix: &str,
    trees: &[&str],
    copy_files: impl FnOnce(&Path) -> Result<Vec<String>, FsError>,
) -> Result<(PathBuf, Vec<String>), FsError> {
    publish_backup_with_links(
        parent,
        user_data,
        version,
        created_at_iso,
        now_ms,
        dir_suffix,
        trees,
        copy_files,
    )
    .map(|published| (published.dir, published.copied))
}

/// 一个目标文件的全部 `.corrupt-<ts>` 残留（TS `listCorruptBackups` 的元素）。
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorruptBackupGroup {
    /// 目标文件名（如 `matches.json`）。
    pub target: String,
    /// 备份文件名，**新→旧**。
    pub backups: Vec<String>,
}

/// 恢复入口的候选（TS `listCorruptBackups`）：把 `.corrupt-<ts>` 残留按目标文件归类。
///
/// 目标按名字升序，每组内部按时间戳降序（新的在前）。
#[cfg(test)]
#[must_use]
pub fn list_corrupt_backups_from(names: &[String]) -> Vec<CorruptBackupGroup> {
    use indexmap::IndexMap;
    let mut by_target: IndexMap<String, Vec<(u128, String)>> = IndexMap::new();
    for name in names {
        let Some(idx) = name.rfind(".corrupt-") else {
            continue;
        };
        let (target, rest) = name.split_at(idx);
        let stamp = &rest[".corrupt-".len()..];
        if target.is_empty() || stamp.is_empty() || !stamp.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(ts) = stamp.parse::<u128>() else {
            continue;
        };
        by_target
            .entry(target.to_string())
            .or_default()
            .push((ts, name.clone()));
    }
    let mut groups: Vec<CorruptBackupGroup> = by_target
        .into_iter()
        .map(|(target, mut list)| {
            list.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
            CorruptBackupGroup {
                target,
                backups: list.into_iter().map(|(_, n)| n).collect(),
            }
        })
        .collect();
    groups.sort_by(|a, b| a.target.cmp(&b.target));
    groups
}

#[cfg(test)]
#[path = "backup_tree_tests.rs"]
mod tree_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_replaces_colon_and_dot() {
        assert_eq!(
            backup_dir_stamp("2026-09-19T12:00:00.000Z"),
            "2026-09-19T12-00-00-000Z"
        );
    }

    #[test]
    fn single_segment_names_only() {
        let root = Path::new("/u");
        assert!(user_data_file(root, "matches.json").is_ok());
        assert!(user_data_file(root, "../x").is_err());
        assert!(user_data_file(root, "a/b").is_err());
        assert!(user_data_file(root, "").is_err());
    }

    #[test]
    fn rel_paths_reject_dotdot() {
        let root = Path::new("/u");
        assert_eq!(
            user_data_rel(root, "skins/a.png").expect("合法"),
            Path::new("/u/skins/a.png")
        );
        assert!(user_data_rel(root, "skins/../../etc").is_err());
        assert!(user_data_rel(root, "").is_err());
    }

    #[test]
    fn backup_paths_reject_windows_prefixes_and_alternate_streams() {
        let root = Path::new("/user-data");
        for path in [
            "C:/outside/file",
            "C:outside",
            "skins/C:/outside",
            r"C:\outside\file",
            r"\\server\share\file",
            r"\\?\C:\outside",
            "/outside",
            r"\outside",
            "settings.json:secret",
            "skins/file.png:secret",
            "skins/.. /outside",
            "skins/../outside.",
            "skins/../outside",
            "bad\0name",
        ] {
            assert!(user_data_rel(root, path).is_err(), "{path:?}");
            assert!(backup_join(root, path).is_err(), "{path:?}");
        }
        for name in ["a/b", r"a\b", "C:outside", "file:stream", ".", ".."] {
            assert!(user_data_file(root, name).is_err(), "{name:?}");
        }
        assert_eq!(
            user_data_rel(root, r"skins\中文.png").unwrap(),
            root.join("skins").join("中文.png")
        );
    }

    /// 目录链接：Unix 符号链接，Windows junction（不需要提权）。
    #[cfg(any(windows, unix))]
    fn dir_link(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        {
            let result = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
    }

    /// 链接（Windows 上是 junction）不跟随：整树复制跳过并记下（NET-04，以前整包失败），白名单单文件
    /// 本身是链接仍拒绝；体积统计同口径不计入。junction 仍被认作链接（NET-01 去掉重解析属性判断后）。
    #[cfg(any(windows, unix))]
    #[test]
    fn backup_tree_never_follows_links_outside_user_data() {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("user");
        let outside = dir.path().join("outside");
        let dest = dir.path().join("backup");
        fs::create_dir_all(&user).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("private.txt"), b"not user data").unwrap();
        let link = user.join("skins");
        dir_link(&outside, &link);
        assert!(is_link(&fs::symlink_metadata(&link).unwrap()));
        let tree = copy_tree("skins", &user, &dest).unwrap();
        assert!(tree.copied.is_empty(), "{:?}", tree.copied);
        assert_eq!(tree.skipped_links, ["skins"]);
        assert!(backup_copy_user_data_tree("skins", &user, &dest)
            .unwrap()
            .is_empty());
        assert!(backup_copy_user_data_files(&["skins"], &user, &dest).is_err());
        assert!(!dest.join("skins/private.txt").exists());
        assert!(outside.join("private.txt").exists());
        let replays = user.join("replays");
        fs::rename(&link, &replays).unwrap();
        assert_eq!(replays_dir_bytes(&user), 0, "根目录链接不计入体积");
        fs::rename(&replays, &link).unwrap();
        fs::create_dir(&replays).unwrap();
        let nested = replays.join("external");
        fs::rename(&link, &nested).unwrap();
        fs::write(replays.join("game.log.gz"), b"abc").unwrap();
        assert_eq!(replays_dir_bytes(&user), 3, "子目录链接不计入体积");
        #[cfg(windows)]
        fs::remove_dir(&nested).unwrap();
    }

    /// NET-04：备份照常发布，树里的链接不进包、写进清单 `skippedLinks`，也随发布结果交回调用方；
    /// 没有链接时清单不出现这个键。
    #[cfg(any(windows, unix))]
    #[test]
    fn publish_backup_skips_tree_links_and_notes_them_in_the_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("userData");
        let outside = dir.path().join("outside");
        fs::create_dir_all(user.join("replays")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("private.log.gz"), b"elsewhere").unwrap();
        fs::write(user.join("matches.json"), b"[]").unwrap();
        fs::write(user.join("replays").join("a.log.gz"), b"gz-a").unwrap();
        let nested = user.join("replays").join("external");
        dir_link(&outside, &nested);
        let parent = backups_dir(&user);
        let published = publish_backup_with_links(
            &parent,
            &user,
            "9.9.9",
            "2026-11-06T00:00:00.000Z",
            1,
            "",
            backup_trees(true),
            |staging| backup_copy_user_data_files(&BACKUP_USER_DATA_FILES, &user, staging),
        )
        .expect("链接不再让整包失败");
        assert_eq!(published.copied, ["matches.json", "replays/a.log.gz"]);
        assert_eq!(published.skipped_links, ["replays/external"]);
        let out = published.dir;
        assert!(!out.join("replays/external").exists());
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(out.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(
            manifest["skippedLinks"],
            serde_json::json!(["replays/external"])
        );
        #[cfg(windows)]
        fs::remove_dir(&nested).unwrap();
        #[cfg(unix)]
        fs::remove_file(&nested).unwrap();
        let (plain, _) = publish_backup(
            &parent,
            &user,
            "9.9.9",
            "2026-11-06T00:00:01.000Z",
            2,
            "",
            backup_trees(true),
            |staging| backup_copy_user_data_files(&BACKUP_USER_DATA_FILES, &user, staging),
        )
        .unwrap();
        let text = fs::read_to_string(plain.join("manifest.json")).unwrap();
        assert!(!text.contains("skippedLinks"), "{text}");
    }

    /// std 在 Windows 上判 `is_symlink()` 的规则（[`is_link`] 只依赖它）：带重解析点属性、且重解析标签
    /// 带名称代理位 0x2000_0000。
    fn reparse_point_is_link(attributes: u32, reparse_tag: u32) -> bool {
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        const NAME_SURROGATE: u32 = 0x2000_0000;
        attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 && reparse_tag & NAME_SURROGATE != 0
    }

    /// NET-01：符号链接与 junction 是链接；OneDrive 云文件与重复数据删除文件只是带重解析点的普通文件。
    #[test]
    fn only_name_surrogate_reparse_points_count_as_links() {
        const REPARSE_POINT: u32 = 0x400;
        const ARCHIVE: u32 = 0x20;
        for tag in [
            0xA000_000C, /* SYMLINK */
            0xA000_0003, /* MOUNT_POINT */
        ] {
            assert!(
                reparse_point_is_link(REPARSE_POINT | ARCHIVE, tag),
                "{tag:#x}"
            );
        }
        for tag in [0x9000_301A /* CLOUD_3 */, 0x8000_0013 /* DEDUP */] {
            assert!(
                !reparse_point_is_link(REPARSE_POINT | ARCHIVE, tag),
                "{tag:#x}"
            );
        }
        assert!(
            !reparse_point_is_link(ARCHIVE, 0xA000_000C),
            "没有重解析点属性"
        );
    }

    #[test]
    fn corrupt_backups_group_newest_first() {
        let names = vec![
            "matches.json.corrupt-2".to_string(),
            "matches.json.corrupt-10".to_string(),
            "arena.json.corrupt-5".to_string(),
            "matches.json".to_string(),
            "x.corrupt-abc".to_string(),
        ];
        let groups = list_corrupt_backups_from(&names);
        assert_eq!(
            groups,
            vec![
                CorruptBackupGroup {
                    target: "arena.json".to_string(),
                    backups: vec!["arena.json.corrupt-5".to_string()],
                },
                CorruptBackupGroup {
                    target: "matches.json".to_string(),
                    backups: vec![
                        "matches.json.corrupt-10".to_string(),
                        "matches.json.corrupt-2".to_string(),
                    ],
                },
            ]
        );
    }

    #[test]
    fn manifest_always_lists_entries() {
        let files = vec!["matches.json".to_string()];
        let text = backup_manifest_json("0.9.0", "2026-09-19T12:00:00.000Z", &files, &[], &[])
            .expect("清单");
        assert!(text.ends_with("}\n"));
        assert!(text.contains("\"format\": 2"));
        assert!(text.contains("\"createdAt\": \"2026-09-19T12:00:00.000Z\""));
        assert!(
            text.contains("\"entries\": []"),
            "空 entries 照样写出：{text}"
        );
        assert!(
            text.contains("Windows Credential Manager") && !text.contains("safeStorage"),
            "提示与 Rust 版凭据存储一致：{text}"
        );
    }

    /// TD-E-192：各份清单都从用户数据文件表派生——备份白名单即全表（顺序同表），清除前备份只带战绩四件与
    /// 竞技场轮次档，战绩备份在写事务内整份复制快照 / WAL / 待重投、归档单独按句柄复制；正文口径：
    /// 战绩 / 卡组库快照是数组、竞技场是 `{runs}`、WAL 与归档按行、其余是对象。
    #[test]
    fn derived_lists_follow_the_user_data_table() {
        assert_eq!(
            BACKUP_USER_DATA_FILES,
            [
                "matches.json",
                "matches.json.wal",
                "matches.archive.jsonl",
                "pending-matches.json",
                "decks.json",
                "decks.json.wal",
                "settings.json",
                "arena.json",
                "arena-packages.json",
                "quality.json",
                "meta-stats.json",
                "archetypes.json",
                "cloud-endpoints.json",
            ]
        );
        assert_eq!(
            PRE_CLEAR_BACKUP_FILES,
            [
                "matches.json",
                "matches.json.wal",
                "matches.archive.jsonl",
                "pending-matches.json",
                "arena.json",
            ]
        );
        assert_eq!(
            MATCH_STORE_FILES,
            [
                "matches.json",
                "matches.json.wal",
                "matches.archive.jsonl",
                "pending-matches.json",
            ]
        );
        assert_eq!(
            MATCH_STORE_ACTIVE_FILES,
            ["matches.json", "matches.json.wal", "pending-matches.json"]
        );
        assert_eq!(MATCH_STORE_ARCHIVE, "matches.archive.jsonl");
        let unique: std::collections::HashSet<&str> = BACKUP_USER_DATA_FILES.into_iter().collect();
        assert_eq!(unique.len(), USER_DATA_FILES.len(), "文件名不重复");
        for name in BACKUP_USER_DATA_FILES {
            assert!(
                user_data_file(Path::new("/u"), name).is_ok(),
                "单层文件名：{name}"
            );
        }
        let lines: Vec<&str> = USER_DATA_FILES
            .iter()
            .filter(|file| file.body == UserDataBody::Lines)
            .map(|file| file.name)
            .collect();
        assert_eq!(
            lines,
            [
                "matches.json.wal",
                "matches.archive.jsonl",
                "decks.json.wal"
            ]
        );
        let json = |root| Some(UserDataBody::Json(root));
        assert_eq!(user_data_body("matches.json"), json(JsonRoot::Array));
        assert_eq!(user_data_body("decks.json"), json(JsonRoot::Array));
        assert_eq!(user_data_body("arena.json"), json(JsonRoot::RunsObject));
        assert_eq!(user_data_body("settings.json"), json(JsonRoot::Object));
        assert_eq!(user_data_body("replays/a.log.gz"), None);
        assert_eq!(user_data_body("http-overlay.token"), None);
        assert_eq!(user_data_body("store-versions.json"), None);
    }

    /// NET-10：改名再删的目录不留原名，也不留 `.hm-deleting-*`；目录不存在报 `NotFound`；占着这个名字的
    /// 普通文件不动（只删目录）。
    #[test]
    fn tomb_removal_leaves_nothing_behind() {
        let dir = tempfile::tempdir().expect("临时目录");
        let target = dir.path().join("hearthmate-backup-x");
        fs::create_dir_all(target.join("replays")).expect("mkdir");
        fs::write(target.join("replays").join("a.log.gz"), b"gz").expect("写");
        remove_dir_via_tomb(&target).expect("删除");
        assert_eq!(fs::read_dir(dir.path()).expect("读目录").count(), 0);
        let missing = remove_dir_via_tomb(&target).expect_err("已不存在");
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        fs::write(&target, b"file").expect("同名文件");
        let not_dir = remove_dir_via_tomb(&target).expect_err("不是目录");
        assert_eq!(not_dir.kind(), io::ErrorKind::NotADirectory);
        assert!(target.is_file());
    }

    #[test]
    fn copy_skips_missing_files() {
        let dir = tempfile::tempdir().expect("临时目录");
        let user = dir.path().join("u");
        let dest = dir.path().join("d");
        fs::create_dir_all(&user).expect("建目录");
        fs::write(user.join("matches.json"), b"[]").expect("写");
        let copied =
            backup_copy_user_data_files(&BACKUP_USER_DATA_FILES, &user, &dest).expect("复制");
        assert_eq!(copied, vec!["matches.json".to_string()]);
        assert!(dest.join("matches.json").exists());
        assert!(!dest.join("settings.json").exists());
    }

    /// F2-13：清除前备份以标准前缀命名，「从备份恢复」认得出；最新一份按名字倒序取。
    #[test]
    fn pre_clear_backup_is_discoverable_and_latest_wins() {
        let dir = tempfile::tempdir().expect("临时目录");
        let user = dir.path().join("userData");
        fs::create_dir_all(&user).expect("mkdir");
        fs::write(user.join("matches.json"), b"[]").expect("写");
        let parent = backups_dir(&user);
        assert!(latest_pre_clear_backup(&user).is_none());
        for (iso, ms) in [
            ("2026-09-20T00:00:00.000Z", 1_i64),
            ("2026-09-21T00:00:00.000Z", 2_i64),
        ] {
            let (out, copied) = publish_backup(
                &parent,
                &user,
                "9.9.9",
                iso,
                ms,
                PRE_CLEAR_BACKUP_SUFFIX,
                &[],
                |staging| backup_copy_user_data_files(&PRE_CLEAR_BACKUP_FILES, &user, staging),
            )
            .expect("发布");
            assert_eq!(copied, vec!["matches.json".to_string()]);
            assert!(is_backup_dir_name(
                out.file_name().and_then(|n| n.to_str()).expect("名")
            ));
            assert!(out.join("manifest.json").is_file());
        }
        // 普通备份包不算
        fs::create_dir_all(parent.join("hearthmate-backup-2026-09-22T00-00-00-000Z"))
            .expect("mkdir");
        assert_eq!(
            latest_pre_clear_backup(&user),
            Some(parent.join("hearthmate-backup-2026-09-21T00-00-00-000Z-pre-clear"))
        );
    }

    /// NET-10：修剪清除前备份不能删成「名字还在、文件缺了一半」的残缺包（以前直接 `remove_dir_all`，
    /// 包里有文件被占用时删到一半失败，残包照样列出、计入占用，恢复时才报不完整）。
    #[cfg(windows)]
    #[test]
    fn prune_never_leaves_a_half_deleted_package() {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_SHARE_READ: u32 = 1;
        const FILES: [&str; 3] = ["manifest.json", "matches.json", "pending-matches.json"];
        let dir = tempfile::tempdir().expect("临时目录");
        let user = dir.path().join("userData");
        let pkg = |day: u32| {
            backups_dir(&user).join(format!(
                "hearthmate-backup-2026-09-0{day}T00-00-00-000Z{PRE_CLEAR_BACKUP_SUFFIX}"
            ))
        };
        for day in 1..=4 {
            fs::create_dir_all(pkg(day)).expect("mkdir");
            for name in FILES {
                fs::write(pkg(day).join(name), b"{}").expect("写");
            }
        }
        let oldest = pkg(1);
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(oldest.join("pending-matches.json"))
            .expect("占住文件");
        prune_pre_clear_backups(&user, PRE_CLEAR_BACKUP_KEEP);
        if oldest.exists() {
            for name in FILES {
                assert!(oldest.join(name).is_file(), "还列着的包必须完整：缺 {name}");
            }
        }
        drop(held);
        prune_pre_clear_backups(&user, PRE_CLEAR_BACKUP_KEEP);
        assert!(!oldest.exists());
        assert_eq!(discover_backup_dirs(&user), vec![pkg(4), pkg(3), pkg(2)]);
    }

    /// 审阅 A01：清单条目读不回（复制回调报了暂存目录里不存在的文件）时整次发布失败，
    /// 暂存目录照旧清掉、不留半个备份包——以前 `filter_map` 静默漏项，写出缺摘要的清单。
    #[test]
    fn publish_fails_when_an_entry_cannot_be_read_back() {
        let dir = tempfile::tempdir().expect("临时目录");
        let user = dir.path().join("userData");
        fs::create_dir_all(&user).expect("mkdir");
        let parent = dir.path().join("out");
        let err = publish_backup(
            &parent,
            &user,
            "9.9.9",
            "2026-10-11T00:00:00.000Z",
            1,
            "",
            &[],
            |_staging| Ok(vec!["matches.json".to_string()]),
        )
        .expect_err("读不回的条目必须让发布失败");
        assert!(
            matches!(err, FsError::Io { op: "read", .. }),
            "应是读回失败：{err:?}"
        );
        let left: Vec<_> = fs::read_dir(&parent)
            .expect("父目录在")
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert!(left.is_empty(), "暂存目录已清、没有备份包：{left:?}");
    }

    /// 审阅 A03：整树常量里的回放目录名与片段模块一致（改名时两边一起改）。
    #[test]
    fn replays_tree_matches_snippet_dir() {
        assert!(BACKUP_USER_DATA_TREES.contains(&crate::matches::snippet::SNIPPET_DIR));
    }

    /// 审阅 A03 跟进：回放目录体积只数普通文件（含子目录），跳过原子写临时文件；目录不存在记 0。
    #[test]
    fn replays_dir_bytes_counts_files_and_skips_temp() {
        let dir = tempfile::tempdir().expect("临时目录");
        let user = dir.path().join("userData");
        assert_eq!(replays_dir_bytes(&user), 0, "没有回放目录");
        let replays = user.join("replays");
        fs::create_dir_all(replays.join("sub")).expect("mkdir");
        fs::write(replays.join("a.log.gz"), b"gz-a").expect("写片段");
        fs::write(replays.join("sub").join("b.log.gz"), b"gzb").expect("写子目录片段");
        fs::write(replays.join(".c.log.gz.123.00112233.tmp"), b"half-written").expect("写临时");
        assert_eq!(replays_dir_bytes(&user), 7);
    }

    /// 审阅 A03：「备份」（`include_trees`）把回放片段整树带进包，manifest 里有逐文件摘要；
    /// 清除前备份（不带整树）不带。
    #[test]
    fn publish_backup_with_trees_includes_replays() {
        let dir = tempfile::tempdir().expect("临时目录");
        let user = dir.path().join("userData");
        fs::create_dir_all(user.join("replays")).expect("mkdir");
        fs::write(user.join("matches.json"), b"[]").expect("写");
        fs::write(user.join("replays").join("a.log.gz"), b"gz-a").expect("写片段");
        let replay_file = user.join("replays/a.log.gz");
        let old_time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        fs::File::options()
            .write(true)
            .open(&replay_file)
            .expect("打开片段")
            .set_times(fs::FileTimes::new().set_modified(old_time))
            .expect("设置旧时间");
        // 写到一半的原子写临时文件不进包
        fs::write(
            user.join("replays").join(".b.log.gz.123.00112233.tmp"),
            b"half",
        )
        .expect("写临时文件");
        let parent = backups_dir(&user);
        let (out, copied) = publish_backup(
            &parent,
            &user,
            "9.9.9",
            "2026-10-11T00:00:00.000Z",
            1,
            "",
            backup_trees(true),
            |staging| backup_copy_user_data_files(&BACKUP_USER_DATA_FILES, &user, staging),
        )
        .expect("发布");
        assert!(copied.iter().any(|n| n == "replays/a.log.gz"), "{copied:?}");
        assert_eq!(
            fs::metadata(out.join("replays/a.log.gz"))
                .expect("片段元数据")
                .modified()
                .expect("修改时间"),
            old_time
        );
        assert_eq!(
            fs::read(out.join("replays").join("a.log.gz")).expect("读片段"),
            b"gz-a"
        );
        let manifest = fs::read_to_string(out.join("manifest.json")).expect("manifest");
        assert!(manifest.contains("\"replays/a.log.gz\""), "{manifest}");
        assert!(
            !copied.iter().any(|n| n.ends_with(".tmp")),
            "临时文件不进包：{copied:?}"
        );
        // 「备份不含回放」（设置页开关接线用）：只带皮肤树
        let (no_replays, copied) = publish_backup(
            &parent,
            &user,
            "9.9.9",
            "2026-10-11T00:00:00.500Z",
            3,
            "",
            backup_trees(false),
            |staging| backup_copy_user_data_files(&BACKUP_USER_DATA_FILES, &user, staging),
        )
        .expect("发布不含回放的备份");
        assert_eq!(copied, vec!["matches.json".to_string()]);
        assert!(!no_replays.join("replays").exists());
        let (pre_clear, copied) = publish_backup(
            &parent,
            &user,
            "9.9.9",
            "2026-10-11T00:00:01.000Z",
            2,
            PRE_CLEAR_BACKUP_SUFFIX,
            &[],
            |staging| backup_copy_user_data_files(&PRE_CLEAR_BACKUP_FILES, &user, staging),
        )
        .expect("发布清除前备份");
        assert_eq!(copied, vec!["matches.json".to_string()]);
        assert!(!pre_clear.join("replays").exists());
    }

    /// 备份包只在 `userData/backups/` 下找：userData 根目录下的同名目录不列出，也不再让恢复起点退回 userData。
    #[test]
    fn only_the_backups_dir_is_scanned() {
        let dir = tempfile::tempdir().expect("临时目录");
        let user = dir.path().join("userData");
        let current = backups_dir(&user);
        fs::create_dir_all(user.join("hearthmate-backup-2026-09-19")).expect("根目录");
        assert!(discover_backup_dirs(&user).is_empty());
        assert_eq!(backup_restore_start_dir(&user), user, "还没有备份包");
        fs::create_dir_all(current.join("hearthmate-backup-2026-09-20")).expect("备份包");
        fs::create_dir_all(current.join("hearthmate-backup-2026-09-21")).expect("备份包");
        fs::create_dir_all(current.join("not-a-backup")).expect("干扰");
        assert_eq!(
            discover_backup_dirs(&user),
            vec![
                current.join("hearthmate-backup-2026-09-21"),
                current.join("hearthmate-backup-2026-09-20"),
            ]
        );
        assert_eq!(backup_restore_start_dir(&user), current);
    }
}
