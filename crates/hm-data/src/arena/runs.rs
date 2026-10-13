//! 轮次排序、对局归属与 W/L 记账（TS：`archive/electron-ts:src/main/arenaStore.ts` 里的纯函数
//! + `archive/electron-ts:src/main/arenaRuns.ts` 中与云统计无关的那部分）。
//!
//! # 对局怎么钉到轮次上（规格 D3）
//!
//! 先按时间窗双指针分组（每轮窗口 `[startTs, 下一轮 startTs)`，早于首轮的不归任何轮），
//! 再让**开局码牌表指纹**覆盖时间窗的结论：
//!
//! | 指纹命中 | 结果 |
//! | --- | --- |
//! | 唯一一轮 | 直接钉到那轮——哪怕时间窗算到了别处（应用没开着时开的新一轮） |
//! | 多轮（同一套牌打了好几轮） | 时间窗结果在候选里就用它；否则取开始时间不晚于本局、且最靠近的那轮 |
//! | 无 `deckCode` / 指纹不认识 | 原时间窗口径不变 |
//!
//! 「以前会把整批对局记进上一轮」说的就是没有这一层的旧行为。
//!
//! # W/L 按模式分账
//!
//! `arenaRunRecordFromMatches`：每局按自身 `gameType` 归到普通 / 地下各自的账
//! （`byMode`），混模式窗口不再整体丢弃。轮次已标明模式时 W/L 只取该模式
//! （普通 / 地下**不可互相回退**）；未标明时取局数多的一方，
//! 局数相同则模式未知、W/L 为两模式合计（不再归零）。
//!
//! # 不在本模块的部分
//!
//! `arenaRuns.ts` 的行构建（`buildArenaRunRows`）要 `cardsDb` / 云统计 / 每抓评分，
//! 装配在 `hm-app` 的 `Stores::build_arena_run_rows`；这里只提供它依赖的纯函数。

use hm_core::types::{ArenaMode, ArenaPick, ArenaRun, ArenaRunTally};
use indexmap::IndexMap;

/// 卡组码 → 牌表指纹（TS `deckListFingerprint`，实现在 `hm_core::deckstring`）。
///
/// 取 `None` 表示「这串码解不出牌表」，归属退回纯时间窗。
pub type DeckFingerprintFn<'a> = &'a dyn Fn(&str) -> Option<String>;

/// `gameType` → 竞技场模式（TS `arenaModeFromGameType`）。
#[must_use]
pub fn arena_mode_from_game_type(game_type: Option<&str>) -> Option<ArenaMode> {
    use hm_core::game_type::GameType;
    match GameType::of(game_type)? {
        GameType::UndergroundArena => Some(ArenaMode::Underground),
        GameType::Arena => Some(ArenaMode::Normal),
        _ => None,
    }
}

/// 是否竞技场对局（TS `isArenaMatchGameType`）。
#[must_use]
pub fn is_arena_match_game_type(game_type: Option<&str>) -> bool {
    arena_mode_from_game_type(game_type).is_some()
}

/// run 数组可能是「当前项置尾」的操作顺序；统计窗口必须按真实开始时间算
/// （TS `sortArenaRunsChronologically`）。
///
/// 同 `startTs` 时按 id 码点序稳定定序（TS `compareKey`）。
#[must_use]
pub fn sort_arena_runs_chronologically(runs: &[ArenaRun]) -> Vec<ArenaRun> {
    let mut out = runs.to_vec();
    out.sort_by(|a, b| a.start_ts.cmp(&b.start_ts).then_with(|| a.id.cmp(&b.id)));
    out
}

/// 下一轮的开始时间；没有下一轮则是「正无穷」（TS `arenaRunNextStartTs`）。
#[must_use]
pub fn arena_run_next_start_ts(next: Option<&ArenaRun>) -> i64 {
    next.map_or(i64::MAX, |r| r.start_ts)
}

/// 倒序副本；不改动入参（TS `arenaRunsNewestFirst`）。
#[must_use]
pub fn arena_runs_newest_first<T: Clone>(rows: &[T]) -> Vec<T> {
    let mut out = rows.to_vec();
    out.reverse();
    out
}

/// 一轮的 W/L 记账（TS `ArenaRunRecord`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ArenaRunRecord {
    /// 计入的胜场（已按 `observed_mode` 取该模式）。
    pub wins: i64,
    /// 计入的负场。
    pub losses: i64,
    /// 判定出的模式；两模式局数相同且轮次未标明时为 `None`。
    pub observed_mode: Option<ArenaMode>,
    /// 普通模式分账。
    pub normal: (i64, i64),
    /// 地下模式分账。
    pub underground: (i64, i64),
}

