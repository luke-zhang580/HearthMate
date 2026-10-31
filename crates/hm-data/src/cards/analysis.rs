//! 卡组分析（`archive/electron-ts:src/main/deckAnalysis.ts`）。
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
//! | `DeckDefinition`（`archive/electron-ts:src/main/deckstring.ts`） | [`DeckDefinitionLike`]（只要用得上的三个字段） |
//!
//! 输出结构用 `hm_core::types::DeckAnalysis`（契约，`analyze-deck` IPC 直出）。

use super::{type_upper, CardData};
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
/// 不直接依赖 `hm_core::deckstring::DeckDefinition`：调用方（`hm-app` 的 `ipc::deck`）
/// 自己把字段搬过来。`From<&DeckDefinition>` 至今未加（TD-09 登记，不影响行为）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeckDefinitionLike {
    /// `[dbfId, count]`。
    pub cards: Vec<(i64, i64)>,
    /// 备牌区 `[dbfId, count]`（TS 的 `sideboards[].card` / `.count`）。
    pub sideboards: Vec<(i64, i64)>,
}

/// 卡组分析 / 竞技场已选牌：0–6 各一桶，7+ 进索引 7；非法或负费按 0。
///
/// 实现只有一份，在 `hm_core::deck_rules`（= `hm_contract::deck_rules`，M-05）：渲染层组卡器的草稿曲线
/// （hm-ui）调的是同一个函数。这里重导出，`hm_data::cards::analysis::mana_curve_bucket` 旧路径照旧可用。
pub use hm_core::deck_rules::mana_curve_bucket;

/// 一组费用 → 0–7+ 八档法力曲线（TS `src/shared/curve.ts` 的 `picksToCurve`，与卡组分析 `curve` 同桶
/// [`mana_curve_bucket`]）。竞技场页已选牌曲线由宿主按它算好随行下发（WASM 批 1，`ArenaRunRow.curve`）。
#[must_use]
pub fn mana_curve(costs: impl IntoIterator<Item = f64>) -> Vec<i64> {
    let mut curve = vec![0_i64; 8];
    for cost in costs {
        curve[mana_curve_bucket(cost)] += 1;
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
        let bucket = mana_curve_bucket(c.cost as f64);
        curve[bucket] += n;
        if sideboard {
            sideboard_curve[bucket] += n;
        }
        match type_upper(c).as_str() {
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
            runes.blood = runes.blood.max(rc.blood);
            runes.frost = runes.frost.max(rc.frost);
            runes.unholy = runes.unholy.max(rc.unholy);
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

    fn card(dbf: i64, cost: i64, ty: &str, rarity: &str, set: &str) -> CardData {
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
    fn analysis_sums_main_deck_and_sideboard() {
        let cards = [
            card(1, 2, "MINION", "COMMON", "TITANS"),
            card(2, 9, "SPELL", "LEGENDARY", "TITANS"),
            card(3, 1, "WEAPON", "RARE", "CORE"),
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
        let mut dk = card(1, 3, "MINION", "EPIC", "TITANS");
        dk.rune_cost = Some(RuneCost {
            blood: 2,
            frost: 0,
            unholy: 0,
        });
        let mut dk2 = card(2, 4, "SPELL", "RARE", "TITANS");
        dk2.rune_cost = Some(RuneCost {
            blood: 1,
            frost: 1,
            unholy: 0,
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
        let cards = [card(1, 2, "MINION", "COMMON", "TITANS")];
        let def = DeckDefinitionLike {
            cards: vec![(1, 0), (1, -5)],
            sideboards: vec![],
        };
        let out = analyze_deck(&def, |dbf| cards.iter().find(|c| c.dbf_id == dbf));
        assert_eq!(out.curve, vec![0; 8]);
        assert_eq!(out.dust, 0);
    }

    /// WASM 批 1：`mana_curve` 与 TS `picksToCurve` 同一组输入（`src/test/sharedModules.test.ts` 的法力曲线用例）。
    #[test]
    fn mana_curve_matches_ts_picks_to_curve() {
        assert_eq!(
            mana_curve([0.0, 1.0, 1.0, 6.0, 7.0, 25.0, -1.0]),
            vec![2, 2, 0, 0, 0, 0, 1, 2]
        );
        assert_eq!(mana_curve(std::iter::empty()), vec![0; 8]);
        assert_eq!(
            mana_curve([f64::NAN, 7.5, 3.9]),
            vec![1, 0, 0, 1, 0, 0, 0, 1]
        );
    }
}
