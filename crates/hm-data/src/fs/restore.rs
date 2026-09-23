//! 「从备份恢复」的两段式换入（CR-44）。
//!
//! # 为什么不能直接覆盖
//!
//! 进程内的各个 store（战绩 / 竞技场 / 卡组库 / 设置…）都持有内存态，且会在退出 flush、
//! 设置变更、下一局落库时整份回写。恢复时直接把备份拷进 userData，下一次回写就会用内存里的
//! 旧态把刚恢复的文件盖掉。因此恢复拆成两段：
//!
//! 1. **暂存**（[`stage_restore`]，运行中的进程调用）：备份文件只拷进
//!    `userData/.restore-staging/`，再原子写标记 `userData/.restore-pending.json`；
//!    userData 本身一个字节都不动。随后应用重启——退出 flush 写的仍是旧目录，无害。
//! 2. **换入**（[`apply_pending_restore`]，下次启动、任何 store 打开之前调用）：
//!    逐个把原文件挪进 `.restore-rollback/`、把暂存文件改名进 userData。
//!
//! # 失败与中断都能回退
//!
//! - 换入中途任何一步失败（改名已带 10 / 40 / 160 ms 退避重试）：按逆序撤销（暂存文件挪回
//!   暂存目录、原文件挪回原位），userData 回到恢复前的样子；**暂存与标记保留**、记下次数与原因，
//!   下次启动再试，连续 [`RESTORE_MAX_ATTEMPTS`] 次失败才丢弃（B4-08：杀软占用一次就撤单，
//!   用户看到「即将重启以完成恢复」却还是旧数据）；
//! - 换入中途进程被杀：标记停在 `swapping` 阶段，下次启动先按同一套撤销规则回到换入前，
//!   再重新换入。撤销只依赖「文件在哪个目录」这一事实，不依赖内存状态：
//!   暂存目录里缺了某个文件 ⇔ 它已经被改名进 userData。
//! - 成功后原文件整体留在 `.restore-previous/`（只保留最近一次），误恢复还能手工找回。
//!
//! # 伴生文件
//!
//! `matches.json` / `decks.json` 各有一个 `.wal` 增量日志，开档时叠在快照上重放。
//! 备份里有快照却没有 WAL 时，userData 里现存的 WAL 属于**当前**数据，留着就会被重放进
//! 刚恢复的快照——所以一并挪进回滚目录（`displaced`）。
//!
//! 战绩归档同理（B4-04）：备份里有 `matches.json` 却没有 `matches.archive.jsonl`（旧备份 /
//! 当时还没滚动过）时，现存归档里的记录在备份快照里多半仍在活动集——留着就是同一局两份，
//! 之后每次滚动还会再归档一遍。归档索引 `matches.archive.index.json` 不进备份白名单，
//! 快照或归档被恢复时一律挪走（指纹是字节数，恢复后的归档碰巧同样大小就会命中旧索引）。

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::atomic::{write_json_atomic, AtomicWriteOptions};
use super::backup::{backup_copy_user_data_files, backup_join};
use super::FsError;

/// 暂存目录（相对 userData）。
pub const RESTORE_STAGING_DIR: &str = ".restore-staging";
/// 换入期间放原文件的目录（相对 userData）。
pub const RESTORE_ROLLBACK_DIR: &str = ".restore-rollback";
/// 最近一次成功换入前的原文件（相对 userData）。
pub const RESTORE_PREVIOUS_DIR: &str = ".restore-previous";
/// 待换入标记（相对 userData）。
pub const RESTORE_MARKER_FILE: &str = ".restore-pending.json";
/// 标记格式版本。
pub const RESTORE_MARKER_VERSION: u32 = 1;
/// 同一份暂存最多换入几次（失败即撤销、下次启动再试，到上限才丢弃，B4-08）。
pub const RESTORE_MAX_ATTEMPTS: u32 = 3;

