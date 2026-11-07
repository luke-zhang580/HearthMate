//! 对局快照字段的纯计算：手牌来源与回合、奥秘排序、墓地标记、场面与持续物。
//!
//! 每个函数只读取传入快照中的字段，不读取设置、云统计、身份或预览状态。
//! Tracker 在组装快照时调用；宿主面板也可复用统计口径。面板区块、标题与显隐留在
//! [`crate::opp_panel`]，这里仅依赖契约类型和回合换算。

use hm_contract::opp_panel::{
    BoardKeywordMark, GravePoolKey, OppHandSource, OppHandTurnKind, OppHandTurnLabelVM,
};

use crate::game_turn::game_round;
use crate::types::{
    BoardMinionVM, EffectKind, EffectVM, GraveCardVM, GraveKind, GravePoolBadgeVM, GravePoolsVM,
    GraveVM, OppHandCardVM, OppHandOrigin, SecretCardVM, UiText,
};

/* ─────────────────────────── 对手手牌（OppHandCardVM） ─────────────────────────── */

/// 久持角标的门槛（TS `OPP_HAND_AGED_TURNS`）：单位是游戏回合（`turnsInHand` 在宿主就是游戏回合，与「回合 N」同一把尺子）。
/// 多半是打不出的高费牌、或在等某个条件；2 会把正常留牌全标上，6 基本等不到。
const OPP_HAND_AGED_TURNS: i64 = 4;

/// TS `oppHandSource`：偷来的优先，其余照 `origin`。
fn opp_hand_source(origin: OppHandOrigin, stolen: bool) -> OppHandSource {
    if stolen {
        return OppHandSource::Stolen;
    }
    match origin {
        OppHandOrigin::Start => OppHandSource::Start,
        OppHandOrigin::Drawn => OppHandSource::Drawn,
        OppHandOrigin::Created => OppHandSource::Created,
    }
}

/// TS `oppHandKnown`：cardId 与卡名都有才算已知——只有 id 没名字说明卡库里查不到（新版本 / 裁剪快照），
/// 当未知牌画比显示一个空卡名诚实。
fn opp_hand_known(card_id: Option<&str>, name: Option<&str>) -> bool {
    card_id.is_some_and(|id| !id.is_empty()) && name.is_some_and(|n| !n.is_empty())
}

/// TS `oppHandAged`：缺省（刚入手 / 无 tag）按 0 计。
fn opp_hand_aged(turns_in_hand: Option<i64>) -> bool {
    turns_in_hand.unwrap_or(0) >= OPP_HAND_AGED_TURNS
}

/// TS `oppHandTurnLabel`：起手牌与回合标签还没落的牌（`turn <= 0`）归调度期，写起手（与标记层胶囊
/// `overlay_stage::marker_turn` 同一判定，不写「回合 0」）；其余把 TURN tag（半回合）折成游戏回合——漏了这一步
/// 就是真机报过的「回合 5 / 在手 10 回合」两套单位同屏。偷来的起手牌不算「起手」（它是对面某个回合从我这儿拿走的）。
fn opp_hand_turn_label(source: OppHandSource, turn: i64) -> OppHandTurnLabelVM {
    if source == OppHandSource::Start || turn <= 0 {
        return OppHandTurnLabelVM::default();
    }
    OppHandTurnLabelVM {
        kind: OppHandTurnKind::Turn,
        round: Some(game_round(turn)),
    }
}

/// 对手手牌逐张补上宿主口径的四个语义字段（`sourceKind` / `known` / `aged` / `turnLabel`）。tracker 组装
/// `OppVM.hand` 时调一次；只读本张牌已有的字段，不读时钟。
pub fn decorate_opp_hand(hand: &mut [OppHandCardVM]) {
    for card in hand {
        let source = opp_hand_source(card.origin, card.stolen == Some(true));
        card.source_kind = source;
        card.known = opp_hand_known(card.card_id.as_deref(), card.name.as_deref()).then_some(true);
        card.aged = opp_hand_aged(card.turns_in_hand).then_some(true);
        card.turn_label = Some(opp_hand_turn_label(source, card.turn));
    }
}

