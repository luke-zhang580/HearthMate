//! 战绩汇总与归档展示共用的树读取器，保留契约的字段、顺序、缺省值和数值类型。

use hm_contract::ipc::ArchiveSummaryReply;
use hm_contract::match_views::{
    MatchBarRowsVM, MatchBgBucketStatsVM, MatchBgHeroRowVM, MatchBgStatsVM,
};
use hm_contract::types::{
    BgPlaceHeadlineVM, MatchBgOnlyMetricsVM, MatchBgRatingSeriesVM, MatchMonthBarVM,
    MatchMonthTrendVM, MatchRankPointVM, MatchRankSeriesVM, MatchRatingCurveVM, MatchRatingPointVM,
    MatchRatingStatsVM, MatchShareBgHeroVM, MatchShareCardVM, MatchSummaryFacets, MulliganCardStat,
    MulliganGroupStat, MulliganSummary, RankLabelVM, SessionRecapVM, StreakVM, TrendTickVM,
    WlBarRowVM,
};
use serde_json::{Error, Value};

use crate::app::MainMatchSummary;
use crate::value_de::{invalid_type, seq_with, struct_readers};

use super::archetypes::bucket;
use super::enums;

crate::slim_schema::slim_schema!(MainMatchSummary, reader [pub(crate) fn match_summary -> MainMatchSummary as "MatchSummary"]);

struct_readers! {

    /// 今日会话与战绩摘要共用连胜读取器；单人 / Duo 的样本、名次墙和分差保持独立。
    pub(super) fn session_recap -> SessionRecapVM {
        req wins,
        req losses,
        req tied,
        opt streak: streak,
        req bg_games,
        opt bg_avg_place,
        opt bg_places,
        opt bg_top1,
        opt bg_top4,
        opt bg_rating_delta,
        opt bg_duo_games,
        opt bg_duo_avg_place,
        opt bg_duo_top1,
        opt bg_duo_top2,
        opt bg_duo_rating_delta,
        opt bg_duo_places,
    }

    fn streak -> StreakVM {
        req result: enums::streak_result,
        req count,
    }
}

pub(super) fn wl_rows(v: &Value) -> Result<Vec<WlBarRowVM>, Error> {
    seq_with(v, wl_row)
}

