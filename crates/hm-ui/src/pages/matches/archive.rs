//! 归档概览 `#matches-archive`（对照 `appMatches/archiveOverview.ts`，r6-archive，IR2-D-05 / C2-11）。
//!
//! 只描述归档本身（宿主 `get-archive-summary` 读归档按月聚合索引），**不随筛选与「含归档」变**：拉取由
//! [`super::fetch`] 按战绩版本号去重。没有归档时整卡隐藏；只有战棋归档时不出胜率 / 月份两格，按月区换成
//! 一句说明。胜率与按月胜负只算非战棋（IR-H2-04③）。
//!
//! 按月列表复用 w2-ui-matches-b 的横条（[`bar_row`] / [`bar_rows_view`]，与四宫格同一份 `appendBarRow`）。
//! 总胜率、胜负平合计、按月条（新 → 旧，胜率 / 色阶 / 低样本）读宿主回包的 `rate` / `nonBgWl` / `monthRows`
//! （r10 补缺，hm-data `matches::panels::attach_archive_views`），前端不再现算 `renderBarSummary`。

use hm_contract::ipc::ArchiveSummaryReply;
use leptos::prelude::*;

use super::bar_stats::{bar_row, bar_rows_view, BarRow};
use super::store::sto;
use super::Env;
use crate::i18n::Tr;

