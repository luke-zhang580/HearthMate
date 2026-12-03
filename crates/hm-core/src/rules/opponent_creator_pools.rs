//! 对手手牌创建者候选池白名单（`data/rules/opponentCreatorPools.json`，见 AR-05）。
//!
//! 取代旧的编译期内嵌 `.txt`：由 [`crate::rules::RuleSet`] 在运行期统一装载，
//! 并纳入 `rule_tables` 卡号存在性校验。

use indexmap::IndexSet;

use crate::card_id::strip_set_prefix;

use super::data::RuleLoader;
#[cfg(any(test, feature = "test-support"))]
use super::data::TableSource;
#[cfg(any(test, feature = "test-support"))]
use super::meta::{rule_table, RuleMetaError, RuleTable};

pub(super) const FILE: &str = "opponentCreatorPools.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.opponentCreatorPools/1";

/// 固定费用手牌生成来源白名单（按施放方与动作类型分类）。
#[derive(Debug, Clone, Default)]
struct FixedCostHandProducts {
    any_play: IndexSet<String>,
    my_play: IndexSet<String>,
    opp_trigger: IndexSet<String>,
    opp_location: IndexSet<String>,
    opp_play: IndexSet<String>,
}

/// 对手手牌创建者候选池来源表。
#[derive(Debug, Clone, Default)]
pub struct OpponentCreatorPoolTables {
    sources: IndexSet<String>,
    fixed_cost_hand_products: FixedCostHandProducts,
    #[cfg(any(test, feature = "test-support"))]
    source: Option<TableSource>,
}

impl OpponentCreatorPoolTables {
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();
        let sources = loader.string_set_noted(FILE, "sources", raw.and_then(|v| v.get("sources")));
        let fixed_obj = loader.object_section(
            FILE,
            "fixedCostHandProducts",
            raw.and_then(|v| v.get("fixedCostHandProducts")),
        );
        let fixed_cost_hand_products = FixedCostHandProducts {
            any_play: loader.string_set_noted(
                FILE,
                "fixedCostHandProducts.anyPlay",
                fixed_obj.and_then(|m| m.get("anyPlay")),
            ),
            my_play: loader.string_set_noted(
                FILE,
                "fixedCostHandProducts.myPlay",
                fixed_obj.and_then(|m| m.get("myPlay")),
            ),
            opp_trigger: loader.string_set_noted(
                FILE,
                "fixedCostHandProducts.oppTrigger",
                fixed_obj.and_then(|m| m.get("oppTrigger")),
            ),
            opp_location: loader.string_set_noted(
                FILE,
                "fixedCostHandProducts.oppLocation",
                fixed_obj.and_then(|m| m.get("oppLocation")),
            ),
            opp_play: loader.string_set_noted(
                FILE,
                "fixedCostHandProducts.oppPlay",
                fixed_obj.and_then(|m| m.get("oppPlay")),
            ),
        };
        if let Some(doc) = raw {
            loader.verified_noted(FILE, None, Some(doc));
        }
        Self {
            sources,
            fixed_cost_hand_products,
            #[cfg(any(test, feature = "test-support"))]
            source: raw.map(|doc| TableSource::of(doc, Some(doc))),
        }
    }

    /// 精确卡号或剥去系列前缀后的卡号是否在白名单中。
    #[must_use]
    pub fn contains(&self, card_id: &str) -> bool {
        self.sources.contains(card_id) || self.sources.contains(strip_set_prefix(card_id))
    }

    pub(crate) fn is_fixed_cost_any_play(&self, id: &str) -> bool {
        self.fixed_cost_hand_products.any_play.contains(id)
    }

    pub(crate) fn is_fixed_cost_my_play(&self, id: &str) -> bool {
        self.fixed_cost_hand_products.my_play.contains(id)
    }

    pub(crate) fn is_fixed_cost_opp_trigger(&self, id: &str) -> bool {
        self.fixed_cost_hand_products.opp_trigger.contains(id)
    }

    pub(crate) fn is_fixed_cost_opp_location(&self, id: &str) -> bool {
        self.fixed_cost_hand_products.opp_location.contains(id)
    }

    pub(crate) fn is_fixed_cost_opp_play(&self, id: &str) -> bool {
        self.fixed_cost_hand_products.opp_play.contains(id)
    }

    /// 外置白名单（测试与规则表校验用）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn sources(&self) -> &IndexSet<String> {
        &self.sources
    }

    /// 规则表登记。
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn rule_tables(&self) -> Vec<Result<RuleTable, RuleMetaError>> {
        let Some(source) = &self.source else {
            return Vec::new();
        };
        let mut tables = vec![rule_table(
            "OPPONENT_CREATOR_POOLS",
            &source.src,
            &source.verified,
            self.sources.iter().cloned(),
            None,
            &source.game_build,
        )];
        let fixed_ids: IndexSet<String> = self
            .fixed_cost_hand_products
            .any_play
            .iter()
            .chain(&self.fixed_cost_hand_products.my_play)
            .chain(&self.fixed_cost_hand_products.opp_trigger)
            .chain(&self.fixed_cost_hand_products.opp_location)
            .chain(&self.fixed_cost_hand_products.opp_play)
            .cloned()
            .collect();
        if !fixed_ids.is_empty() {
            tables.push(rule_table(
                "FIXED_COST_HAND_PRODUCTS",
                &source.src,
                &source.verified,
                fixed_ids,
                None,
                &source.game_build,
            ));
        }
        tables
    }
}

#[cfg(test)]
mod tests {
    use indexmap::IndexMap;

    use super::{OpponentCreatorPoolTables, FILE, SCHEMA};
    use crate::rules::data::RuleLoader;

    #[test]
    fn loads_sources_and_matches_stripped_prefix() {
        let doc = format!(
            r#"{{"schema":"{SCHEMA}","gameBuild":"256589","src":"t","verified":"2026-11-20","sources":["AT_007","CORE_EX1_001"]}}"#
        );
        let mut loader = RuleLoader::from_texts(IndexMap::from([(FILE.to_owned(), doc)]));
        let tables = OpponentCreatorPoolTables::load(&mut loader);
        assert!(loader.issues().is_empty(), "{:?}", loader.issues());
        assert!(tables.contains("AT_007"));
        assert!(tables.contains("CORE_AT_007"));
        assert!(tables.contains("CORE_EX1_001"));
        assert!(!tables.contains("EX1_002"));
        let registered = tables.rule_tables();
        assert_eq!(registered.len(), 1);
        assert_eq!(
            registered[0].as_ref().expect("table").ids,
            ["AT_007", "CORE_EX1_001"]
        );
    }
}
