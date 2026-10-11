//! 战棋视图纯函数（`src/shared/bgView.ts` 中主进程会用到的部分）。
//!
//! `src/shared` 按规格 §0.2 原样保留为 TS，本模块只搬**追踪路径**要用的几支：
//! 随从池的部落过滤、「余 n」可信度，以及落库时要写进战绩的上一场战斗盘面
//! （`snapshotBgBoardExport`）。盘面 JSON 的**导入**方向随手动模拟一起不移植；
//! `bgMainStructureSlice` / `bgMainValuesSlice` / `BG_SIM_ITERS` 是渲染层的增量渲染指纹，留在 TS。
//!
//! 对手盘面的选取（[`pick_opp_combat_source`]）同时喂战棋面板「上次战斗」对手那一列（WASM 批 5 O-05，
//! [`crate::bg::panel`]）：面板的其余口径都在那个模块里。

use std::collections::BTreeSet;

use crate::bg::tribes::normalize_bg_race;

use crate::types::{
    BgBoardCardVM, BgBoardSnapVM, BgHeroVM, BgPoolRemainingDoubt, BgVM, MatchBgCombat,
    MatchBgCombatMinion,
};

/// 盘面导出格式版本（`archive/electron-ts:src/shared/bgView.ts` 的 `BG_BOARD_EXPORT_VERSION`；渲染层副本已随 TD-06 删除）。
/// 写进战绩时不带 `v`；渲染层的「复制盘面」按钮已随 TD-05 删除，现无消费者补回。
pub const BG_BOARD_EXPORT_VERSION: i64 = 2;

/// 单张随从最多导出的附魔数（TS `MAX_EXPORT_ENCHANTS`）。
const MAX_EXPORT_ENCHANTS: usize = 8;

/// 本局可用部落下，该随从是否还会出现在酒馆。
///
/// - `available` 为空 = 本局部落未知（内存侧车没给 AvailableRaces；B3-07 起日志侧不再转发）：不过滤，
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
    // 卡库给 `MECHANICAL`、部落集合是 `MECH`：比较前统一口径（CR-16）
    races.iter().any(|race| {
        let race = normalize_bg_race(race);
        race == "ALL" || available.contains(race)
    })
}

/// 「余 n」是否可信。
///
/// D-16 / B3-17：wiki.gg 的 Duo 份数表与单人逐档相同（15/15/13/11/9/7/5，2026-09 核对，Q8 结案），
/// Duo 只是随从种类更多；「余 n」的上界口径（只扣我方占用）两种模式一样，因此不再隐藏。
/// 契约里的 `BgPoolRemainingDoubt::Duo` 保留（R2），当前没有会产生它的口径。
#[must_use]
pub fn bg_pool_remaining_doubt(_is_duo: bool) -> Option<BgPoolRemainingDoubt> {
    None
}

#[cfg(test)]
mod tests {
    use super::{bg_minion_in_available_races, bg_pool_remaining_doubt};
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

    /// CR-16：卡库原样给 `MECHANICAL`，`BACON_SUBSET_*` 归一成 `MECH`——比较前必须统一口径，
    /// 否则本局有机械时机械随从整档消失。
    #[test]
    fn card_db_mechanical_matches_mech_subset() {
        let av = available(&["MECH"]);
        assert!(bg_minion_in_available_races(&races(&["MECHANICAL"]), &av));
        assert!(bg_minion_in_available_races(
            &races(&["MECHANICAL", "BEAST"]),
            &av
        ));
        let beasts = available(&["BEAST"]);
        assert!(!bg_minion_in_available_races(
            &races(&["MECHANICAL"]),
            &beasts
        ));
    }

    /// CR-16：ABERRATION（畸变）进白名单后同样按名字比对。
    #[test]
    fn aberration_minions_follow_the_subset() {
        let av = available(&["ABERRATION"]);
        assert!(bg_minion_in_available_races(&races(&["ABERRATION"]), &av));
        assert!(!bg_minion_in_available_races(&races(&["MURLOC"]), &av));
    }