/// 一局的最小形状（只要 W/L 记账用得到的字段）。
#[derive(Debug, Clone, Copy)]
pub struct ArenaMatchRef<'a> {
    /// 对局时刻。
    pub ts: i64,
    /// 模式。
    pub game_type: Option<&'a str>,
    /// 结果。
    pub result: &'a str,
    /// 开局卡组码。
    pub deck_code: Option<&'a str>,
}

/// 把一轮时间窗内的竞技场对局记账（TS `arenaRunRecordFromMatches`）。
#[must_use]
pub fn arena_run_record_from_matches(
    stored_mode: Option<ArenaMode>,
    window_matches: &[ArenaMatchRef<'_>],
) -> ArenaRunRecord {
    let mut normal = (0i64, 0i64);
    let mut underground = (0i64, 0i64);
    for m in window_matches {
        let Some(mode) = arena_mode_from_game_type(m.game_type) else {
            continue;
        };
        let bucket = match mode {
            ArenaMode::Normal => &mut normal,
            ArenaMode::Underground => &mut underground,
        };
        match m.result {
            "WON" => bucket.0 += 1,
            "LOST" => bucket.1 += 1,
            _ => {}
        }
    }
    arena_run_record_from_split(stored_mode, normal, underground)
}

/// 由两模式分账推出本轮的 W/L 与判定模式（[`arena_run_record_from_matches`] 的后半段；
/// 固化快照 [`ArenaRunTally`] 取数时同一口径，IR2-I-05）。
#[must_use]
pub fn arena_run_record_from_split(
    stored_mode: Option<ArenaMode>,
    normal: (i64, i64),
    underground: (i64, i64),
) -> ArenaRunRecord {
    let games = |b: (i64, i64)| b.0 + b.1;
    let mut observed_mode = stored_mode;
    if observed_mode.is_none() {
        let n = games(normal);
        let u = games(underground);
        if n > u {
            observed_mode = Some(ArenaMode::Normal);
        } else if u > n {
            observed_mode = Some(ArenaMode::Underground);
        }
    }
    match observed_mode {
        Some(mode) => {
            let bucket = match mode {
                ArenaMode::Normal => normal,
                ArenaMode::Underground => underground,
            };
            ArenaRunRecord {
                wins: bucket.0,
                losses: bucket.1,
                observed_mode: Some(mode),
                normal,
                underground,
            }
        }
        None => ArenaRunRecord {
            wins: normal.0 + underground.0,
            losses: normal.1 + underground.1,
            observed_mode: None,
            normal,
            underground,
        },
    }
}

/// 一份记账里两模式合计的局数（胜 + 负）。
fn record_games(record: &ArenaRunRecord) -> i64 {
    record.normal.0 + record.normal.1 + record.underground.0 + record.underground.1
}

/// 固化快照里两模式合计的局数（胜 + 负）。
fn tally_games(tally: &ArenaRunTally) -> i64 {
    tally.normal_wins + tally.normal_losses + tally.underground_wins + tally.underground_losses
}

/// 记账 → 固化快照（只存分账，IR2-I-05）。
#[must_use]
pub fn arena_run_tally_of(record: &ArenaRunRecord) -> ArenaRunTally {
    ArenaRunTally {
        normal_wins: record.normal.0,
        normal_losses: record.normal.1,
        underground_wins: record.underground.0,
        underground_losses: record.underground.1,
    }
}

/// 这一轮的固化快照该不该换成这次现算的记账（IR2-I-05）：返回要写入的新快照，`None` = 不动。
///
/// - 现算 0 局不写（还没打，或早已滚出活动集）；
/// - **只增不减**：现算局数少于已固化的（活动集滚动归档，局面滚出统计窗口）不覆盖——这正是固化的意义；
///   清除战绩改走 `clear_run_tallies` 显式清零（IR2-I-05 裁决：清零随撤销一并恢复），不属于这里的「不覆盖」分支；
/// - 局数不少、分账不同（新打了一局 / 同局数的结果更正）才写。
#[must_use]
pub fn arena_run_tally_update(
    stored: Option<&ArenaRunTally>,
    computed: &ArenaRunRecord,
) -> Option<ArenaRunTally> {
    let games = record_games(computed);
    if games == 0 {
        return None;
    }
    let next = arena_run_tally_of(computed);
    match stored {
        Some(prev) if tally_games(prev) > games || *prev == next => None,
        _ => Some(next),
    }
}

/// 取数口径（IR2-I-05）：活动集现算的记账与固化快照取局数多的一份——竞技场轮次保留 500 轮，
/// 活动集只留最近 2000 局（各模式合计），较早轮次的对局滚进归档后现算会变少甚至 0-0；
/// 固化快照按**当前**轮次模式重算（界面改过模式照样生效）。旧存档没有快照时就是现算。
#[must_use]
pub fn arena_run_record_with_tally(
    stored_mode: Option<ArenaMode>,
    computed: ArenaRunRecord,
    tally: Option<&ArenaRunTally>,
) -> ArenaRunRecord {
    match tally {
        Some(t) if tally_games(t) > record_games(&computed) => arena_run_record_from_split(
            stored_mode,
            (t.normal_wins, t.normal_losses),
            (t.underground_wins, t.underground_losses),
        ),
        _ => computed,
    }
}

/// 把竞技场战绩按轮次分组（TS `groupArenaMatchesByRun`）。
///
/// `runs` 必须已按 `startTs` 升序（[`sort_arena_runs_chronologically`]）。
/// `fingerprint_of` 缺省时退回纯时间窗。返回与 `runs` 等长的分组，
/// 每组内部按 ts 升序（与输入排序一致）。
#[must_use]
pub fn group_arena_matches_by_run<'a>(
    runs: &[ArenaRun],
    matches: &[ArenaMatchRef<'a>],
    fingerprint_of: Option<DeckFingerprintFn<'_>>,
) -> Vec<Vec<ArenaMatchRef<'a>>> {
    let mut sorted: Vec<ArenaMatchRef<'a>> = matches.to_vec();
    sorted.sort_by_key(|m| m.ts);
    let mut out: Vec<Vec<ArenaMatchRef<'a>>> = runs.iter().map(|_| Vec::new()).collect();
    let mut by_window: Vec<Option<usize>> = vec![None; sorted.len()];
    let mut j = 0usize;
    for i in 0..runs.len() {
        let start = runs[i].start_ts;
        let end = arena_run_next_start_ts(runs.get(i + 1));
        while j < sorted.len() && sorted[j].ts < start {
            j += 1;
        }
        while j < sorted.len() && sorted[j].ts < end {
            by_window[j] = Some(i);
            j += 1;
        }
    }
    let by_fp = arena_run_deck_fingerprints(runs, fingerprint_of);
    for (k, m) in sorted.iter().enumerate() {
        if let Some(target) = resolve_arena_run_index(m, by_window[k], &by_fp, runs, fingerprint_of)
        {
            out[target].push(*m);
        }
    }
    out
}

