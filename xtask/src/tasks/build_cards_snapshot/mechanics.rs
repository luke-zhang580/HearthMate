//! Extract missing keywords from exact CardDefs tags and narrowly scoped English ability text.
//! This is an offline data build step, not runtime text inference or a union of referencedTags.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use serde_json::{json, Value};

use super::super::build_genpool::sha256;

const TAGS: &[&str] = &[
    "REWIND",
    "KINDRED",
    "HERALD",
    "FINALE",
    "QUESTLINE",
    "FABLED",
    "FABLED_PLUS",
    "PREPARE",
    "SHATTER",
    "TOURIST",
    "MEGA_WINDFURY",
    "CASTS_WHEN_DRAWN",
    "IMMUNE_WHILE_ATTACKING",
    "IMMUNE",
    "CORRUPT",
    "CORRUPTED_CARD",
    "OBJECTIVE",
    "PALADIN_AURA",
    "OLD_GOD",
];

fn attr(e: &BytesStart<'_>, key: &str) -> crate::Result<Option<String>> {
    for a in e.attributes() {
        let a = a?;
        if a.key.as_ref() == key {
            return Ok(Some(
                quick_xml::escape::unescape(a.value.as_ref())?.into_owned(),
            ));
        }
    }
    Ok(None)
}

pub(super) fn write(
    xml: &str,
    expected_build: i64,
    source: &str,
    path: &Path,
) -> crate::Result<()> {
    let markup = regex::Regex::new(r"<[^>]+>")?;
    // Exact imperative forms, not Imbued/Invoked synergy text or Silver Hand Recruit nouns.
    let actions = [
        ("ASSEMBLE", r"\bAssemble\b"),
        ("IMBUE", r"\bImbue your Hero Power\b"),
        ("INVOKE", r"\bInvoke Galakrond\b"),
        ("ADAPT", r"\bAdapt\b"),
        ("RECRUIT", r"\bRecruit (?:a|an|[1-9])\b"),
        ("COMBO", r"^Combo\s*:"),
        ("DORMANT", r"^(?:(?:Rush|Taunt|Divine Shield|Poisonous|Lifesteal|Stealth|Windfury|Reborn)[,.\s]*)*(?:Starts?\s+)?Dormant\b"),
    ].into_iter().map(|(tag, pattern)| Ok((tag, regex::Regex::new(pattern)?)))
        .collect::<Result<Vec<_>, regex::Error>>()?;
    let mut reader = Reader::from_str(xml);
    let mut build = None;
    let mut id = String::new();
    let mut dbf = 0;
    let mut keywords = BTreeSet::new();
    let mut card_text = String::new();
    let mut reading_text = false;
    let mut cards = serde_json::Map::new();
    loop {
        match reader.read_event()? {
            Event::Start(e) => match e.name().as_ref() {
                "CardDefs" => build = attr(&e, "build")?.and_then(|v| v.parse::<i64>().ok()),
                "Entity" => {
                    id = attr(&e, "CardID")?.ok_or("CardDefs entity missing CardID")?;
                    dbf = attr(&e, "ID")?
                        .ok_or("CardDefs entity missing ID")?
                        .parse::<i64>()?;
                    keywords.clear();
                    card_text.clear();
                }
                "Tag" => reading_text = attr(&e, "name")?.as_deref() == Some("CARDTEXT"),
                "enUS" if reading_text => {
                    let raw = reader.read_text(e.name())?;
                    card_text = quick_xml::escape::unescape(&raw)?.into_owned();
                }
                _ => {}
            },
            Event::Empty(e) if e.name().as_ref() == "Tag" => {
                if let Some(name) = attr(&e, "name")? {
                    let positive =
                        attr(&e, "value")?.is_some_and(|v| v.parse::<i64>().is_ok_and(|n| n > 0));
                    if positive && TAGS.contains(&name.as_str()) {
                        keywords.insert(name);
                    }
                }
            }
            Event::End(e) => match e.name().as_ref() {
                "Tag" => reading_text = false,
                "Entity" => {
                    let visible = card_text.split('~').next().unwrap_or_default();
                    let text = markup
                        .replace_all(visible, "")
                        .replace("[x]", "")
                        .replace("[X]", "")
                        .replace("&nbsp;", " ")
                        .replace("\\n", " ")
                        .replace("\\r", " ")
                        .replace('_', " ")
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    for (tag, pattern) in &actions {
                        if pattern.is_match(&text) {
                            keywords.insert((*tag).to_owned());
                        }
                    }
                    if !keywords.is_empty()
                        && cards
                            .insert(id.clone(), json!({"dbfId": dbf, "mechanics": keywords}))
                            .is_some()
                    {
                        return Err(format!("duplicate CardDefs identity: {id}").into());
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    if build != Some(expected_build) || cards.is_empty() {
        return Err(format!(
            "CardDefs build {:?} does not match {expected_build}, or no facts",
            build
        )
        .into());
    }
    let mut doc: Value = if path.exists() {
        serde_json::from_slice(&fs::read(path)?)?
    } else {
        json!({"version": 1, "builds": {}})
    };
    if doc["version"] != 1 || !doc["builds"].is_object() {
        return Err("invalid card mechanics supplement format".into());
    }
    let count = cards.len();
    doc["builds"][expected_build.to_string()] = json!({
        "source": source, "cardDefsSha256": sha256::hex(xml.as_bytes()), "cards": cards,
    });
    let mut text = serde_json::to_string_pretty(&doc)?;
    text.push('\n');
    fs::write(path, text)?;
    println!(
        "{}: {expected_build}, {count} card mechanic supplements",
        path.display()
    );
    Ok(())
}
