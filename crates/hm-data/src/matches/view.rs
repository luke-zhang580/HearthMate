//! 战绩摘要的展示投影（WASM 重写批 1，台账 `ir2/raw/C.md` §4.3「前端不重算宿主口径」）。
//!
//! 摘要（[`super::MatchStore::summary`] / [`super::MatchStore::deck_stats`]）只给原始的胜负桶；
//! 这些桶怎么排、胜率怎么取整、条是什么色阶、分享图画哪几行，此前都在渲染层现算
//! （`appMatches/charts.ts` 的 `renderBarSummary`、`appMatches/share.ts`、`shared/matchInsights.ts` 的
//! `bgPlaceHeadline`）。WASM 渲染层只绑定 VM，于是按同一口径在这里算好：
//!
//! | TS | Rust |
//! | --- | --- |
//! | `renderBarSummary` 的排序（局数降序）+ `appendBarRow` 的胜率 / `wrTone` / `SAMPLE_MIN` | [`wl_bar_rows_by_total`] |
//! | `bgPlaceHeadline` | [`bg_place_headline`] |
//! | `buildShareImageDataUrl` / `drawBgLowerHalf` 画的数字 | [`match_share_card`] |
//!
//! WASM 批 2（M-06：摘要为唯一口径）再把战绩页里仍在前端现算的数值挪过来，同样只附在回包上：
//!
//! | TS | Rust |
//! | --- | --- |
//! | `appMatches/charts.ts` `renderRankSparkline` 的取点 / 选赛制 / 末点标注（`shared/matches.ts` `matchRankScore` / `rankMedalParts`） | `match_rank_series` → `MatchSummary.rankSeries` |
//! | `shared/matchInsights.ts` `bgRatingSeries` + `ratingSeriesStats` | `match_bg_rating_series` → `bgRatingSeries` |
//! | `charts.ts` `renderMatchTrend` 的柱高 / 胜率 / 跨年 + `trendTicks` | `match_month_trend` → `monthTrend` |
//! | `shared/matches.ts` `facetOptions`（筛选下拉保留选中值） | `match_filter_options` → `filterOptions` |
//! | `charts.ts` `renderBgOnlyMetrics` + `matchInsights.ts` `bgBestPlace` | `bg_only_metrics` → `bgOnlyMetrics` |
//!
//! r10 补缺：指标卡① 的色阶 / 样本标记（`shareCard.rateTone` / `lowSample`）、场均名次色档（`avgTone`，
//! [`super::record::place_tone`]）在本文件；四宫格行等卡片级投影在 [`super::panels`]。
//!
//! 摘要本体（存储层、`fixtures/golden/matches`）不带这些派生字段：卡组战绩在构建时顺手挂上
//! `byOppRows`，其余由 `get-match-summary` 命令经 [`super::MatchStore::summary_reply`] →
//! [`attach_summary_views`] 从摘要与同一遍筛选出的记录派生后附上。

use hm_core::game_type::{is_battlegrounds_duo, is_battlegrounds_type};
use hm_core::types::{
    BgPlaceHeadlineVM, MatchBgOnlyMetricsVM, MatchBgRatingSeriesVM, MatchMonthBarVM,
    MatchMonthTrendVM, MatchRankPointVM, MatchRankSeriesVM, MatchRatingCurveVM, MatchRatingPointVM,
    MatchRatingStatsVM, MatchRecord, MatchShareBgHeroVM, MatchShareCardVM, MatchSummary,
    MatchSummaryBg, MatchSummaryBucket, MatchSummaryFacets, RankMedal, TrendTickVM, WlBarRowVM,
};
use indexmap::IndexMap;

use super::filter::MatchFilter;

/// 列表只投影当前七列与交互标记，不克隆回放数组、备注正文或未知持久化字段。
#[must_use]
pub fn match_page_row(
    record: &MatchRecord,
    key: &str,
    archived: bool,
) -> hm_core::ipc::MatchPageRow {
    hm_core::ipc::MatchPageRow {
        record_key: key.to_owned(),
        ts: record.ts,
        result: record.result.clone(),
        turns: record.turns,
        duration_sec: record.duration_sec,
        game_type: record.game_type.clone(),
        my_class: record.my_class.clone(),
        opp_class: record.opp_class.clone(),
        opp_name: record.opp_name.clone(),
        bg_place: record.bg_place,
        bg_hero_name: record.bg_hero_name.clone(),
        bg_hero_base_id: record
            .bg_hero_card_id
            .as_deref()
            .filter(|id| !id.is_empty() && is_battlegrounds_type(record.game_type.as_deref()))
            .map(|id| hm_core::bg::hero_picks::bg_hero_base_id(id).to_owned()),
        archived: archived.then_some(true),
        has_note: record
            .note
            .as_deref()
            .is_some_and(|note| !note.trim().is_empty()),
    }
}

/// 明细只在展开时取；原始调度数据派生成界面所需的留牌对比。
#[must_use]
pub fn match_detail(
    record: MatchRecord,
    key: String,
    revision: u64,
) -> hm_core::ipc::MatchDetailReply {
    hm_core::ipc::MatchDetailReply {
        record_key: key,
        revision,
        deck_name: record.deck_name,
        format_type: record.format_type,
        coin_play: record.coin_play,
        note: record.note,
        mulligan_view: record
            .mulligan
            .as_ref()
            .and_then(super::insights::match_mulligan_view),
        timeline: record.timeline,
        my_played: record.my_played,
        opp_played: record.opp_played,
        has_replay_source: record
            .source_key
            .as_deref()
            .is_some_and(|key| !key.is_empty()),
    }
}
use super::record::{
    match_rank_score, match_rate_from_wl, place_tone, rank_label, wr_tone, MATCH_ACTIVE_RECORDS_MAX,
};

/// 样本量阈值（TS `appMatches/ui.ts` 的 `SAMPLE_MIN`，规范 §3.6）：`0 < total < 200` 记「样本少」。
pub const WL_BAR_SAMPLE_MIN: i64 = 200;
/// 分享图「分职业胜率」取前几名。
const SHARE_TOP_CLASSES: usize = 5;
/// 分享图「月度趋势」取最近几个月。
const SHARE_MONTHS: usize = 8;
/// 分享图（只有战棋局时）英雄栏取前几名。
const SHARE_TOP_BG_HEROES: usize = 5;

/// 一个胜负桶 → 分桶条的一行（TS `appendBarRow` 的输入：胜率 `round(w / (w + l) * 100)`、色阶、低样本）。
/// 四宫格的时长条与归档按月条（[`super::panels`]）按固定顺序逐桶调它。
pub(super) fn wl_bar_row(key: &str, bucket: &MatchSummaryBucket) -> WlBarRowVM {
    let rate = match_rate_from_wl(bucket.w, bucket.l);
    WlBarRowVM {
        key: key.to_string(),
        w: bucket.w,
        l: bucket.l,
        tied: bucket.tied,
        total: bucket.total,
        rate,
        rate_tone: wr_tone(rate as f64),
        low_sample: bucket.total > 0 && bucket.total < WL_BAR_SAMPLE_MIN,
    }
}

/// 分桶条（TS `renderBarSummary(container, groups, …)` 缺省 `keepOrder = false` 的那条路）：按局数降序，
/// 同局数保持桶的原顺序（JS `Array.prototype.sort` 稳定）。
#[must_use]
pub fn wl_bar_rows_by_total(groups: &IndexMap<String, MatchSummaryBucket>) -> Vec<WlBarRowVM> {
    let mut rows: Vec<WlBarRowVM> = groups.iter().map(|(k, b)| wl_bar_row(k, b)).collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.total));
    rows
}

/// 百分比取整（JS `Math.round(part / whole * 100)`；`whole > 0` 由调用方保证）。
fn percent_of(part: i64, whole: i64) -> i64 {
    ((part as f64 / whole as f64) * 100.0).round() as i64
}

