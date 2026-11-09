use serde_json::json;

use super::*;

fn s<T: Serialize>(x: &T) -> String {
    serde_json::to_string(x).expect("序列化")
}

/// 读回再写出逐字节相同（键序也相同）。
fn round_trip<T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(x: &T) {
    let text = s(x);
    let back: T = serde_json::from_str(&text).unwrap_or_else(|e| panic!("读回失败：{e}（{text}）"));
    assert_eq!(&back, x, "读回不等：{text}");
    assert_eq!(s(&back), text, "再写出不同字节");
}

/// 错误码线上名只有一种写法：camelCase 纯字母、互不重复；`String` / `Display` 都给同一个名字。
#[test]
fn ipc_error_codes_are_unique_camel_case() {
    use IpcErrorCode as C;
    let all = [
        C::Invalid,
        C::Forbidden,
        C::Write,
        C::Cancel,
        C::Unavailable,
        C::Error,
        C::Empty,
        C::Busy,
        C::Rate,
        C::NotFound,
        C::Denied,
        C::NoSpace,
        C::Io,
        C::Corrupt,
        C::Disabled,
        C::BadData,
        C::BadCode,
        C::BadExt,
        C::TooBig,
        C::NoDeck,
        C::NoOther,
        C::Limit,
        C::DeckLibraryLoadFailed,
        C::Download,
        C::NoClass,
        C::CardsUnavailable,
        C::HeroMissing,
        C::Shape,
        C::Missing,
        C::NotHs,
        C::NotPrepared,
        C::Backup,
        C::Flush,
        C::Clipboard,
        C::StaleSub,
        C::OutOfRange,
        C::NotSubscribed,
        C::CloudDisabled,
        C::CardsNotReady,
        C::FetchFailed,
        C::WriteFailed,
        C::NoDraft,
        C::Stale,
        C::NotRefreshed,
        C::NoClientId,
        C::Network,
        C::Http,
        C::BadReply,
        C::NotWaiting,
        C::Open,
        C::Secret,
        C::Revoked,
        C::RefreshLost,
    ];
    let mut seen = std::collections::HashSet::new();
    for code in all {
        let name = code.as_str();
        let camel = name.starts_with(|c: char| c.is_ascii_lowercase())
            && name.chars().all(|c| c.is_ascii_alphabetic());
        assert!(camel, "{code:?} 的线上名不是 camelCase：{name}");
        assert!(seen.insert(name), "{name} 重复");
        assert_eq!(String::from(code), name);
        assert_eq!(code.to_string(), name);
    }
    // 全小写连写（`notfound`）也满足上面的字符判据，这几个逐个点名
    let names = [
        "notFound",
        "noSpace",
        "badData",
        "badCode",
        "noDeck",
        "notPrepared",
    ];
    for name in names {
        assert!(seen.contains(name), "缺 {name}");
    }
}