    #[test]
    /// D-16：Duo 份数表与单人相同，「余 n」不再隐藏。
    fn duo_no_longer_casts_doubt_on_remaining() {
        assert_eq!(bg_pool_remaining_doubt(true), None);
        assert_eq!(bg_pool_remaining_doubt(false), None);
    }
}

/* ═════════════════════ 上一场战斗盘面（落库用） ═════════════════════ */

/// 盘面卡 → 导出行（TS `bgBoardMinionToJson`）。
///
/// 假值不写出来：TS 侧 `if (c.taunt) out.taunt = true` 只在真值时落键，
/// 于是 `taunt: false` 与「没有这个键」在 JSON 里是同一形态，金标比对按后者。
#[must_use]
pub fn bg_board_minion_to_json(c: &BgBoardCardVM) -> MatchBgCombatMinion {
    let flag = |v: Option<bool>| v.unwrap_or(false).then_some(true);
    let enchant_card_ids = c
        .enchant_card_ids
        .as_ref()
        .filter(|v| !v.is_empty())
        .map(|v| {
            v.iter()
                .take(MAX_EXPORT_ENCHANTS)
                .cloned()
                .collect::<Vec<_>>()
        });
    // 长度必须与 cardId 逐下标对齐，否则整份丢弃（错配的附魔比没有附魔更糟）
    let aligned = |nums: &Option<Vec<i64>>| -> Option<Vec<i64>> {
        let ids = c.enchant_card_ids.as_ref()?;
        let nums = nums.as_ref()?;
        (nums.len() == ids.len()).then(|| nums.iter().take(MAX_EXPORT_ENCHANTS).copied().collect())
    };
    MatchBgCombatMinion {
        card_id: c.card_id.clone(),
        atk: c.atk.unwrap_or(0),
        health: c.health.unwrap_or(0),
        name: (!c.name.is_empty()).then(|| c.name.clone()),
        cost: Some(c.cost),
        taunt: flag(c.taunt),
        divine_shield: flag(c.divine_shield),
        poisonous: flag(c.poisonous),
        venomous: flag(c.venomous),
        windfury: flag(c.windfury),
        reborn: flag(c.reborn),
        tech_level: c.tech_level,
        cleave: flag(c.cleave),
        mega_windfury: flag(c.mega_windfury),
        enchant_script_nums: enchant_card_ids
            .as_ref()
            .and_then(|_| aligned(&c.enchant_script_nums)),
        enchant_script_nums2: enchant_card_ids
            .as_ref()
            .and_then(|_| aligned(&c.enchant_script_nums2)),
        enchant_card_ids,
    }
}

/// 回合最大的那份盘面（TS `latestHeroBoard`）。
fn latest_hero_board(boards: Option<&Vec<BgBoardSnapVM>>) -> Option<&BgBoardSnapVM> {
    boards?.iter().max_by_key(|b| b.turn)
}

/// [`pick_opp_combat_source`] 挑中的那份对手盘面与它所属的英雄（TS `pickOppCombatBoard` 的
/// `{ turn, cards, label }`：`label` 就是 `hero.name`）。
#[derive(Debug, Clone, Copy)]
pub struct OppCombatPick<'a> {
    /// 盘面所属的英雄（战棋面板「上次战斗」对手那一列的标题取它的名字）
    pub hero: &'a BgHeroVM,
    /// 盘面的回合；退回 `lastBoard` 时为 0
    pub turn: i64,
    pub cards: &'a [BgBoardCardVM],
}

