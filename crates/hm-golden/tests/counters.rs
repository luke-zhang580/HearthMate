//! 计数器纯函数金标对拍（`fixtures/golden/counters/vectors.json`）。
//!
//! 覆盖 `hs/specialCounters.ts` 的默认模式表与设置清洗，以及与对局状态无关的算术
//! （克苏恩件数 / 泰坦技能 / 战棋池份数）。
//!
//! 计数器 **id 表**不再比冻结向量：与 `src/shared/counters.ts` 的同序同集由对拍向量 `specialCounterIds`
//!（hm-app `tests/ts_contract.rs` 生成）在 `src/test/contractVectors.test.ts` 逐项比对（AR-13；r7-wasm0a 起
//! Rust 不再读 TS 源码，`hm_core::counters` 的用例只锁 Rust 侧三处登记互相一致）；
//! 三态可见性只在渲染层，不再对拍。
//! 对局内的计数值走 `power/**/vm.json`，由 `tests/tracker_vm.rs` 对拍。

use hm_core::counters::{default_counter_modes, sanitize_counter_modes};
use hm_core::rules::special_counters::{bg_pool_copies_for_tier, bg_pool_remaining};
use hm_core::tracker::{counters::cthun_pieces_count, views::titan_abilities_used};
use hm_golden::{assert_json_eq, read_golden};
use serde_json::{json, Value};

#[test]
fn default_counter_modes_match() {
    let doc = read_golden("counters/vectors.json");
    assert_json_eq(
        "defaultCounterModes",
        &serde_json::to_value(default_counter_modes()).expect("序列化不应失败"),
        &doc["defaultCounterModes"],
    );
}

#[test]
fn sanitize_counter_modes_matches() {
    let doc = read_golden("counters/vectors.json");
    // 导出器的入参：undefined / null / {} / 合法覆盖 / 非法值 / 非对象。
    // TS 的 undefined 与 null 在 canonical JSON 里都写成 null，两行入参相同、结果也相同。
    let inputs = [
        Value::Null,
        Value::Null,
        json!({}),
        json!({ "dragon": { "mine": "always", "opp": "never" } }),
        json!({ "dragon": { "mine": "nonsense" } }),
        json!("not-an-object"),
    ];
    let want = doc["sanitizeCounterModes"].as_array().expect("应是数组");
    assert_eq!(want.len(), inputs.len());
    for (i, (raw, row)) in inputs.iter().zip(want.iter()).enumerate() {
        let raw_arg = (!raw.is_null()).then_some(raw);
        let out = sanitize_counter_modes(raw_arg)
            .map_or(Value::Null, |m| serde_json::to_value(m).expect("序列化"));
        assert_json_eq(
            &format!("sanitizeCounterModes[{i}]"),
            &json!({ "input": raw, "out": out }),
            row,
        );
    }
}

#[test]
fn arithmetic_helpers_match() {
    let doc = read_golden("counters/vectors.json");

    let rows: Vec<Value> = [[0, 0, 0, 0], [1, 0, 0, 0], [1, 1, 1, 1], [2, 3, 4, 5]]
        .into_iter()
        .map(|[e, b, m, h]| json!({ "args": [e, b, m, h], "out": cthun_pieces_count(e, b, m, h) }))
        .collect();
    assert_json_eq(
        "cthunPiecesCount",
        &Value::Array(rows),
        &doc["cthunPiecesCount"],
    );

    let rows: Vec<Value> = [[0, 0, 0], [1, 0, 1], [1, 1, 1]]
        .into_iter()
        .map(|[a, b, c]| json!({ "args": [a, b, c], "out": titan_abilities_used(a, b, c) }))
        .collect();
    assert_json_eq(
        "titanAbilitiesUsed",
        &Value::Array(rows),
        &doc["titanAbilitiesUsed"],
    );

    let mut rows = vec![json!({ "tier": Value::Null, "out": bg_pool_copies_for_tier(None) })];
    for tier in 0..=8i64 {
        rows.push(json!({ "tier": tier, "out": bg_pool_copies_for_tier(Some(tier)) }));
    }
    assert_json_eq(
        "bgPoolCopiesForTier",
        &Value::Array(rows),
        &doc["bgPoolCopiesForTier"],
    );

    let rows: Vec<Value> = [(0, None), (0, Some(18)), (5, Some(18)), (20, Some(18))]
        .into_iter()
        .map(|(seen, copies)| {
            json!({ "seen": seen, "copies": copies, "out": bg_pool_remaining(seen, copies) })
        })
        .collect();
    assert_json_eq(
        "bgPoolRemaining",
        &Value::Array(rows),
        &doc["bgPoolRemaining"],
    );
}
