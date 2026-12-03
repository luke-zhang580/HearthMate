//! Versioned CardDefs facts missing from HearthstoneJSON's mechanics field, bundled from
//! `crates/hm-data/data/card-mechanics.json`. Includes intrinsic state tags such as CORRUPTED_CARD,
//! distinct from the CORRUPT action.
//!
//! This table is the only source of these facts: snapshots keep HearthstoneJSON's own mechanics and
//! the facts are layered on when the index is built. It holds the bundled snapshot's build and
//! the golden replay build. A card table known to be exactly a covered build — downloaded from the
//! build's own directory, the bundled snapshot, or a cache whose meta records a matching body SHA-256
//! — gets that build's facts. Any other table inherits the newest covered build's facts card by
//! card, only where the card's HearthstoneJSON record (dbfId, text, mechanics, referencedTags, type,
//! cost) is the same as in that build; new and edited cards have unknown facts.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

use hm_core::cards_db::MechanicFacts;
pub use hm_core::cards_db::{SUPPLEMENT_ACTIONS, SUPPLEMENT_TAGS};
use serde::Deserialize;
use serde_json::Value;

use super::CardDataWire;

/// The table `version` this build understands.
const SUPPLEMENT_VERSION: u32 = 1;

#[derive(Deserialize)]
struct Supplement {
    version: u32,
    builds: BTreeMap<String, BuildFacts>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BuildFacts {
    cards: BTreeMap<String, CardFacts>,
    /// Card text and the matching CardDefs reference confirm these printed keywords.
    #[serde(default)]
    reviewed_printed_keywords: BTreeMap<String, CardFacts>,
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

/// Whether the bundled table has facts for `build`. `cargo xtask
/// build-cards-snapshot` refuses to write a snapshot for a build this returns `false` for.
#[must_use]
pub fn covers_build(build: i64) -> bool {
    FACTS.contains_key(&build.to_string())
}

/// The build an uncovered card table inherits from: the newest covered one (the golden replay build is
/// older than every bundled build).
pub(crate) fn inheritance_source() -> Option<i64> {
    FACTS.keys().filter_map(|b| b.parse().ok()).max()
}

/// Add independently verified intrinsic keywords, actions and state tags. Never merge referencedTags:
/// e.g. a spell granting Taunt is not itself a Taunt card. Idempotent: keywords already present are kept once.
pub fn supplement(cards: &mut [CardDataWire], build: Option<i64>) {
    let Some(facts) = build.and_then(|n| FACTS.get(&n.to_string())) else {
        return;
    };
    for card in cards {
        layer(card, facts);
    }
}

/// Only an exact (id, dbfId) match takes the facts.
fn layer(card: &mut CardDataWire, facts: &BuildFacts) {
    for table in [&facts.cards, &facts.reviewed_printed_keywords] {
        if let Some(fact) = table.get(&card.id).filter(|f| f.dbf_id == card.dbf_id) {
            // Preserve source order and keep repeated layering idempotent.
            let mechanics = card.mechanics.get_or_insert_with(Vec::new);
            mechanics.retain(|m| !fact.mechanics.contains(m));
            mechanics.extend(fact.mechanics.iter().cloned());
        }
    }
}

/// Where a card table's supplementary facts come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FactsSource {
    /// The table is exactly this covered build.
    Exact(i64),
    /// Cards outside `changed` have the same record as in `from` and take its facts; `changed` holds the
    /// new and edited cards.
    Inherit {
        from: i64,
        changed: BTreeSet<String>,
    },
    /// Injected cards (tests only): their mechanics are the complete facts.
    #[cfg(any(test, feature = "test-support"))]
    AsGiven,
    Unknown,
}

impl FactsSource {
    /// A table known to be exactly `build`.
    pub(crate) fn exact(build: Option<i64>) -> Self {
        build
            .filter(|b| covers_build(*b))
            .map_or(Self::Unknown, Self::Exact)
    }
}

/// Layer the facts `source` vouches for onto `cards`; returns the build they come from and, per card,
/// how much is known.
pub(crate) fn apply(
    cards: &mut [CardDataWire],
    source: &FactsSource,
) -> (Option<i64>, Vec<MechanicFacts>) {
    let count = cards.len();
    let all = |state| vec![state; count];
    match source {
        FactsSource::Exact(build) => {
            supplement(cards, Some(*build));
            (Some(*build), all(MechanicFacts::Reviewed))
        }
        FactsSource::Inherit { from, changed } => {
            let Some(facts) = FACTS.get(&from.to_string()) else {
                return (None, all(MechanicFacts::Unknown));
            };
            let states = cards
                .iter_mut()
                .map(|card| {
                    if changed.contains(&card.id) {
                        return MechanicFacts::Unknown;
                    }
                    layer(card, facts);
                    MechanicFacts::Inherited
                })
                .collect();
            (Some(*from), states)
        }
        #[cfg(any(test, feature = "test-support"))]
        FactsSource::AsGiven => (None, all(MechanicFacts::Reviewed)),
        FactsSource::Unknown => (None, all(MechanicFacts::Unknown)),
    }
}

/// The HearthstoneJSON record fields that must all be unchanged for a card to inherit facts. Null and
/// absent are the same.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CardRecord {
    id: String,
    dbf_id: i64,
    text: Option<Value>,
    mechanics: Option<Value>,
    referenced_tags: Option<Value>,
    #[serde(rename = "type")]
    card_type: Option<Value>,
    cost: Option<Value>,
}

