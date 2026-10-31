//! 趋势卡（`.matches-trend`，M-06；对照 `src/renderer/src/appMatches/charts.ts` 的 `renderMatchTrend` /
//! `renderTrendGrid` / `trendTicks` / `renderRankSparkline` / `rankEndLabel` 与 `ui/rankText.ts` 的 `rankText`）。
//!
//! - 月度柱读 `summary.monthTrend`（宿主已算好柱高、胜率、跨年标记与纵轴刻度）：这里只拼 `MM` / `MM 'YY`
//!   标签、`toFixed` 与百分比定位；
//! - 段位折线 `#matches-rank-chart` 读 `summary.rankSeries`（宿主按摘要的整个筛选范围选赛制、打分、取末点
//!   段位，≤ 2000 点），`omitted > 0` 时标题补「显示最近 n 场（共 m 场）」（R-18 改按宿主口径）；
//! - 摘要缺席时柱图写一行「统计加载中…」/「统计暂不可用」（横排列容器放不进骨架行）；摘要 `total = 0`
//!   时整卡 `display:none`（IR-H2-04）；摘要缺席且已加载记录里没有非战棋局（含还没有记录——首页拉取失败
//!   且无缓存）时同样收起（[`charts_collapsed`]，`renderChartsPending` 的 `hasConstructed`，w-d2b D-2）。
//!
//! DOM：有柱时刻度容器 `#matches-trend-ticks` 挂进柱图容器里（与网格线同一坐标系，TS 把 index.html 里那个
//! 兄弟节点搬进去），柱图容器补 `position:relative` / `role=img` / `aria-label`；没有柱时刻度容器留在
//! `.axis` 之后（空，同 TS 首屏）。

use crate::app::MainMatchSummary as MatchSummary;
use hm_contract::types::{MatchMonthTrendVM, MatchRankSeriesVM, RankLabelVM, RankTier};
use leptos::prelude::*;

use super::chart_table;
use super::sparkline::sparkline;
use super::MatchesCtx;
use crate::app::use_app;
use crate::i18n::Tr;
use crate::pages::{js_num, t_enum};

/* ───────────────────────── 纯函数：月度柱 ───────────────────────── */

#[derive(Clone, Debug, PartialEq)]
struct TrendCol {
    /// `matches.monthBar`（悬停说明，也拼进整图的文字替代）
    tip: String,
    /// 柱高 `heightPct%`
    height: String,
    /// 负 / 平 / 胜三段的 `flex`
    loss: String,
    tie: String,
    win: String,
    /// `MM`，跨年首月 `MM 'YY`
    label: String,
}

#[derive(Clone, Debug, PartialEq)]
struct TrendTick {
    /// `${frac * 100}%`
    top: String,
    text: String,
}

#[derive(Clone, Debug, PartialEq)]
struct TrendBars {
    cols: Vec<TrendCol>,
    ticks: Vec<TrendTick>,
    /// `matches.trendAria`
    aria: String,
}

/// 柱图区的三种内容。
#[derive(Clone, Debug, PartialEq)]
enum TrendBody {
    /// 摘要缺席：`failed` = 请求失败、退避重试中
    Pending {
        failed: bool,
    },
    /// 摘要到了但没有月份（或宿主过旧没给 `monthTrend`）：「暂无统计数据」
    NoStats,
    Bars(TrendBars),
}

/// 柱下标签：`ym.slice(5)`；与上一根不同年时补 `'YY`（§5.5）。
fn trend_label(ym: &str, year_mark: bool) -> String {
    let month = ym.get(5..).unwrap_or_default();
    if year_mark {
        format!("{month} '{}", ym.get(2..4).unwrap_or_default())
    } else {
        month.to_owned()
    }
}

