//! 战棋统计卡 `#matches-bg-stats`（M-06；对照 `src/renderer/src/appMatches/charts.ts` 的 `renderBgStats`
//! 与 `appMatches/bgInsights.ts` 的 `buildPlaceWall` / `renderBgDuoOverview` / `renderDuoHeroes` /
//! `drawRatingCurve` / `renderBgRatingCurves`）。
//!
//! - 单人 / Duo 两桶的总览四格、名次墙、英雄表读宿主 `bgStats`（r10 补缺，hm-data `matches::panels::match_bg_stats`：
//!   场均、前四 / 前二 / 第一率、名次墙档数校验、英雄按局数降序都由宿主算好；B3-11，Duo 以前二为胜）；
//! - 两条 MMR 曲线读宿主新字段 `bgRatingSeries`（整个筛选范围、每条 ≤ 2000 点，首末 / 区间变化由宿主算），
//!   `omitted > 0` 时标题补「显示最近 n 场（共 m 场）」；
//! - 摘要缺席时整卡收起（IR2-A-01）；宿主两桶都没给（单人、Duo 都没有局）时收起。
//!
//! 前端只剩格式化（场均 `toFixed(1)`、`n%`、缺省写「—」）。名次墙（[`place_wall`]）、小格（[`mini_metric`]）与
//! [`pct_text`] / [`signed_delta`] 也给今日会话卡用（会话数据来自帧上的 `SessionRecapVM`）。

use crate::app::MainMatchSummary as MatchSummary;
use hm_contract::match_views::{MatchBgBucketStatsVM, MatchBgHeroRowVM};
use hm_contract::types::MatchRatingCurveVM;
use leptos::prelude::*;

use super::chart_table;
use super::sparkline::sparkline;
use super::trend::showing_latest;
use super::MatchesCtx;
use crate::app::use_app;
use crate::i18n::Tr;
use crate::pages::{js_num, js_round, to_fixed};

/// 名次墙的轨道高度（px，`shared/overlay/geometry.ts` 的 `BG_PLACE_WALL_TRACK_PX`）。
const PLACE_WALL_TRACK_PX: i64 = 40;

/* ───────────────────────── 共用小件（今日会话卡也用） ───────────────────────── */

/// `pctText(num, den)`：`den > 0` 且有值时 `round(num / den × 100)%`，否则「—」。
pub(crate) fn pct_text(num: Option<i64>, den: i64) -> String {
    match num {
        Some(num) if den > 0 => format!("{}%", js_num(js_round(num as f64 / den as f64 * 100.0))),
        _ => "—".to_owned(),
    }
}

/// `signedDelta`：`+86` / `-50` / `0`；缺省「—」。
pub(crate) fn signed_delta(n: Option<i64>) -> String {
    match n {
        Some(n) if n > 0 => format!("+{n}"),
        Some(n) => n.to_string(),
        None => "—".to_owned(),
    }
}

/// 场均名次一位小数；宿主没给（没有名次）写「—」。
fn avg_cell(avg: Option<f64>) -> String {
    avg.map_or_else(|| "—".to_owned(), |avg| to_fixed(avg, 1))
}

/// 百分比格：宿主给了就写 `n%`，否则「—」。
fn pct_cell(rate: Option<i64>) -> String {
    rate.map_or_else(|| "—".to_owned(), |rate| format!("{rate}%"))
}

/// 名次墙柱高（px，`bgPlaceBarHeightPx`）：按轨道像素算，下限 2（P2-27）。
pub(crate) fn place_bar_height_px(count: i64, max: i64) -> i64 {
    let m = max.max(1) as f64;
    let n = count.max(0) as f64;
    (js_round(n / m * PLACE_WALL_TRACK_PX as f64) as i64).max(2)
}

