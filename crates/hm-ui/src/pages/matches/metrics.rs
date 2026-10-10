//! 指标行 `#matches-metrics`（§5.5 四格：胜率 / 场次 / 连胜 / 战棋场均）与只有战棋局时换上的战棋四格
//! `#matches-bg-metrics`（IR2-E-23）。
//!
//! 对照 `appMatches.ts` 的 `renderMatchMetrics` / `renderMatchMetricsPending`、`appMatches/charts.ts` 写
//! 连胜（`renderStreakMetric`，含摘要缺席时的加载态）与战棋场均（`renderBgAvgMetric`）的两处，以及
//! `renderBgOnlyMetrics`。**摘要是唯一数据源**（IR2-A-01）：摘要缺席写「—」带 `loading`，失败退避中写
//! 「统计暂不可用」，不在已加载页上现算。
//!
//! 宿主读点：胜率 / 胜率色阶 / 样本标记 / 战棋局数 / 战棋名次指标读 `summary.shareCard`（批 1 恒给；色阶
//! `rateTone`、样本 `lowSample`、名次色档 `bgHead.avgTone` 为 r10 补缺）；连胜读 `summary.streak`（宿主剔
//! 「结果」筛选，IR2-C-03）；战棋四格整块读 `summary.bgOnlyMetrics`（选桶、场均、前四 / 前二率、最佳名次、
//! 场均色档都由宿主算好）。前端只剩格式化（一位小数、`%`）与「色阶类名 → 形状类名」的映射，不比阈值。

use hm_contract::match_views::PlaceTone;
use hm_contract::types::{MatchBgOnlyMetricsVM, MatchSummary, StreakResult};
use leptos::prelude::*;

use super::store::{is_bg_type, load_failed, sto};
use super::Env;
use crate::i18n::Tr;
use crate::pages::{icon, to_fixed, tone_shape, wire_str};

/// 一格的值：文字 / 类 / 悬停说明。
#[derive(Clone, Debug, Default, PartialEq)]
struct Cell {
    text: String,
    class: String,
    tip: Option<String>,
}

impl Cell {
    fn new(text: impl Into<String>, class: impl Into<String>, tip: Option<String>) -> Self {
        Self {
            text: text.into(),
            class: class.into(),
            tip: tip.filter(|t| !t.is_empty()),
        }
    }
}

/// 四格的模型（纯数据，原生可测）。
#[derive(Clone, Debug, Default, PartialEq)]
struct Metrics {
    winrate: Cell,
    /// 胜率副行的紧凑战绩（`12-8` / 「12-8-1 平」）；没有非战棋局时 `None`
    record: Option<String>,
    /// 样本不足（○ +「样本 n」，§4.2）
    sample: Option<String>,
    /// 只有战棋局时的说明（战棋按名次统计、不计胜负）
    bg_note: Option<String>,
    games: Cell,
    games_sub: String,
    streak: Cell,
    /// 连胜胶囊：（是不是连胜, 方向文案）；无连胜时隐藏
    streak_badge: Option<(bool, String)>,
    bg_avg: Cell,
    bg_avg_sub: String,
}

/// 战棋名次指标（宿主 `BgPlaceHeadlineVM`）。
struct Head {
    avg: f64,
    rate: i64,
    n: i64,
    duo: bool,
    /// 场均名次的形状类（宿主 `avgTone`）
    shape: String,
}

/// 场均名次的形状类：宿主 `PlaceTone` 的线上字面量就是类名（`good` / `neutral` / `bad`，TS `placeShape`）；
/// 旧宿主没给时按中档。
fn place_class(tone: Option<PlaceTone>) -> String {
    wire_str(&tone.unwrap_or_default()).unwrap_or_default()
}

/// 战棋局数（单人 + Duo）：宿主 `shareCard.bgGames`；没有分享图投影时按两桶局数相加（`summaryBgGames`）。
pub(super) fn bg_games(s: &MatchSummary) -> i64 {
    s.share_card.as_ref().map_or_else(
        || s.bg.games + s.bg_duo.as_ref().map_or(0, |d| d.games),
        |c| c.bg_games,
    )
}

