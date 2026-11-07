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

use crate::app::{MainMatchSummary, MainSummaryBg};
use crate::value_de::{invalid_type, seq_with, Fields};

use super::archetypes::bucket;
use super::enums;

pub(crate) fn match_summary(v: &Value) -> Result<MainMatchSummary, Error> {
    let f = Fields::of(v, "MatchSummary")?;
    let out = MainMatchSummary {
        w: f.req("w")?,
        l: f.req("l")?,
        tied: f.req("tied")?,
        total: f.req("total")?,
        facets: f.req_with("facets", facets)?,
        first_ts: f.opt("firstTs")?,
        last_ts: f.opt("lastTs")?,
        streak: f.opt_with("streak", streak)?,
        bg: f.req_with("bg", summary_bg)?,
        bg_duo: f.opt_with("bgDuo", summary_bg)?,
        scope: f.opt_with("scope", enums::match_summary_scope)?,
        mulligan: f.opt_with("mulligan", mulligan)?,
        share_card: f.opt_with("shareCard", share_card)?,
        rank_series: f.opt_with("rankSeries", rank_series)?,
        bg_rating_series: f.opt_with("bgRatingSeries", rating_series)?,
        month_trend: f.opt_with("monthTrend", month_trend)?,
        filter_options: f.opt_with("filterOptions", facets)?,
        bg_only_metrics: f.opt_with("bgOnlyMetrics", bg_only_metrics)?,
        bar_rows: f.opt_with("barRows", bar_rows)?,
        bg_stats: f.opt_with("bgStats", bg_stats)?,
    };
    Ok(out)
}

fn summary_bg(v: &Value) -> Result<MainSummaryBg, Error> {
    let f = Fields::of(v, "MainSummaryBg")?;
    Ok(MainSummaryBg {
        games: f.req("games")?,
    })
}

/// 今日会话与战绩摘要共用连胜读取器；单人 / Duo 的样本、名次墙和分差保持独立。
pub(super) fn session_recap(v: &Value) -> Result<SessionRecapVM, Error> {
    let f = Fields::of(v, "SessionRecapVM")?;
    Ok(SessionRecapVM {
        wins: f.req("wins")?,
        losses: f.req("losses")?,
        tied: f.req("tied")?,
        streak: f.opt_with("streak", streak)?,
        bg_games: f.req("bgGames")?,
        bg_avg_place: f.opt("bgAvgPlace")?,
        bg_places: f.opt("bgPlaces")?,
        bg_top1: f.opt("bgTop1")?,
        bg_top4: f.opt("bgTop4")?,
        bg_rating_delta: f.opt("bgRatingDelta")?,
        bg_duo_games: f.opt("bgDuoGames")?,
        bg_duo_avg_place: f.opt("bgDuoAvgPlace")?,
        bg_duo_top1: f.opt("bgDuoTop1")?,
        bg_duo_top2: f.opt("bgDuoTop2")?,
        bg_duo_rating_delta: f.opt("bgDuoRatingDelta")?,
        bg_duo_places: f.opt("bgDuoPlaces")?,
    })
}

fn streak(v: &Value) -> Result<StreakVM, Error> {
    let f = Fields::of(v, "StreakVM")?;
    Ok(StreakVM {
        result: f.req_with("result", enums::streak_result)?,
        count: f.req("count")?,
    })
}

pub(super) fn wl_rows(v: &Value) -> Result<Vec<WlBarRowVM>, Error> {
    seq_with(v, wl_row)
}

fn facets(v: &Value) -> Result<MatchSummaryFacets, Error> {
    let f = Fields::of(v, "MatchSummaryFacets")?;
    Ok(MatchSummaryFacets {
        game_types: f.req("gameTypes")?,
        my_classes: f.req("myClasses")?,
        format_types: f.req("formatTypes")?,
        months: f.req("months")?,
        opp_classes: f.req("oppClasses")?,
    })
}