/// 名次墙（`buildPlaceWall`）：`counts[i]` = 第 i+1 名的局数；`win_cut` 之后的名次挂 `.bottom`（单人 4、Duo 2，
/// IR2-E-17：会话墙与统计墙同一份）。
pub(crate) fn place_wall(tr: Tr, counts: &[i64], win_cut: usize) -> impl IntoView {
    let max = counts.iter().copied().fold(1, i64::max);
    let tip = tr.t("matches.bgPlaceWall")();
    let cols = counts
        .iter()
        .enumerate()
        .map(|(i, &count)| {
            let class = if i >= win_cut { "col bottom" } else { "col" };
            let height = format!("{}px", place_bar_height_px(count, max));
            view! {
                <span class=class>
                    <i style:height=height></i>
                    <span>{(i + 1).to_string()}</span>
                </span>
            }
        })
        .map(IntoAny::into_any)
        .collect_view();
    view! {
        <div class="bg-place-wall" data-tip=tip.clone() title=tip>
            {cols}
        </div>
    }
}

/// `.metric.mini` 小格；`mark_empty` 时值为「—」挂 `.value.empty`（`appendMiniMetrics`；战棋总览四格不挂）。
pub(crate) fn mini_metric(label: String, value: String, mark_empty: bool) -> impl IntoView {
    let class = if mark_empty && value == "—" {
        "value empty"
    } else {
        "value"
    };
    view! {
        <div class="metric mini">
            <div class="label">{label}</div>
            <div class=class>{value}</div>
        </div>
    }
}

/* ───────────────────────── 纯函数：卡片模型 ───────────────────────── */

/// 英雄表的一行：英雄 / 场次 / 场均 / 前四率（Duo 前二率）/ 第一率。
#[derive(Clone, Debug, PartialEq)]
struct HeroRow {
    /// 单人表挂 `data-card-id`（基础英雄 id，悬停出英雄大图）；Duo 表不挂
    card_id: Option<String>,
    cells: [String; 5],
}

#[derive(Clone, Debug, PartialEq)]
struct DuoBlock {
    cells: Vec<(String, String)>,
    /// 名次墙（4 档且有局时）；空 = 不画
    wall: Vec<i64>,
    heroes: Vec<HeroRow>,
}

#[derive(Clone, Debug, PartialEq)]
struct Curve {
    title: String,
    values: Vec<f64>,
    aria: String,
    last: String,
}

#[derive(Clone, Debug, PartialEq)]
struct BgModel {
    /// 单人总览四格；单人 0 局时为空（总览整行收起，IR2-E-23）
    overview: Vec<(String, String)>,
    /// 单人名次墙（摘要 `places` 8 档且有局时）
    wall: Vec<i64>,
    duo: Option<DuoBlock>,
    solo_curve: Option<Curve>,
    duo_curve: Option<Curve>,
    /// 单人英雄表；`None` = 单人 0 局，整块收起（IR-B-06-r1）
    heroes: Option<Vec<HeroRow>>,
}

/// 英雄表一行（宿主 `MatchBgHeroRowVM`，行序照宿主：局数降序）。
fn hero_row(card_id: Option<String>, h: &MatchBgHeroRowVM) -> HeroRow {
    HeroRow {
        card_id,
        cells: [
            h.name.clone(),
            h.games.to_string(),
            avg_cell(h.avg),
            pct_cell(h.top_rate),
            pct_cell(h.top1_rate),
        ],
    }
}

/// Duo 块（宿主 `bgStats.duo`：前二率、4 档名次墙）。
fn duo_block(tr: Tr, duo: &MatchBgBucketStatsVM) -> DuoBlock {
    let cells = vec![
        (tr.t("matches.bgGames")(), duo.games.to_string()),
        (tr.t("matches.bgAvgPlace")(), avg_cell(duo.avg)),
        (tr.t("matches.bgTop2")(), pct_cell(duo.top_rate)),
        (tr.t("matches.bgTop1")(), pct_cell(duo.top1_rate)),
    ];
    DuoBlock {
        cells,
        wall: duo.wall.clone(),
        heroes: duo.heroes.iter().map(|h| hero_row(None, h)).collect(),
    }
}

