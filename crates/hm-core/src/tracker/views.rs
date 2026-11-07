//! `archive/electron-ts:src/main/trackerViews.ts` 的机械翻译：墓地 / 场面 / 机制池徽章的纯拼装。
//!
//! 另含 `src/shared/overlay/{panel,counters}.ts` 里被 `gameVM` 用到的两个纯函数
//! （`constructedHeroVitals` / `remainingMana`）—— 它们属渲染层共享工具，
//! 在 TS 里由 `tracker.ts` 直接 import，这里就近放在视图模块。

use indexmap::IndexMap;

use crate::cards_db::{CardData, CardsDb};
use crate::collate::compare_card_name;
use crate::types::{
    BoardMinionVM, BoardVM, GraveCardVM, GraveKind, GravePoolBadgeVM, GravePoolCardVM,
    GravePoolsVM, GraveVM,
};

use super::model::{grave_key, grave_kind_order, GraveEntry};
use super::session::{ConstructedSession, MinionInPlay};

/// 构筑英雄当前生命、生命上限和护甲。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeroVitalsVM {
    pub hp: i64,
    pub max_hp: i64,
    pub armor: i64,
}

/// TS `src/shared/overlay/panel.ts:192 constructedHeroVitals`。
#[must_use]
pub fn constructed_hero_vitals(v: Option<&super::session::HeroVitals>) -> Option<HeroVitalsVM> {
    let v = v?;
    let health = v.health?;
    Some(HeroVitalsVM {
        hp: (health - v.damage).max(0),
        max_hp: health.max(0),
        armor: v.armor.max(0),
    })
}

/// 剩余法力 = `RESOURCES + TEMP_RESOURCES − RESOURCES_USED`（HUD-1，推翻 IR-A2-02 的再扣
/// `OVERLOAD_LOCKED`）：游戏在回合开始就把过载锁定的水晶计入 `RESOURCES_USED`，与候选池、
/// HDT、Firestone 一致。三项任一未知即返回 `None`（U-7）。
#[must_use]
pub fn remaining_mana(resources: Option<i64>, temp: Option<i64>, used: Option<i64>) -> Option<i64> {
    Some((resources? + temp?.max(0) - used?.max(0)).max(0))
}

/// TS `sideGraveVM`。
#[must_use]
pub fn side_grave_vm(map: &IndexMap<String, GraveEntry>, cards: &dyn CardsDb) -> Vec<GraveCardVM> {
    let mut list: Vec<GraveCardVM> = map
        .values()
        .map(|e| {
            let card = cards.get_by_alias(&e.card_id);
            GraveCardVM {
                card_id: e.card_id.clone(),
                name: card.map_or_else(|| e.card_id.clone(), |c| c.name.clone()),
                cost: card.map_or(0, |c| c.cost),
                count: e.count,
                kind: e.kind,
                // 阵亡行池标记由 `decorate_grave` 在整份 `GraveVM` 上补（要读本侧机制池）
                pool_marks: None,
            }
        })
        .collect();
    list.sort_by(|a, b| {
        grave_kind_order(a.kind)
            .cmp(&grave_kind_order(b.kind))
            .then(a.cost.cmp(&b.cost))
            .then_with(|| compare_card_name(&a.name, &b.name))
    });
    list
}

/// TS `mechanicPoolCards`：仅 `kind='died'` 的随从，按 filter 筛选、同 id 只取首次。
#[must_use]
pub fn mechanic_pool_cards(
    grave: &IndexMap<String, GraveEntry>,
    cards: &dyn CardsDb,
    filter: &dyn Fn(&CardData) -> bool,
) -> Vec<CardData> {
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<CardData> = Vec::new();
    for e in grave.values() {
        if e.kind != GraveKind::Died {
            continue;
        }
        if seen.contains(&e.card_id) {
            continue;
        }
        let Some(card) = cards.get_by_alias(&e.card_id) else {
            continue;
        };
        if card.card_type.as_deref() != Some("MINION") {
            continue;
        }
        if !filter(card) {
            continue;
        }
        seen.push(e.card_id.clone());
        let mut card = card.clone();
        // 元数据可以借用复刻版本，计数和墓地行仍须使用本局记录的实际 id。
        card.id = e.card_id.clone();
        out.push(card);
    }
    out.sort_by(|a, b| {
        a.cost
            .cmp(&b.cost)
            .then_with(|| compare_card_name(&a.name, &b.name))
    });
    out
}