fn trend_bars(tr: Tr, trend: &MatchMonthTrendVM) -> Option<TrendBars> {
    if trend.bars.is_empty() {
        return None;
    }
    let cols: Vec<TrendCol> = trend
        .bars
        .iter()
        .map(|b| {
            let rate = b.rate.to_string();
            TrendCol {
                tip: tr.fmt_plural(
                    "matches.monthBar",
                    b.total,
                    &[("ym", b.ym.as_str()), ("rate", rate.as_str())],
                ),
                height: format!("{}%", b.height_pct),
                loss: b.l.to_string(),
                tie: b.tied.to_string(),
                win: b.w.to_string(),
                label: trend_label(&b.ym, b.year_mark),
            }
        })
        .collect();
    // 图表的文字替代（UI-17）：每月一句，读屏整段念
    let list = cols
        .iter()
        .map(|c| c.tip.as_str())
        .collect::<Vec<_>>()
        .join(" · ");
    let aria = tr.fmt("matches.trendAria", &[("list", list.as_str())]);
    let ticks = trend
        .ticks
        .iter()
        .map(|t| TrendTick {
            top: format!("{}%", js_num(t.frac * 100.0)),
            text: t.value.to_string(),
        })
        .collect();
    Some(TrendBars { cols, ticks, aria })
}

/// 趋势卡 / 四宫格整块收起（TS `renderMatchCharts` 两处 `style.display = 'none'`）：摘要在手时看
/// `!summary.total`（非战棋 0 局，IR-H2-04）；摘要缺席（在途 / 失败退避中）时看已加载记录里有没有非战棋局
///（`renderChartsPending` 的 `hasConstructed`：有就留位置给骨架，摘要一到不整页跳动；没有——只有战棋局或
/// 还没有记录——就与「摘要 total = 0」一样收起）。四宫格（[`super::bar_stats`]）共用这一条。
pub(super) fn charts_collapsed(summary_total: Option<i64>, has_constructed: bool) -> bool {
    match summary_total {
        Some(total) => total == 0,
        None => !has_constructed,
    }
}

fn trend_body(tr: Tr, summary: Option<&MatchSummary>, failed: bool) -> TrendBody {
    let Some(s) = summary else {
        return TrendBody::Pending { failed };
    };
    s.month_trend
        .as_ref()
        .and_then(|t| trend_bars(tr, t))
        .map_or(TrendBody::NoStats, TrendBody::Bars)
}

/* ───────────────────────── 纯函数：段位折线 ───────────────────────── */

fn tier_key(tier: RankTier) -> &'static str {
    match tier {
        RankTier::Bronze => "rank.bronze",
        RankTier::Silver => "rank.silver",
        RankTier::Gold => "rank.gold",
        RankTier::Platinum => "rank.platinum",
        RankTier::Diamond => "rank.diamond",
    }
}

/// `rankText`：`传说 #1234` / `钻石 5`；读不出段位为空串。
pub(crate) fn rank_label_text(tr: Tr, label: Option<&RankLabelVM>) -> String {
    let Some(label) = label else {
        return String::new();
    };
    if let Some(legend) = label.legend {
        return format!("{} #{legend}", tr.t("slice.legend")());
    }
    match (label.tier, label.n) {
        (Some(tier), Some(n)) => format!("{} {n}", tr.get(tier_key(tier))),
        _ => String::new(),
    }
}

#[derive(Clone, Debug, PartialEq)]
struct RankChart {
    title: String,
    values: Vec<f64>,
    aria: String,
    /// 末点标注
    label: String,
    /// 其余赛制说明行（`.hint.rank-spark-note`）
    note: Option<String>,
}

/// 赛制名：空串（缺赛制的旧记录）写「未知」。
fn format_name(tr: Tr, ft: &str) -> String {
    if ft.is_empty() {
        tr.t("misc.unknown")()
    } else {
        t_enum(tr, "ft", Some(ft))
    }
}

fn other_formats_note(tr: Tr, s: &MatchRankSeriesVM) -> String {
    let format = format_name(tr, &s.format);
    if s.format == s.latest_format {
        tr.fmt_plural(
            "matches.rankTrendOtherFormats",
            s.other_formats,
            &[("format", format.as_str())],
        )
    } else {
        let latest = format_name(tr, &s.latest_format);
        tr.fmt_plural(
            "matches.rankTrendFallback",
            s.other_formats,
            &[("format", format.as_str()), ("latest", latest.as_str())],
        )
    }
}

/// 「显示最近 n 场（共 m 场）」：宿主只下发最近 2000 点，`omitted` 是没下发的更早点数。
pub(crate) fn showing_latest(tr: Tr, shown: usize, omitted: i64) -> String {
    let total = shown as i64 + omitted;
    let (n, t) = (shown.to_string(), total.to_string());
    tr.fmt_plural(
        "matches.showingLatest",
        total,
        &[("n", n.as_str()), ("total", t.as_str())],
    )
}