/// 快照 → 备份里缺了就要挪走的伴生文件（WAL / 归档）。
const WAL_COMPANIONS: [(&str, &str); 3] = [
    ("matches.json", "matches.json.wal"),
    ("matches.json", "matches.archive.jsonl"),
    ("decks.json", "decks.json.wal"),
];

/// 归档索引（派生文件，不在备份白名单里）：快照或归档被恢复时一律挪走。
const ARCHIVE_INDEX_FILE: &str = "matches.archive.index.json";

/// 这次恢复要挪走哪些现存文件（标记里记「可能存在」的全部，换入时按现状挪）。
///
/// D-2：恢复了带版本的存储、备份里却没有版本文件（D-2 之前的备份）时，现存的
/// `store-versions.json` 描述的是**当前**正文的版本——留着它，恢复出来的旧正文就会顶着新版本号
/// 被跳过迁移。一并挪走，启动时按「缺文件即 v1」重新核对。
fn displaced_for(files: &[String]) -> Vec<String> {
    use super::store_versions::{STORE_VERSIONS_FILE, VERSIONED_STORES};
    let has = |name: &str| files.iter().any(|f| f == name);
    let mut out: Vec<String> = WAL_COMPANIONS
        .iter()
        .filter(|(base, companion)| has(base) && !has(companion))
        .map(|(_, companion)| (*companion).to_string())
        .collect();
    if has("matches.json") || has("matches.archive.jsonl") {
        out.push(ARCHIVE_INDEX_FILE.to_string());
    }
    let restores_versioned_store = VERSIONED_STORES
        .iter()
        .any(|spec| spec.files.iter().any(|f| has(f)));
    if restores_versioned_store && !has(STORE_VERSIONS_FILE) {
        out.push(STORE_VERSIONS_FILE.to_string());
    }
    out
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
    /// 格式版本（[`RESTORE_MARKER_VERSION`]）。
    pub v: u32,
    /// 阶段。
    pub phase: RestorePhase,
    /// 暂存目录里、要换进 userData 的文件名。
    pub files: Vec<String>,
    /// 只挪走不换入的现存文件（快照恢复了、备份里却没有的 WAL）。
    #[serde(default)]
    pub displaced: Vec<String>,
    /// 已失败的换入次数（B4-08；旧标记没有这个字段 = 0）。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub attempts: u32,
    /// 上一次换入失败的原因。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde 的 skip_serializing_if 签名
fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// [`apply_pending_restore`] 的结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreOutcome {
    /// 没有待换入的恢复。
    Nothing,
    /// 已换入。
    Applied {
        /// 换进 userData 的文件。
        files: Vec<String>,
        /// 实际挪走的旧 WAL。
        displaced: Vec<String>,
        /// 换入前的原文件放在哪。
        previous_dir: PathBuf,
    },
    /// 标记读不懂（版本不认识 / 损坏）：已丢弃标记与暂存，userData 未动。
    Discarded(String),
    /// 换入失败、已撤销到恢复前；暂存与标记保留，下次启动再试（B4-08）。
    Deferred {
        /// 连同这一次已失败几次。
        attempts: u32,
        /// 这一次失败的原因。
        error: String,
    },
    /// 连续失败到 [`RESTORE_MAX_ATTEMPTS`]：已撤销并丢弃标记与暂存（B4-08）。
    GaveUp {
        /// 最后一次失败的原因。
        error: String,
    },
}

fn staging_dir(user_data: &Path) -> PathBuf {
    user_data.join(RESTORE_STAGING_DIR)
}

fn rollback_dir(user_data: &Path) -> PathBuf {
    user_data.join(RESTORE_ROLLBACK_DIR)
}

fn marker_path(user_data: &Path) -> PathBuf {
    user_data.join(RESTORE_MARKER_FILE)
}

fn remove_dir_if_present(dir: &Path) -> Result<(), FsError> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(FsError::io("rmdir", dir, e)),
    }
}

