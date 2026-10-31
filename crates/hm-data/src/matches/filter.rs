//! 战绩筛选（TS：`archive/electron-ts:src/main/stats.ts` 的 `MatchFilter` / `matchesFilter`）。
//!
//! 页 / 汇总 / CSV 导出共用这一处口径。**空串等于不筛**——TS 里靠 `if (filter?.x && …)`
//! 的真值判断表达，渲染层的 `matchPageFilterOf` 正是把缺省项补成空串再传过来的，
//! 所以这条不是可有可无的细节。

use hm_core::rank::rank_label;
use hm_core::types::{MatchRecord, RankTier};

use super::record::{match_duration_bucket, match_month_key, match_note_hits, match_opp_name_hits};
use crate::clock::LocalTz;

/// 战绩筛选条件（TS `MatchFilter`）。每项都是「空 = 不筛」。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MatchFilter {
    /// 模式（`GT_RANKED` …）。
    pub game_type: Option<String>,
    /// 我方职业。
    pub my_class: Option<String>,
    /// 结果（`WON` / `LOST` / `TIED`）。
    pub result: Option<String>,
    /// 对手名（大小写不敏感子串）。
    pub opp_name: Option<String>,
    /// 赛制（`FT_STANDARD` …）。
    pub format_type: Option<String>,
    /// 月份 `YYYY-MM`（本地时区）。
    pub month: Option<String>,
    /// 对手职业。
    pub opp_class: Option<String>,
    /// 笔记（大小写不敏感子串）。
    pub note: Option<String>,
    /// 先后手（`coin` / `play`）。
    pub coin_play: Option<String>,
    /// 时长桶（`short` / `mid` / `long`）。
    pub duration: Option<String>,
    /// 可读段位档（bronze … legend；unknown = 缺失或旧记录不可靠）。
    pub rank_tier: Option<String>,
}

/// JS 真值语义：`None` 与 `Some("")` 都算「没填」。
fn active(value: &Option<String>) -> Option<&str> {
    match value {
        Some(s) if !s.is_empty() => Some(s.as_str()),
        _ => None,
    }
}

impl MatchFilter {
    /// 是否一项都没填（等价 TS 的 `filter === undefined` 快路径）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        active(&self.game_type).is_none()
            && active(&self.my_class).is_none()
            && active(&self.result).is_none()
            && active(&self.opp_name).is_none()
            && active(&self.format_type).is_none()
            && active(&self.month).is_none()
            && active(&self.opp_class).is_none()
            && active(&self.note).is_none()
            && active(&self.coin_play).is_none()
            && active(&self.duration).is_none()
            && active(&self.rank_tier).is_none()
    }

    /// 连胜 / 连败专用的「去掉结果筛选」副本（TS `computeSummary` 里的 `streakFilter`）。
    ///
    /// 结果筛选只影响列表 / 汇总，**不能删除中间败局后伪造连续胜负**。
    #[must_use]
    pub fn without_result(&self) -> Self {
        Self {
            result: None,
            ..self.clone()
        }
    }

    /// 记忆化缓存键（TS 用 `JSON.stringify(filter)`）。
    ///
    /// 只要求「不同筛选 → 不同键」，不要求与 TS 逐字节相同（缓存不落盘）。
    #[must_use]
    pub fn cache_key(&self) -> String {
        fn f(v: &Option<String>) -> &str {
            active(v).unwrap_or("")
        }
        [
            f(&self.game_type),
            f(&self.my_class),
            f(&self.result),
            f(&self.opp_name),
            f(&self.format_type),
            f(&self.month),
            f(&self.opp_class),
            f(&self.note),
            f(&self.coin_play),
            f(&self.duration),
            f(&self.rank_tier),
        ]
        .join("\0")
    }
}

