//! 同 build CardDefs 的 CRAFTABLE_OUTPUT_POWER 组件事实及官方已说明的来源约束。
//! 未命名标签和未公开的排斥组合不参与推断；Rajh 有独立池，明确保留未知。

use indexmap::IndexMap;
use serde::Deserialize;

use crate::card_id::strip_set_prefix;
use crate::types::AssembleComponentVM;

use super::data::RuleLoader;
use super::gen_pool::GenPoolFilter;
use super::meta::{rule_table, RuleMetaError, RuleTable};

pub const SCHEMA: &str = "hearthmate.rules.assemble/1";
const FILE: &str = "assemble.json";

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AssembleRule {
    pub primary: GenPoolFilter,
    pub secondary: GenPoolFilter,
    pub end_of_turn: bool,
    /// Mismatcher 明写两半费用，覆盖一般的主半费用至 +2 规则。
    pub independent_cost: bool,
    pub unknown: bool,
}

#[derive(Debug, Clone, Default)]
pub struct AssembleTables {
    pub components: IndexMap<String, AssembleComponentVM>,
    rules: IndexMap<String, AssembleRule>,
    pub game_build: String,
    src: String,
    rules_src: String,
    verified: Option<String>,
}

impl AssembleTables {
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        if file.is_none() {
            return Self::default();
        }
        let value = file.as_ref();
        let text = |key| {
            value
                .and_then(|v| v.get(key))
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        Self {
            components: loader.typed_record(
                FILE,
                "components",
                value.and_then(|v| v.get("components")),
            ),
            rules: loader.typed_record(FILE, "rules", value.and_then(|v| v.get("rules"))),
            game_build: text("gameBuild"),
            src: text("src"),
            rules_src: text("rulesSource"),
            verified: Some(text("verified")),
        }
    }

    pub fn rule(&self, id: &str) -> Option<&AssembleRule> {
        self.rules
            .get(id)
            .or_else(|| self.rules.get(strip_set_prefix(id)))
    }

    pub(super) fn rule_tables(&self, game_build: &str) -> Vec<Result<RuleTable, RuleMetaError>> {
        let Some(verified) = self.verified.as_deref() else {
            return Vec::new();
        };
        vec![
            rule_table(
                "ASSEMBLE_COMPONENTS",
                &self.src,
                verified,
                self.components.keys().cloned(),
                None,
                None,
                game_build,
            ),
            rule_table(
                "ASSEMBLE_SOURCES",
                &self.rules_src,
                verified,
                self.rules.keys().cloned(),
                None,
                None,
                game_build,
            ),
        ]
    }
}
