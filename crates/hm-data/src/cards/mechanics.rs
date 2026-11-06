//! Versioned CardDefs facts missing from HearthstoneJSON's mechanics field.
//! Includes intrinsic state tags such as CORRUPTED_CARD, distinct from the CORRUPT action.
//! Only exact build + card identity matches are applied; future patches do not inherit old facts.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;

use super::CardDataWire;

#[derive(Deserialize)]
struct Supplement {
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

static FACTS: LazyLock<Supplement> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../data/card-mechanics.json"))
        .expect("bundled card mechanics must be valid")
});

/// Add independently verified intrinsic keywords, actions and state tags. Never merge referencedTags:
/// e.g. a spell granting Taunt is not itself a Taunt card.
pub fn supplement(cards: &mut [CardDataWire], build: Option<i64>) {
    let Some(facts) = build.and_then(|n| FACTS.builds.get(&n.to_string())) else {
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