/// 挑一份对手盘面并带上它所属的英雄（TS `pickOppCombatBoard`）：最近交手 → 下个对手 → 任一有盘英雄
/// （按回合降序）→ 退回 `lastBoard`。
#[must_use]
pub fn pick_opp_combat_source(heroes: &[BgHeroVM]) -> Option<OppCombatPick<'_>> {
    let truthy = |v: Option<bool>| v.unwrap_or(false);
    let next = heroes.iter().find(|h| truthy(h.is_next_opponent));
    let last_combat = heroes.iter().find(|h| truthy(h.is_last_combat_opponent));

    for hero in [last_combat, next].into_iter().flatten() {
        if let Some(board) = latest_hero_board(hero.boards.as_ref()) {
            return Some(OppCombatPick {
                hero,
                turn: board.turn,
                cards: board.cards.as_slice(),
            });
        }
    }
    // `max_by_key` 在并列时取**后**一个，而 TS 的 sort 是稳定降序、并列取先出现的那个；
    // 这里显式按 (turn, 逆序下标) 取最大，保住「同回合取先出现的英雄」
    if let Some((hero, board)) = heroes
        .iter()
        .filter_map(|h| latest_hero_board(h.boards.as_ref()).map(|b| (h, b)))
        .enumerate()
        .max_by_key(|(i, (_, b))| (b.turn, std::cmp::Reverse(*i)))
        .map(|(_, picked)| picked)
    {
        return Some(OppCombatPick {
            hero,
            turn: board.turn,
            cards: board.cards.as_slice(),
        });
    }
    if let Some(hero) = next {
        if let Some(cards) = hero.last_board.as_ref().filter(|c| !c.is_empty()) {
            return Some(OppCombatPick {
                hero,
                turn: 0,
                cards: cards.as_slice(),
            });
        }
    }
    heroes.iter().find_map(|h| {
        h.last_board
            .as_ref()
            .filter(|c| !c.is_empty())
            .map(|cards| OppCombatPick {
                hero: h,
                turn: 0,
                cards: cards.as_slice(),
            })
    })
}

/// 挑一份对手盘面（TS `pickOppCombatBoard`，只要回合与卡牌；口径见 [`pick_opp_combat_source`]）。
#[must_use]
pub fn pick_opp_combat_board(heroes: &[BgHeroVM]) -> Option<(i64, Vec<BgBoardCardVM>)> {
    pick_opp_combat_source(heroes).map(|p| (p.turn, p.cards.to_vec()))
}

/// 上一场战斗的双方盘面（TS `snapshotBgBoardExport`）；双方都空时返回 `None`。
///
/// 战绩里存的是不带 `v` 的那一份（`MatchBgCombat`）——TS 落库前也做 `const { v, ...combat }`。
/// 补回 `v` 的是渲染层的「复制盘面」按钮（`appMatches/detail.ts`），它写的是字面量 `v: 1`，
/// 而本模块产出的其实是 v2 形态（带附魔 / 有效生命 / 异常 / 可用部落）。那处不一致在 TS 侧
/// 就存在，不是本模块的口径问题。该按钮已随 WP-4C 删除，`bgLastCombat` 的去留待拍板，
/// 见 `docs/ROADMAP.md` §3.8 R5。
#[must_use]
pub fn snapshot_bg_board_export(bg: &BgVM) -> Option<MatchBgCombat> {
    let mine: &[BgBoardCardVM] = bg
        .my_combat_board
        .as_ref()
        .map_or(&[], |b| b.cards.as_slice());
    let opp = pick_opp_combat_board(&bg.heroes);
    let opp_cards = opp.as_ref().map_or(&[][..], |(_, c)| c.as_slice());
    if mine.is_empty() && opp_cards.is_empty() {
        return None;
    }
    let me = bg.heroes.iter().find(|h| h.is_mine.unwrap_or(false));
    let opponent = bg
        .heroes
        .iter()
        .find(|h| h.is_last_combat_opponent.unwrap_or(false))
        .or_else(|| {
            bg.heroes
                .iter()
                .find(|h| h.is_next_opponent.unwrap_or(false))
        });
    let positive = |v: Option<i64>| v.filter(|n| *n > 0);
    let my_health = me.map_or(0, |h| h.health + h.armor);
    let opp_health = opponent.map_or(0, |h| h.health + h.armor);
    Some(MatchBgCombat {
        mine: mine.iter().map(bg_board_minion_to_json).collect(),
        opp: opp_cards.iter().map(bg_board_minion_to_json).collect(),
        my_hero: me
            .map(|h| h.hero_card_id.clone())
            .filter(|id| !id.is_empty()),
        opp_hero: opponent
            .map(|h| h.hero_card_id.clone())
            .filter(|id| !id.is_empty()),
        // TS 是 `simTiers?.mine ?? hero.techLevel`；Rust 从不产出 simTiers（D-5 已删该字段），
        // 所以直接取英雄自己的酒馆等级
        my_tier: positive(me.and_then(|h| h.tech_level)),
        opp_tier: positive(opponent.and_then(|h| h.tech_level)),
        my_health: (my_health > 0).then_some(my_health),
        opp_health: (opp_health > 0).then_some(opp_health),
        anomaly: bg
            .anomaly
            .as_ref()
            .map(|a| a.card_id.clone())
            .filter(|id| !id.is_empty()),
        available_races: bg.available_races.clone().filter(|r| !r.is_empty()),
    })
}

