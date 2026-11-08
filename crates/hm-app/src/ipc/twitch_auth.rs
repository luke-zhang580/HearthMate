//! U6（外部审阅）：Twitch Device Code 授权的宿主命令 `twitch-auth`。
//!
//! 入参 `{ payload: { action: "start" | "status" | "open" | "cancel" | "disconnect" } }`（契约
//! `TwitchAuthRequest`，严格反序列化），回包 `IpcReply<TwitchAuthReply>`：成功是数据形状
//! `{ ok, phase, userCode?, verificationUri?, expiresIn?, error?, autoRefresh, clientIdConfigured }`（最后一位：本构建配没配
//! Twitch 应用 ID，设置页据此决定露不露「连接 Twitch」，r15d d-twitch）；越权回 `forbidden` 信封，
//! 入参不对回 `invalid` 信封。动作没办成（没配应用 ID、网络失败、不在等待中……）**不走信封**，回数据形状
//! `{ ok: false, phase, error }`，原因码见 [`crate::integrations::twitch_auth`]。
//!
//! 只有主窗设置页有入口，故 `MAIN_ONLY`。`start` 要同步申请设备码（至多 15 s）、`disconnect` 要写设置与凭据，
//! 一律进阻塞线程池（[`crate::ipc::blocking`]）。

#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use hm_contract::ipc::{
    IpcErrorCode, IpcReply, IpcResult, TwitchAuthAction, TwitchAuthReply, TwitchAuthRequest,
};
use serde_json::Value;
use tauri::{AppHandle, Window};

use crate::integrations::twitch_auth;

/// 通道 `twitch-auth`：Twitch 账号的 Device Code 连接 / 查进度 / 打开授权页 / 取消 / 断开。
#[tauri::command]
pub async fn twitch_auth(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcReply<TwitchAuthReply>, ()> {
    crate::ipc::blocking(app, move |app| {
        match admit(window.label(), payload.as_ref()) {
            Ok(action) => IpcReply::Data(dispatch(&app, action)),
            Err(refused) => IpcReply::Failed(refused),
        }
    })
    .await
}

/// 命令体的闸（纯函数，单测直接调）：先 ACL 自查（`forbidden`），再严格解析入参（`invalid`）。
fn admit(label: &str, payload: Option<&Value>) -> Result<TwitchAuthAction, IpcResult> {
    if let Some(denied) = crate::ipc::deny_reply(label, "twitch-auth") {
        return Err(denied);
    }
    parse_twitch_auth(payload)
        .map(|req| req.action)
        .ok_or_else(|| IpcResult::failure(IpcErrorCode::Invalid))
}

/// `twitch-auth` 的入参（通道入参 `payload`）；形状不对回 `None`（命令体回 `invalid`）。
fn parse_twitch_auth(payload: Option<&Value>) -> Option<TwitchAuthRequest> {
    crate::ipc::validate::parse_payload("twitch-auth", payload)
}

/// 按动作派发到宿主流程（[`crate::integrations::twitch_auth`]）。
fn dispatch(app: &AppHandle, action: TwitchAuthAction) -> TwitchAuthReply {
    match action {
        TwitchAuthAction::Start => twitch_auth::start(app),
        TwitchAuthAction::Status => twitch_auth::status(app),
        TwitchAuthAction::Open => twitch_auth::open(app),
        TwitchAuthAction::Cancel => twitch_auth::cancel(app),
        TwitchAuthAction::Disconnect => twitch_auth::disconnect(app),
    }
}

#[cfg(test)]
mod tests {
    use super::{admit, parse_twitch_auth};
    use hm_contract::ipc::{IpcErrorCode, IpcResult, TwitchAuthAction};
    use serde_json::json;

    /// 五个动作都按 kebab / camel 小写解析；缺 `action`、未知动作、非对象、缺 `payload` 一律 `None`。
    #[test]
    fn parse_twitch_auth_accepts_the_five_actions_only() {
        for (raw, action) in [
            ("start", TwitchAuthAction::Start),
            ("status", TwitchAuthAction::Status),
            ("open", TwitchAuthAction::Open),
            ("cancel", TwitchAuthAction::Cancel),
            ("disconnect", TwitchAuthAction::Disconnect),
        ] {
            let req = parse_twitch_auth(Some(&json!({ "action": raw }))).expect(raw);
            assert_eq!(req.action, action, "{raw}");
        }
        assert!(parse_twitch_auth(None).is_none());
        assert!(parse_twitch_auth(Some(&json!({}))).is_none());
        assert!(parse_twitch_auth(Some(&json!("start"))).is_none());
        assert!(parse_twitch_auth(Some(&json!({ "action": "Start" }))).is_none());
        assert!(parse_twitch_auth(Some(&json!({ "action": "refresh" }))).is_none());
        assert!(parse_twitch_auth(Some(&json!({ "action": null }))).is_none());
    }

    /// 只有主窗放行；悬浮层 / 独立面板 / 未登记窗口回 `forbidden`（先于入参校验），主窗入参不对回 `invalid`。
    #[test]
    fn admit_is_main_only_then_strict() {
        assert_eq!(
            admit("main", Some(&json!({ "action": "status" }))),
            Ok(TwitchAuthAction::Status)
        );
        for label in ["overlay", "panel-deck", "devtools"] {
            assert_eq!(
                admit(label, Some(&json!({ "action": "start" }))),
                Err(IpcResult::failure(IpcErrorCode::Forbidden)),
                "{label}"
            );
            assert_eq!(
                admit(label, None),
                Err(IpcResult::failure(IpcErrorCode::Forbidden)),
                "{label}：越权先于入参校验"
            );
        }
        assert_eq!(
            admit("main", None),
            Err(IpcResult::failure(IpcErrorCode::Invalid))
        );
        assert_eq!(
            admit("main", Some(&json!({ "action": "bogus" }))),
            Err(IpcResult::failure(IpcErrorCode::Invalid))
        );
    }
}