fn remove_file_if_present(file: &Path) -> Result<(), FsError> {
    match fs::remove_file(file) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(FsError::io("unlink", file, e)),
    }
}

/// 带退避重试的改名（B4-08：杀软 / 索引器瞬时占用不该一次就撤单）。
fn rename(from: &Path, to: &Path) -> Result<(), FsError> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| FsError::io("mkdir", parent, e))?;
    }
    super::atomic::rename_with_retry(from, to).map_err(|e| FsError::io("rename", from, e))
}

/// 换入后清掉只读属性（B4-12）：从只读介质拷来的备份经 `fs::copy`（Windows 上是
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
        #[allow(clippy::permissions_set_readonly_false)] // Windows：只读是单个属性位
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

/// 第一段：把备份暂存进 `userData/.restore-staging/` 并写标记；**不动 userData 里的现有文件**。
///
/// 返回暂存了哪些文件；备份里一个白名单文件都没有时返回空列表且不留标记。
/// 已有的待换入恢复会被这一次替换（以最后一次用户操作为准）。
///
/// # Errors
/// 复制或写标记失败；失败时暂存目录与标记都已清掉（userData 未动）。
pub fn stage_restore(
    names: &[&str],
    backup_dir: &Path,
    user_data: &Path,
) -> Result<Vec<String>, FsError> {
    let staging = staging_dir(user_data);
    remove_file_if_present(&marker_path(user_data))?;
    remove_dir_if_present(&staging)?;
    let staged = (|| -> Result<Vec<String>, FsError> {
        let files = backup_copy_user_data_files(names, backup_dir, &staging)?;
        if files.is_empty() {
            return Ok(files);
        }
        let displaced = displaced_for(&files);
        write_marker(
            user_data,
            &RestoreMarker {
                v: RESTORE_MARKER_VERSION,
                phase: RestorePhase::Staged,
                files: files.clone(),
                displaced,
                attempts: 0,
                last_error: None,
            },
        )?;
        Ok(files)
    })();
    match staged {
        Ok(files) if !files.is_empty() => Ok(files),
        other => {
            let _ = remove_file_if_present(&marker_path(user_data));
            let _ = remove_dir_if_present(&staging);
            other
        }
    }
}