/* ─────────────────────────── 奥秘（SecretVM） ─────────────────────────── */

/// TS `sortSecretCandidates`：仍可能的在前（保持池内原序）、已排除沉底。稳定排序，排两次结果不变——TS 渲染层
/// 照旧再排一遍也不会换序。
///
/// 已排除的不从列表里删：「排除了什么」和「还剩什么」一样有用；沉底是因为浮窗一屏放不下十几张候选，
/// 已排除的留在中间等于让人绕过一堆删除线去找还剩谁。
pub fn sort_secret_candidates(candidates: &mut [SecretCardVM]) {
    candidates.sort_by_key(|c| !c.possible);
}

/// TS `secretPossibleCount` 的 `possible`（`total` 就是候选数）。
#[must_use]
pub fn secret_possible_count(candidates: &[SecretCardVM]) -> i64 {
    i64::try_from(candidates.iter().filter(|c| c.possible).count()).unwrap_or(i64::MAX)
}

/* ─────────────────────────── 墓地（GraveVM） ─────────────────────────── */

/// 机制池的固定顺序（TS `GRAVE_POOL_KEYS`）：区头徽章按它排。
const GRAVE_POOL_KEYS: [GravePoolKey; 3] = [
    GravePoolKey::Resurrect,
    GravePoolKey::Deathrattle,
    GravePoolKey::Murloc,
];

/// 阵亡行上挂的池标记（TS `graveSection`：可复活池 = 全部阵亡随从，逐行再标没有信息，只标亡语与鱼人）。
const GRAVE_ROW_MARK_KEYS: [GravePoolKey; 2] = [GravePoolKey::Deathrattle, GravePoolKey::Murloc];

fn pool_badge(pools: &GravePoolsVM, key: GravePoolKey) -> &GravePoolBadgeVM {
    match key {
        GravePoolKey::Resurrect => &pools.resurrect,
        GravePoolKey::Deathrattle => &pools.deathrattle,
        GravePoolKey::Murloc => &pools.murloc,
    }
}

/// TS `graveTotalCount`：区头「墓地 ×N」的 N。
fn grave_total_count(cards: &[GraveCardVM]) -> i64 {
    cards.iter().map(|c| c.count).sum()
}

/// 区头要出的池徽章（TS `gravePoolBadgeVisible`：数量 > 0 才出）。
fn grave_pool_badges(pools: &GravePoolsVM) -> Vec<GravePoolKey> {
    GRAVE_POOL_KEYS
        .into_iter()
        .filter(|key| pool_badge(pools, *key).count > 0)
        .collect()
}

/// 这张牌在不在本侧某个机制池里（TS `gravePoolCardIds(pool).has(cardId)`；池没有牌表时恒假）。
fn in_pool(pools: Option<&GravePoolsVM>, key: GravePoolKey, card_id: &str) -> bool {
    pools
        .and_then(|p| pool_badge(p, key).cards.as_deref())
        .is_some_and(|cards| cards.iter().any(|c| c.card_id == card_id))
}

/// 阵亡行的池标记：只给 `died`（弃掉 / 爆牌的牌不在任何机制池里）。
fn mark_died_rows(cards: &mut [GraveCardVM], pools: Option<&GravePoolsVM>) {
    for card in cards {
        if card.kind != GraveKind::Died {
            continue;
        }
        let marks: Vec<GravePoolKey> = GRAVE_ROW_MARK_KEYS
            .into_iter()
            .filter(|key| in_pool(pools, *key, &card.card_id))
            .collect();
        card.pool_marks = (!marks.is_empty()).then_some(marks);
    }
}

/// 墓地两侧补上宿主口径：张数合计、区头徽章（按池序、只出数量 > 0 的）、阵亡行池标记（我方读 `pools`，对手读
/// `oppPools`——对手墓地的可复活 / 亡语 / 鱼人与我方一样是要当场算的牌）。tracker 组装 `GraveVM` 时调一次；
/// 历史有缺口时合计不是确定值，由调用方（`tracker::views::grave_vm_from`）在装饰之后抹成 `None`（H-162）。
pub fn decorate_grave(vm: &mut GraveVM) {
    vm.mine_total = Some(grave_total_count(&vm.mine));
    vm.opp_total = Some(grave_total_count(&vm.opp));
    mark_died_rows(&mut vm.mine, vm.pools.as_ref());
    mark_died_rows(&mut vm.opp, vm.opp_pools.as_ref());
    for pools in [vm.pools.as_mut(), vm.opp_pools.as_mut()]
        .into_iter()
        .flatten()
    {
        pools.badges = Some(grave_pool_badges(pools));
    }
}