/// 段位折线（`renderRankSparkline`）：少于 2 个点不画（整块收起）。
fn rank_chart(tr: Tr, s: &MatchRankSeriesVM) -> Option<RankChart> {
    let n = s.points.len();
    if n < 2 {
        return None;
    }
    let base = tr.t("matches.rankTrend")();
    let title = if s.omitted > 0 {
        format!("{base} · {}", showing_latest(tr, n, s.omitted))
    } else {
        base
    };
    let label = rank_label_text(tr, s.last.as_ref());
    let last = if label.is_empty() {
        "—"
    } else {
        label.as_str()
    };
    let aria = tr.fmt_plural("matches.rankTrendAria", n as i64, &[("last", last)]);
    Some(RankChart {
        title,
        values: s.points.iter().map(|p| p.score as f64).collect(),
        aria,
        label,
        note: (s.other_formats > 0).then(|| other_formats_note(tr, s)),
    })
}

/* ───────────────────────── 视图 ───────────────────────── */

fn bars_view(m: &TrendBars) -> impl IntoView {
    let cols = m
        .cols
        .iter()
        .map(|c| {
            view! {
                <div class="trend-col" data-tip=c.tip.clone() title=c.tip.clone()>
                    <div class="trend-bar" style:height=c.height.clone()>
                        <div class="trend-fill loss" style:flex=c.loss.clone()></div>
                        <div class="trend-fill tie" style:flex=c.tie.clone()></div>
                        <div class="trend-fill win" style:flex=c.win.clone()></div>
                    </div>
                    <div class="trend-label">{c.label.clone()}</div>
                </div>
            }
        })
        .map(IntoAny::into_any)
        .collect_view();
    // 网格线绝对定位挂在柱图容器上（脱离 flex 流，不影响柱子排布）；底轴由 `.axis` 的 border-top 画
    let lines = m
        .ticks
        .iter()
        .map(|t| {
            view! {
                <div
                    class="grid-line"
                    aria-hidden="true"
                    style:position="absolute"
                    style:left="0"
                    style:right="0"
                    style:top=t.top.clone()
                ></div>
            }
        })
        .map(IntoAny::into_any)
        .collect_view();
    let ticks = m
        .ticks
        .iter()
        .map(|t| view! { <span class="tick" style:top=t.top.clone()>{t.text.clone()}</span> })
        .map(IntoAny::into_any)
        .collect_view();
    view! {
        {cols}
        {lines}
        <div id="matches-trend-ticks" class="chart-ticks" aria-hidden="true">
            {ticks}
        </div>
    }
}

fn chart_view(tr: Tr, body: &TrendBody) -> AnyView {
    match body {
        TrendBody::Pending { failed: true } => {
            view! { <p class="hint">{tr.t("matches.summaryUnavailable")}</p> }.into_any()
        }
        TrendBody::Pending { failed: false } => {
            view! { <p class="hint">{tr.t("matches.summaryLoading")}</p> }.into_any()
        }
        TrendBody::NoStats => view! { <p class="hint">{tr.t("matches.noStats")}</p> }.into_any(),
        TrendBody::Bars(m) => bars_view(m).into_any(),
    }
}

fn rank_view(r: RankChart) -> impl IntoView {
    let note = r
        .note
        .map(|text| view! { <div class="hint rank-spark-note">{text}</div> });
    view! {
        <div class="hint">{r.title}</div>
        {sparkline(&r.values, r.aria, r.label)}
        {note}
    }
}

fn legend_item(class: &'static str, key: &'static str, tr: Tr) -> impl IntoView {
    view! {
        <span class="legend-item">
            <i class=class></i>
            <span data-i18n=key>{tr.t(key)}</span>
        </span>
    }
}

