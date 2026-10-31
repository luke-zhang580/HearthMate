//! 卡组码金标对拍（`fixtures/golden/deckstring/`，226 个 case）。
//!
//! - `vectors.json` —— 既有测试里出现过的真实码 / 边界码（含 60 张、4 英雄、备牌区），
//!   逐条比对 `decoded` / `reencoded` / `fingerprint`；
//! - `random-valid.json` —— 固定 seed 的 200 条合法定义，**编解码对偶**都锁住；
//! - `invalid.json` —— 20 条非法码及其**错误消息**（消息本身是契约，ipc 层按它分流）。
//!
//! # `HM_GOLDEN_BLESS=1`：编码口径变更时重写金标
//!
//! 与 `tests/tracker_vm.rs` 同一开关（R7）。只重写**编码产物**——`vectors.json` 的
//! `reencoded` 与 `random-valid.json` 的 `code`；解码 / 指纹 / 错误消息照常比对，不受 bless 影响。
//!
//! ```text
//! HM_GOLDEN_BLESS=1 cargo test -p hm-golden --test deckstring -j2        # 重写
//! node scripts/golden-diff-check.mjs --dir fixtures/golden/deckstring \
//!   'changed:vectors[*].reencoded' 'changed:cases[*].code'               # 核对 diff
//! cargo test -p hm-golden --test deckstring -j2                          # 重写后必须全绿
//! ```
//!
//! CR-36（2026-09-22）：编码器无备牌区时补写尾部 `varint(0)`，与游戏官方码逐字一致，
//! 两个编码字段因此 bless 过一次。

use hm_core::deckstring::{
    basic_hero_card_id, deck_list_fingerprint, decode_deckstring, encode_deckstring,
    extract_deckstring, hero_dbf_for_class, preferred_deckstring, DeckDefinition,
    BASIC_HERO_CARD_ID,
};
use hm_golden::{assert_json_eq, read_golden};
use serde_json::{json, Value};

/// 重写金标的开关（`HM_GOLDEN_BLESS=1`，同 `tests/tracker_vm.rs`）。
fn bless_requested() -> bool {
    matches!(
        std::env::var("HM_GOLDEN_BLESS").as_deref(),
        Ok("1" | "true")
    )
}

/// bless：把改过的金标以 canonical JSON 写回 `fixtures/golden/<rel>`。
fn write_golden(rel: &str, value: &Value) {
    let path = hm_golden::golden_root().join(rel);
    std::fs::write(&path, hm_golden::canonical_json_file(value))
        .unwrap_or_else(|err| panic!("写金标 {} 失败：{err}", path.display()));
    println!("── HM_GOLDEN_BLESS=1：{rel} 已被重写，不是一次对拍 ──");
}

/// 金标里超过 200 字符的非法码只存 `<N chars>` 与 sha256，这里按 TS 侧同样的构造法重建。
fn rebuild_long_invalid(label: &str) -> Option<String> {
    match label {
        "too-long-base64" => Some("A".repeat(20_000)),
        // 9000 个 0 字节；每 3 字节一组恒编成 "AAAA"。
        "decoded-too-long" => Some("A".repeat(12_000)),
        "list-count-absurd" => {
            let mut bytes = vec![0x00, 1, 1, 1, 7];
            bytes.extend(varint(1_000_000));
            bytes.extend(std::iter::repeat_n(1u8, 2000));
            Some(b64(&bytes))
        }
        "sideboard-list-too-long" => {
            let mut bytes = vec![0x00, 1, 1, 1, 7, 1];
            bytes.extend(varint(1001));
            bytes.extend([0, 0, 1]);
            bytes.extend(varint(1_000_000));
            bytes.extend(std::iter::repeat_n(1u8, 1000));
            Some(b64(&bytes))
        }
        _ => None,
    }
}

fn varint(mut v: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return out;
        }
        out.push(b | 0x80);
    }
}

