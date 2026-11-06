//! `build-rule-fixture` 的 Rust 移植（批 0 ④，x0-xtask-b；JS 版已随 de-npm 删除）。
//!
//! 规则表一致性夹具（C-12）：从 HearthstoneJSON 全量 enUS cards.json 抽出
//! `fixtures/rules/rule-cards.json`（prettier 排版，与 JS 版逐字节相同），供
//! `crates/hm-golden/tests/rule_tables.rs` 逐表核对。夹具收两类卡：规则表引用到的 id（由 Rust 侧
//! `RuleSet::rule_tables()` 经 `HM_RULE_IDS_OUT` 写出）与全部可收藏奥秘。
//!
//! 参数与 JS 版相同：`--cards <file>`（离线；不给时经 curl 联网拉取）、`--out <file>`、
//! `--ids <file>`（直接给 id 列表，跳过 cargo）、`--source <s>`（写进夹具头的来源说明）。
//! 表内 id 在 cards.json 中找不到时退出码 1 并列出——先改表再生成。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use super::build_genpool::clean_card_text;
use crate::jscompat::json::{self, is_str, js_str, obj, truthy, JsValue, OrderedMap};
use crate::jscompat::{node, prettier};

const URL: &str = "https://api.hearthstonejson.com/v1/latest/enUS/cards.json";

pub fn run(args: &[String]) -> crate::Result<ExitCode> {
    let root = node::repo_root()?;
    let cards_path = node::arg(args, "--cards");
    let out_path = node::arg(args, "--out").map_or_else(
        || root.join("fixtures").join("rules").join("rule-cards.json"),
        PathBuf::from,
    );

    let cards_text = match &cards_path {
        Some(p) => node::read_text(Path::new(p))?,
        None => node::fetch_text(URL)?,
    };
    let JsValue::Array(cards) = json::parse(&cards_text)? else {
        return Err("cards.map is not a function（cards.json 顶层不是数组）".into());
    };
    // new Map(cards.map((c) => [c.id, c]))：同 id 后者覆盖前者
    let mut by_id: HashMap<&str, &JsValue> = HashMap::new();
    for card in &cards {
        if let Some(JsValue::String(id)) = card.get("id") {
            by_id.insert(id.as_str(), card);
        }
    }

    let ids = rule_card_ids(args, &root)?;
    let mut out: OrderedMap<JsValue> = OrderedMap::new();
    let mut missing: Vec<&str> = Vec::new();
    for id in &ids {
        // 表用剥前缀的基础 id；直接进核心系列的卡（如 CORE_CATA_002）没有裸 id，按别名回查
        let found = by_id
            .get(id.as_str())
            .or_else(|| by_id.get(format!("CORE_{id}").as_str()))
            .or_else(|| by_id.get(format!("VAN_{id}").as_str()))
            .copied();
        let Some(card) = found else {
            missing.push(id);
            continue;
        };
        out.insert(id.clone(), row(Some(&js_str(id)), card));
    }
    for card in &cards {
        let secret = truthy(card.get("collectible"))
            && is_str(card.get("type"), "SPELL")
            && has_secret(card.get("mechanics"));
        if !secret {
            continue;
        }
        let key = json::to_js_string(card.get("id"));
        if !out.contains(&key) {
            out.insert(key, row(card.get("id"), card));
        }
    }

    if !missing.is_empty() {
        eprintln!(
            "规则表里有 {} 个 id 在 cards.json 中不存在：",
            missing.len()
        );
        for id in &missing {
            eprintln!("  {id}");
        }
        return Ok(ExitCode::from(1));
    }

    let mut rows: Vec<(&str, &JsValue)> = out.iter().collect();
    rows.sort_by(|a, b| node::js_cmp(a.0, b.0));
    let count = rows.len();
    let source = node::arg(args, "--source").unwrap_or_else(|| match &cards_path {
        Some(p) => node::basename(p),
        None => URL.to_string(),
    });
    let doc = obj(vec![
        ("source", Some(js_str(&source))),
        ("generated", Some(js_str(&node::today_iso()))),
        (
            "cards",
            Some(JsValue::Array(
                rows.into_iter().map(|(_, r)| r.clone()).collect(),
            )),
        ),
    ]);
    if let Some(dir) = out_path.parent() {
        fs::create_dir_all(dir)?;
    }
    // 生成物必须自带仓库格式（format:check 覆盖 fixtures/rules/）：输入是 JSON.stringify(doc, null, 2)
    let text = prettier::format_json(&doc, true, &out_path)?;
    fs::write(&out_path, text)?;
    println!(
        "wrote {count} cards to {}",
        node::relative(&root, &out_path)?
    );
    Ok(ExitCode::SUCCESS)
}

/// `(c.mechanics ?? []).includes('SECRET')`
fn has_secret(mechanics: Option<&JsValue>) -> bool {
    match mechanics {
        Some(JsValue::Array(items)) => items.iter().any(|m| m.as_str() == Some("SECRET")),
        Some(JsValue::String(s)) => s.contains("SECRET"),
        _ => false,
    }
}