/// TS `poolBadgeOf`（`titleLimit = 5`）。
fn pool_badge_of(cards: &[CardData], grave: &IndexMap<String, GraveEntry>) -> GravePoolBadgeVM {
    const TITLE_LIMIT: usize = 5;
    let mut count = 0;
    let mut listed: Vec<GravePoolCardVM> = Vec::new();
    for c in cards {
        let n = grave
            .get(&grave_key(&c.id, GraveKind::Died))
            .map_or(1, |e| e.count);
        count += n;
        listed.push(GravePoolCardVM {
            card_id: c.id.clone(),
            name: c.name.clone(),
            cost: c.cost,
            count: n,
        });
    }
    GravePoolBadgeVM {
        count,
        names: cards
            .iter()
            .take(TITLE_LIMIT)
            .map(|c| c.name.clone())
            .collect(),
        cards: Some(listed),
    }
}

/// TS `myPoolsVMFrom`，但两侧墓地各算一份：对手的复活 / 亡语 / 鱼人池同样要能看到
/// （`GraveVM.oppPools`）。函数本身只认传进来的那一份墓地，与哪边无关。
fn pools_vm_from(
    grave: &IndexMap<String, GraveEntry>,
    cards: &dyn CardsDb,
) -> Option<GravePoolsVM> {
    let resurrect = pool_badge_of(&mechanic_pool_cards(grave, cards, &|_| true), grave);
    let deathrattle = pool_badge_of(
        &mechanic_pool_cards(grave, cards, &|c| c.has_mechanic("DEATHRATTLE")),
        grave,
    );
    let murloc = pool_badge_of(
        &mechanic_pool_cards(grave, cards, &|c| c.has_race("MURLOC")),
        grave,
    );
    if resurrect.count == 0 && deathrattle.count == 0 && murloc.count == 0 {
        return None;
    }
    Some(GravePoolsVM {
        resurrect,
        deathrattle,
        murloc,
        // 区头徽章由 `decorate_grave` 补
        badges: None,
    })
}

/// TS `graveVMFrom`。`complete` 为假（重连 / 中途接入的历史缺口：缺口期间阵亡 / 被弃 / 被磨的牌不在记录里）时：
///
/// - 两侧的机制池徽章（可复活 / 亡语 / 鱼人）与阵亡行的池标记整块不出（复审 B1-1 → H-117）；
/// - 两侧的张数合计（区头「墓地 ×N」）给 `None`（复审 H-162）：观测到的几行只是下界，不是确定值，与 H-111 / H-152
///   「缺口后计数给 None」同口径（U-7）。逐行的 `count` 同样只是下界——契约里它不是 `Option`，渲染层按本侧合计
///   缺省就不写「×N」；
/// - 逐张观测到的墓地行照旧列出：牌的身份是观测到的，不是推断。
#[must_use]
pub fn grave_vm_from(
    my_grave: &IndexMap<String, GraveEntry>,
    opp_grave: &IndexMap<String, GraveEntry>,
    cards: &dyn CardsDb,
    complete: bool,
) -> Option<GraveVM> {
    if my_grave.is_empty() && opp_grave.is_empty() {
        return None;
    }
    let mut vm = GraveVM {
        mine: side_grave_vm(my_grave, cards),
        opp: side_grave_vm(opp_grave, cards),
        pools: complete.then(|| pools_vm_from(my_grave, cards)).flatten(),
        opp_pools: complete.then(|| pools_vm_from(opp_grave, cards)).flatten(),
        ..GraveVM::default()
    };
    // WASM 批 4 O-02：张数合计、区头池徽章、阵亡行池标记
    crate::game_view::decorate_grave(&mut vm);
    if !complete {
        // H-162：缺口期间进墓地的牌没看到，合计不是确定值
        vm.mine_total = None;
        vm.opp_total = None;
    }
    Some(vm)
}

