//! 竞技场赛季窗口与摘要（TS：`src/main/arenaSeason.ts` + `src/shared/arena.ts`）。
//!
//! # 窗口口径只有一处
//!
//! 赛季起点 = 补丁日（若可用且不在未来），否则**回退 30 天**。
//! 摘要（`arenaSeasonRecap`）、竞技场页主列表（`arenaRunsInSeason`）、
//! 「高胜场次」列表（`arenaSeasonHighWinRuns`）必须共用同一个 `seasonStart`——
//! 此前摘要按本补丁算、列表却铺全量，上个补丁的轮次会一直挂着（规格 R-27）。
//!
//! 无补丁日时的 30 天回退窗口按小时对齐（[`arena_season_clock`]），
//! 否则 `startTs` 每帧都变，整份 state 会被当成有变更重发。
//!
//! 「只汇总本地跑次，不编造社区套」——TS 文件头那句话在这里同样成立。

use serde::{Deserialize, Serialize};

/// 赛季摘要（TS `ArenaSeasonRecap`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaSeasonRecap {
    /// 窗口内的轮次数。
    pub games: i64,
    /// 胜场合计。
    pub wins: i64,
    /// 负场合计。
    pub losses: i64,
    /// 平均胜场（只按**已结束**的轮次算，保留一位小数）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_wins: Option<f64>,
    /// 平均每抓评分（保留一位小数）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_score: Option<f64>,
    /// 10 胜以上的轮次数。
    pub high_wins: i64,
    /// 本窗口起点（补丁日或回退 30 天）。
    pub start_ts: i64,
}

/// 摘要的输入行（只要用得到的字段）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArenaSeasonRow {
    /// 轮次开始时刻。
    pub start_ts: i64,
    /// 胜场。
    pub wins: i64,
    /// 负场。
    pub losses: i64,
    /// 是否已结束。
    pub done: bool,
    /// 每抓平均分。
    pub score: Option<f64>,
}

/// 一位小数四舍五入（TS `Math.round(x * 10) / 10`）。
fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// 每抓评分的平均（TS `arenaRunScoreAvg`）：`projectedDeckScore` 优先，回退 `rankScore`。
#[must_use]
pub fn arena_run_score_avg(picks: &[(Option<f64>, Option<f64>)]) -> Option<f64> {
    if picks.is_empty() {
        return None;
    }
    let mut sum = 0.0;
    let mut n = 0i64;
    for (projected, rank) in picks {
        let Some(v) = projected.or(*rank).filter(|v| v.is_finite()) else {
            continue;
        };
        sum += v;
        n += 1;
    }
    (n > 0).then(|| round1(sum / n as f64))
}

/// 补丁日文本 → epoch ms（TS `arenaPatchDateMs`）；非法 / 未来一律 `None`。
///
/// 只接受 `YYYY-MM-DD` 与 `YYYY-MM-DDTHH:MM:SS(.mmm)?Z` 两种（TS 那边是 `Date.parse`，
/// 云端补丁日字段就这两种形状）。
#[must_use]
pub fn arena_patch_date_ms(date: Option<&str>, now: i64) -> Option<i64> {
    let text = date?.trim();
    if text.is_empty() {
        return None;
    }
    let ts = parse_iso_utc(text)?;
    (ts > 0 && ts <= now).then_some(ts)
}

fn parse_iso_utc(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i64 = text.get(0..4)?.parse().ok()?;
    let month: u32 = text.get(5..7)?.parse().ok()?;
    let day: u32 = text.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (mut hour, mut minute, mut second, mut millis) = (0u32, 0u32, 0u32, 0u32);
    if bytes.len() > 10 {
        if bytes[10] != b'T' && bytes[10] != b' ' {
            return None;
        }
        hour = text.get(11..13)?.parse().ok()?;
        minute = text.get(14..16)?.parse().ok()?;
        if bytes.len() >= 19 {
            second = text.get(17..19)?.parse().ok()?;
        }
        if bytes.len() >= 23 && bytes[19] == b'.' {
            millis = text.get(20..23)?.parse().ok()?;
        }
        if hour > 23 || minute > 59 || second > 59 {
            return None;
        }
    }
    Some(crate::clock::ms_from_civil(
        &crate::clock::CivilTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
            millis,
        },
        0,
    ))
}

