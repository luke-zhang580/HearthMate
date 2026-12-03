//! Arena hero strategies accompanying the class choice in Firestone.
use hm_contract::types::UiText;
use indexmap::IndexMap;
use serde_json::Value;

pub type ArenaHeroGuides = IndexMap<String, UiText>;

pub(super) const URL: &str =
    "https://static.zerotoheroes.com/hearthstone/data/arena/strategies/hero-strategies.gz.json?v=2";

fn nonempty(value: &Value) -> Option<&str> {
    value
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn source_tip(row: &Value) -> Option<(&str, &Value, &str)> {
    let class = row["heroClass"].as_str()?;
    if !super::parse::ARENA_CLASS_CONTEXTS.contains(&class) {
        return None;
    }
    let tip = row["tips"].as_array()?.first()?;
    Some((class, tip, nonempty(&tip["tip"])?))
}

pub(super) fn valid(json: &Value) -> bool {
    json["heroes"]
        .as_array()
        .is_some_and(|rows| rows.iter().any(|row| source_tip(row).is_some()))
}

pub(super) fn parse(json: &Value, patches: Option<&Value>) -> ArenaHeroGuides {
    let mut guides = ArenaHeroGuides::new();
    for (class, tip, body) in json["heroes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(source_tip)
    {
        let mut byline = Vec::new();
        if let Some(author) = nonempty(&tip["author"]) {
            byline.push(UiText::raw(author));
        }
        if let Some(number) = tip["patchNumber"].as_i64().filter(|n| *n > 0) {
            let name = patches
                .and_then(|config| config["patches"].as_array())
                .and_then(|rows| {
                    rows.iter()
                        .find(|row| row["number"].as_i64() == Some(number))
                })
                .and_then(|row| nonempty(&row["name"]));
            byline.push(UiText::with_vars(
                "arena.guidePatch",
                [(
                    "patch",
                    UiText::raw(name.map_or_else(|| number.to_string(), str::to_owned)),
                )],
            ));
        }
        if let Some(date) = nonempty(&tip["date"])
            .filter(|date| crate::clock::parse_iso8601_ms(date).is_some())
            .and_then(|date| date.get(..10))
        {
            byline.push(UiText::raw(date));
        }
        let mut lines = vec![UiText::raw(body)];
        if !byline.is_empty() {
            lines.push(UiText::join(byline, " · "));
        }
        guides
            .entry(class.to_owned())
            .or_insert_with(|| UiText::join(lines, "\n"));
    }
    guides
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn empty_heroes_payload_is_rejected() {
        assert!(!valid(&json!({ "heroes": [] })));
        assert!(!valid(&json!({ "heroes": [{ "heroClass": "mage", "tips": [] }] })));
        assert!(valid(&json!({
            "heroes": [{ "heroClass": "mage", "tips": [{ "tip": "Draft curve." }] }]
        })));
    }
}
