//! 数据管理命令的回包：备份、备份占用与删除、恢复（选项、预览、结果）与诊断包导出。

use super::*;

ipc_contract! {
    /// `backup-data` 的回包：成功 `{ ok: true, copied, path }`（超限 / 自动清理过时追加 `overCap` / `pruned`，整树里有
    /// 没跟随的链接时追加 `skippedLinks`）；失败 `{ ok: false, copied: [], error: "write" }`。越权是不带 `copied` 的
    /// `{ ok: false, error: "forbidden" }`，走 [`IpcReply::Failed`]。
    pub struct BackupDataReply {
        pub ok: bool,
        /// 进包的文件（白名单顺序）；失败恒为空数组
        pub copied: Vec<String>,
        /// 发布后的备份包目录（只在成功时出现）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub path: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
        /// 备份占用上限（用户 2026-10-11 裁定）：自动清理较旧的自动备份之后仍超过 `backupQuotaGb`（只剩手动备份 /
        /// 每类最新一份）。渲染层据此弹窗请用户勾选删除；缺省 `false`，为 `false` 时不写出（线上字节与旧版相同）
        #[serde(default, skip_serializing_if = "is_false")]
        pub over_cap: bool,
        /// 本次备份后被自动清理掉的自动备份个数（手动备份从不自动删）；缺省 0，为 0 时不写出
        #[serde(default, skip_serializing_if = "is_zero_u32")]
        pub pruned: u32,
        /// 整树（皮肤 / 回放）里没跟随、因而没进包的符号链接与目录联接，POSIX 相对路径（同备份清单的
        /// `skippedLinks`）。渲染层在「备份完成」里提一句；没有时不写出
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub skipped_links: Vec<String>,
    }
}

// `skip_serializing_if` 的谓词：serde 要求接引用（`trivially_copy_pass_by_ref` 属 pedantic，工作区未开）。
// 未超限、未清理时不写出默认值字段。
pub(super) fn is_false(v: &bool) -> bool {
    !*v
}

pub(super) fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

impl BackupDataReply {
    /// `{ ok: true, copied, path }`
    #[must_use]
    pub fn published(path: String, copied: Vec<String>) -> Self {
        Self {
            ok: true,
            copied,
            path: Some(path),
            error: None,
            over_cap: false,
            pruned: 0,
            skipped_links: Vec::new(),
        }
    }

    /// 附上备份后自动清理的结论（[`Self::over_cap`] / [`Self::pruned`]）。
    #[must_use]
    pub fn with_quota(mut self, over_cap: bool, pruned: u32) -> Self {
        self.over_cap = over_cap;
        self.pruned = pruned;
        self
    }

    /// 附上整树里没跟随的链接（[`Self::skipped_links`]）。
    #[must_use]
    pub fn with_skipped_links(mut self, skipped_links: Vec<String>) -> Self {
        self.skipped_links = skipped_links;
        self
    }

    /// `{ ok: false, copied: [], error: <error_code> }`
    #[must_use]
    pub fn failed(error_code: IpcErrorCode) -> Self {
        Self {
            ok: false,
            copied: Vec::new(),
            path: None,
            error: Some(error_code.into()),
            over_cap: false,
            pruned: 0,
            skipped_links: Vec::new(),
        }
    }
}

ipc_contract! {
    /// 一个备份包（`get-backup-usage` / `delete-backups` 的清单行，用户 2026-10-11 裁定的备份占用上限）。
    pub struct BackupPackageInfo {
        /// 包目录名（`delete-backups` 按它删；宿主只认 `backups/` 下的包名，路径穿越由 hm-data 拒绝）
        pub name: String,
        /// `manual`（手动备份，从不自动删）/ `preClear` / `preRestore` / `restorePrevious` / `restoreRollback` /
        /// `preRejudge`（重判旧战绩对手原型前写的）；`manual` 以外都是自动包，超出占用上限时按配额清理（每类留最新一份）
        pub kind: String,
        /// 包占用字节（整棵目录树）
        pub bytes: u64,
        /// 创建时间，UTC ISO 8601 毫秒形（`YYYY-MM-DDTHH:MM:SS.mmmZ`；hm-data 依次取 manifest → 目录名时间戳 → mtime）
        pub created_at: String,
    }
}

ipc_contract! {
    /// 备份占用统计（`get-backup-usage` 的数据部分，`delete-backups` 回包的 `usage`）。`capBytes == 0` = 不限。
    pub struct BackupUsage {
        pub total_bytes: u64,
        pub cap_bytes: u64,
        pub over_cap: bool,
        /// 新的在前
        pub packages: Vec<BackupPackageInfo>,
    }
}