#[cfg(test)]
mod board_export_tests {
    use super::{bg_board_minion_to_json, pick_opp_combat_board, snapshot_bg_board_export};
    use crate::types::{BgBoardCardVM, BgBoardSnapVM, BgCardRefVM, BgHeroVM, BgVM};

    fn minion(card_id: &str, atk: i64, health: i64) -> BgBoardCardVM {
        BgBoardCardVM {
            card_id: card_id.to_string(),
            name: format!("名-{card_id}"),
            cost: 3,
            atk: Some(atk),
            health: Some(health),
            ..BgBoardCardVM::default()
        }
    }

    fn hero(card_id: &str) -> BgHeroVM {
        BgHeroVM {
            hero_card_id: card_id.to_string(),
            name: card_id.to_string(),
            health: 30,
            armor: 5,
            ..BgHeroVM::default()
        }
    }

    /// 假值不落键：`taunt: false` 与「没有 taunt」在 JSON 里必须是同一形态。
    #[test]
    fn false_traits_are_omitted_and_true_ones_are_kept() {
        let mut m = minion("BG_A", 4, 7);
        m.taunt = Some(false);
        m.divine_shield = Some(true);
        let out = bg_board_minion_to_json(&m);
        assert_eq!(out.card_id, "BG_A");
        assert_eq!((out.atk, out.health), (4, 7));
        assert!(out.taunt.is_none(), "false 不写出来");
        assert_eq!(out.divine_shield, Some(true));
        assert_eq!(out.cost, Some(3));
    }

    /// 附魔的两串 scriptNum 必须与 cardId 逐下标对齐，长度对不上整份丢弃。
    #[test]
    fn misaligned_enchant_script_nums_are_dropped_whole() {
        let mut m = minion("BG_B", 1, 1);
        m.enchant_card_ids = Some(vec!["E1".into(), "E2".into()]);
        m.enchant_script_nums = Some(vec![7, 8]);
        m.enchant_script_nums2 = Some(vec![9]); // 少一项
        let out = bg_board_minion_to_json(&m);
        assert_eq!(
            out.enchant_card_ids.as_deref(),
            Some(&["E1".to_string(), "E2".to_string()][..])
        );
        assert_eq!(out.enchant_script_nums.as_deref(), Some(&[7, 8][..]));
        assert!(
            out.enchant_script_nums2.is_none(),
            "错配的附魔比没有附魔更糟"
        );
    }