/// 单条记录是否命中筛选（TS `matchesFilter`）。
#[must_use]
pub fn matches_filter(record: &MatchRecord, filter: Option<&MatchFilter>, tz: LocalTz) -> bool {
    let Some(filter) = filter else { return true };
    if let Some(want) = active(&filter.game_type) {
        if record.game_type.as_deref() != Some(want) {
            return false;
        }
    }
    if let Some(want) = active(&filter.my_class) {
        if record.my_class.as_deref() != Some(want) {
            return false;
        }
    }
    if let Some(want) = active(&filter.result) {
        if record.result != want {
            return false;
        }
    }
    if let Some(want) = active(&filter.opp_name) {
        if !match_opp_name_hits(record.opp_name.as_deref(), want) {
            return false;
        }
    }
    if let Some(want) = active(&filter.format_type) {
        if record.format_type.as_deref() != Some(want) {
            return false;
        }
    }
    if let Some(want) = active(&filter.month) {
        if match_month_key(record.ts, tz) != want {
            return false;
        }
    }
    if let Some(want) = active(&filter.opp_class) {
        if record.opp_class.as_deref() != Some(want) {
            return false;
        }
    }
    if let Some(want) = active(&filter.note) {
        if !match_note_hits(record.note.as_deref(), want) {
            return false;
        }
    }
    if let Some(want) = active(&filter.coin_play) {
        let current = record.coin_play.map(|c| match c {
            hm_core::types::CoinPlay::Coin => "coin",
            hm_core::types::CoinPlay::Play => "play",
        });
        if current != Some(want) {
            return false;
        }
    }
    if let Some(want) = active(&filter.duration) {
        if match_duration_bucket(record.duration_sec) != want {
            return false;
        }
    }
    if let Some(want) = active(&filter.rank_tier) {
        let label = record.rank.as_ref().and_then(rank_label);
        let tier = match label {
            Some(label) if label.legend.is_some() => "legend",
            Some(label) => match label.tier {
                Some(RankTier::Bronze) => "bronze",
                Some(RankTier::Silver) => "silver",
                Some(RankTier::Gold) => "gold",
                Some(RankTier::Platinum) => "platinum",
                Some(RankTier::Diamond) => "diamond",
                None => "unknown",
            },
            None => "unknown",
        };
        if tier != want {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_core::types::CoinPlay;

    fn rec() -> MatchRecord {
        MatchRecord {
            ts: 1_768_478_400_000,
            result: "WON".to_string(),
            turns: 8,
            duration_sec: 300,
            game_type: Some("GT_RANKED".to_string()),
            format_type: Some("FT_STANDARD".to_string()),
            my_class: Some("MAGE".to_string()),
            opp_class: Some("ROGUE".to_string()),
            opp_name: Some("Foo#1234".to_string()),
            coin_play: Some(CoinPlay::Coin),
            ..MatchRecord::default()
        }
    }

    #[test]
    fn empty_string_means_no_filter() {
        let filter = MatchFilter {
            game_type: Some(String::new()),
            my_class: Some(String::new()),
            ..MatchFilter::default()
        };
        assert!(filter.is_empty());
        assert!(matches_filter(&rec(), Some(&filter), LocalTz::Fixed(0)));
    }

    #[test]
    fn each_facet_narrows() {
        let tz = LocalTz::Fixed(0);
        let r = rec();
        let hit = |f: MatchFilter| matches_filter(&r, Some(&f), tz);
        assert!(hit(MatchFilter {
            game_type: Some("GT_RANKED".into()),
            ..Default::default()
        }));
        assert!(!hit(MatchFilter {
            game_type: Some("GT_ARENA".into()),
            ..Default::default()
        }));
        assert!(hit(MatchFilter {
            month: Some("2026-01".into()),
            ..Default::default()
        }));
        assert!(!hit(MatchFilter {
            month: Some("2026-02".into()),
            ..Default::default()
        }));
        assert!(hit(MatchFilter {
            opp_name: Some("foo".into()),
            ..Default::default()
        }));
        assert!(hit(MatchFilter {
            duration: Some("mid".into()),
            ..Default::default()
        }));
        assert!(hit(MatchFilter {
            coin_play: Some("coin".into()),
            ..Default::default()
        }));
        assert!(!hit(MatchFilter {
            coin_play: Some("play".into()),
            ..Default::default()
        }));
    }

    #[test]
    fn without_result_keeps_other_facets() {
        let filter = MatchFilter {
            result: Some("WON".into()),
            game_type: Some("GT_RANKED".into()),
            ..Default::default()
        };
        let streak = filter.without_result();
        assert_eq!(streak.result, None);
        assert_eq!(streak.game_type.as_deref(), Some("GT_RANKED"));
    }

    #[test]
    fn rank_filter_keeps_unreliable_old_records_unknown() {
        use hm_core::types::RankMedal;
        let filter = |tier: &str| MatchFilter {
            rank_tier: Some(tier.into()),
            ..Default::default()
        };
        let mut r = rec();
        for (rank, tier) in [
            (None, "unknown"),
            (
                Some(RankMedal {
                    stars: Some(10),
                    ..Default::default()
                }),
                "unknown",
            ),
            (
                Some(RankMedal {
                    stars: Some(10),
                    star_scale: Some(50),
                    ..Default::default()
                }),
                "bronze",
            ),
            (
                Some(RankMedal {
                    stars: Some(46),
                    star_scale: Some(50),
                    ..Default::default()
                }),
                "diamond",
            ),
            (
                Some(RankMedal {
                    stars: Some(50),
                    legend: Some(123),
                    ..Default::default()
                }),
                "legend",
            ),
        ] {
            r.rank = rank;
            for candidate in ["unknown", "bronze", "diamond", "legend"] {
                assert_eq!(
                    matches_filter(&r, Some(&filter(candidate)), LocalTz::Fixed(0)),
                    candidate == tier
                );
            }
        }
        assert!(!filter("unknown").is_empty());
        assert_ne!(filter("bronze").cache_key(), filter("diamond").cache_key());
    }
}