fn wl_row(v: &Value) -> Result<WlBarRowVM, Error> {
    let f = Fields::of(v, "WlBarRowVM")?;
    Ok(WlBarRowVM {
        key: f.req("key")?,
        w: f.req("w")?,
        l: f.req("l")?,
        tied: f.req("tied")?,
        total: f.req("total")?,
        rate: f.req("rate")?,
        rate_tone: f.req_with("rateTone", enums::wr_tone)?,
        low_sample: f.req("lowSample")?,
    })
}

fn bg_head(v: &Value) -> Result<BgPlaceHeadlineVM, Error> {
    let f = Fields::of(v, "BgPlaceHeadlineVM")?;
    Ok(BgPlaceHeadlineVM {
        avg: f.req("avg")?,
        rate: f.req("rate")?,
        n: f.req("n")?,
        duo: f.req("duo")?,
        avg_tone: f.opt_with("avgTone", enums::place_tone)?,
    })
}

fn share_bg_hero(v: &Value) -> Result<MatchShareBgHeroVM, Error> {
    let f = Fields::of(v, "MatchShareBgHeroVM")?;
    Ok(MatchShareBgHeroVM {
        name: f.req("name")?,
        games: f.req("games")?,
        avg: f.req("avg")?,
        rate: f.req("rate")?,
        good: f.req("good")?,
    })
}

fn share_card(v: &Value) -> Result<MatchShareCardVM, Error> {
    let f = Fields::of(v, "MatchShareCardVM")?;
    Ok(MatchShareCardVM {
        rate: f.req("rate")?,
        bg_games: f.req("bgGames")?,
        bg_only: f.req("bgOnly")?,
        bg_head: f.opt_with("bgHead", bg_head)?,
        classes: f.req_with("classes", wl_rows)?,
        months: f.req_with("months", wl_rows)?,
        bg_heroes: f.req_with("bgHeroes", |v| seq_with(v, share_bg_hero))?,
        bg_places: f.req("bgPlaces")?,
        bg_win_cut: f.req("bgWinCut")?,
        rate_tone: f.opt_with("rateTone", enums::wr_tone)?,
        low_sample: f.opt("lowSample")?,
    })
}

fn rank_label(v: &Value) -> Result<RankLabelVM, Error> {
    let f = Fields::of(v, "RankLabelVM")?;
    Ok(RankLabelVM {
        legend: f.opt("legend")?,
        tier: f.opt_with("tier", enums::rank_tier)?,
        n: f.opt("n")?,
    })
}

fn rank_point(v: &Value) -> Result<MatchRankPointVM, Error> {
    let f = Fields::of(v, "MatchRankPointVM")?;
    Ok(MatchRankPointVM {
        ts: f.req("ts")?,
        score: f.req("score")?,
        label: f.opt_with("label", rank_label)?,
    })
}

fn rank_series(v: &Value) -> Result<MatchRankSeriesVM, Error> {
    let f = Fields::of(v, "MatchRankSeriesVM")?;
    Ok(MatchRankSeriesVM {
        format: f.req("format")?,
        latest_format: f.req("latestFormat")?,
        other_formats: f.req("otherFormats")?,
        omitted: f.req("omitted")?,
        points: f.req_with("points", |v| seq_with(v, rank_point))?,
        last: f.opt_with("last", rank_label)?,
    })
}

fn rating_point(v: &Value) -> Result<MatchRatingPointVM, Error> {
    let f = Fields::of(v, "MatchRatingPointVM")?;
    Ok(MatchRatingPointVM {
        ts: f.req("ts")?,
        rating: f.req("rating")?,
    })
}

fn rating_stats(v: &Value) -> Result<MatchRatingStatsVM, Error> {
    let f = Fields::of(v, "MatchRatingStatsVM")?;
    Ok(MatchRatingStatsVM {
        first: f.req("first")?,
        last: f.req("last")?,
        delta: f.req("delta")?,
        min: f.req("min")?,
        max: f.req("max")?,
    })
}

