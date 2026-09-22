//! 云统计解析金标对拍（W1-cards-cloud）。
//!
//! 读 `fixtures/golden/cloud/<endpoint>/{input.json,parsed.json}`——由 TS 侧
//! `npm run dump-golden`（`archive/electron-ts:src/main/tools/goldenDomains.ts` 的 `dumpCloud`）产出，
//! 输入是写死的确定性载荷，期望是 `archive/electron-ts:src/main/cloudParse.ts` 的**真实产物**。
//!
//! 对拍口径（规格 §2.3）：canonical JSON 逐字段相等，`1` 与 `1.0` 视为相等，
//! 浮点允许 `abs < 1e-9` 的末位差（由 [`hm_golden::json_eq_canonical`] 实现）。
//!
//! 七组：`bg-hero-stats` / `arena-class-stats` / `constructed-archetypes` /
//! `arena-discover-pool` / `arena-card-stats` / `constructed-card-stats` / `pure`。

use hm_data::cloud::parse;
use serde_json::Value;
use std::path::PathBuf;

fn cloud_dir(endpoint: &str) -> PathBuf {
    hm_golden::golden_root().join("cloud").join(endpoint)
}

/// 读一组 `{input,parsed}`；金标未导出时返回 `None`（调用方 skip 而不是红）。
fn load_case(endpoint: &str) -> Option<(Vec<Value>, Vec<Value>)> {
    let dir = cloud_dir(endpoint);
    if !dir.is_dir() {
        println!(
            "skip: cloud/{endpoint} —— 金标尚未导出（{}）",
            dir.display()
        );
        return None;
    }
    let read = |name: &str| -> Vec<Value> {
        let path = dir.join(name);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("读 {} 失败：{e}", path.display()));
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("解析 {} 失败：{e}", path.display()))
    };
    Some((read("input.json"), read("parsed.json")))
}

/// 逐条比对；不等时把两侧 canonical JSON 都打出来，便于一眼看出差在哪个字段。
fn assert_cases(
    endpoint: &str,
    inputs: &[Value],
    expected: &[Value],
    parse: impl Fn(&Value) -> Value,
) {
    assert_eq!(
        inputs.len(),
        expected.len(),
        "cloud/{endpoint}: input 与 parsed 条数不一致"
    );
    for (i, (input, want)) in inputs.iter().zip(expected).enumerate() {
        let got = parse(input);
        assert!(
            hm_golden::json_eq_canonical(&got, want),
            "cloud/{endpoint} 第 {i} 条不一致\n  got:  {got}\n  want: {want}\n  input: {input}"
        );
    }
}

/// `Map<String, T>` → JSON 对象（TS 侧 `mapToObject` 的等价物）。
fn map_to_value<T: serde::Serialize>(map: &indexmap::IndexMap<String, T>) -> Value {
    serde_json::to_value(map).expect("序列化 Map 失败")
}

#[test]
fn bg_hero_stats_matches_ts() {
    let Some((inputs, expected)) = load_case("bg-hero-stats") else {
        return;
    };
    assert_cases("bg-hero-stats", &inputs, &expected, |input| {
        map_to_value(&parse::parse_bg_hero_stats(input))
    });
}

#[test]
fn arena_class_stats_matches_ts() {
    let Some((inputs, expected)) = load_case("arena-class-stats") else {
        return;
    };
    assert_cases("arena-class-stats", &inputs, &expected, |input| {
        map_to_value(&parse::parse_arena_class_stats(input))
    });
}

#[test]
fn constructed_archetypes_matches_ts() {
    let Some((inputs, expected)) = load_case("constructed-archetypes") else {
        return;
    };
    assert_cases("constructed-archetypes", &inputs, &expected, |input| {
        map_to_value(&parse::parse_constructed_archetypes(input))
    });
}

#[test]
fn arena_discover_pool_matches_ts() {
    let Some((inputs, expected)) = load_case("arena-discover-pool") else {
        return;
    };
    assert_cases("arena-discover-pool", &inputs, &expected, |input| {
        serde_json::to_value(parse::parse_arena_discover_pool(input)).expect("序列化失败")
    });
}

#[test]
fn arena_card_stats_matches_ts() {
    // 这一组的 input 每条是 `{ match, draft }` 两份载荷
    let Some((inputs, expected)) = load_case("arena-card-stats") else {
        return;
    };
    assert_cases("arena-card-stats", &inputs, &expected, |input| {
        let match_json = input.get("match").cloned().unwrap_or(Value::Null);
        let draft_json = input.get("draft").cloned().unwrap_or(Value::Null);
        map_to_value(&parse::parse_arena_card_stats(
            &match_json,
            Some(&draft_json),
        ))
    });
}

