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
//! 摘要本体（存储层、`fixtures/golden/matches`）不带这些派生字段：卡组战绩在构建时顺手挂上
//! `byOppRows`，分享图数据由 `get-match-summary` 命令从摘要派生后附上。

use hm_core::types::{
    BgPlaceHeadlineVM, MatchShareBgHeroVM, MatchShareCardVM, MatchSummary, MatchSummaryBg,
    MatchSummaryBucket, WlBarRowVM,
};
use indexmap::IndexMap;

use super::record::{match_rate_from_wl, wr_tone};

/// 样本量阈值（TS `appMatches/ui.ts` 的 `SAMPLE_MIN`，规范 §3.6）：`0 < total < 200` 记「样本少」。
pub const WL_BAR_SAMPLE_MIN: i64 = 200;
/// 分享图「分职业胜率」取前几名。
const SHARE_TOP_CLASSES: usize = 5;
/// 分享图「月度趋势」取最近几个月。
const SHARE_MONTHS: usize = 8;
/// 分享图（只有战棋局时）英雄栏取前几名。
const SHARE_TOP_BG_HEROES: usize = 5;

/// 一个胜负桶 → 分桶条的一行（TS `appendBarRow` 的输入：胜率 `round(w / (w + l) * 100)`、色阶、低样本）。
fn wl_bar_row(key: &str, bucket: &MatchSummaryBucket) -> WlBarRowVM {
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
        return Some(BgPlaceHeadlineVM {
            avg: solo.place_sum as f64 / solo.place_n as f64,
            rate: percent_of(solo.top4, solo.place_n),
            n: solo.place_n,
            duo: false,
        });
    }
    duo.filter(|b| b.place_n > 0).map(|duo| BgPlaceHeadlineVM {
        avg: duo.place_sum as f64 / duo.place_n as f64,
        rate: percent_of(duo.top2.unwrap_or(0), duo.place_n),
        n: duo.place_n,
        duo: true,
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

    MatchShareCardVM {
        rate: match_rate_from_wl(summary.w, summary.l),
        bg_games,
        bg_only,
        bg_head,
        classes,
        months,
        bg_heroes,
        bg_places,
        bg_win_cut: if head_duo { 2 } else { 4 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_core::types::{MatchSummaryBgHero, WrTone};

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
        let none = bg(3, 0, 0, 0, None);
        let h = bg_place_headline(Some(&none), Some(&duo)).expect("Duo");
        assert_eq!((h.avg, h.rate, h.n, h.duo), (2.25, 75, 4, true));
        assert!(bg_place_headline(Some(&none), None).is_none());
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
}