/// 战棋名次指标（TS `bgPlaceHeadline`）：单人桶有名次时取单人（前四率），否则 Duo 桶（前二率）；
/// 两桶都没有名次时 `None`。
#[must_use]
pub fn bg_place_headline(
    solo: Option<&MatchSummaryBg>,
    duo: Option<&MatchSummaryBg>,
) -> Option<BgPlaceHeadlineVM> {
    if let Some(solo) = solo.filter(|b| b.place_n > 0) {
        let avg = solo.place_sum as f64 / solo.place_n as f64;
        return Some(BgPlaceHeadlineVM {
            avg,
            rate: percent_of(solo.top4, solo.place_n),
            n: solo.place_n,
            duo: false,
            avg_tone: Some(place_tone(avg)),
        });
    }
    duo.filter(|b| b.place_n > 0).map(|duo| {
        let avg = duo.place_sum as f64 / duo.place_n as f64;
        BgPlaceHeadlineVM {
            avg,
            rate: percent_of(duo.top2.unwrap_or(0), duo.place_n),
            n: duo.place_n,
            duo: true,
            avg_tone: Some(place_tone(avg)),
        }
    })
}

/// 分享图要画的数字（TS `appMatches/share.ts`：`buildShareImageDataUrl` + `drawBgLowerHalf`）。
///
/// - 胜率、分职业、月度趋势只算非战棋局（摘要同口径，IR-H2-04）；
/// - 只有战棋局（非战棋 0 局、战棋有局，IR2-E-22）时下半幅换成战棋：英雄栏取 `bgHead.duo` 对应的桶
///   （没有名次指标时取单人桶），按局数取前 5、只算有名次的英雄；名次墙单人 8 档 / Duo 4 档；
/// - 月份按键升序取最近 8 个（键是 `YYYY-MM`，字典序即时间序）。
#[must_use]
pub fn match_share_card(summary: &MatchSummary) -> MatchShareCardVM {
    let solo = &summary.bg;
    let duo = summary.bg_duo.as_ref();
    let bg_games = solo.games + duo.map_or(0, |b| b.games);
    let bg_only = summary.total == 0 && bg_games > 0;
    let bg_head = bg_place_headline(Some(solo), duo);
    let head_duo = bg_head.as_ref().is_some_and(|h| h.duo);

    let mut classes = wl_bar_rows_by_total(&summary.by_class);
    classes.truncate(SHARE_TOP_CLASSES);

    let mut month_keys: Vec<&String> = summary.months.keys().collect();
    month_keys.sort();
    let skip = month_keys.len().saturating_sub(SHARE_MONTHS);
    let months: Vec<WlBarRowVM> = month_keys
        .into_iter()
        .skip(skip)
        .filter_map(|k| summary.months.get(k).map(|b| wl_bar_row(k, b)))
        .collect();

    let (bg_heroes, bg_places) = if bg_only {
        let bucket = if head_duo { duo.unwrap_or(solo) } else { solo };
        let mut heroes: Vec<_> = bucket.heroes.values().filter(|h| h.place_n > 0).collect();
        heroes.sort_by_key(|h| std::cmp::Reverse(h.games));
        let heroes: Vec<MatchShareBgHeroVM> = heroes
            .into_iter()
            .take(SHARE_TOP_BG_HEROES)
            .map(|h| {
                let top = if head_duo {
                    h.top2.unwrap_or(0)
                } else {
                    h.top4
                };
                let rate = percent_of(top, h.place_n);
                MatchShareBgHeroVM {
                    name: h.name.clone(),
                    games: h.games,
                    avg: h.place_sum as f64 / h.place_n as f64,
                    rate,
                    good: rate >= 50,
                }
            })
            .collect();
        let slots = if head_duo { 4 } else { 8 };
        let places = bucket.places.as_deref().unwrap_or_default();
        let wall: Vec<i64> = (0..slots)
            .map(|i| places.get(i).copied().unwrap_or(0).max(0))
            .collect();
        (heroes, wall)
    } else {
        (Vec::new(), Vec::new())
    };

    let rate = match_rate_from_wl(summary.w, summary.l);
    MatchShareCardVM {
        rate,
        bg_games,
        bg_only,
        bg_head,
        classes,
        months,
        bg_heroes,
        bg_places,
        bg_win_cut: if head_duo { 2 } else { 4 },
        // r10 补缺：战绩页指标卡① 的色阶与样本标记（TS `renderMatchMetrics`：`wrShape(rate)` / `wrTone(rate)`；
        // 有非战棋局且分出胜负的局数 < SAMPLE_MIN 时叠 ○「样本 n」）
        rate_tone: Some(wr_tone(rate as f64)),
        low_sample: Some(summary.total > 0 && summary.w + summary.l < WL_BAR_SAMPLE_MIN),
    }
}

/* ─────────────── WASM 批 2：逐局序列与图表数值（`get-match-summary` 回包附上） ─────────────── */

/// 逐局折线（段位 / MMR）一条最多下发多少个点：与活动集上限同值——TS 版只画渲染层已加载的记录，
/// 缓存上限同为 2000；「含归档」范围可以远超它，更早的点只报数（`omitted`）不下发。
pub const SERIES_MAX_POINTS: usize = MATCH_ACTIVE_RECORDS_MAX;

/// 这条记录的段位能不能进段位折线（TS `appMatches/charts.ts` 的 `rankPointEligible`，IR2-I-02）：
/// 只认天梯（`GT_RANKED`）的标准 / 狂野局；缺赛制的旧记录判不出档，照旧保留。
fn rank_point_eligible(record: &MatchRecord) -> bool {
    record.rank.is_some()
        && record.game_type.as_deref() == Some("GT_RANKED")
        && matches!(
            record.format_type.as_deref(),
            None | Some("FT_STANDARD" | "FT_WILD")
        )
}

/// 段位折线的一个候选点（选赛制之前）。
struct RankPoint<'a> {
    ts: i64,
    score: i64,
    rank: &'a RankMedal,
    /// `formatType`，缺赛制记空串（TS `m.formatType ?? ''`）
    format: &'a str,
}

/// 段位折线（TS `renderRankSparkline` 的取点、选赛制与标注；像素几何留在渲染层）。
///
/// 1. 合格记录按时间升序（稳定），打不出分（[`match_rank_score`] 为 `None`）的丢掉；
/// 2. 按赛制分组；先取最近一局所在赛制，它不足 2 点时改取「自己最近一局」最晚、且 ≥ 2 点的赛制
///    （同刻按首次出现先后），都不够就维持最近一局那个（点数 < 2，渲染层不画）；
/// 3. 其余赛制的点数进 `otherFormats`；本赛制超过 [`SERIES_MAX_POINTS`] 的只留最近的。
fn match_rank_series(records: &[&MatchRecord]) -> MatchRankSeriesVM {
    let mut eligible: Vec<&MatchRecord> = records
        .iter()
        .copied()
        .filter(|r| rank_point_eligible(r))
        .collect();
    eligible.sort_by_key(|r| r.ts);
    let all: Vec<RankPoint<'_>> = eligible
        .into_iter()
        .filter_map(|r| {
            let rank = r.rank.as_ref()?;
            Some(RankPoint {
                ts: r.ts,
                score: match_rank_score(rank)?,
                rank,
                format: r.format_type.as_deref().unwrap_or(""),
            })
        })
        .collect();
    let latest_format: &str = all.last().map_or("", |p| p.format);
    let mut by_format: IndexMap<&str, Vec<&RankPoint<'_>>> = IndexMap::new();
    for point in &all {
        by_format.entry(point.format).or_default().push(point);
    }
    let mut format = latest_format;
    if by_format.get(latest_format).map_or(0, Vec::len) < 2 {
        let mut candidates: Vec<(&str, i64)> = by_format
            .iter()
            .filter(|(_, list)| list.len() >= 2)
            .map(|(key, list)| (*key, list.last().map_or(0, |p| p.ts)))
            .collect();
        candidates.sort_by_key(|(_, ts)| std::cmp::Reverse(*ts));
        if let Some(&(key, _)) = candidates.first() {
            format = key;
        }
    }
    let chosen: &[&RankPoint<'_>] = match by_format.get(format) {
        Some(list) => list.as_slice(),
        None => &[],
    };
    let omitted = chosen.len().saturating_sub(SERIES_MAX_POINTS);
    let shown = &chosen[omitted..];
    MatchRankSeriesVM {
        format: format.to_string(),
        latest_format: latest_format.to_string(),
        other_formats: (all.len() - chosen.len()) as i64,
        omitted: omitted as i64,
        points: shown
            .iter()
            .map(|p| MatchRankPointVM {
                ts: p.ts,
                score: p.score,
                label: rank_label(p.rank),
            })
            .collect(),
        last: shown.last().and_then(|p| rank_label(p.rank)),
    }
}

