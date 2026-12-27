//! 从固定版本的本地 CardDefs 抽取被 CRAFTABLE_OUTPUT_POWER 标记的拼装组件。
//! 来源规则保留在 assemble.json 中；本命令只更新组件事实与可追溯的来源戳。

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use serde_json::{json, Value};

use crate::jscompat::node;

fn attr(event: &BytesStart<'_>, key: &str) -> crate::Result<Option<String>> {
    for value in event.attributes() {
        let value = value?;
        if value.key.as_ref() == key {
            return Ok(Some(
                quick_xml::escape::unescape(value.value.as_ref())?.into_owned(),
            ));
        }
    }
    Ok(None)
}

fn halves(text: &str, id: &str, locale: &str) -> crate::Result<[String; 2]> {
    let Some((top, bottom)) = text.split_once('&') else {
        return Err(format!("{id} {locale} 没有拼装分隔符").into());
    };
    if bottom.contains('&') {
        return Err(format!("{id} {locale} 有多个拼装分隔符").into());
    }
    let tags = regex::Regex::new(r"<[^>]+>")?;
    let clean = |part: &str| {
        let visible = part.split('~').next().unwrap_or_default();
        tags.replace_all(visible, "")
            .replace("[x]", "")
            .replace("[X]", "")
            .replace("&nbsp;", " ")
            .replace(['$', '#'], "")
            .replace('_', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let parts = [clean(top), clean(bottom)];
    if parts.iter().any(String::is_empty) {
        return Err(format!("{id} {locale} 有空的拼装半卡文案").into());
    }
    Ok(parts)
}

#[derive(Default)]
struct Component {
    id: String,
    dbf: Option<String>,
    eligible: bool,
    en: String,
    zh: String,
}

// 核心版死亡侍僧是已手工核对的补录。CardDefs 没有拼装标志或分隔符，
// 只能按确切印次和两种原文拆分，不能把同名的 RLK_121 一起加入。
fn component_text(card: &Component) -> crate::Result<Option<Value>> {
    if card.eligible {
        return Ok(Some(json!({
            "en": halves(&card.en, &card.id, "enUS")?,
            "zh": halves(&card.zh, &card.id, "zhCN")?,
        })));
    }
    if card.id != "CORE_RLK_121" {
        return Ok(None);
    }
    let en = ["After a friendly Undead dies,", "draw a card."];
    let zh = ["在一个友方亡灵死亡后，", "抽一张牌。"];
    if card.dbf.as_deref() != Some("111318") || card.en != en.join(" ") || card.zh != zh.concat() {
        return Err("CORE_RLK_121 身份或卡文已变化，请复核手工拼装拆分".into());
    }
    Ok(Some(json!({ "en": en, "zh": zh })))
}

fn components(xml: &str) -> crate::Result<(String, BTreeMap<String, Value>)> {
    let mut reader = Reader::from_str(xml);
    let mut build = None;
    let mut card = Component::default();
    let mut in_card_text = false;
    let mut out = BTreeMap::new();
    loop {
        match reader.read_event()? {
            Event::Start(event) => match event.name().as_ref() {
                "CardDefs" => build = attr(&event, "build")?,
                "Entity" => {
                    card = Component {
                        id: attr(&event, "CardID")?.ok_or("Entity 缺少 CardID")?,
                        dbf: attr(&event, "ID")?,
                        ..Component::default()
                    };
                }
                "Tag" => in_card_text = attr(&event, "name")?.as_deref() == Some("CARDTEXT"),
                locale @ ("enUS" | "zhCN") if in_card_text => {
                    let raw = reader.read_text(event.name())?;
                    let text = quick_xml::escape::unescape(&raw)?.into_owned();
                    if locale == "enUS" {
                        card.en = text;
                    } else {
                        card.zh = text;
                    }
                }
                _ => {}
            },
            Event::Empty(event) if event.name().as_ref() == "Tag" => {
                if attr(&event, "name")?.as_deref() == Some("CRAFTABLE_OUTPUT_POWER") {
                    card.eligible = attr(&event, "value")?.as_deref() == Some("1");
                }
            }
            Event::End(event) => match event.name().as_ref() {
                "Tag" => in_card_text = false,
                "Entity" => {
                    let Some(value) = component_text(&card)? else {
                        continue;
                    };
                    if out.insert(std::mem::take(&mut card.id), value).is_some() {
                        return Err("CardDefs 有重复的组件 CardID".into());
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    let build = build
        .filter(|s| s.parse::<u64>().is_ok_and(|n| n > 0))
        .ok_or("CardDefs 缺少有效 build")?;
    if out.is_empty() {
        return Err("CardDefs 没有标记的拼装组件".into());
    }
    Ok((build, out))
}

/// relationOverrides 是对着某一版组件来源人工复审的。来源换了而审阅戳没跟上时，规则加载会停用
/// 半段关联查询并留痕；这里在生成时就提醒复审，不悄悄沿用旧戳。
fn stale_relations_review(doc: &Value) -> Option<String> {
    let field = |key: &str| doc.get(key).and_then(Value::as_str).unwrap_or_default();
    (field("relationsGameBuild") != field("gameBuild")
        || field("relationsSourceSha256") != field("sourceSha256"))
    .then(|| {
        format!(
            "relationOverrides 的审阅戳（build {}，sha256 {}）与新组件来源（build {}，sha256 {}）不一致，\
             半段关联查询会停用：复审 relationOverrides 后把 relationsGameBuild / relationsSourceSha256 改成新值",
            field("relationsGameBuild"),
            field("relationsSourceSha256"),
            field("gameBuild"),
            field("sourceSha256"),
        )
    })
}

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let (Some(input), Some(source)) = (node::arg(args, "--card-defs"), node::arg(args, "--source"))
    else {
        eprintln!("用法：cargo xtask-gen build-assemble-snapshot --card-defs <CardDefs.xml> --source <固定版本URL> [--out <file.json>]");
        return Ok(ExitCode::from(2));
    };
    let bytes = fs::read(input)?;
    let (build, cards) = components(std::str::from_utf8(&bytes)?)?;
    let root = node::repo_root()?;
    let template = root.join("data/rules/assemble.json");
    let mut doc: Value = serde_json::from_str(&fs::read_to_string(template)?)?;
    doc["schema"] = "hearthmate.rules.assemble/1".into();
    doc["gameBuild"] = build.into();
    doc["verified"] = node::today_iso().into();
    doc["src"] = source.into();
    doc["sourceSha256"] = node::sha256_hex(&bytes).into();
    doc["components"] = serde_json::to_value(&cards)?;
    let out = node::arg(args, "--out")
        .map_or_else(|| root.join("data/rules/assemble.json"), PathBuf::from);
    let mut text = serde_json::to_string_pretty(&doc)?;
    text.push('\n');
    fs::write(&out, text)?;
    println!("已写入 {}：{} 个拼装组件", out.display(), cards.len());
    if let Some(note) = stale_relations_review(&doc) {
        eprintln!("注意：{note}");
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::{components, stale_relations_review};
    use serde_json::json;

    #[test]
    fn only_the_reviewed_core_acolyte_gets_manual_halves() {
        let xml = r#"<CardDefs build="260747">
            <Entity CardID="RLK_121" ID="80089"></Entity>
            <Entity CardID="CORE_RLK_121" ID="111318">
                <Tag name="CARDTEXT"><enUS>After a friendly Undead dies, draw a card.</enUS>
                <zhCN>在一个友方亡灵死亡后，抽一张牌。</zhCN></Tag>
            </Entity></CardDefs>"#;
        let (_, cards) = components(xml).unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards["CORE_RLK_121"]["en"][1], "draw a card.");
        assert_eq!(cards["CORE_RLK_121"]["zh"][0], "在一个友方亡灵死亡后，");
        for old in ["111318", "Undead", "抽一张牌"] {
            assert!(components(&xml.replace(old, "changed")).is_err());
        }
    }

    #[test]
    fn a_new_component_source_asks_for_a_relations_review() {
        let doc = |build: &str, sha: &str| {
            json!({
                "gameBuild": build,
                "sourceSha256": sha,
                "relationsGameBuild": "256589",
                "relationsSourceSha256": "abc",
            })
        };
        assert_eq!(stale_relations_review(&doc("256589", "abc")), None);
        for stale in [doc("257000", "abc"), doc("256589", "def")] {
            let note = stale_relations_review(&stale).expect("stale stamps");
            assert!(note.contains("relationsGameBuild"), "{note}");
        }
    }
}