/// TS `boardVMFrom` 的 `combatOf` 返回（`BoardCombatSnap`）。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BoardCombatSnap {
    pub atk: Option<i64>,
    pub health: Option<i64>,
    pub damage: Option<i64>,
    pub flags: super::session::BoardFlags,
    pub titan_used: Option<i64>,
    /// 可激活技能总数：四古神（黑暗帝国的统治，F1-01）4 项；其余可激活随从（泰坦）留空（= 3 项）。
    pub titan_max: Option<i64>,
}

/// 从会话里取某实体的战斗快照（TS `tracker.ts:906-920` 的内联 `combatOf`）；会话里没有的项留空。
///
/// `is_old_god`：四古神名单在 `specialCounters.json` 的 `OLD_GOD_IDS`（TD-E-109，此前写死在本模块）。
#[must_use]
pub fn board_combat_snap(
    cs: &ConstructedSession,
    entity_id: i64,
    is_old_god: &dyn Fn(&str) -> bool,
) -> BoardCombatSnap {
    let state = cs.board.get(&entity_id);
    // 古神第 4 项（F1-01）与泰坦共用的 1–3 合计
    let titan_used = titan_abilities_used(
        cs.titan_used1.get(&entity_id).copied().unwrap_or(0),
        cs.titan_used2.get(&entity_id).copied().unwrap_or(0),
        cs.titan_used3.get(&entity_id).copied().unwrap_or(0),
    ) + i64::from(cs.titan_used4.get(&entity_id).copied().unwrap_or(0) > 0);
    // health / damage 同进同出：缺任一项剩余血量就是未知
    let (health, damage) = match state.map(|s| (s.health, s.damage)) {
        Some((Some(h), Some(d))) => (Some(h), Some(d)),
        _ => (None, None),
    };
    let titan_used = (titan_used != 0).then_some(titan_used);
    BoardCombatSnap {
        atk: state.and_then(|s| s.atk),
        health,
        damage,
        flags: state.map(|s| s.flags).unwrap_or_default(),
        titan_used,
        titan_max: titan_used.and(
            cs.minions_in_play
                .get(&entity_id)
                .filter(|m| is_old_god(&m.card_id))
                .map(|_| 4),
        ),
    }
}

/// TS `hs/specialCounters.ts:196 titanAbilitiesUsed`。
#[must_use]
pub fn titan_abilities_used(u1: i64, u2: i64, u3: i64) -> i64 {
    i64::from(u1 > 0) + i64::from(u2 > 0) + i64::from(u3 > 0)
}

/// TS `boardVMFrom`。
#[must_use]
pub fn board_vm_from(
    bg_mode: bool,
    minions_in_play: &IndexMap<i64, MinionInPlay>,
    my_player_id: i64,
    cards: &dyn CardsDb,
    combat_of: impl Fn(i64) -> BoardCombatSnap,
    keywords_of: impl Fn(i64) -> Option<Vec<crate::types::UiText>>,
    decorate: impl Fn(i64, &mut BoardMinionVM),
) -> Option<BoardVM> {
    if bg_mode || minions_in_play.is_empty() {
        return None;
    }
    let mut mine: Vec<BoardMinionVM> = Vec::new();
    let mut opp: Vec<BoardMinionVM> = Vec::new();
    for (entity_id, m) in minions_in_play {
        let card = cards.get_by_alias(&m.card_id);
        let combat = combat_of(*entity_id);
        let hp = combat
            .health
            .map(|h| (h - combat.damage.unwrap_or(0)).max(0));
        let flags = combat.flags;
        let mut vm = BoardMinionVM {
            entity_id: Some(*entity_id),
            card_id: m.card_id.clone(),
            name: card.map_or_else(|| m.card_id.clone(), |c| c.name.clone()),
            cost: card.map_or(0, |c| c.cost),
            play_index: m.seq,
            keywords: keywords_of(*entity_id),
            atk: combat.atk,
            health: hp,
            taunt: flags.taunt.then_some(true),
            divine_shield: flags.divine_shield.then_some(true),
            poisonous: flags.poisonous.then_some(true),
            reborn: flags.reborn.then_some(true),
            windfury: flags.windfury.then_some(true),
            stealth: flags.stealth.then_some(true),
            frozen: flags.frozen.then_some(true),
            dormant: flags.dormant.then_some(true),
            lifesteal: flags.lifesteal.then_some(true),
            silenced: flags.silenced.then_some(true),
            immune: flags.immune.then_some(true),
            cant_attack: flags.cant_attack.then_some(true),
            titan_used: combat.titan_used,
            titan_max: combat.titan_max,
            ..BoardMinionVM::default()
        };
        // WASM 批 4 O-02：关键词短标与身材文字
        crate::game_view::decorate_board_minion(&mut vm);
        decorate(*entity_id, &mut vm);
        if m.controller == my_player_id {
            mine.push(vm);
        } else {
            opp.push(vm);
        }
    }
    mine.sort_by_key(|v| v.play_index);
    opp.sort_by_key(|v| v.play_index);
    Some(BoardVM { mine, opp })
}

