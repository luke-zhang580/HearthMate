//! 天梯段位徽章 → 可读段位（TS `src/shared/matches.ts` 的 `rankMedalParts`）。
//!
//! 原在 `hm-data` 的 `matches::record`（WASM 批 2，IR2-C-01）；WP-2C W3 / P3-1 下沉到这里，好让 `hm-domain` 的状态页
//! （不许依赖 `hm-data`）与 `hm-data` 的战绩摘要共用同一份口径。`hm_data::matches::record::{rank_label,
//! RANK_STAR_LEVEL_MAX}` 经 `pub use` 照旧可用；逐条用例仍在 `hm-data` 的 `matches::record` 测试里。

use crate::types::{RankLabelVM, RankMedal, RankTier};

/// StarLevel 的上界：1 = 青铜 10 … 50 = 钻石 1（IR2-C-01）。也是 [`RankMedal::star_scale`] 唯一认的值。
pub const RANK_STAR_LEVEL_MAX: i64 = 50;

/// 段位徽章 → 可读段位（TS `src/shared/matches.ts` 的 `rankMedalParts`，D1-20 / D2-10；WASM 批 2 起
/// 由宿主算好随战绩摘要下发）：传说名次优先；StarLevel 1 = 青铜 10 … 50 = 钻石 1。缺值 / 越界（含
/// 「传说但没名次」的 51）返回 `None`，不凭空编段位。旧版本夹过 `stars` 的记录读盘时已整枚丢弃
/// （`hm_data::matches::record::sanitize_match_rank`）。
#[must_use]
pub fn rank_label(rank: &RankMedal) -> Option<RankLabelVM> {
    if let Some(legend) = rank.legend.filter(|legend| *legend > 0) {
        return Some(RankLabelVM {
            legend: Some(legend),
            tier: None,
            n: None,
        });
    }
    let level = rank
        .stars
        .filter(|level| (1..=RANK_STAR_LEVEL_MAX).contains(level))?;
    let tier = match (level - 1) / 10 {
        0 => RankTier::Bronze,
        1 => RankTier::Silver,
        2 => RankTier::Gold,
        3 => RankTier::Platinum,
        _ => RankTier::Diamond,
    };
    Some(RankLabelVM {
        legend: None,
        tier: Some(tier),
        n: Some(10 - (level - 1) % 10),
    })
}
