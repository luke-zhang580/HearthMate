//! 活动集去重键：内存记忆、按修订号增量同步、命中查询与位置索引。

use super::*;

/// 写入点对活动集做了什么（[`MatchStore::sync_active_keys`]）；下标都是改完之后 `records` 里的下标。
#[derive(Debug, Clone, Copy)]
pub(super) enum KeyEdit {
    /// 第 `at` 条是新插入的（[`insert_by_ts`] 的返回值）。
    Inserted(usize),
    /// 第 `at` 条整条换了，下标不变（重放合并）。
    Replaced(usize),
    /// 最旧的 `n` 条移出了活动集（滚动归档）。
    Drained(usize),
    /// 只改了不进键的字段（笔记 / 侧车分数 / 对手原型，见 [`super::record::match_identity_payload`]）。
    Unchanged,
}

/// [`match_record_key`] 已知时的 [`record_matches_key`]（同一口径：键相同，或旧记录额外接受 `ts:<ts>`）。
/// 活动集的键取自记忆、归档一侧取自缓存，都不必再为旧记录算一遍 SHA-256。
pub(super) fn known_key_hits(record: &MatchRecord, record_key: &str, key: &str) -> bool {
    record_key == key
        || (record.source_key.as_ref().is_none_or(String::is_empty)
            && key == format!("ts:{}", record.ts))
}

impl MatchStore {
    pub(super) fn changed_keys_since(&self, revision: u64) -> Option<BTreeSet<String>> {
        if revision < self.change_floor || revision > self.revision {
            return None;
        }
        let keys: BTreeSet<_> = self
            .changes
            .iter()
            .filter(|change| change.revision > revision)
            .flat_map(|change| change.keys.iter().cloned())
            .collect();
        (keys.len() <= MATCH_DELTA_KEYS_MAX).then_some(keys)
    }

    /// 活动集键记忆（[`ActiveKeys`]）：代次与条数都对得上才算数，否则 `None`（调用方现算或现建）。
    ///
    /// 单元测试构建里每次都与全量重算逐条对拍——store 的全部用例因此都兼作「增量维护 = 全量重算」的检查。
    pub(super) fn live_active_keys(&self) -> Option<&[String]> {
        let memo = self
            .active_keys
            .as_ref()
            .filter(|memo| memo.rev == self.revision && memo.keys.len() == self.records.len())?;
        #[cfg(test)]
        assert_eq!(
            memo.keys,
            self.records
                .iter()
                .map(match_record_key)
                .collect::<Vec<String>>(),
            "M-09：活动集键记忆与全量重算不一致（有写入点漏了 sync_active_keys）"
        );
        Some(memo.keys.as_slice())
    }

    /// 确保活动集键记忆可用：没有或对不上就整份现建一次（旧记录 2000 条约 245 ms，之后增量维护）。
    pub(super) fn ensure_active_keys(&mut self) {
        if self.live_active_keys().is_some() {
            return;
        }
        self.active_keys = Some(ActiveKeys {
            keys: self.records.iter().map(match_record_key).collect(),
            archive_hash: None,
            rev: self.revision,
            synced: false,
        });
        self.active_keys_builds += 1;
    }

    /// 活动集的键（与 `records` 逐下标对齐）：有记忆就借用，没有就现算一份（不建记忆）。
    /// 热路径先调 [`MatchStore::ensure_active_keys`]，这里就总是借用。
    pub(super) fn active_keys_view(&self) -> std::borrow::Cow<'_, [String]> {
        match self.live_active_keys() {
            Some(keys) => std::borrow::Cow::Borrowed(keys),
            None => std::borrow::Cow::Owned(self.records.iter().map(match_record_key).collect()),
        }
    }

    /// 写入点同步活动集键记忆：紧跟在改 `records` 之后、[`MatchStore::bump_revision`] 之前调用。
    ///
    /// 记忆不在、或不是对齐到本代次的（条数按 `edit` 倒推改动前也要对得上）就丢掉，下次现建；只有新进来 /
    /// 换掉的那一条要算键（新局都带 `sourceKey`，就是拼一个字符串）。
    pub(super) fn sync_active_keys(&mut self, edit: KeyEdit) {
        let rev = self.revision;
        let now = self.records.len();
        let before = match edit {
            KeyEdit::Inserted(_) => now.checked_sub(1),
            KeyEdit::Drained(n) => now.checked_add(n),
            KeyEdit::Replaced(_) | KeyEdit::Unchanged => Some(now),
        };
        let aligned = self
            .active_keys
            .as_ref()
            .is_some_and(|memo| memo.rev == rev && Some(memo.keys.len()) == before);
        if !aligned {
            self.active_keys = None;
            return;
        }
        let Some(memo) = self.active_keys.as_mut() else {
            return;
        };
        if !matches!(edit, KeyEdit::Unchanged) {
            memo.archive_hash = None;
        }
        match edit {
            KeyEdit::Inserted(at) => memo.keys.insert(at, match_record_key(&self.records[at])),
            KeyEdit::Replaced(at) => memo.keys[at] = match_record_key(&self.records[at]),
            KeyEdit::Drained(n) => {
                memo.keys.drain(..n);
            }
            KeyEdit::Unchanged => {}
        }
        memo.synced = true;
    }

    /// 活动集里第一条命中 `key` 的下标（[`record_matches_key`] 口径；键取自记忆）。
    pub(super) fn active_position(&mut self, key: &str) -> Option<usize> {
        self.ensure_active_keys();
        let keys = self.active_keys_view();
        self.records
            .iter()
            .zip(keys.iter())
            .position(|(record, record_key)| known_key_hits(record, record_key, key))
    }

    /// 活动集全部去重键（[`match_record_key`]），取自内存记忆，不逐条现算。
    ///
    /// `get-match-page`（含归档）据此标出哪几行来自归档：旧实现由调用方在 matches 锁内对 `records()`
    /// 逐条算键，无 `sourceKey` 的旧记录每条一次 JSON + SHA-256，与范围里的去重各付一遍。
    #[cfg(test)]
    pub(crate) fn active_key_set(&mut self) -> std::collections::HashSet<String> {
        self.ensure_active_keys();
        self.active_keys_view().iter().cloned().collect()
    }
}