/// 一条 MMR 曲线（TS `bgRatingSeries` 的一半 + `ratingSeriesStats`）：按时间升序（稳定），只留最近
/// [`SERIES_MAX_POINTS`] 个点，统计按下发的点算。
fn rating_curve(mut all: Vec<MatchRatingPointVM>) -> MatchRatingCurveVM {
    all.sort_by_key(|p| p.ts);
    let omitted = all.len().saturating_sub(SERIES_MAX_POINTS);
    let points = all.split_off(omitted);
    let stats = match (points.first(), points.last()) {
        (Some(first), Some(last)) => Some(MatchRatingStatsVM {
            first: first.rating,
            last: last.rating,
            delta: last.rating - first.rating,
            min: points
                .iter()
                .map(|p| p.rating)
                .min()
                .unwrap_or(first.rating),
            max: points
                .iter()
                .map(|p| p.rating)
                .max()
                .unwrap_or(first.rating),
        }),
        _ => None,
    };
    MatchRatingCurveVM {
        omitted: omitted as i64,
        points,
        stats,
    }
}

/// 战棋 MMR 曲线（TS `src/shared/matchInsights.ts` 的 `bgRatingSeries`）：战棋局按 Duo / 单人分两条
/// （B3-11，两套分不画在一条线上）；没读到分（缺省 / ≤ 0）的局跳过。
fn match_bg_rating_series(records: &[&MatchRecord]) -> MatchBgRatingSeriesVM {
    let mut solo: Vec<MatchRatingPointVM> = Vec::new();
    let mut duo: Vec<MatchRatingPointVM> = Vec::new();
    for record in records.iter().copied() {
        let game_type = record.game_type.as_deref();
        if !is_battlegrounds_type(game_type) {
            continue;
        }
        let Some(rating) = record.bg_rating.filter(|rating| *rating > 0) else {
            continue;
        };
        let point = MatchRatingPointVM {
            ts: record.ts,
            rating,
        };
        if is_battlegrounds_duo(game_type) {
            duo.push(point);
        } else {
            solo.push(point);
        }
    }
    MatchBgRatingSeriesVM {
        solo: rating_curve(solo),
        duo: rating_curve(duo),
    }
}

/// 趋势图纵轴刻度（TS `trendTicks`，UI-12）：纵轴是场次，中间刻度写 `round(max / 2)` 并按真实比例定位；
/// 中值与两端重合（max 太小）时省掉。
fn trend_ticks(max_n: i64) -> Vec<TrendTickVM> {
    let max = max_n.max(1);
    let mid = (max as f64 / 2.0).round() as i64;
    let mut ticks = vec![TrendTickVM {
        frac: 0.0,
        value: max,
    }];
    if mid > 0 && mid < max {
        ticks.push(TrendTickVM {
            frac: 1.0 - mid as f64 / max as f64,
            value: mid,
        });
    }
    ticks.push(TrendTickVM {
        frac: 1.0,
        value: 0,
    });
    ticks
}

/// 月度趋势图（TS `renderMatchTrend`）：月份升序；纵轴上限 = 最多那个月的场次（至少 1）；柱高
/// `max(6, round(total / max × 100))`%；与上一根柱不同年时标签补「'YY」。
fn match_month_trend(months: &IndexMap<String, MatchSummaryBucket>) -> MatchMonthTrendVM {
    let mut keys: Vec<&String> = months.keys().collect();
    keys.sort();
    if keys.is_empty() {
        return MatchMonthTrendVM::default();
    }
    let max = months.values().map(|b| b.total).max().unwrap_or(0).max(1);
    let mut bars: Vec<MatchMonthBarVM> = Vec::with_capacity(keys.len());
    let mut last_year: Option<&str> = None;
    for key in keys {
        let Some(bucket) = months.get(key) else {
            continue;
        };
        let year = key.get(..4).unwrap_or(key.as_str());
        let year_mark = last_year.is_some_and(|prev| prev != year);
        last_year = Some(year);
        bars.push(MatchMonthBarVM {
            ym: key.clone(),
            w: bucket.w,
            l: bucket.l,
            tied: bucket.tied,
            total: bucket.total,
            rate: match_rate_from_wl(bucket.w, bucket.l),
            height_pct: percent_of(bucket.total, max).max(6),
            year_mark,
        });
    }
    MatchMonthTrendVM {
        max,
        ticks: trend_ticks(max),
        bars,
    }
}

/// 一组筛选选项并上当前选中值（TS `src/shared/matches.ts` 的 `facetOptions`，R-05）：选中值不在全集里时
/// 补进去再排序，否则原样（全集已排好序）。
fn with_selected(base: &[String], keep: Option<&str>) -> Vec<String> {
    let mut out = base.to_vec();
    if let Some(keep) = keep.filter(|k| !k.is_empty()) {
        if !out.iter().any(|v| v == keep) {
            out.push(keep.to_string());
            out.sort();
        }
    }
    out
}

/// 筛选下拉的选项（TS `refreshMatchFilters` 的五个 facet 下拉）：摘要的 `facets` 全集并上本次查询的选中值。
fn match_filter_options(
    facets: &MatchSummaryFacets,
    filter: Option<&MatchFilter>,
) -> MatchSummaryFacets {
    MatchSummaryFacets {
        game_types: with_selected(
            &facets.game_types,
            filter.and_then(|f| f.game_type.as_deref()),
        ),
        my_classes: with_selected(
            &facets.my_classes,
            filter.and_then(|f| f.my_class.as_deref()),
        ),
        format_types: with_selected(
            &facets.format_types,
            filter.and_then(|f| f.format_type.as_deref()),
        ),
        months: with_selected(&facets.months, filter.and_then(|f| f.month.as_deref())),
        opp_classes: with_selected(
            &facets.opp_classes,
            filter.and_then(|f| f.opp_class.as_deref()),
        ),
    }
}

/// 一个战棋桶的最佳名次（TS `matchInsights.ts` 的 `bgBestPlace`，IR2-E-23）：名次墙（索引 0 = 第 1 名）
/// 里第一个非零档；没有名次墙时有第一名记 1，否则判不出。
fn bg_best_place(bucket: &MatchSummaryBg) -> Option<i64> {
    match bucket.places.as_deref() {
        Some(places) if !places.is_empty() => {
            places.iter().position(|n| *n > 0).map(|at| at as i64 + 1)
        }
        _ => (bucket.top1 > 0).then_some(1),
    }
}