/// 赛季起点（TS `arenaSeasonStartTs`）：补丁日可用且不在未来就用它，否则回退 30 天。
#[must_use]
pub fn arena_season_start_ts(now: i64, patch_date_ms: Option<i64>) -> i64 {
    if let Some(patch) = patch_date_ms.filter(|p| *p > 0 && *p <= now) {
        return patch;
    }
    now - 30 * 24 * 60 * 60 * 1000
}

/// 30 天回退窗口按小时对齐（TS `arenaSeasonClock`）。
#[must_use]
pub fn arena_season_clock(now: i64) -> i64 {
    (now / 3_600_000) * 3_600_000
}

/// 赛季摘要（TS `arenaSeasonRecap`）：单次遍历，已结束轮数与胜场和一起累计。
#[must_use]
pub fn arena_season_recap(runs: &[ArenaSeasonRow], season_start: i64) -> ArenaSeasonRecap {
    let mut games = 0i64;
    let mut wins = 0i64;
    let mut losses = 0i64;
    let mut win_sum = 0i64;
    let mut done = 0i64;
    let mut score_sum = 0.0f64;
    let mut score_n = 0i64;
    let mut high_wins = 0i64;
    for run in runs {
        if run.start_ts < season_start {
            continue;
        }
        games += 1;
        wins += run.wins.max(0);
        losses += run.losses.max(0);
        if run.done {
            done += 1;
            win_sum += run.wins.max(0);
        }
        if let Some(score) = run.score.filter(|s| s.is_finite()) {
            score_sum += score;
            score_n += 1;
        }
        if run.wins >= 10 {
            high_wins += 1;
        }
    }
    ArenaSeasonRecap {
        games,
        wins,
        losses,
        avg_wins: (done > 0).then(|| round1(win_sum as f64 / done as f64)),
        avg_score: (score_n > 0).then(|| round1(score_sum / score_n as f64)),
        high_wins,
        start_ts: season_start,
    }
}

/// 10 胜以上的轮次（TS `arenaHighWinRuns`）。
#[must_use]
pub fn arena_high_win_runs(runs: &[ArenaSeasonRow], min_wins: i64) -> Vec<ArenaSeasonRow> {
    runs.iter()
        .copied()
        .filter(|r| r.wins >= min_wins)
        .collect()
}

/// 竞技场页主列表口径（TS `arenaRunsInSeason`）：只取赛季起点之后的跑次。
///
/// `season_start <= 0`（无赛季信息）时退化为全部。
#[must_use]
pub fn arena_runs_in_season<T: Clone>(
    runs: &[T],
    season_start: i64,
    start_ts_of: &dyn Fn(&T) -> i64,
) -> Vec<T> {
    if season_start <= 0 {
        return runs.to_vec();
    }
    runs.iter()
        .filter(|r| start_ts_of(r) >= season_start)
        .cloned()
        .collect()
}

/// 「高胜场次」列表口径（TS `arenaSeasonHighWinRuns`，规格 R-27）：
/// 与摘要的 `highWins` **同一窗口**。
#[must_use]
pub fn arena_season_high_win_runs(
    runs: &[ArenaSeasonRow],
    season_start: i64,
    min_wins: i64,
) -> Vec<ArenaSeasonRow> {
    let in_season = arena_runs_in_season(runs, season_start, &|r: &ArenaSeasonRow| r.start_ts);
    arena_high_win_runs(&in_season, min_wins)
}

/// overlay 胜率色阶（TS `src/shared/arena.ts` 的 `arenaOfferWrTone`）：≥56 高 / ≥45 中 / 其余低。
#[must_use]
pub fn arena_offer_wr_tone(wr: f64) -> &'static str {
    if wr >= 56.0 {
        "wr-high"
    } else if wr >= 45.0 {
        "wr-mid"
    } else {
        "wr-low"
    }
}

