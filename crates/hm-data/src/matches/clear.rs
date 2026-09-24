//! 「手动清除战绩」的纯逻辑（TS：`archive/electron-ts:src/main/matchesClear.ts`）。
//!
//! 破坏性动作原则（规格 §3.1）：**备份先于清空；备份失败即放弃，不碰 store**；
//! 结果里带上备份路径。F2-13 起 hm-app 先写一份标准备份包
//! `backups/hearthmate-backup-<stamp>-pre-clear/`（[`ClearMatchesResult::undo_backup`]），
//! 「从备份恢复」与清除成功 toast 的「撤销」都用它；IR2-I-06 起有包时它就是唯一的用户可见备份，
//! 不再在 userData 根目录另写 `matches.pre-clear-<ts>.json(.wal)`（见 [`run_clear_matches`]）。
//!
//! 与 [`super::store::MatchStore::clear_all`] 的分工：这里管「UI 层的顺序与结果形态」，
//! 那里管「磁盘上的事务」。两层都各自先备份——外层备份给用户看（`pre-clear`），
//! 内层备份给回滚用（`clear-restore`，成功后删掉）。
//!
//! # TS → Rust 对应表
//!
//! | TS | Rust |
//! | --- | --- |
//! | `MATCHES_FILE_NAME` | [`MATCHES_FILE_NAME`] |
//! | `clearMatchesBackupPaths` | [`clear_matches_backup_paths`] |
//! | `backupMatchesBeforeClear` | [`backup_matches_before_clear`] |
//! | `runClearMatches` | [`run_clear_matches`] |
//! | `runClearMatchesAfterFlush` | [`run_clear_matches_after_flush`] |
//! | `attachClearDiagnostics` | [`ClearMatchesResult::with_diagnostics`] |
//! | `ClearMatchesResult` | [`ClearMatchesResult`] |

use std::path::{Path, PathBuf};

use crate::fs::atomic::parent_dir;

/// 战绩快照文件名（TS `MATCHES_FILE_NAME`）。
pub const MATCHES_FILE_NAME: &str = "matches.json";
const MATCHES_WAL_SUFFIX: &str = ".wal";

/// 清除失败的原因（TS 里的 `error: 'cancel' | 'backup' | 'write' | 'flush'`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClearMatchesError {
    /// 备份失败——**store 完全没被调用**，磁盘一字未动。
    Backup,
    /// 备份已在，但 `clear_all` 抛错。
    Write,
    /// 清除前冲刷失败：尚未备份的内存队列不能丢弃。
    Flush,
}

/// 清除结果（TS `ClearMatchesResult`）。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearMatchesResult {
    /// 是否成功。
    pub ok: bool,
    /// 清掉的条数（失败恒 0）。
    pub cleared: i64,
    /// 失败原因（成功时缺省）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ClearMatchesError>,
    /// 主备份路径（`matches.pre-clear-<ts>.json`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup_path: Option<PathBuf>,
    /// 全部备份路径（含 WAL、归档、pending）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backups: Option<Vec<PathBuf>>,
    /// store 事务走到的步骤（供 UI 展示，规格 N07）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<String>>,
    /// 失败细节。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// 清除前自动写的标准备份包（`backups/hearthmate-backup-<stamp>-pre-clear`，F2-13）：
    /// 「从备份恢复」认得出，toast 的「撤销」就恢复它。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_backup: Option<PathBuf>,
}

impl ClearMatchesResult {
    /// 一个没有任何诊断信息的失败结果。调用方在 store 之外（比如线程池 join 失败）
    /// 判定失败时用它；store 内部的失败都会再走 [`Self::with_diagnostics`] 补上步骤与备份路径。
    #[must_use]
    pub fn failed(error: ClearMatchesError) -> Self {
        Self {
            ok: false,
            cleared: 0,
            error: Some(error),
            backup_path: None,
            backups: None,
            steps: None,
            detail: None,
            undo_backup: None,
        }
    }

    /// 把 store 事务步骤与全部备份路径附到结果上（TS `attachClearDiagnostics`，规格 N07）。
    ///
    /// 备份路径按「主备份 → 本结果已有 → 额外」去重合并，保序。
    #[must_use]
    pub fn with_diagnostics(
        mut self,
        steps: &[String],
        backups: &[PathBuf],
        detail: Option<&str>,
    ) -> Self {
        let mut merged: Vec<PathBuf> = Vec::new();
        let mut push = |p: &PathBuf| {
            if !merged.contains(p) {
                merged.push(p.clone());
            }
        };
        if let Some(main) = self.backup_path.clone() {
            push(&main);
        }
        for p in self.backups.clone().unwrap_or_default() {
            push(&p);
        }
        for p in backups {
            push(p);
        }
        if !steps.is_empty() {
            self.steps = Some(steps.to_vec());
        }
        if !merged.is_empty() {
            self.backups = Some(merged);
        }
        if let Some(detail) = detail.filter(|d| !d.is_empty()) {
            self.detail = Some(detail.to_string());
        }
        self
    }
}

