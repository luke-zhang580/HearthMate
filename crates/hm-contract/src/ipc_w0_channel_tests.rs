use serde_json::json;

use super::*;

/// 帧格式：标签 + 载荷原样；拆回来与编进去的一致；空消息 / 未知标签拆不出来。
#[test]
fn stream_messages_round_trip_and_reject_garbage() {
    for kind in StreamKind::ALL {
        let payload = r#"{"seq":7,"game":{"turn":3},"name":"火球术"}"#;
        let bytes = encode_stream_message(kind, payload);
        assert_eq!(bytes[0], kind.tag());
        assert_eq!(&bytes[1..], payload.as_bytes(), "载荷逐字节不变");
        let (back, body) = decode_stream_message(&bytes).expect("拆得开");
        assert_eq!(back, kind);
        let parsed: serde_json::Value = serde_json::from_slice(body).expect("载荷是 JSON");
        assert_eq!(parsed["game"]["turn"], json!(3));
        assert_eq!(StreamKind::from_tag(kind.tag()), Some(kind));
        assert_eq!(StreamKind::from_event(kind.event()), Some(kind));
    }
    assert_eq!(decode_stream_message(&[]), None);
    assert_eq!(decode_stream_message(b"x{}"), None);
    assert_eq!(StreamKind::from_event(events::OVERLAY_HOTKEY), None);
    // 标签是互不相同的 ASCII 字母（接收端按首字节分流）
    let tags: std::collections::BTreeSet<u8> = StreamKind::ALL.iter().map(|k| k.tag()).collect();
    assert_eq!(tags.len(), 3);
    assert!(tags.iter().all(u8::is_ascii_lowercase));
    // 事件名是线上约定：替身宿主（hm-browser `tauri-mock.js`）照字面量发
    assert_eq!(
        StreamKind::ALL.map(StreamKind::event),
        ["i18n", "state-shard", "state"]
    );
}

/// 回包的线上形状：成功 `{ ok: true, format: 1, sub }`（`sub` 必填）；失败走信封；wasm 端 untagged 读回不混淆。
#[test]
fn subscribe_reply_is_wire_transparent() {
    let ok: IpcReply<StateStreamSubscribed> = IpcReply::Data(StateStreamSubscribed {
        ok: true,
        format: STATE_STREAM_FORMAT,
        sub: 7,
    });
    let v = serde_json::to_value(&ok).expect("序列化");
    assert_eq!(v, json!({ "ok": true, "format": 1, "sub": 7 }));
    let back: IpcReply<StateStreamSubscribed> = serde_json::from_value(v).expect("读回");
    assert_eq!(back, ok);
    assert!(!matches!(
        serde_json::from_value::<IpcReply<StateStreamSubscribed>>(
            json!({ "ok": true, "format": 1 })
        ),
        Ok(IpcReply::Data(_))
    ));
    let failed: IpcReply<StateStreamSubscribed> =
        serde_json::from_value(json!({ "ok": false, "error": "forbidden" })).expect("读回");
    assert_eq!(failed, IpcReply::failed(IpcErrorCode::Forbidden));
}