struct_readers! {
    fn facets -> MatchSummaryFacets {
        req game_types,
        req my_classes,
        req format_types,
        req months,
        req opp_classes,
    }

    fn wl_row -> WlBarRowVM {
        req key,
        req w,
        req l,
        req tied,
        req total,
        req rate,
        req rate_tone: enums::wr_tone,
    }

    fn bg_head -> BgPlaceHeadlineVM {
        req avg,
        req rate,
        req n,
        req duo,
        req avg_tone: enums::place_tone,
    }

    fn share_bg_hero -> MatchShareBgHeroVM {
        req name,
        req games,
        req avg,
        req rate,
        req good,
    }

    fn share_card -> MatchShareCardVM {
        req rate,
        req bg_games,
        req bg_only,
        opt bg_head: bg_head,
        req classes: wl_rows,
        req months: wl_rows,
        req bg_heroes: |v| seq_with(v, share_bg_hero),
        req bg_places,
        req bg_win_cut,
        req rate_tone: enums::wr_tone,
    }

    fn rank_label -> RankLabelVM {
        opt legend,
        opt tier: enums::rank_tier,
        opt n,
    }

    fn rank_point -> MatchRankPointVM {
        req ts,
        req score,
        opt label: rank_label,
    }

    fn rank_series -> MatchRankSeriesVM {
        req format,
        req latest_format,
        req other_formats,
        req omitted,
        req points: |v| seq_with(v, rank_point),
        opt last: rank_label,
    }

    fn rating_point -> MatchRatingPointVM {
        req ts,
        req rating,
    }

    fn rating_stats -> MatchRatingStatsVM {
        req first,
        req last,
        req delta,
        req min,
        req max,
    }

    fn rating_curve -> MatchRatingCurveVM {
        req omitted,
        req points: |v| seq_with(v, rating_point),
        opt stats: rating_stats,
    }

    fn rating_series -> MatchBgRatingSeriesVM {
        req solo: rating_curve,
        req duo: rating_curve,
    }

    fn trend_tick -> TrendTickVM {
        req frac,
        req value,
    }

    fn month_bar -> MatchMonthBarVM {
        req ym,
        req w,
        req l,
        req tied,
        req total,
        req rate,
        req height_pct,
        req year_mark,
    }

    fn month_trend -> MatchMonthTrendVM {
        req max,
        req ticks: |v| seq_with(v, trend_tick),
        req bars: |v| seq_with(v, month_bar),
    }

    fn bg_only_metrics -> MatchBgOnlyMetricsVM {
        req duo,
        req games,
        req duo_extra,
        req place_n,
        opt avg,
        opt rate,
        opt best,
        opt avg_tone: enums::place_tone,
    }

    fn mulligan_card -> MulliganCardStat {
        req card_id,
        req name,
        req offered,
        req kept,
        req kept_wins,
        req kept_decided,
        req replaced_wins,
        req replaced_decided,
        req advice_n,
        req advice_agree,
        req reliable,
        opt keep_rate,
        opt kept_wr,
        opt replaced_wr,
        opt advice_rate,
    }

    fn mulligan_group -> MulliganGroupStat {
        req deck_key,
        opt deck_name,
        opt my_class,
        opt opp_class,
        req games,
        req wins,
        req decided,
        req advice_n,
        req advice_agree,
        req reliable,
        req cards: |v| seq_with(v, mulligan_card),
        opt win_rate,
        opt advice_rate,
    }

    fn mulligan -> MulliganSummary {
        req games,
        req min_sample,
        req groups: |v| seq_with(v, mulligan_group),
    }

    fn bar_rows -> MatchBarRowsVM {
        req by_class: wl_rows,
        req vs_class: wl_rows,
        req by_coin: wl_rows,
        req by_duration: wl_rows,
    }

    fn bg_hero_row -> MatchBgHeroRowVM {
        req card_id,
        req name,
        req games,
        opt avg,
        opt top_rate,
        opt top1_rate,
    }

    fn bg_bucket -> MatchBgBucketStatsVM {
        req games,
        req place_n,
        opt avg,
        opt top_rate,
        opt top1_rate,
        req wall,
        req heroes: |v| seq_with(v, bg_hero_row),
    }

    fn bg_stats -> MatchBgStatsVM {
        opt solo: bg_bucket,
        opt duo: bg_bucket,
    }

    pub(crate) fn archive_summary -> ArchiveSummaryReply {
        req total,
        req months: |v| match v {
            Value::Object(map) => map
                .iter()
                .map(|(key, value)| bucket(value).map(|b| (key.clone(), b)))
                .collect(),
            other => Err(invalid_type(other, &"a map")),
        },
        req non_bg_total,
        req bg_total,
        opt first_month,
        opt last_month,
        opt rate,
        opt non_bg_wl: bucket,
        opt month_rows: wl_rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::check_tree_with;
    use serde_json::json;

    fn row(key: &str) -> Value {
        json!({"key":key,"w":7,"l":2,"tied":1,"total":10,
            "rate":78,"rateTone":"wr-high"})
    }

    // 所有可选子树均有非空样例；以宿主契约的 derive 为参考逐层删键、错类型和追加未知字段。
    fn summary() -> Value {
        let facets = json!({"gameTypes":["GT_RANKED","GT_ARENA"],
            "myClasses":["MAGE"],"formatTypes":["FT_STANDARD"],
            "months":["2026-09","2026-10"],"oppClasses":["WARRIOR"]});
        let bucket = json!({"games":5,"placeN":4,"avg":2.25,"topRate":75,
            "top1Rate":25,"wall":[1,2,0,1],"heroes":[
                {"cardId":"HERO_01","name":"Hero","games":3,"avg":2.5,
                    "topRate":67,"top1Rate":33},
                {"cardId":"HERO_02","name":"Unknown placement","games":1,
                    "avg":null,"topRate":null,"top1Rate":null}]});
        let mulligan = json!({"games":5,"minSample":20,"groups":[{
                "deckKey":"fingerprint","deckName":"Deck","myClass":"MAGE",
                "oppClass":"WARRIOR","games":5,"wins":3,"decided":4,
                "adviceN":5,"adviceAgree":4,"reliable":false,"winRate":75,
                "adviceRate":80,"cards":[{"cardId":"CARD_01","name":"Card",
                    "offered":6,"kept":4,"keptWins":3,"keptDecided":4,
                    "replacedWins":1,"replacedDecided":2,"adviceN":5,
                    "adviceAgree":4,"reliable":false,"keepRate":67,"keptWr":75,
                    "replacedWr":50,"adviceRate":80}]}]});
        let share = json!({"rate":78,"bgGames":9,"bgOnly":false,
                "bgHead":{"avg":2.25,"rate":75,"n":4,"duo":true,"avgTone":"good"},
                "classes":[row("MAGE"),row("WARRIOR")],
                "months":[row("2026-09"),row("2026-10")],
                "bgHeroes":[{"name":"Hero","games":5,"avg":2.25,"rate":75,"good":true}],
                "bgPlaces":[1,2,0,1],"bgWinCut":2,"rateTone":"wr-high"});
        let rank = json!({"format":"FT_STANDARD","latestFormat":"FT_WILD",
                "otherFormats":1,"omitted":2,"points":[
                    {"ts":1,"score":49,"label":{"legend":null,"tier":"diamond","n":1}},
                    {"ts":2,"score":19951,"label":{"legend":100,"tier":null,"n":null}}],
                "last":{"legend":100,"tier":null,"n":null}});
        let rating = json!({
                "solo":{"omitted":0,"points":[{"ts":1,"rating":9000},{"ts":2,"rating":8950}],
                    "stats":{"first":9000,"last":8950,"delta":-50,"min":8950,"max":9000}},
                "duo":{"omitted":1,"points":[],"stats":null}});
        let trend = json!({"max":10,"ticks":[{"frac":0.0,"value":10},{"frac":0.5,"value":5}],
                "bars":[{"ym":"2026-10","w":7,"l":2,"tied":1,"total":10,
                    "rate":78,"heightPct":100,"yearMark":false}]});
        json!({"w":7,"l":2,"tied":1,"total":10,"facets":facets,
            "firstTs":i64::MIN,"lastTs":i64::MAX,
            "streak":{"result":"WON","count":3},"scope":"all",
            "mulligan":mulligan,
            "shareCard":share,
            "rankSeries":rank,
            "bgRatingSeries":rating,
            "monthTrend":trend,
            "filterOptions":facets,
            "bgOnlyMetrics":{"duo":true,"games":5,"duoExtra":0,"placeN":4,
                "avg":2.25,"rate":75,"best":1,"avgTone":"good"},
            "barRows":{"byClass":[row("MAGE")],"vsClass":[row("WARRIOR")],
                "byCoin":[row("play"),row("coin")],"byDuration":[row("short"),row("long")]},
            "bgStats":{"solo":bucket,"duo":bucket}})
    }

    #[test]
    fn session_reader_keeps_streak_and_independent_solo_duo_buckets() {
        for result in ["WON", "LOST"] {
            let wire = json!({"wins":3,"losses":2,"tied":1,
                "streak":{"result":result,"count":i64::MAX},
                "bgGames":7,"bgAvgPlace":-0.0,"bgPlaces":[1,2,3,0,0,0,0,1],
                "bgTop1":1,"bgTop4":6,"bgRatingDelta":i64::MIN,
                "bgDuoGames":5,"bgDuoAvgPlace":2.125,"bgDuoTop1":2,"bgDuoTop2":3,
                "bgDuoRatingDelta":i64::MAX,"bgDuoPlaces":[2,1,0,2]});
            let decoded = session_recap(&wire).unwrap();
            assert_eq!(
                decoded.bg_avg_place.unwrap().to_bits(),
                (-0.0_f64).to_bits()
            );
            assert_eq!(decoded.bg_duo_avg_place, Some(2.125));
            assert_eq!(decoded.bg_rating_delta, Some(i64::MIN));
            assert_eq!(decoded.bg_duo_rating_delta, Some(i64::MAX));
            assert_eq!(decoded.streak.as_ref().unwrap().count, i64::MAX);
            let mut frame = crate::value_de::parity::sample();
            frame["session"] = wire.clone();
            assert_eq!(
                super::super::main_frame::main_state(&frame)
                    .unwrap()
                    .session,
                Some(decoded)
            );
            check_tree_with(wire, session_recap);
        }
    }

    #[test]
    fn summary_nested_readers_preserve_all_panels_and_missing_field_rules() {
        check_tree_with(summary(), match_summary);
        // 可选的展示子树全都缺省时，读出来也全是 None。
        check_tree_with(
            json!({"w":0,"l":0,"tied":0,"total":0,"scope":"active",
                "facets":{"gameTypes":[],"myClasses":[],"formatTypes":[],
                    "months":[],"oppClasses":[]}}),
            match_summary,
        );
    }

    #[test]
    fn summary_readers_keep_integer_boundaries_and_float_bits() {
        let mut wire = summary();
        wire["mulligan"]["groups"][0]["cards"][0]["offered"] = json!(i64::MAX);
        wire["shareCard"]["bgHead"]["avg"] = json!(-0.0);
        wire["monthTrend"]["ticks"][0]["frac"] = json!(f64::MIN_POSITIVE);
        let decoded = match_summary(&wire).expect("数值边界");
        assert_eq!(decoded.first_ts, Some(i64::MIN));
        assert_eq!(decoded.last_ts, Some(i64::MAX));
        assert_eq!(
            decoded.mulligan.unwrap().groups[0].cards[0].offered,
            i64::MAX
        );
        assert_eq!(
            decoded.share_card.unwrap().bg_head.unwrap().avg.to_bits(),
            (-0.0_f64).to_bits()
        );
        assert_eq!(
            decoded.month_trend.unwrap().ticks[0].frac,
            f64::MIN_POSITIVE
        );
    }

    #[test]
    fn archive_reader_preserves_month_order_and_shared_bar_rows() {
        let wire = json!({"total":23,"months":{
                "2026-09":{"w":7,"l":2,"tied":1,"total":10},
                "2026-10":{"w":6,"l":3,"tied":1,"total":10}},
            "nonBgTotal":20,"bgTotal":3,"firstMonth":"2026-09","lastMonth":"2026-10",
            "rate":72,"nonBgWl":{"w":13,"l":5,"tied":2,"total":20},
            "monthRows":[row("2026-10"),row("2026-09")]});
        let decoded = archive_summary(&wire).expect("归档");
        assert_eq!(
            decoded
                .months
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["2026-09", "2026-10"]
        );
        assert_eq!(decoded.month_rows.as_ref().unwrap()[0].key, "2026-10");
        check_tree_with(wire, archive_summary);
    }
}
