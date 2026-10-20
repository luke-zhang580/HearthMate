//! 今日会话回顾卡 `#matches-session`（F1-04，M-06；对照 `src/renderer/src/appMatches/bgInsights.ts` 的
//! `renderSessionReview` / `sessionBucket` / `sessionRecordText`）。
//!
//! 数据只读整帧的 `state.session`（宿主 `SessionRecapVM`，「今日会话」开关 `settings.showSession` 打开时才看），
//! 不依赖战绩页的筛选与摘要。IR-H2-04：胜负 / 连胜只算非战棋局（宿主同口径）；当天只打了战棋时卡片照样出现，
//! 头部写「今日战棋 n 局，不计胜负」，下面只有战棋两组（单人 / Duo）。TS 的内容指纹由 `Memo` 按值比较代替。

use hm_contract::types::{SessionRecapVM, StreakResult};
use leptos::prelude::*;

use super::bg_stats::{mini_metric, pct_text, place_wall, signed_delta};
use crate::app::{use_app, MainState};
use crate::i18n::Tr;
use crate::pages::to_fixed;

/// 会话回顾里的一组（单人 / Duo）。
#[derive(Clone, Debug, PartialEq)]
struct SessionBucket {
    label: String,
    cells: Vec<(String, String)>,
    /// 名次墙（有局时才画）
    places: Vec<i64>,
    /// 名次墙胜线（单人 4 / Duo 2）
    win_cut: usize,
}

#[derive(Clone, Debug, PartialEq)]
struct SessionModel {
    /// `#matches-session-record`
    record: String,
    buckets: Vec<SessionBucket>,
}

/// 帧里要看的会话：开关关着时当没有（同 TS `state.settings.showSession ? state.session : null`）。
fn session_of(state: Option<&MainState>) -> Option<SessionRecapVM> {
    let s = state?;
    if s.settings.show_session {
        s.session.clone()
    } else {
        None
    }
}

/// 头部战绩：`3-1` / `3-1（1 平）`，有连串时补「· 连胜 2」。
fn record_text(tr: Tr, s: &SessionRecapVM) -> String {
    let (w, l) = (s.wins.to_string(), s.losses.to_string());
    let record = if s.tied > 0 {
        tr.fmt_plural(
            "matches.recordWithTies",
            s.tied,
            &[("w", w.as_str()), ("l", l.as_str())],
        )
    } else {
        format!("{w}-{l}")
    };
    let Some(streak) = s.streak.as_ref() else {
        return record;
    };
    let key = match streak.result {
        StreakResult::Won => "matches.streakWin",
        StreakResult::Lost => "matches.streakLoss",
    };
    let n = streak.count.to_string();
    format!("{record} · {}", tr.fmt(key, &[("n", n.as_str())]))
}

fn avg_place(avg: Option<f64>) -> String {
    avg.map_or_else(|| "—".to_owned(), |a| to_fixed(a, 1))
}

/// 整卡模型；`None` = 收起（开关关着 / 没有会话 / 今日一局都没有）。
fn session_model(tr: Tr, s: &SessionRecapVM) -> Option<SessionModel> {
    let total = s.wins + s.losses + s.tied;
    let duo_games = s.bg_duo_games.unwrap_or(0);
    let bg_today = s.bg_games + duo_games;
    if total == 0 && bg_today == 0 {
        return None;
    }
    let record = if total > 0 {
        record_text(tr, s)
    } else {
        tr.fmt_plural("session.bgOnlyToday", bg_today, &[])
    };
    let mut buckets = Vec::new();
    if s.bg_games > 0 {
        buckets.push(SessionBucket {
            label: tr.t("matches.session.solo")(),
            cells: vec![
                (tr.t("matches.bgGames")(), s.bg_games.to_string()),
                (tr.t("matches.bgAvgPlace")(), avg_place(s.bg_avg_place)),
                (tr.t("matches.bgTop4")(), pct_text(s.bg_top4, s.bg_games)),
                (tr.t("matches.bgTop1")(), pct_text(s.bg_top1, s.bg_games)),
                (
                    tr.t("matches.session.ratingDelta")(),
                    signed_delta(s.bg_rating_delta),
                ),
            ],
            places: s.bg_places.clone().unwrap_or_default(),
            win_cut: 4,
        });
    }
    if duo_games > 0 {
        buckets.push(SessionBucket {
            label: tr.t("matches.session.duo")(),
            cells: vec![
                (tr.t("matches.bgGames")(), duo_games.to_string()),
                (tr.t("matches.bgAvgPlace")(), avg_place(s.bg_duo_avg_place)),
                (tr.t("matches.bgTop2")(), pct_text(s.bg_duo_top2, duo_games)),
                (tr.t("matches.bgTop1")(), pct_text(s.bg_duo_top1, duo_games)),
                (
                    tr.t("matches.session.ratingDelta")(),
                    signed_delta(s.bg_duo_rating_delta),
                ),
            ],
            places: s.bg_duo_places.clone().unwrap_or_default(),
            win_cut: 2,
        });
    }
    Some(SessionModel { record, buckets })
}

