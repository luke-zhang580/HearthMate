//! 卡组分析（`src/main/deckAnalysis.ts`）。
//!
//! D-25 口径：`curve` / `types` / `rarity` / `dust` / `runes` 为主卡组 + 备牌区合计；
//! `sideboard` 单列备牌区的张数 / 曲线 / 尘。卡牌库查不到的 dbfId **不计入曲线**，
//! 只计 `unknownCards`。
//!
//! # TS → Rust
//!
//! | TS | Rust |
//! | --- | --- |
//! | `analyzeDeck(def, cardsDb)` | [`analyze_deck`] |
//! | `src/shared/curve.ts` 的 `manaCurveBucket` | [`mana_curve_bucket`] |
//! | `DeckDefinition`（`src/main/deckstring.ts`，归 W1-rules） | [`DeckDefinitionLike`]（只要用得上的三个字段） |
//!
//! 输出结构用 `hm_core::types::DeckAnalysis`（契约，`analyze-deck` IPC 直出）。

use super::CardData;
use hm_core::types::{
    DeckAnalysis, DeckAnalysisRarity, DeckAnalysisSideboard, DeckAnalysisTypes, DeckRunes,
};

/// 普通品质合成尘单价（按张计）。
fn dust_cost(rarity_key: &str) -> i64 {
    match rarity_key {
        "COMMON" => 40,
        "RARE" => 100,
        "EPIC" => 400,
        "LEGENDARY" => 1600,
        _ => 0,
    }
}

/// 免尘系列：核心系列随等级赠送；活动卡（EVENT）同样不可合成、直接发放。
const DUST_FREE_SETS: [&str; 2] = ["CORE", "EVENT"];

/// 卡组分析的输入（`DeckDefinition` 用得上的部分）。
///
/// 不直接依赖 `hm_core::deckstring::DeckDefinition`：那个类型归 W1-rules，尚未落地。
/// 波次 2 合流后把 `From<&DeckDefinition>` 加在这里即可，无需改 [`analyze_deck`]。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeckDefinitionLike {
    /// `[dbfId, count]`。
    pub cards: Vec<(i64, i64)>,
    /// 备牌区 `[dbfId, count]`（TS 的 `sideboards[].card` / `.count`）。
    pub sideboards: Vec<(i64, i64)>,
}

/// 卡组分析 / 竞技场已选牌：0–6 各一桶，7+ 进索引 7；非法或负费按 0。
#[must_use]
pub fn mana_curve_bucket(cost: f64) -> usize {
    if !cost.is_finite() || cost < 0.0 {
        return 0;
    }
    (cost.floor() as i64).clamp(0, 7) as usize
}

/// 已选牌费用汇总为 0–7+ 八档（与 [`analyze_deck`] 的 `curve` 同桶）。
#[must_use]
pub fn picks_to_curve(costs: &[f64]) -> Vec<i64> {
    let mut curve = vec![0i64; 8];
    for cost in costs {
        curve[mana_curve_bucket(*cost)] += 1;
    }
    curve
}

fn dust_of(card: &CardData, rarity_key: &str) -> i64 {
    if card
        .set
        .as_deref()
        .is_some_and(|s| DUST_FREE_SETS.contains(&s))
    {
        return 0;
    }
    dust_cost(rarity_key)
}

