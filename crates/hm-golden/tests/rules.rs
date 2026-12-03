//! 规则表金标对拍（`fixtures/golden/rules/`）。
//!
//! * `secrets.json` —— 56 条 DSL 条件 × 32 个 ctx 的判定矩阵、82 项触发表、
//!   触发倒排（`secretsEliminatedBy` 逐 ctx）、`secretTriggerInfo` / `normalizeSecretId`；
//! * `pools.json` —— `poolKindOf` / `hasDeclaredPoolRule` / `drawPoolOf` / `genPoolOf`
//!   对 359 个探针的判定、`cardMatchesDrawPool` 的 221 × 8 判定矩阵、
//!   12 张计数器白名单与 `idsTouchCounter` / `bgPoolBaseId`。
//!
//! 全部输入都从金标里反序列化，不在 Rust 侧另抄一份构造参数——参数抄错会让对拍变成
//! 「自己和自己比」。

use hm_core::bg::pool::bg_pool_base_id;
use hm_core::rules::pools::{card_matches_draw_pool, DrawPoolCard};
use hm_core::rules::secrets::{SecretConditionRule, SecretTrigger, SecretTriggerCtx};
use hm_core::tracker::rules_api::{RulesProvider, COUNTER_TABLES_ALL};
use hm_golden::{as_str, assert_json_eq, checked_rules as rules, read_golden};
use serde_json::{json, Map, Value};

/// 金标里的 `ctxMatrix`：`[{ label, ctx }]` → `[(label, ctx)]`。
fn ctx_matrix(doc: &Value) -> Vec<(String, SecretTriggerCtx)> {
    doc["ctxMatrix"]
        .as_array()
        .expect("ctxMatrix 应是数组")
        .iter()
        .map(|row| {
            let ctx: SecretTriggerCtx =
                serde_json::from_value(row["ctx"].clone()).expect("ctx 应可反序列化");
            (as_str(row, "label"), ctx)
        })
        .collect()
}

#[test]
fn secret_dsl_decision_matrix_matches() {
    let doc = read_golden("rules/secrets.json");
    let set = rules();
    let matrix = ctx_matrix(&doc);
    assert_eq!(matrix.len(), 32, "ctx 矩阵应覆盖 32 组上下文");

    let conditions = doc["conditions"]
        .as_object()
        .expect("conditions 应是按 cardId 键控的对象");
    assert_eq!(conditions.len(), 56);
    for (card_id, row) in conditions {
        let rule: SecretConditionRule =
            serde_json::from_value(row["rule"].clone()).expect("rule 应可反序列化");
        // 规则本身也对拍：Rust 的结构体不得丢字段。
        assert_json_eq(
            &format!("conditions.{card_id}.rule"),
            &serde_json::to_value(&rule).expect("序列化不应失败"),
            &row["rule"],
        );
        let eval = set.secrets().compile_secret_condition(&rule);
        let got: Value = matrix
            .iter()
            .map(|(label, ctx)| json!({ "ctx": label, "eliminates": eval(ctx) }))
            .collect::<Vec<_>>()
            .into();
        assert_json_eq(
            &format!("conditions.{card_id}.results"),
            &got,
            &row["results"],
        );
    }
}

#[test]
fn trigger_table_and_manual_only_match() {
    let doc = read_golden("rules/secrets.json");
    let set = rules();

    let want = doc["triggerTable"]
        .as_object()
        .expect("triggerTable 应是对象");
    assert_eq!(want.len(), 82);
    let got: Map<String, Value> = set
        .secrets()
        .triggers()
        .iter()
        .map(|(id, list)| {
            (
                id.clone(),
                serde_json::to_value(list).expect("序列化不应失败"),
            )
        })
        .collect();
    assert_json_eq("triggerTable", &Value::Object(got), &doc["triggerTable"]);

    let mut manual: Vec<String> = set.secrets().manual_only_ids().iter().cloned().collect();
    manual.sort_unstable();
    assert_json_eq(
        "manualOnly",
        &serde_json::to_value(&manual).expect("序列化不应失败"),
        &doc["manualOnly"],
    );
}

#[test]
fn trigger_info_and_id_normalization_match() {
    let doc = read_golden("rules/secrets.json");
    let set = rules();

    for (id, want) in doc["triggerInfo"].as_object().expect("应是对象") {
        let got = serde_json::to_value(set.secret_trigger_info(id)).expect("序列化不应失败");
        assert_json_eq(&format!("triggerInfo[{id}]"), &got, want);
    }
    for (id, want) in doc["normalizeSecretId"].as_object().expect("应是对象") {
        let got = Value::from(set.normalize_secret_id(id));
        assert_json_eq(&format!("normalizeSecretId[{id}]"), &got, want);
    }
}