/// 一条 MMR 曲线（`drawRatingCurve`）：少于 2 个点 / 没有统计时不画。
fn curve(tr: Tr, label: String, c: &MatchRatingCurveVM) -> Option<Curve> {
    let stats = c.stats.as_ref()?;
    let n = c.points.len();
    if n < 2 {
        return None;
    }
    let (last, delta) = (stats.last.to_string(), signed_delta(Some(stats.delta)));
    let line = tr.fmt(
        "matches.bgRatingLine",
        &[
            ("label", label.as_str()),
            ("last", last.as_str()),
            ("delta", delta.as_str()),
        ],
    );
    let title = if c.omitted > 0 {
        format!("{line} · {}", showing_latest(tr, n, c.omitted))
    } else {
        line
    };
    let aria = tr.fmt_plural(
        "matches.bgRatingAria",
        n as i64,
        &[("label", label.as_str()), ("last", last.as_str())],
    );
    Some(Curve {
        title,
        values: c.points.iter().map(|p| p.rating as f64).collect(),
        aria,
        last,
    })
}

/// 整卡模型；`None` = 整卡收起（摘要缺席 / 旧宿主没给 `bgStats`，或单人、Duo 都没有局）。
fn bg_model(tr: Tr, s: &MatchSummary) -> Option<BgModel> {
    let stats = s.bg_stats.as_ref()?;
    if stats.solo.is_none() && stats.duo.is_none() {
        return None;
    }
    let solo = stats.solo.as_ref();
    // 单人 0 局（宿主不给 solo）时不摆 0 / — 四格（IR2-E-23）
    let overview = solo
        .map(|b| {
            vec![
                (tr.t("matches.bgGames")(), b.games.to_string()),
                (tr.t("matches.bgAvgPlace")(), avg_cell(b.avg)),
                (tr.t("matches.bgTop4")(), pct_cell(b.top_rate)),
                (tr.t("matches.bgTop1")(), pct_cell(b.top1_rate)),
            ]
        })
        .unwrap_or_default();
    // 名次墙只读摘要的全量 places（IR2-A-01），档数 / 全 0 校验在宿主
    let wall = solo.map(|b| b.wall.clone()).unwrap_or_default();
    let series = s.bg_rating_series.as_ref();
    // 单人表挂基础英雄 id（悬停出英雄大图）
    let heroes = solo.map(|b| {
        b.heroes
            .iter()
            .map(|h| hero_row(Some(h.card_id.clone()), h))
            .collect()
    });
    Some(BgModel {
        overview,
        wall,
        duo: stats.duo.as_ref().map(|d| duo_block(tr, d)),
        solo_curve: series.and_then(|r| curve(tr, tr.t("matches.bgRatingSolo")(), &r.solo)),
        duo_curve: series.and_then(|r| curve(tr, tr.t("matches.bgRatingDuo")(), &r.duo)),
        heroes,
    })
}

/* ───────────────────────── 视图 ───────────────────────── */

fn hero_row_view(row: HeroRow) -> impl IntoView {
    let cells = row
        .cells
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            let tip = (!text.is_empty()).then(|| text.clone());
            let class = (i > 0).then_some("num");
            view! {
                <td class=class data-tip=tip.clone() title=tip>
                    {text}
                </td>
            }
        })
        .map(IntoAny::into_any)
        .collect_view();
    view! { <tr data-card-id=row.card_id>{cells}</tr> }
}

fn curve_view(c: Option<Curve>) -> impl IntoView {
    c.map(|c| {
        view! {
            <div class="hint">{c.title}</div>
            {sparkline(&c.values, c.aria, c.last)}
        }
    })
}

fn overview_view(tr: Tr, m: &BgModel) -> impl IntoView {
    let cells = m
        .overview
        .iter()
        .map(|(label, value)| mini_metric(label.clone(), value.clone(), false))
        .map(IntoAny::into_any)
        .collect_view();
    let wall = (!m.wall.is_empty()).then(|| place_wall(tr, &m.wall, 4));
    view! {
        {cells}
        {wall}
    }
}

