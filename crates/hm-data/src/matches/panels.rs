//! 战绩页各卡片的展示投影（WASM 批 2 补缺，r10-gaps-a；台账 `ir2/raw/C.md` §4.3「前端不重算宿主口径」）。
//!
//! 批 2 的 hm-ui 战绩页（w2-ui-matches-a / -b）有一批数值暂按 TS 公式在前端现算，缺字段清单见两包报告。
//! 这里按同一口径算好，类型在 `hm_contract::match_views` 与既有契约结构体的末尾字段：
//!
//! | TS | Rust | 挂到 |
//! | --- | --- | --- |
//! | `appMatches/charts.ts` `renderMatchCharts` 四宫格段（`renderBarSummary` / `appendBarRow` / `durationOrdered`） | [`match_bar_rows`] | `MatchSummary.barRows` |
//! | `appMatches/archiveOverview.ts` `renderArchiveOverview` 的总胜率与按月条 | [`attach_archive_views`] | `ArchiveSummaryReply.rate` / `nonBgWl` / `monthRows` |
//!
//! 与 [`super::view`] 同一约定：摘要本体（存储层缓存、`fixtures/golden/matches`）不带这些字段，`get-match-summary`
//! 回包经 [`super::view::attach_summary_views`] 附上；归档概览由 hm-app 的 `get-archive-summary` 调
//! [`attach_archive_views`] 附上。

use hm_core::ipc::ArchiveSummaryReply;
use hm_core::match_views::MatchBarRowsVM;
use hm_core::types::{MatchSummary, MatchSummaryBucket, WlBarRowVM};

use super::view::{wl_bar_row, wl_bar_rows_by_total};

/// 时长桶的固定顺序（短 / 中 / 长，口径同 [`super::match_duration_bucket`]；TS `charts.ts` 的 `DURATION_ORDER`）。
const DURATION_ORDER: [&str; 3] = ["short", "mid", "long"];

/// 百分比取整（JS `Math.round(part / whole * 100)`）；`whole ≤ 0` 时 `None`（TS `pctOrNull`）。
fn pct(part: i64, whole: i64) -> Option<i64> {
    if whole > 0 {
        Some(((part as f64 / whole as f64) * 100.0).round() as i64)
    } else {
        None
    }
}

/// 「分桶统计」四宫格（TS `renderMatchCharts` 的四处 `renderBarSummary`）：职业 / 对阵职业 / 先后手按局数
/// 降序（同局数保持摘要顺序）；时长是有序类别，固定短 / 中 / 长，其余未知键按摘要顺序跟在后面（IR2-E-25，
/// `durationOrdered` + `keepOrder`）。行内胜率 / 色阶 / 低样本同 [`wl_bar_row`]。
pub(super) fn match_bar_rows(summary: &MatchSummary) -> MatchBarRowsVM {
    let durations = &summary.by_duration;
    let known = DURATION_ORDER
        .iter()
        .filter_map(|key| durations.get_key_value(*key));
    let rest = durations
        .iter()
        .filter(|(key, _)| !DURATION_ORDER.contains(&key.as_str()));
    MatchBarRowsVM {
        by_class: wl_bar_rows_by_total(&summary.by_class),
        vs_class: wl_bar_rows_by_total(&summary.vs_class),
        by_coin: wl_bar_rows_by_total(&summary.by_coin),
        by_duration: known
            .chain(rest)
            .map(|(key, bucket)| wl_bar_row(key, bucket))
            .collect(),
    }
}

/// `get-archive-summary` 回包上的展示投影（TS `renderArchiveOverview`）：非战棋归档的胜负平合计与总胜率
/// （决出局为 0 时缺省，界面写「—」），按月横条新 → 旧（与战绩表同序，行同 [`wl_bar_row`]）。
///
/// 只有战棋归档（`months` 为空）时合计为 0、胜率缺省、按月条为空——界面按 `nonBgTotal` 换成一句说明。
pub fn attach_archive_views(reply: &mut ArchiveSummaryReply) {
    let mut sum = MatchSummaryBucket::default();
    for bucket in reply.months.values() {
        sum.w += bucket.w;
        sum.l += bucket.l;
        sum.tied += bucket.tied;
        sum.total += bucket.total;
    }
    let mut keys: Vec<&String> = reply.months.keys().collect();
    keys.sort_unstable();
    keys.reverse();
    let rows: Vec<WlBarRowVM> = keys
        .into_iter()
        .filter_map(|key| reply.months.get(key).map(|bucket| wl_bar_row(key, bucket)))
        .collect();
    reply.rate = pct(sum.w, sum.w + sum.l);
    reply.non_bg_wl = Some(sum);
    reply.month_rows = Some(rows);
}

#[cfg(test)]
mod tests {
    use indexmap::IndexMap;

    use super::*;
    use hm_core::types::WrTone;

    fn bucket(w: i64, l: i64, tied: i64) -> MatchSummaryBucket {
        MatchSummaryBucket {
            w,
            l,
            tied,
            total: w + l + tied,
        }
    }

