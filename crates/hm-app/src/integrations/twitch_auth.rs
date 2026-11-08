//! Twitch Device Code 授权（外部审阅 U6）：申请设备码 → 用户在 Twitch 页面输入代码 → 宿主按 `interval` 轮询拿令牌 →
//! 写 `twitchOauth`（经设置写入凭据管理器）与续期记录（[`crate::secrets::KEY_TWITCH_REFRESH`]）→ 过期前用 refresh token 续期。
//!
//! # 应用 ID
//!
//! 仓库里不放 client id：构建时读环境变量 `HM_TWITCH_CLIENT_ID`（[`TWITCH_CLIENT_ID`]）。为空时 `twitch-auth start`
//! 直接回 `{ ok: false, phase: "error", error: "noClientId" }`、**不发任何请求**，续期线程也不起。每个动作的回包都带
//! `clientIdConfigured`（[`client_id_configured`]）：没配时设置页干脆不渲染「连接 Twitch」块，只留手工粘贴令牌
//!（r15d d-twitch，用户 10-11 裁定；构建时配上应用 ID，入口自动回来）；`start` 的 `noClientId` 留作兜底。
//! 应用须在 Twitch 控制台注册为 **Public** client：Device Code 流程不需要、也不带 client secret；public client 的
//! refresh token **只能用一次**，每次续期都要把新的存回去。
//!
//! # 分层
//!
//! - 纯函数（原生单测）：表单编码 [`form_urlencode`]、设备码 / 令牌 / 续期回包分类（[`parse_device_start`] /
//!   [`classify_token_reply`] / [`classify_refresh_reply`]）、`slow_down` 加 5 s（[`slowed_interval`]）、续期判定
//!   （[`needs_refresh`] / [`refresh_plan`]）、授权页白名单（[`verification_uri_is_trusted`]）、令牌指纹（[`access_fp`]，自写 FNV-1a：
//!   `DefaultHasher` 跨 Rust 版本不稳定）、成功后的设置补丁（[`grant_patch`]）与回包（[`reply_of`]）；
//! - 传输经 [`TokenHttp`]：生产是 [`ReqwestTokenHttp`]（代理口径与取数客户端一致，见
//!   [`crate::stores::build_raw_http_client`]；与 `hm_data::net::HttpClient` 不同，**4xx 的响应体也读回来**——Twitch 的
//!   「等待授权 / 过期 / 拒绝」都是 400 + JSON 体）；单测用脚本桩；
//! - 宿主读写经 [`AuthStore`]：生产是 [`AppAuthStore`]（设置写走 [`crate::context::write_host_settings`]，续期记录走集成密钥库）。
//!
//! # 手工令牌优先
//!
//! 续期记录带着「它对应哪一个访问令牌」的指纹。当前 `twitchOauth` 与指纹对不上（用户在设置页手工换过 / 清空过令牌），
//! 记录即作废：删记录、不续期，免得拿旧授权把手工令牌盖掉。
//!
//! # 并发
//!
//! 进程内只有一个流程槽 [`AuthFlow`]（叶子锁：持锁只读写槽位，不取别的锁、不做 IO）。每次 `start` / `cancel` / `disconnect`
//! 递增代号；轮询线程每 250 ms 核一次代号，代号变了就退出、什么也不写。令牌落盘（授权成功 / 续期 / 断开）另由 `STORE_GATE`
//! 串行：它只在本模块取，取它之后才进设置串行闸；没有任何持着设置串行闸的路径会取它，不成环。两把都不进锁秩系统
//! （[`crate::lock_order`] 模块头：只读 / 只换的叶子锁与「只在本模块最外层取」的闸不入秩）。
//!
//! 持着 `STORE_GATE` 不发网络请求（外部审阅 R5）：授权落盘先取登录名（至多 15 s）再取闸，取闸后核一次代号（持闸只短取流程槽
//! 这把叶子锁），这期间已被取消 / 重新开始 / 断开就什么也不写（NEW-twitch-02）；续期先持闸读记录与令牌、放闸发请求（至多 15 s，
//! 期间「断开」/ 授权落盘不被卡住），回来再取闸核对令牌与记录都没变才落盘，变了（断开 / 重新授权 / 手工换令牌）就丢掉这次结果。
//! 续期线程发现的授权故障（[`ERR_REVOKED`] / [`ERR_REFRESH_LOST`]）记进流程槽（[`AuthFlow::flag`]），`status` 回包带出来，
//! 设置页据此提示重新连接。

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use hm_contract::ipc::{IpcErrorCode, TwitchAuthPhase, TwitchAuthReply};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tauri::{AppHandle, Manager as _};

use crate::context::AppContext;

/// 构建时注入的 Twitch 应用 ID（`HM_TWITCH_CLIENT_ID`）；没设为空串。
pub const TWITCH_CLIENT_ID: &str = match option_env!("HM_TWITCH_CLIENT_ID") {
    Some(id) => id,
    None => "",
};
/// 申请设备码
pub const DEVICE_URL: &str = "https://id.twitch.tv/oauth2/device";
/// 换令牌 / 续期
pub const TOKEN_URL: &str = "https://id.twitch.tv/oauth2/token";
/// 查令牌归属（取登录名）
pub const VALIDATE_URL: &str = "https://id.twitch.tv/oauth2/validate";
/// 聊天机器人要的权限
pub const SCOPES: &str = "chat:read chat:edit";
/// RFC 8628 的设备码授权类型
const DEVICE_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// `slow_down` 时轮询间隔的增量（RFC 8628 §3.5）
pub const SLOW_DOWN_STEP_S: u64 = 5;
/// Twitch 没给 `interval` 时的轮询间隔
const DEFAULT_INTERVAL_S: u64 = 5;
/// 轮询间隔上限（`slow_down` 叠加不超过它）
const MAX_INTERVAL_S: u64 = 60;
/// 令牌回包没带 `expires_in` 时按 1 小时记（续期线程会提前 15 分钟续）
const DEFAULT_TOKEN_TTL_S: u64 = 3600;
/// 提前多久续期
pub const REFRESH_LEAD_MS: i64 = 15 * 60 * 1000;
/// 响应体上限（Twitch 的回包都在 1 KB 量级）
pub const BODY_LIMIT: usize = 64 * 1024;
/// 单个请求的超时
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// 轮询等待期间核一次代号的步长（取消要及时）
const CANCEL_TICK: Duration = Duration::from_millis(250);
/// 每秒几个步长
const TICKS_PER_SECOND: u64 = 4;
/// 轮询时连续几次连不上 / 5xx 就放弃
const MAX_TRANSIENT_FAILURES: u32 = 5;
/// 续期线程：启动后多久第一次查
const REFRESH_FIRST_DELAY: Duration = Duration::from_secs(30);
/// 续期线程：之后多久查一次
const REFRESH_PERIOD: Duration = Duration::from_secs(5 * 60);
/// 授权页只认这三个主机（https）
const TRUSTED_HOSTS: [&str; 3] = ["www.twitch.tv", "twitch.tv", "id.twitch.tv"];

/// 原因码（契约 `TwitchAuthReply.error`）：本构建没配 Twitch 应用 ID
pub const ERR_NO_CLIENT_ID: IpcErrorCode = IpcErrorCode::NoClientId;
/// 原因码：连不上 / 超时 / 客户端建不起来
pub const ERR_NETWORK: IpcErrorCode = IpcErrorCode::Network;
/// 原因码：Twitch 回了认不出的错误状态
pub const ERR_HTTP: IpcErrorCode = IpcErrorCode::Http;
/// 原因码：回包形状不对（缺字段、授权页不在白名单、令牌字符不合法、体过大）
pub const ERR_BAD_REPLY: IpcErrorCode = IpcErrorCode::BadReply;
/// 原因码：当前没有等待中的流程（`open`）或流程已被新的 `start` / `cancel` / `disconnect` 取代（被顶掉的那次 `start`
/// 一律回它，设置页显示「已被取消，或被新的连接请求取代」，外部审阅 R12）
pub const ERR_NOT_WAITING: IpcErrorCode = IpcErrorCode::NotWaiting;
/// 原因码：系统浏览器打不开
pub const ERR_OPEN: IpcErrorCode = IpcErrorCode::Open;
/// 原因码：令牌写不进设置
pub const ERR_WRITE: IpcErrorCode = IpcErrorCode::Write;
/// 原因码：凭据管理器里的续期记录读写失败
pub const ERR_SECRET: IpcErrorCode = IpcErrorCode::Secret;
/// 原因码（续期线程记在流程槽，`phase = error`）：refresh token 被撤销，令牌已清——要重新连接
pub const ERR_REVOKED: IpcErrorCode = IpcErrorCode::Revoked;
/// 原因码（同上）：续期换上了新令牌，但新的续期记录没存下——令牌照用，到期后掉线，要重新连接
pub const ERR_REFRESH_LOST: IpcErrorCode = IpcErrorCode::RefreshLost;

/// 构建时注入的应用 ID（去空白后为空 = 没配）。
#[must_use]
pub fn client_id() -> Option<&'static str> {
    let id = TWITCH_CLIENT_ID.trim();
    (!id.is_empty()).then_some(id)
}

/// 本构建配了应用 ID（回包 `clientIdConfigured`；设置页据此决定露不露「连接 Twitch」）。
#[must_use]
pub fn client_id_configured() -> bool {
    client_id().is_some()
}

/* ───────────────────────────── 纯函数 ───────────────────────────── */

/// `application/x-www-form-urlencoded` 编码（WHATWG 口径：字母数字与 `*-._` 原样，空格 `+`，其余 `%XX`）。
///
/// 自己编码，不依赖 reqwest 的 `form` 特性（工作区没开它，开了要动 Cargo.lock）。
#[must_use]
pub fn form_urlencode(pairs: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (i, (key, value)) in pairs.iter().enumerate() {
        if i > 0 {
            out.push('&');
        }
        encode_component(key, &mut out);
        out.push('=');
        encode_component(value, &mut out);
    }
    out
}

fn encode_component(s: &str, out: &mut String) {
    use std::fmt::Write as _;
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                out.push(char::from(b));
            }
            b' ' => out.push('+'),
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
}

fn is_success(status: u16) -> bool {
    (200..300).contains(&status)
}

fn json_of(body: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(body) {
        Ok(Value::Object(map)) => Some(map),
        _ => None,
    }
}

fn str_field<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    map.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn positive_int(map: &Map<String, Value>, key: &str) -> Option<u64> {
    map.get(key).and_then(Value::as_u64).filter(|n| *n > 0)
}

fn secs_to_ms(secs: u64) -> i64 {
    i64::try_from(secs.saturating_mul(1000)).unwrap_or(i64::MAX)
}

/// 申请设备码的成功回包。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceStart {
    /// 轮询凭据（不展示）
    pub device_code: String,
    /// 用户要在 Twitch 页面输入的代码
    pub user_code: String,
    /// 授权页（已过白名单）
    pub verification_uri: String,
    /// 设备码有效秒数
    pub expires_in_s: u64,
    /// 轮询间隔（秒，已夹在 1..=60）
    pub interval_s: u64,
}

/// 读 `POST /oauth2/device` 的回包：非 2xx → `http`；缺字段 / 授权页不在白名单 → `badReply`。
///
/// # Errors
///
/// 原因码（[`ERR_HTTP`] / [`ERR_BAD_REPLY`]）。
pub fn parse_device_start(status: u16, body: &str) -> Result<DeviceStart, IpcErrorCode> {
    if !is_success(status) {
        return Err(ERR_HTTP);
    }
    let map = json_of(body).ok_or(ERR_BAD_REPLY)?;
    let field = |key| str_field(&map, key).map(str::to_owned).ok_or(ERR_BAD_REPLY);
    let device_code = field("device_code")?;
    let user_code = field("user_code")?;
    let verification_uri = field("verification_uri")?;
    if !verification_uri_is_trusted(&verification_uri) {
        return Err(ERR_BAD_REPLY);
    }
    let expires_in_s = positive_int(&map, "expires_in").ok_or(ERR_BAD_REPLY)?;
    let interval_s = positive_int(&map, "interval")
        .unwrap_or(DEFAULT_INTERVAL_S)
        .min(MAX_INTERVAL_S);
    Ok(DeviceStart {
        device_code,
        user_code,
        verification_uri,
        expires_in_s,
        interval_s,
    })
}