/* ─────────────────────────── 场面（BoardMinionVM） ─────────────────────────── */

/// TS `boardKeywordMarks`：行右侧可见的关键词短标，顺序固定（完整列表仍可放提示里）。
fn board_keyword_marks(m: &BoardMinionVM) -> Vec<BoardKeywordMark> {
    [
        (m.taunt, BoardKeywordMark::Taunt),
        (m.divine_shield, BoardKeywordMark::Shield),
        (m.poisonous, BoardKeywordMark::Poison),
        (m.reborn, BoardKeywordMark::Reborn),
        (m.windfury, BoardKeywordMark::Windfury),
        (m.stealth, BoardKeywordMark::Stealth),
        (m.frozen, BoardKeywordMark::Frozen),
        (m.dormant, BoardKeywordMark::Dormant),
        (m.lifesteal, BoardKeywordMark::Lifesteal),
        (m.silenced, BoardKeywordMark::Silence),
        (m.immune, BoardKeywordMark::Immune),
        (m.cant_attack, BoardKeywordMark::CantAttack),
    ]
    .into_iter()
    .filter_map(|(flag, mark)| (flag == Some(true)).then_some(mark))
    .collect()
}

/// TS `boardAtkHp`：「攻/血」；缺一项只写知道的那项、留在它自己那一侧（`5/`、`/2`），不写 `?`（U-7 R5）；
/// 两项都没有时不写。
fn board_atk_hp(atk: Option<i64>, health: Option<i64>) -> Option<String> {
    match (atk, health) {
        (None, None) => None,
        (None, Some(hp)) => Some(format!("/{hp}")),
        (Some(atk), None) => Some(format!("{atk}/")),
        (Some(atk), Some(hp)) => Some(format!("{atk}/{hp}")),
    }
}

/// 场上随从补上宿主口径的关键词短标与身材文字。tracker 组装 `BoardVM` 时逐只调一次。
pub fn decorate_board_minion(minion: &mut BoardMinionVM) {
    let marks = board_keyword_marks(minion);
    minion.marks = (!marks.is_empty()).then_some(marks);
    minion.atk_hp = board_atk_hp(minion.atk, minion.health);
}

/* ─────────────────────────── 持续物（EffectVM） ─────────────────────────── */

/// TS `weaponAtkDurability`：剩余耐久 = 耐久 − 已受伤害（伤害负数按 0、结果不低于 0）；只有一项时只写那一项。
fn weapon_atk_durability(
    atk: Option<i64>,
    durability: Option<i64>,
    damage: Option<i64>,
) -> Option<String> {
    let left = durability.map(|d| d.saturating_sub(damage.unwrap_or(0).max(0)).max(0));
    match (atk, left) {
        (None, None) => None,
        (None, Some(left)) => Some(left.to_string()),
        (Some(atk), None) => Some(atk.to_string()),
        (Some(atk), Some(left)) => Some(format!("{atk}/{left}")),
    }
}

/// TS `effectsSection` 武器行的右端文案：只有耐久（无攻击）时套带单位的 `overlay.weaponDurability{n}`，其余原样写
/// [`weapon_atk_durability`] 的结果（`攻/剩余耐久` 或只有攻击）；两项都没有时不写。
fn weapon_text(atk: Option<i64>, durability: Option<i64>, damage: Option<i64>) -> Option<UiText> {
    let text = weapon_atk_durability(atk, durability, damage)?;
    Some(if atk.is_none() {
        UiText::with_vars("overlay.weaponDurability", [("n", UiText::raw(text))])
    } else {
        UiText::raw(text)
    })
}