    fn map(entries: &[(&str, MatchSummaryBucket)]) -> IndexMap<String, MatchSummaryBucket> {
        entries
            .iter()
            .map(|(k, b)| ((*k).to_string(), b.clone()))
            .collect()
    }

    fn keys(rows: &[WlBarRowVM]) -> Vec<&str> {
        rows.iter().map(|r| r.key.as_str()).collect()
    }

    /// `rendererCharts.test.ts`「IR2-E-25：按时长条形统计固定按 短 / 中 / 长 排，不按样本数」（长 6-4、短 1-0、
    /// 中 3-2 → 短 / 中 / 长）；未知键跟在后面；先后手按局数降序（hm-ui `bar_stats` 原用例平移）。
    #[test]
    fn duration_rows_are_short_mid_long_then_unknown_keys() {
        let summary = MatchSummary {
            by_duration: map(&[
                ("weird", bucket(9, 0, 0)),
                ("long", bucket(6, 4, 0)),
                ("short", bucket(1, 0, 0)),
                ("mid", bucket(3, 2, 0)),
            ]),
            by_coin: map(&[("coin", bucket(1, 0, 0)), ("play", bucket(2, 2, 0))]),
            ..MatchSummary::default()
        };
        let rows = match_bar_rows(&summary);
        assert_eq!(
            keys(&rows.by_duration),
            ["short", "mid", "long", "weird"],
            "固定短 / 中 / 长，不按样本数"
        );
        assert_eq!(
            (rows.by_duration[2].rate, rows.by_duration[2].rate_tone),
            (60, WrTone::High)
        );
        assert_eq!(keys(&rows.by_coin), ["play", "coin"], "先后手按局数降序");
        assert!(rows.by_class.is_empty() && rows.vs_class.is_empty());
    }

    /// 职业桶按局数降序、同局数保持摘要顺序（JS 稳定排序）；胜率 `Math.round`（1/8 = 12.5 → 13）、平局不进分母、
    /// 0 < 局数 < 200 记样本少（hm-ui `bar_stats` 原用例与 w1 卡组页 `bar_rows` 用例平移）。
    #[test]
    fn class_rows_sort_by_games_and_carry_host_rate() {
        let summary = MatchSummary {
            by_class: map(&[
                ("_", bucket(1, 1, 0)),
                ("MAGE", bucket(150, 100, 0)),
                ("ROGUE", bucket(0, 0, 2)),
                (
                    "PRIEST",
                    MatchSummaryBucket {
                        w: 1,
                        l: 7,
                        tied: 292,
                        total: 300,
                    },
                ),
            ]),
            vs_class: map(&[("DRUID", bucket(1, 0, 0))]),
            ..MatchSummary::default()
        };
        let rows = match_bar_rows(&summary);
        assert_eq!(keys(&rows.by_class), ["PRIEST", "MAGE", "_", "ROGUE"]);
        let priest = &rows.by_class[0];
        assert_eq!(
            (priest.rate, priest.rate_tone, priest.low_sample),
            (13, WrTone::Low, false),
            "1/8 = 12.5 → 13；300 局不算样本少"
        );
        let rogue = &rows.by_class[3];
        assert_eq!(
            (rogue.rate, rogue.low_sample),
            (0, true),
            "只有平局：胜率 0"
        );
        assert_eq!(keys(&rows.vs_class), ["DRUID"]);
    }

    /// `matchesArchiveOverviewDom.test.ts`「有归档：四格 + 按月胜负（新 → 旧，只算非战棋）」：MIXED 两个月
    /// （1-1-1 / 2-0）→ 总胜率 75%、提示里胜 3 负 1 平 1、按月 2026-01（100%）在前；只有战棋归档时没有胜率与按月条。
    #[test]
    fn archive_views_match_ts_overview() {
        let mut reply = hm_core::ipc::archive_summary_from_index(
            7,
            map(&[("2025-12", bucket(1, 1, 1)), ("2026-01", bucket(2, 0, 0))]),
        );
        attach_archive_views(&mut reply);
        assert_eq!(reply.rate, Some(75));
        assert_eq!(reply.non_bg_wl, Some(bucket(3, 1, 1)));
        let rows = reply.month_rows.as_deref().unwrap_or_default();
        assert_eq!(keys(rows), ["2026-01", "2025-12"], "新 → 旧");
        assert_eq!((rows[0].rate, rows[0].rate_tone), (100, WrTone::High));
        assert_eq!((rows[1].rate, rows[1].rate_tone), (50, WrTone::Mid));
        assert!(rows[1].low_sample);

        let mut bg_only = hm_core::ipc::archive_summary_from_index(3, IndexMap::new());
        attach_archive_views(&mut bg_only);
        assert_eq!(bg_only.rate, None, "没有决出局：胜率格写「—」");
        assert_eq!(bg_only.non_bg_wl, Some(MatchSummaryBucket::default()));
        assert_eq!(bg_only.month_rows, Some(Vec::new()));

        let mut ties =
            hm_core::ipc::archive_summary_from_index(2, map(&[("2026-02", bucket(0, 0, 2))]));
        attach_archive_views(&mut ties);
        assert_eq!(ties.rate, None, "只有平局：同样写「—」");
    }
}
