//! 每局一次（U-8）：卡牌 → 触发方式与“确定用掉”的证据要求（`data/rules/oncePerGame.json`）。
//!
//! 键为基础卡号，查询时剥 `CORE_` / `VAN_`，同名的旧核心版本共用一次。这里只有规则；
//! 谁在什么时候用掉记在 tracker 的每局一次账本里。

use indexmap::IndexMap;
use serde::Deserialize;

use crate::card_id::strip_set_prefix;

use super::data::RuleLoader;
#[cfg(any(test, feature = "test-support"))]
use super::data::TableSource;
#[cfg(any(test, feature = "test-support"))]
use super::meta::{rule_table, RuleExpect, RuleMetaError, RuleTable};

pub(super) const FILE: &str = "oncePerGame.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.oncePerGame/1";

/// 只有这个动作真正发生，才可能用掉。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OnceTrigger {
    /// 由该方从手牌打出且未被反制；被拉上场、召唤、复活、复制召唤都不算。
    Battlecry,
    /// 法术施放完成且未被反制。
    Cast,
}

/// 触发时还要哪个条件确定成立。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OnceCondition {
    /// 本局召唤过的其他龙不少于 n 条（打出与召唤都算，复审 H-34）。
    OtherDragonsSummoned(i64),
}

/// 什么证据算“确定用掉”。效果为空也算用掉（用户 2026-11-06 第四轮）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnceCertain {
    /// 触发即用掉。
    OnTrigger,
    /// 触发且条件确定成立。
    OnCondition(OnceCondition),
}

/// 一张“每局一次”卡的规则。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OncePerGameRule {
    pub trigger: OnceTrigger,
    pub certain: OnceCertain,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum RawCertain {
    OnTrigger,
    OnCondition,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawRule {
    trigger: OnceTrigger,
    certain: RawCertain,
    #[serde(default)]
    condition: Option<OnceCondition>,
}

impl RawRule {
    /// `certain` 与 `condition` 必须对应，多给或少给都算结构非法。
    fn resolve(self) -> Option<OncePerGameRule> {
        let certain = match (self.certain, self.condition) {
            (RawCertain::OnTrigger, None) => OnceCertain::OnTrigger,
            (RawCertain::OnCondition, Some(cond @ OnceCondition::OtherDragonsSummoned(n)))
                if n > 0 =>
            {
                OnceCertain::OnCondition(cond)
            }
            _ => return None,
        };
        Some(OncePerGameRule {
            trigger: self.trigger,
            certain,
        })
    }
}

/// 每局一次规则表。
#[derive(Debug, Clone, Default)]
pub struct OncePerGameTables {
    rules: IndexMap<String, OncePerGameRule>,
    /// 登记头；文件没装上时为 `None`：表不登记。
    #[cfg(any(test, feature = "test-support"))]
    source: Option<TableSource>,
}

impl OncePerGameTables {
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();
        let mut rules = IndexMap::new();
        for (key, obj) in
            loader.object_record_noted(FILE, "rules", raw.and_then(|v| v.get("rules")))
        {
            match serde_json::from_value::<RawRule>(serde_json::Value::Object(obj)) {
                Ok(rule) => match rule.resolve() {
                    Some(rule) => {
                        rules.insert(key, rule);
                    }
                    None => loader.note(
                        FILE,
                        format!("条目 {key} 的 certain 与 condition 不匹配，已丢弃"),
                    ),
                },
                Err(err) => loader.note(FILE, format!("条目 {key} 结构非法（{err}），已丢弃")),
            }
        }
        if let Some(doc) = raw {
            loader.verified_noted(FILE, None, Some(doc));
        }
        Self {
            rules,
            #[cfg(any(test, feature = "test-support"))]
            source: raw.map(|doc| TableSource::of(doc, Some(doc))),
        }
    }

    /// 外置表（整表只给用例核对；查询走 [`OncePerGameTables::once_per_game_of`]）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn rules(&self) -> &IndexMap<String, OncePerGameRule> {
        &self.rules
    }

    /// 查询卡 → 每局一次规则（id 归一化）。
    #[must_use]
    pub fn once_per_game_of(&self, card_id: &str) -> Option<OncePerGameRule> {
        self.rules.get(strip_set_prefix(card_id)).copied()
    }

    /// 规则表登记（C-12）。
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn rule_tables(&self) -> Vec<Result<RuleTable, RuleMetaError>> {
        let Some(source) = &self.source else {
            return Vec::new();
        };
        vec![rule_table(
            "ONCE_PER_GAME_RULES",
            &source.src,
            &source.verified,
            self.rules.keys().cloned(),
            Some(RuleExpect::text("(?i)once per game")),
            &source.game_build,
        )]
    }
}

#[cfg(test)]
mod tests {
    use indexmap::IndexMap;

    use super::{OnceCertain, OnceCondition, OncePerGameTables, OnceTrigger, FILE, SCHEMA};
    use crate::rules::data::RuleLoader;

    fn load(rules: &str) -> (OncePerGameTables, usize) {
        let text =
            format!(r#"{{"schema":"{SCHEMA}","src":"t","verified":"2026-11-06","rules":{rules}}}"#);
        let mut loader = RuleLoader::from_texts(IndexMap::from([(FILE.to_owned(), text)]));
        let tables = OncePerGameTables::load(&mut loader);
        (tables, loader.issues().len())
    }

    #[test]
    fn parses_each_certainty_and_normalizes_ids() {
        let (t, issues) = load(
            r#"{
                "GIFT_01": {"trigger":"battlecry","certain":"onTrigger"},
                "ETC_113t": {"trigger":"cast","certain":"onTrigger"},
                "TOY_385": {"trigger":"battlecry","certain":"onCondition","condition":{"otherDragonsSummoned":8}}
            }"#,
        );
        assert_eq!(issues, 0);
        let harth = t
            .once_per_game_of("CORE_GIFT_01")
            .expect("旧核心版本归到原版");
        assert_eq!(harth.trigger, OnceTrigger::Battlecry);
        assert_eq!(harth.certain, OnceCertain::OnTrigger);
        assert_eq!(
            t.once_per_game_of("ETC_113t").map(|r| r.trigger),
            Some(OnceTrigger::Cast)
        );
        assert_eq!(
            t.once_per_game_of("TOY_385").map(|r| r.certain),
            Some(OnceCertain::OnCondition(
                OnceCondition::OtherDragonsSummoned(8)
            ))
        );
        assert_eq!(t.once_per_game_of("EX1_001"), None);
    }

    #[test]
    fn mismatched_or_unknown_fields_are_dropped_with_a_note() {
        let (t, issues) = load(
            r#"{
                "A": {"trigger":"battlecry","certain":"onCondition"},
                "B": {"trigger":"battlecry","certain":"onTrigger","condition":{"otherDragonsSummoned":8}},
                "C": {"trigger":"deathrattle","certain":"onTrigger"},
                "D": {"trigger":"cast","certain":"onTrigger","scope":"entity"},
                "E": {"trigger":"battlecry","certain":"onCondition","condition":{"otherDragonsSummoned":0}}
            }"#,
        );
        assert!(t.rules().is_empty());
        assert_eq!(issues, 5);
    }
}
