//! 起始牌库同组（`data/rules/startDeckGroups.json`）：克苏恩、迦拉克隆、灌注、兆示与星际三派系的牌，
//! 只有生成方的起始牌库里有同组的牌，才会被普通随机生成、发现或变形出来。
//!
//! 照 Firestone 19.3.2 的五道闸实现（`card-support-questions.md` Q24）：起始牌库未知（对手侧、没有绑定卡组）
//! 时按生成方职业猜，这一处与 U-7 不同，见 Q24 的“需要特别关注”。

use indexmap::{IndexMap, IndexSet};
use serde::Deserialize;

use super::data::RuleLoader;
#[cfg(any(test, feature = "test-support"))]
use super::data::TableSource;
#[cfg(any(test, feature = "test-support"))]
use super::meta::{rule_table, RuleMetaError, RuleTable};

pub(super) const FILE: &str = "startDeckGroups.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.startDeckGroups/1";

/// 起始牌库未知时，一组放不放行（按生成方当前职业）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnknownDeck {
    /// 一律不放行。
    Never,
    /// 职业在名单里才放行。
    Classes(Vec<String>),
    /// 职业已知且不在名单里就放行。
    ExceptClasses(Vec<String>),
}

/// 起始牌库里有卡库查不到的牌时怎么算。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnlistedDeckCard {
    /// 当作本组的牌，整组放行。
    Unlocks,
    /// 跳过这张接着看。
    Skipped,
}

/// 一组。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartDeckGroup {
    /// 闸名。同一道闸的几组（星际三派系）里，候选牌只要所属的组有一组放行就能生成。
    pub gate: String,
    pub unknown_deck: UnknownDeck,
    pub unlisted_deck_card: UnlistedDeckCard,
    /// 成员（可收藏牌，精确 id）：既是受限的候选，也是能放行本组的起始牌。
    pub ids: IndexSet<String>,
}

/// 生成方的起始牌库：卡库查得到的牌，以及有没有查不到的牌。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartDeck {
    pub ids: IndexSet<String>,
    pub unlisted: bool,
}

/// 一次判定里各组放不放行，与 `StartDeckTables::groups` 同序。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartDeckOpen(Vec<bool>);

/// 起始牌库同组规则表。
#[derive(Debug, Clone, Default)]
pub struct StartDeckTables {
    groups: IndexMap<String, StartDeckGroup>,
    always: IndexSet<String>,
    /// 登记头；文件没装上时为 `None`：表不登记。
    #[cfg(any(test, feature = "test-support"))]
    source: Option<TableSource>,
}