/// 范围里只有战棋局（非战棋 0 局且战棋有局，IR-H2-04 / IR2-E-23）。
pub(super) fn bg_only(s: &MatchSummary) -> bool {
    s.total == 0 && bg_games(s) > 0
}

fn headline(s: &MatchSummary) -> Option<Head> {
    let h = s.share_card.as_ref()?.bg_head.as_ref()?;
    Some(Head {
        avg: h.avg,
        rate: h.rate,
        n: h.n,
        duo: h.duo,
        shape: place_class(h.avg_tone),
    })
}

/// 战棋名次副行「前四率 67% · 3 局」（Duo 写前二率；`bgHeadlineSub`）。
fn headline_sub(tr: Tr, head: &Head) -> String {
    let rate = head.rate.to_string();
    let vars = [("rate", rate.as_str())];
    // 两支都以字面键调 fmt_plural：i18n 审计按调用点认 `<键>.one` 等复数变体（r15b NEW-ci-03）
    if head.duo {
        tr.fmt_plural("matches.bgAvgSubDuo", head.n, &vars)
    } else {
        tr.fmt_plural("matches.bgAvgSub", head.n, &vars)
    }
}

/// 模型输入。
struct Input<'a> {
    summary: Option<&'a MatchSummary>,
    failed: bool,
    /// 表格当前显示的行数（「显示最近 n 场」）
    shown: usize,
    scope_key: &'static str,
    /// 模式筛选是非战棋模式（战棋场均写「—」）
    mode_non_bg: bool,
}

fn pending_model(tr: Tr, input: &Input) -> Metrics {
    let note = tr.get(if input.failed {
        "matches.summaryUnavailable"
    } else {
        "matches.summaryLoading"
    });
    Metrics {
        winrate: Cell::new("—", "value winrate empty loading", Some(note.clone())),
        games: Cell::new("—", "value empty loading", Some(tr.get(input.scope_key))),
        games_sub: note.clone(),
        streak: Cell::new("—", "value empty loading", Some(note.clone())),
        bg_avg: Cell::new("—", "value empty loading", Some(note)),
        ..Metrics::default()
    }
}