/// 备份文件名（TS `clearMatchesBackupPaths`）：`matches.pre-clear-<ts>.json`
/// 与同名加 `.wal`，都与 `matches.json` 同目录。
#[must_use]
pub fn clear_matches_backup_paths(matches_file: &Path, now_ms: i64) -> (PathBuf, PathBuf) {
    let dir = parent_dir(matches_file);
    let json = dir.join(format!("matches.pre-clear-{now_ms}.json"));
    let mut wal = json.as_os_str().to_os_string();
    wal.push(MATCHES_WAL_SUFFIX);
    (json, PathBuf::from(wal))
}

/// 清空前备份（TS `backupMatchesBeforeClear`）。
///
/// `matches.json` 与 WAL 各自存在才复制（从未有战绩时两者都可缺）。
/// 返回实际写出的备份路径（主文件优先）。
///
/// # Errors
/// 任一复制失败即返回错误，调用方据此放弃清空。
pub fn backup_matches_before_clear(
    matches_file: &Path,
    now_ms: i64,
) -> Result<Vec<PathBuf>, std::io::Error> {
    let (json, wal_backup) = clear_matches_backup_paths(matches_file, now_ms);
    let mut wal_file = matches_file.as_os_str().to_os_string();
    wal_file.push(MATCHES_WAL_SUFFIX);
    let wal_file = PathBuf::from(wal_file);
    let mut copied = Vec::new();
    if matches_file.exists() {
        std::fs::copy(matches_file, &json)?;
        copied.push(json);
    }
    if wal_file.exists() {
        std::fs::copy(&wal_file, &wal_backup)?;
        copied.push(wal_backup);
    }
    Ok(copied)
}

/// 清除前冲刷的观察值（TS `PersistFlushView`）。
#[derive(Debug, Clone, Default)]
pub struct PersistFlushView {
    /// 整体是否成功。
    pub ok: bool,
    /// 待备份战绩没能落盘的原因；有值即阻断清除。
    pub spill_error: Option<String>,
    /// 品质档案是否成功——**纯 quality 失败不阻断**（与战绩队列无关）。
    pub quality_ok: bool,
}

/// 确认后、备份前：检查冲刷（TS `runClearMatchesAfterFlush`）。
///
/// spill 失败立即返回，不调用 `run_clear`。
pub fn run_clear_matches_after_flush<F, R>(flush: F, run_clear: R) -> ClearMatchesResult
where
    F: FnOnce() -> Result<PersistFlushView, String>,
    R: FnOnce() -> ClearMatchesResult,
{
    match flush() {
        Ok(persist) => {
            if let Some(detail) = persist.spill_error {
                let mut out = ClearMatchesResult::failed(ClearMatchesError::Flush);
                out.detail = Some(detail);
                return out;
            }
        }
        Err(detail) => {
            let mut out = ClearMatchesResult::failed(ClearMatchesError::Flush);
            out.detail = Some(detail);
            return out;
        }
    }
    run_clear()
}