ipc_contract! {
    /// `get-backup-usage` 的回包（只限主窗）：`{ ok: true, error: null, totalBytes, capBytes, overCap, packages }`。
    /// 越权走 [`IpcReply::Failed`]。
    pub struct BackupUsageReply {
        pub ok: bool,
        pub error: Option<String>,
        #[serde(flatten)]
        pub usage: BackupUsage,
    }
}

impl BackupUsageReply {
    /// `{ ok: true, error: null, ...usage }`
    #[must_use]
    pub fn ok(usage: BackupUsage) -> Self {
        Self {
            ok: true,
            error: None,
            usage,
        }
    }
}

ipc_contract! {
    /// `delete-backups` 的回包（只限主窗，入参 `{ names: string[] }`）：成功
    /// `{ ok: true, error: null, deleted, usage }`（删完重新统计；个别包 I/O 失败时跳过，`deleted` 只含删成的，
    /// 渲染层用请求名单减 `deleted` 得失败项）；入参不是字符串数组回 `{ ok: false, error: "invalid" }`；任一包名被
    /// hm-data 拒绝（空 / 含 `/` `\` `..` / 不在当下清单，此时一个都没删）回 `{ ok: false, error: "invalid", reason }`；
    /// 其余 hm-data 报错回 `{ ok: false, error: "write", reason }`（短因口径同 [`RestoreDataReply::reason`]）。
    pub struct DeleteBackupsReply {
        pub ok: bool,
        pub error: Option<String>,
        /// 实际删掉的包名（只在成功时出现）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub deleted: Option<Vec<String>>,
        /// 删除后的占用统计（只在成功时出现）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub usage: Option<BackupUsage>,
        /// `invalid`（包名被拒）/ `write` 失败的短因
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub reason: Option<UiText>,
    }
}

impl DeleteBackupsReply {
    /// `{ ok: true, error: null, deleted, usage }`
    #[must_use]
    pub fn deleted(deleted: Vec<String>, usage: BackupUsage) -> Self {
        Self {
            ok: true,
            error: None,
            deleted: Some(deleted),
            usage: Some(usage),
            reason: None,
        }
    }

    /// `{ ok: false, error: <error_code> }`
    #[must_use]
    pub fn failed(error_code: IpcErrorCode) -> Self {
        Self {
            ok: false,
            error: Some(error_code.into()),
            ..Self::default()
        }
    }

    /// 附上 `write` 失败的短因。
    #[must_use]
    pub fn with_reason(mut self, reason: UiText) -> Self {
        self.reason = Some(reason);
        self
    }
}

/// 恢复的三步操作；旧调用缺省只进入预览，不隐式确认覆盖。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RestoreDataAction {
    #[default]
    Preview,
    Confirm,
    Cancel,
}

