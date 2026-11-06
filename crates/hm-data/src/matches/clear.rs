//! 「手动清除战绩」的纯逻辑（TS：`archive/electron-ts:src/main/matchesClear.ts`）。
//!
//! 破坏性动作原则（规格 §3.1）：**备份先于清空；备份失败即放弃，不碰 store**；
//! 结果里带上备份路径。清除前由 [`super::service::MatchService::clear`] 先写一份标准备份包
//! `backups/hearthmate-backup-<stamp>-pre-clear/`（[`ClearMatchesResult::undo_backup`]），
//! 「从备份恢复」与清除成功 toast 的「撤销」都用它；它是唯一的用户可见备份。
//!
//! 与 [`super::store::MatchStore::clear_all`] 的分工：这里管「UI 层的顺序与结果形态」，
//! 那里管「磁盘上的事务」。两层都各自先备份——外层备份给用户看（`pre-clear` 包），
//! 内层备份给回滚用（`clear-restore`，成功后删掉）。
//!
//! # TS → Rust 对应表
//!
//! | TS | Rust |
//! | --- | --- |
//! | `MATCHES_FILE_NAME` | [`MATCHES_FILE_NAME`] |
//! | `runClearMatches` | [`run_clear_matches`] |
//! | `attachClearDiagnostics` | [`ClearMatchesResult::with_diagnostics`] |
//! | `ClearMatchesResult` | [`ClearMatchesResult`] |

use std::path::{Path, PathBuf};

/// 战绩快照文件名（TS `MATCHES_FILE_NAME`）。
pub const MATCHES_FILE_NAME: &str = "matches.json";
/// 战绩 WAL 的文件名后缀：快照路径后面直接接上它。
pub(crate) const MATCHES_WAL_SUFFIX: &str = ".wal";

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
    /// 主备份路径：清除前写的标准备份包目录。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup_path: Option<PathBuf>,
    /// 全部备份路径（同上，只有那个包）。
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
    /// 判定失败时用它；store 内部的失败都会再走 [`Self::with_diagnostics`] 补上步骤与失败细节。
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

    /// 把 store 事务步骤与失败细节附到结果上（TS `attachClearDiagnostics`，规格 N07）。
    #[must_use]
    pub fn with_diagnostics(mut self, steps: &[String], detail: Option<&str>) -> Self {
        if !steps.is_empty() {
            self.steps = Some(steps.to_vec());
        }
        if let Some(detail) = detail.filter(|d| !d.is_empty()) {
            self.detail = Some(detail.to_string());
        }
        self
    }
}

/// 先备份、后清空的固定顺序（TS `runClearMatches`）。
///
/// `package`：调用方已经写好的标准备份包（F2-13，`backups/*-pre-clear`，含快照 / WAL / 归档 / 待重投，
/// 按 keep=3 修剪）；结果的 `backup_path` / `backups` 就是它，`clear_all` 出错时备份同样已在。
pub fn run_clear_matches<C>(package: &Path, clear_all: C) -> ClearMatchesResult
where
    C: FnOnce() -> Result<i64, String>,
{
    let (ok, cleared, error) = match clear_all() {
        Ok(cleared) => (true, cleared, None),
        Err(_) => (false, 0, Some(ClearMatchesError::Write)),
    };
    ClearMatchesResult {
        ok,
        cleared,
        error,
        backup_path: Some(package.to_path_buf()),
        backups: Some(vec![package.to_path_buf()]),
        steps: None,
        detail: None,
        undo_backup: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(dir: &Path) -> PathBuf {
        dir.join("backups").join("hearthmate-backup-x-pre-clear")
    }

    /// TD-E-121：清除不在 userData 根目录另写 `matches.pre-clear-*`——唯一的用户可见备份是调用方先写的
    /// 标准包，结果里的备份路径就是它（界面「备份：{path}」与「撤销」同一份）。
    #[test]
    fn clear_never_writes_legacy_root_copies() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(dir.path().join(MATCHES_FILE_NAME), b"[]").expect("写");
        std::fs::write(dir.path().join("matches.json.wal"), b"").expect("写");
        let package = package(dir.path());
        let out = run_clear_matches(&package, || Ok(4));
        assert!(out.ok);
        assert_eq!(out.cleared, 4);
        assert_eq!(out.backup_path.as_deref(), Some(package.as_path()));
        assert_eq!(out.backups, Some(vec![package.clone()]));
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .expect("readdir")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert!(
            names.iter().all(|n| !n.contains("pre-clear")),
            "不得再写旧式副本：{names:?}"
        );
    }

    #[test]
    fn clear_failure_keeps_backup_path() {
        let dir = tempfile::tempdir().expect("临时目录");
        let package = package(dir.path());
        let out = run_clear_matches(&package, || Err("boom".to_string()));
        assert!(!out.ok);
        assert_eq!(out.cleared, 0);
        assert_eq!(out.error, Some(ClearMatchesError::Write));
        assert_eq!(
            out.backup_path.as_deref(),
            Some(package.as_path()),
            "备份必须已在"
        );
        assert_eq!(out.backups, Some(vec![package]));
    }

    #[test]
    fn diagnostics_attach_steps_and_detail() {
        let package = PathBuf::from("/u/backups/hearthmate-backup-x-pre-clear");
        let out = run_clear_matches(&package, || Ok(1)).with_diagnostics(&[], Some(""));
        assert_eq!((out.steps.as_ref(), out.detail.as_ref()), (None, None));
        let out = out.with_diagnostics(&["journal".to_string()], Some("disk full"));
        assert_eq!(out.steps, Some(vec!["journal".to_string()]));
        assert_eq!(out.detail.as_deref(), Some("disk full"));
        assert_eq!(out.backups, Some(vec![package]), "备份路径不变");
    }
}