/// 失败信封可以是本类型一个值的几种回包：越权信封经 `From<IpcResult>` 转过来
/// 与 `IpcResult::failure` 同字节。
#[test]
fn flat_replies_serialize_like_the_hand_built_json() {
    let forbidden = || IpcResult::failure(IpcErrorCode::Forbidden);
    let envelope = s(&forbidden());
    assert_eq!(envelope, r#"{"ok":false,"error":"forbidden"}"#);

    // export-matches-csv / export-match-replay / save-share-image
    assert_eq!(
        s(&IpcSavedPath::saved("/a.csv")),
        r#"{"ok":true,"path":"/a.csv"}"#
    );
    assert_eq!(
        s(&IpcSavedPath::failure(IpcErrorCode::Cancel)),
        r#"{"ok":false,"error":"cancel"}"#
    );
    assert_eq!(s(&IpcSavedPath::from(forbidden())), envelope);

    // encode-deck：`{ ...ipcOk(), code }`
    let encoded = EncodeDeckReply::encoded("AAEC".into());
    assert_eq!(s(&encoded), r#"{"ok":true,"error":null,"code":"AAEC"}"#);
    assert_eq!(
        s(&EncodeDeckReply::failed(IpcErrorCode::BadData)),
        r#"{"ok":false,"error":"badData"}"#
    );
    assert_eq!(s(&EncodeDeckReply::from(forbidden())), envelope);
    round_trip(&encoded);

    // decode-deck：`{ ...ipcOk(), format, heroes, cards, sideboards, heroClass? }`
    let decoded = DecodeDeckReply {
        sideboard_cards: None,
        ok: true,
        error: None,
        format: Some(2),
        heroes: Some(vec![637]),
        cards: Some(vec![
            DecodedDeckCard {
                construction: None,
                card_type: None,
                rune_cost: None,
                deck_eligible: None,
                standard_legal: None,
                dbf_id: 315,
                count: 2,
                card_id: "CS2_029".into(),
                name: "火球术".into(),
                cost: 4,
                rarity: Some("FREE".into()),
                card_class: Some("MAGE".into()),
                classes: None,
            },
            DecodedDeckCard {
                standard_legal: None,
                dbf_id: 9,
                count: 1,
                ..DecodedDeckCard::default()
            },
        ]),
        sideboards: Some(vec![DeckSideboardCard {
            card: 1,
            owner: 2,
            count: 3,
        }]),
        hero_class: Some("MAGE".into()),
    };
    assert_eq!(
        s(&decoded),
        concat!(
            r#"{"ok":true,"error":null,"format":2,"heroes":[637],"cards":["#,
            r#"{"dbfId":315,"count":2,"cardId":"CS2_029","name":"火球术","cost":4,"rarity":"FREE","cardClass":"MAGE"},"#,
            r#"{"dbfId":9,"count":1,"cardId":"","name":"","cost":0}],"#,
            r#""sideboards":[{"card":1,"owner":2,"count":3}],"heroClass":"MAGE"}"#
        )
    );
    assert_eq!(
        s(&DecodeDeckReply::failed(IpcErrorCode::Error)),
        r#"{"ok":false,"error":"error"}"#
    );
    assert_eq!(s(&DecodeDeckReply::from(forbidden())), envelope);
    round_trip(&decoded);

    // restore-data
    let staged = RestoreDataReply::staged(vec!["arena.json".into()]);
    assert_eq!(
        s(&staged),
        r#"{"ok":true,"restored":["arena.json"],"restarting":true}"#
    );
    assert_eq!(
        s(&RestoreDataReply::failed(IpcErrorCode::Empty)),
        r#"{"ok":false,"error":"empty"}"#
    );
    assert_eq!(
        s(&RestoreDataReply::from(IpcResult::failure(
            IpcErrorCode::Cancel
        ))),
        r#"{"ok":false,"error":"cancel"}"#
    );
    round_trip(&staged);

    // export-diagnostics
    let exported = DiagnosticsExportReply::exported("/d".into(), vec!["main.log".into()]);
    assert_eq!(
        s(&exported),
        r#"{"ok":true,"path":"/d","files":["main.log"]}"#
    );
    assert_eq!(
        s(&DiagnosticsExportReply::failed(IpcErrorCode::Write)),
        r#"{"ok":false,"error":"write"}"#
    );
    assert_eq!(s(&DiagnosticsExportReply::from(forbidden())), envelope);
    round_trip(&exported);
}

/// 有必填数据字段的回包包在 `IpcReply` 里：数据原样写出，失败信封读回时不会被误读成数据（反之亦然）。
#[test]
fn wrapped_replies_serialize_like_the_hand_built_json() {
    let envelope = r#"{"ok":false,"error":"forbidden"}"#;

    // backup-data：原 `json!({ "ok": true, "copied": copied, "path": dir })` / `{ ok: false, copied: [], error }`
    let published = BackupDataReply::published("/b".into(), vec!["matches.json".into()]);
    assert_eq!(
        s(&published),
        r#"{"ok":true,"copied":["matches.json"],"path":"/b"}"#
    );
    assert_eq!(
        s(&BackupDataReply::failed(IpcErrorCode::Write)),
        r#"{"ok":false,"copied":[],"error":"write"}"#
    );
    let back: IpcReply<BackupDataReply> = serde_json::from_str(envelope).expect("读回");
    assert_eq!(
        back,
        IpcReply::failed(IpcErrorCode::Forbidden),
        "越权信封没有 copied，不能读成数据"
    );
    round_trip(&IpcReply::Data(published));
    // 整树里没跟随的链接接在最后（`skippedLinks`）；没有时不写出，上面两种回包的字节不变
    let with_links = r#"{"ok":true,"copied":["matches.json"],"path":"/b","skippedLinks":["skins/a","replays/x"]}"#;
    let back: BackupDataReply = serde_json::from_str(with_links).expect("读回");
    assert_eq!(s(&back), with_links);
    assert_eq!(
        back,
        BackupDataReply::published("/b".into(), vec!["matches.json".into()])
            .with_skipped_links(vec!["skins/a".into(), "replays/x".into()])
    );

    // clear-matches
    let cleared = ClearMatchesReply {
        ok: true,
        cleared: 2,
        backup_path: Some("/p".into()),
        backups: Some(vec!["/p".into()]),
        undo_backup: Some("/p".into()),
        ..ClearMatchesReply::default()
    };
    assert_eq!(
        s(&cleared),
        r#"{"ok":true,"cleared":2,"backupPath":"/p","backups":["/p"],"undoBackup":"/p"}"#
    );
    let back: IpcReply<ClearMatchesReply> = serde_json::from_str(envelope).expect("读回");
    assert_eq!(back, IpcReply::failed(IpcErrorCode::Forbidden));
    round_trip(&IpcReply::Data(cleared));

    // get-match-replay / get-meta-decks：`{ ok: true, error: null, <数据> }`
    let replay = IpcReply::Data(MatchReplayReply::of(crate::types::MatchReplayVM::default()));
    let v = serde_json::to_value(&replay).expect("序列化");
    let keys: Vec<&str> = v
        .as_object()
        .expect("对象")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["ok", "error", "replay"]);
    assert_eq!(v["error"], serde_json::Value::Null, "error 恒写出 null");
    round_trip(&replay);
    let back: IpcReply<MatchReplayReply> =
        serde_json::from_str(r#"{"ok":false,"error":"corrupt"}"#).expect("读回");
    assert_eq!(back, IpcReply::failed(IpcErrorCode::Corrupt));
    let meta = IpcReply::Data(MetaDecksReply::of(crate::types::MetaDecksVM::default()));
    let v = serde_json::to_value(&meta).expect("序列化");
    let keys: Vec<&str> = v
        .as_object()
        .expect("对象")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["ok", "error", "data"]);
    round_trip(&meta);
    let back: IpcReply<MetaDecksReply> =
        serde_json::from_str(r#"{"ok":false,"error":"disabled"}"#).expect("读回");
    assert_eq!(back, IpcReply::failed(IpcErrorCode::Disabled));

    // set-arena-mode：裸字符串三态
    for (mode, text) in [
        (ArenaModeSetResult::Ok, r#""ok""#),
        (ArenaModeSetResult::Unchanged, r#""unchanged""#),
        (ArenaModeSetResult::NotFound, r#""notFound""#),
    ] {
        assert_eq!(s(&IpcReply::Data(mode)), text);
        round_trip(&IpcReply::Data(mode));
    }
    let back: IpcReply<ArenaModeSetResult> = serde_json::from_str(envelope).expect("读回");
    assert_eq!(back, IpcReply::failed(IpcErrorCode::Forbidden));
}

/// 裸值回包（`clear-deck` 等的 `null`、`set-match-note` 的 `bool`、`analyze-deck` / `get-card-details` 的
/// 「对象或 `null`」）经 `IpcReply` 原样写出，读回不串味。
#[test]
fn bare_values_pass_through_ipc_reply() {
    let unit: IpcReply<()> = IpcReply::Data(());
    assert_eq!(
        s(&unit),
        "null",
        "无返回值命令原样回 null（原 Value::Null）"
    );
    round_trip(&unit);
    let back: IpcReply<()> =
        serde_json::from_value(json!({ "ok": false, "error": "forbidden" })).expect("读回");
    assert_eq!(back, IpcReply::failed(IpcErrorCode::Forbidden));

    for flag in [true, false] {
        assert_eq!(s(&IpcReply::Data(flag)), flag.to_string());
        round_trip(&IpcReply::Data(flag));
    }
    let back: IpcReply<bool> =
        serde_json::from_value(json!({ "ok": false, "error": "forbidden" })).expect("读回");
    assert_eq!(back, IpcReply::failed(IpcErrorCode::Forbidden));

    let none: IpcReply<Option<crate::types::DeckAnalysis>> = IpcReply::Data(None);
    assert_eq!(s(&none), "null");
    round_trip(&none);
    let some = IpcReply::Data(Some(crate::types::DeckAnalysis::default()));
    round_trip(&some);
    let back: IpcReply<Option<crate::types::DeckAnalysis>> =
        serde_json::from_value(json!({ "ok": false, "error": "forbidden" })).expect("读回");
    assert_eq!(
        back,
        IpcReply::failed(IpcErrorCode::Forbidden),
        "失败信封不能读成一份空的卡组分析"
    );

    let detail = crate::types::CardDetailVM::default();
    assert_eq!(
        s(&detail),
        r#"{"card":null,"parents":[],"related":[],"dynamic":null}"#,
        "get-card-details：card / dynamic 缺省也恒写出 null（原手拼 Map 同）"
    );
    round_trip(&IpcReply::Data(Some(detail)));
    let back: IpcReply<Option<crate::types::CardDetailVM>> =
        serde_json::from_value(json!({ "ok": false, "error": "forbidden" })).expect("读回");
    assert_eq!(back, IpcReply::failed(IpcErrorCode::Forbidden));
}