/// 只有战棋局时顶部的战棋四格（TS `renderBgOnlyMetrics`，IR2-E-23）：单人桶有局看单人，否则看 Duo 桶；
/// 所选桶没有局时 `None`（整行收起）。调用方负责「非战棋 0 局」的前提。
fn bg_only_metrics(
    solo: &MatchSummaryBg,
    duo_bucket: Option<&MatchSummaryBg>,
) -> Option<MatchBgOnlyMetricsVM> {
    let duo = solo.games <= 0;
    let bucket = if duo { duo_bucket? } else { solo };
    if bucket.games <= 0 {
        return None;
    }
    let n = bucket.place_n;
    let top = if duo {
        bucket.top2.unwrap_or(0)
    } else {
        bucket.top4
    };
    let avg = if n > 0 {
        Some(bucket.place_sum as f64 / n as f64)
    } else {
        None
    };
    Some(MatchBgOnlyMetricsVM {
        duo,
        games: bucket.games,
        duo_extra: if duo {
            0
        } else {
            duo_bucket.map_or(0, |b| b.games)
        },
        place_n: n,
        avg,
        rate: if n > 0 {
            Some(percent_of(top, n))
        } else {
            None
        },
        best: bg_best_place(bucket),
        avg_tone: avg.map(place_tone),
    })
}