/// 单局归哪一轮：与 [`group_arena_matches_by_run`] 同一口径（开局码指纹优先、时间窗兜底，规格 D3）。
///
/// `runs` 须已按开始时间排好（[`sort_arena_runs_chronologically`]）；返回下标。对局回写轮次模式用它
/// （缺陷 #2 附记 / §4.6）：只按时间窗时，W/L 按指纹归到新一轮的那一局，模式却写到时间窗算出的别的轮次。
#[must_use]
pub fn arena_run_index_for_match(
    runs: &[ArenaRun],
    m: &ArenaMatchRef<'_>,
    fingerprint_of: Option<DeckFingerprintFn<'_>>,
) -> Option<usize> {
    // 时间窗 `[startTs, 下一轮 startTs)`：最后一个不晚于本局开始的轮次（同开始时刻取后者，与分组一致）
    let window = runs.iter().rposition(|r| r.start_ts <= m.ts);
    let by_fp = arena_run_deck_fingerprints(runs, fingerprint_of);
    resolve_arena_run_index(m, window, &by_fp, runs, fingerprint_of)
}

/// 牌表指纹 → 用过该牌表的轮次下标（TS `arenaRunDeckFingerprints`，规格 D3）。
fn arena_run_deck_fingerprints(
    runs: &[ArenaRun],
    fingerprint_of: Option<DeckFingerprintFn<'_>>,
) -> IndexMap<String, Vec<usize>> {
    let mut by_fp: IndexMap<String, Vec<usize>> = IndexMap::new();
    let Some(fingerprint_of) = fingerprint_of else {
        return by_fp;
    };
    for (i, run) in runs.iter().enumerate() {
        for code in run.deck_codes.as_deref().unwrap_or_default() {
            let Some(fp) = fingerprint_of(code) else {
                continue;
            };
            let slot = by_fp.entry(fp).or_default();
            if !slot.contains(&i) {
                slot.push(i);
            }
        }
    }
    by_fp
}