fn duo_view(tr: Tr, duo: Option<&DuoBlock>) -> impl IntoView {
    let (overview, heroes) = match duo {
        Some(d) => {
            let cells = d
                .cells
                .iter()
                .map(|(label, value)| mini_metric(label.clone(), value.clone(), true))
                .map(IntoAny::into_any)
                .collect_view();
            let wall = (!d.wall.is_empty()).then(|| place_wall(tr, &d.wall, 2));
            let heroes = d
                .heroes
                .iter()
                .cloned()
                .map(hero_row_view)
                .map(IntoAny::into_any)
                .collect_view();
            (Some((cells, wall)), Some(heroes))
        }
        None => (None, None),
    };
    view! {
        <h3 data-i18n="matches.bgDuoTitle">{tr.t("matches.bgDuoTitle")}</h3>
        <div id="matches-bg-duo-overview" class="bg-overview metric-row">
            {overview}
        </div>
        // IR-B-06：Duo 英雄表（前二率，Duo 以前二为胜）
        <div class="table-wrap">
            <table id="matches-bg-duo-heroes" class="table bg-heroes-table">
                <thead>
                    <tr>
                        <th data-i18n="matches.bgHero">{tr.t("matches.bgHero")}</th>
                        <th class="num" data-i18n="matches.bgGames">{tr.t("matches.bgGames")}</th>
                        <th class="num" data-i18n="matches.bgAvgPlace">{tr.t("matches.bgAvgPlace")}</th>
                        <th class="num" data-i18n="matches.bgTop2">{tr.t("matches.bgTop2")}</th>
                        <th class="num" data-i18n="matches.bgTop1">{tr.t("matches.bgTop1")}</th>
                    </tr>
                </thead>
                <tbody id="matches-bg-duo-heroes-body">{heroes}</tbody>
            </table>
        </div>
    }
}

/// 单人英雄表体：没有英雄时一行「暂无统计数据」（R-25：跨满 5 列）。
fn heroes_body(tr: Tr, heroes: Option<&[HeroRow]>) -> AnyView {
    match heroes {
        Some([]) => view! {
            <tr>
                <td colspan="5" class="empty-state empty-state-inline">
                    {tr.t("matches.noStats")}
                </td>
            </tr>
        }
        .into_any(),
        Some(rows) => rows
            .iter()
            .cloned()
            .map(hero_row_view)
            .map(IntoAny::into_any)
            .collect_view()
            .into_any(),
        // 收起时也清掉旧行：切换筛选（有单人局 → 只打 Duo）不留陈旧行
        None => ().into_any(),
    }
}