/// 换到的令牌（`Debug` 不带令牌本体）。
#[derive(Clone, PartialEq, Eq)]
pub struct TokenGrant {
    /// 访问令牌（不带 `oauth:` 前缀）
    pub access_token: String,
    /// refresh token（public client 只能用一次）
    pub refresh_token: Option<String>,
    /// 访问令牌有效秒数
    pub expires_in_s: u64,
}

impl std::fmt::Debug for TokenGrant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenGrant")
            .field("has_refresh_token", &self.refresh_token.is_some())
            .field("expires_in_s", &self.expires_in_s)
            .finish_non_exhaustive()
    }
}

/// 2xx 令牌回包 → [`TokenGrant`]；访问令牌必须是纯字母数字（IRC `PASS oauth:<token>` 的口径，同
/// [`super::twitch::normalize_oauth_token`]），否则当回包不对。
fn parse_grant(body: &str) -> Option<TokenGrant> {
    let map = json_of(body)?;
    let access_token = str_field(&map, "access_token")?;
    if !access_token.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some(TokenGrant {
        access_token: access_token.to_owned(),
        refresh_token: str_field(&map, "refresh_token")
            .filter(|t| !t.chars().any(char::is_control))
            .map(str::to_owned),
        expires_in_s: positive_int(&map, "expires_in").unwrap_or(DEFAULT_TOKEN_TTL_S),
    })
}

/// 4xx / 5xx 体里的说明：`message` / `error` / `error_description` 拼起来、小写；不是 JSON 时取原文前 200 字符。
fn error_text(body: &str) -> String {
    let joined = json_of(body).map(|map| {
        ["message", "error", "error_description"]
            .iter()
            .filter_map(|key| map.get(*key).and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(" ")
    });
    joined
        .unwrap_or_else(|| body.chars().take(200).collect())
        .to_ascii_lowercase()
}

/// 一次轮询（`POST /oauth2/token`，`grant_type = device_code`）的结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollOutcome {
    /// 用户已授权
    Granted(TokenGrant),
    /// 用户还没输代码：照原间隔再等
    Pending,
    /// 轮询太快（`slow_down` / 429）：间隔加 5 s
    SlowDown,
    /// 连不上 / 5xx：照原间隔再试（连续 [`MAX_TRANSIENT_FAILURES`] 次放弃）
    Transient,
    /// 设备码过期
    Expired,
    /// 用户拒绝
    Denied,
    /// 认不出的错误（原因码）
    Failed(IpcErrorCode),
}

/// 轮询回包分类：说明按子串、不区分大小写判——`pending` → 等，`slow_down` → 加间隔，`expired` / `invalid device code` →
/// 过期，`denied` / `declin` → 拒绝，其余 4xx → `http`；2xx 但令牌读不出 → `badReply`。
#[must_use]
pub fn classify_token_reply(status: u16, body: &str) -> PollOutcome {
    if is_success(status) {
        return parse_grant(body).map_or(PollOutcome::Failed(ERR_BAD_REPLY), PollOutcome::Granted);
    }
    let text = error_text(body);
    if text.contains("pending") {
        PollOutcome::Pending
    } else if text.contains("slow_down") || text.contains("slow down") || status == 429 {
        PollOutcome::SlowDown
    } else if text.contains("expired") || text.contains("invalid device code") {
        PollOutcome::Expired
    } else if text.contains("denied") || text.contains("declin") {
        PollOutcome::Denied
    } else if status >= 500 {
        PollOutcome::Transient
    } else {
        PollOutcome::Failed(ERR_HTTP)
    }
}

/// 一次续期（`POST /oauth2/token`，`grant_type = refresh_token`）的结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshOutcome {
    /// 换到新令牌
    Granted(TokenGrant),
    /// refresh token 已作废（`Invalid refresh token`：用户撤权 / 已被用过）：清令牌、删记录
    Revoked,
    /// 其它失败（网络 / 5xx / 认不出）：留着记录，下一拍再试
    Retry,
}

/// 续期回包分类。
#[must_use]
pub fn classify_refresh_reply(status: u16, body: &str) -> RefreshOutcome {
    if is_success(status) {
        return parse_grant(body).map_or(RefreshOutcome::Retry, RefreshOutcome::Granted);
    }
    if error_text(body).contains("invalid refresh token") {
        RefreshOutcome::Revoked
    } else {
        RefreshOutcome::Retry
    }
}

/// `slow_down` 之后的轮询间隔：加 5 s，不超过 60 s。
#[must_use]
pub fn slowed_interval(current_s: u64) -> u64 {
    current_s
        .saturating_add(SLOW_DOWN_STEP_S)
        .min(MAX_INTERVAL_S)
}

/// 该不该续期：到期前 15 分钟起。
#[must_use]
pub fn needs_refresh(now_ms: i64, expires_at_ms: i64) -> bool {
    now_ms >= expires_at_ms.saturating_sub(REFRESH_LEAD_MS)
}

/// 授权页地址是否可信：只认 `https`，主机（不区分大小写）是 `www.twitch.tv` / `twitch.tv` / `id.twitch.tv`，不带端口与
/// userinfo，整串没有空白 / 控制字符。宿主只打开通过它的地址。
#[must_use]
pub fn verification_uri_is_trusted(uri: &str) -> bool {
    if uri.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some(rest) = uri
        .get(..8)
        .filter(|scheme| scheme.eq_ignore_ascii_case("https://"))
        .and_then(|_| uri.get(8..))
    else {
        return false;
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest.get(..end).unwrap_or_default();
    TRUSTED_HOSTS.iter().any(|h| host.eq_ignore_ascii_case(h))
}

/// 令牌本体：去空白、剥可选的 `oauth:` 前缀（不区分大小写）。
fn token_body(oauth: &str) -> &str {
    let t = oauth.trim();
    t.get(..6)
        .filter(|prefix| prefix.eq_ignore_ascii_case("oauth:"))
        .and_then(|_| t.get(6..))
        .unwrap_or(t)
}

/// 访问令牌的指纹：令牌本体（剥 `oauth:`）的 64 位 FNV-1a，16 位小写十六进制。跨 Rust 版本稳定。
#[must_use]
pub fn access_fp(oauth: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in token_body(oauth).bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// 凭据管理器里的续期记录（`twitchRefresh`，JSON；`Debug` 不带 refresh token）。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshRecord {
    /// refresh token（单次有效）
    pub refresh_token: String,
    /// 访问令牌到期时刻（epoch ms）
    pub expires_at: i64,
    /// 对应访问令牌的指纹（[`access_fp`]）
    pub access_fp: String,
}

impl std::fmt::Debug for RefreshRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RefreshRecord")
            .field("expires_at", &self.expires_at)
            .field("access_fp", &self.access_fp)
            .finish_non_exhaustive()
    }
}

impl RefreshRecord {
    /// 读记录；形状不对 / refresh token 为空回 `None`。
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        serde_json::from_str::<Self>(raw)
            .ok()
            .filter(|r| !r.refresh_token.is_empty())
    }

    /// 写回凭据管理器的 JSON。
    #[must_use]
    pub fn to_json(&self) -> String {
        // 写空串等于把续期凭据静默抹掉；三个字段都是字符串 / 整数，序列化不会失败
        serde_json::to_string(self).expect("RefreshRecord 只有字符串与整数字段")
    }

    /// 由一次授权 / 续期结果建记录；没给 refresh token 回 `None`（不能续期，调用方删记录）。
    #[must_use]
    pub fn of_grant(grant: &TokenGrant, now_ms: i64) -> Option<Self> {
        Some(Self {
            refresh_token: grant.refresh_token.clone()?,
            expires_at: now_ms.saturating_add(secs_to_ms(grant.expires_in_s)),
            access_fp: access_fp(&grant.access_token),
        })
    }

    /// 记录是否属于当前令牌（当前令牌为空也算不属于）。
    #[must_use]
    pub fn matches(&self, current_oauth: &str) -> bool {
        !token_body(current_oauth).is_empty() && self.access_fp == access_fp(current_oauth)
    }
}

/// 续期线程这一拍要做什么。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshPlan {
    /// 没有记录 / 还没到续期时刻
    Idle,
    /// 记录坏了，或对不上当前令牌（手工换过 / 清空过）：删记录、不续
    Drop,
    /// 拿这份记录去续
    Refresh(RefreshRecord),
}

/// 续期决策（纯函数）：`raw` 是凭据管理器里的记录原文。
#[must_use]
pub fn refresh_plan(raw: Option<&str>, current_oauth: &str, now_ms: i64) -> RefreshPlan {
    let Some(raw) = raw else {
        return RefreshPlan::Idle;
    };
    match RefreshRecord::parse(raw) {
        Some(record) if record.matches(current_oauth) => {
            if needs_refresh(now_ms, record.expires_at) {
                RefreshPlan::Refresh(record)
            } else {
                RefreshPlan::Idle
            }
        }
        _ => RefreshPlan::Drop,
    }
}

/// 凭据管理器里有没有属于当前令牌的续期记录（回包 `autoRefresh`）。
#[must_use]
pub fn record_is_live(raw: Option<&str>, current_oauth: &str) -> bool {
    raw.and_then(RefreshRecord::parse)
        .is_some_and(|r| r.matches(current_oauth))
}

/// 授权成功后的设置补丁：`twitchOauth = "oauth:<access>"`；拿到登录名时——频道名为空就填登录名；实际登录身份（`twitchNick`，
/// 空则回退频道名）与登录名不符就把 `twitchNick` 改成登录名（令牌只能以它的主人登录，否则 IRC 认证失败）。
/// `twitchEnabled` 不动（开不开机器人是用户的事）。
#[must_use]
pub fn grant_patch(
    access_token: &str,
    channel: &str,
    nick: &str,
    login: Option<&str>,
) -> Map<String, Value> {
    let mut patch = Map::new();
    patch.insert(
        "twitchOauth".to_owned(),
        Value::String(format!("oauth:{access_token}")),
    );
    let Some(login) = login.map(str::trim).filter(|l| !l.is_empty()) else {
        return patch;
    };
    let channel = channel.trim();
    let nick = nick.trim();
    if channel.is_empty() {
        patch.insert("twitchChannel".to_owned(), Value::String(login.to_owned()));
    }
    let effective = match (nick.is_empty(), channel.is_empty()) {
        (false, _) => nick,
        (true, false) => channel,
        (true, true) => login,
    };
    if !effective.eq_ignore_ascii_case(login) {
        patch.insert("twitchNick".to_owned(), Value::String(login.to_owned()));
    }
    patch
}

/* ───────────────────────────── 流程槽 ───────────────────────────── */

#[derive(Debug)]
struct FlowSlot {
    generation: u64,
    phase: TwitchAuthPhase,
    user_code: Option<String>,
    verification_uri: Option<String>,
    deadline_ms: i64,
    error: Option<IpcErrorCode>,
}

impl FlowSlot {
    const IDLE: Self = Self {
        generation: 0,
        phase: TwitchAuthPhase::Idle,
        user_code: None,
        verification_uri: None,
        deadline_ms: 0,
        error: None,
    };
}

/// 某一刻的流程进度（回包原料）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlowView {
    /// 进度（等待中且已过期限按 `Expired` 报）
    pub phase: TwitchAuthPhase,
    /// 等待中：用户代码
    pub user_code: Option<String>,
    /// 等待中：授权页
    pub verification_uri: Option<String>,
    /// 等待中：剩余秒数
    pub expires_in_s: Option<i64>,
    /// 结束于错误时的原因码
    pub error: Option<IpcErrorCode>,
}

/// 进程内唯一的授权流程槽（代号 + 进度）。
#[derive(Debug)]
pub struct AuthFlow {
    slot: Mutex<FlowSlot>,
}

impl Default for AuthFlow {
    fn default() -> Self {
        Self::new()
    }
}

