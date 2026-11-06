//! 同 build CardDefs 的 CRAFTABLE_OUTPUT_POWER 组件事实及官方已说明的来源约束。
//! 未命名标签和未公开的排斥组合不参与推断；Rajh 有独立池，明确保留未知。

use indexmap::IndexMap;
use serde::Deserialize;

use crate::card_id::strip_set_prefix;
use crate::types::AssembleComponentVM;
use crate::types::{AffectKind, DynamicRelatedKind};

use super::data::RuleLoader;
use super::gen_pool::GenPoolFilter;
use super::meta::{rule_table, RuleMetaError, RuleTable};

pub const SCHEMA: &str = "hearthmate.rules.assemble/1";
const FILE: &str = "assemble.json";

/// Explicitly reviewed contributions, never inferred from localized card text.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum AssembleRelation {
    Printed,
    Pool {
        filter: Box<GenPoolFilter>,
        presentation: DynamicRelatedKind,
        #[serde(default)]
        affect: Option<AffectKind>,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AssembleRelations {
    pub halves: [Vec<AssembleRelation>; 2],
    pub static_half: Option<u8>,
}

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
    relation_overrides: IndexMap<String, AssembleRelations>,
    relations_reviewed: bool,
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
        let raw_relations = value.and_then(|v| v.get("relationOverrides"));
        let components: IndexMap<String, AssembleComponentVM> =
            loader.typed_record(FILE, "components", value.and_then(|v| v.get("components")));
        let relation_overrides: IndexMap<String, AssembleRelations> =
            loader.typed_record(FILE, "relationOverrides", raw_relations);
        let relations_valid = raw_relations
            .and_then(serde_json::Value::as_object)
            .is_some_and(|raw| raw.len() == relation_overrides.len())
            && relation_overrides
                .keys()
                .all(|id| components.contains_key(id))
            && relation_overrides
                .values()
                .all(|r| r.static_half.is_none_or(|n| matches!(n, 1 | 2)));
        if !relations_valid {
            loader.note(FILE, "拼装关联映射无效，已停用半段关联查询".to_owned());
        }
        Self {
            components,
            rules: loader.typed_record(FILE, "rules", value.and_then(|v| v.get("rules"))),
            game_build: text("gameBuild"),
            src: text("src"),
            rules_src: text("rulesSource"),
            verified: Some(text("verified")),
            relation_overrides,
            // Updating CardDefs invalidates the review of the default lower-half routing.
            relations_reviewed: relations_valid
                && !text("sourceSha256").is_empty()
                && text("gameBuild") == text("relationsGameBuild")
                && text("sourceSha256") == text("relationsSourceSha256"),
        }
    }

    pub fn relations_reviewed(&self, id: &str) -> bool {
        self.relations_reviewed && self.components.contains_key(id)
    }

    pub fn relation_override(&self, id: &str) -> Option<&AssembleRelations> {
        self.relation_overrides.get(id)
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