/// 根据已解码卡组与卡牌库计算分析数据。
///
/// `lookup` 是 `cardsDb.getByDbf`。
pub fn analyze_deck<'a, F>(def: &DeckDefinitionLike, mut lookup: F) -> DeckAnalysis
where
    F: FnMut(i64) -> Option<&'a CardData>,
{
    let mut curve = vec![0i64; 8];
    let mut sideboard_curve = vec![0i64; 8];
    let mut types = DeckAnalysisTypes::default();
    let mut rarity = DeckAnalysisRarity::default();
    let mut dust = 0i64;
    let mut sideboard_dust = 0i64;
    let mut sideboard_cards = 0i64;
    let mut unknown_cards = 0i64;
    let mut runes = DeckRunes::default();

    let mut add_card = |dbf_id: i64, count: i64, sideboard: bool, lookup: &mut F| {
        let n = count.max(0);
        if n == 0 {
            return;
        }
        if sideboard {
            sideboard_cards += n;
        }
        let Some(c) = lookup(dbf_id) else {
            unknown_cards += n;
            return;
        };
        let bucket = mana_curve_bucket(c.cost);
        curve[bucket] += n;
        if sideboard {
            sideboard_curve[bucket] += n;
        }
        match c.type_upper().as_str() {
            "MINION" => types.minion += n,
            "SPELL" => types.spell += n,
            "WEAPON" => types.weapon += n,
            "LOCATION" => types.location += n,
            _ => {}
        }
        let r = c.rarity.as_deref().unwrap_or("").to_ascii_uppercase();
        match r.as_str() {
            "COMMON" => rarity.common += n,
            "RARE" => rarity.rare += n,
            "EPIC" => rarity.epic += n,
            "LEGENDARY" => rarity.legendary += n,
            _ => {}
        }
        let cost = dust_of(c, &r) * n;
        dust += cost;
        if sideboard {
            sideboard_dust += cost;
        }
        if let Some(rc) = &c.rune_cost {
            runes.blood = runes.blood.max(rc.blood.unwrap_or(0.0) as i64);
            runes.frost = runes.frost.max(rc.frost.unwrap_or(0.0) as i64);
            runes.unholy = runes.unholy.max(rc.unholy.unwrap_or(0.0) as i64);
        }
    };

    for (dbf_id, count) in &def.cards {
        add_card(*dbf_id, *count, false, &mut lookup);
    }
    for (dbf_id, count) in &def.sideboards {
        add_card(*dbf_id, *count, true, &mut lookup);
    }

    DeckAnalysis {
        curve,
        types,
        rarity,
        dust,
        runes,
        // TS：`unknownCards` 恒写出（不是可选展开），这里同样恒给值
        unknown_cards: Some(unknown_cards),
        sideboard: (sideboard_cards != 0).then_some(DeckAnalysisSideboard {
            cards: sideboard_cards,
            curve: sideboard_curve,
            dust: sideboard_dust,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::RuneCost;

    fn card(dbf: i64, cost: f64, ty: &str, rarity: &str, set: &str) -> CardData {
        CardData {
            id: format!("C{dbf}"),
            dbf_id: dbf,
            name: format!("卡{dbf}"),
            cost,
            card_type: Some(ty.into()),
            rarity: Some(rarity.into()),
            set: Some(set.into()),
            ..CardData::default()
        }
    }

    #[test]
    fn curve_buckets_clamp_at_seven() {
        assert_eq!(mana_curve_bucket(0.0), 0);
        assert_eq!(mana_curve_bucket(6.9), 6);
        assert_eq!(mana_curve_bucket(7.0), 7);
        assert_eq!(mana_curve_bucket(25.0), 7);
        assert_eq!(mana_curve_bucket(-3.0), 0);
        assert_eq!(mana_curve_bucket(f64::NAN), 0);
        assert_eq!(
            picks_to_curve(&[0.0, 7.0, 9.0]),
            vec![1, 0, 0, 0, 0, 0, 0, 2]
        );
    }

    #[test]
    fn analysis_sums_main_deck_and_sideboard() {
        let cards = [
            card(1, 2.0, "MINION", "COMMON", "TITANS"),
            card(2, 9.0, "SPELL", "LEGENDARY", "TITANS"),
            card(3, 1.0, "WEAPON", "RARE", "CORE"),
        ];
        let def = DeckDefinitionLike {
            cards: vec![(1, 2), (2, 1)],
            sideboards: vec![(3, 3)],
        };
        let out = analyze_deck(&def, |dbf| cards.iter().find(|c| c.dbf_id == dbf));
        assert_eq!(out.curve, vec![0, 3, 2, 0, 0, 0, 0, 1]);
        assert_eq!(out.types.minion, 2);
        assert_eq!(out.types.spell, 1);
        assert_eq!(out.types.weapon, 3);
        assert_eq!(out.rarity.legendary, 1);
        // CORE 免尘，武器不计
        assert_eq!(out.dust, 2 * 40 + 1600);
        let sb = out.sideboard.expect("sideboard");
        assert_eq!(sb.cards, 3);
        assert_eq!(sb.dust, 0);
        assert_eq!(sb.curve, vec![0, 3, 0, 0, 0, 0, 0, 0]);
        assert_eq!(out.unknown_cards, Some(0));
    }

    #[test]
    fn unknown_cards_are_excluded_from_curve() {
        let def = DeckDefinitionLike {
            cards: vec![(42, 2)],
            sideboards: vec![],
        };
        let out = analyze_deck(&def, |_| None);
        assert_eq!(out.unknown_cards, Some(2));
        assert_eq!(out.curve, vec![0; 8], "未知卡不得按 0 费入桶");
        assert_eq!(out.dust, 0);
        assert!(out.sideboard.is_none());
    }

    #[test]
    fn runes_take_component_max_including_sideboard() {
        let mut dk = card(1, 3.0, "MINION", "EPIC", "TITANS");
        dk.rune_cost = Some(RuneCost {
            blood: Some(2.0),
            frost: Some(0.0),
            unholy: Some(0.0),
        });
        let mut dk2 = card(2, 4.0, "SPELL", "RARE", "TITANS");
        dk2.rune_cost = Some(RuneCost {
            blood: Some(1.0),
            frost: Some(1.0),
            unholy: Some(0.0),
        });
        let cards = [dk, dk2];
        let def = DeckDefinitionLike {
            cards: vec![(1, 1)],
            sideboards: vec![(2, 1)],
        };
        let out = analyze_deck(&def, |dbf| cards.iter().find(|c| c.dbf_id == dbf));
        assert_eq!(out.runes.blood, 2);
        assert_eq!(out.runes.frost, 1);
        assert_eq!(out.runes.unholy, 0);
    }

    #[test]
    fn zero_and_negative_counts_are_ignored() {
        let cards = [card(1, 2.0, "MINION", "COMMON", "TITANS")];
        let def = DeckDefinitionLike {
            cards: vec![(1, 0), (1, -5)],
            sideboards: vec![],
        };
        let out = analyze_deck(&def, |dbf| cards.iter().find(|c| c.dbf_id == dbf));
        assert_eq!(out.curve, vec![0; 8]);
        assert_eq!(out.dust, 0);
    }
}