/// 持续物补上宿主口径：武器行右端的文案（[`weapon_text`]）、任务是否已达成（进度数字本身读不出「已经成了」，渲染层
/// 据此上 ok 色与 `i-ok-f` 形状）。tracker 组装 `EffectsVM` 时逐条调一次。
pub fn decorate_effect(effect: &mut EffectVM) {
    effect.atk_durability = if effect.kind == EffectKind::Weapon {
        weapon_text(effect.atk, effect.durability, effect.damage)
    } else {
        None
    };
    let total = effect.total.unwrap_or(0);
    effect.done =
        (effect.kind == EffectKind::Quest && total > 0 && effect.progress.unwrap_or(0) >= total)
            .then_some(true);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::GravePoolCardVM;
    use serde_json::json;

    fn hand_card(turn: i64, origin: OppHandOrigin) -> OppHandCardVM {
        OppHandCardVM {
            turn,
            origin,
            ..OppHandCardVM::default()
        }
    }

    /* ── 对手手牌：overlayCounters.test.ts「oppHandSource / oppHandAged / oppHandTurnLabel / oppHandKnown」逐条平移 ── */

    #[test]
    fn opp_hand_source_prefers_stolen() {
        assert_eq!(
            opp_hand_source(OppHandOrigin::Start, false),
            OppHandSource::Start
        );
        assert_eq!(
            opp_hand_source(OppHandOrigin::Drawn, false),
            OppHandSource::Drawn
        );
        assert_eq!(
            opp_hand_source(OppHandOrigin::Created, false),
            OppHandSource::Created
        );
        // 从我方偷走的牌 origin 记的是 created，但「这张牌本来是我的」更有用，必须压过 created
        assert_eq!(
            opp_hand_source(OppHandOrigin::Created, true),
            OppHandSource::Stolen
        );
        assert_eq!(
            opp_hand_source(OppHandOrigin::Drawn, true),
            OppHandSource::Stolen
        );
    }

    #[test]
    fn opp_hand_aged_needs_four_game_rounds() {
        assert!(!opp_hand_aged(None));
        assert!(!opp_hand_aged(Some(0)));
        assert!(!opp_hand_aged(Some(3)));
        assert!(opp_hand_aged(Some(4)));
        assert!(opp_hand_aged(Some(9)));
        assert_eq!(OPP_HAND_AGED_TURNS, 4);
    }

    #[test]
    fn opp_hand_turn_label_folds_half_turns() {
        let label =
            |origin, turn, stolen| opp_hand_turn_label(opp_hand_source(origin, stolen), turn);
        assert_eq!(
            label(OppHandOrigin::Start, 0, false),
            OppHandTurnLabelVM::default()
        );
        // 真机报过「回合 5 / 在手 10 回合」：TURN tag 是半回合
        let turn = |round| OppHandTurnLabelVM {
            kind: OppHandTurnKind::Turn,
            round: Some(round),
        };
        assert_eq!(label(OppHandOrigin::Drawn, 5, false), turn(3));
        assert_eq!(label(OppHandOrigin::Created, 8, false), turn(4));
        // 偷来的起手牌不再算「起手」
        assert_eq!(label(OppHandOrigin::Start, 6, true), turn(3));
        // 回合标签还没落（turn ≤ 0）的非起手牌也归调度期写起手，不写「回合 0」（与标记层胶囊同口径）
        for origin in [OppHandOrigin::Created, OppHandOrigin::Drawn] {
            assert_eq!(label(origin, 0, false), OppHandTurnLabelVM::default());
            let chips =
                crate::overlay_stage::opp_hand_markers_vm(&[hand_card(0, origin)], false).chips;
            assert_eq!(chips[0].turn, UiText::key("overlay.oppHandMarkMull"));
        }
    }

    #[test]
    fn opp_hand_known_needs_id_and_name() {
        assert!(opp_hand_known(Some("EX1_277"), Some("奥术飞弹")));
        assert!(!opp_hand_known(Some("EX1_277"), None));
        assert!(!opp_hand_known(None, Some("奥术飞弹")));
        assert!(!opp_hand_known(None, None));
        assert!(!opp_hand_known(Some(""), Some("奥术飞弹")));
    }

    /// overlayOppDom「对手手牌逐张」①③ 的宿主口径：起手写起手、抽到 / 生成写游戏回合；久持只看 turnsInHand；
    /// 已知 / 久持只写 true。
    #[test]
    fn decorate_opp_hand_fills_the_four_fields() {
        let mut hand = vec![
            OppHandCardVM {
                card_id: Some("A".into()),
                name: Some("火球术".into()),
                ..hand_card(0, OppHandOrigin::Start)
            },
            OppHandCardVM {
                card_id: Some("B".into()),
                name: Some("奥术飞弹".into()),
                turns_in_hand: Some(5),
                ..hand_card(5, OppHandOrigin::Drawn)
            },
            OppHandCardVM {
                turns_in_hand: Some(3),
                stolen: Some(true),
                ..hand_card(7, OppHandOrigin::Created)
            },
        ];
        decorate_opp_hand(&mut hand);
        let got: Vec<_> = hand
            .iter()
            .map(|c| (c.source_kind, c.known, c.aged, c.turn_label.clone()))
            .collect();
        assert_eq!(
            got,
            vec![
                (
                    OppHandSource::Start,
                    Some(true),
                    None,
                    Some(OppHandTurnLabelVM::default())
                ),
                (
                    OppHandSource::Drawn,
                    Some(true),
                    Some(true),
                    Some(OppHandTurnLabelVM {
                        kind: OppHandTurnKind::Turn,
                        round: Some(3)
                    })
                ),
                (
                    OppHandSource::Stolen,
                    None,
                    None,
                    Some(OppHandTurnLabelVM {
                        kind: OppHandTurnKind::Turn,
                        round: Some(4)
                    })
                ),
            ]
        );
        let wire = serde_json::to_value(&hand[0]).expect("序列化");
        assert_eq!(wire["sourceKind"], "start");
        assert_eq!(wire["turnLabel"], json!({ "kind": "start" }));
        assert!(wire.get("aged").is_none(), "久持只写 true：{wire}");
    }

    /* ── 奥秘：overlayCounters.test.ts「奥秘候选排序 / 计数」 ── */

    fn cand(id: &str, possible: bool) -> SecretCardVM {
        SecretCardVM {
            card_id: id.into(),
            possible,
            ..SecretCardVM::default()
        }
    }

    #[test]
    fn secret_candidates_sort_possible_first_and_count() {
        let mut list = vec![
            cand("a", false),
            cand("b", true),
            cand("c", false),
            cand("d", true),
        ];
        sort_secret_candidates(&mut list);
        let ids: Vec<&str> = list.iter().map(|c| c.card_id.as_str()).collect();
        assert_eq!(ids, ["b", "d", "a", "c"], "可能在前且保持原序，已排除沉底");
        assert_eq!(secret_possible_count(&list), 2);
        // 稳定：再排一遍不换序（TS 渲染层照旧再排）
        let before = list.clone();
        sort_secret_candidates(&mut list);
        assert_eq!(list, before);
    }

    /* ── 墓地：overlayCounters.test.ts（graveTotalCount / GRAVE_POOL_KEYS / gravePoolBadgeVisible）+ graveSection 行内标记 ── */

    fn grave(id: &str, count: i64, kind: GraveKind) -> GraveCardVM {
        GraveCardVM {
            card_id: id.into(),
            name: id.into(),
            count,
            kind,
            ..GraveCardVM::default()
        }
    }

    fn badge(count: i64, ids: &[&str]) -> GravePoolBadgeVM {
        GravePoolBadgeVM {
            count,
            names: ids.iter().map(|s| (*s).to_string()).collect(),
            cards: Some(
                ids.iter()
                    .map(|id| GravePoolCardVM {
                        card_id: (*id).to_string(),
                        name: (*id).to_string(),
                        cost: 1,
                        count: 1,
                    })
                    .collect(),
            ),
        }
    }

    #[test]
    fn grave_totals_badges_and_died_row_marks() {
        let mut vm = GraveVM {
            mine: vec![
                grave("DR", 2, GraveKind::Died),
                grave("MURLOC_DR", 1, GraveKind::Died),
                grave("PLAIN", 1, GraveKind::Died),
                // 弃掉的牌即便同 id 也不挂池标记（机制池只收阵亡随从）
                grave("DR", 1, GraveKind::Discarded),
            ],
            opp: vec![
                grave("OPP_M", 3, GraveKind::Died),
                grave("X", 2, GraveKind::Milled),
            ],
            pools: Some(GravePoolsVM {
                resurrect: badge(4, &["DR", "MURLOC_DR", "PLAIN"]),
                deathrattle: badge(3, &["DR", "MURLOC_DR"]),
                murloc: badge(1, &["MURLOC_DR"]),
                badges: None,
            }),
            opp_pools: Some(GravePoolsVM {
                resurrect: badge(3, &["OPP_M"]),
                deathrattle: badge(0, &[]),
                murloc: badge(3, &["OPP_M"]),
                badges: None,
            }),
            ..GraveVM::default()
        };
        decorate_grave(&mut vm);
        assert_eq!(vm.mine_total, Some(5));
        assert_eq!(vm.opp_total, Some(5));
        let marks: Vec<_> = vm.mine.iter().map(|c| c.pool_marks.clone()).collect();
        assert_eq!(
            marks,
            vec![
                Some(vec![GravePoolKey::Deathrattle]),
                Some(vec![GravePoolKey::Deathrattle, GravePoolKey::Murloc]),
                None,
                None,
            ]
        );
        assert_eq!(
            vm.opp[0].pool_marks,
            Some(vec![GravePoolKey::Murloc]),
            "对手读 oppPools"
        );
        assert_eq!(vm.opp[1].pool_marks, None);
        assert_eq!(
            vm.pools.as_ref().and_then(|p| p.badges.clone()),
            Some(vec![
                GravePoolKey::Resurrect,
                GravePoolKey::Deathrattle,
                GravePoolKey::Murloc
            ])
        );
        // gravePoolBadgeVisible(0) === false：数量 0 的池不出徽章
        assert_eq!(
            vm.opp_pools.as_ref().and_then(|p| p.badges.clone()),
            Some(vec![GravePoolKey::Resurrect, GravePoolKey::Murloc])
        );
    }

    /// 该侧没有机制池（三池皆 0 时宿主缺省）：合计照给，行上不挂标记。
    #[test]
    fn grave_without_pools_still_totals() {
        let mut vm = GraveVM {
            opp: vec![
                grave("A", 2, GraveKind::Died),
                grave("B", 3, GraveKind::Died),
            ],
            ..GraveVM::default()
        };
        decorate_grave(&mut vm);
        assert_eq!(vm.mine_total, Some(0));
        assert_eq!(vm.opp_total, Some(5));
        assert!(vm.opp.iter().all(|c| c.pool_marks.is_none()));
    }

    /* ── 场面：overlayCounters.test.ts「boardKeywordMarks / boardAtkHp」 ── */

    #[test]
    fn board_keyword_marks_and_atk_hp() {
        let mut m = BoardMinionVM {
            taunt: Some(true),
            silenced: Some(true),
            divine_shield: Some(false),
            atk: Some(2),
            health: Some(3),
            ..BoardMinionVM::default()
        };
        decorate_board_minion(&mut m);
        assert_eq!(
            m.marks,
            Some(vec![BoardKeywordMark::Taunt, BoardKeywordMark::Silence])
        );
        assert_eq!(m.atk_hp.as_deref(), Some("2/3"));
        // 缺一项：只写知道的那项、留在它那一侧，不写 `?`
        assert_eq!(board_atk_hp(None, Some(4)).as_deref(), Some("/4"));
        assert_eq!(board_atk_hp(Some(5), None).as_deref(), Some("5/"));
        assert_eq!(board_atk_hp(Some(0), Some(2)).as_deref(), Some("0/2"));
        assert_eq!(board_atk_hp(None, None), None);
        // 十二种全开：顺序即 TS 的 push 顺序
        let mut all = BoardMinionVM {
            taunt: Some(true),
            divine_shield: Some(true),
            poisonous: Some(true),
            reborn: Some(true),
            windfury: Some(true),
            stealth: Some(true),
            frozen: Some(true),
            dormant: Some(true),
            lifesteal: Some(true),
            silenced: Some(true),
            immune: Some(true),
            cant_attack: Some(true),
            ..BoardMinionVM::default()
        };
        decorate_board_minion(&mut all);
        let wire = serde_json::to_value(&all.marks).expect("序列化");
        assert_eq!(
            wire,
            json!([
                "taunt",
                "shield",
                "poison",
                "reborn",
                "windfury",
                "stealth",
                "frozen",
                "dormant",
                "lifesteal",
                "silence",
                "immune",
                "cantAttack"
            ])
        );
        assert_eq!(all.atk_hp, None);
        let mut bare = BoardMinionVM::default();
        decorate_board_minion(&mut bare);
        assert_eq!(bare.marks, None, "没有关键词不写空表");
    }

    /* ── 持续物：overlayCounters.test.ts「weaponAtkDurability」+ effectsSection 的任务达成 ── */

    #[test]
    fn weapon_text_and_quest_done() {
        assert_eq!(
            weapon_atk_durability(Some(3), Some(2), Some(1)).as_deref(),
            Some("3/1")
        );
        assert_eq!(
            weapon_atk_durability(None, Some(2), Some(0)).as_deref(),
            Some("2")
        );
        assert_eq!(
            weapon_atk_durability(Some(4), None, None).as_deref(),
            Some("4")
        );
        assert_eq!(weapon_atk_durability(None, None, Some(1)), None);
        // 伤害超过耐久按 0；负伤害按 0
        assert_eq!(
            weapon_atk_durability(Some(2), Some(2), Some(5)).as_deref(),
            Some("2/0")
        );
        assert_eq!(
            weapon_atk_durability(Some(2), Some(2), Some(-3)).as_deref(),
            Some("2/2")
        );

        let effect = |kind, progress, total| EffectVM {
            kind,
            progress,
            total,
            atk: Some(3),
            durability: Some(2),
            damage: Some(1),
            ..EffectVM::default()
        };
        let mut weapon = effect(EffectKind::Weapon, None, None);
        decorate_effect(&mut weapon);
        assert_eq!(weapon.atk_durability, Some(UiText::raw("3/1")));
        assert_eq!(weapon.done, None);
        // NEW-r10-panels-01：只有耐久（无攻击）时 TS 写带单位的「耐久 {n}」，不是裸数字
        let mut dur_only = EffectVM {
            kind: EffectKind::Weapon,
            durability: Some(2),
            damage: Some(0),
            ..EffectVM::default()
        };
        decorate_effect(&mut dur_only);
        assert_eq!(
            dur_only.atk_durability,
            Some(UiText::with_vars(
                "overlay.weaponDurability",
                [("n", UiText::raw("2"))]
            ))
        );
        assert_eq!(
            serde_json::to_value(&dur_only.atk_durability).expect("序列化"),
            serde_json::json!({ "key": "overlay.weaponDurability", "vars": { "n": { "raw": "2" } } })
        );
        // 只有攻击：原样写攻击；两项都没有：不写
        assert_eq!(
            weapon_text(Some(4), None, None),
            Some(UiText::raw("4")),
            "只有攻击不套耐久文案"
        );
        assert_eq!(weapon_text(None, None, Some(1)), None);
        // 只有耐久且伤害超过耐久：n 按 0
        assert_eq!(
            weapon_text(None, Some(2), Some(5)),
            Some(UiText::with_vars(
                "overlay.weaponDurability",
                [("n", UiText::raw("0"))]
            ))
        );
        let mut done = effect(EffectKind::Quest, Some(3), Some(3));
        decorate_effect(&mut done);
        assert_eq!(done.done, Some(true));
        assert_eq!(done.atk_durability, None, "只有武器写攻/耐久");
        let mut pending = effect(EffectKind::Quest, Some(2), Some(3));
        decorate_effect(&mut pending);
        assert_eq!(pending.done, None);
        // 目标为 0（日志还没给）不算达成
        let mut zero = effect(EffectKind::Quest, Some(0), Some(0));
        decorate_effect(&mut zero);
        assert_eq!(zero.done, None);
        let mut location = effect(EffectKind::Location, None, None);
        decorate_effect(&mut location);
        assert_eq!((location.atk_durability, location.done), (None, None));
    }
}
