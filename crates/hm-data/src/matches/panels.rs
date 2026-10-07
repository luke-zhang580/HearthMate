//! 战绩页各卡片的展示投影（WASM 批 2 补缺，r10-gaps-a；台账 `ir2/raw/C.md` §4.3「前端不重算宿主口径」）。
//!
//! 批 2 的 hm-ui 战绩页（w2-ui-matches-a / -b）有一批数值暂按 TS 公式在前端现算，缺字段清单见两包报告。
//! 这里按同一口径算好，类型在 `hm_contract::match_views` 与既有契约结构体的末尾字段：
//!
//! | TS | Rust | 挂到 |
//! | --- | --- | --- |
//! | `appMatches/charts.ts` `renderMatchCharts` 四宫格段（`renderBarSummary` / `appendBarRow` / `durationOrdered`） | [`match_bar_rows`] | `MatchSummary.barRows` |
//! | `appMatches/charts.ts` `renderBgStats` 总览 / 名次墙 / 英雄表 + `bgInsights.ts` `renderBgDuoOverview` / `renderDuoHeroes` | [`match_bg_stats`] | `MatchSummary.bgStats` |
//! | `appMatches/mulligan.ts` `renderGroupLine` / `renderGroupTable` 的 `pctOrNull` | [`attach_mulligan_rates`] | `MulliganGroupStat` / `MulliganCardStat` 的 `*Rate` / `*Wr` |
//! | `appMatches/archiveOverview.ts` `renderArchiveOverview` 的总胜率与按月条 | [`attach_archive_views`] | `ArchiveSummaryReply.rate` / `nonBgWl` / `monthRows` |
//!
//! 与 [`super::view`] 同一约定：摘要本体（存储层缓存、`fixtures/golden/matches`）不带这些字段，`get-match-summary`
//! 回包经 [`super::view::attach_summary_views`] 附上；归档概览由 hm-app 的 `get-archive-summary` 调
//! [`attach_archive_views`] 附上。

use hm_core::ipc::ArchiveSummaryReply;
use hm_core::match_views::{
    MatchBarRowsVM, MatchBgBucketStatsVM, MatchBgHeroRowVM, MatchBgStatsVM,
};
use hm_core::types::{
    MatchSummary, MatchSummaryBg, MatchSummaryBgHero, MatchSummaryBucket, MulliganSummary,
    WlBarRowVM,
};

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

/// 场均名次（`placeSum / placeN`）；没有名次时 `None`（界面写「—」）。
fn avg_place(place_sum: i64, place_n: i64) -> Option<f64> {
    if place_n > 0 {
        Some(place_sum as f64 / place_n as f64)
    } else {
        None
    }
}

/// 一个百分比格（TS `bgInsights.ts` 的 `pctText(num, den)`：`den > 0` 且分子有值才出数）。
fn pct_of(part: Option<i64>, whole: i64) -> Option<i64> {
    part.and_then(|part| pct(part, whole))
}

/// 名次墙（TS `renderBgStats` / `renderBgDuoOverview`）：档数须是 `slots`（单人 8 / Duo 4），负数记 0；档数不对或
/// 全为 0 时为空（不画）。Duo 墙 TS 不夹负数，界面柱高本就按 `max(0, n)` 画，结果相同。
fn place_wall(places: Option<&[i64]>, slots: usize) -> Vec<i64> {
    let wall: Vec<i64> = places
        .filter(|p| p.len() == slots)
        .map(|p| p.iter().map(|n| (*n).max(0)).collect())
        .unwrap_or_default();
    if wall.iter().any(|n| *n > 0) {
        wall
    } else {
        Vec::new()
    }
}

/// 英雄表一行：`top` 是前四（单人）或前二（Duo，英雄缺前二计数时 `None`）的场次。
fn bg_hero_row(card_id: &str, hero: &MatchSummaryBgHero, top: Option<i64>) -> MatchBgHeroRowVM {
    MatchBgHeroRowVM {
        card_id: card_id.to_string(),
        name: hero.name.clone(),
        games: hero.games,
        avg: avg_place(hero.place_sum, hero.place_n),
        top_rate: pct_of(top, hero.place_n),
        top1_rate: pct_of(Some(hero.top1), hero.place_n),
    }
}

/// 战棋统计卡的一桶（TS `renderBgStats` 单人段 / `renderBgDuoOverview`）：`duo` 时前二率读 `top2`（Duo 以前二为胜，
/// B3-11 / IR-B-06）、名次墙 4 档，否则前四率读 `top4`、名次墙 8 档。英雄按局数降序（JS 稳定排序：同局数保持
/// 摘要顺序）。
fn bg_bucket_stats(bucket: &MatchSummaryBg, duo: bool) -> MatchBgBucketStatsVM {
    let n = bucket.place_n;
    let top = if duo { bucket.top2 } else { Some(bucket.top4) };
    let mut heroes: Vec<(&String, &MatchSummaryBgHero)> = bucket.heroes.iter().collect();
    heroes.sort_by_key(|(_, hero)| std::cmp::Reverse(hero.games));
    MatchBgBucketStatsVM {
        games: bucket.games,
        place_n: n,
        avg: avg_place(bucket.place_sum, n),
        top_rate: pct_of(top, n),
        top1_rate: pct_of(Some(bucket.top1), n),
        wall: place_wall(bucket.places.as_deref(), if duo { 4 } else { 8 }),
        heroes: heroes
            .into_iter()
            .map(|(card_id, hero)| {
                let top = if duo { hero.top2 } else { Some(hero.top4) };
                bg_hero_row(card_id, hero, top)
            })
            .collect(),
    }
}