#[test]
fn eliminations_per_trigger_and_ctx_match() {
    let doc = read_golden("rules/secrets.json");
    let set = rules();
    let matrix = ctx_matrix(&doc);

    let rows = doc["eliminations"]
        .as_object()
        .expect("eliminations 应是按 trigger 键控的对象");
    assert_eq!(rows.len(), 20, "20 个触发各一项");
    for (trigger_key, row) in rows {
        let trigger: SecretTrigger = serde_json::from_value(Value::String(trigger_key.clone()))
            .expect("trigger 应可反序列化");
        let by_ctx: Value = matrix
            .iter()
            .map(|(label, ctx)| {
                let mut ids = set.secrets_eliminated_by(trigger, Some(ctx));
                ids.sort_unstable();
                json!({ "ctx": label, "ids": ids })
            })
            .collect::<Vec<_>>()
            .into();
        assert_json_eq(
            &format!("eliminations[{}].byCtx", trigger.as_str()),
            &by_ctx,
            &row["byCtx"],
        );
        let mut no_ctx = set.secrets_eliminated_by(trigger, None);
        no_ctx.sort_unstable();
        assert_json_eq(
            &format!("eliminations[{}].noCtx", trigger.as_str()),
            &serde_json::to_value(&no_ctx).expect("序列化不应失败"),
            &row["noCtx"],
        );
    }
}

#[test]
fn pool_kinds_and_declared_rules_match() {
    let doc = read_golden("rules/pools.json");
    let set = rules();
    let rows = doc["poolKinds"].as_array().expect("poolKinds 应是数组");
    // 359 个探针 + 221 条 drawPoolMatches = MANIFEST 记的 580 个 rules/pools case。
    assert_eq!(rows.len(), 359);
    for row in rows {
        let card_id = as_str(row, "cardId");
        let got = json!({
            "cardId": card_id,
            "declared": set.has_declared_pool_rule(&card_id),
            "kind": set.pool_kind_of(&card_id).map(|k| k.as_str()),
            // 金标仍带这一列，取值与 kind 相同
            "kindWithName": set.pool_kind_of(&card_id).map(|k| k.as_str()),
            "drawPool": set.draw_pool_of(&card_id),
            "genPool": set.gen_pool_of(&card_id),
        });
        assert_json_eq(&format!("poolKinds[{card_id}]"), &got, row);
    }
}

#[test]
fn draw_pool_match_matrix_matches() {
    let doc = read_golden("rules/pools.json");
    let set = rules();

    let samples: Vec<(String, DrawPoolCard)> = doc["sampleCards"]
        .as_array()
        .expect("sampleCards 应是数组")
        .iter()
        .map(|row| {
            let card: DrawPoolCard =
                serde_json::from_value(row["card"].clone()).expect("card 应可反序列化");
            // 样例卡本身也对拍，确保字段没在 Rust 侧掉字段。
            assert_json_eq(
                &format!("sampleCards.{}", as_str(row, "label")),
                &serde_json::to_value(&card).expect("序列化不应失败"),
                &row["card"],
            );
            (as_str(row, "label"), card)
        })
        .collect();
    assert_eq!(samples.len(), 8);

    let rows = doc["drawPoolMatches"].as_array().expect("应是数组");
    assert_eq!(rows.len(), 221);
    for row in rows {
        let card_id = as_str(row, "cardId");
        let filter = set
            .draw_pool_of(&card_id)
            .unwrap_or_else(|| panic!("{card_id} 应在抽牌池表里"));
        assert_json_eq(
            &format!("drawPoolMatches[{card_id}].filter"),
            &serde_json::to_value(filter).expect("序列化不应失败"),
            &row["filter"],
        );
        let matches: Value = samples
            .iter()
            .map(|(label, card)| {
                json!({ "card": label, "match": card_matches_draw_pool(card, filter) })
            })
            .collect::<Vec<_>>()
            .into();
        assert_json_eq(
            &format!("drawPoolMatches[{card_id}].matches"),
            &matches,
            &row["matches"],
        );
    }
}

