//! `twitch-auth`：Device Code 授权的动作、阶段、请求与回包。

use super::*;

/* ───────────────────────────── `twitch-auth`（Device Code 授权） ───────────────────────────── */

/// `twitch-auth` 的动作（通道入参 `payload.action`）。
///
/// 授权流程本身在宿主跑（申请设备码、按 `interval` 轮询、拿到令牌后写 `twitchOauth`、过期前用 refresh token 续期）；
/// 渲染层只发起、查进度、请宿主打开授权页（宿主只开它自己从 Twitch 拿到的地址，不接受渲染层给的 URL）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TwitchAuthAction {
    /// 申请设备码并开始后台轮询（已有进行中的流程时作废旧的、重新开始）
    Start,
    /// 只读当前进度
    #[default]
    Status,
    /// 用系统浏览器打开本次流程的授权页（`verification_uri`）
    Open,
    /// 放弃进行中的流程（已存的令牌不动）
    Cancel,
    /// 断开：放弃流程、删 refresh token、清空 `twitchOauth`
    Disconnect,
}

/// `twitch-auth` 的进度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TwitchAuthPhase {
    /// 没有进行中的流程
    #[default]
    Idle,
    /// 已拿到设备码，等用户在 Twitch 页面输入 `userCode`
    Waiting,
    /// 授权成功，令牌已写入凭据管理器
    Success,
    /// 设备码过期（用户没在有效期内完成）
    Expired,
    /// 用户在 Twitch 页面拒绝了授权
    Denied,
    /// 其它失败（网络 / 未配置应用 ID / Twitch 回了认不出的错误），原因码在 `error`
    Error,
}

ipc_contract! {
    /// `twitch-auth` 的入参（通道入参名 `payload`）。
    pub struct TwitchAuthRequest {
        pub action: TwitchAuthAction,
    }
}

ipc_contract! {
    /// `twitch-auth` 的成功回包；越权 / 入参不对走信封 `{ ok: false, error }`（`forbidden` / `invalid`）。
    ///
    /// `phase` 必填：失败信封没有它，`IpcReply<Self>` 不会把信封误读成数据。
    pub struct TwitchAuthReply {
        /// 动作本身是否办成（`open` 没开成、`start` 没拿到设备码时为 `false`，原因码在 `error`）
        pub ok: bool,
        pub phase: TwitchAuthPhase,
        /// 等待中：用户要在 Twitch 页面输入的代码
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub user_code: Option<String>,
        /// 等待中：Twitch 授权页地址（只作展示；打开走 `open` 动作）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub verification_uri: Option<String>,
        /// 等待中：设备码剩余有效秒数
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub expires_in: Option<i64>,
        /// 原因码：`noClientId`（本构建没配 Twitch 应用 ID）/ `network` / `http` / `badReply` / `notWaiting` /
        /// `open` / `write` / `secret`；`phase = error` 时也带
        /// 续期线程记在流程槽的授权故障（`phase = error`）：`revoked`（refresh token 被撤销，令牌已清）/
        /// `refreshLost`（续期后记录没存下，令牌到期后要重新连接）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
        /// 凭据管理器里有可续期的 Twitch 令牌（经本流程取得，过期前宿主自动续）
        pub auto_refresh: bool,
        /// 本构建配了 Twitch 应用 ID（构建期 `HM_TWITCH_CLIENT_ID`）。每个动作的回包都带；`false` 时 Device Code 授权走不通
        ///（`start` 回 `noClientId`），设置页不渲染「连接 Twitch」块，只留手工粘贴令牌（用户 10-11 裁定）
        pub client_id_configured: bool,
    }
}