fn metrics_model(tr: Tr, input: &Input) -> Metrics {
    let Some(s) = input.summary else {
        return pending_model(tr, input);
    };
    let (w, l, tied, total) = (s.w, s.l, s.tied, s.total);
    let decided = w + l;
    // 胜率 / 色阶 / 样本标记读宿主 `shareCard`（恒给）；旧宿主没有时胜率记 0、色阶按中档、不标样本少
    let card = s.share_card.as_ref();
    let rate = card.map_or(0, |c| c.rate);
    let tone = wire_str(&card.and_then(|c| c.rate_tone).unwrap_or_default()).unwrap_or_default();
    let bg = bg_games(s);
    let only_bg = total == 0 && bg > 0;
    let (rate_s, w_s, l_s, tied_s, decided_s, total_s) = (
        rate.to_string(),
        w.to_string(),
        l.to_string(),
        tied.to_string(),
        decided.to_string(),
        total.to_string(),
    );

    // 完整口径句进 tooltip，副行只留紧凑战绩
    let winrate_tip = if total > 0 {
        if tied > 0 {
            tr.fmt(
                "matches.winrateWithTies",
                &[
                    ("rate", rate_s.as_str()),
                    ("won", w_s.as_str()),
                    ("lost", l_s.as_str()),
                    ("tied", tied_s.as_str()),
                    ("decided", decided_s.as_str()),
                    ("total", total_s.as_str()),
                ],
            )
        } else {
            tr.fmt_plural(
                "matches.winrate",
                decided,
                &[
                    ("rate", rate_s.as_str()),
                    ("won", w_s.as_str()),
                    ("total", decided_s.as_str()),
                ],
            )
        }
    } else if only_bg {
        tr.get("matches.bgNoWinrate")
    } else {
        String::new()
    };
    let winrate = if decided > 0 {
        // 大数一位小数（§5.5「56.3%」）
        let big = to_fixed(w as f64 / decided as f64 * 100.0, 1);
        let class = format!("value winrate shape {} {tone}", tone_shape(&tone));
        Cell::new(format!("{big}%"), class, Some(winrate_tip))
    } else {
        Cell::new("—", "value winrate empty", Some(winrate_tip))
    };
    let record = (total > 0).then(|| {
        if tied > 0 {
            tr.fmt_plural(
                "matches.recordWithTies",
                tied,
                &[("w", w_s.as_str()), ("l", l_s.as_str())],
            )
        } else {
            format!("{w}-{l}")
        }
    });
    // 宿主 `lowSample` 已含「有非战棋局」与「决出局数 < 200」两个条件
    let sample = card
        .and_then(|c| c.low_sample)
        .unwrap_or(false)
        .then(|| tr.fmt("state.sampleN", &[("n", decided_s.as_str())]));
    let bg_note = (total == 0 && only_bg).then(|| tr.get("matches.bgNoWinrate"));

    let games = if total > 0 {
        Cell::new(total_s.clone(), "value", Some(tr.get(input.scope_key)))
    } else {
        Cell::new("—", "value empty", Some(tr.get(input.scope_key)))
    };
    // 有战棋局时副行说明「另有 n 局战棋不计入胜负」；截断提示在表格上方 #matches-cap
    let games_sub = if bg > 0 {
        tr.fmt_plural("matches.gamesExclBg", bg, &[])
    } else if total > 0 {
        let shown = input.shown.to_string();
        tr.fmt_plural(
            "matches.showingLatest",
            total,
            &[("n", shown.as_str()), ("total", total_s.as_str())],
        )
    } else {
        String::new()
    };

    // 连胜只认摘要：宿主剔除「结果」筛选与战棋（C-03）；没有非战棋局时写空值态
    let streak_vm = s.streak.as_ref().filter(|_| total > 0);
    let (streak, streak_badge) = match streak_vm {
        Some(st) => {
            let won = st.result == StreakResult::Won;
            let n = st.count.to_string();
            let tip = tr.fmt(
                if won {
                    "matches.streakWin"
                } else {
                    "matches.streakLoss"
                },
                &[("n", n.as_str())],
            );
            let dir = tr.get(if won {
                "matches.streakDirWin"
            } else {
                "matches.streakDirLoss"
            });
            (Cell::new(n, "value", Some(tip)), Some((won, dir)))
        }
        None => (Cell::new("—", "value empty", None), None),
    };

    let head = (!input.mode_non_bg).then(|| headline(s)).flatten();
    let (bg_avg, bg_avg_sub) = match head {
        Some(h) => {
            let tip = tr.get(if h.duo {
                "matches.bgAvgPlaceDuo"
            } else {
                "matches.bgAvgPlace"
            });
            let class = format!("value shape {}", h.shape);
            (
                Cell::new(to_fixed(h.avg, 1), class, Some(tip)),
                headline_sub(tr, &h),
            )
        }
        None => (Cell::new("—", "value empty", None), String::new()),
    };

    Metrics {
        winrate,
        record,
        sample,
        bg_note,
        games,
        games_sub,
        streak,
        streak_badge,
        bg_avg,
        bg_avg_sub,
    }
}

