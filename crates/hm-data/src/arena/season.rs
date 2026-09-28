//! 竞技场赛季窗口与摘要（TS：`archive/electron-ts:src/main/arenaSeason.ts` + `src/shared/arena.ts`）。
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
//!
//! # 两种赛制分列（B3-14 / D-15）
//!
//! 普通竞技场 5 胜 2 负止，地下竞技场 12 胜 3 负止：场均胜场与「高胜」口径两者不可混算
//! （普通最多 5 胜）。摘要顶层保留合计（侧栏入口判断只看有没有），另按赛制分列；
//! 赛制由 [`arena_run_format`] 定：轮次模式 → 对局 gameType → 战绩推断。

use hm_core::ipc::ArenaRecordTone;
use hm_core::types::ArenaMode;
use serde::{Deserialize, Serialize};

/// 普通竞技场的胜 / 负上限（5 胜 2 负止）。
pub const NORMAL_ARENA_MAX_WINS: i64 = 5;
pub const NORMAL_ARENA_MAX_LOSSES: i64 = 2;
/// 地下竞技场「高胜」口径：10 胜以上（12 胜 3 负止）。
pub const UNDERGROUND_HIGH_WINS: i64 = 10;

/// 一轮的赛制（D-15）：模式已知就用模式；未知时按战绩推断——超过 5 胜或 2 负只可能是
/// 12 胜 3 负的赛制（地下竞技场 / 改版前的旧竞技场），否则按普通（普通是默认入口，B3-13）。
#[must_use]
pub fn arena_run_format(mode: Option<ArenaMode>, wins: i64, losses: i64) -> ArenaMode {
    mode.unwrap_or(
        if wins > NORMAL_ARENA_MAX_WINS || losses > NORMAL_ARENA_MAX_LOSSES {
            ArenaMode::Underground
        } else {
            ArenaMode::Normal
        },
    )
}

/// 该赛制的「高胜」门槛：普通 = 满 5 胜，地下 = 10 胜以上。
#[must_use]
pub fn arena_high_wins_threshold(format: ArenaMode) -> i64 {
    match format {
        ArenaMode::Normal => NORMAL_ARENA_MAX_WINS,
        ArenaMode::Underground => UNDERGROUND_HIGH_WINS,
    }
}

/// W-L 胶囊判色的（`ok` 下限, `err` 上限）胜场：普通满 5 胜 ok、结束且 ≤1 胜 err。
const NORMAL_RECORD_TONE: (i64, i64) = (NORMAL_ARENA_MAX_WINS, 1);
/// 地下 ≥7 胜（回本）ok、结束且 ≤3 胜 err。
const UNDERGROUND_RECORD_TONE: (i64, i64) = (7, 3);

/// 一轮 W-L 胶囊的判色（TS `src/shared/arena.ts` 的 `arenaRecordTone`，UI 规范 §5.6，D-15；
/// WASM 批 1 起随 `get-arena-runs` 行下发 `tone`）：达到赛制的「好成绩」线即 `ok`；已结束且不高于
/// 「差成绩」线即 `err`；进行中的轮次不标红；其余不上色（`None`，即 TS 的空串）。
#[must_use]
pub fn arena_record_tone(format: ArenaMode, wins: i64, done: bool) -> Option<ArenaRecordTone> {
    let (ok, err) = match format {
        ArenaMode::Normal => NORMAL_RECORD_TONE,
        ArenaMode::Underground => UNDERGROUND_RECORD_TONE,
    };
    if wins >= ok {
        Some(ArenaRecordTone::Good)
    } else if done && wins <= err {
        Some(ArenaRecordTone::Bad)
    } else {
        None
    }
}