impl AuthFlow {
    /// 空槽。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            slot: Mutex::new(FlowSlot::IDLE),
        }
    }

    fn lock(&self) -> MutexGuard<'_, FlowSlot> {
        crate::supervise::lock_recover(&self.slot).0
    }

    /// 作废进行中的流程（轮询线程下一个步长就退出），回到空闲；返回新代号。
    pub fn reset(&self) -> u64 {
        let mut slot = self.lock();
        let generation = slot.generation.wrapping_add(1);
        *slot = FlowSlot {
            generation,
            ..FlowSlot::IDLE
        };
        generation
    }

    /// 代号是否仍是当前的。
    #[must_use]
    pub fn is_current(&self, generation: u64) -> bool {
        self.lock().generation == generation
    }

    fn begin_waiting(&self, generation: u64, device: &DeviceStart, deadline_ms: i64) -> bool {
        let mut slot = self.lock();
        if slot.generation != generation {
            return false;
        }
        slot.phase = TwitchAuthPhase::Waiting;
        slot.user_code = Some(device.user_code.clone());
        slot.verification_uri = Some(device.verification_uri.clone());
        slot.deadline_ms = deadline_ms;
        slot.error = None;
        true
    }

    /// 以 `phase` 结束 `generation` 这一轮（代号已变则不动）；返回实际记下的进度（代号已变回 `Idle`）。
    fn finish(
        &self,
        generation: u64,
        phase: TwitchAuthPhase,
        error: Option<IpcErrorCode>,
    ) -> TwitchAuthPhase {
        let mut slot = self.lock();
        if slot.generation != generation {
            return TwitchAuthPhase::Idle;
        }
        *slot = FlowSlot {
            generation,
            phase,
            error,
            ..FlowSlot::IDLE
        };
        phase
    }

    /// 续期线程报的授权故障（[`ERR_REVOKED`] / [`ERR_REFRESH_LOST`]）：不在等待中时把槽记成 `error` + 原因码，代号不变；
    /// 等待中不动（用户正在重新连接，新授权落盘后故障自然消失）。下一次 `start` / `cancel` / `disconnect` 复位时清掉。
    /// 返回是否记下。
    pub fn flag(&self, code: IpcErrorCode) -> bool {
        let mut slot = self.lock();
        if slot.phase == TwitchAuthPhase::Waiting {
            return false;
        }
        *slot = FlowSlot {
            generation: slot.generation,
            phase: TwitchAuthPhase::Error,
            error: Some(code),
            ..FlowSlot::IDLE
        };
        true
    }

    /// 此刻的进度：等待中且已过期限按 `Expired` 报（轮询线程下一拍才会落账）。
    #[must_use]
    pub fn view(&self, now_ms: i64) -> FlowView {
        let slot = self.lock();
        if slot.phase != TwitchAuthPhase::Waiting {
            return FlowView {
                phase: slot.phase,
                error: slot.error,
                ..FlowView::default()
            };
        }
        if now_ms >= slot.deadline_ms {
            return FlowView {
                phase: TwitchAuthPhase::Expired,
                ..FlowView::default()
            };
        }
        FlowView {
            phase: TwitchAuthPhase::Waiting,
            user_code: slot.user_code.clone(),
            verification_uri: slot.verification_uri.clone(),
            expires_in_s: Some(slot.deadline_ms.saturating_sub(now_ms) / 1000),
            error: None,
        }
    }
}

/// 进度 → 回包。`error` 优先于进度里记下的原因码；代码 / 地址 / 剩余秒数只在等待中带；`client_id_configured` 原样带上
///（生产取 [`client_id_configured`]）。
#[must_use]
pub fn reply_of(
    view: &FlowView,
    ok: bool,
    error: Option<IpcErrorCode>,
    auto_refresh: bool,
    client_id_configured: bool,
) -> TwitchAuthReply {
    let waiting = view.phase == TwitchAuthPhase::Waiting;
    TwitchAuthReply {
        ok,
        phase: view.phase,
        user_code: view.user_code.clone().filter(|_| waiting),
        verification_uri: view.verification_uri.clone().filter(|_| waiting),
        expires_in: view.expires_in_s.filter(|_| waiting),
        error: error.or(view.error).map(String::from),
        auto_refresh,
        client_id_configured,
    }
}

/// 动作在发请求之前就办不成（没配应用 ID / 客户端建不起来）：`{ ok: false, phase: "error", error }`，流程槽不动。
#[must_use]
pub fn refusal_reply(
    code: IpcErrorCode,
    auto_refresh: bool,
    client_id_configured: bool,
) -> TwitchAuthReply {
    reply_of(
        &FlowView {
            phase: TwitchAuthPhase::Error,
            ..FlowView::default()
        },
        false,
        Some(code),
        auto_refresh,
        client_id_configured,
    )
}

/* ───────────────────────────── 传输与宿主（可注入） ───────────────────────────── */

/// Twitch 的 HTTP 传输：回 `(状态码, 响应体)`，**非 2xx 也回体**；连不上 / 超时回 `network`，体超过 64 KB 回 `badReply`。
pub trait TokenHttp: std::fmt::Debug + Send + Sync {
    /// `POST`，表单体（`application/x-www-form-urlencoded`，[`form_urlencode`]）。
    ///
    /// # Errors
    ///
    /// 原因码（[`ERR_NETWORK`] / [`ERR_BAD_REPLY`]）。
    fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Result<(u16, String), IpcErrorCode>;

    /// `GET`，带 `Authorization: OAuth <access_token>`（`/oauth2/validate`）。
    ///
    /// # Errors
    ///
    /// 同 [`TokenHttp::post_form`]。
    fn get_oauth(&self, url: &str, access_token: &str) -> Result<(u16, String), IpcErrorCode>;
}

/// 当前的 Twitch 身份（三个设置键的值；`Debug` 不带令牌）。
#[derive(Clone, Default, PartialEq, Eq)]
pub struct TwitchIdentity {
    /// `twitchOauth`（内存明文）
    pub oauth: String,
    /// `twitchChannel`
    pub channel: String,
    /// `twitchNick`
    pub nick: String,
}

impl std::fmt::Debug for TwitchIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TwitchIdentity")
            .field("has_oauth", &!self.oauth.is_empty())
            .field("channel", &self.channel)
            .field("nick", &self.nick)
            .finish()
    }
}

/// 宿主侧读写（时钟、等待、设置、续期记录），单测换成内存桩。
pub trait AuthStore: std::fmt::Debug + Send + Sync {
    /// 当前时刻（epoch ms）
    fn now_ms(&self) -> i64;
    /// 等一会儿（生产 `thread::sleep`）
    fn pause(&self, step: Duration);
    /// 当前 Twitch 身份
    fn identity(&self) -> TwitchIdentity;
    /// 写设置并跑副作用（`twitchOauth` 进凭据管理器、IRC 重连）。
    ///
    /// # Errors
    ///
    /// [`ERR_WRITE`]。
    fn write_settings(&self, patch: &Map<String, Value>) -> Result<(), IpcErrorCode>;
    /// 读续期记录。
    ///
    /// # Errors
    ///
    /// [`ERR_SECRET`]。
    fn read_record(&self) -> Result<Option<String>, IpcErrorCode>;
    /// 写续期记录。
    ///
    /// # Errors
    ///
    /// [`ERR_SECRET`]。
    fn write_record(&self, raw: &str) -> Result<(), IpcErrorCode>;
    /// 删续期记录（不存在算成功）。
    ///
    /// # Errors
    ///
    /// [`ERR_SECRET`]。
    fn delete_record(&self) -> Result<(), IpcErrorCode>;
}

/// 令牌落盘闸（见模块头「并发」）。
static STORE_GATE: Mutex<()> = Mutex::new(());

fn store_gate() -> MutexGuard<'static, ()> {
    crate::supervise::lock_recover(&STORE_GATE).0
}

/// 回包 `autoRefresh`：凭据管理器里有属于当前令牌的续期记录。
#[must_use]
pub fn auto_refresh_of(store: &dyn AuthStore) -> bool {
    let raw = store.read_record().ok().flatten();
    record_is_live(raw.as_deref(), &store.identity().oauth)
}

/* ───────────────────────────── 授权流程 ───────────────────────────── */

/// 一轮轮询的工作单（[`begin`] 的产物）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollJob {
    /// 本轮代号
    pub generation: u64,
    /// 设备码
    pub device: DeviceStart,
    /// 设备码过期时刻（epoch ms）
    pub deadline_ms: i64,
}

/// 作废旧流程、申请设备码、把流程槽置为等待中。失败时流程槽记为 `error` + 原因码。
///
/// # Errors
///
/// 原因码：[`ERR_NETWORK`] / [`ERR_HTTP`] / [`ERR_BAD_REPLY`]；申请期间又来了一次 `start`（或 `cancel` / `disconnect`）
/// 回 [`ERR_NOT_WAITING`]——申请本身失败了也回它（这一轮已被取代，失败原因不再相干；外部审阅 R12）。
pub fn begin(
    flow: &AuthFlow,
    client_id: &str,
    http: &dyn TokenHttp,
    store: &dyn AuthStore,
) -> Result<PollJob, IpcErrorCode> {
    let generation = flow.reset();
    let started = http
        .post_form(DEVICE_URL, &[("client_id", client_id), ("scopes", SCOPES)])
        .and_then(|(status, body)| parse_device_start(status, &body));
    let device = match started {
        Ok(device) => device,
        Err(code) => {
            // 代号已变时 `finish` 不动槽、回 `Idle`
            if flow.finish(generation, TwitchAuthPhase::Error, Some(code)) == TwitchAuthPhase::Idle
            {
                return Err(ERR_NOT_WAITING);
            }
            return Err(code);
        }
    };
    let deadline_ms = store
        .now_ms()
        .saturating_add(secs_to_ms(device.expires_in_s));
    if !flow.begin_waiting(generation, &device, deadline_ms) {
        return Err(ERR_NOT_WAITING);
    }
    Ok(PollJob {
        generation,
        device,
        deadline_ms,
    })
}

/// 等 `interval_s` 秒，每 250 ms 核一次代号；代号变了回 `false`。
fn wait_interval(flow: &AuthFlow, generation: u64, interval_s: u64, store: &dyn AuthStore) -> bool {
    for _ in 0..interval_s.saturating_mul(TICKS_PER_SECOND) {
        if !flow.is_current(generation) {
            return false;
        }
        store.pause(CANCEL_TICK);
    }
    flow.is_current(generation)
}

/// 按间隔轮询直到成功 / 过期 / 拒绝 / 失败 / 被取消；返回结束时的进度（被取消回 `Idle`，什么也不写）。
///
/// 阻塞：生产在专用线程上跑（[`start`]）。
pub fn poll_until_done(
    flow: &AuthFlow,
    job: &PollJob,
    client_id: &str,
    http: &dyn TokenHttp,
    store: &dyn AuthStore,
) -> TwitchAuthPhase {
    let generation = job.generation;
    let form = [
        ("client_id", client_id),
        ("scopes", SCOPES),
        ("device_code", job.device.device_code.as_str()),
        ("grant_type", DEVICE_GRANT_TYPE),
    ];
    let mut interval_s = job.device.interval_s;
    let mut transient = 0_u32;
    loop {
        if !wait_interval(flow, generation, interval_s, store) {
            return TwitchAuthPhase::Idle;
        }
        if store.now_ms() >= job.deadline_ms {
            return flow.finish(generation, TwitchAuthPhase::Expired, None);
        }
        let outcome = http
            .post_form(TOKEN_URL, &form)
            .map_or(PollOutcome::Transient, |(status, body)| {
                classify_token_reply(status, &body)
            });
        match outcome {
            PollOutcome::Pending => transient = 0,
            PollOutcome::SlowDown => interval_s = slowed_interval(interval_s),
            PollOutcome::Transient => {
                transient += 1;
                if transient >= MAX_TRANSIENT_FAILURES {
                    return flow.finish(generation, TwitchAuthPhase::Error, Some(ERR_NETWORK));
                }
            }
            PollOutcome::Expired => {
                return flow.finish(generation, TwitchAuthPhase::Expired, None);
            }
            PollOutcome::Denied => return flow.finish(generation, TwitchAuthPhase::Denied, None),
            PollOutcome::Failed(code) => {
                return flow.finish(generation, TwitchAuthPhase::Error, Some(code));
            }
            PollOutcome::Granted(grant) => {
                // 拿到令牌之前被取消：丢掉，不写
                if !flow.is_current(generation) {
                    return TwitchAuthPhase::Idle;
                }
                return match store_grant(flow, generation, &grant, http, store) {
                    Ok(GrantStep::Stored) => {
                        flow.finish(generation, TwitchAuthPhase::Success, None)
                    }
                    // 取登录名期间被取消 / 重新开始 / 断开：什么也没写，槽归新的一轮
                    Ok(GrantStep::Superseded) => TwitchAuthPhase::Idle,
                    Err(code) => flow.finish(generation, TwitchAuthPhase::Error, Some(code)),
                };
            }
        }
    }
}