/// `#matches-metrics`：摘要缺席 / 失败、首拉失败（整行收起）、只有战棋局（换成战棋四格）四种状态。
pub(super) fn metrics_row(env: Env) -> impl IntoView {
    let tr = env.tr;
    let model = Memo::new(move |_| {
        let shown = sto(|s| {
            let limit = s.display_limit.get();
            s.rows.with(|r| r.len().min(limit))
        });
        let scope_key = if env.m.include_archived.get() {
            "stats.archivedScopeHint"
        } else {
            "stats.activeScopeHint"
        };
        let mode_non_bg = env
            .m
            .query
            .with(|q| !q.game_type.is_empty() && !is_bg_type(Some(q.game_type.as_str())));
        let failed = env.m.summary_failed.get();
        env.m.summary.with(|s| {
            metrics_model(
                tr,
                &Input {
                    summary: s.as_deref(),
                    failed,
                    shown,
                    scope_key,
                    mode_non_bg,
                },
            )
        })
    });
    let hidden = move || load_failed() || env.m.summary.with(|s| s.as_deref().is_some_and(bg_only));
    let winrate_sub = move || {
        model.with(|m| {
            if let Some(record) = &m.record {
                let sample = m
                    .sample
                    .clone()
                    .map(|n| view! { " " <span class="shape pre sample">{n}</span> });
                view! {
                    <span>{record.clone()}</span>
                    {sample}
                }
                .into_any()
            } else if let Some(note) = &m.bg_note {
                view! { <span>{note.clone()}</span> }.into_any()
            } else {
                ().into_any()
            }
        })
    };
    let badge_class = move || {
        model.with(|m| match m.streak_badge {
            Some((true, _)) => "sub pill ok streak-badge win",
            Some((false, _)) => "sub pill err streak-badge loss",
            None => "sub streak-badge hidden",
        })
    };
    let badge = move || {
        model.with(|m| {
            m.streak_badge.clone().map(|(won, dir)| {
                view! {
                    {icon(if won { "i-ok-f" } else { "i-err-f" }, "ic sm f")}
                    <span>{dir}</span>
                }
            })
        })
    };
    view! {
        <div id="matches-metrics" class="metric-row col-12" class:hidden=hidden>
            <div class="metric">
                <span class="label" data-i18n="matches.metric.winrate">
                    {tr.t("matches.metric.winrate")}
                </span>
                <div
                    id="winrate"
                    class=move || model.with(|m| m.winrate.class.clone())
                    data-tip=move || model.with(|m| m.winrate.tip.clone())
                    title=move || model.with(|m| m.winrate.tip.clone())
                >
                    {move || model.with(|m| m.winrate.text.clone())}
                </div>
                <span class="sub" id="winrate-sub">{winrate_sub}</span>
            </div>
            <div class="metric">
                <span class="label" data-i18n="matches.metric.games">
                    {tr.t("matches.metric.games")}
                </span>
                <span
                    class=move || model.with(|m| m.games.class.clone())
                    id="matches-games"
                    data-tip=move || model.with(|m| m.games.tip.clone())
                    title=move || model.with(|m| m.games.tip.clone())
                >
                    {move || model.with(|m| m.games.text.clone())}
                </span>
                <span class="sub" id="matches-games-sub">
                    {move || model.with(|m| m.games_sub.clone())}
                </span>
            </div>
            <div class="metric">
                <span class="label" data-i18n="matches.metric.streak">
                    {tr.t("matches.metric.streak")}
                </span>
                <div
                    id="matches-streak-n"
                    class=move || model.with(|m| m.streak.class.clone())
                    data-tip=move || model.with(|m| m.streak.tip.clone())
                    title=move || model.with(|m| m.streak.tip.clone())
                >
                    {move || model.with(|m| m.streak.text.clone())}
                </div>
                <span id="matches-streak" class=badge_class>{badge}</span>
            </div>
            <div class="metric">
                <span class="label" data-i18n="matches.metric.bgAvg">
                    {tr.t("matches.metric.bgAvg")}
                </span>
                <span
                    class=move || model.with(|m| m.bg_avg.class.clone())
                    id="matches-bg-avg"
                    data-tip=move || model.with(|m| m.bg_avg.tip.clone())
                    title=move || model.with(|m| m.bg_avg.tip.clone())
                >
                    {move || model.with(|m| m.bg_avg.text.clone())}
                </span>
                <span class="sub" id="matches-bg-avg-sub">
                    {move || model.with(|m| m.bg_avg_sub.clone())}
                </span>
            </div>
        </div>
    }
}

/* ───────────────────────── 只有战棋局时的战棋四格 ───────────────────────── */

/// 战棋四格的模型（宿主 `MatchBgOnlyMetricsVM` → 文案）。
#[derive(Clone, Debug, PartialEq)]
struct BgMetrics {
    duo: bool,
    games: Cell,
    games_sub: String,
    avg: Cell,
    rate: Cell,
    best: Cell,
}