/// 「高胜场次」列表里每一轮的名次（TS `appArena.ts` 的
/// `arenaHighWinRuns(visible).sort((a, b) => b.wins - a.wins || (b.score ?? 0) - (a.score ?? 0))`；
/// WASM 批 1 起随 `get-arena-runs` 行下发 `highWinRank`）。
///
/// 入选门槛与赛季摘要 `highWins` 是同一个 [`arena_high_wins_threshold`]（按赛制，C1-11）；排序胜场降序、
/// 同胜场套分降序（缺套分按 0），再相同保持输入顺序（JS `Array.prototype.sort` 是稳定排序）。
/// 返回与输入等长，未入选的轮次是 `None`。`runs` 应是竞技场页的列表顺序（赛季内、新的在前）。
#[must_use]
pub fn arena_high_win_ranks(runs: &[ArenaSeasonRow]) -> Vec<Option<i64>> {
    let mut picked: Vec<(usize, &ArenaSeasonRow)> = runs
        .iter()
        .enumerate()
        .filter(|(_, r)| r.wins >= arena_high_wins_threshold(r.format))
        .collect();
    picked.sort_by(|(_, a), (_, b)| {
        b.wins.cmp(&a.wins).then_with(|| {
            b.score
                .unwrap_or(0.0)
                .partial_cmp(&a.score.unwrap_or(0.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    let mut out = vec![None; runs.len()];
    for (rank, (i, _)) in (0_i64..).zip(picked) {
        out[i] = Some(rank);
    }
    out
}

/// 赛季摘要里某一种赛制的分列。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaSeasonModeRecap {
    pub games: i64,
    pub wins: i64,
    pub losses: i64,
    /// 场均胜场（只按已结束的轮次，保留一位小数）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_wins: Option<f64>,
    /// 高胜套数（门槛见 [`arena_high_wins_threshold`]）。
    pub high_wins: i64,
}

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
    /// 10 胜以上的轮次数（两种赛制合计；只有 12 胜赛制够得着）。
    pub high_wins: i64,
    /// 本窗口起点（补丁日或回退 30 天）。
    pub start_ts: i64,
    /// 普通竞技场分列；窗口内没有该赛制的轮次时缺省（D-15）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal: Option<ArenaSeasonModeRecap>,
    /// 地下竞技场分列。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underground: Option<ArenaSeasonModeRecap>,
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
    /// 赛制（[`arena_run_format`]，D-15）。
    pub format: ArenaMode,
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
/// 解析走 crate 内唯一的 [`crate::clock::parse_iso8601_ms`]（与云统计载荷时间戳同一口径，
/// 带 `±HH:MM` 偏移时按偏移换算，IR-G3-10）；云端补丁日字段实测是 `YYYY-MM-DD` 或
/// `YYYY-MM-DDTHH:MM:SS(.mmm)?Z`。
#[must_use]
pub fn arena_patch_date_ms(date: Option<&str>, now: i64) -> Option<i64> {
    let text = date?.trim();
    if text.is_empty() {
        return None;
    }
    let ts = crate::clock::parse_iso8601_ms(text)?;
    (ts > 0 && ts <= now).then_some(ts)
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
    // 每种赛制：(分列, 已结束轮数, 已结束胜场和)
    let mut per_mode: [(ArenaSeasonModeRecap, i64, i64); 2] = Default::default();
    for run in runs {
        if run.start_ts < season_start {
            continue;
        }
        games += 1;
        wins += run.wins.max(0);
        losses += run.losses.max(0);
        let slot = &mut per_mode[usize::from(run.format == ArenaMode::Underground)];
        slot.0.games += 1;
        slot.0.wins += run.wins.max(0);
        slot.0.losses += run.losses.max(0);
        if run.wins >= arena_high_wins_threshold(run.format) {
            slot.0.high_wins += 1;
        }
        if run.done {
            done += 1;
            win_sum += run.wins.max(0);
            slot.1 += 1;
            slot.2 += run.wins.max(0);
        }
        if let Some(score) = run.score.filter(|s| s.is_finite()) {
            score_sum += score;
            score_n += 1;
        }
        if run.wins >= UNDERGROUND_HIGH_WINS {
            high_wins += 1;
        }
    }
    let [normal, underground] = per_mode.map(|(mut recap, done, win_sum)| {
        recap.avg_wins = (done > 0).then(|| round1(win_sum as f64 / done as f64));
        (recap.games > 0).then_some(recap)
    });
    ArenaSeasonRecap {
        games,
        wins,
        losses,
        avg_wins: (done > 0).then(|| round1(win_sum as f64 / done as f64)),
        avg_score: (score_n > 0).then(|| round1(score_sum / score_n as f64)),
        high_wins,
        start_ts: season_start,
        normal,
        underground,
    }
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
            format: arena_run_format(None, wins, losses),
        }
    }

    /// B3-14 / D-15：普通（5 胜 2 负）与地下（12 胜 3 负）分列。旧口径把两者的场均胜场混在一起，
    /// 「10+ 胜」对普通竞技场永远是 0；普通的高胜口径是满 5 胜。
    #[test]
    fn recap_splits_normal_and_underground() {
        let mut runs = vec![
            row(100, 5, 0, true, None),
            row(110, 3, 2, true, None),
            row(120, 1, 2, true, None),
            row(130, 12, 1, true, None),
            row(140, 6, 3, true, None),
        ];
        // 模式已知时以模式为准（地下 2-3 仍是地下）
        runs.push(ArenaSeasonRow {
            format: arena_run_format(Some(ArenaMode::Underground), 2, 3),
            ..row(150, 2, 3, true, None)
        });
        let recap = arena_season_recap(&runs, 0);
        let normal = recap.normal.expect("有普通");
        assert_eq!((normal.games, normal.wins, normal.losses), (3, 9, 4));
        assert_eq!(normal.avg_wins, Some(3.0));
        assert_eq!(normal.high_wins, 1, "普通满 5 胜算高胜");
        let ug = recap.underground.expect("有地下");
        assert_eq!((ug.games, ug.wins), (3, 20));
        assert_eq!(ug.avg_wins, Some(6.7));
        assert_eq!(ug.high_wins, 1, "地下 10+ 胜");
        assert_eq!(recap.games, 6, "顶层仍是合计");
        assert_eq!(recap.high_wins, 1);
        let only_normal = arena_season_recap(&[row(100, 2, 2, true, None)], 0);
        assert!(only_normal.normal.is_some() && only_normal.underground.is_none());
    }

    /// WASM 批 1：W-L 胶囊判色与 TS `arenaRecordTone` 同一组输入逐条对拍——`src/test/rendererArena.test.ts`
    /// 「轮次 W-L 胶囊按赛制判色」的六轮（全部已结束），外加进行中不标红、TS 空串 = `None`。
    #[test]
    fn record_tone_matches_ts_arena_record_tone() {
        use hm_core::ipc::ArenaRecordTone::{Bad, Good};
        let normal = ArenaMode::Normal;
        let ug = ArenaMode::Underground;
        for (format, wins, done, want) in [
            (normal, 5, true, Some(Good)), // n-5-0
            (normal, 3, true, None),       // n-3-2：普通 3-2 不是差成绩
            (normal, 1, true, Some(Bad)),  // n-1-2
            (ug, 7, true, Some(Good)),     // u-7-3
            (ug, 3, true, Some(Bad)),      // u-3-3
            // legacy-9-3：旧宿主没给 format，按战绩推断为 12 胜赛制
            (arena_run_format(None, 9, 3), 9, true, Some(Good)),
            // 进行中的轮次不标红（TS `done && wins <= err`）
            (normal, 0, false, None),
            (ug, 3, false, None),
            (ug, 4, true, None),
            (normal, 2, true, None),
        ] {
            assert_eq!(
                arena_record_tone(format, wins, done),
                want,
                "{format:?} {wins} 胜 done={done}"
            );
        }
        assert_eq!(
            serde_json::to_value([Good, Bad]).expect("序列化"),
            serde_json::json!(["ok", "err"]),
            "线上字面量即 `.pill` 的类名"
        );
    }

    /// WASM 批 1：「高胜场次」入选与 TS `arenaHighWinRuns` 同一组输入（`src/test/rendererShared.test.ts`
    /// 「arenaHighWinRuns：按赛制门槛筛」），名次按 `appArena.ts` 的排序（胜场降序、同胜场套分降序、
    /// 缺套分按 0、再同保持原序）。
    #[test]
    fn high_win_ranks_match_ts_filter_and_sort() {
        let mk =
            |wins: i64, losses: i64, mode: Option<ArenaMode>, score: Option<f64>| ArenaSeasonRow {
                format: arena_run_format(mode, wins, losses),
                score,
                ..row(0, wins, losses, true, None)
            };
        // TS 用例的五轮：normal-5 / normal-4 / ug-10 / ug-9 / legacy-11 → 入选 normal-5、ug-10、legacy-11
        let runs = [
            mk(5, 1, Some(ArenaMode::Normal), None),
            mk(4, 2, Some(ArenaMode::Normal), None),
            mk(10, 3, Some(ArenaMode::Underground), None),
            mk(9, 3, Some(ArenaMode::Underground), None),
            mk(11, 2, None, None),
        ];
        assert_eq!(
            arena_high_win_ranks(&runs),
            vec![Some(2), None, Some(1), None, Some(0)],
            "入选同 TS；名次按胜场降序"
        );
        // 同胜场按套分降序、缺套分按 0；完全相同保持输入顺序（稳定）
        let ties = [
            mk(5, 0, Some(ArenaMode::Normal), Some(48.0)),
            mk(5, 1, Some(ArenaMode::Normal), None),
            mk(5, 2, Some(ArenaMode::Normal), Some(52.5)),
            mk(5, 0, Some(ArenaMode::Normal), Some(48.0)),
            mk(12, 1, Some(ArenaMode::Underground), Some(40.0)),
        ];
        assert_eq!(
            arena_high_win_ranks(&ties),
            vec![Some(2), Some(4), Some(1), Some(3), Some(0)]
        );
        assert!(arena_high_win_ranks(&[]).is_empty());
    }

    #[test]
    fn run_format_prefers_mode_then_record() {
        assert_eq!(
            arena_run_format(Some(ArenaMode::Normal), 9, 3),
            ArenaMode::Normal
        );
        assert_eq!(arena_run_format(None, 5, 2), ArenaMode::Normal);
        assert_eq!(arena_run_format(None, 6, 0), ArenaMode::Underground);
        assert_eq!(arena_run_format(None, 0, 3), ArenaMode::Underground);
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

    /// IR-G3-10：补丁日带非 Z 偏移时，赛季起点与云统计时间戳（`payload_source_updated_at`）
    /// 必须按同一口径解析——此前赛季这份解析器忽略偏移，`+08:00` 的补丁日晚算 8 小时，
    /// 补丁日当天窗口边界附近的轮次归属与云统计对不上。
    #[test]
    fn patch_date_honours_utc_offset_like_cloud_timestamps() {
        let now = 1_789_819_200_000; // 2026-09-19T12:00:00Z
        let midnight_utc = 1_788_220_800_000; // 2026-09-01T00:00:00Z
        for (text, expected) in [
            ("2026-09-01T00:00:00+08:00", midnight_utc - 8 * 3_600_000),
            ("2026-08-31T19:00:00-05:00", midnight_utc),
            ("2026-09-01T05:30:00.000+05:30", midnight_utc),
            ("2026-09-01T00:00:00Z", midnight_utc),
        ] {
            assert_eq!(
                arena_patch_date_ms(Some(text), now),
                Some(expected),
                "赛季补丁日 {text}"
            );
            let cloud = crate::cloud::parse::payload_source_updated_at(
                &serde_json::json!({ "lastUpdated": text }),
            );
            assert_eq!(cloud, Some(expected as f64), "云统计时间戳 {text}");
        }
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
    fn score_avg_prefers_projected_then_rank() {
        assert_eq!(
            arena_run_score_avg(&[(Some(60.0), Some(1.0)), (None, Some(50.0))]),
            Some(55.0)
        );
        assert_eq!(arena_run_score_avg(&[]), None);
        assert_eq!(arena_run_score_avg(&[(None, None)]), None);
    }
}
