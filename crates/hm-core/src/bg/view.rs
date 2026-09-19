//! 战棋视图纯函数（`src/shared/bgView.ts` 中主进程会用到的部分）。
//!
//! `src/shared` 按规格 §0.2 原样保留为 TS，本模块只搬**追踪路径**要用的两支：
//! 随从池的部落过滤与「余 n」可信度。盘面 JSON 导入导出（`bgBoardMinionToJson` /
//! `bgBoardJsonBoards`）随手动模拟一起不移植；`bgMainStructureSlice` /
//! `bgMainValuesSlice` / `BG_SIM_ITERS` 是渲染层口径，留在 TS。

use std::collections::BTreeSet;

use crate::types::BgPoolRemainingDoubt;

/// 本局可用部落下，该随从是否还会出现在酒馆。
///
/// - `available` 为空 = 本局部落未知（日志 `BACON_SUBSET_*` 尚未到达）：不过滤，
///   宁可多列也不要在部落信息缺失时凭空把半个池子藏起来。
/// - 无种族 / 含 `ALL` 的随从（中立与全部落牌）不受轮换影响，恒保留。
#[must_use]
pub fn bg_minion_in_available_races(races: &[String], available: &BTreeSet<String>) -> bool {
    if available.is_empty() {
        return true;
    }
    if races.is_empty() {
        return true;
    }
    races
        .iter()
        .any(|race| race == "ALL" || available.contains(race))
}

/// 「余 n」是否可信。
///
/// 每酒馆等级的池份数表是**单人模式**口径；Duos 另有一套份数，用单人表去减会给出
/// 一个看着精确、实际系统性偏小的数字。不可信时隐藏数字并说明原因。
#[must_use]
pub fn bg_pool_remaining_doubt(is_duo: bool) -> Option<BgPoolRemainingDoubt> {
    if is_duo {
        Some(BgPoolRemainingDoubt::Duo)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{bg_minion_in_available_races, bg_pool_remaining_doubt};
    use crate::types::BgPoolRemainingDoubt;
    use std::collections::BTreeSet;

    fn races(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    fn available(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn unknown_tribes_filter_nothing() {
        let none = BTreeSet::new();
        assert!(bg_minion_in_available_races(&races(&["MURLOC"]), &none));
    }

    #[test]
    fn neutral_and_all_always_stay() {
        let av = available(&["MECH"]);
        assert!(bg_minion_in_available_races(&[], &av));
        assert!(bg_minion_in_available_races(&races(&["ALL"]), &av));
        assert!(bg_minion_in_available_races(
            &races(&["MURLOC", "MECH"]),
            &av
        ));
        assert!(!bg_minion_in_available_races(&races(&["MURLOC"]), &av));
    }

    #[test]
    fn duo_casts_doubt_on_remaining() {
        assert_eq!(
            bg_pool_remaining_doubt(true),
            Some(BgPoolRemainingDoubt::Duo)
        );
        assert_eq!(bg_pool_remaining_doubt(false), None);
    }
}
