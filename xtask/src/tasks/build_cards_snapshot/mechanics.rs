//! Extract missing keywords from exact CardDefs tags and narrowly scoped English ability text.
//! This is an offline data build step, not runtime text inference or a union of referencedTags.
//!
//! Consistency gates: every fact's (id, dbfId) must exist in the same build's HearthstoneJSON
//! `cards.json`, and an existing build entry is only replaced with identical content unless `force`.
//!
//! The table keeps the build being written (the next bundled snapshot's) and [`GOLDEN_FACTS_BUILD`].
//! Writing the golden build keeps the newest other build instead. Each entry records the tag
//! list it was generated with; adding a tag to `SUPPLEMENT_TAGS` / `SUPPLEMENT_ACTIONS` requires
//! regenerating the bundled build's entry.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use hm_data::cards::mechanics::{SUPPLEMENT_ACTIONS, SUPPLEMENT_TAGS};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use serde_json::{json, Value};

use crate::jscompat::node;

/// The build of the golden replay snapshot (`fixtures/golden/cards/cards-snapshot-255026.json.gz`):
/// the golden replays layer this build's facts.
const GOLDEN_FACTS_BUILD: i64 = 255_026;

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
    hsjson: &str,
    expected_build: i64,
    source: &str,
    path: &Path,
    force: bool,
) -> crate::Result<()> {
    let markup = regex::Regex::new(r"<[^>]+>")?;
    // Exact imperative forms, not Imbued/Invoked synergy text or Silver Hand Recruit nouns.
    let actions = SUPPLEMENT_ACTIONS.into_iter().zip([
        r"\bAssemble\b",
        r"\bImbue your Hero Power\b",
        r"\bInvoke Galakrond\b",
        r"\bAdapt\b",
        r"\bRecruit (?:a|an|[1-9])\b",
        r"^Combo\s*:",
        r"^(?:(?:Rush|Taunt|Divine Shield|Poisonous|Lifesteal|Stealth|Windfury|Reborn)[,.\s]*)*(?:Starts?\s+)?Dormant\b",
    ]).map(|(tag, pattern)| Ok((tag, regex::Regex::new(pattern)?)))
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
                    if positive && SUPPLEMENT_TAGS.contains(&name.as_str()) {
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
    let identities: HashMap<String, i64> =
        hm_data::cards::snapshot::map_hsjson_cards(&serde_json::from_str(hsjson)?)?
            .into_iter()
            .map(|card| (card.id, card.dbf_id))
            .collect();
    let mismatched: Vec<&str> = cards
        .iter()
        .filter(|(id, fact)| identities.get(id.as_str()).copied() != fact["dbfId"].as_i64())
        .map(|(id, _)| id.as_str())
        .collect();
    if !mismatched.is_empty() {
        return Err(format!(
            "{} facts do not match the HearthstoneJSON identities (id + dbfId) of build {expected_build}, e.g. {}; \
             pass that build's cards.json as --input",
            mismatched.len(),
            mismatched[..mismatched.len().min(5)].join(", ")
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
    let key = expected_build.to_string();
    let mut tags: Vec<&str> = SUPPLEMENT_TAGS
        .into_iter()
        .chain(SUPPLEMENT_ACTIONS)
        .collect();
    tags.sort_unstable();
    let card_defs_sha256 = node::sha256_hex(xml.as_bytes());
    let mut entry = json!({
        "source": source, "cardDefsSha256": card_defs_sha256, "tags": tags,
        "cards": cards,
    });
    if let Some(reviewed) = doc["builds"]
        .get(&key)
        .filter(|prior| prior["cardDefsSha256"] == entry["cardDefsSha256"])
        .and_then(|prior| prior.get("reviewedPrintedKeywords"))
    {
        entry["reviewedPrintedKeywords"] = reviewed.clone();
    }
    if !force
        && doc["builds"]
            .get(&key)
            .is_some_and(|existing| *existing != entry)
    {
        return Err(format!(
            "{} already has different facts for build {expected_build}; pass --force to replace them",
            path.display()
        )
        .into());
    }
    doc["builds"][key] = entry;
    let dropped = retain_bundled_and_golden(&mut doc, expected_build);
    let mut text = serde_json::to_string_pretty(&doc)?;
    text.push('\n');
    fs::write(path, text)?;
    println!(
        "{}: {expected_build}, {count} card mechanic supplements; dropped builds {dropped:?}",
        path.display()
    );
    Ok(())
}

/// Drop every build except `written` and [`GOLDEN_FACTS_BUILD`] (when `written` is the golden build, the
/// newest other build stays as the bundled one). Returns the dropped build keys.
fn retain_bundled_and_golden(doc: &mut Value, written: i64) -> Vec<String> {
    let Some(builds) = doc["builds"].as_object_mut() else {
        return Vec::new();
    };
    let newest_other = builds
        .keys()
        .filter_map(|key| key.parse::<i64>().ok())
        .filter(|build| *build != GOLDEN_FACTS_BUILD)
        .max();
    let bundled = if written == GOLDEN_FACTS_BUILD {
        newest_other
    } else {
        Some(written)
    };
    let dropped: Vec<String> = builds
        .keys()
        .filter(|key| {
            let build = key.parse::<i64>().ok();
            build != bundled && build != Some(GOLDEN_FACTS_BUILD)
        })
        .cloned()
        .collect();
    for key in &dropped {
        builds.shift_remove(key);
    }
    dropped
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<CardDefs build="256589"><Entity CardID="TIME_211" ID="119928"><Tag enumID="1" name="FABLED" type="Int" value="1"/></Entity></CardDefs>"#;
    const HSJSON: &str = r#"[{"id":"TIME_211","dbfId":119928,"name":"Fabled","cost":5}]"#;

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "hm-xtask-mechanics-{name}-{}.json",
            std::process::id()
        ))
    }

    fn facts(path: &Path) -> Value {
        serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap()["builds"]["256589"]
            ["cards"]["TIME_211"]
            .clone()
    }

    /// 事实的 (id, dbfId) 必须出现在同一 build 的 HSJSON 里，对不上整份拒绝、不写盘。
    #[test]
    fn facts_must_match_the_same_build_hsjson() {
        let path = temp("identity");
        let _ = fs::remove_file(&path);
        let other_dbf = r#"[{"id":"TIME_211","dbfId":1,"name":"Fabled","cost":5}]"#;
        let err = write(XML, other_dbf, 256_589, "src", &path, false).expect_err("dbfId 不符");
        assert!(err.to_string().contains("TIME_211"), "{err}");
        let missing = r#"[{"id":"CS2_029","dbfId":315,"name":"Fireball","cost":4}]"#;
        assert!(write(XML, missing, 256_589, "src", &path, false).is_err());
        assert!(!path.exists());
        write(XML, HSJSON, 256_589, "src", &path, false).expect("同 build 一致");
        assert_eq!(
            facts(&path),
            json!({"dbfId": 119_928, "mechanics": ["FABLED"]})
        );
        let _ = fs::remove_file(&path);
    }

    /// 已有 build 条目只允许同内容重写；内容不同要 `--force`。
    #[test]
    fn existing_build_entry_is_not_silently_replaced() {
        let path = temp("overwrite");
        let _ = fs::remove_file(&path);
        write(XML, HSJSON, 256_589, "src", &path, false).expect("首次");
        write(XML, HSJSON, 256_589, "src", &path, false).expect("同内容重跑");
        let changed = XML.replace("FABLED", "FABLED_PLUS");
        let err = write(&changed, HSJSON, 256_589, "src", &path, false).expect_err("内容不同");
        assert!(err.to_string().contains("--force"), "{err}");
        assert_eq!(facts(&path)["mechanics"], json!(["FABLED"]));
        write(&changed, HSJSON, 256_589, "src", &path, true).expect("--force 覆盖");
        assert_eq!(facts(&path)["mechanics"], json!(["FABLED_PLUS"]));
        let _ = fs::remove_file(&path);
    }

    fn builds(doc: &Value) -> Vec<&str> {
        doc["builds"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect()
    }

    /// 写入新 build 后只留它与金标 build，旧的随包 build 不再累积；写金标 build 时留最新的那个。
    #[test]
    fn only_the_written_and_golden_builds_are_kept() {
        let path = temp("retain");
        let entry = json!({ "source": "s", "cardDefsSha256": "h", "cards": {} });
        let old = json!({
            "version": 1,
            "builds": { "255026": entry, "255790": entry, "256000": entry }
        });
        fs::write(&path, old.to_string()).unwrap();
        write(XML, HSJSON, 256_589, "src", &path, false).expect("写入");
        let doc: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(builds(&doc), ["255026", "256589"]);
        let tags = doc["builds"]["256589"]["tags"].as_array().unwrap();
        assert_eq!(tags.len(), SUPPLEMENT_TAGS.len() + SUPPLEMENT_ACTIONS.len());
        assert!(
            tags.windows(2).all(|w| w[0].as_str() < w[1].as_str()),
            "排好序、不重复"
        );
        let _ = fs::remove_file(&path);

        let mut doc = json!({
            "version": 1,
            "builds": { "255026": entry, "256000": entry, "256589": entry }
        });
        assert_eq!(retain_bundled_and_golden(&mut doc, 255_026), ["256000"]);
        assert_eq!(builds(&doc), ["255026", "256589"]);
    }

    /// 金标回放快照的 build 就是保留的金标 build。
    #[test]
    fn golden_build_matches_the_replay_snapshot() {
        use std::io::Read as _;
        let gz = node::repo_root()
            .unwrap()
            .join("fixtures/golden/cards/cards-snapshot-255026.json.gz");
        let mut head = String::new();
        flate2::read::GzDecoder::new(fs::File::open(gz).unwrap())
            .take(4096)
            .read_to_string(&mut head)
            .unwrap();
        let at = head.find("\"build\":").unwrap() + "\"build\":".len();
        let build: String = head[at..]
            .trim_start()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        assert_eq!(build.parse::<i64>().unwrap(), GOLDEN_FACTS_BUILD);
    }
}