/// `GET /oauth2/validate` 取令牌主人的登录名（失败回 `None`，补丁就只写令牌）。
fn fetch_login(http: &dyn TokenHttp, access_token: &str) -> Option<String> {
    let (status, body) = http.get_oauth(VALIDATE_URL, access_token).ok()?;
    if !is_success(status) {
        return None;
    }
    str_field(&json_of(&body)?, "login")
        .filter(|l| l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .map(str::to_ascii_lowercase)
}

/// 授权落盘的结论（[`store_grant`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantStep {
    /// 令牌已写进设置（续期记录没存下只记日志）
    Stored,
    /// 取登录名期间（不持闸，至多 15 s）这一轮已被取消 / 新的 `start` / 断开取代：什么也不写（NEW-twitch-02）
    Superseded,
}

/// 授权成功：取登录名（不持闸）→ 取闸 → 核 `generation` 仍是当前一轮 → 写令牌（与频道 / 登录名补丁）→ 写续期记录。
/// 代号已变回 [`GrantStep::Superseded`]、什么也不写（同续期的 [`RefreshStep::Superseded`]）；令牌写不进回 `write`；
/// 记录写不进只记日志（令牌照用，`autoRefresh` 为假，过期后要重新连接）。
///
/// 锁：`STORE_GATE` 在外；核代号时持闸短取流程槽（叶子锁，不取别的锁），放开后才写设置（设置串行闸 / 凭据库在闸内）。
///
/// # Errors
///
/// [`ERR_WRITE`]。
pub fn store_grant(
    flow: &AuthFlow,
    generation: u64,
    grant: &TokenGrant,
    http: &dyn TokenHttp,
    store: &dyn AuthStore,
) -> Result<GrantStep, IpcErrorCode> {
    let login = fetch_login(http, &grant.access_token);
    let _gate = store_gate();
    if !flow.is_current(generation) {
        return Ok(GrantStep::Superseded);
    }
    let id = store.identity();
    let patch = grant_patch(&grant.access_token, &id.channel, &id.nick, login.as_deref());
    store.write_settings(&patch)?;
    let saved = match RefreshRecord::of_grant(grant, store.now_ms()) {
        Some(record) => store.write_record(&record.to_json()),
        None => store.delete_record(),
    };
    if let Err(code) = saved {
        tracing::warn!("[twitch-auth] 续期记录没存下（{code}）：令牌照用，过期后需重新连接");
    }
    Ok(GrantStep::Stored)
}

/* ───────────────────────────── 续期 ───────────────────────────── */

/// 续期线程一拍的结论。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshStep {
    /// 没有要做的（没有记录 / 没到时刻 / 读不出记录）
    Idle,
    /// 记录作废已删（坏记录 / 手工换过令牌）
    Dropped,
    /// refresh token 被撤销：令牌已清（清不掉时记录留着，下一拍再清）——授权失效，要重新连接
    Revoked,
    /// 已换上新令牌
    Refreshed,
    /// 已换上新令牌，但新的续期记录没存下：令牌照用，到期后掉线（下一拍记录按对不上令牌作废）
    RecordLost,
    /// 续期请求在途时授权被断开 / 替换（令牌或记录变了）：丢掉这次结果，什么也不写
    Superseded,
    /// 这一拍没续成，下一拍再试
    Retry,
}

impl RefreshStep {
    /// 要报给用户的授权故障（记进流程槽的原因码）；其余结论不打扰用户。
    #[must_use]
    pub const fn fault(self) -> Option<IpcErrorCode> {
        match self {
            Self::Revoked => Some(ERR_REVOKED),
            Self::RecordLost => Some(ERR_REFRESH_LOST),
            Self::Idle | Self::Dropped | Self::Refreshed | Self::Superseded | Self::Retry => None,
        }
    }
}

/// 续期一拍：持闸读记录与令牌 → 决策 → **放闸**发续期请求（至多 15 s，期间「断开」/ 授权落盘不被卡住）→ 再取闸核对令牌与
/// 记录都没变（[`unchanged_since`]）→ 存回或作废（单次有效的 refresh token 换到就先存）。
pub fn refresh_once(client_id: &str, http: &dyn TokenHttp, store: &dyn AuthStore) -> RefreshStep {
    let (raw, oauth, record) = {
        let _gate = store_gate();
        let Ok(raw) = store.read_record() else {
            return RefreshStep::Idle;
        };
        let oauth = store.identity().oauth;
        match refresh_plan(raw.as_deref(), &oauth, store.now_ms()) {
            RefreshPlan::Idle => return RefreshStep::Idle,
            RefreshPlan::Drop => return drop_record(store),
            RefreshPlan::Refresh(record) => (raw, oauth, record),
        }
    };
    let form = [
        ("client_id", client_id),
        ("grant_type", "refresh_token"),
        ("refresh_token", record.refresh_token.as_str()),
    ];
    let outcome = http
        .post_form(TOKEN_URL, &form)
        .map_or(RefreshOutcome::Retry, |(status, body)| {
            classify_refresh_reply(status, &body)
        });
    if matches!(outcome, RefreshOutcome::Retry) {
        return RefreshStep::Retry;
    }
    let _gate = store_gate();
    if !unchanged_since(store, raw.as_deref(), &oauth) {
        return RefreshStep::Superseded;
    }
    match outcome {
        RefreshOutcome::Retry => RefreshStep::Retry,
        RefreshOutcome::Revoked => revoke(store),
        RefreshOutcome::Granted(grant) => persist_refreshed(&grant, &oauth, store),
    }
}

/// 续期请求在途（放了闸）期间令牌与记录都没变（调用方持闸）。令牌变了 = 断开 / 重新授权 / 手工换过；记录变了 = 断开时记录
/// 已删而令牌没清掉等。记录此刻读不出时只凭令牌判断：凭据管理器一时读不出不该把已到手的新令牌丢掉（旧 refresh token 已用掉）。
fn unchanged_since(store: &dyn AuthStore, raw: Option<&str>, oauth: &str) -> bool {
    if store.identity().oauth != oauth {
        return false;
    }
    match store.read_record() {
        Ok(now) => now.as_deref() == raw,
        Err(_) => true,
    }
}

/// refresh token 被撤销（用户在 Twitch 撤了授权）：访问令牌同样失效，留着会让设置页显示「已连接」而机器人其实连不上——
/// 清空 `twitchOauth`（凭据管理器里的那条随之删掉、IRC 随之下线），再删记录。令牌没清掉时记录留着，下一拍续期仍被拒，再清一次。
fn revoke(store: &dyn AuthStore) -> RefreshStep {
    let mut patch = Map::new();
    patch.insert("twitchOauth".to_owned(), Value::String(String::new()));
    match store.write_settings(&patch) {
        Ok(()) => {
            if let Err(code) = store.delete_record() {
                tracing::warn!(
                    "[twitch-auth] 授权已被撤销，续期记录没删掉（{code}）：下一拍按对不上令牌再删"
                );
            }
        }
        Err(code) => {
            tracing::warn!("[twitch-auth] 授权已被撤销，令牌没清掉（{code}）：下一拍再清");
        }
    }
    RefreshStep::Revoked
}

fn drop_record(store: &dyn AuthStore) -> RefreshStep {
    if let Err(code) = store.delete_record() {
        tracing::warn!("[twitch-auth] 作废的续期记录删不掉（{code}）");
        return RefreshStep::Retry;
    }
    RefreshStep::Dropped
}

/// 续期换到新令牌后的落盘：先把**新的** refresh token 存下（指纹仍是旧令牌、到期记为此刻——设置没写成时下一拍拿新 refresh token
/// 再续，旧的已经用掉了），再写令牌，最后把记录改成新令牌的。
fn persist_refreshed(grant: &TokenGrant, old_oauth: &str, store: &dyn AuthStore) -> RefreshStep {
    let now = store.now_ms();
    if let Some(refresh_token) = grant.refresh_token.clone() {
        let interim = RefreshRecord {
            refresh_token,
            expires_at: now,
            access_fp: access_fp(old_oauth),
        };
        if let Err(code) = store.write_record(&interim.to_json()) {
            tracing::warn!("[twitch-auth] 新 refresh token 暂存失败（{code}）");
        }
    }
    let mut patch = Map::new();
    patch.insert(
        "twitchOauth".to_owned(),
        Value::String(format!("oauth:{}", grant.access_token)),
    );
    if store.write_settings(&patch).is_err() {
        return RefreshStep::Retry;
    }
    let saved = match RefreshRecord::of_grant(grant, now) {
        Some(record) => store.write_record(&record.to_json()),
        None => store.delete_record(),
    };
    if let Err(code) = saved {
        tracing::warn!("[twitch-auth] 续期后的记录没存下（{code}）：下次到期需重新连接");
        return RefreshStep::RecordLost;
    }
    RefreshStep::Refreshed
}

/// 断开：删续期记录、清空 `twitchOauth`（凭据管理器里的那条随之删掉）。调用方先作废流程槽。
///
/// # Errors
///
/// [`ERR_WRITE`]（令牌没清掉）/ [`ERR_SECRET`]（令牌已清、记录没删掉）。
pub fn disconnect_with(store: &dyn AuthStore) -> Result<(), IpcErrorCode> {
    let _gate = store_gate();
    let record = store.delete_record();
    let mut patch = Map::new();
    patch.insert("twitchOauth".to_owned(), Value::String(String::new()));
    store.write_settings(&patch)?;
    record
}

/* ───────────────────────────── 生产装配 ───────────────────────────── */

/// 进程内唯一的流程槽。
static FLOW: AuthFlow = AuthFlow::new();

/// [`AuthStore`] 的生产实现：设置走 [`crate::context::write_host_settings`]（副作用经命令面注册的执行器），续期记录走集成密钥库
/// （[`super::host::IntegrationsState::secrets`]）。**只在非主线程用**（设置副作用会同步等主线程）。
#[derive(Debug, Clone)]
pub struct AppAuthStore {
    app: AppHandle,
}

impl AppAuthStore {
    /// 包一个句柄。
    #[must_use]
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }

    fn with_secrets<R>(
        &self,
        op: impl FnOnce(&dyn crate::secrets::SecretStore) -> Result<R, super::IntegrationError>,
    ) -> Result<R, IpcErrorCode> {
        let state = self
            .app
            .try_state::<super::host::IntegrationsState>()
            .ok_or(ERR_SECRET)?;
        op(&*state.secrets).map_err(|e| {
            tracing::warn!("[twitch-auth] 续期记录读写失败：{e}");
            ERR_SECRET
        })
    }
}

impl AuthStore for AppAuthStore {
    fn now_ms(&self) -> i64 {
        crate::logging::now_ms()
    }

    fn pause(&self, step: Duration) {
        std::thread::sleep(step);
    }

    fn identity(&self) -> TwitchIdentity {
        self.app
            .try_state::<AppContext>()
            .map(|ctx| {
                ctx.read_settings(|c| TwitchIdentity {
                    oauth: c.settings.text("twitchOauth").to_owned(),
                    channel: c.settings.text("twitchChannel").to_owned(),
                    nick: c.settings.text("twitchNick").to_owned(),
                })
            })
            .unwrap_or_default()
    }

    fn write_settings(&self, patch: &Map<String, Value>) -> Result<(), IpcErrorCode> {
        match crate::context::write_host_settings(&self.app, patch) {
            Ok(failed) => {
                if !failed.is_empty() {
                    tracing::warn!("[twitch-auth] 令牌已保存，副作用失败：{failed:?}");
                }
                Ok(())
            }
            Err(e) => {
                tracing::warn!("[twitch-auth] 令牌写入设置失败：{e}");
                Err(ERR_WRITE)
            }
        }
    }

    fn read_record(&self) -> Result<Option<String>, IpcErrorCode> {
        self.with_secrets(|s| s.get(crate::secrets::KEY_TWITCH_REFRESH))
    }