/// 单局归属：开局码指纹优先，时间窗兜底（TS `resolveArenaRunIndex`，规格 D3）。
fn resolve_arena_run_index(
    m: &ArenaMatchRef<'_>,
    window_index: Option<usize>,
    by_fp: &IndexMap<String, Vec<usize>>,
    runs: &[ArenaRun],
    fingerprint_of: Option<DeckFingerprintFn<'_>>,
) -> Option<usize> {
    let Some(fingerprint_of) = fingerprint_of else {
        return window_index;
    };
    let Some(code) = m.deck_code.filter(|c| !c.is_empty()) else {
        return window_index;
    };
    let candidates = fingerprint_of(code).and_then(|fp| by_fp.get(&fp));
    let Some(candidates) = candidates.filter(|c| !c.is_empty()) else {
        return window_index;
    };
    if candidates.len() == 1 {
        return Some(candidates[0]);
    }
    if let Some(window) = window_index.filter(|w| candidates.contains(w)) {
        return Some(window);
    }
    let mut best: Option<usize> = None;
    for &index in candidates {
        if runs[index].start_ts > m.ts {
            continue;
        }
        if best.is_none_or(|b| runs[index].start_ts > runs[b].start_ts) {
            best = Some(index);
        }
    }
    best.or_else(|| candidates.first().copied())
}

/// 展示 / 打分行（TS `arenaRunPickRows`）。
///
/// 有权威 `deck` 时以 deck 为准（Firestone DeckList），名称尽量从 picks 回填；
/// 无 deck 时才退回 `Client chooses` 流水。
#[must_use]
pub fn arena_run_pick_rows(
    picks: &[ArenaPick],
    deck: Option<&[hm_core::types::ArenaDeckEntry]>,
) -> Vec<ArenaPick> {
    let deck = deck.unwrap_or_default();
    let deck_sum: i64 = deck.iter().map(|d| d.count.max(0)).sum();
    if deck_sum > 0 {
        let mut name_by_id: IndexMap<&str, &str> = IndexMap::new();
        for p in picks {
            if !p.card_id.is_empty() && !p.name.is_empty() {
                name_by_id.entry(p.card_id.as_str()).or_insert(&p.name);
            }
        }
        let mut out = Vec::new();
        for d in deck {
            let name = name_by_id.get(d.card_id.as_str()).copied().unwrap_or("");
            for _ in 0..d.count.max(0) {
                out.push(ArenaPick {
                    card_id: d.card_id.clone(),
                    name: name.to_string(),
                });
            }
        }
        return out;
    }
    picks.to_vec()
}