    #[test]
    fn opp_board_prefers_last_combat_then_next_then_any() {
        let with_board = |mut h: BgHeroVM, turn: i64, id: &str| {
            h.boards = Some(vec![BgBoardSnapVM {
                turn,
                cards: vec![minion(id, 1, 1)],
            }]);
            h
        };
        let mut last = with_board(hero("H_LAST"), 3, "FROM_LAST");
        last.is_last_combat_opponent = Some(true);
        let mut next = with_board(hero("H_NEXT"), 9, "FROM_NEXT");
        next.is_next_opponent = Some(true);
        let other = with_board(hero("H_OTHER"), 12, "FROM_OTHER");

        let (turn, cards) =
            pick_opp_combat_board(&[other.clone(), next.clone(), last]).expect("最近交手优先");
        assert_eq!((turn, cards[0].card_id.as_str()), (3, "FROM_LAST"));

        let (_, cards) = pick_opp_combat_board(&[other.clone(), next]).expect("再取下个对手");
        assert_eq!(cards[0].card_id, "FROM_NEXT");

        let (_, cards) = pick_opp_combat_board(&[other]).expect("最后取任一有盘英雄");
        assert_eq!(cards[0].card_id, "FROM_OTHER");

        // 都没有 boards 时退回 lastBoard
        let mut only_last_board = hero("H_X");
        only_last_board.last_board = Some(vec![minion("FROM_LASTBOARD", 2, 2)]);
        let (turn, cards) = pick_opp_combat_board(&[only_last_board]).expect("退回 lastBoard");
        assert_eq!((turn, cards[0].card_id.as_str()), (0, "FROM_LASTBOARD"));

        assert!(pick_opp_combat_board(&[hero("H_EMPTY")]).is_none());
    }

    /// 并列回合取**先出现**的那个英雄：TS 用的是稳定降序 sort + 取第 0 个。
    /// 裸 `max_by_key` 并列时取后一个，会静默反过来，所以这条单独钉住。
    #[test]
    fn tied_turns_pick_the_first_hero_in_order() {
        let with_board = |name: &str, id: &str| {
            let mut h = hero(name);
            h.boards = Some(vec![BgBoardSnapVM {
                turn: 7,
                cards: vec![minion(id, 1, 1)],
            }]);
            h
        };
        let first = with_board("H_FIRST", "FROM_FIRST");
        let second = with_board("H_SECOND", "FROM_SECOND");
        let (turn, cards) =
            pick_opp_combat_board(&[first.clone(), second.clone()]).expect("两个都有盘面");
        assert_eq!((turn, cards[0].card_id.as_str()), (7, "FROM_FIRST"));
        // 换个顺序，答案必须跟着换——否则说明根本没按顺序挑
        let (_, cards) = pick_opp_combat_board(&[second, first]).expect("同上");
        assert_eq!(cards[0].card_id, "FROM_SECOND");
    }

    #[test]
    fn snapshot_needs_at_least_one_side_and_carries_v2_fields() {
        let mut me = hero("HERO_ME");
        me.is_mine = Some(true);
        me.tech_level = Some(4);
        let mut opp = hero("HERO_OPP");
        opp.is_last_combat_opponent = Some(true);
        opp.tech_level = Some(6);
        opp.boards = Some(vec![BgBoardSnapVM {
            turn: 5,
            cards: vec![minion("OPP_1", 3, 3)],
        }]);

        let bg = BgVM {
            heroes: vec![me, opp],
            my_combat_board: Some(BgBoardSnapVM {
                turn: 5,
                cards: vec![minion("MY_1", 2, 2)],
            }),
            anomaly: Some(BgCardRefVM {
                card_id: "BG_ANOMALY".into(),
                ..BgCardRefVM::default()
            }),
            available_races: Some(vec!["MURLOC".into()]),
            ..BgVM::default()
        };
        let out = snapshot_bg_board_export(&bg).expect("双方都有牌");
        assert_eq!(out.mine.len(), 1);
        assert_eq!(out.opp.len(), 1);
        assert_eq!(out.my_hero.as_deref(), Some("HERO_ME"));
        assert_eq!(out.opp_hero.as_deref(), Some("HERO_OPP"));
        // 酒馆等级取英雄自己的 techLevel
        assert_eq!((out.my_tier, out.opp_tier), (Some(4), Some(6)));
        // v2：有效生命 = 生命 + 护甲
        assert_eq!((out.my_health, out.opp_health), (Some(35), Some(35)));
        assert_eq!(out.anomaly.as_deref(), Some("BG_ANOMALY"));
        assert_eq!(
            out.available_races.as_deref(),
            Some(&["MURLOC".to_string()][..])
        );

        // 双方都空 = 没有可导出的战斗
        assert!(snapshot_bg_board_export(&BgVM::default()).is_none());
    }
}
