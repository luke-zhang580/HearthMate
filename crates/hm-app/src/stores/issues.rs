//! 存档问题的发布快照（配置文件读盘问题与「从备份恢复」的换入结论）。

use super::*;

impl IssueBoard {
    /// 按这一次读盘的结论更新某个配置文件的问题：读不了优先于不是合法 JSON，再优先于有损读，
    /// 一个文件只挂一条；都没有就清掉。
    pub(super) fn note_config_read(
        &mut self,
        file_name: &str,
        lossy: bool,
        invalid: Option<&str>,
        error: Option<&std::io::Error>,
    ) {
        let issue = match (error, invalid) {
            (Some(error), _) => Some(unreadable_config_issue(file_name, error)),
            (None, Some(parse_error)) => Some(invalid_json_config_issue(file_name, parse_error)),
            (None, None) => lossy.then(|| lossy_config_issue(file_name)),
        };
        match issue {
            Some(issue) => {
                self.config.insert(file_name.to_string(), issue);
            }
            None => {
                self.config.shift_remove(file_name);
            }
        }
    }
}

/// 「从备份恢复」换入结论的种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreNoticeKind {
    /// 已换入。
    Applied,
    /// 失败、已撤销，下次启动再试。
    Deferred,
    /// 失败且不再重试（到上限 / 撤销未完成）。
    Failed,
    /// 标记无效，已丢弃（数据未动）。
    Discarded,
}

impl RestoreNoticeKind {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::Deferred => "deferred",
            Self::Failed => "failed",
            Self::Discarded => "discarded",
        }
    }
}

/// 本次启动的换入结论：首帧经 `hs.restoreNotice` 上屏 toast 一次；未成功的另挂一条存档问题。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreNotice {
    pub kind: RestoreNoticeKind,
    /// 换入的文件数（只有 `Applied` 有意义）。
    pub files: usize,
    /// 已失败次数（`Deferred` / `Failed`）。
    pub attempts: u32,
    pub error: Option<hm_contract::types::HostErrorVM>,
    pub pending_set_aside: bool,
    /// 结论产生的时刻（渲染层据此只提示一次）。
    pub ts: i64,
}

impl RestoreNotice {
    pub(crate) fn finish_pending_restore(
        &mut self,
        (set_aside, issue): (bool, Option<hm_contract::types::HostErrorVM>),
    ) {
        if set_aside || issue.is_some() {
            self.files = self.files.saturating_sub(1);
            self.pending_set_aside = set_aside;
            self.error = if set_aside { None } else { issue };
        }
    }

    #[must_use]
    pub fn new(
        kind: RestoreNoticeKind,
        files: usize,
        attempts: u32,
        error: Option<hm_contract::types::HostErrorVM>,
        ts: i64,
    ) -> Self {
        Self {
            kind,
            files,
            attempts,
            error,
            pending_set_aside: false,
            ts,
        }
    }

    /// `HsVM.restoreNotice` 的契约类型投影。
    pub(super) fn to_vm(&self) -> hm_contract::types::RestoreNoticeVM {
        use hm_contract::types::RestoreNoticeKind as K;
        hm_contract::types::RestoreNoticeVM {
            kind: match self.kind {
                RestoreNoticeKind::Applied => K::Applied,
                RestoreNoticeKind::Deferred => K::Deferred,
                RestoreNoticeKind::Failed => K::Failed,
                RestoreNoticeKind::Discarded => K::Discarded,
            },
            files: i64::try_from(self.files).unwrap_or(i64::MAX),
            attempts: i64::from(self.attempts),
            error: self.error.clone(),
            pending_set_aside: self.pending_set_aside.then_some(true),
            ts: self.ts,
        }
    }

    /// 没恢复成的那几种挂一条存档问题（状态页常驻，直到下次启动）。
    pub(super) fn issue(&self) -> Option<StoreIssue> {
        (self.kind != RestoreNoticeKind::Applied).then(|| StoreIssue {
            store: hm_contract::types::StoreKind::Restore,
            kind: hm_contract::types::StoreIssueKind::PersistFailed,
            ts: self.ts,
            backup: None,
            dropped: None,
            total: None,
            detail: Some(self.kind.as_str().to_string()),
            error: self.error.clone(),
        })
    }
}

impl Stores {
    /// 四个存储的存档问题；设置的问题由 app/frame.rs 的 HsVM 装配追加。
    ///
    /// 战绩那一份读发布快照：每帧调用，不能排在一次数秒的分页后面；快照在取存档问题板之前
    /// 取好——问题板是叶子锁，持着它不碰 MatchService 的发布槽。
    #[must_use]
    pub fn store_issues(&self) -> Vec<StoreIssue> {
        let mut out = self.matches.snapshot().issues.as_ref().clone();
        let (restore, config) = {
            let board = self.issue_board.lock();
            (
                board.restore.as_ref().and_then(RestoreNotice::issue),
                board.config.values().cloned().collect::<Vec<_>>(),
            )
        };
        out.extend(restore);
        out.extend(config);
        out.extend(self.deck_lib_reader.snapshot().issues.iter().cloned());
        out.extend(self.with_quality(|q| q.issues()));
        out.extend(self.arena.issues());
        out
    }

    /// 记下本次启动的「从备份恢复」换入结论（`app::boot` 在打开存储后调一次）。
    pub fn set_restore_notice(&self, notice: RestoreNotice) {
        self.issue_board.lock().restore = Some(notice);
    }

    /// `hs.restoreNotice`。
    #[must_use]
    pub fn restore_notice_vm(&self) -> Option<hm_contract::types::RestoreNoticeVM> {
        self.issue_board
            .lock()
            .restore
            .as_ref()
            .map(RestoreNotice::to_vm)
    }
}
