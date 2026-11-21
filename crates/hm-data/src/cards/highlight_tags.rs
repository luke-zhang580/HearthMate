//! Firestone 静态派生标签，只供协同高亮读取，不改写卡面机制或普通生成池。

use hm_core::cards_db::{CardData, HIGHLIGHT_TAGS};
use indexmap::IndexMap;
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    version: u32,
    builds: IndexMap<String, Build>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Build {
    source: String,
    source_sha256: String,
    hs_build: String,
    patch: String,
    tags: Vec<String>,
    cards: IndexMap<String, Entry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Entry {
    dbf_id: i64,
    tags: Vec<String>,
}

fn table() -> Option<&'static Table> {
    static TABLE: OnceLock<Option<Table>> = OnceLock::new();
    TABLE
        .get_or_init(|| {
            let parsed: Table =
                match serde_json::from_str(include_str!("../../data/firestone-card-tags.json")) {
                    Ok(t) => t,
                    Err(e) => {
                        tracing::error!("[cards] bundled highlight tags JSON invalid: {e}");
                        return None;
                    }
                };
            let valid = parsed.version == 1
                && parsed.builds.values().all(|b| {
                    !b.source.is_empty()
                        && b.source_sha256.len() == 64
                        && !b.patch.is_empty()
                        && b.hs_build.parse::<i64>().is_ok()
                        && b.tags.len() == HIGHLIGHT_TAGS.len()
                        && HIGHLIGHT_TAGS
                            .iter()
                            .all(|tag| b.tags.iter().any(|s| s == tag))
                        && b.cards.values().all(|card| {
                            card.dbf_id > 0
                                && card
                                    .tags
                                    .iter()
                                    .all(|tag| HIGHLIGHT_TAGS.contains(&tag.as_str()))
                        })
                });
            if !valid {
                tracing::error!(
                    "[cards] bundled highlight tags rejected: schema/version/tag mismatch"
                );
                return None;
            }
            Some(parsed)
        })
        .as_ref()
}

/// 元数据键是上游版本与缓存日期；实际卡库构建按条目内的 hsBuild 匹配。
pub(super) fn tags(card: &CardData, exact_build: Option<i64>) -> Option<&'static [String]> {
    let build = exact_build?;
    let mut matching = table()?
        .builds
        .values()
        .filter(|b| b.hs_build.parse::<i64>().ok() == Some(build));
    let selected = matching.next()?;
    if matching.next().is_some() {
        return None;
    }
    let entry = selected.cards.get(&card.id)?;
    (entry.dbf_id == card.dbf_id).then_some(entry.tags.as_slice())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_identity_and_metadata_are_complete() {
        let t = table().expect("valid bundled table");
        let b = &t.builds["19.3.2@2026-11-07"];
        assert_eq!(b.hs_build, "256589");
        assert_eq!(b.cards.len(), 3439);
        assert_eq!(
            b.cards
                .values()
                .filter(|entry| entry.tags.iter().any(|tag| tag == "GIVES_REBORN"))
                .count(),
            74
        );
        assert_eq!(b.tags.len(), HIGHLIGHT_TAGS.len());
        assert_eq!(
            b.source_sha256,
            "438187aca7fd80196e232d2c72b2f6e96c11c585594f2f0bd6c5a4b9cc666af7"
        );
    }

    #[test]
    fn board_conditions_and_counters_recognize_every_tagged_treant() {
        let rules = hm_core::rules::RuleSet::load(&hm_contract::repo_root!().join("data/rules"));
        let treants = rules.special_counters().treant_token_ids();
        let build = &table().expect("reference tags").builds["19.3.2@2026-11-07"];
        for (id, entry) in &build.cards {
            if entry.tags.iter().any(|tag| tag == "IS_TREANT") {
                assert!(
                    treants.contains(hm_core::card_id::strip_set_prefix(id)),
                    "missing Treant {id}"
                );
            }
        }
    }

    #[test]
    fn only_exact_build_card_id_and_dbf_are_accepted() {
        let b = &table().expect("table").builds["19.3.2@2026-11-07"];
        let (id, entry) = b.cards.first().expect("entry");
        let mut card = CardData {
            id: id.clone(),
            dbf_id: entry.dbf_id,
            ..CardData::default()
        };
        assert_eq!(tags(&card, Some(256_589)), Some(entry.tags.as_slice()));
        assert_eq!(tags(&card, None), None);
        assert_eq!(tags(&card, Some(256_590)), None);
        card.dbf_id += 1;
        assert_eq!(tags(&card, Some(256_589)), None);
        card.dbf_id = entry.dbf_id;
        card.id = format!("CORE_{id}");
        assert_eq!(tags(&card, Some(256_589)), None);
        card.id = "UNKNOWN_CARD".into();
        assert_eq!(tags(&card, Some(256_589)), None);
    }
}