    fn write_record(&self, raw: &str) -> Result<(), IpcErrorCode> {
        self.with_secrets(|s| s.set(crate::secrets::KEY_TWITCH_REFRESH, raw))
    }

    fn delete_record(&self) -> Result<(), IpcErrorCode> {
        self.with_secrets(|s| s.delete(crate::secrets::KEY_TWITCH_REFRESH))
    }
}

/// 生产传输：reqwest 阻塞客户端（代理口径同取数客户端、不跟随重定向），每请求 15 s 超时、体上限 64 KB。
#[derive(Debug)]
pub struct ReqwestTokenHttp {
    client: reqwest::blocking::Client,
}

impl TokenHttp for ReqwestTokenHttp {
    fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Result<(u16, String), IpcErrorCode> {
        let sent = self
            .client
            .post(url)
            .timeout(REQUEST_TIMEOUT)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .header(reqwest::header::ACCEPT, "application/json")
            .body(form_urlencode(form))
            .send();
        read_capped(sent)
    }

    fn get_oauth(&self, url: &str, access_token: &str) -> Result<(u16, String), IpcErrorCode> {
        let sent = self
            .client
            .get(url)
            .timeout(REQUEST_TIMEOUT)
            .header(
                reqwest::header::AUTHORIZATION,
                format!("OAuth {access_token}"),
            )
            .header(reqwest::header::ACCEPT, "application/json")
            .send();
        read_capped(sent)
    }
}