#[test]
fn constructed_card_stats_matches_ts() {
    // 这一组的 input 每条是 `ConstructedCardDataRow[][]`
    let Some((inputs, expected)) = load_case("constructed-card-stats") else {
        return;
    };
    assert_cases("constructed-card-stats", &inputs, &expected, |input| {
        let lists: Vec<Vec<parse::ConstructedCardDataRow>> =
            serde_json::from_value(input.clone()).expect("cardsDataLists 解析失败");
        map_to_value(&parse::parse_constructed_card_stats(&lists))
    });
}

#[test]
fn pure_vectors_match_ts() {
    let dir = cloud_dir("pure");
    if !dir.is_dir() {
        println!("skip: cloud/pure —— 金标尚未导出（{}）", dir.display());
        return;
    }
    let text =
        std::fs::read_to_string(dir.join("vectors.json")).expect("读 pure/vectors.json 失败");
    let vectors: Value = serde_json::from_str(&text).expect("解析 pure/vectors.json 失败");

    // winrateScaleOf：整份 payload 判单位（D-14）
    for case in vectors["winrateScaleOf"]
        .as_array()
        .expect("winrateScaleOf")
    {
        let values: Vec<Option<f64>> = case["input"]
            .as_array()
            .expect("input")
            .iter()
            .map(serde_json::Value::as_f64)
            .collect();
        let probe = case["probe"].as_f64().expect("probe");
        let want = case["out"].as_f64().expect("out");
        let got = parse::winrate_scale_of(&values).apply(probe);
        assert!(
            (got - want).abs() < 1e-9,
            "winrateScaleOf({:?})({probe}) = {got}，期望 {want}",
            case["input"]
        );
    }

    // wrapCache：磁盘信封形状（fetchedAt 必须在最前）
    let want_envelope = &vectors["wrapCache"];
    let got_envelope = serde_json::to_value(parse::wrap_cache(
        want_envelope["data"].clone(),
        want_envelope["fetchedAt"].as_f64().expect("fetchedAt"),
    ))
    .expect("序列化信封失败");
    assert!(
        hm_golden::json_eq_canonical(&got_envelope, want_envelope),
        "wrapCache 不一致\n  got:  {got_envelope}\n  want: {want_envelope}"
    );
    assert!(
        serde_json::to_string(&parse::wrap_cache(serde_json::json!({ "a": 1 }), 1.0))
            .expect("序列化失败")
            .starts_with(r#"{"fetchedAt":"#),
        "fetchedAt 必须写在最前（服务层只读 64 字节头取它）"
    );

    // isCacheFresh：TTL 判定（now 取 MANIFEST 里的 GOLDEN_NOW_MS）
    let now = manifest_now_ms();
    for case in vectors["isCacheFresh"].as_array().expect("isCacheFresh") {
        let fetched_at = case["fetchedAt"].as_f64().expect("fetchedAt");
        let want = case["fresh"].as_bool().expect("fresh");
        let got = parse::is_cache_fresh(fetched_at, now, parse::CLOUD_CACHE_TTL_MS as f64);
        assert_eq!(got, want, "isCacheFresh({fetched_at}, {now}) 应为 {want}");
    }

    // constructedCacheSliceKey：标准沿用旧键，狂野加前缀
    for case in vectors["constructedCacheSliceKey"]
        .as_array()
        .expect("constructedCacheSliceKey")
    {
        let args = case["args"].as_array().expect("args");
        let got = parse::constructed_cache_slice_key(
            args[0].as_str().expect("format"),
            args[1].as_str().expect("rank"),
            args[2].as_str().expect("time"),
        );
        assert_eq!(got, case["key"].as_str().expect("key"), "args={args:?}");
    }
}

/// 金标导出时钉死的逻辑时钟（`fixtures/golden/MANIFEST.json` 的 `nowMs`）。
fn manifest_now_ms() -> f64 {
    let path = hm_golden::golden_root().join("MANIFEST.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("读 {} 失败：{e}", path.display()));
    let manifest: Value = serde_json::from_str(&text).expect("解析 MANIFEST.json 失败");
    manifest["nowMs"].as_f64().expect("MANIFEST.nowMs")
}

#[test]
fn all_seven_cloud_cases_are_covered() {
    let root = hm_golden::golden_root().join("cloud");
    if !root.is_dir() {
        println!("skip: cloud/ 金标尚未导出");
        return;
    }
    let mut dirs: Vec<String> = std::fs::read_dir(&root)
        .expect("读 fixtures/golden/cloud 失败")
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    dirs.sort();
    // 本文件必须把七组全部对拍到：新增端点时这条断言会先红
    assert_eq!(
        dirs,
        vec![
            "arena-card-stats".to_string(),
            "arena-class-stats".into(),
            "arena-discover-pool".into(),
            "bg-hero-stats".into(),
            "constructed-archetypes".into(),
            "constructed-card-stats".into(),
            "pure".into(),
        ],
        "cloud 金标目录集合变了，cloud_parse.rs 需要同步"
    );
}
