//! 战绩、对阵矩阵与云统计共用的纯计算口径。
//!
//! 只处理结果计数、胜率和色阶，不依赖战绩存储、原型库或云服务。

use crate::types::{MatchSummaryBucket, WrTone};

/// 已汇总 W/L 的胜率（TS `matchRateFromWl`）：平局不进分母。
#[must_use]
pub fn match_rate_from_wl(w: i64, l: i64) -> i64 {
    let decided = w + l;
    if decided == 0 {
        return 0;
    }
    ((w as f64 / decided as f64) * 100.0).round() as i64
}

/// 胜率色阶的「高」下限（含）：≥56 高（TS `arenaOfferWrTone`）。
pub const WR_TONE_HIGH_MIN: f64 = 56.0;
/// 胜率色阶的「中」下限（含）：≥45 中，其余低。
pub const WR_TONE_MID_MIN: f64 = 45.0;

/// 胜率（0–100）→ 色阶（TS `src/shared/arena.ts` 的 `arenaOfferWrTone`，渲染层 `wrTone`，WASM 批 1）。
///
/// 竞技场选牌 / 参考榜 / 职业梯队、卡组战绩胶囊、战绩分桶条、分享图胜率条共用这一处阈值；
/// 渲染层按 [`WrTone`] 的字面量直接挂类名，不再自己比 56 / 45。`NaN` 与 TS 一样落到「低」
/// （两次比较都不成立）。
#[must_use]
pub fn wr_tone(wr: f64) -> WrTone {
    if wr >= WR_TONE_HIGH_MIN {
        WrTone::High
    } else if wr >= WR_TONE_MID_MIN {
        WrTone::Mid
    } else {
        WrTone::Low
    }
}

/// 把一条结果记进胜负桶（TS `addSummaryResult`）。
pub fn add_summary_result(bucket: &mut MatchSummaryBucket, result: &str) {
    bucket.total += 1;
    match result {
        "WON" => bucket.w += 1,
        "LOST" => bucket.l += 1,
        "TIED" => bucket.tied += 1,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// WASM 批 1：胜率色阶与 TS `arenaOfferWrTone` 同一组输入逐条对拍（`src/test/sharedModules.test.ts`
    /// 「IR-G3-02：竞技场选牌胜率色阶」）；分享图胜率条的 56 / 55 / 45 / 44 四点
    /// （`rendererShare.test.ts`，`shareRateColor` = 高 ok / 中 muted / 低 err）一并锁住。
    #[test]
    fn wr_tone_matches_ts_arena_offer_wr_tone() {
        for (wr, tone) in [
            (70.0, WrTone::High),
            (56.0, WrTone::High),
            (55.9, WrTone::Mid),
            (45.0, WrTone::Mid),
            (44.99, WrTone::Low),
            (0.0, WrTone::Low),
            (f64::NAN, WrTone::Low),
            // shareRateColor 四点
            (55.0, WrTone::Mid),
            (44.0, WrTone::Low),
        ] {
            assert_eq!(wr_tone(wr), tone, "{wr}");
        }
        assert_eq!(
            serde_json::to_value([WrTone::High, WrTone::Mid, WrTone::Low]).expect("序列化"),
            json!(["wr-high", "wr-mid", "wr-low"]),
            "线上字面量就是渲染层的类名"
        );
    }
}