/// 只在测试里用的标准 base64（带补位），与 Node `buf.toString('base64')` 同。
fn b64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (c.get(1).copied().map_or(0, u32::from) << 8)
            | c.get(2).copied().map_or(0, u32::from);
        out.push(A[(n >> 18) as usize & 63] as char);
        out.push(A[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            A[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            A[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn as_str(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn vectors_decode_reencode_and_fingerprint() {
    let doc = read_golden("deckstring/vectors.json");
    let vectors = doc["vectors"].as_array().expect("vectors 应是数组");
    assert!(!vectors.is_empty());
    let bless = bless_requested();
    let mut blessed = doc.clone();
    for (i, v) in vectors.iter().enumerate() {
        let label = as_str(v, "label");
        let code = as_str(v, "code");
        match decode_deckstring(&code) {
            Ok(def) => {
                assert!(
                    v.get("error").is_none(),
                    "{label}：金标期望报错，Rust 却解出了 {def:?}"
                );
                assert_json_eq(
                    &format!("{label}.decoded"),
                    &serde_json::to_value(&def).expect("序列化不应失败"),
                    &v["decoded"],
                );
                let reencoded = encode_deckstring(&def)
                    .ok()
                    .map_or(Value::Null, Value::from);
                if bless {
                    blessed["vectors"][i]["reencoded"] = reencoded;
                } else {
                    assert_json_eq(&format!("{label}.reencoded"), &reencoded, &v["reencoded"]);
                }
                let fp = deck_list_fingerprint(Some(&code)).map_or(Value::Null, Value::from);
                assert_json_eq(&format!("{label}.fingerprint"), &fp, &v["fingerprint"]);
            }
            Err(err) => {
                assert_eq!(err.to_string(), as_str(v, "error"), "{label}：错误消息不符");
            }
        }
    }
    if bless {
        write_golden("deckstring/vectors.json", &blessed);
    }
}

#[test]
fn format_characters_in_shared_codes_are_ignored() {
    let doc = read_golden("deckstring/vectors.json");
    let sample = doc["vectors"][0]["code"]
        .as_str()
        .expect("首条向量应有 code");
    let expected = decode_deckstring(sample).expect("合法金标码");
    for mark in ['\u{200b}', '\u{200d}', '\u{2060}', '\u{feff}', '\u{00ad}'] {
        let marked = format!("{mark}{}{mark}{}{mark}", &sample[..8], &sample[8..]);
        assert_eq!(decode_deckstring(&marked), Ok(expected.clone()));
        assert_eq!(
            extract_deckstring(&format!("### 分享卡组\n{marked}\n#")),
            Some(sample.into())
        );
    }
}

#[test]
fn share_text_extraction_matches() {
    let doc = read_golden("deckstring/vectors.json");
    // `oversize-prefix` 的原文有 30 万字符，金标只存结果；按 TS 侧同样的构造法重建入参。
    let sample = doc["vectors"][0]["code"]
        .as_str()
        .expect("首条向量应有 code")
        .to_owned();
    let inputs = [
        (
            "share-text",
            format!("### 学徒圣骑士\n# 职业: 圣骑士\n#\n{sample}\n#\n"),
        ),
        ("no-deck", "no deck here".to_owned()),
        ("bare-code", sample.clone()),
        (
            "oversize-prefix",
            format!("{}\n{sample}", "x".repeat(300_000)),
        ),
    ];
    let want = doc["textVectors"].as_array().expect("textVectors 应是数组");
    assert_eq!(want.len(), inputs.len());
    for (row, (label, text)) in want.iter().zip(inputs.iter()) {
        assert_eq!(&as_str(row, "label"), label);
        let got = json!({
            "label": label,
            "extracted": extract_deckstring(text).map_or(Value::Null, Value::from),
            "preferred": preferred_deckstring(text),
        });
        assert_json_eq(&format!("textVectors.{label}"), &got, row);
    }
}

#[test]
fn basic_hero_table_and_lookup_match() {
    let doc = read_golden("deckstring/vectors.json");
    let got: Value = BASIC_HERO_CARD_ID
        .iter()
        .map(|(k, v)| ((*k).to_owned(), Value::from(*v)))
        .collect::<serde_json::Map<_, _>>()
        .into();
    assert_json_eq("basicHeroCardId", &got, &doc["basicHeroCardId"]);

    let want = doc["heroDbfForClass"].as_array().expect("应是数组");
    for row in want {
        let klass = as_str(row, "klass");
        assert!(basic_hero_card_id(&klass).is_some(), "{klass} 应在表内");
        // 金标的 lookup 恒返回 undefined，故 dbf 全为 null。
        let dbf = hero_dbf_for_class(Some(&klass), |_| None).map_or(Value::Null, Value::from);
        assert_json_eq(&format!("heroDbfForClass.{klass}"), &dbf, &row["dbf"]);
    }
}

#[test]
fn random_valid_cases_round_trip_both_ways() {
    let doc = read_golden("deckstring/random-valid.json");
    let cases = doc["cases"].as_array().expect("cases 应是数组");
    assert_eq!(cases.len(), 200);
    let bless = bless_requested();
    let mut blessed = doc.clone();
    for (i, case) in cases.iter().enumerate() {
        let index = case["index"].as_i64().unwrap_or(-1);
        let def: DeckDefinition =
            serde_json::from_value(case["definition"].clone()).expect("definition 应可反序列化");
        let code = encode_deckstring(&def).expect("合法定义应能编码");
        if bless {
            blessed["cases"][i]["code"] = Value::from(code.clone());
        } else {
            assert_eq!(
                Value::from(code.clone()),
                case["code"],
                "random#{index}：编码结果与金标不符"
            );
        }
        let decoded = decode_deckstring(&code).expect("自己编出的码应能解回");
        assert_json_eq(
            &format!("random#{index}.decoded"),
            &serde_json::to_value(&decoded).expect("序列化不应失败"),
            &case["decoded"],
        );
    }
    if bless {
        write_golden("deckstring/random-valid.json", &blessed);
    }
}

#[test]
fn invalid_codes_report_contract_messages() {
    let doc = read_golden("deckstring/invalid.json");
    let rows = doc.as_array().expect("invalid.json 应是数组");
    assert_eq!(rows.len(), 20);
    for row in rows {
        let label = as_str(row, "label");
        let stored = as_str(row, "code");
        let code = match rebuild_long_invalid(&label) {
            Some(rebuilt) => {
                assert_eq!(
                    stored,
                    format!("<{} chars>", rebuilt.chars().count()),
                    "{label}：重建的长码长度与金标记录不符"
                );
                rebuilt
            }
            None => {
                assert!(
                    row["codeSha"].is_null(),
                    "{label}：金标存了 sha，说明原码超长，需要在 rebuild_long_invalid 里补构造"
                );
                stored
            }
        };
        match decode_deckstring(&code) {
            Ok(def) => panic!("{label}：金标期望报错，Rust 却解出了 {def:?}"),
            Err(err) => assert_eq!(
                err.to_string(),
                as_str(row, "error"),
                "{label}：错误消息不符"
            ),
        }
    }
}