ipc_contract! {
    /// `restore-data` 的 `opts`；`preClear` 只在预览时决定选择哪份备份。
    pub struct RestoreDataOptions {
        #[serde(default)]
        pub action: RestoreDataAction,
        #[serde(default)]
        pub pre_clear: bool,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RestoreEntryKind {
    #[default]
    File,
    Tree,
}

ipc_contract! {
    /// 要换入的文件或整棵目录；空目录也列出（会替换为空树）。
    pub struct RestorePreviewEntry {
        pub name: String,
        pub kind: RestoreEntryKind,
        pub bytes: u64,
        pub replaces_current: bool,
    }
}

ipc_contract! {
    /// 沿用存储读取器容错规则，恢复时会跳过的坏行。
    pub struct RestoreSkippedLines {
        pub file: String,
        pub lines: u64,
    }
}

ipc_contract! {
    /// 已复制并校验、尚未排期的恢复摘要；不把 WAL 行数误称为对局数。
    pub struct RestorePreview {
        pub source_name: String,
        pub entries: Vec<RestorePreviewEntry>,
        pub displaced: Vec<String>,
        pub retained_trees: Vec<String>,
        pub skipped_lines: Vec<RestoreSkippedLines>,
        /// 旧待重投队列会在启动时留底。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub legacy_pending_set_aside: Option<bool>,
        pub replaces_scheduled_restore: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub created_at: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub app_version: Option<String>,
    }
}

ipc_contract! {
    /// `restore-data` 的回包：预览 `{ok:true,preview}`，取消 `{ok:true}`；确认成功 `{ ok: true, restored, restarting: true }`（备份已暂存，宿主随即自动
    /// 重启换入）；失败 `{ ok: false, error }`（`empty` / `cancel` / `write` / `invalid` / `forbidden`）。`invalid`（审阅 A01）=
    /// 备份没通过恢复前校验（损坏 / 不完整 / 与清单不配套 / 格式不受支持），什么都没改。
    pub struct RestoreDataReply {
        pub ok: bool,
        /// 仅 preview 成功时返回；此时尚未写恢复标记、不会重启。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub preview: Option<Box<RestorePreview>>,
        /// 已暂存、启动时按现行格式加载的条目。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub restored: Option<Vec<String>>,
        /// 已暂存旧待重投文件供启动时留底，另计于 restored。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub legacy_pending_set_aside: Option<bool>,
        /// 确认成功时为 `true`，宿主据此排定自动重启。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub restarting: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
        /// `write` 失败的短因（口径同 [`IpcResult::reason`]）：暂存备份时的 IO 错误原文由宿主换成
        /// `err.kind.perm` / `busy` / `disk` / `missing` / `other` 或原文，渲染层写 `status.restoreFailedWhy{err}`；
        /// `invalid` 的短因是缺陷类别 `restore.defect.*`（`{file}` = 问题文件名），渲染层写 `status.restoreInvalidWhy{err}`；
        /// 其余失败与认不出原文时缺省（照旧 `status.restoreFailed`）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub reason: Option<UiText>,
    }
}

impl RestoreDataReply {
    /// `{ ok: true, restored, restarting: true }`
    #[must_use]
    pub fn staged(restored: Vec<String>) -> Self {
        Self {
            ok: true,
            preview: None,
            restored: Some(restored),
            legacy_pending_set_aside: None,
            restarting: Some(true),
            error: None,
            reason: None,
        }
    }

    /// 校验完毕，等待渲染层展示摘要后最终确认。
    #[must_use]
    pub fn prepared(preview: RestorePreview) -> Self {
        Self {
            ok: true,
            preview: Some(Box::new(preview)),
            ..Self::default()
        }
    }

    /// 仅取消未排期的预览；已确认的恢复计划不受影响。
    #[must_use]
    pub fn cancelled() -> Self {
        Self {
            ok: true,
            ..Self::default()
        }
    }

    /// 附上 `write` 失败的短因（[`RestoreDataReply::reason`]）。
    #[must_use]
    pub fn with_reason(mut self, reason: UiText) -> Self {
        self.reason = Some(reason);
        self
    }

    /// `{ ok: false, error: <error_code> }`
    #[must_use]
    pub fn failed(error_code: IpcErrorCode) -> Self {
        Self {
            ok: false,
            error: Some(error_code.into()),
            ..Self::default()
        }
    }
}

impl From<IpcResult> for RestoreDataReply {
    /// 失败信封（越权 / 取消）→ 本类型，线上同字节。只用于失败信封（成功时本类型不写 `error`）。
    fn from(r: IpcResult) -> Self {
        Self {
            ok: r.ok,
            error: r.error,
            reason: r.reason.map(|reason| *reason),
            ..Self::default()
        }
    }
}

ipc_contract! {
    /// `export-diagnostics` 的回包：成功 `{ ok: true, path, files }`；失败 `{ ok: false, error }`（`cancel` /
    /// `write` / `unavailable` / `forbidden`）。
    pub struct DiagnosticsExportReply {
        pub ok: bool,
        /// 落地的诊断包目录（只在成功时出现）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub path: Option<String>,
        /// 包里的文件名（只在成功时出现）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub files: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
    }
}

impl DiagnosticsExportReply {
    /// `{ ok: true, path, files }`
    #[must_use]
    pub fn exported(path: String, files: Vec<String>) -> Self {
        Self {
            ok: true,
            path: Some(path),
            files: Some(files),
            error: None,
        }
    }

    /// `{ ok: false, error: <error_code> }`
    #[must_use]
    pub fn failed(error_code: IpcErrorCode) -> Self {
        Self {
            ok: false,
            error: Some(error_code.into()),
            ..Self::default()
        }
    }
}

impl From<IpcResult> for DiagnosticsExportReply {
    /// 失败信封（越权 / 取消）→ 本类型，线上同字节。只用于失败信封（成功时本类型不写 `error`）。
    fn from(r: IpcResult) -> Self {
        Self {
            ok: r.ok,
            error: r.error,
            ..Self::default()
        }
    }
}
