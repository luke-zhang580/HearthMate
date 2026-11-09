use serde_json::json;

use super::{
    IpcErrorCode, IpcReply, TwitchAuthAction, TwitchAuthPhase, TwitchAuthReply, TwitchAuthRequest,
};

#[test]
fn twitch_auth_request_reads_lowercase_actions_only() {
    for (raw, action) in [
        ("start", TwitchAuthAction::Start),
        ("status", TwitchAuthAction::Status),
        ("open", TwitchAuthAction::Open),
        ("cancel", TwitchAuthAction::Cancel),
        ("disconnect", TwitchAuthAction::Disconnect),
    ] {
        let req: TwitchAuthRequest =
            serde_json::from_value(json!({ "action": raw })).expect("读入参");
        assert_eq!(req.action, action);
    }
    assert!(serde_json::from_value::<TwitchAuthRequest>(json!({ "action": "Start" })).is_err());
    assert!(serde_json::from_value::<TwitchAuthRequest>(json!({})).is_err());
}

/// 回包：等待态带代码与地址；失败信封（没有 `phase`）读成 `Failed` 而不是数据。
#[test]
fn twitch_auth_reply_is_wire_transparent() {
    let waiting: IpcReply<TwitchAuthReply> = IpcReply::Data(TwitchAuthReply {
        ok: true,
        phase: TwitchAuthPhase::Waiting,
        user_code: Some("ABCD-EFGH".to_owned()),
        verification_uri: Some("https://www.twitch.tv/activate".to_owned()),
        expires_in: Some(1800),
        error: None,
        auto_refresh: false,
        client_id_configured: true,
    });
    let v = serde_json::to_value(&waiting).expect("序列化");
    assert_eq!(
        v,
        json!({
            "ok": true, "phase": "waiting", "userCode": "ABCD-EFGH",
            "verificationUri": "https://www.twitch.tv/activate", "expiresIn": 1800,
            "autoRefresh": false, "clientIdConfigured": true
        })
    );
    assert_eq!(
        serde_json::from_value::<IpcReply<TwitchAuthReply>>(v).expect("读回"),
        waiting
    );
    assert!(!matches!(
        serde_json::from_value::<IpcReply<TwitchAuthReply>>(
            json!({ "ok": true, "phase": "idle", "autoRefresh": false })
        ),
        Ok(IpcReply::Data(_))
    ));
    let failed: IpcReply<TwitchAuthReply> =
        serde_json::from_value(json!({ "ok": false, "error": "forbidden" })).expect("读回");
    assert_eq!(failed, IpcReply::failed(IpcErrorCode::Forbidden));
}