impl Default for BgMetrics {
    /// 收起时的占位（index.html 的初始结构：`.value` 空）。
    fn default() -> Self {
        Self {
            duo: false,
            games: Cell::new("", "value", None),
            games_sub: String::new(),
            avg: Cell::new("", "value", None),
            rate: Cell::new("", "value", None),
            best: Cell::new("", "value", None),
        }
    }
}

fn bg_metrics_model(tr: Tr, m: &MatchBgOnlyMetricsVM) -> BgMetrics {
    let games_sub = if m.duo_extra > 0 {
        tr.fmt_plural("matches.metric.bgDuoExtra", m.duo_extra, &[])
    } else {
        String::new()
    };
    let avg = match m.avg.filter(|_| m.place_n > 0) {
        Some(avg) => {
            let tip = tr.get(if m.duo {
                "matches.bgAvgPlaceDuo"
            } else {
                "matches.bgAvgPlace"
            });
            Cell::new(
                to_fixed(avg, 1),
                format!("value shape {}", place_class(m.avg_tone)),
                Some(tip),
            )
        }
        None => Cell::new("—", "value empty", None),
    };
    let rate = match m.rate.filter(|_| m.place_n > 0) {
        Some(rate) => Cell::new(format!("{rate}%"), "value", None),
        None => Cell::new("—", "value empty", None),
    };
    let best = match m.best {
        Some(best) => Cell::new(best.to_string(), "value", None),
        None => Cell::new("—", "value empty", None),
    };
    BgMetrics {
        duo: m.duo,
        games: Cell::new(m.games.to_string(), "value", None),
        games_sub,
        avg,
        rate,
        best,
    }
}

