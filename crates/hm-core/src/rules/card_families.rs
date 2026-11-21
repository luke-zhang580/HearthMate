//! 固定卡牌家族表（`data/rules/cardFamilies.json`，见 TRK-07）：
//! 碎裂法术两半（`shatterFamilies`）与发掘宝藏 / 职业传说 / 随机发掘英雄技能。

use indexmap::{IndexMap, IndexSet};

use crate::card_id::strip_set_prefix;

use super::data::RuleLoader;
#[cfg(any(test, feature = "test-support"))]
use super::data::TableSource;
#[cfg(any(test, feature = "test-support"))]
use super::meta::{rule_table, RuleMetaError, RuleTable};

pub(super) const FILE: &str = "cardFamilies.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.cardFamilies/1";

/// 固定卡牌家族规则表。
#[derive(Debug, Clone, Default)]
pub struct CardFamilyTables {
    /// `[主法术, 左半, 右半]`。
    shatter_families: Vec<[String; 3]>,
    /// 1～3 档（普通 / 稀有 / 史诗）宝藏卡号列表。
    excavate_treasures: Vec<Vec<String>>,
    /// 职业码（大写英文，如 `"MAGE"`）→ 4 档传说宝藏卡号。
    excavate_legendaries: IndexMap<String, String>,
    /// 4 档可挖掘任意职业传说的英雄技能卡号。
    excavate_random_hero_powers: IndexSet<String>,
    /// 竞技场选牌联动中可向己方手牌提供敌方指向法术的生成来源卡号。
    enemy_target_spell_suppliers: IndexSet<String>,
    #[cfg(any(test, feature = "test-support"))]
    source: Option<TableSource>,
}