fn bucket_view(tr: Tr, b: SessionBucket) -> impl IntoView {
    let cells = b
        .cells
        .into_iter()
        .map(|(label, value)| mini_metric(label, value, true))
        .map(IntoAny::into_any)
        .collect_view();
    let wall = b
        .places
        .iter()
        .any(|&x| x > 0)
        .then(|| place_wall(tr, &b.places, b.win_cut));
    view! {
        <div class="session-bucket">
            <h3>{b.label}</h3>
            <div class="bg-overview metric-row">{cells} {wall}</div>
        </div>
    }
}

/// 今日会话回顾卡（index.html `#matches-session` 1:1）。
#[component]
pub(crate) fn MatchesSessionCard() -> AnyView {
    let ctx = use_app();
    let tr = ctx.tr;
    let session = Memo::new(move |_| ctx.state.with(|s| session_of(s.as_deref())));
    let model = Memo::new(move |_| session.with(|s| s.as_ref().and_then(|s| session_model(tr, s))));
    let record = move || model.with(|m| m.as_ref().map(|m| m.record.clone()).unwrap_or_default());
    let body = move || {
        model.get().map(|m| {
            m.buckets
                .into_iter()
                .map(|b| bucket_view(tr, b))
                .map(IntoAny::into_any)
                .collect_view()
        })
    };
    view! {
        <div
            id="matches-session"
            class="card stats-card matches-session col-12"
            class:hidden=move || model.with(Option::is_none)
        >
            <div class="trend-head">
                <div class="stats-heading">
                    <h2 data-i18n="matches.session.title">{tr.t("matches.session.title")}</h2>
                    <p class="hint stats-scope">{tr.t("matches.session.scope")}</p>
                </div>
                <span id="matches-session-record">
                    {record}
                </span>
            </div>
            <div id="matches-session-body">{body}</div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::types::StreakVM;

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

    fn dict() -> Tr {
        tr_with(&[
            ("matches.recordWithTies", "{w}-{l}（{n} 平）"),
            ("matches.streakWin", "连胜 {n}"),
            ("matches.streakLoss", "连败 {n}"),
            ("session.bgOnlyToday", "今日战棋 {n} 局，不计胜负"),
        ])
    }

    #[test]
    fn hidden_when_switch_off_or_no_games() {
        let tr = dict();
        assert_eq!(
            session_model(tr, &SessionRecapVM::default()),
            None,
            "0-0 且无战棋"
        );
        let mut state = MainState {
            session: Some(SessionRecapVM {
                wins: 1,
                ..SessionRecapVM::default()
            }),
            ..MainState::default()
        };
        // 出厂默认是开着的（AppSettings::default），这里显式关掉
        state.settings.show_session = false;
        assert_eq!(session_of(Some(&state)), None, "「今日会话」开关关着");
        state.settings.show_session = true;
        assert!(session_of(Some(&state)).is_some());
        assert_eq!(session_of(None), None);
    }

    #[test]
    fn record_line_with_ties_and_streak() {
        let tr = dict();
        let s = SessionRecapVM {
            wins: 3,
            losses: 1,
            tied: 1,
            streak: Some(StreakVM {
                result: StreakResult::Won,
                count: 2,
            }),
            ..SessionRecapVM::default()
        };
        let m = session_model(tr, &s).expect("有构筑局");
        assert_eq!(m.record, "3-1（1 平） · 连胜 2");
        assert!(m.buckets.is_empty(), "没有战棋局不出两组");
        let plain = SessionRecapVM {
            wins: 2,
            losses: 4,
            streak: Some(StreakVM {
                result: StreakResult::Lost,
                count: 3,
            }),
            ..SessionRecapVM::default()
        };
        assert_eq!(record_text(tr, &plain), "2-4 · 连败 3");
    }

    #[test]
    fn bg_only_day_shows_both_buckets() {
        // IR-H2-04：只打了战棋的一天也要出卡（战棋两组），头部写「不计胜负」
        let tr = dict();
        let s = SessionRecapVM {
            bg_games: 3,
            bg_avg_place: Some(3.25),
            bg_places: Some(vec![1, 0, 1, 0, 0, 1, 0, 0]),
            bg_top1: Some(1),
            bg_top4: Some(2),
            bg_rating_delta: Some(-40),
            bg_duo_games: Some(2),
            bg_duo_top2: Some(1),
            bg_duo_rating_delta: None,
            ..SessionRecapVM::default()
        };
        let m = session_model(tr, &s).expect("只有战棋局也出卡");
        assert_eq!(m.record, "今日战棋 5 局，不计胜负");
        assert_eq!(m.buckets.len(), 2);
        let solo = &m.buckets[0];
        assert_eq!(
            solo.cells
                .iter()
                .map(|(_, v)| v.as_str())
                .collect::<Vec<_>>(),
            ["3", "3.3", "67%", "33%", "-40"]
        );
        assert_eq!((solo.win_cut, solo.places.len()), (4, 8));
        let duo = &m.buckets[1];
        assert_eq!(
            duo.cells
                .iter()
                .map(|(_, v)| v.as_str())
                .collect::<Vec<_>>(),
            ["2", "—", "50%", "—", "—"]
        );
        assert_eq!(duo.win_cut, 2);
        assert!(duo.places.is_empty(), "没有 Duo 名次墙时不画");
    }
}