fn non_empty_array(v: Option<&JsValue>) -> bool {
    matches!(v, Some(JsValue::Array(items)) if !items.is_empty())
}

/// 夹具一行：键序与 JS 版 `row()` 的对象字面量一致，undefined 的键不出现。
fn row(id: Option<&JsValue>, card: &JsValue) -> JsValue {
    let field = |key: &str| card.get(key).cloned();
    let cost = match card.get("cost") {
        None | Some(JsValue::Null) => JsValue::Number(0.0),
        Some(v) => v.clone(),
    };
    let mut fields: Vec<(&str, Option<JsValue>)> = vec![
        ("id", id.cloned()),
        ("name", field("name")),
        ("type", field("type")),
        ("cost", Some(cost)),
    ];
    if card.get("id") != id {
        fields.push(("via", field("id")));
    }
    if truthy(card.get("cardClass")) {
        fields.push(("cardClass", field("cardClass")));
    }
    for key in ["classes", "mechanics", "referencedTags"] {
        if non_empty_array(card.get(key)) {
            fields.push((key, field(key)));
        }
    }
    if non_empty_array(card.get("races")) {
        fields.push(("races", field("races")));
    } else if truthy(card.get("race")) {
        fields.push((
            "races",
            Some(JsValue::Array(vec![field("race").unwrap_or(JsValue::Null)])),
        ));
    }
    for key in ["spellSchool", "rarity", "set"] {
        if truthy(card.get(key)) {
            fields.push((key, field(key)));
        }
    }
    if truthy(card.get("collectible")) {
        fields.push(("collectible", Some(JsValue::Bool(true))));
    }
    let text = clean_card_text(card.get("text"));
    if !text.is_empty() {
        fields.push(("text", Some(js_str(&text))));
    }
    obj(fields)
}

/// 规则表引用到的 id：`--ids` 给了就读文件，否则跑 cargo 测试经 `HM_RULE_IDS_OUT` 写出。
fn rule_card_ids(args: &[String], root: &Path) -> crate::Result<Vec<String>> {
    let text = match node::arg(args, "--ids").filter(|given| !given.is_empty()) {
        Some(given) => node::read_text(Path::new(&given))?,
        None => dump_ids_with_cargo(root)?,
    };
    let JsValue::Array(items) = json::parse(&text)? else {
        return Err("规则表 id 列表不是数组".into());
    };
    let mut ids = Vec::with_capacity(items.len());
    for item in &items {
        let Some(id) = item.as_str() else {
            return Err("规则表 id 列表里有非字符串项（Rust 版只认字符串 id）".into());
        };
        ids.push(id.to_string());
    }
    Ok(ids)
}

fn dump_ids_with_cargo(root: &Path) -> crate::Result<String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let dir = std::env::temp_dir().join(format!("hm-rule-ids-{}-{nanos:x}", std::process::id()));
    fs::create_dir_all(&dir)?;
    let out = dir.join("ids.json");
    let status = Command::new("cargo")
        .args([
            "test",
            "-p",
            "hm-golden",
            "--test",
            "rule_tables",
            "dump_rule_card_ids_for_fixture_script",
            "--",
            "--exact",
        ])
        .current_dir(root)
        .stdin(Stdio::null())
        .env("HM_RULE_IDS_OUT", &out)
        .env("CARGO_INCREMENTAL", "0")
        .status()?;
    if !status.success() {
        return Err(format!(
            "Command failed: cargo test -p hm-golden --test rule_tables \
             dump_rule_card_ids_for_fixture_script -- --exact（{status}）"
        )
        .into());
    }
    Ok(node::read_text(&out)?)
}

#[cfg(test)]
mod tests {
    use super::row;
    use crate::jscompat::json::{self, stringify};

    #[test]
    fn row_keeps_js_key_order_and_drops_undefined() {
        let card = json::parse(
            r#"{"id":"CORE_EX1_610","name":"Explosive Trap","type":"SPELL","cardClass":"HUNTER",
                "mechanics":["SECRET"],"race":"BEAST","rarity":"COMMON","set":"CORE",
                "collectible":true,"text":"<b>Secret:</b> When your hero is attacked, deal $2 damage."}"#,
        )
        .unwrap();
        let id = json::parse("\"EX1_610\"").unwrap();
        assert_eq!(
            stringify(&row(Some(&id), &card), ""),
            r#"{"id":"EX1_610","name":"Explosive Trap","type":"SPELL","cost":0,"via":"CORE_EX1_610","cardClass":"HUNTER","mechanics":["SECRET"],"races":["BEAST"],"rarity":"COMMON","set":"CORE","collectible":true,"text":"Secret: When your hero is attacked, deal $2 damage."}"#
        );
    }
}
