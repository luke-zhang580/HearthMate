//! 同 build CardDefs 的 CRAFTABLE_OUTPUT_POWER 组件事实及官方已说明的来源约束。
//! 未命名标签和未公开的排斥组合不参与推断；Rajh 有独立池，明确保留未知。

use indexmap::IndexMap;
use serde::Deserialize;

use crate::card_id::strip_set_prefix;
use hm_contract::types::AssembleComponentVM;
use hm_contract::types::{AffectKind, DynamicRelatedKind};

use super::data::RuleLoader;
#[cfg(any(test, feature = "test-support"))]
use super::data::TableSource;
use super::gen_pool::GenPoolFilter;
#[cfg(any(test, feature = "test-support"))]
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
    /// 半段池就是该组件自己在 `genPool.json` 里的一支分支（按 `label`）：过滤器只在生成池表写一份
    /// （`DINO_434` 的 1 费随从 / 法术两支）。装表时核对分支存在，找不到则留痕、该半段不出。
    GenPoolBranch {
        branch: String,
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
    /// 允许为拼装随从贡献协同高亮的半段列表（`1` / `2`）；缺省默认 `[2]`（对齐 Firestone `DEFAULT_ASSEMBLE_HALVES.highlight`）。
    #[serde(default)]
    pub highlight_halves: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AssembleRule {
    /// 卡面上的主体条件（Firestone `BODY_RULES`），只在没有观测统计时用。
    pub primary: GenPoolFilter,
    /// 卡面上的组件条件（Firestone `PART_RULES`），有统计时也过一遍。
    pub secondary: GenPoolFilter,
    /// 没有统计时主体只取“回合结束时”触发的随从。
    pub end_of_turn: bool,
    /// 没有可靠卡面条件（拉基的精选池）：没有统计时整块不出。
    pub unknown: bool,
}

#[derive(Debug, Clone, Default)]
pub struct AssembleTables {
    pub components: IndexMap<String, AssembleComponentVM>,
    rules: IndexMap<String, AssembleRule>,
    pub game_build: String,
    /// 登记头 `(components 段, rules 段)`：`src` / `rulesSource` 各一，核对日期共用；文件没装上时为 `None`：表不登记。
    #[cfg(any(test, feature = "test-support"))]
    sources: Option<(TableSource, TableSource)>,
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
            && relation_overrides.values().all(|r| {
                r.static_half.is_none_or(|n| matches!(n, 1 | 2))
                    && r.highlight_halves
                        .as_ref()
                        .is_none_or(|hs| hs.iter().all(|n| matches!(n, 1 | 2)))
            });
        if !relations_valid {
            loader.note(FILE, "拼装关联映射无效，已停用半段关联查询".to_owned());
        }
        // Updating CardDefs invalidates the review of the default lower-half routing.
        let stamps_current = !text("sourceSha256").is_empty()
            && text("gameBuild") == text("relationsGameBuild")
            && text("sourceSha256") == text("relationsSourceSha256");
        if relations_valid && !stamps_current {
            loader.note(
                FILE,
                "拼装关联的审阅戳与组件来源不一致，已停用半段关联查询（复审 relationOverrides 后更新 \
                 relationsGameBuild / relationsSourceSha256）"
                    .to_owned(),
            );
        }
        loader.verified_noted(FILE, None, value);
        Self {
            components,
            rules: loader.typed_record(FILE, "rules", value.and_then(|v| v.get("rules"))),
            game_build: text("gameBuild"),
            #[cfg(any(test, feature = "test-support"))]
            sources: value.map(|doc| {
                let components = TableSource::of(doc, Some(doc));
                let rules = TableSource {
                    src: text("rulesSource"),
                    ..components.clone()
                };
                (components, rules)
            }),
            relation_overrides,
            relations_reviewed: relations_valid && stamps_current,
        }
    }

    pub fn relations_reviewed(&self, id: &str) -> bool {
        self.relations_reviewed && self.components.contains_key(id)
    }

    pub fn relation_override(&self, id: &str) -> Option<&AssembleRelations> {
        self.relation_overrides.get(id)
    }

    /// `kind: genPoolBranch` 的半段在生成池表里找不到「该组件的那支分支」的，返回 `组件[label]`
    /// （`RuleSet` 装完两张表后核对并留痕）。
    pub(super) fn unresolved_gen_pool_branches(
        &self,
        gen_pool: &super::gen_pool::GenPoolTables,
    ) -> Vec<String> {
        let mut missing = Vec::new();
        for (id, relations) in &self.relation_overrides {
            for relation in relations.halves.iter().flatten() {
                let AssembleRelation::GenPoolBranch { branch, .. } = relation else {
                    continue;
                };
                let found = gen_pool
                    .gen_pool_of(id)
                    .and_then(|f| f.branches.as_deref())
                    .is_some_and(|branches| branches.iter().any(|b| &b.label == branch));
                if !found {
                    missing.push(format!("{id}[{branch}]"));
                }
            }
        }
        missing
    }

    pub fn rule(&self, id: &str) -> Option<&AssembleRule> {
        self.rules
            .get(id)
            .or_else(|| self.rules.get(strip_set_prefix(id)))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn rule_tables(&self) -> Vec<Result<RuleTable, RuleMetaError>> {
        let Some((components, rules)) = &self.sources else {
            return Vec::new();
        };
        vec![
            rule_table(
                "ASSEMBLE_COMPONENTS",
                &components.src,
                &components.verified,
                self.components.keys().cloned(),
                None,
                &components.game_build,
            ),
            rule_table(
                "ASSEMBLE_SOURCES",
                &rules.src,
                &rules.verified,
                self.rules.keys().cloned(),
                None,
                &rules.game_build,
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::{FILE, SCHEMA};
    use crate::rules::RuleSet;

    fn load(relations_build: &str) -> RuleSet {
        let text = serde_json::json!({
            "schema": SCHEMA,
            "gameBuild": "256589",
            "verified": "2026-11-04",
            "sourceSha256": "abc",
            "relationsGameBuild": relations_build,
            "relationsSourceSha256": "abc",
            "components": {"TIME_037": {"en": ["a", "b"], "zh": ["甲", "乙"]}},
            "relationOverrides": {"TIME_037": {"halves": [[{"kind": "printed"}], []]}}
        });
        RuleSet::from_texts(&[(FILE.to_owned(), text.to_string())].into())
    }

    fn notes(rules: &RuleSet) -> Vec<&str> {
        rules
            .rule_data_issues()
            .iter()
            .filter(|i| i.file == FILE)
            .map(|i| i.reason.as_str())
            .collect()
    }

    /// a refreshed component source without a re-review switches the
    /// per-half relations off and says so, instead of silently dropping pools.
    #[test]
    fn stale_review_stamps_are_noted() {
        let current = load("256589");
        assert!(current.assemble().relations_reviewed("TIME_037"));
        assert!(notes(&current).is_empty(), "{:?}", notes(&current));
        let stale = load("256000");
        assert!(!stale.assemble().relations_reviewed("TIME_037"));
        let noted = notes(&stale);
        assert_eq!(noted.len(), 1, "{noted:?}");
        assert!(noted[0].contains("审阅戳"), "{noted:?}");
    }

    /// `kind: genPoolBranch` 的半段要能在生成池表里找到该组件的那支分支；
    /// 找不到的留痕（该半段不出），找得到的不留痕。
    #[test]
    fn gen_pool_branch_references_are_checked_against_the_gen_pool_table() {
        let assemble = serde_json::json!({
            "schema": SCHEMA,
            "gameBuild": "256589",
            "verified": "2026-11-04",
            "sourceSha256": "abc",
            "relationsGameBuild": "256589",
            "relationsSourceSha256": "abc",
            "components": {"DINO_434": {"en": ["a", "b"], "zh": ["甲", "乙"]}},
            "relationOverrides": {"DINO_434": {"halves": [
                [{"kind": "genPoolBranch", "branch": "minion", "presentation": "genpool"}],
                [{"kind": "genPoolBranch", "branch": "weapon", "presentation": "genpool"}]
            ]}}
        });
        let gen_pool = serde_json::json!({
            "schema": crate::rules::gen_pool::SCHEMA,
            "generated": {"src": "t", "verified": "2026-11-04", "rules": {}},
            "manual": {"src": "t", "verified": "2026-11-04", "rules": {
                "DINO_434": {"branches": [
                    {"label": "minion", "filter": {"anyClass": true, "cost": 1, "type": "MINION", "excludeSelf": false}},
                    {"label": "spell", "filter": {"anyClass": true, "cost": 1, "type": "SPELL", "excludeSelf": false}}
                ]}
            }}
        });
        let rules = RuleSet::from_texts(
            &[
                (FILE.to_owned(), assemble.to_string()),
                ("genPool.json".to_owned(), gen_pool.to_string()),
            ]
            .into(),
        );
        let noted = notes(&rules);
        assert_eq!(noted.len(), 1, "{noted:?}");
        assert!(
            noted[0].contains("DINO_434[weapon]") && !noted[0].contains("minion"),
            "{noted:?}"
        );
        assert!(rules.assemble().relations_reviewed("DINO_434"));
    }
}