/// 读状态码与至多 64 KB 的体（**不论状态码**）。
fn read_capped(
    sent: reqwest::Result<reqwest::blocking::Response>,
) -> Result<(u16, String), IpcErrorCode> {
    use std::io::Read as _;
    let response = sent.map_err(|e| {
        tracing::warn!("[twitch-auth] 请求失败：{e}");
        ERR_NETWORK
    })?;
    let status = response.status().as_u16();
    let mut body = Vec::new();
    response
        .take((BODY_LIMIT + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|e| {
            tracing::warn!("[twitch-auth] 读响应体失败（HTTP {status}）：{e}");
            ERR_NETWORK
        })?;
    if body.len() > BODY_LIMIT {
        return Err(ERR_BAD_REPLY);
    }
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
}

/// 按当前代理设置建传输；建不起来回 `None`。
#[must_use]
pub fn production_http(app: &AppHandle) -> Option<Arc<dyn TokenHttp>> {
    let snapshot = app
        .try_state::<AppContext>()
        .map(|ctx| ctx.read_settings(|c| crate::stores::SettingsSnapshot::of(&c.settings)))
        .unwrap_or_default();
    match crate::stores::build_raw_http_client(&snapshot) {
        Ok(client) => Some(Arc::new(ReqwestTokenHttp { client })),
        Err(e) => {
            tracing::warn!("[twitch-auth] HTTP 客户端构建失败：{e}");
            None
        }
    }
}

/// `twitch-auth start`：没配应用 ID 直接拒（不发请求）；否则申请设备码、起轮询线程，回等待中的进度。
///
/// 阻塞（申请设备码至多 15 s）：在命令的阻塞线程池里调。
#[must_use]
pub fn start(app: &AppHandle) -> TwitchAuthReply {
    let store = AppAuthStore::new(app.clone());
    let Some(client_id) = client_id() else {
        return refusal_reply(ERR_NO_CLIENT_ID, auto_refresh_of(&store), false);
    };
    let Some(http) = production_http(app) else {
        return refusal_reply(ERR_NETWORK, auto_refresh_of(&store), true);
    };
    match begin(&FLOW, client_id, &*http, &store) {
        Ok(job) => {
            spawn_poller(job, client_id, http, store.clone());
            status_reply(&store, true, None)
        }
        Err(code) => status_reply(&store, false, Some(code)),
    }
}

fn spawn_poller(
    job: PollJob,
    client_id: &'static str,
    http: Arc<dyn TokenHttp>,
    store: AppAuthStore,
) {
    let generation = job.generation;
    let spawned = std::thread::Builder::new()
        .name("twitch-auth".to_owned())
        .spawn(move || {
            let phase = poll_until_done(&FLOW, &job, client_id, &*http, &store);
            tracing::info!("[twitch-auth] 授权流程结束：{phase:?}");
        });
    if let Err(e) = spawned {
        tracing::warn!("[twitch-auth] 轮询线程起不来：{e}");
        FLOW.finish(generation, TwitchAuthPhase::Error, Some(ERR_NETWORK));
    }
}

fn status_reply(store: &dyn AuthStore, ok: bool, error: Option<IpcErrorCode>) -> TwitchAuthReply {
    flow_reply(&FLOW, store, ok, error, client_id_configured())
}

/// 流程槽 + 宿主读写 → 回包（`status` / `open` / `cancel` / `disconnect` / 成功的 `start` 共用）；应用 ID 有无由调用方给，
/// 单测两种都走。
fn flow_reply(
    flow: &AuthFlow,
    store: &dyn AuthStore,
    ok: bool,
    error: Option<IpcErrorCode>,
    client_id_configured: bool,
) -> TwitchAuthReply {
    reply_of(
        &flow.view(store.now_ms()),
        ok,
        error,
        auto_refresh_of(store),
        client_id_configured,
    )
}

/// `twitch-auth status`：只读当前进度。
#[must_use]
pub fn status(app: &AppHandle) -> TwitchAuthReply {
    status_reply(&AppAuthStore::new(app.clone()), true, None)
}

/// `twitch-auth open`：用系统浏览器打开本次流程的授权页（只开宿主自己从 Twitch 拿到、过了白名单的地址）。
#[must_use]
pub fn open(app: &AppHandle) -> TwitchAuthReply {
    use tauri_plugin_opener::OpenerExt as _;
    let store = AppAuthStore::new(app.clone());
    let view = FLOW.view(store.now_ms());
    let uri = view
        .verification_uri
        .clone()
        .filter(|u| view.phase == TwitchAuthPhase::Waiting && verification_uri_is_trusted(u));
    let Some(uri) = uri else {
        return status_reply(&store, false, Some(ERR_NOT_WAITING));
    };
    match app.opener().open_url(uri, None::<&str>) {
        Ok(()) => status_reply(&store, true, None),
        Err(e) => {
            tracing::warn!("[twitch-auth] 打不开授权页：{e}");
            status_reply(&store, false, Some(ERR_OPEN))
        }
    }
}

/// `twitch-auth cancel`：放弃进行中的流程（已存的令牌不动）。
#[must_use]
pub fn cancel(app: &AppHandle) -> TwitchAuthReply {
    FLOW.reset();
    status(app)
}

/// `twitch-auth disconnect`：放弃流程、删续期记录、清空 `twitchOauth`。
#[must_use]
pub fn disconnect(app: &AppHandle) -> TwitchAuthReply {
    FLOW.reset();
    let store = AppAuthStore::new(app.clone());
    match disconnect_with(&store) {
        Ok(()) => status_reply(&store, true, None),
        Err(code) => status_reply(&store, false, Some(code)),
    }
}

/// 起续期线程（`app::boot_runtime_background` 在集成同步之后调）：启动 30 s 后查一次，之后每 5 分钟查一次，到期前 15 分钟续。
/// 没配应用 ID 时不起。
pub fn spawn_refresher(app: &AppHandle) {
    let Some(client_id) = client_id() else {
        return;
    };
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("twitch-refresh".to_owned())
        .spawn(move || {
            let store = AppAuthStore::new(app.clone());
            std::thread::sleep(REFRESH_FIRST_DELAY);
            loop {
                refresh_tick(&app, client_id, &store);
                std::thread::sleep(REFRESH_PERIOD);
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("[twitch-auth] 续期线程起不来：{e}");
    }
}

fn refresh_tick(app: &AppHandle, client_id: &str, store: &AppAuthStore) {
    // 没有记录时不建客户端（绝大多数用户走这里）
    if !matches!(store.read_record(), Ok(Some(_))) {
        return;
    }
    let Some(http) = production_http(app) else {
        return;
    };
    let step = refresh_once(client_id, &*http, store);
    match step {
        RefreshStep::Refreshed => tracing::info!("[twitch-auth] 令牌已续期"),
        RefreshStep::Dropped => tracing::info!("[twitch-auth] 续期记录已作废（手工换过令牌）"),
        RefreshStep::Revoked => tracing::warn!("[twitch-auth] 授权已被撤销：令牌已清，需重新连接"),
        RefreshStep::RecordLost => tracing::warn!("[twitch-auth] 令牌已续期，但续期记录没存下"),
        RefreshStep::Superseded => {
            tracing::info!("[twitch-auth] 续期期间授权被断开或替换，丢掉这次结果")
        }
        RefreshStep::Retry => tracing::debug!("[twitch-auth] 本拍没续成，稍后再试"),
        RefreshStep::Idle => {}
    }
    if let Some(code) = step.fault() {
        FLOW.flag(code);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::VecDeque;

    fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().expect("测试锁")
    }

    fn reply(status: u16, body: Value) -> Result<(u16, String), IpcErrorCode> {
        Ok((status, body.to_string()))
    }

    fn device_body() -> Value {
        json!({
            "device_code": "dev-123",
            "user_code": "ABCD-EFGH",
            "verification_uri": "https://www.twitch.tv/activate?device-code=ABCD-EFGH",
            "expires_in": 1800,
            "interval": 5
        })
    }

    fn record_json(refresh_token: &str, expires_at: i64, oauth: &str) -> String {
        RefreshRecord {
            refresh_token: refresh_token.to_owned(),
            expires_at,
            access_fp: access_fp(oauth),
        }
        .to_json()
    }

    /// 脚本桩：按顺序吐预设回包（吐完回 `network`），记下每次发出的请求；`cancel_at = (n, flow)` 时在第 n 次
    /// POST 返回之前取消流程（模拟「令牌已到手、用户先点了取消」）；`reset_on_validate` 时在取登录名返回之前取消流程
    /// （模拟「`fetch_login` 那至多 15 s 里用户取消 / 重新开始」，NEW-twitch-02）。
    #[derive(Debug, Default)]
    struct ScriptHttp {
        posts: Mutex<VecDeque<Result<(u16, String), IpcErrorCode>>>,
        validate: Mutex<Option<(u16, String)>>,
        sent: Mutex<Vec<String>>,
        cancel_at: Option<(usize, Arc<AuthFlow>)>,
        reset_on_validate: Option<Arc<AuthFlow>>,
    }

    impl ScriptHttp {
        fn new(replies: Vec<Result<(u16, String), IpcErrorCode>>) -> Self {
            Self {
                posts: Mutex::new(replies.into()),
                ..Self::default()
            }
        }

        fn sent(&self) -> Vec<String> {
            lock(&self.sent).clone()
        }
    }

    impl TokenHttp for ScriptHttp {
        fn post_form(
            &self,
            url: &str,
            form: &[(&str, &str)],
        ) -> Result<(u16, String), IpcErrorCode> {
            let n = {
                let mut sent = lock(&self.sent);
                sent.push(format!("{url} {}", form_urlencode(form)));
                sent.len()
            };
            if let Some((at, flow)) = &self.cancel_at {
                if *at == n {
                    flow.reset();
                }
            }
            lock(&self.posts).pop_front().unwrap_or(Err(ERR_NETWORK))
        }

        fn get_oauth(&self, url: &str, _access_token: &str) -> Result<(u16, String), IpcErrorCode> {
            assert_eq!(url, VALIDATE_URL);
            if let Some(flow) = &self.reset_on_validate {
                flow.reset();
            }
            lock(&self.validate).clone().ok_or(ERR_NETWORK)
        }
    }

    /// 续期请求在途时先跑 `during`（模拟此刻点了断开 / 手工换了令牌），再吐 `reply`。`during` 里取落盘闸：续期若持着闸发
    /// 请求，这里会死锁（R5 的回归）。
    struct DuringHttp<'a> {
        store: &'a MemStore,
        during: fn(&MemStore),
        reply: Mutex<Option<Result<(u16, String), IpcErrorCode>>>,
    }

    impl std::fmt::Debug for DuringHttp<'_> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("DuringHttp")
        }
    }

    impl<'a> DuringHttp<'a> {
        fn new(
            store: &'a MemStore,
            during: fn(&MemStore),
            reply: Result<(u16, String), IpcErrorCode>,
        ) -> Self {
            Self {
                store,
                during,
                reply: Mutex::new(Some(reply)),
            }
        }
    }

    impl TokenHttp for DuringHttp<'_> {
        fn post_form(
            &self,
            url: &str,
            _form: &[(&str, &str)],
        ) -> Result<(u16, String), IpcErrorCode> {
            assert_eq!(url, TOKEN_URL);
            (self.during)(self.store);
            lock(&self.reply).take().unwrap_or(Err(ERR_NETWORK))
        }

        fn get_oauth(
            &self,
            _url: &str,
            _access_token: &str,
        ) -> Result<(u16, String), IpcErrorCode> {
            Err(ERR_NETWORK)
        }
    }

    /// 内存 store：`pause` 推进时钟（不真睡）；设置写成功即落到身份上（同生产：之后读到新值）。
    #[derive(Debug, Default)]
    struct MemStore {
        now: Mutex<i64>,
        identity: Mutex<TwitchIdentity>,
        record: Mutex<Option<String>>,
        writes: Mutex<Vec<Map<String, Value>>>,
        fail_settings: Mutex<bool>,
        fail_record_writes: Mutex<bool>,
    }

    impl MemStore {
        fn with(oauth: &str, record: Option<String>, now: i64) -> Self {
            let store = Self::default();
            lock(&store.identity).oauth = oauth.to_owned();
            *lock(&store.record) = record;
            *lock(&store.now) = now;
            store
        }

        fn record(&self) -> Option<RefreshRecord> {
            lock(&self.record).as_deref().and_then(RefreshRecord::parse)
        }

        fn writes(&self) -> Vec<Map<String, Value>> {
            lock(&self.writes).clone()
        }
    }

    impl AuthStore for MemStore {
        fn now_ms(&self) -> i64 {
            *lock(&self.now)
        }

        fn pause(&self, step: Duration) {
            *lock(&self.now) += i64::try_from(step.as_millis()).expect("步长");
        }

        fn identity(&self) -> TwitchIdentity {
            lock(&self.identity).clone()
        }

        fn write_settings(&self, patch: &Map<String, Value>) -> Result<(), IpcErrorCode> {
            if *lock(&self.fail_settings) {
                return Err(ERR_WRITE);
            }
            lock(&self.writes).push(patch.clone());
            let mut id = lock(&self.identity);
            for (key, value) in patch {
                let value = value.as_str().unwrap_or_default().to_owned();
                match key.as_str() {
                    "twitchOauth" => id.oauth = value,
                    "twitchChannel" => id.channel = value,
                    "twitchNick" => id.nick = value,
                    _ => {}
                }
            }
            Ok(())
        }

        fn read_record(&self) -> Result<Option<String>, IpcErrorCode> {
            Ok(lock(&self.record).clone())
        }

        fn write_record(&self, raw: &str) -> Result<(), IpcErrorCode> {
            if *lock(&self.fail_record_writes) {
                return Err(ERR_SECRET);
            }
            *lock(&self.record) = Some(raw.to_owned());
            Ok(())
        }

        fn delete_record(&self) -> Result<(), IpcErrorCode> {
            *lock(&self.record) = None;
            Ok(())
        }
    }

    /* ── 纯函数 ── */

    #[test]
    fn form_urlencode_escapes_everything_but_unreserved() {
        assert_eq!(
            form_urlencode(&[("client_id", "abc123"), ("scopes", SCOPES)]),
            "client_id=abc123&scopes=chat%3Aread+chat%3Aedit"
        );
        assert_eq!(
            form_urlencode(&[("k", "a&b=c/d?é")]),
            "k=a%26b%3Dc%2Fd%3F%C3%A9"
        );
        assert_eq!(form_urlencode(&[("x", "A-z_0.9*~")]), "x=A-z_0.9*%7E");
        assert_eq!(form_urlencode(&[]), "");
    }

    #[test]
    fn device_start_needs_every_field_and_a_trusted_page() {
        let ok = parse_device_start(200, &device_body().to_string()).expect("合法回包");
        assert_eq!(
            ok,
            DeviceStart {
                device_code: "dev-123".to_owned(),
                user_code: "ABCD-EFGH".to_owned(),
                verification_uri: "https://www.twitch.tv/activate?device-code=ABCD-EFGH".to_owned(),
                expires_in_s: 1800,
                interval_s: 5,
            }
        );
        let mut body = device_body();
        body.as_object_mut().expect("对象").remove("interval");
        let parsed = parse_device_start(200, &body.to_string()).expect("缺 interval 用缺省");
        assert_eq!(parsed.interval_s, 5);
        body["interval"] = json!(600);
        let parsed = parse_device_start(200, &body.to_string()).expect("interval 封顶");
        assert_eq!(parsed.interval_s, 60);

        assert_eq!(
            parse_device_start(400, &device_body().to_string()),
            Err(ERR_HTTP)
        );
        assert_eq!(parse_device_start(200, "not json"), Err(ERR_BAD_REPLY));
        assert_eq!(parse_device_start(200, "[]"), Err(ERR_BAD_REPLY));
        for key in ["device_code", "user_code", "verification_uri", "expires_in"] {
            let mut body = device_body();
            body.as_object_mut().expect("对象").remove(key);
            assert_eq!(
                parse_device_start(200, &body.to_string()),
                Err(ERR_BAD_REPLY),
                "缺 {key}"
            );
        }
        for (key, bad) in [
            ("user_code", json!("   ")),
            ("expires_in", json!(0)),
            ("expires_in", json!("1800")),
            (
                "verification_uri",
                json!("https://twitch.tv.evil.com/activate"),
            ),
            ("verification_uri", json!("http://www.twitch.tv/activate")),
        ] {
            let mut body = device_body();
            body[key] = bad.clone();
            assert_eq!(
                parse_device_start(200, &body.to_string()),
                Err(ERR_BAD_REPLY),
                "{key} = {bad}"
            );
        }
    }

    #[test]
    fn token_replies_are_classified() {
        assert_eq!(
            classify_token_reply(
                200,
                r#"{"access_token":"abc123","refresh_token":"r1","expires_in":14000}"#
            ),
            PollOutcome::Granted(TokenGrant {
                access_token: "abc123".to_owned(),
                refresh_token: Some("r1".to_owned()),
                expires_in_s: 14000,
            })
        );
        assert_eq!(
            classify_token_reply(200, r#"{"access_token":"abc"}"#),
            PollOutcome::Granted(TokenGrant {
                access_token: "abc".to_owned(),
                refresh_token: None,
                expires_in_s: 3600,
            }),
            "缺 expires_in 按 1 小时算"
        );
        assert_eq!(
            classify_token_reply(200, r#"{"access_token":"a b"}"#),
            PollOutcome::Failed(ERR_BAD_REPLY),
            "令牌只认字母数字"
        );
        assert_eq!(
            classify_token_reply(200, "{}"),
            PollOutcome::Failed(ERR_BAD_REPLY)
        );
        for (status, body, want) in [
            (
                400,
                r#"{"status":400,"message":"authorization_pending"}"#,
                PollOutcome::Pending,
            ),
            (400, r#"{"message":"slow_down"}"#, PollOutcome::SlowDown),
            (429, "Too Many Requests", PollOutcome::SlowDown),
            (400, r#"{"message":"expired_token"}"#, PollOutcome::Expired),
            (
                400,
                r#"{"message":"invalid device code"}"#,
                PollOutcome::Expired,
            ),
            (400, r#"{"message":"access_denied"}"#, PollOutcome::Denied),
            (503, "upstream", PollOutcome::Transient),
            (
                400,
                r#"{"message":"invalid client"}"#,
                PollOutcome::Failed(ERR_HTTP),
            ),
        ] {
            assert_eq!(classify_token_reply(status, body), want, "{status} {body}");
        }
    }

    #[test]
    fn refresh_replies_are_classified() {
        assert!(matches!(
            classify_refresh_reply(
                200,
                r#"{"access_token":"new1","refresh_token":"r2","expires_in":14000}"#
            ),
            RefreshOutcome::Granted(TokenGrant { ref access_token, .. }) if access_token == "new1"
        ));
        assert_eq!(classify_refresh_reply(200, "{}"), RefreshOutcome::Retry);
        assert_eq!(
            classify_refresh_reply(400, r#"{"status":400,"message":"Invalid refresh token"}"#),
            RefreshOutcome::Revoked
        );
        assert_eq!(classify_refresh_reply(500, "oops"), RefreshOutcome::Retry);
        assert_eq!(
            classify_refresh_reply(401, r#"{"message":"invalid client"}"#),
            RefreshOutcome::Retry
        );
    }

    #[test]
    fn slow_down_adds_five_seconds_up_to_a_minute() {
        assert_eq!(slowed_interval(5), 10);
        assert_eq!(slowed_interval(58), 60);
        assert_eq!(slowed_interval(60), 60);
    }

    #[test]
    fn needs_refresh_fires_fifteen_minutes_early() {
        let expires = 10_000_000;
        assert!(!needs_refresh(expires - REFRESH_LEAD_MS - 1, expires));
        assert!(needs_refresh(expires - REFRESH_LEAD_MS, expires));
        assert!(needs_refresh(expires, expires));
        assert!(needs_refresh(0, i64::MIN), "下溢饱和");
    }

    #[test]
    fn verification_uri_whitelist() {
        for good in [
            "https://www.twitch.tv/activate",
            "https://twitch.tv/activate?device-code=X",
            "HTTPS://ID.TWITCH.TV/oauth2",
            "https://www.twitch.tv",
            "https://www.twitch.tv#frag",
        ] {
            assert!(verification_uri_is_trusted(good), "{good}");
        }
        for bad in [
            "http://www.twitch.tv/activate",
            "https://twitch.tv.evil.com/activate",
            "https://evil.twitch.tv/activate",
            "https://evil.com@twitch.tv/",
            "https://www.twitch.tv@evil.com/",
            "https://www.twitch.tv:8443/activate",
            "https://www.twitch.tv /activate",
            "https://",
            "",
            "javascript:alert(1)",
        ] {
            assert!(!verification_uri_is_trusted(bad), "{bad}");
        }
    }

    #[test]
    fn access_fingerprint_is_fnv1a_of_the_bare_token() {
        assert_eq!(access_fp(""), "cbf29ce484222325");
        assert_eq!(access_fp("oauth:"), "cbf29ce484222325");
        assert_eq!(access_fp("oauth:abc"), access_fp("abc"));
        assert_eq!(access_fp("  OAuth:abc "), access_fp("abc"));
        assert_ne!(access_fp("abc"), access_fp("abd"));
    }

    #[test]
    fn refresh_plan_cases() {
        let now = 1_000_000;
        let far = now + REFRESH_LEAD_MS + 1;
        let near = now + REFRESH_LEAD_MS;
        assert_eq!(refresh_plan(None, "oauth:tok1", now), RefreshPlan::Idle);
        assert_eq!(
            refresh_plan(Some("garbage"), "oauth:tok1", now),
            RefreshPlan::Drop
        );
        assert_eq!(
            refresh_plan(
                Some(record_json("", near, "oauth:tok1").as_str()),
                "oauth:tok1",
                now
            ),
            RefreshPlan::Drop,
            "空 refresh token"
        );
        assert_eq!(
            refresh_plan(
                Some(record_json("r1", near, "oauth:tok1").as_str()),
                "oauth:manual",
                now
            ),
            RefreshPlan::Drop,
            "用户手工换过令牌"
        );
        assert_eq!(
            refresh_plan(
                Some(record_json("r1", near, "oauth:tok1").as_str()),
                "",
                now
            ),
            RefreshPlan::Drop,
            "令牌已清空"
        );
        assert_eq!(
            refresh_plan(
                Some(record_json("r1", far, "oauth:tok1").as_str()),
                "oauth:tok1",
                now
            ),
            RefreshPlan::Idle,
            "还没到续期窗口"
        );
        let RefreshPlan::Refresh(record) = refresh_plan(
            Some(record_json("r1", near, "oauth:tok1").as_str()),
            "tok1",
            now,
        ) else {
            panic!("该续期");
        };
        assert_eq!(
            (record.refresh_token.as_str(), record.expires_at),
            ("r1", near)
        );
    }

    #[test]
    fn grant_patch_cases() {
        let only_token = grant_patch("tok", "", "", None);
        assert_eq!(
            Value::Object(only_token),
            json!({ "twitchOauth": "oauth:tok" })
        );
        assert_eq!(
            Value::Object(grant_patch("tok", "", "", Some("streamer"))),
            json!({ "twitchOauth": "oauth:tok", "twitchChannel": "streamer" }),
            "频道为空用登录名填"
        );
        assert_eq!(
            Value::Object(grant_patch("tok", "Streamer", "", Some("streamer"))),
            json!({ "twitchOauth": "oauth:tok" }),
            "频道即登录身份（不分大小写）"
        );
        assert_eq!(
            Value::Object(grant_patch("tok", "streamer", "botname", Some("streamer"))),
            json!({ "twitchOauth": "oauth:tok", "twitchNick": "streamer" }),
            "昵称与实际登录身份不一致时改写"
        );
        assert_eq!(
            Value::Object(grant_patch("tok", "otherchannel", "", Some("me"))),
            json!({ "twitchOauth": "oauth:tok", "twitchNick": "me" }),
            "替别人的频道发言：频道不动，昵称写实际身份"
        );
    }

    #[test]
    fn reply_carries_the_code_only_while_waiting() {
        let waiting = FlowView {
            phase: TwitchAuthPhase::Waiting,
            user_code: Some("ABCD".to_owned()),
            verification_uri: Some("https://www.twitch.tv/activate".to_owned()),
            expires_in_s: Some(120),
            error: None,
        };
        let wire =
            serde_json::to_value(reply_of(&waiting, true, None, false, true)).expect("序列化");
        assert_eq!(
            wire,
            json!({
                "ok": true,
                "phase": "waiting",
                "userCode": "ABCD",
                "verificationUri": "https://www.twitch.tv/activate",
                "expiresIn": 120,
                "autoRefresh": false,
                "clientIdConfigured": true
            })
        );
        let done = FlowView {
            phase: TwitchAuthPhase::Success,
            ..waiting
        };
        let wire = serde_json::to_value(reply_of(&done, true, None, true, true)).expect("序列化");
        assert_eq!(
            wire,
            json!({ "ok": true, "phase": "success", "autoRefresh": true, "clientIdConfigured": true })
        );
        let failed = FlowView {
            phase: TwitchAuthPhase::Error,
            error: Some(ERR_NETWORK),
            ..FlowView::default()
        };
        assert_eq!(
            reply_of(&failed, true, None, false, true).error.as_deref(),
            Some(ERR_NETWORK.as_str())
        );
        assert_eq!(
            reply_of(&failed, false, Some(ERR_OPEN), false, true)
                .error
                .as_deref(),
            Some(ERR_OPEN.as_str()),
            "本次动作的原因码优先"
        );
        assert_eq!(
            serde_json::to_value(refusal_reply(ERR_NO_CLIENT_ID, false, false)).expect("序列化"),
            json!({
                "ok": false, "phase": "error", "error": "noClientId", "autoRefresh": false,
                "clientIdConfigured": false
            })
        );
    }

    /// r15d d-twitch：没配应用 ID 时 `status` 回包标明未配置（`clientIdConfigured: false`），设置页据此不露「连接 Twitch」；
    /// 配了标 `true`。生产的 `status` 取本构建的 [`client_id_configured`]。
    #[test]
    fn status_reply_flags_whether_the_client_id_is_configured() {
        let flow = AuthFlow::new();
        let store = MemStore::default();
        let missing = flow_reply(&flow, &store, true, None, false);
        assert_eq!(
            serde_json::to_value(&missing).expect("序列化"),
            json!({ "ok": true, "phase": "idle", "autoRefresh": false, "clientIdConfigured": false })
        );
        assert!(flow_reply(&flow, &store, true, None, true).client_id_configured);
        // 授权故障之类的原因码照旧带，与有没有应用 ID 无关
        assert!(flow.flag(ERR_REVOKED));
        let r = flow_reply(&flow, &store, true, None, false);
        assert_eq!(
            (r.phase, r.error.as_deref(), r.client_id_configured),
            (TwitchAuthPhase::Error, Some(ERR_REVOKED.as_str()), false)
        );
        // 生产接线：status 回包的这一位 = 本构建有没有应用 ID（未设 HM_TWITCH_CLIENT_ID 的构建为 false）
        assert_eq!(
            status_reply(&store, true, None).client_id_configured,
            !TWITCH_CLIENT_ID.trim().is_empty()
        );
        assert_eq!(client_id_configured(), client_id().is_some());
    }

    /* ── 脚本桩走完整流程 ── */

    #[test]
    fn device_flow_pending_slow_down_then_granted_persists_token_and_record() {
        let flow = AuthFlow::new();
        let http = ScriptHttp::new(vec![
            reply(200, device_body()),
            reply(400, json!({ "message": "authorization_pending" })),
            reply(400, json!({ "message": "slow_down" })),
            reply(
                200,
                json!({ "access_token": "tok1", "refresh_token": "r1", "expires_in": 14400 }),
            ),
        ]);
        *lock(&http.validate) = Some((200, json!({ "login": "Streamer" }).to_string()));
        let store = MemStore::default();
        let job = begin(&flow, "cid", &http, &store).expect("申请设备码");
        assert_eq!(job.deadline_ms, 1_800_000);
        let view = flow.view(store.now_ms());
        assert_eq!(view.phase, TwitchAuthPhase::Waiting);
        assert_eq!(view.user_code.as_deref(), Some("ABCD-EFGH"));
        assert_eq!(view.expires_in_s, Some(1800));

        let phase = poll_until_done(&flow, &job, "cid", &http, &store);
        assert_eq!(phase, TwitchAuthPhase::Success);
        assert_eq!(flow.view(store.now_ms()).phase, TwitchAuthPhase::Success);
        // 5 s（pending）+ 5 s（slow_down）+ 10 s（间隔加了 5 s）
        assert_eq!(store.now_ms(), 20_000);
        let writes = store.writes();
        assert_eq!(writes.len(), 1, "设置只写一次");
        assert_eq!(
            Value::Object(writes[0].clone()),
            json!({ "twitchOauth": "oauth:tok1", "twitchChannel": "streamer" })
        );
        let record = store.record().expect("续期记录落盘");
        assert_eq!(record.refresh_token, "r1");
        assert_eq!(record.expires_at, 20_000 + 14_400_000);
        assert_eq!(record.access_fp, access_fp("oauth:tok1"));
        assert!(auto_refresh_of(&store));
        let sent = http.sent();
        assert_eq!(sent.len(), 4, "设备码 1 次 + 换令牌 3 次");
        assert!(sent[0].starts_with(DEVICE_URL));
        assert!(sent[3].starts_with(TOKEN_URL));
        assert!(sent[3].contains("device_code=dev-123"));
        assert!(
            sent[3].contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code")
        );
    }

    #[test]
    fn denied_flow_writes_nothing() {
        let flow = AuthFlow::new();
        let http = ScriptHttp::new(vec![
            reply(200, device_body()),
            reply(400, json!({ "message": "authorization_pending" })),
            reply(400, json!({ "message": "access_denied" })),
        ]);
        let store = MemStore::default();
        let job = begin(&flow, "cid", &http, &store).expect("申请设备码");
        assert_eq!(
            poll_until_done(&flow, &job, "cid", &http, &store),
            TwitchAuthPhase::Denied
        );
        assert_eq!(flow.view(store.now_ms()).phase, TwitchAuthPhase::Denied);
        assert!(store.writes().is_empty());
        assert!(store.record().is_none());
    }

    #[test]
    fn flow_expires_by_the_clock() {
        let flow = AuthFlow::new();
        let mut body = device_body();
        body["expires_in"] = json!(6);
        let http = ScriptHttp::new(vec![
            reply(200, body),
            reply(400, json!({ "message": "authorization_pending" })),
        ]);
        let store = MemStore::default();
        let job = begin(&flow, "cid", &http, &store).expect("申请设备码");
        assert_eq!(flow.view(5_999).phase, TwitchAuthPhase::Waiting);
        assert_eq!(
            flow.view(6_000).phase,
            TwitchAuthPhase::Expired,
            "过了期限按过期显示"
        );
        assert_eq!(
            poll_until_done(&flow, &job, "cid", &http, &store),
            TwitchAuthPhase::Expired
        );
        assert_eq!(http.sent().len(), 2, "过期后不再换令牌");
        assert!(store.writes().is_empty());
    }

    #[test]
    fn cancel_before_the_grant_lands_writes_nothing() {
        let flow = Arc::new(AuthFlow::new());
        let mut http = ScriptHttp::new(vec![
            reply(200, device_body()),
            reply(400, json!({ "message": "authorization_pending" })),
            reply(
                200,
                json!({ "access_token": "tok1", "refresh_token": "r1" }),
            ),
        ]);
        http.cancel_at = Some((3, Arc::clone(&flow)));
        let store = MemStore::default();
        let job = begin(&flow, "cid", &http, &store).expect("申请设备码");
        assert_eq!(
            poll_until_done(&flow, &job, "cid", &http, &store),
            TwitchAuthPhase::Idle
        );
        assert_eq!(flow.view(store.now_ms()).phase, TwitchAuthPhase::Idle);
        assert!(store.writes().is_empty(), "取消后拿到的令牌不落");
        assert!(store.record().is_none());

        // 等待期间取消：轮询立刻收手，不再发请求
        let http = ScriptHttp::new(vec![reply(200, device_body())]);
        let job = begin(&flow, "cid", &http, &store).expect("申请设备码");
        flow.reset();
        assert_eq!(
            poll_until_done(&flow, &job, "cid", &http, &store),
            TwitchAuthPhase::Idle
        );
        assert_eq!(http.sent().len(), 1);
    }

    /// NEW-twitch-02：令牌到手后取登录名（不持闸、至多 15 s）期间用户取消 / 重新开始——取闸后核代号已过期，旧一轮的令牌与
    /// 续期记录都不落盘、结论为被取代，槽留给新的一轮；代号仍是当前的才照写。
    #[test]
    fn grant_superseded_while_fetching_login_writes_nothing() {
        let flow = Arc::new(AuthFlow::new());
        let mut http = ScriptHttp::new(vec![
            reply(200, device_body()),
            reply(
                200,
                json!({ "access_token": "tok1", "refresh_token": "r1", "expires_in": 14400 }),
            ),
        ]);
        *lock(&http.validate) = Some((200, json!({ "login": "Streamer" }).to_string()));
        http.reset_on_validate = Some(Arc::clone(&flow));
        let store = MemStore::default();
        let job = begin(&flow, "cid", &http, &store).expect("申请设备码");
        assert_eq!(
            poll_until_done(&flow, &job, "cid", &http, &store),
            TwitchAuthPhase::Idle
        );
        assert_eq!(
            flow.view(store.now_ms()).phase,
            TwitchAuthPhase::Idle,
            "不把新一轮的槽记成成功"
        );
        assert!(store.writes().is_empty(), "被取代的一轮不写令牌");
        assert!(store.record().is_none(), "也不写续期记录");

        // 直接调：取闸后代号已过期 → 不写、回被取代；仍是当前一轮 → 照写
        let grant = TokenGrant {
            access_token: "tok2".to_owned(),
            refresh_token: Some("r2".to_owned()),
            expires_in_s: 3600,
        };
        let http = ScriptHttp::new(Vec::new());
        let stale = flow.reset();
        let current = flow.reset();
        assert_eq!(
            store_grant(&flow, stale, &grant, &http, &store),
            Ok(GrantStep::Superseded)
        );
        assert!(store.writes().is_empty());
        assert!(store.record().is_none());
        assert_eq!(
            store_grant(&flow, current, &grant, &http, &store),
            Ok(GrantStep::Stored)
        );
        assert_eq!(store.identity().oauth, "oauth:tok2");
        assert!(store.record().is_some());
    }

    /// R12：申请设备码期间被新的 `start`（或取消 / 断开）顶掉——被顶掉的一轮回 `notWaiting`（申请本身失败了也一样，
    /// 不再报网络 / HTTP 之类的不相干原因），不动新一轮的槽；回包带这个码，设置页据此显示「已被取消，或被新的连接请求取代」。
    #[test]
    fn superseded_begin_reports_not_waiting() {
        let flow = Arc::new(AuthFlow::new());
        let store = MemStore::default();
        let mut http = ScriptHttp::new(vec![reply(200, device_body())]);
        http.cancel_at = Some((1, Arc::clone(&flow)));
        assert_eq!(begin(&flow, "cid", &http, &store), Err(ERR_NOT_WAITING));
        let mut http = ScriptHttp::new(vec![reply(400, json!({ "message": "invalid client" }))]);
        http.cancel_at = Some((1, Arc::clone(&flow)));
        assert_eq!(
            begin(&flow, "cid", &http, &store),
            Err(ERR_NOT_WAITING),
            "申请失败也按被取代报"
        );
        let view = flow.view(0);
        assert_eq!(
            (view.phase, view.error),
            (TwitchAuthPhase::Idle, None),
            "新一轮的槽不被旧一轮的失败盖掉"
        );
        let r = reply_of(&view, false, Some(ERR_NOT_WAITING), false, true);
        assert_eq!(
            (r.ok, r.error.as_deref()),
            (false, Some(ERR_NOT_WAITING.as_str()))
        );
    }

    #[test]
    fn begin_failures_and_repeated_transient_errors_end_in_error() {
        let flow = AuthFlow::new();
        let store = MemStore::default();
        let http = ScriptHttp::new(vec![reply(400, json!({ "message": "invalid client" }))]);
        assert_eq!(begin(&flow, "cid", &http, &store), Err(ERR_HTTP));
        let view = flow.view(0);
        assert_eq!(
            (view.phase, view.error),
            (TwitchAuthPhase::Error, Some(ERR_HTTP))
        );
        let http = ScriptHttp::new(Vec::new());
        assert_eq!(begin(&flow, "cid", &http, &store), Err(ERR_NETWORK));

        let mut replies = vec![reply(200, device_body())];
        replies.extend((0..5).map(|_| reply(503, json!({ "message": "unavailable" }))));
        let http = ScriptHttp::new(replies);
        let job = begin(&flow, "cid", &http, &store).expect("申请设备码");
        assert_eq!(
            poll_until_done(&flow, &job, "cid", &http, &store),
            TwitchAuthPhase::Error
        );
        assert_eq!(flow.view(store.now_ms()).error, Some(ERR_NETWORK));
        assert_eq!(http.sent().len(), 6, "连续 5 次暂时失败后放弃");
    }

    #[test]
    fn refresh_rotates_token_and_record() {
        let expires = 10_000_000;
        let store = MemStore::with(
            "oauth:tok1",
            Some(record_json("r1", expires, "oauth:tok1")),
            expires - REFRESH_LEAD_MS - 1,
        );
        let http = ScriptHttp::new(vec![reply(
            200,
            json!({ "access_token": "tok2", "refresh_token": "r2", "expires_in": 14400 }),
        )]);
        assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Idle);
        assert!(http.sent().is_empty(), "还没到续期窗口不发请求");

        *lock(&store.now) = expires - REFRESH_LEAD_MS;
        assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Refreshed);
        let sent = http.sent();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].contains("grant_type=refresh_token"));
        assert!(sent[0].contains("refresh_token=r1"));
        assert_eq!(store.identity().oauth, "oauth:tok2");
        let record = store.record().expect("新记录");
        assert_eq!(record.refresh_token, "r2");
        assert_eq!(record.access_fp, access_fp("oauth:tok2"));
        assert_eq!(record.expires_at, expires - REFRESH_LEAD_MS + 14_400_000);
        assert!(auto_refresh_of(&store));
    }

    #[test]
    fn refresh_keeps_the_new_refresh_token_when_the_settings_write_fails() {
        let now = 5_000_000;
        let store = MemStore::with(
            "oauth:tok1",
            Some(record_json("r1", now, "oauth:tok1")),
            now,
        );
        *lock(&store.fail_settings) = true;
        let http = ScriptHttp::new(vec![
            reply(
                200,
                json!({ "access_token": "tok2", "refresh_token": "r2", "expires_in": 14400 }),
            ),
            reply(
                200,
                json!({ "access_token": "tok3", "refresh_token": "r3", "expires_in": 14400 }),
            ),
        ]);
        assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Retry);
        assert_eq!(store.identity().oauth, "oauth:tok1", "设置没写成");
        let interim = store.record().expect("新 refresh token 先存下");
        assert_eq!(interim.refresh_token, "r2");
        assert_eq!(interim.access_fp, access_fp("oauth:tok1"), "仍挂在旧令牌上");
        assert_eq!(interim.expires_at, now, "下一拍立刻再续");

        *lock(&store.fail_settings) = false;
        assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Refreshed);
        assert!(
            http.sent()[1].contains("refresh_token=r2"),
            "用新 refresh token 续"
        );
        assert_eq!(store.identity().oauth, "oauth:tok3");
        assert_eq!(store.record().expect("记录").refresh_token, "r3");
    }

    /// R6：refresh token 被撤销时令牌一并清掉（设置页不再显示已连接），结论带 `revoked` 故障；手工换过令牌只作废记录。
    #[test]
    fn revoked_refresh_clears_the_token_and_replaced_tokens_drop_the_record() {
        let now = 5_000_000;
        let store = MemStore::with(
            "oauth:tok1",
            Some(record_json("r1", now, "oauth:tok1")),
            now,
        );
        let http = ScriptHttp::new(vec![reply(
            400,
            json!({ "status": 400, "message": "Invalid refresh token" }),
        )]);
        let step = refresh_once("cid", &http, &store);
        assert_eq!(step, RefreshStep::Revoked);
        assert_eq!(step.fault(), Some(ERR_REVOKED));
        assert!(store.record().is_none());
        assert_eq!(store.identity().oauth, "", "失效的令牌清掉");
        assert_eq!(
            store.writes().last().cloned().map(Value::Object),
            Some(json!({ "twitchOauth": "" }))
        );
        assert!(!auto_refresh_of(&store));

        // 令牌清不掉：记录留着，下一拍续期再被拒时再清
        let store = MemStore::with(
            "oauth:tok1",
            Some(record_json("r1", now, "oauth:tok1")),
            now,
        );
        *lock(&store.fail_settings) = true;
        let http = ScriptHttp::new(vec![reply(
            400,
            json!({ "status": 400, "message": "Invalid refresh token" }),
        )]);
        assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Revoked);
        assert_eq!(store.record().expect("记录留着").refresh_token, "r1");

        // 用户手工换过令牌：不发请求直接作废
        let store = MemStore::with(
            "oauth:manual",
            Some(record_json("r1", now, "oauth:tok1")),
            now,
        );
        let http = ScriptHttp::new(Vec::new());
        assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Dropped);
        assert!(http.sent().is_empty());
        assert!(store.record().is_none());
        assert!(!auto_refresh_of(&store));
    }

    /// R5：续期请求不持落盘闸发——在途时点「断开」立刻办成（持闸会在这里死锁）；请求回来后发现令牌已断开 / 已换，
    /// 新令牌与撤销结论一概不落盘。
    #[test]
    fn refresh_request_runs_outside_the_store_gate_and_yields_to_disconnect() {
        let now = 5_000_000;
        let granted = reply(
            200,
            json!({ "access_token": "tok2", "refresh_token": "r2", "expires_in": 14400 }),
        );
        let store = MemStore::with(
            "oauth:tok1",
            Some(record_json("r1", now, "oauth:tok1")),
            now,
        );
        let http = DuringHttp::new(
            &store,
            |s| assert_eq!(disconnect_with(s), Ok(()), "续期在途时断开不被卡住"),
            granted.clone(),
        );
        assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Superseded);
        assert_eq!(store.identity().oauth, "", "断开后不把新令牌写回去");
        assert!(store.record().is_none(), "也不把新记录写回去");
        assert_eq!(store.writes().len(), 1, "只有断开那一次写");

        // 在途时用户手工换了令牌：不覆盖手工令牌；旧记录留给下一拍按对不上令牌作废
        let store = MemStore::with(
            "oauth:tok1",
            Some(record_json("r1", now, "oauth:tok1")),
            now,
        );
        let http = DuringHttp::new(
            &store,
            |s| lock(&s.identity).oauth = "oauth:manual".to_owned(),
            granted,
        );
        assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Superseded);
        assert_eq!(store.identity().oauth, "oauth:manual");
        assert!(store.writes().is_empty());
        let http = ScriptHttp::new(Vec::new());
        assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Dropped);

        // 撤销结论同样让位：断开之后不再清一遍、也不报故障
        let store = MemStore::with(
            "oauth:tok1",
            Some(record_json("r1", now, "oauth:tok1")),
            now,
        );
        let http = DuringHttp::new(
            &store,
            |s| assert_eq!(disconnect_with(s), Ok(())),
            reply(400, json!({ "message": "Invalid refresh token" })),
        );
        let step = refresh_once("cid", &http, &store);
        assert_eq!((step, step.fault()), (RefreshStep::Superseded, None));
    }

    /// R5：续期换上新令牌后记录没存下——结论带 `refreshLost` 故障（不再只记日志）；下一拍记录按对不上令牌作废。
    #[test]
    fn lost_record_after_refresh_is_reported() {
        let now = 5_000_000;
        let store = MemStore::with(
            "oauth:tok1",
            Some(record_json("r1", now, "oauth:tok1")),
            now,
        );
        *lock(&store.fail_record_writes) = true;
        let http = ScriptHttp::new(vec![reply(
            200,
            json!({ "access_token": "tok2", "refresh_token": "r2", "expires_in": 14400 }),
        )]);
        let step = refresh_once("cid", &http, &store);
        assert_eq!(step, RefreshStep::RecordLost);
        assert_eq!(step.fault(), Some(ERR_REFRESH_LOST));
        assert_eq!(store.identity().oauth, "oauth:tok2", "新令牌照用");
        assert!(!auto_refresh_of(&store));
        *lock(&store.fail_record_writes) = false;
        assert_eq!(refresh_once("cid", &http, &store), RefreshStep::Dropped);
        assert_eq!(RefreshStep::Refreshed.fault(), None);
        assert_eq!(RefreshStep::Dropped.fault(), None);
    }

    /// 授权故障记进流程槽：`status` 回包带 `phase = error` + 原因码；等待中不动；下一次复位清掉。
    #[test]
    fn flagged_faults_surface_in_status_until_the_next_reset() {
        let flow = AuthFlow::new();
        assert!(flow.flag(ERR_REFRESH_LOST));
        let r = reply_of(&flow.view(0), true, None, false, true);
        assert_eq!(
            (r.ok, r.phase, r.error.as_deref()),
            (
                true,
                TwitchAuthPhase::Error,
                Some(ERR_REFRESH_LOST.as_str())
            )
        );
        assert_eq!(flow.view(0).phase, TwitchAuthPhase::Error);

        let generation = flow.reset();
        assert_eq!(
            flow.view(0),
            FlowView::default(),
            "重新连接 / 取消 / 断开清掉"
        );
        let device = parse_device_start(200, &device_body().to_string()).expect("设备码");
        assert!(flow.begin_waiting(generation, &device, 60_000));
        assert!(!flow.flag(ERR_REFRESH_LOST), "正在重新连接：不打断");
        assert_eq!(flow.view(0).phase, TwitchAuthPhase::Waiting);
        assert!(flow.is_current(generation));
    }

    #[test]
    fn disconnect_clears_the_token_and_the_record() {
        let store = MemStore::with("oauth:tok1", Some(record_json("r1", 1, "oauth:tok1")), 0);
        assert!(auto_refresh_of(&store));
        assert_eq!(disconnect_with(&store), Ok(()));
        assert!(store.record().is_none());
        assert_eq!(
            store.writes().last().cloned().map(Value::Object),
            Some(json!({ "twitchOauth": "" }))
        );
        assert!(!auto_refresh_of(&store));

        let store = MemStore::with("oauth:tok1", Some(record_json("r1", 1, "oauth:tok1")), 0);
        *lock(&store.fail_settings) = true;
        assert_eq!(disconnect_with(&store), Err(ERR_WRITE));
    }
}
