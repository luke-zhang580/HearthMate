//! Versioned CardDefs facts missing from HearthstoneJSON's mechanics field, bundled from
//! `crates/hm-data/data/card-mechanics.json`. Includes intrinsic state tags such as CORRUPTED_CARD,
//! distinct from the CORRUPT action.
//!
//! This table is the only source of these facts: snapshots keep HearthstoneJSON's own mechanics and
//! the facts are layered on when the index is built (CDB-3). A build is used as the facts version only
//! when the card table is known to be exactly that build — downloaded from the build's own directory,
//! the bundled snapshot, or a cache whose meta records a matching body SHA-256 (CDB-4). Only exact card
//! identity (id + dbfId) matches are applied; future patches do not inherit old facts.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;

use super::CardDataWire;

/// The table `version` this build understands.
const SUPPLEMENT_VERSION: u32 = 1;

#[derive(Deserialize)]
struct Supplement {
    version: u32,
    builds: BTreeMap<String, BuildFacts>,
}

#[derive(Deserialize)]
struct BuildFacts {
    cards: BTreeMap<String, CardFacts>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CardFacts {
    dbf_id: i64,
    mechanics: Vec<String>,
}

/// A table that cannot be read leaves every build without facts; the invariant tests below keep the
/// bundled one readable.
static FACTS: LazyLock<BTreeMap<String, BuildFacts>> = LazyLock::new(|| {
    parse(include_str!("../../data/card-mechanics.json")).unwrap_or_else(|error| {
        tracing::error!("[cards] bundled card mechanics rejected: {error}");
        BTreeMap::new()
    })
});

/// Why a card mechanics table was rejected.
#[derive(Debug, thiserror::Error)]
enum SupplementError {
    #[error("unreadable table: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported version {0}")]
    Version(u32),
}

fn parse(text: &str) -> Result<BTreeMap<String, BuildFacts>, SupplementError> {
    let table: Supplement = serde_json::from_str(text)?;
    if table.version != SUPPLEMENT_VERSION {
        return Err(SupplementError::Version(table.version));
    }
    Ok(table.builds)
}

/// Whether the bundled table has facts for `build`. The only CDB-5 check: `cargo xtask
/// build-cards-snapshot` refuses to write a snapshot for a build this returns `false` for.
#[must_use]
pub fn covers_build(build: i64) -> bool {
    FACTS.contains_key(&build.to_string())
}

/// Add independently verified intrinsic keywords, actions and state tags. Never merge referencedTags:
/// e.g. a spell granting Taunt is not itself a Taunt card. Idempotent: keywords already present are kept once.
pub fn supplement(cards: &mut [CardDataWire], build: Option<i64>) {
    let Some(facts) = build.and_then(|n| FACTS.get(&n.to_string())) else {
        return;
    };
    for card in cards {
        let Some(fact) = facts
            .cards
            .get(&card.id)
            .filter(|f| f.dbf_id == card.dbf_id)
        else {
            continue;
        };
        let mechanics = card.mechanics.get_or_insert_with(Vec::new);
        for keyword in &fact.mechanics {
            if !mechanics.contains(keyword) {
                mechanics.push(keyword.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;

    fn card(id: &str, dbf_id: i64, mechanics: Option<&[&str]>) -> CardDataWire {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "dbfId": dbf_id,
            "name": id,
            "cost": 0,
            "mechanics": mechanics,
        }))
        .unwrap()
    }

    fn mechanics_of(cards: &[CardDataWire]) -> Vec<Option<Vec<String>>> {
        cards.iter().map(|c| c.mechanics.clone()).collect()
    }

    /// Build stamped in a bundled snapshot header (the header precedes the card list).
    fn bundled_snapshot_build(locale: &str) -> i64 {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data")
            .join(super::super::snapshot::cards_snapshot_file_name(locale));
        let mut head = String::new();
        flate2::read::GzDecoder::new(std::fs::File::open(&path).unwrap())
            .take(4096)
            .read_to_string(&mut head)
            .unwrap();
        let at = head.find("\"build\":").unwrap() + "\"build\":".len();
        head[at..]
            .trim_start()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse()
            .unwrap()
    }

    /// CDB-5: the bundled table is readable by this build, every entry is a well-formed exact identity,
    /// and both bundled snapshots have facts for their build.
    #[test]
    fn bundled_table_invariants() {
        let builds = parse(include_str!("../../data/card-mechanics.json")).expect("bundled table");
        assert!(!builds.is_empty());
        assert_eq!(
            FACTS.len(),
            builds.len(),
            "the runtime table is the bundled one"
        );
        for (build, facts) in &builds {
            assert!(
                build.parse::<i64>().is_ok_and(|n| n > 0),
                "build key {build:?}"
            );
            assert!(!facts.cards.is_empty(), "build {build} has no facts");
            for (id, fact) in &facts.cards {
                assert!(!id.is_empty() && fact.dbf_id > 0, "{build}/{id}");
                assert!(!fact.mechanics.is_empty(), "{build}/{id}");
                let mut sorted = fact.mechanics.clone();
                sorted.sort();
                sorted.dedup();
                assert_eq!(sorted, fact.mechanics, "{build}/{id}: sorted and unique");
                assert!(
                    fact.mechanics
                        .iter()
                        .all(|k| !k.is_empty()
                            && k.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')),
                    "{build}/{id}: {:?}",
                    fact.mechanics
                );
            }
        }
        for locale in ["enUS", "zhCN"] {
            let build = bundled_snapshot_build(locale);
            assert!(
                covers_build(build),
                "{locale} snapshot build {build} has no facts"
            );
        }
        assert!(!covers_build(999_999));
    }

    #[test]
    fn unsupported_table_version_is_rejected() {
        assert!(matches!(
            parse(r#"{"version":2,"builds":{}}"#),
            Err(SupplementError::Version(2))
        ));
        assert!(
            matches!(parse(r#"{"builds":{}}"#), Err(SupplementError::Json(_))),
            "version is required"
        );
        assert!(parse(r#"{"version":1,"builds":{}}"#).is_ok());
    }

    /// Facts apply only to exact (id, dbfId) matches of a covered build.
    #[test]
    fn facts_need_the_exact_build_and_identity() {
        let pristine = vec![
            card("TIME_211", 119_928, None),
            card("TIME_005", 1, None),
            card("CS2_029", 315, Some(&["SPELLPOWER"])),
        ];
        let mut cards = pristine.clone();
        supplement(&mut cards, Some(256_589));
        assert_eq!(
            mechanics_of(&cards),
            [
                Some(vec!["FABLED".to_owned()]),
                None,
                Some(vec!["SPELLPOWER".to_owned()]),
            ],
            "TIME_005 with another dbfId is a different card"
        );
        for build in [None, Some(999_999)] {
            let mut cards = pristine.clone();
            supplement(&mut cards, build);
            assert_eq!(mechanics_of(&cards), mechanics_of(&pristine), "{build:?}");
        }
    }

    /// CDB-3: layering the facts is idempotent, so a snapshot that already carries some of them (older
    /// generators baked facts in) ends up identical to a pure HearthstoneJSON one.
    #[test]
    fn supplement_is_idempotent_over_already_supplemented_cards() {
        let mut pure = vec![
            card("TIME_211", 119_928, None),
            card("BE_013", 132_339, Some(&["BATTLECRY"])),
        ];
        supplement(&mut pure, Some(256_589));
        let once = mechanics_of(&pure);
        supplement(&mut pure, Some(256_589));
        assert_eq!(mechanics_of(&pure), once);
        let mut baked = vec![
            card("TIME_211", 119_928, Some(&["FABLED"])),
            card("BE_013", 132_339, Some(&["BATTLECRY", "OLD_GOD"])),
        ];
        supplement(&mut baked, Some(256_589));
        assert_eq!(mechanics_of(&baked), once);
        assert_eq!(
            once[1],
            Some(vec!["BATTLECRY".to_owned(), "OLD_GOD".to_owned()])
        );
    }
}