/// 概览一格（`appendMiniMetric`：悬停说明挂在值上）。
#[derive(Clone, Debug, PartialEq)]
struct Mini {
    label: String,
    value: String,
    tip: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct ArchiveModel {
    minis: Vec<Mini>,
    /// 按月（新 → 旧）；只有战棋归档时 `None`
    months: Option<Vec<BarRow>>,
    /// 只有战棋归档时的说明
    bg_only: String,
}

/// 月份范围：同一个月只写一次。
fn month_range(tr: Tr, first: Option<&str>, last: Option<&str>) -> String {
    match (first, last) {
        (Some(first), Some(last)) if first == last => first.to_owned(),
        (Some(first), Some(last)) => tr.fmt(
            "matches.archive.monthRange",
            &[("from", first), ("to", last)],
        ),
        _ => "—".to_owned(),
    }
}

fn archive_model(tr: Tr, data: &ArchiveSummaryReply) -> Option<ArchiveModel> {
    if data.total <= 0 {
        return None;
    }
    let has_non_bg = data.non_bg_total > 0;
    let mut minis = vec![
        Mini {
            label: tr.get("matches.archive.games"),
            value: data.total.to_string(),
            tip: None,
        },
        Mini {
            label: tr.get("matches.archive.bgGames"),
            value: data.bg_total.to_string(),
            tip: None,
        },
    ];
    if has_non_bg {
        // 胜率与胜负平合计读宿主（决出局为 0 时宿主不给胜率：写「—」）
        let wl = data.non_bg_wl.clone().unwrap_or_default();
        let value = data
            .rate
            .map_or_else(|| "—".to_owned(), |rate| format!("{rate}%"));
        let (w_s, l_s, tied_s) = (wl.w.to_string(), wl.l.to_string(), wl.tied.to_string());
        let tip = tr.fmt_plural(
            "matches.archive.winrateTip",
            data.non_bg_total,
            &[
                ("w", w_s.as_str()),
                ("l", l_s.as_str()),
                ("tied", tied_s.as_str()),
            ],
        );
        minis.push(Mini {
            label: tr.get("matches.archive.winrate"),
            value,
            tip: Some(tip),
        });
        minis.push(Mini {
            label: tr.get("matches.archive.months"),
            value: month_range(tr, data.first_month.as_deref(), data.last_month.as_deref()),
            tip: None,
        });
    }
    // 按月：新 → 旧（与战绩表同序，宿主已排好）
    let months = has_non_bg.then(|| {
        data.month_rows
            .iter()
            .flatten()
            .map(|row| bar_row(tr, row.key.clone(), None, row))
            .collect()
    });
    let bg_only = if has_non_bg {
        String::new()
    } else {
        tr.fmt_plural("matches.archive.bgOnly", data.bg_total, &[])
    };
    Some(ArchiveModel {
        minis,
        months,
        bg_only,
    })
}

fn mini_view(m: Mini) -> impl IntoView {
    let class = if m.value == "—" {
        "value empty"
    } else {
        "value"
    };
    let tip = m.tip;
    view! {
        <div class="metric mini">
            <div class="label">{m.label}</div>
            <div class=class data-tip=tip.clone() title=tip>
                {m.value}
            </div>
        </div>
    }
}

/// `#matches-archive` 整卡。
pub(super) fn archive_card(env: Env) -> AnyView {
    let tr = env.tr;
    let model = Memo::new(move |_| {
        sto(|s| {
            s.archive
                .with(|a| a.as_deref().and_then(|d| archive_model(tr, d)))
        })
    });
    let overview = move || {
        model.with(|m| {
            m.as_ref()
                .map(|m| m.minis.clone())
                .unwrap_or_default()
                .into_iter()
                .map(mini_view)
                .map(IntoAny::into_any)
                .collect_view()
        })
    };
    let months = move || {
        model
            .with(|m| m.as_ref().and_then(|m| m.months.clone()))
            .map(|rows| bar_rows_view(tr, rows))
    };
    view! {
        <div
            id="matches-archive"
            class="card stats-card matches-archive col-12"
            class:hidden=move || model.with(Option::is_none)
        >
            <h2 data-i18n="matches.archive.title">{tr.t("matches.archive.title")}</h2>
            <p class="hint" data-i18n="matches.archive.hint">{tr.t("matches.archive.hint")}</p>
            <div id="matches-archive-overview" class="bg-overview metric-row">{overview}</div>
            <div
                id="matches-archive-months-block"
                class="archive-months-block"
                class:hidden=move || model.with(|m| m.as_ref().is_some_and(|m| m.months.is_none()))
            >
                <h3 data-i18n="matches.archive.byMonth">{tr.t("matches.archive.byMonth")}</h3>
                <div id="matches-archive-months" class="bar-stats">{months}</div>
            </div>
            <p
                id="matches-archive-bgonly"
                class="hint"
                class:hidden=move || model.with(|m| m.as_ref().is_none_or(|m| m.months.is_some()))
            >
                {move || model.with(|m| m.as_ref().map(|m| m.bg_only.clone()).unwrap_or_default())}
            </p>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::types::{MatchSummaryBucket, WlBarRowVM, WrTone};

    use super::*;
    use crate::i18n::I18n;

    fn tr() -> Tr {
        let tr = Tr::default();
        let mut dict = HashMap::new();
        dict.insert(
            "matches.archive.monthRange".to_owned(),
            "{from} – {to}".to_owned(),
        );
        dict.insert("matches.archive.bgOnly".to_owned(), "{n} 局战棋".to_owned());
        dict.insert(
            "matches.archive.winrateTip".to_owned(),
            "{n} 局：胜 {w} 负 {l} 平 {tied}".to_owned(),
        );
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    fn bucket(w: i64, l: i64, tied: i64) -> MatchSummaryBucket {
        MatchSummaryBucket {
            w,
            l,
            tied,
            total: w + l + tied,
        }
    }

    /// 宿主口径的按月条（hm-data `archive_views_match_ts_overview` 同一组数）。
    fn month(key: &str, b: &MatchSummaryBucket, rate: i64, tone: WrTone) -> WlBarRowVM {
        WlBarRowVM {
            key: key.to_owned(),
            w: b.w,
            l: b.l,
            tied: b.tied,
            total: b.total,
            rate,
            rate_tone: tone,
            low_sample: true,
        }
    }

    #[test]
    fn archive_model_reads_host_rate_and_month_rows() {
        // matchesArchiveOverviewDom.test.ts「有归档」：7 局 / 2 局战棋 / 75% / 2025-12 – 2026-01，按月新 → 旧
        let tr = tr();
        let (dec, jan) = (bucket(1, 1, 1), bucket(2, 0, 0));
        let mut data = ArchiveSummaryReply {
            total: 7,
            non_bg_total: 5,
            bg_total: 2,
            first_month: Some("2025-12".into()),
            last_month: Some("2026-01".into()),
            rate: Some(75),
            non_bg_wl: Some(bucket(3, 1, 1)),
            month_rows: Some(vec![
                month("2026-01", &jan, 100, WrTone::High),
                month("2025-12", &dec, 50, WrTone::Mid),
            ]),
            ..ArchiveSummaryReply::default()
        };
        data.months.insert("2025-12".into(), dec);
        data.months.insert("2026-01".into(), jan.clone());
        let m = archive_model(tr, &data).expect("有归档");
        let values: Vec<&str> = m.minis.iter().map(|x| x.value.as_str()).collect();
        assert_eq!(values, vec!["7", "2", "75%", "2025-12 – 2026-01"]);
        assert_eq!(
            m.minis[2].tip.as_deref(),
            Some("5 局：胜 3 负 1 平 1"),
            "胜率格的提示写明非战棋局数与胜负平（宿主合计）"
        );
        let months = m.months.expect("有非战棋归档");
        assert_eq!(
            months.first(),
            Some(&bar_row(
                tr,
                "2026-01".to_owned(),
                None,
                &month("2026-01", &jan, 100, WrTone::High)
            )),
            "照宿主顺序（新 → 旧），行同四宫格口径"
        );
        assert_eq!(months.len(), 2);
        assert!(m.bg_only.is_empty());

        let no_decided = ArchiveSummaryReply { rate: None, ..data };
        let m = archive_model(tr, &no_decided).expect("有归档");
        assert_eq!(m.minis[2].value, "—", "宿主没给胜率：写「—」");
    }

    #[test]
    fn bg_only_archive_and_empty_archive() {
        let tr = tr();
        let bg = ArchiveSummaryReply {
            total: 4,
            bg_total: 4,
            ..ArchiveSummaryReply::default()
        };
        let m = archive_model(tr, &bg).expect("有归档");
        assert_eq!(m.minis.len(), 2, "只有战棋时不出胜率 / 月份两格");
        assert_eq!(m.months, None);
        assert_eq!(m.bg_only, "4 局战棋");
        assert_eq!(archive_model(tr, &ArchiveSummaryReply::default()), None);
        assert_eq!(month_range(tr, Some("2026-06"), Some("2026-06")), "2026-06");
        assert_eq!(month_range(tr, None, Some("2026-06")), "—");
    }
}