fn rating_curve(v: &Value) -> Result<MatchRatingCurveVM, Error> {
    let f = Fields::of(v, "MatchRatingCurveVM")?;
    Ok(MatchRatingCurveVM {
        omitted: f.req("omitted")?,
        points: f.req_with("points", |v| seq_with(v, rating_point))?,
        stats: f.opt_with("stats", rating_stats)?,
    })
}

fn rating_series(v: &Value) -> Result<MatchBgRatingSeriesVM, Error> {
    let f = Fields::of(v, "MatchBgRatingSeriesVM")?;
    Ok(MatchBgRatingSeriesVM {
        solo: f.req_with("solo", rating_curve)?,
        duo: f.req_with("duo", rating_curve)?,
    })
}

fn trend_tick(v: &Value) -> Result<TrendTickVM, Error> {
    let f = Fields::of(v, "TrendTickVM")?;
    Ok(TrendTickVM {
        frac: f.req("frac")?,
        value: f.req("value")?,
    })
}

fn month_bar(v: &Value) -> Result<MatchMonthBarVM, Error> {
    let f = Fields::of(v, "MatchMonthBarVM")?;
    Ok(MatchMonthBarVM {
        ym: f.req("ym")?,
        w: f.req("w")?,
        l: f.req("l")?,
        tied: f.req("tied")?,
        total: f.req("total")?,
        rate: f.req("rate")?,
        height_pct: f.req("heightPct")?,
        year_mark: f.req("yearMark")?,
    })
}

fn month_trend(v: &Value) -> Result<MatchMonthTrendVM, Error> {
    let f = Fields::of(v, "MatchMonthTrendVM")?;
    Ok(MatchMonthTrendVM {
        max: f.req("max")?,
        ticks: f.req_with("ticks", |v| seq_with(v, trend_tick))?,
        bars: f.req_with("bars", |v| seq_with(v, month_bar))?,
    })
}

fn bg_only_metrics(v: &Value) -> Result<MatchBgOnlyMetricsVM, Error> {
    let f = Fields::of(v, "MatchBgOnlyMetricsVM")?;
    Ok(MatchBgOnlyMetricsVM {
        duo: f.req("duo")?,
        games: f.req("games")?,
        duo_extra: f.req("duoExtra")?,
        place_n: f.req("placeN")?,
        avg: f.opt("avg")?,
        rate: f.opt("rate")?,
        best: f.opt("best")?,
        avg_tone: f.opt_with("avgTone", enums::place_tone)?,
    })
}

fn mulligan_card(v: &Value) -> Result<MulliganCardStat, Error> {
    let f = Fields::of(v, "MulliganCardStat")?;
    Ok(MulliganCardStat {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        offered: f.req("offered")?,
        kept: f.req("kept")?,
        kept_wins: f.req("keptWins")?,
        kept_decided: f.req("keptDecided")?,
        replaced_wins: f.req("replacedWins")?,
        replaced_decided: f.req("replacedDecided")?,
        advice_n: f.req("adviceN")?,
        advice_agree: f.req("adviceAgree")?,
        reliable: f.req("reliable")?,
        keep_rate: f.opt("keepRate")?,
        kept_wr: f.opt("keptWr")?,
        replaced_wr: f.opt("replacedWr")?,
        advice_rate: f.opt("adviceRate")?,
    })
}

fn mulligan_group(v: &Value) -> Result<MulliganGroupStat, Error> {
    let f = Fields::of(v, "MulliganGroupStat")?;
    Ok(MulliganGroupStat {
        deck_key: f.req("deckKey")?,
        deck_name: f.opt("deckName")?,
        my_class: f.opt("myClass")?,
        opp_class: f.opt("oppClass")?,
        games: f.req("games")?,
        wins: f.req("wins")?,
        decided: f.req("decided")?,
        advice_n: f.req("adviceN")?,
        advice_agree: f.req("adviceAgree")?,
        reliable: f.req("reliable")?,
        cards: f.req_with("cards", |v| seq_with(v, mulligan_card))?,
        win_rate: f.opt("winRate")?,
        advice_rate: f.opt("adviceRate")?,
    })
}

