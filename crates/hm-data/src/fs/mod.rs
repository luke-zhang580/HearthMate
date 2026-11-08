//! 原子写 + 安全读 + `.corrupt-<ts>` 备份口径 + 备份/恢复白名单（TS `archive/electron-ts:src/main/fsSafe.ts`）。
//!
//! 六个子模块各管一段：
//!
//! | 子模块 | 管什么 | TS 对应 |
//! | --- | --- | --- |
//! | [`atomic`] | 原子写、fsync 档位、rename 退避、临时文件清理、带重试的读 | `writeFileAtomic*` / `cleanupStaleTempFiles` / `readTextFileWithRetry` |
//! | [`safe_json`] | 安全读 JSON、损坏三态、`.corrupt-<ts>` 备份与轮转 | `readJson*Safe` / `backupCorrupt` / `copyCorrupt` / `pruneCorruptBackups` |
//! | [`backup`] | 备份包白名单、清单、目录名、恢复入口 | `BACKUP_USER_DATA_FILES` / `backup*` / `restoreUserDataFiles` / `listCorruptBackups` |
//! | [`backup_quota`] | 备份包清点、占用上限自动清理、按名删除（用户 10-11 裁定：默认 2 GB、手动包不自动删） | — |
//! | [`backup_verify`] | 恢复前校验备份包：清单摘要 + 正文（审阅 A01） | —（Electron 版不校验） |
//! | [`restore`] | 恢复备份的两段式换入：暂存 + 标记，下次启动 store 打开前原子换入（CR-44） | —（Electron 版直接覆盖） |

pub mod atomic;
pub mod backup;
pub mod backup_quota;
pub mod backup_verify;
pub mod restore;
pub mod safe_json;

use std::io;
use std::path::{Path, PathBuf};

pub use atomic::{
    cleanup_stale_temp_files, is_not_found_error, read_bytes_with_retry, read_text_file_with_retry,
    removal_logged, remove_file_logged, remove_file_with_retry, rename_with_retry,
    split_jsonl_lines, to_json_bytes, write_file_atomic, write_json_atomic, AtomicWriteOptions,
    LossyText, StaleTempOptions, STALE_TEMP_MAX_AGE_MS,
};
pub use backup_quota::{
    backup_usage, delete_backup_packages, enforce_backup_quota, list_backup_packages, BackupKind,
    BackupPackage, QuotaReport, DEFAULT_BACKUP_QUOTA_BYTES,
};
pub use safe_json::{
    backup_corrupt, copy_corrupt, copy_exclusive, prune_corrupt_backups, read_json_array_safe,
    read_json_object_safe, ArrayReadOptions, JsonCorruptInfo, JsonCorruptKind, SafeRead,
    CORRUPT_BACKUP_KEEP,
};

/// 有损读（非法 UTF-8）记 issue 时的 `detail`（CR-31）；状态页据此提示「文件编码不是 UTF-8」。
pub const INVALID_UTF8_DETAIL: &str = "invalid-utf8";

/// 文件层错误。运行期路径一律返回它，不 `unwrap`。
#[derive(Debug, thiserror::Error)]
pub enum FsError {
    /// 底层 I/O 失败；`op` 是动作名（mkdir / create / write / fsync / rename / copy…）。
    #[error("{op} {path} 失败：{source}")]
    Io {
        /// 失败的动作。
        op: &'static str,
        /// 涉及的路径。
        path: PathBuf,
        /// 原始 I/O 错误。
        #[source]
        source: io::Error,
    },
    /// JSON 序列化失败（写路径）。
    #[error("JSON 序列化失败：{0}")]
    Json(#[source] serde_json::Error),
    /// 路径不含文件名（`/` 之类），无法派生临时文件名。
    #[error("路径缺少文件名：{path}")]
    InvalidPath {
        /// 出问题的路径。
        path: PathBuf,
    },
    /// 备份包没通过恢复前校验（审阅 A01）：损坏 / 不完整 / 与清单不配套。
    /// 只防损坏与不配套，不是来源认证（见 [`backup_verify`] 模块头）。
    #[error("备份校验未通过：{0}")]
    BackupInvalid(backup_verify::BackupDefect),
    /// 按名删除备份包（[`backup_quota::delete_backup_packages`]）时名字被拒：为空、含路径分隔符 / `..`、
    /// 或不在当下的备份清单里。整批校验先行，被拒时一个包都没删。
    #[error("拒绝删除备份包 {name:?}：{reason}")]
    BackupNameRejected {
        /// 被拒的名字。
        name: String,
        /// 拒绝原因。
        reason: &'static str,
    },
    /// 用户目录下的相对路径越界（`..` / 绝对路径 / 逃出根）。
    #[error("路径越出 userData：{rel}")]
    EscapesUserData {
        /// 被拒绝的相对路径。
        rel: String,
    },
}

impl FsError {
    pub(crate) fn io(op: &'static str, path: &Path, source: io::Error) -> Self {
        Self::Io {
            op,
            path: path.to_path_buf(),
            source,
        }
    }

    pub(crate) fn json(source: serde_json::Error) -> Self {
        Self::Json(source)
    }

    /// 界面上的一次失败：类别只有 `Io` 看得出（按原始 I/O 错误判），其余变体判不出；原文只进悬停提示与日志。
    #[must_use]
    pub fn host_error(&self) -> hm_core::types::HostErrorVM {
        let kind = match self {
            Self::Io { source, .. } => hm_core::err_kind::of_io(source),
            _ => hm_core::err_kind::ErrKind::Other,
        };
        hm_core::types::HostErrorVM {
            kind,
            detail: self.to_string(),
        }
    }

    /// 转回 `io::Error`：`Io` 变体保留原始 `kind()`（调用方据此出 `EACCES` / `EBUSY` 等码），
    /// 其余变体按 `Other` 包一层。
    #[must_use]
    pub fn into_io(self) -> io::Error {
        match self {
            Self::Io { source, .. } => source,
            other => io::Error::other(other),
        }
    }
}