/// `get-match-summary` 回包上的展示投影（WASM 批 1 / 批 2）：分享图数字、段位折线、MMR 曲线、月度趋势、
/// 筛选下拉选项、只有战棋局时的战棋四格。摘要本体（存储层缓存、`fixtures/golden/matches`）不带这些，
/// 由 [`super::MatchStore::summary_reply`] 从同一份摘要与同一遍筛选出的记录派生后附上。
///
/// `filtered` 是摘要的筛选范围（与摘要同一个筛选，含「结果」筛选；顺序不限）。
pub fn attach_summary_views(
    summary: &mut MatchSummary,
    filtered: &[&MatchRecord],
    filter: Option<&MatchFilter>,
) {
    let share = match_share_card(summary);
    summary.bg_only_metrics = if share.bg_only {
        bg_only_metrics(&summary.bg, summary.bg_duo.as_ref())
    } else {
        None
    };
    summary.share_card = Some(share);
    summary.rank_series = Some(match_rank_series(filtered));
    summary.bg_rating_series = Some(match_bg_rating_series(filtered));
    summary.month_trend = Some(match_month_trend(&summary.months));
    summary.filter_options = Some(match_filter_options(&summary.facets, filter));
    // r10 补缺（`super::panels`）：四宫格行、战棋统计卡
    summary.bar_rows = Some(super::panels::match_bar_rows(summary));
    summary.bg_stats = Some(super::panels::match_bg_stats(summary));
    // 留牌统计的百分比（计数随摘要本体，百分比只在回包上补）
    if let Some(mulligan) = summary.mulligan.as_mut() {
        super::panels::attach_mulligan_rates(mulligan);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matches::record::MATCH_RANK_LEGEND_BASE;
    use hm_core::match_views::PlaceTone;
    use hm_core::types::{MatchSummaryBgHero, RankLabelVM, RankTier, WrTone};

    fn bucket(w: i64, l: i64, tied: i64) -> MatchSummaryBucket {
        MatchSummaryBucket {
            w,
            l,
            tied,
            total: w + l + tied,
        }
    }

    /// `renderBarSummary`：局数降序、同局数保持原序；胜率平局不进分母；色阶 56 / 45；0 < 局数 < 200 记样本少。
    #[test]
    fn bar_rows_sort_by_total_and_carry_rate_tone_and_low_sample() {
        let groups: IndexMap<String, MatchSummaryBucket> = [
            ("MAGE", bucket(1, 1, 0)),
            ("DRUID", bucket(120, 80, 0)),
            ("_", bucket(0, 0, 2)),
            ("ROGUE", bucket(0, 2, 0)),
        ]
        .into_iter()
        .map(|(k, b)| (k.to_string(), b))
        .collect();
        let rows = wl_bar_rows_by_total(&groups);
        let keys: Vec<&str> = rows.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(
            keys,
            ["DRUID", "MAGE", "_", "ROGUE"],
            "同为 2 局的三桶保持原序"
        );
        assert_eq!(
            (rows[0].rate, rows[0].rate_tone, rows[0].low_sample),
            (60, WrTone::High, false),
            "200 局不算样本少"
        );
        assert_eq!((rows[1].rate, rows[1].rate_tone), (50, WrTone::Mid));
        assert!(rows[1].low_sample);
        assert_eq!(
            (rows[2].rate, rows[2].rate_tone, rows[2].tied),
            (0, WrTone::Low, 2),
            "只有平局：胜率 0"
        );
        assert_eq!((rows[3].rate, rows[3].rate_tone), (0, WrTone::Low));
        let empty = wl_bar_rows_by_total(&IndexMap::from([("X".to_string(), bucket(0, 0, 0))]));
        assert!(!empty[0].low_sample, "0 局不标样本少");
    }

    fn bg(
        games: i64,
        place_n: i64,
        place_sum: i64,
        top4: i64,
        top2: Option<i64>,
    ) -> MatchSummaryBg {
        MatchSummaryBg {
            games,
            place_n,
            place_sum,
            top4,
            top2,
            ..MatchSummaryBg::default()
        }
    }

    /// `bgPlaceHeadline`：单人有名次优先；否则 Duo（前二率）；都没有名次为 `None`。
    #[test]
    fn bg_headline_prefers_solo_then_duo() {
        let solo = bg(10, 8, 28, 5, None);
        let duo = bg(4, 4, 9, 4, Some(3));
        let h = bg_place_headline(Some(&solo), Some(&duo)).expect("单人");
        assert_eq!((h.avg, h.rate, h.n, h.duo), (3.5, 63, 8, false));
        assert_eq!(h.avg_tone, Some(PlaceTone::Good), "r10：3.5 含边界记好");
        let none = bg(3, 0, 0, 0, None);
        let h = bg_place_headline(Some(&none), Some(&duo)).expect("Duo");
        assert_eq!((h.avg, h.rate, h.n, h.duo), (2.25, 75, 4, true));
        assert_eq!(h.avg_tone, Some(PlaceTone::Good));
        assert!(bg_place_headline(Some(&none), None).is_none());
        // r10：指标卡④ 的形状通道随名次指标下发（TS `placeShape`：4.2 中、5.25 差）
        let mid = bg(5, 5, 21, 2, None);
        assert_eq!(
            bg_place_headline(Some(&mid), None).and_then(|h| h.avg_tone),
            Some(PlaceTone::Neutral)
        );
        let bad = bg(4, 4, 21, 1, None);
        assert_eq!(
            bg_place_headline(Some(&bad), None).and_then(|h| h.avg_tone),
            Some(PlaceTone::Bad)
        );
    }

    /// r10 补缺：指标卡① 的色阶与样本标记（hm-ui `metrics` 用例「constructed_summary_matches_ts_metrics」平移：
    /// 9 胜 7 负 1 平 → 56 高、决出 16 局 < 200 样本少；`rendererBgSplit.test.ts`「只有战棋局」时不标样本少）。
    #[test]
    fn share_card_rate_tone_and_low_sample_follow_ts_metrics() {
        let card = match_share_card(&MatchSummary {
            w: 9,
            l: 7,
            tied: 1,
            total: 17,
            ..MatchSummary::default()
        });
        assert_eq!(
            (card.rate, card.rate_tone, card.low_sample),
            (56, Some(WrTone::High), Some(true))
        );
        let large = match_share_card(&MatchSummary {
            w: 110,
            l: 90,
            tied: 3,
            total: 203,
            ..MatchSummary::default()
        });
        assert_eq!(
            (large.rate, large.rate_tone, large.low_sample),
            (55, Some(WrTone::Mid), Some(false)),
            "决出 200 局不算样本少；55 中档"
        );
        let bg_only = match_share_card(&MatchSummary {
            bg: bg(3, 3, 10, 2, None),
            ..MatchSummary::default()
        });
        assert!(bg_only.bg_only);
        assert_eq!(
            (bg_only.rate_tone, bg_only.low_sample),
            (Some(WrTone::Low), Some(false)),
            "没有非战棋局：胜率格写「—」，不标样本少"
        );
    }

    /// `rendererShare.test.ts` 第一例的摘要（1 胜 1 负、法师一桶、一个月、战棋 0 局）：胜率 50、
    /// 分职业与月度各一行、不是只有战棋局、下半幅为空。
    #[test]
    fn share_card_matches_ts_share_fixture() {
        let b = bucket(1, 1, 0);
        let summary = MatchSummary {
            w: 1,
            l: 1,
            total: 2,
            by_class: IndexMap::from([("MAGE".to_string(), b.clone())]),
            months: IndexMap::from([("2026-08".to_string(), b)]),
            bg: MatchSummaryBg {
                places: Some(vec![0; 8]),
                ..MatchSummaryBg::default()
            },
            ..MatchSummary::default()
        };
        let card = match_share_card(&summary);
        assert_eq!(card.rate, 50);
        assert_eq!((card.bg_games, card.bg_only), (0, false));
        assert!(card.bg_head.is_none());
        assert_eq!(card.classes.len(), 1);
        assert_eq!(
            (card.classes[0].key.as_str(), card.classes[0].rate_tone),
            ("MAGE", WrTone::Mid),
            "分享图胜率条中档（shareRateColor：50 → muted）"
        );
        assert_eq!(card.months.len(), 1);
        assert!(card.bg_heroes.is_empty() && card.bg_places.is_empty());
        assert_eq!(card.bg_win_cut, 4);
    }

    /// 分职业只取局数前 5；月份按键升序取最近 8 个。
    #[test]
    fn share_card_takes_top_five_classes_and_last_eight_months() {
        let by_class: IndexMap<String, MatchSummaryBucket> =
            (0..7).map(|i| (format!("C{i}"), bucket(i, 1, 0))).collect();
        let months: IndexMap<String, MatchSummaryBucket> = (1..=10)
            .rev()
            .map(|m| (format!("2026-{m:02}"), bucket(1, 0, 0)))
            .collect();
        let summary = MatchSummary {
            w: 3,
            l: 1,
            total: 4,
            by_class,
            months,
            ..MatchSummary::default()
        };
        let card = match_share_card(&summary);
        assert_eq!(card.rate, 75);
        let classes: Vec<&str> = card.classes.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(classes, ["C6", "C5", "C4", "C3", "C2"]);
        let months: Vec<&str> = card.months.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(
            months,
            [
                "2026-03", "2026-04", "2026-05", "2026-06", "2026-07", "2026-08", "2026-09",
                "2026-10"
            ]
        );
    }

    /// 只有战棋局（IR2-E-22）：下半幅换成英雄栏与名次墙；Duo 桶的名次指标 → 前二率、4 档、胜线 2。
    #[test]
    fn share_card_bg_only_lower_half() {
        let hero =
            |name: &str, games: i64, place_n: i64, place_sum: i64, top4: i64, top2: Option<i64>| {
                MatchSummaryBgHero {
                    name: name.to_string(),
                    games,
                    place_n,
                    place_sum,
                    top4,
                    top2,
                    ..MatchSummaryBgHero::default()
                }
            };
        let mut solo = bg(6, 6, 24, 3, None);
        solo.places = Some(vec![1, 1, 0, 1, 1, 1, 1]);
        solo.heroes = IndexMap::from([
            ("H1".to_string(), hero("甲", 2, 2, 5, 2, None)),
            ("H2".to_string(), hero("乙", 4, 4, 19, 1, None)),
            ("H3".to_string(), hero("丙", 3, 0, 0, 0, None)),
        ]);
        let summary = MatchSummary {
            bg: solo.clone(),
            ..MatchSummary::default()
        };
        let card = match_share_card(&summary);
        assert!(card.bg_only);
        assert_eq!(card.bg_games, 6);
        let head = card.bg_head.clone().expect("单人名次指标");
        assert_eq!((head.avg, head.rate, head.duo), (4.0, 50, false));
        let heroes: Vec<(&str, i64, bool)> = card
            .bg_heroes
            .iter()
            .map(|h| (h.name.as_str(), h.rate, h.good))
            .collect();
        assert_eq!(
            heroes,
            [("乙", 25, false), ("甲", 100, true)],
            "按局数降序、无名次的丙不列"
        );
        assert_eq!(card.bg_heroes[0].avg, 4.75);
        assert_eq!(card.bg_places, [1, 1, 0, 1, 1, 1, 1, 0], "缺档补 0");
        assert_eq!(card.bg_win_cut, 4);

        // 只打 Duo：名次指标来自 Duo 桶，英雄栏读 Duo 桶的前二率
        let mut duo = bg(3, 3, 6, 3, Some(2));
        duo.places = Some(vec![1, 1, 1, 0]);
        duo.heroes = IndexMap::from([("D1".to_string(), hero("丁", 3, 3, 6, 3, Some(2)))]);
        let summary = MatchSummary {
            bg: MatchSummaryBg::default(),
            bg_duo: Some(duo),
            ..MatchSummary::default()
        };
        let card = match_share_card(&summary);
        assert!(card.bg_only);
        assert_eq!(
            card.bg_head.as_ref().map(|h| (h.rate, h.duo)),
            Some((67, true))
        );
        assert_eq!(
            card.bg_heroes
                .iter()
                .map(|h| (h.name.as_str(), h.rate))
                .collect::<Vec<_>>(),
            [("丁", 67)]
        );
        assert_eq!(card.bg_places, [1, 1, 1, 0]);
        assert_eq!(card.bg_win_cut, 2);

        // 有非战棋局：不是只有战棋局，下半幅为空
        let mixed = MatchSummary {
            w: 1,
            total: 1,
            bg: solo,
            ..MatchSummary::default()
        };
        let card = match_share_card(&mixed);
        assert!(!card.bg_only);
        assert!(card.bg_heroes.is_empty() && card.bg_places.is_empty());
        assert_eq!(card.bg_games, 6);
    }

    /* ───────────── WASM 批 2：段位折线 / MMR 曲线 / 月度趋势 / 筛选选项 / 战棋四格 ───────────── */

    const T0: i64 = 1_750_000_000_000;

    /// `rendererCharts` / `rendererR5Units` 用例里的 `at(i)`：每局隔 100 秒。
    fn at(i: i64) -> i64 {
        T0 + i * 100_000
    }

    fn ranked(ts: i64, format: Option<&str>, rank: RankMedal) -> MatchRecord {
        MatchRecord {
            ts,
            result: "WON".to_string(),
            game_type: Some("GT_RANKED".to_string()),
            format_type: format.map(str::to_string),
            rank: Some(rank),
            ..MatchRecord::default()
        }
    }

    /// 无量程标记的徽章（只在用例里直接构造；读盘时这种徽章整枚当缺省）。
    fn stars(league: i64, level: i64) -> RankMedal {
        RankMedal {
            league: Some(league),
            stars: Some(level),
            ..RankMedal::default()
        }
    }

    /// 本版起写入的徽章（带量程标记 `starScale: 50`）。
    fn scaled(league: i64, level: i64) -> RankMedal {
        RankMedal {
            star_scale: Some(50),
            ..stars(league, level)
        }
    }

    fn legend(n: i64) -> RankMedal {
        RankMedal {
            legend: Some(n),
            ..RankMedal::default()
        }
    }

    fn refs(records: &[MatchRecord]) -> Vec<&MatchRecord> {
        records.iter().collect()
    }

    fn scores(series: &MatchRankSeriesVM) -> Vec<i64> {
        series.points.iter().map(|p| p.score).collect()
    }

    fn tier_label(tier: RankTier, n: i64) -> Option<RankLabelVM> {
        Some(RankLabelVM {
            legend: None,
            tier: Some(tier),
            n: Some(n),
        })
    }

    /// `rendererCharts.test.ts`「段位折线：…（UI-13）」/「图表有文字替代…（UI-17）」的 `rankedRecs()`：
    /// 三局缺赛制的天梯，末点是传说 1234——3 个点、分数单调、末点标注传说名次。
    #[test]
    fn rank_series_matches_ts_ranked_recs() {
        let recs = [
            ranked(T0, None, stars(3, 2)),
            ranked(T0 + 100_000, None, stars(2, 5)),
            ranked(
                T0 + 200_000,
                None,
                RankMedal {
                    league: Some(1),
                    stars: Some(0),
                    legend: Some(1234),
                    star_scale: None,
                },
            ),
        ];
        let series = match_rank_series(&refs(&recs));
        assert_eq!(scores(&series), [2, 5, MATCH_RANK_LEGEND_BASE - 1234]);
        assert_eq!(
            (series.format.as_str(), series.latest_format.as_str()),
            ("", "")
        );
        assert_eq!((series.other_formats, series.omitted), (0, 0));
        assert_eq!(series.points[0].label, tier_label(RankTier::Bronze, 9));
        assert_eq!(series.points[1].label, tier_label(RankTier::Bronze, 6));
        assert_eq!(series.points[2].label, series.last);
        assert_eq!(
            series.last,
            Some(RankLabelVM {
                legend: Some(1234),
                tier: None,
                n: None,
            })
        );
        // 输入顺序不影响（宿主范围是「归档 + 活动集」，这里按时间重排）
        let reversed: Vec<&MatchRecord> = recs.iter().rev().collect();
        assert_eq!(match_rank_series(&reversed), series);
    }

    /// `rendererCharts.test.ts`「IR2-I-02」：休闲 / 幻变 / 竞技场局带的天梯徽章不进点集，也不算「其他赛制」。
    #[test]
    fn rank_series_only_takes_ranked_standard_and_wild() {
        let std = Some("FT_STANDARD");
        let mut casual = ranked(at(2), std, scaled(5, 21));
        casual.game_type = Some("GT_CASUAL".to_string());
        let mut arena = ranked(at(5), Some("FT_WILD"), scaled(5, 40));
        arena.game_type = Some("GT_ARENA".to_string());
        let recs = [
            ranked(at(0), std, scaled(5, 20)),
            ranked(at(1), std, scaled(5, 21)),
            casual,
            ranked(at(3), Some("FT_TWIST"), scaled(5, 21)),
            ranked(at(4), std, scaled(5, 22)),
            arena,
        ];
        let series = match_rank_series(&refs(&recs));
        assert_eq!(scores(&series), [20, 21, 22], "只剩 3 局标准天梯");
        assert_eq!(series.format, "FT_STANDARD");
        assert_eq!(series.latest_format, "FT_STANDARD");
        assert_eq!(series.other_formats, 0, "非天梯局不算「其他赛制」");
    }

    /// `rendererR5Units.test.ts`「IR-E-10」：只画最近一局所在赛制，其余局数进说明行。
    #[test]
    fn rank_series_draws_only_the_latest_format() {
        let std = Some("FT_STANDARD");
        let wild = Some("FT_WILD");
        let recs = [
            ranked(T0, std, stars(3, 2)),
            ranked(T0 + 100_000, wild, legend(1000)),
            ranked(T0 + 200_000, std, stars(3, 1)),
            ranked(T0 + 300_000, wild, legend(900)),
            ranked(T0 + 400_000, std, stars(2, 5)),
        ];
        let series = match_rank_series(&refs(&recs));
        assert_eq!(scores(&series), [2, 1, 5], "标准 / 狂野不交错");
        assert_eq!(
            (series.format.as_str(), series.other_formats),
            ("FT_STANDARD", 2)
        );
        assert_eq!(series.latest_format, "FT_STANDARD");
        assert_eq!(series.last, tier_label(RankTier::Bronze, 6));

        let only_std = [
            ranked(T0, std, stars(3, 2)),
            ranked(T0 + 200_000, std, stars(3, 1)),
        ];
        assert_eq!(
            match_rank_series(&refs(&only_std)).other_formats,
            0,
            "只有一种赛制不写说明"
        );
    }

    /// `rendererR5Units.test.ts`「IR-E-10-r1」：最近一局所在赛制不足 2 点时改画「自己最近一局」最晚、
    /// 点数够的那个赛制；都不够时维持最近一局那个（点数 < 2，渲染层不画）。
    #[test]
    fn rank_series_falls_back_to_the_latest_format_with_two_points() {
        let std = Some("FT_STANDARD");
        let wild = Some("FT_WILD");
        let mut recs: Vec<MatchRecord> = (0..23)
            .map(|i| ranked(at(i), std, scaled(3, i % 10 + 1)))
            .collect();
        recs.push(ranked(at(23), wild, legend(500)));
        let series = match_rank_series(&refs(&recs));
        assert_eq!(series.points.len(), 23, "改画标准的 23 个点");
        assert_eq!(
            (
                series.format.as_str(),
                series.latest_format.as_str(),
                series.other_formats
            ),
            ("FT_STANDARD", "FT_WILD", 1)
        );
        assert_eq!(
            series.last,
            tier_label(RankTier::Bronze, 8),
            "末点 StarLevel 3"
        );

        // 多个赛制都够 2 点：取自己最近一局最晚的（狂野 3 点），不是点数最多的（标准 10 点）
        let mut mixed: Vec<MatchRecord> =
            (0..10).map(|i| ranked(at(i), std, stars(4, 2))).collect();
        mixed.extend((10..13).map(|i| ranked(at(i), wild, stars(2, 3))));
        mixed.push(ranked(at(13), None, stars(5, 1)));
        let series = match_rank_series(&refs(&mixed));
        assert_eq!(series.points.len(), 3);
        assert_eq!(
            (
                series.format.as_str(),
                series.latest_format.as_str(),
                series.other_formats
            ),
            ("FT_WILD", "", 11)
        );

        // 最近一局所在赛制本身够 2 点：只画它
        mixed.push(ranked(at(14), None, stars(5, 2)));
        let series = match_rank_series(&refs(&mixed));
        assert_eq!(series.points.len(), 2);
        assert_eq!(
            (
                series.format.as_str(),
                series.latest_format.as_str(),
                series.other_formats
            ),
            ("", "", 13)
        );

        // 所有赛制都不足 2 点：没有线可画
        let sparse = [
            ranked(at(0), std, stars(3, 2)),
            ranked(at(1), wild, legend(900)),
        ];
        let series = match_rank_series(&refs(&sparse));
        assert_eq!(series.points.len(), 1, "点数 < 2：渲染层整块收起");
        assert_eq!(series.format, "FT_WILD");
    }

    /// IR2-C-01 验收 ④：两局 StarLevel 26 / 46 → 折线上升、末点「钻石 5」；没有段位的记录（含读盘时丢掉了
    /// 段位的旧记录）不进折线。
    #[test]
    fn rank_series_uses_star_level_and_skips_records_without_rank() {
        let std = Some("FT_STANDARD");
        let recs = [
            ranked(at(0), std, scaled(5, 26)),
            MatchRecord {
                rank: None,
                ..ranked(at(1), std, scaled(5, 10))
            },
            ranked(at(2), std, scaled(5, 46)),
        ];
        let series = match_rank_series(&refs(&recs));
        assert_eq!(scores(&series), [26, 46]);
        assert_eq!(series.last, tier_label(RankTier::Diamond, 5));
        assert_eq!(series.other_formats, 0, "没有段位的记录不算点");
    }

    /// 点数上限：只下发最近 [`SERIES_MAX_POINTS`] 个，更早的只报数。
    #[test]
    fn rank_series_caps_points_and_reports_omitted() {
        let extra = 5;
        let recs: Vec<MatchRecord> = (0..(SERIES_MAX_POINTS as i64 + extra))
            .map(|i| ranked(at(i), Some("FT_STANDARD"), scaled(5, i % 50 + 1)))
            .collect();
        let series = match_rank_series(&refs(&recs));
        assert_eq!(series.points.len(), SERIES_MAX_POINTS);
        assert_eq!(series.omitted, extra);
        assert_eq!(series.points.first().map(|p| p.ts), Some(at(extra)));
        assert_eq!(series.other_formats, 0);
    }

    fn bg_rec(ts: i64, game_type: &str, bg_rating: Option<i64>) -> MatchRecord {
        MatchRecord {
            ts,
            result: "WON".to_string(),
            game_type: Some(game_type.to_string()),
            bg_rating,
            ..MatchRecord::default()
        }
    }

    /// `rendererBgInsights.test.ts`「bgRatingSeries：…」：单人 / Duo 分两条、按时间排序，没读到分与非战棋局跳过；
    /// 首末差与最低最高（`ratingSeriesStats`）。
    #[test]
    fn bg_rating_series_matches_ts() {
        let recs = [
            bg_rec(30, "GT_BATTLEGROUNDS", Some(6100)),
            bg_rec(10, "GT_BATTLEGROUNDS", Some(6000)),
            bg_rec(20, "GT_BATTLEGROUNDS_DUO", Some(4200)),
            bg_rec(40, "GT_BATTLEGROUNDS_DUO_FRIENDLY", Some(4150)),
            bg_rec(50, "GT_BATTLEGROUNDS", Some(0)),
            bg_rec(60, "GT_BATTLEGROUNDS", None),
            bg_rec(70, "GT_RANKED", Some(9999)),
        ];
        let series = match_bg_rating_series(&refs(&recs));
        let ratings = |curve: &MatchRatingCurveVM| -> Vec<i64> {
            curve.points.iter().map(|p| p.rating).collect()
        };
        assert_eq!(ratings(&series.solo), [6000, 6100]);
        assert_eq!(ratings(&series.duo), [4200, 4150]);
        assert_eq!(
            series.solo.stats,
            Some(MatchRatingStatsVM {
                first: 6000,
                last: 6100,
                delta: 100,
                min: 6000,
                max: 6100,
            })
        );
        assert_eq!(
            series.duo.stats.as_ref().map(|s| (s.delta, s.min, s.max)),
            Some((-50, 4150, 4200))
        );
        assert_eq!((series.solo.omitted, series.duo.omitted), (0, 0));

        // 「MMR 不足两个点不画曲线」：一个点照样下发，渲染层按点数收起；没有点时统计缺省
        let one = [bg_rec(1, "GT_BATTLEGROUNDS", Some(6000))];
        let series = match_bg_rating_series(&refs(&one));
        assert_eq!(series.solo.points.len(), 1);
        assert!(series.duo.points.is_empty() && series.duo.stats.is_none());
    }

    fn months_of(entries: &[(&str, MatchSummaryBucket)]) -> IndexMap<String, MatchSummaryBucket> {
        entries
            .iter()
            .map(|(k, b)| ((*k).to_string(), b.clone()))
            .collect()
    }

    /// `rendererCharts.test.ts`「趋势图纵轴…（UI-12）」与「图表有文字替代…（UI-17）」：7 / 4 / 0 三个刻度，
    /// 中值按 4/7 的真实比例定位；每月胜率 67% / 57%。
    #[test]
    fn month_trend_matches_ts_ticks_and_bars() {
        let trend = match_month_trend(&months_of(&[
            ("2026-08", bucket(4, 3, 0)),
            ("2026-07", bucket(2, 1, 0)),
        ]));
        assert_eq!(trend.max, 7);
        let values: Vec<i64> = trend.ticks.iter().map(|t| t.value).collect();
        assert_eq!(values, [7, 4, 0]);
        assert_eq!(trend.ticks[1].frac, 1.0 - 4.0 / 7.0);
        assert_eq!((trend.ticks[0].frac, trend.ticks[2].frac), (0.0, 1.0));
        let bars: Vec<(&str, i64, i64, i64)> = trend
            .bars
            .iter()
            .map(|b| (b.ym.as_str(), b.total, b.rate, b.height_pct))
            .collect();
        assert_eq!(
            bars,
            [("2026-07", 3, 67, 43), ("2026-08", 7, 57, 100)],
            "月份升序；柱高 round(3/7×100)"
        );
        assert!(trend.bars.iter().all(|b| !b.year_mark), "同一年不补年份");
        assert!(match_month_trend(&IndexMap::new()).bars.is_empty());
    }

    /// `rendererCharts.test.ts`「trendTicks：max=1 时中值与顶重合，省掉；max=2 中值 1 正中」；柱高下限 6%；跨年首月。
    #[test]
    fn trend_ticks_and_bar_floor_and_year_mark() {
        let pairs = |max: i64| -> Vec<(f64, i64)> {
            trend_ticks(max).iter().map(|t| (t.frac, t.value)).collect()
        };
        assert_eq!(pairs(1), [(0.0, 1), (1.0, 0)]);
        assert_eq!(pairs(2), [(0.0, 2), (0.5, 1), (1.0, 0)]);
        assert_eq!(pairs(0), [(0.0, 1), (1.0, 0)], "max 至少 1");

        let trend = match_month_trend(&months_of(&[
            ("2025-12", bucket(60, 40, 0)),
            ("2026-01", bucket(1, 0, 0)),
            ("2026-02", bucket(0, 0, 1)),
        ]));
        let bars: Vec<(i64, bool, i64)> = trend
            .bars
            .iter()
            .map(|b| (b.height_pct, b.year_mark, b.rate))
            .collect();
        assert_eq!(
            bars,
            [(100, false, 60), (6, true, 100), (6, false, 0)],
            "1/100 → 6%；跨年首月补年份；只有平局胜率 0"
        );
    }

    fn facets() -> MatchSummaryFacets {
        MatchSummaryFacets {
            game_types: vec!["GT_RANKED".to_string(), "GT_ARENA".to_string()],
            my_classes: vec!["DRUID".to_string()],
            format_types: Vec::new(),
            months: vec!["2026-08".to_string()],
            opp_classes: vec!["MAGE".to_string()],
        }
    }

    /// `rendererShared.test.ts`「facetOptions：…当前值永远保留」：选中值不在全集里时补进去再排序，否则原样。
    #[test]
    fn filter_options_keep_the_selected_values() {
        let base = facets();
        assert_eq!(match_filter_options(&base, None), base, "不筛：原样");
        let filter = MatchFilter {
            game_type: Some("GT_CASUAL".to_string()),
            my_class: Some("MAGE".to_string()),
            format_type: Some("FT_WILD".to_string()),
            month: Some("2026-08".to_string()),
            opp_class: Some(String::new()),
            ..MatchFilter::default()
        };
        let out = match_filter_options(&base, Some(&filter));
        assert_eq!(
            out.game_types,
            ["GT_ARENA", "GT_CASUAL", "GT_RANKED"],
            "补进去再排序"
        );
        assert_eq!(out.my_classes, ["DRUID", "MAGE"]);
        assert_eq!(out.format_types, ["FT_WILD"], "全集为空也保留选中值");
        assert_eq!(out.months, ["2026-08"], "已在全集里：不重复");
        assert_eq!(out.opp_classes, ["MAGE"], "空串 = 没选");
        let unsorted = MatchFilter {
            game_type: Some("GT_RANKED".to_string()),
            ..MatchFilter::default()
        };
        assert_eq!(
            match_filter_options(&base, Some(&unsorted)).game_types,
            ["GT_RANKED", "GT_ARENA"],
            "选中值已在全集里：保持全集顺序"
        );
    }

    fn bg_bucket(
        games: i64,
        place_n: i64,
        place_sum: i64,
        top4: i64,
        top1: i64,
        top2: Option<i64>,
        places: Option<Vec<i64>>,
    ) -> MatchSummaryBg {
        MatchSummaryBg {
            games,
            place_n,
            place_sum,
            top4,
            top1,
            places,
            top2,
            ..MatchSummaryBg::default()
        }
    }

    /// `rendererDuoBuckets.test.ts`「IR2-E-23（用户裁决）：只打 Duo 时…」与 `rendererBgSplit.test.ts`「IR-H2-04：只有战棋局…」：
    /// 单人桶有局看单人（前四率）、否则看 Duo（前二率）；最佳名次 = 名次墙第一个非零档。
    #[test]
    fn bg_only_metrics_match_ts() {
        let empty_solo = bg_bucket(0, 0, 0, 0, 0, None, Some(vec![0; 8]));
        let duo = bg_bucket(3, 3, 8, 3, 1, Some(1), Some(vec![1, 0, 1, 1]));
        let m = bg_only_metrics(&empty_solo, Some(&duo)).expect("Duo 四格");
        assert_eq!((m.duo, m.games, m.duo_extra, m.place_n), (true, 3, 0, 3));
        assert_eq!(m.avg, Some(8.0 / 3.0), "界面写 2.7");
        assert_eq!((m.rate, m.best), (Some(33), Some(1)));
        assert_eq!(m.avg_tone, Some(PlaceTone::Good), "r10：2.7 ≤ 3.5");

        let solo = bg_bucket(2, 2, 9, 1, 0, None, Some(vec![0, 0, 1, 0, 0, 1, 0, 0]));
        let m = bg_only_metrics(&solo, Some(&duo)).expect("单人四格");
        assert_eq!(
            (m.duo, m.games, m.duo_extra),
            (false, 2, 3),
            "副行注明另有 3 局 Duo"
        );
        assert_eq!((m.avg, m.rate, m.best), (Some(4.5), Some(50), Some(3)));
        assert_eq!(m.avg_tone, Some(PlaceTone::Neutral));

        // rendererBgSplit 的 BG_BUCKET：(6+3+1)/3 = 3.3、前四 2/3 = 67%、最佳第 1 名
        let bg = bg_bucket(3, 3, 10, 2, 1, None, Some(vec![1, 0, 1, 0, 0, 1, 0, 0]));
        let m = bg_only_metrics(&bg, None).expect("单人四格");
        assert_eq!((m.games, m.rate, m.best), (3, Some(67), Some(1)));
        assert_eq!(m.avg, Some(10.0 / 3.0));

        assert!(
            bg_only_metrics(&empty_solo, None).is_none(),
            "两桶都没有局：整行收起"
        );
        // 有局无名次：场均 / 前四率写「—」；没有名次墙时有第一名记 1
        let no_place = bg_bucket(2, 0, 0, 0, 0, None, None);
        let m = bg_only_metrics(&no_place, None).expect("有局");
        assert_eq!((m.avg, m.rate, m.best), (None, None, None));
        assert_eq!(m.avg_tone, None, "没有场均就没有色档");
        assert_eq!(
            bg_best_place(&bg_bucket(1, 1, 1, 1, 1, None, None)),
            Some(1)
        );
    }

    /// 回包投影：分享图 / 段位折线 / MMR / 月度趋势 / 筛选选项恒给；战棋四格只在「非战棋 0 局」时给。
    #[test]
    fn attach_summary_views_fills_every_projection() {
        let recs = [
            ranked(at(0), Some("FT_STANDARD"), scaled(5, 26)),
            ranked(at(1), Some("FT_STANDARD"), scaled(5, 46)),
        ];
        let mut summary = MatchSummary {
            w: 2,
            total: 2,
            months: months_of(&[("2025-06", bucket(2, 0, 0))]),
            bg: bg_bucket(1, 1, 3, 1, 0, None, Some(vec![0, 0, 1, 0, 0, 0, 0, 0])),
            facets: facets(),
            ..MatchSummary::default()
        };
        attach_summary_views(&mut summary, &refs(&recs), None);
        assert!(summary.share_card.is_some());
        assert_eq!(
            summary.rank_series.as_ref().map(|s| s.points.len()),
            Some(2)
        );
        assert!(summary.bg_rating_series.is_some());
        assert_eq!(summary.month_trend.as_ref().map(|t| t.bars.len()), Some(1));
        assert_eq!(summary.filter_options.as_ref(), Some(&facets()));
        assert!(
            summary.bg_only_metrics.is_none(),
            "有非战棋局：不换战棋四格"
        );
        assert!(summary.bar_rows.is_some(), "r10：四宫格行恒给");
        assert_eq!(
            summary
                .bg_stats
                .as_ref()
                .and_then(|b| b.solo.as_ref())
                .map(|s| (s.games, s.wall.len())),
            Some((1, 8)),
            "r10：战棋统计卡恒给（单人 1 局、名次墙 8 档）"
        );

        let mut bg_only = MatchSummary {
            bg: bg_bucket(1, 1, 3, 1, 0, None, Some(vec![0, 0, 1, 0, 0, 0, 0, 0])),
            ..MatchSummary::default()
        };
        attach_summary_views(&mut bg_only, &[], None);
        assert_eq!(
            bg_only
                .bg_only_metrics
                .as_ref()
                .map(|m| (m.duo, m.games, m.best)),
            Some((false, 1, Some(3)))
        );
        assert_eq!(bg_only.month_trend.as_ref().map(|t| t.max), Some(0));
        assert!(bg_only
            .rank_series
            .as_ref()
            .is_some_and(|s| s.points.is_empty()));
    }
}

/// 战绩行在「卡组战绩 / 重逢战绩」上只用到这几列。
#[derive(Debug, Clone)]
pub struct MatchLite {
    /// 落库时的卡组码；`matchesShareDeckList` 按牌表比，不是按码逐字比
    pub deck_code: Option<String>,
    /// `deck_code` 的牌表指纹，**在这里算一次**。
    ///
    /// 直接在每帧里调 `matches_share_deck_list` 的话，活动集每一行都要 base64 解码 +
    /// 序列化两遍（`deck_list_fingerprint` 对两侧各跑一次），2000 条实测 ~22 ms/帧（release），
    /// 而这段跑在 `Ctx` 互斥锁内。TS 侧 `withDeckRecord` 按 `(卡组码, matchesRevision)`
    /// 记忆化，整个扫描只在换卡组或新落库时跑一次——这里用同样的口径：指纹随版本号算一次，
    /// 帧里只剩字符串比较。
    pub deck_fingerprint: Option<String>,
    pub opp_name: Option<String>,
    pub result: String,
    /// 对局类型（IR2-I-01）：战棋 / 佣兵的旧记录可能带着上一局构筑的卡组码，
    /// 卡组战绩读时按它排除；战棋「前四记 WON」也不进重逢战绩。
    pub game_type: Option<String>,
}

impl MatchLite {
    /// 与当前卡组是否同牌表。语义逐条对齐 `matches_share_deck_list`：
    /// 两边都非空 → 先逐字比码，再比指纹，且**本行指纹必须存在**（解不开的码不算命中）。
    #[must_use]
    pub fn shares_deck_list(&self, code: &str, code_fingerprint: Option<&str>) -> bool {
        let Some(mine) = self.deck_code.as_deref().filter(|c| !c.is_empty()) else {
            return false;
        };
        if code.is_empty() {
            return false;
        }
        if mine == code {
            return true;
        }
        self.deck_fingerprint.is_some() && self.deck_fingerprint.as_deref() == code_fingerprint
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArenaMatchRow {
    pub ts: i64,
    pub game_type: Option<String>,
    pub result: String,
    pub deck_code: Option<String>,
}

impl ArenaMatchRow {
    pub fn from_records(records: &[hm_core::types::MatchRecord]) -> Vec<Self> {
        records
            .iter()
            .filter(|r| {
                matches!(
                    hm_core::game_type::GameType::of(r.game_type.as_deref()),
                    Some(
                        hm_core::game_type::GameType::Arena
                            | hm_core::game_type::GameType::UndergroundArena
                    )
                )
            })
            .map(|r| Self {
                ts: r.ts,
                game_type: r.game_type.clone(),
                result: r.result.clone(),
                deck_code: r.deck_code.clone(),
            })
            .collect()
    }
}
