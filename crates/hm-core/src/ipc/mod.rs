//! IPC 返回形状（D-1 / S7「IPC 返回值类型化」）：重导出 + 宿主侧派生。
//!
//! 形状本身定义在 [`hm_contract::ipc`]（纯类型 crate，2026-09-24 WASM 重写批 0 从本模块抽出），
//! 这里全量重导出，`hm_core::ipc::X` 旧路径照旧可用。带业务计算的构造留在本 crate：将来的
//! 渲染层（`hm-ui`，wasm32）只收宿主算好的成品，不依赖这些派生逻辑。

pub use hm_contract::ipc::*;

use indexmap::IndexMap;

use crate::types::MatchSummaryBucket;

/// `get-archive-summary` 的返回：由归档索引的 `total`（含战棋）与 `months`（非战棋）派生其余字段
/// （原 `ArchiveSummaryReply::from_index`；类型迁到 `hm-contract` 后派生留在这里）。
///
/// `months` 按键升序重排（`YYYY-MM` 的字典序即时间序；索引按归档写入顺序插键，恢复旧备份后
/// 不保证有序）。战棋局数按差值算，索引不自洽（`months` 之和大于 `total`）时记 0，不出负数。
#[must_use]
pub fn archive_summary_from_index(
    total: i64,
    mut months: IndexMap<String, MatchSummaryBucket>,
) -> ArchiveSummaryReply {
    months.sort_keys();
    let non_bg_total: i64 = months.values().map(|b| b.total.max(0)).sum();
    let first_month = months.first().map(|(k, _)| k.clone());
    let last_month = months.last().map(|(k, _)| k.clone());
    ArchiveSummaryReply {
        total,
        bg_total: (total - non_bg_total).max(0),
        non_bg_total,
        months,
        first_month,
        last_month,
        // r10 补缺的展示投影（总胜率 / 胜负平合计 / 按月条）由 hm-data `matches::panels::attach_archive_views`
        // 在 `get-archive-summary` 回包上附，这里只派生索引两项
        rate: None,
        non_bg_wl: None,
        month_rows: None,
    }
}

#[cfg(test)]
mod tests {
    use indexmap::IndexMap;
    use serde::Serialize;

    use super::{archive_summary_from_index, ArchiveSummaryReply};
    use crate::types::MatchSummaryBucket;

    fn s<T: Serialize>(x: &T) -> String {
        serde_json::to_string(x).expect("序列化")
    }

    /// r6-archive（IR2-D-05）：归档概览由索引两项派生——月份升序、非战棋局数 = 各月之和、
    /// 战棋局数 = 差值（不自洽时记 0）、月份范围只看 `months`；原有两个键在前、字段只增不减。
    #[test]
    fn archive_summary_derives_from_index() {
        let b = |w: i64, l: i64, tied: i64| MatchSummaryBucket {
            w,
            l,
            tied,
            total: w + l + tied,
        };
        let mut months = IndexMap::new();
        months.insert("2026-02".to_string(), b(1, 0, 0));
        months.insert("2025-12".to_string(), b(2, 1, 1));
        let reply = archive_summary_from_index(9, months);
        assert_eq!(
            reply.months.keys().map(String::as_str).collect::<Vec<_>>(),
            vec!["2025-12", "2026-02"],
            "月份按键升序"
        );
        assert_eq!(reply.non_bg_total, 5);
        assert_eq!(reply.bg_total, 4);
        assert_eq!(reply.first_month.as_deref(), Some("2025-12"));
        assert_eq!(reply.last_month.as_deref(), Some("2026-02"));
        assert_eq!(
            s(&reply),
            r#"{"total":9,"months":{"2025-12":{"w":2,"l":1,"tied":1,"total":4},"2026-02":{"w":1,"l":0,"tied":0,"total":1}},"nonBgTotal":5,"bgTotal":4,"firstMonth":"2025-12","lastMonth":"2026-02"}"#
        );
        let back: ArchiveSummaryReply = serde_json::from_str(&s(&reply)).expect("反序列化");
        assert_eq!(back, reply);

        // 只有战棋归档：months 为空，范围缺省，全部算战棋
        let bg_only = archive_summary_from_index(3, IndexMap::new());
        assert_eq!((bg_only.non_bg_total, bg_only.bg_total), (0, 3));
        assert_eq!(
            s(&bg_only),
            r#"{"total":3,"months":{},"nonBgTotal":0,"bgTotal":3}"#
        );
        // 没有归档
        assert_eq!(
            s(&archive_summary_from_index(0, IndexMap::new())),
            r#"{"total":0,"months":{},"nonBgTotal":0,"bgTotal":0}"#
        );
        // 索引不自洽（months 之和大于 total）：战棋局数记 0，不出负数
        let mut odd = IndexMap::new();
        odd.insert("2026-01".to_string(), b(3, 0, 0));
        assert_eq!(archive_summary_from_index(2, odd).bg_total, 0);
    }
}