/// The comparison records of a HearthstoneJSON `cards.json`; `None` if it is not a card array.
pub(crate) fn card_records(cards_json: Value) -> Option<Vec<CardRecord>> {
    serde_json::from_value(cards_json).ok()
}

/// Ids in `cards` whose record differs from the same id's record in `reviewed`, or that `reviewed`
/// lacks: the cards that cannot inherit.
pub(crate) fn changed_cards(cards: &[CardRecord], reviewed: Vec<CardRecord>) -> BTreeSet<String> {
    let reviewed: HashMap<String, CardRecord> = reviewed
        .into_iter()
        .map(|record| (record.id.clone(), record))
        .collect();
    cards
        .iter()
        .filter(|card| reviewed.get(&card.id) != Some(*card))
        .map(|card| card.id.clone())
        .collect()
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

    /// Build stamped in a gzip snapshot header (the header precedes the card list).
    fn snapshot_build(path: &std::path::Path) -> i64 {
        let mut head = String::new();
        flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap())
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

    fn repo_file(path: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(path)
    }

    fn bundled_snapshot_build(locale: &str) -> i64 {
        snapshot_build(&repo_file(&format!(
            "data/{}",
            super::super::snapshot::cards_snapshot_file_name(locale)
        )))
    }

    /// The bundled table is readable by this build, every entry is a well-formed exact identity, and both
    /// bundled snapshots have facts for their build, generated with the current tag list (otherwise the build
    /// was not reviewed for every supplemented tag and its facts must be regenerated). The table holds exactly
    /// the bundled build (the one uncovered tables inherit from) and the golden replay build.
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
                        .all(|k| SUPPLEMENT_TAGS.contains(&k.as_str())
                            || SUPPLEMENT_ACTIONS.contains(&k.as_str())),
                    "{build}/{id}: {:?}",
                    fact.mechanics
                );
            }
            for (id, fact) in &facts.reviewed_printed_keywords {
                assert!(!id.is_empty() && fact.dbf_id > 0, "{build}/{id}");
                assert!(!fact.mechanics.is_empty(), "{build}/{id}");
                assert!(
                    fact.mechanics.iter().all(|tag| {
                        matches!(
                            tag.as_str(),
                            "DEATHRATTLE" | "OVERLOAD" | "SPELLPOWER" | "TAUNT" | "PREPARE"
                        )
                    }),
                    "{build}/{id}: {:?}",
                    fact.mechanics
                );
            }
        }
        let bundled = bundled_snapshot_build("enUS");
        assert_eq!(bundled_snapshot_build("zhCN"), bundled);
        assert!(
            covers_build(bundled),
            "snapshot build {bundled} has no facts"
        );
        assert!(!covers_build(999_999));
        let raw: Value =
            serde_json::from_str(include_str!("../../data/card-mechanics.json")).unwrap();
        let mut current: Vec<&str> = SUPPLEMENT_TAGS
            .into_iter()
            .chain(SUPPLEMENT_ACTIONS)
            .collect();
        current.sort_unstable();
        assert_eq!(
            raw["builds"][bundled.to_string()]["tags"],
            serde_json::json!(current),
            "build {bundled} was not reviewed for every supplemented tag: regenerate its facts"
        );
        let golden = snapshot_build(&repo_file(
            "fixtures/golden/cards/cards-snapshot-255026.json.gz",
        ));
        let mut kept: Vec<i64> = builds.keys().map(|b| b.parse().unwrap()).collect();
        kept.sort_unstable();
        let mut want = vec![golden, bundled];
        want.sort_unstable();
        want.dedup();
        assert_eq!(kept, want, "only the bundled and golden builds");
        assert_eq!(inheritance_source(), Some(bundled));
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
        let reviewed_build = bundled_snapshot_build("enUS");
        let pristine = vec![
            card("TIME_211", 119_928, None),
            card("TIME_005", 1, None),
            card("CS2_029", 315, Some(&["SPELLPOWER"])),
        ];
        let mut cards = pristine.clone();
        supplement(&mut cards, Some(reviewed_build));
        assert_eq!(
            mechanics_of(&cards),
            [
                Some(vec![
                    "DONT_PICK_FROM_SUBSETS".to_owned(),
                    "FABLED".to_owned()
                ]),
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

    /// Layering the facts is idempotent, so a snapshot that already carries some of them (older
    /// generators baked facts in) ends up identical to a pure HearthstoneJSON one.
    #[test]
    fn supplement_is_idempotent_over_already_supplemented_cards() {
        let reviewed_build = bundled_snapshot_build("enUS");
        let mut pure = vec![
            card("TIME_211", 119_928, None),
            card("BE_013", 132_339, Some(&["BATTLECRY"])),
        ];
        supplement(&mut pure, Some(reviewed_build));
        let once = mechanics_of(&pure);
        supplement(&mut pure, Some(reviewed_build));
        assert_eq!(mechanics_of(&pure), once);
        let mut baked = vec![
            card("TIME_211", 119_928, Some(&["FABLED"])),
            card("BE_013", 132_339, Some(&["BATTLECRY", "OLD_GOD"])),
        ];
        supplement(&mut baked, Some(reviewed_build));
        assert_eq!(mechanics_of(&baked), once);
        assert_eq!(
            once[1],
            Some(vec![
                "BATTLECRY".to_owned(),
                "DONT_PICK_FROM_SUBSETS".to_owned(),
                "OLD_GOD".to_owned()
            ])
        );
    }

    fn record(value: Value) -> CardRecord {
        serde_json::from_value(value).unwrap()
    }

    /// A card inherits only when every compared field is the same; null equals absent, and a
    /// field outside the comparison (name, flavor) does not matter.
    #[test]
    fn only_unchanged_records_inherit() {
        use serde_json::json;
        let base = json!({
            "id": "BE_013", "dbfId": 132_339, "name": "Old", "text": "Battlecry: x",
            "mechanics": ["BATTLECRY"], "referencedTags": ["TAUNT"], "type": "MINION", "cost": 10
        });
        let with = |key: &str, value: Value| {
            let mut v = base.clone();
            v[key] = value;
            v
        };
        let reviewed = || {
            vec![
                record(base.clone()),
                record(json!({ "id": "CS2_029", "dbfId": 315, "cost": 4, "text": null })),
            ]
        };
        let unchanged = [
            with("name", json!("Renamed")),
            with("flavor", json!("new flavor")),
        ];
        for card in unchanged {
            assert!(
                changed_cards(&[record(card.clone())], reviewed()).is_empty(),
                "{card}"
            );
        }
        assert!(changed_cards(
            &[record(json!({ "id": "CS2_029", "dbfId": 315, "cost": 4 }))],
            reviewed()
        )
        .is_empty());
        for (key, value) in [
            ("dbfId", json!(1)),
            ("text", json!("Battlecry: y")),
            ("mechanics", json!(["BATTLECRY", "TAUNT"])),
            ("referencedTags", Value::Null),
            ("type", json!("SPELL")),
            ("cost", json!(9)),
        ] {
            let card = record(with(key, value));
            assert_eq!(
                changed_cards(&[card], reviewed()),
                BTreeSet::from(["BE_013".to_owned()]),
                "{key}"
            );
        }
        assert_eq!(
            changed_cards(&[record(json!({ "id": "NEW_1", "dbfId": 9 }))], reviewed()),
            BTreeSet::from(["NEW_1".to_owned()])
        );
        assert!(card_records(json!({ "id": "x" })).is_none());
    }

    /// Exact covered tables are reviewed; an inheriting table takes the source build's facts for
    /// unchanged cards only; an uncovered table without a comparison knows nothing.
    #[test]
    fn facts_sources_mark_each_card() {
        let reviewed_build = bundled_snapshot_build("enUS");
        let pristine = vec![
            card("BE_013", 132_339, Some(&["BATTLECRY"])),
            card("TIME_211", 119_928, None),
            card("NEW_1", 9, None),
        ];
        let mut cards = pristine.clone();
        assert_eq!(
            apply(&mut cards, &FactsSource::exact(Some(reviewed_build))),
            (Some(reviewed_build), vec![MechanicFacts::Reviewed; 3])
        );
        assert_eq!(
            cards[0].mechanics,
            Some(vec![
                "BATTLECRY".to_owned(),
                "DONT_PICK_FROM_SUBSETS".to_owned(),
                "OLD_GOD".to_owned()
            ])
        );

        let mut cards = pristine.clone();
        let inherit = FactsSource::Inherit {
            from: reviewed_build,
            changed: BTreeSet::from(["TIME_211".to_owned(), "NEW_1".to_owned()]),
        };
        assert_eq!(
            apply(&mut cards, &inherit),
            (
                Some(reviewed_build),
                vec![
                    MechanicFacts::Inherited,
                    MechanicFacts::Unknown,
                    MechanicFacts::Unknown
                ]
            )
        );
        assert_eq!(
            cards[0].mechanics,
            Some(vec![
                "BATTLECRY".to_owned(),
                "DONT_PICK_FROM_SUBSETS".to_owned(),
                "OLD_GOD".to_owned()
            ])
        );
        assert_eq!(
            cards[1].mechanics, None,
            "an edited card keeps only its own mechanics"
        );

        for source in [FactsSource::exact(Some(999_999)), FactsSource::exact(None)] {
            let mut cards = pristine.clone();
            assert_eq!(source, FactsSource::Unknown);
            assert_eq!(
                apply(&mut cards, &source),
                (None, vec![MechanicFacts::Unknown; 3])
            );
            assert_eq!(mechanics_of(&cards), mechanics_of(&pristine));
        }
        let mut cards = pristine.clone();
        let stale = FactsSource::Inherit {
            from: 999_999,
            changed: BTreeSet::new(),
        };
        assert_eq!(
            apply(&mut cards, &stale),
            (None, vec![MechanicFacts::Unknown; 3])
        );
        assert_eq!(
            apply(&mut pristine.clone(), &FactsSource::AsGiven),
            (None, vec![MechanicFacts::Reviewed; 3])
        );
    }
}