/// 撤销（部分）换入：回到「暂存目录齐全、userData 是原样」。只看文件在哪，可重复执行。
fn undo_swap(user_data: &Path, marker: &RestoreMarker) -> Result<(), FsError> {
    let staging = staging_dir(user_data);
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

/// 换入；返回实际挪走的旧 WAL（标记里列的是「可能存在」的全部伴生 WAL——暂存之后、
/// 重启之前内存里的旧 store 仍可能新建它们，所以标记不按暂存那一刻的现状裁剪）。
fn swap_in(user_data: &Path, marker: &RestoreMarker) -> Result<Vec<String>, FsError> {
    let staging = staging_dir(user_data);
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

/// 丢弃待换入的恢复（标记 + 暂存）；userData 不动。
fn discard(user_data: &Path) {
    let _ = remove_file_if_present(&marker_path(user_data));
    let _ = remove_dir_if_present(&staging_dir(user_data));
}

/// 第二段：启动时、**任何 store 打开之前**把暂存的备份换进 userData。
///
/// 没有标记 → [`RestoreOutcome::Nothing`]；标记读不懂 → 丢弃并 [`RestoreOutcome::Discarded`]。
///
/// 换入失败但撤销成功：[`RestoreOutcome::Deferred`]（标记与暂存保留，下次启动再试），
/// 到 [`RESTORE_MAX_ATTEMPTS`] 次时 [`RestoreOutcome::GaveUp`]（丢弃）。
///
/// # Errors
/// 撤销本身也失败（错误里带换入那一步的原因），残留文件留在 `.restore-rollback/`、标记停在
/// `swapping`，下次启动先按同一套规则撤销；或读标记 / 写标记失败。
pub fn apply_pending_restore(user_data: &Path) -> Result<RestoreOutcome, FsError> {
    let marker_file = marker_path(user_data);
    let bytes = match fs::read(&marker_file) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(RestoreOutcome::Nothing),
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
    remove_dir_if_present(&rollback)?;
    let swapping = RestoreMarker {
        phase: RestorePhase::Swapping,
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
            let _ = remove_dir_if_present(&rollback);
            let attempts = marker.attempts + 1;
            let error = e.to_string();
            if attempts >= RESTORE_MAX_ATTEMPTS {
                discard(user_data);
                return Ok(RestoreOutcome::GaveUp { error });
            }
            let retry = RestoreMarker {
                phase: RestorePhase::Staged,
                attempts,
                last_error: Some(error.clone()),
                ..marker
            };
            if let Err(write_error) = write_marker(user_data, &retry) {
                tracing::warn!("[restore] 记录换入失败次数失败：{write_error}");
            }
            return Ok(RestoreOutcome::Deferred { attempts, error });
        }
    };
    let previous = user_data.join(RESTORE_PREVIOUS_DIR);
    // 标记先删：此后再中断也只是回滚目录没挪成 previous，数据已经是恢复后的样子
    remove_file_if_present(&marker_file)?;
    let _ = remove_dir_if_present(&staging_dir(user_data));
    let _ = remove_dir_if_present(&previous);
    let previous_dir = if fs::rename(&rollback, &previous).is_ok() {
        previous
    } else {
        rollback
    };
    Ok(RestoreOutcome::Applied {
        files: marker.files,
        displaced,
        previous_dir,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, text: &str) {
        fs::create_dir_all(dir).expect("mkdir");
        fs::write(dir.join(name), text).expect("write");
    }

    fn read(dir: &Path, name: &str) -> Option<String> {
        fs::read_to_string(dir.join(name)).ok()
    }

    const NAMES: [&str; 4] = [
        "matches.json",
        "matches.json.wal",
        "decks.json",
        "settings.json",
    ];

    /// 当前数据：战绩快照 + WAL + 设置；备份：战绩快照（无 WAL）+ 卡组库。
    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let root = tempfile::tempdir().expect("临时目录");
        let ud = root.path().join("userData");
        let bk = root.path().join("backup");
        write(&ud, "matches.json", "old-matches");
        write(&ud, "matches.json.wal", "old-wal");
        write(&ud, "settings.json", "old-settings");
        write(&bk, "matches.json", "new-matches");
        write(&bk, "decks.json", "new-decks");
        (root, ud, bk)
    }

    /// 暂存阶段一个字节都不动 userData（CR-44：运行中的 store 回写不会盖掉恢复结果）。
    #[test]
    fn staging_leaves_user_data_untouched() {
        let (_root, ud, bk) = fixture();
        let staged = stage_restore(&NAMES, &bk, &ud).expect("暂存");
        assert_eq!(staged, vec!["matches.json", "decks.json"]);
        assert_eq!(read(&ud, "matches.json").as_deref(), Some("old-matches"));
        assert_eq!(read(&ud, "matches.json.wal").as_deref(), Some("old-wal"));
        assert!(read(&ud, "decks.json").is_none());
        assert!(ud.join(RESTORE_MARKER_FILE).is_file(), "要留标记");
        assert_eq!(
            read(&ud.join(RESTORE_STAGING_DIR), "matches.json").as_deref(),
            Some("new-matches")
        );
    }

    /// 备份里一个白名单文件都没有：不留标记、不留暂存。
    #[test]
    fn empty_backup_stages_nothing() {
        let (root, ud, _bk) = fixture();
        let empty = root.path().join("empty");
        fs::create_dir_all(&empty).expect("mkdir");
        assert!(stage_restore(&NAMES, &empty, &ud).expect("暂存").is_empty());
        assert!(!ud.join(RESTORE_MARKER_FILE).exists());
        assert!(!ud.join(RESTORE_STAGING_DIR).exists());
    }

    /// 下次启动换入：新文件就位、旧 WAL 挪走、原文件留在 `.restore-previous`，标记与暂存清掉。
    #[test]
    fn apply_swaps_in_and_keeps_previous() {
        let (_root, ud, bk) = fixture();
        stage_restore(&NAMES, &bk, &ud).expect("暂存");
        let out = apply_pending_restore(&ud).expect("换入");
        let RestoreOutcome::Applied {
            files,
            displaced,
            previous_dir,
        } = out
        else {
            panic!("应已换入：{out:?}");
        };
        assert_eq!(files, vec!["matches.json", "decks.json"]);
        assert_eq!(displaced, vec!["matches.json.wal"]);
        assert_eq!(read(&ud, "matches.json").as_deref(), Some("new-matches"));
        assert_eq!(read(&ud, "decks.json").as_deref(), Some("new-decks"));
        assert!(
            read(&ud, "matches.json.wal").is_none(),
            "旧 WAL 不得叠进恢复后的快照"
        );
        assert_eq!(read(&ud, "settings.json").as_deref(), Some("old-settings"));
        assert_eq!(previous_dir, ud.join(RESTORE_PREVIOUS_DIR));
        assert_eq!(
            read(&previous_dir, "matches.json").as_deref(),
            Some("old-matches")
        );
        assert_eq!(
            read(&previous_dir, "matches.json.wal").as_deref(),
            Some("old-wal")
        );
        assert!(!ud.join(RESTORE_MARKER_FILE).exists());
        assert!(!ud.join(RESTORE_STAGING_DIR).exists());
        assert!(!ud.join(RESTORE_ROLLBACK_DIR).exists());
        // 再启动一次：什么也不做
        assert_eq!(
            apply_pending_restore(&ud).expect("二次"),
            RestoreOutcome::Nothing
        );
    }

    /// 换入中途失败：撤销到恢复前；标记保留到下次启动再试（B4-08），回滚目录清掉。
    #[test]
    fn failed_swap_rolls_back_to_the_original() {
        let (_root, ud, bk) = fixture();
        stage_restore(&NAMES, &bk, &ud).expect("暂存");
        // 让第二个文件的暂存副本凭空消失 → 改名失败
        fs::remove_file(ud.join(RESTORE_STAGING_DIR).join("decks.json")).expect("删暂存");
        assert!(
            matches!(
                apply_pending_restore(&ud).expect("撤销成功"),
                RestoreOutcome::Deferred { .. }
            ),
            "换入应失败并延期"
        );
        assert_eq!(
            read(&ud, "matches.json").as_deref(),
            Some("old-matches"),
            "已换入的要撤回"
        );
        assert_eq!(read(&ud, "matches.json.wal").as_deref(), Some("old-wal"));
        assert!(read(&ud, "decks.json").is_none());
        assert!(!ud.join(RESTORE_ROLLBACK_DIR).exists());
    }

    /// 上次换入被杀在半路（第一个文件已换、标记停在 swapping）：先撤销再从头换，结果与一次成功相同。
    #[test]
    fn interrupted_swap_resumes_cleanly() {
        let (_root, ud, bk) = fixture();
        stage_restore(&NAMES, &bk, &ud).expect("暂存");
        let rb = ud.join(RESTORE_ROLLBACK_DIR);
        fs::create_dir_all(&rb).expect("mkdir");
        fs::rename(ud.join("matches.json"), rb.join("matches.json")).expect("挪原件");
        fs::rename(
            ud.join(RESTORE_STAGING_DIR).join("matches.json"),
            ud.join("matches.json"),
        )
        .expect("换入第一个");
        let marker: RestoreMarker =
            serde_json::from_slice(&fs::read(ud.join(RESTORE_MARKER_FILE)).expect("读标记"))
                .expect("解析标记");
        write_marker(
            &ud,
            &RestoreMarker {
                phase: RestorePhase::Swapping,
                ..marker
            },
        )
        .expect("改阶段");
        assert!(matches!(
            apply_pending_restore(&ud).expect("续换"),
            RestoreOutcome::Applied { .. }
        ));
        assert_eq!(read(&ud, "matches.json").as_deref(), Some("new-matches"));
        assert_eq!(read(&ud, "decks.json").as_deref(), Some("new-decks"));
        assert!(read(&ud, "matches.json.wal").is_none());
        let prev = ud.join(RESTORE_PREVIOUS_DIR);
        assert_eq!(read(&prev, "matches.json").as_deref(), Some("old-matches"));
    }

    /// B4-08（= A2-07）：换入时某个文件被瞬时占用（杀软扫描 / 索引器）——旧实现撤销后连标记带暂存
    /// 一起丢掉，用户看到「即将重启以完成恢复」却还是旧数据。现在撤销后**保留**暂存与标记（记下次数与
    /// 原因），下次启动再试；故障消失即换入成功。
    #[cfg(unix)]
    #[test]
    fn transient_swap_failure_keeps_staging_and_retries_next_start() {
        use std::os::unix::fs::PermissionsExt;
        let (_root, ud, bk) = fixture();
        stage_restore(&NAMES, &bk, &ud).expect("暂存");
        let staging = ud.join(RESTORE_STAGING_DIR);
        // 暂存目录只读：从里面改名出去必失败（EACCES，可重试的那一类）
        fs::set_permissions(&staging, fs::Permissions::from_mode(0o500)).expect("chmod");
        if fs::rename(staging.join("decks.json"), staging.join("probe")).is_ok() {
            fs::rename(staging.join("probe"), staging.join("decks.json")).expect("还原");
            fs::set_permissions(&staging, fs::Permissions::from_mode(0o755)).expect("chmod");
            return; // root：权限挡不住改名
        }
        let out = apply_pending_restore(&ud);
        fs::set_permissions(&staging, fs::Permissions::from_mode(0o755)).expect("chmod");
        let RestoreOutcome::Deferred { attempts, error } = out.expect("撤销成功不算 Err")
        else {
            panic!("应当延到下次启动再试");
        };
        assert_eq!(attempts, 1);
        assert!(!error.is_empty());
        assert_eq!(
            read(&ud, "matches.json").as_deref(),
            Some("old-matches"),
            "已撤销"
        );
        assert!(ud.join(RESTORE_MARKER_FILE).is_file(), "标记保留");
        assert_eq!(
            read(&staging, "matches.json").as_deref(),
            Some("new-matches"),
            "暂存保留"
        );
        // 下次启动：故障已消失
        assert!(matches!(
            apply_pending_restore(&ud).expect("重试"),
            RestoreOutcome::Applied { .. }
        ));
        assert_eq!(read(&ud, "matches.json").as_deref(), Some("new-matches"));
        assert_eq!(read(&ud, "decks.json").as_deref(), Some("new-decks"));
    }

    /// B4-08：同一份暂存连续失败到上限才放弃（丢弃标记与暂存，userData 保持原样）。
    #[test]
    fn swap_gives_up_after_max_attempts() {
        let (_root, ud, bk) = fixture();
        stage_restore(&NAMES, &bk, &ud).expect("暂存");
        // 暂存副本凭空消失：每次都失败（永久故障）
        fs::remove_file(ud.join(RESTORE_STAGING_DIR).join("decks.json")).expect("删暂存");
        for n in 1..RESTORE_MAX_ATTEMPTS {
            assert!(
                matches!(
                    apply_pending_restore(&ud).expect("撤销成功"),
                    RestoreOutcome::Deferred { attempts, .. } if attempts == n
                ),
                "第 {n} 次失败应延期"
            );
        }
        assert!(matches!(
            apply_pending_restore(&ud).expect("撤销成功"),
            RestoreOutcome::GaveUp { .. }
        ));
        assert_eq!(read(&ud, "matches.json").as_deref(), Some("old-matches"));
        assert!(!ud.join(RESTORE_MARKER_FILE).exists(), "放弃后丢弃标记");
        assert!(!ud.join(RESTORE_STAGING_DIR).exists());
        assert_eq!(
            apply_pending_restore(&ud).expect("三次"),
            RestoreOutcome::Nothing
        );
    }

    /// B4-12：从只读介质拷来的备份带着只读属性，换入后这个存储就永久写不进。
    /// 换入后清掉只读（Unix 上补回属主写位）。
    #[cfg(unix)]
    #[test]
    fn swapped_in_files_are_writable() {
        use std::os::unix::fs::PermissionsExt;
        let (_root, ud, bk) = fixture();
        fs::set_permissions(bk.join("matches.json"), fs::Permissions::from_mode(0o444))
            .expect("chmod");
        stage_restore(&NAMES, &bk, &ud).expect("暂存");
        apply_pending_restore(&ud).expect("换入");
        let mode = fs::metadata(ud.join("matches.json"))
            .expect("stat")
            .permissions()
            .mode();
        assert_ne!(mode & 0o200, 0, "换入后属主可写（mode {mode:o}）");
    }

    /// D-2：恢复一份 D-2 之前（不带 `store-versions.json`）的备份时，现存的版本文件属于当前正文，
    /// 必须一并挪走——否则旧正文顶着新版本号跳过迁移。备份带着版本文件时照常换入。
    #[test]
    fn restoring_an_unversioned_backup_displaces_the_versions_file() {
        let (_root, ud, bk) = fixture();
        write(&ud, "store-versions.json", r#"{"matches":2}"#);
        let names = [
            "matches.json",
            "matches.json.wal",
            "decks.json",
            "settings.json",
            "store-versions.json",
        ];
        stage_restore(&names, &bk, &ud).expect("暂存");
        let RestoreOutcome::Applied { displaced, .. } = apply_pending_restore(&ud).expect("换入")
        else {
            panic!("应已换入");
        };
        assert!(
            displaced.iter().any(|d| d == "store-versions.json"),
            "现存版本文件要挪走：{displaced:?}"
        );
        assert!(read(&ud, "store-versions.json").is_none());
        assert_eq!(
            read(&ud.join(RESTORE_PREVIOUS_DIR), "store-versions.json").as_deref(),
            Some(r#"{"matches":2}"#),
            "挪走的留在 .restore-previous"
        );

        // 备份自带版本文件：随正文一起换入，不挪走
        let (_root2, ud2, bk2) = fixture();
        write(&ud2, "store-versions.json", r#"{"matches":2}"#);
        write(&bk2, "store-versions.json", r#"{"matches":1}"#);
        stage_restore(&names, &bk2, &ud2).expect("暂存");
        apply_pending_restore(&ud2).expect("换入");
        assert_eq!(
            read(&ud2, "store-versions.json").as_deref(),
            Some(r#"{"matches":1}"#)
        );
    }

    /// 标记损坏：丢弃，不动 userData。
    #[test]
    fn corrupt_marker_is_discarded() {
        let (_root, ud, bk) = fixture();
        stage_restore(&NAMES, &bk, &ud).expect("暂存");
        fs::write(ud.join(RESTORE_MARKER_FILE), "{not json").expect("写坏");
        assert!(matches!(
            apply_pending_restore(&ud).expect("丢弃"),
            RestoreOutcome::Discarded(_)
        ));
        assert_eq!(read(&ud, "matches.json").as_deref(), Some("old-matches"));
        assert!(!ud.join(RESTORE_STAGING_DIR).exists());
    }
}