/// `#matches-bg-metrics`：范围里只有战棋局时与构筑四格二选一（宿主只在这时给 `bgOnlyMetrics`）。
pub(super) fn bg_metrics_row(env: Env) -> impl IntoView {
    let tr = env.tr;
    let model = Memo::new(move |_| {
        env.m.summary.with(|s| {
            s.as_ref()
                .and_then(|s| s.bg_only_metrics.as_ref())
                .map(|m| bg_metrics_model(tr, m))
                .unwrap_or_default()
        })
    });
    let hidden = move || {
        load_failed()
            || env.m.summary.with(|s| {
                s.as_ref()
                    .and_then(|s| s.bg_only_metrics.as_ref())
                    .is_none()
            })
    };
    // 标签随桶换：data-i18n 一起改（切语言时按当前口径重写）
    let games_key = move || {
        if model.with(|m| m.duo) {
            "matches.metric.bgDuoGames"
        } else {
            "matches.metric.bgGames"
        }
    };
    let rate_key = move || {
        if model.with(|m| m.duo) {
            "matches.bgTop2"
        } else {
            "matches.bgTop4"
        }
    };
    view! {
        <div id="matches-bg-metrics" class="metric-row col-12" class:hidden=hidden>
            <div class="metric">
                <span class="label" id="matches-bgm-games-label" data-i18n=games_key>
                    {move || tr.get(games_key())}
                </span>
                <span class=move || model.with(|m| m.games.class.clone()) id="matches-bgm-games">
                    {move || model.with(|m| m.games.text.clone())}
                </span>
                <span class="sub" id="matches-bgm-games-sub">
                    {move || model.with(|m| m.games_sub.clone())}
                </span>
            </div>
            <div class="metric">
                <span class="label" data-i18n="matches.metric.bgAvgPlace">
                    {tr.t("matches.metric.bgAvgPlace")}
                </span>
                <span
                    class=move || model.with(|m| m.avg.class.clone())
                    id="matches-bgm-avg"
                    data-tip=move || model.with(|m| m.avg.tip.clone())
                    title=move || model.with(|m| m.avg.tip.clone())
                >
                    {move || model.with(|m| m.avg.text.clone())}
                </span>
            </div>
            <div class="metric">
                <span class="label" id="matches-bgm-rate-label" data-i18n=rate_key>
                    {move || tr.get(rate_key())}
                </span>
                <span class=move || model.with(|m| m.rate.class.clone()) id="matches-bgm-rate">
                    {move || model.with(|m| m.rate.text.clone())}
                </span>
            </div>
            <div class="metric">
                <span class="label" data-i18n="matches.metric.bgBest">
                    {tr.t("matches.metric.bgBest")}
                </span>
                <span class=move || model.with(|m| m.best.class.clone()) id="matches-bgm-best">
                    {move || model.with(|m| m.best.text.clone())}
                </span>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::types::{BgPlaceHeadlineVM, MatchShareCardVM, StreakVM, WrTone};

    use super::*;
    use crate::i18n::I18n;

    fn tr() -> Tr {
        let tr = Tr::default();
        let pairs = [
            ("matches.summaryLoading", "统计加载中…"),
            ("matches.summaryUnavailable", "统计暂不可用"),
            ("stats.activeScopeHint", "范围"),
            (
                "matches.winrateWithTies",
                "{rate}|{won}|{lost}|{tied}|{decided}|{total}",
            ),
            ("matches.winrate", "{rate}% {won}/{total} n={n}"),
            ("matches.recordWithTies", "{w}-{l}-{n}平"),
            ("state.sampleN", "样本 {n}"),
            ("matches.gamesExclBg", "另有 {n} 局战棋"),
            ("matches.showingLatest", "显示 {n} / {total}"),
            ("matches.streakWin", "连胜 {n}"),
            ("matches.streakDirWin", "连胜"),
            ("matches.bgAvgPlace", "场均名次"),
            ("matches.bgAvgSub", "前四率 {rate}% · {n} 局"),
            ("matches.bgNoWinrate", "战棋不计胜负"),
            ("matches.metric.bgDuoExtra", "另有 {n} 局 Duo"),
        ];
        let dict: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    fn input(summary: Option<&MatchSummary>) -> Input<'_> {
        Input {
            summary,
            failed: false,
            shown: 12,
            scope_key: "stats.activeScopeHint",
            mode_non_bg: false,
        }
    }

    #[test]
    fn pending_summary_writes_dash_with_loading() {
        let tr = tr();
        let m = metrics_model(tr, &input(None));
        assert_eq!(m.winrate.text, "—");
        assert_eq!(m.winrate.class, "value winrate empty loading");
        assert_eq!(m.games_sub, "统计加载中…");
        assert_eq!(m.streak.class, "value empty loading");
        let failed = metrics_model(
            tr,
            &Input {
                failed: true,
                ..input(None)
            },
        );
        assert_eq!(failed.bg_avg.tip.as_deref(), Some("统计暂不可用"));
    }

    #[test]
    fn constructed_summary_matches_ts_metrics() {
        let tr = tr();
        let s = MatchSummary {
            w: 9,
            l: 7,
            tied: 1,
            total: 17,
            streak: Some(StreakVM {
                result: StreakResult::Won,
                count: 3,
            }),
            // 宿主口径：9 / 16 → 56 高、决出 16 局 < 200 样本少（hm-data `share_card_rate_tone_and_low_sample_follow_ts_metrics`）
            share_card: Some(MatchShareCardVM {
                rate: 56,
                rate_tone: Some(WrTone::High),
                low_sample: Some(true),
                ..MatchShareCardVM::default()
            }),
            ..MatchSummary::default()
        };
        let m = metrics_model(tr, &input(Some(&s)));
        assert_eq!(m.winrate.text, "56.3%");
        assert_eq!(m.winrate.class, "value winrate shape good wr-high");
        assert_eq!(m.winrate.tip.as_deref(), Some("56|9|7|1|16|17"));
        assert_eq!(m.record.as_deref(), Some("9-7-1平"));
        assert_eq!(m.sample.as_deref(), Some("样本 16"));
        assert_eq!(m.games.text, "17");
        assert_eq!(m.games_sub, "显示 12 / 17");
        assert_eq!(m.streak.text, "3");
        assert_eq!(m.streak_badge, Some((true, "连胜".to_owned())));
        assert_eq!(m.bg_avg.text, "—", "没有战棋名次");
    }

    #[test]
    fn bg_only_summary_explains_no_winrate() {
        let tr = tr();
        let mut s = MatchSummary {
            share_card: Some(MatchShareCardVM {
                bg_games: 3,
                bg_only: true,
                bg_head: Some(BgPlaceHeadlineVM {
                    avg: 3.3333,
                    rate: 67,
                    n: 3,
                    duo: false,
                    avg_tone: Some(PlaceTone::Good),
                }),
                ..MatchShareCardVM::default()
            }),
            ..MatchSummary::default()
        };
        s.bg.games = 3;
        assert!(bg_only(&s));
        let m = metrics_model(tr, &input(Some(&s)));
        assert_eq!(m.winrate.text, "—");
        assert_eq!(m.winrate.tip.as_deref(), Some("战棋不计胜负"));
        assert_eq!(m.bg_note.as_deref(), Some("战棋不计胜负"));
        assert_eq!(m.record, None);
        assert_eq!(m.games_sub, "另有 3 局战棋");
        assert_eq!(m.bg_avg.text, "3.3");
        assert_eq!(m.bg_avg.class, "value shape good");
        assert_eq!(m.bg_avg_sub, "前四率 67% · 3 局");
        let non_bg = metrics_model(
            tr,
            &Input {
                mode_non_bg: true,
                ..input(Some(&s))
            },
        );
        assert_eq!(non_bg.bg_avg.text, "—", "筛到非战棋模式不写战棋场均");
    }

    /// 色阶 / 色档只读宿主：前端不比 56 / 45 / 200 / 3.5 / 5（阈值用例在 hm-data `place_tone_matches_ts_place_shape`、
    /// `share_card_rate_tone_and_low_sample_follow_ts_metrics`）；旧宿主没给时按中档、不标样本少。
    #[test]
    fn tones_come_from_the_host() {
        assert_eq!(place_class(Some(PlaceTone::Bad)), "bad");
        assert_eq!(place_class(Some(PlaceTone::Good)), "good");
        assert_eq!(place_class(None), "neutral");
        let tr = tr();
        let s = MatchSummary {
            w: 3,
            l: 7,
            total: 10,
            share_card: Some(MatchShareCardVM {
                rate: 30,
                rate_tone: Some(WrTone::Low),
                low_sample: Some(false),
                ..MatchShareCardVM::default()
            }),
            ..MatchSummary::default()
        };
        let m = metrics_model(tr, &input(Some(&s)));
        assert_eq!(m.winrate.class, "value winrate shape bad wr-low");
        assert_eq!(m.sample, None, "宿主说样本够就不叠标记");
        let legacy = MatchSummary {
            share_card: None,
            ..s
        };
        let m = metrics_model(tr, &input(Some(&legacy)));
        assert_eq!(m.winrate.class, "value winrate shape neutral wr-mid");
        assert_eq!(m.sample, None);
    }

    #[test]
    fn bg_only_metrics_read_host_vm() {
        let tr = tr();
        let vm = MatchBgOnlyMetricsVM {
            duo: false,
            games: 3,
            duo_extra: 2,
            place_n: 3,
            avg: Some(3.3333),
            rate: Some(67),
            best: Some(1),
            avg_tone: Some(PlaceTone::Good),
        };
        let m = bg_metrics_model(tr, &vm);
        assert_eq!(m.games.text, "3");
        assert_eq!(m.games_sub, "另有 2 局 Duo");
        assert_eq!(m.avg.text, "3.3");
        assert_eq!(m.avg.class, "value shape good", "形状读宿主 avgTone");
        assert_eq!(m.rate.text, "67%");
        assert_eq!(m.best.text, "1");
        let empty = bg_metrics_model(
            tr,
            &MatchBgOnlyMetricsVM {
                duo: true,
                games: 2,
                ..MatchBgOnlyMetricsVM::default()
            },
        );
        assert_eq!(empty.avg.class, "value empty");
        assert_eq!(empty.rate.text, "—");
        assert_eq!(empty.best.text, "—");
        assert!(empty.duo);
    }
}