fn mulligan(v: &Value) -> Result<MulliganSummary, Error> {
    let f = Fields::of(v, "MulliganSummary")?;
    Ok(MulliganSummary {
        games: f.req("games")?,
        min_sample: f.req("minSample")?,
        groups: f.req_with("groups", |v| seq_with(v, mulligan_group))?,
    })
}

fn bar_rows(v: &Value) -> Result<MatchBarRowsVM, Error> {
    let f = Fields::of(v, "MatchBarRowsVM")?;
    Ok(MatchBarRowsVM {
        by_class: f.req_with("byClass", wl_rows)?,
        vs_class: f.req_with("vsClass", wl_rows)?,
        by_coin: f.req_with("byCoin", wl_rows)?,
        by_duration: f.req_with("byDuration", wl_rows)?,
    })
}

fn bg_hero_row(v: &Value) -> Result<MatchBgHeroRowVM, Error> {
    let f = Fields::of(v, "MatchBgHeroRowVM")?;
    Ok(MatchBgHeroRowVM {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        games: f.req("games")?,
        avg: f.opt("avg")?,
        top_rate: f.opt("topRate")?,
        top1_rate: f.opt("top1Rate")?,
    })
}

fn bg_bucket(v: &Value) -> Result<MatchBgBucketStatsVM, Error> {
    let f = Fields::of(v, "MatchBgBucketStatsVM")?;
    Ok(MatchBgBucketStatsVM {
        games: f.req("games")?,
        place_n: f.req("placeN")?,
        avg: f.opt("avg")?,
        top_rate: f.opt("topRate")?,
        top1_rate: f.opt("top1Rate")?,
        wall: f.req("wall")?,
        heroes: f.req_with("heroes", |v| seq_with(v, bg_hero_row))?,
    })
}

fn bg_stats(v: &Value) -> Result<MatchBgStatsVM, Error> {
    let f = Fields::of(v, "MatchBgStatsVM")?;
    Ok(MatchBgStatsVM {
        solo: f.opt_with("solo", bg_bucket)?,
        duo: f.opt_with("duo", bg_bucket)?,
    })
}

pub(crate) fn archive_summary(v: &Value) -> Result<ArchiveSummaryReply, Error> {
    let f = Fields::of(v, "ArchiveSummaryReply")?;
    Ok(ArchiveSummaryReply {
        total: f.req("total")?,
        months: f.req_with("months", |v| match v {
            Value::Object(map) => map
                .iter()
                .map(|(key, value)| bucket(value).map(|b| (key.clone(), b)))
                .collect(),
            other => Err(invalid_type(other, &"a map")),
        })?,
        non_bg_total: f.req("nonBgTotal")?,
        bg_total: f.req("bgTotal")?,
        first_month: f.opt("firstMonth")?,
        last_month: f.opt("lastMonth")?,
        rate: f.opt("rate")?,
        non_bg_wl: f.opt_with("nonBgWl", bucket)?,
        month_rows: f.opt_with("monthRows", wl_rows)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::check_tree_with;
    use serde_json::json;

    fn row(key: &str) -> Value {
        json!({"key":key,"w":7,"l":2,"tied":1,"total":10,
            "rate":78,"rateTone":"wr-high","lowSample":true})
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
                "bgPlaces":[1,2,0,1],"bgWinCut":2,"rateTone":"wr-high","lowSample":true});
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
            "streak":{"result":"WON","count":3},"bg":{"games":5},
            "bgDuo":{"games":4},"scope":"all",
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
        // 旧宿主没有展示子树时，页面既有的回退仍拿到相同的 None。
        check_tree_with(
            json!({"w":0,"l":0,"tied":0,"total":0,"bg":{"games":2},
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
