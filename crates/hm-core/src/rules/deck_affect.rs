//! 手牌 / 场面「减费或改牌库」联动（TS: `src/main/hs/deckAffect.ts`）。
//!
//! 列出当前仍受影响的牌（剩余牌库或手牌）。只收录能用声明式过滤器编码的卡；
//! 查询 id 不含 `CORE_` / `VAN_`（与抽牌池同口径）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `DeckAffectKind` | [`AffectKind`]（在 [`crate::types`]） |
//! | `DeckAffectRule` | [`DeckAffectRule`] |
//! | `DECK_AFFECT_RULES` | [`DeckAffectTables::rules`] |
//! | `deckAffectOf` | [`DeckAffectTables::deck_affect_of`] |
//! | `deckAffectHeadingKey` | [`deck_affect_heading_key`] |
//! | `cardMatchesDeckAffect` | [`card_matches_deck_affect`] |

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

pub use crate::types::AffectKind;

use crate::card_id::strip_set_prefix;

use super::data::RuleLoader;
use super::meta::{rule_table, RuleExpect, RuleMetaError, RuleTable};
use super::pools::{card_matches_draw_pool, DrawPoolCard, DrawPoolFilter};

/// 联动来源：牌库还是手牌。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeckAffectSource {
    Deck,
    Hand,
}

/// 一条联动规则：过滤器表示「它会改 / 抽的那类牌」。
///
/// TS 里是 `interface DeckAffectRule extends DrawPoolFilter`；Rust 用
/// `#[serde(flatten)]` 把过滤器字段平铺回同一层 JSON。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckAffectRule {
    pub affect: AffectKind,
    pub source: DeckAffectSource,
    #[serde(flatten)]
    pub filter: DrawPoolFilter,
}

impl AffectKind {
    /// 序列化名。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            AffectKind::CostReduce => "costReduce",
            AffectKind::Buff => "buff",
        }
    }
}

/// 弹层标题的 i18n 键。
#[must_use]
pub fn deck_affect_heading_key(kind: Option<AffectKind>) -> &'static str {
    match kind {
        Some(AffectKind::CostReduce) => "pop.costReduce",
        Some(AffectKind::Buff) => "pop.deckBuff",
        None => "pop.affected",
    }
}

/// 卡是否落在该联动规则的过滤器里（与抽牌池同口径）。
#[must_use]
pub fn card_matches_deck_affect(card: &DrawPoolCard, rule: &DeckAffectRule) -> bool {
    card_matches_draw_pool(card, &rule.filter)
}

const FILE: &str = "deckAffect.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.deckAffect/1";

/// 联动规则表（`data/rules/deckAffect.json`）。
///
/// 与抽牌池重叠时，tracker 在抽牌池结果上挂 affect，不另造一份假列表。
/// `affect` / `source` 非法的条目直接丢弃——错的联动列表比没有更坏。
#[derive(Debug, Clone, Default)]
pub struct DeckAffectTables {
    rules: IndexMap<String, DeckAffectRule>,
    src: String,
    verified: String,
}

impl DeckAffectTables {
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();
        // `affect` / `source` 是必填枚举：值非法时 serde 反序列化失败，
        // `typed_record` 丢弃该条目并留痕，与 TS 的 `.filter(KINDS.has(...))` 同效。
        let rules = loader.typed_record::<DeckAffectRule>(FILE, raw.and_then(|v| v.get("rules")));
        let (src, verified) = super::data::src_and_verified(raw);
        Self {
            rules,
            src: src.unwrap_or_else(|| "HSJSON enUS cards.json".to_owned()),
            verified: verified.unwrap_or_else(|| "2026-09-09".to_owned()),
        }
    }

    /// 外置表。
    #[must_use]
    pub fn rules(&self) -> &IndexMap<String, DeckAffectRule> {
        &self.rules
    }

    /// 查询卡 → 联动规则（id 归一化）。
    #[must_use]
    pub fn deck_affect_of(&self, card_id: &str) -> Option<&DeckAffectRule> {
        self.rules.get(strip_set_prefix(card_id))
    }

    /// 规则表登记（C-12）。
    pub(super) fn rule_tables(&self, game_build: &str) -> Vec<Result<RuleTable, RuleMetaError>> {
        vec![rule_table(
            "DECK_AFFECT_RULES",
            &self.src,
            &self.verified,
            self.rules.keys().cloned(),
            Some(RuleExpect::types(&["MINION", "SPELL", "WEAPON"])),
            None,
            game_build,
        )]
    }
}

#[cfg(test)]
mod tests {
    use super::{deck_affect_heading_key, AffectKind, DeckAffectRule, DeckAffectSource};

    #[test]
    fn heading_keys_match_ts() {
        assert_eq!(
            deck_affect_heading_key(Some(AffectKind::CostReduce)),
            "pop.costReduce"
        );
        assert_eq!(
            deck_affect_heading_key(Some(AffectKind::Buff)),
            "pop.deckBuff"
        );
        assert_eq!(deck_affect_heading_key(None), "pop.affected");
    }

    #[test]
    fn rule_flattens_filter_fields() {
        let rule: DeckAffectRule = serde_json::from_value(serde_json::json!({
            "affect": "costReduce",
            "source": "deck",
            "type": "MINION",
            "race": "DRAGON"
        }))
        .expect("应能反序列化");
        assert_eq!(rule.affect, AffectKind::CostReduce);
        assert_eq!(rule.source, DeckAffectSource::Deck);
        assert_eq!(rule.filter.card_type.as_deref(), Some("MINION"));
        assert_eq!(rule.filter.race.as_deref(), Some("DRAGON"));
        let back = serde_json::to_value(&rule).expect("应能序列化");
        assert_eq!(back["type"], "MINION");
        assert_eq!(back["affect"], "costReduce");
    }
}