/// 先备份、后清空的固定顺序（TS `runClearMatches`）。
///
/// - 备份出错 → `backup` 失败且 `clear_all` 未被调用；
/// - `clear_all` 出错 → `write` 失败，但备份已在。
///
/// `packaged_backup`：调用方已经写好的标准备份包（F2-13，`backups/*-pre-clear`，含快照 / WAL /
/// 归档 / 待重投，按 keep=3 修剪）。给了就**不再**在 userData 根目录另写
/// `matches.pre-clear-<ts>.json(.wal)`——IR2-I-06：那份旧式副本每次清除都写、永不修剪（MB 级的整份
/// 活动集随漫游配置越积越多），界面「备份：{path}」指的又是它、而不是「撤销」恢复的那个包；
/// 此时结果的 `backup_path` / `backups` 就是这个包。没给（无包的旧调用口径）仍按 TS 写旧式副本。
///
/// `on_cleared` 只在成功后调用（TS 的 `afterMatchesCleared`：先丢弃内存挂起队列、
/// 再抬 revision、清派生缓存、最后广播）。
pub fn run_clear_matches<C, A>(
    matches_file: &Path,
    now_ms: i64,
    packaged_backup: Option<&Path>,
    clear_all: C,
    on_cleared: A,
) -> ClearMatchesResult
where
    C: FnOnce() -> Result<i64, String>,
    A: FnOnce(),
{
    let copied = match packaged_backup {
        Some(package) => vec![package.to_path_buf()],
        None => match backup_matches_before_clear(matches_file, now_ms) {
            Ok(copied) => copied,
            Err(_) => return ClearMatchesResult::failed(ClearMatchesError::Backup),
        },
    };
    let backup_path = copied.first().cloned();
    match clear_all() {
        Err(_) => {
            let mut out = ClearMatchesResult::failed(ClearMatchesError::Write);
            out.backup_path = backup_path;
            if !copied.is_empty() {
                out.backups = Some(copied);
            }
            out
        }
        Ok(cleared) => {
            on_cleared();
            ClearMatchesResult {
                ok: true,
                cleared,
                error: None,
                backup_path,
                backups: (!copied.is_empty()).then_some(copied),
                steps: None,
                detail: None,
                undo_backup: None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn backup_paths_live_next_to_the_snapshot() {
        let (json, wal) = clear_matches_backup_paths(Path::new("/u/matches.json"), 7);
        assert_eq!(json, Path::new("/u/matches.pre-clear-7.json"));
        assert_eq!(wal, Path::new("/u/matches.pre-clear-7.json.wal"));
    }

    #[test]
    fn backup_skips_missing_files() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        std::fs::write(&file, b"[]").expect("写");
        let copied = backup_matches_before_clear(&file, 7).expect("备份");
        assert_eq!(copied.len(), 1, "没有 WAL 时只备份主文件");
        std::fs::write(dir.path().join("matches.json.wal"), b"").expect("写");
        let copied = backup_matches_before_clear(&file, 8).expect("备份");
        assert_eq!(copied.len(), 2);
    }

    #[test]
    fn clear_failure_keeps_backup_and_skips_callback() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        std::fs::write(&file, b"[]").expect("写");
        let called = Cell::new(false);
        let out = run_clear_matches(
            &file,
            7,
            None,
            || Err("boom".to_string()),
            || called.set(true),
        );
        assert!(!out.ok);
        assert_eq!(out.error, Some(ClearMatchesError::Write));
        assert!(out.backup_path.is_some(), "备份必须已在");
        assert!(!called.get(), "失败不得走收尾回调");
    }

    /// IR2-I-06：调用方已写标准备份包时不再在 userData 根目录另写旧式副本，
    /// 结果里的备份路径就是那个包（界面「备份：{path}」与「撤销」同一份）。
    #[test]
    fn packaged_clear_writes_no_legacy_root_copy() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        std::fs::write(&file, b"[]").expect("写");
        std::fs::write(dir.path().join("matches.json.wal"), b"").expect("写");
        let package = dir
            .path()
            .join("backups")
            .join("hearthmate-backup-x-pre-clear");
        let called = Cell::new(false);
        let out = run_clear_matches(&file, 7, Some(&package), || Ok(4), || called.set(true));
        assert!(out.ok);
        assert!(called.get());
        assert_eq!(out.backup_path.as_deref(), Some(package.as_path()));
        assert_eq!(out.backups, Some(vec![package.clone()]));
        let (json, wal) = clear_matches_backup_paths(&file, 7);
        assert!(!json.exists() && !wal.exists(), "不得再写旧式副本");
        // 写失败时同样指向包（备份已在）
        let out = run_clear_matches(&file, 8, Some(&package), || Err("boom".into()), || {});
        assert_eq!(out.error, Some(ClearMatchesError::Write));
        assert_eq!(out.backup_path.as_deref(), Some(package.as_path()));
        let (json, _) = clear_matches_backup_paths(&file, 8);
        assert!(!json.exists());
    }

    #[test]
    fn spill_failure_blocks_clear() {
        let called = Cell::new(false);
        let out = run_clear_matches_after_flush(
            || {
                Ok(PersistFlushView {
                    ok: false,
                    spill_error: Some("disk full".into()),
                    quality_ok: true,
                })
            },
            || {
                called.set(true);
                ClearMatchesResult::failed(ClearMatchesError::Backup)
            },
        );
        assert_eq!(out.error, Some(ClearMatchesError::Flush));
        assert_eq!(out.detail.as_deref(), Some("disk full"));
        assert!(!called.get());
    }

    #[test]
    fn quality_failure_alone_does_not_block() {
        let out = run_clear_matches_after_flush(
            || {
                Ok(PersistFlushView {
                    ok: false,
                    spill_error: None,
                    quality_ok: false,
                })
            },
            || ClearMatchesResult {
                ok: true,
                cleared: 3,
                error: None,
                backup_path: None,
                backups: None,
                steps: None,
                detail: None,
                undo_backup: None,
            },
        );
        assert!(out.ok, "品质档案与战绩队列无关，不应阻断清除");
    }

    #[test]
    fn diagnostics_merge_without_duplicates() {
        let main = PathBuf::from("/u/matches.pre-clear-7.json");
        let extra = PathBuf::from("/u/matches.archive.pre-clear-7.jsonl");
        let out = ClearMatchesResult {
            ok: true,
            cleared: 1,
            error: None,
            backup_path: Some(main.clone()),
            backups: Some(vec![main.clone()]),
            steps: None,
            detail: None,
            undo_backup: None,
        }
        .with_diagnostics(
            &["journal".to_string()],
            &[extra.clone(), main.clone()],
            None,
        );
        assert_eq!(out.backups, Some(vec![main, extra]));
        assert_eq!(out.steps, Some(vec!["journal".to_string()]));
    }
}