fn trend_tables(tr: Tr, lang: &str, summary: &MatchSummary) -> AnyView {
    let months = summary
        .month_trend
        .as_ref()
        .filter(|m| !m.bars.is_empty())
        .map(|m| {
            let rows = m
                .bars
                .iter()
                .map(|b| {
                    vec![
                        b.ym.clone(),
                        b.w.to_string(),
                        b.l.to_string(),
                        b.tied.to_string(),
                        b.total.to_string(),
                        format!("{}%", b.rate),
                    ]
                })
                .collect();
            chart_table::table(
                tr,
                tr.get("matches.trend"),
                &[
                    "matches.filter.month",
                    "matches.filter.won",
                    "matches.filter.lost",
                    "matches.filter.tied",
                    "matches.chartCount",
                    "matches.chartWinRate",
                ],
                rows,
                None,
            )
        });
    let ranks = summary
        .rank_series
        .as_ref()
        .filter(|r| !r.points.is_empty())
        .map(|r| {
            let rows = r
                .points
                .iter()
                .map(|p| {
                    let label = rank_label_text(tr, p.label.as_ref());
                    vec![
                        chart_table::time(lang, p.ts),
                        if label.is_empty() {
                            "—".into()
                        } else {
                            label
                        },
                    ]
                })
                .collect();
            let mut notes = Vec::new();
            if r.omitted > 0 {
                notes.push(showing_latest(tr, r.points.len(), r.omitted));
            }
            if r.other_formats > 0 {
                notes.push(other_formats_note(tr, r));
            }
            chart_table::table(
                tr,
                format!(
                    "{} · {}",
                    tr.get("matches.rankTrend"),
                    format_name(tr, &r.format)
                ),
                &["matches.time", "matches.filter.rank"],
                rows,
                (!notes.is_empty()).then(|| notes.join(" · ")),
            )
        });
    view! { {months} {ranks} }.into_any()
}