/// Firestone 职业分表文件名（全小写；TS `ARENA_CLASS_CONTEXTS`）。
pub const ARENA_CLASS_CONTEXTS: [&str; 11] = [
    "deathknight",
    "demonhunter",
    "druid",
    "hunter",
    "mage",
    "paladin",
    "priest",
    "rogue",
    "shaman",
    "warlock",
    "warrior",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn row(
        start_ts: i64,
        wins: i64,
        losses: i64,
        done: bool,
        score: Option<f64>,
    ) -> ArenaSeasonRow {
        ArenaSeasonRow {
            start_ts,
            wins,
            losses,
            done,
            score,
        }
    }

    #[test]
    fn patch_date_must_be_parseable_and_not_in_the_future() {
        let now = 1_789_819_200_000; // 2026-09-19T12:00:00Z
        assert_eq!(
            arena_patch_date_ms(Some("2026-09-01"), now),
            Some(1_788_220_800_000)
        );
        assert_eq!(
            arena_patch_date_ms(Some("2026-09-01T00:00:00.000Z"), now),
            Some(1_788_220_800_000)
        );
        assert_eq!(
            arena_patch_date_ms(Some("2099-01-01"), now),
            None,
            "未来补丁日不采纳"
        );
        assert_eq!(arena_patch_date_ms(Some("nope"), now), None);
        assert_eq!(arena_patch_date_ms(None, now), None);
    }

    #[test]
    fn season_start_falls_back_to_thirty_days() {
        let now = 1_789_819_200_000;
        assert_eq!(arena_season_start_ts(now, None), now - 30 * 86_400_000);
        assert_eq!(arena_season_start_ts(now, Some(12_345)), 12_345);
        assert_eq!(
            arena_season_start_ts(now, Some(now + 1)),
            now - 30 * 86_400_000,
            "未来补丁日按无补丁处理"
        );
    }

    #[test]
    fn season_clock_is_hour_aligned() {
        assert_eq!(arena_season_clock(3_600_000 + 12_345), 3_600_000);
    }

    #[test]
    fn recap_averages_only_finished_runs() {
        let runs = vec![
            row(100, 12, 3, true, Some(60.0)),
            row(200, 4, 3, false, Some(50.0)),
            row(50, 9, 3, true, None), // 窗口外
        ];
        let recap = arena_season_recap(&runs, 100);
        assert_eq!(recap.games, 2);
        assert_eq!((recap.wins, recap.losses), (16, 6));
        assert_eq!(recap.avg_wins, Some(12.0), "只按已结束的轮次平均");
        assert_eq!(recap.avg_score, Some(55.0));
        assert_eq!(recap.high_wins, 1);
        assert_eq!(recap.start_ts, 100);
    }

    #[test]
    fn high_win_list_uses_the_same_window_as_the_recap() {
        let runs = vec![row(50, 11, 1, true, None), row(200, 10, 1, true, None)];
        let recap = arena_season_recap(&runs, 100);
        let listed = arena_season_high_win_runs(&runs, 100, 10);
        assert_eq!(recap.high_wins as usize, listed.len(), "两处数字必须对得上");
        assert_eq!(listed.len(), 1);
    }

    #[test]
    fn score_avg_prefers_projected_then_rank() {
        assert_eq!(
            arena_run_score_avg(&[(Some(60.0), Some(1.0)), (None, Some(50.0))]),
            Some(55.0)
        );
        assert_eq!(arena_run_score_avg(&[]), None);
        assert_eq!(arena_run_score_avg(&[(None, None)]), None);
    }

    #[test]
    fn wr_tone_thresholds() {
        assert_eq!(arena_offer_wr_tone(56.0), "wr-high");
        assert_eq!(arena_offer_wr_tone(55.9), "wr-mid");
        assert_eq!(arena_offer_wr_tone(45.0), "wr-mid");
        assert_eq!(arena_offer_wr_tone(44.9), "wr-low");
    }
}