#[cfg(test)]
mod tests {
    use indexmap::IndexMap;

    use super::{constructed_hero_vitals, grave_vm_from, remaining_mana, titan_abilities_used};
    use crate::cards_db::CardData;
    use crate::test_support::MapCardsDb;
    use crate::tracker::model::GraveEntry;
    use crate::tracker::session::HeroVitals;
    use crate::types::GraveKind;

    fn minion(id: &str, name: &str, cost: i64, mechanics: &[&str], races: &[&str]) -> CardData {
        CardData {
            id: id.into(),
            name: name.into(),
            cost,
            card_type: Some("MINION".into()),
            mechanics: (!mechanics.is_empty())
                .then(|| mechanics.iter().map(|m| (*m).to_string()).collect()),
            races: (!races.is_empty()).then(|| races.iter().map(|r| (*r).to_string()).collect()),
            ..CardData::default()
        }
    }

    /// 只认 `get` / `get_by_alias` 的最小卡库（机制池只查卡面的 `mechanics` / `races`；
    /// 共用替身，C3-14）。
    fn db() -> MapCardsDb {
        MapCardsDb {
            dbf_lookup: false,
            ..MapCardsDb::from_cards([
                minion("MUR", "亡语鱼人", 2, &["DEATHRATTLE"], &["MURLOC"]),
                minion("PLAIN", "白板随从", 4, &[], &[]),
                minion("SPELLY", "法术", 1, &[], &[]),
            ])
        }
    }

    fn died(card_id: &str, count: i64) -> (String, GraveEntry) {
        (
            format!("{card_id}\0died"),
            GraveEntry {
                card_id: card_id.into(),
                count,
                kind: GraveKind::Died,
                died_turns: None,
                last_seq: None,
            },
        )
    }

    fn discarded(card_id: &str) -> (String, GraveEntry) {
        (
            format!("{card_id}\0discarded"),
            GraveEntry {
                card_id: card_id.into(),
                count: 1,
                kind: GraveKind::Discarded,
                died_turns: None,
                last_seq: None,
            },
        )
    }

    /// 两侧墓地各算一份机制池：`pools` 只看我方，`oppPools` 只看对手。
    #[test]
    fn grave_vm_counts_both_sides_pools() {
        let cards = db();
        let mine: IndexMap<String, GraveEntry> = [died("PLAIN", 1)].into_iter().collect();
        let opp: IndexMap<String, GraveEntry> =
            [died("MUR", 2), died("PLAIN", 1)].into_iter().collect();

        let vm = grave_vm_from(&mine, &opp, &cards, true).expect("两边都有牌，墓地面板不缺省");
        let my_pools = vm.pools.expect("我方有阵亡随从");
        assert_eq!(my_pools.resurrect.count, 1);
        assert_eq!(my_pools.deathrattle.count, 0);
        assert_eq!(my_pools.murloc.count, 0);

        let opp_pools = vm.opp_pools.expect("对手有阵亡随从");
        assert_eq!(opp_pools.resurrect.count, 3, "可复活池 = 全部阵亡随从");
        assert_eq!(opp_pools.deathrattle.count, 2);
        assert_eq!(opp_pools.murloc.count, 2);
        assert_eq!(opp_pools.murloc.names, vec!["亡语鱼人".to_string()]);
    }