/// 战棋统计卡（index.html `#matches-bg-stats` 1:1）。
#[component]
pub(crate) fn BgStatsCard() -> AnyView {
    let ctx = use_app();
    let tr = ctx.tr;
    let mc = expect_context::<MatchesCtx>();
    let table = RwSignal::new(false);
    let tables = move || {
        table.get().then(|| {
            mc.summary.with(|s| {
                let lang = ctx
                    .state
                    .with(|s| super::lang_or_default(s.as_ref().map_or("", |s| s.lang.as_str())));
                s.as_ref()
                    .and_then(|s| s.bg_rating_series.as_ref())
                    .map(|series| {
                        [
                            (&series.solo, "matches.bgRatingSolo"),
                            (&series.duo, "matches.bgRatingDuo"),
                        ]
                        .into_iter()
                        .filter(|(c, _)| !c.points.is_empty())
                        .map(|(c, key)| {
                            let rows = c
                                .points
                                .iter()
                                .map(|p| vec![chart_table::time(&lang, p.ts), p.rating.to_string()])
                                .collect();
                            chart_table::table(
                                tr,
                                tr.get(key),
                                &["matches.time", "matches.rating"],
                                rows,
                                (c.omitted > 0)
                                    .then(|| showing_latest(tr, c.points.len(), c.omitted)),
                            )
                        })
                        .collect_view()
                    })
            })
        })
    };
    let model = Memo::new(move |_| {
        mc.summary
            .with(|s| s.as_ref().and_then(|s| bg_model(tr, s)))
    });
    let card_hidden = move || model.with(Option::is_none);
    let overview_hidden = move || model.with(|m| m.as_ref().is_none_or(|m| m.overview.is_empty()));
    let overview = move || model.with(|m| m.as_ref().map(|m| overview_view(tr, m)));
    let duo_hidden = move || model.with(|m| m.as_ref().is_none_or(|m| m.duo.is_none()));
    let duo = move || model.with(|m| duo_view(tr, m.as_ref().and_then(|m| m.duo.as_ref())));
    let solo_curve = move || model.with(|m| m.as_ref().and_then(|m| m.solo_curve.clone()));
    let duo_curve = move || model.with(|m| m.as_ref().and_then(|m| m.duo_curve.clone()));
    let rating_hidden = move || {
        if table.get() {
            return mc.summary.with(|s| {
                s.as_ref()
                    .and_then(|s| s.bg_rating_series.as_ref())
                    .is_none_or(|r| r.solo.points.is_empty() && r.duo.points.is_empty())
            });
        }
        model.with(|m| {
            m.as_ref()
                .is_none_or(|m| m.solo_curve.is_none() && m.duo_curve.is_none())
        })
    };
    let heroes_hidden = move || model.with(|m| m.as_ref().is_none_or(|m| m.heroes.is_none()));
    let heroes =
        move || model.with(|m| heroes_body(tr, m.as_ref().and_then(|m| m.heroes.as_deref())));
    view! {
        <div id="matches-bg-stats" class="card stats-card matches-bg-stats col-12" class:hidden=card_hidden>
            <div class="trend-head">
                <div class="stats-heading">
                    <h2 data-i18n="matches.bgTitle">{tr.t("matches.bgTitle")}</h2>
                    <p class="hint stats-scope">{tr.t("matches.bgScope")}</p>
                </div>
                {chart_table::toggle(tr, table, "matches-rating-toggle")}
            </div>
            <div id="matches-bg-overview" class="bg-overview metric-row" class:hidden=overview_hidden>
                {overview}
            </div>
            // Duo 汇总（B3-11 分桶，WP-4B 补展示）与单人 / Duo 两条 MMR 曲线（F1-04）
            <div id="matches-bg-duo" class="bg-duo-block" class:hidden=duo_hidden>
                {duo}
            </div>
            <div id="matches-bg-rating" class="bg-rating-block" class:hidden=rating_hidden>
                <h3 data-i18n="matches.bgRatingTitle">{tr.t("matches.bgRatingTitle")}</h3>
                <div
                    id="matches-bg-rating-solo"
                    class="rank-chart"
                    class:hidden=move || table.get() || solo_curve().is_none()
                >
                    {move || curve_view(solo_curve())}
                </div>
                <div
                    id="matches-bg-rating-duo"
                    class="rank-chart"
                    class:hidden=move || table.get() || duo_curve().is_none()
                >
                    {move || curve_view(duo_curve())}
                </div>
                {tables}
            </div>
            // IR-B-06-r1：只打 Duo、单人 0 局时整块隐藏，不留一张空表头 + 「暂无统计数据」
            <div id="matches-bg-heroes-wrap" class="table-wrap" class:hidden=heroes_hidden>
                <table id="matches-bg-heroes" class="table bg-heroes-table">
                    <thead>
                        <tr>
                            <th data-i18n="matches.bgHero">{tr.t("matches.bgHero")}</th>
                            <th class="num" data-i18n="matches.bgGames">{tr.t("matches.bgGames")}</th>
                            <th class="num" data-i18n="matches.bgAvgPlace">{tr.t("matches.bgAvgPlace")}</th>
                            <th class="num" data-i18n="matches.bgTop4">{tr.t("matches.bgTop4")}</th>
                            <th class="num" data-i18n="matches.bgTop1">{tr.t("matches.bgTop1")}</th>
                        </tr>
                    </thead>
                    <tbody id="matches-bg-heroes-body">{heroes}</tbody>
                </table>
            </div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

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

    fn summary(patch: serde_json::Value) -> MatchSummary {
        let mut base = serde_json::json!({
            "w": 0, "l": 0, "tied": 0, "total": 0,
            "byClass": {}, "vsClass": {}, "months": {}, "byCoin": {}, "byDuration": {},
            "facets": { "gameTypes": [], "myClasses": [], "formatTypes": [], "months": [], "oppClasses": [] },
            "bg": { "games": 0, "placeN": 0, "placeSum": 0, "top4": 0, "top1": 0, "heroes": {} }
        });
        if let (Some(obj), Some(extra)) = (base.as_object_mut(), patch.as_object()) {
            for (k, v) in extra {
                obj.insert(k.clone(), v.clone());
            }
        }
        serde_json::from_value(base).expect("摘要样例")
    }

    #[test]
    fn small_formatters_match_ts() {
        assert_eq!(pct_text(Some(2), 3), "67%");
        assert_eq!(pct_text(Some(1), 8), "13%", "12.5 → Math.round 进位");
        assert_eq!(pct_text(Some(1), 0), "—");
        assert_eq!(pct_text(None, 4), "—");
        assert_eq!(signed_delta(Some(86)), "+86");
        assert_eq!(signed_delta(Some(-50)), "-50");
        assert_eq!(signed_delta(Some(0)), "0");
        assert_eq!(signed_delta(None), "—");
        assert_eq!(avg_cell(Some(10.0 / 3.0)), "3.3");
        assert_eq!(avg_cell(None), "—");
        assert_eq!(pct_cell(Some(67)), "67%");
        assert_eq!(pct_cell(None), "—");
    }

    #[test]
    fn place_bar_heights_use_track_pixels() {
        assert_eq!(place_bar_height_px(3, 3), 40);
        assert_eq!(place_bar_height_px(0, 3), 2, "下限 2px");
        assert_eq!(place_bar_height_px(1, 3), 13);
        assert_eq!(place_bar_height_px(-1, 0), 2);
    }

    #[test]
    fn hidden_without_bg_games_and_solo_only_overview() {
        let tr = tr_with(&[]);
        assert_eq!(
            bg_model(tr, &summary(serde_json::json!({}))),
            None,
            "旧宿主没给 bgStats"
        );
        assert_eq!(
            bg_model(tr, &summary(serde_json::json!({ "bgStats": {} }))),
            None,
            "宿主两桶都没给：整卡收起"
        );
        // rendererBgSplit.test.ts「IR-H2-04：只有战棋局」：3 局 / 3.3 / 67%（宿主口径见 hm-data
        // `bg_stats_solo_bucket_matches_ts`，这里按宿主会给的 bgStats 写死）
        let s = summary(serde_json::json!({
            "bgStats": {
                "solo": {
                    "games": 3, "placeN": 3, "avg": 10.0 / 3.0, "topRate": 67, "top1Rate": 33,
                    "wall": [1, 0, 1, 0, 1, 0, 0, 0],
                    "heroes": [
                        { "cardId": "B", "name": "乙", "games": 2 },
                        { "cardId": "A", "name": "甲", "games": 1, "avg": 1.0, "topRate": 100, "top1Rate": 100 }
                    ]
                }
            }
        }));
        let m = bg_model(tr, &s).expect("有单人局");
        assert_eq!(
            m.overview
                .iter()
                .map(|(_, v)| v.as_str())
                .collect::<Vec<_>>(),
            ["3", "3.3", "67%", "33%"]
        );
        assert_eq!(m.wall, [1, 0, 1, 0, 1, 0, 0, 0]);
        assert_eq!(m.duo, None);
        let heroes = m.heroes.expect("单人英雄表");
        assert_eq!(
            heroes[0].cells,
            ["乙", "2", "—", "—", "—"].map(str::to_owned),
            "按局数降序"
        );
        assert_eq!(heroes[0].card_id.as_deref(), Some("B"));
        assert_eq!(heroes[1].cells[3], "100%");
    }

    #[test]
    fn duo_only_hides_solo_parts_and_uses_top2() {
        // IR-B-06 / IR2-E-23：只打 Duo —— 单人总览与英雄表收起，Duo 块用前二率（宿主 `bgStats.duo`）
        let tr = tr_with(&[]);
        let s = summary(serde_json::json!({
            "bgStats": {
                "duo": {
                    "games": 4, "placeN": 4, "avg": 2.25, "topRate": 75, "top1Rate": 25,
                    "wall": [1, 2, 1, 0],
                    "heroes": [
                        { "cardId": "D", "name": "丁", "games": 4, "avg": 2.25, "topRate": 75, "top1Rate": 25 }
                    ]
                }
            }
        }));
        let m = bg_model(tr, &s).expect("有 Duo 局");
        assert!(m.overview.is_empty(), "单人 0 局不摆 0 / — 四格");
        assert_eq!(m.heroes, None, "IR-B-06-r1：单人英雄表整块收起");
        let duo = m.duo.expect("Duo 块");
        assert_eq!(
            duo.cells
                .iter()
                .map(|(_, v)| v.as_str())
                .collect::<Vec<_>>(),
            ["4", "2.3", "75%", "25%"]
        );
        assert_eq!(duo.wall, [1, 2, 1, 0]);
        assert_eq!(duo.heroes[0].card_id, None, "Duo 表不挂卡图");
        assert_eq!(duo.heroes[0].cells[3], "75%");
    }

    #[test]
    fn rating_curves_need_two_points_and_note_omitted() {
        let tr = tr_with(&[
            ("matches.bgRatingSolo", "单人 MMR"),
            ("matches.bgRatingDuo", "双人 MMR"),
            ("matches.bgRatingLine", "{label}：{last}（区间 {delta}）"),
            (
                "matches.bgRatingAria",
                "{label} 曲线：{n} 个点，最近 {last}",
            ),
            ("matches.showingLatest", "显示最近 {n} 场（共 {total} 场）"),
        ]);
        let s = summary(serde_json::json!({
            "bgStats": {
                "solo": { "games": 2, "placeN": 2, "avg": 3.0, "topRate": 50, "top1Rate": 0, "wall": [], "heroes": [] }
            },
            "bgRatingSeries": {
                "solo": {
                    "omitted": 3,
                    "points": [{ "ts": 1, "rating": 6400 }, { "ts": 2, "rating": 6486 }],
                    "stats": { "first": 6400, "last": 6486, "delta": 86, "min": 6400, "max": 6486 }
                },
                "duo": {
                    "omitted": 0,
                    "points": [{ "ts": 1, "rating": 5000 }],
                    "stats": { "first": 5000, "last": 5000, "delta": 0, "min": 5000, "max": 5000 }
                }
            }
        }));
        let m = bg_model(tr, &s).expect("有单人局");
        let solo = m.solo_curve.expect("两个点画曲线");
        assert_eq!(
            solo.title,
            "单人 MMR：6486（区间 +86） · 显示最近 2 场（共 5 场）"
        );
        assert_eq!(solo.aria, "单人 MMR 曲线：2 个点，最近 6486");
        assert_eq!(solo.last, "6486");
        assert_eq!(solo.values, [6400.0, 6486.0]);
        assert_eq!(m.duo_curve, None, "MMR 不足两个点不画曲线");
        assert_eq!(
            m.heroes,
            Some(Vec::new()),
            "有单人局但没有英雄：表体出空态行"
        );
    }
}
