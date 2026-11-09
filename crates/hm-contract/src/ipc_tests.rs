use serde_json::json;

use super::*;

fn s<T: Serialize>(x: &T) -> String {
    serde_json::to_string(x).expect("序列化")
}

/// 字节形态与改造前的手拼 `json!` 逐字段相同（键序也相同）。
#[test]
fn envelopes_serialize_like_the_hand_built_json() {
    assert_eq!(s(&IpcResult::success()), r#"{"ok":true,"error":null}"#);
    assert_eq!(
        s(&IpcResult::failure(IpcErrorCode::Invalid)),
        r#"{"ok":false,"error":"invalid"}"#
    );
    assert_eq!(s(&IpcResult::flag(false)), r#"{"ok":false,"error":null}"#);
    assert_eq!(
        s(&IpcApplied {
            ok: true,
            error: None,
            apply_errors: Some(vec!["syncTray".into()]),
            skin_issues: None,
            reason: None,
        }),
        r#"{"ok":true,"error":null,"applyErrors":["syncTray"]}"#
    );
    // skinAdvancedJson 被宿主皮肤闸摘掉时原因随回包（追加在末尾；没摘时线上字节不变）
    assert_eq!(
        s(&IpcApplied {
            ok: true,
            error: None,
            apply_errors: None,
            skin_issues: Some(vec![crate::skin::SkinIssueVM {
                code: crate::skin::SkinIssueCode::SchemaVersionInvalid,
                params: None,
            }]),
            reason: None,
        }),
        r#"{"ok":true,"error":null,"skinIssues":[{"code":"schemaVersionInvalid"}]}"#
    );
    assert_eq!(
        s(&IpcSavedPath {
            ok: true,
            path: Some("/a".into()),
            error: None,
        }),
        r#"{"ok":true,"path":"/a"}"#
    );
    assert_eq!(s(&IpcOpenResult::default()), r#"{"ok":false}"#);
    assert_eq!(
        s(&HeroDbfReply {
            ok: true,
            error: None,
            dbf_id: Some(637),
        }),
        r#"{"ok":true,"error":null,"dbfId":637}"#
    );
    assert_eq!(
        s(&SearchCardRow {
            standard_legal: None,
            deck_eligible: true,
            card_id: "CS2_029".into(),
            name: "火球术".into(),
            cost: 4,
            dbf_id: Some(315),
            card_type: Some("SPELL".into()),
            ..SearchCardRow::default()
        }),
        r#"{"runeCost":{"blood":0,"frost":0,"unholy":0},"deckEligible":true,"cardId":"CS2_029","name":"火球术","cost":4,"dbfId":315,"type":"SPELL"}"#
    );
    // 多职业追加在末尾；单职业缺省时不占位（上一条没有这个键）
    let dual = SearchCardRow {
        standard_legal: None,
        rune_cost: crate::types::DeckRunes {
            blood: 2,
            frost: 0,
            unholy: 0,
        },
        deck_eligible: true,
        card_id: "TST_DUAL".into(),
        name: "错配化石".into(),
        cost: 2,
        card_class: Some("HUNTER".into()),
        classes: Some(vec!["DEATHKNIGHT".into(), "HUNTER".into()]),
        ..SearchCardRow::default()
    };
    assert_eq!(
        s(&dual),
        r#"{"runeCost":{"blood":2,"frost":0,"unholy":0},"deckEligible":true,"cardId":"TST_DUAL","name":"错配化石","cost":2,"cardClass":"HUNTER","classes":["DEATHKNIGHT","HUNTER"]}"#
    );
    assert_eq!(
        serde_json::from_str::<SearchCardRow>(&s(&dual)).expect("读回"),
        dual
    );
    assert_eq!(
        s(&DecodedDeckCard {
            standard_legal: None,
            dbf_id: 9,
            count: 2,
            classes: Some(vec!["MAGE".into(), "HUNTER".into()]),
            ..DecodedDeckCard::default()
        }),
        r#"{"dbfId":9,"count":2,"cardId":"","name":"","cost":0,"classes":["MAGE","HUNTER"]}"#
    );
}

/// 列表契约不包含持久化记录的重型字段，稳定键必填。
#[test]
fn match_page_row_contains_only_list_fields() {
    let row = MatchPageRow {
        ts: 1,
        result: "WON".into(),
        turns: 7,
        duration_sec: 300,
        record_key: "k1".into(),
        ..MatchPageRow::default()
    };
    let json = serde_json::to_value(&row).expect("序列化");
    assert_eq!(json["ts"], json!(1));
    assert_eq!(json["recordKey"], json!("k1"));
    assert_eq!(json.as_object().expect("对象").len(), 6);
    let back: MatchPageRow = serde_json::from_value(json).expect("反序列化");
    assert_eq!(back, row);
}