    /// 三池皆 0（只有弃牌 / 没有随从阵亡）时 `oppPools` 缺省，我方那份不受影响。
    #[test]
    fn opp_pools_absent_when_all_three_are_zero() {
        let cards = db();
        let mine: IndexMap<String, GraveEntry> = [died("MUR", 1)].into_iter().collect();
        let opp: IndexMap<String, GraveEntry> = [discarded("PLAIN")].into_iter().collect();

        let vm = grave_vm_from(&mine, &opp, &cards, true).expect("我方有牌");
        assert!(vm.pools.is_some());
        assert_eq!(vm.opp_pools, None, "对手只有弃牌，三池皆 0 → 缺省");

        // 两边都空：整个墓地面板缺省
        assert_eq!(
            grave_vm_from(&IndexMap::new(), &IndexMap::new(), &cards, true),
            None
        );
    }

    /// B1-1 → H-117：墓地记录不完整（重连 / 中途接入的缺口）时两侧机制池徽章与阵亡行的池标记整块不出；
    /// H-162：两侧张数合计同样不给（观测到的几行只是下界）；逐张观测到的墓地行照旧。
    #[test]
    fn incomplete_grave_hides_pool_badges_and_totals_but_keeps_rows() {
        let cards = db();
        let mine: IndexMap<String, GraveEntry> = [died("MUR", 1)].into_iter().collect();
        let opp: IndexMap<String, GraveEntry> =
            [died("MUR", 2), discarded("PLAIN")].into_iter().collect();

        let complete = grave_vm_from(&mine, &opp, &cards, true).expect("有墓地行");
        assert!(complete.pools.is_some() && complete.opp_pools.is_some());
        assert!(
            complete.mine[0].pool_marks.is_some(),
            "对照：记录完整时阵亡行带池标记"
        );
        assert_eq!(
            (complete.mine_total, complete.opp_total),
            (Some(1), Some(3)),
            "对照：记录完整时合计是确定值"
        );

        let vm = grave_vm_from(&mine, &opp, &cards, false).expect("墓地行仍在");
        assert_eq!(
            (vm.pools, vm.opp_pools),
            (None, None),
            "三个机制池徽章整块不出"
        );
        assert_eq!((vm.mine.len(), vm.opp.len()), (1, 2), "观测到的墓地行照旧");
        assert_eq!(
            (vm.mine_total, vm.opp_total),
            (None, None),
            "H-162：合计不是确定值，区头不写 ×N"
        );
        assert_eq!(
            vm.opp
                .iter()
                .map(|c| (c.card_id.as_str(), c.count))
                .collect::<Vec<_>>(),
            vec![("MUR", 2), ("PLAIN", 1)],
            "逐行仍带观测到的张数（下界），由渲染层按合计缺省不写"
        );
        assert!(
            vm.mine
                .iter()
                .chain(&vm.opp)
                .all(|c| c.pool_marks.is_none()),
            "阵亡行不再标「可复活 / 亡语 / 鱼人」"
        );
    }

    #[test]
    fn hero_vitals_need_health() {
        assert_eq!(constructed_hero_vitals(None), None);
        assert_eq!(
            constructed_hero_vitals(Some(&HeroVitals {
                health: None,
                damage: 3,
                armor: 1,
                armor_known: true,
            })),
            None
        );
        let v = constructed_hero_vitals(Some(&HeroVitals {
            health: Some(30),
            damage: 7,
            armor: 2,
            armor_known: true,
        }))
        .expect("有 health 就有结果");
        assert_eq!((v.hp, v.max_hp, v.armor), (23, 30, 2));
        // 伤害超过生命不得出负
        let v = constructed_hero_vitals(Some(&HeroVitals {
            health: Some(5),
            damage: 40,
            armor: -3,
            armor_known: true,
        }))
        .expect("有 health 就有结果");
        assert_eq!((v.hp, v.armor), (0, 0));
    }