impl StartDeckTables {
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();
        let groups = loader.typed_record(FILE, "groups", raw.and_then(|v| v.get("groups")));
        let always = loader.string_set_noted(
            FILE,
            "alwaysGeneratable",
            raw.and_then(|v| v.get("alwaysGeneratable")),
        );
        if let Some(doc) = raw {
            loader.verified_noted(FILE, None, Some(doc));
        }
        Self {
            groups,
            always,
            #[cfg(any(test, feature = "test-support"))]
            source: raw.map(|doc| TableSource::of(doc, Some(doc))),
        }
    }

    /// 外置表（只给装表用例核对）。
    #[cfg(test)]
    pub(crate) fn groups(&self) -> &IndexMap<String, StartDeckGroup> {
        &self.groups
    }

    /// 各组放不放行。`deck` 为 `None` 或一张牌都没有时按起始牌库未知处理。
    #[must_use]
    pub fn open(&self, deck: Option<&StartDeck>, klass: Option<&str>) -> StartDeckOpen {
        let deck = deck.filter(|d| d.unlisted || !d.ids.is_empty());
        let klass = klass.filter(|k| !k.is_empty());
        let class_in =
            |list: &[String]| klass.is_some_and(|k| list.iter().any(|c| c.eq_ignore_ascii_case(k)));
        StartDeckOpen(
            self.groups
                .values()
                .map(|g| match deck {
                    Some(d) => {
                        (d.unlisted && g.unlisted_deck_card == UnlistedDeckCard::Unlocks)
                            || d.ids.iter().any(|id| g.ids.contains(id))
                    }
                    None => match &g.unknown_deck {
                        UnknownDeck::Never => false,
                        UnknownDeck::Classes(list) => class_in(list),
                        UnknownDeck::ExceptClasses(list) => klass.is_some() && !class_in(list),
                    },
                })
                .collect(),
        )
    }

    /// Publicly played starting cards can establish membership when the list
    /// is unavailable. Cards copied at setup also supplement a known list.
    pub(crate) fn open_with_observed<'a>(
        &self,
        deck: Option<&StartDeck>,
        klass: Option<&str>,
        faction_hero: Option<&str>,
        observed: impl IntoIterator<Item = &'a str>,
        setup_copies: impl IntoIterator<Item = &'a str>,
    ) -> StartDeckOpen {
        let mut open = self.open(deck, klass);
        if let Some(hero) = faction_hero {
            for (group, allowed) in self.groups.values().zip(&mut open.0) {
                *allowed |= group.gate == "starcraft" && group.ids.contains(hero);
            }
        }
        let missing_deck = deck.is_none_or(|d| !d.unlisted && d.ids.is_empty());
        for id in observed
            .into_iter()
            .filter(|_| missing_deck)
            .chain(setup_copies)
        {
            for (group, allowed) in self.groups.values().zip(&mut open.0) {
                *allowed |= group.ids.contains(id);
            }
        }
        open
    }

    /// 候选牌能不能被生成：它所在的每一道闸都要有一组放行。
    #[must_use]
    pub fn admits(&self, open: &StartDeckOpen, card_id: &str) -> bool {
        if self.always.contains(card_id) {
            return true;
        }
        let mut gates: IndexMap<&str, bool> = IndexMap::new();
        for (g, ok) in self.groups.values().zip(&open.0) {
            if g.ids.contains(card_id) {
                *gates.entry(g.gate.as_str()).or_default() |= *ok;
            }
        }
        gates.values().all(|ok| *ok)
    }

    /// 规则表登记：每组一张。
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn rule_tables(&self) -> Vec<Result<RuleTable, RuleMetaError>> {
        let Some(source) = &self.source else {
            return Vec::new();
        };
        self.groups
            .iter()
            .map(|(key, g)| {
                rule_table(
                    &format!("START_DECK_{key}"),
                    &source.src,
                    &source.verified,
                    g.ids.iter().cloned(),
                    None,
                    &source.game_build,
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use indexmap::{IndexMap, IndexSet};

    use super::{StartDeck, StartDeckTables, FILE, SCHEMA};
    use crate::rules::data::RuleLoader;

    const GROUPS: &str = r#"{
        "CTHUN": {"gate":"cthun","unknownDeck":"never","unlistedDeckCard":"unlocks","ids":["OG_280","OG_162"]},
        "IMBUE": {"gate":"imbue","unknownDeck":{"exceptClasses":["WARRIOR"]},"unlistedDeckCard":"skipped","ids":["EDR_226"]},
        "HERALD": {"gate":"herald","unknownDeck":{"classes":["ROGUE"]},"unlistedDeckCard":"skipped","ids":["CATA_156"]},
        "ZERG": {"gate":"starcraft","unknownDeck":{"classes":["HUNTER"]},"unlistedDeckCard":"unlocks","ids":["SC_000","SC_002"]},
        "TERRAN": {"gate":"starcraft","unknownDeck":{"classes":["PALADIN"]},"unlistedDeckCard":"unlocks","ids":["SC_002","SC_405"]}
    }"#;

    fn load(groups: &str) -> (StartDeckTables, usize) {
        let text = format!(
            r#"{{"schema":"{SCHEMA}","src":"t","verified":"2026-11-07","alwaysGeneratable":["SC_405"],"groups":{groups}}}"#
        );
        let mut loader = RuleLoader::from_texts(IndexMap::from([(FILE.to_owned(), text)]));
        let tables = StartDeckTables::load(&mut loader);
        (tables, loader.issues().len())
    }

    fn deck(ids: &[&str], unlisted: bool) -> StartDeck {
        StartDeck {
            ids: ids.iter().map(|s| (*s).to_owned()).collect::<IndexSet<_>>(),
            unlisted,
        }
    }

    #[test]
    fn a_known_deck_opens_only_the_groups_it_holds() {
        let (t, issues) = load(GROUPS);
        assert_eq!(issues, 0);
        let open = t.open(Some(&deck(&["OG_162", "EX1_001"], false)), Some("MAGE"));
        assert!(t.admits(&open, "OG_280"), "牌库里有克苏恩组的牌");
        assert!(!t.admits(&open, "EDR_226"), "牌库里没有灌注牌");
        assert!(!t.admits(&open, "CATA_156"));
        assert!(!t.admits(&open, "SC_000"));
        assert!(t.admits(&open, "SC_405"), "飞弹舱等三张永远可生成");
        assert!(t.admits(&open, "EX1_001"), "不在任何组里的牌不受限");
    }

    #[test]
    fn an_unlisted_deck_card_unlocks_only_where_the_group_says_so() {
        let (t, _) = load(GROUPS);
        let open = t.open(Some(&deck(&[], true)), Some("WARRIOR"));
        assert!(t.admits(&open, "OG_280"));
        assert!(t.admits(&open, "SC_000"));
        assert!(!t.admits(&open, "EDR_226"), "灌注跳过查不到的牌");
        assert!(!t.admits(&open, "CATA_156"));
    }

    #[test]
    fn an_unknown_deck_follows_the_class_guess() {
        let (t, _) = load(GROUPS);
        let rogue = t.open(None, Some("ROGUE"));
        assert!(!t.admits(&rogue, "OG_280"), "克苏恩组未知时一律不出");
        assert!(t.admits(&rogue, "EDR_226"), "灌注只排除名单里的职业");
        assert!(t.admits(&rogue, "CATA_156"));
        assert!(!t.admits(&rogue, "SC_000"));
        let warrior = t.open(Some(&deck(&[], false)), Some("warrior"));
        assert!(
            !t.admits(&warrior, "EDR_226"),
            "空牌库同未知，职业不分大小写"
        );
        let unknown_class = t.open(None, None);
        assert!(!t.admits(&unknown_class, "EDR_226"), "职业也未知时不放行");
    }

    #[test]
    fn a_multi_faction_card_needs_any_of_its_factions() {
        let (t, _) = load(GROUPS);
        let paladin = t.open(None, Some("PALADIN"));
        assert!(t.admits(&paladin, "SC_002"), "人族放行即可");
        assert!(!t.admits(&paladin, "SC_000"));
        let terran_deck = t.open(Some(&deck(&["SC_405"], false)), Some("MAGE"));
        assert!(
            t.admits(&terran_deck, "SC_002"),
            "例外三张在牌库里照样放行本组"
        );
    }

    #[test]
    fn malformed_groups_are_dropped_with_a_note() {
        let (t, issues) = load(
            r#"{
                "A": {"gate":"a","unknownDeck":"sometimes","unlistedDeckCard":"unlocks","ids":[]},
                "B": {"gate":"b","unknownDeck":"never","unlistedDeckCard":"unlocks","ids":[],"extra":1},
                "C": {"gate":"c","unknownDeck":"never","ids":[]}
            }"#,
        );
        assert!(t.groups().is_empty());
        assert_eq!(issues, 3);
    }
}