/// 展示名优先级：日志名 → 卡库名 → cardId（TS `arenaPickDisplayName`）。
#[must_use]
pub fn arena_pick_display_name(name_hint: &str, card_name: Option<&str>, card_id: &str) -> String {
    if !name_hint.is_empty() {
        return name_hint.to_string();
    }
    match card_name.filter(|n| !n.is_empty()) {
        Some(n) => n.to_string(),
        None => card_id.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_core::types::ArenaRun;

    fn run(id: &str, start_ts: i64, codes: &[&str]) -> ArenaRun {
        ArenaRun {
            id: id.to_string(),
            start_ts,
            deck_codes: (!codes.is_empty())
                .then(|| codes.iter().map(|c| (*c).to_string()).collect()),
            ..ArenaRun::default()
        }
    }

    fn m<'a>(
        ts: i64,
        game_type: &'a str,
        result: &'a str,
        code: Option<&'a str>,
    ) -> ArenaMatchRef<'a> {
        ArenaMatchRef {
            ts,
            game_type: Some(game_type),
            result,
            deck_code: code,
        }
    }

    #[test]
    fn chronological_sort_is_stable_on_ties() {
        let runs = vec![run("b", 10, &[]), run("a", 10, &[]), run("c", 5, &[])];
        let sorted = sort_arena_runs_chronologically(&runs);
        assert_eq!(
            sorted.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            vec!["c", "a", "b"]
        );
    }

    #[test]
    fn time_windows_exclude_matches_before_the_first_run() {
        let runs = vec![run("r0", 100, &[]), run("r1", 200, &[])];
        let matches = vec![
            m(50, "GT_ARENA", "WON", None),
            m(150, "GT_ARENA", "WON", None),
            m(250, "GT_ARENA", "LOST", None),
        ];
        let grouped = group_arena_matches_by_run(&runs, &matches, None);
        assert_eq!(grouped[0].len(), 1);
        assert_eq!(grouped[1].len(), 1);
        assert_eq!(grouped[0][0].ts, 150);
    }

    #[test]
    fn fingerprint_beats_the_time_window() {
        let runs = vec![run("r0", 100, &["AAA"]), run("r1", 200, &[])];
        // 这一局时间上落在 r1，但开局码指纹唯一命中 r0
        let matches = vec![m(250, "GT_ARENA", "WON", Some("AAA"))];
        let fp = |code: &str| Some(format!("fp:{code}"));
        let grouped = group_arena_matches_by_run(&runs, &matches, Some(&fp));
        assert_eq!(grouped[0].len(), 1, "指纹唯一命中应直接钉到那一轮");
        assert!(grouped[1].is_empty());
    }

    /// 缺陷 #2 附记 / §4.6：单局归轮（回写模式用）与分组逐局同口径——指纹优先、时间窗兜底、早于首轮不归。
    #[test]
    fn single_match_lookup_agrees_with_grouping() {
        let runs = vec![
            run("r0", 100, &["AAA"]),
            run("r1", 200, &[]),
            run("r2", 200, &[]),
        ];
        let fp = |code: &str| Some(format!("fp:{code}"));
        let cases = [
            m(50, "GT_ARENA", "WON", None),
            m(150, "GT_ARENA", "WON", None),
            m(250, "GT_ARENA", "WON", None),
            m(250, "GT_ARENA", "WON", Some("AAA")),
            m(250, "GT_ARENA", "WON", Some("BBB")),
        ];
        for case in &cases {
            let grouped = group_arena_matches_by_run(&runs, std::slice::from_ref(case), Some(&fp));
            let expected = grouped.iter().position(|g| !g.is_empty());
            assert_eq!(
                arena_run_index_for_match(&runs, case, Some(&fp)),
                expected,
                "ts {} / {:?}",
                case.ts,
                case.deck_code
            );
        }
        assert_eq!(
            arena_run_index_for_match(&runs, &cases[3], Some(&fp)),
            Some(0),
            "时间窗落在后面的轮次，开局码指纹唯一命中 r0"
        );
        assert_eq!(arena_run_index_for_match(&runs, &cases[0], Some(&fp)), None);
    }

    #[test]
    fn ambiguous_fingerprint_prefers_the_window_then_the_nearest_earlier_run() {
        let runs = vec![run("r0", 100, &["AAA"]), run("r1", 200, &["AAA"])];
        let fp = |code: &str| Some(format!("fp:{code}"));
        // 时间窗落在 r1 且 r1 在候选里 → 用时间窗
        let grouped =
            group_arena_matches_by_run(&runs, &[m(250, "GT_ARENA", "WON", Some("AAA"))], Some(&fp));
        assert_eq!(grouped[1].len(), 1);
        // 时间窗不在候选里（早于首轮）→ 取开始时间不晚于本局、最靠近的那轮
        let runs2 = vec![run("r0", 100, &["AAA"]), run("r1", 900, &["AAA"])];
        let grouped = group_arena_matches_by_run(
            &runs2,
            &[m(500, "GT_ARENA", "WON", Some("AAA"))],
            Some(&fp),
        );
        assert_eq!(grouped[0].len(), 1);
    }

    #[test]
    fn mixed_mode_window_splits_by_game_type() {
        let matches = vec![
            m(1, "GT_ARENA", "WON", None),
            m(2, "GT_ARENA", "LOST", None),
            m(3, "GT_UNDERGROUND_ARENA", "WON", None),
        ];
        // 未标明模式：普通 2 局 > 地下 1 局 → observedMode = normal
        let rec = arena_run_record_from_matches(None, &matches);
        assert_eq!(rec.observed_mode, Some(ArenaMode::Normal));
        assert_eq!((rec.wins, rec.losses), (1, 1));
        assert_eq!(rec.underground, (1, 0), "分账仍保留");
        // 已标明地下：只取地下，绝不回退到普通
        let rec = arena_run_record_from_matches(Some(ArenaMode::Underground), &matches);
        assert_eq!((rec.wins, rec.losses), (1, 0));
    }

    #[test]
    fn tied_mode_counts_fall_back_to_the_sum() {
        let matches = vec![
            m(1, "GT_ARENA", "WON", None),
            m(2, "GT_UNDERGROUND_ARENA", "LOST", None),
        ];
        let rec = arena_run_record_from_matches(None, &matches);
        assert_eq!(rec.observed_mode, None);
        assert_eq!((rec.wins, rec.losses), (1, 1), "局数相同时合计而非归零");
    }

    #[test]
    fn pick_rows_expand_the_authoritative_deck() {
        let picks = vec![ArenaPick {
            card_id: "A".into(),
            name: "火球术".into(),
        }];
        let deck = vec![
            hm_core::types::ArenaDeckEntry {
                card_id: "A".into(),
                count: 2,
            },
            hm_core::types::ArenaDeckEntry {
                card_id: "B".into(),
                count: 1,
            },
        ];
        let rows = arena_run_pick_rows(&picks, Some(&deck));
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].name, "火球术", "名称从 picks 回填");
        assert_eq!(rows[2].name, "", "没见过的牌名留空");
        // 无 deck 时退回流水
        assert_eq!(arena_run_pick_rows(&picks, None).len(), 1);
    }

    /// IR2-I-05：固化快照只增不减；现算少于快照（对局滚进归档）时取快照，并按当前轮次模式重算。
    #[test]
    fn tally_keeps_the_record_after_matches_roll_out_of_the_active_set() {
        let full = [
            m(10, "GT_UNDERGROUND_ARENA", "WON", None),
            m(20, "GT_UNDERGROUND_ARENA", "WON", None),
            m(30, "GT_UNDERGROUND_ARENA", "LOST", None),
        ];
        let record = arena_run_record_from_matches(None, &full);
        assert_eq!((record.wins, record.losses), (2, 1));
        let tally = arena_run_tally_update(None, &record).expect("首次落库即固化");
        assert_eq!(
            tally,
            ArenaRunTally {
                normal_wins: 0,
                normal_losses: 0,
                underground_wins: 2,
                underground_losses: 1,
            }
        );
        assert_eq!(
            arena_run_tally_update(Some(&tally), &record),
            None,
            "没变不写"
        );
        // 前两局滚进归档：现算只剩 0-1，不覆盖快照
        let partial = arena_run_record_from_matches(None, &full[2..]);
        assert_eq!(
            arena_run_tally_update(Some(&tally), &partial),
            None,
            "只增不减"
        );
        let shown = arena_run_record_with_tally(None, partial, Some(&tally));
        assert_eq!((shown.wins, shown.losses), (2, 1), "取数以快照为准");
        assert_eq!(
            shown.observed_mode,
            Some(ArenaMode::Underground),
            "赛制不被重判为普通"
        );
        // 全部滚出：现算 0-0、模式未知 —— 修前的现象
        let gone = arena_run_record_from_matches(None, &[]);
        assert_eq!((gone.wins, gone.losses, gone.observed_mode), (0, 0, None));
        assert_eq!(
            arena_run_tally_update(Some(&tally), &gone),
            None,
            "0 局不写"
        );
        let shown = arena_run_record_with_tally(None, gone, Some(&tally));
        assert_eq!((shown.wins, shown.losses), (2, 1));
        assert_eq!(shown.observed_mode, Some(ArenaMode::Underground));
        // 界面把轮次改成普通：快照按当前模式重算（普通账 0-0，不互相回退）
        let as_normal = arena_run_record_with_tally(Some(ArenaMode::Normal), gone, Some(&tally));
        assert_eq!((as_normal.wins, as_normal.losses), (0, 0));
        // 又打了一局：现算多于快照，照常写新快照、以现算为准
        let mut more = full.to_vec();
        more.push(m(40, "GT_UNDERGROUND_ARENA", "WON", None));
        let grown = arena_run_record_from_matches(None, &more);
        let next = arena_run_tally_update(Some(&tally), &grown).expect("局数变多要更新");
        assert_eq!(next.underground_wins, 3);
        let shown = arena_run_record_with_tally(None, grown, Some(&next));
        assert_eq!((shown.wins, shown.losses), (3, 1));
        // 旧存档没有快照：就是现算
        assert_eq!(arena_run_record_with_tally(None, partial, None), partial);
    }
}
