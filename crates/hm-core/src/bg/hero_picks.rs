//! 英雄选择阶段的候选识别（`BgOps.trackBgHeroPick` / `bgHeroPicksVm`）。
//!
//! 选人时 3~4 个候选英雄以 `CARDTYPE=HERO` 进我方手牌，选定后中选的进 PLAY、其余移出对局。
//! 以前全仓没有任何 hero-choice 处理，云端 `avgPlace` / `top4` 只叠到「已入场的 8 个英雄」——
//! 也就是只有在选完之后才看得到数据，而决策就发生在选之前。
//!
//! 只在对局早期收集：局中换皮肤 / 替身之类同样会让 HERO 实体过手，不能当候选。
//! 【待真机复验】候选是否一定走 HAND 区、是否带 `CARDTYPE=HERO`，需真实战棋日志确认；
//! 识别不到时只是没有候选表，不会产生错误结论。

use indexmap::IndexMap;

use crate::collate::compare_card_name;
use crate::types::BgHeroPickVM;

/// 只在这个回合数之前收集候选（TS `BgOps.HERO_PICK_MAX_TURN`）。
pub const HERO_PICK_MAX_TURN: i64 = 2;

/// 候选英雄 VM：按 cardId 去重、按卡名定序。
///
/// 云端场均（`avgPlace` / `top4Pct` / `top1Pct` / `cloudN`）由 main 的
/// `mergeBgHeroCloudStats` 叠上去，hm-core 只出身份与卡名。
#[must_use]
pub fn bg_hero_picks_vm(
    picks: &IndexMap<i64, String>,
    name_of: impl Fn(&str) -> String,
) -> Vec<BgHeroPickVM> {
    if picks.is_empty() {
        return Vec::new();
    }
    let mut seen: Vec<&str> = Vec::new();
    let mut out: Vec<BgHeroPickVM> = Vec::new();
    for card_id in picks.values() {
        if seen.contains(&card_id.as_str()) {
            continue;
        }
        seen.push(card_id.as_str());
        out.push(BgHeroPickVM {
            hero_card_id: card_id.clone(),
            name: name_of(card_id),
            avg_place: None,
            top4_pct: None,
            top1_pct: None,
            cloud_n: None,
        });
    }
    out.sort_by(|a, b| compare_card_name(&a.name, &b.name));
    out
}

#[cfg(test)]
mod tests {
    use super::{bg_hero_picks_vm, HERO_PICK_MAX_TURN};
    use indexmap::IndexMap;

    #[test]
    fn picks_dedupe_by_card_id_and_sort_by_name() {
        let mut picks = IndexMap::new();
        picks.insert(11, "H_B".to_string());
        picks.insert(12, "H_A".to_string());
        picks.insert(13, "H_B".to_string());
        let vms = bg_hero_picks_vm(&picks, |id| match id {
            "H_A" => "迦拉克隆".to_string(),
            _ => "艾德温".to_string(),
        });
        assert_eq!(vms.len(), 2);
        // 拼音序：艾(a) < 迦(j)
        assert_eq!(vms[0].hero_card_id, "H_B");
        assert_eq!(vms[1].hero_card_id, "H_A");
        assert_eq!(vms[0].avg_place, None);
    }

    #[test]
    fn empty_picks_yield_empty_vm() {
        assert!(bg_hero_picks_vm(&IndexMap::new(), |id| id.to_string()).is_empty());
        assert_eq!(HERO_PICK_MAX_TURN, 2);
    }
}