#[test]
fn counter_tables_and_touch_helpers_match() {
    let doc = read_golden("rules/pools.json");
    let set = rules();
    let counters = set.special_counters();

    let want = doc["counterTables"].as_object().expect("应是对象");
    assert_eq!(want.len(), 12);
    for (name, ids) in want {
        let mut got: Vec<String> = counters.table(name).iter().cloned().collect();
        got.sort_unstable();
        assert_json_eq(
            &format!("counterTables.{name}"),
            &serde_json::to_value(&got).expect("序列化不应失败"),
            ids,
        );
    }

    // `counterIds` = 12 张表 id 的并集，按码点序（与导出器同口径）。
    let mut all: Vec<String> = {
        let mut set_ids: indexmap::IndexSet<String> = indexmap::IndexSet::new();
        for name in want.keys() {
            for id in counters.table(name) {
                set_ids.insert(id.clone());
            }
        }
        set_ids.into_iter().collect()
    };
    all.sort_unstable();

    for row in doc["idsTouchCounter"].as_array().expect("应是数组") {
        let name = as_str(row, "table");
        let table = COUNTER_TABLES_ALL
            .into_iter()
            .find(|t| t.as_key() == name)
            .expect("生产计数表");
        let got = json!({
            "table": name,
            "hitsFirst": set.ids_touch_counter(&all.iter().take(1).map(String::as_str).collect::<Vec<_>>(), table),
            "hitsNone": set.ids_touch_counter(&["NOT_A_CARD"], table),
            "hitsAll": set.ids_touch_counter(&all.iter().map(String::as_str).collect::<Vec<_>>(), table),
        });
        assert_json_eq(&format!("idsTouchCounter.{name}"), &got, row);
    }

    for row in doc["bgPoolBaseId"].as_array().expect("应是数组") {
        let id = as_str(row, "id");
        let got = json!({ "id": id, "base": bg_pool_base_id(&id) });
        assert_json_eq(&format!("bgPoolBaseId[{id}]"), &got, row);
    }
}

/// 每张表的 `gameBuild` 取**它自己文件头**的值（此前被第一份文件的值统一覆盖，
/// deckModel.json 按 251952 核过、登记出来却是 244584）。 文件头直接读 JSON，不经装表逻辑。
#[test]
fn rule_tables_carry_the_file_game_build() {
    let set = rules();
    let (_, bad) = set.rule_tables_checked();
    assert!(bad.is_empty(), "规则表登记失败：{bad:?}");
    let header_build = |file: &str| -> Option<String> {
        let path = hm_golden::repo_root().join("data").join("rules").join(file);
        let text = std::fs::read_to_string(path).expect("读规则文件");
        let doc: Value = serde_json::from_str(&text).expect("规则文件是 JSON");
        doc["gameBuild"].as_str().map(str::to_owned)
    };
    let tables = set.rule_tables_by_file();
    for (file, t) in &tables {
        assert_eq!(
            t.game_build,
            header_build(file),
            "{} 的 gameBuild 未随 {file} 文件头填入",
            t.name
        );
    }
    assert!(tables.iter().any(|(_, t)| t.name == "SECRET_TRIGGERS"));
    assert!(tables
        .iter()
        .any(|(_, t)| t.name == "LIBRAM_REDUCTION_ON_DEATH"));
    assert!(tables
        .iter()
        .any(|(f, t)| *f == "deckModel.json" && t.game_build.as_deref() == Some("258741")));
    assert!(tables
        .iter()
        .any(|(f, t)| *f == "specialCounters.json" && t.game_build.as_deref() == Some("258741")));
}

/// `deckModel.json` 逐条核对随包卡库快照：每个 id 都存在、类型符合表语义，
/// 备牌区主人登记的 `dbfId` 与卡库一致——拼错 id / 抄错 dbf 不会再静默失效。
#[test]
fn deck_model_ids_exist_in_card_snapshot() {
    use hm_core::CardsDb as _;
    let snapshot = hm_golden::repo_root()
        .join("data")
        .join("cards-snapshot-zhCN.json.gz");
    let db =
        hm_golden::cards_fixture::FixtureCardsDb::from_snapshot(&snapshot).expect("读随包卡库快照");
    let set = rules();
    let model = set.deck_model();
    let (tables, bad) = set.rule_tables_checked();
    assert!(bad.is_empty(), "{bad:?}");
    let mut checked = 0;
    for t in tables.iter().filter(|t| t.name.starts_with("DECK_MODEL_")) {
        let types = t
            .expect
            .as_ref()
            .and_then(|e| e.types.clone())
            .unwrap_or_default();
        for id in &t.ids {
            let card = db
                .get(id)
                .unwrap_or_else(|| panic!("{}：{id} 不在卡库快照里", t.name));
            let ty = card.card_type.clone().unwrap_or_default();
            assert!(
                types.contains(&ty),
                "{}：{id} 的类型 {ty} 不在 {types:?}",
                t.name
            );
            checked += 1;
        }
    }
    assert_eq!(
        checked, 138,
        "All registered deck-model keys, display endpoints, and Arena sideboard cards exist"
    );
    assert!(model.is_unreliable_creator("TLC_515"));
    assert!(model.is_unreliable_creator("TLC_515e"));
    assert_eq!(model.creator_display_parent("AT_061e"), Some("AT_061"));
    for (dbf, kind) in model.sideboards_by_dbf() {
        let card = db
            .get_by_dbf(*dbf)
            .unwrap_or_else(|| panic!("dbfId {dbf} 不在卡库快照里"));
        assert_eq!(
            set.sideboard_kind(Some(&card.id), 0),
            Some(*kind),
            "dbfId {dbf} 对应的卡 {} 与规则表登记的主人不一致",
            card.id
        );
    }
}