/// 趋势卡（index.html `.card.stats-card.matches-trend.chart` 1:1，含 `#matches-rank-chart`）。
#[component]
pub(crate) fn MatchesTrendCard() -> AnyView {
    let ctx = use_app();
    let tr = ctx.tr;
    let mc = expect_context::<MatchesCtx>();
    let table = RwSignal::new(false);
    let tables = move || {
        table.get().then(|| {
            mc.summary.with(|s| {
                s.as_ref().map(|s| {
                    let lang = ctx.state.with(|s| {
                        super::lang_or_default(s.as_ref().map_or("", |s| s.lang.as_str()))
                    });
                    trend_tables(tr, &lang, s)
                })
            })
        })
    };
    let body = Memo::new(move |_| {
        let failed = mc.summary_failed.get();
        mc.summary.with(|s| trend_body(tr, s.as_deref(), failed))
    });
    let rank = Memo::new(move |_| {
        mc.summary.with(|s| {
            s.as_ref()
                .and_then(|s| s.rank_series.as_ref())
                .and_then(|r| rank_chart(tr, r))
        })
    });
    let display = move || {
        let total = mc.summary.with(|s| s.as_ref().map(|s| s.total));
        charts_collapsed(total, mc.has_constructed.get()).then_some("none")
    };
    let has_bars = move || body.with(|b| matches!(b, TrendBody::Bars(_)));
    let chart_role = move || has_bars().then_some("img");
    let chart_aria = move || {
        body.with(|b| match b {
            TrendBody::Bars(m) => Some(m.aria.clone()),
            _ => None,
        })
    };
    let chart_busy = move || {
        body.with(|b| matches!(b, TrendBody::Pending { failed: false }))
            .then_some("true")
    };
    let chart_position = move || has_bars().then_some("relative");
    let chart = move || body.with(|b| chart_view(tr, b));
    // 没有柱时刻度容器留在 `.axis` 之后（空）；有柱时由 bars_view 挂进柱图容器
    let outer_ticks = move || {
        (!has_bars()).then(|| {
            view! { <div class="chart-ticks" id="matches-trend-ticks" aria-hidden="true"></div> }
        })
    };
    view! {
        <div class="card stats-card matches-trend chart col-12" style:display=display>
            <div class="trend-head">
                <h2 data-i18n="matches.trend">{tr.t("matches.trend")}</h2>
                {chart_table::toggle(tr, table, "matches-trend-toggle")}
                <div class="legend" class:hidden=move || table.get()>
                    {legend_item("sw win", "matches.filter.won", tr)}
                    {legend_item("sw tie", "matches.filter.tied", tr)}
                    {legend_item("sw loss", "matches.filter.lost", tr)}
                </div>
            </div>
            <div
                id="matches-trend-chart"
                class="trend-chart cols"
                class:hidden=move || table.get()
                role=chart_role
                aria-label=chart_aria
                aria-busy=chart_busy
                style:position=chart_position
            >
                {chart}
            </div>
            <div class="axis" id="matches-trend-axis" aria-hidden="true" class:hidden=move || table.get()></div>
            {outer_ticks}
            <div id="matches-rank-chart" class="rank-chart" class:hidden=move || table.get() || rank.with(Option::is_none)>
                {move || rank.get().map(rank_view)}
            </div>
            {tables}
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::types::{MatchMonthBarVM, MatchRankPointVM, TrendTickVM};

    use super::*;
    use crate::i18n::I18n;

    fn tr_with(pairs: &[(&str, &str)]) -> Tr {
        let tr = Tr::default();
        let dict: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    fn bar(
        ym: &str,
        w: i64,
        l: i64,
        tied: i64,
        height_pct: i64,
        year_mark: bool,
    ) -> MatchMonthBarVM {
        let decided = w + l;
        MatchMonthBarVM {
            ym: ym.to_owned(),
            w,
            l,
            tied,
            total: w + l + tied,
            rate: if decided > 0 {
                (w * 100 + decided / 2) / decided
            } else {
                0
            },
            height_pct,
            year_mark,
        }
    }

    #[test]
    fn trend_labels_mark_year_changes() {
        assert_eq!(trend_label("2026-08", false), "08");
        assert_eq!(trend_label("2027-01", true), "01 '27");
        assert_eq!(trend_label("", true), " '", "畸形键不 panic");
    }

    #[test]
    fn trend_bars_follow_the_host_projection() {
        // rendererCharts.test.ts「趋势图纵轴…（UI-12）」：max 7 → 刻度 7 / 4 / 0，4 按 4/7 定位
        let tr = tr_with(&[
            ("matches.monthBar", "{ym}：{n}场 {rate}%"),
            ("matches.trendAria", "按月趋势：{list}"),
        ]);
        let trend = MatchMonthTrendVM {
            max: 7,
            ticks: vec![
                TrendTickVM {
                    frac: 0.0,
                    value: 7,
                },
                TrendTickVM {
                    frac: 1.0 - 4.0 / 7.0,
                    value: 4,
                },
                TrendTickVM {
                    frac: 1.0,
                    value: 0,
                },
            ],
            bars: vec![
                bar("2025-12", 4, 3, 0, 100, false),
                bar("2026-01", 2, 1, 1, 57, true),
            ],
        };
        let m = trend_bars(tr, &trend).expect("有柱");
        assert_eq!(m.cols[0].tip, "2025-12：7场 57%");
        assert_eq!(m.cols[1].label, "01 '26");
        assert_eq!(m.cols[1].height, "57%");
        assert_eq!(
            (
                m.cols[1].loss.as_str(),
                m.cols[1].tie.as_str(),
                m.cols[1].win.as_str()
            ),
            ("1", "1", "2"),
            "负 / 平 / 胜三段"
        );
        // 同 TS 用例的写法：`${(1 - 4 / 7) * 100}%`
        let mid = format!("{}%", js_num((1.0 - 4.0 / 7.0) * 100.0));
        assert_eq!(
            m.ticks.iter().map(|t| t.top.as_str()).collect::<Vec<_>>(),
            ["0%", mid.as_str(), "100%"],
        );
        assert_eq!(
            m.ticks.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
            ["7", "4", "0"]
        );
        assert_eq!(m.aria, "按月趋势：2025-12：7场 57% · 2026-01：4场 67%");
        let empty = MatchMonthTrendVM::default();
        assert_eq!(trend_bars(tr, &empty), None);
    }

    #[test]
    fn trend_body_distinguishes_pending_failed_and_empty() {
        let tr = tr_with(&[]);
        assert_eq!(
            trend_body(tr, None, false),
            TrendBody::Pending { failed: false }
        );
        assert_eq!(
            trend_body(tr, None, true),
            TrendBody::Pending { failed: true }
        );
        let s = MatchSummary {
            total: 3,
            ..MatchSummary::default()
        };
        assert_eq!(
            trend_body(tr, Some(&s), true),
            TrendBody::NoStats,
            "宿主过旧没给 monthTrend"
        );
    }

    /// TS `renderMatchCharts` / `renderChartsPending` 的显隐两分支（w-d2b D-2）。
    #[test]
    fn charts_collapse_follows_summary_then_loaded_rows() {
        // 摘要在手：只看非战棋局数，已加载记录不参与
        assert!(charts_collapsed(Some(0), true), "只有战棋局 / 筛到战棋");
        assert!(!charts_collapsed(Some(5), false));
        // 摘要缺席（在途 / 失败退避中）：已加载记录里有非战棋局才留骨架
        assert!(!charts_collapsed(None, true));
        assert!(
            charts_collapsed(None, false),
            "首页拉取失败且无记录 / 只加载到战棋局：与 total = 0 一样收起"
        );
    }

    fn series(points: usize, omitted: i64) -> MatchRankSeriesVM {
        MatchRankSeriesVM {
            format: "FT_STANDARD".to_owned(),
            latest_format: "FT_STANDARD".to_owned(),
            other_formats: 0,
            omitted,
            points: (0..points)
                .map(|i| MatchRankPointVM {
                    ts: i as i64,
                    score: 20 + i as i64,
                    label: None,
                })
                .collect(),
            last: Some(RankLabelVM {
                legend: None,
                tier: Some(RankTier::Diamond),
                n: Some(5),
            }),
        }
    }

    #[test]
    fn rank_chart_labels_and_notes_match_ts() {
        let tr = tr_with(&[
            ("matches.rankTrend", "段位曲线"),
            (
                "matches.rankTrendAria",
                "段位曲线：{n} 个点，最近一次 {last}",
            ),
            ("matches.showingLatest", "显示最近 {n} 场（共 {total} 场）"),
            ("matches.rankTrendOtherFormats", "只画{format}；另有 {n} 局"),
            (
                "matches.rankTrendFallback",
                "只画{format}：{latest}不足；另有 {n} 局",
            ),
            ("rank.diamond", "钻石"),
            ("slice.legend", "传说"),
            ("ft.FT_STANDARD", "标准"),
            ("ft.FT_WILD", "狂野"),
            ("misc.unknown", "未知"),
        ]);
        assert_eq!(rank_chart(tr, &series(1, 0)), None, "少于 2 个点不画");
        let r = rank_chart(tr, &series(3, 0)).expect("3 个点");
        assert_eq!(r.title, "段位曲线");
        assert_eq!(r.label, "钻石 5", "IR2-C-01 验收④：末点钻石 5");
        assert_eq!(r.aria, "段位曲线：3 个点，最近一次 钻石 5");
        assert_eq!(r.values, [20.0, 21.0, 22.0]);
        assert_eq!(r.note, None, "单赛制无说明行");

        let capped = rank_chart(tr, &series(2, 5)).expect("2 个点");
        assert_eq!(capped.title, "段位曲线 · 显示最近 2 场（共 7 场）");

        let mut other = series(2, 0);
        other.other_formats = 2;
        assert_eq!(
            rank_chart(tr, &other).and_then(|r| r.note).as_deref(),
            Some("只画标准；另有 2 局")
        );
        let mut fallback = series(2, 0);
        fallback.latest_format = String::new();
        fallback.other_formats = 1;
        assert_eq!(
            rank_chart(tr, &fallback).and_then(|r| r.note).as_deref(),
            Some("只画标准：未知不足；另有 1 局"),
            "IR-E-10-r1：改画时写明最近一局的赛制"
        );
    }

    #[test]
    fn rank_label_text_matches_rank_text() {
        let tr = tr_with(&[("slice.legend", "传说"), ("rank.gold", "黄金")]);
        let legend = RankLabelVM {
            legend: Some(1234),
            tier: None,
            n: None,
        };
        assert_eq!(rank_label_text(tr, Some(&legend)), "传说 #1234");
        let gold = RankLabelVM {
            legend: None,
            tier: Some(RankTier::Gold),
            n: Some(10),
        };
        assert_eq!(rank_label_text(tr, Some(&gold)), "黄金 10");
        assert_eq!(rank_label_text(tr, None), "");
        assert_eq!(rank_label_text(tr, Some(&RankLabelVM::default())), "");
    }
}