impl CardFamilyTables {
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();
        let mut shatter_families = Vec::new();
        if let Some(list) = loader.array_section(
            FILE,
            "shatterFamilies",
            raw.and_then(|v| v.get("shatterFamilies")),
        ) {
            for (idx, item) in list.iter().enumerate() {
                let parsed = item.as_array().and_then(|arr| {
                    if arr.len() != 3 {
                        return None;
                    }
                    let mut out = Vec::with_capacity(3);
                    for elem in arr {
                        let s = elem.as_str().filter(|s| !s.is_empty())?;
                        out.push(s.to_owned());
                    }
                    <[String; 3]>::try_from(out).ok()
                });
                match parsed {
                    Some(triple) => shatter_families.push(triple),
                    None => loader.note(
                        FILE,
                        format!("段 shatterFamilies[{idx}] 应为 3 元非空字符串数组，已丢弃"),
                    ),
                }
            }
        }
        let mut excavate_treasures = Vec::new();
        if let Some(list) = loader.array_section(
            FILE,
            "excavateTreasures",
            raw.and_then(|v| v.get("excavateTreasures")),
        ) {
            for (idx, tier) in list.iter().enumerate() {
                let parsed = tier.as_array().and_then(|arr| {
                    let mut ids = Vec::with_capacity(arr.len());
                    for elem in arr {
                        let s = elem.as_str().filter(|s| !s.is_empty())?;
                        ids.push(s.to_owned());
                    }
                    (!ids.is_empty()).then_some(ids)
                });
                match parsed {
                    Some(ids) => excavate_treasures.push(ids),
                    None => loader.note(
                        FILE,
                        format!("段 excavateTreasures[{idx}] 应为非空字符串数组，已丢弃"),
                    ),
                }
            }
        }
        let excavate_legendaries = loader.string_record_noted(
            FILE,
            "excavateLegendaries",
            raw.and_then(|v| v.get("excavateLegendaries")),
        );
        let excavate_random_hero_powers = loader.string_set_noted(
            FILE,
            "excavateRandomHeroPowers",
            raw.and_then(|v| v.get("excavateRandomHeroPowers")),
        );
        let enemy_target_spell_suppliers = loader.string_set_noted(
            FILE,
            "enemyTargetSpellSuppliers",
            raw.and_then(|v| v.get("enemyTargetSpellSuppliers")),
        );
        if let Some(doc) = raw {
            loader.verified_noted(FILE, None, Some(doc));
        }
        Self {
            shatter_families,
            excavate_treasures,
            excavate_legendaries,
            excavate_random_hero_powers,
            enemy_target_spell_suppliers,
            #[cfg(any(test, feature = "test-support"))]
            source: raw.map(|doc| TableSource::of(doc, Some(doc))),
        }
    }

    #[must_use]
    pub fn shatter_families(&self) -> &[[String; 3]] {
        &self.shatter_families
    }

    #[must_use]
    pub fn is_shatter_member(&self, card_id: &str) -> bool {
        let base = strip_set_prefix(card_id);
        self.shatter_families
            .iter()
            .any(|family| family.iter().any(|id| id == base))
    }

    #[must_use]
    pub fn excavate_tier_treasures(&self, tier: i64) -> &[String] {
        tier.checked_sub(1)
            .and_then(|idx| usize::try_from(idx).ok())
            .and_then(|idx| self.excavate_treasures.get(idx))
            .map_or(&[], Vec::as_slice)
    }

    #[must_use]
    pub fn excavate_legendaries(&self) -> &IndexMap<String, String> {
        &self.excavate_legendaries
    }

    #[must_use]
    pub fn is_excavate_random_hero_power(&self, card_id: &str) -> bool {
        self.excavate_random_hero_powers.contains(card_id)
    }

    #[must_use]
    pub fn is_enemy_target_spell_supplier(&self, card_id: &str) -> bool {
        self.enemy_target_spell_suppliers
            .contains(strip_set_prefix(card_id))
    }

    /// 返回全部发掘宝藏与传说奖励卡号（供前端静态衍生物去重）。
    #[must_use]
    pub fn all_excavate_reward_ids(&self) -> Vec<String> {
        self.excavate_treasures
            .iter()
            .flatten()
            .chain(self.excavate_legendaries.values())
            .cloned()
            .collect()
    }

    /// 规则表登记。
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn rule_tables(&self) -> Vec<Result<RuleTable, RuleMetaError>> {
        let Some(source) = &self.source else {
            return Vec::new();
        };
        let shatter_ids: IndexSet<String> =
            self.shatter_families.iter().flatten().cloned().collect();
        let excavate_ids: IndexSet<String> = self
            .excavate_treasures
            .iter()
            .flatten()
            .chain(self.excavate_legendaries.values())
            .cloned()
            .collect();
        let mut tables = Vec::new();
        if !shatter_ids.is_empty() {
            tables.push(rule_table(
                "SHATTER_FAMILIES",
                &source.src,
                &source.verified,
                shatter_ids,
                None,
                &source.game_build,
            ));
        }
        if !excavate_ids.is_empty() {
            tables.push(rule_table(
                "EXCAVATE_REWARDS",
                &source.src,
                &source.verified,
                excavate_ids,
                None,
                &source.game_build,
            ));
        }
        if !self.excavate_random_hero_powers.is_empty() {
            tables.push(rule_table(
                "EXCAVATE_RANDOM_HERO_POWERS",
                &source.src,
                &source.verified,
                self.excavate_random_hero_powers.iter().cloned(),
                None,
                &source.game_build,
            ));
        }
        if !self.enemy_target_spell_suppliers.is_empty() {
            tables.push(rule_table(
                "ENEMY_TARGET_SPELL_SUPPLIERS",
                &source.src,
                &source.verified,
                self.enemy_target_spell_suppliers.iter().cloned(),
                None,
                &source.game_build,
            ));
        }
        tables
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excavate_tier_treasures_handles_extreme_and_out_of_range_tiers() {
        let families = CardFamilyTables {
            excavate_treasures: vec![vec!["T1_A".to_owned()], vec!["T2_A".to_owned()]],
            ..CardFamilyTables::default()
        };
        assert_eq!(families.excavate_tier_treasures(i64::MIN), &[] as &[String]);
        assert_eq!(families.excavate_tier_treasures(0), &[] as &[String]);
        assert_eq!(families.excavate_tier_treasures(1), &["T1_A".to_string()]);
        assert_eq!(families.excavate_tier_treasures(2), &["T2_A".to_string()]);
        assert_eq!(families.excavate_tier_treasures(3), &[] as &[String]);
    }
}