    #[test]
    fn remaining_mana_clamps() {
        assert_eq!(remaining_mana(Some(10), Some(0), Some(3)), Some(7));
        assert_eq!(remaining_mana(Some(2), Some(0), Some(9)), Some(0));
        assert_eq!(remaining_mana(Some(2), Some(0), Some(-5)), Some(2));
        assert_eq!(remaining_mana(Some(2), Some(-5), Some(0)), Some(2));
    }

    #[test]
    fn remaining_mana_unknown_input_is_unknown() {
        assert_eq!(remaining_mana(None, Some(0), Some(1)), None);
        assert_eq!(remaining_mana(Some(10), None, Some(0)), None);
        assert_eq!(remaining_mana(Some(10), Some(0), None), None);
    }

    /// 真实日志（conditional-native-probes Power.log 173291–173294、239717 一带）：回合开始未出牌时
    /// 锁定的水晶已在 `RESOURCES_USED` 里，不再另扣 `OVERLOAD_LOCKED`。
    #[test]
    fn remaining_mana_covers_temp_resources_and_overload_in_used() {
        assert_eq!(
            remaining_mana(Some(9), Some(0), Some(1)),
            Some(8),
            "RESOURCES=9 / RESOURCES_USED=1 / OVERLOAD_LOCKED=1"
        );
        assert_eq!(
            remaining_mana(Some(7), Some(0), Some(3)),
            Some(4),
            "RESOURCES=7 / RESOURCES_USED=3 / OVERLOAD_LOCKED=3"
        );
        assert_eq!(
            remaining_mana(Some(2), Some(1), Some(0)),
            Some(3),
            "硬币后 TEMP_RESOURCES=1"
        );
        assert_eq!(
            remaining_mana(Some(9), Some(1), Some(1)),
            Some(9),
            "临时水晶与过载同回合：9+1-1"
        );
    }

    #[test]
    fn titan_counts_used_slots() {
        assert_eq!(titan_abilities_used(0, 0, 0), 0);
        assert_eq!(titan_abilities_used(1, 0, 2), 2);
        assert_eq!(titan_abilities_used(1, 1, 1), 3);
    }

    /// F1-01：古神第 4 项技能与 1–3 合计（1–3 与泰坦共用标签）；技能总数只给谓词认下的古神
    /// （名单在 `specialCounters.json` 的 `OLD_GOD_IDS`，TD-E-109），泰坦与没用过技能的古神留空。
    #[test]
    fn old_god_fourth_ability_counts() {
        let mut cs = super::ConstructedSession::default();
        let no_gods = |_: &str| false;
        cs.titan_used1.insert(7, 1);
        cs.titan_used4.insert(7, 1);
        assert_eq!(
            super::board_combat_snap(&cs, 7, &no_gods).titan_used,
            Some(2)
        );
        cs.titan_used2.insert(7, 1);
        cs.titan_used3.insert(7, 1);
        let snap = super::board_combat_snap(&cs, 7, &no_gods);
        assert_eq!((snap.titan_used, snap.titan_max), (Some(4), None));
        for (eid, card_id) in [(7, "BE_013"), (8, "TTN_001"), (9, "BE_009")] {
            cs.minions_in_play.insert(
                eid,
                super::MinionInPlay {
                    controller: 1,
                    card_id: card_id.to_owned(),
                    seq: eid,
                },
            );
        }
        cs.titan_used1.insert(8, 1);
        let old_god = |id: &str| id.starts_with("BE_");
        assert_eq!(
            super::board_combat_snap(&cs, 7, &old_god).titan_max,
            Some(4)
        );
        assert_eq!(
            super::board_combat_snap(&cs, 8, &old_god).titan_max,
            None,
            "泰坦不给总数"
        );
        assert_eq!(
            super::board_combat_snap(&cs, 9, &old_god).titan_max,
            None,
            "没用过技能的古神不给总数"
        );
    }
}