/// 战棋统计卡（TS `renderBgStats` + `renderBgDuoOverview` / `renderDuoHeroes`，摘要为唯一口径 IR2-A-01）：单人桶
/// 有局时给 `solo`、Duo 桶有局时给 `duo`；只打 Duo 时单人总览与英雄表整块收起（IR2-E-23 / IR-B-06-r1）。
/// MMR 曲线另见 `bgRatingSeries`（[`super::view`]）。
pub(super) fn match_bg_stats(summary: &MatchSummary) -> MatchBgStatsVM {
    MatchBgStatsVM {
        solo: (summary.bg.games > 0).then(|| bg_bucket_stats(&summary.bg, false)),
        duo: summary
            .bg_duo
            .as_ref()
            .filter(|duo| duo.games > 0)
            .map(|duo| bg_bucket_stats(duo, true)),
    }
}

/// 留牌统计的百分比（TS `appMatches/mulligan.ts`：组摘要行 `renderGroupLine` 的胜率 / 与建议一致率，逐张表
/// `renderGroupTable` 的留牌率 / 留下时胜率 / 换掉时胜率 / 与建议一致率；口径 `pctOrNull`：分母为 0 时缺省，
/// 界面写「—」）。计数本身仍随摘要（`hm_data::matches::insights::mulligan_summary`），这里只在回包上补百分比。
pub(super) fn attach_mulligan_rates(summary: &mut MulliganSummary) {
    for group in &mut summary.groups {
        group.win_rate = pct(group.wins, group.decided);
        group.advice_rate = pct(group.advice_agree, group.advice_n);
        for card in &mut group.cards {
            card.keep_rate = pct(card.kept, card.offered);
            card.kept_wr = pct(card.kept_wins, card.kept_decided);
            card.replaced_wr = pct(card.replaced_wins, card.replaced_decided);
            card.advice_rate = pct(card.advice_agree, card.advice_n);
        }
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

    fn hero(
        name: &str,
        games: i64,
        place_n: i64,
        place_sum: i64,
        top4: i64,
        top1: i64,
    ) -> MatchSummaryBgHero {
        MatchSummaryBgHero {
            name: name.to_string(),
            games,
            place_n,
            place_sum,
            top4,
            top1,
            top2: None,
        }
    }

    /// `rendererBgSplit.test.ts`「IR-H2-04：只有战棋局」：单人 3 局 / 场均 3.3 / 前四 67% / 第一 33%；名次墙 8 档；
    /// 英雄按局数降序、无名次的写「—」（hm-ui `bg_stats` 原用例平移）。
    #[test]
    fn bg_stats_solo_bucket_matches_ts() {
        let summary = MatchSummary {
            bg: MatchSummaryBg {
                games: 3,
                place_n: 3,
                place_sum: 10,
                top4: 2,
                top1: 1,
                places: Some(vec![1, 0, 1, 0, 1, 0, 0, 0]),
                heroes: IndexMap::from([
                    ("A".to_string(), hero("甲", 1, 1, 1, 1, 1)),
                    ("B".to_string(), hero("乙", 2, 0, 0, 0, 0)),
                ]),
                top2: None,
            },
            ..MatchSummary::default()
        };
        let stats = match_bg_stats(&summary);
        assert!(stats.duo.is_none(), "没有 Duo 局");
        let solo = stats.solo.expect("有单人局");
        assert_eq!((solo.games, solo.place_n), (3, 3));
        assert_eq!(solo.avg, Some(10.0 / 3.0), "界面写 3.3");
        assert_eq!((solo.top_rate, solo.top1_rate), (Some(67), Some(33)));
        assert_eq!(solo.wall, [1, 0, 1, 0, 1, 0, 0, 0]);
        let heroes: Vec<(&str, &str, Option<i64>)> = solo
            .heroes
            .iter()
            .map(|h| (h.card_id.as_str(), h.name.as_str(), h.top_rate))
            .collect();
        assert_eq!(
            heroes,
            [("B", "乙", None), ("A", "甲", Some(100))],
            "按局数降序；无名次不出数"
        );
        assert_eq!(solo.heroes[0].avg, None);

        // 名次墙：档数不对 / 全 0 不画；负数记 0
        assert!(place_wall(Some([1, 2, 3].as_slice()), 8).is_empty());
        assert!(place_wall(Some([0; 8].as_slice()), 8).is_empty());
        assert_eq!(place_wall(Some([-1, 2, 0, 0].as_slice()), 4), [0, 2, 0, 0]);
        assert!(place_wall(None, 4).is_empty());
    }

    /// `rendererDuoBuckets.test.ts`「IR-B-06：只打 Duo」/「IR-B-06-r1」：单人 0 局时单人桶缺省（总览与英雄表收起），
    /// Duo 桶用前二率（4 局 / 2.3 / 75% / 25%）、名次墙 4 档；Duo 英雄缺前二计数时前二率缺省。
    #[test]
    fn bg_stats_duo_only_uses_top2() {
        let mut duo_hero = hero("丁", 4, 4, 9, 4, 1);
        duo_hero.top2 = Some(3);
        let summary = MatchSummary {
            bg_duo: Some(MatchSummaryBg {
                games: 4,
                place_n: 4,
                place_sum: 9,
                top4: 4,
                top1: 1,
                top2: Some(3),
                places: Some(vec![1, 2, 1, 0]),
                heroes: IndexMap::from([
                    ("D".to_string(), duo_hero),
                    ("E".to_string(), hero("戊", 1, 1, 2, 1, 0)),
                ]),
            }),
            ..MatchSummary::default()
        };
        let stats = match_bg_stats(&summary);
        assert!(stats.solo.is_none(), "IR-B-06-r1：单人 0 局整块收起");
        let duo = stats.duo.expect("有 Duo 局");
        assert_eq!(duo.avg, Some(2.25), "界面写 2.3");
        assert_eq!((duo.top_rate, duo.top1_rate), (Some(75), Some(25)));
        assert_eq!(duo.wall, [1, 2, 1, 0]);
        assert_eq!(duo.heroes[0].top_rate, Some(75));
        assert_eq!(duo.heroes[1].top_rate, None, "Duo 英雄缺前二计数：写「—」");

        let none = match_bg_stats(&MatchSummary::default());
        assert!(
            none.solo.is_none() && none.duo.is_none(),
            "两桶都没有局：整卡收起"
        );
    }

    /// `rendererMulligan.test.ts`「留牌统计卡：分组下拉 + 逐张列…」的 SUMMARY：火球术 12 次起手、留 9、留下 7/11、
    /// 换掉 1/3、建议一致 8/10 → 75% / 64% / 33% / 80%；全部对手组 8/13 胜、建议 15/20 → 62% / 75%；猎人组没有
    /// 建议 → 缺省（界面「—」与「没有可对比的云端建议」）。
    #[test]
    fn mulligan_rates_match_ts_stats_card() {
        use hm_core::types::{MulliganCardStat, MulliganGroupStat};
        let card =
            |offered, kept, kept_wins, kept_decided, advice_n, advice_agree| MulliganCardStat {
                card_id: "CS2_029".to_string(),
                name: "火球术".to_string(),
                offered,
                kept,
                kept_wins,
                kept_decided,
                replaced_wins: 1,
                replaced_decided: 3,
                advice_n,
                advice_agree,
                ..MulliganCardStat::default()
            };
        let mut summary = MulliganSummary {
            games: 14,
            min_sample: 10,
            groups: vec![
                MulliganGroupStat {
                    deck_key: "fpA".to_string(),
                    games: 14,
                    wins: 8,
                    decided: 13,
                    advice_n: 20,
                    advice_agree: 15,
                    cards: vec![card(12, 9, 7, 11, 10, 8)],
                    ..MulliganGroupStat::default()
                },
                MulliganGroupStat {
                    deck_key: "fpA".to_string(),
                    opp_class: Some("HUNTER".to_string()),
                    games: 3,
                    wins: 1,
                    decided: 3,
                    cards: vec![card(3, 3, 1, 3, 0, 0)],
                    ..MulliganGroupStat::default()
                },
            ],
        };
        attach_mulligan_rates(&mut summary);
        let all = &summary.groups[0];
        assert_eq!((all.win_rate, all.advice_rate), (Some(62), Some(75)));
        let fireball = &all.cards[0];
        assert_eq!(
            (
                fireball.keep_rate,
                fireball.kept_wr,
                fireball.replaced_wr,
                fireball.advice_rate
            ),
            (Some(75), Some(64), Some(33), Some(80))
        );
        let hunter = &summary.groups[1];
        assert_eq!((hunter.win_rate, hunter.advice_rate), (Some(33), None));
        assert_eq!(hunter.cards[0].advice_rate, None, "没有建议写「—」");
        assert_eq!(hunter.cards[0].keep_rate, Some(100));

        let mut empty = MulliganSummary {
            groups: vec![MulliganGroupStat {
                cards: vec![card(0, 0, 0, 0, 0, 0)],
                ..MulliganGroupStat::default()
            }],
            ..MulliganSummary::default()
        };
        attach_mulligan_rates(&mut empty);
        assert_eq!(empty.groups[0].win_rate, None, "没有分出胜负：写「—」");
        assert_eq!(empty.groups[0].cards[0].keep_rate, None);
    }
}
